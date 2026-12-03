    use super::*;

    #[test]
    fn a_settled_inserts_hit_survives_streamed_report_replacement_once() {
        let _hub = HUB_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let _cx = crate::cx_owned();
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let seen = delivered.clone();
        let mut cx = Cx::new(Box::new(move |_, event| {
            if let Event::Actions(actions) = event {
                for action in actions {
                    if let Some(PrintEvent::Issues { report, .. }) = action.downcast_ref::<PrintEvent>() {
                        seen.lock().unwrap().push(report.clone());
                    }
                }
            }
        }));
        let part = fab_plate::Part {
            object: "insert".into(), name: "Insert".into(), filament: 1, color: [1.0; 4], nozzle: None,
            mesh: fab_plate::PartMesh {
                positions: (0..8).map(|i| [2.0 + (i & 1) as f64, -1.0 + 2.0 * ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64]).collect(),
                triangles: vec![[0,2,1], [1,2,3], [4,5,6], [5,7,6], [0,1,4], [1,5,4], [2,6,3], [3,6,7], [0,4,2], [2,4,6], [1,3,5], [3,7,5]],
            },
            field_bounds: None, field_floor: None, print: Vec::new(), print_mesh: None, paint: None, body_of: None,
            ..Default::default()
        };
        let insert = fab_plate::Insert { into: "host".into(), clearance: 0.0, embed: false, melt: None };
        let hits = fab_printability::insert::bead_issues(&[(&part, &insert)], &mut line(0, 0.2, 0.0, 0.0, 1.0).records().into_iter());
        let mut live = LiveState { revision: 7, settling: Some((7, 5, None)), ..Default::default() };
        let report = Arc::new(fab_printability::Report::default());
        handle(&mut live, Msg::Issues { revision: 7, report: report.clone(), done: 0, total: 1 });
        // The worker finishes after the first report: replay what was held, then replace it
        // with the final streamed report twice. Each delivery has exactly one insert hit.
        let (_, _, held) = live.settling.take().unwrap();
        live.settled = Some((7, 5));
        live.insert_issues = Some((7, hits));
        let (held, done, total) = held.unwrap();
        issues(&mut live, 7, held, done, total);
        for _ in 0..2 {
            handle(&mut live, Msg::Issues { revision: 7, report: report.clone(), done: 1, total: 1 });
        }
        // A later revision must not inherit this slice's findings.
        live.settled = Some((8, 6));
        handle(&mut live, Msg::Issues { revision: 8, report, done: 1, total: 1 });
        cx.handle_action_receiver();
        cx.handle_actions();
        let got: Vec<Vec<_>> = delivered.lock().unwrap().iter().map(|r| r.issues.iter()
            .map(|i| (i.kind, i.object.clone())).collect()).collect();
        let hit = vec![("insert_hit", Some("insert".to_string()))];
        assert_eq!(got, vec![hit.clone(), hit.clone(), hit, Vec::new()], "the held and replacement reports deliver the hit once, only for its slice");
    }

    /// Whether the ledger wrote revision `revision`'s viewed layer line among `lines`.
    fn viewed_line(lines: &[String], revision: u64) -> bool {
        lines.iter().any(|l| l.starts_with(&format!("fab: viewed layer revision={revision} ")))
    }

    /// The vase's viewed layer 5 (its part 1) planned by a drag's last step, revision 10, and on
    /// show as tile 70 in its preview 100.
    fn step_viewed(l: &mut Ledger) -> BTreeMap<(usize, u32), u64> {
        let shown = BTreeMap::from([((1, 5), 70)]);
        l.model_built(7, std::time::Instant::now(), 2.0);
        l.sent(10, 7);
        l.started(10, 7);
        l.viewed(10, 1, 5, 1.0, 1.0, 1.0);
        l.published(100, 10, |_, _| true, &shown, Some(std::time::Instant::now()), Vec::new());
        shown
    }

    /// The step's slice is whole, and the commit after it (the same content, revision 11) does
    /// no work: its preview keeps the step's tile. A frame that first draws the commit's preview
    /// draws the step's viewed layer; one whose preview holds another tile there does not.
    #[test]
    fn a_frame_that_first_draws_the_commits_preview_draws_the_steps_viewed_layer() {
        for (tile, drawn) in [(70, true), (71, false)] {
            let mut l = Ledger::new();
            let mut shown = step_viewed(&mut l);
            shown.insert((1, 5), tile);
            l.model_built(7, std::time::Instant::now(), 2.0);
            l.sent(11, 7);
            l.started(11, 7);
            l.published(101, 11, |_, _| true, &shown, Some(std::time::Instant::now()), Vec::new());
            let lines = l.drawn(101);
            assert_eq!(viewed_line(&lines, 10), drawn, "tile {tile}: {lines:?}");
        }
    }

    /// The commit's model (the step's plate) is built before the engine starts the drag's last
    /// step, and the commit comes while that step plans: the commit's viewed layer is the step's,
    /// said with no work, and its revision slices whole. Its line is written, timed from the
    /// commit's edit.
    #[test]
    fn a_commit_built_before_its_step_starts_writes_its_viewed_layer() {
        let mut l = Ledger::new();
        let shown = BTreeMap::from([((1, 5), 70)]);
        l.model_built(7, std::time::Instant::now(), 2.0);
        l.sent(10, 7);
        l.model_built(7, std::time::Instant::now(), 2.0);
        l.started(10, 7);
        l.sent(11, 7);
        l.viewed(10, 1, 5, 1.0, 1.0, 1.0);
        l.published(100, 10, |_, _| true, &shown, Some(std::time::Instant::now()), Vec::new());
        l.started(11, 7);
        l.viewed(11, 1, 5, 1.0, 0.0, 0.0);
        l.published(101, 11, |_, _| true, &shown, Some(std::time::Instant::now()), Vec::new());
        let lines = l.drawn(101);
        assert!(viewed_line(&lines, 11), "{lines:?}");
    }

    /// The frames lag: the Print editor's slice comes before any frame drew the live preview that
    /// holds the viewed layer, and the first frame draws the slice. With the viewed layer's tile
    /// still the live one there, it draws the viewed layer; with another tile there it does not.
    #[test]
    fn a_frame_that_first_draws_the_settled_slice_draws_the_viewed_layer() {
        for (tile, drawn) in [(70, true), (71, false)] {
            let mut l = Ledger::new();
            let mut shown = step_viewed(&mut l);
            shown.insert((1, 5), tile);
            l.settled(101, &shown);
            let lines = l.drawn(101);
            assert_eq!(viewed_line(&lines, 10), drawn, "tile {tile}: {lines:?}");
        }
    }

    /// Revision `revision`'s tile of `layer`.
    fn tile(layer: u32, revision: u64, ghost: bool) -> ShownTile {
        ShownTile { part: 0, layer, global: layer, hash: 0, stack: 0, z: 0.0, ghost, revision }
    }

    /// However many layers a revision draws, over however many frames, it writes one line, once
    /// its whole slice is on screen: what it drew, and how much before that. A later tile tells it
    /// again; a revision whose whole slice never comes is told by a later one's; and the Print
    /// editor's slice tells what is left.
    #[test]
    fn a_run_writes_one_line_however_many_layers_it_draws() {
        let drawn = |lines: &[String]| lines.iter().filter(|l| l.starts_with("fab live drawn:")).cloned().collect::<Vec<_>>();
        let mut l = Ledger::new();
        let (shown, now) = (BTreeMap::new(), Some(std::time::Instant::now()));
        l.published(1, 10, |_, _| true, &shown, now, (0..300).map(|i| tile(i, 10, false)).collect());
        assert!(drawn(&l.drawn(1)).is_empty(), "the first frame writes nothing yet");
        l.published(2, 10, |_, _| true, &shown, now, (300..600).map(|i| tile(i, 10, false)).chain([tile(600, 9, true), tile(601, 3, false)]).collect());
        assert!(drawn(&l.drawn(2)).is_empty(), "nor the second");
        l.published(3, 10, |_, _| true, &shown, now, vec![tile(602, 10, false)]);
        l.whole(3);
        let lines = drawn(&l.drawn(3));
        assert_eq!(lines.len(), 1, "{lines:?}");
        let parts = "fab live drawn: revision=10 602 new tiles in parts {0}, 1 ghost, 3 frames, 600 before the whole slice, ";
        assert!(lines[0].starts_with(parts) && lines[0].ends_with(" ms after the edit"), "{lines:?}");
        let runs = &l.runs[&10];
        assert_eq!((runs.tiles.len(), runs.tiles[601].revision, runs.tiles[601].layer), (602, 10, 602), "the slice tool has every tile");
        let mut joined = Vec::new();
        loop {
            let (page, left) = l.drawn_tiles(10, joined.len());
            assert!(!page.is_empty() && page.len() <= DRAWN_PAGE, "each page advances within the reply's limit");
            joined.extend(page);
            assert_eq!(left, runs.tiles.len() - joined.len(), "left counts the tiles after the page");
            if left == 0 { break; }
        }
        let fields = |t: &DrawnTile| (t.part, t.layer, t.revision, t.ms);
        assert_eq!(joined.iter().map(fields).collect::<Vec<_>>(), runs.tiles.iter().map(fields).collect::<Vec<_>>(), "pages keep every tile in order");
        for (revision, from) in [(99, 0), (10, runs.tiles.len()), (10, usize::MAX)] {
            let (page, left) = l.drawn_tiles(revision, from);
            assert!(page.is_empty() && left == 0, "an unknown revision or an exhausted range has no tiles left");
        }
        l.published(4, 10, |_, _| true, &shown, now, Vec::new());
        assert!(drawn(&l.drawn(4)).is_empty(), "a frame that draws nothing new tells nothing");
        l.published(5, 10, |_, _| true, &shown, now, vec![tile(603, 10, false)]);
        assert_eq!(drawn(&l.drawn(5)).len(), 1, "a later tile tells it again");

        l.published(6, 11, |_, _| true, &shown, now, vec![tile(0, 11, false)]);
        assert!(drawn(&l.drawn(6)).is_empty(), "an edit under way");
        l.published(7, 12, |_, _| true, &shown, now, vec![tile(0, 12, false)]);
        assert!(drawn(&l.drawn(7)).is_empty(), "another on top of it");
        l.published(8, 12, |_, _| true, &shown, now, Vec::new());
        l.whole(8);
        let lines = drawn(&l.drawn(8));
        assert!(lines.len() == 2 && lines[0].contains("revision=11 ") && lines[1].contains("revision=12 "), "the later whole slice tells the edit it superseded: {lines:?}");

        l.published(9, 13, |_, _| true, &shown, now, vec![tile(0, 13, false)]);
        assert!(drawn(&l.drawn(9)).is_empty());
        l.settled(10, &shown);
        let lines = drawn(&l.drawn(10));
        assert!(lines.len() == 1 && lines[0].contains("revision=13 "), "the Print editor's slice tells what is left: {lines:?}");

        for r in 20..100 {
            l.published(r, r, |_, _| true, &shown, now, vec![tile(0, r, false)]);
            l.drawn(r);
        }
        assert_eq!(l.runs.len(), DRAWN_RUNS, "the last revisions are kept");
    }

    /// An estimate asked for as the app ends finds the pool closed: it is dropped, and nothing panics.
    #[test]
    fn work_for_a_closed_pool_is_dropped() {
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let job = ran.clone();
        run_while_open(&TaskPool::closed(), Class::Background, "fab estimate", move || job.store(true, Ordering::Relaxed));
        assert!(!ran.load(Ordering::Relaxed));
    }

    fn layer(slot: &mut Slot, i: u32) {
        slot.layers.insert((i, 0), Arc::default());
    }

    /// One part layer's paths for a test: a 10 mm line from (x, y) at print z `z`, at 10 mm/s,
    /// laying `e` mm of filament.
    fn line(index: u32, z: f64, x: f64, y: f64, e: f64) -> LivePaths {
        let path = makepad_fab_toolpath::ExtrusionPath { pts: vec![Pt::from_mm(x, y), Pt::from_mm(x + 10.0, y)], width: 0.4, height: 0.2, area: e / 10.0, speed: 10.0, ..Default::default() };
        let layer = makepad_fab_toolpath::ObjectLayer { islands: vec![Arc::new(makepad_fab_toolpath::Island { walls: Vec::new(), fills: vec![path] })], ..Default::default() };
        let mut paths = LivePaths::default();
        paths.add_with(index as usize, z, &layer, 0, 1.0, makepad_fab_slice::live_paths::Kept::All);
        paths
    }

    /// A view that takes the newest publication while the owner decides to hold what it applied
    /// finds nothing held and asks for nothing: the owner sees the take and publishes before it
    /// parks, rather than leaving it for a next event (none comes once a slice is done).
    #[test]
    fn a_take_while_the_owner_holds_what_it_applied_gets_it_out() {
        let owner = LiveOwner::new();
        let published = std::sync::atomic::AtomicUsize::new(0);
        // a part's layer is applied; a message for now publishes on its own (as the checks' do)
        let handle = |l: &mut LiveState, m: Msg| match m {
            Msg::Part(e) => apply_queued(l, e),
            _ => {
                published.fetch_add(1, Ordering::Relaxed);
                owner.taken.store(false, Ordering::Release);
            }
        };
        let publish = |l: &mut LiveState| {
            l.unpublished = Unpublished::default();
            published.fetch_add(1, Ordering::Relaxed);
            owner.taken.store(false, Ordering::Release);
        };
        let work = Work { handle: &handle, publish: &publish, lost: &|why: String| panic!("the state was lost: {why}") };
        let state = owner.inbox.lock().unwrap().state.take().expect("the state is parked");
        let (arrived, go) = gates::arm("owner holds");
        std::thread::scope(|scope| {
            // An owner that ends or panics without holding takes the gate down: the wait below
            // fails at once. One that never gets there (a stalled build of its code) is the
            // runner's hang cut, whose stacks show this named thread where it waits.
            struct Disarm;
            impl Drop for Disarm {
                fn drop(&mut self) { gates::disarm("owner holds"); }
            }
            std::thread::Builder::new().name("live owner under test".into()).spawn_scoped(scope, || {
                let _disarm = Disarm;
                gates::mark();
                owner.run(state, vec![Msg::Part(event_of((2, 11, 1, 0, 0, 0))), Msg::StartView], true, &work);
            }).expect("the owner's thread");
            // No deadline: the owner applies one layer first, whose code a loaded box may still be building.
            arrived.recv().expect("the owner holds the layer it applied");
            assert!(!owner.took(), "the view takes the newest with nothing held yet: it asks for nothing");
            drop(go);
        });
        assert_eq!(published.load(Ordering::Relaxed), 2, "the layer applied before the take goes out before the owner parks");
        let inbox = owner.inbox.into_inner().unwrap();
        assert!(inbox.state.is_some_and(|l| l.unpublished == Unpublished::default()), "nothing waits for a next event");
    }

    /// A view's take that lands between a waiting message's look at `taken` and its `held` finds
    /// nothing held and asks for nothing; the message must not stay in the inbox with no owner
    /// coming. Both places that hold a message for the next take: a producer's post, and an owner
    /// parking with what came while it published.
    #[test]
    fn a_take_between_a_waiting_messages_look_and_its_hold_still_gets_it_out() {
        let mut stranded = Vec::new();
        for at in ["producer holds", "owner parks"] {
            let owner = LiveOwner::new();
            let handled = std::sync::atomic::AtomicUsize::new(0);
            let handle = |l: &mut LiveState, m: Msg| if let Msg::Part(e) = m {
                handled.fetch_add(1, Ordering::Relaxed);
                apply_queued(l, e);
            };
            let publish = |l: &mut LiveState| {
                l.unpublished = Unpublished::default();
                owner.taken.store(false, Ordering::Release);
            };
            let work = Work { handle: &handle, publish: &publish, lost: &|why: String| panic!("the state was lost: {why}") };
            // The view has not taken the newest publication yet.
            owner.taken.store(false, Ordering::Release);
            let part = || Msg::Part(event_of((2, 11, 1, 0, 0, 0)));
            let (arrived, go) = gates::arm(at);
            std::thread::scope(|scope| {
                struct Disarm(&'static str);
                impl Drop for Disarm {
                    fn drop(&mut self) { gates::disarm(self.0); }
                }
                std::thread::Builder::new().name(format!("live {at} under test")).spawn_scoped(scope, || {
                    let _disarm = Disarm(at);
                    gates::mark();
                    if at == "producer holds" {
                        // An engine worker posts a part while the state is parked.
                        owner.post_run(part(), true, &work);
                    } else {
                        // An owner finishing a publication finds a part that came meanwhile.
                        let state = owner.inbox.lock().unwrap().state.take().expect("the state is parked");
                        owner.inbox.lock().unwrap().msgs.push(part());
                        owner.run(state, Vec::new(), true, &work);
                    }
                }).expect("the thread under test");
                arrived.recv().unwrap_or_else(|_| panic!("{at}: the thread looked at taken and stopped before its hold"));
                assert!(!owner.took(), "{at}: the view takes the newest with nothing held yet: it asks for nothing");
                drop(go);
            });
            let inbox = owner.inbox.into_inner().unwrap();
            if handled.load(Ordering::Relaxed) != 1 || !inbox.msgs.is_empty() || inbox.state.is_none() {
                stranded.push(format!("{at}: {} part(s) handled, {} left in the inbox with no owner coming", handled.load(Ordering::Relaxed), inbox.msgs.len()));
            }
        }
        assert!(stranded.is_empty(), "a part waiting for a take that came between its look and its hold must still go out: {stranded:?}");
    }

    /// A queued event's identity, as the test made it: (kind, content key, revision, layer, region,
    /// which plan of the layer).
    type EventId = (u8, u64, u64, u32, u32, u32);

    fn event_of(id: EventId) -> LiveEvent {
        let (kind, key, revision, layer, region, plan) = id;
        match kind {
            0 => LiveEvent::Contours { revision, parts: vec![(key, Pt::default())], objects: Arc::from(["figure".to_string()]), age: 0.0 },
            1 => LiveEvent::PartRegions { part: 0, key, regions: 2, total: 40 },
            _ => {
                // the same geometry in every plan of a layer (no replan), told apart by its extrusion
                let paths = line(layer, 0.2, layer as f64, region as f64, plan as f64 + 1.0);
                LiveEvent::PartLayers { revision, pass: makepad_fab_slice::live::Pass::Window, part: 0, key, region, layers: vec![(layer, paths)], total: 40 }
            }
        }
    }

    fn id_of(e: &LiveEvent) -> EventId {
        match e {
            LiveEvent::Contours { revision, parts, .. } => (0, parts[0].0, *revision, 0, 0, 0),
            LiveEvent::PartRegions { key, .. } => (1, *key, 0, 0, 0, 0),
            LiveEvent::PartLayers { revision, key, region, layers, .. } => (2, *key, *revision, layers[0].0, *region, layers[0].1.records()[0].e.round() as u32 - 1),
            _ => unreachable!("the test queues contours, regions and layers"),
        }
    }

    /// What the live state holds that the events make: the plate, and per slot its content, its
    /// layers' records and who planned them, and the ghosts of superseded contents.
    fn digest(l: &LiveState) -> String {
        let slot = |s: &Slot| {
            let layers: Vec<String> = s.layers.iter().map(|(at, p)| format!("{at:?}={:?}@{:?}", p.records().iter().map(|m| (m.p0, m.e)).collect::<Vec<_>>(), s.by.get(at).map(|b| b.revision))).collect();
            format!("key {} rev {} regions {} total {} layers [{}]", s.key, s.revision, s.regions, s.total, layers.join(" "))
        };
        let slots: Vec<String> = l.slots.iter().map(|s| format!("{} | newer [{}] | good {:?}", slot(s), s.newer.iter().map(slot).collect::<Vec<_>>().join("; "), s.good.as_deref().map(slot))).collect();
        format!("placement {:?} revision {} complete {} slots {}", l.placement, l.revision, l.complete, slots.join(" // "))
    }

    /// An edit's events from many workers go into the live state in the order they were posted,
    /// whichever worker owns it, and leave it as one thread applying them in that order would: a
    /// worker's events in the order it sent them, the regions before the layers they announce, a
    /// new content's contours after the old one's layers, and the layers two workers planned
    /// both in the order they came. Publications follow the inbox (none shows less of it than the
    /// one before) and, paced by a view that takes them, come far fewer than the events.
    #[test]
    fn queued_events_apply_in_their_order_and_leave_the_state_a_single_sink_would() {
        let owner = LiveOwner::new();
        let applied: Mutex<Vec<EventId>> = Mutex::new(Vec::new());
        let apply_noted = |l: &mut LiveState, m: Msg| {
            let Msg::Part(e) = m else { return };
            applied.lock().unwrap().push(id_of(&e));
            apply_queued(l, e);
        };
        // a publication costs a while, and tells the view it is out: how much of the inbox it shows
        let shown: Mutex<Vec<usize>> = Mutex::new(Vec::new());
        let publish = |l: &mut LiveState| {
            l.unpublished = Unpublished::default();
            shown.lock().unwrap().push(applied.lock().unwrap().len());
            owner.taken.store(false, Ordering::Release);
            let t = std::time::Instant::now();
            while t.elapsed() < std::time::Duration::from_micros(200) {
                std::hint::spin_loop();
            }
        };
        let work = Work { handle: &apply_noted, publish: &publish, lost: &|why: String| panic!("the state was lost: {why}") };
        let push = |id: EventId| owner.post_run(Msg::Part(event_of(id)), true, &work);
        let done = std::sync::atomic::AtomicBool::new(false);
        let mut sent: Vec<Vec<EventId>> = Vec::new();
        std::thread::scope(|scope| {
            // the view: it takes each publication a while after it is out, and has the held one published
            scope.spawn(|| {
                while !done.load(Ordering::Acquire) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    if owner.took() {
                        owner.post_run(Msg::Took, true, &work);
                    }
                }
            });
            for (key, revision, workers) in [(11u64, 1u64, 8u32), (12, 2, 4)] {
                let lead = vec![(0, key, revision, 0, 0, 0), (1, key, 0, 0, 0, 0)];
                lead.iter().for_each(|&id| push(id));
                sent.push(lead);
                let batches: Vec<Vec<EventId>> = std::thread::scope(|workers_scope| {
                    let handles: Vec<_> = (0..workers).map(|w| workers_scope.spawn(move || {
                        let mut mine = Vec::new();
                        for layer in (0..40).filter(|l| l % workers == w) {
                            for region in 0..2 {
                                mine.push((2, key, revision, layer, region, w));
                            }
                        }
                        // the next worker's first layers planned again, racing its own plan of them
                        for layer in (0..40).filter(|l| l % workers == (w + 1) % workers).take(3) {
                            mine.push((2, key, revision, layer, 0, 100 + w));
                        }
                        for &id in &mine {
                            push(id);
                        }
                        mine
                    })).collect();
                    handles.into_iter().map(|h| h.join().unwrap()).collect()
                });
                sent.extend(batches);
            }
            done.store(true, Ordering::Release);
        });
        // the view takes the last: what is held goes out
        owner.taken.store(true, Ordering::Release);
        owner.post_run(Msg::Took, true, &work);
        let live = owner.inbox.into_inner().unwrap().state.expect("the state is parked");
        let applied = applied.into_inner().unwrap();
        let total: usize = sent.iter().map(Vec::len).sum();
        let mut all: Vec<EventId> = sent.iter().flatten().copied().collect();
        let mut got = applied.clone();
        all.sort_unstable();
        got.sort_unstable();
        assert_eq!(got, all, "every queued event is applied once");
        let at = |id: &EventId| applied.iter().position(|a| a == id).unwrap();
        for s in &sent {
            assert!(s.windows(2).all(|w| at(&w[0]) < at(&w[1])), "a sender's events apply in the order it sent them");
        }
        let last_of_first = sent[..9].iter().flatten().map(at).max().unwrap();
        assert!(last_of_first < at(&(0, 12, 2, 0, 0, 0)), "the new content's contours come after every layer of the old one");
        assert!(applied.iter().filter(|a| a.0 == 2).all(|a| at(a) > at(&(1, a.1, 0, 0, 0, 0))), "a content's regions come before its layers");
        // one thread applying the same events in the same order
        let mut single = LiveState::default();
        for &id in &applied {
            apply(&mut single, event_of(id));
        }
        assert_eq!(digest(&live), digest(&single), "the state is the one a single sink leaves");
        let shown = shown.into_inner().unwrap();
        assert!(shown.windows(2).all(|w| w[0] <= w[1]), "each publication shows the queue up to where the one before did, or further: {shown:?}");
        assert_eq!(shown.last().copied(), Some(total), "the last shows every event");
        assert!(shown.len() * 4 < total, "{} publications for {total} events: the paced ones take what came meanwhile together", shown.len());
    }

    /// The hang of #3620 (the second deadlock of the live slice's locks): with a live view on, a
    /// publication in progress and the estimate preview reading what it shows (the view's
    /// colours, the plate's objects), the person edits the plate. The publication and the preview
    /// are stopped where the hang's stacks had them, and the edit must return while they are
    /// still stopped; then they go on and the publication comes out. In the hang the preview held
    /// the view while it waited for the live state, the publisher held the live state while it
    /// waited for the view, and the edit (storing its view settings) waited for the view. The
    /// Print editor's calls return meanwhile too, with the view closed: a slice superseded by a
    /// newer plate, and one cancelled, are answered once the publication goes on (their answers
    /// let the preview go, and took the live state the publisher held for that). So do the
    /// view's and the rest of the UI's calls. With `FAB_GUARD_ROUNDS=<n>` it is the stress rig:
    /// n rounds, the stopped two let on in either order.
    #[test]
    fn a_plate_edit_returns_while_a_publication_and_an_estimate_preview_are_in_progress() {
        use makepad_fab_slice::live::{Estimate, Streamed};
        let _hub = HUB_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let _cx = crate::cx_shared();
        // No wait here has a deadline. A deadlock like #3620's never returns: the runner's hang
        // cut is its detector, and its stacks show each named thread at its gate or lock. A thread
        // that ends without reaching its gate takes the gate down, so that wait fails at once.
        init_for_tests();
        // A live view is on and the engine off: the edits go the real way in, and no slice of
        // theirs fails or publishes in the middle of the test.
        struct EngineOff;
        impl Drop for EngineOff {
            fn drop(&mut self) {
                *OBSERVE.lock().unwrap() = None;
                hub().engine.cancel();
                hub().engine.set_enabled(true);
            }
        }
        let machine = fab_plate::machine::Machine::dual_nozzle_350();
        let job_of = {
            let machine = machine.clone();
            move |gen: u64| PrintJob { gen, head_envelope: crate::dirs::FabDirs::system().head_envelope, settings: fab::print::PrintSettings::default(), colours: vec![[0.8; 4]], model_colours: vec![[0.8; 4]], shared_tools: Vec::new(), machine: machine.clone(), name: "block".into(), objects: Arc::from(["block".to_string()]), check: None, fallback: None, catalog: None, tests: None, melts: Vec::new() }
        };
        let job = Arc::new(job_of(0));
        // The edit's plate (an empty one), and the Print editor's (another).
        let setup = CheckSetup::fab_defaults();
        let plate = Arc::new(fab_plate::Plate::default());
        let input_of = move |plate_id: u64| {
            let make: makepad_fab_slice::live::MakeInput = {
                let (setup, plate, machine) = (setup.clone(), plate.clone(), machine.clone());
                Arc::new(move || input_for(plate_id, &setup, plate.clone(), machine.clone(), None, None))
            };
            SliceInput { plate_id, settings_id: setup.id_for(&plate), parts: 0, make }
        };
        let input = Arc::new(input_of(1));
        let (seen, observed) = std::sync::mpsc::channel();
        *OBSERVE.lock().unwrap() = Some(seen);
        hub().engine.set_enabled(false);
        let _engine_off = EngineOff;
        let view = Arc::new(LiveSlice::start());
        let contours = || LiveEvent::Contours { revision: 1, parts: Vec::new(), objects: Arc::from(["block".to_string()]), age: 0.0 };
        let preview = |mut taker: RecordTaker| {
            let _ = taker(Streamed::Done { estimate: Arc::new(Estimate { timeline: Default::default(), stats: Default::default(), changes: None, tools: Vec::new(), filament_temps: Vec::new(), seconds: 0.0 }) });
        };
        // The Print editor's calls, with the view closed (its preview goes with them): a slice
        // that a newer plate supersedes, and one cancelled.
        struct ViewClosed;
        impl ViewClosed {
            fn new() -> Self {
                hub().on.fetch_sub(1, Ordering::Relaxed);
                ViewClosed
            }
        }
        impl Drop for ViewClosed {
            fn drop(&mut self) {
                hub().on.fetch_add(1, Ordering::Relaxed);
            }
        }
        let print_calls = {
            let input = input.clone();
            move |edit: &PrintJob| {
                settle(job_of(1), input_of(2));
                set_input(&input, edit, std::time::Instant::now());
                settle(job_of(2), input_of(2));
                cancel();
            }
        };
        // The view's calls and the rest of the UI's, on a plate of its own (a small block).
        let ev = {
            use crate::print::slice_bench::plate;
            let script = "use mod.model.*\nuse mod.fab.*\nlet block = mod.model.sdf({bounds: [[-3mm, 0mm, -3mm], [3mm, 0.6mm, 3mm]] cell: 0.1mm field: fn(p) { return sdf_box(p - vec3(0, 0.3mm, 0), vec3(6mm, 0.6mm, 6mm)) }})\nobject(block)\n";
            let project = "use mod.fab.*\nscript(\"ui.cad.splash\")\nplace(\"ui\", object: \"block\", at: [80mm 165mm], name: \"Block\")\n";
            plate(&(project.into(), [("ui.cad.splash".into(), script.into())].into()))
        };
        let materials = crate::print::slice_bench::setup(&ev).materials(&ev.plate, &ev.machine).expect("materials");
        let ui_calls = {
            let (view, input) = (view.clone(), input.clone());
            move || {
                view.set_plate(ev.clone(), 0.2, materials.clone());
                view.set_transform(0, IDENTITY);
                view.release();
                let _ = view.latest();
                let _ = estimate_kept();
                estimate();
                set_focus_z(Some(0.3));
                shape_changed();
                shape_published();
                let _ = (revisions(), latest_sliced(), latest_toolpaths_revision(), input_revision(&input), ai_waiting());
            }
        };
        // Both answered as not sliced, by the live state's owner.
        let answered = |observed: &std::sync::mpsc::Receiver<(std::time::Instant, String, Option<Arc<PrintPreview>>, Option<Arc<LiveResult>>)>, live: bool| {
            let (mut sliced, mut published) = (0, !live);
            while sliced < 2 || !published {
                // (the observer's sender is the hub's: a missing answer hangs here, after `sliced` of 2)
                let o = observed.recv().unwrap_or_else(|_| panic!("{sliced} of the Print editor's 2 slices answered, the publication {}out", if published { "" } else { "not " }));
                sliced += (o.1 == "sliced false") as usize;
                published |= o.1 == "live" && o.3.is_some();
            }
        };
        // Every party once first, so nothing is compiled while they are stopped, and the live
        // state gets its contours: a publication then publishes. Each on a thread that holds no
        // lock, as the UI's and the engine's do (this one holds the hub tests' lock).
        let (warm_print, warm_job) = (print_calls.clone(), job.clone());
        std::thread::spawn(move || {
            let _closed = ViewClosed::new();
            warm_print(&warm_job);
        }).join().expect("the Print editor's calls");
        answered(&observed, false);
        let (warm_ui, warm_input, warm_job) = (ui_calls.clone(), input.clone(), job.clone());
        std::thread::spawn(move || {
            warm_ui();
            set_input(&warm_input, &warm_job, std::time::Instant::now());
            hub().owner.taken.store(true, Ordering::Release);
            post_live(Msg::Part(contours()));
            preview(records_taker(1, None).expect("the view has a machine"));
        }).join().expect("every party once");
        let (finished, done) = std::sync::mpsc::channel::<(&'static str, bool)>();
        // Each party on a thread named for it. One stopped at a gate that ends without reaching
        // it (it panicked, or took another path) takes its gate down before it reports, so the
        // round's wait for that gate fails at once and a later round's gate is never touched.
        let run = |name: &'static str, gate: Option<&'static str>, work: Box<dyn FnOnce() + Send>| {
            let finished = finished.clone();
            std::thread::Builder::new().name(name.into()).spawn(move || {
                gates::mark();
                let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_ok();
                if let Some(at) = gate { gates::disarm(at); }
                let _ = finished.send((name, ok));
            }).expect("a party's thread");
        };
        // Once here. The stress rig runs it FAB_GUARD_ROUNDS times, letting the two stopped ones
        // go on in either order.
        let rounds: u64 = std::env::var("FAB_GUARD_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(1);
        let mut order = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
        for round in 0..rounds {
            // The owner job the Print editor's answers started has parked the state: the
            // publication below takes it on its own thread.
            // (follows the owner: it parks the state once its job ends)
            while hub().owner.inbox.lock().unwrap().state.is_none() {
                std::thread::yield_now();
            }
            while observed.try_recv().is_ok() {}
            // The view took the last publication: the next is due.
            hub().owner.taken.store(true, Ordering::Release);
            let taker = records_taker(1, None).expect("the view has a machine");
            // The publisher, stopped owning the live state, before it reads the view.
            let (published, publishing) = gates::arm("publication");
            run("the publication", Some("publication"), Box::new(move || post_live(Msg::Part(contours()))));
            published.recv().unwrap_or_else(|_| panic!("round {round}: the publication starts"));
            // The estimate preview, stopped once it has the view's colours, before the plate's objects.
            let (looked, looking) = gates::arm("estimate look");
            run("the estimate preview", Some("estimate look"), Box::new(move || preview(taker)));
            looked.recv().unwrap_or_else(|_| panic!("round {round}: the estimate preview looks at what it shows"));
            // The edit returns while both are stopped, and so do the Print editor's calls.
            let (input, edit, calls) = (input.clone(), job.clone(), job.clone());
            run("the edit", None, Box::new(move || {
                set_input(&input, &edit, std::time::Instant::now());
            }));
            // #3620's property: the edit returns while both are stopped. If it waits on a lock the
            // estimate preview or the publisher holds (in #3620 the preview held the view and waited
            // for the live state, the publisher held the live state and waited for the view), this
            // never returns and the hang cut's stacks show "the edit" where it waits.
            match done.recv().expect("the test holds a sender") {
                ("the edit", true) => {}
                other => panic!("round {round}: {other:?} ended first: only the edit can, the others are stopped"),
            }
            {
                let _closed = ViewClosed::new();
                let print_calls = print_calls.clone();
                run("the Print editor's calls", None, Box::new(move || print_calls(&calls)));
                // A superseded or cancelled Print editor slice must not wait for the publisher (its
                // answer let the preview go, which took the live state the publisher held).
                match done.recv().expect("the test holds a sender") {
                    ("the Print editor's calls", true) => {}
                    other => panic!("round {round}: {other:?} ended before the Print editor's calls: the others are stopped"),
                }
            }
            run("the UI's calls", None, Box::new(ui_calls.clone()));
            // No call of the view or the UI may wait for the stopped publisher or estimate preview.
            match done.recv().expect("the test holds a sender") {
                ("the UI's calls", true) => {}
                other => panic!("round {round}: {other:?} ended before the UI's calls: the others are stopped"),
            }
            // What came out while they were stopped is not theirs.
            while observed.try_recv().is_ok() {}
            // Let on in either order (xorshift).
            order ^= order << 13;
            order ^= order >> 7;
            order ^= order << 17;
            let publication_first = order & 1 == 0;
            if publication_first {
                drop(publishing);
                drop(looking);
            } else {
                drop(looking);
                drop(publishing);
            }
            let mut ended = Vec::new();
            // Once let on, the publication and the estimate preview must not wait on each other.
            for _ in 0..2 {
                ended.push(done.recv().expect("the test holds a sender"));
            }
            assert!(ended.iter().all(|e| e.1), "round {round}: each finishes without a panic: {ended:?}");
            // The stopped publication came out, and the owner answered both slices after it.
            answered(&observed, true);
        }
    }

    /// A panic in the live state's owner loses the state, not the view: the slice fails with
    /// why, and the next input of the same plate is shown whole again with every layer (the
    /// engine sent every part anew), whether the owner panicked idle or with a slice running.
    #[test]
    fn a_panic_in_the_live_states_owner_fails_the_slice_and_the_next_input_shows_it_whole() {
        use crate::print::slice_bench::{plate, setup, SliceRuntime};
        // A block `mm` tall: its plate, its input, and a job for its edits.
        let block = |mm: u32| {
            let script = format!("use mod.model.*\nuse mod.fab.*\nlet block = mod.model.sdf({{bounds: [[-3mm, 0mm, -3mm], [3mm, {mm}mm, 3mm]] cell: 0.1mm field: fn(p) {{ return sdf_box(p - vec3(0, {}mm, 0), vec3(6mm, {mm}mm, 6mm)) }}}})\nobject(block)\n", mm as f64 / 2.0);
            let project = "use mod.fab.*\nscript(\"lost.cad.splash\")\nplace(\"lost\", object: \"block\", at: [80mm 165mm], name: \"Block\")\n";
            let ev = plate(&(project.into(), [("lost.cad.splash".into(), script)].into()));
            let setup = setup(&ev);
            let make: makepad_fab_slice::live::MakeInput = {
                let (ev, setup) = (ev.clone(), setup.clone());
                Arc::new(move || {
                    with_overlaps_of(input_for(plate_id(&ev), &setup, Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields)), &ev)
                })
            };
            let input = SliceInput { plate_id: plate_id(&ev), settings_id: setup.id_for(&ev.plate), parts: ev.plate.parts.len(), make };
            let job = PrintJob { gen: 0, head_envelope: crate::dirs::FabDirs::system().head_envelope, settings: fab::print::PrintSettings::default(), colours: vec![[0.8; 4]], model_colours: vec![[0.8; 4]], shared_tools: Vec::new(), machine: ev.machine.clone(), name: "lost".into(), objects: Arc::from(["block".to_string()]), check: None, fallback: None, catalog: None, tests: None, melts: Vec::new() };
            (input, job)
        };
        let (input, job) = block(2);
        let (taller, taller_job) = block(8);
        let mut runtime = SliceRuntime::new();
        let (tx, rx) = std::sync::mpsc::channel();
        *OBSERVE.lock().unwrap() = Some(tx);
        let live = LiveSlice::start();
        // The view takes the newest publication on every event, as a frame does, until `until`
        // says what it waited for came.
        let mut follow = |until: &mut dyn FnMut(&str, Option<&Arc<LiveResult>>) -> bool| loop {
            let (_, what, _, result) = runtime.recv(&rx);
            let _ = live.latest();
            if until(&what, result.as_ref()) {
                return;
            }
        };
        let whole = |follow: &mut dyn FnMut(&mut dyn FnMut(&str, Option<&Arc<LiveResult>>) -> bool), revision: u64, what_for: &str| {
            let mut whole = None;
            follow(&mut |what, result| {
                assert!(!what.starts_with("failed"), "{what_for}: the slice fails: {what}");
                whole = result.filter(|r| r.complete && r.revision == revision).cloned();
                whole.is_some()
            });
            let whole = whole.unwrap();
            assert_eq!(whole.layers_done, whole.layers_total, "{what_for}: the complete publication carries every layer");
            whole
        };
        let lost = |follow: &mut dyn FnMut(&mut dyn FnMut(&str, Option<&Arc<LiveResult>>) -> bool), what_for: &str| {
            follow(&mut |what, _| {
                let failed = what.starts_with("failed");
                assert!(!failed || what.contains("state was lost"), "{what_for}: the slice fails because the state was lost, not with {what}");
                failed
            });
        };
        let first = whole(&mut follow, set_input(&input, &job, std::time::Instant::now()), "the first slice");
        assert!(first.layers_total > 0, "the block has layers");
        // Idle: the owner panics with the slice whole.
        hub().owner.post(Msg::Panic);
        lost(&mut follow, "an idle owner's panic");
        let again = whole(&mut follow, set_input(&input, &job, std::time::Instant::now()), "the slice after an idle owner's panic");
        assert_eq!(again.layers_total, first.layers_total, "the same plate, the same layers after an idle owner's panic");
        // With another plate's slice running (the panic comes as its input does).
        set_input(&taller, &taller_job, std::time::Instant::now());
        hub().owner.post(Msg::Panic);
        lost(&mut follow, "a running owner's panic");
        let after = whole(&mut follow, set_input(&input, &job, std::time::Instant::now()), "the slice after a running owner's panic");
        assert_eq!(after.layers_total, first.layers_total, "the same plate, the same layers after a running owner's panic");
        *OBSERVE.lock().unwrap() = None;
        drop(live);
        cancel();
    }

    /// A reslice leaves each layer the beads it was last drawn with until its replacement
    /// arrives: the same beads, in their colours, not built again.
    #[test]
    fn a_layer_keeps_its_last_beads_until_its_replacement_arrives() {
        let machine = fab_plate::machine::Machine::dual_nozzle_350();
        let records = |x: f64| Arc::new(line(1, 0.2, x, 0.0, 1.0));
        let built = |slot: &mut Slot| {
            let mut built = 0;
            let shown = slot.rebuild_tiles(&machine, 0, &|_| 0, 1, &mut built);
            (built, shown.iter().filter(|t| t.ghost).count())
        };
        let mut slot = Slot { key: 1, regions: 1, total: 3, supports_done: true, ..Default::default() };
        (0..3).for_each(|i| { slot.layers.insert((i, 0), records(0.0)); });
        assert_eq!(built(&mut slot), (3, 0));
        // Another content starts: the whole part stays as it was drawn.
        slot.renew(2);
        assert_eq!(built(&mut slot), (0, 3));
        // Its first layer arrives: only that layer is built.
        (slot.regions, slot.total) = (1, 3);
        slot.layers.insert((1, 0), records(5.0));
        assert_eq!(built(&mut slot), (1, 2));
        // The next one starts before it draws anything: the layer drawn last stays, not the
        // complete content's older one.
        slot.renew(3);
        assert!(slot.shown(1).is_some_and(|s| s.key == 2));
        assert!(slot.shown(0).is_some_and(|s| s.key == 1));
        assert_eq!(built(&mut slot), (0, 3));
    }

    /// A drag that raises a part's layer count draws each revision's viewed layer above the
    /// last complete content's top: the next revision's slot shows it until it draws its own.
    #[test]
    fn a_superseded_revisions_layer_above_the_complete_content_stays_shown() {
        let mut slot = Slot { key: 1, regions: 1, total: 3, supports_done: true, ..Default::default() };
        (0..3).for_each(|i| layer(&mut slot, i));
        assert!(slot.complete());
        // Revision 2 (5 layers) draws its viewed layer 4, then revision 3 starts.
        slot.renew(2);
        (slot.regions, slot.total) = (1, 5);
        layer(&mut slot, 4);
        slot.renew(3);
        (slot.regions, slot.total) = (1, 5);
        assert!(slot.shown(4).is_some_and(|s| s.key == 2), "layer 4 is revision 2's ghost");
        assert!(slot.shown(1).is_some_and(|s| s.key == 1), "layer 1 is the complete content's ghost");
        assert!(slot.shown(3).is_none());
        // Revision 4 starts before revision 3 drew anything: revision 2's layer stays.
        slot.renew(4);
        assert_eq!(slot.shown_total(), 5);
        assert!(slot.shown(4).is_some_and(|s| s.key == 2));
        // Complete: no ghost is kept.
        (slot.regions, slot.total) = (1, 5);
        (0..5).for_each(|i| layer(&mut slot, i));
        slot.supports_done = true;
        slot.renew(5);
        assert!(slot.good.as_ref().is_some_and(|g| g.key == 4) && slot.newer.is_empty());
    }

    /// A layer never goes back to an older content's plan while a newer one's is kept. Two
    /// contents superseded in a row, each with its own viewed layer, both stay shown: with only
    /// the newest ghost kept, the second one superseded dropped the first one's layer and the
    /// complete content's older plan showed there again. A ghost keeps only the layers no newer
    /// ghost has.
    #[test]
    fn each_layer_shows_the_newest_superseded_plan_of_it() {
        let mut slot = Slot { key: 1, regions: 1, total: 5, supports_done: true, ..Default::default() };
        (0..5).for_each(|i| layer(&mut slot, i));
        // Revision 2 draws its viewed layer 3, revision 3 (the view moved) layer 1, then 4 starts.
        for (key, viewed) in [(2, 3), (3, 1)] {
            slot.renew(key);
            (slot.regions, slot.total) = (1, 5);
            layer(&mut slot, viewed);
        }
        slot.renew(4);
        assert!(slot.shown(3).is_some_and(|s| s.key == 2), "layer 3 is revision 2's, not the complete content's older plan");
        assert!(slot.shown(1).is_some_and(|s| s.key == 3));
        assert!(slot.shown(0).is_some_and(|s| s.key == 1));
        // Revision 4 draws layer 3 too, then 5 starts: revision 2's ghost holds no layer it shows.
        (slot.regions, slot.total) = (1, 5);
        layer(&mut slot, 3);
        slot.renew(5);
        assert!(slot.shown(3).is_some_and(|s| s.key == 4));
        assert_eq!(slot.newer.iter().map(|g| g.key).collect::<Vec<_>>(), [4, 3], "newest first, revision 2's gone");
        // Revision 3's content again (an undo): its layer is its plan, the others' stay.
        slot.renew(3);
        assert!(slot.shown(1).is_some_and(|s| std::ptr::eq(s, &slot)));
        assert!(slot.shown(3).is_some_and(|s| s.key == 4));
        assert!(slot.shown(2).is_some_and(|s| s.key == 1));
    }

    /// The plate's layer numbers come from each part's whole stack: a taller revision's layers
    /// arriving top-down (the viewed layer first) renumber none of the layers shown above them.
    #[test]
    fn a_layer_arriving_below_shown_ones_renumbers_none() {
        let records = |z: f64| Arc::new(line(1, z, 0.0, 0.0, 1.0));
        let mut slot = Slot { key: 1, regions: 1, total: 3, supports_done: true, ..Default::default() };
        (0..3).for_each(|i| { slot.layers.insert((i, 0), records(0.2 * (i + 1) as f64)); });
        slot.renew(2);
        slot.cut = Some(Arc::new((0..6).map(|i| (0.2 * (i + 1) as f64, 0.2, makepad_fab_slice::live::CutLayer::default())).collect()));
        let stack = |slot: &Slot| (0..slot.stack_len()).filter_map(|i| slot.stack_z(i)).map(|z| (z * 1000.0).round() as i64).collect::<Vec<_>>();
        let before = stack(&slot);
        assert_eq!(before, vec![200, 400, 600, 800, 1000, 1200]);
        // The top layer, then the one below it, arrive.
        (slot.regions, slot.total) = (1, 6);
        slot.layers.insert((5, 0), records(1.2));
        assert_eq!(stack(&slot), before);
        slot.layers.insert((4, 0), records(1.0));
        assert_eq!(stack(&slot), before);
    }

    /// Editing one part builds none of another's tiles: the plate numbers its layers by print z,
    /// so the edited part's new stack (taller here) renumbers none of the other's layers. A
    /// settled slice's beads taken in place of a layer's plan's keep the layer's identity: the
    /// next publication builds none of them and holds the slice's beads.
    #[test]
    fn editing_one_part_builds_none_of_anothers_tiles() {
        let machine = fab_plate::machine::Machine::dual_nozzle_350();
        let layers = |slot: &mut Slot, n: u32, x: f64| {
            (slot.regions, slot.total) = (1, n);
            (0..n).for_each(|i| { slot.layers.insert((i, 0), Arc::new(line(i, 0.2 * (i + 1) as f64, x, 0.0, 1.0))); });
        };
        let part = |key: u64, n: u32, x: f64| {
            let mut slot = Slot { key, supports_done: true, ..Default::default() };
            layers(&mut slot, n, x);
            slot
        };
        // The lattice (part 0) and the vase beside it.
        let mut l = LiveState { placement: vec![(1, Pt::default()), (2, Pt::default())], slots: vec![part(1, 6, 0.0), part(2, 4, 20.0)], ..Default::default() };
        // Each part's tiles as a publication builds them: the layers it built.
        let publish = |l: &mut LiveState| -> Vec<usize> {
            let zs = plate_zs(l);
            let plate_layer = |z: f32| zs.partition_point(|&q| q < (z * 1000.0).round() as i64) as u32;
            let blocks = l.slots.iter().map(|s| s.shown_total().div_ceil(TILE_BLOCK)).max().unwrap_or(0);
            l.slots.iter_mut().enumerate().map(|(part, slot)| {
                let mut built = 0;
                slot.rebuild_tiles(&machine, part, &plate_layer, blocks, &mut built);
                built
            }).collect()
        };
        let lattice = |l: &LiveState| l.slots[0].tiles.values().flat_map(|t| t.1.segments().iter().map(|s| s.id())).collect::<Vec<_>>();
        assert_eq!(publish(&mut l), vec![6, 4], "both parts' layers built");
        let before = lattice(&l);
        // The vase is edited: it shows as it was until its new layers come, taller.
        l.slots[1].renew(3);
        l.placement[1].0 = 3;
        assert_eq!(publish(&mut l), vec![0, 0], "the edit's start builds nothing");
        layers(&mut l.slots[1], 8, 30.0);
        assert_eq!(publish(&mut l), vec![0, 8], "the vase's new layers are built, none of the lattice's");
        assert_eq!(lattice(&l), before, "the lattice keeps its beads (and their GPU buffers)");
        // The settled slice's beads of the lattice's layers (plate layer i at 0.2 (i + 1) mm), in
        // place of their plans'.
        let slice: BTreeMap<(usize, u32), (Vec<InstanceSegment>, Arc<[PreviewBlock]>)> = l.slots[0].layer_tiles.iter()
            .map(|(&i, (_, _, beads, runs))| ((0, i), (vec![InstanceSegment::new(Arc::from(beads.data()))], runs.clone()))).collect();
        let layer_z: BTreeMap<u32, f32> = (0..8).map(|i| (i, 0.2 * (i + 1) as f32)).collect();
        let zs = plate_zs(&l);
        let plate_layer = |z: f32| zs.partition_point(|&q| q < (z * 1000.0).round() as i64) as u32;
        assert_eq!(l.slots[0].adopt(0, &plate_layer, &slice, &layer_z), 6, "every lattice layer takes the slice's beads");
        assert_eq!(publish(&mut l), vec![0, 0], "the slice's beads build nothing");
        let held: Vec<u64> = slice.values().flat_map(|(segments, _)| segments).map(InstanceSegment::id).collect();
        assert_eq!(lattice(&l), held, "the lattice's tiles hold the slice's beads, not a copy");
    }

    /// Every field of two records but their G-code line (a layer's own numbering).
    fn same_records(a: &[MoveRecord], b: &[MoveRecord]) -> bool {
        let key = |r: &MoveRecord| (r.t_start.to_bits(), r.t_end.to_bits(), r.kind, r.role, r.p0.map(f32::to_bits), r.p1.map(f32::to_bits), r.tool, r.nozzle, r.filament,
            (r.width.to_bits(), r.height.to_bits(), r.e.to_bits(), r.v_entry.to_bits(), r.v_cruise.to_bits(), r.v_exit.to_bits(), r.accel.to_bits(), r.f_cmd.to_bits()),
            (r.fan_part, r.fan_aux, r.fan_chamber, r.temps, r.t_bed, r.layer, r.z_layer.to_bits(), r.object, r.flags), (r.center.map(f32::to_bits), r.sweep.to_bits(), r.block, r.mode));
        a.len() == b.len() && a.iter().map(key).eq(b.iter().map(key))
    }

    /// The next of a seeded sequence, below `n`.
    fn xorshift(state: &Mutex<u64>, n: u64) -> u64 {
        let mut s = state.lock().unwrap();
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        *s % n
    }

    /// The wavy (lattice) cube at `size` and `period` mm, alone on the plate, as the app gives
    /// it to the engine.
    fn wavy_cube(size: f64, period: f64, x: f64) -> LiveInput {
        let project = format!("use mod.fab.*\nscript(\"lattice_cube.cad.splash\", params: {{lattice_size: {size}mm lattice_period: {period}mm}})\nplace(\"lattice_cube\", object: \"lattice\", at: [{x}mm 165mm], name: \"Lattice cube\")\n");
        let scripts = [("lattice_cube.cad.splash".to_string(), include_str!("../resources/lattice_cube.cad.splash").to_string())].into();
        let ev = crate::print::slice_bench::plate(&(project, scripts));
        input_for(plate_id(&ev), &crate::print::slice_bench::setup(&ev), Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields))
    }

    /// A shown plan, the same while its paths keep their identity.
    #[derive(Clone)]
    struct Plan(Arc<LivePaths>);
    impl PartialEq for Plan {
        fn eq(&self, o: &Self) -> bool {
            let id = |p: &LivePaths| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                p.identity(&mut h);
                h.finish()
            };
            id(&self.0) == id(&o.0)
        }
    }

    /// A layer's shown plan: its content key, the paths of each region (by identity) and the
    /// revision and pass that planned them.
    type Shown = (u64, Vec<Plan>, Vec<(u64, &'static str)>);

    /// Per layer, each plan it showed in turn, with the newest revision whose input had that
    /// content when it showed.
    type Seen = Vec<Vec<(Shown, Option<u64>)>>;

    /// The inputs as the guard reads them off the stream: the revision whose driver sends now
    /// (its `Started` comes first), and per content key the newest revision whose driver sent it.
    #[derive(Default)]
    struct Fed {
        driver: u64,
        of: BTreeMap<u64, u64>,
    }

    /// What the live state shows of part 0, layer by layer.
    fn shown_now(l: &LiveState) -> Vec<Option<Shown>> {
        let Some(slot) = l.slots.first() else { return Vec::new() };
        (0..slot.shown_total()).map(|i| slot.shown(i).map(|s| {
            let plans = (0..s.regions).filter_map(|r| s.layers.get(&(i, r))).map(|r| Plan(r.clone())).collect();
            (s.key, plans, (0..s.regions).filter_map(|r| s.by.get(&(i, r))).map(|b| (b.revision, b.pass)).collect())
        })).collect()
    }

    /// Where two plans of a layer first differ.
    fn first_difference(a: &[MoveRecord], b: &[MoveRecord]) -> String {
        match (0..a.len().max(b.len())).find(|&k| a.get(k) != b.get(k)) {
            None => "the same records".into(),
            Some(k) => format!("{} vs {} records, first difference at {k}: {:?} | {:?}", a.len(), b.len(), a.get(k), b.get(k)),
        }
    }

    /// An event on the live state, and on `seen` each layer whose shown plan it changed. A
    /// content is its driver's revision's from the first event that sends it: a part takes a
    /// content at its cut, which comes before the revision's contours (read at the contours, a
    /// content back from an older input looked as old as that input for one event).
    fn apply_seen(l: &mut LiveState, e: LiveEvent, fed: &mut Fed, seen: &mut Seen) {
        match &e {
            LiveEvent::Started { revision, .. } => fed.driver = *revision,
            LiveEvent::PartCut { key, .. } | LiveEvent::PartRegions { key, .. } | LiveEvent::PartLayers { key, .. } => {
                fed.of.insert(*key, fed.driver);
            }
            LiveEvent::Contours { parts, .. } => {
                for (key, _) in parts {
                    fed.of.insert(*key, fed.driver);
                }
            }
            LiveEvent::Failed { error, .. } => panic!("the live slice failed: {error}"),
            _ => {}
        }
        if apply(l, e) {
            for (i, now) in shown_now(l).into_iter().enumerate() {
                if seen.len() <= i { seen.resize(i + 1, Vec::new()); }
                if let Some(now) = now.filter(|n| seen[i].last().map(|s| &s.0) != Some(n)) {
                    let content = fed.of.get(&now.0).copied();
                    seen[i].push((now, content));
                }
            }
        }
    }

    /// Applies events until `revision`'s Toolpaths (the engine's own supervision ends a hang,
    /// not a clock here): the live state, and per layer how its shown plan went after each
    /// event. Returns where each layer's list stood as `revision`'s driver started: every
    /// older input's events applied, none of its own.
    fn run_until(l: &mut LiveState, rx: &std::sync::mpsc::Receiver<LiveEvent>, revision: u64, fed: &mut Fed, seen: &mut Seen) -> Vec<usize> {
        let mut started = None;
        loop {
            let e = rx.recv().expect("the engine sends until it settles");
            if matches!(&e, LiveEvent::Started { revision: r, .. } if *r == revision) {
                started = Some(seen.iter().map(|s| s.len().saturating_sub(1)).collect());
            }
            let done = matches!(&e, LiveEvent::Toolpaths { revision: r, .. } if *r == revision);
            apply_seen(l, e, fed, seen);
            if done { return started.expect("a revision's driver starts before its toolpaths"); }
        }
    }

    /// The end-state parity guard (every change to what the live slice plans or shows passes it
    /// first). Seeded edit runs on the wavy cube: size and period steps (other layer counts,
    /// the same bounds), focus moves, releases, inputs that cancel plans mid-way and land on a
    /// protected viewed layer, 1 to 16 planning threads.
    /// Once the last input settles, every layer shows that content's own plan, record for
    /// record a fresh slice's of the same input; a layer, once it shows that content's plan,
    /// never changes again (each layer appears once, as its real plan); and no content's layer
    /// is planned twice with different geometry.
    /// A field part that only moves keeps its content key, so the engine reuses its cut and
    /// plan: the plate offset taken back off its plate map and box rounded to the position's
    /// float grid, which changes at each power of two (32, 64, 128 mm), and a move across one
    /// re-sliced the whole part.
    #[test]
    fn a_moved_field_part_keeps_its_content_key() {
        let content = |x: f64| {
            let input = wavy_cube(10.3, 5.0, x);
            let frame = &input.frames.as_ref().expect("part frames")[0];
            (frame.field.as_ref().expect("a field part").content, frame.offset)
        };
        let (key, at) = content(80.0);
        for x in [30.3, 50.7, 97.15, 133.7, 200.1] {
            let (k, offset) = content(x);
            assert_ne!(offset, at, "the part moved");
            assert_eq!(k, key, "the move to X {x} mm changed the part's content key");
        }
    }

    #[test]
    fn wavy_cube_edits_settle_to_a_fresh_plan() {
        let variants = [(10.0, 5.0), (11.0, 5.0), (10.0, 4.0), (11.5, 4.5)];
        let inputs: Vec<LiveInput> = variants.iter().map(|&(s, p)| wavy_cube(s, p, 80.0)).collect();
        // The reference: each input sliced once from scratch.
        let fresh: Vec<LiveState> = inputs.iter().map(|input| {
            let (e, rx) = cpu_engine();
            let revision = e.set_input_with(input.plate_id, input.settings_id, 1, { let i = input.clone(); Arc::new(move || i.clone()) });
            let mut l = LiveState::default();
            run_until(&mut l, &rx, revision, &mut Fed::default(), &mut Vec::new());
            l
        }).collect();
        // Never a pass on nothing: each fresh slice is the whole cube, every layer of it spanning
        // about the cube's side (its frame runs along the cube's edges).
        for (l, &(size, _)) in fresh.iter().zip(&variants) {
            let slot = &l.slots[0];
            assert!(slot.total >= 40, "the {size} mm cube sliced into {} layers", slot.total);
            for i in 0..slot.total {
                let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
                for r in (0..slot.regions).filter_map(|r| slot.layers.get(&(i, r))).flat_map(|r| r.records()).filter(|r| r.kind == MoveKind::Extrude) {
                    for p in [r.p0, r.p1] {
                        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
                    }
                }
                let side = 0.8 * size as f32;
                assert!(hi[0] - lo[0] >= side && hi[1] - lo[1] >= side, "the {size} mm cube's layer {i} extrudes only over {lo:?}..{hi:?}");
            }
        }
        // The seeds' thread counts are the process's: the tests after this one get back the count
        // it found.
        let threads = makepad_fab_toolpath::par::threads();
        for seed in 1..=4u64 {
            makepad_fab_toolpath::par::set_threads([16, 4, 16, 2][seed as usize - 1]);
            let rnd = Arc::new(Mutex::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1));
            let (e, rx) = cpu_engine();
            let roll = |n: u64| xorshift(&rnd, n);
            let (mut l, mut fed, mut seen) = (LiveState::default(), Fed::default(), Vec::new());
            let mut current = 0;
            for _ in 0..4 + roll(6) {
                match roll(4) {
                    0 | 1 => {
                        current = roll(inputs.len() as u64) as usize;
                        let i = inputs[current].clone();
                        e.set_input_with(i.plate_id, i.settings_id, 1, Arc::new(move || i.clone()));
                    }
                    2 => e.set_focus_z(Some(roll(100) as f64 * 0.1)),
                    _ => e.release(),
                }
                // Mostly short: the next input lands on the viewed layer or mid-window.
                let wait = std::time::Instant::now() + std::time::Duration::from_millis([0, 5, 30, 120][roll(4) as usize]);
                while let Some(left) = wait.checked_duration_since(std::time::Instant::now()) {
                    let Ok(ev) = rx.recv_timeout(left) else { break };
                    apply_seen(&mut l, ev, &mut fed, &mut seen);
                }
            }
            // What each layer showed as the last input's driver started: the older inputs still
            // on their way when it came (an edited part's viewed layer) are drawn before it.
            let last = inputs[current].clone();
            let revision = e.set_input_with(last.plate_id, last.settings_id, 1, Arc::new(move || last.clone()));
            let mark = run_until(&mut l, &rx, revision, &mut fed, &mut seen);
            let (slot, want) = (&l.slots[0], &fresh[current].slots[0]);
            let ctx = format!("seed {seed}, variant {:?}", variants[current]);
            assert_eq!(slot.key, want.key, "{ctx}: the slot holds the last input's content");
            assert!(slot.complete() && slot.good.is_none() && slot.newer.is_empty(), "{ctx}: complete, no ghost left");
            assert_eq!((slot.total, slot.regions, slot.shown_total()), (want.total, want.regions, want.shown_total()), "{ctx}: the fresh slice's layers");
            for i in 0..slot.shown_total() {
                assert!(slot.shown(i).is_some_and(|s| std::ptr::eq(s, slot)), "{ctx}: layer {i} shows the content's own plan");
                for r in 0..slot.regions {
                    let (a, b) = (slot.layers[&(i, r)].records(), want.layers[&(i, r)].records());
                    assert!(same_records(&a, &b), "{ctx}: layer {i} region {r} differs from a fresh slice: {} | fresh {}", plan_summary(&a), plan_summary(&b));
                }
                assert_eq!(slot.supports.get(&i).map(|s| s.records().len()), want.supports.get(&i).map(|s| s.records().len()), "{ctx}: layer {i}'s supports");
            }
            for (i, shown) in seen.iter().enumerate() {
                // Through every edit, a layer never goes back to an older input's content: each
                // plan it shows is of an input at least as new as the last one's.
                let fed: Vec<Option<u64>> = shown.iter().map(|s| s.1).collect();
                let planned: Vec<&Vec<(u64, &str)>> = shown.iter().map(|s| &s.0 .2).collect();
                assert!(fed.windows(2).all(|w| w[0] <= w[1]), "{ctx}: layer {i} went back to an older input's content: inputs {fed:?}, planned by {planned:?}");
                // Once the last content shows a layer, it shows that plan for good.
                let shown = &shown[mark.get(i).copied().unwrap_or(0)..];
                let from = shown.iter().position(|s| s.0 .0 == slot.key).unwrap_or(shown.len());
                assert!(shown[from..].iter().all(|s| s.0 .0 == slot.key), "{ctx}: layer {i} went back to an older content after the last one showed it: inputs {fed:?}, planned by {planned:?}");
                let changes = shown.len().saturating_sub(from + 1);
                let how: Vec<String> = shown[from..].windows(2).flat_map(|w| w[0].0 .1.iter().zip(&w[1].0 .1).map(|(a, b)| first_difference(&a.0.records(), &b.0.records()))).collect();
                assert!(changes == 0, "{ctx}: layer {i} changed {changes} times after the last content showed it (planned by {:?}, last revision {revision}): {how:?}", shown[from..].iter().map(|s| &s.0 .2).collect::<Vec<_>>());
            }
            drop(e);
        }
        makepad_fab_toolpath::par::set_threads(threads);
        let keys: Vec<u64> = fresh.iter().map(|l| l.slots[0].key).collect();
        let replans: Vec<String> = REPLANS.lock().iter().filter(|r| keys.contains(&r.key))
            .map(|r| format!("layer {} {} r{} -> {} r{}", r.layer, r.before.1, r.before.0, r.after.1, r.after.0)).collect();
        assert!(replans.is_empty(), "a content's layer planned twice with different geometry: {replans:?}");
    }

    /// A tall part painted by its features as a script fills them: a stem with a bead part way
    /// up and a foot, the bead and the foot in a second colour (a tool of its own).
    fn beaded_stem(bead: f64) -> LiveInput {
        beaded_stem_filled(bead, "m.fill(foot, second)\nm.fill(bead, second)\n")
    }

    /// [`beaded_stem`] with fills `fills`, and a ring solid round the stem's upper part that
    /// is no feature of it.
    fn beaded_stem_filled(bead: f64, fills: &str) -> LiveInput {
        let script = format!("{}let foot = m.cylinder({{radius: 8mm height: 3mm at: [0, 1.5mm, 0]}})\nlet stem = m.cylinder({{radius: 3mm height: 60mm at: [0, 30mm, 0]}})\nlet bead = m.sphere({{radius: {bead}mm at: [0, 30mm, 0]}})\nlet ring = m.cylinder({{radius: 4mm height: 4mm at: [0, 50mm, 0]}})\nlet body = m.blend([foot stem bead], 1mm)\nlet second = Material{{albedo: [0.9 0.75 0.05] name: \"Second\"}}\n{fills}object(body)\n", fab_model::program::EMPTY);
        let project = "use mod.fab.*\nscript(\"t.cad.splash\")\nplace(\"t\", object: \"body\", at: [150mm 150mm], name: \"Part\")\n".to_string();
        let ev = crate::print::slice_bench::plate(&(project, [("t.cad.splash".to_string(), script)].into()));
        input_for(plate_id(&ev), &crate::print::slice_bench::setup(&ev), Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields))
    }

    /// Slices `was` then `now` and checks the edit kept over a third of the part's layers and
    /// settled to a fresh slice of `now`, layer for layer and region for region.
    fn keeps_a_third_and_settles_fresh(was: &LiveInput, now: &LiveInput) {
        let slice = |inputs: &[&LiveInput]| {
            let (e, rx) = cpu_engine();
            let mut l = LiveState::default();
            for input in inputs {
                let i = (*input).clone();
                let revision = e.set_input_with(i.plate_id, i.settings_id, 1, Arc::new(move || i.clone()));
                run_until(&mut l, &rx, revision, &mut Fed::default(), &mut Vec::new());
            }
            (l, e.part_kept().swap_remove(0))
        };
        let (fresh, _) = slice(&[now]);
        let (l, (kept, none)) = slice(&[was, now]);
        let (slot, want) = (&l.slots[0], &fresh.slots[0]);
        assert!(want.regions > 1, "the fills print in a tool of their own: {} regions", want.regions);
        assert!(none.is_empty() && kept * 3 > u64::from(want.total), "the edit kept {kept} of {} layers{}", want.total, if none.is_empty() { String::new() } else { format!(" (none: {none})") });
        assert_eq!((slot.key, slot.total, slot.regions), (want.key, want.total, want.regions), "the fresh slice's content and layers");
        let plan = |s: &Slot, i: u32, r: u32| s.layers.get(&(i, r)).map(|p| p.records()).unwrap_or_default();
        for i in 0..slot.total {
            for r in 0..slot.regions {
                let (a, b) = (plan(slot, i, r), plan(want, i, r));
                assert!(same_records(&a, &b), "layer {i} region {r} differs from a fresh slice: {} | fresh {}", plan_summary(&a), plan_summary(&b));
            }
        }
    }

    /// A geometry edit of a part painted by its features plans again only the layers the edit
    /// reaches, in its field and in its paint: a bead grown on a stem keeps the plans of the
    /// layers well below and above it, and the slice settles to the fresh one's.
    #[test]
    fn a_feature_painted_parts_geometry_edit_keeps_the_layers_it_leaves() {
        keeps_a_third_and_settles_fresh(&beaded_stem(4.0), &beaded_stem(4.5));
    }

    /// A fill added between a part's others plans again only the layers its box reaches: a ring
    /// filled round a stem's upper part keeps the plans of the layers below it, and the slice
    /// settles to the fresh one's.
    #[test]
    fn a_fill_added_between_others_keeps_the_layers_it_leaves() {
        let was = beaded_stem_filled(4.0, "m.fill(foot, second)\nm.fill(bead, second)\n");
        let now = beaded_stem_filled(4.0, "m.fill(foot, second)\nm.fill(ring, second)\nm.fill(bead, second)\n");
        keeps_a_third_and_settles_fresh(&was, &now);
    }

    /// A small field part with two print colours in its project.
    fn paintable_part() -> fab_ai::Session {
        let script = format!("{}let body = m.blend([m.cylinder({{radius: 8mm height: 12mm at: [0, 6mm, 0]}}) m.cylinder({{radius: 3mm height: 12mm at: [0, 6mm, 0]}})], 1mm)\nobject(body)\n", fab_model::program::EMPTY);
        let project = "use mod.fab.*\ncolor(\"Blue\", rgb: #x1a4fd8)\ncolor(\"Yellow\", rgb: #xe6c00d)\nscript(\"t.cad.splash\")\nplace(\"t\", object: \"body\", at: [150mm 150mm], name: \"Part\", color: \"Blue\")\n";
        let mut session = fab_ai::Session::new(fab_plate::machine::Machine::dual_nozzle_350(), std::env::temp_dir(), fab_model::Modelling::Exact);
        session.model = fab_model::FabModel::load("t", project, [("t.cad.splash".to_string(), script)].into()).expect("loads");
        session.path = None;
        session.rebuild().expect("builds");
        assert!(session.last.as_ref().unwrap().fields[0].is_some(), "a field part");
        session
    }

    /// One real stroke of the second colour around the part's +X side, at model height `y`.
    fn stroke_across(session: &mut fab_ai::Session, y: f64) -> Arc<Evaluated> {
        let ev = session.last.clone().unwrap();
        let frame = ev.model_to_plate[0];
        let to = |m: [f64; 3]| -> [f64; 3] { std::array::from_fn(|i| (0..3).map(|j| frame[i][j] * m[j]).sum::<f64>() + frame[i][3]) };
        let points = (0..20).map(|k| { let a = -0.5 + k as f64 * 0.05; to([8.0 * a.cos(), y, 8.0 * a.sin()]) }).collect();
        let action = fab::api::PartAction::PaintStroke { object: "t/body".into(), rgb: [0.9, 0.75, 0.05], color: Some("Yellow".into()), erase: false, radius: 1.5, points, target: fab::api::PaintTarget::Color };
        let batch = crate::paint_edit::edits(session.compiled.as_ref().unwrap(), &ev, &action, Some(&frame)).unwrap();
        let reply = session.commit("paint", batch);
        assert!(reply.ok, "{}", reply.text);
        session.last.clone().unwrap()
    }

    /// A slice goes by the plate's id: a stroke of a colour already on the part changes no script
    /// and no placement, yet what prints; so does the tool a colour is mapped to, which lands on
    /// the same sources. Undoing the stroke, or evaluating the same sources again, is the same input.
    #[test]
    fn a_strokes_paint_and_its_tools_are_part_of_the_plates_identity() {
        let mut session = paintable_part();
        let before = plate_id(&stroke_across(&mut session, 4.0));
        let after = plate_id(&stroke_across(&mut session, 8.0));
        assert_ne!(before, after, "a second stroke of the same colour");
        assert_eq!(plate_id(&session.rebuild().unwrap()), after, "the same sources again");
        let mut mapped = (**session.last.as_ref().unwrap()).clone();
        mapped.set_mapped(Arc::new(fab_model::eval::Mapped { inks: Default::default(), tools: [("Blue".to_string(), (2, 0)), ("Yellow".to_string(), (1, 1))].into() }));
        assert_ne!(plate_id(&mapped), after, "the colours mapped to other tools");
        assert!(session.undo_redo(fab_model::HistoryAction::Undo).ok);
        assert_eq!(plate_id(session.last.as_ref().unwrap()), before, "the stroke undone");
    }

    /// Strokes landing on one another, each cutting the last one's slice short anywhere: the view
    /// ends on the newest paint, record for record a fresh slice's, nothing of an older stroke
    /// left in any layer, and each layer's outer beads sit on the paint at the layer's own height.
    #[test]
    fn strokes_landing_mid_slice_leave_nothing_of_the_older_ones() {
        let mut session = paintable_part();
        let evs: Vec<Arc<Evaluated>> = [3.0, 5.0, 7.0, 9.0].map(|y| stroke_across(&mut session, y)).into();
        let setup = crate::print::slice_bench::setup(&evs[0]);
        let inputs: Vec<LiveInput> = evs.iter().map(|ev| input_for(plate_id(ev), &setup, Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields))).collect();
        let send = |e: &LiveEngine, i: &LiveInput| { let i = i.clone(); e.set_input_with(i.plate_id, i.settings_id, 1, Arc::new(move || i.clone())) };
        let last = inputs.last().unwrap();
        let fresh = {
            let (e, rx) = cpu_engine();
            let revision = send(&e, last);
            let mut l = LiveState::default();
            run_until(&mut l, &rx, revision, &mut Fed::default(), &mut Vec::new());
            l
        };
        let want = &fresh.slots[0];
        for cut_after in [0, 3, 12] {
            let (e, rx) = cpu_engine();
            let (mut l, mut fed, mut seen) = (LiveState::default(), Fed::default(), Vec::new());
            let revision = send(&e, &inputs[0]);
            run_until(&mut l, &rx, revision, &mut fed, &mut seen);
            for input in &inputs[1..3] {
                send(&e, input);
                let wait = std::time::Instant::now() + std::time::Duration::from_millis(cut_after);
                while let Some(ev) = wait.checked_duration_since(std::time::Instant::now()).and_then(|left| rx.recv_timeout(left).ok()) {
                    apply(&mut l, ev);
                }
            }
            let revision = send(&e, last);
            run_until(&mut l, &rx, revision, &mut fed, &mut seen);
            let slot = &l.slots[0];
            assert_eq!(slot.key, want.key, "the newest paint's content");
            assert!(slot.complete() && slot.good.is_none() && slot.newer.is_empty(), "complete, no ghost left");
            assert_eq!((slot.total, slot.regions), (want.total, want.regions));
            for ((at, a), (_, b)) in slot.layers.iter().zip(&want.layers) {
                let (a, b) = (a.records(), b.records());
                assert!(same_records(&a, &b), "layer {at:?} differs from a fresh slice: {} | fresh {}", plan_summary(&a), plan_summary(&b));
            }
        }
        // The beads against the paint itself, at the part's place on the plate.
        let part = &last.plate.parts[0];
        let sp = part.paint.as_ref().expect("painted");
        let states = sp.states(part.filament);
        let at = fresh.placement[0].1;
        let (dx, dy) = (at.x_mm(), at.y_mm());
        let (mut off, mut painted) = (0.0f64, 0.0f64);
        for (&(layer, _), paths) in want.layers.iter().filter(|((layer, _), _)| *layer > 0) {
            let records = paths.records();
            let printed: std::collections::HashSet<u8> = want.layers.iter().filter(|((l, _), _)| *l == layer).flat_map(|(_, r)| r.records().into_iter().filter(|m| m.kind == MoveKind::Extrude).map(|m| m.filament)).collect();
            let mut stretch = 0.0f64;
            for m in records.iter() {
                if m.kind != MoveKind::Extrude || m.role != makepad_fab_toolpath::Role::OuterWall {
                    off = off.max(std::mem::take(&mut stretch));
                    continue;
                }
                painted += (m.filament as u32 != part.filament) as u8 as f64;
                let r = ((m.p0[0] - m.center[0]).powi(2) + (m.p0[1] - m.center[1]).powi(2)).sqrt() as f64;
                let arc = m.flags & makepad_fab_gcode::record::flags::ARC != 0;
                let a0 = ((m.p0[1] - m.center[1]) as f64).atan2((m.p0[0] - m.center[0]) as f64);
                let len = if arc { m.sweep.abs() as f64 * r } else { ((m.p1[0] - m.p0[0]) as f64).hypot((m.p1[1] - m.p0[1]) as f64) };
                let steps = (len / 0.02).ceil().max(1.0) as usize;
                for i in 0..steps {
                    let t = (i as f64 + 0.5) / steps as f64;
                    let (x, y) = if arc {
                        let a = a0 + m.sweep as f64 * t;
                        (m.center[0] as f64 + r * a.cos(), m.center[1] as f64 + r * a.sin())
                    } else {
                        (m.p0[0] as f64 + (m.p1[0] - m.p0[0]) as f64 * t, m.p0[1] as f64 + (m.p1[1] - m.p0[1]) as f64 * t)
                    };
                    let st = states.get((sp.sample_at)([x + dx, y + dy, (m.z_layer - m.height / 2.0) as f64]).slot as usize).copied().unwrap_or(0);
                    let paint = if st == 0 { part.filament as u8 } else { st as u8 };
                    if paint != m.filament && printed.contains(&paint) {
                        stretch += len / steps as f64;
                    } else {
                        off = off.max(std::mem::take(&mut stretch));
                    }
                }
            }
            off = off.max(stretch);
        }
        assert!(painted > 0.0, "the strokes print in their colour");
        assert!(off <= 0.42, "an outer bead's colour {off:.2} mm off the paint");
    }

    /// A slice settles with no frame painted: its continuations go on without Draw or NextFrame
    /// events, and a second slice of the same input plans the same records.
    #[test]
    fn a_slice_settles_without_paint_events() {
        use crate::print::slice_bench::SliceRuntime;
        let script = "use mod.model.*\nuse mod.fab.*\nlet block = mod.model.sdf({bounds: [[-3mm, 0mm, -3mm], [3mm, 0.6mm, 3mm]] cell: 0.1mm field: fn(p) { return sdf_box(p - vec3(0, 0.3mm, 0), vec3(6mm, 0.6mm, 6mm)) }})\nobject(block)\n";
        let project = "use mod.fab.*\nscript(\"no_paint.cad.splash\")\nplace(\"no_paint\", object: \"block\", at: [80mm 165mm], name: \"Block\")\n";
        let ev = crate::print::slice_bench::plate(&(project.into(), [("no_paint.cad.splash".into(), script.into())].into()));
        let input = input_for(plate_id(&ev), &crate::print::slice_bench::setup(&ev), Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields));
        let mut runtime = SliceRuntime::new();
        runtime.withhold_paint();
        let mut plans = Vec::new();
        for _ in 0..2 {
            let (engine, rx) = runtime.engine();
            let i = input.clone();
            let revision = engine.set_input_with(i.plate_id, i.settings_id, 1, Arc::new(move || i.clone()));
            let mut live = LiveState::default();
            loop {
                let event = runtime.recv(&rx);
                if let LiveEvent::Failed { error, .. } = &event { panic!("no-paint slice failed: {error}"); }
                let done = matches!(&event, LiveEvent::Toolpaths { revision: r, .. } if *r == revision);
                apply(&mut live, event);
                if done { break; }
            }
            plans.push(live);
        }
        assert_eq!(runtime.frame_events(), 0, "no Draw or NextFrame event during either complete slice");
        let (got, fresh) = (&plans[0].slots[0], &plans[1].slots[0]);
        assert!(got.complete() && fresh.complete() && fresh.total > 0);
        assert_eq!((got.total, got.regions), (fresh.total, fresh.regions));
        for (key, b) in &fresh.layers {
            let (a, b) = (got.layers[key].records(), b.records());
            assert!(same_records(&a, &b), "no-paint layer {key:?}: {}", first_difference(&a, &b));
        }
    }

    /// Parts scaled by axis (`scale: [1, 0.5, 2]` in their `place()`, along the printer's X, Y
    /// and Z): a box, a ball, and the box turned 30° on the bed, all field parts. Each one's
    /// proven extent is its stretched box; the slicer's field cuts its middle to the stretched
    /// outline (a 20 x 10 mm rectangle, turned for the third, and a 20 x 10 mm ellipse for the
    /// ball); the slice prints each one 40 mm tall and within that outline. The ball's field on
    /// the plate stays a lower bound on the distance to its ellipsoid.
    #[test]
    fn parts_scaled_by_axis_slice_to_their_stretched_outlines() {
        let script = |body: &str| format!("{}let part = {body}\nobject(part)\n", fab_model::program::EMPTY);
        // field parts (a plain box would be a mesh): a 20 mm cube and a 10 mm ball on the bed
        let cube = "m.sdf({bounds: [[-10mm, 0mm, -10mm], [10mm, 20mm, 10mm]] cell: 0.1mm field: fn(p) { return sdf_box(p - vec3(0, 10mm, 0), vec3(20mm, 20mm, 20mm)) }})";
        let ball = "m.sdf({bounds: [[-10mm, 0mm, -10mm], [10mm, 20mm, 10mm]] cell: 0.1mm field: fn(p) { return sdf_sphere(p - vec3(0, 10mm, 0), 10mm) }})";
        let scripts: BTreeMap<String, String> = [("block", cube), ("ball", ball), ("turned", cube)]
            .into_iter()
            .map(|(name, body)| (format!("{name}.cad.splash"), script(body)))
            .collect();
        let project = "use mod.fab.*\nscript(\"block.cad.splash\")\nscript(\"ball.cad.splash\")\nscript(\"turned.cad.splash\")\nplace(\"block\", object: \"part\", at: [100mm 120mm], scale: [1, 0.5, 2])\nplace(\"ball\", object: \"part\", at: [160mm 120mm], scale: [1, 0.5, 2])\nplace(\"turned\", object: \"part\", at: [220mm 120mm], rotate: 30°, scale: [1, 0.5, 2])\n";
        let ev = crate::print::slice_bench::plate(&(project.into(), scripts));
        assert_eq!(ev.plate.parts.len(), 3);
        let (c30, s30) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        // per part: its box's size, and how far a point (off its middle) is past its outline
        // there, in mm (negative inside)
        let rect = |u: f64, v: f64| (u.abs() - 10.0).max(v.abs() - 5.0);
        let past: [&dyn Fn(f64, f64) -> f64; 3] = [
            &|x, y| rect(x, y),
            // the ellipse's own measure, near enough its distance for points by it
            &|x, y| ((x / 10.0).powi(2) + (y / 5.0).powi(2)).sqrt() * 5.0 - 5.0,
            &|x, y| rect(x * c30 + y * s30, -x * s30 + y * c30),
        ];
        let size = [[20.0, 10.0, 40.0], [20.0, 10.0, 40.0], [20.0 * c30 + 10.0 * s30, 20.0 * s30 + 10.0 * c30, 40.0]];
        let area = [200.0, std::f64::consts::PI * 50.0, 200.0];
        let setup = crate::print::slice_bench::setup(&ev).job_setup(&ev.plate, &ev.machine).expect("a job");
        let mut frames = Vec::new();
        let mut middles = Vec::new();
        for (i, name) in ["block", "ball", "turned"].into_iter().enumerate() {
            let pf = ev.fields[i].as_ref().unwrap_or_else(|| panic!("{name}: a field part"));
            assert!(pf.stretched.is_some(), "{name}: its placement stretches it");
            let b = pf.bounds.unwrap_or_else(|| panic!("{name}: its extent proven"));
            for k in 0..3 {
                let got = b.max[k] - b.min[k];
                assert!(got >= size[i][k] - 1e-6 && got <= size[i][k] + 2.0 * fab_model::eval::EXTENT_TOL + 1e-6, "{name}: its extent along axis {k} is {got}, its stretched box's {}", size[i][k]);
            }
            let mid: [f64; 3] = std::array::from_fn(|k| (b.min[k] + b.max[k]) * 0.5);
            let field = slicer_field(pf).unwrap_or_else(|| panic!("{name}: the slicer's field"));
            let cut = field.source().expect("a contour source").contours(&[mid[2]]).pop().unwrap();
            assert_eq!(cut.len(), 1, "{name}: one outline at its middle");
            let a = cut[0].area_mm2();
            assert!((a - area[i]).abs() < 0.5, "{name}: its middle's area {a} mm², want {}", area[i]);
            let offs: Vec<(f64, f64, f64)> = cut[0].contour.pts.iter().map(|q| {
                let (x, y) = (makepad_fab_slicer::geom::unscaled(q.x) - mid[0], makepad_fab_slicer::geom::unscaled(q.y) - mid[1]);
                (x, y, past[i](x, y))
            }).collect();
            let (inner, outer) = offs.iter().fold((0.0f64, 0.0f64), |(lo, hi), o| (lo.min(o.2), hi.max(o.2)));
            println!("[nu-scale] {name}: middle area {a:.2} mm², outline {inner:.3} to {outer:.3} mm off the stretched one, extent {:?}", std::array::from_fn::<f64, 3, _>(|k| b.max[k] - b.min[k]));
            for (x, y, d) in offs {
                assert!(d.abs() < 0.03, "{name}: its outline's point ({x:.3}, {y:.3}) off its middle is {d:.3} mm off the stretched outline");
            }
            middles.push(std::array::from_fn::<f64, 3, _>(|k| mid[k] + ev.frames[i].offset[k]));
            frames.push(Frame { local: ev.frames[i].local.clone(), offset: ev.frames[i].offset, field: Some(field) });
        }
        // the ball's field on the plate: zero on its ellipsoid (semi-axes 10, 5 and 20 mm), its
        // smallest semi-axis deep at its middle, and never past the distance to the ellipsoid
        let f = ev.fields[1].as_ref().unwrap().on_plate().expect("a field on the plate");
        let c = middles[1];
        let on = |u: f64, v: f64| [c[0] + 10.0 * v.sin() * u.cos(), c[1] + 5.0 * v.sin() * u.sin(), c[2] + 20.0 * v.cos()];
        let n = 120;
        let surface: Vec<[f64; 3]> = (0..n).flat_map(|i| (0..=n).map(move |j| (i, j))).map(|(i, j)| on(i as f64 * std::f64::consts::TAU / n as f64, j as f64 * std::f64::consts::PI / n as f64)).collect();
        for p in surface.iter().step_by(61) {
            assert!(f(p[0], p[1], p[2]).abs() < 1e-6, "the ball's field at its surface {p:?}: {}", f(p[0], p[1], p[2]));
        }
        assert!((f(c[0], c[1], c[2]) + 5.0).abs() < 1e-6, "the ball's field at its middle: {}", f(c[0], c[1], c[2]));
        for i in 0..9 {
            for j in 0..9 {
                for k in 0..9 {
                    let p = [c[0] - 16.0 + 4.0 * i as f64, c[1] - 12.0 + 3.0 * j as f64, c[2] - 28.0 + 7.0 * k as f64];
                    let v = f(p[0], p[1], p[2]);
                    let near = surface.iter().map(|q| ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) + (q[2] - p[2]).powi(2)).sqrt()).fold(f64::MAX, f64::min);
                    assert!(v <= near + 1e-6, "the ball's field at {p:?} reads {v}, past its ellipsoid {near} away");
                }
            }
        }
        // the whole slice: each part's own beads (not the skirt round the plate) reach its top
        // layer, at 40 mm (the ball's tip a layer or two under it), and stay within its outline
        let plate = ev.plate.printable();
        let mut res = makepad_fab_slice::live::slice_frames(&setup, &plate, &frames, &[], None).expect("the plate slices");
        let layers = makepad_fab_gcode::layers::LayerTimeline::from_timeline(&mut res.timeline, None);
        use makepad_fab_gcode::record::Role;
        let own = |r: Role| !matches!(r, Role::Skirt | Role::Brim | Role::Support | Role::SupportInterface | Role::SupportTransition);
        let beads: Vec<MoveRecord> = layers.records().filter(|m| m.kind == MoveKind::Extrude && m.e > 0.0 && own(m.role)).collect();
        for (i, name) in ["block", "ball", "turned"].into_iter().enumerate() {
            let c = middles[i];
            let mine: Vec<&MoveRecord> = beads.iter().filter(|m| (m.p1[0] as f64 - c[0]).abs() < 15.0 && (m.p1[1] as f64 - c[1]).abs() < 15.0).collect();
            let top = mine.iter().map(|m| m.p1[2] as f64).fold(0.0, f64::max);
            let under = if i == 1 { 0.6 } else { 1e-3 };
            assert!(top <= 40.0 + 1e-3 && top >= 40.0 - under, "{name}: its top layer at {top} mm, want 40");
            for m in &mine {
                for p in [m.p0, m.p1] {
                    let (x, y) = (p[0] as f64 - c[0], p[1] as f64 - c[1]);
                    assert!(past[i](x, y) < 0.05, "{name}: a bead at ({x:.2}, {y:.2}) off its middle, z {}, {:.2} mm past its outline", p[2], past[i](x, y));
                }
            }
        }
    }
