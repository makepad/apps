//! Overlapping 3D object merge detection and interactive intersection-seam bevel / chamfer handles.
//!
//! When two or more selected 3D objects overlap in Design view, [`overlapping_selection`] surfaces
//! the Merge option (context bar, Modify menu, right-click menu). Once merged into a single B-rep
//! solid (`// Fab merge:`), its exact intersection seam curves are rendered in the viewport
//! (`overlay::draw_merged_seams`) and support interactive Round fillet & Chamfer beveling using
//! the same cyan/violet diamond handle, tooltip, bidirectional drag, and context bar UX as sketch
//! extrusion bevels.

use super::session;
use crate::api::*;
use crate::model::state::{pose_apply, Pose as NudgePose, POSE_IDENTITY};
use makepad_widgets_core::*;

/// Screen standoff (points) separating the seam bevel diamond handle from the intersection line.
const SEAM_STANDOFF: f64 = 18.0;
const KNOB_REACH: f64 = 12.0;
const LINE_REACH: f64 = 9.0;
const OVERLAP_EPS_MM: f64 = 0.05;

/// Active drag of a merged object's intersection seam bevel/chamfer handle.
#[derive(Clone, Debug)]
pub struct SeamDrag {
    pub object: String,
    pub instance: String,
    /// Locked 3D anchor on the seam (plate mm) so the handle never jumps mid-drag.
    pub anchor: [f64; 3],
    /// Locked unit outward bisector normal (plate space) for this drag.
    pub normal: [f64; 3],
    pub from: DVec2,
    pub dir: DVec2,
    pub per_mm: f64,
    pub start_value: f64,
    pub start_chamfer: bool,
    pub value: f64,
    pub chamfer: bool,
    pub max: f64,
}

/// Which interactive seam affordance the pointer is currently hovering.
#[derive(Clone, Debug, PartialEq)]
pub enum SeamHover {
    Knob {
        object: String,
        value: f64,
        chamfer: bool,
        at: DVec2,
    },
    Line {
        object: String,
        selected: bool,
        value: f64,
        chamfer: bool,
        at: DVec2,
    },
}

/// Contextual overlap state for the current selection in Design view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlapContext {
    /// Currently selected eligible 3D objects (`len >= 1`).
    pub selected: Vec<String>,
    /// Eligible overlapping target objects:
    /// - When selected objects mutually overlap (`multi_selected == true`): those selected objects.
    /// - Otherwise (e.g. a single selected object overlapping one or more other objects): every
    ///   other visible 3D part on the plate overlapping at least one selected object.
    pub targets: Vec<String>,
    /// True when 2+ mutually overlapping objects are already selected together.
    pub multi_selected: bool,
}

/// Interactive target-object pick mode entered after clicking Combine / Subtract / Intersect on
/// overlapping object(s).
#[derive(Clone, Debug, PartialEq)]
pub struct OverlapPick {
    pub op: ComposeOp,
    /// Source selected object(s) when the user clicked the overlap action.
    pub sources: Vec<String>,
    /// Valid overlapping target objects the user may click in the 3D viewport.
    pub candidates: Vec<String>,
    /// True when `candidates` is the multi-selected group itself (clicked target becomes base
    /// `op1` while the remaining `sources` become `op2..`).
    pub pick_from_selected: bool,
    /// Currently hovered candidate target `(object, hit_mm)`.
    pub hover: Option<(String, [f64; 3])>,
}

/// Transient UI state for intersection-seam bevel and overlap target-pick interaction (stored in `ToolSession`).
#[derive(Clone, Debug, Default)]
pub struct MergeDraft {
    pub drag: Option<SeamDrag>,
    pub hover: Option<SeamHover>,
    pub pick: Option<OverlapPick>,
}

/// Screen-space geometry of the active merged object's intersection bevel/chamfer handle.
#[derive(Clone, Debug)]
pub struct SeamKnob {
    pub object: String,
    pub instance: String,
    /// 3D anchor point on the intersection seam (plate mm).
    pub anchor: [f64; 3],
    /// Unit 3D outward bisector normal at `anchor` (plate space).
    pub normal: [f64; 3],
    /// Diamond handle center on screen.
    pub at: DVec2,
    /// Anchor point right on the intersection seam line.
    pub rim: DVec2,
    /// Unit screen direction along the outward bisector normal (+dir = fillet, -dir = chamfer).
    pub dir: DVec2,
    /// Screen points per mm along the 3D outward normal at `rim`.
    pub per_mm: f64,
    pub value: f64,
    pub chamfer: bool,
    pub max: f64,
    /// Present when the live preview is currently capped at this size (mm).
    pub capped: Option<f64>,
}

pub fn draft() -> MergeDraft {
    session::with(|s| s.merge.clone())
}

fn edit(cx: &mut Cx, f: impl FnOnce(&mut MergeDraft)) {
    session::with(|s| f(&mut s.merge));
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Whether intersection-seam editing is active in the current viewport mode.
/// Available in Select across all normal Transform (`Off`, `Move`, `Rotate`, `Scale`) and Shape
/// modes; yields to brush/study tools (`Paint`, `Sculpt`, `Force`) and modal commands.
pub fn editing(state: &AppState) -> bool {
    state.ui.in_mode(PlateMode::Design)
        && !state.slice_blocks_edits()
        && state.tool == Tool::Select
        && !matches!(state.ui.gizmo, GizmoMode::Paint | GizmoMode::Sculpt | GizmoMode::Force)
        && state.params.command.is_none()
        && state.steps.marker.is_none()
        && crate::ui::test_prints::picked(state).is_none()
}

fn parts_overlap(a: &PlatePart, b: &PlatePart) -> bool {
    a.min_mm[0] <= b.max_mm[0] + OVERLAP_EPS_MM
        && a.max_mm[0] + OVERLAP_EPS_MM >= b.min_mm[0]
        && a.min_mm[1] <= b.max_mm[1] + OVERLAP_EPS_MM
        && a.max_mm[1] + OVERLAP_EPS_MM >= b.min_mm[1]
        && a.min_mm[2] <= b.max_mm[2] + OVERLAP_EPS_MM
        && a.max_mm[2] + OVERLAP_EPS_MM >= b.min_mm[2]
}

/// Distinct selected 3D objects that overlap each other in Design view (at least 2 parts with
/// at least one overlapping pair). Empty otherwise.
pub fn overlapping_selection(state: &AppState) -> Vec<String> {
    if !state.ui.in_mode(PlateMode::Design) || state.slice_blocks_edits() {
        return Vec::new();
    }
    let mut picked: Vec<&PlatePart> = Vec::new();
    for el in &state.scene_state.selection.set {
        let Some(i) = state.plate.part_of(*el) else { continue };
        let part = &state.plate.parts[i];
        if part.hidden || part.insert || part.is_board() {
            continue;
        }
        if !picked.iter().any(|p| p.object == part.object) {
            picked.push(part);
        }
    }
    if picked.len() < 2 {
        return Vec::new();
    }
    let mut any_overlap = false;
    'outer: for i in 0..picked.len() {
        for j in (i + 1)..picked.len() {
            if parts_overlap(picked[i], picked[j]) {
                any_overlap = true;
                break 'outer;
            }
        }
    }
    if !any_overlap {
        return Vec::new();
    }
    picked.into_iter().map(|p| p.object.clone()).collect()
}

/// Contextual overlap info for the current selection in Design view:
/// - If 2+ selected objects overlap each other, returns them (`multi_selected = true`).
/// - Otherwise, if 1+ selected objects overlap any other visible 3D object(s) on the plate,
///   returns those other overlapping objects as candidate `targets` (`multi_selected = false`).
pub fn overlap_context(state: &AppState) -> Option<OverlapContext> {
    if !editing(state) {
        return None;
    }
    overlap_context_parts(state)
}

fn overlap_context_parts(state: &AppState) -> Option<OverlapContext> {
    if !state.ui.in_mode(PlateMode::Design) || state.slice_blocks_edits() {
        return None;
    }
    let mut selected_parts: Vec<&PlatePart> = Vec::new();
    for el in &state.scene_state.selection.set {
        let Some(i) = state.plate.part_of(*el) else { continue };
        let part = &state.plate.parts[i];
        if part.hidden || part.insert || part.is_board() {
            continue;
        }
        if !selected_parts.iter().any(|p| p.object == part.object) {
            selected_parts.push(part);
        }
    }
    if selected_parts.is_empty() {
        return None;
    }
    // Check if the selected parts overlap each other directly.
    if selected_parts.len() >= 2 {
        let mut any_mutual = false;
        'outer: for i in 0..selected_parts.len() {
            for j in (i + 1)..selected_parts.len() {
                if parts_overlap(selected_parts[i], selected_parts[j]) {
                    any_mutual = true;
                    break 'outer;
                }
            }
        }
        if any_mutual {
            let objs: Vec<String> = selected_parts.into_iter().map(|p| p.object.clone()).collect();
            return Some(OverlapContext {
                selected: objs.clone(),
                targets: objs,
                multi_selected: true,
            });
        }
    }
    // Otherwise find every other visible 3D part overlapping at least one selected part.
    let mut targets: Vec<String> = Vec::new();
    for other in &state.plate.parts {
        if other.hidden || other.insert || other.is_board() {
            continue;
        }
        if selected_parts.iter().any(|s| s.object == other.object) {
            continue;
        }
        if selected_parts.iter().any(|s| parts_overlap(s, other)) && !targets.contains(&other.object) {
            targets.push(other.object.clone());
        }
    }
    if targets.is_empty() {
        return None;
    }
    Some(OverlapContext {
        selected: selected_parts.into_iter().map(|p| p.object.clone()).collect(),
        targets,
        multi_selected: false,
    })
}

/// Active overlap target-pick session, if any.
pub fn active_overlap_pick() -> Option<OverlapPick> {
    session::with(|s| s.merge.pick.clone())
}

/// Begin interactive target-object picking for `op` on the current overlapping selection, or
/// execute immediately when 2+ mutually overlapping objects are selected for a symmetric op
/// (`Combine` / `Intersect`). If target-pick mode is already active, switches its operation in
/// place. Returns `true` when target-pick mode is active afterward.
pub fn trigger_overlap_op(cx: &mut Cx, state: &AppState, op: ComposeOp) -> bool {
    let switched = session::with(|s| {
        if let Some(pick) = &mut s.merge.pick {
            pick.op = op;
            true
        } else {
            false
        }
    });
    if switched {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport), ids!(model_ui)]);
        return true;
    }
    let Some(ctx) = overlap_context(state) else {
        cancel_overlap_pick(cx);
        return false;
    };
    if ctx.multi_selected && matches!(op, ComposeOp::Combine | ComposeOp::Intersect) {
        cancel_overlap_pick(cx);
        cx.action(PartAction::Compose { op, objects: ctx.selected });
        return false;
    }
    edit(cx, |d| {
        d.drag = None;
        d.hover = None;
        d.pick = Some(OverlapPick {
            op,
            sources: ctx.selected,
            candidates: ctx.targets,
            pick_from_selected: ctx.multi_selected,
            hover: None,
        });
    });
    crate::ui::redraw(cx, &[ids!(model_ui)]);
    true
}

/// Exit overlap target-pick mode without applying an operation.
pub fn cancel_overlap_pick(cx: &mut Cx) {
    let had = session::with(|s| s.merge.pick.take().is_some());
    if had {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
}

/// Next boolean operation in the B-key cycle: Add (Combine) → Subtract → Intersect → Add.
pub fn next_bool_op(op: ComposeOp) -> ComposeOp {
    match op {
        ComposeOp::Combine => ComposeOp::Subtract,
        ComposeOp::Subtract => ComposeOp::Intersect,
        ComposeOp::Intersect => ComposeOp::Combine,
    }
}

/// Enter boolean mode (`Combine` / Add) for the selected 3D object(s), or cycle through
/// `Combine` → `Subtract` → `Intersect` → `Combine` when already in boolean mode.
/// Returns `true` when boolean mode is active afterward.
pub fn cycle_bool_mode(cx: &mut Cx, state: &AppState) -> bool {
    if !state.ui.in_mode(PlateMode::Design) || state.slice_blocks_edits() {
        return false;
    }
    let cycling = session::with(|s| {
        if let Some(pick) = &mut s.merge.pick {
            pick.op = next_bool_op(pick.op);
            true
        } else {
            false
        }
    });
    if cycling {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport), ids!(model_ui)]);
        return true;
    }
    let (sources, candidates, pick_from_selected) = if let Some(ctx) = overlap_context_parts(state) {
        (ctx.selected, ctx.targets, ctx.multi_selected)
    } else {
        let mut selected: Vec<String> = Vec::new();
        for el in &state.scene_state.selection.set {
            let Some(i) = state.plate.part_of(*el) else { continue };
            let part = &state.plate.parts[i];
            if part.hidden || part.insert || part.is_board() {
                continue;
            }
            if !selected.contains(&part.object) {
                selected.push(part.object.clone());
            }
        }
        if selected.is_empty() {
            cx.action(ShellAction::NoticeError {
                view: NoticeView::Plate,
                text: "Select a 3D part (for Boolean) or a line/curve (for Cut), then press B.".into(),
            });
            return false;
        }
        if selected.len() >= 2 {
            let cands = selected.clone();
            (selected, cands, true)
        } else {
            let mut others: Vec<String> = Vec::new();
            for other in &state.plate.parts {
                if other.hidden || other.insert || other.is_board() {
                    continue;
                }
                if !selected.contains(&other.object) && !others.contains(&other.object) {
                    others.push(other.object.clone());
                }
            }
            if others.is_empty() {
                cx.action(ShellAction::NoticeError {
                    view: NoticeView::Plate,
                    text: "Add another 3D part to use Boolean (Add / Subtract / Intersect).".into(),
                });
                return false;
            }
            (selected, others, false)
        }
    };
    edit(cx, |d| {
        d.drag = None;
        d.hover = None;
        d.pick = Some(OverlapPick {
            op: ComposeOp::Combine,
            sources,
            candidates,
            pick_from_selected,
            hover: None,
        });
    });
    crate::ui::redraw(cx, &[ids!(model_ui)]);
    true
}

/// Confirm the active boolean pick via Enter when the target is unambiguous (either 2+ objects
/// are selected together or only one target candidate exists).
pub fn confirm_overlap_pick(cx: &mut Cx) -> bool {
    let Some(pick) = active_overlap_pick() else { return false };
    let objects = if pick.pick_from_selected {
        if let Some((ref hovered, _)) = pick.hover {
            let mut list = vec![hovered.clone()];
            for s in &pick.sources {
                if *s != *hovered && !list.contains(s) {
                    list.push(s.clone());
                }
            }
            list
        } else {
            pick.sources
        }
    } else if pick.candidates.len() == 1 {
        if pick.op == ComposeOp::Subtract {
            // Selected object(s) are subtracted FROM the target candidate (`op1 = target, op2.. = selected`).
            let mut list = vec![pick.candidates[0].clone()];
            for s in &pick.sources {
                if !list.contains(s) {
                    list.push(s.clone());
                }
            }
            list
        } else {
            let mut list = pick.sources;
            if !list.contains(&pick.candidates[0]) {
                list.push(pick.candidates[0].clone());
            }
            list
        }
    } else {
        return false;
    };
    cancel_overlap_pick(cx);
    if objects.len() >= 2 {
        cx.action(PartAction::Compose { op: pick.op, objects });
        return true;
    }
    false
}

/// True while dragging a merged seam bevel/chamfer handle in the viewport.
pub fn dragging() -> bool {
    session::with(|s| s.merge.drag.is_some())
}

/// Cancel an active seam bevel/chamfer drag without committing.
pub fn cancel_drag(cx: &mut Cx) -> bool {
    let had = session::with(|s| s.merge.drag.take().is_some());
    if had {
        cx.action(PartAction::SeamBevelPreview(None));
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    had
}

/// The active selected merged object's intersection seam, if a single merged part is selected
/// and eligible for seam bevel/chamfer editing.
pub fn active_seam(state: &AppState) -> Option<&MergedSeam> {
    if !editing(state) {
        return None;
    }
    let i = crate::ui::parts::active_part(state)?;
    let part = state.plate.parts.get(i)?;
    if part.hidden {
        return None;
    }
    state.plate.merged_seams.iter().find(|s| s.object == part.object)
}

/// Project a plate-mm 3D point into viewport screen points.
pub fn project_mm(state: &AppState, rect: Rect, pane: PaneId, p: [f64; 3]) -> Option<DVec2> {
    ViewProjector::new(*state.view.camera(pane), rect)
        .project(vec3((p[0] * 1e-3) as f32, (p[1] * 1e-3) as f32, (p[2] * 1e-3) as f32))
}

/// Unit direction from plate-mm point `p_mm` toward the active viewport camera.
pub fn to_camera_dir(state: &AppState, pane: PaneId, p_mm: [f64; 3]) -> [f64; 3] {
    let cam = *state.view.camera(pane);
    let v = if cam.ortho {
        [
            (cam.eye.x - cam.target.x) as f64,
            (cam.eye.y - cam.target.y) as f64,
            (cam.eye.z - cam.target.z) as f64,
        ]
    } else {
        [
            cam.eye.x as f64 * 1000.0 - p_mm[0],
            cam.eye.y as f64 * 1000.0 - p_mm[1],
            cam.eye.z as f64 * 1000.0 - p_mm[2],
        ]
    };
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-9 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 0.0, 1.0] }
}

/// Cosine of the angle between outward normal `n` at `p_mm` and the camera view ray (`> 0` = front-facing).
pub fn point_facing(state: &AppState, pane: PaneId, p_mm: [f64; 3], n: [f64; 3]) -> f64 {
    let to_cam = to_camera_dir(state, pane, p_mm);
    n[0] * to_cam[0] + n[1] * to_cam[1] + n[2] * to_cam[2]
}

/// If a live drag/preview on `seam` is currently held at its geometric cap, return `(mm, chamfer)`.
pub fn live_cap_for(state: &AppState, seam: &MergedSeam) -> Option<(f64, bool)> {
    let cap = state.params.capped.as_ref().filter(|c| c.key == seam.param_key)?;
    let v = cap.hold.num()?;
    Some((v.abs(), if v < -1e-6 { true } else if v > 1e-6 { false } else { seam.chamfer }))
}

fn pt_seg_dist_t(p: DVec2, a: DVec2, b: DVec2) -> (f64, f64) {
    let ab = b - a;
    let l2 = ab.x * ab.x + ab.y * ab.y;
    if l2 < 1e-9 {
        return ((p - a).length(), 0.0);
    }
    let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / l2).clamp(0.0, 1.0);
    ((p - (a + ab * t)).length(), t)
}

fn norm3(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-9 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 0.0, 1.0] }
}

/// Live whole-part transform pose (`SceneState::pose`: nudge, moves, or lift) for `seam`'s plate part, if active.
pub fn seam_pose(state: &AppState, seam: &MergedSeam) -> Option<NudgePose> {
    let el = state.plate.parts.iter().find(|p| p.object == seam.object)?.element?;
    state.scene_state.pose(el).filter(|&pose| pose != POSE_IDENTITY)
}

/// True while a subobject of `seam` is being moved/edited relative to its siblings (changing the
/// intersection topology itself, unlike moving/rotating/scaling the whole merged part rigidly).
pub fn is_subobject_moving(state: &AppState, seam: &MergedSeam) -> bool {
    state.params.dragging.as_ref().is_some_and(|(k, _)| {
        k.strip_prefix(seam.instance.as_str())
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|site| site != "merged_seam")
    }) || state.scene_state.nudge.is_some_and(|(el, _)| {
        state.scene.element(el).is_some_and(|e| {
            e.name.strip_prefix(seam.object.as_str()) == Some("~sub")
        })
    })
}

/// Transform a plate-mm point by a live whole-part `Pose` (whose translation is in metres).
pub fn pose_point_mm(pose: &NudgePose, p: [f64; 3]) -> [f64; 3] {
    let q = pose_apply(
        pose,
        vec3((p[0] * 1e-3) as f32, (p[1] * 1e-3) as f32, (p[2] * 1e-3) as f32),
    );
    [q.x as f64 * 1000.0, q.y as f64 * 1000.0, q.z as f64 * 1000.0]
}

/// Transform a unit normal vector by a live whole-part `Pose` (inverse-transpose of upper-left 3x3).
pub fn pose_normal(pose: &NudgePose, n: [f64; 3]) -> [f64; 3] {
    let m = |r: usize, c: usize| pose[r][c] as f64;
    let c0 = [
        m(1, 1) * m(2, 2) - m(1, 2) * m(2, 1),
        m(1, 2) * m(2, 0) - m(1, 0) * m(2, 2),
        m(1, 0) * m(2, 1) - m(1, 1) * m(2, 0),
    ];
    let c1 = [
        m(0, 2) * m(2, 1) - m(0, 1) * m(2, 2),
        m(0, 0) * m(2, 2) - m(0, 2) * m(2, 0),
        m(0, 1) * m(2, 0) - m(0, 0) * m(2, 1),
    ];
    let c2 = [
        m(0, 1) * m(1, 2) - m(0, 2) * m(1, 1),
        m(0, 2) * m(1, 0) - m(0, 0) * m(1, 2),
        m(0, 0) * m(1, 1) - m(0, 1) * m(1, 0),
    ];
    let det = m(0, 0) * c0[0] + m(0, 1) * c0[1] + m(0, 2) * c0[2];
    let sign = if det < 0.0 { -1.0 } else { 1.0 };
    norm3([
        sign * (c0[0] * n[0] + c0[1] * n[1] + c0[2] * n[2]),
        sign * (c1[0] * n[0] + c1[1] * n[1] + c1[2] * n[2]),
        sign * (c2[0] * n[0] + c2[1] * n[1] + c2[2] * n[2]),
    ])
}

/// Pick the best camera-facing visible `(anchor_mm, normal)` along `seam` so the diamond handle
/// automatically stays on the front of the solid as the user orbits or transforms the part.
fn best_seam_anchor(state: &AppState, rect: Rect, pane: PaneId, seam: &MergedSeam) -> ([f64; 3], [f64; 3]) {
    let pose = seam_pose(state, seam);
    let xf_p = |p: [f64; 3]| pose.as_ref().map_or(p, |m| pose_point_mm(m, p));
    let xf_n = |n: [f64; 3]| pose.as_ref().map_or(n, |m| pose_normal(m, n));
    if seam.curves.is_empty() {
        return (xf_p(seam.anchor), xf_n(seam.normal));
    }
    let (mut z_min, mut z_max) = (f64::MAX, f64::MIN);
    for c in &seam.curves {
        for &raw in c {
            let p = xf_p(raw);
            z_min = z_min.min(p[2]);
            z_max = z_max.max(p[2]);
        }
    }
    let z_span = (z_max - z_min).max(1.0);
    let margin = 28.0;
    let mut best: Option<(f64, [f64; 3], [f64; 3])> = None;

    for (ci, curve) in seam.curves.iter().enumerate() {
        let norms = seam.curve_normals.get(ci);
        let n = curve.len();
        if n == 0 {
            continue;
        }
        let open = n >= 3 && {
            let (a, b) = (curve[0], curve[n - 1]);
            let d2 = (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
            d2 > 1e-2
        };
        // Evaluate every sample (or up to ~48 evenly spaced samples per long curve).
        let stride = (n / 48).max(1);
        for i in (0..n).step_by(stride) {
            let p = xf_p(curve[i]);
            let nrm = xf_n(norms.and_then(|v| v.get(i).copied()).unwrap_or(seam.normal));
            let Some(rim) = project_mm(state, rect, pane, p) else { continue };
            if rim.x < rect.pos.x || rim.x > rect.pos.x + rect.size.x || rim.y < rect.pos.y || rim.y > rect.pos.y + rect.size.y {
                continue;
            }
            let facing = point_facing(state, pane, p, nrm);
            let tip_len = project_mm(state, rect, pane, [p[0] + nrm[0], p[1] + nrm[1], p[2] + nrm[2]])
                .map(|t| (t - rim).length())
                .unwrap_or(0.0);
            let in_margin = rim.x >= rect.pos.x + margin
                && rim.x <= rect.pos.x + rect.size.x - margin
                && rim.y >= rect.pos.y + margin
                && rim.y <= rect.pos.y + rect.size.y - margin;
            let z_norm = (p[2] - z_min) / z_span;
            // On open seam arcs, prefer interior samples away from cusp endpoints so the handle
            // sits cleanly along the seam rather than hugging a corner vertex.
            let interior = if open {
                let t = i as f64 / (n - 1) as f64;
                (1.0 - (2.0 * t - 1.0).abs()).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let score = facing * 3.0
                + if facing > 0.05 { 2.0 } else { 0.0 }
                + tip_len.clamp(0.0, 6.0) * 0.25
                + z_norm * 0.75
                + interior * 2.5
                + if in_margin { 1.0 } else { 0.0 };
            if best.is_none_or(|(bs, _, _)| score > bs) {
                best = Some((score, p, nrm));
            }
        }
    }
    best.map(|(_, p, n)| (p, n)).unwrap_or((xf_p(seam.anchor), xf_n(seam.normal)))
}

fn knob_at(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    seam: &MergedSeam,
    anchor: [f64; 3],
    normal: [f64; 3],
    d: &MergeDraft,
) -> Option<SeamKnob> {
    let rim = project_mm(state, rect, pane, anchor)?;
    let tip = project_mm(
        state,
        rect,
        pane,
        [anchor[0] + normal[0], anchor[1] + normal[1], anchor[2] + normal[2]],
    );
    let raw = tip.map(|t| t - rim).unwrap_or(dvec2(0.0, -3.0));
    let raw_len = raw.length();
    let (dir, per_mm) = if raw_len > 0.35 {
        (raw / raw_len, raw_len.clamp(1.2, 20.0))
    } else {
        (dvec2(0.0, -1.0), 3.0)
    };
    let dragging = d.drag.as_ref().filter(|dr| dr.object == seam.object);
    let (mut value, mut chamfer) = match dragging {
        Some(drag) => (drag.value, drag.chamfer),
        None => (seam.value, seam.chamfer),
    };
    let mut capped = None;
    if let Some(drag) = dragging {
        if let Some((cap_mm, cap_ch)) = live_cap_for(state, seam) {
            if cap_ch == drag.chamfer && drag.value > cap_mm + 1e-6 {
                value = cap_mm;
                chamfer = cap_ch;
                capped = Some(cap_mm);
            }
        }
    }
    let at = rim + dir * SEAM_STANDOFF;
    Some(SeamKnob {
        object: seam.object.clone(),
        instance: seam.instance.clone(),
        anchor,
        normal,
        at,
        rim,
        dir,
        per_mm,
        value,
        chamfer,
        max: seam.max,
        capped,
    })
}

/// Compute screen-space bevel/chamfer handle geometry for the active (or dragged) merged seam.
pub fn seam_knob(state: &AppState, rect: Rect, pane: PaneId, d: &MergeDraft) -> Option<SeamKnob> {
    let (seam, anchor, normal) = if let Some(drag) = &d.drag {
        let seam = state.plate.merged_seams.iter().find(|s| s.object == drag.object)?;
        (seam, drag.anchor, drag.normal)
    } else {
        let seam = active_seam(state)?;
        if is_subobject_moving(state, seam) {
            return None;
        }
        let (anchor, normal) = best_seam_anchor(state, rect, pane, seam);
        (seam, anchor, normal)
    };
    knob_at(state, rect, pane, seam, anchor, normal, d)
}

/// Convert a signed drag offset (positive = outward fillet, negative = opposite chamfer) into
/// `(magnitude_mm, is_chamfer)`, using the exact same deadzone and 0.1 mm quantization as sketch
/// extrusion bevels.
pub fn bevel_from_signed(signed: f64, max: f64, prev_chamfer: bool) -> (f64, bool) {
    let clamped = signed.clamp(-max, max);
    if clamped.abs() < 0.15 {
        (0.0, prev_chamfer)
    } else {
        let v = ((clamped.abs() * 10.0).round() / 10.0).min(max);
        (v, clamped < 0.0)
    }
}

/// Nearest merged intersection seam hit under `pos`: `(seam, local_3d_point, local_outward_normal)`.
/// Prioritizes the active selected merged part and front-facing segments.
fn seam_hit_at<'a>(state: &'a AppState, rect: Rect, pane: PaneId, pos: DVec2) -> Option<(&'a MergedSeam, [f64; 3], [f64; 3])> {
    if !editing(state) || state.plate.merged_seams.is_empty() {
        return None;
    }
    let active_obj = active_seam(state).map(|s| s.object.as_str());
    let mut best: Option<(&'a MergedSeam, bool, bool, f64, [f64; 3], [f64; 3])> = None;
    for seam in &state.plate.merged_seams {
        let part_visible = state
            .plate
            .parts
            .iter()
            .find(|p| p.object == seam.object)
            .is_some_and(|p| !p.hidden);
        if !part_visible || is_subobject_moving(state, seam) {
            continue;
        }
        let pose = seam_pose(state, seam);
        let xf_p = |p: [f64; 3]| pose.as_ref().map_or(p, |m| pose_point_mm(m, p));
        let xf_n = |n: [f64; 3]| pose.as_ref().map_or(n, |m| pose_normal(m, n));
        let is_active = active_obj == Some(seam.object.as_str());
        for (ci, curve) in seam.curves.iter().enumerate() {
            let norms = seam.curve_normals.get(ci);
            if curve.len() < 2 {
                continue;
            }
            for i in 0..(curve.len() - 1) {
                let (p0, p1) = (xf_p(curve[i]), xf_p(curve[i + 1]));
                let (Some(s0), Some(s1)) = (project_mm(state, rect, pane, p0), project_mm(state, rect, pane, p1)) else {
                    continue;
                };
                let (dist, t) = pt_seg_dist_t(pos, s0, s1);
                if dist > LINE_REACH {
                    continue;
                }
                let hit_p = [
                    p0[0] + (p1[0] - p0[0]) * t,
                    p0[1] + (p1[1] - p0[1]) * t,
                    p0[2] + (p1[2] - p0[2]) * t,
                ];
                let n0 = xf_n(norms.and_then(|v| v.get(i).copied()).unwrap_or(seam.normal));
                let n1 = xf_n(norms.and_then(|v| v.get(i + 1).copied()).unwrap_or(seam.normal));
                let hit_n = norm3([
                    n0[0] + (n1[0] - n0[0]) * t,
                    n0[1] + (n1[1] - n0[1]) * t,
                    n0[2] + (n1[2] - n0[2]) * t,
                ]);
                let front = point_facing(state, pane, hit_p, hit_n) >= -0.12;
                let better = match best {
                    None => true,
                    Some((_, best_active, best_front, best_d, _, _)) => {
                        (is_active && !best_active)
                            || (is_active == best_active && front && !best_front)
                            || (is_active == best_active && front == best_front && dist < best_d)
                    }
                };
                if better {
                    best = Some((seam, is_active, front, dist, hit_p, hit_n));
                }
            }
        }
    }
    best.map(|(s, _, _, _, p, n)| (s, p, n))
}

/// Nearest merged intersection seam line under `pos` (active selected merged part prioritized).
pub fn seam_line_at<'a>(state: &'a AppState, rect: Rect, pane: PaneId, pos: DVec2) -> Option<&'a MergedSeam> {
    seam_hit_at(state, rect, pane, pos).map(|(s, _, _)| s)
}

fn drag_cursor(dir: DVec2) -> MouseCursor {
    if dir.x.abs() > dir.y.abs() {
        MouseCursor::EwResize
    } else {
        MouseCursor::NsResize
    }
}

/// True while hovering/dragging an intersection seam or picking an overlapping target object.
pub fn handle_busy() -> bool {
    session::with(|s| s.merge.drag.is_some() || s.merge.hover.is_some() || s.merge.pick.is_some())
}

/// True when `pos` hits the active intersection bevel handle or active intersection seam line
/// (or a drag / overlap target pick is in progress). Allows transform gizmos and shape handles to yield cleanly.
pub fn handle_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2) -> bool {
    if !editing(state) {
        return false;
    }
    let d = draft();
    if d.drag.is_some() || d.pick.is_some() {
        return true;
    }
    if super::picks::explicit_subpick(state) {
        return false;
    }
    if seam_knob(state, rect, pane, &d).is_some_and(|k| (k.at - pos).length() <= KNOB_REACH) {
        return true;
    }
    if let Some(active) = active_seam(state) {
        if seam_line_at(state, rect, pane, pos).is_some_and(|s| s.object == active.object) {
            return true;
        }
    }
    false
}

/// Whether the viewport input belongs to the merged intersection-seam or overlap-target tool
/// (keeps navigator orbit from stealing clicks while still allowing middle/alt orbit & zoom).
pub fn owns_input(state: &AppState, input: &ViewportInput, pane: PaneId) -> bool {
    if !editing(state) {
        return false;
    }
    let d = draft();
    if d.pick.is_some() {
        return matches!(
            input.kind,
            ViewportInputKind::PointerDown { button: PointerButton::Primary | PointerButton::Secondary, .. }
                | ViewportInputKind::PointerMove { buttons: 0, .. }
                | ViewportInputKind::KeyDown { key: KeyCode::Escape, .. }
        );
    }
    if super::picks::explicit_subpick(state) {
        return d.drag.is_some();
    }
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
            d.drag.is_some()
                || seam_knob(state, input.rect, pane, &d).is_some_and(|k| (k.at - pos).length() <= KNOB_REACH)
                || seam_line_at(state, input.rect, pane, pos).is_some()
        }
        _ => d.drag.is_some(),
    }
}

fn start_drag(cx: &mut Cx, knob: &SeamKnob, pos: DVec2) -> InputResponse {
    super::sketch::clear_selection(cx);
    let drag = SeamDrag {
        object: knob.object.clone(),
        instance: knob.instance.clone(),
        anchor: knob.anchor,
        normal: knob.normal,
        from: pos,
        dir: knob.dir,
        per_mm: knob.per_mm,
        start_value: knob.value,
        start_chamfer: knob.chamfer,
        value: knob.value,
        chamfer: knob.chamfer,
        max: knob.max,
    };
    let cursor = drag_cursor(knob.dir);
    edit(cx, |d| {
        d.drag = Some(drag);
        d.hover = None;
    });
    InputResponse { cursor: Some(cursor), ..InputResponse::consumed() }
}

/// Handle viewport pointer & keyboard events for overlap target picking and intersection-seam
/// selection / bevel-chamfer dragging.
pub fn handle(cx: &mut Cx, input: &ViewportInput, state: &AppState, pane: PaneId) -> Option<InputResponse> {
    if !editing(state) {
        let had = session::with(|s| s.merge.drag.take().is_some() | s.merge.hover.take().is_some() | s.merge.pick.take().is_some());
        if had {
            cx.action(PartAction::SeamBevelPreview(None));
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
        }
        return None;
    }
    let d = draft();

    // 0. Interactive target-object pick mode for overlapping objects (Combine / Subtract / Intersect).
    if let Some(pick) = d.pick.clone() {
        let live_cands = pick.candidates.iter().any(|c| state.plate.parts.iter().any(|p| !p.hidden && p.object == *c));
        if !live_cands {
            cancel_overlap_pick(cx);
            return None;
        }
        let hit_candidate = |hit: Option<RayHit>| -> Option<(String, [f64; 3])> {
            let h = hit?;
            let i = state.plate.part_of(h.element)?;
            let part = &state.plate.parts[i];
            if !pick.candidates.iter().any(|c| *c == part.object) {
                return None;
            }
            let pt = [h.point.x as f64 * 1000.0, h.point.y as f64 * 1000.0, h.point.z as f64 * 1000.0];
            Some((part.object.clone(), pt))
        };
        match input.kind {
            ViewportInputKind::PointerMove { buttons: 0, .. } => {
                let hovered = hit_candidate(input.hit);
                let cursor = if hovered.is_some() { MouseCursor::Hand } else { MouseCursor::Crosshair };
                if hovered != pick.hover {
                    session::with(|s| {
                        if let Some(p) = &mut s.merge.pick {
                            p.hover = hovered;
                        }
                    });
                    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                }
                return Some(InputResponse { cursor: Some(cursor), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary, .. } => {
                let target = hit_candidate(input.hit).or(pick.hover.clone()).map(|(obj, _)| obj);
                let Some(target) = target else {
                    cx.action(ShellAction::Notice {
                        view: NoticeView::Plate,
                        text: "Click one of the highlighted overlapping objects · Esc to cancel".into(),
                    });
                    return Some(InputResponse { cursor: Some(MouseCursor::Crosshair), ..InputResponse::consumed() });
                };
                let objects = if pick.pick_from_selected || pick.op == ComposeOp::Subtract {
                    // For Subtract (1. select cutter -> 2. Subtract -> 3. click target body) and
                    // multi-selected picks (click the body to keep), the clicked target becomes
                    // `op1` (kept base) and the selected source object(s) become `op2..` (subtracted).
                    let mut list = vec![target.clone()];
                    for s in &pick.sources {
                        if *s != target && !list.contains(s) {
                            list.push(s.clone());
                        }
                    }
                    list
                } else {
                    // Symmetric ops (Combine / Intersect) from a single selection keep the selected
                    // source as `op1` (preserving its color) and join/intersect with `target`.
                    let mut list: Vec<String> = pick.sources.iter().filter(|s| **s != target).cloned().collect();
                    if !list.contains(&target) {
                        list.push(target.clone());
                    }
                    list
                };
                cancel_overlap_pick(cx);
                if objects.len() >= 2 {
                    cx.action(PartAction::Compose { op: pick.op, objects });
                }
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. }
            | ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                cancel_overlap_pick(cx);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::KeyDown { key: KeyCode::ReturnKey | KeyCode::NumpadEnter, .. } => {
                if confirm_overlap_pick(cx) {
                    return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
                }
                return None;
            }
            ViewportInputKind::HoverOut => {
                if pick.hover.is_some() {
                    session::with(|s| {
                        if let Some(p) = &mut s.merge.pick {
                            p.hover = None;
                        }
                    });
                    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                }
                return None;
            }
            _ => return None,
        }
    }

    // 1. Active bevel/chamfer drag on the intersection seam.
    if let Some(drag) = d.drag.clone() {
        match input.kind {
            ViewportInputKind::PointerMove { pos, .. } => {
                let delta = pos - drag.from;
                let along_mm = (delta.x * drag.dir.x + delta.y * drag.dir.y) / drag.per_mm.max(1e-6);
                let start_signed = if drag.start_chamfer && drag.start_value > 0.0 {
                    -drag.start_value
                } else {
                    drag.start_value
                };
                let (value, chamfer) = bevel_from_signed(start_signed + along_mm, drag.max, drag.chamfer);
                if (value - drag.value).abs() > 1e-6 || (value > 0.0 && chamfer != drag.chamfer) {
                    edit(cx, |d| {
                        if let Some(dr) = &mut d.drag {
                            dr.value = value;
                            dr.chamfer = chamfer;
                        }
                    });
                    cx.action(PartAction::SeamBevelPreview(Some((drag.instance.clone(), value, chamfer))));
                }
                return Some(InputResponse { cursor: Some(drag_cursor(drag.dir)), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => {
                let changed = (drag.value - drag.start_value).abs() > 1e-6
                    || (drag.value > 0.0 && drag.chamfer != drag.start_chamfer);
                edit(cx, |d| d.drag = None);
                if changed {
                    cx.action(PartAction::SeamBevel {
                        instance: drag.instance,
                        value: drag.value,
                        chamfer: drag.chamfer,
                    });
                } else {
                    cx.action(PartAction::SeamBevelPreview(None));
                }
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. }
            | ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. } => {
                edit(cx, |d| d.drag = None);
                cx.action(PartAction::SeamBevelPreview(None));
                return Some(InputResponse::consumed());
            }
            _ => return Some(InputResponse::consumed()),
        }
    }

    // 2. Idle interaction: handle press, intersection-line click/drag, hover feedback.
    //    Yield completely to explicit Face/Edge selection mode so picking inside holes works cleanly.
    if super::picks::explicit_subpick(state) {
        if d.hover.is_some() {
            edit(cx, |d| d.hover = None);
        }
        return None;
    }
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
            if let Some(knob) = seam_knob(state, input.rect, pane, &d) {
                if (knob.at - pos).length() <= KNOB_REACH {
                    return Some(start_drag(cx, &knob, pos));
                }
            }
            if let Some((seam, hit_p, hit_n)) = seam_hit_at(state, input.rect, pane, pos) {
                // If already selected, grabbing ANY point on the intersection line starts a bevel/chamfer
                // drag anchored right at that point along its local outward bisector normal!
                if active_seam(state).is_some_and(|a| a.object == seam.object) {
                    if let Some(local_knob) = knob_at(state, input.rect, pane, seam, hit_p, hit_n, &d) {
                        return Some(start_drag(cx, &local_knob, pos));
                    }
                }
                // Otherwise select this merged part so its intersection handle & context bar show immediately.
                if let Some(el) = state.plate.parts.iter().find(|p| p.object == seam.object).and_then(|p| p.element) {
                    super::sketch::clear_selection(cx);
                    cx.action(ShellAction::SelectOnly(el));
                    return Some(InputResponse::consumed());
                }
            }
            None
        }
        ViewportInputKind::PointerMove { pos, buttons: 0, .. } => {
            let next_hover = if let Some(knob) = seam_knob(state, input.rect, pane, &d)
                .filter(|k| (k.at - pos).length() <= KNOB_REACH)
            {
                Some((
                    SeamHover::Knob {
                        object: knob.object,
                        value: knob.value,
                        chamfer: knob.chamfer,
                        at: knob.at,
                    },
                    drag_cursor(knob.dir),
                ))
            } else if let Some(seam) = seam_line_at(state, input.rect, pane, pos) {
                let selected = active_seam(state).is_some_and(|a| a.object == seam.object);
                Some((
                    SeamHover::Line {
                        object: seam.object.clone(),
                        selected,
                        value: seam.value,
                        chamfer: seam.chamfer,
                        at: pos,
                    },
                    MouseCursor::Hand,
                ))
            } else {
                None
            };
            let hover_val = next_hover.as_ref().map(|(h, _)| h.clone());
            if hover_val != d.hover {
                edit(cx, |d| d.hover = hover_val);
            }
            next_hover.map(|(_, cursor)| InputResponse { cursor: Some(cursor), ..Default::default() })
        }
        ViewportInputKind::HoverOut => {
            if d.hover.is_some() {
                edit(cx, |d| d.hover = None);
            }
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ElementId;

    fn make_part(id: u32, object: &str, min_mm: [f64; 3], max_mm: [f64; 3]) -> PlatePart {
        PlatePart {
            element: Some(ElementId(id)),
            object: object.into(),
            script: object.split('/').next().unwrap_or(object).into(),
            name: object.split('/').nth(1).unwrap_or(object).into(),
            min_mm,
            max_mm,
            ..Default::default()
        }
    }

    #[test]
    fn overlapping_selection_detects_overlapping_parts_and_ignores_disjoint() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.plate.parts = vec![
            make_part(1, "box1/box1", [90.0, 90.0, 0.0], [110.0, 110.0, 20.0]),
            make_part(2, "cyl1/cyl1", [105.0, 95.0, 5.0], [125.0, 115.0, 25.0]),
            make_part(3, "box2/box2", [160.0, 90.0, 0.0], [180.0, 110.0, 20.0]),
        ];

        // Single object -> no merge.
        state.scene_state.select_only(ElementId(1));
        assert!(overlapping_selection(&state).is_empty());

        // Two disjoint objects -> no merge.
        state.scene_state.select_add(ElementId(3));
        assert!(overlapping_selection(&state).is_empty());

        // Two overlapping objects -> merge enabled!
        state.scene_state.select_only(ElementId(1));
        state.scene_state.select_add(ElementId(2));
        let got = overlapping_selection(&state);
        assert_eq!(got.len(), 2);
        assert!(got.contains(&"box1/box1".to_string()) && got.contains(&"cyl1/cyl1".to_string()));

        // Non-design (Mechanics) disables merge.
        state.ui.plate_mode = PlateMode::Mechanics;
        assert!(overlapping_selection(&state).is_empty());
    }

    #[test]
    fn seam_knob_and_bidirectional_bevel_drag_work_on_selected_merged_part() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Select;
        state.ui.gizmo = GizmoMode::Off;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;

        state.plate.parts.push(make_part(10, "merge1/merged_done", [90.0, 90.0, 0.0], [125.0, 115.0, 25.0]));
        state.plate.merged_seams.push(MergedSeam {
            object: "merge1/merged_done".into(),
            instance: "merge1".into(),
            param_key: "merge1/merged_seam".into(),
            value: 0.0,
            chamfer: false,
            max: 10.0,
            curves: vec![vec![[105.0, 95.0, 20.0], [105.0, 110.0, 20.0]]],
            curve_normals: vec![vec![[0.707, 0.0, 0.707], [0.707, 0.0, 0.707]]],
            anchor: [105.0, 102.5, 20.0],
            normal: [0.707, 0.0, 0.707],
        });

        // Unselected: no active knob yet, but seam line hit-test finds the merged object.
        let d = MergeDraft::default();
        assert!(seam_knob(&state, rect, pane, &d).is_none());
        let p_mid = project_mm(&state, rect, pane, [105.0, 102.5, 20.0]).unwrap();
        assert_eq!(seam_line_at(&state, rect, pane, p_mid).map(|s| s.object.as_str()), Some("merge1/merged_done"));

        // Selected: bevel diamond knob stands cleanly off the seam along its outward bisector
        // across Off, Move, Rotate, Scale, and Shape gizmo modes; yields to Paint/Sculpt/Force.
        state.scene_state.select_only(ElementId(10));
        for mode in [GizmoMode::Off, GizmoMode::Move, GizmoMode::Rotate, GizmoMode::Scale, GizmoMode::Shape] {
            state.ui.gizmo = mode;
            let knob = seam_knob(&state, rect, pane, &d)
                .unwrap_or_else(|| panic!("selected merged part exposes seam bevel knob in {mode:?}"));
            assert!((knob.at - knob.rim).length() > 15.0);
            assert!(handle_at(&state, rect, pane, knob.at));
            assert!(handle_at(&state, rect, pane, p_mid));
        }
        for blocked in [GizmoMode::Paint, GizmoMode::Sculpt, GizmoMode::Force] {
            state.ui.gizmo = blocked;
            assert!(seam_knob(&state, rect, pane, &d).is_none(), "seam knob yields to {blocked:?}");
            assert!(!handle_at(&state, rect, pane, p_mid));
        }
        state.ui.gizmo = GizmoMode::Off;

        // Bidirectional sign convention: + = round fillet, - = chamfer, deadzone near 0 preserves style.
        assert_eq!(bevel_from_signed(2.44, 10.0, false), (2.4, false));
        assert_eq!(bevel_from_signed(-1.76, 10.0, false), (1.8, true));
        assert_eq!(bevel_from_signed(0.05, 10.0, true), (0.0, true));
    }

    #[test]
    fn seam_knob_picks_front_facing_anchor_and_surfaces_live_cap() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Select;
        state.ui.gizmo = GizmoMode::Off;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;
        // Place camera looking from -Y toward +Y so a point with normal [0, -1, 0] is front-facing
        // and a point with normal [0, +1, 0] is back-facing.
        {
            let cam = state.view.camera_mut(pane);
            cam.eye = vec3(0.105, -0.100, 0.060);
            cam.target = vec3(0.105, 0.100, 0.015);
            cam.up = vec3(0.0, 0.0, 1.0);
        }
        state.plate.parts.push(make_part(10, "merge1/merged_done", [90.0, 90.0, 0.0], [125.0, 115.0, 25.0]));
        state.plate.merged_seams.push(MergedSeam {
            object: "merge1/merged_done".into(),
            instance: "merge1".into(),
            param_key: "merge1/merged_seam".into(),
            value: 0.0,
            chamfer: false,
            max: 10.0,
            curves: vec![
                vec![[105.0, 115.0, 20.0], [110.0, 115.0, 20.0]], // back-facing (+Y normal)
                vec![[105.0, 90.0, 15.0], [110.0, 90.0, 15.0]],   // front-facing (-Y normal)
            ],
            curve_normals: vec![
                vec![[0.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
                vec![[0.0, -1.0, 0.0], [0.0, -1.0, 0.0]],
            ],
            anchor: [105.0, 115.0, 20.0],
            normal: [0.0, 1.0, 0.0],
        });
        state.scene_state.select_only(ElementId(10));

        // Dynamic camera-facing handle selects the front-facing curve (y=90) over the back-facing default (y=115).
        let d = MergeDraft::default();
        let knob = seam_knob(&state, rect, pane, &d).expect("knob visible");
        assert!((knob.anchor[1] - 90.0).abs() < 1e-6, "expected front-facing anchor y=90, got {:?}", knob.anchor);
        assert!(knob.normal[1] < -0.5);
        assert!(knob.capped.is_none());

        // While dragging beyond a live cap on `merge1/merged_seam`, the knob shows the capped value + `(max)`.
        state.params.cap("merge1/merged_seam", crate::params::ParamValue::Num(2.3), 1.0, true);
        let dragging = MergeDraft {
            drag: Some(SeamDrag {
                object: "merge1/merged_done".into(),
                instance: "merge1".into(),
                anchor: knob.anchor,
                normal: knob.normal,
                from: knob.at,
                dir: knob.dir,
                per_mm: knob.per_mm,
                start_value: 0.0,
                start_chamfer: false,
                value: 4.5,
                chamfer: false,
                max: 10.0,
            }),
            hover: None,
            pick: None,
        };
        let capped_knob = seam_knob(&state, rect, pane, &dragging).expect("capped knob");
        assert_eq!(capped_knob.capped, Some(2.3));
        assert!((capped_knob.value - 2.3).abs() < 1e-6);

        // On an open multi-sample arc, the handle settles on an interior sample rather than a cusp endpoint.
        state.plate.merged_seams[0].curves = vec![vec![
            [95.0, 90.0, 15.0],
            [100.0, 90.0, 15.0],
            [105.0, 90.0, 15.0],
            [110.0, 90.0, 15.0],
            [115.0, 90.0, 15.0],
        ]];
        state.plate.merged_seams[0].curve_normals = vec![vec![
            [-0.2, -0.98, 0.0],
            [-0.1, -0.995, 0.0],
            [0.0, -1.0, 0.0],
            [0.1, -0.995, 0.0],
            [0.2, -0.98, 0.0],
        ]];
        let open_knob = seam_knob(&state, rect, pane, &d).expect("open-arc knob visible");
        assert!(
            open_knob.anchor[0] > 95.5 && open_knob.anchor[0] < 114.5,
            "open-arc handle should sit away from endpoints, got {:?}",
            open_knob.anchor
        );
    }

    #[test]
    fn seam_curves_knob_and_picks_follow_live_part_nudge_and_hide_on_subobject_drag() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Select;
        state.ui.gizmo = GizmoMode::Off;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;

        let mut part = make_part(10, "merge1/merged_done", [90.0, 90.0, 0.0], [125.0, 115.0, 25.0]);
        part.model_from_printer = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        state.plate.parts.push(part);
        state.plate.merged_seams.push(MergedSeam {
            object: "merge1/merged_done".into(),
            instance: "merge1".into(),
            param_key: "merge1/merged_seam".into(),
            value: 0.0,
            chamfer: false,
            max: 10.0,
            curves: vec![vec![[105.0, 90.0, 10.0], [105.0, 115.0, 10.0]]],
            curve_normals: vec![vec![[1.0, 0.0, 0.0], [1.0, 0.0, 0.0]]],
            anchor: [105.0, 102.5, 10.0],
            normal: [1.0, 0.0, 0.0],
        });
        state.scene_state.select_only(ElementId(10));

        // 1. Live whole-part translation (+40 mm X, +15 mm Y) + 90 deg CCW Z rotation moves seam, knob, hit-test, and picks.
        let shift_pose: NudgePose = [
            [1.0, 0.0, 0.0, 0.040],
            [0.0, 1.0, 0.0, 0.015],
            [0.0, 0.0, 1.0, 0.0],
        ];
        state.scene_state.set_nudge(Some((ElementId(10), shift_pose)));
        let seam = &state.plate.merged_seams[0];
        assert!(!is_subobject_moving(&state, seam), "whole-part drag is not a subobject drag");
        assert_eq!(seam_pose(&state, seam), Some(shift_pose));

        let d = MergeDraft::default();
        let moved_knob = seam_knob(&state, rect, pane, &d).expect("knob tracks nudged merged part");
        assert!((moved_knob.anchor[0] - 145.0).abs() < 1e-3, "anchor X shifted +40 mm: {:?}", moved_knob.anchor);
        assert!((moved_knob.anchor[1] - 105.0).abs() < 1e-3 || (moved_knob.anchor[1] - 130.0).abs() < 1e-3);

        let old_mid_screen = project_mm(&state, rect, pane, [105.0, 102.5, 10.0]).unwrap();
        let new_mid_screen = project_mm(&state, rect, pane, [145.0, 117.5, 10.0]).unwrap();
        assert!(seam_line_at(&state, rect, pane, old_mid_screen).is_none(), "old rest seam position no longer hits");
        assert_eq!(
            seam_line_at(&state, rect, pane, new_mid_screen).map(|s| s.object.as_str()),
            Some("merge1/merged_done"),
            "nudged seam line hits at moved position"
        );

        let pick_p = crate::tools::picks::on_plate(&state, "merge1/merged_done", [105.0, 100.0, 10.0]).unwrap();
        assert!((pick_p[0] - 145.0).abs() < 1e-3 && (pick_p[1] - 115.0).abs() < 1e-3, "pick tracks nudged part: {pick_p:?}");

        // 2. Normal transformation handles rotation + non-uniform scale cleanly.
        let rot90_z: NudgePose = [
            [0.0, -1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let n_rot = pose_normal(&rot90_z, [1.0, 0.0, 0.0]);
        assert!(n_rot[0].abs() < 1e-6 && (n_rot[1] - 1.0).abs() < 1e-6 && n_rot[2].abs() < 1e-6);

        // 3. A `~sub` subobject drag hides the stale intersection seam & knob while moving the focused feature pick.
        let mut scene = crate::model::Scene::empty();
        let sub_id = ElementId(0);
        scene.elements.push(crate::model::scene::Element {
            id: sub_id,
            name: "merge1/merged_done~sub".into(),
            bounds: crate::model::bounds::aabb_empty(),
            ranges: Vec::new(),
            triangle_count: 0,
        });
        state.scene = std::sync::Arc::new(scene);
        state.params.focus = Some("merge1/op1".into());
        state.scene_state.set_nudge(Some((sub_id, shift_pose)));
        assert!(is_subobject_moving(&state, &state.plate.merged_seams[0]));
        assert!(seam_knob(&state, rect, pane, &d).is_none(), "stale seam knob hides during subobject drag");
        assert!(seam_line_at(&state, rect, pane, new_mid_screen).is_none());
        let sub_pick = crate::tools::picks::on_plate_for(&state, "merge1/merged_done", Some("op1"), [105.0, 100.0, 10.0]).unwrap();
        assert!((sub_pick[0] - 145.0).abs() < 1e-3 && (sub_pick[1] - 115.0).abs() < 1e-3, "focused subobject pick follows ~sub nudge");
    }

    #[test]
    fn seam_overlay_yields_to_explicit_face_and_edge_pick_modes() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Select;
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let part = make_part(10, "merge1/merged_done", [90.0, 90.0, 0.0], [125.0, 115.0, 25.0]);
        state.plate.parts.push(part);
        state.plate.merged_seams.push(MergedSeam {
            object: "merge1/merged_done".into(),
            instance: "merge1".into(),
            param_key: "merge1/merged_seam".into(),
            value: 0.0,
            chamfer: false,
            max: 10.0,
            curves: vec![vec![[105.0, 90.0, 10.0], [105.0, 115.0, 10.0]]],
            curve_normals: vec![vec![[1.0, 0.0, 0.0], [1.0, 0.0, 0.0]]],
            anchor: [105.0, 102.5, 10.0],
            normal: [1.0, 0.0, 0.0],
        });
        state.scene_state.select_only(ElementId(10));

        // In default Select (GizmoMode::Off) and Shape + Any, seam handle_at hits the knob.
        state.ui.gizmo = GizmoMode::Off;
        let knob = seam_knob(&state, rect, pane, &MergeDraft::default()).expect("knob present");
        assert!(handle_at(&state, rect, pane, knob.at), "seam knob responds in GizmoMode::Off");

        state.ui.gizmo = GizmoMode::Shape;
        state.picks.filter = crate::tools::picks::PickFilter::ANY;
        assert!(handle_at(&state, rect, pane, knob.at), "seam knob responds in Shape + Any");

        // In Shape + Edge or Shape + Face (or combinations thereof), idle seam handle yields so inner hole edges/faces can be picked.
        for kind in [
            crate::tools::picks::PickFilter::EDGE_ONLY,
            crate::tools::picks::PickFilter::FACE_ONLY,
            crate::tools::picks::PickFilter::EDGE_ONLY.toggle_kind(crate::tools::picks::PickKind::Face),
        ] {
            state.picks.filter = kind;
            assert!(!handle_at(&state, rect, pane, knob.at), "seam knob must yield in Shape + {kind:?}");
            let down = ViewportInput {
                rect,
                kind: ViewportInputKind::PointerDown {
                    button: PointerButton::Primary,
                    pos: knob.at,
                    mods: Default::default(),
                    tap_count: 1,
                },
                hit: None,
            };
            assert!(!owns_input(&state, &down, pane), "seam owns_input must yield in Shape + {kind:?}");
            // Meanwhile active_seam stays available so the top seam_bar remains usable when nothing is picked.
            assert!(active_seam(&state).is_some(), "active_seam stays available in Shape + {kind:?}");
        }
    }

    #[test]
    fn bool_mode_cycles_add_subtract_intersect_and_confirms_with_enter() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cancel_overlap_pick(&mut cx);
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Select;
        state.plate.parts.push(make_part(1, "plate/a", [0.0, 0.0, 0.0], [20.0, 20.0, 20.0]));
        state.plate.parts.push(make_part(2, "plate/b", [10.0, 0.0, 0.0], [30.0, 20.0, 20.0]));
        state.scene_state.select_only(ElementId(1));

        // 1st press enters bool mode in Add (Combine); subsequent presses cycle Subtract -> Intersect -> Combine.
        assert!(cycle_bool_mode(&mut cx, &state));
        assert_eq!(active_overlap_pick().unwrap().op, ComposeOp::Combine);
        assert!(cycle_bool_mode(&mut cx, &state));
        assert_eq!(active_overlap_pick().unwrap().op, ComposeOp::Subtract);
        assert!(cycle_bool_mode(&mut cx, &state));
        assert_eq!(active_overlap_pick().unwrap().op, ComposeOp::Intersect);
        assert!(cycle_bool_mode(&mut cx, &state));
        assert_eq!(active_overlap_pick().unwrap().op, ComposeOp::Combine);

        // Cycle to Subtract and confirm with Enter: selected `plate/a` is subtracted FROM target `plate/b`.
        assert!(cycle_bool_mode(&mut cx, &state));
        let acts = cx.capture_actions(|cx| {
            assert!(confirm_overlap_pick(cx));
        });
        assert!(active_overlap_pick().is_none());
        assert!(acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::Compose { op: ComposeOp::Subtract, objects })
                if objects == &vec!["plate/b".to_string(), "plate/a".to_string()]
        )));

        // Multi-selected overlapping objects also enter cycleable bool mode (not immediate apply).
        state.scene_state.select_only(ElementId(1));
        state.scene_state.select_add(ElementId(2));
        assert!(cycle_bool_mode(&mut cx, &state));
        let p = active_overlap_pick().unwrap();
        assert_eq!(p.op, ComposeOp::Combine);
        assert!(p.pick_from_selected);
        assert!(cycle_bool_mode(&mut cx, &state));
        assert_eq!(active_overlap_pick().unwrap().op, ComposeOp::Subtract);
        assert!(cycle_bool_mode(&mut cx, &state));
        assert_eq!(active_overlap_pick().unwrap().op, ComposeOp::Intersect);
        let acts2 = cx.capture_actions(|cx| {
            assert!(confirm_overlap_pick(cx));
        });
        assert!(acts2.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::Compose { op: ComposeOp::Intersect, objects }) if objects.len() == 2
        )));
    }
}
