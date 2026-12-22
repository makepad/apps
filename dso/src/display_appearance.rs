use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Theme {
    Matrix, Unicorn,
    #[default]
    Graphite, Amber, Glacier, Cobalt, Ember, Lagoon, Orchid, Paper,
}

// The first two wire IDs are the original v1 boolean. Append new IDs to keep
// saved names and screen-sync packets compatible with earlier releases.
struct ThemeEntry {
    name: &'static str,
    button: &'static [LiveId],
    // Surface, grid, axis, label, readout, CH1 peak, phosphor tail.
    colors: [u32; 7],
    // Four ascending dBV stops above the plot surface. Paper grades toward ink.
    spectrum: [u32; 4],
}

const THEMES: [ThemeEntry; 10] = [
    ThemeEntry { name: "matrix", button: ids!(theme_matrix),
        colors: [0x06120dff, 0x1e3929ff, 0x426d52ff, 0x9bbda6ff, 0xe3f7e8ff, 0xdaf97aff, 0x38e583ff],
        spectrum: [0x125537ff, 0x24a15aff, 0xa1df64ff, 0xf1ffd6ff] },
    ThemeEntry { name: "unicorn", button: ids!(theme_unicorn),
        colors: [0x191127ff, 0x3e2d51ff, 0x745987ff, 0xc4acd9ff, 0xf4e9ffff, 0xffda85ff, 0xe383e8ff],
        spectrum: [0x45356fff, 0xbd56a3ff, 0xffa77bff, 0xfff4b5ff] },
    ThemeEntry { name: "graphite", button: ids!(theme_graphite),
        colors: [0x141619ff, 0x303438ff, 0x596168ff, 0xb0b8beff, 0xf0f2f4ff, 0xf4f6f8ff, 0x93a5b0ff],
        spectrum: [0x3a4149ff, 0x788792ff, 0xbac8d0ff, 0xf5fafcff] },
    ThemeEntry { name: "amber", button: ids!(theme_amber),
        colors: [0x150f05ff, 0x382a15ff, 0x725631ff, 0xcaad7fff, 0xfff1ccff, 0xffc54aff, 0xe47f1eff],
        spectrum: [0x603715ff, 0xb76d16ff, 0xf5b84aff, 0xfff4bcff] },
    ThemeEntry { name: "glacier", button: ids!(theme_glacier),
        colors: [0x0c1d29ff, 0x243d4cff, 0x436c81ff, 0xabc9d9ff, 0xecf9ffff, 0xb6f8ffff, 0x57abc9ff],
        spectrum: [0x1d527aff, 0x348fb1ff, 0x81cfddff, 0xe9fffdff] },
    ThemeEntry { name: "cobalt", button: ids!(theme_cobalt),
        colors: [0x09132cff, 0x1c3057ff, 0x425a8cff, 0xaabde4ff, 0xebf1ffff, 0xf6d566ff, 0x758fffff],
        spectrum: [0x263c84ff, 0x457bc8ff, 0x67c3edff, 0xe2f5ffff] },
    ThemeEntry { name: "ember", button: ids!(theme_ember),
        colors: [0x221210ff, 0x462823ff, 0x815248ff, 0xd2afa2ff, 0xffeee2ff, 0xff9665ff, 0xe45648ff],
        spectrum: [0x692331ff, 0xc74c32ff, 0xf69a48ff, 0xffefadff] },
    ThemeEntry { name: "lagoon", button: ids!(theme_lagoon),
        colors: [0x071d1eff, 0x183d40ff, 0x356f70ff, 0x9fc9c3ff, 0xe3fff6ff, 0x87f7c2ff, 0x27b6b7ff],
        spectrum: [0x124e60ff, 0x138d92ff, 0x67d4acff, 0xdeffbdff] },
    ThemeEntry { name: "orchid", button: ids!(theme_orchid),
        colors: [0x221321ff, 0x43273fff, 0x795071ff, 0xd0adcaff, 0xffedfdff, 0xf9abd9ff, 0xae6cddff],
        spectrum: [0x553574ff, 0xa05ca8ff, 0xe49cc5ff, 0xffe6e8ff] },
    ThemeEntry { name: "paper", button: ids!(theme_paper),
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

const NUMBER_BUTTONS: [(&[LiveId], bool); 2] = [(ids!(numbers_on), true), (ids!(numbers_off), false)];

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

/// What the scope's HDMI head shows. The words are the ones MakepadOS persists for
/// `rk3399_display::multi_head::HdmiOutputMode`, and the default is that type's default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum HdmiOutputMode {
    Off,
    Scope1080p,
    #[default]
    MakepadOsDesktop,
}

const HDMI_MODE_BUTTONS: [(&[LiveId], HdmiOutputMode); 3] = [
    (ids!(hdmi_off), HdmiOutputMode::Off),
    (ids!(hdmi_scope), HdmiOutputMode::Scope1080p),
    (ids!(hdmi_desktop), HdmiOutputMode::MakepadOsDesktop),
];

impl HdmiOutputMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::Scope1080p, Self::MakepadOsDesktop];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Scope1080p => "scope-1080p",
            Self::MakepadOsDesktop => "makepados-desktop",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.as_str() == s.trim())
    }

    /// `/cache/dho900_hdmi_mode` on MakepadOS, where the system reads it; elsewhere `hdmi-mode`
    /// beside the theme file.
    fn file() -> Option<std::path::PathBuf> {
        if cfg!(makepad_os) {
            return Some("/cache/dho900_hdmi_mode".into());
        }
        Theme::file().map(|path| path.with_file_name("hdmi-mode"))
    }

    fn read(path: &std::path::Path) -> Option<Self> {
        std::fs::read_to_string(path).ok().and_then(|s| Self::parse(&s))
    }

    pub fn load() -> Self {
        Self::file().and_then(|path| Self::read(&path)).unwrap_or_default()
    }

    /// MakepadOS writes a `/cache` file back to its store when it closes and syncs no folders,
    /// so a plain write is the whole save there.
    fn save(self, path: &std::path::Path) -> std::io::Result<()> {
        if cfg!(makepad_os) {
            return std::fs::write(path, format!("{}\n", self.as_str()));
        }
        save_preference(path, self.as_str())
    }
}

impl Instrument {
    pub(super) fn set_hdmi_mode(&mut self, mode: HdmiOutputMode) -> std::io::Result<()> {
        if self.hdmi_mode == mode {
            return Ok(());
        }
        self.hdmi_mode = mode;
        self.dirty = true;
        HdmiOutputMode::file().map_or(Ok(()), |path| mode.save(&path))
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
        vars.set_dyn_instance(cx, live_id!(theme_surface), surface);
        vars.set_dyn_instance(cx, live_id!(theme_accent), accent);
        vars.set_dyn_instance(cx, live_id!(theme_glass), glass);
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
        let theme = cx.get_global::<Instrument>().theme;
        if self.shown_theme == Some(theme) { return; }
        self.shown_theme = Some(theme);
        Self::apply_theme(cx, &self.panel);
        self.panel.redraw(cx);
    }

    pub(super) fn apply_theme(cx: &mut Cx, root: &WidgetRef) {
        let theme = cx.get_global::<Instrument>().theme;
        let p = theme.palette();
        let rgb = |v: Vec4f, w: f32| [v.x, v.y, v.z, w];
        // Glass stays dark enough for white control labels, including on Paper.
        let glass = if theme == Theme::Paper { Vec4f::from_u32(0x473e30ff) } else { p.grid };
        theme_controls(cx, root, &rgb(p.surface, 1.), &rgb(p.tail, f32::from(theme == Theme::Unicorn)), &rgb(glass, 1.));
        let shortcut = root.widget(cx, ids!(themes_open));
        if !shortcut.is_empty() {
            let mut name = root.widget(cx, theme.entry().button).text();
            if name.is_empty() {
                name = theme.name().to_owned();
                name[..1].make_ascii_uppercase();
            }
            shortcut.set_text(cx, &format!("Theme   ·   {name}"));
        }
        if root.widget(cx, theme.entry().button).is_empty() { return; }
        for choice in Theme::ALL {
            let swatch = choice.palette();
            if let Some(mut button) = root.widget(cx, choice.entry().button).borrow_mut::<Button>() {
                let vars = &mut button.draw_bg.draw_vars;
                vars.set_dyn_instance(cx, live_id!(swatch_base), &rgb(swatch.surface, 1.));
                vars.set_dyn_instance(cx, live_id!(swatch_tail), &rgb(swatch.tail, 1.));
                vars.set_dyn_instance(cx, live_id!(swatch_peak), &rgb(swatch.ch1, 1.));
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
    fn widget(self) -> &'static [LiveId] {
        match self {
            Self::Grid => ids!(grid_brightness),
            Self::Trace => ids!(trace_intensity),
            Self::Cursor => ids!(cursor_brightness),
            Self::Transparency => ids!(window_transparency),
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
            || self.sliders().iter().any(|s| panel.widget(cx, s.widget()).area().rect(cx).contains(at))
    }
}

impl App {
    pub(super) fn sync_appearance(&self, cx: &mut Cx) {
        let mut a = cx.get_global::<Instrument>().appearance;
        for (page, id) in [(Page::System, ids!(system_setup)), (Page::Plot, ids!(appearance_controls)),
            (Page::Phosphor, ids!(persistence_controls)), (Page::Screen, ids!(screen_controls)), (Page::Waveform, ids!(wave_controls)),
            (Page::Acquisition, ids!(acquisition_settings)), (Page::History, ids!(history_settings))] {
            self.panel.widget(cx, id).set_visible(cx, self.appearance_page == page);
        }
        match self.appearance_page {
            Page::Phosphor => {
                for (id, mode) in persistence_ids().into_iter().zip(crate::persistence::Persistence::ALL) {
                    highlight_button(cx, &self.panel, id, a.persistence == mode);
                }
                highlight_button(cx, &self.panel, ids!(persist_freeze), a.hold_history);
                highlight_button(cx, &self.panel, ids!(persist_last), !a.hold_history);
            }
            Page::Plot | Page::Themes => {
                for (id, mode) in grid_modes() {
                    highlight_button(cx, &self.panel, id, a.grid == mode);
                }
            }
            Page::Waveform => {
                highlight_button(cx, &self.panel, ids!(style_vector), !a.sample_dots);
                highlight_button(cx, &self.panel, ids!(style_dots), a.sample_dots);
                highlight_button(cx, &self.panel, ids!(grade_on), a.color_grade);
                highlight_button(cx, &self.panel, ids!(grade_off), !a.color_grade);
            }
            Page::Screen => {
                let show_fps = cx.get_global::<Instrument>().show_fps;
                show_input_switch(cx, &self.panel, ids!(fps_switch), Some(show_fps));
                highlight_button(cx, &self.panel, ids!(scale_on), a.show_scale);
                highlight_button(cx, &self.panel, ids!(scale_off), !a.show_scale);
                let hdmi = cx.get_global::<Instrument>().hdmi_mode;
                for (id, mode) in HDMI_MODE_BUTTONS {
                    highlight_button(cx, &self.panel, id, hdmi == mode);
                }
            }
            Page::System => {
                let visible = cx.get_global::<Instrument>().overlays_visible;
                for (id, on) in NUMBER_BUTTONS {
                    highlight_button(cx, &self.panel, id, on == visible);
                }
            }
            Page::Acquisition | Page::History => {}
        }
        highlight_button(cx, &self.panel, ids!(themes_open), self.theme_palette_open);
        if self.theme_palette_open {
            let theme = cx.get_global::<Instrument>().theme;
            for choice in Theme::ALL {
                highlight_button(cx, &self.panel, choice.entry().button, theme == choice);
            }
        }
        for setting in self.appearance_page.sliders() {
            let slider = self.panel.slider(cx, setting.widget());
            let value = f64::from(*setting.field(&mut a));
            if slider.value() != Some(value) { slider.set_value(cx, value); }
        }
    }

    pub(super) fn handle_appearance(&mut self, cx: &mut Cx, actions: &Actions) {
        let s = cx.get_global::<Instrument>();
        if s.focus || s.confirm_default || s.touch_locked { return; }
        for id in [ids!(channel_trace_width), ids!(plot_trace_width)] {
            if let Some(width) = self.panel.slider(cx, id).slided(actions) {
                cx.get_global::<Instrument>().set_trace_weight(width);
            }
        }
        if self.panel.button(cx, ids!(themes_open)).clicked(actions) {
            self.theme_palette_open = !self.theme_palette_open;
            self.panel.view(cx, ids!(theme_controls)).set_scroll_pos(cx, dvec2(0., 0.));
            cx.get_global::<Instrument>().dirty = true;
            return;
        }
        if self.theme_palette_open {
            let exits: [&[LiveId]; 5] = [ids!(themes_back), ids!(settings_close), ids!(trigger_tab), ids!(system_tab), ids!(tab_logic)];
            let leave = exits.into_iter().chain(EDIT_TABS).any(|id| self.panel.button(cx, id).clicked(actions));
            if leave {
                self.theme_palette_open = false;
                cx.get_global::<Instrument>().dirty = true;
            } else {
                for theme in Theme::ALL {
                    if self.panel.button(cx, theme.entry().button).clicked(actions) {
                        if let Err(err) = cx.get_global::<Instrument>().set_theme(theme) {
                            self.last_error = Some((Instant::now(), format!("Saving theme: {err}")));
                        }
                    }
                }
            }
            return;
        }
        if !self.settings_system { return; }
        for (page, open, back) in [
            (Page::Plot, ids!(appearance_toggle), ids!(appearance_done)),
            (Page::Acquisition, ids!(acquisition_settings_open), ids!(acquisition_settings_back)),
            (Page::History, ids!(history_settings_open), ids!(history_settings_back)),
            (Page::Phosphor, ids!(persistence_open), ids!(persistence_back)),
            (Page::Waveform, ids!(wave_open), ids!(wave_back)),
            (Page::Screen, ids!(screen_open), ids!(screen_back)),
        ] {
            let Some(parent) = page.parent() else { continue };
            let next = if self.panel.button(cx, open).clicked(actions) { page }
                else if self.appearance_page == page && self.panel.button(cx, back).clicked(actions) { parent }
                else { continue };
            self.appearance_page = next;
            self.panel.view(cx, ids!(system_panel)).set_scroll_pos(cx, dvec2(0.0, 0.0));
            cx.get_global::<Instrument>().dirty = true;
            return;
        }
        match self.appearance_page {
            Page::Plot | Page::Themes => {
                for (id, mode) in grid_modes() {
                    if self.panel.button(cx, id).clicked(actions) {
                        let s = cx.get_global::<Instrument>();
                        s.appearance.grid = mode;
                        s.dirty = true;
                    }
                }
            }
            Page::Waveform => {
                for (id, dots) in [(ids!(style_vector), false), (ids!(style_dots), true)] {
                    if self.panel.button(cx, id).clicked(actions) {
                        let s = cx.get_global::<Instrument>();
                        s.appearance.set_sample_dots(dots);
                        s.dirty = true;
                    }
                }
                for (id, on) in [(ids!(grade_on), true), (ids!(grade_off), false)] {
                    if self.panel.button(cx, id).clicked(actions) {
                        let s = cx.get_global::<Instrument>();
                        s.appearance.set_color_grade(on);
                        s.dirty = true;
                    }
                }
                if self.panel.button(cx, ids!(grade_clear)).clicked(actions) {
                    let s = cx.get_global::<Instrument>();
                    s.appearance.clear_phosphor();
                    s.dirty = true;
                }
            }
            Page::Screen => {
                if let Some(show) = self.panel.check_box(cx, ids!(fps_switch)).changed(actions) {
                    if let Err(err) = cx.get_global::<Instrument>().set_show_fps(show) {
                        self.last_error = Some((Instant::now(), format!("Saving frame rate setting: {err}")));
                    }
                }
                for (id, show) in [(ids!(scale_on), true), (ids!(scale_off), false)] {
                    if self.panel.button(cx, id).clicked(actions) {
                        let s = cx.get_global::<Instrument>();
                        s.appearance.show_scale = show;
                        s.dirty = true;
                    }
                }
                for (id, mode) in HDMI_MODE_BUTTONS {
                    if self.panel.button(cx, id).clicked(actions) {
                        if let Err(err) = cx.get_global::<Instrument>().set_hdmi_mode(mode) {
                            self.last_error = Some((Instant::now(), format!("Saving HDMI output: {err}")));
                        }
                    }
                }
            }
            Page::Phosphor => {
                for (id, mode) in persistence_ids().into_iter().zip(crate::persistence::Persistence::ALL) {
                    if self.panel.button(cx, id).clicked(actions) {
                        let s = cx.get_global::<Instrument>();
                        s.appearance.set_persistence(mode);
                        s.dirty = true;
                    }
                }
                for (id, hold) in [(ids!(persist_freeze), true), (ids!(persist_last), false)] {
                    if self.panel.button(cx, id).clicked(actions) {
                        let s = cx.get_global::<Instrument>();
                        s.appearance.hold_history = hold;
                        s.dirty = true;
                    }
                }
                if self.panel.button(cx, ids!(persist_clear)).clicked(actions) {
                    let s = cx.get_global::<Instrument>();
                    s.appearance.clear_phosphor();
                    s.dirty = true;
                }
            }
            Page::System => {
                for (id, on) in NUMBER_BUTTONS {
                    if self.panel.button(cx, id).clicked(actions) {
                        if let Err(err) = cx.get_global::<Instrument>().set_overlays_visible(on) {
                            self.last_error = Some((crate::host::Instant::now(), format!("Saving numbers setting: {err}")));
                        }
                    }
                }
            }
            Page::Acquisition | Page::History => {}
        }
        for setting in self.appearance_page.sliders() {
            if let Some(v) = self.panel.slider(cx, setting.widget()).slided(actions) {
                let s = cx.get_global::<Instrument>();
                *setting.field(&mut s.appearance) = v.round().clamp(f64::from(setting.minimum()), 100.) as u8;
                s.dirty = true;
            }
        }
    }
}

fn grid_modes() -> [(&'static [LiveId], Grid); 3] {
    [(ids!(graticule_full), Grid::Full), (ids!(graticule_half), Grid::Half), (ids!(graticule_none), Grid::None)]
}

fn persistence_ids()->[&'static [LiveId];10] {
    [ids!(persist_auto),ids!(persist_min),ids!(persist_100),ids!(persist_200),ids!(persist_500),
     ids!(persist_1s),ids!(persist_2s),ids!(persist_5s),ids!(persist_10s),ids!(persist_infinite)]
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn spectral_levels_stay_ordered_in_each_theme() {
        assert_eq!(Theme::default(), Theme::Graphite);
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
        state.apply_peer_theme(Theme::Unicorn); state.apply_peer_theme(Theme::Matrix);
        assert_eq!(fs::read_to_string(&path).unwrap(),"unicorn\n");
        Theme::Matrix.save(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(),"matrix\n");
        assert_eq!(Theme::parse("third"),None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hdmi_mode_round_trips_with_the_system_words() {
        use std::fs;
        // The words and the default are MakepadOS's own (`rk3399_display::multi_head`).
        let words = HdmiOutputMode::ALL.map(HdmiOutputMode::as_str);
        assert_eq!(words, ["off", "scope-1080p", "makepados-desktop"], "persisted words");
        assert_eq!(HdmiOutputMode::default(), HdmiOutputMode::MakepadOsDesktop, "default mode");
        assert_eq!(HdmiOutputMode::parse("Scope"), None, "partial word");

        let dir = std::env::temp_dir().join(format!("dso-hdmi-test-{}", std::process::id()));
        let path = dir.join("hdmi-mode");
        assert_eq!(HdmiOutputMode::read(&path), None, "a missing file is no mode");
        fs::create_dir_all(&dir).unwrap();
        for mode in HdmiOutputMode::ALL {
            mode.save(&path).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), format!("{}\n", mode.as_str()), "file of {mode:?}");
            assert_eq!(HdmiOutputMode::read(&path), Some(mode), "{mode:?} reads back");
        }
        fs::write(&path, "hdmi\n").unwrap();
        assert_eq!(HdmiOutputMode::read(&path), None, "an unknown word is no mode");

        let mut state = Instrument::default();
        assert_eq!(state.hdmi_mode, HdmiOutputMode::MakepadOsDesktop, "instrument default");
        state.dirty = false;
        state.set_hdmi_mode(HdmiOutputMode::MakepadOsDesktop).unwrap();
        assert!(!state.dirty, "choosing the shown mode changes nothing");
        fs::remove_dir_all(dir).unwrap();
    }
}
