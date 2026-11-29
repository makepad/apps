//! [`FabColorMap`]: the print's colours on the printer. Each [`FabColorLink`] is one colour
//! of the palette: its design swatch, name and whether its slot is saved or picked
//! automatically, then → the slot it prints from (the spool's swatch, the tray, the
//! material) as a dropdown. The Part panel's Colours list uses the same row: a press on the
//! design opens its editor; a press on the slot opens the printer's trays to pick one.
//! Every hint is a hover tooltip; nothing moves under the pointer.
//!
//! It reads `PrintState::colors` (made on printer reports and project changes) and edits only
//! through [`PartAction`]s. It reads the published mapping, never resolves trays while drawing.

use super::colours::{hex, mapping_text, mapping_tip, tray_menu, tray_pick, tray_tip, How, Row, TrayState};
use super::trays::DrawFabChip;
use super::*;
use crate::api::{AppState, PartAction};
use crate::ui::popover::{display_rgb, menu_picked, open_menu, MenuPlace};
use makepad_widgets_core::property::PropHint;
use makepad_widgets_extras::color::ColorPickerWidgetRefExt;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    mod.widgets.FabColorLinkBase = #(FabColorLink::register_widget(vm))
    mod.widgets.FabColorLink = set_type_default() do mod.widgets.FabColorLinkBase{
        width: Fill
        height: Fit
        color_text: fab.color_text
        color_dim: fab.color_text_dim
        color_border: fab.color_border_light
        color_warning: fab.color_warning
        color_error: fab.color_error
        draw_chip: mod.draw.DrawFabChip{}
        draw_name: mod.draw.DrawText{
            color: fab.color_text
            text_style: theme.font_regular{ font_size: fab.font_size_ui }
        }
        draw_small: mod.draw.DrawText{
            color: fab.color_text_dim
            text_style: theme.font_regular{ font_size: fab.font_size_small }
        }
        draw_warn: mod.draw.DrawText{
            color: fab.color_editor
            ink_centered: true
            text_style: theme.font_bold{ font_size: fab.font_size_small }
        }
        // The design colour's editor: a popover under the swatch, in the window's overlay. It
        // draws through a texture so the whole card fades as one (`fade`, the `open` states).
        Editor := CachedView{
            width: 260 height: Fit
            draw_bg +: {
                fade: instance(0.0)
                pixel: fn() {
                    return self.image.sample(self.pos * self.scale + self.shift) * self.fade
                }
            }
            animator: Animator{
                open: {
                    default: @off
                    off: AnimatorState{
                        from: {all: Forward {duration: 0.12}}
                        apply: {draw_bg: {fade: 0.0}}
                    }
                    on: AnimatorState{
                        from: {all: Forward {duration: 0.16}}
                        apply: {draw_bg: {fade: 1.0}}
                    }
                }
            }
            card := View{
                width: Fill height: Fit flow: Down spacing: 6
                padding: Inset{left: 8 right: 8 top: 8 bottom: 8}
                show_bg: true
                draw_bg +: {
                    pixel: fn() {
                        let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                        sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, fab.radius_lg)
                        sdf.fill_keep(fab.color_popover)
                        sdf.stroke(fab.color_popover_border, 1.0)
                        return sdf.result
                    }
                }
                title := mod.widgets.FabLabelSmall{ width: Fill text: "" }
                picker := mod.widgets.ColorPicker{ width: Fill popover: false with_alpha: false }
                buttons := View{
                    width: Fill height: Fit flow: Right spacing: 6
                    material := mod.widgets.FabButton{ text: "Use the design colour" }
                    Filler{}
                    done := mod.widgets.FabButton{ text: "Done" }
                }
            }
        }
    }

    mod.widgets.FabColorMapBase = #(FabColorMap::register_widget(vm))
    mod.widgets.FabColorMap = set_type_default() do mod.widgets.FabColorMapBase{
        width: Fill
        height: Fit
        draw_small: mod.draw.DrawText{
            color: fab.color_text_dim
            text_style: theme.font_regular{ font_size: fab.font_size_small }
        }
        Row := mod.widgets.FabColorLink{}
    }
}

const ROW_H: f64 = 36.0;
const SWATCH: f64 = 20.0;
const WARN: f64 = 16.0;
/// The slot dropdown: the spool's swatch, the tray and the material, the chevron.
const SLOT_W: f64 = 112.0;
/// The room a row keeps for the colour's name beside its swatch. A row narrower than that
/// with its slot beside it puts the slot on a line of its own under the name.
const NAME_MIN: f64 = 48.0;
/// From the row's left edge to the name: the swatch and the gaps round it.
const NAME_X: f64 = 4.0 + SWATCH + 6.0;
/// A line of the note under a row (why an automatic pick moved).
const NOTE_LINE: f64 = 14.0;

/// What a Part panel row's tray pick prints from the tray picked: these parts (`paint`
/// empty), or those painted materials (their colour values) of the one part. The same edit as
/// the part menu's Material flyout: in the colour already there, or a new one saved there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartPick {
    pub objects: Vec<String>,
    pub paint: Vec<[f32; 3]>,
}

/// What a place in a row is (for the press and the tooltip).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Swatch,
    Mapping,
    Tray,
    /// The ≠ between the design and the slot: the spool's colour is not the design's.
    Differs,
    Warn,
}

impl Spot {
    fn key(self) -> Option<u64> {
        match self {
            Self::Swatch => Some(1), Self::Tray => Some(2),
            Self::Differs => Some(3), Self::Warn => Some(4), Self::Mapping => None,
        }
    }
}

#[derive(Script, Widget)]
pub struct FabColorLink {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_chip: DrawFabChip,
    #[live]
    draw_name: DrawText,
    #[live]
    draw_small: DrawText,
    #[live]
    draw_warn: DrawText,
    #[live]
    color_text: Vec4f,
    #[live]
    color_dim: Vec4f,
    #[live]
    color_border: Vec4f,
    #[live]
    color_warning: Vec4f,
    #[live]
    color_error: Vec4f,
    /// The published mapping row supplied by the colour map or selected Part panel.
    #[rust]
    pub row: Option<Row>,
    /// The part's own colour (its `color:`), first in the Part panel's list.
    #[rust]
    pub base: bool,
    /// In the Part panel: what a tray pick prints from that tray (the part, or its painted
    /// materials). `None` (the Print tab's list): a pick maps the colour itself there.
    #[rust]
    pub part: Option<PartPick>,
    #[rust]
    template: Option<ScriptObjectRef>,
    #[rust]
    editor: Option<WidgetRef>,
    /// The colour whose design colour the editor changes.
    #[rust]
    editing: Option<String>,
    /// The editor is fading out: still drawn, no longer handed events, until `close_timer`.
    #[rust]
    closing: bool,
    #[rust]
    close_timer: Timer,
    /// The overlay the editor draws in, over every panel, and its card's rect there.
    #[rust]
    overlay: Option<DrawList2d>,
    #[rust]
    panel_rect: Rect,
    /// The pointer lock the open editor holds, on the row's area (renewed as the row redraws), so
    /// the widgets under the popover take no hovers or presses through it.
    #[rust]
    lock_area: Area,
    /// The target and colour whose tray menu is up.
    #[rust]
    menu_for: Option<(EditOwner, String)>,
    /// The tray whose contents menu is up (a right-click on the slot while the printer does
    /// not report).
    #[rust]
    tray_editing: Option<(EditOwner, super::colours::Position)>,
    #[rust]
    published: Option<(EditOwner, Option<PartPick>)>,
    #[rust]
    retire_binding: bool,
    /// Each drawn spot: its rect, row (colour name) and kind.
    #[rust]
    spots: Vec<(Rect, String, Spot)>,
    #[rust]
    hint: PropHint,
    #[rust]
    area: Area,
    #[rust]
    text: String,
}

impl ScriptHook for FabColorLink {
    fn on_after_apply(&mut self, vm: &mut ScriptVm, apply: &Apply, _scope: &mut Scope, value: ScriptValue) {
        if !apply.is_eval() {
            if let Some(obj) = value.as_object() {
                vm.vec_with(obj, |vm, vec| {
                    for kv in vec {
                        if kv.key.as_id() == Some(live_id!(Editor)) {
                            if let Some(t) = kv.value.as_object() {
                                self.template = Some(vm.new_object_ref(t));
                            }
                        }
                    }
                });
            }
        }
        if apply.is_reload() {
            // A reloaded template builds a new editor: the open one goes, closed. Its pointer
            // lock names an area the row draws again, which the window then lets go of.
            self.editor = None;
            self.editing = None;
            self.closing = false;
        }
    }
}

impl Drop for FabColorLink {
    /// A row dropped with its editor up hands its pointer lock to the window to release.
    fn drop(&mut self) {
        if !self.lock_area.is_empty() {
            makepad_widgets_core::family_api::orphan_sweep_locks(&[self.lock_area]);
        }
    }
}

pub(super) fn to_srgb(c: [f32; 3]) -> Vec4f {
    let [r, g, b] = display_rgb(c);
    vec4(r, g, b, 1.0)
}

/// Keep compact row labels on one line without changing the row's geometry.
pub(super) fn ellipsis(cx: &mut Cx2d, draw: &DrawText, text: &str, room: f64) -> String {
    let width = |cx: &mut Cx2d, s: &str| draw.prepare_single_line_run(cx, s).map(|r| r.width_in_lpxs as f64).unwrap_or(0.0);
    if width(cx, text) <= room {
        return text.to_string();
    }
    if width(cx, "…") > room {
        return String::new();
    }
    let mut out = text.to_string();
    while !out.is_empty() && width(cx, &format!("{out}…")) > room {
        out.pop();
    }
    out.push('…');
    out
}

/// A round mark with a glyph: "!" for a row's warnings, "≠" where the spool's colour differs from the design's.
pub(super) fn warning_mark(cx: &mut Cx2d, chip: &mut DrawFabChip, text: &mut DrawText, rect: Rect, color: Vec4f, glyph: &str) {
    chip.spool = 0.0;
    chip.empty = 0.0;
    chip.radius = (rect.size.y * 0.5) as f32;
    chip.ring_width = 1.0;
    chip.fill = color;
    chip.ring = vec4(0.0, 0.0, 0.0, 0.0);
    chip.draw_abs(cx, rect);
    let size = text.layout(cx, 0.0, 0.0, None, false, Align::default(), glyph).size_in_lpxs;
    text.draw_abs(cx, rect.pos + dvec2((rect.size.x - size.width as f64) * 0.5, (rect.size.y - size.height as f64) * 0.5), glyph);
}

/// `text` in lines that fit `room`, words kept whole (one wider than the room is cut).
pub(super) fn wrapped(cx: &mut Cx2d, draw: &DrawText, text: &str, room: f64) -> Vec<String> {
    let width = |cx: &mut Cx2d, s: &str| draw.prepare_single_line_run(cx, s).map(|r| r.width_in_lpxs as f64).unwrap_or(0.0);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && width(cx, &longer) > room {
            lines.push(std::mem::replace(&mut line, word.to_string()));
        } else {
            line = longer;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines.into_iter().map(|l| ellipsis(cx, draw, &l, room)).collect()
}

/// How the row has its slot: "saved" (with the project), "auto" (picked, not saved).
fn how_word(row: &Row) -> &'static str {
    match row.how {
        How::Saved => "saved",
        How::Auto => "auto",
        How::None => "",
    }
}

/// Why an automatic pick moved the colour to its nozzle, when it did.
fn moved_note(row: &Row, heads: &[String]) -> Option<String> {
    let mv = row.moved.as_ref().filter(|mv| row.how == How::Auto && !mv.stays)?;
    Some(format!("Picked for the {} nozzle: {}", heads.get(mv.head)?.to_ascii_lowercase(), mv.why()))
}

/// The slot's material line: the tray's material type and the spool's colour ("PLA light grey").
fn material_text(row: &Row) -> String {
    let mut what = Vec::new();
    let kind = row.type_label();
    if !kind.is_empty() && kind != "?" {
        what.push(kind);
    }
    if let Some([r, g, b, _]) = row.spool() {
        what.push(super::colours::colour_word([r, g, b]).into());
    }
    what.join(" ")
}

/// Why a row has its ! mark: each warning, one a line.
fn warnings_text(row: &Row) -> String {
    row.warnings.iter().map(|w| w.text()).collect::<Vec<_>>().join("\n")
}

/// The "base" tag beside the part's own colour, unless its name says so already ("Base").
fn base_tag(name: &str) -> bool {
    !name.split_whitespace().any(|w| w.eq_ignore_ascii_case("base"))
}

fn row_text(row: &Row, heads: &[String]) -> String {
    if row.unassigned() {
        return format!("{}: no tray", row.name);
    }
    let how = how_word(row);
    let how = if how.is_empty() { String::new() } else { format!(", {how}") };
    let warnings = row.warnings.iter().map(|w| format!("; {}", w.text())).collect::<String>();
    format!("{}: design {}, prints on {}{}{how}{warnings}", row.name, hex(row.design), mapping_text(row, heads), if row.mismatch.is_some() { " (differs from the design)" } else { "" })
}

fn to_linear(c: Vec4f) -> [f32; 3] {
    let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    [f(c.x), f(c.y), f(c.z)]
}

/// The tooltip of a spot of a row.
fn tip(state: &AppState, row: &Row, spot: Spot) -> String {
    let m = &state.print.colors;
    if row.used && row.unassigned() {
        return super::colours::UNASSIGNED_TIP.into();
    }
    // An automatic pick moved for the print to change filament less says why.
    let moved = row.moved.as_ref().filter(|m| row.how == How::Auto && !m.stays).map(|mv| format!("Picked automatically for the {} nozzle: {}", m.layout.heads[mv.head].to_ascii_lowercase(), mv.why()));
    let pick = if m.layout.live && !state.print.target_printer().is_some_and(|p| p.virtual_printer) { "Press to pick a tray" } else { "Press to pick a tray; right-click to set what its tray holds" };
    match spot {
        Spot::Swatch => [Some(mapping_tip(row, &m.layout.heads)), moved].into_iter().flatten().collect::<Vec<_>>().join("\n"),
        Spot::Mapping => [Some(mapping_tip(row, &m.layout.heads)), moved, Some(pick.into())].into_iter().flatten().collect::<Vec<_>>().join("\n"),
        Spot::Tray => {
            let parts = state.plate.parts.iter().filter(|p| p.print_color == row.name).count();
            let what = if parts > 0 { format!("{parts} part{}", if parts == 1 { "" } else { "s" }) } else if row.used { "paint".into() } else { "nothing on the plate".into() };
            let what = if state.print.unprinted.contains(&row.name) { format!("{what}, but the slice prints nothing in it: paint covers it all") } else { what };
            let how = match row.how {
                How::Saved => format!("Saved for {}", m.layout.printer),
                How::Auto => moved.map_or_else(|| "Picked automatically (pick a tray to keep it)".into(), |m| format!("{m} (pick a tray to keep it)")),
                How::None => String::new(),
            };
            let tray = row.tray.as_ref().map(|t| tray_tip(t, &m.layout)).unwrap_or_default();
            [format!("{}: {what}", row.name), mapping_tip(row, &m.layout.heads), how, tray, pick.into()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")
        }
        Spot::Differs => mapping_tip(row, &m.layout.heads),
        Spot::Warn => format!("{}\n{}", warnings_text(row), mapping_tip(row, &m.layout.heads)),
    }
}

/// Capture the plate destination when its colour map is drawn. Open tray menus retain a copy.
pub fn capture_tray_owner(owner: &mut EditOwner, state: &PrintState) {
    owner.capture(PrinterScope::Target, state);
}

impl FabColorLink {
    fn menu_id(&self) -> LiveId {
        LiveId::from_str(&format!("fab_color_tray:{:?}", self.uid))
    }

    fn tray_edit_id(&self) -> LiveId {
        LiveId::from_str(&format!("fab_color_tray_edit:{:?}", self.uid))
    }

    fn editor(&mut self, cx: &mut Cx) -> Option<WidgetRef> {
        if self.editor.is_none() {
            let template = self.template.as_ref()?;
            let value = template.as_object().into();
            let w = cx.with_vm(|vm| WidgetRef::script_from_value(vm, value));
            cx.widget_tree_insert_child(self.uid, live_id!(editor), w.clone());
            self.editor = Some(w);
        }
        self.editor.clone()
    }

    /// Open the design colour's editor for `row`: it fades in under the swatch.
    fn open_editor(&mut self, cx: &mut Cx, row: &Row) -> bool {
        let Some(e) = self.editor(cx) else { return false };
        self.editing = Some(row.name.clone());
        self.closing = false;
        cx.stop_timer(self.close_timer);
        e.label(cx, ids!(title)).set_text(cx, &format!("{}: model colour", row.name));
        e.color_picker(cx, ids!(picker)).set_color(cx, to_srgb(row.design));
        e.button(cx, ids!(buttons.material)).set_enabled(cx, row.over.is_some());
        e.as_view().animator_play(cx, ids!(open.on));
        self.relock(cx);
        self.redraw_overlay(cx);
        true
    }

    /// Close the editor: with `fade` it fades out (drawn until the fade ends, deaf meanwhile),
    /// else it goes at once.
    fn close_editor(&mut self, cx: &mut Cx, fade: bool) {
        if self.editing.take().is_none() {
            return;
        }
        self.unlock(cx);
        if let Some(e) = &self.editor {
            if fade {
                e.as_view().animator_play(cx, ids!(open.off));
            } else {
                e.as_view().animator_cut(cx, ids!(open.off));
            }
        }
        cx.stop_timer(self.close_timer);
        self.closing = fade;
        if fade {
            self.close_timer = cx.start_timeout(0.14);
        } else {
            self.panel_rect = Rect::default();
        }
        self.redraw_overlay(cx);
    }

    /// The overlay and the row (the swatch's ring) again; the whole window when the overlay
    /// goes, so what it covered draws again.
    fn redraw_overlay(&mut self, cx: &mut Cx) {
        if let Some(list) = &self.overlay {
            list.redraw(cx);
        }
        cx.redraw_area(self.area);
        if self.editing.is_none() && !self.closing {
            cx.redraw_all();
        }
    }

    /// Hold the pointer lock on the row's area as it is now (a redraw hands the row a new one,
    /// and the window lets go of a lock on an area that was drawn again).
    fn relock(&mut self, cx: &mut Cx) {
        if self.area.is_empty() || self.lock_area == self.area {
            return;
        }
        if !self.lock_area.is_empty() {
            cx.sweep_unlock(self.lock_area);
        }
        cx.sweep_lock(self.area);
        self.lock_area = self.area;
    }

    fn unlock(&mut self, cx: &mut Cx) {
        if !self.lock_area.is_empty() {
            cx.sweep_unlock(self.lock_area);
            self.lock_area = Area::Empty;
        }
    }

    /// Whether this row's lock is the innermost one: a menu opened over the editor takes the
    /// pointer from it, and it must not take it back.
    fn lock_on_top(&self, cx: &Cx) -> bool {
        cx.sweep_lock_area() == Some(self.lock_area)
    }

    fn publish_binding(&mut self, cx: &mut Cx, state: &AppState) {
        if let Some((owner, part)) = &self.published {
            if !self.retire_binding && owner.matches(&state.print) && part == &self.part { return; }
            cx.a11y.retire_parts(self.uid.0);
            self.redraw(cx);
            self.menu_for = None;
            self.tray_editing = None;
        }
        let mut owner = EditOwner::default();
        capture_tray_owner(&mut owner, &state.print);
        self.published = Some((owner, self.part.clone()));
        self.retire_binding = false;
    }

    fn current_owner(&mut self, state: &AppState, name: &str) -> Option<&EditOwner> {
        let (owner, part) = self.published.as_ref()?;
        self.retire_binding |= !owner.matches(&state.print) || part != &self.part
            || part.as_ref().is_some_and(|pick| !pick.matches(state, name, self.base));
        (!self.retire_binding).then_some(owner)
    }

    fn press(&mut self, cx: &mut Cx, state: &AppState, name: &str, spot: Spot, rect: Rect) -> bool {
        let m = &state.print.colors;
        let Some(row) = m.row(name) else { return false };
        if (self.part.is_none() && !row.used && row.implicit)
            || (spot == Spot::Differs && row.mismatch.is_none())
            || (spot == Spot::Warn && row.warnings.is_empty()) { return false; }
        let Some(owner) = self.current_owner(state, name) else { return false };
        match spot {
            Spot::Swatch => {
                if self.editing.as_deref() == Some(name) {
                    self.close_editor(cx, true);
                } else {
                    return self.open_editor(cx, row);
                }
            }
            Spot::Mapping | Spot::Tray | Spot::Differs | Spot::Warn => {
                let owner = owner.clone();
                self.close_editor(cx, true);
                self.menu_for = Some((owner, row.name.clone()));
                open_menu(cx, self.menu_id(), tray_menu(m, row.pos), rect, MenuPlace::Below);
            }
        }
        true
    }
}

impl Widget for FabColorLink {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Group;
        makepad_platform::a11y::set_string(&mut node.name, self.row.as_ref().map_or("", |r| r.name.as_str()));
        makepad_platform::a11y::set_string(&mut node.value, &self.text);
    }

    fn semantics_parts(&self, _cx: &Cx, out: &mut Vec<(u64, Option<u64>, a11y_tree::Node)>) {
        for (rect, name, spot) in &self.spots {
            let Some(key) = spot.key() else { continue };
            let mut node = a11y_tree::Node {
                role: a11y_tree::Role::Button,
                bounds: makepad_platform::a11y::semantic_rect(*rect),
                actions: a11y_tree::Actions::PRESS,
                ..Default::default()
            };
            let label = match spot {
                Spot::Swatch => format!("{name} design colour"),
                Spot::Differs => format!("{name} differs: its spool's colour is not the design's"),
                Spot::Warn => format!("{name} warning: {}", self.row.as_ref().map(warnings_text).unwrap_or_default().replace('\n', "; ")),
                _ => self.text.clone(),
            };
            makepad_platform::a11y::set_string(&mut node.name, &label);
            out.push((key, None, node));
        }
    }

    fn handle_action(&mut self, cx: &mut Cx, request: &a11y_tree::ActionRequest, scope: &mut Scope) -> a11y_tree::ActionResult {
        use a11y_tree::{ActionResult, Actions};
        let Some(key) = cx.a11y.action_part_key(request.node) else {
            return if request.node == a11y_tree::NodeId::widget(self.uid.0) { ActionResult::Unhandled } else { ActionResult::Unsupported };
        };
        if matches!(request.action, Actions::SELECT | Actions::TOGGLE) { return ActionResult::Unsupported; }
        if request.action != Actions::PRESS { return ActionResult::Unhandled; }
        let Some(state) = scope.data.get::<AppState>() else { return ActionResult::Disabled };
        let Some((rect, name, spot)) = self.spots.iter().find(|(_, _, spot)| spot.key() == Some(key)).cloned() else { return ActionResult::Unsupported };
        if self.press(cx, state, &name, spot, rect) { ActionResult::Handled } else { ActionResult::Unsupported }
    }

    fn visit_cancel(&self, visit: &mut dyn FnMut(LiveId, WidgetRef)) -> bool {
        if let Some(e) = &self.editor {
            visit(live_id!(editor), e.clone());
        }
        true
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if self.close_timer.is_event(event).is_some() {
            self.closing = false;
            self.panel_rect = Rect::default();
            self.redraw_overlay(cx);
        }
        if let (Some(e), Some(_)) = (self.editor.clone(), &self.editing) {
            if matches!(event, Event::KeyDown(ke) if ke.key_code == KeyCode::Escape) && self.lock_on_top(cx) {
                self.close_editor(cx, true);
                return;
            }
            // A press outside the card and the swatch closes the editor and is the editor's:
            // nothing under it takes the press.
            if let Event::MouseDown(me) = event {
                let on_swatch = self.spots.iter().any(|(r, _, spot)| *spot == Spot::Swatch && r.contains(me.abs));
                if !self.panel_rect.contains(me.abs) && !on_swatch {
                    let on_top = self.lock_on_top(cx);
                    self.close_editor(cx, true);
                    if on_top && me.handled.get().is_empty() {
                        me.handled.set(self.area);
                    }
                    return;
                }
            }
            // The card's controls hit-test with no lock of their own: the lock is lifted while
            // they are handed the event, and taken again after (only when it is the innermost).
            let held = self.lock_on_top(cx);
            if held {
                cx.sweep_unlock(self.lock_area);
            }
            e.handle_event(cx, event, scope);
            if held && self.editing.is_some() {
                cx.sweep_lock(self.lock_area);
            }
        }
        let uid = self.uid;
        if let Event::MouseMove(e) = event {
            let over = self.spots.iter().find(|(r, _, spot)| *spot != Spot::Swatch && r.contains(e.abs)).cloned();
            let text = over.as_ref().and_then(|(_, name, spot)| {
                let state = scope.data.get::<AppState>()?;
                let row = state.print.colors.row(name)?;
                Some(tip(state, row, *spot))
            });
            match (over, text) {
                (Some((r, name, spot)), Some(t)) => {
                    let id = LiveId::from_str(&format!("{name}:{spot:?}"));
                    self.hint.hover(cx, uid, Some((id, r, t.as_str())));
                }
                _ => self.hint.clear(cx, uid),
            }
        }
        match event.hits(cx, self.area) {
            Hit::FingerDown(_) | Hit::FingerHoverOut(_) => self.hint.clear(cx, uid),
            // An offline or virtual tray's contents can be set by hand.
            Hit::FingerUp(fe) if fe.device.mouse_button().is_some_and(|b| b.is_secondary()) => {
                if !fe.is_over || fe.cancelled {
                    return;
                }
                let Some(state) = scope.data.get::<AppState>() else { return };
                let Some((owner, _)) = self.published.as_ref().filter(|(owner, _)| owner.matches(&state.print)) else { return };
                let m = &state.print.colors;
                let tray = self.spots.iter().find(|(r, _, spot)| *spot == Spot::Mapping && r.contains(fe.abs)).and_then(|(_, name, _)| m.row(name)).and_then(|row| row.pos).filter(|_| !m.layout.live || state.print.target_printer().is_some_and(|p| p.virtual_printer)).and_then(|pos| m.layout.tray(pos));
                if let Some(t) = tray {
                    self.tray_editing = Some((owner.clone(), t.pos));
                    self.hint.clear(cx, uid);
                    open_menu(cx, self.tray_edit_id(), super::colours::tray_edit_menu(t, &m.layout.heads), Rect { pos: fe.abs, size: dvec2(0.0, 0.0) }, MenuPlace::At);
                }
            }
            Hit::FingerUp(fe) if fe.is_over && !fe.cancelled => {
                if let Some((rect, name, spot)) = self.spots.iter().find(|(r, _, _)| r.contains(fe.abs)).cloned() {
                    self.hint.clear(cx, uid);
                    if let Some(state) = scope.data.get::<AppState>() {
                        self.press(cx, state, &name, spot, rect);
                    }
                }
            }
            _ => {}
        }
        let Event::Actions(actions) = event else { return };
        let Some(state) = scope.data.get::<AppState>() else { return };
        if let Some(pick) = menu_picked(actions, self.tray_edit_id()) {
            if let (Some((owner, pos)), Some(edit)) = (self.tray_editing.take(), super::colours::tray_edit_pick(pick)) {
                cx.action(super::PrintAction::EditTray(owner, pos, edit));
            }
        }
        if let Some(pick) = menu_picked(actions, self.menu_id()) {
            let menu = self.menu_for.take().filter(|(owner, name)| self.current_owner(state, name) == Some(owner));
            if let (Some((_, name)), Some(pos)) = (menu, tray_pick(&state.print.colors, pick)) {
                cx.action(match &self.part {
                    Some(part) => crate::ui::parts::assign_tray(state, part.objects.clone(), pos, part.paint.clone()),
                    None => PartAction::MapColor { color: name, printer: state.print.colors.layout.printer.clone(), at: Some((super::colours::head_word(&state.print.colors.layout.heads, pos.head), pos.tray_text())) },
                });
            }
        }
        if let (Some(e), Some(name)) = (self.editor.clone(), self.editing.clone()) {
            if let Some(c) = e.color_picker(cx, ids!(picker)).ended(actions) {
                let rgb = to_linear(c);
                let same = state.print.colors.row(&name).is_some_and(|r| hex(r.design) == hex(rgb));
                if !same {
                    cx.action(PartAction::SetColorRgb { color: name.clone(), rgb: Some(rgb) });
                }
            }
            if e.button(cx, ids!(buttons.material)).clicked(actions) {
                cx.action(PartAction::SetColorRgb { color: name, rgb: None });
                self.close_editor(cx, true);
            } else if e.button(cx, ids!(buttons.done)).clicked(actions) {
                self.close_editor(cx, true);
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.spots.clear();
        self.text.clear();
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        self.publish_binding(cx, state);
        let heads = &state.print.colors.layout.heads;
        let row = self.row.clone();
        if self.editing.as_ref().is_some_and(|n| row.as_ref().is_none_or(|r| r.name != *n)) {
            self.close_editor(cx, false);
        }
        cx.begin_turtle(walk, Layout::flow_down());
        if let Some(row) = row {
            let line = cx.walk_turtle(Walk { width: Size::fill(), height: Size::Fixed(ROW_H), ..Walk::default() });
            let (x, y) = (line.pos.x, line.pos.y);
            // Too narrow for the name beside the slot (with the mark between them and the warning
            // column after): the slot takes a line of its own under the name, as wide as fits.
            let stacked = line.size.x < NAME_X + NAME_MIN + 2.0 * (WARN + 6.0) + SLOT_W;
            let (rect, slot) = if stacked {
                let under = cx.walk_turtle(Walk { width: Size::fill(), height: Size::Fixed(ROW_H), ..Walk::default() });
                let width = (x + line.size.x - WARN - 6.0 - (x + NAME_X)).clamp(0.0, SLOT_W);
                (Rect { pos: line.pos, size: dvec2(line.size.x, 2.0 * ROW_H) },
                    Rect { pos: dvec2(x + NAME_X, under.pos.y + 2.0), size: dvec2(width, ROW_H - 4.0) })
            } else {
                (line, Rect { pos: dvec2(x + line.size.x - WARN - 6.0 - SLOT_W, y + 2.0), size: dvec2(SLOT_W, ROW_H - 4.0) })
            };
            // The slot's line: the row's own, or the one under it.
            let sy = slot.pos.y - 2.0;
            // A colour the slice prints nothing in shows as one the plate does not use.
            let alpha = if row.used && !state.print.unprinted.contains(&row.name) { 1.0 } else { 0.5 };
            let unassigned = row.used && row.unassigned();
            self.draw_chip.spool = 0.0;
            self.draw_chip.empty = 0.0;
            self.draw_chip.radius = 3.0;
            self.draw_chip.ring_width = 1.5;
            if unassigned {
                self.draw_chip.fill = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_chip.ring = self.color_error;
                self.draw_chip.draw_abs(cx, rect);
            }
            // The design colour.
            let sw = Rect { pos: dvec2(x + 4.0, y + 8.0), size: dvec2(SWATCH, SWATCH) };
            self.draw_chip.ring_width = 1.0;
            self.draw_chip.fill = to_srgb(row.design);
            self.draw_chip.fill.w *= alpha;
            self.draw_chip.ring = if self.editing.is_some() { self.color_text } else { self.color_border };
            self.draw_chip.draw_abs(cx, sw);
            self.spots.push((sw, row.name.clone(), Spot::Swatch));
            // The slot, at the right: a dropdown of the spool's swatch, its tray and material. The
            // warning mark's column is kept on every row, so the slots of a list line up.
            self.draw_chip.fill = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_chip.ring = self.color_border;
            self.draw_chip.radius = 4.0;
            self.draw_chip.draw_abs(cx, slot);
            self.draw_chip.radius = 3.0;
            // Between the design and the slot: a ≠ mark where the spool's colour is not the
            // design's, else an arrow.
            if row.mismatch.is_some() {
                let mark = Rect { pos: dvec2(slot.pos.x - WARN - 2.0, sy + (ROW_H - WARN) * 0.5), size: dvec2(WARN, WARN) };
                warning_mark(cx, &mut self.draw_chip, &mut self.draw_warn, mark, self.color_warning, "≠");
                self.spots.push((mark, row.name.clone(), Spot::Differs));
            } else {
                self.draw_small.color = self.color_dim;
                self.draw_small.draw_abs(cx, dvec2(slot.pos.x - 14.0, sy + 12.0), "→");
            }
            let spool = Rect { pos: dvec2(slot.pos.x + 4.0, sy + 8.0), size: sw.size };
            self.draw_chip.ring = self.color_error;
            self.draw_chip.ring_width = 1.5;
            // An unassigned tray is a red hollow square, never a grey spool.
            if !row.unassigned() {
                self.draw_chip.spool = 1.0;
                self.draw_chip.empty = if row.tray.as_ref().is_some_and(|t| t.state == TrayState::Empty) || row.spool().is_none() { 1.0 } else { 0.0 };
                if let Some([r, g, b, _]) = row.spool() {
                    self.draw_chip.fill = to_srgb([r, g, b]);
                }
            } else if !row.used {
                self.draw_chip.ring = self.color_border;
            }
            self.draw_chip.draw_abs(cx, spool);
            self.draw_chip.spool = 0.0;
            self.draw_chip.empty = 0.0;
            self.draw_chip.ring_width = 1.0;
            let tx = spool.pos.x + SWATCH + 6.0;
            let chevron_w = 14.0;
            let slot_room = (slot.pos.x + slot.size.x - chevron_w - tx).max(0.0);
            self.draw_name.color = if unassigned { self.color_error } else { self.color_text };
            self.draw_name.color.w *= alpha;
            let tray = match row.pos.filter(|_| !row.unassigned()) {
                Some(pos) => pos.label(heads),
                None => "No tray".into(),
            };
            let tray = ellipsis(cx, &self.draw_name, &tray, slot_room);
            self.draw_name.draw_abs(cx, dvec2(tx, sy + 3.0), &tray);
            self.draw_small.color = if unassigned { self.color_error } else if row.mismatch.is_some() { self.color_warning } else { self.color_dim };
            self.draw_small.color.w *= alpha;
            let material = if row.unassigned() { "pick one".into() } else { material_text(&row) };
            let material = ellipsis(cx, &self.draw_small, &format!("Spool · {material}"), slot_room);
            self.draw_small.draw_abs(cx, dvec2(tx, sy + 20.0), &material);
            self.draw_small.color = self.color_dim;
            self.draw_small.draw_abs(cx, dvec2(slot.pos.x + slot.size.x - chevron_w + 2.0, sy + 11.0), "▾");
            self.spots.push((slot, row.name.clone(), Spot::Mapping));
            // The name (and "base" for the part's own colour), and how the slot was chosen.
            let name_x = x + NAME_X;
            // Beside the slot, up to its mark; above it, up to the warning column.
            let room = (if stacked { x + line.size.x - WARN - 6.0 } else { slot.pos.x - WARN - 6.0 } - name_x).max(0.0);
            let tag = self.base && base_tag(&row.name);
            let base_w = if tag { self.draw_small.prepare_single_line_run(cx, "base").map(|r| r.width_in_lpxs as f64).unwrap_or(0.0) + 6.0 } else { 0.0 };
            self.draw_name.color = self.color_text;
            self.draw_name.color.w *= alpha;
            let name = ellipsis(cx, &self.draw_name, &row.name, (room - base_w).max(0.0));
            self.draw_name.draw_abs(cx, dvec2(name_x, y + 3.0), &name);
            if tag {
                let name_w = self.draw_name.prepare_single_line_run(cx, &name).map(|r| r.width_in_lpxs as f64).unwrap_or(0.0);
                self.draw_small.color = self.color_dim;
                self.draw_small.draw_abs(cx, dvec2(name_x + name_w + 6.0, y + 5.0), "base");
            }
            self.draw_small.color = self.color_dim;
            self.draw_small.color.w *= alpha;
            let how = ellipsis(cx, &self.draw_small, &format!("Model · {}", how_word(&row)), room);
            self.draw_small.draw_abs(cx, dvec2(name_x, y + 20.0), &how);
            if !row.warnings.is_empty() {
                let wr = Rect { pos: dvec2(x + line.size.x - WARN - 4.0, y + (ROW_H - WARN) * 0.5), size: dvec2(WARN, WARN) };
                warning_mark(cx, &mut self.draw_chip, &mut self.draw_warn, wr, self.color_warning, "!");
                self.spots.push((wr, row.name.clone(), Spot::Warn));
            }
            // Why an automatic pick moved it, under the row.
            if let Some(note) = moved_note(&row, heads) {
                let lines = wrapped(cx, &self.draw_small, &note, (x + rect.size.x - 4.0 - name_x).max(0.0));
                let under = cx.walk_turtle(Walk { width: Size::fill(), height: Size::Fixed(lines.len() as f64 * NOTE_LINE + 4.0), ..Walk::default() });
                self.draw_small.color = self.color_dim;
                for (i, line) in lines.iter().enumerate() {
                    self.draw_small.draw_abs(cx, dvec2(name_x, under.pos.y + i as f64 * NOTE_LINE), line);
                }
            }
            self.spots.push((rect, row.name.clone(), Spot::Tray));
            self.text = row_text(&row, heads);
            if self.base {
                self.text.push_str(" (the part's base colour)");
            }
        }
        cx.end_turtle_with_area(&mut self.area);
        if self.editing.is_some() || self.closing {
            if let (Some(e), Some(sw)) = (self.editor.clone(), self.spots.iter().find(|(_, _, s)| *s == Spot::Swatch).map(|(r, _, _)| *r)) {
                if self.editing.is_some() {
                    self.relock(cx);
                }
                let list = self.overlay.get_or_insert_with(|| DrawList2d::new(cx));
                list.begin_overlay_reuse(cx);
                let pass = cx.current_pass_size();
                cx.begin_root_turtle(pass, Layout::flow_down());
                // Under the swatch, its left edge with the swatch's; above it when the card would
                // run off the window's foot. Kept inside the window.
                let width = 260.0;
                let height = if self.panel_rect.size.y > 0.0 { self.panel_rect.size.y } else { 340.0 };
                let mut pos = dvec2(sw.pos.x - 4.0, sw.pos.y + sw.size.y + 6.0);
                if pos.y + height > pass.y {
                    pos.y = (sw.pos.y - height - 6.0).max(0.0);
                }
                pos.x = pos.x.clamp(0.0, (pass.x - width).max(0.0));
                let mut walk = Walk::fit();
                walk.abs_pos = Some(pos);
                walk.width = Size::Fixed(width);
                e.draw_walk_all(cx, scope, walk);
                self.panel_rect = e.area().rect(cx);
                cx.end_pass_sized_turtle();
                self.overlay.as_mut().unwrap().end(cx);
            }
        }
        DrawStep::done()
    }
}

/// Both colour lists keep a row's widget (and its part ids) when its position moves.
#[derive(Default)]
pub(crate) struct ColorLinkRows {
    widgets: ComponentMap<LiveId, WidgetRef>,
    order: Vec<LiveId>,
}

impl ColorLinkRows {
    pub(crate) fn sync(&mut self, cx: &mut Cx, parent: WidgetUid, template: Option<&ScriptObjectRef>, keys: impl Iterator<Item = LiveId> + Clone) {
        if self.order.iter().copied().eq(keys.clone()) { return; }
        self.order.clear();
        if let Some(template) = template {
            for key in keys {
                self.widgets.get_or_insert(cx, key, |cx| cx.with_vm(|vm| WidgetRef::script_from_value(vm, template.as_object().into())));
                self.order.push(key);
            }
        }
        self.widgets.retain_visible_with(|row| {
            if let Some(mut link) = row.borrow_mut::<FabColorLink>() { link.close_editor(cx, false); }
        });
        // Report the whole ordered membership, so the same refresh unlinks obsolete rows.
        cx.widget_tree_mark_dirty(parent);
        cx.widget_tree().refresh_from_borrowed(parent, |visit| self.children(visit));
    }

    pub(crate) fn children(&self, visit: &mut dyn FnMut(LiveId, WidgetRef)) {
        for &key in &self.order { visit(key, self.widgets[key].clone()); }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &WidgetRef> {
        self.order.iter().map(|&key| &self.widgets[key])
    }
}

/// The print editor and printer card share a list of the same rows as the Part panel.
#[derive(Script, WidgetRegister, WidgetRef)]
pub struct FabColorMap {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[live] draw_small: DrawText,
    #[rust] template: Option<ScriptObjectRef>,
    #[rust] rows: ColorLinkRows,
    #[rust] area: Area,
    #[rust] text: String,
}

impl ScriptHook for FabColorMap {
    fn on_after_apply(&mut self, vm: &mut ScriptVm, apply: &Apply, _scope: &mut Scope, value: ScriptValue) {
        if !apply.is_eval() {
            if let Some(obj) = value.as_object() {
                vm.vec_with(obj, |vm, vec| {
                    for kv in vec {
                        if kv.key.as_id() == Some(live_id!(Row)) {
                            if let Some(t) = kv.value.as_object() {
                                self.template = Some(vm.new_object_ref(t));
                            }
                        }
                    }
                });
            }
        }
        if apply.is_reload() {
            self.rows.sync(vm.cx_mut(), self.uid, None, std::iter::empty());
        }
    }
}

impl WidgetNode for FabColorMap {
    fn widget_uid(&self) -> WidgetUid { self.uid }
    fn walk(&mut self, _: &mut Cx) -> Walk { self.walk }
    fn area(&self) -> Area { self.area }
    fn redraw(&mut self, cx: &mut Cx) { self.area.redraw(cx); }
    fn layer_areas(&self) -> Vec<(&'static str, Area)> { vec![("draw_small", self.draw_small.area())] }
    fn children(&self, visit: &mut dyn FnMut(LiveId, WidgetRef)) { self.rows.children(visit); }
}

impl Widget for FabColorMap {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::List;
        makepad_platform::a11y::set_string(&mut node.name, "Print colours on the printer");
        makepad_platform::a11y::set_string(&mut node.value, &self.text);
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        for row in self.rows.iter() {
            row.handle_event(cx, event, scope);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.text.clear();
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        let m = state.print.colors.clone();
        let sliced = |name: &str| state.print.preview.as_ref().filter(|_| !state.print.stale).and_then(|pv| pv.summary.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()));
        let changes = sliced("Head changes").zip(sliced("Filament swaps"));
        let purge = sliced("Purge");
        cx.begin_turtle(walk, Layout::flow_down());
        let head = if m.layout.live {
            format!("Trays of {}", m.layout.printer)
        } else if m.layout.known {
            format!("{} is not reporting: its last known trays", m.layout.printer)
        } else {
            format!("No printer linked: the {}'s trays (unit B left, A right)", m.layout.printer)
        };
        let rect = cx.walk_turtle(Walk { width: Size::fill(), height: Size::Fixed(18.0), ..Walk::default() });
        self.draw_small.draw_abs(cx, rect.pos + dvec2(0.0, 2.0), &head);
        let mut rows: Vec<&Row> = m.rows.iter().filter(|r| r.used).collect();
        rows.extend(m.rows.iter().filter(|r| !r.used && !r.implicit));
        self.rows.sync(cx, self.uid, self.template.as_ref(), rows.iter().map(|row| LiveId::from_str(&row.name)));
        if rows.is_empty() {
            let rect = cx.walk_turtle(Walk { width: Size::fill(), height: Size::Fixed(20.0), ..Walk::default() });
            self.draw_small.draw_abs(cx, rect.pos + dvec2(0.0, 3.0), "No parts on the plate yet.");
        }
        for (row, w) in rows.into_iter().zip(self.rows.iter()) {
            if let Some(mut link) = w.borrow_mut::<FabColorLink>() {
                link.row = Some(row.clone());
            }
            w.draw_all(cx, scope);
            self.text.push_str(&row_text(row, &m.layout.heads));
            self.text.push('\n');
        }
        let mut foot = Vec::new();
        for head in 0..m.layout.heads.len() {
            let n = m.tools_on(head);
            if n > 0 {
                foot.push(format!("{}: {n} material{}", m.layout.heads[head], if n == 1 { "" } else { "s" }));
            }
        }
        if let Some((heads, swaps)) = changes {
            foot.push(format!("{heads} head changes"));
            foot.push(format!("{swaps} filament swaps"));
        }
        if let Some(purge) = purge {
            foot.push(format!("purge {purge}"));
        }
        if !foot.is_empty() {
            let rect = cx.walk_turtle(Walk { width: Size::fill(), height: Size::Fixed(18.0), ..Walk::default() });
            self.draw_small.draw_abs(cx, rect.pos + dvec2(0.0, 3.0), &foot.join(" · "));
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::{ElementId, PlatePart}, ui::{parts, popover::FabUiAction, shell::tests::PartTest, stage::StageAction}};
    use a11y_tree::{ActionResult, Actions as A, NodeId};
    use fab_plate::paint::{PaintColor, PartPaint};

    fn colour_widget(create: impl FnOnce(&mut ScriptVm) -> ScriptValue) -> PartTest {
        let test = PartTest::new(|vm| {
            vm.capture_errors();
            super::super::trays::script_mod(vm);
            let value = create(vm);
            let widget = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "colour widget fixture must register cleanly: {errors:?}");
            widget
        });
        let mut state = test.state.borrow_mut();
        state.plate.colors = ["B", "A", "C"].map(|name| fab_plate::PrintColor {
            name: name.into(), rgb: None, fallback: [0.5; 3], design: None, at: vec![], material: None, implicit: false,
        }).into();
        state.print.colors = super::super::colours::resolve(&state.plate.colors, &["A".into()], Default::default(), "", &[], &[]);
        drop(state);
        test
    }

    fn swap_use(test: &PartTest) {
        for row in &mut test.state.borrow_mut().print.colors.rows { row.used = row.name == "B"; }
    }

    fn refused(test: &mut PartTest, id: NodeId, expected: ActionResult, why: &str) {
        let (result, actions) = test.act(id, A::PRESS);
        assert_eq!(result, expected, "{why}");
        assert!(actions.is_empty(), "{why}: a refused press must emit nothing");
    }

    #[test]
    fn colour_map_saved_spots_follow_the_colour_and_retire_with_the_printer() {
        let mut test = colour_widget(|vm| {
            makepad_widgets_extras::color_mod(vm);
            crate::ui::icons::script_mod(vm);
            crate::ui::widgets::script_mod(vm);
            super::script_mod(vm);
            vm.eval(script! {mod.widgets.FabColorMap{}})
        });
        test.draw();
        let a = test.named("A design colour").id;
        let tray = test.named("A: no tray").id;
        let b = test.named("B design colour").id;
        let a_uid = WidgetUid(test.cx.a11y.action_owner(a).uid());
        let parent = test.root.widget_uid();
        let by_name = |test: &PartTest| test.cx.widget_tree().find_within(parent, &[LiveId::from_str("A")]);
        assert_eq!(by_name(&test).widget_uid(), a_uid, "the registered A child owns the published swatch");

        swap_use(&test);
        test.state.borrow_mut().print.colors.rows.iter_mut().find(|r| r.name == "A").unwrap().mismatch = Some([1.0; 4]);
        test.draw();
        assert!(test.named("B design colour").bounds.y < test.named("A design colour").bounds.y, "B must actually move ahead of A");
        assert_eq!((test.named("A design colour").id, test.named("B design colour").id), (a, b), "both swatches follow their colours across the reorder");
        assert_eq!(test.named("A: no tray").id, tray, "inserting the differs mark must preserve A's tray id");
        let differs = test.named("A differs: its spool's colour is not the design's");
        assert_eq!(differs.role, a11y_tree::Role::Button, "the mismatch adds its own published spot");
        let differs = differs.id;
        let (result, actions) = test.act(tray, A::PRESS);
        assert_eq!(result, ActionResult::Handled, "the saved Tray press must open the picker");
        let row = by_name(&test);
        let menu = row.borrow::<FabColorLink>().unwrap().menu_id();
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<FabUiAction>(), Some(FabUiAction::OpenMenu { owner, .. }) if *owner == menu)),
            "the picker must belong to A after a spot shifts inside the row");
        assert_eq!(test.act(a, A::PRESS).0, ActionResult::Handled, "the saved Swatch press must open its editor");
        assert_eq!(row.borrow::<FabColorLink>().unwrap().editing.as_deref(), Some("A"), "the editor must edit A after the reorder");
        drop(row);

        let old_a: Vec<_> = test.tree.children(NodeId::widget(a_uid.0)).map(|n| n.id).collect();
        test.state.borrow_mut().print.colors.rows.iter_mut().find(|r| r.name == "A").unwrap().mismatch = None;
        refused(&mut test, differs, ActionResult::Unsupported, "a resolved mismatch must refuse its former spot before draw");
        test.state.borrow_mut().print.colors.rows.iter_mut().find(|r| r.name == "A").unwrap().implicit = true;
        refused(&mut test, a, ActionResult::Unsupported, "an unused implicit colour must refuse its hidden swatch before draw");
        test.state.borrow_mut().print.colors.rows.retain(|r| r.name != "A");
        refused(&mut test, a, ActionResult::Unsupported, "a missing colour must refuse before draw");
        test.draw();
        for id in old_a { refused(&mut test, id, ActionResult::NoSuchNode, "every spot of the removed colour must disappear"); }
        assert!(by_name(&test).is_empty() && test.cx.widget_tree().parent_of(a_uid).is_none(), "the widget tree must unregister the obsolete row");
        assert!(test.cx.sweep_lock_area().is_none(), "removing a row with an open editor must release its pointer lock");

        let tray_b = test.named("B: no tray").id;
        let owner_b = test.cx.a11y.action_owner(b);
        let old_b: Vec<_> = test.tree.children(owner_b).map(|n| n.id).collect();
        let original = test.state.borrow().print.links.picked.clone();
        test.state.borrow_mut().print.links.picked = PrinterChoice::Real("other".into());
        refused(&mut test, tray_b, ActionResult::Unsupported, "a changed target printer must refuse the old Tray before draw");
        test.state.borrow_mut().print.links.picked = original.clone();
        refused(&mut test, tray_b, ActionResult::Unsupported, "returning before redraw must not revive an already refused Tray");
        test.state.borrow_mut().print.links.picked = PrinterChoice::Real("other".into());
        test.draw();
        for id in old_b { refused(&mut test, id, ActionResult::NoSuchNode, "changing the printer must retire every published B spot"); }
        let other = test.named("B: no tray").id;
        assert_ne!(other, tray_b, "the new printer must publish fresh wire ids");
        test.state.borrow_mut().print.links.picked = original;
        test.draw();
        for id in [b, tray_b, other] { refused(&mut test, id, ActionResult::NoSuchNode, "returning to the original printer must not revive either binding"); }
    }

    #[test]
    fn part_colour_rows_keep_their_roles_and_retire_rebound_picks() {
        let mut test = colour_widget(|vm| {
            let rows = parts::FabColorRows::register_widget(vm);
            let link = FabColorLink::register_widget(vm);
            let template = script! {
                use mod.prelude.fab.*
                #(rows){width: Fill height: Fit flow: Down Row := #(link){width: Fill draw_chip: mod.draw.DrawFabChip{}}}
            };
            vm.eval(template)
        });
        let first = ElementId(1);
        let second = ElementId(2);
        let paint = |name: &str| PaintColor { rgb: [0.5; 3], color: Some(name.into()), nozzle: None, filament: None };
        {
            let mut state = test.state.borrow_mut();
            let paints = Arc::new(PartPaint { colors: vec![paint("A"), paint("B"), paint("C")], tri: vec![] });
            state.plate.parts = [(first, "first"), (second, "second")].map(|(element, name)| PlatePart {
                object: name.into(), element: Some(element), print_color: "A".into(), paint: Some(paints.clone()), ..Default::default()
            }).into();
            state.scene_state.selection.set.extend([first, second]);
            state.scene_state.selection.active = Some(first);
        }
        test.draw();
        let base = test.named("A design colour").id;
        let painted = test.named("B design colour").id;
        let tray = test.named("B: no tray").id;
        let uid = WidgetUid(test.cx.a11y.action_owner(painted).uid());
        {
            let mut state = test.state.borrow_mut();
            state.plate.parts.swap(0, 1);
            Arc::make_mut(state.plate.parts[1].paint.as_mut().unwrap()).colors.swap(1, 2);
        }
        test.draw();
        assert_eq!(test.named("A design colour").id, base, "enumerating the same selected objects in reverse must preserve the base binding");
        assert!(test.named("C design colour").bounds.y < test.named("B design colour").bounds.y, "the painted rows must actually reorder");
        assert_eq!((test.named("B design colour").id, test.named("B: no tray").id), (painted, tray), "a painted row keeps both saved ids across reorder");

        test.state.borrow_mut().scene_state.selection.active = Some(second);
        refused(&mut test, tray, ActionResult::Unsupported, "a changed active part must refuse the old painted-material destination before draw");
        test.draw();
        assert_eq!(test.cx.a11y.action_owner(test.named("B: no tray").id).uid(), uid.0, "rebinding preserves the keyed child itself");
        for id in [painted, tray] { refused(&mut test, id, ActionResult::NoSuchNode, "rebinding must retire the painted row's Swatch and Tray"); }
        test.state.borrow_mut().scene_state.selection.active = Some(first);
        test.draw();
        refused(&mut test, tray, ActionResult::NoSuchNode, "reselecting the original part must not revive its saved Tray id");

        test.state.borrow_mut().scene_state.selection.set.remove(&second);
        refused(&mut test, base, ActionResult::Unsupported, "changing the selected set must refuse even the base Swatch before redraw");
        test.draw();
        refused(&mut test, base, ActionResult::NoSuchNode, "the base Swatch must be retired with the selected objects");
        let painted = test.named("B design colour").id;
        test.state.borrow_mut().plate.parts[1].print_color = "B".into();
        test.draw();
        assert_ne!(test.cx.a11y.action_owner(test.named("B design colour").id).uid(), uid.0, "changing from paint to base must give B a different child");
        refused(&mut test, painted, ActionResult::NoSuchNode, "the former painted B row must disappear");
    }

    #[test]
    fn paint_palette_resolves_saved_ids_and_pointer_hits_on_the_current_plate() {
        use makepad_platform::studio::{RemoteMouseDown, RemoteMouseUp, StudioToApp};
        let mut test = colour_widget(|vm| {
            let palette = parts::FabPaintPalette::register_widget(vm);
            let template = script! {use mod.prelude.fab.* #(palette){width: Fill height: Fit draw_chip: mod.draw.DrawFabChip{}}};
            vm.eval(template)
        });
        let picks = |actions: &ActionsBuf| actions.iter().filter_map(|a| match a.downcast_ref::<StageAction>() {
            Some(StageAction::PaintColor(i)) => Some(*i), _ => None,
        }).collect::<Vec<_>>();
        test.draw();
        let a = test.named("A").id;
        let b = test.named("B").id;
        assert_eq!((test.named("A").role, test.named("A").pos_in_set), (a11y_tree::Role::Radio, 1), "the first named radio must be used A");
        swap_use(&test);
        test.draw();
        assert_eq!((test.named("B").id, test.named("A").id, test.named("B").pos_in_set), (b, a, 1), "saved chip ids follow the colours when B moves first");
        let (result, actions) = test.act(a, A::SELECT);
        assert_eq!((result, picks(&actions)), (ActionResult::Handled, vec![1]), "SELECT on saved A must paint A at its original plate index");
        test.state.borrow_mut().plate.colors.remove(0);
        let (result, actions) = test.act(a, A::PRESS);
        assert_eq!((result, picks(&actions)), (ActionResult::Handled, vec![0]), "PRESS on A must resolve its new index before a draw");
        refused(&mut test, b, ActionResult::Unsupported, "deleted B must not paint the colour now at its old index");

        let (x, y) = test.named("A").bounds.center();
        let window = test.cx.a11y.node_window(a).expect("A's wire id belongs to the test window");
        test.cx.global::<ActionsBuf>().clear();
        for event in [
            StudioToApp::MouseDown(RemoteMouseDown { x: x.into(), y: y.into(), button_raw_bits: 1, time: 1.0, ..Default::default() }),
            StudioToApp::MouseUp(RemoteMouseUp { x: x.into(), y: y.into(), button_raw_bits: 1, time: 1.01, ..Default::default() }),
        ] { test.cx.dispatch_studio_msg(event, window, DVec2::default()); }
        assert_eq!(picks(test.cx.global::<ActionsBuf>()), [0], "clicking drawn A must paint the same current colour as its saved PRESS");

        test.draw();
        refused(&mut test, b, ActionResult::NoSuchNode, "deleted B must leave the published palette");
        let c = test.named("C").id;
        test.state.borrow_mut().plates.on_demo = true;
        refused(&mut test, a, ActionResult::Unsupported, "a plate switch must refuse the previous colour before redraw");
        test.state.borrow_mut().plates.on_demo = false;
        refused(&mut test, a, ActionResult::Unsupported, "returning before redraw must not revive a refused chip");
        test.state.borrow_mut().plates.on_demo = true;
        test.draw();
        for id in [a, c] { refused(&mut test, id, ActionResult::NoSuchNode, "every old chip id must be dead on a new plate with the same colours"); }
        let demo_a = test.named("A").id;
        test.state.borrow_mut().plates.on_bed = Some("another plate".into());
        test.draw();
        refused(&mut test, demo_a, ActionResult::NoSuchNode, "changing the bed must retire its chips independently of the demo flag");
    }
}
