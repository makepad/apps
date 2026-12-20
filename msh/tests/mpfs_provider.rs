//! `mpfs` and `snap` through the session worker, on a real container file.

use makepad_app_msh::{
    render::Content,
    session_worker::{value_text, Output, Request, SessionWorker, Update},
};
use makepad_msh_core::{CancelToken, MshValue};
use makepad_widgets::Cx;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

struct Shell {
    _cx: Cx,
    worker: SessionWorker,
    dir: PathBuf,
    ticket: u64,
}

impl Shell {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("msh-mpfs-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs_mpfs::accessor::format_container(&dir.join("home.mpfs"), 4, "test").unwrap();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let worker = SessionWorker::spawn(&mut cx, dir.clone(), dir.clone(), None).unwrap();
        Self { _cx: cx, worker, dir, ticket: 0 }
    }

    fn run(&mut self, line: &str) -> Output {
        self.ticket += 1;
        self.worker.submit(Request { ticket: self.ticket, source: line.into(), cancel: CancelToken::new() });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match self.worker.poll() {
                Some(Update::Done { ticket, mut outputs, rejected: None, .. }) if ticket == self.ticket => {
                    return outputs.remove(0)
                }
                Some(Update::Done { rejected: Some(diag), .. }) => panic!("{line}: {}", diag.message),
                _ => {}
            }
            assert!(Instant::now() < deadline, "timed out on {line}");
            std::thread::yield_now();
        }
    }

    /// The text of a command that must succeed.
    fn ok(&mut self, line: &str) -> String {
        let out = self.run(line);
        assert_eq!(out.block.status, 0, "{line}: {}", out.block.err);
        out.block.value().ok().map_or_else(String::new, |v| value_text(&v))
    }

    fn refused(&mut self, line: &str, why: &str) {
        let out = self.run(line);
        assert_ne!(out.block.status, 0, "{line} must fail");
        assert!(out.block.err.contains(why), "{line}: {:?}", out.block.err);
    }

    /// One column of a table result.
    fn column(&mut self, line: &str, name: &str) -> Vec<String> {
        let out = self.run(line);
        assert_eq!(out.block.status, 0, "{line}: {}", out.block.err);
        let Content::Table(rows) = &out.content else { panic!("{line}: not a table") };
        let at = rows.column(name).unwrap_or_else(|| panic!("{line}: no column {name}"));
        rows.batch.rows.iter().map(|row| rows.shown(at, &row.values[at])).collect()
    }

    fn free(&mut self) -> u64 {
        let fields = self.column("mpfs status", "field");
        let values = self.column("mpfs status", "value");
        values[fields.iter().position(|f| f == "free_bytes").unwrap()].parse().unwrap()
    }

    fn host(&self, name: &str, data: &[u8]) {
        fs::write(self.dir.join(name), data).unwrap();
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_volume_is_cloned_snapshotted_restored_checked_and_salvaged() {
    let mut sh = Shell::new("cycle");
    sh.refused("snap list", "no MPFS volume is attached");
    sh.refused("mpfs ls", "no MPFS volume is attached");
    sh.ok("mpfs open home.mpfs --rw");

    let data: Vec<u8> = (0..512 * 1024).map(|i| (i % 251) as u8).collect();
    sh.host("data.bin", &data);
    sh.host("edit.txt", b"rewritten by the edit");
    sh.ok("mpfs mkdir /work");
    sh.ok("mpfs put data.bin /work/original");
    let before = sh.free();
    sh.ok("mpfs cp --reflink /work/original work/clone");
    assert!(before - sh.free() < 64 * 1024, "a reflink shares the data blocks");
    sh.ok("mpfs put edit.txt /work/clone");
    assert_eq!(sh.ok("mpfs cat /work/clone"), "rewritten by the edit");
    let original = sh.run("mpfs cat /work/original").block.value().unwrap();
    assert_eq!(original.bytes().unwrap(), data.as_slice(), "the source of a clone is untouched");

    assert_eq!(sh.column("mpfs ls /work", "name"), ["clone", "original"]);
    let listing = sh.run("mpfs ls work");
    let Content::Table(rows) = &listing.content else { panic!("ls is a table") };
    assert!(!rows.is_entries(), "volume paths must not act as host paths");
    assert!(matches!(rows.value(0, "path"), Some(MshValue::Text(p)) if p.as_ref() == "/work/clone"));
    assert!(sh.column("mpfs stat /work/original", "value").contains(&"524288".to_owned()));

    sh.ok("snap create pre-ai");
    sh.ok("mpfs rm /work/original");
    sh.ok("mpfs put edit.txt /work/added");
    assert_eq!(sh.column("snap list", "name"), ["pre-ai"]);
    sh.ok("snap restore pre-ai");
    assert_eq!(sh.column("mpfs ls /work", "name"), ["clone", "original"]);
    sh.ok("mpfs get /work/original restored.bin");
    assert_eq!(fs::read(sh.dir.join("restored.bin")).unwrap(), data);

    for line in ["mpfs check", "mpfs check --scrub"] {
        assert_eq!(sh.column(line, "status"), ["clean"]);
        assert_eq!(sh.column(line, "errors"), ["0"]);
        assert_eq!(sh.column(line, "inodes"), ["4"]);
    }
    assert!(sh.ok("mpfs salvage recovered").contains("salvaged 2 files"));
    assert_eq!(fs::read(sh.dir.join("recovered/work/original")).unwrap(), data);
    sh.refused("mpfs salvage recovered", "must be empty");

    sh.ok("snap create spare");
    sh.ok("snap delete pre-ai");
    assert_eq!(sh.column("snap list", "name"), ["spare"]);
    sh.refused("snap delete pre-ai", "no snapshot");
    sh.ok("mpfs close");
    sh.refused("snap create late", "no MPFS volume is attached");
}

#[test]
fn a_volume_attached_without_rw_is_never_written() {
    let mut sh = Shell::new("ro");
    sh.host("note", b"kept");
    sh.ok("mpfs open home.mpfs --rw");
    sh.ok("mpfs put note /note");
    sh.ok("snap create base");
    sh.ok("mpfs open home.mpfs");
    let image = |dir: &Path| fs::read(dir.join("home.mpfs")).unwrap();
    let before = image(&sh.dir);
    for line in [
        "mpfs put note /other", "mpfs cp /note /copy", "mpfs cp --reflink /note /copy", "mpfs rm /note",
        "mpfs mkdir /dir", "snap create more", "snap restore base", "snap delete base",
    ] {
        sh.refused(line, "read-only");
    }
    assert_eq!(sh.ok("mpfs cat note"), "kept");
    assert_eq!(sh.column("mpfs check --scrub", "status"), ["clean"]);
    sh.ok("mpfs salvage out");
    assert_eq!(image(&sh.dir), before, "not one byte of the image changed");

    sh.refused("mpfs cat /note | lines", "cannot be piped");
    sh.refused("mpfs cat :note", "not found");
    sh.refused("mpfs frobnicate", "mpfs open");
    sh.refused("mpfs open missing.mpfs", "cannot open");
    assert_eq!(sh.ok("mpfs cat /note"), "kept", "a failed open keeps the attached volume");
}
