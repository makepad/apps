//! `mpfs` and `snap`: a MakepadOS volume (a `.mpfs` container, or the home
//! partition of a disk image) opened from any host.
//!
//! Attaching records the image and whether it may be written. Each command
//! then opens, locks and mounts it for itself, so a change is committed when
//! its command succeeds and nothing stays locked between commands. All of it
//! runs on the session worker.
//!
//! Paths inside a volume are listed as text, never as msh paths: those name
//! host files, which a row would open.

use fs_mpfs::{
    accessor::{open_target, ExecOutcome, MpfsSession, OpenOpts},
    fsck, Error, FileType, Inode, Mpfs, MpfsBlockDevice, ROOT,
};
use makepad_msh_core::{
    lexer::{self, Kind},
    Block, BlockId, CancelToken, MshValue, PartKind, Row, RowId, RunId, SplashFrontEnd, StreamStats, TableBatch,
    View,
};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};

const USAGE: &str = "mpfs open <image> [--rw] | close | status | ls [path] | stat <path> | cat <path> | \
get <path> <host> | put <host> <path> | cp [--reflink] <src> <dst> | mkdir [-p] <path> | rm <path> | \
check [--scrub] | salvage <empty-host-dir>";
const SNAP_USAGE: &str = "snap list | create <name> | restore <name|id> | delete <name|id>";
/// As many symbolic links as one path may pass through.
const MAX_LINKS: usize = 40;

/// The volume this shell session has attached.
#[derive(Default)]
pub struct MpfsProvider {
    attached: Option<Attached>,
}

struct Attached {
    image: PathBuf,
    rw: bool,
}

/// What a command shows, and its exit status.
struct Reply {
    status: i32,
    value: Option<MshValue>,
    view: View,
    note: String,
}

impl Reply {
    fn value(value: MshValue) -> Self {
        Self { status: 0, value: Some(value), view: View::Auto, note: String::new() }
    }

    fn table(batch: TableBatch) -> Self {
        Self { view: View::Table, ..Self::value(MshValue::Table(Arc::new(batch))) }
    }
}

impl MpfsProvider {
    /// The block for an `mpfs` or `snap` line; `None` leaves the line to others.
    pub fn run(
        &mut self,
        source: &str,
        cancel: &CancelToken,
        engine: Option<&dyn SplashFrontEnd>,
        cwd: &Path,
        home: &Path,
    ) -> Option<Arc<Block>> {
        let head = source.trim_start().split(|c: char| c.is_whitespace() || "|;&<>".contains(c)).next()?;
        if !matches!(head, "mpfs" | "snap") {
            return None;
        }
        let result = if cancel.cancelled() {
            Err("interrupted".into())
        } else {
            words(source, engine).and_then(|words| {
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                match words.split_first() {
                    Some((&"snap", args)) => self.snap(args),
                    Some((_, args)) => self.mpfs(args, cwd, home),
                    None => Err(USAGE.into()),
                }
            })
        };
        let reply = result.unwrap_or_else(|error| Reply {
            status: if cancel.cancelled() { 130 } else { 1 },
            value: None,
            view: View::Auto,
            note: format!("{head}: {error}\n"),
        });
        // Serial 0: the session does not know this block, so it has no `$N`.
        Some(Arc::new(Block {
            run: RunId { block: BlockId { session: 0, serial: 0 }, gen: 1 },
            status: reply.status,
            sealed: true,
            no_match: false,
            pages: reply.value.into_iter().collect(),
            err: reply.note,
            receipts: Vec::new(),
            requests: Vec::new(),
            view: reply.view,
            stats: StreamStats::default(),
        }))
    }

    fn mpfs(&mut self, args: &[&str], cwd: &Path, home: &Path) -> Result<Reply, String> {
        let host = |path: &str| -> Result<String, String> {
            let path = match path.strip_prefix('~') {
                Some(rest) if rest.is_empty() || rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
                _ => cwd.join(path),
            };
            path.into_os_string().into_string().map_err(|_| "the host path is not UTF-8".into())
        };
        Ok(match args {
            ["open", image, flags @ ..] | ["open", flags @ .., image] if matches!(flags, [] | ["--rw"]) => {
                let attached = Attached { image: host(image)?.into(), rw: !flags.is_empty() };
                // A damaged volume still attaches: `check` and `salvage` work on it.
                drop(attached.device(attached.rw)?);
                self.attached = Some(attached);
                self.status()?
            }
            ["close"] => {
                let closed = self.attached.take().ok_or_else(detached)?;
                Reply::value(MshValue::text(format!("closed {}\n", closed.image.display())))
            }
            [] | ["status"] => self.status()?,
            ["ls"] => self.attached()?.list("/")?,
            ["ls", path] => self.attached()?.list(&inside(path))?,
            ["stat", path] => self.attached()?.stat(&inside(path))?,
            ["cat", path] => {
                let (out, status) = self.attached()?.exec(false, &["cat", &inside(path)])?;
                Reply { status, ..Reply::value(MshValue::Bytes(out.into())) }
            }
            ["get", path, to] => self.attached()?.command(false, &["get", &inside(path), &host(to)?])?,
            ["put", from, path] => self.attached()?.command(true, &["put", &host(from)?, &inside(path)])?,
            ["cp", "--reflink", from, to] => {
                self.attached()?.command(true, &["cp", "--reflink", &inside(from), &inside(to)])?
            }
            ["cp", from, to] if !from.starts_with('-') => {
                self.attached()?.command(true, &["cp", &inside(from), &inside(to)])?
            }
            ["mkdir", "-p", path] => self.attached()?.command(true, &["mkdir", "-p", &inside(path)])?,
            ["mkdir", path] => self.attached()?.command(true, &["mkdir", &inside(path)])?,
            ["rm", path] => self.attached()?.command(true, &["rm", &inside(path)])?,
            ["check"] => self.attached()?.check(false)?,
            ["check", "--scrub"] => self.attached()?.check(true)?,
            ["salvage", to] => self.attached()?.command(false, &["salvage", &host(to)?])?,
            _ => return Err(USAGE.into()),
        })
    }

    fn snap(&mut self, args: &[&str]) -> Result<Reply, String> {
        let attached = self.attached()?;
        match args {
            [] | ["list"] => {
                let snaps = attached.mount()?.snapshot_list().map_err(describe)?;
                Ok(Reply::table(batch(&["id", "name", "created", "generation"], snaps.into_iter().map(|s| {
                    vec![
                        MshValue::U64(s.id),
                        MshValue::text(s.name),
                        MshValue::text(crate::render::entries::date_text(s.created_ns.div_euclid(1_000_000_000))),
                        MshValue::U64(s.txg),
                    ]
                }))))
            }
            [verb @ ("create" | "restore"), which] => attached.command(true, &["snap", verb, which]),
            ["delete", which] => {
                let snaps = attached.mount()?.snapshot_list().map_err(describe)?;
                let by_id = which.parse::<u64>().ok().filter(|id| snaps.iter().any(|s| s.id == *id));
                let named: Vec<u64> = snaps.iter().filter(|s| s.name == *which).map(|s| s.id).collect();
                let id = match (by_id, named.as_slice()) {
                    (Some(id), _) | (None, &[id]) => id,
                    (None, []) => return Err(format!("no snapshot {which}")),
                    _ => return Err(format!("several snapshots are named {which}; use an id: {named:?}")),
                };
                let mut reply = attached.command(true, &["snap", "delete", &id.to_string()])?;
                reply.value = Some(MshValue::text(format!("deleted snapshot {id}\n")));
                Ok(reply)
            }
            _ => Err(SNAP_USAGE.into()),
        }
    }

    fn attached(&self) -> Result<&Attached, String> {
        self.attached.as_ref().ok_or_else(detached)
    }

    fn status(&self) -> Result<Reply, String> {
        let mut rows = Vec::new();
        match &self.attached {
            None => rows.push(("state", MshValue::text("detached"))),
            Some(attached) => {
                rows.push(("image", MshValue::text(attached.image.to_string_lossy().into_owned())));
                rows.push(("mode", MshValue::text(if attached.rw { "rw" } else { "ro" })));
                match attached.mount() {
                    Ok(fs) => {
                        let s = fs.statfs();
                        let bytes = |blocks: u64| MshValue::U64(blocks * fs_mpfs::BLOCK_SIZE as u64);
                        rows.push(("state", MshValue::text("mounted")));
                        rows.push(("label", MshValue::text(s.label)));
                        rows.push(("generation", MshValue::U64(s.txg)));
                        rows.push(("total_bytes", bytes(s.total_blocks)));
                        rows.push(("free_bytes", bytes(s.free_blocks)));
                    }
                    Err(error) => rows.push(("state", MshValue::text(error))),
                }
            }
        }
        Ok(Reply::table(fields(rows)))
    }
}

type Volume = Mpfs<fs_mpfs::accessor::WindowBlockDevice>;

impl Attached {
    fn opts(&self, rw: bool) -> OpenOpts {
        OpenOpts { rw: rw && self.rw, ..OpenOpts::default() }
    }

    fn device(&self, rw: bool) -> Result<fs_mpfs::accessor::WindowBlockDevice, String> {
        open_target(&self.image, self.opts(rw))
    }

    /// A read-only mount.
    fn mount(&self) -> Result<Volume, String> {
        Mpfs::mount(self.device(false)?).map_err(|e| format!("cannot mount: {}", describe(e)))
    }

    /// One command of the volume's own accessor: what it printed and its
    /// status. A command that writes is committed only if it succeeds, and
    /// is refused by the accessor when the volume was attached read-only.
    fn exec(&self, writes: bool, words: &[&str]) -> Result<(Vec<u8>, i32), String> {
        let mut session = MpfsSession::open(&self.image, self.opts(writes))?;
        let mut out = Vec::new();
        let outcome = session.exec(words, &mut out)?;
        session.finish()?;
        Ok((out, i32::from(outcome == ExecOutcome::Issues)))
    }

    fn command(&self, writes: bool, words: &[&str]) -> Result<Reply, String> {
        let (out, status) = self.exec(writes, words)?;
        let mut reply = Reply::value(MshValue::text(String::from_utf8_lossy(&out).into_owned()));
        if out.is_empty() {
            reply.value = None;
        }
        Ok(Reply { status, ..reply })
    }

    fn list(&self, path: &str) -> Result<Reply, String> {
        let mut fs = self.mount()?;
        let (at, inode) = walk(&mut fs, path, false)?;
        let rows = if inode.kind == FileType::Directory {
            let entries = fs.readdir(inode.ino, None, usize::MAX).map_err(describe)?;
            let mut rows = Vec::with_capacity(entries.len());
            for entry in entries {
                let inode = fs.stat(entry.ino).map_err(describe)?;
                let full = format!("{}/{}", at.trim_end_matches('/'), entry.name);
                rows.push(row(entry.name, full, &inode));
            }
            rows
        } else {
            let name = at.rsplit('/').next().unwrap_or_default().to_owned();
            vec![row(name, at, &inode)]
        };
        Ok(Reply::table(batch(&["name", "kind", "size", "modified", "mode", "path"], rows.into_iter())))
    }

    fn stat(&self, path: &str) -> Result<Reply, String> {
        let mut fs = self.mount()?;
        let (at, inode) = walk(&mut fs, path, false)?;
        let mut rows = vec![
            ("path", MshValue::text(at)),
            ("type", MshValue::text(kind(inode.kind))),
            ("inode", MshValue::U64(inode.ino)),
            ("mode", MshValue::text(format!("{:04o}", inode.mode))),
            ("links", MshValue::U64(u64::from(inode.nlink))),
            ("size", MshValue::U64(inode.size)),
            ("blocks", MshValue::U64(inode.blocks)),
            ("modified", MshValue::text(crate::render::entries::date_text(inode.mtime_ns.div_euclid(1_000_000_000)))),
        ];
        if inode.kind == FileType::Symlink {
            rows.push(("target", MshValue::text(fs.readlink(inode.ino).map_err(describe)?)));
        }
        if inode.flags & fsck::DATA_LOSS != 0 {
            rows.push(("warning", MshValue::text("repair replaced unreadable parts of this file with zeros")));
        }
        Ok(Reply::table(fields(rows)))
    }

    /// Reads only: the volume is opened without write access.
    fn check(&self, scrub: bool) -> Result<Reply, String> {
        let mut dev = self.device(false)?;
        let report = fsck::check(&mut dev, scrub);
        let counts = Mpfs::mount(&mut dev).and_then(|mut fs| count(&mut fs)).ok();
        let number = |n: Option<u64>| n.map_or(MshValue::Null, MshValue::U64);
        let columns = [
            "superblock_gen", "inodes", "file_blocks", "errors", "double_allocations", "leaked_blocks", "status",
        ];
        let values = vec![
            MshValue::U64(report.txg),
            number(counts.map(|c| c.0)),
            number(counts.map(|c| c.1)),
            MshValue::U64(report.errors),
            MshValue::U64(report.double_allocations),
            MshValue::U64(report.leaked_blocks),
            MshValue::text(if report.clean() { "clean" } else { "NOT CLEAN" }),
        ];
        let mut reply = Reply::table(batch(&columns, std::iter::once(values)));
        reply.status = i32::from(!report.clean());
        reply.note = report.corrupt_paths.iter().map(|p| format!("damaged data: {}\n", p.escape_debug())).collect();
        Ok(reply)
    }
}

/// The inodes of the live tree and the data blocks they map (blocks that
/// clones share count once for each file).
fn count<D: MpfsBlockDevice>(fs: &mut Mpfs<D>) -> fs_mpfs::Result<(u64, u64)> {
    let mut seen = HashSet::from([ROOT]);
    let mut work = vec![ROOT];
    let mut blocks = 0;
    while let Some(ino) = work.pop() {
        let inode = fs.stat(ino)?;
        blocks += inode.blocks;
        if inode.kind == FileType::Directory {
            for entry in fs.readdir(ino, None, usize::MAX)? {
                if seen.insert(entry.ino) {
                    work.push(entry.ino);
                }
            }
        }
    }
    Ok((seen.len() as u64, blocks))
}

/// The inode at an absolute volume path and its canonical spelling. Links on
/// the way are followed; a final one only when `follow` is set.
fn walk(fs: &mut Volume, path: &str, follow: bool) -> Result<(String, Inode), String> {
    let fail = |e| format!("{path}: {}", describe(e));
    let split = |p: &str| p.split('/').filter(|c| !c.is_empty()).map(String::from).collect::<VecDeque<_>>();
    let mut stack: Vec<(String, u64)> = Vec::new();
    let mut todo = split(path);
    let mut links = 0;
    while let Some(name) = todo.pop_front() {
        match name.as_str() {
            "." => continue,
            ".." => {
                stack.pop();
                continue;
            }
            _ => {}
        }
        let dir = stack.last().map_or(ROOT, |d| d.1);
        let inode = fs.lookup(dir, &name).map_err(fail)?;
        if inode.kind == FileType::Symlink && (follow || !todo.is_empty()) {
            links += 1;
            if links > MAX_LINKS {
                return Err(format!("{path}: too many symbolic links"));
            }
            let target = fs.readlink(inode.ino).map_err(fail)?;
            if target.starts_with('/') {
                stack.clear();
            }
            let mut next = split(&target);
            next.append(&mut todo);
            todo = next;
            continue;
        }
        stack.push((name, inode.ino));
    }
    let inode = fs.stat(stack.last().map_or(ROOT, |d| d.1)).map_err(fail)?;
    let at = stack.into_iter().map(|d| d.0).collect::<Vec<_>>().join("/");
    Ok((format!("/{at}"), inode))
}

/// A path within the volume. It always starts with `/`, so the accessor never
/// reads a leading `:` as its host-transfer mark.
fn inside(path: &str) -> String {
    if path.starts_with('/') { path.into() } else { format!("/{path}") }
}

/// The literal words of the line: nothing is expanded.
fn words(source: &str, engine: Option<&dyn SplashFrontEnd>) -> Result<Vec<String>, String> {
    let tokens = lexer::lex(source.trim(), engine).map_err(|diag| diag.message)?;
    tokens.into_iter().map(|token| {
        let Kind::Word(word) = token.kind else {
            return Err("`mpfs` and `snap` lines cannot be piped, chained or redirected".into());
        };
        word.parts.into_iter().map(|part| match part.kind {
            PartKind::Literal(text) => Ok(text),
            PartKind::Ref(_) | PartKind::Island(_) => Err("quote `$` with single quotes: it is not expanded here".into()),
        }).collect()
    }).collect()
}

fn detached() -> String {
    "no MPFS volume is attached; `mpfs open <image> [--rw]`".into()
}

fn describe(error: Error) -> &'static str {
    match error {
        Error::Io => "I/O error",
        Error::Corrupt => "the volume is damaged (try `mpfs check`)",
        Error::NotFound => "not found",
        Error::NotDirectory => "not a directory",
        Error::Invalid => "invalid name",
        _ => "the volume refused the operation",
    }
}

fn kind(kind: FileType) -> &'static str {
    match kind {
        FileType::File => "file",
        FileType::Directory => "dir",
        FileType::Symlink => "symlink",
    }
}

fn row(name: String, path: String, inode: &Inode) -> Vec<MshValue> {
    vec![
        MshValue::text(name),
        MshValue::text(kind(inode.kind)),
        MshValue::U64(inode.size),
        MshValue::I64(inode.mtime_ns.div_euclid(1_000_000_000)),
        MshValue::U64(u64::from(inode.mode)),
        MshValue::text(path),
    ]
}

fn fields(rows: Vec<(&str, MshValue)>) -> TableBatch {
    batch(&["field", "value"], rows.into_iter().map(|(k, v)| vec![MshValue::text(k), v]))
}

fn batch(columns: &[&str], rows: impl Iterator<Item = Vec<MshValue>>) -> TableBatch {
    let origin = RunId { block: BlockId { session: 0, serial: 0 }, gen: 1 };
    TableBatch {
        columns: columns.iter().map(|c| (*c).to_owned()).collect(),
        rows: rows.enumerate()
            .map(|(i, values)| Row { id: RowId { origin, ordinal: i as u64 }, values })
            .collect(),
    }
}
