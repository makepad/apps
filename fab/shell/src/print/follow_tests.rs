    use super::*;
    use fab_printer_link::{model::Reports, ConnectionStatus, Snapshot};

    struct Still;
    impl PrintTimeline for Still {
        fn now(&self, _t: f64) -> PrintNow { PrintNow::default() }
    }

    /// Four layers of ten seconds after ten seconds of printer routines.
    fn preview() -> Arc<PrintPreview> {
        preview_of(4)
    }

    pub(crate) fn preview_of(count: u32) -> Arc<PrintPreview> {
        let layers = (0..count).map(|l| PreviewLayer { layer: l, z: 0.2 * (l + 1) as f32, t_start: 10.0 + l as f64 * 10.0, t_end: 20.0 + l as f64 * 10.0, starts: [l, 0, 0] }).collect();
        let mut data = Vec::new();
        for l in 0..count {
            let t = 10.0 + l as f32 * 10.0;
            data.extend_from_slice(&super::super::Bead { a: [0.0, 0.0, 0.2], b: [10.0, 0.0, 0.2], t0: t, dur: 10.0, width: 0.4, height: 0.2, value: 100.0, layer: l as f32, role: 1.0, filament: 1.0, ..Default::default() }.pack());
        }
        Arc::new(PrintPreview {
            pieces: Vec::new(),
            shared: (0.0, 0.0),
            gcode_key: None,
            printability: Arc::new(fab_printability::Report::default()),
            markers: RetainedInstances::new(PREVIEW_SLOTS, Vec::<f32>::new().into()).unwrap(),
            beads: super::super::BeadStreams::surface(RetainedInstances::new(PREVIEW_SLOTS, data.into()).unwrap()),
            travel: RetainedInstances::new(PREVIEW_SLOTS, Vec::<f32>::new().into()).unwrap(),
            blocks: Vec::new(),
            part_layers: Vec::new(),
            chunks: Vec::new(),
            layers, total: 10.0 + count as f64 * 10.0, grown: None,
            bounds: [[0.0; 3], [10.0, 0.0, 0.8]], speed_range: [100.0, 100.0], colours: super::super::ToolColours { material: vec![[1.0; 4]], model: vec![[1.0; 4]], ..Default::default() },
            roles: Vec::new(), changes: Vec::new(), timeline: Arc::new(Still), summary: Vec::new(), pauses: Vec::new(), melts: Vec::new(), modes: Vec::new(), max_z_rate: 0.0, nonplanar: None,
            ghosts: RetainedInstances::new(PREVIEW_SLOTS, Vec::<f32>::new().into()).unwrap(), filament_use: Vec::new(), purges: 0, purge_seconds: 0.0, prepare_seconds: 10.0, id: 7, part_offsets: Arc::from([]), part_objects: Arc::from([]), tools: Vec::new(),
        })
    }

    /// A job on the printer's way, as Start print leaves it.
    fn sent(name: &str, preview: Arc<PrintPreview>, sent_at: f64) -> CommittedJob {
        CommittedJob {
            meta: Arc::new(super::super::jobs::JobMeta { id: format!("id-{name}-{sent_at}"), name: name.into(), printer: PrinterChoice::Real("Sim".into()).id(), layers: preview.max_layer() + 1, planned: preview.total, ..Default::default() }),
            state: JobState::Sent, preview: Some(preview), sent_at, ..Default::default()
        }
    }

    fn report(state: &mut PrintState, reports: &mut Reports, json: &str, now: f64) -> bool {
        let s = reports.apply(json.as_bytes()).unwrap().unwrap();
        state.links.picked = PrinterChoice::Real("Sim".into());
        state.printers.set(&state.links.picked, 1, Arc::new(Snapshot { name: "Sim".into(), status: ConnectionStatus::Connected, state: Arc::new(s), ..Default::default() }));
        printer_changed(state, now)
    }

    #[test]
    fn history_changes_keep_lookups_order_previews_and_shown_current() {
        let job = |n: usize, state, printer: &str| CommittedJob {
            meta: Arc::new(jobs::JobMeta { id: n.to_string(), created: n as f64, printer: Some(format!("printer:{printer}")), serial_suffix: Some("0001".into()), ..Default::default() }),
            state, loading: n % 127 == 0, ..Default::default()
        };
        let mut f = Follow::default();
        f.jobs = (0..1000).rev().map(|n| {
            let state = match n % 4 { 0 => JobState::Finished, 1 => JobState::Queued, 2 => JobState::Sent, _ => JobState::Preparing };
            job(n, state, "A")
        }).collect::<Vec<_>>().into();
        f.reporting_printer = Some(PrinterChoice::Real("B".into()));
        f.reporting_snapshot = Some(Arc::new(Snapshot::default()));

        let mut order = job_list::JobOrder::default();
        let mut check = |f: &Follow, change: &str| {
            for (i, job) in f.jobs.iter().enumerate() {
                assert_eq!(f.jobs.position(&job.meta.id), Some(i), "{change}: index of {}", job.meta.id);
                assert!(f.job_of(&job.meta.id).is_some_and(|found| std::ptr::eq(found, job)), "{change}: lookup of {}", job.meta.id);
            }
            assert!(f.jobs.windows(2).all(|w| w[0].meta.created >= w[1].meta.created), "{change}: history is newest first");
            let mut expected = Vec::new();
            job_list::fill_order(f, &mut expected);
            assert!(order.indices(f) == expected, "{change}: cached list order differs from a fresh fill_order");
            let mut previews: Vec<_> = f.jobs.iter().filter(|j| j.preview.is_some() || j.loading).map(|j| &j.meta.id).collect();
            let mut cached: Vec<_> = f.jobs.previewed().iter().collect();
            previews.sort_unstable();
            cached.sort_unstable();
            assert_eq!(cached, previews, "{change}: previewed ids");
            if f.job.is_none() {
                let expected = f.jobs.iter().find(|j| j.state != JobState::Queued && f.reporting_link()
                    .is_none_or(|(printer, report)| j.meta.printer.is_some() && j.meta.for_report(printer, report)));
                assert_eq!(f.shown().map(|j| &j.meta.id), expected.map(|j| &j.meta.id), "{change}: shown fallback");
            }
        };
        assert_eq!(f.jobs.len(), 1000, "from vector: all jobs retained");
        check(&f, "from vector, reporting printer has no jobs");
        let mut preparing = job(1000, JobState::Preparing, "B");
        preparing.preview = Some(preview());
        f.jobs.insert_newest(preparing);
        check(&f, "insert_newest after cached miss");
        let removed = f.jobs.remove("1000");
        assert!(removed.is_some_and(|j| j.state == JobState::Preparing) && f.jobs.position("1000").is_none(), "remove Preparing: job and index entry removed");
        check(&f, "remove Preparing after cached hit");
        f.jobs.get_mut("998").unwrap().state = JobState::Finished;
        check(&f, "Sent to Finished through get_mut");
        let queued = f.jobs.position("997").unwrap();
        f.jobs.at_mut(queued).state = JobState::Sent;
        check(&f, "Queued to Sent through at_mut");
        f.jobs.merge(vec![job(1001, JobState::Finished, "B"), job(1016, JobState::Queued, "B")]);
        assert_eq!(f.jobs.len(), 1002, "startup merge keeps existing and restored jobs");
        check(&f, "startup merge");
        f.reporting_printer = Some(PrinterChoice::Real("A".into()));
        check(&f, "change reporting printer");
        Arc::make_mut(f.reporting_snapshot.as_mut().unwrap()).serial_suffix = Some("0002".into());
        check(&f, "change report serial suffix");
        Arc::make_mut(f.reporting_snapshot.as_mut().unwrap()).serial_suffix = None;
        check(&f, "remove report serial suffix");
        Arc::make_mut(f.reporting_snapshot.as_mut().unwrap()).virtual_printer = true;
        check(&f, "change virtual report flag");
        for id in ["1016", "1001"] {
            f.job = Some(PrinterJob { id: Some(id.into()), ..Default::default() });
            check(&f, "change printing job");
        }
        let rev = f.jobs.rev();
        f.jobs.get_mut("997").unwrap().preview = Some(preview());
        check(&f, "set preview");
        f.jobs.get_mut("997").unwrap().preview = None;
        check(&f, "drop preview");
        f.jobs.get_mut("997").unwrap().loading = true;
        check(&f, "start loading preview");
        {
            let mut loaded = f.jobs.get_mut("997").unwrap();
            loaded.loading = false;
            loaded.preview = Some(preview());
        }
        check(&f, "replace loading flag with preview");
        assert_eq!(f.jobs.rev(), rev, "preview changes keep list revision");
        {
            let mut ended = f.jobs.get_mut("998").unwrap();
            ended.reached = 7.0;
            ended.ended_at = Some(12.0);
        }
        assert_eq!(f.jobs.rev(), rev, "progress-only update keeps revision");
        check(&f, "progress-only update");
        f.jobs.clear();
        assert!(f.jobs.position("998").is_none(), "clear: old id removed");
        check(&f, "clear");
    }

    #[test]
    fn only_the_confirmed_link_can_match_or_end_a_job() {
        let mut state = PrintState::default();
        state.links.picked = PrinterChoice::Real("bench".into());
        let meta = jobs::JobMeta { id: "real".into(), name: "cube".into(), printer: state.links.picked.id(), serial_suffix: Some("0001".into()), layers: 4, ..Default::default() };
        state.follow.jobs.push(CommittedJob::restored(meta, jobs::SavedState { state: JobState::Sent, ..Default::default() }, 0.0, 0.0));
        let report = |state: &mut PrintState, virtual_printer, serial: Option<&str>, gcode: &str| {
            let status = fab_printer_link::model::PrinterState {
                gcode_state: Some(gcode.into()), job_name: Some("cube".into()), total_layers: Some(4), ..Default::default()
            };
            state.printers.set(&state.links.picked, 1, Arc::new(Snapshot { virtual_printer, serial_suffix: serial.map(str::to_string), state: Arc::new(status), ..Default::default() }));
            printer_changed(state, 1.0);
        };
        for gcode in ["IDLE", "FINISH", "RUNNING"] {
            report(&mut state, true, Some("0001"), gcode);
            assert_eq!(state.follow.jobs[0].state, JobState::Sent, "a twin's {gcode} leaves the real job running");
            assert!(state.follow.shown().is_none(), "a twin's {gcode} cannot show the real job");
        }
        assert!(match_line(None, &state.follow).unwrap().ends_with("saved under that name: []"), "the twin's diagnostics exclude the real job");
        assert!(state.unwatched_while_virtual(&state.follow.jobs[0]));
        let mut twin = state.follow.jobs[0].clone();
        let meta = Arc::make_mut(&mut twin.meta);
        meta.id = "twin".into();
        meta.virtual_printer = true;
        state.follow.jobs.push(twin);
        let pick = state.links.picked.clone();
        unlink_printer(&mut state, &pick, Some("Switched back to Connected."), 2.0);
        let twin = &state.follow.jobs[1];
        assert_eq!(twin.state, JobState::Stopped);
        let saved = twin.saved(3.0, 10.0);
        assert_eq!(saved.stopped_reason.as_deref(), Some("Switched back to Connected."));
        assert!(state.follow.unsaved.iter().any(|id| id == "twin"));
        assert_eq!(state.follow.jobs[0].state, JobState::Sent);
        for gcode in ["IDLE", "FINISH", "RUNNING"] {
            report(&mut state, false, Some("0002"), gcode);
            assert_eq!(state.follow.jobs[0].state, JobState::Sent, "a replacement machine's {gcode} leaves the original job running");
            assert!(state.follow.shown().is_none(), "a replacement machine's {gcode} cannot show the original job");
        }
        assert!(match_line(None, &state.follow).unwrap().ends_with("saved under that name: []"), "the replacement's diagnostics exclude the original job");
        for suffix in [None, Some("0001")] {
            report(&mut state, false, suffix, "RUNNING");
            assert_eq!(state.follow.job.as_ref().unwrap().id.as_deref(), Some("real"), "compatible printer suffix {suffix:?}");
        }
        report(&mut state, false, Some("0001"), "FINISH");
        assert_eq!(state.follow.jobs[0].state, JobState::Finished, "the real printer finishes its own job");

        // A link that never reported lets go of what it sent all the same.
        unlink_printer(&mut state, &pick, None, 3.0);
        let printer = state.links.picked.id();
        for (id, virtual_printer, link_send) in [("unheard-twin", true, 1), ("unheard-real", false, 2)] {
            let meta = jobs::JobMeta { id: id.into(), name: "cube".into(), printer: printer.clone(), virtual_printer, layers: 4, ..Default::default() };
            state.follow.jobs.push(CommittedJob { meta: Arc::new(meta), state: JobState::Sent, link_send, ..Default::default() });
        }
        assert!(state.target_printer().is_none());
        unlink_printer(&mut state, &pick, Some("Switched back to Connected."), 4.0);
        let twin = state.follow.job_of("unheard-twin").unwrap();
        assert_eq!((&twin.state, twin.link_send, twin.stopped_reason.as_deref()), (&JobState::Stopped, 0, Some("Switched back to Connected.")), "an unheard twin's print stops when it is unlinked");
        let real = state.follow.job_of("unheard-real").unwrap();
        assert_eq!((&real.state, real.link_send, real.restored), (&JobState::Sent, 0, true), "an unheard link's real job is let go: no send number, its end left to the printer's reports");
    }

    #[test]
    fn a_new_layer_logs_its_real_time_against_the_planned_one() {
        let mut s = PrintState::default();
        s.follow.jobs.push(sent("block", preview(), 100.0));
        let mut r = Reports::default();
        report(&mut s, &mut r, r#"{"print":{"msg":0,"gcode_state":"PREPARE","subtask_name":"block","layer_num":0,"total_layer_num":4}}"#, 100.0);
        let next = |r: &mut Reports, json: &str| Snapshot { state: Arc::new(r.apply(json.as_bytes()).unwrap().unwrap()), ..Default::default() };
        // Nothing printed yet, no line.
        let snapshot = next(&mut r, r#"{"print":{"msg":1,"stg_cur":2}}"#);
        assert_eq!(layer_line(&s, &s.links.picked, &snapshot, 110.0), None);
        // Layer 3, the printer's numbering: index 2 of the slice, planned at 30 s.
        let snapshot = next(&mut r, r#"{"print":{"msg":1,"gcode_state":"RUNNING","layer_num":3,"mc_percent":60,"mc_remaining_time":12}}"#);
        assert_eq!(layer_line(&s, &s.links.picked, &snapshot, 142.5).as_deref(), Some("layer 3 / 4: 42.5 s since Start print, planned start 30.0 s, printer 60 %, 12 min left"));
        // The same layer again says nothing.
        report(&mut s, &mut r, r#"{"print":{"msg":1}}"#, 142.5);
        let snapshot = next(&mut r, r#"{"print":{"msg":1,"mc_percent":61}}"#);
        assert_eq!(layer_line(&s, &s.links.picked, &snapshot, 143.0), None);
        // A job Fab has no copy of: the printer's numbers alone.
        s.follow.jobs.clear();
        s.printers.clear();
        s.follow.job = None;
        let snapshot = next(&mut r, r#"{"print":{"msg":1,"layer_num":4}}"#);
        assert_eq!(layer_line(&s, &s.links.picked, &snapshot, 150.0).as_deref(), Some("layer 4 / 4: no Start print here, no slice, printer 61 %, 12 min left"));
    }

    /// A reconnect that missed job A's end: the report of job B doesn't borrow A's times.
    #[test]
    fn a_layer_of_another_job_logs_none_of_the_last_jobs_times() {
        let mut s = PrintState::default();
        s.follow.jobs.push(sent("a", preview(), 100.0));
        let mut r = Reports::default();
        report(&mut s, &mut r, r#"{"print":{"msg":0,"gcode_state":"RUNNING","subtask_name":"a","layer_num":2,"total_layer_num":4}}"#, 110.0);
        let snapshot = Snapshot { state: Arc::new(r.apply(br#"{"print":{"msg":1,"subtask_name":"b","layer_num":3,"total_layer_num":4,"mc_percent":60,"mc_remaining_time":12}}"#).unwrap().unwrap()), ..Default::default() };
        assert_eq!(layer_line(&s, &s.links.picked, &snapshot, 150.0).as_deref(), Some("layer 3 / 4: no Start print here, no slice, printer 60 %, 12 min left"));
        // The other way round: job A's own report has its times.
        let snapshot = Snapshot { state: Arc::new(r.apply(br#"{"print":{"msg":1,"subtask_name":"a","layer_num":4}}"#).unwrap().unwrap()), ..Default::default() };
        assert_eq!(layer_line(&s, &s.links.picked, &snapshot, 150.0).as_deref(), Some("layer 4 / 4: 50.0 s since Start print, planned start 40.0 s, printer 60 %, 12 min left"));
    }

    /// A virtual printer's reported clock is the playhead, exactly, and runs at its rate; a
    /// printer that reports none keeps the estimate.
    #[test]
    fn a_reported_job_clock_places_the_playhead_exactly() {
        let mut s = PrintState::default();
        s.set_preview(preview());
        s.follow.jobs.push(sent("block", preview(), 0.0));
        s.follow.monitor = true;
        let report = |s: &mut PrintState, layer: u32, clock: Option<(f64, f64)>, now: f64| {
            let status = fab_printer_link::model::PrinterState {
                gcode_state: Some("RUNNING".into()), job_name: Some("block".into()), layer: Some(layer), total_layers: Some(4),
                print_seconds: clock.map(|c| c.0), print_rate: clock.map(|c| c.1), ..Default::default()
            };
            s.links.picked = PrinterChoice::Real("Sim".into());
            s.printers.set(&s.links.picked, 1, Arc::new(Snapshot { name: "Sim".into(), status: ConnectionStatus::Connected, state: Arc::new(status), ..Default::default() }));
            printer_changed(s, now)
        };
        // Layer 2 of the slice runs from 20 s to 30 s.
        report(&mut s, 2, Some((22.5, 2.0)), 100.0);
        assert_eq!(s.follow.live, 22.5, "the printer's clock, not the layer's start or the time left");
        let text = view_text(&s, &preview());
        assert!(text.ends_with("head position from the printer's clock"), "a reported clock is not called an estimate: {text}");
        place(&mut s, 102.0);
        assert_eq!(s.follow.live, 26.5, "it runs at the reported rate");
        report(&mut s, 2, Some((27.0, 2.0)), 103.0);
        assert_eq!(s.follow.live, 27.0, "the next report places it again");
        place(&mut s, 120.0);
        assert!(s.follow.live > 29.9 && s.follow.live < 30.0, "it waits at the end of the layer: {}", s.follow.live);
        report(&mut s, 2, Some((28.0, 0.0)), 130.0);
        place(&mut s, 140.0);
        assert_eq!(s.follow.live, 28.0, "a rate of 0 holds it");
        // A report with no clock is estimated as it always was: a new layer starts at its first move.
        report(&mut s, 3, None, 150.0);
        assert_eq!(s.follow.live, 30.0);
        assert_eq!(s.follow.job.as_ref().unwrap().rate, None);
        let text = view_text(&s, &preview());
        assert!(text.ends_with("head position estimated from Fab's slice timing"), "without a clock the head is an estimate: {text}");
    }

    #[test]
    fn showing_a_printer_projects_its_own_clock_and_last_report() {
        use fab_printer_link::{model::PrinterState, Snapshot};
        let [a, b] = ["A", "B"].map(|n| PrinterChoice::Real(n.into()));
        for exact in [false, true] {
            let mut p = PrintState::default();
            p.follow.monitor = true;
            p.links.picked = a.clone();
            p.printers.install(&a, 1, false);
            p.printers.set(&a, 1, Arc::new(Snapshot { name: "A".into(), ..Default::default() }));
            reported(&mut p, &a, 0.0);
            p.printers.install(&b, 2, exact);
            let pv = preview_of(7);
            let mut saved = sent("block", pv.clone(), 0.0);
            let meta = Arc::make_mut(&mut saved.meta);
            meta.printer = b.id();
            meta.virtual_printer = exact;
            let id = meta.id.clone();
            // B's geometry is still on disk throughout its running reports.
            saved.preview = None;
            p.follow.jobs.push(saved);
            let snapshot = |layer, paused, seconds, remaining| Arc::new(Snapshot {
                name: "B".into(), virtual_printer: exact, state: Arc::new(PrinterState {
                    job_name: Some("block".into()), total_layers: Some(7), layer: Some(layer),
                    gcode_state: Some(if paused { "PAUSE" } else { "RUNNING" }.into()),
                    remaining_minutes: Some(remaining), print_seconds: exact.then_some(seconds),
                    print_rate: exact.then_some(if paused { 0.0 } else { 2.0 }), ..Default::default()
                }), ..Default::default()
            });
            let update = |p: &mut PrintState, report, now| {
                p.printers.set(&b, 2, report);
                reported(p, &b, now);
            };
            p.shown = Some(b.clone());
            update(&mut p, snapshot(5, false, 52.0, 0.45), 1.0); // first-sight estimate is 80 - 27 = 53
            update(&mut p, snapshot(5, false, 56.0, 0.4), 3.0);
            p.shown = None;
            printer_changed(&mut p, 3.0);
            let paused = snapshot(5, true, 58.0, 0.4);
            update(&mut p, paused.clone(), 5.0);
            update(&mut p, Arc::new((*paused).clone()), 7.0); // command-only: same state Arc
            p.follow.job_of_mut(&id).unwrap().preview = Some(pv);
            p.shown = Some(b.clone());
            printer_changed(&mut p, 9.0);
            assert_eq!(p.follow.reporting_printer.as_ref(), Some(&b), "projection must use shown B, not target A");
            let job = p.follow.job.as_ref().unwrap();
            assert_eq!(job.layer, 5, "B's paused layer is available immediately");
            assert_eq!(job.time, if exact { 58.0 } else { 57.0 }, "B's first-sight estimate plus four running seconds, or B's exact clock");
            assert!(!job.running && job.time_at(12.0) == job.time_at(9.0), "B stayed paused while it was hidden");
            assert_eq!(9.0 - p.follow.heard.unwrap().1, 4.0, "B's age counts from its state report, across commands and navigation");
            update(&mut p, snapshot(6, false, 61.0, 0.2), 13.0);
            let job = p.follow.job.as_ref().unwrap();
            assert_eq!(job.time, if exact { 61.0 } else { 60.0 }, "an adjacent estimated layer starts at its beginning; an exact report wins");
            p.shown = None;
            printer_changed(&mut p, 14.0);
            p.shown = Some(b.clone());
            printer_changed(&mut p, 15.0);
            assert_eq!(p.follow.job.as_ref().unwrap().time_at(15.0), if exact { 65.0 } else { 62.0 },
                "reopening a running printer preserves its sample time and rate");

            // set can replace an incarnation without install, even with the very same snapshot.
            let repeated = p.shown_printer().unwrap().clone();
            p.printers.set(&b, 3, repeated);
            reported(&mut p, &b, 20.0);
            assert_eq!(p.follow.heard.unwrap().1, 20.0, "new epoch must forget the previous report identity");
            if !exact { assert_eq!(p.follow.job.as_ref().unwrap().time, 68.0, "a replacement first sees layer 6 with twelve seconds left"); }
            p.printers.install(&b, 4, exact);
            printer_changed(&mut p, 25.0);
            assert!(p.follow.job.is_none() && p.follow.heard.is_none() && p.follow.reporting_printer.is_none(),
                "showing B's replacement before its first report must clear the projection");
        }
    }

    #[test]
    fn monitor_follows_the_reported_layer_and_hands_back_on_manual_playback() {
        let mut s = PrintState::default();
        s.set_preview(preview());
        s.follow.jobs.push(sent("block", preview(), 0.0));
        s.follow.monitor = true;
        let mut r = Reports::default();
        // Preparing: following, nothing printed yet.
        assert!(!report(&mut s, &mut r, r#"{"print":{"msg":0,"gcode_state":"PREPARE","subtask_name":"block","layer_num":0,"total_layer_num":4,"stg_cur":2}}"#, 100.0));
        assert!(s.following().is_some());
        // Nothing printing yet: the whole job, all of it still to print.
        assert_eq!((s.follow.live, s.play.time, s.play.layer_hi), (0.0, 50.0, 3));
        assert_eq!(s.follow.job.as_ref().unwrap().stage.as_deref(), Some("Heating the bed"));
        // First sight of layer 2 with 25 s left: 25 s from the end, inside layer 2 (20..30).
        assert!(report(&mut s, &mut r, r#"{"print":{"msg":1,"gcode_state":"RUNNING","stg_cur":0,"layer_num":2,"mc_remaining_time":0.4166666667}}"#, 200.0));
        assert_eq!(s.play.layer_hi, 1);
        assert!((s.play.time - 25.0).abs() < 1e-6, "{}", s.play.time);
        // The clock runs, and waits at the end of the layer.
        assert!(place(&mut s, 203.0));
        assert!(s.follow.head_moves, "the view draws at the head's pace, with nothing that waits for it to stand");
        assert!((s.play.time - 28.0).abs() < 1e-6);
        assert!(!place(&mut s, 260.0), "waits for the next report");
        assert!(!s.follow.head_moves);
        assert!(s.play.time < 30.0 && s.play.time > 29.9);
        // The next layer starts at its first move.
        report(&mut s, &mut r, r#"{"print":{"msg":1,"layer_num":3}}"#, 261.0);
        assert_eq!((s.play.layer_hi, s.play.time), (2, 30.0));
        // Paused: the nozzle holds.
        report(&mut s, &mut r, r#"{"print":{"msg":1,"gcode_state":"PAUSE"}}"#, 262.0);
        assert!(!place(&mut s, 270.0));
        assert_eq!(s.play.time, 31.0);
        // Out of Monitor: the slider is the user's again.
        s.follow.monitor = false;
        assert!(s.following().is_none());
        s.follow.monitor = true;
        place(&mut s, 270.0);
        apply(&mut s, &PrintAction::SetTopLayer(0));
        assert!(!s.follow.on && s.following().is_none(), "manual playback ends following");
        assert_eq!(s.play.layer_hi, 0);
        apply(&mut s, &PrintAction::FollowPrinter(true));
        assert_eq!(s.play.layer_hi, 2, "following again jumps to the printer's layer");
    }

    /// The plate's model may arrive after Monitor framed its job: the framing goes to the view
    /// Design comes back to.
    #[test]
    fn a_plate_arriving_behind_monitors_job_frames_design_not_the_job() {
        use crate::api::{AppState, PaneId, ShellAction, Workspace};
        let mut state = AppState::default();
        assert!(state.apply_core(&ShellAction::SetWorkspace(Workspace::Monitor)));
        state.print.follow.monitor = true;
        state.print.follow.jobs.push(sent("block", preview(), 0.0));
        let job = *state.view.camera(PaneId::PRIMARY);
        let scene = crate::api::Scene::from_model(crate::model::fixture::synthetic_model(20_000, 40), &mut |_| {});
        state.update_scene(Arc::new(scene), true);
        assert_eq!(*state.view.camera(PaneId::PRIMARY), job);
        assert!(state.apply_core(&ShellAction::SetWorkspace(Workspace::Design)));
        assert_ne!(*state.view.camera(PaneId::PRIMARY), job, "Design's view fits the plate");
    }

    #[test]
    fn the_log_says_which_job_a_report_went_to_only_when_that_changes() {
        let mut s = PrintState::default();
        s.follow.jobs_read = true;
        s.follow.jobs.push(sent("block", preview(), 0.0));
        let mut r = Reports::default();
        report(&mut s, &mut r, r#"{"print":{"msg":0,"gcode_state":"RUNNING","subtask_name":"block","layer_num":3,"total_layer_num":4}}"#, 1.0);
        let line = match_line(None, &s.follow).expect("a new job says so");
        assert!(line.starts_with("the printer is on block, layer 3 / 4: job id-block"), "{line}");
        assert!(line.contains("Printing, 4 layers"), "{line}");
        let was = s.follow.job.clone();
        assert_eq!(match_line(was.as_ref(), &s.follow), None, "the same match");
        report(&mut s, &mut r, r#"{"print":{"msg":0,"gcode_state":"RUNNING","subtask_name":"block","layer_num":3,"total_layer_num":80}}"#, 2.0);
        let line = match_line(was.as_ref(), &s.follow).expect("no match now");
        assert!(line.contains("no slice: Fab has no copy of this job"), "{line}");
        assert!(line.ends_with("saved under that name: [4 layers Printing]"), "{line}");
    }

    #[test]
    fn a_job_fab_did_not_commit_says_so() {
        let mut s = PrintState::default();
        s.set_preview(preview());
        s.follow.jobs_read = true;
        s.follow.monitor = true;
        let mut r = Reports::default();
        report(&mut s, &mut r, r#"{"print":{"msg":0,"gcode_state":"RUNNING","subtask_name":"vase","layer_num":12,"total_layer_num":80,"mc_percent":37,"mc_remaining_time":83}}"#, 1.0);
        let job = s.follow.job.as_ref().unwrap();
        assert!(job.preview.is_none() && job.unmatched.is_some());
        assert_eq!((job.layer_text(), job.status_text()), ("12 / 80".to_string(), "Printing  ·  37 %  ·  1:23:00 left".to_string()));
        assert!(s.following().is_none());
        // Same name, other layer count: not the same file. The plate's slice is never a copy.
        s.follow.jobs.push(sent("block", preview(), 0.0));
        report(&mut s, &mut r, r#"{"print":{"msg":0,"gcode_state":"RUNNING","subtask_name":"block","layer_num":2,"total_layer_num":80}}"#, 2.0);
        assert!(s.follow.job.as_ref().unwrap().preview.is_none() && s.following().is_none());
        report(&mut s, &mut r, r#"{"print":{"msg":1,"total_layer_num":4}}"#, 3.0);
        assert!(s.following().is_some_and(|p| p.id == 7));
        // Finished: nothing to follow.
        report(&mut s, &mut r, r#"{"print":{"msg":1,"gcode_state":"FINISH"}}"#, 4.0);
        assert!(s.follow.job.is_none());
    }

    /// A job Fab has no copy of shows no slice at all, followed or not.
    #[test]
    fn a_job_fab_has_no_copy_of_shows_no_preview() {
        let mut s = PrintState::default();
        s.set_preview(preview());
        s.play.active = true;
        s.follow.monitor = true;
        let mut r = Reports::default();
        report(&mut s, &mut r, r#"{"print":{"msg":0,"gcode_state":"RUNNING","subtask_name":"vase","layer_num":12,"total_layer_num":80}}"#, 1.0);
        assert!(s.monitor_holds() && s.monitor_preview().is_none());
        assert!(s.showing().is_none());
        s.follow.on = false;
        assert!(s.showing().is_none());
    }

    #[test]
    fn monitor_shows_the_job_that_was_sent_whatever_the_plate_does() {
        let mut s = PrintState::default();
        s.set_preview(preview());
        s.play.active = true;
        let job = preview();
        s.follow.jobs.push(sent("block", job.clone(), 100.0));
        let sent = job;
        s.follow.monitor = true;
        s.follow.hidden_play = s.play.clone();
        // On its way: the whole job, nothing printed.
        place(&mut s, 100.0);
        assert!(Arc::ptr_eq(s.showing().unwrap(), &sent));
        assert_eq!((s.follow.live, s.play.time, s.play.layer_hi), (0.0, 50.0, 3));
        assert!(view_text(&s, &sent).contains("on its way"));

        // Printing: the head on its layer, by Fab's timing, and it says so.
        let mut r = Reports::default();
        assert!(report(&mut s, &mut r, r#"{"print":{"msg":0,"gcode_state":"RUNNING","stg_cur":0,"subtask_name":"block","layer_num":2,"total_layer_num":4,"mc_remaining_time":0.4166666667}}"#, 200.0));
        assert_eq!(s.play.layer_hi, 1);
        assert!((s.follow.live - 25.0).abs() < 1e-6);
        assert!(view_text(&s, &sent).contains("estimated"), "{}", view_text(&s, &sent));

        // Looking ahead: the view stays there, the head moves on and frames keep coming.
        apply(&mut s, &PrintAction::SetTopLayer(3));
        assert!(s.following().is_none() && Arc::ptr_eq(s.showing().unwrap(), &sent));
        let looked = s.play.time;
        assert!(place(&mut s, 203.0), "the head moves while the view looks ahead");
        assert!((s.follow.live - 28.0).abs() < 1e-6, "{}", s.follow.live);
        assert_eq!((s.play.layer_hi, s.play.time), (3, looked));
        assert_eq!(view_text(&s, &sent), "Looking ahead at layer 4: the printer is on layer 2 / 4, the head shows where it is");
        apply(&mut s, &PrintAction::SetTopLayer(0));
        assert!(view_text(&s, &sent).starts_with("Looking back at layer 1:"));
        apply(&mut s, &PrintAction::SetTopLayer(3));

        // The plate slices on (Design's business): the job, its layers and its view don't move,
        // Design's playback does.
        let looked = s.play.clone();
        let design = preview_of(9);
        s.time_preview(preview_of(7));
        s.stream_preview(preview_of(8));
        s.set_preview(design.clone());
        s.stale = true;
        assert!(Arc::ptr_eq(s.showing().unwrap(), &sent));
        assert_eq!((s.play.layer_hi, s.play.time, s.play.playing), (looked.layer_hi, looked.time, looked.playing));
        assert_eq!(s.follow.hidden_play.layer_hi, 8);
        assert!(s.markers().is_none(), "the plate's issue markers don't show over the job");
        report(&mut s, &mut r, r#"{"print":{"msg":1,"layer_num":3}}"#, 204.0);
        assert!(Arc::ptr_eq(s.follow.job.as_ref().unwrap().preview.as_ref().unwrap(), &sent));

        // Back to live, in one action.
        apply(&mut s, &PrintAction::FollowPrinter(true));
        assert!(s.following().is_some());
        assert_eq!(s.play.layer_hi, 2);
        assert!((30.0..40.0).contains(&s.play.time), "{}", s.play.time);
        report(&mut s, &mut r, r#"{"print":{"msg":1,"layer_num":3,"gcode_state":"PAUSE"}}"#, 205.0);

        // Over: the job stays with how far it got, until its card is closed.
        report(&mut s, &mut r, r#"{"print":{"msg":1,"gcode_state":"IDLE"}}"#, 210.0);
        assert!(s.follow.job.is_none() && Arc::ptr_eq(s.showing().unwrap(), &sent));
        assert_eq!(s.play.layer_hi, 2, "what is on the plate");
        assert!((30.0..40.0).contains(&s.follow.live), "{}", s.follow.live);
        assert_eq!(s.play.time, s.follow.live);
        assert_eq!(view_text(&s, &sent), "block  ·  printed up to layer 3 of 4");
        apply(&mut s, &PrintAction::CloseJob);
        assert!(!s.monitor_holds());
        assert_eq!(s.play.layer_hi, 8, "closed, the view is what the other workspaces show");
        assert!(Arc::ptr_eq(s.showing().unwrap(), &design));
    }

    /// Monitor without a job shows the plate's slice, and each new one.
    #[test]
    fn an_idle_monitor_moves_with_the_plates_slice() {
        let mut s = PrintState::default();
        s.set_preview(preview());
        s.play.active = true;
        s.follow.monitor = true;
        s.follow.hidden_play = s.play.clone();
        s.set_preview(preview_of(9));
        assert_eq!((s.play.layer_hi, s.follow.hidden_play.layer_hi), (8, 8));
        assert!(s.showing().is_some_and(|p| p.max_layer() == 8));
    }

    #[test]
    fn reported_upload_name_matches_the_saved_job() {
        assert!(same_name("Block", &fab_printer_link::job::plain_file_name("Block"), true));
        assert!(!same_name("Other", &fab_printer_link::job::plain_file_name("Block"), true));
        assert!(!same_name("Block", "Block", true), "a numbered printer names the uploaded file");
        assert!(same_name("Block", "Block.gcode.3mf", false));
        // The first family's names are its own: no upload-name match, so no collisions.
        assert!(!same_name("Block", &fab_printer_link::job::plain_file_name("Block"), false));
        assert!(!same_name("a b", "a-b.gcode", false));
    }
