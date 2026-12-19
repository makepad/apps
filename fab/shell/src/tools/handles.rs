//! Shape handles: the selected part's parameters as handles in the view,
//! generated from their anchors (see [`crate::params`]). An arrow for a
//! length along an axis, a ring for a radius, an arc for an angle, a point
//! for a position or a profile's control points, + and − for a count.
//!
//! They show in the Edit shape mode (E), so they never clash with the move,
//! turn and scale gizmo. Which handles: the focused feature's (click a
//! feature of the part, or its group in the panel), else the part's declared
//! parameters, else its own object's fields. A parameter hovered in the
//! panel lights up here in any mode, with a faint box on the small features
//! it shapes unless its ghost shows them. No box shows while a value is edited.
//!
//! A drag previews the value live ([`ParamAction::Preview`], coalesced by the
//! app: the mesh and the slice follow the newest value) and commits one undo
//! step on release. A drag is continuous; Shift moves at a tenth of the speed without
//! a jump. Cmd (Ctrl off a Mac) snaps to whole steps or nearby faces of the part's
//! other features. A label by the pointer shows the value while dragging; a
//! double-click on a handle types one in.

use crate::api::*;
use crate::api::PaneId;
use crate::handle_style::*;
use crate::params::*;
use crate::ui::parts::active_part;
use super::fine_drag::{inside, readout_rect, Fine, SNAP_DEG, SNAP_MM, SNAP_SCALE};
use super::picks;
use makepad_widgets_core::*;
use std::sync::Arc;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    /// A segment from `a` to `b` (quad-local) with round caps, a disc (`kind` 1), or a
    /// rounded square (`kind` 2).
    mod.draw.DrawHandlePrim = mod.std.set_type_default() do #(DrawHandlePrim::script_shader(vm)){
        ..mod.draw.DrawQuad
        a: vec2(0.0, 0.0)
        b: vec2(0.0, 0.0)
        c: vec2(0.0, 0.0)
        width: 2.0
        kind: 0.0
        color: vec4(1.0, 1.0, 1.0, 1.0)
        pixel: fn() {
            let p = self.pos * self.rect_size
            if self.kind > 2.5 {
                // a filled triangle a, b, c (either winding)
                let d0 = (p.x - self.a.x) * (self.b.y - self.a.y) - (p.y - self.a.y) * (self.b.x - self.a.x)
                let d1 = (p.x - self.b.x) * (self.c.y - self.b.y) - (p.y - self.b.y) * (self.c.x - self.b.x)
                let d2 = (p.x - self.c.x) * (self.a.y - self.c.y) - (p.y - self.c.y) * (self.a.x - self.c.x)
                let pos = step(0.0, d0) * step(0.0, d1) * step(0.0, d2)
                let neg = step(0.0, 0.0 - d0) * step(0.0, 0.0 - d1) * step(0.0, 0.0 - d2)
                let inside = min(pos + neg, 1.0)
                return vec4(self.color.xyz * self.color.w * inside, self.color.w * inside)
            }
            if self.kind > 1.5 {
                let sdf = Sdf2d.viewport(p)
                sdf.box(1.0, 1.0, self.rect_size.x - 2.0, self.rect_size.y - 2.0, 3.0)
                sdf.fill_keep(self.color)
                sdf.stroke(vec4(0.0, 0.0, 0.0, #(OUTLINE_ALPHA)), #(OUTLINE_PX))
                return sdf.result
            }
            if self.kind > 0.5 {
                let sdf = Sdf2d.viewport(p)
                let c = self.rect_size * 0.5
                sdf.circle(c.x, c.y, min(c.x, c.y) - 1.0)
                sdf.fill_keep(self.color)
                sdf.stroke(vec4(0.0, 0.0, 0.0, #(OUTLINE_ALPHA)), #(OUTLINE_PX))
                return sdf.result
            }
            let pa = p - self.a
            let ba = self.b - self.a
            let h = clamp(dot(pa, ba) / max(dot(ba, ba), 0.0001), 0.0, 1.0)
            let d = length(pa - ba * h) - self.width * 0.5
            let alpha = clamp(0.5 - d / 0.75, 0.0, 1.0)
            return vec4(self.color.xyz * self.color.w * alpha, self.color.w * alpha)
        }
    }

    mod.widgets.FabShapeHandlesBase = #(FabShapeHandles::register_widget(vm))
    mod.widgets.FabShapeHandles = set_type_default() do mod.widgets.FabShapeHandlesBase{
        width: Fill
        height: Fill
        draw_prim: mod.draw.DrawHandlePrim{}
        draw_text: mod.draw.DrawText{
            color: #xffffff
            text_style: theme.font_bold{ font_size: fab.font_size_ui }
        }
        draw_hint: mod.draw.DrawText{
            color: #xb2bcc9
            text_style: theme.font_regular{ font_size: fab.font_size_small }
        }
        draw_tag: mod.draw.DrawHandlePrim{ kind: #(HandlePrim::RoundedSquare as u32 as f32) }
        editor: ValueInput{ width: 120 height: theme.prop_row_height min: 0.0 max: 0.0 step: 0.01 precision: 2 }
    }
}

#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
pub struct DrawHandlePrim {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    pub a: Vec2f,
    #[live]
    pub b: Vec2f,
    #[live]
    pub c: Vec2f,
    #[live]
    pub width: f32,
    #[live]
    pub kind: f32,
    #[live]
    pub color: Vec4f,
}

impl DrawHandlePrim {
    /// A filled triangle (window points).
    pub fn set_triangle(&mut self, cx: &mut Cx2d, p: [DVec2; 3], color: Vec4f) {
        let lo = dvec2(p[0].x.min(p[1].x).min(p[2].x) - 1.0, p[0].y.min(p[1].y).min(p[2].y) - 1.0);
        let hi = dvec2(p[0].x.max(p[1].x).max(p[2].x) + 1.0, p[0].y.max(p[1].y).max(p[2].y) + 1.0);
        self.kind = HandlePrim::Triangle as u32 as f32;
        self.a = vec2((p[0].x - lo.x) as f32, (p[0].y - lo.y) as f32);
        self.b = vec2((p[1].x - lo.x) as f32, (p[1].y - lo.y) as f32);
        self.c = vec2((p[2].x - lo.x) as f32, (p[2].y - lo.y) as f32);
        self.color = color;
        self.draw_abs(cx, Rect { pos: lo, size: hi - lo });
    }

    /// A round-capped segment from `a` to `b` (window points).
    pub fn set_segment(&mut self, cx: &mut Cx2d, a: DVec2, b: DVec2, width: f64, color: Vec4f) {
        let pad = width + 2.0;
        let lo = dvec2(a.x.min(b.x) - pad, a.y.min(b.y) - pad);
        let hi = dvec2(a.x.max(b.x) + pad, a.y.max(b.y) + pad);
        self.kind = HandlePrim::Segment as u32 as f32;
        self.width = width as f32;
        self.a = vec2((a.x - lo.x) as f32, (a.y - lo.y) as f32);
        self.b = vec2((b.x - lo.x) as f32, (b.y - lo.y) as f32);
        self.color = color;
        self.draw_abs(cx, Rect { pos: lo, size: hi - lo });
    }
}

/// Grab radius around a handle's grip (points).
const GRAB: f64 = 10.0;
/// What a no-trees area shows in (linear): amber, apart from the tools' red and blue.
const NO_TREES_RGB: [f32; 3] = [1.0, 0.62, 0.12];
/// What a print settings area shows in (linear): a pale cyan, apart from both.
const SETTINGS_RGB: [f32; 3] = [0.3, 0.85, 0.95];
/// The Strength list's picked place.
const WEAK_SPOT_RGB: [f32; 3] = [1.0, 0.35, 0.3];

/// How a body is drawn: its colour, its faces' and outline's alpha, and the outline's width.
struct Look {
    rgb: [f32; 3],
    film: f32,
    outline: f32,
    width: f64,
}

/// What a press hits.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    HandleGrip { key: String, grip: HandleGrip },
    Count { key: String, delta: f64 },
}

struct HandleNode {
    name: String,
    value: String,
    rect: Rect,
    key: u64,
    count: Option<(String, f64)>,
}

fn count_key(object: &str, param: &str, delta: f64) -> u64 {
    (1 << 63) | (LiveId::from_str(object).str_append(param).0 << 1) | u64::from(delta > 0.0)
}

/// What a primary press in `FabShapeHandles::pick_input` will do if released without dragging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeldKind {
    /// Normal click inside Edit shape (`GizmoMode::Shape`), optionally Shift-adding, double-clicking,
    /// or Alt-selecting an edge loop.
    Active { add: bool, body: bool, edge_loop: bool },
    /// Second click on an already-selected model in Select mode: enters sequential sub-element
    /// mode (`GizmoMode::Shape`, `PickKind::Any`) and selects the face, edge (or loop with Alt), or
    /// vertex under the pointer.
    SequentialEnter { edge_loop: bool },
    /// Plain click on an unselected model while in sequential sub-element mode: clears prior sub-element
    /// picks, exits back to whole-model mode (`GizmoMode::Off`), and previews sub-elements on the new model.
    SequentialSwitch,
    /// Plain click on empty space while in sequential sub-element mode: clears picks and returns to `GizmoMode::Off`.
    SequentialClear,
    /// Plain first click on an unselected model in `GizmoMode::Off`: `ToolSet` selects the model; on release,
    /// immediately triggers a sub-element hover preview at the pointer.
    FirstSelect,
}

/// Snapshot of the latest hover location in the viewport so pressing or releasing Alt immediately
/// refreshes the edge-loop hover preview without requiring pointer movement.
#[derive(Clone, Copy, Debug)]
struct LastHover {
    pos: DVec2,
    rect: Rect,
    scene: super::picks::SceneHit,
    gizmo_busy: bool,
    shift: bool,
}

#[derive(Clone, Debug)]
struct Drag {
    key: String,
    grip: HandleGrip,
    part: usize,
    object: String,
    /// Handle and value captured at drag start so mid-drag preview rebuilds never shift the drag
    /// reference frame or cause closed-loop oscillation.
    start_handle: ParamHandle,
    start_value: ParamValue,
    value: ParamValue,
    fine: Vec<Fine>,
    pointer: DVec2,
    /// The value changed at some point in this gesture.
    moved: bool,
    snapped: bool,
}

/// Sibling balanced-dimension snap targets for a numeric parameter handle (e.g. box `.size.0`
/// matching `.size.1`/`.size.2`, cone `.top_radius` matching `.radius`, cylinder `.height`
/// matching `2 * radius`, or paired `rx`/`ry` / `width`/`depth` parameters).
fn balanced_targets(p: &ParamView, params: &[ParamView]) -> Vec<f64> {
    let mut out = Vec::new();
    let push_unique = |out: &mut Vec<f64>, v: f64| {
        if v.is_finite() && v > 1e-4 && !out.iter().any(|x| (*x - v).abs() < 1e-6) {
            out.push(v);
        }
    };
    let num_of = |key: &str| -> Option<f64> {
        params.iter().find(|q| q.key == key).and_then(|q| q.value.num())
    };
    if let Some((prefix, idx)) = p.key.rsplit_once(".size.") {
        for k in ["0", "1", "2"] {
            if k != idx {
                if let Some(v) = num_of(&format!("{prefix}.size.{k}")) {
                    push_unique(&mut out, v);
                }
            }
        }
    } else if let Some((prefix, field)) = p.key.rsplit_once('.') {
        let siblings: &[(&str, f64)] = match field {
            "top_radius" => &[("radius", 1.0)],
            "radius" => &[("top_radius", 1.0)],
            "height" => &[("radius", 2.0), ("width", 1.0), ("depth", 1.0)],
            "width" => &[("depth", 1.0), ("length", 1.0), ("height", 1.0)],
            "depth" | "length" => &[("width", 1.0), ("height", 1.0)],
            "radius_x" => &[("radius_y", 1.0)],
            "radius_y" => &[("radius_x", 1.0)],
            "rx" => &[("ry", 1.0)],
            "ry" => &[("rx", 1.0)],
            _ => &[],
        };
        for &(sib, scale) in siblings {
            if let Some(v) = num_of(&format!("{prefix}.{sib}")) {
                push_unique(&mut out, v * scale);
            }
        }
    }
    out
}

fn snap_balanced_param(v: f64, targets: &[f64], tol_mm: f64) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    for &t in targets {
        let band = tol_mm.max((t.abs() * 0.04).clamp(0.5, 4.0)).min(6.0);
        let d = (v - t).abs();
        if d <= band && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, t));
        }
    }
    best.map(|(_, t)| t)
}

/// Evaluate one pointer step of an active handle drag against its frozen start frame.
fn step_drag(
    drag: &mut Drag,
    p: &ParamView,
    params: &[ParamView],
    boxes: &[ObjectBox],
    ptr: &DragPointer,
    view: V3,
    tol_mm: f64,
    shift: bool,
    snap: bool,
) -> Option<ParamValue> {
    let h = &drag.start_handle;
    let raw = drag_value(h, &drag.start_value, drag.grip, ptr, view)?;
    let now = drag.start_value.num().unwrap_or(0.0);
    let balanced = if shift { Vec::new() } else { balanced_targets(p, params) };
    let (value, snapped) = dragged(
        p,
        raw,
        drag.grip,
        &mut drag.fine,
        shift,
        snap,
        |v| edge_snap(h, now, v, boxes, &p.objects, tol_mm),
        |v| snap_balanced_param(v, &balanced, tol_mm),
    );
    drag.snapped = snapped;
    Some(value)
}

/// What a handle's drag sets for the pointer's raw value: continuous, a tenth of the speed
/// with Shift, and whole steps with Cmd/Ctrl. A nearby face takes priority over a step, and
/// sibling balanced dimensions (square / cube / cylinder) snap unless Shift is held.
/// Numbers are held at their label's precision. The bool says whether a snap engaged.
fn dragged(
    p: &ParamView,
    raw: ParamValue,
    grip: HandleGrip,
    fine: &mut [Fine],
    shift: bool,
    snap: bool,
    edge: impl Fn(f64) -> Option<f64>,
    balanced: impl Fn(f64) -> Option<f64>,
) -> (ParamValue, bool) {
    let step = match p.kind {
        ParamKind::Angle => SNAP_DEG,
        ParamKind::Ratio => SNAP_SCALE,
        ParamKind::Count | ParamKind::Seed => 1.0,
        ParamKind::Number if p.step > 0.0 && p.step < 0.1 => p.step,
        _ => SNAP_MM,
    };
    let mut snapped = false;
    let value = match raw {
        ParamValue::Num(x) => {
            let v = fine[0].value_with(x, shift, snap, step);
            let face = if snap { edge(v) } else { None };
            let bal = if face.is_none() && !shift { balanced(v) } else { None };
            snapped = face.is_some() || bal.is_some();
            let scale = 10.0_f64.powi(precision(p.kind, p.step) as i32);
            ParamValue::Num((clamp_value(p, face.or(bal).unwrap_or(v)) * scale).round() / scale)
        }
        ParamValue::Point(mut c) => {
            for (k, x) in c.iter_mut().enumerate() {
                *x = (fine[k].value_with(*x, shift, snap, SNAP_MM) * 100.0).round() / 100.0;
            }
            ParamValue::Point(c)
        }
        ParamValue::Profile(mut pts) => {
            if let Some(q) = pts.get_mut(grip.point) {
                for (k, x) in q.iter_mut().enumerate() {
                    *x = (fine[k].value_with(*x, shift, snap, SNAP_MM) * 100.0).round() / 100.0;
                }
            }
            ParamValue::Profile(pts)
        }
        other => other,
    };
    (value, snapped)
}

#[derive(Clone, Debug)]
struct Shape {
    target: Target,
    at: DVec2,
}

/// What a box shows a value as: a ratio in percent, anything else as it is.
fn typed_scale(p: &ParamView) -> f64 {
    if p.kind == ParamKind::Ratio { 100.0 } else { 1.0 }
}

/// A print settings box's size or position row as it reads on the plate, as its rows in the
/// Overrides editor do ([`plate_axis`]); none for any other row.
fn box_axis(state: &AppState, p: &ParamView) -> Option<PlateAxis> {
    let boxed = state.params.areas.iter().any(|a| a.kind == AreaKind::Settings && p.objects.contains(&a.object));
    plate_axis(p).filter(|_| boxed)
}

#[derive(Script, ScriptHook, WidgetRef, WidgetRegister)]
pub struct FabShapeHandles {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[rust(true)]
    visible: bool,
    #[live]
    draw_prim: DrawHandlePrim,
    #[live]
    draw_text: DrawText,
    #[live]
    draw_hint: DrawText,
    #[live]
    draw_tag: DrawHandlePrim,
    #[live]
    editor: ValueInput,
    #[rust]
    area: Area,
    #[rust(PaneId::PLATE_ZERO)]
    pub pane: PaneId,
    #[rust]
    shapes: Vec<Shape>,
    #[rust]
    hover: Option<Target>,
    #[rust]
    drag: Option<Drag>,
    /// The parameter being typed into (double-click), and where.
    #[rust]
    editing: Option<(String, usize, String, DVec2)>,
    /// The typed box's name on the semantic tree: its handle's value.
    #[rust]
    editor_name: String,
    /// A refused value's reason, kept at the handle once its box closes: the tip's end.
    #[rust]
    refusal: Timer,
    /// The command at a pick whose value box was opened ([`crate::params::CommandView::rev`]):
    /// a new command opens its box once.
    #[rust]
    command_rev: u64,
    /// Press position for a feature pick (a click that is not a drag).
    #[rust]
    press: Option<DVec2>,
    /// A press in the Edit shape mode held still opens Select Other ([`super::picks`]): its
    /// timer, and where it was pressed along with what releasing it will do.
    #[rust]
    hold: Timer,
    #[rust]
    held: Option<(DVec2, HeldKind, super::picks::SceneHit)>,
    /// The right press waiting for the ring, and the latest position within its travel threshold.
    #[rust]
    menu_down: Option<(DVec2, DVec2)>,
    #[rust]
    menu_hold: Timer,
    /// Keep grips and other widgets underneath the ring from capturing its next click.
    #[rust]
    menu_lock: Option<makepad_platform::event::SweepLock>,
    #[rust]
    menu_opening: u64,
    #[rust]
    menu_repeat: Option<(String, f64)>,
    /// Where the last click picked, until the pointer moves off it: a press there is the pick's
    /// (a double click's second), though the first click's part now shows a handle under it.
    #[rust]
    last_pick: Option<DVec2>,
    /// Latest resting pointer location inside the viewport, used to refresh edge-loop hover
    /// preview immediately when Alt is pressed or released.
    #[rust]
    last_hover: Option<LastHover>,
    /// Whether Alt/Option is currently held (tracked across pointer modifiers and key events).
    #[rust]
    alt_down: bool,
    /// Frames while a ghost fades.
    #[rust]
    next_frame: NextFrame,
    /// The handles drawn, for their semantic nodes: (name, value text, grip rect).
    #[rust]
    nodes: Vec<HandleNode>,
    #[rust]
    drawn_object: String,
    /// The shown profiles' object, parameter and point count, independent of parameter order.
    #[rust]
    profile_topology: u64,
    /// The print settings box drawn (it is drawn while picked): its name, its size and middle on
    /// the plate as drawn, its screen rect; for its semantic node.
    #[rust]
    drawn_box: Option<(String, String, Rect)>,
    /// What the rebuild says, for its semantic node (it is not drawn over the view).
    #[rust]
    status: Option<(String, Rect)>,
}

/// How long a press is held still before Select Other opens (seconds).
const HOLD_SECONDS: f64 = 0.45;
const MENU_HOLD_SECONDS: f64 = 0.3;

fn mm(p: V3) -> Vec3f {
    vec3(p[0] as f32 * 0.001, p[1] as f32 * 0.001, p[2] as f32 * 0.001)
}

/// True when `p` is a bidirectional extrusion bevel parameter (positive = fillet, negative = chamfer).
fn is_bidirectional_bevel(p: &ParamView) -> bool {
    p.min < 0.0 && p.label.to_ascii_lowercase().contains("bevel")
}

/// Colour override for 3D model handles so sketch bevels/chamfers match the overlay palette.
fn param_base_color(p: &ParamView, h: &ParamHandle, shown: &ParamValue) -> Color {
    if is_bidirectional_bevel(p) {
        return match shown {
            ParamValue::Num(v) if *v < 0.0 => [0.76, 0.50, 1.0, 1.0],
            _ => [0.16, 0.88, 0.96, 1.0],
        };
    }
    if p.label == "Height" && matches!(h, ParamHandle::Linear { .. }) {
        return [0.24, 0.74, 1.0, 1.0];
    }
    handle_shape(h).color()
}

/// Concise drag/interaction tooltip hint shown when hovering a 3D model parameter handle.
fn handle_hint(p: &ParamView) -> &'static str {
    if is_bidirectional_bevel(p) {
        return if p.label.starts_with("Edge") {
            "Drag inward for fillet · outward for chamfer · double-click to type"
        } else if p.label.starts_with("Top") {
            "Drag down for fillet · up for chamfer · double-click to type"
        } else {
            "Drag up for fillet · down for chamfer · double-click to type"
        };
    }
    match p.handle.as_ref() {
        Some(ParamHandle::Linear { .. }) => "Drag arrow to adjust · double-click to type",
        Some(ParamHandle::Radius { .. }) => "Drag ring to resize · double-click to type",
        Some(ParamHandle::Angle { .. }) => "Drag arc to turn · double-click to type",
        Some(ParamHandle::Point { .. }) => "Drag point to move",
        Some(ParamHandle::Profile { .. }) => "Drag vertex to reshape profile",
        Some(ParamHandle::Count { .. }) => "Click + or − to change count",
        None => "",
    }
}

/// Display text for a handle parameter, turning signed bidirectional bevels into fillet/chamfer labels.
fn param_title(p: &ParamView, v: &ParamValue, grip: HandleGrip, axis: &Option<PlateAxis>) -> String {
    if is_bidirectional_bevel(p) {
        if let ParamValue::Num(x) = v {
            if p.label.starts_with("Edge") {
                let kind = if x.abs() < 1e-6 { "Edge bevel" } else if *x < 0.0 { "Chamfer" } else { "Fillet" };
                return format!("{kind}  {}", format_value(p, &ParamValue::Num(x.abs())));
            }
            let side = if p.label.starts_with("Top") { "Top" } else { "Bottom" };
            let kind = if x.abs() < 1e-6 { "bevel" } else if *x < 0.0 { "chamfer" } else { "fillet" };
            return format!("{side} {kind}  {}", format_value(p, &ParamValue::Num(x.abs())));
        }
    }
    match (v, grip, axis) {
        (ParamValue::Profile(pts), g, _) => pts.get(g.point).map(|q| format!("{} {}: {:.1}, {:.1} mm", p.label, g.point + 1, q[0], q[1])).unwrap_or_default(),
        (ParamValue::Num(x), _, Some(a)) => format!("{}  {}", a.label, format_value(p, &ParamValue::Num(a.sign * x))),
        _ => format!("{}  {}", p.label, format_value(p, v)),
    }
}

/// The shared visual vocabulary for a parameter's existing handle definition.
pub fn handle_shape(h: &ParamHandle) -> HandleShape {
    match h {
        ParamHandle::Linear { .. } => HandleShape::Length,
        ParamHandle::Radius { .. } => HandleShape::Radius,
        ParamHandle::Angle { .. } => HandleShape::Angle,
        ParamHandle::Point { .. } => HandleShape::Point,
        ParamHandle::Profile { .. } => HandleShape::Profile,
        ParamHandle::Count { .. } => HandleShape::Count,
    }
}

/// True when parameter `p` of part `pp` is a sketch extrusion's height or bevel parameter
/// already served by the unified 3D sketch handles in `tools::sketch` + `overlay::draw_sketch`.
fn is_unified_sketch_param(state: &AppState, pp: &PartParamsView, p: &ParamView) -> bool {
    if state.plate.merged_seams.iter().any(|s| s.param_key == p.key) {
        return true;
    }
    let Some(part) = state.plate.parts.iter().find(|part| part.object == pp.object) else {
        return false;
    };
    let Some((_, name, make)) = super::transform::sketch_solid(state, part) else {
        return false;
    };
    if !matches!(make, SketchMake::Extrude { .. } | SketchMake::ExtrudeRegion { .. } | SketchMake::Wall { .. } | SketchMake::Loft { .. }) {
        return false;
    }
    let Some(param) = p.key.rsplit(['.', '/', ':']).next() else {
        return false;
    };
    matches!(param.strip_prefix(name.as_str()), Some("_height" | "_top" | "_bottom"))
}

/// The parameters whose handles show on desktop for a part, suppressing legacy sketch extrusion
/// arrows that are unified into `tools::sketch` + `overlay::draw_sketch`.
fn desktop_shown_params<'a>(state: &'a AppState, pp: &'a PartParamsView) -> Vec<&'a ParamView> {
    if state.params.command.is_some() {
        return shown_params(state, pp);
    }
    shown_params(state, pp)
        .into_iter()
        .filter(|p| !is_unified_sketch_param(state, pp, p))
        .collect()
}

/// The parameters whose handles show for a part.
pub fn shown_params<'a>(state: &'a AppState, pp: &'a PartParamsView) -> Vec<&'a ParamView> {
    // a command at a pick on this part (Round): its handle alone
    if let Some(c) = state.params.command.as_ref().filter(|c| c.object == pp.object && c.param.handle.is_some()) {
        return vec![&c.param];
    }
    if state.steps.marker.is_some() { return Vec::new(); }
    let with = |p: &&ParamView| p.handle.is_some() && !p.detail && !p.derived;
    if let Some(focus) = &state.params.focus {
        let v: Vec<&ParamView> = pp.params.iter().filter(with).filter(|p| p.objects.iter().any(|o| o == focus)).collect();
        if !v.is_empty() {
            return v;
        }
    }
    let declared: Vec<&ParamView> = pp.params.iter().filter(with).filter(|p| p.declared).collect();
    if !declared.is_empty() {
        return declared;
    }
    pp.params.iter().filter(with).filter(|p| p.objects.first() == Some(&pp.object)).collect()
}

/// The stage applies visibility when it draws. Input can see a new plate mode before that draw.
pub(super) fn design_overlay_active(visible: bool, state: &AppState) -> bool {
    // Look up the current workspace's editors only when the stored plate mode could apply.
    visible && (state.ui.plate_mode != PlateMode::Mechanics || !state.ui.in_mode(PlateMode::Mechanics))
}

impl FabShapeHandles {
    pub(crate) fn cancel_preview(&self, state: &mut AppState) {
        if self.drag.is_some() {
            state.params.dragging = None;
        }
        if let Some(Target::HandleGrip { key, .. } | Target::Count { key, .. }) = &self.hover {
            if state.params.hover.as_ref() == Some(key) {
                state.params.hover = None;
            }
        }
        if state.picks.menu.as_ref().is_some_and(|menu| menu.pane == self.pane) {
            state.picks.menu = None;
        }
    }

    fn projector(&self, cx: &Cx, state: &AppState) -> ViewProjector {
        ViewProjector::new(*state.view.camera(self.pane), self.area.rect(cx))
    }

    /// The selected part's handles show in the Select tool (the default) and in Edit shape; the
    /// Move, Turn, Scale and Paint tools have their own grips.
    fn wanted(state: &AppState) -> Option<usize> {
        if crate::ui::test_prints::picked(state).is_some() { return None; }
        let blocked = if state.steps.marker.is_some() {
            state.params.command.is_none() || state.pick_tool_block_reason().is_some()
        } else { state.slice_blocks_edits() };
        if blocked || !matches!(state.ui.gizmo, GizmoMode::Off | GizmoMode::Shape) || state.tool != Tool::Select {
            return None;
        }
        // Hide primitive parameter resize arrows in sub-element pick modes unless an interactive
        // pick command (e.g. Round / Pull) needs its grip.
        if super::picks::active(state) && state.params.command.is_none() {
            return None;
        }
        active_part(state).or_else(|| {
            let obj = &state.params.command.as_ref()?.object;
            state.plate.parts.iter().position(|p| p.object == *obj)
        })
    }

    fn pointer(&self, cx: &Cx, state: &AppState, screen: DVec2) -> DragPointer {
        let ray = self.projector(cx, state).ray(screen);
        let o = ray.origin;
        let d = ray.dir;
        DragPointer::ray([o.x as f64 * 1000.0, o.y as f64 * 1000.0, o.z as f64 * 1000.0], [d.x as f64, d.y as f64, d.z as f64])
    }

    /// Towards the eye, in plate mm.
    fn view_dir(state: &AppState, pane: PaneId) -> V3 {
        let cam = *state.view.camera(pane);
        let f = cam.forward();
        [-f.x as f64, -f.y as f64, -f.z as f64]
    }

    fn target_at(&self, p: DVec2) -> Option<Target> {
        self.shapes.iter().filter(|s| (s.at - p).length() < GRAB).min_by(|a, b| (a.at - p).length().total_cmp(&(b.at - p).length())).map(|s| s.target.clone())
    }

    fn line(&mut self, cx: &mut Cx2d, a: DVec2, b: DVec2, width: f64, color: [f32; 4]) {
        self.draw_prim.set_segment(cx, a, b, width, vec4(color[0], color[1], color[2], color[3]));
    }

    fn dot(&mut self, cx: &mut Cx2d, c: DVec2, r: f64, color: [f32; 4], square: bool) {
        self.draw_prim.kind = (if square { HandlePrim::RoundedSquare } else { HandlePrim::Disc }) as u32 as f32;
        self.draw_prim.color = vec4(color[0], color[1], color[2], color[3]);
        self.draw_prim.draw_abs(cx, Rect { pos: c - dvec2(r, r), size: dvec2(r * 2.0, r * 2.0) });
    }

    fn polyline(&mut self, cx: &mut Cx2d, pts: &[DVec2], width: f64, color: [f32; 4]) {
        for w in pts.windows(2) {
            self.line(cx, w[0], w[1], width, color);
        }
    }

    /// A value label with its lower left corner at the given anchor.
    fn label(&mut self, cx: &mut Cx2d, at: DVec2, text: &str) {
        let tw = self.draw_text.prepare_single_line_run(cx, text).map(|r| r.width_in_lpxs as f64).unwrap_or(60.0);
        self.draw_tag.color = vec4(LABEL_BG[0], LABEL_BG[1], LABEL_BG[2], LABEL_BG[3]);
        self.draw_tag.kind = HandlePrim::RoundedSquare as u32 as f32;
        // while a drag runs, by its pointer; else by the handle; inside the view either way
        let (size, view) = (dvec2(tw + 14.0, 22.0), self.area.rect(cx));
        let r = match &self.drag {
            Some(d) => readout_rect(d.pointer, size, view),
            None => inside(Rect { pos: at + dvec2(14.0, -28.0), size }, view),
        };
        self.draw_tag.draw_abs(cx, r);
        self.draw_text.draw_abs(cx, r.pos + dvec2(7.0, 5.0), text);
    }

    /// A hover tooltip with title, concise action hint, and domain-coded accent bar.
    fn tooltip(&mut self, cx: &mut Cx2d, at: DVec2, title: &str, hint: &str, accent: Color) {
        if hint.is_empty() {
            self.label(cx, at, title);
            return;
        }
        let tw = self.draw_text.prepare_single_line_run(cx, title).map(|r| r.width_in_lpxs as f64).unwrap_or(title.chars().count() as f64 * 7.0);
        let hw = self.draw_hint.prepare_single_line_run(cx, hint).map(|r| r.width_in_lpxs as f64).unwrap_or(hint.chars().count() as f64 * 6.0);
        let view = self.area.rect(cx);
        let size = dvec2(tw.max(hw) + 22.0, 38.0);
        let r = inside(Rect { pos: at + dvec2(14.0, -44.0), size }, view);
        self.draw_tag.color = vec4(LABEL_BG[0], LABEL_BG[1], LABEL_BG[2], 0.94);
        self.draw_tag.kind = HandlePrim::RoundedSquare as u32 as f32;
        self.draw_tag.draw_abs(cx, r);
        self.draw_tag.set_segment(cx, r.pos + dvec2(5.0, 6.0), r.pos + dvec2(5.0, size.y - 6.0), 2.5, vec4(accent[0], accent[1], accent[2], 1.0));
        self.draw_text.draw_abs(cx, r.pos + dvec2(12.0, 5.0), title);
        self.draw_hint.draw_abs(cx, r.pos + dvec2(12.0, 21.0), hint);
    }

    /// The 12 edges of a box on the plate.
    fn draw_box(&mut self, cx: &mut Cx2d, proj: &ViewProjector, b: &ObjectBox) {
        let c = |i: usize| -> V3 { [if i & 1 == 0 { b.min[0] } else { b.max[0] }, if i & 2 == 0 { b.min[1] } else { b.max[1] }, if i & 4 == 0 { b.min[2] } else { b.max[2] }] };
        for (i, j) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
            if let (Some(a), Some(e)) = (proj.project(mm(c(i))), proj.project(mm(c(j)))) {
                self.line(cx, a, e, 0.75, COL_BOX);
            }
        }
    }

    /// A cage's wireframe, faint under its point handles: a point being dragged (or set and not
    /// yet built) is where its handle is drawn.
    fn draw_wire(&mut self, cx: &mut Cx2d, proj: &ViewProjector, state: &AppState, pp: &PartParamsView, w: &Wire) {
        let mut points = w.points.clone();
        let moved = state.params.dragging.iter().map(|(k, _)| k).chain(state.params.pending.iter().map(|(k, _)| k));
        for key in moved {
            let (Some(k), Some(p)) = (w.keys.iter().position(|x| x.as_ref() == Some(key)), pp.param(key)) else { continue };
            if let Some(ParamHandle::Point { at, .. }) = p.handle.as_ref().map(|h| h.at_value(&p.value, &state.params.shown_value(p))) {
                points[k] = at;
            }
        }
        let at: Vec<Option<DVec2>> = points.iter().map(|q| proj.project(mm(*q))).collect();
        for [a, b] in &w.edges {
            if let (Some(Some(a)), Some(Some(b))) = (at.get(*a as usize), at.get(*b as usize)) {
                self.line(cx, *a, *b, 1.0, COL_WIRE);
            }
        }
    }

    fn hot(&self, key: &str) -> bool {
        let hit = |t: &Target| match t {
            Target::HandleGrip { key: k, .. } | Target::Count { key: k, .. } => k == key,
        };
        self.hover.as_ref().is_some_and(hit) || self.drag.as_ref().is_some_and(|d| d.key == key)
    }

    /// Draw one parameter's handle and register its grips.
    /// `shown`: the value it is drawn at (a drag or a typed value moves it before the rebuild).
    fn draw_param(&mut self, cx: &mut Cx2d, proj: &ViewProjector, view: V3, p: &ParamView, shown: &ParamValue, lit: bool) {
        let Some(built) = &p.handle else { return };
        let moved = built.at_value(&p.value, shown);
        let h = &moved;
        let base = param_base_color(p, h, shown);
        let visual = if self.drag.as_ref().is_some_and(|d| d.key == p.key) { HandleState::Active } else if lit || self.hot(&p.key) { HandleState::Hover } else { HandleState::Idle };
        let col = visual.color(base);
        let ppm = |q: V3| proj.points_per_meter_at(mm(q)) / 1000.0; // points per mm
        match h {
            ParamHandle::Linear { from, to, .. } => {
                let (Some(a), Some(b)) = (proj.project(mm(*from)), proj.project(mm(*to))) else { return };
                self.line(cx, a, b, 1.0, [col[0], col[1], col[2], 0.45]);
                // The arrow head past the tip, ~16 points long whatever the zoom.
                // Take the positive axis from the built handle so dragging rapidly below half height
                // before a preview rebuild arrives never flips the arrowhead upside down.
                let mut d = if let ParamHandle::Linear { from: bf, to: bt, .. } = built {
                    let bd = sub(*bt, *bf);
                    if length(bd) > 1e-6 { unit(bd) } else { [0.0, 0.0, 1.0] }
                } else {
                    let delta = sub(*to, *from);
                    if length(delta) > 1e-6 { unit(delta) } else { [0.0, 0.0, 1.0] }
                };
                let edge_zero = is_bidirectional_bevel(p)
                    && p.label.starts_with("Edge")
                    && matches!(shown, ParamValue::Num(v) if v.abs() < 1e-6);
                if is_bidirectional_bevel(p) && matches!(shown, ParamValue::Num(v) if *v < 0.0) {
                    d = [-d[0], -d[1], -d[2]];
                }
                let k = 16.0 / ppm(*to).max(1e-6);
                if let Some(tip) = proj.project(mm(add(*to, mul(d, k)))) {
                    let u = (tip - b) / (tip - b).length().max(1e-6);
                    let n = dvec2(-u.y, u.x);
                    self.line(cx, b, tip, 2.5, col);
                    self.line(cx, tip, tip - u * 7.0 + n * 4.5, 2.5, col);
                    self.line(cx, tip, tip - u * 7.0 - n * 4.5, 2.5, col);
                }
                if edge_zero {
                    let opp = [-d[0], -d[1], -d[2]];
                    let opp_col = [0.76, 0.50, 1.0, 0.9];
                    if let Some(tip) = proj.project(mm(add(*to, mul(opp, k)))) {
                        let u = (tip - b) / (tip - b).length().max(1e-6);
                        let n = dvec2(-u.y, u.x);
                        self.line(cx, b, tip, 2.2, opp_col);
                        self.line(cx, tip, tip - u * 7.0 + n * 4.5, 2.2, opp_col);
                        self.line(cx, tip, tip - u * 7.0 - n * 4.5, 2.2, opp_col);
                    }
                }
                self.dot(cx, b, 5.5, col, is_bidirectional_bevel(p));
                self.shapes.push(Shape { target: Target::HandleGrip { key: p.key.clone(), grip: HandleGrip::default() }, at: b });
            }
            ParamHandle::Radius { center, axis, radius, .. } => {
                let x = perp(*axis);
                let y = cross(unit(*axis), x);
                let pts: Vec<DVec2> = (0..=64)
                    .filter_map(|i| {
                        let a = i as f64 / 64.0 * std::f64::consts::TAU;
                        proj.project(mm(add(*center, add(mul(x, radius * a.cos()), mul(y, radius * a.sin())))))
                    })
                    .collect();
                self.polyline(cx, &pts, 2.0, [col[0], col[1], col[2], 0.85]);
                let g = grip_point(h, HandleGrip::default(), view);
                if let Some(s) = proj.project(mm(g)) {
                    self.dot(cx, s, 5.5, col, false);
                    self.shapes.push(Shape { target: Target::HandleGrip { key: p.key.clone(), grip: HandleGrip::default() }, at: s });
                }
            }
            ParamHandle::Angle { center, axis, from, radius, angle, .. } => {
                let r = if *radius > 0.0 { *radius } else { 40.0 / ppm(*center).max(1e-6) };
                let steps = 32;
                let pts: Vec<DVec2> = (0..=steps)
                    .filter_map(|i| {
                        let a = angle.to_radians() * i as f64 / steps as f64;
                        proj.project(mm(add(*center, mul(rotate(unit(*from), *axis, a), r))))
                    })
                    .collect();
                if let Some(c) = proj.project(mm(*center)) {
                    if let Some(first) = pts.first() {
                        self.line(cx, c, *first, 1.0, [col[0], col[1], col[2], 0.5]);
                    }
                    if let Some(last) = pts.last().copied() {
                        self.line(cx, c, last, 1.0, [col[0], col[1], col[2], 0.5]);
                        self.polyline(cx, &pts, 2.0, col);
                        self.dot(cx, last, 5.5, col, false);
                        self.shapes.push(Shape { target: Target::HandleGrip { key: p.key.clone(), grip: HandleGrip::default() }, at: last });
                    }
                }
            }
            ParamHandle::Point { at, .. } => {
                if let Some(s) = proj.project(mm(*at)) {
                    self.dot(cx, s, 5.0, col, true);
                    self.shapes.push(Shape { target: Target::HandleGrip { key: p.key.clone(), grip: HandleGrip::default() }, at: s });
                }
            }
            ParamHandle::Profile { origin, u, v, points } => {
                let pts: Vec<Option<DVec2>> = points.iter().map(|q| proj.project(mm(profile_point(*origin, *u, *v, *q)))).collect();
                let closed: Vec<DVec2> = pts.iter().chain(pts.first()).flatten().copied().collect();
                self.polyline(cx, &closed, 1.5, [col[0], col[1], col[2], 0.7]);
                for (i, s) in pts.iter().enumerate() {
                    if let Some(s) = s {
                        let g = HandleGrip { point: i };
                        let hot = self.drag.as_ref().is_some_and(|d| d.key == p.key && d.grip == g)
                            || self.hover == Some(Target::HandleGrip { key: p.key.clone(), grip: g });
                        self.dot(cx, *s, if hot { 5.5 } else { 4.0 }, if hot { COL_HOT } else { base }, true);
                        self.shapes.push(Shape { target: Target::HandleGrip { key: p.key.clone(), grip: g }, at: *s });
                    }
                }
            }
            ParamHandle::Count { at, axis } => {
                let Some(c) = proj.project(mm(*at)) else { return };
                let k = 18.0 / ppm(*at).max(1e-6);
                let along = proj.project(mm(add(*at, mul(*axis, k)))).map(|t| t - c).filter(|d| d.length() > 4.0).unwrap_or(dvec2(18.0, 0.0));
                let u = along / along.length().max(1e-6) * 16.0;
                for (sign, text) in [(1.0, "+"), (-1.0, "−")] {
                    let s = c + u * sign;
                    let target = Target::Count { key: p.key.clone(), delta: sign };
                    let hot = self.hover.as_ref() == Some(&target);
                    self.dot(cx, s, 8.5, if hot { COL_HOT } else { COUNT_BG }, false);
                    let tw = self.draw_text.prepare_single_line_run(cx, text).map(|r| r.width_in_lpxs as f64).unwrap_or(6.0);
                    self.draw_text.color = if hot { vec4(COUNT_INK_HOT[0], COUNT_INK_HOT[1], COUNT_INK_HOT[2], COUNT_INK_HOT[3]) } else { vec4(col[0], col[1], col[2], 1.0) };
                    self.draw_text.draw_abs(cx, s - dvec2(tw * 0.5, 8.0), text);
                    self.draw_text.color = vec4(1.0, 1.0, 1.0, 1.0);
                    self.shapes.push(Shape { target, at: s });
                }
            }
        }
    }

    fn draw_ghost(&mut self, cx: &mut Cx2d, proj: &ViewProjector, view: V3, g: &GhostView, fade: f32) {
        for body in &g.bodies {
            let base = if body.subtract { [0.95, 0.30, 0.25] } else { [0.30, 0.55, 1.0] };
            self.draw_body(cx, proj, view, body, Look { rgb: base, film: 0.16 * fade, outline: 0.9 * fade, width: 1.5 });
        }
    }

    /// A body as a film of its faces towards the eye and its outline.
    fn draw_body(&mut self, cx: &mut Cx2d, proj: &ViewProjector, view: V3, body: &GhostBody, look: Look) {
        let Look { rgb, film, outline, width } = look;
        const MAX_TRIS: usize = 6000;
        let pts: Vec<Option<DVec2>> = body.positions.iter().map(|q| proj.project(mm(*q))).collect();
        for t in body.triangles.iter().take(MAX_TRIS) {
            let [a, b, c] = t.map(|i| body.positions[i as usize]);
            let n = cross(sub(b, a), sub(c, a));
            // faces turned towards the eye only: the fill reads as one even film
            if dot(n, view) <= 0.0 {
                continue;
            }
            if let (Some(pa), Some(pb), Some(pc)) = (pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]) {
                self.draw_prim.set_triangle(cx, [pa, pb, pc], vec4(rgb[0], rgb[1], rgb[2], film));
            }
        }
        for e in &body.edges {
            if let (Some(a), Some(b)) = (pts[e[0] as usize], pts[e[1] as usize]) {
                self.line(cx, a, b, width, [rgb[0], rgb[1], rgb[2], outline]);
            }
        }
    }

    /// The areas the scripts mark, in Design: where the trees keep out (amber), in the Sliced
    /// view where its trees stand, the one picked stronger; and the print settings box picked in
    /// the Overrides or the Parts list (cyan), in every mode, none other: as its size and place
    /// rows stand this frame. Not in the Sliced view while its slice is a job's or the printer's.
    fn draw_areas(&mut self, cx: &mut Cx2d, proj: &ViewProjector, state: &AppState) {
        let slice = state.render_mode() == RenderMode::Slice;
        if !state.ui.in_mode(PlateMode::Design) || (slice && state.slice_blocks_edits()) {
            return;
        }
        // The area being drawn: its outline at its foot and its top, and its sides (a sphere's
        // equator alone).
        if let Some((d, area)) = crate::tools::areas::draft().and_then(|d| Some((d, d.area()?))) {
            let ring: Vec<[f64; 2]> = match area {
                BedArea::Rect { min, max } => vec![min, [max[0], min[1]], max, [min[0], max[1]]],
                BedArea::Disc { centre, radius } => (0..48).map(|k| {
                    let a = k as f64 / 48.0 * std::f64::consts::TAU;
                    [centre[0] + radius * a.cos(), centre[1] + radius * a.sin()]
                }).collect(),
            };
            let (rgb, lo, hi) = match d.tool {
                Tool::SettingsHere => {
                    let (lo, hi) = settings_span(area, d.z);
                    let mid = 0.5 * (lo + hi);
                    (SETTINGS_RGB, if d.disc { mid } else { lo }, if d.disc { mid } else { hi })
                }
                _ => (NO_TREES_RGB, 0.0, NO_TREES_HEIGHT),
            };
            let at = |p: [f64; 2], z: f64| proj.project(mm([p[0], p[1], z]));
            let colour = [rgb[0], rgb[1], rgb[2], 1.0];
            let sides = if ring.len() == 4 { 1 } else { 12 };
            for (k, &p) in ring.iter().enumerate() {
                let q = ring[(k + 1) % ring.len()];
                for z in [lo, hi] {
                    if let (Some(a), Some(b)) = (at(p, z), at(q, z)) {
                        self.line(cx, a, b, 2.0, colour);
                    }
                }
                if k % sides == 0 && hi > lo {
                    if let (Some(a), Some(b)) = (at(p, lo), at(p, hi)) {
                        self.line(cx, a, b, 1.5, colour);
                    }
                }
            }
        }
        let picked = state.source.selected.as_ref().map(|id| format!("{}/{id}", state.source.instance));
        let view = Self::view_dir(state, self.pane);
        // the Strength list's picked place, in whichever way the plate's drawn
        if let Some(body) = state.ui.strength.highlight() {
            self.draw_body(cx, proj, view, &body, Look { rgb: WEAK_SPOT_RGB, film: 0.24, outline: 1.0, width: 2.0 });
        }
        for area in state.params.areas.clone().iter() {
            let on = picked.as_deref() == Some(area.object.as_str());
            let settings = area.kind == AreaKind::Settings;
            if if settings { !on } else { !slice } {
                continue;
            }
            let rgb = if settings { SETTINGS_RGB } else { NO_TREES_RGB };
            let bodies = if settings { area.shown_bodies(&state.params) } else { area.bodies.clone() };
            for body in &bodies {
                let (film, outline, width) = if on { (0.24, 1.0, 2.0) } else { (0.12, 0.75, 1.2) };
                self.draw_body(cx, proj, view, body, Look { rgb, film, outline, width });
            }
            if settings {
                let all = || bodies.iter().flat_map(|b| b.positions.iter());
                let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
                for p in all() {
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                let screen: Vec<DVec2> = all().filter_map(|p| proj.project(mm(*p))).collect();
                if !screen.is_empty() && hi[0] >= lo[0] {
                    let (a, b) = screen.iter().fold((screen[0], screen[0]), |(a, b), p| (dvec2(a.x.min(p.x), a.y.min(p.y)), dvec2(b.x.max(p.x), b.y.max(p.y))));
                    let size = format!("{:.1} x {:.1} x {:.1} mm at {:.1}, {:.1}, {:.1}", hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2], 0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1]), 0.5 * (lo[2] + hi[2]));
                    self.drawn_box = Some((area.object.clone(), size, Rect { pos: a, size: b - a }));
                }
            }
        }
    }

    fn commit(cx: &mut Cx, object: &str, key: &str, value: ParamValue) {
        cx.action(ParamAction::Commit { object: object.to_string(), key: key.to_string(), value });
    }

    fn step_count(cx: &mut Cx, pp: &PartParamsView, p: &ParamView, delta: f64) -> bool {
        let ParamValue::Num(v) = p.value else { return false };
        if !matches!(p.handle, Some(ParamHandle::Count { .. })) { return false; }
        let next = clamp_value(p, v + delta);
        if next != v { Self::commit(cx, &pp.object, &p.key, ParamValue::Num(next)); }
        true
    }

    /// The pick of a part's feature under a click: the smallest box the ray passes through.
    fn pick_feature(&self, cx: &Cx, state: &AppState, screen: DVec2, pp: &PartParamsView) -> Option<String> {
        let ptr = self.pointer(cx, state, screen);
        // A part drawn by its field: the feature whose surface the ray hits
        // (its Id node), exact.
        if let Some(sdf) = state.plate.parts.iter().find(|p| p.object == pp.object).and_then(|p| p.sdf.as_ref()) {
            let step = state.sdf.as_ref().map_or(1.0, |l| l.borrow().kernel_scale(&pp.object));
            if let Some(crate::viewport::sdf::PlateHit { id: Some(id), .. }) = crate::viewport::sdf::pick_plate(sdf, ptr.origin, ptr.dir, step) {
                if let Some(b) = pp.boxes.iter().find(|b| fab_sdf_engine::makepad_csg_sdf::part_id(&b.object) == id) {
                    return Some(b.object.clone());
                }
            }
        }
        let mut best: Option<(f64, &ObjectBox)> = None;
        for b in &pp.boxes {
            if ray_box(&ptr, b).is_some() {
                let vol = (0..3).map(|k| (b.max[k] - b.min[k]).max(0.1)).product::<f64>();
                if best.is_none_or(|(v, _)| vol < v) {
                    best = Some((vol, b));
                }
            }
        }
        best.map(|(_, b)| b.object.clone())
    }
}

fn ray_box(ptr: &DragPointer, b: &ObjectBox) -> Option<f64> {
    let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
    for k in 0..3 {
        if ptr.dir[k].abs() < 1e-12 {
            if ptr.origin[k] < b.min[k] || ptr.origin[k] > b.max[k] {
                return None;
            }
            continue;
        }
        let a = (b.min[k] - ptr.origin[k]) / ptr.dir[k];
        let c = (b.max[k] - ptr.origin[k]) / ptr.dir[k];
        t0 = t0.max(a.min(c));
        t1 = t1.min(a.max(c));
    }
    (t0 <= t1).then_some(t0)
}

impl FabShapeHandles {
    /// A pick's ray at window point `pos`, with the view's plate mm per pixel.
    fn pick_ray(&self, cx: &Cx, state: &AppState, pos: DVec2) -> (V3, V3, [f64; 2]) {
        let ptr = self.pointer(cx, state, pos);
        (ptr.origin, ptr.dir, super::picks::pixel(state.view.camera(self.pane), self.area.rect(cx)))
    }

    fn cancel_menu_hold(&mut self, cx: &mut Cx) {
        if self.menu_down.take().is_some() {
            cx.stop_timer(self.menu_hold);
        }
    }

    fn open_menu(&mut self, cx: &mut Cx, state: &mut AppState) {
        let Some((at, pointer)) = self.menu_down.take() else { return };
        let Some(&view) = state.ui.plate_keys.get(self.pane.0 as usize) else { return };
        if state.picks.other.is_some() || !cx.fingers.is_area_captured(view) { return; }
        self.open_menu_at(cx, state, view, at, pointer);
    }

    pub(super) fn open_menu_at(&mut self, cx: &mut Cx, state: &mut AppState, view: Area, at: DVec2, pointer: DVec2) {
        let mut items = picks::menu_items(&state.picks.list, state.picks.repeat.as_ref());
        if let Some(why) = state.pick_tool_block_reason() {
            for item in items.iter_mut().filter(|item| picks::modelling_command(item.command)) {
                item.disabled = true;
                item.words = why.clone();
            }
        }
        if items.is_empty() { return; }
        let Some(lock) = cx.acquire_sweep_lock(view) else { return };
        let mut menu = picks::MarkingMenu::open(self.pane, view.rect(cx), at, items);
        menu.pointer = pointer;
        self.menu_opening = self.menu_opening.wrapping_add(1);
        self.menu_repeat = state.picks.repeat.as_ref().map(|r| (r.command.clone(), r.value));
        self.menu_lock = Some(lock);
        state.picks.menu = Some(menu);
        self.press = None;
        self.held = None;
        cx.stop_timer(self.hold);
        cx.action(picks::PickAction::Hover(None));
        // the view drops what a click would take while the ring is up
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(viewport)]);
    }

    fn close_menu(&mut self, cx: &mut Cx, state: &mut AppState) {
        self.menu_lock = None;
        state.picks.menu = None;
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(viewport)]);
    }

    pub(super) fn opening(&self) -> Option<u64> {
        self.menu_lock.as_ref().filter(|lock| lock.is_active()).map(|_| self.menu_opening)
    }

    /// The opening's Repeat binding, keyed above all fixed slot keys.
    pub(super) fn repeat_part_key(&self) -> Option<u64> {
        self.menu_repeat.as_ref().map(|(command, value)| (1 << 63) | LiveId::from_str_num(command, value.to_bits()).0)
    }

    /// Whether Repeat Last still runs the exact command and value the open ring's label showed.
    pub(super) fn repeat_unchanged(&self, state: &AppState) -> bool {
        self.menu_repeat.as_ref().zip(state.picks.repeat.as_ref())
            .is_some_and(|((command, value), live)| command == &live.command && value.to_bits() == live.value.to_bits())
    }

    /// Activate one slot. The calling gesture owns disabled feedback and dismissal.
    pub(super) fn activate_menu_slot(&mut self, cx: &mut Cx, state: &mut AppState, slot: u8) -> a11y_tree::ActionResult {
        use a11y_tree::ActionResult;
        if !design_overlay_active(self.visible, state) { return ActionResult::Unhandled; }
        let Some(item) = state.picks.menu.as_ref().filter(|m| m.pane == self.pane)
            .and_then(|m| m.items.iter().find(|item| item.slot == slot)) else { return ActionResult::Unsupported };
        if item.disabled { return ActionResult::Disabled; }
        cx.action(ShellAction::Command(item.command.into()));
        self.close_menu(cx, state);
        ActionResult::Handled
    }

    /// The stage forwards the viewport's pointer even when the navigator consumed it.
    fn menu_input(&mut self, cx: &mut Cx, input: &ViewportInput, state: &mut AppState) -> bool {
        if let Some(menu) = &mut state.picks.menu {
            if menu.pane != self.pane { return true; }
            menu.fit(input.rect);
            let pos = match input.kind {
                ViewportInputKind::PointerDown { pos, .. } | ViewportInputKind::PointerMove { pos, .. }
                | ViewportInputKind::PointerUp { pos, .. } => pos,
                ViewportInputKind::HoverOut => {
                    // A captured, cancelled or off-view release is forwarded as HoverOut.
                    if menu.stroke || menu.press {
                        self.close_menu(cx, state);
                    } else if menu.hot.take().is_some() {
                        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                    }
                    return true;
                }
                _ => return true,
            };
            let mut changed = pos != menu.pointer;
            if changed || !matches!(input.kind, ViewportInputKind::PointerUp { .. }) {
                let hot = picks::menu_hot(menu, &menu.layout, pos);
                changed |= hot != menu.hot;
                menu.pointer = pos;
                menu.hot = hot;
            }
            match input.kind {
                ViewportInputKind::PointerDown { .. } if !menu.stroke => menu.press = true,
                ViewportInputKind::PointerUp { .. } if menu.stroke || menu.press => {
                    if menu.stroke && menu.hot.is_none() {
                        menu.stroke = false;
                        changed = true;
                    } else {
                        if let Some(slot) = menu.hot {
                            if let Some(item) = menu.items.iter().find(|item| item.slot == slot && item.disabled) {
                                super::session::with(|s| s.hint = item.words.clone());
                            }
                            if self.activate_menu_slot(cx, state, slot) == a11y_tree::ActionResult::Handled {
                                return true;
                            }
                        }
                        self.close_menu(cx, state);
                        return true;
                    }
                }
                _ => {}
            }
            if changed { crate::ui::redraw(cx, &[ids!(tool_overlay)]); }
            return true;
        }
        // The ordinary viewport input reflects x for a See through camera. The strip and
        // ring use window points; once open the viewport forwards those directly.
        let window_point = |pos: DVec2| {
            if state.view.pane(self.pane).link.how() == Some(LinkHow::Through) {
                dvec2(2.0 * input.rect.pos.x + input.rect.size.x - pos.x, pos.y)
            } else { pos }
        };
        match input.kind {
            ViewportInputKind::PointerDown { button: PointerButton::Secondary, pos, .. }
                if picks::active(state) && state.picks.other.is_none() && self.drag.is_none() && !state.picks.list.is_empty() => {
                // Every nonempty list offers at least Insert Selector.
                let pos = window_point(pos);
                self.cancel_menu_hold(cx);
                self.menu_down = Some((pos, pos));
                self.menu_hold = cx.start_timeout(MENU_HOLD_SECONDS);
            }
            ViewportInputKind::PointerMove { pos, buttons, .. } => {
                if let Some((at, pointer)) = &mut self.menu_down {
                    let pos = window_point(pos);
                    if buttons & 2 == 0 || pos.distance(at) >= crate::nav::DRAG_THRESHOLD_PT {
                        self.cancel_menu_hold(cx);
                    } else {
                        *pointer = pos;
                    }
                }
            }
            ViewportInputKind::PointerUp { button: PointerButton::Secondary, .. } | ViewportInputKind::HoverOut => self.cancel_menu_hold(cx),
            _ => {}
        }
        false
    }

    /// Emit a sub-element hover query (or clear hover) for resting pointer state `lh` and Alt key
    /// state `alt`. Called both on pointer moves and immediately on Alt key down/up so holding Alt
    /// previews edge loops without needing to move the pointer.
    fn emit_pick_hover(&self, cx: &mut Cx, state: &AppState, lh: LastHover, alt: bool) {
        use super::picks::PickAction;
        let active = super::picks::active(state);
        let seq_ready = super::picks::sequential_ready(state);
        let can_select_model = state.ui.gizmo == GizmoMode::Off
            && state.tool == Tool::Select
            && state.ui.in_mode(PlateMode::Design)
            && !state.ui.lay_flat
            && !state.parts_under_slice();
        if !active && !can_select_model {
            if state.picks.under.is_some() {
                cx.action(PickAction::Hover(None));
            }
            return;
        }
        let part_hit = lh.scene.hit.filter(|h| state.plate.part_of(h.element).is_some());
        let on_sketch = super::array::active()
            || super::sketch::handle_busy()
            || super::sketch::extrude_handle_at(state, lh.rect, self.pane, lh.pos)
            || super::merge::handle_busy()
            || super::merge::handle_at(state, lh.rect, self.pane, lh.pos);
        let eff_filter = if active { state.picks.filter } else { super::picks::PickFilter::ANY };
        let edge_loop = alt && eff_filter.has_edge();
        let near_sub_el = (part_hit.is_none()
            && (active || seq_ready)
            && (eff_filter.has_vertex() || eff_filter.has_edge()))
            .then(|| {
                let proj = ViewProjector::new(*state.view.camera(self.pane), lh.rect);
                if edge_loop {
                    super::picks::edge_near_at(state, self.pane, &proj, lh.pos, 18.0).or_else(|| {
                        eff_filter
                            .has_vertex()
                            .then(|| super::picks::vertex_dot_at(state, self.pane, &proj, lh.pos, 18.0))
                            .flatten()
                    })
                } else {
                    let v_el = eff_filter
                        .has_vertex()
                        .then(|| super::picks::vertex_dot_at(state, self.pane, &proj, lh.pos, 18.0))
                        .flatten();
                    v_el.or_else(|| {
                        let reach = if eff_filter.has_edge() && !eff_filter.has_face() && !eff_filter.has_body() {
                            18.0
                        } else {
                            10.0
                        };
                        eff_filter
                            .has_edge()
                            .then(|| super::picks::edge_near_at(state, self.pane, &proj, lh.pos, reach))
                            .flatten()
                    })
                }
            })
            .flatten();
        let hover_allowed = if active && !state.picks.sequential {
            true
        } else if (active && state.picks.sequential) || seq_ready {
            part_hit.is_some_and(|h| state.scene_state.selection.contains(h.element))
                || near_sub_el.is_some_and(|el| state.scene_state.selection.contains(el))
        } else {
            false
        };
        // While holding Shift or Alt in Edit shape mode to multi-pick edges/faces/loops, keep live
        // sub-element hover active even near an auto-opened bevel arrow grip.
        let handle_hot = self.hover.is_some() && !(active && (lh.shift || edge_loop));
        let ray = (hover_allowed
            && !lh.gizmo_busy
            && !handle_hot
            && !on_sketch
            && state.picks.other.is_none())
            .then(|| self.pick_ray(cx, state, lh.pos));
        if ray.is_some() || state.picks.under.is_some() || active {
            let view = (*state.view.camera(self.pane), self.area.rect(cx));
            cx.action(PickAction::Hover(ray.map(|(from, dir, pixel)| super::picks::Hover {
                scene: lh.scene,
                from,
                dir,
                pixel,
                at: lh.pos,
                view,
                edge_loop,
            })));
        }
    }

    /// Sub-element hover and click picking:
    /// - In explicit Edit shape mode (`GizmoMode::Shape`, `!sequential`), hovering previews and
    ///   clicking picks sub-elements on any model (Shift adds/toggles, Alt selects edge loops,
    ///   double-click picks body, press-and-hold opens Select Other).
    /// - In Design Select mode (`GizmoMode::Off`), first click selects the model (triggering live
    ///   sub-element hover preview on it) and second click on the already-selected model enters
    ///   sequential sub-element mode and selects the hovered face, edge (or loop with Alt), or vertex.
    /// - In sequential sub-element mode, clicking an unselected model switches back to whole-model
    ///   selection on that model, and clicking empty space clears back to `GizmoMode::Off`.
    fn pick_input(&mut self, cx: &mut Cx, input: &ViewportInput, state: &AppState, gizmo_busy: bool) {
        use super::picks::PickAction;
        use crate::ui::stage::StageAction;
        let active = super::picks::active(state);
        let seq_ready = super::picks::sequential_ready(state);
        let can_select_model = state.ui.gizmo == GizmoMode::Off
            && state.tool == Tool::Select
            && state.ui.in_mode(PlateMode::Design)
            && !state.ui.lay_flat
            && !state.parts_under_slice();
        if !active && !can_select_model {
            self.last_hover = None;
            if state.picks.under.is_some() {
                cx.action(PickAction::Hover(None));
            }
            return;
        }
        let scene = super::picks::SceneHit { revision: state.scene_revision, hit: input.hit };
        let part_hit = input.hit.filter(|h| state.plate.part_of(h.element).is_some());
        match input.kind {
            ViewportInputKind::PointerMove { pos, buttons: 0, mods, .. } => {
                if self.last_pick.is_some_and(|p| (pos - p).length() >= 4.0) {
                    self.last_pick = None;
                }
                self.alt_down = mods.alt;
                let lh = LastHover { pos, rect: input.rect, scene, gizmo_busy, shift: mods.shift };
                self.last_hover = Some(lh);
                self.emit_pick_hover(cx, state, lh, mods.alt);
            }
            ViewportInputKind::PointerMove { pos, mods, .. } => {
                self.alt_down = mods.alt;
                let slop = if matches!(self.held, Some((_, HeldKind::Active { add: true, .. }, _))) { 8.0 } else { 4.0 };
                if self.held.is_some_and(|(at, _, _)| (pos - at).length() >= slop) {
                    cx.stop_timer(self.hold);
                    self.held = None;
                }
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, tap_count } => {
                self.alt_down = mods.alt;
                let edge_loop = mods.alt && !mods.control && !mods.logo;
                // Select Other open: this press closes it (a row's press is the overlay's); handles and gizmos take their own presses.
                // When Shift- or Alt-clicking in Edit shape mode, never let a nearby bevel arrow grip swallow the pick.
                let on_sketch = super::array::active() || super::sketch::handle_busy() || super::sketch::extrude_handle_at(state, input.rect, self.pane, pos) || super::merge::handle_busy() || super::merge::handle_at(state, input.rect, self.pane, pos);
                let on_handle = self.target_at(pos).is_some() && !self.on_last_pick(state, pos) && !(active && (mods.shift || edge_loop));
                if state.picks.other.is_some() || on_sketch || gizmo_busy || on_handle {
                    self.held = None;
                    return;
                }
                let plain = !mods.shift && !mods.control && !mods.logo && !mods.alt;
                let alt_only = mods.alt && !mods.shift && !mods.control && !mods.logo;
                let shift_only = mods.shift && !mods.control && !mods.logo && !mods.alt;
                let shift_alt = mods.shift && mods.alt && !mods.control && !mods.logo;
                let eff_filter = if active { state.picks.filter } else { super::picks::PickFilter::ANY };
                let eff_edge_loop = edge_loop && eff_filter.has_edge();
                let near_sub_el = (part_hit.is_none()
                    && (active || seq_ready)
                    && (eff_filter.has_vertex() || eff_filter.has_edge()))
                    .then(|| {
                        let proj = ViewProjector::new(*state.view.camera(self.pane), input.rect);
                        if eff_edge_loop {
                            super::picks::edge_near_at(state, self.pane, &proj, pos, 18.0).or_else(|| {
                                eff_filter
                                    .has_vertex()
                                    .then(|| super::picks::vertex_dot_at(state, self.pane, &proj, pos, 18.0))
                                    .flatten()
                            })
                        } else {
                            let v_el = eff_filter
                                .has_vertex()
                                .then(|| super::picks::vertex_dot_at(state, self.pane, &proj, pos, 18.0))
                                .flatten();
                            v_el.or_else(|| {
                                let reach = if eff_filter.has_edge() && !eff_filter.has_face() && !eff_filter.has_body() { 18.0 } else { 10.0 };
                                eff_filter
                                    .has_edge()
                                    .then(|| super::picks::edge_near_at(state, self.pane, &proj, pos, reach))
                                    .flatten()
                            })
                        }
                    })
                    .flatten();
                let hit_el = part_hit.map(|h| h.element).or(near_sub_el);
                if active {
                    if state.picks.sequential && (plain || alt_only) {
                        if hit_el.is_some_and(|el| state.scene_state.selection.contains(el)) {
                            let body = !eff_edge_loop && tap_count >= 2 && self.on_last_pick(state, pos);
                            self.held = Some((pos, HeldKind::Active { add: false, body, edge_loop: eff_edge_loop }, scene));
                            if !eff_edge_loop {
                                self.hold = cx.start_timeout(HOLD_SECONDS);
                            }
                        } else if hit_el.is_some() {
                            self.held = Some((pos, HeldKind::SequentialSwitch, scene));
                        } else {
                            self.held = Some((pos, HeldKind::SequentialClear, scene));
                        }
                    } else {
                        // Never promote a Shift-click or Alt-loop-click (even rapid within the double-click window) to a Body pick.
                        let body = !mods.shift && !eff_edge_loop && tap_count >= 2 && (!state.picks.sequential || self.on_last_pick(state, pos));
                        self.held = Some((pos, HeldKind::Active { add: mods.shift, body, edge_loop: eff_edge_loop }, scene));
                        if !eff_edge_loop {
                            self.hold = cx.start_timeout(HOLD_SECONDS);
                        }
                    }
                } else if plain || shift_only || alt_only || shift_alt {
                    if seq_ready && hit_el.is_some_and(|el| state.scene_state.selection.contains(el)) {
                        self.held = Some((pos, HeldKind::SequentialEnter { edge_loop: eff_edge_loop }, scene));
                    } else if plain && hit_el.is_some() {
                        self.held = Some((pos, HeldKind::FirstSelect, scene));
                    } else {
                        self.held = None;
                    }
                } else {
                    self.held = None;
                }
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods } => {
                self.alt_down = mods.alt;
                cx.stop_timer(self.hold);
                if let Some((at, kind, down)) = self.held.take() {
                    let slop = if matches!(kind, HeldKind::Active { add: true, .. }) { 8.0 } else { 4.0 };
                    if (pos - at).length() < slop && down.revision == scene.revision {
                        match kind {
                            HeldKind::Active { add, body, edge_loop } => {
                                self.last_pick = Some(pos);
                                let (from, dir, pixel) = self.pick_ray(cx, state, pos);
                                cx.action(PickAction::At { scene, from, dir, pixel, add, body, edge_loop });
                            }
                            HeldKind::SequentialEnter { edge_loop } => {
                                self.last_pick = Some(pos);
                                let (from, dir, pixel) = self.pick_ray(cx, state, pos);
                                cx.action(PickAction::SequentialEnter { scene, from, dir, pixel, edge_loop });
                            }
                            HeldKind::SequentialSwitch => {
                                self.last_pick = None;
                                self.last_hover = Some(LastHover { pos, rect: input.rect, scene, gizmo_busy, shift: mods.shift });
                                cx.action(PickAction::Clear);
                                cx.action(StageAction::Gizmo(GizmoMode::Off));
                                let (from, dir, pixel) = self.pick_ray(cx, state, pos);
                                let view = (*state.view.camera(self.pane), self.area.rect(cx));
                                cx.action(PickAction::Hover(Some(super::picks::Hover { scene, from, dir, pixel, at: pos, view, edge_loop: mods.alt })));
                            }
                            HeldKind::SequentialClear => {
                                self.last_pick = None;
                                cx.action(PickAction::Clear);
                                cx.action(StageAction::Gizmo(GizmoMode::Off));
                            }
                            HeldKind::FirstSelect => {
                                self.last_pick = None;
                                self.last_hover = Some(LastHover { pos, rect: input.rect, scene, gizmo_busy, shift: mods.shift });
                                let (from, dir, pixel) = self.pick_ray(cx, state, pos);
                                let view = (*state.view.camera(self.pane), self.area.rect(cx));
                                cx.action(PickAction::Hover(Some(super::picks::Hover { scene, from, dir, pixel, at: pos, view, edge_loop: mods.alt })));
                            }
                        }
                    }
                }
            }
            ViewportInputKind::HoverOut => {
                self.last_hover = None;
                cx.stop_timer(self.hold);
                self.held = None;
                cx.action(PickAction::Hover(None));
            }
            _ => {}
        }
    }

    /// A press where the last click picked, the pointer not moved off since (Edit shape mode).
    fn on_last_pick(&self, state: &AppState, pos: DVec2) -> bool {
        super::picks::active(state) && self.last_pick.is_some_and(|p| (pos - p).length() < 4.0)
    }

    /// Open the value box for `p` (of part `part`): its unit, decimals and limits as the panel's
    /// row has them, and the part's declared parameters as names it reads (`wall * 2`).
    fn open_editor(&mut self, cx: &mut Cx, state: &AppState, p: &ParamView, part: usize) {
        let scale = typed_scale(p);
        self.editor.suffix = match p.unit.as_str() { "" => String::new(), "°" => "°".into(), u => format!(" {u}") };
        // (a ratio's decimals are its fraction's: shown in percent, two fewer)
        self.editor.precision = (precision(p.kind, p.step) as f64 - if p.kind == ParamKind::Ratio { 2.0 } else { 0.0 }).max(0.0);
        // what a typed number is held to: the declared limits (none: any value)
        let [lo, hi] = p.limits;
        (self.editor.min, self.editor.max) = match (lo, hi) {
            (Some(lo), Some(hi)) if hi > lo => (lo * scale, hi * scale),
            _ => (0.0, 0.0),
        };
        let names = state.params.part(part).map(|pp| named_values(pp)).unwrap_or_else(|| Arc::from(Vec::new()));
        self.editor.set_names(cx, names, p.links);
        self.editor.set_formula(cx, p.formula.as_deref());
        self.editor_name = format!("{} handle value", p.label);
        self.editor.set_value(cx, p.value.num().unwrap_or(0.0) * scale);
        self.editor.begin_edit(cx);
    }

    /// A new command at a pick (Round) opens its value box by its handle, once: drag the handle
    /// or type the value. Passive direct-manipulation commands (such as auto-opened Edge bevel)
    /// leave the viewport free for dragging or Shift-picking more edges; double-clicking opens it.
    fn open_command_box(&mut self, cx: &mut Cx, scope: &mut Scope) {
        let Some(state) = scope.data.get::<AppState>() else { return };
        let Some(c) = state.params.command.as_ref().filter(|c| c.rev != self.command_rev && !c.passive) else { return };
        if self.drag.is_some() || self.editing.is_some() { return; }
        let (Some(i), Some(at)) = (Self::wanted(state), self.shapes.iter().find(|s| matches!(&s.target, Target::HandleGrip { key, .. } if *key == c.param.key)).map(|s| s.at)) else { return };
        self.command_rev = c.rev;
        self.editing = Some((c.param.key.clone(), i, c.object.clone(), at));
        let p = c.param.clone();
        self.open_editor(cx, state, &p, i);
        self.draw_prim.redraw(cx);
    }

    pub(crate) fn handle_viewport_input(&mut self, cx: &mut Cx, input: &ViewportInput, state: &mut AppState, gizmo_busy: bool) {
        if !design_overlay_active(self.visible, state) { return; }
        if self.menu_input(cx, input, state) { return; }
        if self.drag.is_some() || self.editing.is_some() { return; }
        // Update shape-handle hover first so `pick_input` suppresses sub-element hover on parameter grips.
        if let ViewportInputKind::PointerMove { pos, buttons: 0, .. } = input.kind {
            let target = Self::wanted(state).and_then(|_| self.target_at(pos));
            if target != self.hover {
                let previous = self.hover.take().map(|t| match t { Target::HandleGrip { key, .. } | Target::Count { key, .. } => key });
                self.hover = target.clone();
                let key = target.map(|t| match t { Target::HandleGrip { key, .. } | Target::Count { key, .. } => key });
                if key.is_some() || state.params.hover == previous { state.params.hover = key; }
                // Parameter hover and drag values appear in the viewport handles and the part panel.
                crate::ui::redraw(cx, &[ids!(viewport), ids!(shape_handles), ids!(tab_part), ids!(xr)]);
            }
        }
        let had_held = self.held.is_some();
        self.pick_input(cx, input, state, gizmo_busy);
        match input.kind {
            ViewportInputKind::PointerMove { buttons: 0, .. } => {
                if self.hover.is_some() || (!gizmo_busy && picks::hover_active(state) && state.picks.under.is_some()) {
                    cx.set_cursor(MouseCursor::Hand);
                }
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
                // Only focus subobject features on viewport clicks when outside sub-element pick mode
                // — never hijack sequential/Edge/Face/Vertex/Any clicks with a subobject ghost.
                let focus_clicks = !had_held && !picks::active(state);
                let on_sketch = super::array::active() || super::sketch::handle_busy() || super::sketch::extrude_handle_at(state, input.rect, self.pane, pos) || super::merge::handle_busy() || super::merge::handle_at(state, input.rect, self.pane, pos);
                self.press = Self::wanted(state).filter(|_| focus_clicks && !gizmo_busy && !on_sketch && self.target_at(pos).is_none()).map(|_| pos);
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, .. } => {
                if self.press.take().is_some_and(|p| (pos - p).length() < 4.0) {
                    if let Some(pp) = Self::wanted(state).and_then(|i| state.params.part(i)) {
                        let focus = self.pick_feature(cx, state, pos, pp).filter(|o| *o != pp.object);
                        if focus != state.params.focus { cx.action(ParamAction::Focus(focus)); }
                    }
                }
            }
            ViewportInputKind::HoverOut => {
                self.press = None;
                if let Some(target) = self.hover.take() {
                    let key = match target { Target::HandleGrip { key, .. } | Target::Count { key, .. } => key };
                    if state.params.hover.as_ref() == Some(&key) { state.params.hover = None; }
                    // Parameter hover and drag values appear in the viewport handles and the part panel.
                    crate::ui::redraw(cx, &[ids!(viewport), ids!(shape_handles), ids!(tab_part), ids!(xr)]);
                }
            }
            _ => {}
        }
    }
}

impl WidgetNode for FabShapeHandles {
    fn widget_uid(&self) -> WidgetUid { self.uid }
    fn walk(&mut self, _cx: &mut Cx) -> Walk { self.walk }
    fn area(&self) -> Area { self.draw_prim.area() }
    fn redraw(&mut self, cx: &mut Cx) { self.area.redraw(cx); }
    fn layer_areas(&self) -> Vec<(&'static str, Area)> {
        vec![("draw_prim", self.draw_prim.area()), ("draw_text", self.draw_text.area()), ("draw_hint", self.draw_hint.area()), ("draw_tag", self.draw_tag.area())]
    }

    fn visible(&self) -> bool { self.visible }

    fn set_visible(&mut self, cx: &mut Cx, visible: bool) {
        if self.visible == visible { return; }
        self.visible = visible;
        self.editor.set_read_only(cx, !visible);
        if !visible {
            if let Some(drag) = self.drag.take().filter(|d| d.moved) {
                cx.action(ParamAction::Cancel { object: drag.object });
            }
            self.editing = None;
            self.hover = None;
            self.press = None;
            self.held = None;
            self.last_pick = None;
            self.last_hover = None;
            self.alt_down = false;
            self.menu_down = None;
            self.menu_lock = None;
            self.menu_repeat = None;
            cx.stop_timer(std::mem::take(&mut self.menu_hold));
            cx.stop_timer(std::mem::take(&mut self.hold));
            if !self.refusal.is_empty() {
                cx.stop_timer(std::mem::take(&mut self.refusal));
                cx.widget_action(self.uid, makepad_widgets_core::tip::TipAction::HoverOut);
            }
            self.next_frame = NextFrame::default();
            self.shapes.clear();
            self.nodes.clear();
            self.drawn_box = None;
            self.status = None;
        }
        self.redraw(cx);
    }
}

impl Widget for FabShapeHandles {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Group;
        makepad_platform::a11y::set_string(&mut node.name, "Shape handles");
        node.set_size = self.nodes.len() as u32;
    }

    fn semantics_parts(&self, cx: &Cx, out: &mut Vec<(u64, Option<u64>, a11y_tree::Node)>) {
        if !self.visible { return; }
        // A double-clicked handle's typed box, as the box itself says it (its value, what it
        // reads or why it refuses). Typing reaches it by key focus, so the node takes no actions.
        if self.editing.is_some() && self.editor.area().is_valid(cx) {
            let mut node = a11y_tree::Node::default();
            self.editor.semantics(cx, &mut node);
            makepad_platform::a11y::set_string(&mut node.name, &self.editor_name);
            node.bounds = makepad_platform::a11y::semantic_rect(self.editor.area().rect(cx));
            node.actions = a11y_tree::Actions::empty();
            out.push((u64::MAX - 2, None, node));
        }
        // the print settings box drawn: its size on the plate as drawn
        if let Some((object, size, rect)) = &self.drawn_box {
            let mut node = a11y_tree::Node { role: a11y_tree::Role::Image, bounds: makepad_platform::a11y::semantic_rect(*rect), ..Default::default() };
            makepad_platform::a11y::set_string(&mut node.name, &format!("Drawn print settings box {object}"));
            makepad_platform::a11y::set_string(&mut node.description, size);
            out.push((u64::MAX - 1, None, node));
        }
        if let Some((text, rect)) = &self.status {
            let mut node = a11y_tree::Node { role: a11y_tree::Role::Status, bounds: makepad_platform::a11y::semantic_rect(*rect), ..Default::default() };
            makepad_platform::a11y::set_string(&mut node.name, text);
            out.push((u64::MAX, None, node));
        }
        for (i, part) in self.nodes.iter().enumerate() {
            let mut node = a11y_tree::Node {
                role: a11y_tree::Role::Slider,
                bounds: makepad_platform::a11y::semantic_rect(part.rect),
                pos_in_set: i as u32 + 1,
                set_size: self.nodes.len() as u32,
                ..Default::default()
            };
            makepad_platform::a11y::set_string(&mut node.name, &part.name);
            makepad_platform::a11y::set_string(&mut node.description, &part.value);
            if part.count.is_some() { node.actions = a11y_tree::Actions::PRESS; }
            out.push((part.key, None, node));
        }
    }

    fn handle_action(&mut self, cx: &mut Cx, request: &a11y_tree::ActionRequest, scope: &mut Scope) -> a11y_tree::ActionResult {
        use a11y_tree::{ActionResult, Actions};
        if !scope.data.get::<AppState>().is_some_and(|state| design_overlay_active(self.visible, state)) {
            return ActionResult::Unhandled;
        }
        if request.node == a11y_tree::NodeId::widget(self.uid.0) || !matches!(request.action, Actions::PRESS | Actions::SELECT | Actions::TOGGLE) {
            return ActionResult::Unhandled;
        }
        if request.action != Actions::PRESS { return ActionResult::Unsupported; }
        if let (Some(key), Some(state)) = (cx.a11y.action_part_key(request.node), scope.data.get::<AppState>()) {
            if key >> 63 == 0 || key >= u64::MAX - 2 { return ActionResult::Unsupported; }
            let count = self.nodes.iter().find(|part| part.key == key).and_then(|part| part.count.as_ref());
            let pp = Self::wanted(state).and_then(|i| state.params.part(i)).filter(|pp| pp.object == self.drawn_object);
            if let (Some((param, delta)), Some(pp)) = (count, pp) {
                if let Some(p) = state.params.param_of(pp, param) {
                    if desktop_shown_params(state, pp).into_iter().any(|shown| std::ptr::eq(shown, p)) && Self::step_count(cx, pp, p, *delta) {
                        return ActionResult::Handled;
                    }
                }
            }
        }
        log!("FabShapeHandles: no current Count for {:?}", request.node);
        ActionResult::Unsupported
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let Some(state) = scope.data.get_mut::<AppState>() else { return };
        if !design_overlay_active(self.visible, state) { return; }
        if self.next_frame.is_event(event).is_some() {
            self.draw_prim.redraw(cx);
        }
        if self.menu_down.is_some() || self.menu_lock.is_some() {
            let cancel = match event {
                // Once open, Escape closes the menu at the viewport before its tool sees the key.
                Event::KeyDown(ke) => self.menu_down.is_some() && ke.key_code == KeyCode::Escape,
                Event::WindowLostFocus(_) | Event::Pause | Event::Background => true,
                Event::MouseUp(e) => !self.area.clipped_rect(cx).contains(e.abs),
                // The stage forwards mouse and touch events but not a standalone capture cancellation.
                Event::FingerCancel(_) => state.ui.plate_keys.get(self.pane.0 as usize)
                    .is_some_and(|&view| matches!(event.hits(cx, view), Hit::FingerUp(e) if e.cancelled)),
                _ => false,
            };
            if cancel || !picks::active(state) || self.menu_lock.as_ref().is_some_and(|lock| !lock.is_active()) {
                self.cancel_menu_hold(cx);
                if state.picks.menu.as_ref().is_some_and(|m| m.pane == self.pane) {
                    self.close_menu(cx, state);
                    return;
                }
            }
            if self.menu_hold.is_event(event).is_some() && state.picks.menu.is_none() {
                self.open_menu(cx, state);
            }
        }
        if state.picks.menu.is_some() { return; }
        self.menu_lock = None;
        self.open_command_box(cx, scope);
        let Some(state) = scope.data.get_mut::<AppState>() else { return };
        // A press held still in the Edit shape mode: Select Other at the pointer, and no click.
        if self.hold.is_event(event).is_some() {
            if let Some((at, HeldKind::Active { add, .. }, scene)) = self.held.take() {
                let (from, dir, pixel) = self.pick_ray(cx, state, at);
                cx.action(super::picks::PickAction::Other { scene, from, dir, pixel, at, add });
            }
        }
        // A press on a grip while typing: the typing ends (what was typed and not entered goes)
        // and the grip drags at once.
        if self.editing.is_some() && matches!(event, Event::MouseDown(e) if e.button.is_primary() && self.target_at(e.abs).is_some()) {
            cx.set_key_focus(Area::Empty);
            self.editing = None;
            self.draw_prim.redraw(cx);
        }
        if self.refusal.is_event(event).is_some() {
            self.refusal = Timer::empty();
            cx.widget_action(self.uid, makepad_widgets_core::tip::TipAction::HoverOut);
        }
        // The typed value of a double-clicked handle.
        if let Some((key, part, object, _)) = self.editing.clone() {
            let uid = self.editor.widget_uid();
            let actions = cx.capture_actions(|cx| self.editor.handle_event(cx, event, scope));
            let ended = actions.filter_widget_actions_cast::<ValueInputAction>(uid)
                .filter_map(|action| match action { ValueInputAction::Ended(v) => Some(v), _ => None }).last();
            if let Some(v) = ended {
                self.editing = None;
                let Some(state) = scope.data.get::<AppState>() else { return };
                // (a box left on the value it opened with commits nothing: a command's opens at a
                // value below its range)
                if let Some(p) = state.params.part(part).and_then(|pp| state.params.param_of(pp, &key)) {
                    let v = v / typed_scale(p);
                    if let Some((value, code)) = typed_formula(p, &actions, uid) {
                        cx.action(ParamAction::Link { object, key, code, value: within_limits(p, value / typed_scale(p)) });
                    } else if p.formula.is_some() || state.params.shown_value(p).num().is_none_or(|was| (was - v).abs() > 1e-9) {
                        Self::commit(cx, &object, &key, ParamValue::Num(within_limits(p, v)));
                    }
                }
                self.draw_prim.redraw(cx);
            } else if !self.editor.is_interacting() {
                self.editing = None;
                // A press elsewhere closed a box that refused its text: nothing commits, and the
                // reason stays where the box was as long as a panel box keeps its own.
                if let Some(reason) = self.editor.refusal() {
                    use makepad_widgets_core::tip::{TipAction, TipRequest};
                    let mut request = TipRequest::plain(reason.to_string(), self.editor.area().rect(cx));
                    request.delay_secs = 0.0;
                    request.intent = makepad_widgets_core::badge::BadgeIntent::Error;
                    cx.widget_action(self.uid, TipAction::HoverInWith(request));
                    cx.stop_timer(self.refusal);
                    self.refusal = cx.start_timeout(makepad_widgets_core::value_input::INVALID_LINGER_SECS);
                }
                self.draw_prim.redraw(cx);
            }
            // A press elsewhere ends typing: the editor commits on its own focus loss.
            return;
        }
        // Pressing or releasing Alt while hovering an edge immediately previews/unpreviews the
        // full edge loop even if the pointer has not moved.
        let next_alt = match event {
            Event::KeyDown(ke) if ke.key_code == KeyCode::Alt => Some(true),
            Event::KeyUp(ke) if ke.key_code == KeyCode::Alt => Some(false),
            Event::WindowLostFocus(_) | Event::Pause | Event::Background => Some(false),
            _ => None,
        };
        if let Some(held) = next_alt {
            if held != self.alt_down {
                self.alt_down = held;
                if self.drag.is_none()
                    && state.picks.menu.is_none()
                    && state.picks.other.is_none()
                {
                    if let Some(lh) = self.last_hover {
                        if lh.scene.revision == state.scene_revision {
                            self.emit_pick_hover(cx, state, lh, held);
                        }
                    }
                }
            }
        }
        let Some(i) = Self::wanted(state).or_else(|| self.drag.as_ref().map(|d| d.part)) else {
            self.hover = None;
            return;
        };
        let Some(pp) = state.params.part(i).cloned() else { return };
        // Only grips capture the pointer; the viewport handles empty-space picks and hover.
        if matches!(event, Event::MouseMove(_)) && self.drag.is_none() { return; }
        // Only a plain left press on a grip is ours: the other buttons and Cmd/Ctrl's dolly are
        // the camera's, over a grip or not.
        if let Event::MouseDown(e) = event {
            if !e.button.is_primary() || e.modifiers.control || e.modifiers.logo || ((e.modifiers.shift || e.modifiers.alt) && picks::active(state)) || self.target_at(e.abs).is_none() || self.on_last_pick(state, e.abs) { return; }
        }
        if let Event::TouchUpdate(e) = event {
            if self.drag.is_none() && !e.touches.iter().any(|t| self.target_at(t.abs).is_some()) { return; }
        }
        match event.hits(cx, self.area) {
            Hit::FingerDown(fe) if fe.device.is_primary_hit() => {
                let Some(target) = self.target_at(fe.abs) else { return };
                match target {
                    Target::Count { key, delta } => {
                        if let Some(p) = state.params.param_of(&pp, &key) {
                            Self::step_count(cx, &pp, p, delta);
                        }
                    }
                    Target::HandleGrip { key, grip } => {
                        let Some(p) = state.params.param_of(&pp, &key).cloned() else { return };
                        let p = &p;
                        if fe.tap_count >= 2 && p.kind.is_numeric() {
                            // Type a value in.
                            let at = self.shapes.iter().find(|s| s.target == Target::HandleGrip { key: key.clone(), grip }).map(|s| s.at).unwrap_or(fe.abs);
                            self.editing = Some((key.clone(), i, pp.object.clone(), at));
                            self.drag = None;
                            state.params.dragging = None;
                            self.open_editor(cx, state, p, i);
                            self.draw_prim.redraw(cx);
                            return;
                        }
                        let Some(built_handle) = &p.handle else { return };
                        let start_value = state.params.shown_value(p);
                        let start_handle = built_handle.at_value(&p.value, &start_value);
                        let raw = drag_value(&start_handle, &start_value, grip, &self.pointer(cx, state, fe.abs), Self::view_dir(state, self.pane));
                        let fine = match &start_value {
                            ParamValue::Num(v) => vec![raw.as_ref().and_then(ParamValue::num).map_or_else(|| Fine::new(*v), |x| Fine::at(x, *v))],
                            ParamValue::Point(c) => c.iter().enumerate().map(|(k, v)| {
                                let x = match &raw { Some(ParamValue::Point(c)) => c.get(k), _ => None };
                                x.map_or_else(|| Fine::new(*v), |x| Fine::at(*x, *v))
                            }).collect(),
                            ParamValue::Profile(pts) => pts.get(grip.point).map(|q| q.iter().enumerate().map(|(k, v)| {
                                let x = match &raw { Some(ParamValue::Profile(pts)) => pts.get(grip.point).map(|q| q[k]), _ => None };
                                x.map_or_else(|| Fine::new(*v), |x| Fine::at(x, *v))
                            }).collect()).unwrap_or_default(),
                            _ => Vec::new(),
                        };
                        self.drag = Some(Drag {
                            key: key.clone(),
                            grip,
                            part: i,
                            object: pp.object.clone(),
                            start_handle,
                            start_value: start_value.clone(),
                            value: start_value.clone(),
                            fine,
                            pointer: fe.abs,
                            moved: false,
                            snapped: false,
                        });
                        state.params.dragging = Some((key, start_value));
                    }
                }
            }
            Hit::FingerMove(fe) => {
                let Some(mut drag) = self.drag.clone() else { return };
                let Some(p) = state.params.param_of(&pp, &drag.key).cloned() else { return };
                let p = &p;
                let ptr = self.pointer(cx, state, fe.abs);
                let view = Self::view_dir(state, self.pane);
                let proj = self.projector(cx, state);
                let tol_mm = 8.0 / (proj.points_per_meter_at(mm(grip_point(&drag.start_handle, drag.grip, view))) / 1000.0).max(1e-6);
                let Some(value) = step_drag(&mut drag, p, &pp.params, &pp.boxes, &ptr, view, tol_mm, fe.modifiers.shift, fe.modifiers.is_primary()) else { return };
                drag.pointer = fe.abs;
                if value != drag.value {
                    drag.moved = true;
                    drag.value = value.clone();
                    state.params.dragging = Some((drag.key.clone(), value.clone()));
                    cx.action(ParamAction::Preview { object: drag.object.clone(), key: drag.key.clone(), value });
                }
                self.drag = Some(drag);
                // Parameter hover and drag values appear in the viewport handles and the part panel.
                crate::ui::redraw(cx, &[ids!(viewport), ids!(shape_handles), ids!(tab_part), ids!(xr)]);
            }
            Hit::FingerUp(fe) => {
                let Some(drag) = self.drag.take() else { return };
                state.params.dragging = None;
                // A moved drag always answers: a preview may be showing. Let go where the model
                // already is, the commit is a cancel (the app knows what is committed).
                if fe.cancelled && drag.moved {
                    cx.action(ParamAction::Cancel { object: drag.object });
                } else if drag.moved {
                    if !drag.key.ends_with("/@round") && !drag.key.ends_with("/merged_seam") {
                        if let Some(p) = state.params.param_of(&pp, &drag.key) {
                            let view = Self::view_dir(state, self.pane);
                            let anchor_mm = grip_point(&drag.start_handle, drag.grip, view);
                            let (unit, integer, precision) = match p.kind {
                                ParamKind::Length | ParamKind::Radius | ParamKind::Diameter | ParamKind::Point | ParamKind::Profile => ("mm", false, 1),
                                ParamKind::Angle => ("°", false, 1),
                                ParamKind::Count | ParamKind::Seed => ("", true, 0),
                                ParamKind::Ratio | ParamKind::Number => ("", false, 2),
                                _ => ("", false, 1),
                            };
                            let (min, max) = match p.kind {
                                ParamKind::Angle => (p.limits[0].unwrap_or(p.min.min(-360.0)), p.limits[1].unwrap_or(p.max.max(360.0))),
                                ParamKind::Count | ParamKind::Seed => (p.limits[0].unwrap_or(p.min.min(1.0)), p.limits[1].unwrap_or(p.max.max(200.0))),
                                _ => (p.limits[0].unwrap_or(p.min.min(-1000.0)), p.limits[1].unwrap_or(p.max.max(1000.0))),
                            };
                            let point_index = matches!(p.kind, ParamKind::Profile).then_some(drag.grip.point);
                            super::post_op::stage_gesture(super::post_op::GestureHint::ParamHandle {
                                object: drag.object.clone(),
                                key: drag.key.clone(),
                                label: p.label.clone(),
                                unit,
                                min,
                                max,
                                integer,
                                precision,
                                point_index,
                                anchor_mm,
                                pane: self.pane,
                            });
                        }
                    }
                    Self::commit(cx, &drag.object, &drag.key, drag.value);
                }
                // Parameter hover and drag values appear in the viewport handles and the part panel.
                crate::ui::redraw(cx, &[ids!(viewport), ids!(shape_handles), ids!(tab_part), ids!(xr)]);
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.shapes.clear();
        self.nodes.clear();
        self.status = None;
        self.drawn_box = None;
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        if !design_overlay_active(self.visible, state) { return DrawStep::done(); }
        let rect = cx.walk_turtle(walk);
        cx.add_rect_area(&mut self.area, rect);
        let proj = ViewProjector::new(*state.view.camera(self.pane), rect);
        // The tool bodies of the parameter being edited or hovered: translucent faces towards the
        // eye and their outline, drawn over the part (they show before the booleans are redone).
        // (A marked area's shows as the view's areas do: picked.)
        let slice = state.render_mode() == RenderMode::Slice;
        let area = state.params.areas.iter().any(|a| (slice || a.kind == AreaKind::Settings) && state.params.ghost.as_ref().is_some_and(|g| g.key == a.object));
        if let Some(g) = state.params.ghost.clone().filter(|_| !area) {
            let fade = g.fade_from.map_or(1.0, |t| 1.0 - ((Cx::time_now() - t) / 0.4).clamp(0.0, 1.0)) as f32;
            if fade > 0.0 {
                self.draw_ghost(cx, &proj, Self::view_dir(state, self.pane), &g, fade);
                if g.fade_from.is_some() {
                    self.next_frame = cx.new_next_frame();
                }
            }
        }
        self.draw_areas(cx, &proj, state);
        // A part being recalculated shows in the view's shader (its surface animates); the build
        // job's words ("Rebuilding the model … fillets 3/7") live on the caption's job strip,
        // after 0.4 s. Nothing is drawn over the model; the words only feed the semantic node.
        let building = state.params.build_jobs.iter().rev().find_map(|id| makepad_widgets_core::jobs::board().get(*id).filter(|j| j.end.is_running()));
        if building.is_some() {
            self.next_frame = cx.new_next_frame();
        }
        let stage = building.as_ref().map(|j| j.stage_words()).filter(|w| !w.is_empty() && !w.starts_with("waiting"));
        let mut shown = false;
        if let Some(r) = state.params.rebuilding.clone() {
            if let Some(part) = state.plate.parts.iter().find(|p| p.object == r.object) {
                let top = [(part.min_mm[0] + part.max_mm[0]) * 0.5, (part.min_mm[1] + part.max_mm[1]) * 0.5, part.max_mm[2]];
                if let Some(at) = proj.project(mm(top)) {
                    let text = match &stage {
                        Some(w) => format!("Rebuilding… {w}"),
                        None => "Rebuilding…".to_string(),
                    };
                    self.status = Some((text, Rect { pos: at, size: dvec2(160.0, 22.0) }));
                    shown = true;
                }
            }
        }
        // The plate's build with no part chip (a file opening, a code edit), as the status
        // strip: only past 0.4 s, so quick work never flashes. A parameter edit has its part:
        // a mesh part says so above, a field part's view is current and says nothing.
        let long = building.as_ref().is_some_and(|j| j.elapsed(makepad_widgets_core::jobs::now()) >= 0.4);
        if let (false, true, false, Some(j)) = (shown, long, state.params.is_editing(), &building) {
            let text = match &stage {
                Some(w) => format!("{}… {w}", j.title),
                None => format!("{}…", j.title),
            };
            let at = rect.pos + dvec2(rect.size.x * 0.5 - 80.0, rect.size.y * 0.5);
            self.status = Some((text, Rect { pos: at, size: dvec2(240.0, 22.0) }));
        }
        let view = Self::view_dir(state, self.pane);
        let active = active_part(state);
        let wanted = Self::wanted(state).or_else(|| self.drag.as_ref().map(|d| d.part));
        let mut profile_topology = 0u64;
        // Feature boxes are only a hint: never over a value being edited (the model and the
        // ghost show the change), nor on what the hovered parameter's ghost already shows.
        let hover = state.params.hover.clone();
        let editing = self.drag.is_some() || self.editing.is_some() || state.source.editing || state.params.is_editing();
        let ghosted = state.params.ghost.as_ref().is_some_and(|g| !g.bodies.is_empty() && hover.as_deref() == Some(g.key.as_str()));
        let hint_boxes = !editing && !ghosted;
        // A panel row under the pointer lights its handle in any mode.
        if let (Some(key), Some(i)) = (hover.as_ref(), active) {
            if let Some(pp) = state.params.part(i).cloned() {
                if let Some(p) = pp.param(key) {
                    if hint_boxes {
                        for o in &p.objects {
                            if let Some(b) = pp.feature_box(o) {
                                self.draw_box(cx, &proj, b);
                            }
                        }
                    }
                    if wanted.is_none() && !is_unified_sketch_param(state, &pp, p) {
                        let p = p.clone();
                        let shown = state.params.shown_value(&p);
                        self.draw_param(cx, &proj, view, &p, &shown, true);
                        self.shapes.clear();
                    }
                }
            }
        }
        if let Some(i) = wanted {
            if let Some(pp) = state.params.part(i).cloned() {
                if let Some(f) = state.params.focus.as_ref().and_then(|f| pp.feature_box(f)).filter(|_| hint_boxes) {
                    self.draw_box(cx, &proj, f);
                }
                for w in pp.wires.iter().filter(|w| state.params.focus.as_ref().is_none_or(|f| *f == w.object)) {
                    self.draw_wire(cx, &proj, state, &pp, w);
                }
                self.drawn_object.clone_from(&pp.object);
                for p in desktop_shown_params(state, &pp) {
                    let lit = hover.as_deref() == Some(p.key.as_str());
                    let first = self.shapes.len();
                    let shown = state.params.shown_value(p);
                    self.draw_param(cx, &proj, view, p, &shown, lit);
                    let parameter = LiveId::from_str(&pp.object).str_append(&p.key);
                    let profile = if let Some(ParamHandle::Profile { points, .. }) = &p.handle {
                        // at_value uses the shown points when a drag or typed value supplies them.
                        let n = if let ParamValue::Profile(pts) = &shown { pts.len() } else { points.len() };
                        profile_topology = profile_topology.wrapping_add(LiveId::from_num(parameter.0, n as u64).0);
                        true
                    } else { false };
                    let axis = box_axis(state, p);
                    let label = axis.as_ref().map_or_else(|| p.label.clone(), |a| a.label.clone());
                    let value = match (&shown, axis.as_ref().map(|a| a.sign)) {
                        (ParamValue::Num(x), Some(sign)) => format_value(p, &ParamValue::Num(sign * x)),
                        _ => format_value(p, &shown),
                    };
                    for s in &self.shapes[first..] {
                        let name = match &s.target {
                            Target::HandleGrip { grip, .. } if p.kind == ParamKind::Profile => format!("{label} point {}", grip.point + 1),
                            Target::HandleGrip { .. } => format!("{label} handle"),
                            Target::Count { delta, .. } => format!("{label} {}", if *delta > 0.0 { "more" } else { "fewer" }),
                        };
                        let (key, count) = match &s.target {
                            Target::Count { key, delta } if matches!(p.value, ParamValue::Num(_)) =>
                                (count_key(&pp.object, key, *delta), Some((key.clone(), *delta))),
                            // LiveId hashes occupy 46 bits. The low tags distinguish ordinary grips,
                            // indexed vertices and the two directions of a descriptive Count.
                            Target::HandleGrip { grip, .. } if profile =>
                                ((LiveId::from_num(parameter.0, grip.point as u64).0 << 2) | 1, None),
                            Target::HandleGrip { .. } => (parameter.0 << 2, None),
                            Target::Count { delta, .. } => ((parameter.0 << 2) | 2 | u64::from(*delta > 0.0), None),
                        };
                        let rect = Rect { pos: s.at - dvec2(GRAB, GRAB), size: dvec2(GRAB * 2.0, GRAB * 2.0) };
                        self.nodes.push(HandleNode { name, value: value.clone(), rect, key, count });
                    }
                }
                // The live value follows the pointer during a drag, or stays by a hovered handle.
                let shown = self.drag.as_ref().map(|d| (d.key.clone(), d.grip, Some(d.value.clone()), d.snapped)).or_else(|| match &self.hover {
                    Some(Target::HandleGrip { key, grip }) => Some((key.clone(), *grip, None, false)),
                    Some(Target::Count { key, .. }) => Some((key.clone(), HandleGrip::default(), None, false)),
                    None => None,
                });
                if let Some((key, grip, value, snapped)) = shown {
                    if let Some(p) = state.params.param_of(&pp, &key) {
                        let v = value.unwrap_or_else(|| state.params.shown_value(p));
                        let at = self.shapes.iter().find(|s| match &s.target {
                            Target::HandleGrip { key: k, grip: g } => *k == key && *g == grip,
                            Target::Count { key: k, .. } => *k == key,
                        });
                        if let Some(at) = at.map(|s| s.at) {
                            let axis = box_axis(state, p);
                            let text = param_title(p, &v, grip, &axis);
                            if snapped {
                                self.dot(cx, at, 9.0, [COL_SNAP[0], COL_SNAP[1], COL_SNAP[2], 0.35], false);
                            }
                            if self.drag.is_some() {
                                self.label(cx, at, &text);
                            } else {
                                let accent = p.handle.as_ref().map_or(COL_LINEAR, |h| param_base_color(p, h, &v));
                                self.tooltip(cx, at, &text, handle_hint(p), accent);
                            }
                        }
                    }
                }
            }
        }
        if self.profile_topology != profile_topology {
            cx.a11y.retire_parts(self.uid.0);
            self.profile_topology = profile_topology;
        }
        // a command at a pick (Round): what its value does, under its handle; its box opens once
        if let Some(c) = &state.params.command {
            if let Some(at) = self.shapes.iter().find(|s| matches!(&s.target, Target::HandleGrip { key, .. } if *key == c.param.key)).map(|s| s.at) {
                // (a drag's value takes the pointer's label; passive Edge bevel stays clean at rest)
                if self.drag.is_none() && !c.passive {
                    self.label(cx, at + dvec2(0.0, 26.0), &c.says);
                }
                if !c.passive && c.rev != self.command_rev {
                    self.next_frame = cx.new_next_frame();
                }
            }
        }
        if let Some((_, _, _, at)) = self.editing {
            let mut walk = self.editor.walk(cx);
            walk.abs_pos = Some(at + dvec2(12.0, -24.0));
            let _ = self.editor.draw_walk(cx, &mut Scope::empty(), walk);
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_press_commits_only_the_drawn_parameter() {
        use crate::ui::shell::tests::PartTest;
        use crate::model::ElementId;
        use a11y_tree::{ActionResult, Actions as A};
        let mut test = PartTest::new(|vm| {
            super::script_mod(vm);
            let value = vm.eval(script! { use mod.widgets.* FabShapeHandles{} });
            WidgetRef::script_from_value(vm, value)
        });
        let count = ParamView { key: "copies".into(), label: "Copies".into(), kind: ParamKind::Count,
            value: ParamValue::Num(2.0), min: 1., max: 3., declared: true,
            handle: Some(ParamHandle::Count { at: [0.; 3], axis: [1., 0., 0.] }), ..Default::default() };
        let points = vec![[0., 0.], [20., 0.]];
        let profile = ParamView { key: "profile".into(), label: "Profile".into(), kind: ParamKind::Profile,
            value: ParamValue::Profile(points.clone()), declared: true,
            handle: Some(ParamHandle::Profile { origin: [0.; 3], u: [1., 0., 0.], v: [0., 1., 0.], points }), ..Default::default() };
        let grip = ParamView { key: "position".into(), label: "Position".into(), kind: ParamKind::Point,
            value: ParamValue::Point(vec![0.]), declared: true,
            handle: Some(ParamHandle::Point { at: [0.; 3], axes: vec![[1., 0., 0.]] }), ..Default::default() };
        {
            let mut state = test.state.borrow_mut();
            state.ui.enter(Workspace::Design);
            state.ui.gizmo = GizmoMode::Shape;
            for (i, object) in ["first", "second"].into_iter().enumerate() {
                state.plate.parts.push(PlatePart { element: Some(ElementId(i as u32)), object: object.into(), ..Default::default() });
                state.params.parts.push(Arc::new(PartParamsView { object: object.into(), params: vec![count.clone(), profile.clone(), grip.clone()], ..Default::default() }));
            }
            state.scene_state.select_only(ElementId(0));
            state.source.selected = Some("box".into());
            state.params.areas = Arc::new(vec![MarkedArea { object: format!("{}/box", state.source.instance), kind: AreaKind::Settings,
                bodies: vec![GhostBody { positions: vec![[0.; 3], [1.; 3]], ..Default::default() }], ..Default::default() }]);
            state.params.rebuilding = Some(Rebuilding { object: "first".into(), since: 0.0 });
        }
        test.draw();
        let more = test.named("Copies more").id;
        let fewer = test.named("Copies fewer").id;
        let position = test.named("Position handle").id;
        let first = test.named("Profile point 1").clone();
        let second = test.named("Profile point 2").clone();
        assert_ne!(first.id, second.id, "each profile point has its own wire ID");
        assert_ne!(first.bounds, second.bounds, "the points describe distinct projected bounds");
        let owner = a11y_tree::NodeId::widget(test.root.widget_uid().0);
        for node in test.tree.children(owner) {
            let expected = if [more, fewer].contains(&node.id) { A::PRESS } else { A::empty() };
            assert_eq!(node.actions, expected, "only numeric Count steppers offer PRESS: {}", node.name);
        }
        for (node, expected) in [(more, 3.), (fewer, 1.)] {
            let (result, actions) = test.act(node, A::PRESS);
            assert_eq!(result, ActionResult::Handled, "the Count direction is handled");
            assert!(actions.len() == 1 && matches!(actions[0].downcast_ref::<ParamAction>(), Some(ParamAction::Commit { object, key, value: ParamValue::Num(n) })
                if object == "first" && key == "copies" && *n == expected), "each direction commits its own value to the drawn object");
        }
        Arc::make_mut(&mut test.state.borrow_mut().params.parts[0]).params[0].value = ParamValue::Num(3.);
        let (result, actions) = test.act(more, A::PRESS);
        assert!(result == ActionResult::Handled && actions.is_empty(), "a step at its limit commits nothing");
        {
            let mut handles = test.root.borrow_mut::<FabShapeHandles>().unwrap();
            handles.editing = Some(("copies".into(), 0, "first".into(), dvec2(80., 80.)));
            handles.editor_name = "Typed count".into();
        }
        test.draw();
        let image = test.tree.children(owner).find(|n| n.role == a11y_tree::Role::Image).expect("the settings box is published").id;
        for node in [test.named("Typed count").id, test.named("Rebuilding…").id, test.named("Profile point 1").id, image] {
            assert!(test.tree.node(node).unwrap().actions.is_empty(), "the descriptive part offers no actions");
            for verb in [A::PRESS, A::SELECT, A::TOGGLE] {
                let (result, actions) = test.act(node, verb);
                assert!(result == ActionResult::Unsupported && actions.is_empty(), "a descriptive handle must refuse {verb:?}");
            }
        }
        test.root.borrow_mut::<FabShapeHandles>().unwrap().editing = None;
        Arc::make_mut(&mut test.state.borrow_mut().params.parts[0]).params.reverse();
        test.draw();
        assert_eq!(test.named("Position handle").id, position, "the ordinary grip follows its parameter through reorder");
        for point in [&first, &second] {
            let current = test.named(&point.name);
            assert_eq!((current.id, current.bounds), (point.id, point.bounds), "each vertex keeps its ID and bounds through reorder");
        }
        Arc::make_mut(&mut test.state.borrow_mut().params.parts[0]).params.remove(0);
        test.draw();
        assert_eq!(test.named("Profile point 1").id, first.id, "removing a neighbour preserves the profile");
        test.assert_refused(position, A::PRESS, ActionResult::NoSuchNode, "the removed ordinary grip cannot activate");
        test.state.borrow_mut().scene_state.select_only(ElementId(1));
        let (result, actions) = test.act(fewer, A::PRESS);
        assert!(result == ActionResult::Unsupported && actions.is_empty(), "a reused parameter name cannot edit the newly selected object");
        test.draw();
        assert_ne!(test.named("Copies fewer").id, fewer, "the second object's Count owns a distinct identity");
        for node in [first.id, second.id, more, fewer] {
            test.assert_refused(node, A::PRESS, ActionResult::NoSuchNode, "switching profile objects retires the old parts");
        }
        let vertex = test.named("Profile point 1").clone();
        let set_points = |test: &mut PartTest, points| {
            Arc::make_mut(&mut test.state.borrow_mut().params.parts[1]).params[1].value = ParamValue::Profile(points);
        };
        set_points(&mut test, vec![[10., 0.], [20., 0.]]);
        test.draw();
        assert_eq!(test.named("Profile point 1").id, vertex.id, "moving a vertex keeps its ID");
        assert_ne!(test.named("Profile point 1").bounds, vertex.bounds, "the ID follows the moved vertex");
        for points in [vec![[20., 0.]], vec![[5., 0.], [20., 0.]]] {
            let old: Vec<_> = test.tree.children(owner).map(|n| n.id).collect();
            set_points(&mut test, points);
            test.draw();
            for id in old {
                test.assert_refused(id, A::PRESS, ActionResult::NoSuchNode, "a profile point count change retires every old part");
            }
        }
    }

    /// A shape handle's drag is continuous, a tenth of the speed with Shift, and snaps with
    /// Cmd/Ctrl: to whole millimetres (5° for an angle), or to a face within reach first.
    #[test]
    fn a_handle_drag_is_continuous_fine_with_shift_and_snaps_with_cmd() {
        let mut p = ParamView { kind: ParamKind::Length, step: 0.1, ..Default::default() };
        let grip = HandleGrip::default();
        let mut fine = [Fine::at(10.0, 10.0)];
        let scale = 10.0_f64.powi(precision(p.kind, p.step) as i32);
        let rounded = |v: f64| ParamValue::Num((v * scale).round() / scale);
        assert_eq!(dragged(&p, ParamValue::Num(12.37), grip, &mut fine, false, false, |_| panic!("a continuous drag never snaps to a face"), |_| None), (rounded(12.37), false), "a plain drag follows the pointer at label precision");
        assert_eq!(dragged(&p, ParamValue::Num(12.37), grip, &mut fine, true, false, |_| None, |_| None), (rounded(12.37), false), "Shift starts without a jump");
        assert_eq!(dragged(&p, ParamValue::Num(14.37), grip, &mut fine, true, false, |_| None, |_| None), (rounded(12.37 + 0.2), false), "Shift moves at a tenth of the speed");
        let mut fine = [Fine::at(10.0, 10.0)];
        assert_eq!(dragged(&p, ParamValue::Num(12.6), grip, &mut fine, false, true, |_| None, |_| None), (ParamValue::Num(13.0), false), "Cmd/Ctrl snaps to whole millimetres");
        assert_eq!(dragged(&p, ParamValue::Num(12.6), grip, &mut fine, false, true, |_| Some(12.0), |_| None), (ParamValue::Num(12.0), true), "a nearby face takes priority");
        p.kind = ParamKind::Angle;
        assert_eq!(dragged(&p, ParamValue::Num(17.4), grip, &mut fine, false, true, |_| None, |_| None), (ParamValue::Num(15.0), false), "angles snap to five degrees");
    }

    #[test]
    fn balanced_param_handle_snaps_to_sibling_unless_shift_held() {
        let params = vec![
            ParamView { key: "box1/box1.size.0".into(), kind: ParamKind::Length, step: 0.1, value: ParamValue::Num(60.0), ..Default::default() },
            ParamView { key: "box1/box1.size.1".into(), kind: ParamKind::Length, step: 0.1, value: ParamValue::Num(30.0), ..Default::default() },
            ParamView { key: "box1/box1.size.2".into(), kind: ParamKind::Length, step: 0.1, value: ParamValue::Num(20.0), ..Default::default() },
        ];
        let targets = balanced_targets(&params[0], &params);
        assert_eq!(targets, vec![30.0, 20.0]);
        let grip = HandleGrip::default();
        let mut fine = [Fine::at(60.0, 60.0)];
        let (v_snap, snapped) = dragged(&params[0], ParamValue::Num(30.8), grip, &mut fine, false, false, |_| None, |v| snap_balanced_param(v, &targets, 1.0));
        assert_eq!(v_snap, ParamValue::Num(30.0), "width near depth snaps to square");
        assert!(snapped);
        let mut fine_shift = [Fine::at(30.8, 30.8)];
        let (v_free, snapped_shift) = dragged(&params[0], ParamValue::Num(30.8), grip, &mut fine_shift, true, false, |_| None, |v| snap_balanced_param(v, &targets, 1.0));
        assert_eq!(v_free, ParamValue::Num(30.8), "Shift disables balanced snap");
        assert!(!snapped_shift);
    }

    /// Legacy script handles for sketch extrusions (`_height`, `_top`, `_bottom`) are suppressed
    /// in desktop `FabShapeHandles` because the unified sketch handles own them, while unrelated
    /// parameters and active pick commands still appear.
    #[test]
    fn desktop_shape_handles_suppress_duplicate_sketch_extrude_arrows() {
        let mut state = AppState::default();
        let linear = Some(ParamHandle::Linear { from: [0.0; 3], to: [0.0, 0.0, 10.0], rate: 1.0 });
        let make_param = |key: &str, label: &str| ParamView {
            key: key.into(),
            label: label.into(),
            declared: true,
            handle: linear.clone(),
            ..Default::default()
        };
        let pp = PartParamsView {
            object: "sketch1/extrude1".into(),
            params: vec![
                make_param("sketch1:extrude1_height", "Height"),
                make_param("sketch1:extrude1_top", "Top bevel"),
                make_param("sketch1:extrude1_bottom", "Bottom bevel"),
                make_param("sketch1:cut1_depth", "Cut depth"),
            ],
            ..Default::default()
        };
        state.plate.parts.push(PlatePart {
            element: Some(ElementId(0)),
            object: "sketch1/extrude1".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            ..Default::default()
        });
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude1".into(),
            SketchMake::Extrude { of: "spline1".into(), height: 30.0, top: 4.0, bottom: 2.0, top_chamfer: false, bottom_chamfer: false, taper: [1.0, 1.0], twist: 0.0 },
        ));

        let keys: Vec<&str> = desktop_shown_params(&state, &pp).into_iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, vec!["sketch1:cut1_depth"]);

        // An active pick command (e.g. Round on an edge) still surfaces its handle.
        state.params.command = Some(CommandView {
            object: "sketch1/extrude1".into(),
            param: make_param("cmd:round", "Radius"),
            says: "Round".into(),
            rev: 1,
            passive: false,
            prefer_chamfer: false,
            bevel_style: crate::params::BevelStyle::Round,
            can_bevel_modes: false,
            bevel_tension: 0.50,
        });
        let cmd_keys: Vec<&str> = desktop_shown_params(&state, &pp).into_iter().map(|p| p.key.as_str()).collect();
        assert_eq!(cmd_keys, vec!["cmd:round"]);
    }

    /// Dragging a box height handle remains strictly monotonic and never oscillates up and down
    /// when preview rebuilds replace `ParamView.value` and `ParamView.handle` mid-drag.
    #[test]
    fn box_height_drag_never_oscillates_when_preview_rebuilds_arrive() {
        let mut p = ParamView {
            key: "box1/box1.size.1".into(),
            label: "Height".into(),
            kind: ParamKind::Length,
            step: 0.1,
            value: ParamValue::Num(30.0),
            handle: Some(ParamHandle::Linear { from: [0.0, 0.0, 15.0], to: [0.0, 0.0, 30.0], rate: 1.0 }),
            ..Default::default()
        };
        let grip = HandleGrip::default();
        let start_handle = p.handle.clone().unwrap();
        let start_value = p.value.clone();
        let view = [1.0, 0.0, 0.0];
        let mut drag = Drag {
            key: p.key.clone(),
            grip,
            part: 0,
            object: "box1/box1".into(),
            start_handle,
            start_value: start_value.clone(),
            value: start_value,
            fine: vec![Fine::at(30.0, 30.0)],
            pointer: dvec2(0.0, 0.0),
            moved: false,
            snapped: false,
        };

        // Drag monotonically up from Z = 32 -> 44 while preview rebuilds arrive mid-drag.
        let mut prev = 30.0;
        for z in [32.0, 35.0, 38.0, 41.0, 44.0] {
            let ptr = DragPointer::ray([100.0, 0.0, z], [-1.0, 0.0, 0.0]);
            let ParamValue::Num(v) = step_drag(&mut drag, &p, &[], &[], &ptr, view, 1.0, false, false).unwrap() else { panic!() };
            assert!((v - z).abs() < 1e-6, "dropped box top handle tracks pointer 1:1 at Z={z}, got {v}");
            assert!(v > prev, "drag must advance monotonically without oscillating: prev={prev} next={v}");
            prev = v;
            // Simulate preview rebuild updating live `ParamView` mid-drag (even with a stale rate).
            p.value = ParamValue::Num(v);
            p.handle = Some(ParamHandle::Linear { from: [0.0, 0.0, v * 0.5], to: [0.0, 0.0, v], rate: 0.5 });
        }

        // Even if the initial handle had a mismatched rate (e.g. a non-linear formula where the
        // rebuilt tip shifts differently from `rate`), frozen `start_handle` still prevents oscillation.
        let mut mismatch_p = ParamView {
            key: "box1/box1.size.1".into(),
            label: "Height".into(),
            kind: ParamKind::Length,
            step: 0.1,
            value: ParamValue::Num(30.0),
            handle: Some(ParamHandle::Linear { from: [0.0, 0.0, 15.0], to: [0.0, 0.0, 30.0], rate: 0.5 }),
            ..Default::default()
        };
        let mut mismatch_drag = Drag {
            key: mismatch_p.key.clone(),
            grip,
            part: 0,
            object: "box1/box1".into(),
            start_handle: mismatch_p.handle.clone().unwrap(),
            start_value: ParamValue::Num(30.0),
            value: ParamValue::Num(30.0),
            fine: vec![Fine::at(30.0, 30.0)],
            pointer: dvec2(0.0, 0.0),
            moved: false,
            snapped: false,
        };
        let mut prev = 30.0;
        for z in [32.0, 34.0, 36.0, 38.0] {
            let ptr = DragPointer::ray([100.0, 0.0, z], [-1.0, 0.0, 0.0]);
            let ParamValue::Num(v) = step_drag(&mut mismatch_drag, &mismatch_p, &[], &[], &ptr, view, 1.0, false, false).unwrap() else { panic!() };
            assert!(v > prev, "mismatched preview arrival must not bounce height back down: prev={prev} next={v}");
            prev = v;
            mismatch_p.value = ParamValue::Num(v);
            mismatch_p.handle = Some(ParamHandle::Linear { from: [0.0, 0.0, v * 0.5], to: [0.0, 0.0, v], rate: 0.5 });
        }
    }

    #[test]
    fn edge_bevel_handle_is_bidirectional_and_monotonic_across_zero() {
        let p = ParamView {
            key: "sketch1/@round".into(),
            label: "Edge bevel".into(),
            kind: ParamKind::Radius,
            unit: "mm".into(),
            value: ParamValue::Num(0.0),
            min: -50.0,
            max: 50.0,
            limits: [Some(-50.0), Some(50.0)],
            step: 0.1,
            // Edge at (0, 0, 30), outward normal +X, so grip starts at x=4, tail at x=8 -> d = -X (inward).
            handle: Some(ParamHandle::Linear { from: [8.0, 0.0, 30.0], to: [4.0, 0.0, 30.0], rate: 1.0 }),
            ..Default::default()
        };
        assert!(is_bidirectional_bevel(&p));
        assert!(handle_hint(&p).contains("inward for fillet"));
        assert!(param_title(&p, &ParamValue::Num(0.0), HandleGrip::default(), &None).starts_with("Edge bevel"));
        assert!(param_title(&p, &ParamValue::Num(3.0), HandleGrip::default(), &None).starts_with("Fillet"));
        assert!(param_title(&p, &ParamValue::Num(-2.5), HandleGrip::default(), &None).starts_with("Chamfer"));

        let h = p.handle.as_ref().unwrap();
        // Dragging inward (x: 4 -> 1) yields positive Fillet (+3 mm); dragging outward (x: 4 -> 7) yields negative Chamfer (-3 mm).
        let inward = DragPointer::ray([1.0, 100.0, 30.0], [0.0, -1.0, 0.0]);
        let outward = DragPointer::ray([7.0, 100.0, 30.0], [0.0, -1.0, 0.0]);
        let ParamValue::Num(v_in) = drag_value(h, &ParamValue::Num(0.0), HandleGrip::default(), &inward, [0.0, 1.0, 0.0]).unwrap() else { panic!() };
        let ParamValue::Num(v_out) = drag_value(h, &ParamValue::Num(0.0), HandleGrip::default(), &outward, [0.0, 1.0, 0.0]).unwrap() else { panic!() };
        assert!((v_in - 3.0).abs() < 1e-6, "inward drag must yield +3 mm fillet, got {v_in}");
        assert!((v_out + 3.0).abs() < 1e-6, "outward drag must yield -3 mm chamfer, got {v_out}");
    }

    #[test]
    fn sequential_clicks_select_model_then_subelement_with_hover_feedback() {
        use crate::model::{ElementId, RayHit};
        use crate::tools::picks::PickAction;
        use crate::ui::shell::tests::PartTest;
        use crate::ui::stage::StageAction;

        let mut test = PartTest::new(|vm| {
            super::script_mod(vm);
            let value = vm.eval(script! { use mod.widgets.* FabShapeHandles{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut state = test.state.borrow_mut();
            state.ui.enter(Workspace::Design);
            state.tool = Tool::Select;
            state.ui.gizmo = GizmoMode::Off;
            for (i, object) in ["part_a", "part_b"].into_iter().enumerate() {
                state.plate.parts.push(PlatePart {
                    element: Some(ElementId(i as u32)),
                    object: object.into(),
                    ..Default::default()
                });
            }
        }
        test.draw();

        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) };
        let pos = dvec2(400.0, 300.0);
        let hit_el = |id: u32| {
            Some(RayHit {
                element: ElementId(id),
                batch: 0,
                triangle: 0,
                t: 1.0,
                bary: [0.0, 0.0],
                point: vec3(0.0, 0.0, 0.0),
                normal: vec3(0.0, 0.0, 1.0),
            })
        };
        let send = |test: &mut PartTest, kind: ViewportInputKind, hit: Option<RayHit>, gizmo_busy: bool| {
            let input = ViewportInput { rect, kind, hit };
            let mut state = test.state.borrow_mut();
            test.cx.capture_actions(|cx| {
                let mut h = test.root.borrow_mut::<FabShapeHandles>().unwrap();
                h.handle_viewport_input(cx, &input, &mut state, gizmo_busy);
            })
        };

        // 1. Nothing selected: hovering part A does NOT trigger sub-element hover.
        let acts = send(&mut test, ViewportInputKind::PointerMove { pos, delta: dvec2(0.0, 0.0), buttons: 0, mods: Default::default() }, hit_el(0), false);
        assert!(acts.iter().all(|a| !matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Hover(Some(_))))));

        // 2. First click on unselected part A: does NOT enter sub-element mode; triggers immediate hover preview for 2nd click.
        let _ = send(&mut test, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: Default::default(), tap_count: 1 }, hit_el(0), false);
        let acts = send(&mut test, ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods: Default::default() }, hit_el(0), false);
        assert!(acts.iter().all(|a| !matches!(a.downcast_ref::<PickAction>(), Some(PickAction::SequentialEnter { .. } | PickAction::At { .. }))));
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Hover(Some(_))))));

        // Simulate ToolSet + App applying SelectOnly(A).
        test.state.borrow_mut().scene_state.select_only(ElementId(0));

        // 3. Part A is now sole-selected: hovering A previews its sub-elements; hovering a gizmo handle or unselected B clears preview.
        let acts = send(&mut test, ViewportInputKind::PointerMove { pos, delta: dvec2(0.0, 0.0), buttons: 0, mods: Default::default() }, hit_el(0), false);
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Hover(Some(_))))), "hovering selected model previews sub-elements");

        let acts = send(&mut test, ViewportInputKind::PointerMove { pos, delta: dvec2(0.0, 0.0), buttons: 0, mods: Default::default() }, hit_el(0), true);
        assert!(acts.iter().all(|a| !matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Hover(Some(_))))), "gizmo handle suppresses sub-element hover");

        let acts = send(&mut test, ViewportInputKind::PointerMove { pos, delta: dvec2(0.0, 0.0), buttons: 0, mods: Default::default() }, hit_el(1), false);
        assert!(acts.iter().all(|a| !matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Hover(Some(_))))), "hovering unselected model B suppresses sub-element hover");

        // 4. Second click on already-selected part A (even a fast double-click tap_count=2) emits SequentialEnter.
        let _ = send(&mut test, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: Default::default(), tap_count: 2 }, hit_el(0), false);
        let acts = send(&mut test, ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods: Default::default() }, hit_el(0), false);
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::SequentialEnter { .. }))), "second click drills into sub-element selection");

        // Simulate App handling SequentialEnter.
        {
            let mut s = test.state.borrow_mut();
            s.ui.gizmo = GizmoMode::Shape;
            s.picks.sequential = true;
            s.picks.filter = crate::tools::picks::PickFilter::ANY;
        }

        // 5. Clicking another sub-element on A stays in sub-element mode and emits PickAction::At.
        let pos2 = dvec2(420.0, 310.0);
        let _ = send(&mut test, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: pos2, mods: Default::default(), tap_count: 1 }, hit_el(0), false);
        let acts = send(&mut test, ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: pos2, mods: Default::default() }, hit_el(0), false);
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::At { add: false, body: false, .. }))));

        // 5b. Rapid Shift-click (even with tap_count=2 and slight 5 pt hand drift) emits PickAction::At { add: true, body: false }.
        let shift = KeyModifiers { shift: true, ..Default::default() };
        let pos3 = dvec2(450.0, 320.0);
        let pos3_up = dvec2(455.0, 321.0);
        let _ = send(&mut test, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: pos3, mods: shift, tap_count: 2 }, hit_el(0), false);
        let _ = send(&mut test, ViewportInputKind::PointerMove { pos: pos3_up, delta: pos3_up - pos3, buttons: 1, mods: shift }, hit_el(0), false);
        let acts = send(&mut test, ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: pos3_up, mods: shift }, hit_el(0), false);
        assert!(
            acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::At { add: true, body: false, .. }))),
            "Shift-click must multi-pick without promoting to Body: {acts:?}"
        );

        // 6. Clicking unselected part B exits sequential sub-element mode back to whole-model selection on B.
        let _ = send(&mut test, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: Default::default(), tap_count: 1 }, hit_el(1), false);
        let acts = send(&mut test, ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods: Default::default() }, hit_el(1), false);
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Clear))));
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<StageAction>(), Some(StageAction::Gizmo(GizmoMode::Off)))));
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Hover(Some(_))))));

        // 7. Clicking empty space in sequential sub-element mode clears picks and exits to GizmoMode::Off.
        let _ = send(&mut test, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: Default::default(), tap_count: 1 }, None, false);
        let acts = send(&mut test, ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods: Default::default() }, None, false);
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Clear))));
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<StageAction>(), Some(StageAction::Gizmo(GizmoMode::Off)))));
    }

    #[test]
    fn alt_edge_loop_live_preview_and_click_selection() {
        use crate::model::{ElementId, RayHit};
        use crate::tools::picks::PickAction;
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            super::script_mod(vm);
            let value = vm.eval(script! { use mod.widgets.* FabShapeHandles{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.tool = Tool::Select;
            s.ui.gizmo = GizmoMode::Off;
            s.plate.parts.push(crate::api::PlatePart {
                element: Some(ElementId(0)),
                object: "m/a".into(),
                ..Default::default()
            });
            s.scene_state.select_only(ElementId(0));
        }
        test.draw();

        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) };
        let pos = dvec2(400.0, 300.0);
        let hit_a = Some(RayHit {
            element: ElementId(0),
            batch: 0,
            triangle: 0,
            t: 1.0,
            bary: [0.0, 0.0],
            point: vec3(0.0, 0.0, 0.0),
            normal: vec3(0.0, 0.0, 1.0),
        });
        let send = |test: &mut PartTest, kind: ViewportInputKind, hit: Option<RayHit>| {
            let input = ViewportInput { rect, kind, hit };
            let mut state = test.state.borrow_mut();
            test.cx.capture_actions(|cx| {
                let mut h = test.root.borrow_mut::<FabShapeHandles>().unwrap();
                h.handle_viewport_input(cx, &input, &mut state, false);
            })
        };
        let send_key = |test: &mut PartTest, event: Event| {
            let mut state = test.state.borrow_mut();
            let mut scope = Scope::with_data(&mut *state);
            test.cx.capture_actions(|cx| {
                test.root.handle_event(cx, &event, &mut scope);
            })
        };
        let alt_mods = KeyModifiers { alt: true, ..Default::default() };
        let shift_alt_mods = KeyModifiers { shift: true, alt: true, ..Default::default() };

        // 1. Hovering selected model A without Alt previews single sub-element (edge_loop = false).
        let acts = send(&mut test, ViewportInputKind::PointerMove { pos, delta: dvec2(0.0, 0.0), buttons: 0, mods: Default::default() }, hit_a);
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Hover(Some(h))) if !h.edge_loop)));

        // 2. Pressing Alt WITHOUT moving the pointer immediately re-emits Hover with edge_loop = true.
        let acts = send_key(&mut test, Event::KeyDown(KeyEvent { key_code: KeyCode::Alt, is_repeat: false, modifiers: alt_mods, time: 0.1 }));
        assert!(
            acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Hover(Some(h))) if h.edge_loop)),
            "pressing Alt while hovering must immediately preview the edge loop: {acts:?}"
        );

        // 3. Releasing Alt WITHOUT moving the pointer immediately reverts Hover to edge_loop = false.
        let acts = send_key(&mut test, Event::KeyUp(KeyEvent { key_code: KeyCode::Alt, is_repeat: false, modifiers: Default::default(), time: 0.2 }));
        assert!(
            acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Hover(Some(h))) if !h.edge_loop)),
            "releasing Alt must immediately revert edge loop preview: {acts:?}"
        );

        // 4. Alt-click on selected model A in sequential mode emits SequentialEnter { edge_loop: true }.
        let _ = send(&mut test, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: alt_mods, tap_count: 1 }, hit_a);
        let acts = send(&mut test, ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods: alt_mods }, hit_a);
        assert!(
            acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::SequentialEnter { edge_loop: true, .. }))),
            "Alt-click on selected model must enter sequential mode with edge_loop=true: {acts:?}"
        );

        // 5. In explicit Edge pick mode: Alt-click (even rapid tap_count=2) emits At { add: false, body: false, edge_loop: true }.
        {
            let mut s = test.state.borrow_mut();
            s.ui.gizmo = GizmoMode::Shape;
            s.picks.sequential = false;
            s.picks.filter = crate::tools::picks::PickFilter::EDGE_ONLY;
        }
        let _ = send(&mut test, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: alt_mods, tap_count: 2 }, hit_a);
        let acts = send(&mut test, ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods: alt_mods }, hit_a);
        assert!(
            acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::At { add: false, body: false, edge_loop: true, .. }))),
            "Alt-click in Edge mode must emit loop pick without promoting to Body: {acts:?}"
        );

        // 6. Shift+Alt-click in Edge mode emits At { add: true, body: false, edge_loop: true }.
        let pos_up = pos + dvec2(5.0, 1.0);
        let _ = send(&mut test, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: shift_alt_mods, tap_count: 2 }, hit_a);
        let _ = send(&mut test, ViewportInputKind::PointerMove { pos: pos_up, delta: pos_up - pos, buttons: 1, mods: shift_alt_mods }, hit_a);
        let acts = send(&mut test, ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: pos_up, mods: shift_alt_mods }, hit_a);
        assert!(
            acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::At { add: true, body: false, edge_loop: true, .. }))),
            "Shift+Alt-click must add/toggle edge loop cleanly: {acts:?}"
        );

        // 7. In Face-only mode, holding Alt must NOT set edge_loop = true.
        {
            let mut s = test.state.borrow_mut();
            s.picks.filter = crate::tools::picks::PickFilter::FACE_ONLY;
        }
        let acts = send(&mut test, ViewportInputKind::PointerMove { pos, delta: dvec2(0.0, 0.0), buttons: 0, mods: alt_mods }, hit_a);
        assert!(
            acts.iter().any(|a| matches!(a.downcast_ref::<PickAction>(), Some(PickAction::Hover(Some(h))) if !h.edge_loop)),
            "Face-only mode must not activate edge_loop when Alt is held: {acts:?}"
        );
    }
}
