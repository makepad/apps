    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::Condvar;
    use std::time::{Duration, Instant};

    /// What a person asks for: a resize or a move, a parameter, a script, a load.
    fn asked() -> Vec<Job> {
        vec![
            Job::Place { id: 0, moves: Vec::new() },
            Job::Edit { id: 0, edits: Vec::new(), bevel_cap: None },
            Job::Param { id: 0, key: "height".into(), value: PValue::Num(1.0), fallback: None, step: None, asked: Instant::now() },
            Job::Link { id: 0, key: "post.radius".into(), code: "wall * 2".into() },
            Job::Source { id: 0, file: "part.cad.splash".into(), text: String::new(), param: None },
            Job::Call { id: 0, tool: "script".into(), args: Value::Null },
            Job::Open { id: 0, path: PathBuf::from("plate"), name: None },
            Job::Reload { id: 0 },
        ]
    }

    /// What a run sends back when it is ready: nobody is waiting on these, so what a person asks
    /// for goes ahead of them.
    #[test]
    fn what_nobody_waits_on_goes_behind_what_a_person_asks_for() {
        let (file, part) = (String::new(), String::new());
        let stored = fab_model::grown::Stored { inputs: 0, space: 0, level: 0, h: 0.0, bytes: Arc::from(Vec::new()) };
        for job in [
            Job::PatternsGrown,
            Job::Solved(Box::new(Solved { file: file.clone(), part: part.clone(), study: "a study", doing: String::new(), asked: None, grid: None })),
            Job::Grown(Box::new(crate::grow_live::Shown { file: file.clone(), part: part.clone(), run: 0, slot: Default::default() })),
            Job::GrownSettled(Box::new(crate::grow_live::Settled { file, part, run: 0, stored: Arc::new(stored) })),
            Job::ClayTier3Ready { part_object: String::new(), tier2_shape_key: [0; 32], refined: Arc::new(ClayIsland::new(0.2)) },
        ] {
            assert_eq!(class_of(&job), Class::Visible);
        }
    }

    /// The CPU share of the process [`what_a_person_asks_for_starts_within_an_item_of_visible_work_on_every_worker`]
    /// runs in: "every worker" is that process's pool's, which no other test's work holds (in the
    /// test binary's shared pool other tests' fan-outs held two of them, so the slice never held
    /// every worker).
    const OWN_PROCESS_CORES: &str = "8";
    /// Set in that process.
    const OWN_PROCESS: &str = "FAB_PERSON_FIRST_OWN_PROCESS";

    /// Runs test `name` of this module in a child of the test binary with a pool of its own
    /// ([`OWN_PROCESS_CORES`]), failing with the child's panic.
    fn in_own_process(name: &str) {
        let name = format!("model_host::person_first::{name}");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--test-threads=1", &name])
            .env(OWN_PROCESS, "1")
            .env("MAKEPAD_CPU_CORES", OWN_PROCESS_CORES)
            .output()
            .unwrap();
        let all = format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        let panic = all.lines().find(|l| l.contains("panicked at") || l.contains("\"kind\":\"panic\"")).unwrap_or("no panic line");
        assert!(output.status.success() && all.contains(&format!("test {name} ... ok")), "{name} failed in its own process ({}): {panic}\n{all}", output.status);
    }

    /// Lets every item of the round go when the test ends, passed or failed: an item left waiting
    /// held its worker for good, and every other test of the process waited behind it.
    struct LetGo(Arc<(Mutex<(u64, bool)>, Condvar)>);

    impl Drop for LetGo {
        fn drop(&mut self) {
            let (state, moved) = &*self.0;
            state.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
            moved.notify_all();
        }
    }

    /// Why (user): "i cant even resize the mesh it keeps waiting for workers", with the live slice
    /// on every worker at the class the resize ran at. Whatever holds the workers at Visible, what a
    /// person asked for starts when their items in hand end: one item each, no more.
    #[test]
    fn what_a_person_asks_for_starts_within_an_item_of_visible_work_on_every_worker() {
        if std::env::var_os(OWN_PROCESS).is_none() {
            return in_own_process("what_a_person_asks_for_starts_within_an_item_of_visible_work_on_every_worker");
        }
        for job in asked() {
            assert_eq!(class_of(&job), Class::Interactive, "{:?}", job_title(&job));
        }
        let _cx = crate::cx_shared();
        let pool = Cx::new(Box::new(|_, _| {})).task_pool();
        let workers = pool.worker_count();
        // each item holds its worker until the next round of items is let go
        let round = Arc::new((Mutex::new((0u64, false)), Condvar::new()));
        let let_go = LetGo(round.clone());
        let on_items = Arc::new(AtomicUsize::new(0));
        let (slice_pool, slice_round, slice_on) = (pool.clone(), round.clone(), on_items.clone());
        let slice = pool
            .submit_named(Class::Visible, "a live slice", move || {
                slice_pool.fan_out(workers * 4096, |_| {
                    slice_on.fetch_add(1, Ordering::AcqRel);
                    let (state, moved) = &*slice_round;
                    let mut at = state.lock().unwrap();
                    let began = at.0;
                    while at.0 == began && !at.1 {
                        at = moved.wait(at).unwrap();
                    }
                    drop(at);
                    slice_on.fetch_sub(1, Ordering::AcqRel);
                });
            })
            .unwrap();
        let waiting = Instant::now();
        while on_items.load(Ordering::Acquire) < workers {
            assert!(waiting.elapsed() < Duration::from_secs(120), "the slice never held every worker");
            std::thread::sleep(Duration::from_millis(1));
        }
        for job in asked() {
            let started = Arc::new(AtomicBool::new(false));
            let start = started.clone();
            pool.submit_named(class_of(&job), "a person's job", move || start.store(true, Ordering::Release)).unwrap().detach();
            // the items in hand end, and only those
            round.0.lock().unwrap().0 += 1;
            round.1.notify_all();
            let waiting = Instant::now();
            while !started.load(Ordering::Acquire) {
                assert!(waiting.elapsed() < Duration::from_secs(60), "{:?} found no worker", job_title(&job));
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        drop(let_go);
        // a test thread may not block on a pool task (`join` refuses: WouldBlockUi): the let-go
        // slice's items end, each released above, and the task with them
        while !slice.is_finished() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn quit_without_a_session_answers_and_finishes_its_job() {
        let _cx = crate::cx_owned();
        let (send, answers) = std::sync::mpsc::channel();
        let mut cx = Cx::new(Box::new(move |_, event| {
            if let Event::Actions(actions) = event {
                for action in actions {
                    match action.downcast_ref::<HostAction>() {
                        Some(HostAction::Quit { id }) => send.send(*id).unwrap(),
                        Some(HostAction::QuitHostGone { .. }) => panic!("the quit ran on a live model host"),
                        _ => (),
                    }
                }
            }
        }));
        let mut host = ModelHost::start_in(&cx, false, &crate::dirs::FabDirs::system());
        let id = host.reserve_call_id();
        let reply = Arc::new(QuitReply { id, answered: false.into() });
        let handle = JobSpec::new("Saving the plate before quitting").start();
        let job_id = handle.id();
        let (done, ran) = std::sync::mpsc::channel();
        host.strand.submit(Class::Interactive, Ticket::none(), move |state| {
            state.session = None;
            let quit = Job::Quit { reply, asked: Instant::now() };
            state.run((quit, Some(handle), Author::Person), Ticket::none());
            done.send(()).unwrap();
        }).detach();
        ran.recv().unwrap();
        cx.handle_action_receiver();
        assert_eq!(answers.try_iter().collect::<Vec<_>>(), [id]);
        // The job board removes a fleeting success from its history.
        assert!(jobs::board().get(job_id).is_none_or(|j| matches!(j.end, jobs::JobEnd::Done { next: None })));
    }

    /// Runs `f` on the model host's worker, on its state, and gives back what it returns.
    fn on_worker<T: Send + 'static>(host: &ModelHost, f: impl FnOnce(&mut HostState) -> T + Send + 'static) -> T {
        let (done, ran) = std::sync::mpsc::channel();
        host.strand.submit(Class::Interactive, Ticket::none(), move |state| done.send(f(state)).unwrap()).detach();
        ran.recv().unwrap()
    }

    #[test]
    fn the_snapshot_service_answers_caps_get_and_refuses_peer_opens() {
        use crate::snapshot_service::{take_requests, CALLBACKS};
        use std::{ffi::c_void, sync::mpsc};
        type EventSink = mpsc::Sender<(u32, Vec<u8>)>;
        extern "C" fn record(ctx: *mut c_void, kind: u32, ptr: *const u8, len: usize) -> bool {
            let tx = unsafe { &*(ctx as *const EventSink) };
            let bytes = if len == 0 { Vec::new() } else { unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec() };
            let sent = tx.send((kind, bytes)).is_ok();
            if kind != 0 { drop(unsafe { Arc::from_raw(ctx as *const EventSink) }); }
            sent
        }
        fn request(host: &mut ModelHost, args: &str, bytes: Option<&[u8]>) -> Result<Vec<u8>, String> {
            let (open, close, data) = CALLBACKS;
            let (tx, rx) = mpsc::channel::<(u32, Vec<u8>)>();
            let ctx = Arc::into_raw(Arc::new(tx)) as *mut c_void;
            let id = open(args.as_ptr(), args.len(), record, ctx);
            if let Some(bytes) = bytes.filter(|_| id != 0) { assert!(data(id, bytes.as_ptr(), bytes.len())); }
            for request in take_requests() { host.snapshot_request(request); }
            let (kind, bytes) = rx.recv().unwrap();
            if kind == 2 {
                close(id);
                return Err(String::from_utf8(bytes).unwrap());
            }
            assert_ne!(id, 0);
            assert_eq!(kind, 0, "one DATA record");
            assert_eq!(rx.recv().unwrap(), (1, vec![]), "then a normal end");
            close(id);
            assert!(rx.try_recv().is_err(), "close sent no further reply");
            Ok(bytes)
        }
        let _owner = crate::cx_owned();
        let (tx, updates) = mpsc::channel();
        let mut cx = Cx::new(Box::new(move |_, event| {
            if let Event::Actions(actions) = event {
                for action in actions {
                    if let Some(HostAction::Done(done)) = action.downcast_ref::<HostAction>() {
                        if done.update.is_some() { tx.send(done.status.name.clone()).unwrap(); }
                    }
                }
            }
        }));
        let root = std::env::temp_dir().join(format!("fab-shot-service-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dirs = crate::dirs::FabDirs::under(&root);
        let mut host = ModelHost::start_in(&cx, false, &dirs);
        let caps = request(&mut host, "op=caps", None).unwrap();
        assert_eq!(makepad_strict_json::parse(&caps).unwrap(),
            makepad_strict_json::parse(br#"{"opens":[{"media":"application/x-makepad-plate","peer":false}]}"#).unwrap());
        assert_eq!(request(&mut host, "op=get", None).unwrap_err(), "Fab has no plate open");
        let store = fab_ai::plates::PlateStore::under(&dirs.app_data, &dirs.documents);
        let for_worker = store.clone();
        let file = "fold.cad.splash";
        let source = format!("{}let fold = m.box({{size: [2mm 2mm 1mm]}})\nobject(fold)\n", fab_model::program::EMPTY);
        let edit = source.replace("1mm", "3mm");
        let expected = fab_model::FabModel::with_script("fold", file, &edit).content();
        let original = on_worker(&host, move |state| {
            // Keep this test focused on the model and its replies; thumbnail rendering is independent.
            state.paint_seen.extend(crate::demo_part::DEMOS.iter().map(|d| format!("demo:{}", d.key)));
            let s = state.session.as_mut().unwrap();
            s.store = Some(for_worker);
            s.replace_model(fab_model::FabModel::with_script("fold", file, &source), None).unwrap();
            let id = s.plate.clone().unwrap();
            state.paint_seen.insert(id.clone());
            id
        });
        host.set_source(file.into(), edit);
        let shot = makepad_remote::snapshot::decode(&request(&mut host, "op=get", None).unwrap()).unwrap();
        assert_eq!((&*shot.media, &*shot.name, shot.git), ("application/x-makepad-plate", "fold", None));
        let open = "op=open media=application/x-makepad-plate";
        assert_eq!(request(&mut host, &format!("{open} origin=peer"), Some(&shot.bytes)).unwrap_err(),
            "This Fab doesn't open plates from other people yet.");
        assert!(request(&mut host, "op=open media=text/plain origin=mine", None).is_err());
        assert!(request(&mut host, "op=open media=application/x-makepad-plate", None).is_err());
        assert!(request(&mut host, "op=other", None).is_err());
        assert_eq!(store.list().len(), 1, "refusals did not open a plate");
        let opened = request(&mut host, &format!("{open} origin=mine"), Some(&shot.bytes)).unwrap();
        let opened = makepad_strict_json::parse(&opened).unwrap();
        assert_eq!(opened.get("opened").and_then(Value::as_str), Some("fold 2"));
        let bed = on_worker(&host, |state| state.session.as_ref().unwrap().plate.clone().unwrap());
        assert_ne!(bed, original);
        assert!(store.read(&original).is_some());
        assert_eq!(store.working_model(&bed).unwrap().unwrap().content(), expected, "get captured the queued edit");
        cx.handle_action_receiver();
        assert!(updates.try_iter().any(|name| name == "fold 2"), "the viewport received the new plate");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Why: a job that panicked on the model worker left whoever waited on it waiting for good
    /// (the strand keeps the panic in a handle nobody holds), and a call through the app service
    /// waits for its answer however long it takes. Its caller gets an error: with a plate open
    /// as a failed Done (the window's failed-job path), without one as a bare answer. Its job
    /// card ends failed, the worker stops saying it is busy with it, and the next job runs.
    #[test]
    fn a_job_that_panics_answers_its_caller_with_an_error() {
        let _cx = crate::cx_owned();
        let (send, answers) = std::sync::mpsc::channel();
        let mut cx = Cx::new(Box::new(move |_, event| {
            if let Event::Actions(actions) = event {
                for action in actions {
                    match action.downcast_ref::<HostAction>() {
                        Some(HostAction::Done(done)) => send.send(("done", done.id, done.ok, done.text.clone())).unwrap(),
                        Some(HostAction::Answered { id, ok, text, .. }) => send.send(("answered", *id, *ok, text.clone())).unwrap(),
                        _ => (),
                    }
                }
            }
        }));
        let mut host = ModelHost::start_in(&cx, false, &crate::dirs::FabDirs::system());
        // with the session the host started with
        let open = host.reserve_call_id();
        on_worker(&host, move |state| run_answering(state, Owed::Call(open), |_| panic!("a bug in a job")));
        // without one, a call's own run panics on the way every job takes
        on_worker(&host, |state| state.session = None);
        let bare = host.reserve_call_id();
        let handle = JobSpec::new("Inspecting the plate").start();
        let job_id = handle.id();
        host.queue_with(Job::Call { id: bare, tool: "inspect".into(), args: Value::Null }, Some(handle), Author::Person, None);
        let busy = on_worker(&host, |state| state.words.lock().unwrap().doing.clone());
        assert_eq!(busy, None, "the worker still says it is busy with the job that crashed");
        cx.handle_action_receiver();
        let got: Vec<_> = answers.try_iter().filter(|a| a.1 == open || a.1 == bare).collect();
        let crashed = |text: &String| text.contains("crashed on this job");
        assert!(matches!(&got[..], [("done", a, false, t), ("answered", b, false, u)] if *a == open && *b == bare && crashed(t) && crashed(u)),
            "each caller gets an error, a failed Done with a plate open and a bare answer without: {got:?}");
        assert!(jobs::board().get(job_id).is_some_and(|j| matches!(j.end, jobs::JobEnd::Failed { .. })), "the crashed job's card ends failed");
    }

    /// Why: a quit dropped every edit still queued behind a long job (the pool's close drops a
    /// strand's queued jobs), and the code panel's last typing with them. A quit's answer comes
    /// after the model host has run and saved every edit queued before it, so what the person saw
    /// is in the working copy when the app quits on that answer. Work nobody waits on, queued
    /// before the quit, is left (here the test prints' choice): the quit waits for edits only.
    /// With none queued or running and the plate saved, it waits for no job: a quit that waited
    /// 8 s behind the worker's job under a slow first run of its code answers while a long job
    /// still holds the worker.
    #[test]
    fn a_quit_answers_once_the_edit_queued_behind_a_long_job_is_saved() {
        let _cx = crate::cx_owned();
        if std::env::var_os(OWN_PROCESS).is_none() {
            return in_own_process("a_quit_answers_once_the_edit_queued_behind_a_long_job_is_saved");
        }
        let root = std::env::temp_dir().join(format!("fab-quit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // this process's own home: the store below it is the test's (`user_home`)
        std::env::set_var("MAKEPAD_TEST_HOME", &root);
        let answered = Arc::new(Mutex::new(Vec::new()));
        let seen = answered.clone();
        let mut cx = Cx::new(Box::new(move |_, event| {
            if let Event::Actions(actions) = event {
                for action in actions {
                    if let Some(HostAction::Quit { id }) = action.downcast_ref::<HostAction>() {
                        seen.lock().unwrap().push(*id);
                    }
                }
            }
        }));
        let mut host = ModelHost::start_in(&cx, true, &crate::dirs::FabDirs::system());
        let source = |x: u32| format!("{}let block = m.box({{size: [{x}mm 10mm 10mm]}})\nobject(block)\n", fab_model::program::EMPTY);
        let first = source(10);
        host.strand.submit(Class::Interactive, Ticket::none(), move |state| {
            let session = state.session.as_mut().expect("the model host's first job made its session");
            session.replace_model(fab_model::FabModel::with_script("block", "block.cad.splash", &first), None).unwrap();
            session.autosave().unwrap();
        }).detach();
        // A long job holds the model worker while the edit and the quit queue behind it.
        let held = Arc::new((Mutex::new(false), Condvar::new()));
        let hold = held.clone();
        host.strand.submit(Class::Interactive, Ticket::none(), move |_| {
            let (open, moved) = &*hold;
            let mut open = open.lock().unwrap();
            while !*open {
                open = moved.wait(open).unwrap();
            }
        }).detach();
        let typed = source(20);
        host.set_source("block.cad.splash".into(), typed.clone());
        host.queue(Job::TestMode(true));
        let quit = host.quit(None);
        {
            let (open, moved) = &*held;
            *open.lock().unwrap() = true;
            moved.notify_all();
        }
        // The strand runs in order: a job queued after the quit ends after the quit has answered.
        let (after, ran) = std::sync::mpsc::channel();
        host.strand.submit(Class::Interactive, Ticket::none(), move |state| after.send(state.session.as_ref().map(|s| s.test_mode)).unwrap()).detach();
        let test_mode = ran.recv_timeout(Duration::from_secs(60)).expect("the model worker gets through its queue");
        assert_eq!(test_mode, Some(false), "the test prints' choice queued before the quit is left");
        cx.handle_action_receiver();
        cx.handle_actions();
        assert_eq!(*answered.lock().unwrap(), vec![quit], "the quit answers once, with its id");
        let dirs = crate::dirs::FabDirs::under(&root);
        let mut s = Session::new(Machine::dual_nozzle_350(), dirs.documents.clone(), fab_model::Modelling::Exact);
        s.store = Some(fab_ai::plates::PlateStore::under(&dirs.app_data, &dirs.documents));
        assert!(s.recover().is_some_and(|built| built.is_ok()), "the plate left on the bed comes back");
        assert_eq!(s.model.state().scripts.get("block.cad.splash"), Some(&typed), "the edit queued behind the long job is in the working copy when the quit answers");
        drop(host);

        // the next run: a job of its own ends (its end saves the plate it found and notes it
        // saved), then a long job holds the worker and work that keeps nothing waits behind it
        let mut host = ModelHost::start_in(&cx, true, &crate::dirs::FabDirs::system());
        host.queue(Job::TestMode(false));
        let held = Arc::new((Mutex::new(false), Condvar::new()));
        let hold = held.clone();
        let (started, holding) = std::sync::mpsc::channel();
        host.strand.submit(Class::Interactive, Ticket::none(), move |_| {
            started.send(()).unwrap();
            let (open, moved) = &*hold;
            let mut open = open.lock().unwrap();
            while !*open {
                open = moved.wait(open).unwrap();
            }
        }).detach();
        holding.recv_timeout(Duration::from_secs(60)).expect("the next run's start ends and its long job holds the worker");
        host.queue(Job::TestMode(true));
        let quit = host.quit(None);
        let asked = std::time::Instant::now();
        while !answered.lock().unwrap().contains(&quit) && asked.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(5));
            cx.handle_action_receiver();
            cx.handle_actions();
        }
        assert!(answered.lock().unwrap().contains(&quit), "a quit with nothing kept and the plate saved answers while the worker still runs its job");
        {
            let (open, moved) = &*held;
            *open.lock().unwrap() = true;
            moved.notify_all();
        }
        drop(host);
        let _ = std::fs::remove_dir_all(&root);
    }
