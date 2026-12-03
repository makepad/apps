    use super::*;
    use fab_elec_board::Factories;
    use fab_elec_fixtures::ledctl;
    use std::time::{Duration, Instant};

    /// How long a test waits on the host before it calls the host hung. Every wait ends as soon
    /// as the host gets there; this bound only stops one that never does, so it is minutes, not
    /// seconds: a slow box is no failed test. On a loaded box (four test jobs beside these, 10 GB
    /// in use) a plate's first snapshot took over 60 s, where it takes under 5 s on a quiet one.
    const HANG_GUARD: Duration = Duration::from_secs(300);

    /// The AI's text change through the host as the app sends it (`fab.elec_text`), pumped until
    /// it is answered: whether it did what it asked, its answer, and the cues sent meanwhile.
    fn ai_text(host: &mut ElecHost, cx: &mut Cx, doc: &str, rev: u64, change: fab_elec_host::doc_actions::TextChange, id: u64) -> (bool, String, Vec<ElecOutsideEdit>) {
        let ask = TextAsk { doc: doc.into(), rev, change };
        let mut sent = cx.capture_actions(|cx| host.run_text(cx, ask, By::Ai { turn: 0, call: id }, Some(id)));
        let deadline = Instant::now() + HANG_GUARD;
        let mut cues = Vec::new();
        loop {
            cues.extend(sent.iter().filter_map(|a| a.downcast_ref::<ElecOutsideEdit>()).cloned());
            if let Some((_, ok, text)) = host.take_answers().into_iter().find(|answer| answer.0 == id) {
                return (ok, text, cues);
            }
            assert!(Instant::now() < deadline, "the text call {id} is answered");
            std::thread::sleep(Duration::from_millis(1));
            sent = cx.capture_actions(|cx| { host.event(cx, &Event::Signal); });
        }
    }

    /// The stock controller as a plate holds it: its files, the documents `ledctl()` is evaluated
    /// from (the stock's empty system document is no file, `Doc::is_file`).
    /// The controller's bench line with its 20 ms take, and the same bench with none: an open run
    /// plays until the test pauses or stops it, so no wait races a take's end on a loaded box.
    const OPEN_TAKE: (&str, &str) = (r#"bench("bringup", {circuit: "ledctl" run: {stop: 20ms}}"#, r#"bench("bringup", {circuit: "ledctl"}"#);

    fn ledctl_plate() -> Arc<fab_model::Docs> {
        let stock = fab_elec_fixtures::docs("ledctl").expect("the controller has stock documents");
        Arc::new(stock.docs().iter().filter(|d| d.is_file()).map(|d| (d.name.clone(), d.text.clone())).collect())
    }

    /// A value dragged through its series is heard while it moves (user, 11-18: "if we change a
    /// resistor i expect to hear it"): the playing run takes the value-only preview as an edit,
    /// with no restart, and goes back to the committed value when the drag is cancelled. A move's
    /// preview never reaches the run: the run keeps the committed design.
    #[test]
    fn a_value_preview_reaches_the_playing_run_and_a_move_preview_does_not() {
        use fab_elec_circuit::CircuitOp;
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let sources = fab_elec_fixtures::docs("ledctl").expect("the controller has fixture documents");
        // The bench's 20 ms take made open: the run plays on through every wait below until the
        // test ends, however long a loaded box takes over them (a 10 s take could end first).
        let docs: fab_model::Docs = sources.docs().into_iter().map(|doc| (doc.name.clone(), Arc::from(doc.text.replace(OPEN_TAKE.0, OPEN_TAKE.1)))).collect();
        assert!(docs.values().any(|text| text.contains(OPEN_TAKE.1)), "the controller's bench names no take");
        let mut host = ElecHost::start(&mut cx, 0, None, Arc::new(docs), Arc::default(),
            Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        // Each wait ends on the host's own progress; a run that ended or stands fails it at once.
        let until = |host: &mut ElecHost, cx: &mut Cx, what: &str, done: &dyn Fn(&ElecHost) -> bool| loop {
            host.event(cx, &Event::Signal);
            if done(host) { break; }
            host.assert_plays_on(what);
            std::thread::sleep(Duration::from_millis(1));
        };
        let t = |host: &ElecHost| host.sim.as_ref().and_then(|sim| sim.values()).map_or(0.0, |values| values.t);
        host.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(fab_elec_bench::SimCmd::Play))]));
        until(&mut host, &mut cx, "running values", &|host| host.sim.as_ref().and_then(|sim| sim.values()).is_some_and(|v| v.running && v.t >= 2e-3));
        let snap = host.driver.snap().expect("the snapshot arrives before running values").clone();
        let committed = snap.design.generation;
        assert_eq!(host.sim.as_ref().map(|sim| sim.generation()), Some(committed), "the run runs the committed design");
        let unit = snap.design.unit_by_name("ledctl").expect("the plate holds the controller");
        let boot = unit.circuit.comp("mcu.boot_r").expect("the fixture has its boot resistor");
        let value = boot.value.clone().expect("the boot resistor has a value");
        let qty = value.qty.expect("its value is a quantity");
        let tagged = |tag: u64| move |host: &ElecHost| host.driver.snap().is_some_and(|snap| snap.preview_tag == Some(tag));
        // A fresh lowering numbers the run anew; values taken as commands keep its number.
        let numbering = |host: &ElecHost| host.sim.as_ref().map(|sim| sim.index().generation);
        let run = numbering(&host);

        // a value dragged: its preview reaches the playing run before any release
        let tag = fab_elec_view::snapshot::next_tag();
        let dragged = fab_elec_circuit::Value { text: "22k".into(), qty: Some(fab_elec_circuit::Quantity { si: 22e3, ..qty }), tol: value.tol };
        host.act(&mut cx, ViewAction::Preview { tag, place: vec![], notes: vec![], label: "Set value".into(),
            ops: vec![DesignOp::Circuit { unit: unit.id, op: CircuitOp::SetValue { comp: boot.id, value: dragged } }] });
        until(&mut host, &mut cx, "the value's preview shown", &tagged(tag));
        let preview = host.driver.snap().and_then(|snap| snap.preview.clone()).expect("the value's preview");
        assert!(host.driver.sim_design().is_some_and(|design| Arc::ptr_eq(design, &preview)), "the run is handed the value's preview");
        until(&mut host, &mut cx, "the run on the dragged value", &|host| host.sim.as_ref().is_some_and(|sim| sim.generation() == preview.generation));
        assert_eq!(numbering(&host), run, "the dragged value is taken by the playing run as an edit, not a new run");
        host.act(&mut cx, ViewAction::CancelPreview);
        until(&mut host, &mut cx, "the run back on the committed value", &|host| host.sim.as_ref().is_some_and(|sim| sim.generation() == committed));
        assert_eq!(numbering(&host), run, "a cancelled drag goes back by the same edit");

        // a part moved on the board: its preview never reaches the run
        let item = unit.board.as_ref().expect("the fixture has a board").placed[0].id;
        let tag = fab_elec_view::snapshot::next_tag();
        host.act(&mut cx, ViewAction::Preview { tag, place: vec![], notes: vec![], label: "drag".into(),
            ops: vec![DesignOp::Board { unit: unit.id, op: BoardOp::Move { item, by: P::mm(2.0, 0.0) } }] });
        until(&mut host, &mut cx, "the move's preview shown", &tagged(tag));
        let shown = host.driver.snap().expect("the move's snapshot").clone();
        assert!(shown.preview.is_some() && host.driver.sim_design().is_some_and(|design| Arc::ptr_eq(design, &shown.design)),
            "the run is handed the committed design while a move previews");
        // 50 ms of the run's own time with the move previewed: the frames that would hand it on
        let from = t(&host);
        until(&mut host, &mut cx, "the run plays on through the move's preview", &|host| t(host) > from + 50e-3);
        assert_eq!(host.sim.as_ref().map(|sim| sim.generation()), Some(committed), "a move's preview never reaches the run");
        assert!(!host.sim.as_ref().is_some_and(|sim| sim.lowering()), "nor starts a lowering of it");
        assert_eq!(numbering(&host), run, "the run goes on through a move's preview");
        host.act(&mut cx, ViewAction::CancelPreview);
    }

    #[test]
    fn transport_owns_a_run_without_a_scope_and_keeps_the_stopped_leds() {
        use fab_elec_view::live::sim::{LiveStatus, SinkSlot};

        struct ScopeSink;
        impl fab_elec_sim::analysis::Sink for ScopeSink {}

        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let sources = fab_elec_fixtures::docs("ledctl").expect("the controller has fixture documents");
        // The bench's 20 ms take made open: a run that ended at 20 ms between two publications
        // left the waits below nothing to see (it hung) or replaced the stopped LED snapshot
        // between them, and a 10 s one could end under a loaded box's waits. The open run plays
        // on through every wait until Pause.
        let docs: fab_model::Docs = sources.docs().into_iter().map(|doc| (doc.name.clone(), Arc::from(doc.text.replace(OPEN_TAKE.0, OPEN_TAKE.1)))).collect();
        assert!(docs.values().any(|text| text.contains(OPEN_TAKE.1)), "the controller's bench names no take");
        let docs = Arc::new(docs);
        let mut host = ElecHost::start(&mut cx, 0, None, docs, Arc::default(),
            Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let send = |host: &mut ElecHost, cx: &mut Cx, action: SimAction| {
            host.event(cx, &Event::Actions(vec![Box::new(action)]));
        };
        // Each wait ends on the run's own progress, never on a clock: the playing run publishes,
        // and only a run that ended stops publishing.
        let until = |host: &mut ElecHost, cx: &mut Cx, what: &str, done: &dyn Fn(&ElecHost, &Cx) -> bool| loop {
            host.event(cx, &Event::Signal);
            if done(host, cx) { break; }
            if let Some(error) = host.sim.as_ref().and_then(|sim| sim.error()) {
                panic!("{what}: the run ended: {error}");
            }
            std::thread::sleep(Duration::from_millis(1));
        };

        assert!(host.sim.is_none(), "no scope or transport means no bench");
        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::Play));
        assert!(host.sim.as_ref().is_some_and(|sim| sim.status().playing),
            "Play without a scope makes the bench and reaches it in the same action batch");
        assert_eq!(host.sim_wants.len(), 1, "only the transport wants this run");
        let still_running = |host: &ElecHost, what: &str| {
            if let Some(v) = host.sim.as_ref().and_then(|sim| sim.values()).filter(|v| !v.running && v.t > 0.0) {
                panic!("{what}: the run stopped at {} s while it should play on", v.t);
            }
        };
        // The document's PWM keeps publications distinct; its always-low PA0 keeps LED0 lit.
        until(&mut host, &mut cx, "running values", &|host, _| {
            still_running(host, "running values");
            host.sim.as_ref().and_then(|sim| sim.values()).is_some_and(|v| v.running && v.t >= 5e-3)
        });
        let snap = host.driver.snap().expect("the controller snapshot arrives before running values");
        let unit = snap.design.unit_by_name("ledctl").expect("the plate holds the controller");
        let lit_part = fab_elec_core::CompRef { board: unit.id,
            comp: unit.circuit.comp("lamps[0].d").expect("the fixture has its always-on LED").id };
        let leds = host.sim.as_ref().expect("Play keeps the bench").leds(&snap.design);
        assert!(leds.iter().any(|led| led.part == lit_part && led.i > 1e-3),
            "an LED row goes non-zero with no scope shown: the document's stimulus drives over 1 mA");
        let running_leds = cx.get_global::<ElecLive>().sim.leds.clone();
        let running_glow = cx.get_global::<ElecLive>().sim.glow.clone();
        let running_values = host.sim.as_ref().and_then(|sim| sim.values()).expect("running values arrived").clone();
        until(&mut host, &mut cx, "another running publication", &|host, _| {
            still_running(host, "another running publication");
            host.sim.as_ref().and_then(|sim| sim.values()).is_some_and(|v| !Arc::ptr_eq(v, &running_values))
        });
        assert!(Arc::ptr_eq(&running_leds, &cx.get_global::<ElecLive>().sim.leds),
            "running publications do not replace the stopped LED snapshot");
        // The LED row a Bench reads follows every publication while the run plays.
        let live = &cx.get_global::<ElecLive>().sim;
        assert!(!Arc::ptr_eq(&running_glow, &live.glow), "a running publication refreshes the LEDs' light output");
        let at = live.glow_parts.iter().position(|part| *part == lit_part).expect("the glow row names the always-on LED");
        assert!(live.glow.len() == live.glow_parts.len() && live.glow[at] > 0.0,
            "the always-on LED glows while the run plays: {:?} of {:?}", live.glow, live.glow_parts);

        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::Pause));
        assert!(host.sim.is_some() && host.sim_wants.contains(&TRANSPORT_WANT),
            "Pause keeps the transport's bench and want");
        until(&mut host, &mut cx, "paused LEDs", &|host, cx| {
            host.sim.as_ref().and_then(|sim| sim.values()).is_some_and(|v| !v.running)
                && cx.get_global_ref::<ElecLive>().is_some_and(|live| !Arc::ptr_eq(&live.sim.leds, &running_leds))
        });
        let paused_leds = cx.get_global::<ElecLive>().sim.leds.clone();
        assert!(!paused_leds.is_empty(), "the stopped snapshot contains the controller's LEDs");
        assert!(paused_leds.iter().any(|led| led.part == lit_part && led.i > 1e-3 && led.brightness > 0.0),
            "Pause writes ElecLive.sim.leds at rest and names the same LED as lit with no scope shown");
        let values = host.sim.as_ref().and_then(|sim| sim.values()).expect("paused values arrived").clone();
        for _ in 0..4 { host.event(&mut cx, &Event::Signal); }
        assert!(host.sim.as_ref().and_then(|sim| sim.values()).is_some_and(|v| Arc::ptr_eq(v, &values)),
            "idle frames consume no new values");
        assert!(Arc::ptr_eq(&paused_leds, &cx.get_global::<ElecLive>().sim.leds),
            "the one stopped LED Vec is retained on every unchanged idle frame");
        assert_eq!(cx.get_global::<ElecLive>().sim.status,
            LiveStatus::from(host.sim.as_ref().expect("Pause keeps the bench").status()),
            "views receive the complete host status");

        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::Step(1e-5)));
        until(&mut host, &mut cx, "stepped LEDs", &|host, cx| {
            host.sim.as_ref().and_then(|sim| sim.values()).is_some_and(|v| !v.running && v.t > values.t)
                && cx.get_global_ref::<ElecLive>().is_some_and(|live| !Arc::ptr_eq(&live.sim.leds, &paused_leds))
        });
        assert!(host.sim_wants.contains(&TRANSPORT_WANT), "Step retains the transport want");

        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::SetRate(0.1)));
        assert!(host.sim_wants.contains(&TRANSPORT_WANT), "SetRate owns a run without a scope");
        assert!(cx.get_global::<ElecLive>().sim.parts.is_some(), "the paused instant has live rows before Stop");
        let (lights, stopped_at) = (cx.get_global::<ElecLive>().sim.lights,
            host.sim.as_ref().and_then(|sim| sim.values()).expect("the paused run has values").t);
        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::Stop));
        assert!(host.sim_wants.is_empty(), "Stop without a scope removes the final want");
        assert!(!host.sim.as_ref().expect("the paused bench is retained").status().playing,
            "Stop leaves the bench not playing");
        let live = &cx.get_global::<ElecLive>().sim;
        assert!(live.nets.is_none() && live.segs.is_none() && live.parts.is_none() && !live.playing && !live.status.playing,
            "Stop clears the live rows and play state");
        // Stop takes the whole run off the views (the user's Stop: no glow, stripes, heat or lit
        // LEDs anywhere), moves the lights once so a view drawing LED light draws it off, and the
        // run's own state goes with it.
        assert!(!live.runs() && live.leds.is_empty() && live.co.is_none() && live.t == 0.0 && live.record == (0.0, 0.0),
            "Stop leaves no live state: LEDs {}, device state {}, t {}, record {:?}", live.leds.len(), live.co.is_some(), live.t, live.record);
        assert_eq!(live.lights, lights + 1, "Stop moves the lights counter once");
        assert!(host.sim.as_ref().is_some_and(|sim| sim.values().is_none()), "the stopped bench holds no values");
        for _ in 0..3 {
            host.event(&mut cx, &Event::Signal);
        }
        assert!(!cx.get_global::<ElecLive>().sim.runs() && host.sim.as_ref().is_some_and(|sim| !sim.lowering()),
            "frames after Stop publish nothing and lower nothing: no run until Play");
        // Play after Stop runs the design again from t = 0, slowly enough that its first
        // publication comes long before the stopped instant.
        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::SetRate(1e-3)));
        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::Play));
        until(&mut host, &mut cx, "the run after Stop", &|host, _| host.sim.as_ref().and_then(|sim| sim.values()).is_some());
        let again = host.sim.as_ref().and_then(|sim| sim.values()).expect("the new run publishes").t;
        assert!(again < stopped_at, "Play after Stop starts from 0: the new run is at {again} s, the stopped one was at {stopped_at} s");
        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::Stop));

        // A shown scope remains a want after the transport stops.
        send(&mut host, &mut cx, SimAction::ShowScope { id: 1, sink: SinkSlot::new(Box::new(ScopeSink)), column: 0.0 });
        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::Play));
        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::Stop));
        assert!(host.sim.is_some() && host.sim_wants.contains(&1), "a scope keeps the bench after Stop");
        assert!(!host.sim_wants.contains(&TRANSPORT_WANT), "Stop removes only the transport want");
        send(&mut host, &mut cx, SimAction::HideScope { id: 1 });

        // A run a shown scope started plays on once no scope is on screen (another layout or
        // workspace): the transport holds it, so the device in a 3D view keeps running.
        host.sim_resume = true;
        send(&mut host, &mut cx, SimAction::ShowScope { id: 2, sink: SinkSlot::new(Box::new(ScopeSink)), column: 0.0 });
        assert!(host.sim_wants.contains(&TRANSPORT_WANT) && host.sim.as_ref().is_some_and(|sim| sim.status().playing),
            "a scope's first want plays the run and the transport holds it");
        send(&mut host, &mut cx, SimAction::HideScope { id: 2 });
        assert!(host.sim.as_ref().is_some_and(|sim| sim.status().playing) && host.sim_wants == HashSet::from([TRANSPORT_WANT]),
            "the run plays on with no scope on screen");
        send(&mut host, &mut cx, SimAction::Cmd(SimCmd::Stop));
    }

    #[test]
    fn firmware_compiles_on_commit_newest_wins_and_a_bad_image_never_attaches() {
        use fab_elec_mcu_cosim::FwState;

        const ON: &str = "let led = output(PD6)\nfn setup() { write(led, low) }\n";
        const OFF: &str = "let led = output(PD6)\nfn setup() { write(led, high) }\n";
        const BAD: &str = "let led = output(PD6)\nfn setup( { write(led, low) }\n";
        const BENCH: &str = r#"
bench("firmware", {circuit: "ledavr"}, fn(b, c) {
    b.firmware(c.mcu.u, "led.fw.splash", {})
})
"#;
        // The bench names no take: the run is open and plays until the test stops it, so no wait
        // depends on how far the run gets while the compiles are slow.
        // The fixture's USB power input lowers to its own 5 V source on VBUS.
        let docs = Arc::new(fab_model::Docs::from([
            ("parts/avr/ATMEGA328P_TQFP32.part.splash".into(),
                Arc::from(include_str!("../../elec/fixtures/parts/avr/ATMEGA328P_TQFP32.part.splash"))),
            ("ledavr.ckt.splash".into(), Arc::from(include_str!("../../elec/fixtures/ledavr.ckt.splash"))),
            ("led.bench.splash".into(), Arc::from(BENCH)),
            ("led.fw.splash".into(), Arc::from(ON)),
        ]));
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut host = ElecHost::start(&mut cx, 0, None, docs, Arc::default(),
            Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        // The pool runs every compile except the off text's: the test keeps that job (no pool
        // worker waits on it) and runs it itself later, so its result is superseded on any box.
        let held: Arc<std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>> = Arc::default();
        host.firmware = crate::elec_fw::FwRunner::with_spawn({
            let held = held.clone();
            Arc::new(move |cx: &mut Cx, source: &str, job: crate::elec_fw::FwJob| {
                if source != OFF {
                    return crate::elec_fw::pool_spawn(cx, source, job);
                }
                *held.lock().expect("only the test touches the held job") = Some(job);
                Ok(None)
            })
        });
        let status = |cx: &Cx| cx.get_global_ref::<ElecLive>().and_then(|live| live.sim.firmware.clone());
        let rev = |host: &ElecHost| {
            host.driver.snap().and_then(|snap| snap.docs.as_ref())
                .and_then(|docs| docs.texts.iter().find(|doc| doc.name == "led.fw.splash"))
                .expect("the committed firmware document is present").rev
        };
        let lit = |host: &ElecHost| {
            let (Some(sim), Some(snap)) = (&host.sim, host.driver.snap()) else { return false };
            let Some(unit) = snap.design.unit_by_name("ledavr") else { return false };
            let Some(led) = unit.circuit.comp("lamps[0].d") else { return false };
            let part = fab_elec_core::CompRef { board: unit.id, comp: led.id };
            sim.leds(&snap.design).iter().any(|led| led.part == part && led.i > 1e-3)
        };
        let device_time = |host: &ElecHost| {
            host.sim.as_ref().and_then(|sim| sim.values()).and_then(|values| values.co.as_ref())
                .and_then(|co| co.get::<FwState>()).map(|state| (state.t_reset, state.t))
        };
        // Each wait ends on the run's own progress, never on a clock: a compile result posts to
        // the runner and the playing run publishes. The open run plays on through every wait; a
        // run that ended or stands fails the wait at once.
        let until = |host: &mut ElecHost, cx: &mut Cx, property: &str, done: &dyn Fn(&ElecHost, &Cx) -> bool| loop {
            host.event(cx, &Event::Signal);
            if done(host, cx) { break; }
            if let Some(error) = host.sim.as_ref().and_then(|sim| sim.error()) {
                panic!("{property}: the run ended: {error}; firmware={:?}", status(cx));
            }
            host.assert_plays_on(property);
            std::thread::sleep(Duration::from_millis(1));
        };
        let commit = |host: &mut ElecHost, base_rev, text: &'static str| {
            host.driver.push(Cmd::Docs {
                set: vec![DocSet::Replace { name: "led.fw.splash".into(), base_rev, text: Arc::from(text) }],
                label: "firmware edit".into(), by: By::default(), ticket: None,
            });
        };

        host.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::Play))]));
        assert_eq!(host.sim_wants, HashSet::from([TRANSPORT_WANT]),
            "Play before the first image owns a run with no scope");
        until(&mut host, &mut cx, "the initial firmware drives LED0 above 1 mA", &|host, cx| {
            status(cx).is_some_and(|live| live.running_rev == Some(rev(host)))
                && lit(host) && device_time(host).is_some()
        });
        let first_rev = rev(&host);
        let (first_reset, first_t) = device_time(&host).expect("the nominal run publishes firmware state");
        assert!(lit(&host), "PD6 low sinks more than 1 mA through LED0 without a scope");
        let first_live = status(&cx).expect("the running image has firmware status");
        assert_eq!(first_live.running_rev, Some(first_rev), "the initial image names the committed document revision");
        host.event(&mut cx, &Event::Signal);
        assert!(Arc::ptr_eq(&first_live, &status(&cx).expect("an idle firmware frame keeps status")),
            "unchanged frames retain the firmware status Arc");

        commit(&mut host, first_rev, BAD);
        let bad_rev = first_rev + 1;
        until(&mut host, &mut cx, "a bad commit diagnoses its own revision while the old image runs", &|host, cx| {
            status(cx).is_some_and(|live| live.failed.as_ref().is_some_and(|(rev, _)| *rev == bad_rev))
                && device_time(host).is_some_and(|(_, t)| t > first_t)
        });
        let failed = status(&cx).expect("a rejected image publishes firmware status");
        let (failed_rev, diags) = failed.failed.as_ref().expect("the syntax error produces diagnostics");
        assert_eq!(*failed_rev, rev(&host), "diagnostics name the committed bad revision");
        assert!(!diags.is_empty() && diags.iter().all(|diag| diag.span.as_ref()
            .is_some_and(|span| span.start < span.end && span.end <= BAD.len())),
            "every syntax diagnostic selects a byte span inside the bad firmware text");
        assert_eq!(failed.running_rev, Some(first_rev), "a bad image never replaces the running revision");
        assert_eq!(device_time(&host).map(|(reset, _)| reset), Some(first_reset),
            "a bad image never resets or replaces the attached device");
        assert!(lit(&host), "the old image still lights LED0 after the bad commit");

        // Newest wins, deterministically: the off commit's compile is held while the on commit
        // compiles and attaches, then released; its late result must never attach.
        let off_rev = bad_rev + 1;
        let last_rev = off_rev + 1;
        commit(&mut host, bad_rev, OFF);
        until(&mut host, &mut cx, "the off commit's compile is submitted and kept by the test", &|_, cx| {
            status(cx).is_some_and(|live| live.compiling_rev == Some(off_rev))
        });
        assert!(held.lock().expect("the held job").is_some(), "the off commit's compile job is in the test's hands");
        commit(&mut host, off_rev, ON);
        until(&mut host, &mut cx, "the newer on commit compiles and attaches while off is held", &|host, cx| {
            let Some(live) = status(cx) else { return false };
            live.running_rev == Some(last_rev) && lit(host)
                && device_time(host).is_some_and(|(reset, t)| reset > first_reset && t > reset)
        });
        let (on_reset, _) = device_time(&host).expect("the on image's device publishes its state");
        let superseded = status(&cx).expect("the on image publishes firmware status").superseded;
        // The off compile runs now, on the test thread, and posts its result to the runner.
        let off_job = held.lock().expect("the held job").take().expect("the off compile is still held");
        off_job();
        until(&mut host, &mut cx, "the released off compile comes back and is dropped", &|_, cx| {
            status(cx).is_some_and(|live| live.superseded > superseded)
        });
        let latest = status(&cx).expect("the last image publishes firmware status");
        assert_eq!(rev(&host), last_rev, "both edits commit through the host's revision check");
        assert_eq!(latest.running_rev, Some(last_rev), "a superseded compile never attaches: on keeps running");
        assert_eq!(device_time(&host).map(|(reset, _)| reset), Some(on_reset),
            "the late off result neither resets nor replaces the attached device");
        assert!(latest.failed.is_none() && latest.compiling_rev.is_none(),
            "a good result clears the failure and finishes its compile");
        assert!(lit(&host), "the newest image drives PD6 low and keeps LED0 above 1 mA");

        // The AI's change of the running firmware is built first with the run's own inputs:
        // text that does not compile commits nothing and says where; text that does goes in.
        use fab_elec_host::doc_actions::TextChange;
        let replace = |old: &str, new: &str| TextChange::Replace(vec![(old.to_string(), new.to_string())]);
        let (ok, answer, cues) = ai_text(&mut host, &mut cx, "led.fw.splash", last_rev, replace("fn setup()", "fn setup("), 60);
        assert!(!ok && answer.contains("does not compile") && answer.contains("nothing was committed") && answer.contains("line: 2, col: "),
            "a change that does not compile is refused with where: {answer}");
        assert!(cues.is_empty() && rev(&host) == last_rev, "nothing was committed and nothing cued");
        let (ok, answer, cues) = ai_text(&mut host, &mut cx, "led.fw.splash", last_rev, replace("output(PD6)", "output(PD5)"), 61);
        assert!(ok && answer.contains("compiled: true") && answer.contains(&format!("rev: {}", last_rev + 1)) && answer.contains("effect: @restart"),
            "a change that compiles is committed and the run starts over with it: {answer}");
        assert!(matches!(cues.as_slice(), [cue] if cue.lines == vec![("led.fw.splash".to_string(), 0..1)]), "its cue washes its line: {cues:?}");
        assert_eq!(rev(&host), last_rev + 1, "committed through the host's revision check");
        host.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::Stop))]));
    }

    #[test]
    fn firmware_screen_frames_reach_the_live_view_and_clear_on_removal() {
        const CIRCUIT: &str = r#"
use mod.elec.*
use mod.std.*
let e = mod.elec
let gnd = e.net({name: "GND" kind: @ground})
let vdd = e.net({name: "3V3" kind: @power volts: 3.3V})
let sda = e.net({name: "SDA"})
let scl = e.net({name: "SCL"})
let panel_cs = e.net({name: "PANEL_CS"})
let panel_clock = e.net({name: "PANEL_CLOCK"})
let panel_data = e.bus("PANEL_DATA", 4)
let panel_reset = e.net({name: "PANEL_RESET"})
let expander_int = e.net({name: "EXPANDER_INT"})
let spare = e.bus("SPARE", 7)
let xtal_p = e.net({name: "XTAL_P"})
let xtal_n = e.net({name: "XTAL_N"})
let enable = e.net({name: "ENABLE"})
let boot = e.net({name: "BOOT"})
let mcu = e.part("mcu", {pins: {
    VDD3P3: vdd VDD3P3_RTC: vdd VDD3P3_CPU: vdd VDD_SPI: vdd VDDA: vdd GND: gnd
    XTAL_P: xtal_p XTAL_N: xtal_n CHIP_PU: enable GPIO0: boot
    GPIO15: sda GPIO14: scl GPIO12: panel_cs GPIO11: panel_clock
    GPIO4: panel_data[0] GPIO5: panel_data[1] GPIO6: panel_data[2] GPIO7: panel_data[3]
} nc: [@LNA_IN @GPIO1 @GPIO2 @GPIO3 @GPIO8 @GPIO9 @GPIO10 @GPIO13 @GPIO16 @GPIO17
       @GPIO18 @GPIO19 @GPIO20 @GPIO21 @GPIO26 @GPIO27 @GPIO28 @GPIO29 @GPIO30 @GPIO31 @GPIO32
       @GPIO33 @GPIO34 @GPIO35 @GPIO36 @GPIO37 @GPIO38 @GPIO39 @GPIO40 @GPIO41 @GPIO42
       @GPIO43 @GPIO44 @GPIO45 @GPIO46 @GPIO47 @GPIO48]})
let panel = e.part("panel", {pins: {
    VDD: vdd GND: gnd CSX: panel_cs SCLK: panel_clock RESX: panel_reset
    SIO0: panel_data[0] SIO1: panel_data[1] SIO2: panel_data[2] SIO3: panel_data[3]
}})
let expander = e.part("expander", {pins: {
    VDD: vdd GND: gnd SDA: sda SCL: scl INT: expander_int
    P0: panel_reset P1: spare[0] P2: spare[1] P3: spare[2] P4: spare[3]
    P5: spare[4] P6: spare[5] P7: spare[6]
}})
let pull_sda = e.r(2.2kohm, sda, vdd, {package: "0402"})
let pull_scl = e.r(2.2kohm, scl, vdd, {package: "0402"})
let pull_expander_int = e.r(10kohm, expander_int, vdd, {package: "0402"})
let pull_panel_cs = e.r(10kohm, panel_cs, vdd, {package: "0402"})
let pull_enable = e.r(10kohm, enable, vdd, {package: "0402"})
let pull_boot = e.r(10kohm, boot, vdd, {package: "0402"})
let crystal = e.part(crystal_part("3225"), {value: 40MHz pins: [xtal_p xtal_n gnd]})
let load_p = e.c(12pF, xtal_p, gnd, {package: "0402"})
let load_n = e.c(12pF, xtal_n, gnd, {package: "0402"})
let decouple = e.c(100nF, vdd, gnd, {package: "0402"})
"#;
        const BENCH: &str = r#"
bench("screen", {circuit: "screen" run: {stop: 2s}}, fn(b, c) {
    b.supply(c.net("3V3"), {v: 3.3V})
    b.firmware(c.mcu, "screen.fw.splash", {})
    b.net(c.mcu, 0, {endpoint: "svc" url: "wss://svc.example/v1"})
})
"#;
        const SOURCE: &str = r#"
let screen = display()
let change = after(ms(100), fn() {
    fill_rect(screen, 0, 0, display_w, display_h, rgb(0, 0, 255))
})
fn setup() {
    fill_rect(screen, 0, 0, display_w, display_h, rgb(255, 0, 0))
    start(change)
}
"#;
        let docs = Arc::new(fab_model::Docs::from([
            ("parts/s3/ESP32S3_QFN56.part.splash".into(),
                Arc::from(include_str!("../../elec/fixtures/parts/s3/ESP32S3_QFN56.part.splash"))),
            ("handheld.models.part.splash".into(), Arc::from(include_str!("../../elec/fixtures/handheld.models.part.splash"))),
            ("screen.ckt.splash".into(), Arc::from(CIRCUIT)),
            ("screen.bench.splash".into(), Arc::from(BENCH)),
            ("screen.fw.splash".into(), Arc::from(SOURCE)),
        ]));
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut host = ElecHost::start(&mut cx, 0, None, docs, Arc::default(),
            Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let t = |host: &ElecHost| host.sim.as_ref().and_then(|sim| sim.values()).map_or(0.0, |values| values.t);
        // Each wait ends on the run's own progress (its publications), never on a clock.
        let until = |host: &mut ElecHost, cx: &mut Cx, property: &str, done: &dyn Fn(&ElecHost, &Cx) -> bool| loop {
            host.event(cx, &Event::Signal);
            if let Some(error) = host.sim.as_ref().and_then(|sim| sim.error()) {
                panic!("{property}: the run ended: {error}");
            }
            if done(host, cx) { break; }
            std::thread::sleep(Duration::from_millis(1));
        };
        let send = |host: &mut ElecHost, cx: &mut Cx, cmd: SimCmd| host.event(cx, &Event::Actions(vec![Box::new(SimAction::Cmd(cmd))]));
        let step = |host: &mut ElecHost, cx: &mut Cx, property: &str, dt: f64| {
            let to = t(host) + dt;
            send(host, cx, SimCmd::Step(dt));
            until(host, cx, property, &|host, _| {
                host.sim.as_ref().and_then(|sim| sim.values()).is_some_and(|v| !v.running && v.t >= to - 1e-9)
            });
        };
        // Wait for the whole glass to fill: a partly written red frame is still changing.
        let colour = |cx: &Cx, channel: usize| cx.get_global_ref::<ElecLive>().is_some_and(|live| {
            live.sim.screens.first().is_some_and(|screen| screen.mean[channel] > 1.0 - 1e-6
                && screen.mean.iter().enumerate().all(|(i, value)| i == channel || *value < 0.01))
        });

        // The first step waits for the firmware's first build. The run then advances only in
        // simulated steps, so it stands long before the panel's first frame however slowly this
        // thread runs. A played run could reach its 2 s stop before a slow (cold) thread paused
        // it, and a busy host must not miss the red interval by reading only a later blue frame.
        let fw_runs = |cx: &Cx| cx.get_global_ref::<ElecLive>()
            .and_then(|live| live.sim.firmware.clone()).is_some_and(|fw| fw.running_rev.is_some());
        while !fw_runs(&cx) || t(&host) <= 5e-3 {
            assert!(t(&host) < 0.2, "the panel's firmware runs by 0.2 simulated seconds");
            step(&mut host, &mut cx, "the panel's firmware runs", 5e-3);
        }
        assert!(!colour(&cx, 0) && !colour(&cx, 2), "the run stands before the panel's first red frame: {} s", t(&host));
        // Initialization takes about 0.41 simulated seconds; none of these waits times the CPU.
        while !colour(&cx, 0) {
            assert!(t(&host) < 1.5, "the first red frame reaches ElecLive.sim.screens by 1.5 simulated seconds");
            step(&mut host, &mut cx, "the first red frame reaches ElecLive.sim.screens", 5e-3);
        }
        let snap = host.driver.snap().expect("a published panel frame has a committed design");
        let unit = snap.design.unit_by_name("screen").expect("the design contains the screen board");
        let panel = fab_elec_core::CompRef { board: unit.id,
            comp: unit.circuit.comp("panel").expect("the board contains its panel").id };
        let live = &cx.get_global::<ElecLive>().sim;
        assert_eq!(live.screens.len(), 1, "one panel publishes exactly one LiveScreen");
        let screen = &live.screens[0];
        assert_eq!(screen.comp, panel, "the LiveScreen names the panel's CompRef");
        assert!(screen.on && screen.t > 0.0, "the published panel is on and has a positive simulated frame time");
        assert!(screen.mean[0] > 0.99 && screen.mean[1] < 0.01 && screen.mean[2] < 0.01,
            "setup's published frame is red: {:?}", screen.mean);
        let red_key = live.screens_key;
        let red_t = t(&host);

        step(&mut host, &mut cx, "the unchanged red interval advances", 10e-3);
        assert!(t(&host) > red_t, "the unchanged-frame check advances simulated time");
        assert!(colour(&cx, 0), "the unchanged-frame check stays red before the blue timer fires");
        assert_eq!(cx.get_global::<ElecLive>().sim.screens_key, red_key,
            "an unchanged red frame does not move screens_key while simulated time advances");

        while !colour(&cx, 2) {
            assert!(t(&host) < 1.5, "the changed blue frame reaches ElecLive.sim.screens by 1.5 simulated seconds");
            step(&mut host, &mut cx, "the changed blue frame reaches ElecLive.sim.screens", 5e-3);
        }
        let live = &cx.get_global::<ElecLive>().sim;
        let blue_key = live.screens_key;
        assert!(blue_key > red_key, "the changed blue frame advances screens_key");
        let mean = live.screens[0].mean;
        assert!(mean[2] > 0.99 && mean[0] < 0.01 && mean[1] < 0.01,
            "the timer's published frame is blue: {mean:?}");

        // What the run would reach on the real network is part of its identity: turning it on for
        // the project gives the run a new device from reset, and turning it off another. This run
        // keeps no EEPROM, so `start_with` hands back the image's own maker; the sim host compares
        // makers before identities, and a shared one hid the change (found by a live look). The
        // firmware opens no connection and the server is a reserved `.example` name: nothing dials.
        let reset_at = |host: &ElecHost| host.sim.as_ref().and_then(|sim| sim.values()).and_then(|v| v.co.as_ref())
            .and_then(|co| co.get::<fab_elec_mcu_cosim::FwState>()).map(|state| state.t_reset)
            .expect("the S3 publishes its state");
        let mut net = fab::firmware_net::FirmwareNet::default();
        for on in [true, false] {
            if on { net.turn_on("screen-test", &["svc.example".to_string()], 0) } else { net.turn_off("screen-test") }
            let before = reset_at(&host);
            host.set_network(&mut cx, crate::elec_net::NetContext {
                project: Some("screen-test".into()), net: net.clone(), tokens: Ok(Vec::new()), tokens_rev: 0,
            });
            step(&mut host, &mut cx, "the run after a network switch", 5e-3);
            assert!(reset_at(&host) > before,
                "switching the network {} gives the run a new device from reset: its reset at {} s, before {before} s",
                if on { "on" } else { "off" }, reset_at(&host));
        }

        let base_rev = host.driver.snap().and_then(|snap| snap.docs.as_ref())
            .and_then(|docs| docs.texts.iter().find(|doc| doc.name == "screen.bench.splash"))
            .expect("the running bench has a committed document revision").rev;
        host.driver.push(Cmd::Docs {
            set: vec![DocSet::Replace { name: "screen.bench.splash".into(), base_rev,
                text: Arc::from(BENCH.replace("    b.firmware(c.mcu, \"screen.fw.splash\", {})\n", "")
                    .replace("    b.net(c.mcu, 0, {endpoint: \"svc\" url: \"wss://svc.example/v1\"})\n", "")) }],
            label: "remove panel firmware".into(), by: By::default(), ticket: None,
        });
        until(&mut host, &mut cx, "removing the firmware device clears the live screens", &|_, cx| {
            cx.get_global_ref::<ElecLive>().is_some_and(|live| live.sim.screens.is_empty())
        });
        let live = &cx.get_global::<ElecLive>().sim;
        assert!(live.screens.is_empty(), "removing the firmware device leaves no LiveScreen");
        assert!(live.screens_key > blue_key, "removing the firmware device advances screens_key");
        send(&mut host, &mut cx, SimCmd::Stop);
    }

    /// A chip's EEPROM is kept with the project between runs: a firmware that counts its boots in
    /// it finds the last run's count after a Stop and Play (the run from reset loads the kept
    /// bytes), the bytes go to the project as `<board>.<part>.eeprom` (at once on a Stop), the
    /// Firmware pane says they are kept, and Erase drops them and starts the run again as a new
    /// chip, whose count starts over.
    #[test]
    fn a_chips_eeprom_is_kept_between_runs_and_erase_gives_a_new_chip() {
        use fab_elec_mcu_cosim::FwState;
        use fab_elec_mcu_cosim::FwValue;
        use fab_elec_view::firmware::FirmwareErase;

        // An erased byte reads 255: the first boot counts 0.
        const BOOTS: &str = "let led = output(PD6)\nvar boots: i32 = 0\nfn setup() {\n    boots = (eeprom_read(0) + 1) & 255\n    eeprom_write(0, boots)\n}\n";
        const BENCH: &str = r#"
bench("firmware", {circuit: "ledavr" run: {stop: 1s}}, fn(b, c) {
    b.firmware(c.mcu.u, "boots.fw.splash", {})
})
"#;
        const FILE: &str = "ledavr.mcu.u.eeprom";
        let docs = Arc::new(fab_model::Docs::from([
            ("parts/avr/ATMEGA328P_TQFP32.part.splash".into(),
                Arc::from(include_str!("../../elec/fixtures/parts/avr/ATMEGA328P_TQFP32.part.splash"))),
            ("ledavr.ckt.splash".into(), Arc::from(include_str!("../../elec/fixtures/ledavr.ckt.splash"))),
            ("boots.bench.splash".into(), Arc::from(BENCH)),
            ("boots.fw.splash".into(), Arc::from(BOOTS)),
        ]));
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut host = ElecHost::start(&mut cx, 0, None, docs, Arc::default(),
            Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        host.set_memory(0, Arc::default());
        // The device's boot count and EEPROM byte 0 as the nominal run publishes them, 5 ms after
        // its reset: the count is stored by then (an EEPROM write commits about 3.3 ms after it
        // starts).
        let stored = |host: &ElecHost| -> Option<(i32, u8)> {
            let values = host.sim.as_ref()?.values()?;
            let state = values.co.as_ref()?.get::<FwState>()?;
            if state.t - state.t_reset < 5e-3 {
                return None;
            }
            let at = state.debug.as_ref()?.vars.iter().position(|var| var.name == "boots")?;
            let FwValue::I32(boots) = state.vars.get(at)? else { return None };
            Some((*boots, state.eeprom.as_ref()?[0]))
        };
        let kept = |cx: &Cx| cx.get_global_ref::<ElecLive>().and_then(|live| live.sim.firmware.clone()).and_then(|fw| fw.eeprom);
        // Each wait ends on the run's own progress, never on a clock: the bench stops at 1 simulated
        // second, long after a boot stores its count, so a wait the run reaches its stop in failed.
        let until = |host: &mut ElecHost, cx: &mut Cx, property: &str, done: &mut dyn FnMut(&mut ElecHost, &Cx) -> bool| loop {
            host.event(cx, &Event::Signal);
            if done(host, cx) { break; }
            if let Some(error) = host.sim.as_ref().and_then(|sim| sim.error()) {
                panic!("{property}: the run ended: {error}");
            }
            let t = host.sim.as_ref().and_then(|sim| sim.values()).map_or(0.0, |values| values.t);
            assert!(t < 1.0, "{property}: not before the bench's 1 s stop (the run is at {t} s)");
            std::thread::sleep(Duration::from_millis(1));
        };

        host.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::Play))]));
        until(&mut host, &mut cx, "a new chip's first boot stores its count", &mut |host, _| stored(host).is_some()
            || { host.assert_plays_on("a new chip's first boot stores its count"); false });
        assert_eq!(stored(&host), Some((0, 0)), "a new chip's first boot counts 0");
        host.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::Stop))]));
        let mut sent = None;
        until(&mut host, &mut cx, "a Stop sends the run's EEPROM to the project", &mut |host, _| {
            sent = sent.take().or_else(|| host.take_memory());
            sent.is_some()
        });
        let (bed, memory) = sent.take().expect("the memories went");
        assert_eq!(bed, 0, "the memories are the bed's");
        assert_eq!(memory.keys().collect::<Vec<_>>(), [FILE], "one file, named by the board and the part");
        assert!(memory[FILE].len() == 1024 && memory[FILE][0] == 0 && memory[FILE][1..].iter().all(|&b| b == 0xFF),
            "the file holds the chip's whole EEPROM as the run left it");
        assert_eq!(kept(&cx), Some(1024), "the Firmware pane says the EEPROM is kept");

        host.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::Play))]));
        until(&mut host, &mut cx, "the run from reset loads the kept bytes and counts on", &mut |host, _| stored(host).is_some()
            || { host.assert_plays_on("the run from reset loads the kept bytes and counts on"); false });
        assert_eq!(stored(&host), Some((1, 1)), "the second boot read the first one's count from the kept EEPROM");

        host.event(&mut cx, &Event::Actions(vec![Box::new(FirmwareErase("mcu.u".into()))]));
        assert_eq!(host.take_memory().map(|(_, memory)| memory.contains_key(FILE)), Some(false), "Erase drops the kept bytes from the project");
        assert_eq!(kept(&cx), None, "the Firmware pane no longer says the EEPROM is kept");
        until(&mut host, &mut cx, "the erased chip boots as a new one", &mut |host, _| stored(host).is_some()
            || { host.assert_plays_on("the erased chip boots as a new one"); false });
        assert_eq!(stored(&host), Some((0, 0)), "after Erase the run starts again as a new chip and counts from 0");
        host.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::Stop))]));
    }

    /// The nominal device's events reach the host's store: every statement begun, in program
    /// order inside its handler's Enter/Exit, beside the image's own watch frames. A UI that does
    /// not drain fills the feed: the run names events as its limit, the device holds, and one
    /// drain delivers everything with nothing lost (consecutive watch sequence numbers, a handler
    /// run on every period with no gap, the same statements in every run).
    #[test]
    fn firmware_events_reach_the_store_in_order_and_a_full_feed_holds_the_device() {
        use fab_elec_mcu_cosim::{FwFrame, FwState};
        use fab_elec_mcu_cosim::watch;
        use fab_elec_simhost::Limit;

        // The AVR runtime serves timers on its 128 µs Timer0 overflow, so a run on every period
        // needs a longer one: runs then come 384 or 512 µs apart, and a lost run leaves 896 µs.
        const COUNT: &str = "var n: i32 = 0\nvar m: i32 = 0\nlet tick = every(us(500), fn() {\n    n = n + 1\n    m = m ^ n\n})\n";
        const PERIOD: f64 = 500e-6;
        const BENCH: &str = r#"
bench("firmware", {circuit: "ledavr" run: {stop: 5s}}, fn(b, c) {
    b.firmware(c.mcu.u, "led.fw.splash", {})
})
"#;
        let docs = Arc::new(fab_model::Docs::from([
            ("parts/avr/ATMEGA328P_TQFP32.part.splash".into(),
                Arc::from(include_str!("../../elec/fixtures/parts/avr/ATMEGA328P_TQFP32.part.splash"))),
            ("ledavr.ckt.splash".into(), Arc::from(include_str!("../../elec/fixtures/ledavr.ckt.splash"))),
            ("led.bench.splash".into(), Arc::from(BENCH)),
            ("led.fw.splash".into(), Arc::from(COUNT)),
        ]));
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut host = ElecHost::start(&mut cx, 0, None, docs, Arc::default(),
            Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        host.firmware.statements = true;
        let state = |host: &ElecHost| -> Option<FwState> {
            host.sim.as_ref().and_then(|sim| sim.values()).and_then(|values| values.co.as_ref())
                .and_then(|co| co.get::<FwState>()).cloned()
        };
        let failed = |cx: &Cx| cx.get_global_ref::<ElecLive>().and_then(|live| live.sim.firmware.clone())
            .and_then(|live| live.failed.clone());
        let limited_by = |host: &ElecHost| host.sim.as_ref().expect("the bench runs").status().limited_by;
        // A run that ended stops publishing: a wait that sees it fails at once with the worker's error.
        // Every wait below ends on the run's own progress, never on a clock: a compile result, a
        // publication, and the feed's 4096 batches filling while no frame drains. The device
        // commits at least every 4000 ticks (250 µs), so each handler run sends a batch of its
        // own: 4096 runs, 2.05 s of the bench's 5 s, fill the feed at the latest.
        host.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::SetRate(f64::INFINITY))),
            Box::new(SimAction::Cmd(SimCmd::Play))]));
        // The reader registers when the image's log appears, before its device attaches, so it
        // reads from the first event. The run publishes before the image attaches, settled
        // (nothing to do yet): wait for the attached device's own state, whose publication is the
        // one the status reads below, since no frame takes newer values from here.
        let mut reader = None;
        let debug = loop {
            host.event(&mut cx, &Event::Signal);
            assert_eq!(failed(&cx), None, "the counting firmware compiles");
            if reader.is_none() {
                reader = host.sim.as_mut().and_then(|sim| sim.events::<FwFrame>()).map(|store| store.register());
            }
            if let Some(debug) = state(&host).and_then(|state| state.debug).filter(|_| reader.is_some()) { break debug; }
            host.assert_plays_on("the image attaches and its device publishes its table");
            std::thread::sleep(Duration::from_millis(1));
        };
        let reader = reader.expect("the image's log exists");
        assert!(host.sim.as_ref().and_then(|sim| sim.values()).is_some_and(|values| values.running && !values.steady),
            "a running device keeps the run from settling");
        // No UI frames from here: the device fills the feed and holds.
        while limited_by(&host) != Some(Limit::Events) {
            host.assert_plays_on("the device fills the feed while no frame drains it");
            std::thread::sleep(Duration::from_millis(1));
        }
        // One frame takes every batch the full feed holds, each a handler run's own (at least one
        // event), without waiting. Whether the device has filled it again by the time the status
        // is read is the box's speed; the host's own test holds the limit's end.
        let next = |host: &mut ElecHost| host.sim.as_mut().and_then(|sim| sim.events::<FwFrame>()).map_or(0, |store| store.next());
        let before = next(&mut host);
        host.event(&mut cx, &Event::Signal);
        let took = next(&mut host).saturating_sub(before);
        assert!(took >= fab_elec_simhost::events::BATCHES as u64, "one frame drains the full feed: {took} events");
        let rev = host.driver.snap().and_then(|snap| snap.docs.as_ref())
            .and_then(|docs| docs.texts.iter().find(|doc| doc.name == "led.fw.splash")).map(|doc| doc.rev);
        assert_eq!(Some(debug.source_rev), rev, "the device's table names the committed firmware revision");

        // A statement mark is an effect boundary, and a handler's state scalars are stored back at
        // its end: statements with no effect of their own begin where the next effect does (here
        // both at the store-back). A statement event names every statement beginning at its
        // address, in table order.
        let lines = |pc: u32| -> Vec<Option<u32>> {
            let at: Vec<_> = debug.stmts.iter().filter(|stmt| stmt.addr == Some(pc)).map(|stmt| Some(stmt.line)).collect();
            if at.is_empty() { vec![None] } else { at }
        };
        let source_line = |text: &str| COUNT.lines().position(|l| l.contains(text)).map(|n| n as u32 + 1);
        let expected = [source_line("n = n + 1"), source_line("m = m ^ n")];
        let store = host.sim.as_mut().and_then(|sim| sim.events::<FwFrame>()).expect("the log holds firmware frames");
        let events: Vec<_> = store.read(reader).cloned().collect();
        assert!(events.windows(2).all(|w| w[0].t <= w[1].t), "events arrive in time order");
        let (mut runs, mut seq, mut entered) = (0usize, None::<u8>, None::<f64>);
        let mut inside: Option<Vec<Option<u32>>> = None;
        // A failed run names its place in the read: its index, time and the events around it.
        let around = |i: usize| format!("event {i} of {}: {:?}", events.len(),
            events[i.saturating_sub(8)..(i + 3).min(events.len())].iter().map(|e| (e.t, &e.frame)).collect::<Vec<_>>());
        for (i, event) in events.iter().enumerate() {
            match &event.frame {
                FwFrame::Image(frame) => {
                    assert_eq!(event.source, fab_elec_simhost::events::EventSource::Image, "watch frames are the image's");
                    if let Some(last) = seq {
                        assert_eq!(frame.seq, last.wrapping_add(1), "no watch frame is lost: {frame:?}");
                    }
                    seq = Some(frame.seq);
                    assert!(!matches!(frame.event, watch::Event::Lost { .. }), "the image loses no watch record");
                }
                FwFrame::Enter { .. } => {
                    assert_eq!(event.source, fab_elec_simhost::events::EventSource::Trace, "entries are the trace's");
                    assert!(inside.is_none(), "handlers do not nest");
                    if let Some(last) = entered {
                        assert!(event.t - last < 1.5 * PERIOD, "a run on every period, no gap: {} s after the last", event.t - last);
                    }
                    entered = Some(event.t);
                    inside = Some(Vec::new());
                }
                FwFrame::Statement { pc } => {
                    if let Some(run) = inside.as_mut() { run.extend(lines(*pc)); }
                }
                FwFrame::Exit { .. } => {
                    if let Some(run) = inside.take() {
                        assert_eq!(run, expected, "every run begins the handler's two statements, in order: run {runs}, {}; statements {:?}", around(i),
                            debug.stmts.iter().map(|s| (s.line, s.addr)).collect::<Vec<_>>());
                        runs += 1;
                    }
                }
                FwFrame::ImageBad(bad) => panic!("the image's stream decodes: {bad:?}"),
                FwFrame::Note(_) => {}
            }
        }
        assert!(runs > 1000, "the read covers many handler runs: {runs}");
        host.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::Stop))]));
    }

    /// A press from a view reaches the firmware through the board, with no document edit: the
    /// button's press source closes its switch, the firmware reads PD2 low and sinks LED0, and the
    /// release lets PD2 rise and LED0 go dark again. The board's first run waits for its firmware's
    /// first build, so it runs the firmware from t = 0 and nothing restarts it. The bench names no
    /// take: the open run is there for every step however long a loaded box takes to pause it.
    #[test]
    fn a_live_button_press_reaches_the_firmware_through_the_board() {
        use fab_elec_mcu_cosim::FwState;
        use fab_elec_simhost::host::MIN_PRESS;
        const FOLLOW: &str = "let button = input(PD2, pull_up)\nlet led = output(PD6)\nfn setup() { write(led, high) }\n\
            let follow = every(ms(1), fn() { write(led, if read(button) == low { low } else { high }) })\n";
        const BENCH: &str = r#"
bench("press", {circuit: "ledavr"}, fn(b, c) {
    b.firmware(c.mcu.u, "follow.fw.splash", {})
})
"#;
        let docs = Arc::new(fab_model::Docs::from([
            ("parts/avr/ATMEGA328P_TQFP32.part.splash".into(),
                Arc::from(include_str!("../../elec/fixtures/parts/avr/ATMEGA328P_TQFP32.part.splash"))),
            ("ledavr.ckt.splash".into(), Arc::from(include_str!("../../elec/fixtures/ledavr.ckt.splash"))),
            ("press.bench.splash".into(), Arc::from(BENCH)),
            ("follow.fw.splash".into(), Arc::from(FOLLOW)),
        ]));
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut host = ElecHost::start(&mut cx, 0, None, docs, Arc::default(),
            Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let lit = |host: &ElecHost| {
            let (Some(sim), Some(snap)) = (&host.sim, host.driver.snap()) else { return false };
            let Some(unit) = snap.design.unit_by_name("ledavr") else { return false };
            let Some(led) = unit.circuit.comp("lamps[0].d") else { return false };
            let part = fab_elec_core::CompRef { board: unit.id, comp: led.id };
            sim.leds(&snap.design).iter().any(|led| led.part == part && led.i > 1e-3)
        };
        let t = |host: &ElecHost| host.sim.as_ref().and_then(|sim| sim.values()).map_or(0.0, |values| values.t);
        // Each wait ends on the run's own progress (its publications), never on a clock.
        let until = |host: &mut ElecHost, cx: &mut Cx, property: &str, done: &dyn Fn(&ElecHost, &Cx) -> bool| loop {
            host.event(cx, &Event::Signal);
            if done(host, cx) { break; }
            if let Some(error) = host.sim.as_ref().and_then(|sim| sim.error()) {
                panic!("{property}: the run ended: {error}");
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let send = |host: &mut ElecHost, cx: &mut Cx, cmd: SimCmd| host.event(cx, &Event::Actions(vec![Box::new(SimAction::Cmd(cmd))]));

        send(&mut host, &mut cx, SimCmd::Play);
        until(&mut host, &mut cx, "the host is made", &|host, _| host.sim.is_some());
        until(&mut host, &mut cx, "the image runs for 5 ms with the button released", &|host, cx| {
            cx.get_global_ref::<ElecLive>().and_then(|live| live.sim.firmware.clone()).is_some_and(|fw| fw.running_rev.is_some())
                && t(host) > 5e-3
                || { host.assert_plays_on("the image runs for 5 ms with the button released"); false }
        });
        assert!(!lit(&host), "released: PD2 reads high, so PD6 stays high and LED0 dark");
        let sim = host.sim.as_ref().expect("the host is made");
        let reset = sim.values().and_then(|v| v.co.as_ref()).and_then(|co| co.get::<FwState>()).map(|state| state.t_reset);
        assert_eq!(reset, Some(0.0), "the first run waited for the first build: the firmware runs from t = 0");
        assert!(sim.restart_pending().is_none() && sim.content().is_some_and(|c| c.edit.is_none()), "nothing restarted the first run: it is named by no edit, and no restart waits");
        let buttons = cx.get_global::<ElecLive>().sim.index.momentary().to_vec();
        let [button] = buttons.as_slice() else { panic!("the running lowering offers ledavr's one button: {buttons:?}") };

        // The run pauses, so the host's `t` is the worker's: each press lands at that instant, and
        // each check reads the run where a `Step` ends, at a simulated time the test names. A
        // playing run is read only through its newest publication, which a busy box can leave a
        // tap's whole hold behind.
        let stands = |host: &ElecHost, at: f64| host.sim.as_ref().and_then(|sim| sim.values()).is_some_and(|v| !v.running && v.t >= at - 1e-9);
        send(&mut host, &mut cx, SimCmd::Pause);
        until(&mut host, &mut cx, "the run stands", &|host, _| stands(host, 0.0));
        let step = |host: &mut ElecHost, cx: &mut Cx, property: &str, dt: f64| {
            let to = t(host) + dt;
            send(host, cx, SimCmd::Step(dt));
            until(host, cx, property, &|host, _| stands(host, to));
        };

        // held: lit within the firmware's millisecond poll; released: dark within the next, once
        // the press has lasted MIN_PRESS
        send(&mut host, &mut cx, SimCmd::press(*button, true));
        step(&mut host, &mut cx, "pressed: 5 ms of simulated time", 5e-3);
        assert!(lit(&host), "pressed: the firmware reads PD2 low within a millisecond poll and sinks LED0");
        send(&mut host, &mut cx, SimCmd::press(*button, false));
        step(&mut host, &mut cx, "released: the press's MIN_PRESS and 5 ms", MIN_PRESS);
        assert!(!lit(&host), "released: PD2 rises on its pull-up and the firmware lets LED0 go dark");

        // A tap (the release in the same frame as the press) still holds the button for
        // `MIN_PRESS` of simulated time, longer than a firmware's poll, then lets it go.
        send(&mut host, &mut cx, SimCmd::press(*button, true));
        send(&mut host, &mut cx, SimCmd::press(*button, false));
        step(&mut host, &mut cx, "tapped: 5 ms into the hold", 5e-3);
        assert!(lit(&host), "tapped: the firmware sees a tap held for MIN_PRESS of simulated time");
        step(&mut host, &mut cx, "tapped: 5 ms after the hold", MIN_PRESS);
        assert!(!lit(&host), "tapped: the tap's release follows once its press has lasted MIN_PRESS");
        send(&mut host, &mut cx, SimCmd::Stop);
    }

    /// The bridge's one gated call reaches the plate (EMECH's bridge): a script reading the
    /// board builds from the host's inputs, a moved board input gives the plate new content, a move
    /// the case does not read sets no env, and switching documents keeps the host's inputs.
    #[test]
    fn a_moved_board_input_gives_the_plate_new_content() {
        let mut design = ledctl();
        let name = design.units[0].name.clone();
        let inputs = |d: &Design| {
            let unit = &d.units[0];
            let board = unit.board.as_deref().expect("the fixture has a board");
            board_inputs(&unit.name, board, &unit.circuit, &board.drills())
        };
        let mut case = CaseInputs::default();
        assert!(case.update(inputs(&design)), "a new board sets the env");
        let script = format!("{}let pcb = board(\"{name}\")\nlet a = m.box({{size: [10mm 10mm pcb.thickness]}})\nobject(a)\n", fab_model::program::EMPTY);
        let project = "use mod.fab.*\nscript(\"t.cad.splash\")\nplace(\"t\", object: \"a\", at: [150mm 150mm], name: \"Part\")\n";
        let load = || fab_model::FabModel::load("t", project, [("t.cad.splash".to_string(), script.clone())].into()).expect("loads");
        let mut session = fab_ai::Session::new(fab_plate::machine::Machine::dual_nozzle_350(), std::env::temp_dir(), fab_model::Modelling::Exact);
        session.model = load();
        session.path = None;
        session.model.set_env(case.env());
        let before = session.rebuild().expect("a script reading the board builds from the host's inputs").content;

        let board = design.units[0].board.as_ref().expect("the fixture has a board");
        let (hole, via) = (board.holes[0].id, board.vias[0].id);
        let unit = design.units[0].id;
        design.apply(&DesignOp::Board { unit, op: BoardOp::Move { item: via, by: P::mm(0.5, 0.0) } }, false).expect("the via moves");
        assert!(!case.update(inputs(&design)), "a via the case does not read sets no env");
        design.apply(&DesignOp::Board { unit, op: BoardOp::Move { item: hole, by: P::mm(-1.0, 0.0) } }, false).expect("the mounting hole moves");
        assert!(case.update(inputs(&design)), "a moved mounting hole moves the board input");
        session.model.set_env(case.env());
        let after = session.rebuild().expect("the case rebuilds").content;
        assert_ne!(before, after, "a moved board input gives the plate new content");

        let env = session.model.env().clone();
        session.replace_model(load(), None).expect("a document switch keeps the host's inputs, so the board still resolves");
        assert!(session.model.env().same(&env), "the incoming document takes the session's env");
    }

    /// The plate scene is the live design's (11-15, a drag on the board): a part dragged in a
    /// preview moves its body in the 3D view with the preview, not at the drop, and a cancelled
    /// preview puts it back where the committed design has it.
    #[test]
    fn the_plate_scene_follows_a_live_preview() {
        use fab_elec_core::{CompRef, Sel};
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let design = ledctl();
        let unit = design.units[0].id;
        let placed = &design.units[0].board.as_ref().expect("the fixture has a board").placed[0];
        let (item, comp) = (placed.id, placed.comp);
        let mut host = ElecHost::start(&mut cx, 0, None, ledctl_plate(), Arc::default(), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let next_scene = |host: &mut ElecHost, cx: &mut Cx, what: &str| {
            let deadline = Instant::now() + HANG_GUARD;
            loop {
                host.event(cx, &Event::Signal);
                if let Some(scene) = host.take_scene() {
                    return scene;
                }
                assert!(Instant::now() < deadline, "{what}: no plate scene came");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let body_at = |scene: &ElecScene| {
            let sel = Sel::Comp(CompRef { board: unit, comp });
            scene.boards[0].bodies.iter().find(|body| body.sel == sel).expect("the dragged part has a body").pose.t
        };
        let sel = Sel::Comp(CompRef { board: unit, comp });
        let loaded = next_scene(&mut host, &mut cx, "loaded");
        let deadline = Instant::now() + HANG_GUARD;
        while host.driver.snap().is_none() {
            host.event(&mut cx, &Event::Signal);
            assert!(Instant::now() < deadline, "the loaded design's snapshot never came");
            std::thread::sleep(Duration::from_millis(2));
        }
        host.act(&mut cx, ViewAction::Preview {
            tag: fab_elec_view::snapshot::next_tag(), place: vec![], notes: vec![],
            ops: vec![DesignOp::Board { unit, op: BoardOp::Move { item, by: P::mm(2.0, 0.0) } }],
            label: "drag".into(),
        });
        assert!(host.previewing(), "a view's preview action starts the edit's motion");
        // A drag's body poses come with its gesture, before the engine's sample: the 3D view
        // moves the dragged body on every pointer move (EBOARD 11-16: the body froze mid-drag).
        let live = host.take_poses().expect("a drag's gesture poses its bodies at once");
        assert_eq!(live.len(), 1, "the gesture poses only the dragged part's body");
        let pose_of = |poses: &[(Sel, Xform3)]| poses.iter().find(|(s, _)| *s == sel).map(|(_, pose)| *pose);
        let posed = pose_of(&live).expect("the gesture poses have the dragged part's body").t;
        let moved = [0, 1, 2].map(|axis| posed[axis] - body_at(&loaded)[axis]);
        assert_eq!(moved, [fab_elec_core::mm(2.0), 0, 0], "the preview's live poses have the part's body 2 mm along");
        let dragged = next_scene(&mut host, &mut cx, "preview");
        let moved = [0, 1, 2].map(|axis| body_at(&dragged)[axis] - body_at(&loaded)[axis]);
        assert_eq!(moved, [fab_elec_core::mm(2.0), 0, 0], "the preview's scene has the part's body 2 mm along");
        assert!(live.iter().all(|(s, pose)| dragged.boards.iter().flat_map(|board| &board.bodies).any(|body| body.sel == *s && body.pose == *pose)),
            "the gesture poses are exactly the dragged scene's body poses");
        host.act(&mut cx, ViewAction::CancelPreview);
        let back = host.take_poses().expect("a cancelled drag poses its bodies back at once");
        assert_eq!(pose_of(&back).map(|pose| pose.t), Some(body_at(&loaded)), "a cancelled drag's poses are the committed ones again");
        let cancelled = next_scene(&mut host, &mut cx, "cancel");
        assert!(!host.previewing(), "the cancelled preview's snapshot ends the motion");
        assert_eq!((body_at(&cancelled), cancelled.hash), (body_at(&loaded), loaded.hash), "a cancelled preview's scene is the committed one again");

        // A drop while the bed is changing is refused under its tag, the one answer a pane waits
        // on (Fable H3, EBOARD 11-16: it was cancelled with no answer), and its bodies go back.
        let tag = fab_elec_view::snapshot::next_tag();
        host.act(&mut cx, ViewAction::Preview {
            tag, place: vec![], notes: vec![], ops: vec![DesignOp::Board { unit, op: BoardOp::Move { item, by: P::mm(2.0, 0.0) } }], label: "drag".into(),
        });
        let _ = host.take_poses();
        let undo = host.undo_step();
        host.set_settled(false);
        host.act(&mut cx, ViewAction::CommitPreview);
        let back = host.take_poses().expect("a refused drop poses its bodies back at once");
        assert_eq!(pose_of(&back).map(|pose| pose.t), Some(body_at(&loaded)), "a refused drop's poses are the committed ones again");
        let deadline = Instant::now() + HANG_GUARD;
        while !host.driver.snap().and_then(|snap| snap.last_refusal.as_ref()).is_some_and(|refusal| refusal.sample == Some(tag)) {
            host.event(&mut cx, &Event::Signal);
            assert!(Instant::now() < deadline, "the drop on a changing bed got no refusal under its tag");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!host.previewing(), "the refused drop ends the motion");
        assert_eq!(host.undo_step(), undo, "the refused drop commits nothing");
        host.set_settled(true);
    }

    /// A plate without electronics has no board, after a plate with one too (user, 11-19: "if i
    /// load a non-electronics thing in fab there still is a rando circuit board present please
    /// remove that"). The host loaded the stock controller for a plate without electronics
    /// documents, and the 3D views drew its board on that plate.
    #[test]
    fn a_plate_without_electronics_has_no_board_after_one_with() {
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let until = |host: &mut ElecHost, cx: &mut Cx, what: &str, done: &mut dyn FnMut(&mut ElecHost) -> bool| {
            let deadline = Instant::now() + HANG_GUARD;
            loop {
                host.event(cx, &Event::Signal);
                if done(host) {
                    return;
                }
                assert!(Instant::now() < deadline, "{what}: the host never got there");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let next_scene = |host: &mut ElecHost, cx: &mut Cx, what: &str| {
            let mut scene = None;
            until(host, cx, what, &mut |host| { scene = host.take_scene(); scene.is_some() });
            scene.expect("the scene waited for")
        };
        let mut host = ElecHost::start(&mut cx, 1, None, ledctl_plate(), Arc::default(), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        assert_eq!(next_scene(&mut host, &mut cx, "the controller's plate").boards.len(), 1, "precondition: the controller's plate shows its board");
        host.reload(&mut cx, 2, None, Arc::default(), Arc::default());
        let plain = next_scene(&mut host, &mut cx, "the plain plate after the controller's");
        assert!(plain.boards.is_empty(), "the plain plate's scene holds no board, it holds {}", plain.boards.len());
        until(&mut host, &mut cx, "the plain plate's snapshot", &mut |host| host.design().is_some());
        let units = host.design().expect("the plain plate's design").units.len();
        assert_eq!(units, 0, "the plain plate's design has no unit for a board pane or a list to show");

        crate::chat::register_elec_actions();
        let mut plate = fab_ai::Session::new(fab_plate::machine::Machine::dual_nozzle_350(), std::env::temp_dir(), fab_model::Modelling::Exact);
        let mut fresh = ElecHost::start(&mut cx, 3, None, plate.model.docs().clone(), Arc::default(), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        assert!(next_scene(&mut fresh, &mut cx, "a plain plate first").boards.is_empty(), "a plain plate opened first shows no board either");
        idle(&mut fresh, &mut cx, "the empty plate opens");

        let unpublished = |host: &ElecHost| {
            let snap = host.driver.snap().expect("the engine has published its plate");
            snap.docs.is_none() && snap.catalog.is_none() && snap.source_map.is_none() && snap.benches.is_empty()
        };
        assert!(unpublished(&fresh) && fresh.undo_step().is_none() && fresh.take_docs().is_none() && !plate.modified(),
            "opening the empty plate publishes no project documents or catalog and leaves it clean");
        let allowed_empty = ["elec.req.list", "elec.req.add", "elec.req.wish", "elec.step.list", "elec.step.propose",
            "elec.doc.list", "elec.doc.read", "elec.design.read"];
        let needs_docs = ["elec.check.list", fab_ai::ELEC_TEXT_TOOL];
        let notes = fab_model::Docs::from([("notes.txt".into(), "notes".into())]);
        for docs in [plate.model.docs().as_ref(), &notes] {
            for name in allowed_empty {
                assert_eq!(crate::App::check_elec_plate(docs, name), Ok(()), "{name} can start on a plate without electronics");
            }
            for name in needs_docs {
                assert_eq!(crate::App::check_elec_plate(docs, name),
                    Err("This plate has no electronics: it has no electronics documents."), "{name} keeps the empty plate's refusal, including when there are unrelated files");
            }
        }
        let call = |host: &mut ElecHost, cx: &mut Cx, name, args, id| {
            host.run_action(cx, name, args, By::Ai { turn: 1, call: id }, Some(id));
            idle(host, cx, name);
            let replies = host.take_answers();
            let [(answered, ok, text)] = replies.as_slice() else { panic!("{name} answers once: {replies:?}") };
            assert!(*answered == id && *ok, "{name} answers the caller successfully: {text}");
            makepad_script::syntax::parse_value(text).expect("the reply is a Splash object")
        };
        let empty_design = |host: &mut ElecHost, cx: &mut Cx, id| {
            let design = call(host, cx, "elec.design.read", vec![], id);
            assert!(design.field("units").unwrap().value.items().unwrap().is_empty(), "a design without a circuit must list zero units");
            assert_eq!(design.field("stage").and_then(|f| f.value.ident()), Some("requirements"),
                "an empty or brief-only plate must offer requirements to the AI as well as the strip");
        };
        empty_design(&mut fresh, &mut cx, 12);
        let requirements = call(&mut fresh, &mut cx, "elec.req.list", vec![], 1);
        assert_eq!(requirements.field("documents").unwrap().value.number(), Some(0.), "the empty plate lists zero requirements documents");
        for (name, field, id) in [("elec.step.list", "proposals", 2), ("elec.doc.list", "docs", 3)] {
            let list = call(&mut fresh, &mut cx, name, vec![], id);
            assert!(list.field(field).unwrap().value.items().unwrap().is_empty(), "{name} returns an empty list on the empty plate");
        }

        let land = |host: &mut ElecHost, plate: &mut fab_ai::Session| {
            let write = host.take_docs().expect("the commit sends its document changes to the model");
            let (docs, _) = merge_files(plate.model.docs(), plate.model.elec_assets(), &write.bases, &write.docs, &write.assets)
                .expect("the write applies to the model's current files");
            plate.model.set_docs(Arc::new(docs));
            host.docs_landed(host.bed(), &write.docs);
        };
        let doc = "device.req.splash";
        let wish = call(&mut fresh, &mut cx, "elec.req.wish", vec![("words".into(), "warm light".into())], 4);
        let rev = wish.field("rev").expect("Wish answers with its revision").value.number().unwrap() as u64;
        let wish_step = fresh.undo_step().expect("creating the first document adds an undo step");
        land(&mut fresh, &mut plate);
        assert!(plate.modified() && plate.model.docs().keys().map(String::as_str).eq([doc]),
            "the model receives only device.req.splash as the first file");
        let list = call(&mut fresh, &mut cx, "elec.req.list", vec![], 5);
        let wishes = list.field("wishes").unwrap().value.items().unwrap();
        assert!(wishes.len() == 1 && wishes[0].field("doc").unwrap().value.string() == Some(doc)
            && wishes[0].field("words").unwrap().value.string() == Some("warm light"), "the first wish is listed in its new document");
        let replace = fab_elec_host::doc_actions::TextChange::Replace(vec![("warm light".into(), "soft light".into())]);
        let (ok, answer, _) = ai_text(&mut fresh, &mut cx, doc, rev, replace, 6);
        assert!(ok, "fab.elec_text can replace the wish at the revision returned by its create: {answer}");
        fresh.undo(&mut cx);
        idle(&mut fresh, &mut cx, "undo the text replacement");
        assert_eq!(fresh.undo_step(), Some(wish_step), "undoing the replacement returns to the single Wish step");
        fresh.undo(&mut cx);
        idle(&mut fresh, &mut cx, "undo the first wish");
        land(&mut fresh, &mut plate);
        assert!(unpublished(&fresh) && fresh.undo_step().is_none() && fresh.redo_step() == Some(wish_step)
            && plate.model.docs().is_empty() && !plate.modified(), "one undo removes the first file and its catalog, keeps Redo, and restores a clean plate");

        let first = "  A warm desk light.  ";
        let second = "  A \"warm\" light\nfor the bench.  ";
        let save = |host: &mut ElecHost, cx: &mut Cx, words: &str| {
            host.run_action(cx, "elec.req.brief", vec![("words".into(), words.into())], By::Person, None);
            idle(host, cx, "the person's brief is saved");
        };
        assert_eq!(fresh.has_docs(), Some(false), "the live snapshot must distinguish an empty plate from one still loading");
        save(&mut fresh, &mut cx, first);
        assert_eq!(fresh.has_docs(), Some(true), "the live gate must see the first brief before the model worker lands its write");
        let page = call(&mut fresh, &mut cx, "elec.doc.read", vec![("doc".into(), doc.into())], 13);
        assert_eq!(page.field("text").unwrap().value.string(), Some(format!("1\tbrief(\"{first}\")\n").as_str()), "the document reader must return the saved brief before the write lands");
        empty_design(&mut fresh, &mut cx, 14);
        land(&mut fresh, &mut plate);
        for name in allowed_empty.into_iter().chain(needs_docs) {
            assert_eq!(crate::App::check_elec_plate(plate.model.docs(), name), Ok(()), "the saved requirements document must open the electronics gate for {name}");
        }
        let brief_step = fresh.undo_step().expect("creating the brief is an undo step");
        let first_file = plate.model.docs()[doc].clone();
        assert!(plate.model.docs().len() == 1 && first_file.as_ref() == format!("brief(\"{first}\")\n"),
            "Save brief on the empty plate creates only device.req.splash with the person's brief");
        save(&mut fresh, &mut cx, second);
        land(&mut fresh, &mut plate);
        let listed = call(&mut fresh, &mut cx, "elec.req.list", vec![], 10);
        let brief = &listed.field("brief").expect("the revised brief is listed").value;
        assert!(listed.field("documents").unwrap().value.number() == Some(1.) && brief.field("doc").unwrap().value.string() == Some(doc)
            && brief.field("words").unwrap().value.string() == Some(second), "a second Save replaces the brief in place, preserving every word");
        fresh.run_action(&mut cx, "elec.req.brief", vec![("words".into(), "different".into())], By::Ai { turn: 1, call: 11 }, Some(11));
        idle(&mut fresh, &mut cx, "the AI receives the brief's authorship refusal");
        assert!(matches!(fresh.take_answers().as_slice(), [(11, false, why)] if why.contains("the brief is the person's own words: they write it in the Requirements tab"))
            && fresh.take_docs().is_none(), "a tool cannot replace the person's brief");
        fresh.undo(&mut cx);
        idle(&mut fresh, &mut cx, "undo the replacement brief");
        land(&mut fresh, &mut plate);
        assert!(plate.model.docs()[doc] == first_file && fresh.undo_step() == Some(brief_step), "one Undo restores the first brief verbatim");
        fresh.undo(&mut cx);
        idle(&mut fresh, &mut cx, "undo the first Save brief");
        assert_eq!(fresh.has_docs(), Some(false), "undoing the only electronics document must close the live gate immediately");
        land(&mut fresh, &mut plate);
        assert!(unpublished(&fresh) && !plate.modified() && fresh.undo_step().is_none(), "creating the first brief took exactly one undo step");

        use makepad_strict_json::{obj, s, Value};
        let text = r#"require("ERC clean", checks(@erc).errors, {max: 0})"#;
        let edits = crate::splash_arg(&Value::Arr(vec![obj(vec![("doc", s(doc)), ("op", s("create")), ("text", s(text))])]));
        for (id, accept) in [(7, false), (8, true)] {
            let args = vec![("slot".into(), "requirements".into()), ("label".into(), "First requirement".into()), ("edits".into(), edits.clone())];
            call(&mut fresh, &mut cx, "elec.step.propose", args, id);
            let proposal = fresh.driver.snap().unwrap().proposals[0].clone();
            let verdict = proposal.requirements.as_ref().expect("the candidate judges its first requirement");
            assert!(proposal.state == ProposalState::Ready && verdict.pass == 0 && verdict.unknown == 1
                && verdict.unjudged.iter().any(|(name, why)| name == "ERC clean" && why == "nothing to check yet: the project has no circuit"),
                "the first document verifies, with ERC unknown until there is a circuit");
            assert!(unpublished(&fresh) && fresh.take_docs().is_none(), "a held first document sends no files to the plate");
            fresh.act(&mut cx, ViewAction::ProposalDecision { id: proposal.id, shown: proposal.shown, accept });
            let mut accepted = None;
            idle_with_flow(&mut fresh, &mut cx, "decide the requirements proposal", &mut accepted);
            if accept {
                fresh.run_action(&mut cx, "elec.design.read", vec![], By::Person, Some(19));
                idle_with_flow(&mut fresh, &mut cx, "read the accepted stage", &mut accepted);
                let bar = cx.get_global_ref::<ReviewNext>().and_then(|b| b.0.as_deref()).expect("accept must offer a next stage");
                assert!(bar.0 == "Accepted: First requirement" && bar.1.stage == FlowStage::Architecture,
                    "only the accepted row supplies the label and the next step");
                assert!(fresh.take_answers().iter().any(|(id, ok, answer)| *id == 19 && *ok && answer.contains("stage: architecture")),
                    "the committed design read must agree with the banner");
                let dismiss = cx.capture_actions(|cx| cx.action(ReviewAction::DismissNext));
                fresh.event_with_flow(&mut cx, &Event::Actions(dismiss), &mut accepted);
                assert!(accepted.is_none() && cx.get_global::<ReviewNext>().0.is_none(), "Dismiss must clear the offer for this plate");
            } else {
                assert!(accepted.is_none() && cx.global::<ReviewNext>().0.is_none(), "declining must never offer the next stage");
                assert!(fresh.driver.snap().unwrap().proposals.is_empty() && fresh.undo_step().is_none() && fresh.take_docs().is_none() && !plate.modified(),
                    "declining the proposal leaves the empty plate clean");
            }
        }
        land(&mut fresh, &mut plate);
        assert_eq!(plate.model.docs()[doc].as_ref(), text, "Accept commits exactly the proposed first document");
        let list = call(&mut fresh, &mut cx, "elec.req.list", vec![], 9);
        let rows = list.field("requirements").unwrap().value.items().unwrap();
        assert!(list.field("pass").unwrap().value.number() == Some(0.) && rows.len() == 1
            && rows[0].field("status").unwrap().value.ident() == Some("unknown")
            && rows[0].field("why").unwrap().value.string() == Some("nothing to check yet: the project has no circuit"),
            "the committed ERC requirement still reports unknown with the missing circuit as its reason");

        let mut pair = plate.model.docs().as_ref().clone();
        pair.insert("pair.ckt.splash".into(), Arc::from(r#"let e = mod.elec
let a = e.net({name: "A"})
let b = e.net({name: "B"})
let r = e.r(1kohm, a, b, {package: "0402"})
let s = e.r(2kohm, a, b, {package: "0402"})
"#));
        pair.insert("pair.pcb.splash".into(), Arc::from("board(\"pair\")\noutline([[[0mm, 0mm], [20mm, 0mm], [20mm, 10mm], [0mm, 10mm], [0mm, 0mm]]])\n"));
        fresh.reload(&mut cx, 4, None, Arc::new(pair), Arc::default());
        until(&mut fresh, &mut cx, "the new plate offers Place", &mut |h| h.offered(FlowStage::Place));
        let unit = fresh.flow_unit().expect("Place must name the board");
        fresh.place_all(&mut cx, unit);
        until(&mut fresh, &mut cx, "placement commits on the new plate", &mut |h| h.offered(FlowStage::Route));
        let placed = cx.global::<ReviewNext>().0.clone().expect("Place alone must offer the next stage");
        assert!(placed.0 == "Placement completed" && placed.1.stage == FlowStage::Route,
            "a committed placement must offer Route without a prior Accept");
        fresh.undo(&mut cx);
        until(&mut fresh, &mut cx, "Undo returns the board to Place", &mut |h| h.offered(FlowStage::Place));
        assert!(cx.global::<ReviewNext>().0.is_none(), "Undo must hide the placement-only offer");
        fresh.redo(&mut cx);
        until(&mut fresh, &mut cx, "Redo restores the placed board", &mut |h| h.offered(FlowStage::Route));
        assert_eq!(cx.global::<ReviewNext>().0.as_deref(), Some(placed.as_ref()), "Redo must restore the same placement offer");
    }

    /// Fable H1 (11-16): a circuit preview's sheet texels come from the preview circuit and its own
    /// row index, once per unit. Pairing the preview's rows with the committed circuit left a part
    /// the preview adds unlit on an emphasised net.
    #[test]
    fn a_circuit_preview_lights_its_parts_from_its_own_circuit_and_rows() {
        use fab_elec_circuit::{CircuitOp, End};
        use fab_elec_core::NetRef;
        use fab_elec_design::{Focus, FocusOrigin};
        use fab_elec_view::StateOf;
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut host = ElecHost::start(&mut cx, 0, None, ledctl_plate(), Arc::default(), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let pump = |host: &mut ElecHost, cx: &mut Cx, what: &str, done: &dyn Fn(&ElecHost) -> bool| {
            let deadline = Instant::now() + HANG_GUARD;
            while !done(host) {
                host.event(cx, &Event::Signal);
                // An event that delivers past the deadline still got there: look before giving up.
                if done(host) {
                    break;
                }
                assert!(Instant::now() < deadline, "{what}: the host never got there");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        pump(&mut host, &mut cx, "load", &|host| host.driver.snap().is_some());
        let loaded = host.driver.snap().expect("the loaded snapshot").clone();
        let unit = loaded.design.units[0].id;
        let net = |name: &str| loaded.design.units[0].circuit.nets.iter().find(|net| net.name == name)
            .unwrap_or_else(|| panic!("the controller has {name}")).id;
        let btn = net("BTN");
        host.act(&mut cx, ViewAction::Focus(Focus {
            kind: FocusKind::Net, sel: Sel::Net(NetRef { board: unit, net: btn }), origin: FocusOrigin::Sheet,
        }));
        let tag = fab_elec_view::snapshot::next_tag();
        host.act(&mut cx, ViewAction::Preview {
            tag, place: vec![], notes: vec![], label: "add resistor".into(),
            ops: vec![DesignOp::Circuit { unit, op: CircuitOp::AddPart {
                stmt: "let r = e.r(10kohm, _n0, _n1, {package: \"0402\"})".into(),
                after: None, ends: vec![End::Net(btn), End::Net(net("3V3"))], hint: None,
            } }],
        });
        pump(&mut host, &mut cx, "preview", &|host| host.driver.snap().is_some_and(|snap| snap.preview_tag == Some(tag)));
        let snap = host.driver.snap().expect("the preview snapshot").clone();
        let sheet = snap.of(&snap.sheets, unit).expect("the previewed unit has rows");
        assert_eq!(sheet.of, StateOf::Preview, "precondition: the circuit preview publishes its own rows");
        let circuit = &snap.live().unit(unit).expect("the preview keeps the unit").circuit;
        let added = snap.created.iter().find_map(|sel| match sel {
            Sel::Comp(comp) => Some(comp.comp),
            _ => None,
        }).expect("the preview reports the added resistor");
        let states = host.sheet_states.get(&unit).expect("the unit's sheet states are written");
        let lit = |comp: u32| sheet.value.rows.comp(comp).map(|row| states.row(row as usize)[3]);
        assert_eq!(lit(added.0), Some(1.0), "the resistor the preview adds on the emphasised net is lit");
        for (comp, _) in circuit.pins_of(btn) {
            assert_eq!(lit(comp.0), Some(1.0), "every part on the emphasised net is lit from the preview's rows");
        }
        assert!(host.sheet_states_from.get(&unit).is_some_and(|(index, _)| Arc::ptr_eq(index, &sheet.value)),
            "the texels were written from the preview's index");
    }

    /// Why: the engine must keep the bed's other files and restart on outside electronics edits;
    /// a write queued before that edit must never replace it, even before a status confirms it.
    #[test]
    fn outside_changes_reach_the_engine_and_nothing_is_written_over() {
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let bed: Arc<fab_model::Docs> = Arc::new([
            ("ledctl.ckt.splash", include_str!("../../elec/lang/stock/ledctl.ckt.splash")),
            ("ledctl.pcb.splash", include_str!("../../elec/lang/stock/ledctl.pcb.splash")),
            ("ledctl.bench.splash", include_str!("../../elec/lang/stock/ledctl.bench.splash")),
            ("notes.txt", "the bed's notes\n"),
        ].into_iter().map(|(file, text)| (file.to_string(), Arc::<str>::from(text))).collect());
        let mut host = ElecHost::start(&mut cx, 1, None, bed.clone(), Arc::default(), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let idle = |host: &mut ElecHost, cx: &mut Cx, what: &str| {
            let deadline = Instant::now() + HANG_GUARD;
            loop {
                host.event(cx, &Event::Signal);
                if !host.busy() && host.driver.snap().is_some() {
                    return;
                }
                assert!(Instant::now() < deadline, "{what}: the engine reaches idle with a snapshot");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        idle(&mut host, &mut cx, "loaded");
        let design = &host.driver.snap().expect("the loaded engine has a snapshot").design;
        let unit = design.units[0].id;
        let item = design.units[0].board.as_ref().expect("the loaded fixture has a board").placed[0].id;
        let moved = || ViewAction::Ops {
            ops: vec![DesignOp::Board { unit, op: BoardOp::Move { item, by: P::mm(1.0, 0.0) } }],
            place: vec![],
            label: "move".into(),
        };

        host.act(&mut cx, moved());
        idle(&mut host, &mut cx, "first move");
        let first = host.take_docs().expect("a committed board move hands out documents");
        assert!(!first.docs.contains_key("notes.txt") && first.bases.len() == 1
            && same_files(&first.bases[0].docs, &electronics(&bed)),
            "the engine writes only electronics over the version it loaded");
        let none = fab_model::ElecAssets::new();
        let merged = merge_files(&bed, &none, &first.bases, &first.docs, &first.assets).expect("a write over the loaded version lands").0;
        assert!(merged.get("notes.txt") == bed.get("notes.txt")
            && merged.get("ledctl.pcb.splash") == first.docs.get("ledctl.pcb.splash")
            && merged.get("ledctl.pcb.splash") != bed.get("ledctl.pcb.splash"),
            "the merged write keeps notes and carries the moved board text");

        let merged: Arc<fab_model::Docs> = Arc::new(merged.into_iter()
            .map(|(name, text)| (name, Arc::<str>::from(text.as_ref()))).collect());
        // what an outside edit changed, for Follow AI: none of the engine's own writes, nor other files
        let edits = |actions: &Actions| -> Vec<ElecOutsideEdit> { actions.iter().filter_map(|a| a.downcast_ref::<ElecOutsideEdit>()).cloned().collect() };
        let undo = host.undo_step();
        let sent = cx.capture_actions(|cx| host.reload(cx, 1, None, merged.clone(), Arc::default()));
        assert!(undo.is_some() && host.undo_step() == undo,
            "equal text in new Arcs confirms the write without restarting its undo history");
        assert!(edits(&sent).is_empty(), "the engine's own write seen back is no outside edit");

        let mut added = (*merged).clone();
        added.insert("added.txt".into(), Arc::from("a file added outside the engine\n"));
        let added = Arc::new(added);
        let sent = cx.capture_actions(|cx| host.reload(cx, 1, None, added.clone(), Arc::default()));
        assert_eq!(host.undo_step(), undo, "adding another file does not restart the engine");
        assert!(edits(&sent).is_empty(), "a file no editor shows is no editor's edit");
        host.act(&mut cx, moved());
        idle(&mut host, &mut cx, "second move");
        let second = host.take_docs().expect("the next board move hands out documents");
        let next = merge_files(&added, &none, &second.bases, &second.docs, &second.assets).expect("the next write lands over the confirmed version").0;
        assert_eq!(next.get("added.txt"), added.get("added.txt"),
            "the next write keeps a file added after the engine loaded");
        let undo = host.undo_step();
        host.reload(&mut cx, 1, None, added.clone(), Arc::default());
        assert!(undo.is_some() && host.undo_step() == undo,
            "a known bed version before the pending write is seen back does not restart the engine");
        host.docs_landed(1, &second.docs);
        assert!(host.versions.len() == 1 && Arc::ptr_eq(&host.versions[0].docs, &second.docs),
            "a landed write keeps only itself as a known version, so versions stay the writes in flight");

        let mut outside = (*added).clone();
        outside.insert("ledctl.ckt.splash".into(), Arc::from(format!("{}\n// outside\n", outside["ledctl.ckt.splash"])));
        let outside = Arc::new(outside);
        let sent = cx.capture_actions(|cx| {
            host.reload(cx, 1, None, outside.clone(), Arc::default());
            idle(&mut host, cx, "outside change");
        });
        let part = |host: &ElecHost, refdes: &str| {
            let unit = &host.driver.snap().expect("the restarted engine's design").design.units[0];
            let comp = unit.circuit.comps.iter().find(|c| c.refdes == refdes).expect("the part");
            (fab_elec_core::Sel::Comp(fab_elec_core::ids::CompRef { board: unit.id, comp: comp.id }), comp.value.as_ref().map(|v| v.text.clone()))
        };
        assert_eq!(edits(&sent), vec![ElecOutsideEdit { origin: EditOrigin::Elsewhere, label: "J1 moved".into(), sites: vec![part(&host, "J1").0], editors: vec![ElecEditor::Schematic, ElecEditor::Board], lines: vec![] }],
            "an outside edit, once the engine restarted from it, names each editor whose text differs from the engine's, once (the circuit, and the board this bed holds from before the engine's landed move), and what its design changed: that move undone, at the part");
        assert!(host.undo_step().is_none(), "an outside electronics change restarts the engine's undo history");
        assert!(merge_files(&outside, &none, &second.bases, &second.docs, &second.assets).is_none(),
            "a queued write cannot land over an outside electronics change");
        host.act(&mut cx, moved());
        idle(&mut host, &mut cx, "move after the restart");
        let after = host.take_docs().expect("the restarted engine accepts another board move");
        assert!(after.docs["ledctl.ckt.splash"].contains("// outside"),
            "the restarted engine carries the outside circuit text into its next write");

        // The demo saved as plate p on the same bed, then that plate read again from its files: what
        // they changed came from disk. Another plate on the bed is no edit.
        let landed: Arc<fab_model::Docs> = Arc::new(merge_files(&outside, &none, &after.bases, &after.docs, &after.assets).expect("the write lands").0
            .into_iter().map(|(name, text)| (name, Arc::<str>::from(text.as_ref()))).collect());
        let sent = cx.capture_actions(|cx| host.reload(cx, 1, Some("p".into()), landed.clone(), Arc::default()));
        assert!(edits(&sent).is_empty(), "the engine's own write seen back under the saved plate's id is no edit");
        host.docs_landed(1, &after.docs);
        let mut on_disk = (*landed).clone();
        let reset_cap = "e.c(100nF, swd.NRST";
        assert!(on_disk["ledctl.ckt.splash"].contains(reset_cap), "the fixture's reset capacitor");
        on_disk.insert("ledctl.ckt.splash".into(), Arc::from(on_disk["ledctl.ckt.splash"].replace(reset_cap, "e.c(220nF, swd.NRST")));
        let on_disk = Arc::new(on_disk);
        let sent = cx.capture_actions(|cx| {
            host.reload(cx, 2, Some("p".into()), on_disk.clone(), Arc::default());
            idle(&mut host, cx, "plate read again");
        });
        let refdes = host.driver.snap().expect("the reread plate's design").design.units[0].circuit.comps.iter()
            .find(|c| c.value.as_ref().is_some_and(|v| v.text.contains("220"))).expect("the changed capacitor").refdes.clone();
        let (cap_site, value) = part(&host, &refdes);
        assert_eq!(edits(&sent), vec![ElecOutsideEdit { origin: EditOrigin::Disk, label: format!("{refdes} to {}", value.expect("its value")), sites: vec![cap_site], editors: vec![ElecEditor::Schematic, ElecEditor::Board], lines: vec![] }],
            "the plate on the bed read again names what its files changed, as changed on disk: the one part, by its value, in the schematic its text is and on the board it is placed on");
        let sent = cx.capture_actions(|cx| host.reload(cx, 3, Some("q".into()), landed.clone(), Arc::default()));
        assert!(edits(&sent).is_empty(), "another plate on the bed is no edit, whatever its documents");
    }

    fn idle(host: &mut ElecHost, cx: &mut Cx, what: &str) {
        idle_with_flow(host, cx, what, &mut None);
    }

    fn idle_with_flow(host: &mut ElecHost, cx: &mut Cx, what: &str, accepted: &mut Option<(String, String)>) {
        let deadline = Instant::now() + HANG_GUARD;
        loop {
            host.event_with_flow(cx, &Event::Signal, accepted);
            if !host.busy() && host.driver.snap().is_some() && host.engine_calls.is_empty() && host.read_calls.is_empty() && host.held_calls.is_empty()
                && host.export_calls.is_empty() && host.check_waits.is_empty() && host.text_check.is_none() {
                return;
            }
            assert!(Instant::now() < deadline, "{what}: the engine reaches idle with its calls answered");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    include!("journal/session_test.rs");

    #[test]
    fn board_setting_presses_reach_the_catalog_as_the_person() {
        use makepad_widgets::*;
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let pane = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            fab_elec_view::live::script_mod(vm);
            fab_elec_view::board::script_mod(vm);
            let value = script_eval!(vm, {
                use mod.widgets.*
                BoardPane{
                    tools: View{a_board := Button{text: "Board"}}
                    settings: View{visible: false
                        thickness := View{value := TextInput{} refusal := View{reason := Label{}}}
                        factory := View{picker := DropDown{} refusal := View{reason := Label{}}}
                        track := View{value := TextInput{} limit := Label{} raised := Label{}}
                        drill := View{value := TextInput{empty_text: "Inherited"}}
                    }
                }
            });
            WidgetRef::script_from_value(vm, value)
        });
        crate::chat::register_elec_actions();
        let mut plate = ledctl_plate();
        let pcb = Arc::make_mut(&mut plate).get_mut("ledctl.pcb.splash").unwrap();
        *pcb = format!("{pcb}\nrules({{track: 0.10mm}})\n").into();
        let mut host = ElecHost::start(&mut cx, 1, None, plate, Arc::default(), Arc::default(), Arc::default());
        idle(&mut host, &mut cx, "loaded");
        let unit = &host.design().unwrap().units[0];
        let before = unit.board.as_ref().unwrap().stackup.thickness;
        pane.borrow_mut::<fab_elec_view::board::BoardPane>().unwrap().set_unit(&mut cx, Some(unit.id));
        let button = pane.widget(&cx, ids!(a_board)).widget_uid();
        let open = cx.capture_actions(|cx| cx.widget_action(button, ButtonAction::Clicked(Default::default())));
        pane.handle_event(&mut cx, &Event::Actions(open), &mut Scope::empty());
        let field = pane.widget(&cx, ids!(thickness.value));
        let old_value = field.text();
        assert_eq!(old_value, fab_elec_core::to_mm(before).to_string());
        let thickness = |host: &ElecHost| host.design().unwrap().units[0].board.as_ref().unwrap().stackup.thickness;
        for (value, enter) in [("1.2", true), ("-1", false)] {
            host.set_settled(false);
            let events = cx.capture_actions(|cx| {
                cx.widget_action(field.widget_uid(), TextInputAction::Changed(value.into()));
                if enter { cx.widget_action(field.widget_uid(), TextInputAction::Returned(value.into(), Default::default())); }
                cx.widget_action(field.widget_uid(), TextInputAction::KeyFocusLost);
            });
            let presses = cx.capture_actions(|cx| pane.handle_event(cx, &Event::Actions(events), &mut Scope::empty()));
            let tags: Vec<_> = presses.iter().filter_map(|a| a.downcast_ref::<BoardEditPress>().map(|p| p.tag)).collect();
            assert_eq!(tags.len(), 1, "one field commit");
            host.event(&mut cx, &Event::Actions(presses));
            assert_eq!(host.held_calls.len(), 1);
            let call = host.held_calls.front().unwrap();
            assert_eq!(call.name, "elec.stackup.set");
            assert_eq!(call.by, By::Person);
            host.set_settled(true);
            let answers = cx.capture_actions(|cx| {
                host.release_calls(cx);
                idle(&mut host, cx, "board settings");
            });
            let mut done = answers.iter().filter_map(|a| a.downcast_ref::<BoardEditDone>());
            let answer = done.next().unwrap();
            assert_eq!(answer.tag, tags[0]);
            assert!(done.next().is_none());
            assert_eq!(answer.refusal.is_some(), !enter);
            pane.handle_event(&mut cx, &Event::Actions(answers), &mut Scope::empty());
            pane.handle_event(&mut cx, &Event::Signal, &mut Scope::empty());
            assert_eq!(thickness(&host), 1_200_000);
            assert_eq!(field.text(), "1.2");
            assert_eq!(pane.widget(&cx, ids!(thickness.refusal)).visible(), !enter);
        }
        host.undo(&mut cx);
        idle(&mut host, &mut cx, "undo thickness");
        pane.handle_event(&mut cx, &Event::Signal, &mut Scope::empty());
        assert_eq!(thickness(&host), before);
        assert_eq!(field.text(), old_value);

        let picker = pane.drop_down(&cx, ids!(factory.picker));
        let snap = host.driver.snap().unwrap();
        let house = snap.profiles.iter().position(|p| p.name == "JLCPCB 2-layer").unwrap();
        assert_eq!(picker.selected_label(), "No factory");
        assert_eq!(pane.widget(&cx, ids!(drill.value)).text(), "");
        assert_eq!(host.design().unwrap().units[0].board.as_ref().unwrap().rules.base.drill, None);
        let select = cx.capture_actions(|cx| cx.widget_action(picker.widget_uid(), DropDownAction::Select(house)));
        let actions = cx.capture_actions(|cx| pane.handle_event(cx, &Event::Actions(select), &mut Scope::empty()));
        host.set_settled(false);
        host.event(&mut cx, &Event::Actions(actions));
        assert_eq!(host.held_calls.len(), 1);
        let call = host.held_calls.front().unwrap();
        assert_eq!((call.name, call.by), ("elec.factory.set", By::Person));
        host.set_settled(true);
        let answers = cx.capture_actions(|cx| { host.release_calls(cx); idle(&mut host, cx, "choose factory"); });
        pane.handle_event(&mut cx, &Event::Actions(answers), &mut Scope::empty());
        pane.handle_event(&mut cx, &Event::Signal, &mut Scope::empty());
        assert_eq!(host.design().unwrap().units[0].factory.as_deref(), Some("JLCPCB 2-layer"));
        assert_eq!(picker.selected_label(), "JLCPCB 2-layer (standard)");
        let raised = pane.widget(&cx, ids!(track.raised));
        assert!(raised.visible());
        assert_eq!(raised.text(), "checks use 0.15 mm (factory)");
        assert_eq!(pane.widget(&cx, ids!(track.value)).text(), "0.1");
        host.undo(&mut cx);
        idle(&mut host, &mut cx, "undo factory");
        pane.handle_event(&mut cx, &Event::Signal, &mut Scope::empty());
        assert_eq!(picker.selected_label(), "No factory");
        assert!(!raised.visible());
    }

    #[test]
    fn tidy_press_stays_busy_until_its_commit_or_refusal() {
        use fab_elec_view::board::tools::BoardStripAction;
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        crate::chat::register_elec_actions();
        let mut host = ElecHost::start(&mut cx, 1, None, ledctl_plate(), Arc::default(), Arc::default(), Arc::default());
        idle(&mut host, &mut cx, "loaded");
        let unit = host.design().unwrap().units[0].id;
        let args = [("part", "mcu.boot_r"), ("at", "[25mm 14mm]"), ("legalise", "@off")];
        host.run_action(&mut cx, "elec.part.place", args.map(|(k, v)| (k.into(), v.into())).into(), By::Person, None);
        idle(&mut host, &mut cx, "overlap");
        let press = || Box::new(BoardStripAction::Tidy { unit, parts: vec![] });
        for moves in [true, false] {
            let before = host.undo_step();
            host.set_settled(false);
            host.event(&mut cx, &Event::Actions(vec![press(), press()]));
            assert!(cx.global::<Tidying>().boards.contains(&unit), "the first press shows busy while queued");
            assert_eq!(host.held_calls.len(), 1, "a repeated press queues no second Tidy");
            host.set_settled(true);
            host.release_calls(&mut cx);
            assert!(cx.global::<Tidying>().boards.contains(&unit), "dispatch keeps the button busy");
            idle(&mut host, &mut cx, "Tidy answer");
            assert!(!cx.global::<Tidying>().boards.contains(&unit), "the answer clears busy");
            assert_eq!(host.undo_step() != before, moves, "only the first Tidy commits");
        }
        let snap = host.driver.snap().unwrap();
        assert_eq!(snap.last_refusal.as_ref().unwrap().text, "Every part already sits on a legal spot.");
    }

    /// The AI's edit tool through the host (`run_action`, stage 1 of the AI edit path): an AI
    /// value edit commits as the part card's edit would, answers its call once with the step it
    /// committed, sends one cue from the commit (its label and its part, origin AI) and undoes
    /// in one press. The same edit by a person through the same path sends no cue; a refused
    /// call answers once with the plan's words; a call caught by a reload answers once.
    #[test]
    fn an_ai_action_commits_as_a_persons_edit_answers_once_and_sends_its_cue() {
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        crate::chat::register_elec_actions();
        let bed: Arc<fab_model::Docs> = Arc::new([
            ("ledctl.ckt.splash", include_str!("../../elec/lang/stock/ledctl.ckt.splash")),
            ("ledctl.pcb.splash", include_str!("../../elec/lang/stock/ledctl.pcb.splash")),
            ("ledctl.bench.splash", include_str!("../../elec/lang/stock/ledctl.bench.splash")),
        ].into_iter().map(|(file, text)| (file.to_string(), Arc::<str>::from(text))).collect());
        let mut host = ElecHost::start(&mut cx, 1, None, bed.clone(), Arc::default(), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let cues = |actions: &Actions| -> Vec<ElecOutsideEdit> { actions.iter().filter_map(|a| a.downcast_ref::<ElecOutsideEdit>()).cloned().collect() };
        let resistance = |host: &ElecHost| host.design().expect("a snapshot").units[0].circuit.comp("mcu.boot_r")
            .and_then(|comp| comp.value.as_ref()?.qty).expect("the boot resistor has a resistance").si;
        let set = |value: &str| vec![("comp".to_string(), "mcu.boot_r".to_string()), ("value".to_string(), value.to_string())];
        idle(&mut host, &mut cx, "loaded");
        let loaded = resistance(&host);
        let unit = host.design().expect("a snapshot").units[0].id;
        let boot = host.design().expect("a snapshot").units[0].circuit.comp("mcu.boot_r").expect("the boot resistor").id;
        let refdes = host.design().expect("a snapshot").units[0].circuit.comp("mcu.boot_r").expect("the boot resistor").refdes.clone();

        let before = host.design().expect("a snapshot").clone();
        let sent = cx.capture_actions(|cx| {
            host.run_action(cx, "elec.value.set", set("4.7k"), By::Ai { turn: 0, call: 7 }, Some(7));
            idle(&mut host, cx, "the AI's value edit");
        });
        let diff = fab_elec_view::live::edit_diff::design_changes(&before, host.design().expect("a snapshot"), &[]);
        let answers = host.take_answers();
        assert!(matches!(answers.as_slice(), [(7, true, _)]), "the AI's call is answered once, as done: {answers:?}");
        assert_eq!(resistance(&host), 4700.0, "the AI's value is the design's");
        let label = format!("Set {refdes} to 4.7k");
        assert!(answers[0].2.contains(&label), "the answer names the step as the undo history does: {}", answers[0].2);
        let step = host.undo_step().expect("the AI's edit is an undo step");
        assert!(answers[0].2.contains(&format!("seq: {step}")), "the answer names the step it committed: {}", answers[0].2);
        let site = Sel::Comp(fab_elec_core::CompRef { board: unit, comp: boot });
        assert_eq!(cues(&sent), vec![ElecOutsideEdit {
            origin: EditOrigin::Ai, label: format!("{refdes} to 4.7k"), sites: vec![site.clone()],
            editors: vec![ElecEditor::Schematic], lines: vec![],
        }], "the AI's commit sends one cue: the change's words and its part, origin AI");
        assert_eq!((diff.label.as_str(), diff.sites.as_slice()), (cues(&sent)[0].label.as_str(), [site].as_slice()),
            "the AI's cue names and lights its change as comparing the designs would for an outside edit");

        host.undo(&mut cx);
        idle(&mut host, &mut cx, "undo");
        assert_eq!(resistance(&host), loaded, "one undo takes the AI's edit back");
        host.redo(&mut cx);
        idle(&mut host, &mut cx, "redo");
        assert_eq!((resistance(&host), host.undo_step()), (4700.0, Some(step)), "redo brings it back as the same step");

        let sent = cx.capture_actions(|cx| {
            host.run_action(cx, "elec.value.set", set("22k"), By::Person, None);
            idle(&mut host, cx, "the person's value edit");
        });
        assert_eq!(resistance(&host), 22000.0, "the person's edit takes the same path");
        assert!(cues(&sent).is_empty() && host.take_answers().is_empty(), "a person's edit sends no cue and answers nobody");

        let refused = vec![("comp".to_string(), "R999".to_string()), ("value".to_string(), "1k".to_string())];
        let sent = cx.capture_actions(|cx| {
            host.run_action(cx, "elec.value.set", refused, By::Ai { turn: 0, call: 8 }, Some(8));
            idle(&mut host, cx, "a refused edit");
        });
        let answers = host.take_answers();
        assert!(matches!(answers.as_slice(), [(8, false, text)] if text.contains("no part R999")), "a refused call answers once with the plan's words: {answers:?}");
        assert!(cues(&sent).is_empty(), "a refused call changes nothing and sends no cue");

        // The checks the Checks pane lists, read by the AI: counts, the stages still running and
        // each finding in the words the edit actions take.
        host.run_action(&mut cx, "elec.check.list", vec![("only".into(), "drc".into())], By::Ai { turn: 0, call: 10 }, Some(10));
        idle(&mut host, &mut cx, "the check list");
        let answers = host.take_answers();
        assert!(matches!(answers.as_slice(), [(10, true, text)] if text.contains("findings: [") && text.contains("current: ")),
            "the check list answers once with the findings: {answers:?}");
        assert!(["erc", "system", "custom"].iter().all(|family| !answers[0].2.contains(&format!("family: {family}"))),
            "a drc-only list lists board findings only: {}", answers[0].2);
        // The counts, the total and the list agree, with a unit or without: a reply that counts
        // errors it does not list (the drum machine's `errors: 4 total: 0 findings: []`) fails.
        let name = host.design().expect("a snapshot").units[0].name.clone();
        let with = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        for (call, args) in [(30, with(&[])), (31, with(&[("unit", &name)])), (32, with(&[("unit", &name), ("severity", "warning")]))] {
            host.run_action(&mut cx, "elec.check.list", args.clone(), By::Ai { turn: 0, call }, Some(call));
            idle(&mut host, &mut cx, "the check list");
            let answers = host.take_answers();
            let [(_, true, text)] = answers.as_slice() else { panic!("{args:?}: the check list answers once: {answers:?}") };
            let num = |key: &str| text.split(&format!(" {key}: ")).nth(1).and_then(|rest| rest.split(' ').next())
                .and_then(|n| n.parse::<usize>().ok()).unwrap_or_else(|| panic!("{args:?}: {key} in {text}"));
            let listed = text.split(" findings: [").nth(1).map_or(0, |rest| rest.matches("{unit: ").count());
            let counted = num("errors") + num("warnings");
            assert!(call != 30 || counted > 0, "ledctl's checks find something, so the agreement below is tested: {text}");
            assert!(num("total") >= counted && listed == num("total").min(40),
                "{args:?}: every error and warning counted is in the total, and the list holds the total: {counted} counted, {listed} listed: {text}");
        }

        // The AI moves a resistor off its track: the answer waits for the checks to run on the
        // move and names what it broke, as the board marks it; one undo takes the move back.
        let before_move = host.undo_step();
        host.run_action(&mut cx, "elec.part.place", with(&[("part", "lamps[0].r"), ("at", "[31mm 22mm]")]), By::Ai { turn: 0, call: 33 }, Some(33));
        idle(&mut host, &mut cx, "the AI's move");
        let answers = host.take_answers();
        assert!(matches!(answers.as_slice(), [(33, true, text)] if text.contains("checks:") && text.contains("new:")
            && (text.contains("check: \"Dangling\"") || text.contains("check: \"Unconnected\""))),
            "the move answers once, after its checks ran, with the track it left short: {answers:?}");
        host.undo(&mut cx);
        idle(&mut host, &mut cx, "undo of the move");
        assert_eq!(host.undo_step(), before_move, "one undo takes the move back");

        // The AI routes one open net as the board pane's Route does: one undo step, answered once
        // when the job ends with what it routed, and one cue from the commit.
        let open = {
            let snap = host.driver.snap().expect("a snapshot");
            let board = snap.design.unit(unit).and_then(|found| found.board.as_ref()).expect("ledctl's unit has a board");
            let conn = snap.conn.iter().find(|conn| conn.unit == Some(unit) && conn.of == fab_elec_view::StateOf::Committed).expect("ledctl's connectivity");
            board.nets[conn.value.unrouted.first().expect("ledctl has an open net").ix()].name.clone()
        };
        let before_route = host.undo_step();
        let sent = cx.capture_actions(|cx| {
            host.run_action(cx, "elec.route", vec![("nets".into(), open.clone())], By::Ai { turn: 0, call: 11 }, Some(11));
            idle(&mut host, cx, "the AI's route");
        });
        let answers = host.take_answers();
        assert!(matches!(answers.as_slice(), [(11, true, text)] if text.contains("route: {end: @finished, routed: 1, failed: 0")),
            "the route answers once when its job ends, with what it routed: {answers:?}");
        let text = &answers[0].2;
        let gone = text.split_once("gone: ").and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse::<usize>().ok());
        assert!(text.contains("checks: {new: [") && gone.is_some_and(|n| n >= 1),
            "the route answers after its checks ran, with the open net's Unconnected finding among those it cleared: {answers:?}");
        assert_ne!(host.undo_step(), before_route, "the AI's route is an undo step");
        assert!(matches!(cues(&sent).as_slice(), [cue] if cue.origin == EditOrigin::Ai && cue.editors.contains(&ElecEditor::Board)),
            "the AI's route sends one cue, on the board: {:?}", cues(&sent));
        let unrouted = |host: &ElecHost| host.driver.snap().expect("a snapshot").conn.iter()
            .find(|conn| conn.unit == Some(unit) && conn.of == fab_elec_view::StateOf::Committed).map_or(0, |conn| conn.value.unrouted.len());
        let left = unrouted(&host);
        host.undo(&mut cx);
        idle(&mut host, &mut cx, "undo of the route");
        assert_eq!(unrouted(&host), left + 1, "one undo takes the AI's route back");

        // The AI writes the board's files as the board strip's Export does (the chat asks the
        // person first): into the project's fabrication folder, each file read back and checked
        // against the board, the person told where they went; then it checks that folder again.
        let project = std::env::temp_dir().join(format!("fab-elec-export-test-{}", std::process::id()));
        host.set_project(Some(&project.join("ledctl.fab.splash")));
        host.run_action(&mut cx, "elec.export", vec![("profile".into(), "jlcpcb 2-layer".into())], By::Ai { turn: 0, call: 12 }, Some(12));
        idle(&mut host, &mut cx, "the AI's export");
        let answers = host.take_answers();
        assert!(matches!(answers.as_slice(), [(12, true, text)] if text.contains("profile: \"JLCPCB 2-layer\"") && text.contains("validation: {valid: true")),
            "the export answers once with its files checked against the board: {answers:?}");
        let written = std::fs::read_dir(project.join("fabrication")).into_iter().flatten().flatten()
            .flat_map(|board| std::fs::read_dir(board.path()).into_iter().flatten().flatten()).count();
        assert!(written > 5, "the export wrote the board's files under the project's fabrication folder: {written}");
        assert!(host.take_notices().iter().all(|(_, words)| words.is_none()), "a clean export tells the person nothing more: the answer says the files check");
        host.run_action(&mut cx, "elec.export.validate", vec![], By::Ai { turn: 0, call: 13 }, Some(13));
        idle(&mut host, &mut cx, "the AI's check of the files");
        let answers = host.take_answers();
        assert!(matches!(answers.as_slice(), [(13, true, text)] if text.contains("valid: true")),
            "checking the newest export again finds the files as the board: {answers:?}");
        let _ = std::fs::remove_dir_all(&project);

        // The AI drives the bench as the time strip's step, the knobs and the voltage tags do: a
        // probe before any run is refused; a step starts the bench and answers once the run stands
        // at its end; a probe reads there; a live set says whether the run hears it; a firmware
        // step of a board with no firmware is refused, never left waiting.
        let deliver = |host: &mut ElecHost, cx: &mut Cx, name: &str, args: &[(&str, &str)], id: u64| {
            let args = args.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
            let sent = cx.capture_actions(|cx| host.run_action(cx, name, args, By::Ai { turn: 0, call: id }, Some(id)));
            if !sent.is_empty() {
                host.event(cx, &Event::Actions(sent));
            }
            host.take_answers()
        };
        let net = host.design().expect("a snapshot").units[0].circuit.nets.iter().find(|net| !net.name.is_empty()).expect("ledctl has a named net").name.clone();
        let answers = deliver(&mut host, &mut cx, "elec.sim.probe", &[("target", net.as_str())], 14);
        assert!(matches!(answers.as_slice(), [(14, false, text)] if text.contains("not running")), "a probe before any run is refused: {answers:?}");
        let mut stepped = deliver(&mut host, &mut cx, "elec.sim.step", &[("dt", "1ms")], 15);
        let deadline = Instant::now() + HANG_GUARD;
        while stepped.is_empty() {
            let sent = cx.capture_actions(|cx| {
                host.event(cx, &Event::Signal);
            });
            if !sent.is_empty() {
                host.event(&mut cx, &Event::Actions(sent));
            }
            stepped.extend(host.take_answers());
            if let Some(error) = host.sim.as_ref().and_then(|sim| sim.error()) {
                panic!("the stepped run ended: {error}");
            }
            assert!(Instant::now() < deadline, "the step answers");
            std::thread::sleep(Duration::from_millis(1));
        }
        let values = host.sim.as_ref().and_then(|sim| sim.values()).cloned().expect("the stepped run's values");
        assert!(matches!(stepped.as_slice(), [(15, true, text)] if text.contains("time: ")) && !values.running && values.t >= 1e-3 - 1e-9,
            "the step answers once, when the run stands at its end: {stepped:?} at {} s", values.t);
        let answers = deliver(&mut host, &mut cx, "elec.sim.probe", &[("target", net.as_str())], 16);
        assert!(matches!(answers.as_slice(), [(16, true, text)] if text.contains("unit: \"V\"") && text.contains("value: ")),
            "a probe of a net reads its voltage where the run stands: {answers:?}");
        let answers = deliver(&mut host, &mut cx, "elec.sim.probe", &[("target", refdes.as_str()), ("measure", "mean")], 17);
        assert!(matches!(answers.as_slice(), [(17, false, text)] if text.contains("now only")), "a part reads now only: {answers:?}");
        let answers = deliver(&mut host, &mut cx, "elec.sim.set", &[("comp", "mcu.boot_r"), ("value", "22k")], 18);
        assert!(matches!(answers.as_slice(), [(18, true, text)] if text.contains("effect: ")), "a live set answers whether the run hears it: {answers:?}");
        let answers = deliver(&mut host, &mut cx, "elec.sim.step_fw", &[], 19);
        assert!(matches!(answers.as_slice(), [(19, false, text)] if text.contains("No firmware")), "a firmware step with no firmware is refused: {answers:?}");

        host.run_action(&mut cx, "elec.value.set", set("1k"), By::Ai { turn: 0, call: 9 }, Some(9));
        host.reload(&mut cx, 2, None, bed.clone(), Arc::default());
        idle(&mut host, &mut cx, "another bed");
        idle(&mut host, &mut cx, "settled on the other bed");
        let answers = host.take_answers();
        assert!(matches!(answers.as_slice(), [(9, _, _)]), "a call caught by a reload is answered once: {answers:?}");

        let args = vec![("name".into(), "quick print".into()), ("measure".into(), "print.time".into()), ("bound".into(), "{max: 1h}".into())];
        host.settled = true;
        host.run_action(&mut cx, "elec.req.add", args, By::Ai { turn: 0, call: 20 }, Some(20));
        idle(&mut host, &mut cx, "create the first requirements document");
        let name = "ledctl.req.splash";
        let stored = host.driver.snap().unwrap().docs.as_ref().unwrap().texts.iter().find(|d| d.name == name)
            .expect("the first Add puts the requirements document in the engine");
        let (seq, rev) = (host.undo_step().unwrap(), stored.rev);
        let answers = host.take_answers();
        let [(20, true, answer)] = answers.as_slice() else { panic!("the Docs ticket answers once with success: {answers:?}"); };
        let answer = makepad_script::syntax::parse_value(answer).unwrap();
        let field = |key| &answer.field(key).unwrap().value;
        assert_eq!((field("seq").number(), field("rev").number()), (Some(seq as f64), Some(rev as f64)),
            "the reply identifies the undo step and actual revision of the new document");
        assert_eq!((field("label").string(), field("doc").string()), (Some("Add ledctl.req.splash"), Some(name)),
            "the reply names the creation step and its document");
        let [range] = field("lines").items().unwrap() else { panic!("the first statement changes one line range"); };
        assert_eq!(range.items().unwrap().iter().map(|n| n.number()).collect::<Vec<_>>(), [Some(1.), Some(1.)],
            "the first statement starts and ends on line one");
        host.undo(&mut cx);
        idle(&mut host, &mut cx, "undo document creation");
        assert!(host.driver.snap().unwrap().docs.as_ref().unwrap().texts.iter().all(|d| d.name != name),
            "one undo removes the newly created requirements document");

        let words = vec![("words".into(), "warm light".into())];
        assert_eq!(add_form("elec.req.wish", By::Person, &words), Some(ReqForm::Add("warm light".into())), "a refused wish returns to the form waiting for its words");
        host.run_action(&mut cx, "elec.req.wish", words, By::Ai { turn: 0, call: 24 }, Some(24));
        host.run_action(&mut cx, "elec.req.list", vec![], By::Ai { turn: 0, call: 25 }, Some(25));
        idle(&mut host, &mut cx, "the first wish and the read queued after it");
        let answers = host.take_answers();
        assert!(answers.iter().any(|(id, ok, text)| *id == 24 && *ok && text.contains("added the wish `warm light`")),
            "a first wish creates the document and answers with its narration");
        assert!(answers.iter().any(|(id, ok, text)| *id == 25 && *ok && text.contains("met: false")
            && text.contains("total: 0") && text.contains("words: \"warm light\"")), "the following list sees the wish outside the met count");
        host.undo(&mut cx);
        idle(&mut host, &mut cx, "undo the first wish");
        assert!(host.driver.snap().unwrap().docs.as_ref().unwrap().texts.iter().all(|d| d.name != name),
            "one Undo takes the first wish and its document out together");

        // Each AI edit's answer says what it did to the person's requirements once they are judged
        // on its commit, and an AI change of a requirement's own text says so in lines to repeat.
        let args = vec![("name".into(), "two layers".into()), ("measure".into(), r#"board("ledctl").layers"#.into()), ("bound".into(), "{max: 2}".into())];
        host.run_action(&mut cx, "elec.req.add", args, By::Ai { turn: 0, call: 21 }, Some(21));
        idle(&mut host, &mut cx, "the AI's first requirement");
        let answers = host.take_answers();
        assert!(matches!(answers.as_slice(), [(21, true, text)] if text.contains("requirements: {met: true changed: [{name: \"two layers\" was: new now: pass")
            && text.contains("requirements_changed: [\"added the requirement `two layers`: board(\\\"ledctl\\\").layers {max: 2}\"]")),
            "the first requirement's answer judges it on its commit and says it was added: {answers:?}");
        let rev = host.driver.snap().unwrap().docs.as_ref().unwrap().texts.iter().find(|d| d.name == name).expect("the requirements document").rev;
        let tighter = fab_elec_host::doc_actions::TextChange::Replace(vec![("{max: 2}".into(), "{max: 1}".into())]);
        let (ok, text, _) = ai_text(&mut host, &mut cx, name, rev, tighter, 22);
        assert!(ok && text.contains("requirements_changed: [\"changed the person's requirement `two layers`: {max: 2} → {max: 1}\"]")
            && text.contains("requirements: {met: false changed: [{name: \"two layers\" was: pass now: fail"),
            "a bound the AI's text moved is said, and the row it fails is in the answer: {text}");
        host.run_action(&mut cx, "elec.part.place", with(&[("part", "lamps[0].r"), ("at", "[31mm 22mm]")]), By::Ai { turn: 0, call: 23 }, Some(23));
        idle(&mut host, &mut cx, "the AI's move with requirements");
        let answers = host.take_answers();
        assert!(matches!(answers.as_slice(), [(23, true, text)] if text.contains("checks: {") && text.contains("requirements: {met: false")
            && !text.contains("two layers") && !text.contains("requirements_changed")),
            "an edit of the board answers with its checks and the requirements judged after them, naming no row it left alone: {answers:?}");

    }

    /// The AI hears what its edit did (stage 2). Its Play is the transport's own action, the
    /// edit's answer says what the commit does to the playing take, and `elec.sim.status` with
    /// `wait: seq` answers once the run has the step: its answer reflects the step, and a
    /// measurement taken after it reads the new circuit. Whether the run already has a retune
    /// when the edit's answer arrives is not promised (the snapshot reaches the run on the same
    /// events that deliver the answer), so nothing here depends on it.
    #[test]
    fn an_ai_wait_answers_once_the_run_has_its_edit_and_a_measurement_after_it_reads_the_new_circuit() {
        /// One event, the actions it sent delivered back as the app delivers them, its answers kept.
        fn pump(host: &mut ElecHost, cx: &mut Cx, event: &Event, answers: &mut Vec<(u64, bool, String)>) {
            let sent = cx.capture_actions(|cx| {
                host.event(cx, event);
            });
            if !sent.is_empty() {
                host.event(cx, &Event::Actions(sent));
            }
            answers.extend(host.take_answers());
        }
        fn until(host: &mut ElecHost, cx: &mut Cx, answers: &mut Vec<(u64, bool, String)>, what: &str, done: &dyn Fn(&ElecHost, &[(u64, bool, String)]) -> bool) {
            let deadline = Instant::now() + HANG_GUARD;
            loop {
                pump(host, cx, &Event::Signal, answers);
                if done(host, answers) {
                    return;
                }
                if let Some(error) = host.sim.as_ref().and_then(|sim| sim.error()) {
                    panic!("{what}: the run ended: {error}");
                }
                assert!(Instant::now() < deadline, "{what}: reached");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        /// An AI call, the actions it sent delivered; true when it sent a transport command.
        fn call(host: &mut ElecHost, cx: &mut Cx, answers: &mut Vec<(u64, bool, String)>, name: &str, args: &[(&str, &str)], id: u64) -> bool {
            let args = args.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
            let sent = cx.capture_actions(|cx| host.run_action(cx, name, args, By::Ai { turn: 0, call: id }, Some(id)));
            let transport = sent.iter().any(|action| matches!(action.downcast_ref::<SimAction>(), Some(SimAction::Cmd(_))));
            host.event(cx, &Event::Actions(sent));
            answers.extend(host.take_answers());
            transport
        }
        let answers_of = |answers: &[(u64, bool, String)], id: u64| answers.iter().filter(|a| a.0 == id).cloned().collect::<Vec<_>>();

        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        crate::chat::register_elec_actions();
        // The LED drivers' resistor as one literal they all share, so one value edit sets every
        // LED's current; the always-low PA0 keeps LED0 lit. The take is made open below.
        const DERIVED: &str = "e.r(e.series((p.vdd.volts - d.vf) / o.current - o.sink, @E24), p.vdd, d.A, {package: \"0402\"})";
        let sources = fab_elec_fixtures::docs("ledctl").expect("the controller has fixture documents");
        let docs: fab_model::Docs = sources.docs().into_iter()
            .map(|doc| (doc.name.clone(), Arc::from(doc.text.replace(DERIVED, "e.r(470ohm, p.vdd, d.A, {package: \"0402\"})").replace(OPEN_TAKE.0, OPEN_TAKE.1)))).collect();
        assert!(docs.values().any(|text| text.contains("e.r(470ohm")), "the LED drivers share one resistor literal");
        assert!(docs.values().any(|text| text.contains(OPEN_TAKE.1)), "the bench's 20 ms take, made open, plays on through every wait");
        let mut host = ElecHost::start(&mut cx, 0, None, Arc::new(docs), Arc::default(), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let mut answers = Vec::new();
        let lit = |host: &ElecHost| -> f32 {
            let (Some(sim), Some(design)) = (host.sim.as_ref(), host.design()) else { return 0.0 };
            sim.leds(design).iter().map(|led| led.i).fold(0.0, f32::max)
        };
        until(&mut host, &mut cx, &mut answers, "the first snapshot", &|host, _| host.driver.snap().is_some());

        assert!(call(&mut host, &mut cx, &mut answers, "elec.sim.play", &[], 1), "the AI's Play goes as the transport's own action");
        assert!(matches!(answers_of(&answers, 1).as_slice(), [(1, true, text)] if text.contains("time:")), "Play answers once: {answers:?}");
        assert!(host.sim.as_ref().is_some_and(|sim| sim.status().playing), "and the bench plays");
        until(&mut host, &mut cx, &mut answers, "LED0 lit", &|host, _| lit(host) > 1e-3);
        let before = lit(&host);
        let run = host.sim.as_ref().map(|sim| sim.index().generation);

        let unit = &host.design().expect("a snapshot").units[0];
        let resistor = unit.circuit.comps.iter().find(|comp| comp.path.starts_with("lamps") && comp.refdes.starts_with('R'))
            .expect("an LED driver has its resistor").path.clone();
        call(&mut host, &mut cx, &mut answers, "elec.value.set", &[("comp", &resistor), ("value", "4.7k")], 2);
        until(&mut host, &mut cx, &mut answers, "the edit's answer", &|_, answers| answers.iter().any(|a| a.0 == 2));
        let edit = answers_of(&answers, 2);
        let [(_, true, text)] = edit.as_slice() else { panic!("the edit answers once, done: {edit:?}") };
        assert!(text.contains("state: @playing") && text.contains("effect: @retune"), "the edit says the playing take retunes: {text}");
        let seq: u64 = text.split("seq: ").nth(1).and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("the edit's answer names its step: {text}"));

        // A playing run's wait answers once the run has published with the step: on the call when
        // its newest values were already stepped with every command sent and are past the time
        // the edit went in at where the take is heard (a quiet moment of the run, which a loaded
        // box can hit), else on a later publication, never before. A loaded box can publish while
        // the run renders again from its snapshot up to that time, still the old circuit.
        let published = host.reflects() >= seq
            && host.sim.as_ref().is_some_and(|sim| sim.stepped_past(sim.sent_mark()) && sim.status().rerender.is_none()
                && sim.heard_edit().is_none_or(|(_, from)| sim.status().t >= from));
        call(&mut host, &mut cx, &mut answers, "elec.sim.status", &[("wait", &seq.to_string())], 3);
        assert_eq!(!answers_of(&answers, 3).is_empty(), published,
            "the wait answers on the call exactly when the playing run has already published with the step");
        until(&mut host, &mut cx, &mut answers, "the wait's answer", &|host, answers| {
            let answered = answers.iter().any(|a| a.0 == 3);
            assert!(!answered || host.reflects() >= seq, "the wait answers only once the run reflects the step");
            answered
        });
        let waited = answers_of(&answers, 3);
        let [(3, true, text)] = waited.as_slice() else { panic!("the wait answers once, done: {waited:?}") };
        let reflects: u64 = text.split("reflects: ").nth(1).and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("the wait's answer names the step the run reflects: {text}"));
        assert!(reflects >= seq, "the wait's answer reflects the edit: reflects {reflects}, the edit's step {seq}");
        let after = lit(&host);
        assert!(after < before * 0.5, "a measurement after the wait reads the new circuit: {after} A, {before} A before");
        assert_eq!(host.sim.as_ref().map(|sim| sim.index().generation), run, "the value was retuned into the playing run, not a new run");
        assert_eq!(host.take_effect(CircuitChange::Structure), ("playing", "restart"), "a structural commit says the playing take starts over");

        call(&mut host, &mut cx, &mut answers, "elec.sim.status", &[("wait", &(seq + 50).to_string())], 4);
        assert!(matches!(answers_of(&answers, 4).as_slice(), [(4, false, text)] if text.contains("no step")), "a wait on a step not made is refused: {answers:?}");

        // The Scope's tools (`elec_scope.rs`): the AI probes the 3V3 rail as + Add probe does (the
        // bench's own step, by the AI), records the playing run from the rail's 3 V on (the step
        // may start the run over) and measures the recording; the ended capture comes off the bench.
        call(&mut host, &mut cx, &mut answers, "elec.probe.add", &[("target", "3V3")], 6);
        until(&mut host, &mut cx, &mut answers, "the probe's answer", &|_, answers| answers.iter().any(|a| a.0 == 6));
        let probed = answers_of(&answers, 6);
        assert!(matches!(probed.as_slice(), [(6, true, text)] if text.contains("site: {file: \"ledctl.bench.splash\" line: ") && !text.contains("line: 0}")),
            "the probe is the bench's step, written in the bench's text: {probed:?}");
        assert!(host.driver.snap().and_then(|snap| snap.benches.first()).is_some_and(|bench| bench.out.probes.iter().any(|probe| probe.of.target == "3V3")),
            "the bench probes the rail");
        call(&mut host, &mut cx, &mut answers, "elec.capture.run", &[("trigger", "level"), ("level", "3V"), ("to", "1ms"), ("timeout", &format!("{}s", HANG_GUARD.as_secs()))], 7);
        until(&mut host, &mut cx, &mut answers, "the capture's answer", &|_, answers| answers.iter().any(|a| a.0 == 7));
        let captured = answers_of(&answers, 7);
        let [(7, true, text)] = captured.as_slice() else { panic!("the capture answers once, done: {captured:?}") };
        assert!(text.contains("state: @done"), "the playing run records the probed lane: {text}");
        let capture = text.split("capture: \"").nth(1).and_then(|rest| rest.split('"').next()).expect("the answer names its capture").to_string();
        assert!(host.scope.sinks.is_empty(), "the ended capture is off the bench");
        call(&mut host, &mut cx, &mut answers, "elec.measure", &[("capture", &capture), ("what", "mean")], 8);
        until(&mut host, &mut cx, &mut answers, "the measure's answer", &|_, answers| answers.iter().any(|a| a.0 == 8));
        let measured = answers_of(&answers, 8);
        let [(8, true, text)] = measured.as_slice() else { panic!("the measure answers once: {measured:?}") };
        let mean: f64 = text.split("value: ").nth(1).and_then(|rest| rest.split(|c: char| !(c.is_ascii_digit() || c == '.')).next())
            .and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("the measure gives a value: {text}"));
        assert!(text.contains("V") && (2.5..4.0).contains(&mean), "the recording reads the 3.3 V rail: {text}");

        // The bench's expectations, judged on the run as the Bench editor shows them
        // (`fab_elec_bench::judge`): a run of them starts the run over as the transport's Power
        // cycle does and counts each verdict once the run has judged them all: the rail's voltage
        // passes, and every LED's current is judged, LED0's as the run publishes it (the 4.7k above
        // dims every LED below its bounds). All nine rows answer at the default budget: whole rows
        // when they fit (their numbers' lengths vary with the run), else compact ones.
        call(&mut host, &mut cx, &mut answers, "elec.expect.run", &[("repeats", "1"), ("timeout", &format!("{}s", HANG_GUARD.as_secs()))], 9);
        until(&mut host, &mut cx, &mut answers, "the expectations' answer", &|_, answers| answers.iter().any(|a| a.0 == 9));
        let judged = answers_of(&answers, 9);
        let [(9, true, text)] = judged.as_slice() else { panic!("the expectations' run answers once: {judged:?}") };
        assert!(text.contains("state: \"done\""), "the restarted run judges every expectation: {text}");
        assert!(text.len() <= 4096 && text.contains("total: 9") && !text.contains("next: "),
            "the nine-row bench answers whole at the default budget: {text}");
        let row = |name: &str| text.split(&format!("name: \"{name}\"")).nth(1).unwrap_or_else(|| panic!("{name} is listed: {text}")).to_string();
        let counts = |name: &str| row(name).split("repeats: {").nth(1).and_then(|rest| rest.split('}').next()).unwrap_or_default().to_string();
        assert!(counts("3V3 up").contains("pass: 1"), "the rail is up on the restarted run: {text}");
        assert!((0..8).all(|i| counts(&format!("LED{i}")).contains("not_judged: 0")), "every LED's current is judged on the run: {text}");
        let led0: f32 = row("LED0").split("sim: {").nth(1).and_then(|rest| rest.split("value: ").nth(1))
            .and_then(|rest| rest.split(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | 'e' | '-'))).next()).and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("LED0 has its judged value: {text}"));
        assert!((led0 - after).abs() < after * 0.1, "the judge reads LED0's current as the run publishes it: {led0} A judged, {after} A lit");
        assert!(host.sim.as_ref().is_some_and(|sim| sim.judged().lock().unwrap().run == sim.runs()), "the verdicts are of the restarted run");

        // The counted check (`elec.bench.run`, EXPECTATIONS' Check bench): a run of its own of
        // the edited circuit from power-on to its stop, every point judged, beside the live run,
        // which it neither restarts nor judges for: the rail passes, and LED0, dimmed by the 4.7k,
        // fails with when it first did.
        let runs = host.sim.as_ref().map(|sim| sim.runs());
        call(&mut host, &mut cx, &mut answers, "elec.bench.run", &[("tstop", "8ms")], 10);
        until(&mut host, &mut cx, &mut answers, "the check's answer", &|_, answers| answers.iter().any(|a| a.0 == 10));
        let checked = answers_of(&answers, 10);
        let [(10, true, text)] = checked.as_slice() else { panic!("the check answers once: {checked:?}") };
        assert!(text.contains("bench: \"bringup\"") && text.contains("state: \"done\"") && text.contains("t: \"8ms\""), "the check runs the bench to its stop: {text}");
        let item = |name: &str| text.split(&format!("name: \"{name}\"")).nth(1).and_then(|rest| rest.split("name: ").next())
            .unwrap_or_else(|| panic!("{name} is checked: {text}")).to_string();
        assert!(item("3V3 up").contains("outcome: \"pass\""), "the rail passes the check: {text}");
        assert!(item("LED0").contains("outcome: \"fail\"") && item("LED0").contains("first_failure: {t: \""), "LED0 fails the check, with its first failure: {text}");
        assert_eq!(host.sim.as_ref().map(|sim| sim.runs()), runs, "the check started no run of the bench's own");
        assert!(host.check.as_ref().is_some_and(|check| check.rx.is_none() && check.shown.report.as_ref().is_some_and(|r| r.points > 100 && !r.stopped)),
            "the check's report is up for the EXPECTATIONS shelf");

        // The take kept and shown again (the recording bar's Save trace, a saved trace in the
        // Scope menu, Back to live): saved beside the project as the first take, shown in the
        // Scope tab in place of the run with the bench's lanes, then the run again; a path out of
        // the project's captures is refused.
        let project = std::env::temp_dir().join(format!("fab-elec-trace-test-{}", std::process::id()));
        host.set_project(Some(&project.join("ledctl.fab.splash")));
        let answered = |id: u64| move |_: &ElecHost, answers: &[(u64, bool, String)]| answers.iter().any(|a| a.0 == id);
        call(&mut host, &mut cx, &mut answers, "elec.capture.save", &[], 20);
        until(&mut host, &mut cx, &mut answers, "the take's save", &answered(20));
        let saved = answers_of(&answers, 20);
        assert!(matches!(saved.as_slice(), [(_, true, text)] if text.contains("path: \"captures/take-1.trace\"")) && project.join("captures/take-1.trace").is_file(),
            "the take is saved beside the project as its first: {saved:?}");
        call(&mut host, &mut cx, &mut answers, "elec.capture.open", &[("path", "captures/take-1.trace")], 21);
        until(&mut host, &mut cx, &mut answers, "the trace's opening", &answered(21));
        let opened = answers_of(&answers, 21);
        let shown = |cx: &Cx| cx.get_global_ref::<ElecLive>().and_then(|live| live.opened.as_ref().map(|o| (o.path.clone(), o.layout.channels.len(), o.store.len())));
        assert!(matches!(opened.as_slice(), [(_, true, text)] if text.contains("channels: [\"")), "the opening answers once with the trace's lanes: {opened:?}");
        assert!(shown(&cx).is_some_and(|(path, lanes, samples)| path == "captures/take-1.trace" && lanes > 0 && samples > 1), "the Scope shows the saved take: {:?}", shown(&cx));
        // the take is a capture the AI reads as it reads a capture of the run
        let take = opened[0].2.split("capture: \"").nth(1).and_then(|rest| rest.split('"').next()).unwrap_or_else(|| panic!("the opening names its capture: {opened:?}")).to_string();
        call(&mut host, &mut cx, &mut answers, "elec.measure", &[("capture", &take), ("what", "max")], 24);
        until(&mut host, &mut cx, &mut answers, "the take's measure", &answered(24));
        assert!(matches!(answers_of(&answers, 24).as_slice(), [(_, true, text)] if text.contains("value: ")), "the opened take measures: {:?}", answers_of(&answers, 24));
        call(&mut host, &mut cx, &mut answers, "elec.capture.close", &[], 22);
        until(&mut host, &mut cx, &mut answers, "Back to live", &answered(22));
        assert!(matches!(answers_of(&answers, 22).as_slice(), [(_, true, text)] if text.contains("closed: \"captures/take-1.trace\"")) && shown(&cx).is_none(),
            "Back to live shows the run again: {:?}", answers_of(&answers, 22));
        call(&mut host, &mut cx, &mut answers, "elec.capture.open", &[("path", "../take-1.trace")], 23);
        until(&mut host, &mut cx, &mut answers, "a path out of the captures", &answered(23));
        assert!(matches!(answers_of(&answers, 23).as_slice(), [(_, false, _)]) && shown(&cx).is_none(), "a path out of the project's captures is refused");
        let _ = std::fs::remove_dir_all(&project);

        call(&mut host, &mut cx, &mut answers, "elec.sim.pause", &[], 5);
        assert!(matches!(answers_of(&answers, 5).as_slice(), [(5, true, _)]) && host.sim.as_ref().is_some_and(|sim| !sim.status().playing),
            "Pause answers once and holds the bench");
    }

    #[test]
    fn microphone_and_network_actions_use_the_running_board() {
        use crate::elec_mic::MicPlayback;
        use fab_elec_mcu_cosim::{net::{self, Arrival}, FwState};
        use makepad_script::syntax::{parse_value, Node};
        use std::path::Path;

        fn pump(host: &mut ElecHost, mic: &mut MicPlayback, cx: &mut Cx, mut event: Event, project: Option<&Path>) {
            loop {
                let actions = cx.capture_actions(|cx| {
                    host.event(cx, &event);
                    mic.handle_event(cx, &event, host.sim_mut(), 0, project);
                });
                if actions.is_empty() { break; }
                event = Event::Actions(actions);
            }
        }
        fn field<'a>(node: &'a Node, key: &str) -> &'a Node {
            &node.field(key).unwrap_or_else(|| panic!("the answer includes {key}")).value
        }
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        crate::chat::register_elec_actions();
        let mut docs: fab_model::Docs = fab_elec_fixtures::docs("handheld").unwrap().docs().iter()
            .filter(|doc| doc.is_file()).map(|doc| (doc.name.clone(), doc.text.clone())).collect();
        docs.insert("handheld.fw.splash".into(), Arc::from(
            "let rx = mic(16000, 20, fn() {})\nlet conn = net(net_websocket, 2, 32, fn() {})\nfn setup() { net_open(conn) }"));
        docs.insert("handheld.bench.splash".into(), Arc::from(r#"
bench("board", {circuit: "handheld"}, fn(b, c) {
    b.supply(c.net("VBUS"), {v: 5V})
    b.firmware(c.mcu, "handheld.fw.splash", {})
    b.net(c.mcu, 0, {})
})"#));
        let mut host = ElecHost::start(&mut cx, 0, None, Arc::new(docs), Arc::default(), Arc::default(), Arc::default());
        let mut mic = MicPlayback::default();
        pump(&mut host, &mut mic, &mut cx, Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::Play))]), None);
        let (log, status) = loop {
            pump(&mut host, &mut mic, &mut cx, Event::Signal, None);
            if let Some(fw) = cx.get_global_ref::<ElecLive>().and_then(|l| l.sim.firmware.as_ref()) {
                assert!(fw.failed.is_none() && fw.problem.is_none(), "the board fixture compiles: {:?} {:?}", fw.failed, fw.problem);
            }
            // The board ready on the run that stays: hearing the board's speaker starts the run
            // over at the audio rate, and a board a loaded box saw ready on the run before was gone
            // before its WAV could play.
            let stays = host.sim.as_ref().is_some_and(|sim| sim.restart_pending().is_none() && sim.status().sample_rate == sim.sample_rate());
            if let Some(state) = host.sim.as_ref().filter(|_| stays).and_then(SimHost::values).and_then(|v| v.co.as_ref()).and_then(|co| co.get::<FwState>()) {
                if let Some(status) = state.net.as_ref().filter(|n| n.conns.iter().any(|c| c.state == net::READY)) {
                    break (state.net_log.clone().expect("the ready board publishes its input log"), status.clone());
                }
            }
            host.assert_plays_on("the board reaches its echo endpoint");
            std::thread::sleep(Duration::from_millis(1));
        };

        let mut id = 0;
        let mut call = |name: &str, args: &[(&str, &str)], project: Option<&Path>| {
            id += 1;
            let args = args.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            let actions = cx.capture_actions(|cx| host.run_action(cx, name, args, By::Ai { turn: 0, call: id }, Some(id)));
            pump(&mut host, &mut mic, &mut cx, Event::Actions(actions), project);
            loop {
                let answers = host.take_answers();
                if !answers.is_empty() {
                    assert_eq!(answers.len(), 1, "{name} answers once");
                    let (answered, ok, text) = answers.into_iter().next().unwrap();
                    assert_eq!(answered, id, "{name} answers its own call");
                    break (ok, text);
                }
                host.assert_plays_on(name);
                std::thread::sleep(Duration::from_millis(1));
                pump(&mut host, &mut mic, &mut cx, Event::Signal, project);
            }
        };
        let record = |ms: u64, arrival| {
            let ns = log.lock().unwrap().record(ms * 1_000_000 - 1, arrival);
            assert_eq!(ns, ms * 1_000_000, "the scripted arrival has its board time");
        };
        let (c, gen) = (0, 7);
        let prefix = format!("a\r\n{}", "é".repeat(117));
        record(10, Arrival::Opened { c, gen });
        record(11, Arrival::Message { c, gen, binary: false, bytes: format!("{prefix}tail").into_bytes() });
        record(12, Arrival::Message { c, gen, binary: true, bytes: (0xf6..=0xff).collect() });
        let (ok, first) = call("elec.sim.net", &[], None);
        assert!(ok && first.contains("a\\r\\n"), "the text preview escapes line breaks: {first}");
        let page = parse_value(&first).unwrap();
        let next = field(&page, "next").number().unwrap() as usize;
        assert_eq!(next, 3, "the default page starts at zero and consumes the three arrivals");
        let entries = field(&page, "arrivals").items().unwrap();
        assert_eq!(entries.len(), 3, "the first page contains exactly the logged arrivals");
        assert_eq!(field(&entries[1], "text").string(), Some(prefix.as_str()), "the text prefix counts Unicode characters");
        assert_eq!(field(&entries[2], "length").number(), Some(10.0), "binary keeps its full byte count");
        assert_eq!(field(&entries[2], "hex").string(), Some("f6f7f8f9fafbfcfd"), "binary shows only its first eight bytes");
        assert_eq!(field(&page, "up").number(), Some(status.up as f64), "upstream count comes from the host");
        assert_eq!(field(&page, "down").number(), Some(status.down as f64), "downstream count comes from the host");
        assert!(first.contains("connections: [{c: 0, state: @ready, code: 0, detail: 0}]"), "the host reports the ready connection");
        for key in ["bytes_up", "bytes_down"] { assert_eq!(field(&page, key).number(), Some(0.0), "{key} counts host data"); }

        record(13, Arrival::Taken { c, gen, bytes: 440 });
        record(14, Arrival::Ended { c, gen, code: net::code::RESET, detail: 19 });
        let (ok, second) = call("elec.sim.net", &[("from", &next.to_string())], None);
        assert!(ok, "the next cursor reads the later arrivals: {second}");
        let second = parse_value(&second).unwrap();
        let later = field(&second, "arrivals").items().unwrap();
        assert_eq!(later.len(), 2, "the second page omits every previously returned arrival");
        assert_eq!(field(&second, "next").number(), Some(5.0), "the cursor follows the last arrival");
        assert_eq!(field(&later[0], "bytes").number(), Some(440.0), "taken reports its byte count");
        assert_eq!(field(&later[1], "code").string(), Some("reset"), "ended reports its code text");
        assert_eq!(field(&later[1], "detail").number(), Some(19.0), "ended reports its detail");
        for ((index, row), kind) in entries.iter().chain(later).enumerate().zip(["opened", "message", "message", "taken", "ended"]) {
            assert_eq!(field(row, "kind").name(), Some(kind), "arrival {index} keeps log order");
            assert_eq!(field(row, "ms").number(), Some((10 + index) as f64), "arrival {index} has board milliseconds");
            assert_eq!(field(row, "c").number(), Some(f64::from(c)), "arrival {index} identifies the connection");
            assert_eq!(field(row, "gen").number(), Some(f64::from(gen)), "arrival {index} identifies the attempt");
        }

        for ms in 20..60 {
            record(ms, Arrival::Message { c, gen, binary: false, bytes: "🎤".repeat(120).into_bytes() });
        }
        let mut from = 5;
        while from < 45 {
            let (ok, text) = call("elec.sim.net", &[("from", &from.to_string())], None);
            assert!(ok && text.len() <= makepad_ai_services::wire::MAX_RESULT_BYTES, "the log page fits the tool reply");
            let page = parse_value(&text).expect("a full page ends on a whole arrival");
            let rows = field(&page, "arrivals").items().unwrap();
            let next = field(&page, "next").number().unwrap() as usize;
            assert!(!rows.is_empty() && next == from + rows.len(), "every page advances by the arrivals returned");
            if from == 5 { assert!(next < 45, "the backlog needs more than one reply"); }
            for (i, row) in rows.iter().enumerate() {
                assert_eq!(field(row, "ms").number(), Some((15 + from + i) as f64), "paging preserves every arrival in order");
            }
            from = next;
        }
        assert_eq!(from, 45, "the last page reaches the end of the backlog");

        let dir = std::env::temp_dir().join(format!("fab-board-mic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.join("board.fab");
        let absolute = dir.join("voice.wav");
        for (file, saved, why) in [(absolute.to_str().unwrap(), Some(project.as_path()), "absolute"),
            ("voice/../other.wav", Some(project.as_path()), ".."), ("voice.wav", None, "Save the project")] {
            let (ok, text) = call("elec.sim.mic", &[("file", file)], saved);
            assert!(!ok && text.contains(why), "the microphone refuses {file} with its reason: {text}");
        }
        let (ok, text) = call("elec.sim.mic", &[("file", "missing.wav")], Some(&project));
        assert!(!ok && text.contains("Cannot load") && text.contains("missing.wav"), "a failed pool read answers the call: {text}");
        std::fs::write(&absolute, makepad_ai_hub::wav::encode_wav_pcm16_mono(&[0.5; 32], 16000)).unwrap();
        let (ok, text) = call("elec.sim.mic", &[("file", "voice.wav")], Some(&project));
        assert!(ok && text.contains("playing: true"), "the converted project WAV reaches the board: {text}");
        std::fs::remove_file(&absolute).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    /// The Firmware pane's typing through the host (E3b), with the pane's own model. The host
    /// answers every edit: one made for a load an outside change replaced is refused, explicitly
    /// and under its tag, and the person's typing goes again on the new load. Edits go one at a
    /// time; changes close together are one undo step; the plate gets the typed text. Another
    /// writer's change elsewhere and the person's typing both end up in the document; where they
    /// meet, the typing is kept in the editor until the person keeps it. Typing while the bed is
    /// changing waits in the host and applies once edits are taken again.
    #[test]
    fn typed_firmware_reaches_its_document_through_the_host() {
        use fab_elec_view::firmware::FirmwareShown;
        const FW: &str = "let led = output(PD6)\nfn setup() { write(led, high) }\n";
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let bed: Arc<fab_model::Docs> = Arc::new([
            ("ledctl.ckt.splash", include_str!("../../elec/lang/stock/ledctl.ckt.splash")),
            ("ledctl.pcb.splash", include_str!("../../elec/lang/stock/ledctl.pcb.splash")),
            ("blink.fw.splash", FW),
        ].into_iter().map(|(file, text)| (file.to_string(), Arc::<str>::from(text))).collect());
        let mut host = ElecHost::start(&mut cx, 1, None, bed.clone(), Arc::default(), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let idle = |host: &mut ElecHost, cx: &mut Cx, what: &str| {
            let deadline = Instant::now() + HANG_GUARD;
            loop {
                host.event(cx, &Event::Signal);
                if !host.busy() && host.driver.snap().is_some() {
                    return;
                }
                assert!(Instant::now() < deadline, "{what}: the engine reaches idle with a snapshot");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        // The pane as it follows the host: its update with the shown snapshot's documents.
        let benches = Arc::new(vec![]);
        let fw = Arc::new(fab_elec_view::live::sim::FwLive { doc: "blink.fw.splash".into(), ..Default::default() });
        let look = |shown: &mut FirmwareShown, host: &ElecHost| {
            let snap = host.driver.snap().expect("the host shows a snapshot");
            shown.update(Some(&fw), &benches, snap.docs.as_ref(), snap.last_refusal.as_ref()).expect("the documents or the refusal changed")
        };
        let doc_text = |host: &ElecHost| {
            let snap = host.driver.snap().expect("the host shows a snapshot");
            let text = snap.docs.as_ref().and_then(|docs| docs.texts.iter().find(|text| text.name == "blink.fw.splash"))
                .expect("the firmware document is in the engine's documents");
            (text.doc, text.rev, text.text.to_string())
        };
        let tag_of = |edit: &ViewAction| match edit {
            ViewAction::Text { tag, .. } => *tag,
            other => panic!("typing is a text action: {other:?}"),
        };
        let base_of = |edit: &ViewAction| match edit {
            ViewAction::Text { base_rev, .. } => *base_rev,
            other => panic!("typing is a text action: {other:?}"),
        };
        // Another writer's edit of the firmware, addressed to what it read.
        let writer = |doc, base_rev, from: &str, to: &str| ViewAction::Text {
            doc, base_rev, edits: vec![fab_elec_design::TextEdit::trimmed(doc, from, to)], group: None,
            label: "another writer".into(), tag: fab_elec_view::snapshot::next_tag(),
        };
        idle(&mut host, &mut cx, "loaded");
        let mut shown = FirmwareShown::default();
        let (_, first_rev, _) = doc_text(&host);
        assert_eq!(look(&mut shown, &host).load.map(|(_, text)| text.to_string()), Some(FW.to_string()), "the pane loads the firmware");

        // An outside change restarts the engine while an edit made for its first load is sent.
        let early = FW.replace("high", "low");
        let sent = shown.typed(0.0, || early.clone()).expect("a change goes to the engine");
        let mut outside = (*bed).clone();
        outside.insert("ledctl.ckt.splash".into(), Arc::from(format!("{}\n// outside\n", bed["ledctl.ckt.splash"])));
        host.reload(&mut cx, 1, None, Arc::new(outside), Arc::default());
        let tag = tag_of(&sent);
        host.act(&mut cx, sent);
        idle(&mut host, &mut cx, "outside change");
        let (doc, loaded_rev, text) = doc_text(&host);
        assert_eq!(text, FW, "the edit made for the first load does not apply to the new one");
        assert!(loaded_rev > first_rev, "the new load's revisions start above the first load's");
        let refusal = host.driver.snap().and_then(|snap| snap.last_refusal.clone()).expect("the host answers the edit");
        assert!(refusal.op == "text" && refusal.sample == Some(tag) && refusal.text.contains("earlier load"),
            "the answer is an explicit refusal of that edit, by kind and tag: {refusal:?}");
        let up = look(&mut shown, &host);
        assert_eq!((up.load.map(|(_, text)| text.to_string()), up.kept), (Some(early.clone()), false),
            "the pane reads the new load with the person's typing moved onto it");
        assert!(shown.sends(), "the typing goes again");
        let again = shown.typed(1.0, || early.clone()).expect("the moved typing goes as the next edit");
        assert_eq!(base_of(&again), loaded_rev, "on the new load's revision");
        host.act(&mut cx, again);
        idle(&mut host, &mut cx, "typing on the new load");
        assert_eq!(doc_text(&host).2, early, "typed input is not lost across the restart");
        assert!(look(&mut shown, &host).load.is_none(), "the pane holds the engine's text");

        // One edit on the way at a time; changes close together are one undo step.
        let (_, rev, _) = doc_text(&host);
        let one = early.replace("setup", "start");
        let first = shown.typed(10.0, || one.clone()).expect("a change goes to the engine");
        assert_eq!(base_of(&first), rev, "it addresses the revision the pane holds");
        host.act(&mut cx, first);
        let two = one.replace("low", "high");
        assert!(shown.typed(10.2, || two.clone()).is_none(), "a change while the first is on the way waits");
        idle(&mut host, &mut cx, "first change");
        assert_eq!(doc_text(&host), (doc, rev + 1, one.clone()), "the typed text reaches the document, one revision on");
        let step = host.undo_step();
        assert!(look(&mut shown, &host).load.is_none() && shown.sends(), "the first applied: the waiting change goes");
        let next = shown.typed(10.4, || two.clone()).expect("the waiting change goes");
        assert_eq!(base_of(&next), rev + 1, "it addresses the first change's revision");
        host.act(&mut cx, next);
        idle(&mut host, &mut cx, "second change");
        assert_eq!(doc_text(&host).2, two, "both changes are in the document");
        assert!(step.is_some() && host.undo_step() == step, "changes close together merge into one undo step");
        assert!(look(&mut shown, &host).load.is_none(), "the pane holds the engine's text");
        let write = host.take_docs().expect("typed firmware hands the plate its documents");
        assert_eq!(write.docs.get("blink.fw.splash").map(|text| text.as_ref()), Some(two.as_str()), "the plate gets the typed firmware");

        // Another writer changes another part first: the pane's edit is refused, its typing
        // moves onto the new text and goes again; both changes end up in the document.
        let (_, rev, text) = doc_text(&host);
        let mine = text.replace("start", "begin");
        let theirs = text.replace("PD6", "PD7");
        let pane = shown.typed(20.0, || mine.clone()).expect("a change goes to the engine");
        host.act(&mut cx, writer(doc, rev, &text, &theirs));
        host.act(&mut cx, pane);
        idle(&mut host, &mut cx, "another writer elsewhere");
        assert_eq!(doc_text(&host).2, theirs, "the other writer's change came first; the pane's was refused");
        let both = theirs.replace("start", "begin");
        let up = look(&mut shown, &host);
        assert_eq!((up.load.map(|(_, text)| text.to_string()), up.kept), (Some(both.clone()), false),
            "the pane shows the other writer's change with the person's typing in it");
        let moved = shown.typed(20.1, || both.clone()).expect("the moved typing goes");
        host.act(&mut cx, moved);
        idle(&mut host, &mut cx, "the moved typing");
        assert_eq!(doc_text(&host).2, both, "both changes are in the document");
        assert!(look(&mut shown, &host).load.is_none(), "the pane holds the engine's text");

        // Where the two changes meet, the typing is kept in the editor and the pane says so;
        // it goes over the document's text once the person keeps it.
        let (_, rev, text) = doc_text(&host);
        let mine = text.replace("high", "low");
        let theirs = text.replace("high", "off");
        let pane = shown.typed(30.0, || mine.clone()).expect("a change goes to the engine");
        host.act(&mut cx, writer(doc, rev, &text, &theirs));
        host.act(&mut cx, pane);
        idle(&mut host, &mut cx, "another writer at the same place");
        assert_eq!(doc_text(&host).2, theirs, "the other writer's change is in the document");
        let up = look(&mut shown, &host);
        assert!(up.load.is_none() && up.kept && up.status.contains("Not in the document") && up.status.contains("blink.fw.splash"),
            "the editor keeps the typing and the pane says it is not in the document: {up:?}");
        assert!(!shown.sends() && shown.typed(30.5, || mine.clone()).is_none(), "kept typing waits for the person");
        let kept = shown.keep_mine(31.0).expect("keeping it sends it");
        assert_eq!(base_of(&kept), rev + 1, "over the document's text as it is");
        host.act(&mut cx, kept);
        idle(&mut host, &mut cx, "the kept typing");
        assert_eq!(doc_text(&host).2, mine, "the person's typing is in the document");
        let up = look(&mut shown, &host);
        assert!(up.load.is_none() && !up.kept, "the pane holds the engine's text and keeps nothing aside");

        // While the bed is changing, typing waits in the host; it applies once edits are taken.
        host.set_settled(false);
        let late = mine.replace("PD7", "PD5");
        let pane = shown.typed(40.0, || late.clone()).expect("a change goes to the engine");
        host.act(&mut cx, pane);
        idle(&mut host, &mut cx, "the bed changing");
        assert_eq!(doc_text(&host).2, mine, "no edit is taken while the bed changes");
        host.set_settled(true);
        idle(&mut host, &mut cx, "edits taken again");
        assert_eq!(doc_text(&host).2, late, "the waiting typing applies once edits are taken");

        // The AI reads the documents and changes the firmware's text as the pane's typing does
        // (`fab.elec_text`). No bench runs this firmware, so nothing here builds it: the change
        // goes in unchecked and the answer says so, never as a failed build.
        use fab_elec_host::doc_actions::TextChange;
        crate::chat::register_elec_actions();
        let read = |host: &mut ElecHost, cx: &mut Cx, name: &str, args: &[(&str, &str)], id: u64| {
            host.run_action(cx, name, args.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), By::Ai { turn: 0, call: id }, Some(id));
            let deadline = Instant::now() + HANG_GUARD;
            loop {
                if let Some((_, ok, text)) = host.take_answers().into_iter().find(|answer| answer.0 == id) {
                    return (ok, text);
                }
                assert!(Instant::now() < deadline, "{name} is answered");
                std::thread::sleep(Duration::from_millis(1));
                host.event(cx, &Event::Signal);
            }
        };
        let (_, rev, text) = doc_text(&host);
        let (ok, list) = read(&mut host, &mut cx, "elec.doc.list", &[], 50);
        assert!(ok && list.contains(&format!("{{name: \"blink.fw.splash\" kind: firmware rev: {rev} lines: 2}}")), "the list names the firmware with its rev: {list}");
        let (ok, page) = read(&mut host, &mut cx, "elec.doc.read", &[("doc", "blink.fw.splash")], 51);
        assert!(ok && page.contains(&format!("rev: {rev}")) && page.contains("text: \"1\\tlet led = output(PD5)\\n2\\tfn begin()"), "the read numbers the lines: {page}");
        let replace = |pairs: &[(&str, &str)]| TextChange::Replace(pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect());
        let step = host.undo_step();
        let (ok, answer, cues) = ai_text(&mut host, &mut cx, "blink.fw.splash", rev - 1, replace(&[("PD5", "PD4")]), 52);
        assert!(!ok && answer.contains(&format!("it is at rev {rev} now")) && cues.is_empty(), "a stale rev is refused with the new one: {answer}");
        let (ok, answer, _) = ai_text(&mut host, &mut cx, "blink.fw.splash", rev, replace(&[("PD9", "PD4")]), 53);
        assert!(!ok && answer.contains("edit 1") && doc_text(&host).2 == text, "an old not in the text commits nothing: {answer}");
        let (ok, answer, cues) = ai_text(&mut host, &mut cx, "blink.fw.splash", rev, replace(&[("low", "high"), ("PD5", "PD4"), ("begin", "setup")]), 54);
        let three = "let led = output(PD4)\nfn setup() { write(led, high) }\n";
        assert!(ok && answer.contains(&format!("rev: {}", rev + 1)) && answer.contains("lines: [[1, 1], [2, 2], [2, 2]]"), "three replacements commit once: {answer}");
        assert!(answer.contains("compiled: false") && answer.contains("not compiled") && !answer.contains("error"), "an unchecked change says so: {answer}");
        assert_eq!(doc_text(&host), (doc, rev + 1, three.to_string()), "the three replacements are in the document, one revision on");
        assert!(matches!(cues.as_slice(), [cue] if cue.origin == EditOrigin::Ai && cue.editors == vec![ElecEditor::Firmware]
            && cue.lines == vec![("blink.fw.splash".to_string(), 0..2)] && cue.label == "Edit blink.fw.splash"),
            "one AI cue on the Firmware pane over the edited lines: {cues:?}");
        assert!(host.undo_step() != step, "the call is a step of its own");
        host.undo(&mut cx);
        idle(&mut host, &mut cx, "undo of the AI's change");
        assert_eq!(doc_text(&host).2, text, "one undo takes back all three replacements");
        assert_eq!(host.undo_step(), step, "the step before it is the newest again");
        // The circuit's text is the AI's too, evaluated before it is committed: a change that adds
        // a mistake commits nothing and says where it is; a board's text stays the actions'.
        let circuit_rev = |host: &ElecHost| host.driver.snap().and_then(|snap| snap.docs.as_ref()?.texts.iter()
            .find(|text| text.name == "ledctl.ckt.splash").map(|text| text.rev)).expect("the circuit document is in the engine's documents");
        let rev = circuit_rev(&host);
        let (ok, answer, cues) = ai_text(&mut host, &mut cx, "ledctl.ckt.splash", rev, replace(&[("let boot_r = e.r(10kohm", "let boot_r = e.r(ten_kohm")]), 55);
        assert!(!ok && answer.contains("does not evaluate") && answer.contains("doc: \"ledctl.ckt.splash\", line: 92, col: 34") && cues.is_empty(),
            "circuit text with a mistake commits nothing and says where it is: {answer}");
        assert_eq!(circuit_rev(&host), rev, "the refused change leaves the circuit's revision");
        let (ok, answer, cues) = ai_text(&mut host, &mut cx, "ledctl.ckt.splash", rev, replace(&[("let boot_r = e.r(10kohm", "let boot_r = e.r(22kohm")]), 56);
        assert!(ok && answer.contains("evaluated: true") && answer.contains(&format!("rev: {}", rev + 1)) && !answer.contains("compiled"),
            "circuit text that evaluates is committed: {answer}");
        assert!(matches!(cues.as_slice(), [cue] if cue.origin == EditOrigin::Ai && cue.lines == vec![("ledctl.ckt.splash".to_string(), 91..92)]),
            "one AI cue over the edited line: {cues:?}");
        let (ok, answer, _) = ai_text(&mut host, &mut cx, "ledctl.pcb.splash", 0, replace(&[("a", "b")]), 57);
        assert!(!ok && answer.contains("board document"), "a board's text stays the actions': {answer}");
    }

    #[test]
    fn step_set_accepts_json_array_and_refuses_bad_string_with_shape_guidance() {
        use makepad_strict_json::{obj, s, Value};
        let propose = |value: &Value| {
            let args = [("slot".into(), "requirements".into()), ("label".into(), "Draft".into()),
                ("edits".into(), crate::splash_arg(value))];
            step_set(&args, None)
        };
        let docs = [("a.req.splash", "brief(\"a\")\n"), ("b.req.splash", "wish(\"b\")\n")];
        let rows = docs.map(|(name, text)| obj(vec![("doc", s(name)), ("op", s("create")), ("text", s(text))]));
        let two = Value::Arr(rows.to_vec());
        for (value, expected) in [(Value::Arr(vec![rows[0].clone()]), &docs[..1]), (s(two.to_json()), &docs[..]), (two, &docs[..])] {
            let (_, _, set) = propose(&value).expect("native arrays and strings containing a strict JSON array must be accepted");
            assert_eq!(set.len(), expected.len(), "each supplied edit must produce one document change");
            for (edit, &(doc, contents)) in set.iter().zip(expected) {
                assert!(matches!(edit, DocSet::Add { name, text } if name == doc && text.as_ref() == contents),
                    "the create for {doc} must preserve its operation, selection order and exact text");
            }
        }

        let refusal = |text| propose(&s(text)).err().expect("invalid edits must be refused");
        for text in [
            r#"[{"doc":"a.req.splash","op":"create","text":""} {"doc":"b.req.splash","op":"create","text":""}]"#,
            r#"[{"doc":"device.req.splash","op":"replace","text":"brief("x") {max: [60mm 40mm]}"}]"#,
            r#"[(doc: "device.req.splash" op: "replace" text: "brief(\"x\") {max: [60mm 40mm]}"}]"#,
            r#"[{doc: "device.req.splash" op: "create" text: "wish(\"x\")"}]"#,
            "hello",
        ] {
            let err = refusal(text);
            assert!(err.strip_prefix(&format!("{EDITS_SHAPE} (")).and_then(|s| s.strip_suffix(')')).is_some_and(|detail| !detail.is_empty()),
                "invalid JSON must explain the expected shape and give a parser detail for {text}: {err}");
        }
        for text in [r#""hello""#, r#"{"doc":"a.req.splash","op":"create","text":""}"#] {
            assert_eq!(refusal(text), EDITS_SHAPE, "valid JSON outside an array must get the shape guidance for {text}");
        }
        assert_eq!(refusal("[]"), format!("{EDITS_SHAPE}: array is empty"), "an empty edit list must explain that an edit is required");
        assert_eq!(refusal("[1]"), format!("edit 1: {EDITS_SHAPE}"), "a non-object item must identify its edit number");
    }

    #[test]
    fn step_actions_report_verification_and_only_the_review_press_commits() {
        use crate::journal::{self, Plate};
        use makepad_script::syntax::{parse_value, Node};
        use makepad_strict_json::{obj, s, Value};

        fn field<'a>(row: &'a Node, name: &str) -> &'a Node {
            &row.field(name).unwrap_or_else(|| panic!("the reply contains {name}")).value
        }
        fn assert_verdict(row: &Node, verdict: &ReqSummary) {
            let summary = field(row, "requirements");
            for (key, count) in [("pass", verdict.pass), ("fail", verdict.fail), ("unknown", verdict.unknown), ("waived", verdict.waived)] {
                assert_eq!(field(summary, key).number(), Some(count as f64), "the tool reports the strip's {key} count");
            }
            for (key, details) in [("failures", &verdict.failures), ("unjudged", &verdict.unjudged)] {
                let rows = field(summary, key).items().expect("requirement details are a list");
                assert!(rows.iter().map(|r| (field(r, "name").string(), field(r, "why").string()))
                    .eq(details.iter().map(|(name, why)| (Some(name.as_str()), Some(why.as_str())))),
                    "{key} carries every requirement's name and reason from the strip in order");
            }
        }
        fn answer(host: &mut ElecHost, cx: &mut Cx, id: u64, ok: bool) -> Node {
            idle(host, cx, "proposal action");
            let answers = host.take_answers();
            let [(call, success, text)] = answers.as_slice() else { panic!("the action answers exactly once: {answers:?}") };
            assert_eq!((*call, *success), (id, ok), "the originating call gets its actual verification or read result: {text}");
            parse_value(text).expect("the tool answer is a Splash value")
        }
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        crate::chat::register_elec_actions();
        let root = journal::test_dir();
        let dir = root.join("journal");
        let circuit = "probe.ckt.splash";
        let ports = (0..=EDIT_FINDINGS).map(|i| format!("io{i}: e.port(@in)")).collect::<Vec<_>>().join(" ");
        let before = format!("use mod.elec.*\nlet e = mod.elec\nlet gnd = e.net({{name: \"GND\" kind: @ground}})\n\
            let header = e.block({{name: \"Header\" planned: true ports: {{{ports}}}}})\nlet connector = header({{}})\n");
        let docs = Arc::new([(circuit.into(), Arc::from(before.as_str()))].into_iter().collect());
        let plate = Plate::testing(&dir, "probe.fab.splash", &docs);
        let mut host = ElecHost::open(&mut cx, Some(plate.clone()), 1, None, docs, Arc::default(), Arc::default(), Arc::default());
        idle(&mut host, &mut cx, "load the circuit");
        let journal_rows = || {
            while plate.pending() != 0 { std::thread::yield_now(); }
            journal::read_rows(&dir).expect("the written call and effect rows can be read")
        };
        let kind = |r: &Value, k: &str| r.get("kind").and_then(Value::as_str) == Some(k);
        let ai = |call| By::Ai { turn: 7, call };
        let propose = |host: &mut ElecHost, cx: &mut Cx, slot: &str, edits, id| {
            let args = vec![("slot".into(), slot.into()), ("label".into(), "Probe stage".into()),
                ("edits".into(), crate::splash_arg(&Value::Arr(edits)))];
            host.run_action(cx, step_actions::PROPOSE.name, args, ai(id), Some(id));
        };
        let edit = |doc, op, text| obj(vec![("doc", s(doc)), ("op", s(op)), ("text", s(text))]);
        let after = before.replace("GND", "Ground");
        let brief = "brief.req.splash";
        let requirements = "require(\"two layers\", board(\"probe\").layers, {max: 2})\nrequire(\"print time\", print.time, {max: 3h})\n";
        propose(&mut host, &mut cx, "schematic", vec![edit(brief, "create", requirements), edit(circuit, "replace", &after)], 1);
        while host.driver.snap().unwrap().proposals.is_empty() {
            host.event(&mut cx, &Event::Signal);
            assert!(host.answers.is_empty(), "verification must publish the checking documents before answering the tool");
            std::thread::yield_now();
        }
        let arriving = &host.driver.snap().unwrap().proposals[0];
        let id = arriving.id;
        assert!(arriving.state == ProposalState::Checking && arriving.docs.len() == 2 && arriving.checks.is_none()
            && arriving.by == ProposalAuthor::Local(ai(1)), "the two-document AI proposal appears before its check is delivered");
        assert!(host.take_answers().is_empty(), "the pending verification has no tool reply");
        let ready = answer(&mut host, &mut cx, 1, true);
        let listed = &host.driver.snap().unwrap().proposals[0];
        assert!(field(&ready, "state").string() == Some("ready") && field(&ready, "id").number() == Some(id.0 as f64)
            && field(&ready, "shown").number() == Some(listed.shown as f64), "the verified reply names the shown candidate");
        let rows = field(&ready, "docs").items().unwrap();
        for (doc, added, removed) in [(brief, 2., 0.), (circuit, 1., 1.)] {
            let row = rows.iter().find(|row| field(row, "doc").string() == Some(doc)).expect("the reply counts each document");
            assert_eq!((field(row, "added").number(), field(row, "removed").number()), (Some(added), Some(removed)),
                "{doc} reports the planned lines added and removed");
        }
        let checks = listed.checks.as_ref().expect("the ready row has actual checks");
        let reported = field(&ready, "checks");
        let counts = field(reported, "counts").items().unwrap();
        assert!(counts.len() == checks.counts.len() && counts.iter().map(|r| field(r, "count").number().unwrap() as usize).sum::<usize>()
            == checks.counts.values().sum::<usize>() && field(reported, "pending").ident() == Some(if checks.pending { "true" } else { "false" }),
            "the verified reply carries the check counts and their pending signal");
        let verdict = listed.requirements.clone().expect("creating the brief publishes its verdict");
        assert!(verdict.pass == 1 && verdict.fail == 0 && verdict.unknown == 1
            && verdict.unjudged.iter().any(|(name, why)| name == "print time" && why == "not judged for a proposal"),
            "the two-layer board meets the layer limit while print time remains unjudged");
        assert_verdict(&ready, &verdict);

        let first_page = field(reported, "findings").items().unwrap();
        let next = field(reported, "next").number().unwrap() as usize;
        let expected_messages: Vec<_> = checks.findings.iter().map(|f| f.message.clone()).collect();
        assert_eq!((first_page.len(), next, field(reported, "total").number()), (EDIT_FINDINGS, EDIT_FINDINGS, Some((EDIT_FINDINGS + 1) as f64)),
            "propose must return the first 40 findings, the true total and the next offset");
        host.run_action(&mut cx, step_actions::LIST.name, vec![("findings_from".into(), next.to_string())], ai(2), Some(2));
        let list = answer(&mut host, &mut cx, 2, true);
        let [row] = field(&list, "proposals").items().unwrap() else { panic!("the list has the one pending proposal") };
        let last = field(row, "checks");
        let tail = field(last, "findings").items().unwrap();
        assert!(last.field("next").is_none() && field(last, "total").number() == field(reported, "total").number()
            && first_page.iter().chain(tail).map(|f| field(f, "message").string().unwrap()).eq(expected_messages.iter().map(String::as_str)),
            "following next must deliver every strip finding exactly once and end pagination");
        assert!(field(row, "id").number() == Some(id.0 as f64) && field(row, "state").string() == Some("ready")
            && field(row, "slot").string() == Some("schematic") && field(row, "label").string() == Some("Probe stage")
            && field(field(row, "author"), "kind").string() == Some("ai")
            && field(field(row, "author"), "call").number() == Some(1.), "list describes the ready proposal and its original AI caller");
        assert_verdict(row, &verdict);
        propose(&mut host, &mut cx, "firmware", vec![edit("probe.fw.splash", "create", "")], 3);
        let refused = answer(&mut host, &mut cx, 3, false);
        assert!(field(&refused, "error").string().unwrap().contains("firmware") && host.driver.snap().unwrap().proposals.len() == 1,
            "the firmware planning refusal explains itself and creates no row");

        let broken = before.replace("e.net", "unknown_device.net");
        propose(&mut host, &mut cx, "other", vec![edit(circuit, "replace", &broken)], 4);
        let refused = answer(&mut host, &mut cx, 4, false);
        let reason = field(&refused, "error").string().unwrap();
        host.run_action(&mut cx, step_actions::LIST.name, vec![], ai(5), Some(5));
        let list = answer(&mut host, &mut cx, 5, true);
        let unusable = field(&list, "proposals").items().unwrap().iter().find(|r| field(r, "slot").string() == Some("other")).unwrap();
        assert!(!reason.is_empty() && field(unusable, "state").string() == Some(&format!("not usable: {reason}")),
            "the unusable row preserves the verification mistake returned to the tool");

        let rows = journal_rows();
        assert!(host.undo_step().is_none() && rows.iter().all(|r| !kind(r, "effect")) && rows.iter().filter(|r| kind(r, "done")).count() == 5,
            "propose and list finish their journal calls without a document effect or undo entry");
        let shown = host.driver.snap().unwrap().proposals.iter().find(|p| p.id == id).unwrap().shown;
        host.act(&mut cx, ViewAction::ProposalDecision { id, shown, accept: true });
        idle(&mut host, &mut cx, "person accepts the stage");
        let rows = journal_rows();
        let effects: Vec<_> = rows.iter().filter(|r| kind(r, "effect")).collect();
        let [effect] = effects.as_slice() else { panic!("the person's Accept records exactly one effect") };
        let accept = rows.iter().find(|r| kind(r, "call") && r.get("action").and_then(Value::as_str) == Some("elec.step.accept"))
            .expect("the Review press binds its own journal call");
        assert!(host.undo_step().is_some() && effect.get("seq").and_then(Value::as_u64) == host.undo_step()
            && effect.get("call") == accept.get("id") && effect.get("changes").and_then(Value::as_arr).unwrap().len() == 2,
            "the single effect links both document edits and the undo step to the person's Accept");

        let copper = ["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"].map(|layer|
            format!(r#"{{copper: "{layer}" thickness: 0.035mm material: "copper"}}"#)).join(", ");
        let board = format!("board(\"probe\")\nstackup({{finish: @enig thickness: 1.6mm mask: #080 silk: #fff layers: [{copper}]}})\n");
        propose(&mut host, &mut cx, "layout", vec![edit("probe.pcb.splash", "create", &board)], 6);
        let layout = answer(&mut host, &mut cx, 6, true);
        let summary = field(&layout, "requirements");
        let failures = field(summary, "failures").items().unwrap();
        let [failure] = failures else { panic!("only the layer requirement fails on the four-layer proposal") };
        assert!(field(summary, "fail").number() == Some(1.) && field(failure, "name").string() == Some("two layers")
            && field(failure, "why").string().is_some_and(|why| why.starts_with('4') && why.contains("max 2")),
            "the board-only proposal names the inherited requirement, measured layers and broken bound");
        let held = host.driver.snap().unwrap().proposals.iter().find(|p| p.slot.as_ref() == "layout").unwrap();
        let verdict = held.requirements.clone().unwrap();
        assert_verdict(&layout, &verdict);
        host.run_action(&mut cx, step_actions::LIST.name, vec![], ai(7), Some(7));
        let list = answer(&mut host, &mut cx, 7, true);
        let layout_row = |r: &Node| field(r, "slot").string() == Some("layout");
        let row = field(&list, "proposals").items().unwrap().iter().find(|r| layout_row(r)).unwrap();
        assert_eq!(field(row, "shown").number(), field(&layout, "shown").number(), "list and propose identify the same failed verdict's revision");
        assert_verdict(row, &verdict);

        host.undo(&mut cx);
        idle(&mut host, &mut cx, "undo the whole stage");
        assert!(host.undo_step().is_none(), "one undo exhausts the accepted stage's history");
        propose(&mut host, &mut cx, "layout", vec![edit("probe.pcb.splash", "create", &board)], 8);
        let no_brief = answer(&mut host, &mut cx, 8, true);
        assert!(field(&no_brief, "state").string() == Some("ready") && no_brief.field("requirements").is_none(),
            "after Undo removes the only brief, the same board proposal has no requirements field");
        host.run_action(&mut cx, step_actions::LIST.name, vec![], ai(9), Some(9));
        let list = answer(&mut host, &mut cx, 9, true);
        let row = field(&list, "proposals").items().unwrap().iter().find(|r| layout_row(r)).unwrap();
        assert!(field(row, "id").number() == field(&no_brief, "id").number() && row.field("requirements").is_none(),
            "list omits requirements for the same verified proposal without a brief");
        drop(host);
        while plate.pending() != 0 { std::thread::yield_now(); }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A committed host removal reaches the saved plate, so reloading cannot resurrect the part.
    #[test]
    fn a_removed_part_document_stays_removed_after_save_and_reload() {
        let dir = std::env::temp_dir().join(format!("fab-elec-host-remove-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("plate.fab.splash");
        let part = "parts/local/C1.part.splash";
        let docs: Arc<fab_model::Docs> = Arc::new([
            ("ledctl.ckt.splash", include_str!("../../elec/lang/stock/ledctl.ckt.splash")),
            (part, include_str!("../../elec/fixtures/parts/avr/ATMEGA328P_TQFP32.part.splash")),
        ].into_iter().map(|(name, text)| (name.to_string(), Arc::<str>::from(text))).collect());
        let mut model = fab_model::FabModel::new("plate");
        model.set_docs(docs.clone());
        fab_model::project::save(&model, &path).expect("save the plate with its part document");
        let part_path = fab_model::project::elec_dir(&path).join(part);
        assert!(part_path.is_file(), "the part document starts on disk");

        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut host = ElecHost::start(&mut cx, 1, None, docs, Arc::default(), model.steps().clone(), model.logged().clone());
        let idle = |host: &mut ElecHost, cx: &mut Cx| {
            // The wait is for the engine's state; the deadline only stops a hung engine, as long
            // as the host's other engine waits allow.
            let deadline = Instant::now() + HANG_GUARD;
            loop {
                host.event(cx, &Event::Signal);
                if !host.busy() && host.driver.snap().is_some() {
                    return;
                }
                assert!(Instant::now() < deadline, "hang guard, not a timing check: the engine never reached idle with a snapshot (busy {}, snapshot {})",
                    host.busy(), host.driver.snap().is_some());
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        idle(&mut host, &mut cx);
        let snap = host.driver.snap().expect("the loaded engine has a snapshot");
        assert!(snap.design.unit_by_name("ledctl").is_some(), "the fixture documents evaluate");
        let base_rev = snap.docs.as_ref().expect("the engine retains the plate's documents").texts.iter()
            .find(|doc| doc.name == part).expect("the part is present before removal").rev;
        host.driver.push(Cmd::Docs {
            set: vec![DocSet::Remove { name: part.into(), base_rev }],
            label: "remove part document".into(), by: By::default(), ticket: None,
        });
        idle(&mut host, &mut cx);
        assert!(host.undo_step().is_some(), "the host commits the removal as an undoable step");
        let write = host.take_docs().expect("a committed removal hands out documents");
        assert!(!write.docs.contains_key(part), "the host's write omits the removed document");
        let (merged, assets) = merge_files(model.docs(), model.elec_assets(), &write.bases, &write.docs, &write.assets)
            .expect("the removal lands over the loaded plate");
        assert!(assets.is_none(), "removing a document leaves the plate's assets");
        model.set_docs(Arc::new(merged));
        fab_model::project::save(&model, &path).expect("save the host's removal");
        assert!(!part_path.exists(), "saving removes the part document from disk");
        let loaded = fab_model::project::load(&path, model.env()).expect("reload the saved plate");
        assert!(!loaded.docs().contains_key(part), "the host's removed document stays absent after reload");
        assert!(loaded.docs().contains_key("ledctl.ckt.splash"), "the circuit document still loads");
        std::fs::remove_dir_all(&dir).expect("remove the test project");
    }

    /// An import is one undo step on the plate too (4b3b): its write brings the part document and
    /// the importer's mesh bytes (the same allocation), undo takes both off the plate, so the
    /// saved plate keeps no orphan glb, and redo puts the same bytes back from the history. The
    /// engine's own asset writes never restart its history.
    #[test]
    fn an_undone_import_leaves_the_saved_plate_and_redo_brings_its_mesh_back() {
        use fab_elec_circuit::CircuitOp;
        use fab_elec_design::{AssetBytes, FileOp};
        let dir = std::env::temp_dir().join(format!("fab-elec-host-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("plate.fab.splash");
        let (part, mesh) = ("parts/test/T1.part.splash", "parts/test/T1.glb");
        let part_text = r#"let __test_t1_e = mod.elec
let __test_t1_f = mod.elec.f
let test_t1 = fn() {
    let e = __test_t1_e
    let f = __test_t1_f
    let existing = e.lookup("test:T1")
    if existing != nil { return existing }
    return e.define("test:T1", {
        kind: @resistor
        symbol: f.two_terminal([["1", @passive], ["2", @passive]])
        footprint: f.footprint({
            pads: [
                f.smd("1", [-0.5mm, 0mm], [0.5mm, 0.3mm], {shape: @rect rot: 0deg})
                f.smd("2", [0.5mm, 0mm], [0.5mm, 0.3mm], {shape: @rect rot: 0deg})
            ]
            body: [[-1mm, -0.5mm], [1mm, 0.5mm]]
            mount: @smd
        })
        body: {mesh: "T1.glb" offset: [0mm, 0mm, 0mm] rotation: [0deg, 0deg, 0deg] height: 0.5mm}
        pads: [["1", "1"], ["2", "2"]]
        prefix: "R"
        fields: {}
    })
}
test_t1()
"#;
        let docs: Arc<fab_model::Docs> = Arc::new([
            ("ledctl.ckt.splash", include_str!("../../elec/lang/stock/ledctl.ckt.splash")),
        ].into_iter().map(|(name, text)| (name.to_string(), Arc::<str>::from(text))).collect());
        let mut model = fab_model::FabModel::new("plate");
        model.set_docs(docs.clone());
        fab_model::project::save(&model, &path).expect("save the plate before the import");
        let elec = fab_model::project::elec_dir(&path);

        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut host = ElecHost::start(&mut cx, 1, None, docs, Arc::default(), model.steps().clone(), model.logged().clone());
        let idle = |host: &mut ElecHost, cx: &mut Cx| {
            // The wait is for the engine's state; the deadline only stops a hung engine, as long
            // as the host's other engine waits allow.
            let deadline = Instant::now() + HANG_GUARD;
            loop {
                host.event(cx, &Event::Signal);
                if !host.busy() && host.driver.snap().is_some() {
                    return;
                }
                assert!(Instant::now() < deadline, "hang guard, not a timing check: the engine never reached idle with a snapshot (busy {}, snapshot {})",
                    host.busy(), host.driver.snap().is_some());
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        // What the model worker does with a write, then the status that follows it, then a save.
        let land = |host: &mut ElecHost, model: &mut fab_model::FabModel, cx: &mut Cx, what: &str| {
            let write = host.take_docs().unwrap_or_else(|| panic!("{what} hands the plate its files"));
            let (merged, assets) = merge_files(model.docs(), model.elec_assets(), &write.bases, &write.docs, &write.assets)
                .unwrap_or_else(|| panic!("{what} lands over the plate"));
            model.set_docs(Arc::new(merged));
            if let Some(assets) = assets {
                model.set_elec_assets(Arc::new(assets));
            }
            host.docs_landed(1, &write.docs);
            host.reload(cx, 1, None, model.docs().clone(), model.elec_assets().clone());
            fab_model::project::save(model, &path).unwrap_or_else(|e| panic!("save after {what}: {e}"));
        };
        idle(&mut host, &mut cx);
        let unit = host.driver.snap().expect("the loaded engine has a snapshot").design.unit_by_name("ledctl")
            .expect("the fixture evaluates").id;
        let bytes: Arc<[u8]> = Arc::from(&b"glTF test mesh bytes"[..]);
        host.driver.push(Cmd::Commit {
            ops: vec![
                DesignOp::File(FileOp::AddDoc { name: part.into(), text: part_text.into() }),
                DesignOp::File(FileOp::AddAsset { name: mesh.into(), key: "asset:00/T1.glb".into(), bytes: AssetBytes(bytes.clone()) }),
                DesignOp::Circuit { unit, op: CircuitOp::AddPart {
                    stmt: "let imp = e.part(\"test:T1\", {})".into(), after: None, ends: vec![], hint: None,
                } },
            ],
            place: vec![], label: "import T1".into(), circuits: vec![], expect: None, by: By::default(), ticket: None,
        });
        idle(&mut host, &mut cx);
        assert!(host.undo_step().is_some(), "the import is one undoable step");
        land(&mut host, &mut model, &mut cx, "the import");
        assert!(Arc::ptr_eq(&model.elec_assets()[mesh], &bytes), "the plate holds the importer's allocation, not a copy");
        assert!(elec.join(part).is_file(), "the saved plate has the part document");
        assert_eq!(std::fs::read(elec.join(mesh)).expect("the saved plate has the mesh"), &bytes[..], "the saved mesh is the importer's bytes");

        host.driver.push(Cmd::Undo);
        idle(&mut host, &mut cx);
        land(&mut host, &mut model, &mut cx, "the undo");
        assert!(!model.elec_assets().contains_key(mesh) && !model.docs().contains_key(part), "undo takes the copy off the plate");
        assert!(!elec.join(mesh).exists() && !elec.join(part).exists(), "the saved plate keeps no orphan mesh or part document");

        host.driver.push(Cmd::Redo);
        idle(&mut host, &mut cx);
        land(&mut host, &mut model, &mut cx, "the redo");
        assert!(Arc::ptr_eq(&model.elec_assets()[mesh], &bytes), "redo puts the history's allocation back, not a copy");
        assert_eq!(std::fs::read(elec.join(mesh)).expect("the redone mesh is saved again"), &bytes[..], "the saved mesh is the same bytes");
        assert!(elec.join(part).is_file(), "the redone part document is saved again");
        std::fs::remove_dir_all(&dir).expect("remove the test project");
    }

    /// Why: the boards a case script reads are its plate's own electronics documents' (11-15):
    /// a restart or a switch with Electronics closed builds the case against the plate's board,
    /// not the stock one, and a plate switched back to shows its build again (no second build).
    #[test]
    fn a_recovered_plate_builds_its_case_against_its_own_board() {
        let root = std::env::temp_dir().join(format!("fab-elec-doc-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let session = || {
            let mut s = fab_ai::Session::new(fab_plate::machine::Machine::dual_nozzle_350(), root.join("Documents"), fab_model::Modelling::Exact);
            s.store = Some(fab_ai::plates::PlateStore::under(&root.join("fab"), &root.join("Documents")));
            s.model.set_env(shared_env());
            s.env_for = Some(Arc::new(doc_env));
            s
        };
        // the base's long side, mm
        let long_side = |ev: &Evaluated| {
            let base = case_solids(ev, "ledctl").into_iter().find(|c| c.name == "Base").expect("the case has its base");
            let extent = |axis: usize| {
                let (lo, hi) = base.positions.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[axis]), hi.max(p[axis])));
                hi - lo
            };
            extent(0).max(extent(1))
        };
        let case = "use mod.model.*\nuse mod.fab.*\nlet pcb = board(\"ledctl\")\nlet case = enclosure(pcb, {})\nobject(case.base, name: \"Base\")\n";
        let pcb = include_str!("../../elec/lang/stock/ledctl.pcb.splash");
        let longer = pcb.replace("[50mm, 0mm], [50mm, 30mm]", "[60mm, 0mm], [60mm, 30mm]");
        assert_ne!(longer, pcb, "the board's outline is 10 mm longer");
        let docs: fab_model::Docs = [
            ("ledctl.ckt.splash", include_str!("../../elec/lang/stock/ledctl.ckt.splash")),
            ("ledctl.pcb.splash", longer.as_str()),
            ("ledctl.bench.splash", include_str!("../../elec/lang/stock/ledctl.bench.splash")),
        ].into_iter().map(|(file, text)| (file.to_string(), Arc::<str>::from(text))).collect();

        let mut s = session();
        let stock = s.replace_model(fab_model::FabModel::with_script("cased", "case.cad.splash", case), None).expect("the case builds on the stock board");
        let a = s.plate.clone().expect("a plate");
        s.model.set_docs(Arc::new(docs));
        s.autosave().expect("the plate and its documents are saved");
        drop(s);

        let mut t = session();
        let recovered = t.recover().expect("the bed comes back").expect("the case builds on the plate's board");
        assert_eq!(t.plate.as_deref(), Some(a.as_str()));
        let grown = long_side(&recovered) - long_side(&stock);
        assert!((grown - 10.0).abs() < 0.5, "the case is built on the plate's own board, 10 mm longer: it grew {grown:.2} mm");
        let built = t.compiled.clone().expect("the plate's build");
        t.replace_model(fab_model::FabModel::with_script("b", "b.cad.splash", &format!("{}let block = m.box({{size: [10mm 10mm 10mm]}})\nobject(block)\n", fab_model::program::EMPTY)), None).expect("plate B builds");
        assert!(t.model.env().same(&shared_env()), "a plate without documents reads the shared boards");
        t.switch(&a).expect("back to the cased plate");
        assert!(t.compiled.as_ref().is_some_and(|c| Arc::ptr_eq(c, &built)), "switched back to, its build shows again: no second build");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Why: a plate's board document that does not evaluate is the person's text (11-15): its
    /// case says which document fails and why, never builds on the stock board of that name, and
    /// the engine holds that text as it reads, so a first edit cannot write stock text over it.
    #[test]
    fn a_board_document_that_does_not_evaluate_is_reported_and_kept_as_it_reads() {
        let root = std::env::temp_dir().join(format!("fab-elec-broken-doc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let session = || {
            let mut s = fab_ai::Session::new(fab_plate::machine::Machine::dual_nozzle_350(), root.join("Documents"), fab_model::Modelling::Exact);
            s.store = Some(fab_ai::plates::PlateStore::under(&root.join("fab"), &root.join("Documents")));
            s.model.set_env(shared_env());
            s.env_for = Some(Arc::new(doc_env));
            s
        };
        let case = "use mod.model.*\nuse mod.fab.*\nlet pcb = board(\"ledctl\")\nlet case = enclosure(pcb, {})\nobject(case.base, name: \"Base\")\n";
        let broken = format!("{}\nplace(\"nothing\", \n", include_str!("../../elec/lang/stock/ledctl.pcb.splash"));
        let docs: Arc<fab_model::Docs> = Arc::new([
            ("ledctl.ckt.splash", include_str!("../../elec/lang/stock/ledctl.ckt.splash")),
            ("ledctl.pcb.splash", broken.as_str()),
            ("ledctl.bench.splash", include_str!("../../elec/lang/stock/ledctl.bench.splash")),
        ].into_iter().map(|(file, text)| (file.to_string(), Arc::<str>::from(text))).collect());

        let mut s = session();
        s.replace_model(fab_model::FabModel::with_script("cased", "case.cad.splash", case), None).expect("the case builds on the stock board");
        let a = s.plate.clone().expect("a plate");
        s.model.set_docs(docs.clone());
        s.autosave().expect("the plate and its documents are saved");
        drop(s);

        let mut t = session();
        let error = t.recover().expect("the bed comes back").expect_err("a case on a board that does not evaluate does not build");
        assert!(error.contains("ledctl.pcb.splash:") && error.contains("does not evaluate"), "the case names the board document, where in it, and that it does not evaluate: {error}");
        let scripts = t.store.as_ref().expect("a store").dir(&a).join("scripts");
        let texts: Vec<String> = std::fs::read_dir(&scripts).expect("the plate's working copy").flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".elec.splash"))
            .map(|e| std::fs::read_to_string(e.path()).expect("a document reads")).collect();
        assert!(texts.iter().any(|text| *text == broken), "the plate keeps its board document as it was written");

        let (design, engine_docs, _, _) = plate_project(&docs, &fab_model::ElecAssets::new(), None);
        assert!(design.units.is_empty(), "documents that do not evaluate load as an empty design, not the stock one");
        assert_eq!(*engine_docs.expect("the engine holds the documents").texts(), *docs, "the engine holds the plate's text as it reads");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn apply_case_keepouts(publications: Vec<CaseKeepouts>, design: &Design) -> Design {
        let mut held = design.clone();
        for CaseKeepouts { unit, sets, .. } in publications {
            for (name, items) in sets {
                let key = name.strip_prefix("@elec:port:").and_then(|s| s.split_once('/'));
                assert!(items.iter().all(|i| matches!(i, Item::Keepout(k) if key.map_or_else(
                    || case_set(&k.reason, None) == name, |(_, reason)| k.reason == reason))),
                    "each keepout keeps its record name as its reason");
                let from = FeatureRef::Panel(format!("{}{name}", fab_elec_host::CASE_KEEPOUT));
                held.set_derived(unit, &from, items).expect("the keepouts apply").expect("the board takes the set");
            }
        }
        held
    }

    fn check_plan_records(ev: &Evaluated, name: &str, mut from_plan: Vec<fab_plate::Keepout>) {
        let mut case: Vec<fab_plate::Keepout> = Vec::new();
        for record in ev.plate.parts.iter().chain(ev.plate.excluded.iter().map(|x| &x.part)).flat_map(|p| &p.keepouts)
            .filter(|k| k.board == name && k.name.starts_with("Light pipe ")) {
            if !case.contains(record) { case.push(record.clone()); }
        }
        assert!(!case.is_empty(), "{name}'s case holds light records");
        let key = |k: &fab_plate::Keepout| (k.name.clone(), k.room);
        from_plan.sort_by_key(key);
        case.sort_by_key(key);
        assert_eq!(from_plan, case, "{name}: the plan's rooms and blocks are the case's records, bit for bit");
    }

    /// The plan through an isolate, given the board's own ports, says what the full case did: the
    /// case's light records for the board and the groups it refused, and with three LEDs set as
    /// the guard's example, the generator's refusal in its own words.
    fn check_plan_equals_case(ev: &Evaluated, libraries: &Arc<Vec<makepad_model_script::lang::Library>>, board_text: &str, name: &str, pipes: usize) {
        use makepad_model_script::lang::V;
        let call = ev.calls.iter().find(|c| c.board == name).unwrap_or_else(|| panic!("the case leaves a plan call for {name}"));
        assert_eq!(call.function, "light_plan", "the call names the library's export");
        assert!(PublishedPlan::for_board(name, &[], libraries).unwrap().is_none());
        let mut repeated = [call.clone(), call.clone()];
        repeated[1].args.reverse();
        assert!(PublishedPlan::for_board(name, &repeated, libraries).unwrap().is_some());
        repeated[1].args.push(("extra".into(), V::Bool(true)));
        assert!(PublishedPlan::for_board(name, &repeated, libraries).unwrap_err().contains(name));
        let mut plan = CasePlan::open(libraries, call).unwrap_or_else(|e| panic!("the isolate loads: {e:?}"));
        let ports = plan.ports_of(board_text).unwrap_or_else(|e| panic!("the board's ports read: {e:?}"));
        let answer = plan.plan(ports.clone()).unwrap_or_else(|e| panic!("the plan is called: {e:?}"));
        check_plan_records(ev, name, answer.keepouts);
        assert_eq!(answer.refused.len(), 0, "{name}: nothing is refused");
        assert_eq!(case_pipes(ev, name).len(), pipes, "{name}: the case made a pipe for every LED the plan did not refuse");
        // Fable's example: three LEDs at (0, 0), (2.2, 0) and (0.3, 4.0) mm turn out one board-Y group the
        // generator refuses, though the X rooms allow them.
        let V::Arr(all) = &ports else { panic!("ports are a list") };
        let lights: Vec<&V> = all.iter().filter(|p| matches!(p, V::Obj(o) if matches!(o.get("kind"), Some(V::Id(k)) if k == "light"))).collect();
        assert!(lights.len() >= 1, "{name} has an LED");
        let moved = |p: &V, label: &str, x: f64, y: f64| {
            let V::Obj(o) = p else { unreachable!() };
            let mut fields = o.fields.clone();
            for (k, v) in &mut fields {
                match k.as_str() {
                    "ref" | "refdes" => *v = V::Str(label.into()),
                    "at" => if let V::Arr(at) = v { at[0] = V::Num(x * 0.001); at[1] = V::Num(y * 0.001); },
                    _ => {}
                }
            }
            V::Obj(Arc::new(makepad_model_script::lang::Obj { ident: 0, part: None, proto: None, fields, items: Vec::new(), children: Vec::new(), loc: None }))
        };
        let ports_at = |sites: &[(&str, f64, f64)]| V::Arr(sites.iter().map(|&(label, x, y)| moved(lights[0], label, x, y)).collect());
        let three = [("A", 0.0, 0.0), ("B", 2.2, 0.0), ("C", 0.3, 4.0)];
        let flip = plan.plan(ports_at(&three)).unwrap_or_else(|e| panic!("the plan is called on the three LEDs: {e:?}"));
        assert_eq!((flip.refused_pipes, flip.made_pipes), (3, 0), "the entire group loses its pipes");
        assert_eq!(flip.refused.len(), 1, "{name}: the three LEDs form one group that is refused: {:?}", flip.refused);
        assert!(["A and B", "B and A"].iter().any(|pair| flip.refused[0].contains(
            &format!("The light pipes of {pair} would leave less than two 0.4mm lines of lid between them"))),
            "{name}: the refusal is the generator's own: {:?}", flip.refused);

        // Compare each named polygon relative to its LED in the board's own units.
        let check_rooms = |answer: &PlanAnswer, sites: &[(&str, f64, f64)], hx: f64, hy: f64| {
            let rooms: Vec<_> = answer.keepouts.iter().filter(|k| k.room).collect();
            assert_eq!(rooms.len(), sites.len());
            for &(led, x, y) in sites {
                let room = rooms.iter().find(|k| k.name == format!("Light pipe room {led}")).expect("each LED has its room");
                let centre = P::mm(x, y);
                let offsets: Vec<_> = room.area.iter().map(|&[x, y]| P::mm(x, y).sub(centre)).collect();
                assert_eq!(offsets, [P::mm(-hx, -hy), P::mm(hx, -hy), P::mm(hx, hy), P::mm(-hx, hy)], "{name}: room of {led}");
            }
        };
        let horizontal = [("A", 10.0, 2.5), ("B", 12.2, 2.5), ("C", 14.4, 2.5)];
        check_rooms(&flip, &three, 1.4, 1.0);
        check_rooms(&plan.plan(ports_at(&horizontal)).unwrap(), &horizontal, 1.0, 1.4);

        for (row, hx, hy) in [("x", 1.0, 1.4), ("y", 1.4, 1.0)] {
            plan.call.args.iter_mut().find(|(key, _)| key == "spec").unwrap().1 = V::record(vec![("row", V::Id(row.into()))]);
            for sites in [&three[..], &horizontal, &three[..1]] {
                let answer = plan.plan(ports_at(sites)).unwrap();
                check_rooms(&answer, sites, hx, hy);
                if row == "x" {
                    assert_eq!(answer.made_pipes as usize, sites.len());
                    assert!(answer.refused.is_empty());
                }
            }
        }
    }

    fn check_led_port_rooms(ev: &Evaluated, design: &Design, publication: &CaseKeepouts) {
        use fab_elec_core::{mm, Angle, PolySet, Side};

        let unit = design.unit(publication.unit).unwrap();
        let board = unit.board.as_ref().unwrap();
        assert_eq!(publication.generation, board.generation);
        assert_eq!(publication.rooms.len(), 8, "one port room per LED on {}", unit.name);
        assert!(publication.rooms.iter().all(|r| r.room.is_some() && r.keepout.is_some()), "each LED carries both records");
        let mut owners = HashSet::new();
        // Republish the same board-axis records with each LED turned a quarter turn.
        let mut turned = design.clone();
        let turned_unit = turned.units.iter_mut().find(|u| u.id == unit.id).unwrap();
        for p in &mut Arc::make_mut(turned_unit.board.as_mut().unwrap()).placed {
            if publication.rooms.iter().any(|port| port.comp == p.comp) { p.rot = p.rot.add(Angle::QUARTER); }
        }
        let turned = case_keepouts(ev, &turned).into_iter().find(|p| p.unit == unit.id).unwrap();
        assert_eq!(turned.rooms, publication.rooms, "a quarter turn preserves each port's board orientation");
        let by = P::mm(3.0, -2.0);
        for record in ev.plate.parts.iter().chain(ev.plate.excluded.iter().map(|x| &x.part)).flat_map(|p| &p.keepouts)
            .filter(|k| k.board == unit.name) {
            let Some(key) = &record.feature else { continue };
            let Some(FeatureRef::Port(c, _)) = fab_elec_mech::keys::feature_of_key(key) else { panic!("{} has invalid port {key}", record.name) };
            assert_eq!(c.board, unit.id);
            let part = board.placed_of(c.comp).unwrap_or_else(|| panic!("{} has no placed part for {key}", record.name));
            owners.insert(part.comp);
            let port = publication.rooms.iter().find(|r| r.comp == part.comp).expect(key);
            let area = PolySet::from_ring_nonzero(record.area.iter().map(|p| P::mm(p[0], p[1])).collect());
            let moved = area.translated(by);
            for (placed, expected) in [
                (port.placed(part.at), area),
                (port.placed(part.at.add(by)), moved),
            ] {
                if record.room {
                    assert_eq!(placed.room, Some(expected), "{} follows its LED", record.name);
                } else {
                    let side = match record.side { fab_plate::KeepoutSide::Top => Side::Top, fab_plate::KeepoutSide::Bottom => Side::Bottom };
                    assert_eq!(placed.keepout, Some(CarriedKeepout {
                        from: FeatureRef::Panel(format!("{}{}", fab_elec_host::CASE_KEEPOUT, case_set(&record.name, Some(key)))),
                        area: expected, band: (mm(record.z[0]), mm(record.z[1])), side,
                    }), "{} follows its LED and identifies its derived set", record.name);
                }
            }
        }
        assert_eq!(owners.len(), 8, "the records resolve to eight distinct placed LEDs");
    }

    /// Run the ordinary worker and its proposal checks, serially for the comparison.
    fn run_place_trial(base: fab_elec_route::Base, job: fab_elec_route::PlaceJob) -> fab_elec_route::RouteProposal {
        use fab_elec_route::{route_channel, RouteEvent, RouteRequest, RouteWorker, Spawn};
        struct Serial;
        impl Spawn for Serial {
            fn spawn(&self, task: Box<dyn FnOnce() + Send>) { task(); }
        }
        let (wake, wakes) = std::sync::mpsc::channel();
        let (handle, inbox) = route_channel(move || { let _ = wake.send(()); });
        let worker = std::thread::spawn(move || RouteWorker::new(inbox, Arc::new(Serial)).run());
        handle.request(RouteRequest::Base(base)).unwrap();
        handle.request(RouteRequest::Place(job)).unwrap();
        let last = loop {
            wakes.recv().unwrap();
            if let Some(RouteEvent::Proposal(p)) = handle.try_recv() {
                if p.last { break p }
            }
        };
        drop(handle);
        worker.join().unwrap();
        last
    }

    /// The checked proposal carries each light port's keepout from the place job, once per source,
    /// with the room's area, height band and side.
    fn check_carried_keepouts(base: &fab_elec_route::Base, job: &fab_elec_route::PlaceJob) {
        let proposal = run_place_trial(base.clone(), job.clone());
        let checked = &proposal.checked.as_ref().expect("the worker checked the placement").board;
        for port in &job.rooms {
            let p = checked.placed_of(port.comp).unwrap();
            let carried = port.placed(p.at).keepout.unwrap();
            let source = fab_elec_board::Origin::Derived { from: carried.from };
            let mut members = checked.keepouts.iter().filter(|k| k.origin == source);
            let member = members.next().expect("the checked board carries the port's keepout");
            assert!(members.next().is_none(), "one checked keepout for this source");
            assert_eq!(member.area, carried.area);
            assert_eq!(member.z, Some(carried.band));
            assert_eq!(member.layers, fab_elec_core::LayerSet::one(fab_elec_core::LayerId::F_CU.on(carried.side)));
        }
    }

    /// Why: a place from empty onto a cased board brings its parts, waits for the case to see
    /// them and places with their rooms, so every LED gets its pipe with no case error and no
    /// keepout conflict. It drives the same frozen inputs, evaluation, publication, worker and
    /// kept proposal as a place from the pane; only delivery between their owners is synchronous.
    fn place_empty_with_case(name: &str, mut model: fab_model::FabModel, evaluator: &mut fab_model::eval::Evaluator) {
        use fab_elec_host::{Mailbox, RouteStart, Step, Ticket};
        use fab_elec_core::Severity;

        fn settle(engine: &mut Engine, mail: &Mailbox) -> Step {
            loop {
                let step = engine.step(mail.take(), &mut |_| {});
                assert!(step.rejected.is_empty(), "{:?}", step.rejected);
                if step.fills.is_empty() && step.checks.is_empty() && step.evals.is_empty() { return step }
                for job in step.fills { mail.result(job.run()); }
                for job in step.checks { mail.result(job.run()); }
                for job in step.evals { mail.result(job.run()); }
                if !step.routes.is_empty() { return Step { fills: vec![], checks: vec![], evals: vec![], ..step } }
            }
        }

        fn publish(bridge: &mut CaseBridge, design: Arc<Design>, model: &mut fab_model::FabModel,
            evaluator: &mut fab_model::eval::Evaluator, mail: &Mailbox) -> Arc<Evaluated> {
            let update = match bridge.cover(design.clone()).unwrap() {
                CaseUpdate::Set { generation, env } => {
                    let inputs = Arc::downgrade(&env.inputs);
                    model.set_env(env);
                    let ev = model.evaluate(evaluator, None).map(|(_, ev)| Arc::new(ev)).map_err(|e| e.to_string());
                    bridge.reply(&inputs, Some(generation), ev).unwrap()
                }
                checked => checked,
            };
            let CaseUpdate::Checked { commands, .. } = update else { panic!("the case replied") };
            for cmd in commands { mail.push(cmd); }
            bridge.read.as_ref().unwrap().reply.as_ref().unwrap().as_ref().expect("the plate builds").clone()
        }

        let mut source = fab_elec_fixtures::docs(name).unwrap();
        let pcb = format!("{name}.pcb.splash");
        if source.find(&pcb).is_none() {
            // The fixture set leaves this board out; the demo carries the same file.
            let &(file, text) = crate::demo_part::demo(name).unwrap().files.iter().find(|(file, _)| *file == pcb).unwrap();
            source.add(file, text).unwrap();
        }
        let doc = source.find(&pcb).unwrap();
        let before = &source.doc(doc).unwrap().text;
        // The plate places some panel parts' own objects ("Pin btn.sw", "Knob pitch") and cannot
        // build without them, so those parts stand; every other part, track and via goes.
        let plate_parts: Vec<String> = crate::demo_part::demo(name).into_iter().flat_map(|demo| demo.files.iter())
            .filter(|(file, _)| file.ends_with(".fab.splash"))
            .flat_map(|(_, text)| text.split("object: \"").skip(1).filter_map(|rest| {
                let object = rest.split('"').next()?;
                object.split_once(' ').map(|(_, part)| format!("place(\"{part}\""))
            })).collect();
        let empty = before.lines().filter(|line| plate_parts.iter().any(|kept| line.starts_with(kept.as_str()))
            || !["place(", "track(", "via("].iter().any(|prefix| line.starts_with(prefix)))
            .collect::<Vec<_>>().join("\n");
        source.apply(&[fab_elec_design::TextEdit::trimmed(doc, before, &empty)]).unwrap();
        let (design, docs) = Docs::load(source, fab_elec_lang::std_libs());
        let unit = design.unit_by_name(name).unwrap().id;
        assert_eq!(design.unit(unit).unwrap().board.as_ref().unwrap().placed.len(), plate_parts.len());
        let mut engine = Engine::new(design, Arc::new(Factories::new()), Arc::default(), Arc::default(), "place".into())
            .with_docs(docs).with_app_tools();
        let mail = Mailbox::default();
        let mut bridge = CaseBridge::default();
        publish(&mut bridge, engine.design().clone(), &mut model, evaluator, &mail);
        settle(&mut engine, &mail);
        assert!(engine.case_rooms(unit).unwrap().1.is_empty());
        let invoke = |ticket| Cmd::Invoke { tool: "elec.place".into(),
            args: vec![("mode".into(), "@place".into()), ("all".into(), "true".into()), ("panel".into(), "@free".into())],
            by: By::Person, preview: false, ticket: Ticket(ticket) };
        mail.push(invoke(1));
        let brought = engine.step(mail.take(), &mut |_| {});
        let (_, id, _) = brought.parked.expect("a bring onto a cased board waits for the case");
        assert!(brought.routes.is_empty() && brought.rejected.is_empty());
        for job in brought.fills { mail.result(job.run()); }
        for job in brought.checks { mail.result(job.run()); }
        let tray = publish(&mut bridge, engine.design().clone(), &mut model, evaluator, &mail);
        let tray_call = tray.calls.iter().find(|c| c.board == name).unwrap();
        let libraries = model.env().libraries.clone();
        let started = settle(&mut engine, &mail);
        let [RouteStart { job: fab_elec_host::Job::Place(job), base, .. }] = started.routes.as_slice() else { panic!("the published case releases its place") };
        let lights = |board: &Board, circuit: &fab_elec_circuit::Circuit| board_mech_with(board, circuit, &board.drills()).ports.into_iter()
            .filter(|p| p.kind == fab_elec_parts::BodyPortKind::Light).map(|p| p.comp).collect::<BTreeSet<_>>();
        let owners = lights(&base.board, &job.circuit);
        assert!(job.add.is_empty() && job.rooms.iter().all(|r| r.room.is_some() && r.keepout.is_some()));
        assert_eq!(job.rooms.iter().map(|r| r.comp).collect::<BTreeSet<_>>(), owners);

        // Observe the worker's one real call. Comparing its answer after the rebuild
        // catches a stale call context even when the group still makes all its pipes.
        use fab_elec_route::{PlacePlan, PlacePlanner, PlanVerdict};
        use std::sync::Mutex;
        struct ObservedFactory(Arc<dyn PlacePlan>, Arc<Mutex<Option<PlanVerdict>>>);
        struct ObservedPlanner(Box<dyn PlacePlanner>, Arc<Mutex<Option<PlanVerdict>>>);
        impl PlacePlan for ObservedFactory {
            fn open(&self) -> Result<Box<dyn PlacePlanner>, String> {
                Ok(Box::new(ObservedPlanner(self.0.open()?, self.1.clone())))
            }
        }
        impl PlacePlanner for ObservedPlanner {
            fn plan(&mut self, board: &Board, circuit: &fab_elec_circuit::Circuit) -> Result<PlanVerdict, String> {
                let verdict = self.0.plan(board, circuit)?;
                assert!(self.1.lock().unwrap().replace(verdict.clone()).is_none(), "the first arrangement needed one call");
                Ok(verdict)
            }
        }
        let observed = Arc::new(Mutex::new(None));
        let mut job = job.clone();
        let plan = job.plan.take().expect("the engine handed the job the published case plan");
        job.plan = Some(Arc::new(ObservedFactory(plan, observed.clone())));
        let result = Arc::new(run_place_trial(base.clone(), job));
        let metrics = result.metrics.place.as_ref().unwrap();
        let guard = metrics.case_plan.as_ref().expect("the final offer reports its guard");
        let verdict = observed.lock().unwrap().take().expect("the worker asked the plan");
        assert_eq!((guard.calls, guard.replaces), (1, 0), "{name}: guard the seed's winner once");
        assert!(guard.note.is_none() && verdict.refused.is_empty() && guard.refused_pipes == Some(0),
            "{name}: the final arrangement is accepted quietly: {guard:?}");
        mail.preview(fab_elec_host::job_sample(result.clone(), By::Person, 1).unwrap());
        mail.push(Cmd::CommitPreview { seq: 1, tag: id.tag() });
        let kept = engine.step(mail.take(), &mut |_| {});
        assert!(kept.rejected.is_empty(), "{:?}", kept.rejected);
        assert!(kept.outcomes.iter().any(|(_, o)| matches!(o, Outcome::Done { notes, .. } if notes.iter().any(|(k, v)| k == "case" && v.contains("waited for the case")))));
        for job in kept.fills { mail.result(job.run()); }
        for job in kept.checks { mail.result(job.run()); }
        let ev = publish(&mut bridge, engine.design().clone(), &mut model, evaluator, &mail);
        settle(&mut engine, &mail);
        let design = engine.design();
        let board = design.unit(unit).unwrap().board.as_ref().unwrap();
        let case_ids: BTreeSet<_> = board.keepouts.iter().filter(|k| matches!(&k.origin,
            fab_elec_board::Origin::Derived { from: FeatureRef::Panel(s) } if s.starts_with(fab_elec_host::CASE_KEEPOUT)))
            .map(|k| Sel::Item(unit, k.id)).collect();
        let conflicts = fab_elec_design::engines::full(design).boards.iter().flat_map(|b| b.drc.iter()).filter(|v|
            v.kind == fab_elec_circuit::CheckKind::Keepout && v.items.iter().any(|item| case_ids.contains(item))).count();
        let errors: Vec<_> = case_results(&ev, design).into_iter().flat_map(|(_, _, _, findings)| findings)
            .filter(|v| v.severity == Severity::Error).map(|v| v.rule).collect();
        // The route verdict uses board units. Compare the script's unrounded records
        // as well, using the captured tray call on the finished board.
        let mut reference = CasePlan::open(&libraries, tray_call).unwrap();
        let ports = reference.ports_of(&board_mech_with(board, &design.unit(unit).unwrap().circuit, &board.drills()).splash()).unwrap();
        check_plan_records(&ev, name, reference.plan(ports).unwrap().keepouts);
        assert_eq!(guard.made_pipes, Some(case_pipes(&ev, name).len() as u32), "{name}: the guard predicts the rebuilt pipes");
        assert_eq!(verdict.rooms, engine.case_rooms(unit).unwrap().1, "{name}: the predicted rooms and carried keepouts equal the rebuild");
        assert_eq!(case_pipes(&ev, name).len(), owners.len(), "{name}: every LED brought from empty gets its pipe");
        assert!(errors.is_empty(), "{name}: no case error: {errors:?}");
        assert_eq!(conflicts, 0, "{name}: no part stands in a case keepout");
        assert!(metrics.no_room.is_empty(), "{name}: every part placed: {:?}", metrics.no_room);

        // One press of Route on the kept board, with the person's default effort.
        if name == "tonebox" {
            mail.push(Cmd::Invoke { tool: "elec.route".into(), args: vec![], by: By::Person, preview: false, ticket: Ticket(2) });
            let route = settle(&mut engine, &mail);
            let [RouteStart { job: fab_elec_host::Job::Route(job), base, .. }] = route.routes.as_slice() else {
                panic!("the placed tonebox starts a whole-board route")
            };
            // An empty list of preview steps checks just the final offer.
            let offers = fab_elec_route::replay(base.clone(), job, Vec::new());
            let [routed] = offers.as_slice() else { panic!("one final offer from Route") };
            assert!(routed.verified, "the tonebox route must be safe to keep");
            assert!(routed.open.is_empty(), "one Route press must finish tonebox: {:?}", routed.open);
        }

        // Unchanged board inputs answer at once, against the newer design and with its stamp.
        let mut same = (**engine.design()).clone();
        same.generation += 1;
        let stamp = same.generation;
        let Some(CaseUpdate::Checked { commands, failed: None, .. }) = bridge.cover(Arc::new(same)) else {
            panic!("{name}: unchanged inputs publish from the held evaluation at once")
        };
        assert!(commands.iter().any(|c| matches!(c, Cmd::CaseOutcome { unit: u, stamp: s, reason: None } if *u == unit && *s == stamp)),
            "{name}: the outcome carries the newer stamp");
        assert!(commands.iter().any(|c| matches!(c, Cmd::CaseKeepouts { unit: u, rooms, .. } if *u == unit && !rooms.is_empty())),
            "{name}: with the rooms of the held evaluation");
        // A failed evaluation of these inputs answers every board with the evaluator's words.
        let read = bridge.read.as_ref().unwrap();
        let (inputs, sent) = (read.inputs.clone(), read.sent);
        let Some(CaseUpdate::Checked { commands, failed: Some(why), .. }) = bridge.reply(&inputs, Some(sent), Err("roof: no solid".into())) else {
            panic!("{name}: a failed evaluation is answered")
        };
        assert_eq!(why, "roof: no solid");
        assert!(commands.iter().any(|c| matches!(c, Cmd::CaseOutcome { unit: u, reason: Some(r), .. } if *u == unit && r == "roof: no solid")),
            "{name}: the waiting place hears why");
    }

    /// Why: the guard asks the case's own rule, so on the tone box (one LED) the plan through an
    /// isolate is the case's records too.
    #[test]
    fn the_tone_box_plan_through_an_isolate_is_the_cases_own() {
        let demo = crate::demo_part::demo("tonebox").expect("the tone box demo");
        let mut model = demo.model().unwrap_or_else(|e| panic!("the demo loads: {e}"));
        model.set_env(doc_env(model.docs(), model.elec_assets()));
        let mut evaluator = fab_model::eval::Evaluator::new(fab_plate::machine::Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let (_, ev) = model.evaluate(&mut evaluator, None).unwrap_or_else(|f| panic!("the case builds: {f}"));
        let design = docs_design(model.docs(), model.elec_assets(), None).unwrap_or_else(|e| panic!("the demo's documents build: {e}"));
        let unit = design.unit_by_name("tonebox").expect("the board unit");
        let board = unit.board.as_deref().expect("a board");
        let text = board_mech_with(board, &unit.circuit, &board.drills()).splash();
        check_plan_equals_case(&ev, &doc_env(model.docs(), model.elec_assets()).libraries, &text, "tonebox", 1);
    }

    #[test]
    fn the_led_chaser_case_rooms_resolve_on_ledctl() {
        let source = r#"use mod.model.*
use mod.fab.*
let case = enclosure(board("ledctl"), {pipes: {}})
object(case.base, name: "Base")
let lid = [case.lid]
let clear = Material{albedo: [0.9 0.92 0.9] name: "Clear"}
for p in case.pipes {
    mod.model.fill(p.pipe, clear)
    lid.push(p.pipe)
}
object(lid, name: "Lid")
"#;
        let mut model = fab_model::FabModel::with_script("case", "case.cad.splash", source);
        model.set_env(script_env());
        for row in ["@z", r#""x""#, "nil"] {
            let invalid = source.replace("pipes: {}", &format!("pipes: {{row: {row}}}"));
            let mut case = fab_model::FabModel::with_script("case", "case.cad.splash", &invalid);
            case.set_env(model.env().clone());
            let Err(error) = case.compile() else { panic!("the case accepted row: {row}") };
            let mut location = error.message.splitn(4, ':');
            assert_eq!(location.next(), Some("enclosure.splash"), "{error}");
            for _ in 0..2 {
                assert!(location.next().and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n > 0), "{error}");
            }
            assert_eq!(location.next().map(str::trim), Some("assertion failed: pipes.row must be @x or @y"));
        }
        let mut evaluator = fab_model::eval::Evaluator::new(fab_plate::machine::Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let (_, ev) = model.evaluate(&mut evaluator, None).expect("the controller's piped lid builds");
        let design = design();
        let publications = case_keepouts(&ev, &design);
        let [publication] = publications.as_slice() else { panic!("one publication for the controller") };
        check_led_port_rooms(&ev, &design, publication);
        let unit = &design.units[0];
        let board = unit.board.as_ref().unwrap();
        let text = board_mech_with(board, &unit.circuit, &board.drills()).splash();
        check_plan_equals_case(&ev, &script_env().libraries, &text, &unit.name, 8);
        let expected = publication.rooms.clone();
        // A later board can lose a port while its printed block still stands.
        let missing = expected[0].comp;
        let mut later = design.clone();
        let board = Arc::make_mut(later.units[0].board.as_mut().unwrap());
        board.placed.retain(|p| p.comp != missing);
        board.reindex();
        let later = case_keepouts(&ev, &later);
        assert_eq!(later[0].rooms.len(), 7);
        assert!(later[0].rooms.iter().all(|p| p.comp != missing));
        let old = expected[0].keepout.as_ref().unwrap();
        let mut fixed_sets = publication.sets.clone();
        let (key, items) = fixed_sets.iter_mut().find(|(key, _)| old.from == FeatureRef::Panel(format!("{}{key}", fab_elec_host::CASE_KEEPOUT))).unwrap();
        let [Item::Keepout(k)] = items.as_slice() else { panic!("one block per port") };
        *key = case_set(&k.reason, None);
        fixed_sets.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(later[0].sets, fixed_sets, "the missing port's block becomes a fixed set with the same reason and area");

        // Repeat the publication with a common display name for every solid. The fixed
        // records share one set, and the eight port features still have eight other sets.
        let mut same_name = ev;
        for part in same_name.plate.parts.iter_mut().chain(same_name.plate.excluded.iter_mut().map(|x| &mut x.part)) {
            for k in part.keepouts.iter_mut().filter(|k| !k.room) { k.name = "Cover".into(); }
        }
        let published = case_keepouts(&same_name, &design);
        let sets = &published[0].sets;
        assert_eq!(sets.len(), 9);
        assert!(sets.iter().any(|(key, _)| key == "Cover"));
        assert!(sets.iter().flat_map(|(_, items)| items).all(|i| matches!(i, Item::Keepout(k) if k.reason == "Cover")));
        assert_eq!(published[0].rooms.iter().map(|p| &p.keepout.as_ref().unwrap().from).collect::<BTreeSet<_>>().len(), 8);

        // Both trials bring every footprint through the host's ordinary tray path.
        // Use the same published sets on each empty board, including the old LED blocks.
        let mut empty = design.clone();
        let board = Arc::make_mut(empty.units[0].board.as_mut().unwrap());
        board.placed.clear();
        board.tracks.clear();
        board.vias.clear();
        board.reindex();
        let mut engine = Engine::new(empty.clone(), Arc::new(Factories::new()), Arc::default(), Arc::default(), "place".into()).with_app_tools();
        let mailbox = fab_elec_host::Mailbox::default();
        // A job may already be waiting when the publication reaches the strand.
        mailbox.push(Cmd::Invoke {
            tool: "elec.place".into(), args: vec![("mode".into(), "@place".into()), ("all".into(), "true".into()), ("panel".into(), "@free".into())],
            by: By::Person, preview: false, ticket: fab_elec_host::Ticket(1),
        });
        let evaluated = publication.generation;
        for CaseKeepouts { unit, generation, sets, rooms } in publications {
            mailbox.push(Cmd::CaseKeepouts { unit, generation, sets, rooms, plan: Ok(None) });
        }
        loop {
            let step = engine.step(mailbox.take(), &mut |_| {});
            assert!(step.rejected.is_empty(), "the place job starts: {:?}", step.rejected);
            if let [start] = step.routes.as_slice() {
                let fab_elec_host::Job::Place(job) = &start.job else { panic!("a place job") };
                assert_ne!(start.base.board.generation, evaluated, "applying the sets advanced the board");
                assert_eq!(job.rooms, expected, "the job carries all eight rooms with their block geometry and set names");
                assert_eq!(job.rooms.iter().map(|p| &p.keepout.as_ref().unwrap().from).collect::<BTreeSet<_>>().len(), 8);
                assert!(start.base.board.placed.is_empty());
                assert_eq!(job.add.len(), design.units[0].board.as_ref().unwrap().placed.len());
                check_carried_keepouts(&start.base, job);
                break;
            }
            assert!(!step.fills.is_empty() || !step.checks.is_empty(), "the job can only be waiting for its committed base");
            for fill in step.fills { mailbox.result(fill.run()); }
            for check in step.checks { mailbox.result(check.run()); }
        }
        place_empty_with_case("ledctl", model, &mut evaluator);
        for name in ["ledavr", "tonebox"] {
            let model = crate::demo_part::demo(name).unwrap().model().unwrap();
            place_empty_with_case(name, model, &mut evaluator);
        }
    }

    /// Why: the user's end goal for the suite is the LED chaser's board in a printed enclosure
    /// (11-17). The demo's case builds round its own board: its base, lid and the button's press
    /// pin print, the board rides in the base off the print, and the case checks (fit, reach,
    /// depth, hold) find nothing but notes.
    #[test]
    fn the_led_chaser_case_holds_its_board_and_passes_its_checks() {
        let demo = crate::demo_part::demo("ledavr").expect("the LED chaser demo");
        let mut model = demo.model().unwrap_or_else(|e| panic!("the demo loads: {e}"));
        model.set_env(doc_env(model.docs(), model.elec_assets()));
        let mut evaluator = fab_model::eval::Evaluator::new(fab_plate::machine::Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let (compiled, ev) = model.evaluate(&mut evaluator, None).unwrap_or_else(|f| panic!("the case builds: {f}"));
        // The lid's object: the lid and a light pipe per LED, glued, each pipe with its optics.
        let pipes: Vec<&fab_plate::Part> = ev.plate.parts.iter().filter(|part| part.optics.is_some()).collect();
        assert_eq!(pipes.len(), 8, "a light pipe per LED");
        let lid_group = pipes[0].body_of.clone();
        assert!(lid_group.is_some() && pipes.iter().all(|pipe| pipe.body_of == lid_group), "the pipes print into the lid");
        let mut names: Vec<&str> = ev.plate.parts.iter().filter(|part| part.optics.is_none()).map(|part| part.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Base", "Lid", "Pin btn.sw"], "the case prints its base, its lid and the button's press pin");
        assert!(ev.plate.parts.iter().any(|part| part.name == "Lid" && part.body_of == lid_group), "the lid holds the pipes");
        let generated: Vec<&str> = (0..ev.plate.parts.len() + ev.plate.excluded.len()).map(|i| ev.placed_part(i).name.as_str()).filter(|name| name.contains('#')).collect();
        assert!(generated.is_empty(), "nothing in the case shows a generated name: {generated:?}");
        let base = ev.plate.parts.iter().find(|part| part.name == "Base").expect("the base prints");
        let board = ev.plate.excluded.iter().find(|x| x.part.name == "Board").expect("the board is on the plate, off the print");
        assert_eq!(board.insert.as_ref().map(|insert| insert.into.as_str()), Some(base.object.as_str()), "the board rides in the base");
        let design = docs_design(model.docs(), model.elec_assets(), None).unwrap_or_else(|e| panic!("the demo's documents build: {e}"));
        let unit = design.unit_by_name("ledavr").expect("the demo's board unit");
        let solids = case_solids(&ev, "ledavr");
        let mut names: Vec<&str> = solids.iter().map(|solid| solid.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Base", "Lid"], "the checks find the base and the lid in the board's frame, by their names");
        // Each pipe is linked to its LED: one pipe per light port facing up.
        let board = unit.board.as_deref().expect("the demo has a board");
        let mech = board_mech_with(board, &unit.circuit, &board.drills());
        let program = &compiled.instances[0].script.program;
        let mut linked: Vec<String> = pipes.iter().filter_map(|pipe| {
            let (_, solid) = fab_model::program::split_id(&pipe.object)?;
            program.solids.iter().find(|s| s.id == solid)?.link.clone()
        }).collect();
        linked.sort();
        let mut lights: Vec<String> = mech.ports.iter().filter(|port| port.kind == fab_elec_parts::BodyPortKind::Light)
            .filter_map(|port| fab_elec_mech::keys::feature_key(&fab_elec_core::FeatureRef::Port(fab_elec_core::CompRef { board: mech.unit, comp: port.comp }, port.index)))
            .collect();
        lights.sort();
        assert_eq!(linked, lights, "D1..D8 each have their pipe, linked to the LED's feature");
        let mut piped: Vec<String> = pipes.iter().map(|pipe| pipe.name.clone()).collect();
        piped.sort_unstable();
        let mut by_led: Vec<String> = mech.ports.iter().filter(|port| port.kind == fab_elec_parts::BodyPortKind::Light)
            .map(|port| format!("Light pipe {}", port.refdes)).collect();
        by_led.sort_unstable();
        assert!(by_led.len() == 8 && by_led.iter().all(|name| name.starts_with("Light pipe D")), "the LEDs are designated D: {by_led:?}");
        assert_eq!(piped, by_led, "each pipe reads by the LED it serves");
        // The ISP header is plugged from above: it passes through the lid, which stays low over
        // the parts it covers.
        let header_top = fab_elec_core::to_mm(board.stackup.thickness + mech.envelope[0]);
        assert!(mech.covered < mech.envelope[0], "the header is the tallest part, and a lid need not cover it");
        let lid_top = solids.iter().filter(|solid| solid.name == "Lid").flat_map(|solid| solid.positions.iter().map(|p| p[2])).fold(f64::MIN, f64::max);
        assert!(lid_top < header_top, "the lid ({lid_top} mm) stays under the header's top ({header_top} mm)");
        let findings = case_results(&ev, &design);
        let (_, _, _, found) = findings.iter().find(|(id, ..)| *id == unit.id).expect("the board has its case findings");
        let loud: Vec<_> = found.iter().filter(|v| v.severity != fab_elec_core::Severity::Info)
            .map(|v| format!("{:?} {:?}: {}: {}", v.kind, v.severity, v.rule, v.message)).collect();
        assert!(loud.is_empty(), "the case checks find no errors or warnings: {loud:#?}");

        use fab_elec_circuit::CheckKind;
        use fab_elec_core::{mm, LayerId, LayerSet, Side};
        use fab_elec_design::engines;

        let publications = case_keepouts(&ev, &design);
        let publication = publications.iter().find(|p| p.unit == unit.id).expect("the demo has case keepouts");
        check_led_port_rooms(&ev, &design, publication);
        check_plan_equals_case(&ev, &doc_env(model.docs(), model.elec_assets()).libraries, &mech.splash(), "ledavr", 8);
        let held = apply_case_keepouts(publications, &design);
        let held_board = held.unit(unit.id).unwrap().board.as_deref().unwrap();
        let records = &held_board.keepouts;
        let rooms: Vec<_> = ev.plate.parts.iter().flat_map(|p| &p.keepouts).filter(|k| k.board == unit.name && k.room).collect();
        assert_eq!(rooms.len(), 8, "the lid reports one room per LED");
        for room in rooms {
            assert!(records.iter().all(|k| k.reason != room.name), "{} reached the board as a keepout", room.name);
        }
        let blocks: Vec<_> = records.iter().filter(|k| k.reason.starts_with("Light pipe block ")).collect();
        assert_eq!(blocks.len(), 8, "the board has one light block keepout per LED");
        let top = LayerSet::of(&[LayerId::F_CU]);
        let bottom = LayerSet::of(&[LayerId::B_CU]);
        for port in mech.ports.iter().filter(|port| port.kind == fab_elec_parts::BodyPortKind::Light) {
            let name = format!("Light pipe block {}", port.refdes);
            let block = blocks.iter().find(|k| k.reason == name).expect(&name);
            assert!(block.area.contains(P::new(port.at[0], port.at[1])), "{name} covers its LED");
            assert_eq!(block.layers, top, "{name} keeps the top side clear");
        }
        let roof = blocks[0].z.expect("the block has a band").1;
        // Both holes hold the right edge. The two free corners on the left each get a
        // presser and a pin, with one record for each support even after grouping by name.
        let corners = [P::mm(2.5, 2.5), P::mm(2.5, 27.5)];
        assert_eq!(mech.holes.len(), 2, "the demo's board has its two mounting holes");
        let check_supports = |name: &str, points: &[P], layers, height, diameter| {
            let supports: Vec<_> = records.iter().filter(|k| k.reason == name).collect();
            assert_eq!(supports.len(), points.len(), "{name} count");
            for &at in points {
                let k = supports.iter().find(|k| k.area.bbox().center() == at).expect(name);
                let bounds = k.area.bbox();
                assert_eq!((bounds.width(), bounds.height()), (i64::from(diameter), i64::from(diameter)), "{name} footprint");
                assert!(!k.area.contains(bounds.min), "{name} follows the round column");
                assert_eq!(k.layers, layers, "{name} side");
                assert_eq!(k.z, Some((0, height)), "{name} band");
            }
        };
        check_supports("Corner presser", &corners, top, roof, mm(4.0));
        check_supports("Rest pin", &corners, bottom, mm(4.6), mm(4.0));
        for h in &mech.holes {
            check_supports(&format!("Lid post {}", h.name), &[h.at], top, roof, mm(6.0));
            check_supports(&format!("Standoff {}", h.name), &[h.at], bottom, mm(4.6), mm(8.0));
        }

        let reserved = |checks: &engines::DesignResults, id| {
            checks.boards.iter().flat_map(|b| b.drc.iter())
                .filter(|v| v.items.contains(&Sel::Item(unit.id, id)))
                .cloned().collect::<Vec<_>>()
        };
        let checks = engines::full(&held);
        for block in &blocks {
            let found = reserved(&checks, block.id);
            assert!(found.is_empty(), "DRC spares LEDs under {}: {found:?}", block.reason);
        }
        let inputs = |design: &Design| {
            let unit = design.unit(unit.id).expect("the demo's board unit");
            let board = unit.board.as_deref().expect("the demo has a board");
            let inputs = board_inputs(&unit.name, board, &unit.circuit, &board.drills());
            (inputs.board.hash, inputs.bodies.hash)
        };
        assert_eq!(inputs(&held), inputs(&design), "all the case keepouts leave board(..) and its bodies identical");
        let tall = board.placed.iter().filter(|p| p.side == Side::Top).max_by_key(|p| p.body_z.map(|(_, top)| top)).expect("the board has top parts");
        let presser = records.iter().find(|k| k.reason == "Corner presser" && k.area.contains(corners[0])).expect("a presser over the first free corner");
        for target in [blocks[0], presser] {
            let mut moved = held.clone();
            let by = target.area.bbox().center().sub(tall.at);
            moved.apply(&DesignOp::Board { unit: unit.id, op: BoardOp::Move { item: tall.id, by } }, true).expect("the tallest part moves");
            let found = reserved(&engines::full(&moved), target.id);
            let hit = found.iter().find(|v| v.kind == CheckKind::Keepout && v.items.contains(&Sel::Item(unit.id, tall.id)))
                .unwrap_or_else(|| panic!("{} in {} gives a keepout finding for both items: {found:?}", tall.path, target.reason));
            assert!(hit.message.contains(&target.reason), "the finding should name {}: {}", target.reason, hit.message);
        }
    }

    /// The AI reads the plate's board facts as Splash values through the case language.
    #[test]
    fn the_ai_reads_the_board_the_case_reads() {
        use fab_elec_core::{mm, Nm};
        use makepad_model_script::lang::{evaluate, Arg, Options, RootFn, V, NO_INPUTS};

        fn field<'a>(value: &'a V, name: &str) -> &'a V {
            value.obj().and_then(|object| object.get(name)).unwrap_or_else(|| panic!("the reply has field {name}"))
        }
        fn list(value: &V) -> &[V] {
            let V::Arr(items) = value else { panic!("the reply field is a list") };
            items
        }
        fn text(value: &V) -> &str {
            match value {
                V::Str(text) | V::Id(text) => text,
                _ => panic!("the reply field is text or a symbol"),
            }
        }
        let lengths = |value: &V| list(value).iter().map(|value| {
            (value.num().expect("a length evaluates as an SI quantity") * 1_000_000_000.0).round() as Nm
        }).collect::<Vec<_>>();

        let sources = fab_elec_fixtures::docs("ledctl").expect("the controller has fixture documents");
        let docs: fab_model::Docs = sources.docs().iter().filter(|doc| doc.is_file())
            .map(|doc| (doc.name.clone(), doc.text.clone())).collect();
        let assets = fab_model::ElecAssets::default();
        let reply = board_answer(&docs, &assets, None, None).expect("the plate's only board needs no name");
        let filtered = board_answer(&docs, &assets, None, Some("SW1")).expect("the plate's button can be read by refdes");
        let source = format!("mod.fab.read({reply})\nmod.fab.read({filtered})");
        let program = evaluate(&source, &Options {
            generated: &Default::default(),
            assets: &Default::default(),
            images: &Default::default(),
            extension: "fab",
            libraries: &[],
            inputs: &NO_INPUTS,
            unit: 1000.0,
            roots: &[RootFn { name: "read", args: &["value"], model: false }],
            overrides: Default::default(),
            weave: None,
            solved: Default::default(),
        }).expect("the AI's replies are Splash values the case language can read");
        let replies: Vec<_> = program.roots.iter().map(|root| {
            let Some(Arg::Value(value)) = root.get("value") else { panic!("each read returns its Splash value") };
            value
        }).collect();
        assert_eq!(replies.len(), 2, "both board replies reach the reader");
        let (reply, filtered) = (replies[0], replies[1]);
        assert_eq!(text(field(reply, "board")), "ledctl", "the reply names the plate's board");
        assert_eq!(lengths(field(reply, "size")), [mm(50.0), mm(30.0)], "the reply gives the board's size in millimetres");
        let button = list(field(reply, "parts")).iter().find(|part| text(field(part, "ref")) == "SW1")
            .expect("the reply includes SW1");
        assert_eq!(lengths(field(button, "at")), [mm(38.0), mm(9.0)], "SW1 uses its board placement");
        let parts = list(field(filtered, "parts"));
        assert_eq!(parts.len(), 1, "only SW1 returns one part");
        assert_eq!(text(field(&parts[0], "ref")), "SW1", "the selected part is SW1");
        assert_eq!(lengths(field(filtered, "size")), [mm(50.0), mm(30.0)], "filtering keeps the complete board size");

        let manifest = fab_ai::manifest();
        let tool = manifest.tools.iter().find(|tool| tool.name == "board").expect("Fab offers the board tool to its AI");
        assert_eq!(tool.description, fab_elec_mech::read::ACTIONS[0].tool_description(), "the tool uses the action catalog's description");
        assert_eq!(tool.risk, makepad_ai_services::wire::Risk::Read, "reading a board changes nothing");
        let refusal = board_answer(&fab_model::Docs::default(), &assets, None, None)
            .expect_err("an empty plate must not answer with a stock board");
        assert_eq!(refusal, "This plate has no board: it has no electronics documents.", "the refusal explains the missing board");
        assert_eq!(refusal.lines().count(), 1, "the refusal is one line");
    }

    /// A case script reads its board before the Electronics workspace starts (the model's
    /// standard env, [`script_env`]): registering the env builds no board, and opening a plate
    /// whose case calls `board("ledctl")` builds that board once and the case with it.
    #[test]
    fn a_case_reads_its_board_before_the_electronics_workspace_starts() {
        let boards = Arc::new(LazyBoards::new(design));
        let env = LazyBoards::env(boards.clone());
        assert_eq!(boards.built(), 0, "registering the env builds no board");
        let dir = std::env::temp_dir().join(format!("fab-elec-board-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the plate's folder");
        let path = dir.join("case.cad.splash");
        std::fs::write(&path, "use mod.model.*\nuse mod.fab.*\nlet pcb = board(\"ledctl\")\nlet case = enclosure(pcb, {})\nobject(case.base, name: \"Base\")\nobject(board_solid(pcb, board_bodies(\"ledctl\"), case.frame), name: \"Board\")\n").expect("the case script");
        let mut session = fab_ai::Session::new(fab_plate::machine::Machine::dual_nozzle_350(), dir.clone(), fab_model::Modelling::Exact);
        session.model.set_env(env);
        let opened = session.open(&path);
        std::fs::remove_dir_all(&dir).ok();
        let ev = opened.expect("the plate opens with no electronics host running");
        assert_eq!(boards.built(), 1, "the case's two reads of its board build it once");
        let case = case_solids(&ev, "ledctl");
        assert!(case.iter().any(|c| c.name == "Base"), "the case's base builds through the board's frame: {:?}", case.iter().map(|c| &c.name).collect::<Vec<_>>());
    }

    /// The controller with an imported regulator and a tiny in-memory body mesh; no files or UI.
    fn imported_mesh_plate() -> (Arc<fab_model::Docs>, Arc<fab_model::ElecAssets>) {
        use fab_elec_import::{glb::write_glb, Material, MeshBuilder, Normals};
        let asset = "parts/lcsc/C1.glb";
        // A closed square pyramid in mm: its apex cannot come from the fallback body's box.
        let mut builder = MeshBuilder::new();
        let grey = builder.add_material(Material::named("body"));
        let base = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
        let normals = Normals::Crease { domain: 0, angle: 0.5 };
        assert!(builder.polygon(grey, &[base[3], base[2], base[1], base[0]], normals), "the base is a polygon");
        for i in 0..4 {
            assert!(builder.polygon(grey, &[base[i], base[(i + 1) % 4], [0.0, 0.0, 2.0]], normals),
                "pyramid side {i} is a triangle");
        }
        let bytes: Arc<[u8]> = write_glb(&builder.finish()).into();
        let assets = Arc::new(fab_model::ElecAssets::from([(asset.into(), bytes)]));
        let stock = fab_elec_fixtures::docs("ledctl").expect("the controller has stock documents");
        // A plate holds files: the stock's empty system document is none (`Doc::is_file`).
        let mut texts: fab_model::Docs = stock.docs().iter()
            .filter(|d| d.is_file()).map(|d| (d.name.clone(), d.text.clone())).collect();
        let circuit = texts.get_mut("ledctl.ckt.splash").expect("the stock controller has a circuit");
        let edited = circuit.replace("params: {part: \"LDO_3V3_SOT23-5\"", "params: {part: \"lcsc:C1\"");
        assert_ne!(edited, circuit.as_ref(), "the regulator now uses the imported part");
        *circuit = edited.into();
        texts.insert("parts/lcsc/C1.part.splash".into(), Arc::from(r#"let e = mod.elec
let f = e.f
e.define("lcsc:C1", {
    kind: @regulator
    symbol: f.ic_symbol("C1", {left: [["VIN", @power_in], ["EN", @in]] right: [["VOUT", @power_out]]
        bottom: [["GND", @power_in]] top: [["NC", @no_connect]]})
    footprint: mod.std.sot23({pins: 5})
    pads: {VIN: 1 GND: 2 EN: 3 NC: 4 VOUT: 5}
    body: {mesh: "C1.glb" height: 2mm offset: [0.3mm, -0.2mm, 0.4mm] rotation: [0deg, 0deg, 30deg]}
})
"#));
        (Arc::new(texts), assets)
    }

    /// A plate's imported body comes from its assets, whether unsaved, saved or recovered with
    /// only its working copy, in the case and in the electronics engine's design and 3D scene.
    /// The posed pyramid apex distinguishes its mesh from the plan box.
    #[test]
    fn a_plate_resolves_part_meshes_from_its_assets() {
        use fab_elec_core::to_mm;
        use fab_elec_import::cache::MeshCache;
        use fab_elec_parts::BodySource;
        use fab_model::{project, ElecAssets, FabModel};
        use std::path::{Path, PathBuf};

        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .expect("the clock is after the epoch").as_nanos();
        let dir = std::env::temp_dir().join(format!("fab-plate-assets-{}-{unique}", std::process::id()));
        std::fs::create_dir(&dir).expect("create the temporary project folder");
        struct TempProject(PathBuf);
        impl Drop for TempProject {
            fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
        }
        let _project = TempProject(dir.clone());
        // Tests run in the package folder. A relative filesystem read cannot stand in for the
        // plate's asset; nothing here changes the process working directory.
        let asset = "parts/lcsc/C1.glb";
        assert!(!Path::new(asset).exists(), "the process folder has no substitute mesh");
        let (docs, assets) = imported_mesh_plate();
        let hash = makepad_core_util::sha256::sha256_hex(assets.get(asset).expect("the imported plate has its mesh"));
        let key = format!("asset:{hash}/{asset}");
        let mut resolved = docs_design(&docs, &assets, None).expect("the plate's documents evaluate with their assets");
        let unit = resolved.unit_by_name("ledctl").expect("the controller evaluates");
        let component = unit.circuit.comp("reg.u").expect("the regulator was placed");
        assert_eq!(component.part.body.as_ref().expect("the part has a body").source, BodySource::Mesh(key.clone()),
            "the body carries its content-addressed asset key");
        let board = unit.board.as_deref().expect("the controller has a board");
        let mech = fab_elec_mech::board_mech(board, &unit.circuit);
        let body = mech.bodies.iter().find(|b| b.path == "reg.u").expect("the mesh has a board pose");
        let [x, y, z] = body.pose.apply_f([0.0, 0.0, 2e6]).map(|v| v * 1e-6);
        let apex = [x - 25.0, 3.0 + z, 15.0 - y];
        let corner = [to_mm(body.max.x) - 25.0, 3.0 + to_mm(mech.thickness + body.height), 15.0 - to_mm(body.max.y)];
        let circuit = unit.circuit.clone();
        let part = component.part.clone();
        resolved.resolve_meshes(&BTreeMap::from([(asset.to_string(), key.clone())]));
        assert!(Arc::ptr_eq(&circuit, &resolved.units[0].circuit), "already resolved meshes keep the shared circuit");
        assert!(Arc::ptr_eq(&part, &resolved.units[0].circuit.comp("reg.u").expect("the regulator remains").part),
            "already resolved meshes keep the shared part");
        let cached = MeshCache::shared().get(Path::new(&key)).expect("the virtual key reads without a file");
        MeshCache::shared().put(&key, b"not parsed again").expect("an existing key is a no-op");
        assert!(Arc::ptr_eq(&cached.mesh, &MeshCache::shared().get(Path::new(&key)).expect("the asset stays cached").mesh),
            "a repeated put preserves the parsed mesh");
        let missing = format!("asset:{hash}/parts/lcsc/missing.glb");
        let issue = MeshCache::shared().get(Path::new(&missing)).expect_err("an unknown virtual key is unavailable");
        assert!(issue.field.contains(&missing), "the cache issue names the missing key");

        // The electronics engine (the Circuit tab, the board's 3D view) loads the same plate: its
        // design reads the body from the assets, and its scene hands the view the asset key.
        let (engine, engine_docs, _, _) = plate_project(&docs, &assets, None);
        assert!(engine_docs.is_some(), "the engine holds the plate's documents");
        let engine_unit = engine.unit_by_name("ledctl").expect("the engine evaluates the controller with its assets");
        let engine_body = engine_unit.circuit.comp("reg.u").expect("the engine places the regulator").part.body.clone();
        assert_eq!(engine_body.expect("the engine's part has a body").source, BodySource::Mesh(key.clone()),
            "the engine's body reads the asset key");
        let scene = scene_of(&engine, &Pose::default());
        let body = scene.boards.iter().flat_map(|b| &b.bodies).find(|b| b.mesh == fab_elec_mech::scene::MeshRef::Mesh(key.clone()))
            .expect("the 3D view's scene names the asset key");
        assert!(!fab_elec_mech::mesh::file_body_meshes(&key, body.class).expect("the view reads the asset without a file").is_empty(),
            "the view draws the asset's mesh");
        let (bare, _, _, _) = plate_project(&docs, &ElecAssets::new(), None);
        let waiting = bare.unit_by_name("ledctl").expect("without its assets the controller still evaluates in the engine")
            .circuit.comp("reg.u").expect("the engine places the regulator").part.body.clone().expect("the regulator keeps a body");
        assert_eq!((waiting.source, waiting.missing_mesh.as_deref()), (BodySource::Extrude, Some("parts/lcsc/C1.glb")),
            "without its asset the regulator is its extruded courtyard, waiting for the mesh");
        assert_eq!(bare.missing_meshes(), ["parts/lcsc/C1.glb"], "the engine's design lists the missing mesh");

        let env = doc_env(&docs, &assets);
        assert!(env.same(&doc_env(&docs, &assets)), "the same documents and assets reuse the env");
        assert!(!env.same(&doc_env(&Arc::new((*docs).clone()), &assets)), "the documents pointer is part of the cache key");
        assert!(!env.same(&doc_env(&docs, &Arc::new((*assets).clone()))), "the assets pointer is part of the cache key");
        let source = r#"use mod.model.*
use mod.fab.*
let pcb = board("ledctl")
let frame = {cx: 25mm cy: 15mm y0: 3mm thickness: pcb.thickness}
object(board_solid(pcb, board_bodies("ledctl"), frame), name: "Board")
"#;
        let mut model = FabModel::with_script("case", "case.cad.splash", source);
        model.set_docs(docs.clone());
        model.set_elec_assets(assets.clone());
        let session = || {
            let mut s = fab_ai::Session::new(fab_plate::machine::Machine::dual_nozzle_350(), dir.join("Documents"), fab_model::Modelling::Exact);
            s.model.set_env(shared_env());
            s.env_for = Some(Arc::new(doc_env));
            s
        };
        let vertices = |s: &mut fab_ai::Session, ev: &Evaluated| {
            let object = ev.placed_part(0);
            assert_eq!(object.name, "Board", "the case builds the board object");
            s.eval.object_mesh(&object.object).expect("the board has a model-frame mesh").vertices
        };
        let has_vertex = |vertices: &[makepad_csg_math::Vec3d], p: [f64; 3]| vertices.iter().any(|v| {
            (v.x - p[0]).abs() < 1e-6 && (v.y - p[1]).abs() < 1e-6 && (v.z - p[2]).abs() < 1e-6
        });
        let store = fab_ai::plates::PlateStore::under(&dir.join("working"), &dir.join("Documents"));
        let mut unsaved = session();
        unsaved.store = Some(store.clone());
        let ev = unsaved.replace_model(model, None).expect("the unsaved plate builds");
        assert!(unsaved.path.is_none(), "the plate has never been saved to a project");
        assert!(has_vertex(&vertices(&mut unsaved, &ev), apex), "the unsaved Board includes the posed apex");

        let saved_dir = dir.join("saved");
        std::fs::create_dir(&saved_dir).expect("create the saved project folder");
        let path = saved_dir.join("plate.fab.splash");
        project::save(&unsaved.model, &path).expect("save the project with its documents and binary assets");
        let loaded = project::load(&path, &shared_env()).expect("reload the saved project");
        assert_eq!(loaded.docs(), &docs, "saved documents return unchanged");
        assert_eq!(loaded.elec_assets(), &assets, "saved assets return byte for byte");
        assert_eq!(fab_elec_lang::part_assets(&project::elec_dir(&path)).expect("list saved assets"), vec![asset],
            "the shared part walk separates assets from documents");
        let mut reloaded = session();
        let ev = reloaded.replace_model(loaded, Some(path.clone())).expect("the reloaded plate builds");
        assert!(has_vertex(&vertices(&mut reloaded, &ev), apex), "the reloaded Board includes the posed apex");
        drop(reloaded);
        std::fs::remove_dir_all(&saved_dir).expect("remove the saved project before working-copy recovery");
        assert!(!path.exists(), "recovery has no saved project to read");

        unsaved.autosave().expect("autosave the unsaved plate and its assets");
        let plate = unsaved.plate.clone().expect("the working copy belongs to a plate");
        drop(unsaved);
        let mut recovered = session();
        recovered.store = Some(store);
        let ev = recovered.recover().expect("the bed has a working copy").expect("the recovered plate builds");
        assert_eq!(recovered.plate.as_ref(), Some(&plate), "the same plate returns from the working copy");
        assert!(recovered.path.is_none(), "the recovered plate has no project path");
        assert_eq!(recovered.model.docs(), &docs, "working-copy documents return unchanged");
        assert_eq!(recovered.model.elec_assets(), &assets, "working-copy assets return byte for byte");
        assert!(has_vertex(&vertices(&mut recovered, &ev), apex), "the recovered Board includes the posed apex");

        let invalid = Arc::new(ElecAssets::from([(asset.into(), Arc::<[u8]>::from(&b"not a glb"[..]))]));
        assert!(!env.same(&doc_env(&docs, &invalid)), "changed asset bytes do not reuse the old env");
        let fallback = docs_design(&docs, &invalid, None).expect("invalid mesh bytes do not reject the design");
        let body = &fallback.units[0].circuit.comp("reg.u").expect("the imported part remains").part.body;
        let invalid_key = format!("asset:{}/{asset}", makepad_core_util::sha256::sha256_hex(b"not a glb"));
        assert_eq!(body.as_ref().expect("the body remains").source, BodySource::Mesh(invalid_key.clone()),
            "a failed registration still resolves to its key, never to a working-directory path");
        assert!(MeshCache::shared().get(Path::new(&invalid_key)).is_err(), "the failed asset reads as unavailable");
        let mut model = FabModel::with_script("invalid mesh", "case.cad.splash", source);
        model.set_docs(docs);
        model.set_elec_assets(invalid);
        let mut broken = session();
        let ev = broken.replace_model(model, None).expect("a non-glb asset falls back without a panic");
        let fallback = vertices(&mut broken, &ev);
        assert!(!has_vertex(&fallback, apex), "invalid bytes do not reuse the earlier valid pyramid");
        assert!(has_vertex(&fallback, corner), "invalid bytes retain the imported body's plan box");
        assert!(!Path::new(asset).exists(), "no case wrote a substitute mesh to the process folder");
    }

    /// Drive the real evaluation/adoption protocol inline, with no scheduler, fill work or clock.
    fn run_mesh_evaluations(engine: &mut Engine, mailbox: &fab_elec_host::Mailbox, mut step: fab_elec_host::Step) -> fab_elec_host::Step {
        let mut rounds = 0;
        loop {
            assert!(step.rejected.is_empty(), "mesh evaluation accepts its commands: {:?}", step.rejected);
            if step.evals.is_empty() {
                return step;
            }
            // an engine that keeps asking (its documents never caught up) fails here, not hangs
            rounds += 1;
            assert!(rounds <= 8, "the engine settles within a few evaluations");
            assert_eq!(step.evals.len(), 1, "only one mesh evaluation runs at a time");
            for job in step.evals {
                mailbox.result(job.run());
            }
            step = engine.step(mailbox.take(), &mut |_| {});
        }
    }

    /// A verified value edit re-lowers the imported part, then adoption restores its cache key.
    #[test]
    fn an_imported_mesh_survives_a_verified_circuit_edit() {
        use fab_elec_circuit::{CircuitOp, QtyUnit, Quantity, Value};
        use fab_elec_design::EntryKind;
        use fab_elec_parts::BodySource;
        let (texts, assets) = imported_mesh_plate();
        let (design, docs, keys, _) = plate_project(&texts, &assets, None);
        let key = keys.get("parts/lcsc/C1.glb").expect("loading registers the mesh key").clone();
        let mut engine = Engine::new(design, Arc::new(Factories::new()), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), "mesh edit".into())
            .with_docs(docs.expect("the imported plate has documents")).with_mesh_keys(keys);
        let unit = engine.design().unit_by_name("ledctl").expect("the imported controller loads");
        let before = unit.circuit.clone();
        let mailbox = fab_elec_host::Mailbox::default();
        mailbox.push(Cmd::Commit {
            ops: vec![DesignOp::Circuit { unit: unit.id, op: CircuitOp::SetValue {
                comp: unit.circuit.comp("mcu.boot_r").expect("the controller has a boot resistor").id,
                value: Value { text: "4.7k".into(), qty: Some(Quantity { si: 4700.0, unit: QtyUnit::Ohm }), tol: None },
            } }],
            place: vec![], label: "value".into(), circuits: vec![], expect: None, by: By::default(), ticket: None,
        });
        let requested = engine.step(mailbox.take(), &mut |_| {});
        assert_eq!(requested.evals.len(), 1, "the value edit requests an evaluation");
        assert!(requested.evals[0].verify.is_some(), "the value edit takes the verified commit path");
        let finished = run_mesh_evaluations(&mut engine, &mailbox, requested);
        assert!(!finished.waiting, "adoption completes the verified value edit");
        let unit = engine.design().unit_by_name("ledctl").expect("adoption retains the controller");
        assert!(!Arc::ptr_eq(&before, &unit.circuit), "the test exercises adoption of a re-lowered circuit");
        assert_eq!(unit.circuit.comp("mcu.boot_r").and_then(|comp| comp.value.as_ref()).and_then(|value| value.qty).map(|qty| qty.si),
            Some(4700.0), "the adopted circuit has the committed resistor value");
        let body = unit.circuit.comp("reg.u").expect("adoption retains the imported regulator").part.body.as_ref()
            .expect("the imported regulator retains its body");
        assert_eq!(body.source, BodySource::Mesh(key), "a re-evaluated imported body keeps its registered mesh key");
        assert_eq!(engine.log().entries.len(), 1, "the verified edit creates one undo entry");
        assert_eq!(engine.log().entries[0].kind, EntryKind::Eval, "the edit was logged through evaluation adoption");
    }

    /// Registering a missing mesh gives the waiting unit its body without a text edit or undo entry.
    #[test]
    fn an_asset_added_to_the_same_bed_re_evaluates_without_history() {
        use fab_elec_parts::BodySource;
        let (texts, assets) = imported_mesh_plate();
        let (design, docs, keys, _) = plate_project(&texts, &fab_model::ElecAssets::new(), None);
        assert_eq!(design.missing_meshes(), ["parts/lcsc/C1.glb"], "the imported controller evaluates, waiting for its asset");
        let mut engine = Engine::new(design, Arc::new(Factories::new()), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), "mesh addition".into())
            .with_docs(docs.expect("the load holds the plate's documents")).with_mesh_keys(keys);
        let log = engine.log().clone();
        let sources = engine.docs().expect("the engine has documents").sources().clone();
        let keys = asset_keys(&assets);
        let key = keys.get("parts/lcsc/C1.glb").expect("the new mesh is registered").clone();
        let mailbox = fab_elec_host::Mailbox::default();
        mailbox.push(Cmd::Docs {
            set: keys.into_iter().map(|(name, key)| DocSet::Asset { name, key }).collect(),
            label: "assets added".into(), by: By::default(), ticket: None,
        });
        let requested = engine.step(mailbox.take(), &mut |_| {});
        assert_eq!(requested.evals.len(), 1, "asset registration alone requests an evaluation");
        assert!(requested.evals[0].verify.is_none(), "asset registration evaluates without creating a commit");
        let docs = engine.docs().expect("asset registration retains the documents");
        assert!(docs.behind(), "new asset names make the design behind its sources");
        assert!(!docs.same_texts(&sources), "a job from before asset registration is stale even with identical text");
        assert!(requested.evals[0].prev.assets.is_empty(), "reuse remembers the assets of the previous evaluation");
        let finished = run_mesh_evaluations(&mut engine, &mailbox, requested);
        assert!(!finished.waiting, "the new asset evaluation reaches idle");
        let unit = engine.design().unit_by_name("ledctl").expect("the controller evaluates after its asset arrives");
        let body = unit.circuit.comp("reg.u").expect("the new unit has its imported regulator").part.body.as_ref()
            .expect("the imported regulator has a body");
        assert_eq!(body.source, BodySource::Mesh(key), "the newly evaluated unit uses the registered mesh key");
        assert!(!engine.docs().expect("the engine retains documents").behind(), "adoption follows the new asset list");
        assert_eq!(engine.docs().expect("the engine retains documents").texts(), texts, "adding assets leaves the document text unchanged");
        assert_eq!(engine.log(), &log, "asset registration and evaluation leave history unchanged");
    }

    /// The plate's mesh takes precedence over the library's. A cached model is visible on
    /// load and through an edit, and a later library arrival preserves the edit and its history.
    #[test]
    fn library_models_resolve_on_load_and_arrival_and_preserve_project_files() {
        use fab_elec_circuit::{CircuitOp, QtyUnit, Quantity, Value};
        use fab_elec_mech::scene::MeshRef;
        use fab_elec_parts::BodySource;
        // The library's models are EasyEDA's: this test is of a person who turned EasyEDA on.
        crate::part_models::set_sources(fab::model_sources::ModelSource::ALL.iter().fold(0, |bits, s| bits | s.bit()));
        let demo = crate::demo_part::DEMOS.iter().find(|demo| demo.key == "ledavr").expect("the LED demo");
        let docs: fab_model::Docs = demo.files.iter()
            .filter(|(name, _)| fab_elec_lang::DocKind::of_name(name).is_some())
            .map(|(name, text)| (name.to_string(), Arc::<str>::from(*text))).collect();
        let named = plate_project(&docs, &fab_model::ElecAssets::new(), None).0.missing_meshes();
        assert_eq!(named.len(), 8, "without a library the demo waits for its eight models: {named:?}");
        // The library holds all but the last model; the plate holds the first as its own file.
        let glb = imported_mesh_plate().1["parts/lcsc/C1.glb"].clone();
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .expect("the clock is after the epoch").as_nanos();
        let root = std::env::temp_dir().join(format!("fab-part-library-{}-{unique}", std::process::id()));
        let library_file = |name: &str| {
            let number = name.strip_prefix("parts/lcsc/").and_then(|n| n.strip_suffix(".glb")).expect("an LCSC model path");
            root.join("lcsc").join(number).join(format!("{number}.glb"))
        };
        for name in &named[..7] {
            let file = library_file(name);
            std::fs::create_dir_all(file.parent().expect("the entry's folder")).expect("the library entry");
            std::fs::write(&file, &glb).expect("the library's model");
        }
        let (own, lacking) = (&named[0], &named[7]);
        let assets = fab_model::ElecAssets::from([(own.clone(), glb.clone())]);
        let mut expected: BTreeSet<String> = named[1..7].iter().map(|name| library_file(name).display().to_string()).collect();
        expected.insert(asset_keys(&assets)[own].clone());
        let mesh_keys = |design: &Design| -> BTreeSet<String> {
            design.units.iter().flat_map(|unit| unit.circuit.comps.iter())
                .filter_map(|comp| match &comp.part.body.as_ref()?.source {
                    BodySource::Mesh(key) => Some(key.clone()),
                    _ => None,
                }).collect()
        };
        let check = |design: &Design, what: &str| {
            assert_eq!(mesh_keys(design), expected, "{what}: the plate's model is its file, the library's six are the library's files");
            assert_eq!(design.missing_meshes(), [lacking.clone()], "{what}: only the model the library lacks waits for a fetch");
        };

        let (design, engine_docs, keys, library) = plate_project(&docs, &assets, Some(&root));
        check(&design, "the first design");
        let (available, _) = crate::part_models::fetchable(&fab_elec_import::easyeda::Lcsc, &design.missing_meshes());
        assert_eq!(available.len(), 1, "the queue needs only the model missing from both the plate and the library");
        let engine_docs = engine_docs.expect("the plate has documents");
        assert_eq!(engine_docs.sources().assets(), [own.clone()], "the library's models are no plate files");
        let scene = scene_of(&design, &Pose::default());
        let shown = library_file(&named[1]).display().to_string();
        assert!(scene.boards.iter().flat_map(|board| &board.bodies).any(|body| body.mesh == MeshRef::Mesh(shown.clone())),
            "the first scene draws the library's model");
        assert!(fab_elec_import::cache::MeshCache::shared().get(std::path::Path::new(&shown)).is_ok(), "the library's model reads as a mesh");
        // The card's and the AI's read of that part's model: the library's EasyEDA model, by its
        // note; this computer's KiCad choice does not apply to it.
        let with_model = design.units.iter().flat_map(|unit| unit.circuit.comps.iter())
            .find(|comp| comp.part.body.as_ref().is_some_and(|body| body.source == BodySource::Mesh(shown.clone())))
            .expect("a part drawn with the library's model");
        let part = || ("part".to_string(), with_model.path.clone());
        let read = fab_elec_host::model_actions::model_read(&design, None, &[part()]).expect("the model read");
        assert!(read.contains("body: \"easyeda\"") && read.contains("from: \"EasyEDA part service\"") && read.contains("here: true")
            && read.contains("easyeda: true") && read.contains("body_source: \"easyeda\"")
            && read.contains("{source: \"kicad\" offered: false why: \"no KiCad model\"}")
            && read.contains("{source: \"plain\" offered: true why: \"\"}"), "{read}");
        let refused = fab_elec_host::model_actions::model_from(&design, &[part(), ("from".into(), "download".into())])
            .expect_err("an EasyEDA model has no KiCad choice");
        assert!(refused.message.contains("no KiCad library model"), "{}", refused.message);

        let mut engine = Engine::new(design, Arc::new(Factories::new()), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), "library".into())
            .with_docs(engine_docs).with_mesh_keys(keys).with_library_keys(library);
        assert!(engine.log().entries.is_empty(), "the library's models are no step to undo");
        let unit = engine.design().unit_by_name("ledavr").expect("the LED chaser loads");
        let before = unit.circuit.clone();
        let mailbox = fab_elec_host::Mailbox::default();
        mailbox.push(Cmd::Commit {
            ops: vec![DesignOp::Circuit { unit: unit.id, op: CircuitOp::SetValue {
                comp: unit.circuit.comp("mcu.rst_r").expect("the chaser has a reset resistor").id,
                value: Value { text: "4.7k".into(), qty: Some(Quantity { si: 4700.0, unit: QtyUnit::Ohm }), tol: None },
            } }],
            place: vec![], label: "value".into(), circuits: vec![], expect: None, by: By::default(), ticket: None,
        });
        let requested = engine.step(mailbox.take(), &mut |_| {});
        assert!(!run_mesh_evaluations(&mut engine, &mailbox, requested).waiting, "the value edit is adopted");
        assert!(!Arc::ptr_eq(&before, &engine.design().unit_by_name("ledavr").expect("the chaser stays").circuit),
            "the edit re-lowered the board");
        check(engine.design(), "after a re-lowering edit");

        check(&docs_design(&docs, &assets, Some(&root)).expect("the plate's env builds"), "the plate's env");

        let last = library_file(lacking);
        std::fs::create_dir_all(last.parent().expect("library entry")).expect("create the entry for the last model");
        std::fs::write(&last, &glb).expect("the last model arrives");
        let history = engine.log().clone();
        let texts = engine.docs().unwrap().texts();
        // Include the plate-owned name too, as when a fetch completes after a project file is added.
        let arrivals = library_meshes(Some(&root), &fab_model::ElecAssets::new());
        mailbox.push(Cmd::LibraryModels(arrivals.into_iter().collect()));
        let requested = engine.step(mailbox.take(), &mut |_| {});
        assert!(requested.docs.is_none(), "registering the library keys emits no project write");
        assert_eq!(requested.evals.len(), 1, "the missing model triggers an evaluation");
        assert!(requested.evals[0].verify.is_none(), "library arrival uses a plain evaluation");
        let finished = run_mesh_evaluations(&mut engine, &mailbox, requested);
        assert!(!finished.waiting && finished.docs.is_none(), "adoption settles without writing project files");
        let refreshed = engine.docs().unwrap();
        assert_eq!(refreshed.texts(), texts, "the project's edited documents are unchanged");
        assert_eq!(refreshed.sources().assets(), [own.clone()], "the plate still owns just its original asset");
        assert_eq!(engine.log(), &history, "the user's edit remains the only history entry");
        assert!(engine.design().missing_meshes().is_empty(), "the last placeholder is replaced");
        expected.insert(last.to_str().unwrap().to_owned());
        assert_eq!(mesh_keys(engine.design()), expected, "the live design uses the plate's own mesh and all seven library files");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn case_findings_follow_the_case_and_the_board() {
        use fab_elec_circuit::CheckKind;
        use fab_elec_core::{mm, CompRef, FeatureRef, Sel, Severity};
        use fab_model::eval::Evaluator;
        use fab_model::{Change, FabModel, PlaceArg};
        use fab_plate::machine::Machine;

        let mut design = ledctl();
        let unit = &design.units[0];
        let id = unit.id;
        let board = unit.board.as_deref().expect("the fixture has a board");
        let generation = board.generation;
        let first_inputs = board_inputs(&unit.name, board, &unit.circuit, &board.drills());
        let case_board = first_inputs.board.clone();
        let mut inputs = CaseInputs::default();
        inputs.update(first_inputs);
        let mut model = FabModel::with_script("case", "case.cad.splash", r#"use mod.model.*
use mod.fab.*
let pcb = board("ledctl")
let case = enclosure(pcb, {})
object(case.base, name: "Base")
object(case.lid_on, name: "LidOn")
object(board_solid(pcb, board_bodies("ledctl"), case.frame), name: "Board")
"#);
        model.set_env(inputs.env());
        let mut evaluator = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let place = |object: &str, arg| Change::Place { instance: "case".into(), object: object.into(), arg };
        let changes = [
            place("Base", PlaceArg::At(Some([150.0, 150.0]))),
            place("LidOn", PlaceArg::At(Some([150.0, 150.0]))),
            place("LidOn", PlaceArg::Drop(false)),
            place("LidOn", PlaceArg::Print(false)),
            place("Board", PlaceArg::At(Some([150.0, 150.0]))),
            place("Board", PlaceArg::Drop(false)),
            place("Board", PlaceArg::Print(false)),
        ];
        let head = model.head();
        let (_, built) = model.apply(&mut evaluator, "case", head, &changes, None).expect("the framed case builds");
        let (_, ev) = built.expect("the first placement evaluates the case");
        assert_eq!(case_solids(&ev, &unit.name).len(), 2, "case setup: the base and assembled lid resolve through their board frames");
        let findings = case_results(&ev, &design);
        let (_, found_generation, cased, found) = findings.iter().find(|(unit, ..)| *unit == id).expect("passing case: unit 0 has an entry");
        assert!(*cased, "passing case: the board has its case on the plate");
        assert_eq!(*found_generation, generation, "passing case: findings carry the board's generation");
        assert!(found.is_empty(), "passing case: the fixture has no case findings: {found:#?}");

        let unit = &mut design.units[0];
        let usb = unit.circuit.comp("usb.j").expect("the fixture has its receptacle").id;
        let taller = Arc::make_mut(&mut unit.circuit);
        let part = Arc::make_mut(&mut taller.comps[usb.ix()].part);
        part.body.as_mut().expect("the receptacle has a body").height = mm(9.0);
        let board = Arc::make_mut(unit.board.as_mut().expect("the fixture has a board"));
        board.generation += 1;
        let new_generation = board.generation;
        let mut next_inputs = board_inputs(&unit.name, board, &unit.circuit, &board.drills());
        // As in EMECH's taller-body check, keep the enclosure fixed while rebuilding the
        // board's bodies; otherwise the automatic envelope would raise the lid too.
        next_inputs.board = case_board;
        assert!(inputs.update(next_inputs), "body edit: the taller body changes the plate's inputs");
        design.generation += 2;
        model.set_env(inputs.env());
        let (_, mut rebuilt) = model.evaluate(&mut evaluator, None).expect("the taller board rebuilds");
        let findings = case_results(&rebuilt, &design);
        let (_, found_generation, _, found) = findings.iter().find(|(unit, ..)| *unit == id).expect("taller body: unit 0 has an entry");
        assert_eq!(*found_generation, new_generation, "taller body: findings use the new board generation, not the design generation");
        let body = Sel::Feature(FeatureRef::Body(CompRef { board: id, comp: usb }));
        assert!(found.iter().any(|v| v.kind == CheckKind::Mech && v.severity == Severity::Error && v.items.contains(&body)), "taller body: the receptacle has a mechanical error against the assembled lid: {found:#?}");

        rebuilt.objects.clear();
        let cleared = case_results(&rebuilt, &design);
        assert_eq!(cleared, vec![(id, new_generation, false, vec![])], "removed case: a board without case frames has no case and sends an empty list to clear old findings");
    }
