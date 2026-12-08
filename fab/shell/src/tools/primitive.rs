//! Interactive 3D primitive placement tool (`Tool::Primitive`).
//!
//! Selecting a 3D primitive from the toolbar or menu arms this tool without creating an object
//! immediately. Moving the pointer previews the primitive on the bed (or on top of a hovered
//! part's top face); a click places it with default dimensions, and a click-and-drag sizes its
//! footprint live in 3D before committing [`PartAction::AddPrimitive`] and returning to
//! `Tool::Select`, where the newly created part is selected so its parameter widgets appear.

use crate::api::*;
use crate::api::PaneId;
use crate::tools::dim_input::{DimField, DimInput};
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
    /// Current hovered placement target: `(plane_uv_mm, z_mm, plane, on_surface)`.
    pub hover: Option<([f64; 2], f64, Option<SketchPlane>, bool)>,
    /// Screen position of the active primary press.
    pub down_pos: Option<DVec2>,
    /// Locked anchor point (plane-local mm) on the active placement plane while pressing/dragging.
    pub anchor: Option<[f64; 2]>,
    /// Current pointer point (plane-local mm) on the locked placement plane while dragging.
    pub current: Option<[f64; 2]>,
    /// Locked placement workplane (`None` = horizontal Floor XY, `Some` = XZ, YZ, Screen, or surface).
    pub plane: Option<SketchPlane>,
    /// Locked placement plane elevation / normal offset (mm).
    pub z: f64,
    /// Whether the locked plane sits on top of an existing part surface.
    pub on_surface: bool,
    /// True once pointer travel exceeded [`DRAG_SLOP`] and plane span >= [`MIN_DRAG_MM`].
    pub dragged: bool,
    /// True while Alt is held (Box draws center-out around the anchor instead of corner-to-corner).
    pub centered: bool,
    /// Corner-drag direction signs `[sx, sy]` preserved when entering Tab textual input mid-drag.
    pub box_dir: [f64; 2],
    /// Active inline textual dimension input (`Tab` during hover or drag).
    pub dim_input: Option<DimInput>,
}

impl PrimitiveDraft {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn clear_drag(&mut self) {
        self.down_pos = None;
        self.anchor = None;
        self.current = None;
        self.plane = None;
        self.z = 0.0;
        self.on_surface = false;
        self.dragged = false;
        self.centered = false;
        self.box_dir = [0.0, 0.0];
        self.dim_input = None;
    }

    pub fn is_pressed(&self) -> bool {
        self.anchor.is_some()
    }
}

/// Resolved 3D preview geometry shared between the live viewport overlay and the committed action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewSpec {
    pub kind: PrimitiveKind,
    /// Center on the placement plane (plane-local UV, mm).
    pub at: [f64; 2],
    /// Base elevation / normal offset (mm).
    pub z: f64,
    /// Placement workplane (`None` = horizontal Floor XY).
    pub plane: Option<SketchPlane>,
    /// Effective dimensions (either default preset dimensions or live dragged dimensions).
    pub size: PrimitiveSize,
    /// True while actively dragging a custom size or editing via textual input.
    pub dragging: bool,
    /// True while Tab textual dimension input is active.
    pub typing: bool,
    /// Anchor point on the placement plane during an active drag (for radial/diagonal guides).
    pub anchor: Option<[f64; 2]>,
    /// Current pointer point on the placement plane during an active drag.
    pub cursor: Option<[f64; 2]>,
    /// True when resting on an existing 3D part surface rather than the bed or space plane.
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

pub fn text_input_active() -> bool {
    session::with(|s| s.primitive.dim_input.is_some())
}

pub fn draft() -> PrimitiveDraft {
    session::with(|s| s.primitive.clone())
}

pub fn cancel(cx: &mut Cx) {
    let had = session::with(|s| {
        let had = s.primitive.anchor.is_some() || s.primitive.hover.is_some() || s.primitive.dim_input.is_some();
        s.primitive.clear();
        had
    });
    if had {
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    }
}

fn fields_for(kind: PrimitiveKind, size: PrimitiveSize) -> Vec<DimField> {
    match (kind, size) {
        (PrimitiveKind::Box, PrimitiveSize::Box { width, depth, height }) => vec![
            DimField::mm("W", width, 1.0, 400.0),
            DimField::mm("D", depth, 1.0, 400.0),
            DimField::mm("H", height, 1.0, 400.0),
        ],
        (PrimitiveKind::Sphere, PrimitiveSize::Radial { radius, .. }) => vec![
            DimField::mm("R", radius, 1.0, 250.0),
        ],
        (PrimitiveKind::Torus, PrimitiveSize::Radial { radius, .. }) => vec![
            DimField::mm("R", radius, 2.5, 250.0),
        ],
        (PrimitiveKind::Sweep, PrimitiveSize::Radial { radius, height }) => vec![
            DimField::mm("R", radius, 2.0, 250.0),
            DimField::mm("H", height.unwrap_or(radius * 3.0), 6.0, 400.0),
        ],
        (PrimitiveKind::Loft | PrimitiveKind::Revolve, PrimitiveSize::Radial { radius, height }) => vec![
            DimField::mm("R", radius, 2.0, 250.0),
            DimField::mm("H", height.unwrap_or(radius * 2.0), 4.0, 400.0),
        ],
        (_, PrimitiveSize::Radial { radius, height }) => vec![
            DimField::mm("R", radius, 1.0, 250.0),
            DimField::mm("H", height.unwrap_or(radius * 2.0), 1.0, 400.0),
        ],
        _ => fields_for(kind, default_size(kind)),
    }
}

fn size_from_dim(kind: PrimitiveKind, dim: &DimInput) -> PrimitiveSize {
    match kind {
        PrimitiveKind::Box => PrimitiveSize::Box {
            width: round1(dim.value(0)),
            depth: round1(dim.value(1)),
            height: round1(dim.value(2)),
        },
        PrimitiveKind::Sphere | PrimitiveKind::Torus => PrimitiveSize::Radial {
            radius: round1(dim.value(0)),
            height: None,
        },
        _ => PrimitiveSize::Radial {
            radius: round1(dim.value(0)),
            height: Some(round1(dim.value(1))),
        },
    }
}

fn center_from_dim(kind: PrimitiveKind, anchor: [f64; 2], centered: bool, box_dir: [f64; 2], size: PrimitiveSize) -> [f64; 2] {
    if let (PrimitiveKind::Box, false, PrimitiveSize::Box { width, depth, .. }) = (kind, centered, size) {
        let sx = if box_dir[0] < 0.0 { -1.0 } else { 1.0 };
        let sy = if box_dir[1] < 0.0 { -1.0 } else { 1.0 };
        [round1(anchor[0] + sx * width * 0.5), round1(anchor[1] + sy * depth * 0.5)]
    } else {
        anchor
    }
}

fn sync_dim_hint(kind: PrimitiveKind, d: &mut PrimitiveDraft) {
    if let (Some(anchor), Some(dim)) = (d.anchor, d.dim_input.as_ref()) {
        let size = size_from_dim(kind, dim);
        let at = center_from_dim(kind, anchor, d.centered, d.box_dir, size);
        let label = preview_label(&PreviewSpec {
            kind,
            at,
            z: d.z,
            plane: d.plane,
            size,
            dragging: true,
            typing: true,
            anchor: Some(anchor),
            cursor: None,
            on_surface: d.on_surface,
        });
        session::with(|s| {
            s.hint = format!("{label} · Tab: next · Enter: create · Esc: cancel");
        });
    }
}

/// Activate inline textual dimension input (`Tab`) or cycle focus to the next/previous field.
pub fn enter_or_tab(cx: &mut Cx, state: &AppState, pane: PaneId, reverse: bool) -> bool {
    let Some(kind) = active_kind(state) else { return false };
    let mut updated_draft: Option<PrimitiveDraft> = None;
    session::with(|s| {
        if let Some(dim) = s.primitive.dim_input.as_mut() {
            dim.focus_next(reverse);
            updated_draft = Some(s.primitive.clone());
            return;
        }
        if let Some(anchor) = s.primitive.anchor {
            let cur = s.primitive.current.unwrap_or(anchor);
            let size = if s.primitive.dragged {
                drag_spec(kind, anchor, cur, s.primitive.centered).1
            } else {
                default_size(kind)
            };
            let dx = cur[0] - anchor[0];
            let dy = cur[1] - anchor[1];
            s.primitive.box_dir = [if dx < -1e-4 { -1.0 } else { 1.0 }, if dy < -1e-4 { -1.0 } else { 1.0 }];
            s.primitive.dragged = true;
            s.primitive.dim_input = Some(DimInput::new(fields_for(kind, size)));
            updated_draft = Some(s.primitive.clone());
        } else if let Some((at, z, plane, on_surface)) = s.primitive.hover {
            s.primitive.anchor = Some(at);
            s.primitive.current = Some(at);
            s.primitive.z = z;
            s.primitive.plane = plane;
            s.primitive.on_surface = on_surface;
            s.primitive.centered = true;
            s.primitive.box_dir = [1.0, 1.0];
            s.primitive.dragged = true;
            s.primitive.dim_input = Some(DimInput::new(fields_for(kind, default_size(kind))));
            updated_draft = Some(s.primitive.clone());
        } else {
            let empty_sketch = super::sketch::SketchDraft::default();
            let wp = super::sketch::resolve_workplane(state, pane, &empty_sketch, None);
            let at = if wp.plane.is_none() { super::sketch::origin(state) } else { [0.0, 0.0] };
            s.primitive.anchor = Some(at);
            s.primitive.current = Some(at);
            s.primitive.hover = Some((at, wp.z, wp.plane, false));
            s.primitive.z = wp.z;
            s.primitive.plane = wp.plane;
            s.primitive.on_surface = false;
            s.primitive.centered = true;
            s.primitive.box_dir = [1.0, 1.0];
            s.primitive.dragged = true;
            s.primitive.dim_input = Some(DimInput::new(fields_for(kind, default_size(kind))));
            updated_draft = Some(s.primitive.clone());
        }
    });
    if let Some(mut d) = updated_draft {
        sync_dim_hint(kind, &mut d);
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
        return true;
    }
    false
}

/// Commit the primitive currently being sized via Tab textual input.
pub fn commit_dim_input(cx: &mut Cx, state: &AppState) -> bool {
    let Some(kind) = active_kind(state) else { return false };
    let finished = session::with(|s| {
        if s.primitive.dim_input.is_none() {
            return None;
        }
        let mut d = s.primitive.clone();
        if let Some(dim) = d.dim_input.as_mut() {
            dim.finalize();
        }
        s.primitive.clear();
        s.hint.clear();
        Some(d)
    });
    let Some(d) = finished else { return false };
    let (Some(anchor), Some(dim)) = (d.anchor, d.dim_input.as_ref()) else { return false };
    let size = size_from_dim(kind, dim);
    let at = center_from_dim(kind, anchor, d.centered, d.box_dir, size);
    cx.action(PartAction::AddPrimitive {
        kind,
        at,
        z: d.z,
        size: Some(size),
        plane: d.plane,
    });
    cx.action(ShellAction::SetTool(Tool::Select));
    cx.set_cursor(MouseCursor::Default);
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    true
}

/// Append OS text input into the active primitive dimension field.
pub fn handle_text_input(cx: &mut Cx, state: &AppState, text: &str) -> bool {
    let Some(kind) = active_kind(state) else { return false };
    let mut updated: Option<PrimitiveDraft> = None;
    let handled = session::with(|s| {
        let Some(dim) = s.primitive.dim_input.as_mut() else { return false };
        if dim.push_str(text) {
            updated = Some(s.primitive.clone());
        }
        true
    });
    if let Some(mut d) = updated {
        sync_dim_hint(kind, &mut d);
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    }
    handled
}

/// Handle Tab / Enter / Escape / Backspace / Arrow / numeric keys for primitive textual input.
/// When `allow_char_keys` is `false` (app-level `Event::KeyDown` where `Event::TextInput` follows),
/// character keys are swallowed without inserting so OS keyboard layouts never double-insert.
pub fn handle_key_event(
    cx: &mut Cx,
    state: &AppState,
    pane: PaneId,
    key: KeyCode,
    mods: KeyModifiers,
    repeat: bool,
    allow_char_keys: bool,
) -> bool {
    let Some(kind) = active_kind(state) else { return false };
    if key == KeyCode::Tab && !mods.control && !mods.logo && !mods.alt {
        if !repeat {
            return enter_or_tab(cx, state, pane, mods.shift);
        }
        return true;
    }
    if !text_input_active() {
        return false;
    }
    match key {
        KeyCode::ReturnKey | KeyCode::NumpadEnter if !mods.control && !mods.logo && !mods.alt => {
            if !repeat {
                commit_dim_input(cx, state);
            }
            true
        }
        KeyCode::Escape if !mods.control && !mods.logo && !mods.alt => {
            if !repeat {
                session::with(|s| {
                    s.primitive.clear();
                    s.hint.clear();
                });
                cx.action(ShellAction::SetTool(Tool::Select));
                if state.ui.gizmo != GizmoMode::Off {
                    cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
                }
                cx.set_cursor(MouseCursor::Default);
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            }
            true
        }
        KeyCode::Backspace => {
            let mut updated = None;
            session::with(|s| {
                if let Some(dim) = s.primitive.dim_input.as_mut() {
                    if dim.backspace() {
                        updated = Some(s.primitive.clone());
                    }
                }
            });
            if let Some(mut d) = updated {
                sync_dim_hint(kind, &mut d);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            true
        }
        KeyCode::ArrowUp | KeyCode::ArrowDown => {
            let sign = if key == KeyCode::ArrowUp { 1.0 } else { -1.0 };
            let mut updated = None;
            session::with(|s| {
                if let Some(dim) = s.primitive.dim_input.as_mut() {
                    if dim.nudge(sign, mods) {
                        updated = Some(s.primitive.clone());
                    }
                }
            });
            if let Some(mut d) = updated {
                sync_dim_hint(kind, &mut d);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            true
        }
        _ if !mods.control && !mods.logo && !mods.alt => {
            if allow_char_keys {
                let mut updated = None;
                let pushed = session::with(|s| {
                    let Some(dim) = s.primitive.dim_input.as_mut() else { return false };
                    if dim.push_key(key, mods) {
                        updated = Some(s.primitive.clone());
                        true
                    } else {
                        false
                    }
                });
                if let Some(mut d) = updated {
                    sync_dim_hint(kind, &mut d);
                    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                }
                pushed
            } else {
                // Swallow bare typing keys so global shortcuts / numpad presets don't hijack typing.
                true
            }
        }
        _ => false,
    }
}

/// Current preview geometry for `overlay::draw_primitive`.
pub fn preview_geometry(state: &AppState) -> Option<PreviewSpec> {
    let kind = active_kind(state)?;
    let d = draft();
    if let Some(anchor) = d.anchor {
        if let Some(dim) = d.dim_input.as_ref() {
            let size = size_from_dim(kind, dim);
            let at = center_from_dim(kind, anchor, d.centered, d.box_dir, size);
            return Some(PreviewSpec {
                kind,
                at,
                z: d.z,
                plane: d.plane,
                size,
                dragging: true,
                typing: true,
                anchor: Some(anchor),
                cursor: None,
                on_surface: d.on_surface,
            });
        }
        let cur = d.current.unwrap_or(anchor);
        if d.dragged {
            let (at, size) = drag_spec(kind, anchor, cur, d.centered);
            return Some(PreviewSpec {
                kind,
                at,
                z: d.z,
                plane: d.plane,
                size,
                dragging: true,
                typing: false,
                anchor: Some(anchor),
                cursor: Some(cur),
                on_surface: d.on_surface,
            });
        }
        return Some(PreviewSpec {
            kind,
            at: anchor,
            z: d.z,
            plane: d.plane,
            size: default_size(kind),
            dragging: false,
            typing: false,
            anchor: Some(anchor),
            cursor: None,
            on_surface: d.on_surface,
        });
    }
    let (at, z, plane, on_surface) = d.hover?;
    Some(PreviewSpec {
        kind,
        at,
        z,
        plane,
        size: default_size(kind),
        dragging: false,
        typing: false,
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

/// Resolve the active placement workplane using the same rules as sketching:
/// - hovering a visible 3D part face snaps flat onto that face (`on_surface = true`),
/// - axis-aligned views (±Z Top/Bottom, ±Y Front/Back, ±X Left/Right) place on the canonical
///   world plane (`XY`, `XZ`, or `YZ`),
/// - freely orbited views place in screen space on the camera-facing plane through the target.
fn pick_target(
    state: &AppState,
    rect: Rect,
    pos: DVec2,
    hit: Option<RayHit>,
    pane: PaneId,
    snap: bool,
) -> Option<([f64; 2], f64, Option<SketchPlane>, bool)> {
    let surf = super::sketch::surface_from_hit(state, hit);
    let empty_sketch = super::sketch::SketchDraft::default();
    let wp = super::sketch::resolve_workplane(state, pane, &empty_sketch, surf);
    if wp.on_surface {
        if let Some(pl) = wp.plane {
            return Some(([0.0, 0.0], wp.z, Some(pl), true));
        }
        if let Some((pl, _)) = surf {
            let xy = clamp_bed(state, snap_xy([pl.origin[0], pl.origin[1]], snap));
            let z = (wp.z * 100.0).round() / 100.0;
            return Some((xy, z, None, true));
        }
    }
    if let Some(uv) = super::sketch::on_plane_frame(state, rect, pos, wp.plane, wp.z, pane) {
        let uv = snap_xy(uv, snap);
        let uv = if wp.plane.is_none() { clamp_bed(state, uv) } else { uv };
        return Some((uv, wp.z, wp.plane, false));
    }
    None
}

/// Project the pointer onto the locked placement plane during a drag.
fn drag_on_plane(
    state: &AppState,
    rect: Rect,
    pos: DVec2,
    plane: Option<SketchPlane>,
    z: f64,
    pane: PaneId,
    snap: bool,
) -> Option<[f64; 2]> {
    if let Some(uv) = super::sketch::on_plane_frame(state, rect, pos, plane, z, pane) {
        let uv = snap_xy(uv, snap);
        return Some(if plane.is_none() { clamp_bed(state, uv) } else { uv });
    }
    if plane.is_some() {
        return None;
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
        PrimitiveKind::Box => "Box: click to place, drag corner-to-corner (Alt: center), or Tab: type exact size · Esc to cancel".into(),
        _ => format!("{}: click to place, drag radius, or Tab: type exact size · Esc to cancel", kind.label()),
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
        ViewportInputKind::KeyDown { key, mods, repeat } => {
            if handle_key_event(cx, state, pane, key, mods, repeat, true) {
                return Some(InputResponse::consumed());
            }
            if key == KeyCode::Escape && !repeat {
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
                    if state.ui.gizmo != GizmoMode::Off {
                        cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
                    }
                    cx.set_cursor(MouseCursor::Default);
                }
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
                return Some(InputResponse::consumed());
            }
            None
        }
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, .. }
            if !mods.control && !mods.logo && !mods.shift =>
        {
            // A fresh click while Tab textual input is active confirms and places the exact primitive.
            if text_input_active() {
                commit_dim_input(cx, state);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            let Some((at, z, plane, on_surface)) = pick_target(state, input.rect, pos, input.hit, pane, snap) else {
                cx.action(ShellAction::Notice {
                    view: NoticeView::Plate,
                    text: format!("{}: click on the active plane or a part surface", kind.label()),
                });
                return Some(crosshair);
            };
            session::with(|s| {
                s.primitive = PrimitiveDraft {
                    hover: Some((at, z, plane, on_surface)),
                    down_pos: Some(pos),
                    anchor: Some(at),
                    current: Some(at),
                    plane,
                    z,
                    on_surface,
                    dragged: false,
                    centered: mods.alt,
                    box_dir: [1.0, 1.0],
                    dim_input: None,
                };
                s.hint = idle_hint(kind);
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(crosshair)
        }
        ViewportInputKind::PointerMove { pos, buttons, mods, .. } => {
            if text_input_active() {
                return Some(InputResponse { cursor: Some(MouseCursor::Crosshair), ..Default::default() });
            }
            let pressed = session::with(|s| s.primitive.is_pressed());
            if pressed && (buttons & 1 != 0) {
                let (anchor, plane, z, down_pos) = session::with(|s| {
                    (s.primitive.anchor, s.primitive.plane, s.primitive.z, s.primitive.down_pos)
                });
                if let Some(anchor) = anchor {
                    if let Some(cur) = drag_on_plane(state, input.rect, pos, plane, z, pane, snap && !mods.shift) {
                        let px_moved = down_pos.is_some_and(|p0| (pos - p0).length() > DRAG_SLOP);
                        let mm_moved = (cur[0] - anchor[0]).hypot(cur[1] - anchor[1]) >= MIN_DRAG_MM;
                        session::with(|s| {
                            s.primitive.current = Some(cur);
                            s.primitive.hover = Some((cur, z, plane, s.primitive.on_surface));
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
                                    plane,
                                    size: sz,
                                    dragging: true,
                                    typing: false,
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
            // Releasing the mouse button after pressing Tab mid-drag keeps textual input open!
            if text_input_active() {
                session::with(|s| {
                    s.primitive.down_pos = None;
                });
                return Some(crosshair);
            }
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
            let cur = drag_on_plane(state, input.rect, pos, finished.plane, finished.z, pane, snap && !mods.shift)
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
                plane: finished.plane,
            });
            cx.action(ShellAction::SetTool(Tool::Select));
            cx.set_cursor(MouseCursor::Default);
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() })
        }
        ViewportInputKind::HoverOut => {
            let changed = session::with(|s| {
                if !s.primitive.is_pressed() && s.primitive.dim_input.is_none() {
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
        // Top-down view aligned to -Z so baseline tests place on the XY floor.
        state.view.camera_mut(pane).target = vec3(0.175, 0.160, 0.0);
        state.view.camera_mut(pane).eye = vec3(0.175, 0.160, 0.45);
        state.view.camera_mut(pane).up = vec3(0.0, 1.0, 0.0);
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
            matches!(parts.as_slice(), [PartAction::AddPrimitive { kind: PrimitiveKind::Sphere, at, z, size: None, plane: None }] if (at[0] - 120.0).abs() <= 1.0 && (at[1] - 140.0).abs() <= 1.0 && z.abs() < 1e-6),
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
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, at, z, size: Some(PrimitiveSize::Box { width, depth, height }), plane: None }] => {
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
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, size: Some(PrimitiveSize::Radial { radius, height: Some(h) }), plane: None, .. }] => {
                assert!((at[0] - 150.0).abs() <= 1.0 && (at[1] - 150.0).abs() <= 1.0, "cyl center: {at:?}");
                assert!((*radius - 25.0).abs() <= 1.5 && (*h - 50.0).abs() <= 3.0, "cyl r={radius} h={h}");
            }
            other => panic!("expected dragged Cylinder, got {other:?}"),
        }
    }

    #[test]
    fn cylinder_places_on_axis_planes_screen_space_and_vertical_3d_surfaces() {
        session::with(|s| s.primitive.clear());
        let mods = KeyModifiers::default();

        // 1. Front view (+Y): cylinder drags on canonical XZ plane at Y = oy (160 mm), normal = -Y.
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        {
            let cam = state.view.camera_mut(pane);
            cam.target = vec3(0.175, 0.160, 0.02);
            cam.eye = vec3(0.175, -0.25, 0.02);
            cam.up = vec3(0.0, 0.0, 1.0);
        }
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let c = proj.project(crate::tools::transform::mm_to_world([185.0, 160.0, 20.0])).unwrap();
        let e = proj.project(crate::tools::transform::mm_to_world([205.0, 160.0, 20.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: c, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: e, delta: e - c, mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: e, mods }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, z, size: Some(PrimitiveSize::Radial { radius, .. }), plane: Some(pl) }] => {
                assert!((pl.normal[1] + 1.0).abs() < 1e-6, "Front normal should be -Y: {pl:?}");
                let world_center = pl.to_plate(*at, *z);
                assert!((world_center[0] - 185.0).abs() <= 1.0 && (world_center[1] - 160.0).abs() <= 1e-6 && (world_center[2] - 20.0).abs() <= 1.0, "Front cylinder center: {world_center:?}");
                assert!((*radius - 20.0).abs() <= 1.5, "Front cylinder radius: {radius}");
            }
            other => panic!("expected Front XZ Cylinder, got {other:?}"),
        }

        // 2. Right view (-X): cylinder places on canonical YZ plane at X = ox (175 mm), normal = +X.
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        {
            let cam = state.view.camera_mut(pane);
            cam.target = vec3(0.175, 0.160, 0.02);
            cam.eye = vec3(0.55, 0.160, 0.02);
            cam.up = vec3(0.0, 0.0, 1.0);
        }
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let p = proj.project(crate::tools::transform::mm_to_world([175.0, 175.0, 25.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p, mods }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, z, size: None, plane: Some(pl) }] => {
                assert!((pl.normal[0] - 1.0).abs() < 1e-6, "Right normal should be +X: {pl:?}");
                let world_center = pl.to_plate(*at, *z);
                assert!((world_center[0] - 175.0).abs() <= 1e-6 && (world_center[1] - 175.0).abs() <= 1.0 && (world_center[2] - 25.0).abs() <= 1.0, "Right cylinder center: {world_center:?}");
            }
            other => panic!("expected Right YZ Cylinder, got {other:?}"),
        }

        // 3. Freely orbited view: cylinder places in screen space (camera-facing plane).
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        {
            let cam = state.view.camera_mut(pane);
            cam.target = vec3(0.175, 0.160, 0.02);
            cam.eye = vec3(0.35, -0.05, 0.25);
            cam.up = vec3(0.0, 0.0, 1.0);
        }
        let fwd = state.view.camera(pane).forward();
        let p = dvec2(400.0, 300.0);
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p, mods }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, plane: Some(pl), .. }] => {
                let dot = pl.normal[0] * (-fwd.x as f64) + pl.normal[1] * (-fwd.y as f64) + pl.normal[2] * (-fwd.z as f64);
                assert!(dot > 0.999, "Screen-space plane normal should face camera: dot={dot}, pl={pl:?}");
            }
            other => panic!("expected Screen-space Cylinder, got {other:?}"),
        }

        // 4. Vertical 3D part surface hit: cylinder snaps onto the face with outward normal.
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        let elem = ElementId(7);
        state.plate.parts.push(PlatePart {
            element: Some(elem),
            object: "block/block".into(),
            script: "block".into(),
            name: "block".into(),
            ..Default::default()
        });
        {
            let cam = state.view.camera_mut(pane);
            cam.target = vec3(0.175, 0.160, 0.02);
            cam.eye = vec3(0.175, -0.20, 0.02);
            cam.up = vec3(0.0, 0.0, 1.0);
        }
        let hit = RayHit {
            element: elem,
            batch: 0,
            triangle: 0,
            t: 0.35,
            point: vec3(0.190, 0.145, 0.020),
            normal: vec3(0.0, -1.0, 0.0),
            bary: [0.0, 0.0],
        };
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let p = proj.project(hit.point).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p, mods, tap_count: 1 }, Some(hit)),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p, mods }, Some(hit)),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, z, plane: Some(pl), .. }] => {
                assert!((pl.normal[1] + 1.0).abs() < 1e-6, "Surface normal should match hit: {pl:?}");
                let world_center = pl.to_plate(*at, *z);
                assert!((world_center[0] - 190.0).abs() <= 0.5 && (world_center[1] - 145.0).abs() <= 0.5 && (world_center[2] - 20.0).abs() <= 0.5, "Surface cylinder center: {world_center:?}");
            }
            other => panic!("expected Surface Cylinder, got {other:?}"),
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

    #[test]
    fn tab_textual_input_scales_box_and_cylinder_mid_drag_and_on_hover() {
        session::with(|s| s.primitive.clear());
        let mods = KeyModifiers::default();

        // 1. Mid-drag Box: press Tab, release LMB (must NOT commit!), type 40 / 25 / 12, Enter.
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Box);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let a = proj.project(crate::tools::transform::mm_to_world([100.0, 100.0, 0.0])).unwrap();
        let b = proj.project(crate::tools::transform::mm_to_world([125.0, 115.0, 0.0])).unwrap();
        let (early_parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: a, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: b, delta: b - a, mods, buttons: 1 }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: b, mods }, None),
        ]);
        assert!(early_parts.is_empty(), "PointerUp after mid-drag Tab must not commit prematurely: {early_parts:?}");
        assert!(text_input_active(), "Tab activates primitive textual input");

        let (parts, tools_set) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::KeyDown { key: KeyCode::Key4, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key0, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key2, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key5, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key1, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key2, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, at, z, size: Some(PrimitiveSize::Box { width, depth, height }), plane: None }] => {
                assert!((*width - 40.0).abs() < 1e-6 && (*depth - 25.0).abs() < 1e-6 && (*height - 12.0).abs() < 1e-6, "exact box size: {width}x{depth}x{height}");
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 112.5).abs() <= 1.0 && z.abs() < 1e-6, "corner-anchored box center: {at:?}");
            }
            other => panic!("expected exact Tab-scaled Box, got {other:?}"),
        }
        assert!(tools_set.contains(&Tool::Select));

        // 2. Hover Cylinder on Front XZ plane: Tab -> type R=15, Tab -> H=40, Enter.
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        {
            let cam = state.view.camera_mut(pane);
            cam.target = vec3(0.175, 0.160, 0.02);
            cam.eye = vec3(0.175, -0.25, 0.02);
            cam.up = vec3(0.0, 0.0, 1.0);
        }
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let c = proj.project(crate::tools::transform::mm_to_world([185.0, 160.0, 20.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerMove { pos: c, delta: dvec2(0.0, 0.0), mods, buttons: 0 }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key1, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key5, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key4, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key0, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, size: Some(PrimitiveSize::Radial { radius, height: Some(h) }), plane: Some(pl), .. }] => {
                assert!((*radius - 15.0).abs() < 1e-6 && (*h - 40.0).abs() < 1e-6, "exact cylinder R={radius} H={h}");
                assert!((pl.normal[1] + 1.0).abs() < 1e-6, "Front XZ plane preserved: {pl:?}");
            }
            other => panic!("expected exact Front XZ Cylinder, got {other:?}"),
        }

        // 3. Expression scaling live preview + Escape cancels cleanly.
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Sphere);
        let _ = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, None),
        ]);
        assert!(handle_text_input(&mut cx, &state, "50/2"));
        let prev = preview_geometry(&state).expect("live preview during Tab typing");
        assert!(prev.typing && matches!(prev.size, PrimitiveSize::Radial { radius, .. } if (radius - 25.0).abs() < 1e-6));
        let (esc_parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::KeyDown { key: KeyCode::Escape, mods, repeat: false }, None),
        ]);
        assert!(esc_parts.is_empty() && !text_input_active());
    }
}
