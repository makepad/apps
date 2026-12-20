//! App-level post-operation `Tab` numeric adjustment controller.
//!
//! Tracks the most recent committed 3D viewport operation together with its pre-operation model
//! snapshot (`BaseSnapshot`) and `undo_seq`. When the user presses `Tab`, opens floating
//! [`DimInput`] pill(s) in the viewport (`fab::tools::post_op`), drives live previews as numbers
//! or arithmetic expressions are typed/nudged, and amends the top undo step in place (`Job::Amend`)
//! on confirm so the gesture plus any number of `Tab` refinements stay a single undo step and
//! never compound relative transforms or duplicate created geometry.

use crate::model_host;
use crate::round::RoundSnapshot;
use crate::{merge, param_view, plate_edit, project, shape_edit, App};
use fab::api::*;
use fab::model::state::Pose;
use fab::model::ElementId;
use fab::params::ParamValue;
use fab::tools::array::{self, ArrayKind, ArrayParams};
use fab::tools::curve_ops::{self, BridgeCommit, BridgeOp};
use fab::tools::dim_input::{DimField, DimInput};
use fab::tools::post_op::{
    self as ui_post_op, ArrayTargets, GestureHint, PoseGestureKind, PostOpAction, PostOpSpec,
    SketchDirectOp, SketchGripKind, SketchSolidTransformOp, TestCubeOp,
};
use fab::tools::session::SectionHandle;
use makepad_widgets::*;
use std::sync::Arc;

/// Snapshot of the committed model state immediately *before* an amendable operation executed.
#[derive(Clone)]
pub(crate) struct BaseSnapshot {
    pub compiled: Arc<fab_model::program::Compiled>,
    pub params: Arc<Vec<fab_model::params::PartParams>>,
    pub evaluated: Arc<fab_model::eval::Evaluated>,
    pub modeling: bool,
    pub bed_id: u64,
}

/// Which 3D viewport operation can be numerically adjusted via `Tab`.
#[derive(Clone)]
pub(crate) enum LastOpKind {
    PartMove {
        object: String,
        element: ElementId,
        base_origin: [f64; 2],
        base_z: Option<f64>,
        base_rotate: f64,
        delta: [f64; 3],
        axis_focus: usize,
    },
    PartRotateZ {
        object: String,
        element: ElementId,
        base_origin: [f64; 2],
        base_z: Option<f64>,
        base_rotate: f64,
        pivot: [f64; 2],
        deg: f64,
    },
    PartTilt {
        object: String,
        element: ElementId,
        axis: u8,
        deg: f64,
        pivot: [f64; 3],
    },
    PartScale {
        object: String,
        element: ElementId,
        base_scale: [f64; 3],
        factor: [f64; 3],
        uniform: bool,
        axis_focus: usize,
        pivot_mm: [f64; 3],
    },
    SketchSolidTransform {
        instance: String,
        object: String,
        element: ElementId,
        base_splines: Vec<SketchSpline>,
        base_make: Option<(String, SketchMake)>,
        base_placement: Pose,
        op: SketchSolidTransformOp,
        pivot_mm: [f64; 3],
    },
    FeaturePlace {
        object: String,
        feature: String,
        gesture: fab_model::params::Gesture,
        pivot: Option<[f64; 3]>,
    },
    FaceTransform {
        object: String,
        picks: Vec<String>,
        pre_picks: Vec<fab_ai::picks::Pick>,
        label: String,
        origin: [f64; 3],
        frame: [[f64; 3]; 3],
        op: FaceTransformOp,
    },
    AddPrimitive {
        kind: PrimitiveKind,
        at: [f64; 2],
        z: f64,
        size: PrimitiveSize,
        plane: Option<SketchPlane>,
    },
    SketchAdd {
        instance: String,
        section: SketchSection,
    },
    SketchGrip {
        instance: String,
        base_spline: SketchSpline,
        shape: SketchShape,
        grip: SketchGripKind,
    },
    SketchDirectEdit {
        instance: String,
        base_splines: Vec<SketchSpline>,
        picked_points: Vec<usize>,
        mid: [f64; 2],
        op: SketchDirectOp,
    },
    SketchOffset {
        instance: String,
        base_splines: Vec<SketchSpline>,
        dist: f64,
    },
    FaceInset {
        instance: String,
        face: fab::tools::face_inset::InsetFace,
        inset: f64,
        max_inset: f64,
    },
    SketchBridge {
        spline_a: SketchSpline,
        spline_b: SketchSpline,
        op: BridgeOp,
    },
    SketchEdgeLoopCut {
        instance: String,
        name: String,
        axis: EdgeLoopAxis,
        cuts: usize,
    },
    SketchMake {
        instance: String,
        make: SketchMake,
    },
    SketchRemake {
        instance: String,
        name: String,
        old_make: Option<SketchMake>,
        make: SketchMake,
    },
    SketchSurfaceExtrude {
        splines: Vec<(String, String)>,
        target: String,
        height: f64,
    },
    SketchProjectExtrude {
        instance: String,
        spline: String,
        target: String,
        dir: [f64; 3],
        height: f64,
        conformal: bool,
    },
    RoundCommand(RoundSnapshot),
    SeamBevel {
        instance: String,
        value: f64,
        chamfer: bool,
        max: f64,
    },
    ParamHandle {
        key: String,
        label: String,
        unit: &'static str,
        min: f64,
        max: f64,
        integer: bool,
        precision: u8,
        point_index: Option<usize>,
        value: ParamValue,
    },
    Array {
        kind: ArrayKind,
        params: ArrayParams,
        targets: ArrayTargets,
        pivot: [f64; 3],
        full_copy: bool,
    },
    Pose {
        kind: PoseGestureKind,
    },
    Section {
        handle: SectionHandle,
        offset_mm: f64,
    },
    TestCube {
        name: String,
        start_center: [f64; 3],
        start_size: [f64; 3],
        start_turn: [f64; 3],
        pose: Option<[f64; 3]>,
        op: TestCubeOp,
    },
    ForceLoad {
        object: String,
        index: usize,
        kind: ForceKind,
        value: [f64; 3],
        frame: Option<[[f64; 4]; 3]>,
    },
    BedAreaOp {
        no_trees: bool,
        object: Option<String>,
        area: BedArea,
        z: f64,
    },
}

#[derive(Clone)]
pub(crate) struct LastOp {
    pub undo_seq: Option<u64>,
    pub kind: LastOpKind,
    pub anchor_mm: [f64; 3],
    pub pane: PaneId,
    pub base: Option<BaseSnapshot>,
}

struct PendingLastOp {
    job_id: u64,
    kind: LastOpKind,
    anchor_mm: [f64; 3],
    pane: PaneId,
    base: Option<BaseSnapshot>,
}

#[derive(Clone)]
enum OpenSession {
    LastOp,
    LiveArray { saved: ArrayParams },
}

/// Owns the post-operation `Tab` adjustment lifecycle on `App`.
#[derive(Default)]
pub(crate) struct PostOpController {
    pending: Option<PendingLastOp>,
    last: Option<LastOp>,
    open: Option<OpenSession>,
    /// If the user hits `Tab` while the initial commit job is still in flight, open as soon as it lands.
    open_when_ready: bool,
    /// Active `Job::Amend` in flight: `(job_id, updated_kind, sync_round_key_value)`.
    active_amend: Option<(u64, LastOpKind, Option<(String, f64)>)>,
    /// True while a GPU nudge preview is applied on `SceneState::nudge`.
    nudge_active: bool,
    /// True while a worker base-preview is showing on screen.
    worker_preview_active: bool,
}

impl PostOpController {
    /// Record an in-flight model commit job so once `HostAction::Done` arrives with `ok == true`
    /// it becomes the active `Tab`-adjustable `LastOp`.
    pub(crate) fn stage_pending(
        &mut self,
        job_id: u64,
        kind: LastOpKind,
        anchor_mm: [f64; 3],
        pane: PaneId,
        base: Option<BaseSnapshot>,
    ) {
        self.open_when_ready = false;
        self.pending = Some(PendingLastOp { job_id, kind, anchor_mm, pane, base });
    }

    /// Record an immediate non-model operation (Pose joint drag, Section plane drag) as `LastOp`.
    pub(crate) fn set_immediate(
        &mut self,
        kind: LastOpKind,
        anchor_mm: [f64; 3],
        pane: PaneId,
        undo_seq: Option<u64>,
    ) {
        self.pending = None;
        self.open_when_ready = false;
        self.last = Some(LastOp { undo_seq, kind, anchor_mm, pane, base: None });
    }

    /// Clear all post-op state and close any floating pill overlay.
    pub(crate) fn invalidate(&mut self, cx: &mut Cx) {
        self.pending = None;
        self.last = None;
        self.open = None;
        self.open_when_ready = false;
        self.active_amend = None;
        self.nudge_active = false;
        self.worker_preview_active = false;
        ui_post_op::close(cx);
    }
}

fn round3(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

fn wrap_deg_180(mut d: f64) -> f64 {
    while d > 180.0 {
        d -= 360.0;
    }
    while d <= -180.0 {
        d += 360.0;
    }
    d
}

fn pose_translate_mm(delta_mm: [f64; 3]) -> Pose {
    [
        [1.0, 0.0, 0.0, (delta_mm[0] / 1000.0) as f32],
        [0.0, 1.0, 0.0, (delta_mm[1] / 1000.0) as f32],
        [0.0, 0.0, 1.0, (delta_mm[2] / 1000.0) as f32],
    ]
}

fn pose_rotate_z_about_mm(pivot_xy: [f64; 2], deg: f64) -> Pose {
    let (s, c) = (deg.to_radians().sin() as f32, deg.to_radians().cos() as f32);
    let px = (pivot_xy[0] / 1000.0) as f32;
    let py = (pivot_xy[1] / 1000.0) as f32;
    [
        [c, -s, 0.0, px - (c * px - s * py)],
        [s, c, 0.0, py - (s * px + c * py)],
        [0.0, 0.0, 1.0, 0.0],
    ]
}

fn pose_scale_about_mm(pivot_mm: [f64; 3], factor: [f64; 3]) -> Pose {
    let px = (pivot_mm[0] / 1000.0) as f32;
    let py = (pivot_mm[1] / 1000.0) as f32;
    let pz = (pivot_mm[2] / 1000.0) as f32;
    let sx = factor[0] as f32;
    let sy = factor[1] as f32;
    let sz = factor[2] as f32;
    [
        [sx, 0.0, 0.0, px * (1.0 - sx)],
        [0.0, sy, 0.0, py * (1.0 - sy)],
        [0.0, 0.0, sz, pz * (1.0 - sz)],
    ]
}

fn build_spec(op: &LastOp) -> Option<PostOpSpec> {
    let (title, fields, focus) = kind_fields(&op.kind)?;
    if fields.is_empty() {
        return None;
    }
    Some(PostOpSpec {
        title,
        anchor_mm: op.anchor_mm,
        input: DimInput::with_focus(fields, focus),
        pane: op.pane,
    })
}

/// Build `(title, fields, initial_focus_index)` for any `LastOpKind`.
pub(crate) fn kind_fields(kind: &LastOpKind) -> Option<(String, Vec<DimField>, usize)> {
    match kind {
        LastOpKind::PartMove { base_z, delta, axis_focus, .. } => {
            let mut fields = vec![
                DimField::mm("ΔX", delta[0], -2000.0, 2000.0),
                DimField::mm("ΔY", delta[1], -2000.0, 2000.0),
            ];
            if base_z.is_some() {
                fields.push(DimField::mm("ΔZ", delta[2], -2000.0, 2000.0));
            }
            let focus = (*axis_focus).min(fields.len().saturating_sub(1));
            Some(("Move".into(), fields, focus))
        }
        LastOpKind::PartRotateZ { deg, .. } => {
            Some(("Rotate Z".into(), vec![DimField::deg("Angle", *deg, -360.0, 360.0)], 0))
        }
        LastOpKind::PartTilt { axis, deg, .. } => {
            let lbl = if *axis == 0 { "Tilt X" } else { "Tilt Y" };
            Some((lbl.into(), vec![DimField::deg(lbl, *deg, -360.0, 360.0)], 0))
        }
        LastOpKind::PartScale { factor, uniform, axis_focus, .. } => {
            if *uniform {
                Some(("Scale".into(), vec![DimField::factor("Scale", factor[0], 0.02, 50.0)], 0))
            } else {
                Some((
                    "Scale".into(),
                    vec![
                        DimField::factor("Scale X", factor[0], 0.02, 50.0),
                        DimField::factor("Scale Y", factor[1], 0.02, 50.0),
                        DimField::factor("Scale Z", factor[2], 0.02, 50.0),
                    ],
                    (*axis_focus).min(2),
                ))
            }
        }
        LastOpKind::SketchSolidTransform { op, .. } => match op {
            SketchSolidTransformOp::Move { delta, axis_focus, allow_z } => {
                let mut fields = vec![
                    DimField::mm("ΔX", delta[0], -2000.0, 2000.0),
                    DimField::mm("ΔY", delta[1], -2000.0, 2000.0),
                ];
                if *allow_z {
                    fields.push(DimField::mm("ΔZ", delta[2], -2000.0, 2000.0));
                }
                Some(("Move".into(), fields, (*axis_focus).min(if *allow_z { 2 } else { 1 })))
            }
            SketchSolidTransformOp::RotateZ { deg, .. } => {
                Some(("Rotate Z".into(), vec![DimField::deg("Angle", *deg, -360.0, 360.0)], 0))
            }
            SketchSolidTransformOp::Tilt { axis, deg, .. } => {
                let lbl = if *axis == 0 { "Tilt X" } else { "Tilt Y" };
                Some((lbl.into(), vec![DimField::deg(lbl, *deg, -360.0, 360.0)], 0))
            }
            SketchSolidTransformOp::Scale { factor, uniform, axis_focus, .. } => {
                if *uniform {
                    Some(("Scale".into(), vec![DimField::factor("Scale", factor[0], 0.02, 50.0)], 0))
                } else {
                    Some((
                        "Scale".into(),
                        vec![
                            DimField::factor("Scale X", factor[0], 0.02, 50.0),
                            DimField::factor("Scale Y", factor[1], 0.02, 50.0),
                            DimField::factor("Scale Z", factor[2], 0.02, 50.0),
                        ],
                        (*axis_focus).min(2),
                    ))
                }
            }
        },
        LastOpKind::FeaturePlace { gesture, .. } => match *gesture {
            fab_model::params::Gesture::Move(d) => {
                let focus = if d[2].abs() > d[0].abs().max(d[1].abs()) + 1e-4 {
                    2
                } else if d[1].abs() > d[0].abs() + 1e-4 {
                    1
                } else {
                    0
                };
                Some((
                    "Move Feature".into(),
                    vec![
                        DimField::mm("ΔX", d[0], -2000.0, 2000.0),
                        DimField::mm("ΔY", d[1], -2000.0, 2000.0),
                        DimField::mm("ΔZ", d[2], -2000.0, 2000.0),
                    ],
                    focus,
                ))
            }
            fab_model::params::Gesture::Turn(deg) => {
                Some(("Rotate Feature".into(), vec![DimField::deg("Angle", deg, -360.0, 360.0)], 0))
            }
            fab_model::params::Gesture::Tilt(axis, deg) => {
                let lbl = if axis == 0 { "Tilt X" } else { "Tilt Y" };
                Some((lbl.into(), vec![DimField::deg(lbl, deg, -360.0, 360.0)], 0))
            }
            fab_model::params::Gesture::Scale(s) => {
                Some(("Scale Feature".into(), vec![DimField::factor("Scale", s, 0.02, 50.0)], 0))
            }
            fab_model::params::Gesture::ScaleAxes(v) => Some((
                "Scale Feature".into(),
                vec![
                    DimField::factor("Scale X", v[0], 0.02, 50.0),
                    DimField::factor("Scale Y", v[1], 0.02, 50.0),
                    DimField::factor("Scale Z", v[2], 0.02, 50.0),
                ],
                0,
            )),
        },
        LastOpKind::FaceTransform { op, .. } => match op {
            FaceTransformOp::Extrude { by } => {
                Some(("Extrude Face".into(), vec![DimField::mm("Extrude", *by, -500.0, 500.0)], 0))
            }
            FaceTransformOp::Move { delta } => {
                let focus = if delta[2].abs() > delta[0].abs().max(delta[1].abs()) + 1e-4 {
                    2
                } else if delta[1].abs() > delta[0].abs() + 1e-4 {
                    1
                } else {
                    0
                };
                Some((
                    "Move Face".into(),
                    vec![
                        DimField::mm("ΔX", delta[0], -1000.0, 1000.0),
                        DimField::mm("ΔY", delta[1], -1000.0, 1000.0),
                        DimField::mm("ΔZ", delta[2], -1000.0, 1000.0),
                    ],
                    focus,
                ))
            }
            FaceTransformOp::Rotate { deg, .. } => {
                Some(("Rotate Face".into(), vec![DimField::deg("Angle", *deg, -360.0, 360.0)], 0))
            }
            FaceTransformOp::Scale { factors } => Some((
                "Scale Face".into(),
                vec![
                    DimField::factor("Scale U", factors[0], 0.05, 20.0),
                    DimField::factor("Scale V", factors[1], 0.05, 20.0),
                ],
                0,
            )),
        },
        LastOpKind::AddPrimitive { kind, size, .. } => match (*kind, *size) {
            (PrimitiveKind::Box, PrimitiveSize::Box { width, depth, height }) => Some((
                "Box".into(),
                vec![
                    DimField::mm("Width", width, 0.5, 1000.0),
                    DimField::mm("Depth", depth, 0.5, 1000.0),
                    DimField::mm("Height", height, 0.5, 1000.0),
                ],
                0,
            )),
            (PrimitiveKind::Torus, PrimitiveSize::Torus { radius, radius_y, tube }) => {
                let mut fields = vec![DimField::mm("Major Ø", radius * 2.0, 2.0, 1000.0)];
                if let Some(ry) = radius_y {
                    if (ry - radius).abs() > 1e-3 {
                        fields.push(DimField::mm("Minor Ø", ry * 2.0, 2.0, 1000.0));
                    }
                }
                fields.push(DimField::mm("Tube Ø", tube * 2.0, 0.5, 500.0));
                Some(("Torus".into(), fields, 0))
            }
            (k, PrimitiveSize::Radial { radius, radius_y, height }) => {
                let title = match k {
                    PrimitiveKind::Cylinder => "Cylinder",
                    PrimitiveKind::Sphere => "Sphere",
                    PrimitiveKind::Cone => "Cone",
                    PrimitiveKind::Loft => "Loft",
                    PrimitiveKind::Sweep => "Sweep",
                    PrimitiveKind::Revolve => "Revolve",
                    _ => "Primitive",
                };
                let elliptical = radius_y.is_some_and(|ry| (ry - radius).abs() > 1e-3);
                let mut fields = if elliptical {
                    vec![
                        DimField::mm("Width", radius * 2.0, 0.5, 1000.0),
                        DimField::mm("Depth", radius_y.unwrap_or(radius) * 2.0, 0.5, 1000.0),
                    ]
                } else {
                    vec![DimField::mm("Ø", radius * 2.0, 0.5, 1000.0)]
                };
                if let Some(h) = height {
                    fields.push(DimField::mm("Height", h, 0.5, 1000.0));
                }
                Some((title.into(), fields, 0))
            }
            _ => None,
        },
        LastOpKind::SketchAdd { section, .. } => {
            if let Some(txt) = &section.text {
                return Some(("Text".into(), vec![DimField::mm("Size", txt.size, 2.0, 200.0)], 0));
            }
            if let Some(shape) = section.shape {
                return shape_fields(&shape, None);
            }
            // Freeform spline: adjust last segment length & angle
            if section.points.len() >= 2 {
                let a = section.points[section.points.len() - 2];
                let b = section.points[section.points.len() - 1];
                let len = (b[0] - a[0]).hypot(b[1] - a[1]);
                let ang = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
                return Some((
                    "Segment".into(),
                    vec![
                        DimField::mm("Length", len, 0.2, 2000.0),
                        DimField::deg("Angle", ang, -360.0, 360.0),
                    ],
                    0,
                ));
            }
            None
        }
        LastOpKind::SketchGrip { shape, grip, .. } => shape_fields(shape, Some(*grip)),
        LastOpKind::SketchDirectEdit { op, .. } => match op {
            SketchDirectOp::Move { delta, axis_focus, allow_z } => {
                let mut fields = vec![
                    DimField::mm("ΔX", delta[0], -2000.0, 2000.0),
                    DimField::mm("ΔY", delta[1], -2000.0, 2000.0),
                ];
                if *allow_z {
                    fields.push(DimField::mm("ΔZ", delta[2], -2000.0, 2000.0));
                }
                Some(("Move Sketch".into(), fields, (*axis_focus).min(if *allow_z { 2 } else { 1 })))
            }
            SketchDirectOp::Rotate { deg } => {
                Some(("Rotate Sketch".into(), vec![DimField::deg("Angle", *deg, -360.0, 360.0)], 0))
            }
            SketchDirectOp::Tilt { axis, deg, .. } => {
                let lbl = if *axis == 0 { "Tilt X" } else { "Tilt Y" };
                Some((lbl.into(), vec![DimField::deg(lbl, *deg, -360.0, 360.0)], 0))
            }
            SketchDirectOp::Scale { factor, uniform, axis_focus } => {
                if *uniform {
                    Some(("Scale Sketch".into(), vec![DimField::factor("Scale", factor[0], 0.02, 50.0)], 0))
                } else {
                    Some((
                        "Scale Sketch".into(),
                        vec![
                            DimField::factor("Scale X", factor[0], 0.02, 50.0),
                            DimField::factor("Scale Y", factor[1], 0.02, 50.0),
                        ],
                        (*axis_focus).min(1),
                    ))
                }
            }
            SketchDirectOp::VertexTangent { turn_deg, softness, focus_softness, .. } => Some((
                "Vertex Handle".into(),
                vec![
                    DimField::deg("Angle", *turn_deg, -180.0, 180.0),
                    DimField::factor("Softness", *softness, 0.0, 2.5),
                ],
                usize::from(*focus_softness),
            )),
        },
        LastOpKind::SketchOffset { dist, .. } => {
            Some(("Offset Curve".into(), vec![DimField::mm("Offset", *dist, -200.0, 200.0)], 0))
        }
        LastOpKind::FaceInset { inset, max_inset, .. } => {
            Some(("Face Inset".into(), vec![DimField::mm("Inset", *inset, 0.1, *max_inset)], 0))
        }
        LastOpKind::SketchBridge { op, .. } => Some((
            "Bridge Splines".into(),
            vec![DimField::unit("Smooth", "", op.smoothness, 0.0, 2.0, 2, 0.1)],
            0,
        )),
        LastOpKind::SketchEdgeLoopCut { cuts, .. } => Some((
            "Edge Loop Cut".into(),
            vec![DimField::count("Cuts", *cuts as u32, 1, 24)],
            0,
        )),
        LastOpKind::SketchMake { make, .. } => sketch_make_fields(make, None),
        LastOpKind::SketchRemake { old_make, make, .. } => sketch_make_fields(make, old_make.as_ref()),
        LastOpKind::SketchSurfaceExtrude { height, .. } => {
            Some(("Surface Extrude".into(), vec![DimField::mm("Height", *height, -500.0, 500.0)], 0))
        }
        LastOpKind::SketchProjectExtrude { height, .. } => {
            Some(("Project Extrude".into(), vec![DimField::mm("Height", *height, -500.0, 500.0)], 0))
        }
        LastOpKind::RoundCommand(snap) => {
            let (min, max) = if snap.bidirectional() {
                (-snap.plan.max, snap.plan.max)
            } else {
                (snap.plan.min, snap.plan.max)
            };
            let prec = snap.decimals.clamp(1, 3) as u8;
            let step = snap.plan.step.max(0.1);
            let title = snap.title();
            Some((
                title.clone(),
                vec![DimField::unit(title, "mm", snap.value, min, max, prec, step)],
                0,
            ))
        }
        LastOpKind::SeamBevel { value, chamfer, max, .. } => {
            let lbl = if *chamfer { "Seam Chamfer" } else { "Seam Fillet" };
            Some((lbl.into(), vec![DimField::mm(lbl, *value, 0.0, (*max).max(1.0))], 0))
        }
        LastOpKind::ParamHandle { label, unit, min, max, integer, precision, point_index, value, .. } => {
            match value {
                ParamValue::Num(v) => {
                    let field = if *integer {
                        let lo = (*min).max(0.0).round() as u32;
                        let hi = (*max).max(lo as f64 + 1.0).round() as u32;
                        DimField::count(label.clone(), (*v).max(0.0).round() as u32, lo, hi)
                    } else {
                        let step = if *unit == "°" { 5.0 } else if *unit == "×" { 0.1 } else { 1.0 };
                        DimField::unit(label.clone(), unit, *v, *min, *max, *precision, step)
                    };
                    Some((label.clone(), vec![field], 0))
                }
                ParamValue::Point(coords) if coords.len() >= 2 => {
                    let mut fields = vec![
                        DimField::mm("X", coords[0], -2000.0, 2000.0),
                        DimField::mm("Y", coords[1], -2000.0, 2000.0),
                    ];
                    if coords.len() >= 3 {
                        fields.push(DimField::mm("Z", coords[2], -2000.0, 2000.0));
                    }
                    Some((label.clone(), fields, 0))
                }
                ParamValue::Profile(pts) => {
                    let idx = (*point_index).unwrap_or(0);
                    let pt = pts.get(idx)?;
                    Some((
                        label.clone(),
                        vec![
                            DimField::mm("X", pt[0], -2000.0, 2000.0),
                            DimField::mm("Y", pt[1], -2000.0, 2000.0),
                        ],
                        0,
                    ))
                }
                _ => None,
            }
        }
        LastOpKind::Array { kind, params, targets, .. } => {
            let is_2d = matches!(targets, ArrayTargets::Splines { .. });
            let title = match kind {
                ArrayKind::Line => "Line Array",
                ArrayKind::Grid => "Grid Array",
                ArrayKind::Circular => "Circular Array",
            };
            Some((title.into(), array::params_fields(params, is_2d), 0))
        }
        LastOpKind::Pose { kind } => match kind {
            PoseGestureKind::Scalar { label, unit, value, min, max, .. } => {
                let step = if *unit == "mm" { 1.0 } else { 5.0 };
                Some((label.clone(), vec![DimField::unit(label.clone(), unit, *value, *min, *max, 1, step)], 0))
            }
            PoseGestureKind::Ball { label, angles, cone_deg, .. } => {
                let lim = (*cone_deg).max(1.0);
                Some((
                    label.clone(),
                    vec![
                        DimField::deg("Pitch", angles[0], -lim, lim),
                        DimField::deg("Yaw", angles[1], -lim, lim),
                        DimField::deg("Roll", angles[2], -180.0, 180.0),
                    ],
                    0,
                ))
            }
        },
        LastOpKind::Section { offset_mm, .. } => {
            Some(("Section".into(), vec![DimField::mm("Offset", *offset_mm, -2000.0, 2000.0)], 0))
        }
        LastOpKind::TestCube { op, .. } => match op {
            TestCubeOp::Move { delta, axis_focus } => Some((
                "Move Test Cut".into(),
                vec![
                    DimField::mm("ΔX", delta[0], -1000.0, 1000.0),
                    DimField::mm("ΔY", delta[1], -1000.0, 1000.0),
                    DimField::mm("ΔZ", delta[2], -1000.0, 1000.0),
                ],
                (*axis_focus).min(2),
            )),
            TestCubeOp::RotateZ { deg } => {
                Some(("Rotate Test Cut".into(), vec![DimField::deg("Angle", *deg, -360.0, 360.0)], 0))
            }
            TestCubeOp::FaceResize { axis, size_mm, .. } => {
                let lbl = match axis {
                    0 => "Width",
                    1 => "Depth",
                    _ => "Height",
                };
                Some(("Resize Test Cut".into(), vec![DimField::mm(lbl, *size_mm, 1.0, 500.0)], 0))
            }
        },
        LastOpKind::ForceLoad { kind, value, .. } => match kind {
            ForceKind::Pressure => {
                Some(("Pressure".into(), vec![DimField::unit("Pressure", "MPa", value[0], -500.0, 500.0, 2, 0.5)], 0))
            }
            ForceKind::Torque => {
                Some(("Torque".into(), vec![DimField::unit("Torque", "N·mm", value[0], -50000.0, 50000.0, 1, 10.0)], 0))
            }
            ForceKind::Force => Some((
                "Force".into(),
                vec![
                    DimField::unit("Fx", "N", value[0], -10000.0, 10000.0, 1, 5.0),
                    DimField::unit("Fy", "N", value[1], -10000.0, 10000.0, 1, 5.0),
                    DimField::unit("Fz", "N", value[2], -10000.0, 10000.0, 1, 5.0),
                ],
                0,
            )),
            _ => None,
        },
        LastOpKind::BedAreaOp { no_trees, area, .. } => {
            let title = if *no_trees { "No-Trees Area" } else { "Settings Area" };
            match area {
                BedArea::Rect { min, max } => Some((
                    title.into(),
                    vec![
                        DimField::mm("Width", (max[0] - min[0]).abs(), 1.0, 1000.0),
                        DimField::mm("Depth", (max[1] - min[1]).abs(), 1.0, 1000.0),
                    ],
                    0,
                )),
                BedArea::Disc { radius, .. } => {
                    Some((title.into(), vec![DimField::mm("Ø", radius * 2.0, 2.0, 1000.0)], 0))
                }
            }
        }
    }
}

fn shape_fields(shape: &SketchShape, grip: Option<SketchGripKind>) -> Option<(String, Vec<DimField>, usize)> {
    match shape.kind {
        ShapeKind::Rect => {
            if grip == Some(SketchGripKind::Rounding) {
                let max_r = (shape.size[0].abs().min(shape.size[1].abs()) * 0.5).max(0.5);
                return Some((
                    "Corner Radius".into(),
                    vec![DimField::mm("Corner R", shape.corner, 0.0, max_r)],
                    0,
                ));
            }
            let max_r = (shape.size[0].abs().min(shape.size[1].abs()) * 0.5).max(0.5);
            let mut fields = vec![
                DimField::mm("Width", shape.size[0], 0.5, 1000.0),
                DimField::mm("Height", shape.size[1], 0.5, 1000.0),
            ];
            if shape.corner > 1e-4 {
                fields.push(DimField::mm("Corner R", shape.corner, 0.0, max_r));
            }
            Some(("Rectangle".into(), fields, 0))
        }
        ShapeKind::Circle => {
            let (rx, ry) = shape.radii();
            if shape.is_circular() && grip != Some(SketchGripKind::RadiusX) {
                Some(("Circle".into(), vec![DimField::mm("Ø", rx * 2.0, 0.5, 1000.0)], 0))
            } else {
                let focus = usize::from(grip == Some(SketchGripKind::Radius));
                Some((
                    "Ellipse".into(),
                    vec![
                        DimField::mm("Width", rx * 2.0, 0.5, 1000.0),
                        DimField::mm("Height", ry * 2.0, 0.5, 1000.0),
                    ],
                    focus,
                ))
            }
        }
        ShapeKind::Arc => {
            let focus = match grip {
                Some(SketchGripKind::ArcEnd) => 1,
                Some(SketchGripKind::ArcStart) => 2,
                _ => 0,
            };
            Some((
                "Arc".into(),
                vec![
                    DimField::mm("Radius", shape.size[0], 0.5, 1000.0),
                    DimField::deg("Sweep", shape.size[1], -359.0, 359.0),
                    DimField::deg("Start", shape.turn, -360.0, 360.0),
                ],
                focus,
            ))
        }
        ShapeKind::Polygon => {
            let (rx, ry) = shape.radii();
            if shape.is_circular() && grip != Some(SketchGripKind::RadiusX) {
                Some((
                    "Polygon".into(),
                    vec![
                        DimField::mm("Radius", rx, 0.5, 1000.0),
                        DimField::count("Sides", shape.sides.max(3), 3, 64),
                    ],
                    0,
                ))
            } else {
                Some((
                    "Polygon".into(),
                    vec![
                        DimField::mm("Radius X", rx, 0.5, 1000.0),
                        DimField::mm("Radius Y", ry, 0.5, 1000.0),
                        DimField::count("Sides", shape.sides.max(3), 3, 64),
                    ],
                    0,
                ))
            }
        }
        ShapeKind::Star => {
            let focus = usize::from(grip == Some(SketchGripKind::Inner));
            Some((
                "Star".into(),
                vec![
                    DimField::mm("Outer R", shape.size[0], 0.5, 1000.0),
                    DimField::mm("Inner R", shape.size[1], 0.2, 1000.0),
                    DimField::count("Points", shape.sides.max(3), 3, 48),
                ],
                focus,
            ))
        }
        ShapeKind::Spiral => {
            let (outer, inner) = shape.spiral_radii();
            let focus = match grip {
                Some(SketchGripKind::Inner) => 1,
                Some(SketchGripKind::Height) => 3,
                _ => 0,
            };
            Some((
                "Spiral".into(),
                vec![
                    DimField::mm("Outer R", outer, 1.0, 500.0),
                    DimField::mm("Inner R", inner, 0.0, 500.0),
                    DimField::unit("Turns", "", shape.corner.clamp(0.25, 20.0), 0.25, 20.0, 2, 0.25),
                    DimField::mm("Height", shape.height, -500.0, 500.0),
                ],
                focus,
            ))
        }
    }
}

fn apply_shape_values(shape: &SketchShape, grip: Option<SketchGripKind>, values: &[f64]) -> SketchShape {
    let mut out = *shape;
    match shape.kind {
        ShapeKind::Rect => {
            if grip == Some(SketchGripKind::Rounding) {
                let max_r = (out.size[0].abs().min(out.size[1].abs()) * 0.5).max(0.0);
                if let Some(&r) = values.first() {
                    out.corner = r.clamp(0.0, max_r);
                }
            } else {
                if let Some(&w) = values.first() {
                    out.size[0] = w.clamp(0.5, 1000.0);
                }
                if let Some(&h) = values.get(1) {
                    out.size[1] = h.clamp(0.5, 1000.0);
                }
                let max_r = (out.size[0].abs().min(out.size[1].abs()) * 0.5).max(0.0);
                if let Some(&r) = values.get(2) {
                    out.corner = r.clamp(0.0, max_r);
                } else {
                    out.corner = out.corner.clamp(0.0, max_r);
                }
            }
        }
        ShapeKind::Circle => {
            if shape.is_circular() && grip != Some(SketchGripKind::RadiusX) {
                if let Some(&d) = values.first() {
                    out.size = [(d * 0.5).clamp(0.25, 500.0), 0.0];
                }
            } else {
                let rx = values.first().map(|d| (d * 0.5).clamp(0.25, 500.0)).unwrap_or(shape.radii().0);
                let ry = values.get(1).map(|d| (d * 0.5).clamp(0.25, 500.0)).unwrap_or(shape.radii().1);
                out.size = if (rx - ry).abs() <= 1e-4 * rx.max(ry).max(1.0) { [rx, 0.0] } else { [rx, ry] };
            }
        }
        ShapeKind::Arc => {
            if let Some(&r) = values.first() {
                out.size[0] = r.clamp(0.5, 1000.0);
            }
            if let Some(&sw) = values.get(1) {
                let s = sw.clamp(-359.0, 359.0);
                out.size[1] = if s.abs() < 1.0 { 1.0_f64.copysign(if s == 0.0 { 1.0 } else { s }) } else { s };
            }
            if let Some(&st) = values.get(2) {
                out.turn = st;
            }
        }
        ShapeKind::Polygon => {
            if shape.is_circular() && grip != Some(SketchGripKind::RadiusX) {
                if let Some(&r) = values.first() {
                    out.size = [r.clamp(0.5, 1000.0), 0.0];
                }
                if let Some(&n) = values.get(1) {
                    out.sides = (n.round() as i64).clamp(3, 64) as u32;
                }
            } else {
                let rx = values.first().map(|v| v.clamp(0.5, 1000.0)).unwrap_or(shape.radii().0);
                let ry = values.get(1).map(|v| v.clamp(0.5, 1000.0)).unwrap_or(shape.radii().1);
                out.size = if (rx - ry).abs() <= 1e-4 * rx.max(ry).max(1.0) { [rx, 0.0] } else { [rx, ry] };
                if let Some(&n) = values.get(2) {
                    out.sides = (n.round() as i64).clamp(3, 64) as u32;
                }
            }
        }
        ShapeKind::Star => {
            if let Some(&r_out) = values.first() {
                out.size[0] = r_out.clamp(0.5, 1000.0);
            }
            if let Some(&r_in) = values.get(1) {
                out.size[1] = r_in.clamp(0.2, (out.size[0] - 0.1).max(0.2));
            }
            if let Some(&n) = values.get(2) {
                out.sides = (n.round() as i64).clamp(3, 48) as u32;
            }
        }
        ShapeKind::Spiral => {
            let outer = values.first().copied().unwrap_or(shape.spiral_radii().0).clamp(1.0, 500.0);
            let inner = values.get(1).copied().unwrap_or(shape.spiral_radii().1).clamp(0.0, (outer - 0.2).max(0.0));
            out.size = [outer, inner];
            if let Some(&turns) = values.get(2) {
                out.corner = turns.clamp(0.25, 20.0);
            }
            if let Some(&h) = values.get(3) {
                out.height = h.clamp(-500.0, 500.0);
            }
        }
    }
    out
}

fn sketch_make_fields(make: &SketchMake, old: Option<&SketchMake>) -> Option<(String, Vec<DimField>, usize)> {
    match make {
        SketchMake::Extrude { height, taper, twist, top, bottom, .. }
        | SketchMake::ExtrudeRegion { height, taper, twist, top, bottom, .. } => {
            let uniform_taper = (taper[0] - taper[1]).abs() < 1e-4;
            let (oh, ot, otw, otop, obot) = match old {
                Some(SketchMake::Extrude { height: h, taper: t, twist: tw, top: tp, bottom: bt, .. })
                | Some(SketchMake::ExtrudeRegion { height: h, taper: t, twist: tw, top: tp, bottom: bt, .. }) => {
                    (Some(*h), Some(*t), Some(*tw), Some(*tp), Some(*bt))
                }
                _ => (None, None, None, None, None),
            };
            let taper_count = if uniform_taper { 1 } else { 2 };
            let twist_idx = 1 + taper_count;
            let top_idx = twist_idx + 1;
            let bot_idx = top_idx + 1;
            let focus = if otop.is_some_and(|v| (top - v).abs() > 1e-5) {
                top_idx
            } else if obot.is_some_and(|v| (bottom - v).abs() > 1e-5) {
                bot_idx
            } else if otw.is_some_and(|v| (twist - v).abs() > 1e-5) {
                twist_idx
            } else if let Some(ot) = ot {
                if !uniform_taper && (taper[1] - ot[1]).abs() > (taper[0] - ot[0]).abs() + 1e-5 {
                    2
                } else if (taper[0] - ot[0]).abs() > 1e-5 || (taper[1] - ot[1]).abs() > 1e-5 {
                    1
                } else if oh.is_some_and(|v| (height - v).abs() > 1e-5) {
                    0
                } else {
                    0
                }
            } else {
                0
            };
            let mut fields = vec![DimField::mm("Height", *height, -500.0, 500.0)];
            if uniform_taper {
                fields.push(DimField::factor("Taper", taper[0], 0.05, 10.0));
            } else {
                fields.push(DimField::factor("Taper X", taper[0], 0.05, 10.0));
                fields.push(DimField::factor("Taper Y", taper[1], 0.05, 10.0));
            }
            fields.push(DimField::deg("Twist", *twist, -360.0, 360.0));
            if *top > 1e-4 || *bottom > 1e-4 || focus >= top_idx {
                fields.push(DimField::mm("Top Bevel", *top, 0.0, 200.0));
                fields.push(DimField::mm("Bot Bevel", *bottom, 0.0, 200.0));
            }
            Some(("Extrude".into(), fields, focus))
        }
        SketchMake::Wall { height, thickness, .. } => {
            let focus = if let Some(SketchMake::Wall { thickness: ot, .. }) = old {
                usize::from((thickness - ot).abs() > 1e-5)
            } else {
                0
            };
            Some((
                "Wall".into(),
                vec![
                    DimField::mm("Height", *height, -500.0, 500.0),
                    DimField::mm("Thickness", *thickness, 0.2, 200.0),
                ],
                focus,
            ))
        }
        SketchMake::Lathe { wall, .. } => {
            Some(("Revolve".into(), vec![DimField::mm("Wall", *wall, -100.0, 100.0)], 0))
        }
        SketchMake::Loft { top, bottom, .. } => {
            let focus = if let Some(SketchMake::Loft { bottom: ob, .. }) = old {
                usize::from((bottom - ob).abs() > 1e-5)
            } else {
                0
            };
            Some((
                "Loft Bevel".into(),
                vec![
                    DimField::mm("Top Bevel", *top, 0.0, 200.0),
                    DimField::mm("Bot Bevel", *bottom, 0.0, 200.0),
                ],
                focus,
            ))
        }
        SketchMake::Sweep { .. } => None,
    }
}

fn apply_sketch_make_values(make: &SketchMake, values: &[f64]) -> SketchMake {
    let mut out = make.clone();
    match &mut out {
        SketchMake::Extrude { height, taper, twist, top, bottom, .. }
        | SketchMake::ExtrudeRegion { height, taper, twist, top, bottom, .. } => {
            let uniform_taper = (taper[0] - taper[1]).abs() < 1e-4;
            if let Some(&h) = values.first() {
                *height = if h.abs() < 0.2 {
                    0.2_f64.copysign(if h == 0.0 { height.signum() } else { h })
                } else {
                    h.clamp(-500.0, 500.0)
                };
            }
            let twist_idx = if uniform_taper {
                if let Some(&t) = values.get(1) {
                    let s = t.clamp(0.05, 10.0);
                    *taper = [s, s];
                }
                2
            } else {
                if let Some(&tx) = values.get(1) {
                    taper[0] = tx.clamp(0.05, 10.0);
                }
                if let Some(&ty) = values.get(2) {
                    taper[1] = ty.clamp(0.05, 10.0);
                }
                3
            };
            if let Some(&tw) = values.get(twist_idx) {
                *twist = tw.clamp(-360.0, 360.0);
            }
            if let Some(&tp) = values.get(twist_idx + 1) {
                *top = tp.clamp(0.0, 200.0);
            }
            if let Some(&bt) = values.get(twist_idx + 2) {
                *bottom = bt.clamp(0.0, 200.0);
            }
        }
        SketchMake::Wall { height, thickness, .. } => {
            if let Some(&h) = values.first() {
                *height = if h.abs() < 0.2 {
                    0.2_f64.copysign(if h == 0.0 { height.signum() } else { h })
                } else {
                    h.clamp(-500.0, 500.0)
                };
            }
            if let Some(&th) = values.get(1) {
                *thickness = th.clamp(0.2, 200.0);
            }
        }
        SketchMake::Lathe { wall, .. } => {
            if let Some(&w) = values.first() {
                *wall = w.clamp(-100.0, 100.0);
            }
        }
        SketchMake::Loft { top, bottom, .. } => {
            if let Some(&tp) = values.first() {
                *top = tp.clamp(0.0, 200.0);
            }
            if let Some(&bt) = values.get(1) {
                *bottom = bt.clamp(0.0, 200.0);
            }
        }
        SketchMake::Sweep { .. } => {}
    }
    out
}

/// Apply typed `values` to a `LastOpKind`, returning the updated `LastOpKind`.
pub(crate) fn apply_values_to_kind(kind: &LastOpKind, values: &[f64]) -> LastOpKind {
    let mut out = kind.clone();
    match &mut out {
        LastOpKind::PartMove { base_z, delta, .. } => {
            if let Some(&x) = values.first() {
                delta[0] = round3(x);
            }
            if let Some(&y) = values.get(1) {
                delta[1] = round3(y);
            }
            if base_z.is_some() {
                if let Some(&z) = values.get(2) {
                    delta[2] = round3(z);
                }
            }
        }
        LastOpKind::PartRotateZ { deg, .. } => {
            if let Some(&a) = values.first() {
                *deg = round3(a);
            }
        }
        LastOpKind::PartTilt { deg, .. } => {
            if let Some(&a) = values.first() {
                *deg = round3(a);
            }
        }
        LastOpKind::PartScale { factor, uniform, .. } => {
            if *uniform {
                let s = values.first().copied().unwrap_or(1.0).clamp(0.02, 50.0);
                *factor = [s, s, s];
            } else {
                for k in 0..3 {
                    if let Some(&v) = values.get(k) {
                        factor[k] = v.clamp(0.02, 50.0);
                    }
                }
            }
        }
        LastOpKind::SketchSolidTransform { op, .. } => match op {
            SketchSolidTransformOp::Move { delta, allow_z, .. } => {
                if let Some(&x) = values.first() {
                    delta[0] = round3(x);
                }
                if let Some(&y) = values.get(1) {
                    delta[1] = round3(y);
                }
                if *allow_z {
                    if let Some(&z) = values.get(2) {
                        delta[2] = round3(z);
                    }
                }
            }
            SketchSolidTransformOp::RotateZ { deg, .. }
            | SketchSolidTransformOp::Tilt { deg, .. } => {
                if let Some(&a) = values.first() {
                    *deg = round3(a);
                }
            }
            SketchSolidTransformOp::Scale { factor, uniform, .. } => {
                if *uniform {
                    let s = values.first().copied().unwrap_or(1.0).clamp(0.02, 50.0);
                    *factor = [s, s, s];
                } else {
                    for k in 0..3 {
                        if let Some(&v) = values.get(k) {
                            factor[k] = v.clamp(0.02, 50.0);
                        }
                    }
                }
            }
        },
        LastOpKind::FeaturePlace { gesture, .. } => match gesture {
            fab_model::params::Gesture::Move(d) => {
                for k in 0..3 {
                    if let Some(&v) = values.get(k) {
                        d[k] = round3(v);
                    }
                }
            }
            fab_model::params::Gesture::Turn(a) => {
                if let Some(&v) = values.first() {
                    *a = round3(v);
                }
            }
            fab_model::params::Gesture::Tilt(_, a) => {
                if let Some(&v) = values.first() {
                    *a = round3(v);
                }
            }
            fab_model::params::Gesture::Scale(s) => {
                if let Some(&v) = values.first() {
                    *s = v.clamp(0.02, 50.0);
                }
            }
            fab_model::params::Gesture::ScaleAxes(s) => {
                for k in 0..3 {
                    if let Some(&v) = values.get(k) {
                        s[k] = v.clamp(0.02, 50.0);
                    }
                }
            }
        },
        LastOpKind::FaceTransform { op, .. } => match op {
            FaceTransformOp::Extrude { by } => {
                if let Some(&v) = values.first() {
                    *by = round3(v);
                }
            }
            FaceTransformOp::Move { delta } => {
                for k in 0..3 {
                    if let Some(&v) = values.get(k) {
                        delta[k] = round3(v);
                    }
                }
            }
            FaceTransformOp::Rotate { deg, .. } => {
                if let Some(&v) = values.first() {
                    *deg = round3(v);
                }
            }
            FaceTransformOp::Scale { factors } => {
                if let Some(&u) = values.first() {
                    factors[0] = u.clamp(0.05, 20.0);
                }
                if let Some(&v) = values.get(1) {
                    factors[1] = v.clamp(0.05, 20.0);
                }
            }
        },
        LastOpKind::AddPrimitive { kind, size, .. } => match (*kind, size) {
            (PrimitiveKind::Box, PrimitiveSize::Box { width, depth, height }) => {
                if let Some(&w) = values.first() {
                    *width = w.clamp(0.5, 1000.0);
                }
                if let Some(&d) = values.get(1) {
                    *depth = d.clamp(0.5, 1000.0);
                }
                if let Some(&h) = values.get(2) {
                    *height = h.clamp(0.5, 1000.0);
                }
            }
            (PrimitiveKind::Torus, PrimitiveSize::Torus { radius, radius_y, tube }) => {
                let elliptical = radius_y.is_some_and(|ry| (ry - *radius).abs() > 1e-3);
                if let Some(&d) = values.first() {
                    *radius = (d * 0.5).clamp(1.0, 500.0);
                }
                if elliptical {
                    if let Some(&dy) = values.get(1) {
                        *radius_y = Some((dy * 0.5).clamp(1.0, 500.0));
                    }
                    if let Some(&td) = values.get(2) {
                        *tube = (td * 0.5).clamp(0.25, 250.0);
                    }
                } else if let Some(&td) = values.get(1) {
                    *tube = (td * 0.5).clamp(0.25, 250.0);
                }
            }
            (_, PrimitiveSize::Radial { radius, radius_y, height }) => {
                let elliptical = radius_y.is_some_and(|ry| (ry - *radius).abs() > 1e-3);
                if elliptical {
                    if let Some(&dx) = values.first() {
                        *radius = (dx * 0.5).clamp(0.25, 500.0);
                    }
                    if let Some(&dy) = values.get(1) {
                        *radius_y = Some((dy * 0.5).clamp(0.25, 500.0));
                    }
                    if height.is_some() {
                        if let Some(&h) = values.get(2) {
                            *height = Some(h.clamp(0.5, 1000.0));
                        }
                    }
                } else {
                    if let Some(&d) = values.first() {
                        *radius = (d * 0.5).clamp(0.25, 500.0);
                    }
                    if height.is_some() {
                        if let Some(&h) = values.get(1) {
                            *height = Some(h.clamp(0.5, 1000.0));
                        }
                    }
                }
            }
            _ => {}
        },
        LastOpKind::SketchAdd { section, .. } => {
            if let Some(txt) = &mut section.text {
                if let Some(&sz) = values.first() {
                    txt.size = sz.clamp(2.0, 200.0);
                    section.points = txt.bounding_box_points();
                }
            } else if let Some(sh) = section.shape {
                let next = apply_shape_values(&sh, None, values);
                let (pts, smooth) = next.outline();
                section.shape = Some(next);
                section.points = pts;
                section.smooth = smooth;
                section.closed = next.is_closed();
            } else if section.points.len() >= 2 {
                let n = section.points.len();
                let a = section.points[n - 2];
                let len = values.first().copied().unwrap_or(10.0).clamp(0.2, 2000.0);
                let ang = values.get(1).copied().unwrap_or(0.0).to_radians();
                section.points[n - 1] = [round3(a[0] + len * ang.cos()), round3(a[1] + len * ang.sin())];
            }
        }
        LastOpKind::SketchGrip { shape, grip, .. } => {
            *shape = apply_shape_values(shape, Some(*grip), values);
        }
        LastOpKind::SketchDirectEdit { op, .. } => match op {
            SketchDirectOp::Move { delta, allow_z, .. } => {
                if let Some(&x) = values.first() {
                    delta[0] = round3(x);
                }
                if let Some(&y) = values.get(1) {
                    delta[1] = round3(y);
                }
                if *allow_z {
                    if let Some(&z) = values.get(2) {
                        delta[2] = round3(z);
                    }
                }
            }
            SketchDirectOp::Rotate { deg }
            | SketchDirectOp::Tilt { deg, .. } => {
                if let Some(&a) = values.first() {
                    *deg = round3(a);
                }
            }
            SketchDirectOp::Scale { factor, uniform, .. } => {
                if *uniform {
                    let s = values.first().copied().unwrap_or(1.0).clamp(0.02, 50.0);
                    *factor = [s, s];
                } else {
                    if let Some(&sx) = values.first() {
                        factor[0] = sx.clamp(0.02, 50.0);
                    }
                    if let Some(&sy) = values.get(1) {
                        factor[1] = sy.clamp(0.02, 50.0);
                    }
                }
            }
            SketchDirectOp::VertexTangent { turn_deg, softness, .. } => {
                if let Some(&a) = values.first() {
                    *turn_deg = wrap_deg_180(a);
                }
                if let Some(&s) = values.get(1) {
                    *softness = s.clamp(0.0, 2.5);
                }
            }
        },
        LastOpKind::SketchOffset { dist, .. } => {
            if let Some(&v) = values.first() {
                *dist = round3(v.clamp(-200.0, 200.0));
            }
        }
        LastOpKind::FaceInset { inset, max_inset, .. } => {
            if let Some(&v) = values.first() {
                *inset = round3(v.clamp(0.1, *max_inset));
            }
        }
        LastOpKind::SketchBridge { op, .. } => {
            if let Some(&v) = values.first() {
                op.smoothness = v.clamp(0.0, 2.0);
            }
        }
        LastOpKind::SketchEdgeLoopCut { cuts, .. } => {
            if let Some(&v) = values.first() {
                *cuts = (v.round() as i64).clamp(1, 24) as usize;
            }
        }
        LastOpKind::SketchMake { make, .. } | LastOpKind::SketchRemake { make, .. } => {
            *make = apply_sketch_make_values(make, values);
        }
        LastOpKind::SketchSurfaceExtrude { height, .. } | LastOpKind::SketchProjectExtrude { height, .. } => {
            if let Some(&h) = values.first() {
                *height = round3(h.clamp(-500.0, 500.0));
            }
        }
        LastOpKind::RoundCommand(snap) => {
            if let Some(&v) = values.first() {
                let (min, max) = if snap.bidirectional() {
                    (-snap.plan.max, snap.plan.max)
                } else {
                    (snap.plan.min, snap.plan.max)
                };
                snap.value = v.clamp(min, max);
            }
        }
        LastOpKind::SeamBevel { value, max, .. } => {
            if let Some(&v) = values.first() {
                *value = round3(v.clamp(0.0, (*max).max(1.0)));
            }
        }
        LastOpKind::ParamHandle { min, max, integer, point_index, value, .. } => match value {
            ParamValue::Num(cur) => {
                if let Some(&v) = values.first() {
                    let clamped = v.clamp(*min, *max);
                    *cur = if *integer { clamped.round() } else { clamped };
                }
            }
            ParamValue::Point(coords) => {
                for (i, c) in coords.iter_mut().enumerate() {
                    if let Some(&v) = values.get(i) {
                        *c = round3(v);
                    }
                }
            }
            ParamValue::Profile(pts) => {
                let idx = (*point_index).unwrap_or(0);
                if let Some(pt) = pts.get_mut(idx) {
                    if let Some(&x) = values.first() {
                        pt[0] = round3(x);
                    }
                    if let Some(&y) = values.get(1) {
                        pt[1] = round3(y);
                    }
                }
            }
            _ => {}
        },
        LastOpKind::Array { params, targets, pivot, .. } => {
            let is_2d = matches!(targets, ArrayTargets::Splines { .. });
            let anchor_2d = [pivot[0], pivot[1]];
            array::apply_field_values(params, is_2d, anchor_2d, *pivot, values);
        }
        LastOpKind::Pose { kind } => match kind {
            PoseGestureKind::Scalar { value, min, max, .. } => {
                if let Some(&v) = values.first() {
                    *value = v.clamp(*min, *max);
                }
            }
            PoseGestureKind::Ball { angles, cone_deg, .. } => {
                let lim = (*cone_deg).max(1.0);
                if let Some(&p) = values.first() {
                    angles[0] = p.clamp(-lim, lim);
                }
                if let Some(&y) = values.get(1) {
                    angles[1] = y.clamp(-lim, lim);
                }
                if let Some(&r) = values.get(2) {
                    angles[2] = wrap_deg_180(r);
                }
            }
        },
        LastOpKind::Section { offset_mm, .. } => {
            if let Some(&v) = values.first() {
                *offset_mm = round3(v);
            }
        }
        LastOpKind::TestCube { op, .. } => match op {
            TestCubeOp::Move { delta, .. } => {
                for k in 0..3 {
                    if let Some(&v) = values.get(k) {
                        delta[k] = round3(v);
                    }
                }
            }
            TestCubeOp::RotateZ { deg } => {
                if let Some(&v) = values.first() {
                    *deg = round3(v);
                }
            }
            TestCubeOp::FaceResize { size_mm, .. } => {
                if let Some(&v) = values.first() {
                    *size_mm = v.clamp(1.0, 500.0);
                }
            }
        },
        LastOpKind::ForceLoad { kind, value, .. } => match kind {
            ForceKind::Pressure | ForceKind::Torque => {
                if let Some(&v) = values.first() {
                    value[0] = v;
                }
            }
            ForceKind::Force => {
                for k in 0..3 {
                    if let Some(&v) = values.get(k) {
                        value[k] = v;
                    }
                }
            }
            _ => {}
        },
        LastOpKind::BedAreaOp { area, .. } => match area {
            BedArea::Rect { min, max } => {
                let cx = 0.5 * (min[0] + max[0]);
                let cy = 0.5 * (min[1] + max[1]);
                let w = values.first().copied().unwrap_or((max[0] - min[0]).abs()).clamp(1.0, 1000.0);
                let d = values.get(1).copied().unwrap_or((max[1] - min[1]).abs()).clamp(1.0, 1000.0);
                *min = [round3(cx - w * 0.5), round3(cy - d * 0.5)];
                *max = [round3(cx + w * 0.5), round3(cy + d * 0.5)];
            }
            BedArea::Disc { radius, .. } => {
                if let Some(&diam) = values.first() {
                    *radius = round3((diam * 0.5).clamp(1.0, 500.0));
                }
            }
        },
    }
    out
}

/// Compute relative GPU `SceneState::nudge` `(element, Pose)` from currently committed `committed`
/// to preview `target` for fast 60 FPS whole-part / sketch-solid transform previews.
fn gpu_nudge_between(committed: &LastOpKind, target: &LastOpKind) -> Option<(ElementId, Pose)> {
    match (committed, target) {
        (
            LastOpKind::PartMove { element, delta: d0, .. },
            LastOpKind::PartMove { delta: d1, .. },
        ) => Some((*element, pose_translate_mm([d1[0] - d0[0], d1[1] - d0[1], d1[2] - d0[2]]))),
        (
            LastOpKind::PartRotateZ { element, pivot, deg: a0, .. },
            LastOpKind::PartRotateZ { deg: a1, .. },
        ) => Some((*element, pose_rotate_z_about_mm(*pivot, a1 - a0))),
        (
            LastOpKind::PartTilt { element, axis, pivot, deg: a0, .. },
            LastOpKind::PartTilt { deg: a1, .. },
        ) => {
            let p_m = vec3((pivot[0] / 1000.0) as f32, (pivot[1] / 1000.0) as f32, (pivot[2] / 1000.0) as f32);
            Some((*element, fab::tools::transform::pose_tilt(p_m, *axis, a1 - a0)))
        }
        (
            LastOpKind::PartScale { element, factor: f0, pivot_mm, .. },
            LastOpKind::PartScale { factor: f1, .. },
        ) => {
            let rel = [
                f1[0] / f0[0].max(1e-4),
                f1[1] / f0[1].max(1e-4),
                f1[2] / f0[2].max(1e-4),
            ];
            Some((*element, pose_scale_about_mm(*pivot_mm, rel)))
        }
        (
            LastOpKind::SketchSolidTransform { element, op: o0, pivot_mm, .. },
            LastOpKind::SketchSolidTransform { op: o1, .. },
        ) => match (o0, o1) {
            (SketchSolidTransformOp::Move { delta: d0, .. }, SketchSolidTransformOp::Move { delta: d1, .. }) => {
                Some((*element, pose_translate_mm([d1[0] - d0[0], d1[1] - d0[1], d1[2] - d0[2]])))
            }
            (SketchSolidTransformOp::RotateZ { deg: a0, pivot }, SketchSolidTransformOp::RotateZ { deg: a1, .. }) => {
                Some((*element, pose_rotate_z_about_mm(*pivot, a1 - a0)))
            }
            (SketchSolidTransformOp::Tilt { axis, deg: a0, pivot }, SketchSolidTransformOp::Tilt { deg: a1, .. }) => {
                let p_m = vec3((pivot[0] / 1000.0) as f32, (pivot[1] / 1000.0) as f32, (pivot[2] / 1000.0) as f32);
                Some((*element, fab::tools::transform::pose_tilt(p_m, *axis, a1 - a0)))
            }
            (SketchSolidTransformOp::Scale { factor: f0, .. }, SketchSolidTransformOp::Scale { factor: f1, .. }) => {
                let rel = [
                    f1[0] / f0[0].max(1e-4),
                    f1[1] / f0[1].max(1e-4),
                    f1[2] / f0[2].max(1e-4),
                ];
                Some((*element, pose_scale_about_mm(*pivot_mm, rel)))
            }
            _ => None,
        },
        _ => None,
    }
}

/// Build the `PartAction` for whole-part transform kinds (`PartMove`, `PartRotateZ`, `PartTilt`, `PartScale`).
fn part_action_for_kind(kind: &LastOpKind) -> Option<PartAction> {
    Some(match kind {
        LastOpKind::PartMove { object, base_origin, base_z, base_rotate, delta, .. } => PartAction::Place {
            object: object.clone(),
            at: [round3(base_origin[0] + delta[0]), round3(base_origin[1] + delta[1])],
            z: base_z.map(|z| round3(z + delta[2])),
            rotate: *base_rotate,
        },
        LastOpKind::PartRotateZ { object, base_origin, base_z, base_rotate, pivot, deg, .. } => {
            let r = wrap_deg_180(*base_rotate + *deg);
            let (s, c) = deg.to_radians().sin_cos();
            let rx = base_origin[0] - pivot[0];
            let ry = base_origin[1] - pivot[1];
            let at = [round3(pivot[0] + c * rx - s * ry), round3(pivot[1] + s * rx + c * ry)];
            PartAction::Place { object: object.clone(), at, z: *base_z, rotate: r }
        }
        LastOpKind::PartTilt { object, axis, deg, pivot, .. } => PartAction::Tilt {
            object: object.clone(),
            axis: *axis,
            deg: *deg,
            pivot: Some(*pivot),
        },
        LastOpKind::PartScale { object, base_scale, factor, .. } => PartAction::Scale {
            object: object.clone(),
            scale: [
                round3(base_scale[0] * factor[0]),
                round3(base_scale[1] * factor[1]),
                round3(base_scale[2] * factor[2]),
            ],
        },
        _ => return None,
    })
}

/// How a whole-part transform amend executes on the worker (mirroring `App::part_action`:
/// `plate_edit::moves` when bed-resting placement applies, otherwise `plate_edit::edits` for
/// Design-view 3D Z moves, non-dropped rotations, Design-view tilts, and all part scales).
pub(crate) enum PartAmend {
    Place(Vec<fab_ai::PartMove>),
    Edit(Vec<fab_model::Change>),
}

/// Resolve a whole-part transform `LastOpKind` against its pre-gesture `BaseSnapshot`.
pub(crate) fn compute_part_amend(kind: &LastOpKind, base: &BaseSnapshot) -> Result<PartAmend, String> {
    let action = part_action_for_kind(kind).ok_or_else(|| "unsupported transform adjustment".to_string())?;
    if let Some(moves) = plate_edit::moves(&base.evaluated, &action, base.modeling).filter(|m| !m.is_empty()) {
        return Ok(PartAmend::Place(moves));
    }
    plate_edit::edits(&base.compiled, &base.evaluated, &action).map(PartAmend::Edit)
}

/// Compute the full `Vec<fab_model::Change>` against `base` for any edit-backed `LastOpKind`.
pub(crate) fn compute_changes(kind: &LastOpKind, base: &BaseSnapshot) -> Result<Vec<fab_model::Change>, String> {
    let c = &base.compiled;
    let ev = &base.evaluated;
    match kind {
        LastOpKind::SketchSolidTransform { instance, base_splines, base_make, base_placement, op, pivot_mm, .. } => {
            let delta_pose = match op {
                SketchSolidTransformOp::Move { delta, .. } => pose_translate_mm(*delta),
                SketchSolidTransformOp::RotateZ { deg, pivot } => pose_rotate_z_about_mm(*pivot, *deg),
                SketchSolidTransformOp::Tilt { axis, deg, pivot } => {
                    let p_m = vec3((pivot[0] / 1000.0) as f32, (pivot[1] / 1000.0) as f32, (pivot[2] / 1000.0) as f32);
                    fab::tools::transform::pose_tilt(p_m, *axis, *deg)
                }
                SketchSolidTransformOp::Scale { factor, .. } => pose_scale_about_mm(*pivot_mm, *factor),
            };
            let action = fab::tools::transform::sketch_move_from_base(
                instance,
                base_splines,
                base_make.as_ref(),
                base_placement,
                &delta_pose,
            );
            plate_edit::edits(c, ev, &action)
        }
        LastOpKind::FeaturePlace { object, feature, gesture, pivot } => {
            let part = ev
                .plate
                .placed_parts()
                .position(|p| p.object == *object)
                .ok_or_else(|| format!("'{object}' is not on the plate"))?;
            let placed = fab_model::params::placed_about(c, ev, part, feature, *gesture, *pivot)?;
            placed
                .fields
                .iter()
                .map(|(k, v)| fab_model::params::edit(c, &base.params, k, v))
                .collect()
        }
        LastOpKind::AddPrimitive { kind, at, z, size, plane } => {
            let action = PartAction::AddPrimitive {
                kind: *kind,
                at: *at,
                z: *z,
                size: Some(*size),
                plane: *plane,
            };
            plate_edit::edits(c, ev, &action)
        }
        LastOpKind::SketchAdd { instance, section } => {
            let action = PartAction::SketchAdd { instance: instance.clone(), section: section.clone() };
            plate_edit::edits(c, ev, &action)
        }
        LastOpKind::SketchGrip { instance, base_spline, shape, .. } => {
            let spline = fab::tools::sketch::shaped(base_spline, *shape);
            let action = PartAction::SketchSet { instance: instance.clone(), splines: vec![spline] };
            plate_edit::edits(c, ev, &action)
        }
        LastOpKind::SketchDirectEdit { instance, base_splines, picked_points, mid, op } => {
            let values: Vec<f64> = match op {
                SketchDirectOp::Move { delta, allow_z, .. } => {
                    if *allow_z { vec![delta[0], delta[1], delta[2]] } else { vec![delta[0], delta[1]] }
                }
                SketchDirectOp::Rotate { deg }
                | SketchDirectOp::Tilt { deg, .. } => vec![*deg],
                SketchDirectOp::Scale { factor, uniform, .. } => {
                    if *uniform { vec![factor[0]] } else { vec![factor[0], factor[1]] }
                }
                SketchDirectOp::VertexTangent { turn_deg, softness, .. } => vec![*turn_deg, *softness],
            };
            let splines = fab::tools::sketch::apply_post_op_direct_edit(
                base_splines,
                picked_points,
                *mid,
                op,
                &values,
                base.modeling,
            );
            let action = PartAction::SketchSet { instance: instance.clone(), splines };
            plate_edit::edits(c, ev, &action)
        }
        LastOpKind::SketchOffset { instance, base_splines, dist } => {
            let first = base_splines.first().ok_or_else(|| "no base spline for offset".to_string())?;
            let section = curve_ops::offset_spline(first, *dist)
                .ok_or_else(|| "offset collapses the curve".to_string())?;
            let action = PartAction::SketchAdd { instance: instance.clone(), section };
            plate_edit::edits(c, ev, &action)
        }
        LastOpKind::FaceInset { instance, face, inset, .. } => {
            let section = fab::tools::face_inset::face_inset_sections(face, *inset)
                .into_iter()
                .next()
                .ok_or_else(|| "inset collapses the face boundary".to_string())?;
            let action = PartAction::SketchAdd { instance: instance.clone(), section };
            plate_edit::edits(c, ev, &action)
        }
        LastOpKind::SketchBridge { spline_a, spline_b, op, .. } => {
            let commit = curve_ops::build_bridge_commit(spline_a, spline_b, op)
                .ok_or_else(|| "cannot build bridge".to_string())?;
            match commit {
                BridgeCommit::Standalone { instance, section } => {
                    plate_edit::edits(c, ev, &PartAction::SketchAdd { instance, section })
                }
                BridgeCommit::Join { primary, remove } => {
                    plate_edit::edits(c, ev, &PartAction::SketchBridge { primary, remove })
                }
            }
        }
        LastOpKind::SketchEdgeLoopCut { instance, name, axis, cuts } => {
            plate_edit::edge_loop_cut_edits(c, instance, name, *axis, *cuts).map(|(e, _)| e)
        }
        LastOpKind::SketchMake { instance, make } => {
            plate_edit::edits(c, ev, &PartAction::SketchMake { instance: instance.clone(), make: make.clone() })
        }
        LastOpKind::SketchRemake { instance, name, make, .. } => plate_edit::edits(
            c,
            ev,
            &PartAction::SketchRemake { instance: instance.clone(), name: name.clone(), make: make.clone() },
        ),
        LastOpKind::SketchSurfaceExtrude { splines, target, height } => {
            if splines.len() == 1 {
                let (inst, sp) = &splines[0];
                merge::surface_extrude_plan(c, ev, inst, sp, target, *height).map(|p| p.changes)
            } else {
                merge::surface_extrude_many_plan(c, ev, splines, target, *height).map(|p| p.changes)
            }
        }
        LastOpKind::SketchProjectExtrude { instance, spline, target, dir, height, conformal } => {
            project::project_extrude_plan(c, ev, instance, spline, target, *dir, *height, *conformal)
                .map(|p| p.changes)
        }
        LastOpKind::RoundCommand(snap) => {
            let Some((tpl, abs_v, _)) = snap.resolve(snap.value) else {
                return Ok(Vec::new());
            };
            Ok(tpl.changes(abs_v))
        }
        LastOpKind::ParamHandle { key, value, .. } => {
            let ch = fab_model::params::edit(c, &base.params, key, &param_view::model_value(value))?;
            Ok(vec![ch])
        }
        LastOpKind::Array { params, targets, pivot, full_copy, .. } => match targets {
            ArrayTargets::Splines { instance, splines, .. } => {
                let (piv, copies) = array::copies_for_params_2d(params, [pivot[0], pivot[1]]);
                plate_edit::edits(
                    c,
                    ev,
                    &PartAction::SketchArray {
                        instance: instance.clone(),
                        splines: splines.clone(),
                        pivot: piv,
                        copies,
                    },
                )
            }
            ArrayTargets::Objects(objects) => {
                let (piv, copies) = array::copies_for_params_3d(params, *pivot);
                plate_edit::edits(
                    c,
                    ev,
                    &PartAction::ObjectArray {
                        objects: objects.clone(),
                        pivot: piv,
                        copies,
                        full_copy: *full_copy,
                    },
                )
            }
        },
        LastOpKind::BedAreaOp { no_trees, object, area, z } => {
            if *no_trees {
                shape_edit::no_trees_on_plate(c, ev, *area).map(|(ch, _, _)| ch)
            } else {
                let obj = object.as_deref().ok_or_else(|| "no target object".to_string())?;
                shape_edit::settings_on_plate(c, ev, obj, *area, *z).map(|(ch, _, _)| ch)
            }
        }
        _ => Err("operation uses dedicated amend path".into()),
    }
}

fn test_cube_placement(
    start_center: [f64; 3],
    start_size: [f64; 3],
    start_turn: [f64; 3],
    op: &TestCubeOp,
) -> ([f64; 3], [f64; 3], [f64; 3]) {
    match op {
        TestCubeOp::Move { delta, .. } => (
            [start_center[0] + delta[0], start_center[1] + delta[1], start_center[2] + delta[2]],
            start_size,
            start_turn,
        ),
        TestCubeOp::RotateZ { deg } => (
            start_center,
            start_size,
            [start_turn[0], start_turn[1], wrap_deg_180(start_turn[2] + deg)],
        ),
        TestCubeOp::FaceResize { axis, sign, size_mm } => {
            let along = *size_mm - start_size[*axis];
            let (c, s) = fab::tools::test_cube::face_dragged(start_center, start_size, start_turn, *axis, *sign, along);
            (c, s, start_turn)
        }
    }
}

impl App {
    /// Capture a cheap refcounted snapshot of the current committed program + evaluated plate
    /// immediately before submitting an amendable viewport commit job.
    pub(crate) fn capture_post_op_base(&self) -> Option<BaseSnapshot> {
        let (compiled, params) = self.program.as_ref()?;
        let evaluated = self.plate.as_ref()?;
        Some(BaseSnapshot {
            compiled: compiled.clone(),
            params: params.clone(),
            evaluated: evaluated.clone(),
            modeling: self.state.modeling(),
            bed_id: self.status.switched,
        })
    }

    /// Best-effort 3D plate anchor (mm) for an object or active selection.
    pub(crate) fn post_op_anchor_for_object(&self, object: Option<&str>) -> [f64; 3] {
        if let Some(obj) = object {
            if let Some(p) = self.state.plate.parts.iter().find(|p| p.object == obj) {
                return [
                    0.5 * (p.min_mm[0] + p.max_mm[0]),
                    0.5 * (p.min_mm[1] + p.max_mm[1]),
                    0.5 * (p.min_mm[2] + p.max_mm[2]),
                ];
            }
        }
        if let Some(el) = self.state.scene_state.selection.active {
            if let Some(i) = self.state.plate.part_of(el) {
                let p = &self.state.plate.parts[i];
                return [
                    0.5 * (p.min_mm[0] + p.max_mm[0]),
                    0.5 * (p.min_mm[1] + p.max_mm[1]),
                    0.5 * (p.min_mm[2] + p.max_mm[2]),
                ];
            }
        }
        [0.0, 0.0, 20.0]
    }

    /// Best-effort 3D plate anchor (mm) for a sketch spline `(instance, spline)`.
    pub(crate) fn post_op_anchor_for_spline(&self, instance: &str, name: &str) -> [f64; 3] {
        if let Some(sp) = self.state.plate.sketches.iter().find(|s| s.instance == instance && s.name == name) {
            if !sp.points.is_empty() {
                let n = sp.points.len() as f64;
                let uv = [
                    sp.points.iter().map(|p| p[0]).sum::<f64>() / n,
                    sp.points.iter().map(|p| p[1]).sum::<f64>() / n,
                ];
                return match sp.plane {
                    Some(pl) => pl.to_plate(uv, sp.z),
                    None => [uv[0], uv[1], sp.z],
                };
            }
        }
        self.post_op_anchor_for_object(None)
    }

    /// Called by `host_done` whenever a model worker job finishes.
    pub(crate) fn post_op_on_done(&mut self, cx: &mut Cx, done: &model_host::Done, switched_plate: bool) {
        if switched_plate {
            self.post_op.invalidate(cx);
            return;
        }
        // 1. Check if a pending initial commit just completed.
        if self.post_op.pending.as_ref().is_some_and(|p| p.job_id == done.id) {
            let pending = self.post_op.pending.take().unwrap();
            if done.ok {
                let mut kind = pending.kind;
                // Reflect any kernel cap back into the recorded committed value.
                if let Some((cap_val, _)) = &done.capped {
                    if let Some(c) = cap_val.num() {
                        match &mut kind {
                            LastOpKind::RoundCommand(snap) => {
                                snap.value = if snap.bidirectional() && snap.value < 0.0 { -c.abs() } else { c };
                            }
                            LastOpKind::SeamBevel { value, .. } => *value = c.abs(),
                            LastOpKind::ParamHandle { value: ParamValue::Num(v), .. } => *v = c,
                            _ => {}
                        }
                    }
                }
                self.post_op.last = Some(LastOp {
                    undo_seq: done.status.undo,
                    kind,
                    anchor_mm: pending.anchor_mm,
                    pane: pending.pane,
                    base: pending.base,
                });
                if self.post_op.open_when_ready {
                    self.post_op.open_when_ready = false;
                    self.open_last_op_dim(cx);
                }
            } else {
                self.post_op.open_when_ready = false;
            }
            return;
        }

        // 2. Check if our active `Job::Amend` just completed.
        if self.post_op.active_amend.as_ref().is_some_and(|(id, _, _)| *id == done.id) {
            let (_, mut updated_kind, sync_round) = self.post_op.active_amend.take().unwrap();
            if self.post_op.nudge_active {
                self.state.scene_state.set_nudge(None);
                self.post_op.nudge_active = false;
            }
            if done.ok {
                let mut capped_val: Option<f64> = None;
                if let Some((cap_val, _)) = &done.capped {
                    if let Some(c) = cap_val.num() {
                        capped_val = Some(c);
                        match &mut updated_kind {
                            LastOpKind::RoundCommand(snap) => {
                                snap.value = if snap.bidirectional() && snap.value < 0.0 { -c.abs() } else { c };
                            }
                            LastOpKind::SeamBevel { value, .. } => *value = c.abs(),
                            LastOpKind::ParamHandle { value: ParamValue::Num(v), .. } => *v = c,
                            _ => {}
                        }
                    }
                }
                if let Some(last) = &mut self.post_op.last {
                    // Refresh `ElementId` if the scene re-indexed elements after rebuild.
                    refresh_element_id(&mut updated_kind, &self.state);
                    last.kind = updated_kind;
                    if done.status.undo.is_some() {
                        last.undo_seq = done.status.undo;
                    }
                }
                if let Some((key, val)) = sync_round {
                    let final_v = capped_val.unwrap_or(val);
                    self.sync_round_after_post_op(cx, &key, final_v);
                }
                if self.post_op.open_when_ready {
                    self.post_op.open_when_ready = false;
                    self.open_last_op_dim(cx);
                }
            } else {
                self.post_op.open_when_ready = false;
                if !done.text.is_empty() && model_host::reason(&done.text) != "cancelled" {
                    self.state.ui.notices.error(
                        NoticeView::Plate,
                        format!("Adjustment failed: {}", crate::modeling_failure_why(&done.text)),
                    );
                }
            }
            self.state.ui.test_drag = None;
            fab::ui::redraw_plates(cx, &self.ui, &[ids!(viewport), ids!(tool_overlay)]);
            return;
        }

        // 3. Any unrelated model change or undo/redo whose undo_top diverged invalidates `last`.
        if done.model_changed {
            let stale = self
                .post_op
                .last
                .as_ref()
                .is_some_and(|l| l.undo_seq != done.status.undo);
            if stale {
                self.post_op.invalidate(cx);
            }
        }
    }

    /// Dispatch a `PostOpAction` emitted by `fab::tools::post_op` (Tab / typing / Enter / Esc / click).
    pub(crate) fn post_op_action(&mut self, cx: &mut Cx, action: &PostOpAction) {
        match action {
            PostOpAction::RequestOpen => self.handle_post_op_request_open(cx),
            PostOpAction::Preview(values) => self.handle_post_op_preview(cx, values),
            PostOpAction::Commit(values) => self.handle_post_op_commit(cx, values),
            PostOpAction::Cancel => self.handle_post_op_cancel(cx),
        }
    }

    fn handle_post_op_request_open(&mut self, cx: &mut Cx) {
        let pane = self.state.view.active_plate();
        // 1. Live in-flight interactive Array mode gets immediate floating Tab inputs.
        if array::active() {
            if let Some((spec, saved)) = array::active_post_op_spec(pane) {
                self.post_op.open = Some(OpenSession::LiveArray { saved });
                ui_post_op::open(cx, spec);
                return;
            }
        }
        // 2. If a recent amendable commit or amend is still finishing on the worker, open as soon as it lands.
        if self.post_op.pending.is_some() || self.post_op.active_amend.is_some() {
            self.post_op.open_when_ready = true;
            return;
        }
        // 3. Open the most recent committed 3D operation if it is still at the top of the undo stack.
        if self.open_last_op_dim(cx) {
            return;
        }
        // 4. Fallback: selected Sheet/Wall Height & Thickness inline Tab editor.
        if fab::tools::sketch::open_selected_wall_dim(cx, &self.state, pane) {
            fab::tools::sync_creation_ime(cx);
        }
    }

    fn open_last_op_dim(&mut self, cx: &mut Cx) -> bool {
        let Some(last) = self.post_op.last.as_mut() else {
            return false;
        };
        // Verify the model hasn't moved on via undo/redo/AI/other commits.
        if last.base.is_some() && last.undo_seq != self.status.undo {
            self.post_op.invalidate(cx);
            return false;
        }
        refresh_element_id(&mut last.kind, &self.state);
        last.pane = self.state.view.active_plate();
        let Some(spec) = build_spec(last) else {
            return false;
        };
        self.post_op.open = Some(OpenSession::LastOp);
        ui_post_op::open(cx, spec);
        true
    }

    fn handle_post_op_preview(&mut self, cx: &mut Cx, values: &[f64]) {
        let Some(open) = self.post_op.open.clone() else { return };
        match open {
            OpenSession::LiveArray { .. } => {
                array::preview_post_op(cx, values);
            }
            OpenSession::LastOp => {
                let Some(last) = self.post_op.last.clone() else { return };
                let target = apply_values_to_kind(&last.kind, values);

                // A. Fast 60 FPS GPU nudge preview for whole-part and sketch-solid transforms.
                if let Some((el, pose)) = gpu_nudge_between(&last.kind, &target) {
                    self.state.scene_state.set_nudge(Some((el, pose)));
                    self.post_op.nudge_active = true;
                    fab::ui::redraw_plates(cx, &self.ui, &[ids!(viewport), ids!(tool_overlay)]);
                    return;
                }

                // B. Direct immediate viewport ops (Pose, Section, TestCube).
                match &target {
                    LastOpKind::Pose { kind } => {
                        match kind {
                            PoseGestureKind::Scalar { joint, value, .. } => {
                                self.pose.amend_joint(*joint, *value, &mut self.state);
                            }
                            PoseGestureKind::Ball { joint, angles, .. } => {
                                self.pose.amend_ball(*joint, *angles, &mut self.state);
                            }
                        }
                        fab::ui::redraw_plates(cx, &self.ui, &[ids!(viewport), ids!(pose_tool), ids!(pose_bar), ids!(tool_overlay)]);
                        return;
                    }
                    LastOpKind::Section { handle, offset_mm } => {
                        let mut sec = self.state.scene_state.section.clone();
                        let limits = self.state.scene.bounds;
                        fab::tools::section::apply_handle(&mut sec, *handle, (*offset_mm / 1000.0) as f32, &limits);
                        self.dispatch(cx, &ShellAction::SetSection(sec));
                        fab::ui::redraw_plates(cx, &self.ui, &[ids!(viewport), ids!(tool_overlay)]);
                        return;
                    }
                    LastOpKind::TestCube { name, start_center, start_size, start_turn, pose, op } => {
                        let (center, size, turn) = test_cube_placement(*start_center, *start_size, *start_turn, op);
                        self.state.ui.test_drag = Some(TestDrag { name: name.clone(), center, size, turn, pose: *pose });
                        fab::ui::redraw_plates(cx, &self.ui, &[ids!(viewport), ids!(tool_overlay)]);
                        return;
                    }
                    LastOpKind::SeamBevel { instance, value, chamfer, .. } => {
                        self.post_op.worker_preview_active = true;
                        self.part_action(cx, &PartAction::SeamBevelPreview(Some((instance.clone(), *value, *chamfer))));
                        return;
                    }
                    LastOpKind::FaceTransform { object, picks, pre_picks, label, origin, frame, op } => {
                        if let (Some(seq), Some(host)) = (last.undo_seq, &mut self.host) {
                            self.post_op.worker_preview_active = true;
                            let gen = host.preview_face_transform_on_base(
                                seq,
                                "post_op".into(),
                                object.clone(),
                                picks.clone(),
                                pre_picks.clone(),
                                label.clone(),
                                *origin,
                                *frame,
                                op.clone(),
                            );
                            self.preview_latest = gen;
                        }
                        return;
                    }
                    LastOpKind::ForceLoad { .. } => {
                        // Force loads wait for commit (re-solving FEA on each keystroke would stall).
                        return;
                    }
                    _ => {}
                }

                // C. Worker preview on the pre-gesture base snapshot `S0` for all edit-backed ops.
                if let (Some(seq), Some(base), Some(host)) = (last.undo_seq, &last.base, &mut self.host) {
                    match compute_changes(&target, base) {
                        Ok(changes) => {
                            self.post_op.worker_preview_active = true;
                            let pv = fab_model::params::PValue::Num(values.first().copied().unwrap_or(0.0));
                            let gen = host.preview_changes_on_base(seq, "post_op".into(), pv, changes);
                            self.preview_latest = gen;
                        }
                        Err(msg) => {
                            self.state.ui.notices.error(NoticeView::Plate, msg);
                            self.notice_is_preview = true;
                            cx.redraw_all();
                        }
                    }
                }
            }
        }
    }

    fn handle_post_op_commit(&mut self, cx: &mut Cx, values: &[f64]) {
        let Some(open) = self.post_op.open.take() else { return };
        match open {
            OpenSession::LiveArray { .. } => {
                array::commit_post_op(cx, values);
            }
            OpenSession::LastOp => {
                let Some(last) = self.post_op.last.clone() else { return };
                let target = apply_values_to_kind(&last.kind, values);

                // Cancel any active worker preview before queuing the amend commit.
                if self.post_op.worker_preview_active {
                    self.post_op.worker_preview_active = false;
                    if let Some(host) = &mut self.host {
                        self.preview_floor = host.cancel_preview();
                    }
                }

                // A. Immediate non-model ops (Pose, Section).
                match &target {
                    LastOpKind::Pose { kind } => {
                        match kind {
                            PoseGestureKind::Scalar { joint, value, .. } => {
                                self.pose.amend_joint(*joint, *value, &mut self.state);
                            }
                            PoseGestureKind::Ball { joint, angles, .. } => {
                                self.pose.amend_ball(*joint, *angles, &mut self.state);
                            }
                        }
                        if let Some(l) = &mut self.post_op.last {
                            l.kind = target;
                        }
                        fab::ui::redraw_plates(cx, &self.ui, &[ids!(viewport), ids!(pose_tool), ids!(pose_bar), ids!(tool_overlay)]);
                        return;
                    }
                    LastOpKind::Section { handle, offset_mm } => {
                        let mut sec = self.state.scene_state.section.clone();
                        let limits = self.state.scene.bounds;
                        fab::tools::section::apply_handle(&mut sec, *handle, (*offset_mm / 1000.0) as f32, &limits);
                        self.dispatch(cx, &ShellAction::SetSection(sec));
                        if let Some(l) = &mut self.post_op.last {
                            l.kind = target;
                        }
                        fab::ui::redraw_plates(cx, &self.ui, &[ids!(viewport), ids!(tool_overlay)]);
                        return;
                    }
                    _ => {}
                }

                // B. Model-backed operations amend the top undo step (`seq`) in place.
                let Some(seq) = last.undo_seq else {
                    self.clear_post_op_preview_state(cx);
                    return;
                };
                if self.status.undo != Some(seq) {
                    self.clear_post_op_preview_state(cx);
                    self.post_op.invalidate(cx);
                    return;
                }

                // Keep the GPU nudge visually pinned at the target pose while the amend rebuilds
                // so there is zero frame flash back to the pre-Tab pose!
                if let Some((el, pose)) = gpu_nudge_between(&last.kind, &target) {
                    self.state.scene_state.set_nudge(Some((el, pose)));
                    self.post_op.nudge_active = true;
                }

                let Some(host) = &mut self.host else {
                    self.clear_post_op_preview_state(cx);
                    return;
                };

                let (job_id, sync_round) = match &target {
                    LastOpKind::PartMove { .. }
                    | LastOpKind::PartRotateZ { .. }
                    | LastOpKind::PartTilt { .. }
                    | LastOpKind::PartScale { .. } => {
                        let Some(base) = &last.base else {
                            self.clear_post_op_preview_state(cx);
                            return;
                        };
                        match compute_part_amend(&target, base) {
                            Ok(PartAmend::Place(moves)) => (host.amend_place(seq, moves), None),
                            Ok(PartAmend::Edit(edits)) => (host.amend_edit(seq, edits), None),
                            Err(msg) => {
                                self.clear_post_op_preview_state(cx);
                                self.state.ui.notices.error(NoticeView::Plate, msg);
                                cx.redraw_all();
                                return;
                            }
                        }
                    }
                    LastOpKind::FaceTransform { object, picks, pre_picks, label, origin, frame, op } => (
                        host.amend_face_transform(
                            seq,
                            object.clone(),
                            picks.clone(),
                            pre_picks.clone(),
                            label.clone(),
                            *origin,
                            *frame,
                            op.clone(),
                        ),
                        None,
                    ),
                    LastOpKind::RoundCommand(snap) => {
                        let Some((template, abs_v, is_clear)) = snap.resolve(snap.value) else {
                            self.clear_post_op_preview_state(cx);
                            return;
                        };
                        let id = if snap.field || is_clear {
                            host.amend_edit(seq, template.changes(abs_v))
                        } else if snap.bidirectional() && snap.signed_param.is_none() {
                            host.amend_command(seq, template, abs_v, 0.0, 0.0, snap.decimals)
                        } else {
                            host.amend_command(seq, template, abs_v, snap.start_v, snap.start_v, snap.decimals)
                        };
                        (id, Some((snap.key.clone(), if is_clear { 0.0 } else { snap.value })))
                    }
                    LastOpKind::SeamBevel { instance, value, chamfer, .. } => {
                        (host.amend_seam_bevel(seq, instance.clone(), *value, *chamfer, 0.0), None)
                    }
                    LastOpKind::ParamHandle { key, value, .. } => {
                        (host.amend_param(seq, key, param_view::model_value(value), None, None), None)
                    }
                    LastOpKind::TestCube { name, start_center, start_size, start_turn, pose, op } => {
                        let (center, size, turn) = test_cube_placement(*start_center, *start_size, *start_turn, op);
                        let edit = fab_model::project::TestEdit::Set {
                            name: name.clone(),
                            center: Some(center),
                            size: Some(size),
                            turn: Some(turn),
                            pose: Some(*pose),
                            on: None,
                            brim: None,
                            to: None,
                        };
                        (host.amend_test_prints(seq, vec![edit]), None)
                    }
                    LastOpKind::ForceLoad { object, index, value, frame, .. } => {
                        let bed = last.base.as_ref().map_or(self.status.switched, |b| b.bed_id);
                        let act = PartAction::Study {
                            object: object.clone(),
                            edit: StudyEdit::Set { index: *index, value: *value },
                        };
                        (host.amend_paint_edit(seq, bed, act, *frame), None)
                    }
                    _ => {
                        let Some(base) = &last.base else {
                            self.clear_post_op_preview_state(cx);
                            return;
                        };
                        match compute_changes(&target, base) {
                            Ok(edits) => {
                                let id = host.amend_edit(seq, edits);
                                let amend_caps = match &target {
                                    LastOpKind::SketchSurfaceExtrude { splines, target: surf_target, height } => {
                                        let plan_res = if splines.len() == 1 {
                                            merge::surface_extrude_plan(&base.compiled, &base.evaluated, &splines[0].0, &splines[0].1, surf_target, *height)
                                        } else {
                                            merge::surface_extrude_many_plan(&base.compiled, &base.evaluated, splines, surf_target, *height)
                                        };
                                        plan_res
                                            .ok()
                                            .map(|p| crate::surface_extrude_cap_targets(&base.compiled, splines, *height, (p.instance, p.object_name)))
                                            .unwrap_or_default()
                                    }
                                    LastOpKind::SketchMake { instance, make } => {
                                        let act = PartAction::SketchMake { instance: instance.clone(), make: make.clone() };
                                        let created = plate_edit::sketch_make_created(&base.compiled, &act);
                                        crate::sketch_make_cap_targets(&base.compiled, &act, &created)
                                    }
                                    _ => Vec::new(),
                                };
                                if !amend_caps.is_empty() {
                                    self.cap_select_job = Some((id, amend_caps));
                                }
                                (id, None)
                            }
                            Err(msg) => {
                                self.clear_post_op_preview_state(cx);
                                self.state.ui.notices.error(NoticeView::Plate, msg);
                                cx.redraw_all();
                                return;
                            }
                        }
                    }
                };
                self.post_op.active_amend = Some((job_id, target, sync_round));
                cx.redraw_all();
            }
        }
    }

    fn handle_post_op_cancel(&mut self, cx: &mut Cx) {
        let Some(open) = self.post_op.open.take() else { return };
        match open {
            OpenSession::LiveArray { saved } => {
                array::cancel_post_op(cx, &saved);
            }
            OpenSession::LastOp => {
                if let Some(last) = self.post_op.last.clone() {
                    match &last.kind {
                        LastOpKind::Pose { kind } => match kind {
                            PoseGestureKind::Scalar { joint, value, .. } => {
                                self.pose.amend_joint(*joint, *value, &mut self.state);
                            }
                            PoseGestureKind::Ball { joint, angles, .. } => {
                                self.pose.amend_ball(*joint, *angles, &mut self.state);
                            }
                        },
                        LastOpKind::Section { handle, offset_mm } => {
                            let mut sec = self.state.scene_state.section.clone();
                            let limits = self.state.scene.bounds;
                            fab::tools::section::apply_handle(&mut sec, *handle, (*offset_mm / 1000.0) as f32, &limits);
                            self.dispatch(cx, &ShellAction::SetSection(sec));
                        }
                        LastOpKind::SeamBevel { .. } => {
                            self.part_action(cx, &PartAction::SeamBevelPreview(None));
                        }
                        _ => {}
                    }
                }
                self.clear_post_op_preview_state(cx);
            }
        }
    }

    fn clear_post_op_preview_state(&mut self, cx: &mut Cx) {
        if self.post_op.nudge_active {
            self.state.scene_state.set_nudge(None);
            self.post_op.nudge_active = false;
        }
        if self.post_op.worker_preview_active {
            self.post_op.worker_preview_active = false;
            if let Some(host) = &mut self.host {
                self.preview_floor = host.cancel_preview();
            }
            self.restore_committed(cx);
        }
        self.state.ui.test_drag = None;
        fab::ui::redraw_plates(cx, &self.ui, &[ids!(viewport), ids!(tool_overlay)]);
    }

    /// Record a `LastOp` from a staged `GestureHint` + committed `job_id` + pre-commit `base`.
    pub(crate) fn stage_post_op_from_hint(
        &mut self,
        job_id: u64,
        hint: GestureHint,
        base: Option<BaseSnapshot>,
    ) {
        match hint {
            GestureHint::PartMove { object, element, base_origin, base_z, base_rotate, delta, axis_focus, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::PartMove { object, element, base_origin, base_z, base_rotate, delta, axis_focus },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::PartRotateZ { object, element, base_origin, base_z, base_rotate, pivot, deg, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::PartRotateZ { object, element, base_origin, base_z, base_rotate, pivot, deg },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::PartTilt { object, element, axis, deg, pivot, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::PartTilt { object, element, axis: axis as u8, deg, pivot },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::PartScale { object, element, base_scale, factor, uniform, axis_focus, pivot_mm, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::PartScale { object, element, base_scale, factor, uniform, axis_focus, pivot_mm },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::SketchSolidTransform { instance, object, element, base_splines, base_make, base_placement, op, pivot_mm, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::SketchSolidTransform { instance, object, element, base_splines, base_make, base_placement, op, pivot_mm },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::SketchGrip { instance, base: base_spline, shape, grip, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::SketchGrip { instance, base_spline, shape, grip },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::SketchDirectEdit { instance, base_splines, picked_points, mid, op, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::SketchDirectEdit { instance, base_splines, picked_points, mid, op },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::SketchOffset { instance, base_splines, dist, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::SketchOffset { instance, base_splines, dist },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::FaceInset { instance, face, inset, max_inset, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::FaceInset { instance, face, inset, max_inset },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::SketchBridge { spline_a, spline_b, op, anchor_mm, pane, .. } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::SketchBridge { spline_a, spline_b, op },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::Array { kind, params, targets, pivot, full_copy, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::Array { kind, params, targets, pivot, full_copy },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::TestCube { name, start_center, start_size, start_turn, pose, op, anchor_mm, pane } => {
                self.post_op.stage_pending(
                    job_id,
                    LastOpKind::TestCube { name, start_center, start_size, start_turn, pose, op },
                    anchor_mm,
                    pane,
                    base,
                );
            }
            GestureHint::Pose { kind, anchor_mm, pane } => {
                self.post_op.set_immediate(LastOpKind::Pose { kind }, anchor_mm, pane, self.status.undo);
            }
            GestureHint::Section { handle, offset_mm, anchor_mm, pane } => {
                self.post_op.set_immediate(LastOpKind::Section { handle, offset_mm }, anchor_mm, pane, self.status.undo);
            }
            GestureHint::ForceLoad { .. } | GestureHint::ParamHandle { .. } => {}
        }
    }
}

/// Keep `ElementId` pointing at the latest scene element for the target object after a rebuild.
fn refresh_element_id(kind: &mut LastOpKind, state: &AppState) {
    let find_el = |obj: &str| state.plate.parts.iter().find(|p| p.object == obj).and_then(|p| p.element);
    match kind {
        LastOpKind::PartMove { object, element, .. }
        | LastOpKind::PartRotateZ { object, element, .. }
        | LastOpKind::PartTilt { object, element, .. }
        | LastOpKind::PartScale { object, element, .. }
        | LastOpKind::SketchSolidTransform { object, element, .. } => {
            if let Some(el) = find_el(object) {
                *element = el;
            }
        }
        _ => {}
    }
}

/// Inspect `PartAction` + optional staged `GestureHint` to stage a `PendingLastOp` for any
/// action dispatched through `part_action`'s `plate_edit::edits` / `plate_edit::moves` paths.
pub(crate) fn stage_from_part_action(
    app: &mut App,
    job_id: u64,
    action: &PartAction,
    hint: Option<GestureHint>,
    base: Option<BaseSnapshot>,
) {
    if let Some(h) = hint {
        app.stage_post_op_from_hint(job_id, h, base);
        return;
    }
    let pane = app.state.view.active_plate();
    match action {
        PartAction::AddPrimitive { kind, at, z, size: Some(size), plane } => {
            let anchor_mm = match plane {
                Some(pl) => pl.to_plate(*at, *z),
                None => [at[0], at[1], *z],
            };
            app.post_op.stage_pending(
                job_id,
                LastOpKind::AddPrimitive { kind: *kind, at: *at, z: *z, size: *size, plane: *plane },
                anchor_mm,
                pane,
                base,
            );
        }
        PartAction::SketchAdd { instance, section } => {
            let uv = section.shape.map(|s| s.center).or_else(|| section.text.as_ref().map(|t| t.center)).unwrap_or_else(|| {
                section.points.last().copied().unwrap_or([0.0, 0.0])
            });
            let anchor_mm = match section.plane {
                Some(pl) => pl.to_plate(uv, section.z),
                None => [uv[0], uv[1], section.z],
            };
            app.post_op.stage_pending(
                job_id,
                LastOpKind::SketchAdd { instance: instance.clone(), section: section.clone() },
                anchor_mm,
                pane,
                base,
            );
        }
        PartAction::SketchMake { instance, make } => {
            if sketch_make_fields(make, None).is_some() {
                let anchor_mm = match make {
                    SketchMake::Extrude { of, .. } | SketchMake::Wall { of, .. } | SketchMake::Lathe { of, .. } => {
                        app.post_op_anchor_for_spline(instance, of)
                    }
                    SketchMake::Loft { of, .. } => of
                        .first()
                        .map(|n| app.post_op_anchor_for_spline(instance, n))
                        .unwrap_or_else(|| app.post_op_anchor_for_object(None)),
                    _ => app.post_op_anchor_for_object(None),
                };
                app.post_op.stage_pending(
                    job_id,
                    LastOpKind::SketchMake { instance: instance.clone(), make: make.clone() },
                    anchor_mm,
                    pane,
                    base,
                );
            }
        }
        PartAction::SketchRemake { instance, name, make } => {
            let old_make = app
                .state
                .plate
                .sketch_solids
                .iter()
                .find(|(i, n, _)| i == instance && n == name)
                .map(|(_, _, m)| m.clone());
            if sketch_make_fields(make, old_make.as_ref()).is_some() {
                let obj = format!("{instance}/{name}");
                let anchor_mm = app.post_op_anchor_for_object(Some(&obj));
                app.post_op.stage_pending(
                    job_id,
                    LastOpKind::SketchRemake { instance: instance.clone(), name: name.clone(), old_make, make: make.clone() },
                    anchor_mm,
                    pane,
                    base,
                );
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotate_z_fields_and_values_roundtrip() {
        let kind = LastOpKind::PartRotateZ {
            object: "box1/box1".into(),
            element: ElementId(1),
            base_origin: [10.0, 0.0],
            base_z: Some(0.0),
            base_rotate: 15.0,
            pivot: [0.0, 0.0],
            deg: 37.4,
        };
        let (title, fields, focus) = kind_fields(&kind).expect("rotate fields");
        assert_eq!(title, "Rotate Z");
        assert_eq!(focus, 0);
        assert_eq!(fields.len(), 1);
        assert!((fields[0].value - 37.4).abs() < 1e-6);

        let updated = apply_values_to_kind(&kind, &[90.0]);
        let LastOpKind::PartRotateZ { deg, .. } = updated else { panic!("expected PartRotateZ") };
        assert!((deg - 90.0).abs() < 1e-6);

        // GPU nudge from 37.4° to 90.0° rotates by +52.6° around Z about the pivot (0,0).
        let (el, pose) = gpu_nudge_between(&kind, &updated).expect("gpu nudge");
        assert_eq!(el, ElementId(1));
        let expected_c = (90.0 - 37.4_f64).to_radians().cos() as f32;
        assert!((pose[0][0] - expected_c).abs() < 1e-4);
    }

    #[test]
    fn move_scale_extrude_primitive_edgeloop_fields_update_cleanly() {
        // 1. Move in Design mode exposes ΔX, ΔY, ΔZ with active axis focused.
        let mv = LastOpKind::PartMove {
            object: "box1/box1".into(),
            element: ElementId(2),
            base_origin: [0.0, 0.0],
            base_z: Some(5.0),
            base_rotate: 0.0,
            delta: [12.3, 0.0, 4.5],
            axis_focus: 2,
        };
        let (_, fields, focus) = kind_fields(&mv).unwrap();
        assert_eq!(fields.len(), 3);
        assert_eq!(focus, 2);
        let mv2 = apply_values_to_kind(&mv, &[20.0, -5.0, 10.0]);
        let (_, pose) = gpu_nudge_between(&mv, &mv2).unwrap();
        assert!((pose[0][3] - (20.0 - 12.3) as f32 / 1000.0).abs() < 1e-5);
        assert!((pose[2][3] - (10.0 - 4.5) as f32 / 1000.0).abs() < 1e-5);

        // 2. Uniform vs non-uniform Scale.
        let sc = LastOpKind::PartScale {
            object: "box1/box1".into(),
            element: ElementId(3),
            base_scale: [1.0, 1.0, 1.0],
            factor: [1.25, 1.25, 1.25],
            uniform: true,
            axis_focus: 0,
            pivot_mm: [0.0, 0.0, 0.0],
        };
        let (_, sfields, _) = kind_fields(&sc).unwrap();
        assert_eq!(sfields.len(), 1);
        let sc2 = apply_values_to_kind(&sc, &[2.0]);
        let LastOpKind::PartScale { factor, .. } = sc2 else { panic!() };
        assert_eq!(factor, [2.0, 2.0, 2.0]);

        // 3. Primitive Box exposes Width, Depth, Height.
        let prim = LastOpKind::AddPrimitive {
            kind: PrimitiveKind::Box,
            at: [0.0, 0.0],
            z: 0.0,
            size: PrimitiveSize::Box { width: 20.0, depth: 30.0, height: 15.0 },
            plane: None,
        };
        let (_, pfields, _) = kind_fields(&prim).unwrap();
        assert_eq!(pfields.len(), 3);
        let prim2 = apply_values_to_kind(&prim, &[40.0, 50.0, 25.0]);
        let LastOpKind::AddPrimitive { size: PrimitiveSize::Box { width, depth, height }, .. } = prim2 else { panic!() };
        assert_eq!((width, depth, height), (40.0, 50.0, 25.0));

        // 4. SketchRemake focuses the field that actually changed (e.g. Taper).
        let old = SketchMake::Extrude {
            of: "s1".into(), height: 20.0, taper: [1.0, 1.0], twist: 0.0,
            top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false,
        };
        let new_m = SketchMake::Extrude {
            of: "s1".into(), height: 20.0, taper: [0.75, 0.75], twist: 0.0,
            top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false,
        };
        let remake = LastOpKind::SketchRemake {
            instance: "sketch1".into(), name: "ext1".into(), old_make: Some(old), make: new_m,
        };
        let (_, rfields, rfocus) = kind_fields(&remake).unwrap();
        assert_eq!(rfocus, 1, "Taper field should be focused when taper changed");
        assert!((rfields[1].value - 0.75).abs() < 1e-6);

        // 5. EdgeLoopCut clamps integer cut count cleanly.
        let elc = LastOpKind::SketchEdgeLoopCut {
            instance: "sketch1".into(), name: "ext1".into(), axis: EdgeLoopAxis::Horizontal { span: 0 }, cuts: 3,
        };
        let elc2 = apply_values_to_kind(&elc, &[5.4]);
        let LastOpKind::SketchEdgeLoopCut { cuts, .. } = elc2 else { panic!() };
        assert_eq!(cuts, 5);
    }

    #[test]
    fn shape_array_pose_section_face_and_test_cube_fields() {
        // Circle & Rect shape grip updates
        let rect = SketchShape {
            kind: ShapeKind::Rect, center: [0.0, 0.0], size: [40.0, 20.0],
            corner: 3.0, sides: 4, turn: 0.0, height: 0.0,
        };
        let (_, rf, _) = shape_fields(&rect, Some(SketchGripKind::Rounding)).unwrap();
        assert_eq!(rf.len(), 1);
        let rect2 = apply_shape_values(&rect, Some(SketchGripKind::Rounding), &[6.0]);
        assert!((rect2.corner - 6.0).abs() < 1e-6);

        // FaceTransform Extrude
        let ft = LastOpKind::FaceTransform {
            object: "box1/box1".into(),
            picks: vec!["p1".into()],
            pre_picks: Vec::new(),
            label: "top".into(),
            origin: [0.0, 0.0, 10.0],
            frame: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            op: FaceTransformOp::Extrude { by: 8.5 },
        };
        let (_, ff, _) = kind_fields(&ft).unwrap();
        assert_eq!(ff.len(), 1);
        let ft2 = apply_values_to_kind(&ft, &[15.0]);
        let LastOpKind::FaceTransform { op: FaceTransformOp::Extrude { by }, .. } = ft2 else { panic!() };
        assert!((by - 15.0).abs() < 1e-6);

        // TestCube FaceResize recalculates center shift accurately
        let (c, s, _) = test_cube_placement(
            [0.0, 0.0, 10.0],
            [20.0, 20.0, 20.0],
            [0.0, 0.0, 0.0],
            &TestCubeOp::FaceResize { axis: 0, sign: 1.0, size_mm: 30.0 },
        );
        assert!((s[0] - 30.0).abs() < 1e-6);
        assert!((c[0] - 5.0).abs() < 1e-6);

        // Pose Ball clamps pitch/yaw to cone limit
        let pose = LastOpKind::Pose {
            kind: PoseGestureKind::Ball { joint: 0, label: "Shoulder".into(), angles: [10.0, -5.0, 0.0], cone_deg: 45.0 },
        };
        let pose2 = apply_values_to_kind(&pose, &[90.0, -60.0, 200.0]);
        let LastOpKind::Pose { kind: PoseGestureKind::Ball { angles, .. } } = pose2 else { panic!() };
        assert_eq!(angles, [45.0, -45.0, -160.0]);
    }

    #[test]
    fn part_transform_amends_stick_in_design_and_print_without_compounding() {
        use fab_ai::Session;
        use fab_model::Modelling;
        use fab_plate::machine::Machine;

        let make_session = || -> Session {
            let mut session = Session::new(Machine::dual_nozzle_350(), std::path::PathBuf::new(), Modelling::Exact);
            let src = format!("{}let body = m.box({{size: [20mm 20mm 20mm] at: [0 10mm 0]}})\nobject(body)\n", fab_model::program::EMPTY);
            let rep = session.commit(
                "seed",
                vec![fab_model::Change::AddInstance {
                    name: Some("box1".into()),
                    file: "box1.cad.splash".into(),
                    source: Some(src),
                    at: None,
                }],
            );
            assert!(rep.ok, "seed failed: {}", rep.text);
            session
        };
        let snapshot = |session: &Session, modeling: bool| -> BaseSnapshot {
            let compiled = session.compiled.clone().unwrap();
            let evaluated = session.last.clone().unwrap();
            let params = Arc::new(fab_model::params::model(&compiled, &evaluated));
            BaseSnapshot { compiled, params, evaluated, modeling, bed_id: 0 }
        };
        let run_amend = |session: &mut Session, seq: u64, amend: PartAmend| {
            let guard = session.model.begin_amend(seq).expect("begin_amend");
            if matches!(amend, PartAmend::Place(_)) {
                session.rebuild().expect("rebuild S0 before place amend");
            }
            let reply = match amend {
                PartAmend::Place(moves) => session.place_parts(&moves),
                PartAmend::Edit(edits) => session.commit("edit", edits),
            };
            assert!(reply.ok, "amend failed: {}", reply.text);
            session.model.finish_amend(guard, true);
            if reply.update.is_none() {
                session.rebuild().expect("rebuild after amend");
            }
        };

        // 1. Design-view 3D Z move (`base_z: Some`): amends via Edit (previously returned None & reverted!).
        {
            let mut session = make_session();
            let base = snapshot(&session, true);
            let info0 = plate_edit::plate_info(Some(&base.compiled), &base.evaluated, 1);
            let p0 = &info0.parts[0];
            let init_act = PartAction::Place {
                object: p0.object.clone(),
                at: [p0.origin[0], p0.origin[1]],
                z: Some(p0.origin[2] + 12.0),
                rotate: p0.rotate,
            };
            let init_edits = plate_edit::edits(&base.compiled, &base.evaluated, &init_act).unwrap();
            assert!(session.commit("edit", init_edits).ok);
            let seq = session.model.undo_top().unwrap();

            let committed = LastOpKind::PartMove {
                object: p0.object.clone(),
                element: ElementId(1),
                base_origin: [p0.origin[0], p0.origin[1]],
                base_z: Some(p0.origin[2]),
                base_rotate: p0.rotate,
                delta: [0.0, 0.0, 12.0],
                axis_focus: 2,
            };
            let adjusted = apply_values_to_kind(&committed, &[0.0, 0.0, 35.0]);
            let amend = compute_part_amend(&adjusted, &base).expect("Design Z move amends via edits");
            assert!(matches!(amend, PartAmend::Edit(_)));
            run_amend(&mut session, seq, amend);
            let ev1 = session.last.as_ref().unwrap();
            let info1 = plate_edit::plate_info(session.compiled.as_deref(), ev1, 2);
            assert!(
                (info1.parts[0].origin[2] - (p0.origin[2] + 35.0)).abs() < 0.05,
                "expected Z={}, got {}",
                p0.origin[2] + 35.0,
                info1.parts[0].origin[2]
            );
            assert_eq!(session.model.undo_top(), Some(seq), "amend preserves single undo step");
        }

        // 2. Dropped horizontal move (`base_z: None`): amends via Place WITHOUT compounding on S1!
        {
            let mut session = make_session();
            let base = snapshot(&session, true);
            let info0 = plate_edit::plate_info(Some(&base.compiled), &base.evaluated, 1);
            let p0 = &info0.parts[0];
            let init_act = PartAction::Place {
                object: p0.object.clone(),
                at: [p0.origin[0] + 15.0, p0.origin[1]],
                z: None,
                rotate: p0.rotate,
            };
            let init_moves = plate_edit::moves(&base.evaluated, &init_act, true).unwrap();
            assert!(session.place_parts(&init_moves).ok);
            let seq = session.model.undo_top().unwrap();

            let committed = LastOpKind::PartMove {
                object: p0.object.clone(),
                element: ElementId(1),
                base_origin: [p0.origin[0], p0.origin[1]],
                base_z: None,
                base_rotate: p0.rotate,
                delta: [15.0, 0.0, 0.0],
                axis_focus: 0,
            };
            let adjusted = apply_values_to_kind(&committed, &[40.0, 0.0]);
            let amend = compute_part_amend(&adjusted, &base).expect("dropped move amends via Place");
            assert!(matches!(amend, PartAmend::Place(_)));
            run_amend(&mut session, seq, amend);
            let ev1 = session.last.as_ref().unwrap();
            let info1 = plate_edit::plate_info(session.compiled.as_deref(), ev1, 2);
            assert!(
                (info1.parts[0].origin[0] - (p0.origin[0] + 40.0)).abs() < 0.05,
                "expected X={}, got {} (must not compound +15 + 40)",
                p0.origin[0] + 40.0,
                info1.parts[0].origin[0]
            );
        }

        // 3. Design-view Tilt (X rotation): amends via Edit (previously returned None & reverted!).
        {
            let mut session = make_session();
            let base = snapshot(&session, true);
            let info0 = plate_edit::plate_info(Some(&base.compiled), &base.evaluated, 1);
            let p0 = &info0.parts[0];
            let pivot = p0.center();
            let init_act = PartAction::Tilt { object: p0.object.clone(), axis: 0, deg: 22.0, pivot: Some(pivot) };
            let init_edits = plate_edit::edits(&base.compiled, &base.evaluated, &init_act).unwrap();
            assert!(session.commit("edit", init_edits).ok);
            let seq = session.model.undo_top().unwrap();

            let committed = LastOpKind::PartTilt {
                object: p0.object.clone(),
                element: ElementId(1),
                axis: 0,
                deg: 22.0,
                pivot,
            };
            let adjusted = apply_values_to_kind(&committed, &[90.0]);
            let amend = compute_part_amend(&adjusted, &base).expect("Design tilt amends via Edit");
            assert!(matches!(amend, PartAmend::Edit(_)));
            run_amend(&mut session, seq, amend);
            let ev1 = session.last.as_ref().unwrap();
            let info1 = plate_edit::plate_info(session.compiled.as_deref(), ev1, 2);
            assert!(
                (info1.parts[0].turn[0] - 90.0).abs() < 0.1,
                "expected Tilt X=90°, got {:?}",
                info1.parts[0].turn
            );
        }

        // 4. Part Scale (both Design & Print): amends via Edit (previously ALWAYS returned None!).
        {
            let mut session = make_session();
            let base = snapshot(&session, true);
            let info0 = plate_edit::plate_info(Some(&base.compiled), &base.evaluated, 1);
            let p0 = &info0.parts[0];
            let init_act = PartAction::Scale { object: p0.object.clone(), scale: [1.3, 1.3, 1.3] };
            let init_edits = plate_edit::edits(&base.compiled, &base.evaluated, &init_act).unwrap();
            assert!(session.commit("edit", init_edits).ok);
            let seq = session.model.undo_top().unwrap();

            let committed = LastOpKind::PartScale {
                object: p0.object.clone(),
                element: ElementId(1),
                base_scale: [1.0, 1.0, 1.0],
                factor: [1.3, 1.3, 1.3],
                uniform: true,
                axis_focus: 0,
                pivot_mm: p0.center(),
            };
            let adjusted = apply_values_to_kind(&committed, &[2.0]);
            let amend = compute_part_amend(&adjusted, &base).expect("Part scale amends via Edit");
            assert!(matches!(amend, PartAmend::Edit(_)));
            run_amend(&mut session, seq, amend);
            let ev1 = session.last.as_ref().unwrap();
            let info1 = plate_edit::plate_info(session.compiled.as_deref(), ev1, 2);
            assert!(
                (info1.parts[0].scale[0] - 2.0).abs() < 1e-3 && (info1.parts[0].scale[2] - 2.0).abs() < 1e-3,
                "expected Scale=2.0, got {:?}",
                info1.parts[0].scale
            );
        }
    }
}
