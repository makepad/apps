//! The Fab theme: one token table every module's `script_mod!` reaches
//! through `use mod.prelude.fab.*` as `fab.<token>`. Desktop appearance, Fab
//! density. Nothing in the app hardcodes a color, size or duration that has a
//! token here.
//!
//! Registered before every other module (`fab::script_mod`), so
//! `mod.prelude.fab` (= the widgets prelude + `fab:` alias) is always in
//! scope for them.
//!
//! Surfaces and control geometry follow the shared desktop style; viewport
//! content and semantic axis/status colors remain local to Fab.
//!
//! The surfaces are the theme's opaque surface ladder (`color_surface_*`),
//! which every sheet re-derives from its own grounds: the shell ground the
//! docked panels and lists show on the container rung, the tab bars,
//! caption and editor bars one rung up. The words are measured, not
//! trusted: the theme's body, second and disabled inks are each moved toward
//! the plain end just far enough to read on every ground Fab lays text on
//! ([`Inks`]). A sheet chose its inks for its own flat page, and the plain
//! base theme's second and disabled inks are white at a few percent, made for
//! layering, which is what turned the feature kinds, counts and inactive tabs
//! into grey on grey.

use makepad_widgets_core::desktop_style::{self, DesktopStyle, StyleSheet};
use makepad_widgets_core::theme_tokens::{mix_rgb, mix_rgba, over, reads_on, READABLE};
use makepad_widgets_core::*;

/// Every host family [`wear_host_sheet`] may load standalone.
pub const HOST_FAMILIES: [DesktopStyle; 5] = [
    DesktopStyle::Macos,
    DesktopStyle::Windows,
    DesktopStyle::Ios,
    DesktopStyle::Android,
    DesktopStyle::Omarchy,
];

/// Every opaque ground Fab lays chrome words or icons on, resolved from a theme.
/// Computed once here and shared by [`script_mod`], [`toned`] and the contrast guards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grounds {
    /// `theme.color_surface_container` (opaque).
    pub container: u32,
    /// `brighter(container, PANEL_LIFT)` (`color_area`, `color_editor`, `color_panel`).
    pub panel: u32,
    /// `brighter(container, TOOLBAR_LIFT)` (`color_toolbar`).
    pub toolbar: u32,
    /// `theme.color_surface_container_high` over `container` (`color_topbar`, `color_statusbar`, `color_popover`, `color_float`).
    pub high: u32,
    /// `brighter(high, TAB_LIFT)` (`color_header`).
    pub header: u32,
    /// `mix_rgb(panel, high, 0.5)` (`color_editor_alt`).
    pub editor_alt: u32,
    /// `mix_rgb(panel, 0xffffffff, 0.063)` (`color_selection_bg`).
    pub selection: u32,
    /// `over(panel, 0xffffff10)` (`color_section` composited over `panel`).
    pub section: u32,
    /// `theme.color_inset` over `panel` (`color_input`, `color_panel_sub`, `color_num`).
    pub inset: u32,
    /// `theme.prop_field` over `panel` (`FabInput`, `ValueInput`, `FabButton`, engine pill).
    pub prop_field_panel: u32,
    /// `theme.prop_field` over `toolbar` (`FabSearch`, toolbar `FabButton`).
    pub prop_field_toolbar: u32,
    /// `theme.color_bg_highlight` over `container` (hover/open highlight; in legacy `Inks::GROUNDS`).
    pub highlight: u32,
}

impl Grounds {
    /// Resolve Fab's grounds from any theme token reader (VM, `ThemeValues`, `ThemeBlend`, or sheet).
    pub fn from_theme(read_color: impl Fn(&str) -> Option<u32>) -> Self {
        let container = read_color("color_surface_container").unwrap_or(0x28282aff) | 0xff;
        let panel = brighter(container, PANEL_LIFT);
        let toolbar = brighter(container, TOOLBAR_LIFT);
        let high = read_color("color_surface_container_high").map_or(container, |c| over(container, c));
        let header = brighter(high, TAB_LIFT);
        let editor_alt = mix_rgb(panel, high, 0.5);
        let selection = mix_rgb(panel, 0xffffffff, 0.063);
        let section = over(panel, 0xffffff10);
        let inset = read_color("color_inset").map_or(panel, |c| over(panel, c));
        let prop_field = read_color("prop_field");
        let prop_field_panel = prop_field.map_or(panel, |c| over(panel, c));
        let prop_field_toolbar = prop_field.map_or(toolbar, |c| over(toolbar, c));
        let highlight = read_color("color_bg_highlight").map_or(container, |c| over(container, c));
        Self {
            container,
            panel,
            toolbar,
            high,
            header,
            editor_alt,
            selection,
            section,
            inset,
            prop_field_panel,
            prop_field_toolbar,
            highlight,
        }
    }

    /// Every neutral chrome ground Fab lays resting words on (excludes `highlight`, which is a
    /// saturated hover/open tint rather than a resting surface).
    pub fn neutral_chrome(&self) -> [(&'static str, u32); 11] {
        [
            ("container", self.container),
            ("panel", self.panel),
            ("toolbar", self.toolbar),
            ("high", self.high),
            ("header", self.header),
            ("editor_alt", self.editor_alt),
            ("selection", self.selection),
            ("section", self.section),
            ("inset", self.inset),
            ("prop_field(panel)", self.prop_field_panel),
            ("prop_field(toolbar)", self.prop_field_toolbar),
        ]
    }
}

/// Fab's resolved chrome grounds and text inks for one theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub grounds: Grounds,
    pub inks: Inks,
}

impl Palette {
    /// Pure resolution from any theme token reader (no VM required).
    /// `toned` is true when [`toned`] wrote Fab's host-sheet ink overrides onto the theme.
    pub fn resolve(read_color: impl Fn(&str) -> Option<u32>, toned: bool) -> Self {
        let grounds = Grounds::from_theme(&read_color);
        let container = grounds.container;
        let fit_grounds = [
            container,
            grounds.high,
            read_color("color_inset").map_or(container, |c| over(container, c)),
            grounds.highlight,
        ];
        let text = read_color("color_text").unwrap_or(0xffffffff);
        let dim = read_color("color_on_surface_variant").unwrap_or(text);
        let muted = read_color("color_text_disabled").unwrap_or(dim);
        let inks = if toned {
            // `toned()` chose `(body, dim)` against every neutral chrome ground of this host
            // dark sheet; share `dim` with `muted` so kinds reach 4.5:1 as well.
            Inks { text, dim, muted: dim }
        } else {
            Inks::fit(&fit_grounds, text, dim, muted)
        };
        Self { grounds, inks }
    }

    /// Read Fab's grounds and inks off `mod.theme` in `vm`.
    pub fn read(vm: &mut ScriptVm) -> Self {
        let theme = vm.module(id!(theme));
        let read = |key: &str| vm.value(theme, LiveId::from_str(key)).as_color();
        let toned = vm.value(theme, id!(fab_toned)).as_number().is_some();
        Self::resolve(read, toned)
    }

    /// Inactive `FabPanelTab` / `FabUnderlineTab` ink (`mix(color_text_dim, color_text, 0.5)`).
    pub fn inactive_tab_ink(&self) -> u32 {
        mix_rgba(self.inks.dim, self.inks.text, 0.5)
    }
}

/// Body text, the second voice (kinds, counts, captions, inactive tabs) and
/// the quietest one (hints, shortcuts, chevrons, disabled controls), as
/// `0xRRGGBBAA`: the theme's own inks where they already read, else moved
/// toward white or black until they do. Body and second inks are held to
/// `READABLE` (WCAG AA, 4.5:1) on each ground below, the quietest to `QUIET`
/// (3:1), so it reads as a step back; they stay apart because each starts
/// from its own theme ink.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inks {
    pub text: u32,
    pub dim: u32,
    pub muted: u32,
}

impl Inks {
    /// The grounds Fab draws words on: the panel and list, the tab bars and
    /// caption, the input wells and the selected row.
    pub const GROUNDS: [&'static str; 4] = [
        "color_surface_container",
        "color_surface_container_high",
        "color_inset",
        "color_bg_highlight",
    ];

    /// Read off the theme as it stands now (after the sheet, if any, went on).
    pub fn read(vm: &mut ScriptVm) -> Self {
        Palette::read(vm).inks
    }

    /// The inks for these (opaque) grounds.
    pub fn fit(grounds: &[u32], text: u32, dim: u32, muted: u32) -> Self {
        Self {
            text: ink_reading(grounds, text, READABLE),
            dim: ink_reading(grounds, dim, READABLE),
            muted: ink_reading(grounds, muted, QUIET),
        }
    }
}

/// The quietest ink's floor: 3:1 (WCAG's for large text and for the parts of controls), under
/// the body and second inks' 4.5:1, so the words that only qualify another (a feature's kind, a
/// part's dimensions, a field's placeholder) stand a step back from the second voice instead of
/// being lifted to it.
const QUIET: f64 = 3.0;

/// `ink`, or the nearest step from it toward the plain end (white on a dark
/// panel, black on a light one) that reads at `need` on every ground.
fn ink_reading(grounds: &[u32], ink: u32, need: f64) -> u32 {
    let panel = grounds[0];
    let end = if reads_on(panel, 0xffffffff) >= reads_on(panel, 0x000000ff) { 0xffffffff } else { 0x000000ff };
    (0..=20)
        .map(|step| mix_rgba(ink, end, step as f64 / 20.0))
        .find(|c| grounds.iter().all(|g| reads_on(*g, *c) >= need))
        .unwrap_or(end)
}

/// Darkest neutral grey for resting body text on a toned dark sheet (`#aaaaaa`, L* = 69.6);
/// lifted on brighter dark sheets so dim stays ~10 L* below body (`toned_inks`).
const TEXT_REST_FLOOR: u8 = 0xaa;
/// Darkest neutral grey considered for dimmed words (`#666666`); `toned_inks` lifts this per sheet.
const TEXT_DIM_FLOOR: u8 = 0x66;
/// Target CIE L* step from dimmed text up to resting body text on a toned dark sheet.
const TEXT_BODY_STEP_LSTAR: f64 = 10.0;
const TEXT_HOT: &str = "#ffffff";
/// Words and marks on the accent's bright face (the Print button, an active toggle).
const TEXT_ON_ACCENT: &str = "#x000000";

/// How much brighter the editors' toolbars (and the shown tab over each) are than the sheet's
/// `color_surface_container`.
const TOOLBAR_LIFT: f64 = 1.15 * 1.10;
/// How much brighter the tab bars are than the sheet's `color_surface_container_high`.
const TAB_LIFT: f64 = 1.10;
/// How much brighter the panels' ground is: a step under their toolbars, which it parts from.
const PANEL_LIFT: f64 = 1.08 * 0.95;

/// `0xRRGGBBAA` with each colour channel times `by` (capped at full), its alpha kept.
fn brighter(c: u32, by: f64) -> u32 {
    let ch = |shift: u32| ((((c >> shift) & 0xff) as f64 * by).round().min(255.0) as u32) << shift;
    ch(24) | ch(16) | ch(8) | (c & 0xff)
}

const fn grey_rgba(v: u8) -> u32 {
    let v = v as u32;
    (v << 24) | (v << 16) | (v << 8) | 0xff
}

fn grey_luminance(g: u8) -> f64 {
    let v = g as f64 / 255.0;
    if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn grey_lstar(g: u8) -> f64 {
    let y = grey_luminance(g);
    if y > (6.0_f64 / 29.0).powi(3) {
        116.0 * y.cbrt() - 16.0
    } else {
        (29.0_f64 / 3.0).powi(3) * y
    }
}

fn toned_grounds(sheet: &StyleSheet) -> Grounds {
    let container = sheet
        .theme_color("color_surface_container")
        .or_else(|| sheet.theme_color("color_fg_app"))
        .unwrap_or(0x28282aff)
        | 0xff;
    // Matches `DERIVED_ROLES` for dark sheets (`theme_tokens.rs`): `mix(color_fg_app, #F, 0.08)`.
    let high = sheet
        .theme_color("color_surface_container_high")
        .map(|c| c | 0xff)
        .unwrap_or_else(|| mix_rgb(container, 0xffffffff, 0.08));
    let inset = sheet.theme_color("color_inset");
    let highlight = sheet.theme_color("color_bg_highlight");
    Grounds::from_theme(|key| match key {
        "color_surface_container" => Some(container),
        "color_surface_container_high" => Some(high),
        "color_inset" => inset,
        // Matches what `toned()` assigns to `mod.theme.prop_field`.
        "prop_field" => Some(0x0000002b),
        "color_bg_highlight" => highlight,
        _ => None,
    })
}

/// Smallest neutral grey `dim >= TEXT_DIM_FLOOR` reaching `READABLE` (4.5:1) on every neutral
/// chrome ground of `sheet`, and neutral grey `body >= TEXT_REST_FLOOR` closest in CIE `L*` to
/// `L*(dim) + TEXT_BODY_STEP_LSTAR`.
fn toned_inks(sheet: &StyleSheet) -> (u32, u32) {
    let grounds = toned_grounds(sheet).neutral_chrome();
    let dim_v = (TEXT_DIM_FLOOR..=0xff)
        .find(|&g| {
            let c = grey_rgba(g);
            grounds.iter().all(|&(_, bg)| reads_on(bg, c) >= READABLE)
        })
        .unwrap_or(0xff);
    let target_lstar = grey_lstar(dim_v) + TEXT_BODY_STEP_LSTAR;
    let body_v = (TEXT_REST_FLOOR.max(dim_v)..=0xff)
        .min_by(|&a, &b| {
            let da = (grey_lstar(a) - target_lstar).abs();
            let db = (grey_lstar(b) - target_lstar).abs();
            da.total_cmp(&db)
        })
        .unwrap_or(0xff);
    (grey_rgba(body_v), grey_rgba(dim_v))
}

pub fn toned(mut sheet: StyleSheet) -> StyleSheet {
    let light_ink = sheet.theme_color("color_text").is_some_and(|c| reads_on(0x000000ff, c) > reads_on(0xffffffff, c));
    if light_ink {
        let (body, dim) = toned_inks(&sheet);
        // `#x` avoids Splash reading a hex run like `8e...` / `9e...` as a scientific-notation float.
        let body_hex = format!("#x{:06x}", body >> 8);
        let dim_hex = format!("#x{:06x}", dim >> 8);
        let mut tones = String::from("\n// Fab: resting text under white, white on hover and press (fab::theme::toned)\n");
        tones.push_str("mod.theme.fab_toned = 1.0\n");
        for ink in ["color_text", "color_label_inner", "color_label_outer", "color_label"] {
            for (state, tone) in [("", body_hex.as_str()), ("_focus", body_hex.as_str()), ("_active", body_hex.as_str()), ("_hover", TEXT_HOT), ("_down", TEXT_HOT)] {
                tones.push_str(&format!("mod.theme.{ink}{state} = {tone}\n"));
            }
        }
        // on the accent's bright face (a primary button, an active toggle): black
        tones.push_str(&format!("mod.theme.color_text_on_accent = {TEXT_ON_ACCENT}\n"));
        for ink in ["color_on_surface_variant", "color_text_meta", "color_text_disabled", "color_label_inner_disabled", "color_label_outer_disabled", "color_label_disabled"] {
            tones.push_str(&format!("mod.theme.{ink} = {dim_hex}\n"));
        }
        // The property kit's fields (number fields and sliders, dropdowns, segmented choices): a
        // shade under whatever ground they sit on (#0000002b, the section headers' were), a
        // little less under the pointer.
        tones.push_str("mod.theme.prop_field = #x0000002b\nmod.theme.prop_field_hover = #x0000001c\n");
        sheet.theme.push_str(&tones);
    }
    sheet
}

fn host_family(cx: &Cx) -> DesktopStyle {
    match cx.os_type() {
        OsType::Macos => DesktopStyle::Macos,
        OsType::Windows => DesktopStyle::Windows,
        OsType::Ios(_) => DesktopStyle::Ios,
        OsType::Android(_) => DesktopStyle::Android,
        _ => DesktopStyle::Omarchy,
    }
}

/// Standalone, Fab wears its host's desktop sheet in the host's appearance
/// (macOS or macOS dark on a Mac; dark where the host cannot say). Under the
/// window manager the WM hands its sheet down and this does nothing; in
/// Studio neither. Without it a Mac ran Fab under the library's plain base
/// theme: a mid-grey ground and inks that are tints for layering. Call before
/// the widgets register; later calls (theme reloads) leave what is worn.
pub fn wear_host_sheet(vm: &mut ScriptVm) {
    if vm.cx().in_host() {
        return;
    }
    let dark = makepad_platform::host_dark().unwrap_or(true);
    let family = host_family(vm.cx());
    wear_host_sheet_with(vm, family, dark);
}

fn wear_host_sheet_with(vm: &mut ScriptVm, family: DesktopStyle, dark: bool) {
    desktop_style::install_default(vm, |_| toned(StyleSheet::load(family.sheet(dark))));
}

fn follow_host_appearance_dark(cx: &mut Cx, dark: bool) -> bool {
    if !theme_edits(cx).is_empty() || theme_pins(cx).is_some() || theme_mix(cx).is_some() {
        return false;
    }
    let changed = cx.with_vm(|vm| {
        let Some(worn) = desktop_style::default_name(vm) else { return false };
        let Some(entry) = desktop_style::find(&worn) else { return false };
        let want = entry.with_appearance(dark);
        if want.id == worn {
            return false;
        }
        desktop_style::replace_default(vm, toned(StyleSheet::load(want)))
    });
    if changed {
        cx.request_style_reload();
    }
    changed
}

/// Follow a change of the host's light or dark appearance (call on startup
/// and when a window gets focus): only the sheet Fab put on itself moves.
pub fn follow_host_appearance(cx: &mut Cx) {
    let Some(dark) = makepad_platform::host_dark() else { return };
    follow_host_appearance_dark(cx, dark);
}

#[cfg(test)]
mod host_tests;

pub fn script_mod(vm: &mut ScriptVm) {
    let palette = Palette::read(vm);
    let text = ScriptValue::from_color(palette.inks.text);
    let dim = ScriptValue::from_color(palette.inks.dim);
    let muted = ScriptValue::from_color(palette.inks.muted);
    let panel = ScriptValue::from_color(palette.grounds.panel);
    let toolbar = ScriptValue::from_color(palette.grounds.toolbar);
    let header = ScriptValue::from_color(palette.grounds.header);
    let editor_alt = ScriptValue::from_color(palette.grounds.editor_alt);
    let selection = ScriptValue::from_color(palette.grounds.selection);
    script_eval!(vm, {
        use mod.prelude.widgets.*

        mod.fab = {
            // ---- surfaces ----
            // The shell ground the docked panels and lists show (the sheet's
            // container rung, `PANEL_LIFT` brighter), then the tab bars,
            // caption and editor bars one rung up (opaque ladder).
            color_area: #(panel)
            color_editor: #(panel)
            color_editor_alt: #(editor_alt)
            // the tab bars (`TAB_LIFT` over the sheet's high rung)
            color_header: #(header)
            // the editors' toolbars (under their area's tabs) and the shown tab over each: a
            // shade above the panel ground
            color_toolbar: #(toolbar)
            color_panel: #(panel)
            color_panel_sub: theme.color_inset
            color_popover: theme.color_surface_container_high
            color_popover_border: theme.color_bevel_outset_2
            color_topbar: theme.color_surface_container_high
            color_statusbar: theme.color_surface_container_high
            color_border: theme.color_bevel_inset_2
            color_border_light: theme.color_bevel_outset_1
            color_row_hover: theme.color_outset_hover
            // a foldable section's header: a faint white over the panel (#ffffff10, the fields'
            // were)
            color_section: #xffffff10
            color_input: theme.color_inset
            color_input_hover: theme.color_inset_hover
            color_input_active: theme.color_inset_active
            color_button: theme.color_outset
            color_button_hover: theme.color_outset_hover
            color_button_down: theme.color_outset_down
            color_button_active: theme.color_ctrl_selected

            // ---- text ----
            // Measured against every ground they are drawn on (`Inks`): text
            // and dim at 4.5:1, muted at 3:1. `dim` is the second voice
            // (labels, counts, captions, inactive tabs); `muted` the quietest
            // (feature kinds, dimensions, placeholders, hints, shortcuts,
            // chevrons, disabled controls).
            color_text: #(text)
            color_text_dim: #(dim)
            color_text_muted: #(muted)
            // a disabled button's text and icon: a dark wash over its ground, not a dimmed ink
            color_disabled_ink: #x00000066
            color_text_active: #(text)
            // what the pointer is on lights to the sheet's hover ink (white over Fab's resting ink)
            color_text_hover: theme.color_text_hover
            color_text_header: #(text)
            color_text_on_accent: theme.color_text_on_accent

            // ---- accents ----
            color_accent: theme.color_focus
            color_accent_hover: theme.color_focus
            color_accent_dim: theme.color_bg_highlight
            // a picked list row: the section headers' lighter grey (`color_section` over the panel
            // ground), opaque, so a row that mixes into it from its ground reads as that grey
            color_selection_bg: #(selection)
            color_focus_ring: theme.color_focus
            color_warning: #xe0a020
            color_error: #xe04040
            color_ok: #x5cb85c

            // ---- viewport ----
            color_vp_bg_top: #x3f3f3f
            color_vp_bg_bottom: #x2b2b2b
            color_vp_grid: #x505050
            color_vp_grid_major: #x5a5a5a
            color_vp_axis_x: #xff3352
            color_vp_axis_y: #x8bdc00
            color_vp_axis_z: #x2890ff
            color_vp_select: #xe96a2b
            color_vp_select_dim: #xa5461d
            color_vp_hover: #xffffff
            color_vp_measure: #xffd05a
            color_vp_section: #x39c5ff
            color_vp_cap: #x8a8a8a

            // ---- chrome extras ----
            // Floating chrome over the view (the tool strip, the cards, chips).
            // (one look for everything that floats: a toolbar over the view is a flyout's fill
            // and outline, as the menus and popovers)
            color_float: theme.color_surface_container_high
            color_float_border: theme.color_bevel_outset_2
            // the soft drop shadow under every floating card (toolbars, flyouts, menus)
            color_float_shadow: #x00000070
            // the shadow along a scrolled panel's top edge, under its toolbar
            color_scroll_shade: #x0000004d
            // Checkboxes / toggles, Fab's inset well and its filled state.
            color_toggle_off: theme.color_inset
            color_toggle_on: theme.color_ctrl_selected
            color_toggle_mark: #xffffff
            // Drag-numeric field: inset well with an accent progress fill.
            color_num: theme.color_inset
            color_num_hover: theme.color_inset_hover
            color_num_fill: theme.color_bg_highlight
            color_num_arrow: #(text)
            // Menus.
            color_menu_row_hover: theme.color_bg_highlight
            color_menu_sep: theme.color_bevel_inset_2

            // ---- density (Fab at 1x) ----
            splitter_size: 3.0
            pad_1: 4.0
            // Corner radii in `Sdf2d.box` / `border_radius` units: every rounded
            // box in the kit draws its corner at TWICE the value it is given
            // (draw/src/shader/sdf.rs `box`: k = 2 * r). The theme's
            // corner_radius / container_corner_radius are in the same units and
            // a desktop sheet may set them large (macOS 6 / 12 -> 12 px and 24 px
            // drawn, iOS more), which made Fab's menus and popovers balloon.
            // Fab follows the sheet down to square, never past a modest cap:
            // controls at most 5 px drawn, menus / popovers / panels 7 px.
            radius: min(theme.corner_radius 2.5)
            radius_lg: min(theme.container_corner_radius 3.5)
            icon_size: theme.prop_icon_size
            icon_size_sm: 12.0
            // 10 px chevron on the icon grid, 4 px from the label — optical
            // match to the label's cap-height midpoint, not a vertical nudge.
            chevron_size: 10.0
            chevron_gap: 4.0
            gizmo_size: 96.0
            swatch_width: 46.0

            // ---- type (points; px = pt * 4/3) ----
            // The body size is the property kit's, so the panels, lists and bars read as one.
            font_size_ui: theme.prop_font_size
            font_size_small: 7.5
            font_size_header: 9.0
            font_size_title: 10.5

            // ---- motion (seconds), eases only, no bounce ----
            anim_fast: 0.10
        }

        mod.prelude.fab = {
            ..mod.prelude.widgets,
            fab: mod.fab
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toned_host_sheets_hit_minimal_dim_and_ten_lstar_body_step() {
        let expected = [
            ("omarchy",      0xaaaaaaff_u32, 0x909090ff_u32, 0x9d9d9dff_u32),
            ("windows-dark", 0xbbbbbbff_u32, 0xa0a0a0ff_u32, 0xaeaeaeff_u32),
            ("macos-dark",   0xc5c5c5ff_u32, 0xaaaaaaff_u32, 0xb8b8b8ff_u32),
            ("ios-dark",     0xaaaaaaff_u32, 0x848484ff_u32, 0x979797ff_u32),
            ("android-dark", 0xaaaaaaff_u32, 0x909090ff_u32, 0x9d9d9dff_u32),
        ];
        for (id, want_body, want_dim, want_tab) in expected {
            let base = StyleSheet::named(id).unwrap_or_else(|| panic!("missing sheet {id}"));
            let grounds = toned_grounds(&base).neutral_chrome();
            let out = toned(base);
            let body = out.theme_color("color_text").expect("toned sets color_text");
            let dim = out.theme_color("color_on_surface_variant").expect("toned sets dim");
            assert_eq!(body, want_body, "{id}: body expected #{:06x}, got #{:06x}", want_body >> 8, body >> 8);
            assert_eq!(dim, want_dim, "{id}: dim expected #{:06x}, got #{:06x}", want_dim >> 8, dim >> 8);
            assert_eq!(out.theme_color("color_text_disabled"), Some(dim), "{id}: disabled ink");
            assert_eq!(out.theme_color("color_text_meta"), Some(dim), "{id}: meta ink");
            let (bg_g, dm_g) = ((body >> 24) as u8, (dim >> 24) as u8);
            assert_eq!(body, grey_rgba(bg_g), "{id}: body must stay neutral grey");
            assert_eq!(dim, grey_rgba(dm_g), "{id}: dim must stay neutral grey");
            assert!(dm_g >= TEXT_DIM_FLOOR && bg_g >= TEXT_REST_FLOOR);
            assert!(grey_lstar(bg_g) - grey_lstar(dm_g) >= 9.7, "{id}: body/dim gap collapsed");
            // Minimal dim: one step darker fails READABLE on at least one neutral ground.
            for &(_, bg) in &grounds {
                assert!(reads_on(bg, dim) >= READABLE, "{id}: dim under {READABLE} on #{:06x}", bg >> 8);
                assert!(reads_on(bg, body) >= READABLE, "{id}: body under {READABLE} on #{:06x}", bg >> 8);
            }
            if dm_g > TEXT_DIM_FLOOR {
                let dimmer = grey_rgba(dm_g - 1);
                assert!(
                    grounds.iter().any(|&(_, bg)| reads_on(bg, dimmer) < READABLE),
                    "{id}: dim #{:06x} is not minimal",
                    dim >> 8
                );
            }
            let tab = mix_rgb(dim, body, 0.5);
            assert_eq!(tab, want_tab, "{id}: inactive tab");
            let header = grounds.iter().find(|&&(n, _)| n == "header").unwrap().1;
            assert!(reads_on(header, tab) >= READABLE, "{id}: inactive tab under {READABLE}");
        }
        for id in ["macos", "windows", "ios", "android"] {
            let base = StyleSheet::named(id).unwrap();
            let before = base.theme.clone();
            assert_eq!(toned(base).theme, before, "{id}: light sheet must stay untoned");
        }
    }
}
