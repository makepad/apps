use crate::files::{self, Scratch};
use crate::table::{at_least, CrateSpec, Deny, Table, Tree};
use crate::SyncError;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;
use std::str;

pub struct Upstream {
    repo: Scratch,
    old: String,
    pub new: String,
    deny: Deny,
}

fn git_output(cmd: &mut Command, action: &str) -> Result<Vec<u8>, SyncError> {
    let out = cmd.output().map_err(|e| format!("git {action}: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {action}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

fn git(upstream: &Upstream, args: &[&str], paths: &[String]) -> Result<Vec<u8>, SyncError> {
    git_output(Command::new("git")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .arg("-C").arg(&upstream.repo.0).args(args).args(paths), args[0])
}

pub(crate) fn full_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn open_pack(pack: &Path, scratch: &Path) -> Result<Upstream, SyncError> {
    let manifest = files::read_file(&files::checked(pack, "pack.txt")?)?.ok_or("missing pack.txt")?;
    let mut lines = str::from_utf8(&manifest).map_err(|e| format!("pack.txt: {e}"))?.lines();
    let mut entry = |label: &str| -> Result<(String, String), String> {
        let mut fields = lines.next().unwrap_or("").split_whitespace();
        match (fields.next(), fields.next(), fields.next(), fields.next()) {
            (Some(name), Some(pin), Some(tree), None) if name == label && full_sha(pin) && full_sha(tree) =>
                Ok((pin.to_ascii_lowercase(), tree.to_ascii_lowercase())),
            _ => Err(format!("pack.txt: expected {label} <full commit sha> <full tree sha>")),
        }
    };
    let old = entry("old")?;
    let new = entry("new")?;
    if lines.next().is_some() { return Err("pack.txt: extra line".into()); }
    let bundle = files::checked(pack, "pins.bundle")?;
    if !fs::symlink_metadata(&bundle).map_err(|e| files::error(&bundle, e))?.is_file() {
        return Err("expected pins.bundle to be a regular file".into());
    }
    let bundle = bundle.canonicalize().map_err(|e| files::error(&bundle, e))?;
    let upstream = Upstream { repo: Scratch::new(scratch, "upstream")?,
        old: old.0.clone(), new: new.0.clone(), deny: Table::load()?.deny };
    git(&upstream, &["init", "--bare", "--template="], &[])?;
    let shallow: String = BTreeSet::from([&upstream.old, &upstream.new]).into_iter().map(|pin| format!("{pin}\n")).collect();
    files::write(&upstream.repo.0, "shallow", shallow.as_bytes())?;
    git_output(Command::new("git").env("GIT_NO_LAZY_FETCH", "1").env("GIT_ALLOW_PROTOCOL", "file")
        .arg("-C").arg(&upstream.repo.0).arg("fetch").arg(bundle).arg("refs/pins/*:refs/pins/*"), "fetch")?;
    for (pin, tree) in [old, new] {
        let commit = git(&upstream, &["rev-parse", "--verify", &format!("refs/pins/{pin}^{{commit}}")], &[])?;
        if commit != format!("{pin}\n").as_bytes() { return Err(format!("pack: wrong commit at refs/pins/{pin}")); }
        let found = git(&upstream, &["rev-parse", "--verify", &format!("{pin}^{{tree}}")], &[])?;
        if found != format!("{tree}\n").as_bytes() { return Err(format!("pack: tree hash mismatch for {pin}")); }
    }
    Ok(upstream)
}

// Watches can name files outside the copy set. Read only the regular blob
// identified by the literal path at a verified pack commit.
pub fn file_at(upstream: &Upstream, pin: &str, path: &str) -> Result<Option<String>, SyncError> {
    let pin = resolve(upstream, pin)?;
    files::local(path)?;
    if upstream.deny.matches(path) { return Err(format!("C2: denied path {path}")); }
    let listing = git(upstream, &["ls-tree", "-z", &pin, "--"], &[path.to_owned()])?;
    if listing.is_empty() { return Ok(None); }
    let entry = str::from_utf8(&listing).map_err(|e| e.to_string())?.strip_suffix('\0')
        .and_then(|s| s.split_once('\t')).filter(|(_, found)| *found == path)
        .ok_or_else(|| format!("unexpected ls-tree entry for {path} at {pin}"))?;
    let mut meta = entry.0.split(' ');
    if !matches!(meta.next(), Some("100644" | "100755")) || meta.next() != Some("blob") {
        return Err(format!("{path} is not a regular file at {pin}"));
    }
    let oid = meta.next().filter(|s| full_sha(s)).ok_or("invalid blob id")?;
    String::from_utf8(git(upstream, &["cat-file", "blob", oid], &[])?).map(Some).map_err(|e| format!("{path} at {pin}: {e}"))
}

// Only names proven to be dependencies of removed code are probed here.
// No fixture content enters the stage. A directory or symlink cannot stand
// in for the regular file required by include_str! or include_bytes!.
pub fn fixture_blobs(upstream: &Upstream, pin: &str, paths: &[String]) -> Result<BTreeSet<String>, SyncError> {
    let mut blobs = BTreeSet::new();
    if paths.is_empty() { return Ok(blobs); }
    let listing = git(upstream, &["ls-tree", "-z", pin, "--"], paths)?;
    for record in listing.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let (meta, path) = str::from_utf8(record).map_err(|e| e.to_string())?
            .split_once('\t').ok_or("S2: malformed ls-tree record")?;
        if !meta.starts_with("100644 blob ") && !meta.starts_with("100755 blob ") {
            return Err(format!("S2: fixture is not a regular file at the pin: {path}"));
        }
        blobs.insert(path.to_owned());
    }
    Ok(blobs)
}

fn checked_entry(path: &str, kind: u8, copy: &[String], deny: &Deny) -> Result<(), SyncError> {
    if path.is_empty() || path.contains(['\\', ':']) || path.bytes().any(|b| b.is_ascii_control())
        || path.split('/').any(|c| matches!(c, "" | "." | ".."))
    {
        return Err(format!("C1: invalid archive path {path:?}"));
    }
    if deny.matches(path) {
        return Err(format!("C2: denied path {path}"));
    }
    if kind == b'2' {
        return Err(format!("C1: symlink {path}"));
    }
    let directory = kind == b'5';
    if !directory && kind != b'0' {
        return Err(format!("C1: unexpected archive entry type {kind} for {path}"));
    }
    let selected = copy.iter().any(|p| {
        if p.ends_with('/') && path.starts_with(p) {
            true
        } else if directory {
            p.strip_prefix(path).is_some_and(|rest| rest.starts_with('/'))
        } else {
            p == path
        }
    });
    if !selected {
        return Err(format!("C1: path outside copy set: {path}"));
    }
    Ok(())
}

// Compare the archive with the pinned tree too: export-ignore can otherwise
// silently omit a file (even a forbidden file) below a selected directory.
fn inventory(listing: &[u8], copy: &[String], deny: &Deny, minimum: usize) -> Result<BTreeSet<String>, SyncError> {
    let mut files = BTreeSet::new();
    for record in listing.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let (meta, path) = str::from_utf8(record).map_err(|e| format!("C1: git path: {e}"))?
            .split_once('\t').ok_or("C1: malformed ls-tree record")?;
        let kind = match meta.split(' ').next() {
            Some("100644" | "100755") => b'0',
            Some("120000") => b'2',
            _ => return Err(format!("C1: unexpected git mode for {path}: {meta}")),
        };
        checked_entry(path, kind, copy, deny)?;
        files.insert(path.to_owned());
    }
    for p in copy {
        let count = if p.ends_with('/') { files.iter().filter(|f| f.starts_with(p)).count() }
            else { usize::from(files.contains(p)) };
        at_least(&format!("C1 {p}"), minimum, count)?;
    }
    Ok(files)
}

fn tar_field(bytes: &[u8]) -> Result<&str, SyncError> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    str::from_utf8(&bytes[..end]).map_err(|e| format!("C1: invalid tar header: {e}"))
}

// Git uses a global pax comment for the commit id, and a per-file path
// record for names that do not fit the ustar header. Refuse other metadata.
fn pax<'a>(mut data: &'a [u8], kind: u8, pin: &str) -> Result<Option<&'a str>, SyncError> {
    let mut path = None;
    while !data.is_empty() {
        let space = data.iter().position(|&b| b == b' ').ok_or("C1: bad pax length")?;
        let len: usize = tar_field(&data[..space])?.parse().map_err(|_| "C1: bad pax length")?;
        let record = data.get(space + 1..len).ok_or("C1: truncated pax record")?;
        let field = str::from_utf8(record).map_err(|e| format!("C1: bad pax record: {e}"))?
            .strip_suffix('\n').ok_or("C1: unterminated pax record")?;
        match field.split_once('=') {
            Some(("comment", id)) if kind == b'g' && id == pin => {}
            Some(("path", name)) if kind == b'x' && path.is_none() => path = Some(name),
            _ => return Err(format!("C1: unexpected pax field {field:?}")),
        }
        data = &data[len..];
    }
    Ok(path)
}

fn unpack(mut tar: &[u8], pin: &str, copy: &[String], deny: &Deny, mut expected: BTreeSet<String>)
    -> Result<Tree, SyncError>
{
    let mut files = Tree::new();
    let mut long_path = None;
    loop {
        let header = tar.get(..512).ok_or("C1: truncated git archive")?;
        if header.iter().all(|b| *b == 0) {
            if tar.len() < 1024 || tar.iter().any(|b| *b != 0) || long_path.is_some() {
                return Err("C1: invalid end of git archive".into());
            }
            break;
        }
        let size = usize::from_str_radix(tar_field(&header[124..136])?.trim(), 8)
            .map_err(|_| "C1: bad tar size")?;
        tar = &tar[512..];
        let data = tar.get(..size).ok_or("C1: truncated archive entry")?;
        tar = tar.get(size.div_ceil(512) * 512..).ok_or("C1: missing archive padding")?;
        let kind = header[156];
        if kind == b'g' || kind == b'x' {
            if long_path.is_some() {
                return Err("C1: stacked extended path headers".into());
            }
            long_path = pax(data, kind, pin)?;
            continue;
        }
        let prefix = tar_field(&header[345..500])?;
        let name = tar_field(&header[..100])?;
        let full = match long_path.take() {
            Some(path) => path.to_owned(),
            None if prefix.is_empty() => name.to_owned(),
            None => format!("{prefix}/{name}"),
        };
        let path = if kind == b'5' { full.strip_suffix('/').unwrap_or(&full) } else { &full };
        checked_entry(path, kind, copy, deny)?;
        if kind == b'5' {
            if !data.is_empty() {
                return Err(format!("C1: directory has file contents: {path}"));
            }
        } else {
            if !expected.remove(path) {
                return Err(format!("C1: extra or duplicate archive entry: {path}"));
            }
            files.insert(full, data.to_vec());
        }
    }
    if let Some(path) = expected.first() {
        return Err(format!("C1: git archive omitted {path}"));
    }
    Ok(files)
}

fn fs_error(path: &Path, error: io::Error) -> SyncError {
    format!("C1: {}: {error}", path.display())
}

fn ensure_directory(path: &Path) -> Result<(), SyncError> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if fs::symlink_metadata(path).map_err(|e| fs_error(path, e))?.is_dir() {
                Ok(())
            } else {
                Err(format!("C1: expected a directory at {}", path.display()))
            }
        }
        Err(e) => Err(fs_error(path, e)),
    }
}

// Count matching files and flag extra files. Visit the whole stage even after
// finding an extra, so a changed shared file still refuses replacement.
fn verify_raw(root: &Path, relative: &Path, tree: &Tree) -> Result<(usize, bool), SyncError> {
    let dir = root.join(relative);
    let mut shared = 0;
    let mut extra = false;
    for entry in fs::read_dir(&dir).map_err(|e| fs_error(&dir, e))? {
        let entry = entry.map_err(|e| fs_error(&dir, e))?;
        let path = relative.join(entry.file_name());
        let name = path.to_str().ok_or("C1: non-UTF-8 raw path")?.replace(std::path::MAIN_SEPARATOR, "/");
        let kind = entry.file_type().map_err(|e| fs_error(&path, e))?;
        if kind.is_dir() {
            let (matches, other) = verify_raw(root, &path, tree)?;
            shared += matches;
            extra |= other;
        } else if !kind.is_file() {
            return Err(format!("C1: unexpected entry in raw stage: {name}"));
        } else if let Some(expected) = tree.get(&name) {
            if fs::read(entry.path()).map_err(|e| fs_error(&path, e))? != *expected {
                return Err(format!("C1: existing raw file differs: {name}"));
            }
            shared += 1;
        } else {
            extra = true;
        }
    }
    Ok((shared, extra))
}

fn write_raw(target: &Path, pin: &str, tree: &Tree) -> Result<(), SyncError> {
    let stages = target.join("solidsync");
    let dir = stages.join(pin);
    for parent in [target, &stages, &dir] {
        ensure_directory(parent)?;
    }
    let raw = dir.join("raw");
    let replace = match fs::symlink_metadata(&raw) {
        Ok(meta) if meta.is_dir() => {
            let (shared, extra) = verify_raw(&raw, Path::new(""), tree)?;
            if shared == tree.len() && !extra { return Ok(()); }
            true
        }
        Ok(_) => return Err(format!("C1: expected directory at {}", raw.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(fs_error(&raw, e)),
    };
    let pid = std::process::id();
    let tmp = dir.join(format!(".raw-{pid}"));
    let old = dir.join(format!(".raw-old-{pid}"));
    fs::create_dir(&tmp).map_err(|e| format!("C1: create fresh raw stage: {e}"))?;
    let publish = || -> Result<(), SyncError> {
        for (path, bytes) in tree {
            files::write(&tmp, path, bytes).map_err(|e| format!("C1: write fresh raw stage: {e}"))?;
        }
        if replace {
            fs::rename(&raw, &old).map_err(|e| format!("C1: park old raw stage: {e}"))?;
        }
        if let Err(error) = fs::rename(&tmp, &raw) {
            if replace {
                fs::rename(&old, &raw).map_err(|e| format!("C1: publish raw stage: {error}; restore {}: {e}", old.display()))?;
            }
            return Err(format!("C1: publish raw stage: {error}"));
        }
        Ok(())
    };
    if let Err(error) = publish() {
        fs::remove_dir_all(&tmp).map_err(|e| format!("{error}; remove fresh stage: {e}"))?;
        return Err(error);
    }
    if replace { fs::remove_dir_all(&old).map_err(|e| format!("C1: remove old raw stage: {e}"))?; }
    Ok(())
}

pub fn resolve(upstream: &Upstream, pin: &str) -> Result<String, SyncError> {
    if !full_sha(pin) { return Err("expected a full hexadecimal commit id for --pin".into()); }
    [&upstream.old, &upstream.new].into_iter().find(|id| pin.eq_ignore_ascii_case(id)).cloned()
        .ok_or_else(|| format!("pin {pin} is outside the pack"))
}

pub fn write_upstream_diffs(upstream: &Upstream, crates: &[CrateSpec], out: &Path) -> Result<(), SyncError> {
    for spec in crates {
        let mut diff = Vec::new();
        if upstream.old != upstream.new {
            let paths: Vec<_> = spec.copy.iter().map(|p| format!("{}/{p}", spec.upstream)).collect();
            // A stopped round can reach this before staging. Apply the same copy and
            // deny checks to both sides, allowing an added or deleted path to be absent.
            for pin in [&upstream.old, &upstream.new] {
                let listing = git(upstream, &["ls-tree", "-rz", pin, "--"], &paths)?;
                inventory(&listing, &paths, &upstream.deny, 0)?;
            }
            diff = git(upstream, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--no-renames",
                &upstream.old, &upstream.new, "--"], &paths)?;
        }
        files::write(out, &format!("upstream-diff/{}.diff", spec.dest), &diff)?;
    }
    Ok(())
}

pub fn metadata(upstream: &Upstream, resolved: &str) -> Result<(String, String), SyncError> {
    let out = git(upstream, &["log", "-1", "--first-parent", "--format=%cI%x00%s", resolved, "--"], &[])?;
    let text = str::from_utf8(&out).map_err(|e| e.to_string())?.strip_suffix('\n').ok_or("invalid git log output")?;
    let (date, subject) = text.split_once('\0').ok_or("missing commit metadata")?;
    Ok((date.into(), subject.into()))
}

pub fn stage_at(upstream: &Upstream, resolved: &str, table: &Table, persist: bool) -> Result<Tree, SyncError> {
    let copy = table.copy_set();
    let listing = git(upstream, &["ls-tree", "-rz", resolved, "--"], &copy)?;
    let expected = inventory(&listing, &copy, &table.deny, table.expect.c1_each_path_min)?;
    let archive = git(upstream, &["archive", "--format=tar", resolved, "--"], &copy)?;
    let tree = unpack(&archive, resolved, &copy, &table.deny, expected)?;
    if persist { write_raw(Path::new("target"), resolved, &tree)?; }
    Ok(tree)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_new_copy_set_at_the_same_pin_replaces_the_raw_stage() {
        let temp = Scratch::new(&std::env::temp_dir(), "raw-copy-set").unwrap();
        let pin = "1111111111111111111111111111111111111111";
        let raw = temp.0.join("solidsync").join(pin).join("raw");
        let a = Tree::from([("a".into(), b"kept".to_vec())]);
        let mut expanded = a.clone();
        expanded.insert("b/source".into(), b"new".to_vec());
        write_raw(&temp.0, pin, &a).unwrap();
        write_raw(&temp.0, pin, &expanded).unwrap();
        assert_eq!(fs::read(raw.join("a")).unwrap(), b"kept");
        assert_eq!(fs::read(raw.join("b/source")).unwrap(), b"new");
        write_raw(&temp.0, pin, &a).unwrap();
        assert_eq!(fs::read(raw.join("a")).unwrap(), b"kept");
        assert!(!raw.join("b").exists());
        fs::write(raw.join("a"), b"changed").unwrap();
        assert!(write_raw(&temp.0, pin, &a).unwrap_err().contains("existing raw file differs: a"));
        assert_eq!(fs::read(raw.join("a")).unwrap(), b"changed");
    }

    // Both advertised commits are shallow roots. The parent of old is absent
    // from the bundle, just as it is in a pack built in a depth-one store.
    pub(crate) fn fixture_pack(pack: &Path) -> (String, String, String) {
        pack_with_file(pack, "file", ["parent", "old", "new"])
    }

    pub(crate) fn pack_with_file(pack: &Path, name: &str, versions: [&str; 3]) -> (String, String, String) {
        files::directory(pack).unwrap();
        let git = |args: &[&str]| {
            let out = crate::patch::git(pack, args).unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q", "--template="]);
        for version in versions {
            fs::write(pack.join(name), version).unwrap();
            git(&["add", name]);
            git(&["-c", "commit.gpgsign=false", "-c", "user.name=solidsync", "-c", "user.email=solidsync@example.invalid",
                "commit", "-qm", "fixture upstream subject"]);
        }
        let ids = git(&["rev-parse", "HEAD^^", "HEAD^", "HEAD", "HEAD^^{tree}", "HEAD^{tree}"]);
        let mut ids = ids.lines();
        let (third, old, new) = (ids.next().unwrap(), ids.next().unwrap(), ids.next().unwrap());
        let (old_tree, new_tree) = (ids.next().unwrap(), ids.next().unwrap());
        for pin in [old, new] { git(&["update-ref", &format!("refs/pins/{pin}"), pin]); }
        fs::write(pack.join(".git/shallow"), format!("{old}\n{new}\n")).unwrap();
        git(&["bundle", "create", "pins.bundle", &format!("refs/pins/{old}"), &format!("refs/pins/{new}")]);
        fs::write(pack.join("pack.txt"), format!("old {old} {old_tree}\nnew {new} {new_tree}\n")).unwrap();
        (old.into(), new.into(), third.into())
    }

    #[test]
    fn a_pack_opens_and_names_its_pins() {
        let temp = Scratch::new(&std::env::temp_dir(), "solidsync-pack").unwrap();
        let pack = temp.0.join("pack");
        let (old, new, third) = fixture_pack(&pack);
        let upstream = open_pack(&pack, &temp.0).unwrap();
        assert_eq!(resolve(&upstream, &old).unwrap(), old);
        assert_eq!(resolve(&upstream, &new).unwrap(), upstream.new);
        assert!(resolve(&upstream, &third).unwrap_err().contains("outside the pack"));
        assert!(resolve(&upstream, &new[..12]).is_err());
        let manifest = fs::read_to_string(pack.join("pack.txt")).unwrap();
        let old_tree = manifest.split_whitespace().nth(2).unwrap();
        fs::write(pack.join("pack.txt"), manifest.replace(old_tree, &new)).unwrap();
        assert!(open_pack(&pack, &temp.0).err().unwrap().contains("tree hash mismatch"));

        let single = crate::patch::git(&pack, &["bundle", "create", "pins.bundle", &format!("refs/pins/{new}")]).unwrap();
        assert!(single.status.success(), "{}", String::from_utf8_lossy(&single.stderr));
        let same = manifest.lines().nth(1).unwrap().strip_prefix("new ").unwrap();
        fs::write(pack.join("pack.txt"), format!("old {same}\nnew {same}\n")).unwrap();
        let single = open_pack(&pack, &temp.0).unwrap();
        assert_eq!(resolve(&single, &new).unwrap(), new);
        assert!(resolve(&single, &old).is_err());
    }

    #[test]
    fn staging_refuses_symlinks_and_brand_paths() {
        let copy = vec!["crate/src/".to_owned()];
        let deny = Deny {
            names: vec!["assets".into(), "LICENSE-BRAND".into()], directories: vec!["crates/look".into()],
            extensions: ["svg", "png", "ico", "icns", "ttf", "otf"].map(String::from).into(),
        };
        for (path, kind, rule) in [
            ("crate/src/link", b'2', "C1"), ("crate/src/assets", b'5', "C2"),
            ("crate/src/crates/look/design", b'5', "C2"), ("crate/src/LICENSE-BRAND", b'0', "C2"),
            ("crate/src/face.otf", b'0', "C2"), ("crate/src/a/../x", b'0', "C1"),
            ("other/file", b'0', "C1"), ("crate/src/device", b'3', "C1"),
        ] {
            let error = checked_entry(path, kind, &copy, &deny).unwrap_err();
            assert!(error.contains(rule) && error.contains(path), "{error}");
        }
        for ext in ["svg", "png", "ico", "icns", "ttf", "otf"] {
            assert!(checked_entry(&format!("crate/src/icon.{ext}"), b'0', &copy, &deny).is_err());
        }
        assert!(checked_entry("crate/src/lib.rs", b'0', &copy, &deny).is_ok());
        assert!(checked_entry("crate", b'5', &copy, &deny).is_ok());
        assert!(inventory(b"120000 blob unused\tcrate/src/link\0", &copy, &deny, 1).unwrap_err().contains("symlink"));
        let expected = inventory(b"100644 blob unused\tcrate/src/lib.rs\0", &copy, &deny, 1).unwrap();
        assert!(unpack(&[0; 1024], "", &copy, &deny, expected).unwrap_err().contains("omitted crate/src/lib.rs"));
    }
}
