use crate::files::{self, Scratch};
use crate::notices::{self, Changes};
use crate::table::{CrateSpec, Tree};
use makepad_core_util::sha256::sha256_hex;
use std::collections::{BTreeMap, BTreeSet};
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

    fn parse(name: &str, data: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(data).map_err(|e| format!("{name}: {e}"))?;
        let (header, diff) = text.split_once("\n---\n").ok_or("missing patch header separator")?;
        let mut lines = header.lines();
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
        let p = Self { number: number.into(), name: slug.into(), pin: patch_pin, why, guard, upstreamable,
            files: paths, diff: diff.as_bytes().into() };
        if p.filename() != name || p.files.is_empty() { return Err(format!("{name}: filename/header mismatch or no files")); }
        Ok(p)
    }

    fn encode(&self) -> Vec<u8> {
        let mut s = format!("Solidsync-Patch: {} {}\nRefreshed-At: {}\nWhy: {}\nGuard: {}\nUpstreamable: {}\n",
            self.number, self.name, self.pin, self.why, self.guard, self.upstreamable);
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

enum Refreshed { Clean(Tree), Conflict(Vec<String>) }

fn refresh(dir: &Path, p: &mut Patch, current: &Tree, base: &Base, pin: &str) -> Result<Refreshed, String> {
    let mut merged = Tree::new();
    let mut conflicts = Vec::new();
    let scratch = Scratch::new(dir, "merge")?;
    for path in p.files.keys() {
        let (new, before, after) = (current.get(path), base.before.get(path), base.after.get(path));
        let result = if new == before { after.cloned() }
        else {
            for (name, bytes) in [("new", new), ("before", before), ("after", after)] {
                fs::write(scratch.0.join(name), bytes.map_or(&[][..], Vec::as_slice)).map_err(|e| e.to_string())?;
            }
            let out = git(&scratch.0, &["merge-file", "-p", "-L", "new upstream", "-L", "installed base", "-L", "installed patch",
                "new", "before", "after"])?;
            match out.status.code() {
                Some(0) if new.is_some() && before.is_some() && after.is_some() && new != after && new != Some(&out.stdout) => Some(out.stdout),
                Some(0..=127) => {
                    let target = files::checked(dir, &format!("conflicts/{}/{path}", p.number))?;
                    files::directory(target.parent().unwrap())?;
                    let bytes = if out.status.success() {
                        let mut marked = b"<<<<<<< new upstream\n".to_vec();
                        for (body, label) in [(new, &b"=======\n"[..]), (after, &b">>>>>>> installed patch\n"[..])] {
                            if let Some(data) = body { marked.extend_from_slice(data); }
                            if !marked.ends_with(b"\n") { marked.push(b'\n'); }
                            marked.extend_from_slice(label);
                        }
                        marked
                    } else { out.stdout };
                    let tmp = Scratch::new(target.parent().unwrap(), "conflict")?;
                    files::write(&tmp.0, "file", &bytes)?;
                    fs::rename(tmp.0.join("file"), &target).map_err(|e| files::error(&target, e))?;
                    conflicts.push(path.to_owned());
                    None
                }
                _ => return Err(format!("git merge-file {path}: {}", String::from_utf8_lossy(&out.stderr))),
            }
        };
        if let Some(bytes) = result { merged.insert(path.clone(), bytes); }
    }
    if !conflicts.is_empty() { return Ok(Refreshed::Conflict(conflicts)); }
    (p.files, p.diff) = diff(dir, current, &merged)?;
    p.pin = pin.into();
    apply(dir, p, current, false).map(Refreshed::Clean)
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

pub fn run(dir: &Path, pin: &str, crates: &[CrateSpec], files: &mut Tree, queue: Queue<'_>, changes: &mut Changes,
    mut installed: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Result<Applied, String> {
    let working = parse_queue(queue.working)?;
    let head = parse_queue(queue.head)?;
    let mut result = Applied { patches: Tree::new(), rows: Vec::new() };
    let mut bases = None;
    let mut tainted: BTreeMap<String, String> = BTreeMap::new();
    for (number, (bytes, mut p)) in working {
        let candidates: Vec<_> = crates.iter().enumerate().filter(|(_, c)| p.files.keys().all(|n| owned(c, n))
            && matches(&selection(files, c, &p), &p, false)).map(|(i, _)| i).collect();
        let old_pin_error = || format!("patch {number}: edited at an old pin, or new and not applicable");
        let (spec, historical) = if let [idx] = candidates.as_slice() {
            (&crates[*idx], None)
        } else if let Some((committed, _)) = head.get(&number) {
            if bases.is_none() { bases = Some(reconstruct(dir, crates, &head, &mut installed)?); }
            let base = &bases.as_ref().unwrap()[&number];
            (&crates[base.krate], Some((base, *committed == bytes)))
        } else if p.pin == pin {
            return Err(format!("patch {number}: stale at this pin (base hashes must match exactly one crate)"));
        } else {
            return Err(old_pin_error());
        };
        let dest_path = |path: &str| format!("{}/{path}", spec.dest);
        let root = p.files.keys().filter_map(|path| tainted.get(&dest_path(path))).min();
        let (state, after) = if let Some(root) = root {
            (State::Blocked(root.clone()), None)
        } else {
            match historical {
                None => (State::Applied, Some(apply(dir, &p, &selection(files, spec, &p), false)?)),
                Some((base, true)) => {
                    let current = selection(files, spec, &p);
                    match refresh(dir, &mut p, &current, base, pin)? {
                        Refreshed::Clean(after) => (State::Refreshed, Some(after)),
                        Refreshed::Conflict(paths) => (State::Conflict(paths), None),
                    }
                }
                Some((_, false)) if p.pin == pin => (State::Stale, None),
                Some(_) => return Err(old_pin_error()),
            }
        };
        let file = p.filename();
        if let Some(after) = after {
            replace(files, spec, &p, &after);
            for path in p.files.keys() { notices::record(changes, &dest_path(path), &format!("patch {number}")); }
            p.pin = pin.into();
            result.patches.insert(file.clone(), p.encode());
        } else {
            // No part of a conflicting, stale or blocked patch has been applied.
            let root = match &state { State::Blocked(root) => root, _ => &number };
            for path in p.files.keys() { tainted.insert(dest_path(path), root.clone()); }
        }
        result.rows.push(Row { file, state, same_change: None });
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

pub struct Save<'a> {
    pub number: &'a str,
    pub name: &'a str,
    pub why: Option<String>,
    pub guard: Option<String>,
    pub upstreamable: Option<String>,
}

pub fn save(dir: &Path, dest: &Path, pin: &str, crates: &[CrateSpec], info: Save<'_>,
    installed: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Result<String, String> {
    number_name(info.number, info.name)?;
    if !commit(pin) { return Err("patch save requires the full staged pin".into()); }
    let filename = format!("{}-{}.patch", info.number, info.name);
    let mut tree = crate_tree(&dir.join("ruled"), crates)?;
    if tree.is_empty() { return Err(format!("run sync --dry-run at {pin} first")); }
    let mut queue = load(dest)?;
    let old = queue.remove(&filename).map(|data| Patch::parse(&filename, &data)).transpose()?;
    let mut previous = Tree::new();
    for (name, data) in queue {
        let p = Patch::parse(&name, &data)?;
        if p.number == info.number { return Err(format!("patch {} already named {name}", info.number)); }
        if p.number.as_str() < info.number { previous.insert(name, data); }
    }
    run(dir, pin, crates, &mut tree, Queue { working: &previous, head: &previous }, &mut Changes::new(), installed)?.ensure_clean()?;
    let mut identity = format!("{pin} {filename}\n");
    for (path, bytes) in &tree { identity.push_str(&format!("{} {path}\n", sha256_hex(bytes))); }
    let identity = sha256_hex(identity.as_bytes());
    let work = dir.join("work");
    if !work.exists() {
        let fresh = Scratch::new(dir, "work")?;
        let mut edited = tree;
        if let Some(p) = &old {
            let queue = Tree::from([(p.filename(), p.encode())]);
            run(dir, pin, crates, &mut edited, Queue { working: &queue, head: &queue }, &mut Changes::new(),
                |_| Err("existing patch needs a sync first".into()))?.ensure_clean()?;
        }
        for (path, data) in &edited { files::write(&fresh.0, path, data)?; }
        files::write(&fresh.0, ".solidsync-base", identity.as_bytes())?;
        fs::rename(&fresh.0, &work).map_err(|e| files::error(&work, e))?;
        return Ok(format!("edit {} and repeat patch save with its Why, Guard and Upstreamable fields", work.display()));
    }
    if files::read_file(&work.join(".solidsync-base"))?.as_deref() != Some(identity.as_bytes()) {
        return Err("work/ belongs to a different base or patch; move it aside before preparing another".into());
    }
    let mut edited = Tree::new();
    for entry in fs::read_dir(&work).map_err(|e| files::error(&work, e))? {
        let name = entry.map_err(|e| files::error(&work, e))?.file_name().into_string().map_err(|_| "non-UTF-8 work path")?;
        if name != ".solidsync-base" { files::collect(&work, &name, &mut edited)?; }
    }
    for name in edited.keys() {
        if !crates.iter().any(|c| name.starts_with(&format!("{}/", c.dest))) {
            return Err(format!("edited file outside patchable crates: {name}"));
        }
    }
    let mut changed = Vec::new();
    for spec in crates {
        let prefix = format!("{}/", spec.dest);
        let select = |t: &Tree| t.iter().filter_map(|(path, data)| path.strip_prefix(&prefix)
            .map(|s| (s.into(), data.clone()))).collect::<Tree>();
        let (before, after) = (select(&tree), select(&edited));
        if before != after {
            let (files, diff) = diff(dir, &before, &after)?;
            if let Some(path) = files.keys().find(|path| !owned(spec, path)) {
                return Err(format!("cannot patch {path}"));
            }
            changed.push((before, files, diff));
        }
    }
    if changed.len() != 1 { return Err("a patch must change files in exactly one crate".into()); }
    let (before, records, diff) = changed.pop().unwrap();
    let p = Patch { number: info.number.into(), name: info.name.into(), pin: pin.into(), files: records, diff,
        why: info.why.or_else(|| old.as_ref().map(|p| p.why.clone())).ok_or("supply --why <reason>")?,
        guard: info.guard.or_else(|| old.as_ref().map(|p| p.guard.clone())).ok_or("supply --guard <test>")?,
        upstreamable: info.upstreamable.or_else(|| old.as_ref().map(|p| p.upstreamable.clone())).ok_or("supply --upstreamable 'yes|no: note'")? };
    let data = p.encode();
    let parsed = Patch::parse(&filename, &data)?;
    let selected = before.into_iter().filter(|(name, _)| parsed.files.contains_key(name)).collect();
    apply(dir, &parsed, &selected, false)?;
    let target = files::checked(dest, &format!("sync/patches/{filename}"))?;
    let parent = target.parent().unwrap();
    let tmp = Scratch::new(parent, "save")?;
    files::write(&tmp.0, "patch", &data)?;
    fs::rename(tmp.0.join("patch"), &target).map_err(|e| files::error(&target, e))?;
    Ok(format!("saved {filename}"))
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

    fn row(p: &Patch, state: State) -> Row { Row { file: p.filename(), state, same_change: None } }

    #[test]
    fn patches_apply_in_order_and_a_skipped_hunk_fails() {
        let dir = scratch();
        let table = crate::modules::tests::sample_rules();
        let first = patch(&dir.0, "0001", "a\n", "b\n");
        let second = patch(&dir.0, "0002", "b\n", "c\n");
        let run_queue = |patches| {
            let mut files = installed("a\n");
            run(&dir.0, OLD, &table.crates, &mut files, Queue { working: &patches, head: &Tree::new() },
                &mut Changes::new(), |_| panic!("unexpected refresh"))?;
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
        let save_hook = || save(&dir.0, &dest, OLD, &table.crates, Save {
            number: "0001", name: "hook", why: Some("observe changes".into()),
            guard: Some("hook test".into()), upstreamable: Some("yes: observer".into()),
        }, |_| panic!("unexpected refresh"));
        save_hook().unwrap();
        files::write(&dir.0.join("work"), "dest/src/hook.rs", b"fn hook() {}\n").unwrap();
        save_hook().unwrap();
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
            Queue { working, head: &queue }, &mut changes, |path| Ok(old.get(path).cloned()));
        let result = apply_queue(&mut files, &queue).unwrap();
        assert_eq!(result.rows, [row(&patch, State::Refreshed)]);
        assert_eq!(files, installed(&changed.replacen("a\n", "new upstream\n", 1)));
        assert_ne!(result.patches, queue);
        let result = apply_queue(&mut installed(&base.replace("old", "different")), &queue).unwrap();
        assert_eq!(result.rows, [row(&patch, State::Conflict(vec!["src/lib.rs".into()]))]);
        assert!(fs::read_to_string(dir.0.join("conflicts/0001/src/lib.rs")).unwrap().contains("<<<<<<<"));

        // This edit parses to the same header but changes the working patch's bytes.
        let edited = String::from_utf8(patch.encode()).unwrap().replace("Why: fixture\n", "Why: fixture\r\n");
        let working = Tree::from([(patch.filename(), edited.into_bytes())]);
        let err = apply_queue(&mut installed(&upstream), &working).err().unwrap();
        assert_eq!(err, "patch 0001: edited at an old pin, or new and not applicable");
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
            &mut Changes::new(), |path| Ok(old.get(path).cloned())).unwrap();
        assert_eq!(result.rows, [row(&reported, State::Applied), row(&second, State::Refreshed)]);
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
            &mut Changes::new(), |path| Ok(installed.get(path).cloned())).unwrap();
        assert_eq!(result.rows, [row(&first, State::Conflict(vec!["src/a.rs".into()])),
            row(&second, State::Conflict(vec!["src/b.rs".into()]))]);
        assert_eq!(files, upstream);
        for (number, file) in [("0001", "a"), ("0002", "b")] {
            let marked = fs::read_to_string(dir.0.join(format!("conflicts/{number}/src/{file}.rs"))).unwrap();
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
            &mut changes, |path| Ok(installed.get(path).cloned())).unwrap();
        assert_eq!(result.rows, [row(&first, State::Conflict(vec!["src/a.rs".into()])),
            row(&second, State::Blocked("0001".into())), row(&third, State::Applied)]);
        assert!(!dir.0.join("conflicts/0002").exists());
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
            &mut Changes::new(), |path| Ok(old.get(path).cloned())).unwrap();
        assert_eq!(result.rows, [row(&saved, State::Stale), row(&second, State::Blocked("0001".into())),
            row(&third, State::Blocked("0001".into())), row(&fourth, State::Applied)]);
        assert_eq!(files, expected);
        assert!(!dir.0.join("conflicts").exists());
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
