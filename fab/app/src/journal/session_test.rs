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
    let mut calls = crate::chat::Calls::default();
    let args = makepad_strict_json::parse(br#"{"action":"elec.rules.set","args":{"clearance":"0.31"}}"#).unwrap();
    calls.begin(Some(&plate), ai, 12, "fab.elec_edit", &args);
    calls.pending.insert(12, "elec_edit".into());
    host.tool_action(&mut cx, "elec.rules.set", vec![("clearance".into(),"0.31".into())], 12, calls.work_for(12, "fab.elec_edit").unwrap());
    idle(&mut host, &mut cx, "AI rules");
    let answers = host.take_answers();
    assert!(matches!(answers.as_slice(), [(12, true, _)]));
    let (_, ok, text) = answers.into_iter().next().unwrap();
    calls.finish(12, crate::chat::Answer { ok, text, images: vec![] });
    let result = crate::chat::tool_result("chat-rule", calls.answers.remove(&12).unwrap());
    calls.complete(12, "ok", &result.text);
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

    let snap = host.driver.snap().unwrap();
    let board = snap.design.units[0].board.as_ref().unwrap();
    let unit = board.unit;
    let conn = snap.conn.iter().find(|conn| conn.unit == Some(unit) && conn.of == fab_elec_view::StateOf::Committed).unwrap();
    let net = *conn.value.unrouted.first().expect("ledctl has a net for the Route button");
    let net_name = board.nets[net.ix()].name.clone();
    let unit_number = unit.0.to_string();
    let led_path = "lamps[3].d";
    let led = snap.design.units[0].circuit.comp(led_path).unwrap().id;
    let place = |free_panel| ViewAction::Place { unit, parts: vec![led], all: false, free_panel };
    let mut presses = Vec::new();
    for (press, action, args, commits) in [
        (ViewAction::Route { unit, nets: vec![net], method: fab_elec_route::Method::Interactive, reroute: false },
            "elec.route", vec![("unit", unit_number.as_str()), ("nets", net_name.as_str())], true),
        (place(true), "elec.place", vec![("unit", "ledctl"), ("mode", "@place"), ("parts", led_path), ("panel", "@free")], true),
        (place(false), "elec.place", vec![("unit", "ledctl"), ("mode", "@place"), ("parts", led_path)], false),
    ] {
        let before = host.undo_step();
        host.act(&mut cx, press);
        idle(&mut host, &mut cx, action);
        let after = host.undo_step();
        assert_eq!(after != before, commits, "Route and free placement commit; the standing panel LED is held");
        assert!(host.take_answers().is_empty(), "a board button has no chat recipient");
        let args = args.into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect::<Vec<_>>();
        presses.push((action, journal::arguments(&args), after.filter(|_| commits)));
    }

    let raw = "{\"clearance\":";
    let reason = "the arguments do not parse: unexpected end of input";
    journal::Call::refused(&plate, agent, "fab.apply", "remote-malformed", raw, reason);
    let deadline = Instant::now() + HANG_GUARD;
    while plate.pending() != 0 { assert!(Instant::now() < deadline); std::thread::yield_now(); }
    let rows = journal::read_rows(&dir).unwrap();
    let kind = |r: &Value, k: &str| r.get("kind").and_then(Value::as_str) == Some(k);
    let num = |r: &Value, k: &str| r.get(k).and_then(Value::as_u64).unwrap();
    let calls: Vec<_> = rows.iter().filter(|r| kind(r,"call")).collect();
    assert_eq!(calls.len(), 7 + presses.len());
    for (action, args, seq) in presses {
        let matching: Vec<_> = calls.iter().filter(|call| call.get("action").and_then(Value::as_str) == Some(action)
            && call.get("args") == Some(&args)).collect();
        let [call] = matching.as_slice() else { panic!("each board press must record its catalog action and arguments exactly once") };
        assert_eq!(call.get("actor").and_then(|actor| actor.get("kind")).and_then(Value::as_str), Some("person"));
        let id = num(call, "id");
        let done = rows.iter().find(|row| kind(row, "done") && num(row, "id") == id).expect("every board press must finish");
        assert_eq!(done.get("outcome").and_then(Value::as_str), Some(if seq.is_some() { "ok" } else { "refused" }));
        let seqs: Vec<_> = done.get("seqs").unwrap().as_arr().unwrap().iter().map(|s| s.as_u64().unwrap()).collect();
        assert_eq!(seqs, seq.into_iter().collect::<Vec<_>>(), "a press records the undo step its job actually committed");
    }
    let outer = calls.iter().filter(|r| r.get("action").and_then(Value::as_str) == Some("fab.elec_edit")).count();
    assert_eq!(outer, 1, "the electronics tool must have one outer call");
    assert!(calls.iter().all(|r| r.get("action").and_then(Value::as_str) != Some("elec.rules.set")),
        "the electronics host must only bind the outer tool's call");
    let remote = calls.iter().find(|r| r.get("action").and_then(Value::as_str) == Some("elec.part.place")).expect("journal must contain the remote move");
    let actor = remote.get("actor").expect("the journal must record the remote caller");
    assert_eq!(actor.get("kind").and_then(Value::as_str), Some("agent"), "the journal must name the outside agent as actor");
    assert_eq!(actor.get("call").and_then(Value::as_u64), Some(13), "the actor must carry the remote call id");
    assert!(actor.get("turn").is_none(), "the journal must give the outside agent no conversation turn");
    assert_eq!(rows.iter().filter(|r| kind(r,"done")).count(), calls.len());
    for call in calls {
        let id = num(call,"id");
        let done = rows.iter().find(|r| kind(r,"done") && num(r,"id") == id).unwrap();
        if call.get("action").and_then(Value::as_str) == Some("fab.apply") {
            assert_eq!(call.get("args").and_then(Value::as_str), Some(raw), "malformed arguments must be kept verbatim");
            assert_eq!(done.get("outcome").and_then(Value::as_str), Some("refused"));
            assert_eq!(done.get("reply").and_then(Value::as_str), Some(reason), "the refusal must contain only the parser's reason");
        }
        let mut effects: Vec<_> = rows.iter().filter(|r| kind(r,"effect") && num(r,"call") == id).map(|r| num(r,"seq")).collect();
        effects.sort_unstable();
        let seqs: Vec<_> = done.get("seqs").unwrap().as_arr().unwrap().iter().map(|s| s.as_u64().unwrap()).collect();
        assert_eq!(seqs, effects);
        assert_eq!(effects.len(), usize::from(done.get("outcome").and_then(Value::as_str) == Some("ok")));
        if call.get("action").unwrap().as_str() == Some("fab.elec_edit") {
            assert_eq!(call.get("args"), Some(&args), "the outer call records the tool arguments as received");
            assert_eq!(num(call.get("actor").unwrap(),"turn"), 9);
        }
    }
    assert_eq!(rows.iter().filter(|r| kind(r,"effect")).count(),7);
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
    use journal::replay::{Mode, Outcome, Request, StepKind};
    let replayed = root.join("calls");
    let mut steps = Vec::new();
    let report = journal::replay::replay(Request { journal: &dir, upto: None, into: &replayed, mode: Mode::Calls },
        &mut |step| steps.push(step.clone())).unwrap();
    assert_eq!(report.stopped, None, "the ledctl calls, including route and place, must reproduce their effects");
    for action in ["elec.stackup.set", "fab.elec_edit", "elec.route", "elec.place"] {
        assert!(steps.iter().any(|s| s.action.as_deref() == Some(action) && s.outcome == Outcome::Matched), "{action}");
    }
    assert!(steps.iter().any(|s| s.kind == StepKind::History && s.outcome == Outcome::Applied));
    let (docs, _, _) = fab_model::project::load_elec(&replayed.join("ledctl.fab.splash")).unwrap();
    assert_eq!(docs, sources(&host));
    let names: BTreeSet<_> = fs::read_dir(&root).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(names, ["after".into(),"before".into(),"calls".into(),"journal".into()].into());
    fs::remove_dir_all(root).unwrap();
}
