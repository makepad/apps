//! File operations run on a single worker. Reversible moves and Trash
//! receipts feed the undo journal. Permanent deletion requires the IDs
//! of the Trash entries the user confirmed.

#[path = "trash.rs"]
mod trash;
pub(crate) use trash::{delete as delete_entries, put_back as put_back_entry};

use crate::vfs::{self, MountInfo};
use makepad_file_preview::quarantine;
use makepad_file_trash::{TrashBackend, TrashEntry};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};

use makepad_widgets::makepad_platform::thread::{ThreadOptions, ThreadSpawner};
use makepad_widgets::Cx;

#[cfg(test)]
use std::thread;
#[cfg(test)]
use std::time::Duration;

// ---------------------------------------------------------------------
// Vocabulary
// ---------------------------------------------------------------------

/// What an operation does. The UI shows these words, so they are the
/// vocabulary of the progress row and the undo status line — change one
/// and the on-screen language changes with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Copy,
    Move,
    /// Move on the same volume, copy when crossing volumes.
    Drop,
    Rename,
    NewFolder,
    Trash,
    RestoreFromTrash,
    DeletePermanent,
    EmptyTrash,
    /// Delete a live item without passing through the Trash.
    DeleteImmediately,
    /// Destroy a Vault item.
    Shred,
}

impl OpKind {
    pub fn is_trash(self) -> bool {
        matches!(self, Self::Trash | Self::RestoreFromTrash | Self::DeletePermanent | Self::EmptyTrash
            | Self::DeleteImmediately | Self::Shred)
    }

    /// The present-participle the progress row shows next to the file name,
    /// e.g. "Copying report.txt".
    pub fn verb(self) -> &'static str {
        match self {
            OpKind::Copy => "Copying",
            OpKind::Move => "Moving",
            OpKind::Rename => "Renaming",
            OpKind::NewFolder => "Creating",
            OpKind::Drop => "Transferring",
            OpKind::Trash => "Moving to Trash",
            OpKind::RestoreFromTrash => "Putting back",
            OpKind::DeletePermanent | OpKind::DeleteImmediately => "Deleting",
            OpKind::Shred => "Shredding",
            OpKind::EmptyTrash => "Emptying Trash",
        }
    }
}

/// One job handed to the worker. A single request can carry many sources
/// (a multi-select copy/move) but exactly one destination, because a
/// paste always lands in one folder at a time.
#[derive(Clone, Debug)]
pub struct OpRequest {
    /// Chosen by the caller (not the engine) so the caller can correlate a
    /// submitted job with the [`OpUpdate`]s that come back for it before
    /// the worker has even looked at it.
    pub id: u64,
    pub kind: OpKind,
    /// The files/folders acted on. Empty for [`OpKind::NewFolder`], which
    /// creates rather than consumes.
    pub sources: Vec<PathBuf>,
    /// Stable IDs paired with sources for Put Back and confirmed deletion.
    /// A later arrival can reuse an earlier payload's filename.
    pub trash_ids: Vec<String>,
    /// Where they land (Copy/Move), the folder the new folder is made in
    /// (NewFolder). Rename stays in the source's own parent.
    pub dest_dir: PathBuf,
    /// Rename's new name / NewFolder's name. Ignored otherwise.
    pub new_name: Option<String>,
}

/// How to undo one finished operation. The [`Journal`] stores these; the
/// engine hands one back on every successful (or partially-cancelled) move
/// or rename. A copy or a new folder has no undo.
#[derive(Clone, Debug, PartialEq)]
pub enum Undo {
    /// Put `to` back as `from` (rename and move are the same undo). Refused
    /// when something now occupies `from`.
    Moved { pairs: Vec<(PathBuf, PathBuf)> },
    Trashed { entries: Vec<TrashEntry> },
}

impl Undo {
    /// A one-line description for the status bar, e.g. "Undo move of 3
    /// items". Singular items get their own name so a status line about
    /// one file reads like it is about that file, not a count of one.
    pub fn describe(&self) -> String {
        match self {
            Undo::Trashed { entries } => match entries.as_slice() {
                [entry] => format!("Put back “{}”", entry.display_name),
                entries => format!("Put back {} items", entries.len()),
            },
            Undo::Moved { pairs } => match pairs.as_slice() {
                [(_, to)] => format!("Undo move of \"{}\"", display_name(to)),
                pairs => format!("Undo move of {} items", pairs.len()),
            },
        }
    }
}

fn moved_undo(pairs: Vec<(PathBuf, PathBuf)>) -> Option<Undo> {
    if pairs.is_empty() {
        None
    } else {
        Some(Undo::Moved { pairs })
    }
}

/// What the worker sends back. Drained on the UI thread via [`Ops::drain`].
#[derive(Clone, Debug)]
pub enum OpUpdate {
    /// Counts items for Trash operations and bytes for file transfers.
    Progress {
        id: u64,
        kind: OpKind,
        done: u64,
        total: u64,
        current: String,
    },
    Done {
        id: u64,
        kind: OpKind,
        /// Receipts actually restored or deleted, even for a partial operation.
        retired_ids: Vec<String>,
        message: String,
        undo: Option<Undo>,
        touched: Vec<PathBuf>,
    },
    Failed {
        id: u64,
        kind: OpKind,
        message: String,
    },
    /// Nothing was changed: these are Vault items, which can only be shredded.
    ShredRequired { id: u64, paths: Vec<PathBuf> },
}

// ---------------------------------------------------------------------
// Free functions — the parts with the interesting rules
// ---------------------------------------------------------------------

/// A path in `dir` for `name` that does not collide: "report.txt" becomes
/// "report (2).txt", then "report (3).txt". The suffix goes before the
/// extension so double-clicking the copy still opens it in the same
/// application; a name with no extension, and a dotfile like ".zshrc"
/// (which `Path` already treats as having none), get the suffix at the
/// very end instead.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !crate::vfs::vfs().exists(&candidate) {
        return candidate;
    }
    let (stem, ext) = split_stem_ext(name);
    let mut n: u64 = 2;
    loop {
        let candidate_name = if ext.is_empty() {
            format!("{name} ({n})")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let candidate = dir.join(&candidate_name);
        if !crate::vfs::vfs().exists(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Splits `name` the way [`unique_path`] needs: a dotfile or an
/// extensionless name reports an empty extension, which is the signal to
/// put the disambiguating suffix at the very end rather than splicing it
/// into the middle of the only dot the name has.
fn split_stem_ext(name: &str) -> (String, String) {
    let path = Path::new(name);
    match (path.file_stem(), path.extension()) {
        (Some(stem), Some(ext)) => (stem.to_string_lossy().into_owned(), ext.to_string_lossy().into_owned()),
        _ => (name.to_string(), String::new()),
    }
}

/// Recursive byte total of a path — the size a folder reports in the
/// properties panel and the total a copy is measured against. Never
/// follows symlinks (a link's target is not this path's content, and
/// following it risks double-counting or walking outside the tree
/// entirely), and gives up early with whatever it has counted so far once
/// `cancel` is raised, so a huge folder does not block a cancel forever.
pub fn total_bytes(path: &Path, cancel: &AtomicBool) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if !meta.is_dir() {
        return meta.len();
    }
    let mut total = 0u64;
    let Ok(read_dir) = fs::read_dir(path) else {
        return 0;
    };
    for entry in read_dir.flatten() {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        total += total_bytes(&entry.path(), cancel);
    }
    total
}

/// Copy a file or a whole tree. Reports bytes as it goes through `on_bytes`
/// (called with the number of bytes just written, not the running total)
/// and gives up when `cancel` is raised, leaving whatever has already been
/// written in place: nothing here removes a cancelled copy's partial output.
/// Symlinks are recreated as symlinks, not followed, so copying a folder can
/// never walk out of that folder and copy the rest of the disk.
///
/// Never writes over anything: every file, folder and link is created new,
/// and a name that already exists at `dst` (or inside it) fails the copy
/// with `AlreadyExists` instead of being truncated or merged into.
///
/// Download provenance is marked on each item as soon as it is created, so a
/// partial copy carries it too.
pub fn copy_tree(src: &Path, dst: &Path, cancel: &AtomicBool, on_bytes: &dyn Fn(u64)) -> io::Result<()> {
    if cancel.load(Ordering::SeqCst) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
    }
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        #[cfg(any(unix, windows))]
        let link_target = fs::read_link(src)?;
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&link_target, dst)?;
        }
        #[cfg(windows)]
        {
            let points_at_dir = fs::metadata(src).map(|m| m.is_dir()).unwrap_or(false);
            if points_at_dir {
                std::os::windows::fs::symlink_dir(&link_target, dst)?;
            } else {
                std::os::windows::fs::symlink_file(&link_target, dst)?;
            }
        }
        return copy_provenance(src, dst);
    }
    if meta.is_dir() {
        fs::create_dir(dst)?;
        copy_provenance(src, dst)?;
        let mut entries = fs::read_dir(src)?.collect::<io::Result<Vec<_>>>()?;
        // The sidecar directory goes first: marking a sibling creates it.
        entries.sort_by_key(|entry| entry.file_name() != quarantine::SIDECAR_DIR);
        for entry in entries {
            if cancel.load(Ordering::SeqCst) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            copy_tree(&entry.path(), &dst.join(entry.file_name()), cancel, on_bytes)?;
        }
        Ok(())
    } else {
        copy_file_with_progress(src, dst, cancel, on_bytes)
    }
}

/// The single-file half of [`copy_tree`]: streamed in chunks so `on_bytes`
/// can report as it goes rather than only at the end, and so `cancel` is
/// checked between chunks instead of only between whole files.
fn copy_file_with_progress(src: &Path, dst: &Path, cancel: &AtomicBool, on_bytes: &dyn Fn(u64)) -> io::Result<()> {
    let mut reader = fs::File::open(src)?;
    // `create_new`: an existing file at `dst` fails the copy rather than
    // being truncated, even if it appeared after the name was chosen.
    let mut writer = fs::OpenOptions::new().write(true).create_new(true).open(dst)?;
    copy_provenance(src, dst)?;
    let mut buf = [0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        on_bytes(n as u64);
    }
    // Best-effort: a permissions failure here shouldn't fail a copy whose
    // bytes already landed correctly.
    if let Ok(perm) = fs::metadata(src).map(|m| m.permissions()) {
        let _ = fs::set_permissions(dst, perm);
    }
    Ok(())
}

/// Mark the new item `dst` as `src` is marked: the attribute where the volume
/// takes one, and always the sidecar, which survives volumes that do not.
fn copy_provenance(src: &Path, dst: &Path) -> io::Result<()> {
    // A leftover sidecar never attaches to an arrival.
    quarantine::remove_sidecar(dst)?;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let attribute = xattr::read(src);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let attribute: Option<Vec<u8>> = None;
    // Neither the directory nor the sidecar may redirect through a link.
    let sidecar = quarantine::sidecar_path(src).filter(|path| {
        path.parent().is_some_and(|dir| fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()))
            && fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
    });
    if attribute.is_none() && sidecar.is_none() {
        return Ok(());
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let attributed = attribute.as_ref().is_some_and(|bytes| xattr::set(dst, bytes).is_ok());
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let attributed = false;
    let write = || -> io::Result<()> {
        let target = quarantine::sidecar_path(dst).ok_or_else(|| io::Error::other("Missing destination name"))?;
        // `parent`, with no trailing separator: a link there must not be followed.
        let directory = target.parent().ok_or_else(|| io::Error::other("Missing destination name"))?;
        match fs::create_dir(directory) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ if !fs::symlink_metadata(directory)?.is_dir() => {
                return Err(io::Error::other("Download provenance directory is blocked"));
            }
            _ => {}
        }
        let mut output = fs::File::create_new(&target)?;
        // The attribute is what a reader sees first, so it wins here too.
        match (&attribute, &sidecar) {
            (Some(bytes), _) => output.write_all(bytes),
            (None, Some(sidecar)) => io::copy(&mut fs::File::open(sidecar)?, &mut output).map(drop),
            (None, None) => Ok(()),
        }
    };
    match write() {
        Err(error) if !attributed => Err(error),
        _ => Ok(()),
    }
}

/// The attribute `makepad_file_preview::quarantine` reads, as raw bytes.
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod xattr {
    use std::{
        ffi::{c_char, c_int, c_void, CString},
        io, os::unix::ffi::OsStrExt, path::Path,
    };

    const NAME: &std::ffi::CStr = c"user.makepad.quarantine";
    #[cfg(target_os = "macos")]
    const NOFOLLOW: c_int = 1;

    #[cfg(target_os = "linux")]
    unsafe extern "C" {
        #[cfg_attr(not(makepad_os), link_name = "lgetxattr")]
        fn getxattr(path: *const c_char, name: *const c_char, data: *mut c_void, len: usize) -> isize;
        #[cfg_attr(not(makepad_os), link_name = "lsetxattr")]
        fn setxattr(path: *const c_char, name: *const c_char, data: *const c_void, len: usize, flags: c_int) -> c_int;
    }

    #[cfg(target_os = "macos")]
    unsafe extern "C" {
        fn getxattr(path: *const c_char, name: *const c_char, data: *mut c_void, len: usize, pos: u32, options: c_int) -> isize;
        fn setxattr(path: *const c_char, name: *const c_char, data: *const c_void, len: usize, pos: u32, options: c_int) -> c_int;
    }

    pub(super) fn read(path: &Path) -> Option<Vec<u8>> {
        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let read = |data: &mut [u8]| {
            let out = if data.is_empty() { std::ptr::null_mut() } else { data.as_mut_ptr().cast() };
            // SAFETY: both strings are terminated and the output points to
            // data.len() writable bytes. A zero length asks for the size.
            #[cfg(target_os = "linux")]
            let n = unsafe { getxattr(path.as_ptr(), NAME.as_ptr(), out, data.len()) };
            #[cfg(target_os = "macos")]
            let n = unsafe { getxattr(path.as_ptr(), NAME.as_ptr(), out, data.len(), 0, NOFOLLOW) };
            usize::try_from(n).ok()
        };
        let mut data = vec![0; read(&mut [])?];
        let count = read(&mut data)?;
        data.truncate(count);
        Some(data)
    }

    pub(super) fn set(path: &Path, bytes: &[u8]) -> io::Result<()> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: the C strings are terminated and bytes is readable for its
        // full length through this synchronous call. The final link is not
        // followed.
        #[cfg(target_os = "linux")]
        let result = unsafe { setxattr(path.as_ptr(), NAME.as_ptr(), bytes.as_ptr().cast(), bytes.len(), 0) };
        #[cfg(target_os = "macos")]
        let result = unsafe { setxattr(path.as_ptr(), NAME.as_ptr(), bytes.as_ptr().cast(), bytes.len(), 0, NOFOLLOW) };
        if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
}

/// Move by renaming — instant, and atomic from the filesystem's point of
/// view. Only ever a rename: a move to another volume fails (with the
/// platform's error). A drop can then copy it across instead.
///
/// Refuses an occupied `dst`. `rename` itself silently replaces an existing
/// file on Unix, so the target is checked first (without following links);
/// what remains is the instant between that check and the rename.
pub fn move_path(src: &Path, dst: &Path, cancel: &AtomicBool, on_bytes: &dyn Fn(u64)) -> io::Result<()> {
    if cancel.load(Ordering::SeqCst) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
    }
    let size = total_bytes(src, cancel);
    if cancel.load(Ordering::Acquire) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
    }
    rename_unoccupied(src, dst)?;
    on_bytes(size);
    Ok(())
}

fn rename_unoccupied(src: &Path, dst: &Path) -> io::Result<()> {
    if fs::symlink_metadata(dst).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("\"{}\" already exists", display_name(dst)),
        ));
    }
    fs::rename(src, dst)?;
    follow_provenance(src, dst);
    Ok(())
}

/// The payload has already moved, so a sidecar failure cannot fail the move.
fn follow_provenance(from: &Path, to: &Path) {
    if let Err(error) = quarantine::move_sidecar(from, to) {
        eprintln!("files: download provenance did not follow {}: {error}", to.display());
    }
}

/// The last path component, falling back to the whole path for something
/// path-shaped but nameless (like `/`). Used only for messages, so a
/// slightly odd fallback here is harmless.
fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Refuses a copy/move whose destination is the source folder itself or
/// anything inside it — the one shape of this operation that would
/// otherwise recurse into its own output forever. Checked with
/// `canonicalize`, i.e. against what actually exists on disk right now,
/// and the transfer itself requires an existing destination.
fn refuse_into_self(sources: &[PathBuf], dest_dir: &Path) -> Option<String> {
    let dest_canon = fs::canonicalize(dest_dir).ok()?;
    for source in sources {
        let Ok(source_canon) = fs::canonicalize(source) else {
            continue;
        };
        if !source_canon.is_dir() {
            continue;
        }
        if dest_canon == source_canon || dest_canon.starts_with(&source_canon) {
            return Some(format!("Can't copy or move \"{}\" into itself", display_name(source)));
        }
    }
    None
}

/// True when `source` already lives directly inside `dest_dir` — the case
/// a cut-and-paste onto the folder it came from must treat as a no-op
/// rather than as a move that happens to land back where it started
/// (which would otherwise still burn a rename and a journal entry).
fn already_there(source: &Path, dest_dir: &Path, dest_canon: Option<&Path>) -> bool {
    if source.parent() == Some(dest_dir) {
        return true;
    }
    let (Some(parent), Some(dest_canon)) = (source.parent(), dest_canon) else {
        return false;
    };
    fs::canonicalize(parent).map(|p| p == dest_canon).unwrap_or(false)
}

// ---------------------------------------------------------------------
// Progress reporting
// ---------------------------------------------------------------------

/// The UI drains these messages without blocking. Progress is advisory and
/// can be coalesced while the UI is busy. A final result always gets through.
struct Updates {
    tx: mpsc::SyncSender<OpUpdate>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Updates {
    fn progress(&self, id: u64, kind: OpKind, done: u64, total: u64, current: String) {
        if self.tx.try_send(OpUpdate::Progress { id, kind, done, total, current }).is_ok() {
            (self.notify)();
        }
    }
}

struct Progress<'a> {
    id: u64,
    kind: OpKind,
    total: u64,
    done: Cell<u64>,
    last_emit: Cell<f64>,
    current: RefCell<String>,
    updates: &'a Updates,
}

impl<'a> Progress<'a> {
    fn new(id: u64, kind: OpKind, total: u64, updates: &'a Updates) -> Self {
        Self {
            id, kind, total, updates,
            done: Cell::new(0),
            last_emit: Cell::new(Cx::monotonic_now()),
            current: RefCell::new(String::new()),
        }
    }

    fn set_current(&self, name: &str) {
        *self.current.borrow_mut() = name.to_string();
    }

    fn on_bytes(&self, delta: u64) {
        let done = self.done.get() + delta;
        self.done.set(done);
        let now = Cx::monotonic_now();
        if now - self.last_emit.get() >= 0.032 {
            self.last_emit.set(now);
            self.updates.progress(self.id, self.kind, done, self.total, self.current.borrow().clone());
        }
    }
}

// ---------------------------------------------------------------------
// The engine
// ---------------------------------------------------------------------

enum Job {
    Run(OpRequest, Arc<AtomicBool>),
    Undo(u64, Undo, Arc<AtomicBool>),
}

/// A single worker owns filesystem mutations. A burst (e.g. batch rename)
/// stays in submission order on the UI side until the worker has capacity.
pub struct Ops {
    request_tx: mpsc::SyncSender<Job>,
    pending: RefCell<VecDeque<Job>>,
    updates: mpsc::Receiver<OpUpdate>,
    notify: Arc<dyn Fn() + Send + Sync>,
    cancel_flags: RefCell<HashMap<u64, (OpKind, Arc<AtomicBool>)>>,
}

impl Ops {
    pub fn new(notify: Box<dyn Fn() + Send + Sync>, spawner: &ThreadSpawner) -> Self {
        let (request_tx, request_rx) = mpsc::sync_channel::<Job>(1);
        // Space for the current job's latest progress and its completion.
        let (tx, updates) = mpsc::sync_channel(2);
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::from(notify);
        let sink = Updates { tx, notify: notify.clone() };
        if let Ok(handle) = spawner.spawn_worker(
            ThreadOptions { name: Some("files-ops".into()), ..Default::default() },
            move || {
                while let Ok(job) = request_rx.recv() {
                    let result = match job {
                        Job::Run(request, cancel) => run_request(&request, &cancel, &sink),
                        Job::Undo(id, undo, cancel) => run_undo(id, undo, &cancel, &sink),
                    };
                    if let Err(error) = sink.tx.send(result) {
                        Cx::post_action(error.0);
                        break;
                    }
                    (sink.notify)();
                }
            },
        ) {
            handle.detach();
        }
        Self {
            request_tx, updates, notify,
            pending: RefCell::new(VecDeque::new()),
            cancel_flags: RefCell::new(HashMap::new()),
        }
    }

    pub fn submit(&self, request: OpRequest) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flags.borrow_mut().insert(request.id, (request.kind, cancel.clone()));
        self.pending.borrow_mut().push_back(Job::Run(request, cancel));
        self.dispatch();
    }

    pub fn submit_undo(&self, id: u64, undo: Undo) {
        let cancel = Arc::new(AtomicBool::new(false));
        let kind = match &undo {
            Undo::Moved { .. } => OpKind::Move,
            Undo::Trashed { .. } => OpKind::RestoreFromTrash,
        };
        self.cancel_flags.borrow_mut().insert(id, (kind, cancel.clone()));
        self.pending.borrow_mut().push_back(Job::Undo(id, undo, cancel));
        self.dispatch();
    }

    fn dispatch(&self) {
        let mut pending = self.pending.borrow_mut();
        while let Some(job) = pending.pop_front() {
            match self.request_tx.try_send(job) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(job)) => {
                    pending.push_front(job);
                    break;
                }
                Err(mpsc::TrySendError::Disconnected(job)) => {
                    pending.push_front(job);
                    (self.notify)();
                    break;
                }
            }
        }
    }

    pub fn drain(&self) -> Vec<OpUpdate> {
        let mut updates = Vec::new();
        loop {
            match self.updates.try_recv() {
                Ok(update) => updates.push(update),
                Err(mpsc::TryRecvError::Empty) => {
                    self.dispatch();
                    break;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending.borrow_mut().clear();
                    let completed: HashSet<_> = updates.iter().filter_map(OpUpdate::finished_id).collect();
                    for (&id, (kind, _)) in self.cancel_flags.borrow().iter() {
                        if !completed.contains(&id) {
                            updates.push(OpUpdate::Failed {
                                id, kind: *kind, message: "File worker unavailable".into(),
                            });
                        }
                    }
                    break;
                }
            }
        }
        let mut flags = self.cancel_flags.borrow_mut();
        for id in updates.iter().filter_map(OpUpdate::finished_id) {
            flags.remove(&id);
        }
        updates
    }

    pub fn cancel(&self, id: u64) {
        if let Some((_, flag)) = self.cancel_flags.borrow().get(&id) {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn busy(&self) -> bool {
        !self.cancel_flags.borrow().is_empty()
    }
}

impl OpUpdate {
    fn finished_id(&self) -> Option<u64> {
        match self {
            Self::Done { id, .. } | Self::Failed { id, .. } | Self::ShredRequired { id, .. } => Some(*id),
            Self::Progress { .. } => None,
        }
    }
}

#[cfg(test)]
impl Default for Ops {
    fn default() -> Self {
        let spawner = Cx::new(Box::new(|_, _| {})).thread_spawner();
        Ops::new(Box::new(|| {}), &spawner)
    }
}

/// Check the live topology again on the worker. A volume can change or
/// become read-only while a queued operation is waiting.
struct WritePolicy {
    mounts: Vec<MountInfo>,
    trash: PathBuf,
    resolved_trash: Option<PathBuf>,
}

impl WritePolicy {
    fn new(mounts: Vec<MountInfo>, trash: PathBuf) -> Self {
        Self { resolved_trash: fs::canonicalize(&trash).ok(), mounts, trash }
    }

    fn current() -> Self {
        let fs = vfs::vfs();
        Self::new(fs.mounts(), crate::model::trash_root(&fs.home()))
    }

    fn writable(&self, path: &Path) -> bool {
        !vfs::read_only(&self.mounts, path)
            && !crate::model::inside_trash(path, &self.trash)
            && !self.resolved_trash.as_ref().is_some_and(|root| path.starts_with(root))
    }

    // Only resolve the parent. Renaming a link acts on the link itself.
    fn can_change_entry(&self, path: &Path) -> bool {
        if !self.writable(path) || self.trash.starts_with(path) { return false; }
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else { return false };
        let Ok(dir) = fs::canonicalize(parent) else { return false };
        let resolved = dir.join(name);
        self.writable(&resolved) && !self.resolved_trash.as_ref().is_some_and(|root| root.starts_with(resolved))
    }

    fn check(&self, request: &OpRequest) -> Result<(), String> {
        if matches!(request.kind, OpKind::NewFolder | OpKind::Move | OpKind::Copy | OpKind::Drop) {
            if !self.writable(&request.dest_dir) || !fs::canonicalize(&request.dest_dir).is_ok_and(|dir| self.writable(&dir)) {
                return Err("This folder is unavailable or read-only".into());
            }
        }
        if matches!(request.kind, OpKind::Rename | OpKind::NewFolder) {
            if let Some(name) = request.new_name.as_deref() {
                if !crate::rename::is_valid_name(name) || Path::new(name).file_name() != Some(std::ffi::OsStr::new(name)) {
                    return Err("Invalid filename".into());
                }
                let target = if request.kind == OpKind::Rename {
                    request.sources.first().ok_or("Rename needs a source")?.with_file_name(name)
                } else {
                    request.dest_dir.join(name)
                };
                if !self.can_change_entry(&target) {
                    return Err("This name is reserved or read-only".into());
                }
            }
        }
        if matches!(request.kind, OpKind::Move | OpKind::Rename | OpKind::Trash | OpKind::DeleteImmediately) {
            if let Some(path) = request.sources.iter().find(|p| !self.can_change_entry(p)) {
                return Err(format!("“{}” is read-only", display_name(path)));
            }
        }
        Ok(())
    }
}

fn run_request(request: &OpRequest, cancel: &AtomicBool, updates: &Updates) -> OpUpdate {
    let policy = WritePolicy::current();
    if let Err(message) = policy.check(request) {
        return OpUpdate::Failed { id: request.id, kind: request.kind, message };
    }
    if cancel.load(Ordering::Acquire) {
        return OpUpdate::Done {
            retired_ids: Vec::new(),
            id: request.id, kind: request.kind, message: "Cancelled".into(), undo: None, touched: Vec::new(),
        };
    }
    match request.kind {
        OpKind::NewFolder => run_new_folder(request),
        OpKind::Rename => run_rename(request),
        OpKind::Copy | OpKind::Move | OpKind::Drop => run_transfer(request, cancel, updates, &policy),
        OpKind::DeleteImmediately | OpKind::Shred => run_delete(request, cancel, updates, &policy),
        OpKind::Trash | OpKind::RestoreFromTrash | OpKind::DeletePermanent | OpKind::EmptyTrash => {
            match TrashBackend::system() {
                Ok(store) => trash::run(&store, request, cancel, updates, &policy.mounts),
                Err(error) => OpUpdate::Failed { id: request.id, kind: request.kind, message: error.to_string() },
            }
        }
    }
}

/// Move to Trash on the caller's worker, for requests outside the engine.
pub(crate) fn trash_now(store: &TrashBackend, request: &OpRequest, mounts: Vec<MountInfo>, trash_root: PathBuf)
    -> Result<Vec<TrashEntry>, String> {
    let policy = WritePolicy::new(mounts, trash_root);
    policy.check(request)?;
    let (tx, _) = mpsc::sync_channel(1);
    let updates = Updates { tx, notify: Arc::new(|| {}) };
    match trash::run(store, request, &AtomicBool::new(false), &updates, &policy.mounts) {
        OpUpdate::Done { undo: Some(Undo::Trashed { entries }), .. } => Ok(entries),
        OpUpdate::Failed { message, .. } => Err(message),
        _ => Err("Nothing was moved to the Trash".into()),
    }
}

/// A tree holding another device's mount is never removed as one item.
#[cfg(unix)]
fn crosses_mount(path: &Path, device: u64) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let mut pending = vec![path.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.dev() != device { return Ok(true); }
            if meta.is_dir() { pending.push(entry.path()); }
        }
    }
    Ok(false)
}

fn remove_item(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() {
        fs::remove_file(path)?;
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if crosses_mount(path, meta.dev())? {
                return Err(io::Error::other("Folder contains another volume"));
            }
        }
        fs::remove_dir_all(path)?;
    }
    quarantine::remove_sidecar(path)
}

/// Permanent removal of live items. Vault items only leave through a shred,
/// which on MakepadOS is the Vault's own unlink: it drops the sealed record
/// and wipes the cached plaintext. Elsewhere there is no Vault to do that.
fn run_delete(request: &OpRequest, cancel: &AtomicBool, updates: &Updates, policy: &WritePolicy) -> OpUpdate {
    let (id, kind) = (request.id, request.kind);
    let fail = |message| OpUpdate::Failed { id, kind, message };
    let vault = |path: &Path| path.starts_with("/secrets") && path != Path::new("/secrets");
    if request.sources.is_empty() {
        return fail("Nothing selected".into());
    }
    if kind == OpKind::Shred {
        if !request.sources.iter().all(|p| vault(p) && !p.components().any(|c| c == std::path::Component::ParentDir)) {
            return fail("Only Vault items can be shredded".into());
        }
        if !cfg!(makepad_os) {
            return fail("Shredding needs the MakepadOS Vault".into());
        }
    }
    // Judge every item before removing any. Only the parent is resolved.
    let mut targets = Vec::new();
    let mut secrets = Vec::new();
    for path in &request.sources {
        let resolved = path.parent().zip(path.file_name())
            .and_then(|(parent, name)| Some(fs::canonicalize(parent).ok()?.join(name)));
        let Some(resolved) = resolved else {
            return fail(format!("“{}” is unavailable", display_name(path)));
        };
        if kind == OpKind::Shred {
            if !vault(&resolved) {
                return fail("Only Vault items can be shredded".into());
            }
        } else if resolved.starts_with("/secrets") {
            secrets.push(resolved.clone());
        } else if !policy.can_change_entry(&resolved) || resolved.starts_with("/src")
            || policy.mounts.iter().any(|m| m.path.starts_with(&resolved)) {
            return fail(format!("“{}” cannot be deleted here", display_name(path)));
        }
        targets.push(resolved);
    }
    if !secrets.is_empty() {
        return OpUpdate::ShredRequired { id, paths: secrets };
    }
    let total = targets.len() as u64;
    let mut done = 0;
    let mut failure = None;
    for path in &targets {
        if cancel.load(Ordering::Acquire) { break; }
        if let Err(error) = remove_item(path) {
            failure = Some(format!("{}: {error}", display_name(path)));
            break;
        }
        done += 1;
        updates.progress(id, kind, done, total, display_name(path));
    }
    let verb = if kind == OpKind::Shred { "Shredded" } else { "Permanently deleted" };
    let message = match failure {
        Some(message) if done == 0 => return fail(message),
        Some(message) => format!("{verb} {done} item(s) · {message}"),
        None if done < total => format!("Cancelled · {verb} {done} item(s)"),
        None => format!("{verb} {done} item(s)"),
    };
    OpUpdate::Done { id, kind, message, undo: None, touched: Vec::new(), retired_ids: Vec::new() }
}

fn run_new_folder(request: &OpRequest) -> OpUpdate {
    let name = request.new_name.as_deref().unwrap_or("New Folder");
    let path = unique_path(&request.dest_dir, name);
    match fs::create_dir(&path) {
        Ok(()) => OpUpdate::Done {
            retired_ids: Vec::new(),
            id: request.id,
            kind: OpKind::NewFolder,
            message: format!("Created \"{}\"", display_name(&path)),
            undo: None,
            touched: vec![path],
        },
        Err(error) => OpUpdate::Failed {
            id: request.id,
            kind: OpKind::NewFolder,
            message: format!("Could not create folder: {error}"),
        },
    }
}

fn run_rename(request: &OpRequest) -> OpUpdate {
    let Some(old_path) = request.sources.first() else {
        return OpUpdate::Failed {
            id: request.id,
            kind: OpKind::Rename,
            message: "Rename needs a source".to_string(),
        };
    };
    let Some(new_name) = request.new_name.as_deref() else {
        return OpUpdate::Failed {
            id: request.id,
            kind: OpKind::Rename,
            message: "Rename needs a new name".to_string(),
        };
    };
    let new_path = old_path.with_file_name(new_name);
    // `symlink_metadata`, not `exists`: a dangling link is still a name that
    // `rename` would silently replace.
    if &new_path != old_path && fs::symlink_metadata(&new_path).is_ok() {
        return OpUpdate::Failed {
            id: request.id,
            kind: OpKind::Rename,
            message: format!("\"{new_name}\" already exists"),
        };
    }
    match fs::rename(old_path, &new_path).map(|()| follow_provenance(old_path, &new_path)) {
        Ok(()) => OpUpdate::Done {
            retired_ids: Vec::new(),
            id: request.id,
            kind: OpKind::Rename,
            message: format!("Renamed to \"{new_name}\""),
            undo: moved_undo(vec![(old_path.clone(), new_path.clone())]),
            touched: vec![new_path],
        },
        Err(error) => OpUpdate::Failed {
            id: request.id,
            kind: OpKind::Rename,
            message: format!("Could not rename: {error}"),
        },
    }
}

fn run_transfer(
    request: &OpRequest,
    cancel: &AtomicBool,
    updates: &Updates,
    policy: &WritePolicy,
) -> OpUpdate {
    let (id, kind, dest) = (request.id, request.kind, &request.dest_dir);
    if let Some(message) = refuse_into_self(&request.sources, dest) {
        return OpUpdate::Failed { id, kind, message };
    }
    let Ok(destination) = fs::canonicalize(dest) else {
        return OpUpdate::Failed { id, kind, message: "Destination is unavailable".into() };
    };
    let mut total = 0;
    let mut transfers = Vec::new();
    for source in &request.sources {
        if cancel.load(Ordering::Acquire) { break; }
        if kind != OpKind::Copy && already_there(source, dest, Some(&destination)) {
            transfers.push((source, None));
        } else {
            let bytes = total_bytes(source, cancel);
            total += bytes;
            transfers.push((source, Some(bytes)));
        }
    }
    let progress = Progress::new(id, kind, total, updates);
    let mut pairs = Vec::new();
    let mut touched = Vec::new();
    let mut copied = 0;
    let mut failure = None;
    for (source, size) in transfers {
        if cancel.load(Ordering::Acquire) { break; }
        let Some(size) = size else {
            touched.push(source.clone());
            continue;
        };
        let Some(name) = source.file_name().map(|n| n.to_string_lossy()) else {
            failure = Some("Cannot transfer a volume root".to_string());
            break;
        };
        let target = unique_path(dest, &name);
        if !policy.can_change_entry(&target) {
            failure = Some(format!("“{name}” is reserved or read-only"));
            break;
        }
        progress.set_current(&name);
        // Rename itself decides whether two paths share a device. A separate
        // mount lookup would misclassify aliases and bind mounts.
        if kind == OpKind::Move || (kind == OpKind::Drop && policy.can_change_entry(source)) {
            match rename_unoccupied(source, &target) {
                Ok(()) => {
                    pairs.push((source.clone(), target.clone()));
                    touched.push(target);
                    progress.on_bytes(size);
                    continue;
                }
                Err(error) if kind == OpKind::Drop
                    && matches!(error.kind(), io::ErrorKind::CrossesDevices | io::ErrorKind::ReadOnlyFilesystem) => {}
                Err(error) => {
                    failure = Some(format!("{name}: {error}"));
                    break;
                }
            }
        }
        // Even a cancelled copy may have left a partial tree here.
        touched.push(target.clone());
        if let Err(error) = copy_tree(source, &target, cancel, &|delta| progress.on_bytes(delta)) {
            failure = Some(format!("{name}: {error}"));
            break;
        }
        copied += 1;
    }

    let moved = pairs.len();
    let message = if cancel.load(Ordering::Acquire) {
        format!("Cancelled after {} of {} items · Partial copies kept", moved + copied, request.sources.len())
    } else if let Some(message) = failure {
        if moved + copied == 0 {
            return OpUpdate::Failed { id, kind, message };
        }
        format!("Stopped after {} of {} items · {message}", moved + copied, request.sources.len())
    } else if moved == 0 && copied == 0 {
        "Nothing to move — already there".to_string()
    } else if moved == 0 {
        format!("Copied {copied} item(s)")
    } else if copied == 0 {
        format!("Moved {moved} item(s)")
    } else {
        format!("Moved {moved} and copied {copied} items")
    };
    OpUpdate::Done { id, kind, message, undo: moved_undo(pairs), touched, retired_ids: Vec::new() }
}

fn run_undo(
    id: u64,
    undo: Undo,
    cancel: &AtomicBool,
    updates: &Updates,
) -> OpUpdate {
    match undo {
        Undo::Moved { pairs } => {
            let policy = WritePolicy::current();
            if pairs.iter().any(|(from, to)| !policy.can_change_entry(from) || !policy.can_change_entry(to)) {
                return OpUpdate::Failed { id, kind: OpKind::Move, message: "This volume is read-only".into() };
            }
            run_undo_moved(id, &pairs, cancel, updates)
        }
        Undo::Trashed { mut entries } => match TrashBackend::system() {
            Ok(store) => {
                let mut result = trash::restore(&store, id, &entries, cancel, updates, &vfs::vfs().mounts());
                if let OpUpdate::Done { retired_ids, undo, .. } = &mut result {
                    if retired_ids.len() < entries.len() {
                        entries.drain(..retired_ids.len());
                        *undo = Some(Undo::Trashed { entries });
                    }
                }
                result
            }
            Err(error) => OpUpdate::Failed { id, kind: OpKind::RestoreFromTrash, message: error.to_string() },
        },
    }
}

fn run_undo_moved(
    id: u64,
    pairs: &[(PathBuf, PathBuf)],
    cancel: &AtomicBool,
    updates: &Updates,
) -> OpUpdate {
    let total: u64 = pairs.iter().map(|(_, to)| total_bytes(to, cancel)).sum();
    // Reported as a Move: undoing a rename or a move is itself a move, in
    // the other direction.
    let progress = Progress::new(id, OpKind::Move, total, updates);

    let mut restored = Vec::new();
    let mut cancelled = false;
    let mut failure = None;
    for (from, to) in pairs {
        if cancel.load(Ordering::SeqCst) {
            cancelled = true;
            break;
        }
        progress.set_current(&display_name(to));
        match move_path(to, from, cancel, &|delta| progress.on_bytes(delta)) {
            Ok(()) => restored.push(from.clone()),
            Err(_) if cancel.load(Ordering::SeqCst) => {
                cancelled = true;
                break;
            }
            Err(error) => {
                failure = Some(format!("{}: {error}", display_name(from)));
                break;
            }
        }
    }

    if cancelled {
        return OpUpdate::Done {
            retired_ids: Vec::new(),
            id,
            kind: OpKind::Move,
            message: format!("Cancelled undo: restored {} of {} item(s)", restored.len(), pairs.len()),
            undo: None,
            touched: restored,
        };
    }
    if let Some(message) = failure {
        return OpUpdate::Failed { id, kind: OpKind::Move, message: format!("Undo failed: {message}") };
    }
    OpUpdate::Done {
        retired_ids: Vec::new(),
        id,
        kind: OpKind::Move,
        message: format!("Undid move of {} item(s)", restored.len()),
        undo: None,
        touched: restored,
    }
}

// ---------------------------------------------------------------------
// Undo journal
// ---------------------------------------------------------------------

/// The undo stack. Bounded, because a file browser that remembers forever
/// is a file browser that holds paths to files nobody has any more — an
/// undo from an hour and two hundred operations ago is more likely to
/// surprise than help.
pub struct Journal {
    stack: VecDeque<Undo>,
}

impl Journal {
    /// At least 10 steps are kept, per the app's contract.
    pub const DEPTH: usize = 32;

    pub fn new() -> Self {
        Journal { stack: VecDeque::new() }
    }

    pub fn push(&mut self, undo: Undo) {
        self.stack.push_back(undo);
        while self.stack.len() > Self::DEPTH {
            self.stack.pop_front();
        }
    }

    /// Entries already put back or permanently removed cannot be undone again.
    pub fn forget_trash(&mut self, ids: &[String]) {
        if ids.is_empty() { return; }
        let ids: HashSet<_> = ids.iter().collect();
        self.stack.retain_mut(|step| match step {
            Undo::Trashed { entries } => {
                entries.retain(|entry| !ids.contains(&entry.id));
                !entries.is_empty()
            }
            Undo::Moved { .. } => true,
        });
    }

    pub fn pop(&mut self) -> Option<Undo> {
        self.stack.pop_back()
    }

    pub fn len(&self) -> usize {
        self.stack.len()
    }

    pub fn peek(&self) -> Option<&Undo> {
        self.stack.back()
    }
}

impl Default for Journal {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty directory under the system temp dir, unique to this
    /// test run so parallel `cargo test` threads never collide. Every test
    /// that touches disk creates its own with this and removes it with
    /// [`cleanup`] — nothing here ever reads or writes outside of it.
    fn fresh_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::AtomicU64;
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("files-ops-test-{tag}-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    /// Polls `drain()` until a `Done`/`Failed` for `id` shows up, bounded
    /// by `timeout` so a bug in the engine fails the test instead of
    /// hanging the suite.
    fn wait_for_done(ops: &Ops, id: u64, timeout: Duration) -> OpUpdate {
        let start = Cx::monotonic_now();
        loop {
            for update in ops.drain() {
                let is_match = match &update {
                    OpUpdate::Done { id: uid, .. } | OpUpdate::Failed { id: uid, .. } => *uid == id,
                    OpUpdate::Progress { .. } | OpUpdate::ShredRequired { .. } => false,
                };
                if is_match {
                    return update;
                }
            }
            if Cx::monotonic_now() - start > timeout.as_secs_f64() {
                panic!("timed out waiting for update {id}");
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn unique_path_avoids_collisions() {
        let dir = fresh_dir("unique");
        assert_eq!(unique_path(&dir, "report.txt"), dir.join("report.txt"));
        fs::write(dir.join("report.txt"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "report.txt"), dir.join("report (2).txt"));
        fs::write(dir.join("report (2).txt"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "report.txt"), dir.join("report (3).txt"));
        // A dotfile has no extension to protect: the suffix goes at the end.
        fs::write(dir.join(".zshrc"), b"x").unwrap();
        assert_eq!(unique_path(&dir, ".zshrc"), dir.join(".zshrc (2)"));
        // An extensionless name behaves the same way.
        fs::write(dir.join("README"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "README"), dir.join("README (2)"));
        cleanup(&dir);
    }

    #[test]
    fn copy_tree_preserves_bytes() {
        let root = fresh_dir("copytree");
        let src = root.join("src");
        fs::create_dir_all(src.join("a/b")).unwrap();
        fs::write(src.join("top.txt"), b"hello").unwrap();
        fs::write(src.join("a/mid.txt"), b"middle file").unwrap();
        fs::write(src.join("a/b/deep.bin"), vec![7u8; 5000]).unwrap();
        let expected_total = 5u64 + 11 + 5000;

        let dst = root.join("dst");
        let cancel = AtomicBool::new(false);
        let total = Cell::new(0u64);
        copy_tree(&src, &dst, &cancel, &|n| total.set(total.get() + n)).unwrap();

        assert_eq!(total.get(), expected_total);
        assert_eq!(fs::read(dst.join("top.txt")).unwrap(), b"hello");
        assert_eq!(fs::read(dst.join("a/mid.txt")).unwrap(), b"middle file");
        assert_eq!(fs::read(dst.join("a/b/deep.bin")).unwrap(), vec![7u8; 5000]);
        cleanup(&root);
    }

    #[test]
    fn copy_tree_cancellation_copies_nothing() {
        let root = fresh_dir("cancel");
        let src = root.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("f.bin"), vec![1u8; 1000]).unwrap();
        let dst = root.join("dst");

        let cancel = AtomicBool::new(true); // pre-cancelled
        let result = copy_tree(&src, &dst, &cancel, &|_| {});
        assert!(result.is_err());
        assert!(!dst.exists(), "a pre-cancelled copy must not create the destination at all");
        cleanup(&root);
    }

    #[test]
    fn move_path_same_volume_moves_bytes() {
        let root = fresh_dir("move");
        let src = root.join("f.bin");
        fs::write(&src, b"payload").unwrap();
        let dst = root.join("moved.bin");

        let cancel = AtomicBool::new(false);
        move_path(&src, &dst, &cancel, &|_| {}).unwrap();

        assert!(!src.exists());
        assert_eq!(fs::read(&dst).unwrap(), b"payload");
        cleanup(&root);
    }

    #[cfg(unix)]
    #[test]
    fn total_bytes_ignores_symlinked_content() {
        let root = fresh_dir("totalbytes");
        let real = root.join("big.bin");
        fs::write(&real, vec![9u8; 10_000]).unwrap();
        let tree = root.join("tree");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join("small.txt"), b"hi").unwrap(); // 2 bytes
        std::os::unix::fs::symlink(&real, tree.join("link.bin")).unwrap();

        let cancel = AtomicBool::new(false);
        assert_eq!(total_bytes(&tree, &cancel), 2, "the symlink's target must never be counted");
        cleanup(&root);
    }

    #[test]
    fn refuses_copy_into_own_descendant() {
        let root = fresh_dir("selfcopy");
        let src = root.join("folder");
        fs::create_dir_all(src.join("child")).unwrap();

        assert!(refuse_into_self(&[src.clone()], &src.join("child")).is_some());
        assert!(refuse_into_self(&[src.clone()], &src).is_some());

        let elsewhere = root.join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        assert!(refuse_into_self(&[src.clone()], &elsewhere).is_none());
        cleanup(&root);
    }

    fn moved(tag: &str, i: usize) -> Undo {
        Undo::Moved { pairs: vec![(PathBuf::from(format!("/{tag}/{i}")), PathBuf::from(format!("/{tag}/{i}-to")))] }
    }

    #[test]
    fn journal_is_bounded_lifo() {
        let mut journal = Journal::new();
        assert!(Journal::DEPTH >= 10);
        for i in 0..(Journal::DEPTH + 5) {
            journal.push(moved("x", i));
        }
        assert_eq!(journal.len(), Journal::DEPTH);

        // Most recently pushed comes back first...
        assert_eq!(journal.pop().unwrap(), moved("x", Journal::DEPTH + 4));
        assert_eq!(journal.len(), Journal::DEPTH - 1);
        // ...and the oldest 5 were dropped, not the newest.
        let mut journal2 = Journal::new();
        for i in 0..(Journal::DEPTH + 5) {
            journal2.push(moved("y", i));
        }
        for _ in 0..Journal::DEPTH {
            journal2.pop().unwrap();
        }
        assert!(journal2.peek().is_none());
    }

    #[test]
    fn provenance_sidecars_follow_rename_trash_undo_and_deletion() {
        let root = fs::canonicalize(fresh_dir("sidecar")).unwrap();
        let store = TrashBackend::with_root(root.join(".Trash"), "Test".into(), 1);
        let (tx, _updates) = mpsc::sync_channel(8);
        let updates = Updates { tx, notify: Arc::new(|| {}) };
        let cancel = AtomicBool::new(false);
        let mark = br#"{"origin":"https://files.test","url":"https://files.test/a","referrer":null,"ts":1}"#;
        let first = root.join("a.txt");
        let file = root.join("b.txt");
        fs::write(&first, b"a").unwrap();
        fs::create_dir(root.join(quarantine::SIDECAR_DIR)).unwrap();
        fs::write(quarantine::sidecar_path(&first).unwrap(), mark).unwrap();
        let marked = |path: &Path| quarantine::read(path).is_some_and(|m| m.host() == "files.test");

        move_path(&first, &file, &cancel, &|_| {}).unwrap();
        assert!(marked(&file) && !quarantine::sidecar_path(&first).unwrap().exists());
        let listed = vfs::vfs().read_dir(&root, false).unwrap();
        assert_eq!(listed.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["b.txt"]);
        assert!(vfs::vfs().read_dir(&root, true).unwrap().iter().any(|e| e.name == quarantine::SIDECAR_DIR));

        let trash = OpRequest {
            id: 1, kind: OpKind::Trash, sources: vec![file.clone()],
            trash_ids: Vec::new(), dest_dir: root.clone(), new_name: None,
        };
        let OpUpdate::Done { undo: Some(undo), .. } = trash::run(&store, &trash, &cancel, &updates, &[]) else {
            panic!("trash failed")
        };
        let Undo::Trashed { entries } = undo else { panic!("missing receipt") };
        assert!(marked(&entries[0].trashed_path) && !quarantine::sidecar_path(&file).unwrap().exists());
        trash::restore(&store, 2, &entries, &cancel, &updates, &[]);
        assert!(marked(&file) && !quarantine::sidecar_path(&entries[0].trashed_path).unwrap().exists());

        let entry = store.trash(&file, Default::default()).unwrap().entry;
        assert!(marked(&entry.trashed_path));
        delete_entries(&store, std::slice::from_ref(&entry), &cancel, &mut |_| {}).unwrap();
        assert!(!quarantine::sidecar_path(&entry.trashed_path).unwrap().exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn duplicate_and_copy_carry_provenance() {
        let root = fs::canonicalize(fresh_dir("copy-mark")).unwrap();
        let mark = br#"{"origin":"https://files.test","url":"https://files.test/a","referrer":null,"ts":1}"#;
        let (folder, other) = (root.join("folder"), root.join("other"));
        fs::create_dir_all(folder.join(quarantine::SIDECAR_DIR)).unwrap();
        fs::create_dir(&other).unwrap();
        let (file, plain) = (folder.join("a.txt"), folder.join("plain.txt"));
        fs::write(&file, b"a").unwrap();
        fs::write(&plain, b"p").unwrap();
        fs::write(quarantine::sidecar_path(&file).unwrap(), mark).unwrap();
        let marked = |path: &Path| quarantine::read(path).is_some_and(|m| m.host() == "files.test");
        let cancel = AtomicBool::new(false);
        let (tx, _rx) = mpsc::sync_channel(1);
        let updates = Updates { tx, notify: Arc::new(|| {}) };
        let policy = WritePolicy::new(Vec::new(), root.join(".Trash"));
        let copy = |source: &Path, dest: &Path| {
            let request = OpRequest {
                id: 1, kind: OpKind::Copy, sources: vec![source.to_owned()],
                trash_ids: Vec::new(), dest_dir: dest.to_owned(), new_name: None,
            };
            let result = run_transfer(&request, &cancel, &updates, &policy);
            let OpUpdate::Done { touched, .. } = result else { panic!("{result:?}") };
            touched[0].clone()
        };

        // Duplicate, then a copy into another folder.
        let duplicate = copy(&file, &folder);
        assert_eq!(duplicate, folder.join("a (2).txt"));
        assert!(marked(&duplicate) && marked(&file));
        let across = copy(&file, &other);
        assert!(marked(&across));
        assert_eq!(fs::read(quarantine::sidecar_path(&across).unwrap()).unwrap(), mark);
        // A leftover sidecar never attaches to an unmarked copy.
        fs::write(other.join(quarantine::SIDECAR_DIR).join("plain.txt"), mark).unwrap();
        assert_eq!(quarantine::read(&copy(&plain, &other)), None);
        // A folder keeps the marks of its contents.
        let tree = copy(&folder, &other);
        assert!(marked(&tree.join("a.txt")) && marked(&tree.join("a (2).txt")));
        assert_eq!(quarantine::read(&tree.join("plain.txt")), None);

        // An attribute alone also reaches the sidecar, where attributes work.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let tagged = folder.join("tagged");
            fs::write(&tagged, b"t").unwrap();
            if xattr::set(&tagged, mark).is_ok() {
                let copied = copy(&tagged, &other);
                assert_eq!(xattr::read(&copied).unwrap(), mark);
                assert_eq!(fs::read(quarantine::sidecar_path(&copied).unwrap()).unwrap(), mark);
            }
        }
        cleanup(&root);
    }

    #[test]
    fn vault_items_ask_for_a_shred_and_are_never_trashed_or_unlinked() {
        let root = fs::canonicalize(fresh_dir("vault")).unwrap();
        let store = TrashBackend::with_root(root.join(".Trash"), "Test".into(), 1);
        let (tx, _updates) = mpsc::sync_channel(8);
        let updates = Updates { tx, notify: Arc::new(|| {}) };
        let cancel = AtomicBool::new(false);
        let secret = PathBuf::from("/secrets/key");
        let mut request = OpRequest {
            id: 7, kind: OpKind::Trash, sources: vec![secret.clone()],
            trash_ids: Vec::new(), dest_dir: root.clone(), new_name: None,
        };
        let OpUpdate::ShredRequired { id: 7, paths } = trash::run(&store, &request, &cancel, &updates, &[]) else {
            panic!("expected a shred request")
        };
        assert_eq!(paths, [secret]);
        assert!(store.list().unwrap().is_empty());
        let policy = WritePolicy::new(Vec::new(), root.join(".Trash"));
        request.kind = OpKind::Shred;
        // There is no Vault on a host: nothing is removed by a plain unlink.
        #[cfg(not(makepad_os))]
        assert!(matches!(run_delete(&request, &cancel, &updates, &policy), OpUpdate::Failed { .. }));
        let keep = root.join("keep");
        fs::write(&keep, b"keep").unwrap();
        request.sources = vec![keep.clone()];
        assert!(matches!(run_delete(&request, &cancel, &updates, &policy), OpUpdate::Failed { .. }));
        assert!(keep.exists());

        request.kind = OpKind::DeleteImmediately;
        assert!(matches!(run_delete(&request, &cancel, &updates, &policy), OpUpdate::Done { undo: None, .. }));
        assert!(!keep.exists() && store.list().unwrap().is_empty());
        request.sources = vec![root.clone()];
        assert!(matches!(run_delete(&request, &cancel, &updates, &policy), OpUpdate::Failed { .. }));
        assert!(root.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn trash_receipts_drive_undo_put_back_and_confirmed_deletion() {
        let root = fs::canonicalize(fresh_dir("trash")).unwrap();
        let store = TrashBackend::with_root(root.join(".Trash"), "Test".into(), 1);
        let cancel = AtomicBool::new(false);
        let (tx, rx) = mpsc::sync_channel(2);
        let updates = Updates { tx, notify: Arc::new(|| {}) };
        let mut journal = Journal::new();
        let file = root.join("notes.txt");
        fs::write(&file, b"original").unwrap();
        let trash_request = OpRequest {
            id: 1, kind: OpKind::Trash, sources: vec![file.clone()],
            trash_ids: Vec::new(), dest_dir: root.clone(), new_name: None,
        };
        let result = trash::run(&store, &trash_request, &cancel, &updates, &[]);
        let OpUpdate::Done { undo: Some(undo), .. } = result else { panic!("{result:?}") };
        assert!(!file.exists());
        assert_eq!(store.summary().unwrap().item_count, 1);
        assert!(matches!(rx.try_recv(), Ok(OpUpdate::Progress { done: 1, total: 1, .. })));
        journal.push(undo);
        let Some(Undo::Trashed { entries }) = journal.pop() else { panic!("missing receipt") };
        let result = trash::restore(&store, 2, &entries, &cancel, &updates, &[]);
        assert!(matches!(result, OpUpdate::Done { undo: None, retired_ids, .. } if retired_ids == [entries[0].id.clone()]));
        assert_eq!(fs::read(&file).unwrap(), b"original");
        assert!(store.summary().unwrap().is_empty);

        let selected = |kind, entry: &TrashEntry| OpRequest {
            id: 3, kind, sources: vec![entry.trashed_path.clone()],
            trash_ids: vec![entry.id.clone()], dest_dir: root.clone(), new_name: None,
        };
        let first = store.trash(&file, Default::default()).unwrap().entry;
        fs::write(&file, b"new").unwrap();
        let request = selected(OpKind::RestoreFromTrash, &first);
        let result = trash::run(&store, &request, &cancel, &updates, &[]);
        let OpUpdate::Done { touched, .. } = result else { panic!("{result:?}") };
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::read(&touched[0]).unwrap(), b"original");

        let next = store.trash(&file, Default::default()).unwrap().entry;
        assert_eq!(first.trashed_path, next.trashed_path);
        let stale = selected(OpKind::DeletePermanent, &first);
        assert!(matches!(trash::run(&store, &stale, &cancel, &updates, &[]), OpUpdate::Failed { .. }));
        assert!(next.trashed_path.exists());
        let empty = selected(OpKind::EmptyTrash, &next);
        let later = store.trash(&touched[0], Default::default()).unwrap().entry;
        journal.push(Undo::Trashed { entries: vec![next.clone(), later.clone()] });
        cancel.store(true, Ordering::Release);
        let result = trash::run(&store, &empty, &cancel, &updates, &[]);
        assert!(matches!(result, OpUpdate::Done { retired_ids, .. } if retired_ids.is_empty()));
        assert_eq!(store.summary().unwrap().item_count, 2);
        cancel.store(false, Ordering::Release);
        let result = trash::run(&store, &empty, &cancel, &updates, &[]);
        let OpUpdate::Done { undo: None, retired_ids, .. } = result else { panic!("{result:?}") };
        assert_eq!(retired_ids, empty.trash_ids);
        journal.forget_trash(&retired_ids);
        assert_eq!(store.list().unwrap(), vec![later.clone()]);
        assert_eq!(journal.peek(), Some(&Undo::Trashed { entries: vec![later.clone()] }));

        let delete = selected(OpKind::DeletePermanent, &later);
        assert!(matches!(trash::run(&store, &delete, &cancel, &updates, &[]), OpUpdate::Done { undo: None, .. }));
        journal.forget_trash(&delete.trash_ids);
        assert!(journal.peek().is_none());
        assert!(store.summary().unwrap().is_empty);
        cleanup(&root);
    }

    #[test]
    fn partial_empty_retires_only_the_deleted_receipt() {
        let root = fs::canonicalize(fresh_dir("partial-empty")).unwrap();
        let store = TrashBackend::with_root(root.join(".Trash"), "Test".into(), 1);
        let mut job = OpRequest {
            id: 1, kind: OpKind::EmptyTrash, sources: Vec::new(),
            trash_ids: Vec::new(), dest_dir: root.clone(), new_name: None,
        };
        for name in ["a", "b"] {
            let file = root.join(name);
            fs::write(&file, b"notes").unwrap();
            let entry = store.trash(&file, Default::default()).unwrap().entry;
            job.sources.push(entry.trashed_path);
            job.trash_ids.push(entry.id);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (tx, _rx) = mpsc::sync_channel(1);
        let updates = Updates { tx, notify: Arc::new(move || stop.store(true, Ordering::Release)) };
        let result = trash::run(&store, &job, &cancel, &updates, &[]);
        let OpUpdate::Done { retired_ids, .. } = result else { panic!("{result:?}") };
        let remaining = store.list().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(retired_ids.len(), 1);
        assert!(job.trash_ids.contains(&retired_ids[0]));
        assert_ne!(retired_ids[0], remaining[0].id);
        cleanup(&root);
    }

    #[test]
    fn read_only_sources_can_only_be_copied_on_drop() {
        let root = fresh_dir("drop");
        let (locked, dest) = (root.join("locked"), root.join("dest"));
        fs::create_dir(&locked).unwrap();
        fs::create_dir(&dest).unwrap();
        let (a, b) = (locked.join("a"), root.join("b"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let policy = WritePolicy::new(
            vec![MountInfo { path: locked.clone(), read_only: true, ..Default::default() }],
            root.join(".Trash"),
        );
        let mut request = OpRequest {
            id: 1, kind: OpKind::Drop, sources: vec![a.clone(), b.clone()],
            trash_ids: Vec::new(), dest_dir: dest.clone(), new_name: None,
        };
        let cancel = AtomicBool::new(false);
        let (tx, _rx) = mpsc::sync_channel(2);
        let updates = Updates { tx, notify: Arc::new(|| {}) };
        assert!(policy.check(&request).is_ok());
        let result = run_transfer(&request, &cancel, &updates, &policy);
        let OpUpdate::Done { undo, .. } = result else { panic!("{result:?}") };
        assert_eq!(undo, moved_undo(vec![(b.clone(), dest.join("b"))]));
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(fs::read(dest.join("a")).unwrap(), b"a");
        assert!(!b.exists());
        assert_eq!(fs::read(dest.join("b")).unwrap(), b"b");
        for kind in [OpKind::Rename, OpKind::Move, OpKind::Trash] {
            request.kind = kind;
            assert!(policy.check(&request).is_err());
        }
        request.dest_dir = locked;
        for kind in [OpKind::NewFolder, OpKind::Copy, OpKind::Drop] {
            request.kind = kind;
            assert!(policy.check(&request).is_err());
        }
        cleanup(&root);
    }

    #[cfg(unix)]
    #[test]
    fn ordinary_changes_cannot_follow_a_parent_alias_into_trash_or_read_only_storage() {
        let root = fs::canonicalize(fresh_dir("guards")).unwrap();
        let trash = root.join(".Trash");
        let locked = root.join("locked");
        fs::create_dir(&trash).unwrap();
        fs::create_dir(&locked).unwrap();
        let policy = WritePolicy::new(
            vec![MountInfo { path: locked.clone(), read_only: true, ..Default::default() }],
            trash.clone(),
        );
        let mut request = OpRequest {
            id: 1, kind: OpKind::Rename, sources: Vec::new(), new_name: Some("new.txt".into()),
            trash_ids: Vec::new(), dest_dir: root.clone(),
        };
        for dir in [trash, locked] {
            let alias = root.join(format!("alias-{}", display_name(&dir)));
            std::os::unix::fs::symlink(&dir, &alias).unwrap();
            fs::write(dir.join("file"), b"keep").unwrap();
            assert!(policy.can_change_entry(&alias), "moving the link itself is safe");
            request.sources = vec![alias.join("file")];
            request.dest_dir = root.clone();
            for kind in [OpKind::Rename, OpKind::Move, OpKind::Trash] {
                request.kind = kind;
                assert!(policy.check(&request).is_err());
            }
            request.dest_dir = alias;
            request.sources.clear();
            for kind in [OpKind::Drop, OpKind::NewFolder, OpKind::Copy, OpKind::Move] {
                request.kind = kind;
                assert!(policy.check(&request).is_err());
            }
        }
        cleanup(&root);
    }

    #[test]
    fn ops_copy_end_to_end_has_no_undo() {
        let root = fresh_dir("e2e-copy");
        let src_dir = root.join("src");
        fs::create_dir_all(src_dir.join("nested")).unwrap();
        fs::write(src_dir.join("a.txt"), b"aaa").unwrap();
        fs::write(src_dir.join("nested/b.txt"), b"bbb").unwrap();
        let dest_dir = root.join("dest");
        fs::create_dir_all(&dest_dir).unwrap();

        let ops = Ops::default();
        ops.submit(OpRequest {
            trash_ids: Vec::new(),
            id: 1,
            kind: OpKind::Copy,
            sources: vec![src_dir.clone()],
            dest_dir: dest_dir.clone(),
            new_name: None,
        });

        let (undo, touched) = match wait_for_done(&ops, 1, Duration::from_secs(5)) {
            OpUpdate::Done { undo, touched, .. } => (undo, touched),
            other => panic!("expected Done, got {other:?}"),
        };
        assert_eq!(touched.len(), 1);
        let copied = touched[0].clone();
        assert!(copied.join("a.txt").exists());
        assert_eq!(fs::read(copied.join("nested/b.txt")).unwrap(), b"bbb");
        assert!(undo.is_none());

        cleanup(&root);
    }

    #[test]
    fn ops_move_then_undo_refuses_an_occupied_origin() {
        let root = fresh_dir("e2e-move");
        let from_dir = root.join("from");
        fs::create_dir_all(&from_dir).unwrap();
        let to_dir = root.join("to");
        fs::create_dir_all(&to_dir).unwrap();
        let file = from_dir.join("moved.txt");
        fs::write(&file, b"bye").unwrap();

        let ops = Ops::default();
        ops.submit(OpRequest {
            trash_ids: Vec::new(),
            id: 10,
            kind: OpKind::Move,
            sources: vec![file.clone()],
            dest_dir: to_dir.clone(),
            new_name: None,
        });

        let undo = match wait_for_done(&ops, 10, Duration::from_secs(5)) {
            OpUpdate::Done { undo: Some(undo), .. } => undo,
            other => panic!("expected Done with undo, got {other:?}"),
        };
        assert!(!file.exists());
        assert!(to_dir.join("moved.txt").exists());

        // Something new took the old name: the undo must not replace it.
        fs::write(&file, b"newer").unwrap();
        ops.submit_undo(11, undo.clone());
        assert!(matches!(wait_for_done(&ops, 11, Duration::from_secs(5)), OpUpdate::Failed { .. }));
        assert_eq!(fs::read(&file).unwrap(), b"newer");
        assert_eq!(fs::read(to_dir.join("moved.txt")).unwrap(), b"bye");

        fs::rename(&file, root.join("aside.txt")).unwrap();
        ops.submit_undo(12, undo);
        wait_for_done(&ops, 12, Duration::from_secs(5));
        assert_eq!(fs::read(&file).unwrap(), b"bye");

        cleanup(&root);
    }

    #[test]
    fn ops_move_onto_same_folder_is_noop() {
        let root = fresh_dir("move-noop");
        let dir = root.join("here");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("stay.txt");
        fs::write(&file, b"still here").unwrap();

        let ops = Ops::default();
        ops.submit(OpRequest {
            trash_ids: Vec::new(),
            id: 20,
            kind: OpKind::Move,
            sources: vec![file.clone()],
            dest_dir: dir.clone(),
            new_name: None,
        });
        match wait_for_done(&ops, 20, Duration::from_secs(5)) {
            OpUpdate::Done { undo, .. } => assert!(undo.is_none(), "a no-op paste must not produce an undo entry"),
            other => panic!("expected Done, got {other:?}"),
        }
        assert!(file.exists());
        assert_eq!(fs::read(&file).unwrap(), b"still here");
        cleanup(&root);
    }

    #[test]
    fn ops_copy_into_same_folder_gets_suffix() {
        let root = fresh_dir("copy-suffix");
        let dir = root.join("here");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("dup.txt");
        fs::write(&file, b"original").unwrap();

        let ops = Ops::default();
        ops.submit(OpRequest {
            trash_ids: Vec::new(),
            id: 30,
            kind: OpKind::Copy,
            sources: vec![file.clone()],
            dest_dir: dir.clone(),
            new_name: None,
        });
        match wait_for_done(&ops, 30, Duration::from_secs(5)) {
            OpUpdate::Done { touched, .. } => {
                assert_eq!(touched, vec![dir.join("dup (2).txt")]);
                assert!(file.exists(), "the original must be untouched by a copy of itself");
            }
            other => panic!("expected Done, got {other:?}"),
        }
        cleanup(&root);
    }
}
