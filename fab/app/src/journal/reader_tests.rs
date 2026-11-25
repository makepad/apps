use super::*;
use crate::journal::{test_dir, Binding, Call, Plate, Record, Writer};
use std::io::Write;
use std::thread;

fn start(root: &Path, folder: &str) -> Reader {
    let (mut reader, worker) = Reader::channel(root.to_owned());
    thread::spawn(move || worker.run());
    select(&mut reader, folder);
    reader
}

fn select(reader: &mut Reader, folder: &str) {
    let target = reader.select(folder).unwrap();
    let reply = receive(reader);
    assert!(reply.target == target && matches!(reply.answer, Answer::Changed), "the first scan belongs to the selected plate");
}

fn receive(reader: &mut Reader) -> Reply {
    reader.flush().unwrap();
    reader.replies.recv_timeout(Duration::from_secs(5)).expect("journal worker replies")
}

fn ask(reader: &mut Reader, request: Request) -> Answer {
    reader.request(request).unwrap();
    loop {
        let reply = receive(reader);
        assert_eq!(reply.target, reader.watch.as_ref().unwrap().target);
        if !matches!(reply.answer, Answer::Changed) { return reply.answer }
    }
}

fn page(reader: &mut Reader, filter: Filter, anchor: Option<Key>, size: usize) -> (Vec<Row>, Option<Key>) {
    let Answer::Page { rows, next } = ask(reader, Request::Page { filter, anchor, size }) else { panic!("expected a journal page") };
    (rows, next)
}

fn count(reader: &mut Reader, filter: Filter) -> usize {
    let Answer::Count(count) = ask(reader, Request::Count(filter)) else { panic!("expected a filtered count") };
    count
}

fn drain(writer: &Writer) {
    while let Ok(row) = writer.rx.try_recv() { writer.batch(row); }
}

#[test]
fn late_done_keeps_the_anchor_and_joins_in_creation_order() {
    use fab_elec_design::By;
    let root = test_dir();
    let dir = root.join("plate/journal");
    let mut reader = start(&root, "plate");
    let all = Filter::default();
    assert_eq!(count(&mut reader, all), 0);
    assert!(!root.join("plate").exists(), "browsing an untouched plate creates nothing");

    let plate = Plate::testing(&dir, "example.fab.splash", &Default::default());
    let writer = plate.take_writer();
    let by = By::Agent { call: 9 };
    let call = Call::begin(&plate, by, "inspect", obj(vec![]));
    let binding = Binding::new(call.clone());
    call.done("cancelled", "cancelled".into()); // Reserve before the late commit.
    plate.effect(Some(&call), 7, by, "move", vec![]);
    drain(&writer);
    assert_eq!(writer.progress.durable_end.load(Ordering::Acquire), fs::metadata(dir.join(LOG)).unwrap().len());

    assert!(matches!(receive(&mut reader).answer, Answer::Changed),
        "the watch notices the first durable writes without a page request");
    let (before, next) = page(&mut reader, all, None, 1);
    assert_eq!(before[0].kind, Kind::Effect);
    let anchor = before[0].key.clone();
    let call_key = next.unwrap();
    drop(binding);
    plate.send(Record::History { undo: true, before: Some(7), after: None, changes: vec![] });
    plate.send(Record::Reload(vec![]));
    drain(&writer);
    let filter = Filter { actor: Some(Actor::Agent), kind: None };
    let (after, next) = page(&mut reader, filter, Some(anchor.clone()), 2);
    assert_eq!(after[0].key, anchor);
    assert_eq!(after[1].kind, Kind::Done);
    assert_eq!(after[1].actor, Some(Actor::Agent));
    assert!(after[1].call_time_ms.is_some());
    assert_eq!(next.as_ref(), Some(&call_key));
    assert_eq!(page(&mut reader, filter, next, 1).0[0].key, call_key);
    let done_key = after[1].key.clone();
    assert!(call_key.position < done_key.position && done_key.position < anchor.position);
    for (from, expected) in [(anchor, &call_key), (done_key.clone(), &call_key), (call_key.clone(), &done_key)] {
        let Answer::Detail { partner: Partner::Found { key, .. }, .. } = ask(&mut reader, Request::Detail(from))
            else { panic!("each local record opens its partner") };
        assert_eq!(&key, expected);
    }
    assert_eq!(count(&mut reader, filter), 3);
    assert_eq!(count(&mut reader, all), 6);
    for kind in [Kind::History, Kind::Reload] {
        assert_eq!(count(&mut reader, Filter { kind: Some(kind), actor: None }), 1);
        for actor in [Actor::Person, Actor::Ai, Actor::Agent, Actor::Disk] {
            assert_eq!(count(&mut reader, Filter { kind: Some(kind), actor: Some(actor) }), 0);
        }
    }
    drop(reader);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_partial_tail_waits_and_a_damaged_line_has_an_address() {
    use fab_elec_design::By;
    let root = test_dir();
    let dir = root.join("plate/journal");
    let plate = Plate::testing(&dir, "example.fab.splash", &Default::default());
    let writer = plate.take_writer();
    plate.effect(None, 1, By::Disk, "disk change", vec![]);
    drain(&writer);
    let mut reader = start(&root, "plate");
    let all = Filter::default();
    assert_eq!(count(&mut reader, Filter { actor: Some(Actor::Disk), kind: Some(Kind::Effect) }), 1);
    let offset = writer.progress.durable_end.load(Ordering::Acquire);
    let mut file = fs::OpenOptions::new().append(true).open(dir.join(LOG)).unwrap();
    file.write_all(b"{malformed}\n{\"kind\":\"history\",\"order\":3}\n{\"kind\":\"done\",\"order\":5,\"id\":4}").unwrap();
    assert_eq!(count(&mut reader, all), 2, "even a complete line waits for the writer's sync");
    let publish = |file: &File| {
        file.sync_data().unwrap();
        writer.progress.durable_end.store(file.metadata().unwrap().len(), Ordering::Release);
    };
    publish(&file);
    assert_eq!(count(&mut reader, all), 4, "a missing newline keeps the tail out");
    let (rows, _) = page(&mut reader, all, None, 10);
    let diagnostic = &rows.iter().find(|r| r.kind == Kind::Diagnostic).unwrap().key;
    assert_eq!(diagnostic.position, Position::Diagnostic(offset));
    let Answer::Detail { record, .. } = ask(&mut reader, Request::Detail(diagnostic.clone())) else { panic!("diagnostic detail") };
    assert_eq!(record.get("offset").and_then(Value::as_u64), Some(offset));
    assert!(rows.iter().any(|r| r.kind == Kind::History), "records after damage remain readable");
    file.write_all(b"\n").unwrap();
    publish(&file);
    let ai = Filter { actor: Some(Actor::Ai), kind: Some(Kind::Done) };
    assert_eq!(count(&mut reader, all), 5);
    assert_eq!(count(&mut reader, ai), 0);
    file.write_all(b"{\"kind\":\"call\",\"order\":4,\"id\":4,\"actor\":{\"kind\":\"ai\"}}\n").unwrap();
    publish(&file);
    assert_eq!(count(&mut reader, ai), 1, "a done resolves its actor even when its call arrives later");
    drop(reader);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn switching_plate_during_scan_discards_the_old_generation() {
    let root = test_dir();
    let dir = root.join("first/journal");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(LOG), b"{\"order\":1,\"kind\":\"reload\"}\n{\"order\":2,\"kind\":\"history\"}\n").unwrap();
    let (mut reader, worker) = Reader::channel(root.clone());
    let (entered, scanning) = mpsc::channel();
    let (resume, gate) = mpsc::channel();
    let scan = thread::spawn(move || {
        let lines = std::cell::Cell::new(0);
        worker.serve(|generation| {
            lines.set(lines.get() + 1);
            if lines.get() == 2 { entered.send(()).unwrap(); gate.recv().unwrap(); }
            worker.generation.load(Ordering::Acquire) == generation
        })
    });
    let first = reader.select("first").unwrap();
    scanning.recv_timeout(Duration::from_secs(5)).unwrap(); // One line indexed; the scan is held before the next.
    reader.request(Request::Count(Filter::default())).unwrap();
    let second = reader.select("second").unwrap();
    assert_ne!(first.generation, second.generation);
    assert!(reader.try_recv().unwrap().is_none());
    resume.send(()).unwrap();
    // A queued old request may occupy the one-slot inbox. The UI services it only with try_recv.
    loop {
        if let Some(reply) = reader.try_recv().unwrap() {
            assert_eq!(reply.target, second, "no old page reaches the new plate");
            assert!(matches!(reply.answer, Answer::Changed));
            break
        }
        thread::yield_now();
    }
    assert!(page(&mut reader, Filter::default(), None, 2).0.is_empty());
    drop(reader);
    scan.join().unwrap();
    fs::remove_dir_all(root).unwrap();
}

/// Exercise the reader against the real new-plate import fixture and its colliding local id.
pub(in crate::journal) fn check_foreign(root: &Path, folder: &str, order: u64, origin: &str, expected: &Value) {
    let mut reader = start(root, folder);
    assert_eq!(count(&mut reader, Filter { actor: Some(Actor::Person), kind: Some(Kind::Call) }), 1);
    let key = Key { folder: folder.into(), position: Position::Order(order) };
    let Answer::Detail { partner: Partner::Found { key, record }, .. } = ask(&mut reader, Request::Detail(key))
        else { panic!("foreign effect must open the originating call") };
    assert_eq!(&*key.folder, origin);
    assert!(&record == expected, "the joined body is the originating call");
}

#[test]
fn foreign_links_only_open_literal_sibling_journals() {
    let root = test_dir();
    let local = root.join("store/b/journal");
    let outside = root.join("elsewhere/journal");
    fs::create_dir_all(&local).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join(LOG), b"{\"kind\":\"call\",\"id\":1,\"order\":1,\"ref\":\"portable\"}\n").unwrap();
    let mut file = File::create(local.join(LOG)).unwrap();
    let folders = ["gone", "../../elsewhere", "alias"];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("elsewhere"), root.join("store/alias")).unwrap();
    }
    for (i, folder) in folders.iter().enumerate() {
        writeln!(file, "{{\"kind\":\"effect\",\"order\":{},\"call\":null,\"call_ref\":\"portable\",\"call_journal\":\"{folder}\"}}", i + 1).unwrap();
    }
    let mut reader = start(&root.join("store"), "b");
    let (rows, _) = page(&mut reader, Filter::default(), None, folders.len());
    assert_eq!(rows.len(), folders.len());
    for row in rows {
        assert!(matches!(ask(&mut reader, Request::Detail(row.key)), Answer::Detail { partner: Partner::NotFound, .. }),
            "the local effect remains available when its call cannot be resolved safely");
    }
    drop(reader);
    fs::remove_dir_all(root).unwrap();
}
