//! Floating "AI" prompt toolbar anchored beside selected 3D object(s) in Design view.
//!
//! - Collapsed by default into a compact floating `"AI"` icon pill next to the selected object.
//! - Clicking unfolds the pill into a focused prompt input targeting the selected object(s).
//! - Pressing Enter folds the pill back immediately, emits [`ShellAction::AiEditSelected`],
//!   and replaces the spark icon with an animated [`LoadingSpinner`] until the AI update completes,
//!   then returns to the default `"AI"` icon button look.

use crate::api::*;
use crate::api::PaneId;
use crate::tools::handles::design_overlay_active;
use crate::tools::transform::{mm_to_world, shown_part};
use makepad_widgets_core::*;
use std::cell::Cell;

thread_local! {
    static AI_PROMPT_OPEN: Cell<bool> = const { Cell::new(false) };
}

/// True while the floating AI object-edit input is unfolded and accepting text.
pub fn open() -> bool {
    AI_PROMPT_OPEN.with(Cell::get)
}

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.prelude.fab.*
    use mod.widgets.*

    mod.widgets.FabAiPromptFloatBase = #(FabAiPromptFloat::register_widget(vm))
    mod.widgets.FabAiPromptFloat = set_type_default() do mod.widgets.FabAiPromptFloatBase{
        width: Fill
        height: Fill
        card: View{
            width: 54
            height: 28
            flow: Right
            align: Align{y: 0.5}
            spacing: 0
            padding: Inset{left: 3 right: 3 top: 2 bottom: 2}
            new_batch: true
            cursor: MouseCursor.Default
            show_bg: true
            draw_bg +: {
                pixel: fn() {
                    let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                    sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, fab.radius_lg)
                    sdf.fill_keep(fab.color_float)
                    sdf.stroke(fab.color_float_border, 1.0)
                    return sdf.result
                }
            }
            row := View{
                width: Fill
                height: 24
                flow: Right
                align: Align{y: 0.5}
                spacing: 0
                icon_slot := View{
                    width: 22
                    height: 22
                    flow: Overlay
                    align: Align{x: 0.5 y: 0.5}
                    cursor: MouseCursor.Hand
                    ai_btn := mod.widgets.FabIconButton{
                        width: 20
                        height: 20
                        a11y: {label: "Ask AI to update selected object"}
                        icon_walk: Walk{width: 13 height: 13}
                        draw_icon +: {
                            svg: crate_resource("self://resources/icons/spark.svg")
                            color: fab.color_accent
                        }
                    }
                    spinner := LoadingSpinner{
                        visible: false
                        width: 14
                        height: 14
                        draw_bg +: {
                            color: fab.color_accent
                            stroke_width: 2.0
                        }
                    }
                }
                content := View{
                    width: Fill
                    height: 24
                    flow: Overlay
                    align: Align{y: 0.5}
                    prompt_input := mod.widgets.FabInput{
                        visible: false
                        width: Fill
                        height: 22
                        margin: Inset{left: 4 right: 1}
                        empty_text: "Update selected object…"
                        a11y: {label: "AI prompt for selected object"}
                    }
                    ai_label := mod.widgets.FabLabelSmall{
                        width: Fit
                        margin: Inset{left: 2}
                        text: "AI"
                        draw_text +: {
                            color: fab.color_text
                            fade_alpha: instance(1.0)
                            get_color: fn() {
                                return vec4(self.color.rgb, self.color.a * self.fade_alpha)
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Selected non-hidden 3D objects that the floating AI prompt applies to (or the active busy
/// targets while an AI update is still running).
fn target_parts<'a>(state: &'a AppState) -> Vec<&'a PlatePart> {
    if !state.ui.in_mode(PlateMode::Design)
        || state.slice_blocks_edits()
        || state.tool != Tool::Select
        || matches!(state.ui.gizmo, GizmoMode::Paint | GizmoMode::Sculpt | GizmoMode::Force)
        || state.steps.marker.is_some()
        || crate::ui::test_prints::picked(state).is_some()
    {
        return Vec::new();
    }
    let mut parts: Vec<&PlatePart> = Vec::new();
    for el in &state.scene_state.selection.set {
        let Some(i) = state.plate.part_of(*el) else { continue };
        let p = &state.plate.parts[i];
        if !p.hidden && !p.insert && !parts.iter().any(|q| q.object == p.object) {
            parts.push(p);
        }
    }
    if parts.is_empty() && !state.picks.list.is_empty() {
        for pick in state.picks.list.iter() {
            if let Some(p) = state.plate.parts.iter().find(|p| !p.hidden && !p.insert && p.object == pick.object) {
                if !parts.iter().any(|q| q.object == p.object) {
                    parts.push(p);
                }
            }
        }
    }
    if parts.is_empty() && state.ui.ai_object_busy && !state.ui.ai_object_targets.is_empty() {
        for obj in &state.ui.ai_object_targets {
            if let Some(p) = state.plate.parts.iter().find(|p| !p.hidden && p.object == *obj) {
                if !parts.iter().any(|q| q.object == p.object) {
                    parts.push(p);
                }
            }
        }
    }
    parts
}

/// Screen-space 2D bounding hull of `parts` in `pane`, using their live posed bounds.
fn screen_hull(state: &AppState, pane: PaneId, rect: Rect, parts: &[&PlatePart]) -> Option<(DVec2, DVec2)> {
    let proj = ViewProjector::new(*state.view.camera(pane), rect);
    let mut lo = dvec2(f64::MAX, f64::MAX);
    let mut hi = dvec2(f64::MIN, f64::MIN);
    let mut any = false;
    for part in parts {
        let p = shown_part(state, part);
        for bits in 0..8 {
            let corner = [
                if bits & 1 == 0 { p.min_mm[0] } else { p.max_mm[0] },
                if bits & 2 == 0 { p.min_mm[1] } else { p.max_mm[1] },
                if bits & 4 == 0 { p.min_mm[2] } else { p.max_mm[2] },
            ];
            if let Some(sp) = proj.project(mm_to_world(corner)) {
                lo.x = lo.x.min(sp.x);
                lo.y = lo.y.min(sp.y);
                hi.x = hi.x.max(sp.x);
                hi.y = hi.y.max(sp.y);
                any = true;
            }
        }
    }
    any.then_some((lo, hi))
}

/// Collapsed ("AI" pill) and unfolded (prompt input) widths in logical points.
const COLLAPSED_W: f64 = 54.0;
const EXPANDED_W: f64 = 264.0;
/// Underdamped harmonic spring tuned for a smooth unfold/fold with a soft ~6.8% overshoot
/// and a single clean settle (~0.38 s), frame-rate independent via exact closed-form stepping.
const SPRING_OMEGA: f64 = 19.5;
const SPRING_ZETA: f64 = 0.65;
const SPRING_POS_EPS: f64 = 1e-3;
const SPRING_VEL_EPS: f64 = 5e-3;

#[derive(Default)]
struct FoldSpring {
    pos: f64,
    vel: f64,
    target: f64,
    active: bool,
    last_time: Option<f64>,
}

impl FoldSpring {
    fn set_target(&mut self, target: f64) {
        self.target = target;
        if (self.pos - target).abs() > SPRING_POS_EPS || self.vel.abs() > SPRING_VEL_EPS {
            self.active = true;
            self.last_time = None;
        } else {
            self.pos = target;
            self.vel = 0.0;
            self.active = false;
            self.last_time = None;
        }
    }

    fn snap(&mut self, value: f64) {
        self.pos = value;
        self.vel = 0.0;
        self.target = value;
        self.active = false;
        self.last_time = None;
    }

    /// Advances the exact underdamped harmonic oscillator by `dt` (clamped to <= 50 ms).
    /// Returns `true` if the spring is still moving.
    fn step(&mut self, time: f64) -> bool {
        if !self.active {
            return false;
        }
        let dt = self.last_time.map_or(1.0 / 60.0, |t| (time - t).clamp(0.0, 0.05));
        self.last_time = Some(time);
        if dt <= 0.0 {
            return true;
        }
        let x0 = self.pos - self.target;
        let v0 = self.vel;
        let wd = SPRING_OMEGA * (1.0 - SPRING_ZETA * SPRING_ZETA).sqrt();
        let decay = (-SPRING_ZETA * SPRING_OMEGA * dt).exp();
        let (s, c) = (wd * dt).sin_cos();
        let a = x0;
        let b = (v0 + SPRING_ZETA * SPRING_OMEGA * x0) / wd;
        let x1 = decay * (a * c + b * s);
        let v1 = decay * ((b * wd - a * SPRING_ZETA * SPRING_OMEGA) * c
            - (a * wd + b * SPRING_ZETA * SPRING_OMEGA) * s);
        self.pos = self.target + x1;
        self.vel = v1;
        if x1.abs() <= SPRING_POS_EPS && v1.abs() <= SPRING_VEL_EPS {
            self.pos = self.target;
            self.vel = 0.0;
            self.active = false;
            self.last_time = None;
        }
        self.active
    }

    fn card_width(&self) -> f64 {
        let span = EXPANDED_W - COLLAPSED_W;
        if self.pos >= 0.0 {
            COLLAPSED_W + span * self.pos
        } else {
            // Soft elastic cushion on fold overshoot without clipping the "AI" label.
            (COLLAPSED_W + span * 0.28 * self.pos).max(COLLAPSED_W - 6.0)
        }
    }
}

/// Computes a clamped position for the floating AI toolbar next to `cursor` while avoiding
/// covering `cursor` itself (so sequential second-clicks and double-clicks stay unobstructed).
fn place_near_cursor(
    cursor: DVec2,
    card_w: f64,
    est_h: f64,
    left_min: f64,
    max_x: f64,
    top_min: f64,
    max_y: f64,
) -> DVec2 {
    let candidates = [
        dvec2(cursor.x + 14.0, cursor.y - est_h - 10.0),
        dvec2(cursor.x + 14.0, cursor.y + 16.0),
        dvec2(cursor.x - card_w - 14.0, cursor.y - est_h - 10.0),
        dvec2(cursor.x - card_w - 14.0, cursor.y + 16.0),
    ];
    let clamp = |p: DVec2| dvec2(p.x.clamp(left_min, max_x), p.y.clamp(top_min, max_y));
    let covers_cursor = |p: DVec2| {
        cursor.x >= p.x - 4.0
            && cursor.x <= p.x + card_w + 4.0
            && cursor.y >= p.y - 4.0
            && cursor.y <= p.y + est_h + 4.0
    };
    for c in candidates {
        let p = clamp(c);
        if !covers_cursor(p) {
            return p;
        }
    }
    clamp(candidates[0])
}

#[derive(Script, ScriptHook, WidgetRef, WidgetRegister)]
pub struct FabAiPromptFloat {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[live]
    card: View,
    #[rust]
    area: Area,
    #[rust(true)]
    visible: bool,
    #[rust(PaneId::PLATE_ZERO)]
    pub pane: PaneId,
    #[rust]
    expanded: bool,
    #[rust]
    spring: FoldSpring,
    #[rust]
    want_focus: bool,
    #[rust]
    drawn: Option<Rect>,
    #[rust]
    was_hover: bool,
    #[rust]
    next_frame: NextFrame,
    #[rust]
    last_targets: Vec<String>,
    #[rust]
    last_cursor: Option<DVec2>,
    #[rust]
    anchor: Option<DVec2>,
    #[rust]
    last_picks_rev: u64,
}

impl WidgetNode for FabAiPromptFloat {
    fn widget_uid(&self) -> WidgetUid { self.uid }
    fn walk(&mut self, _cx: &mut Cx) -> Walk { self.walk }
    fn area(&self) -> Area { self.area }
    fn redraw(&mut self, cx: &mut Cx) {
        self.area.redraw(cx);
        self.card.redraw(cx);
    }
    fn visible(&self) -> bool { self.visible }
    fn set_visible(&mut self, cx: &mut Cx, visible: bool) {
        if self.visible == visible { return; }
        self.visible = visible;
        if !visible {
            self.set_expanded(cx, false);
            self.spring.snap(0.0);
            self.next_frame = NextFrame::default();
            self.drawn = None;
        }
        self.redraw(cx);
    }
}

impl FabAiPromptFloat {
    fn set_expanded(&mut self, cx: &mut Cx, on: bool) {
        if self.expanded != on {
            self.expanded = on;
            AI_PROMPT_OPEN.with(|c| c.set(on));
            self.spring.set_target(if on { 1.0 } else { 0.0 });
            if self.spring.active {
                self.next_frame = cx.new_next_frame();
            }
            if on {
                self.want_focus = true;
            } else {
                self.want_focus = false;
                let input = self.card.text_input(cx, ids!(row.content.prompt_input));
                if cx.has_key_focus(input.area()) {
                    cx.revert_key_focus();
                }
            }
            self.area.redraw(cx);
            self.card.redraw(cx);
        }
    }

    fn clear_anchor(&mut self) {
        self.anchor = None;
        self.last_targets.clear();
        self.last_picks_rev = 0;
    }

    /// Latches the cursor anchor whenever selection or sub-element picks change (never on bare
    /// mouse movement), ignoring cursor positions outside the clear 3D viewport area (such as the
    /// Parts sidebar or top tab bar) so outliner clicks fall back to the object's screen hull.
    fn sync_anchor(&mut self, state: &AppState, objects: &[String], rect: Rect) {
        let picks_changed = !state.picks.list.is_empty() && state.picks.rev != self.last_picks_rev;
        let targets_changed = objects != self.last_targets.as_slice();
        if !targets_changed && !picks_changed && self.anchor.is_some() {
            return;
        }
        let right_margin = if state.ui.part_side_shown || state.ui.parts_side_shown {
            state.ui.part_side_w.max(240.0) + 8.0
        } else {
            0.0
        };
        let canvas_cursor = self.last_cursor.filter(|c| {
            rect.size.x > 0.0
                && rect.size.y > 0.0
                && rect.contains(*c)
                && c.x < rect.pos.x + rect.size.x - right_margin
                && c.y > rect.pos.y + 36.0
        });
        if !self.expanded && !state.ui.ai_object_busy && (targets_changed || picks_changed || self.anchor.is_none()) {
            self.anchor = canvas_cursor;
        }
        self.last_targets = objects.to_vec();
        self.last_picks_rev = state.picks.rev;
    }
}

impl Drop for FabAiPromptFloat {
    fn drop(&mut self) {
        if self.expanded {
            AI_PROMPT_OPEN.with(|c| c.set(false));
        }
    }
}

impl Widget for FabAiPromptFloat {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Group;
        makepad_platform::a11y::set_string(&mut node.name, "AI object prompt");
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        // Always track pointer position before early returns so clicking an object in an empty
        // selection already knows the exact cursor location on the next draw frame.
        match event {
            Event::MouseMove(e) => self.last_cursor = Some(e.abs),
            Event::MouseDown(e) => self.last_cursor = Some(e.abs),
            Event::MouseUp(e) => self.last_cursor = Some(e.abs),
            _ => {}
        }
        let Some(state) = scope.data.get::<AppState>() else { return };
        if !design_overlay_active(self.visible, state) {
            if self.expanded || self.spring.active || self.spring.pos != 0.0 {
                self.set_expanded(cx, false);
                self.spring.snap(0.0);
                self.next_frame = NextFrame::default();
            }
            self.clear_anchor();
            return;
        }
        let busy = state.ui.ai_object_busy;
        if busy && self.expanded {
            self.set_expanded(cx, false);
        }
        let parts = target_parts(state);
        if parts.is_empty() {
            if self.expanded || self.spring.active || self.spring.pos != 0.0 {
                self.set_expanded(cx, false);
                self.spring.snap(0.0);
                self.next_frame = NextFrame::default();
            }
            self.drawn = None;
            self.clear_anchor();
            return;
        }
        if let Event::NextFrame(ne) = event {
            if ne.set.contains(&self.next_frame) {
                self.next_frame = NextFrame::default();
                let still_spring = self.spring.step(ne.time);
                if still_spring || busy {
                    self.next_frame = cx.new_next_frame();
                }
                self.area.redraw(cx);
                self.card.redraw(cx);
            }
        }
        let objects: Vec<String> = parts.iter().map(|p| p.object.clone()).collect();
        if self.expanded && objects != self.last_targets && !self.last_targets.is_empty() {
            self.set_expanded(cx, false);
        }
        self.sync_anchor(state, &objects, self.area.rect(cx));

        // While unfolded, Escape or clicking outside folds the floating toolbar back.
        if self.expanded {
            match event {
                Event::KeyDown(k) if k.key_code == KeyCode::Escape => {
                    self.set_expanded(cx, false);
                    return;
                }
                Event::MouseDown(e) if self.drawn.is_some_and(|r| !r.contains(e.abs)) => {
                    self.set_expanded(cx, false);
                    return;
                }
                _ => {}
            }
        }

        // Only route pointer events inside the floating pill (plus hover-exit & keyboard events when expanded)
        // so the rest of the 3D viewport stays completely unobstructed.
        let in_pill = match event {
            Event::MouseDown(e) => self.drawn.is_some_and(|r| r.contains(e.abs)),
            Event::MouseMove(e) => {
                let inside = self.drawn.is_some_and(|r| r.contains(e.abs));
                let forward = inside || self.was_hover;
                self.was_hover = inside;
                forward
            }
            Event::MouseUp(e) => self.was_hover || self.drawn.is_some_and(|r| r.contains(e.abs)),
            Event::Scroll(e) => self.drawn.is_some_and(|r| r.contains(e.abs)),
            _ => self.expanded,
        };
        if !in_pill && !matches!(event, Event::Actions(_) | Event::KeyFocus(_) | Event::KeyFocusLost(_)) {
            return;
        }

        if !self.expanded && !busy {
            if let Event::MouseDown(e) = event {
                if e.button.is_primary() && self.drawn.is_some_and(|r| r.contains(e.abs)) {
                    e.handled.set(self.card.area());
                    self.was_hover = false;
                    self.set_expanded(cx, true);
                    return;
                }
            }
        }

        let actions = cx.capture_actions(|cx| self.card.handle_event(cx, event, &mut Scope::empty()));

        if !busy && self.card.button(cx, ids!(row.icon_slot.ai_btn)).clicked(&actions) {
            self.set_expanded(cx, !self.expanded);
            return;
        }

        if self.expanded {
            // Absorb primary clicks inside the unfolded pill so the 3D viewport doesn't deselect or orbit.
            if let Event::MouseDown(e) = event {
                if self.drawn.is_some_and(|r| r.contains(e.abs)) {
                    e.handled.set(self.card.area());
                }
            }
            let input = self.card.text_input(cx, ids!(row.content.prompt_input));
            if let Some((text, _)) = input.returned(&actions) {
                let prompt = text.trim().to_string();
                input.set_text(cx, "");
                self.set_expanded(cx, false);
                if !prompt.is_empty() && !objects.is_empty() {
                    cx.action(ShellAction::AiEditSelected { objects, prompt });
                }
                return;
            }
            if input.escaped(&actions) {
                self.set_expanded(cx, false);
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.drawn = None;
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        if !design_overlay_active(self.visible, state) {
            return DrawStep::done();
        }
        let rect = cx.walk_turtle(walk);
        cx.add_rect_area(&mut self.area, rect);
        // Hide during active modal drags so the viewport stays uncluttered mid-gesture.
        if super::transform::modal_active()
            || super::sketch::changing()
            || super::merge::dragging()
            || super::array::active()
        {
            return DrawStep::done();
        }
        let parts = target_parts(state);
        if parts.is_empty() {
            self.clear_anchor();
            return DrawStep::done();
        }
        let objects: Vec<String> = parts.iter().map(|p| p.object.clone()).collect();
        self.sync_anchor(state, &objects, rect);
        let hull = if self.anchor.is_none() {
            let Some(h) = screen_hull(state, self.pane, rect, &parts) else {
                return DrawStep::done();
            };
            Some(h)
        } else {
            None
        };
        let busy = state.ui.ai_object_busy;
        if busy && self.expanded {
            self.set_expanded(cx, false);
        }
        if (busy || self.spring.active) && self.next_frame == NextFrame::default() {
            self.next_frame = cx.new_next_frame();
        }

        let c = &self.card;
        let show_input = self.spring.pos > 0.10;
        let label_alpha = (1.0 - (self.spring.pos / 0.14).clamp(0.0, 1.0)) as f32;
        c.widget(cx, ids!(row.icon_slot.ai_btn)).set_visible(cx, !busy);
        c.widget(cx, ids!(row.icon_slot.spinner)).set_visible(cx, busy);
        c.widget(cx, ids!(row.content.prompt_input)).set_visible(cx, show_input);
        let label_ref = c.label(cx, ids!(row.content.ai_label));
        label_ref.set_visible(cx, label_alpha > 0.01);
        if label_alpha > 0.01 {
            if let Some(mut label) = label_ref.borrow_mut() {
                label.draw_text.set_dyn_instance(cx, live_id!(fade_alpha), &[label_alpha]);
            }
        }

        if show_input {
            let placeholder = if parts.len() == 1 {
                let name = parts[0].name.trim();
                if name.is_empty() {
                    "Update selected object…".to_string()
                } else {
                    format!("Update {name}…")
                }
            } else {
                format!("Update {} selected objects…", parts.len())
            };
            let input = c.text_input(cx, ids!(row.content.prompt_input));
            if input.empty_text() != placeholder {
                input.set_empty_text(cx, placeholder);
            }
            if self.expanded && self.want_focus {
                self.want_focus = false;
                input.set_key_focus(cx);
            }
        }

        let card_w = self.spring.card_width();
        let est_h = 30.0;
        let left_min = rect.pos.x + 62.0;
        let top_min = rect.pos.y + 72.0;
        let right_margin = if state.ui.part_side_shown || state.ui.parts_side_shown {
            state.ui.part_side_w.max(240.0) + 16.0
        } else {
            16.0
        };
        let max_x = (rect.pos.x + rect.size.x - card_w - right_margin).max(left_min);
        let max_y = (rect.pos.y + rect.size.y - est_h - 44.0).max(top_min);
        let pos = if let Some(cursor) = self.anchor {
            place_near_cursor(cursor, card_w, est_h, left_min, max_x, top_min, max_y)
        } else {
            let (lo, hi) = hull.unwrap();
            let desired = dvec2(hi.x + 12.0, lo.y - 6.0);
            dvec2(desired.x.clamp(left_min, max_x), desired.y.clamp(top_min, max_y))
        };

        let mut card_walk = self.card.walk(cx);
        card_walk.width = Size::Fixed(card_w);
        card_walk.abs_pos = Some(pos);
        let _ = self.card.draw_walk(cx, &mut Scope::empty(), card_walk);
        self.drawn = Some(self.card.area().rect(cx));
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_spring_unfolds_and_folds_with_soft_overshoot_and_settles() {
        let mut s = FoldSpring::default();
        assert!(!s.active);
        assert_eq!(s.card_width(), COLLAPSED_W);

        // Unfold 0 -> 1: smoothly grows past EXPANDED_W (soft overshoot), then settles cleanly.
        s.set_target(1.0);
        assert!(s.active);
        let mut unfold_widths = Vec::new();
        let mut t = 1.0;
        for _ in 0..80 {
            let moving = s.step(t);
            unfold_widths.push(s.card_width());
            t += 1.0 / 60.0;
            if !moving {
                break;
            }
        }
        assert!(!s.active, "unfold settles within budget");
        let peak_unfold = unfold_widths.iter().copied().fold(f64::MIN, f64::max);
        assert!(
            peak_unfold > EXPANDED_W + 6.0 && peak_unfold < EXPANDED_W + 24.0,
            "unfold exhibits soft overshoot past EXPANDED_W ({EXPANDED_W}): peak={peak_unfold:.2}"
        );
        assert!(
            (s.card_width() - EXPANDED_W).abs() < 0.01,
            "unfold settles to exact EXPANDED_W: {}",
            s.card_width()
        );

        // Fold 1 -> 0: smoothly shrinks slightly below COLLAPSED_W (soft cushion overshoot), then settles cleanly.
        s.set_target(0.0);
        assert!(s.active);
        let mut fold_widths = Vec::new();
        for _ in 0..80 {
            let moving = s.step(t);
            fold_widths.push(s.card_width());
            t += 1.0 / 60.0;
            if !moving {
                break;
            }
        }
        assert!(!s.active, "fold settles within budget");
        let min_fold = fold_widths.iter().copied().fold(f64::MAX, f64::min);
        assert!(
            min_fold < COLLAPSED_W - 1.5 && min_fold >= COLLAPSED_W - 6.0,
            "fold exhibits soft overshoot cushion without clipping label: min={min_fold:.2}"
        );
        assert!(
            (s.card_width() - COLLAPSED_W).abs() < 0.01,
            "fold settles to exact COLLAPSED_W: {}",
            s.card_width()
        );
    }

    #[test]
    fn fold_spring_reverses_mid_flight_continuously() {
        let mut s = FoldSpring::default();
        s.set_target(1.0);
        let mut t = 10.0;
        for _ in 0..6 {
            s.step(t);
            t += 1.0 / 60.0;
        }
        let mid_pos = s.pos;
        let mid_vel = s.vel;
        assert!(mid_pos > 0.2 && mid_pos < 0.9 && mid_vel > 0.0);

        // Reverse direction mid-flight: position and velocity remain continuous (no snap).
        s.set_target(0.0);
        assert_eq!(s.pos, mid_pos);
        assert_eq!(s.vel, mid_vel);
        for _ in 0..90 {
            if !s.step(t) {
                break;
            }
            t += 1.0 / 60.0;
        }
        assert!(!s.active);
        assert!((s.pos - 0.0).abs() < 1e-6);
    }

    #[test]
    fn ai_prompt_float_widget_unfolds_and_folds_with_soft_overshoot() {
        use crate::ui::shell::tests::PartTest;

        let mut test = PartTest::new(|vm| {
            crate::tools::ai_prompt::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabAiPromptFloat{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.tool = Tool::Select;
            let el = ElementId(1);
            s.plate.parts.push(PlatePart {
                element: Some(el),
                name: "Box".to_string(),
                object: "box1".to_string(),
                min_mm: [-20.0, -20.0, 0.0],
                max_mm: [20.0, 20.0, 40.0],
                ..PlatePart::default()
            });
            s.scene_state.selection.set.insert(el);
        }
        test.draw_sized(dvec2(1280.0, 800.0));
        let collapsed_w = {
            let w = test.root.borrow::<FabAiPromptFloat>().unwrap();
            w.drawn.expect("pill drawn when object selected").size.x
        };
        assert!((collapsed_w - COLLAPSED_W).abs() < 1.0, "starts collapsed at ~{COLLAPSED_W}: {collapsed_w}");

        // Expand and step frames: width overshoots EXPANDED_W softly then settles.
        {
            let mut w = test.root.borrow_mut::<FabAiPromptFloat>().unwrap();
            w.set_expanded(&mut test.cx, true);
        }
        let mut unfold_w = Vec::new();
        let mut t = 1.0;
        for _ in 0..45 {
            test.step_next_frame(t);
            test.draw_sized(dvec2(1280.0, 800.0));
            let w = test.root.borrow::<FabAiPromptFloat>().unwrap();
            unfold_w.push(w.drawn.expect("pill drawn while unfolding").size.x);
            t += 1.0 / 60.0;
            if !w.spring.active {
                break;
            }
        }
        let peak_w = unfold_w.iter().copied().fold(f64::MIN, f64::max);
        assert!(peak_w > EXPANDED_W + 6.0, "rendered card overshoots softly on unfold: peak={peak_w:.2}");
        assert!((*unfold_w.last().unwrap() - EXPANDED_W).abs() < 0.5, "unfold settles to {EXPANDED_W}: {:?}", unfold_w.last());

        // Fold back and step frames: width dips gently below COLLAPSED_W then settles.
        {
            let mut w = test.root.borrow_mut::<FabAiPromptFloat>().unwrap();
            w.set_expanded(&mut test.cx, false);
        }
        let mut fold_w = Vec::new();
        for _ in 0..45 {
            test.step_next_frame(t);
            test.draw_sized(dvec2(1280.0, 800.0));
            let w = test.root.borrow::<FabAiPromptFloat>().unwrap();
            fold_w.push(w.drawn.expect("pill drawn while folding").size.x);
            t += 1.0 / 60.0;
            if !w.spring.active {
                break;
            }
        }
        let min_w = fold_w.iter().copied().fold(f64::MAX, f64::min);
        assert!(min_w < COLLAPSED_W - 1.5 && min_w >= COLLAPSED_W - 6.5, "rendered card cushions softly on fold: min={min_w:.2}");
        assert!((*fold_w.last().unwrap() - COLLAPSED_W).abs() < 0.5, "fold settles to {COLLAPSED_W}: {:?}", fold_w.last());
    }

    #[test]
    fn ai_prompt_anchors_by_cursor_on_selection_and_avoids_covering_cursor() {
        use crate::ui::shell::tests::PartTest;

        // Edge-flip test: cursor right at top-right corner never gets covered by the pill.
        let top_right = dvec2(980.0, 76.0);
        let placed = place_near_cursor(top_right, COLLAPSED_W, 30.0, 62.0, 960.0, 72.0, 720.0);
        assert!(
            !(top_right.x >= placed.x - 2.0
                && top_right.x <= placed.x + COLLAPSED_W + 2.0
                && top_right.y >= placed.y - 2.0
                && top_right.y <= placed.y + 30.0 + 2.0),
            "pill at {placed:?} must not cover cursor {top_right:?}"
        );

        let mut test = PartTest::new(|vm| {
            crate::tools::ai_prompt::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabAiPromptFloat{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.tool = Tool::Select;
            s.ui.parts_side_shown = false;
            s.ui.part_side_shown = false;
            s.plate.parts.push(PlatePart {
                element: Some(ElementId(1)),
                name: "Box 1".to_string(),
                object: "box1".to_string(),
                min_mm: [-20.0, -20.0, 0.0],
                max_mm: [20.0, 20.0, 40.0],
                ..PlatePart::default()
            });
            s.plate.parts.push(PlatePart {
                element: Some(ElementId(2)),
                name: "Box 2".to_string(),
                object: "box2".to_string(),
                min_mm: [60.0, -20.0, 0.0],
                max_mm: [100.0, 20.0, 40.0],
                ..PlatePart::default()
            });
        }
        test.draw_sized(dvec2(1280.0, 800.0));

        let send_move = |test: &mut PartTest, abs: DVec2, time: f64| {
            let ev = Event::MouseMove(MouseMoveEvent {
                abs,
                window_id: CxWindowPool::id_zero(),
                modifiers: KeyModifiers::default(),
                time,
                handled: Cell::new(Area::Empty),
                lock_delta: dvec2(0.0, 0.0),
            });
            let mut st = test.state.borrow_mut();
            test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *st));
        };

        // Track cursor at (320, 410) before selection, then select box1.
        let cursor1 = dvec2(320.0, 410.0);
        send_move(&mut test, cursor1, 0.1);
        test.state.borrow_mut().scene_state.selection.set.insert(ElementId(1));
        test.draw_sized(dvec2(1280.0, 800.0));
        let rect1 = test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.expect("pill drawn near cursor1");
        assert!((rect1.pos.x - (cursor1.x + 14.0)).abs() < 1.0, "anchored near cursor1 x: {rect1:?}");
        assert!((rect1.pos.y - (cursor1.y - 40.0)).abs() < 1.0, "anchored near cursor1 y: {rect1:?}");
        assert!(!rect1.contains(cursor1), "must not cover cursor1");

        // Moving the mouse without changing selection must NOT drag the pill around.
        let cursor2 = dvec2(760.0, 520.0);
        send_move(&mut test, cursor2, 0.2);
        test.draw_sized(dvec2(1280.0, 800.0));
        let rect_still = test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.expect("pill remains drawn");
        assert_eq!(rect_still.pos, rect1.pos, "pill stays anchored across plain mouse moves");

        // Switching selection to box2 re-anchors next to cursor2.
        {
            let mut s = test.state.borrow_mut();
            s.scene_state.selection.set.clear();
            s.scene_state.selection.set.insert(ElementId(2));
        }
        test.draw_sized(dvec2(1280.0, 800.0));
        let rect2 = test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.expect("pill drawn near cursor2");
        assert!((rect2.pos.x - (cursor2.x + 14.0)).abs() < 1.0, "re-anchored near cursor2 x: {rect2:?}");
        assert!((rect2.pos.y - (cursor2.y - 40.0)).abs() < 1.0, "re-anchored near cursor2 y: {rect2:?}");
    }
}
