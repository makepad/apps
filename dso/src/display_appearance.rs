use super::*;
use crate::persistence::Persistence;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Theme {
    Matrix,
    #[default]
    Unicorn,
    Graphite, Amber, Glacier, Cobalt, Ember, Lagoon, Orchid, Paper,
    Enterprise, Tactical, Holodeck, Klingon,
    Oblivion, Rocinante, Tron, Stark,
    Nostromo, Spinner, Nixie, Vault,
    Magi, Akira, Cyberbrain, Gundam,
    Aperture, Ornithopter, Sonar, Quantum,
}

/// The tabs of the theme picker. The themes of all but the first have shaders of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ThemeCategory {
    #[default]
    Classic,
    Bridge, Hud, Retro, Mecha, Exotic,
}

impl ThemeCategory {
    fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Bridge => "Bridge",
            Self::Hud => "HUD",
            Self::Retro => "Retro",
            Self::Mecha => "Mecha",
            Self::Exotic => "Exotic",
        }
    }
}

/// Each category's tab and the themes it shows.
const THEME_CATEGORIES: [(LiveId, ThemeCategory); 6] = [
    (id!(theme_cat_classic), ThemeCategory::Classic), (id!(theme_cat_bridge), ThemeCategory::Bridge),
    (id!(theme_cat_hud), ThemeCategory::Hud), (id!(theme_cat_retro), ThemeCategory::Retro),
    (id!(theme_cat_mecha), ThemeCategory::Mecha), (id!(theme_cat_exotic), ThemeCategory::Exotic),
];
const THEME_GROUPS: [(LiveId, ThemeCategory); 6] = [
    (id!(theme_group_classic), ThemeCategory::Classic), (id!(theme_group_bridge), ThemeCategory::Bridge),
    (id!(theme_group_hud), ThemeCategory::Hud), (id!(theme_group_retro), ThemeCategory::Retro),
    (id!(theme_group_mecha), ThemeCategory::Mecha), (id!(theme_group_exotic), ThemeCategory::Exotic),
];

// The first two wire IDs are the original v1 boolean. Append new IDs to keep
// saved names and screen-sync packets compatible with earlier releases.
struct ThemeEntry {
    name: &'static str,
    label: &'static str,
    button: LiveId,
    // Surface, grid, axis, label, readout, CH1 peak, phosphor tail.
    colors: [u32; 7],
    // Four ascending dBV stops above the plot surface. The light themes grade toward ink.
    spectrum: [u32; 4],
    // The face of the selected choices.
    selected: u32,
    // The second colour of the panels and keys of a sci-fi theme.
    aux: u32,
}

const THEMES: [ThemeEntry; 30] = [
    ThemeEntry { name: "matrix", label: "Matrix", button: id!(theme_matrix),
        colors: [0x06120dff, 0x1e3929ff, 0x426d52ff, 0x9bbda6ff, 0xe3f7e8ff, 0xdaf97aff, 0x38e583ff],
        spectrum: [0x114432ff, 0x239c64ff, 0xa8e876ff, 0xf3ffe4ff], selected: 0x86f29aff, aux: 0x38e583ff },
    ThemeEntry { name: "unicorn", label: "Unicorn", button: id!(theme_unicorn),
        colors: [0x191127ff, 0x3e2d51ff, 0x745987ff, 0xc4acd9ff, 0xf4e9ffff, 0xffda85ff, 0xe383e8ff],
        spectrum: [0x47357aff, 0xc250afff, 0xffab75ff, 0xfff6d2ff], selected: 0xf7a1eaff, aux: 0xe383e8ff },
    ThemeEntry { name: "graphite", label: "Graphite", button: id!(theme_graphite),
        colors: [0x141619ff, 0x303438ff, 0x596168ff, 0xb0b8beff, 0xf0f2f4ff, 0xf4f6f8ff, 0x93a5b0ff],
        spectrum: [0x183e62ff, 0x21b3abff, 0xffc653ff, 0xfffdf6ff], selected: 0x76e1d3ff, aux: 0x93a5b0ff },
    ThemeEntry { name: "amber", label: "Amber", button: id!(theme_amber),
        colors: [0x150f05ff, 0x382a15ff, 0x725631ff, 0xcaad7fff, 0xfff1ccff, 0xffc54aff, 0xe47f1eff],
        spectrum: [0x542915ff, 0xac591cff, 0xffb339ff, 0xfff8cdff], selected: 0xffc766ff, aux: 0xe47f1eff },
    ThemeEntry { name: "glacier", label: "Glacier", button: id!(theme_glacier),
        colors: [0x0c1d29ff, 0x243d4cff, 0x436c81ff, 0xabc9d9ff, 0xecf9ffff, 0xb6f8ffff, 0x57abc9ff],
        spectrum: [0x17436cff, 0x2e91b6ff, 0x6ee3dbff, 0xf2fffcff], selected: 0xa2e9ffff, aux: 0x57abc9ff },
    ThemeEntry { name: "cobalt", label: "Cobalt", button: id!(theme_cobalt),
        colors: [0x09132cff, 0x1c3057ff, 0x425a8cff, 0xaabde4ff, 0xebf1ffff, 0xf6d566ff, 0x758fffff],
        spectrum: [0x213880ff, 0x536dddff, 0x64d1faff, 0xeffaffff], selected: 0x93b6ffff, aux: 0x758fffff },
    ThemeEntry { name: "ember", label: "Ember", button: id!(theme_ember),
        colors: [0x221210ff, 0x462823ff, 0x815248ff, 0xd2afa2ff, 0xffeee2ff, 0xff9665ff, 0xe45648ff],
        spectrum: [0x622044ff, 0xc74244ff, 0xff9d41ff, 0xfff4bbff], selected: 0xffa27cff, aux: 0xe45648ff },
    ThemeEntry { name: "lagoon", label: "Lagoon", button: id!(theme_lagoon),
        colors: [0x071d1eff, 0x183d40ff, 0x356f70ff, 0x9fc9c3ff, 0xe3fff6ff, 0x87f7c2ff, 0x27b6b7ff],
        spectrum: [0x123f58ff, 0x068d98ff, 0x66dfa7ff, 0xf5ffc2ff], selected: 0x6fe6dcff, aux: 0x27b6b7ff },
    ThemeEntry { name: "orchid", label: "Orchid", button: id!(theme_orchid),
        colors: [0x221321ff, 0x43273fff, 0x795071ff, 0xd0adcaff, 0xffedfdff, 0xf9abd9ff, 0xae6cddff],
        spectrum: [0x512f76ff, 0xa257baff, 0xff9fbfff, 0xfff2edff], selected: 0xf5a8e0ff, aux: 0xae6cddff },
    ThemeEntry { name: "paper", label: "Paper", button: id!(theme_paper),
        colors: [0xfbf8eeff, 0xd5cebcff, 0xa99e87ff, 0x534d40ff, 0x29251dff, 0x815000ff, 0xb46c40ff],
        spectrum: [0xabd2c8ff, 0x0f8183ff, 0x2b4978ff, 0x291843ff], selected: 0x0a7a70ff, aux: 0xb46c40ff },
    ThemeEntry { name: "enterprise", label: "Enterprise", button: id!(theme_enterprise),
        colors: [0x080a16ff, 0x2c3664ff, 0x5a70b4ff, 0xafbfe8ff, 0xf0f3ffff, 0xffc98aff, 0x7aa8ffff],
        spectrum: [0x2a2f78ff, 0xb0508fff, 0xff9f43ff, 0xffe9c4ff], selected: 0xffa64fff, aux: 0x7aa8ffff },
    ThemeEntry { name: "tactical", label: "Tactical", button: id!(theme_tactical),
        colors: [0x10060bff, 0x4a1f2bff, 0x8c3a48ff, 0xdfa9abff, 0xffecebff, 0xffc76aff, 0xff3d5aff],
        spectrum: [0x5a1430ff, 0xc22c48ff, 0xff8a5aff, 0xffeccbff], selected: 0xff8c7dff, aux: 0xff3d5aff },
    ThemeEntry { name: "holodeck", label: "Holodeck", button: id!(theme_holodeck),
        colors: [0x070709ff, 0x3d341cff, 0x7d6c38ff, 0xd3c193ff, 0xfff6dcff, 0xffe08aff, 0x56e4ffff],
        spectrum: [0x1c3c5cff, 0x2f93a8ff, 0xffd054ff, 0xfff6d8ff], selected: 0xffd054ff, aux: 0x56e4ffff },
    ThemeEntry { name: "klingon", label: "Klingon", button: id!(theme_klingon),
        colors: [0x0c0d10ff, 0x3a2a26ff, 0x7c4636ff, 0xd0b2a2ff, 0xffeee4ff, 0x7df7aeff, 0xe8452aff],
        spectrum: [0x4a1a1cff, 0xa8381fff, 0xff9a52ff, 0xffeec4ff], selected: 0xff9a70ff, aux: 0xff3a24ff },
    ThemeEntry { name: "oblivion", label: "Oblivion", button: id!(theme_oblivion),
        colors: [0x070c14ff, 0x22384aff, 0x4f7d94ff, 0xa9c7d6ff, 0xf2faffff, 0xfff2c4ff, 0x4fe8ffff],
        spectrum: [0x143c5cff, 0x2a8cb0ff, 0x8fe6f6ff, 0xf4fdffff], selected: 0xa8f2ffff, aux: 0xf2faffff },
    ThemeEntry { name: "rocinante", label: "Rocinante", button: id!(theme_rocinante),
        colors: [0x0b0e12ff, 0x2f3a42ff, 0x5f7480ff, 0xb0c2ccff, 0xf0f6faff, 0xffb27aff, 0x38d6c4ff],
        spectrum: [0x1c3f4cff, 0x2c8f8aff, 0xffa05cff, 0xfff0d8ff], selected: 0xffa05cff, aux: 0xff6a1cff },
    ThemeEntry { name: "tron", label: "Tron", button: id!(theme_tron),
        colors: [0x03050aff, 0x0d3644ff, 0x1a8296ff, 0x93d3deff, 0xe6fcffff, 0xffb25cff, 0x00ecffff],
        spectrum: [0x0a3a5cff, 0x087fa8ff, 0x35e4f5ff, 0xeafeffff], selected: 0x2ceeffff, aux: 0xff7b1cff },
    ThemeEntry { name: "stark", label: "Stark", button: id!(theme_stark),
        colors: [0x060a16ff, 0x1d3558ff, 0x3f72a0ff, 0xa6c8e4ff, 0xeaf7ffff, 0xffd778ff, 0x52d8ffff],
        spectrum: [0x143a70ff, 0x2d7cc0ff, 0xffc957ff, 0xfff3ccff], selected: 0x6fdcffff, aux: 0xffc957ff },
    ThemeEntry { name: "nostromo", label: "Nostromo", button: id!(theme_nostromo),
        colors: [0x040a05ff, 0x17402aff, 0x2f7a4aff, 0x8fcfa4ff, 0xdcffe8ff, 0xa6ffbeff, 0x55ff8cff],
        spectrum: [0x0f4424ff, 0x1f8a48ff, 0x8af08cff, 0xf2ffe0ff], selected: 0x66ff98ff, aux: 0xffda76ff },
    ThemeEntry { name: "spinner", label: "Spinner", button: id!(theme_spinner),
        colors: [0x0b0b16ff, 0x36305aff, 0x6c5c94ff, 0xbfb8dcff, 0xfbeeffff, 0xffb27aff, 0xff528fff],
        spectrum: [0x3a2470ff, 0xb03a80ff, 0xff9f52ff, 0xffeecaff], selected: 0xffa358ff, aux: 0xff528fff },
    ThemeEntry { name: "nixie", label: "Nixie", button: id!(theme_nixie),
        colors: [0x120a06ff, 0x4a2c1aff, 0x8c5630ff, 0xdcb08aff, 0xffeeddff, 0xffb070ff, 0xff6d1fff],
        spectrum: [0x5a2410ff, 0xb04a18ff, 0xff9a4aff, 0xffefccff], selected: 0xffa866ff, aux: 0xff6d1fff },
    ThemeEntry { name: "vault", label: "Vault", button: id!(theme_vault),
        colors: [0x130c03ff, 0x4a3412ff, 0x8a6424ff, 0xd8b878ff, 0xfff0ccff, 0xffd070ff, 0xffb830ff],
        spectrum: [0x54300cff, 0xa8680fff, 0xffc040ff, 0xfff6ccff], selected: 0xffc753ff, aux: 0xff8858ff },
    ThemeEntry { name: "magi", label: "MAGI", button: id!(theme_magi),
        colors: [0x0a0708ff, 0x462a18ff, 0x8a4a20ff, 0xe0b08cff, 0xffefe2ff, 0x8dff98ff, 0xff7a1aff],
        spectrum: [0x4a1a2aff, 0xb03a1cff, 0xff9d4dff, 0xfff0c8ff], selected: 0xff9d4dff, aux: 0xff2a44ff },
    ThemeEntry { name: "akira", label: "Akira", button: id!(theme_akira),
        colors: [0x08090fff, 0x332c3eff, 0x74505fff, 0xc9b8c4ff, 0xfbf0f4ff, 0xffd24cff, 0xff385cff],
        spectrum: [0x4a1450ff, 0xc02450ff, 0xff8f8fff, 0xfff0e0ff], selected: 0xff9292ff, aux: 0xff1f44ff },
    ThemeEntry { name: "cyberbrain", label: "Cyberbrain", button: id!(theme_cyberbrain),
        colors: [0x040d0cff, 0x14403aff, 0x2a8070ff, 0x94cfc0ff, 0xe2fff6ff, 0xa4ffe4ff, 0x38f0c0ff],
        spectrum: [0x0c3f4aff, 0x148a84ff, 0x58ecb0ff, 0xf0fff0ff], selected: 0x54f2c8ff, aux: 0x93edffff },
    ThemeEntry { name: "gundam", label: "Gundam", button: id!(theme_gundam),
        colors: [0x060b13ff, 0x22395cff, 0x4a74a8ff, 0xaac6e4ff, 0xeef6ffff, 0xffd98aff, 0x4be4ffff],
        spectrum: [0x1a3a78ff, 0x3474ccff, 0x5ee0ffff, 0xf2fcffff], selected: 0x66e6ffff, aux: 0xffca68ff },
    ThemeEntry { name: "aperture", label: "Aperture", button: id!(theme_aperture),
        colors: [0xf4f7fbff, 0xcdd8e4ff, 0x8fa4b8ff, 0x394f64ff, 0x141b26ff, 0x865400ff, 0x5a94c8ff],
        spectrum: [0xb5d4eaff, 0x2a86c0ff, 0x1f4a80ff, 0x14203cff], selected: 0x0068b8ff, aux: 0xff7614ff },
    ThemeEntry { name: "ornithopter", label: "Ornithopter", button: id!(theme_ornithopter),
        colors: [0x140f0aff, 0x46351fff, 0x8a6a3aff, 0xdcc294ff, 0xfff0d4ff, 0xffd27cff, 0xd8a657ff],
        spectrum: [0x1c3c58ff, 0x2c80a8ff, 0xf0b860ff, 0xfff4d4ff], selected: 0x8cd6ffff, aux: 0xd8a657ff },
    ThemeEntry { name: "sonar", label: "Sonar", button: id!(theme_sonar),
        colors: [0x030b12ff, 0x123c48ff, 0x2a7480ff, 0x95c4ccff, 0xe2faf7ff, 0xb0ffe6ff, 0x44f2c8ff],
        spectrum: [0x0c3a50ff, 0x14808cff, 0x5ce8b8ff, 0xf4ffe4ff], selected: 0x44f2c8ff, aux: 0xffae38ff },
    ThemeEntry { name: "quantum", label: "Quantum", button: id!(theme_quantum),
        colors: [0x0a0716ff, 0x34265cff, 0x6a52a4ff, 0xc2b4e6ff, 0xf6f0ffff, 0xffe08cff, 0xff7ebcff],
        spectrum: [0x3a2a84ff, 0x9a48c0ff, 0xff8cc4ff, 0xfff0faff], selected: 0xc6b2ffff, aux: 0xff7ebcff },
];

impl Theme {
    pub const ALL: [Self; 30] = [Self::Matrix, Self::Unicorn, Self::Graphite, Self::Amber,
        Self::Glacier, Self::Cobalt, Self::Ember, Self::Lagoon, Self::Orchid, Self::Paper,
        Self::Enterprise, Self::Tactical, Self::Holodeck, Self::Klingon,
        Self::Oblivion, Self::Rocinante, Self::Tron, Self::Stark,
        Self::Nostromo, Self::Spinner, Self::Nixie, Self::Vault,
        Self::Magi, Self::Akira, Self::Cyberbrain, Self::Gundam,
        Self::Aperture, Self::Ornithopter, Self::Sonar, Self::Quantum];

    fn entry(self) -> &'static ThemeEntry { &THEMES[self as usize] }
    pub fn name(self) -> &'static str { self.entry().name }
    pub(crate) fn display_name(self) -> &'static str { self.entry().label }
    /// Whether the signals lie on a light ground, in dark ink.
    pub(crate) const fn is_light(self) -> bool { matches!(self, Self::Paper | Self::Aperture) }
    /// The theme's branch of the sci-fi shaders, from 1; 0 for the classic look.
    pub(crate) fn shader_style(self) -> u8 { (self as u8).saturating_sub(Self::Paper as u8) }
    pub(crate) fn category(self) -> ThemeCategory {
        match self.shader_style() {
            0 => ThemeCategory::Classic,
            1..=4 => ThemeCategory::Bridge,
            5..=8 => ThemeCategory::Hud,
            9..=12 => ThemeCategory::Retro,
            13..=16 => ThemeCategory::Mecha,
            _ => ThemeCategory::Exotic,
        }
    }
    pub(crate) fn aux_rgba(self) -> u32 { self.entry().aux }
    pub(crate) fn aux_color(self) -> Vec4f { Vec4f::from_u32(self.aux_rgba()) }
    /// What the bench derives the colours of its parts from: surface, axis, label and selected face.
    pub(crate) const fn desk_seeds(self) -> [u32; 4] {
        let ThemeEntry { colors, selected, .. } = &THEMES[self as usize];
        [colors[0], colors[2], colors[3], *selected]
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

    pub fn spectrum_comparison(self) -> Vec4f {
        Vec4f::from_u32(match self {
            Self::Paper => 0x006f69ff,
            Self::Aperture => 0xa84300ff,
            Self::Matrix | Self::Glacier | Self::Cobalt | Self::Lagoon | Self::Oblivion | Self::Tron
                | Self::Nostromo | Self::Cyberbrain | Self::Gundam | Self::Sonar => 0xffad81ff,
            _ => 0x5be4dcff,
        })
    }

    pub fn prism_grid(column: usize) -> Vec4f {
        // Low-luminance spectral tints retain the grid's contrast under all four channel colors.
        const INKS:[u32;11]=[0x294953ff,0x30495eff,0x394562ff,0x484265ff,0x554164ff,0x694d79ff,
            0x5b3c59ff,0x603e52ff,0x60444bff,0x594a42ff,0x4d5041ff];
        Vec4f::from_u32(INKS[column.min(10)])
    }
    /// Unit tests keep their preferences in memory.
    fn file() -> Option<std::path::PathBuf> { if cfg!(test) { None } else { Self::file_in(|name| std::env::var_os(name)) } }

    /// The theme's preference file; the other preferences lie beside it.
    fn file_in(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<std::path::PathBuf> {
        use std::path::PathBuf;
        if let Some(p)=var("MAKEPAD_DSO_THEME_FILE") { return (!p.is_empty()).then(|| p.into()); }
        // A test home takes the place of the user's own on every platform.
        let test_home = var("MAKEPAD_TEST_HOME").map(PathBuf::from).filter(|home| home.is_absolute());
        if test_home.is_none() && cfg!(target_os="linux") && var("MAKEPAD").is_some_and(|v| v=="linux_direct") {
            return Some("/tmp/dso-home/preferences/theme".into());
        }
        let home = test_home.clone().or_else(|| var("HOME").map(PathBuf::from));
        if cfg!(target_os="macos") {
            return home.map(|home| home.join("Library/Application Support/Makepad DSO/theme"));
        }
        var("XDG_CONFIG_HOME").filter(|_| test_home.is_none()).map(PathBuf::from).or_else(|| home.map(|h|h.join(".config")))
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

const UI_MODE_FILE: &str = "ui-mode";
const VIEWER_UI_MODE_FILE: &str = "viewer-ui-mode";

fn ui_mode_file(viewer: bool) -> &'static str {
    if cfg!(makepad_os) && viewer { VIEWER_UI_MODE_FILE } else { UI_MODE_FILE }
}

pub(super) fn load_ui_mode(viewer: bool) -> UiMode {
    Theme::file().map_or_else(Default::default, |theme| read_ui_mode_named(&theme, ui_mode_file(viewer)))
}

fn read_ui_mode_named(theme: &std::path::Path, file: &str) -> UiMode {
    std::fs::read_to_string(theme.with_file_name(file)).ok().and_then(|value| UiMode::parse(&value)).unwrap_or_default()
}

#[cfg(test)]
fn read_ui_mode(theme: &std::path::Path) -> UiMode { read_ui_mode_named(theme, UI_MODE_FILE) }

fn write_ui_mode_named(theme: &std::path::Path, file: &str, mode: UiMode) -> std::io::Result<()> {
    save_preference(&theme.with_file_name(file), mode.name())
}

#[cfg(test)]
fn write_ui_mode(theme: &std::path::Path, mode: UiMode) -> std::io::Result<()> {
    write_ui_mode_named(theme, UI_MODE_FILE, mode)
}

const UI_MODE_BUTTONS: [(LiveId, UiMode); 3] =
    [(id!(ui_mode_auto), UiMode::Auto), (id!(ui_mode_desktop), UiMode::Desktop), (id!(ui_mode_touch), UiMode::Touch)];

impl Instrument {
    /// The layout changes with the next tick, and stays changed after a restart.
    pub(super) fn set_ui_mode(&mut self, mode: UiMode) -> std::io::Result<()> {
        self.dirty |= self.ui_mode != mode;
        self.ui_mode = mode;
        let file = ui_mode_file(self.viewer);
        Theme::file().map_or(Ok(()), |theme| write_ui_mode_named(&theme, file, mode))
    }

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
const FPS_BUTTONS: [(LiveId, bool); 2] = [(id!(fps_on), true), (id!(fps_off), false)];
const SYNC_BUTTONS: [(LiveId, bool); 2] = [(id!(screen_sync_on), true), (id!(screen_sync_off), false)];

fn sync_note(on: bool, connected: bool) -> &'static str {
    match (on, connected) {
        (false, _) => "Each screen on its own",
        (true, true) => "Another screen follows",
        (true, false) => "No other screen yet",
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

pub(super) fn load_swipe_sets() -> [SwipeSet; 4] {
    swipe_set::parse_all(&Theme::file().and_then(|path| std::fs::read_to_string(path.with_file_name("swipe-sets")).ok()).unwrap_or_default())
}

pub(super) fn save_swipe_sets(sets: &[SwipeSet; 4]) -> std::io::Result<()> {
    if let Some(path) = Theme::file() {
        save_preference(&path.with_file_name("swipe-sets"), &swipe_set::print_all(sets))?;
    }
    Ok(())
}

/// What the probes measure, by channel.
pub(super) fn load_probes() -> String {
    Theme::file().and_then(|path| std::fs::read_to_string(path.with_file_name("probes")).ok()).unwrap_or_default()
}

pub(super) fn save_probes(probes: &str) -> std::io::Result<()> {
    Theme::file().map_or(Ok(()), |path| save_preference(&path.with_file_name("probes"), probes))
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
        // SAFETY: this name is registered only for a function of this type (relax_host's dho900_bridge).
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
    pub(super) fn change_display(&mut self, change: impl FnOnce(&DisplayPort) -> bool) -> Result<(), String> {
        let taken = self.display.is_some_and(|d| change(&d));
        self.follow_display();
        if taken { Ok(()) } else { Err("The scope did not take the display setting".into()) }
    }
}

/// What the page says about the built-in screen.
pub(super) fn panel_note(state: DisplayState) -> &'static str {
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
    /// The glass of the controls and the face of the selected ones. The latter's alpha marks the
    /// rainbow theme.
    pub(crate) fn control_colors(self) -> (Vec4f, Vec4f) {
        // Glass stays dark enough for white control labels, including on the light themes.
        let glass = match self {
            Self::Paper => Vec4f::from_u32(0x473e30ff),
            Self::Aperture => Vec4f::from_u32(0x2d3b4aff),
            _ => self.palette().grid,
        };
        let accent = Vec4f::from_u32(self.entry().selected);
        (vec4(glass.x, glass.y, glass.z, 1.), vec4(accent.x, accent.y, accent.z, f32::from(self == Theme::Unicorn)))
    }

    /// Whether text on a selected control is white. The light themes' accents are deep, the others are bright.
    pub(crate) fn light_ink(self) -> bool { self.is_light() }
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

/// What a theme gives each control's shader.
struct ControlSkin {
    surface: [f32; 4],
    accent: [f32; 4],
    glass: [f32; 4],
    aux: [f32; 4],
    style: [f32; 1],
    light_ink: [f32; 1],
}

impl ControlSkin {
    fn new(theme: Theme) -> Self {
        let (glass, accent) = theme.control_colors();
        Self { surface: opaque(theme.palette().surface), accent: [accent.x, accent.y, accent.z, accent.w], glass: opaque(glass),
            aux: opaque(theme.aux_color()), style: [f32::from(theme.shader_style())], light_ink: [f32::from(theme.light_ink())] }
    }
}

fn opaque(v: Vec4f) -> [f32; 4] { [v.x, v.y, v.z, 1.] }

// Only update instances when the panel or the selected theme changes.
fn theme_controls(cx: &mut Cx, widget: &WidgetRef, skin: &ControlSkin) {
    let ControlSkin { surface, accent, glass, aux, style, light_ink } = skin;
    let apply = |vars: &mut DrawVars| {
        vars.set_dyn_instance(cx, id!(theme_surface), surface);
        vars.set_dyn_instance(cx, id!(theme_accent), accent);
        vars.set_dyn_instance(cx, id!(theme_glass), glass);
        vars.set_dyn_instance(cx, id!(theme_aux), aux);
        vars.set_dyn_instance(cx, id!(theme_style), style);
    };
    if let Some(mut button) = widget.borrow_mut::<Button>() {
        apply(&mut button.draw_bg.draw_vars);
        button.draw_text.draw_vars.set_dyn_instance(cx, id!(light_ink), light_ink);
        if button.draw_icon.svg.is_some() {
            button.draw_icon.draw_vars.set_dyn_instance(cx, id!(light_ink), light_ink);
        }
    } else if let Some(mut view) = widget.borrow_mut::<View>() {
        apply(&mut view.draw_bg.draw_vars);
    }
    widget.children(&mut |_, child| theme_controls(cx, &child, skin));
}

impl App {
    pub(super) fn sync_theme(&mut self, cx: &mut Cx) {
        let theme = inst(cx).theme;
        if self.shown_theme == Some(theme) { return; }
        self.shown_theme = Some(theme);
        self.theme_category = theme.category();
        Self::apply_theme(cx, &self.panel);
        self.panel.redraw(cx);
    }

    pub(super) fn apply_theme(cx: &mut Cx, root: &WidgetRef) {
        let theme = inst(cx).theme;
        theme_controls(cx, root, &ControlSkin::new(theme));
        if root.widget(cx, &[theme.entry().button]).is_empty() { return; }
        for choice in Theme::ALL {
            // A sci-fi theme's tile shows its panel and a lit key, a classic one its signals. A light
            // theme's panel is the white of its display, not the dark glass of its controls.
            let (swatch, scifi) = (choice.palette(), choice.shader_style() > 0);
            let [base, tail] = if scifi {
                let (glass, accent) = choice.control_colors();
                let dark = |c: f32| c * 0.52 + 0.01;
                [if choice.is_light() { swatch.surface } else { vec4(dark(glass.x), dark(glass.y), dark(glass.z), 1.) }, accent]
            } else { [swatch.surface, swatch.tail] };
            if let Some(mut button) = root.widget(cx, &[choice.entry().button]).borrow_mut::<Button>() {
                let vars = &mut button.draw_bg.draw_vars;
                vars.set_dyn_instance(cx, id!(swatch_base), &opaque(base));
                vars.set_dyn_instance(cx, id!(swatch_tail), &opaque(tail));
                vars.set_dyn_instance(cx, id!(swatch_aux), &opaque(choice.aux_color()));
                vars.set_dyn_instance(cx, id!(swatch_style), &[f32::from(choice.shader_style())]);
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
        Self { grid: Grid::Full, grid_brightness: 50, trace_intensity: 50, cursor_brightness: 80, transparency: 0,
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
    Screen,
    Waveform,
    Acquisition,
    History,
    Wifi,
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
    /// The name of a page below System.
    pub(super) fn title(self) -> Option<&'static str> {
        Some(match self {
            Self::System => return None,
            Self::Screen => "Displays & HDMI",
            Self::Waveform => "Waveform & phosphor",
            Self::Acquisition => "Acquisition",
            Self::History => "History & cursors",
            Self::Wifi => "Wi-Fi",
        })
    }

    fn sliders(self) -> &'static [Percent] {
        match self {
            Self::Waveform => &[Percent::Grid, Percent::Trace],
            Self::Screen => &[Percent::Cursor, Percent::Transparency],
            _ => &[],
        }
    }

    pub fn on_slider(self, cx: &mut Cx, panel: &WidgetRef, at: Vec2d) -> bool {
        self == Self::Waveform && panel.widget(cx, ids!(plot_trace_width)).area().rect(cx).contains(at)
            || self.sliders().iter().any(|s| panel.widget(cx, &[s.widget()]).area().rect(cx).contains(at))
    }
}

impl App {
    pub(super) fn sync_appearance(&self, cx: &mut Cx) {
        let s = inst(cx);
        let mut a = s.appearance;
        let (ui_mode, show_fps, display, numbers, theme, sync) = (s.ui_mode, s.show_fps, s.display_state, s.overlays_visible, s.theme, s.screen_sync_enabled);
        let (link, running) = (s.network.link_active(), s.trigger().map(|t| t.status != TriggerStatus::Stopped));
        let generating = s.snapshot.as_ref().and_then(|v| v.setup.generator).map(|g| g.on);
        match self.appearance_page {
            Page::System => self.show_wifi_tile(cx),
            Page::Wifi => self.show_wifi(cx),
            _ => {}
        }
        let ui = &mut self.panel.ui(cx);
        ui.show(id!(system_setup), self.appearance_page == Page::System);
        for (page, controls, _) in PAGES { ui.show(controls, self.appearance_page == page); }
        match self.appearance_page {
            Page::System => {
                ui.show(id!(theme_controls), true)
                    .choose(&THEME_CATEGORIES, Some(self.theme_category))
                    .text(id!(theme_name), format_args!("{} · {}", theme.display_name(), theme.category().label()))
                    .choose(&GRIDS, Some(a.grid))
                    .choose(&UI_MODE_BUTTONS, Some(ui_mode))
                    .choose(&FPS_BUTTONS, Some(show_fps))
                    .choose(&NUMBER_BUTTONS, Some(numbers))
                    .choose(&SYNC_BUTTONS, Some(sync))
                    .text(id!(screen_sync_state), sync_note(sync, screen_link::connected()));
                for (group, category) in THEME_GROUPS { ui.show(group, category == self.theme_category); }
                for choice in Theme::ALL { ui.active(choice.entry().button, theme == choice); }
                ui.text(id!(tool_remote), if link { "QR codes · Link active" } else { "QR codes & pairing" })
                    .text(id!(tool_screen), match display {
                        None => "Screen & touch",
                        Some(DisplayState { monitor: false, .. }) => "HDMI unplugged",
                        Some(d) => match d.output {
                            HdmiOutputMode::Off => "HDMI · Off",
                            HdmiOutputMode::Scope1080p => "HDMI · Scope 1080p",
                            HdmiOutputMode::MakepadOsDesktop => "HDMI · Desktop",
                        },
                    })
                    .text(id!(tool_acquisition), match running {
                        None => "Run, autoset, record",
                        Some(true) => "Running",
                        Some(false) => "Stopped",
                    })
                    .text(id!(tool_generator), match generating {
                        None => "Signal output",
                        Some(true) => "Output on",
                        Some(false) => "Output off",
                    });
            }
            Page::Waveform => _ = ui.active(id!(style_vector), !a.sample_dots)
                .active(id!(style_dots), a.sample_dots)
                .active(id!(grade_on), a.color_grade)
                .active(id!(grade_off), !a.color_grade)
                .choose(&PERSISTENCE, Some(a.persistence))
                .active(id!(persist_freeze), a.hold_history)
                .active(id!(persist_last), !a.hold_history),
            Page::Screen => {
                ui.active(id!(scale_on), a.show_scale)
                    .active(id!(scale_off), !a.show_scale)
                    .choose(&HDMI_MODE_BUTTONS, display.map(|d| d.output))
                    .choose(&PANEL_BUTTONS, display.map(|d| d.panel))
                    .text(id!(panel_note), display.map_or("This computer has no scope display to switch.", panel_note));
                for (id, _) in HDMI_MODE_BUTTONS { ui.enable(id, display.is_some()); }
                for (id, _) in PANEL_BUTTONS { ui.enable(id, display.is_some()); }
            }
            Page::Acquisition | Page::History | Page::Wifi => {}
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
        if self.settings_page(inst(cx)) != crate::Page::System { return; }
        self.wifi_row_clicks(cx, actions);
        for id in self.panel.clicks(cx, actions) {
            if let Some((page, ..)) = PAGES.into_iter().find(|(_, _, open)| *open == id) {
                return self.open_system_page(cx, page);
            }
            self.appearance_click(cx, id);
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
            (Page::Waveform, id!(grade_clear) | id!(persist_clear)) => a.clear_phosphor(),
            (Page::Waveform, id!(persist_freeze) | id!(persist_last)) => a.hold_history = id == id!(persist_freeze),
            (Page::Waveform, _) => {
                let Some(mode) = choice_of(&PERSISTENCE, id) else { return };
                a.set_persistence(mode);
            }
            (Page::Screen, id!(scale_on) | id!(scale_off)) => a.show_scale = id == id!(scale_on),
            (Page::Screen, _) => {
                let result = if let Some(mode) = choice_of(&HDMI_MODE_BUTTONS, id) {
                    s.change_display(|d| d.set_output(mode))
                } else if let Some(power) = choice_of(&PANEL_BUTTONS, id) {
                    s.change_display(|d| d.set_panel(power))
                } else { return };
                return self.report(result);
            }
            (Page::Wifi, _) => return self.wifi_click(cx, id),
            (Page::System, _) => {
                let result = if let Some(category) = choice_of(&THEME_CATEGORIES, id) {
                    self.theme_category = category;
                    s.dirty = true;
                    Ok(())
                } else if let Some(theme) = Theme::ALL.into_iter().find(|theme| theme.entry().button == id) {
                    s.set_theme(theme).map_err(|err| format!("Saving theme: {err}"))
                } else if let Some(on) = choice_of(&NUMBER_BUTTONS, id) {
                    s.set_overlays_visible(on).map_err(|err| format!("Saving numbers setting: {err}"))
                } else if let Some(mode) = choice_of(&UI_MODE_BUTTONS, id) {
                    s.set_ui_mode(mode).map_err(|err| format!("Saving UI mode: {err}"))
                } else if let Some(on) = choice_of(&FPS_BUTTONS, id) {
                    s.set_show_fps(on).map_err(|err| format!("Saving frame rate setting: {err}"))
                } else if let Some(on) = choice_of(&SYNC_BUTTONS, id) {
                    s.set_screen_sync(on);
                    Ok(())
                } else if let Some(grid) = choice_of(&GRIDS, id) {
                    a.grid = grid;
                    s.dirty = true;
                    Ok(())
                } else { return };
                return self.report(result);
            }
            _ => return,
        }
        s.dirty = true;
    }
}

/// Each page under System: its controls and the button that opens it.
const PAGES: [(Page, LiveId, LiveId); 5] = [
    (Page::Acquisition, id!(acquisition_settings), id!(acquisition_settings_open)),
    (Page::History, id!(history_settings), id!(history_settings_open)),
    (Page::Waveform, id!(wave_controls), id!(wave_open)),
    (Page::Screen, id!(screen_controls), id!(screen_open)),
    (Page::Wifi, id!(wifi_panel), id!(wifi_open)),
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
            assert!(levels.windows(2).all(|w| if theme.is_light() { w[0] > w[1] } else { w[0] < w[1] }), "{theme:?}");
            // The two highest stops also carry the live line and marker labels.
            for ink in [levels[3], levels[4], luminance(theme.spectrum_comparison())] {
                let contrast = (levels[0].max(ink) + 0.05) / (levels[0].min(ink) + 0.05);
                assert!(contrast >= 4.5, "{theme:?} spectrum ink");
            }
        }
    }

    #[test]
    fn the_chosen_layout_is_kept_beside_the_theme_in_a_test_home_too() {
        let home = std::env::temp_dir().join(format!("dso-ui-mode-test-{}", std::process::id()));
        let theme = Theme::file_in(|name| match name {
            "MAKEPAD_TEST_HOME" => Some(home.clone().into()),
            "HOME" | "XDG_CONFIG_HOME" => Some("/nowhere".into()),
            _ => None,
        }).unwrap();
        assert!(theme.starts_with(&home));
        assert_eq!(read_ui_mode(&theme), UiMode::Auto, "nothing chosen yet");
        for mode in UiMode::ALL {
            write_ui_mode(&theme, mode).unwrap();
            assert_eq!(read_ui_mode(&theme), mode);
        }
        std::fs::write(theme.with_file_name(UI_MODE_FILE), "tablet").unwrap();
        assert_eq!(read_ui_mode(&theme), UiMode::Auto);
        let named = Theme::file_in(|name| (name == "MAKEPAD_DSO_THEME_FILE").then(|| home.join("elsewhere/theme").into())).unwrap();
        assert_eq!(named, home.join("elsewhere/theme"));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn selected_controls_stand_out_and_their_ink_reads_in_each_theme() {
        let luminance = |c: Vec4f| {
            let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * linear(c.x) + 0.7152 * linear(c.y) + 0.0722 * linear(c.z)
        };
        let contrast = |a: f32, b: f32| (a.max(b) + 0.05) / (a.min(b) + 0.05);
        for theme in Theme::ALL {
            let (glass, accent) = theme.control_colors();
            let ink = if theme.light_ink() { Vec4f::from_u32(0xffffffff) } else { vec4(0.035, 0.055, 0.075, 1.) };
            assert!(contrast(luminance(accent), luminance(ink)) >= 4.5, "{theme:?} ink");
            // The well an unselected choice lies in, as `key_face` paints it.
            let well = vec4(glass.x * 0.24 + 0.006, glass.y * 0.24 + 0.006, glass.z * 0.24 + 0.006, 1.);
            assert!(contrast(luminance(accent), luminance(well)) >= 3.0, "{theme:?} face");
            // `key_ink` picks the same ink from the accent alone.
            let bright = accent.x * 0.2126 + accent.y * 0.7152 + accent.z * 0.0722 >= 0.55;
            assert_eq!(bright, !theme.light_ink(), "{theme:?} icons");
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
