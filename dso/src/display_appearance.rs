use super::{panel_state::Text, *};
use makepad_widgets::makepad_script::*;

/// `mod.dso.state.appearance`: the display's settings and which page of them is up.
#[derive(ScriptState)]
pub struct AppearanceState {
    /// "system", "plot", "phosphor", "screen", "waveform", "acquisition" or "history".
    page: &'static str,
    theme: &'static str,
    theme_title: Text<Theme>,
    grid: &'static str,
    grid_brightness: u8,
    trace_intensity: u8,
    cursor_brightness: u8,
    transparency: u8,
    scale: bool,
    fps: bool,
    hdmi: &'static str,
    numbers: bool,
    dots: bool,
    grade: bool,
    persistence: &'static str,
    hold: bool,
    /// The plot takes a mouse.
    desktop: bool,
    /// A data log is being recorded. Nil where there is none.
    recording: Option<bool>,
}

/// `mod.dso.send.appearance`.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum AppearanceCmd {
    /// Shows or leaves the theme palette.
    #[pick] Palette,
    #[live(Default::default())] Theme(String),
    #[live(Default::default())] Page(String),
    #[live(Default::default())] Grid(String),
    #[live(50.0)] GridBrightness(f64),
    #[live(50.0)] TraceIntensity(f64),
    #[live(80.0)] CursorBrightness(f64),
    #[live(50.0)] Transparency(f64),
    #[live(true)] Scale(bool),
    #[live(false)] Fps(bool),
    #[live(Default::default())] Hdmi(String),
    #[live(true)] Numbers(bool),
    #[live(false)] Dots(bool),
    #[live(false)] Grade(bool),
    ClearPhosphor,
    #[live(Default::default())] Persistence(String),
    #[live(true)] Hold(bool),
}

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
    fn title(self) -> String {
        let mut title = self.name().to_owned();
        title[..1].make_ascii_uppercase();
        title
    }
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
    const ALL: [Self; 3] = [Self::Full, Self::Half, Self::None];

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

const PAGES: [Page; 7] = [Page::System, Page::Plot, Page::Phosphor, Page::Screen, Page::Waveform, Page::Acquisition, Page::History];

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
    fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Plot => "plot",
            Self::Phosphor => "phosphor",
            Self::Screen => "screen",
            Self::Waveform => "waveform",
            Self::Acquisition => "acquisition",
            Self::History => "history",
            Self::Themes => "themes",
        }
    }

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

/// Applies what `cmd` changes of the plot's look alone.
fn restyle(cmd: &AppearanceCmd, a: &mut Appearance) {
    let mut percent = |setting: Percent, value: f64| {
        *setting.field(a) = value.round().clamp(f64::from(setting.minimum()), 100.) as u8;
    };
    match *cmd {
        AppearanceCmd::GridBrightness(value) => percent(Percent::Grid, value),
        AppearanceCmd::TraceIntensity(value) => percent(Percent::Trace, value),
        AppearanceCmd::CursorBrightness(value) => percent(Percent::Cursor, value),
        AppearanceCmd::Transparency(value) => percent(Percent::Transparency, value),
        AppearanceCmd::Grid(ref name) => if let Some(grid) = Grid::ALL.into_iter().find(|grid| grid.name() == name) { a.grid = grid; },
        AppearanceCmd::Scale(on) => a.show_scale = on,
        AppearanceCmd::Dots(on) => a.set_sample_dots(on),
        AppearanceCmd::Grade(on) => a.set_color_grade(on),
        AppearanceCmd::ClearPhosphor => a.clear_phosphor(),
        AppearanceCmd::Persistence(ref name) => {
            if let Some(mode) = crate::persistence::Persistence::ALL.into_iter().find(|mode| mode.name() == name) { a.set_persistence(mode); }
        }
        AppearanceCmd::Hold(on) => a.hold_history = on,
        AppearanceCmd::Palette | AppearanceCmd::Theme(_) | AppearanceCmd::Page(_) | AppearanceCmd::Fps(_)
            | AppearanceCmd::Hdmi(_) | AppearanceCmd::Numbers(_) => {}
    }
}

impl App {
    pub(super) fn appearance_state(&self, desktop: bool, s: &Instrument) -> AppearanceState {
        let a = s.appearance;
        AppearanceState {
            page: self.appearance_page.name(),
            theme: s.theme.name(),
            theme_title: Text(s.theme, Theme::title),
            grid: a.grid.name(),
            grid_brightness: a.grid_brightness,
            trace_intensity: a.trace_intensity,
            cursor_brightness: a.cursor_brightness,
            transparency: a.transparency,
            scale: a.show_scale,
            fps: s.show_fps,
            hdmi: s.hdmi_mode.as_str(),
            numbers: s.overlays_visible,
            dots: a.sample_dots,
            grade: a.color_grade,
            persistence: a.persistence.name(),
            hold: a.hold_history,
            desktop,
            #[cfg(target_os = "macos")]
            recording: Some(self.logger.recording()),
            #[cfg(not(target_os = "macos"))]
            recording: None,
        }
    }

    pub(super) fn appearance_command(&mut self, cx: &mut Cx, cmd: &AppearanceCmd) {
        let s = cx.get_global::<Instrument>();
        if s.focus { return; }
        s.dirty = true;
        let saved = match *cmd {
            AppearanceCmd::Palette => {
                self.theme_palette_open = !self.theme_palette_open;
                self.panel.view(cx, ids!(theme_controls)).set_scroll_pos(cx, dvec2(0., 0.));
                return;
            }
            AppearanceCmd::Page(ref name) => {
                self.appearance_page = PAGES.into_iter().find(|page| page.name() == name).unwrap_or_default();
                self.panel.view(cx, ids!(system_panel)).set_scroll_pos(cx, dvec2(0., 0.));
                return;
            }
            AppearanceCmd::Theme(ref name) => Theme::parse(name).map(|theme| ("theme", s.set_theme(theme))),
            AppearanceCmd::Fps(on) => Some(("frame rate setting", s.set_show_fps(on))),
            AppearanceCmd::Hdmi(ref name) => HdmiOutputMode::parse(name).map(|mode| ("HDMI output", s.set_hdmi_mode(mode))),
            AppearanceCmd::Numbers(on) => Some(("numbers setting", s.set_overlays_visible(on))),
            _ => { restyle(cmd, &mut s.appearance); None }
        };
        if let Some((setting, Err(error))) = saved { self.report(Err(format!("Saving {setting}: {error}"))); }
    }
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn a_command_restyles_the_plot_within_each_settings_range() {
        use AppearanceCmd as C;
        let mut a = Appearance::default();
        for cmd in [C::GridBrightness(-4.), C::TraceIntensity(0.), C::CursorBrightness(140.), C::Transparency(24.6), C::Grid("half".into()), C::Scale(false), C::Hold(false)] {
            restyle(&cmd, &mut a);
        }
        assert_eq!((a.grid_brightness, a.trace_intensity, a.cursor_brightness, a.transparency), (0, 1, 100, 25));
        assert_eq!((a.grid, a.show_scale, a.hold_history, a.phosphor_epoch), (Grid::Half, false, false, 0));
        for (cmd, epoch) in [(C::Dots(true), 1), (C::Dots(true), 1), (C::Grade(true), 2), (C::Persistence("2s".into()), 3), (C::Persistence("3s".into()), 3), (C::ClearPhosphor, 4)] {
            restyle(&cmd, &mut a);
            assert_eq!(a.phosphor_epoch, epoch, "{cmd:?}");
        }
        assert_eq!(a.persistence.name(), "2s");
        restyle(&C::Grid("no such grid".into()), &mut a);
        assert_eq!(a.grid, Grid::Half);
    }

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
