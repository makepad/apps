//! App-level mechanical Forward & Inverse Kinematics (FK/IK) controller.
//!
//! Builds a [`KinematicRig`] directly from `Evaluated::mech` (sub-millisecond, zero
//! collision-hull build), handles interactive viewport FK/IK [`PoseAction`]s with full
//! undo/redo, publishes posed element transforms to `SceneState::kinematic` (visible in
//! Design, Product, and Product Shot without touching Print slicing), and backs the
//! `fab.pose` AI agent tool.

use fab::api::*;
use fab::model::ElementId;
use fab_model::eval::Evaluated;
use makepad_csg_mech::kinematics::{
    IkPin, IkRequest, IkResult, JointValue, KinematicFrame, KinematicRig, PoseState, RigJointKind,
};
use std::collections::HashMap;
use std::sync::Arc;

type M4 = [[f64; 4]; 3];

const IDENTITY_4: M4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

fn mul4(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|r| {
        std::array::from_fn(|c| {
            let lin = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
            if c == 3 { lin + a[r][3] } else { lin }
        })
    })
}

fn inv4(m: &M4) -> M4 {
    let a = m[0][0]; let b = m[0][1]; let c = m[0][2];
    let d = m[1][0]; let e = m[1][1]; let f = m[1][2];
    let g = m[2][0]; let h = m[2][1]; let i = m[2][2];
    let c00 = e * i - f * h;
    let c01 = -(d * i - f * g);
    let c02 = d * h - e * g;
    let det = a * c00 + b * c01 + c * c02;
    if det.abs() < 1e-18 {
        return IDENTITY_4;
    }
    let inv_d = 1.0 / det;
    let r = [
        [c00 * inv_d, -(b * i - c * h) * inv_d, (b * f - c * e) * inv_d],
        [c01 * inv_d, (a * i - c * g) * inv_d, -(a * f - c * d) * inv_d],
        [c02 * inv_d, -(a * h - b * g) * inv_d, (a * e - b * d) * inv_d],
    ];
    let t = [m[0][3], m[1][3], m[2][3]];
    std::array::from_fn(|row| {
        [
            r[row][0],
            r[row][1],
            r[row][2],
            -(r[row][0] * t[0] + r[row][1] * t[1] + r[row][2] * t[2]),
        ]
    })
}

fn apply_pt(m: &M4, p: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}

fn apply_dir_unit(m: &M4, d: [f64; 3]) -> [f64; 3] {
    let v = [
        m[0][0] * d[0] + m[0][1] * d[1] + m[0][2] * d[2],
        m[1][0] * d[0] + m[1][1] * d[1] + m[1][2] * d[2],
        m[2][0] * d[0] + m[2][1] * d[1] + m[2][2] * d[2],
    ];
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-12 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 0.0, 1.0] }
}

fn f3(v: [f64; 3]) -> [f32; 3] {
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

fn d3(v: [f32; 3]) -> [f64; 3] {
    [v[0] as f64, v[1] as f64, v[2] as f64]
}

#[derive(Clone)]
struct PoseBody {
    /// Plate object name (`instance/solid`) matching `Scene::elements[..].name`.
    object: String,
    element: Option<ElementId>,
    /// Model-frame mm -> Fab printer-frame metres (Z-up).
    to_world: M4,
    /// Fab printer-frame metres (Z-up) -> model-frame mm.
    from_world: M4,
}

#[derive(Clone, Copy)]
struct ActiveIkDrag {
    body: usize,
    element: ElementId,
    local_point: [f64; 3],
    target_world: [f32; 3],
    reached_world: [f32; 3],
}

#[derive(Clone, Copy)]
struct StoredPin {
    body: usize,
    element: ElementId,
    local_point: [f64; 3],
    world_target_mm: [f64; 3],
}

const UNDO_CAP: usize = 100;

/// Live app-side controller for mechanical FK/IK posing.
#[derive(Default)]
pub struct PoseController {
    content_key: Option<([u8; 32], usize, usize)>,
    rig: Option<KinematicRig>,
    bodies: Vec<PoseBody>,
    state: Option<PoseState>,
    frame: Option<KinematicFrame>,
    mode: PoseMode,
    selected_joint: Option<usize>,
    pins: Vec<StoredPin>,
    ik_drag: Option<ActiveIkDrag>,
    /// Snapshot captured when a continuous FK or IK drag starts so releasing commits 1 undo step.
    drag_before: Option<PoseState>,
    undo: Vec<PoseState>,
    redo: Vec<PoseState>,
    revision: u64,
}

impl PoseController {
    pub fn has_rig(&self) -> bool {
        self.rig.as_ref().is_some_and(|r| r.movable_joint_count() > 0)
    }

    pub fn rig(&self) -> Option<&KinematicRig> {
        self.rig.as_ref()
    }

    pub fn pose_state(&self) -> Option<&PoseState> {
        self.state.as_ref()
    }

    pub fn frame(&self) -> Option<&KinematicFrame> {
        self.frame.as_ref()
    }

    /// Synchronize with the latest evaluated model (`ev`) and scene element IDs.
    /// Preserves existing joint values by joint name across minor edits.
    pub fn sync(&mut self, ev: Option<&Arc<Evaluated>>, app: &mut AppState) -> bool {
        let Some(ev) = ev else {
            return self.clear(app);
        };
        let Some(mech) = ev.mech.iter().find(|m| !m.plan.joints.is_empty() || !m.plan.flexes.is_empty()) else {
            return self.clear(app);
        };

        let key = (ev.content, mech.plan.joints.len(), mech.names.len());
        if self.content_key != Some(key) {
            // Capture previous joint values by name so editing colors/chamfers preserves pose.
            let prev_vals: HashMap<String, JointValue> = match (&self.rig, &self.state) {
                (Some(r), Some(st)) => r
                    .joints
                    .iter()
                    .enumerate()
                    .filter_map(|(i, j)| Some((j.name.clone(), *st.values.get(i)?)))
                    .collect(),
                _ => HashMap::new(),
            };
            let prev_locks: HashMap<String, bool> = match (&self.rig, &self.state) {
                (Some(r), Some(st)) => r
                    .joints
                    .iter()
                    .enumerate()
                    .filter_map(|(i, j)| Some((j.name.clone(), *st.locked.get(i)?)))
                    .collect(),
                _ => HashMap::new(),
            };

            let mut part_centers = Vec::with_capacity(mech.names.len());
            let mut bodies = Vec::with_capacity(mech.names.len());
            let scale_m: M4 = [
                [0.001, 0.0, 0.0, 0.0],
                [0.0, 0.001, 0.0, 0.0],
                [0.0, 0.0, 0.001, 0.0],
            ];
            for (pi, name) in mech.names.iter().enumerate() {
                let center = mech
                    .finals
                    .get(pi)
                    .or_else(|| mech.originals.get(pi))
                    .map(|mesh| {
                        let b = mesh.bounding_box();
                        [
                            0.5 * (b.min.x + b.max.x),
                            0.5 * (b.min.y + b.max.y),
                            0.5 * (b.min.z + b.max.z),
                        ]
                    })
                    .unwrap_or([0.0; 3]);
                part_centers.push(center);

                let plate_idx = ev.objects.iter().find(|o| o.name == *name).and_then(|o| o.part);
                let (object, to_plate) = plate_idx
                    .and_then(|p| Some((ev.plate.parts.get(p)?.object.clone(), *ev.model_to_plate.get(p)?)))
                    .unwrap_or_else(|| (name.clone(), IDENTITY_4));
                let to_world = mul4(&scale_m, &to_plate);
                let from_world = inv4(&to_world);
                bodies.push(PoseBody { object, element: None, to_world, from_world });
            }

            let rig = KinematicRig::from_plan(&mech.plan, &mech.names, &mech.joint_ids, &part_centers);
            let mut st = PoseState::rest(&rig);
            for (ji, j) in rig.joints.iter().enumerate() {
                if let Some(&v) = prev_vals.get(&j.name) {
                    st.values[ji] = v.clamp(j.kind);
                }
                if let Some(&lk) = prev_locks.get(&j.name) {
                    st.locked[ji] = lk;
                }
            }

            self.content_key = Some(key);
            self.rig = Some(rig);
            self.bodies = bodies;
            self.state = Some(st);
            self.pins.clear();
            self.ik_drag = None;
            self.drag_before = None;
            self.undo.clear();
            self.redo.clear();
            if self.selected_joint.is_some_and(|s| self.rig.as_ref().is_none_or(|r| s >= r.joints.len())) {
                self.selected_joint = None;
            }
            self.resolve_elements(app);
            self.publish(app);
            return true;
        }

        // Scene element IDs can arrive or change after evaluation; resolve them cheaply.
        if self.resolve_elements(app) {
            self.publish(app);
            return true;
        }
        false
    }

    fn clear(&mut self, app: &mut AppState) -> bool {
        let had = self.rig.is_some() || app.pose.ready || app.scene_state.kinematic.is_some();
        self.content_key = None;
        self.rig = None;
        self.bodies.clear();
        self.state = None;
        self.frame = None;
        self.pins.clear();
        self.ik_drag = None;
        self.drag_before = None;
        self.undo.clear();
        self.redo.clear();
        self.selected_joint = None;
        if had {
            app.pose = PoseView::default();
            app.scene_state.set_kinematic(None);
            if app.tool == Tool::Pose {
                app.tool = Tool::Select;
            }
        }
        had
    }

    fn resolve_elements(&mut self, app: &AppState) -> bool {
        let by_name: HashMap<&str, ElementId> = app.scene.elements.iter().map(|e| (e.name.as_str(), e.id)).collect();
        let mut changed = false;
        for b in &mut self.bodies {
            let resolved = by_name.get(b.object.as_str()).copied();
            if b.element != resolved {
                b.element = resolved;
                changed = true;
            }
        }
        // Keep pin elements synchronized if scene refreshed.
        for pin in &mut self.pins {
            if let Some(el) = self.bodies.get(pin.body).and_then(|b| b.element) {
                pin.element = el;
            }
        }
        changed
    }

    fn body_of_element(&self, element: ElementId) -> Option<usize> {
        self.bodies.iter().position(|b| b.element == Some(element))
    }

    fn push_undo(&mut self, snapshot: PoseState) {
        if self.state.as_ref() == Some(&snapshot) {
            return;
        }
        self.undo.push(snapshot);
        if self.undo.len() > UNDO_CAP {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Adjust a scalar joint value in place without pushing an additional pose undo step
    /// (used by post-operation `Tab` numeric refinement).
    pub fn amend_joint(&mut self, joint: usize, value: f64, app: &mut AppState) -> bool {
        let (Some(rig), Some(st)) = (&self.rig, &mut self.state) else { return false };
        let Some(j) = rig.joints.get(joint) else { return false };
        let raw = if matches!(j.kind, RigJointKind::Prismatic { .. }) {
            value
        } else {
            value.to_radians()
        };
        st.set_scalar(rig, joint, raw);
        self.selected_joint = Some(joint);
        self.publish(app);
        true
    }

    /// Adjust a 3-DOF ball joint's Euler angles (degrees) in place without pushing an additional
    /// pose undo step (used by post-operation `Tab` numeric refinement).
    pub fn amend_ball(&mut self, joint: usize, angles_deg: [f64; 3], app: &mut AppState) -> bool {
        let (Some(rig), Some(st)) = (&self.rig, &mut self.state) else { return false };
        if joint >= rig.joints.len() {
            return false;
        }
        let rad = [
            angles_deg[0].to_radians(),
            angles_deg[1].to_radians(),
            angles_deg[2].to_radians(),
        ];
        st.set_ball(rig, joint, rad);
        self.selected_joint = Some(joint);
        self.publish(app);
        true
    }

    /// Handle a UI / viewport / shortcut [`PoseAction`]. Returns `true` when the viewport or UI changed.
    pub fn apply(&mut self, action: &PoseAction, app: &mut AppState) -> bool {
        match action {
            PoseAction::SetMode(mode) => {
                if self.mode == *mode {
                    return false;
                }
                self.mode = *mode;
                self.ik_drag = None;
                self.drag_before = None;
                self.publish(app);
                true
            }
            PoseAction::SelectJoint(sel) => {
                if self.selected_joint == *sel {
                    return false;
                }
                self.selected_joint = *sel;
                self.publish(app);
                true
            }
            PoseAction::SetJoint { joint, value, preview } => {
                let (Some(rig), Some(st)) = (&self.rig, &mut self.state) else { return false };
                let Some(j) = rig.joints.get(*joint) else { return false };
                if *preview {
                    if self.drag_before.is_none() {
                        self.drag_before = Some(st.clone());
                    }
                } else {
                    let before = self.drag_before.take().unwrap_or_else(|| st.clone());
                    let raw = if matches!(j.kind, RigJointKind::Prismatic { .. }) {
                        *value as f64
                    } else {
                        (*value as f64).to_radians()
                    };
                    st.set_scalar(rig, *joint, raw);
                    self.push_undo(before);
                    self.selected_joint = Some(*joint);
                    self.publish(app);
                    return true;
                }
                let raw = if matches!(j.kind, RigJointKind::Prismatic { .. }) {
                    *value as f64
                } else {
                    (*value as f64).to_radians()
                };
                st.set_scalar(rig, *joint, raw);
                self.selected_joint = Some(*joint);
                self.publish(app);
                true
            }
            PoseAction::SetBall { joint, angles, preview } => {
                let (Some(rig), Some(st)) = (&self.rig, &mut self.state) else { return false };
                if *joint >= rig.joints.len() {
                    return false;
                }
                let rad = [
                    (angles[0] as f64).to_radians(),
                    (angles[1] as f64).to_radians(),
                    (angles[2] as f64).to_radians(),
                ];
                if *preview {
                    if self.drag_before.is_none() {
                        self.drag_before = Some(st.clone());
                    }
                    st.set_ball(rig, *joint, rad);
                } else {
                    let before = self.drag_before.take().unwrap_or_else(|| st.clone());
                    st.set_ball(rig, *joint, rad);
                    self.push_undo(before);
                }
                self.selected_joint = Some(*joint);
                self.publish(app);
                true
            }
            PoseAction::IkBegin { element, point } => {
                let Some(body) = self.body_of_element(*element) else { return false };
                let (Some(rig), Some(st)) = (&self.rig, &self.state) else { return false };
                let frame = self.frame.get_or_insert_with(|| rig.solve_fk(st));
                let p_model_posed = apply_pt(&self.bodies[body].from_world, d3(*point));
                let local_point = frame.bodies[body].inverse().apply_point(p_model_posed);
                self.drag_before = Some(st.clone());
                self.ik_drag = Some(ActiveIkDrag {
                    body,
                    element: *element,
                    local_point,
                    target_world: *point,
                    reached_world: *point,
                });
                // Select incoming joint of dragged body for handy live readout.
                if let Some(pj) = rig.bodies[body].parent_joint {
                    self.selected_joint = Some(pj);
                }
                self.publish(app);
                true
            }
            PoseAction::IkDrag { target } => {
                let Some(mut drag) = self.ik_drag else { return false };
                let (Some(rig), Some(st)) = (&self.rig, &mut self.state) else { return false };
                let target_mm = apply_pt(&self.bodies[drag.body].from_world, d3(*target));
                let pins: Vec<IkPin> = self
                    .pins
                    .iter()
                    .map(|p| IkPin {
                        body: p.body,
                        local_point: p.local_point,
                        world_target: p.world_target_mm,
                    })
                    .collect();
                let req = IkRequest {
                    body: drag.body,
                    local_point: drag.local_point,
                    target: target_mm,
                    pins: &pins,
                    allow_root_translate: true,
                    max_iters: 36,
                };
                let res = rig.solve_ik(st, &req);
                drag.target_world = *target;
                drag.reached_world = f3(apply_pt(&self.bodies[drag.body].to_world, res.reached));
                self.ik_drag = Some(drag);
                self.publish(app);
                true
            }
            PoseAction::IkEnd => {
                self.ik_drag = None;
                if let Some(before) = self.drag_before.take() {
                    self.push_undo(before);
                }
                self.publish(app);
                true
            }
            PoseAction::ToggleLock(joint) => {
                let Some(st) = &mut self.state else { return false };
                let Some(slot) = st.locked.get_mut(*joint) else { return false };
                *slot = !*slot;
                self.publish(app);
                true
            }
            PoseAction::TogglePin { element, point } => {
                let Some(body) = self.body_of_element(*element) else { return false };
                if let Some(pos) = self.pins.iter().position(|p| p.body == body) {
                    self.pins.remove(pos);
                } else {
                    let (Some(rig), Some(st)) = (&self.rig, &self.state) else { return false };
                    let frame = self.frame.get_or_insert_with(|| rig.solve_fk(st));
                    let p_model_posed = apply_pt(&self.bodies[body].from_world, d3(*point));
                    let local_point = frame.bodies[body].inverse().apply_point(p_model_posed);
                    self.pins.push(StoredPin {
                        body,
                        element: *element,
                        local_point,
                        world_target_mm: p_model_posed,
                    });
                }
                self.publish(app);
                true
            }
            PoseAction::ClearPins => {
                if self.pins.is_empty() {
                    return false;
                }
                self.pins.clear();
                self.publish(app);
                true
            }
            PoseAction::ResetJoint(joint) => {
                let (Some(rig), Some(st)) = (&self.rig, &mut self.state) else { return false };
                let Some(j) = rig.joints.get(*joint) else { return false };
                let before = st.clone();
                st.values[*joint] = JointValue::zero_for(j.kind);
                self.push_undo(before);
                self.publish(app);
                true
            }
            PoseAction::ResetAll => {
                let (Some(rig), Some(st)) = (&self.rig, &mut self.state) else { return false };
                if st.is_rest() && self.pins.is_empty() {
                    return false;
                }
                let before = st.clone();
                st.reset(rig);
                self.pins.clear();
                self.ik_drag = None;
                self.drag_before = None;
                self.push_undo(before);
                self.publish(app);
                true
            }
            PoseAction::Undo => {
                let (Some(prev), Some(cur)) = (self.undo.pop(), self.state.take()) else { return false };
                self.redo.push(cur);
                self.state = Some(prev);
                self.ik_drag = None;
                self.drag_before = None;
                self.publish(app);
                true
            }
            PoseAction::Redo => {
                let (Some(next), Some(cur)) = (self.redo.pop(), self.state.take()) else { return false };
                self.undo.push(cur);
                self.state = Some(next);
                self.ik_drag = None;
                self.drag_before = None;
                self.publish(app);
                true
            }
        }
    }

    /// Programmatic Forward Kinematics helper (used by the `fab.pose` AI tool).
    /// Values are in degrees for revolute/bearing/flex, mm for slider, or `[sx, sy, tw]` deg for ball.
    pub fn set_joints_by_name(
        &mut self,
        values: &[(String, Vec<f64>)],
        app: &mut AppState,
    ) -> Result<Vec<(String, Vec<f64>)>, String> {
        let (Some(rig), Some(st)) = (&self.rig, &mut self.state) else {
            return Err("No articulated joints in the current model".into());
        };
        let before = st.clone();
        let mut applied = Vec::new();
        for (name, nums) in values {
            let ji = rig
                .joint_by_name(name)
                .ok_or_else(|| {
                    let avail: Vec<&str> = rig
                        .joints
                        .iter()
                        .filter(|j| j.in_tree && j.kind.is_movable())
                        .map(|j| j.name.as_str())
                        .collect();
                    format!("Unknown joint '{name}'. Available joints: {}", avail.join(", "))
                })?;
            let j = &rig.joints[ji];
            match j.kind {
                RigJointKind::Prismatic { .. } => {
                    let v = nums.first().copied().unwrap_or(0.0);
                    st.set_scalar(rig, ji, v);
                    applied.push((j.name.clone(), vec![st.values[ji].scalar()]));
                }
                RigJointKind::Revolute { .. } | RigJointKind::Flex { one_way: true } => {
                    let deg = nums.first().copied().unwrap_or(0.0);
                    st.set_scalar(rig, ji, deg.to_radians());
                    applied.push((j.name.clone(), vec![st.values[ji].scalar().to_degrees()]));
                }
                RigJointKind::Spherical { .. } | RigJointKind::Flex { one_way: false } => {
                    let sx = nums.first().copied().unwrap_or(0.0).to_radians();
                    let sy = nums.get(1).copied().unwrap_or(0.0).to_radians();
                    let tw = nums.get(2).copied().unwrap_or(0.0).to_radians();
                    st.set_ball(rig, ji, [sx, sy, tw]);
                    let b = st.values[ji].ball();
                    applied.push((j.name.clone(), vec![b[0].to_degrees(), b[1].to_degrees(), b[2].to_degrees()]));
                }
                RigJointKind::Weld => {}
            }
        }
        self.push_undo(before);
        self.publish(app);
        Ok(applied)
    }

    /// Programmatic Inverse Kinematics helper (used by the `fab.pose` AI tool).
    /// `target_model_mm` is in model-frame mm; `pin_names` optionally pin other parts by name.
    pub fn solve_ik_by_name(
        &mut self,
        part_name: &str,
        target_model_mm: [f64; 3],
        pin_names: &[String],
        app: &mut AppState,
    ) -> Result<(String, IkResult), String> {
        let (Some(rig), Some(st)) = (&self.rig, &mut self.state) else {
            return Err("No articulated joints in the current model".into());
        };
        let body = rig.body_by_name(part_name).ok_or_else(|| {
            let avail: Vec<&str> = rig.bodies.iter().map(|b| b.name.as_str()).collect();
            format!("Unknown part '{part_name}'. Available parts: {}", avail.join(", "))
        })?;
        let frame = rig.solve_fk(st);
        let mut pins = Vec::new();
        for pn in pin_names {
            if let Some(pb) = rig.body_by_name(pn) {
                let c = rig.bodies[pb].center;
                pins.push(IkPin {
                    body: pb,
                    local_point: c,
                    world_target: frame.bodies[pb].apply_point(c),
                });
            }
        }
        let before = st.clone();
        let req = IkRequest {
            body,
            local_point: rig.bodies[body].center,
            target: target_model_mm,
            pins: &pins,
            allow_root_translate: true,
            max_iters: 48,
        };
        let res = rig.solve_ik(st, &req);
        let body_name = rig.bodies[body].name.clone();
        self.push_undo(before);
        self.publish(app);
        Ok((body_name, res))
    }

    /// Recompute FK transforms and publish both `SceneState::kinematic` and `AppState::pose`.
    fn publish(&mut self, app: &mut AppState) {
        let (Some(rig), Some(st)) = (&self.rig, &self.state) else {
            app.pose = PoseView::default();
            app.scene_state.set_kinematic(None);
            return;
        };
        let frame = rig.solve_fk(st);
        let posed = !st.is_rest();

        if posed {
            let mut moves = HashMap::with_capacity(self.bodies.len());
            for (i, b) in self.bodies.iter().enumerate() {
                let Some(el) = b.element else { continue };
                let a = frame.bodies[i].to_affine3x4();
                let w = mul4(&mul4(&b.to_world, &a), &b.from_world);
                let pose = std::array::from_fn(|r| std::array::from_fn(|c| w[r][c] as f32));
                moves.insert(el, pose);
            }
            app.scene_state.set_kinematic(Some(Arc::new(moves)));
        } else {
            app.scene_state.set_kinematic(None);
        }

        let mut joints = Vec::new();
        for j in &rig.joints {
            if !j.in_tree || !j.kind.is_movable() {
                continue;
            }
            let jf = frame.joints[j.index];
            let p_body = &self.bodies[j.parent];
            let c_body = &self.bodies[j.child];
            let world_pivot = f3(apply_pt(&p_body.to_world, jf.pivot));
            let world_axis = f3(apply_dir_unit(&p_body.to_world, jf.axis));
            let world_u = f3(apply_dir_unit(&p_body.to_world, jf.u));
            let world_v = f3(apply_dir_unit(&p_body.to_world, jf.v));
            let val = st.values[j.index];
            let (kind, value, ball_angles, lower, upper, cone_deg, turns_freely) = match j.kind {
                RigJointKind::Revolute { lower, upper, continuous } => (
                    if continuous { PoseJointKind::Bearing } else { PoseJointKind::Hinge },
                    val.scalar().to_degrees() as f32,
                    [0.0; 3],
                    lower.to_degrees() as f32,
                    upper.to_degrees() as f32,
                    0.0,
                    continuous,
                ),
                RigJointKind::Prismatic { lower, upper } => (
                    PoseJointKind::Slider,
                    val.scalar() as f32,
                    [0.0; 3],
                    lower as f32,
                    upper as f32,
                    0.0,
                    false,
                ),
                RigJointKind::Spherical { cone, twist } => {
                    let b = val.ball();
                    let (tlo, thi) = twist.unwrap_or((-std::f64::consts::PI, std::f64::consts::PI));
                    (
                        PoseJointKind::Ball,
                        (b[0] * b[0] + b[1] * b[1]).sqrt().to_degrees() as f32,
                        [b[0].to_degrees() as f32, b[1].to_degrees() as f32, b[2].to_degrees() as f32],
                        tlo.to_degrees() as f32,
                        thi.to_degrees() as f32,
                        cone.to_degrees() as f32,
                        false,
                    )
                }
                RigJointKind::Flex { one_way } => {
                    let b = val.ball();
                    let v = if one_way { val.scalar().to_degrees() as f32 } else { (b[0] * b[0] + b[1] * b[1]).sqrt().to_degrees() as f32 };
                    (
                        PoseJointKind::Flex,
                        v,
                        if one_way { [0.0; 3] } else { [b[0].to_degrees() as f32, b[1].to_degrees() as f32, 0.0] },
                        -120.0,
                        120.0,
                        120.0,
                        false,
                    )
                }
                RigJointKind::Weld => continue,
            };
            let gizmo_radius = ((j.radius * 2.2).clamp(8.0, 32.0) * 0.001) as f32;
            joints.push(PoseJointView {
                index: j.index,
                name: j.name.clone(),
                kind,
                parent_element: p_body.element,
                child_element: c_body.element,
                pivot: world_pivot,
                axis: world_axis,
                u_axis: world_u,
                v_axis: world_v,
                value,
                ball_angles,
                lower,
                upper,
                cone_deg,
                turns_freely,
                locked: st.locked.get(j.index).copied().unwrap_or(false),
                gizmo_radius,
                sign: j.sign as f32,
            });
        }

        let pins = self
            .pins
            .iter()
            .filter_map(|p| {
                let b = self.bodies.get(p.body)?;
                let pt = f3(apply_pt(&b.to_world, frame.bodies[p.body].apply_point(p.local_point)));
                Some(PosePinView { element: p.element, point: pt })
            })
            .collect();

        let selected_joint = self
            .selected_joint
            .filter(|s| joints.iter().any(|j| j.index == *s))
            .or_else(|| joints.first().map(|j| j.index));
        self.selected_joint = selected_joint;
        self.revision = self.revision.wrapping_add(1);
        app.pose = PoseView {
            ready: !joints.is_empty(),
            mode: self.mode,
            selected_joint,
            ik_element: self.ik_drag.map(|d| d.element),
            ik_target: self.ik_drag.map(|d| d.target_world),
            ik_reached: self.ik_drag.map(|d| d.reached_world),
            joints,
            pins,
            posed,
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
            revision: self.revision,
        };
        self.frame = Some(frame);
    }
}
