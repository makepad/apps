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

/// Transient UI state for intersection-seam bevel interaction (stored in `ToolSession`).
#[derive(Clone, Debug, Default)]
pub struct MergeDraft {
    pub drag: Option<SeamDrag>,
    pub hover: Option<SeamHover>,
}

/// Screen-space geometry of the active merged object's intersection bevel/chamfer handle.
#[derive(Clone, Debug)]
pub struct SeamKnob {
    pub object: String,
    pub instance: String,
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
}

pub fn draft() -> MergeDraft {
    session::with(|s| s.merge.clone())
}

fn edit(cx: &mut Cx, f: impl FnOnce(&mut MergeDraft)) {
    session::with(|s| f(&mut s.merge));
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Whether intersection-seam editing is active in the current viewport mode.
pub fn editing(state: &AppState) -> bool {
    state.ui.in_mode(PlateMode::Design)
        && !state.slice_blocks_edits()
        && state.tool == Tool::Select
        && matches!(state.ui.gizmo, GizmoMode::Off | GizmoMode::Shape)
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

fn pt_seg_dist(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let l2 = ab.x * ab.x + ab.y * ab.y;
    if l2 < 1e-9 {
        return (p - a).length();
    }
    let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / l2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

fn polyline_dist(pos: DVec2, pts: &[DVec2]) -> f64 {
    pts.windows(2)
        .map(|w| pt_seg_dist(pos, w[0], w[1]))
        .fold(f64::MAX, f64::min)
}

/// Compute screen-space bevel/chamfer handle geometry for the active (or dragged) merged seam.
pub fn seam_knob(state: &AppState, rect: Rect, pane: PaneId, d: &MergeDraft) -> Option<SeamKnob> {
    let seam = if let Some(drag) = &d.drag {
        state.plate.merged_seams.iter().find(|s| s.object == drag.object)?
    } else {
        active_seam(state)?
    };
    let rim = project_mm(state, rect, pane, seam.anchor)?;
    let tip = project_mm(
        state,
        rect,
        pane,
        [
            seam.anchor[0] + seam.normal[0],
            seam.anchor[1] + seam.normal[1],
            seam.anchor[2] + seam.normal[2],
        ],
    );
    let raw = tip.map(|t| t - rim).unwrap_or(dvec2(0.0, -3.0));
    let raw_len = raw.length();
    let (dir, per_mm) = if raw_len > 0.35 {
        (raw / raw_len, raw_len.clamp(2.0, 30.0))
    } else {
        (dvec2(0.0, -1.0), 3.0)
    };
    let (value, chamfer) = match &d.drag {
        Some(drag) if drag.object == seam.object => (drag.value, drag.chamfer),
        _ => (seam.value, seam.chamfer),
    };
    let at = rim + dir * SEAM_STANDOFF;
    Some(SeamKnob {
        object: seam.object.clone(),
        instance: seam.instance.clone(),
        at,
        rim,
        dir,
        per_mm,
        value,
        chamfer,
        max: seam.max,
    })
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

/// Nearest merged intersection seam line under `pos` (active selected merged part prioritized).
pub fn seam_line_at<'a>(state: &'a AppState, rect: Rect, pane: PaneId, pos: DVec2) -> Option<&'a MergedSeam> {
    if !editing(state) || state.plate.merged_seams.is_empty() {
        return None;
    }
    let active_obj = active_seam(state).map(|s| s.object.as_str());
    let mut best: Option<(&'a MergedSeam, bool, f64)> = None;
    for seam in &state.plate.merged_seams {
        let part_visible = state
            .plate
            .parts
            .iter()
            .find(|p| p.object == seam.object)
            .is_some_and(|p| !p.hidden);
        if !part_visible {
            continue;
        }
        let mut min_d = f64::MAX;
        for curve in &seam.curves {
            let screen_pts: Vec<DVec2> = curve.iter().filter_map(|&p| project_mm(state, rect, pane, p)).collect();
            if screen_pts.len() >= 2 {
                min_d = min_d.min(polyline_dist(pos, &screen_pts));
            }
        }
        if min_d <= LINE_REACH {
            let is_active = active_obj == Some(seam.object.as_str());
            let better = match best {
                None => true,
                Some((_, best_active, best_d)) => (is_active && !best_active) || (is_active == best_active && min_d < best_d),
            };
            if better {
                best = Some((seam, is_active, min_d));
            }
        }
    }
    best.map(|(s, _, _)| s)
}

fn drag_cursor(dir: DVec2) -> MouseCursor {
    if dir.x.abs() > dir.y.abs() {
        MouseCursor::EwResize
    } else {
        MouseCursor::NsResize
    }
}

/// True while hovering or dragging an intersection seam handle or line.
pub fn handle_busy() -> bool {
    session::with(|s| s.merge.drag.is_some() || s.merge.hover.is_some())
}

/// True when `pos` hits the active intersection bevel handle or active intersection seam line
/// (or a drag is in progress). Allows transform gizmos and shape handles to yield cleanly.
pub fn handle_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2) -> bool {
    if !editing(state) {
        return false;
    }
    let d = draft();
    if d.drag.is_some() {
        return true;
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

/// Whether the viewport input belongs to the merged intersection-seam tool (keeps navigator
/// orbit from stealing a seam bevel drag).
pub fn owns_input(state: &AppState, input: &ViewportInput, pane: PaneId) -> bool {
    if !editing(state) {
        return false;
    }
    let d = draft();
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
    let drag = SeamDrag {
        object: knob.object.clone(),
        instance: knob.instance.clone(),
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

/// Handle viewport pointer & keyboard events for intersection-seam selection and bevel/chamfer dragging.
pub fn handle(cx: &mut Cx, input: &ViewportInput, state: &AppState, pane: PaneId) -> Option<InputResponse> {
    if !editing(state) {
        let had = session::with(|s| s.merge.drag.take().is_some() | s.merge.hover.take().is_some());
        if had {
            cx.action(PartAction::SeamBevelPreview(None));
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
        }
        return None;
    }
    let d = draft();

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
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
            if let Some(knob) = seam_knob(state, input.rect, pane, &d) {
                if (knob.at - pos).length() <= KNOB_REACH {
                    return Some(start_drag(cx, &knob, pos));
                }
            }
            if let Some(seam) = seam_line_at(state, input.rect, pane, pos) {
                // If already selected, grabbing the intersection line itself starts a bevel/chamfer drag!
                if let Some(knob) = seam_knob(state, input.rect, pane, &d).filter(|k| k.object == seam.object) {
                    return Some(start_drag(cx, &knob, pos));
                }
                // Otherwise select this merged part so its intersection handle & context bar show immediately.
                if let Some(el) = state.plate.parts.iter().find(|p| p.object == seam.object).and_then(|p| p.element) {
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
            anchor: [105.0, 102.5, 20.0],
            normal: [0.707, 0.0, 0.707],
        });

        // Unselected: no active knob yet, but seam line hit-test finds the merged object.
        let d = MergeDraft::default();
        assert!(seam_knob(&state, rect, pane, &d).is_none());
        let p_mid = project_mm(&state, rect, pane, [105.0, 102.5, 20.0]).unwrap();
        assert_eq!(seam_line_at(&state, rect, pane, p_mid).map(|s| s.object.as_str()), Some("merge1/merged_done"));

        // Selected: bevel diamond knob stands cleanly off the seam along its outward bisector.
        state.scene_state.select_only(ElementId(10));
        let knob = seam_knob(&state, rect, pane, &d).expect("selected merged part exposes seam bevel knob");
        assert!((knob.at - knob.rim).length() > 15.0);
        assert!(handle_at(&state, rect, pane, knob.at));
        assert!(handle_at(&state, rect, pane, p_mid));

        // Bidirectional sign convention: + = round fillet, - = chamfer, deadzone near 0 preserves style.
        assert_eq!(bevel_from_signed(2.44, 10.0, false), (2.4, false));
        assert_eq!(bevel_from_signed(-1.76, 10.0, false), (1.8, true));
        assert_eq!(bevel_from_signed(0.05, 10.0, true), (0.0, true));
    }
}
