//! Interactive Object Array tool for 2D sketch splines/shapes and 3D plate objects.
//!
//! Supports three modes:
//! - **Line**: linear array along an arbitrary 2D/3D step vector (`count`, `step_x/y/z`).
//! - **Grid**: 2D / 3D rectangular matrix (`cols × rows × layers`, `step_x`, `step_y`, `step_z`).
//! - **Circular**: radial ring around a draggable pivot (`count`, `radius`, `angle`, 3D `axis`,
//!   and optional per-copy rotation to face the center).
//!
//! All modes render live ghost previews and direct-manipulation canvas drag handles, and commit
//! atomically in one undo step (`PartAction::SketchArray` for 2D, `PartAction::ObjectArray` for 3D).

use crate::api::*;
use crate::tools::dim_input::{DimField, DimInput};
use crate::tools::post_op::{ArrayTargets, GestureHint, PostOpSpec};
use crate::tools::{session, sketch};
use makepad_widgets_core::*;

const HANDLE_REACH: f64 = 16.0;
const MAX_GRID_COPIES: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArrayKind {
    #[default]
    Line,
    Grid,
    Circular,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArrayAxis {
    X,
    Y,
    #[default]
    Z,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ArrayTarget {
    Splines {
        keys: Vec<sketch::Key>,
        plane: Option<SketchPlane>,
        z: f64,
    },
    Objects(Vec<String>),
}

/// Snapshot of all undoable array configuration parameters during an interactive edit flow.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrayParams {
    pub kind: ArrayKind,
    pub count: u32,
    pub line_step: [f64; 3],
    pub cols: u32,
    pub rows: u32,
    pub layers: u32,
    pub step_x: f64,
    pub step_y: f64,
    pub step_z: f64,
    pub circ_count: u32,
    pub circ_radius: f64,
    pub circ_center_3d: [f64; 3],
    pub circ_center_2d: [f64; 2],
    pub circ_angle: f64,
    pub circ_axis: ArrayAxis,
    pub circ_rotate: bool,
    pub full_copy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrayHandleKind {
    LineStep,
    GridStepX,
    GridStepY,
    GridStepZ,
    GridCorner,
    GridCornerX,
    GridCornerY,
    GridCornerZ,
    CircularCenter,
    CircularRadius,
}

#[derive(Clone, Debug)]
pub struct ArrayHandle {
    pub kind: ArrayHandleKind,
    pub at: DVec2,
    pub anchor: DVec2,
    pub label: String,
}

/// Screen-space 3D coordinate gizmo attached to the Grid extension corner handle so movement
/// can optionally be constrained strictly along X, Y, or Z (or moved freely from the center).
#[derive(Clone, Debug)]
pub struct ArrayGizmo {
    pub origin: DVec2,
    pub x_tip: Option<DVec2>,
    pub y_tip: Option<DVec2>,
    pub z_tip: Option<DVec2>,
    pub label_x: String,
    pub label_y: String,
    pub label_z: String,
}

#[derive(Clone, Debug)]
pub struct ArrayDrag {
    pub kind: ArrayHandleKind,
    pub start_pos: DVec2,
    pub start_hit: [f64; 3],
    pub start_axis_t: f64,
    pub start_params: ArrayParams,
}

#[derive(Clone, Debug)]
pub struct ArrayDraft {
    pub active: bool,
    pub kind: ArrayKind,
    pub target: Option<ArrayTarget>,
    /// Reference anchor of the source selection (plate mm for 3D, or sketch plane 3D point for 2D).
    pub anchor_3d: [f64; 3],
    /// Reference anchor in 2D sketch plane coordinates (mm) for 2D spline targets.
    pub anchor_2d: [f64; 2],
    /// Line mode: total instances (>= 2, including the original) and per-step spacing (mm).
    pub count: u32,
    pub line_step: [f64; 3],
    /// Grid mode: columns × rows × layers (>= 1 each, total >= 2) and spacing along local X/Y/Z (mm).
    pub cols: u32,
    pub rows: u32,
    pub layers: u32,
    pub step_x: f64,
    pub step_y: f64,
    pub step_z: f64,
    /// Circular mode: total instances (>= 2), radius (mm), pivot center, sweep angle (deg),
    /// 3D axis, and whether copies rotate as they orbit the center.
    pub circ_count: u32,
    pub circ_radius: f64,
    pub circ_center_3d: [f64; 3],
    pub circ_center_2d: [f64; 2],
    pub circ_angle: f64,
    pub circ_axis: ArrayAxis,
    pub circ_rotate: bool,
    /// 3D copy mode: false = linked clones (share script), true = full independent script copies.
    pub full_copy: bool,
    /// True once the user has manually adjusted step/radius values during this edit flow so
    /// changing the selection keeps their custom spacing intact.
    pub user_edited_steps: bool,
    /// In-flow undo / redo history for option & spacing adjustments while Array is open.
    pub undo: Vec<ArrayParams>,
    pub redo: Vec<ArrayParams>,
    /// Pre-scrub snapshot captured on the first `Changed` event of a `ValueInput` drag.
    pub pending_undo: Option<ArrayParams>,
    pub drag: Option<ArrayDrag>,
    pub hover: Option<ArrayHandleKind>,
}

impl ArrayDraft {
    pub fn params(&self) -> ArrayParams {
        ArrayParams {
            kind: self.kind,
            count: self.count,
            line_step: self.line_step,
            cols: self.cols,
            rows: self.rows,
            layers: self.layers,
            step_x: self.step_x,
            step_y: self.step_y,
            step_z: self.step_z,
            circ_count: self.circ_count,
            circ_radius: self.circ_radius,
            circ_center_3d: self.circ_center_3d,
            circ_center_2d: self.circ_center_2d,
            circ_angle: self.circ_angle,
            circ_axis: self.circ_axis,
            circ_rotate: self.circ_rotate,
            full_copy: self.full_copy,
        }
    }

    pub fn apply_params(&mut self, p: &ArrayParams) {
        self.kind = p.kind;
        self.count = p.count;
        self.line_step = p.line_step;
        self.cols = p.cols;
        self.rows = p.rows;
        self.layers = p.layers;
        self.step_x = p.step_x;
        self.step_y = p.step_y;
        self.step_z = p.step_z;
        self.circ_count = p.circ_count;
        self.circ_radius = p.circ_radius;
        self.circ_center_3d = p.circ_center_3d;
        self.circ_center_2d = p.circ_center_2d;
        self.circ_angle = p.circ_angle;
        self.circ_axis = p.circ_axis;
        self.circ_rotate = p.circ_rotate;
        self.full_copy = p.full_copy;
    }

    fn push_undo(&mut self, before: ArrayParams) {
        if self.params() != before {
            self.undo.push(before);
            self.redo.clear();
        }
    }
}

impl Default for ArrayDraft {
    fn default() -> Self {
        Self {
            active: false,
            kind: ArrayKind::Line,
            target: None,
            anchor_3d: [0.0; 3],
            anchor_2d: [0.0; 2],
            count: 4,
            line_step: [25.0, 0.0, 0.0],
            cols: 3,
            rows: 3,
            layers: 1,
            step_x: 25.0,
            step_y: 25.0,
            step_z: 25.0,
            circ_count: 6,
            circ_radius: 35.0,
            circ_center_3d: [-35.0, 0.0, 0.0],
            circ_center_2d: [-35.0, 0.0],
            circ_angle: 360.0,
            circ_axis: ArrayAxis::Z,
            circ_rotate: true,
            full_copy: false,
            user_edited_steps: false,
            undo: Vec::new(),
            redo: Vec::new(),
            pending_undo: None,
            drag: None,
            hover: None,
        }
    }
}

fn round1(v: f64) -> f64 {
    let r = (v * 10.0).round() / 10.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

fn round3(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

pub fn active() -> bool {
    session::with(|s| s.array.active)
}

pub fn has_target() -> bool {
    session::with(|s| s.array.active && s.array.target.is_some())
}

pub fn target_count(d: &ArrayDraft) -> usize {
    match &d.target {
        Some(ArrayTarget::Splines { keys, .. }) => keys.len(),
        Some(ArrayTarget::Objects(objs)) => objs.len(),
        None => 0,
    }
}

pub fn draft() -> ArrayDraft {
    session::with(|s| s.array.clone())
}

pub fn is_2d(d: &ArrayDraft) -> bool {
    matches!(d.target, Some(ArrayTarget::Splines { .. }))
}

pub fn handle_busy() -> bool {
    session::with(|s| s.array.active && (s.array.drag.is_some() || s.array.hover.is_some()))
}

pub fn can_undo() -> bool {
    session::with(|s| {
        s.array.active
            && (!s.array.undo.is_empty()
                || s.array.pending_undo.as_ref().is_some_and(|p| *p != s.array.params()))
    })
}

pub fn can_redo() -> bool {
    session::with(|s| s.array.active && !s.array.redo.is_empty())
}

/// Undo the most recent in-flow array option or spacing adjustment.
pub fn undo(cx: &mut Cx) -> bool {
    let changed = session::with(|s| {
        if !s.array.active {
            return false;
        }
        s.array.drag = None;
        let current = s.array.params();
        if let Some(before) = s.array.pending_undo.take() {
            if before != current {
                s.array.redo.push(current);
                s.array.apply_params(&before);
                return true;
            }
        }
        if let Some(prev) = s.array.undo.pop() {
            s.array.redo.push(current);
            s.array.apply_params(&prev);
            return true;
        }
        false
    });
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    changed
}

/// Redo the most recently undone in-flow array option or spacing adjustment.
pub fn redo(cx: &mut Cx) -> bool {
    let changed = session::with(|s| {
        if !s.array.active {
            return false;
        }
        s.array.drag = None;
        s.array.pending_undo = None;
        let current = s.array.params();
        if let Some(next) = s.array.redo.pop() {
            s.array.undo.push(current);
            s.array.apply_params(&next);
            return true;
        }
        false
    });
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    changed
}

/// Cancel an in-progress canvas handle drag (restoring pre-drag parameters without adding undo).
pub fn cancel_drag(cx: &mut Cx) -> bool {
    let had = session::with(|s| {
        if let Some(drag) = s.array.drag.take() {
            s.array.apply_params(&drag.start_params);
            true
        } else {
            false
        }
    });
    if had {
        cx.set_cursor(MouseCursor::Default);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    had
}

pub fn edit(cx: &mut Cx, f: impl FnOnce(&mut ArrayDraft)) {
    session::with(|s| f(&mut s.array));
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Apply one discrete undoable edit to the active array draft.
pub fn edit_undoable(cx: &mut Cx, mark_steps: bool, f: impl FnOnce(&mut ArrayDraft)) {
    session::with(|s| {
        let before = s.array.pending_undo.take().unwrap_or_else(|| s.array.params());
        f(&mut s.array);
        if mark_steps {
            s.array.user_edited_steps = true;
        }
        s.array.push_undo(before);
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Live preview update during a `ValueInput` drag/scrub: captures a single pre-scrub snapshot so
/// the whole drag collapses to one undo step on `commit_value_edit`.
pub fn preview_value_edit(cx: &mut Cx, mark_steps: bool, f: impl FnOnce(&mut ArrayDraft)) {
    session::with(|s| {
        if s.array.pending_undo.is_none() {
            s.array.pending_undo = Some(s.array.params());
        }
        f(&mut s.array);
        if mark_steps {
            s.array.user_edited_steps = true;
        }
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Commit a `ValueInput` gesture (drag release, wheel tick, or typed Enter) as one undo step.
pub fn commit_value_edit(cx: &mut Cx, mark_steps: bool, f: impl FnOnce(&mut ArrayDraft)) {
    edit_undoable(cx, mark_steps, f);
}

pub fn set_kind(cx: &mut Cx, kind: ArrayKind) {
    edit_undoable(cx, false, |d| {
        d.kind = kind;
        d.drag = None;
        d.hover = None;
    });
}

fn apply_circ_radius(d: &mut ArrayDraft, r: f64) {
    let r = r.clamp(1.0, 500.0);
    d.circ_radius = round1(r);
    if is_2d(d) {
        let dx = d.circ_center_2d[0] - d.anchor_2d[0];
        let dy = d.circ_center_2d[1] - d.anchor_2d[1];
        let len = dx.hypot(dy);
        let (ux, uy) = if len > 1e-4 { (dx / len, dy / len) } else { (-1.0, 0.0) };
        d.circ_center_2d = [round1(d.anchor_2d[0] + ux * r), round1(d.anchor_2d[1] + uy * r)];
    } else {
        let (u, v) = axis_plane_basis(d.circ_axis);
        let diff = [
            d.circ_center_3d[0] - d.anchor_3d[0],
            d.circ_center_3d[1] - d.anchor_3d[1],
            d.circ_center_3d[2] - d.anchor_3d[2],
        ];
        let du = dot3(diff, u);
        let dv = dot3(diff, v);
        let len = du.hypot(dv);
        let (cu, cv) = if len > 1e-4 { (du / len, dv / len) } else { (-1.0, 0.0) };
        d.circ_center_3d = [
            round1(d.anchor_3d[0] + (u[0] * cu + v[0] * cv) * r),
            round1(d.anchor_3d[1] + (u[1] * cu + v[1] * cv) * r),
            round1(d.anchor_3d[2] + (u[2] * cu + v[2] * cv) * r),
        ];
    }
}

/// Update circular array radius while keeping the original object seated on the ring by shifting
/// the circular pivot along the current `(center - anchor)` radial vector.
pub fn set_circ_radius(cx: &mut Cx, r: f64) {
    commit_value_edit(cx, true, |d| apply_circ_radius(d, r));
}

pub fn preview_circ_radius(cx: &mut Cx, r: f64) {
    preview_value_edit(cx, true, |d| apply_circ_radius(d, r));
}

pub fn set_circ_axis(cx: &mut Cx, axis: ArrayAxis) {
    edit_undoable(cx, false, |d| {
        d.circ_axis = axis;
        let r = d.circ_radius;
        apply_circ_radius(d, r);
    });
}

struct SelectionSeed {
    target: ArrayTarget,
    anchor_3d: [f64; 3],
    anchor_2d: [f64; 2],
    step_x: f64,
    step_y: f64,
    step_z: f64,
    circ_radius: f64,
    circ_center_3d: [f64; 3],
    circ_center_2d: [f64; 2],
}

fn selection_seed(state: &AppState) -> Option<SelectionSeed> {
    // 1. Prefer selected 2D sketch splines if any are selected (across any sketch instances).
    let sel_splines = sketch::selected(state);
    if !sel_splines.is_empty() {
        let first = sel_splines[0];
        let plane = first.plane;
        let z = first.z;
        let mut keys = Vec::new();
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for s in sel_splines {
            let k = sketch::key(s);
            if !keys.contains(&k) {
                keys.push(k);
            }
            for p in &s.points {
                lo[0] = lo[0].min(p[0]);
                lo[1] = lo[1].min(p[1]);
                hi[0] = hi[0].max(p[0]);
                hi[1] = hi[1].max(p[1]);
            }
        }
        if !keys.is_empty() && lo[0].is_finite() {
            let anchor_2d = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
            let anchor_3d = plane_to_3d(plane, anchor_2d, z);
            let w = (hi[0] - lo[0]).abs();
            let h = (hi[1] - lo[1]).abs();
            let step_x = round1((w * 1.4).max(15.0));
            let step_y = round1((h * 1.4).max(15.0));
            let step_z = round1((w.max(h) * 0.5).max(15.0));
            let circ_radius = round1((w.max(h) * 1.5).max(25.0));
            let circ_center_2d = [round1(anchor_2d[0] - circ_radius), round1(anchor_2d[1])];
            let circ_center_3d = plane_to_3d(plane, circ_center_2d, z);
            return Some(SelectionSeed {
                target: ArrayTarget::Splines { keys, plane, z },
                anchor_3d,
                anchor_2d,
                step_x,
                step_y,
                step_z,
                circ_radius,
                circ_center_3d,
                circ_center_2d,
            });
        }
    }

    // 2. Otherwise use all selected 3D plate objects (single object or multiselection at once).
    let mut objects = Vec::new();
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in &state.plate.parts {
        if p.element.is_some_and(|e| state.scene_state.selection.contains(e)) && !p.hidden {
            if !objects.contains(&p.object) {
                objects.push(p.object.clone());
            }
            for k in 0..3 {
                lo[k] = lo[k].min(p.min_mm[k]);
                hi[k] = hi[k].max(p.max_mm[k]);
            }
        }
    }
    if objects.is_empty() || !lo[0].is_finite() {
        return None;
    }
    let anchor_3d = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5];
    let dx = (hi[0] - lo[0]).abs();
    let dy = (hi[1] - lo[1]).abs();
    let dz = (hi[2] - lo[2]).abs();
    let step_x = round1((dx * 1.4).max(20.0));
    let step_y = round1((dy * 1.4).max(20.0));
    let step_z = round1((dz * 1.4).max(20.0));
    let circ_radius = round1((dx.max(dy) * 1.5).max(30.0));
    let circ_center_3d = [round1(anchor_3d[0] - circ_radius), round1(anchor_3d[1]), round1(anchor_3d[2])];
    Some(SelectionSeed {
        target: ArrayTarget::Objects(objects),
        anchor_3d,
        anchor_2d: [anchor_3d[0], anchor_3d[1]],
        step_x,
        step_y,
        step_z,
        circ_radius,
        circ_center_3d,
        circ_center_2d: [circ_center_3d[0], circ_center_3d[1]],
    })
}

fn sync_selection_inner(d: &mut ArrayDraft, seed: Option<SelectionSeed>, force_seed: bool) -> bool {
    let Some(seed) = seed else {
        if d.target.is_some() {
            d.target = None;
            d.drag = None;
            d.hover = None;
            return true;
        }
        return false;
    };
    let same_target = d.target.as_ref() == Some(&seed.target)
        && (d.anchor_3d[0] - seed.anchor_3d[0]).abs() < 1e-4
        && (d.anchor_3d[1] - seed.anchor_3d[1]).abs() < 1e-4
        && (d.anchor_3d[2] - seed.anchor_3d[2]).abs() < 1e-4;
    if same_target && !force_seed {
        return false;
    }
    let old_anchor_3d = d.anchor_3d;
    let old_anchor_2d = d.anchor_2d;
    let had_target = d.target.is_some();
    d.target = Some(seed.target);
    d.anchor_3d = seed.anchor_3d;
    d.anchor_2d = seed.anchor_2d;
    d.drag = None;
    d.hover = None;
    if force_seed || !d.user_edited_steps || !had_target {
        d.line_step = [seed.step_x, 0.0, 0.0];
        d.step_x = seed.step_x;
        d.step_y = seed.step_y;
        d.step_z = seed.step_z;
        d.circ_radius = seed.circ_radius;
        d.circ_center_3d = seed.circ_center_3d;
        d.circ_center_2d = seed.circ_center_2d;
    } else {
        // Keep user's custom spacing & radius; shift circular pivot along with the new anchor.
        for k in 0..3 {
            d.circ_center_3d[k] = round1(d.circ_center_3d[k] + (seed.anchor_3d[k] - old_anchor_3d[k]));
        }
        for k in 0..2 {
            d.circ_center_2d[k] = round1(d.circ_center_2d[k] + (seed.anchor_2d[k] - old_anchor_2d[k]));
        }
    }
    true
}

/// Sync the active Array tool's target live with the current 2D/3D selection.
pub fn sync_selection(cx: &mut Cx, state: &AppState) -> bool {
    if !active() {
        return false;
    }
    let seed = selection_seed(state);
    let changed = session::with(|s| s.array.active && sync_selection_inner(&mut s.array, seed, false));
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    changed
}

/// In-draw live selection sync (no redundant `redraw` call during `draw_walk`).
pub fn sync_selection_in_draw(state: &AppState) -> bool {
    if !active() {
        return false;
    }
    let seed = selection_seed(state);
    session::with(|s| s.array.active && sync_selection_inner(&mut s.array, seed, false))
}

/// Open the Array tool operating live on the current 2D/3D selection (single object, full copy,
/// or multiselection at once). If nothing is selected yet, opens ready for the user to select.
pub fn open_from_selection(cx: &mut Cx, state: &AppState) -> bool {
    if !sketch::editing(state) {
        cx.action(ShellAction::Notice {
            view: NoticeView::Plate,
            text: "Switch to Design view to create object arrays.".into(),
        });
        return false;
    }
    let seed = selection_seed(state);
    session::with(|s| {
        let prev_kind = s.array.kind;
        let prev_full_copy = s.array.full_copy;
        let prev_count = s.array.count.max(2);
        let prev_cols = s.array.cols.max(2);
        let prev_rows = s.array.rows.max(2);
        let prev_layers = s.array.layers.clamp(1, 20);
        let prev_circ = s.array.circ_count.max(3);
        s.array = ArrayDraft {
            active: true,
            kind: prev_kind,
            count: prev_count,
            cols: prev_cols,
            rows: prev_rows,
            layers: prev_layers,
            circ_count: prev_circ,
            full_copy: prev_full_copy,
            ..ArrayDraft::default()
        };
        sync_selection_inner(&mut s.array, seed, true);
    });
    cx.action(ShellAction::SetTool(Tool::Select));
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    true
}

pub fn cancel(cx: &mut Cx) {
    let was = session::with(|s| {
        let w = s.array.active;
        s.array.active = false;
        s.array.target = None;
        s.array.user_edited_steps = false;
        s.array.undo.clear();
        s.array.redo.clear();
        s.array.pending_undo = None;
        s.array.drag = None;
        s.array.hover = None;
        w
    });
    if was {
        cx.set_cursor(MouseCursor::Default);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
}

/// Commit the active array in one undoable batch.
pub fn apply(cx: &mut Cx, state: &AppState) -> bool {
    let d = draft();
    if !d.active {
        return false;
    }
    let Some(target) = d.target.clone() else {
        return false;
    };
    let pane = state.view.active_plate();
    match target {
        ArrayTarget::Splines { keys, plane, z } => {
            let (pivot, copies) = spline_copies(&d);
            if keys.is_empty() || copies.is_empty() {
                cancel(cx);
                return false;
            }
            let mut groups: Vec<(String, Vec<String>)> = Vec::new();
            for (inst, name) in keys {
                if let Some((_, list)) = groups.iter_mut().find(|(i, _)| *i == inst) {
                    list.push(name);
                } else {
                    groups.push((inst, vec![name]));
                }
            }
            let single_group = groups.len() == 1;
            for (instance, splines) in groups {
                if single_group {
                    crate::tools::post_op::stage_gesture(GestureHint::Array {
                        kind: d.kind,
                        params: d.params(),
                        targets: ArrayTargets::Splines {
                            instance: instance.clone(),
                            splines: splines.clone(),
                            plane,
                            z,
                        },
                        pivot: [d.anchor_2d[0], d.anchor_2d[1], z],
                        full_copy: d.full_copy,
                        anchor_mm: d.anchor_3d,
                        pane,
                    });
                }
                cx.action(PartAction::SketchArray { instance, splines, pivot, copies: copies.clone() });
            }
        }
        ArrayTarget::Objects(objects) => {
            let (pivot, copies) = object_copies(&d);
            if objects.is_empty() || copies.is_empty() {
                cancel(cx);
                return false;
            }
            crate::tools::post_op::stage_gesture(GestureHint::Array {
                kind: d.kind,
                params: d.params(),
                targets: ArrayTargets::Objects(objects.clone()),
                pivot: d.anchor_3d,
                full_copy: d.full_copy,
                anchor_mm: d.anchor_3d,
                pane,
            });
            cx.action(PartAction::ObjectArray { objects, pivot, copies, full_copy: d.full_copy });
        }
    }
    cancel(cx);
    true
}

/// Build floating `Tab` dimension fields for an `ArrayParams` configuration (shared by live Array
/// mode and post-commit Array `Tab` adjustment).
pub fn params_fields(params: &ArrayParams, is_2d_target: bool) -> Vec<DimField> {
    match params.kind {
        ArrayKind::Line => {
            let mut fields = vec![
                DimField::count("Count", params.count, 2, 64),
                DimField::mm("ΔX", params.line_step[0], -500.0, 500.0),
                DimField::mm("ΔY", params.line_step[1], -500.0, 500.0),
            ];
            if !is_2d_target || params.line_step[2].abs() > 1e-4 {
                fields.push(DimField::mm("ΔZ", params.line_step[2], -500.0, 500.0));
            }
            fields
        }
        ArrayKind::Grid => {
            let mut fields = vec![
                DimField::count("Cols", params.cols, 1, 20),
                DimField::count("Rows", params.rows, 1, 20),
                DimField::mm("Step X", params.step_x, -500.0, 500.0),
                DimField::mm("Step Y", params.step_y, -500.0, 500.0),
            ];
            if !is_2d_target || params.layers > 1 {
                fields.push(DimField::count("Layers", params.layers, 1, 20));
                fields.push(DimField::mm("Step Z", params.step_z, -500.0, 500.0));
            }
            fields
        }
        ArrayKind::Circular => vec![
            DimField::count("Count", params.circ_count, 2, 64),
            DimField::mm("Radius", params.circ_radius, 1.0, 500.0),
            DimField::deg("Angle", params.circ_angle, -360.0, 360.0),
        ],
    }
}

/// Apply edited field values back into `ArrayParams`, keeping circular pivot consistent with radius.
pub fn apply_field_values(
    params: &mut ArrayParams,
    is_2d_target: bool,
    anchor_2d: [f64; 2],
    anchor_3d: [f64; 3],
    values: &[f64],
) {
    match params.kind {
        ArrayKind::Line => {
            if let Some(&v) = values.first() {
                params.count = (v.round() as i64).clamp(2, 64) as u32;
            }
            if let Some(&v) = values.get(1) {
                params.line_step[0] = round1(v.clamp(-500.0, 500.0));
            }
            if let Some(&v) = values.get(2) {
                params.line_step[1] = round1(v.clamp(-500.0, 500.0));
            }
            if let Some(&v) = values.get(3) {
                params.line_step[2] = round1(v.clamp(-500.0, 500.0));
            }
        }
        ArrayKind::Grid => {
            if let Some(&v) = values.first() {
                params.cols = (v.round() as i64).clamp(1, 20) as u32;
            }
            if let Some(&v) = values.get(1) {
                params.rows = (v.round() as i64).clamp(1, 20) as u32;
            }
            if let Some(&v) = values.get(2) {
                params.step_x = round1(v.clamp(-500.0, 500.0));
            }
            if let Some(&v) = values.get(3) {
                params.step_y = round1(v.clamp(-500.0, 500.0));
            }
            if let Some(&v) = values.get(4) {
                params.layers = (v.round() as i64).clamp(1, 20) as u32;
            }
            if let Some(&v) = values.get(5) {
                params.step_z = round1(v.clamp(-500.0, 500.0));
            }
            if params.cols * params.rows * params.layers < 2 {
                params.cols = params.cols.max(2);
            }
        }
        ArrayKind::Circular => {
            if let Some(&v) = values.first() {
                params.circ_count = (v.round() as i64).clamp(2, 64) as u32;
            }
            if let Some(&v) = values.get(1) {
                let mut tmp = ArrayDraft {
                    anchor_2d,
                    anchor_3d,
                    target: if is_2d_target {
                        Some(ArrayTarget::Splines { keys: Vec::new(), plane: None, z: 0.0 })
                    } else {
                        Some(ArrayTarget::Objects(Vec::new()))
                    },
                    ..ArrayDraft::default()
                };
                tmp.apply_params(params);
                apply_circ_radius(&mut tmp, v);
                *params = tmp.params();
            }
            if let Some(&v) = values.get(2) {
                params.circ_angle = round1(v.clamp(-360.0, 360.0));
            }
        }
    }
}

/// Recompute `(pivot_2d, copies)` from saved `ArrayParams` and source `anchor_2d`.
pub fn copies_for_params_2d(params: &ArrayParams, anchor_2d: [f64; 2]) -> ([f64; 2], Vec<([f64; 2], f64, f64)>) {
    let mut d = ArrayDraft { anchor_2d, ..ArrayDraft::default() };
    d.apply_params(params);
    spline_copies(&d)
}

/// Recompute `(pivot_3d, copies)` from saved `ArrayParams` and source `anchor_3d`.
pub fn copies_for_params_3d(params: &ArrayParams, anchor_3d: [f64; 3]) -> ([f64; 3], Vec<([f64; 3], [f64; 3])>) {
    let mut d = ArrayDraft { anchor_3d, ..ArrayDraft::default() };
    d.apply_params(params);
    object_copies(&d)
}

/// Build a floating `PostOpSpec` for pressing `Tab` while the interactive Array tool is active.
pub fn active_post_op_spec(pane: PaneId) -> Option<(PostOpSpec, ArrayParams)> {
    let d = draft();
    if !d.active || d.target.is_none() {
        return None;
    }
    let params = d.params();
    let title = match d.kind {
        ArrayKind::Line => "Line Array",
        ArrayKind::Grid => "Grid Array",
        ArrayKind::Circular => "Circular Array",
    };
    let fields = params_fields(&params, is_2d(&d));
    Some((
        PostOpSpec {
            title: title.to_string(),
            anchor_mm: d.anchor_3d,
            input: DimInput::new(fields),
            pane,
        },
        params,
    ))
}

/// Live preview update of active Array mode from `Tab` floating numeric fields.
pub fn preview_post_op(cx: &mut Cx, values: &[f64]) {
    preview_value_edit(cx, true, |d| {
        let is_2d_target = is_2d(d);
        let (a2, a3) = (d.anchor_2d, d.anchor_3d);
        let mut p = d.params();
        apply_field_values(&mut p, is_2d_target, a2, a3, values);
        d.apply_params(&p);
    });
}

/// Commit edited `Tab` floating numeric fields to active Array mode as one in-flow undo step.
pub fn commit_post_op(cx: &mut Cx, values: &[f64]) {
    commit_value_edit(cx, true, |d| {
        let is_2d_target = is_2d(d);
        let (a2, a3) = (d.anchor_2d, d.anchor_3d);
        let mut p = d.params();
        apply_field_values(&mut p, is_2d_target, a2, a3, values);
        d.apply_params(&p);
    });
}

/// Restore pre-Tab Array parameters if the user cancels floating `Tab` input during Array mode.
pub fn cancel_post_op(cx: &mut Cx, saved: &ArrayParams) {
    session::with(|s| {
        s.array.pending_undo = None;
        s.array.apply_params(saved);
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Compute `(pivot_2d, copies)` where each copy is `(delta_uv, delta_z, rot_deg)` for 2D splines.
pub fn spline_copies(d: &ArrayDraft) -> ([f64; 2], Vec<([f64; 2], f64, f64)>) {
    match d.kind {
        ArrayKind::Line => {
            let n = d.count.clamp(2, 64);
            let mut out = Vec::with_capacity((n - 1) as usize);
            for i in 1..n {
                let k = i as f64;
                out.push(([round3(d.line_step[0] * k), round3(d.line_step[1] * k)], round3(d.line_step[2] * k), 0.0));
            }
            (d.anchor_2d, out)
        }
        ArrayKind::Grid => {
            let cols = d.cols.clamp(1, 20);
            let rows = d.rows.clamp(1, 20);
            let layers = d.layers.clamp(1, 20);
            let total = (cols as usize) * (rows as usize) * (layers as usize);
            let mut out = Vec::with_capacity(total.saturating_sub(1).min(MAX_GRID_COPIES));
            'grid2d: for l in 0..layers {
                let dz = round3(d.step_z * l as f64);
                for r in 0..rows {
                    let dy = round3(d.step_y * r as f64);
                    for c in 0..cols {
                        if c == 0 && r == 0 && l == 0 {
                            continue;
                        }
                        if out.len() >= MAX_GRID_COPIES {
                            break 'grid2d;
                        }
                        out.push(([round3(d.step_x * c as f64), dy], dz, 0.0));
                    }
                }
            }
            (d.anchor_2d, out)
        }
        ArrayKind::Circular => {
            let n = d.circ_count.clamp(2, 64);
            let pivot = d.circ_center_2d;
            let full = (d.circ_angle.abs() - 360.0).abs() < 1e-3;
            let step = if full {
                d.circ_angle / n as f64
            } else {
                d.circ_angle / (n - 1).max(1) as f64
            };
            let rel = [d.anchor_2d[0] - pivot[0], d.anchor_2d[1] - pivot[1]];
            let mut out = Vec::with_capacity((n - 1) as usize);
            for i in 1..n {
                let ang = step * i as f64;
                if d.circ_rotate {
                    out.push(([0.0, 0.0], 0.0, round3(ang)));
                } else {
                    let (sn, cs) = ang.to_radians().sin_cos();
                    let rx = rel[0] * cs - rel[1] * sn;
                    let ry = rel[0] * sn + rel[1] * cs;
                    out.push(([round3(rx - rel[0]), round3(ry - rel[1])], 0.0, 0.0));
                }
            }
            (pivot, out)
        }
    }
}

/// Compute `(pivot_3d, copies)` where each copy is `(delta_mm, rot_deg_xyz)` for 3D objects.
pub fn object_copies(d: &ArrayDraft) -> ([f64; 3], Vec<([f64; 3], [f64; 3])>) {
    match d.kind {
        ArrayKind::Line => {
            let n = d.count.clamp(2, 64);
            let mut out = Vec::with_capacity((n - 1) as usize);
            for i in 1..n {
                let k = i as f64;
                out.push(([round3(d.line_step[0] * k), round3(d.line_step[1] * k), round3(d.line_step[2] * k)], [0.0; 3]));
            }
            (d.anchor_3d, out)
        }
        ArrayKind::Grid => {
            let cols = d.cols.clamp(1, 20);
            let rows = d.rows.clamp(1, 20);
            let layers = d.layers.clamp(1, 20);
            let total = (cols as usize) * (rows as usize) * (layers as usize);
            let mut out = Vec::with_capacity(total.saturating_sub(1).min(MAX_GRID_COPIES));
            'grid3d: for l in 0..layers {
                let dz = round3(d.step_z * l as f64);
                for r in 0..rows {
                    let dy = round3(d.step_y * r as f64);
                    for c in 0..cols {
                        if c == 0 && r == 0 && l == 0 {
                            continue;
                        }
                        if out.len() >= MAX_GRID_COPIES {
                            break 'grid3d;
                        }
                        out.push(([round3(d.step_x * c as f64), dy, dz], [0.0; 3]));
                    }
                }
            }
            (d.anchor_3d, out)
        }
        ArrayKind::Circular => {
            let n = d.circ_count.clamp(2, 64);
            let pivot = d.circ_center_3d;
            let full = (d.circ_angle.abs() - 360.0).abs() < 1e-3;
            let step = if full {
                d.circ_angle / n as f64
            } else {
                d.circ_angle / (n - 1).max(1) as f64
            };
            let rel = [d.anchor_3d[0] - pivot[0], d.anchor_3d[1] - pivot[1], d.anchor_3d[2] - pivot[2]];
            let mut out = Vec::with_capacity((n - 1) as usize);
            for i in 1..n {
                let ang = step * i as f64;
                let rot_deg = match d.circ_axis {
                    ArrayAxis::X => [round3(ang), 0.0, 0.0],
                    ArrayAxis::Y => [0.0, round3(ang), 0.0],
                    ArrayAxis::Z => [0.0, 0.0, round3(ang)],
                };
                if d.circ_rotate {
                    out.push(([0.0; 3], rot_deg));
                } else {
                    let r = crate::model::state::turn_matrix(rot_deg);
                    let rot_rel = [
                        r[0][0] * rel[0] + r[0][1] * rel[1] + r[0][2] * rel[2],
                        r[1][0] * rel[0] + r[1][1] * rel[1] + r[1][2] * rel[2],
                        r[2][0] * rel[0] + r[2][1] * rel[1] + r[2][2] * rel[2],
                    ];
                    out.push(([round3(rot_rel[0] - rel[0]), round3(rot_rel[1] - rel[1]), round3(rot_rel[2] - rel[2])], [0.0; 3]));
                }
            }
            (pivot, out)
        }
    }
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn axis_plane_basis(axis: ArrayAxis) -> ([f64; 3], [f64; 3]) {
    match axis {
        ArrayAxis::X => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ArrayAxis::Y => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ArrayAxis::Z => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    }
}

fn plane_to_3d(plane: Option<SketchPlane>, uv: [f64; 2], z: f64) -> [f64; 3] {
    match plane {
        Some(pl) => pl.to_plate(uv, z),
        None => [uv[0], uv[1], z],
    }
}

fn project_3d(state: &AppState, rect: Rect, pane: PaneId, p: [f64; 3]) -> Option<DVec2> {
    ViewProjector::new(*state.view.camera(pane), rect).project(vec3((p[0] / 1000.0) as f32, (p[1] / 1000.0) as f32, (p[2] / 1000.0) as f32))
}

fn ray_hit_plane(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, origin: [f64; 3], normal: [f64; 3]) -> Option<[f64; 3]> {
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(pos);
    let ro = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
    let rd = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
    let denom = dot3(rd, normal);
    if denom.abs() < 1e-6 {
        return None;
    }
    let t = dot3([origin[0] - ro[0], origin[1] - ro[1], origin[2] - ro[2]], normal) / denom;
    if !t.is_finite() || t < 0.0 {
        return None;
    }
    Some([ro[0] + rd[0] * t, ro[1] + rd[1] * t, ro[2] + rd[2] * t])
}

/// 3D ghost polylines for all arrayed 2D spline copies (plate mm, plus closed flag).
pub fn preview_2d_curves(state: &AppState, d: &ArrayDraft) -> Vec<(Vec<[f64; 3]>, bool)> {
    let Some(ArrayTarget::Splines { keys, .. }) = &d.target else {
        return Vec::new();
    };
    let (pivot, copies) = spline_copies(d);
    let mut out = Vec::new();
    for k in keys {
        let Some(s) = state.plate.sketches.iter().find(|sp| sp.instance == k.0 && sp.name == k.1) else {
            continue;
        };
        let curve = sketch::curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, 8);
        if curve.len() < 2 {
            continue;
        }
        for &(delta_uv, delta_z, rot_deg) in &copies {
            let (sn, cs) = rot_deg.to_radians().sin_cos();
            let pts3: Vec<[f64; 3]> = curve
                .iter()
                .map(|p| {
                    let dx = p[0] - pivot[0];
                    let dy = p[1] - pivot[1];
                    let q = [pivot[0] + dx * cs - dy * sn + delta_uv[0], pivot[1] + dx * sn + dy * cs + delta_uv[1]];
                    plane_to_3d(s.plane, q, s.z + delta_z)
                })
                .collect();
            out.push((pts3, s.closed));
        }
    }
    out
}

/// 3D ghost bounding boxes `(8_corners, center)` for all arrayed 3D object copies (plate mm).
pub fn preview_3d_boxes(state: &AppState, d: &ArrayDraft) -> Vec<([[f64; 3]; 8], [f64; 3])> {
    let Some(ArrayTarget::Objects(objects)) = &d.target else {
        return Vec::new();
    };
    let (pivot, copies) = object_copies(d);
    let mut out = Vec::new();
    for obj in objects {
        let Some(part) = state.plate.parts.iter().find(|p| &p.object == obj) else {
            continue;
        };
        let lo = part.min_mm;
        let hi = part.max_mm;
        let base_corners = [
            [lo[0], lo[1], lo[2]],
            [hi[0], lo[1], lo[2]],
            [hi[0], hi[1], lo[2]],
            [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]],
            [hi[0], lo[1], hi[2]],
            [hi[0], hi[1], hi[2]],
            [lo[0], hi[1], hi[2]],
        ];
        let base_center = part.center();
        for &(delta_mm, rot_deg) in &copies {
            let r = crate::model::state::turn_matrix(rot_deg);
            let xform = |p: [f64; 3]| -> [f64; 3] {
                let rel = [p[0] - pivot[0], p[1] - pivot[1], p[2] - pivot[2]];
                [
                    pivot[0] + r[0][0] * rel[0] + r[0][1] * rel[1] + r[0][2] * rel[2] + delta_mm[0],
                    pivot[1] + r[1][0] * rel[0] + r[1][1] * rel[1] + r[1][2] * rel[2] + delta_mm[1],
                    pivot[2] + r[2][0] * rel[0] + r[2][1] * rel[1] + r[2][2] * rel[2] + delta_mm[2],
                ]
            };
            out.push((base_corners.map(xform), xform(base_center)));
        }
    }
    out
}

/// Guide curve (line rail, grid boundary, or circular ring) in plate mm for overlay rendering.
pub fn preview_guide_path(d: &ArrayDraft) -> Vec<[f64; 3]> {
    let Some(target) = &d.target else { return Vec::new() };
    let to_3d = |uv: [f64; 2], dz: f64| match target {
        ArrayTarget::Splines { plane, z, .. } => plane_to_3d(*plane, uv, z + dz),
        ArrayTarget::Objects(_) => [uv[0], uv[1], d.anchor_3d[2] + dz],
    };
    match d.kind {
        ArrayKind::Line => {
            let n = d.count.clamp(2, 64) as f64 - 1.0;
            if is_2d(d) {
                vec![
                    to_3d(d.anchor_2d, 0.0),
                    to_3d([d.anchor_2d[0] + d.line_step[0] * n, d.anchor_2d[1] + d.line_step[1] * n], d.line_step[2] * n),
                ]
            } else {
                vec![
                    d.anchor_3d,
                    [
                        d.anchor_3d[0] + d.line_step[0] * n,
                        d.anchor_3d[1] + d.line_step[1] * n,
                        d.anchor_3d[2] + d.line_step[2] * n,
                    ],
                ]
            }
        }
        ArrayKind::Grid => {
            let cx = d.step_x * d.cols.saturating_sub(1) as f64;
            let ry = d.step_y * d.rows.saturating_sub(1) as f64;
            let a = d.anchor_2d;
            vec![
                to_3d(a, 0.0),
                to_3d([a[0] + cx, a[1]], 0.0),
                to_3d([a[0] + cx, a[1] + ry], 0.0),
                to_3d([a[0], a[1] + ry], 0.0),
                to_3d(a, 0.0),
            ]
        }
        ArrayKind::Circular => {
            let steps = 48usize;
            if let ArrayTarget::Splines { plane, z, .. } = target {
                let piv = d.circ_center_2d;
                let rel = [d.anchor_2d[0] - piv[0], d.anchor_2d[1] - piv[1]];
                (0..=steps)
                    .map(|i| {
                        let a = (d.circ_angle * i as f64 / steps as f64).to_radians();
                        let (sn, cs) = a.sin_cos();
                        plane_to_3d(*plane, [piv[0] + rel[0] * cs - rel[1] * sn, piv[1] + rel[0] * sn + rel[1] * cs], *z)
                    })
                    .collect()
            } else {
                let piv = d.circ_center_3d;
                let rel = [d.anchor_3d[0] - piv[0], d.anchor_3d[1] - piv[1], d.anchor_3d[2] - piv[2]];
                (0..=steps)
                    .map(|i| {
                        let ang = d.circ_angle * i as f64 / steps as f64;
                        let rot_deg = match d.circ_axis {
                            ArrayAxis::X => [ang, 0.0, 0.0],
                            ArrayAxis::Y => [0.0, ang, 0.0],
                            ArrayAxis::Z => [0.0, 0.0, ang],
                        };
                        let r = crate::model::state::turn_matrix(rot_deg);
                        [
                            piv[0] + r[0][0] * rel[0] + r[0][1] * rel[1] + r[0][2] * rel[2],
                            piv[1] + r[1][0] * rel[0] + r[1][1] * rel[1] + r[1][2] * rel[2],
                            piv[2] + r[2][0] * rel[0] + r[2][1] * rel[1] + r[2][2] * rel[2],
                        ]
                    })
                    .collect()
            }
        }
    }
}

/// Extra 3D guide segments (top face & vertical corner struts) for a 3D stacked Grid (`layers > 1`).
pub fn preview_guide_extra_segments(d: &ArrayDraft) -> Vec<([f64; 3], [f64; 3])> {
    if d.kind != ArrayKind::Grid || d.layers <= 1 {
        return Vec::new();
    }
    let Some(target) = &d.target else { return Vec::new() };
    let to_3d = |uv: [f64; 2], dz: f64| match target {
        ArrayTarget::Splines { plane, z, .. } => plane_to_3d(*plane, uv, z + dz),
        ArrayTarget::Objects(_) => [uv[0], uv[1], d.anchor_3d[2] + dz],
    };
    let cx = d.step_x * d.cols.saturating_sub(1) as f64;
    let ry = d.step_y * d.rows.saturating_sub(1) as f64;
    let lz = d.step_z * d.layers.saturating_sub(1) as f64;
    let a = d.anchor_2d;
    let b0 = to_3d(a, 0.0);
    let b1 = to_3d([a[0] + cx, a[1]], 0.0);
    let b2 = to_3d([a[0] + cx, a[1] + ry], 0.0);
    let b3 = to_3d([a[0], a[1] + ry], 0.0);
    let t0 = to_3d(a, lz);
    let t1 = to_3d([a[0] + cx, a[1]], lz);
    let t2 = to_3d([a[0] + cx, a[1] + ry], lz);
    let t3 = to_3d([a[0], a[1] + ry], lz);
    let mut segs = vec![(b0, t0)];
    if d.cols > 1 {
        segs.push((b1, t1));
        segs.push((t0, t1));
    }
    if d.rows > 1 {
        segs.push((b3, t3));
        segs.push((t0, t3));
    }
    if d.cols > 1 && d.rows > 1 {
        segs.push((b2, t2));
        segs.push((t1, t2));
        segs.push((t2, t3));
    }
    segs
}

pub fn pivot_3d(d: &ArrayDraft) -> Option<[f64; 3]> {
    if d.kind != ArrayKind::Circular {
        return None;
    }
    match &d.target {
        Some(ArrayTarget::Splines { plane, z, .. }) => Some(plane_to_3d(*plane, d.circ_center_2d, *z)),
        Some(ArrayTarget::Objects(_)) => Some(d.circ_center_3d),
        None => None,
    }
}

fn grid_axes(d: &ArrayDraft) -> ([f64; 3], [f64; 3], [f64; 3]) {
    match &d.target {
        Some(ArrayTarget::Splines { plane: Some(pl), .. }) => (pl.u, pl.v, pl.normal),
        _ => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    }
}

fn grid_corner_3d(d: &ArrayDraft) -> Option<[f64; 3]> {
    if d.kind != ArrayKind::Grid {
        return None;
    }
    let target = d.target.as_ref()?;
    let to_3d = |uv: [f64; 2], dz: f64| match target {
        ArrayTarget::Splines { plane, z, .. } => plane_to_3d(*plane, uv, z + dz),
        ArrayTarget::Objects(_) => [uv[0], uv[1], d.anchor_3d[2] + dz],
    };
    let cx = d.step_x * d.cols.saturating_sub(1) as f64;
    let ry = d.step_y * d.rows.saturating_sub(1) as f64;
    let lz = d.step_z * d.layers.saturating_sub(1) as f64;
    let a = d.anchor_2d;
    Some(to_3d([a[0] + cx, a[1] + ry], lz))
}

/// Closest signed distance along unit 3D axis `(origin + t * axis)` to the camera ray through `pos`.
fn ray_axis_t(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, origin: [f64; 3], axis: [f64; 3]) -> Option<f64> {
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(pos);
    let ro = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
    let rd_raw = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
    let rd_len = (rd_raw[0] * rd_raw[0] + rd_raw[1] * rd_raw[1] + rd_raw[2] * rd_raw[2]).sqrt();
    if rd_len < 1e-9 {
        return None;
    }
    let rd = [rd_raw[0] / rd_len, rd_raw[1] / rd_len, rd_raw[2] / rd_len];
    let w = [ro[0] - origin[0], ro[1] - origin[1], ro[2] - origin[2]];
    let b = dot3(rd, axis);
    let denom = 1.0 - b * b;
    if denom < 1e-6 {
        return None;
    }
    let t = (dot3(w, axis) - b * dot3(w, rd)) / denom;
    t.is_finite().then_some(t)
}

fn seg_dist(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    if len2 < 1e-6 {
        return (p - a).length();
    }
    let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0);
    (p - dvec2(a.x + ab.x * t, a.y + ab.y * t)).length()
}

/// Screen-space coordinate gizmo (X red, Y green, Z blue arrows) on the Grid extension handle.
pub fn grid_gizmo(state: &AppState, rect: Rect, pane: PaneId, d: &ArrayDraft) -> Option<ArrayGizmo> {
    if !d.active || d.kind != ArrayKind::Grid {
        return None;
    }
    let corner = grid_corner_3d(d)?;
    let proj = ViewProjector::new(*state.view.camera(pane), rect);
    let corner_w = vec3((corner[0] / 1000.0) as f32, (corner[1] / 1000.0) as f32, (corner[2] / 1000.0) as f32);
    let origin = proj.project(corner_w)?;
    let ppm = proj.points_per_meter_at(corner_w);
    if ppm <= 0.0 {
        return None;
    }
    let len_mm = 58.0 / ppm * 1000.0;
    let (ax, ay, az) = grid_axes(d);
    let tip = |axis: [f64; 3]| {
        proj.project(vec3(
            ((corner[0] + axis[0] * len_mm) / 1000.0) as f32,
            ((corner[1] + axis[1] * len_mm) / 1000.0) as f32,
            ((corner[2] + axis[2] * len_mm) / 1000.0) as f32,
        ))
    };
    let show_z = d.layers > 1 || !is_2d(d);
    Some(ArrayGizmo {
        origin,
        x_tip: tip(ax),
        y_tip: tip(ay),
        z_tip: show_z.then(|| tip(az)).flatten(),
        label_x: format!("X {:.1} mm", d.step_x),
        label_y: format!("Y {:.1} mm", d.step_y),
        label_z: if d.layers > 1 {
            format!("Z {:.1} mm ({}×)", d.step_z, d.layers)
        } else {
            format!("+Z {:.1} mm", d.step_z)
        },
    })
}

/// Interactive on-canvas drag handles for the active Array mode.
pub fn handles(state: &AppState, rect: Rect, pane: PaneId, d: &ArrayDraft) -> Vec<ArrayHandle> {
    if !d.active {
        return Vec::new();
    }
    let Some(target) = &d.target else { return Vec::new() };
    let to_3d = |uv: [f64; 2], dz: f64| match target {
        ArrayTarget::Splines { plane, z, .. } => plane_to_3d(*plane, uv, z + dz),
        ArrayTarget::Objects(_) => [uv[0], uv[1], d.anchor_3d[2] + dz],
    };
    let anchor_sc = match project_3d(state, rect, pane, d.anchor_3d) {
        Some(p) => p,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    match d.kind {
        ArrayKind::Line => {
            let n = (d.count.clamp(2, 64) - 1) as f64;
            let tip3 = if is_2d(d) {
                to_3d([d.anchor_2d[0] + d.line_step[0] * n, d.anchor_2d[1] + d.line_step[1] * n], d.line_step[2] * n)
            } else {
                [
                    d.anchor_3d[0] + d.line_step[0] * n,
                    d.anchor_3d[1] + d.line_step[1] * n,
                    d.anchor_3d[2] + d.line_step[2] * n,
                ]
            };
            if let Some(at) = project_3d(state, rect, pane, tip3) {
                let step_len = (d.line_step[0].powi(2) + d.line_step[1].powi(2) + d.line_step[2].powi(2)).sqrt();
                out.push(ArrayHandle {
                    kind: ArrayHandleKind::LineStep,
                    at,
                    anchor: anchor_sc,
                    label: format!("{}× · {:.1} mm", d.count, step_len),
                });
            }
        }
        ArrayKind::Grid => {
            let cx = d.step_x * d.cols.saturating_sub(1).max(1) as f64;
            let ry = d.step_y * d.rows.saturating_sub(1).max(1) as f64;
            let lz = if d.layers > 1 {
                d.step_z * (d.layers - 1) as f64
            } else if d.step_z.abs() >= 1.0 {
                d.step_z
            } else {
                20.0
            };
            let a = d.anchor_2d;
            if let Some(at) = project_3d(state, rect, pane, to_3d([a[0] + cx, a[1]], 0.0)) {
                out.push(ArrayHandle {
                    kind: ArrayHandleKind::GridStepX,
                    at,
                    anchor: anchor_sc,
                    label: format!("X {:.1} mm", d.step_x),
                });
            }
            if let Some(at) = project_3d(state, rect, pane, to_3d([a[0], a[1] + ry], 0.0)) {
                out.push(ArrayHandle {
                    kind: ArrayHandleKind::GridStepY,
                    at,
                    anchor: anchor_sc,
                    label: format!("Y {:.1} mm", d.step_y),
                });
            }
            if d.layers > 1 || !is_2d(d) {
                if let Some(at) = project_3d(state, rect, pane, to_3d(a, lz)) {
                    out.push(ArrayHandle {
                        kind: ArrayHandleKind::GridStepZ,
                        at,
                        anchor: anchor_sc,
                        label: if d.layers > 1 {
                            format!("Z {:.1} mm ({}×)", d.step_z, d.layers)
                        } else {
                            format!("+Z {:.1} mm", d.step_z)
                        },
                    });
                }
            }
            if let Some(corner) = grid_corner_3d(d) {
                if let Some(at) = project_3d(state, rect, pane, corner) {
                    out.push(ArrayHandle {
                        kind: ArrayHandleKind::GridCorner,
                        at,
                        anchor: anchor_sc,
                        label: if d.layers > 1 {
                            format!("{}×{}×{}", d.cols, d.rows, d.layers)
                        } else {
                            format!("{}×{}", d.cols, d.rows)
                        },
                    });
                }
            }
        }
        ArrayKind::Circular => {
            if let Some(piv) = pivot_3d(d) {
                if let Some(piv_sc) = project_3d(state, rect, pane, piv) {
                    out.push(ArrayHandle {
                        kind: ArrayHandleKind::CircularCenter,
                        at: piv_sc,
                        anchor: anchor_sc,
                        label: format!("Pivot · R {:.1} mm", d.circ_radius),
                    });
                    // Opposite point across the pivot for easy radius drag without colliding with the original object.
                    let opp = [2.0 * piv[0] - d.anchor_3d[0], 2.0 * piv[1] - d.anchor_3d[1], 2.0 * piv[2] - d.anchor_3d[2]];
                    if let Some(rad_sc) = project_3d(state, rect, pane, opp) {
                        out.push(ArrayHandle {
                            kind: ArrayHandleKind::CircularRadius,
                            at: rad_sc,
                            anchor: piv_sc,
                            label: format!("R {:.1} mm", d.circ_radius),
                        });
                    }
                }
            }
        }
    }
    out
}

fn hit_handle(state: &AppState, rect: Rect, pane: PaneId, d: &ArrayDraft, pos: DVec2) -> Option<ArrayHandleKind> {
    if !d.active {
        return None;
    }
    if let Some(g) = grid_gizmo(state, rect, pane, d) {
        if (pos - g.origin).length() <= 11.0 {
            return Some(ArrayHandleKind::GridCorner);
        }
        let mut best: Option<(f64, ArrayHandleKind)> = None;
        for (tip, kind) in [
            (g.x_tip, ArrayHandleKind::GridCornerX),
            (g.y_tip, ArrayHandleKind::GridCornerY),
            (g.z_tip, ArrayHandleKind::GridCornerZ),
        ] {
            if let Some(t) = tip {
                let d_seg = seg_dist(pos, g.origin, t);
                let d_tip = (pos - t).length();
                if d_seg <= 8.5 || d_tip <= 12.0 {
                    let score = d_seg.min(d_tip);
                    if best.is_none_or(|(b, _)| score < b) {
                        best = Some((score, kind));
                    }
                }
            }
        }
        if let Some((_, kind)) = best {
            return Some(kind);
        }
    }
    handles(state, rect, pane, d)
        .into_iter()
        .find(|h| (h.at - pos).length() <= HANDLE_REACH)
        .map(|h| h.kind)
}

pub fn handle_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2) -> bool {
    let d = draft();
    if !d.active {
        return false;
    }
    d.drag.is_some() || hit_handle(state, rect, pane, &d, pos).is_some()
}

pub fn owns_input(state: &AppState, input: &ViewportInput, pane: PaneId) -> bool {
    let d = draft();
    if !d.active {
        return false;
    }
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
            d.drag.is_some() || hit_handle(state, input.rect, pane, &d, pos).is_some()
        }
        ViewportInputKind::KeyDown { key: KeyCode::Escape | KeyCode::ReturnKey, .. } => true,
        _ => d.drag.is_some(),
    }
}

fn drag_plane(d: &ArrayDraft) -> ([f64; 3], [f64; 3]) {
    match &d.target {
        Some(ArrayTarget::Splines { plane: Some(pl), z, .. }) => (pl.to_plate(d.anchor_2d, *z), pl.normal),
        Some(ArrayTarget::Splines { plane: None, z, .. }) => ([d.anchor_2d[0], d.anchor_2d[1], *z], [0.0, 0.0, 1.0]),
        Some(ArrayTarget::Objects(_)) => {
            if d.kind == ArrayKind::Circular {
                let n = match d.circ_axis {
                    ArrayAxis::X => [1.0, 0.0, 0.0],
                    ArrayAxis::Y => [0.0, 1.0, 0.0],
                    ArrayAxis::Z => [0.0, 0.0, 1.0],
                };
                (d.anchor_3d, n)
            } else {
                (d.anchor_3d, [0.0, 0.0, 1.0])
            }
        }
        None => ([0.0; 3], [0.0, 0.0, 1.0]),
    }
}

fn drag_axis_z(d: &ArrayDraft) -> [f64; 3] {
    match &d.target {
        Some(ArrayTarget::Splines { plane: Some(pl), .. }) => pl.normal,
        _ => [0.0, 0.0, 1.0],
    }
}

fn axis_for_handle(d: &ArrayDraft, kind: ArrayHandleKind) -> Option<([f64; 3], [f64; 3])> {
    let (ax, ay, az) = grid_axes(d);
    let corner = grid_corner_3d(d).unwrap_or(d.anchor_3d);
    match kind {
        ArrayHandleKind::GridCornerX => Some((corner, ax)),
        ArrayHandleKind::GridCornerY => Some((corner, ay)),
        ArrayHandleKind::GridCornerZ => Some((corner, az)),
        ArrayHandleKind::GridStepZ => Some((d.anchor_3d, az)),
        _ => None,
    }
}

fn drag_plane_for(d: &ArrayDraft, kind: ArrayHandleKind, state: &AppState, rect: Rect, pane: PaneId) -> ([f64; 3], [f64; 3]) {
    let (mut pl_orig, pl_norm) = drag_plane(d);
    if matches!(kind, ArrayHandleKind::GridCorner | ArrayHandleKind::GridCornerX | ArrayHandleKind::GridCornerY | ArrayHandleKind::GridCornerZ) {
        if let Some(c) = grid_corner_3d(d) {
            pl_orig = c;
        }
    }
    if !matches!(kind, ArrayHandleKind::GridStepZ | ArrayHandleKind::GridCornerZ) {
        return (pl_orig, pl_norm);
    }
    let axis = drag_axis_z(d);
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(rect.pos + rect.size * 0.5);
    let fwd = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
    let proj = dot3(fwd, axis);
    let perp = [fwd[0] - axis[0] * proj, fwd[1] - axis[1] * proj, fwd[2] - axis[2] * proj];
    let len = (perp[0] * perp[0] + perp[1] * perp[1] + perp[2] * perp[2]).sqrt();
    let n = if len > 1e-4 {
        [perp[0] / len, perp[1] / len, perp[2] / len]
    } else if axis[0].abs() < 0.9 {
        let c = [0.0, axis[2], -axis[1]];
        let cl = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt().max(1e-6);
        [c[0] / cl, c[1] / cl, c[2] / cl]
    } else {
        [0.0, 1.0, 0.0]
    };
    (pl_orig, n)
}

pub fn handle(cx: &mut Cx, input: &ViewportInput, state: &AppState, pane: PaneId) -> Option<InputResponse> {
    let d = draft();
    if !d.active {
        return None;
    }
    if let Some(drag) = d.drag.clone() {
        let (pl_orig, pl_norm) = drag_plane_for(&d, drag.kind, state, input.rect, pane);
        match input.kind {
            ViewportInputKind::PointerMove { pos, mods, .. } => {
                let step_snap = if mods.shift { 5.0 } else { 0.5 };
                let snap = |v: f64| round1((v / step_snap).round() * step_snap);
                let sp = &drag.start_params;
                if let Some((_, axis)) = axis_for_handle(&d, drag.kind) {
                    if let Some(cur_t) = ray_axis_t(state, input.rect, pane, pos, drag.start_hit, axis) {
                        let dt = cur_t - drag.start_axis_t;
                        edit(cx, |d| match drag.kind {
                            ArrayHandleKind::GridCornerX => {
                                let div = d.cols.saturating_sub(1).max(1) as f64;
                                if sp.cols <= 1 { d.cols = 2; }
                                d.step_x = snap(sp.step_x + dt / div).clamp(-400.0, 400.0);
                            }
                            ArrayHandleKind::GridCornerY => {
                                let div = d.rows.saturating_sub(1).max(1) as f64;
                                if sp.rows <= 1 { d.rows = 2; }
                                d.step_y = snap(sp.step_y + dt / div).clamp(-400.0, 400.0);
                            }
                            ArrayHandleKind::GridCornerZ | ArrayHandleKind::GridStepZ => {
                                if sp.layers <= 1 {
                                    d.layers = 2;
                                    let base = if drag.kind == ArrayHandleKind::GridStepZ {
                                        if sp.step_z.abs() >= 1.0 { sp.step_z } else { 20.0 }
                                    } else {
                                        0.0
                                    };
                                    d.step_z = snap(base + dt).clamp(-400.0, 400.0);
                                } else {
                                    let div = d.layers.saturating_sub(1).max(1) as f64;
                                    d.step_z = snap(sp.step_z + dt / div).clamp(-400.0, 400.0);
                                }
                            }
                            _ => {}
                        });
                    }
                    return Some(InputResponse { cursor: Some(MouseCursor::Grabbing), ..InputResponse::consumed() });
                }
                if let Some(hit) = ray_hit_plane(state, input.rect, pane, pos, pl_orig, pl_norm) {
                    let delta3 = [hit[0] - drag.start_hit[0], hit[1] - drag.start_hit[1], hit[2] - drag.start_hit[2]];
                    let delta2 = match &d.target {
                        Some(ArrayTarget::Splines { plane: Some(pl), .. }) => [dot3(delta3, pl.u), dot3(delta3, pl.v)],
                        _ => [delta3[0], delta3[1]],
                    };
                    edit(cx, |d| match drag.kind {
                        ArrayHandleKind::LineStep => {
                            let div = (d.count.clamp(2, 64) - 1) as f64;
                            if is_2d(d) {
                                let mut sx = snap(sp.line_step[0] + delta2[0] / div);
                                let mut sy = snap(sp.line_step[1] + delta2[1] / div);
                                if mods.shift {
                                    if sx.abs() >= sy.abs() { sy = 0.0; } else { sx = 0.0; }
                                }
                                d.line_step = [sx, sy, sp.line_step[2]];
                            } else {
                                let mut sx = snap(sp.line_step[0] + delta3[0] / div);
                                let mut sy = snap(sp.line_step[1] + delta3[1] / div);
                                if mods.shift {
                                    if sx.abs() >= sy.abs() { sy = 0.0; } else { sx = 0.0; }
                                }
                                d.line_step = [sx, sy, sp.line_step[2]];
                            }
                        }
                        ArrayHandleKind::GridStepX => {
                            let div = d.cols.saturating_sub(1).max(1) as f64;
                            d.step_x = snap(sp.step_x + delta2[0] / div);
                        }
                        ArrayHandleKind::GridStepY => {
                            let div = d.rows.saturating_sub(1).max(1) as f64;
                            d.step_y = snap(sp.step_y + delta2[1] / div);
                        }
                        ArrayHandleKind::GridCorner => {
                            let div_x = d.cols.saturating_sub(1).max(1) as f64;
                            let div_y = d.rows.saturating_sub(1).max(1) as f64;
                            d.step_x = snap(sp.step_x + delta2[0] / div_x);
                            d.step_y = snap(sp.step_y + delta2[1] / div_y);
                        }
                        ArrayHandleKind::CircularCenter => {
                            if is_2d(d) {
                                d.circ_center_2d = [snap(sp.circ_center_2d[0] + delta2[0]), snap(sp.circ_center_2d[1] + delta2[1])];
                                d.circ_radius = round1((d.anchor_2d[0] - d.circ_center_2d[0]).hypot(d.anchor_2d[1] - d.circ_center_2d[1]).max(1.0));
                            } else {
                                d.circ_center_3d = [
                                    snap(sp.circ_center_3d[0] + delta3[0]),
                                    snap(sp.circ_center_3d[1] + delta3[1]),
                                    snap(sp.circ_center_3d[2] + delta3[2]),
                                ];
                                let (u, v) = axis_plane_basis(d.circ_axis);
                                let rel = [
                                    d.anchor_3d[0] - d.circ_center_3d[0],
                                    d.anchor_3d[1] - d.circ_center_3d[1],
                                    d.anchor_3d[2] - d.circ_center_3d[2],
                                ];
                                d.circ_radius = round1(dot3(rel, u).hypot(dot3(rel, v)).max(1.0));
                            }
                        }
                        ArrayHandleKind::CircularRadius => {
                            if let Some(piv) = pivot_3d(d) {
                                let new_r = snap(((hit[0] - piv[0]).powi(2) + (hit[1] - piv[1]).powi(2) + (hit[2] - piv[2]).powi(2)).sqrt()).clamp(1.0, 500.0);
                                let old_r = d.circ_radius.max(1e-4);
                                d.circ_radius = new_r;
                                if is_2d(d) {
                                    let dx = d.circ_center_2d[0] - d.anchor_2d[0];
                                    let dy = d.circ_center_2d[1] - d.anchor_2d[1];
                                    let k = new_r / old_r;
                                    d.circ_center_2d = [round1(d.anchor_2d[0] + dx * k), round1(d.anchor_2d[1] + dy * k)];
                                } else {
                                    let k = new_r / old_r;
                                    d.circ_center_3d = [
                                        round1(d.anchor_3d[0] + (d.circ_center_3d[0] - d.anchor_3d[0]) * k),
                                        round1(d.anchor_3d[1] + (d.circ_center_3d[1] - d.anchor_3d[1]) * k),
                                        round1(d.anchor_3d[2] + (d.circ_center_3d[2] - d.anchor_3d[2]) * k),
                                    ];
                                }
                            }
                        }
                        ArrayHandleKind::GridStepZ | ArrayHandleKind::GridCornerX | ArrayHandleKind::GridCornerY | ArrayHandleKind::GridCornerZ => {}
                    });
                }
                return Some(InputResponse { cursor: Some(MouseCursor::Grabbing), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => {
                edit(cx, |d| {
                    d.drag = None;
                    if d.params() != drag.start_params {
                        d.user_edited_steps = true;
                        d.push_undo(drag.start_params.clone());
                    }
                });
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                cancel_drag(cx);
                return Some(InputResponse::consumed());
            }
            _ => return Some(InputResponse::consumed()),
        }
    }

    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
            if let Some(kind) = hit_handle(state, input.rect, pane, &d, pos) {
                let (pl_orig, pl_norm) = drag_plane_for(&d, kind, state, input.rect, pane);
                let (start_hit, start_axis_t) = if let Some((axis_orig, axis)) = axis_for_handle(&d, kind) {
                    let t = ray_axis_t(state, input.rect, pane, pos, axis_orig, axis).unwrap_or(0.0);
                    (axis_orig, t)
                } else {
                    (ray_hit_plane(state, input.rect, pane, pos, pl_orig, pl_norm).unwrap_or(pl_orig), 0.0)
                };
                let drag = ArrayDrag {
                    kind,
                    start_pos: pos,
                    start_hit,
                    start_axis_t,
                    start_params: d.params(),
                };
                edit(cx, |d| {
                    d.pending_undo = None;
                    d.drag = Some(drag);
                    d.hover = Some(kind);
                });
                return Some(InputResponse { cursor: Some(MouseCursor::Grabbing), ..InputResponse::consumed() });
            }
            None
        }
        ViewportInputKind::PointerMove { pos, buttons: 0, .. } => {
            let hov = hit_handle(state, input.rect, pane, &d, pos);
            if hov != d.hover {
                edit(cx, |d| d.hover = hov);
            }
            hov.map(|_| InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() })
        }
        ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, .. } => {
            apply(cx, state);
            Some(InputResponse::consumed())
        }
        ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
            cancel(cx);
            Some(InputResponse::consumed())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_3d_stacks_along_z_and_emits_3d_guide_box() {
        let mut d = ArrayDraft {
            active: true,
            kind: ArrayKind::Grid,
            target: Some(ArrayTarget::Objects(vec!["box1/box1".into()])),
            anchor_3d: [10.0, 20.0, 5.0],
            anchor_2d: [10.0, 20.0],
            cols: 2,
            rows: 2,
            layers: 3,
            step_x: 30.0,
            step_y: 40.0,
            step_z: 25.0,
            ..Default::default()
        };
        let (pivot, copies) = object_copies(&d);
        assert_eq!(pivot, [10.0, 20.0, 5.0]);
        assert_eq!(copies.len(), 2 * 2 * 3 - 1);
        assert!(copies.iter().any(|(delta, _)| *delta == [0.0, 0.0, 25.0]), "layer 1 copy directly above origin");
        assert!(copies.iter().any(|(delta, _)| *delta == [30.0, 40.0, 50.0]), "top far corner stacked along +Z");
        let extra = preview_guide_extra_segments(&d);
        assert_eq!(extra.len(), 8, "3D grid guide emits 4 vertical struts + 4 top edges");

        // Pure vertical stack (1 x 1 x 4) stacks 3 copies strictly upwards.
        d.cols = 1;
        d.rows = 1;
        d.layers = 4;
        let (_, stack) = object_copies(&d);
        assert_eq!(stack.len(), 3);
        assert_eq!(stack[0].0, [0.0, 0.0, 25.0]);
        assert_eq!(stack[2].0, [0.0, 0.0, 75.0]);
        assert_eq!(preview_guide_extra_segments(&d).len(), 1, "1x1xN stack emits one vertical guide strut");

        // Flat grid (layers == 1) emits no extra 3D guide segments.
        d.cols = 3;
        d.rows = 2;
        d.layers = 1;
        assert!(preview_guide_extra_segments(&d).is_empty());

        // 2D spline grid also honors layers along delta_z.
        d.target = Some(ArrayTarget::Splines {
            keys: vec![("sk1".into(), "s1".into())],
            plane: None,
            z: 0.0,
        });
        d.cols = 2;
        d.rows = 1;
        d.layers = 3;
        let (_, sp_copies) = spline_copies(&d);
        assert_eq!(sp_copies.len(), 5);
        assert!(sp_copies.iter().any(|(uv, dz, _)| *uv == [30.0, 0.0] && (*dz - 50.0).abs() < 1e-6));
    }

    #[test]
    fn array_edit_flow_undoes_and_redoes_grid_spacing_and_tracks_selection() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.plate.parts = vec![
            PlatePart {
                object: "box1/box1".into(),
                script: "box1".into(),
                name: "box1".into(),
                element: Some(ElementId(1)),
                min_mm: [0.0, 0.0, 0.0],
                max_mm: [20.0, 20.0, 20.0],
                ..Default::default()
            },
            PlatePart {
                object: "cyl1/cyl1".into(),
                script: "cyl1".into(),
                name: "cyl1".into(),
                element: Some(ElementId(2)),
                min_mm: [40.0, 0.0, 0.0],
                max_mm: [60.0, 20.0, 30.0],
                ..Default::default()
            },
        ];

        // 1. Live selection sync: single -> multiselection -> empty -> preserves custom steps.
        state.scene_state.select_only(ElementId(1));
        let mut d = ArrayDraft { active: true, kind: ArrayKind::Grid, ..Default::default() };
        assert!(sync_selection_inner(&mut d, selection_seed(&state), true));
        assert_eq!(d.target, Some(ArrayTarget::Objects(vec!["box1/box1".into()])));
        let init_step_x = d.step_x;
        assert!((init_step_x - 28.0).abs() < 1e-6);

        // User edits spacing: record undo step via pending_undo + push_undo.
        d.pending_undo = Some(d.params());
        d.step_x = 55.0;
        d.step_x = 80.0;
        d.user_edited_steps = true;
        let before = d.pending_undo.take().unwrap();
        d.push_undo(before);
        assert_eq!(d.undo.len(), 1);
        assert!((d.step_x - 80.0).abs() < 1e-6);

        // Multiselection adds cyl1 while keeping custom 80mm grid spacing!
        state.apply_core(&ShellAction::SelectToggle(ElementId(2)));
        assert!(sync_selection_inner(&mut d, selection_seed(&state), false));
        assert_eq!(d.target, Some(ArrayTarget::Objects(vec!["box1/box1".into(), "cyl1/cyl1".into()])));
        assert!((d.step_x - 80.0).abs() < 1e-6, "multiselection preserves custom spacing");
        assert!((d.anchor_3d[0] - 30.0).abs() < 1e-6, "anchor updates to combined multiselection center");

        // Undo reverts step_x back to 28.0 in one step; Redo restores 80.0.
        let cur = d.params();
        let prev = d.undo.pop().unwrap();
        d.redo.push(cur);
        d.apply_params(&prev);
        assert!((d.step_x - 28.0).abs() < 1e-6, "undo restores grid spacing before scrub");
        let cur = d.params();
        let next = d.redo.pop().unwrap();
        d.undo.push(cur);
        d.apply_params(&next);
        assert!((d.step_x - 80.0).abs() < 1e-6, "redo restores adjusted grid spacing");

        // Coordinate gizmo renders X/Y/Z axis arrows at the Grid extension corner & hit-tests cleanly.
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };
        let pane = state.view.lead_plate();
        let g = grid_gizmo(&state, rect, pane, &d).expect("grid extension coordinate gizmo");
        let x_tip = g.x_tip.expect("X axis arrow tip");
        let y_tip = g.y_tip.expect("Y axis arrow tip");
        let z_tip = g.z_tip.expect("Z axis arrow tip");
        assert!((x_tip - g.origin).length() > 15.0 && (y_tip - g.origin).length() > 15.0 && (z_tip - g.origin).length() > 15.0);
        assert_eq!(hit_handle(&state, rect, pane, &d, g.origin), Some(ArrayHandleKind::GridCorner));
        assert_eq!(hit_handle(&state, rect, pane, &d, x_tip), Some(ArrayHandleKind::GridCornerX));
        assert_eq!(hit_handle(&state, rect, pane, &d, y_tip), Some(ArrayHandleKind::GridCornerY));
        assert_eq!(hit_handle(&state, rect, pane, &d, z_tip), Some(ArrayHandleKind::GridCornerZ));
    }
}
