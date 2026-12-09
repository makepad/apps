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

/// Creation workflow for 3D Box primitives (mirrors sketch `RectMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrimBoxMode {
    #[default]
    Corner,
    Center,
    ThreePoint,
}

/// Creation workflow for radial 3D primitives (Cylinder, Cone, Sphere, Torus, Loft, Sweep, Revolve;
/// mirrors sketch `CircleMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrimRadialMode {
    #[default]
    Center,
    TwoPoint,
    ThreePoint,
}

/// Second phase of 2-step 3D primitive placement (`pick_height == true`):
/// base footprint is locked and vertical pointer movement pulls the 3D height live.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightPhase {
    pub center: [f64; 2],
    pub plane: Option<SketchPlane>,
    pub z: f64,
    pub on_surface: bool,
    pub width: f64,
    pub depth: f64,
    pub radius: f64,
    pub height: f64,
    pub default_height: f64,
    pub base_screen: DVec2,
    pub per_up: DVec2,
}

/// In-flight interactive primitive placement state, shared between `ToolSet` and `FabToolOverlay`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrimitiveDraft {
    /// Selected Box creation mode (`Corner`, `Center`, `ThreePoint`). Preserved across placements.
    pub box_mode: PrimBoxMode,
    /// Selected radial primitive creation mode (`Center`, `TwoPoint`, `ThreePoint`). Preserved across placements.
    pub radial_mode: PrimRadialMode,
    /// When `true`, height-bearing primitives enter an interactive 3D height-pull phase after
    /// finishing the base footprint. Preserved across placements.
    pub pick_height: bool,
    /// Committed intermediate footprint points for multi-step (`TwoPoint` / `ThreePoint`) workflows.
    pub base_points: Vec<[f64; 2]>,
    /// Active 2nd phase height pull after finishing the footprint when `pick_height` is enabled.
    pub height_phase: Option<HeightPhase>,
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
    /// Last object/sketch snap indicator for overlay rendering.
    pub snapped: Option<super::sketch::Snapped>,
    /// Element id of the hovered/targeted 3D part surface (prioritizes its face/circle centers).
    pub focus_element: Option<ElementId>,
}

impl PrimitiveDraft {
    pub fn clear(&mut self) {
        let (box_mode, radial_mode, pick_height) = (self.box_mode, self.radial_mode, self.pick_height);
        *self = Self { box_mode, radial_mode, pick_height, ..Self::default() };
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
        self.snapped = None;
        self.base_points.clear();
        self.height_phase = None;
    }

    pub fn is_pressed(&self) -> bool {
        self.anchor.is_some()
    }

    pub fn in_progress(&self) -> bool {
        self.anchor.is_some() || !self.base_points.is_empty() || self.height_phase.is_some() || self.dim_input.is_some()
    }
}

/// Whether `kind` has an adjustable vertical height (eligible for 2-step height pull).
pub fn kind_has_height(kind: PrimitiveKind) -> bool {
    !matches!(kind, PrimitiveKind::Sphere | PrimitiveKind::Torus)
}

/// Rotate `(plane, z)` by `yaw_deg` around its normal and re-origin it at `center_uv` (mm).
pub fn rotate_plane_at(plane: Option<SketchPlane>, z: f64, center_uv: [f64; 2], yaw_deg: f64) -> SketchPlane {
    let base = plane.unwrap_or(SketchPlane {
        origin: [0.0, 0.0, 0.0],
        u: [1.0, 0.0, 0.0],
        v: [0.0, 1.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    });
    let origin = base.to_plate(center_uv, z);
    let (sn, cs) = yaw_deg.to_radians().sin_cos();
    let u = [
        base.u[0] * cs + base.v[0] * sn,
        base.u[1] * cs + base.v[1] * sn,
        base.u[2] * cs + base.v[2] * sn,
    ];
    let v = [
        -base.u[0] * sn + base.v[0] * cs,
        -base.u[1] * sn + base.v[1] * cs,
        -base.u[2] * sn + base.v[2] * cs,
    ];
    SketchPlane { origin, u, v, normal: base.normal }
}

/// Compute `(center_uv, z, plane, size)` for a footprint defined by `pts` under the active mode.
fn footprint_spec(
    kind: PrimitiveKind,
    d: &PrimitiveDraft,
    pts: &[[f64; 2]],
    base_plane: Option<SketchPlane>,
    base_z: f64,
    alt_center: bool,
) -> Option<([f64; 2], f64, Option<SketchPlane>, PrimitiveSize)> {
    match kind {
        PrimitiveKind::Box => match d.box_mode {
            PrimBoxMode::Corner | PrimBoxMode::Center => {
                if pts.len() < 2 { return None; }
                let centered = d.box_mode == PrimBoxMode::Center || alt_center;
                let (at, sz) = drag_spec(kind, pts[0], pts[1], centered);
                Some((at, base_z, base_plane, sz))
            }
            PrimBoxMode::ThreePoint => {
                if pts.len() < 3 { return None; }
                let sh = super::sketch_geom::rect_shape_from_points(
                    super::sketch_geom::RectMode::ThreePoint,
                    &pts[..3],
                )?;
                let w = round1(sh.size[0].clamp(1.0, 400.0));
                let dep = round1(sh.size[1].clamp(1.0, 400.0));
                let h = round1(((w + dep) * 0.5).clamp(2.0, 200.0));
                let rot_pl = rotate_plane_at(base_plane, base_z, sh.center, sh.turn);
                Some(([0.0, 0.0], 0.0, Some(rot_pl), PrimitiveSize::Box { width: w, depth: dep, height: h }))
            }
        },
        _ => match d.radial_mode {
            PrimRadialMode::Center => {
                if pts.len() < 2 { return None; }
                let (at, sz) = drag_spec(kind, pts[0], pts[1], false);
                Some((at, base_z, base_plane, sz))
            }
            PrimRadialMode::TwoPoint => {
                if pts.len() < 2 { return None; }
                let (c, r) = super::sketch_geom::circle_from_2_points(pts[0], pts[1])?;
                let sz = radial_size_from_r(kind, r);
                Some(([round1(c[0]), round1(c[1])], base_z, base_plane, sz))
            }
            PrimRadialMode::ThreePoint => {
                if pts.len() < 3 { return None; }
                let (c, r) = super::sketch_geom::circle_from_3_points(pts[0], pts[1], pts[2])?;
                let sz = radial_size_from_r(kind, r);
                Some(([round1(c[0]), round1(c[1])], base_z, base_plane, sz))
            }
        },
    }
}

fn radial_size_from_r(kind: PrimitiveKind, raw_r: f64) -> PrimitiveSize {
    match kind {
        PrimitiveKind::Cylinder | PrimitiveKind::Cone => {
            let r = round1(raw_r.clamp(1.0, 200.0));
            let h = round1((r * 2.0).clamp(2.0, 200.0));
            PrimitiveSize::Radial { radius: r, height: Some(h) }
        }
        PrimitiveKind::Sphere => {
            let r = round1(raw_r.clamp(1.0, 200.0));
            PrimitiveSize::Radial { radius: r, height: None }
        }
        PrimitiveKind::Torus => {
            let outer = round1(raw_r.clamp(2.5, 200.0));
            PrimitiveSize::Radial { radius: outer, height: None }
        }
        PrimitiveKind::Loft | PrimitiveKind::Revolve => {
            let r = round1(raw_r.clamp(2.0, 200.0));
            let h = round1((r * 2.0).clamp(4.0, 200.0));
            PrimitiveSize::Radial { radius: r, height: Some(h) }
        }
        PrimitiveKind::Sweep => {
            let r = round1(raw_r.clamp(2.0, 200.0));
            let h = round1((r * 3.0).clamp(6.0, 240.0));
            PrimitiveSize::Radial { radius: r, height: Some(h) }
        }
        PrimitiveKind::Box => default_size(kind),
    }
}

/// Edit the primitive draft in place (e.g. changing creation mode from `prim_bar` or Space shortcut).
pub fn edit(cx: &mut Cx, f: impl FnOnce(&mut PrimitiveDraft)) {
    session::with(|s| f(&mut s.primitive));
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Cycle creation mode for the active primitive (`Space` shortcut):
/// Box: Corner → Center → 3-Point; Radial: Center → 2-Point → 3-Point.
pub fn cycle_mode(cx: &mut Cx, kind: PrimitiveKind) {
    edit(cx, |d| {
        d.clear_drag();
        if kind == PrimitiveKind::Box {
            d.box_mode = match d.box_mode {
                PrimBoxMode::Corner => PrimBoxMode::Center,
                PrimBoxMode::Center => PrimBoxMode::ThreePoint,
                PrimBoxMode::ThreePoint => PrimBoxMode::Corner,
            };
        } else {
            d.radial_mode = match d.radial_mode {
                PrimRadialMode::Center => PrimRadialMode::TwoPoint,
                PrimRadialMode::TwoPoint => PrimRadialMode::ThreePoint,
                PrimRadialMode::ThreePoint => PrimRadialMode::Center,
            };
        }
    });
}

/// Step back one placement stage (`Backspace`): exits height phase to base or pops last base point.
pub fn undo_step(cx: &mut Cx) -> bool {
    let changed = session::with(|s| {
        if s.primitive.height_phase.take().is_some() {
            return true;
        }
        if s.primitive.base_points.pop().is_some() {
            if s.primitive.base_points.is_empty() {
                s.primitive.clear_drag();
            }
            return true;
        }
        if s.primitive.anchor.take().is_some() {
            s.primitive.clear_drag();
            return true;
        }
        false
    });
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    changed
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
    /// Up to 2 already-placed footprint points for multi-step (`2-Point`/`3-Point`) visual guides.
    pub base_pts: [Option<[f64; 2]>; 2],
    /// True while pulling the 3D height in step 2 (`pick_height` mode).
    pub picking_height: bool,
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
            base_pts: [None, None],
            picking_height: false,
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
        if key == KeyCode::Space && !mods.control && !mods.logo && !mods.alt && !mods.shift {
            if !repeat {
                cycle_mode(cx, kind);
            }
            return true;
        }
        if key == KeyCode::Backspace && !mods.control && !mods.logo && !mods.alt {
            if !repeat {
                return undo_step(cx);
            }
            return true;
        }
        if matches!(key, KeyCode::ReturnKey | KeyCode::NumpadEnter) && !mods.control && !mods.logo && !mods.alt {
            let hp = session::with(|s| s.primitive.height_phase.clone());
            if let Some(hp) = hp {
                if !repeat {
                    commit_height_phase(cx, kind, hp);
                }
                return true;
            }
        }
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
    let bp = [d.base_points.first().copied(), d.base_points.get(1).copied()];
    if let Some(hp) = d.height_phase.as_ref() {
        let size = if kind == PrimitiveKind::Box {
            PrimitiveSize::Box { width: hp.width, depth: hp.depth, height: hp.height }
        } else {
            PrimitiveSize::Radial { radius: hp.radius, height: Some(hp.height) }
        };
        return Some(PreviewSpec {
            kind,
            at: hp.center,
            z: hp.z,
            plane: hp.plane,
            size,
            dragging: true,
            typing: false,
            anchor: Some(hp.center),
            cursor: None,
            on_surface: hp.on_surface,
            base_pts: [None, None],
            picking_height: true,
        });
    }
    if let Some(anchor) = d.anchor {
        if let Some(dim) = d.dim_input.as_ref() {
            let size = size_from_dim(kind, dim);
            let at = center_from_dim(kind, anchor, d.centered || d.box_mode == PrimBoxMode::Center, d.box_dir, size);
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
                base_pts: [None, None],
                picking_height: false,
            });
        }
        let cur = d.current.unwrap_or(anchor);
        if d.dragged {
            let mut pts = d.base_points.clone();
            if pts.is_empty() {
                pts.push(anchor);
            }
            pts.push(cur);
            if let Some((at, z, plane, size)) = footprint_spec(kind, &d, &pts, d.plane, d.z, d.centered) {
                return Some(PreviewSpec {
                    kind,
                    at,
                    z,
                    plane,
                    size,
                    dragging: true,
                    typing: false,
                    anchor: Some(anchor),
                    cursor: Some(cur),
                    on_surface: d.on_surface,
                    base_pts: bp,
                    picking_height: false,
                });
            }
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
            cursor: Some(cur),
            on_surface: d.on_surface,
            base_pts: bp,
            picking_height: false,
        });
    }
    // Multi-step click-click in progress (1 or 2 base points already placed, hovering next point).
    if !d.base_points.is_empty() {
        let cur = d.hover.map(|h| h.0).or(d.current).unwrap_or(d.base_points[0]);
        let mut pts = d.base_points.clone();
        pts.push(cur);
        if let Some((at, z, plane, size)) = footprint_spec(kind, &d, &pts, d.plane, d.z, false) {
            return Some(PreviewSpec {
                kind,
                at,
                z,
                plane,
                size,
                dragging: true,
                typing: false,
                anchor: Some(d.base_points[0]),
                cursor: Some(cur),
                on_surface: d.on_surface,
                base_pts: bp,
                picking_height: false,
            });
        }
        return Some(PreviewSpec {
            kind,
            at: cur,
            z: d.z,
            plane: d.plane,
            size: default_size(kind),
            dragging: false,
            typing: false,
            anchor: Some(d.base_points[0]),
            cursor: Some(cur),
            on_surface: d.on_surface,
            base_pts: bp,
            picking_height: false,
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
        base_pts: [None, None],
        picking_height: false,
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
    let busy = session::with(|s| s.primitive.is_pressed() || s.primitive.height_phase.is_some());
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, mods, .. } => {
            !mods.control && !mods.logo && !mods.shift
        }
        ViewportInputKind::PointerMove { buttons, .. } => buttons == 0 || (buttons & 1 != 0 && busy),
        ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => busy,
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
) -> Option<([f64; 2], f64, Option<SketchPlane>, bool, Option<super::sketch::Snapped>, Option<ElementId>)> {
    let surf = super::sketch::surface_from_hit(state, hit);
    let focus_el = surf.map(|(_, el)| el);
    let empty_sketch = super::sketch::SketchDraft::default();
    let wp = super::sketch::resolve_workplane(state, pane, &empty_sketch, surf);
    let ctx = super::sketch::SnapCtx {
        shift_held: !snap,
        skip_origin_axes: wp.on_surface && wp.plane.is_some(),
        focus_element: focus_el,
        ..Default::default()
    };
    if wp.on_surface {
        if let Some(pl) = wp.plane {
            let (uv, sn) = if snap {
                super::sketch::snap_point(state, rect, pane, Some(pl), wp.z, [0.0, 0.0], &ctx)
            } else {
                ([0.0, 0.0], None)
            };
            return Some((uv, wp.z, Some(pl), true, sn, focus_el));
        }
        if let Some((pl, _)) = surf {
            let raw = [pl.origin[0], pl.origin[1]];
            let z = (wp.z * 100.0).round() / 100.0;
            let (xy, sn) = if snap {
                super::sketch::snap_point(state, rect, pane, None, z, raw, &ctx)
            } else {
                ([round1(raw[0]), round1(raw[1])], None)
            };
            let xy = clamp_bed(state, xy);
            return Some((xy, z, None, true, sn, focus_el));
        }
    }
    if let Some(raw_uv) = super::sketch::on_plane_frame(state, rect, pos, wp.plane, wp.z, pane) {
        let (uv, sn) = if snap {
            super::sketch::snap_point(state, rect, pane, wp.plane, wp.z, raw_uv, &ctx)
        } else {
            ([round1(raw_uv[0]), round1(raw_uv[1])], None)
        };
        let uv = if wp.plane.is_none() { clamp_bed(state, uv) } else { uv };
        return Some((uv, wp.z, wp.plane, false, sn, focus_el));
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
    on_surface: bool,
    focus_element: Option<ElementId>,
) -> Option<([f64; 2], Option<super::sketch::Snapped>)> {
    if let Some(raw_uv) = super::sketch::on_plane_frame(state, rect, pos, plane, z, pane) {
        let ctx = super::sketch::SnapCtx {
            shift_held: !snap,
            skip_origin_axes: on_surface && plane.is_some(),
            focus_element,
            ..Default::default()
        };
        let (uv, sn) = if snap {
            super::sketch::snap_point(state, rect, pane, plane, z, raw_uv, &ctx)
        } else {
            ([round1(raw_uv[0]), round1(raw_uv[1])], None)
        };
        return Some((if plane.is_none() { clamp_bed(state, uv) } else { uv }, sn));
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
        return Some((clamp_bed(state, snap_xy(p, snap)), None));
    }
    None
}

fn commit_primitive(
    cx: &mut Cx,
    kind: PrimitiveKind,
    at: [f64; 2],
    z: f64,
    size: Option<PrimitiveSize>,
    plane: Option<SketchPlane>,
) -> InputResponse {
    session::with(|s| {
        s.primitive.clear();
        s.hint.clear();
    });
    cx.action(PartAction::AddPrimitive { kind, at, z, size, plane });
    cx.action(ShellAction::SetTool(Tool::Select));
    cx.set_cursor(MouseCursor::Default);
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() }
}

fn commit_height_phase(cx: &mut Cx, kind: PrimitiveKind, hp: HeightPhase) -> InputResponse {
    let size = if kind == PrimitiveKind::Box {
        PrimitiveSize::Box { width: hp.width, depth: hp.depth, height: hp.height }
    } else {
        PrimitiveSize::Radial { radius: hp.radius, height: Some(hp.height) }
    };
    commit_primitive(cx, kind, hp.center, hp.z, Some(size), hp.plane)
}

fn finish_footprint(
    cx: &mut Cx,
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    kind: PrimitiveKind,
    at: [f64; 2],
    z: f64,
    size: PrimitiveSize,
    plane: Option<SketchPlane>,
    on_surface: bool,
    pick_height: bool,
) -> InputResponse {
    if pick_height && kind_has_height(kind) {
        let base_3d = match plane {
            Some(pl) => pl.to_plate(at, z),
            None => [at[0], at[1], z],
        };
        let normal = plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal);
        let tip_3d = [base_3d[0] + normal[0] * 10.0, base_3d[1] + normal[1] * 10.0, base_3d[2] + normal[2] * 10.0];
        let base_sc = super::sketch::screen_3d(state, rect, pane, base_3d).unwrap_or(rect.pos + rect.size * 0.5);
        let per_up = super::sketch::screen_3d(state, rect, pane, tip_3d)
            .map(|t| (t - base_sc) * 0.1)
            .filter(|v| v.length() > 0.05)
            .unwrap_or(dvec2(0.0, -4.0));
        let (width, depth, radius, default_height) = match size {
            PrimitiveSize::Box { width, depth, height } => (width, depth, 0.0, height),
            PrimitiveSize::Radial { radius, height } => (0.0, 0.0, radius, height.unwrap_or(radius * 2.0)),
        };
        session::with(|s| {
            s.primitive.anchor = None;
            s.primitive.down_pos = None;
            s.primitive.current = None;
            s.primitive.dragged = false;
            s.primitive.base_points.clear();
            s.primitive.height_phase = Some(HeightPhase {
                center: at,
                plane,
                z,
                on_surface,
                width,
                depth,
                radius,
                height: default_height,
                default_height,
                base_screen: base_sc,
                per_up,
            });
            s.hint = format!("Move vertically to set height ({default_height:.1} mm) · Click or Enter to create · Backspace: back");
        });
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
        return InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() };
    }
    commit_primitive(cx, kind, at, z, Some(size), plane)
}

fn is_three_point_mode(kind: PrimitiveKind, d: &PrimitiveDraft) -> bool {
    (kind == PrimitiveKind::Box && d.box_mode == PrimBoxMode::ThreePoint)
        || (kind != PrimitiveKind::Box && d.radial_mode == PrimRadialMode::ThreePoint)
}

fn is_two_point_click_mode(kind: PrimitiveKind, d: &PrimitiveDraft) -> bool {
    kind != PrimitiveKind::Box && d.radial_mode == PrimRadialMode::TwoPoint
}

fn idle_hint(kind: PrimitiveKind, d: &PrimitiveDraft) -> String {
    match kind {
        PrimitiveKind::Box => match d.box_mode {
            PrimBoxMode::Corner => "Box (Corner): click to place, drag corner-to-corner · Space: mode · Tab: type · Esc: cancel".into(),
            PrimBoxMode::Center => "Box (Center): click to place, drag center-to-corner · Space: mode · Tab: type · Esc: cancel".into(),
            PrimBoxMode::ThreePoint => match d.base_points.len() {
                0 => "Box (3-Point): click 1st edge corner · Space: mode · Esc: cancel".into(),
                1 => "Box (3-Point): click 2nd edge corner (sets angle) · Backspace: back".into(),
                _ => "Box (3-Point): click depth point · Backspace: back".into(),
            },
        },
        _ => match d.radial_mode {
            PrimRadialMode::Center => format!("{} (Center): click to place, drag radius · Space: mode · Tab: type · Esc: cancel", kind.label()),
            PrimRadialMode::TwoPoint => if d.base_points.is_empty() {
                format!("{} (2-Point): click or drag 1st diameter point · Space: mode · Esc: cancel", kind.label())
            } else {
                format!("{} (2-Point): click 2nd diameter point · Backspace: back", kind.label())
            },
            PrimRadialMode::ThreePoint => match d.base_points.len() {
                0 => format!("{} (3-Point): click point 1 of 3 · Space: mode · Esc: cancel", kind.label()),
                1 => format!("{} (3-Point): click point 2 of 3 · Backspace: back", kind.label()),
                _ => format!("{} (3-Point): click point 3 of 3 · Backspace: back", kind.label()),
            },
        },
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
                let was_busy = session::with(|s| {
                    let was = s.primitive.in_progress();
                    if was {
                        s.primitive.clear_drag();
                        s.hint = idle_hint(kind, &s.primitive);
                    } else {
                        s.primitive.clear();
                        s.hint.clear();
                    }
                    was
                });
                if !was_busy {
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
            if text_input_active() {
                commit_dim_input(cx, state);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            // Step 2 (height pull): primary click commits the current live height.
            if let Some(hp) = session::with(|s| s.primitive.height_phase.clone()) {
                return Some(commit_height_phase(cx, kind, hp));
            }
            let d_now = draft();
            // Multi-step continuation when 1 or 2 base points are already locked on a plane.
            if !d_now.base_points.is_empty() {
                let Some((pt, _)) = drag_on_plane(
                    state, input.rect, pos, d_now.plane, d_now.z, pane, snap, d_now.on_surface, d_now.focus_element,
                ) else {
                    return Some(crosshair);
                };
                if is_two_point_click_mode(kind, &d_now) {
                    let pts = [d_now.base_points[0], pt];
                    if let Some((at, z, pl, sz)) = footprint_spec(kind, &d_now, &pts, d_now.plane, d_now.z, false) {
                        return Some(finish_footprint(cx, state, input.rect, pane, kind, at, z, sz, pl, d_now.on_surface, d_now.pick_height));
                    }
                    return Some(crosshair);
                }
                if is_three_point_mode(kind, &d_now) {
                    if d_now.base_points.len() == 1 {
                        let p0 = d_now.base_points[0];
                        if (pt[0] - p0[0]).hypot(pt[1] - p0[1]) >= MIN_DRAG_MM {
                            session::with(|s| {
                                s.primitive.base_points.push(pt);
                                s.primitive.current = Some(pt);
                                s.hint = idle_hint(kind, &s.primitive);
                            });
                            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                        }
                        return Some(crosshair);
                    }
                    let pts = [d_now.base_points[0], d_now.base_points[1], pt];
                    if let Some((at, z, pl, sz)) = footprint_spec(kind, &d_now, &pts, d_now.plane, d_now.z, false) {
                        return Some(finish_footprint(cx, state, input.rect, pane, kind, at, z, sz, pl, d_now.on_surface, d_now.pick_height));
                    }
                    cx.action(ShellAction::Notice {
                        view: NoticeView::Plate,
                        text: "Pick a non-collinear third point to complete the footprint".into(),
                    });
                    return Some(crosshair);
                }
            }

            let Some((at, z, plane, on_surface, snapped, focus_element)) = pick_target(state, input.rect, pos, input.hit, pane, snap) else {
                cx.action(ShellAction::Notice {
                    view: NoticeView::Plate,
                    text: format!("{}: click on the active plane or a part surface", kind.label()),
                });
                return Some(crosshair);
            };
            session::with(|s| {
                s.primitive.hover = Some((at, z, plane, on_surface));
                s.primitive.down_pos = Some(pos);
                s.primitive.anchor = Some(at);
                s.primitive.current = Some(at);
                s.primitive.plane = plane;
                s.primitive.z = z;
                s.primitive.on_surface = on_surface;
                s.primitive.dragged = false;
                s.primitive.centered = mods.alt || (kind == PrimitiveKind::Box && s.primitive.box_mode == PrimBoxMode::Center);
                s.primitive.box_dir = [1.0, 1.0];
                s.primitive.dim_input = None;
                s.primitive.snapped = snapped;
                s.primitive.focus_element = focus_element;
                s.primitive.base_points.clear();
                s.hint = idle_hint(kind, &s.primitive);
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(crosshair)
        }
        ViewportInputKind::PointerMove { pos, buttons, mods, .. } => {
            if text_input_active() {
                return Some(InputResponse { cursor: Some(MouseCursor::Crosshair), ..Default::default() });
            }
            // Step 2: interactive 3D height pull along the locked plane's normal.
            let hp = session::with(|s| s.primitive.height_phase.clone());
            if let Some(hp) = hp {
                let d_sc = pos - hp.base_screen;
                let denom = hp.per_up.x * hp.per_up.x + hp.per_up.y * hp.per_up.y;
                let raw_h = if denom > 1e-4 {
                    (d_sc.x * hp.per_up.x + d_sc.y * hp.per_up.y) / denom
                } else {
                    hp.default_height
                };
                let step = if mods.shift { 1.0 } else { 0.5 };
                let next_h = round1(((raw_h / step).round() * step).clamp(1.0, 400.0));
                session::with(|s| {
                    if let Some(h) = &mut s.primitive.height_phase {
                        h.height = next_h;
                        let sz = if kind == PrimitiveKind::Box {
                            PrimitiveSize::Box { width: h.width, depth: h.depth, height: next_h }
                        } else {
                            PrimitiveSize::Radial { radius: h.radius, height: Some(next_h) }
                        };
                        s.hint = format!(
                            "{} · Click or Enter to create · Backspace: back",
                            preview_label(&PreviewSpec {
                                kind,
                                at: h.center,
                                z: h.z,
                                plane: h.plane,
                                size: sz,
                                dragging: true,
                                typing: false,
                                anchor: Some(h.center),
                                cursor: None,
                                on_surface: h.on_surface,
                                base_pts: [None, None],
                                picking_height: true,
                            })
                        );
                    }
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
            }

            let d_now = draft();
            if d_now.is_pressed() && (buttons & 1 != 0) {
                if let Some(anchor) = d_now.anchor {
                    if let Some((cur, sn)) = drag_on_plane(state, input.rect, pos, d_now.plane, d_now.z, pane, snap && !mods.shift, d_now.on_surface, d_now.focus_element) {
                        let px_moved = d_now.down_pos.is_some_and(|p0| (pos - p0).length() > DRAG_SLOP);
                        let mm_moved = (cur[0] - anchor[0]).hypot(cur[1] - anchor[1]) >= MIN_DRAG_MM;
                        session::with(|s| {
                            s.primitive.current = Some(cur);
                            s.primitive.hover = Some((cur, d_now.z, d_now.plane, s.primitive.on_surface));
                            s.primitive.snapped = sn;
                            s.primitive.centered = mods.alt || (kind == PrimitiveKind::Box && s.primitive.box_mode == PrimBoxMode::Center);
                            if px_moved && mm_moved {
                                s.primitive.dragged = true;
                            }
                            if s.primitive.dragged {
                                let pts = [anchor, cur];
                                if let Some((at, z, pl, sz)) = footprint_spec(kind, &s.primitive, &pts, d_now.plane, d_now.z, s.primitive.centered) {
                                    s.hint = preview_label(&PreviewSpec {
                                        kind,
                                        at,
                                        z,
                                        plane: pl,
                                        size: sz,
                                        dragging: true,
                                        typing: false,
                                        anchor: Some(anchor),
                                        cursor: Some(cur),
                                        on_surface: s.primitive.on_surface,
                                        base_pts: [None, None],
                                        picking_height: false,
                                    });
                                }
                            }
                        });
                        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                    }
                }
                return Some(crosshair);
            }
            if buttons == 0 {
                // If mid-way through a multi-step base placement, track cursor on the locked plane!
                if !d_now.base_points.is_empty() {
                    if let Some((cur, sn)) = drag_on_plane(state, input.rect, pos, d_now.plane, d_now.z, pane, snap && !mods.shift, d_now.on_surface, d_now.focus_element) {
                        session::with(|s| {
                            s.primitive.current = Some(cur);
                            s.primitive.hover = Some((cur, d_now.z, d_now.plane, d_now.on_surface));
                            s.primitive.snapped = sn;
                            let mut pts = s.primitive.base_points.clone();
                            pts.push(cur);
                            if let Some((at, z, pl, sz)) = footprint_spec(kind, &s.primitive, &pts, d_now.plane, d_now.z, false) {
                                s.hint = preview_label(&PreviewSpec {
                                    kind,
                                    at,
                                    z,
                                    plane: pl,
                                    size: sz,
                                    dragging: true,
                                    typing: false,
                                    anchor: Some(s.primitive.base_points[0]),
                                    cursor: Some(cur),
                                    on_surface: d_now.on_surface,
                                    base_pts: [s.primitive.base_points.first().copied(), s.primitive.base_points.get(1).copied()],
                                    picking_height: false,
                                });
                            } else {
                                s.hint = idle_hint(kind, &s.primitive);
                            }
                        });
                        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                    }
                    return Some(InputResponse { cursor: Some(MouseCursor::Crosshair), redraw: true, ..Default::default() });
                }
                let got = pick_target(state, input.rect, pos, input.hit, pane, snap && !mods.shift);
                let target = got.as_ref().map(|t| (t.0, t.1, t.2, t.3));
                let snapped = got.as_ref().and_then(|t| t.4.clone());
                let focus_el = got.as_ref().and_then(|t| t.5);
                let changed = session::with(|s| {
                    let prev = s.primitive.hover;
                    let prev_sn = s.primitive.snapped.clone();
                    s.primitive.hover = target;
                    s.primitive.snapped = snapped;
                    s.primitive.focus_element = focus_el;
                    if s.hint.is_empty() {
                        s.hint = idle_hint(kind, &s.primitive);
                    }
                    prev != target || prev_sn != s.primitive.snapped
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
            if text_input_active() {
                session::with(|s| {
                    s.primitive.down_pos = None;
                });
                return Some(crosshair);
            }
            let d_now = draft();
            if !d_now.is_pressed() {
                return None;
            }
            let Some(anchor) = d_now.anchor else {
                return Some(InputResponse::consumed());
            };
            let cur = drag_on_plane(state, input.rect, pos, d_now.plane, d_now.z, pane, snap && !mods.shift, d_now.on_surface, d_now.focus_element)
                .map(|(p, _)| p)
                .or(d_now.current)
                .unwrap_or(anchor);
            let px_moved = d_now.down_pos.is_some_and(|p0| (pos - p0).length() > DRAG_SLOP);
            let mm_moved = (cur[0] - anchor[0]).hypot(cur[1] - anchor[1]) >= MIN_DRAG_MM;
            let is_drag = d_now.dragged || (px_moved && mm_moved);

            // 3-Point mode (Box or Radial): plain click places P0; drag P0->P1 places [P0, P1] and awaits P2!
            if is_three_point_mode(kind, &d_now) {
                session::with(|s| {
                    s.primitive.anchor = None;
                    s.primitive.down_pos = None;
                    s.primitive.dragged = false;
                    s.primitive.base_points = if is_drag { vec![anchor, cur] } else { vec![anchor] };
                    s.primitive.current = Some(cur);
                    s.hint = idle_hint(kind, &s.primitive);
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(crosshair);
            }

            // 2-Point Radial mode: drag P0->P1 finishes footprint; plain click places P0 and awaits P1!
            if is_two_point_click_mode(kind, &d_now) {
                if is_drag {
                    let pts = [anchor, cur];
                    if let Some((at, z, pl, sz)) = footprint_spec(kind, &d_now, &pts, d_now.plane, d_now.z, false) {
                        return Some(finish_footprint(cx, state, input.rect, pane, kind, at, z, sz, pl, d_now.on_surface, d_now.pick_height));
                    }
                }
                session::with(|s| {
                    s.primitive.anchor = None;
                    s.primitive.down_pos = None;
                    s.primitive.dragged = false;
                    s.primitive.base_points = vec![anchor];
                    s.primitive.current = Some(cur);
                    s.hint = idle_hint(kind, &s.primitive);
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(crosshair);
            }

            // Standard Corner / Center modes: drag finishes footprint (or enters height pull);
            // plain click places default-sized primitive immediately.
            if is_drag {
                let centered = mods.alt || d_now.centered || (kind == PrimitiveKind::Box && d_now.box_mode == PrimBoxMode::Center);
                let (center, sz) = drag_spec(kind, anchor, cur, centered);
                return Some(finish_footprint(cx, state, input.rect, pane, kind, center, d_now.z, sz, d_now.plane, d_now.on_surface, d_now.pick_height));
            }
            Some(commit_primitive(cx, kind, anchor, d_now.z, None, d_now.plane))
        }
        ViewportInputKind::HoverOut => {
            let changed = session::with(|s| {
                if !s.primitive.in_progress() {
                    s.primitive.hover.take().is_some()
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

    #[test]
    fn box_center_and_three_point_and_radial_two_and_three_point_workflows() {
        let mods = KeyModifiers::default();

        // 1. Box Center mode: drag from center (120, 120) to corner (140, 130) => 40 x 20 box centered at (120, 120).
        session::with(|s| { s.primitive = PrimitiveDraft { box_mode: PrimBoxMode::Center, ..Default::default() }; });
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Box);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let c = proj.project(crate::tools::transform::mm_to_world([120.0, 120.0, 0.0])).unwrap();
        let corner = proj.project(crate::tools::transform::mm_to_world([140.0, 130.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: c, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: corner, delta: corner - c, mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: corner, mods }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, at, size: Some(PrimitiveSize::Box { width, depth, .. }), plane: None, .. }] => {
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 120.0).abs() <= 1.0, "center box at {at:?}");
                assert!((*width - 40.0).abs() <= 1.5 && (*depth - 20.0).abs() <= 1.5, "center box size {width}x{depth}");
            }
            other => panic!("expected Center Box, got {other:?}"),
        }

        // 2. Box ThreePoint mode: click (100, 100), (140, 100), (140, 120) => rotated SketchPlane with 40x20 box!
        session::with(|s| { s.primitive = PrimitiveDraft { box_mode: PrimBoxMode::ThreePoint, ..Default::default() }; });
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Box);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let p0 = proj.project(crate::tools::transform::mm_to_world([100.0, 100.0, 0.0])).unwrap();
        let p1 = proj.project(crate::tools::transform::mm_to_world([140.0, 100.0, 0.0])).unwrap();
        let p2 = proj.project(crate::tools::transform::mm_to_world([140.0, 120.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p0, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p0, mods }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p1, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p1, mods }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p2, mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, size: Some(PrimitiveSize::Box { width, depth, .. }), plane: Some(pl), .. }] => {
                assert!((*width - 40.0).abs() <= 1.5 && (*depth - 20.0).abs() <= 1.5, "3pt box {width}x{depth}");
                assert!((pl.origin[0] - 120.0).abs() <= 1.5 && (pl.origin[1] - 110.0).abs() <= 1.5, "3pt plane origin {:?}", pl.origin);
            }
            other => panic!("expected 3-Point Box, got {other:?}"),
        }

        // 3. Cylinder TwoPoint diameter mode: click (100, 120) then click (140, 120) => center (120, 120), R=20.
        session::with(|s| { s.primitive = PrimitiveDraft { radial_mode: PrimRadialMode::TwoPoint, ..Default::default() }; });
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let d0 = proj.project(crate::tools::transform::mm_to_world([100.0, 120.0, 0.0])).unwrap();
        let d1 = proj.project(crate::tools::transform::mm_to_world([140.0, 120.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: d0, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: d0, mods }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: d1, mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, size: Some(PrimitiveSize::Radial { radius, .. }), .. }] => {
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 120.0).abs() <= 1.0, "2pt cyl center {at:?}");
                assert!((*radius - 20.0).abs() <= 1.5, "2pt cyl R={radius}");
            }
            other => panic!("expected 2-Point Cylinder, got {other:?}"),
        }

        // 4. Cylinder ThreePoint mode: 3 points on circle centered at (120, 120) with R=15.
        session::with(|s| { s.primitive = PrimitiveDraft { radial_mode: PrimRadialMode::ThreePoint, ..Default::default() }; });
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let c0 = proj.project(crate::tools::transform::mm_to_world([135.0, 120.0, 0.0])).unwrap();
        let c1 = proj.project(crate::tools::transform::mm_to_world([120.0, 135.0, 0.0])).unwrap();
        let c2 = proj.project(crate::tools::transform::mm_to_world([105.0, 120.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: c0, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: c0, mods }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: c1, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: c1, mods }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: c2, mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, size: Some(PrimitiveSize::Radial { radius, .. }), .. }] => {
                assert!((at[0] - 120.0).abs() <= 1.5 && (at[1] - 120.0).abs() <= 1.5, "3pt cyl center {at:?}");
                assert!((*radius - 15.0).abs() <= 1.5, "3pt cyl R={radius}");
            }
            other => panic!("expected 3-Point Cylinder, got {other:?}"),
        }

        // Reset modes back to defaults for subsequent tests.
        session::with(|s| { s.primitive = PrimitiveDraft::default(); });
    }
}
