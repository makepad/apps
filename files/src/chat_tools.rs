//! What an assistant is allowed to read and change.
//!
//! Reads (list, read, stat, measure, search, volumes) cover the home folder,
//! the system source tree at `/src` and volumes mounted under `/mnt`. The
//! vault at `/secrets` is never read. Changes (make a folder, rename, move to
//! Trash) stay inside the home folder. On the desktop bus every change to a
//! file is `Destructive`, so it waits for confirmation. The app's own panel
//! has no confirmation step and is therefore not given Trash: [`run`] is a
//! closed match that does not name it, and only the bus runner calls
//! [`trash`].
//!
//! Every path the model names goes through [`resolve_with`] or
//! [`resolve_read`] first. They expand `~`, fold `.` and `..` away
//! *lexically* (so `~/../../etc` is refused before the disk is touched at
//! all), then canonicalise — which is what resolves any symlink — and refuse
//! anything that does not land inside an allowed folder.
//!
//! The tools run on a worker thread, never the UI's: measuring a folder is a
//! disk walk, and a file browser that stops painting because a chat is
//! counting bytes would be worse than one with no chat. Two callers share
//! them — the app's own panel through [`ToolRunner`] (in call order), and
//! the desktop's assistant through the bus runner in `ai_service.rs`, which
//! correlates by call id and can give up on a walk half-way ([`run_with`]).

use std::{
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg(feature = "chat")]
use std::sync::mpsc::{channel, Receiver, Sender};

#[cfg(feature = "chat")]
use makepad_ai_hub::local_llm::ToolSpec;
use makepad_ai_services::wire::{Risk, ServiceManifest, ToolDef};
use makepad_file_trash::{RestoreConflictPolicy, TrashBackend, TrashEntry};

use crate::{
    model::{self, FileEntry},
    ops::{OpKind, OpRequest, Undo},
    vfs::{self, vfs, MountInfo},
};

/// The most entries one `list_dir` ever returns. A folder with ten thousand
/// files in it answers the question "what is in here" with the first two
/// hundred and a count, not with ten thousand lines of context.
const LIST_LIMIT: usize = 200;
/// The most bytes `read_file` will ever hand back.
const READ_LIMIT: usize = 16 * 1024;
/// The default, and the ceiling, for `treemap_summary`'s child count.
const SUMMARY_TOP: usize = 12;
/// How long one `treemap_summary` may spend walking before it answers with
/// what it has and says the numbers are a floor.
const MEASURE_BUDGET_SECS: f64 = 4.0;
/// How deep that walk goes, and how many entries it will look at.
const MEASURE_DEPTH: usize = 10;
const MEASURE_ENTRIES: usize = 400_000;

/// The one table every description of the tools is built from: the old
/// panel's `ToolSpec`s and the desktop bus's manifest read the SAME name,
/// sentence and schema, so the two can never drift apart. Every schema is
/// an argument object (`"type":"object"`), which the wire insists on.
const TOOL_TABLE: [(&str, &str, &str, Risk); 8] = [
    (
        "list_dir",
        "List what is directly inside a folder: each entry's name, whether it is a folder, its kind and its size. Bounded to the first 200 entries. Use this before saying anything about what a folder contains.",
        r#"{"type":"object","properties":{"path":{"type":"string","description":"folder path; ~ means the home folder, and a relative path is read from the folder the user is in"}},"required":["path"]}"#,
        Risk::Read,
    ),
    (
        "read_file",
        "Read the beginning of a text file (at most 16 kB). Binary files are refused with a note of what they are instead. Use this to answer questions about what a file actually says.",
        r#"{"type":"object","properties":{"path":{"type":"string"},"max_bytes":{"type":"integer","description":"how much to read, up to 16384"}},"required":["path"]}"#,
        Risk::Read,
    ),
    (
        "stat",
        "One path's kind, size and modification time. Cheap — use it when you only need to know what something is.",
        r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#,
        Risk::Read,
    ),
    (
        "treemap_summary",
        "Where a folder's bytes actually are: its heaviest direct children with their recursive sizes and file counts. This is what the treemap draws. Use it for 'what is taking up the space' questions.",
        r#"{"type":"object","properties":{"path":{"type":"string"},"top":{"type":"integer","description":"how many children to list, up to 12"}},"required":["path"]}"#,
        Risk::Read,
    ),
    (
        "mkdir",
        "Create a folder inside the home folder. Refuses an existing path.",
        r#"{"type":"object","properties":{"path":{"type":"string","description":"new folder path"}},"required":["path"]}"#,
        Risk::Destructive,
    ),
    (
        "rename",
        "Rename one file or folder inside the home folder. The new name must be a bare name and must not already exist.",
        r#"{"type":"object","properties":{"path":{"type":"string"},"new_name":{"type":"string","description":"bare new name, with no path separators"}},"required":["path","new_name"]}"#,
        Risk::Destructive,
    ),
    (
        "search",
        "Find files and folders whose name contains some text, under a folder (the one on screen by default). Hidden items are skipped.",
        r#"{"type":"object","properties":{"query":{"type":"string","minLength":1},"path":{"type":"string"}},"required":["query"]}"#,
        Risk::Read,
    ),
    (
        "volumes",
        "The readable places: the home folder, the source tree and mounted volumes, with free space.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ),
];

/// Tools only the desktop bus has: they read or drive the window on screen,
/// or need the router's confirmation.
const BUS_TABLE: [(&str, &str, &str, Risk); 11] = [
    (
        "state",
        "The folder on screen, the view, the tabs, the search and how many items are selected.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ),
    (
        "get_selection",
        "The selected items with their paths, kinds and sizes.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ),
    (
        "navigate",
        "Show a folder in the window.",
        r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#,
        Risk::Act,
    ),
    (
        "select",
        "Select items that share one folder, showing that folder first if needed.",
        r#"{"type":"object","properties":{"paths":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":200}},"required":["paths"]}"#,
        Risk::Act,
    ),
    (
        "quick_look",
        "Preview one item in the window: the given path, or the selection.",
        r#"{"type":"object","properties":{"path":{"type":"string"}}}"#,
        Risk::Act,
    ),
    (
        "open",
        "Open a folder in the window, or a file in its app.",
        r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#,
        Risk::Act,
    ),
    (
        "move_to_trash",
        "Move one file or folder in the home folder to the Trash.",
        r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#,
        Risk::Destructive,
    ),
    (
        "trash_list",
        "What is in the Trash: the item count, total bytes, and the newest 200 entries with their ids and original paths.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ),
    (
        "put_back",
        "Restore one Trash entry to where it was in the home folder. Never replaces a file that is there now.",
        r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"]}"#,
        Risk::Act,
    ),
    (
        "empty_trash",
        "Permanently delete everything in the Trash. Pass the item_count and total_bytes that trash_list reported; a changed Trash is refused.",
        r#"{"type":"object","properties":{"item_count":{"type":"integer"},"total_bytes":{"type":"integer"}},"required":["item_count","total_bytes"]}"#,
        Risk::Destructive,
    ),
    (
        "delete_permanent",
        "Permanently delete one Trash entry, named by its id and name from trash_list.",
        r#"{"type":"object","properties":{"id":{"type":"string"},"name":{"type":"string"}},"required":["id","name"]}"#,
        Risk::Destructive,
    ),
];

/// The tools, exactly as the panel's own model is told about them.
#[cfg(feature = "chat")]
pub fn tools() -> Vec<ToolSpec> {
    TOOL_TABLE
        .iter()
        .map(|(name, description, schema, _)| ToolSpec::new(*name, *description, *schema))
        .collect()
}

/// The tools as the desktop assistant learns them over the bus
/// (`ai_service.rs`). Changes to files are `Destructive`, so the router
/// confirms them before a call reaches this app.
pub fn service_manifest() -> ServiceManifest {
    let mut manifest = ServiceManifest::new(
        "files",
        "Files",
        "The file browser. Its tools show folders and the selection on screen, list, read, search and measure files, create folders, rename items, move them to the Trash, list the Trash, put items back and permanently delete from the Trash. Paths may be absolute, `~` for the home folder, or relative to the folder the person is looking at. Reading covers the home folder, /src and mounted volumes under /mnt; /secrets is never readable. Changes stay in the home folder and require confirmation.",
    );
    for (name, description, schema, risk) in TOOL_TABLE.into_iter().chain(BUS_TABLE) {
        manifest = manifest.with_tool(ToolDef::new(name, description, schema, risk));
    }
    manifest
}

/// One tool call, as it goes to the worker.
pub struct ToolJob {
    pub name: String,
    pub args: Vec<(String, String)>,
    /// The folder the user is looking at: what a relative path is read from.
    pub cwd: PathBuf,
    pub home: PathBuf,
}

/// One tool call, as it comes back.
pub struct ToolOutcome {
    /// The dim line the transcript shows — "looked at ~/local/maps — 12 entries".
    pub note: String,
    /// What the model is told.
    pub text: String,
    pub is_error: bool,
    /// A successful filesystem mutation asks the UI to relist its folder.
    pub mutated: bool,
}

/// The tool worker: one thread, one job at a time, results in call order.
#[cfg(feature = "chat")]
pub struct ToolRunner {
    jobs: Sender<ToolJob>,
    results: Receiver<ToolOutcome>,
}

#[cfg(feature = "chat")]
impl ToolRunner {
    pub fn new(spawner: &makepad_widgets::makepad_platform::thread::ThreadSpawner) -> Self {
        let (jobs, job_rx) = channel::<ToolJob>();
        let (result_tx, results) = channel();
        if let Ok(handle) = spawner.spawn_worker(
            makepad_widgets::makepad_platform::thread::ThreadOptions {
                name: Some("files-chat-tools".into()),
                ..Default::default()
            },
            move || {
                while let Ok(job) = job_rx.recv() {
                    if result_tx.send(run(&job)).is_err() {
                        return;
                    }
                    makepad_widgets::makepad_platform::thread::SignalToUI::set_ui_signal();
                }
            },
        ) {
            handle.detach();
        }
        Self { jobs, results }
    }

    pub fn submit(&self, job: ToolJob) {
        let _ = self.jobs.send(job);
    }

    pub fn drain(&self) -> Vec<ToolOutcome> {
        self.results.try_iter().collect()
    }
}

/// Run one tool. The whole of what the model can do to a filesystem.
#[cfg(any(test, feature = "chat"))]
pub fn run(job: &ToolJob) -> ToolOutcome {
    run_with(job, &AtomicBool::new(false), &|_| {})
}

/// [`run`] for a caller that may give up on the call: `cancel` set from any
/// thread makes the folder walk return at once (the result is then a floor,
/// and the bus runner reports the call as cancelled rather than as an
/// answer), and `progress` hears a permille as `treemap_summary` finishes
/// each direct child — the only tool slow enough to be worth watching.
pub fn run_with(job: &ToolJob, cancel: &AtomicBool, progress: &dyn Fn(u16)) -> ToolOutcome {
    run_with_vfs(job, vfs().as_ref(), cancel, progress)
}

fn run_with_vfs(
    job: &ToolJob,
    fs: &dyn crate::vfs::Vfs,
    cancel: &AtomicBool,
    progress: &dyn Fn(u16),
) -> ToolOutcome {
    if job.name == "volumes" {
        return volumes(&job.home, &fs.mounts());
    }
    let raw = arg(&job.args, "path");
    let resolved = if matches!(job.name.as_str(), "mkdir" | "rename") {
        resolve_with(raw, &job.home, &job.cwd, fs)
    } else {
        resolve_read(raw, &job.home, &job.cwd, &fs.mounts(), fs)
    };
    let path = match resolved {
        Ok(path) => path,
        Err(error) => {
            return ToolOutcome {
                note: format!("refused {}", short(Path::new(raw), &job.home)),
                text: error,
                is_error: true,
                mutated: false,
            }
        }
    };
    let shown = short(&path, &job.home);
    match job.name.as_str() {
        "list_dir" => finish(list_dir(fs, &path), format!("looked at {shown}"), shown),
        "read_file" => {
            let max = number(arg(&job.args, "max_bytes")).unwrap_or(READ_LIMIT);
            finish(read_file(fs, &path, max), format!("read {shown}"), shown)
        }
        "stat" => finish(stat(fs, &path), format!("checked {shown}"), shown),
        "treemap_summary" => {
            let top = number(arg(&job.args, "top"))
                .unwrap_or(SUMMARY_TOP)
                .clamp(1, SUMMARY_TOP);
            finish(summary(fs, &path, top, cancel, progress), format!("measured {shown}"), shown)
        }
        "search" => finish(
            search(fs, &path, arg(&job.args, "query"), cancel),
            format!("searched {shown}"),
            shown,
        ),
        "mkdir" => mkdir(fs, &path, &shown),
        "rename" => rename(fs, &path, arg(&job.args, "new_name"), &job.home, &shown),
        other => ToolOutcome {
            note: format!("unknown tool {other}"),
            text: format!("there is no tool called {other}"),
            is_error: true,
            mutated: false,
        },
    }
}

/// A tool's result plus the one-line note the transcript shows. The note gets
/// the tool's own tail ("— 12 entries") when it succeeded.
fn finish(result: Result<(String, String), String>, verb: String, shown: String) -> ToolOutcome {
    match result {
        Ok((tail, text)) => ToolOutcome {
            note: if tail.is_empty() {
                verb
            } else {
                format!("{verb} — {tail}")
            },
            text,
            is_error: false,
            mutated: false,
        },
        Err(error) => ToolOutcome {
            note: format!("could not read {shown}"),
            text: error,
            is_error: true,
            mutated: false,
        },
    }
}

fn refused(shown: &str, text: impl Into<String>) -> ToolOutcome {
    ToolOutcome {
        note: format!("refused {shown}"),
        text: text.into(),
        is_error: true,
        mutated: false,
    }
}

fn mutation(result: Result<String, String>, note: String, failed_note: String) -> ToolOutcome {
    match result {
        Ok(text) => ToolOutcome { note, text, is_error: false, mutated: true },
        Err(text) => ToolOutcome {
            note: failed_note,
            text,
            is_error: true,
            mutated: false,
        },
    }
}

// ------------------------------------------------------------- the sandbox

/// Why a path in the vault is never read.
const VAULT_REFUSAL: &str = "EACCES: refused: /secrets is private and is never read or changed by an assistant";

pub fn is_private(path: &Path) -> bool {
    path.starts_with("/secrets")
}

/// The folders an assistant may read: the home, the system source tree and
/// the volumes mounted under `/mnt`.
fn read_roots(home: &Path, mounts: &[MountInfo]) -> Vec<PathBuf> {
    let mut roots = vec![home.to_path_buf()];
    roots.extend(
        mounts
            .iter()
            .filter(|m| !m.locked)
            .map(|m| m.path.clone())
            .filter(|p| p == Path::new("/src") || (p.starts_with("/mnt") && p != Path::new("/mnt"))),
    );
    roots
}

/// The path the model named, as a real path inside the user's home — or an
/// explanation of why it is not going to get one. Changes go through this.
pub fn resolve(raw: &str, home: &Path, cwd: &Path) -> Result<PathBuf, String> {
    resolve_with(raw, home, cwd, vfs().as_ref())
}

fn resolve_with(raw: &str, home: &Path, cwd: &Path, fs: &dyn crate::vfs::Vfs) -> Result<PathBuf, String> {
    resolve_in(raw, home, cwd, std::slice::from_ref(&home.to_path_buf()), fs)
}

/// [`resolve_with`] for reads: also allows `/src` and mounted volumes.
pub fn resolve_read(
    raw: &str,
    home: &Path,
    cwd: &Path,
    mounts: &[MountInfo],
    fs: &dyn crate::vfs::Vfs,
) -> Result<PathBuf, String> {
    resolve_in(raw, home, cwd, &read_roots(home, mounts), fs)
}

fn resolve_in(
    raw: &str,
    home: &Path,
    cwd: &Path,
    roots: &[PathBuf],
    fs: &dyn crate::vfs::Vfs,
) -> Result<PathBuf, String> {
    let wanted = expand(raw, home, cwd);
    if is_private(&wanted) {
        return Err(VAULT_REFUSAL.into());
    }
    // Lexically first, so a path that walks out is refused without the disk
    // being touched at all.
    if !roots.iter().any(|root| within(&wanted, root)) {
        return Err(format!(
            "refused: {} is outside {} — this assistant only looks inside the home folder",
            wanted.display(),
            home.display()
        ));
    }
    // Then for real: canonicalising is what follows a symlink, and a link out
    // of the home is exactly the case the lexical check cannot see.
    let real = match fs.canonicalize(&wanted) {
        Ok(real) => real,
        // A mutation may name a leaf that does not exist yet. Resolve the
        // nearest existing ancestor so a symlink cannot smuggle that leaf
        // outside the jail, then put the missing suffix back.
        Err(_) if fs.is_demo() => wanted.clone(),
        Err(first_error) => {
            let mut ancestor = wanted.clone();
            let mut suffix = Vec::new();
            let canonical = loop {
                let Some(name) = ancestor.file_name().map(|name| name.to_os_string()) else {
                    return Err(format!("{}: {first_error}", wanted.display()));
                };
                suffix.push(name);
                if !ancestor.pop() {
                    return Err(format!("{}: {first_error}", wanted.display()));
                }
                if let Ok(real) = fs.canonicalize(&ancestor) {
                    break real;
                }
            };
            suffix.into_iter().rev().fold(canonical, |path, name| path.join(name))
        }
    };
    if is_private(&real) {
        return Err(VAULT_REFUSAL.into());
    }
    let inside = |root: &PathBuf| within(&real, &fs.canonicalize(root).unwrap_or_else(|_| root.clone()));
    if !roots.iter().any(inside) {
        return Err(format!(
            "refused: {} leads outside {} — this assistant only looks inside the home folder",
            wanted.display(),
            home.display()
        ));
    }
    Ok(real)
}

/// `~`, relative paths and `.`/`..` folded away, without touching the disk.
pub fn expand(raw: &str, home: &Path, cwd: &Path) -> PathBuf {
    let raw = raw.trim().trim_matches('"');
    let joined = if raw.is_empty() || raw == "." {
        cwd.to_path_buf()
    } else if raw == "~" {
        home.to_path_buf()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        home.join(rest)
    } else {
        let path = Path::new(raw);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        }
    };
    normalize(&joined)
}

/// `.` and `..` resolved textually. `..` past the root stays at the root,
/// which is what every filesystem does and what keeps the check below honest.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    // Nothing above the root: keep it, so the result stays
                    // absolute and the containment check still means something.
                    out.push(Component::RootDir.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(Component::RootDir.as_os_str());
    }
    out
}

/// Is `path` the home folder, or something inside it?
pub fn within(path: &Path, home: &Path) -> bool {
    path == home || path.starts_with(home)
}

/// `~/rest` for anything under the home, the full path otherwise.
pub fn short(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// One argument by name; empty when the call did not give it.
fn arg<'a>(args: &'a [(String, String)], key: &str) -> &'a str {
    args.iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .unwrap_or("")
}

/// The bus runner's test seam: one bounded walk with a cancel flag.
#[cfg(test)]
pub fn measure_for_test(path: &Path, cancel: &AtomicBool) -> (u64, u32, bool) {
    let mut budget = MEASURE_ENTRIES;
    measure(
        vfs().as_ref(),
        path,
        makepad_widgets::Cx::monotonic_now() + MEASURE_BUDGET_SECS,
        &mut budget,
        0,
        cancel,
    )
}

fn number(text: &str) -> Option<usize> {
    text.trim().parse::<usize>().ok()
}

// ---------------------------------------------------------------- the tools

/// The most matches one `search` returns, and how many entries it looks at.
const SEARCH_HITS: usize = 100;
const SEARCH_ENTRIES: usize = 100_000;

fn search(
    fs: &dyn crate::vfs::Vfs,
    path: &Path,
    query: &str,
    cancel: &AtomicBool,
) -> Result<(String, String), String> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Err("search needs some text to look for".into());
    }
    if !fs.is_dir(path) {
        return Err(format!("{} is not a folder", path.display()));
    }
    let deadline = makepad_widgets::Cx::monotonic_now() + MEASURE_BUDGET_SECS;
    let mut budget = SEARCH_ENTRIES;
    let mut hits = Vec::new();
    let mut complete = true;
    let mut folders = std::collections::VecDeque::from([path.to_path_buf()]);
    'walk: while let Some(folder) = folders.pop_front() {
        let Ok(entries) = fs.read_dir(&folder, false) else { continue };
        for entry in entries {
            if budget == 0
                || hits.len() >= SEARCH_HITS
                || cancel.load(Ordering::Relaxed)
                || makepad_widgets::Cx::monotonic_now() >= deadline
            {
                complete = false;
                break 'walk;
            }
            budget -= 1;
            if is_private(&entry.path) {
                continue;
            }
            if entry.name.to_lowercase().contains(&query) {
                hits.push(format!("{}  {}", if entry.is_dir { "dir " } else { "file" }, entry.path.display()));
            }
            if entry.is_dir && !fs.is_symlink(&entry.path).unwrap_or(false) {
                folders.push_back(entry.path);
            }
        }
    }
    let count = hits.len();
    let mut out = format!(
        "{count} matches under {}{}\n",
        path.display(),
        if complete { "" } else { " (the search stopped early, so there may be more)" },
    );
    out.push_str(&hits.join("\n"));
    Ok((format!("{count} matches"), out))
}

fn volumes(home: &Path, mounts: &[MountInfo]) -> ToolOutcome {
    let mut out = String::new();
    for root in read_roots(home, mounts) {
        let mount = vfs::stat_mount(mounts, &root);
        let label = if root == home { "Home" } else { mount.map_or("Volume", |m| m.label.as_str()) };
        out.push_str(&format!("{label}  {}", root.display()));
        if let Some(mount) = mount.filter(|m| m.total_bytes > 0) {
            out.push_str(&format!(
                "  {} free of {}",
                model::format_size(mount.free_bytes, false),
                model::format_size(mount.total_bytes, false),
            ));
        }
        if vfs::read_only(mounts, &root) {
            out.push_str("  read-only");
        }
        out.push('\n');
    }
    ToolOutcome { note: "listed the volumes".into(), text: out, is_error: false, mutated: false }
}

/// What a Trash call means for the window's undo journal.
#[derive(Clone, Debug, Default)]
pub struct TrashEffect {
    /// Entries `Cmd+Z` can put back.
    pub trashed: Vec<TrashEntry>,
    /// Entries that left the Trash and can no longer be undone.
    pub retired: Vec<String>,
}

/// The tools [`trash_tool`] answers. Only the desktop bus has them.
pub fn is_trash_tool(name: &str) -> bool {
    matches!(name, "move_to_trash" | "trash_list" | "put_back" | "empty_trash" | "delete_permanent")
}

/// Run one Trash tool on the service worker. Deletion only arrives here after
/// the router's confirmation.
pub fn trash_tool(job: &ToolJob, cancel: &AtomicBool) -> (ToolOutcome, TrashEffect) {
    let fs = vfs();
    let store = match TrashBackend::system() {
        Ok(store) => store,
        Err(error) => return (failed(error.to_string()), TrashEffect::default()),
    };
    if job.name == "move_to_trash" {
        trash_with_vfs(job, fs.as_ref(), &store)
    } else if fs.is_demo() {
        (failed("the demo has no Trash entries"), TrashEffect::default())
    } else {
        entry_tool(job, fs.as_ref(), &store, cancel)
    }
}

fn failed(text: impl Into<String>) -> ToolOutcome {
    ToolOutcome { note: "Trash unchanged".into(), text: text.into(), is_error: true, mutated: false }
}

/// The most entries one `trash_list` names. The totals cover all of them.
const TRASH_LISTED: usize = 200;

fn entry_tool(job: &ToolJob, fs: &dyn crate::vfs::Vfs, store: &TrashBackend, cancel: &AtomicBool)
    -> (ToolOutcome, TrashEffect) {
    use makepad_strict_json::{self as json, Value};
    let mut effect = TrashEffect::default();
    let entries = match store.list() {
        Ok(entries) => entries,
        Err(error) => return (failed(error.to_string()), effect),
    };
    let bytes: u64 = entries.iter().map(|e| e.size_bytes).sum();
    let done = |note: String, text: String, mutated| ToolOutcome { note, text, is_error: false, mutated };
    let id = arg(&job.args, "id");
    let found = entries.iter().find(|e| e.id == id);
    let outcome = match job.name.as_str() {
        "trash_list" => {
            let int = |n: u64| Value::Int(i64::try_from(n).unwrap_or(i64::MAX));
            let listed = entries.iter().filter(|e| !is_private(&e.original_path)).take(TRASH_LISTED)
                .map(|e| json::obj(vec![
                    ("id", json::s(e.id.clone())),
                    ("display_name", json::s(e.display_name.clone())),
                    ("original_path", json::s(e.original_path.display().to_string())),
                    ("trashed_at_unix", Value::Int(e.trashed_at_unix)),
                    ("size_bytes", int(e.size_bytes)),
                ]))
                .collect();
            let text = json::obj(vec![
                ("item_count", int(entries.len() as u64)),
                ("total_bytes", int(bytes)),
                ("entries", Value::Arr(listed)),
            ]).to_json();
            done("listed the Trash".into(), text, false)
        }
        "put_back" => {
            let Some(entry) = found else { return (failed("no Trash entry has that id"), effect) };
            let home = fs.canonicalize(&job.home).unwrap_or_else(|_| job.home.clone());
            if is_private(&entry.original_path) {
                return (refused(&entry.display_name, VAULT_REFUSAL), effect);
            }
            if !within(&entry.original_path, &home) && !within(&entry.original_path, &job.home) {
                return (refused(&entry.display_name, "refused: that item came from outside the home folder"), effect);
            }
            match crate::ops::put_back_entry(store, entry, RestoreConflictPolicy::Fail) {
                Ok(path) => {
                    effect.retired.push(entry.id.clone());
                    let shown = short(&path, &job.home);
                    done(format!("put back {shown}"), format!("put back {shown}"), true)
                }
                Err(error) => failed(error.to_string()),
            }
        }
        "empty_trash" | "delete_permanent" => {
            let chosen = if job.name == "empty_trash" {
                // The confirmation showed these numbers: delete that Trash or nothing.
                if number(arg(&job.args, "item_count")) != Some(entries.len())
                    || arg(&job.args, "total_bytes").parse::<u64>().ok() != Some(bytes) {
                    return (refused("the Trash", format!(
                        "refused: the Trash holds {} items and {bytes} bytes; pass exactly those", entries.len())), effect);
                }
                entries
            } else {
                match found {
                    Some(entry) if entry.display_name == arg(&job.args, "name") => vec![entry.clone()],
                    _ => return (refused("that entry", "refused: no Trash entry has that id and name"), effect),
                }
            };
            let mut deleted = 0;
            let result = crate::ops::delete_entries(store, &chosen, cancel, &mut |p| deleted = p.deleted_items);
            effect.retired = chosen.iter()
                .filter(|e| std::fs::symlink_metadata(&e.trashed_path).is_err())
                .map(|e| e.id.clone()).collect();
            let text = format!("permanently deleted {deleted} of {} item(s)", chosen.len());
            match result {
                Ok(()) => done(text.clone(), text, deleted > 0),
                Err(error) => ToolOutcome {
                    note: "could not finish deleting".into(),
                    text: format!("{text}: {error}"),
                    is_error: true,
                    mutated: deleted > 0,
                },
            }
        }
        other => failed(format!("there is no tool called {other}")),
    };
    (outcome, effect)
}

fn trash_with_vfs(job: &ToolJob, fs: &dyn crate::vfs::Vfs, store: &TrashBackend) -> (ToolOutcome, TrashEffect) {
    let none = |outcome| (outcome, TrashEffect::default());
    let raw = arg(&job.args, "path").trim();
    if raw.is_empty() {
        return none(refused("nothing", "refused: name the item to move to the Trash"));
    }
    let wanted = expand(raw, &job.home, &job.cwd);
    let shown = short(&wanted, &job.home);
    let (Some(parent), Some(name)) = (wanted.parent(), wanted.file_name()) else {
        return none(refused(&shown, "refused: that item cannot be moved to the Trash"));
    };
    // The parent is resolved and the name kept, so a link is trashed itself
    // and never what it points at.
    let parent = match resolve_with(&parent.to_string_lossy(), &job.home, &job.cwd, fs) {
        Ok(parent) => parent,
        Err(error) => return none(refused(&shown, error)),
    };
    let target = parent.join(name);
    let home = fs.canonicalize(&job.home).unwrap_or_else(|_| job.home.clone());
    let mounts = fs.mounts();
    if target == home
        || is_private(&target)
        || vfs::read_only(&mounts, &target)
        || mounts.iter().any(|m| m.path == target)
        || model::inside_trash(&target, &model::trash_root(&job.home))
    {
        return none(refused(&shown, format!("refused: {shown} cannot be moved to the Trash")));
    }
    if !fs.exists(&target) && !fs.is_symlink(&target).unwrap_or(false) {
        return none(refused(&shown, format!("refused: there is nothing at {shown}")));
    }
    let request = OpRequest {
        id: 0,
        kind: OpKind::Trash,
        sources: vec![target],
        trash_ids: Vec::new(),
        dest_dir: parent,
        new_name: None,
    };
    let mut effect = TrashEffect::default();
    // The in-memory tree changes at once; a real disk is changed here, on this worker.
    let result = if fs.is_instant() {
        fs.perform(&request).map(|outcome| {
            if let Some(Undo::Trashed { entries }) = outcome.undo {
                effect.trashed = entries;
            }
        })
    } else {
        crate::ops::trash_now(store, &request, mounts, model::trash_root(&job.home))
            .map(|entries| effect.trashed = entries)
    };
    let outcome = mutation(
        result.map(|()| format!("moved {shown} to the Trash")),
        format!("trashed {shown}"),
        format!("could not move {shown} to the Trash"),
    );
    (outcome, effect)
}

fn mkdir(fs: &dyn crate::vfs::Vfs, path: &Path, shown: &str) -> ToolOutcome {
    if fs.exists(path) {
        return refused(shown, format!("refused: {shown} already exists"));
    }
    mutation(
        fs.mkdir(path).map(|()| format!("created folder {shown}")),
        format!("created {shown}"),
        format!("could not create {shown}"),
    )
}

fn rename(
    fs: &dyn crate::vfs::Vfs,
    path: &Path,
    new_name: &str,
    home: &Path,
    shown: &str,
) -> ToolOutcome {
    if let Some(problem) = crate::rename::name_error(new_name) {
        return refused(shown, format!("refused: {problem}"));
    }
    if new_name.contains('\\') {
        return refused(shown, "refused: a name cannot contain a path separator");
    }
    if path == home {
        return refused(shown, "refused: the home folder itself cannot be renamed");
    }
    if !fs.exists(path) {
        return refused(shown, format!("refused: there is nothing at {shown}"));
    }
    let Some(parent) = path.parent() else {
        return refused(shown, format!("refused: {shown} has no parent folder"));
    };
    let target = parent.join(new_name);
    if !within(&target, home) {
        return refused(shown, "refused: the renamed path would leave the home folder");
    }
    if fs.exists(&target) {
        return refused(
            shown,
            format!("refused: {} already exists", short(&target, home)),
        );
    }
    let target_shown = short(&target, home);
    mutation(
        fs.rename(path, &target)
            .map(|()| format!("renamed {shown} to {target_shown}")),
        format!("renamed {shown} to {new_name}"),
        format!("could not rename {shown}"),
    )
}

fn list_dir(fs: &dyn crate::vfs::Vfs, path: &Path) -> Result<(String, String), String> {
    if !fs.is_dir(path) {
        return Err(format!("{} is not a folder", path.display()));
    }
    let entries = fs.read_dir(path, false)?;
    let total = entries.len();
    let mut out = format!("{} — {total} entries", path.display());
    if total > LIST_LIMIT {
        out.push_str(&format!(" (first {LIST_LIMIT} shown)"));
    }
    out.push('\n');
    for entry in entries.iter().take(LIST_LIMIT) {
        out.push_str(&format!(
            "{}  {:<10}  {}\n",
            if entry.is_dir { "dir " } else { "file" },
            entry.size_text(),
            entry.name,
        ));
    }
    Ok((format!("{total} entries"), out))
}

fn read_file(fs: &dyn crate::vfs::Vfs, path: &Path, max_bytes: usize) -> Result<(String, String), String> {
    if fs.is_dir(path) {
        return Err(format!(
            "{} is a folder — use list_dir on it",
            path.display()
        ));
    }
    let size = fs.stat(path)?.size;
    let data = fs.read_bytes(path, max_bytes.clamp(1, READ_LIMIT))?;
    let kind = model::kind_for(path, false);
    let looked_at = data.len().min(4096);
    if data[..looked_at].contains(&0) {
        return Ok((
            "binary".to_string(),
            format!(
                "{} is a {} of {} — not text, so there is nothing to read out of it here",
                path.display(),
                kind.label().to_lowercase(),
                model::format_size(size, false),
            ),
        ));
    }
    let cut = data.len();
    let text = match std::str::from_utf8(&data[..cut]) {
        Ok(text) => text.to_string(),
        Err(error) if error.valid_up_to() > cut / 2 => {
            String::from_utf8_lossy(&data[..error.valid_up_to()]).into_owned()
        }
        Err(_) => {
            return Ok((
                "binary".to_string(),
                format!(
                    "{} is a {} of {} — not text",
                    path.display(),
                    kind.label().to_lowercase(),
                    model::format_size(size, false),
                ),
            ))
        }
    };
    let mut out = format!(
        "{} — {}{}\n",
        path.display(),
        model::format_size(size, false),
        if (cut as u64) < size {
            format!(", first {} shown", model::format_size(cut as u64, false))
        } else {
            String::new()
        },
    );
    out.push_str(&text);
    Ok((model::format_size(cut as u64, false), out))
}

fn stat(fs: &dyn crate::vfs::Vfs, path: &Path) -> Result<(String, String), String> {
    let entry = entry_for(fs, path)?;
    let mut out = format!(
        "{}\nkind: {}\nsize: {}\nmodified: {}",
        path.display(),
        entry.kind_text(),
        if entry.is_dir {
            entry.size_text()
        } else {
            model::format_size(entry.size, false)
        },
        entry.modified_text(),
    );
    if !entry.permissions.is_empty() {
        out.push_str(&format!("\npermissions: {}", entry.permissions));
    }
    Ok((entry.kind_text().to_lowercase(), out))
}

/// The entry for one path: straight off the disk when there is one, out of the
/// parent's listing otherwise (which is the only way the demo can answer).
fn entry_for(fs: &dyn crate::vfs::Vfs, path: &Path) -> Result<FileEntry, String> {
    if let Ok(entry) = fs.stat(path) {
        return Ok(entry);
    }
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent to look in", path.display()))?;
    fs
        .read_dir(parent, true)?
        .into_iter()
        .find(|e| e.path == path)
        .ok_or_else(|| format!("there is nothing at {}", path.display()))
}

fn summary(
    fs: &dyn crate::vfs::Vfs,
    path: &Path,
    top: usize,
    cancel: &AtomicBool,
    progress: &dyn Fn(u16),
) -> Result<(String, String), String> {
    if !fs.is_dir(path) {
        // A file has no children; saying so beats an empty table.
        return stat(fs, path);
    }
    let entries = fs.read_dir(path, false)?;
    let deadline = makepad_widgets::Cx::monotonic_now() + MEASURE_BUDGET_SECS;
    let mut budget = MEASURE_ENTRIES;
    let mut measured: Vec<(String, u64, u32, bool)> = Vec::new();
    let mut complete = true;
    for (index, entry) in entries.iter().enumerate() {
        if entry.is_dir {
            let (bytes, files, done) = measure(fs, &entry.path, deadline, &mut budget, 0, cancel);
            complete &= done;
            measured.push((entry.name.clone(), bytes, files, done));
        } else {
            measured.push((entry.name.clone(), entry.size, 1, true));
        }
        if cancel.load(Ordering::Relaxed) {
            // The caller gave up: what is measured so far is a floor, said so
            // below; the runner turns the whole answer into "cancelled".
            complete = false;
            break;
        }
        progress(((index + 1) * 1000 / entries.len().max(1)) as u16);
    }
    let total: u64 = measured.iter().map(|m| m.1).sum();
    let files: u32 = measured.iter().map(|m| m.2).sum();
    measured.sort_by(|a, b| b.1.cmp(&a.1));
    let shown = measured.len().min(top);
    let mut out = format!(
        "{} — {} in {} files across {} entries{}\n",
        path.display(),
        model::format_size(total, false),
        files,
        entries.len(),
        if complete {
            ""
        } else {
            " (the walk was cut short, so the sizes are a floor)"
        },
    );
    for (name, bytes, count, done) in measured.iter().take(shown) {
        out.push_str(&format!(
            "{:>10}{}  {:>5.1}%  {} ({} files)\n",
            model::format_size(*bytes, false),
            if *done { " " } else { "+" },
            *bytes as f64 * 100.0 / total.max(1) as f64,
            name,
            count,
        ));
    }
    if measured.len() > shown {
        out.push_str(&format!("…and {} smaller\n", measured.len() - shown));
    }
    Ok((format!("{} entries", entries.len()), out))
}

/// A folder's recursive bytes and file count, bounded by a deadline, an entry
/// budget and a depth. Returns false when it ran out of one of them — a number
/// that stopped early is a floor, and the caller says so rather than passing
/// it off as the answer.
fn measure(
    fs: &dyn crate::vfs::Vfs,
    path: &Path,
    deadline: f64,
    budget: &mut usize,
    depth: usize,
    cancel: &AtomicBool,
) -> (u64, u32, bool) {
    if depth >= MEASURE_DEPTH
        || *budget == 0
        || makepad_widgets::Cx::monotonic_now() >= deadline
        || cancel.load(Ordering::Relaxed)
    {
        return (0, 0, false);
    }
    // Never walk through a link: the tree below it is somebody else's, and it
    // can lead straight back to where we started.
    if fs.is_symlink(path).unwrap_or(false) {
        return (0, 0, true);
    }
    if model::skip_for_scan(path, &fs.home()) {
        return (0, 0, true);
    }
    let Ok(entries) = fs.read_dir(path, true) else {
        return (0, 0, true);
    };
    let mut bytes = 0u64;
    let mut files = 0u32;
    let mut complete = true;
    for entry in entries {
        *budget = budget.saturating_sub(1);
        if entry.is_dir {
            let (child_bytes, child_files, done) =
                measure(fs, &entry.path, deadline, budget, depth + 1, cancel);
            bytes += child_bytes;
            files += child_files;
            complete &= done;
        } else {
            bytes += entry.size;
            files += 1;
        }
        if *budget == 0
            || makepad_widgets::Cx::monotonic_now() >= deadline
            || cancel.load(Ordering::Relaxed)
        {
            return (bytes, files, false);
        }
    }
    (bytes, files, complete)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::Vfs;

    fn home() -> PathBuf {
        PathBuf::from("/Users/someone")
    }

    #[test]
    fn a_tilde_path_lands_in_the_home() {
        let cwd = home().join("Documents");
        assert_eq!(
            expand("~/Documents/notes", &home(), &cwd),
            home().join("Documents/notes")
        );
        assert_eq!(expand("~", &home(), &cwd), home());
        // Nothing at all means "where the user is".
        assert_eq!(expand("", &home(), &cwd), cwd);
    }

    #[test]
    fn a_relative_path_is_read_from_the_folder_the_user_is_in() {
        let cwd = home().join("Pictures");
        assert_eq!(expand("holiday", &home(), &cwd), cwd.join("holiday"));
        assert_eq!(expand("./holiday/..", &home(), &cwd), cwd);
    }

    #[test]
    fn dot_dot_is_folded_away_before_anything_is_read() {
        let cwd = home().join("Documents");
        assert_eq!(expand("~/a/../b", &home(), &cwd), home().join("b"));
        assert_eq!(expand("../Pictures", &home(), &cwd), home().join("Pictures"));
        // Past the root it stops at the root rather than going negative.
        assert_eq!(expand("/../../..", &home(), &cwd), PathBuf::from("/"));
    }

    #[test]
    fn paths_outside_the_home_are_refused() {
        let cwd = home();
        for escape in [
            "/etc/passwd",
            "~/../../etc/passwd",
            "../../../etc",
            "/Users/someone_else/Documents",
            "/",
        ] {
            let error = resolve(escape, &home(), &cwd)
                .expect_err(&format!("{escape} should have been refused"));
            assert!(
                error.contains("refused"),
                "{escape} gave the wrong reason: {error}"
            );
        }
    }

    #[test]
    fn a_sibling_whose_name_starts_with_the_home_is_not_inside_it() {
        // The string "/Users/someone-backup" starts with "/Users/someone",
        // and a prefix test on strings rather than components would let it in.
        assert!(!within(Path::new("/Users/someone-backup/x"), &home()));
        assert!(within(Path::new("/Users/someone/x"), &home()));
        assert!(within(&home(), &home()));
    }

    #[test]
    fn the_home_itself_resolves() {
        // Uses the real home, because resolve() canonicalises.
        let real_home = model::home_dir();
        let resolved = resolve("~", &real_home, &real_home);
        assert!(resolved.is_ok(), "{resolved:?}");
    }

    #[cfg(feature = "chat")]
    #[test]
    fn every_tool_has_a_schema_and_a_safe_name() {
        let tools = tools();
        assert_eq!(tools.len(), 8);
        for tool in &tools {
            assert!(tool
                .name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_'));
            assert!(tool.parameters.starts_with('{'));
            assert!(tool.parameters.contains("\"properties\""));
            assert!(!tool.description.is_empty());
        }
        assert!(tools.iter().any(|tool| tool.name == "mkdir"));
        assert!(tools.iter().any(|tool| tool.name == "rename"));
        assert!(!tools.iter().any(|tool| tool.name.contains("trash")));
    }

    #[test]
    fn the_bus_manifest_has_the_table_and_validates() {
        let manifest = service_manifest();
        assert_eq!(manifest.id, "files");
        manifest.validate().expect("a manifest the wire accepts");
        assert_eq!(manifest.tools.len(), TOOL_TABLE.len() + BUS_TABLE.len());
        for ((name, description, schema, risk), tool) in TOOL_TABLE.iter().chain(&BUS_TABLE).zip(&manifest.tools) {
            assert_eq!(tool.name, *name);
            assert_eq!(tool.description, *description);
            assert_eq!(tool.parameters, *schema);
            assert_eq!(tool.risk, *risk);
            assert!(schema.contains(r#""type":"object""#), "{name}: an argument object");
        }
        for name in ["list_dir", "read_file", "stat", "treemap_summary", "search", "volumes", "state", "get_selection"] {
            assert_eq!(manifest.tool(name).unwrap().risk, Risk::Read);
        }
        for name in ["mkdir", "rename", "move_to_trash", "empty_trash", "delete_permanent"] {
            assert_eq!(manifest.tool(name).unwrap().risk, Risk::Destructive);
        }
        assert_eq!(manifest.tool("trash_list").unwrap().risk, Risk::Read);
        assert_eq!(manifest.tool("put_back").unwrap().risk, Risk::Act);
    }

    fn demo_job(home: &Path, name: &str, args: &[(&str, &str)]) -> ToolJob {
        ToolJob {
            name: name.to_string(),
            args: args
                .iter()
                .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
                .collect(),
            cwd: home.join("Documents"),
            home: home.to_path_buf(),
        }
    }

    #[test]
    fn mkdir_and_rename_mutate_the_demo_vfs() {
        let fs = crate::demo::DemoVfs::new();
        let home = fs.home();
        let created = home.join("Documents/assistant-created");
        let renamed = home.join("Documents/assistant-renamed");

        let outcome = run_with_vfs(
            &demo_job(&home, "mkdir", &[("path", "assistant-created")]),
            &fs,
            &AtomicBool::new(false),
            &|_| {},
        );
        assert!(!outcome.is_error, "{}", outcome.text);
        assert!(outcome.mutated);
        assert!(fs.is_dir(&created));

        let outcome = run_with_vfs(
            &demo_job(
                &home,
                "rename",
                &[("path", "assistant-created"), ("new_name", "assistant-renamed")],
            ),
            &fs,
            &AtomicBool::new(false),
            &|_| {},
        );
        assert!(!outcome.is_error, "{}", outcome.text);
        assert!(!fs.exists(&created));
        assert!(fs.is_dir(&renamed));
    }

    #[test]
    fn every_mutation_refuses_a_jail_escape() {
        let fs = crate::demo::DemoVfs::new();
        let home = fs.home();
        for (tool, args) in [
            ("mkdir", vec![("path", "/Outside/new")]),
            ("rename", vec![("path", "/Outside/item"), ("new_name", "new")]),
        ] {
            let outcome = run_with_vfs(
                &demo_job(&home, tool, &args),
                &fs,
                &AtomicBool::new(false),
                &|_| {},
            );
            assert!(outcome.is_error, "{tool}");
            assert!(outcome.text.contains("refused"), "{tool}: {}", outcome.text);
            assert!(!outcome.mutated, "{tool}");
        }
    }

    #[test]
    fn reads_reach_source_and_volumes_but_never_the_vault() {
        let fs = crate::demo::DemoVfs::new();
        let home = fs.home();
        let mounts: Vec<MountInfo> = ["/", "/src", "/mnt/Backup", "/secrets"]
            .iter()
            .map(|path| MountInfo { path: (*path).into(), ..MountInfo::default() })
            .collect();
        for path in ["/src/lib.rs", "/mnt/Backup/a", "~/Documents"] {
            assert!(resolve_read(path, &home, &home, &mounts, &fs).is_ok(), "{path}");
        }
        for path in ["/secrets", "/secrets/key", "/src/../secrets/key", "/mnt/Other", "/etc/passwd"] {
            let error = resolve_read(path, &home, &home, &mounts, &fs).unwrap_err();
            assert!(error.contains("refused"), "{path}: {error}");
            assert_eq!(error.starts_with("EACCES"), path.contains("secrets"), "{path}: {error}");
        }
        assert!(resolve_with("/src/new", &home, &home, &fs).is_err(), "changes stay in the home");
    }

    #[test]
    fn trash_tools_move_list_restore_and_delete_only_what_was_confirmed() {
        let root = std::env::temp_dir().join(format!("files-trash-tools-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let home = std::fs::canonicalize(&root).unwrap();
        std::fs::create_dir(home.join("Documents")).unwrap();
        let store = TrashBackend::with_root(home.join(".Trash"), "Test".into(), 1);
        let fs = crate::vfs::RealVfs;
        let cancel = AtomicBool::new(false);
        let call = |name: &str, args: &[(&str, &str)]| entry_tool(&demo_job(&home, name, args), &fs, &store, &cancel);
        let file = home.join("Documents/a.txt");
        std::fs::write(&file, b"four").unwrap();

        let job = demo_job(&home, "move_to_trash", &[("path", "a.txt")]);
        let (outcome, effect) = trash_with_vfs(&job, &fs, &store);
        assert!(outcome.mutated, "{}", outcome.text);
        assert!(!file.exists());
        let id = effect.trashed[0].id.clone();
        let listed = call("trash_list", &[]).0;
        assert!(listed.text.contains(&id) && listed.text.contains(r#""total_bytes":4"#), "{}", listed.text);

        let (outcome, effect) = call("put_back", &[("id", &id)]);
        assert!(outcome.mutated && file.exists(), "{}", outcome.text);
        assert_eq!(effect.retired, [id]);

        // Put Back never replaces what took the name since.
        let id = store.trash(&file, Default::default()).unwrap().entry.id;
        std::fs::write(&file, b"newer").unwrap();
        assert!(call("put_back", &[("id", &id)]).0.is_error);
        assert_eq!(std::fs::read(&file).unwrap(), b"newer");

        assert!(call("empty_trash", &[("item_count", "1"), ("total_bytes", "5")]).0.is_error);
        assert!(call("delete_permanent", &[("id", &id), ("name", "other")]).0.is_error);
        assert_eq!(store.list().unwrap().len(), 1);
        assert!(call("delete_permanent", &[("id", &id), ("name", "a.txt")]).0.mutated);
        store.trash(&file, Default::default()).unwrap();
        assert!(call("empty_trash", &[("item_count", "1"), ("total_bytes", "5")]).0.mutated);
        assert!(store.list().unwrap().is_empty());

        let (outcome, _) = trash_with_vfs(&demo_job(&home, "move_to_trash", &[("path", "/secrets/key")]), &fs, &store);
        assert!(outcome.text.contains("EACCES"), "{}", outcome.text);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn search_finds_names_and_trash_moves_only_home_items() {
        let fs = crate::demo::DemoVfs::new();
        let home = fs.home();
        let made = home.join("Documents/needle-folder");
        // The in-memory tree has its own Trash; this store stays untouched.
        let store = TrashBackend::with_root(home.join("unused-trash"), "Test".into(), 1);
        let run = |name: &str, args: &[(&str, &str)]| {
            run_with_vfs(&demo_job(&home, name, args), &fs, &AtomicBool::new(false), &|_| {})
        };
        assert!(!run("mkdir", &[("path", "needle-folder")]).is_error);
        let found = run("search", &[("query", "NEEDLE"), ("path", "~")]);
        assert!(found.text.contains("needle-folder"), "{}", found.text);
        assert!(run("move_to_trash", &[("path", "needle-folder")]).is_error, "the panel has no Trash");
        assert!(fs.exists(&made));
        for path in ["", "~", "/Outside/item", "/secrets/key", "missing-item"] {
            let outcome = trash_with_vfs(&demo_job(&home, "move_to_trash", &[("path", path)]), &fs, &store).0;
            assert!(outcome.is_error && !outcome.mutated, "{path:?}: {}", outcome.text);
        }
        let outcome = trash_with_vfs(&demo_job(&home, "move_to_trash", &[("path", "needle-folder")]), &fs, &store).0;
        assert!(!outcome.is_error && outcome.mutated, "{}", outcome.text);
        assert!(!fs.exists(&made));
    }

    #[test]
    fn a_cancelled_walk_answers_at_once_and_says_it_is_a_floor() {
        // Cancel before the first child: the walk returns immediately and
        // the summary carries the floor marker. The home is a made-up one
        // under the temp dir: a walk of the real home descends into
        // Desktop, Documents and Downloads, and on macOS the first look into
        // those blocks on a permission dialog nobody at a CI box answers.
        let root = std::fs::canonicalize(std::env::temp_dir())
            .unwrap()
            .join(format!("files-chat-tools-cancel-{}", std::process::id()));
        let home = root.join("home");
        std::fs::create_dir_all(home.join("Documents/notes")).unwrap();
        std::fs::create_dir_all(home.join("Downloads")).unwrap();
        std::fs::write(home.join("Documents/notes/a.txt"), b"a").unwrap();
        std::fs::write(home.join("Downloads/b.bin"), vec![0u8; 4096]).unwrap();
        let cancel = AtomicBool::new(true);
        let job = ToolJob {
            name: "treemap_summary".to_string(),
            args: vec![("path".to_string(), "~".to_string())],
            cwd: home.clone(),
            home,
        };
        let started = makepad_widgets::Cx::monotonic_now();
        let outcome = run_with(&job, &cancel, &|_| {});
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            makepad_widgets::Cx::monotonic_now() - started < 2.0,
            "the flag must be honoured at once"
        );
        assert!(!outcome.is_error, "{}", outcome.text);
        assert!(outcome.text.contains("cut short"), "{}", outcome.text);
    }

    #[test]
    fn an_unknown_tool_is_an_error_not_a_panic() {
        let home = model::home_dir();
        let outcome = run(&ToolJob {
            name: "rm_rf".to_string(),
            args: vec![("path".to_string(), "~".to_string())],
            cwd: home.clone(),
            home,
        });
        assert!(outcome.is_error);
        assert!(outcome.text.contains("no tool called"));
    }

    #[test]
    fn a_refused_path_never_reaches_a_tool() {
        let home = model::home_dir();
        let outcome = run(&ToolJob {
            name: "read_file".to_string(),
            args: vec![("path".to_string(), "/etc/passwd".to_string())],
            cwd: home.clone(),
            home,
        });
        assert!(outcome.is_error);
        assert!(outcome.text.contains("refused"));
        assert!(!outcome.text.contains("root:"));
    }
}
