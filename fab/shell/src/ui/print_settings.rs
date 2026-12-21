//! The slicer settings panel, every row generated from the plate's settings table. With
//! nothing selected it edits the plate's global set; with objects selected the same rows are
//! those objects' overrides of it, each marked, with a reset back to global; with a print
//! settings box picked, the settings a box can set, its own marked and the rest its object's.
//! Edits go out as [`PartAction`]s (a box's as its rows' [`ParamAction`]s): code is the truth
//! (`settings(...)` and `place(..., settings: ...)` in the project, `m.settings` in the part's
//! script), so undo, saving and the AI see them like any other edit.

use crate::api::{AppState, NoticeView, PartAction, PlatePart, ShellAction};
use crate::params::{ParamAction, ParamValue, ParamView};
use crate::print::presets::{self, BUILTIN_PRESETS};
use crate::print::{PrintAction, PrintState};
use crate::ui::infill_browser::{any_pattern_matches, pattern_meta, FabInfillBrowser};
use crate::ui::parts::{active_part, selected_parts};
use crate::ui::popover::{dropdown_clicked, menu_picked, open_after, open_menu, ui_actions, MenuIcon, MenuItem, MenuPlace};
use fab_plate::{checked_value, print_setting, setting_number, setting_on, PrintSetting, SettingGroup, SettingKind, SettingScope, PRINT_SETTINGS, SPARSE_PATTERN};
use makepad_widgets_core::text_input::TextInputAction;
use makepad_widgets_core::widget_tree::CxWidgetExt;
use makepad_widgets_core::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

const COPY_MENU: LiveId = live_id!(fab_slicer_copy);
const COPY_TO_OTHERS: LiveId = LiveId(u64::MAX);
const PRESET_MENU: LiveId = live_id!(fab_slicer_preset);

/// Choices up to this many sit as tabs in the row; more open a menu.
const TAB_CHOICES: usize = 4;
const MORE_PATTERNS: &str = "More patterns…";

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    let Reset = PropTrailButton{
        visible: false
        draw_icon +: { svg: crate_resource("self://resources/icons/refresh.svg") }
    }
    let Setting = View{width: Fill height: Fit flow: Down spacing: theme.prop_row_gap}

    mod.widgets.FabSlicerRowsBase = #(FabSlicerRows::register_widget(vm))
    mod.widgets.FabSlicerRows = set_type_default() do mod.widgets.FabSlicerRowsBase{
        width: Fill height: Fit flow: Down spacing: 0
        padding: Inset{left: theme.prop_pad right: theme.prop_pad top: 2 bottom: 12}
        Head := PropSection{
            body: View{
                width: Fill height: Fit flow: Down
                // room above and below the rows, as every section has (`widgets::PropSection`)
                padding: Inset{top: 6 bottom: 8}
                content := View{width: Fill height: Fit flow: Down spacing: theme.prop_row_gap margin: Inset{left: theme.prop_pad right: theme.prop_pad}}
            }
        }
        Mode := PropRow{
            height: Fit margin: Inset{top: 6 bottom: 2}
            value +: {
                height: Fit
                title := mod.widgets.FabLabelSmall{
                    width: Fill padding: Inset{}
                    align: Align{x: 0.0 y: 0.5}
                }
            }
        }
        Num := Setting{
            row := FabNumberRow{
                value := mod.widgets.FabTip{width: Fill text: ""
                    // The sheet gives every number field a taller minimum than a property row (and the row's
                    // own height is fixed): the field takes the row's height, so its text centres in it.
                    num := ValueInput{width: Fill height: Fill min_height: 0}
                }
                trail +: {width: theme.prop_trail_width FabTip{text: "Remove the override: back to what it inherits" reset := Reset{}}}
            }
        }
        Bool := Setting{
            row := PropCheckRow{
                value := mod.widgets.FabTip{width: Fill text: ""
                    check := PropCheckBox{}
                }
                trail +: {width: theme.prop_trail_width FabTip{text: "Remove the override: back to what it inherits" reset := Reset{}}}
            }
        }
        Choice := Setting{
            row := PropSegmentedRow{
                value := mod.widgets.FabTip{width: Fill text: ""
                    choices := PropChoice{}
                }
                trail +: {width: theme.prop_trail_width FabTip{text: "Remove the override: back to what it inherits" reset := Reset{}}}
            }
        }
        Pick := Setting{
            row := PropDropDownRow{
                value := mod.widgets.FabTip{width: Fill text: ""
                    pick := PropDropDown{}
                }
                trail +: {width: theme.prop_trail_width FabTip{text: "Remove the override: back to what it inherits" reset := Reset{}}}
            }
        }
        // A pick whose short list says what each choice is for: its menu is as wide as those
        // words, not the field (the menu stays inside the window).
        PickNotes := Setting{
            row := PropDropDownRow{
                value := mod.widgets.FabTip{width: Fill text: ""
                    pick := PropDropDown{popup_menu: mod.widgets.PopupMenu{width: Fit}}
                }
                trail +: {width: theme.prop_trail_width FabTip{text: "Remove the override: back to what it inherits" reset := Reset{}}}
            }
        }
        // Visual tile browser for `sparse_infill_pattern` (`Slicer -> Infill -> Pattern`).
        PatternBrowser := Setting{
            spacing: 4
            row := PropRow{
                value := mod.widgets.FabTip{width: Fill text: ""
                    align: Align{x: 0.0 y: 0.5}
                    current := mod.widgets.FabPropValue{width: Fill text: "" max_lines: 1 text_overflow: TextOverflow.Ellipsis}
                }
                trail +: {width: theme.prop_trail_width FabTip{text: "Remove the override: back to what it inherits" reset := Reset{}}}
            }
            browser := mod.widgets.FabInfillBrowser{}
        }
    }

    mod.widgets.FabSlicerPanelBase = #(FabSlicerPanel::register_widget(vm))
    mod.widgets.FabSlicerPanel = set_type_default() do mod.widgets.FabSlicerPanelBase{
        width: Fill height: Fill flow: Down
 show_bg: true draw_bg +: { color: fab.color_editor }
        // the toolbar: the area's editor selector; Global first (the plate's own settings rather
        // than the selected objects' overrides; shown while objects are selected); what the rows
        // edit (an object's name, All objects, a box) with Advanced, Reset all and Copy to…; and
        // the search, last as in every toolbar
        bar := mod.widgets.FabEditorBar{
            FabTip{text: "Edit the global settings (every object), not the selected objects' own"
                global := PropCheckBox{
                    width: Fit text: "Global"
                    label_walk +: {width: Fit}
                    a11y: {label: "Global settings"}
                }
            }
            // Global apart from what follows (it changes what the rest edit)
            global_rule := mod.widgets.FabVRule{}
            title := mod.widgets.FabLabel{width: Fit text: "" max_lines: 1 draw_text +: {text_style: theme.font_bold{font_size: fab.font_size_ui}}}
            FabTip{text: "Show advanced settings"
                advanced := PropCheckBox{
                    width: Fit text: "Advanced"
                    label_walk +: {width: Fit}
                    a11y: {label: "Advanced"}
                }
            }
            FabTip{text: "Every setting here back to what it inherits"
                // a text button: no face or frame of its own, its words light under the pointer
                clear := mod.widgets.FabButton{
                    text: "Reset all" a11y: {label: "Reset all"}
                    height: theme.prop_row_height padding: Inset{left: 2 right: 2} spacing: 4
                    icon_walk: Walk{width: 14 height: Fill margin: Inset{top: 3 bottom: 3}}
                    draw_icon +: {svg: crate_resource("self://resources/icons/refresh.svg") color: fab.color_text}
                    draw_bg +: {
                        color: #x00000000 color_hover: #x00000000 color_down: #x00000000 color_focus: #x00000000
                        border_color_focus: #x00000000
                    }
                }
            }
            FabTip{text: "Give other objects this object's settings"
                copy := mod.widgets.FabDropdownButton{
                    a11y: {label: "Copy settings to"} tag: @fab_slicer_copy owner: @fab_slicer_copy
                    height: theme.prop_row_height padding: Inset{left: 2 right: 2} spacing: 4
                    label := View{width: Fit height: Fill flow: Right align: Align{y: 0.5}
                        word := mod.widgets.FabLabel{text: "Copy to…"}
                    }
                }
            }
            // the search last, as in every toolbar
            search := mod.widgets.FabSearch{width: Fill{min: 80}}
        }
        // Preset selector, quick save, and cross-object / cross-project copy & paste bar
        presets := View{
            width: Fill height: Fit flow: Down spacing: 4
            padding: Inset{left: theme.prop_pad * 2.0 right: theme.prop_pad * 2.0 top: 6 bottom: 4}
            row := View{
                width: Fill height: Fit flow: Right spacing: 4 align: Align{y: 0.5}
                pick_tip := FabTip{
                    width: Fill text: "Apply, save, or manage slicer presets"
                    pick := mod.widgets.FabDropdownButton{
                        width: Fill height: theme.prop_row_height
                        padding: Inset{left: 8 right: 6 top: 0 bottom: 0}
                        a11y: {label: "Slicer preset"} tag: @fab_slicer_preset owner: @fab_slicer_preset
                        draw_bg +: {
                            pixel: fn() {
                                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, fab.radius)
                                let base = fab.color_field
                                    .mix(fab.color_field_hover, max(self.hover, self.open))
                                    .mix(fab.color_choice_on, self.down)
                                sdf.fill_keep(base)
                                sdf.stroke(vec4(fab.color_border.xyz, 0.35 + 0.35 * max(self.hover, self.open)), 0.75)
                                return sdf.result
                            }
                        }
                        label +: {
                            width: Fill text: "Profile defaults" max_lines: 1 text_overflow: TextOverflow.Ellipsis
                        }
                    }
                }
                save_tip := FabTip{
                    text: "Save current slicer settings as a reusable preset"
                    save := mod.widgets.FabButton{
                        width: 24 height: theme.prop_row_height padding: Inset{}
                        a11y: {label: "Save slicer preset"}
                        icon_walk: Walk{width: 12 height: 12}
                        draw_icon +: {svg: crate_resource("self://resources/icons/plus.svg") color: fab.color_text}
                        draw_bg +: {
                            color: fab.color_field
                            color_hover: fab.color_field_hover
                            color_down: fab.color_choice_on
                            color_focus: fab.color_field_hover
                        }
                    }
                }
                copy_tip := FabTip{
                    text: "Copy slicer settings (apply to other objects or across projects)"
                    copy_cfg := mod.widgets.FabButton{
                        text: "Copy" a11y: {label: "Copy slicer settings"}
                        width: Fit height: theme.prop_row_height padding: Inset{left: 7 right: 7}
                        draw_text +: {text_style: theme.font_regular{font_size: fab.font_size_small}}
                        draw_bg +: {
                            color: fab.color_field
                            color_hover: fab.color_field_hover
                            color_down: fab.color_choice_on
                            color_focus: fab.color_field_hover
                        }
                    }
                }
                paste_tip := FabTip{
                    text: "Copy slicer settings first to paste them here"
                    paste_cfg := mod.widgets.FabButton{
                        text: "Paste" a11y: {label: "Paste slicer settings"}
                        width: Fit height: theme.prop_row_height padding: Inset{left: 7 right: 7}
                        draw_text +: {
                            color_disabled: fab.color_disabled_ink
                            text_style: theme.font_regular{font_size: fab.font_size_small}
                        }
                        draw_bg +: {
                            color: fab.color_field
                            color_hover: fab.color_field_hover
                            color_down: fab.color_choice_on
                            color_focus: fab.color_field_hover
                            color_disabled: fab.color_editor_alt
                        }
                    }
                }
            }
            save_row := View{
                visible: false
                width: Fill height: Fit flow: Right spacing: 4 align: Align{y: 0.5}
                name_input := PropTextInput{
                    width: Fill height: theme.prop_row_height
                    empty_text: "Preset name…"
                    a11y: {label: "Preset name"}
                }
                confirm := mod.widgets.FabButtonAccent{
                    text: "Save" a11y: {label: "Confirm save preset"}
                    width: Fit height: theme.prop_row_height padding: Inset{left: 8 right: 8}
                    draw_text +: {text_style: theme.font_regular{font_size: fab.font_size_small}}
                }
                cancel := mod.widgets.FabButton{
                    width: 22 height: theme.prop_row_height padding: Inset{}
                    a11y: {label: "Cancel save preset"}
                    icon_walk: Walk{width: 10 height: 10}
                    draw_icon +: {svg: crate_resource("self://resources/icons/close.svg") color: fab.color_text_dim}
                    draw_bg +: {
                        color: fab.color_field
                        color_hover: fab.color_field_hover
                        color_down: fab.color_choice_on
                        color_focus: fab.color_field_hover
                    }
                }
            }
        }
        head := View{
            width: Fill height: Fit flow: Down spacing: 4
            padding: Inset{left: theme.prop_pad * 2.0 right: theme.prop_pad * 2.0 top: 2 bottom: 8}
            note := mod.widgets.FabLabelSmall{width: Fill text: ""}
        }
        body := mod.widgets.FabScroll{
            rows := mod.widgets.FabSlicerRows{}
        }
    }
}

/// The name a setting's control answers to: its mode's or its group's, and its label.
pub fn control_name(s: &PrintSetting) -> String {
    if !s.mode.is_empty() {
        if s.mode == s.label { s.label.into() } else { format!("{} {}", s.mode, s.label) }
    } else {
        format!("{} {}", s.group.title(), s.label)
    }
}

struct SettingIds {
    row: LiveId,
    mode: Option<LiveId>,
    name: String,
}

/// Table-indexed ids and accessible names, shared by every panel instance.
fn setting_ids() -> &'static [SettingIds] {
    static IDS: OnceLock<Vec<SettingIds>> = OnceLock::new();
    IDS.get_or_init(|| PRINT_SETTINGS.iter().enumerate().map(|(i, s)| SettingIds {
        row: LiveId::from_str(&format!("setting.{}", s.key)),
        mode: (!s.mode.is_empty() && (i == 0 || PRINT_SETTINGS[i - 1].mode != s.mode)).then(|| LiveId::from_str(&format!("setting-mode:{}", s.mode))),
        name: control_name(s),
    }).collect())
}

/// The Slicer's key in the sections' order (`widgets::section_reorder`).
const SLICER_ORDER: LiveId = live_id!(slicer_sections);

/// The setting groups in the order the person dragged them into (the table's order before any
/// drag, and for any group never moved).
fn ordered_groups(cx: &mut Cx) -> Vec<SettingGroup> {
    let mut groups: Vec<SettingGroup> = SettingGroup::ALL.into_iter().collect();
    groups.sort_by_key(|g| crate::ui::widgets::section_rank(cx, SLICER_ORDER, head_id(*g)));
    groups
}

fn head_id(group: SettingGroup) -> LiveId {
    LiveId::from_str(&format!("setting-group:{}", group.title()))
}

/// What the rows edit: the plate's global set, these parts' overrides of it, or a print
/// settings box's.
#[derive(Clone, Debug, PartialEq)]
enum Editing {
    Global,
    /// Part indices, the active one first.
    Parts(Vec<usize>),
    /// A print settings box (`inst/solid`) on plate part `part`: the settings a box sets
    /// ([`fab_plate::REGION_SETTINGS`]); one it does not set is the part's.
    Box { object: String, part: usize },
}

/// A Copy settings row indexes the objects offered by this open of the menu.
struct CopySettingsMenu {
    plate: Option<String>,
    demo: bool,
    from: String,
    targets: Vec<String>,
}

impl CopySettingsMenu {
    fn build(state: &AppState, source: &PlatePart) -> (Self, Vec<MenuItem>) {
        let mut items = vec![MenuItem::new(COPY_TO_OTHERS, "Every other object"), MenuItem::sep()];
        let mut targets = Vec::new();
        for part in state.plate.parts.iter().filter(|p| p.object != source.object) {
            items.push(MenuItem::new(LiveId(targets.len() as u64), &part.name));
            targets.push(part.object.clone());
        }
        (Self {
            plate: state.plates.on_bed.clone(),
            demo: state.plates.on_demo,
            from: source.object.clone(),
            targets,
        }, items)
    }

    fn pick(&self, state: &AppState, source: Option<&PlatePart>, row: LiveId) -> Result<PartAction, (&'static str, String)> {
        let plate_changed = self.plate != state.plates.on_bed || self.demo != state.plates.on_demo;
        if plate_changed || source.map(|p| &p.object) != Some(&self.from) {
            let notice = if plate_changed { "The plate changed since Copy settings opened." }
                else if state.plate.parts.iter().any(|p| p.object == self.from) { "The selection changed since Copy settings opened." }
                else { "That object is no longer on the plate." };
            return Err((notice, format!("source '{}' is no longer selected on the original plate", self.from)));
        }
        let to = if row == COPY_TO_OTHERS {
            let others: Vec<_> = state.plate.parts.iter().filter(|p| p.object != self.from).map(|p| p.object.clone()).collect();
            if others.is_empty() { return Err(("There are no other objects on the plate.", format!("no other objects remain beside '{}'", self.from))); }
            others
        } else {
            let target = usize::try_from(row.0).ok().and_then(|i| self.targets.get(i))
                .ok_or_else(|| ("That destination is no longer available.", format!("unknown destination row {}", row.0)))?;
            if !state.plate.parts.iter().any(|p| &p.object == target) {
                return Err(("That object is no longer on the plate.", format!("destination '{target}' is no longer on the plate")));
            }
            vec![target.clone()]
        };
        Ok(PartAction::CopyPrintSettings { from: self.from.clone(), to })
    }

    fn picked(cx: &mut Cx, menu: Option<&Self>, state: &AppState, source: Option<&PlatePart>, row: LiveId) {
        let pick = menu.ok_or_else(|| ("The Copy settings menu has closed.", format!("no open menu for destination row {}", row.0)))
            .and_then(|menu| menu.pick(state, source, row));
        match pick {
            Ok(action) => cx.action(action),
            Err((notice, reason)) => {
                log!("Copy settings: {reason}");
                cx.action(ShellAction::Notice { view: NoticeView::Plate, text: notice.into() });
            }
        }
    }
}

/// Which preset (if any) matches the settings on the currently edited scope.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ActivePreset {
    Defaults,
    User(String),
    Builtin(usize),
    Custom,
}

impl ActivePreset {
    fn label(&self) -> String {
        match self {
            ActivePreset::Defaults => "Profile defaults".into(),
            ActivePreset::User(name) => name.clone(),
            ActivePreset::Builtin(i) => BUILTIN_PRESETS[*i].name.into(),
            ActivePreset::Custom => "Custom".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PresetEditMode {
    SaveNew,
    Rename(String),
}

#[derive(Clone, Debug)]
enum PresetMenuAction {
    InheritGlobal,
    ApplyDefaults,
    ApplyBuiltin(usize),
    ApplyUser(String),
    SaveNew,
    UpdateUser(String),
    RenameUser(String),
    DeleteUser(String),
}

struct PresetMenu {
    actions: Vec<PresetMenuAction>,
}

impl PresetMenu {
    fn build(state: &AppState, edit: &Editing, active: &ActivePreset) -> (Self, Vec<MenuItem>) {
        let mut actions = Vec::new();
        let mut push = |action: PresetMenuAction| {
            let id = LiveId(actions.len() as u64 + 1);
            actions.push(action);
            id
        };
        let mut items = Vec::new();

        if !state.print.slicer_presets.is_empty() {
            items.push(MenuItem::heading("Saved presets"));
            for p in &state.print.slicer_presets {
                let id = push(PresetMenuAction::ApplyUser(p.name.clone()));
                let mut item = MenuItem::new(id, &p.name);
                let n = p.settings.len();
                item.note = if n == 0 { "defaults".into() } else { plural(n, "setting") };
                if matches!(active, ActivePreset::User(cur) if cur.eq_ignore_ascii_case(&p.name)) {
                    item.icon = MenuIcon::Check;
                    item.current = true;
                }
                items.push(item);
            }
            items.push(MenuItem::sep());
        }

        items.push(MenuItem::heading("Built-in presets"));
        let has_global_overrides = matches!(edit, Editing::Parts(_)) && !state.plate.settings.is_empty();
        if has_global_overrides {
            let id = push(PresetMenuAction::InheritGlobal);
            let mut item = MenuItem::new(id, "Inherit global");
            item.note = "clear overrides".into();
            items.push(item);
        }
        {
            let id = push(PresetMenuAction::ApplyDefaults);
            let mut item = MenuItem::new(id, "Profile defaults");
            item.note = if has_global_overrides { "base profile".into() } else { "reset overrides".into() };
            if matches!(active, ActivePreset::Defaults) {
                item.icon = MenuIcon::Check;
                item.current = true;
            }
            items.push(item);
        }
        for (i, b) in BUILTIN_PRESETS.iter().enumerate() {
            let id = push(PresetMenuAction::ApplyBuiltin(i));
            let mut item = MenuItem::new(id, b.name);
            item.note = b.note.into();
            if matches!(active, ActivePreset::Builtin(cur) if *cur == i) {
                item.icon = MenuIcon::Check;
                item.current = true;
            }
            items.push(item);
        }

        items.push(MenuItem::sep());
        let save_id = push(PresetMenuAction::SaveNew);
        items.push(MenuItem::new(save_id, "Save current as preset…"));

        if let ActivePreset::User(cur) = active {
            let ren_id = push(PresetMenuAction::RenameUser(cur.clone()));
            items.push(MenuItem::new(ren_id, &format!("Rename \"{cur}\"…")));
            let del_id = push(PresetMenuAction::DeleteUser(cur.clone()));
            items.push(MenuItem::new(del_id, &format!("Delete \"{cur}\"")));
        }

        if !state.print.slicer_presets.is_empty() {
            let mut update_rows = Vec::new();
            let mut rename_rows = Vec::new();
            let mut delete_rows = Vec::new();
            for p in &state.print.slicer_presets {
                let uid = push(PresetMenuAction::UpdateUser(p.name.clone()));
                update_rows.push(MenuItem::new(uid, &p.name));
                let rid = push(PresetMenuAction::RenameUser(p.name.clone()));
                rename_rows.push(MenuItem::new(rid, &p.name));
                let did = push(PresetMenuAction::DeleteUser(p.name.clone()));
                delete_rows.push(MenuItem::new(did, &p.name));
            }
            let mut upd = MenuItem::new(live_id!(fab_slicer_preset_update), "Update preset");
            upd.submenu = update_rows;
            items.push(upd);
            let mut ren = MenuItem::new(live_id!(fab_slicer_preset_rename), "Rename preset");
            ren.submenu = rename_rows;
            items.push(ren);
            let mut del = MenuItem::new(live_id!(fab_slicer_preset_delete), "Delete preset");
            del.submenu = delete_rows;
            items.push(del);
        }

        (Self { actions }, items)
    }

    fn get(&self, row: LiveId) -> Option<&PresetMenuAction> {
        let idx = usize::try_from(row.0.checked_sub(1)?).ok()?;
        self.actions.get(idx)
    }
}

/// The active profile's base value for `s` (before project or part overrides).
fn base_value<'a>(state: &'a AppState, s: &'a PrintSetting) -> &'a str {
    state
        .print
        .base_values
        .get(s.key)
        .map(String::as_str)
        .filter(|v| !v.is_empty() && *v != "nil")
        .unwrap_or(s.default)
}

/// Box parameter value for `s`, if `edit` is `Editing::Box`.
fn box_param<'a>(state: &'a AppState, edit: &Editing, s: &PrintSetting) -> Option<&'a ParamView> {
    let Editing::Box { object, part } = edit else { return None };
    state
        .params
        .part(*part)?
        .params
        .iter()
        .find(|p| p.setting == Some(s.key) && p.objects.iter().any(|o| o == object))
}

/// Whether `preset_settings` matches the effective slicer configuration of `edit`.
fn matches_preset_settings(state: &AppState, edit: &Editing, preset_settings: &[(&str, &str)]) -> bool {
    let in_parts = matches!(edit, Editing::Parts(_));
    let in_box = matches!(edit, Editing::Box { .. });
    for s in PRINT_SETTINGS {
        if in_parts && matches!(s.scope, SettingScope::Plate(_)) {
            continue;
        }
        if in_box && !fab_plate::REGION_SETTINGS.contains(&s.key) {
            continue;
        }
        let actual: String = match edit {
            Editing::Global => global_value(state, s).to_string(),
            Editing::Parts(parts) => {
                let Some(first) = parts.first().and_then(|i| state.plate.parts.get(*i)) else {
                    return false;
                };
                let v = part_value(state, first, s);
                if parts.iter().skip(1).filter_map(|i| state.plate.parts.get(*i)).any(|p| !same_value(&state.print, s, part_value(state, p, s), v)) {
                    return false;
                }
                v.to_string()
            }
            Editing::Box { part, .. } => {
                if let Some(p) = box_param(state, edit, s).filter(|p| written(p)) {
                    setting_text(s, p, &state.params.shown_value(p)).unwrap_or_default()
                } else if let Some(pp) = state.plate.parts.get(*part) {
                    part_value(state, pp, s).to_string()
                } else {
                    global_value(state, s).to_string()
                }
            }
        };
        let expected = preset_settings
            .iter()
            .find(|(k, _)| *k == s.key)
            .map(|(_, v)| *v)
            .unwrap_or_else(|| base_value(state, s));
        if !same_value(&state.print, s, &actual, expected) {
            return false;
        }
    }
    true
}

/// Detect which saved/built-in preset matches `edit`, if any.
fn active_preset(state: &AppState, edit: &Editing) -> ActivePreset {
    for p in &state.print.slicer_presets {
        let pairs: Vec<(&str, &str)> = p.settings.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        if matches_preset_settings(state, edit, &pairs) {
            return ActivePreset::User(p.name.clone());
        }
    }
    for (i, b) in BUILTIN_PRESETS.iter().enumerate() {
        if matches_preset_settings(state, edit, b.settings) {
            return ActivePreset::Builtin(i);
        }
    }
    if matches_preset_settings(state, edit, &[]) {
        return ActivePreset::Defaults;
    }
    ActivePreset::Custom
}

/// Capture the current target's effective slicer overrides as `(source_label, settings)`.
///
/// For an object, merges plate-level overrides with the object's own overrides (object wins), so:
/// - pasting onto another object on the same plate transfers the exact effective print settings
///   (and `PlaceArg::Settings` drops anything already inherited from global);
/// - pasting onto another project or saving as a preset preserves the full configuration.
fn capture_settings(state: &AppState, edit: &Editing) -> (String, Vec<(String, String)>) {
    match edit {
        Editing::Global => ("All objects".to_string(), presets::normalize_settings(&state.plate.settings)),
        Editing::Parts(parts) => {
            let Some(part) = parts.first().and_then(|i| state.plate.parts.get(*i)) else {
                return ("Selected objects".to_string(), Vec::new());
            };
            let mut merged: BTreeMap<String, String> = BTreeMap::new();
            for (k, v) in &state.plate.settings {
                merged.insert(k.clone(), v.clone());
            }
            for (k, v) in fab_plate::own_settings(&part.print) {
                merged.insert(k.clone(), v.clone());
            }
            let list: Vec<(String, String)> = merged.into_iter().collect();
            (part.name.clone(), presets::normalize_settings(&list))
        }
        Editing::Box { object, part } => {
            let solid = object.split_once('/').map_or(object.as_str(), |(_, s)| s);
            let name = crate::ui::overrides::box_name(solid);
            let mut list = Vec::new();
            for s in PRINT_SETTINGS.iter().filter(|s| fab_plate::REGION_SETTINGS.contains(&s.key)) {
                let val = if let Some(p) = box_param(state, edit, s).filter(|p| written(p)) {
                    setting_text(s, p, &state.params.shown_value(p))
                } else {
                    state.plate.parts.get(*part).map(|pp| part_value(state, pp, s).to_string())
                };
                if let Some(v) = val {
                    if !same_value(&state.print, s, &v, base_value(state, s)) {
                        list.push((s.key.to_string(), v));
                    }
                }
            }
            (name, presets::normalize_settings(&list))
        }
    }
}

/// Apply `settings` atomically onto the currently edited target (`Global`, `Parts`, or `Box`).
fn apply_settings_to_target(cx: &mut Cx, state: &AppState, edit: &Editing, settings: &[(String, String)]) {
    let normalized = presets::normalize_settings(settings);
    match edit {
        Editing::Global => {
            let filtered: Vec<(String, String)> = normalized
                .into_iter()
                .filter(|(k, v)| {
                    print_setting(k).is_some_and(|s| !same_value(&state.print, s, v, base_value(state, s)))
                })
                .collect();
            if filtered.is_empty() {
                cx.action(PartAction::ClearPlateSettings);
            } else {
                cx.action(PartAction::ApplyPlateSettings { settings: filtered });
            }
        }
        Editing::Parts(parts) => {
            let objects: Vec<String> = parts
                .iter()
                .filter_map(|i| state.plate.parts.get(*i))
                .map(|p| p.object.clone())
                .collect();
            if objects.is_empty() {
                return;
            }
            // Compute the minimal per-object override set so every non-plate-only setting
            // evaluates to the target configuration (even when Global carries other overrides),
            // while omitting anything already inherited from Global.
            let mut overrides = Vec::new();
            for s in PRINT_SETTINGS {
                if matches!(s.scope, SettingScope::Plate(_)) {
                    continue;
                }
                let desired = normalized
                    .iter()
                    .find(|(k, _)| k == s.key)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or_else(|| base_value(state, s));
                if !same_value(&state.print, s, desired, global_value(state, s)) {
                    overrides.push((s.key.to_string(), desired.to_string()));
                }
            }
            cx.action(PartAction::ApplyPrintSettings { objects, settings: overrides });
        }
        Editing::Box { part, .. } => {
            let Some(owner) = state.params.part(*part) else { return };
            for s in PRINT_SETTINGS.iter().filter(|s| fab_plate::REGION_SETTINGS.contains(&s.key)) {
                let Some(p) = box_param(state, edit, s) else { continue };
                let desired = normalized.iter().find(|(k, _)| k == s.key).map(|(_, v)| v.as_str());
                let own = state.plate.parts.get(*part).map(|pp| part_value(state, pp, s));
                match desired.filter(|v| own.is_none_or(|o| !same_value(&state.print, s, v, o))) {
                    Some(v) => {
                        if let Some(value) = param_value(s, p, v) {
                            cx.action(ParamAction::Commit {
                                object: owner.object.clone(),
                                key: p.key.clone(),
                                value,
                            });
                        }
                    }
                    None if written(p) => cx.action(PartAction::ResetAreaSetting { key: p.key.clone() }),
                    None => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_settings_pick_names_the_object() {
        let part = |key: &str| PlatePart { object: key.into(), name: format!("Part {key}"), ..Default::default() };
        let mut state = AppState::default();
        state.plate.parts = ["A", "B", "C"].map(part).into();
        let (menu, rows) = CopySettingsMenu::build(&state, &state.plate.parts[0]);
        let row = |label| rows.iter().find(|row| row.label == label).expect("named destination was offered").id;
        let expected = |to: &[&str]| PartAction::CopyPrintSettings { from: "A".into(), to: to.iter().map(|key| key.to_string()).collect() };

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut refused = |menu: Option<&CopySettingsMenu>, state: &AppState, source: Option<&PlatePart>, pick, message| {
            let actions = cx.capture_actions(|cx| CopySettingsMenu::picked(cx, menu, state, source, pick));
            assert!(matches!(actions.as_slice(), [a] if matches!(a.downcast_ref(),
                Some(ShellAction::Notice { view: NoticeView::Plate, text }) if text == message)),
                "the refused copy emits just the plate notice {message:?}");
        };
        state.plate.parts.remove(1);
        state.plate.parts.push(part("D"));
        let source = state.plate.parts.first();
        assert_eq!(menu.pick(&state, source, row("Part C")), Ok(expected(&["C"])), "C's row follows C to its new position");
        assert!(menu.pick(&state, source, row("Part B")).is_err_and(|(_, why)| why.contains("'B'")), "the refusal sent to the log names the removed B");
        assert_eq!(menu.pick(&state, source, row("Every other object")), Ok(expected(&["C", "D"])), "all others includes newly added D and excludes A");
        assert!(menu.pick(&state, state.plate.parts.get(1), row("Part C")).is_err(), "changing the selected source refuses the copy");
        assert!(menu.pick(&state, None, row("Every other object")).is_err(), "losing the source selection refuses even a bulk copy");
        refused(Some(&menu), &state, source, row("Part B"), "That object is no longer on the plate.");
        refused(Some(&menu), &state, None, COPY_TO_OTHERS, "The selection changed since Copy settings opened.");
        refused(Some(&menu), &state, source, LiveId(22), "That destination is no longer available.");
        refused(None, &state, source, row("Part C"), "The Copy settings menu has closed.");
        state.plates.on_bed = Some("another plate".into());
        assert!(menu.pick(&state, state.plate.parts.first(), row("Part C")).is_err(), "matching object names on another plate cannot receive the copy");
        refused(Some(&menu), &state, state.plate.parts.first(), row("Part C"), "The plate changed since Copy settings opened.");
        state.plates.on_bed = menu.plate.clone();
        state.plate.parts.truncate(1);
        refused(Some(&menu), &state, state.plate.parts.first(), COPY_TO_OTHERS, "There are no other objects on the plate.");
        state.plate.parts.clear();
        refused(Some(&menu), &state, None, COPY_TO_OTHERS, "That object is no longer on the plate.");
    }

    #[test]
    fn preset_detection_and_target_application_cover_global_and_parts() {
        let mut state = AppState::default();
        state.plate.parts = vec![
            PlatePart { object: "a/body".into(), name: "Bracket".into(), ..Default::default() },
            PlatePart { object: "b/body".into(), name: "Lid".into(), ..Default::default() },
        ];

        // 1. Fresh plate matches Profile defaults on Global and on any part.
        assert_eq!(active_preset(&state, &Editing::Global), ActivePreset::Defaults);
        assert_eq!(active_preset(&state, &Editing::Parts(vec![0])), ActivePreset::Defaults);

        // 2. Applying Built-in "Strong · Functional" to Global makes Global match it.
        let strong_idx = BUILTIN_PRESETS.iter().position(|b| b.id == "strong").expect("strong preset");
        let strong_pairs: Vec<(String, String)> = BUILTIN_PRESETS[strong_idx]
            .settings
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let acts = cx.capture_actions(|cx| apply_settings_to_target(cx, &state, &Editing::Global, &strong_pairs));
        let applied = acts
            .iter()
            .find_map(|a| match a.downcast_ref::<PartAction>() {
                Some(PartAction::ApplyPlateSettings { settings }) => Some(settings.clone()),
                _ => None,
            })
            .expect("ApplyPlateSettings emitted");
        state.plate.settings = applied;
        assert_eq!(active_preset(&state, &Editing::Global), ActivePreset::Builtin(strong_idx));
        // Part A inherits Global -> also matches "Strong · Functional".
        assert_eq!(active_preset(&state, &Editing::Parts(vec![0])), ActivePreset::Builtin(strong_idx));

        // 3. Applying "Draft · Fast" to Part A counteracts any Global overrides (e.g. wall_loops/density)
        //    and omits plate-only settings.
        let draft_idx = BUILTIN_PRESETS.iter().position(|b| b.id == "draft").expect("draft preset");
        let mut draft_with_plate_only: Vec<(String, String)> = BUILTIN_PRESETS[draft_idx]
            .settings
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        draft_with_plate_only.push(("enable_prime_tower".into(), "1".into()));
        let part_acts = cx.capture_actions(|cx| {
            apply_settings_to_target(cx, &state, &Editing::Parts(vec![0]), &draft_with_plate_only);
        });
        let (part_objs, part_settings) = part_acts
            .iter()
            .find_map(|a| match a.downcast_ref::<PartAction>() {
                Some(PartAction::ApplyPrintSettings { objects, settings }) => Some((objects.clone(), settings.clone())),
                _ => None,
            })
            .expect("ApplyPrintSettings emitted");
        assert_eq!(part_objs, vec!["a/body"]);
        assert!(!part_settings.iter().any(|(k, _)| k == "enable_prime_tower"), "plate-only key omitted on part");
        state.plate.parts[0].print = part_settings;
        assert_eq!(active_preset(&state, &Editing::Parts(vec![0])), ActivePreset::Builtin(draft_idx));
        // Multi-selecting Part A (Draft) + Part B (Strong) disagrees -> Custom.
        assert_eq!(active_preset(&state, &Editing::Parts(vec![0, 1])), ActivePreset::Custom);

        // 4. Copying from Part A captures its full effective config (merged with Global),
        //    and pasting onto Part B gives Part B the exact same effective settings.
        let (src, copied) = capture_settings(&state, &Editing::Parts(vec![0]));
        assert_eq!(src, "Bracket");
        assert!(copied.iter().any(|(k, v)| k == "layer_height" && v == "0.28"));
        assert!(copied.iter().any(|(k, v)| k == "sparse_infill_density" && v == "10%"));
        let paste_acts = cx.capture_actions(|cx| {
            apply_settings_to_target(cx, &state, &Editing::Parts(vec![1]), &copied);
        });
        let pasted_b = paste_acts
            .iter()
            .find_map(|a| match a.downcast_ref::<PartAction>() {
                Some(PartAction::ApplyPrintSettings { objects, settings }) if objects == &["b/body"] => Some(settings.clone()),
                _ => None,
            })
            .expect("ApplyPrintSettings emitted for Part B");
        state.plate.parts[1].print = pasted_b;
        assert_eq!(active_preset(&state, &Editing::Parts(vec![0, 1])), ActivePreset::Builtin(draft_idx));

        // 5. Saved user preset takes priority over built-ins when matching.
        state.print.slicer_presets.push(presets::SlicerPreset {
            name: "My Draft".into(),
            settings: copied,
        });
        assert_eq!(active_preset(&state, &Editing::Parts(vec![0])), ActivePreset::User("My Draft".into()));
    }

    #[test]
    fn slicer_preset_bar_supports_copy_paste_save_and_preset_menu() {
        use crate::model::ids::ElementId;
        use crate::ui::popover::{FabUiAction, MenuPlace};
        use crate::ui::shell::tests::PartTest;
        let _fresh = crate::view_prefs::test_fresh_prefs();

        #[derive(Default)]
        struct Captured {
            parts: Vec<PartAction>,
            prints: Vec<PrintAction>,
            opened_menus: Vec<(LiveId, Vec<MenuItem>)>,
        }
        let record = |cap: &mut Captured, actions: &Actions| {
            for a in actions {
                if let Some(p) = a.downcast_ref::<PartAction>() {
                    cap.parts.push(p.clone());
                }
                if let Some(p) = a.downcast_ref::<PrintAction>() {
                    cap.prints.push(p.clone());
                }
                if let Some(FabUiAction::OpenMenu { owner, items, place: MenuPlace::Below, .. }) = a.downcast_ref::<FabUiAction>() {
                    cap.opened_menus.push((*owner, items.clone()));
                }
            }
        };
        let click = |test: &mut PartTest, name: &str| -> Captured {
            let node = test.named(name);
            let pos = dvec2(
                node.bounds.x as f64 + node.bounds.w as f64 * 0.5,
                node.bounds.y as f64 + node.bounds.h as f64 * 0.5,
            );
            let mut cap = Captured::default();
            for ev in [
                Event::MouseDown(MouseDownEvent {
                    abs: pos,
                    button: MouseButton::PRIMARY,
                    window_id: WindowId(1, 1),
                    modifiers: KeyModifiers::default(),
                    handled: Default::default(),
                    time: 1.0,
                }),
                Event::MouseUp(MouseUpEvent {
                    abs: pos,
                    button: MouseButton::PRIMARY,
                    window_id: WindowId(1, 1),
                    modifiers: KeyModifiers::default(),
                    time: 1.01,
                }),
            ] {
                let mut pending = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                while !pending.is_empty() {
                    record(&mut cap, &pending);
                    let next = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(pending);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    pending = next;
                }
            }
            // Mirror `Cx`'s post-MouseUp finger release so subsequent clicks aren't treated as held.
            test.cx.fingers = Default::default();
            cap
        };

        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabSlicerPanel{} });
            WidgetRef::script_from_value(vm, value)
        });
        let el_a = ElementId(1);
        let el_b = ElementId(2);
        {
            let mut st = test.state.borrow_mut();
            st.ui.screen = 1 << crate::ui::editors::Editor::Slicer as u64;
            st.plate.parts = vec![
                PlatePart {
                    object: "a/body".into(),
                    name: "Bracket".into(),
                    element: Some(el_a),
                    print: vec![("wall_loops".into(), "4".into()), ("sparse_infill_density".into(), "35%".into())],
                    ..Default::default()
                },
                PlatePart {
                    object: "b/body".into(),
                    name: "Lid".into(),
                    element: Some(el_b),
                    ..Default::default()
                },
            ];
            st.scene_state.selection.set.insert(el_a);
            st.scene_state.selection.active = Some(el_a);
        }
        test.draw_sized(dvec2(380.0, 900.0));

        // 1. Preset bar controls are laid out; Paste starts disabled before anything is copied.
        let pick_node = test.named("Slicer preset");
        assert!(pick_node.bounds.w > 80.0 && pick_node.bounds.h >= 18.0, "preset picker visible: {:?}", pick_node.bounds);
        let paste_before = test.named("Paste slicer settings");
        assert!(paste_before.states.contains(a11y_tree::States::DISABLED), "Paste starts disabled");

        // 2. Clicking Copy captures Bracket's settings into PrintAction::CopySlicerSettings.
        let copy_cap = click(&mut test, "Copy slicer settings");
        let copy_action = copy_cap.prints.into_iter().next().expect("Copy emits PrintAction::CopySlicerSettings");
        assert!(
            matches!(
                &copy_action,
                PrintAction::CopySlicerSettings { source, settings }
                    if source == "Bracket"
                        && settings.contains(&("wall_loops".into(), "4".into()))
                        && settings.contains(&("sparse_infill_density".into(), "35%".into()))
            ),
            "unexpected copy action: {copy_action:?}"
        );
        // Apply to PrintState and redraw: Paste is now enabled.
        assert!(crate::print::apply(&mut test.state.borrow_mut().print, &copy_action));
        test.draw_sized(dvec2(380.0, 900.0));
        let paste_after = test.named("Paste slicer settings");
        assert!(!paste_after.states.contains(a11y_tree::States::DISABLED), "Paste enabled after copy");

        // 3. Switch selection to Lid (different object on the plate) and click Paste.
        {
            let mut st = test.state.borrow_mut();
            st.scene_state.selection.set.clear();
            st.scene_state.selection.set.insert(el_b);
            st.scene_state.selection.active = Some(el_b);
            st.plate.revision += 1;
        }
        test.draw_sized(dvec2(380.0, 900.0));
        let paste_cap = click(&mut test, "Paste slicer settings");
        assert!(
            paste_cap.parts.iter().any(|a| matches!(
                a,
                PartAction::ApplyPrintSettings { objects, settings }
                    if objects == &["b/body"]
                        && settings.contains(&("wall_loops".into(), "4".into()))
                        && settings.contains(&("sparse_infill_density".into(), "35%".into()))
            )),
            "Paste applies copied config onto Lid: {:?}",
            paste_cap.parts
        );

        // 4. Simulate switching to another project (no parts selected, empty plate) and Paste globally.
        {
            let mut st = test.state.borrow_mut();
            st.plate.parts.clear();
            st.scene_state.selection.set.clear();
            st.scene_state.selection.active = None;
            st.plate.settings.clear();
            st.plate.revision += 1;
        }
        test.draw_sized(dvec2(380.0, 900.0));
        let global_paste_cap = click(&mut test, "Paste slicer settings");
        assert!(
            global_paste_cap.parts.iter().any(|a| matches!(
                a,
                PartAction::ApplyPlateSettings { settings }
                    if settings.contains(&("wall_loops".into(), "4".into()))
                        && settings.contains(&("sparse_infill_density".into(), "35%".into()))
            )),
            "Paste applies copied config across projects onto Global: {:?}",
            global_paste_cap.parts
        );

        // 5. Save current settings as a named preset using the inline save row.
        test.state.borrow_mut().plate.settings = vec![
            ("wall_loops".into(), "4".into()),
            ("sparse_infill_density".into(), "35%".into()),
        ];
        test.draw_sized(dvec2(380.0, 900.0));
        let _ = click(&mut test, "Save slicer preset");
        test.draw_sized(dvec2(380.0, 900.0));
        test.root
            .text_input(&test.cx, ids!(presets.save_row.name_input))
            .set_text(&mut test.cx, "Bracket PETG");
        let save_cap = click(&mut test, "Confirm save preset");
        let save_action = save_cap.prints.into_iter().next().expect("Confirm emits PrintAction::SaveSlicerPreset");
        assert!(
            matches!(
                &save_action,
                PrintAction::SaveSlicerPreset { name, settings }
                    if name == "Bracket PETG" && settings.len() == 2
            ),
            "unexpected save action: {save_action:?}"
        );
        assert!(crate::print::apply(&mut test.state.borrow_mut().print, &save_action));

        // 6. Open preset menu and pick the saved "Bracket PETG" preset on a fresh plate.
        test.state.borrow_mut().plate.settings.clear();
        test.draw_sized(dvec2(380.0, 900.0));
        let open_cap = click(&mut test, "Slicer preset");
        let menu_items = open_cap
            .opened_menus
            .into_iter()
            .find_map(|(owner, items)| (owner == PRESET_MENU).then_some(items))
            .expect("clicking preset dropdown opens PRESET_MENU");
        let petg_id = menu_items
            .iter()
            .find(|i| i.label == "Bracket PETG")
            .expect("saved preset appears in menu")
            .id;
        let pick_acts = test.cx.capture_actions(|cx| {
            let aev = Event::Actions(vec![Box::new(FabUiAction::MenuPicked { owner: PRESET_MENU, id: petg_id })]);
            test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        });
        assert!(
            pick_acts.iter().any(|a| matches!(
                a.downcast_ref::<PartAction>(),
                Some(PartAction::ApplyPlateSettings { settings })
                    if settings.contains(&("wall_loops".into(), "4".into()))
                        && settings.contains(&("sparse_infill_density".into(), "35%".into()))
            )),
            "picking saved preset emits ApplyPlateSettings: {pick_acts:?}"
        );
    }
}

/// Whether a print settings box's row is written in its statement (else it shows its part's).
fn written(p: &ParamView) -> bool {
    p.site.as_ref().is_some_and(|s| !s.is_empty())
}

/// A box row's value as the setting's text (`"100%"`, `"gyroid"`, `"3"`).
fn setting_text(s: &PrintSetting, p: &ParamView, v: &ParamValue) -> Option<String> {
    match (s.kind, v) {
        (SettingKind::Choice(list), ParamValue::Choice(i)) => {
            let label = p.choices.get(*i)?;
            list.iter().find(|(_, l)| *l == label.as_str()).map(|(v, _)| v.to_string())
        }
        (SettingKind::Number { unit: "%", .. }, ParamValue::Num(x)) => Some(format!("{}%", (x * 1000.0).round() / 10.0)),
        (SettingKind::Number { .. }, ParamValue::Num(x)) => Some(format!("{x}")),
        _ => None,
    }
}

/// A setting's text as a box row's value.
fn param_value(s: &PrintSetting, p: &ParamView, value: &str) -> Option<ParamValue> {
    match s.kind {
        SettingKind::Choice(list) => {
            let label = list.iter().find(|(v, _)| *v == value)?.1;
            p.choices.iter().position(|c| c == label).map(ParamValue::Choice)
        }
        SettingKind::Number { unit: "%", .. } => setting_number(value).map(|x| ParamValue::Num(x / 100.0)),
        SettingKind::Number { .. } => setting_number(value).map(ParamValue::Num),
        SettingKind::Bool => None,
    }
}

fn editing(state: &AppState, show_global: bool) -> Editing {
    if show_global {
        return Editing::Global;
    }
    let mut parts = selected_parts(state);
    if let Some(active) = active_part(state) {
        parts.retain(|p| *p != active);
        parts.insert(0, active);
    }
    if parts.is_empty() { Editing::Global } else { Editing::Parts(parts) }
}

/// A setting as the plate gives it to every object: the project's, else the profile's, else the table's.
pub fn global_value<'a>(state: &'a AppState, s: &'a PrintSetting) -> &'a str {
    state.plate.settings.iter().find(|(k, _)| k == s.key).map(|(_, v)| v.as_str())
        .or_else(|| state.print.base_values.get(s.key).map(String::as_str).filter(|v| !v.is_empty() && *v != "nil"))
        .unwrap_or(s.default)
}

/// A setting as `part` prints with it: its own override, else the plate's ([`global_value`]).
pub fn part_value<'a>(state: &'a AppState, part: &'a PlatePart, s: &'a PrintSetting) -> &'a str {
    part.print.iter().find(|(k, _)| k == s.key).map(|(_, v)| v.as_str()).unwrap_or_else(|| global_value(state, s))
}

/// The number a row shows: profiles may say a width as a share of the nozzle and an
/// acceleration as a share of the default.
fn shown_number(print: &PrintState, s: &PrintSetting, value: &str) -> f64 {
    let n = setting_number(value).unwrap_or(0.0);
    if !value.trim().ends_with('%') {
        return n;
    }
    let of = |key: &str, fallback: f64| print.base_values.get(key).and_then(|v| setting_number(v)).unwrap_or(fallback);
    match s.kind {
        SettingKind::Number { unit: "mm", .. } => n / 100.0 * of("nozzle_diameter", 0.4),
        SettingKind::Number { unit: "mm/s²", .. } => n / 100.0 * of("default_acceleration", 500.0),
        _ => n,
    }
}

pub(crate) fn same_value(print: &PrintState, s: &PrintSetting, a: &str, b: &str) -> bool {
    match s.kind {
        SettingKind::Number { .. } => (shown_number(print, s, a) - shown_number(print, s, b)).abs() < 1e-9,
        SettingKind::Bool => setting_on(s, a) == setting_on(s, b),
        SettingKind::Choice(_) => a == b,
    }
}

fn number_precision(step: f64) -> usize {
    if step >= 1.0 { 0 } else if step >= 0.1 { 1 } else { 2 }
}

/// A dragged or typed number as the project keeps it: on its step, with no float tail.
fn number_text(s: &PrintSetting, v: f64) -> Option<String> {
    let SettingKind::Number { step, .. } = s.kind else { return None };
    let on_step: f64 = format!("{:.*}", number_precision(step), v).parse().ok()?;
    checked_value(s.key, &on_step.to_string()).ok()
}

/// Does the query find this setting?
fn matches_query(s: &PrintSetting, query: &str) -> bool {
    let has = |t: &str| t.to_lowercase().contains(query);
    has(s.label)
        || has(s.hint)
        || has(s.key)
        || has(s.mode)
        || has(s.group.title())
        || (s.key == SPARSE_PATTERN && any_pattern_matches(query))
}

fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Overrides on a part (the parts list shows this too).
/// How many of the part's own settings differ from what it would inherit (one the same as the
/// plate's is no override, though an older plate may still carry it).
pub fn override_count(state: &AppState, part: &PlatePart) -> usize {
    fab_plate::own_settings(&part.print).filter(|(k, v)| print_setting(k).is_none_or(|s| !same_value(&state.print, s, v, global_value(state, s)))).count()
}

// ===========================================================================
// The panel: which set it edits, the search, the fold, the result
// ===========================================================================

#[derive(Script, ScriptHook, Widget)]
pub struct FabSlicerPanel {
    #[deref]
    view: View,
    /// The Global tab, chosen by hand while objects are selected.
    #[rust]
    show_global: bool,
    #[rust]
    query: String,
    #[rust]
    advanced: bool,
    /// The selection the Global tab was chosen under: a new selection goes back to its object.
    #[rust]
    selection_seen: Vec<usize>,
    #[rust]
    copy_menu: Option<CopySettingsMenu>,
    #[rust]
    preset_menu: Option<PresetMenu>,
    /// Inline preset name prompt (Save new / Rename existing).
    #[rust]
    preset_edit: Option<PresetEditMode>,
    /// Cached clipboard tooltip to avoid re-applying script eval on every draw.
    #[rust]
    paste_tip_shown: String,
    /// A setting's field to scroll into view once it is drawn (an override's row picked).
    #[rust]
    reveal: Option<String>,
}

impl FabSlicerPanel {
    fn current_edit(&self, state: &AppState) -> (Editing, bool) {
        let boxed = crate::ui::param_panel::picked_volume(state)
            .filter(|_| state.ui.in_mode(crate::api::PlateMode::Design))
            .and_then(|object| Some((crate::ui::overrides::volume_part(state, &object)?, object)));
        match boxed {
            Some((part, object)) => (Editing::Box { object, part }, true),
            None => (editing(state, self.show_global), false),
        }
    }

    fn open_preset_prompt(&mut self, cx: &mut Cx, mode: PresetEditMode) {
        let initial = match &mode {
            PresetEditMode::SaveNew => String::new(),
            PresetEditMode::Rename(old) => old.clone(),
        };
        let btn_label = match &mode {
            PresetEditMode::SaveNew => "Save",
            PresetEditMode::Rename(_) => "Rename",
        };
        self.preset_edit = Some(mode);
        let save_row = self.view.view(cx, ids!(presets.save_row));
        save_row.set_visible(cx, true);
        save_row.button(cx, ids!(confirm)).set_text(cx, btn_label);
        let input = save_row.text_input(cx, ids!(name_input));
        input.set_text(cx, &initial);
        input.set_key_focus(cx);
        self.view.redraw(cx);
    }

    fn close_preset_prompt(&mut self, cx: &mut Cx) {
        if self.preset_edit.take().is_some() {
            let save_row = self.view.view(cx, ids!(presets.save_row));
            save_row.set_visible(cx, false);
            save_row.text_input(cx, ids!(name_input)).set_text(cx, "");
            self.view.redraw(cx);
        }
    }

    fn commit_preset_prompt(&mut self, cx: &mut Cx, state: &AppState, edit: &Editing, raw_name: &str) {
        let name = raw_name.trim().to_string();
        let Some(mode) = self.preset_edit.clone() else { return };
        if name.is_empty() {
            self.close_preset_prompt(cx);
            return;
        }
        match mode {
            PresetEditMode::SaveNew => {
                let (_, settings) = capture_settings(state, edit);
                cx.action(PrintAction::SaveSlicerPreset { name: name.clone(), settings });
                cx.action(ShellAction::Notice {
                    view: NoticeView::Plate,
                    text: format!("Saved slicer preset \"{name}\"."),
                });
            }
            PresetEditMode::Rename(from) => {
                if !from.eq_ignore_ascii_case(&name)
                    && state.print.slicer_presets.iter().any(|p| p.name.eq_ignore_ascii_case(&name))
                {
                    cx.action(ShellAction::Notice {
                        view: NoticeView::Plate,
                        text: format!("A preset named \"{name}\" already exists."),
                    });
                    return;
                }
                cx.action(PrintAction::RenameSlicerPreset { from, to: name.clone() });
                cx.action(ShellAction::Notice {
                    view: NoticeView::Plate,
                    text: format!("Renamed slicer preset to \"{name}\"."),
                });
            }
        }
        self.close_preset_prompt(cx);
    }

    fn sync_head(&mut self, cx: &mut Cx, state: &AppState) {
        let selected = selected_parts(state);
        if selected != self.selection_seen {
            self.selection_seen = selected.clone();
            self.show_global = false;
        }
        // A print settings box picked: the rows are the box's, its size and place its fields
        // under Overrides.
        let (edit, is_box) = self.current_edit(state);
        let (title, note) = match &edit {
            Editing::Box { object, part } => {
                let solid = object.split_once('/').map_or(object.as_str(), |(_, s)| s);
                let on = state.plate.parts.get(*part).map_or("its object", |p| p.name.as_str());
                (format!("{}, on {on}", crate::ui::overrides::box_name(solid)),
                    format!("What the box sets is marked, each with a reset. The rest are {on}'s: set one to override it in the box."))
            }
            Editing::Global => {
                let n = state.plate.settings.len();
                ("All objects".to_string(), match (n, selected.is_empty()) {
                    (0, true) => "The profile's settings. Select an object to override them for it.".to_string(),
                    (0, false) => "The profile's settings.".to_string(),
                    (n, _) => format!("{} on the profile: each is under Overrides.", plural(n, "change")),
                })
            }
            Editing::Parts(parts) => {
                let total: usize = parts.iter().filter_map(|i| state.plate.parts.get(*i)).map(|p| override_count(state, p)).sum();
                let title = match parts.as_slice() {
                    [one] => state.plate.parts.get(*one).map(|p| p.name.clone()).unwrap_or_default(),
                    many => format!("{} objects", many.len()),
                };
                (title, if total == 0 { "No overrides: the global settings apply.".to_string() } else { format!("{} of the global settings: each is under Overrides.", plural(total, "override")) })
            }
        };
        let v = &self.view;
        v.label(cx, ids!(bar.title)).set_text(cx, &title);
        v.label(cx, ids!(head.note)).set_text(cx, &note);
        let scoped = !selected.is_empty() && !is_box;
        v.widget(cx, ids!(bar.global)).set_visible(cx, scoped);
        v.widget(cx, ids!(bar.global_rule)).set_visible(cx, scoped);
        let global = matches!(edit, Editing::Global);
        let toggle = v.check_box(cx, ids!(bar.global));
        if toggle.active(cx) != global {
            toggle.set_active(cx, global, Animate::No);
        }
        let any = match &edit {
            Editing::Global => !state.plate.settings.is_empty(),
            Editing::Parts(parts) => parts.iter().filter_map(|i| state.plate.parts.get(*i)).any(|p| fab_plate::own_settings(&p.print).next().is_some()),
            Editing::Box { .. } => false,
        };
        v.widget(cx, ids!(bar.clear)).set_visible(cx, any && !is_box);
        // Copying takes one object with something to copy, and another object to take it.
        let can_copy = matches!(&edit, Editing::Parts(p) if p.len() == 1) && state.plate.parts.len() > 1;
        v.widget(cx, ids!(bar.copy)).set_visible(cx, can_copy && !is_box);

        // Sync the preset selector, save row, and Copy/Paste controls.
        let active = active_preset(state, &edit);
        v.label(cx, ids!(presets.row.pick_tip.pick.label)).set_text(cx, &active.label());
        v.view(cx, ids!(presets.save_row)).set_visible(cx, self.preset_edit.is_some());
        let has_clip = state.print.slicer_clipboard.is_some();
        v.widget(cx, ids!(presets.row.paste_tip.paste_cfg)).set_disabled(cx, !has_clip);
        let paste_tip = match &state.print.slicer_clipboard {
            Some(clip) => {
                let what = if clip.settings.is_empty() {
                    "profile defaults".to_string()
                } else {
                    plural(clip.settings.len(), "setting")
                };
                format!("Paste {what} copied from {} onto {title}", clip.source)
            }
            None => "Copy slicer settings first to paste them here".to_string(),
        };
        if self.paste_tip_shown != paste_tip {
            self.paste_tip_shown = paste_tip.clone();
            let mut tip = v.widget(cx, ids!(presets.row.paste_tip));
            script_apply_eval!(cx, tip, {text: #(paste_tip)});
        }

        if let Some(mut rows) = v.widget(cx, ids!(body.rows)).borrow_mut::<FabSlicerRows>() {
            rows.filter = Filter { edit, query: self.query.clone(), advanced: self.advanced };
        }
    }
}

impl Widget for FabSlicerPanel {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Group;
        makepad_platform::a11y::set_string(&mut node.name, "Slicer settings");
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        // a group held by its grip moves with the pointer, the others sliding aside
        // (`section_reorder`): here, outside the scroll box, so the press is the grip's first
        if matches!(event, Event::MouseDown(_) | Event::MouseMove(_) | Event::MouseUp(_) | Event::NextFrame(_)) {
            let groups = ordered_groups(cx);
            let order: Vec<(LiveId, WidgetRef, WidgetRef)> = match self.view.widget(cx, ids!(body.rows)).borrow::<FabSlicerRows>() {
                Some(rows) => groups.into_iter()
                    .filter_map(|g| rows.items.get(&head_id(g)).map(|(w, _)| (head_id(g), w.clone(), w.clone())))
                    .collect(),
                None => Vec::new(),
            };
            crate::ui::widgets::section_reorder(cx, event, SLICER_ORDER, &order, self.view.area());
        }
        self.view.handle_event(cx, event, scope);
        let Event::Actions(actions) = event else { return };
        // an override's row picked (in the Overrides editor): its setting's field scrolled into
        // view, its group open; the shell brings this editor forward
        if let Some(crate::ui::overrides::RevealSetting(key)) = actions.iter().rev().find_map(|a| a.downcast_ref::<crate::ui::overrides::RevealSetting>()) {
            self.reveal = Some(key.to_string());
            self.show_global = false;
            if let Some(mut rows) = self.view.widget(cx, ids!(body.rows)).borrow_mut::<FabSlicerRows>() {
                rows.unfold(key);
            }
            self.view.redraw(cx);
        }
        if scope.data.get::<AppState>().is_some_and(|s| !s.ui.on_screen(crate::ui::editors::Editor::Slicer)) {
            // off screen: none of its controls can be pressed
            return;
        }
        let Some(state) = scope.data.get::<AppState>() else { return };
        let v = &self.view;
        if let Some(on) = v.check_box(cx, ids!(bar.global)).changed(actions) {
            self.show_global = on;
            self.view.redraw(cx);
        }
        if let Some(text) = self.view.text_input(cx, ids!(bar.search.row.input)).changed(actions) {
            self.query = text.trim().to_lowercase();
            self.view.redraw(cx);
        }
        if let Some(on) = self.view.check_box(cx, ids!(bar.advanced)).changed(actions) {
            self.advanced = on;
            self.view.redraw(cx);
        }
        let (edit, _) = self.current_edit(state);
        if self.view.button(cx, ids!(bar.clear)).clicked(actions) {
            match &edit {
                Editing::Global => cx.action(PartAction::ClearPlateSettings),
                Editing::Parts(parts) => cx.action(PartAction::ClearPrintSettings { objects: parts.iter().filter_map(|i| state.plate.parts.get(*i)).map(|p| p.object.clone()).collect() }),
                // (a box hides the button)
                Editing::Box { .. } => {}
            }
        }

        // ---- Preset selector, inline Save/Rename, and Copy/Paste ----
        if let Some(row) = menu_picked(actions, PRESET_MENU) {
            if let Some(action) = self.preset_menu.take().and_then(|m| m.get(row).cloned()) {
                match action {
                    PresetMenuAction::InheritGlobal => {
                        if let Editing::Parts(parts) = &edit {
                            let objects: Vec<String> = parts
                                .iter()
                                .filter_map(|i| state.plate.parts.get(*i))
                                .map(|p| p.object.clone())
                                .collect();
                            if !objects.is_empty() {
                                cx.action(PartAction::ClearPrintSettings { objects });
                            }
                        }
                    }
                    PresetMenuAction::ApplyDefaults => {
                        apply_settings_to_target(cx, state, &edit, &[]);
                    }
                    PresetMenuAction::ApplyBuiltin(i) => {
                        if let Some(b) = BUILTIN_PRESETS.get(i) {
                            let pairs: Vec<(String, String)> = b.settings.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect();
                            apply_settings_to_target(cx, state, &edit, &pairs);
                        }
                    }
                    PresetMenuAction::ApplyUser(name) => {
                        if let Some(p) = state.print.slicer_presets.iter().find(|p| p.name.eq_ignore_ascii_case(&name)) {
                            apply_settings_to_target(cx, state, &edit, &p.settings);
                        }
                    }
                    PresetMenuAction::SaveNew => {
                        self.open_preset_prompt(cx, PresetEditMode::SaveNew);
                    }
                    PresetMenuAction::UpdateUser(name) => {
                        let (_, settings) = capture_settings(state, &edit);
                        cx.action(PrintAction::SaveSlicerPreset { name: name.clone(), settings });
                        cx.action(ShellAction::Notice {
                            view: NoticeView::Plate,
                            text: format!("Updated slicer preset \"{name}\"."),
                        });
                    }
                    PresetMenuAction::RenameUser(name) => {
                        self.open_preset_prompt(cx, PresetEditMode::Rename(name));
                    }
                    PresetMenuAction::DeleteUser(name) => {
                        cx.action(PrintAction::DeleteSlicerPreset { name: name.clone() });
                        cx.action(ShellAction::Notice {
                            view: NoticeView::Plate,
                            text: format!("Deleted slicer preset \"{name}\"."),
                        });
                    }
                }
            }
        } else if self.preset_menu.is_some() && open_after(ui_actions(actions), PRESET_MENU) == Some(false) {
            self.preset_menu = None;
        }
        if let Some(anchor) = dropdown_clicked(actions, PRESET_MENU) {
            let active = active_preset(state, &edit);
            let (menu, items) = PresetMenu::build(state, &edit, &active);
            self.preset_menu = Some(menu);
            open_menu(cx, PRESET_MENU, items, anchor, MenuPlace::Below);
        }
        if self.view.button(cx, ids!(presets.row.save_tip.save)).clicked(actions) {
            if self.preset_edit.is_some() {
                self.close_preset_prompt(cx);
            } else {
                self.open_preset_prompt(cx, PresetEditMode::SaveNew);
            }
        }
        if self.preset_edit.is_some() {
            let name_input = self.view.text_input(cx, ids!(presets.save_row.name_input));
            let escaped = matches!(
                actions.find_widget_action(name_input.widget_uid()).cast::<TextInputAction>(),
                TextInputAction::Escaped
            );
            if escaped || self.view.button(cx, ids!(presets.save_row.cancel)).clicked(actions) {
                self.close_preset_prompt(cx);
            } else if let Some((text, _)) = name_input.returned(actions) {
                self.commit_preset_prompt(cx, state, &edit, &text);
            } else if self.view.button(cx, ids!(presets.save_row.confirm)).clicked(actions) {
                let text = name_input.text();
                self.commit_preset_prompt(cx, state, &edit, &text);
            }
        }
        if self.view.button(cx, ids!(presets.row.copy_tip.copy_cfg)).clicked(actions) {
            let (source, settings) = capture_settings(state, &edit);
            let clip = presets::SlicerClipboard {
                source: source.clone(),
                settings: settings.clone(),
            };
            cx.copy_to_clipboard(&presets::clipboard_to_json(&clip));
            let what = if settings.is_empty() {
                "profile defaults".to_string()
            } else {
                plural(settings.len(), "setting")
            };
            cx.action(PrintAction::CopySlicerSettings { source: source.clone(), settings });
            cx.action(ShellAction::Notice {
                view: NoticeView::Plate,
                text: format!("Copied slicer settings from {source} ({what})."),
            });
        }
        if self.view.button(cx, ids!(presets.row.paste_tip.paste_cfg)).clicked(actions) {
            if let Some(clip) = &state.print.slicer_clipboard {
                apply_settings_to_target(cx, state, &edit, &clip.settings);
                let target_label = match &edit {
                    Editing::Global => "All objects".to_string(),
                    Editing::Parts(parts) if parts.len() == 1 => state
                        .plate
                        .parts
                        .get(parts[0])
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| "selected object".into()),
                    Editing::Parts(parts) => format!("{} objects", parts.len()),
                    Editing::Box { object, .. } => {
                        let solid = object.split_once('/').map_or(object.as_str(), |(_, s)| s);
                        crate::ui::overrides::box_name(solid)
                    }
                };
                cx.action(ShellAction::Notice {
                    view: NoticeView::Plate,
                    text: format!("Pasted slicer settings from {} onto {target_label}.", clip.source),
                });
            }
        }

        let source = match &edit {
            Editing::Parts(parts) if parts.len() == 1 => state.plate.parts.get(parts[0]),
            _ => None,
        };
        if let Some(row) = menu_picked(actions, COPY_MENU) {
            CopySettingsMenu::picked(cx, self.copy_menu.take().as_ref(), state, source, row);
        } else if self.copy_menu.is_some() && open_after(ui_actions(actions), COPY_MENU) == Some(false) {
            self.copy_menu = None;
        }
        if let (Some(anchor), Some(source)) = (dropdown_clicked(actions, COPY_MENU), source) {
            let (menu, items) = CopySettingsMenu::build(state, source);
            self.copy_menu = Some(menu);
            open_menu(cx, COPY_MENU, items, anchor, MenuPlace::Below);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if let Some(state) = scope.data.get::<AppState>() {
            self.sync_head(cx, state);
        }
        let step = self.view.draw_walk(cx, scope, walk);
        if let Some(key) = &self.reveal {
            let rect = self.view.widget(cx, ids!(body.rows)).borrow::<FabSlicerRows>().and_then(|rows| rows.row_rect(cx, key));
            if let Some(rect) = rect {
                self.reveal = None;
                self.view.scroll_shadow_view(cx, ids!(body)).scroll_into_view_abs(cx, rect);
            }
        }
        step
    }
}

// ===========================================================================
// The rows
// ===========================================================================

#[derive(Clone, Debug, PartialEq)]
struct Filter {
    edit: Editing,
    query: String,
    advanced: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Filter { edit: Editing::Global, query: String::new(), advanced: false }
    }
}

/// How a row reads right now (its control's look is reapplied only when this changes).
#[derive(Clone, Debug, PartialEq)]
struct RowLook {
    set: bool,
    mixed: bool,
    locked: bool,
    expanded: bool,
    /// The actual choices behind the displayed indices. The short list adds More after them.
    choices: Vec<(&'static str, &'static str)>,
}

enum RowEdit {
    Set(String),
    More,
}

#[derive(Script, Widget)]
pub struct FabSlicerRows {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[layout]
    layout: Layout,
    #[rust]
    templates: HashMap<LiveId, ScriptObjectRef>,
    #[rust]
    items: ComponentMap<LiveId, (WidgetRef, LiveId)>,
    /// What shows, in order; the index into the table for a setting's row.
    #[rust]
    rows: Vec<(LiveId, Option<usize>)>,
    #[rust]
    filter: Filter,
    #[rust]
    folded: HashSet<SettingGroup>,
    #[rust]
    synced: Option<(Filter, u64, u64, u64, Vec<SettingGroup>)>,
    #[rust]
    applied: HashMap<LiveId, RowLook>,
    /// Rows showing their full choice list, until the corresponding dropdown closes.
    #[rust]
    expanded: HashMap<usize, DropDownRef>,
    /// The hover tooltip of a group header's note; never inline, so hovering moves nothing.
    #[rust]
    hint: PropHint,
    #[redraw]
    #[rust]
    area: Area,
}

impl ScriptHook for FabSlicerRows {
    fn on_before_apply(&mut self, _vm: &mut ScriptVm, apply: &Apply, _scope: &mut Scope, _value: ScriptValue) {
        if apply.is_reload() {
            self.templates.clear();
        }
    }

    fn on_after_apply(&mut self, vm: &mut ScriptVm, apply: &Apply, scope: &mut Scope, value: ScriptValue) {
        if !apply.is_eval() {
            if let Some(obj) = value.as_object() {
                vm.vec_with(obj, |vm, vec| {
                    for kv in vec {
                        if let (Some(id), Some(t)) = (kv.key.as_id(), kv.value.as_object()) {
                            self.templates.insert(id, vm.new_object_ref(t));
                        }
                    }
                });
            }
        }
        if apply.is_reload() {
            for (_, (w, t)) in self.items.iter_mut() {
                if let Some(template) = self.templates.get(t) {
                    w.script_apply(vm, apply, scope, template.as_object().into());
                }
            }
            self.applied.clear();
            self.synced = None;
        }
    }
}

/// Semantics read the retained source, so give each generated control its own source object.
pub(crate) fn name_control(cx: &mut Cx, w: &WidgetRef, name: &str, role: &str) {
    let mut w = w.clone();
    let name = name.to_string();
    let role = role.to_string();
    cx.with_vm(|vm| {
        let source = w.script_source();
        let script = script! { __script_source__{a11y: {label: #(name) role: #(role)}} };
        let value = vm.eval_with_source(script, source);
        w.script_apply(vm, &Apply::New, &mut Scope::empty(), value);
    });
}

impl FabSlicerRows {
    fn item(&mut self, cx: &mut Cx, id: LiveId, template: LiveId) -> Option<WidgetRef> {
        if let Some((w, _)) = self.items.get(&id) {
            return Some(w.clone());
        }
        let value: ScriptValue = self.templates.get(&template)?.as_object().into();
        let w = cx.with_vm(|vm| WidgetRef::script_from_value(vm, value));
        cx.widget_tree_insert_child(self.uid, id, w.clone());
        self.items.insert(id, (w.clone(), template));
        Some(w)
    }

    /// A field's rect as drawn, for a setting shown here.
    pub fn row_rect(&self, cx: &Cx, key: &str) -> Option<Rect> {
        let id = setting_ids()[PRINT_SETTINGS.iter().position(|s| s.key == key)?].row;
        let (w, _) = self.items.get(&id).filter(|_| self.rows.iter().any(|(r, _)| *r == id))?;
        Some(w.area().rect(cx)).filter(|r| r.size.y > 0.0)
    }

    /// Open the group of a setting.
    pub fn unfold(&mut self, key: &str) {
        if let Some(s) = print_setting(key) {
            self.folded.remove(&s.group);
        }
    }

    fn parts<'a>(&self, state: &'a AppState) -> Vec<&'a PlatePart> {
        match &self.filter.edit {
            Editing::Global => Vec::new(),
            Editing::Parts(parts) => parts.iter().filter_map(|i| state.plate.parts.get(*i)).collect(),
            Editing::Box { part, .. } => state.plate.parts.get(*part).into_iter().collect(),
        }
    }

    /// The picked box's row for a setting (its first statement's); none unless a box is edited.
    fn box_row<'a>(&self, state: &'a AppState, s: &PrintSetting) -> Option<&'a ParamView> {
        let Editing::Box { object, part } = &self.filter.edit else { return None };
        state.params.part(*part)?.params.iter().find(|p| p.setting == Some(s.key) && p.objects.iter().any(|o| o == object))
    }

    /// The choices a row offers, as (value, label).
    fn choices(&self, state: &AppState, s: &PrintSetting, current: Option<&str>, expanded: bool) -> Vec<(&'static str, &'static str)> {
        let SettingKind::Choice(list) = s.kind else { return Vec::new() };
        let allowed = match self.box_row(state, s) {
            Some(p) => list.iter().copied().filter(|(_, l)| p.choices.iter().any(|c| c == l)).collect(),
            None => list.to_vec(),
        };
        if s.common.is_empty() || expanded {
            return allowed;
        }
        let mut short: Vec<_> = s.common.iter().filter_map(|(v, _)| allowed.iter().find(|(a, _)| a == v).copied()).collect();
        if let Some(&choice) = allowed.iter().find(|(v, _)| Some(*v) == current) {
            if !short.contains(&choice) { short.push(choice); }
        }
        short
    }

    /// Is this setting overridden here? (Any selected part, the project's global set, the box.)
    fn is_set(&self, state: &AppState, s: &PrintSetting) -> bool {
        match &self.filter.edit {
            Editing::Global => state.plate.settings.iter().any(|(k, _)| k == s.key),
            Editing::Parts(_) => self.parts(state).iter().any(|p| p.print.iter().any(|(k, _)| k == s.key)),
            Editing::Box { .. } => self.box_row(state, s).is_some_and(written),
        }
    }

    /// The value shown, and whether the selected parts disagree.
    fn shown_value<'a>(&self, state: &'a AppState, s: &'a PrintSetting) -> (String, bool) {
        if let Some(p) = self.box_row(state, s).filter(|p| written(p)) {
            return (setting_text(s, p, &state.params.shown_value(p)).unwrap_or_default(), false);
        }
        let parts = self.parts(state);
        match parts.split_first() {
            None => (global_value(state, s).to_string(), false),
            Some((first, rest)) => {
                let v = part_value(state, first, s);
                (v.to_string(), rest.iter().any(|p| !same_value(&state.print, s, part_value(state, p, s), v)))
            }
        }
    }

    fn configure(&mut self, cx: &mut Cx, index: usize, w: &WidgetRef, look: RowLook) {
        let ids = &setting_ids()[index];
        let s = &PRINT_SETTINGS[index];
        let id = ids.row;
        if self.applied.get(&id) == Some(&look) {
            return;
        }
        let first = !self.applied.contains_key(&id);
        let relabel = self.applied.get(&id).is_none_or(|old| old.expanded != look.expanded || old.choices != look.choices);
        if first {
            let reset = w.widget(cx, ids!(reset));
            name_control(cx, &reset, &format!("Remove override: {}", ids.name), "button");
        }
        let label = s.label.split(" (0 =").next().unwrap_or(s.label).to_string();
        let name = ids.name.as_str();
        if first || self.applied.get(&id).is_none_or(|old| old.locked != look.locked) {
            // A setting only the plate sets says why in its tooltip while objects are edited.
            let hint = match s.scope {
                SettingScope::Plate(why) if look.locked => format!("{}\n\n{why}", s.hint),
                _ => s.hint.to_string(),
            };
            let mut tip = w.widget(cx, ids!(row.value));
            script_apply_eval!(cx, tip, {text: #(hint)});
        }
        if first {
            let indent = if s.needs.is_empty() { 0.0 } else { 12.0 };
            let mut row = w.clone();
            script_apply_eval!(cx, row, {margin: mod.turtle.Inset{left: #(indent)}});
        }
        let inherited = !look.set;
        let marked = look.set;
        let mixed = look.mixed;
        let dim = inherited || mixed;
        let tint = if marked { 1.0 } else { 0.0 };
        match s.kind {
            SettingKind::Bool => {
                let mut check = w.widget(cx, ids!(check));
                if first { name_control(cx, &check, name, "check_box"); }
                script_apply_eval!(cx, check, {
                    text: #(label)
                    draw_bg +: {marked: #(tint)}
                    draw_text +: {color: if #(dim) {mod.theme.prop_ink_dim} else {mod.theme.color_text}}
                });
                check.set_disabled(cx, look.locked);
            }
            SettingKind::Number { min, max, step, unit } => {
                w.label(cx, ids!(row.label)).set_text(cx, &label);
                let suffix = if unit.is_empty() { String::new() } else { format!(" {unit}") };
                let precision = number_precision(step) as f64;
                let mut num = w.widget(cx, ids!(num));
                if first { name_control(cx, &num, name, "spin_button"); }
                script_apply_eval!(cx, num, {
                    min: #(min) max: #(max) step: #(step) precision: #(precision) suffix: #(suffix)
                    marked: #(marked) mixed: #(mixed) inherited: #(inherited)
                });
                w.value_input(cx, ids!(num)).set_read_only(cx, look.locked);
            }
            SettingKind::Choice(table) if s.key == SPARSE_PATTERN => {
                w.label(cx, ids!(row.label)).set_text(cx, &label);
                let mut cur = w.widget(cx, ids!(row.value.current));
                script_apply_eval!(cx, cur, {
                    draw_text +: {color: if #(dim) {mod.theme.prop_ink_dim} else {mod.theme.color_text}}
                });
                let _ = table;
            }
            SettingKind::Choice(table) => {
                w.label(cx, ids!(row.label)).set_text(cx, &label);
                let mut pick = w.widget(cx, ids!(pick));
                if first {
                    name_control(cx, &pick, name, "combo_box");
                }
                if relabel {
                    let dropdown = pick.as_drop_down();
                    let mut labels: Vec<String> = look.choices.iter().map(|(_, l)| l.to_string()).collect();
                    if !s.common.is_empty() {
                        if look.expanded {
                            dropdown.set_face_labels(cx, Vec::new());
                        } else {
                            dropdown.set_face_labels(cx, labels.clone());
                            for ((value, _), label) in look.choices.iter().zip(&mut labels) {
                                if let Some((_, note)) = s.common.iter().find(|(v, _)| v == value) {
                                    label.push_str(": ");
                                    label.push_str(note);
                                }
                            }
                            labels.push(MORE_PATTERNS.into());
                        }
                    }
                    dropdown.set_labels(cx, labels);
                }
                script_apply_eval!(cx, pick, {
                    marked: #(marked) mixed: #(mixed)
                    draw_text +: {color: if #(dim) {mod.theme.prop_ink_dim} else {mod.theme.color_text}}
                });
                pick.set_disabled(cx, look.locked);
                if table.len() <= TAB_CHOICES && s.common.is_empty() {
                    let mut seg = w.widget(cx, ids!(seg));
                    if first { name_control(cx, &seg, name, "radio_group"); }
                    if let Some(mut inner) = seg.borrow_mut::<SegmentedControl>().filter(|_| relabel) {
                        inner.options = look.choices.iter().map(|(_, l)| l.to_string()).collect();
                        inner.option_names = look.choices.iter().map(|(_, l)| format!("{name} {l}")).collect();
                    }
                    script_apply_eval!(cx, seg, {
                        marked: #(marked) mixed: #(mixed)
                        draw_text_selected +: {color: if #(dim) {mod.theme.prop_ink_dim} else {mod.theme.color_text}}
                    });
                    seg.set_disabled(cx, look.locked);
                }
            }
        }
        self.applied.insert(id, look);
    }

    fn head(&mut self, cx: &mut Cx, group: SettingGroup, overrides: usize) -> Option<WidgetRef> {
        let id = head_id(group);
        let w = self.item(cx, id, live_id!(Head))?;
        w.label(cx, ids!(hdr.title)).set_text(cx, group.title());
        let count = if overrides == 0 { String::new() } else { plural(overrides, "override") };
        w.label(cx, ids!(hdr.count)).set_text(cx, &count);
        w.widget(cx, ids!(hdr.count)).set_visible(cx, overrides > 0);
        let open = !self.folded.contains(&group);
        if w.as_prop_section().is_open(cx) != open { w.as_prop_section().set_is_open(cx, open, Animate::No); }
        self.rows.push((id, None));
        Some(w)
    }

    fn sync_row(&mut self, cx: &mut Cx, state: &AppState, index: usize, w: &WidgetRef) {
        let s = &PRINT_SETTINGS[index];
        let (value, mixed) = self.shown_value(state, s);
        let plate_only = matches!(s.scope, SettingScope::Plate(_));
        let locked = plate_only && !matches!(self.filter.edit, Editing::Global);
        let set = !locked && self.is_set(state, s);
        let expanded = s.key == SPARSE_PATTERN || (!s.common.is_empty() && self.expanded.contains_key(&index));
        let choices = self.choices(state, s, (!mixed).then_some(value.as_str()), expanded);
        let selected = choices.iter().position(|(v, _)| *v == value);
        // A retained unknown pattern, or one the box cannot set, has no selected menu entry.
        let mixed = mixed || (!s.common.is_empty() && selected.is_none());
        let allowed_for_browser = if s.key == SPARSE_PATTERN { choices.clone() } else { Vec::new() };
        self.configure(cx, index, w, RowLook { set, mixed, locked, expanded, choices });
        w.widget(cx, ids!(reset)).set_visible(cx, set);
        match s.kind {
            SettingKind::Bool => w.check_box(cx, ids!(check)).set_state(cx,
                if mixed { CheckState::Mixed } else if setting_on(s, &value) { CheckState::On } else { CheckState::Off }, Animate::No),
            SettingKind::Number { .. } => {
                let num = w.value_input(cx, ids!(num));
                if !num.borrow().is_some_and(|n| n.is_interacting()) {
                    let number = shown_number(&state.print, s, &value);
                    num.set_value(cx, number);
                    if let Some(mut n) = num.borrow_mut() {
                        n.inherited = !set;
                        n.mixed = mixed;
                        n.placeholder = if number == 0.0 && s.label.contains("(0 =") { "Auto".into() } else { String::new() };
                    }
                }
            }
            SettingKind::Choice(_) if s.key == SPARSE_PATTERN => {
                let shown_label = if mixed {
                    "Mixed"
                } else {
                    pattern_meta(&value).map(|m| m.label).unwrap_or(value.as_str())
                };
                w.label(cx, ids!(row.value.current)).set_text(cx, shown_label);
                if let Some(mut browser) = w.widget(cx, ids!(browser)).borrow_mut::<FabInfillBrowser>() {
                    browser.sync_state(
                        cx,
                        &setting_ids()[index].name,
                        allowed_for_browser,
                        &value,
                        set,
                        mixed,
                        locked,
                        &self.filter.query,
                    );
                }
            }
            SettingKind::Choice(_) => {
                if let Some(i) = selected {
                    w.segmented_control(cx, ids!(seg)).set_selected(cx, i);
                    w.drop_down(cx, ids!(pick)).set_selected_item(cx, i);
                }
            }
        }
    }

    /// Reconcile the rows only when what they show changes.
    fn sync(&mut self, cx: &mut Cx2d, state: &AppState) {
        // Dismissing the menu emits no Select action. Its face holds the pointer while open.
        let expanded = self.expanded.len();
        self.expanded.retain(|_, pick| {
            if cx.sweep_lock_area() == Some(pick.area()) { return true; }
            // Another overlay can hold the pointer above an open menu.
            let mut node = a11y_tree::Node::default();
            if let Some(inner) = pick.borrow() { inner.semantics(cx, &mut node); }
            node.states.contains(a11y_tree::States::EXPANDED)
        });
        if self.expanded.len() != expanded {
            self.synced = None;
        }
        let folded: Vec<SettingGroup> = SettingGroup::ALL.into_iter().filter(|g| self.folded.contains(g)).collect();
        // a box's rows come with the part's parameters, not the plate's revision
        let boxed = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for s in PRINT_SETTINGS.iter().filter(|s| fab_plate::REGION_SETTINGS.contains(&s.key)) {
                if let Some(p) = self.box_row(state, s) {
                    (written(p), format!("{:?} {:?}", state.params.shown_value(p), p.choices)).hash(&mut h);
                }
            }
            h.finish()
        };
        let key = (self.filter.clone(), state.plate.revision, state.print.base_revision, boxed, folded);
        if self.synced.as_ref() == Some(&key) {
            return;
        }
        for (_, (w, _)) in self.items.iter() { w.set_visible(cx, false); }
        self.rows.clear();
        let searching = !self.filter.query.is_empty();
        // a box: the settings it can set, every one (none is advanced there)
        let in_box = matches!(self.filter.edit, Editing::Box { .. });
        for group in SettingGroup::ALL {
            let in_group: Vec<usize> = (0..PRINT_SETTINGS.len()).filter(|i| PRINT_SETTINGS[*i].group == group).collect();
            let visible: Vec<usize> = in_group.iter().copied().filter(|i| {
                let s = &PRINT_SETTINGS[*i];
                if in_box && self.box_row(state, s).is_none() { return false; }
                let parent_on = fab_plate::needs_met(s, &|p| self.shown_value(state, p).0);
                if !parent_on { return false; }
                if searching { return matches_query(s, &self.filter.query); }
                in_box || self.is_set(state, s) || !s.advanced || self.filter.advanced
            }).collect();
            // Searching hides what does not match; a group with nothing to show goes.
            if visible.is_empty() {
                for i in &in_group {
                    if let Some((w, _)) = self.items.get(&setting_ids()[*i].row) {
                        w.set_visible(cx, false);
                    }
                }
                continue;
            }
            let overrides = in_group.iter().filter(|i| self.is_set(state, &PRINT_SETTINGS[**i])).count();
            if searching { self.folded.remove(&group); }
            let Some(section) = self.head(cx, group, overrides) else { continue };
            section.set_visible(cx, true);
            let start = self.rows.len();
            for index in visible {
                let s = &PRINT_SETTINGS[index];
                let ids = &setting_ids()[index];
                if let Some(mode) = ids.mode {
                    if s.label != s.mode {
                        if let Some(w) = self.item(cx, mode, live_id!(Mode)) {
                            w.set_visible(cx, true);
                            w.label(cx, ids!(value.title)).set_text(cx, s.mode);
                            self.rows.push((mode, None));
                        }
                    }
                }
                let template = match s.kind {
                    SettingKind::Bool => live_id!(Bool),
                    SettingKind::Number { .. } => live_id!(Num),
                    SettingKind::Choice(_) if s.key == SPARSE_PATTERN => live_id!(PatternBrowser),
                    SettingKind::Choice(c) if c.len() <= TAB_CHOICES && s.common.is_empty() => live_id!(Choice),
                    SettingKind::Choice(_) if !s.common.is_empty() => live_id!(PickNotes),
                    SettingKind::Choice(_) => live_id!(Pick),
                };
                let Some(w) = self.item(cx, ids.row, template) else { continue };
                w.set_visible(cx, true);
                self.sync_row(cx, state, index, &w);
                self.rows.push((ids.row, Some(index)));
            }
            let children = self.rows[start..].iter().filter_map(|(id, _)| self.items.get(id).map(|(w, _)| (*id, w.clone()))).collect();
            crate::ui::widgets::section_rows(cx, &section, children);
        }
        self.synced = Some(key);
    }

    /// One row's new value, if this event gave it one.
    fn edited(&self, cx: &mut Cx, actions: &Actions, index: usize, w: &WidgetRef) -> Option<RowEdit> {
        let s = &PRINT_SETTINGS[index];
        match s.kind {
            SettingKind::Bool => w.check_box(cx, ids!(check)).changed(actions).map(|v| if v { "1".into() } else { "0".into() }),
            SettingKind::Number { .. } => w.value_input(cx, ids!(num)).ended(actions).and_then(|v| number_text(s, v)),
            SettingKind::Choice(_) if s.key == SPARSE_PATTERN => w
                .widget(cx, ids!(browser))
                .borrow::<FabInfillBrowser>()
                .and_then(|b| b.selected_action(actions)),
            SettingKind::Choice(_) => {
                let i = w.segmented_control(cx, ids!(seg)).selected(actions).or_else(|| w.drop_down(cx, ids!(pick)).selected(actions))?;
                let look = self.applied.get(&setting_ids()[index].row)?;
                if !s.common.is_empty() && !look.expanded && i == look.choices.len() {
                    return Some(RowEdit::More);
                }
                look.choices.get(i).map(|(v, _)| v.to_string())
            }
        }.map(RowEdit::Set)
    }

    /// Send a row's edit. A value equal to what it would inherit is no override at all. It
    /// goes out even when the plate shows that already: an edit still on its way may not.
    fn commit(&self, cx: &mut Cx, state: &AppState, s: &PrintSetting, value: Option<String>) {
        match &self.filter.edit {
            Editing::Global => {
                let base = state.print.base_values.get(s.key).map(String::as_str).filter(|v| !v.is_empty() && *v != "nil").unwrap_or(s.default);
                let value = value.filter(|v| !same_value(&state.print, s, v, base));
                cx.action(PartAction::SetPlateSetting { key: s.key.into(), value });
            }
            Editing::Parts(_) => {
                let objects: Vec<String> = self.parts(state).iter().map(|p| p.object.clone()).collect();
                let value = value.filter(|v| !same_value(&state.print, s, v, global_value(state, s)));
                cx.action(PartAction::SetPrintSetting { objects, key: s.key.into(), value });
            }
            // a box's setting: written in its statement, or (its part's own value, or a reset)
            // taken out of it
            Editing::Box { part, .. } => {
                let (Some(p), Some(owner)) = (self.box_row(state, s), state.params.part(*part)) else { return };
                let own = state.plate.parts.get(*part).map(|pp| part_value(state, pp, s));
                match value.filter(|v| own.is_none_or(|o| !same_value(&state.print, s, v, o))) {
                    Some(v) => {
                        if let Some(value) = param_value(s, p, &v) {
                            cx.action(ParamAction::Commit { object: owner.object.clone(), key: p.key.clone(), value });
                        }
                    }
                    None if written(p) => cx.action(PartAction::ResetAreaSetting { key: p.key.clone() }),
                    None => {}
                }
            }
        }
    }
}

impl Widget for FabSlicerRows {
    fn visit_cancel(&self, visit: &mut dyn FnMut(LiveId, WidgetRef)) -> bool {
        for group in SettingGroup::ALL {
            let id = head_id(group);
            if let Some((w, _)) = self.items.get(&id) { if w.visible() { visit(id, w.clone()); } }
        }
        true
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        crate::ui::widgets::section_headers(cx, event, self.items.iter().filter(|(_, (_, t))| *t == live_id!(Head)).map(|(_, (w, _))| w));
        let claimed_before = event.pointer_claimed_area();
        for group in SettingGroup::ALL {
            if let Some((w, _)) = self.items.get(&head_id(group)) {
                if w.visible() { w.handle_event(cx, event, scope); }
            }
        }
        if let Event::MouseMove(e) = event {
            let claimed = event.pointer_claimed_area();
            // A claim made by a header is already an accepted hit in this subtree.
            let pointer = if claimed != claimed_before && !claimed.is_empty() {
                Some(e.abs)
            } else {
                match event.hits(cx, self.area) {
                    Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => Some(e.abs),
                    _ => None,
                }
            };
            let over = pointer.and_then(|pos| SettingGroup::ALL.into_iter().filter(|g| !g.note().is_empty()).find_map(|g| {
                let (w, _) = self.items.get(&head_id(g)).filter(|(w, _)| w.visible())?;
                let rect = w.widget(cx, ids!(hdr)).area().rect(cx);
                rect.contains(pos).then_some((head_id(g), rect, g.note()))
            }));
            self.hint.hover(cx, self.uid, over);
        }
        let Event::Actions(actions) = event else { return };
        let Some(state) = scope.data.get::<AppState>() else { return };
        for group in SettingGroup::ALL {
            if let Some((w, _)) = self.items.get(&head_id(group)) {
                for action in actions.filter_widget_actions_cast::<FoldHeaderAction>(w.widget_uid()) {
                    match action {
                        FoldHeaderAction::Opening => { self.folded.remove(&group); }
                        FoldHeaderAction::Closing => { self.folded.insert(group); }
                        _ => continue,
                    }
                    self.redraw(cx);
                }
            }
        }
        let mut more = None;
        for (id, index) in &self.rows {
            let Some(index) = index else { continue };
            let s = &PRINT_SETTINGS[*index];
            let Some((w, _)) = self.items.get(id) else { continue };
            if w.button(cx, ids!(reset)).clicked(actions) {
                self.commit(cx, state, s, None);
                continue;
            }
            if matches!(s.scope, SettingScope::Plate(_)) && !matches!(self.filter.edit, Editing::Global) {
                continue;
            }
            match self.edited(cx, actions, *index, w) {
                Some(RowEdit::Set(value)) => self.commit(cx, state, s, Some(value)),
                Some(RowEdit::More) => more = Some((*index, w.clone())),
                None => {}
            }
        }
        if let Some((index, w)) = more {
            let dropdown = w.drop_down(cx, ids!(pick));
            self.expanded.insert(index, dropdown.clone());
            self.sync_row(cx, state, index, &w);
            if let Some(mut pick) = dropdown.borrow_mut() { pick.set_active(cx); };
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        self.sync(cx, state);
        cx.begin_turtle(walk, self.layout);
        // the groups in the order they were dragged into, one held by its grip last (over the
        // others), each at its offset while one moves (`section_reorder`)
        let held = crate::ui::widgets::held_section(cx, SLICER_ORDER);
        let mut groups = ordered_groups(cx);
        if let Some(i) = groups.iter().position(|g| Some(head_id(*g)) == held) {
            let g = groups.remove(i);
            groups.push(g);
        }
        for group in groups {
            let id = head_id(group);
            let Some((w, _)) = self.items.get(&id).cloned() else { continue };
            if !w.visible() { continue; }
            let offset = crate::ui::widgets::section_offset(cx, SLICER_ORDER, id);
            let mut walk = w.walk(cx);
            walk.margin.top += offset;
            walk.margin.bottom -= offset;
            w.draw_walk_all(cx, &mut Scope::empty(), walk);
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}
