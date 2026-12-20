//! Every colour msh paints with, derived from the installed system theme.

use makepad_widgets::theme_tokens::{self, ink_for, mix_rgb};
use makepad_widgets::*;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MshPalette {
    pub dark: bool,
    pub bg: Vec4f,
    /// Cards and bars sitting on the canvas.
    pub panel: Vec4f,
    pub stripe: Vec4f,
    pub border: Vec4f,
    pub text: Vec4f,
    pub strong: Vec4f,
    pub dim: Vec4f,
    pub accent: Vec4f,
    pub select: Vec4f,
    pub hover: Vec4f,
    pub ok: Vec4f,
    pub error: Vec4f,
    pub warning: Vec4f,
    /// Prompt syntax: command head, flag, reference, string, Splash island.
    pub head: Vec4f,
    pub flag: Vec4f,
    pub reference: Vec4f,
    pub string: Vec4f,
    pub splash: Vec4f,
    pub added_bg: Vec4f,
    pub removed_bg: Vec4f,
    pub series: [Vec4f; 6],
}

pub const SERIES_ROLES: [&str; 6] = [
    "color_focus", "color_success", "color_warning", "color_error", "color_info", "color_tertiary",
];

fn luminance(c: Vec4f) -> f32 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

impl MshPalette {
    pub fn for_vm(vm: &mut ScriptVm) -> Self {
        let mut role = |name: &str, fallback: u32| {
            theme_tokens::color(vm, name).map_or(fallback, |c| c.to_u32())
        };
        let bg = opaque(role("color_bg_app", 0xffffffff), 0xffffffff);
        let dark = luminance(Vec4f::from_u32(bg)) < 0.5;
        let base = if dark { 0xffffffff } else { 0x000000ff };
        let text = opaque(role("color_text", base), bg);
        // Sheets give some roles as washes; every colour here is solid.
        let ink = |color: u32, need: f64| Vec4f::from_u32(ink_for(bg, opaque(color, bg), need));
        let focus = opaque(role("color_focus", 0x3478f6ff), bg);
        let ok = role("color_success", 0x2e9d57ff);
        let error = role("color_error", 0xd64541ff);
        let warning = role("color_warning", 0xc98a12ff);
        let info = role("color_info", 0x2f86c9ff);
        let tertiary = role("color_tertiary", 0x8a63d2ff);
        let tint = |color: u32, amount: f64| Vec4f::from_u32(mix_rgb(bg, opaque(color, bg), amount));
        let series = [focus, ok, warning, error, info, tertiary].map(|c| ink(c, 2.6));
        Self {
            dark,
            bg: Vec4f::from_u32(bg),
            panel: tint(base, if dark { 0.055 } else { 0.028 }),
            stripe: tint(base, if dark { 0.028 } else { 0.018 }),
            border: tint(base, 0.14),
            text: ink(text, 7.0),
            strong: ink(role("color_text_hover", base), 7.0),
            dim: ink(mix_rgb(bg, text, 0.66), 4.0),
            accent: ink(focus, 3.0),
            select: tint(focus, if dark { 0.34 } else { 0.20 }),
            hover: tint(base, if dark { 0.09 } else { 0.055 }),
            ok: ink(ok, 3.0),
            error: ink(error, 3.5),
            warning: ink(warning, 3.0),
            head: ink(focus, 4.5),
            flag: ink(tertiary, 4.5),
            reference: ink(warning, 4.5),
            string: ink(ok, 4.5),
            splash: ink(info, 4.5),
            added_bg: tint(ok, 0.14),
            removed_bg: tint(error, 0.14),
            series,
        }
    }
}

/// `color` (0xrrggbbaa) composited over an opaque `ground`.
fn opaque(color: u32, ground: u32) -> u32 {
    mix_rgb(ground, color | 0xff, (color & 0xff) as f64 / 255.0)
}
