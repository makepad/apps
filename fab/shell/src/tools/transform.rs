//! The part gizmo: move, turn and scale the selected part right on the plate, or the feature
//! of it in focus (a row of the Features tree, a feature picked in the view).
//!
//! Drawn in the 2D pass over the view from the part's box projected through
//! the view camera, at the part's origin (what its `at` places, what it turns and scales
//! about: where the Part panel's Position is). Move has an X and a Y arrow and a centre
//! square (free on the plate); Turn is a ring on the plate around it; Scale is a corner
//! handle (the whole part, evenly) and a handle along each of the part's own axes (that axis
//! alone: its `place` scale by axis). A press on a handle captures the pointer (the view never
//! orbits from it); anywhere else the press goes on to the view.
//!
//! A drag is continuous; Shift goes at a tenth of the speed and Cmd (Ctrl) snaps the value to
//! whole millimetres, 5° or 5 % ([`super::fine_drag`]); the value shows by the pointer.
//!
//! While a move, a turn or a scale drags, the part shows at its new pose through
//! the placement preview (`SceneState::nudge`: the element table's pose and the
//! field's transform, no geometry rebuilt; a field part scaled by axis is drawn by its
//! field stretched). The gizmo is drawn at that same pose, so it stays on the part
//! through the drag and after it, until the committed plate has the part
//! there. Letting go commits one `PartAction`, which the app makes one
//! undoable model transaction.
//!
//! A feature gets the same gizmo at its own origin (what its `at` places, what it turns and
//! scales about), with a Z arrow too: a feature is not dropped onto the bed. Its drag is its
//! placement in its script ([`ParamAction::Place`]): previewed live like a dragged value (a
//! distance-field part re-bakes only what the change reaches), one undo step when let go. Its
//! box shows at the dragged pose meanwhile. A cutter's ghost is a grip too, in every mode: a
//! press on it moves the cutter freely on the plate.

use crate::api::*;
use crate::api::PaneId;
use crate::handle_style::{AXIS_X, AXIS_Y, AXIS_Z, COL_BOX, COL_RADIUS as EXTRUDE, RING, SCALE, COL_HOT as HOT, MOVE_FREE};
use crate::params::{AreaKind, ObjectBox, ParamAction, PlaceGesture};
use crate::model::batch::VERTEX_STRIDE;
use crate::model::state::{part_axes, pose_apply, pose_mul, pose_scale_about, pose_scale_turn, pose_stretch_about, pose_turn_shift, Pose, POSE_IDENTITY};
use crate::ui::parts::active_part;
use super::handles::design_overlay_active;
use super::fine_drag::{readout_rect, Fine, SNAP_DEG, SNAP_MM, SNAP_SCALE};
use makepad_widgets_core::*;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    /// One gizmo primitive in a quad: a segment from `a` to `b` (quad-local
    /// points) with a round cap, a disc (`kind` 1) or a square (`kind` 2).
    mod.draw.DrawGizmoPrim = mod.std.set_type_default() do #(DrawGizmoPrim::script_shader(vm)){
        ..mod.draw.DrawQuad
        a: vec2(0.0, 0.0)
        b: vec2(0.0, 0.0)
        width: 2.0
        kind: 0.0
        color: vec4(1.0, 1.0, 1.0, 1.0)
        pixel: fn() {
            let p = self.pos * self.rect_size
            if self.kind > 1.5 {
                let sdf = Sdf2d.viewport(p)
                sdf.box(1.0, 1.0, self.rect_size.x - 2.0, self.rect_size.y - 2.0, 1.5)
                sdf.fill_keep(vec4(self.color.xyz, self.color.w * 0.35))
                sdf.stroke(self.color, 1.5)
                return sdf.result
            }
            if self.kind > 0.5 {
                let sdf = Sdf2d.viewport(p)
                let c = self.rect_size * 0.5
                sdf.circle(c.x, c.y, min(c.x, c.y) - 1.0)
                sdf.fill_keep(self.color)
                sdf.stroke(vec4(0.0, 0.0, 0.0, 0.55), 1.0)
                return sdf.result
            }
            let pa = p - self.a
            let ba = self.b - self.a
            let h = clamp(dot(pa, ba) / max(dot(ba, ba), 0.0001), 0.0, 1.0)
            let d = length(pa - ba * h) - self.width * 0.5
            let aa = 0.75
            let alpha = clamp(0.5 - d / aa, 0.0, 1.0)
            return vec4(self.color.xyz * self.color.w * alpha, self.color.w * alpha)
        }
    }

    /// Shadowed rounded toggle pill or circular hub for the gizmo center pie menu.
    mod.draw.DrawGizmoPie = mod.std.set_type_default() do #(DrawGizmoPie::script_shader(vm)){
        ..mod.draw.DrawQuad
        active: 0.0
        hot: 0.0
        hub: 0.0
        fade: 1.0
        dot_x: 14.0
        badge: vec4(1.0, 1.0, 1.0, 1.0)
        vertex: fn() {
            let shadow_offset = vec2(0.0, 3.0)
            let shadow_radius = 10.0
            let lo = min(shadow_offset, vec2(0.0, 0.0)) - vec2(shadow_radius, shadow_radius)
            let hi = max(shadow_offset, vec2(0.0, 0.0)) + vec2(shadow_radius, shadow_radius)
            let pos = self.rect_pos + lo
            let size = self.rect_size + hi - lo
            let clipped = clamp(
                clamp(self.geom.pos * size + pos, self.draw_clip.xy + lo, self.draw_clip.zw + hi)
                + self.draw_list.view_shift,
                self.draw_list.view_clip.xy,
                self.draw_list.view_clip.zw
            )
            self.pos = (clipped - pos) / size
            self.world = self.draw_list.view_transform * vec4(clipped.x, clipped.y, self.draw_depth + self.draw_call.zbias, 1.0)
            return self.draw_pass.camera_projection * (self.draw_pass.camera_view * self.world)
        }
        pixel: fn() {
            let shadow_offset = vec2(0.0, 3.0)
            let shadow_radius = 10.0
            let lo = min(shadow_offset, vec2(0.0, 0.0)) - vec2(shadow_radius, shadow_radius)
            let hi = max(shadow_offset, vec2(0.0, 0.0)) + vec2(shadow_radius, shadow_radius)
            let p = self.pos * (self.rect_size + hi - lo) + lo
            let radius = self.rect_size.y * 0.5 - 0.5
            let shade = GaussShadow.rounded_box_shadow(shadow_offset, self.rect_size + shadow_offset, p, shadow_radius * 0.5, radius)
            let sdf = Sdf2d.viewport(p)
            sdf.clear(fab.color_float_shadow * shade)
            if self.hub > 0.5 {
                let r = self.rect_size.x * 0.5
                sdf.circle(r, r, r - 1.0)
                let fill = mix(fab.color_float, fab.color_float_border, self.hot * 0.65)
                let stroke = mix(fab.color_float_border, fab.color_accent, self.hot)
                sdf.fill_keep(fill)
                sdf.stroke(stroke, mix(1.0, 1.5, self.hot))
                let s = 3.8
                sdf.box(r - s, r - s, s * 2.0, s * 2.0, 1.4)
                sdf.stroke(mix(vec4(0.85, 0.88, 0.94, 0.85), vec4(1.0, 1.0, 1.0, 1.0), self.hot), 1.4)
                return sdf.result * self.fade
            }
            sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, radius)
            let off_fill = mix(fab.color_float, vec4(fab.color_float.xyz + vec3(0.06, 0.06, 0.07), fab.color_float.w), self.hot)
            let on_fill = mix(fab.color_accent, fab.color_accent_hover, self.hot)
            let fill = mix(off_fill, on_fill, self.active)
            let off_stroke = mix(fab.color_float_border, fab.color_accent, self.hot)
            let on_stroke = mix(fab.color_accent, vec4(1.0, 1.0, 1.0, 0.88), self.hot)
            let stroke = mix(off_stroke, on_stroke, self.active)
            sdf.fill_keep(fill)
            sdf.stroke(stroke, mix(1.0, 1.6, self.hot))
            let cy = self.rect_size.y * 0.5
            if self.active > 0.5 {
                sdf.circle(self.dot_x, cy, 3.4)
                sdf.fill(vec4(1.0, 1.0, 1.0, 0.96))
            } else {
                sdf.circle(self.dot_x, cy, 3.3)
                sdf.stroke(self.badge, 1.5)
            }
            return sdf.result * self.fade
        }
    }

    mod.widgets.FabPartGizmoBase = #(FabPartGizmo::register_widget(vm))
    mod.widgets.FabPartGizmo = set_type_default() do mod.widgets.FabPartGizmoBase{
        width: Fill
        height: Fill
        draw_prim: mod.draw.DrawGizmoPrim{}
        draw_pie: mod.draw.DrawGizmoPie{}
        draw_text: mod.draw.DrawText{
            color: #xffffff
            text_style: theme.font_bold{ font_size: fab.font_size_ui }
        }
        draw_tag: mod.draw.DrawGizmoPrim{ kind: 2.0 }
    }
}

#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
pub struct DrawGizmoPrim {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    pub a: Vec2f,
    #[live]
    pub b: Vec2f,
    #[live]
    pub width: f32,
    #[live]
    pub kind: f32,
    #[live]
    pub color: Vec4f,
}

#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
pub struct DrawGizmoPie {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    pub active: f32,
    #[live]
    pub hot: f32,
    #[live]
    pub hub: f32,
    #[live]
    pub fade: f32,
    #[live]
    pub dot_x: f32,
    #[live]
    pub badge: Vec4f,
}

/// Effective `(move_axes, rotate, scale, extrude)` visibility for any gizmo target
/// (3D part, 3D feature, 3D face, 2D sketch, or sketch vertex). Always guarantees at least one
/// applicable mode stays active (falling back to Move if all applicable modes are off).
pub(crate) fn effective_handles(mode: GizmoMode, handles: GizmoHandles, has_extrude: bool) -> (bool, bool, bool, bool) {
    let ex = has_extrude && handles.extrude;
    match mode {
        GizmoMode::Off | GizmoMode::Shape => {
            if !handles.move_axes && !handles.rotate && !handles.scale && !ex {
                (true, false, false, false)
            } else {
                (handles.move_axes, handles.rotate, handles.scale, ex)
            }
        }
        GizmoMode::Move => (true, false, false, false),
        GizmoMode::Rotate => (false, true, false, false),
        GizmoMode::Scale => (false, false, true, false),
        GizmoMode::Paint | GizmoMode::Sculpt | GizmoMode::Force => (false, false, false, false),
    }
}

/// Which of the gizmo's handles show: move, turn, scale.
fn groups(mode: GizmoMode, handles: GizmoHandles, has_extrude: bool) -> (bool, bool, bool) {
    let (mv, rt, sc, _) = effective_handles(mode, handles, has_extrude);
    (mv, rt, sc)
}

/// Action emitted by the 2D sketch gizmo when its center is clicked to open the shared pie menu.
#[derive(Clone, Copy, Debug)]
pub struct GizmoPieRequest {
    pub pane: PaneId,
    pub at: DVec2,
    pub has_extrude: bool,
}

/// Distance (points) a press on the gizmo center must travel before starting a free move (`MoveFree`)
/// instead of being treated as a click that opens the gizmo toggle pie menu.
const CENTER_DRAG_THRESHOLD: f64 = 5.0;

/// Geometry & timing constants for the radial gizmo toggle pie menu.
const PIE_PILL: DVec2 = DVec2 { x: 84.0, y: 26.0 };
const PIE_HUB_R: f64 = 13.0;
const PIE_RADIUS: f64 = 78.0;
const PIE_DEAD: f64 = 30.0;
const PIE_OUTER: f64 = PIE_RADIUS + 56.0;
const PIE_ANIM_SECS: f64 = 0.14;

/// A toggleable handle group offered in the 3D gizmo's center pie menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PieSlice {
    Move,
    Rotate,
    Scale,
    Extrude,
}

impl PieSlice {
    fn all(is_face: bool) -> &'static [PieSlice] {
        if is_face {
            &[PieSlice::Move, PieSlice::Rotate, PieSlice::Scale, PieSlice::Extrude]
        } else {
            &[PieSlice::Move, PieSlice::Rotate, PieSlice::Scale]
        }
    }

    fn label(self) -> &'static str {
        match self {
            PieSlice::Move => "Move",
            PieSlice::Rotate => "Rotate",
            PieSlice::Scale => "Scale",
            PieSlice::Extrude => "Extrude",
        }
    }

    /// Unit screen direction from the pie center (North = Move, East = Rotate, West = Scale, South = Extrude).
    fn dir(self) -> DVec2 {
        match self {
            PieSlice::Move => dvec2(0.0, -1.0),
            PieSlice::Rotate => dvec2(1.0, 0.0),
            PieSlice::Scale => dvec2(-1.0, 0.0),
            PieSlice::Extrude => dvec2(0.0, 1.0),
        }
    }

    fn badge(self) -> Vec4f {
        let c = match self {
            PieSlice::Move => MOVE_FREE,
            PieSlice::Rotate => RING,
            PieSlice::Scale => SCALE,
            PieSlice::Extrude => EXTRUDE,
        };
        vec4(c[0], c[1], c[2], c[3])
    }

    fn is_on(self, mode: GizmoMode, handles: GizmoHandles, is_face: bool) -> bool {
        let (mv, rt, sc, ex) = effective_handles(mode, handles, is_face);
        match self {
            PieSlice::Move => mv,
            PieSlice::Rotate => rt,
            PieSlice::Scale => sc,
            PieSlice::Extrude => ex,
        }
    }

    /// Exclusively switch to this gizmo mode (plain click).
    fn select_only(self, state: &mut AppState) {
        if matches!(state.ui.gizmo, GizmoMode::Move | GizmoMode::Rotate | GizmoMode::Scale) {
            state.ui.gizmo = GizmoMode::Off;
        }
        state.ui.gizmo_handles = GizmoHandles {
            move_axes: self == PieSlice::Move,
            rotate: self == PieSlice::Rotate,
            scale: self == PieSlice::Scale,
            extrude: self == PieSlice::Extrude,
        };
    }

    /// Add or remove this gizmo mode alongside currently active modes (Shift+click).
    fn toggle(self, state: &mut AppState, is_face: bool) {
        // Seed `gizmo_handles` from the effective visible groups if an explicit single-group mode
        // was active or if Extrude-only fell back to Move on a whole part/feature.
        let (mv, rt, sc, ex) = effective_handles(state.ui.gizmo, state.ui.gizmo_handles, is_face);
        if matches!(state.ui.gizmo, GizmoMode::Move | GizmoMode::Rotate | GizmoMode::Scale) {
            state.ui.gizmo = GizmoMode::Off;
        }
        state.ui.gizmo_handles.move_axes = mv;
        state.ui.gizmo_handles.rotate = rt;
        state.ui.gizmo_handles.scale = sc;
        state.ui.gizmo_handles.extrude = ex;
        let h = &mut state.ui.gizmo_handles;
        let active_count = usize::from(h.move_axes)
            + usize::from(h.rotate)
            + usize::from(h.scale)
            + usize::from(is_face && h.extrude);
        let slot = match self {
            PieSlice::Move => &mut h.move_axes,
            PieSlice::Rotate => &mut h.rotate,
            PieSlice::Scale => &mut h.scale,
            PieSlice::Extrude => &mut h.extrude,
        };
        // Never allow turning off the last remaining active mode.
        if *slot && active_count <= 1 {
            return;
        }
        *slot = !*slot;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PieHit {
    Hub,
    Slice(PieSlice),
    Outside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PieOwner {
    Part3d,
    Sketch,
}

#[derive(Clone, Copy, Debug)]
struct GizmoPie {
    centre: DVec2,
    has_extrude: bool,
    owner: PieOwner,
    hot: PieHit,
    multi_toggled: bool,
    opened_at: Option<f64>,
    progress: f64,
    frame: NextFrame,
}

#[derive(Clone, Copy, Debug)]
struct CenterPress {
    start: DVec2,
    modifiers: KeyModifiers,
    can_move_free: bool,
    is_face: bool,
}

fn pie_ease_out_back(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let c1 = 1.45;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

fn clamp_pie_centre(at: DVec2, view: Rect) -> DVec2 {
    if view.size.x <= 1.0 || view.size.y <= 1.0 {
        return at;
    }
    let rx = PIE_RADIUS + PIE_PILL.x * 0.5 + 8.0;
    let ry = PIE_RADIUS + PIE_PILL.y * 0.5 + 8.0;
    let lo = view.pos + dvec2(rx, ry);
    let hi = view.pos + view.size - dvec2(rx, ry);
    dvec2(at.x.clamp(lo.x, hi.x.max(lo.x)), at.y.clamp(lo.y, hi.y.max(lo.y)))
}

fn pie_pill_rect(centre: DVec2, slice: PieSlice, radius: f64) -> Rect {
    let pos = centre + slice.dir() * radius - PIE_PILL * 0.5;
    Rect { pos, size: PIE_PILL }
}

fn pie_hit_at(pie: &GizmoPie, pointer: DVec2) -> PieHit {
    let d = pointer - pie.centre;
    let dist = d.length();
    // Center zone covers the 54x28 AI button (or fallback hub) so hovering it never lights a mode slice.
    if dist <= PIE_HUB_R + 3.0 || (d.x.abs() <= 29.0 && d.y.abs() <= 16.0) {
        return PieHit::Hub;
    }
    let slices = PieSlice::all(pie.has_extrude);
    for &slice in slices {
        let r = pie_pill_rect(pie.centre, slice, PIE_RADIUS);
        let padded = Rect { pos: r.pos - dvec2(4.0, 4.0), size: r.size + dvec2(8.0, 8.0) };
        if padded.contains(pointer) {
            return PieHit::Slice(slice);
        }
    }
    if dist >= PIE_DEAD && dist <= PIE_OUTER {
        let u = d / dist.max(1e-9);
        // Aiming within 45° of a slice's compass direction selects that slice.
        let mut best: Option<(PieSlice, f64)> = None;
        for &slice in slices {
            let sd = slice.dir();
            let dot = u.x * sd.x + u.y * sd.y;
            if dot >= std::f64::consts::FRAC_1_SQRT_2 {
                if best.is_none_or(|(_, bd)| dot > bd) {
                    best = Some((slice, dot));
                }
            }
        }
        if let Some((slice, _)) = best {
            return PieHit::Slice(slice);
        }
    }
    PieHit::Outside
}

thread_local! {
    static PIE_ANCHOR: std::cell::Cell<Option<(PaneId, DVec2)>> = const { std::cell::Cell::new(None) };
    static PIE_OPENED_AT: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Whether the 3D gizmo's center pie menu is currently open on any viewport.
pub fn pie_active() -> bool {
    PIE_ANCHOR.with(|c| c.get().is_some())
}

/// True when the center pie menu was opened within the double-click window (~380 ms),
/// allowing a fast second click on a selected text object's center hub to enter inline text editing.
pub fn pie_recently_opened() -> bool {
    PIE_OPENED_AT.with(|c| c.get().is_some_and(|t| t.elapsed() <= std::time::Duration::from_millis(380)))
}

/// The `(pane, centre)` in window points where the 3D gizmo's pie menu is currently open.
pub fn pie_anchor() -> Option<(PaneId, DVec2)> {
    PIE_ANCHOR.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn set_test_pie_anchor(anchor: Option<(PaneId, DVec2)>) {
    PIE_ANCHOR.with(|c| c.set(anchor));
}

fn is_move(h: Handle) -> bool {
    matches!(h, Handle::MoveX | Handle::MoveY | Handle::MoveZ | Handle::MoveFree)
}

fn is_scale(h: Handle) -> bool {
    matches!(h, Handle::Scale | Handle::ScaleAxis(_) | Handle::ScalePlane(_))
}

/// The pointer events a drag reads: a press's, a held pointer's or a modal change's (G, R, S:
/// the pointer free, no button held).
#[derive(Clone, Copy)]
struct Ev {
    abs: DVec2,
    modifiers: KeyModifiers,
    cancelled: bool,
    /// The handle a key started the drag with (none: the one under the press).
    forced: Option<Handle>,
}

enum Step {
    Down(Ev),
    Move(Ev),
    Up(Ev),
}

/// What G, R and S do to the selected part, Blender's way: the change follows the pointer with
/// no button held; X, Y, Z keep it to an axis (Shift: to the plane across it); a click, a middle
/// click or Enter applies it; Escape or a right click puts it back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GizmoModal {
    /// G (0), R (1), S (2).
    Start(u8),
    Axis { axis: u8, plane: bool },
    Finish(bool),
}

static MODAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a part's change after the pointer is under way (the app's keys give it X, Y, Z,
/// Enter and Escape).
pub fn modal_active() -> bool {
    MODAL.load(std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Handle {
    MoveX,
    MoveY,
    /// Move along Z (a feature's height, or a part's elevation in Design view where Z may go below 0).
    MoveZ,
    MoveFree,
    Turn,
    /// A part tilted about the printer's X (0) or Y (1) through its middle (it lands on the bed
    /// again).
    Tilt(u8),
    /// The whole part, evenly.
    Scale,
    /// Along the part's own axis 0 (X), 1 (Y) or 2 (Z) alone.
    ScaleAxis(u8),
    /// Along the two of the part's own axes across axis 0, 1 or 2 (S then Shift and an axis).
    ScalePlane(u8),
    /// A cutter's ghost: a free move on the plate.
    Ghost,
    /// Extrude (or cut pocket into) the selected face along its outward normal.
    Extrude,
}

#[derive(Clone, Debug)]
struct Drag {
    handle: Handle,
    part: usize,
    /// The plate part's object.
    object: String,
    /// The feature dragged (its box when the drag began); none: the part or a face.
    feature: Option<ObjectBox>,
    /// The picked face(s) dragged (in Shape mode); none: a whole part or feature.
    face: Option<FaceTarget>,
    /// 3D drag anchor in plate mm (used for face Extrude / Move / Rotate ray projection).
    face_anchor: [f64; 3],
    /// Signed extrude distance (mm) along the face normal during an `Handle::Extrude` drag.
    extrude_by: f64,
    /// Plate point (mm) under the press, and the screen point.
    start_plate: [f64; 2],
    start_screen: DVec2,
    /// A feature's Z drag: the height under the press along the vertical through its origin.
    start_z: f64,
    /// The placement preview the drag starts from (a committed move the plate has not caught
    /// up with yet, else identity); the drag's pose is its own on top of it.
    base: Pose,
    /// What it turns and scales about (mm): its origin (a part's on the plate at its bottom).
    pivot: [f64; 3],
    /// The part's bottom Z (mm) captured at drag start so mid-drag scaling/nudging never shifts
    /// the pivot plane on tilted parts.
    start_min_z: f64,
    /// The part's model origin (mm) and drop state at drag start, for preserving or updating
    /// placement coordinates (even when `pivot` differs from `origin`, e.g. linked sketch solids).
    origin: [f64; 3],
    dropped: bool,
    rotate: f64,
    scale: [f64; 3],
    /// Local extents (mm) along `axes` captured at drag start for balanced-aspect scale snapping.
    start_size: [f64; 3],
    /// The part's own axes (columns, in the plate's frame): what a scale by axis goes along.
    axes: [[f32; 3]; 3],
    /// The gizmo's centre on screen at the press (it scales about it), and a scale handle's
    /// direction from it there (unit).
    centre: DVec2,
    along: DVec2,
    /// What the drag has done so far: its move, its turn (degrees), its factor along each of the
    /// part's axes.
    offset: [f64; 3],
    turn: f64,
    by: [f64; 3],
    /// Last measured angle (degrees) and continuous unwrapped sweep (degrees) for Turn / Tilt
    /// drags so passing ±180° never jumps (especially under Shift fine scaling).
    prev_angle: f64,
    accum_angle: f64,
    /// The values the pointer sets, fine and snapped ([`Fine`]): X, Y, Z of a move, the turn, a
    /// scale by axis (or the whole part's, in 0).
    fine: [Fine; 3],
    /// Where the pointer is: the value shows by it.
    pointer: DVec2,
    /// A feature's gesture shown so far (none: nothing previewed yet).
    sent: Option<PlaceGesture>,
}

/// The screen shapes of the gizmo for the current frame.
#[derive(Default, Clone)]
struct Shapes {
    centre: DVec2,
    /// Projected 3D center of the three orthogonal rotation rings (`tilt_mid` for parts).
    ring_centre: DVec2,
    /// Shared radius (mm) of the three orthogonal rotation rings.
    ring_radius_mm: f64,
    x_tip: Option<DVec2>,
    y_tip: Option<DVec2>,
    z_tip: Option<DVec2>,
    ring: Vec<DVec2>,
    /// The rings that tilt a part about X and Y, upright through its middle (a part's only).
    tilt: [Vec<DVec2>; 2],
    scale: Option<DVec2>,
    /// The scale handles along the part's own X, Y, Z (a part's only).
    scale_axes: [Option<DVec2>; 3],
    /// Offset cyan dashed Extrude arrow (base -> tip) on a selected face gizmo.
    extrude_base: Option<DVec2>,
    extrude_tip: Option<DVec2>,
    /// True when these shapes belong to a selected face (`GizmoMode::Shape`).
    is_face: bool,
}

/// Selected face(s) on one exact part in `GizmoMode::Shape`: origin, local frame, extents, and
/// boundary polylines in plate millimetres.
#[derive(Clone, Debug, PartialEq)]
struct FaceTarget {
    picks: Vec<String>,
    label: String,
    object: String,
    /// Geometric face centroid in plate mm.
    origin: [f64; 3],
    /// Orthonormal right-handed local frame `[U, V, N]` in plate coordinates (`N` = outward normal).
    frame: [[f64; 3]; 3],
    /// Half-extents of the face along `U` and `V` (mm).
    half_uv: [f64; 2],
    /// Face boundary polylines in plate mm for live wireframe preview during drags.
    outline: Vec<Vec<[f64; 3]>>,
    /// Present for cylindrical walls and conical frustum bands (concentric radial extrude).
    cylinder: Option<crate::tools::face_inset::CylinderInset>,
    /// `+1.0` for outer walls (normal points away from axis), `-1.0` for inner bore walls.
    radial_sign: f64,
}

/// What the gizmo works on: the active part, the feature of it in focus, or picked face(s).
#[derive(Clone, Debug, PartialEq)]
struct Target {
    part: usize,
    feature: Option<ObjectBox>,
    face: Option<FaceTarget>,
}

/// A feature's gesture is in its script and its rebuild on the way: the gizmo stays at the
/// pose let go until the plate has the feature there (or the edit is refused).
#[derive(Clone, Debug)]
struct Settling {
    feature: ObjectBox,
    gesture: PlaceGesture,
}

#[derive(Script, ScriptHook, WidgetRef, WidgetRegister)]
pub struct FabPartGizmo {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[rust(true)]
    visible: bool,
    #[live]
    draw_prim: DrawGizmoPrim,
    #[live]
    draw_pie: DrawGizmoPie,
    #[live]
    draw_text: DrawText,
    #[live]
    draw_tag: DrawGizmoPrim,
    #[rust]
    area: Area,
    #[rust(PaneId::PLATE_ZERO)]
    pub pane: PaneId,
    #[rust]
    shapes: Option<Shapes>,
    #[rust]
    hover: Option<Handle>,
    #[rust]
    drag: Option<Drag>,
    #[rust]
    center_press: Option<CenterPress>,
    #[rust]
    pie: Option<GizmoPie>,
    #[rust]
    settling: Option<Settling>,
    /// The mode and handle visibility the shapes were built for.
    #[rust]
    mode: GizmoMode,
    #[rust]
    handles: GizmoHandles,
    /// The drag is a key's (G, R, S): it follows the pointer with no button held.
    #[rust]
    modal: bool,
    /// Where the pointer last was over the view (a key's change starts there).
    #[rust]
    last_mouse: Option<DVec2>,
}

impl DrawGizmoPrim {
    /// A filled disc of `color` in `rect` (for other tools' markers).
    pub(crate) fn disc(&mut self, cx: &mut Cx2d, rect: Rect, color: [f32; 4]) {
        self.kind = 1.0;
        self.color = vec4(color[0], color[1], color[2], color[3]);
        self.draw_abs(cx, rect);
    }
}

/// What a part turns and scales about, where its gizmo sits: its origin, on the plate at the
/// part's bottom.
fn pivot(part: &PlatePart) -> [f64; 3] {
    [part.origin[0], part.origin[1], part.min_mm[2]]
}

/// Rotation- and translation-invariant 2D vertex centroid.
fn centroid_2d(pts: &[[f64; 2]]) -> [f64; 2] {
    let n = pts.len() as f64;
    let sum = pts.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0], a[1] + p[1]]);
    [sum[0] / n, sum[1] / n]
}

/// Affine-invariant 2D polygon area centroid (falls back to vertex mean if degenerate).
fn polygon_centroid_2d(pts: &[[f64; 2]]) -> [f64; 2] {
    if pts.len() < 3 {
        return centroid_2d(pts);
    }
    let mut a2 = 0.0;
    let mut cx = 0.0;
    let mut cy = 0.0;
    for i in 0..pts.len() {
        let p = pts[i];
        let q = pts[(i + 1) % pts.len()];
        let cross = p[0] * q[1] - q[0] * p[1];
        a2 += cross;
        cx += (p[0] + q[0]) * cross;
        cy += (p[1] + q[1]) * cross;
    }
    if a2.abs() < 1e-6 {
        centroid_2d(pts)
    } else {
        [cx / (3.0 * a2), cy / (3.0 * a2)]
    }
}

/// Shortest signed angle delta `to - from` wrapped into `(-180, 180]` degrees.
pub(crate) fn angle_delta_deg(from: f64, to: f64) -> f64 {
    let mut d = to - from;
    while d > 180.0 {
        d -= 360.0;
    }
    while d < -180.0 {
        d += 360.0;
    }
    d
}

/// Where a part turns and scales about: a sketch's solid about the rotation-invariant centroid of
/// its splines (where they are drawn, at the part's bottom), any other part about its origin.
/// Revolved Lathes and solids built on 3D sketch workplanes pivot about the bottom centre of their
/// 3D bounding box so the gizmo sits directly on the solid's axis rather than in local 2D plane
/// coordinates.
pub(crate) fn pivot_in(state: &AppState, part: &PlatePart) -> [f64; 3] {
    let Some((instance, _, make)) = sketch_solid(state, part) else { return pivot(part) };
    let placed = placement(part);
    if matches!(make, SketchMake::Lathe { .. }) {
        return [
            (part.min_mm[0] + part.max_mm[0]) * 0.5,
            (part.min_mm[1] + part.max_mm[1]) * 0.5,
            part.min_mm[2],
        ];
    }
    if let SketchMake::ExtrudeRegion { z, ref outer, .. } = make {
        let pts: Vec<[f64; 2]> = outer
            .iter()
            .map(|p| world_mm(pose_apply(&placed, mm_to_world([p[0], p[1], z]))))
            .map(|p| [p[0], p[1]])
            .collect();
        if pts.is_empty() {
            return pivot(part);
        }
        let c = polygon_centroid_2d(&pts);
        return [c[0], c[1], part.min_mm[2]];
    }
    let matched: Vec<&SketchSpline> = state.plate.sketches.iter()
        .filter(|s| s.instance == instance && inputs(&make).contains(&s.name.as_str()))
        .collect();
    if matched.iter().any(|s| s.plane.is_some()) {
        return [
            (part.min_mm[0] + part.max_mm[0]) * 0.5,
            (part.min_mm[1] + part.max_mm[1]) * 0.5,
            part.min_mm[2],
        ];
    }
    let pts: Vec<[f64; 2]> = matched.into_iter()
        .flat_map(|s| s.points.iter().map(move |p| world_mm(pose_apply(&placed, mm_to_world([p[0], p[1], s.z])))))
        .map(|p| [p[0], p[1]])
        .collect();
    if pts.is_empty() {
        return pivot(part);
    }
    let c = centroid_2d(&pts);
    [c[0], c[1], part.min_mm[2]]
}

/// Live `(base, tilt_mid)` pivot of `rest` under its active `SceneState::nudge`: transforms the
/// rest pivot directly by the rigid/affine preview pose so rotating, tilting, or scaling never
/// drifts the pivot even for asymmetric geometry or post-release settling.
fn live_pivot(state: &AppState, rest: &PlatePart, shown_height: f64) -> ([f64; 3], [f64; 3]) {
    let rest_base = pivot_in(state, rest);
    let rest_mid = [rest_base[0], rest_base[1], rest_base[2] + rest.size()[2] * 0.5];
    let nudge = state.scene_state.nudge_of(rest.element);
    if nudge == POSE_IDENTITY {
        return (rest_base, [rest_base[0], rest_base[1], rest_base[2] + shown_height * 0.5]);
    }
    let is_tilt = nudge[2][0].abs() > 1e-4 || nudge[2][1].abs() > 1e-4;
    if is_tilt {
        let mid = world_mm(pose_apply(&nudge, mm_to_world(rest_mid)));
        return ([mid[0], mid[1], rest_base[2]], mid);
    }
    let base = world_mm(pose_apply(&nudge, mm_to_world(rest_base)));
    (base, [base[0], base[1], base[2] + shown_height * 0.5])
}

/// The sketch's solid `part` is, if it is one: its sketch, its name and how it is made.
/// Matches both base parts (`sketch1/extrude1`) and linked instances (`sketch1~1/extrude1`) by
/// emitted solid id so shared sketch handles and visual pivots work on every linked instance.
pub(crate) fn sketch_solid(state: &AppState, part: &PlatePart) -> Option<(String, String, SketchMake)> {
    let emitted = part.object.split_once('/').map_or(part.name.as_str(), |(_, n)| n);
    let stem = emitted.strip_suffix("_done").unwrap_or(emitted);
    state
        .plate
        .sketch_solids
        .iter()
        .find(|(i, n, _)| *i == part.script && (*n == stem || *n == emitted || *n == part.name))
        .cloned()
}

/// Whether tilting a sketch solid of `make` should rotate its defining splines' 3D `SketchPlane`
/// directly (preserving editable text/shapes and aligned sketch overlays) rather than falling back
/// to placement-level `PartAction::Tilt`.
fn sketch_solid_tilts_via_plane(state: &AppState, instance: &str, make: &SketchMake) -> bool {
    match make {
        SketchMake::Extrude { .. } | SketchMake::Wall { .. } | SketchMake::Loft { .. } => true,
        SketchMake::Sweep { path, .. } => state
            .plate
            .sketches
            .iter()
            .find(|s| s.instance == instance && s.name == *path)
            .is_some_and(|s| s.project.is_none()),
        SketchMake::Lathe { .. } | SketchMake::ExtrudeRegion { .. } => false,
    }
}

/// True when moving/rotating/scaling `part` should rewrite its sketch splines directly (unlinked
/// base solid). Linked instances transform independently via placement edits while sharing geometry.
fn moves_as_sketch(state: &AppState, part: &PlatePart) -> bool {
    if crate::ui::parts::is_linked_instance(state, part) {
        return false;
    }
    if (part.turn[0].abs() > 1e-3 || part.turn[1].abs() > 1e-3)
        && sketch_solid(state, part).is_some_and(|(inst, _, m)| !sketch_solid_tilts_via_plane(state, &inst, &m))
    {
        return false;
    }
    true
}

/// The splines a sketch's solid is made from (a wall's rim follows its outline: not one).
pub(crate) fn inputs(make: &SketchMake) -> Vec<&str> {
    match make {
        SketchMake::Loft { of, .. } => of.iter().map(String::as_str).collect(),
        SketchMake::Extrude { of, .. } | SketchMake::Wall { of, .. } | SketchMake::Lathe { of, .. } => vec![of.as_str()],
        SketchMake::ExtrudeRegion { .. } => Vec::new(),
        SketchMake::Sweep { profile, path } => vec![profile.as_str(), path.as_str()],
    }
}

/// Every spline that moves visually with a sketch solid (including a wall's top rim).
fn shown_inputs(make: &SketchMake) -> Vec<&str> {
    match make {
        SketchMake::Wall { of, rim, .. } => {
            if rim.is_empty() { vec![of.as_str()] } else { vec![of.as_str(), rim.as_str()] }
        }
        _ => inputs(make),
    }
}

/// Live world pose of `part` (`nudge * placement(part)`), mapping sketch-local metres to where
/// the part is currently drawn on screen.
pub(crate) fn part_live_pose(state: &AppState, part: &PlatePart) -> Pose {
    let nudge = state.scene_state.nudge_of(part.element);
    let placed = placement(part);
    if nudge == POSE_IDENTITY {
        placed
    } else if placed == POSE_IDENTITY {
        nudge
    } else {
        pose_mul(&nudge, &placed)
    }
}

/// Live world pose of sketch solid `(instance, solid)` (`nudge * placement`), or identity if none.
pub(crate) fn solid_live_pose(state: &AppState, instance: &str, solid: &str) -> Pose {
    state.plate.parts.iter()
        .find(|p| p.link == 0 && p.script == instance && p.name == solid)
        .or_else(|| state.plate.parts.iter().find(|p| p.script == instance && p.name == solid))
        .map_or(POSE_IDENTITY, |p| part_live_pose(state, p))
}

/// A part's placement as a pose: its turn and scale, then its origin where it sits.
fn placement(part: &PlatePart) -> Pose {
    let s = part.scale.map(|v| if v.abs() > 1e-9 { v } else { 1.0 });
    let r = crate::model::state::turn_matrix(part.turn);
    let o = mm_to_world(part.origin);
    let o = [o.x, o.y, o.z];
    std::array::from_fn(|i| [(r[i][0] * s[0]) as f32, (r[i][1] * s[1]) as f32, (r[i][2] * s[2]) as f32, o[i]])
}

fn world_mm(p: Vec3f) -> [f64; 3] {
    let r = |v: f32| (v as f64 * 1e6).round() / 1000.0;
    [r(p.x), r(p.y), r(p.z)]
}

/// Promote a horizontal bed spline (`plane == None`) onto an equivalent local-centered 3D
/// `SketchPlane` (`origin = [cx, cy, s.z]`, `u = +X`, `v = +Y`, `normal = +Z`, `z = 0`), leaving
/// every 3D point, `SketchText`, and `SketchShape` geometrically identical so arbitrary 3D
/// rotations compose cleanly without losing editability.
pub(crate) fn promote_horizontal_spline(s: &SketchSpline) -> SketchSpline {
    if s.plane.is_some() {
        return s.clone();
    }
    let c = s
        .text
        .as_ref()
        .map(|t| t.center)
        .or_else(|| s.shape.map(|sh| sh.center))
        .unwrap_or_else(|| if s.points.is_empty() { [0.0, 0.0] } else { centroid_2d(&s.points) });
    let plane = SketchPlane {
        origin: [c[0], c[1], s.z],
        u: [1.0, 0.0, 0.0],
        v: [0.0, 1.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    };
    let mut out = s.clone();
    out.plane = Some(plane);
    out.z = 0.0;
    for p in &mut out.points {
        p[0] -= c[0];
        p[1] -= c[1];
    }
    if let Some(txt) = &mut out.text {
        txt.center = [txt.center[0] - c[0], txt.center[1] - c[1]];
    }
    if let Some(sh) = &mut out.shape {
        sh.center = [sh.center[0] - c[0], sh.center[1] - c[1]];
    }
    out
}

/// Spline `s` through `pose` (plate metres): its points and level moved (or its 3D workplane
/// transformed when `s.plane` is `Some`, or promoted onto a 3D `SketchPlane` when `pose` tilts a
/// horizontal spline out of the XY plane); a shape or text keeps its parameters while the pose
/// keeps it one (its own axes still square), else it is a free spline of its points.
pub(crate) fn spline_posed(s: &SketchSpline, pose: &Pose) -> SketchSpline {
    let lin = |d: [f64; 3]| -> ([f64; 3], f64) {
        let v = [
            pose[0][0] as f64 * d[0] + pose[0][1] as f64 * d[1] + pose[0][2] as f64 * d[2],
            pose[1][0] as f64 * d[0] + pose[1][1] as f64 * d[1] + pose[1][2] as f64 * d[2],
            pose[2][0] as f64 * d[0] + pose[2][1] as f64 * d[1] + pose[2][2] as f64 * d[2],
        ];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if l > 1e-9 { ([v[0] / l, v[1] / l, v[2] / l], l) } else { (d, 1.0) }
    };
    if let Some(pl) = s.plane {
        let new_origin = world_mm(pose_apply(pose, mm_to_world(pl.origin)));
        let (u, su) = lin(pl.u);
        let (_, sv) = lin(pl.v);
        let (n, sn) = lin(pl.normal);
        let vx = n[1] * u[2] - n[2] * u[1];
        let vy = n[2] * u[0] - n[0] * u[2];
        let vz = n[0] * u[1] - n[1] * u[0];
        let vl = (vx * vx + vy * vy + vz * vz).sqrt();
        let v = if vl > 1e-9 { [vx / vl, vy / vl, vz / vl] } else { pl.v };
        let new_plane = Some(SketchPlane { origin: new_origin, u, v, normal: n });
        let z = ((s.z * sn) * 1000.0).round() / 1000.0;
        let scaled = (su - 1.0).abs() > 1e-4 || (sv - 1.0).abs() > 1e-4 || (sn - 1.0).abs() > 1e-4;
        if !scaled {
            return SketchSpline { z, plane: new_plane, ..s.clone() };
        }
        if let Some(txt) = &s.text {
            if (su - sv).abs() < 1e-4 * su {
                let mut out = txt.clone();
                out.center = [txt.center[0] * su, txt.center[1] * sv];
                out.size = (txt.size * su).clamp(2.0, 400.0);
                return SketchSpline { z, plane: new_plane, ..crate::tools::sketch::text_spline(s, out) };
            }
        }
        if let Some(shape) = s.shape {
            let uniform_only = !matches!(shape.kind, ShapeKind::Rect | ShapeKind::Circle | ShapeKind::Polygon);
            if !uniform_only || (su - sv).abs() < 1e-4 * su {
                let mut out = shape;
                out.center = [shape.center[0] * su, shape.center[1] * sv];
                out.size = match shape.kind {
                    ShapeKind::Arc => [shape.size[0] * su, shape.size[1]],
                    ShapeKind::Circle | ShapeKind::Polygon => {
                        let (rx, ry) = shape.radii();
                        let (nx, ny) = (rx * su, ry * sv);
                        if (nx - ny).abs() <= 1e-4 * nx.max(ny).max(1.0) && shape.size[1] <= 1e-6 {
                            [nx, 0.0]
                        } else {
                            [nx, ny]
                        }
                    }
                    _ => [shape.size[0] * su, shape.size[1] * sv],
                };
                out.corner = if shape.kind == ShapeKind::Spiral { shape.corner } else { shape.corner * su.min(sv) };
                out.height = if shape.kind == ShapeKind::Spiral { shape.height * sn } else { 0.0 };
                return SketchSpline { z, plane: new_plane, ..crate::tools::sketch::shaped(s, out) };
            }
        }
        let points = s.points.iter().map(|p| [p[0] * su, p[1] * sv]).collect();
        return SketchSpline { points, z, shape: None, plane: new_plane, ..s.clone() };
    }
    let (nu, _) = lin([1.0, 0.0, 0.0]);
    let (nv, _) = lin([0.0, 1.0, 0.0]);
    let (nn, _) = lin([0.0, 0.0, 1.0]);
    let stays_horizontal_up = nn[2] > 1.0 - 1e-4 && nu[2].abs() < 1e-4 && nv[2].abs() < 1e-4;
    if !stays_horizontal_up {
        let promoted = promote_horizontal_spline(s);
        return spline_posed(&promoted, pose);
    }
    let at = |p: [f64; 2]| world_mm(pose_apply(pose, mm_to_world([p[0], p[1], s.z])));
    let z = at(s.points.first().copied().unwrap_or([0.0; 2]))[2];
    if let Some(txt) = &s.text {
        let axes = part_axes([0.0, 0.0, txt.turn]);
        let (by, heading) = pose_scale_turn(pose, &axes);
        let la = |j: usize| -> [f32; 3] { std::array::from_fn(|i| (0..3).map(|k| pose[i][k] * axes[k][j]).sum()) };
        let (x, y) = (la(0), la(1));
        let square = (x[0] * y[0] + x[1] * y[1] + x[2] * y[2]).abs() < 1e-4 * by[0] * by[1]
            && x[2].abs() < 1e-4 * by[0].max(1e-6)
            && y[2].abs() < 1e-4 * by[1].max(1e-6);
        if square && (by[0] - by[1]).abs() < 1e-4 * by[0] {
            let mut out = txt.clone();
            let c = at(txt.center);
            out.center = [c[0], c[1]];
            out.size = (txt.size * by[0] as f64).clamp(2.0, 400.0);
            out.turn = ((txt.turn + heading as f64) * 1000.0).round() / 1000.0;
            return SketchSpline { z, ..crate::tools::sketch::text_spline(s, out) };
        }
    }
    if let Some(shape) = s.shape {
        let axes = part_axes([0.0, 0.0, shape.turn]);
        let (by, heading) = pose_scale_turn(pose, &axes);
        // its own X and Y still square and level: the pose keeps it the shape
        let la = |j: usize| -> [f32; 3] { std::array::from_fn(|i| (0..3).map(|k| pose[i][k] * axes[k][j]).sum()) };
        let (x, y) = (la(0), la(1));
        let square = (x[0] * y[0] + x[1] * y[1] + x[2] * y[2]).abs() < 1e-4 * by[0] * by[1]
            && x[2].abs() < 1e-4 * by[0].max(1e-6)
            && y[2].abs() < 1e-4 * by[1].max(1e-6);
        let uniform_only = !matches!(shape.kind, ShapeKind::Rect | ShapeKind::Circle | ShapeKind::Polygon);
        if square && (!uniform_only || (by[0] - by[1]).abs() < 1e-4 * by[0]) {
            let mut out = shape;
            let c = at(shape.center);
            out.center = [c[0], c[1]];
            out.size = match shape.kind {
                ShapeKind::Arc => [shape.size[0] * by[0] as f64, shape.size[1]],
                ShapeKind::Circle | ShapeKind::Polygon => {
                    let (rx, ry) = shape.radii();
                    let (nx, ny) = (rx * by[0] as f64, ry * by[1] as f64);
                    if (nx - ny).abs() <= 1e-4 * nx.max(ny).max(1.0) && shape.size[1] <= 1e-6 {
                        [nx, 0.0]
                    } else {
                        [nx, ny]
                    }
                }
                _ => [shape.size[0] * by[0] as f64, shape.size[1] * by[1] as f64],
            };
            out.corner = if shape.kind == ShapeKind::Spiral { shape.corner } else { shape.corner * by[0].min(by[1]) as f64 };
            out.height = if shape.kind == ShapeKind::Spiral { shape.height * by[2] as f64 } else { 0.0 };
            // `pose_scale_turn` returns the delta rotation about Z; add it to `shape.turn`.
            out.turn = ((shape.turn + heading as f64) * 1000.0).round() / 1000.0;
            return SketchSpline { z, ..crate::tools::sketch::shaped(s, out) };
        }
    }
    SketchSpline { points: s.points.iter().map(|p| { let q = at(*p); [q[0], q[1]] }).collect(), z, shape: None, ..s.clone() }
}

fn region_posed(make: &SketchMake, pose: &Pose) -> Option<SketchMake> {
    let SketchMake::ExtrudeRegion { z, outer, holes, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } = make else {
        return None;
    };
    let at = |p: [f64; 2]| world_mm(pose_apply(pose, mm_to_world([p[0], p[1], *z])));
    let new_z = at(outer.first().copied().unwrap_or([0.0; 2]))[2];
    let xform_ring = |ring: &[[f64; 2]]| -> Vec<[f64; 2]> {
        ring.iter().map(|p| { let q = at(*p); [q[0], q[1]] }).collect()
    };
    let (by, _) = pose_scale_turn(pose, &part_axes([0.0; 3]));
    let (up, across) = (by[2] as f64, ((by[0] + by[1]) * 0.5) as f64);
    let scale = up.min(across);
    Some(SketchMake::ExtrudeRegion {
        z: new_z,
        outer: xform_ring(outer),
        holes: holes.iter().map(|h| xform_ring(h)).collect(),
        height: *height * up,
        top: *top * scale,
        bottom: *bottom * scale,
        top_chamfer: *top_chamfer,
        bottom_chamfer: *bottom_chamfer,
        taper: *taper,
        twist: *twist,
    })
}

/// `make` transformed through `pose` (plate metres): composed `ExtrudeRegion` loops, Z, height
/// and bevels follow `pose` directly; spline-backed solids scale their height, thickness and bevels
/// whenever `pose` scales.
pub(crate) fn make_posed(make: &SketchMake, pose: &Pose) -> SketchMake {
    if *pose == POSE_IDENTITY {
        return make.clone();
    }
    if let Some(updated) = region_posed(make, pose) {
        return updated;
    }
    let (by, _) = pose_scale_turn(pose, &part_axes([0.0; 3]));
    let (up, across) = (by[2] as f64, ((by[0] + by[1]) * 0.5) as f64);
    if (up - 1.0).abs() <= 1e-4 && (across - 1.0).abs() <= 1e-4 {
        return make.clone();
    }
    let mut m = make.clone();
    match &mut m {
        SketchMake::Extrude { height, top, bottom, .. } => {
            *height *= up;
            (*top, *bottom) = (*top * up.min(across), *bottom * up.min(across));
        }
        SketchMake::Loft { top, bottom, wall, .. } => {
            (*top, *bottom) = (*top * up.min(across), *bottom * up.min(across));
            if let Some(w) = wall {
                w.thickness *= across;
            }
        }
        SketchMake::Wall { height, thickness, .. } => {
            *height *= up;
            *thickness *= across;
        }
        SketchMake::Lathe { wall, .. } if wall.abs() > 1e-6 => {
            *wall *= across;
        }
        _ => {}
    }
    m
}

/// Build a `SketchMove` applying `delta_pose` (plate metres, on top of `placement(part)`) to
/// `part`'s input splines or composed `ExtrudeRegion`.
fn sketch_transformed(state: &AppState, part: &PlatePart, instance: &str, name: &str, make: &SketchMake, delta_pose: &Pose) -> PartAction {
    let pose = pose_mul(delta_pose, &placement(part));
    if let Some(updated) = region_posed(make, &pose) {
        return PartAction::SketchMove { instance: instance.to_string(), splines: Vec::new(), remake: Some((name.to_string(), updated)) };
    }
    let names = inputs(make);
    let splines = state.plate.sketches.iter()
        .filter(|s| s.instance == instance && names.contains(&s.name.as_str()))
        .map(|s| spline_posed(s, &pose))
        .collect();
    let updated_make = make_posed(make, &pose);
    let remake = (updated_make != *make).then_some((name.to_string(), updated_make));
    PartAction::SketchMove { instance: instance.to_string(), splines, remake }
}

/// A sketch's solid moved by `drag` (on top of the placement it had): its splines where they go
/// and, scaled, the solid remade (its height, thickness and bevels by the scale up and across).
fn sketch_moved(state: &AppState, part: &PlatePart, instance: &str, name: &str, make: &SketchMake, drag: &Drag) -> PartAction {
    let delta = pose_mul(&drag_pose(drag), &drag.base);
    sketch_transformed(state, part, instance, name, make, &delta)
}

/// If `part` is an unlinked sketch solid, build a `SketchMove` shifting its input splines (or composed region) by `by` (mm).
pub(crate) fn sketch_shifted(state: &AppState, part: &PlatePart, by: [f64; 3]) -> Option<PartAction> {
    if !moves_as_sketch(state, part) {
        return None;
    }
    let (instance, name, make) = sketch_solid(state, part)?;
    let delta = pose_turn_shift(vec3(0.0, 0.0, 0.0), 0.0, mm_to_world(by));
    Some(sketch_transformed(state, part, &instance, &name, &make, &delta))
}

/// If `part` is an unlinked sketch solid, build a `SketchMove` rotating it by `delta_deg` CCW about its pivot.
pub(crate) fn sketch_turned(state: &AppState, part: &PlatePart, delta_deg: f64) -> Option<PartAction> {
    if !moves_as_sketch(state, part) {
        return None;
    }
    let (instance, name, make) = sketch_solid(state, part)?;
    let about = mm_to_world(pivot_in(state, part));
    let delta = pose_turn_shift(about, delta_deg as f32, vec3(0.0, 0.0, 0.0));
    Some(sketch_transformed(state, part, &instance, &name, &make, &delta))
}

/// If `part` is an unlinked sketch solid, build a `SketchMove` scaling it by `factors` along its own axes about its pivot.
pub(crate) fn sketch_scaled(state: &AppState, part: &PlatePart, factors: [f64; 3]) -> Option<PartAction> {
    if !moves_as_sketch(state, part) {
        return None;
    }
    let (instance, name, make) = sketch_solid(state, part)?;
    let about = mm_to_world(pivot_in(state, part));
    let delta = pose_stretch_about(about, &part_axes(part.turn), factors.map(|f| f as f32));
    Some(sketch_transformed(state, part, &instance, &name, &make, &delta))
}

/// Rebuild a `PartAction::SketchMove` from pre-drag splines/make + placement and a new delta pose
/// (used by post-operation `Tab` numeric adjustments so values never compound).
pub fn sketch_move_from_base(
    instance: &str,
    base_splines: &[SketchSpline],
    base_make: Option<&(String, SketchMake)>,
    base_placement: &Pose,
    delta_pose: &Pose,
) -> PartAction {
    let pose = pose_mul(delta_pose, base_placement);
    if let Some((name, make)) = base_make {
        if let Some(updated) = region_posed(make, &pose) {
            return PartAction::SketchMove {
                instance: instance.to_string(),
                splines: Vec::new(),
                remake: Some((name.clone(), updated)),
            };
        }
    }
    let splines = base_splines.iter().map(|s| spline_posed(s, &pose)).collect();
    let remake = base_make.and_then(|(name, make)| {
        let updated = make_posed(make, &pose);
        (updated != *make).then_some((name.clone(), updated))
    });
    PartAction::SketchMove {
        instance: instance.to_string(),
        splines,
        remake,
    }
}

/// A turn of `deg` about the printer's X (`axis` 0) or Y (1) through `about`.
pub fn pose_tilt(about: Vec3f, axis: u8, deg: f64) -> Pose {
    let (s, c) = (deg.to_radians().sin() as f32, deg.to_radians().cos() as f32);
    let lin: [[f32; 3]; 3] = if axis == 0 { [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]] } else { [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]] };
    let a = [about.x, about.y, about.z];
    std::array::from_fn(|i| [lin[i][0], lin[i][1], lin[i][2], a[i] - (lin[i][0] * a[0] + lin[i][1] * a[1] + lin[i][2] * a[2])])
}

/// The angle (degrees) about the printer's X (`axis` 0) or Y (1) through `c` (mm) of where the
/// ray through `screen` meets the upright plane across that axis; None seen edge on.
fn tilt_angle(ray: &Ray, c: [f64; 3], axis: u8) -> Option<f64> {
    let o = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
    let d = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
    let k = axis as usize;
    if d[k].abs() < 0.05 {
        return None;
    }
    let t = (c[k] - o[k]) / d[k];
    let v: [f64; 3] = std::array::from_fn(|i| o[i] + d[i] * t - c[i]);
    Some(if axis == 0 { v[2].atan2(v[1]) } else { v[0].atan2(v[2]) }.to_degrees())
}

/// The pose a part drag ends at (on top of the placement it started from).
fn drag_pose(drag: &Drag) -> Pose {
    let about = mm_to_world(drag.pivot);
    match drag.handle {
        Handle::MoveX | Handle::MoveY | Handle::MoveZ | Handle::MoveFree | Handle::Ghost | Handle::Extrude => pose_turn_shift(about, 0.0, mm_to_world(drag.offset)),
        Handle::Turn => pose_turn_shift(about, drag.turn as f32, vec3(0.0, 0.0, 0.0)),
        Handle::Tilt(a) => pose_tilt(about, a, drag.turn),
        Handle::Scale => pose_scale_about(about, drag.by[0] as f32),
        Handle::ScaleAxis(_) | Handle::ScalePlane(_) => pose_stretch_about(about, &drag.axes, drag.by.map(|b| b as f32)),
    }
}

/// The spline `s` where it shows while a part made from it is dragged or placed: through the
/// part's live pose (`nudge * placement`), including a wall's top rim (none: where it is).
pub(crate) fn spline_shown(state: &AppState, s: &SketchSpline) -> Option<SketchSpline> {
    let matching = |p: &PlatePart| -> Option<Pose> {
        if !moves_as_sketch(state, p) {
            return None;
        }
        let (instance, _, make) = sketch_solid(state, p)?;
        if instance != s.instance || !shown_inputs(&make).contains(&s.name.as_str()) {
            return None;
        }
        let pose = part_live_pose(state, p);
        (pose != POSE_IDENTITY).then_some(pose)
    };
    let pose = state.plate.parts.iter()
        .find_map(|p| (state.scene_state.nudge_of(p.element) != POSE_IDENTITY).then(|| matching(p)).flatten())
        .or_else(|| state.plate.parts.iter().find_map(matching))?;
    Some(spline_posed(s, &pose))
}

/// Magnetic snap band for balanced aspect states (ellipse → circle, rectangle → square,
/// box → cube, elliptical cylinder/sphere/torus → circular/spherical): ~4% of target, clamped
/// to `[0.5 mm, 4.0 mm]`. Disabled while `Shift` is held.
fn balanced_tol(target: f64) -> f64 {
    (target.abs() * 0.04).clamp(0.5, 4.0)
}

/// Snap a single-axis scale factor `by_a` toward a balanced state matching another axis's extent
/// (`start_size[a] * by_a == start_size[other]`), unless `shift` is held. When equal placement
/// scale (`start_scale[other] / start_scale[a]`) matches the extent ratio within 2% (e.g.
/// tessellated elliptical cylinders/spheres/cones/tori), snap to exact equal placement scale.
fn snap_balanced_axis_factor(
    a: usize,
    by_a: f64,
    start_size: [f64; 3],
    start_scale: [f64; 3],
    shift: bool,
) -> f64 {
    if shift || a >= 3 {
        return by_a;
    }
    let sa = start_size[a];
    if sa <= 1e-4 {
        return by_a;
    }
    let cur = sa * by_a;
    let order: [usize; 2] = match a {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    };
    let mut best: Option<(f64, f64)> = None;
    for other in order {
        let target = start_size[other];
        if target <= 1e-4 {
            continue;
        }
        let dist = (cur - target).abs();
        if dist <= balanced_tol(target) {
            let mut factor = (target / sa).clamp(0.05, 20.0);
            let k_a = start_scale[a].abs();
            let k_o = start_scale[other].abs();
            if k_a > 1e-6 && k_o > 1e-6 {
                let scale_eq = (k_o / k_a).clamp(0.05, 20.0);
                if (scale_eq - factor).abs() <= factor * 0.02 {
                    factor = scale_eq;
                }
            }
            if best.is_none_or(|(bd, _)| dist < bd - 1e-6) {
                best = Some((dist, factor));
            }
        }
    }
    best.map_or(by_a, |(_, f)| f)
}

/// Snap a 2-axis uniform plane scale factor (`ScalePlane(fixed_axis)`) when the two scaled axes
/// already match each other and approach the 3rd axis (e.g. square-base box → cube).
fn snap_balanced_plane_factor(
    fixed_axis: usize,
    by_pair: f64,
    start_size: [f64; 3],
    shift: bool,
) -> f64 {
    if shift || fixed_axis >= 3 {
        return by_pair;
    }
    let others: [usize; 2] = match fixed_axis {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    };
    let s0 = start_size[others[0]];
    let s1 = start_size[others[1]];
    let target = start_size[fixed_axis];
    if s0 <= 1e-4 || s1 <= 1e-4 || target <= 1e-4 {
        return by_pair;
    }
    if (s0 - s1).abs() > 0.02 * s0.max(s1) {
        return by_pair;
    }
    let avg = 0.5 * (s0 + s1);
    if (avg * by_pair - target).abs() <= balanced_tol(target) {
        (target / avg).clamp(0.05, 20.0)
    } else {
        by_pair
    }
}

/// Measure a part's local extents (mm) along `axes` (applying any active `base` nudge pose),
/// falling back to `part.size()` when the mesh is unavailable.
fn part_local_extents(state: &AppState, part: &PlatePart, axes: [[f32; 3]; 3], base: &Pose) -> [f64; 3] {
    if let Some(el) = part.element.and_then(|id| state.scene.elements.get(id.index())) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut any = false;
        let a = axes.map(|ax| [ax[0] as f64, ax[1] as f64, ax[2] as f64]);
        for &(batch_idx, first_index, index_count) in &el.ranges {
            let Some(batch) = state.scene.batches.get(batch_idx as usize) else { continue };
            let start = first_index as usize;
            let end = (start + index_count as usize).min(batch.indices.len());
            for &vi in &batch.indices[start..end] {
                let off = vi as usize * VERTEX_STRIDE;
                if off + 2 >= batch.vertices.len() {
                    continue;
                }
                let v = vec3(batch.vertices[off], batch.vertices[off + 1], batch.vertices[off + 2]);
                let p = if *base == POSE_IDENTITY { v } else { pose_apply(base, v) };
                let q = [p.x as f64 * 1000.0, p.y as f64 * 1000.0, p.z as f64 * 1000.0];
                for k in 0..3 {
                    let d = q[0] * a[k][0] + q[1] * a[k][1] + q[2] * a[k][2];
                    if d < lo[k] { lo[k] = d; }
                    if d > hi[k] { hi[k] = d; }
                }
                any = true;
            }
        }
        if any && lo.iter().all(|v| v.is_finite()) && hi.iter().all(|v| v.is_finite()) {
            return [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        }
    }
    part.size()
}

pub(crate) fn mm_to_world(p: [f64; 3]) -> Vec3f {
    vec3(p[0] as f32 * 0.001, p[1] as f32 * 0.001, p[2] as f32 * 0.001)
}

/// `part` where it shows: its box and origin moved with its placement preview's pose (the
/// gizmo's frame is the drawn part's, during a drag and until the committed plate has it).
pub(crate) fn shown_part(state: &AppState, part: &PlatePart) -> PlatePart {
    let pose = state.scene_state.nudge_of(part.element);
    if pose == POSE_IDENTITY {
        return part.clone();
    }
    let moved = |p: [f64; 3]| {
        let q = pose_apply(&pose, mm_to_world(p));
        [q.x as f64 * 1000.0, q.y as f64 * 1000.0, q.z as f64 * 1000.0]
    };
    // its factors along its own axes and its turn, from the pose and the part's own turn
    let axes = part_axes(part.turn);
    let is_tilt = pose[2][0].abs() > 1e-4 || pose[2][1].abs() > 1e-4;
    let (by, turn) = if is_tilt { ([1.0; 3], 0.0) } else { pose_scale_turn(&pose, &axes) };
    let mut shown = part.clone();
    // The box moves with its bottom centre and takes the scale, not the turn (it stays the
    // size it is while it turns): the box round its corners stretched about that point.
    let c = part.center();
    let anchor = [c[0], c[1], part.min_mm[2]];
    let at = moved(anchor);
    let s = pose_stretch_about(vec3(0.0, 0.0, 0.0), &axes, by);
    let (mut lo, mut hi) = (at, at);
    for corner in 0..8 {
        let d: [f64; 3] = std::array::from_fn(|k| if corner & (1 << k) == 0 { part.min_mm[k] } else { part.max_mm[k] } - anchor[k]);
        for k in 0..3 {
            let q = at[k] + (0..3).map(|j| s[k][j] as f64 * d[j]).sum::<f64>();
            lo[k] = lo[k].min(q);
            hi[k] = hi[k].max(q);
        }
    }
    (shown.min_mm, shown.max_mm) = (lo, hi);
    for k in 0..3 {
        shown.scale[k] *= by[k] as f64;
    }
    shown.origin = moved(part.origin);
    shown.rotate += turn as f64;
    shown.turn[2] += turn as f64;
    shown
}

/// `b` at a feature gesture's pose: its pivot and its eight corners.
fn posed(b: &ObjectBox, g: Option<PlaceGesture>) -> ([f64; 3], [[f64; 3]; 8]) {
    let o = b.pivot();
    let corner = |i: usize| -> [f64; 3] { [if i & 1 == 0 { b.min[0] } else { b.max[0] }, if i & 2 == 0 { b.min[1] } else { b.max[1] }, if i & 4 == 0 { b.min[2] } else { b.max[2] }] };
    let at = |q: [f64; 3]| -> [f64; 3] {
        match g {
            None => q,
            Some(PlaceGesture::Move(d)) => [q[0] + d[0], q[1] + d[1], q[2] + d[2]],
            Some(PlaceGesture::Turn(t)) => {
                let (s, c) = t.to_radians().sin_cos();
                let (x, y) = (q[0] - o[0], q[1] - o[1]);
                [o[0] + c * x - s * y, o[1] + s * x + c * y, q[2]]
            }
            Some(PlaceGesture::Tilt(axis, t)) => {
                let (s, c) = t.to_radians().sin_cos();
                let d = [q[0] - o[0], q[1] - o[1], q[2] - o[2]];
                if axis == 0 {
                    [o[0] + d[0], o[1] + c * d[1] - s * d[2], o[2] + s * d[1] + c * d[2]]
                } else {
                    [o[0] + c * d[0] + s * d[2], o[1] + d[1], o[2] - s * d[0] + c * d[2]]
                }
            }
            Some(PlaceGesture::Scale(f)) => std::array::from_fn(|k| o[k] + (q[k] - o[k]) * f),
            Some(PlaceGesture::ScaleAxes(local_by)) => {
                let d = [q[0] - o[0], q[1] - o[1], q[2] - o[2]];
                let mut acc = o;
                for k in 0..3 {
                    let ax = [b.axes[0][k] as f64, b.axes[1][k] as f64, b.axes[2][k] as f64];
                    let proj = d[0] * ax[0] + d[1] * ax[1] + d[2] * ax[2];
                    let f = local_by[b.scale_map[k] as usize];
                    for r in 0..3 {
                        acc[r] += ax[r] * proj * f;
                    }
                }
                acc
            }
        }
    };
    (at(o), std::array::from_fn(|i| at(corner(i))))
}

/// An edit of `b`'s placement is on its way (set, its plate not in yet): the gizmo waits for
/// it, so the next gesture starts from where this one put it.
fn in_flight(state: &AppState, b: &ObjectBox) -> bool {
    state.params.pending.iter().any(|(k, _)| k.strip_prefix(b.object.as_str()).is_some_and(|r| r.starts_with('.')))
}

/// The focused feature of part `part` (not the part's own solid).
fn focused_feature(state: &AppState, part: usize) -> Option<&ObjectBox> {
    let focus = state.params.focus.as_ref()?;
    let pp = state.params.part(part)?;
    if pp.object == *focus {
        return None;
    }
    pp.object_box(focus)
}

pub(crate) fn seg_dist(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let ap = p - a;
    let t = ((ap.x * ab.x + ap.y * ab.y) / (ab.x * ab.x + ab.y * ab.y).max(1e-9)).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit3(v: [f64; 3]) -> Option<[f64; 3]> {
    let l = dot3(v, v).sqrt();
    (l > 1e-9).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

fn rodrigues3(v: [f64; 3], axis: [f64; 3], rad: f64) -> [f64; 3] {
    let (s, c) = rad.sin_cos();
    let kdv = dot3(axis, v);
    let cr = cross3(axis, v);
    [
        v[0] * c + cr[0] * s + axis[0] * kdv * (1.0 - c),
        v[1] * c + cr[1] * s + axis[1] * kdv * (1.0 - c),
        v[2] * c + cr[2] * s + axis[2] * kdv * (1.0 - c),
    ]
}

/// Right-handed orthonormal basis `[U, V, N]` aligned cleanly with plate axes for outward normal `n`.
fn face_basis(n: [f64; 3]) -> [[f64; 3]; 3] {
    let n = unit3(n).unwrap_or([0.0, 0.0, 1.0]);
    let u = if n[2].abs() > 0.9 {
        // Horizontal cap (top / bottom): keep U along +X so red/green align with bed X/Y.
        let raw = [1.0 - n[0] * n[0], -n[0] * n[1], -n[0] * n[2]];
        unit3(raw).unwrap_or([1.0, 0.0, 0.0])
    } else {
        // Side / tilted face: keep U horizontal and V pointing upward (+Z).
        unit3(cross3([0.0, 0.0, 1.0], n)).unwrap_or([1.0, 0.0, 0.0])
    };
    let v = unit3(cross3(n, u)).unwrap_or([0.0, 1.0, 0.0]);
    [u, v, n]
}

/// Map a model-space outward face normal to plate coordinates using the transpose of
/// `part.model_from_printer` (covariant normal transform) plus any active part nudge rotation.
fn normal_on_plate(state: &AppState, part: &PlatePart, n_model: [f64; 3]) -> Option<[f64; 3]> {
    let m = &part.model_from_printer;
    let mut n = [
        m[0][0] * n_model[0] + m[1][0] * n_model[1] + m[2][0] * n_model[2],
        m[0][1] * n_model[0] + m[1][1] * n_model[1] + m[2][1] * n_model[2],
        m[0][2] * n_model[0] + m[1][2] * n_model[1] + m[2][2] * n_model[2],
    ];
    let pose = part.element.and_then(|el| state.scene_state.pose(el)).unwrap_or(POSE_IDENTITY);
    if pose != POSE_IDENTITY {
        n = [
            pose[0][0] as f64 * n[0] + pose[0][1] as f64 * n[1] + pose[0][2] as f64 * n[2],
            pose[1][0] as f64 * n[0] + pose[1][1] as f64 * n[1] + pose[1][2] as f64 * n[2],
            pose[2][0] as f64 * n[0] + pose[2][1] as f64 * n[1] + pose[2][2] as f64 * n[2],
        ];
    }
    unit3(n)
}

/// Signed distance `t` (mm) along 3D line `anchor + t * axis` closest to `ray`.
fn ray_axis_t(ray: &Ray, anchor_mm: [f64; 3], axis: [f64; 3]) -> Option<f64> {
    let o = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
    let d = unit3([ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64])?;
    let a = unit3(axis)?;
    let w = sub3(anchor_mm, o);
    let b = dot3(a, d);
    let denom = 1.0 - b * b;
    if denom < 1e-6 {
        return None;
    }
    let e = dot3(d, w);
    let c = dot3(a, w);
    Some((b * e - c) / denom)
}

/// Intersect `ray` with the 3D plane `(origin_mm, normal)` and return local `(u, v)` coordinates (mm).
fn ray_plane_uv(ray: &Ray, origin_mm: [f64; 3], u: [f64; 3], v: [f64; 3], normal: [f64; 3]) -> Option<[f64; 2]> {
    let o = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
    let d = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
    let denom = dot3(d, normal);
    if denom.abs() < 1e-5 {
        return None;
    }
    let t = dot3(sub3(origin_mm, o), normal) / denom;
    if t <= 0.0 {
        return None;
    }
    let p = add3(o, scale3(d, t));
    let rel = sub3(p, origin_mm);
    Some([dot3(rel, u), dot3(rel, v)])
}

/// Angle (degrees) of `ray`'s intersection with plane `(origin_mm, axis)` in orthonormal basis `(e1, e2)`.
pub(crate) fn ray_ring_angle(ray: &Ray, origin_mm: [f64; 3], e1: [f64; 3], e2: [f64; 3], axis: [f64; 3]) -> Option<f64> {
    let [x, y] = ray_plane_uv(ray, origin_mm, e1, e2, axis)?;
    if x.hypot(y) < 1e-3 {
        return None;
    }
    Some(y.atan2(x).to_degrees())
}

/// Closest point on 3D triangle `(a, b, c)` to query point `p`.
fn closest_point_on_triangle(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 3] {
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let ap = sub3(p, a);
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub3(p, b);
    let d3 = dot3(ab, bp);
    let d4 = dot3(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return add3(a, scale3(ab, v));
    }
    let cp = sub3(p, c);
    let d5 = dot3(ab, cp);
    let d6 = dot3(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return add3(a, scale3(ac, w));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return add3(b, scale3(sub3(c, b), w));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    add3(add3(a, scale3(ab, v)), scale3(ac, w))
}

/// Area-weighted centroid of triangulated face surface(s). Planar faces return their exact 2D area
/// centroid; curved faces (fillets, cylinders, spheres) snap onto the surface near the centroid.
fn face_surface_centroid(
    tris: &[([f64; 3], [f64; 3], [f64; 3])],
    n: [f64; 3],
    at: Option<[f64; 3]>,
) -> Option<[f64; 3]> {
    let mut sum = [0.0; 3];
    let mut total_area = 0.0;
    let mut n_min = f64::INFINITY;
    let mut n_max = f64::NEG_INFINITY;
    for &(a, b, c) in tris {
        let cr = cross3(sub3(b, a), sub3(c, a));
        let area = 0.5 * dot3(cr, cr).sqrt();
        if area > 1e-9 && area.is_finite() {
            let tc = scale3(add3(add3(a, b), c), 1.0 / 3.0);
            sum = add3(sum, scale3(tc, area));
            total_area += area;
            for pt in [a, b, c] {
                let d = dot3(pt, n);
                n_min = n_min.min(d);
                n_max = n_max.max(d);
            }
        }
    }
    if total_area <= 1e-9 {
        return None;
    }
    let centroid = scale3(sum, 1.0 / total_area);
    if (n_max - n_min) < 0.25 {
        return Some(centroid);
    }
    // Curved face: bias tie-breaking slightly toward click point so 360-degree cylinders/spheres
    // land at mid-height on the visible side instead of arbitrarily on the far side.
    let query = match at {
        Some(q) => add3(scale3(centroid, 0.95), scale3(q, 0.05)),
        None => centroid,
    };
    let mut best = centroid;
    let mut best_d2 = f64::INFINITY;
    for &(a, b, c) in tris {
        let cp = closest_point_on_triangle(query, a, b, c);
        let d = sub3(cp, query);
        let d2 = dot3(d, d);
        if d2 < best_d2 {
            best_d2 = d2;
            best = cp;
        }
    }
    Some(best)
}

/// Stitch open B-rep edge polylines end-to-end into closed loops (preserving already-closed loops).
fn stitch_closed_loops(polylines: &[Vec<[f64; 3]>]) -> Vec<Vec<[f64; 3]>> {
    const TOL2: f64 = 1e-2 * 1e-2;
    let mut closed: Vec<Vec<[f64; 3]>> = Vec::new();
    let mut open: Vec<Vec<[f64; 3]>> = Vec::new();
    for poly in polylines {
        if poly.len() < 2 {
            continue;
        }
        let d0 = sub3(poly[0], *poly.last().unwrap());
        if poly.len() >= 4 && dot3(d0, d0) < TOL2 {
            closed.push(poly[..poly.len() - 1].to_vec());
        } else {
            open.push(poly.clone());
        }
    }
    let mut used = vec![false; open.len()];
    for start in 0..open.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut chain = open[start].clone();
        loop {
            let head = chain[0];
            let tail = *chain.last().unwrap();
            let close_d = sub3(head, tail);
            if chain.len() >= 4 && dot3(close_d, close_d) < TOL2 {
                chain.pop();
                closed.push(chain);
                break;
            }
            let mut found = None;
            for (idx, edge) in open.iter().enumerate() {
                if used[idx] {
                    continue;
                }
                let e0 = edge[0];
                let e1 = *edge.last().unwrap();
                let d_fwd = sub3(tail, e0);
                if dot3(d_fwd, d_fwd) < TOL2 {
                    found = Some((idx, false));
                    break;
                }
                let d_rev = sub3(tail, e1);
                if dot3(d_rev, d_rev) < TOL2 {
                    found = Some((idx, true));
                    break;
                }
            }
            let Some((idx, rev)) = found else { break };
            used[idx] = true;
            if rev {
                chain.extend(open[idx].iter().rev().skip(1).copied());
            } else {
                chain.extend(open[idx].iter().skip(1).copied());
            }
        }
    }
    closed
}

/// Area-weighted 2D polygon centroid from stitched face outline loops, falling back to
/// arc-length-weighted segment centroid (never biased by dense curve tessellation).
fn outline_face_centroid(
    outline: &[Vec<[f64; 3]>],
    u: [f64; 3],
    v: [f64; 3],
    n: [f64; 3],
) -> Option<[f64; 3]> {
    let ref0 = outline.iter().find_map(|p| p.first().copied())?;
    // Arc-length-weighted plane offset along `n`.
    let mut seg_len_sum = 0.0;
    let mut seg_pos_sum = [0.0; 3];
    for poly in outline {
        for w in poly.windows(2) {
            let seg = sub3(w[1], w[0]);
            let l = dot3(seg, seg).sqrt();
            if l > 1e-9 && l.is_finite() {
                let mid = scale3(add3(w[0], w[1]), 0.5);
                seg_pos_sum = add3(seg_pos_sum, scale3(mid, l));
                seg_len_sum += l;
            }
        }
    }
    let arc_centroid = if seg_len_sum > 1e-9 {
        scale3(seg_pos_sum, 1.0 / seg_len_sum)
    } else {
        ref0
    };
    let n_avg = dot3(arc_centroid, n);

    let loops = stitch_closed_loops(outline);
    let mut best_area = 0.0_f64;
    let mut best_uv: Option<[f64; 2]> = None;
    for lp in &loops {
        if lp.len() < 3 {
            continue;
        }
        let pts2: Vec<[f64; 2]> = lp
            .iter()
            .map(|&p| {
                let d = sub3(p, ref0);
                [dot3(d, u), dot3(d, v)]
            })
            .collect();
        let mut a2 = 0.0;
        for i in 0..pts2.len() {
            let p = pts2[i];
            let q = pts2[(i + 1) % pts2.len()];
            a2 += p[0] * q[1] - q[0] * p[1];
        }
        let area = 0.5 * a2.abs();
        if area > best_area {
            best_area = area;
            best_uv = Some(polygon_centroid_2d(&pts2));
        }
    }
    if let Some(uv_center) = best_uv.filter(|_| best_area > 1e-4) {
        let base_on_plane = add3(ref0, scale3(n, n_avg - dot3(ref0, n)));
        Some(add3(add3(base_on_plane, scale3(u, uv_center[0])), scale3(v, uv_center[1])))
    } else if seg_len_sum > 1e-9 {
        Some(arc_centroid)
    } else {
        None
    }
}

/// Build a [`FaceTarget`] when one or more faces on one part are picked in Edit shape mode
/// (and no modal Pick command like Round/Chamfer/Pull/Hole/Shell is currently active).
fn face_target(state: &AppState) -> Option<(usize, FaceTarget)> {
    if state.ui.gizmo != GizmoMode::Shape
        || state.tool != Tool::Select
        || !state.ui.in_mode(PlateMode::Design)
        || state.slice_blocks_edits()
        || state.params.command.is_some()
    {
        return None;
    }
    let picks = &state.picks.list;
    let first = picks.first()?;
    if picks.iter().any(|p| p.kind != "face" || p.object != first.object) {
        return None;
    }
    let part_idx = state.plate.parts.iter().position(|p| p.object == first.object)?;
    let part = &state.plate.parts[part_idx];
    let last = picks.last()?;

    let mut outline: Vec<Vec<[f64; 3]>> = Vec::new();
    let mut surface_tris: Vec<([f64; 3], [f64; 3], [f64; 3])> = Vec::new();
    for p in picks.iter() {
        for poly in p.outline.iter() {
            let mapped: Vec<[f64; 3]> = poly
                .iter()
                .filter_map(|&pt| super::picks::on_plate(state, &first.object, pt))
                .collect();
            if mapped.len() >= 2 {
                outline.push(mapped);
            }
        }
        if let Some(surf) = &p.surface {
            let mapped: Vec<Option<[f64; 3]>> = surf
                .positions
                .iter()
                .map(|&pt| super::picks::on_plate(state, &first.object, pt))
                .collect();
            for tri in surf.indices.chunks_exact(3) {
                if let (Some(Some(a)), Some(Some(b)), Some(Some(c))) = (
                    mapped.get(tri[0] as usize),
                    mapped.get(tri[1] as usize),
                    mapped.get(tri[2] as usize),
                ) {
                    surface_tris.push((*a, *b, *c));
                }
            }
        }
    }

    // Average outward normals across picked faces; fall back to area-weighted surface normal or
    // Newell normal of the first stitched outline loop.
    let mut n_sum = [0.0; 3];
    for p in picks.iter() {
        if let Some((_, nm)) = p.at {
            if let Some(np) = normal_on_plate(state, part, nm) {
                n_sum = add3(n_sum, np);
            }
        }
    }
    let normal = unit3(n_sum)
        .or_else(|| {
            if surface_tris.is_empty() {
                return None;
            }
            let mut nn = [0.0; 3];
            for &(a, b, c) in &surface_tris {
                nn = add3(nn, cross3(sub3(b, a), sub3(c, a)));
            }
            unit3(nn)
        })
        .or_else(|| {
            let loops = stitch_closed_loops(&outline);
            let loop0 = loops.first().or_else(|| outline.first())?;
            if loop0.len() < 3 {
                return None;
            }
            let mut nn = [0.0; 3];
            for i in 0..loop0.len() {
                let a = loop0[i];
                let b = loop0[(i + 1) % loop0.len()];
                nn[0] += (a[1] - b[1]) * (a[2] + b[2]);
                nn[1] += (a[2] - b[2]) * (a[0] + b[0]);
                nn[2] += (a[0] - b[0]) * (a[1] + b[1]);
            }
            unit3(nn)
        })?;
    let frame = face_basis(normal);
    let [u, v, n] = frame;
    let at_plate = last.at.and_then(|(q, _)| super::picks::on_plate(state, &first.object, q));
    let cylinder = crate::tools::face_inset::detect_cylinder_inset(&outline, at_plate);

    // Geometric area-weighted centroid of the picked face(s): prefer exact surface triangulation,
    // then stitched outline loops / arc-length-weighted outline, then pick point / bounds / part center.
    let origin = face_surface_centroid(&surface_tris, n, at_plate)
        .or_else(|| outline_face_centroid(&outline, u, v, n))
        .or(at_plate)
        .or_else(|| {
            let (lo, hi) = last.bounds?;
            let mid = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5];
            super::picks::on_plate(state, &first.object, mid)
        })
        .unwrap_or_else(|| part.center());

    let (frame, radial_sign) = if let Some(cyl) = &cylinder {
        let rel = sub3(origin, cyl.c_front);
        let on_axis = add3(cyl.c_front, scale3(cyl.axis, dot3(rel, cyl.axis)));
        let r_vec = sub3(origin, on_axis);
        let sign = if dot3(normal, r_vec) >= 0.0 { 1.0 } else { -1.0 };
        let frame = unit3(r_vec)
            .map(|r_hat| face_basis(scale3(r_hat, sign)))
            .unwrap_or(frame);
        (frame, sign)
    } else {
        (frame, 1.0)
    };
    let [u, v, _n] = frame;

    let mut max_u = 0.0_f64;
    let mut max_v = 0.0_f64;
    for poly in &outline {
        for &p in poly {
            let rel = sub3(p, origin);
            max_u = max_u.max(dot3(rel, u).abs());
            max_v = max_v.max(dot3(rel, v).abs());
        }
    }
    for &(a, b, c) in &surface_tris {
        for p in [a, b, c] {
            let rel = sub3(p, origin);
            max_u = max_u.max(dot3(rel, u).abs());
            max_v = max_v.max(dot3(rel, v).abs());
        }
    }
    let half_uv = [max_u.max(6.0), max_v.max(6.0)];

    Some((
        part_idx,
        FaceTarget {
            picks: picks.iter().map(|p| p.id.clone()).collect(),
            label: last.label.clone(),
            object: first.object.clone(),
            origin,
            frame,
            half_uv,
            outline,
            cylinder,
            radial_sign,
        },
    ))
}

impl FabPartGizmo {
    /// Discard just the uncommitted placement if the stage hides a held gizmo.
    pub(crate) fn cancel_part_preview(&self, state: &mut AppState) {
        if let Some(drag) = self.drag.as_ref().filter(|drag| drag.feature.is_none() && drag.face.is_none()) {
            Self::restore_part(state, drag);
        }
    }

    fn restore_part(state: &mut AppState, drag: &Drag) {
        let element = state.plate.parts.get(drag.part).and_then(|p| p.element);
        state.scene_state.set_nudge(element.zip((drag.base != POSE_IDENTITY).then_some(drag.base)));
    }

    fn projector(&self, cx: &Cx, state: &AppState) -> ViewProjector {
        ViewProjector::new(*state.view.camera(self.pane), self.area.rect(cx))
    }

    /// The plate point (mm) under a screen point, on the plane at `z_mm`.
    fn plate_at(&self, cx: &Cx, state: &AppState, screen: DVec2, z_mm: f64) -> Option<[f64; 2]> {
        let ray = self.projector(cx, state).ray(screen);
        let z = z_mm as f32 * 0.001;
        if ray.dir.z.abs() < 1e-6 {
            return None;
        }
        let t = (z - ray.origin.z) / ray.dir.z;
        if t <= 0.0 {
            return None;
        }
        let p = ray.origin + ray.dir * t;
        Some([p.x as f64 * 1000.0, p.y as f64 * 1000.0])
    }

    /// What the gizmo works on now. Picked face(s) in Edit shape mode get a face Loc/Rot/Scale +
    /// Extrude gizmo; a focused feature gets its own handles; otherwise the selected part.
    fn wanted(state: &AppState) -> Option<Target> {
        if crate::ui::test_prints::picked(state).is_some()
            || super::sketch::end_shape_selected(state)
            || super::sketch::is_face_inset_active()
        {
            return None;
        }
        if state.slice_blocks_edits() || matches!(state.ui.gizmo, GizmoMode::Paint | GizmoMode::Sculpt | GizmoMode::Force) || state.tool != Tool::Select {
            return None;
        }
        if let Some((part, face)) = face_target(state) {
            return Some(Target { part, feature: None, face: Some(face) });
        }
        let part = active_part(state)?;
        match (focused_feature(state, part), state.ui.gizmo) {
            // a print settings box has a size, not a scale: its Size rows and handles set it
            (Some(b), GizmoMode::Scale) if state.params.areas.iter().any(|a| a.kind == AreaKind::Settings && a.object == b.object) => None,
            // nor has one that follows a feature a place: it is where the feature is
            (Some(b), _) if state.params.areas.iter().any(|a| a.follows && a.object == b.object) => None,
            (Some(b), _) => Some(Target { part, feature: Some(b.clone()), face: None }),
            (None, GizmoMode::Off | GizmoMode::Move | GizmoMode::Rotate | GizmoMode::Scale) => Some(Target { part, feature: None, face: None }),
            _ => None,
        }
    }

    /// The focused cutter's ghost under `p`: a grip. Not while a shape handle has the pointer.
    fn on_ghost(&self, cx: &Cx, state: &AppState, feature: &ObjectBox, p: DVec2) -> bool {
        let mine = |k: &str| k == feature.object || k.strip_prefix(feature.object.as_str()).is_some_and(|r| r.starts_with('.'));
        let Some(g) = state.params.ghost.as_ref().filter(|g| g.fade_from.is_none() && mine(&g.key)) else { return false };
        if state.params.hover.is_some() && matches!(state.ui.gizmo, GizmoMode::Off | GizmoMode::Shape) {
            return false;
        }
        let proj = self.projector(cx, state);
        let inside = |t: [DVec2; 3]| {
            let side = |a: DVec2, b: DVec2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
            let (d0, d1, d2) = (side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0]));
            (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0)
        };
        g.bodies.iter().any(|body| {
            let pts: Vec<Option<DVec2>> = body.positions.iter().map(|q| proj.project(mm_to_world(*q))).collect();
            body.triangles.iter().take(6000).any(|t| match (pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]) {
                (Some(a), Some(b), Some(c)) => inside([a, b, c]),
                _ => false,
            })
        })
    }

    fn handle_at(&self, cx: &Cx, state: &AppState, p: DVec2) -> Option<Handle> {
        let target = Self::wanted(state)?;
        if target.feature.as_ref().is_some_and(|f| in_flight(state, f)) {
            return None;
        }
        let is_face = target.face.is_some();
        let (mv, rt, sc) = groups(state.ui.gizmo, state.ui.gizmo_handles, is_face);
        let ex = is_face && state.ui.gizmo_handles.extrude;
        let handle = self.shapes.as_ref().and_then(|s| {
            // The center hub is always hit-tested first so clicking it opens the gizmo pie menu
            // even if Move is toggled off or an axis is foreshortened.
            if (p - s.centre).length() < 11.0 {
                return Some(Handle::MoveFree);
            }
            if ex {
                if let (Some(eb), Some(et)) = (s.extrude_base, s.extrude_tip) {
                    if (p - et).length() < 12.0 || seg_dist(p, eb, et) < 8.0 {
                        return Some(Handle::Extrude);
                    }
                }
            }
            if sc {
                let axis = s.scale_axes.iter().enumerate().find_map(|(k, t)| t.filter(|t| (p - *t).length() < 9.0).map(|_| Handle::ScaleAxis(k as u8)));
                if let Some(h) = axis.or_else(|| s.scale.filter(|h| (p - *h).length() < 10.0).map(|_| Handle::Scale)) {
                    return Some(h);
                }
            }
            if mv {
                if let Some(h) = [(s.x_tip, Handle::MoveX), (s.y_tip, Handle::MoveY), (s.z_tip, Handle::MoveZ)].into_iter().find_map(|(tip, h)| tip.filter(|t| seg_dist(p, s.centre, *t) < 7.0).map(|_| h)) {
                    return Some(h);
                }
            }
            if rt && s.ring.windows(2).any(|w| seg_dist(p, w[0], w[1]) < 7.0) {
                return Some(Handle::Turn);
            }
            (0..2u8).find(|&a| rt && s.tilt[a as usize].windows(2).any(|w| seg_dist(p, w[0], w[1]) < 7.0)).map(Handle::Tilt)
        });
        handle.or_else(|| target.feature.as_ref().filter(|f| self.on_ghost(cx, state, f, p)).map(|_| Handle::Ghost))
    }

    /// The handles about `base` (mm) for a box of `size` with its far corner at `corner`, all
    /// three orthogonal rotation rings centered at `tilt_mid`, and per-axis scale handles along `axes`.
    fn build_shapes(&self, cx: &Cx, state: &AppState, base: [f64; 3], tilt_mid: [f64; 3], size: [f64; 3], corner: [f64; 3], with_z: bool, axes: Option<&[[f32; 3]; 3]>) -> Option<Shapes> {
        let proj = self.projector(cx, state);
        let centre = proj.project(mm_to_world(base))?;
        let ring_centre = proj.project(mm_to_world(tilt_mid)).unwrap_or(centre);
        let ppm = proj.points_per_meter_at(mm_to_world(base));
        if ppm <= 0.0 {
            return None;
        }
        // Arrows about 90 points long whatever the zoom.
        let len_mm = 90.0 / ppm * 1000.0;
        let x_tip = proj.project(mm_to_world([base[0] + len_mm, base[1], base[2]]));
        let y_tip = proj.project(mm_to_world([base[0], base[1] + len_mm, base[2]]));
        let z_tip = if with_z { proj.project(mm_to_world([base[0], base[1], base[2] + len_mm])) } else { None };
        let ring_radius_mm = rotation_ring_radius(size, len_mm);
        let (ring, tilt) = rotation_rings(&proj, tilt_mid, ring_radius_mm, axes.is_some());
        let scale = proj.project(mm_to_world(corner));
        // A little shorter than the arrows: the corner handle stays clear of them.
        let scale_axes = std::array::from_fn(|k| {
            let a = axes?;
            proj.project(mm_to_world(std::array::from_fn(|i| base[i] + a[i][k] as f64 * len_mm * 0.75)))
        });
        Some(Shapes { centre, ring_centre, ring_radius_mm, x_tip, y_tip, z_tip, ring, tilt, scale, scale_axes, extrude_base: None, extrude_tip: None, is_face: false })
    }

    /// Screen shapes for a picked face's local Loc / Rot / Scale + offset cyan Extrude gizmo.
    fn build_face_shapes(
        &self,
        cx: &Cx,
        state: &AppState,
        face: &FaceTarget,
        drag_offset: [f64; 3],
        drag_extrude: f64,
    ) -> Option<(Shapes, [f64; 3])> {
        let proj = self.projector(cx, state);
        let o = add3(face.origin, drag_offset);
        let [u, v, n] = face.frame;
        let centre = proj.project(mm_to_world(o))?;
        let ppm = proj.points_per_meter_at(mm_to_world(o));
        if ppm <= 0.0 {
            return None;
        }
        let len_mm = 80.0 / ppm * 1000.0;
        let x_tip = proj.project(mm_to_world(add3(o, scale3(u, len_mm))));
        let y_tip = proj.project(mm_to_world(add3(o, scale3(v, len_mm))));
        let z_tip = proj.project(mm_to_world(add3(o, scale3(n, len_mm))));
        let r = (face.half_uv[0].hypot(face.half_uv[1]) * 0.55).clamp(len_mm * 0.42, len_mm * 0.85);
        let ring = (0..=64)
            .filter_map(|i| {
                let a = i as f64 / 64.0 * std::f64::consts::TAU;
                let p = add3(add3(o, scale3(u, r * a.cos())), scale3(v, r * a.sin()));
                proj.project(mm_to_world(p))
            })
            .collect();
        let rv = r * 0.92;
        let tilt = [
            // Tilt 0: about local U (circle in V-N plane).
            (0..=64)
                .filter_map(|i| {
                    let a = i as f64 / 64.0 * std::f64::consts::TAU;
                    let p = add3(add3(o, scale3(v, rv * a.cos())), scale3(n, rv * a.sin()));
                    proj.project(mm_to_world(p))
                })
                .collect(),
            // Tilt 1: about local V (circle in U-N plane).
            (0..=64)
                .filter_map(|i| {
                    let a = i as f64 / 64.0 * std::f64::consts::TAU;
                    let p = add3(add3(o, scale3(u, rv * a.cos())), scale3(n, rv * a.sin()));
                    proj.project(mm_to_world(p))
                })
                .collect(),
        ];
        let cu = face.half_uv[0].clamp(len_mm * 0.55, len_mm * 1.15);
        let cv = face.half_uv[1].clamp(len_mm * 0.55, len_mm * 1.15);
        let scale = proj.project(mm_to_world(add3(add3(o, scale3(u, cu)), scale3(v, cv))));
        let scale_axes = [
            proj.project(mm_to_world(add3(o, scale3(u, len_mm * 0.72)))),
            proj.project(mm_to_world(add3(o, scale3(v, len_mm * 0.72)))),
            None,
        ];
        // Place the Extrude arrow in the middle of the (U, V) axis quadrant so it never overlaps
        // the blue normal MoveZ arrow.
        let ex_anchor = add3(add3(o, scale3(u, len_mm * 0.48)), scale3(v, len_mm * 0.48));
        let ex_len = if drag_extrude > 1e-3 {
            len_mm * 0.92 + drag_extrude
        } else if drag_extrude < -1e-3 {
            drag_extrude
        } else {
            len_mm * 0.92
        };
        let extrude_base = proj.project(mm_to_world(ex_anchor));
        let extrude_tip = proj.project(mm_to_world(add3(ex_anchor, scale3(n, ex_len))));
        Some((
            Shapes {
                centre,
                ring_centre: centre,
                ring_radius_mm: r,
                x_tip,
                y_tip,
                z_tip,
                ring,
                tilt,
                scale,
                scale_axes,
                extrude_base,
                extrude_tip,
                is_face: true,
            },
            ex_anchor,
        ))
    }

    /// Where along the vertical through `c` (mm) the pointer's ray passes closest: a height.
    fn height_at(&self, cx: &Cx, state: &AppState, screen: DVec2, c: [f64; 3]) -> Option<f64> {
        let ray = self.projector(cx, state).ray(screen);
        let o = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
        let d = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
        let w = [c[0] - o[0], c[1] - o[1], c[2] - o[2]];
        let (b, dd) = (d[2], d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
        let denom = dd - b * b;
        if denom < 1e-9 {
            return None;
        }
        let e = d[0] * w[0] + d[1] * w[1] + d[2] * w[2];
        Some(c[2] + (b * e - dd * w[2]) / denom)
    }

    /// The gesture a feature drag has made so far.
    fn gesture(drag: &Drag) -> PlaceGesture {
        match drag.handle {
            Handle::MoveX | Handle::MoveY | Handle::MoveZ | Handle::MoveFree | Handle::Ghost | Handle::Extrude => PlaceGesture::Move(drag.offset),
            Handle::Turn => PlaceGesture::Turn(drag.turn),
            Handle::Tilt(a) => PlaceGesture::Tilt(a, drag.turn),
            Handle::Scale => PlaceGesture::Scale(drag.by[0]),
            Handle::ScaleAxis(_) | Handle::ScalePlane(_) => {
                let mut local = [1.0; 3];
                if let Some(f) = &drag.feature {
                    for k in 0..3 {
                        local[f.scale_map[k] as usize] = drag.by[k];
                    }
                } else {
                    local = drag.by;
                }
                PlaceGesture::ScaleAxes(local)
            }
        }
    }

    fn gesture_is_still(g: PlaceGesture) -> bool {
        match g {
            PlaceGesture::Move(d) => d == [0.0; 3],
            PlaceGesture::Turn(t) | PlaceGesture::Tilt(_, t) => t == 0.0,
            PlaceGesture::Scale(f) => (f - 1.0).abs() <= 1e-6,
            PlaceGesture::ScaleAxes(s) => s.iter().all(|v| (*v - 1.0).abs() <= 1e-6),
        }
    }

    /// The pose a feature shows at: its drag's, or the one let go while its edit rebuilds.
    fn feature_pose(&self, state: &AppState, b: &ObjectBox) -> Option<PlaceGesture> {
        if let Some(d) = self.drag.as_ref().filter(|d| d.feature.as_ref().is_some_and(|f| f.object == b.object)) {
            return d.sent;
        }
        self.settling.as_ref().filter(|s| s.feature == *b && in_flight(state, b)).map(|s| s.gesture)
    }

    fn line(&mut self, cx: &mut Cx2d, a: DVec2, b: DVec2, width: f64, color: [f32; 4]) {
        let pad = width + 2.0;
        let lo = dvec2(a.x.min(b.x) - pad, a.y.min(b.y) - pad);
        let hi = dvec2(a.x.max(b.x) + pad, a.y.max(b.y) + pad);
        self.draw_prim.kind = 0.0;
        self.draw_prim.width = width as f32;
        self.draw_prim.a = vec2((a.x - lo.x) as f32, (a.y - lo.y) as f32);
        self.draw_prim.b = vec2((b.x - lo.x) as f32, (b.y - lo.y) as f32);
        self.draw_prim.color = vec4(color[0], color[1], color[2], color[3]);
        self.draw_prim.draw_abs(cx, Rect { pos: lo, size: hi - lo });
    }

    fn dot(&mut self, cx: &mut Cx2d, c: DVec2, r: f64, color: [f32; 4], square: bool) {
        self.draw_prim.kind = if square { 2.0 } else { 1.0 };
        self.draw_prim.color = vec4(color[0], color[1], color[2], color[3]);
        self.draw_prim.draw_abs(cx, Rect { pos: c - dvec2(r, r), size: dvec2(r * 2.0, r * 2.0) });
    }

    fn arrow(&mut self, cx: &mut Cx2d, from: DVec2, to: DVec2, color: [f32; 4]) {
        self.line(cx, from, to, 2.5, color);
        let d = to - from;
        let len = d.length().max(1e-6);
        let u = d / len;
        let n = dvec2(-u.y, u.x);
        let back = to - u * 11.0;
        self.line(cx, to, back + n * 5.5, 2.5, color);
        self.line(cx, to, back - n * 5.5, 2.5, color);
    }

    /// Cyan dashed extrusion arrow with dark halo casing, matching the sketch extrude handle.
    fn dashed_arrow(&mut self, cx: &mut Cx2d, from: DVec2, to: DVec2, color: [f32; 4]) {
        let d = to - from;
        let len = d.length();
        if len < 1.0 {
            self.dot(cx, from, 4.5, color, false);
            return;
        }
        let u = d / len;
        let n = dvec2(-u.y, u.x);
        let casing = [0.05, 0.06, 0.08, 0.78];
        // Dashed shaft segments.
        let dash = 6.5;
        let gap = 4.0;
        let step = dash + gap;
        let head_len = 11.0_f64.min(len * 0.45);
        let shaft_end = (len - head_len * 0.4).max(0.0);
        let mut t = 0.0;
        while t < shaft_end {
            let t1 = (t + dash).min(shaft_end);
            let a = from + u * t;
            let b = from + u * t1;
            self.line(cx, a, b, 4.2, casing);
            self.line(cx, a, b, 2.4, color);
            t += step;
        }
        // Arrowhead wings with dark halo casing.
        let back = to - u * head_len;
        let w = 6.0;
        self.line(cx, to, back + n * w, 4.4, casing);
        self.line(cx, to, back - n * w, 4.4, casing);
        self.line(cx, to, back + n * w, 2.5, color);
        self.line(cx, to, back - n * w, 2.5, color);
        // Subtle opposite chevron near the base indicating bidirectional extrude / pocket cut.
        if len > 24.0 {
            let tail = from + u * 6.0;
            let tw = 4.0;
            self.line(cx, from, tail + n * tw, 3.2, casing);
            self.line(cx, from, tail - n * tw, 3.2, casing);
            self.line(cx, from, tail + n * tw, 1.6, [color[0], color[1], color[2], color[3] * 0.75]);
            self.line(cx, from, tail - n * tw, 1.6, [color[0], color[1], color[2], color[3] * 0.75]);
        }
    }

    /// Transform a plate-mm point on `face` according to the active face drag `d` for live preview.
    fn face_preview_point(face: &FaceTarget, d: &Drag, p: [f64; 3]) -> [f64; 3] {
        let [u, v, n] = face.frame;
        let o = face.origin;
        match d.handle {
            Handle::Extrude => {
                if let Some(cyl) = &face.cylinder {
                    let rel = sub3(p, cyl.c_front);
                    let on_axis = add3(cyl.c_front, scale3(cyl.axis, dot3(rel, cyl.axis)));
                    let radial = sub3(p, on_axis);
                    let r = dot3(radial, radial).sqrt();
                    if r > 1e-6 {
                        let new_r = (r + face.radial_sign * d.extrude_by).max(0.05);
                        add3(on_axis, scale3(radial, new_r / r))
                    } else {
                        p
                    }
                } else {
                    add3(p, scale3(n, d.extrude_by))
                }
            }
            Handle::MoveX | Handle::MoveY | Handle::MoveZ | Handle::MoveFree | Handle::Ghost => add3(p, d.offset),
            Handle::Turn => add3(o, rodrigues3(sub3(p, o), n, d.turn.to_radians())),
            Handle::Tilt(0) => add3(o, rodrigues3(sub3(p, o), u, d.turn.to_radians())),
            Handle::Tilt(_) => add3(o, rodrigues3(sub3(p, o), v, d.turn.to_radians())),
            Handle::Scale | Handle::ScaleAxis(_) | Handle::ScalePlane(_) => {
                let rel = sub3(p, o);
                let du = dot3(rel, u) * d.by[0];
                let dv = dot3(rel, v) * d.by[1];
                let dn = dot3(rel, n);
                add3(add3(add3(o, scale3(u, du)), scale3(v, dv)), scale3(n, dn))
            }
        }
    }

    /// Draw the Loc / Rot / Scale + Extrude gizmo centered on picked face(s) in `GizmoMode::Shape`.
    fn draw_face(&mut self, cx: &mut Cx2d, state: &AppState, face: &FaceTarget) {
        let drag = self.drag.clone().filter(|d| d.face.is_some());
        let drag_offset = drag
            .as_ref()
            .filter(|d| is_move(d.handle))
            .map_or([0.0; 3], |d| d.offset);
        let drag_extrude = drag
            .as_ref()
            .filter(|d| d.handle == Handle::Extrude)
            .map_or(0.0, |d| d.extrude_by);
        let Some((shapes, _)) = self.build_face_shapes(cx, state, face, drag_offset, drag_extrude) else { return };
        self.shapes = Some(shapes.clone());
        self.mode = state.ui.gizmo;
        self.handles = state.ui.gizmo_handles;

        // Live wireframe preview of the transformed face (plus connecting struts for Extrude / Move).
        if let Some(d) = &drag {
            let proj = self.projector(cx, state);
            let ghost_col = if d.handle == Handle::Extrude {
                [EXTRUDE[0], EXTRUDE[1], EXTRUDE[2], 0.95]
            } else {
                [COL_BOX[0], COL_BOX[1], COL_BOX[2], 0.92]
            };
            let strut_col = [ghost_col[0], ghost_col[1], ghost_col[2], 0.45];
            let show_struts = matches!(d.handle, Handle::Extrude | Handle::MoveX | Handle::MoveY | Handle::MoveZ | Handle::MoveFree);
            for poly in &face.outline {
                let moved: Vec<Option<DVec2>> = poly
                    .iter()
                    .map(|&p| proj.project(mm_to_world(Self::face_preview_point(face, d, p))))
                    .collect();
                for w in moved.windows(2) {
                    if let (Some(a), Some(b)) = (w[0], w[1]) {
                        self.line(cx, a, b, 2.0, ghost_col);
                    }
                }
                if show_struts {
                    let stride = (poly.len() / 8).max(1);
                    for (idx, &p0) in poly.iter().enumerate() {
                        if idx % stride == 0 || idx + 1 == poly.len() {
                            if let (Some(a), Some(b)) = (proj.project(mm_to_world(p0)), moved[idx]) {
                                self.line(cx, a, b, 1.25, strut_col);
                            }
                        }
                    }
                }
            }
        }

        let c = shapes.centre;
        let dragging = drag.as_ref().map(|d| d.handle);
        let (base_mv, base_rt, base_sc) = groups(state.ui.gizmo, state.ui.gizmo_handles, true);
        let mv = base_mv || dragging.is_some_and(is_move);
        let rt = base_rt || dragging.is_some_and(|h| matches!(h, Handle::Turn | Handle::Tilt(_)));
        let sc = base_sc || dragging.is_some_and(is_scale);
        let ex = state.ui.gizmo_handles.extrude || dragging == Some(Handle::Extrude);
        // Rotation rings (Turn about N, Tilt about U & V).
        if rt && dragging.is_none_or(|h| h == Handle::Turn) {
            let col = self.colour(Handle::Turn, RING);
            for w in shapes.ring.windows(2) {
                self.line(cx, w[0], w[1], 2.25, col);
            }
            self.dot(cx, c, 3.5, RING, false);
        }
        for (k, base) in [AXIS_X, AXIS_Y].into_iter().enumerate() {
            let h = Handle::Tilt(k as u8);
            if rt && dragging.is_none_or(|d| d == h) && !shapes.tilt[k].is_empty() {
                let col = self.colour(h, [base[0], base[1], base[2], 0.80]);
                for w in shapes.tilt[k].windows(2) {
                    self.line(cx, w[0], w[1], 1.85, col);
                }
            }
        }
        // Scale handles (U, V, and uniform corner).
        if sc && dragging.is_none_or(is_scale) {
            for (k, base) in [AXIS_X, AXIS_Y].into_iter().enumerate() {
                if let Some(t) = shapes.scale_axes[k] {
                    let col = self.colour(Handle::ScaleAxis(k as u8), base);
                    self.line(cx, c, t, 2.0, [col[0], col[1], col[2], 0.8]);
                    self.dot(cx, t, 5.5, col, true);
                }
            }
            if let Some(h) = shapes.scale {
                let col = self.colour(Handle::Scale, SCALE);
                self.line(cx, c, h, 1.5, [col[0], col[1], col[2], 0.65]);
                self.dot(cx, h, 7.0, col, true);
            }
        }
        // Move arrows (local U, V, N).
        if mv && dragging.is_none_or(is_move) {
            for (tip, h, base) in [
                (shapes.x_tip, Handle::MoveX, AXIS_X),
                (shapes.y_tip, Handle::MoveY, AXIS_Y),
                (shapes.z_tip, Handle::MoveZ, AXIS_Z),
            ] {
                if let Some(t) = tip {
                    let col = self.colour(h, base);
                    self.arrow(cx, c, t, col);
                }
            }
        }
        // Center hub square (always shown when not dragging another handle so clicking opens the pie menu).
        if dragging.is_none_or(|h| h == Handle::MoveFree) {
            let col = self.colour(Handle::MoveFree, MOVE_FREE);
            self.dot(cx, c, 7.0, col, true);
        }
        // Offset cyan dashed Extrude arrow (never overlaps the blue MoveZ arrow).
        if ex && dragging.is_none_or(|h| h == Handle::Extrude) {
            if let (Some(eb), Some(et)) = (shapes.extrude_base, shapes.extrude_tip) {
                let col = self.colour(Handle::Extrude, EXTRUDE);
                self.dashed_arrow(cx, eb, et, col);
            }
        }

        // Numeric drag readout pill.
        if let Some(d) = drag {
            let [u, v, n] = face.frame;
            let text = match d.handle {
                Handle::Extrude => {
                    if d.extrude_by < -1e-3 {
                        format!("Cut {:+.2} mm", d.extrude_by)
                    } else {
                        format!("Extrude {:+.2} mm", d.extrude_by)
                    }
                }
                Handle::MoveX => format!("Move U {:+.2} mm", dot3(d.offset, u)),
                Handle::MoveY => format!("Move V {:+.2} mm", dot3(d.offset, v)),
                Handle::MoveZ => format!("Move N {:+.2} mm", dot3(d.offset, n)),
                Handle::MoveFree | Handle::Ghost => {
                    format!("Move {:+.2}  {:+.2} mm", dot3(d.offset, u), dot3(d.offset, v))
                }
                Handle::Turn => format!("Rotate {:+.1}°", d.turn),
                Handle::Tilt(a) => format!("Tilt {} {:+.1}°", ["U", "V"][a as usize], d.turn),
                Handle::Scale => format!("Scale {:.1} %", d.by[0] * 100.0),
                Handle::ScaleAxis(a) => format!("Scale {} {:.1} %", ["U", "V"][(a as usize).min(1)], d.by[(a as usize).min(1)] * 100.0),
                Handle::ScalePlane(_) => format!("Scale {:.1} × {:.1} %", d.by[0] * 100.0, d.by[1] * 100.0),
            };
            self.readout(cx, d.pointer, &text);
            if self.modal {
                self.readout(cx, d.pointer + dvec2(0.0, 22.0), "X Y Z axis · click or Enter applies · Esc");
            }
        }
        self.draw_pie_menu(cx, state);
    }

    /// A drag's value by the pointer ([`readout_rect`]).
    fn readout(&mut self, cx: &mut Cx2d, pointer: DVec2, text: &str) {
        let tw = self.draw_text.prepare_single_line_run(cx, text).map(|r| r.width_in_lpxs as f64).unwrap_or(60.0);
        self.draw_tag.color = vec4(0.05, 0.06, 0.07, 0.85);
        self.draw_tag.kind = 2.0;
        let r = readout_rect(pointer, dvec2(tw + 14.0, 22.0), self.area.rect(cx));
        self.draw_tag.draw_abs(cx, r);
        self.draw_text.color = vec4(1.0, 1.0, 1.0, 1.0);
        self.draw_text.draw_abs(cx, r.pos + dvec2(7.0, 5.0), text);
    }

    fn colour(&self, h: Handle, base: [f32; 4]) -> [f32; 4] {
        if self.hover == Some(h) || self.drag.as_ref().is_some_and(|d| d.handle == h) {
            HOT
        } else {
            base
        }
    }

    /// A feature's box where its gesture puts it (its eight corners, plate mm).
    fn draw_corners(&mut self, cx: &mut Cx2d, state: &AppState, corners: &[[f64; 3]; 8]) {
        let proj = self.projector(cx, state);
        let col = [COL_BOX[0], COL_BOX[1], COL_BOX[2], 0.85];
        for (i, j) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
            if let (Some(a), Some(b)) = (proj.project(mm_to_world(corners[i])), proj.project(mm_to_world(corners[j]))) {
                self.line(cx, a, b, 1.25, col);
            }
        }
    }

    /// A feature's gizmo at its own pivot (at the pose its drag or its rebuilding edit has).
    fn draw_feature(&mut self, cx: &mut Cx2d, state: &AppState, b: &ObjectBox) {
        let pose = self.feature_pose(state, b);
        let (origin, corners) = posed(b, pose);
        let size: [f64; 3] = std::array::from_fn(|k| b.max[k] - b.min[k]);
        let Some(shapes) = self.build_shapes(cx, state, origin, origin, size, corners[7], true, Some(&b.axes)) else { return };
        self.shapes = Some(shapes.clone());
        self.mode = state.ui.gizmo;
        self.handles = state.ui.gizmo_handles;
        if pose.is_some() {
            self.draw_corners(cx, state, &corners);
        }
        let c = shapes.centre;
        let drag = self.drag.clone().filter(|d| d.feature.is_some());
        let dragging = drag.as_ref().map(|d| d.handle);
        let (base_mv, base_rt, base_sc) = groups(state.ui.gizmo, state.ui.gizmo_handles, false);
        let mv = base_mv || dragging.is_some_and(|h| is_move(h) || h == Handle::Ghost);
        let rt = base_rt || dragging.is_some_and(|h| matches!(h, Handle::Turn | Handle::Tilt(_)));
        let sc = base_sc || dragging.is_some_and(is_scale);
        if rt && dragging.is_none_or(|h| h == Handle::Turn) {
            let col = self.colour(Handle::Turn, RING);
            for w in shapes.ring.windows(2) {
                self.line(cx, w[0], w[1], 2.5, col);
            }
            self.dot(cx, shapes.ring_centre, 3.5, RING, false);
        }
        for (k, base) in [AXIS_X, AXIS_Y].into_iter().enumerate() {
            let h = Handle::Tilt(k as u8);
            if rt && dragging.is_none_or(|d| d == h) && !shapes.tilt[k].is_empty() {
                let col = self.colour(h, [base[0], base[1], base[2], 0.85]);
                for w in shapes.tilt[k].windows(2) {
                    self.line(cx, w[0], w[1], 2.0, col);
                }
            }
        }
        if sc && dragging.is_none_or(is_scale) {
            for (k, base) in [AXIS_X, AXIS_Y, AXIS_Z].into_iter().enumerate() {
                if let Some(t) = shapes.scale_axes[k] {
                    let col = self.colour(Handle::ScaleAxis(k as u8), base);
                    self.line(cx, c, t, 2.0, [col[0], col[1], col[2], 0.8]);
                    self.dot(cx, t, 5.5, col, true);
                }
            }
            if let Some(h) = shapes.scale {
                let col = self.colour(Handle::Scale, SCALE);
                self.line(cx, c, h, 1.5, [col[0], col[1], col[2], 0.6]);
                self.dot(cx, h, 7.0, col, true);
            }
        }
        if mv && dragging.is_none_or(|h| is_move(h) || h == Handle::Ghost) {
            for (tip, h, base) in [(shapes.x_tip, Handle::MoveX, AXIS_X), (shapes.y_tip, Handle::MoveY, AXIS_Y), (shapes.z_tip, Handle::MoveZ, AXIS_Z)] {
                if let Some(t) = tip {
                    let col = self.colour(h, base);
                    self.arrow(cx, c, t, col);
                }
            }
        }
        if dragging.is_none_or(|h| h == Handle::MoveFree || h == Handle::Ghost) {
            let col = self.colour(Handle::MoveFree, MOVE_FREE);
            self.dot(cx, c, 7.0, col, true);
        }
        if let Some(d) = drag {
            let text = match Self::gesture(&d) {
                PlaceGesture::Move(m) => format!("{:+.2}  {:+.2}  {:+.2} mm", m[0], m[1], m[2]),
                PlaceGesture::Turn(t) => format!("{t:+.1}°"),
                PlaceGesture::Tilt(a, t) => format!("{} {:+.1}°", ["X", "Y"][a as usize], t),
                PlaceGesture::Scale(f) => format!("{:.1} %", f * 100.0),
                PlaceGesture::ScaleAxes(_) => match d.handle {
                    Handle::ScaleAxis(a) => format!("{} {:.1} %", ["X", "Y", "Z"][a as usize], d.by[a as usize] * 100.0),
                    Handle::ScalePlane(a) => {
                        let k = if a == 0 { 1 } else { 0 };
                        format!("{} {:.1} %", ["YZ", "XZ", "XY"][a as usize], d.by[k] * 100.0)
                    }
                    _ => format!("{:.1} × {:.1} × {:.1} %", d.by[0] * 100.0, d.by[1] * 100.0, d.by[2] * 100.0),
                },
            };
            self.readout(cx, d.pointer, &text);
        }
        if self.modal && self.drag.is_some() {
            if let Some(d) = &self.drag {
                self.readout(cx, d.pointer + dvec2(0.0, 22.0), "X Y Z axis · Shift+X Y Z plane · click or Enter applies · Esc");
            }
        }
        self.draw_pie_menu(cx, state);
    }

    /// Open the radial gizmo toggle pie menu around `at` (clamped inside this pane's viewport).
    fn open_pie(&mut self, cx: &mut Cx, at: DVec2, has_extrude: bool, owner: PieOwner) {
        let centre = clamp_pie_centre(at, self.area.rect(cx));
        let frame = cx.new_next_frame();
        self.pie = Some(GizmoPie {
            centre,
            has_extrude,
            owner,
            hot: PieHit::Hub,
            multi_toggled: false,
            opened_at: None,
            progress: 0.0,
            frame,
        });
        PIE_ANCHOR.with(|c| c.set(Some((self.pane, centre))));
        PIE_OPENED_AT.with(|c| c.set(Some(std::time::Instant::now())));
        crate::ui::redraw(cx, &[ids!(part_gizmo), ids!(ai_prompt)]);
    }

    fn pie_valid(&self, state: &AppState) -> bool {
        match self.pie.map(|p| p.owner) {
            Some(PieOwner::Part3d) => Self::wanted(state).is_some(),
            Some(PieOwner::Sketch) => super::sketch::has_widget(state),
            None => false,
        }
    }

    /// Close the gizmo pie menu if open.
    pub(crate) fn close_pie(&mut self, cx: &mut Cx) {
        if self.pie.take().is_some() {
            PIE_ANCHOR.with(|c| c.set(None));
            PIE_OPENED_AT.with(|c| c.set(None));
            crate::ui::redraw(cx, &[ids!(part_gizmo), ids!(ai_prompt)]);
        }
    }

    /// Clear any highlighted mode slice while the pointer rests on the center AI button.
    pub(crate) fn set_pie_hot_hub(&mut self, cx: &mut Cx) {
        if let Some(pie) = &mut self.pie {
            if pie.hot != PieHit::Hub {
                pie.hot = PieHit::Hub;
                self.area.redraw(cx);
            }
        }
    }

    /// Intercept events while the gizmo pie menu is open (called by `FabStage` before normal view
    /// event handling, matching `FabViewPie::take_event`).
    pub(crate) fn take_pie_event(&mut self, cx: &mut Cx, event: &Event, state: &mut AppState) -> bool {
        if self.pie.is_none() {
            return false;
        }
        if !design_overlay_active(self.visible, state) || !self.pie_valid(state) {
            self.close_pie(cx);
            return false;
        }
        match event {
            Event::NextFrame(ne) => {
                if let Some(pie) = &mut self.pie {
                    if ne.set.contains(&pie.frame) {
                        let start = *pie.opened_at.get_or_insert(ne.time);
                        let t = ((ne.time - start) / PIE_ANIM_SECS).clamp(0.0, 1.0);
                        pie.progress = t;
                        if t < 1.0 {
                            pie.frame = cx.new_next_frame();
                        }
                        self.area.redraw(cx);
                    }
                }
                false
            }
            Event::MouseMove(e) => {
                if let Some(pie) = &mut self.pie {
                    let hit = pie_hit_at(pie, e.abs);
                    if hit != pie.hot {
                        pie.hot = hit;
                        self.area.redraw(cx);
                    }
                    if matches!(hit, PieHit::Hub | PieHit::Slice(_)) {
                        cx.set_cursor(MouseCursor::Hand);
                    } else {
                        cx.set_cursor(MouseCursor::Default);
                    }
                }
                e.handled.set(self.area);
                true
            }
            Event::Scroll(e) => {
                e.handled_x.set(true);
                e.handled_y.set(true);
                true
            }
            Event::Pinch(_) => true,
            Event::WindowLostFocus(_) | Event::Pause | Event::Background => {
                self.close_pie(cx);
                false
            }
            Event::KeyDown(ke) if ke.key_code == KeyCode::Escape => {
                self.close_pie(cx);
                true
            }
            Event::KeyUp(ke) if ke.key_code == KeyCode::Shift => {
                if self.pie.is_some_and(|p| p.multi_toggled) {
                    self.close_pie(cx);
                }
                false
            }
            Event::MouseDown(e) => {
                e.handled.set(self.area);
                let (hit, has_extrude) = self.pie.as_ref().map_or((PieHit::Outside, false), |pie| (pie_hit_at(pie, e.abs), pie.has_extrude));
                if e.button.is_primary() {
                    if pie_recently_opened() && !e.modifiers.shift && matches!(hit, PieHit::Hub) {
                        if let Some((k, from_3d)) = super::sketch::selected_or_active_text_key(state) {
                            self.close_pie(cx);
                            super::sketch::begin_text_edit(cx, state, k, self.pane, from_3d);
                            return true;
                        }
                    }
                    if let PieHit::Slice(slice) = hit {
                        super::sketch::clear_inset_extrude_focus();
                        if e.modifiers.shift {
                            slice.toggle(state, has_extrude);
                            if let Some(pie) = &mut self.pie {
                                pie.multi_toggled = true;
                            }
                        } else {
                            slice.select_only(state);
                            self.close_pie(cx);
                        }
                        crate::ui::redraw(cx, &[ids!(part_gizmo), ids!(viewport), ids!(tool_overlay), ids!(ai_prompt)]);
                        return true;
                    }
                }
                self.close_pie(cx);
                true
            }
            _ => false,
        }
    }

    /// Draw the radial gizmo toggle pie menu when open (subtle ring + hovered spoke + center hub + toggle pills).
    fn draw_pie_menu(&mut self, cx: &mut Cx2d, state: &AppState) {
        let Some(mut pie) = self.pie else { return };
        let view = self.area.rect(cx);
        pie.centre = clamp_pie_centre(pie.centre, view);
        self.pie = Some(pie);
        PIE_ANCHOR.with(|c| c.set(Some((self.pane, pie.centre))));
        let has_ai_center = super::ai_prompt::available_for(state);

        let eased = if pie.opened_at.is_none() && pie.progress == 0.0 {
            1.0
        } else {
            pie_ease_out_back(pie.progress)
        };
        let scale = 0.40 + 0.60 * eased;
        let radius = PIE_RADIUS * scale;
        let fade = if pie.opened_at.is_none() && pie.progress == 0.0 {
            1.0
        } else {
            (pie.progress * 2.2).clamp(0.0, 1.0)
        } as f32;

        // Subtle radial guide ring around the pie center.
        let ring_col = [1.0, 1.0, 1.0, 0.14 * fade];
        let segs = 40;
        let mut prev = pie.centre + dvec2(radius, 0.0);
        for i in 1..=segs {
            let a = i as f64 / segs as f64 * std::f64::consts::TAU;
            let next = pie.centre + dvec2(radius * a.cos(), radius * a.sin());
            self.line(cx, prev, next, 1.0, ring_col);
            prev = next;
        }

        // Tactile radial spoke from the center button/hub edge toward the hovered slice pill.
        if let PieHit::Slice(slice) = pie.hot {
            let dir = slice.dir();
            let inner = if has_ai_center {
                if dir.x.abs() > 0.5 { 29.0 } else { 16.0 }
            } else {
                PIE_HUB_R + 1.0
            };
            let outer = if dir.x.abs() > 0.5 {
                (radius - PIE_PILL.x * 0.5 - 1.0).max(inner + 1.0)
            } else {
                (radius - PIE_PILL.y * 0.5 - 1.0).max(inner + 1.0)
            };
            let a = pie.centre + dir * inner;
            let b = pie.centre + dir * outer;
            self.line(cx, a, b, 2.0, [0.24, 0.58, 1.0, 0.85 * fade]);
        }

        // Fallback center hub circle when no AI center button is available for this state.
        if !has_ai_center {
            self.draw_pie.hub = 1.0;
            self.draw_pie.active = 0.0;
            self.draw_pie.hot = if pie.hot == PieHit::Hub { 1.0 } else { 0.0 };
            self.draw_pie.fade = fade;
            self.draw_pie.dot_x = 0.0;
            self.draw_pie.badge = vec4(1.0, 1.0, 1.0, 1.0);
            self.draw_pie.draw_abs(cx, Rect {
                pos: pie.centre - DVec2::all(PIE_HUB_R),
                size: DVec2::all(PIE_HUB_R * 2.0),
            });
        }

        // Toggle pills around the hub (North = Move, East = Rotate, West = Scale, South = Extrude when available).
        let slices = PieSlice::all(pie.has_extrude);
        let mut label_draws: Vec<(DVec2, &'static str, Vec4f)> = Vec::with_capacity(slices.len());
        for &slice in slices {
            let on = slice.is_on(state.ui.gizmo, state.ui.gizmo_handles, pie.has_extrude)
                || (pie.owner == PieOwner::Sketch
                    && slice == PieSlice::Extrude
                    && pie.has_extrude
                    && super::sketch::inset_extrude_focus());
            let hot = pie.hot == PieHit::Slice(slice);
            let rect = pie_pill_rect(pie.centre, slice, radius);
            let label = slice.label();
            let tw = self.draw_text.prepare_single_line_run(cx, label).map(|r| r.width_in_lpxs as f64).unwrap_or(40.0);
            // Optically center `[dot (7px) + gap (7px) + label]` inside the pill.
            let content_w = 7.0 + 7.0 + tw;
            let dot_cx = ((rect.size.x - content_w) * 0.5).max(10.0) + 3.5;
            let text_x = rect.pos.x + dot_cx + 3.5 + 7.0;
            let text_y = rect.pos.y + (rect.size.y - 12.0) * 0.5;

            self.draw_pie.hub = 0.0;
            self.draw_pie.active = if on { 1.0 } else { 0.0 };
            self.draw_pie.hot = if hot { 1.0 } else { 0.0 };
            self.draw_pie.fade = fade;
            self.draw_pie.dot_x = dot_cx as f32;
            self.draw_pie.badge = slice.badge();
            self.draw_pie.draw_abs(cx, rect);

            let ink = if on {
                vec4(1.0, 1.0, 1.0, fade)
            } else if hot {
                vec4(0.96, 0.98, 1.0, fade)
            } else {
                vec4(0.84, 0.87, 0.92, fade)
            };
            label_draws.push((dvec2(text_x, text_y), label, ink));
        }
        for (pos, label, ink) in label_draws {
            self.draw_text.color = ink;
            self.draw_text.draw_abs(cx, pos, label);
        }
        self.draw_text.color = vec4(1.0, 1.0, 1.0, 1.0);
    }
}

impl FabPartGizmo {
    /// True while a transform gizmo handle is hovered, dragged, pressed, pie menu open, or in modal G/R/S mode.
    pub(crate) fn is_hovered_or_dragging(&self) -> bool {
        self.hover.is_some() || self.drag.is_some() || self.center_press.is_some() || self.pie.is_some() || self.modal
    }

    /// True if the transform gizmo is active or has a handle directly under `pos`.
    pub(crate) fn is_busy_at(&self, cx: &Cx, state: &AppState, pos: DVec2) -> bool {
        self.is_hovered_or_dragging() || self.handle_at(cx, state, pos).is_some()
    }

    pub(crate) fn handle_viewport_input(&mut self, cx: &mut Cx, input: &ViewportInput, state: &AppState) {
        if !design_overlay_active(self.visible, state) { return; }
        if self.drag.is_some() || self.center_press.is_some() || self.pie.is_some() { return; }
        let hover = match input.kind {
            ViewportInputKind::PointerMove { pos, buttons: 0, .. } => {
                if super::array::active() || super::sketch::handle_busy() || super::sketch::extrude_handle_at(state, input.rect, self.pane, pos) || super::merge::handle_busy() || super::merge::handle_at(state, input.rect, self.pane, pos) {
                    None
                } else {
                    self.handle_at(cx, state, pos)
                }
            }
            ViewportInputKind::HoverOut => None,
            _ => return,
        };
        if hover != self.hover {
            self.hover = hover;
            self.draw_prim.redraw(cx);
        }
        if hover.is_some() { cx.set_cursor(MouseCursor::Hand); }
    }
}

impl WidgetNode for FabPartGizmo {
    fn widget_uid(&self) -> WidgetUid { self.uid }
    fn walk(&mut self, _cx: &mut Cx) -> Walk { self.walk }
    fn area(&self) -> Area { self.draw_prim.area() }
    fn redraw(&mut self, cx: &mut Cx) { self.area.redraw(cx); }
    fn layer_areas(&self) -> Vec<(&'static str, Area)> {
        vec![
            ("draw_prim", self.draw_prim.area()),
            ("draw_pie", self.draw_pie.area()),
            ("draw_text", self.draw_text.area()),
            ("draw_tag", self.draw_tag.area()),
        ]
    }

    fn visible(&self) -> bool { self.visible }

    fn set_visible(&mut self, cx: &mut Cx, visible: bool) {
        if self.visible == visible { return; }
        self.visible = visible;
        if !visible {
            if self.modal {
                self.modal = false;
                MODAL.store(false, std::sync::atomic::Ordering::Relaxed);
            }
            if let Some(drag) = self.drag.take().filter(|d| d.sent.is_some()) {
                cx.action(ParamAction::Cancel { object: drag.object });
            }
            self.center_press = None;
            self.close_pie(cx);
            self.settling = None;
            self.shapes = None;
            self.hover = None;
        }
        self.redraw(cx);
    }
}

impl Widget for FabPartGizmo {
    /// The handles on screen, so a test, an automation client or a screen
    /// reader finds them (they are direct-manipulation; the Part panel's
    /// fields are the keyboard path to the same edits).
    fn semantics_parts(&self, _cx: &Cx, out: &mut Vec<(u64, Option<u64>, a11y_tree::Node)>) {
        if !self.visible { return; }
        let Some(s) = &self.shapes else { return };
        // Drag-only handles use Role::Generic until a keyed value would let them use Slider with SET_VALUE.
        let mut push = |key: u64, name: &str, at: DVec2, r: f64| {
            let mut node = a11y_tree::Node {
                role: a11y_tree::Role::Generic,
                bounds: makepad_platform::a11y::semantic_rect(Rect { pos: at - dvec2(r, r), size: dvec2(r * 2.0, r * 2.0) }),
                ..Default::default()
            };
            makepad_platform::a11y::set_string(&mut node.name, name);
            out.push((key, None, node));
        };
        let (mv, rt, sc) = groups(self.mode, self.handles, s.is_face);
        let ex = s.is_face && self.handles.extrude;
        {
            if ex {
                if let Some(et) = s.extrude_tip {
                    push(10, "Extrude face", et, 8.0);
                }
            }
            push(1, if mv { "Move freely" } else { "Gizmo options" }, s.centre, 8.0);
            if mv {
                if let Some(t) = s.x_tip {
                    push(2, "Move along X", s.centre + (t - s.centre) * 0.7, 6.0);
                }
                if let Some(t) = s.y_tip {
                    push(3, "Move along Y", s.centre + (t - s.centre) * 0.7, 6.0);
                }
                if let Some(t) = s.z_tip {
                    push(6, "Move along Z", s.centre + (t - s.centre) * 0.7, 6.0);
                }
            }
            if rt {
                if let Some(p) = s.ring.first() {
                    push(4, "Turn", *p, 6.0);
                }
            }
            if sc {
                if let Some(h) = s.scale {
                    push(5, "Scale", h, 8.0);
                }
                for (k, name) in ["Scale along X", "Scale along Y", "Scale along Z"].into_iter().enumerate() {
                    if let Some(t) = s.scale_axes[k] {
                        push(7 + k as u64, name, t, 6.0);
                    }
                }
            }
            if let Some(pie) = &self.pie {
                for (idx, &slice) in PieSlice::all(pie.has_extrude).iter().enumerate() {
                    let rect = pie_pill_rect(pie.centre, slice, PIE_RADIUS);
                    let mut node = a11y_tree::Node {
                        role: a11y_tree::Role::Button,
                        bounds: makepad_platform::a11y::semantic_rect(rect),
                        ..Default::default()
                    };
                    makepad_platform::a11y::set_string(&mut node.name, slice.label());
                    out.push((20 + idx as u64, None, node));
                }
            }
        }
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let Some(state) = scope.data.get_mut::<AppState>() else { return };
        if !design_overlay_active(self.visible, state) {
            self.center_press = None;
            self.close_pie(cx);
            return;
        }
        if let Event::MouseMove(e) = event {
            if self.area.rect(cx).contains(e.abs) {
                self.last_mouse = Some(e.abs);
            }
        }
        let target = Self::wanted(state);
        // Handle requests from the 2D sketch gizmo center to open the shared pie menu.
        if let Event::Actions(actions) = event {
            for req in actions.iter().filter_map(|a| a.downcast_ref::<GizmoPieRequest>()).copied().collect::<Vec<_>>() {
                if req.pane == self.pane {
                    self.open_pie(cx, req.at, req.has_extrude, PieOwner::Sketch);
                }
            }
        }
        // a key's change: started, kept to an axis or a plane, applied or put back
        let mut keyed: Option<Step> = None;
        if let Event::Actions(actions) = event {
            for m in actions.iter().filter_map(|a| a.downcast_ref::<GizmoModal>()).copied().collect::<Vec<_>>() {
                if let Some(step) = self.modal_key(cx, state, target.as_ref(), m) {
                    self.close_pie(cx);
                    keyed = Some(step);
                }
            }
        }
        if target.is_none() && self.drag.is_none() && self.center_press.is_none() {
            self.hover = None;
            if !self.pie_valid(state) {
                self.close_pie(cx);
            }
            return;
        }
        if let Some(step) = keyed.or_else(|| self.modal_event(cx, event)) {
            self.step(cx, state, target, step);
            return;
        }
        // Hover stays the view's; only a drag or center press of ours follows the pointer.
        if matches!(event, Event::MouseMove(_)) && self.drag.is_none() && self.center_press.is_none() {
            return;
        }
        // A plain left press on a handle is ours; any other press (the other buttons, Cmd/Ctrl's
        // dolly) goes on to the view.
        if let Event::MouseDown(fe) = event {
            if !fe.button.is_primary()
                || fe.modifiers.control
                || fe.modifiers.logo
                || super::array::handle_at(state, self.area.rect(cx), self.pane, fe.abs)
                || super::sketch::extrude_handle_at(state, self.area.rect(cx), self.pane, fe.abs)
                || super::merge::handle_at(state, self.area.rect(cx), self.pane, fe.abs)
                || self.handle_at(cx, state, fe.abs).is_none()
            {
                return;
            }
        }
        if let Event::TouchUpdate(e) = event {
            if self.drag.is_none()
                && self.center_press.is_none()
                && (!e.touches.iter().any(|t| self.handle_at(cx, state, t.abs).is_some())
                    || e.touches.iter().any(|t| super::array::handle_at(state, self.area.rect(cx), self.pane, t.abs) || super::sketch::extrude_handle_at(state, self.area.rect(cx), self.pane, t.abs) || super::merge::handle_at(state, self.area.rect(cx), self.pane, t.abs)))
            {
                return;
            }
        }
        let ev = |abs: DVec2, modifiers: KeyModifiers, cancelled: bool| Ev { abs, modifiers, cancelled, forced: None };
        let step = match event.hits(cx, self.area) {
            Hit::FingerDown(fe) if fe.device.is_primary_hit() => Step::Down(ev(fe.abs, fe.modifiers, false)),
            Hit::FingerMove(fe) => Step::Move(ev(fe.abs, fe.modifiers, false)),
            Hit::FingerUp(fe) => Step::Up(ev(fe.abs, fe.modifiers, fe.cancelled)),
            _ => return,
        };
        self.step(cx, state, target, step);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.draw_gizmo(cx, scope, walk)
    }
}

impl FabPartGizmo {
    /// A key's change: G, R or S starts it at the pointer (the selected part's, not a feature's);
    /// an axis key starts it again kept to that axis or the plane across it; Enter or Escape
    /// ends it.
    fn modal_key(&mut self, cx: &mut Cx, state: &mut AppState, target: Option<&Target>, m: GizmoModal) -> Option<Step> {
        let at = |s: &Self| s.last_mouse.or_else(|| s.shapes.as_ref().map(|sh| sh.centre + dvec2(60.0, -40.0)));
        let ev = |abs: DVec2, forced: Option<Handle>, cancelled: bool| Ev { abs, modifiers: KeyModifiers::default(), cancelled, forced };
        match m {
            GizmoModal::Start(kind) => {
                let _t = target?;
                if self.drag.is_some() {
                    return None;
                }
                let h = [Handle::MoveFree, Handle::Turn, Handle::Scale][kind.min(2) as usize];
                self.modal = true;
                MODAL.store(true, std::sync::atomic::Ordering::Relaxed);
                Some(Step::Down(ev(at(self)?, Some(h), false)))
            }
            GizmoModal::Axis { axis, plane } => {
                let d = self.drag.clone().filter(|_| self.modal)?;
                let is_feature = d.feature.is_some();
                let is_face = d.face.is_some();
                let h = match (d.handle, axis, plane) {
                    (h, ..) if is_move(h) => match (axis, plane) {
                        (0, false) | (1, true) => Handle::MoveX,
                        (1, false) | (0, true) => Handle::MoveY,
                        (2, false) if is_feature || is_face || state.modeling() => Handle::MoveZ,
                        _ => Handle::MoveFree,
                    },
                    (Handle::Turn | Handle::Tilt(_), 0 | 1, _) => Handle::Tilt(axis),
                    (Handle::Turn | Handle::Tilt(_), ..) => Handle::Turn,
                    (h, ..) if is_scale(h) => {
                        if is_face {
                            if axis < 2 { Handle::ScaleAxis(axis) } else { Handle::Scale }
                        } else if plane {
                            Handle::ScalePlane(axis)
                        } else {
                            Handle::ScaleAxis(axis)
                        }
                    }
                    _ => return None,
                };
                // (pressed again: free again)
                let h = if h == d.handle && h != Handle::Turn { match h { Handle::Tilt(_) => Handle::Turn, x if is_scale(x) => Handle::Scale, _ => Handle::MoveFree } } else { h };
                // started again from where it began, with the new handle, then to the pointer
                self.cancel_drag(cx, state);
                self.step(cx, state, target.cloned(), Step::Down(ev(d.start_screen, Some(h), false)));
                Some(Step::Move(ev(d.pointer, None, false)))
            }
            GizmoModal::Finish(apply) => {
                self.drag.as_ref().filter(|_| self.modal)?;
                Some(Step::Up(ev(self.last_mouse.unwrap_or_default(), None, !apply)))
            }
        }
    }

    /// The pointer's events while a key's change is under way: a move follows it; a press
    /// applies it (a right press puts it back), and the view does not see the press.
    fn modal_event(&mut self, cx: &mut Cx, event: &Event) -> Option<Step> {
        if !self.modal || self.drag.is_none() {
            return None;
        }
        let ev = |abs: DVec2, modifiers: KeyModifiers, cancelled: bool| Ev { abs, modifiers, cancelled, forced: None };
        match event {
            Event::MouseMove(e) => Some(Step::Move(ev(e.abs, e.modifiers, false))),
            Event::MouseDown(e) => {
                let back = e.button.contains(MouseButton::SECONDARY);
                let _ = event.hits(cx, self.area);
                e.handled.set(self.area);
                Some(Step::Up(ev(e.abs, e.modifiers, back)))
            }
            _ => None,
        }
    }

    /// A drag ended where it began: the part back where it was, nothing sent.
    fn cancel_drag(&mut self, cx: &mut Cx, state: &mut AppState) {
        let Some(drag) = self.drag.take() else { return };
        if drag.feature.is_none() && drag.face.is_none() {
            let element = state.plate.parts.get(drag.part).and_then(|p| p.element);
            let base = (drag.base != POSE_IDENTITY).then_some(drag.base);
            state.scene_state.set_nudge(element.zip(base));
        }
        crate::ui::redraw(cx, &[ids!(viewport), ids!(part_gizmo), ids!(tool_overlay)]);
    }

    fn step(&mut self, cx: &mut Cx, state: &mut AppState, target: Option<Target>, step: Step) {
        if matches!(step, Step::Up(_)) && self.modal {
            self.modal = false;
            MODAL.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        // Pending center press: drag past threshold begins `Handle::MoveFree` (when Move is on),
        // while a clean release within threshold opens the gizmo toggle pie menu.
        if let Some(cp) = self.center_press {
            match step {
                Step::Move(fe) => {
                    if cp.can_move_free && (fe.abs - cp.start).length() >= CENTER_DRAG_THRESHOLD {
                        self.center_press = None;
                        let start_ev = Ev { abs: cp.start, modifiers: cp.modifiers, cancelled: false, forced: Some(Handle::MoveFree) };
                        self.step(cx, state, target.clone(), Step::Down(start_ev));
                        self.step(cx, state, target, Step::Move(fe));
                    }
                    return;
                }
                Step::Up(fe) => {
                    self.center_press = None;
                    let limit = if cp.can_move_free { CENTER_DRAG_THRESHOLD } else { 14.0 };
                    if !fe.cancelled && (fe.abs - cp.start).length() < limit {
                        let centre = self.shapes.as_ref().map_or(fe.abs, |s| s.centre);
                        self.open_pie(cx, centre, cp.is_face, PieOwner::Part3d);
                    }
                    return;
                }
                Step::Down(_) => {
                    self.center_press = None;
                }
            }
        }
        match step {
            Step::Down(fe) => {
                let Some(handle) = fe.forced.or_else(|| self.handle_at(cx, state, fe.abs)) else { return };
                let Some(Target { part: i, feature, face }) = target else { return };
                if handle == Handle::MoveFree && fe.forced.is_none() {
                    let (mv, _, _) = groups(state.ui.gizmo, state.ui.gizmo_handles, face.is_some());
                    self.center_press = Some(CenterPress {
                        start: fe.abs,
                        modifiers: fe.modifiers,
                        can_move_free: mv,
                        is_face: face.is_some(),
                    });
                    return;
                }
                let Some(rest) = state.plate.parts.get(i) else { return };
                let centre = self.shapes.as_ref().map_or(fe.abs, |s| s.centre);
                let along = match (handle, &self.shapes) {
                    (Handle::ScaleAxis(k), Some(s)) => s.scale_axes[k as usize].map_or(dvec2(1.0, 0.0), |t| {
                        let d = t - centre;
                        d / d.length().max(1e-9)
                    }),
                    _ => dvec2(1.0, 0.0),
                };
                if let Some(face) = face {
                    let ray = self.projector(cx, state).ray(fe.abs);
                    let [u, v, n] = face.frame;
                    let o = face.origin;
                    let face_anchor = if handle == Handle::Extrude {
                        self.build_face_shapes(cx, state, &face, [0.0; 3], 0.0)
                            .map_or(o, |(_, ex_anchor)| ex_anchor)
                    } else {
                        o
                    };
                    let start_plate = ray_plane_uv(&ray, o, u, v, n).unwrap_or([0.0, 0.0]);
                    let start_z = match handle {
                        Handle::Extrude | Handle::MoveZ => ray_axis_t(&ray, face_anchor, n).unwrap_or(0.0),
                        Handle::MoveX => ray_axis_t(&ray, o, u).unwrap_or(0.0),
                        Handle::MoveY => ray_axis_t(&ray, o, v).unwrap_or(0.0),
                        _ => 0.0,
                    };
                    let prev_angle = match handle {
                        Handle::Turn => ray_ring_angle(&ray, o, u, v, n).unwrap_or(0.0),
                        Handle::Tilt(0) => {
                            let Some(t) = ray_ring_angle(&ray, o, v, n, u) else { return };
                            t
                        }
                        Handle::Tilt(_) => {
                            let Some(t) = ray_ring_angle(&ray, o, n, u, v) else { return };
                            t
                        }
                        _ => 0.0,
                    };
                    let fine = match handle {
                        Handle::Scale | Handle::ScaleAxis(_) | Handle::ScalePlane(_) => [Fine::new(1.0); 3],
                        _ => [Fine::new(0.0); 3],
                    };
                    let face_size = [face.half_uv[0] * 2.0, face.half_uv[1] * 2.0, 0.0];
                    self.settling = None;
                    self.drag = Some(Drag {
                        handle,
                        part: i,
                        object: face.object.clone(),
                        feature: None,
                        face: Some(face),
                        face_anchor,
                        extrude_by: 0.0,
                        start_plate,
                        start_screen: fe.abs,
                        start_z,
                        base: POSE_IDENTITY,
                        pivot: o,
                        start_min_z: o[2],
                        origin: o,
                        dropped: false,
                        rotate: 0.0,
                        scale: [1.0; 3],
                        start_size: face_size,
                        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                        centre,
                        along,
                        offset: [0.0; 3],
                        turn: 0.0,
                        by: [1.0; 3],
                        prev_angle,
                        accum_angle: 0.0,
                        fine,
                        pointer: fe.abs,
                        sent: None,
                    });
                    crate::ui::redraw(cx, &[ids!(part_gizmo), ids!(tool_overlay)]);
                    return;
                }
                if let Some(b) = feature {
                    // A feature: about its own pivot, from the box it has now.
                    let o = b.pivot();
                    let start_plate = self.plate_at(cx, state, fe.abs, o[2]).unwrap_or([o[0], o[1]]);
                    let start_z = if let Handle::Tilt(a) = handle {
                        let Some(t) = tilt_angle(&self.projector(cx, state).ray(fe.abs), o, a) else { return };
                        t
                    } else {
                        self.height_at(cx, state, fe.abs, o).unwrap_or(o[2])
                    };
                    let prev_angle = match handle {
                        Handle::Turn => (start_plate[1] - o[1]).atan2(start_plate[0] - o[0]).to_degrees(),
                        Handle::Tilt(_) => start_z,
                        _ => 0.0,
                    };
                    let axes = b.axes;
                    let box_size = [
                        (b.max[0] - b.min[0]).abs(),
                        (b.max[1] - b.min[1]).abs(),
                        (b.max[2] - b.min[2]).abs(),
                    ];
                    self.settling = None;
                    self.drag = Some(Drag {
                        handle,
                        part: i,
                        object: rest.object.clone(),
                        start_plate,
                        start_screen: fe.abs,
                        start_z,
                        feature: Some(b),
                        face: None,
                        face_anchor: [0.0; 3],
                        extrude_by: 0.0,
                        base: POSE_IDENTITY,
                        pivot: o,
                        start_min_z: o[2],
                        origin: o,
                        dropped: false,
                        rotate: 0.0,
                        scale: [1.0; 3],
                        start_size: box_size,
                        axes,
                        centre,
                        along,
                        offset: [0.0; 3],
                        turn: 0.0,
                        by: [1.0; 3],
                        prev_angle,
                        accum_angle: 0.0,
                        // each value from where it is: the pivot, no turn, a factor of 1
                        fine: match handle {
                            Handle::Turn | Handle::Tilt(_) => [Fine::new(0.0); 3],
                            Handle::Scale | Handle::ScaleAxis(_) | Handle::ScalePlane(_) => [Fine::new(1.0); 3],
                            _ => [Fine::new(o[0]), Fine::new(o[1]), Fine::new(o[2])],
                        },
                        pointer: fe.abs,
                        sent: None,
                    });
                    return;
                }
                let base = state.scene_state.nudge_of(rest.element);
                let part = shown_part(state, rest);
                let (live_base, live_mid) = live_pivot(state, rest, part.size()[2]);
                let mut o = live_base;
                let start_min_z = live_base[2];
                // Rotation rings (Turn about Z, Tilt about X/Y) all share `live_mid` so the blue
                // ring aligns with the red and green rings and tracks clicks in its own plane;
                // a Z move runs along the vertical through `live_base` (allowed below 0 in Design).
                if matches!(handle, Handle::Turn | Handle::Tilt(_)) {
                    o = live_mid;
                }
                let start_plate = self.plate_at(cx, state, fe.abs, o[2]).unwrap_or([o[0], o[1]]);
                let mut start_z = 0.0;
                if handle == Handle::MoveZ {
                    start_z = self.height_at(cx, state, fe.abs, o).unwrap_or(o[2]);
                } else if let Handle::Tilt(a) = handle {
                    let Some(t) = tilt_angle(&self.projector(cx, state).ray(fe.abs), o, a) else { return };
                    start_z = t;
                }
                let prev_angle = match handle {
                    Handle::Turn => (start_plate[1] - o[1]).atan2(start_plate[0] - o[0]).to_degrees(),
                    Handle::Tilt(_) => start_z,
                    _ => 0.0,
                };
                // each value from where it is: the origin, the turn, the scale (by axis)
                let fine = match handle {
                    Handle::Turn => [Fine::new(part.rotate); 3],
                    Handle::Tilt(_) => [Fine::new(0.0); 3],
                    Handle::Scale => [Fine::new(part.scale[0]); 3],
                    Handle::ScaleAxis(_) | Handle::ScalePlane(_) => part.scale.map(Fine::new),
                    _ => [Fine::new(part.origin[0]), Fine::new(part.origin[1]), Fine::new(o[2])],
                };
                let axes = part_axes(part.turn);
                let start_size = part_local_extents(state, rest, axes, &base);
                self.drag = Some(Drag {
                    handle,
                    part: i,
                    object: part.object.clone(),
                    feature: None,
                    face: None,
                    face_anchor: [0.0; 3],
                    extrude_by: 0.0,
                    start_plate,
                    start_screen: fe.abs,
                    start_z,
                    base,
                    pivot: o,
                    start_min_z,
                    origin: part.origin,
                    dropped: part.dropped,
                    rotate: part.rotate,
                    scale: part.scale,
                    start_size,
                    axes,
                    centre,
                    along,
                    offset: [0.0; 3],
                    turn: 0.0,
                    by: [1.0; 3],
                    prev_angle,
                    accum_angle: 0.0,
                    fine,
                    pointer: fe.abs,
                    sent: None,
                });
            }
            Step::Move(fe) if self.drag.as_ref().is_some_and(|d| d.face.is_some()) => {
                let Some(mut drag) = self.drag.clone() else { return };
                let Some(face) = drag.face.clone() else { return };
                let [u, v, n] = face.frame;
                let o = face.origin;
                drag.pointer = fe.abs;
                let mods = &fe.modifiers;
                let ray = self.projector(cx, state).ray(fe.abs);
                match drag.handle {
                    Handle::Extrude => {
                        if let Some(t) = ray_axis_t(&ray, drag.face_anchor, n) {
                            drag.extrude_by = drag.fine[2].value(t - drag.start_z, mods, SNAP_MM);
                        }
                    }
                    Handle::MoveX => {
                        if let Some(t) = ray_axis_t(&ray, o, u) {
                            let d = drag.fine[0].value(t - drag.start_z, mods, SNAP_MM);
                            drag.offset = scale3(u, d);
                        }
                    }
                    Handle::MoveY => {
                        if let Some(t) = ray_axis_t(&ray, o, v) {
                            let d = drag.fine[1].value(t - drag.start_z, mods, SNAP_MM);
                            drag.offset = scale3(v, d);
                        }
                    }
                    Handle::MoveZ => {
                        if let Some(t) = ray_axis_t(&ray, o, n) {
                            let d = drag.fine[2].value(t - drag.start_z, mods, SNAP_MM);
                            drag.offset = scale3(n, d);
                        }
                    }
                    Handle::MoveFree | Handle::Ghost => {
                        if let Some(uv) = ray_plane_uv(&ray, o, u, v, n) {
                            let du = drag.fine[0].value(uv[0] - drag.start_plate[0], mods, SNAP_MM);
                            let dv = drag.fine[1].value(uv[1] - drag.start_plate[1], mods, SNAP_MM);
                            drag.offset = add3(scale3(u, du), scale3(v, dv));
                        }
                    }
                    Handle::Turn => {
                        if let Some(ang) = ray_ring_angle(&ray, o, u, v, n) {
                            drag.accum_angle += angle_delta_deg(drag.prev_angle, ang);
                            drag.prev_angle = ang;
                            drag.turn = drag.fine[0].value(drag.accum_angle, mods, SNAP_DEG);
                        }
                    }
                    Handle::Tilt(a) => {
                        let ang = if a == 0 {
                            ray_ring_angle(&ray, o, v, n, u)
                        } else {
                            ray_ring_angle(&ray, o, n, u, v)
                        };
                        if let Some(ang) = ang {
                            drag.accum_angle += angle_delta_deg(drag.prev_angle, ang);
                            drag.prev_angle = ang;
                            drag.turn = drag.fine[0].value(drag.accum_angle, mods, SNAP_DEG).clamp(-80.0, 80.0);
                        }
                    }
                    Handle::Scale | Handle::ScalePlane(_) => {
                        let d0 = (drag.start_screen - drag.centre).length().max(4.0);
                        let f = ((fe.abs - drag.centre).length() / d0).clamp(0.05, 20.0);
                        let s = drag.fine[0].value(f, mods, SNAP_SCALE).clamp(0.05, 20.0);
                        drag.by = [s, s, 1.0];
                    }
                    Handle::ScaleAxis(a) => {
                        let a = (a as usize).min(1);
                        let along = |p: DVec2| (p.x - drag.centre.x) * drag.along.x + (p.y - drag.centre.y) * drag.along.y;
                        let f = if self.modal {
                            ((fe.abs - drag.centre).length() / (drag.start_screen - drag.centre).length().max(4.0)).clamp(0.05, 20.0)
                        } else {
                            (along(fe.abs) / along(drag.start_screen).max(4.0)).clamp(0.05, 20.0)
                        };
                        let raw_by = drag.fine[a].value(f, mods, SNAP_SCALE).clamp(0.05, 20.0);
                        drag.by[a] = snap_balanced_axis_factor(a, raw_by, drag.start_size, drag.scale, mods.shift);
                    }
                }
                self.drag = Some(drag);
                crate::ui::redraw(cx, &[ids!(part_gizmo), ids!(tool_overlay)]);
            }
            Step::Up(fe) if self.drag.as_ref().is_some_and(|d| d.face.is_some()) => {
                let Some(drag) = self.drag.take() else { return };
                let Some(face) = drag.face else { return };
                if !fe.cancelled {
                    let op = match drag.handle {
                        Handle::Extrude => (drag.extrude_by.abs() > 1e-3).then_some(FaceTransformOp::Extrude { by: drag.extrude_by }),
                        Handle::MoveX | Handle::MoveY | Handle::MoveZ | Handle::MoveFree | Handle::Ghost => {
                            (dot3(drag.offset, drag.offset).sqrt() > 1e-3).then_some(FaceTransformOp::Move { delta: drag.offset })
                        }
                        Handle::Turn => (drag.turn.abs() > 0.05).then_some(FaceTransformOp::Rotate { axis: face.frame[2], deg: drag.turn }),
                        Handle::Tilt(0) => (drag.turn.abs() > 0.05).then_some(FaceTransformOp::Rotate { axis: face.frame[0], deg: drag.turn }),
                        Handle::Tilt(_) => (drag.turn.abs() > 0.05).then_some(FaceTransformOp::Rotate { axis: face.frame[1], deg: drag.turn }),
                        Handle::Scale | Handle::ScaleAxis(_) | Handle::ScalePlane(_) => {
                            ((drag.by[0] - 1.0).abs() > 1e-3 || (drag.by[1] - 1.0).abs() > 1e-3)
                                .then_some(FaceTransformOp::Scale { factors: [drag.by[0], drag.by[1]] })
                        }
                    };
                    if let Some(op) = op {
                        cx.action(PartAction::FaceTransform {
                            object: face.object,
                            picks: face.picks,
                            label: face.label,
                            origin: face.origin,
                            frame: face.frame,
                            op,
                        });
                    }
                }
                crate::ui::redraw(cx, &[ids!(viewport), ids!(part_gizmo), ids!(shape_handles), ids!(tool_overlay)]);
            }
            Step::Move(fe) if self.drag.as_ref().is_some_and(|d| d.feature.is_some()) => {
                let Some(mut drag) = self.drag.clone() else { return };
                let Some(f) = drag.feature.clone() else { return };
                let o = drag.pivot;
                drag.pointer = fe.abs;
                let mods = &fe.modifiers;
                match drag.handle {
                    Handle::MoveX | Handle::MoveY | Handle::MoveFree | Handle::Ghost | Handle::Extrude => {
                        if let Some(p) = self.plate_at(cx, state, fe.abs, o[2]) {
                            let d = [p[0] - drag.start_plate[0], p[1] - drag.start_plate[1]];
                            // where its pivot goes along each axis the handle moves, fine and snapped
                            let x = if drag.handle == Handle::MoveY { 0.0 } else { drag.fine[0].value(o[0] + d[0], mods, SNAP_MM) - o[0] };
                            let y = if drag.handle == Handle::MoveX { 0.0 } else { drag.fine[1].value(o[1] + d[1], mods, SNAP_MM) - o[1] };
                            drag.offset = [x, y, 0.0];
                        }
                    }
                    Handle::MoveZ => {
                        if let Some(h) = self.height_at(cx, state, fe.abs, o) {
                            drag.offset = [0.0, 0.0, drag.fine[2].value(o[2] + h - drag.start_z, mods, SNAP_MM) - o[2]];
                        }
                    }
                    Handle::Tilt(a) => {
                        if let Some(t) = tilt_angle(&self.projector(cx, state).ray(fe.abs), o, a) {
                            drag.accum_angle += angle_delta_deg(drag.prev_angle, t);
                            drag.prev_angle = t;
                            drag.turn = drag.fine[0].value(drag.accum_angle, mods, SNAP_DEG);
                        }
                    }
                    Handle::Turn => {
                        if let Some(b) = self.plate_at(cx, state, fe.abs, o[2]) {
                            let dx = b[0] - o[0];
                            let dy = b[1] - o[1];
                            if dx.hypot(dy) > 1e-3 {
                                let ang = dy.atan2(dx).to_degrees();
                                drag.accum_angle += angle_delta_deg(drag.prev_angle, ang);
                                drag.prev_angle = ang;
                            }
                            drag.turn = drag.fine[0].value(drag.accum_angle, mods, SNAP_DEG);
                        }
                    }
                    Handle::Scale => {
                        let d0 = (drag.start_screen - drag.centre).length().max(4.0);
                        let f = ((fe.abs - drag.centre).length() / d0).clamp(0.05, 20.0);
                        drag.by = [drag.fine[0].value(f, mods, SNAP_SCALE).clamp(0.05, 20.0); 3];
                    }
                    Handle::ScalePlane(a) => {
                        let d0 = (drag.start_screen - drag.centre).length().max(4.0);
                        let f = ((fe.abs - drag.centre).length() / d0).clamp(0.05, 20.0);
                        for k in (0..3).filter(|k| *k != a as usize) {
                            let raw_by = drag.fine[k].value(f, mods, SNAP_SCALE).clamp(0.05, 20.0);
                            drag.by[k] = snap_balanced_plane_factor(a as usize, raw_by, drag.start_size, mods.shift);
                        }
                    }
                    Handle::ScaleAxis(a) => {
                        let a = a as usize;
                        let along = |p: DVec2| (p.x - drag.centre.x) * drag.along.x + (p.y - drag.centre.y) * drag.along.y;
                        let f = if self.modal {
                            ((fe.abs - drag.centre).length() / (drag.start_screen - drag.centre).length().max(4.0)).clamp(0.05, 20.0)
                        } else {
                            (along(fe.abs) / along(drag.start_screen).max(4.0)).clamp(0.05, 20.0)
                        };
                        let raw_by = drag.fine[a].value(f, mods, SNAP_SCALE).clamp(0.05, 20.0);
                        drag.by[a] = snap_balanced_axis_factor(a, raw_by, drag.start_size, drag.scale, mods.shift);
                    }
                }
                let g = Self::gesture(&drag);
                let still = Self::gesture_is_still(g);
                if drag.sent != Some(g) && (drag.sent.is_some() || !still) {
                    drag.sent = Some(g);
                    cx.action(ParamAction::Place { object: drag.object.clone(), feature: f.object.clone(), gesture: g, pivot: Some(drag.pivot), done: false });
                }
                self.drag = Some(drag);
                crate::ui::redraw(cx, &[ids!(viewport), ids!(part_gizmo), ids!(shape_handles), ids!(tab_part), ids!(xr), ids!(tool_overlay)]);
            }
            Step::Up(fe) if self.drag.as_ref().is_some_and(|d| d.feature.is_some()) => {
                let Some(drag) = self.drag.take() else { return };
                let Some(f) = drag.feature.clone() else { return };
                let g = Self::gesture(&drag);
                let still = Self::gesture_is_still(g);
                if fe.cancelled || still {
                    // Back to the committed plate (only what was shown needs taking back).
                    if drag.sent.is_some() {
                        cx.action(ParamAction::Cancel { object: drag.object });
                    }
                } else {
                    cx.action(ParamAction::Place { object: drag.object, feature: f.object.clone(), gesture: g, pivot: Some(drag.pivot), done: true });
                    self.settling = Some(Settling { feature: f, gesture: g });
                }
                crate::ui::redraw(cx, &[ids!(viewport), ids!(part_gizmo), ids!(shape_handles), ids!(tab_part), ids!(xr), ids!(tool_overlay)]);
            }
            Step::Move(fe) => {
                let Some(mut drag) = self.drag.clone() else { return };
                let z = drag.start_min_z;
                let element = state.plate.parts.get(drag.part).and_then(|p| p.element);
                let about = mm_to_world([drag.pivot[0], drag.pivot[1], z]);
                drag.pointer = fe.abs;
                let mods = &fe.modifiers;
                // the pose the part shows at: the drag's on top of the one it started from
                let pose = match drag.handle {
                    Handle::MoveX | Handle::MoveY | Handle::MoveFree | Handle::Ghost | Handle::Extrude => self.plate_at(cx, state, fe.abs, z).map(|p| {
                        let (o, d) = (drag.pivot, [p[0] - drag.start_plate[0], p[1] - drag.start_plate[1]]);
                        // where its origin goes along each axis the handle moves, fine and snapped
                        let x = if drag.handle == Handle::MoveY { 0.0 } else { drag.fine[0].value(o[0] + d[0], mods, SNAP_MM) - o[0] };
                        let y = if drag.handle == Handle::MoveX { 0.0 } else { drag.fine[1].value(o[1] + d[1], mods, SNAP_MM) - o[1] };
                        drag.offset = [x, y, 0.0];
                        pose_turn_shift(about, 0.0, mm_to_world([x, y, 0.0]))
                    }),
                    Handle::MoveZ => self.height_at(cx, state, fe.abs, drag.pivot).map(|h| {
                        let raw = drag.pivot[2] + (h - drag.start_z);
                        let mut next_z = drag.fine[2].value(raw, mods, SNAP_MM);
                        if !state.modeling() {
                            next_z = next_z.max(0.0);
                        }
                        let dz = next_z - drag.pivot[2];
                        drag.offset = [0.0, 0.0, dz];
                        pose_turn_shift(about, 0.0, mm_to_world([0.0, 0.0, dz]))
                    }),
                    Handle::Turn => self.plate_at(cx, state, fe.abs, drag.pivot[2]).map(|b| {
                        let dx = b[0] - drag.pivot[0];
                        let dy = b[1] - drag.pivot[1];
                        if dx.hypot(dy) > 1e-3 {
                            let ang = dy.atan2(dx).to_degrees();
                            drag.accum_angle += angle_delta_deg(drag.prev_angle, ang);
                            drag.prev_angle = ang;
                        }
                        // the turn it ends at, fine and snapped
                        drag.turn = drag.fine[0].value(drag.rotate + drag.accum_angle, mods, SNAP_DEG) - drag.rotate;
                        pose_turn_shift(about, drag.turn as f32, vec3(0.0, 0.0, 0.0))
                    }),
                    // a tilt: the angle swept about the axis through the middle, fine and snapped
                    Handle::Tilt(a) => tilt_angle(&self.projector(cx, state).ray(fe.abs), drag.pivot, a).map(|t| {
                        drag.accum_angle += angle_delta_deg(drag.prev_angle, t);
                        drag.prev_angle = t;
                        drag.turn = drag.fine[0].value(drag.accum_angle, mods, SNAP_DEG);
                        pose_tilt(mm_to_world(drag.pivot), a, drag.turn)
                    }),
                    Handle::Scale => {
                        let d0 = (drag.start_screen - drag.centre).length().max(4.0);
                        let f = ((fe.abs - drag.centre).length() / d0).clamp(0.05, 20.0);
                        // the scale it ends at (its X's), fine and snapped
                        let k = drag.scale[0].max(1e-6);
                        let f = (drag.fine[0].value(k * f, mods, SNAP_SCALE) / k).clamp(0.05, 20.0);
                        drag.by = [f; 3];
                        Some(pose_scale_about(about, f as f32))
                    }
                    Handle::ScalePlane(a) => {
                        // the pointer's distance from the middle against the start's, on the two
                        // axes across `a`
                        let d0 = (drag.start_screen - drag.centre).length().max(4.0);
                        let f = ((fe.abs - drag.centre).length() / d0).clamp(0.05, 20.0);
                        for k in (0..3).filter(|k| *k != a as usize) {
                            let s0 = drag.scale[k].max(1e-6);
                            let raw_by = (drag.fine[k].value(s0 * f, mods, SNAP_SCALE) / s0).clamp(0.05, 20.0);
                            drag.by[k] = snap_balanced_plane_factor(a as usize, raw_by, drag.start_size, mods.shift);
                        }
                        Some(pose_stretch_about(about, &drag.axes, drag.by.map(|b| b as f32)))
                    }
                    Handle::ScaleAxis(a) => {
                        let a = a as usize;
                        // along the handle's line on screen, against the press's distance along it
                        // (a key's: the pointer's distance from the middle)
                        let along = |p: DVec2| (p.x - drag.centre.x) * drag.along.x + (p.y - drag.centre.y) * drag.along.y;
                        let f = if self.modal {
                            ((fe.abs - drag.centre).length() / (drag.start_screen - drag.centre).length().max(4.0)).clamp(0.05, 20.0)
                        } else {
                            (along(fe.abs) / along(drag.start_screen).max(4.0)).clamp(0.05, 20.0)
                        };
                        let k = drag.scale[a].max(1e-6);
                        let raw_by = (drag.fine[a].value(k * f, mods, SNAP_SCALE) / k).clamp(0.05, 20.0);
                        drag.by[a] = snap_balanced_axis_factor(a, raw_by, drag.start_size, drag.scale, mods.shift);
                        Some(pose_stretch_about(about, &drag.axes, drag.by.map(|b| b as f32)))
                    }
                };
                if let (Some(pose), Some(e)) = (pose, element) {
                    state.scene_state.set_nudge(Some((e, pose_mul(&pose, &drag.base))));
                }
                self.drag = Some(drag);
                // Placement previews appear in the viewport, overlay (seams/picks/splines), and transform readouts.
                crate::ui::redraw(cx, &[ids!(viewport), ids!(part_gizmo), ids!(shape_handles), ids!(tab_part), ids!(xr), ids!(tool_overlay)]);
            }
            Step::Up(fe) => {
                let Some(drag) = self.drag.take() else { return };
                // The part keeps showing where it was let go (the preview stays until the
                // committed plate has it); a cancelled or empty drag goes back to where it was.
                if fe.cancelled {
                    Self::restore_part(state, &drag);
                    // Placement previews appear in the viewport, overlay, and transform readouts.
                    crate::ui::redraw(cx, &[ids!(viewport), ids!(part_gizmo), ids!(shape_handles), ids!(tab_part), ids!(xr), ids!(tool_overlay)]);
                    return;
                }
                // an unlinked sketch's solid: its splines go where it goes, the solid with them
                // (solids without a per-spline 3D workplane, such as Lathe / ExtrudeRegion, fall
                // through on 3D Tilt to placement-level `PartAction::Tilt`).
                if let Some(part) = state.plate.parts.get(drag.part) {
                    if moves_as_sketch(state, part) {
                        if let Some((instance, name, make)) = sketch_solid(state, part) {
                            let use_sketch = !matches!(drag.handle, Handle::Tilt(_))
                                || sketch_solid_tilts_via_plane(state, &instance, &make);
                            if use_sketch {
                                let did = match drag.handle {
                                    Handle::Tilt(_) | Handle::Turn => drag.turn != 0.0,
                                    Handle::Scale | Handle::ScaleAxis(_) | Handle::ScalePlane(_) => drag.by.iter().any(|b| (b - 1.0).abs() > 1e-4),
                                    _ => drag.offset != [0.0; 3],
                                };
                                if did {
                                    let names = inputs(&make);
                                    let base_splines: Vec<SketchSpline> = state
                                        .plate
                                        .sketches
                                        .iter()
                                        .filter(|s| s.instance == instance && names.contains(&s.name.as_str()))
                                        .cloned()
                                        .collect();
                                    let anchor_mm = [
                                        drag.pivot[0] + drag.offset[0],
                                        drag.pivot[1] + drag.offset[1],
                                        drag.pivot[2] + drag.offset[2],
                                    ];
                                    let op = match drag.handle {
                                        Handle::Turn => super::post_op::SketchSolidTransformOp::RotateZ {
                                            deg: drag.turn,
                                            pivot: [drag.pivot[0], drag.pivot[1]],
                                        },
                                        Handle::Tilt(axis) => super::post_op::SketchSolidTransformOp::Tilt {
                                            axis,
                                            deg: drag.turn,
                                            pivot: drag.pivot,
                                        },
                                        Handle::Scale | Handle::ScaleAxis(_) | Handle::ScalePlane(_) => {
                                            let uniform = matches!(drag.handle, Handle::Scale)
                                                && (drag.by[0] - drag.by[1]).abs() < 1e-4
                                                && (drag.by[1] - drag.by[2]).abs() < 1e-4;
                                            let axis_focus = match drag.handle {
                                                Handle::ScaleAxis(a) => a as usize,
                                                Handle::ScalePlane(0) => 1,
                                                _ => 0,
                                            };
                                            super::post_op::SketchSolidTransformOp::Scale {
                                                factor: drag.by,
                                                uniform,
                                                axis_focus,
                                                pivot: [drag.pivot[0], drag.pivot[1]],
                                            }
                                        }
                                        _ => {
                                            let axis_focus = match drag.handle {
                                                Handle::MoveY => 1,
                                                Handle::MoveZ => 2,
                                                _ => 0,
                                            };
                                            super::post_op::SketchSolidTransformOp::Move {
                                                delta: drag.offset,
                                                axis_focus,
                                                allow_z: state.modeling(),
                                            }
                                        }
                                    };
                                    if let Some(element) = part.element {
                                        super::post_op::stage_gesture(super::post_op::GestureHint::SketchSolidTransform {
                                            instance: instance.clone(),
                                            object: drag.object.clone(),
                                            element,
                                            base_splines,
                                            base_make: Some((name.clone(), make.clone())),
                                            base_placement: placement(part),
                                            op,
                                            pivot_mm: drag.pivot,
                                            anchor_mm,
                                            pane: self.pane,
                                        });
                                    }
                                    cx.action(sketch_moved(state, part, &instance, &name, &make, &drag));
                                } else {
                                    Self::restore_part(state, &drag);
                                }
                                crate::ui::redraw(cx, &[ids!(viewport), ids!(part_gizmo), ids!(shape_handles), ids!(tab_part), ids!(xr), ids!(tool_overlay)]);
                                return;
                            }
                        }
                    }
                }
                let o = drag.origin;
                let part_el = state.plate.parts.get(drag.part).and_then(|p| p.element);
                match drag.handle {
                    Handle::MoveX | Handle::MoveY | Handle::MoveZ | Handle::MoveFree | Handle::Ghost | Handle::Extrude => {
                        if drag.offset != [0.0; 3] {
                            let z = if state.modeling() && (drag.handle == Handle::MoveZ || !drag.dropped) {
                                Some(drag.origin[2] + drag.offset[2])
                            } else {
                                None
                            };
                            if let Some(element) = part_el {
                                let axis_focus = match drag.handle {
                                    Handle::MoveY => 1,
                                    Handle::MoveZ => 2,
                                    _ => 0,
                                };
                                super::post_op::stage_gesture(super::post_op::GestureHint::PartMove {
                                    object: drag.object.clone(),
                                    element,
                                    base_origin: [o[0], o[1]],
                                    base_z: z.map(|_| o[2]),
                                    base_rotate: drag.rotate,
                                    delta: drag.offset,
                                    axis_focus,
                                    anchor_mm: [drag.pivot[0] + drag.offset[0], drag.pivot[1] + drag.offset[1], drag.pivot[2] + drag.offset[2]],
                                    pane: self.pane,
                                });
                            }
                            cx.action(PartAction::Place { object: drag.object, at: [o[0] + drag.offset[0], o[1] + drag.offset[1]], z, rotate: drag.rotate });
                        } else {
                            Self::restore_part(state, &drag);
                        }
                    }
                    Handle::Tilt(axis) => {
                        if drag.turn != 0.0 {
                            if let Some(element) = part_el {
                                super::post_op::stage_gesture(super::post_op::GestureHint::PartTilt {
                                    object: drag.object.clone(),
                                    element,
                                    axis: axis as usize,
                                    deg: drag.turn,
                                    pivot: drag.pivot,
                                    anchor_mm: drag.pivot,
                                    pane: self.pane,
                                });
                            }
                            cx.action(PartAction::Tilt { object: drag.object, axis, deg: drag.turn, pivot: Some(drag.pivot) });
                        } else {
                            Self::restore_part(state, &drag);
                        }
                    }
                    Handle::Turn => {
                        if drag.turn != 0.0 {
                            let mut r = drag.rotate + drag.turn;
                            while r > 180.0 {
                                r -= 360.0;
                            }
                            while r <= -180.0 {
                                r += 360.0;
                            }
                            let (s, c) = drag.turn.to_radians().sin_cos();
                            let rx = o[0] - drag.pivot[0];
                            let ry = o[1] - drag.pivot[1];
                            let at = [drag.pivot[0] + c * rx - s * ry, drag.pivot[1] + s * rx + c * ry];
                            let z = (state.modeling() && !drag.dropped).then_some(drag.origin[2]);
                            if let Some(element) = part_el {
                                super::post_op::stage_gesture(super::post_op::GestureHint::PartRotateZ {
                                    object: drag.object.clone(),
                                    element,
                                    base_origin: [o[0], o[1]],
                                    base_z: z,
                                    base_rotate: drag.rotate,
                                    pivot: [drag.pivot[0], drag.pivot[1]],
                                    deg: drag.turn,
                                    anchor_mm: drag.pivot,
                                    pane: self.pane,
                                });
                            }
                            cx.action(PartAction::Place { object: drag.object, at, z, rotate: r });
                        } else {
                            Self::restore_part(state, &drag);
                        }
                    }
                    Handle::Scale | Handle::ScaleAxis(_) | Handle::ScalePlane(_) => {
                        if drag.by.iter().any(|b| (b - 1.0).abs() > 1e-4) {
                            if let Some(element) = part_el {
                                let uniform = matches!(drag.handle, Handle::Scale)
                                    && (drag.by[0] - drag.by[1]).abs() < 1e-4
                                    && (drag.by[1] - drag.by[2]).abs() < 1e-4;
                                let axis_focus = match drag.handle {
                                    Handle::ScaleAxis(a) => a as usize,
                                    Handle::ScalePlane(0) => 1,
                                    _ => 0,
                                };
                                super::post_op::stage_gesture(super::post_op::GestureHint::PartScale {
                                    object: drag.object.clone(),
                                    element,
                                    base_scale: drag.scale,
                                    factor: drag.by,
                                    uniform,
                                    axis_focus,
                                    pivot_mm: drag.pivot,
                                    anchor_mm: drag.pivot,
                                    pane: self.pane,
                                });
                            }
                            cx.action(PartAction::Scale { object: drag.object, scale: std::array::from_fn(|k| drag.scale[k] * drag.by[k]) });
                        } else {
                            Self::restore_part(state, &drag);
                        }
                    }
                }
                // Placement previews appear in the viewport, overlay, and transform readouts.
                crate::ui::redraw(cx, &[ids!(viewport), ids!(part_gizmo), ids!(shape_handles), ids!(tab_part), ids!(xr), ids!(tool_overlay)]);
            }
        }
    }

    fn draw_gizmo(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.shapes = None;
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        if !design_overlay_active(self.visible, state) { return DrawStep::done(); }
        let rect = cx.walk_turtle(walk);
        cx.add_rect_area(&mut self.area, rect);
        if super::sketch::text_editing() {
            self.close_pie(cx);
            return DrawStep::done();
        }
        let Some(Target { part: i, feature, face }) = Self::wanted(state).or_else(|| self.drag.as_ref().map(|d| Target { part: d.part, feature: d.feature.clone(), face: d.face.clone() })) else {
            if self.pie_valid(state) {
                self.draw_pie_menu(cx, state);
            } else {
                self.close_pie(cx);
            }
            return DrawStep::done();
        };
        if let Some(face) = face {
            let face = self.drag.as_ref().and_then(|d| d.face.clone()).unwrap_or(face);
            self.draw_face(cx, state, &face);
            return DrawStep::done();
        }
        if let Some(b) = feature {
            // A feature dragged shows from the box its drag began with (the live preview moves
            // the one the panel has).
            let b = self.drag.as_ref().and_then(|d| d.feature.clone()).unwrap_or(b);
            self.draw_feature(cx, state, &b);
            return DrawStep::done();
        }
        // Drawn where the part shows: its placement preview is the drag's pose.
        let Some(rest) = state.plate.parts.get(i) else { return DrawStep::done() };
        let part = shown_part(state, rest);
        // the scale handles go along the part's own axes as it rests (a drag's stretch keeps them);
        // in Design view, parts can move freely along Z (including below 0), while Print keeps them on the plate.
        let active_drag = self.drag.as_ref().filter(|d| d.feature.is_none() && d.part == i);
        let size = match active_drag.map(|d| d.handle) {
            Some(Handle::Turn | Handle::Tilt(_)) => rest.size(),
            _ => part.size(),
        };
        let axes = part_axes(part.turn);
        // Keep the gizmo pivot rock-steady during rotations, tilts, scales, and post-release
        // settling: recomputing a bounding box on rotated geometry would drift the pivot.
        let (base, tilt_mid) = match active_drag {
            Some(d) => match d.handle {
                Handle::Scale | Handle::ScaleAxis(_) | Handle::ScalePlane(_) => (
                    d.pivot,
                    [d.pivot[0], d.pivot[1], d.start_min_z + size[2] * 0.5],
                ),
                Handle::Turn | Handle::Tilt(_) => (
                    [d.pivot[0], d.pivot[1], d.start_min_z],
                    d.pivot,
                ),
                Handle::MoveX | Handle::MoveY | Handle::MoveZ | Handle::MoveFree | Handle::Ghost | Handle::Extrude => {
                    let b = [d.pivot[0] + d.offset[0], d.pivot[1] + d.offset[1], d.pivot[2] + d.offset[2]];
                    (b, [b[0], b[1], b[2] + size[2] * 0.5])
                }
            },
            None => live_pivot(state, rest, size[2]),
        };
        let Some(shapes) = self.build_shapes(cx, state, base, tilt_mid, size, part.max_mm, state.modeling(), Some(&axes)) else { return DrawStep::done() };
        self.shapes = Some(shapes.clone());
        self.mode = state.ui.gizmo;
        self.handles = state.ui.gizmo_handles;
        let c = shapes.centre;
        // Select shows whichever handle groups are toggled on (Move only by default); active modal
        // drags temporarily reveal their own group so spokes/readouts still draw during G/R/S.
        let dragging = self.drag.as_ref().map(|d| d.handle);
        let (base_mv, base_rt, base_sc) = groups(state.ui.gizmo, state.ui.gizmo_handles, false);
        let mv = base_mv || dragging.is_some_and(is_move);
        let rt = base_rt || dragging.is_some_and(|h| matches!(h, Handle::Turn | Handle::Tilt(_)));
        let sc = base_sc || dragging.is_some_and(is_scale);
        {
            if mv {
                if let Some(t) = shapes.x_tip {
                    let col = self.colour(Handle::MoveX, AXIS_X);
                    self.arrow(cx, c, t, col);
                }
                if let Some(t) = shapes.y_tip {
                    let col = self.colour(Handle::MoveY, AXIS_Y);
                    self.arrow(cx, c, t, col);
                }
                if let Some(t) = shapes.z_tip {
                    let col = self.colour(Handle::MoveZ, AXIS_Z);
                    self.arrow(cx, c, t, col);
                }
                if let Some(d) = self.drag.clone().filter(|d| is_move(d.handle)) {
                    // Where it is, as the Part panel's Position reads it.
                    let text = if d.handle == Handle::MoveZ {
                        format!("Z {:.2} mm ({:+.2})", part.min_mm[2], d.offset[2])
                    } else if state.modeling() && part.min_mm[2].abs() > 1e-3 {
                        format!("X {:.2}  Y {:.2}  Z {:.2} mm", part.origin[0], part.origin[1], part.min_mm[2])
                    } else {
                        format!("X {:.2}  Y {:.2} mm", part.origin[0], part.origin[1])
                    };
                    self.readout(cx, d.pointer, &text);
                }
            }
            // Center hub square (always shown when not dragging another handle so clicking opens the pie menu).
            if dragging.is_none_or(|h| h == Handle::MoveFree) {
                let col = self.colour(Handle::MoveFree, MOVE_FREE);
                self.dot(cx, c, 7.0, col, true);
            }
            if rt && dragging.is_none_or(|h| h == Handle::Turn) {
                let col = self.colour(Handle::Turn, RING);
                let pts = shapes.ring.clone();
                for w in pts.windows(2) {
                    self.line(cx, w[0], w[1], 2.5, col);
                }
                self.dot(cx, shapes.ring_centre, 3.5, RING, false);
                if let Some(d) = self.drag.clone().filter(|d| d.handle == Handle::Turn) {
                    // The turn as a spoke from the rotation centre, matching the ring's radius & Z.
                    let pc = d.pivot;
                    let a0 = (d.start_plate[1] - pc[1]).atan2(d.start_plate[0] - pc[0]);
                    let a = a0 + d.turn.to_radians();
                    let proj = self.projector(cx, state);
                    let r = shapes.ring_radius_mm;
                    if let Some(tip) = proj.project(mm_to_world([pc[0] + r * a.cos(), pc[1] + r * a.sin(), pc[2]])) {
                        self.line(cx, shapes.ring_centre, tip, 1.5, HOT);
                    }
                    self.readout(cx, d.pointer, &format!("{:+.1}°  → {:.1}°", d.turn, d.rotate + d.turn));
                }
            }
            for (k, base) in [AXIS_X, AXIS_Y].into_iter().enumerate() {
                let h = Handle::Tilt(k as u8);
                if rt && dragging.is_none_or(|d| d == h) && !shapes.tilt[k].is_empty() {
                    let col = self.colour(h, [base[0], base[1], base[2], 0.85]);
                    let pts = shapes.tilt[k].clone();
                    for w in pts.windows(2) {
                        self.line(cx, w[0], w[1], 2.0, col);
                    }
                    if let Some(d) = self.drag.clone().filter(|d| d.handle == h) {
                        self.readout(cx, d.pointer, &format!("{} {:+.1}°", ["X", "Y"][k], d.turn));
                    }
                }
            }
            if sc && dragging.is_none_or(is_scale) {
                for (k, base) in [AXIS_X, AXIS_Y, AXIS_Z].into_iter().enumerate() {
                    if let Some(t) = shapes.scale_axes[k] {
                        let col = self.colour(Handle::ScaleAxis(k as u8), base);
                        self.line(cx, c, t, 2.0, [col[0], col[1], col[2], 0.8]);
                        self.dot(cx, t, 5.5, col, true);
                    }
                }
                if let Some(h) = shapes.scale {
                    let col = self.colour(Handle::Scale, SCALE);
                    self.line(cx, c, h, 1.5, [col[0], col[1], col[2], 0.6]);
                    self.dot(cx, h, 7.0, col, true);
                }
                if let Some(d) = self.drag.clone().filter(|d| is_scale(d.handle)) {
                    let s = part.size();
                    let pct = |k: usize| d.scale[k] * d.by[k] * 100.0;
                    let text = match d.handle {
                        Handle::ScaleAxis(a) => format!("{} {:.1} %", ["X", "Y", "Z"][a as usize], pct(a as usize)),
                        Handle::ScalePlane(a) => { let k = if a == 0 { 1 } else { 0 }; format!("{} {:.1} %", ["YZ", "XZ", "XY"][a as usize], pct(k)) }
                        _ if pct(1) == pct(0) && pct(2) == pct(0) => format!("{:.1} %  ·  {:.1} × {:.1} × {:.1} mm", pct(0), s[0], s[1], s[2]),
                        _ => format!("{:.1} × {:.1} × {:.1} %  ·  {:.1} × {:.1} × {:.1} mm", pct(0), pct(1), pct(2), s[0], s[1], s[2]),
                    };
                    self.readout(cx, d.pointer, &text);
                }
            }
        }
        // a key's change: what keys steer it, under its readout
        if let Some(d) = self.drag.clone().filter(|_| self.modal) {
            self.readout(cx, d.pointer + dvec2(0.0, 22.0), "X Y Z axis · Shift+X Y Z plane · click or Enter applies · Esc");
        }
        self.draw_pie_menu(cx, state);
        DrawStep::done()
    }
}

/// Shared radius (mm) for all three orthogonal rotation rings (X, Y, Z) so they intersect on
/// one concentric sphere about the part's 3D mid-height pivot.
fn rotation_ring_radius(size: [f64; 3], len_mm: f64) -> f64 {
    (size[0].hypot(size[1]).max(size[2]) * 0.5 + 6.0).max(len_mm * 0.45)
}

/// Projected `(z_ring, [x_tilt_ring, y_tilt_ring])` circles centered on the same 3D `center`
/// with the same `radius_mm`, forming three mutually orthogonal great circles.
fn rotation_rings(proj: &ViewProjector, center: [f64; 3], radius_mm: f64, with_tilt: bool) -> (Vec<DVec2>, [Vec<DVec2>; 2]) {
    let ring = (0..=64)
        .filter_map(|i| {
            let a = i as f64 / 64.0 * std::f64::consts::TAU;
            proj.project(mm_to_world([center[0] + radius_mm * a.cos(), center[1] + radius_mm * a.sin(), center[2]]))
        })
        .collect();
    let tilt = std::array::from_fn(|k| {
        if !with_tilt {
            Vec::new()
        } else {
            (0..=64)
                .filter_map(|i| {
                    let a = i as f64 / 64.0 * std::f64::consts::TAU;
                    let (u, w) = (radius_mm * a.cos(), radius_mm * a.sin());
                    let pt = if k == 0 {
                        [center[0], center[1] + u, center[2] + w]
                    } else {
                        [center[0] + u, center[1], center[2] + w]
                    };
                    proj.project(mm_to_world(pt))
                })
                .collect()
        }
    });
    (ring, tilt)
}

/// The angle (degrees, -180..180) swept about `c` from `a` to `b` (plate mm).
pub(crate) fn swept_deg(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    let mut t = ((b[1] - c[1]).atan2(b[0] - c[0]) - (a[1] - c[1]).atan2(a[0] - c[0])).to_degrees();
    while t > 180.0 {
        t -= 360.0;
    }
    while t < -180.0 {
        t += 360.0;
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pivot_in_centers_on_3d_lathe_and_workplane_solids_not_local_plane_coords() {
        let mut state = AppState::default();
        let front = SketchPlane {
            origin: [125.0, 125.0, 0.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        };
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            z: 0.0,
            points: vec![[12.0, 0.0], [5.0, 20.0], [15.0, 40.0]],
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: Some(front),
            project: None,
        });
        state.plate.sketch_solids.push(("sketch1".into(), "lathe1".into(), SketchMake::Lathe { of: "spline1".into(), wall: 2.0 }));
        let lathe_part = PlatePart {
            object: "sketch1/lathe1".into(),
            script: "sketch1".into(),
            name: "lathe1".into(),
            min_mm: [110.0, 110.0, 0.0],
            max_mm: [140.0, 140.0, 40.0],
            ..Default::default()
        };
        let p = pivot_in(&state, &lathe_part);
        assert!(
            (p[0] - 125.0).abs() < 1e-6 && (p[1] - 125.0).abs() < 1e-6 && p[2].abs() < 1e-6,
            "lathe gizmo pivots at bottom center on Z axis (125, 125, 0), not local spline coords: {p:?}"
        );

        // Extrude on a 3D Front workplane also pivots at the 3D solid's bottom center, not local coords.
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude1".into(),
            SketchMake::Extrude {
                of: "spline1".into(),
                height: 20.0,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [1.0, 1.0],
                twist: 0.0,
            },
        ));
        let ex_part = PlatePart {
            object: "sketch1/extrude1".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            min_mm: [130.0, 105.0, 0.0],
            max_mm: [140.0, 125.0, 40.0],
            ..Default::default()
        };
        let pe = pivot_in(&state, &ex_part);
        assert!(
            (pe[0] - 135.0).abs() < 1e-6 && (pe[1] - 115.0).abs() < 1e-6 && pe[2].abs() < 1e-6,
            "3D-plane extrusion gizmo pivots at 3D solid bottom center: {pe:?}"
        );
    }

    #[test]
    fn off_origin_subobject_gizmo_centers_on_subobject_with_full_loc_rot_scale_handles() {
        // Off-origin subobject (like a merged sketch cutter `op2` whose `origin` is at bed corner (0,0,0)).
        let off = ObjectBox {
            object: "merged/op2".into(),
            min: [130.0, 110.0, 80.0],
            max: [150.0, 130.0, 100.0],
            origin: [0.0, 0.0, 0.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            scale_map: [0, 2, 1],
        };
        assert_eq!(off.pivot(), [140.0, 120.0, 90.0], "off-origin subobject pivots at its 3D bounding-box center");

        // On-origin subobject keeps its own origin.
        let on = ObjectBox {
            object: "p/hole".into(),
            min: [10.0, 20.0, 0.0],
            max: [30.0, 40.0, 20.0],
            origin: [20.0, 30.0, 0.0],
            ..Default::default()
        };
        assert_eq!(on.pivot(), [20.0, 30.0, 0.0], "in-bounds origin is preserved");

        // Posed transform keeps the subobject pivot fixed for Turn, Tilt, Scale, and ScaleAxes.
        for g in [
            PlaceGesture::Turn(45.0),
            PlaceGesture::Tilt(0, 30.0),
            PlaceGesture::Tilt(1, -20.0),
            PlaceGesture::Scale(1.5),
            PlaceGesture::ScaleAxes([1.0, 2.0, 1.0]),
        ] {
            let (p, corners) = posed(&off, Some(g));
            assert!((p[0] - 140.0).abs() < 1e-6 && (p[1] - 120.0).abs() < 1e-6 && (p[2] - 90.0).abs() < 1e-6, "{g:?} moved pivot: {p:?}");
            let mid: [f64; 3] = std::array::from_fn(|k| corners.iter().map(|c| c[k]).sum::<f64>() / 8.0);
            assert!((mid[0] - 140.0).abs() < 1e-6 && (mid[1] - 120.0).abs() < 1e-6 && (mid[2] - 90.0).abs() < 1e-6, "{g:?} drifted center: {mid:?}");
        }

        // Projecting pivot vs off-screen origin confirms the gizmo sits right on the subobject
        // (and FabPartGizmo::wanted targets the focused subobject in default Select mode).
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        state.view.camera_mut(pane).eye = vec3(0.35, -0.35, 0.30);
        state.view.camera_mut(pane).target = vec3(0.14, 0.12, 0.09);
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.plate.parts.push(PlatePart {
            object: "merged/merged_done".into(),
            script: "merged".into(),
            name: "merged_done".into(),
            element: Some(ElementId(1)),
            ..Default::default()
        });
        state.apply_core(&ShellAction::SelectOnly(ElementId(1)));
        state.params.parts = vec![std::sync::Arc::new(crate::params::PartParamsView {
            object: "merged/merged_done".into(),
            boxes: vec![off.clone()],
            ..Default::default()
        })];
        state.params.focus = Some("merged/op2".into());
        let wanted = FabPartGizmo::wanted(&state).expect("focused subobject activates transform gizmo");
        assert_eq!(wanted.feature.as_ref().map(|b| b.pivot()), Some([140.0, 120.0, 90.0]));

        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(900.0, 650.0) };
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let want_centre = proj.project(mm_to_world(off.pivot())).unwrap();
        let corner_origin = proj.project(mm_to_world(off.origin)).unwrap();
        assert!((want_centre - corner_origin).length() > 100.0, "subobject center is well separated from bed corner origin");
    }

    #[test]
    fn linked_sketch_solid_shares_extrusion_lookup_but_transforms_independently() {
        let mut state = AppState::default();
        let make = SketchMake::Extrude {
            of: "spline1".into(),
            height: 20.0,
            top: 0.0,
            bottom: 0.0,
            top_chamfer: false,
            bottom_chamfer: false,
            taper: [1.0, 1.0],
            twist: 0.0,
        };
        state.plate.sketch_solids.push(("sketch1".into(), "extrude1".into(), make.clone()));
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            points: vec![[40.0, 30.0], [60.0, 30.0], [60.0, 50.0], [40.0, 50.0]],
            z: 0.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        });
        let base = PlatePart {
            object: "sketch1/extrude1".into(),
            script: "sketch1".into(),
            link: 0,
            name: "extrude1".into(),
            origin: [0.0, 0.0, 0.0],
            min_mm: [40.0, 30.0, 0.0],
            max_mm: [60.0, 50.0, 20.0],
            ..Default::default()
        };
        state.plate.parts.push(base.clone());
        // Before any linked clone exists, moving the base sketch solid edits the sketch splines.
        assert!(sketch_solid(&state, &base).is_some());
        assert!(sketch_shifted(&state, &base, [10.0, 0.0, 0.0]).is_some());

        // Add a linked instance shifted +30mm in X (real sketch extrusions emit `<name>_done`).
        let clone = PlatePart {
            object: "sketch1~1/extrude1_done".into(),
            script: "sketch1".into(),
            link: 1,
            name: "extrude1 2".into(),
            origin: [30.0, 0.0, 0.0],
            min_mm: [70.0, 30.0, 0.0],
            max_mm: [90.0, 50.0, 20.0],
            ..Default::default()
        };
        state.plate.parts.push(clone.clone());

        // Both base and clone still resolve their shared SketchMake (for extrusion handles & pivot),
        // while transform shifts/turns/scales return None so each instance moves via PartAction::Place.
        assert_eq!(sketch_solid(&state, &clone).map(|(i, n, _)| (i, n)), Some(("sketch1".into(), "extrude1".into())));
        assert!(sketch_shifted(&state, &base, [10.0, 0.0, 0.0]).is_none());
        assert!(sketch_shifted(&state, &clone, [10.0, 0.0, 0.0]).is_none());
        assert!(sketch_turned(&state, &clone, 45.0).is_none());
        assert!(sketch_scaled(&state, &clone, [1.5, 1.5, 1.5]).is_none());
        let piv = pivot_in(&state, &clone);
        assert!((piv[0] - 80.0).abs() < 1e-3 && (piv[1] - 40.0).abs() < 1e-3, "linked sketch pivot sits on cloned solid: {piv:?}");
    }

    #[test]
    fn rotation_and_tilt_keep_pivot_stationary_for_asymmetric_splines_and_unwrap_past_180() {
        let mut state = AppState::default();
        // Strongly asymmetric curved L/S spline (like a curved lofted sheet): its AABB center
        // drifts by >30 mm under rotation, while its centroid and live pivot must stay pinned.
        let pts = vec![[0.0, 0.0], [10.0, 100.0], [200.0, 100.0], [180.0, 75.0]];
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "open1".into(),
            points: pts.clone(),
            z: 0.0,
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        });
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "rim1".into(),
            points: pts,
            z: 40.0,
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        });
        let make = SketchMake::Loft {
            of: vec!["open1".into(), "rim1".into()],
            top: 0.0,
            bottom: 0.0,
            top_chamfer: false,
            bottom_chamfer: false,
            wall: Some(LoftWall { thickness: 2.0, outward: true, sheet: true }),
        };
        state.plate.sketch_solids.push(("sketch1".into(), "sheet1".into(), make));
        let rest = PlatePart {
            object: "sketch1/sheet1".into(),
            script: "sketch1".into(),
            name: "sheet1".into(),
            element: Some(ElementId(5)),
            origin: [0.0, 0.0, 0.0],
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [200.0, 100.0, 40.0],
            ..Default::default()
        };
        state.plate.parts.push(rest.clone());

        let p0 = pivot_in(&state, &rest);
        let about = mm_to_world(p0);
        for deg in [15.0_f32, 37.0, 45.0, 90.0, 135.0, 185.0, 270.0] {
            let nudge = pose_turn_shift(about, deg, vec3(0.0, 0.0, 0.0));
            state.scene_state.set_nudge(Some((ElementId(5), nudge)));
            let shown = shown_part(&state, &rest);
            let (live_base, _) = live_pivot(&state, &rest, shown.size()[2]);
            let shown_piv = pivot_in(&state, &shown);
            assert!(
                (live_base[0] - p0[0]).abs() < 1e-2 && (live_base[1] - p0[1]).abs() < 1e-2 && (live_base[2] - p0[2]).abs() < 1e-2,
                "live_pivot drifted at {deg}°: {live_base:?} vs {p0:?}"
            );
            assert!(
                (shown_piv[0] - p0[0]).abs() < 1e-2 && (shown_piv[1] - p0[1]).abs() < 1e-2 && (shown_piv[2] - p0[2]).abs() < 1e-2,
                "pivot_in(shown) drifted at {deg}°: {shown_piv:?} vs {p0:?}"
            );
        }

        // Committing a 45° SketchMove keeps the rebuilt spline's pivot pinned to the exact same point.
        state.scene_state.set_nudge(None);
        let Some(PartAction::SketchMove { splines, .. }) = sketch_turned(&state, &rest, 45.0) else {
            panic!("expected SketchMove from sketch_turned");
        };
        state.plate.sketches = splines;
        let p_after = pivot_in(&state, &rest);
        assert!(
            (p_after[0] - p0[0]).abs() < 1e-2 && (p_after[1] - p0[1]).abs() < 1e-2,
            "post-commit pivot jumped after 45° rotation: {p_after:?} vs {p0:?}"
        );

        // Tilting a non-sketch part keeps its tilt_mid and base pinned and does not corrupt yaw.
        let box_part = PlatePart {
            object: "box1/box1".into(),
            script: "box1".into(),
            name: "box1".into(),
            element: Some(ElementId(9)),
            origin: [100.0, 80.0, 0.0],
            min_mm: [80.0, 60.0, 0.0],
            max_mm: [120.0, 100.0, 40.0],
            ..Default::default()
        };
        let mid0 = [100.0, 80.0, 20.0];
        state.scene_state.set_nudge(Some((ElementId(9), pose_tilt(mm_to_world(mid0), 0, 50.0))));
        let shown_box = shown_part(&state, &box_part);
        let (tilt_base, tilt_mid) = live_pivot(&state, &box_part, shown_box.size()[2]);
        assert!(
            (tilt_mid[0] - mid0[0]).abs() < 1e-2 && (tilt_mid[1] - mid0[1]).abs() < 1e-2 && (tilt_mid[2] - mid0[2]).abs() < 1e-2,
            "tilt_mid drifted under 50° X tilt: {tilt_mid:?}"
        );
        assert!(
            (tilt_base[0] - 100.0).abs() < 1e-2 && (tilt_base[1] - 80.0).abs() < 1e-2 && tilt_base[2].abs() < 1e-2,
            "tilt base drifted under 50° X tilt: {tilt_base:?}"
        );
        assert!(shown_box.rotate.abs() < 1e-6, "X tilt should not corrupt Z rotate: {}", shown_box.rotate);

        // Continuous unwrapped rotation crosses ±180° smoothly even with Shift fine scaling.
        let mut prev = 170.0;
        let mut accum = 0.0;
        let mut fine = Fine::new(0.0);
        // Prime fine mode at the drag start (accum = 0), then sweep smoothly past ±180°.
        let mut last_v = fine.value_with(0.0, true, false, SNAP_DEG);
        for ang in [175.0, 179.0, -177.0, -170.0] {
            accum += angle_delta_deg(prev, ang);
            prev = ang;
            let v = fine.value_with(accum, true, false, SNAP_DEG);
            assert!(v > last_v && v <= 2.5, "fine unwrapped angle jumped across ±180°: accum={accum}, v={v}, last_v={last_v}");
            last_v = v;
        }
        assert!((accum - 20.0).abs() < 1e-9, "expected continuous +20° sweep across ±180°, got {accum}");
        assert!((last_v - 2.0).abs() < 1e-9, "expected 10% fine angle +2.0°, got {last_v}");
    }

    #[test]
    fn face_selection_activates_loc_rot_scale_and_offset_extrude_gizmo() {
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        state.view.camera_mut(pane).eye = vec3(0.28, -0.28, 0.24);
        state.view.camera_mut(pane).target = vec3(0.06, 0.05, 0.02);
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.ui.gizmo = GizmoMode::Shape;
        state.tool = Tool::Select;

        // Model-to-printer identity mapping: model (x, y, z) -> plate (x, -z, y),
        // so model_from_printer maps plate (px, py, pz) -> model (px, pz, -py).
        let part = PlatePart {
            object: "sketch1/extrude1_done".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            element: Some(ElementId(1)),
            min_mm: [20.0, 20.0, 0.0],
            max_mm: [100.0, 80.0, 20.0],
            model_from_printer: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, -1.0, 0.0, 0.0],
            ],
            ..Default::default()
        };
        state.plate.parts.push(part);
        state.apply_core(&ShellAction::SelectOnly(ElementId(1)));

        // Top face outline in model coordinates (y = 20mm is plate z = 20mm, z in [-80, -20] is plate y in [20, 80]).
        let outline = vec![vec![
            [25.0, 20.0, -25.0],
            [95.0, 20.0, -25.0],
            [95.0, 20.0, -75.0],
            [25.0, 20.0, -75.0],
            [25.0, 20.0, -25.0],
        ]];
        state.picks.list = std::sync::Arc::new(vec![crate::tools::picks::PickView {
            id: "p1".into(),
            kind: "face".into(),
            label: "face extrude1_body.top".into(),
            object: "sketch1/extrude1_done".into(),
            // Deliberately off-center click point; gizmo must still center on the face's geometric centroid.
            at: Some(([30.0, 20.0, -30.0], [0.0, 1.0, 0.0])),
            bounds: None,
            outline: std::sync::Arc::new(outline),
            surface: None,
            tint: Vec::new(),
        }]);

        let target = FabPartGizmo::wanted(&state).expect("face pick in Shape mode must activate face gizmo");
        let face = target.face.expect("Target must carry FaceTarget");
        assert_eq!(face.label, "face extrude1_body.top");
        assert!((face.origin[0] - 60.0).abs() < 1e-4 && (face.origin[1] - 50.0).abs() < 1e-4 && (face.origin[2] - 20.0).abs() < 1e-4, "face gizmo centers on face centroid: {:?}", face.origin);
        assert!((face.frame[2][2] - 1.0).abs() < 1e-6, "top face normal is +Z: {:?}", face.frame[2]);
        assert!((face.frame[0][0] - 1.0).abs() < 1e-6 && (face.frame[1][1] - 1.0).abs() < 1e-6, "top face tangents align with plate X/Y: {:?}", face.frame);

        // Verify projected Loc/Rot/Scale + offset Extrude handle layout without overlapping MoveZ.
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(900.0, 650.0) };
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let o = face.origin;
        let [u, v, n] = face.frame;
        let ppm = proj.points_per_meter_at(mm_to_world(o));
        let len_mm = 80.0 / ppm * 1000.0;
        let z_tip = proj.project(mm_to_world(add3(o, scale3(n, len_mm)))).unwrap();
        let ex_anchor = add3(add3(o, scale3(u, len_mm * 0.48)), scale3(v, len_mm * 0.48));
        let ex_base = proj.project(mm_to_world(ex_anchor)).unwrap();
        let ex_tip = proj.project(mm_to_world(add3(ex_anchor, scale3(n, len_mm * 0.92)))).unwrap();
        assert!((ex_tip - z_tip).length() > 15.0, "Extrude arrow stays visually separated from MoveZ arrow");
        assert!((ex_tip - ex_base).length() > 20.0, "Extrude arrow has crisp projected screen length");

        // Non-face picks (e.g. edge picks) must NOT activate the face gizmo (they use Edge Bevel).
        state.picks.list = std::sync::Arc::new(vec![crate::tools::picks::PickView {
            id: "p2".into(),
            kind: "edge".into(),
            label: "edge(top, front)".into(),
            object: "sketch1/extrude1_done".into(),
            at: None,
            bounds: None,
            outline: std::sync::Arc::default(),
            surface: None,
            tint: Vec::new(),
        }]);
        assert!(FabPartGizmo::wanted(&state).is_none(), "edge pick must not activate face gizmo");
    }

    #[test]
    fn face_gizmo_centers_on_beveled_face_with_open_edge_outlines_and_surface() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        state.ui.gizmo = GizmoMode::Shape;
        let part = PlatePart {
            element: Some(ElementId(1)),
            object: "box1/box1_box".into(),
            script: "box1".into(),
            name: "box1_box".into(),
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [60.0, 60.0, 80.0],
            origin: [30.0, 30.0, 0.0],
            // Model frame (Y up, Z front) -> plate frame (Z up, Y back):
            // plate = [x, -z, y] => model_from_printer = [[1,0,0,0],[0,0,1,0],[0,-1,0,0]]
            model_from_printer: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, -1.0, 0.0, 0.0],
            ],
            ..Default::default()
        };
        state.plate.parts.push(part);
        state.apply_core(&ShellAction::SelectOnly(ElementId(1)));

        // Right face (+X at x=60, plate y in [0, 60] => model z in [-60, 0], plate z in [0, 80] => model y in [0, 80])
        // with a small 6mm corner fillet at the top-back corner (y=60, z=80) tessellated into 16 points,
        // while the 4 straight edges have only 2 points each (matching B-rep PickView.outline!).
        let mut fillet_arc = Vec::new();
        for i in 0..=15 {
            let a = (i as f64 / 15.0) * std::f64::consts::FRAC_PI_2;
            let py = 54.0 + 6.0 * a.sin();
            let pz = 74.0 + 6.0 * a.cos();
            fillet_arc.push([60.0, pz, -py]);
        }
        let edges = vec![
            vec![[60.0, 0.0, 0.0], [60.0, 0.0, -60.0]],          // bottom straight edge (2 pts)
            vec![[60.0, 0.0, -60.0], [60.0, 74.0, -60.0]],       // right straight edge (2 pts)
            fillet_arc,                                          // tiny top-right corner fillet (16 pts!)
            vec![[60.0, 80.0, -54.0], [60.0, 80.0, 0.0]],        // top straight edge (2 pts)
            vec![[60.0, 80.0, 0.0], [60.0, 0.0, 0.0]],           // left straight edge (2 pts)
        ];
        // 1. With open B-rep edge polylines only (`surface: None`), gizmo must still sit near face center (~[60, 30, 40]),
        // NOT pulled onto the 16-vertex corner fillet at [60, 58, 78].
        state.picks.list = std::sync::Arc::new(vec![crate::tools::picks::PickView {
            id: "p_right".into(),
            kind: "face".into(),
            label: "face box1_box.right".into(),
            object: "box1/box1_box".into(),
            at: Some(([60.0, 20.0, -20.0], [1.0, 0.0, 0.0])),
            bounds: None,
            outline: std::sync::Arc::new(edges.clone()),
            surface: None,
            tint: Vec::new(),
        }]);
        let face_outline = FabPartGizmo::wanted(&state).unwrap().face.unwrap();
        assert!((face_outline.origin[0] - 60.0).abs() < 1e-4, "on +X face plane: {:?}", face_outline.origin);
        assert!((face_outline.origin[1] - 30.0).abs() < 1.5, "centered in Y, not pulled to corner: {:?}", face_outline.origin);
        assert!((face_outline.origin[2] - 40.0).abs() < 1.5, "centered in Z, not pulled to corner: {:?}", face_outline.origin);

        // 2. With triangulated `surface` mesh populated, gizmo uses exact area-weighted triangle centroid.
        let mut verts = vec![
            [60.0, 0.0, 0.0],
            [60.0, 0.0, -60.0],
            [60.0, 74.0, -60.0],
            [60.0, 80.0, -54.0],
            [60.0, 80.0, 0.0],
        ];
        let mut tris = vec![0u32, 1, 2, 0, 2, 3, 0, 3, 4];
        // Add dense tiny triangles right near the corner fillet to prove triangle count doesn't bias centroid.
        for i in 0..12 {
            let base = verts.len() as u32;
            let t0 = i as f64 / 12.0;
            let t1 = (i + 1) as f64 / 12.0;
            verts.push([60.0, 74.0 + 6.0 * t0, -60.0 + 6.0 * t0]);
            verts.push([60.0, 74.0 + 6.0 * t1, -60.0 + 6.0 * t1]);
            verts.push([60.0, 74.0 + 6.0 * (0.5 * (t0 + t1)), -59.5]);
            tris.extend_from_slice(&[base, base + 1, base + 2]);
        }
        state.picks.list = std::sync::Arc::new(vec![crate::tools::picks::PickView {
            id: "p_right".into(),
            kind: "face".into(),
            label: "face box1_box.right".into(),
            object: "box1/box1_box".into(),
            at: Some(([60.0, 20.0, -20.0], [1.0, 0.0, 0.0])),
            bounds: None,
            outline: std::sync::Arc::new(edges),
            surface: Some(std::sync::Arc::new(crate::tools::picks::PickSurface {
                positions: verts,
                indices: tris,
            })),
            tint: Vec::new(),
        }]);
        let face_surf = FabPartGizmo::wanted(&state).unwrap().face.unwrap();
        assert!((face_surf.origin[0] - 60.0).abs() < 1e-4, "on +X face plane: {:?}", face_surf.origin);
        assert!((face_surf.origin[1] - 30.0).abs() < 1.5, "surface centroid centered in Y: {:?}", face_surf.origin);
        assert!((face_surf.origin[2] - 40.0).abs() < 1.5, "surface centroid centered in Z: {:?}", face_surf.origin);
    }

    #[test]
    fn balanced_scale_snap_locks_equal_axes_and_shift_deactivates_it() {
        // Rectangular box (60 x 30 x 20, uniform scale 1): scaling X near 30mm snaps to exact square base (0.5).
        let snapped = snap_balanced_axis_factor(0, 0.515, [60.0, 30.0, 20.0], [1.0, 1.0, 1.0], false);
        assert!((snapped - 0.5).abs() < 1e-9, "X should snap to 30/60=0.5, got {snapped}");
        // Holding Shift disables the balanced-state snap.
        let free = snap_balanced_axis_factor(0, 0.515, [60.0, 30.0, 20.0], [1.0, 1.0, 1.0], true);
        assert!((free - 0.515).abs() < 1e-9, "Shift must disable balanced snap, got {free}");

        // Elliptical cylinder (tessellated extents 59.8 x 30.0 x 20.0, scale [1.5, 0.75, 1.0]):
        // scaling X toward circular snaps to exact equal placement scale (0.75 / 1.5 = 0.5).
        let cyl = snap_balanced_axis_factor(0, 0.51, [59.8, 30.0, 20.0], [1.5, 0.75, 1.0], false);
        assert!((cyl - 0.5).abs() < 1e-9, "elliptical cylinder must snap to exact equal scale 0.5, got {cyl}");

        // Square-base box (30 x 30 x 20): scaling XY plane toward 20mm snaps to cube (20/30).
        let cube = snap_balanced_plane_factor(2, 0.68, [30.0, 30.0, 20.0], false);
        assert!((cube - (20.0 / 30.0)).abs() < 1e-9, "XY plane scale should snap square base to cube: {cube}");
        let cube_shift = snap_balanced_plane_factor(2, 0.68, [30.0, 30.0, 20.0], true);
        assert!((cube_shift - 0.68).abs() < 1e-9, "Shift disables plane balanced snap: {cube_shift}");
    }

    #[test]
    fn rotation_rings_all_share_mid_pivot_and_concentric_sphere() {
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        state.view.camera_mut(pane).eye = vec3(0.30, -0.30, 0.25);
        state.view.camera_mut(pane).target = vec3(0.10, 0.08, 0.03);
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(900.0, 650.0) };
        let proj = ViewProjector::new(*state.view.camera(pane), rect);

        let base = [100.0, 80.0, 0.0];
        let size = [90.0, 50.0, 60.0];
        let tilt_mid = [base[0], base[1], base[2] + size[2] * 0.5];
        let ppm = proj.points_per_meter_at(mm_to_world(base));
        let len_mm = 90.0 / ppm * 1000.0;
        let r = rotation_ring_radius(size, len_mm);
        let (ring, tilt) = rotation_rings(&proj, tilt_mid, r, true);
        assert_eq!(ring.len(), 65);
        assert_eq!(tilt[0].len(), 65);
        assert_eq!(tilt[1].len(), 65);

        // Blue Z ring meets Green Y ring at ±X, Blue Z ring meets Red X ring at ±Y,
        // and Red X ring meets Green Y ring at ±Z — all on one concentric sphere around `tilt_mid`.
        assert!((ring[0] - tilt[1][0]).length() < 1e-6, "Z and Y rings must meet at +X");
        assert!((ring[32] - tilt[1][32]).length() < 1e-6, "Z and Y rings must meet at -X");
        assert!((ring[16] - tilt[0][0]).length() < 1e-6, "Z and X rings must meet at +Y");
        assert!((ring[48] - tilt[0][32]).length() < 1e-6, "Z and X rings must meet at -Y");
        assert!((tilt[0][16] - tilt[1][16]).length() < 1e-6, "X and Y rings must meet at +Z");
        assert!((tilt[0][48] - tilt[1][48]).length() < 1e-6, "X and Y rings must meet at -Z");

        // Blue ring must sit at `tilt_mid` (z = 30 mm), not locked to the floor (z = 0 mm).
        let floor_pt = proj.project(mm_to_world([base[0] + r, base[1], base[2]])).unwrap();
        assert!((ring[0] - floor_pt).length() > 10.0, "blue ring must sit at mid-height, not on the floor");
    }

    #[test]
    fn default_3d_gizmo_shows_move_only_and_center_click_pie_toggles_handles() {
        use crate::ui::shell::tests::PartTest;
        use std::cell::Cell;

        let mut test = PartTest::new(|vm| {
            script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabPartGizmo{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.view.camera_mut(PaneId::PLATE_ZERO).eye = vec3(0.32, -0.32, 0.28);
            s.view.camera_mut(PaneId::PLATE_ZERO).target = vec3(0.10, 0.08, 0.02);
            s.plate.parts.push(PlatePart {
                object: "box1/box1".into(),
                script: "box1".into(),
                name: "box1".into(),
                element: Some(ElementId(1)),
                origin: [100.0, 80.0, 0.0],
                min_mm: [80.0, 60.0, 0.0],
                max_mm: [120.0, 100.0, 40.0],
                ..Default::default()
            });
            s.apply_core(&ShellAction::SelectOnly(ElementId(1)));
        }
        test.draw_sized(dvec2(1000.0, 700.0));

        // 1. By default only Move axes are active; Rotate, Scale, and Extrude are off.
        {
            let s = test.state.borrow();
            assert_eq!(s.ui.gizmo_handles, GizmoHandles { move_axes: true, rotate: false, scale: false, extrude: false });
            assert_eq!(groups(s.ui.gizmo, s.ui.gizmo_handles, false), (true, false, false));
            let g = test.root.borrow::<FabPartGizmo>().unwrap();
            let sh = g.shapes.as_ref().expect("gizmo shapes built");
            assert_eq!(g.handle_at(&test.cx, &s, sh.centre), Some(Handle::MoveFree));
            let ring_pt = sh.ring[0];
            assert_eq!(g.handle_at(&test.cx, &s, ring_pt), None, "Rotate ring not hittable while Rotate is off");
            let scale_pt = sh.scale.unwrap();
            assert_eq!(g.handle_at(&test.cx, &s, scale_pt), None, "Scale handle not hittable while Scale is off");
        }

        // 2. Clicking the center square opens the 3-slice pie menu without nudging the part.
        let centre = test.root.borrow::<FabPartGizmo>().unwrap().shapes.as_ref().unwrap().centre;
        let click_center = |test: &mut PartTest, time: f64| {
            test.cx.fingers.first_mouse_button = Some((MouseButton::PRIMARY, WindowId(1, 1)));
            let down = Event::MouseDown(MouseDownEvent { abs: centre, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Cell::new(Area::Empty), time });
            {
                let mut state = test.state.borrow_mut();
                test.root.handle_event(&mut test.cx, &down, &mut Scope::with_data(&mut *state));
            }
            let up = Event::MouseUp(MouseUpEvent { abs: centre + dvec2(1.0, 0.5), button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: time + 0.02 });
            {
                let mut state = test.state.borrow_mut();
                test.root.handle_event(&mut test.cx, &up, &mut Scope::with_data(&mut *state));
            }
            test.cx.fingers.first_mouse_button = None;
        };
        click_center(&mut test, 1.0);
        assert!(pie_active(), "center click opens gizmo pie menu");
        assert!(test.state.borrow().scene_state.nudge_of(Some(ElementId(1))) == POSE_IDENTITY, "center click does not nudge part");
        let pie_centre = test.root.borrow::<FabPartGizmo>().unwrap().pie.expect("pie open").centre;
        assert!(!test.root.borrow::<FabPartGizmo>().unwrap().pie.unwrap().has_extrude, "3D part pie has 3 slices (no Extrude)");

        // 3. Plain-clicking Rotate (East) switches exclusively to Rotate and closes the pie.
        let rotate_pt = pie_centre + PieSlice::Rotate.dir() * PIE_RADIUS;
        {
            let mut state = test.state.borrow_mut();
            let mut g = test.root.borrow_mut::<FabPartGizmo>().unwrap();
            let down = Event::MouseDown(MouseDownEvent {
                abs: rotate_pt,
                button: MouseButton::PRIMARY,
                window_id: WindowId(1, 1),
                modifiers: Default::default(),
                handled: Cell::new(Area::Empty),
                time: 1.1,
            });
            assert!(g.take_pie_event(&mut test.cx, &down, &mut state));
        }
        assert!(!pie_active(), "plain click closes the pie");
        assert_eq!(test.state.borrow().ui.gizmo_handles, GizmoHandles { move_axes: false, rotate: true, scale: false, extrude: false });
        test.draw_sized(dvec2(1000.0, 700.0));
        {
            let s = test.state.borrow();
            let g = test.root.borrow::<FabPartGizmo>().unwrap();
            let sh = g.shapes.as_ref().unwrap();
            assert_eq!(g.handle_at(&test.cx, &s, sh.centre), Some(Handle::MoveFree), "center hub remains clickable when Move is OFF");
            assert_eq!(g.handle_at(&test.cx, &s, sh.ring[0]), Some(Handle::Turn), "Rotate ring now active & hittable");
        }

        // 4. Shift+clicking Scale and Move activates multiple modes simultaneously; releasing Shift closes the pie.
        click_center(&mut test, 2.0);
        assert!(pie_active());
        let scale_pt = pie_centre + PieSlice::Scale.dir() * PIE_RADIUS;
        let move_pt = pie_centre + PieSlice::Move.dir() * PIE_RADIUS;
        {
            let mut state = test.state.borrow_mut();
            let mut g = test.root.borrow_mut::<FabPartGizmo>().unwrap();
            let shift = KeyModifiers { shift: true, ..Default::default() };
            assert!(g.take_pie_event(&mut test.cx, &Event::MouseDown(MouseDownEvent { abs: scale_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: shift, handled: Cell::new(Area::Empty), time: 2.1 }), &mut state));
            assert!(pie_active(), "Shift+click keeps pie open for additional multi-mode toggles");
            assert!(g.take_pie_event(&mut test.cx, &Event::MouseDown(MouseDownEvent { abs: move_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: shift, handled: Cell::new(Area::Empty), time: 2.2 }), &mut state));
            assert!(pie_active());
            g.take_pie_event(&mut test.cx, &Event::KeyUp(KeyEvent { key_code: KeyCode::Shift, is_repeat: false, modifiers: Default::default(), time: 2.3 }), &mut state);
        }
        assert!(!pie_active(), "releasing Shift after multi-mode toggles closes the pie");
        assert_eq!(test.state.borrow().ui.gizmo_handles, GizmoHandles { move_axes: true, rotate: true, scale: true, extrude: false });

        // 5. Plain-clicking Move collapses back from multi-mode to Move only, and Shift+clicking
        //    the sole active mode refuses to leave zero modes active.
        click_center(&mut test, 2.5);
        assert!(pie_active());
        {
            let mut state = test.state.borrow_mut();
            let mut g = test.root.borrow_mut::<FabPartGizmo>().unwrap();
            assert!(g.take_pie_event(&mut test.cx, &Event::MouseDown(MouseDownEvent { abs: move_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Cell::new(Area::Empty), time: 2.6 }), &mut state));
        }
        assert!(!pie_active());
        assert_eq!(test.state.borrow().ui.gizmo_handles, GizmoHandles { move_axes: true, rotate: false, scale: false, extrude: false });

        click_center(&mut test, 2.7);
        assert!(pie_active());
        {
            let mut state = test.state.borrow_mut();
            let mut g = test.root.borrow_mut::<FabPartGizmo>().unwrap();
            let shift = KeyModifiers { shift: true, ..Default::default() };
            assert!(g.take_pie_event(&mut test.cx, &Event::MouseDown(MouseDownEvent { abs: move_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: shift, handled: Cell::new(Area::Empty), time: 2.75 }), &mut state));
            g.take_pie_event(&mut test.cx, &Event::KeyUp(KeyEvent { key_code: KeyCode::Shift, is_repeat: false, modifiers: Default::default(), time: 2.8 }), &mut state);
        }
        assert!(!pie_active());
        assert_eq!(
            test.state.borrow().ui.gizmo_handles,
            GizmoHandles { move_axes: true, rotate: false, scale: false, extrude: false },
            "Shift+clicking the only active mode keeps it active so at least one mode is always on"
        );

        // 6. Dragging the center square >= 5 px when Move is ON still initiates MoveFree drag (not pie menu).
        test.draw_sized(dvec2(1000.0, 700.0));
        {
            test.cx.fingers.first_mouse_button = Some((MouseButton::PRIMARY, WindowId(1, 1)));
            let mut state = test.state.borrow_mut();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: centre, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Cell::new(Area::Empty), time: 3.0 }),
                Event::MouseMove(MouseMoveEvent { abs: centre + dvec2(24.0, 10.0), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Cell::new(Area::Empty), time: 3.05, lock_delta: DVec2::default() }),
            ] {
                test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *state));
            }
            let g = test.root.borrow::<FabPartGizmo>().unwrap();
            assert!(g.drag.as_ref().is_some_and(|d| d.handle == Handle::MoveFree), "dragging center past threshold enters MoveFree");
            assert!(!pie_active(), "dragging center does not open pie menu");
        }
        // Clean up drag.
        {
            let mut state = test.state.borrow_mut();
            let up = Event::MouseUp(MouseUpEvent { abs: centre + dvec2(24.0, 10.0), button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 3.1 });
            test.root.handle_event(&mut test.cx, &up, &mut Scope::with_data(&mut *state));
            test.cx.fingers.first_mouse_button = None;
        }

        // 7. Face pie exposes 4 slices including Extrude (South): plain click solos Extrude,
        //    falling back cleanly to Move on whole parts (`is_face = false`), and Escape dismisses.
        {
            let mut state = test.state.borrow_mut();
            let mut g = test.root.borrow_mut::<FabPartGizmo>().unwrap();
            g.open_pie(&mut test.cx, dvec2(450.0, 350.0), true, PieOwner::Part3d);
            assert!(g.pie.unwrap().has_extrude);
            let ex_pt = g.pie.unwrap().centre + PieSlice::Extrude.dir() * PIE_RADIUS;
            assert!(g.take_pie_event(&mut test.cx, &Event::MouseDown(MouseDownEvent { abs: ex_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Cell::new(Area::Empty), time: 4.0 }), &mut state));
            assert_eq!(state.ui.gizmo_handles, GizmoHandles { move_axes: false, rotate: false, scale: false, extrude: true });
            assert_eq!(groups(state.ui.gizmo, state.ui.gizmo_handles, false), (true, false, false), "whole part falls back to Move when only face Extrude was soloed");
            assert!(!pie_active());

            g.open_pie(&mut test.cx, dvec2(450.0, 350.0), true, PieOwner::Part3d);
            assert!(g.take_pie_event(&mut test.cx, &Event::KeyDown(KeyEvent { key_code: KeyCode::Escape, is_repeat: false, modifiers: Default::default(), time: 4.1 }), &mut state));
            assert!(!pie_active(), "Escape closes gizmo pie");
        }
    }

    #[test]
    fn sketch_gizmo_pie_request_opens_shared_pie_and_closes_when_sketch_deselected() {
        use crate::ui::shell::tests::PartTest;
        use std::cell::Cell;

        let mut test = PartTest::new(|vm| {
            script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabPartGizmo{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.tool = Tool::Sketch;
            s.plate.sketches.push(SketchSpline {
                instance: "sketch1".into(),
                name: "circle1".into(),
                points: vec![[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]],
                z: 0.0,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: None,
                project: None,
            });
        }
        crate::tools::session::with(|s| {
            s.sketch = crate::tools::sketch::SketchDraft::default();
            s.sketch.selected.push(("sketch1".into(), "circle1".into()));
        });
        test.draw_sized(dvec2(1000.0, 700.0));

        // 1. Receiving GizmoPieRequest from the sketch gizmo center opens the pie with no 3D part selected.
        let req_at = dvec2(460.0, 340.0);
        let acts = test.cx.capture_actions(|cx| {
            cx.action(GizmoPieRequest { pane: PaneId::PLATE_ZERO, at: req_at, has_extrude: true });
        });
        {
            let mut state = test.state.borrow_mut();
            test.root.handle_event(&mut test.cx, &Event::Actions(acts), &mut Scope::with_data(&mut *state));
        }
        assert!(pie_active(), "GizmoPieRequest opens shared pie menu for selected 2D sketch");
        assert_eq!(pie_anchor(), Some((PaneId::PLATE_ZERO, req_at)));
        test.draw_sized(dvec2(1000.0, 700.0));
        assert!(pie_active(), "drawing with no 3D part keeps Sketch pie open while sketch widget is active");

        // 2. Plain click switches exclusively to Extrude; Shift+click adds Rotate; at least 1 stays on.
        {
            let mut state = test.state.borrow_mut();
            let mut g = test.root.borrow_mut::<FabPartGizmo>().unwrap();
            let ex_pt = g.pie.unwrap().centre + PieSlice::Extrude.dir() * PIE_RADIUS;
            assert!(g.take_pie_event(&mut test.cx, &Event::MouseDown(MouseDownEvent { abs: ex_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Cell::new(Area::Empty), time: 1.0 }), &mut state));
            assert_eq!(state.ui.gizmo_handles, GizmoHandles { move_axes: false, rotate: false, scale: false, extrude: true });
        }
        assert!(!pie_active(), "plain click switches mode and closes sketch pie");

        // 3. Re-open and Shift+click Rotate to combine Extrude + Rotate, then clear sketch selection -> closes pie.
        let acts2 = test.cx.capture_actions(|cx| {
            cx.action(GizmoPieRequest { pane: PaneId::PLATE_ZERO, at: req_at, has_extrude: true });
        });
        {
            let mut state = test.state.borrow_mut();
            test.root.handle_event(&mut test.cx, &Event::Actions(acts2), &mut Scope::with_data(&mut *state));
            let mut g = test.root.borrow_mut::<FabPartGizmo>().unwrap();
            let rot_pt = g.pie.unwrap().centre + PieSlice::Rotate.dir() * PIE_RADIUS;
            let shift = KeyModifiers { shift: true, ..Default::default() };
            assert!(g.take_pie_event(&mut test.cx, &Event::MouseDown(MouseDownEvent { abs: rot_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: shift, handled: Cell::new(Area::Empty), time: 2.0 }), &mut state));
            assert_eq!(state.ui.gizmo_handles, GizmoHandles { move_axes: false, rotate: true, scale: false, extrude: true });
        }
        assert!(pie_active(), "Shift+click keeps sketch pie open");

        crate::tools::session::with(|s| { s.sketch = crate::tools::sketch::SketchDraft::default(); });
        test.draw_sized(dvec2(1000.0, 700.0));
        assert!(!pie_active(), "deselecting the 2D sketch automatically closes the pie menu");
    }

    #[test]
    fn extruded_text_can_rotate_on_all_three_axes_via_gizmo_and_modal_keys() {
        use crate::ui::shell::tests::PartTest;

        let mut test = PartTest::new(|vm| {
            script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabPartGizmo{} });
            WidgetRef::script_from_value(vm, value)
        });
        let el = ElementId(42);
        let text = SketchText {
            text: "FAB".into(),
            size: 14.0,
            center: [100.0, 80.0],
            turn: 0.0,
            ..Default::default()
        };
        let base_spline = SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            points: text.bounding_box_points(),
            z: 0.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: Some(text.clone()),
            plane: None,
            project: None,
        };
        let make = SketchMake::Extrude {
            of: "spline1".into(),
            height: 4.0,
            top: 0.0,
            bottom: 0.0,
            top_chamfer: false,
            bottom_chamfer: false,
            taper: [1.0, 1.0],
            twist: 0.0,
        };
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetModeling(true));
            s.tool = Tool::Select;
            s.ui.gizmo = GizmoMode::Off;
            s.ui.gizmo_handles = GizmoHandles { move_axes: false, rotate: true, scale: false, extrude: false };
            s.plate.sketches.push(base_spline.clone());
            s.plate.sketch_solids.push(("sketch1".into(), "extrude1".into(), make.clone()));
            s.plate.parts.push(PlatePart {
                object: "sketch1/extrude1".into(),
                script: "sketch1".into(),
                name: "extrude1".into(),
                element: Some(el),
                min_mm: [85.0, 73.0, 0.0],
                max_mm: [115.0, 87.0, 4.0],
                printed: true,
                ..Default::default()
            });
            s.scene_state.selection.set.insert(el);
            s.scene_state.selection.active = Some(el);
        }
        test.draw_sized(dvec2(1000.0, 700.0));

        // 1. Extruded text gizmo exposes all 3 orthogonal rotation rings (Z, X, Y).
        {
            let g = test.root.borrow::<FabPartGizmo>().unwrap();
            let sh = g.shapes.as_ref().expect("part gizmo shapes built for extruded text");
            assert!(!sh.ring.is_empty(), "Z rotation ring present on extruded text");
            assert!(!sh.tilt[0].is_empty(), "X rotation ring present on extruded text");
            assert!(!sh.tilt[1].is_empty(), "Y rotation ring present on extruded text");
        }

        // 2. spline_posed preserves SketchText across X (+90°), Y (+45°), Z (+30°), and 180° flip.
        let pivot = mm_to_world([100.0, 80.0, 2.0]);
        let tilted_x = spline_posed(&base_spline, &pose_tilt(pivot, 0, 90.0));
        let pl_x = tilted_x.plane.expect("X tilt promotes horizontal text to 3D SketchPlane");
        assert_eq!(tilted_x.text.as_ref().map(|t| t.text.as_str()), Some("FAB"));
        assert!((pl_x.origin[0] - 100.0).abs() < 1e-2 && (pl_x.origin[1] - 82.0).abs() < 1e-2 && (pl_x.origin[2] - 2.0).abs() < 1e-2, "origin rotated about mid pivot: {:?}", pl_x.origin);
        assert!((pl_x.u[0] - 1.0).abs() < 1e-4 && (pl_x.v[2] - 1.0).abs() < 1e-4 && (pl_x.normal[1] + 1.0).abs() < 1e-4, "X +90° basis: {pl_x:?}");

        let tilted_xy = spline_posed(&tilted_x, &pose_tilt(pivot, 1, 45.0));
        let pl_xy = tilted_xy.plane.expect("Y tilt keeps 3D SketchPlane");
        assert_eq!(tilted_xy.text.as_ref().map(|t| t.text.as_str()), Some("FAB"));
        let cross_xy = [
            pl_xy.u[1] * pl_xy.v[2] - pl_xy.u[2] * pl_xy.v[1],
            pl_xy.u[2] * pl_xy.v[0] - pl_xy.u[0] * pl_xy.v[2],
            pl_xy.u[0] * pl_xy.v[1] - pl_xy.u[1] * pl_xy.v[0],
        ];
        assert!((cross_xy[0] - pl_xy.normal[0]).abs() < 1e-4 && (cross_xy[1] - pl_xy.normal[1]).abs() < 1e-4 && (cross_xy[2] - pl_xy.normal[2]).abs() < 1e-4, "right-handed orthonormal plane after XY tilt");

        let tilted_xyz = spline_posed(&tilted_xy, &pose_turn_shift(pivot, 30.0, vec3(0.0, 0.0, 0.0)));
        assert!(tilted_xyz.plane.is_some() && tilted_xyz.text.as_ref().map(|t| t.text.as_str()) == Some("FAB"));

        let flipped_180 = spline_posed(&base_spline, &pose_tilt(pivot, 0, 180.0));
        let pl_180 = flipped_180.plane.expect("180° X flip promotes to inverted 3D SketchPlane");
        assert!((pl_180.normal[2] + 1.0).abs() < 1e-4, "180° flip points normal to -Z: {:?}", pl_180.normal);

        // 3. Modal R -> X / Y / Z switches handles on extruded text and commits PartAction::SketchMove with tilted plane.
        let start_acts = test.cx.capture_actions(|cx| { cx.action(GizmoModal::Start(1)); });
        {
            let mut state = test.state.borrow_mut();
            test.root.handle_event(&mut test.cx, &Event::Actions(start_acts), &mut Scope::with_data(&mut *state));
            let g = test.root.borrow::<FabPartGizmo>().unwrap();
            assert_eq!(g.drag.as_ref().map(|d| d.handle), Some(Handle::Turn));
        }
        let x_acts = test.cx.capture_actions(|cx| { cx.action(GizmoModal::Axis { axis: 0, plane: false }); });
        {
            let mut state = test.state.borrow_mut();
            test.root.handle_event(&mut test.cx, &Event::Actions(x_acts), &mut Scope::with_data(&mut *state));
            let g = test.root.borrow::<FabPartGizmo>().unwrap();
            assert_eq!(g.drag.as_ref().map(|d| d.handle), Some(Handle::Tilt(0)), "modal R -> X switches extruded text to Tilt(0)");
        }
        let y_acts = test.cx.capture_actions(|cx| { cx.action(GizmoModal::Axis { axis: 1, plane: false }); });
        {
            let mut state = test.state.borrow_mut();
            test.root.handle_event(&mut test.cx, &Event::Actions(y_acts), &mut Scope::with_data(&mut *state));
            let mut g = test.root.borrow_mut::<FabPartGizmo>().unwrap();
            assert_eq!(g.drag.as_ref().map(|d| d.handle), Some(Handle::Tilt(1)), "modal R -> Y switches extruded text to Tilt(1)");
            g.drag.as_mut().unwrap().turn = 45.0;
        }
        let fin = test.cx.capture_actions(|cx| { cx.action(GizmoModal::Finish(true)); });
        let commit_acts = test.cx.capture_actions(|cx| {
            let mut state = test.state.borrow_mut();
            test.root.handle_event(cx, &Event::Actions(fin), &mut Scope::with_data(&mut *state));
        });
        let moved = commit_acts.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchMove { instance, splines, .. }) => Some((instance.clone(), splines.clone())),
            _ => None,
        }).expect("committing Y tilt on extruded text emits PartAction::SketchMove");
        assert_eq!(moved.0, "sketch1");
        assert_eq!(moved.1.len(), 1);
        assert!(moved.1[0].plane.is_some(), "committed SketchMove promotes text spline to 3D SketchPlane");
        assert_eq!(moved.1[0].text.as_ref().map(|t| t.text.as_str()), Some("FAB"));
    }

    #[test]
    fn cylindrical_face_extrude_preview_expands_concentrically() {
        let r = 50.0_f64;
        let len = 40.0_f64;
        let segs = 32usize;
        let mk_ring = |x: f64| -> Vec<[f64; 3]> {
            (0..=segs)
                .map(|i| {
                    let a = i as f64 / segs as f64 * std::f64::consts::TAU;
                    [x, r * a.cos(), r * a.sin()]
                })
                .collect()
        };
        let outline = vec![mk_ring(0.0), mk_ring(len), vec![[0.0, r, 0.0], [len, r, 0.0]]];
        let cyl = crate::tools::face_inset::detect_cylinder_inset(&outline, Some([len * 0.5, r, 0.0]))
            .expect("detects cylindrical band");
        let face = FaceTarget {
            picks: vec!["p0".into()],
            label: "wall".into(),
            object: "p/extrude1".into(),
            origin: [len * 0.5, r, 0.0],
            frame: face_basis([0.0, 1.0, 0.0]),
            half_uv: [r, len * 0.5],
            outline: outline.clone(),
            cylinder: Some(cyl),
            radial_sign: 1.0,
        };
        let drag = Drag {
            handle: Handle::Extrude,
            part: 0,
            object: face.object.clone(),
            feature: None,
            face: Some(face.clone()),
            face_anchor: face.origin,
            extrude_by: 15.0,
            start_plate: [0.0; 2],
            start_screen: dvec2(0.0, 0.0),
            start_z: 0.0,
            base: POSE_IDENTITY,
            pivot: face.origin,
            start_min_z: 0.0,
            origin: face.origin,
            dropped: false,
            rotate: 0.0,
            scale: [1.0; 3],
            start_size: [100.0, 40.0, 0.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            centre: dvec2(0.0, 0.0),
            along: dvec2(1.0, 0.0),
            offset: [0.0; 3],
            turn: 0.0,
            by: [1.0; 3],
            prev_angle: 0.0,
            accum_angle: 0.0,
            fine: [Fine::new(0.0); 3],
            pointer: dvec2(0.0, 0.0),
            sent: None,
        };
        // Every point on both rims expands concentrically from R=50 to R=65 while keeping X fixed.
        for x in [0.0, len] {
            for i in 0..segs {
                let a = i as f64 / segs as f64 * std::f64::consts::TAU;
                let p0 = [x, r * a.cos(), r * a.sin()];
                let p1 = FabPartGizmo::face_preview_point(&face, &drag, p0);
                assert!((p1[0] - x).abs() < 1e-6, "axial coord unchanged: {p0:?} -> {p1:?}");
                let r1 = p1[1].hypot(p1[2]);
                assert!((r1 - (r + 15.0)).abs() < 1e-6, "radius expanded concentrically to 65: got {r1}");
            }
        }
        // Inner bore wall (radial_sign = -1.0): positive extrude shrinks radius toward axis (50 -> 35).
        let mut bore = face.clone();
        bore.radial_sign = -1.0;
        let p_in = FabPartGizmo::face_preview_point(&bore, &drag, [0.0, r, 0.0]);
        assert!((p_in[1].hypot(p_in[2]) - (r - 15.0)).abs() < 1e-6, "bore shrinks inward concentrically");
    }
}
