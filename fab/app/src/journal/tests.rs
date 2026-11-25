use super::*;
use std::thread;

pub(crate) fn temp() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("fab-journal-{}-{}-{}", std::process::id(), time_ms(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap();
    path
}

fn call() -> Record {
    Record::Call { time: time_ms(), actor: s("person"), action: "elec.check.list".into(), args: obj(vec![]) }
}

#[test]
fn two_producers_preserve_creation_order() {
    let dir = temp();
    let (journal, writer) = Journal::channel(dir.clone(), Arc::default(), 4, Arc::new(|_| {}));
    let worker = thread::spawn(move || writer.run());
    let threads: Vec<_> = (0..2).map(|_| {
        let journal = journal.clone();
        thread::spawn(move || (0..40).map(|_| journal.send(call())).collect::<Vec<_>>())
    }).collect();
    let mut sent: Vec<_> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
    drop(journal);
    worker.join().unwrap();
    sent.sort_unstable();
    let mut disk: Vec<_> = read_rows(&dir).unwrap().iter().map(|r| r.get("order").unwrap().as_u64().unwrap()).collect();
    disk.sort_unstable();
    assert_eq!(disk, sent);
    assert_eq!(disk, (1..=80).collect::<Vec<_>>());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn held_writer_retains_overflow_without_waiting() {
    let dir = temp();
    let notices = Arc::new(AtomicU64::default());
    let log = notices.clone();
    let (journal, writer) = Journal::channel(dir.clone(), Arc::default(), 1,
        Arc::new(move |n| { assert!(n > 0); log.fetch_add(1, Ordering::Relaxed); }));
    let (release, gate) = mpsc::channel();
    let worker = thread::spawn(move || { gate.recv().unwrap(); writer.run(); });
    for _ in 0..36 { journal.send(call()); }
    assert_eq!(notices.load(Ordering::Relaxed), 1);
    assert!(!dir.join(LOG).exists());
    drop(journal);
    release.send(()).unwrap();
    worker.join().unwrap();
    assert_eq!(read_rows(&dir).unwrap().len(), 36);
    fs::remove_dir_all(dir).unwrap();
}

fn write_checkpoint(dir: &Path, loaded: fab_model::LoadedProject) {
    let (journal, writer) = Journal::channel(dir.to_owned(), Arc::default(), 4, Arc::new(|_| {}));
    journal.send(Record::Checkpoint(Arc::new(loaded.files)));
    drop(journal);
    writer.run();
}

#[test]
fn rebuild_keeps_the_manifest_that_was_opened() {
    let root = temp();
    let manifest = root.join("case.fab.splash");
    let original = b"// the author's opening comment\nuse mod.fab.*\n";
    fs::write(&manifest, original).unwrap();
    let mut model = fab_model::project::load(&manifest, &Default::default()).unwrap();
    fs::write(&manifest, b"// a later revision\n").unwrap();
    let journal = root.join("journal");
    write_checkpoint(&journal, model.opened_files.take().unwrap());
    let copy = root.join("copy");
    rebuild(&journal, None, &copy).unwrap();
    assert_eq!(fs::read(copy.join("case.fab.splash")).unwrap(), original);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rebuild_applies_only_the_requested_prefix() {
    let root = temp();
    let dir = root.join("journal");
    let (journal, writer) = Journal::channel(dir.clone(), Arc::default(), 4, Arc::new(|_| {}));
    let name = "board.elec/main.pcb.splash";
    let change = |before: &[u8], after: &[u8]| Change::whole(name.into(), Some(before), Some(Arc::from(after)));
    journal.send(Record::Checkpoint(Arc::new([(name.into(), Arc::from(&b"one"[..]))].into())));
    let call_id = journal.send(call());
    let at = journal.send(Record::Effect { call: None, seq: 7, actor: s("person"), label: "type".into(), action: None, changes: vec![Change {
        name: name.into(), before: Some(sha256_hex(b"one")), after: Some(sha256_hex(b"once")),
        edits: vec![(2, 2, "c".into())], blob: None,
    }] });
    journal.send(Record::Done { call: call_id, outcome: "ok", reply: "ok".into(), seqs: vec![7] });
    journal.send(Record::History { undo: true, before: Some(7), after: None, changes: vec![change(b"once", b"one")] });
    journal.send(Record::Reload(vec![change(b"one", b"outside")]));
    drop(journal);
    writer.run();
    for (bound, folder, expected) in [(Some(at), "point", "once"), (None, "final", "outside")] {
        let dest = root.join(folder);
        rebuild(&dir, bound, &dest).unwrap();
        assert_eq!(fs::read_to_string(dest.join(name)).unwrap(), expected);
        assert!(rebuild(&dir, bound, &dest).is_err());
    }
    fs::remove_dir_all(root).unwrap();
}

// Recovery (fab-ai) captures the bytes; the app owns rebuild, so the regression runs here.
#[test]
fn rebuild_keeps_the_trailing_byte_of_a_recovered_mesh() {
    let root = temp();
    let store = fab_ai::plates::PlateStore::under(&root.join("settings"), &root.join("projects"));
    let plate = store.dir("fixture");
    fs::create_dir_all(plate.join("scripts")).unwrap();
    fs::create_dir_all(plate.join("current.meshes")).unwrap();
    // Recovery accepts readable files changed outside Fab under their previous digest.
    let previous = "0000000000000000";
    let source = b"// retained by recovery\nuse mod.fab.*\n";
    fs::write(plate.join(format!("scripts/{previous}.fab.splash")), source).unwrap();
    fs::write(plate.join(format!("scripts/{previous}.meta")), b"name\tcase\npath\tcase.fab.splash\n").unwrap();
    let mesh = b"FMSH\0\0\0\0\0\0\0\0\x7f";
    let mesh_path = plate.join(format!("current.meshes/{previous}.mesh"));
    fs::write(&mesh_path, mesh).unwrap();
    fs::write(plate.join("scripts/map"),
        format!("{previous}\tcurrent.fab.splash\n{previous}\tmeta\n{previous}\tcurrent.meshes/part.mesh\n")).unwrap();
    let mut model = store.working_model("fixture").unwrap();
    let decoded = &model.assets["part"].data;
    assert_eq!(fab_model::project::mesh_bytes(decoded), mesh[..mesh.len() - 1]);
    fs::remove_file(mesh_path).unwrap();
    let journal = plate.join("journal");
    write_checkpoint(&journal, model.opened_files.take().unwrap());
    let copy = root.join("copy");
    rebuild(&journal, None, &copy).unwrap();
    assert_eq!(fs::read(copy.join("case.meshes/part.mesh")).unwrap(), mesh);
    assert_eq!(fs::read(copy.join("case.fab.splash")).unwrap(), source);
    assert!(!copy.join("meta").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn quit_waits_for_a_refused_call_and_only_overrides_a_write_error() {
    use crate::elec_host::ElecHost;
    use fab_elec_design::By;
    use makepad_widgets::Cx;
    let _cx = crate::cx_shared();
    let mut cx = Cx::new(Box::new(|_, _| {}));
    for broken in [false, true] {
        let root = temp();
        let dir = root.join("journal");
        let plate = Plate::testing(&dir, "clean.fab.splash", &Default::default());
        let writer = plate.take_writer();
        let (open, gate) = mpsc::channel();
        let progress = writer.progress.clone();
        let worker = thread::spawn(move || {
            gate.recv().unwrap();
            writer.batch(writer.rx.recv().unwrap());
        });
        let mut host = ElecHost::open(&mut cx, Some(plate.clone()), 1, None, Arc::default(), Arc::default(), Arc::default(), Arc::default());
        host.run_action(&mut cx, "unregistered-private-action", vec![], By::Person, None);
        assert!(host.take_answers().is_empty());
        assert_eq!(plate.pending(), 3); // opening, refused call, done
        assert!(!dir.exists());
        let mut quit = Quit::default();
        quit.saved = true; // the clean model's save has already answered
        let mut lines = Vec::new();
        assert!(!live::quit_for(&mut quit, &plate, |s| lines.push(s)));
        if broken {
            fs::write(&dir, b"occupied").unwrap();
            open.send(()).unwrap();
            while !progress.write_error.load(Ordering::Acquire) { thread::yield_now(); }
            assert!(!live::quit_for(&mut quit, &plate, |s| lines.push(s)));
            quit.repeat();
            assert!(live::quit_for(&mut quit, &plate, |s| lines.push(s)));
            assert_eq!(lines, [format!("journal: unwritten records: 3 in {}", dir.display())]);
            assert!(!live::quit_for(&mut quit, &plate, |_| panic!("duplicate exit")));
            fs::remove_file(&dir).unwrap();
        } else {
            quit.repeat();
            assert!(!live::quit_for(&mut quit, &plate, |s| lines.push(s)));
            open.send(()).unwrap();
        }
        worker.join().unwrap();
        assert_eq!(plate.pending(), 0);
        if !broken { assert!(live::quit_for(&mut quit, &plate, |_| panic!("healthy writer"))); }
        let rows = read_rows(&dir).unwrap();
        assert!(rows.iter().any(|r| r.get("outcome").and_then(Value::as_str) == Some("refused")));
        assert_eq!(rows.len(), 3);
        fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn demo_reserves_its_journal_privately_and_save_adopts_it() {
    use fab_ai::{plates::PlateStore, Session};
    use fab_elec_design::By;
    use fab_plate::machine::Machine;
    use makepad_widgets::Cx;
    let root = temp();
    let make = || Session::new(Machine::dual_nozzle_350(), root.join("Documents"));
    let store = PlateStore::under(&root.join("fab"), &root.join("Documents"));
    let mut remote = make();
    assert!(Plate::opened(&mut remote).is_none());

    let _cx = crate::cx_shared();
    let cx = Cx::new(Box::new(|_, _| {}));
    let demo = || {
        let mut s = make();
        s.store = Some(store.clone());
        s.open_demo(fab_model::FabModel::new("unused"), "unused").unwrap();
        s
    };
    {
        let mut s = demo();
        Plate::opened(&mut s).unwrap().attach(&cx.thread_spawner());
    }
    assert!(fs::read_dir(&store.root).unwrap().all(|f| !f.unwrap().file_type().unwrap().is_dir()), "an untouched demo has no private working directory");
    let mut session = demo();
    let plate = Plate::opened(&mut session).unwrap();
    plate.attach(&cx.thread_spawner());
    Call::begin(&plate, By::Person, "elec.check.list", arguments(&[])).done("ok", "{}".into());
    while plate.pending() != 0 { thread::yield_now(); }
    assert!(store.list().is_empty());
    let id = session.working_id.id().to_owned();
    assert_eq!(read_rows(&store.dir(&id).join("journal")).unwrap().len(), 3);
    session.save(Some(root.join("saved.fab.splash"))).unwrap();
    assert_eq!(session.plate.as_deref(), Some(id.as_str()));
    assert_eq!(store.list().len(), 1);
    fs::remove_dir_all(root).unwrap();
}
