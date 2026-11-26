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
    journal.send(Record::Checkpoint { manifest: Some(loaded.manifest), files: Arc::new(loaded.files) });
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
    let mut steps = Vec::new();
    let report = replay::state(&journal, None, &copy, &mut |step| steps.push(step.clone())).unwrap();
    assert!(report.stopped.is_none());
    assert_eq!(report.manifest.as_deref(), Some("case.fab.splash"));
    assert_eq!(report.steps, steps.len());
    assert!(matches!(&steps[..], [step] if step.kind == replay::StepKind::Checkpoint && step.outcome == replay::Outcome::Applied));
    assert_eq!(read_rows(&journal).unwrap()[0].get("manifest").and_then(Value::as_str), Some("case.fab.splash"));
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
    journal.send(Record::Checkpoint { manifest: None, files: Arc::new([(name.into(), Arc::from(&b"one"[..]))].into()) });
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
            let first = writer.rx.recv().unwrap();
            if broken { assert!(!writer.try_write(&first, |_| ())); }
            else { writer.batch(first); }
        });
        let mut host = ElecHost::open(&mut cx, Some(plate.clone()), 1, None, Arc::default(), Arc::default(), Arc::default(), Arc::default());
        host.run_action(&mut cx, "unregistered-private-action", vec![], By::Person, None);
        assert!(host.take_answers().is_empty());
        assert_eq!(plate.pending(), 3); // opening, refused call, done
        assert!(!dir.exists());
        let mut quit = Quit::default();
        if !broken { quit.answered(); } // exercise both orders of the save and journal acknowledgements
        let mut lines = Vec::new();
        let no_note = |_, _| panic!("no loss to record");
        assert!(!live::quit_for(&mut quit, &plate, no_note, |s| lines.push(s)));
        if broken {
            fs::write(&dir, b"occupied").unwrap();
            open.send(()).unwrap();
            while !progress.write_error.load(Ordering::Acquire) { thread::yield_now(); }
            assert!(!live::quit_for(&mut quit, &plate, no_note, |s| lines.push(s)));
            quit.repeat();
            assert!(!live::quit_for(&mut quit, &plate, |notes, done| {
                for note in notes.iter() { note.write(); }
                done.send(()).unwrap();
            }, |_| panic!("the worker has only been queued")));
            assert!(!live::quit_for(&mut quit, &plate, no_note, |_| panic!("the note finished before the model save")));
            quit.answered();
            assert!(live::quit_for(&mut quit, &plate, no_note, |s| lines.push(s)));
            assert_eq!(lines.len(), 1);
            assert!(lines[0].contains("3 for ") && lines[0].contains(root.to_str().unwrap()));
            assert!(!live::quit_for(&mut quit, &plate, no_note, |_| panic!("duplicate exit")));
            fs::remove_file(&dir).unwrap();
        } else {
            quit.repeat();
            assert!(!live::quit_for(&mut quit, &plate, no_note, |s| lines.push(s)));
            open.send(()).unwrap();
        }
        worker.join().unwrap();
        if broken {
            assert_eq!(plate.pending(), 3);
        } else {
            assert_eq!(plate.pending(), 0);
            assert!(live::quit_for(&mut quit, &plate, no_note, |_| panic!("healthy writer")));
            let rows = read_rows(&dir).unwrap();
            assert!(rows.iter().any(|r| r.get("outcome").and_then(Value::as_str) == Some("refused")));
            assert_eq!(rows.len(), 3);
        }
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

#[test]
fn third_quit_leaves_without_waiting_for_the_loss_note_worker() {
    let root = temp();
    let dir = root.join("plate/journal");
    let plate = Plate::testing(&dir, "model.fab.splash", &Default::default());
    let writer = plate.take_writer();
    plate.checkpoint();
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir(dir.join(LOG)).unwrap();
    assert!(!writer.try_write(&writer.rx.recv().unwrap(), |_| ()));
    let mut quit = Quit::default();
    let mut held = None;
    quit.repeat();
    assert!(!live::quit_for(&mut quit, &plate, |notes, done| held = Some((notes, done)), |_| panic!("still writing")));
    assert!(held.is_some());
    let no_second_worker = |_, _| panic!("the note is already queued");
    assert!(!live::quit_for(&mut quit, &plate, no_second_worker, |_| panic!("still writing")));
    quit.repeat();
    assert!(!live::quit_for(&mut quit, &plate, no_second_worker, |_| panic!("the model save is still pending")));
    quit.answered();
    let mut lines = Vec::new();
    assert!(live::quit_for(&mut quit, &plate, no_second_worker, |msg| lines.push(msg)));
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("1 for plate") && lines[0].contains("paths tried: none"));
    assert!(!live::quit_for(&mut quit, &plate, no_second_worker, |_| panic!("already exited")));
    drop(held);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn loss_note_discounts_a_retry_that_became_durable_before_exit() {
    let root = temp();
    for all in [false, true] {
        let dir = root.join(if all { "plates/all/journal" } else { "plates/some/journal" });
        let channel = || {
            let (journal, mut writer) = Journal::channel(dir.clone(), Arc::default(), 1, Arc::new(|_| ()));
            writer.settings = Some(root.clone());
            (journal, writer)
        };
        let (j, w) = channel();
        assert_eq!(w.prepare(&mut |_| ()).unwrap(), 0);
        j.send(Record::Checkpoint { manifest: None, files: Arc::default() });
        let row = w.rx.recv().unwrap();
        let second = j.reserve();
        let note = loss::Note::cut(&dir, &mut j.progress.orders.lock().unwrap()).unwrap();
        loss::Attempt::new(note, &dir, Some(&root)).write();
        assert!(w.try_write(&row, |_| panic!("the retry can write")));
        if all {
            let row = Ordered { order: second, checkpoint: None, record: call() };
            assert!(w.try_write(&row, |_| panic!("the retry can write")));
        }
        drop((j, w));
        let (_, w) = channel();
        assert_eq!(w.prepare(&mut |_| ()).unwrap(), 3);
        let rows = read_rows(&dir).unwrap();
        let loss = rows.iter().find(|r| r.get("cause").and_then(Value::as_str) == Some("unwritten")).unwrap();
        let (count, from) = if all { (0, 1) } else { (1, 2) };
        for (key, n) in [("count", count), ("from", from), ("to", 2)] {
            assert_eq!(loss.get(key).and_then(Value::as_u64), Some(n));
        }
        assert_eq!(rebuild(&dir, None, &root.join("copy")).is_ok(), all);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn malformed_loss_note_is_logged_once_and_the_plate_keeps_recording() {
    let root = temp();
    let plate = root.join("fixture");
    let dir = plate.join("journal");
    fs::create_dir(&plate).unwrap();
    let path = plate.join("loss-damaged.json");
    fs::write(&path, b"{unreadable").unwrap();

    let mut lines = Vec::new();
    // An idle discovery and separate producer openings can see the same note.
    let channel = || Journal::channel(dir.clone(), Arc::default(), 1, Arc::new(|_| ()));
    let (_, idle) = channel();
    idle.recover_notes(&mut |line| lines.push(line)).unwrap();
    for _ in 0..2 {
        let (journal, writer) = channel();
        journal.send(call());
        assert!(writer.try_write(&writer.rx.recv().unwrap(), |line| lines.push(line)));
    }
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains(path.to_str().unwrap()));
    assert!(!lines[0].contains("unreadable"));
    assert_eq!(fs::read(&path).unwrap(), b"{unreadable");
    let rows = read_rows(&dir).unwrap();
    assert_eq!(rows.len(), 2);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row.get("kind").and_then(Value::as_str), Some("call"));
        assert_eq!(row.get("order").and_then(Value::as_u64), Some(i as u64 + 1));
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unappliable_loss_note_leaves_room_for_valid_notes_and_calls() {
    let root = temp();
    let dir = root.join("journal");
    let plate = root.file_name().unwrap().to_str().unwrap();
    // The first note parses but its marker would exceed the journal order type.
    let write_note = |id, order| {
        let path = root.join(format!("loss-{id}.json"));
        let fields = obj(vec![("note", s(id)), ("plate", s(plate)), ("time_ms", number(0)), ("count", number(1)),
            ("from", number(order)), ("to", number(order))]);
        fs::write(&path, fields.to_json()).unwrap();
        path
    };
    let stuck = write_note("a", i64::MAX as u64);
    let good = write_note("b", 1);
    let (journal, writer) = Journal::channel(dir.clone(), Arc::default(), 1, Arc::new(|_| ()));
    journal.send(call());
    let mut lines = Vec::new();
    assert!(writer.try_write(&writer.rx.recv().unwrap(), |line| lines.push(line)));
    assert!(stuck.exists() && !good.exists());
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains(stuck.to_str().unwrap()));
    let rows = read_rows(&dir).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get("note").and_then(Value::as_str), Some("b"));
    assert_eq!(rows[1].get("kind").and_then(Value::as_str), Some("call"));
    assert_eq!(rows[1].get("order").and_then(Value::as_u64), Some(3));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn loss_without_a_plate_path_still_reports_the_count() {
    let dir = Path::new("");
    let (journal, _) = Journal::channel(dir.to_owned(), Arc::default(), 1, Arc::new(|_| ()));
    journal.reserve();
    let note = loss::Note::cut(dir, &mut journal.progress.orders.lock().unwrap()).unwrap();
    let attempt = loss::Attempt::new(note, dir, None);
    attempt.write();
    assert!(attempt.summary().contains("1 for unknown plate"));
    assert!(attempt.summary().contains("paths tried: none"));
}

fn model_save_at_quit(gone: bool) {
    use crate::model_host::{HostAction, ModelHost};
    use makepad_widgets::{Cx, Event};
    use std::time::Instant;

    let _owner = crate::cx_owned();
    let (send, answers) = mpsc::channel();
    let mut cx = Cx::new(Box::new(move |_, event| {
        if let Event::Actions(actions) = event {
            for action in actions {
                match action.downcast_ref::<HostAction>() {
                    Some(HostAction::Quit { id }) => send.send((*id, false)).unwrap(),
                    Some(HostAction::QuitHostGone { id }) => send.send((*id, true)).unwrap(),
                    _ => (),
                }
            }
        }
    }));
    if gone { cx.use_closed_task_pool(); }
    let mut host = ModelHost::start(&cx, false);
    let root = temp();
    let dir = root.join("plate/journal");
    let plate = Plate::testing(&dir, "model.fab.splash", &Default::default());
    let _writer = plate.take_writer();
    let mut quit = Quit::default();
    let asked = Instant::now();
    quit.begin(asked);
    host.hold_document_changes(true);
    let id = host.quit(None);
    assert!(host.document_waits());
    let no_note = |_, _| panic!("no loss note expected");
    let no_log = |_| panic!("no loss expected");
    let later = asked + Duration::from_secs(400);
    assert!(quit.saving_line(asked).unwrap().contains("Saving the plate"));
    assert!(quit.saving_line(asked + Duration::from_millis(800)).is_none());
    assert!(quit.saving_line(asked + Duration::from_secs(4)).unwrap().contains("4 s"));
    assert!(!live::quit_for_at(&mut quit, &plate, later, no_note, no_log));
    cx.handle_action_receiver();
    assert!(answers.try_recv().is_err());

    // On a closed pool the released job is dropped in Strand::submit. On
    // the live pool it runs the save. Both deliver exactly one tagged answer.
    if gone {
        quit.repeat();
        quit.repeat();
        assert!(!live::quit_for_at(&mut quit, &plate, later, no_note, no_log));
    }
    host.hold_document_changes(false);
    let watch = Instant::now();
    let outcome = loop {
        cx.handle_action_receiver();
        if let Ok(answer) = answers.try_recv() { break answer }
        assert!(watch.elapsed() < Duration::from_secs(60), "quit job did not answer");
        thread::yield_now();
    };
    assert_eq!(outcome, (id, gone));
    assert!(answers.try_recv().is_err());
    if gone {
        plate.checkpoint(); // healthy writer, one reserved record
        let line = quit.host_gone(later);
        assert!(line.contains("host stopped") && line.contains("unsaved") && line.contains("Journal entries kept"));
        let mut writing = None;
        let mut lines = Vec::new();
        assert!(!live::quit_for_at(&mut quit, &plate, later, |notes, done| writing = Some((notes, done)), |s| lines.push(s)));
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("journals=1, outstanding=1") && !lines[0].contains(dir.to_str().unwrap()));
        let after_display = later + Duration::from_secs(60);
        assert!(!live::quit_for_at(&mut quit, &plate, after_display, no_note, no_log));
        let (notes, done) = writing.unwrap();
        for note in notes.iter() { note.write(); }
        done.send(()).unwrap();
        assert!(fs::read_dir(dir.parent().unwrap()).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("loss-")));
        assert!(live::quit_for_at(&mut quit, &plate, after_display, no_note, no_log));
    } else {
        quit.answered();
        assert!(live::quit_for_at(&mut quit, &plate, later, no_note, no_log));
    }
    assert!(quit.saving_line(later).is_none());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn slow_model_save_shows_elapsed_until_its_answer() { model_save_at_quit(false); }

#[test]
fn dropped_model_quit_reports_unsaved_edits_and_writes_the_loss_note() { model_save_at_quit(true); }

/// A real model tool supplies the source and the effect bytes for the journal. The
/// optional println is part of the replayed script edit, after the checkpoint.
pub(crate) fn calls_fixture(root: &Path, print: bool, corrupt: bool, reserved: bool) -> PathBuf {
    let manifest = "piece.fab.splash";
    let initial = "// source fixture\nuse mod.fab.*\n";
    let path = root.join(manifest);
    fs::create_dir_all(root).unwrap();
    fs::write(&path, initial).unwrap();
    let mut session = fab_ai::Session::new(crate::print::CheckSetup::fab_defaults().machine().unwrap(), root.to_owned());
    session.open(&path).unwrap();
    let mut files = Files::from([(manifest.to_string(), Arc::from(initial.as_bytes()))]);
    if reserved { files.insert(replay::REPORT_FILE.into(), Arc::from(&b"plate file"[..])); }
    let dir = root.join("journal");
    let (journal, writer) = Journal::channel(dir.clone(), Arc::default(), 32, Arc::new(|_| {}));
    journal.send(Record::Checkpoint { manifest: Some(manifest.into()), files: Arc::new(files.clone()) });
    let actor = obj(vec![("kind", s("person"))]);
    let call = |action: &str, args| journal.send(Record::Call { reference: action.into(), time: 0, actor: actor.clone(), action: action.into(), args });
    let done = |id, seqs| journal.send(Record::Done { call: id, outcome: "ok", reply: "private-reply-marker".into(), seqs, elsewhere: Default::default() });
    done(call("fab.inspect", obj(vec![("marker", s("private-argument-marker"))])), vec![]);
    let layout = call("fab.workspace_edit", obj(vec![]));
    journal.send(Record::Effect { call: Some(layout), foreign: None, seq: 1, actor: actor.clone(), label: "layout".into(), action: None,
        changes: vec![Change::whole("kept.txt".into(), None, Some(Arc::from(&b"recorded effect"[..])))] });
    done(layout, vec![1]);
    done(call("fab.unknown_fixture_action", obj(vec![])), vec![]);
    journal.send(Record::Effect { call: None, foreign: None, seq: 2, actor: actor.clone(), label: "gesture".into(), action: None,
        changes: vec![Change::text("kept.txt".into(), "recorded effect", "after gesture")] });
    let print = if print { "mod.std.println(\"private-plate-output\")\n" } else { "" };
    let source = format!("use mod.fab.*\nlet m = mod.model\n{print}let block = m.box({{size: [8mm 4mm 4mm]}})\nobject(block)\n");
    let args = obj(vec![("script", s("block.cad.splash")), ("source", s(source)), ("request_id", s("private-argument-marker")),
        ("expected", s(session.model.head().text()))]);
    let id = call("fab.script", args.clone());
    let old = session.model.state().clone();
    let mut saved = mechanical::Saved::opened(manifest, &files, &old);
    let reply = session.as_author(fab_ai::Author::Person).call("script", &args, None);
    assert!(reply.ok, "fixture script must commit");
    let mut changes = saved.changes(&old, &session.model);
    assert!(changes.iter().any(|c| c.name == "block.cad.splash"));
    if corrupt { changes[0].after = Some(sha256_hex(b"a different effect")); }
    journal.send(Record::Effect { call: Some(id), foreign: None, seq: 3, actor: actor.clone(), label: "script".into(), action: None, changes });
    done(id, vec![3]);
    done(call("fab.params", obj(vec![])), vec![]);
    drop(journal);
    writer.run();
    dir
}
