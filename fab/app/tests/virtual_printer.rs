//! Open a two-colour plate without hardware, map it to two tools, slice it in Fab and print it on
//! the virtual printer: Monitor follows the job to its end and the saved job says Finished.
mod common;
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

#[test]
fn virtual_toolchanger_maps_two_colours_and_slices() {
    let mut config = TestConfig::current_package(env!("CARGO_MANIFEST_DIR"), env!("CARGO_PKG_NAME"), "virtual_toolchanger_maps_two_colours_and_slices").unwrap();
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("fab-virtual-plate-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let plate = dir.join("blocks.fab.splash");
    std::fs::write(dir.join("block.cad.splash"), format!("{}let block = m.box({{size: [4mm 1.2mm 4mm] at: [0mm 0.6mm 0mm]}})\nobject(block)\n", fab_model::program::EMPTY)).unwrap();
    std::fs::write(&plate, r#"use mod.fab.*
script("block.cad.splash")
color("White", rgb: #xf4f4f0)
color("Black", rgb: #x161616)
place("block", object: "block", at: [100mm 100mm], name: "Light block", color: "White")
place("block", object: "block", link: 1, at: [112mm 100mm], name: "Dark block", color: "Black")
"#).unwrap();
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
