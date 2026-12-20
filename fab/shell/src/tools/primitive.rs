//! Interactive 3D primitive placement tool (`Tool::Primitive`).
//!
//! Creating a 3D primitive works sequentially:
//! 1. **Base / Ring stage**: define the 2D footprint on the active workplane (horizontal floor,
//!    axis-aligned plane, or hovered 3D part face) via either click-drag-release or click-move-click
//!    (`Corner` / `Center` / `3-Point` for Box; `Center` / `2-Point` / `3-Point` for radial
//!    primitives). Free-aspect rectangles and ellipses are drawn by default; holding **Shift**
//!    locks the base to a square or circle.
//! 2. **Secondary 3D stage**: once the base is finished, moving the pointer interactively defines
//!    the 3D height (up or down along the workplane normal for Box, Cylinder, Cone, Sphere, Loft,
//!    Sweep, and Revolve) or tube cross-section radius (for Torus). Holding **Shift** locks the
//!    aspect ratio (e.g. exact Cube for a square Box, exact Sphere for a circular Sphere). Clicking
//!    or pressing **Enter** commits [`PartAction::AddPrimitive`] and returns to `Tool::Select`.
//!    Pressing **Backspace** steps back to the base stage; **Tab** enters exact numeric dimensions
//!    at any stage; **Escape** cancels the in-progress primitive first, then exits the tool.

use crate::api::*;
use crate::api::PaneId;
use crate::tools::dim_input::{DimField, DimInput};
use crate::tools::session;
use makepad_widgets_core::*;

/// Pointer travel (screen points) beyond which a press becomes a drag rather than a click.
const DRAG_SLOP: f64 = 4.0;
/// Pointer travel (screen points) in Stage 2 beyond which live cursor pull overrides initial cue.
const PULL_SLOP: f64 = 2.0;
/// Minimum horizontal drag distance (plate mm) to form a valid base footprint.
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

impl PrimBoxMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Corner => "Corner",
            Self::Center => "Center",
            Self::ThreePoint => "3-Point",
        }
    }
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

impl PrimRadialMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Center => "Center",
            Self::TwoPoint => "2-Point",
            Self::ThreePoint => "3-Point",
        }
    }
}

/// What geometric property Stage 2 controls after the Stage 1 base footprint is locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondaryMode {
    /// Pull height vertically along the workplane normal (positive = up, negative = down).
    Height,
    /// Size Torus tube cross-section radius radially from the locked ring centerline.
    Tube,
}

/// Stage 2 state after the Stage 1 base footprint / ring has been defined.
#[derive(Clone, Debug, PartialEq)]
pub struct SecondaryPhase {
    pub mode: SecondaryMode,
    pub center: [f64; 2],
    pub plane: Option<SketchPlane>,
    /// Base plane normal offset (mm) locked at the end of Stage 1.
    pub base_z: f64,
    pub on_surface: bool,
    pub width: f64,
    pub depth: f64,
    pub radius: f64,
    pub radius_y: Option<f64>,
    /// Live signed height (mm; negative pulls downward below `base_z`) for `Height` mode,
    /// or positive tube radius (mm) for `Tube` mode.
    pub value: f64,
    /// Fallback height / tube radius if committed immediately without moving the pointer.
    pub default_value: f64,
    /// True once pointer travel exceeded [`PULL_SLOP`] during Stage 2.
    pub moved: bool,
    /// 3D plate-space point (mm) where Stage 1 ended (origin for exact 3D ray-to-axis height pull).
    pub anchor_3d: [f64; 3],
    /// Screen position where Stage 1 ended (for top-down fallback and pull slop).
    pub start_screen: DVec2,
    /// Screen pixels per mm on the workplane at `anchor_3d` (for top-down view height scaling).
    pub px_per_mm: f64,
    /// Stage 1 base points preserved so `Backspace` returns cleanly to base editing.
    pub undo_base_points: Vec<[f64; 2]>,
    /// Pre-rotation workplane preserved for `Backspace` in 3-Point Box mode.
    pub undo_plane: Option<SketchPlane>,
    /// Pre-rotation base Z preserved for `Backspace` in 3-Point Box mode.
    pub undo_z: f64,
}

/// Visual stage communicated to `overlay::draw_primitive`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewStage {
    /// Idle hover before starting placement: ghosted preview shows active plane alignment.
    Hover,
    /// Stage 1: defining the 2D base footprint (or Torus ring) on the active workplane.
    Base,
    /// Stage 2: defining 3D height along the workplane normal.
    Height,
    /// Stage 2 (Torus): defining tube cross-section radius around the locked ring.
    Tube,
    /// Inline Tab textual dimension input active.
    Typing,
}

/// In-flight interactive primitive placement state, shared between `ToolSet` and `FabToolOverlay`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrimitiveDraft {
    /// Selected Box creation mode (`Corner`, `Center`, `ThreePoint`). Preserved across placements.
    pub box_mode: PrimBoxMode,
    /// Selected radial primitive creation mode (`Center`, `TwoPoint`, `ThreePoint`). Preserved across placements.
    pub radial_mode: PrimRadialMode,
    /// Committed intermediate footprint points for Stage 1 click-move-click and 3-Point workflows.
    pub base_points: Vec<[f64; 2]>,
    /// Active Stage 2 (height pull or torus tube sizing) after finishing Stage 1 base footprint.
    pub secondary: Option<SecondaryPhase>,
    /// Current hovered placement target: `(plane_uv_mm, z_mm, plane, on_surface)`.
    pub hover: Option<([f64; 2], f64, Option<SketchPlane>, bool)>,
    /// Screen position of the active primary press.
    pub down_pos: Option<DVec2>,
    /// Locked anchor point (plane-local mm) on the active placement plane while pressing/dragging.
    pub anchor: Option<[f64; 2]>,
    /// Current pointer point (plane-local mm) on the locked placement plane while dragging/moving.
    pub current: Option<[f64; 2]>,
    /// Locked placement workplane (`None` = horizontal Floor XY, `Some` = XZ, YZ, Screen, or surface).
    pub plane: Option<SketchPlane>,
    /// Locked placement plane elevation / normal offset (mm).
    pub z: f64,
    /// Whether the locked plane sits on top of an existing part surface.
    pub on_surface: bool,
    /// True once pointer travel exceeded [`DRAG_SLOP`] and plane span >= [`MIN_DRAG_MM`].
    pub dragged: bool,
    /// True while Alt is held (Box draws center-out around the anchor instead of corner-to-corner,
    /// and 2-Point radial primitives temporarily switch to Center mode).
    pub centered: bool,
    /// True while Shift is held (locks aspect ratio: square/cube for Box, circle/sphere for radial).
    pub aspect_lock: bool,
    /// Corner-drag direction signs `[sx, sy]` preserved when entering Tab textual input mid-drag.
    pub box_dir: [f64; 2],
    /// Active inline textual dimension input (`Tab` during hover, Stage 1, or Stage 2).
    pub dim_input: Option<DimInput>,
    /// Last object/sketch snap indicator for overlay rendering.
    pub snapped: Option<super::sketch::Snapped>,
    /// Element id of the hovered/targeted 3D part surface (prioritizes its face/circle centers).
    pub focus_element: Option<ElementId>,
}

impl PrimitiveDraft {
    pub fn clear(&mut self) {
        let (box_mode, radial_mode) = (self.box_mode, self.radial_mode);
        *self = Self { box_mode, radial_mode, ..Self::default() };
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
        self.aspect_lock = false;
        self.box_dir = [0.0, 0.0];
        self.dim_input = None;
        self.snapped = None;
        self.base_points.clear();
        self.secondary = None;
    }

    pub fn is_pressed(&self) -> bool {
        self.anchor.is_some()
    }

    pub fn in_progress(&self) -> bool {
        self.anchor.is_some() || !self.base_points.is_empty() || self.secondary.is_some() || self.dim_input.is_some()
    }
}

/// Which secondary property `kind` defines sequentially after its base footprint.
pub fn secondary_mode_for(kind: PrimitiveKind) -> SecondaryMode {
    match kind {
        PrimitiveKind::Torus => SecondaryMode::Tube,
        _ => SecondaryMode::Height,
    }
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

/// Compute `(center_uv, z, plane, size)` for a Stage 1 base footprint defined by `pts`.
/// When `lock_aspect` is `false` (default), Box draws free rectangular bases and radial primitives
/// (`Center` / `TwoPoint`) draw free elliptical bases (`rx, ry`). When `lock_aspect` is `true`
/// (Shift held), Box locks to a square base (`w == d`) and radial primitives lock to a circular
/// base (`rx == ry`).
fn footprint_spec(
    kind: PrimitiveKind,
    d: &PrimitiveDraft,
    pts: &[[f64; 2]],
    base_plane: Option<SketchPlane>,
    base_z: f64,
    alt_center: bool,
    lock_aspect: bool,
) -> Option<([f64; 2], f64, Option<SketchPlane>, PrimitiveSize)> {
    match kind {
        PrimitiveKind::Box => match d.box_mode {
            PrimBoxMode::Corner | PrimBoxMode::Center => {
                if pts.len() < 2 { return None; }
                if (pts[1][0] - pts[0][0]).hypot(pts[1][1] - pts[0][1]) < MIN_DRAG_MM {
                    return None;
                }
                let centered = d.box_mode == PrimBoxMode::Center || alt_center;
                let (at, sz) = drag_spec_ex(kind, pts[0], pts[1], centered, lock_aspect);
                Some((at, base_z, base_plane, sz))
            }
            PrimBoxMode::ThreePoint => {
                if pts.len() < 3 { return None; }
                let sh = super::sketch_geom::rect_shape_from_points_ex(
                    super::sketch_geom::RectMode::ThreePoint,
                    &pts[..3],
                    lock_aspect,
                )?;
                let w = round1(sh.size[0].clamp(1.0, 400.0));
                let dep = round1(sh.size[1].clamp(1.0, 400.0));
                let h = if lock_aspect {
                    w
                } else {
                    round1(((w + dep) * 0.5).clamp(2.0, 400.0))
                };
                let rot_pl = rotate_plane_at(base_plane, base_z, sh.center, sh.turn);
                Some(([0.0, 0.0], 0.0, Some(rot_pl), PrimitiveSize::Box { width: w, depth: dep, height: h }))
            }
        },
        _ => match d.radial_mode {
            PrimRadialMode::Center => {
                if pts.len() < 2 { return None; }
                if (pts[1][0] - pts[0][0]).hypot(pts[1][1] - pts[0][1]) < MIN_DRAG_MM {
                    return None;
                }
                let (at, sz) = drag_spec_ex(kind, pts[0], pts[1], false, lock_aspect);
                Some((at, base_z, base_plane, sz))
            }
            PrimRadialMode::TwoPoint => {
                if pts.len() < 2 { return None; }
                if alt_center {
                    if (pts[1][0] - pts[0][0]).hypot(pts[1][1] - pts[0][1]) < MIN_DRAG_MM {
                        return None;
                    }
                    let (at, sz) = drag_spec_ex(kind, pts[0], pts[1], false, lock_aspect);
                    return Some((at, base_z, base_plane, sz));
                }
                let (a, b) = (pts[0], pts[1]);
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                if lock_aspect {
                    let side = dx.abs().max(dy.abs());
                    let r = side * 0.5;
                    if r < 0.5 {
                        return None;
                    }
                    let c = if dy.abs() < 1e-6 {
                        [(a[0] + b[0]) * 0.5, a[1]]
                    } else if dx.abs() < 1e-6 {
                        [a[0], (a[1] + b[1]) * 0.5]
                    } else {
                        let sx = if dx < 0.0 { -1.0 } else { 1.0 };
                        let sy = if dy < 0.0 { -1.0 } else { 1.0 };
                        [a[0] + sx * r, a[1] + sy * r]
                    };
                    let sz = radial_size_from_axes(kind, r, r);
                    Some(([round1(c[0]), round1(c[1])], base_z, base_plane, sz))
                } else {
                    let rx = dx.abs() * 0.5;
                    let ry = dy.abs() * 0.5;
                    if rx.max(ry) < 0.5 {
                        return None;
                    }
                    let c = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
                    let sz = radial_size_from_axes(kind, rx, ry);
                    Some(([round1(c[0]), round1(c[1])], base_z, base_plane, sz))
                }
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

fn radial_size_from_axes(kind: PrimitiveKind, raw_rx: f64, raw_ry: f64) -> PrimitiveSize {
    let min_r = match kind {
        PrimitiveKind::Torus => 1.5,
        PrimitiveKind::Loft | PrimitiveKind::Revolve | PrimitiveKind::Sweep => 2.0,
        _ => 1.0,
    };
    let rx = round1(raw_rx.clamp(min_r, 200.0));
    let ry = round1(raw_ry.clamp(min_r, 200.0));
    let radius_y = ((rx - ry).abs() > 0.05).then_some(ry);
    let r_avg = (rx + ry) * 0.5;
    match kind {
        PrimitiveKind::Cylinder | PrimitiveKind::Cone => {
            let h = round1((r_avg * 2.0).clamp(2.0, 400.0));
            PrimitiveSize::Radial { radius: rx, radius_y, height: Some(h) }
        }
        PrimitiveKind::Sphere => {
            let h = round1((r_avg * 2.0).clamp(2.0, 400.0));
            PrimitiveSize::Radial { radius: rx, radius_y, height: Some(h) }
        }
        PrimitiveKind::Torus => {
            let tube = round1((rx.min(ry) * 0.28).clamp(0.8, 40.0));
            PrimitiveSize::Torus { radius: rx, radius_y, tube }
        }
        PrimitiveKind::Loft | PrimitiveKind::Revolve => {
            let h = round1((r_avg * 2.0).clamp(4.0, 400.0));
            PrimitiveSize::Radial { radius: rx, radius_y, height: Some(h) }
        }
        PrimitiveKind::Sweep => {
            let h = round1((r_avg * 3.0).clamp(6.0, 400.0));
            PrimitiveSize::Radial { radius: rx, radius_y, height: Some(h) }
        }
        PrimitiveKind::Box => default_size(kind),
    }
}

fn radial_size_from_r(kind: PrimitiveKind, raw_r: f64) -> PrimitiveSize {
    radial_size_from_axes(kind, raw_r, raw_r)
}

/// Effective Box creation mode: holding Alt temporarily switches Corner mode to Center mode.
pub fn effective_box_mode(d: &PrimitiveDraft) -> PrimBoxMode {
    if d.centered && d.box_mode == PrimBoxMode::Corner {
        PrimBoxMode::Center
    } else {
        d.box_mode
    }
}

/// Effective radial creation mode: holding Alt temporarily switches 2-Point mode to Center mode.
pub fn effective_radial_mode(d: &PrimitiveDraft) -> PrimRadialMode {
    if d.centered && d.radial_mode == PrimRadialMode::TwoPoint {
        PrimRadialMode::Center
    } else {
        d.radial_mode
    }
}

/// Edit the primitive draft in place (e.g. changing creation mode from `prim_bar` or Space shortcut).
pub fn edit(cx: &mut Cx, f: impl FnOnce(&mut PrimitiveDraft)) {
    session::with(|s| f(&mut s.primitive));
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Cycle creation mode for the active primitive (`Space` or repeated primitive shortcut):
/// Box: Corner → Center → 3-Point; Radial: Center → 2-Point → 3-Point.
pub fn cycle_mode(cx: &mut Cx, kind: PrimitiveKind) {
    session::with(|s| {
        let d = &mut s.primitive;
        d.clear_drag();
        let mode_label = if kind == PrimitiveKind::Box {
            d.box_mode = match d.box_mode {
                PrimBoxMode::Corner => PrimBoxMode::Center,
                PrimBoxMode::Center => PrimBoxMode::ThreePoint,
                PrimBoxMode::ThreePoint => PrimBoxMode::Corner,
            };
            d.box_mode.label()
        } else {
            d.radial_mode = match d.radial_mode {
                PrimRadialMode::Center => PrimRadialMode::TwoPoint,
                PrimRadialMode::TwoPoint => PrimRadialMode::ThreePoint,
                PrimRadialMode::ThreePoint => PrimRadialMode::Center,
            };
            d.radial_mode.label()
        };
        s.hint = format!("{}: {mode_label}", kind.label());
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Activate `kind`, or if `kind` is already the active primitive tool, cycle its creation mode
/// on a fresh key press (`!is_repeat`).
pub fn activate_or_cycle(cx: &mut Cx, current_tool: Tool, kind: PrimitiveKind, is_repeat: bool) {
    if current_tool == Tool::Primitive(kind) {
        if !is_repeat {
            cycle_mode(cx, kind);
        }
        return;
    }
    cx.action(ShellAction::SetTool(Tool::Primitive(kind)));
}

/// Step back one placement stage (`Cmd/Ctrl+Z` / `Backspace`): exits Stage 2 back to Stage 1 base
/// editing (keeping placed base points), pops the last base point in Stage 1, or cancels inline
/// Tab dimension input.
pub fn undo_step(cx: &mut Cx) -> bool {
    let changed = session::with(|s| {
        if s.primitive.dim_input.take().is_some() {
            if s.primitive.secondary.is_none()
                && s.primitive.base_points.is_empty()
                && s.primitive.anchor.is_none()
            {
                s.primitive.clear_drag();
            }
            return true;
        }
        if let Some(sp) = s.primitive.secondary.take() {
            s.primitive.base_points = sp.undo_base_points;
            s.primitive.plane = sp.undo_plane;
            s.primitive.z = sp.undo_z;
            s.primitive.on_surface = sp.on_surface;
            s.primitive.anchor = None;
            s.primitive.down_pos = None;
            s.primitive.dragged = false;
            if s.primitive.base_points.is_empty() {
                s.primitive.clear_drag();
            }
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
        cx.set_cursor(MouseCursor::Crosshair);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    changed
}

/// Resolved 3D preview geometry shared between the live viewport overlay and committed actions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewSpec {
    pub kind: PrimitiveKind,
    /// Visual stage of the sequential creation flow.
    pub stage: PreviewStage,
    /// Center on the placement plane (plane-local UV, mm).
    pub at: [f64; 2],
    /// Effective bottom elevation / normal offset (mm); shifts below `base_z` when pulling downward.
    pub z: f64,
    /// Original locked Stage-1 base elevation (mm).
    pub base_z: f64,
    /// Live signed height (mm) in `Height` stage, or tube radius (mm) in `Tube` stage.
    pub signed_height: f64,
    /// True once pointer moved during Stage 2 (or aspect lock snapped a nonzero height).
    pub secondary_moved: bool,
    /// Placement workplane (`None` = horizontal Floor XY).
    pub plane: Option<SketchPlane>,
    /// Effective dimensions (default preset dimensions or live dragged/pulled dimensions).
    pub size: PrimitiveSize,
    /// True while actively sizing (Stage 1, Stage 2, or Tab typing).
    pub dragging: bool,
    /// True while Tab textual dimension input is active.
    pub typing: bool,
    /// Anchor point on the placement plane during Stage 1 (for radial/diagonal guides).
    pub anchor: Option<[f64; 2]>,
    /// Current pointer point on the placement plane during Stage 1.
    pub cursor: Option<[f64; 2]>,
    /// True when resting on an existing 3D part surface rather than the bed or space plane.
    pub on_surface: bool,
    /// Up to 2 already-placed footprint points for Stage 1 visual guides.
    pub base_pts: [Option<[f64; 2]>; 2],
    /// True while Shift aspect-ratio lock is active.
    pub aspect_lock: bool,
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

/// Default dimensions (plate mm) matching Fab's primitive presets.
pub fn default_size(kind: PrimitiveKind) -> PrimitiveSize {
    match kind {
        PrimitiveKind::Box => PrimitiveSize::Box { width: 20.0, depth: 20.0, height: 20.0 },
        PrimitiveKind::Cylinder => PrimitiveSize::Radial { radius: 10.0, radius_y: None, height: Some(20.0) },
        PrimitiveKind::Sphere => PrimitiveSize::Radial { radius: 12.0, radius_y: None, height: None },
        PrimitiveKind::Cone => PrimitiveSize::Radial { radius: 12.0, radius_y: None, height: Some(24.0) },
        PrimitiveKind::Torus => PrimitiveSize::Torus { radius: 14.0, radius_y: None, tube: 4.0 },
        PrimitiveKind::Loft => PrimitiveSize::Radial { radius: 12.0, radius_y: None, height: Some(24.0) },
        PrimitiveKind::Sweep => PrimitiveSize::Radial { radius: 10.0, radius_y: None, height: Some(30.0) },
        PrimitiveKind::Revolve => PrimitiveSize::Radial { radius: 12.0, radius_y: None, height: Some(24.0) },
    }
}

/// Compute center and size from a drag between `anchor` and `current` (plate mm).
/// When `lock_aspect` is `false`, Box draws a free rectangular box and radial primitives draw free
/// elliptical footprints (`rx, ry`); when `lock_aspect` is `true` (Shift held), Box locks to a cube
/// (`w == d == h`) and radial primitives lock to exact circles / spheres (`rx == ry`).
pub fn drag_spec_ex(
    kind: PrimitiveKind,
    anchor: [f64; 2],
    current: [f64; 2],
    centered: bool,
    lock_aspect: bool,
) -> ([f64; 2], PrimitiveSize) {
    let dx = current[0] - anchor[0];
    let dy = current[1] - anchor[1];
    match kind {
        PrimitiveKind::Box => {
            if centered {
                if lock_aspect {
                    let side = round1((dx.abs().max(dy.abs()) * 2.0).clamp(2.0, 400.0));
                    (anchor, PrimitiveSize::Box { width: side, depth: side, height: side })
                } else {
                    let w = round1((dx.abs() * 2.0).clamp(2.0, 400.0));
                    let d = round1((dy.abs() * 2.0).clamp(2.0, 400.0));
                    let h = round1(((w + d) * 0.5).clamp(2.0, 400.0));
                    (anchor, PrimitiveSize::Box { width: w, depth: d, height: h })
                }
            } else if lock_aspect {
                let side = round1(dx.abs().max(dy.abs()).clamp(2.0, 400.0));
                let sx = if dx < 0.0 { -1.0 } else { 1.0 };
                let sy = if dy < 0.0 { -1.0 } else { 1.0 };
                let at = [round1(anchor[0] + sx * side * 0.5), round1(anchor[1] + sy * side * 0.5)];
                (at, PrimitiveSize::Box { width: side, depth: side, height: side })
            } else {
                let w = round1(dx.abs().clamp(2.0, 400.0));
                let d = round1(dy.abs().clamp(2.0, 400.0));
                let h = round1(((w + d) * 0.5).clamp(2.0, 400.0));
                let at = [round1((anchor[0] + current[0]) * 0.5), round1((anchor[1] + current[1]) * 0.5)];
                (at, PrimitiveSize::Box { width: w, depth: d, height: h })
            }
        }
        _ => {
            if lock_aspect {
                let r = dx.abs().max(dy.abs());
                (anchor, radial_size_from_axes(kind, r, r))
            } else {
                (anchor, radial_size_from_axes(kind, dx.abs(), dy.abs()))
            }
        }
    }
}

/// Compute center and size from an unmodified (free-aspect) drag between `anchor` and `current` (plate mm).
pub fn drag_spec(kind: PrimitiveKind, anchor: [f64; 2], current: [f64; 2], centered: bool) -> ([f64; 2], PrimitiveSize) {
    drag_spec_ex(kind, anchor, current, centered, false)
}

/// Resolve the effective signed value (`height` or `tube`) in Stage 2 taking `aspect_lock` (Shift) into account.
/// Returns `(signed_value, is_active_preview)` where `is_active_preview` is true when the 3D volume
/// should be drawn actively (pointer moved in Stage 2, or Shift snapped a nonzero locked aspect).
fn effective_secondary_value(kind: PrimitiveKind, sp: &SecondaryPhase, aspect_lock: bool) -> (f64, bool) {
    match sp.mode {
        SecondaryMode::Tube => {
            let max_tube = (sp.radius.min(sp.radius_y.unwrap_or(sp.radius)) * 0.92).max(0.5);
            if sp.moved {
                let step = if aspect_lock { 1.0 } else { 0.5 };
                let snapped = round1(((sp.value.abs() / step).round() * step).clamp(0.5, max_tube));
                (snapped, true)
            } else {
                (sp.default_value.clamp(0.5, max_tube), false)
            }
        }
        SecondaryMode::Height => {
            let sign = if sp.moved && sp.value < 0.0 { -1.0 } else { 1.0 };
            if aspect_lock {
                match kind {
                    PrimitiveKind::Box if (sp.width - sp.depth).abs() < 0.2 => {
                        return (sign * round1(sp.width.clamp(1.0, 400.0)), true);
                    }
                    PrimitiveKind::Sphere => {
                        let rx = sp.radius;
                        let ry = sp.radius_y.unwrap_or(rx);
                        return (sign * round1((rx + ry).clamp(2.0, 400.0)), true);
                    }
                    PrimitiveKind::Cylinder | PrimitiveKind::Cone | PrimitiveKind::Loft | PrimitiveKind::Revolve
                        if sp.radius_y.is_none() =>
                    {
                        return (sign * round1((sp.radius * 2.0).clamp(2.0, 400.0)), true);
                    }
                    _ => {}
                }
            }
            if sp.moved {
                let step = if aspect_lock { 1.0 } else { 0.5 };
                let mag = round1(((sp.value.abs() / step).round() * step).clamp(1.0, 400.0));
                (sign * mag, true)
            } else {
                (sp.default_value, false)
            }
        }
    }
}

/// Resolve Stage 2 state into `(eff_z, size, signed_value, active_preview)`.
fn resolve_secondary(
    kind: PrimitiveKind,
    sp: &SecondaryPhase,
    aspect_lock: bool,
) -> (f64, PrimitiveSize, f64, bool) {
    let (val, active) = effective_secondary_value(kind, sp, aspect_lock);
    match sp.mode {
        SecondaryMode::Tube => {
            let sz = PrimitiveSize::Torus {
                radius: sp.radius,
                radius_y: sp.radius_y,
                tube: val.abs().max(0.5),
            };
            (sp.base_z, sz, val.abs().max(0.5), active)
        }
        SecondaryMode::Height => {
            let h = val.abs().clamp(1.0, 400.0);
            let eff_z = if val < 0.0 { sp.base_z - h } else { sp.base_z };
            let sz = if kind == PrimitiveKind::Box {
                PrimitiveSize::Box { width: sp.width, depth: sp.depth, height: h }
            } else {
                let height_opt = if kind == PrimitiveKind::Sphere
                    && sp.radius_y.is_none()
                    && (h - sp.radius * 2.0).abs() <= 0.05
                {
                    None
                } else {
                    Some(h)
                };
                PrimitiveSize::Radial { radius: sp.radius, radius_y: sp.radius_y, height: height_opt }
            };
            (eff_z, sz, val, active)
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
        let had = s.primitive.anchor.is_some()
            || !s.primitive.base_points.is_empty()
            || s.primitive.secondary.is_some()
            || s.primitive.hover.is_some()
            || s.primitive.dim_input.is_some();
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
        (PrimitiveKind::Sphere, PrimitiveSize::Radial { radius, radius_y: Some(ry), height: Some(h) }) => vec![
            DimField::mm("Rx", radius, 1.0, 250.0),
            DimField::mm("Ry", ry, 1.0, 250.0),
            DimField::mm("H", h, 2.0, 400.0),
        ],
        (PrimitiveKind::Sphere, PrimitiveSize::Radial { radius, radius_y: None, height: Some(h) }) => vec![
            DimField::mm("R", radius, 1.0, 250.0),
            DimField::mm("H", h, 2.0, 400.0),
        ],
        (PrimitiveKind::Sphere, PrimitiveSize::Radial { radius, radius_y: Some(ry), height: None }) => vec![
            DimField::mm("Rx", radius, 1.0, 250.0),
            DimField::mm("Ry", ry, 1.0, 250.0),
        ],
        (PrimitiveKind::Sphere, PrimitiveSize::Radial { radius, .. }) => vec![
            DimField::mm("R", radius, 1.0, 250.0),
        ],
        (PrimitiveKind::Torus, PrimitiveSize::Torus { radius, radius_y: Some(ry), tube }) => vec![
            DimField::mm("Rx", radius, 1.5, 250.0),
            DimField::mm("Ry", ry, 1.5, 250.0),
            DimField::mm("Tube", tube, 0.5, 100.0),
        ],
        (PrimitiveKind::Torus, PrimitiveSize::Torus { radius, radius_y: None, tube }) => vec![
            DimField::mm("R", radius, 1.5, 250.0),
            DimField::mm("Tube", tube, 0.5, 100.0),
        ],
        (PrimitiveKind::Torus, PrimitiveSize::Radial { radius, radius_y, .. }) => {
            let (major, tube) = torus_major_tube(radius.max(radius_y.unwrap_or(radius)));
            fields_for(kind, PrimitiveSize::Torus { radius: major, radius_y, tube })
        }
        (PrimitiveKind::Sweep, PrimitiveSize::Radial { radius, radius_y: Some(ry), height }) => vec![
            DimField::mm("Rx", radius, 2.0, 250.0),
            DimField::mm("Ry", ry, 2.0, 250.0),
            DimField::mm("H", height.unwrap_or((radius + ry) * 1.5), 6.0, 400.0),
        ],
        (PrimitiveKind::Sweep, PrimitiveSize::Radial { radius, height, .. }) => vec![
            DimField::mm("R", radius, 2.0, 250.0),
            DimField::mm("H", height.unwrap_or(radius * 3.0), 6.0, 400.0),
        ],
        (PrimitiveKind::Loft | PrimitiveKind::Revolve, PrimitiveSize::Radial { radius, radius_y: Some(ry), height }) => vec![
            DimField::mm("Rx", radius, 2.0, 250.0),
            DimField::mm("Ry", ry, 2.0, 250.0),
            DimField::mm("H", height.unwrap_or(radius + ry), 4.0, 400.0),
        ],
        (PrimitiveKind::Loft | PrimitiveKind::Revolve, PrimitiveSize::Radial { radius, height, .. }) => vec![
            DimField::mm("R", radius, 2.0, 250.0),
            DimField::mm("H", height.unwrap_or(radius * 2.0), 4.0, 400.0),
        ],
        (_, PrimitiveSize::Radial { radius, radius_y: Some(ry), height }) => vec![
            DimField::mm("Rx", radius, 1.0, 250.0),
            DimField::mm("Ry", ry, 1.0, 250.0),
            DimField::mm("H", height.unwrap_or(radius + ry), 1.0, 400.0),
        ],
        (_, PrimitiveSize::Radial { radius, height, .. }) => vec![
            DimField::mm("R", radius, 1.0, 250.0),
            DimField::mm("H", height.unwrap_or(radius * 2.0), 1.0, 400.0),
        ],
        _ => fields_for(kind, default_size(kind)),
    }
}

fn size_from_dim(kind: PrimitiveKind, dim: &DimInput) -> PrimitiveSize {
    let has_ry = dim.fields.get(1).is_some_and(|f| f.label == "Ry");
    match kind {
        PrimitiveKind::Box => PrimitiveSize::Box {
            width: round1(dim.value(0)),
            depth: round1(dim.value(1)),
            height: round1(dim.value(2)),
        },
        PrimitiveKind::Torus => {
            let rx = round1(dim.value(0));
            let (radius_y, t_idx) = if has_ry {
                let ry = round1(dim.value(1));
                (((rx - ry).abs() > 0.05).then_some(ry), 2)
            } else {
                (None, 1)
            };
            let max_tube = (rx.min(radius_y.unwrap_or(rx)) * 0.92).max(0.5);
            let tube = round1(dim.value(t_idx).clamp(0.5, max_tube));
            PrimitiveSize::Torus { radius: rx, radius_y, tube }
        }
        PrimitiveKind::Sphere => {
            let rx = round1(dim.value(0));
            let radius_y = has_ry.then(|| round1(dim.value(1))).filter(|&ry| (rx - ry).abs() > 0.05);
            let h_idx = if has_ry { 2 } else { 1 };
            let height = dim
                .fields
                .get(h_idx)
                .filter(|f| f.label == "H")
                .map(|_| round1(dim.value(h_idx)))
                .filter(|&h| !(radius_y.is_none() && (h - rx * 2.0).abs() <= 0.05));
            PrimitiveSize::Radial { radius: rx, radius_y, height }
        }
        _ => {
            let rx = round1(dim.value(0));
            let (radius_y, h_idx) = if has_ry {
                let ry = round1(dim.value(1));
                (((rx - ry).abs() > 0.05).then_some(ry), 2)
            } else {
                (None, 1)
            };
            PrimitiveSize::Radial { radius: rx, radius_y, height: Some(round1(dim.value(h_idx))) }
        }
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
            stage: PreviewStage::Typing,
            at,
            z: d.z,
            base_z: d.z,
            signed_height: 0.0,
            secondary_moved: true,
            plane: d.plane,
            size,
            dragging: true,
            typing: true,
            anchor: Some(anchor),
            cursor: None,
            on_surface: d.on_surface,
            base_pts: [None, None],
            aspect_lock: false,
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
        // Pressing Tab during Stage 2 locks the base and focuses directly on H / Tube!
        if let Some(sp) = s.primitive.secondary.take() {
            let (eff_z, mut size, _, _) = resolve_secondary(kind, &sp, s.primitive.aspect_lock);
            if kind == PrimitiveKind::Sphere {
                if let PrimitiveSize::Radial { radius, radius_y, height: None } = size {
                    size = PrimitiveSize::Radial {
                        radius,
                        radius_y,
                        height: Some(round1((radius + radius_y.unwrap_or(radius)).clamp(2.0, 400.0))),
                    };
                }
            }
            let fields = fields_for(kind, size);
            let last_idx = fields.len().saturating_sub(1);
            let mut dim = DimInput::new(fields);
            dim.focus = last_idx;
            s.primitive.anchor = Some(sp.center);
            s.primitive.current = Some(sp.center);
            s.primitive.plane = sp.plane;
            s.primitive.z = eff_z;
            s.primitive.on_surface = sp.on_surface;
            s.primitive.centered = true;
            s.primitive.box_dir = [1.0, 1.0];
            s.primitive.dragged = true;
            s.primitive.base_points.clear();
            s.primitive.dim_input = Some(dim);
            updated_draft = Some(s.primitive.clone());
            return;
        }
        if let Some(anchor) = s.primitive.anchor {
            let cur = s.primitive.current.unwrap_or(anchor);
            let size = if s.primitive.dragged {
                drag_spec_ex(kind, anchor, cur, s.primitive.centered, s.primitive.aspect_lock).1
            } else {
                default_size(kind)
            };
            let dx = cur[0] - anchor[0];
            let dy = cur[1] - anchor[1];
            s.primitive.box_dir = [if dx < -1e-4 { -1.0 } else { 1.0 }, if dy < -1e-4 { -1.0 } else { 1.0 }];
            s.primitive.dragged = true;
            s.primitive.dim_input = Some(DimInput::new(fields_for(kind, size)));
            updated_draft = Some(s.primitive.clone());
        } else if !s.primitive.base_points.is_empty() {
            let p0 = s.primitive.base_points[0];
            let cur = s.primitive.current.or_else(|| s.primitive.hover.map(|h| h.0)).unwrap_or(p0);
            let mut pts = s.primitive.base_points.clone();
            pts.push(cur);
            let (at, z, pl, size, centered) = if let Some((at, z, pl, sz)) = footprint_spec(
                kind,
                &s.primitive,
                &pts,
                s.primitive.plane,
                s.primitive.z,
                s.primitive.centered,
                s.primitive.aspect_lock,
            ) {
                (at, z, pl, sz, true)
            } else {
                (p0, s.primitive.z, s.primitive.plane, default_size(kind), true)
            };
            s.primitive.anchor = Some(at);
            s.primitive.current = Some(at);
            s.primitive.plane = pl;
            s.primitive.z = z;
            s.primitive.centered = centered;
            s.primitive.box_dir = [1.0, 1.0];
            s.primitive.dragged = true;
            s.primitive.base_points.clear();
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
        s.hint = idle_hint(kind, &s.primitive);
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
    cx.set_cursor(MouseCursor::Crosshair);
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
        if matches!(key, KeyCode::ReturnKey | KeyCode::NumpadEnter) && !mods.control && !mods.logo {
            let (sp_opt, quick_place) = session::with(|s| {
                let sp = s.primitive.secondary.clone();
                let qp = if sp.is_none() && s.primitive.base_points.len() == 1 {
                    Some((s.primitive.base_points[0], s.primitive.z, s.primitive.plane))
                } else {
                    None
                };
                (sp, qp)
            });
            if let Some(sp) = sp_opt {
                if !repeat {
                    commit_secondary_phase(cx, kind, sp, mods.shift || draft().aspect_lock);
                }
                return true;
            }
            if let Some((at, z, plane)) = quick_place {
                if !repeat {
                    commit_primitive(cx, kind, at, z, None, plane);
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
        KeyCode::KeyA if mods.is_primary() && !mods.alt && !mods.shift => {
            if session::with(|s| s.primitive.dim_input.as_mut().is_some_and(|d| d.select_all())) {
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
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
    if let Some(sp) = d.secondary.as_ref() {
        let (eff_z, size, signed_val, active_preview) = resolve_secondary(kind, sp, d.aspect_lock);
        let stage = match sp.mode {
            SecondaryMode::Height => PreviewStage::Height,
            SecondaryMode::Tube => PreviewStage::Tube,
        };
        return Some(PreviewSpec {
            kind,
            stage,
            at: sp.center,
            z: eff_z,
            base_z: sp.base_z,
            signed_height: signed_val,
            secondary_moved: active_preview,
            plane: sp.plane,
            size,
            dragging: true,
            typing: false,
            anchor: Some(sp.center),
            cursor: None,
            on_surface: sp.on_surface,
            base_pts: [None, None],
            aspect_lock: d.aspect_lock,
        });
    }
    if let Some(anchor) = d.anchor {
        if let Some(dim) = d.dim_input.as_ref() {
            let size = size_from_dim(kind, dim);
            let at = center_from_dim(kind, anchor, d.centered || d.box_mode == PrimBoxMode::Center, d.box_dir, size);
            return Some(PreviewSpec {
                kind,
                stage: PreviewStage::Typing,
                at,
                z: d.z,
                base_z: d.z,
                signed_height: 0.0,
                secondary_moved: true,
                plane: d.plane,
                size,
                dragging: true,
                typing: true,
                anchor: Some(anchor),
                cursor: None,
                on_surface: d.on_surface,
                base_pts: [None, None],
                aspect_lock: false,
            });
        }
        let cur = d.current.unwrap_or(anchor);
        if d.dragged {
            let mut pts = d.base_points.clone();
            if pts.is_empty() {
                pts.push(anchor);
            }
            pts.push(cur);
            if let Some((at, z, plane, size)) = footprint_spec(kind, &d, &pts, d.plane, d.z, d.centered, d.aspect_lock) {
                return Some(PreviewSpec {
                    kind,
                    stage: PreviewStage::Base,
                    at,
                    z,
                    base_z: z,
                    signed_height: 0.0,
                    secondary_moved: false,
                    plane,
                    size,
                    dragging: true,
                    typing: false,
                    anchor: Some(anchor),
                    cursor: Some(cur),
                    on_surface: d.on_surface,
                    base_pts: bp,
                    aspect_lock: d.aspect_lock,
                });
            }
        }
        return Some(PreviewSpec {
            kind,
            stage: PreviewStage::Base,
            at: anchor,
            z: d.z,
            base_z: d.z,
            signed_height: 0.0,
            secondary_moved: false,
            plane: d.plane,
            size: default_size(kind),
            dragging: false,
            typing: false,
            anchor: Some(anchor),
            cursor: Some(cur),
            on_surface: d.on_surface,
            base_pts: bp,
            aspect_lock: d.aspect_lock,
        });
    }
    // Stage 1 click-move-click in progress (1 or 2 base points already placed, hovering next point).
    if !d.base_points.is_empty() {
        let cur = d.hover.map(|h| h.0).or(d.current).unwrap_or(d.base_points[0]);
        let mut pts = d.base_points.clone();
        pts.push(cur);
        if let Some((at, z, plane, size)) = footprint_spec(kind, &d, &pts, d.plane, d.z, d.centered, d.aspect_lock) {
            return Some(PreviewSpec {
                kind,
                stage: PreviewStage::Base,
                at,
                z,
                base_z: z,
                signed_height: 0.0,
                secondary_moved: false,
                plane,
                size,
                dragging: true,
                typing: false,
                anchor: Some(d.base_points[0]),
                cursor: Some(cur),
                on_surface: d.on_surface,
                base_pts: bp,
                aspect_lock: d.aspect_lock,
            });
        }
        return Some(PreviewSpec {
            kind,
            stage: PreviewStage::Base,
            at: cur,
            z: d.z,
            base_z: d.z,
            signed_height: 0.0,
            secondary_moved: false,
            plane: d.plane,
            size: default_size(kind),
            dragging: false,
            typing: false,
            anchor: Some(d.base_points[0]),
            cursor: Some(cur),
            on_surface: d.on_surface,
            base_pts: bp,
            aspect_lock: d.aspect_lock,
        });
    }
    let (at, z, plane, on_surface) = d.hover?;
    Some(PreviewSpec {
        kind,
        stage: PreviewStage::Hover,
        at,
        z,
        base_z: z,
        signed_height: 0.0,
        secondary_moved: false,
        plane,
        size: default_size(kind),
        dragging: false,
        typing: false,
        anchor: None,
        cursor: None,
        on_surface,
        base_pts: [None, None],
        aspect_lock: d.aspect_lock,
    })
}

/// Short dimension readout shown next to the cursor while sizing Stage 1 or Stage 2.
pub fn preview_label(spec: &PreviewSpec) -> String {
    if spec.stage == PreviewStage::Base {
        return match (spec.kind, spec.size) {
            (PrimitiveKind::Box, PrimitiveSize::Box { width, depth, .. }) => {
                if (width - depth).abs() < 0.05 && spec.aspect_lock {
                    format!("Square base  {width:.1} × {depth:.1} mm")
                } else {
                    format!("Box base  {width:.1} × {depth:.1} mm")
                }
            }
            (PrimitiveKind::Torus, PrimitiveSize::Torus { radius, radius_y: Some(ry), .. }) => {
                format!("Torus ring  Rx {radius:.1} × Ry {ry:.1} mm")
            }
            (PrimitiveKind::Torus, PrimitiveSize::Torus { radius, .. }) => {
                format!("Torus ring  R {radius:.1} mm (Ø {:.1})", radius * 2.0)
            }
            (kind, PrimitiveSize::Radial { radius, radius_y: Some(ry), .. }) => {
                format!("{} base  Rx {radius:.1} × Ry {ry:.1} mm", kind.label())
            }
            (kind, PrimitiveSize::Radial { radius, .. }) => {
                format!("{} base  R {radius:.1} mm (Ø {:.1})", kind.label(), radius * 2.0)
            }
            _ => spec.kind.label().to_string(),
        };
    }
    match (spec.kind, spec.size) {
        (PrimitiveKind::Box, PrimitiveSize::Box { width, depth, height }) => {
            if spec.dragging && (width - depth).abs() < 0.05 && (depth - height).abs() < 0.05 {
                format!("Cube  {width:.1} × {depth:.1} × {height:.1} mm")
            } else {
                format!("Box  {width:.1} × {depth:.1} × {height:.1} mm")
            }
        }
        (PrimitiveKind::Cylinder, PrimitiveSize::Radial { radius, radius_y: Some(ry), height }) => {
            format!("Cylinder  Rx {radius:.1} × Ry {ry:.1} · H {:.1} mm", height.unwrap_or(radius + ry))
        }
        (PrimitiveKind::Cylinder, PrimitiveSize::Radial { radius, height, .. }) => {
            format!("Cylinder  R {radius:.1} · H {:.1} mm", height.unwrap_or(radius * 2.0))
        }
        (PrimitiveKind::Sphere, PrimitiveSize::Radial { radius, radius_y, height }) => {
            let ry = radius_y.unwrap_or(radius);
            let h = height.unwrap_or(radius + ry);
            if radius_y.is_none() && (h - radius * 2.0).abs() <= 0.1 {
                format!("Sphere  R {radius:.1} mm (Ø {:.1})", radius * 2.0)
            } else {
                format!("Ellipsoid  {:.1} × {:.1} × {h:.1} mm", radius * 2.0, ry * 2.0)
            }
        }
        (PrimitiveKind::Cone, PrimitiveSize::Radial { radius, radius_y: Some(ry), height }) => {
            format!("Cone  Rx {radius:.1} × Ry {ry:.1} · H {:.1} mm", height.unwrap_or(radius + ry))
        }
        (PrimitiveKind::Cone, PrimitiveSize::Radial { radius, height, .. }) => {
            format!("Cone  R {radius:.1} · H {:.1} mm", height.unwrap_or(radius * 2.0))
        }
        (PrimitiveKind::Torus, PrimitiveSize::Torus { radius, radius_y: Some(ry), tube }) => {
            format!("Torus  Rx {radius:.1} × Ry {ry:.1} · Tube {tube:.1} mm")
        }
        (PrimitiveKind::Torus, PrimitiveSize::Torus { radius, tube, .. }) => {
            format!("Torus  R {radius:.1} · Tube {tube:.1} mm")
        }
        (PrimitiveKind::Torus, PrimitiveSize::Radial { radius, radius_y: Some(ry), .. }) => {
            let (major, tube) = torus_major_tube(radius.max(ry));
            format!("Torus  Rx {radius:.1} × Ry {ry:.1} · Tube {tube:.1} mm (R {major:.1})")
        }
        (PrimitiveKind::Torus, PrimitiveSize::Radial { radius, .. }) => {
            let (major, tube) = torus_major_tube(radius);
            format!("Torus  R {major:.1} · Tube {tube:.1} mm")
        }
        (PrimitiveKind::Loft, PrimitiveSize::Radial { radius, radius_y: Some(ry), height }) => {
            format!("Loft  Rx {radius:.1} × Ry {ry:.1} · H {:.1} mm", height.unwrap_or(radius + ry))
        }
        (PrimitiveKind::Loft, PrimitiveSize::Radial { radius, height, .. }) => {
            format!("Loft  R {radius:.1} · H {:.1} mm", height.unwrap_or(radius * 2.0))
        }
        (PrimitiveKind::Sweep, PrimitiveSize::Radial { radius, radius_y: Some(ry), height }) => {
            let scale = (radius.max(ry) / 10.0).max(0.2);
            let tube = round1((4.0 * scale).clamp(0.8, 40.0));
            format!("Sweep  Rx {radius:.1} × Ry {ry:.1} · Tube {tube:.1} · H {:.1} mm", height.unwrap_or((radius + ry) * 1.5))
        }
        (PrimitiveKind::Sweep, PrimitiveSize::Radial { radius, height, .. }) => {
            let scale = (radius / 10.0).max(0.2);
            let tube = round1((4.0 * scale).clamp(0.8, 40.0));
            format!("Sweep  Tube {tube:.1} · H {:.1} mm", height.unwrap_or(radius * 3.0))
        }
        (PrimitiveKind::Revolve, PrimitiveSize::Radial { radius, radius_y: Some(ry), height }) => {
            format!("Revolve  Rx {radius:.1} × Ry {ry:.1} · H {:.1} mm", height.unwrap_or(radius + ry))
        }
        (PrimitiveKind::Revolve, PrimitiveSize::Radial { radius, height, .. }) => {
            format!("Revolve  R {radius:.1} · H {:.1} mm", height.unwrap_or(radius * 2.0))
        }
        _ => spec.kind.label().to_string(),
    }
}

/// Whether the primitive tool claims this pointer event ahead of the camera navigator.
/// Primary presses (including Shift for aspect-ratio lock and Alt for center-out Box) belong to
/// this tool; Ctrl/Cmd + primary, middle, right, and scroll still navigate freely.
pub fn owns_input(state: &AppState, input: &ViewportInput) -> bool {
    if !active(state) {
        return false;
    }
    let busy = session::with(|s| s.primitive.is_pressed() || s.primitive.secondary.is_some());
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, mods, .. } => {
            !mods.control && !mods.logo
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
/// - freely orbited views place on the horizontal Floor (`XY`) plane.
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

/// Project the pointer onto the locked placement plane during Stage 1.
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

/// Signed height (mm) along `sp.plane`'s normal computed from pointer `pos` via exact 3D ray-to-axis
/// closest point in oblique/perspective views, falling back cleanly to zoomed vertical screen travel
/// in top-down/bottom-up views looking straight along the normal.
fn pull_height_mm(state: &AppState, rect: Rect, pane: PaneId, sp: &SecondaryPhase, pos: DVec2) -> f64 {
    let cam = *state.view.camera(pane);
    let view = cam.target - cam.eye;
    let vlen = view.length() as f64;
    let n = sp.plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal);
    let view_dot_n = if vlen > 1e-6 {
        ((view.x as f64 * n[0] + view.y as f64 * n[1] + view.z as f64 * n[2]) / vlen).abs()
    } else {
        1.0
    };
    if view_dot_n < 0.90 {
        let ray = ViewProjector::new(cam, rect).ray(pos);
        let r0 = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
        let d = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
        let w0 = [sp.anchor_3d[0] - r0[0], sp.anchor_3d[1] - r0[1], sp.anchor_3d[2] - r0[2]];
        let b = n[0] * d[0] + n[1] * d[1] + n[2] * d[2];
        let denom = 1.0 - b * b;
        if denom > 1e-3 {
            let c = n[0] * w0[0] + n[1] * w0[1] + n[2] * w0[2];
            let e = d[0] * w0[0] + d[1] * w0[1] + d[2] * w0[2];
            let h = (b * e - c) / denom;
            let t = e + h * b;
            if h.is_finite() && t > 0.0 {
                return h.clamp(-400.0, 400.0);
            }
        }
    }
    (-(pos.y - sp.start_screen.y) / sp.px_per_mm.max(0.25)).clamp(-400.0, 400.0)
}

/// Tube cross-section radius (mm) computed from pointer `pos` during Stage 2 of Torus creation:
/// measures exact radial distance from the locked ring centerline on the workplane (keeping the
/// outer/inner rim glued 1-to-1 to the cursor), plus vertical fallback in edge-on views.
fn pull_tube_mm(state: &AppState, rect: Rect, pane: PaneId, sp: &SecondaryPhase, pos: DVec2) -> f64 {
    let rx = sp.radius.max(1.5);
    let ry = sp.radius_y.unwrap_or(rx).max(1.5);
    let max_tube = (rx.min(ry) * 0.92).max(0.5);
    let mut best: Option<f64> = None;
    if let Some(p) = super::sketch::on_plane_frame(state, rect, pos, sp.plane, sp.base_z, pane) {
        let dx = p[0] - sp.center[0];
        let dy = p[1] - sp.center[1];
        let r_cur = dx.hypot(dy);
        if r_cur.is_finite() && r_cur < 5000.0 {
            let ang = dy.atan2(dx);
            let r_ring = (rx * ry) / (ry * ang.cos()).hypot(rx * ang.sin()).max(1e-6);
            best = Some((r_cur - r_ring).abs());
        }
    }
    let cam = *state.view.camera(pane);
    let view = cam.target - cam.eye;
    let vlen = view.length() as f64;
    let n = sp.plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal);
    let view_dot_n = if vlen > 1e-6 {
        ((view.x as f64 * n[0] + view.y as f64 * n[1] + view.z as f64 * n[2]) / vlen).abs()
    } else {
        1.0
    };
    if best.is_none() || view_dot_n < 0.35 {
        let v = pull_height_mm(state, rect, pane, sp, pos).abs();
        best = Some(best.map_or(v, |b| b.max(v)));
    }
    best.unwrap_or(sp.default_value).clamp(0.5, max_tube)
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
        s.hint = idle_hint(kind, &s.primitive);
    });
    cx.action(PartAction::AddPrimitive { kind, at, z, size, plane });
    cx.set_cursor(MouseCursor::Crosshair);
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    InputResponse { cursor: Some(MouseCursor::Crosshair), ..InputResponse::consumed() }
}

fn commit_secondary_phase(cx: &mut Cx, kind: PrimitiveKind, sp: SecondaryPhase, aspect_lock: bool) -> InputResponse {
    let (eff_z, size, _, _) = resolve_secondary(kind, &sp, aspect_lock);
    commit_primitive(cx, kind, sp.center, eff_z, Some(size), sp.plane)
}

#[allow(clippy::too_many_arguments)]
fn enter_secondary_phase(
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
    end_uv: [f64; 2],
    end_pos: DVec2,
    undo_base_points: Vec<[f64; 2]>,
    undo_plane: Option<SketchPlane>,
    undo_z: f64,
    aspect_lock: bool,
) -> InputResponse {
    let mode = secondary_mode_for(kind);
    let anchor_3d = match undo_plane {
        Some(pl) => pl.to_plate(end_uv, undo_z),
        None => [end_uv[0], end_uv[1], undo_z],
    };
    let u_vec = plane.map_or([1.0, 0.0, 0.0], |pl| pl.u);
    let p_a = super::sketch::screen_3d(state, rect, pane, anchor_3d);
    let p_b = super::sketch::screen_3d(
        state,
        rect,
        pane,
        [anchor_3d[0] + u_vec[0] * 10.0, anchor_3d[1] + u_vec[1] * 10.0, anchor_3d[2] + u_vec[2] * 10.0],
    );
    let px_per_mm = match (p_a, p_b) {
        (Some(a), Some(b)) => ((b - a).length() * 0.1).max(0.25),
        _ => 4.0,
    };
    let (width, depth, radius, radius_y, default_value) = match size {
        PrimitiveSize::Box { width, depth, height } => (width, depth, 0.0, None, height),
        PrimitiveSize::Radial { radius, radius_y, height } => {
            (0.0, 0.0, radius, radius_y, height.unwrap_or(radius + radius_y.unwrap_or(radius)))
        }
        PrimitiveSize::Torus { radius, radius_y, tube } => (0.0, 0.0, radius, radius_y, tube),
    };
    let sp = SecondaryPhase {
        mode,
        center: at,
        plane,
        base_z: z,
        on_surface,
        width,
        depth,
        radius,
        radius_y,
        value: default_value,
        default_value,
        moved: false,
        anchor_3d,
        start_screen: end_pos,
        px_per_mm,
        undo_base_points,
        undo_plane,
        undo_z,
    };
    let cursor = match mode {
        SecondaryMode::Height => MouseCursor::NsResize,
        SecondaryMode::Tube => MouseCursor::EwResize,
    };
    session::with(|s| {
        s.primitive.anchor = None;
        s.primitive.down_pos = None;
        s.primitive.current = None;
        s.primitive.dragged = false;
        s.primitive.aspect_lock = aspect_lock;
        s.primitive.base_points.clear();
        s.primitive.snapped = None;
        s.primitive.secondary = Some(sp);
        s.hint = match mode {
            SecondaryMode::Height => format!(
                "Move to set height (Enter: {default_value:.1} mm) · Click to create · Tab: type · Backspace: back"
            ),
            SecondaryMode::Tube => format!(
                "Move radially to set tube thickness (Enter: {default_value:.1} mm) · Click to create · Tab: type · Backspace: back"
            ),
        };
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    InputResponse { cursor: Some(cursor), ..InputResponse::consumed() }
}

fn is_three_point_mode(kind: PrimitiveKind, d: &PrimitiveDraft) -> bool {
    (kind == PrimitiveKind::Box && d.box_mode == PrimBoxMode::ThreePoint)
        || (kind != PrimitiveKind::Box && d.radial_mode == PrimRadialMode::ThreePoint)
}

fn idle_hint(kind: PrimitiveKind, d: &PrimitiveDraft) -> String {
    match kind {
        PrimitiveKind::Box => match d.box_mode {
            PrimBoxMode::Corner => if d.base_points.is_empty() {
                "Box (Corner): click or drag base corner 1 · Shift: square · Space: mode · Tab: type".into()
            } else {
                "Box (Corner): click opposite base corner · Shift: square · Backspace: back".into()
            },
            PrimBoxMode::Center => if d.base_points.is_empty() {
                "Box (Center): click or drag base center · Shift: square · Space: mode · Tab: type".into()
            } else {
                "Box (Center): click base corner · Shift: square · Backspace: back".into()
            },
            PrimBoxMode::ThreePoint => match d.base_points.len() {
                0 => "Box (3-Point): click 1st edge corner · Space: mode · Esc: cancel".into(),
                1 => "Box (3-Point): click 2nd edge corner (sets angle) · Backspace: back".into(),
                _ => "Box (3-Point): click base depth point · Shift: square · Backspace: back".into(),
            },
        },
        _ => {
            let what = if kind == PrimitiveKind::Torus { "ring" } else { "base" };
            let lock_word = if kind == PrimitiveKind::Sphere { "circle" } else { "circle" };
            match d.radial_mode {
                PrimRadialMode::Center => if d.base_points.is_empty() {
                    format!("{} (Center): click or drag {what} center · Shift: {lock_word} · Space: mode · Tab: type", kind.label())
                } else {
                    format!("{} (Center): click {what} perimeter · Shift: {lock_word} · Backspace: back", kind.label())
                },
                PrimRadialMode::TwoPoint => if d.base_points.is_empty() {
                    format!("{} (2-Point): click or drag 1st {what} corner · Shift: {lock_word} · Space: mode", kind.label())
                } else {
                    format!("{} (2-Point): click 2nd {what} corner · Shift: {lock_word} · Backspace: back", kind.label())
                },
                PrimRadialMode::ThreePoint => match d.base_points.len() {
                    0 => format!("{} (3-Point): click {what} point 1 of 3 · Space: mode · Esc: cancel", kind.label()),
                    1 => format!("{} (3-Point): click {what} point 2 of 3 · Backspace: back", kind.label()),
                    _ => format!("{} (3-Point): click {what} point 3 of 3 · Backspace: back", kind.label()),
                },
            }
        }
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
            if !mods.control && !mods.logo =>
        {
            if text_input_active() {
                commit_dim_input(cx, state);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            // Stage 2: primary click commits the live height / tube thickness!
            if let Some(sp) = session::with(|s| s.primitive.secondary.clone()) {
                return Some(commit_secondary_phase(cx, kind, sp, mods.shift));
            }
            let d_now = draft();
            // Stage 1 continuation: 1 or 2 base points already locked on the workplane.
            if !d_now.base_points.is_empty() {
                let Some((pt, _)) = drag_on_plane(
                    state, input.rect, pos, d_now.plane, d_now.z, pane, snap, d_now.on_surface, d_now.focus_element,
                ) else {
                    return Some(crosshair);
                };
                if is_three_point_mode(kind, &d_now) {
                    if d_now.base_points.len() == 1 {
                        let p0 = d_now.base_points[0];
                        if (pt[0] - p0[0]).hypot(pt[1] - p0[1]) >= MIN_DRAG_MM {
                            session::with(|s| {
                                s.primitive.aspect_lock = mods.shift;
                                s.primitive.base_points.push(pt);
                                s.primitive.current = Some(pt);
                                s.hint = idle_hint(kind, &s.primitive);
                            });
                            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                        }
                        return Some(crosshair);
                    }
                    let pts = [d_now.base_points[0], d_now.base_points[1], pt];
                    if let Some((at, z, pl, sz)) = footprint_spec(kind, &d_now, &pts, d_now.plane, d_now.z, false, mods.shift) {
                        return Some(enter_secondary_phase(
                            cx, state, input.rect, pane, kind, at, z, sz, pl, d_now.on_surface,
                            pt, pos, d_now.base_points.clone(), d_now.plane, d_now.z, mods.shift,
                        ));
                    }
                    cx.action(ShellAction::NoticeError {
                        view: NoticeView::Plate,
                        text: "Pick a non-collinear third point to complete the footprint".into(),
                    });
                    return Some(crosshair);
                }
                // 2-point modes (Corner, Center, 2-Point): 2nd click completes Stage 1 base -> enters Stage 2!
                let pts = [d_now.base_points[0], pt];
                let centered = mods.alt || d_now.centered;
                if let Some((at, z, pl, sz)) = footprint_spec(kind, &d_now, &pts, d_now.plane, d_now.z, centered, mods.shift) {
                    return Some(enter_secondary_phase(
                        cx, state, input.rect, pane, kind, at, z, sz, pl, d_now.on_surface,
                        pt, pos, d_now.base_points.clone(), d_now.plane, d_now.z, mods.shift,
                    ));
                }
                return Some(crosshair);
            }

            let Some((at, z, plane, on_surface, snapped, focus_element)) = pick_target(state, input.rect, pos, input.hit, pane, snap) else {
                cx.action(ShellAction::NoticeError {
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
                s.primitive.centered = mods.alt;
                s.primitive.aspect_lock = mods.shift;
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
            // Stage 2: live interactive Height pull or Torus Tube sizing.
            let sp = session::with(|s| s.primitive.secondary.clone());
            if let Some(sp) = sp {
                let moved = sp.moved || (pos - sp.start_screen).length() > PULL_SLOP;
                let raw_val = if moved {
                    match sp.mode {
                        SecondaryMode::Height => pull_height_mm(state, input.rect, pane, &sp, pos),
                        SecondaryMode::Tube => pull_tube_mm(state, input.rect, pane, &sp, pos),
                    }
                } else {
                    sp.value
                };
                let cursor = match sp.mode {
                    SecondaryMode::Height => MouseCursor::NsResize,
                    SecondaryMode::Tube => MouseCursor::EwResize,
                };
                session::with(|s| {
                    s.primitive.aspect_lock = mods.shift;
                    if let Some(sec) = &mut s.primitive.secondary {
                        sec.moved = moved;
                        sec.value = raw_val;
                        let (eff_z, sz, signed_val, active_preview) = resolve_secondary(kind, sec, mods.shift);
                        let stage = match sec.mode {
                            SecondaryMode::Height => PreviewStage::Height,
                            SecondaryMode::Tube => PreviewStage::Tube,
                        };
                        s.hint = format!(
                            "{} · Click or Enter to create · Tab: type · Backspace: back",
                            preview_label(&PreviewSpec {
                                kind,
                                stage,
                                at: sec.center,
                                z: eff_z,
                                base_z: sec.base_z,
                                signed_height: signed_val,
                                secondary_moved: active_preview,
                                plane: sec.plane,
                                size: sz,
                                dragging: true,
                                typing: false,
                                anchor: Some(sec.center),
                                cursor: None,
                                on_surface: sec.on_surface,
                                base_pts: [None, None],
                                aspect_lock: mods.shift,
                            })
                        );
                    }
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse { cursor: Some(cursor), ..InputResponse::consumed() });
            }

            let d_now = draft();
            if d_now.is_pressed() && (buttons & 1 != 0) {
                if let Some(anchor) = d_now.anchor {
                    if let Some((cur, sn)) = drag_on_plane(state, input.rect, pos, d_now.plane, d_now.z, pane, snap, d_now.on_surface, d_now.focus_element) {
                        let px_moved = d_now.down_pos.is_some_and(|p0| (pos - p0).length() > DRAG_SLOP);
                        let mm_moved = (cur[0] - anchor[0]).hypot(cur[1] - anchor[1]) >= MIN_DRAG_MM;
                        session::with(|s| {
                            s.primitive.current = Some(cur);
                            s.primitive.hover = Some((cur, d_now.z, d_now.plane, s.primitive.on_surface));
                            s.primitive.snapped = sn;
                            s.primitive.centered = mods.alt;
                            s.primitive.aspect_lock = mods.shift;
                            if px_moved && mm_moved {
                                s.primitive.dragged = true;
                            }
                            if s.primitive.dragged {
                                let pts = [anchor, cur];
                                if let Some((at, z, pl, sz)) = footprint_spec(kind, &s.primitive, &pts, d_now.plane, d_now.z, s.primitive.centered, mods.shift) {
                                    s.hint = preview_label(&PreviewSpec {
                                        kind,
                                        stage: PreviewStage::Base,
                                        at,
                                        z,
                                        base_z: z,
                                        signed_height: 0.0,
                                        secondary_moved: false,
                                        plane: pl,
                                        size: sz,
                                        dragging: true,
                                        typing: false,
                                        anchor: Some(anchor),
                                        cursor: Some(cur),
                                        on_surface: s.primitive.on_surface,
                                        base_pts: [None, None],
                                        aspect_lock: mods.shift,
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
                // Stage 1 click-move-click tracking on the locked plane.
                if !d_now.base_points.is_empty() {
                    if let Some((cur, sn)) = drag_on_plane(state, input.rect, pos, d_now.plane, d_now.z, pane, snap, d_now.on_surface, d_now.focus_element) {
                        session::with(|s| {
                            s.primitive.current = Some(cur);
                            s.primitive.hover = Some((cur, d_now.z, d_now.plane, d_now.on_surface));
                            s.primitive.snapped = sn;
                            s.primitive.centered = mods.alt;
                            s.primitive.aspect_lock = mods.shift;
                            let mut pts = s.primitive.base_points.clone();
                            pts.push(cur);
                            if let Some((at, z, pl, sz)) = footprint_spec(kind, &s.primitive, &pts, d_now.plane, d_now.z, s.primitive.centered, mods.shift) {
                                s.hint = preview_label(&PreviewSpec {
                                    kind,
                                    stage: PreviewStage::Base,
                                    at,
                                    z,
                                    base_z: z,
                                    signed_height: 0.0,
                                    secondary_moved: false,
                                    plane: pl,
                                    size: sz,
                                    dragging: true,
                                    typing: false,
                                    anchor: Some(s.primitive.base_points[0]),
                                    cursor: Some(cur),
                                    on_surface: d_now.on_surface,
                                    base_pts: [s.primitive.base_points.first().copied(), s.primitive.base_points.get(1).copied()],
                                    aspect_lock: mods.shift,
                                });
                            } else {
                                s.hint = idle_hint(kind, &s.primitive);
                            }
                        });
                        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                    }
                    return Some(InputResponse { cursor: Some(MouseCursor::Crosshair), redraw: true, ..Default::default() });
                }
                let got = pick_target(state, input.rect, pos, input.hit, pane, snap);
                let target = got.as_ref().map(|t| (t.0, t.1, t.2, t.3));
                let snapped = got.as_ref().and_then(|t| t.4.clone());
                let focus_el = got.as_ref().and_then(|t| t.5);
                let changed = session::with(|s| {
                    let prev = s.primitive.hover;
                    let prev_sn = s.primitive.snapped.clone();
                    s.primitive.aspect_lock = mods.shift;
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
            // Swallow trailing mouse-up right after a click-move-click PointerDown entered Stage 2.
            if let Some(sp) = d_now.secondary.as_ref() {
                let cursor = match sp.mode {
                    SecondaryMode::Height => MouseCursor::NsResize,
                    SecondaryMode::Tube => MouseCursor::EwResize,
                };
                return Some(InputResponse { cursor: Some(cursor), ..InputResponse::consumed() });
            }
            if !d_now.is_pressed() {
                return None;
            }
            let Some(anchor) = d_now.anchor else {
                return Some(InputResponse::consumed());
            };
            let cur = drag_on_plane(state, input.rect, pos, d_now.plane, d_now.z, pane, snap, d_now.on_surface, d_now.focus_element)
                .map(|(p, _)| p)
                .or(d_now.current)
                .unwrap_or(anchor);
            let px_moved = d_now.down_pos.is_some_and(|p0| (pos - p0).length() > DRAG_SLOP);
            let mm_moved = (cur[0] - anchor[0]).hypot(cur[1] - anchor[1]) >= MIN_DRAG_MM;
            let is_drag = d_now.dragged || (px_moved && mm_moved);

            // 3-Point mode (Box or Radial): plain click places P0; drag P0->P1 places [P0, P1] and awaits P2.
            if is_three_point_mode(kind, &d_now) {
                session::with(|s| {
                    s.primitive.anchor = None;
                    s.primitive.down_pos = None;
                    s.primitive.dragged = false;
                    s.primitive.aspect_lock = mods.shift;
                    s.primitive.base_points = if is_drag { vec![anchor, cur] } else { vec![anchor] };
                    s.primitive.current = Some(cur);
                    s.hint = idle_hint(kind, &s.primitive);
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
                return Some(crosshair);
            }

            // All 2-point modes (Corner, Center, 2-Point):
            // - Drag P0->P1 finishes Stage 1 base and enters Stage 2 (Height / Tube)!
            // - Plain click places P0 and awaits 2nd click for Stage 1 base (click-move-click).
            if is_drag {
                let centered = mods.alt || d_now.centered;
                let pts = [anchor, cur];
                if let Some((at, z, pl, sz)) = footprint_spec(kind, &d_now, &pts, d_now.plane, d_now.z, centered, mods.shift) {
                    return Some(enter_secondary_phase(
                        cx, state, input.rect, pane, kind, at, z, sz, pl, d_now.on_surface,
                        cur, pos, vec![anchor], d_now.plane, d_now.z, mods.shift,
                    ));
                }
            }
            session::with(|s| {
                s.primitive.anchor = None;
                s.primitive.down_pos = None;
                s.primitive.dragged = false;
                s.primitive.aspect_lock = mods.shift;
                s.primitive.base_points = vec![anchor];
                s.primitive.current = Some(cur);
                s.hint = idle_hint(kind, &s.primitive);
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            Some(crosshair)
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

    fn oblique_state(kind: PrimitiveKind) -> (Cx, AppState, Rect, PaneId) {
        let (cx, mut state, rect, pane) = test_state(kind);
        state.view.camera_mut(pane).target = vec3(0.120, 0.120, 0.015);
        state.view.camera_mut(pane).eye = vec3(0.120, -0.180, 0.220);
        state.view.camera_mut(pane).up = vec3(0.0, 0.0, 1.0);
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
    fn sequential_box_base_then_height_pull_up_down_shift_cube_and_backspace() {
        session::with(|s| s.primitive.clear());
        let mods = KeyModifiers::default();
        let shift_mods = KeyModifiers { shift: true, ..Default::default() };

        // 1. Oblique 3D view: drag Box base (100,100)->(140,120), enters Stage 2 (no premature commit!),
        //    move cursor up to exact 3D height 35 mm, click commits 40x20x35 Box!
        let (mut cx, mut state, rect, pane) = oblique_state(PrimitiveKind::Box);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let a = proj.project(crate::tools::transform::mm_to_world([100.0, 100.0, 0.0])).unwrap();
        let b = proj.project(crate::tools::transform::mm_to_world([140.0, 120.0, 0.0])).unwrap();
        let h_up = proj.project(crate::tools::transform::mm_to_world([140.0, 120.0, 35.0])).unwrap();
        let (early, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: a, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: b, delta: b - a, mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: b, mods }, None),
        ]);
        assert!(early.is_empty(), "releasing Stage 1 base enters Stage 2 height pull instead of committing immediately: {early:?}");
        assert!(draft().secondary.is_some(), "Stage 2 height phase active");
        let prev = preview_geometry(&state).expect("Stage 2 preview");
        assert_eq!(prev.stage, PreviewStage::Height);

        // Move up to 35 mm and click to commit
        let (parts, tools_set) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerMove { pos: h_up, delta: h_up - b, mods, buttons: 0 }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: h_up, mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, at, z, size: Some(PrimitiveSize::Box { width, depth, height }), plane: None }] => {
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 110.0).abs() <= 1.0, "box center: {at:?}");
                assert!(z.abs() < 1e-6);
                assert!((*width - 40.0).abs() <= 1.5 && (*depth - 20.0).abs() <= 1.5 && (*height - 35.0).abs() <= 1.5, "box size: {width}x{depth}x{height}");
            }
            other => panic!("expected sequential 40x20x35 Box, got {other:?}"),
        }
        assert!(!tools_set.contains(&Tool::Select), "primitive tool stays active for continuous placement");

        // 2. Click-move-click base -> Backspace back to Stage 1 -> re-pick base -> pull DOWN (-15 mm)!
        let (mut cx, mut state, rect, pane) = oblique_state(PrimitiveKind::Box);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let a = proj.project(crate::tools::transform::mm_to_world([100.0, 100.0, 0.0])).unwrap();
        let b1 = proj.project(crate::tools::transform::mm_to_world([120.0, 110.0, 0.0])).unwrap();
        let b2 = proj.project(crate::tools::transform::mm_to_world([130.0, 125.0, 0.0])).unwrap();
        let h_dn = proj.project(crate::tools::transform::mm_to_world([130.0, 125.0, -15.0])).unwrap();
        let (early, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: a, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: a, mods }, None),
            (ViewportInputKind::PointerMove { pos: b1, delta: b1 - a, mods, buttons: 0 }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: b1, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: b1, mods }, None),
        ]);
        assert!(early.is_empty() && draft().secondary.is_some(), "click-move-click enters Stage 2");
        // Backspace returns cleanly to Stage 1 with P0 still anchored!
        let _ = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::KeyDown { key: KeyCode::Backspace, mods, repeat: false }, None),
        ]);
        assert!(draft().secondary.is_none() && draft().base_points.len() == 1, "Backspace restores Stage 1 base_points");
        // Re-pick corner b2, pull downward to -15 mm, and click to commit!
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: b2, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: b2, mods }, None),
            (ViewportInputKind::PointerMove { pos: h_dn, delta: h_dn - b2, mods, buttons: 0 }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: h_dn, mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, z, size: Some(PrimitiveSize::Box { width, depth, height }), .. }] => {
                assert!((*width - 30.0).abs() <= 1.5 && (*depth - 25.0).abs() <= 1.5 && (*height - 15.0).abs() <= 1.5, "downward box {width}x{depth}x{height}");
                assert!((*z + 15.0).abs() <= 1.5, "downward pull shifts base z to -15: z={z}");
            }
            other => panic!("expected downward Box, got {other:?}"),
        }

        // 3. Shift-locked Cube across Stage 1 + Stage 2: (100,100)->(140,120) with Shift => 40x40x40 Cube!
        let (mut cx, mut state, rect, pane) = oblique_state(PrimitiveKind::Box);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let a = proj.project(crate::tools::transform::mm_to_world([100.0, 100.0, 0.0])).unwrap();
        let b = proj.project(crate::tools::transform::mm_to_world([140.0, 120.0, 0.0])).unwrap();
        let h_any = proj.project(crate::tools::transform::mm_to_world([140.0, 120.0, 12.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: a, mods: shift_mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: b, delta: b - a, mods: shift_mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: b, mods: shift_mods }, None),
            (ViewportInputKind::PointerMove { pos: h_any, delta: h_any - b, mods: shift_mods, buttons: 0 }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: h_any, mods: shift_mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, size: Some(PrimitiveSize::Box { width, depth, height }), .. }] => {
                assert!((*width - 40.0).abs() <= 1.5 && (*depth - *width).abs() < 1e-6 && (*height - *width).abs() < 1e-6, "Shift cube: {width}x{depth}x{height}");
            }
            other => panic!("expected Shift-locked Cube, got {other:?}"),
        }
    }

    #[test]
    fn sequential_cylinder_cone_sphere_and_torus_workflows() {
        session::with(|s| s.primitive.clear());
        let mods = KeyModifiers::default();
        let shift_mods = KeyModifiers { shift: true, ..Default::default() };

        // 1. Cylinder: elliptical base (rx=25, ry=15) -> pull height to 42 mm!
        let (mut cx, mut state, rect, pane) = oblique_state(PrimitiveKind::Cylinder);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let c = proj.project(crate::tools::transform::mm_to_world([120.0, 120.0, 0.0])).unwrap();
        let e = proj.project(crate::tools::transform::mm_to_world([145.0, 135.0, 0.0])).unwrap();
        let h_pt = proj.project(crate::tools::transform::mm_to_world([145.0, 135.0, 42.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: c, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: e, delta: e - c, mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: e, mods }, None),
            (ViewportInputKind::PointerMove { pos: h_pt, delta: h_pt - e, mods, buttons: 0 }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: h_pt, mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, size: Some(PrimitiveSize::Radial { radius, radius_y: Some(ry), height: Some(h) }), plane: None, .. }] => {
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 120.0).abs() <= 1.0, "cyl center: {at:?}");
                assert!((*radius - 25.0).abs() <= 1.5 && (*ry - 15.0).abs() <= 1.5 && (*h - 42.0).abs() <= 1.5, "cyl rx={radius} ry={ry} h={h}");
            }
            other => panic!("expected sequential elliptical Cylinder, got {other:?}"),
        }

        // 2. Cone: Shift circular base R=20 -> pull height to 50 mm!
        let (mut cx, mut state, rect, pane) = oblique_state(PrimitiveKind::Cone);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let c = proj.project(crate::tools::transform::mm_to_world([120.0, 120.0, 0.0])).unwrap();
        let e = proj.project(crate::tools::transform::mm_to_world([140.0, 130.0, 0.0])).unwrap();
        let h_pt = proj.project(crate::tools::transform::mm_to_world([140.0, 130.0, 50.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: c, mods: shift_mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: e, delta: e - c, mods: shift_mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: e, mods: shift_mods }, None),
            (ViewportInputKind::PointerMove { pos: h_pt, delta: h_pt - e, mods, buttons: 0 }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: h_pt, mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cone, size: Some(PrimitiveSize::Radial { radius, radius_y: None, height: Some(h) }), .. }] => {
                assert!((*radius - 20.0).abs() <= 1.5 && (*h - 50.0).abs() <= 1.5, "cone r={radius} h={h}");
            }
            other => panic!("expected sequential Cone, got {other:?}"),
        }

        // 3a. Sphere/Ellipsoid: base (rx=30, ry=15) -> pull vertical height to 16 mm!
        let (mut cx, mut state, rect, pane) = oblique_state(PrimitiveKind::Sphere);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let sc = proj.project(crate::tools::transform::mm_to_world([120.0, 120.0, 0.0])).unwrap();
        let se = proj.project(crate::tools::transform::mm_to_world([150.0, 135.0, 0.0])).unwrap();
        let sh = proj.project(crate::tools::transform::mm_to_world([150.0, 135.0, 16.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: sc, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: se, delta: se - sc, mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: se, mods }, None),
            (ViewportInputKind::PointerMove { pos: sh, delta: sh - se, mods, buttons: 0 }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: sh, mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Sphere, size: Some(PrimitiveSize::Radial { radius, radius_y: Some(ry), height: Some(h) }), .. }] => {
                assert!((*radius - 30.0).abs() <= 1.5 && (*ry - 15.0).abs() <= 1.5 && (*h - 16.0).abs() <= 1.5, "3-axis ellipsoid rx={radius} ry={ry} h={h}");
            }
            other => panic!("expected sequential 3-axis Ellipsoid, got {other:?}"),
        }

        // 3b. Sphere + Shift locks exact sphere (height: None, radius_y: None)
        let (mut cx, mut state, rect, pane) = oblique_state(PrimitiveKind::Sphere);
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: sc, mods: shift_mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: se, delta: se - sc, mods: shift_mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: se, mods: shift_mods }, None),
            (ViewportInputKind::PointerMove { pos: sh, delta: sh - se, mods: shift_mods, buttons: 0 }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: sh, mods: shift_mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Sphere, size: Some(PrimitiveSize::Radial { radius, radius_y: None, height: None }), .. }] => {
                assert!((*radius - 30.0).abs() <= 1.5, "exact sphere r={radius}");
            }
            other => panic!("expected Shift-locked exact Sphere, got {other:?}"),
        }

        // 4. Torus: Stage 1 defines major ring (R=20, Shift circle) -> Stage 2 moves 6 mm outward -> Tube=6.0 mm!
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Torus);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let tc = proj.project(crate::tools::transform::mm_to_world([120.0, 120.0, 0.0])).unwrap();
        let tr = proj.project(crate::tools::transform::mm_to_world([140.0, 120.0, 0.0])).unwrap();
        let tt = proj.project(crate::tools::transform::mm_to_world([146.0, 120.0, 0.0])).unwrap();
        let (early, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: tc, mods: shift_mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: tr, delta: tr - tc, mods: shift_mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: tr, mods: shift_mods }, None),
        ]);
        assert!(early.is_empty(), "Torus enters Stage 2 Tube sizing after Stage 1 ring");
        assert_eq!(preview_geometry(&state).expect("torus stage 2").stage, PreviewStage::Tube);
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerMove { pos: tt, delta: tt - tr, mods, buttons: 0 }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: tt, mods, tap_count: 1 }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Torus, at, size: Some(PrimitiveSize::Torus { radius, radius_y: None, tube }), .. }] => {
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 120.0).abs() <= 1.0, "torus center {at:?}");
                assert!((*radius - 20.0).abs() <= 1.5 && (*tube - 6.0).abs() <= 1.0, "torus R={radius} tube={tube}");
            }
            other => panic!("expected sequential Torus, got {other:?}"),
        }
    }

    #[test]
    fn cylinder_places_on_axis_planes_floor_and_vertical_3d_surfaces() {
        session::with(|s| s.primitive.clear());
        let mods = KeyModifiers::default();
        let shift_mods = KeyModifiers { shift: true, ..Default::default() };

        // 1. Front view (+Y): cylinder drags on canonical XZ plane at Y = 160, normal = -Y, then Enter commits Stage 2.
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
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: c, mods: shift_mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: e, delta: e - c, mods: shift_mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: e, mods: shift_mods }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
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

        // 2. Right view (-X): click P0 + Enter places default cylinder on canonical YZ plane at X = 175.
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
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, z, size: None, plane: Some(pl) }] => {
                assert!((pl.normal[0] - 1.0).abs() < 1e-6, "Right normal should be +X: {pl:?}");
                let world_center = pl.to_plate(*at, *z);
                assert!((world_center[0] - 175.0).abs() <= 1e-6 && (world_center[1] - 175.0).abs() <= 1.0 && (world_center[2] - 25.0).abs() <= 1.0, "Right cylinder center: {world_center:?}");
            }
            other => panic!("expected Right YZ Cylinder, got {other:?}"),
        }

        // 3. Freely orbited view: cylinder places flat on the Floor (XY) plane (`plane: None`).
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        {
            let cam = state.view.camera_mut(pane);
            cam.target = vec3(0.175, 0.160, 0.02);
            cam.eye = vec3(0.35, -0.05, 0.25);
            cam.up = vec3(0.0, 0.0, 1.0);
        }
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let p = proj.project(crate::tools::transform::mm_to_world([175.0, 160.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p, mods }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, z, plane: None, .. }] => {
                assert!((at[0] - 175.0).abs() <= 1.0 && (at[1] - 160.0).abs() <= 1.0 && z.abs() < 1e-6, "Freely orbited Cylinder sits on Floor: at={at:?}, z={z}");
            }
            other => panic!("expected Floor Cylinder in freely orbited view, got {other:?}"),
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
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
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
    fn tab_textual_input_scales_mid_drag_stage2_and_hover() {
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
        assert!(!tools_set.contains(&Tool::Select), "primitive tool stays active for continuous placement");

        // 2. Stage 2 Box Tab: finish base 40x20 -> Tab jumps straight to H -> type 18 -> Enter!
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Box);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let a = proj.project(crate::tools::transform::mm_to_world([100.0, 100.0, 0.0])).unwrap();
        let b = proj.project(crate::tools::transform::mm_to_world([140.0, 120.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: a, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: b, delta: b - a, mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: b, mods }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key1, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::Key8, mods, repeat: false }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, size: Some(PrimitiveSize::Box { width, depth, height }), .. }] => {
                assert!((*width - 40.0).abs() <= 1.5 && (*depth - 20.0).abs() <= 1.5 && (*height - 18.0).abs() < 1e-6, "Stage 2 Tab box: {width}x{depth}x{height}");
            }
            other => panic!("expected Stage 2 Tab Box, got {other:?}"),
        }

        // 3. Hover Cylinder on Front XZ plane: Tab -> type R=15, Tab -> H=40, Enter.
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
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, size: Some(PrimitiveSize::Radial { radius, radius_y: None, height: Some(h) }), plane: Some(pl), .. }] => {
                assert!((*radius - 15.0).abs() < 1e-6 && (*h - 40.0).abs() < 1e-6, "exact cylinder R={radius} H={h}");
                assert!((pl.normal[1] + 1.0).abs() < 1e-6, "Front XZ plane preserved: {pl:?}");
            }
            other => panic!("expected exact Front XZ Cylinder, got {other:?}"),
        }

        // 4. Expression scaling live preview + Escape cancels cleanly.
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
        let shift_mods = KeyModifiers { shift: true, ..Default::default() };

        // 1. Box Center mode: drag from center (120, 120) to corner (140, 130) -> Enter commits Stage 2 => 40 x 20 box centered at (120, 120).
        session::with(|s| { s.primitive = PrimitiveDraft { box_mode: PrimBoxMode::Center, ..Default::default() }; });
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Box);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let c = proj.project(crate::tools::transform::mm_to_world([120.0, 120.0, 0.0])).unwrap();
        let corner = proj.project(crate::tools::transform::mm_to_world([140.0, 130.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: c, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerMove { pos: corner, delta: corner - c, mods, buttons: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: corner, mods }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, at, size: Some(PrimitiveSize::Box { width, depth, .. }), plane: None, .. }] => {
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 120.0).abs() <= 1.0, "center box at {at:?}");
                assert!((*width - 40.0).abs() <= 1.5 && (*depth - 20.0).abs() <= 1.5, "center box size {width}x{depth}");
            }
            other => panic!("expected Center Box, got {other:?}"),
        }

        // 2. Box ThreePoint mode: click (100, 100), (140, 100), (140, 120) -> Enter commits Stage 2 => rotated SketchPlane with 40x20 box!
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
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p2, mods }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, size: Some(PrimitiveSize::Box { width, depth, .. }), plane: Some(pl), .. }] => {
                assert!((*width - 40.0).abs() <= 1.5 && (*depth - 20.0).abs() <= 1.5, "3pt box {width}x{depth}");
                assert!((pl.origin[0] - 120.0).abs() <= 1.5 && (pl.origin[1] - 110.0).abs() <= 1.5, "3pt plane origin {:?}", pl.origin);
            }
            other => panic!("expected 3-Point Box, got {other:?}"),
        }

        // 3a. Cylinder TwoPoint default mode: click (100, 110) then (140, 130) -> Enter => elliptical Rx=20, Ry=10.
        session::with(|s| { s.primitive = PrimitiveDraft { radial_mode: PrimRadialMode::TwoPoint, ..Default::default() }; });
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let d0 = proj.project(crate::tools::transform::mm_to_world([100.0, 110.0, 0.0])).unwrap();
        let d1 = proj.project(crate::tools::transform::mm_to_world([140.0, 130.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: d0, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: d0, mods }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: d1, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: d1, mods }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, size: Some(PrimitiveSize::Radial { radius, radius_y: Some(ry), .. }), .. }] => {
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 120.0).abs() <= 1.0, "2pt ell cyl center {at:?}");
                assert!((*radius - 20.0).abs() <= 1.5 && (*ry - 10.0).abs() <= 1.5, "2pt ell cyl Rx={radius} Ry={ry}");
            }
            other => panic!("expected 2-Point Elliptical Cylinder, got {other:?}"),
        }

        // 3b. Cylinder TwoPoint + Shift: click (100, 120) then Shift-click (140, 120) -> Enter => circular R=20.
        session::with(|s| { s.primitive = PrimitiveDraft { radial_mode: PrimRadialMode::TwoPoint, ..Default::default() }; });
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let d0 = proj.project(crate::tools::transform::mm_to_world([100.0, 120.0, 0.0])).unwrap();
        let d1 = proj.project(crate::tools::transform::mm_to_world([140.0, 120.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: d0, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: d0, mods }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: d1, mods: shift_mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: d1, mods: shift_mods }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods: shift_mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, size: Some(PrimitiveSize::Radial { radius, radius_y: None, .. }), .. }] => {
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 120.0).abs() <= 1.0, "2pt cyl center {at:?}");
                assert!((*radius - 20.0).abs() <= 1.5, "2pt cyl R={radius}");
            }
            other => panic!("expected 2-Point Shift-locked Cylinder, got {other:?}"),
        }

        // 3c. Box ThreePoint + Shift: rotated exact cube!
        session::with(|s| { s.primitive = PrimitiveDraft { box_mode: PrimBoxMode::ThreePoint, ..Default::default() }; });
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Box);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let p0 = proj.project(crate::tools::transform::mm_to_world([100.0, 100.0, 0.0])).unwrap();
        let p1 = proj.project(crate::tools::transform::mm_to_world([140.0, 100.0, 0.0])).unwrap();
        let p2 = proj.project(crate::tools::transform::mm_to_world([140.0, 115.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p0, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p0, mods }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p1, mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p1, mods }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p2, mods: shift_mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p2, mods: shift_mods }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods: shift_mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Box, size: Some(PrimitiveSize::Box { width, depth, height }), plane: Some(_), .. }] => {
                assert!((*width - 40.0).abs() <= 1.5 && (*depth - *width).abs() < 1e-6 && (*height - *width).abs() < 1e-6, "3pt cube {width}x{depth}x{height}");
            }
            other => panic!("expected 3-Point Shift-locked Cube, got {other:?}"),
        }

        // 4. Cylinder ThreePoint mode: 3 points on circle centered at (120, 120) with R=15 -> Enter commits Stage 2.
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
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: c2, mods }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, size: Some(PrimitiveSize::Radial { radius, .. }), .. }] => {
                assert!((at[0] - 120.0).abs() <= 1.5 && (at[1] - 120.0).abs() <= 1.5, "3pt cyl center {at:?}");
                assert!((*radius - 15.0).abs() <= 1.5, "3pt cyl R={radius}");
            }
            other => panic!("expected 3-Point Cylinder, got {other:?}"),
        }

        // 4b. Cylinder TwoPoint + Alt: holding Alt switches 2-Point to Center mode (anchor is center!).
        let alt_mods = KeyModifiers { alt: true, ..Default::default() };
        session::with(|s| { s.primitive = PrimitiveDraft { radial_mode: PrimRadialMode::TwoPoint, ..Default::default() }; });
        let (mut cx, mut state, rect, pane) = test_state(PrimitiveKind::Cylinder);
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let ca = proj.project(crate::tools::transform::mm_to_world([120.0, 120.0, 0.0])).unwrap();
        let cb = proj.project(crate::tools::transform::mm_to_world([140.0, 130.0, 0.0])).unwrap();
        let (parts, _) = run_inputs(&mut cx, &mut state, rect, pane, &[
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: ca, mods: alt_mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: ca, mods: alt_mods }, None),
            (ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: cb, mods: alt_mods, tap_count: 1 }, None),
            (ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: cb, mods: alt_mods }, None),
            (ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods: alt_mods, repeat: false }, None),
        ]);
        match parts.as_slice() {
            [PartAction::AddPrimitive { kind: PrimitiveKind::Cylinder, at, size: Some(PrimitiveSize::Radial { radius, radius_y: Some(ry), .. }), .. }] => {
                assert!((at[0] - 120.0).abs() <= 1.0 && (at[1] - 120.0).abs() <= 1.0, "Alt 2-Point cyl must center on anchor {at:?}");
                assert!((*radius - 20.0).abs() <= 1.5 && (*ry - 10.0).abs() <= 1.5, "Alt 2-Point cyl Rx={radius} Ry={ry}");
            }
            other => panic!("expected Alt Center Cylinder, got {other:?}"),
        }

        // Reset modes back to defaults for subsequent tests.
        session::with(|s| { s.primitive = PrimitiveDraft::default(); });
    }

    #[test]
    fn repeated_primitive_shortcut_cycles_creation_modes() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        session::with(|s| { s.primitive = PrimitiveDraft::default(); });

        // First activation from Select sets Tool::Primitive(Box) without advancing mode.
        let acts = cx.capture_actions(|cx| activate_or_cycle(cx, Tool::Select, PrimitiveKind::Box, false));
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Primitive(PrimitiveKind::Box))))));
        assert_eq!(draft().box_mode, PrimBoxMode::Corner);

        // Repeated fresh presses cycle Corner -> Center -> 3-Point -> Corner; key repeats are ignored.
        activate_or_cycle(&mut cx, Tool::Primitive(PrimitiveKind::Box), PrimitiveKind::Box, true);
        assert_eq!(draft().box_mode, PrimBoxMode::Corner);
        activate_or_cycle(&mut cx, Tool::Primitive(PrimitiveKind::Box), PrimitiveKind::Box, false);
        assert_eq!(draft().box_mode, PrimBoxMode::Center);
        activate_or_cycle(&mut cx, Tool::Primitive(PrimitiveKind::Box), PrimitiveKind::Box, false);
        assert_eq!(draft().box_mode, PrimBoxMode::ThreePoint);
        activate_or_cycle(&mut cx, Tool::Primitive(PrimitiveKind::Box), PrimitiveKind::Box, false);
        assert_eq!(draft().box_mode, PrimBoxMode::Corner);

        // Radial primitives (Cylinder, Sphere, Cone, Torus) cycle Center -> 2-Point -> 3-Point -> Center.
        activate_or_cycle(&mut cx, Tool::Primitive(PrimitiveKind::Cylinder), PrimitiveKind::Cylinder, false);
        assert_eq!(draft().radial_mode, PrimRadialMode::TwoPoint);
        activate_or_cycle(&mut cx, Tool::Primitive(PrimitiveKind::Sphere), PrimitiveKind::Sphere, false);
        assert_eq!(draft().radial_mode, PrimRadialMode::ThreePoint);
        activate_or_cycle(&mut cx, Tool::Primitive(PrimitiveKind::Torus), PrimitiveKind::Torus, false);
        assert_eq!(draft().radial_mode, PrimRadialMode::Center);

        session::with(|s| { s.primitive = PrimitiveDraft::default(); });
    }
}
