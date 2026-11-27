//! Computed contrast guard and census over every registered style sheet.
//! No app launch, no GPU, no window; resolves all 51 catalogue sheets + 3 bases via
//! `ThemeResolver` and all 5 host dark sheets via `toned()` in a headless `Cx`.

use fab::theme::{toned, Palette, HOST_FAMILIES};
use makepad_widgets_core::desktop_style::{self, StyleSheet};
use makepad_widgets_core::theme_tokens::{
    reads_on, random_weights, sheet_base, Appearance, BlendCache, BlendTheme, ThemeResolver,
    LEGIBLE, READABLE,
};
use makepad_widgets_core::{id, BaseTheme, Cx, CxOsApi, LiveId, ScriptVm, ScriptVmCx};
use std::collections::BTreeSet;
use std::sync::OnceLock;

fn register_all_sheets() {
    // Mirrors `apps/apps/fab/app/src/main.rs`: update here if Fab registers another sheet pack.
    makepad_widgets_sheets::register();
}

fn resolved_cache() -> &'static BlendCache {
    static CACHE: OnceLock<BlendCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        register_all_sheets();
        let mut resolver = ThemeResolver::new(BlendTheme::all());
        while resolver.step() {}
        assert!(resolver.errors().is_empty(), "ThemeResolver errors: {:?}", resolver.errors());
        resolver.into_cache()
    })
}

fn resolve_sheet_in_vm(sheet: StyleSheet) -> Palette {
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.with_vm(|vm: &mut ScriptVm| {
        makepad_widgets_core::theme_mod(vm);
        desktop_style::install(vm, sheet.clone());
        vm.capture_errors();
        desktop_style::apply_theme(vm);
        let errors = vm.take_errors();
        assert!(errors.is_empty(), "{}: apply_theme errors: {errors:?}", sheet.name);
        let palette = Palette::read(vm);
        desktop_style::uninstall(vm);
        palette
    })
}

fn hex(rgba: u32) -> String {
    if (rgba & 0xff) == 0xff {
        format!("#{:06x}", rgba >> 8)
    } else {
        format!("#{:08x}", rgba)
    }
}

fn check_palette(sheet_id: &str, appearance: Appearance, p: &Palette, out: &mut Vec<String>) {
    let app = match appearance {
        Appearance::Dark => "dark",
        Appearance::Light => "light",
    };
    let chrome = p.grounds.chrome_surfaces();
    let kind_grounds = [
        ("panel", p.grounds.panel),
        ("toolbar", p.grounds.toolbar),
        ("high", p.grounds.high),
        ("selection", p.grounds.selection),
        ("prop_field(panel)", p.grounds.prop_field_panel),
        ("prop_field(toolbar)", p.grounds.prop_field_toolbar),
    ];
    let tab_grounds = [("header", p.grounds.header), ("toolbar", p.grounds.toolbar)];
    let graphics = p.grounds.graphics_surfaces();
    let well_all = [
        ("inset", p.grounds.inset),
        ("prop_field(panel)", p.grounds.prop_field_panel),
        ("prop_field(toolbar)", p.grounds.prop_field_toolbar),
        ("prop_field_hover(panel)", p.grounds.prop_field_hover_panel),
        ("prop_field_hover(toolbar)", p.grounds.prop_field_hover_toolbar),
    ];
    let well: &[(&str, u32)] = if p.grounds.inset_matches_chrome() {
        &well_all
    } else {
        &well_all[..1]
    };
    let checks: [(&str, u32, &[(&str, u32)], f64); 8] = [
        ("body", p.inks.text, &chrome, READABLE),
        ("dim", p.inks.dim, &chrome, READABLE),
        ("kind", p.inks.dim, &kind_grounds, READABLE),
        ("inactive_tab", p.inactive_tab_ink(), &tab_grounds, READABLE),
        ("add_chevron", p.inks.muted, &graphics, LEGIBLE),
        ("well_body", p.inks.well_text, well, READABLE),
        ("well_dim", p.inks.well_dim, well, READABLE),
        ("well_graphic", p.inks.well_muted, well, LEGIBLE),
    ];
    for (element, ink, grounds, need) in checks {
        let mut bad: Vec<(&str, u32, f64)> = grounds
            .iter()
            .filter_map(|&(gname, bg)| {
                let r = reads_on(bg, ink);
                (r < need).then_some((gname, bg, r))
            })
            .collect();
        if bad.is_empty() {
            continue;
        }
        bad.sort_by(|a, b| a.2.total_cmp(&b.2));
        let (worst_name, worst_bg, worst_r) = bad[0];
        let extra = if bad.len() > 1 {
            let names: Vec<&str> = bad[1..].iter().map(|b| b.0).collect();
            format!(" (+{} more: {})", bad.len() - 1, names.join(", "))
        } else {
            String::new()
        };
        out.push(format!(
            "{sheet_id:<22} {app:<5} {element:<12} ink={} on {worst_name}={} ratio={worst_r:.2}:1 need={need:.1}:1{extra}",
            hex(ink),
            hex(worst_bg),
        ));
    }
}

fn assert_census(label: &str, total_sheets: usize, failures: &[String]) {
    if failures.is_empty() {
        return;
    }
    let failing_sheets: BTreeSet<&str> = failures
        .iter()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    panic!(
        "{label}: {} of {total_sheets} sheets fell short ({} failing sheet/element rows):\n{}",
        failing_sheets.len(),
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn registry_and_resolver_parity() {
    let cache = resolved_cache();
    let catalogue = desktop_style::catalogue();
    assert!(catalogue.len() >= 51, "expected >= 51 registered sheets, got {}", catalogue.len());
    // Every (pick, appearance) pair maps onto the catalogue, and every catalogue entry has a base.
    let mut from_picks = BTreeSet::new();
    for pick in desktop_style::picks() {
        from_picks.insert(pick.with_appearance(false).id);
        from_picks.insert(pick.with_appearance(true).id);
    }
    let from_catalogue: BTreeSet<&str> = catalogue.iter().map(|e| e.id).collect();
    assert_eq!(from_picks, from_catalogue, "picks() x appearances must cover the whole catalogue");
    for entry in &catalogue {
        assert!(sheet_base(entry).is_some(), "{} names no base theme", entry.id);
        assert!(cache.get(BlendTheme::Sheet(entry.id)).is_some(), "{} missing from ThemeResolver", entry.id);
    }
    // `ThemeResolver` matches live `theme_mod` + `apply_theme` + `Palette::read`.
    for id in ["macos", "macos-dark", "omarchy", "kids-toy", "safety-yellow"] {
        let vm_pal = resolve_sheet_in_vm(StyleSheet::named(id).unwrap());
        let values = cache.get(BlendTheme::Sheet(id)).unwrap();
        let pure_pal = Palette::resolve(|k| values.color(k), false);
        assert_eq!(vm_pal, pure_pal, "{id}: ThemeResolver diverged from live VM Palette::read");
    }
}

#[test]
fn host_sheets_meet_contrast() {
    register_all_sheets();
    let mut failures = Vec::new();
    let mut checked = 0usize;
    for family in HOST_FAMILIES {
        let dark_entry = family.sheet(true);
        let sheet = toned(StyleSheet::load(dark_entry));
        let pal = resolve_sheet_in_vm(sheet);
        let app = BlendTheme::Sheet(dark_entry.id).appearance();
        check_palette(&format!("host:{}", dark_entry.id), app, &pal, &mut failures);
        checked += 1;

        // Light host sheets must remain untoned.
        let light_entry = family.sheet(false);
        if light_entry.id != dark_entry.id {
            let raw = StyleSheet::load(light_entry);
            let before = raw.theme.clone();
            assert_eq!(toned(raw).theme, before, "{}: light host sheet was modified by toned()", light_entry.id);
        }
    }
    assert_census("host sheets (toned)", checked, &failures);
}

#[test]
fn sheetless_install_clears_fab_toned() {
    fn read_vm_palette(vm: &mut ScriptVm, toned: bool) -> Palette {
        let theme = vm.module(id!(theme));
        Palette::resolve(|key| vm.value(theme, LiveId::from_str(key)).as_color(), toned)
    }

    register_all_sheets();
    let blend = resolved_cache().blend(&[(BlendTheme::Sheet("macos-dark"), 50.0), (BlendTheme::Sheet("omarchy"), 50.0)]).unwrap();
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.with_vm(|vm| {
        // wear_host_sheet tracks its fallback sheet per heap (desktop_style), so this Cx is its own.
        let run_fab = |vm: &mut ScriptVm| {
            fab::theme::wear_host_sheet(vm);
            makepad_widgets_core::theme_mod(vm);
            desktop_style::apply_theme(vm);
        };
        vm.capture_errors();
        run_fab(vm);
        let errors = vm.take_errors();
        assert!(errors.is_empty(), "host startup errors: {errors:?}");
        let theme = vm.module(id!(theme));
        assert!(vm.value(theme, id!(fab_toned)).as_number().is_some(), "host startup must set fab_toned");
        assert_eq!(Palette::read(vm), read_vm_palette(vm, true), "host startup must read the toned palette");
        let worn = desktop_style::current(vm).expect("host sheet worn");

        for (case, preset) in [("mix", None), ("light preset", Some(BaseTheme::Light)), ("dark preset", Some(BaseTheme::Dark))] {
            if let Some(base) = preset {
                makepad_widgets_core::set_base_theme(vm.cx_mut(), BaseTheme::Dark);
                desktop_style::install(vm, worn.clone());
                vm.capture_errors();
                vm.with_reload(|vm| {
                    makepad_widgets_core::theme_mod(vm);
                    desktop_style::apply_theme(vm);
                });
                let errors = vm.take_errors();
                assert!(errors.is_empty(), "{case}: host reset errors: {errors:?}");
                let theme = vm.module(id!(theme));
                assert!(vm.value(theme, id!(fab_toned)).as_number().is_some(), "{case}: host reset must set fab_toned");

                makepad_widgets_core::set_base_theme(vm.cx_mut(), base);
                desktop_style::uninstall(vm);
            } else {
                // The theme lab's mix and the theme builder both uninstall the sheet and set a mix.
                desktop_style::uninstall(vm);
                makepad_widgets_core::set_theme_mix(vm.cx_mut(), Some(blend.script("fab_census_mix")));
            }
            vm.capture_errors();
            vm.with_reload(run_fab);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{case}: reload errors: {errors:?}");
            let theme = vm.module(id!(theme));
            let marker = vm.value(theme, id!(fab_toned));
            let sheet = desktop_style::current_name(vm);
            assert!(marker.is_nil() || marker.is_err(), "{case}: expected fab_toned to be absent after reload, got {marker:?} with sheet {sheet:?}");
            let plain = read_vm_palette(vm, false);
            assert_ne!(read_vm_palette(vm, true), plain, "{case}: a leaked marker must change the palette");
            let palette = Palette::read(vm);
            assert_eq!(palette, plain, "{case}: expected the untoned palette");
            if preset.is_none() {
                assert_eq!(palette, Palette::resolve(|key| blend.color(key), false), "{case}: expected the installed mix");
            }
            assert!(sheet.is_none(), "{case}: host sheet was worn again: {sheet:?}");
        }
    });
}

#[test]
fn picked_sheets_meet_contrast() {
    let cache = resolved_cache();
    let catalogue = desktop_style::catalogue();
    let mut failures = Vec::new();
    for entry in &catalogue {
        let theme = BlendTheme::Sheet(entry.id);
        let values = cache.get(theme).unwrap_or_else(|| panic!("missing {}", entry.id));
        let pal = Palette::resolve(|k| values.color(k), false);
        check_palette(entry.id, theme.appearance(), &pal, &mut failures);
    }
    assert_census("picked sheets (Inks::fit)", catalogue.len(), &failures);
}

#[test]
fn blended_sheets_meet_contrast() {
    let cache = resolved_cache();
    let mut failures = Vec::new();
    let mut checked = 0usize;
    for appearance in Appearance::ALL {
        let group = BlendTheme::group(appearance);
        // Select <= 6 extremal vertices without an O(N^2) sweep:
        // 2 worst-luminance neutral grounds + 3 channel extrema on `panel` + base theme.
        let mut vertices: Vec<BlendTheme> = Vec::new();
        let mut push_uniq = |t: BlendTheme| {
            if !vertices.contains(&t) {
                vertices.push(t);
            }
        };
        let score_ground = |t: BlendTheme| -> f64 {
            let v = cache.get(t).unwrap();
            let g = Palette::resolve(|k| v.color(k), false).grounds;
            let ref_ink = if appearance == Appearance::Dark { 0xffffffff } else { 0x000000ff };
            g.neutral_chrome().into_iter().map(|(_, bg)| reads_on(bg, ref_ink)).fold(f64::MAX, f64::min)
        };
        let mut by_margin = group.clone();
        by_margin.sort_by(|a, b| score_ground(*a).total_cmp(&score_ground(*b)));
        for &t in by_margin.iter().take(2) {
            push_uniq(t);
        }
        for shift in [24u32, 16, 8] {
            let ext = group.iter().copied().min_by_key(|&t| {
                let p = Palette::resolve(|k| cache.get(t).unwrap().color(k), false).grounds.panel;
                let ch = (p >> shift) & 0xff;
                if appearance == Appearance::Dark { 255 - ch } else { ch }
            });
            if let Some(t) = ext {
                push_uniq(t);
            }
        }
        // 1. Extremal-vertex 50/50 pairs (<= 10..15 pairs).
        for (i, &a) in vertices.iter().enumerate() {
            for &b in &vertices[i + 1..] {
                let blend = cache.blend(&[(a, 50.0), (b, 50.0)]).unwrap();
                let pal = Palette::resolve(|k| blend.color(k), false);
                check_palette(&format!("mix:{}+{}", a.name(), b.name()), appearance, &pal, &mut failures);
                checked += 1;
            }
        }
        // 2. Group equal-weight centroid.
        let centroid: Vec<(BlendTheme, f64)> = group.iter().copied().map(|t| (t, 1.0)).collect();
        let blend = cache.blend(&centroid).unwrap();
        let pal = Palette::resolve(|k| blend.color(k), false);
        check_palette(&format!("mix:centroid-{}", appearance.label().to_lowercase()), appearance, &pal, &mut failures);
        checked += 1;
        // 3. 16 deterministic multi-theme mixes.
        for seed in 0..16u64 {
            let w = random_weights(seed, group.len());
            let mix: Vec<(BlendTheme, f64)> = group.iter().copied().zip(w).collect();
            let blend = cache.blend(&mix).unwrap();
            let pal = Palette::resolve(|k| blend.color(k), false);
            check_palette(&format!("mix:{}-seed{seed}", appearance.label().to_lowercase()), appearance, &pal, &mut failures);
            checked += 1;
        }
    }
    assert_census("blended sheets", checked, &failures);
}

#[test]
fn input_tokens_follow_divergent_text_input_sheets() {
    register_all_sheets();
    // Representative painted `TextInputFlat` well ground per sheet (from each sheet's `widgets.splash`
    // `*_field` / `*_well` shader, or `prop_field(toolbar)` for core `self.color` sheets).
    let cases = [
        ("safety-yellow", 0x272729ff_u32), // sy_field lower gradient
        ("mecha-light",   0x2f3b4eff_u32), // mk_field lower gradient
        ("knitted",       0xe3d7bdff_u32), // mk_field cream patch
        ("concrete",      0x454442ff_u32), // cc_field charcoal pocket
        ("handheld",      0x2f4836ff_u32), // pa_well dark LCD
        ("pop-art",       0x0e1b2eff_u32), // pa_field pa_col(7.0) navy
        ("macos",         0xc8c8c8ff_u32), // core TextInputFlat prop_field
        ("macos-dark",    0x454547ff_u32), // core TextInputFlat prop_field
    ];
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.init_cx_os();
    cx.with_vm(|vm: &mut ScriptVm| {
        makepad_widgets_core::script_mod(vm);
        fab::theme::script_mod(vm);
    });
    for (id, painted_bg) in cases {
        cx.with_vm(|vm: &mut ScriptVm| {
            desktop_style::install(vm, StyleSheet::named(id).unwrap());
            vm.capture_errors();
            vm.with_reload(|vm| {
                makepad_widgets_core::script_mod(vm);
                fab::theme::script_mod(vm);
            });
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{id}: script_mod errors: {errors:?}");
            let fab = vm.module(id!(fab));
            let text = vm.value(fab, id!(color_text_input)).as_color().expect("color_text_input");
            let dim = vm.value(fab, id!(color_text_input_dim)).as_color().expect("color_text_input_dim");
            let muted = vm.value(fab, id!(color_text_input_muted)).as_color().expect("color_text_input_muted");
            assert!(reads_on(painted_bg, text) >= READABLE, "{id}: input text {} on {} = {:.2}:1", hex(text), hex(painted_bg), reads_on(painted_bg, text));
            assert!(reads_on(painted_bg, dim) >= READABLE, "{id}: input dim {} on {} = {:.2}:1", hex(dim), hex(painted_bg), reads_on(painted_bg, dim));
            assert!(reads_on(painted_bg, muted) >= LEGIBLE, "{id}: input muted {} on {} = {:.2}:1", hex(muted), hex(painted_bg), reads_on(painted_bg, muted));
            desktop_style::uninstall(vm);
        });
    }
}
