use crate::files::{self, Scratch};
use crate::notices::{self, Changes};
use crate::table::{CrateSpec, Tree};
use makepad_core_util::sha256::sha256_hex;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

#[derive(Clone)]
struct Patch {
    number: String,
    name: String,
    pin: String,
    why: String,
    guard: String,
    upstreamable: String,
    files: BTreeMap<String, (String, String)>,
    diff: Vec<u8>,
}

fn number_name(number: &str, name: &str) -> Result<(), String> {
    if number.len() != 4 || !number.bytes().all(|b| b.is_ascii_digit()) || name.is_empty()
        || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    { return Err("expected a four-digit patch number and a lowercase descriptive name".into()); }
    Ok(())
}

fn digest(bytes: Option<&Vec<u8>>) -> String {
    bytes.map_or_else(|| "-".into(), |b| sha256_hex(b))
}

fn commit(pin: &str) -> bool { pin.len() == 40 && pin.bytes().all(|b| b.is_ascii_hexdigit()) }

impl Patch {
    fn filename(&self) -> String { format!("{}-{}.patch", self.number, self.name) }

    fn header_fields(name: &str, lines: &mut std::str::Lines<'_>) -> Result<Self, String> {
        let mut field = |key: &str| -> Result<String, String> {
            lines.next().and_then(|l| l.strip_prefix(key)).filter(|s| !s.trim().is_empty())
                .map(String::from).ok_or_else(|| format!("{name}: expected {key}"))
        };
        let id = field("Solidsync-Patch: ")?;
        let (number, slug) = id.split_once(' ').ok_or("missing patch name")?;
        number_name(number, slug)?;
        let patch_pin = field("Refreshed-At: ")?;
        let why = field("Why: ")?;
        let guard = field("Guard: ")?;
        let upstreamable = field("Upstreamable: ")?;
        if !commit(&patch_pin) || !matches!(upstreamable.split_once(": "), Some(("yes" | "no", note)) if !note.trim().is_empty()) {
            return Err(format!("{name}: invalid Refreshed-At or Upstreamable"));
        }
        Ok(Self { number: number.into(), name: slug.into(), pin: patch_pin, why, guard, upstreamable,
            files: BTreeMap::new(), diff: Vec::new() })
    }

    fn parse(name: &str, data: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(data).map_err(|e| format!("{name}: {e}"))?;
        let (header, diff) = text.split_once("\n---\n").ok_or("missing patch header separator")?;
        let mut lines = header.lines();
        let mut p = Self::header_fields(name, &mut lines)?;
        let mut paths = BTreeMap::new();
        for line in lines {
            let (path, hashes) = line.strip_prefix("Files: ").and_then(|l| l.split_once(" base=")).ok_or("expected Files header")?;
            files::local(path)?;
            let (base, result) = hashes.split_once(" result=").ok_or("missing result hash")?;
            if matches!(path, "LICENSE" | "NOTICE" | "ATTRIBUTION.md")
                || result == "-" && matches!(path, "Cargo.toml" | "src/lib.rs" | "build.rs")
            {
                return Err(format!("{name}: patch would change legal text or delete a required crate file: {path}"));
            }
            if [base, result].iter().any(|s| *s != "-" && !(s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))) {
                return Err(format!("{name}: invalid file hash for {path}"));
            }
            if paths.insert(path.into(), (base.into(), result.into())).is_some() {
                return Err(format!("{name}: duplicate file {path}"));
            }
        }
        p.files = paths;
        p.diff = diff.as_bytes().into();
        if p.filename() != name || p.files.is_empty() { return Err(format!("{name}: filename/header mismatch or no files")); }
        Ok(p)
    }

    fn header(&self) -> String {
        format!("Solidsync-Patch: {} {}\nRefreshed-At: {}\nWhy: {}\nGuard: {}\nUpstreamable: {}\n",
            self.number, self.name, self.pin, self.why, self.guard, self.upstreamable)
    }

    fn encode(&self) -> Vec<u8> {
        let mut s = self.header();
        for (path, (base, result)) in &self.files { s.push_str(&format!("Files: {path} base={base} result={result}\n")); }
        s.push_str("---\n");
        let mut bytes = s.into_bytes();
        bytes.extend_from_slice(&self.diff);
        bytes
    }
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<Output, String> {
    // Git must resolve the stage on its own filesystem before any command
    // (especially init). A virtual process cwd is insufficient for native Git.
    let dir = dir.canonicalize().map_err(|e| files::error(dir, e))?;
    let output = Command::new("git").arg("-C").arg(&dir)
        .env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE")
        .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap())
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_ATTR_NOSYSTEM", "1")
        .args(["-c", "core.autocrlf=false", "-c", "core.hooksPath=/dev/null"])
        .env("LC_ALL", "C").args(args).output().map_err(|e| format!("git {}: {e}", args[0]))?;
    if !output.status.success() && String::from_utf8_lossy(&output.stderr).contains("cannot change to") {
        return Err(format!("solidsync must run from a real checkout: git cannot see {} (is it served by a VFS?)", dir.display()));
    }
    Ok(output)
}

fn success(out: Output, action: &str) -> Result<Vec<u8>, String> {
    if out.status.success() { Ok(out.stdout) } else {
        Err(format!("{action}: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

fn owned(spec: &CrateSpec, path: &str) -> bool {
    path.starts_with("src/") || path == "Cargo.toml"
        || path == "build.rs" && spec.copy.iter().any(|f| f == path)
}

fn selection(tree: &Tree, spec: &CrateSpec, p: &Patch) -> Tree {
    p.files.keys().filter_map(|path| tree.get(&format!("{}/{path}", spec.dest))
        .map(|b| (path.to_owned(), b.clone()))).collect()
}

fn matches(tree: &Tree, p: &Patch, reverse: bool) -> bool {
    p.files.iter().all(|(path, (base, result))| {
        digest(tree.get(path)) == *if reverse { result } else { base }
    })
}

fn apply(dir: &Path, p: &Patch, before: &Tree, reverse: bool) -> Result<Tree, String> {
    let scratch = Scratch::new(&dir.join("ruled"), "apply")?;
    let repo = &scratch.0;
    success(git(repo, &["init", "-q", "--template="])?, "git init")?;
    // Keep the input outside the worktree so no diff can address it.
    let input = Scratch::new(dir, "diff")?;
    files::write(&input.0, "patch", &p.diff)?;
    let patchfile = input.0.join("patch").canonicalize().map_err(|e| e.to_string())?;
    let path = patchfile.to_str().ok_or("non-UTF-8 stage path")?;
    for (name, bytes) in before { files::write(repo, name, bytes)?; }
    // Refuse modes and renames which cannot be represented by a Tree of blobs.
    let summary = success(git(repo, &["apply", "--summary", path])?, "git apply --summary")?;
    for line in String::from_utf8_lossy(&summary).lines() {
        if !line.starts_with(" create mode 100644 ") && !line.starts_with(" delete mode 100644 ") {
            return Err(format!("patch {}: unsupported change: {line}", p.number));
        }
    }
    let stat = success(git(repo, &["apply", "--numstat", "-z", path])?, "git apply --numstat")?;
    let mut names = BTreeSet::new();
    for rec in stat.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let name = std::str::from_utf8(rec).map_err(|e| e.to_string())?.splitn(3, '\t').nth(2).ok_or("invalid patch numstat")?;
        if !p.files.contains_key(name) || !names.insert(name.to_owned()) {
            return Err(format!("patch {}: undeclared or repeated file {name}", p.number));
        }
    }
    let mut args = vec!["apply", "--whitespace=nowarn"];
    if reverse { args.push("--reverse"); }
    let mut check = args.clone();
    check.extend(["--check", path]);
    success(git(repo, &check)?, "git apply --check")?;
    args.push(path);
    success(git(repo, &args)?, "git apply")?;
    let mut after = Tree::new();
    for (name, (base, result)) in &p.files {
        let data = files::read_file(&files::checked(repo, name)?)?;
        if data.as_ref() == before.get(name) { return Err(format!("patch {} left {name} unchanged", p.number)); }
        let expected = if reverse { base } else { result };
        if digest(data.as_ref()) != *expected { return Err(format!("patch {}: {} hash mismatch for {name}",
            p.number, if reverse { "base" } else { "result" })); }
        if let Some(bytes) = data { after.insert(name.clone(), bytes); }
    }
    Ok(after)
}

fn diff(dir: &Path, before: &Tree, after: &Tree) -> Result<(BTreeMap<String, (String, String)>, Vec<u8>), String> {
    let scratch = Scratch::new(dir, "diff")?;
    let mut records = BTreeMap::new();
    let mut diff = Vec::new();
    for path in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        let (old, new) = (before.get(path), after.get(path));
        if old == new { continue; }
        let (a, b) = (format!("a/{path}"), format!("b/{path}"));
        if let Some(bytes) = old { files::write(&scratch.0, &a, bytes)?; }
        if let Some(bytes) = new { files::write(&scratch.0, &b, bytes)?; }
        let output = git(&scratch.0, &["diff", "--no-index", "--no-renames", "--no-ext-diff", "--no-textconv",
            "--no-color", "--no-prefix", "--", if old.is_some() { &a } else { "/dev/null" },
            if new.is_some() { &b } else { "/dev/null" }])?;
        if output.status.code() != Some(1) || !output.stderr.is_empty() {
            return Err(format!("generating diff for {path}: {}", String::from_utf8_lossy(&output.stderr)));
        }
        diff.extend(output.stdout);
        records.insert(path.clone(), (digest(old), digest(new)));
    }
    Ok((records, diff))
}

fn without_notice(mut bytes: Vec<u8>, expected: &str, path: &str) -> Result<Vec<u8>, String> {
    if sha256_hex(&bytes) == expected { return Ok(bytes); }
    let source = std::str::from_utf8(&bytes).map_err(|e| format!("{path}: {e}"))?;
    let line = source.strip_suffix('\n').and_then(|text| text.rsplit('\n').next()).unwrap_or("");
    if ["// ", "# ", "<!-- "].iter().any(|p| line.strip_prefix(p)
        .is_some_and(|s| s.starts_with("Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): "))) {
        bytes.truncate(bytes.len() - line.len() - 1);
        if sha256_hex(&bytes) == expected { return Ok(bytes); }
        if bytes.ends_with(b"\n") { bytes.pop(); }
        if sha256_hex(&bytes) == expected { return Ok(bytes); }
    }
    Err(format!("installed result hash mismatch: {path}"))
}

fn replace(tree: &mut Tree, spec: &CrateSpec, p: &Patch, after: &Tree) {
    for path in p.files.keys() {
        let key = format!("{}/{path}", spec.dest);
        match after.get(path) {
            Some(bytes) => { tree.insert(key, bytes.clone()); }
            None => { tree.remove(&key); }
        }
    }
}

struct Base { krate: usize, before: Tree, after: Tree }

fn reconstruct(dir: &Path, crates: &[CrateSpec], head: &BTreeMap<String, (&[u8], Patch)>,
    installed: &mut impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Result<BTreeMap<String, Base>, String> {
    let mut old = Tree::new();
    let mut loaded = BTreeSet::new();
    let mut bases = BTreeMap::new();
    for (number, (_, p)) in head.iter().rev() {
        let mut candidates = Vec::new();
        for (i, spec) in crates.iter().enumerate() {
            let mut after = Tree::new();
            let mut valid = true;
            for (name, (_, hash)) in &p.files {
                if !owned(spec, name) { valid = false; break; }
                let path = format!("{}/{name}", spec.dest);
                if loaded.insert(path.clone()) {
                    if let Some(bytes) = installed(&path)? { old.insert(path.clone(), bytes); }
                }
                match old.get(&path) {
                    Some(bytes) => match without_notice(bytes.clone(), hash, &path) {
                        Ok(data) => { after.insert(name.clone(), data); }
                        Err(_) => { valid = false; break; }
                    },
                    None if hash == "-" => (),
                    None => { valid = false; break; }
                }
            }
            if valid { candidates.push((i, after)); }
        }
        if candidates.len() != 1 { return Err(format!("patch {}: installed result hashes must match exactly one crate ({})", p.number, p.files.keys().cloned().collect::<Vec<_>>().join(", "))); }
        let (krate, after) = candidates.pop().unwrap();
        let before = apply(dir, p, &after, true)?;
        replace(&mut old, &crates[krate], p, &before);
        bases.insert(number.clone(), Base { krate, before, after });
    }
    Ok(bases)
}

#[derive(PartialEq, Eq)]
enum MergeSource { Head, ResolvedWork }

fn merge(dir: &Path, current: &Tree, before: &Tree, after: &Tree, source: MergeSource) -> Result<(Tree, Vec<String>), String> {
    let mut merged = Tree::new();
    let mut conflicts = Vec::new();
    let scratch = Scratch::new(dir, "merge")?;
    for path in before.keys().chain(after.keys()).chain(current.keys()).collect::<BTreeSet<_>>() {
        let (new, before, after) = (current.get(path), before.get(path), after.get(path));
        let result = if new == before { after.cloned() }
        else if before == after || source == MergeSource::ResolvedWork && new == after { new.cloned() }
        else {
            for (name, bytes) in [("new", new), ("before", before), ("after", after)] {
                fs::write(scratch.0.join(name), bytes.map_or(&[][..], Vec::as_slice)).map_err(|e| e.to_string())?;
            }
            let out = git(&scratch.0, &["merge-file", "-p", "-L", "new upstream", "-L", "installed base", "-L", "installed patch",
                "new", "before", "after"])?;
            match out.status.code() {
                Some(0) if new.is_some() && before.is_some() && after.is_some()
                    && (source == MergeSource::ResolvedWork || new != after && new != Some(&out.stdout)) => Some(out.stdout),
                Some(0..=127) => {
                    let bytes = if out.status.success() {
                        let mut marked = b"<<<<<<< new upstream\n".to_vec();
                        for (body, label) in [(new, &b"=======\n"[..]), (after, &b">>>>>>> installed patch\n"[..])] {
                            if let Some(data) = body { marked.extend_from_slice(data); }
                            if !marked.ends_with(b"\n") { marked.push(b'\n'); }
                            marked.extend_from_slice(label);
                        }
                        marked
                    } else { out.stdout };
                    conflicts.push(path.to_owned());
                    Some(bytes)
                }
                _ => return Err(format!("git merge-file {path}: {}", String::from_utf8_lossy(&out.stderr))),
            }
        };
        if let Some(bytes) = result { merged.insert(path.clone(), bytes); }
    }
    Ok((merged, conflicts))
}

#[derive(Debug, PartialEq, Eq)]
pub enum State { Applied, Refreshed, Conflict(Vec<String>), Blocked(String), Stale }

#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub file: String,
    pub state: State,
    pub same_change: Option<bool>,
}

pub struct Applied {
    pub patches: Tree,
    pub rows: Vec<Row>,
    tainted: BTreeMap<String, String>,
}

impl Applied {
    pub fn ensure_clean(&self) -> Result<(), String> {
        let mut re_port = Vec::new();
        let mut blocked = Vec::new();
        for row in &self.rows {
            match &row.state {
                State::Conflict(_) | State::Stale => re_port.push(row.file.as_str()),
                State::Blocked(root) => blocked.push(format!("{} ({root})", row.file)),
                State::Applied | State::Refreshed => (),
            }
        }
        if re_port.is_empty() && blocked.is_empty() { return Ok(()); }
        let blocked = if blocked.is_empty() { "none".into() } else { blocked.join(", ") };
        Err(format!("HAND BACK: {} patch(es) need a re-port: {}; blocked: {blocked}", re_port.len(), re_port.join(", ")))
    }
}

// Queue filenames are relative to sync/patches, source paths to dest_root.
pub struct Queue<'a> {
    pub working: &'a Tree,
    pub head: &'a Tree,
}

fn parse_queue(patches: &Tree) -> Result<BTreeMap<String, (&[u8], Patch)>, String> {
    let mut queue = BTreeMap::new();
    for (name, data) in patches {
        let p = Patch::parse(name, data)?;
        if let Some((_, previous)) = queue.insert(p.number.clone(), (data.as_slice(), p)) {
            return Err(format!("duplicate patch {}", previous.number));
        }
    }
    Ok(queue)
}

// A Tree in a work directory uses crate-relative keys in memory and
// destination-relative paths on disk, just like the patch and installed tree.
struct Work {
    patch: Patch,
    base: Tree,
    edited: Tree,
    identity: String,
}

fn identity(pin: &str, p: &Patch, spec: &CrateSpec, base: &Tree) -> String {
    let mut record = format!("{pin} {}\n", p.filename());
    for (path, bytes) in base {
        writeln!(record, "{} {}/{path}", sha256_hex(bytes), spec.dest).unwrap();
    }
    sha256_hex(record.as_bytes())
}

fn read_text(root: &Path, path: &str) -> Result<String, String> {
    let bytes = files::read_file(&files::checked(root, path)?)?.ok_or_else(|| format!("missing {path}"))?;
    String::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))
}

fn patchable<'a>(crates: &'a [CrateSpec], path: &str) -> Result<(&'a CrateSpec, String), String> {
    files::local(path)?;
    for spec in crates {
        if let Some(rel) = path.strip_prefix(&format!("{}/", spec.dest)) {
            if owned(spec, rel) { return Ok((spec, rel.into())); }
        }
    }
    Err(format!("cannot patch {path}"))
}

fn marked(tree: &Tree) -> Vec<String> {
    tree.iter().filter(|(_, bytes)| bytes.split(|&b| b == b'\n').any(|line| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        line == b"<<<<<<< new upstream" || line == b">>>>>>> installed patch"
    })).map(|(path, _)| path.clone()).collect()
}

impl Work {
    fn read<'a>(path: &Path, number: &str, crates: &'a [CrateSpec]) -> Result<(Self, &'a CrateSpec), String> {
        let header = read_text(path, "header")?;
        let mut lines = header.lines();
        let patch = Patch::header_fields("work header", &mut lines)?;
        if lines.next().is_some() || patch.number != number { return Err(format!("invalid work/{number}/header")); }
        let identity = read_text(path, ".solidsync-base")?;
        if identity.len() != 64 || !identity.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("invalid work/{number}/.solidsync-base"));
        }
        // The destination directory also identifies the crate of an empty base
        // (a new file) or an empty result (a deletion).
        let mut owners = crates.iter().filter(|spec| path.join("base").join(&spec.dest).is_dir());
        let spec = owners.next().ok_or("missing crate directory in patch base")?;
        if owners.next().is_some() { return Err("a patch must change files in exactly one crate".into()); }
        let read = |side: &str| -> Result<Tree, String> {
            let mut entries = Tree::new();
            files::collect(path, side, &mut entries)?;
            if !path.join(side).is_dir() { return Err(format!("missing work/{number}/{side} directory")); }
            let prefix = format!("{side}/{}/", spec.dest);
            let mut tree = Tree::new();
            for (name, data) in entries {
                let rel = name.strip_prefix(&prefix).filter(|rel| owned(spec, rel))
                    .ok_or_else(|| format!("file outside patchable paths in {}: {name}", spec.dest))?;
                tree.insert(rel.to_owned(), data);
            }
            Ok(tree)
        };
        let base = read("base")?;
        let edited = read("tree")?;
        Ok((Self { patch, base, edited, identity }, spec))
    }

    fn publish(&self, path: &Path, spec: &CrateSpec, previous: Option<&str>) -> Result<(), String> {
        let root = path.parent().unwrap();
        let fresh = Scratch::new(root, "seed")?;
        for (side, tree) in [("base", &self.base), ("tree", &self.edited)] {
            files::directory(&fresh.0.join(side).join(&spec.dest))?;
            for (name, bytes) in tree { files::write(&fresh.0, &format!("{side}/{}/{name}", spec.dest), bytes)?; }
        }
        files::write(&fresh.0, "header", self.patch.header().as_bytes())?;
        files::write(&fresh.0, ".solidsync-base", self.identity.as_bytes())?;
        let mut archive = None;
        if let Some(old) = previous {
            let name = format!(".archive/{}-{}", self.patch.number, &old[..8]);
            let first = files::checked(root, &name)?;
            files::directory(first.parent().unwrap())?;
            let mut target = first;
            let mut n = 1;
            while target.try_exists().map_err(|e| files::error(&target, e))? {
                target = files::checked(root, &format!("{name}-{n}"))?;
                n += 1;
            }
            fs::rename(path, &target).map_err(|e| files::error(path, e))?;
            archive = Some(target);
        } else if path.try_exists().map_err(|e| files::error(path, e))? {
            return Err(format!("work/{} already exists", self.patch.number));
        }
        if let Err(e) = fs::rename(&fresh.0, path) {
            if let Some(old) = archive { fs::rename(&old, path).map_err(|e| files::error(&old, e))?; }
            return Err(files::error(path, e));
        }
        Ok(())
    }

    fn seed(path: &Path, pin: &str, mut patch: Patch, spec: &CrateSpec, base: Tree, edited: Tree) -> Result<(), String> {
        patch.pin = pin.into();
        let identity = identity(pin, &patch, spec, &base);
        Self { patch, base, edited, identity }.publish(path, spec, None)
    }

    fn make(&self, dir: &Path, pin: &str, current: &Tree) -> Result<Patch, String> {
        let mut p = self.patch.clone();
        p.pin = pin.into();
        (p.files, p.diff) = diff(dir, current, &self.edited)?;
        if p.files.is_empty() { return Err(format!("patch {} has no changed files", p.number)); }
        let p = Patch::parse(&p.filename(), &p.encode())?;
        apply(dir, &p, current, false)?;
        Ok(p)
    }
}

enum FromWork { Marked(Vec<String>), Made(Patch), Reseeded { clean: bool } }

#[derive(PartialEq, Eq)]
enum WorkMode { Sync, Save }

// Keep both sides in memory through a re-seed: the caller can finish a clean
// merge at this turn without opening the directory or replaying the queue.
fn from_work(dir: &Path, path: &Path, work: &mut Work, pin: &str, spec: &CrateSpec,
    current: &Tree, original: Option<&Patch>, mode: WorkMode) -> Result<FromWork, String> {
    let markers = marked(&work.edited);
    if !markers.is_empty() { return Ok(FromWork::Marked(markers)); }
    // An editor can bring an existing source file into the patch. It belongs
    // in the diff against current, but was outside the original seed's hash.
    let added_to_scope = |path: &String| !work.base.contains_key(path)
        && original.is_some_and(|p| !p.files.contains_key(path));
    let initial;
    let expected = if current.keys().any(added_to_scope) {
        initial = current.iter().filter(|(path, _)| !added_to_scope(path)).map(|(p, b)| (p.clone(), b.clone())).collect();
        &initial
    } else { current };
    let id = identity(pin, &work.patch, spec, expected);
    if work.identity == id {
        if work.base != *expected { return Err(format!("work/{}/base differs from its identity", work.patch.number)); }
        return work.make(dir, pin, current).map(FromWork::Made);
    }
    if mode == WorkMode::Save {
        return Err(format!("work/{} is on an older base: run sync, which re-seeds it", work.patch.number));
    }
    let (merged, conflicts) = merge(dir, expected, &work.base, &work.edited, MergeSource::ResolvedWork)?;
    let old = std::mem::replace(&mut work.identity, id);
    work.patch.pin = pin.into();
    work.base = expected.clone();
    work.edited = merged;
    work.publish(path, spec, Some(&old))?;
    Ok(FromWork::Reseeded { clean: conflicts.is_empty() && marked(&work.edited).is_empty() })
}

fn atomic_write(root: &Path, name: &str, data: &[u8]) -> Result<(), String> {
    let path = files::checked(root, name)?;
    let tmp = Scratch::new(path.parent().unwrap(), "write")?;
    files::write(&tmp.0, "file", data)?;
    fs::rename(tmp.0.join("file"), &path).map_err(|e| files::error(&path, e))
}

type Lines = BTreeMap<String, BTreeMap<String, usize>>;

fn changed_lines(dir: &Path, p: &Patch) -> Result<Lines, String> {
    // Git supplies the real path (including quoted names) and the exact
    // counts. Inside a hunk even "---" and "+++" can be source lines.
    let tmp = Scratch::new(dir, "lines")?;
    files::write(&tmp.0, "patch", &p.diff)?;
    let stat = success(git(&tmp.0, &["apply", "--numstat", "-z", "patch"])?, "git apply --numstat")?;
    let mut diff = std::str::from_utf8(&p.diff).map_err(|e| e.to_string())?.split_terminator('\n');
    let mut result = Lines::new();
    for rec in stat.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let rec = std::str::from_utf8(rec).map_err(|e| e.to_string())?;
        let mut fields = rec.splitn(3, '\t');
        let mut count = || fields.next().and_then(|v| v.parse::<usize>().ok()).ok_or("invalid text diff numstat");
        let (mut plus, mut minus) = (count()?, count()?);
        let path = fields.next().ok_or("missing diff path")?;
        let lines = result.entry(path.into()).or_default();
        let mut hunk = false;
        while plus > 0 || minus > 0 {
            let line = diff.next().ok_or("truncated patch hunk")?;
            if line.starts_with("@@ ") { hunk = true; continue; }
            if !hunk { continue; }
            let count = match line.as_bytes().first() {
                Some(b'+') => &mut plus,
                Some(b'-') => &mut minus,
                _ => continue,
            };
            *count = count.checked_sub(1).ok_or("patch hunk exceeds numstat")?;
            *lines.entry(line.into()).or_default() += 1;
        }
    }
    Ok(result)
}

fn comparison(dir: &Path, head: Option<&Patch>, p: &Patch) -> Result<(bool, String), String> {
    let mut evidence = String::new();
    let mut same = head.is_some_and(|h| h.files.keys().eq(p.files.keys()));
    if let Some(old) = head {
        for (a, b) in old.header().lines().zip(p.header().lines()) {
            if a != b && !a.starts_with("Refreshed-At: ") {
                writeln!(evidence, "only HEAD: {a}\nonly saved: {b}").unwrap();
                same = false;
            }
        }
    } else { evidence.push_str("new patch (absent from HEAD)\n"); }
    let before = head.map(|old| changed_lines(dir, old)).transpose()?.unwrap_or_default();
    let after = changed_lines(dir, p)?;
    for path in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        writeln!(evidence, "{path}").unwrap();
        if !before.contains_key(path) || !after.contains_key(path) {
            same = false;
            writeln!(evidence, "  Files: only {}", if before.contains_key(path) { "HEAD" } else { "saved" }).unwrap();
        }
        let empty = BTreeMap::new();
        let a = before.get(path).unwrap_or(&empty);
        let b = after.get(path).unwrap_or(&empty);
        for (label, left, right) in [("HEAD", a, b), ("saved", b, a)] {
            let mut counts = [0, 0];
            let mut body = String::new();
            for (line, n) in left {
                let only = n.saturating_sub(*right.get(line).unwrap_or(&0));
                counts[usize::from(line.starts_with('-'))] += only;
                for _ in 0..only { writeln!(body, "{line}").unwrap(); }
            }
            same &= counts == [0, 0];
            writeln!(evidence, "  only {label}: +{} -{}", counts[0], counts[1]).unwrap();
            evidence.push_str(&body);
        }
    }
    Ok((same, evidence))
}

fn check_paths(head: Option<&Patch>, working: Option<&Patch>, p: &Patch, files_changed: bool) -> Result<(), String> {
    if !files_changed && head.is_some_and(|old| old.files.keys().ne(p.files.keys()))
        && !working.is_some_and(|old| old.files.keys().eq(p.files.keys()))
    { return Err(format!("patch {}: changed Files set; use patch save --files-changed", p.number)); }
    Ok(())
}

fn work_numbers(work: &Path) -> Result<BTreeSet<String>, String> {
    files::checked(work, ".archive")?;
    let entries = match fs::read_dir(work) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(files::error(work, e)),
    };
    let mut numbers = BTreeSet::new();
    for entry in entries {
        let entry = entry.map_err(|e| files::error(work, e))?;
        let name = entry.file_name().into_string().map_err(|_| "non-UTF-8 patch work directory")?;
        if name == ".solidsync-base" { return Err("move the old whole-tree work directory aside before syncing".into()); }
        if name.starts_with('.') { continue; }
        number_name(&name, "work")?;
        if !entry.file_type().map_err(|e| files::error(&entry.path(), e))?.is_dir() {
            return Err(format!("expected directory: work/{name}"));
        }
        numbers.insert(name);
    }
    Ok(numbers)
}

fn current_files(files: &Tree, spec: &CrateSpec, paths: &BTreeSet<String>) -> Tree {
    paths.iter().filter_map(|path| files.get(&format!("{}/{path}", spec.dest)).map(|v| (path.clone(), v.clone()))).collect()
}

pub fn run(dir: &Path, pin: &str, crates: &[CrateSpec], files: &mut Tree, queue: Queue<'_>, changes: &mut Changes,
    work: &Path, installed: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Result<Applied, String> {
    run_until(dir, pin, crates, files, queue, changes, Some(work), None, installed)
}

// Historical verification uses only the committed queue, even if the old
// pin still has editable work from an earlier sync.
pub fn replay(dir: &Path, pin: &str, crates: &[CrateSpec], files: &mut Tree, queue: Queue<'_>, changes: &mut Changes,
    installed: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Result<Applied, String> {
    run_until(dir, pin, crates, files, queue, changes, None, None, installed)
}

fn run_until(dir: &Path, pin: &str, crates: &[CrateSpec], files: &mut Tree, queue: Queue<'_>, changes: &mut Changes,
    work: Option<&Path>, stop: Option<&str>, mut installed: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Result<Applied, String> {
    let mut working = parse_queue(queue.working)?;
    let head = parse_queue(queue.head)?;
    let dirs = work.map(work_numbers).transpose()?.unwrap_or_default();
    let numbers: BTreeSet<_> = working.keys().chain(&dirs).cloned().collect();
    let mut result = Applied { patches: Tree::new(), rows: Vec::new(), tainted: BTreeMap::new() };
    let mut bases = None;
    for number in numbers {
        if stop.is_some_and(|stop| number.as_str() >= stop) { break; }
        let old = head.get(&number).map(|(_, p)| p);
        let entry = working.remove(&number);
        let path = work.map(|root| root.join(&number));
        let seed = if dirs.contains(&number) {
            Some(Work::read(path.as_deref().unwrap(), &number, crates)?)
        } else { None };
        let old_pin_error = || format!("patch {number}: edited at an old pin, or new and not applicable");
        let (mut p, spec, historical, mut paths) = if let Some((seed, spec)) = &seed {
            let paths = seed.base.keys().chain(seed.edited.keys()).cloned().collect::<BTreeSet<_>>();
            (seed.patch.clone(), *spec, None, paths)
        } else {
            let (bytes, p) = entry.as_ref().unwrap();
            let candidates: Vec<_> = crates.iter().filter(|c| p.files.keys().all(|n| owned(c, n))
                && matches(&selection(files, c, p), p, false)).collect();
            let (spec, historical) = if let [spec] = candidates.as_slice() { (*spec, None) }
            else if let Some((committed, _)) = head.get(&number) {
                if bases.is_none() { bases = Some(reconstruct(dir, crates, &head, &mut installed)?); }
                let base = &bases.as_ref().unwrap()[&number];
                (&crates[base.krate], Some((base, committed == bytes)))
            } else if p.pin == pin {
                return Err(format!("patch {number}: stale at this pin (base hashes must match exactly one crate)"));
            } else { return Err(old_pin_error()); };
            (p.clone(), spec, historical, p.files.keys().cloned().collect())
        };
        let dest_path = |name: &str| format!("{}/{name}", spec.dest);
        if let Some((_, working)) = &entry { paths.extend(working.files.keys().cloned()); }
        let root = paths.iter().filter_map(|name| result.tainted.get(&dest_path(name))).min().cloned();
        let mut same_change = None;
        let (state, after) = if let Some(root) = root {
            (State::Blocked(root), None)
        } else if let Some((mut seed, _)) = seed {
            let path = path.as_deref().unwrap();
            let current = current_files(files, spec, &paths);
            let mode = if stop.is_none() { WorkMode::Sync } else { WorkMode::Save };
            let made = match from_work(dir, path, &mut seed, pin, spec, &current, old, mode)? {
                FromWork::Marked(names) => Err(names),
                FromWork::Made(p) => Ok(p),
                FromWork::Reseeded { clean: true } => Ok(seed.make(dir, pin, &current)?),
                FromWork::Reseeded { clean: false } => Err(marked(&seed.edited)),
            };
            match made {
                Err(names) => (State::Conflict(names), None),
                Ok(made) => {
                    check_paths(old, entry.as_ref().map(|(_, p)| p), &made, false)?;
                    let (same, evidence) = comparison(dir, old, &made)?;
                    atomic_write(path, "lines.txt", evidence.as_bytes())?;
                    same_change = Some(same);
                    let unchanged = entry.as_ref().is_some_and(|(bytes, _)| *bytes == made.encode());
                    p = made;
                    (if unchanged { State::Applied } else { State::Refreshed }, Some(seed.edited))
                }
            }
        } else {
            match historical {
                None => (State::Applied, Some(apply(dir, &p, &selection(files, spec, &p), false)?)),
                Some((base, unchanged)) if unchanged || p.pin == pin => {
                    let original = old.unwrap();
                    let current = selection(files, spec, original);
                    let (merged, conflicts) = merge(dir, &current, &base.before, &base.after, MergeSource::Head)?;
                    if unchanged && conflicts.is_empty() {
                        (p.files, p.diff) = diff(dir, &current, &merged)?;
                        p.pin = pin.into();
                        let after = apply(dir, &p, &current, false)?;
                        (State::Refreshed, Some(after))
                    } else {
                        paths.extend(original.files.keys().cloned());
                        if let Some(path) = path.as_ref().filter(|_| stop.is_none()) {
                            Work::seed(path, pin, original.clone(), spec, current, merged)?;
                        }
                        (if unchanged { State::Conflict(conflicts) } else { State::Stale }, None)
                    }
                }
                Some(_) => return Err(old_pin_error()),
            }
        };
        let file = p.filename();
        if let Some(after) = after {
            if same_change.is_none() && old.is_some() && (state == State::Refreshed
                || entry.as_ref().is_some_and(|(bytes, _)| *bytes != head[&number].0)) {
                same_change = Some(comparison(dir, old, &p)?.0);
            }
            replace(files, spec, &p, &after);
            for path in p.files.keys() { notices::record(changes, &dest_path(path), &format!("patch {number}")); }
            p.pin = pin.into();
            result.patches.insert(file.clone(), p.encode());
        } else {
            let root = match &state { State::Blocked(root) => root, _ => &number };
            for name in paths { result.tainted.insert(dest_path(&name), root.clone()); }
        }
        result.rows.push(Row { file, state, same_change });
    }
    Ok(result)
}

pub fn load(root: &Path) -> Result<Tree, String> {
    let mut files = Tree::new();
    files::collect(root, "sync/patches", &mut files)?;
    files.into_iter().map(|(path, data)| {
        let name = path.strip_prefix("sync/patches/").ok_or("expected sync/patches directory")?;
        Ok((name.into(), data))
    }).collect()
}

// Publish the pre-patch tree for patch save. An interrupted publication can
// be rebuilt from the pin. The editable work/ is a separate directory.
pub fn stage_ruled(dir: &Path, tree: &Tree) -> Result<(), String> {
    let ruled = dir.join("ruled");
    let fresh = Scratch::new(dir, "ruled")?;
    for (path, bytes) in tree { files::write(&fresh.0, path, bytes)?; }
    success(git(&fresh.0, &["init", "-q", "--template="])?, "git init")?;
    if ruled.exists() {
        let old = Scratch::new(dir, "previous")?;
        fs::rename(&ruled, old.0.join("ruled")).map_err(|e| files::error(&ruled, e))?;
    }
    fs::rename(&fresh.0, &ruled).map_err(|e| files::error(&ruled, e))
}

fn crate_tree(root: &Path, crates: &[CrateSpec]) -> Result<Tree, String> {
    let mut tree = Tree::new();
    for spec in crates { files::collect(root, &spec.dest, &mut tree)?; }
    Ok(tree)
}

pub struct New<'a> {
    pub number: &'a str,
    pub name: &'a str,
    pub files: Vec<String>,
    pub why: Option<String>,
    pub guard: Option<String>,
    pub upstreamable: Option<String>,
}

fn prepared(dir: &Path, pin: &str, crates: &[CrateSpec], queue: Queue<'_>, number: &str,
    paths: &BTreeSet<String>, installed: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Result<Tree, String> {
    number_name(number, "work")?;
    if !commit(pin) { return Err("patch command requires the full staged pin".into()); }
    let mut tree = crate_tree(&dir.join("ruled"), crates)?;
    if tree.is_empty() { return Err(format!("run sync --dry-run at {pin} first")); }
    let prefix = run_until(dir, pin, crates, &mut tree, queue, &mut Changes::new(), Some(&dir.join("work")), Some(number), installed)?;
    for path in paths {
        if let Some(root) = prefix.tainted.get(path) { return Err(format!("patch {number} blocked by {root} on {path}")); }
    }
    Ok(tree)
}

pub fn new(dir: &Path, pin: &str, crates: &[CrateSpec], queue: Queue<'_>, info: New<'_>,
    installed: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Result<String, String> {
    number_name(info.number, info.name)?;
    let p = Patch { number: info.number.into(), name: info.name.into(), pin: pin.into(),
        why: info.why.ok_or("supply --why <reason>")?, guard: info.guard.ok_or("supply --guard <test>")?,
        upstreamable: info.upstreamable.ok_or("supply --upstreamable 'yes|no: note'")?, files: BTreeMap::new(), diff: Vec::new() };
    let header = p.header();
    let mut lines = header.lines();
    let parsed = Patch::header_fields(&p.filename(), &mut lines)?;
    if lines.next().is_some() || parsed.header() != header { return Err("invalid multiline patch header".into()); }
    if parse_queue(queue.working)?.contains_key(info.number) || parse_queue(queue.head)?.contains_key(info.number) {
        return Err(format!("patch {} already exists", info.number));
    }
    let paths: BTreeSet<_> = info.files.into_iter().collect();
    let first = paths.first().ok_or("supply --file <dest/path>")?;
    let (spec, _) = patchable(crates, first)?;
    let mut rel = BTreeSet::new();
    for path in &paths {
        let (owner, name) = patchable(crates, path)?;
        if owner.dest != spec.dest { return Err("a patch must change files in exactly one crate".into()); }
        rel.insert(name);
    }
    let tree = prepared(dir, pin, crates, queue, info.number, &paths, installed)?;
    let base = current_files(&tree, spec, &rel);
    let path = dir.join("work").join(info.number);
    Work::seed(&path, pin, p, spec, base.clone(), base)?;
    Ok(format!("edit {}/tree and run sync", path.display()))
}

pub fn save(dir: &Path, dest: &Path, pin: &str, crates: &[CrateSpec], queue: Queue<'_>,
    number: &str, name: Option<&str>, files_changed: bool,
    installed: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Result<String, String> {
    number_name(number, name.unwrap_or("work"))?;
    if !commit(pin) { return Err("patch save requires the full staged pin".into()); }
    let path = files::checked(&dir.join("work"), number)?;
    let (mut seed, spec) = Work::read(&path, number, crates)?;
    if name.is_some_and(|name| name != seed.patch.name) { return Err("patch name differs from work header".into()); }
    let filename = seed.patch.filename();
    if let Some((_, working)) = parse_queue(queue.working)?.get(number) {
        if working.name != seed.patch.name { return Err(format!("patch {number} already named {}", working.name)); }
    }
    let head = parse_queue(queue.head)?;
    let old = head.get(number).map(|(_, p)| p);
    let names: BTreeSet<_> = seed.base.keys().chain(seed.edited.keys()).cloned().collect();
    let paths = names.iter().map(|p| format!("{}/{p}", spec.dest)).collect();
    let tree = prepared(dir, pin, crates, queue, number, &paths, installed)?;
    let current = current_files(&tree, spec, &names);
    let p = match from_work(dir, &path, &mut seed, pin, spec, &current, old, WorkMode::Save)? {
        FromWork::Made(p) => p,
        FromWork::Marked(names) => return Err(format!("work/{number} contains markers: {}", names.join(", "))),
        FromWork::Reseeded { .. } => unreachable!("manual save never re-seeds"),
    };
    check_paths(old, None, &p, files_changed)?;
    let (same, evidence) = comparison(dir, old, &p)?;
    if seed.base != current {
        let old_id = std::mem::replace(&mut seed.identity, identity(pin, &p, spec, &current));
        seed.base = current;
        seed.patch.pin = pin.into();
        seed.publish(&path, spec, Some(&old_id))?;
    }
    atomic_write(dest, &format!("sync/patches/{filename}"), &p.encode())?;
    atomic_write(&path, "lines.txt", evidence.as_bytes())?;
    Ok(format!("saved {filename}, same_change={same}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    const OLD: &str = "1111111111111111111111111111111111111111";
    const NEW: &str = "2222222222222222222222222222222222222222";

    fn scratch() -> Scratch {
        Scratch::new(&std::env::temp_dir(), "solidsync-patch-test").unwrap()
    }

    fn installed(s: &str) -> Tree { Tree::from([("dest/src/lib.rs".into(), s.as_bytes().into())]) }
    fn patch(dir: &Path, number: &str, before: &str, after: &str) -> Patch {
        patch_files(dir, number, &[("src/lib.rs", before, after)])
    }
    fn patch_files(dir: &Path, number: &str, edits: &[(&str, &str, &str)]) -> Patch {
        let before = edits.iter().map(|&(path, old, _)| (path.into(), old.as_bytes().into())).collect();
        let after = edits.iter().map(|&(path, _, new)| (path.into(), new.as_bytes().into())).collect();
        let (files, diff) = diff(dir, &before, &after).unwrap();
        Patch { number: number.into(), name: "change".into(), pin: OLD.into(),
            why: "fixture".into(), guard: "fixture test".into(), upstreamable: "yes: independent".into(), files, diff }
    }

    fn queue(patches: &[&Patch]) -> Tree {
        patches.iter().map(|p| (p.filename(), p.encode())).collect()
    }

    fn row(p: &Patch, state: State) -> Row { Row { file: p.filename(), same_change: (state == State::Refreshed).then_some(true), state } }

    #[test]
    fn patches_apply_in_order_and_a_skipped_hunk_fails() {
        let dir = scratch();
        let table = crate::modules::tests::sample_rules();
        let first = patch(&dir.0, "0001", "a\n", "b\n");
        let second = patch(&dir.0, "0002", "b\n", "c\n");
        let run_queue = |patches| {
            let mut files = installed("a\n");
            run(&dir.0, OLD, &table.crates, &mut files, Queue { working: &patches, head: &Tree::new() },
                &mut Changes::new(), &dir.0.join("work"), |_| panic!("unexpected refresh"))?;
            Ok::<_, String>(files)
        };
        assert_eq!(run_queue(Tree::from([(second.filename(), second.encode()), (first.filename(), first.encode())])).unwrap(), installed("c\n"));
        let check = |p: Patch, expected: &str| {
            let err = run_queue(Tree::from([(p.filename(), p.encode())])).unwrap_err();
            assert!(err.contains(expected), "{err}");
        };
        let mut bad = first.clone();
        bad.files.get_mut("src/lib.rs").unwrap().0 = "0".repeat(64);
        check(bad, "patch 0001: stale at this pin (base hashes must match exactly one crate)");
        let mut bad = first.clone();
        bad.files.get_mut("src/lib.rs").unwrap().1 = "0".repeat(64);
        check(bad, "result hash");
        let mut skipped = first;
        skipped.files.insert("src/skipped.rs".into(), ("-".into(), sha256_hex(b"must exist")));
        check(skipped, "left src/skipped.rs unchanged");

        // patch save must round-trip a hook that adds an entirely new file.
        stage_ruled(&dir.0, &installed("a\n")).unwrap();
        let dest = dir.0.join("install");
        let empty = Tree::new();
        let q = || Queue { working: &empty, head: &empty };
        new(&dir.0, OLD, &table.crates, q(), New { number: "0001", name: "hook", files: vec!["dest/src/hook.rs".into()],
            why: Some("observe changes".into()), guard: Some("hook test".into()), upstreamable: Some("yes: observer".into()) },
            |_| panic!("unexpected refresh")).unwrap();
        files::write(&dir.0.join("work/0001/tree"), "dest/src/hook.rs", b"fn hook() {}\n").unwrap();
        save(&dir.0, &dest, OLD, &table.crates, q(), "0001", None, false, |_| panic!("unexpected refresh")).unwrap();
        let result = run_queue(load(&dest).unwrap()).unwrap();
        assert_eq!(result["dest/src/hook.rs"], b"fn hook() {}\n");
    }

    #[test]
    fn a_patch_refreshes_cleanly_or_stops_on_conflict() {
        let dir = scratch();
        let table = crate::modules::tests::sample_rules();
        let base = "a\nb\nc\nd\ne\nf\nold\n";
        let changed = base.replace("old", "patched");
        let patch = patch(&dir.0, "0001", base, &changed);
        let queue = Tree::from([(patch.filename(), patch.encode())]);
        let before = installed(base);
        let mut old = installed(&changed);
        let mut changes = Changes::new();
        notices::record(&mut changes, "dest/src/lib.rs", "patch 0001");
        notices::apply(&before, &mut old, &changes).unwrap();
        let upstream = base.replacen("a\n", "new upstream\n", 1);
        let mut files = installed(&upstream);
        let mut apply_queue = |files: &mut Tree, working: &Tree| run(&dir.0, NEW, &table.crates, files,
            Queue { working, head: &queue }, &mut changes, &dir.0.join("work"), |path| Ok(old.get(path).cloned()));
        let result = apply_queue(&mut files, &queue).unwrap();
        assert_eq!(result.rows, [row(&patch, State::Refreshed)]);
        assert_eq!(files, installed(&changed.replacen("a\n", "new upstream\n", 1)));
        assert_ne!(result.patches, queue);
        // This edit parses to the same header but changes the working patch's bytes.
        let edited = String::from_utf8(patch.encode()).unwrap().replace("Why: fixture\n", "Why: fixture\r\n");
        let working = Tree::from([(patch.filename(), edited.into_bytes())]);
        let err = apply_queue(&mut installed(&upstream), &working).err().unwrap();
        assert_eq!(err, "patch 0001: edited at an old pin, or new and not applicable");
        let result = apply_queue(&mut installed(&base.replace("old", "different")), &queue).unwrap();
        assert_eq!(result.rows, [row(&patch, State::Conflict(vec!["src/lib.rs".into()]))]);
        assert!(fs::read_to_string(dir.0.join("work/0001/tree/dest/src/lib.rs")).unwrap().contains("<<<<<<<"));
    }

    #[test]
    fn a_reported_patch_does_not_block_later_refreshes() {
        let dir = scratch();
        let table = crate::modules::tests::sample_rules();
        let base = "a\nb\nc\nd\ne\nf\ng\n";
        let first = patch(&dir.0, "0001", base, "A\nb\nc\nd\ne\nf\ng\n");
        let old_result = "A\nb\nc\nd\ne\nf\nG\n";
        let second = patch(&dir.0, "0002", "A\nb\nc\nd\ne\nf\ng\n", old_result);
        let head = Tree::from([(first.filename(), first.encode()), (second.filename(), second.encode())]);
        let old = installed(old_result);

        let upstream = "a\nb\nc\nD\ne\nf\ng\n";
        let mut reported = patch(&dir.0, "0001", upstream, "A\nb\nc\nD\ne\nf\ng\n");
        reported.pin = NEW.into();
        let working = Tree::from([(reported.filename(), reported.encode()), (second.filename(), second.encode())]);
        let mut files = installed(upstream);
        let result = run(&dir.0, NEW, &table.crates, &mut files, Queue { working: &working, head: &head },
            &mut Changes::new(), &dir.0.join("work"), |path| Ok(old.get(path).cloned())).unwrap();
        assert_eq!(result.rows, [Row { same_change: Some(true), ..row(&reported, State::Applied) }, row(&second, State::Refreshed)]);
        let report = crate::summary::Report::from_rows(Default::default(), Default::default(), result.rows);
        assert_eq!(report.applied, [reported.filename(), second.filename()]);
        assert_eq!(report.refreshed, [second.filename()]);
        assert_eq!(files, installed("A\nb\nc\nD\ne\nf\nG\n"));
    }

    #[test]
    fn one_run_lists_every_conflict() {
        let dir = scratch();
        let table = crate::modules::tests::sample_rules();
        let first = patch_files(&dir.0, "0001", &[("src/a.rs", "a\n", "patch a\n")]);
        let second = patch_files(&dir.0, "0002", &[("src/b.rs", "b\n", "patch b\n")]);
        let head = queue(&[&first, &second]);
        let installed = Tree::from([("dest/src/a.rs".into(), b"patch a\n".to_vec()), ("dest/src/b.rs".into(), b"patch b\n".to_vec())]);
        let upstream = Tree::from([("dest/src/a.rs".into(), b"new a\n".to_vec()), ("dest/src/b.rs".into(), b"new b\n".to_vec())]);
        let mut files = upstream.clone();
        let result = run(&dir.0, NEW, &table.crates, &mut files, Queue { working: &head, head: &head },
            &mut Changes::new(), &dir.0.join("work"), |path| Ok(installed.get(path).cloned())).unwrap();
        assert_eq!(result.rows, [row(&first, State::Conflict(vec!["src/a.rs".into()])),
            row(&second, State::Conflict(vec!["src/b.rs".into()]))]);
        assert_eq!(files, upstream);
        for (number, file) in [("0001", "a"), ("0002", "b")] {
            let marked = fs::read_to_string(dir.0.join(format!("work/{number}/tree/dest/src/{file}.rs"))).unwrap();
            assert!(marked.contains(&format!("<<<<<<< new upstream\nnew {file}\n=======\npatch {file}\n")), "{marked}");
        }
        crate::summary::write_patch_table(&dir.0, &result.rows).unwrap();
        assert_eq!(fs::read_to_string(dir.0.join("patches.txt")).unwrap(),
            "0001-change.patch\tConflict(src/a.rs)\n0002-change.patch\tConflict(src/b.rs)\n");
        assert_eq!(result.ensure_clean().unwrap_err(), "HAND BACK: 2 patch(es) need a re-port: 0001-change.patch, 0002-change.patch; blocked: none");
    }

    #[test]
    fn a_patch_behind_a_conflict_is_blocked_not_attempted() {
        let dir = scratch();
        let table = crate::modules::tests::sample_rules();
        let first = patch_files(&dir.0, "0001", &[("src/a.rs", "old\n", "first\n")]);
        let second = patch_files(&dir.0, "0002", &[("src/a.rs", "first\n", "second\n")]);
        let third = patch_files(&dir.0, "0003", &[("src/b.rs", "before\n", "after\n")]);
        let head = queue(&[&first, &second, &third]);
        let installed = Tree::from([("dest/src/a.rs".into(), b"second\n".to_vec()), ("dest/src/b.rs".into(), b"after\n".to_vec())]);
        let mut files = Tree::from([("dest/src/a.rs".into(), b"moved\n".to_vec()), ("dest/src/b.rs".into(), b"before\n".to_vec())]);
        let mut changes = Changes::new();
        let result = run(&dir.0, NEW, &table.crates, &mut files, Queue { working: &head, head: &head },
            &mut changes, &dir.0.join("work"), |path| Ok(installed.get(path).cloned())).unwrap();
        assert_eq!(result.rows, [row(&first, State::Conflict(vec!["src/a.rs".into()])),
            row(&second, State::Blocked("0001".into())), row(&third, State::Applied)]);
        assert!(!dir.0.join("work/0002").exists());
        assert_eq!(files["dest/src/a.rs"], b"moved\n");
        assert_eq!(files["dest/src/b.rs"], b"after\n");
        assert_eq!(changes, Changes::from([("dest/src/b.rs".into(), vec!["patch 0003".into()])]));
        assert_eq!(result.patches.keys().collect::<Vec<_>>(), [&third.filename()]);
        assert_eq!(result.ensure_clean().unwrap_err(), "HAND BACK: 1 patch(es) need a re-port: 0001-change.patch; blocked: 0002-change.patch (0001)");
    }

    #[test]
    fn a_patch_behind_a_stale_patch_is_blocked() {
        let dir = scratch();
        let mut table = crate::modules::tests::sample_rules();
        let mut other = crate::modules::tests::sample_rules().crates.remove(0);
        other.dest = "other".into();
        table.crates.push(other);
        let first = patch(&dir.0, "0001", "old\n", "installed\n");
        let head = queue(&[&first]);
        let mut saved = patch(&dir.0, "0001", "previous base\n", "re-ported\n");
        saved.pin = NEW.into();
        // Both dependents would apply cleanly to the staged files if taint were ignored.
        let second = patch_files(&dir.0, "0002", &[("src/lib.rs", "moved\n", "claimed\n"), ("src/b.rs", "b\n", "second\n")]);
        let third = patch_files(&dir.0, "0003", &[("src/b.rs", "b\n", "third\n")]);
        let fourth = patch(&dir.0, "0004", "other base\n", "independent\n");
        let working = queue(&[&saved, &second, &third, &fourth]);
        let old = installed("installed\n");
        let mut files = installed("moved\n");
        files.insert("dest/src/b.rs".into(), b"b\n".to_vec());
        files.insert("other/src/lib.rs".into(), b"other base\n".to_vec());
        let mut expected = files.clone();
        expected.insert("other/src/lib.rs".into(), b"independent\n".to_vec());
        let result = run(&dir.0, NEW, &table.crates, &mut files, Queue { working: &working, head: &head },
            &mut Changes::new(), &dir.0.join("work"), |path| Ok(old.get(path).cloned())).unwrap();
        assert_eq!(result.rows, [row(&saved, State::Stale), row(&second, State::Blocked("0001".into())),
            row(&third, State::Blocked("0001".into())), row(&fourth, State::Applied)]);
        assert_eq!(files, expected);
        assert!(dir.0.join("work/0001/tree/dest/src/lib.rs").is_file());
        assert!(!dir.0.join("work/0002").exists());
    }

    fn seed(dir: &Path, p: &Patch, before: &str, edited: &str) {
        let spec = &crate::modules::tests::sample_rules().crates[0];
        let side = |text: &str| Tree::from([("src/lib.rs".into(), text.as_bytes().into())]);
        Work::seed(&dir.join("work").join(&p.number), NEW, p.clone(), spec, side(before), side(edited)).unwrap();
    }

    fn round(dir: &Path, files: &mut Tree, working: &Tree, head: &Tree, installed: &Tree) -> Applied {
        run(dir, NEW, &crate::modules::tests::sample_rules().crates, files, Queue { working, head },
            &mut Changes::new(), &dir.join("work"), |name| Ok(installed.get(name).cloned())).unwrap()
    }

    fn moved_base(overlap: bool) {
        let dir = scratch();
        let initial = "one\ntwo\nthree\nfour\nfive\nsix\n";
        let before = initial.replace("one", "first");
        let first = patch(&dir.0, "0001", initial, &before);
        let second = patch(&dir.0, "0002", &before, &before.replace("six", "old result"));
        let head = queue(&[&first, &second]);
        let resolved = before.replace("six", "resolved");
        seed(&dir.0, &second, &before, &resolved);
        let changed = if overlap { before.replace("six", "changed") } else { before.replace("first", "new first") };
        let mut replacement = patch(&dir.0, "0001", initial, &changed);
        replacement.pin = NEW.into();
        let working = queue(&[&replacement, &second]);
        let mut files = installed(initial);
        if !overlap {
            stage_ruled(&dir.0, &files).unwrap();
            let err = save(&dir.0, &dir.0, NEW, &crate::modules::tests::sample_rules().crates,
                Queue { working: &working, head: &head }, "0002", None, false, |_| panic!("unexpected replay")).unwrap_err();
            assert!(err.contains("on an older base: run sync"), "{err}");
            assert!(!dir.0.join("work/.archive").exists());
        }
        let applied = round(&dir.0, &mut files, &working, &head, &Tree::new());
        assert_eq!(applied.rows[0].state, State::Applied);
        let archive: Vec<_> = fs::read_dir(dir.0.join("work/.archive")).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(archive.len(), 1);
        assert_eq!(read_text(&archive[0], "tree/dest/src/lib.rs").unwrap(), resolved);
        let edited = read_text(&dir.0, "work/0002/tree/dest/src/lib.rs").unwrap();
        if overlap {
            assert_eq!(applied.rows[1].state, State::Conflict(vec!["src/lib.rs".into()]));
            assert!(edited.lines().any(|line| line == "<<<<<<< new upstream"));
            assert!(!applied.patches.contains_key(&second.filename()));
            assert_eq!(files, installed(&changed));
        } else {
            assert_eq!(applied.rows[1].state, State::Refreshed);
            let expected = changed.replace("six", "resolved");
            assert_eq!(edited, expected);
            assert_eq!(files, installed(&expected));
            let p = Patch::parse(&second.filename(), &applied.patches[&second.filename()]).unwrap();
            assert_eq!(p.pin, NEW);
            assert_eq!(p.files["src/lib.rs"].1, sha256_hex(expected.as_bytes()));
        }
    }

    #[test]
    fn a_moved_base_reseeds_the_resolved_work() { moved_base(false); }

    #[test]
    fn a_reseed_that_overlaps_waits_with_markers() { moved_base(true); }

    #[test]
    fn stacked_work_directories_are_saved_in_one_run() {
        let dir = scratch();
        let first = patch(&dir.0, "0001", "base\n", "first\n");
        let second = patch(&dir.0, "0002", "first\n", "second\n");
        let head = queue(&[&first, &second]);
        seed(&dir.0, &first, "base\n", "resolved 1\n");
        seed(&dir.0, &second, "resolved 1\n", "resolved 2\n");
        let mut files = installed("base\n");
        let applied = round(&dir.0, &mut files, &head, &head, &Tree::new());
        assert_eq!(applied.rows.iter().map(|r| &r.state).collect::<Vec<_>>(), [&State::Refreshed, &State::Refreshed]);
        assert_eq!(applied.patches.len(), 2);
        assert_eq!(files, installed("resolved 2\n"));
        assert!(!dir.0.join("work/.archive").exists());
    }

    #[test]
    fn a_work_directory_wins_over_its_patch_file() {
        let dir = scratch();
        let old = patch(&dir.0, "0001", "base\n", "repeated\n");
        let head = queue(&[&old]);
        seed(&dir.0, &old, "base\n", "repeated\nrepeated\n");
        let mut files = installed("base\n");
        let applied = round(&dir.0, &mut files, &head, &head, &Tree::new());
        assert_eq!(applied.rows[0].state, State::Refreshed);
        assert_eq!(applied.rows[0].same_change, Some(false));
        assert_eq!(files, installed("repeated\nrepeated\n"));
        let evidence = read_text(&dir.0, "work/0001/lines.txt").unwrap();
        assert!(evidence.contains("only saved: +1 -0\n+repeated\n"), "{evidence}");
    }

    #[test]
    fn a_new_patch_needs_no_explicit_save() {
        let dir = scratch();
        let table = crate::modules::tests::sample_rules();
        let empty = Tree::new();
        let mut files = installed("start\n");
        stage_ruled(&dir.0, &files).unwrap();
        let create = |why| new(&dir.0, NEW, &table.crates, Queue { working: &empty, head: &empty },
            New { number: "0003", name: "hook", files: vec!["dest/src/lib.rs".into()], why,
                guard: Some("b".into()), upstreamable: Some("yes: c".into()) }, |_| panic!("unexpected replay"));
        assert!(create(None).unwrap_err().contains("supply --why"));
        create(Some("a".into())).unwrap();
        fs::write(dir.0.join("work/0003/tree/dest/src/lib.rs"), b"hook\n").unwrap();
        let applied = round(&dir.0, &mut files, &empty, &empty, &empty);
        let file = "0003-hook.patch";
        let p = Patch::parse(file, &applied.patches[file]).unwrap();
        assert_eq!((p.why.as_str(), p.guard.as_str(), p.upstreamable.as_str()), ("a", "b", "yes: c"));
        assert_eq!(applied.rows[0].same_change, Some(false));
        assert_eq!(files, installed("hook\n"));
    }

    #[test]
    fn an_edited_header_is_not_the_same_change() {
        let dir = scratch();
        let old = patch(&dir.0, "0001", "old\n", "new\n");
        let head = queue(&[&old]);
        seed(&dir.0, &old, "context\nold\n", "context\nnew\n");
        let base = installed("context\nold\n");
        assert_eq!(round(&dir.0, &mut base.clone(), &head, &head, &Tree::new()).rows[0].same_change, Some(true));
        let path = dir.0.join("work/0001/header");
        let header = fs::read_to_string(&path).unwrap().replace("Why: fixture", "Why: edited");
        fs::write(&path, header).unwrap();
        assert_eq!(round(&dir.0, &mut base.clone(), &head, &head, &Tree::new()).rows[0].same_change, Some(false));
        let lines = read_text(&dir.0, "work/0001/lines.txt").unwrap();
        assert!(lines.contains("only HEAD: Why: fixture\nonly saved: Why: edited"), "{lines}");
    }

    #[test]
    fn save_seeds_markers_and_refuses_them() {
        let dir = scratch();
        let table = crate::modules::tests::sample_rules();
        let old = patch(&dir.0, "0001", "old\n", "patched\n");
        let head = queue(&[&old]);
        let mut base = installed("upstream\n");
        base.insert("dest/src/extra.rs".into(), b"before extra\n".to_vec());
        let original = installed("patched\n");
        stage_ruled(&dir.0, &base).unwrap();
        let conflict = State::Conflict(vec!["src/lib.rs".into()]);
        assert_eq!(round(&dir.0, &mut base.clone(), &head, &head, &original).rows[0].state, conflict);
        let file = dir.0.join("work/0001/tree/dest/src/lib.rs");
        let markers = fs::read_to_string(&file).unwrap();
        assert!(markers.contains("<<<<<<< new upstream\n"));
        fs::write(&file, "partial\n>>>>>>> installed patch\n").unwrap();
        assert_eq!(round(&dir.0, &mut base.clone(), &head, &head, &original).rows[0].state, conflict);
        assert_eq!(fs::read_to_string(&file).unwrap(), "partial\n>>>>>>> installed patch\n");
        let dest = dir.0.join("install");
        let save = |flag| save(&dir.0, &dest, NEW, &table.crates, Queue { working: &head, head: &head },
            "0001", None, flag, |_| panic!("unexpected replay"));
        assert!(save(false).unwrap_err().contains("markers"));
        fs::write(&file, "resolved\n=======\n").unwrap();
        let mut files = base.clone();
        let fixed = round(&dir.0, &mut files, &head, &head, &original);
        let p = Patch::parse(&old.filename(), &fixed.patches[&old.filename()]).unwrap();
        let mut expected = old.clone();
        expected.pin = NEW.into();
        assert_eq!(p.header(), expected.header());
        assert_eq!(files["dest/src/lib.rs"], b"resolved\n=======\n");
        save(false).unwrap();
        assert_eq!(round(&dir.0, &mut base.clone(), &load(&dest).unwrap(), &head, &original).rows[0].state, State::Applied);
        files::write(&dir.0.join("work/0001/tree"), "dest/src/extra.rs", b"extra\n").unwrap();
        assert!(save(false).unwrap_err().contains("--files-changed"));
        save(true).unwrap();
        let mut expanded = base;
        let applied = round(&dir.0, &mut expanded, &load(&dest).unwrap(), &head, &original);
        assert_eq!(expanded["dest/src/extra.rs"], b"extra\n");
        assert_eq!(applied.rows[0].same_change, Some(false));
        assert!(read_text(&dir.0, "work/0001/lines.txt").unwrap().contains("Files: only saved"));
    }
}

// For a real install recover historical patch bases from HEAD, so working
// copy edits cannot become part of a refreshed patch.
pub fn installed_file(dest: &Path, alternate: bool, path: &str) -> Result<Option<Vec<u8>>, String> {
    if alternate { return files::read_file(&files::checked(dest, path)?); }
    committed_file(dest, path)
}

fn head_git(dest: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let dest = dest.canonicalize().map_err(|e| files::error(dest, e))?;
    let out = Command::new("git").arg("-C").arg(&dest).env("GIT_NO_LAZY_FETCH", "1").env("GIT_LITERAL_PATHSPECS", "1")
        .args(args).output().map_err(|e| e.to_string())?;
    success(out, &format!("git {} HEAD", args[0]))
}

fn committed_blob<'a>(dest: &Path, entry: &'a [u8]) -> Result<(&'a str, Vec<u8>), String> {
    let (meta, path) = std::str::from_utf8(entry).map_err(|e| e.to_string())?
        .split_once('\t').ok_or("malformed git ls-tree HEAD record")?;
    files::local(path)?;
    let id = meta.strip_prefix("100644 blob ").or_else(|| meta.strip_prefix("100755 blob "))
        .ok_or_else(|| format!("expected a regular installed blob at {path}"))?;
    Ok((path, head_git(dest, &["cat-file", "blob", id])?))
}

pub fn committed_file(dest: &Path, path: &str) -> Result<Option<Vec<u8>>, String> {
    files::local(path)?;
    let listing = head_git(dest, &["ls-tree", "-z", "HEAD", "--", path])?;
    if listing.is_empty() { return Ok(None); }
    let entry = listing.strip_suffix(b"\0").ok_or("unterminated git ls-tree HEAD record")?;
    committed_blob(dest, entry).map(|(_, bytes)| Some(bytes))
}

pub fn committed_patches(dest: &Path) -> Result<Tree, String> {
    let listing = head_git(dest, &["ls-tree", "-rz", "HEAD", "--", "sync/patches"])?;
    let mut patches = Tree::new();
    for entry in listing.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        let (path, bytes) = committed_blob(dest, entry)?;
        let name = path.strip_prefix("sync/patches/").ok_or("expected sync/patches directory")?;
        patches.insert(name.to_owned(), bytes);
    }
    Ok(patches)
}
