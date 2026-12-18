//! Floating "AI" prompt button & input hosted at the center of the 3D gizmo pie menu.
//!
//! - Hidden by default while working in the 3D viewport (never floats near clicked geometry).
//! - Appears centered inside the 3D gizmo's radial pie menu when the gizmo center is clicked.
//! - Clicking the center `"AI"` pill closes the pie menu and unfolds the pill smoothly into a
//!   focused prompt input right at that center position.
//! - Pressing Enter folds the pill back immediately, emits [`ShellAction::AiEditSelected`],
//!   and replaces the spark icon with an animated [`LoadingSpinner`] until the AI update completes,
//!   then hides again cleanly.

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
                hot: instance(0.0)
                pixel: fn() {
                    let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                    let r = self.rect_size.y * 0.5 - 0.5
                    sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, r)
                    let fill = mix(fab.color_float, vec4(fab.color_float.xyz + vec3(0.06, 0.06, 0.07), fab.color_float.w), self.hot)
                    let stroke = mix(fab.color_float_border, fab.color_accent, self.hot)
                    sdf.fill_keep(fill)
                    sdf.stroke(stroke, mix(1.0, 1.5, self.hot))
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
                        draw_text +: {
                            color_empty: fab.color_text_input_placeholder
                            color_empty_hover: fab.color_text_input_placeholder
                            color_empty_focus: fab.color_text_input_placeholder
                        }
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

struct AiTarget {
    object: String,
    name: String,
}

/// True when there is at least one valid selected 3D object or 2D sketch target for the center AI button.
pub(crate) fn available_for(state: &AppState) -> bool {
    !resolve_targets(state).0.is_empty()
}

/// Selected non-hidden 3D objects or 2D sketches that the AI prompt applies to (or the active busy
/// targets while an AI update is still running). Returns `(targets, is_sketch)`.
fn resolve_targets(state: &AppState) -> (Vec<AiTarget>, bool) {
    if !state.ui.in_mode(PlateMode::Design)
        || state.slice_blocks_edits()
        || !matches!(state.tool, Tool::Select | Tool::Sketch)
        || matches!(state.ui.gizmo, GizmoMode::Paint | GizmoMode::Sculpt | GizmoMode::Force)
        || state.steps.marker.is_some()
        || crate::ui::test_prints::picked(state).is_some()
    {
        return (Vec::new(), false);
    }
    let collect_sketches = || -> Vec<AiTarget> {
        let mut out: Vec<AiTarget> = Vec::new();
        for s in crate::tools::sketch::selected(state) {
            let object = format!("{}/{}", s.instance, s.name);
            if !out.iter().any(|q| q.object == object) {
                out.push(AiTarget { object, name: s.name.clone() });
            }
        }
        out
    };
    if state.tool == Tool::Sketch {
        let sk = collect_sketches();
        if !sk.is_empty() {
            return (sk, true);
        }
    }
    let mut parts: Vec<AiTarget> = Vec::new();
    for el in &state.scene_state.selection.set {
        let Some(i) = state.plate.part_of(*el) else { continue };
        let p = &state.plate.parts[i];
        if !p.hidden && !p.insert && !parts.iter().any(|q| q.object == p.object) {
            parts.push(AiTarget { object: p.object.clone(), name: p.name.clone() });
        }
    }
    if parts.is_empty() && !state.picks.list.is_empty() {
        for pick in state.picks.list.iter() {
            if let Some(p) = state.plate.parts.iter().find(|p| !p.hidden && !p.insert && p.object == pick.object) {
                if !parts.iter().any(|q| q.object == p.object) {
                    parts.push(AiTarget { object: p.object.clone(), name: p.name.clone() });
                }
            }
        }
    }
    if !parts.is_empty() {
        return (parts, false);
    }
    let sk = collect_sketches();
    if !sk.is_empty() {
        return (sk, true);
    }
    if state.ui.ai_object_busy && !state.ui.ai_object_targets.is_empty() {
        let mut out: Vec<AiTarget> = Vec::new();
        let mut all_sketches = true;
        for obj in &state.ui.ai_object_targets {
            if let Some(p) = state.plate.parts.iter().find(|p| !p.hidden && p.object == *obj) {
                all_sketches = false;
                if !out.iter().any(|q| q.object == p.object) {
                    out.push(AiTarget { object: p.object.clone(), name: p.name.clone() });
                }
            } else if let Some(s) = state.plate.sketches.iter().find(|s| format!("{}/{}", s.instance, s.name) == *obj) {
                if !out.iter().any(|q| q.object == *obj) {
                    out.push(AiTarget { object: obj.clone(), name: s.name.clone() });
                }
            }
        }
        let is_sketch = all_sketches && !out.is_empty();
        return (out, is_sketch);
    }
    (Vec::new(), false)
}

/// Screen-space 2D bounding hull of selected 3D `parts` or 2D sketches in `pane`.
fn screen_hull(state: &AppState, pane: PaneId, rect: Rect, targets: &[AiTarget]) -> Option<(DVec2, DVec2)> {
    let proj = ViewProjector::new(*state.view.camera(pane), rect);
    let mut lo = dvec2(f64::MAX, f64::MAX);
    let mut hi = dvec2(f64::MIN, f64::MIN);
    let mut any = false;
    for target in targets {
        if let Some(part) = state.plate.parts.iter().find(|p| p.object == target.object) {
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
        } else if let Some(sk) = state.plate.sketches.iter().find(|s| format!("{}/{}", s.instance, s.name) == target.object) {
            for &pt in &sk.points {
                if let Some(sp) = proj.project(mm_to_world(sk.point_3d(pt, 0.0))) {
                    lo.x = lo.x.min(sp.x);
                    lo.y = lo.y.min(sp.y);
                    hi.x = hi.x.max(sp.x);
                    hi.y = hi.y.max(sp.y);
                    any = true;
                }
            }
        }
    }
    any.then_some((lo, hi))
}

/// Collapsed ("AI" pill) and unfolded (prompt input) dimensions in logical points.
const COLLAPSED_W: f64 = 54.0;
const EXPANDED_W: f64 = 264.0;
const CARD_H: f64 = 28.0;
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
    pie_hot: bool,
    #[rust]
    next_frame: NextFrame,
    #[rust]
    last_targets: Vec<String>,
    #[rust]
    anchor: Option<DVec2>,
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
            self.pie_hot = false;
        }
        self.redraw(cx);
    }
}

impl FabAiPromptFloat {
    /// True if `pos` lies inside the collapsed AI button centered at `pie_centre`.
    pub(crate) fn hit_center_pill(&self, pos: DVec2, pie_centre: DVec2, state: &AppState) -> bool {
        if !design_overlay_active(self.visible, state) || !available_for(state) {
            return false;
        }
        let rect = self.drawn.unwrap_or_else(|| Rect {
            pos: dvec2(pie_centre.x - COLLAPSED_W * 0.5, pie_centre.y - CARD_H * 0.5),
            size: dvec2(COLLAPSED_W, CARD_H),
        });
        rect.contains(pos)
    }

    /// Update hover highlight on the AI pill while it sits at the center of the gizmo pie menu.
    pub(crate) fn set_pie_hover(&mut self, cx: &mut Cx, hot: bool) {
        if self.pie_hot != hot {
            self.pie_hot = hot;
            self.card.draw_bg.set_dyn_instance(cx, live_id!(hot), &[if hot { 1.0 } else { 0.0 }]);
            self.card.redraw(cx);
        }
    }

    /// Unfold the AI prompt directly at `centre` after clicking the center AI button in the gizmo pie.
    pub(crate) fn open_from_pie(&mut self, cx: &mut Cx, centre: DVec2, state: &AppState) {
        self.set_pie_hover(cx, false);
        self.anchor = Some(centre);
        let (targets, _) = resolve_targets(state);
        self.last_targets = targets.into_iter().map(|t| t.object).collect();
        if !state.ui.ai_object_busy && !self.last_targets.is_empty() {
            self.set_expanded(cx, true);
        }
    }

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
        let Some(state) = scope.data.get::<AppState>() else { return };
        if !design_overlay_active(self.visible, state) || super::sketch::text_editing() {
            if self.expanded || self.spring.active || self.spring.pos != 0.0 {
                self.set_expanded(cx, false);
                self.spring.snap(0.0);
                self.next_frame = NextFrame::default();
            }
            self.set_pie_hover(cx, false);
            self.clear_anchor();
            return;
        }
        let busy = state.ui.ai_object_busy;
        if busy && self.expanded {
            self.set_expanded(cx, false);
        }
        let (targets, _) = resolve_targets(state);
        if targets.is_empty() {
            if self.expanded || self.spring.active || self.spring.pos != 0.0 {
                self.set_expanded(cx, false);
                self.spring.snap(0.0);
                self.next_frame = NextFrame::default();
            }
            self.set_pie_hover(cx, false);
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
        let objects: Vec<String> = targets.iter().map(|p| p.object.clone()).collect();
        if self.expanded && objects != self.last_targets && !self.last_targets.is_empty() {
            self.set_expanded(cx, false);
        }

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

        // Only route pointer events inside the drawn pill (plus hover-exit & keyboard events when expanded)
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
                    if super::transform::pie_recently_opened() && !e.modifiers.shift {
                        if let Some((k, from_3d)) = super::sketch::selected_or_active_text_key(state) {
                            if super::sketch::begin_text_edit(cx, state, k, self.pane, from_3d) {
                                return;
                            }
                        }
                    }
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
        if !design_overlay_active(self.visible, state) || super::sketch::text_editing() {
            return DrawStep::done();
        }
        let rect = cx.walk_turtle(walk);
        cx.add_rect_area(&mut self.area, rect);
        // Hide during active modal drags or other modal tools.
        if super::transform::modal_active()
            || super::sketch::changing()
            || super::merge::dragging()
            || super::array::active()
        {
            return DrawStep::done();
        }
        let (targets, is_sketch) = resolve_targets(state);
        if targets.is_empty() {
            self.clear_anchor();
            return DrawStep::done();
        }
        let busy = state.ui.ai_object_busy;
        if busy && self.expanded {
            self.set_expanded(cx, false);
        }
        let pie_at = super::transform::pie_anchor()
            .filter(|(p, _)| *p == self.pane)
            .map(|(_, c)| c);
        if let Some(c) = pie_at {
            self.anchor = Some(c);
            self.last_targets = targets.iter().map(|p| p.object.clone()).collect();
        }
        let animating = self.spring.active || self.spring.pos > 0.005;
        let show = pie_at.is_some() || self.expanded || animating || busy;
        if !show {
            self.set_pie_hover(cx, false);
            self.anchor = None;
            return DrawStep::done();
        }
        if (busy || self.spring.active) && self.next_frame == NextFrame::default() {
            self.next_frame = cx.new_next_frame();
        }

        let anchor = match self.anchor {
            Some(c) => c,
            None => screen_hull(state, self.pane, rect, &targets)
                .map_or(rect.pos + rect.size * 0.5, |(lo, hi)| (lo + hi) * 0.5),
        };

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
            let placeholder = if targets.len() == 1 {
                let name = targets[0].name.trim();
                if name.is_empty() {
                    if is_sketch { "Update selected sketch…".to_string() } else { "Update selected object…".to_string() }
                } else {
                    format!("Update {name}…")
                }
            } else if is_sketch {
                format!("Update {} selected sketches…", targets.len())
            } else {
                format!("Update {} selected objects…", targets.len())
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
        let pos = if pie_at.is_some() && !self.expanded && !animating {
            // Stay dead-center inside the open gizmo pie menu.
            let lo_x = rect.pos.x + 8.0;
            let hi_x = (rect.pos.x + rect.size.x - card_w - 8.0).max(lo_x);
            let lo_y = rect.pos.y + 8.0;
            let hi_y = (rect.pos.y + rect.size.y - CARD_H - 8.0).max(lo_y);
            dvec2(
                (anchor.x - card_w * 0.5).clamp(lo_x, hi_x),
                (anchor.y - CARD_H * 0.5).clamp(lo_y, hi_y),
            )
        } else {
            // Centered on the gizmo pie center, clamped clear of the left rail and right sidebar.
            let left_min = rect.pos.x + 62.0;
            let top_min = rect.pos.y + 72.0;
            let right_margin = if state.ui.part_side_shown || state.ui.parts_side_shown {
                state.ui.part_side_w.max(240.0) + 16.0
            } else {
                16.0
            };
            let max_x = (rect.pos.x + rect.size.x - card_w - right_margin).max(left_min);
            let max_y = (rect.pos.y + rect.size.y - CARD_H - 44.0).max(top_min);
            dvec2(
                (anchor.x - card_w * 0.5).clamp(left_min, max_x),
                (anchor.y - CARD_H * 0.5).clamp(top_min, max_y),
            )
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
        assert!(
            test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.is_none(),
            "AI button stays hidden on plain object selection until gizmo center pie opens"
        );

        // Open gizmo pie at (640, 400): collapsed AI pill appears centered in the pie.
        let pie_centre = dvec2(640.0, 400.0);
        crate::tools::transform::set_test_pie_anchor(Some((PaneId::PLATE_ZERO, pie_centre)));
        test.draw_sized(dvec2(1280.0, 800.0));
        let collapsed_rect = test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.expect("pill drawn at gizmo pie center");
        assert!((collapsed_rect.size.x - COLLAPSED_W).abs() < 1.0, "starts collapsed at ~{COLLAPSED_W}: {}", collapsed_rect.size.x);
        let pill_mid = collapsed_rect.pos + collapsed_rect.size * 0.5;
        assert!((pill_mid - pie_centre).length() < 1.5, "AI pill centers in pie menu: {pill_mid:?} vs {pie_centre:?}");

        // Click AI pill (pie closes, AI prompt unfolds centered on pie_centre) and step frames.
        crate::tools::transform::set_test_pie_anchor(None);
        {
            let st = test.state.borrow();
            let mut w = test.root.borrow_mut::<FabAiPromptFloat>().unwrap();
            w.open_from_pie(&mut test.cx, pie_centre, &st);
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

        // Fold back and step frames: width dips gently below COLLAPSED_W then hides once settled.
        {
            let mut w = test.root.borrow_mut::<FabAiPromptFloat>().unwrap();
            w.set_expanded(&mut test.cx, false);
        }
        let mut fold_w = Vec::new();
        for _ in 0..45 {
            test.step_next_frame(t);
            test.draw_sized(dvec2(1280.0, 800.0));
            let w = test.root.borrow::<FabAiPromptFloat>().unwrap();
            if let Some(r) = w.drawn {
                fold_w.push(r.size.x);
            }
            t += 1.0 / 60.0;
            if !w.spring.active {
                break;
            }
        }
        let min_w = fold_w.iter().copied().fold(f64::MAX, f64::min);
        assert!(min_w < COLLAPSED_W - 1.5 && min_w >= COLLAPSED_W - 6.5, "rendered card cushions softly on fold: min={min_w:.2}");
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.is_none(), "hides cleanly once folded and idle");
    }

    #[test]
    fn ai_prompt_stays_hidden_until_gizmo_pie_opens_and_centers_in_pie() {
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
            s.scene_state.selection.set.insert(ElementId(1));
        }

        // 1. Selecting an object and moving cursor does not float an AI pill near the cursor.
        crate::tools::transform::set_test_pie_anchor(None);
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.is_none());

        // 2. Opening the gizmo pie menu places the AI pill at its center.
        let pie_centre = dvec2(420.0, 360.0);
        crate::tools::transform::set_test_pie_anchor(Some((PaneId::PLATE_ZERO, pie_centre)));
        test.draw_sized(dvec2(1280.0, 800.0));
        let rect = test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.expect("AI button shown in pie center");
        assert!(rect.contains(pie_centre), "AI button sits over pie centre {pie_centre:?}: {rect:?}");
        assert!(test.root.borrow::<FabAiPromptFloat>().unwrap().hit_center_pill(pie_centre, pie_centre, &test.state.borrow()));

        // 3. Closing the pie hides the AI button again if it wasn't opened.
        crate::tools::transform::set_test_pie_anchor(None);
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.is_none(), "hides when pie closes");

        // 4. While busy after submitting a prompt, the spinner pill remains visible at the anchor, then hides when done.
        {
            let st = test.state.borrow();
            let mut w = test.root.borrow_mut::<FabAiPromptFloat>().unwrap();
            w.open_from_pie(&mut test.cx, pie_centre, &st);
        }
        test.state.borrow_mut().ui.ai_object_busy = true;
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.is_some(), "spinner stays visible while AI is busy");
        test.state.borrow_mut().ui.ai_object_busy = false;
        {
            let mut w = test.root.borrow_mut::<FabAiPromptFloat>().unwrap();
            w.spring.snap(0.0);
        }
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.is_none(), "hides once AI finishes");
    }

    #[test]
    fn ai_prompt_centers_in_sketch_gizmo_pie_and_targets_selected_sketch() {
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
            s.tool = Tool::Sketch;
            s.plate.sketches.push(SketchSpline {
                instance: "sketch1".into(),
                name: "rect1".into(),
                points: vec![[-15.0, -10.0], [15.0, -10.0], [15.0, 10.0], [-15.0, 10.0]],
                z: 0.0,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: None,
                project: None,
            });
        }
        crate::tools::session::with(|s| {
            s.sketch = crate::tools::sketch::SketchDraft::default();
            s.sketch.selected.push(("sketch1".into(), "rect1".into()));
        });

        let (targets, is_sketch) = resolve_targets(&test.state.borrow());
        assert!(is_sketch, "sketch selection resolves as sketch target");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].object, "sketch1/rect1");
        assert_eq!(targets[0].name, "rect1");

        // Hidden until sketch gizmo pie opens.
        crate::tools::transform::set_test_pie_anchor(None);
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.is_none());

        // Visible at sketch pie center when pie opens.
        let pie_centre = dvec2(520.0, 390.0);
        crate::tools::transform::set_test_pie_anchor(Some((PaneId::PLATE_ZERO, pie_centre)));
        test.draw_sized(dvec2(1280.0, 800.0));
        let rect = test.root.borrow::<FabAiPromptFloat>().unwrap().drawn.expect("AI button shown in sketch pie center");
        assert!(rect.contains(pie_centre), "AI pill centered on sketch pie {pie_centre:?}: {rect:?}");
        assert!(test.root.borrow::<FabAiPromptFloat>().unwrap().hit_center_pill(pie_centre, pie_centre, &test.state.borrow()));

        // Clicking AI opens input targeting sketch1/rect1.
        {
            let st = test.state.borrow();
            let mut w = test.root.borrow_mut::<FabAiPromptFloat>().unwrap();
            w.open_from_pie(&mut test.cx, pie_centre, &st);
            assert!(w.expanded);
            assert_eq!(w.last_targets, vec!["sketch1/rect1".to_string()]);
        }
        crate::tools::transform::set_test_pie_anchor(None);
        crate::tools::session::with(|s| { s.sketch = crate::tools::sketch::SketchDraft::default(); });
    }
}
