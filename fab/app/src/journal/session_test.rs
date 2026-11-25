#[test]
fn journal_links_a_ledctl_session_and_rebuilds_each_revision() {
    use crate::journal::{self, Plate};
    use fab_elec_host::doc_actions::TextChange;
    use makepad_ai_services::wire::CallOrigin;
    use makepad_app_shell::chat::ChatCaller;
    use makepad_strict_json::Value;
    use std::fs;

    let _cx = crate::cx_shared();
    let mut cx = Cx::new(Box::new(|_, _| {}));
    crate::chat::register_elec_actions();
    let root = journal::test_dir();
    let dir = root.join("journal");
    let mut docs = (*ledctl_plate()).clone();
    docs.remove("ledctl.req.splash");
    let start = Arc::new(docs);
    let plate = Plate::testing(&dir, "ledctl.fab.splash", &start);
    let mut host = ElecHost::open(&mut cx, Some(plate.clone()), 1, None, start, Arc::default(), Arc::default(), Arc::default());
    idle(&mut host, &mut cx, "load");
    assert!(!dir.exists(), "just opening a plate writes nothing");
    host.queue_action(&mut cx, "elec.stackup.set", vec![("thickness".into(),"1.2".into())], By::Person, Some(EngineCaller::BoardEdit(7)));
    idle(&mut host, &mut cx, "board form");
    assert_eq!(host.design().unwrap().units[0].board.as_ref().unwrap().stackup.thickness, 1_200_000);
    assert!(host.take_answers().is_empty());

    let ai = crate::electronics_actor(ChatCaller::from_origin(CallOrigin::Conversation, 9), 12);
    host.run_action(&mut cx, "elec.rules.set", vec![("clearance".into(),"0.31".into())], ai, Some(12));
    idle(&mut host, &mut cx, "AI rules");
    assert!(host.take_answers().iter().any(|(id,ok,_)| *id == 12 && *ok));
    assert!(matches!(host.take_turn_steps().as_slice(), [(9, _)]), "the conversation edit belongs to turn 9");

    let agent = crate::electronics_actor(ChatCaller::from_origin(CallOrigin::Remote, 9), 13);
    let sent = cx.capture_actions(|cx| {
        host.run_action(cx, "elec.part.place", vec![("part".into(), "lamps[0].r".into()), ("at".into(), "[31mm 22mm]".into())], agent, Some(13));
        idle(&mut host, cx, "remote move");
    });
    let answers = host.take_answers();
    assert!(matches!(answers.as_slice(), [(13, true, text)] if text.contains("checks:") && text.contains("new: [") && text.contains("gone: ")
        && (text.contains("check: \"Dangling\"") || text.contains("check: \"Unconnected\""))),
        "the agent's move must answer with the before/after checks for the track it disconnected");
    assert!(host.take_turn_steps().is_empty(), "a remote edit during turn 9 must add no conversation undo step");
    let cues: Vec<_> = sent.iter().filter_map(|a| a.downcast_ref::<ElecOutsideEdit>()).collect();
    assert!(matches!(cues.as_slice(), [cue] if cue.origin == EditOrigin::Agent && cue.origin.cue(&cue.label) == format!("Agent: {}", cue.label)),
        "the remote edit must emit one pane cue labelled with the agent");

    host.run_action(&mut cx, "elec.req.add", vec![("name".into(),"two layers".into()), ("measure".into(),"board(\"ledctl\").layers".into()),
        ("bound".into(),"{max: 2}".into())], By::Person, None);
    idle(&mut host, &mut cx, "create document");
    let sources = |host: &ElecHost| -> fab_model::Docs {
        host.driver.snap().unwrap().docs.as_ref().unwrap().texts.iter()
            .filter(|doc| !(fab_elec_lang::DocKind::of_name(&doc.name) == Some(fab_elec_lang::DocKind::System) && doc.text.is_empty()))
            .map(|doc| (doc.name.clone(), doc.text.clone())).collect()
    };
    let before_type = sources(&host);
    assert!(before_type.contains_key("ledctl.req.splash"));
    let name = "ledctl.ckt.splash";
    let rev = host.driver.snap().unwrap().docs.as_ref().unwrap().texts.iter().find(|d| d.name == name).unwrap().rev;
    let typed = format!("{}\n// typed change\n", before_type[name]);
    host.run_text(&mut cx, TextAsk { doc: name.into(), rev, change: TextChange::Whole(typed.clone()) }, By::Person, None);
    idle(&mut host, &mut cx, "typed change");
    let before_undo = sources(&host);
    assert!(&*before_undo[name] == typed);
    host.undo(&mut cx);
    idle(&mut host, &mut cx, "undo");
    assert!(sources(&host) == before_type);

    host.run_action(&mut cx, "elec.stackup.set", vec![("finish".into(), "unknown finish".into())], By::Person, None);
    idle(&mut host, &mut cx, "refusal");
    let mut external = before_type;
    external.insert(name.into(), Arc::from(format!("{}\n// outside\n", external[name])));
    host.reload(&mut cx, 1, None, Arc::new(external.clone()), Arc::default());
    idle(&mut host, &mut cx, "outside reload");
    assert!(sources(&host) == external);

    let deadline = Instant::now() + HANG_GUARD;
    while plate.pending() != 0 { assert!(Instant::now() < deadline); std::thread::yield_now(); }
    let rows = journal::read_rows(&dir).unwrap();
    let kind = |r: &Value, k: &str| r.get("kind").and_then(Value::as_str) == Some(k);
    let num = |r: &Value, k: &str| r.get(k).and_then(Value::as_u64).unwrap();
    let calls: Vec<_> = rows.iter().filter(|r| kind(r,"call")).collect();
    assert_eq!(calls.len(), 6);
    let remote = calls.iter().find(|r| r.get("action").and_then(Value::as_str) == Some("elec.part.place")).expect("journal must contain the remote move");
    let actor = remote.get("actor").expect("the journal must record the remote caller");
    assert_eq!(actor.get("kind").and_then(Value::as_str), Some("agent"), "the journal must name the outside agent as actor");
    assert_eq!(actor.get("call").and_then(Value::as_u64), Some(13), "the actor must carry the remote call id");
    assert!(actor.get("turn").is_none(), "the journal must give the outside agent no conversation turn");
    assert_eq!(rows.iter().filter(|r| kind(r,"done")).count(), calls.len());
    for call in calls {
        let id = num(call,"id");
        let done = rows.iter().find(|r| kind(r,"done") && num(r,"id") == id).unwrap();
        let mut effects: Vec<_> = rows.iter().filter(|r| kind(r,"effect") && num(r,"call") == id).map(|r| num(r,"seq")).collect();
        effects.sort_unstable();
        let seqs: Vec<_> = done.get("seqs").unwrap().as_arr().unwrap().iter().map(|s| s.as_u64().unwrap()).collect();
        assert_eq!(seqs, effects);
        assert_eq!(effects.len(), usize::from(done.get("outcome").and_then(Value::as_str) == Some("ok")));
        if call.get("action").unwrap().as_str() == Some("elec.rules.set") {
            assert_eq!(num(call.get("actor").unwrap(),"turn"), 9);
        }
    }
    assert_eq!(rows.iter().filter(|r| kind(r,"effect")).count(),5);
    assert_eq!(rows.iter().filter(|r| kind(r,"reload")).count(),1);
    let undo = rows.iter().find(|r| kind(r,"history")).unwrap();
    for (bound, folder, expected) in [(Some(num(undo,"order") - 1), "before", before_undo), (None, "after", sources(&host))] {
        let copy = root.join(folder);
        journal::rebuild(&dir, bound, &copy).unwrap();
        assert_eq!(fs::read(copy.join("ledctl.fab.splash")).unwrap(), b"// fixture\nuse mod.fab.*\n");
        let (docs, assets, _) = fab_model::project::load_elec(&copy.join("ledctl.fab.splash")).unwrap();
        assert!(docs == expected, "rebuilt documents at {folder}");
        assert!(assets.is_empty());
    }
    let names: BTreeSet<_> = fs::read_dir(&root).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(names, ["after".into(),"before".into(),"journal".into()].into());
    fs::remove_dir_all(root).unwrap();
}

/// Native release measurement. The sink timer encloses everything from the live step's
/// document discovery through its send. Evaluation, splicing and DRC run outside that timer.
#[test]
fn journal_native_cost_on_drum16() {
    if cfg!(debug_assertions) || cfg!(relax) { return }
    use crate::journal::{self, Electronics, Plate};
    use fab_elec_host::{JournalEvent, JournalSink, Mailbox};
    use std::sync::Mutex;
    let _cx = crate::cx_shared();
    let mut cx = Cx::new(Box::new(|_, _| {}));
    let root = journal::test_dir();
    let source = fab_elec_fixtures::docs("drum16").unwrap();
    let texts: fab_model::Docs = source.docs().iter().filter(|d| d.is_file()).map(|d| (d.name.clone(), d.text.clone())).collect();
    let dir = root.join("journal");
    let plate = Plate::testing(&dir, "drum16.fab.splash", &texts);
    let drain = plate.measured_writer();
    // The UI registration and call/done paths can be measured without building a second
    // copy of the board on the app driver. The engine below owns the fixture.
    let mut host = ElecHost::start(&mut cx, 1, None, Arc::default(), Arc::default(), Arc::default(), Arc::default());
    host.journal = Some(Electronics::new(plate.clone()));
    let args = vec![("board".to_owned(), "drum16".to_owned()), ("thickness".into(), "1.2".into())];
    let mut ui = Vec::new();
    for _ in 0..512 {
        let begin = Instant::now();
        let dest = host.begin_call(None, By::Person, "elec.stackup.set", || journal::arguments(&args));
        ui.push(begin.elapsed());
        host.answer(dest, Ok("{ok: true}".into()));
    }

    let samples = Arc::new(Mutex::new((Vec::new(), Vec::new())));
    struct Measured { sink: Electronics, samples: Arc<Mutex<(Vec<Duration>, Vec<Duration>)>> }
    impl JournalSink for Measured {
        fn receive(&self, event: JournalEvent<'_>) {
            let typed = matches!(event, JournalEvent::Effect { label: "type", .. });
            let begin = Instant::now();
            self.sink.receive(event);
            let elapsed = begin.elapsed();
            let mut pair = self.samples.lock().unwrap();
            if typed { pair.1.push(elapsed) } else { pair.0.push(elapsed) }
        }
    }
    let sink = Electronics::new(plate);
    let (design, docs) = Docs::load(source, fab_elec_lang::std_libs());
    let unit = design.units.iter().find(|u| u.name == "drum16").unwrap();
    let item = unit.board.as_ref().unwrap().placed[0].id;
    let unit = unit.id;
    let mut engine = Engine::new_held(design, Arc::new(fab_elec_cam::builtin_factories()), Arc::default(), Arc::default(), "measure".into())
        .with_docs(docs).with_journal(Some(Arc::new(Measured { sink, samples: samples.clone() })));
    let mail = Mailbox::default();
    for i in 0..9 {
        mail.push(Cmd::Commit { ops: vec![DesignOp::Board { unit, op: BoardOp::Move { item, by: P::mm(if i % 2 == 0 { 0.1 } else { -0.1 },0.0) } }],
            place: vec![], label:"move".into(), circuits:vec![], expect:None, by:By::Person, ticket:None });
        assert!(engine.step(mail.take(), &mut |_| {}).rejected.is_empty());
    }
    for _ in 0..9 {
        let text = engine.docs().unwrap().view().texts.iter().find(|t| t.name == "drum16.pcb.splash").unwrap();
        let end = text.text.len() as u32;
        mail.push(Cmd::Text { doc: text.doc, base_rev: text.rev, edits: vec![fab_elec_design::TextEdit { doc: text.doc, span: end..end, text:"\n// board note\n".into() }],
            group:None, label:"type".into(), by:By::Person, tag:None, ticket:None });
        loop {
            let step = engine.step(mail.take(), &mut |_| {});
            assert!(step.rejected.is_empty());
            if step.evals.is_empty() { break }
            for job in step.evals { mail.result(job.run()); }
        }
    }
    let median = |t: &mut Vec<Duration>| { t.sort_unstable(); t[t.len()/2].as_secs_f64()*1e6 };
    let mut times = samples.lock().unwrap();
    assert_eq!((times.0.len(), times.1.len()), (9,9));
    let (count, written) = drain();
    println!("drum16 journal: UI call {:.2} us (512), part move {:.2} us (9), typed board line {:.2} us (9), medians; {} records in {:.4} s, {:.1} records/s",
        median(&mut ui), median(&mut times.0), median(&mut times.1), count, written.as_secs_f64(), count as f64/written.as_secs_f64());
    std::fs::remove_dir_all(root).unwrap();
}
