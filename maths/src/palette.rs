//! The app's colours: Studio Dark, and Warm Paper for daylight. Every widget takes them from `mod.maths`.

use makepad_widgets::*;

script_mod! {
    mod.maths_dark = {
        bg: #x12161C
        card: #x181E27
        raised: #x232C38
        line: #x2B3543
        grid: #xE6EDF514
        ink: #xE6EDF5
        ink_dim: #x93A1B3
        faint: #x65748A
        cyan: #x4CC9F0
        amber: #xF7B801
        teal: #x2EC4B6
        coral: #xEF476F
        on_accent: #x0D1218
        water: #x1A2838
        land: #x3A4D5C
        coast: #x5F7A8C
        wall: #x202934
        wall_line: #x34414F
        pool: #x243140
        rim: 0.55
        dark: true
        line_shade: 0.42
    }
    mod.maths_light = {
        bg: #xFAF9F5
        card: #xFFFFFF
        raised: #xF0EDE4
        line: #xE0DBCE
        grid: #x1A1D2312
        ink: #x1A1D23
        ink_dim: #x666B75
        faint: #x9A988F
        cyan: #x0B7FAB
        amber: #x9A6A00
        teal: #x0E7F73
        coral: #xC4274E
        on_accent: #xFFFFFF
        water: #xE4EEF3
        land: #xD9D2BD
        coast: #xA89F86
        wall: #xF4F1E9
        wall_line: #xD8D2C4
        pool: #xEDE8DB
        rim: 0.12
        dark: false
        line_shade: 0.55
    }
}

/// Makes the palette that goes with the base theme the app's own.
pub fn apply(vm: &mut ScriptVm) {
    script_mod(vm);
    if base_theme(vm.cx_mut()) == BaseTheme::Light {
        script_eval!(vm, { mod.maths = mod.maths_light });
    } else {
        script_eval!(vm, { mod.maths = mod.maths_dark });
    }
}

/// Changes between dark and paper, in place.
pub fn toggle(cx: &mut Cx) {
    let next = if base_theme(cx) == BaseTheme::Light { BaseTheme::Dark } else { BaseTheme::Light };
    set_base_theme(cx, next);
    cx.request_style_reload();
}
