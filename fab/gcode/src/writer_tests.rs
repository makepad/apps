    use super::*;
    use makepad_fab_settings::config::Config;
    use makepad_fab_toolpath::{Island, ObjectEmbed, ObjectInfo, ObjectLayer};

    fn change_job(heads: usize, order: &[usize], tower: bool) -> (Config, Toolpaths) {
        let mut cfg = Config::new();
        for (k, v) in [
            ("machine_start_gcode", "G90\nM83\nT0\n"), ("machine_end_gcode", "; done\n"),
            ("change_filament_gcode", "; change\nT[next_extruder]\n"), ("layer_change_gcode", "; after layer\n"),
            ("filament_diameter", "1.75"), ("initial_layer_flow_ratio", "1"), ("layer_height", "0.2"),
            ("travel_speed", "100"), ("travel_speed_z", "10"), ("retraction_length", "1"),
            ("retract_length_toolchange", "10"), ("retract_restart_extra_toolchange", "0.5"),
            ("retraction_speed", "30"), ("deretraction_speed", "20"), ("retraction_minimum_travel", "1"),
            ("default_acceleration", "6000"), ("outer_wall_acceleration", "5000"), ("inner_wall_acceleration", "4000"),
            ("initial_layer_acceleration", "1000"), ("travel_acceleration", "7000"), ("bridge_acceleration", "50%"),
            ("initial_layer_speed", "20"), ("filament_prime_volume", "2"), ("prime_tower_width", "20"),
            ("printable_area", "0x0,200x0,200x200,0x200"), ("curr_bed_type", "Textured PEI Plate"),
            ("nozzle_temperature_initial_layer", "210"), ("nozzle_temperature", "205"),
        ] { cfg.set_str(k, v); }
        cfg.set_vec("nozzle_diameter", vec!["0.4".into(); heads]);
        cfg.set_vec("filament_map", (1..=heads).map(|e| e.to_string()).collect());
        cfg.set_str("enable_prime_tower", if tower { "1" } else { "0" });
        let wall = |role| ExtrusionPath {
            role, pts: vec![Pt::from_mm(50.0, 50.0), Pt::from_mm(60.0, 50.0)],
            width: 0.4, height: 0.2, area: 0.08, speed: 10.0, ..Default::default()
        };
        let tp = Toolpaths {
            objects: vec![ObjectInfo { name: "part".into(), filament: 0, min: [50.0, 50.0, 0.0], max: [60.0, 50.0, order.len() as f64 * 0.2], overrides: Vec::new(), embeds: Vec::new() }],
            layers: order.iter().enumerate().map(|(li, &filament)| Layer {
                index: li, print_z: (li + 1) as f64 * 0.2, height: 0.2,
                objects: vec![ObjectLayer { filament, islands: vec![std::sync::Arc::new(Island { walls: vec![wall(Role::OuterWall)], fills: Vec::new() })], ..Default::default() }],
                ..Default::default()
            }).collect(),
            ..Default::default()
        };
        (cfg, tp)
    }

    #[test]
    fn toolchange_without_tree_keys_keeps_its_text() {
        for tower in [false, true] {
            let (cfg, tp) = change_job(2, &[0, 1, 0, 1], tower);
            let out = write(&tp, &Job::new(cfg), "test", &|| false);
            assert!(out.warnings.is_empty(), "{:?}", out.warnings);
            // Complete output captured before these changes, with no hop to isolate the gates
            // from the universal layer-lift fix. Includes every command, comment and newline.
            let expected = if tower { (7557, 0x49c9fe32e6e1abdau64) } else { (3037, 0xca3fa542f5767573u64) };
            let hash = out.text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
            assert_eq!((out.text.len(), hash), expected, "the absent-key output stays byte-identical, tower={tower}");
        }
    }

    #[test]
    fn layer_start_lifts_clear_the_new_layer_and_keep_their_shape() {
        // With the other slicer's trees a layer start lifts to the new layer's Z + z_hop (0.8);
        // the default family lifts above the layer just printed (0.6), as its reference does.
        for tree in [false, true] {
            for shape in ["Normal Lift", "Spiral Lift", "Slope Lift"] {
                for moving_template in [false, true] {
                    let (mut cfg, tp) = change_job(1, &[0, 0], false);
                    cfg.set_str("z_hop", "0.4");
                    cfg.set_str("z_hop_types", shape);
                    if tree { cfg.set_str("fab_layer_start_lift_above_new_layer", "1"); }
                    if moving_template { cfg.set_str("layer_change_gcode", "G1 X1 Y1\n"); }
                    let out = write(&tp, &Job::new(cfg), "test", &|| false);
                    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
                    let layer = out.text.split("; CHANGE_LAYER\n").nth(2).unwrap();
                    let travel = layer.split("; OBJECT_ID: 100\n").nth(1).unwrap().split("G1 F600\n").next().unwrap();
                    let moves: Vec<_> = travel.lines().filter(|l| l.starts_with("G1") || l.starts_with("G3")).collect();
                    let down = moves.iter().position(|l| *l == "G1 Z.4").expect("restore the new layer's Z");
                    let target = if tree || moving_template { 0.8 } else { 0.6 };
                    let z = |l: &str| l.split_whitespace().find_map(|w| w.strip_prefix('Z').and_then(|z| z.parse::<f64>().ok()));
                    let high = moves[..down].iter().position(|l| z(l).is_some_and(|z| z >= target - 1e-9)).expect("lift to the target");
                    assert!(moves[..down].iter().all(|l| z(l).is_none_or(|z| z <= target + 1e-9 || moving_template)), "no higher than the target: {moves:?}");
                    let word = |l: &str, k: char| l.split_whitespace().find_map(|w| w.strip_prefix(k).and_then(|v| v.parse::<f64>().ok())).unwrap();
                    if moving_template {
                        assert!(moves[high].starts_with("G1 Z"), "unknown position rises vertically: {moves:?}");
                        assert!(!moves.iter().any(|l| l.starts_with("G3")), "never arc from unknown XY");
                        assert!(moves[high + 1..down].iter().any(|l| l.starts_with("G1 X")), "XY follows the lift");
                    } else if shape == "Spiral Lift" {
                        assert!(moves[high].starts_with("G3 Z"), "spiral ends at the target: {moves:?}");
                        // The radius follows z_hop alone: 0.4 / (2 pi atan(3 deg)).
                        let r = word(moves[high], 'I').hypot(word(moves[high], 'J'));
                        assert!((r - 0.4 / (std::f64::consts::TAU * 3.0f64.to_radians().atan())).abs() < 2e-3, "spiral radius {r}");
                    } else if shape == "Normal Lift" {
                        assert!(moves[high].starts_with("G1 Z"), "straight lift: {moves:?}");
                        assert!(moves[high + 1..down].iter().any(|l| l.starts_with("G1 X")), "XY follows the lift");
                    } else {
                        assert!(moves[high].starts_with("G1 X"), "sloped lift: {moves:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn toolchanges_guard_the_sequence_and_restore_only_parked_heads() {
        for tower in [false, true] {
            for overrides in [false, true] {
                let (mut cfg, tp) = change_job(2, &[0, 1, 0, 1], tower);
                cfg.set_str("fab_toolchange_speed_guard", "1");
                cfg.set_str("fab_toolchange_prime_parked_only", "1");
                cfg.set_str("change_filament_gcode", "; change\n; held {new_extruder_retracted_length}\nT[next_extruder]\n");
                if overrides {
                    cfg.set_vec("filament_retract_length_toolchange", vec!["7".into(), "8".into()]);
                    cfg.set_str("deretraction_speed", "0");
                    cfg.set_str("retract_when_changing_layer", "1");
                }
                let out = write(&tp, &Job::new(cfg), "test", &|| false);
                assert!(out.warnings.is_empty(), "{:?}", out.warnings);
                let body = out.text.split("; EXECUTABLE_BLOCK_START\n").nth(1).unwrap();
                assert_eq!(body.matches("M220 B\nM220 S100\n").count(), 3, "one guard per change");
                assert_eq!(body.matches("M220 R\n").count(), 3, "one restore per change");
                let feed = if overrides { 1800 } else { 1200 };
                for (i, layer) in body.split("; CHANGE_LAYER\n").skip(2).enumerate() {
                    let guard = layer.find("M220 B\nM220 S100\n").unwrap();
                    let change = layer.find("; change\n").unwrap();
                    assert!(guard < change, "guard precedes the change template");
                    assert!(!layer[..guard].contains("G1 E-"), "guard precedes every outgoing retraction");
                    let before = &layer[guard..change];
                    assert!(before.contains("G1 E-"), "outgoing park retraction is guarded");
                    assert!(!layer[..guard].contains("; WIPE_TOWER_START"), "guard precedes the move off the object");
                    let after = &layer[change..];
                    let prime_end = if tower { after.find("G4 S0\n").unwrap() } else { after.find("M220 R\n").unwrap() };
                    let prime = &after[..prime_end];
                    let pushes: Vec<_> = prime.lines().filter(|l| l.starts_with("G1 E") && !l.starts_with("G1 E-")).collect();
                    if i == 0 {
                        assert!(pushes.is_empty(), "a head's first use has no push-back: {prime}");
                        assert!(prime.contains("; held 0\n"), "the start sequence does not count as a park");
                    } else {
                        let amount = if overrides { if i == 1 { "7.5" } else { "8.5" } } else { "10.5" };
                        assert_eq!(pushes, [format!("G1 E{amount} F{feed}")], "restore that head's park, with restart extra");
                        let held = if overrides { if i == 1 { "7" } else { "8" } } else { "10" };
                        assert!(prime.contains(&format!("; held {held}\n")), "template retraction length excludes restart extra");
                    }
                    let restore = after.find("M220 R\n").unwrap();
                    if tower {
                        let purge = after.find("; CP_TOOLCHANGE_WIPE").unwrap();
                        assert!(purge < restore, "restore follows the purge");
                        let last = after[..restore].lines().rev().find(|l| !l.starts_with("M73 ")).unwrap();
                        assert!(last.starts_with("G1 X") && last.contains(" E"), "restore immediately follows the last purge row: {last}");
                        assert!(after[restore..].starts_with("M220 R\n; WIPE_TOWER_END\n"));
                    } else {
                        assert!(after[..restore].contains(&format!("G1 Z{}\n", fmt::xyz((i + 2) as f64 * 0.2))), "Z restores before speed");
                        assert!(!after[..restore].lines().any(|l| l.starts_with("G1 X") && l.contains(" E")), "speed restores before the first extrusion");
                    }
                }
            }
        }
    }

    #[test]
    fn overhang_wall_acceleration_is_gated_and_keeps_first_layer_and_other_walls() {
        for enabled in [false, true] {
            for object_override in [false, true] {
                let (mut cfg, mut tp) = change_job(1, &[0, 0], false);
                if enabled { cfg.set_str("fab_overhang_wall_bridge_acceleration", "1"); }
                cfg.set_str("enable_overhang_bridge_fan", "1");
                cfg.set_str("overhang_fan_threshold", "0%");
                cfg.set_str("overhang_fan_speed", "100");
                if object_override { tp.objects[0].overrides.push(("outer_wall_acceleration".into(), "5000".into())); }
                for layer in &mut tp.layers {
                    let walls = &mut std::sync::Arc::make_mut(&mut layer.objects[0].islands[0]).walls;
                    let base = walls[0].clone();
                    for (i, role) in [Role::OverhangWall, Role::InnerWall, Role::Bridge, Role::InternalBridge].into_iter().enumerate() {
                        let mut path = base.clone();
                        path.role = role;
                        path.overhang = 5.0;
                        path.pts = vec![Pt::from_mm(50.0, 51.0 + i as f64), Pt::from_mm(60.0, 51.0 + i as f64)];
                        walls.push(path);
                    }
                }
                let out = write(&tp, &Job::new(cfg), "test", &|| false);
                assert!(out.warnings.is_empty(), "{:?}", out.warnings);
                for layer in 0..2 {
                    for role in [Role::OuterWall, Role::OverhangWall, Role::InnerWall, Role::Bridge, Role::InternalBridge] {
                        let moves: Vec<_> = out.timeline.moves().filter(|m| m.layer == layer && m.role == role && m.kind == crate::record::MoveKind::Extrude).collect();
                        assert!(!moves.is_empty(), "{role:?} prints on layer {layer}");
                        let expected = if layer == 0 { 1000.0 } else { match role {
                            Role::Bridge | Role::InternalBridge => 2500.0,
                            Role::OverhangWall if enabled => 2500.0,
                            Role::InnerWall => 4000.0,
                            _ => 5000.0,
                        } };
                        assert!(moves.iter().all(|m| m.accel == expected), "{role:?}, layer {layer}, enabled {enabled}, object override {object_override}: {expected}");
                    }
                }
            }
        }
    }

    #[test]
    fn by_object_changes_guard_the_outgoing_retraction() {
        let (mut cfg, mut tp) = change_job(2, &[0, 0], false);
        cfg.set_str("print_sequence", "by object");
        cfg.set_str("fab_toolchange_speed_guard", "1");
        let mut other = tp.objects[0].clone();
        other.name = "other".into();
        other.filament = 1;
        other.min = [130.0, 130.0, 0.0];
        other.max = [140.0, 130.0, 0.4];
        tp.objects.push(other);
        for layer in &mut tp.layers {
            let mut ol = layer.objects[0].clone();
            ol.object = 1;
            ol.filament = 1;
            for wall in &mut std::sync::Arc::make_mut(&mut ol.islands[0]).walls { wall.pts = vec![Pt::from_mm(130.0, 130.0), Pt::from_mm(140.0, 130.0)]; }
            layer.objects.push(ol);
        }
        let out = write(&tp, &Job::new(cfg), "test", &|| false);
        let body = out.text.split("; EXECUTABLE_BLOCK_START\n").nth(1).unwrap();
        let guard = body.find("M220 B\nM220 S100\n").expect("the change between the objects is guarded");
        let before = &body[..guard];
        let lines: Vec<_> = before.lines().collect();
        let last = lines.iter().rposition(|l| l.starts_with("G1 X") && l.contains(" E") && !l.contains(" E-")).expect("the first object's last extrusion");
        let tail = &lines[last + 1..];
        assert!(!tail.iter().any(|l| l.contains(" E-") || l.starts_with("G1 E-")), "the guard precedes the outgoing retraction: {tail:?}");
        assert!(body[guard..].contains("M220 R\n"), "and is restored");
    }

    #[test]
    fn second_family_routines_in_sequences_leave_the_position_unknown() {
        for (line, moves) in [
            ("", false), ("; note", false), ("G92 E0", false), ("g4 p100", false), ("M106 S0 ; fan", false), ("G90", false),
            ("PHOTO_FRAME", true), ("set_layer_info CURRENT=2", true), ("G28", true), ("G1 X1", true), ("G92 X0", true), ("M620 S1", true), ("T1", true),
            ("M600", true), ("M220 B", false), ("M104 S0 T1", false), ("m83", false),
            ("SET_PRESSURE_ADVANCE ADVANCE=0.02", false), ("set_velocity_limit accel=1000", false), ("EXCLUDE_OBJECT_END NAME=a", false),
        ] {
            assert_eq!(named_line_moves(line), moves, "{line:?}");
        }
        // The layer change's retraction and wipe come before a routine that may move the head,
        // and the travel then rises before it moves. The default family keeps its order.
        for named in [false, true] {
            let (mut cfg, tp) = change_job(1, &[0, 0], false);
            cfg.set_str("before_layer_change_gcode", "; before\nG92 E0\nPHOTO_FRAME\n");
            cfg.set_str("retract_when_changing_layer", "1");
            cfg.set_str("wipe", "1");
            cfg.set_str("wipe_distance", "2");
            cfg.set_str("z_hop", "0.4");
            cfg.set_str("z_hop_types", "Normal Lift");
            if named {
                cfg.set_str("printer_model", family::FAMILIES[1].models[0]);
                cfg.set_str("gcode_flavor", "klipper");
            }
            let out = write(&tp, &Job::new(cfg), "test", &|| false);
            let layer = out.text.split("; CHANGE_LAYER\n").nth(2).unwrap();
            let first = layer.lines().position(|l| l.starts_with("G1 X") && l.contains(" E") && !l.contains(" E-")).unwrap();
            let lines: Vec<_> = layer.lines().collect();
            let photo_line = lines.iter().position(|l| *l == "PHOTO_FRAME").unwrap();
            let retract = lines.iter().position(|l| l.starts_with("G1 E-")).expect("the layer change retracts");
            let wipe = lines.iter().position(|l| l.starts_with("G1 X") && l.contains(" E-")).expect("and wipes");
            if named {
                assert!(retract < photo_line && wipe < photo_line, "retract and wipe first: {layer}");
                let after = &lines[photo_line + 1..first];
                let rise = after.iter().position(|l| l.starts_with("G1 Z")).expect("the travel rises");
                let xy = after.iter().position(|l| l.starts_with("G1 X")).expect("then moves");
                assert!(rise < xy, "Z before XY after the routine: {after:?}");
                assert!(!after.iter().any(|l| l.contains(" E-")), "no wipe from an unknown position: {after:?}");
                assert!(!after.iter().any(|l| l.starts_with("G3") || l.starts_with("G2")), "no arc from an unknown position");
            } else {
                assert!(retract > photo_line && wipe > photo_line, "the default family's order: {layer}");
            }
        }
        // A sequence that leaves relative moves is followed by the writer's absolute mode, and the
        // default family's output gains nothing.
        for named in [false, true] {
            let (mut cfg, tp) = change_job(1, &[0, 0], false);
            cfg.set_str("before_layer_change_gcode", "PHOTO_FRAME\nG91\nM82\n");
            for (k, v) in [("retract_when_changing_layer", "1"), ("z_hop", "0.4"), ("z_hop_types", "Normal Lift")] { cfg.set_str(k, v); }
            if named {
                cfg.set_str("printer_model", family::FAMILIES[1].models[0]);
                cfg.set_str("gcode_flavor", "klipper");
            }
            let out = write(&tp, &Job::new(cfg), "test", &|| false);
            let layer = out.text.split("; CHANGE_LAYER\n").nth(2).unwrap();
            let after = layer.split("M82\n").nth(1).unwrap();
            if named {
                assert!(after.starts_with("G90\nM83\n"), "modes restored at once: {after}");
            } else {
                assert!(!after.starts_with("G90"), "the default family adds nothing: {after}");
            }
        }
        // After a routine in the after-layer sequence or a photo, nothing retraces the last path
        // or arcs before the head is placed again, a tool change included.
        for key in ["layer_change_gcode", "time_lapse_gcode"] {
            let (mut cfg, tp) = change_job(2, &[0, 1], false);
            cfg.set_str(key, "PHOTO_FRAME\n");
            for (k, v) in [("retract_when_changing_layer", "0"), ("wipe", "1"), ("wipe_distance", "2"), ("z_hop", "0.4"), ("z_hop_types", "Normal Lift"), ("gcode_flavor", "klipper")] {
                cfg.set_str(k, v);
            }
            cfg.set_str("printer_model", family::FAMILIES[1].models[0]);
            let out = write(&tp, &Job::new(cfg), "test", &|| false);
            let body = out.text.split("; EXECUTABLE_BLOCK_START\n").nth(1).unwrap();
            assert!(body.contains("PHOTO_FRAME\n"), "{key} is written");
            for chunk in body.split("PHOTO_FRAME\n").skip(1) {
                let lines: Vec<_> = chunk.lines().take_while(|l| !(l.starts_with("G1 X") && l.contains(" E") && !l.contains(" E-"))).collect();
                let xy = lines.iter().position(|l| (l.starts_with("G1 X") || l.starts_with("G0 X")) && !l.contains(" E")).unwrap_or(lines.len());
                assert!(!lines[..xy].iter().any(|l| l.contains(" E-") && l.contains(" X") || l.starts_with("G2") || l.starts_with("G3")), "{key}: no wipe or arc before the head is placed again: {lines:?}");
            }
        }
    }

    #[test]
    fn an_embedded_item_pauses_the_print_parked_and_resumes_hot_and_primed() {
        let nut = ObjectEmbed { name: "M3 nut".into(), min: [52.0, 49.0, 0.0], max: [57.0, 51.0, 0.35], cover: 0.5, layer: Some(2) };
        for (named, own) in [(false, None), (true, None), (true, Some("M601\n"))] {
            let (mut cfg, mut tp) = change_job(1, &[0, 0, 0, 0], false);
            for (k, v) in [("printable_height", "250"), ("textured_plate_temp", "60"), ("textured_plate_temp_initial_layer", "65")] {
                cfg.set_str(k, v);
            }
            if named {
                cfg.set_str("printer_model", family::FAMILIES[1].models[0]);
                cfg.set_str("gcode_flavor", "klipper");
            }
            if let Some(own) = own {
                cfg.set_str("machine_pause_gcode", own);
            }
            tp.objects[0].embeds.push(nut.clone());
            let out = write(&tp, &Job::new(cfg), "test", &|| false);
            let case = format!("named {named}, own pause {own:?}");
            assert!(out.warnings.is_empty(), "{case}: {:?}", out.warnings);
            // The progress lines aside, which fall between any two.
            let lines: Vec<&str> = out.text.lines().filter(|l| !l.starts_with("M73 ")).collect();
            let at = |pred: &dyn Fn(&str) -> bool, from: usize| (from..lines.len()).find(|&i| pred(lines[i])).unwrap_or_else(|| panic!("{case}: no such line after {from}: {:?}", &lines[from..(from + 30).min(lines.len())]));
            let mark = at(&|l| l == "; FAB_PAUSE: layer 3 z 0.6: place M3 nut", 0);
            assert_eq!(out.text.matches("; FAB_PAUSE:").count(), 1, "{case}: one pause");
            assert_eq!(lines[..mark].iter().filter(|l| **l == "; CHANGE_LAYER").count(), 2, "{case}: after the item's last cut layer, before the layer over it");
            // Drawn back, lifted over everything printed and parked at the reach's far corner.
            assert!(lines[mark - 3].starts_with("G1 E-1 "), "{case}: retracted first: {:?}", &lines[mark - 3..mark]);
            assert!(lines[mark - 2].starts_with("G1 Z2.4 "), "{case}: 2 mm over the print: {:?}", &lines[mark - 3..mark]);
            assert!(lines[mark - 1].starts_with("G1 X200 Y200 "), "{case}: the corner farthest from the item: {:?}", &lines[mark - 3..mark]);
            // The printer's own pause, then the heaters back before anything moves.
            let pause = if own.is_some() { "M601" } else if named { "PAUSE" } else { "M400 U1" };
            let waits = at(&|l| l == pause, mark);
            assert_eq!(waits, mark + 1, "{case}: the printer's pause right after the stop's tag");
            assert_eq!(lines[waits + 1], "M190 S60", "{case}: the bed back first");
            assert_eq!(lines[waits + 2], if named { "M109 S205 T0" } else { "M109 S205" }, "{case}: then the nozzle, waiting");
            // Back over the print, down onto the layer, primed, then the bead.
            let back = at(&|l| l.starts_with("G1 X50 Y50"), waits);
            let down = at(&|l| l.split_whitespace().nth(1) == Some("Z.6"), back);
            let primed = at(&|l| l.starts_with("G1 E1 "), down);
            let bead = at(&|l| l.starts_with("G1 X60 Y50") && l.contains(" E"), waits);
            assert!(lines[waits..back].iter().any(|l| l.starts_with("G1 Z") && l.split_whitespace().nth(1) != Some("Z.6")), "{case}: the travel back starts over the print: {:?}", &lines[waits..back]);
            assert!(back < down && down < primed && primed < bead, "{case}: return, descend, prime, print: {:?}", &lines[waits..=bead]);
            assert!(!lines[mark..down].iter().any(|l| l.starts_with("G1") && l.contains(" X") && l.contains(" E")), "{case}: nothing extrudes until the head is down");
            // The time model marks the pause where the head waits.
            let pauses: Vec<_> = out.timeline.moves().filter(|m| m.kind == crate::record::MoveKind::Pause).collect();
            assert_eq!(pauses.len(), 1, "{case}");
            assert_eq!((pauses[0].p0, pauses[0].t_end - pauses[0].t_start), ([200.0, 200.0, 2.4], 0.0), "{case}: at the park, of no time the model can know");
            assert_eq!(out.timeline.pauses, vec![crate::process::Pause { layer: 2, z: 0.6, items: vec!["M3 nut".into()] }], "{case}: the time model reads the stop back");
        }
        // An item nothing prints over makes no pause.
        let (cfg, mut tp) = change_job(1, &[0, 0], false);
        tp.objects[0].embeds.push(ObjectEmbed { layer: None, ..nut });
        assert!(!write(&tp, &Job::new(cfg), "test", &|| false).text.contains("FAB_PAUSE"));
    }

    #[test]
    fn second_layer_sets_the_used_plate_temperature_once_without_heating_parked_heads() {
        for enabled in [false, true] {
            for (plate, key) in [
                ("Textured PEI Plate", "textured_plate_temp"), ("Smooth PEI Plate", "hot_plate_temp"),
                ("High Temp Plate", "hot_plate_temp"), ("Cool Plate", "cool_plate_temp"),
                ("Textured Cool Plate", "textured_cool_plate_temp"), ("Engineering Plate", "eng_plate_temp"),
                ("SuperTack Plate", "supertack_plate_temp"),
            ] {
                let (mut cfg, tp) = change_job(3, &[0, 0, 1, 1], false);
                if enabled {
                    cfg.set_str("fab_bed_other_layers_always", "1");
                    cfg.set_str("fab_layer_start_lift_above_new_layer", "1");
                }
                cfg.set_str("curr_bed_type", plate);
                cfg.set_vec(key, ["60", "65", "90"].map(String::from).to_vec());
                cfg.set_vec(&format!("{key}_initial_layer"), ["60", "65", "90"].map(String::from).to_vec());
                cfg.set_str("z_hop", "0.4");
                cfg.set_str("z_hop_types", "Normal Lift");
                let out = write(&tp, &Job::new(cfg), "test", &|| false);
                assert!(out.warnings.is_empty(), "{:?}", out.warnings);
                assert_eq!(out.text.lines().filter(|l| l.starts_with("M140 ")).count(), usize::from(enabled), "bed once with the key, no new default-family line: {plate}");
                if enabled {
                    let layer = out.text.split("; CHANGE_LAYER\n").nth(2).unwrap();
                    let bed = layer.find("M140 S65\n").unwrap();
                    assert!(layer.find("; after layer\n").unwrap() < bed, "after the layer template");
                    assert!(layer.find("M204 S7000\n").unwrap() < bed, "after the travel acceleration");
                    assert!(bed < layer.find("; OBJECT_ID:").unwrap() && bed < layer.find("G1 Z.8").unwrap(), "before the object and lift");
                }
            }
        }
        let (mut cfg, tp) = change_job(4, &[0, 0, 1, 2, 3], false);
        cfg.set_str("printer_model", family::FAMILIES[1].models[0]);
        cfg.set_str("fab_bed_other_layers_always", "1");
        cfg.set_str("enable_pre_heating", "1");
        cfg.set_str("hotend_cooling_rate", "2");
        cfg.set_str("hotend_heating_rate", "1000");
        cfg.set_vec("textured_plate_temp", ["0", "60", "65", "0"].map(String::from).to_vec());
        cfg.set_vec("textured_plate_temp_initial_layer", ["0", "60", "65", "0"].map(String::from).to_vec());
        let out = write(&tp, &Job::new(cfg), "test", &|| false);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        assert_eq!(out.text.lines().filter(|l| *l == "M140 S65").count(), 1, "zero-temperature filaments do not replace the highest used temperature");
        let layer = out.text.split("; CHANGE_LAYER\n").nth(2).unwrap();
        let first = layer.lines().position(|l| l.starts_with("G1 X") && l.contains(" E")).unwrap();
        let temps: Vec<_> = layer.lines().take(first).filter(|l| l.starts_with("M104 ")).collect();
        assert!(!temps.is_empty(), "active head gets its later-layer temperature");
        assert!(temps.iter().all(|l| l.contains("S205") && l.split_whitespace().any(|w| w == "T0")), "only the active head heats at layer 2: {temps:?}");
        for head in 1..4 {
            assert!(out.text.lines().any(|l| l.starts_with("M104 S205 ") && l.split_whitespace().any(|w| w == format!("T{head}"))), "head {head} heats when next used");
        }
    }

    #[test]
    fn second_family_plate_names_objects_and_uses_filament_slots() {
        let mut cfg = Config::new();
        cfg.set_str("printer_model", &format!("{} (test)", family::FAMILIES[1].models[0]));
        cfg.set_vec("nozzle_diameter", vec!["0.4".into(); 4]);
        cfg.set_vec("filament_map", vec!["4".into(), "3".into()]);
        cfg.set_vec("filament_diameter", vec!["1.75".into(); 2]);
        cfg.set_vec("filament_density", vec!["1.24".into(); 2]);
        cfg.set_vec("nozzle_temperature_initial_layer", vec!["210".into(); 2]);
        cfg.set_vec("nozzle_temperature", vec!["205".into(); 2]);
        cfg.set_str("machine_start_gcode", "G90\nM83\nT0\nM104 S210 T0\nM104 S210 T1\nG1 Z.2 F600\n");
        cfg.set_str("machine_end_gcode", "M104 S0 T0\nM104 S0 T1\n");
        cfg.set_str("gcode_flavor", "klipper");
        cfg.set_str("accel_to_decel_enable", "1");
        cfg.set_str("accel_to_decel_factor", "50%");
        cfg.set_str("bridge_acceleration", "50%");
        cfg.set_str("default_acceleration", "10000");
        cfg.set_str("initial_layer_acceleration", "1000");
        cfg.set_str("initial_layer_travel_acceleration", "0");
        cfg.set_str("travel_acceleration", "0");
        cfg.set_vec("outer_wall_acceleration", ["1000", "2000", "4000", "6000"].map(String::from).to_vec());
        for (key, value) in [("machine_max_acceleration_x", "8000"), ("machine_max_acceleration_extruding", "8000"), ("machine_max_speed_x", "500"), ("machine_max_jerk_x", "10")] {
            cfg.set_str(key, value);
        }
        cfg.set_str("initial_layer_flow_ratio", "1");
        cfg.set_str("travel_speed", "100");
        cfg.set_str("enable_pre_heating", "1");
        cfg.set_str("time_lapse_gcode", "; shared photo\n");
        cfg.set_vec("hotend_cooling_rate", vec!["2".into(); 4]);
        cfg.set_vec("hotend_heating_rate", vec!["4".into(); 4]);
        cfg.set_vec("z_hop", vec!["0.4".into(); 4]);
        cfg.set_vec("z_hop_types", vec!["Spiral Lift".into(); 4]);
        let job = Job::new(cfg);
        let mut tp = Toolpaths::default();
        for object in 0..2 {
            let x = 10.0 + object as f64 * 20.0;
            tp.objects.push(ObjectInfo { name: format!(" part ! {object} "), filament: object, min: [x, 10.0, 0.0], max: [x + 5.0, 15.0, 0.6], overrides: Vec::new(), embeds: Vec::new() });
        }
        tp.objects[1].overrides.push(("outer_wall_acceleration".into(), "50%".into()));
        for li in 0..3 {
            let mut layer = Layer { index: li, print_z: (li + 1) as f64 * 0.2, height: 0.2, ..Default::default() };
            for object in 0..2 {
                let x = tp.objects[object].min[0];
                let path = ExtrusionPath {
                    role: Role::OuterWall, pts: vec![Pt::from_mm(x, 10.0), Pt::from_mm(x + 5.0, 10.0), Pt::from_mm(x + 5.0, 15.0), Pt::from_mm(x, 15.0), Pt::from_mm(x, 10.0)],
                    width: 0.4, height: 0.2, area: 0.08, speed: 10.0, ..Default::default()
                };
                let fills = if li == 1 {
                    [Role::Bridge, Role::InternalBridge].into_iter().enumerate().map(|(i, role)| ExtrusionPath {
                        role, pts: vec![Pt::from_mm(x, 11.0 + i as f64), Pt::from_mm(x + 5.0, 11.0 + i as f64)],
                        width: 0.4, height: 0.2, area: 0.08, speed: 10.0, ..Default::default()
                    }).collect()
                } else { Vec::new() };
                layer.objects.push(ObjectLayer { object, filament: object, islands: vec![std::sync::Arc::new(Island { walls: vec![path], fills })], ..Default::default() });
            }
            tp.layers.push(layer);
        }
        let out = write(&tp, &job, "test", &|| false);
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        let text = &out.text;
        assert_eq!(text.lines().filter(|l| l.starts_with("EXCLUDE_OBJECT_DEFINE ")).count(), 2);
        let mut open = None;
        let mut starts = 0;
        let mut accelerations = 0;
        for line in text.lines() {
            assert!(!matches!(line.split_whitespace().next(), Some("M201" | "M203" | "M204" | "M205")), "unexpected machine command: {line}");
            if let Some(args) = line.strip_prefix("SET_VELOCITY_LIMIT ") {
                let args: Vec<_> = args.split_whitespace().collect();
                assert_eq!(args.len(), 2, "only acceleration and acceleration-to-deceleration: {line}");
                let a: f64 = args[0].strip_prefix("ACCEL=").unwrap().parse().unwrap();
                let d: f64 = args[1].strip_prefix("ACCEL_TO_DECEL=").unwrap().parse().unwrap();
                assert!(a > 0.0, "zero acceleration leaves the last value in force");
                assert_eq!(d, a / 2.0, "{line}");
                accelerations += 1;
            }
            if let Some(name) = line.strip_prefix("EXCLUDE_OBJECT_START NAME=") {
                assert!(open.replace(name).is_none(), "nested object run");
                starts += 1;
            } else if let Some(name) = line.strip_prefix("EXCLUDE_OBJECT_END NAME=") {
                assert_eq!(open.take(), Some(name), "object end matches its start");
            }
            if line == "; shared photo" { assert!(open.is_none(), "shared commands are outside object runs"); }
            if line.starts_with("M104 ") {
                let tool = line.split_whitespace().find(|w| w.starts_with('T'));
                assert!(matches!(tool, Some("T0" | "T1")), "filament slot: {line}");
            }
        }
        assert!(accelerations > 0, "the plate changes acceleration");
        for (object, outer) in [(0, 6000.0), (1, 5000.0)] {
            for role in [Role::OuterWall, Role::Bridge, Role::InternalBridge] {
                let moves: Vec<_> = out.timeline.moves().filter(|m| m.layer == 1 && m.object == object && m.role == role && m.kind == crate::record::MoveKind::Extrude).collect();
                assert!(!moves.is_empty(), "object {object}, {role:?} has extrusion on layer 2");
                let expected = if role == Role::OuterWall { outer } else { outer / 2.0 };
                assert!(moves.iter().all(|m| m.accel == expected), "object {object}, {role:?}: expected {expected}");
            }
        }
        assert!(starts >= 6, "each object on every layer is bracketed");
        assert!(open.is_none(), "final object run ends");
        for forbidden in ["M624", "M625", "M981", "M1003", "M73 E", ";VT", "G3 Z", "M632", "M633"] {
            assert!(!text.contains(forbidden), "unexpected {forbidden}");
        }
        assert!(text.find("; CONFIG_BLOCK_START").unwrap() > text.find("; EXECUTABLE_BLOCK_END").unwrap());
        let footprints = named_objects(&tp);
        assert_eq!(footprints[0].center, [12.5, 12.5]);
        assert_eq!(footprints[0].polygon.len(), 4);
        // With slices, the footprint is their hull over every layer, wider than the paths.
        let square = |a: f64, b: f64| makepad_fab_slicer::geom::ExPolygon { contour: makepad_fab_slicer::geom::Polygon { pts: vec![Pt::from_mm(a, a), Pt::from_mm(b, a), Pt::from_mm(b, b), Pt::from_mm(a, b)] }, holes: Vec::new() };
        tp.layers[0].objects[0].slices = vec![square(9.0, 16.0)].into();
        tp.layers[1].objects[0].slices = vec![square(8.0, 12.0)].into();
        let hull = &named_objects(&tp)[0].polygon;
        assert!(hull.contains(&[8.0, 8.0]) && hull.contains(&[16.0, 16.0]) && !hull.contains(&[9.0, 9.0]), "{hull:?}");
        tp.layers.clear();
        assert_eq!(named_objects(&tp)[0].polygon, vec![[10.0, 10.0], [15.0, 10.0], [15.0, 15.0], [10.0, 15.0]]);
    }

    #[test]
    fn bridge_acceleration_resolves_percent_absolute_fallback_and_zero_travel() {
        for (bridge, expected) in [(None, 10000.0), (Some("50%"), 3000.0), (Some("1700"), 1700.0), (Some("0"), 10000.0)] {
            let mut cfg = Config::new();
            cfg.set_vec("nozzle_diameter", vec!["0.4".into(); 2]);
            cfg.set_vec("filament_map", vec!["2".into(), "1".into()]);
            cfg.set_str("default_acceleration", "10000");
            cfg.set_vec("outer_wall_acceleration", vec!["2000".into(), "60%".into()]);
            cfg.set_str("initial_layer_acceleration", "1000");
            cfg.set_str("travel_acceleration", "0");
            cfg.set_str("initial_layer_travel_acceleration", "0");
            if let Some(value) = bridge { cfg.set_str("bridge_acceleration", value); }
            let job = Job::new(cfg);
            let mut w = Writer::new(&job, family::of(&job.cfg).expect("claimed fixture"), Sink::Model(Box::new(Processor::new(&job))));
            let mut object = ObjectInfo { name: "part".into(), filament: 0, min: [0.0; 3], max: [1.0; 3], overrides: Vec::new(), embeds: Vec::new() };
            for own in [false, true] {
                if own {
                    object.overrides = vec![("outer_wall_acceleration".into(), "60%".into())];
                    w.object_accels = vec![ObjectAccels::of(&job, &object)];
                }
                for role in [Role::Bridge, Role::InternalBridge] {
                    assert_eq!(w.accel_for(role, false), expected, "bridge {bridge:?}, own {own}, {role:?}");
                    assert_eq!(w.accel_for(role, true), 1000.0, "first-layer bridge {bridge:?}, own {own}, {role:?}");
                }
            }
            object.overrides = vec![("bridge_acceleration".into(), "25%".into())];
            w.object_accels = vec![ObjectAccels::of(&job, &object)];
            assert_eq!(w.accel_for(Role::Bridge, false), 1500.0, "a bridge-only object override is applied");
            w.filament = 1;
            assert_eq!(w.accel_for(Role::Bridge, false), 500.0, "the object's other extruder takes its own outer wall's");
            w.filament = 0;
            w.set_accel(6000.0);
            w.set_accel(w.travel_accel(true));
            w.set_accel(w.travel_accel(false));
            w.set_accel(6000.0);
            assert_eq!(w.accel, 6000.0, "zero travel preserves the last acceleration");
            w.set_accel(6000.2);
            assert_eq!(w.accel, 6000.0, "a value that writes the same line is the one in force");
            let Sink::Model(model) = w.sink else { unreachable!() };
            assert_eq!(model.finish().line_end.len(), 1, "zero travel and unchanged acceleration emit nothing");
        }
    }

    /// The outgoing filament rams its ramming length on the default family's printers, and its
    /// multitool ramming volume on a toolchanger whose presets turn that ramming on.
    #[test]
    fn a_head_change_rams_what_its_family_sets() {
        let job = |keys: &[(&str, &str)]| {
            let mut cfg = Config::new();
            cfg.set_vec("filament_diameter", vec!["1.75".into(); 2]);
            for &(k, v) in keys {
                cfg.set_vec(k, vec![v.into(); 2]);
            }
            Job::new(cfg)
        };
        let area = std::f64::consts::PI * 1.75 * 1.75 / 4.0;
        assert!((ram_volume(&job(&[("filament_change_length", "10")]), 1) - 10.0 * area).abs() < 1e-9);
        let multitool = [("filament_change_length", "0"), ("filament_multitool_ramming", "1"), ("filament_multitool_ramming_volume", "5")];
        assert_eq!(ram_volume(&job(&multitool), 1), 5.0);
        assert_eq!(ram_volume(&job(&[multitool[0], ("filament_multitool_ramming", "0"), multitool[2]]), 1), 0.0, "ramming off rams nothing");
    }

    /// The prime rows after a change: a family that climbs steps them up to the layer's target, the
    /// first layer's speed on the first layer, else the lower of the tower's purge speed and the
    /// sparse infill's; the default family's rows hold the fifth row's set speed.
    #[test]
    fn the_prime_rows_speed_up_as_their_family_lays_them() {
        let job = |model: &str| {
            let mut cfg = Config::new();
            for (k, v) in [("printer_model", model), ("prime_tower_max_speed", "90"), ("initial_layer_speed", "50"), ("sparse_infill_speed", "270")] {
                cfg.set_str(k, v);
            }
            Job::new(cfg)
        };
        let feeds = |job: &Job, first: bool| (0..20).map(|k| (prime_row_speed(job, family::of(&job.cfg).expect("claimed fixture"), k, first, 0) * 60.0 * 1000.0).round() / 1000.0).collect::<Vec<_>>();
        let climb = job(&format!("{} (test)", family::FAMILIES[1].models[0]));
        let later = feeds(&climb, false);
        assert_eq!(later[..6], [1782.0, 2025.0, 2473.0, 4725.0, 4775.0, 4825.0]);
        assert_eq!((later[15], later[16], later[17], later[19]), (5325.0, 5375.0, 5400.0, 5400.0), "the rows climb to the purge speed and stay there");
        assert_eq!(feeds(&climb, true)[..6], [990.0, 1125.0, 1374.0, 2625.0, 2675.0, 2725.0], "the first layer climbs to its own speed");
        assert_eq!(feeds(&climb, true)[19], 3000.0);
        let mut slow = climb.cfg.clone();
        slow.set_str("sparse_infill_speed", "60");
        assert_eq!(feeds(&Job::new(slow), false)[19], 3600.0, "the sparse infill's speed caps the target");
        let hold = feeds(&job("Bambu Lab H2D"), false);
        assert_eq!(hold[3..6], [4725.0, 4774.998, 4774.998], "the default family holds the fifth row");
    }

    /// A tower whose spot is near the plate's back edge moves until its first layer, ribs and
    /// brim included, prints on the plate; its ribs reach half their extra length past a corner
    /// there, and none on its top layer.
    #[test]
    fn a_tower_s_first_layer_prints_on_the_plate() {
        let mut cfg = Config::new();
        cfg.set_vec("nozzle_diameter", vec!["0.4".into(); 2]);
        cfg.set_vec("filament_map", vec!["1".into(), "2".into()]);
        for (k, v) in [("filament_diameter", "1.75"), ("filament_prime_volume", "45"), ("filament_change_length", "10")] {
            cfg.set_vec(k, vec![v.into(); 2]);
        }
        for (k, v) in [("printable_area", "0x0,270x0,270x270,0x270"), ("layer_height", "0.2"), ("prime_tower_rib_wall", "1"), ("prime_tower_rib_width", "8"), ("prime_tower_extra_rib_length", "8"), ("prime_tower_brim_width", "8"), ("wipe_tower_x", "150"), ("wipe_tower_y", "240")] {
            cfg.set_str(k, v);
        }
        let job = Job::new(cfg);
        let mut tp = Toolpaths::default();
        tp.objects.push(ObjectInfo { name: "part".into(), filament: 0, min: [100.0, 100.0, 0.0], max: [120.0, 120.0, 2.0], overrides: Vec::new(), embeds: Vec::new() });
        for li in 0..10 {
            tp.layers.push(Layer { index: li, print_z: (li + 1) as f64 * 0.2, height: 0.2, ..Default::default() });
        }
        let t = plan_tower(&job, &tp, &[0, 1], &vec![vec![(0, 1), (1, 0)]; 10], 9);
        let b = BBox::of(&tower_first_footprint(&job, &t));
        let (lo, hi) = ((b.min.x_mm(), b.min.y_mm()), (b.max.x_mm(), b.max.y_mm()));
        assert!(lo.0 >= 0.0 && lo.1 >= 0.0 && hi.0 <= 270.0 && hi.1 <= 270.0, "the first layer reaches {lo:?}..{hi:?}");
        // How far the outline reaches past the box's corner along its diagonal.
        let past = |z: f64| {
            let tip = t.outline(0.0, z).into_iter().flat_map(|e| e.contour.pts).map(|p| p.x_mm() + p.y_mm()).fold(f64::MIN, f64::max);
            (tip - (t.x + t.w) - (t.y + t.d)) / std::f64::consts::SQRT_2
        };
        let (base, top) = (past(t.z0), past(t.top));
        assert!(top.abs() < 0.05, "the ribs end at the corners on the top layer: {top}");
        assert!((base - 4.0 * 0.9).abs() < 0.05, "half the extra, less a tenth for the first layer's height, past each corner: {base}");
    }

    /// A layer prints each nozzle's filaments together, the nozzle printing now first, each
    /// nozzle from the filament it holds and ending on one the next layer prints: on two nozzles
    /// (filaments 0, 1 and 2 on the left, 3 on the right) every change it saves is a swap less.
    #[test]
    fn a_layer_prints_its_filaments_in_the_order_that_swaps_least() {
        let mut cfg = Config::new();
        cfg.set_vec("nozzle_diameter", vec!["0.4".into(), "0.4".into()]);
        cfg.set_vec("filament_map", ["1", "1", "1", "2"].map(String::from).to_vec());
        cfg.set_vec("flush_volumes_matrix", (0..2 * 4 * 4).map(|i| if i % 4 == (i / 4) % 4 { "0" } else { "100" }.to_string()).collect());
        let job = Job::new(cfg);
        let changes = makepad_fab_settings::change::ChangeModel::new(&job);
        let order = |present: &[usize], loaded: usize, held: [Option<usize>; 2], next: &[usize]| filament_order(present, loaded, &held, next, &changes);
        // the right nozzle prints now: it goes first, then the left from the filament it holds
        assert_eq!(order(&[1, 0, 3], 3, [Some(0), Some(3)], &[0, 1, 3]), vec![3, 0, 1]);
        assert_eq!(order(&[1, 0, 3], 3, [Some(1), Some(3)], &[0, 1, 3]), vec![3, 1, 0]);
        // the next layer prints only filament 1 on the left: this one ends on it
        assert_eq!(order(&[0, 1, 2], 0, [Some(0), None], &[1]), vec![0, 2, 1]);
        // in order of first use when nothing tells them apart
        assert_eq!(order(&[2, 1], 3, [None, Some(3)], &[]), vec![2, 1]);
    }

    #[test]
    fn nan_path_coordinate_keeps_the_nonfinite_warning_count() {
        let mut cfg = Config::new();
        cfg.set_str("machine_start_gcode", "G90\nM83\nG1 Z.2 F600\n");
        cfg.set_str("machine_end_gcode", "M104 S0\n");
        cfg.set_str("filament_diameter", "1.75");
        cfg.set_str("nozzle_diameter", "0.4");
        cfg.set_str("initial_layer_flow_ratio", "1");
        cfg.set_str("travel_speed", "100");
        let job = Job::new(cfg);
        let path = ExtrusionPath {
            role: Role::OuterWall,
            pts: vec![Pt::from_mm(10.0, 10.0), Pt::from_mm(11.0, 10.0), Pt::from_mm(12.0, 10.0)],
            z: vec![0.0, f64::NAN, 0.0],
            width: 0.4,
            height: 0.2,
            area: 0.08,
            speed: 10.0,
            ..Default::default()
        };
        let tp = Toolpaths {
            objects: vec![ObjectInfo { name: "part".into(), filament: 0, min: [10.0, 10.0, 0.0], max: [12.0, 10.0, 0.2], overrides: Vec::new(), embeds: Vec::new() }],
            layers: vec![Layer {
                print_z: 0.2,
                height: 0.2,
                objects: vec![ObjectLayer {
                    islands: vec![std::sync::Arc::new(Island { walls: vec![path], fills: Vec::new() })],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        // Each segment touching the NaN Z produces one non-finite extrusion.
        let out = write(&tp, &job, "test", &|| false);
        assert_eq!(out.text.matches("ENaN").count(), 2, "both affected segments are written");
        assert_eq!(out.warnings, ["the G-code has 2 non-finite numbers (a NaN or infinite coordinate, feed or extrusion)"], "the final warning includes the chunk formatters' counts");
        // Force each consumer path, without relying on which thread wins the queue.
        for ahead in [false, true] {
            let pipe = Pipe::new();
            let (w, _, _, _, _) = write_lines(&tp, &job, family::of(&job.cfg).expect("claimed fixture"), Sink::Text(&pipe), &|| false);
            if ahead { pipe.read_ahead(&|| false); }
            let (_, chunks, ends, nonfinite) = time_model(&job, &[], &pipe, &|| false);
            assert_eq!(nonfinite + w.nonfinite, 2, "read_ahead={ahead}: preserve every count");
            assert_eq!(ends.len(), w.lines, "read_ahead={ahead}: preserve line indices");
            assert_eq!(ends.last().copied(), Some(chunks.iter().map(String::len).sum()), "read_ahead={ahead}: preserve byte offsets");
        }
    }

    /// A stop ends the writing with its warning alone, wherever it is seen: by the writer between
    /// layers, or by the time model or a reader between chunks, each of which leaves the chunks
    /// after it unread; even a stop that turns false again, as what a part cut short cannot be put
    /// together. Never asked, the whole plate.
    #[test]
    fn a_stop_between_chunks_leaves_the_rest_unread() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (cfg, tp) = change_job(1, &[0; 600], false);
        let job = Job::new(cfg);
        let family = family::of(&job.cfg).expect("claimed fixture");
        // A stop from its `k`th ask on, or at that ask alone.
        let from = |k: usize| {
            let asked = AtomicUsize::new(0);
            move || asked.fetch_add(1, Ordering::Relaxed) >= k
        };
        let at = |k: usize| {
            let asked = AtomicUsize::new(0);
            move || asked.fetch_add(1, Ordering::Relaxed) == k
        };
        let sent = || {
            let pipe = Pipe::new();
            write_lines(&tp, &job, family, Sink::Text(&pipe), &|| false);
            pipe
        };
        let left = |pipe: &Pipe| pipe.q.lock().unwrap().raw.len();
        let n = left(&sent());
        assert!(n >= 2, "{n} chunks");
        for k in 0..n {
            let pipe = sent();
            let (_, chunks, ends, _) = time_model(&job, &[], &pipe, &from(k));
            assert!(chunks.is_empty() && ends.is_empty(), "the model keeps nothing of {k} chunks");
            assert_eq!(left(&pipe), n - k, "the model reads {k} chunks and leaves the rest");
            let pipe = sent();
            pipe.read_ahead(&from(k));
            assert_eq!(left(&pipe), n - k, "a reader reads {k} chunks and leaves the rest");
        }
        let whole = write(&tp, &job, "test", &|| false);
        assert!(whole.warnings.is_empty() && !whole.text.is_empty(), "{:?}", whole.warnings);
        for k in (0..tp.layers.len()).step_by(41) {
            for out in [write(&tp, &job, "test", &from(k)), write(&tp, &job, "test", &at(k))] {
                assert_eq!((out.text.as_str(), out.warnings.as_slice()), ("", [STOPPED.to_string()].as_slice()), "a stop at ask {k}");
            }
        }
    }

    /// Two walls far apart on one layer, written with the wipe settings given: the lines from the
    /// first retraction to the end of its wipe.
    fn first_wipe(keys: &[(&str, &str)], first_len: f64) -> Vec<String> {
        let mut cfg = Config::new();
        cfg.set_str("machine_start_gcode", "G90\nM83\nG1 Z.2 F600\n");
        cfg.set_str("machine_end_gcode", "M104 S0\n");
        for (k, v) in [("filament_diameter", "1.75"), ("nozzle_diameter", "0.4"), ("initial_layer_flow_ratio", "1"), ("travel_speed", "100"),
            ("retraction_length", "1.2"), ("retraction_speed", "30"), ("retraction_minimum_travel", "1"), ("wipe", "1"), ("wipe_distance", "2"),
            ("wipe_speed", "60"), ("retract_before_wipe", "0"), ("z_hop", "0")] {
            cfg.set_str(k, v);
        }
        for &(k, v) in keys { cfg.set_str(k, v); }
        let job = Job::new(cfg);
        let wall = |x: f64, len: f64| ExtrusionPath {
            role: Role::OuterWall, pts: vec![Pt::from_mm(x, 10.0), Pt::from_mm(x + len, 10.0)],
            width: 0.4, height: 0.2, area: 0.08, speed: 10.0, ..Default::default()
        };
        let tp = Toolpaths {
            objects: vec![ObjectInfo { name: "part".into(), filament: 0, min: [10.0, 10.0, 0.0], max: [60.0, 10.0, 0.2], overrides: Vec::new(), embeds: Vec::new() }],
            layers: vec![Layer {
                print_z: 0.2, height: 0.2,
                objects: vec![ObjectLayer { islands: vec![std::sync::Arc::new(Island { walls: vec![wall(10.0, first_len), wall(50.0, 10.0)], fills: Vec::new() })], ..Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let text = write(&tp, &job, "test", &|| false).text;
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let first = lines.iter().position(|l| l.starts_with("G1 X") && l.contains(" E") && !l.contains(" E-")).expect("an extrusion");
        let from = first + lines[first..].iter().position(|l| l.contains(" E-") || l == "; WIPE_START").expect("a retraction");
        let to = from + lines[from..].iter().position(|l| l == "; WIPE_END" || l.starts_with("G1 Z") || (l.starts_with("G1 X") && !l.contains(" E"))).unwrap_or(0);
        lines[from..to.max(from + 1)].to_vec()
    }

    fn retracted(lines: &[String]) -> (f64, f64) {
        let e = |l: &String| l.split_whitespace().find_map(|w| w.strip_prefix("E-")).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        let wipe = lines.iter().position(|l| l == "; WIPE_START").unwrap_or(lines.len());
        (lines[..wipe].iter().map(e).sum(), lines[wipe..].iter().map(e).sum())
    }

    /// The other slicer's wipe: during the wipe only what the retraction speed draws back over
    /// its length (30 mm/s over 2 mm at 60 mm/s is 1 mm), at most what retract_before_wipe leaves;
    /// the rest of the 1.2 mm in place before it, at the retraction speed.
    #[test]
    fn a_wipe_at_retraction_speed_retracts_the_rest_in_place_first() {
        let own = [("fab_wipe_retract_at_retraction_speed", "1")];
        let close = |(a, b): (f64, f64), (x, y): (f64, f64)| (a - x).abs() < 1e-4 && (b - y).abs() < 1e-4;
        let lines = first_wipe(&own, 10.0);
        assert!(close(retracted(&lines), (0.2, 1.0)), "{lines:?}");
        assert_eq!(lines[0], "G1 E-.2 F1800", "in place first, at the retraction speed");
        assert_eq!(lines[1], "; WIPE_START");
        assert!(lines.iter().any(|l| l == "G1 F3600"), "the wipe at its own speed: {lines:?}");
        let lines = first_wipe(&[own[0], ("retract_before_wipe", "50")], 10.0);
        assert!(close(retracted(&lines), (0.6, 0.6)), "half before the wipe: {lines:?}");
        let lines = first_wipe(&own, 1.0);
        assert!(close(retracted(&lines), (0.7, 0.5)), "a 1 mm path wipes 1 mm: {lines:?}");
        let lines = first_wipe(&[own[0], ("wipe_distance", "0")], 10.0);
        assert!(close(retracted(&lines), (1.2, 0.0)) && !lines.iter().any(|l| l == "; WIPE_START"), "no wipe: {lines:?}");
        // 30 mm/s over 2 mm at 10 mm/s (never slower) is 6 mm of a 10 mm retraction.
        let lines = first_wipe(&[own[0], ("wipe_speed", "5"), ("retraction_length", "10")], 10.0);
        assert!(close(retracted(&lines), (4.0, 6.0)), "the wipe runs at 10 mm/s at least: {lines:?}");
        // Without the key, the default family's wipe is unchanged: most of it during the wipe.
        let lines = first_wipe(&[], 10.0);
        assert!(lines[0] != "G1 E-.2 F1800" && retracted(&lines).1 > 1.1, "{lines:?}");
    }

    #[test]
    fn a_blended_fan_with_equal_ends_is_that_speed() {
        let mut cfg = Config::new();
        for (k, v) in [("fan_min_speed", "100"), ("fan_max_speed", "100"), ("slow_down_layer_time", "8"), ("fan_cooling_layer_time", "100"), ("close_fan_the_first_x_layers", "1")] {
            cfg.set_str(k, v);
        }
        let job = Job::new(cfg);
        let w = Writer::new(&job, family::of(&job.cfg).expect("claimed fixture"), Sink::Model(Box::new(Processor::new(&job))));
        for i in 0..9200 {
            let t = 8.0 + i as f64 * 0.01;
            assert_eq!(w.fan_for_layer(5, t).0, 255.0, "layer time {t}");
        }
    }

    /// The internal bridge's fan and the overhang fan's rule apply only to a job that prints
    /// internal bridges as their own role.
    #[test]
    fn internal_bridges_get_their_fan_only_when_the_job_has_them() {
        for has in [false, true] {
            let mut cfg = Config::new();
            for (k, v) in [("enable_overhang_bridge_fan", "1"), ("overhang_fan_speed", "80"), ("internal_bridge_fan_speed", "40")] { cfg.set_str(k, v); }
            if has { cfg.set_str("internal_bridge_speed", "150%"); }
            let job = Job::new(cfg);
            let mut w = Writer::new(&job, family::of(&job.cfg).expect("claimed fixture"), Sink::Model(Box::new(Processor::new(&job))));
            w.overhang_fan = Some(204.0);
            let path = ExtrusionPath { role: Role::InternalBridge, ..Default::default() };
            assert_eq!(w.wants_overhang_fan(&path), has);
            assert_eq!(w.internal_bridges(), has);
            assert_eq!(w.internal_bridge_fan(), Some(102.0), "40 % when set");
        }
    }
