use crate::files::{self, Scratch};
use crate::install;
use crate::patch::{Applied, State};
use crate::stage::{self, Upstream};
use crate::stops::Stop;
use crate::table::{CrateSpec, Table, Tree};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

// Keep the command's diagnostic alongside the individual reasons the driver routes.
pub struct Failure {
    pub message: String,
    pub stops: Vec<Stop>,
}

impl From<String> for Failure {
    fn from(message: String) -> Self { Self { stops: vec![Stop::from(message.clone())], message } }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self { message.to_owned().into() }
}

#[derive(Default)]
pub struct Round {
    stage: Option<PathBuf>,
    made: Tree,
    pin: String,
    date: String,
    pub rules: String,
    patches: String,
    needs_ruled: bool,
    pub inventory: String,
    pub summary: String,
    pub resumed: bool,
    pub guards: Vec<u8>,
    docs: &'static str,
    verified: Option<usize>,
    stops: Vec<Stop>,
}

impl Round {
    pub fn record_queue(&mut self, dir: &Path, applied: &Applied) -> Result<(), String> {
        if self.stage.is_none() { return crate::summary::write_patch_table(dir, &applied.rows); }
        for row in &applied.rows {
            write!(self.patches, "{}\t{}", row.file, patch_state(&row.state)).unwrap();
            if let Some(same) = row.same_change {
                write!(self.patches, "\tsame_change={same}").unwrap();
            }
            self.patches.push('\n');
            if matches!(row.state, State::Conflict(_) | State::Stale) { self.needs_ruled = true; }
            if let Some(bytes) = applied.patches.get(&row.file) {
                // A successful work seed retains its validated base identity.
                // A comparison-only directory contains just lines.txt.
                let (number, _) = row.file.split_once('-').ok_or("missing patch number")?;
                let identity = files::checked(dir, &format!("work/{number}/.solidsync-base"))?;
                if identity.try_exists().map_err(|e| files::error(&identity, e))? {
                    self.made.insert(row.file.clone(), bytes.clone());
                }
            }
        }
        // Preserve same_change for a drive which resumes this install journal.
        print!("{}", self.patches);
        install::atomic_file(dir, "patches.txt", self.patches.as_bytes())
    }
}

pub fn patch_state(state: &State) -> String {
    match state {
        State::Applied => "Applied".into(),
        State::Refreshed => "Refreshed".into(),
        State::Stale => "Stale".into(),
        State::Conflict(paths) => format!("Conflict({})", paths.join(", ")),
        State::Blocked(root) => format!("Blocked({root})"),
    }
}

// Copy directories as well as files. A patch which creates its first file
// needs its empty base/<crate> directory, and archived seeds have dot names.
fn copy_dir(src: &Path, dest: &Path) -> Result<(), String> {
    files::directory(dest)?;
    let src_path = src.canonicalize().map_err(|e| files::error(src, e))?;
    if dest.canonicalize().map_err(|e| files::error(dest, e))?.starts_with(&src_path) {
        return Err("carry source overlaps its destination".into());
    }
    copy_entries(src, dest)
}

fn copy_entries(src: &Path, dest: &Path) -> Result<(), String> {
    if !fs::symlink_metadata(src).map_err(|e| files::error(src, e))?.is_dir() {
        return Err(format!("expected carry directory {}", src.display()));
    }
    files::directory(dest)?;
    for entry in fs::read_dir(src).map_err(|e| files::error(src, e))? {
        let entry = entry.map_err(|e| files::error(src, e))?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        let kind = entry.file_type().map_err(|e| files::error(&from, e))?;
        if kind.is_dir() { copy_entries(&from, &to)?; }
        else if kind.is_file() { fs::copy(&from, &to).map_err(|e| files::error(&from, e))?; }
        else { return Err(format!("unexpected carry entry {}", from.display())); }
    }
    Ok(())
}

// Both trees are on the destination filesystem. Roll back a failed rename.
fn publish(fresh: &Path, dest: &Path, scratch: &Scratch) -> Result<(), String> {
    let previous = scratch.0.join("previous");
    let exists = dest.try_exists().map_err(|e| files::error(dest, e))?;
    if exists { fs::rename(dest, &previous).map_err(|e| files::error(dest, e))?; }
    if let Err(e) = fs::rename(fresh, dest) {
        if exists { fs::rename(previous, dest).map_err(|e| files::error(dest, e))?; }
        return Err(files::error(dest, e));
    }
    Ok(())
}

fn restore(carry: &Path, stage: &Path) -> Result<(), String> {
    let src = files::checked(carry, "work")?;
    let dest = files::checked(stage, "work")?;
    let tmp = Scratch::new(stage, "carry")?;
    let fresh = tmp.0.join("work");
    copy_dir(&src, &fresh)?;
    publish(&fresh, &dest, &tmp)
}

fn write_changes(out: &Path, before: &Tree, after: &Tree) -> Result<(), String> {
    let mut deleted = String::new();
    for name in before.keys().filter(|p| !after.contains_key(*p)) {
        writeln!(deleted, "fab/brep/{name}").unwrap();
    }
    for (name, data) in after {
        if before.get(name) != Some(data) { files::write(out, &format!("tree/fab/brep/{name}"), data)?; }
    }
    fs::write(out.join("deleted.txt"), deleted).map_err(|e| files::error(out, e))
}

fn capture_changes(dest: &Path, crates: &[CrateSpec], out: &Path, round: &mut Round,
    run: impl FnOnce(&mut Round) -> Result<(), Failure>) -> Result<(), String> {
    let owned = install::owned(crates);
    let before = install::snapshot_units(dest, &owned)?;
    if let Err(failure) = run(round) { round.stops.extend(failure.stops); }
    write_changes(out, &before, &install::snapshot_units(dest, &owned)?)
}

fn box_round(root: &Path, dest: &Path, crates: &[CrateSpec], pack: &Path, out: &Path, carry: Option<&Path>,
    round: &mut Round, sync: impl FnOnce(&Path, &Upstream, &mut Round) -> Result<(), Failure>) -> Result<(), String> {
    let stages = root.join("target/solidsync");
    let upstream = stage::open_pack(pack, &stages)?;
    round.pin = upstream.new.clone();
    stage::write_upstream_diffs(&upstream, crates, out)?;
    let dir = stages.join(&round.pin);
    round.date = stage::metadata(&upstream, &round.pin)?.0;
    capture_changes(dest, crates, out, round, |r|
        run_staged(&dir, dest, crates, carry, r, crate::doc::write, |r| sync(root, &upstream, r)))
}

fn run_staged(dir: &Path, dest: &Path, crates: &[CrateSpec], carry: Option<&Path>, round: &mut Round,
    doc: impl FnOnce() -> Result<(), String>, sync: impl FnOnce(&mut Round) -> Result<(), Failure>) -> Result<(), Failure> {
    if let Some(carry) = carry { restore(carry, dir)?; }
    round.stage = Some(dir.to_owned());
    sync(round)?;
    if round.resumed {
        let mut read = || -> Result<(), String> {
            round.patches = fs::read_to_string(dir.join("patches.txt")).map_err(|e| files::error(&dir, e))?;
            round.guards = fs::read(dir.join("guards.txt")).map_err(|e| files::error(&dir, e))?;
            if let Some((_, rules)) = round.summary.split_once("private scan: passed\n") { round.rules = rules.to_owned(); }
            let bytes = fs::read(dest.join(install::PIN)).map_err(|e| files::error(dest, e))?;
            for (kind, count) in crate::summary::Pin::read(&bytes)?.inventory {
                writeln!(round.inventory, "{kind}: {count}").unwrap();
            }
            Ok(())
        };
        if let Err(e) = read() { round.stops.push(e.into()); }
    }
    round.docs = match doc() {
        Ok(()) => "current",
        Err(e) => { round.stops.push(e.into()); "failed" }
    };
    match install::verify(dest, crates) {
        Ok(count) => {
            println!("verify: {count} files match sync/manifest.txt");
            round.verified = Some(count);
        }
        Err(e) => round.stops.push(e.into()),
    }
    Ok(())
}

fn write_carry(out: &Path, round: &Round, incoming: Option<&Path>) -> Result<(), String> {
    if let Some(dir) = &round.stage {
        let work = files::checked(dir, "work")?;
        if work.try_exists().map_err(|e| files::error(&work, e))? { copy_dir(&work, &out.join("carry/work"))?; }
        if round.needs_ruled { copy_dir(&dir.join("ruled"), &out.join("carry/ruled"))?; }
    } else if let Some(carry) = incoming {
        // A bad pack or an early snapshot error still hands the input seeds back.
        copy_dir(&files::checked(carry, "work")?, &out.join("carry/work"))?;
    }
    Ok(())
}

fn commit(round: &Round) -> String {
    if round.pin.is_empty() || round.date.is_empty() { return String::new(); }
    let date = round.date.split('T').next().unwrap_or(&round.date);
    let mut msg = format!("fab/brep: sync solidcore to {} ({date})\n", &round.pin[..12]);
    // summarize starts with the upstream subject and indents the manifest and
    // build details. Only its file, rule, patch and inventory rows belong here.
    let mut body = String::new();
    for line in round.summary.lines().skip(1).take_while(|l| *l != "private scan: passed") {
        if line.is_empty() || line.starts_with(' ') { continue; }
        // Only crate file-stat rows can contain a path. The remaining rows
        // name counts or queue filenames.
        let safe = match line.split_once(": files +") {
            Some((path, counts)) => files::local(path).is_ok() && !counts.contains(['/', '\\']),
            None => !line.contains(['/', '\\']),
        };
        if safe { writeln!(body, "{line}").unwrap(); }
    }
    if !body.is_empty() { msg.push('\n'); msg.push_str(&body); }
    msg
}

fn finish(out: &Path, round: &mut Round, carry: Option<&Path>) -> Result<(), String> {
    if let Err(e) = write_carry(out, round, carry) { round.stops.push(e.into()); }
    if !round.stops.is_empty() {
        for (name, bytes) in &round.made {
            if let Err(e) = files::write(out, &format!("carry/made/{name}"), bytes) { round.stops.push(e.into()); }
        }
    }
    let ok = round.stops.is_empty();
    let mut stops = String::new();
    let mut report = format!("# Solidcore sync\n\nPin: {}\n", if round.pin.is_empty() { "unavailable" } else { &round.pin });
    let section = |s: &str| if s.is_empty() { "None recorded.\n".to_owned() } else {
        s.lines().map(|line| format!("    {line}\n")).collect()
    };
    writeln!(report, "\n## Automatic rule rows\n\n{}", section(&round.rules)).unwrap();
    report.push_str("## Stops\n\n");
    if ok { report.push_str("None.\n"); }
    for s in &round.stops {
        let first = s.message.lines().next().unwrap_or("").replace(['\t', '\r'], " ");
        writeln!(stops, "{}\t{:?}\t{first}", s.class, s.who).unwrap();
        writeln!(report, "- {} ({:?}): {}", s.class, s.who, s.message).unwrap();
    }
    writeln!(report, "\n## Patch queue\n\n{}", section(&round.patches)).unwrap();
    writeln!(report, "## Inventory\n\n{}", section(&round.inventory)).unwrap();
    if !round.summary.is_empty() { writeln!(report, "## Sync summary\n\n{}", section(&round.summary)).unwrap(); }
    let docs = if round.docs.is_empty() { "not run" } else { round.docs };
    let verified = match round.verified {
        Some(n) => format!("passed, {n} files"),
        None if !round.docs.is_empty() => "failed".into(),
        None => "not run".into(),
    };
    writeln!(report, "\nDocs: {docs}\nVerify: {verified}\n\n## Next step\n").unwrap();
    report.push_str(if ok { "Run the guards listed in guards.txt.\n" }
        else { "Review the stops with their owners. Apply the returned tree and deletions, then resume with carry/.\n" });
    files::write(out, "stops.txt", stops.as_bytes())?;
    files::write(out, "report.md", report.as_bytes())?;
    files::write(out, "guards.txt", &round.guards)?;
    files::write(out, "commit.txt", commit(round).as_bytes())?;
    files::write(out, "status", if ok { b"ok\n" } else { b"stop\n" })
}

const OUTPUTS: [&str; 9] = ["status", "stops.txt", "report.md", "tree", "deleted.txt", "guards.txt", "commit.txt", "carry", "upstream-diff"];

fn check_output(out: &Path) -> Result<(), String> {
    match fs::symlink_metadata(out) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Ok(m) if m.is_dir() => (),
        _ => return Err(format!("expected an outbox directory at {}", out.display())),
    }
    let mut count = 0;
    for entry in fs::read_dir(out).map_err(|e| files::error(out, e))? {
        let name = entry.map_err(|e| files::error(out, e))?.file_name();
        if !OUTPUTS.contains(&name.to_str().unwrap_or("")) { return Err("output directory contains unrelated files".into()); }
        count += 1;
    }
    if count != 0 && count != OUTPUTS.len() {
        return Err("output directory contains an incomplete outbox".into());
    }
    Ok(())
}

pub fn run(pack: &Path, out: &Path, carry: Option<&Path>,
    sync: impl FnOnce(&Path, &Upstream, &mut Round) -> Result<(), Failure>) -> Result<(), String> {
    let out = std::path::absolute(out).map_err(|e| files::error(out, e))?;
    let checkout = install::checkout().and_then(|root| Ok((install::lock(&root)?, root)));
    check_output(&out)?;
    let tmp = Scratch::new(out.parent().ok_or("outbox needs a parent directory")?, "outbox")?;
    let fresh = tmp.0.join("outbox");
    files::directory(&fresh.join("tree"))?;
    files::directory(&fresh.join("upstream-diff"))?;
    files::directory(&fresh.join("carry/work"))?;
    files::write(&fresh, "deleted.txt", b"")?;
    let mut round = Round::default();
    let run = || -> Result<(), String> {
        let (_, root) = checkout.as_ref().map_err(String::clone)?;
        let dest = install::destination(root, None)?;
        let table = Table::load()?;
        box_round(root, &dest, &table.crates, pack, &fresh, carry, &mut round, sync)
    };
    if let Err(e) = run() { round.stops.push(e.into()); }
    finish(&fresh, &mut round, carry)?;
    publish(&fresh, &out, &tmp)?;
    if round.stops.is_empty() { Ok(()) } else { Err(crate::stops::messages(&round.stops)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::tests::sample_rules;
    use crate::{fix, patch, rules, table::Rules};
    use crate::stops::Who;

    #[test]
    fn the_outbox_carries_the_upstream_diff_per_crate() {
        let tmp = Scratch::new(&std::env::temp_dir(), "solidsync-diffs").unwrap();
        let pack = tmp.0.join("pack");
        let crates = [
            sample_rules().crates.remove(0),
            CrateSpec { upstream: "other".into(), dest: "nested/other".into(), ..sample_rules().crates.remove(0) },
        ];
        let source = format!("{}/src/fixture.rs", crates[0].upstream);
        files::directory(pack.join(&source).parent().unwrap()).unwrap();
        let (_, new, _) = stage::tests::pack_with_file(&pack, &source, ["parent\n", "old\n", "new\n"]);
        let dest = tmp.0.join("fab/brep");
        for same_pin in [false, true] {
            let out = tmp.0.join(if same_pin { "same" } else { "move" });
            if same_pin {
                let bundle = patch::git(&pack, &["bundle", "create", "pins.bundle", &format!("refs/pins/{new}")]).unwrap();
                assert!(bundle.status.success(), "{}", String::from_utf8_lossy(&bundle.stderr));
                let manifest = fs::read_to_string(pack.join("pack.txt")).unwrap();
                let pin_tree = manifest.lines().nth(1).unwrap().strip_prefix("new ").unwrap();
                fs::write(pack.join("pack.txt"), format!("old {pin_tree}\nnew {pin_tree}\n")).unwrap();
            }
            let mut round = Round::default();
            box_round(&tmp.0, &dest, &crates, &pack, &out, None, &mut round, |_, _, _| Err("fixture stop".into())).unwrap();
            finish(&out, &mut round, None).unwrap();
            assert_eq!(fs::read(out.join("status")).unwrap(), b"stop\n");
            assert_eq!(round.stops[0].message, "fixture stop");
            for (i, spec) in crates.iter().enumerate() {
                let diff = fs::read_to_string(out.join(format!("upstream-diff/{}.diff", spec.dest))).unwrap();
                if i == 0 && !same_pin {
                    assert!(diff.contains(&format!("diff --git a/{source} b/{source}\n")));
                    assert!(diff.contains("-old\n+new\n"));
                } else {
                    assert!(diff.is_empty(), "unexpected diff for {}", spec.dest);
                }
            }
        }
    }

    #[test]
    fn the_outbox_lists_changed_and_deleted_owned_files() {
        let tmp = Scratch::new(&std::env::temp_dir(), "solidsync-outbox").unwrap();
        let (dest, out) = (tmp.0.join("fab/brep"), tmp.0.join("out"));
        files::directory(&out).unwrap();
        for name in ["dest/src/removed.rs", "dest/NOTICE", "dest/LICENSE", "sync/attribution.md"] {
            files::write(&dest, name, b"received").unwrap();
        }
        let mut round = Round::default();
        capture_changes(&dest, &sample_rules().crates, &out, &mut round, |r| {
            fs::remove_file(dest.join("dest/src/removed.rs")).unwrap();
            fs::write(dest.join("dest/NOTICE"), b"new").unwrap();
            fs::write(dest.join("sync/attribution.md"), b"unowned").unwrap();
            files::write(&dest, "SYNC.md", b"docs").unwrap();
            r.pin = "1234567890abcdef1234567890abcdef12345678".into();
            r.date = "2026-11-29T12:34:56Z".into();
            r.summary = format!("sync {} {} upstream subject\ndest: files +1 -1 changed 1, lines +1 -1\n  Cargo.toml dependencies.path: outside\nC1: 3\npatches applied: none\nI1 and I2 counts unchanged\nprivate scan: passed\n", r.pin, r.date);
            r.guards = b"test package --lib -- guard\n".into();
            Ok(())
        }).unwrap();
        finish(&out, &mut round, None).unwrap();
        let mut returned = Tree::new();
        files::collect(&out, "tree", &mut returned).unwrap();
        assert_eq!(returned, Tree::from([("tree/fab/brep/dest/NOTICE".into(), b"new".into()),
            ("tree/fab/brep/SYNC.md".into(), b"docs".into())]));
        assert_eq!(fs::read(out.join("deleted.txt")).unwrap(), b"fab/brep/dest/src/removed.rs\n");
        assert_eq!(fs::read(out.join("status")).unwrap(), b"ok\n");
        assert_eq!(fs::read(out.join("stops.txt")).unwrap(), b"");
        assert_eq!(fs::read(out.join("guards.txt")).unwrap(), round.guards);
        assert_eq!(fs::read_to_string(out.join("commit.txt")).unwrap(),
            "fab/brep: sync solidcore to 1234567890ab (2026-11-29)\n\ndest: files +1 -1 changed 1, lines +1 -1\nC1: 3\npatches applied: none\nI1 and I2 counts unchanged\n");
    }

    const OLD: &str = "1111111111111111111111111111111111111111";
    const NEW: &str = "2222222222222222222222222222222222222222";
    const BASE: &str = "pub fn base() {}\n// gap\n// end\n";
    const LOCAL: &str = "pub fn local() {}\n// gap\n// end\n";
    const HOOK: &str = "pub fn hook() {}\n";
    const FIRST: &str = "0001-hook.patch";

    // The installed queue changes the first line of two separate files. The
    // new upstream changes that line in value.rs and appends to independent.rs.
    fn stop_at_second_patch(root: &Path) -> Tree {
        use makepad_core_util::sha256::sha256_hex;
        let dest = root.join("dest");
        let mut head = Tree::new();
        for (number, name) in [("0002", "value"), ("0003", "independent")] {
            let path = format!("src/{name}.rs");
            let patch = format!("Solidsync-Patch: {number} {name}\nCrate: dest\nWhat: change function\nRefreshed-At: {OLD}\nWhy: fixture\nGuard: example/lib::live\nUpstreamable: yes: independent\nFiles: {path} base={} result={}\n---\ndiff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1,3 +1,3 @@\n-pub fn base() {{}}\n+pub fn local() {{}}\n // gap\n // end\n",
                sha256_hex(BASE.as_bytes()), sha256_hex(LOCAL.as_bytes()));
            let file = format!("{number}-{name}.patch");
            files::write(&dest, &format!("sync/patches/{file}"), patch.as_bytes()).unwrap();
            files::write(&dest, &format!("dest/{path}"), LOCAL.as_bytes()).unwrap();
            head.insert(file, patch.into_bytes());
        }
        let table = sample_rules();
        let installed = install::snapshot(&dest, &table.crates, false).unwrap();
        files::write(&dest, install::MANIFEST, install::manifest(&installed).as_bytes()).unwrap();
        let stale = format!("{}\n[[orphan]]\nupstream = \"sample\"\nitem = \"tests::gone\"\nreason = \"previous cut\"\nexpected = 1\n", table.source);
        files::write(&dest, "sync/rules.toml", stale.as_bytes()).unwrap();
        files::write(&dest, "sync/skip.txt", b"").unwrap();

        let seed = root.join("seed");
        let path = "dest/src/hook.rs";
        patch::stage_ruled(&seed, &Tree::from([(path.into(), HOOK.as_bytes().into())])).unwrap();
        patch::new(&seed, NEW, &table.crates, patch::Queue { working: &head, head: &head },
            patch::New { number: "0001", name: "hook", files: vec![path.into()], what: Some("return bool".into()),
                why: Some("fixture".into()), guard: Some("example/lib::live".into()), upstreamable: Some("yes: independent".into()) },
            |_| unreachable!()).unwrap();
        fs::write(seed.join("work/0001/tree").join(path), "pub fn hook() -> bool { true }\n").unwrap();
        fixture_round(root, "first", &seed, &head);
        head
    }

    fn fixture_round(root: &Path, name: &str, carry: &Path, head: &Tree) {
        let dest = root.join("dest");
        let checkout = root.join(name);
        let out = checkout.join("outbox");
        files::directory(&out.join("tree")).unwrap();
        let table = sample_rules();
        let mut round = Round { pin: NEW.into(), date: "2026-11-29".into(), ..Round::default() };
        let dir = checkout.join("target/solidsync").join(NEW);
        capture_changes(&dest, &table.crates, &out, &mut round, |round|
            run_staged(&dir, &dest, &table.crates, Some(carry), round, || Ok(()), |r| {
                assert!(!dir.join("made").exists(), "review copies entered the pin stage");
                let mut raw = Tree::from([
                    ("sample/Cargo.toml".into(), b"[package]\nedition = \"2021\"\n".into()),
                    ("sample/src/lib.rs".into(), b"mod hook; mod value; mod independent;\npub mod native;\n#[test] #[ignore] fn retired() {}\n#[test] fn live() {}\n".into()),
                    ("sample/src/native.rs".into(), Vec::new()),
                    ("sample/src/c/shared.txt".into(), b"keep".into()),
                    ("sample/src/hook.rs".into(), HOOK.as_bytes().into()),
                    ("sample/src/value.rs".into(), BASE.replace("base()", "upstream()").into_bytes()),
                    ("sample/src/independent.rs".into(), format!("{BASE}// upstream\n").into_bytes()),
                ]);
                for path in ["LICENSE", "NOTICE", "ATTRIBUTION.md"] { raw.insert(path.into(), b"terms".into()); }
                let source = fs::read_to_string(dest.join("sync/rules.toml")).unwrap();
                let mut rules = Rules { table: Table::parse("rules.toml", &source)?, skips: String::new(), attribution: String::new() };
                let (mut prepared, fixes) = rules::settle(&raw, &mut rules, NEW).unwrap();
                prepared.apply_to(&mut raw, &Default::default())?;
                let mut files = crate::notices::project(&raw, &rules.table)?;
                patch::stage_ruled(&dir, &files)?;
                if !fixes.is_empty() { fix::write_working(&dest.join("sync"), &rules.table, "", &fixes, NEW)?; }
                let working = patch::load(&dest)?;
                let applied = patch::run(&dir, NEW, &table.crates, &mut files, patch::Queue { working: &working, head },
                    &mut Default::default(), &dir.join("work"), |path| files::read_file(&dest.join(path)))?;
                r.record_queue(&dir, &applied)?;
                if let Err(message) = applied.ensure_clean() {
                    assert_eq!(applied.rows[1].state, State::Conflict(vec!["src/value.rs".into()]));
                    let row = &applied.rows[1];
                    let stop = Stop { class: "patch", who: Who::Agent,
                        message: format!("{} {}", row.file, patch_state(&row.state)), fix: None };
                    return Err(Failure { message, stops: vec![stop] });
                }
                for (name, bytes) in applied.patches { files.insert(format!("sync/patches/{name}"), bytes); }
                files.insert(install::MANIFEST.into(), install::manifest(&files).into_bytes());
                install::install(&dir, &dest, &table.crates, &install::snapshot(&dest, &table.crates, true)?, &files, "")?;
                Ok(())
            })).unwrap();
        finish(&out, &mut round, Some(carry)).unwrap();
    }

    #[test]
    fn a_stopped_round_returns_rule_rows_and_leaves_the_queue() {
        let tmp = Scratch::new(&std::env::temp_dir(), "solidsync-parked").unwrap();
        let head = stop_at_second_patch(&tmp.0);
        let dest = tmp.0.join("dest");
        let out = tmp.0.join("first/outbox");
        assert_eq!(fs::read(out.join("status")).unwrap(), b"stop\n");
        assert_eq!(fs::read(out.join("stops.txt")).unwrap(), b"patch\tAgent\t0002-value.patch Conflict(src/value.rs)\n");
        assert_eq!(patch::load(&dest).unwrap(), head, "parked queue differs from the installed queue");
        install::verify(&dest, &sample_rules().crates).unwrap();
        let mut returned = Tree::new();
        files::collect(&out, "tree", &mut returned).unwrap();
        let corrected = fs::read(dest.join("sync/rules.toml")).unwrap();
        assert!(Table::parse("rules.toml", std::str::from_utf8(&corrected).unwrap()).unwrap().orphans.is_empty());
        assert_eq!(returned, Tree::from([("tree/fab/brep/sync/rules.toml".into(), corrected)]));
        assert_eq!(fs::read(out.join("deleted.txt")).unwrap(), b"");
        assert!(out.join("carry/work/0001/lines.txt").is_file());
        assert!(fs::read_to_string(out.join("carry/work/0002/tree/dest/src/value.rs")).unwrap().contains("<<<<<<< new upstream"));
        assert!(out.join("carry/work/0003/lines.txt").is_file(), "clean refresh produced comparison evidence");
        assert!(out.join("carry/ruled/dest/src/value.rs").is_file());
        let mut made = Tree::new();
        files::collect(&out, "carry/made", &mut made).unwrap();
        assert_eq!(made.keys().collect::<Vec<_>>(), [&format!("carry/made/{FIRST}")]);
    }

    #[test]
    fn the_next_round_remakes_the_same_patch() {
        let tmp = Scratch::new(&std::env::temp_dir(), "solidsync-resume").unwrap();
        let head = stop_at_second_patch(&tmp.0);
        let carry = tmp.0.join("first/outbox/carry");
        let review = carry.join("made").join(FIRST);
        let expected = fs::read(&review).unwrap();
        fs::write(review, "review copy deliberately edited").unwrap();
        fs::write(carry.join("work/0002/tree/dest/src/value.rs"), "pub fn resolved() {}\n").unwrap();
        fixture_round(&tmp.0, "second", &carry, &head);
        let out = tmp.0.join("second/outbox");
        assert_eq!(fs::read(out.join("status")).unwrap(), b"ok\n", "{}", fs::read_to_string(out.join("stops.txt")).unwrap());
        assert_eq!(fs::read(tmp.0.join("dest/sync/patches").join(FIRST)).unwrap(), expected);
        assert_eq!(fs::read(out.join("tree/fab/brep/sync/patches").join(FIRST)).unwrap(), expected);
        assert!(!out.join("carry/made").exists(), "successful round carried an old review copy");
    }
}
