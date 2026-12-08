    use super::*;
    use makepad_fab_slice::live::{LiveEngine, LiveEvent};
    use std::time::Instant;

    // The app's Cx on a native GPU session, pumped as the app pumps it: a slice's continuations
    // run from its events, so waiting for a worker event without pumping would never end.
    pub(crate) struct SliceRuntime {
        pub(super) cx: Cx,
        session: u32,
        paint: bool,
        frame_events: std::rc::Rc<std::cell::Cell<usize>>,
        _guard: std::sync::MutexGuard<'static, ()>,
        _cx_guard: std::sync::RwLockWriteGuard<'static, ()>,
    }
    impl SliceRuntime {
        pub(crate) fn new() -> Self {
            Self::with_events(|_| {})
        }

        pub(super) fn with_events(mut observe: impl FnMut(&Event) + 'static) -> Self {
            use makepad_widgets::makepad_platform::makepad_hal::{Hal, OpenReq, open_flags, backend_id};
            let guard = crate::live_slice::HUB_TESTS.lock().unwrap_or_else(|e| e.into_inner());
            let cx_guard = crate::cx_owned();
            let started = std::rc::Rc::new(std::cell::Cell::new(false));
            let startup = started.clone();
            let mut render: Option<(WindowHandle, DrawPass, DrawList2d)> = None;
            let mut host = crate::live_slice::SliceHost::default();
            let frame_events = std::rc::Rc::new(std::cell::Cell::new(0));
            let frames = frame_events.clone();
            let mut cx = Cx::new(Box::new(move |cx, event| {
                if matches!(event, Event::Startup) {
                    cx.with_vm(|vm| {
                        makepad_widgets::script_mod(vm);
                        makepad_render::script_mod(vm);
                        fab::fab_sdf_tiles::script_mod(vm);
                    });
                    let mut window = WindowHandle::new(cx);
                    window.configure_window(cx, dvec2(32.0, 32.0), dvec2(0.0, 0.0), false, "Print slice test".into());
                    let pass = DrawPass::new(cx);
                    window.set_pass(cx, &pass);
                    render = Some((window, pass, DrawList2d::new(cx)));
                    startup.set(true);
                }
                if matches!(event, Event::Draw(_) | Event::NextFrame(_)) { frames.set(frames.get() + 1); }
                observe(event);
                host.event(cx, event);
                if let (Event::Draw(event), Some((_, pass, root))) = (event, render.as_mut()) {
                    let mut draw = CxDraw::new(cx, event);
                    let mut cx = Cx2d::new(&mut draw);
                    cx.begin_pass(pass, None);
                    root.begin_always(&mut cx);
                    cx.begin_root_turtle(dvec2(32.0, 32.0), Layout::flow_overlay());
                    cx.end_pass_sized_turtle();
                    root.end(&mut cx);
                    cx.end_pass(pass);
                }
            }));
            cx.init_cx_os();
            let mut request = OpenReq::from_env(0, open_flags::OFFSCREEN_WINDOWS, 1.0);
            request.flags |= open_flags::OFFSCREEN_WINDOWS;
            let info = Hal::global().open(&request);
            assert_ne!(info.backend, backend_id::HEADLESS, "Print field tests require a native GPU");
            cx.hal_attach_session(info);
            while !started.get() { assert!(cx.hal_session_turn(1_000_000, true)); }
            // Startup initializes the native memory envelope and worker pool, as in the app; the
            // slicing pool is the process's, which this runtime's quit does not close. No memory
            // stop: the footprint it reads is the whole test process's (live_slice::start).
            crate::live_slice::init_for_tests();
            crate::live_slice::start(&cx);
            Self { cx, session: info.session, paint: true, frame_events, _guard: guard, _cx_guard: cx_guard }
        }
        pub(crate) fn withhold_paint(&mut self) {
            self.paint = false;
            self.frame_events.set(0);
        }
        pub(crate) fn frame_events(&self) -> usize { self.frame_events.get() }
        pub(crate) fn engine(&self) -> (LiveEngine, std::sync::mpsc::Receiver<LiveEvent>) {
            let (tx, rx) = std::sync::mpsc::channel();
            let tx = std::sync::Mutex::new(tx);
            let pool = self.cx.task_pool();
            let version = Arc::new(crate::live_slice::EngineVersion::default());
            let spawn_pool = pool.clone();
            // as a shown slice's (the app's live view or Print editor)
            let engine = LiveEngine::new(Arc::new(move |urgency, job| {
                spawn_pool.submit(crate::live_slice::shown_class(urgency), job).unwrap().detach();
            }), Arc::new(move |e| { let _ = tx.lock().unwrap().send(e); }), version.next());
            crate::live_slice::set_resume(&engine, version, pool, true);
            (engine, rx)
        }
        pub(super) fn turn(&mut self) {
            let present = self.paint && self.cx.frame_completion_serial() >= self.cx.frame_submission_serial();
            assert!(self.cx.hal_session_turn(1_000_000, present));
        }
        pub(crate) fn recv<T>(&mut self, rx: &std::sync::mpsc::Receiver<T>) -> T {
            self.recv_or(rx, || false).expect("the next")
        }
        /// The next of `rx`, or none once `idle` (asked every frame, before `rx`) holds and nothing came.
        pub(crate) fn recv_or<T>(&mut self, rx: &std::sync::mpsc::Receiver<T>, idle: impl Fn() -> bool) -> Option<T> {
            let start = Instant::now();
            loop {
                let idle = idle();
                match rx.try_recv() {
                    Ok(value) => return Some(value),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => panic!("engine disconnected"),
                    Err(std::sync::mpsc::TryRecvError::Empty) if idle => return None,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
                assert!(start.elapsed().as_secs() < 180, "the engine answers");
                self.turn();
            }
        }
    }
    impl Drop for SliceRuntime {
        fn drop(&mut self) {
            self.cx.quit();
            let start = Instant::now();
            while self.cx.hal_session_turn(1_000_000, false) {
                if start.elapsed().as_secs() >= 5 { break }
            }
            makepad_widgets::makepad_platform::makepad_hal::Hal::global().close(self.session);
        }
    }

    /// A project's text and its scripts' sources (file -> text).
    pub(crate) type Sources = (String, std::collections::BTreeMap<String, String>);

    pub(crate) fn plate((project, scripts): &Sources) -> Arc<Evaluated> {
        let m = fab_model::FabModel::load("bench", project, scripts.clone()).expect("the project loads");
        let mut e = fab_model::eval::Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        Arc::new(m.evaluate(&mut e, None).expect("the plate builds").1)
    }

    /// The plate Fab opens with, without its lattice cube (a Splash-kernel field that costs a
    /// third of a second a layer to slice: its own tests slice it): a bracket and an SDF vase.
    pub(crate) fn demo() -> Sources {
        let project = crate::demo_part::PROJECT.lines().filter(|l| !l.contains("lattice_cube")).collect::<Vec<_>>().join("\n");
        (project, crate::demo_part::SCRIPTS.iter().filter(|(f, _)| !f.starts_with("lattice_cube")).map(|(f, s)| (f.to_string(), s.to_string())).collect())
    }

    /// Fab's defaults with a material for each tool the plate prints with, in the colour it
    /// prints in (so the bench's changes purge what the plate's colours ask), on the two nozzles
    /// in turn.
    pub(crate) fn setup(ev: &Evaluated) -> CheckSetup {
        let mut settings = defaults_settings();
        let colours = tool_colours(ev, None).model;
        settings.materials = colours.into_iter().enumerate().map(|(i, color)| JobMaterial { preset: String::new(), color, nozzle: i % 2, tray: None, dedicated: false }).collect();
        CheckSetup { dirs: Arc::default(), calibration: Arc::default(), settings, catalog: None, mapping: Some(ev.mapped.clone()) }
    }

    /// What one Print editor slice showed: progress and the streamed layers over time.
    pub(crate) struct AppSlice {
        pub progress: Vec<(f64, f32)>,
        /// (seconds, part layers streamed, preview layers).
        pub streamed: Vec<(f64, u32, usize)>,
        /// What the slice view drew of each streamed preview, as the Print editor took it:
        /// (seconds, layers drawn, beads drawn, the progress bar then).
        pub shown: Vec<(f64, usize, usize, f32)>,
        /// Each stage as it began: (seconds, progress, its name).
        pub stages: Vec<(f64, f32, String)>,
        /// The part layers in each band the engine streamed before the complete plate, in order.
        pub bands: Vec<usize>,
        pub seconds: f64,
        pub rebuilds: u64,
    }

    /// A Print slice or live edit of `ev`, retaining the engine's caches from the last.
    pub(crate) fn app_slice_of(ev: &Arc<Evaluated>, setup: CheckSetup, headset: bool, verbose: bool, edit: bool) -> AppSlice {
        use std::sync::atomic::Ordering;
        let mut runtime = SliceRuntime::new();
        let (tx, rx) = std::sync::mpsc::channel();
        *crate::live_slice::OBSERVE.lock().unwrap() = Some(tx);
        let r0 = crate::live_slice::REBUILDS[0].load(Ordering::Relaxed);
        let live = (headset || edit).then(crate::live_slice::LiveSlice::start);
        if let Some(live) = live.as_ref().filter(|_| !edit) {
            live.set_plate(ev.clone(), 0.2, setup.materials(&ev.plate, &ev.machine).expect("materials"));
        }
        let t0 = Instant::now();
        let (e2, s2) = (ev.clone(), setup.clone());
        let make: makepad_fab_slice::live::MakeInput = Arc::new(move || crate::live_slice::input_for(crate::live_slice::plate_id(&e2), &s2, Arc::new(e2.plate.printable()), e2.machine.clone(), Some(&e2.frames), Some(&e2.fields)));
        let job = crate::live_slice::PrintJob { gen: 9, head_envelope: setup.head_envelope().to_path_buf(), settings: setup.settings.clone(), colours: setup.settings.materials.iter().map(|m| m.color).collect(), model_colours: tool_colours(ev, None).model, shared_tools: Vec::new(), machine: ev.machine.clone(), name: "bench".into(), objects: Arc::from([]), check: None, fallback: None, catalog: None, tests: None, melts: Vec::new() };
        let mut last = String::new();
        let mut out = AppSlice { progress: Vec::new(), streamed: Vec::new(), shown: Vec::new(), stages: Vec::new(), bands: Vec::new(), seconds: 0.0, rebuilds: 0 };
        // The Print editor and its slice view, taking events as the app does.
        let mut printing = Printing { gen: 9, slice_gen: Some(9), ..Printing::default() };
        let mut app = fab::AppState::default();
        app.print.settings = setup.settings.clone();
        app.print.status = SliceStatus::Running { progress: 0.0, stage: String::new() };
        apply(&mut app.print, &PrintAction::Preview(true));
        // An edit's run waits after each part's viewed layers (its first band) until the view has
        // taken every publication of them: what the view draws before the rest of the plate is
        // there does not race the engine, which on a quiet machine can finish before the view's
        // first look.
        let mut paced = edit.then(crate::live_slice::gates::pace_runs);
        let mut held = false;
        if edit {
            printing.live_input(&mut app.print, Some(ev), Arc::from([]), None);
            assert_eq!(printing.gen, 9, "an edit is not a Print generation");
            assert!(printing.slice_gen.is_none(), "an edit awaits no Sliced event");
        } else {
            crate::live_slice::settle(job, crate::live_slice::SliceInput { plate_id: crate::live_slice::plate_id(&ev), settings_id: setup.id_for(&ev.plate), parts: ev.plate.parts.len(), make });
        }
        let mut live_complete = false;
        loop {
            // While the run is held no event may come: the view takes the newest publication on
            // every frame, as the app's views do, until it took all of what came.
            let next = match paced.as_ref().filter(|_| held) {
                Some(_) => runtime.recv_or(&rx, || {
                    if let Some(live) = live.as_ref() {
                        let _ = live.latest();
                    }
                    crate::live_slice::gates::publications_taken()
                }),
                None => Some(runtime.recv(&rx)),
            };
            let Some((at, what, preview, result)) = next else {
                assert!(out.shown.iter().any(|f| f.1 > 0), "the view draws the plate's first bands while the rest is to come: {:?}", out.shown);
                // the rest of the plate comes
                paced = None;
                continue;
            };
            let s = (at - t0).as_secs_f64();
            // The view takes the newest publication as the app's views do, on every frame (each
            // event here stands for one): the next waits for that. A take that finds the newest
            // being stored tries again on the next, as a view's does.
            if let Some(live) = live.as_ref() {
                let _ = live.latest();
            }
            if what == "run held" {
                held = true;
                continue;
            }
            if edit && live_complete {
                assert!(!what.starts_with("layers ") && what != "cut", "the requested settle reuses every cut and plan");
            }
            if let Some(n) = what.strip_prefix("layers ").filter(|_| !live_complete) {
                out.bands.push(n.parse().unwrap());
            }
            if let Some(result) = result.filter(|_| edit && printing.live.is_some()) {
                // The view takes a complete publication as the slice done, with what it shows.
                assert!(!result.complete || result.layers_done == result.layers_total, "a publication that says the slice is whole carries every layer: {result:?}");
                let shown_before = app.print.preview.as_ref().map(|p| p.id);
                printing.live_updated(&mut app.print, &result);
                assert!(!app.print.can_send(), "live tiles cannot be printed or exported");
                let current = printing.live.as_ref().is_some_and(|l| crate::live_slice::input_revision(&l.input) == Some(result.revision));
                if let Some(report) = result.report.as_ref().filter(|_| current && app.print.preview.is_some() && !app.print.stale) {
                    assert!(Arc::ptr_eq(app.print.report(), report), "the panel shows what the report says");
                }
                if app.print.preview.as_ref().map(|p| p.id) != shown_before {
                    let bar = result.layers_done as f32 / result.layers_total.max(1) as f32;
                    let (layers, beads) = shown(&app);
                    out.streamed.push((s, result.layers_done, layers));
                    out.shown.push((s, layers, beads, bar));
                }
                if result.complete && printing.live.as_ref().is_some_and(|l| crate::live_slice::input_revision(&l.input) == Some(result.revision)) {
                    live_complete = true;
                    // Explicit Slice reuses the input whose toolpaths the view shows.
                    printing.action(&mut app.print, &PrintAction::Slice, Some(ev));
                }
            } else if let Some(rest) = what.strip_prefix("progress ") {
                let (p, stage) = rest.split_once(' ').unwrap();
                out.progress.push((s, p.parse().unwrap()));
                if stage != last {
                    out.stages.push((s, p.parse().unwrap(), stage.to_string()));
                    last = stage.to_string();
                }
            } else if let Some(rest) = what.strip_prefix("streamed ") {
                let (a, b) = rest.split_once(' ').unwrap();
                out.streamed.push((s, a.parse().unwrap(), b.parse().unwrap()));
                let bar = out.progress.last().map_or(0.0, |p| p.1);
                let gen = printing.gen;
                printing.event(&mut app.print, &PrintEvent::Progress { gen, progress: bar * 0.9, stage: String::new() });
                printing.event(&mut app.print, &PrintEvent::Streamed { gen, preview: preview.expect("the streamed preview") });
                let (layers, beads) = shown(&app);
                if !edit { out.shown.push((s, layers, beads, bar)); }
            } else if what.starts_with("settled") || what.starts_with("failed") {
                if verbose {
                    println!("{s:8.3} s  {what}");
                }
            } else if what.starts_with("sliced") {
                assert_eq!(what, "sliced true", "the settle succeeds");
                out.seconds = s;
                if verbose {
                    println!("{s:8.3} s  {what} (the Print editor has it)");
                }
                // An edit's: its beads become the live tiles' (next).
                if !edit {
                    break;
                }
            } else if let Some(n) = what.strip_prefix("beads adopted ").filter(|_| edit) {
                // Settled as the view showed the complete plate, with the owner busy publishing:
                // it came after the plate's toolpaths, so it knew where the parts are.
                assert!(n.parse::<usize>().unwrap() > 0, "the settled slice's beads become the live tiles' layers (its preview holds them in the parts' frames)");
                break;
            }
        }
        *crate::live_slice::OBSERVE.lock().unwrap() = None;
        assert!(!edit || (held && paced.is_none()), "the edit's run waited after its first band, as the test paces it, and went on");
        out.rebuilds = crate::live_slice::REBUILDS[0].load(Ordering::Relaxed) - r0;
        drop(live);
        out
    }

    /// What the slice view draws of the Print editor's slice: (part layers with a bead
    /// drawn, beads drawn), from the frame the viewport renders.
    fn shown(app: &fab::AppState) -> (usize, usize) {
        let Some(f) = fab::viewport::print::PrintFrame::of(app, None) else { return (0, 0) };
        let [lo, hi] = [f.uniforms[1].1[0], f.uniforms[1].1[1]];
        let mut layers = std::collections::BTreeSet::new();
        let mut beads = 0;
        let started = f.cut.ranges().into_iter().zip(&f.preview.beads.0).flat_map(|(r, b)| b.data_slices(r.start as usize * PREVIEW_SLOTS..r.end as usize * PREVIEW_SLOTS).flat_map(|(_, s)| s.chunks_exact(PREVIEW_SLOTS)));
        for bead in started.chain(f.preview.chunks.iter().flat_map(|c| c.beads.data().chunks_exact(PREVIEW_SLOTS))) {
            let (layer, tag) = (fab::print::bead::layer(bead), fab::print::bead::tag(bead));
            if layer >= lo && layer <= hi {
                layers.insert((tag as u32 / 2, layer as u32));
                beads += 1;
            }
        }
        (layers.len(), beads)
    }

    /// The demo's part layers become drawable before the complete plate, including after
    /// settings change. Refining a tile may change its bead count.
    #[test]
    fn the_users_plate_publishes_tiles_before_the_complete_plate() {
        makepad_fab_toolpath::par::set_threads(makepad_fab_toolpath::par::budget_threads(std::thread::available_parallelism().map_or(4, |n| n.get())).min(8));
        // The engine streams the plate in bands, at any speed: several bands each end between a
        // tenth and nine tenths of the plate's layers. The view takes them at its own pace, so
        // how many of them a publication holds depends on the machine; the run waits after its
        // first band until the view took it (`app_slice_of`), so the first drawn holds part of
        // the plate, never all of it, and the last holds every layer.
        let streams = |r: &AppSlice, what: &str| {
            let all: usize = r.bands.iter().sum();
            let mut sum = 0;
            let between = r.bands.iter().filter(|n| {
                sum += **n;
                sum * 10 > all && sum * 10 < all * 9
            }).count();
            assert!(between >= 3, "{what}: the engine streams the layers in bands, not in one go: {:?}", r.bands);
            let shown: Vec<_> = r.shown.iter().filter(|f| f.1 > 0).collect();
            let last = shown.last().unwrap_or_else(|| panic!("{what}: the view shows the stream: {:?}", r.shown)).1;
            assert!(shown[0].1 < last, "{what}: the first tiles drawn come before the complete plate: {:?}", r.shown);
            last
        };
        // Thick layers (the thickest the setting allows): the stream is the same in bands.
        let mut src = demo();
        src.0.push_str("\nsettings({layer_height: 0.6})\n");
        let ev = plate(&src);
        let r = app_slice_of(&ev, setup(&ev), false, false, true);
        streams(&r, "the first slice");
        assert!(r.progress.windows(2).all(|w| w[1].1 >= w[0].1), "progress does not move backwards");
        // Sliced again with other settings: every part is planned anew, so the old layers go
        // and the new tiles appear in view as on the first slice.
        let mut src = demo();
        src.0.push_str("\nsettings({layer_height: 0.6 sparse_infill_density: 35})\n");
        let ev = plate(&src);
        let other = setup(&ev);
        crate::live_slice::set_print_setup(other.clone());
        let r = app_slice_of(&ev, other, false, false, true);
        let all = streams(&r, "the slice with other settings");
        assert!(r.shown.iter().any(|f| f.1 * 10 < all), "the invalidated layers leave: {:?}", r.shown);
    }

    /// A committed job: Monitor draws it from its package, the same beads and head as the slice
    /// that went, and after a restart it finds it on the disk and comes back on its own.
    fn committed_job_round_trip(sliced: &Sliced) {
        use fab::print::follow::{place, printer_changed};
        let dir = std::env::temp_dir().join(format!("fab-job-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let destination = PrinterChoice::Real("test".into());
        let snapshot = fab_printer_link::Snapshot { serial_suffix: Some("0001".into()), ..Default::default() };
        let meta = job_meta(sliced, &destination, Some(&snapshot), &fab_printer_link::PrintOptions::default(), Vec::new());
        assert_eq!(meta.serial_suffix.as_deref(), Some("0001"), "confirm captures the reported suffix");
        // As in the app, package the job and rebuild its preview on workers.
        fn off_ui<T: Send>(f: impl FnOnce() -> T + Send) -> T {
            std::thread::scope(|s| s.spawn(f).join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
        }
        let package = off_ui(|| sliced.settled.package_with(&|_| {}, &|| false).expect("the package"));
        let scripts = std::collections::BTreeMap::from([("plate.fab.splash".to_string(), "the plate".to_string())]);
        let sent = SavedState { state: JobState::Sent, started: Some(meta.created), ..Default::default() };
        jobs::commit(&dir, &meta, &sent, &package, &scripts).expect("committed");
        let saved = jobs::read_all(&dir);
        assert_eq!((saved.len(), &saved[0].0, &saved[0].1), (1, &meta, &sent));
        assert_eq!(jobs::read_package(&dir, &meta.id).expect("the package"), package, "the bytes that went");

        let made = off_ui(|| preview_of_package(&package, &meta)).expect("the preview");
        let had = &sliced.preview;
        assert!(super::tests::same_beads(&had.beads, &made.beads), "the same beads: {} beads, {} now", had.beads.count(), made.beads.count());
        assert!(had.travel.data() == made.travel.data(), "the same travel moves");
        assert_eq!((had.total, had.beads.count(), had.layers.len()), (made.total, made.beads.count(), made.layers.len()));
        for i in 0..500 {
            let at = had.total * i as f64 / 500.0;
            let (a, b) = (had.timeline.now(at), made.timeline.now(at));
            assert_eq!((a.nozzles, a.active, a.doing, a.nozzle_temps, a.fan), (b.nozzles, b.active, b.doing, b.nozzle_temps, b.fan), "the head at {at} s");
        }

        // Restarted: the job from the disk, the printer on layer 2 of it, an elapsed time from the
        // press of Start print. The plate slices on and Monitor doesn't move.
        let (now, wall) = (1000.0, meta.created + 600.0);
        let mut p = PrintState::default();
        p.links.picked = destination;
        p.follow.jobs_read = true;
        p.follow.monitor = true;
        p.follow.jobs.push(CommittedJob::restored(saved[0].0.clone(), saved[0].1.clone(), now, wall));
        let mut reports = fab_printer_link::model::Reports::default();
        let report = format!(r#"{{"print":{{"msg":0,"gcode_state":"RUNNING","stg_cur":0,"subtask_name":"{}","layer_num":2,"total_layer_num":{},"mc_remaining_time":10}}}}"#, meta.name, meta.layers);
        p.printers.set(&p.links.picked, 1, Arc::new(fab_printer_link::Snapshot { status: fab_printer_link::ConnectionStatus::Connected, state: Arc::new(reports.apply(report.as_bytes()).unwrap().unwrap()), ..Default::default() }));
        printer_changed(&mut p, now);
        assert!(p.monitor_holds() && p.monitor_preview().is_none(), "its slice is on its way");
        assert_eq!(p.follow.job.as_ref().and_then(|j| j.id.as_deref()), Some(meta.id.as_str()));
        p.follow.job_of_mut(&meta.id).unwrap().preview = Some(made.clone());
        printer_changed(&mut p, now);
        assert!(Arc::ptr_eq(p.monitor_preview().unwrap(), &made));
        assert_eq!(p.play.layer_hi, 1, "the view is on the printer's layer");
        let at = fab::print::job_card::job_view(&p, now).unwrap();
        assert!(at.times.starts_with("Elapsed 10:00"), "{}", at.times);
        p.set_preview(sliced.preview.clone());
        p.stale = true;
        place(&mut p, now);
        assert!(Arc::ptr_eq(p.monitor_preview().unwrap(), &made), "the plate's slice doesn't reach the job");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Both tests read the same settled demo. The GPU runtime stays on the thread that slices it.
    pub(super) fn with_demo_slice<R>(check: impl FnOnce(&Sliced, usize) -> R) -> R {
        static DEMO: std::sync::OnceLock<(Sliced, usize)> = std::sync::OnceLock::new();
        let (sliced, paths) = DEMO.get_or_init(slice_demo);
        check(sliced, *paths)
    }

    /// The settled bracket and vase from the opening plate, through the live slice engine.
    fn slice_demo() -> (Sliced, usize) {
        makepad_fab_toolpath::par::set_threads(makepad_fab_toolpath::par::budget_threads(std::thread::available_parallelism().map_or(4, |n| n.get())).min(8));
        let mut src = demo();
        src.0.push_str("\nsettings({layer_height: 0.6})\n");
        let ev = plate(&src);
        let setup = setup(&ev);
        let input = crate::live_slice::input_for(crate::live_slice::plate_id(&ev), &setup, Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields));
        let (tx, rx) = std::sync::mpsc::channel::<LiveEvent>();
        let tx = std::sync::Mutex::new(tx);
        let mut runtime = SliceRuntime::new();
        let pool = runtime.cx.task_pool();
        let version = Arc::new(crate::live_slice::EngineVersion::default());
        let spawn_pool = pool.clone();
        let engine = LiveEngine::new(Arc::new(move |_, job| {
            spawn_pool.submit(makepad_widgets::makepad_platform::thread::Class::Visible, job).unwrap().detach();
        }), Arc::new(move |e| { let _ = tx.lock().unwrap().send(e); }), version.next());
        crate::live_slice::set_resume(&engine, version, pool, true);
        engine.settle(1, input);
        let mut paths = None;
        let settled = loop {
            match runtime.recv(&rx) {
                LiveEvent::Toolpaths { toolpaths, .. } => paths = Some(toolpaths.read().layers.len()),
                LiveEvent::Settled { tag: 1, result, .. } => break result.expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        let job = crate::live_slice::PrintJob { gen: 0, head_envelope: setup.head_envelope().to_path_buf(), settings: setup.settings.clone(), colours: setup.settings.materials.iter().map(|m| m.color).collect(), model_colours: tool_colours(&ev, None).model, shared_tools: Vec::new(), machine: ev.machine.clone(), name: "count".into(), objects: Arc::from([]), check: None, fallback: None, catalog: None, tests: None, melts: Vec::new() };
        let sliced = finish_sliced(&job, &settled, Arc::from([]));
        (sliced, paths.expect("toolpaths"))
    }

    /// One layer count everywhere: the settled preview's layers (what Monitor matches a
    /// printer's job against), the G-code's `total layer number` (what the printer reports)
    /// and the toolpaths' layers (what the streamed preview shows).
    #[test]
    fn the_preview_the_gcode_and_the_toolpaths_count_the_same_layers() {
        with_demo_slice(|sliced, paths| {
            let header: usize = sliced.settled.gcode.text().unwrap().lines().find_map(|l| l.strip_prefix("; total layer number: ")).and_then(|n| n.trim().parse().ok()).expect("the G-code's layer count");
            let preview = sliced.preview.max_layer() as usize + 1;
            assert_eq!((preview, paths), (header, header), "settled preview and toolpaths against the G-code's layer count");
            committed_job_round_trip(sliced);
        });
    }

    /// The bench prints in the plate's colours, so the numbers it settles to count the purge: a
    /// black, a white and a red block, the black and the red sharing the left nozzle, purge at
    /// every swap there; the black and the white alone, a nozzle each, purge nothing.
    #[test]
    fn the_bench_purges_in_the_plates_colours() {
        let script = "use mod.model.*\nuse mod.fab.*\nlet block = mod.model.sdf({bounds: [[-3mm, 0mm, -3mm], [3mm, 2mm, 3mm]] cell: 0.1mm field: fn(p) { return sdf_box(p - vec3(0, 1mm, 0), vec3(6mm, 2mm, 6mm)) }})\nobject(block)\n";
        let blocks = [("black", "Black", "#x111111"), ("white", "White", "#xf4f4f4"), ("red", "Red", "#xd01010")];
        let settle = |n: usize| {
            let mut project = String::from("use mod.fab.*\n");
            for (i, (file, colour, rgb)) in blocks[..n].iter().enumerate() {
                project += &format!("color(\"{colour}\", rgb: {rgb})\nscript(\"{file}.cad.splash\")\nplace(\"{file}\", object: \"block\", at: [{}mm 165mm], name: \"{colour} block\", color: \"{colour}\")\n", 80 + 20 * i);
            }
            let ev = plate(&(project, blocks[..n].iter().map(|(file, _, _)| (format!("{file}.cad.splash"), script.to_string())).collect()));
            let setup = setup(&ev);
            let (engine, rx) = crate::live_slice::cpu_engine();
            engine.settle(1, crate::live_slice::input_for(crate::live_slice::plate_id(&ev), &setup, Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields)));
            let settled = rx.iter().find_map(|e| match e {
                LiveEvent::Settled { tag: 1, result, .. } => Some(result.expect("sliced")),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => None,
            }).expect("the engine answers");
            // The settled slice's own report has no figures: its sliced report streams after it,
            // on its timeline, and weighs what the timeline feeds.
            assert!(settled.report.plate.is_none(), "no 0 g that isn't one");
            let report = rx.iter().find_map(|e| match e {
                LiveEvent::Issues { report, done, total, .. } if done == total && total > 0 => Some(report),
                _ => None,
            }).expect("the settled slice's checks");
            let plate = report.plate.as_ref().expect("the sliced figures");
            let fed: f64 = settled.timeline.filament_mm.iter().enumerate().map(|(f, mm)| mm * settled.job.filament_area(f) * settled.job.fil("filament_density", f) / 1000.0).sum();
            let grams: f64 = settled.stats.filament_g.iter().sum();
            assert!((plate.mass_g - fed).abs() < 1e-6 && (grams - fed).abs() < 1e-6, "the report and the slot grams weigh the timeline, purge and all: {} g, {grams} g, {fed} g", plate.mass_g);
            let colours: Vec<[f32; 4]> = setup.settings.materials.iter().map(|m| m.color).collect();
            (colours, plate.flush_mass_g, plate.mass_g, settled.timeline.filament_swaps)
        };
        let (colours, purged, printed, swaps) = settle(3);
        assert_eq!(colours.len(), 3, "a material for each colour");
        let dark = |c: &[f32; 4]| c[..3].iter().all(|&v| v < 0.1);
        assert!(dark(&colours[0]) && colours[1][..3].iter().all(|&v| v > 0.9) && colours[2][0] > 0.5 && colours[2][1] < 0.1, "black, white, red: {colours:?}");
        assert!(swaps > 0 && purged > 0.0, "the left nozzle swaps black and red: {swaps} swaps purge {purged:.2} g of {printed:.2} g");
        let (_, purged, _, swaps) = settle(2);
        assert!(swaps == 0 && purged.abs() < 1e-6, "each nozzle keeps its colour: {swaps} swaps, {purged} g");
    }

    /// The plate's slice and its live estimate's changes, on `engine` (its caches kept).
    fn sliced_and_changes(engine: &makepad_fab_slice::live::LiveEngine, rx: &std::sync::mpsc::Receiver<LiveEvent>, ev: &Arc<Evaluated>, state: &PrintState) -> (Arc<makepad_fab_slice::live::Settled>, Arc<makepad_fab_gcode::heads::Changes>) {
        let mut settings = defaults_settings();
        settings.materials = state.settings.materials.clone();
        let setup = CheckSetup { dirs: Arc::default(), calibration: Arc::default(), settings, catalog: None, mapping: Some(ev.mapped.clone()) };
        engine.settle(1, crate::live_slice::input_for(crate::live_slice::plate_id(ev), &setup, Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields)));
        let (mut settled, mut changes) = (None, None);
        while settled.is_none() || changes.is_none() {
            match rx.recv().expect("the engine answers") {
                LiveEvent::Toolpaths { .. } => engine.estimate(),
                LiveEvent::Settled { tag: 1, result, .. } => settled = Some(result.expect("sliced")),
                LiveEvent::Estimated { estimate, .. } => changes = Some(estimate.changes.clone().expect("a plate printed layer by layer")),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        (settled.unwrap(), changes.unwrap())
    }

    /// The model worker is between its old and new colour mappings when the person asks to slice.
    fn check_plate_wait(printing: &mut Printing, state: &mut PrintState, old: &Arc<Evaluated>, rebuilt: &Arc<Evaluated>) {
        let colours = "Updating the plate for the printer's colours";
        let bed = "Updating the plate for the selected printer";
        let waiting = |why: &str| SliceStatus::Running { progress: 0.0, stage: why.into() };
        let setup = printing.check_setup(state);
        assert_eq!(setup.plate_waits(old), Some(colours), "the new materials require the rebuilt plate");
        assert_eq!(crate::live_slice::send_live_plate(old, setup.clone()), Err(colours), "XR skips the old plate before submitting it");
        assert!(state.can_send(), "the finished slice was printable before the wait");
        let shown = state.preview.clone().unwrap();
        Printing::mark_shown_slice_stale(state);
        assert!(!state.can_send(), "the shown slice for the old mapping must not be sent");
        assert!(state.settled && Arc::ptr_eq(state.preview.as_ref().unwrap(), &shown), "the wait keeps the finished preview on screen");

        let (checked, checks) = std::sync::mpsc::channel();
        let (sliced, slices) = std::sync::mpsc::channel();
        let old_report = old.printability.clone();
        {
            // The pool creates its own Cx once. Do that before installing the receiver for these actions.
            let _cx = crate::cx_owned();
            crate::live_slice::init_for_tests();
        }
        let mut runtime = SliceRuntime::with_events(move |event| {
            if let Event::Actions(actions) = event {
                for action in actions {
                    match action.downcast_ref::<PrintEvent>() {
                        Some(PrintEvent::Checked { id: 1, report, error }) if Arc::ptr_eq(report, &old_report) => {
                            checked.send(error.clone()).unwrap();
                        }
                        Some(PrintEvent::Sliced { gen, result, seconds }) => {
                            sliced.send(PrintEvent::Sliced { gen: *gen, result: result.clone(), seconds: *seconds }).unwrap();
                        }
                        _ => {}
                    }
                }
            }
        });
        printing.check_slice(1, state, old);
        assert_eq!(runtime.recv(&checks).as_deref(), Some(colours));
        let mut slice_answer = |generation: u64| loop {
            let event = runtime.recv(&slices);
            if matches!(event, PrintEvent::Sliced { gen, .. } if gen == generation) { break event; }
        };
        let gen_before = printing.gen;
        assert!(printing.action(state, &PrintAction::AskPrint(true), Some(old)), "Print asks for a new slice");
        assert_eq!(state.status, waiting(colours), "an asked slice waits for the printer's colours");
        assert_eq!(printing.reask, Some(false));
        assert_eq!((printing.gen, printing.slice_gen), (gen_before, None), "no slice starts while the printer's colours are applied");
        assert!(printing.slice_asked(), "a held Print press survives leaving Sliced view");

        let mut old_bed = (**rebuilt).clone();
        old_bed.machine.max_height += 1.0;
        printing.resume_asked(state, Some(&Arc::new(old_bed)));
        assert_eq!(state.status, waiting(bed), "the same ask also waits for the printer's bed");
        assert_eq!(printing.reask, Some(false));
        assert_eq!((printing.gen, printing.slice_gen), (gen_before, None), "no slice starts while the printer's bed updates");

        assert_eq!(setup.plate_waits(rebuilt), None, "an equal mapping is ready even in a different Arc");
        assert!(printing.resume_asked(state, Some(rebuilt)));
        assert_eq!(printing.slice_gen, Some(gen_before + 1), "resume_asked starts a fresh slice once the rebuilt plate lands");
        assert!(printing.slice_asked() && printing.reask.is_none());
        assert_eq!(printing.event(state, &slice_answer(printing.gen)), PrintOutcome::Target);
        assert!(matches!(state.status, SliceStatus::Done { .. }), "the resumed slice finished: {:?}", state.status);
        assert!(state.can_send(), "the finished slice for the rebuilt plate can be sent");

        assert!(printing.refresh_printer(state, Some(rebuilt)).is_none(), "the model worker already applied this mapping");
        assert_eq!(printing.check_setup(state).plate_waits(old), Some(colours), "refresh keeps the mapping even without another hand-off");
        printing.live_input(state, Some(old), Arc::from([]), None);
        assert_eq!(state.status, waiting(colours), "a live edit waits for the printer's colours");
        assert!(printing.live.is_none());
        let mut wrong = (**rebuilt).clone();
        let part = &mut wrong.plate.parts[0];
        part.nozzle = Some(1 - part.nozzle.unwrap());
        assert_eq!(printing.plate_waits(state, &wrong), None);
        printing.slice(state, Some(&Arc::new(wrong)));
        assert_eq!(printing.event(state, &slice_answer(printing.gen)), PrintOutcome::Target);
        assert!(matches!(&state.status, SliceStatus::Failed(e) if e.contains("must print on nozzle") && e.contains("is mapped to nozzle")),
            "a real part/material mismatch reaches the slicer: {:?}", state.status);
    }

    /// Two tall blocks an automatic pick puts on one head swap there on every layer: the plate's
    /// own changes weigh the other head, a colour moves to where the plate changes filament
    /// least (its row says why), and the plate slices again once, swapping only where a tall
    /// block meets the short one, as weighed, from the same cuts and plans (the nozzles are
    /// alike: only the writer runs again); weighed again on that slice, nothing moves.
    #[test]
    fn a_colour_moves_to_the_head_where_the_plate_changes_filament_less() {
        let block = |h: &str| format!("use mod.model.*\nuse mod.fab.*\nlet block = mod.model.sdf({{bounds: [[-4mm, 0mm, -4mm], [4mm, {h}, 4mm]] cell: 0.1mm field: fn(p) {{ return sdf_box(p - vec3(0, {h} / 2, 0), vec3(8mm, {h}, 8mm)) }}}})\nobject(block)\n");
        let blocks = [("black", "Black", "#x111111", "6mm"), ("white", "White", "#xf4f4f4", "1.6mm"), ("red", "Red", "#xd01010", "6mm")];
        let mut project = String::from("use mod.fab.*\n");
        for (i, (file, colour, rgb, _)) in blocks.iter().enumerate() {
            project += &format!("color(\"{colour}\", rgb: {rgb})\nscript(\"{file}.cad.splash\")\nplace(\"{file}\", object: \"block\", at: [{}mm 165mm], name: \"{colour} block\", color: \"{colour}\")\n", 80 + 20 * i);
        }
        let scripts = blocks.iter().map(|(file, _, _, h)| (format!("{file}.cad.splash"), block(h))).collect();
        let ev = plate(&(project, scripts));
        let (mut printing, mut state) = (Printing::default(), PrintState::default());
        state.settings = defaults_settings();
        let mapped = printing.refresh_printer(&mut state, Some(&ev)).expect("the plate takes the mapping");
        let mut first_ev = (*ev).clone();
        first_ev.set_mapped(mapped);
        let first_ev = Arc::new(first_ev);
        let (engine, rx) = crate::live_slice::cpu_engine();
        let (first, changes) = sliced_and_changes(&engine, &rx, &first_ev, &state);
        state.set_preview(build_preview_of_layers(&first.layers, &first.timeline, tool_colours(&first_ev, None).for_tools(&first.tools),
            &first_ev.machine, &first.stats, Arc::from([])));
        let (choices, room) = printing.head_choices.clone();
        let choice = choose_heads(&changes, &choices, &room);
        assert!(first.timeline.filament_swaps >= 20, "the tall blocks share a head: {} swaps", first.timeline.filament_swaps);
        assert_eq!(choice.given.swaps, first.timeline.filament_swaps as usize, "weighed by the slice's own changes");
        let tools = state.colors.tools.clone();
        assert!(take_heads(&mut state, &tools, &choice), "a colour moves: {choice:?}");
        let mapped = printing.refresh_printer(&mut state, Some(&first_ev)).expect("the plate maps anew");
        let moved: Vec<&colours::Row> = state.colors.rows.iter().filter(|r| r.moved.as_ref().is_some_and(|m| !m.stays)).collect();
        assert!(!moved.is_empty() && moved.iter().all(|r| r.how == colours::How::Auto && r.moved.as_ref().unwrap().why().contains("saving")), "{:?}", state.colors.rows);
        let mut second_ev = (*ev).clone();
        second_ev.set_mapped(Arc::new((*mapped).clone()));
        let second_ev = Arc::new(second_ev);
        check_plate_wait(&mut printing, &mut state, &first_ev, &second_ev);
        let (planned, traced) = (engine.parts_planned(), engine.traced_count());
        let (second, changes) = sliced_and_changes(&engine, &rx, &second_ev, &state);
        assert_eq!((engine.parts_planned(), engine.traced_count()), (planned, traced), "the nozzles are alike: only the writer runs again");
        assert_eq!(second.timeline.filament_swaps as usize, choice.count.swaps, "the slice swaps as weighed");
        assert!(second.timeline.filament_swaps * 2 < first.timeline.filament_swaps, "{} swaps, from {}", second.timeline.filament_swaps, first.timeline.filament_swaps);
        assert!(second.stats.total_time + HEADS_SAVE < first.stats.total_time, "{} s, from {} s", second.stats.total_time, first.stats.total_time);
        let (choices, room) = printing.head_choices.clone();
        let again = choose_heads(&changes, &choices, &room);
        let tools = state.colors.tools.clone();
        assert!(!take_heads(&mut state, &tools, &again), "nothing moves again: {again:?}");
    }
