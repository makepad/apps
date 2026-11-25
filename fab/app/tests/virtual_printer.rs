//! Open a two-colour plate without hardware, map it to two tools, slice it in Fab and print it on
//! the virtual printer: Monitor follows the job to its end and the saved job says Finished.
mod common;
#[path = "common/simulated_profiles.rs"]
mod simulated_profiles;
#[path = "common/workspace_row.rs"]
mod workspace_row;

use makepad_strict_json::Value;
use makepad_test::{run_with_config, Role, Selector, TestApp, TestConfig};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Read the same mapping that the printer panel's colour list shows.
fn printer(app: &TestApp) -> Value {
    let lines = app.call_tool(Duration::from_secs(30), "fab.printer", "{}");
    let reply = lines.iter().filter_map(|l| makepad_strict_json::parse_depth(l.as_bytes(), 64).ok())
        .find_map(|r| r.get("Result").cloned()).unwrap_or_else(|| panic!("fab.printer: {lines:?}"));
    let result = reply.as_arr().and_then(|a| a.first()).unwrap_or(&reply);
    makepad_strict_json::parse_depth(result.get("text").and_then(Value::as_str).unwrap().as_bytes(), 64).unwrap()
}

fn two_colour_plate(dir: &std::path::Path, center: usize) -> std::path::PathBuf {
    let plate = dir.join("blocks.fab.splash");
    std::fs::write(dir.join("block.cad.splash"), format!("{}let block = m.box({{size: [4mm 1.2mm 4mm] at: [0mm 0.6mm 0mm]}})\nobject(block)\n", fab_model::program::EMPTY)).unwrap();
    std::fs::write(&plate, format!(r#"use mod.fab.*
script("block.cad.splash")
color("White", rgb: #xf4f4f0)
color("Black", rgb: #x161616)
place("block", object: "block", at: [{center}mm {center}mm], name: "Light block", color: "White")
place("block", object: "block", link: 1, at: [{}mm {center}mm], name: "Dark block", color: "Black")
"#, center + 12)).unwrap();
    plate
}

#[test]
fn virtual_toolchanger_maps_two_colours_and_slices() {
    let mut config = TestConfig::current_package(env!("CARGO_MANIFEST_DIR"), env!("CARGO_PKG_NAME"), "virtual_toolchanger_maps_two_colours_and_slices").unwrap();
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("fab-virtual-plate-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let plate = two_colour_plate(&dir, 100);
    config.app_args = vec!["--open".into(), plate.display().to_string()];
    config.env.insert("FAB_PRINTER_VIRTUAL".into(), "four-tools".into());
    config.env.insert("MAKEPAD_TEST_HOME".into(), dir.display().to_string());
    let result = run_with_config(config, |app| {
        workspace_row::press(&app, "Monitor");
        app.locator(Selector::id("name").name("Four-tool toolchanger")).wait_visible();
        app.locator(Selector::all().name("Ready")).wait_visible();
        app.wait_until(|| {
            let p = printer(&app);
            let rows = p.get("colours").and_then(Value::as_arr).unwrap();
            let loaded = ["White", "Black"].iter().all(|name| rows.iter().any(|r|
                r.get("name").and_then(Value::as_str) == Some(*name) && r.get("used").and_then(Value::as_bool) == Some(true)));
            (!loaded).then(|| format!("waiting for both blocks on the plate: {rows:?}"))
        });
        app.locator(Selector::id("print")).click();
        app.wait_until(|| {
            let status = common::slice_state(&app);
            assert_ne!(status, "Failed", "virtual toolchanger slice");
            (status != "Sliced").then(|| format!("waiting for the two-colour slice: {status}"))
        });
        let p = printer(&app);
        assert_eq!(p.get("status").and_then(Value::as_str), Some("Connected"));
        let rows = p.get("colours").and_then(Value::as_arr).expect("printer colour list");
        for (name, tool, tray) in [("White", "tool_1", "A1"), ("Black", "tool_2", "B1")] {
            let row = rows.iter().find(|r| r.get("name").and_then(Value::as_str) == Some(name)).unwrap();
            assert_eq!(row.get("nozzle").and_then(Value::as_str), Some(tool), "{row:?}");
            assert_eq!(row.get("tray").and_then(Value::as_str), Some(tray), "{row:?}");
        }
        // Print it. The card of a virtual printer offers the speeds: To the end runs the job
        // through all its stages at once.
        app.locator(Selector::role(Role::Button).name("Start print")).press();
        workspace_row::press(&app, "Monitor");
        app.locator(Selector::all().name("A virtual printer: this print is simulated. Speed")).wait_visible();
        app.locator(Selector::all().name("Speed to the end")).click();
        let jobs_dir = dir.join(".makepad/fab/jobs");
        app.wait_until(|| {
            // Print writes a job's folder before it is whole: read it once job.txt is there.
            let done = std::fs::read_dir(&jobs_dir).into_iter().flatten().flatten()
                .any(|e| !e.file_name().to_string_lossy().starts_with('.') && e.path().join("job.txt").is_file());
            if !done { return Some("waiting for Print to commit the job".to_string()); }
            let jobs = fab::print::jobs::read_all(&jobs_dir);
            let state = jobs.first().map(|(_, saved)| saved.state.clone());
            (state != Some(fab::print::jobs::JobState::Finished)).then(|| format!("waiting for the saved job to read Finished: {:?}", state.map(|s| s.label())))
        });
    });
    std::fs::remove_dir_all(dir).unwrap();
    result.unwrap();
}

/// The two loaded spools are the reverse of the twin's default stock. Every other slot
/// explicitly reports empty, including the two external spools.
const TWO_SPOOLS: &str = r#"{"print":{"command":"push_status","msg":0,"gcode_state":"IDLE","sdcard":true,"device":{"nozzle":{"info":[{"id":0,"type":"HS01","diameter":0.4},{"id":1,"type":"HS01","diameter":0.4}]}},"ams":{"tray_exist_bits":"11","ams":[{"id":0,"info":"1003","tray":[{"id":0,"tray_type":"PLA","tray_color":"F4F4F0FF"},{"id":1},{"id":2},{"id":3}]},{"id":1,"info":"1103","tray":[{"id":0,"tray_type":"PLA","tray_color":"161616FF"},{"id":1},{"id":2},{"id":3}]}]},"vir_slot":[{"id":254,"tray_type":""},{"id":255,"tray_type":""}]}}"#;

fn entries(app: &TestApp) -> Value {
    app.command(Duration::from_secs(30), &["printer-entry-counts"], &[]).into_iter()
        .find_map(|s| makepad_strict_json::parse(s.as_bytes()).ok().filter(|v| v.get("counts").is_some()))
        .expect("the simulator test reads the app process's entry counters")
}

fn print_two_spools(app: &TestApp) {
    app.wait_until(|| {
        let p = printer(app);
        let mapped = p.get("colours").and_then(Value::as_arr).is_some_and(|rows| {
            [("White", "A1"), ("Black", "B1")].iter().all(|(name, tray)| rows.iter().any(|r|
                r.get("used").and_then(Value::as_bool) == Some(true)
                && r.get("name").and_then(Value::as_str) == Some(*name)
                && r.get("tray").and_then(Value::as_str) == Some(*tray)))
        });
        (!mapped).then(|| format!("waiting for the two loaded spools: {:?}", p.get("colours")))
    });
    app.locator(Selector::id("print")).click();
    app.wait_until(|| {
        let status = common::slice_state(app);
        assert_ne!(status, "Failed", "the two-colour fixture must slice");
        (status != "Sliced").then(|| format!("waiting for slice: {status}"))
    });
    app.locator(Selector::role(Role::Button).name("Start print")).wait_visible().press();
}

#[test]
fn a_filament_twin_sends_the_same_package_without_entering_a_real_link() {
    use fab::print::jobs::{self, JobState};
    let name = "a_filament_twin_sends_the_same_package_without_entering_a_real_link";
    let mut config = TestConfig::current_package(env!("CARGO_MANIFEST_DIR"), env!("CARGO_PKG_NAME"), name).unwrap();
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("fab-twin-{}-{nonce}", std::process::id()));
    simulated_profiles::install(&dir);
    let plate = two_colour_plate(&dir, 40);
    let sim = dir.join("reports.jsonl");
    std::fs::write(&sim, format!("@capture-upload\n@upload 0\n@read-wait 5\n{TWO_SPOOLS}\n")).unwrap();
    config.app_args = vec!["--open".into(), plate.display().to_string()];
    config.env.insert("MAKEPAD_TEST_HOME".into(), dir.display().to_string());
    config.env.insert("FAB_PRINTER_SIM".into(), sim.display().to_string());
    config.env.insert("FAB_PRINTER_SIM_MODEL".into(), simulated_profiles::model());
    let result = run_with_config(config, |app| {
        workspace_row::press(&app, "Monitor");
        print_two_spools(&app);
        app.wait_until(|| (!fab_printer_link::sim::started_path(&sim).is_file()).then(|| "waiting for the simulated printer to receive the start command".to_string()));
        let sent = std::fs::read(sim.with_extension("uploaded")).expect("the bytes handed to simulated storage");
        let dir_jobs = dir.join(".makepad/fab/jobs");
        let (real, _) = jobs::read_all(&dir_jobs).pop().expect("committed simulated real job");
        assert!(!real.virtual_printer);
        assert!(sent.starts_with(b"PK"));
        let before = entries(&app);
        assert!(before.get("mqtt").and_then(Value::as_u64).unwrap() > 0, "real interval reached MQTT CONNECT");

        app.locator(Selector::id("picker")).wait_visible().press();
        app.locator(Selector::role(Role::MenuItem).name("Virtual twin of…")).wait_visible().press();
        app.locator(Selector::role(Role::MenuItem).name(simulated_profiles::MACHINE)).wait_visible().press();
        let quiet = || {
            let after = entries(&app);
            assert_eq!(after.get("start"), before.get("start"), "the twin entered PrinterLink::start");
            assert_eq!(after, before, "the twin entered a transport or credential boundary");
        };
        let title = format!("{} (virtual)", simulated_profiles::MACHINE);
        app.wait_until(|| {
            quiet();
            (printer(&app).get("name").and_then(Value::as_str) != Some(title.as_str())).then(|| "waiting for the twin report".to_string())
        });
        app.locator(Selector::id("name").name(&title)).wait_visible();
        let snapshot = printer(&app);
        assert_eq!(snapshot.get("name").and_then(Value::as_str), Some(title.as_str()));
        assert_eq!(snapshot.get("model").and_then(Value::as_str), Some(simulated_profiles::model().as_str()));
        print_two_spools(&app);
        app.locator(Selector::all().name("Speed to the end")).wait_visible().click();
        app.wait_until(|| {
            if std::fs::read_dir(&dir_jobs).unwrap().flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.') && e.path().join("job.txt").is_file()).count() != 2 {
                return Some("waiting for the twin to commit its own job".to_string());
            }
            let (meta, saved) = jobs::read_all(&dir_jobs).into_iter().find(|(j, _)| j.virtual_printer).expect("a virtual job on disk");
            assert_eq!(meta.machine_preset, simulated_profiles::MACHINE);
            assert_eq!(meta.printer_model, real.printer_model);
            assert!(meta.printer.as_deref().is_some_and(|p| p.starts_with("virtual:")));
            assert_eq!((&meta.trays, meta.flow_calibration, meta.timelapse), (&real.trays, real.flow_calibration, real.timelapse));
            assert!(!matches!(saved.state, JobState::Failed(_)), "twin job: {:?}", saved.state);
            if saved.state != JobState::Finished { return Some(format!("waiting for Finished: {:?}", saved.state)); }
            let virtual_bytes = jobs::read_package(&dir_jobs, &meta.id).unwrap();
            assert!(virtual_bytes == sent, "complete twin package differs from the simulated upload at byte {:?} ({} and {} bytes)",
                virtual_bytes.iter().zip(&sent).position(|(a, b)| a != b), virtual_bytes.len(), sent.len());
            None
        });
        quiet();
        let records = makepad_fab_settings::virtual_printer::load_from(&dir.join(".makepad/fab/virtual_printers.txt")).unwrap();
        let twin = records.printers.iter().find(|p| p.title == title).expect("the twin is saved");
        assert_eq!(records.picked, Some(format!("virtual:{}", twin.name)));
        assert_eq!(twin.machine_preset_name(), simulated_profiles::MACHINE);
    });
    std::fs::remove_dir_all(dir).unwrap();
    result.unwrap();
}
