//! The colours of the desktop bench, one set per theme, and the bench built in them.
use super::*;
use crate::display_appearance::Theme;

/// Names the fields and their order in the rows below.
macro_rules! desk_colors {
    ($($role:ident)*) => {
        #[derive(Clone, Copy)]
        struct DeskColors { $($role: u32),* }
        impl DeskColors {
            const fn row([$($role),*]: [u32; 21]) -> Self { Self { $($role),* } }
            fn roles(&self) -> [(LiveId, u32); 21] { [$((id!($role), self.$role)),*] }
        }
    };
}
desk_colors! {
    canvas panel bezel well key rim hover down
    ink muted dim accent chip chip_hover tile on_accent
    green amber red track veil
}

const CLASSIC: [DeskColors; 10] = [
    // Matrix
    DeskColors::row([0x07110dff, 0x111f1aff, 0x22372fff, 0x0a1611ff, 0x1e312aff, 0x2d463dff, 0x304a41ff, 0x45695cff,
        0xf1f6fcff, 0xafc8ccff, 0x839da8ff, 0x86f29aff, 0x23422cff, 0x2e5739ff, 0x182922ff, 0x07110dff,
        0x62e6b1ff, 0xffc676ff, 0xff8b86ff, 0x41505eff, 0xffffff0d]),
    // Unicorn
    DeskColors::row([0x150f22ff, 0x221b30ff, 0x382e47ff, 0x191327ff, 0x322a42ff, 0x453b56ff, 0x493e5aff, 0x645778ff,
        0xf1f6fcff, 0xbbc0d4ff, 0x8c97aeff, 0xf7a1eaff, 0x472f4eff, 0x5b3c60ff, 0x2b2339ff, 0x150f22ff,
        0x62e6b1ff, 0xffc676ff, 0xff8b86ff, 0x41505eff, 0xffffff0d]),
    // Graphite
    DeskColors::row([0x0b1016ff, 0x141e24ff, 0x24353cff, 0x0e151bff, 0x202f36ff, 0x2e444bff, 0x30474fff, 0x44656dff,
        0xf1f6fcff, 0xaec6d2ff, 0x829cacff, 0x76e1d3ff, 0x233e40ff, 0x2c5151ff, 0x1b272eff, 0x0b1016ff,
        0x62e6b1ff, 0xffc676ff, 0xff8b86ff, 0x41505eff, 0xffffff0d]),
    // Amber
    DeskColors::row([0x140f07ff, 0x211c13ff, 0x373226ff, 0x18130bff, 0x322d21ff, 0x464032ff, 0x494335ff, 0x665f4eff,
        0xf1f6fcff, 0xbcc3c7ff, 0x8d9aa4ff, 0xffc766ff, 0x48371cff, 0x5d4824ff, 0x2a251aff, 0x140f07ff,
        0x62e6b1ff, 0xffc676ff, 0xff8b86ff, 0x41505eff, 0xffffff0d]),
    // Glacier
    DeskColors::row([0x0b1823ff, 0x162532ff, 0x283c4aff, 0x0f1c28ff, 0x243744ff, 0x334a5aff, 0x364e5eff, 0x4d6b7dff,
        0xf1f6fcff, 0xb2c7d6ff, 0x859db0ff, 0xa2e9ffff, 0x2c4653ff, 0x3a5967ff, 0x1d2e3bff, 0x0b1823ff,
        0x62e6b1ff, 0xffc676ff, 0xff8b86ff, 0x41505eff, 0xffffff0d]),
    // Cobalt
    DeskColors::row([0x090f22ff, 0x131b31ff, 0x253049ff, 0x0c1327ff, 0x212b43ff, 0x303d59ff, 0x33415dff, 0x495b7cff,
        0xf1f6fcff, 0xb1c2d6ff, 0x8499b0ff, 0x93b6ffff, 0x273453ff, 0x344367ff, 0x1a243bff, 0x090f22ff,
        0x62e6b1ff, 0xffc676ff, 0xff8b86ff, 0x41505eff, 0xffffff0d]),
    // Ember
    DeskColors::row([0x1a100eff, 0x271c1aff, 0x3c2f2dff, 0x1e1412ff, 0x372b29ff, 0x4a3c3aff, 0x4d3f3dff, 0x695856ff,
        0xf1f6fcff, 0xbcc0c9ff, 0x8d97a5ff, 0xffa27cff, 0x4c3026ff, 0x613d30ff, 0x2f2322ff, 0x1a100eff,
        0x62e6b1ff, 0xffc676ff, 0xff8b86ff, 0x41505eff, 0xffffff0d]),
    // Lagoon
    DeskColors::row([0x081a1cff, 0x11272aff, 0x213d41ff, 0x0b1e21ff, 0x1d383cff, 0x2b4b50ff, 0x2d4f54ff, 0x416b72ff,
        0xf1f6fcff, 0xadc6d3ff, 0x819cadff, 0x6fe6dcff, 0x1f4746ff, 0x285958ff, 0x183033ff, 0x081a1cff,
        0x62e6b1ff, 0xffc676ff, 0xff8b86ff, 0x41505eff, 0xffffff0d]),
    // Orchid
    DeskColors::row([0x1c111bff, 0x281d29ff, 0x3d3141ff, 0x201520ff, 0x382c3bff, 0x4a3d50ff, 0x4d4054ff, 0x685972ff,
        0xf1f6fcff, 0xbac0d3ff, 0x8c97adff, 0xf5a8e0ff, 0x4c3246ff, 0x5f4058ff, 0x312533ff, 0x1c111bff,
        0x62e6b1ff, 0xffc676ff, 0xff8b86ff, 0x41505eff, 0xffffff0d]),
    // Paper
    DeskColors::row([0xe9e2cfff, 0xf8f4e8ff, 0xcac4b2ff, 0xece6d6ff, 0xe6dfccff, 0xb0a998ff, 0xdbd2baff, 0xc9bea0ff,
        0x1f1a10ff, 0x574e3cff, 0x7d735eff, 0x00645cff, 0xcfe6dfff, 0xbfdcd4ff, 0xefe9daff, 0xffffffff,
        0x0b6b42ff, 0x8a5200ff, 0xa82a25ff, 0xb9ae97ff, 0x00000010]),
];
const APERTURE: DeskColors = DeskColors::row([0xe6edf5ff, 0xf7fafdff, 0xc3cfdcff, 0xe9eff6ff, 0xe3eaf2ff, 0xa3b4c6ff, 0xd3deeaff, 0xbccbdbff,
        0x141b26ff, 0x3f5468ff, 0x6c8196ff, 0x0062aeff, 0xcfe4f6ff, 0xb9d7f0ff, 0xedf2f8ff, 0xffffffff,
        0x0b6b42ff, 0x8a5200ff, 0xa82a25ff, 0xaab9c9ff, 0x00000010]);

/// `from` moved by `parts` of 256 toward `to`, opaque.
const fn blend(from: u32, to: u32, parts: u32) -> u32 {
    let (mut color, mut shift) = (0xff, 8);
    while shift < 32 {
        let (a, b) = (from >> shift & 0xff, to >> shift & 0xff);
        color |= (a * (256 - parts) + b * parts + 128) / 256 << shift;
        shift += 8;
    }
    color
}

/// A dark theme's bench: its parts rise from the plot's surface toward the graticule's axis.
const fn dark_desk(theme: Theme) -> DeskColors {
    let [surface, axis, label, accent] = theme.desk_seeds();
    let panel = blend(surface, axis, 26);
    DeskColors {
        canvas: surface, panel, bezel: blend(surface, axis, 70), well: blend(surface, axis, 10),
        key: blend(surface, axis, 52), rim: blend(surface, axis, 100), hover: blend(surface, axis, 92), down: blend(surface, axis, 146),
        ink: 0xf1f6fcff, muted: label, dim: blend(label, panel, 84), accent,
        chip: blend(surface, accent, 52), chip_hover: blend(surface, accent, 76), tile: blend(surface, axis, 38), on_accent: surface,
        green: 0x62e6b1ff, amber: 0xffc676ff, red: 0xff8b86ff, track: 0x41505eff, veil: 0xffffff0d,
    }
}

static COLORS: [DeskColors; Theme::ALL.len()] = {
    let mut colors = [APERTURE; Theme::ALL.len()];
    let mut i = 0;
    while i < colors.len() {
        if i < CLASSIC.len() { colors[i] = CLASSIC[i]; }
        else if !Theme::ALL[i].is_light() { colors[i] = dark_desk(Theme::ALL[i]); }
        i += 1;
    }
    colors
};

fn desk_colors(theme: Theme) -> &'static DeskColors { &COLORS[theme as usize] }

const DARK_LEADS: [u32; 6] = [0x65dcffff, 0xff83bdff, 0x83bbffff, 0xffb27aff, 0x98ddccff, 0xc4a5ffff];
const LIGHT_LEADS: [u32; 6] = [0x006087ff, 0x962958ff, 0x345196ff, 0xa3430fff, 0x12695eff, 0x62409cff];

/// What a text, a tick or a key's lit face stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ink { Plain, Muted, Dim, Accent, Good, Warn, Bad, Well, Rule, Rim, Tile, Chip, Panel, OnAccent, Lead(usize) }

/// The signals after CH1 to CH4 in `Ink::Lead`.
pub(crate) const MATH: usize = 4;
pub(crate) const LOGIC: usize = 5;
pub(crate) const USB: usize = 6;

impl Ink {
    pub(crate) fn color(self, theme: Theme) -> Vec4f {
        let c = desk_colors(theme);
        Vec4f::from_u32(match self {
            Self::Plain => c.ink, Self::Muted => c.muted, Self::Dim => c.dim, Self::Accent => c.accent, Self::Good => c.green,
            Self::Warn => c.amber, Self::Bad => c.red, Self::Well => c.well, Self::Rule => c.bezel,
            Self::Rim => c.rim, Self::Tile => c.tile, Self::Chip => c.chip, Self::Panel => c.panel, Self::OnAccent => c.on_accent,
            // A theme has its own colour for the trace of CH1.
            Self::Lead(0) => return theme.palette().ch1,
            Self::Lead(n) => (if theme.is_light() { LIGHT_LEADS } else { DARK_LEADS })[n - 1],
        })
    }
}

macro_rules! splash { ($name:literal) => { (concat!("src/panels/", $name), include_str!(concat!("panels/", $name))) }; }
/// Each file uses the parts of those before it.
pub(super) const FILES: [(&str, &str); 4] = [splash!("desktop_styles.splash"), splash!("serial_ascii.splash"), splash!("desktop_shell.splash"), splash!("desktop_over.splash")];

/// Those of the text card of the touch layout, which shows without a bench.
const ASCII_FILES: usize = 2;

/// Defines the parts of `files` in a theme's colours and gives what is wrong with their source.
pub(super) fn define(vm: &mut ScriptVm, theme: Theme, files: &[(&str, &str)]) -> Vec<String> {
    let widgets = vm.module(id!(widgets));
    if !vm.value(widgets, id!(DsoDeskTable)).is_object() { desktop_widgets::script_mod(vm); serial_ascii_widget::script_mod(vm); }
    let colors = vm.new_object();
    let set = desk_colors(theme);
    for (name, value) in set.roles() { vm.set_value_def(colors, name, ScriptValue::from_color(value)); }
    // The signals stay visible through a card.
    let glass = u32::from_be_bytes({ let [r, g, b, _] = set.panel.to_be_bytes(); [r, g, b, 0xe6] });
    vm.set_value_def(colors, id_lut!(glass), ScriptValue::from_color(glass));
    // A sci-fi theme's bars, keys and cards have its shaders; style 0 keeps the plain ones.
    vm.set_value_def(colors, id_lut!(aux), ScriptValue::from_color(theme.aux_rgba()));
    vm.set_value_def(colors, id_lut!(style), f64::from(theme.shader_style()));
    let dso = vm.module(id!(dso));
    vm.set_value_def(dso, id_lut!(desk_colors), colors);
    let mut errors = Vec::new();
    for (file, source) in files {
        vm.capture_errors();
        vm.eval_transient(ScriptMod::new(env!("CARGO_MANIFEST_DIR"), "dso_desktop", file, 0, 0, source, &[]));
        errors.extend(vm.take_errors().iter().map(|error| format!("{file}: {error}")));
    }
    errors
}

/// Builds the bench in a theme's colours: its bars, and what lies over the signals.
pub(super) fn build(vm: &mut ScriptVm, theme: Theme) -> (WidgetRef, WidgetRef) {
    for error in define(vm, theme, &FILES) { error!("DSO {error}"); }
    (part(vm, id!(shell)), part(vm, id!(over)))
}

/// Builds the text card of the touch layout in a theme's colours.
pub(super) fn build_ascii(vm: &mut ScriptVm, theme: Theme) -> WidgetRef {
    for error in define(vm, theme, &FILES[..ASCII_FILES]) { error!("DSO {error}"); }
    part(vm, id!(ascii_touch))
}

fn part(vm: &mut ScriptVm, name: LiveId) -> WidgetRef {
    let dso = vm.module(id!(dso));
    let desktop = vm.value(dso, id!(desktop)).as_object().expect("the bench's parts");
    let part = vm.value(desktop, name);
    WidgetRef::script_from_value(vm, part)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(theme: Theme, name: LiveId) -> Vec4f {
        Vec4f::from_u32(desk_colors(theme).roles().into_iter().find(|role| role.0 == name).expect("a colour of the bench").1)
    }

    #[test]
    fn the_parts_are_free_of_errors_in_every_theme() {
        let (mut cx, _app) = panels::panel_app();
        for theme in Theme::ALL { assert_eq!(cx.with_vm(|vm| define(vm, theme, &FILES)), [""; 0], "{theme:?}"); }
    }

    #[test]
    fn text_stands_out_from_its_ground_in_every_theme() {
        let luminance = |c: Vec4f| {
            let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * linear(c.x) + 0.7152 * linear(c.y) + 0.0722 * linear(c.z)
        };
        let contrast = |a: Vec4f, b: Vec4f| { let (a, b) = (luminance(a), luminance(b)); (a.max(b) + 0.05) / (a.min(b) + 0.05) };
        for theme in Theme::ALL {
            let panel = role(theme, id!(panel));
            for ink in [Ink::Plain, Ink::Muted, Ink::Accent, Ink::Good, Ink::Warn, Ink::Bad].into_iter().chain((0..7).map(Ink::Lead)) {
                assert!(contrast(ink.color(theme), panel) >= 4.5, "{theme:?} {ink:?}");
            }
            // A lit key: its text on the solid accent, and the accent beside the keys that are off.
            for lit in [Ink::Accent, Ink::Good, Ink::Bad, Ink::Warn].into_iter().chain((0..7).map(Ink::Lead)) {
                assert!(contrast(role(theme, id!(on_accent)), lit.color(theme)) >= 4.5, "{theme:?} {lit:?}");
                assert!(contrast(lit.color(theme), Ink::Well.color(theme)) >= 3., "{theme:?} {lit:?}");
            }
        }
    }
}
