    use super::*;

    /// The errors this thread filed since it last asked that say the file is in an earlier format.
    fn met() -> usize {
        filed::take().iter().filter(|l| l.contains("unknown named arg nozzle")).count()
    }

    /// A plate an earlier Fab kept, in its format (`place` took `filament:` and `nozzle:`), is on
    /// the list as one this Fab cannot read, with why, and that row is the one place it is said:
    /// neither the first start's fold-in nor the list's read of the file files script errors (a
    /// run's read of it still does). Why is read once for each version of the file, not each
    /// time the list is sent: every read evaluates the file. A new version is read again.
    #[test]
    fn an_unread_plate_is_read_once_for_each_version_of_its_file() {
        filed::listen();
        let root = std::env::temp_dir().join(format!("fab-unread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (fab, home) = (root.join("fab"), root.join("Documents").join("Fab"));
        let file = fab.join("previous").join("1793600982-vase").join("vase.fab.splash");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let old = "use mod.fab.*\n\nscript(\"vase.cad.splash\")\n\nplace(\"vase\", object: \"vase\", filament: 3, color: #x3f89da, nozzle: @right)\n";
        std::fs::write(&file, old).unwrap();
        let mut s = Session::new(Machine::dual_nozzle_350(), home.clone(), fab_model::Modelling::Exact);
        s.store = Some(fab_ai::plates::PlateStore::under(&fab, &home));
        assert!(s.recover().is_none(), "nothing was on the bed");
        let mut reads = ListReads::default();
        let card = |list: &fab::api::PlateList| list.plates.iter().find(|c| c.name == "vase").cloned().expect("the old plate is listed");
        let first = card(&plate_list(&s, &mut reads, &std::collections::HashSet::new()));
        assert_eq!(first.note, "this Fab cannot read its file");
        assert!(first.why.contains("unknown named arg nozzle"), "{}", first.why);
        assert_eq!(met(), 0, "the fold-in's and the list's reads file no script error: the row says why");
        assert!(fab_model::project::load(&file, &ScriptEnv::default()).is_err());
        assert!(met() > 0, "a run's read of the file files its errors");
        // The file changed under the same modified time: the list sent again does not read it.
        let at = std::fs::metadata(&file).and_then(|m| m.modified()).unwrap();
        std::fs::write(&file, old.replace("\n\nplace", "\n\n\nplace")).unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();
        for _ in 0..5 {
            assert_eq!(card(&plate_list(&s, &mut reads, &std::collections::HashSet::new())).why, first.why);
        }
        assert_eq!(met(), 0, "the list's reads file nothing");
        // The file in this Fab's format, a new version of it: read again, it reads now.
        let script = format!("{}let vase = m.box({{size: [10mm 10mm 10mm]}})\nobject(vase)\n", fab_model::program::EMPTY);
        std::fs::write(file.with_file_name("vase.cad.splash"), script).unwrap();
        std::fs::write(&file, "use mod.fab.*\n\nscript(\"vase.cad.splash\")\n\nplace(\"vase\")\n").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        let again = card(&plate_list(&s, &mut reads, &std::collections::HashSet::new()));
        assert!(again.why.contains("reads now"), "{}", again.why);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A plate whose working copy had a file changed outside Fab says so on its row, naming the
    /// file; one whose working copy did not read back says it is kept aside, where and why.
    #[test]
    fn a_plate_row_says_what_changed_outside_fab_and_what_is_kept_aside() {
        let root = std::env::temp_dir().join(format!("fab-kept-row-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (fab, home) = (root.join("fab"), root.join("Documents").join("Fab"));
        let session = || {
            let mut s = Session::new(Machine::dual_nozzle_350(), home.clone(), fab_model::Modelling::Exact);
            s.store = Some(fab_ai::plates::PlateStore::under(&fab, &home));
            s
        };
        let source = format!("{}let block = m.box({{size: [10mm 10mm 10mm]}})\nobject(block)\n", fab_model::program::EMPTY);
        let mut s = session();
        let mut plate = |name: &str| {
            s.replace_model(fab_model::FabModel::with_script(name, &format!("{name}.cad.splash"), &source), None).unwrap();
            s.autosave().unwrap();
            s.plate.clone().unwrap()
        };
        let (a, b) = (plate("a"), plate("b"));
        drop(s);
        let store = fab_ai::plates::PlateStore::under(&fab, &home);
        let script = |id: &str, name: &str| {
            let scripts = store.dir(id).join("scripts");
            let map = std::fs::read_to_string(scripts.join("map")).unwrap();
            let hash = map.lines().find_map(|l| l.strip_suffix(&format!("\tscripts/{name}.cad.splash"))).unwrap().to_string();
            scripts.join(format!("{hash}.cad.splash"))
        };
        std::fs::write(script(&a, "a"), source.replace("10mm 10mm 10mm", "12mm 10mm 10mm")).unwrap();
        std::fs::write(script(&b, "b"), [0xff, 0xfe]).unwrap();
        let mut s = session();
        s.switch(&a).unwrap();
        s.switch(&b).unwrap();
        let list = plate_list(&s, &mut ListReads::default(), &std::collections::HashSet::new());
        let card = |id: &str| list.plates.iter().find(|c| c.id == id).cloned().expect("listed");
        let (changed, kept) = (card(&a), card(&b));
        assert_eq!(changed.note, "changed outside Fab");
        assert!(changed.why.contains("scripts/a.cad.splash was changed outside Fab"), "{}", changed.why);
        assert_eq!(kept.note, "files kept aside");
        assert!(kept.why.contains("did not read back") && kept.why.contains(&format!("kept in {}", store.dir(&b).join("kept-aside").display())), "{}", kept.why);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn in_flight_plate_keeps_cached_file_picture_when_working_picture_appears() {
        const A: &[u8] = b"A";
        const B: &[u8] = b"B";
        let root = std::env::temp_dir().join(format!("fab-in-flight-picture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (fab, home) = (root.join("fab"), root.join("Documents").join("Fab"));
        let mut s = Session::new(Machine::dual_nozzle_350(), home.clone(), fab_model::Modelling::Exact);
        s.store = Some(fab_ai::plates::PlateStore::under(&fab, &home));
        let source = format!("{}let block = m.box({{size: [10mm 10mm 10mm]}})\nobject(block)\n", fab_model::program::EMPTY);
        s.replace_model(fab_model::FabModel::with_script("block", "block.cad.splash", &source), None).unwrap();
        let file = s.save(None).unwrap();
        let id = s.plate.clone().unwrap();
        let working = s.store.as_ref().unwrap().picture(&id);
        assert!(!working.exists(), "the saved plate starts without a working picture");
        std::fs::write(fab_model::project::thumbnail_path(&file), A).unwrap();

        let mut painting = std::collections::HashSet::new();
        let mut reads = ListReads::default();
        let mut picture = |painting: &std::collections::HashSet<String>| {
            plate_list(&s, &mut reads, painting).plates.into_iter()
                .find(|card| card.id == id).expect("the saved plate is listed").picture
        };
        assert_eq!(picture(&painting).as_deref(), Some(A), "the first list reads the file picture");
        painting.insert(id.clone());
        std::fs::write(&working, B).unwrap();
        assert_eq!(picture(&painting).as_deref(), Some(A), "the file picture stays visible during painting");
        painting.remove(&id);
        assert_eq!(picture(&painting).as_deref(), Some(B), "the finished paint publishes the working picture");

        std::fs::remove_file(&working).unwrap();
        assert_eq!(picture(&painting).as_deref(), Some(A), "the file picture returns after the working picture is deleted");
        painting.insert(id.clone());
        assert_eq!(picture(&painting).as_deref(), Some(A), "the next paint keeps the file picture");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The plate a fresh Fab builds when nothing was on the bed (the empty model) files no script
    /// error. Every demo, the plate Fab opens with among them, is heard as it builds
    /// (`demo_part.rs`, `builds_and_slices`).
    #[test]
    fn the_empty_plate_builds_with_no_script_error() {
        filed::listen();
        // the hook hears this thread: a project of an earlier format files its error
        let old = "use mod.fab.*\n\nplace(\"vase\", object: \"vase\", filament: 3)\n";
        assert!(fab_model::FabModel::load("old", old, Default::default()).is_err());
        let heard = filed::take();
        assert!(heard.iter().any(|l| l.contains("unknown named arg filament")), "the hook hears this thread's script errors: {heard:?}");
        Session::new(Machine::dual_nozzle_350(), std::env::temp_dir(), fab_model::Modelling::Exact).rebuild().expect("the empty plate builds");
        let heard = filed::take();
        assert!(heard.is_empty(), "the empty plate: {heard:?}");
    }
