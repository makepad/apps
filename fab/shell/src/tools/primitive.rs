//! Interactive 3D primitive placement tool (`Tool::Primitive`).
//!
//! Selecting a 3D primitive from the toolbar or menu arms this tool without creating an object
//! immediately. Moving the pointer previews the primitive on the bed (or on top of a hovered
//! part's top face); a click places it with default dimensions, and a click-and-drag sizes its
//! footprint live in 3D before committing [`PartAction::AddPrimitive`] and returning to
//! `Tool::Select`, where the newly created part is selected so its parameter widgets appear.

use crate::api::*;
use crate::api::PaneId;
use crate::tools::session;
use makepad_widgets_core::*;

/// Pointer travel (screen points) beyond which a press becomes a drag rather than a click.
const DRAG_SLOP: f64 = 4.0;
/// Minimum horizontal drag distance (plate mm) to override default primitive dimensions.
const MIN_DRAG_MM: f64 = 1.0;
/// Far reach (mm) when dragging past the horizon over a bounded bed.
const PAST_THE_BED: f64 = 1e6;

/// In-flight interactive primitive placement state, shared between `ToolSet` and `FabToolOverlay`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrimitiveDraft {
    /// Current hovered placement target: `(plate_xy_mm, z_mm, on_surface)`.
    pub hover: Option<([f64; 2], f64, bool)>,
    /// Screen position of the active primary press.
    pub down_pos: Option<DVec2>,
    /// Locked anchor point (plate mm) on the active placement plane while pressing/dragging.
    pub anchor: Option<[f64; 2]>,
    /// Current pointer point (plate mm) on the locked placement plane while dragging.
    pub current: Option<[f64; 2]>,
    /// Locked placement plane elevation (plate mm).
    pub z: f64,
    /// Whether the locked plane sits on top of an existing part surface.
    pub on_surface: bool,
    /// True once pointer travel exceeded [`DRAG_SLOP`] and plane span >= [`MIN_DRAG_MM`].
    pub dragged: bool,
    /// True while Alt is held (Box draws center-out around the anchor instead of corner-to-corner).
    pub centered: bool,
}

impl PrimitiveDraft {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn clear_drag(&mut self) {
        self.down_pos = None;
        self.anchor = None;
        self.current = None;
        self.dragged = false;
        self.centered = false;
    }

    pub fn is_pressed(&self) -> bool {
        self.anchor.is_some()
    }
}

/// Resolved 3D preview geometry shared between the live viewport overlay and the committed action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewSpec {
    pub kind: PrimitiveKind,
    /// Center on the placement plane (plate XY, mm).
    pub at: [f64; 2],
    /// Base elevation (plate Z, mm).
    pub z: f64,
    /// Effective dimensions (either default preset dimensions or live dragged dimensions).
    pub size: PrimitiveSize,
    /// True while actively dragging a custom size; false during hover preview or click.
    pub dragging: bool,
    /// Anchor point on the placement plane during an active drag (for radial/diagonal guides).
    pub anchor: Option<[f64; 2]>,
    /// Current pointer point on the placement plane during an active drag.
    pub cursor: Option<[f64; 2]>,
    /// True when resting on an existing 3D part surface rather than the bed.
    pub on_surface: bool,
}

/// Round a dimension cleanly to 0.1 mm for readable Splash scripts and crisp overlay readouts.
pub fn round1(v: f64) -> f64 {
    let r = (v * 10.0).round() / 10.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

/// Split a Torus outer radius into `(major_radius, tube_radius)` so `major + tube == outer`
/// and the default outer radius `18.0 mm` yields `(14.0, 4.0)`.
pub fn torus_major_tube(outer_radius: f64) -> (f64, f64) {
    let outer = outer_radius.max(2.5);
    let major = round1((outer * 0.78).max(1.5));
    let tube = round1((outer - major).clamp(0.5, major * 0.85));
    (major, tube)
}

/// Default click-to-place dimensions (plate mm) matching Fab's primitive presets.
pub fn default_size(kind: PrimitiveKind) -> PrimitiveSize {
    match kind {
        PrimitiveKind::Box => PrimitiveSize::Box { width: 20.0, depth: 20.0, height: 20.0 },
        PrimitiveKind::Cylinder => PrimitiveSize::Radial { radius: 10.0, height: Some(20.0) },
        PrimitiveKind::Sphere => PrimitiveSize::Radial { radius: 12.0, height: None },
        PrimitiveKind::Cone => PrimitiveSize::Radial { radius: 12.0, height: Some(24.0) },
        PrimitiveKind::Torus => PrimitiveSize::Radial { radius: 18.0, height: None },
        PrimitiveKind::Loft => PrimitiveSize::Radial { radius: 12.0, height: Some(24.0) },
        PrimitiveKind::Sweep => PrimitiveSize::Radial { radius: 10.0, height: Some(30.0) },
        PrimitiveKind::Revolve => PrimitiveSize::Radial { radius: 12.0, height: Some(24.0) },
    }
}

/// Compute center and size from a drag between `anchor` and `current` (plate mm).
pub fn drag_spec(kind: PrimitiveKind, anchor: [f64; 2], current: [f64; 2], centered: bool) -> ([f64; 2], PrimitiveSize) {
    match kind {
        PrimitiveKind::Box => {
            if centered {
                let w = round1(((current[0] - anchor[0]).abs() * 2.0).clamp(2.0, 400.0));
                let d = round1(((current[1] - anchor[1]).abs() * 2.0).clamp(2.0, 400.0));
                let h = round1(((w + d) * 0.5).clamp(2.0, 200.0));
                (anchor, PrimitiveSize::Box { width: w, depth: d, height: h })
            } else {
                let w = round1((current[0] - anchor[0]).abs().clamp(2.0, 400.0));
                let d = round1((current[1] - anchor[1]).abs().clamp(2.0, 400.0));
                let h = round1(((w + d) * 0.5).clamp(2.0, 200.0));
                let at = [round1((anchor[0] + current[0]) * 0.5), round1((anchor[1] + current[1]) * 0.5)];
                (at, PrimitiveSize::Box { width: w, depth: d, height: h })
            }
        }
        PrimitiveKind::Cylinder | PrimitiveKind::Cone => {
            let r = round1((current[0] - anchor[0]).hypot(current[1] - anchor[1]).clamp(1.0, 200.0));
            let h = round1((r * 2.0).clamp(2.0, 200.0));
            (anchor, PrimitiveSize::Radial { radius: r, height: Some(h) })
        }
        PrimitiveKind::Sphere => {
            let r = round1((current[0] - anchor[0]).hypot(current[1] - anchor[1]).clamp(1.0, 200.0));
            (anchor, PrimitiveSize::Radial { radius: r, height: None })
        }
        PrimitiveKind::Torus => {
            let outer = round1((current[0] - anchor[0]).hypot(current[1] - anchor[1]).clamp(2.5, 200.0));
            (anchor, PrimitiveSize::Radial { radius: outer, height: None })
        }
        PrimitiveKind::Loft | PrimitiveKind::Revolve => {
            let r = round1((current[0] - anchor[0]).hypot(current[1] - anchor[1]).clamp(2.0, 200.0));
            let h = round1((r * 2.0).clamp(4.0, 200.0));
            (anchor, PrimitiveSize::Radial { radius: r, height: Some(h) })
        }
        PrimitiveKind::Sweep => {
            let r = round1((current[0] - anchor[0]).hypot(current[1] - anchor[1]).clamp(2.0, 200.0));
            let h = round1((r * 3.0).clamp(6.0, 240.0));
            (anchor, PrimitiveSize::Radial { radius: r, height: Some(h) })
        }
    }
}

/// Active primitive kind when the placement tool is armed and usable in Design.
pub fn active_kind(state: &AppState) -> Option<PrimitiveKind> {
    if !state.ui.in_mode(PlateMode::Design) || state.slice_blocks_edits() || state.render_mode() == RenderMode::Force {
        return None;
    }
    match state.tool {
        Tool::Primitive(kind) => Some(kind),
        _ => None,
    }
}

pub fn active(state: &AppState) -> bool {
    active_kind(state).is_some()
}

pub fn draft() -> PrimitiveDraft {
    session::with(|s| s.primitive.clone())
}

pub fn cancel(cx: &mut Cx) {
    let had = session::with(|s| {
        let had = s.primitive.anchor.is_some() || s.primitive.hover.is_some();
        s.primitive.clear();
        had
    });
    if had {
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    }
}

/// Current preview geometry for `overlay::draw_primitive`.
pub fn preview_geometry(state: &AppState) -> Option<PreviewSpec> {
    let kind = active_kind(state)?;
    let d = draft();
    if let Some(anchor) = d.anchor {
        let cur = d.current.unwrap_or(anchor);
        if d.dragged {
            let (at, size) = drag_spec(kind, anchor, cur, d.centered);
            return Some(PreviewSpec {
                kind,
                at,
                z: d.z,
                size,
                dragging: true,
                anchor: Some(anchor),
                cursor: Some(cur),
                on_surface: d.on_surface,
            });
        }
        return Some(PreviewSpec {
            kind,
            at: anchor,
            z: d.z,
            size: default_size(kind),
            dragging: false,
            anchor: Some(anchor),
            cursor: None,
            on_surface: d.on_surface,
        });
    }
    let (at, z, on_surface) = d.hover?;
    Some(PreviewSpec {
        kind,
        at,
        z,
        size: default_size(kind),
        dragging: false,
        anchor: None,
        cursor: None,
        on_surface,
    })
}

/// Short dimension readout shown next to the cursor while dragging.
pub fn preview_label(spec: &PreviewSpec) -> String {
    match (spec.kind, spec.size) {
        (PrimitiveKind::Box, PrimitiveSize::Box { width, depth, height }) => {
            format!("Box  {width:.1} × {depth:.1} × {height:.1} mm")
        }
        (PrimitiveKind::Cylinder, PrimitiveSize::Radial { radius, height }) => {
            format!("Cylinder  R {radius:.1} · H {:.1} mm", height.unwrap_or(radius * 2.0))
        }
        (PrimitiveKind::Sphere, PrimitiveSize::Radial { radius, .. }) => {
            format!("Sphere  R {radius:.1} mm (Ø {:.1})", radius * 2.0)
        }
        (PrimitiveKind::Cone, PrimitiveSize::Radial { radius, height }) => {
            format!("Cone  R {radius:.1} · H {:.1} mm", height.unwrap_or(radius * 2.0))
        }
        (PrimitiveKind::Torus, PrimitiveSize::Radial { radius, .. }) => {
            let (major, tube) = torus_major_tube(radius);
            format!("Torus  R {major:.1} · Tube {tube:.1} mm")
        }
        (PrimitiveKind::Loft, PrimitiveSize::Radial { radius, height }) => {
            format!("Loft  R {radius:.1} · H {:.1} mm", height.unwrap_or(radius * 2.0))
        }
        (PrimitiveKind::Sweep, PrimitiveSize::Radial { radius, height }) => {
            let scale = (radius / 10.0).max(0.2);
            let tube = round1((4.0 * scale).clamp(0.8, 40.0));
            format!("Sweep  Tube {tube:.1} · H {:.1} mm", height.unwrap_or(radius * 3.0))
        }
        (PrimitiveKind::Revolve, PrimitiveSize::Radial { radius, height }) => {
            format!("Revolve  R {radius:.1} · H {:.1} mm", height.unwrap_or(radius * 2.0))
        }
        _ => spec.kind.label().to_string(),
    }
}

/// Whether the primitive tool claims this pointer event ahead of the camera navigator.
/// Unmodified primary presses (and Alt+primary for center-out Box) belong to this tool;
/// Shift/Ctrl/Cmd + primary, middle, right, and scroll still navigate freely.
pub fn owns_input(state: &AppState, input: &ViewportInput) -> bool {
    if !active(state) {
        return false;
    }
    let pressed = session::with(|s| s.primitive.is_pressed());
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, mods, .. } => {
            !mods.control && !mods.logo && !mods.shift
        }
        ViewportInputKind::PointerMove { buttons, .. } => buttons == 0 || (buttons & 1 != 0 && pressed),
        ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => pressed,
        _ => false,
    }
}

fn clamp_bed(state: &AppState, p: [f64; 2]) -> [f64; 2] {
    let (lo, hi) = (state.plate.bed_min, state.plate.bed_max);
    if hi[0] > lo[0] && hi[1] > lo[1] && !state.modeling() {
        [p[0].clamp(lo[0], hi[0]), p[1].clamp(lo[1], hi[1])]
    } else {
        p
    }
}

fn snap_xy(p: [f64; 2], snap: bool) -> [f64; 2] {
    if snap {
        [p[0].round(), p[1].round()]
    } else {
        [round1(p[0]), round1(p[1])]
    }
}

/// Intersect the cursor ray with a hovered part's upward-facing top surface, else the bed plane
/// (`z = 0`), with a fallback to the vertical camera-target plane for pure side/front views.
fn pick_target(state: &AppState, rect: Rect, pos: DVec2, hit: Option<RayHit>, pane: PaneId, snap: bool) -> Option<([f64; 2], f64, bool)> {
    if let Some(h) = hit {
        if state.plate.part_of(h.element).is_some() && h.normal.z > 0.5 {
            let xy = clamp_bed(state, snap_xy([h.point.x as f64 * 1000.0, h.point.y as f64 * 1000.0], snap));
            let z = ((h.point.z as f64 * 1000.0) * 100.0).round() / 100.0;
            return Some((xy, z, z.abs() > 1e-3));
        }
    }
    if let Some(xy) = super::sketch::on_plane(state, rect, pos, 0.0, pane) {
        return Some((clamp_bed(state, snap_xy(xy, snap)), 0.0, false));
    }
    // Fallback when looking nearly horizontally (e.g., Front / Side orthographic views):
    // intersect the vertical plane through camera.target facing the camera.
    let cam = *state.view.camera(pane);
    let ray = ViewProjector::new(cam, rect).ray(pos);
    let fwd = cam.forward();
    let horiz = vec3(fwd.x, fwd.y, 0.0);
    if horiz.length() > 1e-4 {
        let n = horiz.normalize();
        let denom = ray.dir.dot(n);
        if denom.abs() > 1e-5 {
            let t = (cam.target - ray.origin).dot(n) / denom;
            if t > 0.0 && t.is_finite() {
                let p = ray.origin + ray.dir * t;
                if p.is_finite() {
                    let xy = clamp_bed(state, snap_xy([p.x as f64 * 1000.0, p.y as f64 * 1000.0], snap));
                    let z = if state.modeling() {
                        round1(p.z as f64 * 1000.0)
                    } else {
                        0.0
                    };
                    return Some((xy, z, z.abs() > 1e-3));
                }
            }
        }
    }
    None
}

/// Project the pointer onto the locked horizontal plane at height `z` during a drag.
fn drag_on_plane(state: &AppState, rect: Rect, pos: DVec2, z: f64, pane: PaneId, snap: bool) -> Option<[f64; 2]> {
    if let Some(xy) = super::sketch::on_plane(state, rect, pos, z, pane) {
        return Some(clamp_bed(state, snap_xy(xy, snap)));
    }
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(pos);
    let way = dvec2(ray.dir.x as f64, ray.dir.y as f64);
    let (lo, hi) = (state.plate.bed_min, state.plate.bed_max);
    if way.length() > 1e-9 && hi[0] > lo[0] && hi[1] > lo[1] && !state.modeling() {
        let far = way.normalize() * PAST_THE_BED;
        let p = [ray.origin.x as f64 * 1000.0 + far.x, ray.origin.y as f64 * 1000.0 + far.y];
        return Some(clamp_bed(state, snap_xy(p, snap)));
    }
    None
}

fn idle_hint(kind: PrimitiveKind) -> String {
    match kind {
        PrimitiveKind::Box => "Box: click to place or drag corner-to-corner (Alt: center) · Esc to cancel".into(),
        _ => format!("{}: click to place or drag radius in the viewport · Esc to cancel", kind.label()),
    }
}

/// Handle viewport input while `Tool::Primitive(_)` is active.
pub fn handle(cx: &mut Cx, input: &ViewportInput, state: &AppState, pane: PaneId) -> Option<InputResponse> {
    let Some(kind) = active_kind(state) else {
        cancel(cx);
        return None;
    };
    let snap = session::with(|s| s.sketch.snap);
    let crosshair = InputResponse { cursor: Some(MouseCursor::Crosshair), ..InputResponse::consumed() };
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, .. }
            if !mods.control && !mods.logo && !mods.shift =>
        {
            let Some((at, z, on_surface)) = pick_target(state, input.rect, pos, input.hit, pane, snap) else {
                cx.action(ShellAction::Notice {
                    view: NoticeView::Plate,
                    text: format!("{}: click over the bed or a part surface", kind.label()),
                });
                return Some(crosshair);
            };
            session::with(|s| {
                s.primitive = PrimitiveDraft {
                    hover: Some((at, z, on_surface)),
                    down_pos: Some(pos),
                    anchor: Some(at),
                    current: Some(at),
                    z,
                    on_surface,
                    dragged: false,
                    centered: mods.alt,
                };
                s.hint = idle_hint(kind);
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(crosshair)
        }
        ViewportInputKind::PointerMove { pos, buttons, mods, .. } => {
            let pressed = session::with(|s| s.primitive.is_pressed());
            if pressed && (buttons & 1 != 0) {
                let (anchor, z, down_pos) = session::with(|s| (s.primitive.anchor, s.primitive.z, s.primitive.down_pos));
                if let Some(anchor) = anchor {
                    if let Some(cur) = drag_on_plane(state, input.rect, pos, z, pane, snap && !mods.shift) {
                        let px_moved = down_pos.is_some_and(|p0| (pos - p0).length() > DRAG_SLOP);
                        let mm_moved = (cur[0] - anchor[0]).hypot(cur[1] - anchor[1]) >= MIN_DRAG_MM;
                        session::with(|s| {
                            s.primitive.current = Some(cur);
                            s.primitive.hover = Some((cur, z, s.primitive.on_surface));
                            s.primitive.centered = mods.alt;
                            if px_moved && mm_moved {
                                s.primitive.dragged = true;
                            }
                            if s.primitive.dragged {
                                let (_, sz) = drag_spec(kind, anchor, cur, mods.alt);
                                s.hint = preview_label(&PreviewSpec {
                                    kind,
                                    at: anchor,
                                    z,
                                    size: sz,
                                    dragging: true,
                                    anchor: Some(anchor),
                                    cursor: Some(cur),
                                    on_surface: s.primitive.on_surface,
                                });
                            }
                        });
                        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                    }
                }
                return Some(crosshair);
            }
            if buttons == 0 {
                let target = pick_target(state, input.rect, pos, input.hit, pane, snap && !mods.shift);
                let changed = session::with(|s| {
                    let prev = s.primitive.hover;
                    s.primitive.hover = target;
                    if s.hint.is_empty() {
                        s.hint = idle_hint(kind);
                    }
                    prev != target
                });
                if changed {
                    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                }
                return Some(InputResponse {
                    cursor: Some(MouseCursor::Crosshair),
                    redraw: changed,
                    ..Default::default()
                });
            }
            None
        }
        ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods } => {
            let pressed = session::with(|s| s.primitive.is_pressed());
            if !pressed {
                return None;
            }
            let finished = session::with(|s| {
                let d = s.primitive.clone();
                s.primitive.clear();
                s.hint.clear();
                d
            });
            let Some(anchor) = finished.anchor else {
                return Some(InputResponse::consumed());
            };
            let cur = drag_on_plane(state, input.rect, pos, finished.z, pane, snap && !mods.shift)
                .or(finished.current)
                .unwrap_or(anchor);
            let px_moved = finished.down_pos.is_some_and(|p0| (pos - p0).length() > DRAG_SLOP);
            let mm_moved = (cur[0] - anchor[0]).hypot(cur[1] - anchor[1]) >= MIN_DRAG_MM;
            let is_drag = finished.dragged || (px_moved && mm_moved);
            let (at, size) = if is_drag {
                let (center, sz) = drag_spec(kind, anchor, cur, mods.alt || finished.centered);
                (center, Some(sz))
            } else {
                (anchor, None)
            };
            cx.action(PartAction::AddPrimitive {
                kind,
                at,
                z: finished.z,
                size,
            });
            cx.action(ShellAction::SetTool(Tool::Select));
            cx.set_cursor(MouseCursor::Default);
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() })
        }
        ViewportInputKind::HoverOut => {
            let changed = session::with(|s| {
                if !s.primitive.is_pressed() {
                    let had = s.primitive.hover.take().is_some();
                    had
                } else {
                    false
                }
            });
            if changed {
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            Some(InputResponse { redraw: changed, ..Default::default() })
        }
        ViewportInputKind::KeyDown { key: KeyCode::Escape, repeat: false, .. } => {
            let was_dragging = session::with(|s| {
                let was = s.primitive.is_pressed();
                if was {
                    s.primitive.clear_drag();
                    s.hint = idle_hint(kind);
                } else {
                    s.primitive.clear();
                    s.hint.clear();
                }
                was
            });
            if !was_dragging {
                cx.action(ShellAction::SetTool(Tool::Select));
                cx.set_cursor(MouseCursor::Default);
            }
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            Some(InputResponse::consumed())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state(kind: PrimitiveKind) -> (Cx, AppState, Rect, PaneId) {
        let cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Primitive(kind);
        state.plate.bed_min = [0.0, 0.0];
        state.plate.bed_max = [350.0, 320.0];
        let pane = PaneId::PLATE_ZERO;
        state.view.camera_mut(pane).target = vec3(0.175, 0.160, 0.0);
        state.view.camera_mut(pane).eye = vec3(0.175, 0.02, 0.22);
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) };
        (cx, state, rect, pane)
    }

    fn run_inputs(cx: &mut Cx, state: &mut AppState, rect: Rect, pane: PaneId, inputs: &[(ViewportInputKind, Option<RayHit>)]) -> (Vec<PartAction>, Vec<Tool>) {
        let mut nav = crate::nav::Navigator::default();
        let mut tools = crate::tools::ToolSet { pane, ..Default::default() };
        let actions = cx.capture_actions(|cx| {
            for &(kind, hit) in inputs {
                let input = ViewportInput { rect, kind, hit };
                if !nav.handle(cx, &input, state).consumed {
                    tools.handle(cx, &input, state);
                }
            }
        });
        let parts = actions.iter().filter_map(|a| a.downcast_ref::<PartAction>().cloned()).collect();
        let tools_set = actions.iter().filter_map(|a| match a.downcast_ref::<ShellAction>() {
            Some(ShellAction::SetTool(t)) => Some(*t),
            _ => None,
        }).collect();
        (parts, tools_set)
    }

    #[test]
    fn click_places_default_sized_primitive_and_exits_to_select() {
        session::with(|s| s.primitive.clear());
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Sphere);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let p = proj.project(crate::tools::transform::mm_to_world([120.0, 140.0, 0.0])).expect("on screen");
        let mods = KeyModifiers::default();
        let (parts, tools_set) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p, mods }, None),
        ]);
        assert!(
            matches!(parts.as_slice(), [PartAction::AddPrimitive { kind: PrimitiveKind::Sphere, at, z, size: None }] if (at[0] - 120.0).abs() <= 1.0 && (at[1] - 140.0).abs() <= 1.0 && z.abs() < 1e-6),
            "expected click AddPrimitive(Sphere) at [120, 140], got {parts:?}"
        );
        assert!(tools_set.contains(&Tool::Select), "exits to Tool::Select: {tools_set:?}");
    }

    #[test]
    fn drag_sizes_box_corner_to_corner_and_cylinder_radially() {
        session::with(|s| s.primitive.clear());
        // 1. Box drag corner-to-corner from (100, 110) to (140, 130) => center (120, 120), 40x20x30 mm
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Box);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let a = proj.project(crate::tools::transform::mm_to_world([100.0, 110.0, 0.0])).unwrap();
        let b = proj.project(crate::tools::transform::mm_to_world([140.0, 130.0, 0.0])).unwrap();
        let mods = KeyModifiers::default();
        let (parts, tools_set) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: a, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: b, delta: b - a, mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: b, mods }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, at, z, size: Some(PrimitiveSize::Box { width, depth, height }) }] => {
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 120.0).abs() <= 1.0, "box center: {at:?}");
                assert!(z.abs() < 1e-6);
                assert!((*width - 40.0).abs() <= 1.5 && (*depth - 20.0).abs() <= 1.5 && (*height - 30.0).abs() <= 1.5, "box size: {width}x{depth}x{height}");
            }
            other => panic!("expected dragged Box, got {other:?}"),
        }
        assert!(tools_set.contains(&Tool::Select));

        // 2. Cylinder radial drag from center (150, 150) to (175, 150) => radius ~25, height ~50
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let c = proj.project(crate::tools::transform::mm_to_world([150.0, 150.0, 0.0])).unwrap();
        let e = proj.project(crate::tools::transform::mm_to_world([175.0, 150.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: c, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: e, delta: e - c, mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: e, mods }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, size: Some(PrimitiveSize::Radial { radius, height: Some(h) }), .. }] => {
                assert!((at[0] - 150.0).abs() <= 1.0 && (at[1] - 150.0).abs() <= 1.0, "cyl center: {at:?}");
                assert!((*radius - 25.0).abs() <= 1.5 && (*h - 50.0).abs() <= 3.0, "cyl r={radius} h={h}");
            }
            other => panic!("expected dragged Cylinder, got {other:?}"),
        }
    }

    #[test]
    fn escape_cancels_drag_first_then_exits_primitive_tool() {
        session::with(|s| s.primitive.clear());
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cone);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let a = proj.project(crate::tools::transform::mm_to_world([140.0, 140.0, 0.0])).unwrap();
        let mods = KeyModifiers::default();
        // Press down, then Escape: cancels active drag without emitting AddPrimitive or leaving tool
        let (parts, tools_set) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: a, mods, tap_count: 1 }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Escape, mods, repeat: false }, None),
        ]);
        assert!(parts.is_empty(), "Escape during drag creates nothing: {parts:?}");
        assert!(tools_set.is_empty(), "First Escape cancels drag and stays armed: {tools_set:?}");
        assert!(!draft().is_pressed());

        // Second Escape while idle exits back to Select
        let (parts, tools_set) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::KeyDown { key: KeyCode::Escape, mods, repeat: false }, None),
        ]);
        assert!(parts.is_empty());
        assert!(tools_set.contains(&Tool::Select), "Second Escape exits to Select: {tools_set:?}");
    }
}
