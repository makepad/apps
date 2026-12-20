//! The view tools: select (box select, the part gizmo), measure and
//! section.
//!
//! `ToolSet` — the active tool's input handler, owned by `FabViewport`, after
//! the navigator in the input chain (`api::ToolController`). It turns pointer
//! and key input into `ShellAction`s; every result it produces lives in
//! `AppState` (`measurements`, `scene_state.section`). In-flight state — the
//! half-placed measurement, a section-handle drag — lives in [`session`],
//! which the overlay reads too.
//!
//! | file | what |
//! |---|---|
//! | `snap.rs` | vertex / midpoint / edge / face snapping for the measure tool |
//! | `measure.rs` | distance / area / angle, units, the 1 mm accuracy gate |
//! | `section.rs` | section planes + section box, handles, animate-in |
//! | `isolate.rs` | H / Shift+H / Alt+H, solo |
//! | `transform.rs` | `FabPartGizmo` — move / turn / scale the selected part |
//! | `overlay.rs` | `FabToolOverlay` — everything the tools draw over the view |
//! | `force_edit.rs` | `FabForceEditor` — a load's typed values, by its glyph |

pub mod ai_prompt;
pub mod annotate;
pub mod areas;
pub mod array;
pub mod curve_ops;
pub mod dim_input;
pub mod edge_loop;
pub mod face_inset;
pub mod fine_drag;
pub mod fit;
pub mod force_edit;
pub mod handles;
pub mod isolate;
pub mod mech_grab;
pub mod measure;
pub mod merge;
pub mod obj_snap;
pub mod overlay;
pub mod paint;
pub mod picks;
pub mod pose;
pub mod post_op;
pub mod primitive;
pub mod sculpt;
pub mod section;
pub mod text_editor;
pub mod session;
pub mod sketch;
pub mod sketch_geom;
pub mod sketch_regions;
pub mod snap;
pub mod test_cube;
pub mod transform;

use crate::api::*;
use crate::api::PaneId;
use makepad_widgets_core::*;
use makepad_widgets_core::makepad_platform::thread::{Class, TaskHandle};
use std::collections::VecDeque;
use std::sync::Arc;

/// Pointer travel (points) beyond which a click becomes a drag.
const DRAG_SLOP: f64 = 4.0;

struct Down {
    pos: DVec2,
}

struct EdgeRequest {
    scene: Arc<Scene>,
    proj: ViewProjector,
    hit: SnapHit,
    kind: MeasureKind,
    radius_px: f32,
    units: Units,
}

struct EdgeTask {
    scene: Arc<Scene>,
    kind: MeasureKind,
    task: TaskHandle<Result<Measurement, &'static str>>,
}

pub struct ToolSet {
    pub pane: PaneId,
    down: Option<Down>,
    pending_edges: VecDeque<EdgeRequest>,
    edge_task: Option<EdgeTask>,
}

impl Default for ToolSet {
    fn default() -> Self {
        Self { pane: PaneId::PLATE_ZERO, down: None, pending_edges: VecDeque::new(), edge_task: None }
    }
}

impl ToolSet {
    fn finish_edge(cx: &mut Cx, result: Result<Measurement, &'static str>) {
        match result {
            Ok(m) => {
                session::with(|s| {
                    s.measure.clear();
                    s.hint = format!("{}: {}", measure::kind_label(m.kind), m.label);
                });
                cx.action(ShellAction::AddMeasurement(m));
            }
            Err(message) => session::with(|s| s.hint = message.into()),
        }
    }

    fn poll_edges(&mut self, cx: &mut Cx, state: &AppState) -> bool {
        let mut changed = false;
        if let Some(task) = &mut self.edge_task {
            if let Some(result) = task.task.try_take() {
                if Arc::ptr_eq(&task.scene, &state.scene) && state.tool == Tool::Measure(task.kind) {
                    match result {
                        Ok(result) => Self::finish_edge(cx, result),
                        Err(error) => session::with(|s| s.hint = format!("Edge measurement: {error}")),
                    }
                }
                self.edge_task = None;
                changed = true;
            }
        }
        if self.edge_task.is_none() {
            while self.pending_edges.front().is_some_and(|r| !Arc::ptr_eq(&r.scene, &state.scene) || state.tool != Tool::Measure(r.kind)) {
                self.pending_edges.pop_front();
            }
            if !self.pending_edges.is_empty() {
                let request = self.pending_edges.pop_front().unwrap();
                let scene = request.scene.clone();
                let kind = request.kind;
                match cx.task_pool().submit_named(Class::Visible, "fab-measure-edge", move || {
                    measure::edge_measurement(&request.scene, &request.proj, &request.hit, request.kind, request.radius_px, &request.units)
                }) {
                    Ok(task) => self.edge_task = Some(EdgeTask { scene, kind, task }),
                    Err(error) => {
                        session::with(|s| s.hint = format!("Edge measurement failed: {error}"));
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Snap the cursor, remembering it for the overlay's glyph.
    fn snap_at(&self, state: &AppState, input: &ViewportInput, pos: DVec2) -> Option<SnapHit> {
        let proj = ViewProjector::new(*state.view.camera(self.pane), input.rect);
        let mut opts = state.snap;
        let include_measures = match state.tool {
            Tool::Measure(MeasureKind::FaceDistance) => {
                opts.vertex = false;
                opts.edge_midpoint = false;
                opts.edge = false;
                false
            }
            Tool::Measure(MeasureKind::EdgeLength | MeasureKind::Radius) => {
                opts.vertex = false;
                opts.edge_midpoint = false;
                opts.edge = true;
                false
            }
            _ => true,
        };
        let draft_points = session::with(|s| s.measure.points.clone());
        snap::snap_for_measure(state, self.pane, &proj, pos, &opts, include_measures, None, &draft_points)
    }

    /// A section handle within grab range of the pointer.
    fn handle_at(&self, state: &AppState, input: &ViewportInput, pos: DVec2) -> Option<session::SectionHandle> {
        let proj = ViewProjector::new(*state.view.camera(self.pane), input.rect);
        let bounds = state.scene.bounds;
        let mut best: Option<(f64, session::SectionHandle)> = None;
        for (handle, world, _) in section::handles(&state.scene_state.section, &bounds) {
            if let Some(s) = proj.project(world) {
                let d = (s - pos).length();
                if d < 14.0 && best.map_or(true, |b| d < b.0) {
                    best = Some((d, handle));
                }
            }
        }
        best.map(|b| b.1)
    }

    fn start_handle_drag(&self, state: &AppState, input: &ViewportInput, pos: DVec2, handle: session::SectionHandle) -> bool {
        let proj = ViewProjector::new(*state.view.camera(self.pane), input.rect);
        let bounds = state.scene.bounds;
        let Some((world, axis)) = section::handle_anchor(&state.scene_state.section, &bounds, handle) else {
            return false;
        };
        let Some(value) = section::handle_value(&state.scene_state.section, handle) else {
            return false;
        };
        // Screen direction of one metre along the handle axis.
        let (Some(a), Some(b)) = (proj.project(world), proj.project(world + axis)) else {
            return false;
        };
        let d = b - a;
        let len = d.length();
        if len < 1e-6 {
            return false;
        }
        session::with(|s| {
            s.section_drag = Some(session::SectionDrag {
                handle,
                start: pos,
                start_value: value,
                axis_screen: d / len,
                points_per_meter: len,
            });
        });
        true
    }

    fn commit_measure(&self, cx: &mut Cx, state: &mut AppState, points: Vec<Vec3f>, normals: Vec<Vec3f>, kind: MeasureKind) {
        let units = state.units;
        if let Some(m) = measure::commit_with_normals(kind, points, normals, &units) {
            let hint = format!("{}: {}", measure::kind_label(kind), m.label);
            session::with(|s| s.hint = hint);
            cx.action(ShellAction::AddMeasurement(m));
        }
    }

    /// Place one measurement point; commit when the shape is complete.
    fn place_point(&mut self, cx: &mut Cx, state: &mut AppState, hit: SnapHit, proj: &ViewProjector) {
        let kind = match state.tool {
            Tool::Measure(k) => k,
            _ => return,
        };
        if matches!(kind, MeasureKind::EdgeLength | MeasureKind::Radius) {
            let count = hit.element.and_then(|id| state.scene.element(id))
                .map_or(0, |el| el.ranges.iter().map(|r| r.2 as usize).sum::<usize>());
            if count > snap::MAX_SCANNED_INDICES {
                log!("Edge scan of {count} indices queued on the task pool");
                self.pending_edges.push_back(EdgeRequest { scene: state.scene.clone(), proj: *proj, hit, kind, radius_px: state.snap.radius_px, units: state.units });
                session::with(|s| s.hint = "Measuring feature edge…".into());
                self.poll_edges(cx, state);
            } else {
                Self::finish_edge(cx, measure::edge_measurement(&state.scene, proj, &hit, kind, state.snap.radius_px, &state.units));
            }
            return;
        }
        if kind == MeasureKind::FaceDistance && (hit.kind != SnapKind::Face || hit.element.is_none() || hit.normal.is_none()) {
            session::with(|s| s.hint = "Pick a part's face".into());
            return;
        }
        let ready = session::with(|s| {
            if s.measure.kind != kind {
                s.measure.clear();
                s.measure.kind = kind;
            }
            // Closing an area loop by clicking the first point again.
            if kind == MeasureKind::Area && s.measure.points.len() >= 3 {
                if (s.measure.points[0] - hit.point).length() < 1e-3 {
                    s.measure.snaps.clear();
                    return Some((std::mem::take(&mut s.measure.points), std::mem::take(&mut s.measure.normals)));
                }
            }
            s.measure.points.push(hit.point);
            s.measure.snaps.push(hit.kind);
            s.measure.normals.push(hit.normal.unwrap_or_default());
            s.hint = format!(
                "{} point {} · {}",
                measure::kind_label(kind),
                s.measure.points.len(),
                snap::label(hit.kind)
            );
            if s.measure.points.len() >= measure::needed(kind) {
                s.measure.snaps.clear();
                Some((std::mem::take(&mut s.measure.points), std::mem::take(&mut s.measure.normals)))
            } else {
                None
            }
        });
        if let Some((points, normals)) = ready {
            self.commit_measure(cx, state, points, normals, kind);
        }
    }

    /// Enter / right-click while an area loop is open.
    fn close_loop(&self, cx: &mut Cx, state: &mut AppState) -> bool {
        let kind = match state.tool {
            Tool::Measure(k) => k,
            _ => return false,
        };
        let points = session::with(|s| {
            if s.measure.points.len() >= 3 {
                s.measure.snaps.clear();
                s.measure.normals.clear();
                Some(std::mem::take(&mut s.measure.points))
            } else {
                None
            }
        });
        match points {
            Some(p) => {
                self.commit_measure(cx, state, p, Vec::new(), kind);
                true
            }
            None => false,
        }
    }

    fn place_section_from_hit(&self, cx: &mut Cx, state: &AppState, hit: &RayHit) {
        let target = section::single(section::plane_from_hit(hit));
        let bounds = state.scene.bounds;
        let (anim, first) = section::animate_to(&state.scene_state.section, target, &bounds);
        session::with(|s| {
            s.section_anim = Some(anim);
            s.hint = format!("Section from face — drag the handle to offset, {} to flip", crate::ui::keymap::shortcut(crate::ui::keymap::ShortcutId::SectionFlip));
        });
        cx.action(ShellAction::SetSection(first));
    }
}

impl ToolController for ToolSet {
    fn handle(&mut self, cx: &mut Cx, input: &ViewportInput, state: &mut AppState) -> InputResponse {
        if post_op::active() {
            match input.kind {
                ViewportInputKind::KeyDown { key, mods, repeat } => {
                    if post_op::handle_key_event(cx, key, mods, repeat, true) {
                        sync_creation_ime(cx);
                        return InputResponse::consumed();
                    }
                }
                ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
                    if post_op::handle_pointer_down(cx, pos) {
                        return InputResponse::consumed();
                    }
                }
                _ => {}
            }
        }
        if let Some(response) = annotate::handle(cx, input, state, self.pane) {
            self.down = None;
            return response;
        }
        if let Some(response) = paint::handle(cx, input, state) {
            self.down = None;
            return response;
        }
        if let Some(response) = sculpt::handle(cx, input, state) {
            self.down = None;
            return response;
        }
        if let Some(response) = areas::handle(cx, input, state, self.pane) {
            self.down = None;
            return response;
        }
        if let Some(response) = array::handle(cx, input, state, self.pane) {
            self.down = None;
            return response;
        }
        if let Some(response) = merge::handle(cx, input, state, self.pane) {
            self.down = None;
            return response;
        }
        if let Some(response) = primitive::handle(cx, input, state, self.pane) {
            self.down = None;
            return response;
        }
        if let Some(response) = sketch::handle(cx, input, state, self.pane) {
            self.down = None;
            return response;
        }
        match input.kind {
            ViewportInputKind::Frame { .. } => {
                let redraw = self.poll_edges(cx, state);
                InputResponse { redraw, wants_frames: self.edge_task.is_some() || !self.pending_edges.is_empty(), ..Default::default() }
            }
            ViewportInputKind::PointerDown {
                button: PointerButton::Primary,
                pos,
                mods,
                ..
            } => {
                if state.ui.lay_flat && mods.shift {
                    self.down = None;
                    return InputResponse::default();
                }
                self.down = Some(Down { pos });
                if state.tool == Tool::Section && !mods.shift {
                    if let Some(handle) = self.handle_at(state, input, pos) {
                        if self.start_handle_drag(state, input, pos, handle) {
                            return InputResponse::consumed();
                        }
                    }
                }
                InputResponse {
                    consumed: true,
                    ..Default::default()
                }
            }

            ViewportInputKind::PointerDown {
                button: PointerButton::Secondary,
                ..
            } => {
                // Right-click closes an open area loop; otherwise it belongs
                // to whoever owns context menus.
                if self.close_loop(cx, state) {
                    InputResponse::consumed()
                } else {
                    InputResponse::default()
                }
            }

            ViewportInputKind::PointerMove { pos, buttons, mods, .. } => {
                let mut resp = InputResponse::default();
                if state.ui.lay_flat && buttons == 0 {
                    resp.cursor = Some(if state.view.hover.is_some_and(|hit| state.plate.part_of(hit.element).is_some()) { MouseCursor::Crosshair } else { MouseCursor::Default });
                } else if state.tool == Tool::Select && buttons == 0 && cx.mouse_cursor() != MouseCursor::Default {
                    resp.cursor = Some(MouseCursor::Default);
                }
                // 1. a section handle drag
                let drag = session::with(|s| s.section_drag);
                if let Some(drag) = drag {
                    if buttons & 1 != 0 {
                        let d = pos - drag.start;
                        let along = (d.x * drag.axis_screen.x + d.y * drag.axis_screen.y) / drag.points_per_meter.max(1e-6);
                        let mut value = drag.start_value + along as f32;
                        if mods.control {
                            value = (value * 1000.0).round() * 0.001; // 1 mm snap
                        }
                        let mut section = state.scene_state.section.clone();
                        let limits = state.scene.bounds;
                        section::apply_handle(&mut section, drag.handle, value, &limits);
                        session::with(|s| {
                            s.hint = format!("Section offset {:.1} mm", value * 1000.0);
                            s.section_anim = None;
                        });
                        cx.action(ShellAction::SetSection(section));
                        return InputResponse::consumed();
                    }
                    session::with(|s| s.section_drag = None);
                }

                // 2. snapping preview under the cursor
                match state.tool {
                    Tool::Measure(kind) => {
                        let hit = self.snap_at(state, input, pos);
                        session::with(|s| {
                            s.snap_cursor = hit;
                            s.measure.kind = kind;
                            s.measure.preview = hit;
                        });
                        resp.redraw = true;
                    }
                    Tool::Section => {
                        let hover = self.handle_at(state, input, pos);
                        let changed = session::with(|s| {
                            let c = s.section_hover != hover;
                            s.section_hover = hover;
                            c
                        });
                        if changed {
                            resp.redraw = true;
                            if hover.is_some() {
                                resp.cursor = Some(MouseCursor::Grab);
                            }
                        }
                    }
                    _ => {
                        if state.tool == Tool::Select && buttons == 0 && !state.ui.lay_flat && resp.cursor.is_none()
                            && cx.mouse_cursor() != MouseCursor::Default
                        {
                            resp.cursor = Some(MouseCursor::Default);
                        }
                        let had = session::with(|s| {
                            let had = s.snap_cursor.is_some() || s.measure.preview.is_some();
                            s.snap_cursor = None;
                            s.measure.preview = None;
                            had
                        });
                        resp.redraw = had;
                    }
                }
                resp
            }

            ViewportInputKind::PointerUp {
                button: PointerButton::Primary,
                pos,
                mods,
            } => {
                if let Some(drag) = session::with(|s| s.section_drag.take()) {
                    if let (Some(val_m), Some((anchor_m, _))) = (
                        section::handle_value(&state.scene_state.section, drag.handle),
                        section::handle_anchor(&state.scene_state.section, &state.scene.bounds, drag.handle),
                    ) {
                        post_op::stage_gesture(post_op::GestureHint::Section {
                            handle: drag.handle,
                            offset_mm: val_m as f64 * 1000.0,
                            anchor_mm: [
                                anchor_m.x as f64 * 1000.0,
                                anchor_m.y as f64 * 1000.0,
                                anchor_m.z as f64 * 1000.0,
                            ],
                            pane: self.pane,
                        });
                        cx.action(ShellAction::SetSection(state.scene_state.section.clone()));
                    }
                    return InputResponse::consumed();
                }
                let Some(down) = self.down.take() else {
                    return InputResponse::default();
                };
                if (pos - down.pos).length() > DRAG_SLOP {
                    return InputResponse::default();
                }

                match state.tool {
                    Tool::Select => {
                        // A click on a step's marker is theirs: the part under it stays picked.
                        if crate::tools::picks::active(state) && state.steps.marker.is_some() {
                            return InputResponse::consumed();
                        }
                        if state.ui.lay_flat && !mods.shift {
                            // A test print's piece shown, picked in place or the ticked ones on the
                            // bed: the click lays the piece, where the app finds the face it meets.
                            let piece = match (state.test_cut_shown(), state.plate.whole.is_some()) {
                                (true, _) => crate::ui::test_prints::picked(state).map(|t| Some(t.name.clone())),
                                (false, true) => Some(None),
                                (false, false) => None,
                            };
                            if let (Some(name), Some(_)) = (piece, input.hit) {
                                let ray = ViewProjector::new(*state.view.camera(self.pane), input.rect).ray(pos);
                                let mm = |v: Vec3f| [v.x as f64 * 1000.0, v.y as f64 * 1000.0, v.z as f64 * 1000.0];
                                cx.action(TestPrintAction::LayFlat { name, from: mm(ray.origin), dir: [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64] });
                                state.ui.lay_flat = false;
                                cx.set_cursor(MouseCursor::Default);
                                crate::ui::redraw(cx, &[ids!(tab_viewport)]);
                                return InputResponse::consumed();
                            }
                            if let Some(hit) = input.hit {
                                if let Some(i) = state.plate.part_of(hit.element) {
                                    cx.action(PartAction::LayFlat {
                                        object: state.plate.parts[i].object.clone(),
                                        normal: [hit.normal.x as f64, hit.normal.y as f64, hit.normal.z as f64],
                                    });
                                    state.ui.lay_flat = false;
                                    cx.set_cursor(MouseCursor::Default);
                                    // Tool drafts and lay-flat controls live in the viewport; committed actions refresh other panels.
                                    crate::ui::redraw(cx, &[ids!(tab_viewport)]);
                                    return InputResponse::consumed();
                                }
                            }
                        }
                        let proj = ViewProjector::new(*state.view.camera(self.pane), input.rect);
                        if let Some(index) = measure::pick(state, &proj, pos) {
                            cx.action(MeasureAction::Select(index));
                            return InputResponse::consumed();
                        }
                        // A click on a part picks the part, on nothing nothing: a print
                        // settings box or override picked before is not any more.
                        let unpick = |cx: &mut Cx| {
                            if state.ui.picked_override.is_some() || crate::ui::param_panel::picked_volume(state).is_some() || crate::ui::test_prints::picked(state).is_some() {
                                cx.action(ShellAction::PickOverride(None));
                            }
                        };
                        // the scheme's modifier (Shift in Fab's) adds a click to the selection
                        let toggle = state.ui.nav.toggles_selection(&mods);
                        match input.hit {
                            Some(hit) => {
                                // In the Edit shape mode (or Shift+Alt loop-entering sequential
                                // mode on the already-selected model), keep the owning part selected.
                                let keep_selected = toggle
                                    && (crate::tools::picks::active(state)
                                        || (mods.alt
                                            && crate::tools::picks::sequential_ready(state)
                                            && state.scene_state.selection.contains(hit.element)));
                                if keep_selected {
                                    cx.action(ShellAction::SelectAdd(hit.element));
                                } else if toggle {
                                    cx.action(ShellAction::SelectToggle(hit.element));
                                } else {
                                    cx.action(ShellAction::SelectOnly(hit.element));
                                    unpick(cx);
                                }
                                // Move, Turn and Scale work on what a click picks: the part,
                                // not a feature of it the tree had in focus.
                                if state.params.focus.is_some() && matches!(state.ui.gizmo, GizmoMode::Move | GizmoMode::Rotate | GizmoMode::Scale) {
                                    cx.action(crate::params::ParamAction::Focus(None));
                                }
                            }
                            // a click on nothing lets go of it all, unless the modifier is held
                            // or the click landed on the outer silhouette half of a corner vertex
                            // dot or selectable sharp edge.
                            None => {
                                let pick_active = crate::tools::picks::active(state);
                                let seq_ready = crate::tools::picks::sequential_ready(state);
                                let eff_filter = if pick_active { state.picks.filter } else { crate::tools::picks::PickFilter::ANY };
                                let sub_el = if pick_active || seq_ready {
                                    let edge_loop = mods.alt && eff_filter.has_edge();
                                    let edge_reach = if edge_loop || (eff_filter.has_edge() && !eff_filter.has_face() && !eff_filter.has_body()) {
                                        18.0
                                    } else {
                                        10.0
                                    };
                                    if edge_loop {
                                        crate::tools::picks::edge_near_at(state, self.pane, &proj, pos, edge_reach).or_else(|| {
                                            eff_filter
                                                .has_vertex()
                                                .then(|| crate::tools::picks::vertex_dot_at(state, self.pane, &proj, pos, 18.0))
                                                .flatten()
                                        })
                                    } else {
                                        eff_filter
                                            .has_vertex()
                                            .then(|| crate::tools::picks::vertex_dot_at(state, self.pane, &proj, pos, 18.0))
                                            .flatten()
                                            .or_else(|| {
                                                eff_filter
                                                    .has_edge()
                                                    .then(|| crate::tools::picks::edge_near_at(state, self.pane, &proj, pos, edge_reach))
                                                    .flatten()
                                            })
                                    }
                                } else {
                                    None
                                };
                                if let Some(el) = sub_el {
                                    if toggle {
                                        cx.action(ShellAction::SelectAdd(el));
                                    } else if !state.scene_state.selection.contains(el) {
                                        cx.action(ShellAction::SelectOnly(el));
                                        unpick(cx);
                                    }
                                } else if !(toggle && state.ui.nav != NavScheme::Onshape) {
                                    cx.action(ShellAction::ClearSelection);
                                    unpick(cx);
                                }
                            }
                        }
                        InputResponse::consumed()
                    }
                    Tool::MeasureFit => {
                        if !fit::in_pane(state, self.pane) { return InputResponse::default(); }
                        if let Some(hit) = input.hit {
                            if let Some(part) = state.plate.part_of(hit.element) {
                                let pick = FitPick {
                                    element: hit.element, part: state.plate.parts[part].object.clone(),
                                    point: measure::position(hit.point).map(|p| p * 1000.0),
                                    normal: measure::position(hit.normal),
                                };
                                if let Some(action) = session::with(|s| s.fit.pick(pick)) { cx.action(action); }
                                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                            }
                        }
                        InputResponse::consumed()
                    }
                    Tool::Measure(_) => {
                        if let Some(hit) = self.snap_at(state, input, pos) {
                            let proj = ViewProjector::new(*state.view.camera(self.pane), input.rect);
                            self.place_point(cx, state, hit, &proj);
                        }
                        InputResponse { wants_frames: self.edge_task.is_some() || !self.pending_edges.is_empty(), ..InputResponse::consumed() }
                    }
                    Tool::Section => {
                        match input.hit {
                            Some(hit) => self.place_section_from_hit(cx, state, &hit),
                            None => session::with(|s| s.hint = "Click a part's face to cut there".into()),
                        }
                        InputResponse::consumed()
                    }
                    // Out of the Sliced view its tools draw nothing.
                    Tool::NoTrees | Tool::SettingsHere | Tool::Sketch | Tool::Primitive(_) | Tool::Pose => InputResponse::default(),
                }
            }

            ViewportInputKind::HoverOut => {
                if state.ui.lay_flat {
                    cx.set_cursor(MouseCursor::Default);
                }
                let had = session::with(|s| {
                    let had = s.snap_cursor.is_some() || s.measure.preview.is_some();
                    s.snap_cursor = None;
                    s.measure.preview = None;
                    had
                });
                InputResponse {
                    redraw: had,
                    ..Default::default()
                }
            }

            ViewportInputKind::KeyDown { key, mods, repeat }
                if !repeat && !mods.control && !mods.logo && !state.ui.in_mode(PlateMode::Mechanics) => {
                match key {
                    KeyCode::Backspace | KeyCode::Delete => {
                        if !delete_measurement(cx, state, key) {
                            return InputResponse::default();
                        }
                    }
                    KeyCode::ReturnKey | KeyCode::NumpadEnter => {
                        if !self.close_loop(cx, state) {
                            return InputResponse::default();
                        }
                    }
                    KeyCode::Escape if state.tool == Tool::MeasureFit => {
                        cx.action(ShellAction::ClearFit);
                        cx.action(ShellAction::SetTool(Tool::Select));
                        if state.ui.gizmo != GizmoMode::Off {
                            cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
                        }
                        cx.set_cursor(MouseCursor::Default);
                        return InputResponse::consumed();
                    }
                    KeyCode::Escape => {
                        // a command at a pick (Round) ends and returns to Selection mode
                        if state.params.command.is_some() {
                            cx.action(crate::params::ParamAction::EndCommand);
                            if state.tool != Tool::Select {
                                cx.action(ShellAction::SetTool(Tool::Select));
                            }
                            if state.ui.gizmo != GizmoMode::Off {
                                cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
                            }
                            return InputResponse::consumed();
                        }
                        if state.ui.lay_flat {
                            state.ui.lay_flat = false;
                            self.down = None;
                            if state.tool != Tool::Select {
                                cx.action(ShellAction::SetTool(Tool::Select));
                            }
                            if state.ui.gizmo != GizmoMode::Off {
                                cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
                            }
                            cx.set_cursor(MouseCursor::Default);
                            crate::ui::redraw(cx, &[ids!(tab_viewport)]);
                            return InputResponse::consumed();
                        }
                        self.pending_edges.clear();
                        if let Some(task) = self.edge_task.take() { task.task.cancel(); }
                        session::with(|s| {
                            s.measure.clear();
                            s.measure_drag = None;
                            s.section_drag = None;
                        });
                        // End any active tool or gizmo mode and return to Selection mode.
                        if state.tool != Tool::Select || state.ui.gizmo != GizmoMode::Off {
                            if state.tool != Tool::Select {
                                cx.action(ShellAction::SetTool(Tool::Select));
                            }
                            if state.ui.gizmo != GizmoMode::Off {
                                cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
                            }
                            cx.set_cursor(MouseCursor::Default);
                        } else {
                            cx.action(ShellAction::ClearSelection);
                            if state.ui.picked_override.is_some() || crate::ui::param_panel::picked_volume(state).is_some() || crate::ui::test_prints::picked(state).is_some() {
                                cx.action(ShellAction::PickOverride(None));
                            }
                        }
                    }
                    _ => return InputResponse::default(),
                }
                InputResponse::consumed()
            }

            _ => InputResponse::default(),
        }
    }
}

/// Widget registration.
pub fn script_mod(vm: &mut ScriptVm) {
    overlay::script_mod(vm);
    transform::script_mod(vm);
    test_cube::script_mod(vm);
    mech_grab::script_mod(vm);
    pose::script_mod(vm);
    handles::script_mod(vm);
    force_edit::script_mod(vm);
    ai_prompt::script_mod(vm);
}

/// The tools' action hook, called from `App::dispatch`.
pub fn apply(cx: &mut Cx, state: &mut AppState, action: &ShellAction) -> bool {
    let changed = match action {
        ShellAction::SelectOnly(_) | ShellAction::SelectToggle(_) | ShellAction::SelectAdd(_)
        | ShellAction::ClearSelection => {
            session::with(|s| {
                s.measure_drag = None;
                s.snap_cursor = None;
                s.merge.pick = None;
            });
            sketch::clear_selection(cx);
            array::sync_selection(cx, state);
            true
        }
        ShellAction::SelectSet(ids) => {
            if sketch::is_slice_picking() && !ids.is_empty() {
                let targets: Vec<String> = ids
                    .iter()
                    .filter_map(|el| state.plate.part_of(*el))
                    .map(|i| &state.plate.parts[i])
                    .filter(|p| !p.hidden && !p.insert && !p.is_board())
                    .map(|p| p.object.clone())
                    .collect();
                if !targets.is_empty() && sketch::execute_slice_pick_targets(cx, state, targets) {
                    return true;
                }
            }
            session::with(|s| {
                s.measure_drag = None;
                s.snap_cursor = None;
                s.merge.pick = None;
            });
            array::sync_selection(cx, state);
            true
        }
        ShellAction::Loaded(_) | ShellAction::SceneUpdated { .. } => {
            if matches!(action, ShellAction::Loaded(_)) {
                // another document: the marks were of the last one
                session::with(|s| {
                    s.marker = Default::default();
                    s.sketch.pending_inset_splines.clear();
                    s.sketch.inset_extrude_focus = false;
                });
            } else {
                session::with(|s| {
                    s.sketch.pending_inset_splines.retain(|ps| {
                        !state
                            .plate
                            .sketches
                            .iter()
                            .any(|existing| existing.instance == ps.instance && existing.name == ps.name)
                    });
                });
            }
            session::with(|s| {
                // A queued paint edit finishing must not swallow the next press.
                // The brush validates the retained part's placement before sampling.
                let keep_paint = matches!(action, ShellAction::SceneUpdated { frame: false, .. }) && paint::active(state);
                let draft = keep_paint.then(|| std::mem::take(&mut s.paint));
                let keep_sculpt = matches!(action, ShellAction::SceneUpdated { frame: false, .. }) && sculpt::active(state);
                let sculpt = keep_sculpt.then(|| std::mem::take(&mut s.sculpt));
                // Live seam bevel/chamfer previews emit `SceneUpdated { frame: false }` mid-drag:
                // keep the active 3D seam drag alive so PointerMove keeps tracking and PointerUp commits.
                let merge_drag = if matches!(action, ShellAction::SceneUpdated { frame: false, .. }) && merge::editing(state) {
                    s.merge.drag.take().filter(|drag| {
                        state.plate.merged_seams.iter().any(|m| m.object == drag.object)
                            || state.plate.parts.iter().any(|p| p.object == drag.object)
                    })
                } else {
                    None
                };
                // A new display tessellation of the same plate can arrive between the picks.
                // The host clears a fit when the evaluated model changes.
                let fit = match action {
                    ShellAction::SceneUpdated { scene, .. } if state.tool == Tool::MeasureFit && s.fit.same_elements(scene) => Some(std::mem::take(&mut s.fit)),
                    _ => None,
                };
                s.reset_for_scene();
                if let Some(fit) = fit { s.fit = fit; }
                // the released stroke is in the plate now (its paint bakes and shows it)
                if let Some(mut draft) = draft { draft.hover = None; draft.pending = None; s.paint = draft; }
                if let Some(mut draft) = sculpt { draft.hover = None; s.sculpt = draft; }
                if let Some(drag) = merge_drag { s.merge.drag = Some(drag); }
            });
            true
        }
        ShellAction::ClearFit if state.tool == Tool::MeasureFit => {
            session::with(|s| s.fit.clear());
            true
        }
        ShellAction::TurnFit if state.tool == Tool::MeasureFit => {
            if let Some(action) = session::with(|s| s.fit.turn()) { cx.action(action); }
            true
        }
        ShellAction::SetTool(tool) => {
            state.ui.lay_flat = false;
            if *tool != Tool::Select {
                array::cancel(cx);
            } else {
                cx.set_cursor(MouseCursor::Default);
            }
            session::with(|s| {
                s.measure.clear();
                s.measure_drag = None;
                s.section_drag = None;
                if *tool == Tool::Select {
                    s.sketch.hover = None;
                    s.sketch.snapped = None;
                    s.sketch.hover_close = false;
                    s.sketch.project_pick = false;
                    s.sketch.project_hover = None;
                    s.sketch.slice_pick = false;
                    s.sketch.slice_hover = None;
                    s.sketch.sweep_pick = None;
                    s.sketch.sweep_hover = None;
                    s.sketch.points.clear();
                    s.sketch.draw_plane = None;
                    s.sketch.draw_z = None;
                    s.sketch.draw_on_surface = false;
                    s.sketch.hover_surface = None;
                    sketch::clear_shape_progress(&mut s.sketch);
                } else {
                    s.sketch.edge_loop_op = None;
                }
                if !matches!(tool, Tool::Primitive(_)) || s.primitive.dim_input.is_some() {
                    s.primitive.clear();
                }
                s.merge.pick = None;
                if *tool != Tool::MeasureFit { s.fit.clear(); }
                if let Tool::Measure(k) = tool {
                    s.measure.kind = *k;
                }
                if s.sketch.edge_loop_op.is_none() {
                    s.hint.clear();
                }
            });
            true
        }
        ShellAction::SetWorkspace(_) if !state.ui.in_mode(PlateMode::Design) => {
            state.ui.lay_flat = false;
            session::with(|s| {
                s.merge.pick = None;
                s.primitive.clear();
                s.sketch.edge_loop_op = None;
            });
            true
        }
        _ => false,
    };
    sync_creation_ime(cx);
    changed
}

fn creation_ime_config(multiline_text: bool) -> makepad_widgets_core::makepad_platform::ime::TextInputConfig {
    use makepad_widgets_core::makepad_platform::ime::{
        AutoCapitalize, AutoCorrect, InputMode, ReturnKeyType, SoftKeyboardConfig, TextInputConfig,
    };
    if multiline_text {
        TextInputConfig {
            soft_keyboard: SoftKeyboardConfig {
                input_mode: InputMode::Text,
                autocapitalize: AutoCapitalize::None,
                autocorrect: AutoCorrect::Disabled,
                return_key_type: ReturnKeyType::Default,
            },
            is_multiline: true,
            submit_on_enter: false,
            ..Default::default()
        }
    } else {
        TextInputConfig {
            soft_keyboard: SoftKeyboardConfig {
                input_mode: InputMode::Decimal,
                autocapitalize: AutoCapitalize::None,
                autocorrect: AutoCorrect::Disabled,
                return_key_type: ReturnKeyType::Done,
            },
            is_multiline: false,
            submit_on_enter: true,
            ..Default::default()
        }
    }
}

/// True while inline viewport text input (`Tab` dimension entry or inline 3D text editing) is active.
pub fn creation_text_active() -> bool {
    primitive::text_input_active()
        || sketch::text_input_active()
        || sketch::text_editing()
        || post_op::active()
}

/// Keep the OS text input context (`ShowTextIME` / `HideTextIME`) aligned with whether inline
/// viewport typing (`Tab` dimension entry or inline 3D text editing) wants keystrokes.
/// macOS AppKit only forwards keystrokes to `NSTextInputContext` (emitting `Event::TextInput`)
/// while the window's IME is active.
pub fn sync_creation_ime(cx: &mut Cx) {
    let want_ime = creation_text_active() && !cx.key_focus_takes_text();
    let is_text = sketch::text_editing();
    let (was, was_text) = session::with(|s| {
        let prev = (s.creation_ime_active, s.creation_ime_is_text);
        s.creation_ime_active = want_ime;
        s.creation_ime_is_text = is_text;
        prev
    });
    if want_ime && (!was || was_text != is_text) {
        cx.show_text_ime_with_config(Area::Empty, Rect::default(), creation_ime_config(is_text));
    } else if !want_ime && was && !cx.key_focus_takes_text() {
        cx.hide_text_ime();
    }
}

/// Anchor the OS text input context on the focused dimension pill or inline 3D text caret during draw.
pub fn sync_creation_ime_rect(cx: &mut Cx, area: Area, cursor_rect: Rect) {
    if !creation_text_active() || cx.key_focus_takes_text() {
        return;
    }
    let is_text = sketch::text_editing();
    session::with(|s| {
        s.creation_ime_active = true;
        s.creation_ime_is_text = is_text;
    });
    cx.show_text_ime_with_config(area, cursor_rect, creation_ime_config(is_text));
}

/// Route `Tab`, `Enter`, `Escape`, `Backspace`, arrow nudges, and bare typing swallows at the app
/// level during inline 3D text editing, primitive/sketch creation, or post-operation Tab adjustment
/// (leaving character insertion to `Event::TextInput`).
pub fn handle_creation_key(cx: &mut Cx, state: &AppState, ke: &KeyEvent) -> bool {
    let pane = state.view.active_plate();
    let handled = if post_op::active() {
        post_op::handle_key_event(cx, ke.key_code, ke.modifiers, ke.is_repeat, false)
    } else if sketch::text_editing() {
        text_editor::handle_key(cx, ke.key_code, ke.modifiers, ke.is_repeat)
    } else if primitive::active(state)
        && primitive::handle_key_event(cx, state, pane, ke.key_code, ke.modifiers, ke.is_repeat, false)
    {
        true
    } else if sketch::active(state)
        && sketch::handle_key_event(cx, state, pane, ke.key_code, ke.modifiers, ke.is_repeat, false)
    {
        true
    } else if sketch::editing(state)
        && sketch::text_input_active()
        && sketch::handle_key_event(cx, state, pane, ke.key_code, ke.modifiers, ke.is_repeat, false)
    {
        true
    } else if ke.key_code == KeyCode::Tab
        && !ke.modifiers.control
        && !ke.modifiers.logo
        && !ke.modifiers.alt
        && !ke.is_repeat
    {
        cx.action(post_op::PostOpAction::RequestOpen);
        true
    } else {
        false
    };
    sync_creation_ime(cx);
    handled
}

/// Route OS `Event::TextInput` characters into inline 3D text editing or creation/post-op dimension pills.
pub fn handle_creation_text(cx: &mut Cx, state: &AppState, text: &str) -> bool {
    let handled = if post_op::active() {
        post_op::handle_text_input(cx, text)
    } else if sketch::text_editing() {
        text_editor::handle_text(cx, text)
    } else if primitive::text_input_active() {
        primitive::handle_text_input(cx, state, text)
    } else if sketch::text_input_active() {
        sketch::handle_text_input(cx, state, text)
    } else {
        false
    };
    sync_creation_ime(cx);
    handled
}

/// While actively drawing a spline, multi-step sketch shape, 3D primitive, or measurement,
/// Undo (`Cmd/Ctrl+Z` / Edit → Undo / toolbar Undo) removes the last placed anchor or vertex
/// instead of undoing committed model history. Returns `true` when an in-progress drawing step
/// was undone.
pub fn undo_drawing_step(cx: &mut Cx, state: &AppState) -> bool {
    let handled = if sketch::active(state) && sketch::undo_drawing_step(cx, state) {
        true
    } else if primitive::active(state) && primitive::undo_step(cx) {
        true
    } else if matches!(state.tool, Tool::Measure(_))
        && session::with(|s| {
            if s.measure.is_empty() {
                return false;
            }
            s.measure.undo();
            true
        })
    {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
        true
    } else {
        false
    };
    if handled {
        sync_creation_ime(cx);
    }
    handled
}

/// Used by global keys (Parts or viewport focus) and the viewport's tool input.
/// Backspace's draft undo takes priority over deleting a saved ruler.
pub fn delete_measurement(cx: &mut Cx, state: &AppState, key: KeyCode) -> bool {
    if (key == KeyCode::Backspace || state.selected_measure.is_none()) && matches!(state.tool, Tool::Measure(_)) && session::with(|s| {
        if s.measure.is_empty() { return false; }
        s.measure.undo();
        true
    }) {
        // Tool drafts and lay-flat controls live in the viewport; committed actions refresh other panels.
        crate::ui::redraw(cx, &[ids!(tab_viewport)]);
        return true;
    }
    if let Some(index) = state.selected_measure {
        session::with(|s| s.measure_drag = None);
        cx.action(MeasureAction::Delete(index));
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::stage::StageAction;

    fn esc_input() -> ViewportInput {
        ViewportInput {
            rect: Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) },
            hit: None,
            kind: ViewportInputKind::KeyDown {
                key: KeyCode::Escape,
                mods: KeyModifiers::default(),
                repeat: false,
            },
        }
    }

    #[test]
    fn escape_ends_active_tool_and_gizmo_modes_into_selection_mode() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut tools = ToolSet::default();

        // 1. Non-Select tools (Measure, MeasureFit, Section, NoTrees, SettingsHere) exit straight to Select.
        for tool in [
            Tool::Measure(MeasureKind::Distance),
            Tool::MeasureFit,
            Tool::Section,
            Tool::NoTrees,
            Tool::SettingsHere,
        ] {
            let mut state = AppState::default();
            state.ui.enter(Workspace::Design);
            state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            state.apply_core(&ShellAction::SetTool(tool));
            state.ui.gizmo = GizmoMode::Move;
            let acts = cx.capture_actions(|cx| {
                let r = tools.handle(cx, &esc_input(), &mut state);
                assert!(r.consumed, "{tool:?}: Escape consumed");
            });
            assert!(
                acts.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Select)))),
                "{tool:?}: Escape switches to Tool::Select"
            );
            assert!(
                acts.iter().any(|a| matches!(a.downcast_ref::<StageAction>(), Some(StageAction::Gizmo(GizmoMode::Off)))),
                "{tool:?}: Escape switches to GizmoMode::Off"
            );
        }

        // 2. Non-Off GizmoMode (Move, Rotate, Scale, Shape, Paint, Sculpt, Force) switches back to GizmoMode::Off.
        for gizmo in [
            GizmoMode::Move,
            GizmoMode::Rotate,
            GizmoMode::Scale,
            GizmoMode::Shape,
            GizmoMode::Paint,
            GizmoMode::Sculpt,
            GizmoMode::Force,
        ] {
            let mut state = AppState::default();
            state.ui.enter(Workspace::Design);
            state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            state.apply_core(&ShellAction::SetTool(Tool::Select));
            state.ui.gizmo = gizmo;
            let acts = cx.capture_actions(|cx| {
                let r = tools.handle(cx, &esc_input(), &mut state);
                assert!(r.consumed, "{gizmo:?}: Escape consumed");
            });
            assert!(
                acts.iter().any(|a| matches!(a.downcast_ref::<StageAction>(), Some(StageAction::Gizmo(GizmoMode::Off)))),
                "{gizmo:?}: Escape returns to Selection mode (GizmoMode::Off)"
            );
            assert!(
                !acts.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::ClearSelection))),
                "{gizmo:?}: Escape exits mode without clearing selection"
            );
        }

        // 3. Tool::Sketch with an already-selected shape exits to Tool::Select first while keeping selection.
        {
            let mut state = AppState::default();
            state.ui.enter(Workspace::Design);
            state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            state.apply_core(&ShellAction::SetTool(Tool::Sketch));
            session::with(|s| {
                s.sketch = Default::default();
                s.sketch.selected = vec![("sketch1".into(), "spline1".into())];
            });
            let acts = cx.capture_actions(|cx| {
                let r = tools.handle(cx, &esc_input(), &mut state);
                assert!(r.consumed);
            });
            assert!(acts.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Select)))));
            assert_eq!(
                session::with(|s| s.sketch.selected.clone()),
                vec![("sketch1".to_string(), "spline1".to_string())],
                "exiting Sketch keeps the selected shape"
            );
            session::with(|s| s.sketch = Default::default());
        }

        // 4. Already in Selection mode (Tool::Select + GizmoMode::Off): Escape clears selection.
        {
            let mut state = AppState::default();
            state.ui.enter(Workspace::Design);
            state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            state.apply_core(&ShellAction::SetTool(Tool::Select));
            state.ui.gizmo = GizmoMode::Off;
            let acts = cx.capture_actions(|cx| {
                let r = tools.handle(cx, &esc_input(), &mut state);
                assert!(r.consumed);
            });
            assert!(acts.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::ClearSelection))));
        }
    }

    #[test]
    fn tab_creation_input_activates_and_hides_os_text_ime() {
        use makepad_widgets_core::makepad_platform::CxOsOp;

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let key = |code: KeyCode, mods: KeyModifiers| KeyEvent {
            key_code: code,
            is_repeat: false,
            modifiers: mods,
            time: 0.0,
        };
        let plain = KeyModifiers::default();
        let primary = KeyModifiers {
            logo: cfg!(target_os = "macos"),
            control: !cfg!(target_os = "macos"),
            ..Default::default()
        };

        // 1. 3D primitive creation (Box): Tab shows IME so macOS emits Event::TextInput; typing
        //    updates values; Cmd+A selects all; Enter commits exact values and hides IME.
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Primitive(PrimitiveKind::Box)));
        session::with(|s| {
            s.primitive.clear();
            s.sketch = Default::default();
            s.creation_ime_active = false;
        });
        let _ = cx.take_platform_ops();

        assert!(handle_creation_key(&mut cx, &state, &key(KeyCode::Tab, plain)));
        assert!(creation_text_active(), "Tab activates primitive dimension input");
        let ops = cx.take_platform_ops();
        assert!(
            ops.iter().any(|op| matches!(op, CxOsOp::ShowTextIME(..))),
            "Tab must activate OS text IME so typed characters arrive as Event::TextInput: {ops:?}"
        );

        assert!(handle_creation_key(&mut cx, &state, &key(KeyCode::Key4, plain)), "bare digit KeyDown is swallowed");
        assert!(handle_creation_text(&mut cx, &state, "42.5"), "Event::TextInput updates focused Width field");
        assert!(handle_creation_key(&mut cx, &state, &key(KeyCode::Tab, plain)));
        assert!(handle_creation_text(&mut cx, &state, "20"), "Event::TextInput updates Depth field");
        assert!(handle_creation_key(&mut cx, &state, &key(KeyCode::KeyA, primary)), "Cmd/Ctrl+A selects focused field");
        assert!(handle_creation_text(&mut cx, &state, "15"), "typing after Cmd/Ctrl+A replaces Depth field");

        let acts = cx.capture_actions(|cx| {
            assert!(handle_creation_key(cx, &state, &key(KeyCode::ReturnKey, plain)));
        });
        assert!(!creation_text_active(), "Enter exits primitive dimension input");
        let ops = cx.take_platform_ops();
        assert!(
            ops.iter().any(|op| matches!(op, CxOsOp::HideTextIME)),
            "Enter must hide OS text IME once dimension entry ends: {ops:?}"
        );
        let added = acts.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::AddPrimitive { kind, size, .. }) => Some((*kind, *size)),
            _ => None,
        });
        match added {
            Some((PrimitiveKind::Box, Some(PrimitiveSize::Box { width, depth, .. }))) => {
                assert!((width - 42.5).abs() < 1e-6 && (depth - 15.0).abs() < 1e-6, "committed W={width} D={depth}");
            }
            other => panic!("expected Box primitive with exact W=42.5 D=15, got {other:?}"),
        }

        // 2. 2D sketch creation (Rectangle): Tab activates IME, typing updates width, Escape hides IME.
        state.apply_core(&ShellAction::SetTool(Tool::Sketch));
        session::with(|s| {
            s.sketch = Default::default();
            s.sketch.shape = Some(ShapeKind::Rect);
            s.sketch.hover = Some([100.0, 100.0]);
            s.creation_ime_active = false;
        });
        let _ = cx.take_platform_ops();

        assert!(handle_creation_key(&mut cx, &state, &key(KeyCode::Tab, plain)));
        assert!(creation_text_active(), "Tab activates sketch dimension input");
        let ops = cx.take_platform_ops();
        assert!(ops.iter().any(|op| matches!(op, CxOsOp::ShowTextIME(..))), "sketch Tab activates OS text IME");

        assert!(handle_creation_text(&mut cx, &state, "35,5"), "comma decimal updates sketch width");
        let w = session::with(|s| s.sketch.dim_entry.as_ref().unwrap().input.value(0));
        assert!((w - 35.5).abs() < 1e-6, "sketch width parsed 35.5, got {w}");

        assert!(handle_creation_key(&mut cx, &state, &key(KeyCode::Escape, plain)));
        assert!(!creation_text_active(), "Escape cancels sketch dimension input");
        let ops = cx.take_platform_ops();
        assert!(ops.iter().any(|op| matches!(op, CxOsOp::HideTextIME)), "Escape hides OS text IME");
    }

    #[test]
    fn undo_while_drawing_removes_last_anchor_or_vertex() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));

        // 1. Freeform spline / polyline: Undo pops points one by one and clears workplane lock when empty.
        state.apply_core(&ShellAction::SetTool(Tool::Sketch));
        session::with(|s| {
            s.sketch = Default::default();
            s.sketch.points = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
            s.sketch.hover_close = true;
            s.sketch.draw_z = Some(15.0);
        });
        assert!(undo_drawing_step(&mut cx, &state));
        assert_eq!(session::with(|s| s.sketch.points.clone()), vec![[0.0, 0.0], [10.0, 0.0]]);
        assert!(!session::with(|s| s.sketch.hover_close));

        assert!(undo_drawing_step(&mut cx, &state));
        assert_eq!(session::with(|s| s.sketch.points.clone()), vec![[0.0, 0.0]]);

        assert!(undo_drawing_step(&mut cx, &state));
        assert!(session::with(|s| s.sketch.points.is_empty() && s.sketch.draw_z.is_none()));
        assert!(!undo_drawing_step(&mut cx, &state), "once no points remain, undo falls through to model history");

        // 2. Multi-step parametric shape (3-point arc): pops placed anchors one by one.
        session::with(|s| {
            s.sketch = Default::default();
            s.sketch.shape = Some(ShapeKind::Arc);
            s.sketch.shape_points = vec![[0.0, 0.0], [20.0, 0.0]];
            s.sketch.draw_z = Some(5.0);
        });
        assert!(undo_drawing_step(&mut cx, &state));
        assert_eq!(session::with(|s| s.sketch.shape_points.clone()), vec![[0.0, 0.0]]);
        assert!(undo_drawing_step(&mut cx, &state));
        assert!(session::with(|s| s.sketch.shape_points.is_empty() && s.sketch.draw_z.is_none()));
        assert!(!undo_drawing_step(&mut cx, &state));

        // 3. 3D primitive sequential creation: pops placed base points cleanly.
        state.apply_core(&ShellAction::SetTool(Tool::Primitive(PrimitiveKind::Box)));
        session::with(|s| {
            s.primitive.clear();
            s.primitive.base_points = vec![[0.0, 0.0], [30.0, 0.0]];
        });
        assert!(undo_drawing_step(&mut cx, &state));
        assert_eq!(session::with(|s| s.primitive.base_points.clone()), vec![[0.0, 0.0]]);
        assert!(undo_drawing_step(&mut cx, &state));
        assert!(session::with(|s| s.primitive.base_points.is_empty()));
        assert!(!undo_drawing_step(&mut cx, &state));
    }
}
