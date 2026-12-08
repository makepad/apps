    use super::*;

    fn block(name: &str) -> fab_model::FabModel {
        let source = format!("{}let block = m.box({{size: [10mm 10mm 10mm]}})\nobject(block)\n", fab_model::program::EMPTY);
        fab_model::FabModel::with_script(name, &format!("{name}.cad.splash"), &source)
    }

    /// Why: a plate switch must never write one plate's board into another, 11-15.
    #[test]
    fn electronics_documents_reach_only_the_bed_they_were_made_for() {
        let root = std::env::temp_dir().join(format!("fab-electronics-bed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("Documents").join("Fab");
        let store = fab_ai::plates::PlateStore::under(&root.join("fab"), &home);
        let _cx = crate::cx_shared();
        let cx = Cx::new(Box::new(|_, _| {}));
        let host = ModelHost::start_in(&cx, false, &crate::dirs::FabDirs::system());
        let (done, ran) = std::sync::mpsc::channel();
        host.strand.submit(Class::Interactive, Ticket::none(), move |state| {
            let mut s = Session::new(Machine::dual_nozzle_350(), home.clone(), fab_model::Modelling::Exact);
            s.store = Some(store.clone());
            s.replace_model(block("a"), None).unwrap();
            let a = s.plate.clone().unwrap();
            s.replace_model(block("b"), None).unwrap();
            let b = s.plate.clone().unwrap();
            let texts = |text: &str| Arc::new(fab_model::Docs::from([("board.pcb.splash".to_string(), Arc::<str>::from(text))]));
            let b_docs = texts("board b\n");
            s.model.set_docs(b_docs.clone());
            s.switch(&a).unwrap();
            let bed = s.switched;
            state.session = Some(s);
            let docs = texts("board a\n");
            let job = |seq, docs, base| Job::Docs {
                bed, plate: Some(a.clone()), seq, docs, assets: Arc::default(),
                bases: vec![crate::elec_host::Version { docs: base, assets: Arc::default() }], asked: std::time::Instant::now(),
            };
            state.docs_newest.lock().unwrap().insert(bed, 2);
            let before = state.session.as_ref().unwrap().model.docs().clone();
            let base = Arc::new(crate::elec_host::electronics(&before));
            state.process((job(1, texts("older board a\n"), base.clone()), None, Author::Person), Ticket::none());
            assert_eq!(state.session.as_ref().unwrap().model.docs(), &before, "an older queued set is skipped");
            assert_eq!(state.docs_newest.lock().unwrap().get(&bed), Some(&2), "the newest set keeps its turn");
            let current = job(2, docs.clone(), base.clone());
            assert!(job_title(&current).is_none() && !builds_model(&current) && !shapes_model(&current), "documents have no title or rebuild");
            assert!(!left_at_quit(&current) && loads(&current).is_none() && retry_copy(&current).is_none(), "documents must be saved, without a load or retry");
            assert_eq!(class_of(&current), Class::Visible);
            state.process((current, None, Author::Person), Ticket::none());
            assert!(!state.docs_newest.lock().unwrap().contains_key(&bed), "the newest set consumed its turn");
            let s = state.session.as_mut().unwrap();
            assert_eq!(s.model.docs(), &docs, "documents reach their current bed");
            assert_eq!(status(s).docs, docs, "status carries the bed's documents");
            assert!(s.needs_autosave(), "the owner has documents to save");
            s.autosave().unwrap();
            let mut recovered = Session::new(Machine::dual_nozzle_350(), home, fab_model::Modelling::Exact);
            recovered.store = Some(store.clone());
            recovered.recover().expect("a plate was left on the bed").unwrap();
            assert_eq!(recovered.model.docs(), &docs, "the next autosave recovers equal documents");

            let before_rejected = state.session.as_ref().unwrap().model.docs().clone();
            let rejected = texts("board a over an unseen change\n");
            state.docs_newest.lock().unwrap().insert(bed, 3);
            state.process((job(3, rejected.clone(), base), None, Author::Person), Ticket::none());
            let kept = store.kept_aside(&a);
            assert!(Arc::ptr_eq(state.session.as_ref().unwrap().model.docs(), &before_rejected)
                && kept.len() == 1
                && kept[0].1 == "the plate's electronics documents changed after the electronics engine read them"
                && std::fs::read_to_string(kept[0].0.join("board.pcb.splash")).unwrap() == rejected["board.pcb.splash"].as_ref(),
                "a write over an unknown version leaves the bed unchanged and is kept aside intact with why");

            let s = state.session.as_mut().unwrap();
            let mut with_notes = (**s.model.docs()).clone();
            with_notes.insert("notes.txt".into(), Arc::from("the bed's notes\n"));
            s.model.set_docs(Arc::new(with_notes));
            let base = Arc::new(crate::elec_host::electronics(s.model.docs()));
            let moved = texts("board a moved again\n");
            state.docs_newest.lock().unwrap().insert(bed, 4);
            state.process((job(4, moved.clone(), base), None, Author::Person), Ticket::none());
            let s = state.session.as_mut().unwrap();
            assert!(s.model.docs().get("notes.txt").map(|text| text.as_ref()) == Some("the bed's notes\n")
                && crate::elec_host::same_files(&crate::elec_host::electronics(s.model.docs()), &moved),
                "a write over the right base replaces electronics and keeps the bed's other files");
            // The note tests the in-memory merge; the switch below autosaves only .splash documents.
            s.model.set_docs(moved.clone());
            s.switch(&b).unwrap();
            let switched = s.switched;
            assert_ne!(bed, switched, "the other plate has another bed identity");
            assert_eq!(s.model.docs(), &b_docs, "the other plate has its own board");
            let late = texts("late board a, text intact\n");
            state.docs_newest.lock().unwrap().insert(bed, 5);
            state.process((job(5, late.clone(), moved), None, Author::Person), Ticket::none());
            assert_eq!(state.session.as_ref().unwrap().model.docs(), &b_docs, "late documents never reach the other plate");
            let kept = store.kept_aside(&a);
            assert_eq!(kept.len(), 2, "late documents are kept in their original plate's folder beside the rejected write");
            let why = format!("electronics documents for another plate (bed {bed}, now {switched}) reached the model");
            let (path, _) = kept.iter().find(|(_, reason)| reason == &why).expect("the late documents are kept with why they missed the bed");
            assert_eq!(std::fs::read_to_string(path.join("board.pcb.splash")).unwrap(), late["board.pcb.splash"].as_ref(), "all late text is intact");
            assert_eq!(std::fs::read_to_string(path.join("why")).unwrap(), why, "the kept documents say why they missed the bed");
            done.send(()).unwrap();
        }).detach();
        ran.recv().expect("the document handlers finish (a failed assert above says which)");
        drop(host);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Why: a chip's EEPROM writes still waiting for their once-a-second send were lost when the
    /// plate switched (11-18). A plate switch asked while they wait is held until they have gone
    /// to their own plate, ahead of it: a firmware writes its count every 20 ms, the plate is
    /// switched away at once and back, and it keeps the count the chip had written.
    #[test]
    fn eeprom_writes_waiting_at_a_plate_switch_reach_their_own_plate() {
        use fab_elec_bench::SimCmd;
        use fab_elec_view::live::sim::SimAction;
        use std::time::Duration;

        const COUNTER: &str = "let led = output(PD6)\nvar n: i32 = 0\nlet tick = every(ms(20), fn() {\n    n = (n + 1) & 255\n    eeprom_write(0, n)\n})\n";
        const BENCH: &str = "bench(\"firmware\", {circuit: \"ledavr\" run: {stop: 10s}}, fn(b, c) {\n    b.firmware(c.mcu.u, \"counter.fw.splash\", {})\n})\n";
        const FILE: &str = "ledavr.mcu.u.eeprom";
        let root = std::env::temp_dir().join(format!("fab-eeprom-switch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("Documents").join("Fab");
        let store = fab_ai::plates::PlateStore::under(&root.join("fab"), &home);
        let docs = Arc::new(fab_model::Docs::from([
            ("parts/avr/ATMEGA328P_TQFP32.part.splash".into(),
                Arc::from(include_str!("../../elec/fixtures/parts/avr/ATMEGA328P_TQFP32.part.splash"))),
            ("ledavr.ckt.splash".into(), Arc::from(include_str!("../../elec/fixtures/ledavr.ckt.splash"))),
            ("counter.bench.splash".into(), Arc::from(BENCH)),
            ("counter.fw.splash".into(), Arc::from(COUNTER)),
        ]));
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut host = ModelHost::start_in(&cx, false, &crate::dirs::FabDirs::system());
        let on_bed = |host: &ModelHost| {
            let (tx, rx) = std::sync::mpsc::channel();
            host.strand.submit(Class::Interactive, Ticket::none(), move |state| {
                let s = state.session.as_ref().expect("a session");
                tx.send((s.plate.clone(), s.switched, s.model.elec_memory().get(FILE).cloned())).unwrap();
            }).detach();
            rx.recv().expect("the model host gets through its queue")
        };
        let plate_docs = docs.clone();
        let (made, plates) = std::sync::mpsc::channel();
        host.strand.submit(Class::Interactive, Ticket::none(), move |state| {
            let mut s = Session::new(Machine::dual_nozzle_350(), home.clone(), fab_model::Modelling::Exact);
            s.store = Some(store.clone());
            s.replace_model(block("b"), None).unwrap();
            let b = s.plate.clone().unwrap();
            s.replace_model(block("a"), None).unwrap();
            s.model.set_docs(plate_docs);
            let a = s.plate.clone().unwrap();
            state.switched_now.store(s.switched, Ordering::Release);
            state.session = Some(s);
            made.send((a, b)).unwrap();
        }).detach();
        let (a, b) = plates.recv().expect("the plates are made");
        let (_, bed, _) = on_bed(&host);
        let mut elec = crate::elec_host::ElecHost::start(&mut cx, bed, Some(a.clone()), docs, Arc::default(),
            Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        elec.set_memory(bed, Arc::default());
        elec.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::Play))]));
        // a few counts in, one write waits for its send: the run's own progress, failing at once if
        // the run ends or stands before it
        let written = loop {
            elec.event(&mut cx, &Event::Signal);
            elec.sync_model(&mut host);
            let count = elec.published_eeprom().map(|bytes| bytes[0]).filter(|&n| n != 0xFF && n >= 3);
            if let (Some(count), true) = (count, elec.memory_pending()) {
                break count;
            }
            elec.assert_plays_on("a few counts in, the counter's writes wait to go");
            std::thread::sleep(Duration::from_millis(1));
        };
        host.open_plate(b.clone());
        assert!(host.document_waits(), "the switch waits for the chip's writes");
        elec.sync_model(&mut host);
        assert!(!elec.memory_pending() && !host.document_waits(), "the writes went ahead of the switch, which then went");
        let (plate, _, _) = on_bed(&host);
        assert_eq!(plate.as_ref(), Some(&b), "the other plate is on the bed");
        host.open_plate(a.clone());
        let (plate, _, kept) = on_bed(&host);
        assert_eq!(plate.as_ref(), Some(&a), "the first plate is back");
        let kept = kept.expect("the plate keeps its chip's EEPROM");
        assert_eq!((kept.len(), kept[0]), (1024, written), "the plate keeps the count the chip had written when the switch was asked");
        elec.event(&mut cx, &Event::Actions(vec![Box::new(SimAction::Cmd(SimCmd::Stop))]));
        drop(host);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A mesh hashed a block at a time has the digest of a hash of each value in turn.
    #[test]
    fn a_mesh_hashed_in_blocks_has_the_digest_of_one_value_at_a_time() {
        use makepad_core_util::sha256::Sha256;
        let positions: Vec<[f32; 3]> = (0..1501).map(|i| [i as f32 * 0.25, -(i as f32), 1e-3 * i as f32]).collect();
        let normals: Vec<[f32; 3]> = (0..1501).map(|i| [0.0, (i % 7) as f32, 1.0]).collect();
        let mesh = fab_plate::RenderMesh { positions, normals, indices: (0..3001u32).rev().collect() };
        let mut one = Sha256::new();
        for values in [&mesh.positions, &mesh.normals] {
            one.update(&(values.len() as u64).to_le_bytes());
            for v in values.iter().flatten() {
                one.update(&v.to_bits().to_le_bytes());
            }
        }
        one.update(&(mesh.indices.len() as u64).to_le_bytes());
        for i in &mesh.indices {
            one.update(&i.to_le_bytes());
        }
        let mut inputs = Vec::new();
        mesh_inputs(&mut inputs, &mesh);
        assert_eq!(hash_inputs(inputs), one.finish());
    }

    #[test]
    fn scene_overlay_key_tracks_the_display_mesh_limits_or_the_plate_degrees() {
        let source = format!("{}let body = m.brep.box({{size: [10mm 10mm 10mm]}})\nobject(body)\n", fab_model::program::EMPTY);
        let model = fab_model::FabModel::with_script("box", "box.cad.splash", &source);
        let mut eval = fab_model::eval::Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let (_, mut plate) = model.evaluate(&mut eval, None).unwrap();
        assert!(!plate.is_viewed(0));
        eval.set_view_chord(0.013);
        let mut view = eval.shown_at_view(&plate).unwrap().expect("a new display tessellation");
        assert!(view.is_viewed(0));

        let (plate_key, view_key) = (scene_content(&plate), scene_content(&view));
        for ev in [&mut plate, &mut view] {
            Arc::make_mut(&mut ev.printability).thickness[0][0] = 5;
        }
        assert_ne!(scene_content(&plate), plate_key, "the print mesh uses its measured degrees");
        assert_eq!(scene_content(&view), view_key, "re-tessellated meshes have their own colours");
        Arc::make_mut(&mut view.printability).thickness_config = fab_printability::ThicknessConfig::for_line_width(0.6);
        assert_ne!(scene_content(&view), view_key, "a line width edit invalidates retained overlay scenes");
    }

    /// A plate switched back to shows its kept build with the scene it had, not one built again;
    /// a scene goes when its build does, so only the plates that keep their build keep one.
    #[test]
    fn a_plate_switched_back_to_installs_the_scene_it_had() {
        let root = std::env::temp_dir().join(format!("fab-scenes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("Documents").join("Fab");
        let mut s = Session::new(Machine::dual_nozzle_350(), home.clone(), fab_model::Modelling::Exact);
        s.store = Some(fab_ai::plates::PlateStore::under(&root.join("fab"), &home));
        let mut scenes = Scenes::default();
        let on_bed = |s: &mut Session, scenes: &mut Scenes, overlay: SurfaceOverlay| {
            let ev = s.last.clone().expect("a build on the bed");
            scenes.of(s, &ev, overlay)
        };
        s.replace_model(block("a"), None).unwrap();
        let a = s.plate.clone().unwrap();
        let a_scene = on_bed(&mut s, &mut scenes, SurfaceOverlay::None);
        s.replace_model(block("b"), None).unwrap();
        let b = s.plate.clone().unwrap();
        let b_scene = on_bed(&mut s, &mut scenes, SurfaceOverlay::None);
        s.switch(&a).unwrap();
        assert!(Arc::ptr_eq(&on_bed(&mut s, &mut scenes, SurfaceOverlay::None), &a_scene), "a back on the bed installs the scene it had");
        s.switch(&b).unwrap();
        assert!(Arc::ptr_eq(&on_bed(&mut s, &mut scenes, SurfaceOverlay::None), &b_scene), "and b");
        // the overhang colours are another scene of the same build, kept in its place
        let b_overhangs = on_bed(&mut s, &mut scenes, SurfaceOverlay::Overhangs);
        assert!(!Arc::ptr_eq(&b_overhangs, &b_scene), "overhangs shown: a scene of their own");
        assert!(Arc::ptr_eq(&on_bed(&mut s, &mut scenes, SurfaceOverlay::None), &b_scene), "toggling back retains the ordinary scene");
        assert!(Arc::ptr_eq(&on_bed(&mut s, &mut scenes, SurfaceOverlay::Overhangs), &b_overhangs), "both colour variants survive");
        let b_thin = on_bed(&mut s, &mut scenes, SurfaceOverlay::ThinWalls);
        assert!(!Arc::ptr_eq(&b_thin, &b_scene) && !Arc::ptr_eq(&b_thin, &b_overhangs), "thin walls shown: a third scene of the build");
        assert!(Arc::ptr_eq(&on_bed(&mut s, &mut scenes, SurfaceOverlay::ThinWalls), &b_thin) && Arc::ptr_eq(&on_bed(&mut s, &mut scenes, SurfaceOverlay::Overhangs), &b_overhangs), "every shading's scene survives");
        let ev = s.rebuild().unwrap();
        assert!(Arc::ptr_eq(&scenes.of(&s, &ev, SurfaceOverlay::Overhangs), &b_overhangs), "identical rebuild adopts the scene despite a new allocation");
        let transient = Arc::new((*ev).clone());
        assert!(scenes.held_content(&s.model.name, &transient).is_some(), "a copy of a held build takes its key, compared with it, not hashed");
        assert!(Arc::ptr_eq(&scenes.of(&s, &transient, SurfaceOverlay::Overhangs), &b_overhangs), "an unretained equivalent evaluation can borrow the scene");
        assert!(Arc::ptr_eq(&scenes.of(&s, &ev, SurfaceOverlay::Overhangs), &b_overhangs), "borrowing must not evict the retained build's scene");
        let mut changed = (*ev).clone();
        changed.render[0].positions[0][0] += 1.0;
        let changed = Arc::new(changed);
        assert!(scenes.held_content(&s.model.name, &changed).is_none(), "changed display geometry is not the held build's");
        s.last = Some(changed.clone());
        assert!(!Arc::ptr_eq(&scenes.of(&s, &changed, SurfaceOverlay::Overhangs), &b_overhangs), "same source stamp with changed display geometry must miss");
        s.last = Some(ev);
        let b_overhangs = on_bed(&mut s, &mut scenes, SurfaceOverlay::Overhangs);
        s.switch(&a).unwrap();
        on_bed(&mut s, &mut scenes, SurfaceOverlay::Overhangs);
        s.switch(&b).unwrap();
        assert!(Arc::ptr_eq(&on_bed(&mut s, &mut scenes, SurfaceOverlay::Overhangs), &b_overhangs), "b back with its overhangs scene");
        // Print-only settings make a new build, but its display inputs still match.
        let r = s.commit("infill", vec![fab_model::Change::PlateSettings { set: vec![("sparse_infill_density".into(), "12%".into())], reset: Vec::new() }]);
        assert!(r.ok, "{}", r.text);
        let edited = on_bed(&mut s, &mut scenes, SurfaceOverlay::Overhangs);
        assert!(Arc::ptr_eq(&edited, &b_overhangs), "print-only settings keep the identical display scene");
        // the scenes are those of the builds the session holds; b, three plates back, has none
        for name in ["c", "d", "e"] {
            s.replace_model(block(name), None).unwrap();
            on_bed(&mut s, &mut scenes, SurfaceOverlay::Overhangs);
        }
        assert_eq!(scenes.kept.len(), s.builds().count(), "one scene for each build held, no more");
        s.switch(&b).unwrap();
        assert!(!Arc::ptr_eq(&on_bed(&mut s, &mut scenes, SurfaceOverlay::Overhangs), &edited), "b, built again, has a new scene");
        let _ = std::fs::remove_dir_all(&root);
    }
