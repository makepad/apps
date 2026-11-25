use super::*;
use std::thread;

pub(crate) fn temp() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("fab-journal-{}-{}-{}", std::process::id(), time_ms(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap();
    path
}

fn call() -> Record {
    Record::Call { reference: "call-fixture".into(), time: time_ms(), actor: s("person"), action: "elec.check.list".into(), args: obj(vec![]) }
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
fn append_failure_reports_only_path_and_kind_then_retries_the_same_record() {
    let root = temp();
    let dir = root.join("plate/journal");
    let plate = Plate::testing(&dir, "board.fab.splash", &Default::default());
    let writer = plate.take_writer();
    let progress = writer_progress(&dir).unwrap();
    plate.checkpoint();
    writer.batch(writer.rx.recv().unwrap());
    let path = dir.join(LOG);
    let saved = dir.join("saved");
    fs::rename(&path, &saved).unwrap();
    fs::create_dir(&path).unwrap();
    let kind = OpenOptions::new().append(true).open(&path).unwrap_err().kind();
    plate.send(call());
    let row = writer.rx.recv().unwrap();
    let mut lines = Vec::new();
    for _ in 0..2 {
        assert!(!writer.try_write(&row, |line| lines.push(line)));
        assert!(progress.write_error());
        assert_eq!(progress.health(), Health::Failing(kind));
        assert_eq!(progress.pending(), 1);
    }
    assert_eq!(lines, [format!("journal: {}: {kind:?}", path.display())]);
    fs::remove_dir(&path).unwrap();
    fs::rename(saved, &path).unwrap();
    assert!(writer.try_write(&row, |_| panic!("unexpected write failure")));
    assert_eq!(progress.health(), Health::Ok);
    assert!(!progress.write_error());
    assert_eq!(progress.pending(), 0);
    assert_eq!(read_rows(&dir).unwrap().last().unwrap().get("action").and_then(Value::as_str), Some("elec.check.list"));
    fs::remove_dir_all(root).unwrap();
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
    let at = journal.send(Record::Effect { call: None, foreign: None, seq: 7, actor: s("person"), label: "type".into(), action: None, changes: vec![Change {
        name: name.into(), before: Some(sha256_hex(b"one")), after: Some(sha256_hex(b"once")),
        edits: vec![(2, 2, "c".into())], blob: None,
    }] });
    journal.send(Record::Done { call: call_id, outcome: "ok", reply: "ok".into(), seqs: vec![7], elsewhere: Default::default() });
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

#[test]
fn new_plate_import_links_the_origin_and_rebuilds_each_plate_independently() {
    use fab_elec_design::By;
    let root = temp();
    let store = fab_ai::plates::PlateStore::under(&root.join("settings"), &root.join("projects"));
    let mut session = fab_ai::Session::new(fab_plate::machine::Machine::dual_nozzle_350(), root.join("documents"));
    session.store = Some(store.clone());
    let context = ModelJournal::default();
    context.install(&mut session, None);
    let manifest = root.join("first.fab.splash");
    let first = b"// as opened\nuse mod.fab.*\n";
    fs::write(&manifest, first).unwrap();
    session.open(&manifest).unwrap();
    let a = Plate::opened(&mut session).unwrap();
    let a_id = session.plate.clone().unwrap();
    let dir_a = store.dir(&a_id).join("journal");
    // A pending read gives the import the same local number as B's first read.
    let held = Call::begin(&a, By::Person, "inspect", obj(vec![]));
    let mesh = root.join("solid.obj");
    fs::write(&mesh, b"v 0 0 0\nv 5 0 0\nv 0 5 0\nv 0 0 5\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n").unwrap();
    let by = By::Agent { call: 23 };
    let call = Call::begin(&a, by, "fab.import", obj(vec![("path", s(mesh.to_str().unwrap())), ("new_plate", Value::Bool(true))]));
    let reply = context.during(Some(Work::new(by, Some(&call))), || session.as_author(fab_ai::Author::Agent).import_file(&mesh, true));
    assert!(reply.ok, "new-plate import must commit");
    call.done("ok", reply.text);
    held.done("ok", "{}".into());
    let b = Plate::opened(&mut session).unwrap();
    let b_id = session.plate.clone().unwrap();
    assert_ne!(a_id, b_id);
    let dir_b = store.dir(&b_id).join("journal");
    Call::begin(&b, By::Person, "inspect", obj(vec![])).done("ok", "{}".into());
    a.measured_writer()();
    b.measured_writer()();
    let a_rows = read_rows(&dir_a).unwrap();
    let b_rows = read_rows(&dir_b).unwrap();
    let find = |rows: &[Value], key, val| rows.iter().find(|row| row.get(key).and_then(Value::as_str) == Some(val)).unwrap().clone();
    let import = find(&a_rows, "action", "fab.import");
    let local = find(&b_rows, "kind", "call");
    let effect = find(&b_rows, "kind", "effect");
    assert_eq!(import.get("id"), local.get("id"), "the two real calls must collide numerically");
    assert_ne!(import.get("ref"), local.get("ref"));
    assert_eq!(effect.get("call"), Some(&Value::Null));
    assert_eq!(effect.get("call_ref"), import.get("ref"));
    assert_eq!(effect.get("call_journal"), Some(&s(&a_id)));
    reader::tests::check_foreign(&store.root, &b_id, effect.get("order").unwrap().as_u64().unwrap(), &a_id, &import);
    let done = a_rows.iter().find(|r| r.get("outcome").is_some() && r.get("id") == import.get("id")).unwrap();
    assert_eq!(done.get("seqs").unwrap().as_arr().unwrap().len(), 0);
    let elsewhere = done.get("elsewhere").unwrap().as_arr().unwrap();
    assert_eq!(elsewhere, [obj(vec![("journal", s(&b_id)), ("seqs", Value::Arr(vec![effect.get("seq").unwrap().clone()]))])]);

    let copy_a = root.join("copy-a");
    rebuild(&dir_a, None, &copy_a).unwrap();
    assert_eq!(fs::read_dir(&copy_a).unwrap().count(), 1);
    assert_eq!(fs::read(copy_a.join("first.fab.splash")).unwrap(), first);
    let check_b = |name| {
        let copy = root.join(name);
        rebuild(&dir_b, None, &copy).unwrap();
        assert_eq!(fs::read_to_string(copy.join("model.fab.splash")).unwrap(), session.model.project_text());
        for (file, source) in &session.model.state().scripts {
            assert_eq!(fs::read_to_string(copy.join(file)).unwrap(), *source);
        }
    };
    check_b("copy-b");
    // A reader of the change stream is independent of the call-link schema.
    let mut unknown = effect;
    if let Value::Obj(fields) = &mut unknown {
        fields.retain(|(key, _)| !matches!(key.as_str(), "call" | "call_journal" | "order" | "changes"));
        let last = b_rows.iter().filter_map(|r| r.get("order").and_then(Value::as_u64)).max().unwrap();
        fields.extend([("call".into(), s("future link")), ("order".into(), number(last + 1)),
            ("changes".into(), Value::Arr(vec![]))]);
    }
    writeln!(OpenOptions::new().append(true).open(dir_b.join(LOG)).unwrap(), "{}", unknown.to_json()).unwrap();
    check_b("copy-b-future");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn undelivered_and_cancelled_panel_replies_finish_once() {
    let root = temp();
    let dir = root.join("journal");
    let plate = Plate::testing(&dir, "model.fab.splash", &Default::default());
    drop(PersonReply::begin(&plate, "abandoned", obj(vec![])));
    for (tool, ok, text) in [("finished", true, "{}"), ("failed", false, "{error: \"refused\"}"),
        ("stopped", false, "{error: \"cancelled\"}")] {
        let work = PersonReply::begin(&plate, tool, obj(vec![]));
        let reply = work.person.clone().unwrap();
        drop(work);
        reply.receive(ok, text);
    }
    plate.measured_writer()();
    let rows = read_rows(&dir).unwrap();
    let outcomes: Vec<_> = rows.iter().filter_map(|r| r.get("outcome")?.as_str()).collect();
    assert_eq!(outcomes, ["cancelled", "ok", "refused", "cancelled"]);
    fs::remove_dir_all(root).unwrap();
}
