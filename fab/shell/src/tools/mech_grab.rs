//! Mechanics' pointer tools: hold, throw, pin, dangle or poke a part. A drag
//! follows the camera-facing plane through the picked point; the wheel moves
//! that plane nearer or farther. Only Throw adds release velocity. The sim is
//! the app's: this widget only picks and sends `MechAction`s. A press off
//! every part goes on to the view (orbit, pan).

use crate::api::*;
use crate::api::PaneId;
use crate::handle_style::{GRAB_HALO, GRAB_BALL, PIN_HALO, PIN_STEM, PIN_BALL};
use crate::model::ElementId;
use crate::model::state::pose_apply;
use crate::viewport::pick_ray;
use makepad_widgets_core::*;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    mod.widgets.FabMechGrabBase = #(FabMechGrab::register_widget(vm))
    mod.widgets.FabMechGrab = set_type_default() do mod.widgets.FabMechGrabBase{
        width: Fill
        height: Fill
        draw_prim: mod.draw.DrawGizmoPrim{}
    }
}

#[derive(Clone, Copy, Debug)]
struct Hold {
    element: ElementId,
    tool: MechTool,
    /// The drag plane: a point on it and its normal (printer frame, metres).
    origin: Vec3f,
    normal: Vec3f,
    /// The target now (printer frame, metres).
    target: Vec3f,
}

#[derive(Clone, Copy)]
enum TargetKind { Plate, Piece }

#[derive(Clone, Copy)]
enum TargetId { Element(ElementId), PlateObject(LiveId) }

struct MechTarget {
    id: TargetId,
    kind: TargetKind,
    label: String,
    selected: bool,
    screen: DVec2,
    point: Vec3f,
    dir: Vec3f,
}

impl MechTarget {
    fn key(&self) -> u64 {
        match self.id {
            TargetId::Element(e) => (u64::from(e.0) << 1) | u64::from(matches!(self.kind, TargetKind::Piece)),
            TargetId::PlateObject(object) => (1 << 63) | object.0,
        }
    }

    fn current_element(&self, state: &AppState) -> Option<ElementId> {
        let TargetId::Element(id) = self.id else { return None };
        let element = state.scene.element(id)?;
        let current = match self.kind {
            TargetKind::Plate => state.plate.part_of(id).is_some_and(|i| !state.part_unposed(i)),
            TargetKind::Piece => state.mech.pieces.iter().any(|piece| piece.name == element.name),
        };
        current.then_some(id)
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabMechGrab {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_prim: crate::tools::transform::DrawGizmoPrim,
    #[rust]
    area: Area,
    #[rust(PaneId::PLATE_ZERO)]
    pub pane: PaneId,
    #[rust]
    hold: Option<Hold>,
    #[rust]
    velocity: crate::VelocityTrack,
    /// Each grabbable part's and support piece's name and where it shows on screen (for semantics).
    #[rust]
    targets: Vec<MechTarget>,
    #[rust] drawn_revision: Option<u64>,
    #[rust] drawn_tool: MechTool,
}

fn active(state: &AppState) -> bool {
    state.ui.in_mode(PlateMode::Mechanics) && state.mech.ready
}

impl FabMechGrab {
    pub(crate) fn is_holding(&self) -> bool {
        self.hold.is_some()
    }

    fn select(cx: &mut Cx, element: ElementId, toggle: bool) {
        cx.action(if toggle { ShellAction::SelectToggle(element) } else { ShellAction::SelectOnly(element) });
    }

    fn point_action(tool: MechTool, element: ElementId, at: Vec3f, dir: Vec3f) -> Option<MechAction> {
        match tool {
            MechTool::Pin => Some(MechAction::Pin { element, point: point(at) }),
            MechTool::Poke => Some(MechAction::Poke { element, point: point(at), dv: point(dir * 1.5) }),
            _ => None,
        }
    }

    fn redraw_mechanics(cx: &mut Cx) {
        crate::ui::redraw(cx, &[ids!(viewport), ids!(mech_grab), ids!(tab_mechanics), ids!(xr)]);
    }

    fn ray(&self, cx: &Cx, state: &AppState, at: DVec2) -> crate::model::query::Ray {
        ViewProjector::new(*state.view.camera(self.pane), self.area.rect(cx)).ray(at)
    }

    /// The plate part under a screen point and where on it (printer frame, metres).
    fn part_at(&self, cx: &Cx, state: &AppState, at: DVec2) -> Option<(ElementId, Vec3f, Vec3f)> {
        if !self.area.clipped_rect(cx).contains(at) {
            return None;
        }
        let ray = self.ray(cx, state, at);
        let hit = pick_ray(state, self.pane, &ray)?;
        // anything but the printer: a part, or one link of a chain in the Mechanics scene
        if state.plate.is_context(hit.element) {
            return None;
        }
        Some((hit.element, hit.point, ray.dir))
    }

    fn on_plane(&self, cx: &Cx, state: &AppState, at: DVec2, h: &Hold) -> Option<Vec3f> {
        let ray = self.ray(cx, state, at);
        let d = ray.dir.dot(h.normal);
        if d.abs() < 1e-6 {
            return None;
        }
        let t = (h.origin - ray.origin).dot(h.normal) / d;
        (t > 0.0).then(|| ray.origin + ray.dir * t)
    }

    fn cursor(tool: MechTool) -> MouseCursor {
        match tool {
            MechTool::Grab | MechTool::Throw | MechTool::Dangle => MouseCursor::Hand,
            MechTool::Pin => MouseCursor::Crosshair,
            MechTool::Poke => MouseCursor::Arrow,
        }
    }

    fn release(&mut self, cx: &mut Cx, velocity: Option<[f64; 3]>) {
        if self.hold.take().is_some() {
            self.velocity = Default::default();
            cx.action(MechAction::Release { velocity });
            cx.set_cursor(MouseCursor::Default);
            // Grab feedback and mechanics readouts share the simulated state; selection actions refresh other panels.
            Self::redraw_mechanics(cx);
        }
    }

    fn element_center(state: &AppState, element: ElementId) -> Option<Vec3f> {
        if !state.is_drawn(element) {
            return None;
        }
        let bounds = &state.scene.element(element)?.bounds;
        if aabb_is_empty(bounds) {
            return None;
        }
        let center = aabb_center(bounds);
        Some(state.scene_state.pose(element).map_or(center, |pose| pose_apply(&pose, center)))
    }

    fn disc(&mut self, cx: &mut Cx2d, at: DVec2, radius: f64, color: [f32; 4]) {
        self.draw_prim.disc(cx, Rect { pos: at - dvec2(radius, radius), size: dvec2(radius * 2.0, radius * 2.0) }, color);
    }

    fn held_marker(&mut self, cx: &mut Cx2d, at: DVec2) {
        self.disc(cx, at, 10.0, GRAB_HALO);
        self.disc(cx, at, 5.0, GRAB_BALL);
    }

    fn pin_marker(&mut self, cx: &mut Cx2d, at: DVec2) {
        self.disc(cx, at, 9.0, PIN_HALO);
        // A pin head and a short stem, using the same outlined discs as the grab.
        for y in [0.0, -2.0, -4.0, -6.0] {
            self.disc(cx, at + dvec2(0.0, y), 2.2, PIN_STEM);
        }
        self.disc(cx, at - dvec2(0.0, 10.0), 5.5, PIN_BALL);
    }
}

fn point(v: Vec3f) -> [f64; 3] {
    [v.x as f64, v.y as f64, v.z as f64]
}

impl Widget for FabMechGrab {
    /// Each part as a grab target, so a test or an automation client can take hold of one.
    fn semantics_parts(&self, _cx: &Cx, out: &mut Vec<(u64, Option<u64>, a11y_tree::Node)>) {
        for target in &self.targets {
            let r = 8.0;
            let mut node = a11y_tree::Node {
                role: a11y_tree::Role::Button,
                bounds: makepad_platform::a11y::semantic_rect(Rect { pos: target.screen - dvec2(r, r), size: dvec2(r * 2.0, r * 2.0) }),
                ..Default::default()
            };
            if matches!(target.id, TargetId::Element(_)) {
                node.name = format!("{:?} {}", self.drawn_tool, target.label);
                node.actions = a11y_tree::Actions::SELECT;
                if matches!(self.drawn_tool, MechTool::Pin | MechTool::Poke) {
                    node.actions = node.actions | a11y_tree::Actions::PRESS;
                }
            } else {
                node.name.clone_from(&target.label);
            }
            node.states.set(a11y_tree::States::SELECTED, target.selected);
            out.push((target.key(), None, node));
        }
    }

    fn handle_action(&mut self, cx: &mut Cx, request: &a11y_tree::ActionRequest, scope: &mut Scope) -> a11y_tree::ActionResult {
        use a11y_tree::{ActionResult, Actions};
        if request.node == a11y_tree::NodeId::widget(self.uid.0) || !matches!(request.action, Actions::PRESS | Actions::SELECT | Actions::TOGGLE) {
            return ActionResult::Unhandled;
        }
        if request.action == Actions::TOGGLE { return ActionResult::Unsupported; }
        let target = cx.a11y.action_part_key(request.node).and_then(|key| {
            self.targets.iter().find(|t| t.key() == key)
        });
        let state = scope.data.get::<AppState>().filter(|s| active(s) && self.drawn_revision == Some(s.scene_revision));
        let Some((target, state, element)) = target.zip(state).and_then(|(t, s)| Some((t, s, t.current_element(s)?))) else {
            log!("FabMechGrab: no current element for {:?}", request.node);
            return ActionResult::Unsupported;
        };
        if request.action == Actions::PRESS {
            if self.drawn_tool != state.mech.tool {
                log!("FabMechGrab: the tool changed since the target was drawn");
                return ActionResult::Unsupported;
            }
            let Some(action) = Self::point_action(self.drawn_tool, element, target.point, target.dir) else { return ActionResult::Unsupported };
            Self::select(cx, element, false);
            cx.set_key_focus(self.area);
            cx.action(action);
        } else {
            Self::select(cx, element, false);
        }
        Self::redraw_mechanics(cx);
        ActionResult::Handled
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let Some(state) = scope.data.get::<AppState>() else { return };
        let resetting = matches!(event, Event::Actions(actions) if actions.iter().any(|a| matches!(a.downcast_ref::<MechAction>(), Some(MechAction::Reset | MechAction::Scene(_) | MechAction::Piece(_)))));
        if !active(state) || resetting || matches!(event, Event::WindowLostFocus(_) | Event::Pause | Event::Background) {
            if self.hold.is_some() {
                log!("fab mech: let go of a hold: active {} resetting {resetting} focus lost {}", active(state), matches!(event, Event::WindowLostFocus(_)));
            }
            self.release(cx, None);
            return;
        }
        if self.hold.is_some_and(|h| h.tool != state.mech.tool) {
            self.release(cx, None);
        }
        // Filter BEFORE hits: hits captures a mouse button even if a later
        // FingerDown guard rejects it. Navigation keeps all non-primary presses.
        let picked = if let Event::MouseDown(e) = event {
            if !e.button.is_primary() || e.modifiers.shift || e.handled.get() != Area::Empty || self.hold.is_some() {
                return;
            }
            // a press outside its own viewport (another Plate's, a rail) is not its to take
            if !self.area.clipped_rect(cx).contains(e.abs) {
                return;
            }
            let Some(hit) = self.part_at(cx, state, e.abs) else {
                log!("fab mech: a press at {:?} found no part (viewport {:?})", e.abs, self.area.clipped_rect(cx));
                return;
            };
            Some(hit)
        } else {
            None
        };
        if let Event::MouseMove(e) = event {
            if self.hold.is_none() && (cx.fingers.is_mouse_held_outside(&[self.area]) || self.part_at(cx, state, e.abs).is_none()) {
                return;
            }
        }
        if let Event::Scroll(se) = event {
            if let Some(h) = self.hold {
                // Scale depth by wheel travel, so a trackpad and wheel stay
                // continuous at any camera distance and cannot cross the eye.
                let depth = (h.origin - state.view.camera(self.pane).eye).dot(h.normal * -1.0);
                let next_depth = depth * (se.scroll.y as f32 * 0.002).exp();
                let mut next = Hold { origin: h.origin + h.normal * (depth - next_depth), ..h };
                if next_depth.is_finite() && next_depth > 0.0 {
                    if let Some(target) = self.on_plane(cx, state, se.abs, &next) {
                        next.target = target;
                        self.hold = Some(next);
                        self.velocity.push(se.time, target);
                        cx.action(MechAction::Drag { point: point(target) });
                        // Grab feedback and mechanics readouts share the simulated state; selection actions refresh other panels.
                        Self::redraw_mechanics(cx);
                    }
                }
                se.handled_x.set(true);
                se.handled_y.set(true);
            }
            return;
        }
        match event.hits(cx, self.area) {
            Hit::FingerDown(fe) if fe.device.is_primary_hit() => {
                let Some((element, at, dir)) = picked.or_else(|| self.part_at(cx, state, fe.abs)) else {
                    // A touch has no MouseDown pre-check. Give a miss back to navigation.
                    event.unhandle(cx, &self.area);
                    return;
                };
                log!("fab mech: a press took element {element:?} at {at:?}");
                Self::select(cx, element, fe.modifiers.shift);
                cx.set_key_focus(self.area);
                let tool = state.mech.tool;
                if let Some(action) = Self::point_action(tool, element, at, dir) {
                    cx.action(action);
                } else {
                    // A camera-facing plane, including for an off-centre pick.
                    let normal = (state.view.camera(self.pane).eye - state.view.camera(self.pane).target).normalize();
                    self.hold = Some(Hold { element, tool, origin: at, normal, target: at });
                    self.velocity = Default::default();
                    self.velocity.push(fe.time, at);
                    cx.action(if tool == MechTool::Dangle {
                        MechAction::Dangle { element, point: point(at) }
                    } else {
                        MechAction::Grab { element, point: point(at), hand: false }
                    });
                }
                cx.set_cursor(if self.hold.is_some() { MouseCursor::Grabbing } else { Self::cursor(state.mech.tool) });
                // Grab feedback and mechanics readouts share the simulated state; selection actions refresh other panels.
                Self::redraw_mechanics(cx);
            }
            Hit::FingerMove(fe) => {
                let Some(h) = self.hold else { return };
                cx.set_cursor(MouseCursor::Grabbing);
                if let Some(p) = self.on_plane(cx, state, fe.abs, &h) {
                    self.hold = Some(Hold { target: p, ..h });
                    self.velocity.push(fe.time, p);
                    cx.action(MechAction::Drag { point: point(p) });
                    // Grab feedback and mechanics readouts share the simulated state; selection actions refresh other panels.
                    Self::redraw_mechanics(cx);
                }
            }
            Hit::FingerUp(fe) if fe.device.is_primary_hit() => {
                if let Some(h) = self.hold {
                    let target = self.on_plane(cx, state, fe.abs, &h).unwrap_or(h.target);
                    // Include the release timestamp so holding still before letting
                    // go ages out an earlier flick in the shared 40 ms tracker.
                    self.velocity.push(fe.time, target);
                    if !fe.cancelled && target != h.target {
                        cx.action(MechAction::Drag { point: point(target) });
                    }
                    let velocity = (h.tool == MechTool::Throw && !fe.cancelled).then(|| point(self.velocity.velocity()));
                    self.release(cx, velocity);
                }
            }
            Hit::FingerHoverIn(_) | Hit::FingerHoverOver(_) => cx.set_cursor(Self::cursor(state.mech.tool)),
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        cx.add_rect_area(&mut self.area, rect);
        self.targets.clear();
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        if self.drawn_revision != Some(state.scene_revision) {
            cx.a11y.retire_parts(self.uid.0);
            self.drawn_revision = Some(state.scene_revision);
        }
        self.drawn_tool = state.mech.tool;
        if !active(state) {
            return DrawStep::done();
        }
        let proj = ViewProjector::new(*state.view.camera(self.pane), rect);
        for (i, p) in state.plate.parts.iter().enumerate() {
            if state.part_unposed(i) {
                continue;
            }
            let c = p.center();
            let mut w = vec3(c[0] as f32 * 0.001, c[1] as f32 * 0.001, c[2] as f32 * 0.001);
            if let (Some(e), Some(m)) = (p.element, state.scene_state.moves.as_ref()) {
                if let Some(a) = m.get(&e) {
                    w = vec3(a[0][0] * w.x + a[0][1] * w.y + a[0][2] * w.z + a[0][3], a[1][0] * w.x + a[1][1] * w.y + a[1][2] * w.z + a[1][3], a[2][0] * w.x + a[2][1] * w.y + a[2][2] * w.z + a[2][3]);
                }
            }
            if let Some(s) = proj.project(w) {
                let selected = p.element.is_some_and(|e| state.scene_state.selection.set.contains(&e));
                let id = p.element.map_or_else(|| TargetId::PlateObject(LiveId::from_str(&p.object)), TargetId::Element);
                self.targets.push(MechTarget { id, kind: TargetKind::Plate, label: p.name.clone(),
                    selected, screen: s, point: w, dir: proj.ray(s).dir });
            }
        }
        for piece in &state.mech.pieces {
            let Some(e) = state.scene.elements.iter().find(|e| e.name == piece.name).map(|e| e.id) else { continue };
            let [x, y, z] = piece.grip;
            let at = state.scene_state.pose(e).map_or(vec3(x, y, z), |pose| pose_apply(&pose, vec3(x, y, z)));
            if let Some(s) = proj.project(at) {
                self.targets.push(MechTarget { id: TargetId::Element(e), kind: TargetKind::Piece, label: piece.label.clone(),
                    selected: state.scene_state.selection.set.contains(&e), screen: s, point: at, dir: proj.ray(s).dir });
            }
        }
        for element in &state.mech.pinned {
            if let Some(at) = Self::element_center(state, *element).and_then(|p| proj.project(p)) {
                self.pin_marker(cx, at);
            }
        }
        // The state also covers a hold from another input device. Show the
        // body's centre as well as the desktop target when it is held here.
        if let Some(element) = state.mech.grabbed_element {
            if let Some(at) = Self::element_center(state, element).and_then(|p| proj.project(p)) {
                self.held_marker(cx, at);
            }
        }
        if let Some(h) = self.hold {
            if state.mech.grabbed_element == Some(h.element) || state.mech.grabbed_element.is_none() {
                if let Some(at) = proj.project(h.target) {
                    self.held_marker(cx, at);
                }
            }
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::shell::tests::PartTest;
    use a11y_tree::{ActionResult, Actions as A};
    use std::sync::Arc;

    #[test]
    fn mech_press_uses_the_drawn_element_and_ray() {
        let mut test = PartTest::new(|vm| {
            crate::tools::transform::script_mod(vm);
            super::script_mod(vm);
            let value = vm.eval(script! { use mod.widgets.* FabMechGrab{} });
            WidgetRef::script_from_value(vm, value)
        });
        let grip = vec3(0.018, 0.01, 0.012);
        let pane = PaneId::PLATE_ZERO;
        let element = {
            let mut state = test.state.borrow_mut();
            state.scene = Arc::new(crate::model::Scene::from_model(crate::model::fixture::parts(), &mut |_| {}));
            let e = state.scene.elements[0].clone();
            state.plate.parts = vec![PlatePart { element: Some(e.id), name: "Body".into(), ..Default::default() },
                PlatePart { object: "plate-a".into(), name: "Pending".into(), ..Default::default() },
                PlatePart { object: "plate-b".into(), name: "Other plate".into(), min_mm: [20.; 3], max_mm: [20.; 3], ..Default::default() }];
            state.mech.pieces = vec![MechPieceView { name: e.name, label: "Grip".into(), grip: [grip.x, grip.y, grip.z], ..Default::default() }];
            state.ui.enter(Workspace::Mechanics);
            state.mech.ready = true;
            e.id
        };
        let mut ids = None;
        let camera = *test.state.borrow().view.camera(pane);
        for tool in [MechTool::Pin, MechTool::Poke, MechTool::Grab, MechTool::Throw, MechTool::Dangle] {
            {
                let mut state = test.state.borrow_mut();
                state.mech.tool = tool;
                *state.view.camera_mut(pane) = camera;
            }
            test.draw();
            let body = test.named(&format!("{tool:?} Body")).id;
            let piece = test.named(&format!("{tool:?} Grip")).id;
            assert_ne!(body, piece, "the two kinds on the same element have distinct keys");
            assert_eq!(*ids.get_or_insert((body, piece)), (body, piece), "changing tools preserves both identities");
            let instant = matches!(tool, MechTool::Pin | MechTool::Poke);
            let mask = if instant { A::SELECT | A::PRESS } else { A::SELECT };
            let area = test.root.borrow::<FabMechGrab>().unwrap().area;
            let proj = ViewProjector::new(camera, area.rect(&test.cx));
            test.state.borrow_mut().view.camera_mut(pane).eye.x += 0.5;
            for (node, at) in [(body, vec3(0., 0., 0.)), (piece, grip)] {
                assert_eq!(test.tree.node(node).unwrap().actions, mask, "{tool:?} offers exactly its supported actions");
                test.cx.set_key_focus(Area::Empty);
                let (result, actions) = test.act(node, A::SELECT);
                assert_eq!(result, ActionResult::Handled, "{tool:?} SELECT selects either kind");
                assert!(actions.len() == 2 && matches!(actions[0].downcast_ref(), Some(ShellAction::SelectOnly(e)) if *e == element)
                    && actions[1].downcast_ref::<crate::ui::Redraw>().is_some(), "SELECT emits only selection and redraw");
                assert_eq!(test.cx.next_key_focus(), Area::Empty, "SELECT leaves key focus alone");
                let (result, actions) = test.act(node, A::PRESS);
                if instant {
                    let dir = proj.ray(proj.project(at).expect("the target projects")).dir;
                    let expected = if tool == MechTool::Pin { MechAction::Pin { element, point: point(at) } }
                        else { MechAction::Poke { element, point: point(at), dv: point(dir * 1.5) } };
                    assert_eq!(result, ActionResult::Handled, "Pin and Poke accept PRESS");
                    assert!(actions.len() == 3 && matches!(actions[0].downcast_ref(), Some(ShellAction::SelectOnly(e)) if *e == element)
                        && actions[1].downcast_ref::<MechAction>() == Some(&expected) && actions[2].downcast_ref::<crate::ui::Redraw>().is_some(),
                        "PRESS uses this kind's world point and the drawn camera ray after selecting");
                    assert_eq!(test.cx.next_key_focus(), area, "Pin and Poke focus the picker");
                } else {
                    assert!(result == ActionResult::Unsupported && actions.is_empty(), "a hold-only tool refuses PRESS before selecting");
                }
                assert!(!test.root.borrow::<FabMechGrab>().unwrap().is_holding(), "semantic actions never begin a hold");
            }
            let pending = test.named("Pending");
            assert!(pending.actions.is_empty(), "the element-less part is named without a verb and offers no actions");
            let pending = pending.id;
            for (node, verb) in [(pending, A::PRESS), (pending, A::SELECT), (body, A::TOGGLE)] {
                let (result, actions) = test.act(node, verb);
                assert!(result == ActionResult::Unsupported && actions.is_empty(), "an unavailable mechanics verb {verb:?} has no effect");
            }
            if tool == MechTool::Pin {
                test.state.borrow_mut().mech.tool = MechTool::Poke;
                let (result, actions) = test.act(piece, A::PRESS);
                assert!(result == ActionResult::Unsupported && actions.is_empty(), "a drawn Pin cannot turn into a Poke");
                assert_eq!(test.act(piece, A::SELECT).0, ActionResult::Handled, "SELECT survives a tool change before redraw");
            }
        }
        let (body, piece) = ids.unwrap();
        let pending = test.named("Pending").clone();
        let other = test.named("Other plate").clone();
        assert_ne!(pending.id, other.id, "distinct element-less plate objects have distinct IDs");
        assert_ne!(pending.bounds, other.bounds, "the two plate targets project to distinct bounds");
        {
            let mut state = test.state.borrow_mut();
            *state.view.camera_mut(pane) = camera;
            state.plate.parts.swap(1, 2);
            state.plate.parts[2].name = "Renamed plate".into();
        }
        test.draw();
        for (name, saved) in [("Renamed plate", &pending), ("Other plate", &other)] {
            let target = test.named(name);
            assert_eq!((target.id, target.bounds), (saved.id, saved.bounds), "the plate object keeps its ID and bounds through reorder and renaming");
        }
        test.state.borrow_mut().plate.parts.remove(1);
        test.draw();
        assert_eq!(test.named("Renamed plate").id, pending.id, "the surviving plate keeps its ID");
        test.assert_refused(other.id, A::PRESS, ActionResult::NoSuchNode, "the removed plate cannot be pressed");
        test.assert_refused(pending.id, A::SELECT, ActionResult::Unsupported, "the surviving plate is still descriptive");
        test.state.borrow_mut().mech.pieces.clear();
        let (result, actions) = test.act(piece, A::SELECT);
        assert!(result == ActionResult::Unsupported && actions.is_empty(), "the plate target cannot receive a removed piece's SELECT");
        test.state.borrow_mut().scene_revision += 1;
        let (result, actions) = test.act(body, A::SELECT);
        assert!(result == ActionResult::Unsupported && actions.is_empty(), "a reused dense ID is refused before republishing");
        test.draw();
        assert_eq!(test.act(body, A::SELECT).0, ActionResult::NoSuchNode, "scene replacement retires the old target IDs");
        for target in [piece, pending.id] {
            test.assert_refused(target, A::PRESS, ActionResult::NoSuchNode, "scene replacement retires each old part");
        }
    }
}
