//! Slicer configuration presets and cross-object / cross-project clipboard.
//!
//! User presets live in `~/.makepad/fab/view.slicer_presets.json` (via
//! [`crate::view_prefs::slicer_presets_path`]) so configurations saved in one project are
//! immediately available across every other project and across restarts.
//!
//! Built-in presets provide curated starting points covering the most common print goals
//! (draft, standard, fine detail, strong/functional, lightweight, solid). Every key and value
//! is normalized against [`fab_plate::checked_value`].

use makepad_math::makepad_micro_serde::*;

/// One saved slicer preset: a name and a sorted list of `(setting_key, value)` overrides.
#[derive(Clone, Debug, PartialEq, Eq, SerJson, DeJson)]
pub struct SlicerPreset {
    pub name: String,
    pub settings: Vec<(String, String)>,
}

/// A built-in read-only preset offered alongside the user's saved presets.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub settings: &'static [(&'static str, &'static str)],
}

/// Copied slicer configuration held across object selections and across projects.
#[derive(Clone, Debug, PartialEq, Eq, SerJson, DeJson)]
pub struct SlicerClipboard {
    /// Human-readable origin label (e.g. `"All objects"`, `"Bracket"`).
    pub source: String,
    /// Sorted `(setting_key, value)` overrides captured from the source.
    pub settings: Vec<(String, String)>,
}

/// Curated built-in presets covering common FDM print profiles.
pub const BUILTIN_PRESETS: &[BuiltinPreset] = &[
    BuiltinPreset {
        id: "draft",
        name: "Draft · Fast",
        note: "0.28 mm · 2 walls · 10%",
        settings: &[
            ("bottom_shell_layers", "2"),
            ("layer_height", "0.28"),
            ("sparse_infill_density", "10%"),
            ("sparse_infill_pattern", "zig-zag"),
            ("top_shell_layers", "3"),
            ("wall_loops", "2"),
        ],
    },
    BuiltinPreset {
        id: "standard",
        name: "Standard",
        note: "0.20 mm · 2 walls · 15% gyroid",
        settings: &[
            ("bottom_shell_layers", "3"),
            ("layer_height", "0.2"),
            ("sparse_infill_density", "15%"),
            ("sparse_infill_pattern", "gyroid"),
            ("top_shell_layers", "4"),
            ("wall_loops", "2"),
        ],
    },
    BuiltinPreset {
        id: "fine",
        name: "Fine detail",
        note: "0.12 mm · 3 walls · 20% gyroid",
        settings: &[
            ("bottom_shell_layers", "4"),
            ("layer_height", "0.12"),
            ("sparse_infill_density", "20%"),
            ("sparse_infill_pattern", "gyroid"),
            ("top_shell_layers", "5"),
            ("wall_loops", "3"),
        ],
    },
    BuiltinPreset {
        id: "strong",
        name: "Strong · Functional",
        note: "0.20 mm · 4 walls · 40% cubic",
        settings: &[
            ("bottom_shell_layers", "4"),
            ("layer_height", "0.2"),
            ("sparse_infill_density", "40%"),
            ("sparse_infill_pattern", "cubic"),
            ("top_shell_layers", "5"),
            ("wall_loops", "4"),
        ],
    },
    BuiltinPreset {
        id: "lightweight",
        name: "Lightweight",
        note: "0.20 mm · 2 walls · 5% lightning",
        settings: &[
            ("bottom_shell_layers", "2"),
            ("layer_height", "0.2"),
            ("sparse_infill_density", "5%"),
            ("sparse_infill_pattern", "lightning"),
            ("top_shell_layers", "3"),
            ("wall_loops", "2"),
        ],
    },
    BuiltinPreset {
        id: "solid",
        name: "Solid · 100%",
        note: "4 walls · 100% infill",
        settings: &[
            ("sparse_infill_density", "100%"),
            ("sparse_infill_pattern", "zig-zag"),
            ("wall_loops", "4"),
        ],
    },
];

/// Validate, normalize, deduplicate, and sort a slicer setting list.
pub fn normalize_settings(raw: &[(String, String)]) -> Vec<(String, String)> {
    let mut map = std::collections::BTreeMap::new();
    for (k, v) in raw {
        if fab_plate::print_setting(k).is_some() {
            if let Ok(checked) = fab_plate::checked_value(k, v) {
                map.insert(k.clone(), checked);
            }
        }
    }
    map.into_iter().collect()
}

/// Filter `settings` to those valid for per-object placement overrides (excluding plate-only keys).
pub fn part_applicable(settings: &[(String, String)]) -> Vec<(String, String)> {
    settings
        .iter()
        .filter(|(k, _)| {
            fab_plate::print_setting(k)
                .is_some_and(|s| !matches!(s.scope, fab_plate::SettingScope::Plate(_)))
        })
        .cloned()
        .collect()
}

/// Serialize a copied slicer configuration as a compact JSON string for the OS clipboard.
pub fn clipboard_to_json(clip: &SlicerClipboard) -> String {
    clip.serialize_json()
}

/// Parse a slicer configuration previously copied to JSON text (rejecting unknown/invalid keys).
pub fn clipboard_from_json(text: &str) -> Option<SlicerClipboard> {
    let parsed = SlicerClipboard::deserialize_json(text.trim()).ok()?;
    let settings = normalize_settings(&parsed.settings);
    Some(SlicerClipboard {
        source: parsed.source,
        settings,
    })
}

/// Load saved user slicer presets from disk.
pub fn load_presets() -> Vec<SlicerPreset> {
    let Some(path) = crate::view_prefs::slicer_presets_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_presets_json(&text)
}

/// Parse saved presets JSON, normalizing settings and dropping empty-named entries.
pub fn parse_presets_json(text: &str) -> Vec<SlicerPreset> {
    let Ok(raw) = Vec::<SlicerPreset>::deserialize_json(text) else {
        return Vec::new();
    };
    let mut out: Vec<SlicerPreset> = Vec::new();
    for p in raw {
        let name = p.name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let settings = normalize_settings(&p.settings);
        if let Some(existing) = out.iter_mut().find(|e| e.name.eq_ignore_ascii_case(&name)) {
            existing.name = name;
            existing.settings = settings;
        } else {
            out.push(SlicerPreset { name, settings });
        }
    }
    out
}

/// Persist user slicer presets to disk.
pub fn save_presets(presets: &[SlicerPreset]) {
    let Some(path) = crate::view_prefs::slicer_presets_path() else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, presets.to_vec().serialize_json());
}

/// Insert or update a user preset by name (case-insensitive match updates in place).
pub fn upsert(presets: &mut Vec<SlicerPreset>, name: &str, settings: &[(String, String)]) -> bool {
    let name = name.trim();
    if name.is_empty() {
        return false;
    }
    let normalized = normalize_settings(settings);
    if let Some(existing) = presets.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name)) {
        existing.name = name.to_string();
        existing.settings = normalized;
    } else {
        presets.push(SlicerPreset {
            name: name.to_string(),
            settings: normalized,
        });
    }
    true
}

/// Rename a saved user preset (`from` -> `to`). Rejects empty names or collisions with another
/// saved preset.
pub fn rename(presets: &mut Vec<SlicerPreset>, from: &str, to: &str) -> bool {
    let to = to.trim();
    if to.is_empty() {
        return false;
    }
    let Some(idx) = presets.iter().position(|p| p.name.eq_ignore_ascii_case(from)) else {
        return false;
    };
    if presets
        .iter()
        .enumerate()
        .any(|(i, p)| i != idx && p.name.eq_ignore_ascii_case(to))
    {
        return false;
    }
    presets[idx].name = to.to_string();
    true
}

/// Remove a saved user preset by name (case-insensitive).
pub fn delete(presets: &mut Vec<SlicerPreset>, name: &str) -> bool {
    let before = presets.len();
    presets.retain(|p| !p.name.eq_ignore_ascii_case(name));
    presets.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_preset_has_valid_checked_settings() {
        for preset in BUILTIN_PRESETS {
            assert!(!preset.name.is_empty());
            assert!(!preset.settings.is_empty());
            for &(k, v) in preset.settings {
                assert!(
                    fab_plate::print_setting(k).is_some(),
                    "builtin preset {} references unknown setting {k}",
                    preset.name
                );
                let checked = fab_plate::checked_value(k, v)
                    .unwrap_or_else(|e| panic!("builtin preset {} invalid {k}={v}: {e}", preset.name));
                assert_eq!(
                    checked, v,
                    "builtin preset {} value {k} should already be normalized",
                    preset.name
                );
            }
        }
    }

    #[test]
    fn preset_crud_and_persistence_round_trip() {
        let _prefs = crate::view_prefs::test_fresh_prefs();
        assert!(load_presets().is_empty());

        let mut list = load_presets();
        assert!(upsert(
            &mut list,
            "My PETG Strong",
            &[
                ("wall_loops".into(), "4".into()),
                ("sparse_infill_density".into(), "35".into()),
                ("unknown_key_ignored".into(), "1".into()),
            ],
        ));
        assert_eq!(list.len(), 1);
        assert_eq!(
            list[0].settings,
            vec![
                ("sparse_infill_density".to_string(), "35%".to_string()),
                ("wall_loops".to_string(), "4".to_string()),
            ]
        );
        save_presets(&list);

        // Reload from disk (simulates switching projects / restarting Fab).
        let mut reloaded = load_presets();
        assert_eq!(reloaded, list);

        // Case-insensitive update replaces in place.
        assert!(upsert(
            &mut reloaded,
            "my petg strong",
            &[("wall_loops".into(), "5".into())],
        ));
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].name, "my petg strong");
        assert_eq!(reloaded[0].settings, vec![("wall_loops".to_string(), "5".to_string())]);

        // Rename & delete.
        assert!(rename(&mut reloaded, "my petg strong", "PETG 5 Walls"));
        assert_eq!(reloaded[0].name, "PETG 5 Walls");
        save_presets(&reloaded);
        assert_eq!(load_presets()[0].name, "PETG 5 Walls");

        assert!(delete(&mut reloaded, "PETG 5 Walls"));
        assert!(reloaded.is_empty());
        save_presets(&reloaded);
        assert!(load_presets().is_empty());
    }

    #[test]
    fn clipboard_json_round_trip_and_part_scope_filtering() {
        let clip = SlicerClipboard {
            source: "Bracket".into(),
            settings: vec![
                ("initial_layer_print_height".into(), "0.24".into()),
                ("sparse_infill_density".into(), "40%".into()),
                ("wall_loops".into(), "4".into()),
            ],
        };
        let json = clipboard_to_json(&clip);
        let back = clipboard_from_json(&json).expect("clipboard parses cleanly");
        assert_eq!(back, clip);

        let for_part = part_applicable(&back.settings);
        assert_eq!(
            for_part,
            vec![
                ("sparse_infill_density".to_string(), "40%".to_string()),
                ("wall_loops".to_string(), "4".to_string()),
            ],
            "plate-only settings are filtered out when applying to individual objects"
        );
    }
}
