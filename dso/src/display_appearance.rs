use super::*;
use crate::persistence::Persistence;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Theme {
    Matrix,
    #[default]
    Unicorn,
    Graphite, Amber, Glacier, Cobalt, Ember, Lagoon, Orchid, Paper,
}

// The first two wire IDs are the original v1 boolean. Append new IDs to keep
// saved names and screen-sync packets compatible with earlier releases.
struct ThemeEntry {
    name: &'static str,
    button: LiveId,
    // Surface, grid, axis, label, readout, CH1 peak, phosphor tail.
    colors: [u32; 7],
    // Four ascending dBV stops above the plot surface. Paper grades toward ink.
    spectrum: [u32; 4],
}

const THEMES: [ThemeEntry; 10] = [
    ThemeEntry { name: "matrix", button: id!(theme_matrix),
        colors: [0x06120dff, 0x1e3929ff, 0x426d52ff, 0x9bbda6ff, 0xe3f7e8ff, 0xdaf97aff, 0x38e583ff],
        spectrum: [0x125537ff, 0x24a15aff, 0xa1df64ff, 0xf1ffd6ff] },
    ThemeEntry { name: "unicorn", button: id!(theme_unicorn),
        colors: [0x191127ff, 0x3e2d51ff, 0x745987ff, 0xc4acd9ff, 0xf4e9ffff, 0xffda85ff, 0xe383e8ff],
        spectrum: [0x45356fff, 0xbd56a3ff, 0xffa77bff, 0xfff4b5ff] },
    ThemeEntry { name: "graphite", button: id!(theme_graphite),
        colors: [0x141619ff, 0x303438ff, 0x596168ff, 0xb0b8beff, 0xf0f2f4ff, 0xf4f6f8ff, 0x93a5b0ff],
        spectrum: [0x3a4149ff, 0x788792ff, 0xbac8d0ff, 0xf5fafcff] },
    ThemeEntry { name: "amber", button: id!(theme_amber),
        colors: [0x150f05ff, 0x382a15ff, 0x725631ff, 0xcaad7fff, 0xfff1ccff, 0xffc54aff, 0xe47f1eff],
        spectrum: [0x603715ff, 0xb76d16ff, 0xf5b84aff, 0xfff4bcff] },
    ThemeEntry { name: "glacier", button: id!(theme_glacier),
        colors: [0x0c1d29ff, 0x243d4cff, 0x436c81ff, 0xabc9d9ff, 0xecf9ffff, 0xb6f8ffff, 0x57abc9ff],
        spectrum: [0x1d527aff, 0x348fb1ff, 0x81cfddff, 0xe9fffdff] },
    ThemeEntry { name: "cobalt", button: id!(theme_cobalt),
        colors: [0x09132cff, 0x1c3057ff, 0x425a8cff, 0xaabde4ff, 0xebf1ffff, 0xf6d566ff, 0x758fffff],
        spectrum: [0x263c84ff, 0x457bc8ff, 0x67c3edff, 0xe2f5ffff] },
    ThemeEntry { name: "ember", button: id!(theme_ember),
        colors: [0x221210ff, 0x462823ff, 0x815248ff, 0xd2afa2ff, 0xffeee2ff, 0xff9665ff, 0xe45648ff],
        spectrum: [0x692331ff, 0xc74c32ff, 0xf69a48ff, 0xffefadff] },
    ThemeEntry { name: "lagoon", button: id!(theme_lagoon),
        colors: [0x071d1eff, 0x183d40ff, 0x356f70ff, 0x9fc9c3ff, 0xe3fff6ff, 0x87f7c2ff, 0x27b6b7ff],
        spectrum: [0x124e60ff, 0x138d92ff, 0x67d4acff, 0xdeffbdff] },
    ThemeEntry { name: "orchid", button: id!(theme_orchid),
        colors: [0x221321ff, 0x43273fff, 0x795071ff, 0xd0adcaff, 0xffedfdff, 0xf9abd9ff, 0xae6cddff],
        spectrum: [0x553574ff, 0xa05ca8ff, 0xe49cc5ff, 0xffe6e8ff] },
    ThemeEntry { name: "paper", button: id!(theme_paper),
        colors: [0xf3efdfff, 0xd5cebcff, 0xa99e87ff, 0x534d40ff, 0x29251dff, 0x815000ff, 0xb46c40ff],
        spectrum: [0xc9bb9eff, 0x9a7759ff, 0x684a3fff, 0x2f232dff] },
];

impl Theme {
    pub const ALL: [Self; 10] = [Self::Matrix, Self::Unicorn, Self::Graphite, Self::Amber,
        Self::Glacier, Self::Cobalt, Self::Ember, Self::Lagoon, Self::Orchid, Self::Paper];

    fn entry(self) -> &'static ThemeEntry { &THEMES[self as usize] }
    pub fn name(self) -> &'static str { self.entry().name }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.name().eq_ignore_ascii_case(s.trim()))
    }
    pub fn palette(self) -> Palette { Palette::from_rgba(self.entry().colors) }

    pub fn spectrum_ramp(self) -> [Vec4f; 5] {
        let entry = self.entry();
        let [low, mid, high, peak] = entry.spectrum.map(Vec4f::from_u32);
        [Vec4f::from_u32(entry.colors[0]), low, mid, high, peak]
    }

    pub fn prism_grid(column: usize) -> Vec4f {
        // Low-luminance spectral tints retain the grid's contrast under all four channel colors.
        const INKS:[u32;11]=[0x294953ff,0x30495eff,0x394562ff,0x484265ff,0x554164ff,0x694d79ff,
            0x5b3c59ff,0x603e52ff,0x60444bff,0x594a42ff,0x4d5041ff];
        Vec4f::from_u32(INKS[column.min(10)])
    }
    fn file() -> Option<std::path::PathBuf> {
        use std::{env,path::PathBuf};
        if let Some(p)=env::var_os("MAKEPAD_DSO_THEME_FILE") { return (!p.is_empty()).then(|| p.into()); }
        if cfg!(target_os="linux") && env::var("MAKEPAD").as_deref()==Ok("linux_direct") {
            return Some("/tmp/dso-home/preferences/theme".into());
        }
        if cfg!(target_os="macos") {
            return env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support/Makepad DSO/theme"));
        }
        env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| env::var_os("HOME").map(|h|PathBuf::from(h).join(".config")))
            .map(|base|base.join("makepad-dso/theme"))
    }
    pub fn load() -> Self {
        Self::file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| Self::parse(s.trim())).unwrap_or_default()
    }
    fn save(self, path:&std::path::Path) -> std::io::Result<()> {
        save_preference(path, self.name())
    }
}

fn save_preference(path: &std::path::Path, value: &str) -> std::io::Result<()> {
    use std::{fs, io::{self, Write}};
    let parent=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    if fs::read_to_string(path).is_ok_and(|s| s.trim()==value) {return Ok(());}
    fs::create_dir_all(parent)?;
    let temp=path.with_added_extension(format!("{}.tmp", std::process::id()));
    let result=(|| -> io::Result<()> {
        let mut output=fs::File::create(&temp)?;
        writeln!(output,"{value}")?;
        output.sync_all()?;
        fs::rename(&temp,path)?;
        fs::File::open(parent)?.sync_all()
    })();
    if result.is_err() { let _=fs::remove_file(temp); }
    result
}

pub(super) fn load_show_fps() -> bool {
    Theme::file().and_then(|path| std::fs::read_to_string(path.with_file_name("show-fps")).ok())
        .is_some_and(|value| value.trim() == "on")
}

impl Instrument {
    pub(super) fn set_show_fps(&mut self, visible: bool) -> std::io::Result<()> {
        if let Some(path) = Theme::file() {
            save_preference(&path.with_file_name("show-fps"), if visible { "on" } else { "off" })?;
        }
        self.dirty |= self.show_fps != visible;
        self.show_fps = visible;
        Ok(())
    }
}

const NUMBER_BUTTONS: [(LiveId, bool); 2] = [(id!(numbers_on), true), (id!(numbers_off), false)];

pub(super) fn load_numbers() -> bool {
    Theme::file().and_then(|path| std::fs::read_to_string(path.with_file_name("numbers")).ok())
        .is_none_or(|value| !value.trim().eq_ignore_ascii_case("off"))
}

pub(super) fn save_numbers(visible: bool) -> std::io::Result<()> {
    if let Some(path) = Theme::file() {
        save_preference(&path.with_file_name("numbers"), if visible { "on" } else { "off" })?;
    }
    Ok(())
}

/// The USB media deck's macro keys, by name.
pub(super) fn load_usb_macros() -> String {
    Theme::file().and_then(|path| std::fs::read_to_string(path.with_file_name("usb-macros")).ok()).unwrap_or_default()
}

pub(super) fn save_usb_macros(names: &str) {
    if let Some(path) = Theme::file() {
        if let Err(e) = save_preference(&path.with_file_name("usb-macros"), names) {
            error!("USB macro keys were not saved: {e}");
        }
    }
}

pub(crate) use rk3399_display::multi_head::{HdmiOutputMode, PanelPower};
pub(crate) use rk3399_display::port::{DisplayPort, DisplayState};

const HDMI_MODE_BUTTONS: [(LiveId, HdmiOutputMode); 3] = [
    (id!(hdmi_off), HdmiOutputMode::Off),
    (id!(hdmi_scope), HdmiOutputMode::Scope1080p),
    (id!(hdmi_desktop), HdmiOutputMode::MakepadOsDesktop),
];

const PANEL_BUTTONS: [(LiveId, PanelPower); 2] = [(id!(panel_on), PanelPower::On), (id!(panel_off), PanelPower::Off)];

/// The display service of the scope this app runs on; none elsewhere. It keeps the HDMI output
/// and the built-in screen's setting, applies a change at once and saves it.
pub(crate) fn display_port() -> Option<DisplayPort> {
    #[cfg(makepad_os)]
    {
        extern "C" {
            fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
        }
        let name = std::ffi::CString::new(rk3399_display::port::SYMBOL).ok()?;
        // Looked up by name, so the scope also runs on an image from before the service.
        // SAFETY: dlsym takes any handle on MakepadOS and a C string.
        let entry = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
        if entry.is_null() { return None; }
        // SAFETY: this name is registered only for a function of this type (jit_host's dho900_bridge).
        DisplayPort::new(unsafe { std::mem::transmute::<*mut std::ffi::c_void, rk3399_display::port::DisplayCall>(entry) })
    }
    #[cfg(not(makepad_os))]
    { None }
}

impl Instrument {
    /// Follows the display service; whether anything changed.
    pub(super) fn follow_display(&mut self) -> bool {
        let now = self.display.and_then(|d| d.state());
        let changed = self.display_state != now;
        self.display_state = now;
        self.dirty |= changed;
        changed
    }

    /// Has the display service take a change.
    fn change_display(&mut self, change: impl FnOnce(&DisplayPort) -> bool) -> Result<(), String> {
        let taken = self.display.is_some_and(|d| change(&d));
        self.follow_display();
        if taken { Ok(()) } else { Err("The scope did not take the display setting".into()) }
    }
}

/// What the page says about the built-in screen.
fn panel_note(state: DisplayState) -> &'static str {
    match (state.panel, state.panel_dark) {
        (PanelPower::Off, true) => "Tap the screen to switch it on",
        (PanelPower::Off, false) => "On until HDMI shows a picture",
        (PanelPower::On, _) => "",
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub surface: Vec4f, pub grid: Vec4f, pub axis: Vec4f, pub text: Vec4f,
    pub readout: Vec4f, pub ch1: Vec4f, pub tail: Vec4f,
}

impl Palette {
    fn from_rgba(colors:[u32;7])->Self {
        let [surface,grid,axis,text,readout,ch1,tail]=colors.map(Vec4f::from_u32);
        Self{surface,grid,axis,text,readout,ch1,tail}
    }
}

impl Theme {
    /// The glass and signal colours of the controls. The signal's alpha marks the rainbow theme.
    pub(crate) fn control_colors(self) -> (Vec4f, Vec4f) {
        let p = self.palette();
        // Glass stays dark enough for white control labels, including on Paper.
        let glass = if self == Theme::Paper { Vec4f::from_u32(0x473e30ff) } else { p.grid };
        (vec4(glass.x, glass.y, glass.z, 1.), vec4(p.tail.x, p.tail.y, p.tail.z, f32::from(self == Theme::Unicorn)))
    }
}

impl Instrument {
    pub fn apply_peer_theme(&mut self, theme: Theme) {
        if self.theme != theme { self.theme=theme; self.dirty=true; }
    }
    pub fn set_theme(&mut self, theme: Theme) -> std::io::Result<()> {
        self.apply_peer_theme(theme);
        if let Some(path)=Theme::file() { theme.save(&path)?; }
        Ok(())
    }
}

// Only update instances when the panel or the selected theme changes.
fn theme_controls(cx: &mut Cx, widget: &WidgetRef, surface: &[f32; 4], accent: &[f32; 4], glass: &[f32; 4]) {
    let apply = |vars: &mut DrawVars| {
        vars.set_dyn_instance(cx, id!(theme_surface), surface);
        vars.set_dyn_instance(cx, id!(theme_accent), accent);
        vars.set_dyn_instance(cx, id!(theme_glass), glass);
    };
    if let Some(mut button) = widget.borrow_mut::<Button>() {
        apply(&mut button.draw_bg.draw_vars);
    } else if let Some(mut view) = widget.borrow_mut::<View>() {
        apply(&mut view.draw_bg.draw_vars);
    }
    widget.children(&mut |_, child| theme_controls(cx, &child, surface, accent, glass));
}

impl App {
    pub(super) fn sync_theme(&mut self, cx: &mut Cx) {
        let theme = inst(cx).theme;
        if self.shown_theme == Some(theme) { return; }
        self.shown_theme = Some(theme);
        Self::apply_theme(cx, &self.panel);
        self.panel.redraw(cx);
    }

    pub(super) fn apply_theme(cx: &mut Cx, root: &WidgetRef) {
        let theme = inst(cx).theme;
        let (glass, accent) = theme.control_colors();
        let opaque = |v: Vec4f| [v.x, v.y, v.z, 1.];
        let accent = [accent.x, accent.y, accent.z, accent.w];
        theme_controls(cx, root, &opaque(theme.palette().surface), &accent, &opaque(glass));
        let shortcut = root.widget(cx, ids!(themes_open));
        if !shortcut.is_empty() {
            let mut name = root.widget(cx, &[theme.entry().button]).text();
            if name.is_empty() {
                name = theme.name().to_owned();
                name[..1].make_ascii_uppercase();
            }
            shortcut.set_text(cx, &format!("Theme   ·   {name}"));
        }
        if root.widget(cx, &[theme.entry().button]).is_empty() { return; }
        for choice in Theme::ALL {
            let swatch = choice.palette();
            if let Some(mut button) = root.widget(cx, &[choice.entry().button]).borrow_mut::<Button>() {
                let vars = &mut button.draw_bg.draw_vars;
                vars.set_dyn_instance(cx, id!(swatch_base), &opaque(swatch.surface));
                vars.set_dyn_instance(cx, id!(swatch_tail), &opaque(swatch.tail));
                vars.set_dyn_instance(cx, id!(swatch_peak), &opaque(swatch.ch1));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Grid {
    #[default]
    Full,
    Half,
    None,
}

impl Grid {
    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Half => "half",
            Self::None => "none",
        }
    }
    pub fn axis(self, index: usize, divisions: usize) -> bool {
        match self {
            Self::Full => true,
            Self::Half => index == divisions / 2,
            Self::None => false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Appearance {
    pub grid: Grid,
    pub grid_brightness: u8,
    pub trace_intensity: u8,
    pub cursor_brightness: u8,
    pub transparency: u8,
    pub show_scale: bool,
    pub color_grade: bool,
    pub sample_dots: bool,
    pub persistence: crate::persistence::Persistence,
    pub hold_history:bool,
    pub phosphor_epoch:u64,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { grid: Grid::Full, grid_brightness: 50, trace_intensity: 50, cursor_brightness: 80, transparency: 50,
            show_scale: true, color_grade: false, sample_dots: false, persistence: Default::default(), hold_history: true, phosphor_epoch: 0 }
    }
}

impl Appearance {
    pub fn clear_phosphor(&mut self) {
        self.phosphor_epoch = self.phosphor_epoch.wrapping_add(1);
    }
    pub fn set_persistence(&mut self, mode: crate::persistence::Persistence) {
        if self.persistence != mode {
            self.persistence = mode;
            self.clear_phosphor();
        }
    }
    pub fn set_color_grade(&mut self, enabled: bool) {
        if self.color_grade != enabled {
            self.color_grade = enabled;
            self.clear_phosphor();
        }
    }
    pub fn duration(self, mode: RenderMode) -> crate::persistence::Persistence {
        if mode == RenderMode::Phosphor { self.persistence }
        else if self.color_grade { crate::persistence::Persistence::Infinite }
        else { crate::persistence::Persistence::Minimum }
    }
    pub fn set_sample_dots(&mut self, on: bool) {
        if self.sample_dots != on {
            self.sample_dots = on;
            self.clear_phosphor();
        }
    }
    pub fn grid_color(self, ink: Vec4f, background: Vec4f) -> Vec4f {
        let contrast = f32::from(self.grid_brightness) / 50.;
        let value = |c: f32, b: f32| (b + (c - b) * contrast).clamp(0., 1.);
        vec4f(value(ink.x, background.x), value(ink.y, background.y), value(ink.z, background.z), ink.w)
    }
    pub fn trace_color(self, ink: Vec4f, background: Vec4f) -> Vec4f {
        let fraction = f32::from(self.trace_intensity) / 50.;
        let value = |c: f32, b: f32| {
            if fraction <= 1. {
                b + (c - b) * fraction
            } else {
                c + (1. - c) * (fraction - 1.) * 0.55
            }
        };
        vec4f(value(ink.x, background.x), value(ink.y, background.y), value(ink.z, background.z), ink.w)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    System,
    Plot,
    Phosphor,
    Screen,
    Waveform,
    Acquisition,
    History,
    Themes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Percent {
    Grid,
    Trace,
    Cursor,
    Transparency,
}

impl Percent {
    fn widget(self) -> LiveId {
        match self {
            Self::Grid => id!(grid_brightness),
            Self::Trace => id!(trace_intensity),
            Self::Cursor => id!(cursor_brightness),
            Self::Transparency => id!(window_transparency),
        }
    }

    pub fn minimum(self) -> u8 { if self == Self::Trace { 1 } else { 0 } }

    pub fn field(self, a: &mut Appearance) -> &mut u8 {
        match self {
            Self::Grid => &mut a.grid_brightness,
            Self::Trace => &mut a.trace_intensity,
            Self::Cursor => &mut a.cursor_brightness,
            Self::Transparency => &mut a.transparency,
        }
    }
}

impl Page {
    pub(super) fn parent(self) -> Option<Self> {
        (self != Self::System).then_some(Self::System)
    }

    fn sliders(self) -> &'static [Percent] {
        match self {
            Self::Plot => &[Percent::Grid, Percent::Trace],
            Self::Screen => &[Percent::Cursor, Percent::Transparency],
            _ => &[],
        }
    }

    pub fn on_slider(self, cx: &mut Cx, panel: &WidgetRef, at: Vec2d) -> bool {
        let width_slider = match self {
            Self::Waveform => Some(ids!(wave_controls.plot_trace_width)),
            Self::Plot => Some(ids!(appearance_controls.plot_trace_width)),
            _ => None,
        };
        width_slider.is_some_and(|id| panel.widget(cx, id).area().rect(cx).contains(at))
            || self.sliders().iter().any(|s| panel.widget(cx, &[s.widget()]).area().rect(cx).contains(at))
    }
}

impl App {
    pub(super) fn sync_appearance(&self, cx: &mut Cx) {
        let s = inst(cx);
        let mut a = s.appearance;
        let (show_fps, display, numbers, theme) = (s.show_fps, s.display_state, s.overlays_visible, s.theme);
        let ui = &mut self.panel.ui(cx);
        ui.show(id!(system_setup), self.appearance_page == Page::System);
        for (page, controls, _, _) in PAGES { ui.show(controls, self.appearance_page == page); }
        match self.appearance_page {
            Page::Phosphor => _ = ui.choose(&PERSISTENCE, Some(a.persistence))
                .active(id!(persist_freeze), a.hold_history)
                .active(id!(persist_last), !a.hold_history),
            Page::Plot | Page::Themes => _ = ui.choose(&GRIDS, Some(a.grid)),
            Page::Waveform => _ = ui.active(id!(style_vector), !a.sample_dots)
                .active(id!(style_dots), a.sample_dots)
                .active(id!(grade_on), a.color_grade)
                .active(id!(grade_off), !a.color_grade),
            Page::Screen => {
                show_input_switch(ui.cx, &self.panel, id!(fps_switch), Some(show_fps));
                ui.active(id!(scale_on), a.show_scale)
                    .active(id!(scale_off), !a.show_scale)
                    .show(id!(display_outputs), display.is_some());
                if let Some(state) = display {
                    ui.choose(&HDMI_MODE_BUTTONS, Some(state.output))
                        .choose(&PANEL_BUTTONS, Some(state.panel))
                        .text(id!(panel_note), panel_note(state));
                }
            }
            Page::System => _ = ui.choose(&NUMBER_BUTTONS, Some(numbers)),
            Page::Acquisition | Page::History => {}
        }
        ui.active(id!(themes_open), self.theme_palette_open);
        if self.theme_palette_open {
            for choice in Theme::ALL { ui.active(choice.entry().button, theme == choice); }
        }
        for setting in self.appearance_page.sliders() {
            let value = f64::from(*setting.field(&mut a));
            if ui.at(setting.widget()).as_slider().value() != Some(value) { ui.value(setting.widget(), value); }
        }
    }

    pub(super) fn handle_appearance(&mut self, cx: &mut Cx, actions: &Actions) {
        let s = inst(cx);
        if s.focus || s.confirm_default || s.touch_locked { return; }
        let sliders = self.panel.sliders(cx, actions);
        for (id, width) in sliders.as_slice() {
            if matches!(*id, id!(channel_trace_width) | id!(plot_trace_width)) { inst(cx).set_trace_weight(*width); }
        }
        let clicks = self.panel.clicks(cx, actions);
        if clicks.as_slice().contains(&id!(themes_open)) {
            self.theme_palette_open = !self.theme_palette_open;
            self.panel.view(cx, ids!(theme_controls)).set_scroll_pos(cx, dvec2(0., 0.));
            edit(cx);
            return;
        }
        if self.theme_palette_open {
            if clicks.as_slice().iter().any(|id| EDIT_TABS.contains(id)
                || matches!(*id, id!(themes_back) | id!(settings_close) | id!(trigger_tab) | id!(system_tab) | id!(tab_logic))) {
                self.theme_palette_open = false;
                edit(cx);
                return;
            }
            for id in clicks {
                let Some(theme) = Theme::ALL.into_iter().find(|theme| theme.entry().button == id) else { continue };
                self.report(inst(cx).set_theme(theme).map_err(|err| format!("Saving theme: {err}")));
            }
            return;
        }
        if !self.settings_system { return; }
        for &id in clicks.as_slice() {
            let next = PAGES.into_iter().find_map(|(page, _, open, back)|
                if id == open { Some(page) } else if id == back && self.appearance_page == page { page.parent() } else { None });
            let Some(next) = next else { continue };
            self.appearance_page = next;
            self.panel.view(cx, ids!(system_panel)).set_scroll_pos(cx, dvec2(0.0, 0.0));
            edit(cx);
            return;
        }
        for id in clicks { self.appearance_click(cx, id); }
        if self.appearance_page == Page::Screen {
            if let Some(show) = self.panel.check_box(cx, ids!(fps_switch)).changed(actions) {
                self.report(inst(cx).set_show_fps(show).map_err(|err| format!("Saving frame rate setting: {err}")));
            }
        }
        for (id, v) in sliders {
            let Some(setting) = self.appearance_page.sliders().iter().find(|setting| setting.widget() == id) else { continue };
            *setting.field(&mut edit(cx).appearance) = v.round().clamp(f64::from(setting.minimum()), 100.) as u8;
        }
    }

    fn appearance_click(&mut self, cx: &mut Cx, id: LiveId) {
        let s = inst(cx);
        let a = &mut s.appearance;
        match (self.appearance_page, id) {
            (Page::Waveform, id!(style_vector) | id!(style_dots)) => a.set_sample_dots(id == id!(style_dots)),
            (Page::Waveform, id!(grade_on) | id!(grade_off)) => a.set_color_grade(id == id!(grade_on)),
            (Page::Waveform, id!(grade_clear)) | (Page::Phosphor, id!(persist_clear)) => a.clear_phosphor(),
            (Page::Phosphor, id!(persist_freeze) | id!(persist_last)) => a.hold_history = id == id!(persist_freeze),
            (Page::Screen, id!(scale_on) | id!(scale_off)) => a.show_scale = id == id!(scale_on),
            (Page::Phosphor, _) => {
                let Some(mode) = choice_of(&PERSISTENCE, id) else { return };
                a.set_persistence(mode);
            }
            (Page::Plot | Page::Themes, _) => {
                let Some(grid) = choice_of(&GRIDS, id) else { return };
                a.grid = grid;
            }
            (Page::Screen, _) => {
                let result = if let Some(mode) = choice_of(&HDMI_MODE_BUTTONS, id) {
                    s.change_display(|d| d.set_output(mode))
                } else if let Some(power) = choice_of(&PANEL_BUTTONS, id) {
                    s.change_display(|d| d.set_panel(power))
                } else { return };
                return self.report(result);
            }
            (Page::System, _) => {
                let Some(on) = choice_of(&NUMBER_BUTTONS, id) else { return };
                return self.report(s.set_overlays_visible(on).map_err(|err| format!("Saving numbers setting: {err}")));
            }
            _ => return,
        }
        s.dirty = true;
    }
}

/// Each page under System: its controls, and the buttons that open and leave it.
const PAGES: [(Page, LiveId, LiveId, LiveId); 6] = [
    (Page::Plot, id!(appearance_controls), id!(appearance_toggle), id!(appearance_done)),
    (Page::Acquisition, id!(acquisition_settings), id!(acquisition_settings_open), id!(acquisition_settings_back)),
    (Page::History, id!(history_settings), id!(history_settings_open), id!(history_settings_back)),
    (Page::Phosphor, id!(persistence_controls), id!(persistence_open), id!(persistence_back)),
    (Page::Waveform, id!(wave_controls), id!(wave_open), id!(wave_back)),
    (Page::Screen, id!(screen_controls), id!(screen_open), id!(screen_back)),
];

const GRIDS: [(LiveId, Grid); 3] = [(id!(graticule_full), Grid::Full), (id!(graticule_half), Grid::Half), (id!(graticule_none), Grid::None)];

const PERSISTENCE: [(LiveId, Persistence); 10] = [
    (id!(persist_auto), Persistence::Auto), (id!(persist_min), Persistence::Minimum),
    (id!(persist_100), Persistence::Ms100), (id!(persist_200), Persistence::Ms200), (id!(persist_500), Persistence::Ms500),
    (id!(persist_1s), Persistence::S1), (id!(persist_2s), Persistence::S2), (id!(persist_5s), Persistence::S5),
    (id!(persist_10s), Persistence::S10), (id!(persist_infinite), Persistence::Infinite),
];

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn spectral_levels_stay_ordered_in_each_theme() {
        assert_eq!(Theme::default(), Theme::Unicorn);
        let luminance = |c: Vec4f| {
            let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * linear(c.x) + 0.7152 * linear(c.y) + 0.0722 * linear(c.z)
        };
        for theme in Theme::ALL {
            let levels = theme.spectrum_ramp().map(luminance);
            assert!(levels.windows(2).all(|w| if theme == Theme::Paper { w[0] > w[1] } else { w[0] < w[1] }), "{theme:?}");
        }
    }

    #[test]
    fn local_theme_round_trips_and_mirrored_choice_does_not_rewrite_it() {
        use std::fs;
        let dir=std::env::temp_dir().join(format!("dso-theme-test-{}",std::process::id()));
        let path=dir.join("theme");
        Theme::Unicorn.save(&path).unwrap();
        assert_eq!(Theme::parse(fs::read_to_string(&path).unwrap().trim()),Some(Theme::Unicorn));
        let mut state=Instrument::default();
        state.apply_peer_theme(Theme::Graphite); state.apply_peer_theme(Theme::Matrix);
        assert_eq!(state.theme,Theme::Matrix);
        assert_eq!(fs::read_to_string(&path).unwrap(),"unicorn\n");
        Theme::Matrix.save(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(),"matrix\n");
        assert_eq!(Theme::parse("third"),None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_display_settings_are_the_services_and_never_a_copy() {
        use rk3399_display::port::{OP_SET_OUTPUT, OP_SET_PANEL, OP_STATE, OP_VERSION, PORT_VERSION};
        use std::sync::atomic::{AtomicU32, Ordering};
        static BITS: AtomicU32 = AtomicU32::new(0);
        let start = DisplayState { output: HdmiOutputMode::MakepadOsDesktop, panel: PanelPower::On, panel_dark: false, monitor: true };
        BITS.store(start.to_bits(), Ordering::Relaxed);
        extern "C" fn service(op: u32, arg: u32) -> i64 {
            let mut state = DisplayState::from_bits(BITS.load(Ordering::Relaxed)).unwrap();
            match op {
                OP_VERSION => return PORT_VERSION,
                OP_STATE => return i64::from(state.to_bits()),
                OP_SET_OUTPUT => state.output = HdmiOutputMode::from_u8(arg as u8).unwrap(),
                OP_SET_PANEL => state.panel = if arg == 1 { PanelPower::Off } else { PanelPower::On },
                _ => return -1,
            }
            BITS.store(state.to_bits(), Ordering::Relaxed);
            0
        }
        let mut s = Instrument::default();
        assert!(!s.follow_display() && s.change_display(|d| d.set_panel(PanelPower::Off)).is_err(), "no service on this machine");
        s.display = DisplayPort::new(service);
        s.dirty = false;
        assert!(s.follow_display() && s.dirty && s.display_state == Some(start));
        s.change_display(|d| d.set_output(HdmiOutputMode::Scope1080p)).unwrap();
        s.change_display(|d| d.set_panel(PanelPower::Off)).unwrap();
        assert_eq!(s.display_state, Some(DisplayState { output: HdmiOutputMode::Scope1080p, panel: PanelPower::Off, ..start }));
        assert!(!s.follow_display());
        // Another app's change, or a tap on the dark screen.
        BITS.store(DisplayState { panel_dark: true, ..start }.to_bits(), Ordering::Relaxed);
        assert!(s.follow_display() && s.display_state.unwrap().panel_dark);
    }
}
