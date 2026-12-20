//! Post-operation `Tab` numeric adjustment overlay & gesture handoff for 3D viewport interactions.
//!
//! After any interactive 3D viewport operation commits (rotating, moving, scaling, extruding,
//! beveling, pulling, offsetting, arraying, cutting edge loops, placing primitives/shapes,
//! posing joints, slicing section planes, resizing test print cubes, adjusting force loads, etc.),
//! pressing `Tab` opens floating [`DimInput`] pill(s) beside the operation's 3D anchor so the user
//! can type exact numeric adjustments (with arithmetic expressions and arrow nudging), previewing
//! live and amending the committed operation in place as a single undo step.

use crate::api::*;
use crate::tools::array::{ArrayKind, ArrayParams};
use crate::tools::dim_input::{DimInput, DimPill};
use crate::tools::session::SectionHandle;
use makepad_widgets_core::*;
use std::cell::RefCell;

/// Action emitted by the post-operation `Tab` floating numeric editor to `App`.
#[derive(Clone, Debug)]
pub enum PostOpAction {
    /// User pressed `Tab` outside active creation text entry; `App` should open a post-op
    /// numeric editor for the active interactive mode or most recent committed 3D operation.
    RequestOpen,
    /// User edited or nudged a field value while the post-op editor is open (live preview).
    Preview(Vec<f64>),
    /// User confirmed the adjusted values (`Enter`, or click-outside after editing).
    Commit(Vec<f64>),
    /// User cancelled (`Escape`, or click-outside without edits) — restore committed state.
    Cancel,
}

/// Which transform a sketch-backed solid underwent via `FabPartGizmo` (`PartAction::SketchMove`).
#[derive(Clone, Debug)]
pub enum SketchSolidTransformOp {
    Move { delta: [f64; 3], axis_focus: usize, allow_z: bool },
    RotateZ { deg: f64, pivot: [f64; 2] },
    Tilt { axis: u8, deg: f64, pivot: [f64; 3] },
    Scale { factor: [f64; 3], uniform: bool, axis_focus: usize, pivot: [f64; 2] },
}

/// Which parametric grip was dragged on a 2D shape in `sketch.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchGripKind {
    Corner,
    Rounding,
    Radius,
    RadiusX,
    Inner,
    ArcStart,
    ArcEnd,
    Height,
}

/// Which direct spline/vertex transform was committed via `sketch::finish`.
#[derive(Clone, Debug)]
pub enum SketchDirectOp {
    Move { delta: [f64; 3], axis_focus: usize, allow_z: bool },
    Rotate { deg: f64 },
    Tilt { axis: u8, deg: f64, origin_3d: [f64; 3], axis_vec: [f64; 3] },
    Scale { factor: [f64; 2], uniform: bool, axis_focus: usize },
    VertexTangent { point_index: usize, turn_deg: f64, softness: f64, focus_softness: bool },
}

/// Targets of a committed Pattern / Array operation.
#[derive(Clone, Debug)]
pub enum ArrayTargets {
    Objects(Vec<String>),
    Splines { instance: String, splines: Vec<String>, plane: Option<SketchPlane>, z: f64 },
}

/// Kinematic Pose gesture details for Tab post-adjustment.
#[derive(Clone, Debug)]
pub enum PoseGestureKind {
    Scalar { joint: usize, label: String, unit: &'static str, value: f64, min: f64, max: f64 },
    Ball { joint: usize, label: String, angles: [f64; 3], cone_deg: f64 },
}

/// Test print cube gizmo gesture details for Tab post-adjustment.
#[derive(Clone, Debug)]
pub enum TestCubeOp {
    Move { delta: [f64; 3], axis_focus: usize },
    RotateZ { deg: f64 },
    FaceResize { axis: usize, sign: f64, size_mm: f64 },
}

/// Pre-commit gesture metadata staged by shell viewport tools right before emitting their commit
/// action, so `App` captures the exact pre-drag baseline and anchor for post-operation `Tab`.
#[derive(Clone, Debug)]
pub enum GestureHint {
    PartMove {
        object: String,
        element: ElementId,
        base_origin: [f64; 2],
        base_z: Option<f64>,
        base_rotate: f64,
        delta: [f64; 3],
        axis_focus: usize,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    PartRotateZ {
        object: String,
        element: ElementId,
        base_origin: [f64; 2],
        base_z: Option<f64>,
        base_rotate: f64,
        pivot: [f64; 2],
        deg: f64,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    PartTilt {
        object: String,
        element: ElementId,
        axis: usize,
        deg: f64,
        pivot: [f64; 3],
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    PartScale {
        object: String,
        element: ElementId,
        base_scale: [f64; 3],
        factor: [f64; 3],
        uniform: bool,
        axis_focus: usize,
        pivot_mm: [f64; 3],
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    SketchSolidTransform {
        instance: String,
        object: String,
        element: ElementId,
        base_splines: Vec<SketchSpline>,
        base_make: Option<(String, SketchMake)>,
        base_placement: crate::model::state::Pose,
        op: SketchSolidTransformOp,
        pivot_mm: [f64; 3],
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    SketchGrip {
        instance: String,
        base: SketchSpline,
        shape: SketchShape,
        grip: SketchGripKind,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    SketchDirectEdit {
        instance: String,
        base_splines: Vec<SketchSpline>,
        picked_points: Vec<usize>,
        mid: [f64; 2],
        op: SketchDirectOp,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    SketchOffset {
        instance: String,
        base_splines: Vec<SketchSpline>,
        dist: f64,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    FaceInset {
        instance: String,
        face: crate::tools::face_inset::InsetFace,
        inset: f64,
        max_inset: f64,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    SketchBridge {
        instance: String,
        spline_a: SketchSpline,
        spline_b: SketchSpline,
        op: crate::tools::curve_ops::BridgeOp,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    Array {
        kind: ArrayKind,
        params: ArrayParams,
        targets: ArrayTargets,
        pivot: [f64; 3],
        full_copy: bool,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    Pose {
        kind: PoseGestureKind,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    Section {
        handle: SectionHandle,
        offset_mm: f64,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    TestCube {
        name: String,
        start_center: [f64; 3],
        start_size: [f64; 3],
        start_turn: [f64; 3],
        pose: Option<[f64; 3]>,
        op: TestCubeOp,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    ForceLoad {
        index: usize,
        kind: ForceKind,
        value: [f64; 3],
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
    ParamHandle {
        object: String,
        key: String,
        label: String,
        unit: &'static str,
        min: f64,
        max: f64,
        integer: bool,
        precision: u8,
        point_index: Option<usize>,
        anchor_mm: [f64; 3],
        pane: PaneId,
    },
}

/// Active floating numeric editor specification displayed by `FabToolOverlay`.
#[derive(Clone, Debug)]
pub struct PostOpSpec {
    pub title: String,
    pub anchor_mm: [f64; 3],
    pub input: DimInput,
    pub pane: PaneId,
}

#[derive(Default)]
struct PostOpState {
    staged_gesture: Option<GestureHint>,
    active: Option<PostOpSpec>,
    pill_rects: Vec<Rect>,
}

thread_local! {
    static STATE: RefCell<PostOpState> = RefCell::new(PostOpState::default());
}

/// Stage gesture metadata right before emitting a commit action from a viewport tool.
pub fn stage_gesture(hint: GestureHint) {
    STATE.with(|s| s.borrow_mut().staged_gesture = Some(hint));
}

/// Take the most recently staged gesture metadata (called synchronously by `App` when handling the
/// corresponding commit action).
pub fn take_gesture() -> Option<GestureHint> {
    STATE.with(|s| s.borrow_mut().staged_gesture.take())
}

/// Clear any unconsumed staged gesture metadata.
pub fn clear_staged_gesture() {
    STATE.with(|s| s.borrow_mut().staged_gesture = None);
}

/// Open the floating post-operation numeric editor with `spec`.
pub fn open(cx: &mut Cx, spec: PostOpSpec) {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.active = Some(spec);
        st.pill_rects.clear();
    });
    crate::tools::sync_creation_ime(cx);
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Close the floating post-operation numeric editor without emitting actions.
pub fn close(cx: &mut Cx) {
    let was = STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.pill_rects.clear();
        st.active.take().is_some()
    });
    if was {
        crate::tools::sync_creation_ime(cx);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
}

/// True while the post-operation `Tab` floating numeric editor is open.
pub fn active() -> bool {
    STATE.with(|s| s.borrow().active.is_some())
}

/// The pane the active post-op editor belongs to, if any.
pub fn active_pane() -> Option<PaneId> {
    STATE.with(|s| s.borrow().active.as_ref().map(|a| a.pane))
}

/// Store rendered pill screen rects so clicking a pill switches focus to that field.
pub fn set_pill_rects(rects: Vec<Rect>) {
    STATE.with(|s| s.borrow_mut().pill_rects = rects);
}

/// Build floating [`DimPill`] descriptors + hint line for `FabToolOverlay::draw_dim_pills`.
pub fn overlay_pills(pane: PaneId, proj: &ViewProjector, rect: Rect) -> Option<(String, Vec<DimPill>)> {
    STATE.with(|s| {
        let st = s.borrow();
        let spec = st.active.as_ref()?;
        if spec.pane != pane || spec.input.fields.is_empty() {
            return None;
        }
        let world_m = vec3(
            (spec.anchor_mm[0] * 0.001) as f32,
            (spec.anchor_mm[1] * 0.001) as f32,
            (spec.anchor_mm[2] * 0.001) as f32,
        );
        let center = proj
            .project(world_m)
            .unwrap_or_else(|| dvec2(rect.pos.x + rect.size.x * 0.5, rect.pos.y + rect.size.y * 0.42));
        let n = spec.input.fields.len();
        let base_y = center.y - 34.0 - (n.saturating_sub(1) as f64) * 14.0;
        let pills: Vec<DimPill> = spec
            .input
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| DimPill {
                anchor: dvec2(center.x, base_y + i as f64 * 28.0),
                label: f.label.clone(),
                text: f.text.clone(),
                unit: f.unit,
                active: i == spec.input.focus,
                selected_all: i == spec.input.focus && spec.input.replace_on_type,
                invalid: f.is_invalid(),
            })
            .collect();
        let hint = if n > 1 {
            format!("{} · Tab next · ↑↓ nudge · Enter apply · Esc cancel", spec.title)
        } else {
            format!("{} · ↑↓ nudge · Enter apply · Esc cancel", spec.title)
        };
        Some((hint, pills))
    })
}

/// Handle a key event while the post-op editor is active.
/// Returns `true` when the key was consumed.
pub fn handle_key_event(
    cx: &mut Cx,
    key: KeyCode,
    mods: KeyModifiers,
    repeat: bool,
    allow_char_keys: bool,
) -> bool {
    if !active() {
        return false;
    }
    match key {
        KeyCode::Tab if !mods.control && !mods.logo && !mods.alt => {
            if !repeat {
                STATE.with(|s| {
                    if let Some(spec) = &mut s.borrow_mut().active {
                        spec.input.focus_next(mods.shift);
                    }
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            }
            true
        }
        KeyCode::ReturnKey | KeyCode::NumpadEnter if !mods.control && !mods.logo && !mods.alt => {
            if !repeat {
                let vals = STATE.with(|s| {
                    let mut st = s.borrow_mut();
                    st.pill_rects.clear();
                    st.active.take().map(|mut spec| {
                        spec.input.finalize();
                        spec.input.values()
                    })
                });
                crate::tools::sync_creation_ime(cx);
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
                if let Some(vals) = vals {
                    cx.action(PostOpAction::Commit(vals));
                }
            }
            true
        }
        KeyCode::Escape => {
            if !repeat {
                close(cx);
                cx.action(PostOpAction::Cancel);
            }
            true
        }
        KeyCode::Backspace if !mods.control && !mods.logo && !mods.alt => {
            let preview = STATE.with(|s| {
                let mut st = s.borrow_mut();
                let spec = st.active.as_mut()?;
                let changed = spec.input.backspace();
                let valid = spec.input.fields.get(spec.input.focus).is_some_and(|f| !f.is_invalid() && !f.text.trim().is_empty());
                (changed && valid).then(|| spec.input.values())
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            if let Some(vals) = preview {
                cx.action(PostOpAction::Preview(vals));
            }
            true
        }
        KeyCode::KeyA if (mods.logo || mods.control) && !mods.alt => {
            STATE.with(|s| {
                if let Some(spec) = &mut s.borrow_mut().active {
                    spec.input.select_all();
                }
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            true
        }
        KeyCode::ArrowUp | KeyCode::ArrowDown if !mods.control && !mods.logo => {
            let sign = if key == KeyCode::ArrowUp { 1.0 } else { -1.0 };
            let preview = STATE.with(|s| {
                let mut st = s.borrow_mut();
                let spec = st.active.as_mut()?;
                spec.input.nudge(sign, mods).then(|| spec.input.values())
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            if let Some(vals) = preview {
                cx.action(PostOpAction::Preview(vals));
            }
            true
        }
        _ => {
            if allow_char_keys {
                let preview = STATE.with(|s| {
                    let mut st = s.borrow_mut();
                    let spec = st.active.as_mut()?;
                    let changed = spec.input.push_key(key, mods);
                    let valid = spec.input.fields.get(spec.input.focus).is_some_and(|f| !f.is_invalid());
                    (changed && valid).then(|| spec.input.values())
                });
                if preview.is_some() {
                    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
                    if let Some(vals) = preview {
                        cx.action(PostOpAction::Preview(vals));
                    }
                    return true;
                }
            }
            // Consume bare typing keys so viewport hotkeys (G/R/S/E/B/1..6/etc.) do not fire
            // while entering numbers, while letting Cmd/Ctrl shortcuts pass through.
            !mods.control && !mods.logo && !mods.alt
        }
    }
}

/// Handle OS `Event::TextInput` while the post-op editor is active.
pub fn handle_text_input(cx: &mut Cx, text: &str) -> bool {
    if !active() {
        return false;
    }
    let preview = STATE.with(|s| {
        let mut st = s.borrow_mut();
        let spec = st.active.as_mut()?;
        let changed = spec.input.push_str(text);
        let valid = spec.input.fields.get(spec.input.focus).is_some_and(|f| !f.is_invalid());
        (changed && valid).then(|| spec.input.values())
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    if let Some(vals) = preview {
        cx.action(PostOpAction::Preview(vals));
    }
    true
}

/// Handle a primary viewport click while the post-op editor is open:
/// - clicking one of the floating pills focuses that field and consumes the click;
/// - clicking outside commits if any field was edited (consuming the click so the viewport
///   doesn't simultaneously start another gesture), or quietly dismisses without consuming if untouched.
pub fn handle_pointer_down(cx: &mut Cx, pos: DVec2) -> bool {
    enum ClickResult {
        None,
        Focused,
        Commit(Vec<f64>),
        Cancel,
    }
    let res = STATE.with(|s| {
        let mut st = s.borrow_mut();
        if st.active.is_none() {
            return ClickResult::None;
        }
        if let Some(idx) = st.pill_rects.iter().position(|r| r.contains(pos)) {
            if let Some(spec) = &mut st.active {
                spec.input.focus_index(idx);
            }
            return ClickResult::Focused;
        }
        st.pill_rects.clear();
        let mut spec = st.active.take().unwrap();
        if spec.input.any_edited() {
            spec.input.finalize();
            ClickResult::Commit(spec.input.values())
        } else {
            ClickResult::Cancel
        }
    });
    match res {
        ClickResult::None => false,
        ClickResult::Focused => {
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            true
        }
        ClickResult::Commit(vals) => {
            crate::tools::sync_creation_ime(cx);
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            cx.action(PostOpAction::Commit(vals));
            true
        }
        ClickResult::Cancel => {
            crate::tools::sync_creation_ime(cx);
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            cx.action(PostOpAction::Cancel);
            false
        }
    }
}

/// Commit (when any field was edited) or quietly cancel (when untouched) on focus blur
/// (e.g. window lost focus or secondary/middle click outside the floating pills).
/// Returns `true` when an active post-op editor was dismissed.
pub fn commit_or_cancel_on_blur(cx: &mut Cx) -> bool {
    let action = STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.pill_rects.clear();
        let mut spec = st.active.take()?;
        if spec.input.any_edited() {
            spec.input.finalize();
            Some(PostOpAction::Commit(spec.input.values()))
        } else {
            Some(PostOpAction::Cancel)
        }
    });
    let Some(action) = action else {
        return false;
    };
    crate::tools::sync_creation_ime(cx);
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    cx.action(action);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::dim_input::DimField;

    #[test]
    fn post_op_dim_cycles_fields_evaluates_math_nudges_and_commits() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        open(
            &mut cx,
            PostOpSpec {
                title: "Move".into(),
                anchor_mm: [10.0, 20.0, 0.0],
                input: DimInput::with_focus(
                    vec![
                        DimField::mm("dX", 12.3, -1000.0, 1000.0),
                        DimField::mm("dY", 0.0, -1000.0, 1000.0),
                        DimField::mm("dZ", 5.0, -1000.0, 1000.0),
                    ],
                    0,
                ),
                pane: PaneId::PLATE_ZERO,
            },
        );
        assert!(active());

        // Typing replaces initial value and emits Preview.
        let acts = cx.capture_actions(|cx| {
            assert!(handle_text_input(cx, "50/2"));
        });
        assert!(acts.iter().any(|a| matches!(
            a.downcast_ref::<PostOpAction>(),
            Some(PostOpAction::Preview(v)) if (v[0] - 25.0).abs() < 1e-6 && v[1].abs() < 1e-6 && (v[2] - 5.0).abs() < 1e-6
        )));

        // Tab advances focus to dY; ArrowUp nudges it to 1.0.
        let _ = cx.capture_actions(|cx| {
            assert!(handle_key_event(cx, KeyCode::Tab, KeyModifiers::default(), false, false));
        });
        let acts = cx.capture_actions(|cx| {
            assert!(handle_key_event(cx, KeyCode::ArrowUp, KeyModifiers::default(), false, false));
        });
        assert!(acts.iter().any(|a| matches!(
            a.downcast_ref::<PostOpAction>(),
            Some(PostOpAction::Preview(v)) if (v[0] - 25.0).abs() < 1e-6 && (v[1] - 1.0).abs() < 1e-6
        )));

        // Enter commits finalized values and closes.
        let acts = cx.capture_actions(|cx| {
            assert!(handle_key_event(cx, KeyCode::ReturnKey, KeyModifiers::default(), false, false));
        });
        assert!(!active());
        assert!(acts.iter().any(|a| matches!(
            a.downcast_ref::<PostOpAction>(),
            Some(PostOpAction::Commit(v)) if (v[0] - 25.0).abs() < 1e-6 && (v[1] - 1.0).abs() < 1e-6 && (v[2] - 5.0).abs() < 1e-6
        )));
    }

    #[test]
    fn post_op_escape_cancels_and_click_pill_focuses() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        open(
            &mut cx,
            PostOpSpec {
                title: "Rotate".into(),
                anchor_mm: [0.0, 0.0, 10.0],
                input: DimInput::new(vec![
                    DimField::deg("Angle", 32.4, -360.0, 360.0),
                    DimField::factor("Scale", 1.25, 0.05, 20.0),
                ]),
                pane: PaneId::PLATE_ZERO,
            },
        );
        set_pill_rects(vec![
            Rect { pos: dvec2(100.0, 100.0), size: dvec2(90.0, 24.0) },
            Rect { pos: dvec2(100.0, 128.0), size: dvec2(90.0, 24.0) },
        ]);
        // Clicking pill 1 switches focus to field 1 and consumes click.
        assert!(handle_pointer_down(&mut cx, dvec2(120.0, 136.0)));
        assert!(active());
        let acts = cx.capture_actions(|cx| {
            assert!(handle_text_input(cx, "2.5"));
        });
        assert!(acts.iter().any(|a| matches!(
            a.downcast_ref::<PostOpAction>(),
            Some(PostOpAction::Preview(v)) if (v[0] - 32.4).abs() < 1e-6 && (v[1] - 2.5).abs() < 1e-6
        )));

        // Escape cancels cleanly and closes.
        let acts = cx.capture_actions(|cx| {
            assert!(handle_key_event(cx, KeyCode::Escape, KeyModifiers::default(), false, false));
        });
        assert!(!active());
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<PostOpAction>(), Some(PostOpAction::Cancel))));
    }

    #[test]
    fn post_op_focus_blur_commits_edited_value_and_cancels_untouched() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        // 1. Clicking outside or blurring after typing commits the adjusted value.
        open(
            &mut cx,
            PostOpSpec {
                title: "Rotate Z".into(),
                anchor_mm: [0.0, 0.0, 10.0],
                input: DimInput::new(vec![DimField::deg("Angle", 18.5, -360.0, 360.0)]),
                pane: PaneId::PLATE_ZERO,
            },
        );
        set_pill_rects(vec![Rect { pos: dvec2(100.0, 100.0), size: dvec2(90.0, 24.0) }]);
        let _ = cx.capture_actions(|cx| {
            assert!(handle_text_input(cx, "90"));
        });
        let click_outside = cx.capture_actions(|cx| {
            assert!(handle_pointer_down(cx, dvec2(10.0, 10.0)));
        });
        assert!(!active());
        assert!(click_outside.iter().any(|a| matches!(
            a.downcast_ref::<PostOpAction>(),
            Some(PostOpAction::Commit(v)) if (v[0] - 90.0).abs() < 1e-6
        )));

        // 2. Window blur after arrow nudge commits.
        open(
            &mut cx,
            PostOpSpec {
                title: "Scale".into(),
                anchor_mm: [0.0, 0.0, 10.0],
                input: DimInput::new(vec![DimField::factor("Scale", 1.5, 0.02, 50.0)]),
                pane: PaneId::PLATE_ZERO,
            },
        );
        let _ = cx.capture_actions(|cx| {
            assert!(handle_key_event(cx, KeyCode::ArrowUp, KeyModifiers::default(), false, false));
        });
        let blur_acts = cx.capture_actions(|cx| {
            assert!(commit_or_cancel_on_blur(cx));
        });
        assert!(!active());
        assert!(blur_acts.iter().any(|a| matches!(
            a.downcast_ref::<PostOpAction>(),
            Some(PostOpAction::Commit(v)) if (v[0] - 1.6).abs() < 1e-6
        )));

        // 3. Blurring without editing cancels cleanly.
        open(
            &mut cx,
            PostOpSpec {
                title: "Move".into(),
                anchor_mm: [0.0, 0.0, 10.0],
                input: DimInput::new(vec![DimField::mm("ΔX", 10.0, -2000.0, 2000.0)]),
                pane: PaneId::PLATE_ZERO,
            },
        );
        let untouched = cx.capture_actions(|cx| {
            assert!(commit_or_cancel_on_blur(cx));
        });
        assert!(!active());
        assert!(untouched.iter().any(|a| matches!(a.downcast_ref::<PostOpAction>(), Some(PostOpAction::Cancel))));
    }
}
