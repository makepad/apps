//! Interactive 3D viewport tool for mechanical Forward and Inverse Kinematics (`Tool::Pose`).
//!
//! - **IK mode (default):** drag any rigid link directly in 3D on a camera-facing plane (scroll
//!   wheel adjusts depth) to solve the kinematic chain in real time while honoring joint limits.
//!   Shift-click or right-click a link to pin/unpin it. Clicking directly on a joint's 3D ring or
//!   track also lets you tweak that single joint directly in FK without switching modes.
//! - **FK mode:** all mechanical joints show crisp 3D rotation rings (with travel limits), linear
//!   slider tracks, or 3-DOF ball gimbals; drag any handle to rotate/slide that joint directly
//!   (Shift = 0.1× fine, Cmd/Ctrl = snap 5° or 1 mm; Alt on ball = twist).

use crate::api::*;
use crate::api::PaneId;
use crate::handle_style::{GRAB_BALL, GRAB_HALO, PIN_BALL, PIN_HALO, PIN_STEM};
use crate::model::ElementId;
use crate::tools::fine_drag::readout_rect;
use crate::viewport::pick_ray;
use makepad_widgets_core::*;
use std::f32::consts::TAU;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    mod.widgets.FabPoseToolBase = #(FabPoseTool::register_widget(vm))
    mod.widgets.FabPoseTool = set_type_default() do mod.widgets.FabPoseToolBase{
        width: Fill
        height: Fill
        draw_prim: mod.draw.DrawGizmoPrim{}
        draw_text: mod.draw.DrawText{
            color: #ffffff
            text_style: theme.font_bold{ font_size: fab.font_size_ui }
        }
        draw_tag: mod.draw.DrawGizmoPrim{ kind: 2.0 }
    }
}

const COL_RING: [f32; 4] = [0.35, 0.72, 1.0, 0.78];
const COL_RING_HOT: [f32; 4] = [1.0, 0.78, 0.30, 0.98];
const COL_RING_LOCKED: [f32; 4] = [0.55, 0.57, 0.62, 0.45];
const COL_BONE: [f32; 4] = [0.75, 0.86, 1.0, 0.32];
const COL_LIMIT: [f32; 4] = [1.0, 0.55, 0.30, 0.78];
const COL_AXIS: [f32; 4] = [0.92, 0.96, 1.0, 0.65];
const COL_IK_TETHER: [f32; 4] = [1.0, 0.80, 0.35, 0.85];
const COL_TAG_BG: [f32; 4] = [0.11, 0.12, 0.14, 0.92];

const HIT_RING_PX: f64 = 11.0;
const HIT_PIVOT_PX: f64 = 12.0;

#[derive(Clone, Copy, Debug)]
enum Drag {
    Ik {
        _element: ElementId,
        origin: Vec3f,
        normal: Vec3f,
        target: Vec3f,
    },
    FkRevolute {
        joint: usize,
        pivot: Vec3f,
        axis: Vec3f,
        u: Vec3f,
        v: Vec3f,
        sign: f32,
        start_val: f32,
        start_angle: Option<f32>,
        start_screen: DVec2,
        tangent_screen: DVec2,
        last_val: f32,
    },
    FkSlider {
        joint: usize,
        pivot: Vec3f,
        axis: Vec3f,
        sign: f32,
        start_val: f32,
        start_t: f32,
        last_val: f32,
    },
    FkBall {
        joint: usize,
        start_angles: [f32; 3],
        start_screen: DVec2,
        last_angles: [f32; 3],
    },
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabPoseTool {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_prim: crate::tools::transform::DrawGizmoPrim,
    #[redraw]
    #[live]
    draw_text: DrawText,
    #[redraw]
    #[live]
    draw_tag: crate::tools::transform::DrawGizmoPrim,
    #[rust]
    area: Area,
    #[rust(PaneId::PLATE_ZERO)]
    pub pane: PaneId,
    #[rust]
    drag: Option<Drag>,
    #[rust]
    hover_joint: Option<usize>,
    #[rust]
    hover_element: Option<ElementId>,
    #[rust]
    pointer: DVec2,
}

fn active(state: &AppState) -> bool {
    state.tool == Tool::Pose && state.pose.has_joints() && !state.print_mode()
}

fn v3(a: [f32; 3]) -> Vec3f {
    vec3(a[0], a[1], a[2])
}

fn a3(v: Vec3f) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn dist_pt_seg(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ba = b - a;
    let l2 = ba.x * ba.x + ba.y * ba.y;
    if l2 < 1e-8 {
        return (p - a).length();
    }
    let t = (((p.x - a.x) * ba.x + (p.y - a.y) * ba.y) / l2).clamp(0.0, 1.0);
    let proj = dvec2(a.x + ba.x * t, a.y + ba.y * t);
    (p - proj).length()
}

fn project_plane(ray: &crate::model::query::Ray, origin: Vec3f, normal: Vec3f) -> Option<Vec3f> {
    let denom = ray.dir.dot(normal);
    if denom.abs() < 1e-5 {
        return None;
    }
    let t = (origin - ray.origin).dot(normal) / denom;
    (t > 0.0).then(|| ray.origin + ray.dir * t)
}

/// Closest parameter `s` along line `origin + axis * s` to `ray`.
fn closest_line_param(ray: &crate::model::query::Ray, origin: Vec3f, axis: Vec3f) -> Option<f32> {
    let w = origin - ray.origin;
    let b = axis.dot(ray.dir);
    let denom = 1.0 - b * b;
    if denom.abs() < 1e-5 {
        return None;
    }
    let d = axis.dot(w);
    let e = ray.dir.dot(w);
    Some((b * e - d) / denom)
}

impl FabPoseTool {
    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    fn redraw_pose(cx: &mut Cx) {
        crate::ui::redraw(cx, &[ids!(viewport), ids!(pose_tool), ids!(pose_bar)]);
    }

    fn projector(&self, cx: &Cx, state: &AppState) -> ViewProjector {
        ViewProjector::new(*state.view.camera(self.pane), self.area.rect(cx))
    }

    fn seg(&mut self, cx: &mut Cx2d, a: DVec2, b: DVec2, width: f32, color: [f32; 4]) {
        let pad = width as f64 * 0.5 + 2.0;
        let x0 = a.x.min(b.x) - pad;
        let y0 = a.y.min(b.y) - pad;
        let x1 = a.x.max(b.x) + pad;
        let y1 = a.y.max(b.y) + pad;
        self.draw_prim.kind = 0.0;
        self.draw_prim.width = width;
        self.draw_prim.a = vec2((a.x - x0) as f32, (a.y - y0) as f32);
        self.draw_prim.b = vec2((b.x - x0) as f32, (b.y - y0) as f32);
        self.draw_prim.color = vec4(color[0], color[1], color[2], color[3]);
        self.draw_prim.draw_abs(cx, Rect { pos: dvec2(x0, y0), size: dvec2((x1 - x0).max(1.0), (y1 - y0).max(1.0)) });
    }

    fn disc(&mut self, cx: &mut Cx2d, at: DVec2, radius: f64, color: [f32; 4]) {
        self.draw_prim.disc(
            cx,
            Rect { pos: at - dvec2(radius, radius), size: dvec2(radius * 2.0, radius * 2.0) },
            color,
        );
    }

    fn draw_circle_3d(
        &mut self,
        cx: &mut Cx2d,
        proj: &ViewProjector,
        center: Vec3f,
        u: Vec3f,
        v: Vec3f,
        radius: f32,
        width: f32,
        color: [f32; 4],
    ) {
        const SEGS: usize = 32;
        let mut prev: Option<DVec2> = None;
        for i in 0..=SEGS {
            let t = (i as f32 / SEGS as f32) * TAU;
            let (s, c) = t.sin_cos();
            let p = center + u * (c * radius) + v * (s * radius);
            let cur = proj.project(p);
            if let (Some(a), Some(b)) = (prev, cur) {
                self.seg(cx, a, b, width, color);
            }
            prev = cur;
        }
    }

    fn draw_arc_3d(
        &mut self,
        cx: &mut Cx2d,
        proj: &ViewProjector,
        center: Vec3f,
        u: Vec3f,
        v: Vec3f,
        radius: f32,
        a0_rad: f32,
        a1_rad: f32,
        width: f32,
        color: [f32; 4],
    ) {
        let span = (a1_rad - a0_rad).abs();
        let segs = ((span / (TAU / 36.0)).ceil() as usize).clamp(4, 36);
        let mut prev: Option<DVec2> = None;
        for i in 0..=segs {
            let t = a0_rad + (a1_rad - a0_rad) * (i as f32 / segs as f32);
            let (s, c) = t.sin_cos();
            let p = center + u * (c * radius) + v * (s * radius);
            let cur = proj.project(p);
            if let (Some(a), Some(b)) = (prev, cur) {
                self.seg(cx, a, b, width, color);
            }
            prev = cur;
        }
    }

    /// Hit-test a 3D joint ring/track/gimbal near `at`. Returns the closest joint index if within hit radius.
    fn hit_joint(&self, cx: &Cx, state: &AppState, at: DVec2) -> Option<usize> {
        let proj = self.projector(cx, state);
        let mut best: Option<(usize, f64)> = None;
        for j in &state.pose.joints {
            let pivot = v3(j.pivot);
            let mut d = f64::INFINITY;
            if let Some(p2) = proj.project(pivot) {
                d = d.min((at - p2).length());
            }
            match j.kind {
                PoseJointKind::Hinge | PoseJointKind::Bearing | PoseJointKind::Flex => {
                    let u = v3(j.u_axis);
                    let v = v3(j.v_axis);
                    let r = j.gizmo_radius;
                    const SEGS: usize = 24;
                    let mut prev = proj.project(pivot + u * r);
                    for i in 1..=SEGS {
                        let t = (i as f32 / SEGS as f32) * TAU;
                        let (s, c) = t.sin_cos();
                        let cur = proj.project(pivot + u * (c * r) + v * (s * r));
                        if let (Some(a), Some(b)) = (prev, cur) {
                            d = d.min(dist_pt_seg(at, a, b));
                        }
                        prev = cur;
                    }
                }
                PoseJointKind::Slider => {
                    let axis = v3(j.axis);
                    let p0 = pivot + axis * (j.lower * 0.001 * j.sign);
                    let p1 = pivot + axis * (j.upper * 0.001 * j.sign);
                    if let (Some(a), Some(b)) = (proj.project(p0), proj.project(p1)) {
                        d = d.min(dist_pt_seg(at, a, b));
                    }
                }
                PoseJointKind::Ball => {
                    let u = v3(j.u_axis);
                    let v = v3(j.v_axis);
                    let ax = v3(j.axis);
                    let r = j.gizmo_radius;
                    for (e0, e1) in [(u, v), (u, ax), (v, ax)] {
                        const SEGS: usize = 16;
                        let mut prev = proj.project(pivot + e0 * r);
                        for i in 1..=SEGS {
                            let t = (i as f32 / SEGS as f32) * TAU;
                            let (s, c) = t.sin_cos();
                            let cur = proj.project(pivot + e0 * (c * r) + e1 * (s * r));
                            if let (Some(a), Some(b)) = (prev, cur) {
                                d = d.min(dist_pt_seg(at, a, b));
                            }
                            prev = cur;
                        }
                    }
                }
            }
            let thresh = if state.pose.mode == PoseMode::Fk { HIT_RING_PX } else { HIT_PIVOT_PX * 0.85 };
            if d <= thresh && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((j.index, d));
            }
        }
        best.map(|(idx, _)| idx)
    }

    fn part_at(&self, cx: &Cx, state: &AppState, at: DVec2) -> Option<(ElementId, Vec3f)> {
        if !self.area.clipped_rect(cx).contains(at) {
            return None;
        }
        let ray = self.projector(cx, state).ray(at);
        let hit = pick_ray(state, self.pane, &ray)?;
        if state.plate.is_context(hit.element) || !state.pose.contains_element(hit.element) {
            return None;
        }
        Some((hit.element, hit.point))
    }

    fn begin_fk_drag(&mut self, cx: &mut Cx, state: &AppState, joint_idx: usize, at: DVec2) -> bool {
        let Some(j) = state.pose.joint(joint_idx) else { return false };
        let proj = self.projector(cx, state);
        let ray = proj.ray(at);
        let pivot = v3(j.pivot);
        let axis = v3(j.axis);
        let u = v3(j.u_axis);
        let v = v3(j.v_axis);
        cx.action(PoseAction::SelectJoint(Some(joint_idx)));
        match j.kind {
            PoseJointKind::Hinge | PoseJointKind::Bearing | PoseJointKind::Flex => {
                // If viewing face-on enough, use exact 3D ray-plane angle; else tangent drag fallback.
                let view_dot = ray.dir.dot(axis).abs();
                let start_angle = if view_dot > 0.22 {
                    project_plane(&ray, pivot, axis).map(|hit| {
                        let d = hit - pivot;
                        d.dot(v).atan2(d.dot(u))
                    })
                } else {
                    None
                };
                let p0 = proj.project(pivot).unwrap_or(at);
                let p1 = proj.project(pivot + u * j.gizmo_radius).unwrap_or(p0 + dvec2(40.0, 0.0));
                let mut tang = p1 - p0;
                let tl = tang.length();
                if tl > 1e-4 {
                    tang = dvec2(-tang.y / tl, tang.x / tl);
                } else {
                    tang = dvec2(1.0, 0.0);
                }
                self.drag = Some(Drag::FkRevolute {
                    joint: joint_idx,
                    pivot,
                    axis,
                    u,
                    v,
                    sign: j.sign,
                    start_val: j.value,
                    start_angle,
                    start_screen: at,
                    tangent_screen: tang,
                    last_val: j.value,
                });
            }
            PoseJointKind::Slider => {
                let start_t = closest_line_param(&ray, pivot, axis).unwrap_or(0.0);
                self.drag = Some(Drag::FkSlider {
                    joint: joint_idx,
                    pivot,
                    axis,
                    sign: j.sign,
                    start_val: j.value,
                    start_t,
                    last_val: j.value,
                });
            }
            PoseJointKind::Ball => {
                self.drag = Some(Drag::FkBall {
                    joint: joint_idx,
                    start_angles: j.ball_angles,
                    start_screen: at,
                    last_angles: j.ball_angles,
                });
            }
        }
        cx.set_cursor(MouseCursor::Grabbing);
        Self::redraw_pose(cx);
        true
    }

    fn finish_drag(&mut self, cx: &mut Cx, state: &AppState) {
        let Some(drag) = self.drag.take() else { return };
        let stage_joint = |j: &PoseJointView, val_override: Option<f32>, ball_override: Option<[f32; 3]>| {
            let anchor_mm = [j.pivot[0] as f64 * 1000.0, j.pivot[1] as f64 * 1000.0, j.pivot[2] as f64 * 1000.0];
            let kind = if j.kind == PoseJointKind::Ball {
                let a = ball_override.unwrap_or(j.ball_angles);
                crate::tools::post_op::PoseGestureKind::Ball {
                    joint: j.index,
                    label: j.name.clone(),
                    angles: [a[0] as f64, a[1] as f64, a[2] as f64],
                    cone_deg: j.upper.max(5.0) as f64,
                }
            } else {
                let unit = if j.kind == PoseJointKind::Slider { "mm" } else { "°" };
                let val = val_override.unwrap_or(j.value);
                crate::tools::post_op::PoseGestureKind::Scalar {
                    joint: j.index,
                    label: j.name.clone(),
                    unit,
                    value: val as f64,
                    min: j.lower as f64,
                    max: j.upper as f64,
                }
            };
            crate::tools::post_op::stage_gesture(crate::tools::post_op::GestureHint::Pose {
                kind,
                anchor_mm,
                pane: self.pane,
            });
        };
        match drag {
            Drag::Ik { _element, .. } => {
                if let Some(j) = state.pose.joints.iter().find(|j| j.child_element == Some(_element)) {
                    stage_joint(j, None, None);
                }
                cx.action(PoseAction::IkEnd);
            }
            Drag::FkRevolute { joint, last_val, .. } | Drag::FkSlider { joint, last_val, .. } => {
                if let Some(j) = state.pose.joint(joint) {
                    stage_joint(j, Some(last_val), None);
                }
                cx.action(PoseAction::SetJoint { joint, value: last_val, preview: false });
            }
            Drag::FkBall { joint, last_angles, .. } => {
                if let Some(j) = state.pose.joint(joint) {
                    stage_joint(j, None, Some(last_angles));
                }
                cx.action(PoseAction::SetBall { joint, angles: last_angles, preview: false });
            }
        }
        cx.set_cursor(MouseCursor::Default);
        Self::redraw_pose(cx);
    }

    fn draw_badge(&mut self, cx: &mut Cx2d, view_rect: Rect, at: DVec2, label: &str) {
        let pad_x = 8.0;
        let h = 22.0;
        let w = (label.len() as f64 * 7.0 + pad_x * 2.0).max(54.0);
        let rect = readout_rect(at, dvec2(w, h), view_rect);
        self.draw_tag.kind = 2.0;
        self.draw_tag.color = vec4(COL_TAG_BG[0], COL_TAG_BG[1], COL_TAG_BG[2], COL_TAG_BG[3]);
        self.draw_tag.draw_abs(cx, rect);
        self.draw_text.draw_abs(cx, rect.pos + dvec2(pad_x, 4.0), label);
    }
}

impl Widget for FabPoseTool {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let Some(state) = scope.data.get::<AppState>() else { return };
        if !active(state) || matches!(event, Event::WindowLostFocus(_) | Event::Pause | Event::Background) {
            self.finish_drag(cx, state);
            self.hover_joint = None;
            self.hover_element = None;
            return;
        }

        // Scroll wheel adjusts IK drag plane depth toward/away from camera.
        if let Event::Scroll(se) = event {
            if matches!(self.drag, Some(Drag::Ik { .. })) {
                let ray = self.projector(cx, state).ray(se.abs);
                if let Some(Drag::Ik { origin, normal, target, .. }) = &mut self.drag {
                    let cam = state.view.camera(self.pane);
                    let step = (cam.distance() * 0.04).clamp(0.002, 0.05) * (-se.scroll.y as f32).signum();
                    *origin = *origin + *normal * step;
                    if let Some(pt) = project_plane(&ray, *origin, *normal) {
                        *target = pt;
                        cx.action(PoseAction::IkDrag { target: a3(pt) });
                        Self::redraw_pose(cx);
                    }
                }
                se.handled_x.set(true);
                se.handled_y.set(true);
                return;
            }
        }

        // Pre-filter BEFORE `event.hits`: calling `hits` captures a mouse button even if a later
        // guard rejects it, which would swallow viewport orbit / pan / dolly on empty background
        // or modifier-assisted navigation (Shift+LMB orbit, Cmd+LMB dolly, Alt+LMB pan).
        let mut down_joint: Option<usize> = None;
        let mut down_part: Option<(ElementId, Vec3f)> = None;
        if let Event::MouseDown(e) = event {
            if e.handled.get() != Area::Empty
                || self.drag.is_some()
                || !self.area.clipped_rect(cx).contains(e.abs)
                || e.modifiers.shift
                || e.modifiers.logo
                || e.modifiers.control
                || e.modifiers.alt
            {
                return;
            }
            if e.button == MouseButton::SECONDARY {
                let Some(hit) = self.part_at(cx, state, e.abs) else { return };
                down_part = Some(hit);
            } else if e.button.is_primary() {
                down_joint = self.hit_joint(cx, state, e.abs);
                if down_joint.is_none() {
                    down_part = self.part_at(cx, state, e.abs);
                }
                if down_joint.is_none() && down_part.is_none() {
                    return;
                }
            } else {
                return;
            }
        }
        if let Event::MouseMove(e) = event {
            if self.drag.is_none() {
                if cx.fingers.is_mouse_held_outside(&[self.area]) || !self.area.clipped_rect(cx).contains(e.abs) {
                    if self.hover_joint.is_some() || self.hover_element.is_some() {
                        self.hover_joint = None;
                        self.hover_element = None;
                        Self::redraw_pose(cx);
                    }
                    return;
                }
            }
        }

        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(he) | Hit::FingerHoverOver(he) if self.drag.is_none() => {
                self.pointer = he.abs;
                let hj = self.hit_joint(cx, state, he.abs);
                let hel = if hj.is_none() { self.part_at(cx, state, he.abs).map(|(e, _)| e) } else { None };
                if hj != self.hover_joint || hel != self.hover_element {
                    self.hover_joint = hj;
                    self.hover_element = hel;
                    Self::redraw_pose(cx);
                }
                if hj.is_some() || (state.pose.mode == PoseMode::Ik && hel.is_some()) {
                    cx.set_cursor(MouseCursor::Hand);
                } else {
                    cx.set_cursor(MouseCursor::Default);
                }
            }
            Hit::FingerHoverOut(_) if self.drag.is_none() => {
                if self.hover_joint.is_some() || self.hover_element.is_some() {
                    self.hover_joint = None;
                    self.hover_element = None;
                    cx.set_cursor(MouseCursor::Default);
                    Self::redraw_pose(cx);
                }
            }
            Hit::FingerDown(fe) if fe.device.mouse_button() == Some(MouseButton::SECONDARY) => {
                if let Some((el, pt)) = down_part.or_else(|| self.part_at(cx, state, fe.abs)) {
                    cx.action(PoseAction::TogglePin { element: el, point: a3(pt) });
                    Self::redraw_pose(cx);
                }
            }
            Hit::FingerDown(fe) if fe.is_primary_hit() => {
                self.pointer = fe.abs;
                // 1. Direct joint gizmo hit starts FK drag (always in FK mode, and hybrid in IK mode).
                if let Some(ji) = down_joint.or_else(|| self.hit_joint(cx, state, fe.abs)) {
                    if self.begin_fk_drag(cx, state, ji, fe.abs) {
                        return;
                    }
                }
                // 2. Part hit: in IK mode starts live IK drag; in FK mode selects that link's parent joint.
                if let Some((el, pt)) = down_part.or_else(|| self.part_at(cx, state, fe.abs)) {
                    if state.pose.mode == PoseMode::Ik {
                        let normal = state.view.camera(self.pane).forward();
                        self.drag = Some(Drag::Ik { _element: el, origin: pt, normal, target: pt });
                        cx.action(PoseAction::IkBegin { element: el, point: a3(pt) });
                        cx.set_cursor(MouseCursor::Grabbing);
                        Self::redraw_pose(cx);
                    } else if let Some(j) = state.pose.joints.iter().find(|j| j.child_element == Some(el)) {
                        cx.action(PoseAction::SelectJoint(Some(j.index)));
                        Self::redraw_pose(cx);
                    }
                }
            }
            Hit::FingerMove(fe) if self.drag.is_some() => {
                self.pointer = fe.abs;
                let proj = self.projector(cx, state);
                let ray = proj.ray(fe.abs);
                let fine = if fe.modifiers.shift { 0.1 } else { 1.0 };
                let snap = fe.modifiers.logo || fe.modifiers.control;
                let Some(drag) = self.drag.as_mut() else { return };
                match drag {
                    Drag::Ik { origin, normal, target, .. } => {
                        if let Some(pt) = project_plane(&ray, *origin, *normal) {
                            *target = pt;
                            cx.action(PoseAction::IkDrag { target: a3(pt) });
                            Self::redraw_pose(cx);
                        }
                    }
                    Drag::FkRevolute {
                        joint,
                        pivot,
                        axis,
                        u,
                        v,
                        sign,
                        start_val,
                        start_angle,
                        start_screen,
                        tangent_screen,
                        last_val,
                    } => {
                        let mut delta_deg = if let Some(sa) = *start_angle {
                            if let Some(hit) = project_plane(&ray, *pivot, *axis) {
                                let d = hit - *pivot;
                                let a = d.dot(*v).atan2(d.dot(*u));
                                let mut da = (a - sa).to_degrees();
                                while da > 180.0 { da -= 360.0; }
                                while da < -180.0 { da += 360.0; }
                                da * *sign
                            } else {
                                0.0
                            }
                        } else {
                            let ds = fe.abs - *start_screen;
                            let proj_px = ds.x * tangent_screen.x + ds.y * tangent_screen.y;
                            (proj_px as f32) * 0.8 * *sign
                        };
                        delta_deg *= fine;
                        let mut val = *start_val + delta_deg;
                        if snap {
                            val = (val / 5.0).round() * 5.0;
                        }
                        *last_val = val;
                        cx.action(PoseAction::SetJoint { joint: *joint, value: val, preview: true });
                        Self::redraw_pose(cx);
                    }
                    Drag::FkSlider { joint, pivot, axis, sign, start_val, start_t, last_val } => {
                        if let Some(t) = closest_line_param(&ray, *pivot, *axis) {
                            let delta_mm = (t - *start_t) * 1000.0 * *sign * fine;
                            let mut val = *start_val + delta_mm;
                            if snap {
                                val = val.round();
                            }
                            *last_val = val;
                            cx.action(PoseAction::SetJoint { joint: *joint, value: val, preview: true });
                            Self::redraw_pose(cx);
                        }
                    }
                    Drag::FkBall { joint, start_angles, start_screen, last_angles } => {
                        let ds = fe.abs - *start_screen;
                        let mut next = *start_angles;
                        let scale = 0.65 * fine;
                        if fe.modifiers.alt {
                            next[2] += ds.x as f32 * scale;
                        } else {
                            next[0] += ds.y as f32 * scale;
                            next[1] += ds.x as f32 * scale;
                        }
                        if snap {
                            for a in &mut next {
                                *a = (*a / 5.0).round() * 5.0;
                            }
                        }
                        *last_angles = next;
                        cx.action(PoseAction::SetBall { joint: *joint, angles: next, preview: true });
                        Self::redraw_pose(cx);
                    }
                }
            }
            Hit::FingerUp(_) if self.drag.is_some() => {
                self.finish_drag(cx, state);
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        cx.add_aligned_rect_area(&mut self.area, rect);
        let Some(state) = scope.data.get::<AppState>() else {
            return DrawStep::done();
        };
        if !active(state) {
            return DrawStep::done();
        }
        let proj = ViewProjector::new(*state.view.camera(self.pane), rect);

        // 1. Subtle kinematic bone links between parent & child joint pivots.
        for j in &state.pose.joints {
            if let Some(pel) = j.parent_element {
                if let Some(parent_j) = state.pose.joints.iter().find(|pj| pj.child_element == Some(pel)) {
                    if let (Some(a), Some(b)) = (proj.project(v3(parent_j.pivot)), proj.project(v3(j.pivot))) {
                        self.seg(cx, a, b, 1.5, COL_BONE);
                    }
                }
            }
        }

        // 2. Per-joint 3D gizmos (rings, limits, tracks, ball gimbals).
        let fk_mode = state.pose.mode == PoseMode::Fk;
        for j in &state.pose.joints {
            let is_sel = state.pose.selected_joint == Some(j.index);
            let is_hot = self.hover_joint == Some(j.index)
                || matches!(
                    self.drag,
                    Some(Drag::FkRevolute { joint, .. } | Drag::FkSlider { joint, .. } | Drag::FkBall { joint, .. })
                        if joint == j.index
                );
            let color = if is_hot || is_sel {
                COL_RING_HOT
            } else if j.locked {
                COL_RING_LOCKED
            } else {
                COL_RING
            };
            let pivot = v3(j.pivot);
            let axis = v3(j.axis);
            let u = v3(j.u_axis);
            let v = v3(j.v_axis);
            let r = j.gizmo_radius;

            // Always show compact pivot dots in IK mode, and full 3D gizmo rings on hover/selection
            // or for every joint in FK mode.
            let show_full = fk_mode || is_hot || is_sel;
            if show_full {
                let ring_w = if is_hot || is_sel { 2.6 } else { 1.8 };
                match j.kind {
                    PoseJointKind::Hinge | PoseJointKind::Bearing | PoseJointKind::Flex => {
                        if !j.turns_freely && (j.upper - j.lower).abs() < 359.0 {
                            // Draw dimmed full guide + bold travel arc + limit stop ticks.
                            self.draw_circle_3d(cx, &proj, pivot, u, v, r, 1.0, [color[0], color[1], color[2], 0.25]);
                            let a0 = (j.lower * j.sign).to_radians();
                            let a1 = (j.upper * j.sign).to_radians();
                            self.draw_arc_3d(cx, &proj, pivot, u, v, r, a0, a1, ring_w, color);
                            for lim_a in [a0, a1] {
                                let (s, c) = lim_a.sin_cos();
                                let dir = u * c + v * s;
                                if let (Some(p0), Some(p1)) = (proj.project(pivot + dir * (r * 0.78)), proj.project(pivot + dir * (r * 1.15))) {
                                    self.seg(cx, p0, p1, 2.0, COL_LIMIT);
                                }
                            }
                        } else {
                            self.draw_circle_3d(cx, &proj, pivot, u, v, r, ring_w, color);
                        }
                        // Current angle radial spoke + hinge axis pin line.
                        let cur_a = (j.value * j.sign).to_radians();
                        let (s, c) = cur_a.sin_cos();
                        if let (Some(pc), Some(pt)) = (proj.project(pivot), proj.project(pivot + (u * c + v * s) * r)) {
                            self.seg(cx, pc, pt, 2.0, color);
                        }
                        if let (Some(pa), Some(pb)) = (proj.project(pivot - axis * (r * 0.35)), proj.project(pivot + axis * (r * 0.35))) {
                            self.seg(cx, pa, pb, 1.5, COL_AXIS);
                        }
                    }
                    PoseJointKind::Slider => {
                        let p0 = pivot + axis * (j.lower * 0.001 * j.sign);
                        let p1 = pivot + axis * (j.upper * 0.001 * j.sign);
                        let cur = pivot + axis * (j.value * 0.001 * j.sign);
                        if let (Some(a), Some(b)) = (proj.project(p0), proj.project(p1)) {
                            self.seg(cx, a, b, ring_w, color);
                            self.disc(cx, a, 3.5, COL_LIMIT);
                            self.disc(cx, b, 3.5, COL_LIMIT);
                        }
                        if let Some(c) = proj.project(cur) {
                            self.disc(cx, c, 6.0, color);
                        }
                    }
                    PoseJointKind::Ball => {
                        self.draw_circle_3d(cx, &proj, pivot, u, v, r, ring_w, color);
                        self.draw_circle_3d(cx, &proj, pivot, u, axis, r * 0.88, 1.4, [color[0], color[1], color[2], 0.55]);
                        self.draw_circle_3d(cx, &proj, pivot, v, axis, r * 0.88, 1.4, [color[0], color[1], color[2], 0.55]);
                    }
                }
            }
            if let Some(p2) = proj.project(pivot) {
                let dot_r = if is_hot || is_sel { 5.5 } else if fk_mode { 4.0 } else { 4.2 };
                self.disc(cx, p2, dot_r, color);
                if j.locked {
                    self.disc(cx, p2, 2.2, [0.1, 0.1, 0.12, 0.95]);
                }
            }
        }

        // 3. Pinned link markers.
        for pin in &state.pose.pins {
            if let Some(at) = proj.project(v3(pin.point)) {
                self.disc(cx, at, 9.0, PIN_HALO);
                for y in [0.0, -2.0, -4.0, -6.0] {
                    self.disc(cx, at + dvec2(0.0, y), 2.2, PIN_STEM);
                }
                self.disc(cx, at - dvec2(0.0, 10.0), 5.5, PIN_BALL);
            }
        }

        // 4. Active IK target crosshair + tether + live readout badge.
        if let Some(drag) = self.drag {
            match drag {
                Drag::Ik { target, .. } => {
                    let t2 = proj.project(target);
                    let r2 = state.pose.ik_reached.and_then(|r| proj.project(v3(r)));
                    if let (Some(a), Some(b)) = (r2, t2) {
                        if (a - b).length() > 3.0 {
                            self.seg(cx, a, b, 1.6, COL_IK_TETHER);
                        }
                    }
                    if let Some(at) = t2 {
                        self.disc(cx, at, 9.0, GRAB_HALO);
                        self.disc(cx, at, 4.5, GRAB_BALL);
                    }
                    if let Some(sel_j) = state.pose.selected_joint.and_then(|idx| state.pose.joint(idx)) {
                        let txt = if sel_j.kind.is_linear() {
                            format!("IK · {} {:.1} mm", sel_j.name, sel_j.value)
                        } else {
                            format!("IK · {} {:.1}°", sel_j.name, sel_j.value)
                        };
                        self.draw_badge(cx, rect, self.pointer, &txt);
                    }
                }
                Drag::FkRevolute { joint, .. } | Drag::FkSlider { joint, .. } => {
                    if let Some(j) = state.pose.joint(joint) {
                        let txt = if j.kind.is_linear() {
                            format!("{}: {:.1} mm", j.name, j.value)
                        } else {
                            format!("{}: {:.1}°", j.name, j.value)
                        };
                        self.draw_badge(cx, rect, self.pointer, &txt);
                    }
                }
                Drag::FkBall { joint, .. } => {
                    if let Some(j) = state.pose.joint(joint) {
                        let [sx, sy, tw] = j.ball_angles;
                        let txt = format!("{}: {:.0}° / {:.0}° / tw {:.0}°", j.name, sx, sy, tw);
                        self.draw_badge(cx, rect, self.pointer, &txt);
                    }
                }
            }
        } else if let Some(hj) = self.hover_joint.and_then(|idx| state.pose.joint(idx)) {
            let txt = if hj.kind.is_linear() {
                format!("{} ({:.1} mm)", hj.name, hj.value)
            } else {
                format!("{} ({:.1}°)", hj.name, hj.value)
            };
            self.draw_badge(cx, rect, self.pointer, &txt);
        }

        DrawStep::done()
    }
}
