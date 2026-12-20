    use super::*;
    use fab_plate::{Part, PartMesh};

    #[test]
    fn export_attempts_preserve_the_settled_slice_and_ignore_stale_completions() {
        let mut printing = Printing::default();
        let plate = fleet_plate(&printing);
        let sliced = Arc::new(run_slice(1, &defaults_settings(), None, &plate.plate, &plate.machine, "cube").unwrap());
        let mut state = PrintState::default();
        let done = SliceStatus::Done { seconds: 0.1 };
        state.set_preview(sliced.preview.clone());
        state.status = done.clone();
        assert_eq!(state.export, ExportStatus::Idle);
        assert!(printing.export(&mut state, None));
        assert!(matches!(state.export, ExportStatus::Failed(_)), "missing package source is an export failure");
        assert_eq!(state.status, done);

        // The matching file job is already in flight. Export adopts its id on a repeated press.
        let path = crate::model_host::documents_dir().join("cube.gcode.3mf");
        printing.last = Some(sliced.clone());
        let pending = |id| Packaging { id, sliced: sliced.clone(), to: PackageFor::File(path.clone()), stop: Arc::default() };
        for (id, result, expected) in [
            (1, Packaged::Written(path.clone()), ExportStatus::Written(path.clone())),
            (2, Packaged::Failed("write refused".into()), ExportStatus::Failed("write refused".into())),
            (3, Packaged::Stopped, ExportStatus::Idle),
        ] {
            printing.packaging.push(pending(id));
            assert!(printing.export(&mut state, None));
            assert_eq!(state.export, ExportStatus::Exporting);
            assert_eq!(printing.export_attempt, Some(id), "the same slice and path share an attempt");
            assert_eq!(printing.event(&mut state, &PrintEvent::Packaged { id, result }), PrintOutcome::Target);
            assert_eq!(state.export, expected);
            assert_eq!(state.status, done);
            assert_eq!(state.slice_state(), ("Sliced", 1.0));
            assert!(state.can_send(), "the settled plate can be exported again");
        }
        for previous in [ExportStatus::Written(path.clone()), ExportStatus::Failed("write refused".into())] {
            state.export = previous;
            printing.invalidate(&mut state);
            assert_eq!(state.export, ExportStatus::Idle, "edits clear the previous outcome");
        }
        let old = pending(4);
        let stop = old.stop.clone();
        printing.packaging.push(old);
        printing.export_attempt = Some(4);
        printing.reask = Some(true);
        printing.invalidate(&mut state);
        assert!(stop.load(Ordering::Relaxed), "a replaced file job gets a stop request");
        assert_eq!(printing.export_attempt, None);
        assert_eq!(state.export, ExportStatus::Exporting, "an export waiting for the rebuilt plate stays in progress");
        let late = PrintEvent::Packaged { id: 4, result: Packaged::Written(path) };
        assert_eq!(printing.event(&mut state, &late), PrintOutcome::Unchanged);
        assert_eq!(state.export, ExportStatus::Exporting, "the superseded write cannot change the waiting export");
    }

    #[test]
    fn export_of_an_all_excluded_plate_reports_the_refusal() {
        let mut printing = Printing::default();
        let mut state = PrintState::default();
        let mut model = fab_model::FabModel::with_script("cube", "cube.cad.splash",
            "use mod.fab.*\nobject(mod.model.box({size: [1mm 1mm 1mm]}))");
        let mut evaluator = fab_model::eval::Evaluator::new(printing.machine().unwrap().clone(), fab_model::Modelling::Exact);
        let (compiled, plate) = model.evaluate(&mut evaluator, None).unwrap();
        let action = fab::api::PartAction::SetPrint { objects: vec![plate.plate.parts[0].object.clone()], print: false };
        let edits = crate::plate_edit::edits(&compiled, &plate, &action).unwrap();
        let (_, update) = model.apply(&mut evaluator, "exclude", model.head(), &edits, None).unwrap();
        let plate = Arc::new(update.unwrap().1);
        assert!(plate.plate.parts.is_empty() && !plate.plate.excluded.is_empty());
        assert!(printing.export(&mut state, Some(&plate)));
        assert_eq!(state.export, ExportStatus::Failed("no printable parts on the plate".into()));
        assert_eq!(state.status, SliceStatus::Idle);
        printing.reask = Some(true);
        assert!(printing.resume_asked(&mut state, Some(&plate)));
        assert_eq!(state.export, ExportStatus::Failed("no printable parts on the plate".into()));
    }

    /// A live slice's supports are a stage of its one bar: no job of their own on the board. The
    /// status follows the engine's progress of the live revision by the whole percent, and says
    /// supports while they plan; another revision's progress is not its.
    #[test]
    fn planning_supports_is_a_stage_of_the_slice() {
        let (mut printing, mut state) = (Printing::default(), PrintState::default());
        state.status = SliceStatus::Running { progress: 0.1, stage: "Slicing the view".into() };
        let words = "Supports: Lattice cube (1 of 2) · growing trees 12/48";
        assert!(printing.running_at(&mut state, 7, 0.304, words), "the status moved");
        let planning = |progress: f32| SliceStatus::Running { progress, stage: PLANNING_SUPPORTS.into() };
        assert_eq!(state.status, planning(0.3));
        assert!(!printing.running_at(&mut state, 7, 0.302, words), "within the percent: nothing to redraw");
        // The layers' news keeps it while the engine tells; a newer revision's is its own.
        assert_eq!(Printing::live_running(printing.running.as_ref(), 7, 1.0), planning(0.3));
        assert_eq!(Printing::live_running(printing.running.as_ref(), 8, 0.5), SliceStatus::Running { progress: 0.5, stage: "Slicing the view".into() });
        assert!(printing.running_at(&mut state, 7, 0.9, "G-code and print time"), "on to the next stage");
        assert_eq!(state.status, SliceStatus::Running { progress: 0.9, stage: "Slicing the view".into() });
        // Not running: the status stays the slice's own.
        state.status = SliceStatus::Idle;
        assert!(!printing.running_at(&mut state, 7, 0.95, words));
        assert_eq!(state.status, SliceStatus::Idle);
    }

    #[test]
    fn installed_models_are_required_but_own_defaults_still_slice() {
        use makepad_fab_settings::{family, profiles::RawPreset};
        let machine = Machine::dual_nozzle_350();
        let mut settings = defaults_settings();
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part("box", 1, None, cube([100.0, 100.0, 0.0], 1.0))] };
        let setup = resolve_setup(&settings, None, &plate, &machine).expect("own defaults");
        assert_eq!(setup.machine.values.str("printer_model"), "");
        let sliced = makepad_fab_slice::plate::slice_plate_painted_with(&setup, &plate, &[], &|_, _| {}).expect("own defaults slice");
        assert!(std::ptr::eq(family::of(&sliced.job.cfg).expect("default family"), family::DEFAULT));
        assert!(!sliced.gcode.is_empty());
        settings.use_installed = true;
        settings.materials = vec![JobMaterial { preset: setup.filaments[0].name.clone(), color: [0.9, 0.9, 0.9, 1.0], nozzle: 0, tray: None, dedicated: false }];
        for (model, reason) in [("", family::NO_MODEL), ("Unclaimed", family::UNSUPPORTED)] {
            let mut printer = setup.machine.clone();
            printer.values.set_str("printer_model", model);
            let presets = [printer, setup.process.clone(), setup.filaments[0].clone()].into_iter().map(|p| RawPreset {
                name: p.name, kind: p.kind, values: p.values, from: "system".into(), ..Default::default()
            }).collect();
            let cat = Catalog { twins: HashMap::new(), automatic: HashMap::new(), resin: Default::default(), layout_revision: 0, store: Arc::new(ProfileStore::open(&[], &[]).with_builtin(presets)), selection: None, entries: Vec::new(), installed: true };
            assert_eq!(resolve_setup(&settings, Some(&cat), &plate, &machine).err().as_deref(), Some(reason));
            assert!(!same_printer(model, model));
            if !model.is_empty() {
                let meta = JobMeta { printer_model: model.into(), ..Default::default() };
                assert_eq!(preview_of_package(&[], &meta).err().as_deref(), Some(reason));
            }
        }

        // A single-nozzle printer of the default family, its machine profile as BambuStudio
        // installs a P1S, X1C, A1 or H2S: no per-nozzle areas, heights 0. The gate's printer
        // reaches the whole bed, and the safety check takes its machine.
        let mut one = Machine::dual_nozzle_350();
        one.nozzles.truncate(1);
        one.nozzles[0].reach = one.bed;
        one.slots.retain(|s| s.nozzle == 0);
        let single = defaults_setup(&defaults_settings(), &one, 1);
        let mut printer = single.machine.clone();
        printer.values.set_str("printer_model", "Bambu Lab P1S");
        printer.values.set_vec("extruder_printable_area", Vec::new());
        printer.values.set_vec("extruder_printable_height", vec!["0".into()]);
        printer.values.set_vec("extruder_offset", vec!["0x0".into()]);
        // An installed PLA, as the gate reads one: its type, range and print temperatures.
        let mut pla = single.filaments[0].clone();
        for (key, value) in [("filament_type", "PLA"), ("nozzle_temperature_range_low", "190"), ("nozzle_temperature_range_high", "240"), ("nozzle_temperature_initial_layer", "220"), ("nozzle_temperature", "220")] {
            pla.values.set_vec(key, vec![value.into()]);
        }
        let presets = [printer, single.process.clone(), pla.clone()].into_iter().map(|p| RawPreset {
            name: p.name, kind: p.kind, values: p.values, from: "system".into(), ..Default::default()
        }).collect();
        let cat = Catalog { twins: HashMap::new(), automatic: HashMap::new(), resin: Default::default(), layout_revision: 0, store: Arc::new(ProfileStore::open(&[], &[]).with_builtin(presets)), selection: None, entries: Vec::new(), installed: true };
        let head_envelope = crate::dirs::FabDirs::system().head_envelope;
        let gate = gate_profile_of(&cat, &single.machine.name, std::slice::from_ref(&pla), &head_envelope).expect("the single-nozzle printer's gate profile");
        assert_eq!(gate.extruder_areas, vec![gate.printable_area.clone()], "a single nozzle without an area of its own reaches the whole bed");
        settings.materials = vec![JobMaterial { preset: single.filaments[0].name.clone(), color: [0.9, 0.9, 0.9, 1.0], nozzle: 0, tray: None, dedicated: false }];
        let setup = resolve_setup(&settings, Some(&cat), &plate, &one).expect("the single-nozzle printer's job");
        let sliced = makepad_fab_slice::plate::slice_plate_painted_with(&setup, &plate, &[], &|_, _| {}).expect("the single-nozzle printer slices");
        // The check takes its machine: no refusal of its areas, nozzles or build volume. (The
        // fixture starts with Fab's own default sequence, not a printer's, so the check still
        // refuses its moves; an installed profile carries the printer's own sequence.)
        if let Err(refusal) = fab_printer_link::safety::check_gcode(&sliced.gcode, &gate_profile(&cat, &setup, &head_envelope).unwrap()) {
            let machine: Vec<_> = refusal.0.iter().filter(|v| matches!(v.rule, "machine" | "build volume" | "nozzle offset" | "nozzle diameter" | "nozzle map" | "filament")).collect();
            assert!(machine.is_empty(), "the safety check refuses a single-nozzle printer's machine: {machine:?}");
        }
    }

    #[test]
    fn default_machine_geometry_round_trips() {
        let expected = Machine::dual_nozzle_350();
        let setup = defaults_setup(&defaults_settings(), &expected, 1);
        let actual = machine_of(&setup.machine.name, &setup.machine.values).unwrap();
        assert_eq!(actual.bed, expected.bed);
        assert_eq!(actual.max_height, expected.max_height);
        assert_eq!(actual.nozzles.len(), expected.nozzles.len());
        for (actual, expected) in actual.nozzles.iter().zip(&expected.nozzles) {
            assert_eq!(actual.name, expected.name);
            assert_eq!(actual.reach, expected.reach);
            assert_eq!(actual.max_height, expected.max_height);
        }
        assert_eq!(actual.keep_out, expected.keep_out);
    }

    /// A second-family printer feeds each head from a spool of its own, however many heads it
    /// has, whether the profile names the slots or not.
    #[test]
    fn a_second_family_printer_has_one_spool_per_head() {
        use fab_plate::machine::{Slot, SlotPath};
        let heads = |n: usize, slots: Option<&str>| {
            let mut values = defaults_setup(&defaults_settings(), &Machine::dual_nozzle_350(), 1).machine.values;
            values.set_str("printer_model", makepad_fab_settings::family::FAMILIES[1].models[0]);
            values.set_vec("nozzle_diameter", vec!["0.4".into(); n]);
            values.set_vec("extruder_printable_area", Vec::new());
            values.set_vec("extruder_printable_height", Vec::new());
            if let Some(slots) = slots { values.set_vec("fab_material_slots", vec![slots.into()]); }
            machine_of("second", &values).map_err(|e| e.local_message())
        };
        let own = |labels: &[&str]| labels.iter().enumerate().map(|(h, t)| Slot { nozzle: h, tray: t.to_string(), path: SlotPath::Own }).collect::<Vec<_>>();
        assert_eq!(heads(4, None).unwrap().slots, own(&["A1", "B1", "C1", "D1"]));
        // Six and nine heads: the letters go on past D, and each head is named.
        let six = heads(6, None).unwrap();
        assert_eq!(six.slots, own(&["A1", "B1", "C1", "D1", "E1", "F1"]));
        // The linked printer is watched for the profile's six heads; another printer's profile
        // tells it nothing.
        let model = makepad_fab_settings::family::FAMILIES[1].models[0];
        assert_eq!(profile_heads(model, model, &six), Some(6));
        assert_eq!(profile_heads(model, makepad_fab_settings::family::DEFAULT.models[0], &six), None);
        let nine = heads(9, None).unwrap();
        assert_eq!(nine.slots, own(&["A1", "B1", "C1", "D1", "E1", "F1", "G1", "H1", "I1"]));
        assert_eq!(nine.nozzles.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), (1..=9).map(|h| format!("Tool {h}")).collect::<Vec<_>>());
        // A profile's own slots stand, and may name a head past the fourth.
        assert_eq!(heads(4, Some("1:A1:own")).unwrap().slots.len(), 1, "a profile's own slots stand");
        assert_eq!(heads(9, Some("9:I1:own")).unwrap().slots, vec![Slot { nozzle: 8, tray: "I1".into(), path: SlotPath::Own }]);
        assert!(heads(fab_plate::machine::UNITS + 1, None).unwrap_err().contains("more heads than its trays can be numbered"));
    }

    /// Every built-in machine and its live report agree on the nozzle and feed path of every tray.
    #[test]
    fn virtual_profiles_and_reports_describe_the_same_trays() {
        use makepad_fab_settings::family::{self, Flavor, Link};
        let printers = virtual_printer::presets();
        let store = ProfileStore::open(&[], &[]).with_builtin(virtual_printer::builtin_presets(&printers));
        for vp in printers {
            let name = vp.machine_preset_name();
            let values = store.resolve(&name).unwrap().values;
            let family = family::of(&values).unwrap();
            assert_eq!(family.link, Link::Virtual, "{name}");
            assert_eq!(family.flavor, if vp.kind == VirtualKind::Toolchanger { Flavor::Named } else { Flavor::Mask }, "{name}");
            let machine = machine_of(&name, &values).unwrap();
            assert_eq!(machine.nozzles.len(), vp.heads, "{name} heads");
            let offline = colours::Offline::of(&machine);
            let setup = setup_of(&vp, None).unwrap();
            let report = fab_printer_link::virtual_link::report(&setup);
            let layout = colours::layout(Some((&setup.name, &report)), None, &offline, &|_| None);
            assert!(layout.live);
            assert_eq!(layout.trays.len(), vp.slots.len(), "{name} live trays");
            assert_eq!(machine.slots.len(), vp.slots.len(), "{name} machine slots");
            for (slot, target) in vp.slots.iter().zip(&setup.trays) {
                let pos = colours::Position { head: target.head, tray: target.id };
                assert_eq!((pos.head, pos.tray_text()), (slot.head, slot.tray.clone()), "{name} position");
                let tray = layout.tray(pos).expect("the report has this slot");
                let profile = machine.slots.iter().find(|s| s.nozzle == pos.head && s.tray == slot.tray).expect("the machine has this slot");
                let path = match slot.path {
                    virtual_printer::SlotPath::Shared => fab_plate::machine::SlotPath::Shared,
                    virtual_printer::SlotPath::Own => fab_plate::machine::SlotPath::Own,
                    virtual_printer::SlotPath::Dedicated => fab_plate::machine::SlotPath::Dedicated,
                };
                assert_eq!((profile.path, tray.path), (path, path), "{name} {}", slot.tray);
                assert_eq!(tray.material, slot.material);
                assert_eq!(tray.colour.map(srgb), slot.colour);
                if slot.material.as_deref() == Some("TPU") { assert!(tray.dedicated(), "{name} TPU feed"); }
            }
        }
    }

    fn remap(printing: &mut Printing, state: &mut PrintState, ev: &mut Evaluated) {
        if let Some(mapped) = printing.refresh_printer(state, Some(&Arc::new(ev.clone()))) {
            ev.set_mapped(mapped);
        }
    }

    // Waits on progress, never on the clock: each round waits for the next publication from
    // any link, so a report that never comes leaves a hung job rather than a timing flake.
    // The counter is read before the check, so a publication during it is never missed.
    fn wait_for(property: &str, mut ready: impl FnMut() -> bool) {
        let mut said = false;
        loop {
            let seen = fab_printer_link::published();
            if ready() { return; }
            if !std::mem::replace(&mut said, true) { eprintln!("fleet test: waiting until {property}"); }
            while fab_printer_link::published() == seen { std::thread::sleep(std::time::Duration::from_millis(2)); }
        }
    }

    #[test]
    fn finished_job_state_survives_a_pending_sent_save() {
        let id = JobMeta::new_id("block", jobs::wall_now());
        let dir = std::env::temp_dir().join(format!("fab-job-writer-{}-{id}", std::process::id()));
        let meta = Arc::new(JobMeta { id: id.clone(), name: "block".into(), ..Default::default() });
        jobs::commit(&dir, &meta, &SavedState { state: JobState::Queued, ..Default::default() }, b"package", &Default::default()).unwrap();

        let (writer, wakes) = JobWriter::channel();
        let mut printing = Printing { job_writer: Some(writer), ..Default::default() };
        let mut state = PrintState::default();
        state.follow.jobs.push(CommittedJob { meta, ..Default::default() });
        // Deliver two UI events before the writer takes its first wake.
        for stage in [JobState::Sent, JobState::Finished] {
            state.follow.jobs.at_mut(0).state = stage;
            state.follow.changed(&id);
            printing.sync_jobs(&mut state);
        }
        let writer = printing.job_writer.take().unwrap();
        let thread = writer.spawn(dir.clone(), wakes, |id, e| panic!("save failed for {id}: {e}")).unwrap();
        drop(writer);
        let drained = thread.join();
        let rows = jobs::read_all(&dir);
        std::fs::remove_dir_all(dir).unwrap();
        drained.expect("the job writer must drain without a save error");
        assert_eq!(rows.first().map(|(_, saved)| &saved.state), Some(&JobState::Finished),
            "the saved job must read back Finished after a pending Sent save");
    }

    #[test]
    fn loadout_filenames_preserve_printer_identity() {
        let real = |name: &str| loadout_file(&PrinterChoice::Real(name.into()));
        assert_ne!(real("A"), real("a"), "upper- and lower-case printers must have distinct loadout files");
        assert_ne!(real("x"), loadout_file(&PrinterChoice::Virtual("x".into())), "real and virtual names must be distinct");
        for (name, encoded) in [("a", "a"), ("A", "_41"), ("a/b", "a_2fb"), ("..", "_2e_2e"),
            ("a b", "a_20b"), ("a-b0", "a-b0"), ("_41", "_5f41"), ("é", "_c3_a9")] {
            assert_eq!(real(name), Path::new("trays").join(format!("printer-{encoded}.txt")), "{name} must form one escaped filename");
        }
        assert_eq!(loadout_file(&PrinterChoice::None), Path::new("trays.txt"), "no printer keeps the original hand-edit file");
    }

    #[test]
    fn loadouts_survive_one_drain_and_restart() {
        use std::fs;
        const CHILD: &str = "FAB_TEST_LOADOUTS_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = std::env::temp_dir().join(format!("fab-loadouts-{}", std::process::id()));
            fs::create_dir(&home).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "print::tests::loadouts_survive_one_drain_and_restart", "--nocapture"])
                .env(CHILD, "1").env("MAKEPAD_TEST_HOME", &home).status().unwrap();
            fs::remove_dir_all(home).unwrap();
            assert!(status.success(), "isolated loadout persistence case failed");
            return;
        }

        let home = PathBuf::from(std::env::var_os("MAKEPAD_TEST_HOME").unwrap());
        let dir = home.join(".makepad/fab");
        // Hold the worker at its wake until all pending updates have arrived.
        let (wake, wakes) = std::sync::mpsc::sync_channel(1);
        let pending = Arc::new(std::sync::Mutex::new(ProfileWork::default()));
        let drain = || {
            wakes.recv().unwrap();
            let work = std::mem::take(&mut *pending.lock().unwrap());
            write_loadouts(&dir, work.loadouts);
        };
        let (a, b) = (PrinterChoice::Real("A".into()), PrinterChoice::Real("B".into()));
        let presets = virtual_printer::presets();
        let single = presets.iter().find(|p| p.name == "two-materials").unwrap();
        second_family_profiles::install(&home);
        let catalog = Arc::new(catalog_in(&ProfileStore::default_data_dirs(), &home.join("imports"), std::slice::from_ref(single)).unwrap());
        let restart = || {
            let worker = ProfilesWorker { pending: pending.clone(), wake: wake.clone() };
            let mut printing = Printing { profiles_worker: Some(worker), catalog: Some(catalog.clone()), ..Default::default() };
            let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
            state.settings.use_installed = true;
            state.settings.machine = single.machine_preset_name();
            state.settings.process = virtual_printer::PROCESS.into();
            printing.load_base_values(&mut state);
            printing.event(&mut state, &PrintEvent::PrinterConfigs {
                names: vec!["A".into(), "B".into()], presets: vec![single.clone()], loadouts: read_loadouts(&dir),
            });
            (printing, state)
        };

        // Both real configurations can report the same model. Only A owns this old file.
        fs::create_dir_all(&dir).unwrap();
        let legacy = format!("model\t{}\nprinter\tA\nnozzle\tA1\tAMS A\tloaded\tABS\t-\n", single.model());
        fs::write(dir.join("trays.txt"), &legacy).unwrap();
        let (mut printing, mut state) = restart();
        assert_eq!(printing.loadout_text.as_ref(), Some(&legacy), "no printer must keep the legacy loadout");
        let identify = |state: &mut PrintState, name: &str, model: String| {
            state.printers.set(&state.links.picked, 1, Arc::new(fab_printer_link::Snapshot {
                name: name.into(), model, ..Default::default()
            }));
        };
        state.links.picked = a.clone();
        identify(&mut state, "A", second_family_profiles::model());
        printing.select_loadout(&state);
        assert!(printing.loadout.is_none(), "a mismatched reported model must not adopt legacy trays");
        identify(&mut state, "other display name", single.model());
        printing.refresh_printer(&mut state, None);
        assert!(printing.loadout.is_none(), "a different reported display name must not adopt legacy trays");
        identify(&mut state, "A", single.model());
        printing.refresh_printer(&mut state, None);
        assert_eq!(printing.loadout_text.as_ref(), Some(&legacy), "A must adopt the legacy loadout when its model matches");
        drain();
        assert_eq!(fs::read(dir.join(loadout_file(&a))).unwrap(), legacy.as_bytes(), "adoption must save A's own copy");
        state.links.picked = b.clone();
        identify(&mut state, "B", single.model());
        printing.select_loadout(&state);
        assert!(printing.loadout_text.is_none() && printing.loadout.is_none(), "B must never inherit A's legacy trays");
        assert_eq!(fs::read(dir.join("trays.txt")).unwrap(), legacy.as_bytes(), "adoption must preserve every byte of trays.txt");

        // A's hand edits and B's changed report arrive before one profiles-worker drain.
        state.links.picked = a.clone();
        printing.select_loadout(&state);
        let pos = printing.loadout.as_ref().unwrap().trays[0].pos;
        let edit = |owner, material: &str| PrintAction::EditTray(owner, pos, colours::TrayEdit::Material(material.into()));
        let owner = EditOwner::new(PrinterScope::Target, &state);
        printing.action(&mut state, &edit(owner.clone(), "PETG"), None);
        printing.action(&mut state, &edit(owner, "PLA"), None);
        let model = fab_model::FabModel::with_script("cube", "cube.cad.splash",
            "use mod.fab.*\nobject(mod.model.box({size: [1.2mm 0.2mm 1.2mm]}))");
        let mut evaluator = fab_model::eval::Evaluator::new(printing.machine().unwrap().clone(), fab_model::Modelling::Exact);
        let (_, mut plate) = model.evaluate(&mut evaluator, None).unwrap();
        remap(&mut printing, &mut state, &mut plate);
        let a_text = printing.loadout_text.clone().unwrap();
        let (layout, mapping, materials) = (printing.loadout.clone(), state.colors.clone(), state.settings.materials.clone());
        assert!(mapping.rows.iter().any(|r| r.used && r.pos == Some(pos)) && !materials.is_empty(), "A's edited tray must map the plate's material");

        let b_file = home.join("background.jsonl");
        fs::write(&b_file, "@head 0 1 PETG EF120AFF\n@head 3 1 TPU 16CF51FF\n").unwrap();
        let b_model = second_family_profiles::model();
        let older = format!("model\t{b_model}\nprinter\tB\ntool_1\tA1\tAMS A\tloaded\tABS\t-\n");
        remember_loadout(&mut printing.loadouts, printing.profiles_worker.as_ref(), &b, &older);
        printing.install(&mut state, &b, fab_printer_link::PrinterLink::simulate_moonraker(b_file, &b_model), false);
        wait_for("B must report its own fourth head", || {
            let flags = printing.poll_printer(&mut state);
            assert!(!flags.target, "B's trays must be routed as a background report");
            state.printer_of(&b).is_some_and(|s| s.state.tray(TrayId { ams: 3, slot: 0 }).is_some_and(|t| t.material.as_deref() == Some("TPU")))
        });
        assert_eq!(printing.loadout, layout, "B's report must leave A's kept layout unchanged");
        assert_eq!(state.colors, mapping, "B's report must leave A's colour mapping unchanged");
        assert_eq!(state.settings.materials, materials, "B's report must leave A's material settings unchanged");
        let b_text = printing.loadouts[&loadout_file(&b)].clone();
        drain();
        let saved = read_loadouts(&dir);
        assert!(saved.get(&loadout_file(&a)) == Some(&a_text) && saved.get(&loadout_file(&b)) == Some(&b_text),
            "one drain must write both printers' own latest trays");
        assert!(a_text.contains("\tPLA\t") && b_text.contains("tool_4\tD1\t") && b_text.contains("\tTPU\t"),
            "each file must contain its own material and B's fourth head");
        drop(printing);

        // Exercise the picker with configured twins so a restart and both picks stay offline.
        let (mut printing, mut state) = restart();
        let mut modes = Saved::default();
        for (config, preset) in [("A", single.machine_preset_name()), ("B", second_family_profiles::MACHINE.into())] {
            let mut twin = catalog.twins[&preset].printer.clone();
            twin.name = format!("twin-{config}");
            twin.configured_for = Some(config.into());
            modes.disconnected.insert(config.into());
            modes.printers.push(twin);
        }
        printing.virtuals = Some(Arc::new(modes));
        for (pick, expected) in [(&a, &a_text), (&b, &b_text), (&a, &a_text)] {
            assert!(printing.link_printer(&mut state, pick), "the configured pick must succeed offline");
            assert_eq!(printing.loadout_text.as_ref(), Some(expected), "a restarted pick must restore that printer's own text");
            let parsed = colours::parse_loadout(loadout_model(expected).1, &printing.offline().heads).unwrap();
            assert_eq!(printing.loadout.as_ref(), Some(&parsed), "the restored trays must use the picked profile's heads");
            if pick == &b {
                let twin = printing.make_twin(&mut state, &b, second_family_profiles::MACHINE).unwrap();
                let PrinterChoice::Virtual(name) = twin else { panic!("a standalone twin has a virtual id") };
                let stock = &printing.virtuals.as_ref().unwrap().printers.iter().find(|p| p.name == name).unwrap().slots;
                assert!(stock.iter().any(|s| s.head == 3 && s.material.as_deref() == Some("TPU")), "B's standalone twin must seed its fourth head from B");
            }
        }
        printing.link_printer(&mut state, &PrinterChoice::None);
        let owner = EditOwner::new(PrinterScope::Target, &state);
        printing.action(&mut state, &edit(owner, "PETG"), None);
        drain();
        let saved = read_loadouts(&dir);
        assert!(saved[Path::new("trays.txt")].contains("\tPETG\t"), "hand editing with no printer must update trays.txt");
        assert_eq!((&saved[&loadout_file(&a)], &saved[&loadout_file(&b)]), (&a_text, &b_text), "no-printer edits must preserve both printers' trays");
    }

    fn owner(name: &str) -> CalibrationOwner {
        CalibrationOwner { id: format!("printer:{name}"), title: name.into() }
    }

    fn test_calibration_setup() -> CheckSetup {
        let mut setup = CheckSetup::fab_defaults();
        setup.settings = settings(1);
        setup.settings.materials[0].preset = "PLA".into();
        setup
    }

    fn calibration_dir(case: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fab-cal-{case}-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn calibration_owner_by_target_kind() {
        let mut printing = Printing::default();
        let mut state = PrintState::default();
        let base = virtual_printer::presets().remove(0);
        let twin = |name: &str, source: Option<&str>| VirtualPrinter {
            name: name.into(), source: VirtualSource::Twin { preset: base.machine_preset_name(), model: base.model(), source: source.map(str::to_owned) },
            ..base.clone()
        };
        let mut saved = Saved::default();
        saved.printers = vec![base.clone(), twin("from-p", Some("printer:P")), twin("nested", Some("virtual:from-p")),
            twin("catalogue", None), twin("from-generated", Some(&format!("virtual:{}", base.name))),
            twin("a", Some("virtual:b")), twin("b", Some("virtual:a"))];
        let mut configured = twin("paired", Some("printer:P"));
        configured.configured_for = Some("P".into());
        saved.printers.push(configured);
        printing.virtuals = Some(Arc::new(saved));
        state.links.picked = PrinterChoice::Real("P".into());
        for disconnected in [false, true] {
            state.links.disconnected = disconnected;
            assert_eq!(printing.calibration_owner(&state), Some(owner("P")), "configured P owns both modes");
        }
        let saved = Arc::make_mut(printing.virtuals.as_mut().unwrap());
        if let VirtualSource::Twin { source, .. } = &mut saved.printers.last_mut().unwrap().source { *source = None; }
        assert_eq!(printing.calibration_owner(&state), Some(owner("P")), "legacy configured twin keeps its printer owner");
        for (name, expected) in [("from-p", Some(owner("P"))), ("nested", Some(owner("P"))), ("catalogue", None),
            (&base.name, None), ("from-generated", None), ("a", None)] {
            state.links.picked = PrinterChoice::Virtual(name.into());
            assert_eq!(printing.calibration_owner(&state), expected, "provenance of {name}");
        }
        state.links.picked = PrinterChoice::None;
        assert_eq!(printing.calibration_owner(&state), None, "unlinked uses the preset store");
    }

    #[test]
    fn check_setup_id_hashes_effective_slicer_values() {
        use fab_calibrate::{results::names, Results};
        let dir = calibration_dir("id");
        let mut setup = test_calibration_setup();
        let preset = setup.settings.machine.clone();
        let key = |p| CalibrationKey { owner: Some(owner(p)), preset: preset.clone(), filaments: vec!["PLA".into()] };
        let write = |name: &str, flow: f64, owned: bool| {
            let mut r = Results { printer: name.into(), filament: "PLA".into(), ..Default::default() };
            r.values.insert(names::FLOW_RATIO.into(), flow);
            if owned { r.save_owner_in(&dir) } else { r.save_in(&dir) }.unwrap();
        };
        write("printer:P", 0.91, true);
        write("printer:Q", 1.07, true);
        write(&preset, 0.91, false);
        setup.calibration = Arc::new(EffectiveCalibration::resolve_in(&dir, &key("P")));
        let id = setup.id();
        setup.calibration = Arc::new(EffectiveCalibration::resolve_in(&dir, &key("Q")));
        assert_ne!(id, setup.id(), "different effective flow gives different toolpaths");
        setup.calibration = Arc::new(EffectiveCalibration::resolve_in(&dir, &key("P2")));
        assert_eq!(id, setup.id(), "equal flow hashes identically through preset fallback");
        write("printer:Q", 0.85, true);
        setup.calibration = Arc::new(EffectiveCalibration::resolve_in(&dir, &key("P")));
        assert_eq!(id, setup.id(), "saving Q does not change P's slice key");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn check_setup_serves_job_mech_and_coupon_from_effective_arc() {
        use fab_calibrate::results::{names, EffectiveValue, ValueSource};
        let mut setup = test_calibration_setup();
        let mut r = EffectiveResults::default();
        for (name, value) in [(names::FLOW_RATIO, 0.91), (names::C_XY, 0.35), (names::NOZZLE_TEMP, 215.0)] {
            r.values.insert(name.into(), EffectiveValue { value, source: ValueSource::Owner });
        }
        Arc::make_mut(&mut setup.calibration).by_filament.insert("PLA".into(), r);
        let job = setup.job_setup(&Plate::default(), &Machine::dual_nozzle_350()).unwrap();
        assert_eq!(job.filaments[0].values.raw("filament_flow_ratio", 0), "0.910", "the print job consumes effective flow");
        assert_eq!(job.filaments[0].values.raw("nozzle_temperature", 0), "215", "the print job consumes effective temperature");
        assert_eq!(setup.mech_profile().measured.c_xy, Some(0.35), "joint sizing consumes effective clearance");
        let coupon = setup.coupon_setup();
        assert_eq!((coupon.flow_ratio, coupon.nozzle_temp, coupon.c_xy), (0.91, 215.0, 0.35), "coupon generation consumes the same snapshot");
    }

    fn manual_profiles(printing: &mut Printing) -> std::sync::mpsc::Receiver<()> {
        let (wake, rx) = std::sync::mpsc::sync_channel(1);
        printing.profiles_worker = Some(ProfilesWorker { pending: Default::default(), wake });
        rx
    }

    fn drain_cal(printing: &Printing, dir: &Path) -> Vec<PrintEvent> {
        let work = std::mem::take(&mut *printing.profiles_worker.as_ref().unwrap().pending.lock().unwrap());
        let mut events = Vec::new();
        run_calibration_work(dir, work.cal_writes, work.cal_resolve, |e| events.push(e));
        events
    }

    #[test]
    fn calibration_writes_preserve_fifo_order_and_stale_resolves_drop() {
        use fab_calibrate::{Answer, CouponSetup, Step, results::names};
        let dir = calibration_dir("fifo");
        let mut printing = Printing::default();
        let wakes = manual_profiles(&mut printing);
        let mut state = PrintState { settings: test_calibration_setup().settings, ..Default::default() };
        state.links.picked = PrinterChoice::Real("P".into());
        let preset = state.settings.machine.clone();
        let mut steps = Vec::new();
        for (step, n) in [(Step::Clearance, 5), (Step::Flow, 1)] {
            let cs = CouponSetup { flow_ratio: 0.91 / 0.90, ..Default::default() };
            let coupon = Arc::new(fab_calibrate::make(step, &cs).unwrap());
            printing.save_calibration(&mut state, Some(owner("P")), preset.clone(), "PLA".into(), coupon, Answer::Number(n), "2026-01-01".into());
            steps.push(step);
        }
        assert!(wakes.try_recv().is_ok(), "batched writes wake the worker");
        let events = drain_cal(&printing, &dir);
        let saved: Vec<_> = events.iter().filter_map(|e| match e {
            PrintEvent::CalibrationWritten { outcome: CalWriteOutcome::Saved { step, .. } } => Some(*step), _ => None
        }).collect();
        assert_eq!(saved, steps, "every write is acknowledged once, in FIFO order");
        let stale = events.last().unwrap();
        printing.event(&mut state, stale);
        let r = printing.effective_calibration().for_filament("PLA").unwrap();
        assert_eq!(r.get(names::C_XY), Some(0.3), "clearance survives the subsequent flow save");
        assert!((r.get(names::FLOW_RATIO).unwrap() - 0.91).abs() < 1e-9, "flow persisted with clearance");
        state.links.picked = PrinterChoice::Real("Q".into());
        printing.sync_calibration(&mut state);
        for event in drain_cal(&printing, &dir) { printing.event(&mut state, &event); }
        let q = printing.effective_calibration().clone();
        assert_eq!(printing.event(&mut state, stale), PrintOutcome::Unchanged, "stale resolve is discarded");
        assert!(Arc::ptr_eq(&q, printing.effective_calibration()), "Q keeps its resolved snapshot");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn late_answer_after_retarget_writes_captured_owner_and_leaves_active_target_alone() {
        use crate::calibrate::{CalEvent, Calibrate};
        use fab::print::calibrate::CalibrateAction;
        use fab_calibrate::{Results, Step};
        let dir = calibration_dir("late-answer");
        let base = virtual_printer::presets().remove(0);
        let cat = Arc::new(catalog_in(&[], &dir, std::slice::from_ref(&base)).unwrap());
        let mut saved = Saved::default();
        for name in ["P", "Q"] {
            let mut vp = cat.twins[&base.machine_preset_name()].printer.clone();
            vp.configured_for = Some(name.into());
            vp.name = format!("coupon-{name}");
            saved.printers.push(vp);
            saved.disconnected.insert(name.into());
        }
        let mut printing = Printing { catalog: Some(cat), virtuals: Some(Arc::new(saved)), ..Default::default() };
        let _wake = manual_profiles(&mut printing);
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        assert!(printing.link_printer(&mut state, &PrinterChoice::Real("P".into())));
        printing.sync_calibration(&mut state);
        for e in drain_cal(&printing, &dir) { printing.event(&mut state, &e); }
        let mut panel = Calibrate::default();
        let setup = printing.check_setup(&state);
        let (preset, filament) = setup.calibration_names();
        assert!(!filament.is_empty(), "the captured coupon needs a selected filament");
        let CalEvent::Made(made) = CalEvent::make(Step::Clearance, &setup, [1.0; 4]);
        panel.made(&mut state.calibrate, &made);
        assert!(printing.link_printer(&mut state, &PrinterChoice::Real("Q".into())));
        printing.sync_calibration(&mut state);
        for e in drain_cal(&printing, &dir) { printing.event(&mut state, &e); }
        let cube = fleet_plate(&printing);
        let sliced = Arc::new(run_slice(1, &state.settings, printing.catalog.as_ref(), &cube.plate, &cube.machine, "cube").unwrap());
        state.set_preview(sliced.preview.clone());
        state.status = SliceStatus::Done { seconds: 0.0 };
        state.settled = true;
        printing.last = Some(sliced);
        let before = printing.check_setup(&state);
        assert_eq!(before.calibration_names(), (preset.clone(), filament.clone()), "P and Q share a preset and filament");
        let seq = printing.calibration_seq;
        let a = CalibrateAction::Answer { a: 5, b: 0, angle: 0.0 };
        assert!(panel.action(&mut state, &a, &mut printing, [1.0; 4], None));
        for e in drain_cal(&printing, &dir) {
            printing.event(&mut state, &e);
            if let PrintEvent::CalibrationWritten { outcome, .. } = e {
                panel.written(&mut state.calibrate, &outcome, printing.requested_calibration_owner(), &preset, &filament);
            }
        }
        let after = printing.check_setup(&state);
        assert_eq!(Results::load_owner_in(&dir, "printer:P", &filament).values.get("c_xy"), Some(&0.30), "P owns its coupon's answer");
        assert!(!Results::owner_path_in(&dir, "printer:Q", &filament).exists(), "the active printer gets no write");
        assert!(!Results::path_in(&dir, &preset, &filament).exists(), "a captured printer's result leaves the preset alone");
        assert_eq!((after.id(), printing.calibration_seq), (before.id(), seq), "Q keeps its settled key and resolution");
        assert!(state.can_send() && Arc::ptr_eq(&before.calibration, &after.calibration), "Q stays ready on the same calibration");
        assert!(state.calibrate.status.contains("Saved to P"), "the completion identifies the saved coupon's printer: {}", state.calibrate.status);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rebuild_failure_formats_every_typed_kind_without_parsing() {
        let path = std::env::temp_dir().join("fixture_home/project/hinge.cad.splash");
        let full = path.to_str().unwrap();
        let reason = format!("'{full}' is not open in the project");
        let measured = makepad_csg_mech::Measured { c_z_layers: Some(4), ..Default::default() };
        for (file, line, col, id, op, message, prefix) in [
            (full, 6, 3, "", "", reason.as_str(), "script `hinge.cad.splash`:6:3 ("),
            ("", 1, 1, "", "", "cancelled", "project build ("),
            ("", 4, 2, "", "", "bad expression", "project:4:2 ("),
            ("part.cad.splash", 2, 4, "pa", "BrepFillet", "radius is too large", "`pa` (BrepFillet)"),
            ("part.cad.splash", 3, 5, "h", "joint", "eye too thin", "joint `h`"),
        ] {
            let failure = fab_model::eval::Failure { file: file.into(), line, col, id: id.into(), op: op.into(), lost: None, message: message.into() };
            let kind = classify_rebuild_failure(&failure, None, None);
            let expected = match (id, op) {
                ("", _) => RebuildFailureKind::Program { file: (!file.is_empty()).then(|| "hinge.cad.splash".into()), line, col, reason: message.into() },
                (_, "joint") => RebuildFailureKind::Joint { parts: vec![], kind: None, id: id.into(), reason: message.into() },
                _ => RebuildFailureKind::Solid { parts: vec![], id: id.into(), op: op.into(), reason: message.into() },
            };
            assert_eq!(kind, expected, "structured diagnostic for {prefix}");
            let shown = format_rebuild_failure(&redact_rebuild_kind(&kind, &failure, None), &measured, 0.2);
            assert!(shown.starts_with(prefix), "{prefix} must identify the failed step: {shown}");
            for error in [shown, redacted_eval_failure(&failure)] {
                assert!(!error.contains("fixture_home") && !error.contains(full), "external diagnostic must scrub the script path: {error}");
                if file == full { assert!(error.contains("'hinge.cad.splash' is not open in the project")); }
            }
        }
    }

    #[test]
    fn sliced_printability_issues_block_confirm_card_after_slice_gen_clears() {
        let vp = virtual_printer::presets().remove(0);
        let choice = PrinterChoice::Virtual(vp.name.clone());
        let mut printing = Printing::default();
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        state.links.picked = choice.clone();
        printing.install(&mut state, &choice, fab_printer_link::PrinterLink::virtual_printer(setup_of(&vp, None).unwrap()), true);
        state.printers.set(&choice, printing.installed_epoch, Arc::new(fab_printer_link::Snapshot {
            name: vp.title.clone(),
            model: vp.model(),
            status: fab_printer_link::ConnectionStatus::Connected,
            virtual_printer: true,
            state: Arc::new(fab_printer_link::PrinterState {
                storage: Some(true),
                gcode_state: Some("IDLE".into()),
                ..Default::default()
            }),
            ..Default::default()
        }));
        state.confirm_print = Some(PrintConfirm::Filament(PrintTicket {
            printer: choice,
            virtual_printer: true,
            epoch: printing.installed_epoch,
        }));

        let plate = fleet_plate(&printing);
        let sliced = Arc::new(run_slice(1, &state.settings, None, &plate.plate, &plate.machine, "cube").unwrap());
        let island = Arc::new(fab_printability::Report {
            sliced: true,
            issues: vec![fab_printability::Issue {
                kind: "mid_air",
                severity: fab_printability::Severity::Error,
                object: Some("cube".into()),
                at_mm: [0.0; 3],
                footprint: fab_printability::Footprint { min: [0.0; 2], max: [1.0; 2] },
                layer: Some(11),
                layer_to: None,
                measure: 100.0,
                message: "floating island (100.0 mm²)".into(),
                hint: "Add supports or place it on the bed.".into(),
                fix: None,
                area_mm2: 100.0,
                lowest_z: 2.2,
                highest_z: 2.4,
                flags: 0,
            }],
            ..Default::default()
        });

        // 1. Successful Sliced(1) clears slice_gen (so held Export resumes) and arms issues_gen.
        printing.gen = 1;
        printing.slice_gen = Some(1);
        state.status = SliceStatus::Running { progress: 0.5, stage: "Slicing".into() };
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Sliced { gen: 1, result: Ok(sliced.clone()), seconds: 0.1 }),
            PrintOutcome::Target
        );
        assert_eq!(printing.slice_gen, None, "Sliced clears slice_gen so held Export can resume");
        assert_eq!(printing.issues_gen, Some(1), "Sliced arms issues_gen for streaming printability");
        assert!(state.can_send() && state.print_blocker().is_none());

        // 2. In-progress Issues(1) holds the card while slice_gen is None.
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Issues { gen: 1, report: Arc::default(), done: 3, total: 12 }),
            PrintOutcome::Target
        );
        assert_eq!(printing.slice_gen, None);
        assert_eq!(state.print_blocker().as_deref(), Some("Checking printability: layer 3 of 12"));
        assert_eq!(printing.send_blocked(&state).as_deref(), Some("Checking printability: layer 3 of 12"));

        // 3. Completed Issues(1) with mid_air blocks the confirm card while slice_gen is None.
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Issues { gen: 1, report: island.clone(), done: 12, total: 12 }),
            PrintOutcome::Target
        );
        assert_eq!(printing.slice_gen, None);
        let blocked = printing.send_blocked(&state).expect("floating island must block the confirm card");
        assert!(blocked.starts_with("Not printable: floating island") && blocked.contains("on layer 12"), "{blocked}");
        assert_eq!(printing.send_checks(&state, &state.print_options).err().as_deref(), Some(blocked.as_str()));

        // 4. Another generation's Issues is ignored.
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Issues { gen: 2, report: Arc::default(), done: 12, total: 12 }),
            PrintOutcome::Unchanged
        );
        assert_eq!(printing.send_blocked(&state).as_deref(), Some(blocked.as_str()));

        // 5. Plate change invalidates and drops late Issues(1).
        printing.plate_changed(&mut state, &plate);
        state.streamed = None;
        assert_eq!(printing.issues_gen, None);
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Issues { gen: 1, report: island.clone(), done: 12, total: 12 }),
            PrintOutcome::Unchanged
        );
        assert!(state.streamed.is_none(), "late Issues after plate change must be discarded");

        // 6. Replacement slice gen 2 ignores late Issues(1), and stop_slice clears issues_gen.
        printing.gen = 2;
        printing.slice_gen = Some(2);
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Sliced { gen: 2, result: Ok(sliced.clone()), seconds: 0.1 }),
            PrintOutcome::Target
        );
        assert_eq!((printing.slice_gen, printing.issues_gen), (None, Some(2)));
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Issues { gen: 1, report: island.clone(), done: 12, total: 12 }),
            PrintOutcome::Unchanged
        );
        assert!(state.streamed.is_none() && state.print_blocker().is_none(), "gen 1 report cannot poison gen 2");
        printing.stop_slice(&mut state);
        assert_eq!(printing.issues_gen, None);
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Issues { gen: 2, report: island.clone(), done: 12, total: 12 }),
            PrintOutcome::Unchanged
        );
        assert!(state.streamed.is_none(), "late Issues after stop_slice must be discarded");

        // 7. Marking the preview stale or a failed Sliced(4) rejects subsequent Issues.
        printing.gen = 3;
        printing.slice_gen = Some(3);
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Sliced { gen: 3, result: Ok(sliced), seconds: 0.1 }),
            PrintOutcome::Target
        );
        Printing::mark_shown_slice_stale(&mut state);
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Issues { gen: 3, report: island.clone(), done: 12, total: 12 }),
            PrintOutcome::Unchanged
        );
        assert!(state.streamed.is_none(), "stale preview ignores late Issues");

        printing.gen = 4;
        printing.slice_gen = Some(4);
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Sliced { gen: 4, result: Err("slice failed".into()), seconds: 0.1 }),
            PrintOutcome::Target
        );
        assert_eq!((printing.slice_gen, printing.issues_gen), (None, None));
        assert_eq!(
            printing.event(&mut state, &PrintEvent::Issues { gen: 4, report: island, done: 12, total: 12 }),
            PrintOutcome::Unchanged
        );
        assert!(state.streamed.is_none());
    }

    #[test]
    fn confirm_card_precedence_prefers_calibration_error_over_stale_overlap_and_respects_hold() {
        let vp = virtual_printer::presets().remove(0);
        let choice = PrinterChoice::Virtual(vp.name.clone());
        let snapshot = fab_printer_link::Snapshot { name: vp.title.clone(), virtual_printer: true, ..Default::default() };
        let mut printing = Printing::default();
        let mut p = PrintState::default();
        p.links.picked = choice.clone();
        printing.install(&mut p, &choice, fab_printer_link::PrinterLink::virtual_printer(setup_of(&vp, None).unwrap()), true);
        p.confirm_print = Some(PrintConfirm::Filament(PrintTicket { printer: choice, virtual_printer: true, epoch: printing.installed_epoch }));
        p.stale = true;
        Arc::make_mut(&mut p.printability).issues.push(fab_printability::Issue {
            kind: "overlap", severity: fab_printability::Severity::Error, object: None, at_mm: [0.0; 3],
            footprint: fab_printability::Footprint { min: [0.0; 2], max: [1.0; 2] },
            layer: Some(1), layer_to: None, measure: 1.0, message: "Two bodies overlap".into(),
            hint: "Move them apart.".into(), fix: None, area_mm2: 1.0, lowest_z: 0.0, highest_z: 0.2, flags: 0,
        });
        assert!(p.print_blocker().unwrap().contains("overlap"), "the stale plate has its own refusal");
        let failed = "The hinge cannot rebuild at the measured Z gap.";
        p.calibration_error = Some(failed.into());
        assert_eq!(printing.send_checks(&p, &p.print_options).err().as_deref(), Some(failed), "admission gives the current rebuild failure");
        assert_eq!(printing.send_blocked(&p).as_deref(), Some(failed), "the card shows the same failure");
        assert!(panel::confirm_question(&p, &snapshot, false).0.contains("failed to rebuild"), "the question identifies calibration");
        assert!(panel::slice_status(&p).0.contains(failed), "the status explains how the rebuild failed");
        let _wake = manual_profiles(&mut printing);
        printing.sync_calibration(&mut p);
        p.calibration_error = Some(failed.into());
        assert!(p.calibration_pending, "recovery waits on a real profiles request");
        assert_eq!(printing.send_checks(&p, &p.print_options).err().as_deref(), Some(SLICE_NOT_READY), "admission waits for recovery");
        assert_eq!(printing.send_blocked(&p), None, "the card has no refusal during recovery");
        for text in [panel::confirm_question(&p, &snapshot, false).0, panel::slice_status(&p).0] {
            assert!(text.contains(LOADING_CALIBRATION) && !text.contains(failed) && !text.contains("overlap"), "the hold has one reason: {text}");
        }
        printing.action(&mut p, &PrintAction::AskPrint(true), None);
        assert!(printing.reask == Some(false) && printing.slice_asked(), "held Print survives leaving Sliced view");
        printing.action(&mut p, &PrintAction::AskPrint(false), None);
        assert!(printing.reask.is_none() && !printing.slice_asked(), "closing the Print card releases a held Print wait");
        printing.action(&mut p, &PrintAction::Export, None);
        printing.action(&mut p, &PrintAction::AskPrint(false), None);
        assert!(printing.reask == Some(true) && printing.slice_asked(), "closing the Print card keeps an independent held Export");
        printing.fleet.clear();
        assert_eq!(printing.send_blocked(&p).as_deref(), Some(STALE_TICKET), "a retired ticket is stale");
        assert_eq!(printing.send_checks(&p, &p.print_options).err().as_deref(), Some("No printer is linked."), "a direct admission needs a linked printer");
    }

    const COMPACT_HINGE: &str = r#"use mod.model.*
use mod.fab.*
let m = mod.model
let a = m.box({size: [6mm 2.6mm 6mm] at: [0 1.3mm 0]})
let b = m.box({size: [6mm 2.6mm 6mm] at: [10mm 1.3mm 0]})
let pa = m.union(a, m.cylinder({radius: 3.4mm height: 2.6mm at: [5mm 1.3mm 0]}))
let pb = m.union(b, m.cylinder({radius: 3.4mm height: 2.6mm at: [5mm 1.3mm 0]}))
let h = m.hinge(pa, pb, {at: [5mm 0 0] plate: 0.4mm})
object(pa, name: "Probe")
"#;

    fn copy_done(d: &crate::model_host::Done) -> crate::model_host::Done {
        crate::model_host::Done {
            print_setup_seq: d.print_setup_seq, print_setup_failure: d.print_setup_failure.clone(),
            person: d.person.clone(), id: d.id, ok: d.ok, text: d.text.clone(), images: d.images.clone(),
            review: Default::default(), update: d.update.clone(), status: d.status.clone(), model_changed: d.model_changed,
            check_slice: d.check_slice.clone(), source_files: d.source_files.clone(), source_problem: d.source_problem.clone(),
            capped: d.capped.clone(),
            measures: d.measures.clone(),
            hover_surface: d.hover_surface.clone(),
        }
    }

    struct CalibrationFleet {
        app: crate::App,
        fleet: FleetRuntime,
        done: std::sync::mpsc::Receiver<crate::model_host::Done>,
        _wake: std::sync::mpsc::Receiver<()>,
        dir: PathBuf,
        dirs: Arc<crate::dirs::FabDirs>,
        last_setup_seq: Option<u64>,
        coupons: Vec<(fab_calibrate::Step, fab_calibrate::CouponSetup, Arc<fab_calibrate::Coupon>)>,
    }

    impl CalibrationFleet {
        fn new(dir: PathBuf) -> Self {
            let (host_tx, done) = std::sync::mpsc::channel();
            let (tx, events) = std::sync::mpsc::channel();
            // Initialise the process-wide slice pool before the real Cx owns worker actions.
            crate::live_slice::init_for_tests();
            let mut runtime = super::slice_bench::SliceRuntime::with_events(move |event| {
                if let Event::Actions(actions) = event {
                    for a in actions {
                        if let Some(crate::model_host::HostAction::Done(d)) = a.downcast_ref() {
                            host_tx.send(copy_done(d)).unwrap();
                        }
                        if let Some(e) = a.downcast_ref::<PrintEvent>() { tx.send(e.clone()).unwrap(); }
                    }
                }
            });
            runtime.withhold_paint();
            let dirs = Arc::new(crate::dirs::FabDirs::under(&dir));
            let mut app = runtime.cx.with_vm(crate::App::script_new);
            app.dirs = dirs.clone();
            app.host = Some(crate::model_host::ModelHost::start_in(&runtime.cx, false, &dirs));
            let base = virtual_printer::presets().remove(0);
            let cat = Arc::new(catalog_in(&[], &dir, std::slice::from_ref(&base)).unwrap());
            let mut saved = Saved::default();
            for name in ["P", "Q"] {
                let mut twin = cat.twins[&base.machine_preset_name()].printer.clone();
                twin.name = format!("fixture-{name}");
                twin.configured_for = Some(name.into());
                saved.disconnected.insert(name.into());
                saved.printers.push(twin);
            }
            app.printing = Printing { dirs: dirs.clone(), catalog: Some(cat), virtuals: Some(Arc::new(saved)), ..Default::default() };
            app.state.print.settings = defaults_settings();
            let _wake = manual_profiles(&mut app.printing);
            let p = PrinterChoice::Real("P".into());
            let q = PrinterChoice::Real("Q".into());
            assert!(app.printing.link_printer(&mut app.state.print, &p));
            app.printing.ensure_link(&mut app.state.print, &q).unwrap();
            wait_for("both configured printers' stock", || {
                app.printing.poll_printer(&mut app.state.print);
                [&p, &q].into_iter().all(|id| app.state.print.printer_of(id)
                    .is_some_and(|report| report.state.trays().next().is_some()))
            });
            app.printing.sync_calibration(&mut app.state.print);
            for e in drain_cal(&app.printing, &dirs.calibration) { app.printing.event(&mut app.state.print, &e); }
            let mut f = Self { app, fleet: FleetRuntime { runtime, events }, done, _wake, dir, dirs, last_setup_seq: None, coupons: Vec::new() };
            f.app.push_print_setup();
            f
        }

        #[track_caller]
        fn deliver(&mut self, wanted: impl Fn(&crate::model_host::Done) -> bool) -> crate::model_host::Done {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                while let Ok(d) = self.done.try_recv() {
                    if d.print_setup_seq.is_some() {
                        self.last_setup_seq = d.print_setup_seq;
                    }
                    let hit = wanted(&d);
                    self.app.handle_actions(&mut self.fleet.runtime.cx, &[Box::new(crate::model_host::HostAction::Done(Box::new(copy_done(&d))))]);
                    if hit { return d; }
                }
                assert!(std::time::Instant::now() < deadline, "model worker did not deliver the requested completion (seq {}, waiting {}, gate {:?})", self.app.printing.print_setup_seq(), self.app.printing.calibration_pending(), self.app.plate.as_ref().and_then(|p|self.app.printing.plate_gate(&self.app.state.print, p)));
                self.fleet.runtime.turn();
            }
        }

        #[track_caller]
        fn take_setup(&mut self) -> crate::model_host::Done {
            let seq = self.app.printing.print_setup_seq();
            self.deliver(|d| d.print_setup_seq == Some(seq))
        }

        fn open(&mut self, path: PathBuf) -> crate::model_host::Done {
            let id = self.app.host.as_mut().unwrap().open(path, None);
            self.deliver(|d| d.id == id)
        }

        fn resolve(&mut self) {
            for e in drain_cal(&self.app.printing, &self.dirs.calibration) {
                if let PrintEvent::CalibrationWritten { outcome, .. } = &e {
                    match outcome {
                        CalWriteOutcome::Saved { owner, preset, filament, step, values } => {
                            assert!(!preset.is_empty() && !filament.is_empty() && !values.is_empty(), "saved {} under {:?} / {preset} / {filament}", step.title(), owner);
                        }
                        CalWriteOutcome::Cleared { owner, preset, step, has_preset_fallback } => {
                            assert!(!preset.is_empty() && (owner.is_some() || !has_preset_fallback), "cleared {} from the captured target", step.title());
                        }
                        CalWriteOutcome::Failed(error) => panic!("calibration write failed: {error}"),
                    }
                }
                self.app.handle_actions(&mut self.fleet.runtime.cx, &[Box::new(e)]);
            }
        }

        fn save(&mut self, target: &str, step: fab_calibrate::Step, n: usize) {
            let setup = self.app.printing.check_setup(&self.app.state.print);
            let (preset, filament) = setup.calibration_names();
            let cs = setup.coupon_setup();
            let coupon = match self.coupons.iter().find(|(s, c, _)| *s == step && *c == cs) {
                Some((_, _, coupon)) => coupon.clone(),
                None => {
                    let coupon = Arc::new(fab_calibrate::make(step, &cs).unwrap());
                    self.coupons.push((step, cs, coupon.clone()));
                    coupon
                }
            };
            self.app.printing.save_calibration(&mut self.app.state.print, Some(owner(target)), preset, filament, coupon,
                fab_calibrate::Answer::Number(n), "2026-01-01".into());
        }

        fn press(&mut self, action: PrintAction) {
            self.app.handle_actions(&mut self.fleet.runtime.cx, &[Box::new(action)]);
        }

        fn card(&mut self) -> PrintAction {
            self.press(PrintAction::AskPrint(true));
            let p = &mut self.app.state.print;
            p.print_options.plate_clear = true;
            let Some(PrintConfirm::Filament(ticket)) = &p.confirm_print else { panic!("Print opens the target filament card") };
            PrintAction::SendToPrinter { ticket: ticket.clone(), preview: p.preview.as_ref().unwrap().id }
        }

        fn check_hold(&mut self, start: &PrintAction, attempts: u64, gen: u64, stage: &str) {
            self.press(PrintAction::AskPrint(true));
            self.press(start.clone());
            self.press(PrintAction::Export);
            let app = &mut self.app;
            let state = &mut app.state.print;
            assert!(app.printing.last_attempt == attempts && app.printing.packaging.is_empty() && state.sending.is_empty() && app.printing.gen == gen,
                "no old package started while {stage}");
            assert!(!state.can_send(), "the settled plate cannot send while {stage}");
            assert!(state.settled && !state.stale && state.confirm_print.is_some(), "waiting preserves the reviewed slice and card");
            assert_eq!(state.calibration_pending, stage == LOADING_CALIBRATION, "profiles worker stage");
            assert_eq!(state.calibration_plate_pending, stage == UPDATING_CALIBRATION_PLATE, "model worker stage");
            assert!(!app.printing.confirm_slice(state, app.plate.as_ref()), "confirm waits without reslicing");
            assert_eq!(app.printing.send_blocked(state), None, "waiting is not a refusal");
            assert_eq!(state.export, ExportStatus::Exporting, "export stays held");
            let snap = state.printer_of(&state.links.picked).unwrap();
            assert!(panel::confirm_question(state, snap, false).0.contains(stage), "card names {stage}");
            assert_eq!(panel::export_line(state), Some((format!("Exporting · {stage}…"), false)), "export names {stage}");
        }
        fn clear(&mut self, step: fab_calibrate::Step) {
            self.app.printing.clear_calibration(&mut self.app.state.print, step);
            self.resolve();
        }

        fn receive_slice(&mut self) -> Arc<Sliced> {
            let gen = self.app.printing.slice_gen.expect("a fresh slice must have started");
            let event = self.fleet.next(|e| matches!(e, PrintEvent::Sliced { gen: g, .. } if *g == gen));
            self.app.handle_actions(&mut self.fleet.runtime.cx, &[Box::new(event)]);
            assert!(self.app.state.print.can_send(), "the new slice must settle: {:?}", self.app.state.print.status);
            self.app.printing.last.clone().unwrap()
        }

        fn finish_packages(&mut self) {
            while !self.app.printing.packaging.is_empty() {
                let event = self.fleet.next(|e| matches!(e, PrintEvent::Packaged { .. }));
                self.app.handle_actions(&mut self.fleet.runtime.cx, &[Box::new(event)]);
            }
        }

        fn exported(&mut self, slice: &Arc<Sliced>) -> PathBuf {
            assert!(self.app.printing.packaging.iter().any(|p| matches!(p.to, PackageFor::File(_)) && Arc::ptr_eq(&p.sliced, slice)),
                "Export packages the expected settled geometry");
            self.finish_packages();
            let ExportStatus::Written(path) = &self.app.state.print.export else { panic!("Export did not finish: {:?}", self.app.state.print.export) };
            assert!(path.metadata().unwrap().len() > 0, "Export wrote a nonempty package");
            path.clone()
        }

        fn fresh_export(&mut self) -> Arc<Sliced> {
            self.press(PrintAction::Export);
            let slice = if self.app.printing.slice_gen.is_some() { self.receive_slice() } else { self.app.printing.last.clone().unwrap() };
            self.exported(&slice);
            slice
        }

        fn cancel_printer(&mut self) {
            let id = self.app.state.print.sending.first().expect("Start print admitted a package").job.clone();
            self.press(PrintAction::CancelSend(id));
            self.finish_packages();
        }

        fn settle(&mut self) {
            // Opening a plate discovers its colours, resolves its filament and submits its mapping.
            // Dispatch those real worker completions before asking for the first print.
            self.resolve();
            while self.app.printing.plate_gate(&self.app.state.print, self.app.plate.as_deref().unwrap()).is_some() {
                self.deliver(|d| d.update.is_some());
                self.resolve();
            }
            // Wait for any in-flight PrintSetup on the same strand before recording a settled baseline.
            if self.last_setup_seq != Some(self.app.printing.print_setup_seq()) {
                let setup = self.take_setup();
                assert!(setup.ok, "baseline model setup succeeds: {}", setup.text);
            }
            let ev = self.app.plate.clone().unwrap();
            self.fleet.settle(&mut self.app.printing, &mut self.app.state.print, &ev);
        }
    }

    #[test]
    fn calibration_end_to_end_guards() {
        let home = calibration_dir("calibration_end_to_end_guards");
        {
            let mut f = CalibrationFleet::new(home.clone());
            phase_1_saved_plate(&mut f);
            phase_2_hinge_clearance(&mut f);
            phase_3_hinge_failure_and_recovery(&mut f);
            phase_4_navigation_and_box(&mut f);
            phase_5_machine_failures(&mut f);
            f.finish_packages();
            crate::live_slice::wait_idle();
        }
        std::fs::remove_dir_all(&home).unwrap();
    }

    fn assert_hinge_size(ev: &Evaluated, expected_layers: u32, expected_eye: f64, phase: &str) {
        let makepad_csg_mech::JointGeom::Hinge { s0, s1, t_plate, c_z, .. } = &ev.mech[0].plan.joints[0] else {
            panic!("{phase}: expected the calibrated hinge");
        };
        let thickness = s1 - s0;
        let eye = thickness - 2.0 * (t_plate + c_z);
        assert!((eye - expected_eye).abs() < 1e-6 && (thickness / ev.profile.layer - f64::from(expected_layers)).abs() < 1e-5,
            "{phase}: thickness {thickness:.2} mm, plates {t_plate:.2} mm, axial gap {c_z:.2} mm, eye {eye:.2} mm, layer height {:.2} mm", ev.profile.layer);
    }

    fn phase_1_saved_plate(f: &mut CalibrationFleet) {
        let model = fab_model::FabModel::with_script("hinge", "hinge.cad.splash", COMPACT_HINGE);
        let path = f.dir.join("hinge.fab.splash");
        fab_model::project::save(&model, &path).unwrap();
        let open = f.open(path);
        assert!(open.ok, "Phase 1: saved hinge opens: {}", open.text);
        f.settle();
        assert!(f.app.state.print.errors_text().is_none(), "Phase 1: compact hinge has no baseline printability error: {:?}", f.app.state.print.errors_text());
        let app = &mut f.app;
        let gen = app.printing.gen;
        let before = app.plate.clone().unwrap();
        assert_hinge_size(&before, 13, 1.00, "Phase 1 default geometry");
        let slice = app.printing.last.clone().unwrap();
        let revisions = crate::live_slice::revisions();
        assert_eq!(gen, 1, "Phase 1: the first open creates one slice");
        assert!(app.state.print.can_send(), "Phase 1: first open settles");
        let original_parts: Vec<_> = before.plate.parts.iter().map(|p| (&p.object, &p.name)).collect();
        let id = app.host.as_mut().unwrap().reload();
        let reload = f.deliver(|d| d.id == id);
        assert!(reload.ok, "Phase 1: saved hinge reloads: {}", reload.text);
        let after = f.app.plate.as_ref().unwrap();
        assert_eq!((after.content, crate::live_slice::plate_id(after)), (before.content, crate::live_slice::plate_id(&before)), "Phase 1: disk rebuild preserves printable geometry: profiles {:?} -> {:?}, parts {:?} -> {:?}, mapping equal {}", before.profile, after.profile, original_parts,
            after.plate.parts.iter().map(|p| (&p.object, &p.name)).collect::<Vec<_>>(), before.mapped == after.mapped);
        assert_eq!(f.app.printing.gen, gen, "Phase 1: identical disk rebuild starts zero slices");
        assert!(f.app.state.print.can_send() && Arc::ptr_eq(f.app.printing.last.as_ref().unwrap(), &slice), "Phase 1: the settled package remains usable");
        assert_eq!(crate::live_slice::revisions(), revisions, "Phase 1: no-op rebuild leaves the engine revisions unchanged");
        f.app.push_print_setup();
        assert!(f.take_setup().ok, "Phase 1: no-op setup completes");
        assert_eq!(f.app.printing.gen, gen, "Phase 1: no-op setup starts zero slices");
        assert!(f.app.state.print.can_send(), "Phase 1: no-op setup preserves the settled plate");
    }

    fn phase_2_hinge_clearance(f: &mut CalibrationFleet) {
        use fab_calibrate::Step;
        let old = f.app.plate.clone().unwrap();
        assert_eq!(old.profile.measured.c_xy, None, "Phase 2: hinge starts with default radial clearance");
        let old_slice = f.app.printing.last.clone().unwrap();
        let start = f.card();
        let attempts = f.app.printing.last_attempt;
        let gen = f.app.printing.gen;
        f.save("P", Step::Clearance, 5);
        f.check_hold(&start, attempts, gen, LOADING_CALIBRATION);
        f.resolve();
        f.check_hold(&start, attempts, gen, UPDATING_CALIBRATION_PLATE);
        assert!(f.take_setup().ok, "Phase 2: hinge rebuild completes");
        let ev = f.app.plate.as_ref().unwrap();
        assert_eq!(ev.profile.measured.c_xy, Some(0.30), "Phase 2: rebuilt hinge uses the measured radial clearance");
        assert_ne!(ev.content, old.content, "Phase 2: post-joint node keys distinguish the new hinge");
        assert_ne!(crate::live_slice::plate_id(ev), crate::live_slice::plate_id(&old), "Phase 2: changed geometry changes the plate id");
        assert_eq!(f.app.printing.last_attempt, attempts, "Phase 2: changed geometry drops the held start and export waits for the new slice");
        assert!(f.app.state.print.sending.is_empty() && f.app.printing.gen > gen && f.app.printing.export_waits, "Phase 2: Export waits for the new generation and Start stays held back");
        assert_eq!(f.app.state.print.print_blocked.get(&f.app.state.print.links.picked), Some(STALE_PREVIEW), "Phase 2: old preview is refused");
        let new = f.receive_slice();
        assert_ne!(new.preview.id, old_slice.preview.id, "Phase 2: replacement preview has a new id");
        assert_ne!(new.settled.gcode.text().unwrap(), old_slice.settled.gcode.text().unwrap(), "Phase 2: joint clearance changes the sliced hinge");
        f.exported(&new);
        f.app.sync_confirm_card();
        assert!(f.app.state.print.send_blocked.is_none(), "Phase 2: replacement slice enables Start print");
        f.press(start);
        assert!(f.app.state.print.sending.is_empty() && f.app.printing.packaging.is_empty(), "Phase 2: a press carrying the old hinge preview cannot package");
        let start = f.card();
        f.press(start);
        assert!(f.app.printing.packaging.iter().any(|p| matches!(p.to, PackageFor::Printer(_)) && Arc::ptr_eq(&p.sliced, &new)), "Phase 2: the fresh Start packages the new hinge");
        f.cancel_printer();
    }

    fn phase_3_hinge_failure_and_recovery(f: &mut CalibrationFleet) {
        use fab_calibrate::Step;
        assert!(f.app.state.print.can_send(), "Phase 3: Phase 2's settled hinge is ready");
        let start = f.card();
        let gen = f.app.printing.gen;
        let attempt = f.app.printing.last_attempt;
        let before = f.app.plate.clone().unwrap();
        let old_slice = f.app.printing.last.clone().unwrap();
        assert_eq!(before.profile.measured.c_z_layers, None, "Phase 3: baseline hinge uses the default Z gap");
        f.save("P", Step::ZGap, 4);
        f.check_hold(&start, attempt, gen, LOADING_CALIBRATION);
        f.resolve();
        assert!(f.app.state.print.calibration_plate_pending, "Phase 3: Z gap must reach the model worker before releasing held operations");
        let d = f.take_setup();
        f.app.sync_confirm_card();
        assert!(!d.ok && d.update.is_none() && d.print_setup_seq == Some(f.app.printing.print_setup_seq()), "Phase 3: the active rebuild failed without replacing the plate");
        let Some(crate::model_host::PrintSetupFailure::Eval(raw)) = &d.print_setup_failure else {
            panic!("expected typed hinge failure, got {:?}: {}", d.print_setup_failure, d.text);
        };
        assert_eq!((&*raw.id, &*raw.op), ("h", "joint"), "Phase 3: the model worker identifies the failed joint");
        assert!(raw.message.contains("2.60 mm along the pin leaves an eye of 0.20 mm (plates 0.40, gaps 0.80)"), "Phase 3: the four-layer gap leaves a 0.20 mm eye: {}", raw.message);
        let recorded = f.app.printing.profile_rebuild_error.as_ref().expect("the app retains the typed failure");
        assert_eq!(recorded.kind, RebuildFailureKind::Joint { parts: vec!["Probe pa".into(), "Probe pb".into()], kind: Some("hinge"), id: "h".into(),
            reason: raw.message.lines().next().unwrap().trim().into() }, "Phase 3: typed failure identifies the affected printed part");
        assert_eq!(recorded.source, raw.clone(), "Phase 3: typed failure retains the evaluator diagnostic");
        assert_eq!(recorded.measured.c_z_layers, Some(4), "Phase 3: the typed failure retains the four-layer gap");
        assert!((recorded.layer - 0.20).abs() < 1e-6, "Phase 3: the diagnostic uses the active layer height");
        let state = &f.app.state.print;
        let err = state.calibration_error.as_ref().expect("the person can see why the rebuild failed");
        assert!(err.contains("Z gap 4 layers") && err.contains("0.80 mm") && !err.contains('\n'), "Phase 3: the diagnostic includes the axial gap on a single line");
        assert_eq!(state.send_blocked.as_ref(), Some(err), "Phase 3: the confirm card explains the failed rebuild");
        assert!(panel::confirm_question(state, state.target_printer().unwrap(), false).0.contains("failed to rebuild for this calibration"), "Phase 3: the question explains the failed rebuild");
        let status = panel::slice_status(state).0;
        assert!(status.starts_with("Export failed — calibration rebuild failed:") && status.contains("Probe pa") && status.contains("Z gap 4 layers"), "Phase 3: {status}");
        assert!(panel::export_line(state).is_some_and(|(s, error)| error && s.starts_with("Export failed:") && s.contains("Probe pb") && s.contains("Z gap 4 layers")), "Phase 3: Export shows the affected part and gap");
        let blocked = |app: &crate::App| {
            assert_eq!(app.printing.gen, gen, "Phase 3: a failed profile may never slice the old hinge");
            assert_eq!(app.printing.last_attempt, attempt, "Phase 3: a failed profile may never package the old hinge");
            let p = &app.state.print;
            assert!(p.sending.is_empty() && !p.can_send() && p.calibration_error.is_some() && !p.calibration_plate_pending, "Phase 3: failed geometry blocks admission with no work in flight");
            assert!(matches!(p.status, SliceStatus::Failed(_)) && matches!(p.export, ExportStatus::Failed(_)), "Phase 3: slice and export retain the failure");
        };
        blocked(&f.app);
        f.app.slice_view_follow(&mut f.fleet.runtime.cx);
        blocked(&f.app);
        for action in [PrintAction::Export, PrintAction::Slice, PrintAction::AskPrint(true), start] {
            f.press(action);
            blocked(&f.app);
        }
        f.app.request_reslice();
        blocked(&f.app);
        f.app.printing.live_input(&mut f.app.state.print, f.app.plate.as_ref(), Arc::from([]), None);
        blocked(&f.app);
        f.app.printing.confirm_slice(&mut f.app.state.print, f.app.plate.as_ref());
        blocked(&f.app);
        f.press(PrintAction::SetPlate("High Temp Plate".into()));
        let retry = f.take_setup();
        assert!(!retry.ok && retry.update.is_none(), "Phase 3: retry must rebuild even though its profile already matches");
        assert!(matches!(&retry.print_setup_failure, Some(crate::model_host::PrintSetupFailure::Eval(e)) if e.id == "h" && e.op == "joint"), "Phase 3: the retry preserves the typed joint failure");
        f.save("P", Step::Flow, 1);
        f.resolve();
        assert!(f.app.state.print.calibration_error.is_some() && !f.app.state.print.calibration_plate_pending, "Phase 3: Flow alone cannot repair hinge geometry");
        assert_eq!(f.app.printing.gen, gen, "Phase 3: a Flow-only write starts no slice");

        f.save("P", Step::ZGap, 1);
        f.resolve();
        f.app.handle_actions(&mut f.fleet.runtime.cx, &[Box::new(crate::model_host::HostAction::Done(Box::new(copy_done(&retry))))]);
        assert!(f.app.state.print.calibration_error.is_none() && f.app.state.print.calibration_plate_pending, "Phase 3: an older failed completion cannot poison the corrected gap");
        let corrected_setup = f.take_setup();
        assert!(corrected_setup.ok, "Phase 3: one gap layer rebuilds the hinge: {}", corrected_setup.text);
        let ev = f.app.plate.as_ref().unwrap();
        assert_hinge_size(ev, 13, 1.40, "Phase 3 corrected Z gap");
        assert_eq!(ev.profile.measured.c_z_layers, Some(1), "Phase 3: the corrected profile uses one layer");
        assert_ne!(ev.content, before.content, "Phase 3: the corrected gap changes the geometry");
        assert!(f.app.printing.profile_rebuild_error.is_none(), "Phase 3: correcting the gap releases the typed failure");
        let corrected = f.fresh_export();
        assert_ne!(old_slice.settled.gcode.text().unwrap(), corrected.settled.gcode.text().unwrap(), "Phase 3: the corrected eye changes the exported G-code");
        let assert_recovered = |f: &CalibrationFleet| {
            let p = &f.app.state.print;
            assert!(p.calibration_error.is_none() && !p.calibration_plate_pending && f.app.printing.profile_rebuild_error.is_none()
                && f.app.printing.plate_gate(p, f.app.plate.as_ref().unwrap()).is_none(), "Phase 3: the rebuilt plate is ready");
        };
        let fail_again = |f: &mut CalibrationFleet| {
            f.save("P", Step::ZGap, 4);
            f.resolve();
            assert!(!f.take_setup().ok && f.app.state.print.calibration_error.is_some(), "Phase 3: four gap layers fail on the thin hinge");
        };
        fail_again(f);
        f.clear(Step::ZGap);
        assert!(f.take_setup().ok && f.app.plate.as_ref().unwrap().profile.measured.c_z_layers.is_none(), "Phase 3: clearing the gap restores defaults");
        assert!(f.app.printing.profile_rebuild_error.is_none(), "Phase 3: clearing the gap releases the typed failure");
        assert_recovered(f);

        // Recovery D: retarget to Q while P's four-layer gap fails on the 2.6 mm hinge.
        fail_again(f);
        let owner = EditOwner::new(PrinterScope::Target, &f.app.state.print);
        f.press(PrintAction::LinkPrinter(owner, PrinterChoice::Real("Q".into())));
        assert!(f.app.state.print.calibration_pending && f.app.state.print.calibration_error.is_none(), "Phase 3: Q starts with its own calibration");
        f.resolve();
        let q_setup = f.take_setup();
        assert!(q_setup.ok && f.app.plate.as_ref().unwrap().profile.measured == Default::default(), "Phase 3: Q builds with its own default profile: {}", q_setup.text);
        assert!(f.app.printing.profile_rebuild_error.is_none(), "Phase 3: retarget releases P's failed calibration");
        assert_recovered(f);
        f.press(PrintAction::Export);
        assert!(f.app.printing.slice_gen.is_some(), "Phase 3: Q can start exporting its recovered plate");
        f.app.printing.stop_slice(&mut f.app.state.print);

        // Returning to P reproduces P's persisted four-layer gap failure without rebuilding a throwaway baseline.
        let owner = EditOwner::new(PrinterScope::Target, &f.app.state.print);
        f.press(PrintAction::LinkPrinter(owner, PrinterChoice::Real("P".into())));
        f.resolve();
        assert!(!f.take_setup().ok && f.app.state.print.calibration_error.is_some(), "Phase 3: returning to P reproduces its four-layer failure");

        // Recovery C: editing the model to 3.2 mm recovers under P's four-layer gap.
        let id = f.app.host.as_mut().unwrap().set_source("hinge.cad.splash".into(), COMPACT_HINGE.replace("2.6mm", "3.2mm").replace("1.3mm", "1.6mm"));
        let thick = f.deliver(|d| d.id == id);
        assert!(thick.ok && f.app.plate.as_ref().unwrap().profile.measured.c_z_layers == Some(4), "Phase 3: a thicker part builds at four layers: {}", thick.text);
        assert_hinge_size(f.app.plate.as_ref().unwrap(), 16, 0.80, "Phase 3 thicker edit");
        assert!(f.app.printing.profile_rebuild_error.is_none(), "Phase 3: editing the model recovers without changing calibration");
        assert_recovered(f);

        // Plate switch under P's four-layer gap: beta builds cleanly and stays on the bed when reopening the 2.6 mm hinge fails.
        let beta = f.dir.join("beta.cad.splash");
        std::fs::write(&beta, "use mod.fab.*\nobject(mod.model.box({size: [1.2mm 0.2mm 1.2mm]}))").unwrap();
        assert!(f.open(beta).ok && f.app.state.print.calibration_error.is_none(), "Phase 3: another plate builds under the failed hinge's calibration");
        let path = f.dir.join("hinge.fab.splash");
        assert!(!f.open(path).ok, "Phase 3: opening the thin hinge at four layers refuses its old geometry");
    }

    fn phase_4_navigation_and_box(f: &mut CalibrationFleet) {
        use fab_calibrate::Step;
        while f.fleet.events.try_recv().is_ok() {}
        for step in [Step::Clearance, Step::ZGap, Step::Flow] {
            f.app.printing.clear_calibration(&mut f.app.state.print, step);
        }
        f.resolve();
        f.press(PrintAction::SetPlate("Textured PEI Plate".into()));
        f.settle();
        let seq = f.app.printing.calibration_seq;
        let original = f.app.printing.check_setup(&f.app.state.print);
        for shown in [Some(PrinterChoice::Real("Q".into())), None] {
            f.press(PrintAction::ShowPrinter(shown));
            let p = f.app.state.print.links.picked.clone();
            fab::print::follow::reported(&mut f.app.state.print, &p, 5.0);
            let app = &mut f.app;
            assert!(!app.printing.sync_calibration(&mut app.state.print), "Phase 4: an unchanged target report requires no resolution");
            assert_eq!(app.printing.calibration_seq, seq, "Phase 4: navigation and reports never queue a calibration read");
            let current = app.printing.check_setup(&app.state.print);
            assert_eq!(current.calibration_owner(), Some(&owner("P")), "Phase 4: the target owns the calibration");
            assert_eq!(app.state.print.calibrate.owner_id.as_deref(), Some("printer:P"), "Phase 4: the calibration panel stays on the target");
            assert_eq!(current.id(), original.id(), "Phase 4: showing another printer preserves the settled setup");
            assert!(Arc::ptr_eq(&current.calibration, &original.calibration), "Phase 4: the immutable snapshot is retained");
        }
        let start = f.card();
        let id = f.app.printing.check_setup(&f.app.state.print).id();
        let seq = f.app.printing.calibration_seq;
        let original_gen = f.app.printing.gen;
        let original_slice = f.app.printing.last.clone().unwrap();
        f.save("Q", fab_calibrate::Step::Flow, 1);
        assert!(!f.app.state.print.calibration_pending && f.app.state.print.can_send(), "Phase 4: Q's save leaves P ready immediately");
        f.press(PrintAction::AskPrint(true));
        assert_eq!(f.app.printing.send_blocked(&f.app.state.print), None, "Phase 4: Q's queued write leaves P's card ready");
        f.press(PrintAction::Export);
        f.exported(&original_slice);
        f.press(start);
        assert!(f.app.printing.packaging.iter().any(|p| matches!(p.to, PackageFor::Printer(_)) && Arc::ptr_eq(&p.sliced, &original_slice)),
            "Phase 4: P starts the reviewed package while Q's write is queued");
        f.cancel_printer();
        f.resolve();
        let (_, filament) = f.app.printing.check_setup(&f.app.state.print).calibration_names();
        assert_eq!(fab_calibrate::Results::load_owner_in(&f.dirs.calibration, &owner("Q").id, &filament).get(fab_calibrate::results::names::FLOW_RATIO), Some(0.90), "Phase 4: Q owns its flow answer");
        assert_eq!(f.app.printing.gen, original_gen, "Phase 4: P's slice stays settled through Q's write");
        let start = f.card();
        assert_eq!(f.app.printing.calibration_seq, seq, "Phase 4: Q's save never resolves P again");
        assert_eq!(f.app.printing.check_setup(&f.app.state.print).id(), id, "Phase 4: Q's flow leaves P's slice key unchanged");
        let attempts = f.app.printing.last_attempt;
        let gen = f.app.printing.gen;
        let sliced = f.app.printing.last.as_ref().unwrap().clone();
        let plate_id = crate::live_slice::plate_id(f.app.plate.as_ref().unwrap());
        f.save("P", fab_calibrate::Step::Clearance, 5);
        f.check_hold(&start, attempts, gen, LOADING_CALIBRATION);
        f.resolve();
        f.check_hold(&start, attempts, gen, UPDATING_CALIBRATION_PLATE);
        let done = f.take_setup();
        assert!(done.ok, "Phase 4: the box rebuilds: {}", done.text);
        let ev = f.app.plate.as_ref().unwrap();
        assert_eq!(ev.profile.measured.c_xy, Some(0.3), "Phase 4: box is rebuilt under P's clearance");
        assert_eq!(crate::live_slice::plate_id(ev), plate_id, "Phase 4: fixed box geometry is unchanged");
        assert_eq!(f.app.printing.gen, gen, "Phase 4: fixed box reuses the Normal mode slice");
        assert!(f.app.state.print.can_send() && !f.app.state.print.calibration_plate_pending, "Phase 4: matching rebuild releases the card");
        assert_eq!(f.app.state.print.sending.len(), 1, "Phase 4: the held start resumes exactly once");
        let packages = &f.app.printing.packaging;
        assert!(packages.iter().any(|p| matches!(p.to, PackageFor::Printer(_)) && Arc::ptr_eq(&p.sliced, &sliced)), "Phase 4: Start uses the settled box");
        assert!(packages.iter().any(|p| matches!(p.to, PackageFor::File(_)) && Arc::ptr_eq(&p.sliced, &sliced)), "Phase 4: Export uses the settled box");
        use fab_calibrate::Answer;
        f.cancel_printer();
        for (step, target) in [(Step::Flow, Some(owner("P"))), (Step::PressureAdvance, None)] {
            let setup = f.app.printing.check_setup(&f.app.state.print);
            let before = setup.id();
            let (preset, filament) = setup.calibration_names();
            let coupon = Arc::new(fab_calibrate::make(step, &setup.coupon_setup()).unwrap());
            let n = 2;
            let start = f.card();
            let attempts = f.app.printing.last_attempt;
            let gen = f.app.printing.gen;
            if target.is_none() {
                f.app.printing.save_calibration(&mut f.app.state.print, None, "Unrelated preset".into(), filament.clone(),
                    coupon.clone(), Answer::Number(n), "2026-01-01".into());
                assert!(!f.app.state.print.calibration_pending && f.app.state.print.can_send(), "Phase 4: unrelated preset leaves P usable");
                f.resolve();
                assert_eq!(f.app.printing.check_setup(&f.app.state.print).id(), before, "Phase 4: the unrelated preset preserves the key");
            }
            f.app.printing.save_calibration(&mut f.app.state.print, target, preset, filament, coupon.clone(), Answer::Number(n), "2026-01-01".into());
            f.check_hold(&start, attempts, gen, LOADING_CALIBRATION);
            f.resolve();
            assert_ne!(f.app.printing.check_setup(&f.app.state.print).id(), before, "Phase 4: a changed slicer value changes the input key for {step:?}");
            assert_eq!(f.app.printing.last_attempt, attempts, "Phase 4: the old package is rejected before {step:?} reslices");
            assert!(f.app.state.print.sending.is_empty() && f.app.state.print.confirm_print.is_some(), "Phase 4: the superseded Start leaves its confirm card open");
            let p = &f.app.state.print.links.picked;
            assert_eq!(f.app.state.print.print_blocked.get(p), Some(STALE_PREVIEW), "Phase 4: the changed settings require a fresh Start press");
            assert!(f.app.printing.gen > gen && f.app.printing.export_waits, "Phase 4: Export waits for the new calibrated slice");
            let new = f.receive_slice();
            let path = f.exported(&new);
            let mut file = std::fs::File::open(path).unwrap();
            let zip = makepad_zip_file::zip_read_central_directory(&mut file).unwrap();
            let entry = zip.file_headers.iter().find(|e| e.file_name == "Metadata/project_settings.config").unwrap().extract(&mut file).unwrap();
            let config = makepad_strict_json::parse(&entry).unwrap();
            let (key, expected) = match step {
                Step::Flow => ("filament_flow_ratio", format!("{:.3}", coupon.variant(n).unwrap().value)),
                _ => ("pressure_advance", format!("{:.4}", coupon.variant(n).unwrap().value)),
            };
            assert_eq!(config.get(key).and_then(|v| v.as_arr()).and_then(|a| a.first()).and_then(|v| v.as_str()), Some(expected.as_str()), "Phase 4: the exported package uses the resolved {key}");
            if step == Step::Flow {
                f.app.sync_confirm_card();
                assert!(f.app.state.print.send_blocked.is_none(), "Phase 4: the new flow preview is ready to start");
                let new_start = f.card();
                f.press(new_start);
                assert!(f.app.printing.packaging.iter().any(|p| matches!(p.to, PackageFor::Printer(_)) && Arc::ptr_eq(&p.sliced, &new)), "Phase 4: Start packages the new flow slice");
                f.cancel_printer();
            }
        }
    }

    fn phase_5_machine_failures(f: &mut CalibrationFleet) {
        use crate::model_host::{reason, PrintSetupFailure};
        f.press(PrintAction::AskPrint(false));
        f.clear(fab_calibrate::Step::Clearance);
        assert!(f.take_setup().ok, "Phase 5: clear the box clearance before checking machine failures");
        let ev = f.app.plate.clone().unwrap();
        assert_eq!(ev.profile.measured, Default::default(), "Phase 5: the box uses default mechanics");
        let imports = f.dir.join("fixture_home/presets");
        let machines = imports.join("machine");
        let filaments = imports.join("filament");
        std::fs::create_dir_all(&machines).unwrap();
        std::fs::create_dir_all(&filaments).unwrap();
        let base = virtual_printer::presets().remove(0);
        let long = format!("192.0.2.7-{}", "x".repeat(100));
        let cases = [
            ("Home Lab Printer", "home_lab.json", None),
            ("Workshop Short", "workshop_short.json", Some("192.0.2.7")),
            ("Workshop Long", "workshop_long.json", Some(long.as_str())),
        ];
        let write_machine = |name: &str, filename: &str, slot: Option<&str>| {
            let slots = slot.map(|raw| format!(r#","fab_material_slots":["1:A1","{raw}"]"#)).unwrap_or_default();
            std::fs::write(machines.join(filename), format!(r#"{{"type":"machine","name":"{name}","inherits":"{}"{slots}}}"#, base.machine_preset_name())).unwrap();
        };
        for (name, file, slot) in cases { write_machine(name, file, slot); }
        write_machine("Live Preset", "live_preset.json", None);
        std::fs::write(filaments.join("pla.json"), format!(r#"{{"type":"filament","name":"Fab PLA","inherits":"{}"}}"#, virtual_printer::filament_preset("PLA"))).unwrap();
        f.app.printing.catalog = Some(Arc::new(catalog_in(&[], &imports, std::slice::from_ref(&base)).unwrap()));
        std::fs::remove_file(machines.join("home_lab.json")).unwrap();
        let snapshot = f.app.state.print.target_printer().unwrap().clone();
        for (name, filename, slot) in cases {
            let file = machines.join(filename);
            f.app.state.print.settings.use_installed = true;
            f.app.state.print.settings.machine = name.to_owned();
            f.app.printing.sync_calibration(&mut f.app.state.print);
            f.resolve();
            let setup = f.app.printing.check_setup(&f.app.state.print);
            let err = setup.machine_typed().expect_err("invalid installed machine must have a typed reason");
            let expected = if let Some(raw) = slot {
                assert!(matches!(&err, MachineError::InvalidMaterialSlots { preset, slot_index: Some(2), raw_entry: Some(value), .. } if preset == name && value == raw), "Phase 5: {err:?}");
                format!("the printer preset `{name}` has an invalid `fab_material_slots` entry")
            } else {
                assert!(matches!(&err, MachineError::ResolvePreset { preset, detail } if preset == name && detail.contains(file.to_str().unwrap())), "Phase 5: {err:?}");
                format!("could not read the printer preset `{name}`")
            };
            f.app.push_print_setup();
            let d = f.take_setup();
            assert!(matches!(&d.print_setup_failure, Some(PrintSetupFailure::Machine(e)) if e == &err), "Phase 5: worker preserves typed machine error");
            let state = &f.app.state.print;
            assert!(state.calibration_error.is_none() && !state.calibration_plate_pending && !state.can_send(), "Phase 5: machine failure appears on the printer's slice status");
            for local in [err.local_message(), panel::slice_status(state).0, panel::confirm_question(state, &snapshot, false).0] {
                assert!(local.contains(name) && !local.contains('\n'), "Phase 5: the local reason names its preset on one line: {local}");
                if slot.is_none() { assert!(local.contains(file.to_str().unwrap()), "Phase 5: the local reason identifies the missing file: {local}"); }
                else {
                    assert!(local.contains("entry 2") && local.contains("192.0.2.7"), "Phase 5: the local reason identifies the failing slot: {local}");
                    if slot == Some(&*long) { assert!(local.contains('…') && !local.contains(&"x".repeat(80)), "Phase 5: clip only the long slot: {local}"); }
                }
            }
            f.app.printing.check_slice(31, state, &ev);
            let PrintEvent::Checked { error: Some(checked), .. } = f.fleet.next(|e| matches!(e, PrintEvent::Checked { id: 31, .. })) else { panic!("checked error") };
            let external = f.app.printing.external_slice_error(state).unwrap();
            let read = makepad_strict_json::parse(br#"{"action":"read"}"#).unwrap();
            let test_print = f.app.test_print_answer(&mut f.fleet.runtime.cx, &read);
            let node = makepad_script::syntax::parse_value(&test_print.text).unwrap();
            let read_error = node.field("error").unwrap().value.string().unwrap();
            for (exit, result) in [
                ("host completion", reason(&d.text)), ("check", checked), ("slice", external),
                ("test_print read", read_error.into()), ("model job", setup.model_job(&ev).err().unwrap()),
                ("job setup", setup.job_setup_of(&ev.plate, &ev.machine, None).err().unwrap()),
            ] {
                assert_eq!(result, expected, "Phase 5: {exit} carries the failing step and preset");
            }
            for text in std::iter::once(&*test_print.text).chain(f.app.state.ui.notices.iter().map(|n| n.text.as_str())) {
                assert!(!["fixture_home", "home_lab.json", "192.0.2.7", "xxxx"].iter().any(|v| text.contains(v)), "Phase 5: private machine details in outbound context");
            }
        }
        // The preset can disappear between the worker resolving calibration and rebuilding
        // the plate. Exercise the failure with a settled preview already on the card.
        let name = "Live Preset";
        let file = machines.join("live_preset.json");
        f.app.state.print.settings.machine = name.into();
        f.app.state.print.settings.process = virtual_printer::PROCESS.into();
        f.app.printing.load_base_values(&mut f.app.state.print);
        // Apply the installed profile's tray mapping before capturing the coupon's filament.
        f.app.remap();
        f.app.printing.sync_calibration(&mut f.app.state.print);
        f.settle();
        let start = f.card();
        let (gen, attempts) = (f.app.printing.gen, f.app.printing.last_attempt);
        f.save("P", fab_calibrate::Step::Clearance, 5);
        std::fs::remove_file(&file).unwrap();
        f.resolve();
        assert!(f.app.state.print.calibration_plate_pending, "Phase 5: the plate awaits its new clearance");
        let failed = f.take_setup();
        assert!(matches!(failed.print_setup_failure, Some(PrintSetupFailure::Machine(_))), "Phase 5: the worker reports a typed machine failure");
        for action in [PrintAction::Slice, PrintAction::Export, PrintAction::AskPrint(true), start] {
            f.press(action);
            let state = &f.app.state.print;
            assert!(!state.calibration_plate_pending && state.calibration_error.is_none() && !state.can_send(), "Phase 5: the invalid machine blocks the old plate");
            assert_eq!((f.app.printing.gen, f.app.printing.last_attempt), (gen, attempts), "Phase 5: machine failure must never slice or package old geometry");
        }
        std::fs::write(&file, format!(r#"{{"type":"machine","name":"{name}","inherits":"{}"}}"#, base.machine_preset_name())).unwrap();
        f.app.printing.load_base_values(&mut f.app.state.print);
        f.app.remap();
        f.resolve();
        f.app.push_print_setup();
        f.app.printing.sync_calibration_plate(&mut f.app.state.print, f.app.plate.as_deref(), true);
        assert!(f.app.printing.machine_error().is_none() && f.app.state.print.calibration_plate_pending, "Phase 5: restored machine resumes the mismatched plate: error {:?}, phase one {}, plate {:?}, effective {:?}, settings {:?}", f.app.printing.machine_error(), f.app.state.print.calibration_pending, f.app.plate.as_ref().map(|p| &p.profile.measured), f.app.printing.check_setup(&f.app.state.print).mech_measured(), f.app.state.print.settings.machine);
        assert!(f.take_setup().ok, "Phase 5: restored machine can rebuild the new clearance");
        assert_eq!(f.app.plate.as_ref().unwrap().profile.measured.c_xy, Some(0.30), "Phase 5: restoring the machine applies the new clearance");
    }

    fn fleet_plate(printing: &Printing) -> Evaluated {
        // One mesh layer in the plate's first colour is enough to map and settle a print.
        let model = fab_model::FabModel::with_script("cube", "cube.cad.splash",
            "use mod.fab.*\nobject(mod.model.box({size: [1.2mm 0.2mm 1.2mm]}))");
        let mut evaluator = fab_model::eval::Evaluator::new(printing.machine().unwrap().clone(), fab_model::Modelling::Exact);
        model.evaluate(&mut evaluator, None).unwrap().1
    }

    fn poll_fleet(printing: &mut Printing, state: &mut PrintState, plate: &mut Evaluated) -> Polled {
        let polled = printing.poll_printer(state);
        if polled.target {
            state.bump();
            remap(printing, state, plate);
            crate::live_slice::set_print_setup(printing.check_setup(state));
        }
        polled
    }

    struct FleetRuntime {
        runtime: super::slice_bench::SliceRuntime,
        events: std::sync::mpsc::Receiver<PrintEvent>,
    }

    impl FleetRuntime {
        fn next(&mut self, wanted: impl Fn(&PrintEvent) -> bool) -> PrintEvent {
            loop {
                while let Ok(event) = self.events.try_recv() {
                    if wanted(&event) { return event; }
                }
                self.runtime.turn();
            }
        }

        fn settle(&mut self, printing: &mut Printing, state: &mut PrintState, plate: &Evaluated) {
            printing.slice(state, Some(&Arc::new(plate.clone())));
            assert!(printing.slice_job.is_some(), "the mapped plate must reach the slicer: {:?}, gate {:?}", state.status, printing.plate_gate(state, plate));
            while printing.slice_gen.is_some() && !state.settled {
                while let Ok(event) = self.events.try_recv() {
                    if matches!(event, PrintEvent::Sliced { .. }) { printing.event(state, &event); }
                }
                if !state.settled && !printing.reconcile(state) { self.runtime.turn(); }
            }
            assert!(state.settled && matches!(state.status, SliceStatus::Done { .. }), "the plate must have a settled slice: {:?}", state.status);
            crate::live_slice::wait_idle();
            let (input, served) = crate::live_slice::revisions().unwrap();
            assert_eq!(served, input, "the settled input must be the served one once the engine rests");
        }
    }

    fn settle_fleet_plate(printing: &mut Printing, state: &mut PrintState, plate: &Evaluated) -> FleetRuntime {
        crate::live_slice::init_for_tests();
        let (tx, events) = std::sync::mpsc::channel();
        let mut runtime = super::slice_bench::SliceRuntime::with_events(move |event| {
            if let Event::Actions(actions) = event {
                for action in actions {
                    if let Some(event @ (PrintEvent::TargetModelChanged | PrintEvent::Sliced { .. } | PrintEvent::Packaged { .. } |
                        PrintEvent::JobChecked { .. } | PrintEvent::JobFilesRemoved(_) | PrintEvent::JobPreview { .. })) = action.downcast_ref::<PrintEvent>() {
                        tx.send(event.clone()).unwrap();
                    }
                }
            }
        });
        runtime.withhold_paint();
        let mut fleet = FleetRuntime { runtime, events };
        fleet.settle(printing, state, plate);
        fleet
    }

    const WIDE_MACHINE: &str = "Wide bed";

    fn write_wide_machine(imports: &Path, parent: &VirtualPrinter, width: u32, nozzle: f64) {
        let machines = imports.join("machine");
        std::fs::create_dir_all(&machines).unwrap();
        std::fs::write(machines.join("wide.json"), format!(
            r#"{{"type":"machine","name":"{WIDE_MACHINE}","inherits":"{}","printable_area":["0x0","{width}x0","{width}x320","0x320"],"nozzle_diameter":["{nozzle}"]}}"#,
            parent.machine_preset_name())).unwrap();
    }

    fn check_installed_machine_selection(fleet: &mut FleetRuntime, home: &Path, parent: &VirtualPrinter) {
        use makepad_fab_settings::profiles::SLICER_APPS;
        let dir = home.join("selected");
        std::fs::create_dir(&dir).unwrap();
        let conf = dir.join(format!("{}.conf", SLICER_APPS[0]));
        std::fs::write(&conf, format!(r#"{{"presets":{{"machine":"{WIDE_MACHINE}","process":"{}","filaments":["{}"]}}}}"#,
            virtual_printer::PROCESS, virtual_printer::filament_preset("PLA"))).unwrap();
        let catalog = || PrintEvent::Catalog(Some(Arc::new(catalog_in(std::slice::from_ref(&dir), &home.join("imports"), std::slice::from_ref(parent)).unwrap())));
        let selected = catalog();
        let model = parent.model();
        let first = parent.machine_preset_name();
        let report = dir.join("a.jsonl");
        std::fs::write(&report, "@head 0 1 PLA 1969D4FF\n").unwrap();
        let a = PrinterChoice::Real("A".into());
        let mut printing = Printing { virtuals: Some(Default::default()), ..Default::default() };
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        state.set_configured_printers(&["A".into()]);
        printing.install(&mut state, &a, fab_printer_link::PrinterLink::simulate_moonraker(report, &model), false);
        printing.link_printer(&mut state, &a);
        printing.event(&mut state, &selected);
        assert_eq!(state.settings.machine, WIDE_MACHINE, "startup must adopt the installed machine before A identifies itself");
        state.settled = true;
        wait_for("A's first model report", || {
            printing.poll_printer(&mut state);
            state.target_printer().is_some_and(|s| s.model == model)
        });
        let bound = state.printers.binding(&a).unwrap().machine().unwrap();
        assert_eq!((bound.geometry.name.as_str(), bound.diameters.as_slice()), (WIDE_MACHINE, &[0.6][..]),
            "automatic must use the installed second preset and its 0.6 mm nozzle");
        fleet.runtime.cx.handle_action_receiver();
        assert!(!fleet.events.try_iter().any(|ev| matches!(ev, PrintEvent::TargetModelChanged)), "A's first report must not request a machine switch");
        assert!(state.settled && state.settings.machine == WIDE_MACHINE, "A's first binding must preserve the settled plate and the installed selection");
        printing.event(&mut state, &selected);
        assert_eq!(state.settings.machine, WIDE_MACHINE, "a catalogue delivered after A's report must also keep the installed selection");

        let (items, names) = panel::machine_menu(&state);
        assert_eq!(&*names, &[first.clone(), WIDE_MACHINE.into()], "the selected second preset must keep its place in the picker");
        let automatic = items.into_iter().find(|item| item.id == live_id!(automatic_machine)).unwrap();
        assert_eq!((automatic.label, automatic.icon), (format!("Automatic ({WIDE_MACHINE})"), fab::ui::popover::MenuIcon::Check),
            "the checked Automatic item must name the installed selection");
        let owner = EditOwner::new(PrinterScope::Target, &state);
        printing.action(&mut state, &PrintAction::SetMachine(owner.clone(), Some(first.clone())), None);
        assert_eq!(state.settings.machine, first, "an explicit pick must override the slicer's compatible selection");
        printing.action(&mut state, &PrintAction::SetMachine(owner, None), None);
        assert_eq!(state.settings.machine, WIDE_MACHINE, "clearing the explicit pick must restore the slicer's selection");
        std::fs::remove_file(conf).unwrap();
        printing.event(&mut state, &catalog());
        assert_eq!(state.settings.machine, first, "without a slicer selection automatic must return to the first compatible preset");
    }

    /// Continue the settled fleet case with two configured printers of A's model.
    fn check_machine_bindings(printing: &mut Printing, state: &mut PrintState, plate: &mut Evaluated, home: &Path, parent: &VirtualPrinter) {
        use fab_printer_link::PrinterLink;
        use std::{fs, io::Write};
        let imports = home.join("imports");
        let catalog = || Arc::new(catalog_in(&[], &imports, std::slice::from_ref(parent)).unwrap());
        let first_name = parent.machine_preset_name();
        let (wake, _wakes) = std::sync::mpsc::sync_channel(1);
        let pending = Arc::new(std::sync::Mutex::new(ProfileWork::default()));
        let path = home.join("virtual_printers.txt");
        let drain = || {
            if let Some(saved) = pending.lock().unwrap().saved.take() { virtual_printer::save_to(&path, &saved).unwrap(); }
        };
        printing.profiles_worker = Some(ProfilesWorker { pending: pending.clone(), wake });
        printing.virtuals = Some(Default::default());
        let [a, b] = ["A", "B"].map(|n| PrinterChoice::Real(n.into()));
        state.set_configured_printers(&["A".into(), "B".into()]);
        printing.rebuild_virtual_choices(state);
        let pick = |p: &mut Printing, s: &mut PrintState, id: &PrinterChoice| {
            let owner = EditOwner::new(PrinterScope::Target, s);
            assert!(p.action(s, &PrintAction::LinkPrinter(owner, id.clone()), None), "the target pick must apply");
        };
        printing.retire_link(state, &b, false);
        let report = home.join("same-model.jsonl");
        fs::write(&report, "@head 0 1 PLA 1969D4FF\n").unwrap();
        printing.install(state, &b, PrinterLink::simulate_moonraker(report.clone(), &parent.model()), false);
        wait_for("B's same-model report", || {
            printing.poll_printer(state);
            state.printer_of(&b).is_some_and(|s| s.state.trays().next().is_some())
        });
        let bound = |s: &PrintState, id: &PrinterChoice| s.printers.binding(id).unwrap().machine().unwrap().clone();
        let first = bound(state, &a);
        assert_eq!(first.geometry.name, first_name, "automatic must use the first imported preset in case-insensitive picker order");
        assert!(Arc::ptr_eq(&first, &bound(state, &b)), "B must expose the same automatic machine before it is targeted");
        let before = (state.colors.clone(), state.settings.clone(), crate::live_slice::revisions(), crate::live_slice::slice_key(plate), printing.gen);
        let old_preview = state.preview.clone().unwrap();
        let check_plate = |label: &str, p: &Printing, s: &PrintState, plate: &Evaluated| {
            assert_eq!((s.colors.clone(), s.settings.clone(), crate::live_slice::revisions(), crate::live_slice::slice_key(plate), p.gen),
                before, "{label} must preserve A's mapping, materials, live revisions, slice key and generation");
            assert!(s.settled && Arc::ptr_eq(&old_preview, s.preview.as_ref().unwrap()), "{label} must preserve A's settled preview");
        };
        let stale_a = EditOwner::new(PrinterScope::Target, state);
        state.shown = Some(b.clone());
        let edit_b = PrintAction::SetMachine(EditOwner::new(PrinterScope::Shown, state), Some(WIDE_MACHINE.into()));
        assert!(!printing.action(state, &edit_b, None), "a pick owned by B must not request A's remap or slice");
        check_plate("B's explicit pick", printing, state, plate);
        let wide = bound(state, &b);
        assert_eq!((&wide.geometry.name[..], wide.geometry.bed.max[0], &wide.diameters[..]), (WIDE_MACHINE, 380.0, &[0.6][..]), "B must publish its explicit bed and nozzle");
        assert!(Arc::ptr_eq(&first, &bound(state, &a)), "B's explicit pick must change B alone");

        let previous = state.printer_of(&b).unwrap().clone();
        writeln!(fs::OpenOptions::new().append(true).open(&report).unwrap(),
            r#"{{"print_stats":{{"state":"printing","filename":"b.gcode","info":{{"current_layer":3}}}}}}"#).unwrap();
        wait_for("a new report from B", || {
            poll_fleet(printing, state, plate);
            !Arc::ptr_eq(&previous, state.printer_of(&b).unwrap())
        });
        check_plate("B's background report", printing, state, plate);

        pick(printing, state, &b);
        assert_eq!(state.settings.machine, WIDE_MACHINE, "retargeting to B must apply B's explicit preset");
        printing.action(state, &PrintAction::SetMachine(stale_a, Some(WIDE_MACHINE.into())), None);
        assert!(Arc::ptr_eq(&first, &bound(state, &a)) && Arc::ptr_eq(&wide, &bound(state, &b)) && printing.virtuals.as_ref().unwrap().bindings.len() == 1,
            "a stale A menu must leave both bindings untouched after retargeting to B");
        pick(printing, state, &a);
        assert_eq!(state.settings.machine, first_name, "retargeting to A must restore A's automatic preset");

        drain();
        let reload = virtual_printer::load_from(&path).unwrap();
        assert_eq!(reload.bindings, [(b.id().unwrap(), WIDE_MACHINE.to_owned())].into(), "restart must restore B's pick and keep A automatic");
        printing.event(state, &PrintEvent::VirtualPrinters { saved: reload, catalog: printing.catalog.clone(), kept_as: None });
        assert_eq!(bound(state, &b).geometry.name, WIDE_MACHINE, "the loaded record must bind B again");

        let installed_plate = printing.catalog.as_ref().unwrap().selection.as_ref().unwrap().plate.clone();
        pick(printing, state, &PrinterChoice::Virtual(parent.name.clone()));
        printing.action(state, &PrintAction::SetPlate("Cool Plate".into()), None);
        assert_eq!(state.settings.materials[0].preset, virtual_printer::filament_preset("PLA"), "the generated printer must start with its built-in PLA");
        assert_ne!(state.settings.plate, installed_plate, "the generated printer must have its own picked plate");
        pick(printing, state, &b);
        assert_eq!((&state.settings.machine[..], &state.settings.materials, &state.settings.plate), (WIDE_MACHINE, &defaults_settings().materials, &installed_plate),
            "leaving a generated printer must reset materials and plate and apply B's preset");

        let owner = EditOwner::new(PrinterScope::Target, state);
        assert!(printing.action(state, &PrintAction::SetMachine(owner.clone(), None), None)
            && state.settings.machine == first_name, "a target Automatic pick must apply before the action returns");
        assert!(printing.action(state, &PrintAction::SetMachine(owner, Some(WIDE_MACHINE.into())), None)
            && state.settings.machine == WIDE_MACHINE && printing.machine().unwrap().bed.max[0] == 380.0,
            "an explicit target pick must apply its machine before the action returns");
        pick(printing, state, &a);

        let replace = |p: &mut Printing, s: &mut PrintState| {
            p.event(s, &PrintEvent::Catalog(Some(catalog())));
        };
        write_wide_machine(&imports, parent, 410, 0.8);
        replace(printing, state);
        assert_eq!((bound(state, &b).geometry.bed.max[0], bound(state, &b).diameters[0]), (410.0, 0.8), "catalogue replacement must resolve the same pick's new bed and nozzle");
        fs::remove_file(imports.join("machine/wide.json")).unwrap();
        replace(printing, state);
        assert!(matches!(state.printers.binding(&b).unwrap().as_ref(), MachineBinding::Available { machine, explicit: Some(n), .. } if machine.geometry.name == first_name && n == WIDE_MACHINE),
            "a missing explicit preset must keep its name and publish the automatic machine");
        write_wide_machine(&imports, parent, 410, 0.8);
        replace(printing, state);
        assert_eq!(bound(state, &b).geometry.name, WIDE_MACHINE, "the returning explicit preset must take over again");
        state.shown = Some(b.clone());
        let automatic = PrintAction::SetMachine(EditOwner::new(PrinterScope::Shown, state), None);
        printing.action(state, &automatic, None);
        drain();
        assert!(virtual_printer::load_from(&path).unwrap().bindings.is_empty() && bound(state, &b).geometry.name == first_name,
            "Automatic must remove the record and restore the first compatible preset");

        let twins = [&a, &b].map(|id| printing.make_twin(state, id, &first_name).unwrap());
        assert_ne!(twins[0], twins[1], "twins of same-preset printers must be distinct by source");
        for ((id, title), twin) in [(&a, "A"), (&b, "B")].into_iter().zip(twins) {
            assert!(state.links.choices.contains(&(twin.clone(), format!("{first_name} (virtual of {title})"))), "a printer twin must name its source in the picker");
            let record = Printing::virtual_record(printing.virtuals.as_ref().unwrap(), &twin).unwrap();
            assert!(matches!(&record.source, VirtualSource::Twin { source, .. } if *source == id.id()), "each twin must retain its source printer");
        }
        let catalogue_twin = printing.make_twin(state, &PrinterChoice::None, &first_name).unwrap();
        assert!(state.links.choices.contains(&(catalogue_twin, format!("{first_name} (virtual)"))), "a catalogue twin must keep the preset-only title");
    }

    #[test]
    fn preview_delivery_and_target_switches_protect_the_plate() {
        const CHILD: &str = "FAB_TEST_PREVIEW_TARGET_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = std::env::temp_dir().join(format!("fab-preview-target-{}", std::process::id()));
            std::fs::create_dir(&home).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "print::tests::preview_delivery_and_target_switches_protect_the_plate", "--nocapture"])
                .env(CHILD, "1").env("MAKEPAD_TEST_HOME", &home).env_remove("FAB_PRINTER_VIRTUAL").status().unwrap();
            std::fs::remove_dir_all(home).unwrap();
            assert!(status.success(), "the isolated preview and target switch cases must pass");
            return;
        }
        let home = PathBuf::from(std::env::var_os("MAKEPAD_TEST_HOME").unwrap());
        let presets = virtual_printer::presets();
        let catalog = Arc::new(catalog_in(&[], &home, &presets).unwrap());
        let mut twin = catalog.twins[&presets[0].machine_preset_name()].printer.clone();
        twin.name = "watch".into();
        let a = PrinterChoice::Virtual(twin.name.clone());
        let b = PrinterChoice::Real("missing".into());
        let mut missing = twin.clone();
        missing.name = "offline".into();
        missing.configured_for = Some("missing".into());
        missing.source = VirtualSource::Twin { preset: "missing preset".into(), model: twin.model(), source: None };
        let saved = Saved { printers: vec![twin, missing], picked: a.id(), disconnected: ["missing".into()].into(), bindings: Default::default() };
        let mut printing = Printing { virtuals: Some(Arc::new(saved.clone())), catalog: Some(catalog.clone()), ..Default::default() };
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        assert!(printing.link_printer(&mut state, &a), "A must hold its standalone twin");
        let mut plate = fleet_plate(&printing);
        wait_for("A's virtual tray report", || poll_fleet(&mut printing, &mut state, &mut plate).target);
        let mut fleet = settle_fleet_plate(&mut printing, &mut state, &plate);
        let cx = &mut fleet.runtime.cx;
        let mut app = cx.with_vm(crate::App::script_new);
        app.printing = printing;
        app.state.print = state;
        app.plate = Some(Arc::new(plate));
        app.state.apply_core(&fab::ShellAction::SetWorkspace(fab::api::Workspace::Monitor));
        let preview = app.state.print.preview.clone().unwrap();
        let meta = Arc::new(JobMeta { id: "saved-job".into(), printer: a.id(), virtual_printer: true, ..Default::default() });
        app.state.print.follow.picked = Some(meta.id.clone());
        app.state.print.follow.jobs.push(CommittedJob { meta: meta.clone(), loading: true, state: JobState::Finished, ..Default::default() });
        assert!(!app.slice_wanted(), "waiting for a saved job preview must not ask for the plate's slice");
        let state = &app.state.print;
        let rows = state.colors.rows.clone();
        let materials = state.settings.materials.clone();
        let unprinted = state.unprinted.clone();
        let status = state.status.clone();
        let revisions = crate::live_slice::revisions();
        let key = crate::live_slice::slice_key(app.plate.as_ref().unwrap());
        let gen = app.printing.gen;
        assert!(!rows.is_empty() && !materials.is_empty(), "the settled plate must have a colour mapping to protect");
        // A remap would populate this even if it happened to choose exactly the same trays.
        app.printing.reach = None;
        app.handle_actions(cx, &[Box::new(PrintEvent::JobPreview { id: meta.id.clone(), result: Ok(preview.clone()) })]);
        assert!(app.printing.reach.is_none(), "a saved job preview must never remap the target plate");
        let state = &app.state.print;
        assert!(state.monitor_preview().is_some_and(|p| Arc::ptr_eq(p, &preview)), "Monitor must display the delivered preview");
        assert_eq!(state.colors.rows, rows, "preview delivery must preserve mapping rows and positions");
        assert_eq!(state.settings.materials, materials, "preview delivery must preserve plate materials");
        assert_eq!(state.unprinted, unprinted, "preview delivery must preserve unprinted colours");
        assert_eq!(crate::live_slice::revisions(), revisions, "preview delivery must preserve both live revisions");
        assert_eq!(crate::live_slice::slice_key(app.plate.as_ref().unwrap()), key, "preview delivery must preserve the plate and settings key");
        assert_eq!(app.printing.gen, gen, "preview delivery must preserve the slice generation");
        assert_eq!(state.status, status, "preview delivery must preserve the slice status");
        assert!(state.settled && app.printing.slice_job.is_none() && app.printing.live_job.is_none(), "the plate must stay settled with no slice or live job");

        for catalogue in [false, true] {
            let path = if catalogue { "catalogue removal" } else { "missing-preset pick" };
            let state = &mut app.state.print;
            if catalogue {
                let pick_action = PrintAction::LinkPrinter(EditOwner::new(PrinterScope::Target, state), a.clone());
                assert!(app.printing.action(state, &pick_action, None), "A must be picked again before catalogue removal");
            }
            app.printing.slice(state, app.plate.as_ref());
            let old = app.printing.slice_gen.expect("A's slice must be in flight");
            // Let the engine finish, keeping its result out of the editor until the switch.
            let answer = fleet.next(|ev| matches!(ev, PrintEvent::Sliced { gen, .. } if *gen == old));
            crate::live_slice::wait_idle();
            let revision = crate::live_slice::revisions().unwrap().0;
            if catalogue {
                assert_eq!(app.printing.event(state, &PrintEvent::Catalog(None)), PrintOutcome::Target, "catalogue removal must refresh the setup");
                assert_eq!(state.links.picked, PrinterChoice::None, "a vanished standalone twin must leave no printer picked");
                assert_eq!(state.settings.machine, defaults_settings().machine, "losing A's preset must restore the default machine");
            } else {
                let pick_action = PrintAction::LinkPrinter(EditOwner::new(PrinterScope::Target, state), b.clone());
                assert!(app.printing.action(state, &pick_action, None), "an applied missing-preset pick must request the picker refresh");
                assert_eq!(state.links.picked, b, "the unavailable configured printer must stay picked");
            }
            assert_eq!(app.printing.event(state, &answer), PrintOutcome::Unchanged, "{path} must reject the old target's settled slice");
            assert!(!app.printing.live_toolpaths(state, revision), "{path} must reject the old target's live result");
            assert!(!state.settled && app.printing.reask.is_some(), "{path} must leave the interrupted slice awaiting a fresh request");
            app.request_reslice();
            if catalogue {
                // The model host would now deliver the rebuilt plate for the default bed.
                let mut rebuilt = fleet_plate(&app.printing);
                remap(&mut app.printing, &mut app.state.print, &mut rebuilt);
                app.plate = Some(Arc::new(rebuilt));
                app.request_reslice();
            }
            assert!(app.printing.slice_gen.is_some_and(|fresh| fresh > old), "{path} must start the requested slice with a fresh generation");
            assert_eq!(app.printing.event(&mut app.state.print, &answer), PrintOutcome::Unchanged, "{path} must also reject A's answer after the fresh request");
        }
        let last = app.printing.slice_gen.unwrap();
        let answer = fleet.next(|ev| matches!(ev, PrintEvent::Sliced { gen, .. } if *gen == last));
        crate::live_slice::wait_idle();
        // The profiles worker can finish restoring the saved target after a slice was requested.
        let state = &mut app.state.print;
        let restore = PrintEvent::VirtualPrinters { saved, catalog: Some(catalog), kept_as: None };
        assert_eq!(app.printing.event(state, &restore), PrintOutcome::RestoredTarget, "a late restore of A must request its setup");
        assert_eq!(state.links.picked, a, "the late startup restore must pick A");
        assert_eq!(app.printing.event(state, &answer), PrintOutcome::Unchanged, "a late startup restore must discard the previous target's slice");
        assert!(app.printing.reask.is_some(), "a late startup restore must keep the interrupted slice request");

        // Every event runs sync_jobs: the shown job keeps its loaded preview in every workspace,
        // and only Monitor starts a preview load.
        let held = |app: &crate::App, id: &str| app.state.print.follow.job_of(id).and_then(|j| j.preview.clone());
        app.state.print.follow.picked = Some(meta.id.clone());
        app.printing.sync_jobs(&mut app.state.print);
        assert!(app.state.print.follow.monitor && held(&app, &meta.id).is_some_and(|p| Arc::ptr_eq(&p, &preview)), "Monitor must keep the shown job's loaded preview");
        app.state.apply_core(&fab::ShellAction::SetWorkspace(fab::api::Workspace::Design));
        app.printing.sync_jobs(&mut app.state.print);
        assert!(held(&app, &meta.id).is_some_and(|p| Arc::ptr_eq(&p, &preview)), "the shown job must keep its loaded preview after leaving Monitor");
        let unloaded = Arc::new(JobMeta { id: JobMeta::new_id("unloaded", jobs::wall_now()), printer: a.id(), virtual_printer: true, ..Default::default() });
        app.state.print.follow.jobs.push(CommittedJob { meta: unloaded.clone(), state: JobState::Finished, ..Default::default() });
        app.state.print.follow.picked = Some(unloaded.id.clone());
        app.printing.sync_jobs(&mut app.state.print);
        assert!(app.state.print.follow.job_of(&unloaded.id).is_some_and(|j| !j.loading && j.preview.is_none()), "outside Monitor no preview load may start");
        assert!(held(&app, &meta.id).is_none(), "a job neither shown nor printing must drop its preview");
        app.state.apply_core(&fab::ShellAction::SetWorkspace(fab::api::Workspace::Monitor));
        app.printing.sync_jobs(&mut app.state.print);
        assert!(app.state.print.follow.job_of(&unloaded.id).is_some_and(|j| j.loading), "Monitor must start the shown job's preview load");
        // This job has no package: the load ends unreadable, with nothing left loading.
        let answer = fleet.next(|ev| matches!(ev, PrintEvent::JobPreview { id, .. } if *id == unloaded.id));
        assert_eq!(app.printing.event(&mut app.state.print, &answer), PrintOutcome::JobPreview, "the load's answer must reach its job");
        assert!(app.state.print.follow.job_of(&unloaded.id).is_some_and(|j| !j.loading && j.unreadable.is_some()), "a missing package must end the load as unreadable");
    }

    #[test]
    fn showing_a_held_printer_moves_the_camera_and_follower_only() {
        use fab::ui::camera::FabPrinterCamera;
        use fab_printer_link::Command;
        const CHILD: &str = "FAB_TEST_SHOW_PRINTER_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = std::env::temp_dir().join(format!("fab-show-printer-{}", std::process::id()));
            std::fs::create_dir(&home).unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "print::tests::showing_a_held_printer_moves_the_camera_and_follower_only", "--nocapture"])
                .env(CHILD, "1").env("MAKEPAD_TEST_HOME", &home).env_remove("FAB_PRINTER_VIRTUAL").status().unwrap();
            std::fs::remove_dir_all(home).unwrap();
            assert!(result.success(), "shown navigation must leave the target plate alone");
            return;
        }

        let presets = virtual_printer::presets();
        let home = PathBuf::from(std::env::var_os("MAKEPAD_TEST_HOME").unwrap());
        let catalog = Arc::new(catalog_in(&[], &home, &presets).unwrap());
        let twin = catalog.twins[&presets[0].machine_preset_name()].printer.clone();
        let mut second = twin.clone();
        second.name = "watch".into();
        let (a, b) = (PrinterChoice::Virtual(twin.name.clone()), PrinterChoice::Virtual(second.name.clone()));
        let saved = Saved { printers: vec![twin, second], ..Default::default() };
        let mut printing = Printing { virtuals: Some(Arc::new(saved)), catalog: Some(catalog), ..Default::default() };
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        assert!(printing.link_printer(&mut state, &a));
        printing.ensure_link(&mut state, &b).unwrap();
        let mut plate = fleet_plate(&printing);
        wait_for("both virtual printers' stock", || {
            poll_fleet(&mut printing, &mut state, &mut plate);
            [&a, &b].iter().all(|id| state.printer_of(id).is_some_and(|r| r.state.trays().next().is_some()))
        });
        let mut fleet = settle_fleet_plate(&mut printing, &mut state, &plate);
        // Both links hold the same model. B can run the one-layer package A just sliced.
        let slice = printing.last.as_ref().unwrap();
        let job = std::thread::scope(|s| s.spawn(|| {
            let bytes = slice.settled.package_with(&|_| {}, &|| false).unwrap();
            fab_printer_link::safety::validate_job(bytes, &slice.checked.as_ref().unwrap().profile, &slice.name).unwrap()
        }).join().unwrap());
        let ticket = state.ticket_for(&b).unwrap();
        let options = state.print_options;
        let meta = job_meta(slice, &b, state.printer_of(&b).map(Arc::as_ref), &options, Vec::new());
        printing.send_job(&mut state, &ticket, job, &meta, options).unwrap();
        wait_for("B's busy report before opening it", || {
            printing.poll_printer(&mut state);
            state.printer_of(&b).unwrap().state.busy()
        });

        let cx = &mut fleet.runtime.cx;
        let mut app = cx.with_vm(crate::App::script_new);
        app.printing = printing;
        app.state.print = state;
        app.plate = Some(Arc::new(plate));
        app.state.apply_core(&fab::ShellAction::SetWorkspace(fab::api::Workspace::Monitor));
        app.printing.reach = None;
        let p = &app.state.print;
        let (rows, materials, unprinted, status) = (p.colors.rows.clone(), p.settings.materials.clone(), p.unprinted.clone(), p.status.clone());
        let (revisions, key, gen) = (crate::live_slice::revisions(), crate::live_slice::slice_key(app.plate.as_ref().unwrap()), app.printing.gen);

        // Camera semantics holds a weak reference to its displayed view. It expires on a
        // source change, even when both printers are virtual and neither widget has redrawn.
        let camera = cx.with_vm(|vm| {
            fab::theme::script_mod(vm);
            fab::ui::script_mod_kit(vm);
            fab::viewport::print::script_mod(vm);
            fab::ui::camera::script_mod(vm);
            vm.capture_errors();
            let value = vm.eval(script! { use mod.prelude.widgets_internal.* use mod.widgets.* FabPrinterCamera{width: Fill height: Fill} });
            let camera = WidgetRef::script_from_value(vm, value);
            assert!(vm.take_errors().is_empty(), "the camera widget must instantiate");
            camera
        });
        let pass = DrawPass::new(cx);
        let mut list = DrawList2d::new(cx);
        let mut draw = |cx: &mut Cx, state: &mut fab::AppState| {
            let size = dvec2(120.0, 80.0);
            pass.set_size(cx, size);
            cx.redraw_all();
            let event = std::mem::take(&mut cx.new_draw_event);
            let mut draw = CxDraw::new(cx, &event);
            let mut frame = Cx2d::new(&mut draw);
            frame.begin_pass(&pass, Some(1.0));
            list.begin_always(&mut frame);
            frame.begin_root_turtle(size, Layout::default());
            camera.draw_all(&mut frame, &mut Scope::with_data(state));
            frame.end_pass_sized_turtle();
            list.end(&mut frame);
            frame.end_pass(&pass);
        };
        let cached = |cx: &Cx| {
            let mut node = makepad_widgets::makepad_platform::a11y_tree::Node::default();
            camera.borrow::<FabPrinterCamera>().unwrap().semantics(cx, &mut node);
            !node.value.is_empty()
        };
        let assert_source = |cx: &Cx, p: &mut PrintState, expected: &PrinterChoice| {
            p.camera.update_source(expected, false, p.printers.get(expected).map(Arc::as_ref));
            assert!(cached(cx), "reapplying the expected virtual source {expected:?} must preserve its cached view");
        };
        draw(cx, &mut app.state);
        assert_source(cx, &mut app.state.print, &a);
        let b_layer = app.state.print.printer_of(&b).unwrap().state.layer.unwrap_or(0);
        app.handle_actions(cx, &[Box::new(PrintAction::ShowPrinter(Some(b.clone())))]);
        assert_eq!(app.state.print.follow.reporting_printer.as_ref(), Some(&b), "navigation projects B's held report immediately");
        assert_eq!(app.state.print.follow.job.as_ref().unwrap().layer, b_layer, "B's already running job projects its reported layer");
        assert!(!cached(cx), "switching to B drops A's cached camera view before drawing");
        draw(cx, &mut app.state);
        assert_source(cx, &mut app.state.print, &b);
        app.printing.linked(&a).unwrap().link.send(Command::CheckStorage);
        app.printing.linked(&b).unwrap().link.send(Command::CheckStorage);
        wait_for("both printers to publish again while watching B", || {
            app.printing.poll_printer(&mut app.state.print);
            [&a, &b].iter().all(|id| app.state.print.printer_of(id).unwrap().storage_files.is_some())
        });
        assert!(cached(cx), "polling A and B while B is shown must preserve B's cached camera");
        assert_source(cx, &mut app.state.print, &b);
        app.handle_actions(cx, &[Box::new(PrintAction::ShowPrinter(None))]);
        assert_eq!(app.state.print.follow.reporting_printer.as_ref(), Some(&a), "returning projects A");
        assert!(!cached(cx), "returning to A drops B's cached camera before drawing");
        draw(cx, &mut app.state);
        assert_source(cx, &mut app.state.print, &a);
        let p = &app.state.print;
        assert_eq!(p.colors.rows, rows, "navigation preserves the target's mapping");
        assert_eq!(p.settings.materials, materials, "navigation preserves the target's materials");
        assert_eq!(p.unprinted, unprinted, "navigation preserves unprinted colours");
        assert_eq!(crate::live_slice::revisions(), revisions, "navigation preserves both live revisions");
        assert_eq!(crate::live_slice::slice_key(app.plate.as_ref().unwrap()), key, "navigation preserves the slice key");
        assert_eq!(app.printing.gen, gen, "navigation preserves the generation");
        assert_eq!(p.status, status, "navigation preserves the slice status");
        assert!(p.settled && app.printing.slice_job.is_none() && app.printing.live_job.is_none(), "navigation leaves the settled plate without a slice or live job");
        assert!(app.printing.reach.is_none(), "navigation never remaps");
    }

    #[test]
    fn split_printer_cards_and_tray_edits_reach_their_drawn_links() {
        use fab::print::job_card::{confirm_speed, job_view};
        use fab_printer_link::{Command, Speed};
        const CHILD: &str = "FAB_TEST_SPLIT_PRINTER_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = std::env::temp_dir().join(format!("fab-split-controls-{}", std::process::id()));
            std::fs::create_dir(&home).unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "print::tests::split_printer_cards_and_tray_edits_reach_their_drawn_links", "--nocapture"])
                .env(CHILD, "1").env("MAKEPAD_TEST_HOME", &home).env_remove("FAB_PRINTER_VIRTUAL").status().unwrap();
            std::fs::remove_dir_all(home).unwrap();
            assert!(result.success(), "target and shown actions must reach their own virtual workers");
            return;
        }
        let home = PathBuf::from(std::env::var_os("MAKEPAD_TEST_HOME").unwrap());
        let presets = virtual_printer::presets();
        let catalog = Arc::new(catalog_in(&[], &home, &presets).unwrap());
        let target = presets.iter().find(|p| p.name == "two-materials").unwrap().clone();
        let mut twin = catalog.twins[&target.machine_preset_name()].printer.clone();
        twin.name = "watch".into();
        let (a, b) = (PrinterChoice::Virtual(target.name.clone()), PrinterChoice::Virtual(twin.name.clone()));
        let saved = Saved { printers: vec![target, twin], ..Default::default() };
        let mut printing = Printing { virtuals: Some(Arc::new(saved)), catalog: Some(catalog), ..Default::default() };
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        assert!(printing.link_printer(&mut state, &a), "A is the plate target");
        printing.ensure_link(&mut state, &b).unwrap();
        let mut plate = fleet_plate(&printing);
        wait_for("both virtual workers' tray reports", || {
            poll_fleet(&mut printing, &mut state, &mut plate);
            [&a, &b].iter().all(|id| state.printer_of(id).is_some_and(|r| r.state.trays().next().is_some()))
        });
        let _runtime = settle_fleet_plate(&mut printing, &mut state, &plate);
        apply(&mut state, &PrintAction::AskPrint(true));
        state.shown = Some(b.clone());
        let slot = state.colors.layout.trays[0].pos;
        let mut owner = EditOwner::default();
        colour_map::capture_tray_owner(&mut owner, &state);
        let b_stock = printing.virtual_for(&b).unwrap().slots.clone();
        let (dest, _) = confirm_speed(&state).expect("A's open Print card offers speed while B is shown");
        printing.action(&mut state, &PrintAction::SetVirtualSpeed(dest, Speed::Times(60.0)), None);
        let id = "queued-b".to_string();
        let meta = JobMeta { id: id.clone(), printer: b.id(), virtual_printer: true, ..Default::default() };
        state.follow.jobs.insert_newest(CommittedJob { meta: Arc::new(meta), state: JobState::Queued, ..Default::default() });
        state.follow.picked = Some(id);
        let dest = job_view(&state, 0.0).unwrap().control_destination(&state).expect("B's job card offers speed");
        printing.action(&mut state, &PrintAction::SetVirtualSpeed(dest, Speed::Times(10.0)), None);
        printing.action(&mut state, &PrintAction::EditTray(owner, slot, colours::TrayEdit::Material("PETG".into())), None);
        // Both storage replies fence the preceding speed and stock commands, including a misrouted one.
        for id in [&a, &b] { printing.linked(id).unwrap().link.send(Command::CheckStorage); }
        wait_for("both workers' storage replies after the presses", || {
            printing.poll_printer(&mut state);
            [&a, &b].iter().all(|id| state.printer_of(id).unwrap().storage_files.is_some())
        });
        assert_eq!(state.printer_of(&a).unwrap().virtual_speed, Speed::Times(60.0), "the Print-card speed reaches A");
        assert_eq!(state.printer_of(&b).unwrap().virtual_speed, Speed::Times(10.0), "the job-card speed reaches B");
        assert_eq!(printing.virtual_for(&a).unwrap().slots.iter().find(|s| s.head == slot.head && s.tray == slot.tray_text()).unwrap().material.as_deref(),
            Some("PETG"), "the colour-map tray edit changes A's saved stock");
        assert_eq!(state.printer_of(&a).unwrap().state.tray(slot.tray).unwrap().material.as_deref(), Some("PETG"), "A's worker reports the edited stock");
        assert_eq!(printing.virtual_for(&b).unwrap().slots, b_stock, "the colour-map edit preserves B's stock");

        let grid_owner = EditOwner::new(PrinterScope::Shown, &state);
        state.links.note = "target link note".into();
        printing.action(&mut state, &PrintAction::EditTray(grid_owner, slot, colours::TrayEdit::Empty), None);
        assert!(printing.virtual_for(&b).unwrap().slots.iter().find(|s| s.head == slot.head && s.tray == slot.tray_text()).unwrap().material.is_none(),
            "editing B's virtual grid changes B's saved stock");
        assert!(state.links.layout.is_some() && state.links.note == "target link note", "B's stock edit preserves A's generated layout controls and link note");
    }

    #[test]
    fn rendered_controls_only_reach_their_own_link() {
        use fab::print::job_card::{confirm_speed, job_view};
        use fab_printer_link::{Command, CommandState, PrinterLink, Speed};
        use std::{fs, io::Write};

        const CHILD: &str = "FAB_TEST_RENDERED_CONTROLS";
        if std::env::var_os(CHILD).is_none() {
            let home = std::env::temp_dir().join(format!("fab-controls-{}", std::process::id()));
            fs::create_dir(&home).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "print::tests::rendered_controls_only_reach_their_own_link", "--nocapture"])
                .env(CHILD, "1").env("MAKEPAD_TEST_HOME", &home).status().unwrap();
            fs::remove_dir_all(home).unwrap();
            assert!(status.success(), "the isolated rendered-control cases must pass");
            return;
        }
        let home = PathBuf::from(std::env::var_os("MAKEPAD_TEST_HOME").unwrap());
        let [a, b] = ["A", "B"].map(|n| PrinterChoice::Real(n.into()));
        let mut printing = Printing { virtuals: Some(Arc::new(Saved::default())), ..Default::default() };
        let mut state = PrintState::default();
        let model = second_family_profiles::model();
        for (choice, name) in [(&a, "a"), (&b, "b")] {
            let file = home.join(name);
            writeln!(fs::File::create(&file).unwrap(), "{}", r#"{"print_stats":{"state":"printing","filename":"block.gcode"}}"#).unwrap();
            printing.install(&mut state, choice, PrinterLink::simulate_moonraker(file, &model), false);
        }
        let replacement = PrinterLink::simulate_moonraker(home.join("a"), &model);
        let running = |s: &PrintState, id: &PrinterChoice| s.printer_of(id).is_some_and(|p| p.state.gcode_state.as_deref() == Some("RUNNING"));
        let desktop = |s: &PrintState| {
            let card = job_view(s, 0.0).expect("the desktop must draw the running job");
            let dest = card.control_destination(s).expect("the desktop must draw filament controls");
            let paused = card.pause.expect("the desktop must offer Pause or Resume");
            dest.pause_or_resume(paused)
        };
        let wrist = |s: &PrintState| crate::xr::monitor_pause_press(s).expect("the wrist must draw a Pause or Resume");
        assert!(printing.link_printer(&mut state, &a), "A must be picked");
        wait_for("both simulators to report their running jobs", || {
            printing.poll_printer(&mut state);
            running(&state, &a) && running(&state, &b)
        });

        // Both presses survive in the UI while the link with the same name and mode is replaced.
        let stale = [desktop(&state), wrist(&state)];
        printing.install(&mut state, &a, replacement, false);
        wait_for("the replacement A to report its running job", || {
            printing.poll_printer(&mut state);
            running(&state, &a)
        });
        let counts = |s: &PrintState| [&a, &b].map(|id| s.printer_of(id).unwrap().job_sends);
        let sends = counts(&state);
        for action in stale { printing.action(&mut state, &action, None); }

        // CheckStorage is dequeued after the presses, but the HTTP requests can finish out of
        // order. Drain them, then append a layer marker after every possible Pause notification.
        let fence = |p: &mut Printing, s: &mut PrintState, ids: &[(&PrinterChoice, &str)], layer: u32| {
            for (id, _) in ids { p.linked(id).unwrap().link.send(Command::CheckStorage); }
            wait_for("each storage reply and all earlier control requests to finish", || {
                p.poll_printer(s);
                ids.iter().all(|(id, _)| s.printer_of(id).is_some_and(|report|
                    matches!(report.command, Some(("check_storage", CommandState::Done)))
                    && !report.state.details.iter().any(|(key, _)| key == "Waiting")))
            });
            for (_, file) in ids {
                let mut out = fs::OpenOptions::new().append(true).open(home.join(file)).unwrap();
                writeln!(out, "{{\"print_stats\":{{\"info\":{{\"current_layer\":{layer}}}}}}}").unwrap();
            }
            wait_for("the status stream after the storage replies", || {
                p.poll_printer(s);
                ids.iter().all(|(id, _)| s.printer_of(id).unwrap().state.layer == Some(layer))
            });
        };
        fence(&mut printing, &mut state, &[(&a, "a"), (&b, "b")], 1);
        assert!(running(&state, &a), "a desktop or XR Pause drawn for old A reached replacement A");
        assert!(running(&state, &b), "a stale Pause on A reached B");
        assert_eq!(counts(&state), sends, "stale controls must preserve both send counters");

        // Each surface pauses and resumes B. A has its own later status after every press.
        assert!(printing.link_printer(&mut state, &b), "B must be picked for its live controls");
        for (round, draw) in [desktop as fn(&PrintState) -> PrintAction, wrist].into_iter().enumerate() {
            for (i, (command, gcode)) in [("pause", "PAUSE"), ("resume", "RUNNING")].into_iter().enumerate() {
                // Make the next storage reply distinguishable from the preceding one.
                printing.linked(&a).unwrap().link.send(Command::ClearError);
                wait_for("A to acknowledge its new command before the next press", || {
                    printing.poll_printer(&mut state);
                    matches!(state.printer_of(&a).unwrap().command, Some(("clean_print_error", CommandState::Failed(_))))
                });
                let action = draw(&state);
                printing.action(&mut state, &action, None);
                wait_for("B's live Pause or Resume reply and state", || {
                    printing.poll_printer(&mut state);
                    let report = state.printer_of(&b).unwrap();
                    matches!(&report.command, Some((name, CommandState::Done)) if *name == command)
                        && report.state.gcode_state.as_deref() == Some(gcode)
                });
                fence(&mut printing, &mut state, &[(&a, "a")], 2 + (2 * round + i) as u32);
                assert!(running(&state, &a), "a live control drawn for B must leave A printing");
            }
        }

        // The same two configured IDs now hold editable virtual stock. A queued row and an
        // idle Print card both offer speed, so both cached presses can outlive the retarget.
        for name in ["A", "B"] {
            let saved = Arc::make_mut(printing.virtuals.as_mut().unwrap());
            let mut twin = virtual_printer::presets().into_iter().find(|v| v.name == "two-materials").unwrap();
            twin.name = format!("twin-{}", name.to_lowercase());
            twin.configured_for = Some(name.into());
            saved.printers.push(twin);
            saved.disconnected.insert(name.into());
        }
        printing.ensure_link(&mut state, &b).unwrap();
        assert!(printing.link_printer(&mut state, &a), "A must be selected in Virtual mode");
        wait_for("both virtual workers to report their editable stock", || {
            printing.poll_printer(&mut state);
            [&a, &b].iter().all(|id| state.printer_of(id).is_some_and(|p| p.virtual_printer && p.state.trays().next().is_some()))
        });
        let id = "queued-a".to_string();
        state.follow.jobs.push(CommittedJob { meta: Arc::new(JobMeta { id: id.clone(), printer: a.id(), virtual_printer: true, ..Default::default() }), state: JobState::Queued, ..Default::default() });
        state.follow.picked = Some(id);
        let card = job_view(&state, 0.0).expect("A's queued job must draw its card");
        assert!(card.virtual_speed.is_some(), "A's queued card must offer speed");
        let job_speed = PrintAction::SetVirtualSpeed(card.control_destination(&state).unwrap(), Speed::Times(10.0));
        apply(&mut state, &PrintAction::AskPrint(true));
        let (dest, _) = confirm_speed(&state).expect("A's Print card must offer speed");
        let print_speed = PrintAction::SetVirtualSpeed(dest, Speed::Times(60.0));
        let owner = EditOwner::new(PrinterScope::Target, &state);
        let stock = |p: &Printing, id: &PrinterChoice| p.virtual_for(id).unwrap().slots.clone();
        let printer = printing.virtual_for(&a).unwrap();
        let tray = &printer.slots[0];
        let heads = virtual_heads(printer);
        let pos = colours::Position::parse(&heads, &colours::head_word(&heads, tray.head), &tray.tray).unwrap();
        let edit = PrintAction::EditTray(owner, pos, colours::TrayEdit::Material("changed-material".into()));
        let stocks = [&a, &b].map(|id| stock(&printing, id));
        let trays = |s: &PrintState| [&a, &b].map(|id| s.printer_of(id).unwrap().state.trays()
            .map(|(side, t)| (side, t.clone())).collect::<Vec<_>>());
        let before_trays = trays(&state);
        let speeds = |s: &PrintState| [&a, &b].map(|id| s.printer_of(id).unwrap().virtual_speed);
        let before = speeds(&state);
        assert!(printing.link_printer(&mut state, &b), "B must be shown before A's old edits arrive");
        for action in [job_speed, print_speed, edit] { printing.action(&mut state, &action, None); }
        for id in [&a, &b] { printing.linked(id).unwrap().link.send(Command::CheckStorage); }
        wait_for("both virtual workers to answer after A's stale edits", || {
            printing.poll_printer(&mut state);
            [&a, &b].iter().all(|id| state.printer_of(id).unwrap().storage_files.is_some())
        });
        assert_eq!(speeds(&state), before, "stale job-card and Print-card speeds must leave both printers' speeds unchanged");
        assert_eq!([&a, &b].map(|id| stock(&printing, id)), stocks, "a stale tray edit must leave both printers' stock unchanged");
        assert_eq!(trays(&state), before_trays, "both virtual reports must keep their original trays");
        assert!(state.links.note.contains("printer changed"), "a stale tray edit must explain why it was refused");

        apply(&mut state, &PrintAction::AskPrint(true));
        let (current, _) = confirm_speed(&state).expect("B's current Print card must offer speed");
        printing.action(&mut state, &PrintAction::SetVirtualSpeed(current, Speed::Times(60.0)), None);
        wait_for("B's own virtual speed press to reach B", || {
            printing.poll_printer(&mut state);
            state.printer_of(&b).unwrap().virtual_speed == Speed::Times(60.0)
        });
        assert_eq!(speeds(&state), [before[0], Speed::Times(60.0)], "a live speed edit must change only the shown virtual printer");
    }

    #[test]
    fn admission_tickets_keep_completions_and_cancel_with_their_jobs() {
        use fab_printer_link::{Command, PrinterLink};
        use std::fs;

        const CHILD: &str = "FAB_TEST_ADMISSION_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = std::env::temp_dir().join(format!("fab-admission-{}", std::process::id()));
            fs::create_dir(&home).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "print::tests::admission_tickets_keep_completions_and_cancel_with_their_jobs", "--nocapture"])
                .env(CHILD, "1").env("MAKEPAD_TEST_HOME", &home).status().unwrap();
            fs::remove_dir_all(home).unwrap();
            assert!(status.success(), "the isolated admission case must pass");
            return;
        }
        let home = PathBuf::from(std::env::var_os("MAKEPAD_TEST_HOME").unwrap());
        second_family_profiles::install(&home);
        let dirs = [makepad_fab_settings::home::vendor_data_dir_in(&home, makepad_fab_settings::profiles::SLICER_APPS[1])];
        let catalog = Arc::new(catalog_in(&dirs, &home.join("imports"), &[]).unwrap());
        let model = second_family_profiles::model();
        let [a, b] = ["A", "B"].map(|n| PrinterChoice::Real(n.into()));
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        let mut printing = Printing { virtuals: Some(Arc::new(Saved::default())), ..Default::default() };
        printing.event(&mut state, &PrintEvent::Catalog(Some(catalog)));
        for (id, file, spool) in [(&a, "a", "1969D4FF"), (&b, "b", "EF120AFF")] {
            let path = home.join(file);
            fs::write(&path, format!("@head 0 1 PLA {spool}\n")).unwrap();
            printing.install(&mut state, id, PrinterLink::simulate_moonraker(path, &model), false);
        }
        // Warm the replacement in parallel with the two installed links.
        let replacement = PrinterLink::simulate_moonraker(home.join("a"), &model);
        replacement.set_heads(&model, 4);
        printing.link_printer(&mut state, &a);
        apply(&mut state, &PrintAction::AskPrint(true));
        assert!(matches!(&state.confirm_print, Some(PrintConfirm::AwaitingReport(id)) if id == &a),
            "a card opened before A reports must wait for A");
        let mut plate = fleet_plate(&printing);
        let ready = |state: &PrintState, id: &PrinterChoice| state.printer_of(id).is_some_and(|s|
            s.state.storage == Some(true) && s.state.trays().any(|(_, t)| t.present == Some(true) && t.material.as_deref() == Some("PLA")));
        wait_for("both printers' spools and storage", || {
            poll_fleet(&mut printing, &mut state, &mut plate);
            ready(&state, &a) && ready(&state, &b)
        });
        state.bind_print_ticket();
        assert_eq!(state.confirm_print, state.ticket_for(&a).map(PrintConfirm::Filament), "the first report must bind A's open card");
        let mut runtime = settle_fleet_plate(&mut printing, &mut state, &plate);

        let open = |s: &mut PrintState| {
            apply(s, &PrintAction::AskPrint(true));
            apply(s, &PrintAction::AcceptErrors(true));
            apply(s, &PrintAction::SetPrintOption(PrintOption::PlateClear, true));
            let Some(PrintConfirm::Filament(ticket)) = &s.confirm_print else { panic!("the card must show its bound printer") };
            PrintAction::SendToPrinter { ticket: ticket.clone(), preview: s.preview.as_ref().unwrap().id }
        };
        let hold = |p: &mut Printing, s: &mut PrintState, r: &mut FleetRuntime| {
            let press = open(s);
            p.test_packages = Some(Vec::new());
            p.action(s, &press, None);
            apply(s, &press);
            let id = s.sending_for(&s.links.picked).unwrap_or_else(|| panic!("the confirmed job must be admitted: {:?}", s.print_blocked.get(&s.links.picked))).job.clone();
            let done = r.next(|ev| matches!(ev, PrintEvent::Packaged { .. }));
            p.event(s, &done);
            let (attempt, result) = p.test_packages.take().unwrap().pop().expect("a held package result");
            assert!(matches!(result, Packaged::Checked(_)), "the held package must pass validation: {result:?}");
            (id, PrintEvent::Packaged { id: attempt, result })
        };
        let retarget = |p: &mut Printing, s: &mut PrintState, plate: &mut Evaluated, id: &PrinterChoice| {
            let pick_action = PrintAction::LinkPrinter(EditOwner::new(PrinterScope::Target, s), id.clone());
            assert!(p.action(s, &pick_action, None), "retargeting must select the other held link");
            remap(p, s, plate);
            crate::live_slice::set_print_setup(p.check_setup(s));
        };

        let remember_plate = |p: &Printing, s: &PrintState, plate: &Evaluated| {
            let rows = s.colors.rows.clone();
            let materials = s.settings.materials.clone();
            let unprinted = s.unprinted.clone();
            let moves = s.head_moves.clone();
            let revisions = crate::live_slice::revisions();
            let key = crate::live_slice::slice_key(plate);
            let gen = p.gen;
            let status = s.status.clone();
            assert!(s.settled && p.slice_job.is_none() && p.live_job.is_none(), "B must start settled with no slice or live job");
            move |p: &Printing, s: &PrintState, plate: &Evaluated| {
                assert_eq!(s.colors.rows, rows, "A's job must preserve B's mapping rows and positions");
                assert_eq!(s.settings.materials, materials, "A's job must preserve B's materials");
                assert_eq!(s.unprinted, unprinted, "A's job must preserve B's unprinted colours");
                assert_eq!(s.head_moves, moves, "A's job must preserve B's head moves");
                assert_eq!(crate::live_slice::revisions(), revisions, "A's job must preserve B's live revisions");
                assert_eq!(crate::live_slice::slice_key(plate), key, "A's job must preserve B's plate and settings key");
                assert_eq!(p.gen, gen, "A's job must preserve B's slice generation");
                assert_eq!(s.status, status, "A's job must preserve B's slice status");
                assert!(s.settled && p.slice_job.is_none() && p.live_job.is_none(), "B must stay settled without a slice or live job");
            }
        };
        let starts = |file: &str| fs::read_to_string(fab_printer_link::sim::started_path(&home.join(file))).unwrap_or_default();
        let last_start_is = |file: &str, job: &JobMeta| {
            let filename = fab_printer_link::job::plain_file_name(&job.name);
            starts(file).lines().last().is_some_and(|line| line.contains(&format!("FILENAME=\"{filename}\"")))
        };
        let report = |file: &str, text: &str| {
            use std::io::Write;
            writeln!(fs::OpenOptions::new().append(true).open(home.join(file)).unwrap(), "{text}").unwrap();
        };
        let stop_flag = |p: &Printing, id: &str| p.packaging.iter().find_map(|pack|
            matches!(&pack.to, PackageFor::Printer(send) if send.meta.id == id).then(|| pack.stop.clone())).unwrap();

        // Release both held packages in reverse order. Give each plate a distinct uploaded name.
        let (a_job, a_done) = hold(&mut printing, &mut state, &mut runtime);
        retarget(&mut printing, &mut state, &mut plate, &b);
        plate.plate.parts[0].object = "second-plate".into();
        runtime.settle(&mut printing, &mut state, &plate);
        let (b_job, b_done) = hold(&mut printing, &mut state, &mut runtime);
        assert_eq!(state.sending.len(), 2, "each printer must admit its own package");
        let a_before = state.printer_of(&a).unwrap().job_sends;
        let b_before = state.printer_of(&b).unwrap().job_sends;
        // Target B completes while Monitor shows A, and B's stored report predates the hand-off.
        printing.action(&mut state, &PrintAction::ShowPrinter(Some(a.clone())), None);
        assert_eq!(state.follow.reporting_printer.as_ref(), Some(&a), "Monitor must show A before B's completion");
        let (rows, revisions, key, gen) = (state.colors.rows.clone(), crate::live_slice::revisions(), crate::live_slice::slice_key(&plate), printing.gen);
        assert_eq!(printing.event(&mut state, &b_done), PrintOutcome::Target, "B's completion must reach its target");
        assert_eq!(state.follow.reporting_printer.as_ref(), Some(&a), "B's completion must leave Monitor on A");
        assert_eq!(state.follow.job_of(&b_job).map(|j| &j.state), Some(&JobState::Sent), "rechecking B's older stored report must not end the job just handed to B");
        assert!(state.colors.rows == rows && crate::live_slice::revisions() == revisions && crate::live_slice::slice_key(&plate) == key && printing.gen == gen,
            "B's completion while A is shown must leave the plate's mapping, live revisions, key and generation alone");
        printing.action(&mut state, &PrintAction::ShowPrinter(None), None);
        let before_a = remember_plate(&printing, &state, &plate);
        assert_eq!(printing.event(&mut state, &a_done), PrintOutcome::JobRows, "A's background completion must redraw job rows only");
        before_a(&printing, &state, &plate);
        assert_eq!(state.print_blocked.get(&b), None, "B must have no refusal from A");
        for id in [&a_job, &b_job] {
            assert_eq!(state.follow.job_of(id).map(|j| &j.state), Some(&JobState::Sent), "both reverse-order packages must be handed to their confirmed printers");
        }
        assert_ne!(state.follow.job_of(&a_job).unwrap().meta.name, state.follow.job_of(&b_job).unwrap().meta.name, "the simulators must be able to distinguish the two package names");

        // Withhold the UI poll of A's acknowledgement. Even a fast worker cannot close this test window.
        retarget(&mut printing, &mut state, &mut plate, &a);
        runtime.settle(&mut printing, &mut state, &plate);
        assert_eq!(state.printer_of(&a).unwrap().job_sends, a_before, "A's stored report must still predate the hand-off");
        assert!(state.printers.handed(&a).is_some(), "A must hold its unacknowledged hand-off");
        let (quick, quick_done) = hold(&mut printing, &mut state, &mut runtime);
        printing.event(&mut state, &quick_done);
        assert_eq!(state.follow.job_of(&quick).map(|j| &j.state), Some(&JobState::Queued), "a quick second Start must queue behind A's hand-off");
        printing.linked(&a).unwrap().link.send(Command::CheckStorage);
        printing.linked(&b).unwrap().link.send(Command::CheckStorage);
        wait_for("both ordered storage replies after the reverse hand-offs", || {
            printing.poll_printer(&mut state);
            state.printer_of(&a).unwrap().storage_files.is_some() && state.printer_of(&b).unwrap().storage_files.is_some()
        });
        assert_eq!(state.printer_of(&a).unwrap().job_sends, a_before + 1, "A must receive exactly its own reverse-order package");
        assert_eq!(state.printer_of(&b).unwrap().job_sends, b_before + 1, "B must receive exactly its own job");
        wait_for("the simulator starts to reach both report files", || !starts("a").is_empty() && !starts("b").is_empty());
        assert!(last_start_is("a", &state.follow.job_of(&a_job).unwrap().meta), "A must start A's package");
        assert!(last_start_is("b", &state.follow.job_of(&b_job).unwrap().meta), "B must start B's package");
        assert!(state.printers.handed(&a).is_none() && state.printers.handed(&b).is_none(), "reports acknowledging both sends must release both reservations");
        for file in ["a", "b"] { report(file, r#"{"print_stats":{"state":"complete"}}"#); }
        wait_for("both completed printers to accept their next jobs", || {
            printing.poll_printer(&mut state);
            [&a, &b].iter().all(|id| state.printer_of(id).unwrap().state.gcode_state.as_deref() == Some("FINISH") && !state.printer_busy_for(id))
        });

        // Retire a link with a checked package held and a second confirmation still open.
        let (queued, stale_package) = hold(&mut printing, &mut state, &mut runtime);
        let stale = open(&mut state);
        printing.retire_link(&mut state, &a, false);
        printing.install(&mut state, &a, replacement, false);
        wait_for("A's replacement to report its own spools", || {
            printing.poll_printer(&mut state);
            ready(&state, &a)
        });
        let stale_sends = state.printer_of(&a).unwrap().job_sends;
        printing.event(&mut state, &stale_package);
        assert_eq!(state.print_blocked.get(&a), Some(STALE_DISPATCH), "a package confirmed for a retired epoch must be refused");
        assert!(jobs::read_package(&jobs::jobs_dir(), &queued).is_ok(), "a stale dispatch must retain its checked files");
        assert_eq!(state.follow.job_of(&queued).unwrap().state, JobState::Queued, "the replaced link must retain its queued job");
        state.bind_print_ticket();
        assert!(printing.send_checks(&state, &state.print_options).is_ok(), "A's replacement must otherwise accept the settled slice");
        let before = printing.last_attempt;
        printing.action(&mut state, &stale, None);
        assert_eq!(printing.last_attempt, before, "Start from a replaced link epoch must package nothing");
        assert_eq!(state.print_blocked.get(&a), Some(STALE_TICKET), "a replaced link must explain the stale confirmation");
        apply(&mut state, &PrintAction::AskPrint(false));
        let PrintAction::SendToPrinter { ticket, preview } = open(&mut state) else { unreachable!() };
        printing.action(&mut state, &PrintAction::SendToPrinter { ticket, preview: preview.wrapping_add(1) }, None);
        assert_eq!(printing.last_attempt, before, "Start for a different preview must package nothing");
        assert_eq!(state.print_blocked.get(&a), Some(STALE_PREVIEW), "a different preview must explain the stale slice");
        apply(&mut state, &PrintAction::AskPrint(false));

        let initial_a = state.printer_of(&a).unwrap().job_sends;
        assert_eq!(initial_a, stale_sends, "releasing the stale package must preserve the new link's count");
        fs::remove_file(fab_printer_link::sim::started_path(&home.join("a"))).unwrap();
        let dir = jobs::jobs_dir();
        let epoch = state.printers.epoch_of(&a);
        let (spool, spool_done) = hold(&mut printing, &mut state, &mut runtime);
        let sliced = printing.last.as_ref().unwrap();
        let used_tray = sliced.trays[sliced.used[0]].expect("the admitted job must use a loaded tray");
        let material_reported = |s: &PrintState, material: &str| s.printer_of(&a).unwrap().state.trays()
            .any(|(_, t)| t.id == Some(used_tray) && t.material.as_deref() == Some(material) && t.present == Some(true));
        report("a", "@head 0 1 PETG 1969D4FF");
        wait_for("A's used head to report PETG", || { printing.poll_printer(&mut state); material_reported(&state, "PETG") });
        let spool_sends = state.printer_of(&a).unwrap().job_sends;
        assert_eq!(state.printers.epoch_of(&a), epoch, "a spool edit must leave A's incarnation intact");
        printing.event(&mut state, &spool_done);
        let refusal = state.print_blocked.get(&a).unwrap_or_default();
        assert!(refusal.contains("PETG") && refusal.contains("PLA"), "the spool refusal must name the reported and required materials: {refusal}");
        assert!(state.follow.job_of(&spool).is_none(), "a tray mismatch must discard the refused package");
        runtime.next(|ev| matches!(ev, PrintEvent::JobFilesRemoved(id) if id == &spool));
        report("a", "@head 0 1 PLA 1969D4FF");
        wait_for("A's used head to report PLA again", || { printing.poll_printer(&mut state); material_reported(&state, "PLA") });

        // Cancel B while A holds both a package and a genuine refusal. Keep that same A for the opposite cancel.
        let (cancel_a, cancel_a_done) = hold(&mut printing, &mut state, &mut runtime);
        let stop_a = stop_flag(&printing, &cancel_a);
        printing.action(&mut state, &stale, None);
        assert_eq!(state.print_blocked.get(&a), Some(STALE_TICKET), "A must own a real refused press before B cancels");
        retarget(&mut printing, &mut state, &mut plate, &b);
        runtime.settle(&mut printing, &mut state, &plate);
        let (cancel_b, cancel_b_done) = hold(&mut printing, &mut state, &mut runtime);
        printing.action(&mut state, &PrintAction::CancelSend(cancel_b.clone()), None);
        assert!(!stop_a.load(Ordering::Relaxed), "cancelling B must leave A's sibling package running");
        assert!(state.follow.job_of(&cancel_b).is_none() && state.sending_for(&b).is_none(), "B's cancelled row and admission must go");
        assert_eq!(state.follow.job_of(&cancel_a).unwrap().state, JobState::Preparing, "A's sibling row must stay Preparing");
        assert_eq!(state.sending_for(&a).unwrap().job, cancel_a, "A's sibling must keep its admission");
        assert_eq!(state.print_blocked.get(&b), Some("Cancelled: nothing went to the printer."), "B must own its cancellation");
        assert_eq!(state.print_blocked.get(&a), Some(STALE_TICKET), "B's cancel must preserve A's refusal");
        printing.event(&mut state, &cancel_b_done);
        runtime.next(|ev| matches!(ev, PrintEvent::JobFilesRemoved(id) if id == &cancel_b));
        assert!(!dir.join(&cancel_b).exists() && jobs::read_package(&dir, &cancel_a).is_ok(), "only the cancelled package's files must go");

        let (survivor, survivor_done) = hold(&mut printing, &mut state, &mut runtime);
        let cancelled_sends = state.printer_of(&a).unwrap().job_sends;
        let b_before = state.printer_of(&b).unwrap().job_sends;
        printing.action(&mut state, &PrintAction::CancelSend(cancel_a.clone()), None);
        printing.event(&mut state, &cancel_a_done);
        runtime.next(|ev| matches!(ev, PrintEvent::JobFilesRemoved(id) if id == &cancel_a));
        printing.event(&mut state, &survivor_done);
        assert_eq!(state.follow.job_of(&survivor).unwrap().state, JobState::Sent, "B's held package must go out after cancelling A");
        wait_for("B to receive its surviving job", || { printing.poll_printer(&mut state); state.printer_of(&b).unwrap().job_sends > b_before });
        assert!(state.follow.job_of(&cancel_a).is_none() && !dir.join(&cancel_a).exists(), "the cancelled A row and files must go");
        // All negative dispatches on the replacement A precede the same ordered storage reply below.
        let start_queued = |p: &mut Printing, s: &mut PrintState| {
            apply(s, &PrintAction::PickJob(Some(queued.clone())));
            apply(s, &PrintAction::AskStartJob(Some(queued.clone())));
            let press = PrintAction::StartJob { id: queued.clone(), ticket: s.queued_ticket(&s.follow.shown().unwrap().meta).expect("the queued row must resolve its own printer") };
            p.action(s, &press, None);
            apply(s, &press);
            p.starting.last().cloned().expect("the queued job must have a live recheck")
        };
        let before_row_start = remember_plate(&printing, &state, &plate);
        let b_sends = state.printer_of(&b).unwrap().job_sends;
        let first = start_queued(&mut printing, &mut state);
        let old = runtime.next(|ev| matches!(ev, PrintEvent::JobChecked { attempt, .. } if *attempt == first.1));
        assert!(matches!(&old, PrintEvent::JobChecked { result: Ok(_), .. }), "attempt one must have a checked package");
        printing.action(&mut state, &PrintAction::CancelSend(queued.clone()), None);
        assert_eq!(state.follow.job_of(&queued).unwrap().state, JobState::Queued, "cancelling a recheck must keep its queued row");
        let second = start_queued(&mut printing, &mut state);
        assert_ne!(first.1, second.1, "restarting the same job must allocate a new attempt");
        let current = runtime.next(|ev| matches!(ev, PrintEvent::JobChecked { attempt, .. } if *attempt == second.1));
        let sends = state.printer_of(&a).unwrap().job_sends;
        assert_eq!(sends, initial_a, "no rejected or cancelled package may have reached A");
        assert!(state.printer_of(&a).unwrap().storage_files.is_none(), "A must still be waiting for its first storage listing");
        printing.event(&mut state, &old);
        // A same-link command behind any erroneous Print proves the worker processed the queue.
        printing.linked(&a).unwrap().link.send(Command::CheckStorage);
        wait_for("A's storage reply after the old recheck", || {
            printing.poll_printer(&mut state);
            state.printer_of(&a).unwrap().storage_files.is_some()
        });
        let observed = state.printer_of(&a).unwrap().job_sends;
        assert_eq!(observed, stale_sends, "replacing A must send nothing to the new incarnation");
        assert_eq!(observed, spool_sends, "a changed spool must receive no Print");
        assert_eq!(observed, cancelled_sends, "cancelling A must send nothing on A's link");
        assert_eq!(observed, sends, "a cancelled recheck must never hand a job to the link");
        assert_eq!(state.follow.job_of(&queued).unwrap().state, JobState::Preparing, "the old recheck must leave the new row Preparing");
        assert_eq!(printing.starting.last(), Some(&second), "the old recheck must leave attempt two live");
        assert_eq!(state.sending_for(&a).unwrap().job, queued, "the old recheck must preserve attempt two's admission");
        assert_eq!(state.print_blocked.get(&a), None, "the old recheck must leave attempt two's refusal alone");
        assert_eq!(printing.event(&mut state, &current), PrintOutcome::JobRows, "the queued A start from B must update only the rows");
        assert_eq!(state.follow.job_of(&queued).unwrap().state, JobState::Sent, "attempt two must hand off its checked job");
        before_row_start(&printing, &state, &plate);
        wait_for("A to receive attempt two", || {
            printing.poll_printer(&mut state);
            state.printer_of(&a).unwrap().job_sends == sends + 1 && !starts("a").is_empty()
        });
        assert!(last_start_is("a", &state.follow.job_of(&queued).unwrap().meta), "queued A must start its own file on A");
        assert_eq!(state.printer_of(&b).unwrap().job_sends, b_sends, "queued A must send nothing to B");
    }

    #[test]
    fn background_reports_leave_the_target_plate_and_slice_alone() {
        use fab_printer_link::{model::Colour, PrinterLink};
        use std::{fs, io::Write};

        // Both the publication counter and the live slicer belong to the process.
        const CHILD: &str = "FAB_TEST_FLEET_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = std::env::temp_dir().join(format!("fab-fleet-{}", std::process::id()));
            fs::create_dir(&home).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "print::tests::background_reports_leave_the_target_plate_and_slice_alone", "--nocapture"])
                .env(CHILD, "1").env("MAKEPAD_TEST_HOME", &home).status().unwrap();
            fs::remove_dir_all(home).unwrap();
            assert!(status.success(), "isolated two-printer case failed");
            return;
        }
        let home = std::path::PathBuf::from(std::env::var_os("MAKEPAD_TEST_HOME").unwrap());
        let (a_file, b_file) = (home.join("a.jsonl"), home.join("b.jsonl"));
        fs::write(&a_file, "@head 0 1 PLA 1969D4FF\n").unwrap();
        fs::write(&b_file, "@head 0 1 PETG EF120AFF\n@head 3 1 TPU 16CF51FF\n").unwrap();
        let (a, b) = (PrinterChoice::Real("A".into()), PrinterChoice::Real("B".into()));
        let presets = virtual_printer::presets();
        let single = presets.iter().find(|p| p.name == "two-materials").unwrap();
        second_family_profiles::install(&home);
        // Two imported machines of A's model. The parent's preset still slices the reference plate.
        let imports = home.join("imports");
        write_wide_machine(&imports, single, 380, 0.6);
        let raw = virtual_printer::builtin_presets(std::slice::from_ref(single)).remove(0);
        fs::write(imports.join("machine/standard.json"), makepad_fab_settings::import::preset_json(&raw)).unwrap();
        let catalog = catalog_in(&ProfileStore::default_data_dirs(), &home.join("imports"), std::slice::from_ref(single)).unwrap();
        let mut printing = Printing { catalog: Some(Arc::new(catalog)), ..Default::default() };
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        state.links.picked = a.clone();
        state.settings.use_installed = true;
        state.settings.machine = single.machine_preset_name();
        state.settings.process = virtual_printer::PROCESS.into();
        printing.load_base_values(&mut state);
        printing.install(&mut state, &a, PrinterLink::simulate_moonraker(a_file, &single.model()), false);

        let mut plate = fleet_plate(&printing);
        let low = TrayId { ams: 0, slot: 0 };
        let high = TrayId { ams: 3, slot: 0 };
        wait_for("A must report its blue spool through its one watched head", || {
            poll_fleet(&mut printing, &mut state, &mut plate);
            state.target_printer().is_some_and(|s| s.state.extruders.len() == 1
                && s.state.tray(low).is_some_and(|t| t.colour == Colour::parse("1969D4FF")))
        });
        assert!(state.colors.rows.iter().any(|r| r.used && r.pos.is_some() && r.spool().is_some()), "A must have a mapped print colour");

        let mut fleet = settle_fleet_plate(&mut printing, &mut state, &plate);
        let status = state.status.clone();
        let generation = printing.gen;
        let revisions = crate::live_slice::revisions().unwrap();
        let input_key = crate::live_slice::slice_key(&plate);
        assert_eq!(printing.figures_of, Some(input_key), "the saved input key must identify A's settled plate and settings");
        let rows = state.colors.rows.clone();
        let materials = state.settings.materials.clone();
        let unprinted = state.unprinted.clone();
        let moves = state.head_moves.clone();
        let a_report = state.target_printer().unwrap().clone();
        assert!(printing.slice_job.is_none() && printing.live_job.is_none(), "A's settled plate must have no slice jobs on the board");

        // Keep B outside the fleet until it has an unread IDLE publication. A consumes the
        // global change before install, so only a fresh entry can deliver B on the next event.
        let b_model = second_family_profiles::model();
        let mut link = PrinterLink::simulate_moonraker(b_file.clone(), &b_model);
        // The pending report already has a different spool. Only the fleet can widen this watch to head four.
        link.set_heads(&b_model, 1);
        wait_for("B must report its one watched red spool before install", || {
            link.poll().is_some_and(|s| s.state.gcode_state.as_deref() == Some("IDLE") && s.state.extruders.len() == 1
                && s.state.tray(low).is_some_and(|t| t.colour == Colour::parse("EF120AFF")))
        });
        let published = fab_printer_link::published();
        let mut file = fs::OpenOptions::new().append(true).open(b_file).unwrap();
        writeln!(file, r#"{{"print_stats":{{"state":"standby","filename":"cube.gcode","info":{{"total_layer":3}}}}}}"#).unwrap();
        wait_for("B must publish its pending IDLE report before install", || fab_printer_link::published() != published);
        poll_fleet(&mut printing, &mut state, &mut plate);

        let sent = |id: &str, pick: &PrinterChoice| CommittedJob::restored(
            JobMeta { id: id.into(), name: "cube".into(), printer: pick.id(), layers: 3, ..Default::default() },
            SavedState { state: JobState::Sent, ..Default::default() }, 0.0, 0.0);
        state.follow.jobs.push(sent("a-job", &a));
        printing.install(&mut state, &b, link, false);
        let first = poll_fleet(&mut printing, &mut state, &mut plate);
        let check_materials = |state: &PrintState| {
            assert_eq!(state.colors.rows, rows, "B's report must leave A's mapped colour rows and positions unchanged");
            assert_eq!(state.settings.materials, materials, "B's report must leave A's material settings unchanged");
            assert_eq!(state.unprinted, unprinted, "B's report must leave A's unprinted colours unchanged");
            assert_eq!(state.head_moves, moves, "B's report must leave A's head moves unchanged");
        };
        check_materials(&state);
        assert!(first.others && !first.target, "freshly installed B must deliver its pending report without a new publication or a target remap");
        assert_eq!(state.printer_of(&b).unwrap().state.gcode_state.as_deref(), Some("IDLE"), "B's first fleet report must be IDLE");
        assert_eq!(state.follow.job_of("a-job").unwrap().state, JobState::Sent, "B's IDLE must leave A's job Sent");
        wait_for("B's profile must subscribe its link to the fourth head and its green spool", || {
            let flags = poll_fleet(&mut printing, &mut state, &mut plate);
            check_materials(&state);
            assert!(!flags.target, "B's subscribed-head report must only redraw");
            state.printer_of(&b).is_some_and(|s| s.model == b_model && s.state.extruders.len() == 4
                && s.state.tray(high).is_some_and(|t| t.colour == Colour::parse("16CF51FF")))
        });
        state.follow.jobs.push(sent("b-job", &b));
        writeln!(file, r#"{{"print_stats":{{"state":"complete","filename":"cube.gcode","info":{{"total_layer":3}}}}}}"#).unwrap();
        wait_for("B must report FINISH for the same named job", || {
            let flags = poll_fleet(&mut printing, &mut state, &mut plate);
            check_materials(&state);
            assert!(!flags.target, "B's terminal report must only redraw");
            state.printer_of(&b).unwrap().state.gcode_state.as_deref() == Some("FINISH")
        });
        assert_eq!(state.follow.job_of("a-job").unwrap().state, JobState::Sent, "B's same-named FINISH must leave A's job Sent");
        assert_eq!(state.follow.job_of("b-job").unwrap().state, JobState::Finished, "B's FINISH must reconcile B's own job");
        assert!(Arc::ptr_eq(state.target_printer().unwrap(), &a_report), "A must keep its own snapshot");
        assert_eq!(crate::live_slice::revisions(), Some(revisions), "B must leave A's live input and served revisions unchanged");
        assert_eq!(crate::live_slice::slice_key(&plate), input_key, "B must leave A's plate and settings input key unchanged");
        assert_eq!(printing.gen, generation, "B must not ask for a new slice generation");
        assert_eq!(state.status, status, "B must leave A's settled slice status unchanged");
        assert!(state.settled && !state.stale && printing.slice_job.is_none() && printing.live_job.is_none(), "B must neither request nor start a slice for A");
        check_installed_machine_selection(&mut fleet, &home, single);
        check_machine_bindings(&mut printing, &mut state, &mut plate, &home, single);
    }

    #[test]
    fn configured_fleet_starts_in_saved_modes_and_keeps_the_target_isolated() {
        use fab_printer_link::{ConnectionStatus, PrinterLink};
        use std::{cell::RefCell, fs, io::Write, rc::Rc};

        const CHILD: &str = "FAB_TEST_FLEET_STARTUP_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = std::env::temp_dir().join(format!("fab-fleet-startup-{}", std::process::id()));
            fs::create_dir(&home).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "print::tests::configured_fleet_starts_in_saved_modes_and_keeps_the_target_isolated", "--nocapture"])
                .env(CHILD, "1").env("MAKEPAD_TEST_HOME", &home).env_remove("FAB_PRINTER_VIRTUAL").status().unwrap();
            fs::remove_dir_all(home).unwrap();
            assert!(status.success(), "isolated configured fleet case failed");
            return;
        }
        let home = PathBuf::from(std::env::var_os("MAKEPAD_TEST_HOME").unwrap());
        let presets = virtual_printer::presets();
        let single = presets.iter().find(|p| p.name == "two-materials").unwrap();
        let four = presets.iter().find(|p| p.name == "four-tools").unwrap();
        let imports = home.join("imports");
        let catalog = Arc::new(catalog_in(&[], &imports, &[single.clone(), four.clone()]).unwrap());
        let missing = Arc::new(catalog_in(&[], &imports, std::slice::from_ref(single)).unwrap());
        let [a, b, c] = ["A", "B", "C"].map(|name| PrinterChoice::Real(name.into()));
        let startup = |names: &[&str], catalog: &Arc<Catalog>| {
            fs::write(home.join("A"), "@head 0 1 PLA 1969D4FF\n").unwrap();
            fs::write(home.join("C"), "@head 0 1 PETG EF120AFF\n").unwrap();
            let mut twin = four.clone();
            twin.name = "b-twin".into();
            twin.configured_for = Some("B".into());
            twin.source = VirtualSource::Twin { preset: four.machine_preset_name(), model: four.model(), source: None };
            let saved = Saved { picked: a.id(), printers: vec![twin], disconnected: ["B".into()].into(), bindings: Default::default() };
            // An in-memory Moonraker session enters the protocol counters too. Establish
            // the fixture connections before measuring anything Fab does with their handles.
            let model = single.model();
            // Start every simulator before waiting on any: they connect side by side, so their
            // server-info rounds overlap instead of adding up.
            let mut prepared: HashMap<String, PrinterLink> = names.iter().filter(|n| matches!(**n, "A" | "C"))
                .map(|&name| (name.to_string(), PrinterLink::simulate_moonraker(home.join(name), &model))).collect();
            for link in prepared.values_mut() {
                wait_for("both the simulator status socket and its server-info request", || {
                    link.poll().is_some_and(|s| s.status == ConnectionStatus::Connected
                        && !s.state.details.iter().any(|(key, _)| key == "Waiting"))
                });
                link.set_heads(&model, 1); // Publish the subscribed state for the newly installed handle.
            }
            let counts = fab_printer_link::entry_counts();
            let calls = Rc::new(RefCell::new(Vec::<String>::new()));
            let (record, dir, prepared) = (calls.clone(), home.clone(), RefCell::new(prepared));
            let mut printing = Printing { real_constructor: Some(Box::new(move |name| {
                record.borrow_mut().push(name.into());
                prepared.borrow_mut().remove(name).unwrap_or_else(|| PrinterLink::simulate_moonraker(dir.join(name), &model))
            })), ..Default::default() };
            let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
            state.settings.machine = single.machine_preset_name();
            state.settings.process = virtual_printer::PROCESS.into();
            state.settings.use_installed = true;
            printing.event(&mut state, &PrintEvent::PrinterConfigs {
                names: names.iter().map(|n| n.to_string()).collect(), presets: vec![], loadouts: LoadoutFiles::new(),
            });
            assert!(printing.fleet.is_empty() && calls.borrow().is_empty(), "no worker may start before modes are known");
            printing.event(&mut state, &PrintEvent::VirtualPrinters { saved, catalog: Some(catalog.clone()), kept_as: None });
            printing.event(&mut state, &PrintEvent::Catalog(Some(catalog.clone())));
            (printing, state, calls, counts)
        };
        let (_, baseline, _, baseline_counts) = startup(&["A"], &catalog);
        assert_eq!(fab_printer_link::entry_counts(), baseline_counts, "single-printer startup must reuse its injected worker");
        let (mut printing, mut state, calls, counts) = startup(&["A", "B", "C"], &catalog);
        assert_eq!(calls.borrow().as_slice(), ["A", "C"], "only Connected A and C may reach the real constructor");
        assert_eq!(state.links.picked, a, "startup must restore A as the target");
        assert_eq!(printing.fleet.len(), 3, "startup must install exactly the three configured printers");
        assert!(!printing.linked(&a).unwrap().virtual_mode && !printing.linked(&c).unwrap().virtual_mode
            && printing.linked(&b).unwrap().virtual_mode, "A and C must hold Connected workers and B a virtual worker");
        assert_ne!(baseline.settings.machine, four.machine_preset_name(), "the single-printer baseline must distinguish B's machine");
        assert_eq!(state.settings, baseline.settings, "the target machine and materials must match startup with A alone");
        let epoch = |p: &Printing, id: &PrinterChoice| p.linked(id).map(|e| e.epoch);
        let epochs = |p: &Printing| [epoch(p, &a), epoch(p, &b), epoch(p, &c)];
        let initial = epochs(&printing);
        let connected = |p: &PrintState, id: &PrinterChoice| p.printer_of(id).is_some_and(|s| s.status == ConnectionStatus::Connected);
        wait_for("the three workers to report", || {
            printing.poll_printer(&mut state);
            [&a, &b, &c].into_iter().all(|id| connected(&state, id))
        });
        let twin = state.printer_of(&b).unwrap();
        assert!(twin.virtual_printer && twin.name == "B" && twin.model == four.model(), "B must report its own configured twin");
        assert_eq!(fab_printer_link::entry_counts(), counts, "startup must avoid all real network and credential boundaries");

        state.print_options.plate_clear = true;
        state.confirm_print = Some(PrintConfirm::AwaitingReport(state.links.picked.clone()));
        state.confirm_stop = ControlDestination::filament(PrinterScope::Shown, &state);
        assert!(state.confirm_stop.is_some(), "A must have a stop confirmation before the retarget");
        state.follow.confirm_start = Some("a-job".into());
        let pick = |p: &mut Printing, s: &mut PrintState, id: &PrinterChoice| {
            let pick_action = PrintAction::LinkPrinter(EditOwner::new(PrinterScope::Target, s), id.clone());
            assert!(p.action(s, &pick_action, None), "the requested retarget must take effect");
        };
        pick(&mut printing, &mut state, &c);
        assert_eq!(epoch(&printing, &a), initial[0], "A stays in the fleet with its original epoch after picking C");
        assert!(state.confirm_print.is_none() && state.confirm_stop.is_none() && state.follow.confirm_start.is_none()
            && !state.print_options.plate_clear, "retargeting must clear A's confirmations and plate clearance");
        assert_eq!(state.follow.reporting_printer.as_ref(), Some(&c), "Monitor must immediately use C's stored report");
        pick(&mut printing, &mut state, &a);
        assert_eq!(epochs(&printing), initial, "picking A again must preserve every link epoch");
        pick(&mut printing, &mut state, &PrinterChoice::None);
        assert_eq!(epochs(&printing), initial, "No printer must leave the whole fleet linked");
        assert!(state.target_printer().is_none(), "No printer must leave the plate without a target");
        pick(&mut printing, &mut state, &a);
        assert_eq!(calls.borrow().as_slice(), ["A", "C"], "retargeting must never reopen a held link");

        // Consume all of A's subscription changes before testing C's failure.
        let mut plate = fleet_plate(&printing);
        let mut a_file = fs::OpenOptions::new().append(true).open(home.join("A")).unwrap();
        writeln!(a_file, "@head 0 1 PLA 3456ABFF").unwrap();
        wait_for("A's mapped spool after retargeting", || {
            poll_fleet(&mut printing, &mut state, &mut plate);
            state.target_printer().is_some_and(|s| s.state.tray(TrayId { ams: 0, slot: 0 })
                .is_some_and(|t| t.colour == fab_printer_link::model::Colour::parse("3456ABFF")))
        });
        assert!(state.colors.rows.iter().any(|r| r.used && r.spool().is_some()), "A's settled plate must use its reported spool");
        let _runtime = settle_fleet_plate(&mut printing, &mut state, &plate);
        let a_job = JobMeta { id: "a-job".into(), name: "cube".into(), printer: a.id(), ..Default::default() };
        state.follow.jobs.push(CommittedJob::restored(a_job, SavedState { state: JobState::Sent, ..Default::default() }, 0.0, 0.0));
        let snapshot = state.target_printer().unwrap().clone();
        let (mapping, materials) = (state.colors.clone(), state.settings.materials.clone());
        let (unprinted, moves) = (state.unprinted.clone(), state.head_moves.clone());
        let revisions = crate::live_slice::revisions().unwrap();
        let key = crate::live_slice::slice_key(&plate);
        let (generation, status) = (printing.gen, state.status.clone());
        assert_eq!(printing.figures_of, Some(key), "A's settled figures must identify the tested input");
        let mut c_file = fs::OpenOptions::new().append(true).open(home.join("C")).unwrap();
        writeln!(c_file, r#"{{"webhooks":{{"state":"shutdown","state_message":"fixture shutdown"}}}}"#).unwrap();
        wait_for("C's reported firmware shutdown", || {
            let flags = poll_fleet(&mut printing, &mut state, &mut plate);
            assert!(Arc::ptr_eq(state.target_printer().unwrap(), &snapshot), "C's failure must leave A's target snapshot unchanged");
            assert!(!flags.target, "C's failure must not request a target remap");
            flags.others && state.printer_of(&c).is_some_and(|s| matches!(s.status, ConnectionStatus::Offline(_))
                && s.state.errors.iter().any(|(_, text)| text == "fixture shutdown"))
        });
        assert_eq!(state.colors, mapping, "C's failure must preserve A's mapped colours and positions");
        assert_eq!(state.settings.materials, materials, "C's failure must preserve A's materials");
        assert_eq!(state.unprinted, unprinted, "C's failure must preserve A's unprinted colours");
        assert_eq!(state.head_moves, moves, "C's failure must preserve A's head moves");
        assert_eq!(crate::live_slice::revisions(), Some(revisions), "C's failure must preserve the live slice revisions");
        assert_eq!(crate::live_slice::slice_key(&plate), key, "C's failure must preserve the plate and settings input key");
        assert_eq!(printing.gen, generation, "C's failure must preserve the slice generation");
        assert_eq!(state.status, status, "C's failure must preserve A's slice status");
        assert!(state.settled && !state.stale && printing.slice_job.is_none() && printing.live_job.is_none(),
            "C's failure must leave A settled with neither slice job on the board");
        assert_eq!(state.follow.job_of("a-job").unwrap().state, JobState::Sent, "C's failure must leave A's job Sent");

        let b_job = JobMeta { id: "b-job".into(), printer: b.id(), virtual_printer: true, ..Default::default() };
        state.follow.jobs.push(CommittedJob { meta: Arc::new(b_job), state: JobState::Sent, ..Default::default() });
        printing.event(&mut state, &PrintEvent::Catalog(Some(missing.clone())));
        assert_eq!(epochs(&printing), [initial[0], None, initial[2]], "losing B's preset must retire only B");
        assert_eq!(state.links.picked, a, "losing a background preset must preserve the target");
        let stopped = state.follow.job_of("b-job").unwrap();
        assert!(stopped.state == JobState::Stopped && stopped.stopped_reason.as_deref() == Some("The virtual print stopped when its printer was unlinked."),
            "retiring background B must stop B's own virtual job with the unlink reason");
        printing.event(&mut state, &PrintEvent::Catalog(Some(catalog.clone())));
        assert!(epoch(&printing, &b) > initial[1] && printing.linked(&b).unwrap().virtual_mode, "the returning preset must restore B's twin in a new epoch");
        assert_eq!([epoch(&printing, &a), epoch(&printing, &c)], [initial[0], initial[2]], "restoring B must preserve A's and C's workers");
        assert_eq!(calls.borrow().as_slice(), ["A", "C"], "losing and restoring a preset must never reach the real constructor");

        assert_eq!(fab_printer_link::entry_counts(), counts, "retargeting, failure and preset recovery must leave the boundary counters unchanged");

        drop(printing);
        let (mut delayed, mut delayed_state, requests, delayed_counts) = startup(&["A", "B", "C"], &missing);
        let before = epochs(&delayed);
        assert!(before[0].is_some() && before[1].is_none() && before[2].is_some(), "startup without B's preset must leave only B without a worker");
        delayed.event(&mut delayed_state, &PrintEvent::Catalog(Some(catalog)));
        assert!(delayed.linked(&b).is_some_and(|e| e.virtual_mode), "catalogue arrival must install the missing configured twin");
        assert_eq!([epoch(&delayed, &a), epoch(&delayed, &c)], [before[0], before[2]], "late catalogue arrival must preserve both Connected epochs");
        assert_eq!(requests.borrow().as_slice(), ["A", "C"], "waiting for a preset must never fall back to the real constructor");
        assert_eq!(fab_printer_link::entry_counts(), delayed_counts, "starting with a missing preset and restoring it must leave the boundary counters unchanged");
    }

    #[test]
    fn unavailable_configured_twin_never_starts_a_real_link() {
        const CHILD: &str = "FAB_TEST_DISCONNECTED_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "print::tests::unavailable_configured_twin_never_starts_a_real_link", "--nocapture"])
                .env(CHILD, "1").status().unwrap();
            assert!(status.success(), "isolated constructor gate test failed");
            return;
        }
        let config = "fixture";
        let pick = PrinterChoice::Real(config.into());
        let mut printing = Printing::default();
        let mut p = PrintState::default();
        let before = fab_printer_link::entry_counts();
        assert!(!printing.link_printer(&mut p, &pick), "mode not read yet");
        let mut saved = Saved::default();
        saved.disconnected.insert(config.into());
        saved.picked = pick.id();
        printing.event(&mut p, &PrintEvent::VirtualPrinters { saved: saved.clone(), catalog: None, kept_as: None });
        assert_eq!(p.links.picked, pick);
        assert!(printing.fleet.is_empty() && p.links.note.contains("no saved layout"));
        let mut twin = saved.printers[0].clone();
        twin.configured_for = Some(config.into());
        twin.source = VirtualSource::Twin { preset: "unavailable".into(), model: twin.model(), source: None };
        saved.printers = vec![twin];
        printing.event(&mut p, &PrintEvent::VirtualPrinters { saved, catalog: None, kept_as: None });
        assert!(printing.fleet.is_empty() && p.links.note.contains("preset is unavailable"));
        assert_eq!(fab_printer_link::entry_counts(), before);
    }

    #[test]
    fn unreadable_printer_modes_recover_without_a_real_link() {
        // Isolate the process-wide entry counters from other printer tests.
        const CHILD: &str = "FAB_TEST_PRINTER_RECOVERY_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "print::tests::unreadable_printer_modes_recover_without_a_real_link", "--nocapture"])
                .env(CHILD, "1").env("FAB_PRINTER_VIRTUAL", "four-tools").status().unwrap();
            assert!(status.success(), "isolated printer settings recovery failed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("fab-print-recovery-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("virtual_printers.txt");
        let invalid = b"unreadable\r\n";
        std::fs::write(&path, invalid).unwrap();
        let first = path.with_added_extension("unreadable");
        std::fs::write(&first, b"previous").unwrap();
        let names = ["fixture-1".to_owned(), "fixture-2".to_owned()];
        let before = fab_printer_link::entry_counts();
        let mut printing = Printing::default();
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        state.set_configured_printers(&names);
        read_printer_profiles(Some(&path), &names, |ps| catalog_in(&[], &dir, ps).map(Arc::new), |event| {
            printing.event(&mut state, &event);
        });
        assert_eq!(std::fs::read(path.with_added_extension("unreadable.2")).ok().as_deref(), Some(invalid.as_slice()),
            "keep the unreadable settings byte for byte before starting fresh");
        let saved = printing.virtuals.as_deref().expect("post VirtualPrinters after keeping the file");
        assert_eq!(saved.disconnected, names.iter().cloned().collect(), "start every configured printer in Virtual mode");
        assert_eq!(saved.picked.as_deref(), Some("printer:No printer"), "publish an explicit no-printer pick");
        let persisted = virtual_printer::load_from(&path).expect("fresh settings are readable on restart");
        assert_eq!(persisted.disconnected, saved.disconnected, "keep all printers disconnected across restarts");
        assert_eq!(persisted.picked, saved.picked, "keep the no-printer pick across restarts");
        assert_eq!(state.links.picked, PrinterChoice::None, "startup restores no printer");
        assert!(printing.fleet.is_empty(), "handling the published modes must leave the link empty");
        assert_eq!(state.links.note, "Fab could not read its saved printer settings, so it kept them as virtual_printers.txt.unreadable.2 and started fresh. No printer is linked, and your printers start in Virtual mode until you switch them to Connected.",
            "the startup note identifies the actual backup by filename");
        let pick = PrinterChoice::Real(names[1].clone());
        let pick_action = PrintAction::LinkPrinter(EditOwner::new(PrinterScope::Target, &state), pick.clone());
        assert!(printing.action(&mut state, &pick_action, None), "accept an explicit configured pick");
        assert_eq!(state.links.picked, pick, "link the chosen configuration");
        let snapshot = printing.fleet.iter_mut().find(|entry| entry.id == pick).and_then(|entry| entry.link.poll()).expect("the pick creates a printer link");
        assert!(snapshot.virtual_printer, "the chosen link reports a virtual printer");
        assert_eq!(fab_printer_link::entry_counts(), before, "startup and the explicit pick avoid every real printer boundary");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unreadable_printer_modes_stay_unknown_when_set_aside_fails() {
        let dir = std::env::temp_dir().join(format!("fab-print-set-aside-failure-{}", std::process::id()));
        let path = dir.join("virtual_printers.txt");
        // A nonempty directory cannot be hard-linked or replaced with a settings file.
        std::fs::create_dir_all(&path).unwrap();
        let original = path.join("original");
        std::fs::write(&original, b"untouched").unwrap();
        let kind = std::fs::hard_link(&path, path.with_added_extension("unreadable")).unwrap_err().kind();
        let mut printing = Printing::default();
        let mut state = PrintState::default();
        let names = ["fixture".to_owned()];
        state.set_configured_printers(&names);
        read_printer_profiles(Some(&path), &names, |_| None, |event| { printing.event(&mut state, &event); });
        assert!(printing.virtuals.is_none(), "a failed set-aside must not publish fresh modes");
        assert!(printing.fleet.is_empty(), "a failed set-aside must leave startup unlinked");
        assert_eq!(state.links.note, format!("Fab could not read the saved printer modes. No printer was linked. The file could not be kept aside ({kind})."),
            "explain the set-aside failure with only its I/O error kind");
        let pick_action = PrintAction::LinkPrinter(EditOwner::new(PrinterScope::Target, &state), PrinterChoice::Real(names[0].clone()));
        assert!(!printing.action(&mut state, &pick_action, None),
            "a manual pick is still blocked while the modes are unknown");
        assert_eq!(std::fs::read(original).unwrap(), b"untouched", "preserve the original contents");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "leave no backup or fresh settings beside the original");
        assert_eq!(std::fs::read_dir(&path).unwrap().count(), 1, "leave the original directory unchanged");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn configured_switch_uses_the_report_and_keeps_its_own_stock() {
        let presets = virtual_printer::presets();
        let cat = catalog_in(&[], &std::env::temp_dir().join("fab-no-imports"), &presets).unwrap();
        let saved = Saved::default();
        let config = SIMULATED_PRINTER;
        let pick = PrinterChoice::Real(config.into());
        let mut p = PrintState { settings: defaults_settings(), ..Default::default() };
        p.links.picked = pick.clone();
        let mut printing = Printing { catalog: Some(Arc::new(cat)), virtuals: Some(Arc::new(saved)),
            simulator: Some(std::env::temp_dir().join("fab-no-reports")), ..Default::default() };
        p.settings.machine.clear();
        assert!(printing.switch_mode(&mut p, config, true).unwrap_err().contains("filament machine preset"));
        let preset = presets[0].machine_preset_name();
        p.settings.machine = preset.clone();
        let mut loaded = presets[0].clone();
        loaded.slots[0].material = Some("PETG".into());
        loaded.slots[0].colour = Some(0x136D8A);
        let report = fab_printer_link::virtual_link::report(&setup_of(&loaded, None).unwrap());
        p.printers.set(&p.links.picked, 1, Arc::new(fab_printer_link::Snapshot { state: Arc::new(report), ..Default::default() }));
        p.sending.push(Sending { job: "block".into(), printer: p.links.picked.clone() });
        assert!(printing.switch_mode(&mut p, config, true).unwrap_err().contains("being prepared"));
        p.sending.clear();
        assert_eq!(printing.switch_mode(&mut p, config, true), Ok(true));
        let twin = printing.linked_virtual(&p).unwrap().clone();
        assert_eq!((&twin.slots[0].material, twin.slots[0].colour), (&loaded.slots[0].material, loaded.slots[0].colour));
        assert_eq!(setup_of(&twin, printing.catalog.as_deref()).unwrap().name, config);
        let source = p.links.picked.clone();
        let standalone = printing.make_twin(&mut p, &source, &preset).unwrap();
        assert_ne!(standalone, PrinterChoice::Virtual(twin.name.clone()));
        assert!(p.links.choices.contains(&(standalone, format!("{preset} (virtual of {config} (Virtual))"))),
            "a twin of a configured Virtual printer must use the source mode shown in the picker");
        assert!(!p.links.choices.iter().any(|(c, _)| c == &PrinterChoice::Virtual(twin.name.clone())));
        assert!(!printing.link_printer(&mut p, &PrinterChoice::Virtual(twin.name.clone())));
        assert_eq!(printing.switch_mode(&mut p, config, false), Ok(true));
        assert!(!printing.linked(&p.links.picked).is_some_and(|entry| entry.virtual_mode));
        assert_eq!(printing.virtuals.as_ref().unwrap().twin_for(config), Some(&twin));
        assert_eq!(printing.switch_mode(&mut p, config, true), Ok(true));
        assert_eq!(printing.linked_virtual(&p), Some(&twin));
        assert_eq!(p.links.picked, pick);
    }

    /// Two mapped spools produce the right physical heads, job colours and checked output file.
    #[test]
    fn virtual_two_colour_plate_slices_on_tools_and_on_trays() {
        let printers = virtual_printer::presets();
        let imports = std::env::temp_dir().join(format!("fab-virtual-slice-{}", std::process::id()));
        std::fs::create_dir(&imports).unwrap();
        let cat = Arc::new(catalog_in(&[], &imports, &printers).unwrap());
        let missing = PrintEvent::Catalog(catalog_in(&[], &imports, &printers[1..]).map(Arc::new));
        std::fs::remove_dir(&imports).unwrap();
        assert!(!cat.twins.contains_key(fab_sla::printer::BUILTIN_PRINTER.0), "no resin printer in the twin picker");
        assert!(printers.iter().all(|p| cat.twins.contains_key(&p.machine_preset_name())), "built-in filament machines can be twinned");
        let mut forged = printers[0].clone();
        forged.source = VirtualSource::Twin { preset: fab_sla::printer::BUILTIN_PRINTER.0.into(), model: forged.model(), source: None };
        let mut filament = cat.twins[&printers[0].machine_preset_name()].printer.clone();
        filament.name = "stock-fixture".into();
        filament.slots[0].material = Some("PETG".into());
        filament.slots[0].colour = Some(0x136D8A);
        let choice = |p: &VirtualPrinter| PrinterChoice::Virtual(p.name.clone());
        let saved = Saved { picked: choice(&forged).id(), printers: vec![filament.clone(), forged.clone(), printers[1].clone()], disconnected: Default::default(), bindings: Default::default() };
        let mut printing = Printing { virtuals: Some(Arc::new(saved.clone())), ..Default::default() };
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        let real = PrinterChoice::Real("Configured fixture".into());
        state.set_configured_printers(&["Configured fixture".into()]);
        let choices = |s: &PrintState| s.links.choices.iter().map(|(c, _)| c.clone()).collect::<Vec<_>>();
        printing.event(&mut state, &missing);
        let kept = printing.virtuals.as_deref().unwrap();
        assert_eq!(kept.printers, saved.printers, "unavailable records and their stock survive catalogue refresh");
        assert_eq!(Saved::parse(&kept.to_text()).unwrap(), *kept, "the next save keeps both hidden twins");
        assert_eq!(kept.picked.as_deref(), Some("printer:No printer"), "a rejected record stays disconnected");
        assert_eq!(choices(&state), [real.clone(), choice(&printers[1]), PrinterChoice::None]);
        for p in [&forged, &filament] {
            assert!(!printing.link_printer(&mut state, &choice(p)), "an unavailable twin cannot link");
        }
        assert!(printing.fleet.is_empty());
        printing.event(&mut state, &PrintEvent::Catalog(Some(cat.clone())));
        assert_eq!(choices(&state), [real, choice(&filament), choice(&printers[1]), PrinterChoice::None]);
        assert_eq!(printing.virtuals.as_ref().unwrap().printers[0], filament, "the returning profile keeps its edited stock");
        assert_eq!(state.links.picked, PrinterChoice::None, "the returning twin waits for an explicit pick");
        let pick_action = PrintAction::LinkPrinter(EditOwner::new(PrinterScope::Target, &state), choice(&filament));
        printing.action(&mut state, &pick_action, None);
        assert!(!printing.fleet.is_empty());
        assert_eq!(state.settings.machine, filament.machine_preset_name());
        printing.event(&mut state, &missing);
        assert!(printing.fleet.is_empty(), "a linked twin disconnects if its preset disappears");
        assert_ne!(state.settings.machine, filament.machine_preset_name(), "a vanished twin's machine is not left selected");
        assert_eq!(state.links.picked, PrinterChoice::None);
        assert_eq!(printing.virtuals.as_ref().unwrap().picked.as_deref(), Some("printer:No printer"));
        let plate = Plate { parts: vec![
            part("first", 1, None, cube([100.0, 100.0, 0.0], 4.0)),
            part("second", 2, None, cube([112.0, 100.0, 0.0], 4.0)),
        ], ..Default::default() };
        printing.virtuals = Some(Arc::new(Saved { printers: printers.clone(), picked: None, disconnected: Default::default(), bindings: Default::default() }));
        for name in ["four-tools", "nine-materials"] {
            let vp = printers.iter().find(|p| p.name == name).unwrap();
            assert!(printing.link_printer(&mut state, &PrinterChoice::Virtual(name.into())));
            printing.event(&mut state, &PrintEvent::Catalog(Some(cat.clone())));
            let machine = printing.machine().unwrap();
            let offline = colours::Offline::of(machine);
            let setup = setup_of(vp, None).unwrap();
            let report = fab_printer_link::virtual_link::report(&setup);
            let layout = colours::layout(Some((&vp.title, &report)), None, &offline, &|_| None);
            let material = |t: &colours::TrayView| JobMaterial {
                preset: printing.preset_for(&state, Some(t), 0, None), color: t.colour.unwrap(),
                nozzle: t.pos.head, tray: Some(t.pos.tray), dedicated: t.dedicated(),
            };
            // Every head may print the generated filaments: a material on each loaded tray resolves
            // to a job whose filaments are printable on their own nozzles (the option's default
            // allows the first two only).
            let mut every = state.settings.clone();
            every.materials = layout.trays.iter().filter(|t| t.colour.is_some()).map(material).collect();
            let job = makepad_fab_settings::machine::Job::new(resolve_setup(&every, Some(&cat), &plate, machine).unwrap().build_config());
            let filaments = fab_printability::Materials::from_job(&job).filaments;
            let nozzles: std::collections::BTreeSet<_> = filaments.iter().filter_map(|f| f.nozzle).collect();
            assert_eq!(nozzles.len(), vp.heads, "{name}: a material on every head");
            for (i, f) in filaments.iter().enumerate() {
                let n = f.nozzle.unwrap();
                assert!(f.printable & (1 << n) != 0, "{name}: filament {} ({}) is not printable on its nozzle {}", i + 1, f.kind, n + 1);
            }
            state.settings.materials = layout.trays.iter().take(2).map(material).collect();
            let sliced = run_slice(0, &state.settings, Some(&cat), &plate, machine, name).unwrap();
            sliced.checked.as_ref().unwrap_or_else(|why| panic!("{name}: {why}"));
            let heads: std::collections::BTreeSet<_> = sliced.preview.beads.each()
                .filter(|b| bead::kind(b) == kind::EXTRUDE).map(|b| bead::tag(b) as usize % 2).collect();
            let tools = vp.kind == VirtualKind::Toolchanger;
            assert_eq!(heads, if tools { [0, 1].into_iter().collect() } else { [0].into_iter().collect() }, "{name} bead nozzles");
            let bytes = sliced.settled.package_with(&|_| {}, &|| false).unwrap();
            if tools {
                assert!(std::str::from_utf8(&bytes).unwrap().lines().any(|l| l.starts_with("G1 ")), "plain G-code");
            } else {
                assert!(bytes.starts_with(b"PK"), "3MF package");
            }
            let cfg = &sliced.settled.job.cfg;
            for i in 0..2 {
                assert_eq!(cfg.raw("filament_colour", i), format!("#{:06X}", vp.slots[i].colour.unwrap()), "{name} filament {}", i + 1);
            }
            if !tools { check_switched_admission(sliced, bytes, vp, cat.clone()); }
        }
    }

    /// Exercise both completions with a checked package, including switching away and back
    /// to the same choice and mode before the queued recheck finishes.
    fn check_switched_admission(sliced: Sliced, bytes: Vec<u8>, template: &VirtualPrinter, catalog: Arc<Catalog>) {
        let sliced = Arc::new(sliced);
        let checked = fab_printer_link::safety::validate_job(bytes, &sliced.checked.as_ref().unwrap().profile, &sliced.name).unwrap();
        let choice = PrinterChoice::Real(SIMULATED_PRINTER.into());
        let mut twin = catalog.twins[&template.machine_preset_name()].printer.clone();
        twin.name = "configured".into();
        twin.configured_for = Some(SIMULATED_PRINTER.into());
        let mut saved = Saved::default();
        saved.printers.push(twin);
        let mut printing = Printing { virtuals: Some(Arc::new(saved)), catalog: Some(catalog),
            simulator: Some(std::env::temp_dir().join("fab-no-reports")), ..Default::default() };
        let mut p = PrintState { settings: defaults_settings(), ..Default::default() };
        for was_virtual in [false, true] {
            let link = |printing: &mut Printing, p: &mut PrintState, virtual_mode| {
                let modes = &mut Arc::make_mut(printing.virtuals.as_mut().unwrap()).disconnected;
                if virtual_mode { modes.insert(SIMULATED_PRINTER.into()); } else { modes.clear(); }
                assert!(printing.link_printer(p, &choice));
                p.printers.set(&p.links.picked, printing.linked(&choice).unwrap().epoch, Arc::new(fab_printer_link::Snapshot { virtual_printer: virtual_mode, ..Default::default() }));
            };
            link(&mut printing, &mut p, was_virtual);
            let ticket = p.ticket_for(&choice).unwrap();
            let options = p.print_options;
            let meta = Arc::new(job_meta(&sliced, &choice, p.target_printer().map(Arc::as_ref), &options, Vec::new()));
            let id = meta.id.clone();
            p.follow.jobs.push(CommittedJob { meta: meta.clone(), ..Default::default() });
            p.sending.push(Sending { job: id.clone(), printer: choice.clone() });
            p.confirm_print = Some(PrintConfirm::Filament(p.ticket_for(&choice).unwrap()));
            p.confirm_stop = ControlDestination::filament(PrinterScope::Shown, &p);
            p.print_options.plate_clear = true;
            p.follow.confirm_start = Some(id.clone());
            let to = PackageFor::Printer(ToPrinter { ticket: ticket.clone(), options, meta: meta.clone(), scripts: Arc::default(), queue: false });
            printing.packaging.push(Packaging { id: 1, sliced: sliced.clone(), to, stop: Arc::default() });
            link(&mut printing, &mut p, !was_virtual);
            assert!(p.confirm_print.is_none() && !p.print_options.plate_clear && p.confirm_stop.is_none() && p.follow.confirm_start.is_none());
            assert_eq!(printing.event(&mut p, &PrintEvent::Packaged { id: 1, result: Packaged::Checked(checked.clone()) }), PrintOutcome::Target);
            assert_eq!(p.print_blocked.get(&choice), Some(STALE_DISPATCH));
            assert_eq!(p.follow.job_of(&id).unwrap().state, JobState::Queued);
            let other_mode = p.ticket_for(&choice).unwrap();
            assert_eq!(printing.start_job(&mut p, &id, &other_mode).unwrap_err(), WRONG_DESTINATION);
            assert_eq!(printing.send_job(&mut p, &other_mode, checked.clone(), &meta, options).unwrap_err(), WRONG_DESTINATION);

            p.print_blocked.set(&choice, None);
            printing.starting.push((id.clone(), 2));
            p.sending.push(Sending { job: id.clone(), printer: choice.clone() });
            link(&mut printing, &mut p, was_virtual);
            assert_eq!(printing.send_job(&mut p, &ticket, checked.clone(), &meta, options).unwrap_err(), STALE_DISPATCH);
            assert_eq!(printing.event(&mut p, &PrintEvent::JobChecked { id: id.clone(), attempt: 2, ticket, options, result: Ok(checked.clone()) }), PrintOutcome::Target);
            assert_eq!(p.print_blocked.get(&choice), Some(STALE_DISPATCH));
            let job = p.follow.job_of(&id).unwrap();
            assert_eq!((job.link_send, &job.state), (0, &JobState::Queued));
        }
    }

    #[test]
    fn virtual_painted_job_packages_identically_in_both_colour_modes() {
        use fab_plate::ColourMode;
        let printers = virtual_printer::presets();
        let vp = printers.iter().find(|p| p.name == "nine-materials").unwrap();
        let destination = PrinterChoice::Virtual(vp.name.clone());
        let mut printing = Printing::default();
        printing.virtuals = Some(Arc::new(Saved { printers: printers.clone(), picked: None, disconnected: Default::default(), bindings: Default::default() }));
        let mut state = PrintState { settings: defaults_settings(), ..Default::default() };
        assert!(printing.link_printer(&mut state, &destination));
        let imports = std::env::temp_dir().join(format!("fab-painted-job-{}", std::process::id()));
        let catalog = Arc::new(catalog_in(&[], &imports, &printers).unwrap());
        printing.event(&mut state, &PrintEvent::Catalog(Some(catalog)));
        let machine = printing.machine().unwrap().clone();
        let heads = colours::Offline::of(&machine).heads;
        let report = fab_printer_link::virtual_link::report(&setup_of(vp, None).unwrap());
        state.printers.set(&state.links.picked, 1, Arc::new(fab_printer_link::Snapshot {
            name: vp.title.clone(), virtual_printer: true, state: Arc::new(report.clone()), ..Default::default()
        }));
        let layout = colours::layout(Some((&vp.title, &report)), None, &colours::Offline::of(&machine), &|_| None);
        let script = r#"use mod.model.*
use mod.fab.*
let m = mod.model
let block = m.box({size: [6mm 0.6mm 3mm]})
object(block)
m.fill(block, Material{albedo: #3030cc name: "Body"})
m.fill(m.box({size: [7mm 0.3mm 4mm] at: [0 0.22mm 0]}), Material{albedo: #f02020 name: "Stripe"})
"#;
        let model = fab_model::FabModel::with_script("block", "block.cad.splash", script);
        let mut evaluator = fab_model::eval::Evaluator::new(machine, fab_model::Modelling::Exact);
        let (_, mut ev) = model.evaluate(&mut evaluator, None).unwrap();
        ev.part_colors[0] = "Body".into();
        let mut tray_colours = Vec::new();
        let mut fallback = Vec::new();
        for (c, tray) in ev.colors.iter_mut().filter(|c| matches!(c.name.as_str(), "Body" | "Stripe")).zip(&layout.trays) {
            c.at.push(fab_plate::PrintColorAt {
                printer: layout.printer.clone(), side: colours::head_word(&heads, tray.pos.head), tray: tray.pos.tray_text(),
            });
            c.fallback = [0.12, 0.25, 0.41];
            c.rgb = (c.name == "Stripe").then_some([0.65, 0.33, 0.12]);
            assert_ne!(c.design, Some(c.fallback), "design and print fallback must be distinguishable");
            let [r, g, b] = c.rgb.unwrap_or(c.fallback);
            fallback.push([r, g, b, 1.0]);
            tray_colours.push(tray.colour.unwrap());
        }
        assert_eq!(tray_colours.len(), 2);
        remap(&mut printing, &mut state, &mut ev);
        // A painted top over a solid first layer; dry travel lifts clear even on this small part.
        ev.plate.settings.extend([("filament_retraction_minimum_travel".into(), "0".into()),
            ("filament_z_hop_types".into(), "Normal Lift".into()), ("filament_z_hop".into(), "0.4".into())]);
        let package = |printing: &Printing, state: &PrintState, ev: &mut Evaluated, mode, expected: &[[f32; 4]], displayed: &[[f32; 4]]| {
            ev.set_colour_view(mode, state.target_printer().is_some());
            let source = SliceSource::Model(Arc::new(ev.clone()), Arc::from([]), None);
            let (job, input) = printing.job(state, source, "painted".into()).prepare();
            let identity = (input.plate_id, input.settings_id);
            let input = (input.make)();
            let setup = (input.setup)(None).unwrap();
            let hex: Vec<_> = expected.iter().map(|&c| Some(colour_hex(c))).collect();
            assert_eq!(setup.filament_colours, hex, "resolved print colours must use the tray, override or fallback");
            assert!(!hex.contains(&Some(colour_hex(unmapped_colour()))), "the fixture never prints warning red");
            assert_eq!(job.colours, displayed, "the Material preview shows only reported ink");
            let res = makepad_fab_slice::live::slice_frames(&setup, &input.plate, input.frames.as_deref().unwrap(), &input.paint, None).unwrap();
            let sliced = finish_test_slice(job, setup, res, &input.plate);
            let meta = job_meta(&sliced, &destination, state.target_printer().map(Arc::as_ref), &state.print_options, Vec::new());
            assert!(meta.virtual_printer, "confirm captures the virtual destination");
            assert_eq!(meta.used.len(), 2, "both painted filaments printed");
            assert_eq!(meta.colours, expected, "held jobs retain the actual print colours");
            assert_eq!(meta.model_colours.len(), 2);
            let bytes = sliced.settled.package_with(&|_| {}, &|| false).unwrap();
            let mut zip = std::io::Cursor::new(&bytes);
            let dir = makepad_zip_file::zip_read_central_directory(&mut zip).unwrap();
            let member = dir.file_headers.iter().find(|h| h.file_name == "Metadata/plate_1.json").unwrap().extract(&mut zip).unwrap();
            let plate = makepad_strict_json::parse(&member).unwrap();
            let stored: Vec<_> = plate.get("filament_colors").unwrap().as_arr().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
            assert_eq!(stored, meta.used.iter().map(|&i| hex[i].as_deref().unwrap()).collect::<Vec<_>>(), "packaged filament colours");
            if expected == displayed {
                for (model, spool) in meta.model_colours.iter().zip(&meta.colours) {
                    assert_ne!(model, spool, "model and spool differ for each printed tool");
                }
                let checked = fab_printer_link::safety::validate_job(bytes, &sliced.checked.unwrap().profile, &meta.name).unwrap();
                (checked.bytes().to_vec(), identity)
            } else {
                let held = preview_of_package(&bytes, &meta).unwrap();
                assert_eq!(held.colours.material, displayed, "reopened Material preview");
                assert_eq!(held.colours.model, meta.model_colours, "reopened Model preview");
                (bytes, identity)
            }
        };
        let (model, model_input) = package(&printing, &state, &mut ev, ColourMode::Model, &tray_colours, &tray_colours);
        let (material, material_input) = package(&printing, &state, &mut ev, ColourMode::Material, &tray_colours, &tray_colours);
        if model != material {
            let offset = model.iter().zip(&material).position(|(a, b)| a != b).unwrap_or(model.len().min(material.len()));
            panic!("app send package differs at byte {offset}: {:?} vs {:?}", model.get(offset), material.get(offset));
        }

        assert_eq!(model_input, material_input, "the live slice keeps the same plate and settings identity");

        let mut no_ink = report;
        for tray in no_ink.ams.iter_mut().flat_map(|unit| &mut unit.trays).chain(&mut no_ink.external) {
            tray.colour = None;
        }
        Arc::make_mut(state.target_printer_mut().unwrap()).state = Arc::new(no_ink);
        remap(&mut printing, &mut state, &mut ev);
        let red = [unmapped_colour(); 2];
        package(&printing, &state, &mut ev, ColourMode::Material, &fallback, &red);

        state.printers.clear();
        printing.loadout = Some(layout);
        remap(&mut printing, &mut state, &mut ev);
        package(&printing, &state, &mut ev, ColourMode::Material, &tray_colours, &red);

        let mut one = defaults_settings();
        one.materials = state.settings.materials[..1].to_vec();
        assert_eq!(resolve_setup(&one, None, &ev.plate, &ev.machine).unwrap().filament_colours,
            [Some(colour_hex(tray_colours[0])), None], "a tool past the materials uses its preset");

        ev.set_colour_view(ColourMode::Material, true);
        Arc::make_mut(&mut ev.mapped).inks.remove("Stripe");
        let unknown = tool_colours(&ev, None);
        assert_eq!(unknown.material[1], unmapped_colour(), "mapped slot without reported ink");
        // Both names using one tool take the first model colour in project order.
        let many = Arc::make_mut(&mut ev.mapped);
        many.tools.insert("Stripe".into(), (1, 0));
        ev.plate.map_colors(&ev.part_colors, &|name| many.tools.get(name).copied());
        let palettes = tool_colours(&ev, None);
        assert_eq!(palettes.shared_tools, [0]);
        let first = ev.colors.iter().find(|c| c.name == "Body" || c.name == "Stripe").unwrap();
        assert_eq!(palettes.model[0][..3], fab_model::eval::design_color(&ev.colors, &first.name));
    }

    /// A resin printer preset is a resin machine: its screen for a bed, no nozzles.
    #[test]
    fn a_resin_printer_preset_is_a_resin_machine() {
        let values = fab_sla::printer::simulated_config();
        let m = machine_of("resin", &values).unwrap();
        let screen = m.resin_screen().expect("a resin printer");
        assert_eq!(screen.pixels, [2400, 1600]);
        assert_eq!(m.bed, Rect::new(0.0, 0.0, 120.0, 80.0));
        assert!(m.nozzles.is_empty());
    }

    /// With nothing installed, the catalogue offers the resin printer Fab carries itself and its
    /// three processes, made for it. Resolved, its preset is a resin machine whose bed is its
    /// screen of 13312 × 5120 pixels, 16.8 by 24.8 µm.
    #[test]
    fn the_builtin_resin_printer_is_offered_and_its_bed_is_its_screen() {
        use fab_sla::printer::{BUILTIN_PRINTER, BUILTIN_PROCESSES};
        let dir = std::env::temp_dir().join(format!("fab-builtin-catalog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cat = catalog_in(std::slice::from_ref(&dir), &dir.join("imports"), &[]).expect("the built-in presets");
        assert!(!cat.installed, "nothing installed: Fab defaults keep their lists");
        assert!(cat.entries.iter().any(|e| e.kind == Kind::Machine && e.name == BUILTIN_PRINTER.0 && !e.user), "the printer is offered");
        for (name, _) in BUILTIN_PROCESSES {
            assert!(cat.entries.iter().any(|e| e.kind == Kind::Process && e.name == name && e.compat == [BUILTIN_PRINTER.0]), "{name} is offered for it");
        }
        let preset = cat.store.resolve(BUILTIN_PRINTER.0).expect("the printer resolves");
        let m = machine_of(BUILTIN_PRINTER.0, &preset.values).expect("a resin machine");
        let screen = m.resin_screen().expect("a resin printer");
        assert_eq!((screen.pixels, screen.pitch, m.max_height), ([13312, 5120], [0.0168, 0.0248], 230.0));
        assert!((m.bed.width() - 223.6416).abs() < 1e-9 && (m.bed.depth() - 126.976).abs() < 1e-9, "the bed is the screen: {:?}", m.bed);
        assert!(m.nozzles.is_empty());
    }

    #[test]
    fn printer_models_match_exactly() {
        for (configured, printer_model, expected) in [
            ("H2D", "Bambu Lab H2D", true),
            ("A1", "Bambu Lab A1 mini", false),
            ("A1 mini", "Bambu Lab A1 mini", true),
            ("X1", "Bambu Lab X1E", false),
            (" bambu lab h2d ", "Bambu Lab H2D", true),
            ("", "Bambu Lab H2D", false),
        ] {
            assert_eq!(same_printer(configured, printer_model), expected, "{configured:?} / {printer_model:?}");
        }
    }

    #[test]
    fn preview_beads_extend_only_across_continuing_filament() {
        let a = MoveRecord { kind: MoveKind::Extrude, p0: [0.0, 0.0, 0.2], p1: [10.0, 0.0, 0.2],
            width: 0.4, height: 0.2, e: 1.0, layer: 1, z_layer: 0.2, filament: 0, t_end: 1.0, ..Default::default() };
        let b = MoveRecord { p0: a.p1, p1: [20.0, 0.0, 0.2], filament: 1, t_start: 1.0, t_end: 2.0, ..a };
        let c = MoveRecord { p0: b.p1, p1: [20.0, 10.0, 0.2], t_start: 2.0, t_end: 3.0, ..b };
        let moves = [a, b, c];
        let preview = build_preview(&moves, &Default::default(), vec![[1.0; 4]; 2], &Machine::dual_nozzle_350(), &Default::default());
        let beads: Vec<Bead> = all_beads(&preview.beads).chunks_exact(PREVIEW_SLOTS).map(Bead::of).collect();
        assert_eq!(beads.len(), 3);
        assert!(beads[0].width < 0.0, "A starts the path");
        assert!(beads[0].height < 0.0, "A ends at the filament change");
        assert!(beads[1].width < 0.0, "B starts at the filament change");
        assert!(beads[1].height > 0.0, "B continues into C");
        assert!(beads[2].width > 0.0, "C continues from B");
        assert!(beads[2].height < 0.0, "C ends the chunk");
        for (bead, m) in beads.iter().zip(&moves) {
            // the section as its f16s hold it
            let section = Bead::of(&Bead { width: m.width, height: m.height, ..Bead::default() }.pack());
            assert_eq!((bead.width.abs(), bead.height.abs()), (section.width, section.height));
        }
    }

    #[test]
    fn wall_beads_take_their_steps_to_the_walls_above_and_below() {
        // Four layers of a square wall leaning out 0.1 mm a layer, an inner wall inside it, the
        // loops anticlockwise (the outside on the right).
        let machine = Machine::dual_nozzle_350();
        let layer = |k: u32| {
            let mut moves = Vec::new();
            for (role, inset) in [(Role::OuterWall, 0.0), (Role::InnerWall, 0.42)] {
                let r = 5.0 + 0.1 * k as f32 - inset;
                let z = 0.2 * k as f32;
                let corners = [[-r, -r], [r, -r], [r, r], [-r, r], [-r, -r]];
                for c in corners.windows(2) {
                    moves.push(MoveRecord { kind: MoveKind::Extrude, role, p0: [c[0][0], c[0][1], z], p1: [c[1][0], c[1][1], z],
                        width: 0.42, height: 0.2, e: 1.0, layer: k, z_layer: z, ..Default::default() });
                }
            }
            moves
        };
        let layers: Vec<Vec<MoveRecord>> = (1..=4).map(layer).collect();
        let all: Vec<MoveRecord> = layers.concat();
        let preview = build_preview(&all, &Default::default(), vec![[1.0; 4]; 2], &machine, &Default::default());
        let data = all_beads(&preview.beads);
        let beads: Vec<&[f32]> = data.chunks_exact(PREVIEW_SLOTS).collect();
        let steps = |b: &[f32]| {
            let s = (fab::print::bead::role(b) / stack::ROLE_STRIDE).floor() as u32;
            (s % 256, s / 256)
        };
        let out = stack::step(0.1, 0.42);
        let back = stack::step(-0.1, 0.42);
        assert_eq!((out, back), (stack::IN_LINE + 30, stack::IN_LINE - 30));
        assert_eq!(beads.len(), 32);
        for b in &beads {
            let k = fab::print::bead::layer(b) as u32;
            let below = if k == 1 { stack::NONE } else { back };
            let above = if k == 4 { stack::NONE } else { out };
            assert_eq!(steps(b), (below, above), "layer {k}: the wall below stands in, the one above out, none past the ends");
            let role = stack::role(fab::print::bead::role(b));
            assert!(role == Role::OuterWall as u8 as f32 || role == Role::InnerWall as u8 as f32);
        }
        // The live slice's layers take the same steps from their neighbours' moves.
        for k in 1..=4usize {
            let (mut live, _) = layer_beads(&machine, vec![StreamRecords { moves: layers[k - 1].clone(), shift: [0.0; 2], object: 0 }]);
            let lines = |n: usize| (1..=4).contains(&n).then(|| WallLines::of_moves(layers[n - 1].iter()));
            stack_walls(live.chunks_exact_mut(PREVIEW_SLOTS), lines(k - 1).as_ref(), lines(k + 1).as_ref());
            let settled: Vec<f32> = beads.iter().filter(|b| fab::print::bead::layer(b) as usize == k).map(|b| fab::print::bead::role(b)).collect();
            assert_eq!(live.chunks_exact(PREVIEW_SLOTS).map(fab::print::bead::role).collect::<Vec<_>>(), settled, "layer {k}");
        }
    }

    /// A bead's start and end joints ([`fab::print::join_beads`]; 127 is square).
    fn joints(bead: &[f32]) -> (f32, f32) {
        let joints = (Bead::of(bead).filament / 256.0).floor();
        (joints % 256.0, (joints / 256.0).floor())
    }

    /// A bead's direction on the plate.
    fn heading(bead: &[f32]) -> (f32, f32) {
        let (dx, dy) = (bead[4] - bead[0], bead[5] - bead[1]);
        let len = dx.hypot(dy);
        (dx / len, dy / len)
    }

    /// The right and left edges of a bead's end (or start), sheared by its joint as the bead
    /// shader places them: from the end's point, in half widths.
    fn sheared_edges(bead: &[f32], at_end: bool) -> [(f32, f32); 2] {
        let (fx, fy) = heading(bead);
        let (start, end) = joints(bead);
        let shear = ((if at_end { end } else { start }) - 127.0) / 100.0;
        [1.0f32, -1.0].map(|lateral| (fx * lateral * shear + fy * lateral, fy * lateral * shear - fx * lateral))
    }

    /// The one tip two beads end in past a right angle, as the bead shader finds it: from the
    /// corner, in half widths.
    fn joint_tip(bead: &[f32], at_end: bool) -> (f32, f32) {
        let (fx, fy) = heading(bead);
        let (start, end) = joints(bead);
        let turn = (if at_end { end } else { start }) - 127.0;
        assert!(turn.abs() > 100.5, "{turn} is a shear");
        let out = (126.0 - turn.abs()) * 0.028284;
        let (along, side) = ((1.0 - out * out).sqrt(), out.copysign(turn));
        let into = if at_end { -1.0 } else { 1.0 };
        let (a, s) = (-into * along, -into * side);
        (fx * a + fy * s, fy * a - fx * s)
    }

    /// How far apart the sections of bead `a`'s end and the next bead `b`'s start are where they
    /// meet, in half widths: their sheared edges, or past a right angle their tips.
    fn joint_gap(a: &[f32], b: &[f32]) -> f32 {
        if (joints(a).1 - 127.0).abs() <= 100.0 {
            let (ends, starts) = (sheared_edges(a, true), sheared_edges(b, false));
            ends.iter().zip(&starts).map(|(e, s)| (e.0 - s.0).hypot(e.1 - s.1)).fold(0.0, f32::max)
        } else {
            let (e, s) = (joint_tip(a, true), joint_tip(b, false));
            (e.0 - s.0).hypot(e.1 - s.1)
        }
    }

    #[test]
    fn preview_beads_meet_in_one_tube_at_corners() {
        // The two beads of a path turning by `degrees` that meet at the corner.
        let corner = |degrees: f32| {
            let (s, c) = degrees.to_radians().sin_cos();
            let a = MoveRecord { kind: MoveKind::Extrude, p1: [10.0, 0.0, 0.2], p0: [0.0, 0.0, 0.2], width: 0.4, height: 0.2, e: 1.0, layer: 1, z_layer: 0.2, t_end: 1.0, ..Default::default() };
            let b = MoveRecord { p0: a.p1, p1: [10.0 + 10.0 * c, 10.0 * s, 0.2], t_start: 1.0, t_end: 2.0, ..a };
            let preview = build_preview(&[a, b], &Default::default(), vec![[1.0; 4]; 1], &Machine::dual_nozzle_350(), &Default::default());
            let beads: Vec<[f32; PREVIEW_SLOTS]> = all_beads(&preview.beads).chunks_exact(PREVIEW_SLOTS).map(|c| c.try_into().unwrap()).collect();
            // Past a right angle each move's end at the corner is a bead of its own, one width long
            // (`split_tips`), straight on from the rest of the move and its share of the time: the
            // tip leans it alone, not the move's whole 10 mm.
            let at = beads.iter().position(|b| b[4..7] == a.p1[..]).expect("a bead ends at the corner");
            let tip = (joints(&beads[at]).1 - 127.0).abs() > 100.0;
            assert_eq!((beads.len(), at), if tip { (4, 1) } else { (2, 0) }, "{degrees}");
            if tip {
                let length = |b: &[f32; PREVIEW_SLOTS]| (b[4] - b[0]).hypot(b[5] - b[1]);
                for (rest, own) in [(&beads[0], &beads[1]), (&beads[3], &beads[2])] {
                    assert!((length(own) - 0.4).abs() < 1e-3 && (length(rest) - 9.6).abs() < 1e-3, "a turn of {degrees}: the tip's bead {} mm, the rest {} mm", length(own), length(rest));
                }
                assert_eq!((joints(&beads[0]).1, joints(&beads[1]).0, joints(&beads[2]).1, joints(&beads[3]).0), (127.0, 127.0, 127.0, 127.0), "a turn of {degrees}: the tips' beads go straight on from the rest");
                let (own_a, own_b) = (Bead::of(&beads[1]), Bead::of(&beads[2]));
                assert!((own_a.t0 - 0.96).abs() < 1e-3 && (own_a.t1() - 1.0).abs() < 1e-3 && (own_b.t1() - 1.04).abs() < 1e-3, "a turn of {degrees}: the tips' beads take their share of the time: {own_a:?} {own_b:?}");
            }
            [beads[at], beads[at + 1]]
        };
        for degrees in [1.0, 5.0, 10.0, 30.0, 45.0, 60.0, 89.0, 90.0, -5.0, -30.0, -45.0, -90.0] {
            let beads = corner(degrees);
            let gap = joint_gap(&beads[0], &beads[1]);
            assert!(gap < 0.01, "a turn of {degrees} leaves the two sections {gap} apart per unit of half width");
        }
        // A right angle shears whichever side of square the moves' rounding leaves it: a wall's
        // corner draws alike on every layer (a lattice's corner pole had one layer in six a tip).
        for degrees in [89.99f32, 90.0, 90.01, 90.2, -90.0, -90.01] {
            let beads = corner(degrees);
            let (end, start) = (joints(&beads[0]).1, joints(&beads[1]).0);
            assert_eq!(((end - 127.0).abs(), (start - 127.0).abs()), (100.0, 100.0), "a turn of {degrees} is not a right angle's shear: {end} {start}");
        }
        // Past a right angle both beads end in one tip, on the outside of the corner.
        for degrees in [91.0, 100.0, 120.0, 135.0, 150.0, 170.0, 180.0, -100.0, -135.0, -170.0] {
            let beads = corner(degrees);
            let (end, start) = (joint_tip(&beads[0], true), joint_tip(&beads[1], false));
            let gap = joint_gap(&beads[0], &beads[1]);
            assert!(gap < 0.04, "a turn of {degrees} leaves two tips {gap} apart: {end:?} {start:?}");
            // The outside of the corner, halfway between the bead that comes in and the one that leaves.
            let half = (degrees as f32 / 2.0).to_radians();
            let outside = (half.sin().abs(), -half.cos().copysign(degrees));
            let reach = (end.0 - outside.0).hypot(end.1 - outside.1);
            assert!(reach < 0.04, "a turn of {degrees} puts the tip at {end:?}, not at {outside:?}");
        }
        // A stub of microns says nothing about the direction: the wall runs straight through it.
        let a = MoveRecord { kind: MoveKind::Extrude, p0: [0.0, 0.0, 0.2], p1: [0.5, 0.0, 0.2], width: 0.4, height: 0.2, e: 1.0, layer: 1, z_layer: 0.2, t_end: 1.0, ..Default::default() };
        let stub = MoveRecord { p0: a.p1, p1: [0.5, 0.002, 0.2], t_start: 1.0, t_end: 1.1, ..a };
        let c = MoveRecord { p0: stub.p1, p1: [1.0, 0.002, 0.2], t_start: 1.1, t_end: 2.0, ..a };
        let preview = build_preview(&[a, stub, c], &Default::default(), vec![[1.0; 4]; 1], &Machine::dual_nozzle_350(), &Default::default());
        for bead in all_beads(&preview.beads).chunks_exact(PREVIEW_SLOTS) {
            let bead: &[f32; PREVIEW_SLOTS] = bead.try_into().unwrap();
            let (start, end) = joints(bead);
            assert!((start - 127.0).abs() <= 100.0 && (end - 127.0).abs() <= 100.0, "a stub of 2 microns makes a tip: {start} {end} of {} beads", preview.beads.count());
        }
        let beads = corner(45.0);
        assert_eq!((joints(&beads[0]).0, joints(&beads[1]).1), (127.0, 127.0), "the path's own ends stay square");
        assert_eq!((Bead::of(&beads[0]).filament % 256.0, Bead::of(&beads[1]).filament % 256.0), (0.0, 0.0), "the filament stays below the joints");
    }

    /// A round part sliced for real draws each extrusion once, and the beads of one path meet
    /// with no gap at every joint: the short chords round its curves and its top layer included.
    /// Two beads over one move fight for the same pixels; a path broken into free ends shows
    /// seams and gaps between its sections. Nothing on the top layer stacks under a wall.
    #[test]
    fn sliced_beads_draw_each_move_once_and_meet_along_their_paths() {
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part("round", 1, None, cylinder([150.0, 150.0], 8.0, 2.0, 120))] };
        let machine = Machine::dual_nozzle_350();
        let s = run_slice(0, &settings(1), None, &plate, &machine, "round").unwrap();
        let pv = &s.preview;
        let top = pv.max_layer();
        let data = all_beads(&pv.beads);
        let beads: Vec<&[f32]> = data.chunks_exact(PREVIEW_SLOTS).filter(|b| fab::print::bead::kind(b) % kind::MODE_STRIDE == kind::EXTRUDE).collect();
        // No two beads on one span.
        let point = |p: &[f32]| p.iter().map(|v| (v * 1000.0).round() as i64).collect::<Vec<_>>();
        let mut spans = std::collections::HashSet::new();
        for b in &beads {
            let (a, z) = (point(&b[0..3]), point(&b[4..7]));
            assert!(spans.insert(if a <= z { (a, z) } else { (z, a) }), "two beads on one span: {:?}", Bead::of(b));
        }
        // Each layer's beads as long as its extrusions, their arcs as chords within a sagitta.
        let mut lengths: std::collections::BTreeMap<u32, (f64, f64)> = Default::default();
        for m in s.settled.layers.chunks.iter().flat_map(|c| c.moves.iter()).filter(|m| m.kind == MoveKind::Extrude && m.e > 0.0 && m.width > 0.0) {
            let d = [m.p1[0] - m.p0[0], m.p1[1] - m.p0[1], m.p1[2] - m.p0[2]];
            let len = if m.flags & flags::ARC != 0 && m.sweep.abs() > 1e-6 {
                (m.p0[0] - m.center[0]).hypot(m.p0[1] - m.center[1]) * m.sweep.abs()
            } else {
                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
            };
            lengths.entry(m.layer).or_default().0 += len as f64;
        }
        for b in &beads {
            let d = [b[4] - b[0], b[5] - b[1], b[6] - b[2]];
            lengths.entry(fab::print::bead::layer(b) as u32).or_default().1 += ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) as f64).sqrt();
        }
        assert_eq!(lengths.keys().last(), Some(&top));
        for (layer, (extruded, drawn)) in &lengths {
            assert!((drawn - extruded).abs() <= 0.005 * extruded, "layer {layer}: {drawn:.2} mm of beads for {extruded:.2} mm extruded");
        }
        // Where a bead takes up its path at the same point and moment (its end time is its start
        // and its f16 duration: within a millisecond), the two are joined and their sections meet.
        let (mut joined, mut on_top, mut on_curves) = (0usize, 0usize, 0usize);
        let chord = |b: &[f32]| (b[4] - b[0]).hypot(b[5] - b[1]);
        for pair in beads.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (ba, bb) = (Bead::of(a), Bead::of(b));
            if ba.b != bb.a || (ba.t1() - bb.t0).abs() > 1e-3 || ba.layer != bb.layer || ba.filament % 256.0 != bb.filament % 256.0 {
                continue;
            }
            assert!(ba.height > 0.0 && bb.width > 0.0, "layer {}: the path breaks at {:?}", ba.layer, ba.b);
            let sharp = (joints(a).1 - 127.0).abs() > 100.0;
            let gap = joint_gap(a, b);
            assert!(gap < if sharp { 0.04 } else { 0.01 }, "layer {}: the path's sections are {gap} half widths apart at {:?}", ba.layer, ba.b);
            joined += 1;
            on_top += (ba.layer as u32 == top) as usize;
            on_curves += (chord(a) < 2.0 && chord(b) < 2.0 && joints(a).1 != 127.0) as usize;
        }
        assert!(on_top > 50 && on_curves > 200, "{joined} joints, {on_top} on the top layer, {on_curves} between short chords that turn");
        // A skin's or solid fill's bead says where its layer's beads lie beside it instead.
        let (mut skins, mut sided) = (0usize, 0usize);
        for b in beads.iter().filter(|b| fab::print::bead::layer(b) as u32 == top) {
            let steps = (fab::print::bead::role(b) / stack::ROLE_STRIDE).floor() as u32;
            if stack::sides(stack::role(fab::print::bead::role(b))) {
                skins += 1;
                sided += (steps != 0) as usize;
            } else {
                assert_eq!(steps / 256, stack::NONE, "a bead on the top layer stacks under a wall");
            }
        }
        assert!(skins > 0 && sided * 2 > skins, "{sided} of the top layer's {skins} skin beads have a line beside them");
    }

    #[test]
    fn preview_arcs_take_the_chords_they_need() {
        // On this radius a chord within the sagitta may span 4 mm.
        let on_circle = |a: f32| [100.0 * a.cos(), 100.0 * a.sin(), 0.2];
        let arc = |a0: f32, a1: f32, t_start: f32| MoveRecord { kind: MoveKind::Extrude, flags: flags::ARC, p0: on_circle(a0), p1: on_circle(a1), sweep: a1 - a0,
            width: 0.4, height: 0.2, e: 1.0, layer: 1, z_layer: 0.2, t_start: t_start as f64, t_end: t_start as f64 + 1.0, ..Default::default() };
        let preview = |moves: &[MoveRecord]| build_preview(moves, &Default::default(), vec![[1.0; 4]; 1], &Machine::dual_nozzle_350(), &Default::default());
        let short = [arc(0.0, 0.005, 0.0), arc(0.005, 0.01, 1.0)];
        let joined = preview(&short);
        assert_eq!(joined.beads.count(), 1, "short arcs join into one chord");
        let bead = Bead::of(&all_beads(&joined.beads));
        assert_eq!((bead.b, bead.t1()), (short[1].p1, 2.0), "it ends where the second ends");
        assert_eq!(preview(&[arc(0.0, 0.03, 0.0), arc(0.03, 0.06, 1.0)]).beads.count(), 2, "one chord for both would leave the arc");
        assert_eq!(preview(&[arc(0.0, 0.19, 0.0)]).beads.count(), 5, "a long arc stays round");
    }

    #[test]
    fn a_layers_height_leaves_out_the_start_sequence_under_it() {
        let start = MoveRecord { kind: MoveKind::Travel, p0: [0.0, 0.0, 0.0], p1: [10.0, 0.0, 0.0], layer: 0, z_layer: 0.0, t_end: 1.0, ..Default::default() };
        let bead = MoveRecord { kind: MoveKind::Extrude, p0: [0.0, 0.0, 0.2], p1: [10.0, 0.0, 0.2], width: 0.4, height: 0.2, e: 1.0, layer: 0, z_layer: 0.2, t_start: 1.0, t_end: 2.0, ..Default::default() };
        let preview = build_preview(&[start, bead], &Default::default(), vec![[1.0; 4]; 1], &Machine::dual_nozzle_350(), &Default::default());
        assert_eq!((preview.layers.len(), preview.layers[0].z), (1, 0.2));
    }

    fn cube(min: [f64; 3], size: f64) -> PartMesh {
        let positions = (0..8u32).map(|i| [min[0] + size * (i & 1) as f64, min[1] + size * ((i >> 1) & 1) as f64, min[2] + size * ((i >> 2) & 1) as f64]).collect();
        let triangles = vec![[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]];
        PartMesh { positions, triangles }
    }

    /// A prism of `sides` round a vertical axis: a round part's walls in short moves.
    fn cylinder(centre: [f64; 2], radius: f64, height: f64, sides: u32) -> PartMesh {
        let mut positions = vec![[centre[0], centre[1], 0.0], [centre[0], centre[1], height]];
        for i in 0..sides {
            let (s, c) = (std::f64::consts::TAU * i as f64 / sides as f64).sin_cos();
            positions.extend([[centre[0] + radius * c, centre[1] + radius * s, 0.0], [centre[0] + radius * c, centre[1] + radius * s, height]]);
        }
        let triangles = (0..sides).flat_map(|i| {
            let (b0, t0, b1, t1) = (2 + 2 * i, 3 + 2 * i, 2 + 2 * ((i + 1) % sides), 3 + 2 * ((i + 1) % sides));
            [[0, b1, b0], [1, t0, t1], [b0, b1, t1], [b0, t1, t0]]
        }).collect();
        PartMesh { positions, triangles }
    }

    fn part(name: &str, filament: u32, nozzle: Option<usize>, mesh: PartMesh) -> Part {
        Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: name.into(), name: name.into(), filament, color: [1.0, 0.2, 0.2, 1.0], nozzle, mesh, field_bounds: None, field_floor: None, ..Default::default() }
    }

    /// Fab defaults with `n` materials, alternating left and right.
    fn settings(n: usize) -> PrintSettings {
        let mut s = defaults_settings();
        s.materials = (0..n).map(|i| JobMaterial { preset: String::new(), color: [0.9, 0.9, 0.9, 1.0], nozzle: i % 2, tray: None, dedicated: false }).collect();
        s
    }

    #[test]
    fn calibration_parts_slice_with_their_bands() {
        use fab_calibrate::{CouponSetup, Step};
        let machine = Machine::dual_nozzle_350();
        for step in [Step::Clearance, Step::Snap, Step::Flow, Step::Temperature, Step::PressureAdvance] {
            let c = fab_calibrate::make(step, &CouponSetup { layer: 0.4, ..Default::default() }).unwrap();
            let bounds = c.parts.iter().fold(fab_plate::Bounds::EMPTY, |b, (_, mesh)| b.union(&mesh.bounds()));
            let centre = machine.bed_center();
            let by = [centre[0] - (bounds.min[0] + bounds.max[0]) * 0.5, centre[1] - (bounds.min[1] + bounds.max[1]) * 0.5, -bounds.min[2]];
            let parts = c.parts.iter().map(|(name, mesh)| {
                let mut mesh = mesh.clone();
                mesh.translate(by);
                part(name, 1, None, mesh)
            }).collect();
            let mut plate_settings = vec![("fab_calibration_bands".into(), c.bands_text())];
            plate_settings.extend(c.process.clone());
            let plate = Plate { parts, excluded: Vec::new(), settings: plate_settings };
            let setup = resolve_setup(&settings(1), None, &plate, &machine).unwrap();
            let res = makepad_fab_slice::plate::slice_plate_painted_with(&setup, &plate, &[], &|_, _| {}).unwrap_or_else(|e| panic!("{step:?}: {e}"));
            let g = &res.gcode;
            assert!(g.lines().filter(|l| l.starts_with("G1") && l.contains(" E")).count() > 100, "{step:?} extrudes");
            match step {
                Step::Temperature => {
                    for t in [230, 225, 220, 215, 210, 205] {
                        assert!(g.contains(&format!("M104 S{t} T")), "{step:?}: the {t} band");
                    }
                }
                Step::PressureAdvance => {
                    for k in ["0.000", "0.030", "0.060"] {
                        assert!(g.contains(&format!("M900 K{k}")), "{step:?}: K {k}");
                    }
                }
                _ => assert!(!g.contains("M900"), "{step:?}: no PA without a band or a calibrated filament"),
            }
        }
    }

    /// Each colour prints on its own nozzle, in the file the printer reads and in the slice view:
    /// every extrusion's tool in the package's G-code feeds the nozzle its colour is assigned
    /// (the package's filament map), and at sampled moments of each bead the view draws that
    /// nozzle printing, at the bead, with the other one where the toolhead holds it, each in its
    /// own look. The colours sit crosswise (the first on the right nozzle), so no two numberings
    /// agree by accident.
    #[test]
    fn every_extrusion_prints_on_its_colours_nozzle() {
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part("a", 1, None, cube([100.0, 100.0, 0.0], 10.0)), part("b", 2, None, cube([200.0, 100.0, 0.0], 10.0))] };
        let machine = Machine::dual_nozzle_350();
        let mut st = settings(2);
        st.materials[0].nozzle = 1;
        st.materials[1].nozzle = 0;
        let s = run_slice(0, &st, None, &plate, &machine, "heads").unwrap();
        let package = s.settled.package_with(&|_| {}, &|| false).expect("the package");
        let mut zip = std::io::Cursor::new(package);
        let dir = makepad_zip_file::zip_read_central_directory(&mut zip).expect("a package");
        let mut text = |name: &str| String::from_utf8(dir.file_headers.iter().find(|f| f.file_name == name).unwrap_or_else(|| panic!("{name} in the package")).extract(&mut zip).unwrap()).unwrap();
        let gcode = text("Metadata/plate_1.gcode");
        let info = text("Metadata/slice_info.config");
        // The printer's nozzle per filament: 1 left, 2 right.
        let maps: Vec<usize> = info.split("key=\"filament_maps\" value=\"").nth(1).and_then(|v| v.split('"').next()).expect("the filament map")
            .split_whitespace().map(|v| v.parse::<usize>().unwrap() - 1).collect();
        assert_eq!(maps, [1, 0], "the package maps each filament to its colour's nozzle");
        let mut tool = None;
        let mut printed = [0usize; 2];
        for (i, line) in gcode.lines().enumerate() {
            if let Some(t) = line.strip_prefix('T').and_then(|t| t.split_whitespace().next()).and_then(|t| t.parse::<usize>().ok()) {
                tool = Some(t);
                continue;
            }
            let moves = ["G1 ", "G2 ", "G3 "].iter().any(|g| line.starts_with(g)) && (line.contains(" X") || line.contains(" Y"));
            let e = line.split_whitespace().find_map(|w| w.strip_prefix('E')).and_then(|e| e.parse::<f64>().ok()).unwrap_or(0.0);
            // Before the first tool command only the printer's own start routine extrudes.
            if let (true, true, Some(t)) = (moves, e > 0.0, tool) {
                let nozzle = maps.get(t).copied().unwrap_or_else(|| panic!("line {}: T{t} names no filament", i + 1));
                assert_eq!(nozzle, st.materials[t].nozzle, "line {}: tool {t} extrudes on nozzle {nozzle}, its colour's is {}", i + 1, st.materials[t].nozzle);
                printed[nozzle] += 1;
            }
        }
        assert!(printed.iter().all(|n| *n > 100), "both nozzles print: {printed:?}");
        // What the view draws at moments of each bead: both nozzles, each in its own colour
        // whatever it does; the one printing is the colour's, at the bead, and the other waits
        // where the toolhead holds it.
        let head = Toolhead::of(&machine);
        let mut app = fab::AppState::default();
        app.print.preview = Some(s.preview.clone());
        apply(&mut app.print, &PrintAction::Preview(true));
        let mut shown = [0usize; 2];
        let records: Vec<MoveRecord> = s.settled.layers.records().collect();
        for m in records.iter().filter(|m| m.kind == MoveKind::Extrude && m.filament > 0 && m.t_end - m.t_start > 1e-3).step_by(10) {
            let t = (m.t_start + m.t_end) * 0.5;
            apply(&mut app.print, &PrintAction::Seek(t));
            let frame = fab::viewport::print::PrintFrame::of(&app, None).expect("the slice view draws");
            let want = st.materials[m.filament as usize - 1].nozzle;
            let [l, r] = [0, 1].map(|i| frame.heads.get(i).copied().unwrap_or_else(|| panic!("{t:.3} s: both heads are drawn")));
            assert_eq!((l.nozzle, r.nozzle), (0, 1), "{t:.3} s: each head keeps its nozzle's look");
            let printing = if l.active { l } else { r };
            assert!(l.active != r.active && printing.nozzle == want, "{t:.3} s: filament {} prints on nozzle {want}, the view shows {:?} printing", m.filament, frame.heads);
            // On the bead it prints, where the design puts it (`designed`), but for as far as it
            // goes in the rounding of the bead's times.
            let cut = s.preview.cut_at(t);
            let (k, i) = cut_tails(&cut).rev().find(|&(k, i)| { let (a, e) = ends(&instance(&s.preview.beads.0[k], i)); off_line(printing.tip, a, e) <= ON_LINE })
                .unwrap_or_else(|| panic!("{t:.3} s: the printing nozzle {:?} is on a bead started by then", printing.tip));
            let bead = instance(&s.preview.beads.0[k], i);
            let (a, e) = ends(&bead);
            let (t0, t1) = (fab::print::bead::t0(&bead) as f64, fab::print::bead::t1(&bead) as f64);
            let err = span_rounding(t1 - t0, t);
            let speed = (distance(a, e) as f64 / (t1 - t0).max(f64::MIN_POSITIVE)).max(m.v_cruise.max(m.v_entry).max(m.v_exit) as f64);
            let design = designed(&records, t, &whole_bead(&records, &s.preview.beads.0[k], i, 0.0));
            let bound = ON_LINE + (speed * err) as f32;
            assert!(distance(printing.tip, design) <= bound, "{t:.3} s: the printing nozzle {:?} is where the design puts it, {design:?} (at most {bound} mm off)", printing.tip);
            let ([lx, ly, lz], [rx, ry, rz]) = (l.tip, r.tip);
            assert!((rx - lx - head.offset_x).abs() < 1e-3 && (ry - ly).abs() < 1e-3, "{t:.3} s: the right nozzle {:?} sits {} mm right of the left {:?}", r.tip, head.offset_x, l.tip);
            // The waiting nozzle stands above the printing one, whichever it is.
            let lift = if r.active { head.lift } else { -head.lift };
            assert!(head.lift > 0.0 && (lz - rz - lift).abs() < 1e-3, "{t:.3} s: the waiting nozzle stands {} mm up: left {:?}, right {:?}", head.lift, l.tip, r.tip);
            shown[want] += 1;
        }
        assert!(shown.iter().all(|n| *n > 10), "the view shows both nozzles printing: {shown:?}");
    }

    #[test]
    fn two_parts_on_two_nozzles_slice_and_preview() {
        // Heat-set inserts ride in both cubes: steps after the print, never in it.
        let melt = |into: &str, size: &str| fab_plate::ExcludedPart {
            part: part(&format!("{into} {size}"), 1, None, cube([0.0, 0.0, 0.0], 1.0)), link: None, frame: None,
            insert: Some(fab_plate::Insert { into: into.into(), melt: Some(fab_plate::melt::Melt { size: size.into(), ..Default::default() }), ..Default::default() }),
            render: Default::default(), handles: Default::default(), model_to_plate: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]], paint: None,
        };
        let excluded = vec![melt("a", "M3"), melt("b", "M3"), melt("a", "M3"), melt("a", "M2")];
        let plate = Plate { excluded, settings: Vec::new(), parts: vec![part("a", 1, None, cube([100.0, 100.0, 0.0], 10.0)), part("b", 2, None, cube([200.0, 100.0, 0.0], 10.0))] };
        let machine = Machine::dual_nozzle_350();
        let s = run_slice(0, &settings(2), None, &plate, &machine, "two").unwrap();
        let pv = &s.preview;
        // One step per size and part, the iron at the print temperature of the part's filament.
        let iron = |tool: usize| s.settled.job.fil("nozzle_temperature", s.settled.tools.iter().position(|&t| t == tool).unwrap()).round() as u32;
        let steps: Vec<(&str, u32, &str, u32)> = pv.melts.iter().map(|m| (m.size.as_str(), m.count, m.into.as_str(), m.iron)).collect();
        assert_eq!(steps, [("M3", 2, "a", iron(0)), ("M3", 1, "b", iron(1)), ("M2", 1, "a", iron(0))], "the inserts to melt in after the print");
        assert!(iron(0) > 150 && pv.summary.iter().any(|(k, v)| k == "Melt in after" && v == "2 × M3 into a · 1 × M3 into b · 1 × M2 into a"), "{:?}", pv.summary);
        let figures = pv.printability.plate.as_ref().expect("the sliced figures");
        assert!((figures.time_s-pv.total).abs() < 1e-6);
        assert_eq!(figures.filaments.len(), 2);
        assert_eq!(pv.markers.count(), pv.printability.issues.len()*2);
        // The printer package, made on demand from the settled slice's layer records.
        let package = s.settled.package_with(&|_| {}, &|| false).expect("the package");
        assert_eq!(&package[..2], b"PK");
        let starts = |r: &RetainedInstances| r.data().chunks(PREVIEW_SLOTS).map(fab::print::bead::t0).collect::<Vec<f32>>();
        assert!(pv.beads.count() > 100, "{} beads", pv.beads.count());
        // The surface, lining and core streams, each in time order: merged, they are too.
        assert!(pv.beads.0.iter().all(|r| starts(r).windows(2).all(|w| w[0] <= w[1])), "each stream in time order");
        let merged: Vec<f32> = pv.beads.each_in_time().map(fab::print::bead::t0).collect();
        assert_eq!(merged.len(), pv.beads.count(), "the streams hold every bead");
        assert!(merged.windows(2).all(|w| w[0] <= w[1]), "beads in time order, stream by stream");
        // The cubes are closed in (two walls, skins above and below): their inner walls are the
        // lining and their fills the core.
        let roles = |r: &RetainedInstances| -> Vec<f32> { r.data().chunks(PREVIEW_SLOTS).map(|b| fab::print::bead::role(b) % 32.0).collect() };
        let (lined, cored) = (roles(pv.beads.of(BeadStream::Lining)), roles(pv.beads.of(BeadStream::Core)));
        assert!(!lined.is_empty() && lined.iter().all(|&r| r == 2.0), "the lining holds the cubes' inner walls: roles {:?}", lined.iter().take(8).collect::<Vec<_>>());
        assert!(!cored.is_empty() && cored.iter().all(|&r| [4.0, 5.0, 9.0, 18.0].contains(&r)), "the core holds the cubes' inner fills: roles {:?}", cored.iter().take(8).collect::<Vec<_>>());
        assert!(starts(&pv.travel).windows(2).all(|w| w[0] <= w[1]), "travel in time order");
        let kinds = |r: &RetainedInstances| r.data().chunks(PREVIEW_SLOTS).map(|c| fab::print::bead::kind(c) % kind::MODE_STRIDE).collect::<Vec<f32>>();
        assert!(pv.travel.count() > 0 && kinds(&pv.travel).iter().all(|&k| k == kind::TRAVEL || k == kind::WIPE || k == kind::ZHOP), "moves that print stay out of the travel stream");
        assert!(pv.beads.0.iter().all(|r| kinds(r).iter().all(|&k| k != kind::TRAVEL && k != kind::WIPE && k != kind::ZHOP)), "travel stays out of the printed beads");
        assert!(pv.layers.len() >= 40, "{} layers", pv.layers.len());
        // Real timing: two small parts take minutes, not days.
        assert!(pv.total > 60.0 && pv.total < 4.0 * 3600.0, "print time {} s", pv.total);
        assert!(pv.roles.iter().any(|r| r.name == "Outer wall"));
        // Both nozzles print, and the timeline knows which one is active.
        let noz: Vec<f32> = all_beads(&pv.beads).chunks(PREVIEW_SLOTS).filter(|c| fab::print::bead::kind(c) == kind::EXTRUDE).map(|c| fab::print::bead::tag(c) % 2.0).collect();
        assert!(noz.contains(&0.0) && noz.contains(&1.0));
        let mid = pv.layers[pv.layers.len() / 2];
        let now = pv.timeline.now((mid.t_start + mid.t_end) * 0.5);
        assert!(now.nozzles[0][0] < now.nozzles[1][0], "left nozzle left of the right one");
        plays_the_records(&s, &machine);
        // The tower stays clear of both parts and inside both reaches.
        let at = tower_spot(&plate, &machine, 60.0);
        assert!(at[0] >= 25.0 && at[0] + 60.0 <= 325.0, "{at:?}");
    }

    /// A bead as the design has it ([`whole_bead`]).
    struct Whole {
        /// Where it starts and ends.
        ends: ([f32; 3], [f32; 3]),
        /// When, as its beads have it (s, on the beads' clock).
        times: (f64, f64),
        /// When its first record starts and its last ends (s, on theirs).
        moves: (f64, f64),
    }

    /// The bead `stream`'s `i`th is, as the design has it (`far`: how far the beads' clock is
    /// ahead of the records'): a tip's own bead ([`fab::print::split_tips`]) is a share of the
    /// bead it was cut from, on its line and in its time, so the beads on from it in the stream to
    /// where a record starts as it starts and to where one ends as it ends. The records its times
    /// take in, but for their rounding, start and end there.
    fn whole_bead(records: &[MoveRecord], stream: &RetainedInstances, i: usize, far: f64) -> Whole {
        let at = |k: usize| instance(stream, k);
        // A bead's times on the records' clock, and how far they round at most.
        let span = |b: &[f32]| {
            let (t0, t1) = (fab::print::bead::t0(b) as f64 - far, fab::print::bead::t1(b) as f64 - far);
            (t0, t1, span_rounding(t1 - t0, t1 + far))
        };
        let starts = |b: &[f32]| {
            let (t0, _, err) = span(b);
            records[records.partition_point(|r| r.t_start < t0 - err)..].iter().take_while(|r| r.t_start <= t0 + err).any(|r| r.p0 == ends(b).0)
        };
        let finishes = |b: &[f32]| {
            let (_, t1, err) = span(b);
            records[records.partition_point(|r| r.t_end < t1 - err)..].iter().take_while(|r| r.t_end <= t1 + err).any(|r| r.p1 == ends(b).1)
        };
        let (mut i0, mut i1) = (i, i);
        while i0 > 0 && ends(&at(i0 - 1)).1 == ends(&at(i0)).0 && !starts(&at(i0)) {
            i0 -= 1;
        }
        while i1 + 1 < stream.count() && ends(&at(i1 + 1)).0 == ends(&at(i1)).1 && !finishes(&at(i1)) {
            i1 += 1;
        }
        let (first, last) = (at(i0), at(i1));
        let ((a, _), (_, b)) = (ends(&first), ends(&last));
        let ((t0, _, e0), (_, t1, e1)) = (span(&first), span(&last));
        let (lo, hi) = (records.partition_point(|r| r.t_start < t0 - e0), records.partition_point(|r| r.t_end <= t1 + e1));
        let window = &records[lo..hi.max(lo)];
        let start = window.iter().find(|r| r.p0 == a).unwrap_or_else(|| panic!("the bead from {a:?} starts where a record does"));
        let end = window.iter().rev().find(|r| r.p1 == b).unwrap_or_else(|| panic!("the bead to {b:?} ends where a record does"));
        Whole { ends: (a, b), times: (t0 + far, t1 + far), moves: (start.t_start, end.t_end) }
    }

    /// Where `b` is in `stream` (in time order), if there.
    fn index_of(stream: &RetainedInstances, b: &[f32; PREVIEW_SLOTS]) -> Option<usize> {
        let t0 = fab::print::bead::t0(b);
        (0..fab::print::started_by(stream, t0 as f64)).rev().take_while(|&k| fab::print::bead::t0(&instance(stream, k)) == t0).find(|&k| instance(stream, k) == *b)
    }

    /// Where the T3 design puts the head at `t` inside `bead` ([`whole_bead`]), from the records
    /// alone: an arc that takes several chords, along the chord its time's share is in, at that
    /// share; else along the bead from its first record's start to its last's end, at the share
    /// of their time. How far that is from the records' own point is the design's whole deviation
    /// there.
    fn designed(records: &[MoveRecord], t: f64, bead: &Whole) -> [f32; 3] {
        let r = &records[records.partition_point(|r| r.t_start <= t).saturating_sub(1)];
        if r.flags & flags::ARC != 0 && r.sweep.abs() > 1e-6 && t > r.t_start && t < r.t_end {
            let (n, at) = arc_chords(r);
            if n > 1 {
                let f = (t - r.t_start) / (r.t_end - r.t_start) * n as f64;
                let i = (f as usize).min(n - 1);
                let (fa, fb) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
                return along(if i == 0 { r.p0 } else { at(fa) }, if i + 1 == n { r.p1 } else { at(fb) }, (f - i as f64) as f32);
            }
        }
        let ((a, b), (t0, t1)) = (bead.ends, bead.moves);
        along(a, b, fraction(t, t0, t1))
    }

    /// A bed point (mm, under 512) is an f32 with steps of 256 ε: the head's point along a bead
    /// (`p0 + (p1 - p0) f`) and a distance to a line each round a few times, four steps each.
    const ON_LINE: f32 = 8.0 * 256.0 * f32::EPSILON;

    /// The step (s) of an f32 clock at `t`: a bead's start is its record's rounded to half of it.
    fn clock_step(t: f64) -> f64 {
        t.abs() * f32::EPSILON as f64
    }

    /// How far (s) a bead's end is off its records' at most: its start's rounding (half a step of
    /// the clock), its f16 duration's (2^-11 of it) and the sum's (half a step).
    fn span_rounding(duration: f64, t: f64) -> f64 {
        duration.abs() * 2f64.powi(-11) + clock_step(t)
    }

    fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
        (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
    }

    /// A builder's playback, as its preview makes it.
    fn played(mut b: PreviewBuilder) -> BeadTimeline {
        b.close_run();
        b.stack_closed(true);
        b.flush();
        let (beads, travel) = b.published.as_mut().expect("flushed").publish();
        let (rows, states) = (std::mem::take(&mut b.rows), std::mem::take(&mut b.states));
        b.playback(beads, travel, rows, states)
    }

    /// How far (mm) `p` is from the segment `a`..`b`.
    fn off_line(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
        let (d, w) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| p[i] - a[i]));
        let dd: f32 = d.iter().map(|x| x * x).sum();
        let f = if dd > 0.0 { (w.iter().zip(&d).map(|(x, y)| x * y).sum::<f32>() / dd).clamp(0.0, 1.0) } else { 0.0 };
        (0..3).map(|i| (w[i] - d[i] * f).powi(2)).sum::<f32>().sqrt()
    }

    fn ends(b: &[f32]) -> ([f32; 3], [f32; 3]) {
        ([b[0], b[1], b[2]], [b[4], b[5], b[6]])
    }

    fn instance(stream: &RetainedInstances, i: usize) -> [f32; PREVIEW_SLOTS] {
        stream.data_slices(i * PREVIEW_SLOTS..(i + 1) * PREVIEW_SLOTS).next().expect("an instance").1.try_into().expect("a whole instance")
    }

    /// The last few beads started in each of the cut's streams (the stream, the bead in it),
    /// where the beads started and not ended are.
    fn cut_tails(cut: &fab::print::RunCut) -> impl DoubleEndedIterator<Item = (usize, usize)> {
        cut.ranges().into_iter().enumerate().flat_map(|(k, r)| (r.end.saturating_sub(8)..r.end).map(move |i| (k, i as usize)))
    }

    /// The beads of every stream, one stream after another.
    fn all_beads(beads: &BeadStreams) -> Vec<f32> {
        beads.each().flatten().copied().collect()
    }

    /// The same beads in each stream.
    pub(super) fn same_beads(a: &BeadStreams, b: &BeadStreams) -> bool {
        a.0.iter().zip(&b.0).all(|(a, b)| a.data() == b.data())
    }

    /// The beads the shader cuts at `t` (started by then, not yet ended): of the timeline's beads
    /// and of its travel.
    fn cut_at(tl: &BeadTimeline, t: f64) -> Vec<[f32; PREVIEW_SLOTS]> {
        let n = fab::print::started_by(&tl.travel, t);
        let beads = cut_tails(&tl.beads.cut_at(t)).map(|(k, i)| instance(&tl.beads.0[k], i));
        beads.chain((n.saturating_sub(8)..n).map(|i| instance(&tl.travel, i))).filter(|b| fab::print::bead::t1(b) as f64 > t).collect()
    }

    /// The playback of a slice against the records it was made of (the settled slice's):
    /// - fed whole, by its layers (as its preview was) or seven records at a time: the same beads
    ///   and the same head at every record's start and middle;
    /// - something plays at every moment of the print, or the last thing holds at its end, only
    ///   where the beads' times round (f32 starts, f16 durations);
    /// - in the middle of every record the head holds what the record says and does what it does;
    /// - the bead the shader cuts at the playhead is the one the head is on;
    /// - in the middle and at the end of every record the head is where the design puts it
    ///   (`designed`), but for the rounding of the beads' times;
    /// - twenty hours into a print the same, and the head never goes back.
    /// It prints how far the design is from the playback before beads (the records' points), and
    /// the head from the design.
    fn plays_the_records(s: &Sliced, machine: &Machine) {
        use fab::print::bead;
        let records: Vec<MoveRecord> = s.settled.layers.records().collect();
        let stats = &s.settled.stats;
        let fed = |n: usize, t0: f64| {
            let mut b = PreviewBuilder::new(machine);
            b.temps = s.settled.layers.nozzle_temps.clone();
            for part in records.chunks(n) {
                b.place(t0, [0.0; 2], None, part.iter().copied());
            }
            b
        };
        let head = |n: &PrintNow| (n.nozzles, n.active, n.head, n.doing.clone(), n.filament, n.nozzle_temps.clone(), n.bed_temp, n.fan, n.speed);
        for pv in [fed(records.len(), 0.0).preview(None, Default::default(), stats), fed(7, 0.0).preview(None, Default::default(), stats)] {
            assert!(same_beads(&pv.beads, &s.preview.beads) && pv.travel.data() == s.preview.travel.data(), "the same beads however the records come");
            for m in &records {
                for t in [m.t_start, (m.t_start + m.t_end) * 0.5] {
                    assert_eq!(head(&pv.timeline.now(t)), head(&s.preview.timeline.now(t)), "the same head at {t} s");
                }
            }
        }
        let total = s.preview.total;
        let temps = &s.settled.layers.nozzle_temps;
        // The playback before beads, the reference: the record that starts last by `t` (the
        // first when none does), where it is then.
        let record_now = |t: f64| {
            let r = &records[records.partition_point(|r| r.t_start <= t).saturating_sub(1)];
            (r, if t >= r.t_end { r.p1 } else if t <= r.t_start { r.p0 } else { r.position_at(t) })
        };
        let mut report = Vec::new();
        for far in [0.0, 20.0 * 3600.0] {
            let tl = played(fed(7, far));
            let mut spans: Vec<(f64, f64)> = tl.beads.each().chain(fab::print::each_instance(&tl.travel))
                .map(|b| (bead::t0(b) as f64, bead::t1(b) as f64)).chain(tl.rows.iter().map(|r| (r.t0, r.t1))).collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut reach, mut slack, mut holds) = (far, clock_step(far), 0);
            for &(a, b) in &spans {
                if a > reach {
                    assert!(a - reach <= slack + clock_step(a) / 2.0, "{far} s on: nothing plays from {reach} to {a} s");
                    let t = (a + reach) * 0.5;
                    assert!(tl.playing(t).is_some_and(|p| p.span().1 <= t), "{far} s on: {t} s holds the last move at its end");
                    holds += 1;
                }
                if b > reach {
                    (reach, slack) = (b, span_rounding(b - a, b));
                }
            }
            assert!((reach - far - total).abs() <= slack, "{far} s on: the playback ends at {reach} s, the print at {} s", far + total);
            let (mut worst_design, mut worst_beyond, mut worst_cut) = (0.0f32, 0.0f32, 0.0f32);
            for m in records.iter().filter(|m| m.t_end > m.t_start) {
                // In the middle of a record: what it holds, exactly (the holds' times are the
                // records'); what it does, where its middle is past the rounding of the starts
                // around it (half a step of the clock each side).
                let t = far + (m.t_start + m.t_end) * 0.5;
                let now = tl.now(t);
                let want = (m.nozzle as usize, m.filament, (0..machine.nozzles.len().max(2)).map(|n| temps[m.temps as usize].get(n).copied().unwrap_or(0)).collect::<Vec<_>>(), m.t_bed, m.fan_part);
                assert_eq!((now.head, now.filament, now.nozzle_temps.clone(), now.bed_temp, now.fan), want, "{t} s: the head holds what the record says");
                if m.t_end - m.t_start > clock_step(far + m.t_end) {
                    assert_eq!(now.doing, doing(m.kind, m.role, m.flags), "{t} s: the head does what the record does");
                }
                // The shader cuts the beads started and not ended at the playhead to the head: the
                // one the head is on, exactly on its line; one whose end rounds past the next's
                // start, by as far as the head goes in that rounding.
                let tip = now.nozzles[now.active];
                let playing = tl.playing(t).expect("something plays");
                let pace = |b: &[f32]| { let (a, e) = ends(b); distance(a, e) as f64 / (bead::t1(b) - bead::t0(b)).max(f32::MIN_POSITIVE) as f64 };
                for c in cut_at(&tl, t) {
                    let (a, e) = ends(&c);
                    let off = off_line(tip, a, e);
                    let bound = match &playing {
                        Playing::Bead(b) if *b == c => ON_LINE,
                        Playing::Bead(b) => ON_LINE + (pace(b) * (span_rounding((bead::t1(&c) - bead::t0(&c)) as f64, t) + clock_step(t) / 2.0)) as f32,
                        // A wait or seam mark the bead went over: on its path.
                        Playing::Row(_) => ON_LINE + CHORD_SAGITTA,
                    };
                    assert!(off <= bound, "{t} s: the shader cuts a bead {off} mm off the head (at most {bound})");
                    worst_cut = worst_cut.max(off);
                }
                if let Playing::Bead(b) = &playing {
                    assert!(bead::t1(b) as f64 <= t || cut_at(&tl, t).into_iter().any(|c| c == *b), "{t} s: the shader cuts the bead the head is on");
                }
                // Where the head is, in the middle and at the end of the record: where the design
                // puts it (`designed`; at a bead's or row's ends the records' point), but for as far
                // as it goes in the rounding of the bead's times. How far the design is from the
                // playback before beads is reported, not bounded.
                for t in [t, far + m.t_end] {
                    let (r, want) = record_now(t - far);
                    let now = tl.now(t);
                    let (design, slip) = match tl.playing(t).expect("something plays") {
                        Playing::Bead(b) => {
                            let (t0, t1) = (bead::t0(&b) as f64, bead::t1(&b) as f64);
                            let err = span_rounding(t1 - t0, t);
                            let speed = pace(&b).max(r.v_cruise.max(r.v_entry).max(r.v_exit) as f64);
                            let arc = r.flags & flags::ARC != 0 && t - far > r.t_start && t - far < r.t_end;
                            let (stream, i) = tl.beads.0.iter().chain([&tl.travel]).find_map(|s| index_of(s, &b).map(|i| (s, i))).expect("the bead plays from its stream");
                            let whole = whole_bead(&records, stream, i, far);
                            let (t0, t1) = whole.times;
                            (if arc || (t - t0 > err && t1 - t > err) { designed(&records, t - far, &whole) } else { want }, speed * err)
                        }
                        // Its times are the records': but for a bead's start next to it (half a step).
                        Playing::Row(row) => {
                            (if t > row.t0 && t < row.t1 { along(row.p0, row.p1, fraction(t, row.t0, row.t1)) } else { want }, r.v_cruise.max(r.v_entry).max(r.v_exit) as f64 * clock_step(t) / 2.0)
                        }
                    };
                    let (off, bound) = (distance(now.nozzles[now.active], design), ON_LINE + slip as f32);
                    assert!(off <= bound, "{t} s: the head is {off} mm from where the design puts it (at most {bound}): {:?} at {design:?}, record {:?} {:?} {}..{} {:?} -> {:?}", now.nozzles[now.active], r.kind, r.role, r.t_start, r.t_end, r.p0, r.p1);
                    (worst_design, worst_beyond) = (worst_design.max(distance(design, want)), worst_beyond.max(off));
                }
            }
            // Never back: the latest thing to start plays on (both starts rounded, half a step of
            // the clock each), a bead on after a row inside it.
            let mut last: Option<((f64, f64), bool)> = None;
            for i in 0..=20000 {
                let t = far + total * i as f64 / 20000.0;
                let p = tl.playing(t).expect("something plays");
                let now = (p.span(), matches!(p, Playing::Row(_)));
                if let Some(((s0, e0), row)) = last {
                    let ((s1, e1), _) = now;
                    assert!(s1 + clock_step(s0) >= s0 || (row && !now.1 && e1 >= e0), "{t} s: the head goes back from {:?} to {:?}", (s0, e0), (s1, e1));
                }
                last = Some(now);
            }
            report.push(format!("{far} s on: {} spans, {holds} holds; the design off the records' point up to {worst_design} mm, the head off the design up to {worst_beyond} mm; cut beads off the head {worst_cut} mm", spans.len()));
        }
        eprintln!("fab playback parity: {}", report.join("; "));
    }

    /// More than two heads: the head printing is named by number, with every head's target.
    /// And the order things play in: a nozzle change, a bead on the fourth head with a wait inside
    /// it (the wait plays, then the bead again), a retract, a Z hop (drawn as travel), the end held.
    #[test]
    fn playback_names_one_head_of_many() {
        let rec = |kind: MoveKind, t: [f64; 2], p0: [f32; 3], p1: [f32; 3], nozzle: u8, temps: u32| MoveRecord {
            t_start: t[0], t_end: t[1], kind, role: Role::OuterWall, p0, p1, tool: nozzle, nozzle, filament: nozzle + 1, width: 0.45, height: 0.2,
            e: if kind == MoveKind::Extrude { 0.4 } else { 0.0 }, f_cmd: 100.0, temps, t_bed: 60, fan_part: 50, z_layer: 0.2, object: u16::MAX,
            flags: if kind == MoveKind::FirmwareMacro { flags::NOZZLE_CHANGE } else { 0 }, ..Default::default()
        };
        let records = [
            rec(MoveKind::Travel, [0.0, 1.0], [0.0, 0.0, 0.2], [10.0, 0.0, 0.2], 0, 0),
            rec(MoveKind::FirmwareMacro, [1.0, 5.0], [10.0, 0.0, 0.2], [10.0, 0.0, 0.2], 3, 1),
            rec(MoveKind::Extrude, [5.0, 6.0], [10.0, 0.0, 0.2], [20.0, 0.0, 0.2], 3, 1),
            rec(MoveKind::Dwell, [6.0, 8.0], [20.0, 0.0, 0.2], [20.0, 0.0, 0.2], 3, 1),
            rec(MoveKind::Extrude, [8.0, 9.0], [20.0, 0.0, 0.2], [30.0, 0.0, 0.2], 3, 1),
            rec(MoveKind::Retract, [9.0, 9.5], [30.0, 0.0, 0.2], [30.0, 0.0, 0.2], 3, 1),
            rec(MoveKind::ZHop, [9.5, 10.0], [30.0, 0.0, 0.2], [30.0, 0.0, 0.6], 3, 1),
        ];
        let mut b = PreviewBuilder::with_head(Toolhead { offset_x: 0.0, lift: 0.0 }, true, 4);
        b.temps = Arc::new(vec![vec![220, 0, 0, 0], vec![0, 0, 0, 230]]);
        b.feed(&records);
        let tl = played(b);
        assert_eq!((tl.beads.count(), tl.travel.count()), (1, 2), "one bead over the wait; the travel and the Z hop");
        assert_eq!(fab::print::each_instance(&tl.travel).map(|b| fab::print::bead::kind(b)).collect::<Vec<_>>(), [kind::TRAVEL, kind::ZHOP]);
        let at = |t: f64| {
            let n = tl.now(t);
            (n.doing_text(), n.nozzle_temps.clone(), n.head, n.nozzles[n.active])
        };
        assert_eq!(at(0.5), ("Travel on Tool 1".to_string(), vec![220, 0, 0, 0], 0, [5.0, 0.0, 0.2]));
        assert_eq!(at(3.0), ("Nozzle change on Tool 4".to_string(), vec![0, 0, 0, 230], 3, [10.0, 0.0, 0.2]));
        assert_eq!(at(7.0).0, "Wait on Tool 4");
        assert_eq!(at(7.0).3, [20.0, 0.0, 0.2], "the wait plays where it waits");
        let (doing, _, head, [x, y, z]) = at(8.5);
        assert!(doing == "Outer wall on Tool 4" && head == 3 && x > 20.0 && x < 30.0 && y == 0.0 && z == 0.2, "the bead plays on after the wait: {doing} at {x} {y} {z}");
        assert_eq!(at(9.25).0, "Retract on Tool 4");
        let [x, y, z] = at(9.75).3;
        // z under 1 mm: f32 steps of ε at most, and 0.2 + (0.6 - 0.2) / 2 rounds four times.
        assert!(x == 30.0 && y == 0.0 && (z - 0.4).abs() <= 4.0 * f32::EPSILON, "half way up the Z hop: {z}");
        assert_eq!(at(9.75).0, "Z hop on Tool 4");
        assert_eq!(at(20.0).3, [30.0, 0.0, 0.6], "the end holds");
        assert_eq!(tl.now(-1.0).nozzle_temps, Vec::<i16>::new(), "nothing before the print");
    }

    #[test]
    fn print_eye_removes_and_restores_toolpaths_layers_and_preview_beads() {
        use fab_model::{Change, FabModel, PlaceArg, eval::Evaluator};
        let source = format!("{}let a = m.box({{size: [10mm 8mm 10mm]}})\nlet b = m.box({{size: [10mm 4mm 10mm]}})\nobject(a)\nobject(b)\n", fab_model::program::EMPTY);
        let mut model = FabModel::with_script("eyes", "eyes.cad.splash", &source);
        let machine = Machine::dual_nozzle_350();
        let mut evaluator = Evaluator::new(machine.clone(), fab_model::Modelling::Exact);
        let place = |object: &str, arg| Change::Place { instance: "eyes".into(), object: object.into(), arg };
        model.apply(&mut evaluator, "positions", model.head(), &[
            place("a", PlaceArg::At(Some([100.0, 160.0]))),
            place("b", PlaceArg::At(Some([240.0, 160.0]))),
        ], None).unwrap();
        let mut full_layers = 0;
        let mut old_id = None;
        let mut shown = None;
        for (request, printed) in [("initial", true), ("off", false), ("on", true)] {
            if request != "initial" {
                let (c, ev) = model.evaluate(&mut evaluator, None).unwrap();
                let action = fab::api::PartAction::SetPrint { objects: vec!["eyes/a".into()], print: printed };
                let changes = crate::plate_edit::edits(&c, &ev, &action).unwrap();
                model.apply(&mut evaluator, request, model.head(), &changes, None).unwrap();
            }
            let (_, ev) = model.evaluate(&mut evaluator, None).unwrap();
            let id = crate::live_slice::plate_id(&ev);
            assert_ne!(old_id, Some(id), "a print toggle invalidates the live slice");
            old_id = Some(id);
            let setup = resolve_setup(&settings(1), None, &ev.plate, &machine).unwrap();
            let result = makepad_fab_slice::plate::slice_plate(&setup, &ev.plate).unwrap();
            let expected = if printed { 2 } else { 1 };
            assert_eq!(result.objects.len(), expected);
            assert_eq!(result.toolpaths.objects.len(), expected);
            assert!(result.layers().iter().flat_map(|l| &l.objects).all(|o| o.object < expected));
            let records: Vec<_> = result.timeline.moves().cloned().collect();
            let preview = build_preview(&records, &result.timeline, vec![[0.8, 0.8, 0.8, 1.0]], &machine, &result.stats);
            shown = Some(preview.clone());
            let beads = all_beads(&preview.beads);
            let extrusion: Vec<_> = beads.chunks(PREVIEW_SLOTS).filter(|b| fab::print::bead::kind(b) == kind::EXTRUDE && fab::print::bead::tag(b) >= 2.0).collect();
            assert!(!extrusion.is_empty());
            if printed {
                assert!(extrusion.iter().any(|b| b[0] < 150.0));
                assert!(extrusion.iter().any(|b| b[0] > 200.0));
                if full_layers == 0 { full_layers = result.layers().len(); }
                assert_eq!(result.layers().len(), full_layers);
            } else {
                assert!(result.layers().len() < full_layers);
                assert!(result.timeline.moves().filter(|m| m.kind == MoveKind::Extrude && m.object != u16::MAX).all(|m| m.p0[0] > 200.0 && m.object == 0));
                assert!(extrusion.iter().all(|b| b[0] > 200.0 && (fab::print::bead::tag(b) / 2.0).floor() == 1.0));
                assert!(preview.layers.iter().all(|l| l.z <= 4.001));
            }
        }
        // Excluding the last placement also clears the prior printable preview.
        let (_, update) = model.apply(&mut evaluator, "all-off", model.head(), &[
            place("a", PlaceArg::Print(false)), place("b", PlaceArg::Print(false)),
        ], None).unwrap();
        let (_, ev) = update.unwrap();
        let mut state = PrintState::default();
        state.preview = shown.clone();
        state.compare = shown.clone();
        state.last_settled = shown;
        let mut printing = Printing::default();
        printing.plate_changed(&mut state, &ev);
        assert!(state.preview.is_none() && state.compare.is_none() && state.last_settled.is_none());
        assert!(state.live_contours.is_none() && !state.stale);
        assert_eq!(ev.plate.excluded.len(), 2);
    }

    #[test]
    fn a_part_on_a_nozzle_its_filament_is_not_on_is_an_error() {
        // Material 2 on the left nozzle while part b was mapped to print on the right.
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part("a", 1, None, cube([100.0, 100.0, 0.0], 10.0)), part("b", 2, Some(1), cube([200.0, 100.0, 0.0], 10.0))] };
        let mut st = settings(2);
        st.materials[1].nozzle = 0;
        let e = run_slice(0, &st, None, &plate, &Machine::dual_nozzle_350(), "x").err().unwrap();
        assert!(e.contains("must print on nozzle 2"), "{e}");
    }

    /// Installed profiles whose selection names no plate: the plate is the printer's own
    /// default and slices; while nobody picks one it follows the materials (Textured PEI, else
    /// the first that suits them all), it is empty only when none fits, and a plate picked by
    /// hand stays.
    #[test]
    fn an_unpicked_plate_defaults_to_one_every_material_suits() {
        use makepad_fab_settings::import::preset_json;
        use makepad_fab_settings::profiles::{RawPreset, VENDOR_APP_DIR};
        let dir = std::env::temp_dir().join(format!("fab-plate-default-test-{}", std::process::id()));
        let sys = dir.join("system").join("Test");
        let base = defaults_setup(&defaults_settings(), &Machine::dual_nozzle_350(), 1);
        let write = |kind: &str, name: &str, values: Config| {
            let folder = sys.join(kind);
            std::fs::create_dir_all(&folder).unwrap();
            let raw = RawPreset { kind: kind.into(), name: name.into(), from: "system".into(), values, ..Default::default() };
            std::fs::write(folder.join(format!("{name}.json")), preset_json(&raw)).unwrap();
        };
        let mut printer = base.machine.values.clone();
        printer.set_str("printer_model", "Bambu Lab H2D");
        write("machine", "Test printer 0.4", printer);
        // The printer's model (not a selectable preset) records its default plate.
        std::fs::write(sys.join("machine").join("model.json"), r#"{"type":"machine_model","name":"Bambu Lab H2D","instantiation":"false","default_bed_type":"Engineering Plate"}"#).unwrap();
        write("process", "Test 0.20", base.process.values.clone());
        let suits: [(&str, fn(&str) -> bool); 3] = [
            ("Test PLA", |_| true),
            ("Test PETG", |p| p != "Engineering Plate" && p != "High Temp Plate"),
            ("Test HT", |p| p == "High Temp Plate"),
        ];
        for (name, suits) in suits {
            let mut values = base.filaments[0].values.clone();
            for (plate, key) in PLATES {
                let t = if suits(plate) { "55" } else { "0" };
                values.set_vec(key, vec![t.into()]);
                values.set_vec(&format!("{key}_initial_layer"), vec![t.into()]);
            }
            write("filament", name, values);
        }
        std::fs::write(dir.join(format!("{VENDOR_APP_DIR}.conf")), r#"{"presets":{"machine":"Test printer 0.4","process":"Test 0.20","filaments":["Test PLA"]}}"#).unwrap();
        let cat = Arc::new(catalog_in(std::slice::from_ref(&dir), &dir.join("imports"), &[]).expect("the test profiles"));
        assert_eq!(cat.selection.as_ref().map(|s| s.plate.as_str()), Some(""), "the selection names no plate");
        let (mut printing, mut state) = (Printing::default(), PrintState::default());
        printing.event(&mut state, &PrintEvent::Catalog(Some(cat.clone())));
        let with = |printing: &Printing, state: &mut PrintState, presets: &[&str]| {
            state.settings.materials = presets.iter().enumerate().map(|(i, p)| JobMaterial { preset: p.to_string(), color: [0.9, 0.9, 0.9, 1.0], nozzle: i % 2, tray: None, dedicated: false }).collect();
            printing.refresh_plates(state);
            state.settings.plate.clone()
        };
        let machine = Machine::dual_nozzle_350();
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part("a", 1, None, cube([100.0, 100.0, 0.0], 4.0))] };
        assert_eq!(with(&printing, &mut state, &["Test PLA"]), "Engineering Plate", "the printer's own default plate");
        let sliced = run_slice(0, &state.settings, Some(&cat), &plate, &machine, "default plate").expect("the default plate slices");
        assert!(!sliced.preview.layers.is_empty());
        assert_eq!(with(&printing, &mut state, &["Test PLA", "Test PETG"]), "Textured PEI Plate", "Textured PEI when the printer's default does not suit a material");
        assert_eq!(with(&printing, &mut state, &["Test HT"]), "High Temp Plate", "else the first plate every material suits");
        assert_eq!(with(&printing, &mut state, &["Test PETG", "Test HT"]), "", "no plate suits both");
        assert_eq!(resolve_setup(&state.settings, Some(&*cat), &plate, &machine).err().as_deref(), Some(NO_PLATE_FITS), "nothing slices without a plate");
        printing.action(&mut state, &PrintAction::SetPlate("Cool Plate".into()), None);
        assert_eq!(with(&printing, &mut state, &["Test PETG", "Test HT"]), "Cool Plate", "a plate picked by hand stays");
        let e = resolve_setup(&state.settings, Some(&*cat), &plate, &machine).err().unwrap();
        assert!(e.contains("no bed temperature for the Cool Plate"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unheated_filaments_suit_catalogue_plates_and_slice_setup() {
        use makepad_fab_settings::{family, import::{import_into, preset_json}, profiles::RawPreset};
        let dir = std::env::temp_dir().join(format!("fab-unheated-{}", std::process::id()));
        let imports = dir.join("imports");
        let machine = Machine::dual_nozzle_350();
        let base = defaults_setup(&defaults_settings(), &machine, 1);
        let write = |kind: &str, name: &str, values: Config| {
            let folder = imports.join(kind);
            std::fs::create_dir_all(&folder).unwrap();
            let raw = RawPreset { kind: kind.into(), name: name.into(), values, instantiation: true, ..Default::default() };
            std::fs::write(folder.join(format!("{name}.json")), preset_json(&raw)).unwrap();
        };
        let mut printer = base.machine.values.clone();
        printer.set_str("printer_model", family::DEFAULT.models[0]);
        write("machine", "Printer", printer);
        write("process", "Process", base.process.values.clone());
        let mut fil = base.filaments[0].values.clone();
        for (_, key) in PLATES {
            fil.set_str(key, "0");
            fil.set_str(&format!("{key}_initial_layer"), "0");
        }
        write("filament", "No heat setting", fil.clone());
        fil.set_str("fab_bed_unheated", "1");
        write("filament", "Unheated", fil);
        let cat = catalog_in(&[], &imports, &[]).unwrap();
        assert!(cat.entries.iter().find(|e| e.name == "No heat setting").unwrap().plates.is_empty());
        assert_eq!(cat.entries.iter().find(|e| e.name == "Unheated").unwrap().plates.len(), PLATES.len());
        let mut settings = defaults_settings();
        settings.use_installed = true;
        settings.machine = "Printer".into();
        settings.process = "Process".into();
        settings.materials = vec![JobMaterial { preset: "Unheated".into(), color: [1.0; 4], nozzle: 0, tray: None, dedicated: false }];
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part("box", 1, None, cube([100.0, 100.0, 0.0], 1.0))] };
        for (name, _) in PLATES {
            settings.plate = (*name).into();
            settings.materials[0].preset = "Unheated".into();
            let setup = resolve_setup(&settings, Some(&cat), &plate, &machine).expect("unheated filament suits every plate");
            assert!(setup.filaments[0].values.bool("fab_bed_unheated"));
            settings.materials[0].preset = "No heat setting".into();
            assert!(resolve_setup(&settings, Some(&cat), &plate, &machine).err().unwrap().contains("no bed temperature"));
        }
        // Imported printer presets go through the same family refusal at slice setup.
        std::fs::create_dir_all(dir.join("printer")).unwrap();
        let input = dir.join("printer/Imported.ini");
        settings.materials[0].preset = "Unheated".into();
        for (config, reason) in [("printer_model = X\nnozzle_diameter = 0.4\n", family::UNSUPPORTED), ("nozzle_diameter = 0.4\n", family::NO_MODEL)] {
            std::fs::write(&input, config).unwrap();
            let b = import_into(&input, &cat.store, &imports);
            assert!(b.errors.is_empty(), "{b:?}");
            settings.machine = b.presets[0].preset.name.clone();
            let updated = catalog_in(&[], &imports, &[]).unwrap();
            assert_eq!(resolve_setup(&settings, Some(&updated), &plate, &machine).err().as_deref(), Some(reason));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The end-to-end test's plate, built by the model engine: a rounded box
    /// and a cylinder, sliced with Fab defaults.
    #[test]
    fn a_modelled_plate_slices_with_fab_defaults() {
        let mut session = fab_ai::Session::new(Machine::dual_nozzle_350(), std::env::temp_dir().join("fab-print-test"), fab_model::Modelling::Exact);
        session.rebuild().unwrap();
        let tower = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\nlet tower = m.box({size: [24mm 30mm 24mm] radius: 2mm})\nobject(tower)\n";
        let post = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\nlet post = m.cylinder({radius: 10mm height: 22mm segments: 64})\nobject(post)\n";
        let q = |t: &str| fab_ai::out::quote(t);
        let args = makepad_model::json::parse(format!("{{\"request_id\":\"tower\",\"expected\":{},\"script\":\"tower.cad.splash\",\"source\":{}}}", q(&session.model.head().text()), q(tower)).as_bytes()).unwrap();
        let r = session.call("script", &args, None);
        assert!(r.ok, "{}", r.text);
        let args = makepad_model::json::parse(format!("{{\"request_id\":\"post\",\"expected\":{},\"script\":\"post.cad.splash\",\"source\":{}}}", q(&session.model.head().text()), q(post)).as_bytes()).unwrap();
        let r = session.call("script", &args, None);
        assert!(r.ok, "{}", r.text);
        let edits = "place(\"tower\", at: [140mm, 150mm])\nplace(\"post\", at: [210mm, 150mm])\n";
        let args = makepad_model::json::parse(format!("{{\"request_id\":\"place\",\"expected\":{},\"edits\":{}}}", q(&session.model.head().text()), q(edits)).as_bytes()).unwrap();
        let r = session.call("place", &args, None);
        assert!(r.ok, "{}", r.text);
        let ev = session.last.clone().unwrap();
        assert_eq!(ev.plate.parts.len(), 2);
        let plate = ev.plate.printable();
        let t0 = std::time::Instant::now();
        let total = run_slice(0, &settings(2), None, &plate, &Machine::dual_nozzle_350(), "t").map(|s| s.preview.total).unwrap();
        println!("sliced in {:.2} s, print {total:.0} s", t0.elapsed().as_secs_f64());

        assert!(total > 60.0 && total < 4.0 * 3600.0);
    }

    /// A material that asks for TPU, with no profiles installed, prints as Fab's own TPU on its
    /// nozzle: its type and temperature, every bead within its volumetric limit (the PLA beside
    /// it runs far faster), its short retraction.
    #[test]
    fn a_tpu_material_prints_as_tpu() {
        let machine = Machine::dual_nozzle_350();
        let mut s = settings(2);
        s.materials[0].preset = default_filament(None).into();
        s.materials[1].preset = default_filament(Some("TPU")).into();
        assert_eq!(s.materials[1].preset, DEFAULT_FLEX_FILAMENT);
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part("rigid", 1, Some(0), cube([120.0, 150.0, 0.0], 12.0)), part("soft", 2, Some(1), cube([200.0, 150.0, 0.0], 12.0))] };
        let job = makepad_fab_settings::machine::Job::new(resolve_setup(&s, None, &plate, &machine).unwrap().build_config());
        assert_eq!((job.fil_str("filament_type", 0), job.fil_str("filament_type", 1)), ("PLA", "TPU"));
        let limit = job.fil("filament_max_volumetric_speed", 1);
        assert!(limit > 0.0 && limit < job.fil("filament_max_volumetric_speed", 0));
        assert!(job.eff("retraction_length", 1) < job.eff("retraction_length", 0), "TPU pulls back less");
        let sliced = run_slice(0, &s, None, &plate, &machine, "tpu").unwrap();
        let records: Vec<MoveRecord> = sliced.settled.layers.records().collect();
        // The plastic a bead pushes through the nozzle per second.
        let area = job.filament_area(1);
        let rate = |m: &MoveRecord| m.e as f64 * area / (m.t_end - m.t_start).max(1e-9);
        let beads = |f: u8| records.iter().filter(move |m| m.kind == MoveKind::Extrude && m.filament == f && m.e > 0.0 && m.t_end > m.t_start);
        let soft_peak = beads(2).map(rate).fold(0.0, f64::max);
        let rigid_peak = beads(1).map(rate).fold(0.0, f64::max);
        let mut on: std::collections::BTreeMap<(u8, u8), usize> = Default::default();
        for m in records.iter().filter(|m| m.kind == MoveKind::Extrude) {
            *on.entry((m.filament, m.nozzle)).or_default() += 1;
        }
        assert!(beads(2).count() > 100 && beads(2).all(|m| m.nozzle == 1), "the TPU prints on its nozzle: (filament, nozzle) beads {on:?}");
        assert!(soft_peak <= limit * 1.05, "TPU beads within {limit} mm3/s: {soft_peak:.2}");
        assert!(rigid_peak > 2.0 * limit, "PLA is not held to TPU's limit: {rigid_peak:.2}");
        let temps = &sliced.settled.layers.nozzle_temps;
        let hot = records.iter().filter(|m| m.filament == 2 && m.kind == MoveKind::Extrude).map(|m| temps[m.temps as usize][1]).max().unwrap_or(0);
        assert_eq!(hot, job.fil("nozzle_temperature", 1).round() as i16, "the TPU nozzle at TPU's temperature");
    }

    /// A parameter that drops a colour from a part's paint: the colours map again onto the ones
    /// it now prints, and the part and each paint colour print on their colour's tool, one of
    /// the job's materials, in the app's order (a remap, then the plate the model worker hands
    /// back, which maps the same).
    #[test]
    fn a_param_that_drops_a_colour_prints_the_rest_on_their_tools() {
        let mut session = fab_ai::Session::new(Machine::dual_nozzle_350(), std::env::temp_dir().join(format!("fab-remap-test-{}", std::process::id())), fab_model::Modelling::Exact);
        session.rebuild().unwrap();
        let src = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\nlet colours = param(3, min: 2, max: 3, step: 1)\nlet gold = Material{albedo: [0.9 0.7 0.1] name: \"Gold\"}\nlet ember = Material{albedo: [0.7 0.1 0.1] name: \"Ember\"}\nlet body = m.box({size: [40mm 10mm 20mm]})\nif colours >= 3 { m.fill(m.box({size: [8mm 12mm 22mm] at: [-12mm, 0, 0]}), gold) }\nm.fill(m.box({size: [8mm 12mm 22mm] at: [12mm, 0, 0]}), ember)\nobject(body)\n";
        let q = |t: &str| fab_ai::out::quote(t);
        let call = |session: &mut fab_ai::Session, tool: &str, id: &str, rest: String| {
            let args = makepad_model::json::parse(format!("{{\"request_id\":\"{id}\",\"expected\":{},{rest}}}", q(&session.model.head().text())).as_bytes()).unwrap();
            let r = session.call(tool, &args, None);
            assert!(r.ok, "{tool}: {}", r.text);
        };
        call(&mut session, "script", "script", format!("\"script\":\"swatch.cad.splash\",\"source\":{}", q(src)));
        let colours = "color(\"Jade\", rgb: #x13704a)\ncolor(\"Gold\", rgb: #xe0ad2a)\ncolor(\"Ember\", rgb: #xb81c14, material: \"TPU\")\nplace(\"swatch\", at: [150mm, 150mm], color: \"Jade\")\n";
        call(&mut session, "place", "colours", format!("\"edits\":{}", q(colours)));
        let (mut printing, mut state) = (Printing::default(), PrintState::default());
        let mut remap = |session: &mut fab_ai::Session| {
            let ev = session.last.clone().unwrap();
            if let Some(mapped) = printing.refresh_printer(&mut state, Some(&ev)) {
                session.map_colours(mapped);
            }
            let ev = session.last.clone().unwrap();
            assert!(printing.refresh_printer(&mut state, Some(&ev)).is_none(), "the plate handed back maps as it is");
            let n = state.settings.materials.len() as u32;
            let mut on = Vec::new();
            for p in &ev.plate.parts {
                on.push(("part".to_string(), p.filament));
                for c in p.paint.iter().flat_map(|sp| sp.colors.iter()) {
                    if let Some(name) = &c.color {
                        assert_eq!(c.filament, state.colors.tool_of(name).map(|t| t.0), "{name} prints on its tool");
                        on.push((name.clone(), c.filament.unwrap_or(0)));
                    }
                }
            }
            assert!(on.iter().all(|(_, t)| (1..=n).contains(t)), "every colour on one of the job's {n} materials: {on:?}");
            on
        };
        let three = remap(&mut session);
        assert_eq!(three.len(), 3, "{three:?}");
        call(&mut session, "place", "two", format!("\"edits\":{}", q("params(\"swatch\", {colours: 2})")));
        let two = remap(&mut session);
        assert_eq!(two.len(), 2, "{two:?}");
        assert_eq!(state.settings.materials.len(), 2);
    }

    /// Blocks that meet round a TPU spine: the plate builds, its bends can't be measured, and
    /// Print refuses it. Before the measure is in a commit waits for it; after, Start print
    /// refuses at once, with the failure's text.
    #[test]
    fn print_refuses_a_bond_whose_bends_cant_be_measured() {
        let script = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\nlet spine = m.cylinder({radius: 1.5mm height: 50mm at: [25mm 2.5mm 0] rotate: [0, 0, 90°]})\nlet segs = for i in 0..3 { m.box({size: [10mm 5mm 8mm] at: [i * 8mm + 9mm 2.5mm 0]}) }\nlet back = m.bond(spine, segs)\nm.fill(spine, Material{albedo: [0.1 0.1 0.12] name: \"Spine\"})\n";
        let project = "use mod.fab.*\nscript(\"row.cad.splash\")\ncolor(\"Spine\", rgb: #x1a1a20, material: \"TPU\")\n";
        let model = fab_model::FabModel::load("row", project, [("row.cad.splash".to_string(), script.to_string())].into_iter().collect()).unwrap();
        let mut e = fab_model::eval::Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let ev = model.evaluate(&mut e, None).unwrap_or_else(|f| panic!("the plate builds: {f}")).1;
        assert!(ev.mech.first().is_some_and(|m| m.flexing()), "the spine is TPU");
        assert_eq!(bends_refusal(&ev.mech, false), None, "not measured yet: a commit waits for them");
        let why = bends_refusal(&ev.mech, true).expect("the blocks meet round the spine");
        let Some(Err(f)) = ev.mech[0].flexes() else { panic!("measured") };
        assert!(why.contains(&f.to_string()), "{why}");
        assert_eq!(bends_refusal(&ev.mech, false), Some(why), "then at once");
    }

    /// A part bigger than the printer's bed slices all the same (Assembled and the product shot
    /// need the whole plate): the bed check is a warning beside the slice, in the model's terms
    /// with the printer's name, and never stops it.
    #[test]
    fn a_part_bigger_than_the_bed_slices_with_a_warning() {
        let script = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\nobject(m.box({size: [400mm 10mm 1mm]}), name: \"Long\")\n";
        let project = "use mod.fab.*\nscript(\"long.cad.splash\")\n";
        let model = fab_model::FabModel::load("long", project, [("long.cad.splash".to_string(), script.to_string())].into_iter().collect()).unwrap();
        let mut e = fab_model::eval::Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let ev = Arc::new(model.evaluate(&mut e, None).unwrap_or_else(|f| panic!("the plate builds: {f}")).1);
        assert!(ev.reports.iter().any(|r| r.blocking()), "400 mm is wider than the 350 mm bed: {:?}", ev.reports);
        let (printing, mut state) = (Printing::default(), PrintState::default());
        assert!(printing.source(Some(&ev), Arc::from([]), None).is_ok(), "the plate slices with its part off the bed");
        let warning = printing.fit_warning(Some(&ev)).expect("the part off the bed is a warning");
        assert!(warning.contains("Long") && warning.contains("sliced anyway") && warning.contains(&format!("{}'s bed", ev.machine.name)), "{warning}");
        state.fit_warning = Some(warning.clone());
        state.status = SliceStatus::Done { seconds: 1.0 };
        assert!(fab::print::panel::slice_status(&state).0.contains(&warning), "the slice's status says so");
        let sliced = run_slice(0, &defaults_settings(), None, &ev.plate, &ev.machine, "long").expect("the part off the bed slices");
        assert!(!sliced.preview.layers.is_empty(), "the part off the bed has its layers");
        // Print stops on it until "Print anyway" is ticked (and the G-code safety check still
        // refuses moves off the printable area).
        state.preview = Some(sliced.preview.clone());
        assert!(state.report().issues.iter().any(|i| i.kind == "outside_bed" && i.severity == fab_printability::Severity::Error), "the slice's printability has the part off the bed");
        assert!(state.print_blocker().is_some_and(|why| why.starts_with("Not printable")), "Print stops on it: {:?}", state.print_blocker());
    }

    /// A material whose tray is on a dedicated path says so in the job: a change into or out of
    /// it purges nothing, while a change between the others on the nozzle still does.
    #[test]
    fn a_material_on_a_dedicated_path_changes_with_no_purge() {
        let machine = Machine::dual_nozzle_350();
        let mut s = settings(3);
        // white, red and black on the left nozzle, the black on a dedicated path
        for (m, color) in s.materials.iter_mut().zip([[0.9, 0.9, 0.9, 1.0], [0.8, 0.05, 0.05, 1.0], [0.02, 0.02, 0.02, 1.0]]) {
            m.nozzle = 0;
            m.color = color;
        }
        s.materials[2].dedicated = true;
        let plate = Plate { parts: Vec::new(), excluded: Vec::new(), settings: Vec::new() };
        let setup = resolve_setup(&s, None, &plate, &machine).unwrap();
        let job = makepad_fab_settings::machine::Job::new(setup.build_config());
        let changes = makepad_fab_settings::change::ChangeModel::new(&job);
        assert!(changes.change(Some(0), 1).purge_mm3 > 0.0, "two materials on a shared path purge");
        assert_eq!((changes.change(Some(0), 2).purge_mm3, changes.change(Some(2), 1).purge_mm3), (0.0, 0.0), "into or out of the dedicated path purges nothing");
    }

    /// One material per nozzle has no tower whatever the profile says; a swap on a nozzle keeps
    /// the profile's choice; the project's own setting decides either way.
    #[test]
    fn head_changes_alone_need_no_tower() {
        let machine = Machine::dual_nozzle_350();
        let plate = |settings: Vec<(String, String)>| Plate { parts: Vec::new(), excluded: Vec::new(), settings };
        let tower = |s: &PrintSettings, p: &Plate| resolve_setup(s, None, p, &machine).unwrap().process.values.str("enable_prime_tower").to_string();
        let mut two_heads = settings(2);
        assert_eq!(tower(&two_heads, &plate(Vec::new())), "0");
        assert_eq!(tower(&two_heads, &plate(vec![("enable_prime_tower".into(), "1".into())])), "1");
        two_heads.materials[1].nozzle = 0;
        assert_eq!(tower(&two_heads, &plate(Vec::new())), "", "a swap keeps what the profile says");
        assert_eq!(tower(&two_heads, &plate(vec![("enable_prime_tower".into(), "0".into())])), "0");
    }

    #[test]
    fn colours_round_trip() {
        assert_eq!(colour_hex([1.0, 0.215_86, 0.0, 1.0]), "#FF8000");
    }

    #[test]
    fn printability_markers_and_issue_navigation_share_layer_numbers() {
        let machine = Machine::dual_nozzle_350();
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part("fin", 1, None, cube([100.0,100.0,0.0], 4.0))] };
        let mut report = fab_printability::analyse_plate(&machine, &plate, &Default::default());
        report.issues.push(fab_printability::Issue {
            kind: "thin_wall", severity: fab_printability::Severity::Warning, object: Some("fin".into()),
            at_mm: [100.0,100.0,0.4], footprint: fab_printability::Footprint { min: [99.875, 98.0], max: [100.125, 102.0] }, layer: Some(2), layer_to: None, measure: 0.25, area_mm2: 1.0, lowest_z: 0.4, highest_z: 0.4, flags: 0,
            message: "Thin fin".into(), hint: "Thicken the fin.".into(), fix: None,
        });
        let markers = issue_markers(&report);
        assert_eq!(markers.count(), 2);
        let marker = Bead::of(markers.data());
        assert_eq!((marker.layer, marker.kind), (2.0, 3.0));
        let moves = vec![MoveRecord { kind: MoveKind::Extrude, role: Role::OuterWall, width: 0.4, height: 0.2,
            e: 1.0, p0: [100.0,100.0,0.4], p1: [104.0,100.0,0.4], layer: 2, z_layer: 0.4, t_end: 10.0, ..Default::default() }];
        let mut pv = build_preview(&moves, &Default::default(), vec![[1.0;4]], &machine, &Default::default());
        Arc::get_mut(&mut pv).unwrap().markers = markers;
        Arc::get_mut(&mut pv).unwrap().printability = Arc::new(report);
        let mut state = PrintState::default();
        state.set_preview(pv);
        assert!(fab::print::apply(&mut state, &PrintAction::SelectIssue(0)));
        assert_eq!(state.play.layer_hi, 2);
        assert_eq!(state.play.time, 10.0);
        let spot = state.issue_spot.as_ref().unwrap();
        assert_eq!(spot.instances.count(), 4);
        let frame = Bead::of(spot.instances.data());
        assert_eq!((frame.a, frame.b), ([98.875, 97.0, 0.4], [101.125, 97.0, 0.4]));
        assert!((frame.width - 0.6).abs() < 1e-3, "the frame's line width, to f16: {}", frame.width);
        assert_eq!(spot.opacity(spot.started), 1.0);
        assert_eq!(spot.opacity(spot.started + 1.0), 0.5);
        assert_eq!(spot.opacity(spot.started + 2.0), 0.0);
        let first = spot.instances.id();
        assert!(fab::print::apply(&mut state, &PrintAction::SelectIssue(0)));
        assert_ne!(state.issue_spot.as_ref().unwrap().instances.id(), first, "another press restarts the spot");
        assert_eq!(state.markers().unwrap().count(), 2);
        assert!(fab::print::apply(&mut state, &PrintAction::Markers(false)));
        assert!(state.markers().is_none());
        assert!(fab::print::apply(&mut state, &PrintAction::Markers(true)));
        assert_eq!(state.markers().unwrap().count(), 2);
    }
