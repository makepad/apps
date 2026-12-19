//! Splines (`fab_model::sketch`'s): drawing them, selecting them and their control points,
//! moving, turning and scaling them.
//!
//! Splines are not parts: the plate view draws them over the model (`overlay::draw_sketch`), and
//! this module picks them, by their line on screen.
//!
//! Drawing (the sketch tool, Design's rail): clicks on a level plane over the bed place points. A
//! click on the first point closes the spline; a middle click, a double click or Enter ends it
//! open. Either way it is written into the plate ([`PartAction::SketchAdd`]) and the plane rises
//! by the step for the next one. Backspace takes the last point back, Escape the spline being
//! drawn (with none, the tool goes).
//!
//! Selecting (the sketch tool between splines, and the Select tool): a click on a spline's line
//! selects it, Shift adds it or takes it off; a click on nothing lets them go. A selected spline
//! shows its control points and the transform widget (of the picked points when some are,
//! else of the splines): arrows along X, Y and Z move them (points keep their plane: no Z), the
//! ring turns them about the upright, the square on the ring scales them, the middle moves them
//! over their plane. A click on a control point picks it (Shift adds or takes it off) and
//! a drag moves the picked ones. With splines selected (or points picked), G, R and S move, turn
//! and scale them after the pointer, X, Y or Z keeping the change to that axis; a click or Enter
//! applies it, Escape or a right click puts it back. Delete takes the selected splines out. Each
//! applied change is one undo step ([`PartAction::SketchSet`]).
//!
//! Costs: a press or a move is O(points of the plate's splines x curve steps); nothing is kept
//! but the draft.

use crate::api::*;
use crate::tools::dim_input::{DimField, DimInput};
use crate::tools::session;
pub use crate::tools::sketch_geom::{
    arc_from_3_points, arc_from_center, arc_from_tangent, circle_from_2_points, circle_from_3_points,
    circle_shape_from_points_ex, circle_tangent_2_point, circle_tangent_3, norm_deg_pos, norm_deg_signed,
    poly_shape_from_points, poly_shape_from_points_ex, rect_shape_from_points_ex, tangent_point_on, ArcMode, CircleMode, PolyMode,
    RectMode, TangentGeom, TangentRef,
};
use crate::tools::sketch_regions::{
    self, Arrangement, ChainSegment, ComposedRegion, FillRegion, RegionId, SegId, SegmentCompose,
};
use makepad_widgets_core::*;
use std::sync::Arc;

/// How far over the plane each finished spline moves it (mm).
pub const STEP: f64 = 10.0;
/// How near a point or a line (points on screen) a click takes it.
const REACH: f64 = 8.0;
/// Two points nearer than this (mm) are one: a double click places no second point.
const SAME_POINT: f64 = 0.3;
/// The widget's arms and ring on screen (points).
pub const ARM: f64 = 72.0;
pub const RING: f64 = 52.0;
/// Drag distance (points) on the sketch gizmo center hub before starting a free move
/// instead of opening the shared radial gizmo pie menu.
const SKETCH_CENTER_DRAG_THRESHOLD: f64 = 5.0;
/// Single-vertex softness handle radial mapping (screen points: 0.0 pointy -> 1.0 smooth -> 2.5 soft).
pub const VERTEX_SCALE_MIN_PX: f64 = 22.0;
pub const VERTEX_SCALE_PER_UNIT_PX: f64 = 30.0;
pub const VERTEX_SCALE_MAX: f64 = 2.5;
const VERTEX_SCALE_ANGLE: f64 = 5.0 * std::f64::consts::FRAC_PI_4;
/// Curve steps a span, drawn and picked.
const PER: usize = 12;

/// A spline by its sketch and name.
pub type Key = (String, String);

/// A change under way: a drag (the pointer held: it applies when let go), or G (grab), R (turn),
/// S (scale) after the pointer (it applies on a click or Enter).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EditKind {
    Grab,
    /// Planar 3D move constrained to the plane perpendicular to the given axis (`Axis::X` = YZ/VN,
    /// `Axis::Y` = XZ/UN, `Axis::Z` = XY/UV).
    GrabPlane(Axis),
    Turn,
    /// 3D tilt of whole sketch spline(s) / text about the sketch plane's local U (`0`) or V (`1`) axis.
    Tilt(u8),
    Scale,
    /// Direct drag on a single vertex's Bezier tangent handle (`out == true` for outgoing,
    /// `out == false` for incoming): rotates tangent direction and scales softness together.
    Tangent { out: bool },
}

/// Live 3D axis guide + numeric HUD readout during sketch gizmo drags and modal `G`/`R`/`S` transforms.
#[derive(Clone, Debug)]
pub struct TransformHud {
    pub axis_guide: Option<(DVec2, DVec2, usize)>,
    pub label: String,
    pub anchor: DVec2,
    pub color_idx: Option<usize>,
}

/// 3D tilt tracking state for [`EditKind::Tilt`] drags on 2D sketches and text.
#[derive(Clone, Copy, Debug)]
pub struct TiltState {
    pub origin: [f64; 3],
    pub frame: [[f64; 3]; 3],
    pub prev: Option<f64>,
    pub deg: f64,
}

impl Default for TiltState {
    fn default() -> Self {
        Self {
            origin: [0.0; 3],
            frame: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            prev: None,
            deg: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Clone, Debug)]
pub struct Change {
    pub kind: EditKind,
    /// The picked points (else the selected splines).
    pub points: bool,
    /// Held: a drag, applied when the pointer lets go.
    pub held: bool,
    pub axis: Option<Axis>,
    /// The pointer seen since it began (G, R and S start at the next move).
    pub started: bool,
    pub from: DVec2,
    pub to: DVec2,
    /// What it turns and scales about, on screen.
    pub pivot: DVec2,
    /// The pointer's start and now on the plane of what changes (plate mm).
    pub from_plane: [f64; 2],
    pub to_plane: [f64; 2],
    /// Screen points per mm along X, Y and Z at the pivot.
    pub per_mm: [DVec2; 3],
    /// The splines it changes as they were when it began: a live preview rebuilds the plate's
    /// with the change in them, so the change reads from these (else it would compound).
    pub base: Vec<SketchSpline>,
    /// Whether Shift was held on the latest move (snaps vertex rotate to 15°, tilt to 5°, and softness to 25%).
    pub shift: bool,
    /// 3D tilt pivot, plane frame, previous ray-ring angle, and accumulated tilt degrees.
    pub tilt: TiltState,
}

/// Workplane mode while sketching in 3D space.
///
/// Resolved 3D workplane for sketching, snapping, and drawing the viewport workplane grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedWorkplane {
    /// Non-horizontal 3D workplane (`None` = horizontal XY floor plane at `z`).
    pub plane: Option<SketchPlane>,
    /// Local offset along `plane.normal` (or world Z when `plane` is `None`), in mm.
    pub z: f64,
    /// True when snapped onto an existing 3D part face (uses compact surface reticle).
    pub on_surface: bool,
    /// Short human-readable label (`"Floor"`, `"Front"`, `"Back"`, `"Left"`, `"Right"`, `"Side"`, `"Screen"`, `"On surface"`).
    pub label: &'static str,
}

/// The tool's draft: the spline being drawn (its points, its plane's height, the pointer on the
/// plane, how its points join), the sketch new splines go to, the selected splines, the picked
/// points (of one spline) and a change under way.
#[derive(Clone, Debug)]
pub struct SketchDraft {
    pub points: Vec<[f64; 2]>,
    pub z: f64,
    pub hover: Option<[f64; 2]>,
    pub smooth: bool,
    /// The shape a drag draws (else clicks draw a spline point by point), the corners a polygon
    /// or a star gets, and where the drag drawing one began (on the plane).
    pub shape: Option<ShapeKind>,
    pub sides: u32,
    /// Number of full turns for newly drawn Spirals (0.25..=20.0).
    pub spiral_turns: f64,
    /// Winding direction for newly drawn Spirals (`false` = CCW, `true` = CW).
    pub spiral_cw: bool,
    /// Default signed 3D height (mm along sketch plane normal) for newly drawn Spirals (`0.0` = flat).
    pub spiral_height: f64,
    /// Active Stage 2 of sequential Spiral creation: pulling 3D rise along the sketch plane normal.
    pub spiral_stage2: Option<SpiralHeightStage>,
    /// Active creation method for Circles (`Center`, `2-Point`, `3-Point`, `Tangent`).
    pub circle_mode: CircleMode,
    /// Active creation method for Arcs (`3-Point`, `Center`, `Tangent`).
    pub arc_mode: ArcMode,
    /// Active creation method for Rectangles (`Corner`, `Center`, `3-Point`).
    pub rect_mode: RectMode,
    /// Active creation method for Polygons and Triangles (`Inscribed`, `Circumscribed`, `Edge`).
    pub poly_mode: PolyMode,
    /// Committed intermediate points during multi-step shape creation (2-point, 3-point, center arc, etc.).
    pub shape_points: Vec<[f64; 2]>,
    /// Committed tangent references during Tangent Circle (0..=2) or Tangent Arc (0..=1).
    pub tangent_refs: Vec<TangentRef>,
    /// Hovered tangent entity under the pointer while in Tangent Circle or Tangent Arc mode.
    pub hover_tangent: Option<TangentRef>,
    /// Plane and height `(plane, z)` of `hover_tangent` (may differ from active workplane before first pick).
    pub hover_tangent_plane: Option<(Option<SketchPlane>, f64)>,
    /// Cumulative signed sweep angle (degrees) while sweeping a Center-Start-End Arc.
    pub arc_sweep_hint: Option<f64>,
    /// True when the Sketch Text creation option is active (click or drag to place vector text).
    pub text_mode: bool,
    /// Current text string for newly placed Sketch Text.
    pub text_value: String,
    /// Current capital height (mm) for newly placed Sketch Text.
    pub text_size: f64,
    /// Monospace toggle for newly placed Sketch Text (`false` = Sans, `true` = Mono).
    pub text_mono: bool,
    /// Active font family name for newly placed Sketch Text.
    pub text_font: String,
    /// Active font cut / style name for newly placed Sketch Text.
    pub text_style: String,
    /// Active CSS font weight (100..=900) for newly placed Sketch Text.
    pub text_weight: u16,
    /// Active italic flag for newly placed Sketch Text.
    pub text_italic: bool,
    /// Extra tracking (mm) for newly placed Sketch Text.
    pub text_spacing: f64,
    /// Line height multiplier for newly placed Sketch Text.
    pub text_line_height: f64,
    /// Horizontal alignment (`0` Left, `1` Center, `2` Right) for newly placed Sketch Text.
    pub text_align: u8,
    /// Optical pair kerning toggle for newly placed Sketch Text.
    pub text_kerning: bool,
    /// All-caps toggle for newly placed Sketch Text.
    pub text_uppercase: bool,
    pub anchor: Option<[f64; 2]>,
    pub sketch: Option<String>,
    pub selected: Vec<Key>,
    pub picked: Option<Key>,
    pub picked_points: Vec<usize>,
    pub change: Option<Change>,
    /// A shape's handle held: the spline, which handle, the shape as it was, and live drag state.
    pub grip: Option<ActiveGrip>,
    /// An extrusion's height arrow held: its sketch and solid, how it was made, where the
    /// pointer pressed, screen points per mm up, and the height now.
    pub lift: Option<Lift>,
    /// The selected splines whose fill is selected (the rest: their outline).
    pub fills: Vec<Key>,
    /// Selected elementary fill regions of overlapping shapes (additive toggle).
    pub selected_regions: Vec<RegionId>,
    /// Selected individual line/arc segments of overlapping shapes (additive toggle).
    pub selected_segments: Vec<SegId>,
    /// Currently selected extruded top end shape `(instance, solid_name)` — lets the user click
    /// the blue extruded end loop directly to focus it, adjust taper/rotation, or convert it to
    /// an editable vector spline.
    pub selected_end: Option<(String, String)>,
    /// Hovered elementary fill region of overlapping shapes.
    pub hover_region: Option<RegionId>,
    /// Hovered individual line/arc segment of overlapping shapes.
    pub hover_segment: Option<SegId>,
    /// Snapping on (toggled by the top tab toolbar's Snap button), whether Shift is currently
    /// held down (temporarily disabling snapping), what the pointer snapped to last (drawn), and
    /// an optional snapped delta `[dx, dy, dz]` for an active `EditKind::Grab`.
    pub snap: bool,
    pub shift_held: bool,
    pub alt_held: bool,
    pub ctrl_held: bool,
    /// Contextual toolbar toggle: clicking any spline segment inserts a new control vertex
    /// without needing to hold Ctrl.
    pub insert_vertex_mode: bool,
    /// Live Ctrl-hover or insert-vertex-mode preview for inserting a vertex on a spline segment.
    pub hover_insert: Option<InsertPreview>,
    pub snapped: Option<Snapped>,
    pub grab_by: Option<[f64; 3]>,
    /// The on-canvas handle under the pointer while idle (for hover highlight, cursor & tooltip).
    pub hover_widget: Option<HoverWidget>,
    /// True while hovering the start point while drawing a 3+ point polyline/spline (or dragging
    /// an open polyline/spline endpoint onto its opposite endpoint), signalling click/release to close.
    pub hover_close: bool,
    /// Surface workplane hovered on a 3D plate part while in Sketch mode (idle).
    pub hover_surface: Option<(SketchPlane, ElementId)>,
    /// Locked 3D workplane for the spline or shape currently being drawn (`None` = horizontal).
    pub draw_plane: Option<SketchPlane>,
    /// Locked Z offset for the spline or shape currently being drawn (`None` = use `self.z`).
    pub draw_z: Option<f64>,
    /// True when the locked draw plane came from a 3D part face hit (vs a 3D space workplane).
    pub draw_on_surface: bool,
    /// Target 3D plate object (`inst/obj`) that the current surface sketch is being drawn onto.
    pub draw_surface_target: Option<String>,
    /// Remembered surface host 3D object for splines drawn onto a 3D part face (enables default
    /// Union on upward extrusion and default Subtract on downward extrusion).
    pub surface_hosts: std::collections::HashMap<Key, String>,
    /// Short label for the locked draw plane (`"Floor"`, `"Front"`, `"Side"`, `"View"`, `"On surface"`).
    pub draw_label: &'static str,
    /// Pending secondary-button press location while drawing under a nav scheme that orbits on RMB drag.
    pub secondary_down: Option<DVec2>,
    /// Interactive mode: clicking any 3D object projects the selected spline(s) onto its surface.
    pub project_pick: bool,
    /// Target 3D object hovered while `project_pick` is active: `(object_id, element, hit_mm, normal)`.
    pub project_hover: Option<(String, ElementId, [f64; 3], [f64; 3])>,
    /// Whether extruding a projected spline follows the curved surface (`true` = Conformal) or
    /// caps flat perpendicular to the projection axis (`false` = Flat cap).
    pub project_conformal: bool,
    /// Interactive mode: clicking any 3D object slices it with the selected spline(s)/shape(s).
    pub slice_pick: bool,
    /// Target 3D object hovered while `slice_pick` is active: `(object_id, element, hit_mm)`.
    pub slice_hover: Option<(String, ElementId, [f64; 3])>,
    /// Interactive mode: clicking any other spline/shape sweeps the stored profile along it as rail.
    pub sweep_pick: Option<Key>,
    /// Candidate rail spline/shape hovered while `sweep_pick` is active.
    pub sweep_hover: Option<Key>,
    /// Active inline textual dimension input (`Tab` during shape, text, or spline creation).
    pub dim_entry: Option<SketchDimEntry>,
    /// Active interactive Offset Curve operation (live drag gizmo + numeric distance).
    pub offset_op: Option<super::curve_ops::OffsetOp>,
    /// Active interactive Bridge Splines operation (live smoothness gizmo + endpoint swap).
    pub bridge_op: Option<super::curve_ops::BridgeOp>,
    /// Active interactive Edge Loop Cut mode (`Ctrl+R`): ghosts evenly spaced box-modeling cuts.
    pub edge_loop_op: Option<super::edge_loop::EdgeLoopOp>,
    /// Active interactive Face Inset mode (`I` on selected face): previews inset curve(s) on surface.
    pub face_inset_op: Option<super::face_inset::FaceInsetOp>,
    /// True after a modal sketch op (e.g. Face Inset) commits or cancels on `PointerDown` until
    /// the matching `PointerUp` / `HoverOut` arrives, preventing `FabShapeHandles` from treating
    /// the same press as a spurious 3D sub-element pick.
    pub modal_click_swallow: bool,
    /// Newly committed inset splines cached briefly until the async model rebuild adds them to
    /// `state.plate.sketches`, so immediate follow-up insets (`I`) and overlays never race.
    pub pending_inset_splines: Vec<SketchSpline>,
    /// True right after committing a closed Face/Curve Inset so the extrusion gizmo arrow shows
    /// immediately on the newly focused inset surface for rapid `inset -> extrude -> inset` loops.
    pub inset_extrude_focus: bool,
    /// Pending press on the sketch/vertex gizmo center hub (click -> pie menu, drag -> free move).
    pub center_press: Option<SketchCenterPress>,
    /// Active inline text-editing mode entered by double-clicking 2D or 3D text in the viewport.
    pub text_edit: Option<ActiveTextEdit>,
}

/// Active inline text-editing session entered by placing text or double-clicking 2D/3D text.
#[derive(Clone, Debug)]
pub struct ActiveTextEdit {
    pub key: Key,
    pub base: SketchSpline,
    pub current: SketchText,
    pub pane: PaneId,
    pub cursor: usize,
    pub anchor: usize,
    pub desired_x: Option<f64>,
    pub dragging: bool,
    pub is_new: bool,
    pub from_3d: bool,
    pub blink_epoch: f64,
    pub undo_stack: Vec<(String, usize, usize)>,
}

/// Pending left-press on the sketch or vertex gizmo center hub: drags past
/// `SKETCH_CENTER_DRAG_THRESHOLD` when Move is active start a free move, while a short click
/// opens the shared radial gizmo pie menu (with the center AI button) at the hub.
#[derive(Clone, Debug)]
pub struct SketchCenterPress {
    pub start: DVec2,
    pub pivot: DVec2,
    pub points: bool,
    pub can_move_free: bool,
    pub has_extrude: bool,
    pub plane: [f64; 2],
    pub per: [DVec2; 3],
    pub base: Vec<SketchSpline>,
    pub shift: bool,
}

/// Geometric anchor & orientation locked when pressing `Tab` during sketch creation so typed
/// values scale the live preview smoothly in place.
#[derive(Clone, Debug, PartialEq)]
pub enum SketchDimMode {
    Rect { anchor: [f64; 2], centered: bool, dir: [f64; 2], turn: f64 },
    Circle { anchor: [f64; 2], two_point: bool, dir: [f64; 2], elliptical: bool },
    Arc { center: [f64; 2], start_deg: f64, ccw: bool },
    Polygon { anchor: [f64; 2], edge_mode: bool, dir: [f64; 2], turn: f64 },
    Star { center: [f64; 2], turn: f64 },
    Spiral { center: [f64; 2], turn: f64, cw: bool },
    Text { center: [f64; 2] },
    SplineSegment { from: [f64; 2] },
    /// Exact Height & signed Thickness (`+` outward, `-` inward, `0` flat sheet) entry for a selected Sheet or Wall.
    WallParams { instance: String, solid: String, make: SketchMake },
}

/// Active textual dimension state for `Tool::Sketch`.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchDimEntry {
    pub mode: SketchDimMode,
    pub input: DimInput,
}

/// Stage 2 of sequential Spiral creation: pulling 3D rise along the sketch plane normal
/// after defining center -> outer end on the workplane.
#[derive(Clone, Debug, PartialEq)]
pub struct SpiralHeightStage {
    pub base: SketchShape,
    pub plane: Option<SketchPlane>,
    pub z: f64,
    pub anchor_3d: [f64; 3],
    pub start_screen: DVec2,
    pub px_per_mm: f64,
    pub moved: bool,
    pub height: f64,
}

/// Active parametric shape grip drag (2D in-plane handle or 3D spiral height handle).
#[derive(Clone, Debug)]
pub struct ActiveGrip {
    pub key: Key,
    pub grip: Grip,
    pub base: SketchShape,
    pub to: [f64; 2],
    pub height: f64,
    pub axis_origin_3d: [f64; 3],
    pub start_screen: DVec2,
    pub px_per_mm: f64,
    pub start_h_offset: f64,
    /// True while Shift is held (deactivates magnetic snap to balanced square/circle states).
    pub shift: bool,
}

/// A 2D spline draped onto an irregular 3D object's surface via BVH raycasting (plate mm).
#[derive(Clone, Debug)]
pub struct ProjectedCurve {
    /// Contiguous draped 3D segments on the target surface (splits cleanly across holes/silhouettes).
    pub segments: Vec<Vec<[f64; 3]>>,
    /// Outward unit surface normals for each point in `segments`.
    pub normals: Vec<Vec<[f64; 3]>>,
    /// Projected surface point near the spline's centre (anchor for the outward Extrude arrow).
    pub center: [f64; 3],
    /// Outward unit surface normal at `center` (facing opposite `dir`).
    pub center_normal: [f64; 3],
    /// Unit plate-space ray direction from sketch toward target.
    pub dir: [f64; 3],
    /// Fraction of perimeter samples that struck the target object (`0.0..=1.0`).
    pub hit_ratio: f64,
}

/// Active composed selection from overlapping fill regions or line segments.
#[derive(Clone, Debug)]
pub enum ComposedSelection {
    None,
    Regions { regions: Vec<ComposedRegion>, count: usize },
    SegmentsOpen { z: f64, open_ends: Vec<[f64; 2]>, count: usize },
    SegmentsClosed { regions: Vec<ComposedRegion>, count: usize },
}

impl ComposedSelection {
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    pub fn composed_regions(&self) -> &[ComposedRegion] {
        match self {
            Self::Regions { regions, .. } | Self::SegmentsClosed { regions, .. } => regions,
            _ => &[],
        }
    }
}

/// Which on-canvas widget (model handle or 2D shape handle) the pointer is currently hovering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HoverWidget {
    Bevel { is_top: bool, value: f64, chamfer: bool, at: DVec2 },
    Taper { taper: [f64; 2], at: DVec2 },
    Twist { twist: f64, at: DVec2 },
    LatheWall { wall: f64, at: DVec2 },
    SheetThickness { thickness: f64, outward: bool, is_sheet: bool, at: DVec2 },
    SheetFill { at: DVec2 },
    Height { height: f64, fresh: bool, at: DVec2 },
    EndShape { at: DVec2, can_to_spline: bool, selected: bool },
    ShapeGrip { grip: Grip, at: DVec2 },
    Vertex { index: usize, at: DVec2 },
    Widget { kind: EditKind, axis: Option<Axis>, at: DVec2, vertex: Option<[f64; 2]> },
}

/// Screen-space geometry of one extrusion bevel/chamfer handle.
#[derive(Clone, Copy, Debug)]
pub struct BevelKnob {
    /// Handle centre, stood off outward from the model edge so it never overlaps base sketch dots.
    pub at: DVec2,
    /// Anchor point on the model's vertical side wall.
    pub rim: DVec2,
    /// Outward screen unit vector from the solid's centre at this height.
    pub out: DVec2,
    /// Upward (+Z) screen unit vector at this handle.
    pub up: DVec2,
    pub is_top: bool,
    pub xy: [f64; 2],
    pub plane: Option<SketchPlane>,
    pub value: f64,
    pub chamfer: bool,
}

/// Screen-space geometry of an extrusion/wall taper handle.
#[derive(Clone, Copy, Debug)]
pub struct TaperKnob {
    pub at: DVec2,
    /// Outward radial screen unit vector along the top rim axis.
    pub dir: DVec2,
    pub center: [f64; 2],
    pub plane: Option<SketchPlane>,
    pub reach: f64,
    pub top: f64,
    pub taper: [f64; 2],
    pub twist: f64,
}

/// Screen-space geometry of an open Lathe's wall-thickness drag handle anchored right beside
/// the midpoint of its defining spline, along with its live offset-wall preview curve.
#[derive(Clone, Debug)]
pub struct LatheWallKnob {
    /// Draggable handle position on screen.
    pub at: DVec2,
    /// Anchor point on the spline midpoint on screen.
    pub rim: DVec2,
    /// Outward (away from Z axis) screen unit vector at `rim`.
    pub dir: DVec2,
    /// Anchor point in the spline's 2D plane coordinates (mm).
    pub anchor: [f64; 2],
    /// Outward (away from Z axis) unit normal in the spline's 2D plane coordinates.
    pub normal_2d: [f64; 2],
    /// Maximum inward thickness (mm) before reaching the Z axis; dragging further snaps to Solid.
    pub max_inward: f64,
    pub plane: Option<SketchPlane>,
    pub z: f64,
    /// Current signed wall thickness (mm): `> 0` outward, `< 0` inward, `0.0` closed solid.
    pub wall: f64,
    /// Live screen-space preview polyline of the offset wall curve (empty when `wall == 0.0`).
    pub preview_curve: Vec<DVec2>,
    /// Optional top/bottom rim cap segments `(spline_end, wall_end)` on screen.
    pub preview_caps: Vec<(DVec2, DVec2)>,
}

/// Screen-space geometry of a flat sheet / wall's perpendicular thickness drag handle: dragging
/// a flat sheet (`sheet: true`) perpendicularly extrudes it into a printable solid (`sheet: false`).
#[derive(Clone, Debug)]
pub struct SheetThicknessKnob {
    /// Draggable handle position on screen.
    pub at: DVec2,
    /// Anchor point at the midpoint of the sheet/wall face on screen.
    pub rim: DVec2,
    /// Outward perpendicular screen unit vector at `rim`.
    pub dir: DVec2,
    /// Anchor point in the spline's 2D plane coordinates (mm).
    pub anchor: [f64; 2],
    /// Outward perpendicular unit normal in the spline's 2D plane coordinates.
    pub normal_2d: [f64; 2],
    /// Anchor point in 3D plate coordinates (mm).
    pub anchor_3d: [f64; 3],
    /// Outward perpendicular unit normal in 3D plate coordinates.
    pub normal_3d: [f64; 3],
    pub plane: Option<SketchPlane>,
    pub z_mid: f64,
    pub thickness: f64,
    pub outward: bool,
    pub is_sheet: bool,
    /// Live screen-space preview polyline of the offset face at `z_mid`.
    pub preview_curve: Vec<DVec2>,
    /// Live screen-space preview polyline of the offset wall bottom rim (`s.z`).
    pub preview_bottom: Vec<DVec2>,
    /// Live screen-space preview polyline of the offset wall top rim (`s.z + height`).
    pub preview_top: Vec<DVec2>,
    /// End-cap segments connecting the original curve and offset preview on screen.
    pub preview_caps: Vec<(DVec2, DVec2)>,
    /// Vertical edge struts connecting bottom and top offset curves on screen.
    pub preview_struts: Vec<(DVec2, DVec2)>,
}

/// Clickable on-canvas cap handle shown on the open top of a closed flat Sheet
/// (`Make::Wall { sheet: true }` or `Make::Loft { wall: Some(LoftWall { sheet: true, .. }) }` on a
/// closed spline) to cap and fill it into a solid extrusion or solid loft.
#[derive(Clone, Debug)]
pub struct SheetFillKnob {
    pub at: DVec2,
    pub top_loop: Vec<DVec2>,
    pub instance: String,
    pub solid: String,
    pub filled_make: SketchMake,
}

/// Screen-space geometry of the top end-shape rotation (twist) ring and handle knob.
#[derive(Clone, Debug)]
pub struct TwistKnob {
    pub at: DVec2,
    pub center_screen: DVec2,
    pub ring: Vec<DVec2>,
    pub center: [f64; 2],
    pub plane: Option<SketchPlane>,
    pub top: f64,
    pub twist: f64,
}

/// Screen-space outline of the extruded shape at the top end (`z + height`) with live taper & twist.
#[derive(Clone, Debug)]
pub struct EndShapeOverlay {
    pub instance: String,
    pub solid: String,
    pub can_to_spline: bool,
    pub selected: bool,
    pub loops: Vec<Vec<DVec2>>,
    pub guides: Vec<(DVec2, DVec2)>,
    pub center: [f64; 2],
    pub top_z: f64,
    pub taper: [f64; 2],
    pub twist: f64,
}

/// Screen standoff (points) separating bevel handles from the 2D base sketch contour.
const BEVEL_STANDOFF: f64 = 15.0;
const BEVEL_REACH: f64 = REACH + 3.0;
const TAPER_REACH: f64 = REACH + 4.0;
/// Screen hit radius (points) around the blue extruded top end-shape outline for hovering & clicking.
const END_SHAPE_REACH: f64 = REACH + 3.0;
/// Generous screen hit radius (points) around the start vertex to highlight and close a polyline or spline.
const CLOSE_REACH: f64 = REACH + 4.0;

/// Preview for Ctrl+clicking a spline segment to insert a new control vertex on the curve.
#[derive(Clone, Debug, PartialEq)]
pub struct InsertPreview {
    pub key: Key,
    pub seg_idx: usize,
    pub point_2d: [f64; 2],
    pub screen: DVec2,
    pub plane: Option<SketchPlane>,
    pub z: f64,
}

/// Visual kind of a sketch snap, controlling its marker glyph and guide rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapKind {
    Endpoint,
    Point,
    Origin,
    Midpoint,
    Centre,
    FaceCenter,
    CircleCenter,
    ObjVertex,
    ObjMidpoint,
    ObjEdge,
    AxisU,
    AxisV,
    AxisZ,
    AlignU,
    AlignV,
    Curve,
}

/// Optional visual guide line drawn on the active workplane when snapping to an axis or aligning
/// with a neighbor/previous point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SnapGuide {
    Segment { from: [f64; 2], to: [f64; 2], axis: Option<Axis> },
}

/// What a point snapped to: where, what it is (`Endpoint`, `Origin`, `Point`, `Z axis`...), its
/// glyph kind, and any visual axis/alignment guide line.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapped {
    pub at: [f64; 2],
    pub z: f64,
    pub plane: Option<SketchPlane>,
    pub what: &'static str,
    pub kind: SnapKind,
    pub guide: Option<SnapGuide>,
}

/// Screen-space reach thresholds (points) for each snap category.
const SNAP_ENDPOINT: f64 = 13.0;
const SNAP_ORIGIN: f64 = 12.0;
const SNAP_FACE_CENTER: f64 = 14.0;
const SNAP_OBJ_VERTEX: f64 = 12.5;
const SNAP_OBJ_MID: f64 = 10.5;
const SNAP: f64 = 11.0;
const SNAP_MID: f64 = 9.5;
const SNAP_AXIS: f64 = 12.0;
/// Wider magnetic catch when approaching an axis from one side and just beginning to cross it,
/// so splines and control points snap cleanly onto axes *before* crossing them.
const SNAP_AXIS_CROSS: f64 = 20.0;
const SNAP_ALIGN: f64 = 8.0;
const SNAP_CURVE: f64 = 8.0;

/// Context for snapping a 2D point on a sketch workplane during sketching or spline editing.
#[derive(Clone, Debug, Default)]
pub struct SnapCtx<'a> {
    /// Whole splines to exclude as snap targets (e.g. splines currently being moved).
    pub skip_splines: &'a [Key],
    /// Single spline + vertex indices to exclude when dragging control points (that spline's
    /// *other* vertices remain valid snap targets, while its own centre is skipped).
    pub skip_vertices: Option<(&'a Key, &'a [usize])>,
    /// Neighboring / previous points on the active workplane used for horizontal/vertical
    /// alignment guides.
    pub ref_points: &'a [[f64; 2]],
    /// Starting position of the point being moved (or previous point while drawing) so moving
    /// toward an axis catches firmly on the axis *before* crossing it.
    pub approach_from: Option<[f64; 2]>,
    /// When dragging along a single local axis (`Axis::X` = U, `Axis::Y` = V), keep the
    /// perpendicular coordinate fixed while snapping along the constrained axis.
    pub constrain: Option<Axis>,
    /// Whether Shift is held on the triggering event (temporarily disables snapping).
    pub shift_held: bool,
    /// Skip synthetic plane-origin and plane-axis snapping (used on local 3D surface planes where
    /// `[0, 0]` is the hit/start point on the object rather than the world origin).
    pub skip_origin_axes: bool,
    /// Optional 3D scene element currently under the cursor (prioritizes its face/circle centers).
    pub focus_element: Option<ElementId>,
}

/// Whether snapping is effectively active right now (user toggle ON and Shift not held).
pub fn snap_effective(d: &SketchDraft) -> bool {
    d.snap && !d.shift_held
}

/// Effective snapping state for the active tool: during parametric shape and 3D primitive
/// creation, Shift locks aspect ratio instead of suppressing snapping.
pub fn snap_effective_for_tool(state: &AppState, d: &SketchDraft) -> bool {
    if matches!(state.tool, Tool::Primitive(_)) || (state.tool == Tool::Sketch && d.shape.is_some()) {
        d.snap
    } else {
        d.snap && !d.shift_held
    }
}

/// Whether snapping is enabled for an input event carrying `mods_shift`.
/// While drawing parametric shapes, Shift locks aspect ratio instead of disabling snap.
pub fn snap_enabled(d: &SketchDraft, mods_shift: bool) -> bool {
    d.snap && (d.shape.is_some() || (!d.shift_held && !mods_shift))
}

/// Update the live Shift-held modifier state used to lock aspect ratios during shape/primitive
/// creation (or temporarily disable snapping on splines) and update the contextual Snap button.
/// Returns `true` if the state changed.
pub fn set_shift_held(cx: &mut Cx, held: bool) -> bool {
    let changed = session::with(|s| {
        let prim_changed = s.primitive.aspect_lock != held;
        s.primitive.aspect_lock = held;
        let sk_changed = s.sketch.shift_held != held;
        s.sketch.shift_held = held;
        if held && s.sketch.shape.is_none() {
            s.sketch.snapped = None;
            s.sketch.hover_close = false;
        }
        sk_changed || prim_changed
    });
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    changed
}

/// Effective Rectangle creation mode: holding Alt temporarily switches Corner mode to Center mode.
pub fn effective_rect_mode(d: &SketchDraft) -> RectMode {
    if d.alt_held && d.rect_mode == RectMode::Corner {
        RectMode::Center
    } else {
        d.rect_mode
    }
}

/// Effective Circle creation mode: holding Alt temporarily switches 2-Point mode to Center mode.
pub fn effective_circle_mode(d: &SketchDraft) -> CircleMode {
    if d.alt_held && d.circle_mode == CircleMode::TwoPoint {
        CircleMode::Center
    } else {
        d.circle_mode
    }
}

/// Effective Polygon/Triangle creation mode: holding Alt temporarily switches Edge mode to Center (Inscribed) mode.
pub fn effective_poly_mode(d: &SketchDraft) -> PolyMode {
    if d.alt_held && d.poly_mode == PolyMode::Edge {
        PolyMode::Inscribed
    } else {
        d.poly_mode
    }
}

/// Update the live Alt-held modifier state used to switch 2D shapes and 3D primitives to Center
/// creation mode while held. Returns `true` if the state changed.
pub fn set_alt_held(cx: &mut Cx, held: bool) -> bool {
    let changed = session::with(|s| {
        let prim_changed = s.primitive.centered != held;
        s.primitive.centered = held;
        let sk_changed = s.sketch.alt_held != held;
        s.sketch.alt_held = held;
        sk_changed || prim_changed
    });
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    changed
}

/// Whether the spline contextual toolbar's "Insert vertex" mode toggle is active.
pub fn insert_vertex_mode() -> bool {
    session::with(|s| s.sketch.insert_vertex_mode)
}

/// Toggle or set the spline contextual toolbar's "Insert vertex" mode.
pub fn set_insert_vertex_mode(cx: &mut Cx, on: bool) -> bool {
    let changed = session::with(|s| {
        if s.sketch.insert_vertex_mode == on {
            return false;
        }
        s.sketch.insert_vertex_mode = on;
        if !on && !s.sketch.ctrl_held {
            s.sketch.hover_insert = None;
        }
        true
    });
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    changed
}

/// Update the live Ctrl-held modifier state used to show Ctrl+click spline vertex insertion preview.
pub fn set_ctrl_held(cx: &mut Cx, held: bool) -> bool {
    let changed = session::with(|s| {
        if s.sketch.ctrl_held == held {
            return false;
        }
        s.sketch.ctrl_held = held;
        if !held && !s.sketch.insert_vertex_mode {
            s.sketch.hover_insert = None;
        }
        true
    });
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    }
    changed
}

/// Whether the user is currently sketching or actively editing a spline / 2D sketch geometry
/// (determines contextual visibility of the Snap button in the top tab toolbar).
pub fn editing_spline(state: &AppState, d: &SketchDraft) -> bool {
    if super::primitive::active(state) {
        return true;
    }
    if !editing(state) {
        return false;
    }
    active(state)
        || !d.selected.is_empty()
        || d.picked.is_some()
        || !d.picked_points.is_empty()
        || d.change.is_some()
        || d.grip.is_some()
        || !d.selected_regions.is_empty()
        || !d.selected_segments.is_empty()
        || d.selected_end.is_some()
        || active_shape_grip_spline(state, d).is_some()
}

/// Where the world's axes cross (Design's origin: the bed's middle, where the ground grid's red
/// and green lines meet).
pub fn origin(state: &AppState) -> [f64; 2] {
    [(state.plate.bed_min[0] + state.plate.bed_max[0]) * 0.5, (state.plate.bed_min[1] + state.plate.bed_max[1]) * 0.5]
}

/// Workplane origin and semantic axis/alignment labels + axis colors for `(plane)`.
fn plane_axis_info(state: &AppState, plane: Option<SketchPlane>) -> ([f64; 2], &'static str, &'static str, Axis, Axis, &'static str, &'static str) {
    let Some(pl) = plane else {
        return (origin(state), "X axis", "Y axis", Axis::X, Axis::Y, "Align X", "Align Y");
    };
    if pl.u[0].abs() > 0.999 && pl.v[2].abs() > 0.999 {
        ([0.0, 0.0], "X axis", "Z axis", Axis::X, Axis::Z, "Align X", "Align Z")
    } else if pl.u[1].abs() > 0.999 && pl.v[2].abs() > 0.999 {
        ([0.0, 0.0], "Y axis", "Z axis", Axis::Y, Axis::Z, "Align Y", "Align Z")
    } else {
        ([0.0, 0.0], "U axis", "V axis", Axis::X, Axis::Y, "Align U", "Align V")
    }
}

/// Project a point `q` belonging to a spline on `(s_plane, s_z)` into the active workplane frame
/// `(plane, z)` if the two splines share the plane (or Floor vertical stack) or if the 3D point
/// lies within `0.5 mm` of the active workplane — allowing splines on different 3D planes to
/// connect cleanly wherever they meet in 3D space.
fn sketch_point_3d(plane: Option<SketchPlane>, q: [f64; 2], z: f64) -> [f64; 3] {
    match plane {
        Some(pl) => [
            pl.origin[0] + pl.u[0] * q[0] + pl.v[0] * q[1] + pl.normal[0] * z,
            pl.origin[1] + pl.u[1] * q[0] + pl.v[1] * q[1] + pl.normal[1] * z,
            pl.origin[2] + pl.u[2] * q[0] + pl.v[2] * q[1] + pl.normal[2] * z,
        ],
        None => [q[0], q[1], z],
    }
}

fn project_to_active_plane(
    plane: Option<SketchPlane>,
    z: f64,
    s_plane: Option<SketchPlane>,
    q: [f64; 2],
    s_z: f64,
) -> Option<[f64; 2]> {
    match (plane, s_plane) {
        (None, None) => Some(q),
        (Some(pl), Some(spl)) if pl == spl => Some(q),
        (None, Some(_)) => {
            let p3 = sketch_point_3d(s_plane, q, s_z);
            ((p3[2] - z).abs() <= 0.5).then_some([p3[0], p3[1]])
        }
        (Some(pl), _) => {
            let p3 = sketch_point_3d(s_plane, q, s_z);
            let o3 = [
                pl.origin[0] + pl.normal[0] * z,
                pl.origin[1] + pl.normal[1] * z,
                pl.origin[2] + pl.normal[2] * z,
            ];
            let d = [p3[0] - o3[0], p3[1] - o3[1], p3[2] - o3[2]];
            let dn = (d[0] * pl.normal[0] + d[1] * pl.normal[1] + d[2] * pl.normal[2]).abs();
            (dn <= 0.5).then_some([
                d[0] * pl.u[0] + d[1] * pl.u[1] + d[2] * pl.u[2],
                d[0] * pl.v[0] + d[1] * pl.v[1] + d[2] * pl.v[2],
            ])
        }
    }
}

/// Closest point on 2D segment `a..b` to `p`.
fn closest_on_seg_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    if l2 < 1e-12 {
        return a;
    }
    let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0);
    [a[0] + ab[0] * t, a[1] + ab[1] * t]
}

/// Unified snapping engine for both sketching and spline editing on any horizontal or 3D workplane.
///
/// Priority order:
/// 1. Exact geometric points: open-spline `Endpoint`, `Origin`, interior `Point`, segment
///    `Midpoint`, and shape `Centre` (across same-plane splines and cross-plane 3D intersections).
/// 2. Workplane axes (`X`/`Y`/`Z`/`U`/`V`), with a wider pre-crossing magnetic catch when
///    approaching from one side (`ctx.approach_from`) so splines snap onto axes before crossing.
/// 3. Horizontal / vertical alignment guides with `ctx.ref_points` (neighbor / previous vertices).
/// 4. Closest point `On curve` of another spline (for T-junction connections).
/// 5. Integer millimetre grid fallback.
///
/// Disabled immediately when `d.snap == false` or Shift is held (`d.shift_held || ctx.shift_held`).
pub fn snap_point(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    plane: Option<SketchPlane>,
    z: f64,
    p: [f64; 2],
    ctx: &SnapCtx<'_>,
) -> ([f64; 2], Option<Snapped>) {
    if !session::with(|s| {
        if matches!(state.tool, Tool::Primitive(_)) {
            s.sketch.snap
        } else {
            snap_enabled(&s.sketch, ctx.shift_held)
        }
    }) {
        return (p, None);
    }
    let Some(at) = screen_on(state, rect, pane, plane, p, z) else { return (p, None) };
    let (ax_o, u_label, v_label, u_axis_col, v_axis_col, align_u_label, align_v_label) = plane_axis_info(state, plane);

    // Collect geometric point targets: (2D pos, kind, label, priority, screen reach).
    // Lower priority number wins when multiple categories are within reach.
    let mut targets: Vec<([f64; 2], SnapKind, &'static str, u8, f64)> = Vec::new();
    if !ctx.skip_origin_axes {
        targets.push((ax_o, SnapKind::Origin, "Origin", 0, SNAP_ORIGIN));
    }
    // 3D object snap features lying on (or within 0.5 mm of) the active workplane:
    // planar face centers, circular hole/cylinder centers, sharp corner vertices, edge midpoints.
    let obj_snaps = super::obj_snap::collect_plane_snaps(state, pane, plane, z, ctx.focus_element);
    for op in &obj_snaps.points {
        match op.kind {
            super::obj_snap::ObjSnapKind::FaceCenter => {
                let prio = if op.on_focus_part { 0 } else { 1 };
                targets.push((op.pos, SnapKind::FaceCenter, "Face center", prio, SNAP_FACE_CENTER));
            }
            super::obj_snap::ObjSnapKind::CircleCenter => {
                let prio = if op.on_focus_part { 0 } else { 1 };
                targets.push((op.pos, SnapKind::CircleCenter, "Circle center", prio, SNAP_FACE_CENTER));
            }
            super::obj_snap::ObjSnapKind::Vertex => {
                targets.push((op.pos, SnapKind::ObjVertex, "Vertex", 1, SNAP_OBJ_VERTEX));
            }
            super::obj_snap::ObjSnapKind::EdgeMidpoint => {
                targets.push((op.pos, SnapKind::ObjMidpoint, "Edge midpoint", 2, SNAP_OBJ_MID));
            }
        }
    }
    for s in &state.plate.sketches {
        if ctx.skip_splines.iter().any(|k| k.0 == s.instance && k.1 == s.name) {
            continue;
        }
        let skip_verts = ctx.skip_vertices.filter(|(k, _)| k.0 == s.instance && k.1 == s.name).map(|(_, v)| v);
        if skip_verts.is_none() {
            let c = s.shape.map_or_else(|| centre(&s.points), |sh| sh.center);
            if let Some(q) = project_to_active_plane(plane, z, s.plane, c, s.z) {
                targets.push((q, SnapKind::Centre, "Centre", 2, SNAP_MID));
            }
        }
        if s.shape.is_none_or(|sh| !matches!(sh.kind, ShapeKind::Circle | ShapeKind::Arc | ShapeKind::Spiral)) {
            let n = s.points.len();
            for (idx, pt) in s.points.iter().enumerate() {
                if skip_verts.is_some_and(|v| v.contains(&idx)) {
                    continue;
                }
                let Some(q) = project_to_active_plane(plane, z, s.plane, *pt, s.z) else { continue };
                let is_end = !s.closed && n >= 2 && (idx == 0 || idx + 1 == n);
                if is_end {
                    targets.push((q, SnapKind::Endpoint, "Endpoint", 0, SNAP_ENDPOINT));
                } else {
                    targets.push((q, SnapKind::Point, "Point", 1, SNAP));
                }
            }
            // Segment midpoints on non-skipped straight/polyline/shape splines.
            if skip_verts.is_none() && n >= 2 && !s.smooth {
                let seg_count = if s.closed { n } else { n - 1 };
                for i in 0..seg_count {
                    let a = s.points[i];
                    let b = s.points[(i + 1) % n];
                    let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
                    if let Some(q) = project_to_active_plane(plane, z, s.plane, mid, s.z) {
                        targets.push((q, SnapKind::Midpoint, "Midpoint", 2, SNAP_MID));
                    }
                }
            }
        } else if s.shape.is_some_and(|sh| matches!(sh.kind, ShapeKind::Arc | ShapeKind::Spiral)) && s.points.len() >= 2 {
            // Snap cleanly to an Arc or Spiral's two endpoints (including the 3D top end of a helical spiral).
            let h = s.spiral_height();
            for idx in [0, s.points.len() - 1] {
                if skip_verts.is_some_and(|v| v.contains(&idx)) {
                    continue;
                }
                let ez = if idx == 0 { s.z + h } else { s.z };
                if let Some(q) = project_to_active_plane(plane, z, s.plane, s.points[idx], ez) {
                    targets.push((q, SnapKind::Endpoint, "Endpoint", 0, SNAP_ENDPOINT));
                }
            }
        }
    }

    let axis_guide = |q: [f64; 2], is_v_axis: bool| -> Option<SnapGuide> {
        let span = 45.0;
        if is_v_axis {
            Some(SnapGuide::Segment { from: [ax_o[0], q[1] - span], to: [ax_o[0], q[1] + span], axis: Some(v_axis_col) })
        } else {
            Some(SnapGuide::Segment { from: [q[0] - span, ax_o[1]], to: [q[0] + span, ax_o[1]], axis: Some(u_axis_col) })
        }
    };

    // Axis-constrained dragging along local U (`Axis::X`) or local V (`Axis::Y`):
    // keep the orthogonal coordinate fixed while catching exact points on the line,
    // perpendicular axis crossings (before crossing!), and coordinate alignments with other points.
    if let Some(constrain @ (Axis::X | Axis::Y)) = ctx.constrain {
        let move_u = constrain == Axis::X;
        let idx = if move_u { 0 } else { 1 };
        let fixed_idx = 1 - idx;
        let fixed_val = p[fixed_idx];
        let ax_val = ax_o[idx];
        let crossing = ctx.approach_from.is_some_and(|from| {
            let a = from[idx] - ax_val;
            let b = p[idx] - ax_val;
            a.abs() > 1e-4 && a * b <= 0.0
        });
        let axis_reach = if crossing { SNAP_AXIS_CROSS } else { SNAP_AXIS };

        // 1. Exact points lying on the constrained drag line.
        let exact = targets.iter().filter_map(|&(q, kind, what, prio, reach)| {
            if (q[fixed_idx] - fixed_val).abs() > 0.05 {
                return None;
            }
            let d = (screen_on(state, rect, pane, plane, q, z)? - at).length();
            (d <= reach).then_some((q, kind, what, prio, d))
        }).min_by(|a, b| a.3.cmp(&b.3).then_with(|| a.4.total_cmp(&b.4)));
        if let Some((q, kind, what, _, _)) = exact {
            return (q, Some(Snapped { at: q, z, plane, what, kind, guide: None }));
        }

        // 2. Perpendicular axis crossing (e.g. dragging along X toward the Z axis u = 0).
        let mut q_ax = p;
        q_ax[idx] = ax_val;
        if let Some(sc) = screen_on(state, rect, pane, plane, q_ax, z) {
            if (sc - at).length() <= axis_reach {
                let is_origin = (fixed_val - ax_o[fixed_idx]).abs() < 0.05;
                let (what, kind, guide) = if is_origin {
                    ("Origin", SnapKind::Origin, axis_guide(q_ax, move_u))
                } else if move_u {
                    (v_label, SnapKind::AxisV, axis_guide(q_ax, true))
                } else {
                    (u_label, SnapKind::AxisU, axis_guide(q_ax, false))
                };
                return (q_ax, Some(Snapped { at: q_ax, z, plane, what, kind, guide }));
            }
        }

        // 3. Coordinate alignment with other spline endpoints/vertices or neighbor reference points.
        let mut best_align: Option<([f64; 2], [f64; 2], f64)> = None;
        for &(r, kind, _, _, _) in &targets {
            if !matches!(
                kind,
                SnapKind::Endpoint
                    | SnapKind::Point
                    | SnapKind::Origin
                    | SnapKind::FaceCenter
                    | SnapKind::CircleCenter
                    | SnapKind::ObjVertex
            ) {
                continue;
            }
            let mut cand = p;
            cand[idx] = r[idx];
            if let Some(sc) = screen_on(state, rect, pane, plane, cand, z) {
                let d = (sc - at).length();
                if d <= SNAP_ALIGN && best_align.is_none_or(|b| d < b.2) {
                    best_align = Some((cand, r, d));
                }
            }
        }
        for &r in ctx.ref_points {
            let mut cand = p;
            cand[idx] = r[idx];
            if let Some(sc) = screen_on(state, rect, pane, plane, cand, z) {
                let d = (sc - at).length();
                if d <= SNAP_ALIGN && best_align.is_none_or(|b| d < b.2) {
                    best_align = Some((cand, r, d));
                }
            }
        }
        if let Some((cand, r, _)) = best_align {
            let (kind, what) = if move_u { (SnapKind::AlignU, align_u_label) } else { (SnapKind::AlignV, align_v_label) };
            let guide = Some(SnapGuide::Segment { from: r, to: cand, axis: None });
            return (cand, Some(Snapped { at: cand, z, plane, what, kind, guide }));
        }

        // 4. Integer millimetre along the constrained axis.
        let mut rounded = p;
        rounded[idx] = p[idx].round();
        return (rounded, None);
    }

    // ---- Free 2D snapping ----
    // 1. Exact geometric points (Endpoints & Origin beat interior Points, which beat Midpoints & Centres).
    let near = targets.iter().filter_map(|&(q, kind, what, prio, reach)| {
        let d = (screen_on(state, rect, pane, plane, q, z)? - at).length();
        (d <= reach).then_some((q, kind, what, prio, d))
    }).min_by(|a, b| a.3.cmp(&b.3).then_with(|| a.4.total_cmp(&b.4)));
    if let Some((q, kind, what, _, _)) = near {
        return (q, Some(Snapped { at: q, z, plane, what, kind, guide: None }));
    }

    // 2. Axes with pre-crossing magnetic catch (snaps onto the axis BEFORE crossing over).
    if !ctx.skip_origin_axes {
        let cross_u = ctx.approach_from.is_some_and(|from| {
            let a = from[1] - ax_o[1];
            let b = p[1] - ax_o[1];
            a.abs() > 1e-4 && a * b <= 0.0
        });
        let cross_v = ctx.approach_from.is_some_and(|from| {
            let a = from[0] - ax_o[0];
            let b = p[0] - ax_o[0];
            a.abs() > 1e-4 && a * b <= 0.0
        });
        let reach_u = if cross_u { SNAP_AXIS_CROSS } else { SNAP_AXIS };
        let reach_v = if cross_v { SNAP_AXIS_CROSS } else { SNAP_AXIS };
        let off_u = screen_on(state, rect, pane, plane, [p[0], ax_o[1]], z).map(|q| (q - at).length()).filter(|d| *d <= reach_u);
        let off_v = screen_on(state, rect, pane, plane, [ax_o[0], p[1]], z).map(|q| (q - at).length()).filter(|d| *d <= reach_v);

        // Helper: optionally align the free coordinate with a reference point when snapped to an axis.
        let align_coord = |val: f64, coord_idx: usize, other_fixed: f64| -> f64 {
            let mut best: Option<(f64, f64)> = None;
            for &r in ctx.ref_points {
                let cand = if coord_idx == 0 { [r[0], other_fixed] } else { [other_fixed, r[1]] };
                if let Some(sc) = screen_on(state, rect, pane, plane, cand, z) {
                    let d = (sc - at).length();
                    if d <= SNAP_ALIGN && best.is_none_or(|b| d < b.1) {
                        best = Some((r[coord_idx], d));
                    }
                }
            }
            best.map_or_else(|| val.round(), |(v, _)| v)
        };

        match (off_u, off_v) {
            (Some(_), Some(_)) => {
                return (ax_o, Some(Snapped { at: ax_o, z, plane, what: "Origin", kind: SnapKind::Origin, guide: None }));
            }
            (Some(_), None) => {
                let q = [align_coord(p[0], 0, ax_o[1]), ax_o[1]];
                return (q, Some(Snapped { at: q, z, plane, what: u_label, kind: SnapKind::AxisU, guide: axis_guide(q, false) }));
            }
            (None, Some(_)) => {
                let q = [ax_o[0], align_coord(p[1], 1, ax_o[0])];
                return (q, Some(Snapped { at: q, z, plane, what: v_label, kind: SnapKind::AxisV, guide: axis_guide(q, true) }));
            }
            (None, None) => {}
        }
    }

    // 3. Horizontal / vertical alignment guides with neighbor or previous points.
    if !ctx.ref_points.is_empty() {
        let mut best_u: Option<([f64; 2], f64)> = None;
        let mut best_v: Option<([f64; 2], f64)> = None;
        for &r in ctx.ref_points {
            if (r[0] - p[0]).hypot(r[1] - p[1]) < 1e-4 {
                continue;
            }
            if let Some(sc) = screen_on(state, rect, pane, plane, [r[0], p[1]], z) {
                let d = (sc - at).length();
                if d <= SNAP_ALIGN && best_u.is_none_or(|b| d < b.1) {
                    best_u = Some((r, d));
                }
            }
            if let Some(sc) = screen_on(state, rect, pane, plane, [p[0], r[1]], z) {
                let d = (sc - at).length();
                if d <= SNAP_ALIGN && best_v.is_none_or(|b| d < b.1) {
                    best_v = Some((r, d));
                }
            }
        }
        match (best_u, best_v) {
            (Some((ru, _)), Some((rv, _))) => {
                let q = [ru[0], rv[1]];
                let guide = Some(SnapGuide::Segment { from: ru, to: q, axis: None });
                return (q, Some(Snapped { at: q, z, plane, what: "Aligned", kind: SnapKind::AlignU, guide }));
            }
            (Some((ru, _)), None) => {
                let q = [ru[0], p[1].round()];
                let guide = Some(SnapGuide::Segment { from: ru, to: q, axis: None });
                return (q, Some(Snapped { at: q, z, plane, what: align_u_label, kind: SnapKind::AlignU, guide }));
            }
            (None, Some((rv, _))) => {
                let q = [p[0].round(), rv[1]];
                let guide = Some(SnapGuide::Segment { from: rv, to: q, axis: None });
                return (q, Some(Snapped { at: q, z, plane, what: align_v_label, kind: SnapKind::AlignV, guide }));
            }
            (None, None) => {}
        }
    }

    // 4. Closest point on another spline's curve OR a 3D object edge on the active workplane.
    let mut best_curve: Option<([f64; 2], f64, SnapKind, &'static str)> = None;
    for s in &state.plate.sketches {
        if s.points.len() < 2 || ctx.skip_splines.iter().any(|k| k.0 == s.instance && k.1 == s.name) {
            continue;
        }
        if ctx.skip_vertices.is_some_and(|(k, _)| k.0 == s.instance && k.1 == s.name) {
            continue;
        }
        let same_plane = match (plane, s.plane) {
            (None, None) => true,
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        if !same_plane {
            continue;
        }
        let poly = curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, 8);
        if poly.len() < 2 {
            continue;
        }
        let seg_count = if s.closed { poly.len() } else { poly.len() - 1 };
        for i in 0..seg_count {
            let q = closest_on_seg_2d(p, poly[i], poly[(i + 1) % poly.len()]);
            if let Some(sc) = screen_on(state, rect, pane, plane, q, z) {
                let d = (sc - at).length();
                if d <= SNAP_CURVE && best_curve.is_none_or(|b| d < b.1) {
                    best_curve = Some((q, d, SnapKind::Curve, "On curve"));
                }
            }
        }
    }
    for &(a, b) in &obj_snaps.edges {
        let q = closest_on_seg_2d(p, a, b);
        if let Some(sc) = screen_on(state, rect, pane, plane, q, z) {
            let d = (sc - at).length();
            if d <= SNAP_CURVE + 1.0 && best_curve.is_none_or(|best| d < best.1) {
                best_curve = Some((q, d, SnapKind::ObjEdge, "Object edge"));
            }
        }
    }
    if let Some((q, _, kind, what)) = best_curve {
        return (q, Some(Snapped { at: q, z, plane, what, kind, guide: None }));
    }

    // 5. Integer millimetre grid fallback.
    ([p[0].round(), p[1].round()], None)
}

/// Whether two picked tangent geometries represent the same supporting line or circle.
fn same_tangent_geom(a: TangentGeom, b: TangentGeom) -> bool {
    match (a, b) {
        (TangentGeom::Circle { center: c1, radius: r1 }, TangentGeom::Circle { center: c2, radius: r2 }) => {
            (c1[0] - c2[0]).hypot(c1[1] - c2[1]) < 0.25 && (r1 - r2).abs() < 0.25
        }
        (TangentGeom::Line { a: a1, b: b1 }, TangentGeom::Line { a: a2, b: b2 }) => {
            let d1 = [b1[0] - a1[0], b1[1] - a1[1]];
            let d2 = [b2[0] - a2[0], b2[1] - a2[1]];
            let l1 = d1[0].hypot(d1[1]);
            let l2 = d2[0].hypot(d2[1]);
            if l1 < 1e-6 || l2 < 1e-6 {
                return false;
            }
            let n1 = [-d1[1] / l1, d1[0] / l1];
            let n2 = [-d2[1] / l2, d2[0] / l2];
            let cross = (n1[0] * n2[1] - n1[1] * n2[0]).abs();
            if cross > 0.02 {
                return false;
            }
            let off1 = n1[0] * a1[0] + n1[1] * a1[1];
            let off2 = n1[0] * a2[0] + n1[1] * a2[1];
            (off1 - off2).abs() < 0.25
        }
        _ => false,
    }
}

/// Find the closest tangent entity (line segment, circle, arc, or curve tangent) under `pos`
/// on `(plane, z)`, skipping any supporting geometry already in `exclude`.
/// When `prefer_endpoints` is true (Tangent Arc), open spline/arc endpoints take priority with
/// their exact outward continuation tangent.
/// When `adopt_plane` is true (before the 1st pick locks a plane), sketches on other heights or
/// planes are also eligible (at lower priority) so users can click any existing sketch entity and
/// automatically draw coplanar with it.
pub fn pick_tangent_ref(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    plane: Option<SketchPlane>,
    z: f64,
    pos: DVec2,
    exclude: &[TangentRef],
    prefer_endpoints: bool,
    adopt_plane: bool,
) -> Option<(TangentRef, Option<SketchPlane>, f64)> {
    const REACH: f64 = 16.0;
    const ENDPOINT_REACH: f64 = 13.0;
    let mut best: Option<(TangentRef, Option<SketchPlane>, f64, u8, f64)> = None;
    let mut consider = |tr: TangentRef, sp: Option<SketchPlane>, sz: f64, prio: u8, px_dist: f64| {
        if exclude.iter().any(|e| same_tangent_geom(e.geom, tr.geom)) {
            return;
        }
        if best.as_ref().is_none_or(|b| prio < b.3 || (prio == b.3 && px_dist < b.4)) {
            best = Some((tr, sp, sz, prio, px_dist));
        }
    };

    for s in &state.plate.sketches {
        if s.points.len() < 2 {
            continue;
        }
        let same_plane = match (plane, s.plane) {
            (None, None) => (s.z - z).abs() < 0.25,
            (Some(a), Some(b)) => a == b && (s.z - z).abs() < 0.25,
            _ => false,
        };
        if !same_plane && !adopt_plane {
            continue;
        }
        let Some(p) = on_plane_frame(state, rect, pos, s.plane, s.z, pane) else {
            continue;
        };
        let plane_penalty = if same_plane { 0u8 } else { 2u8 };

        // Exact circles and circular arcs (ellipses fall through to curve tangents).
        if let Some(sh) = s.shape.filter(|sh| sh.kind == ShapeKind::Arc || (sh.kind == ShapeKind::Circle && sh.is_circular())) {
            let r = sh.size[0].abs();
            if r < 0.5 {
                continue;
            }
            let c = sh.center;
            if sh.kind == ShapeKind::Arc && prefer_endpoints {
                let a0 = sh.turn.to_radians();
                let sweep = sh.size[1];
                let a1 = (sh.turn + sweep).to_radians();
                let sign = if sweep >= 0.0 { 1.0 } else { -1.0 };
                let p_start = [c[0] + r * a0.cos(), c[1] + r * a0.sin()];
                let t_start = [sign * a0.sin(), -sign * a0.cos()];
                if let Some(sc) = screen_on(state, rect, pane, s.plane, p_start, s.z) {
                    let d = (sc - pos).length();
                    if d <= ENDPOINT_REACH {
                        consider(
                            TangentRef { geom: TangentGeom::Circle { center: c, radius: r }, pick: p_start, tangent: t_start, at_endpoint: true },
                            s.plane,
                            s.z,
                            plane_penalty,
                            d,
                        );
                    }
                }
                let p_end = [c[0] + r * a1.cos(), c[1] + r * a1.sin()];
                let t_end = [-sign * a1.sin(), sign * a1.cos()];
                if let Some(sc) = screen_on(state, rect, pane, s.plane, p_end, s.z) {
                    let d = (sc - pos).length();
                    if d <= ENDPOINT_REACH {
                        consider(
                            TangentRef { geom: TangentGeom::Circle { center: c, radius: r }, pick: p_end, tangent: t_end, at_endpoint: true },
                            s.plane,
                            s.z,
                            plane_penalty,
                            d,
                        );
                    }
                }
            }
            let ang = (p[1] - c[1]).atan2(p[0] - c[0]);
            let on_span = if sh.kind == ShapeKind::Arc {
                let a_deg = norm_deg_pos(ang.to_degrees());
                let a0 = norm_deg_pos(sh.turn);
                let sw = sh.size[1];
                if sw >= 0.0 {
                    norm_deg_pos(a_deg - a0) <= sw + 8.0
                } else {
                    norm_deg_pos(a0 - a_deg) <= -sw + 8.0
                }
            } else {
                true
            };
            if on_span {
                let q = [c[0] + r * ang.cos(), c[1] + r * ang.sin()];
                if let Some(sc) = screen_on(state, rect, pane, s.plane, q, s.z) {
                    let d = (sc - pos).length();
                    if d <= REACH {
                        let tan = [-ang.sin(), ang.cos()];
                        consider(
                            TangentRef { geom: TangentGeom::Circle { center: c, radius: r }, pick: q, tangent: tan, at_endpoint: false },
                            s.plane,
                            s.z,
                            plane_penalty + 1,
                            d,
                        );
                    }
                }
            }
            continue;
        }

        // Straight segments (polylines, rects, polygons, stars) and sampled smooth curves.
        let poly = if s.has_curves() {
            curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, 12)
        } else {
            s.points.clone()
        };
        if poly.len() < 2 {
            continue;
        }
        if !s.closed && prefer_endpoints {
            // Start endpoint (outward continuation points from poly[1] -> poly[0])
            let p0 = poly[0];
            let p1 = poly[1];
            let d0 = [p0[0] - p1[0], p0[1] - p1[1]];
            let l0 = d0[0].hypot(d0[1]);
            if l0 > 1e-6 {
                if let Some(sc) = screen_on(state, rect, pane, s.plane, p0, s.z) {
                    let d = (sc - pos).length();
                    if d <= ENDPOINT_REACH {
                        consider(
                            TangentRef { geom: TangentGeom::Line { a: p1, b: p0 }, pick: p0, tangent: [d0[0] / l0, d0[1] / l0], at_endpoint: true },
                            s.plane,
                            s.z,
                            plane_penalty,
                            d,
                        );
                    }
                }
            }
            // End endpoint (outward continuation points from poly[n-2] -> poly[n-1])
            let pn = poly[poly.len() - 1];
            let prev = poly[poly.len() - 2];
            let dn = [pn[0] - prev[0], pn[1] - prev[1]];
            let ln = dn[0].hypot(dn[1]);
            if ln > 1e-6 {
                if let Some(sc) = screen_on(state, rect, pane, s.plane, pn, s.z) {
                    let d = (sc - pos).length();
                    if d <= ENDPOINT_REACH {
                        consider(
                            TangentRef { geom: TangentGeom::Line { a: prev, b: pn }, pick: pn, tangent: [dn[0] / ln, dn[1] / ln], at_endpoint: true },
                            s.plane,
                            s.z,
                            plane_penalty,
                            d,
                        );
                    }
                }
            }
        }
        let seg_count = if s.closed { poly.len() } else { poly.len() - 1 };
        for i in 0..seg_count {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            let dv = [b[0] - a[0], b[1] - a[1]];
            let len = dv[0].hypot(dv[1]);
            if len < 1e-6 {
                continue;
            }
            let q = closest_on_seg_2d(p, a, b);
            if let Some(sc) = screen_on(state, rect, pane, s.plane, q, s.z) {
                let d = (sc - pos).length();
                if d <= REACH {
                    consider(
                        TangentRef { geom: TangentGeom::Line { a, b }, pick: q, tangent: [dv[0] / len, dv[1] / len], at_endpoint: false },
                        s.plane,
                        s.z,
                        plane_penalty + 1,
                        d,
                    );
                }
            }
        }
    }
    best.map(|(tr, sp, sz, _, _)| (tr, sp, sz))
}

/// Snap a whole-spline (or multi-vertex) translation `[raw_dx, raw_dy]` on `(plane, z)`:
/// tests moving endpoints/vertices against static endpoints/points/origin (so open splines
/// connect cleanly by dragging!) and against workplane axes with pre-crossing catch (so splines
/// stop on axes before crossing them!), falling back to snapping `mid`.
fn snap_group_move(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    plane: Option<SketchPlane>,
    z: f64,
    mid: [f64; 2],
    anchors: &[([f64; 2], bool)], // (base_pt, is_endpoint)
    raw_delta: [f64; 2],
    ctx: &SnapCtx<'_>,
) -> ([f64; 2], Option<Snapped>) {
    if !session::with(|s| snap_enabled(&s.sketch, ctx.shift_held)) {
        return (raw_delta, None);
    }
    // 1. Try connecting any moving endpoint/vertex directly onto a static Endpoint, Origin, or Point.
    let mut best_pt: Option<([f64; 2], Snapped, u8, f64)> = None;
    for &(v0, is_end) in anchors {
        let want = [v0[0] + raw_delta[0], v0[1] + raw_delta[1]];
        let sub_ctx = SnapCtx {
            approach_from: Some(v0),
            ..ctx.clone()
        };
        let (got, sn) = snap_point(state, rect, pane, plane, z, want, &sub_ctx);
        if let Some(sn) = sn {
            let tier = match sn.kind {
                SnapKind::Endpoint if is_end => 0,
                SnapKind::Endpoint | SnapKind::Origin | SnapKind::FaceCenter | SnapKind::CircleCenter => 1,
                SnapKind::Point | SnapKind::ObjVertex => 2,
                _ => continue,
            };
            let dist = screen_on(state, rect, pane, plane, want, z)
                .zip(screen_on(state, rect, pane, plane, got, z))
                .map_or(f64::MAX, |(a, b)| (a - b).length());
            let delta = [got[0] - v0[0], got[1] - v0[1]];
            if best_pt.as_ref().is_none_or(|b| tier < b.2 || (tier == b.2 && dist < b.3)) {
                best_pt = Some((delta, sn, tier, dist));
            }
        }
    }
    if let Some((delta, sn, _, _)) = best_pt {
        return (delta, Some(sn));
    }

    // 2. Try snapping any moving endpoint/vertex onto an axis BEFORE it crosses that axis!
    let mut best_ax: Option<([f64; 2], Snapped, bool, f64)> = None;
    for &(v0, is_end) in anchors {
        let want = [v0[0] + raw_delta[0], v0[1] + raw_delta[1]];
        let sub_ctx = SnapCtx {
            approach_from: Some(v0),
            ..ctx.clone()
        };
        let (got, sn) = snap_point(state, rect, pane, plane, z, want, &sub_ctx);
        if let Some(sn) = sn {
            if !matches!(sn.kind, SnapKind::AxisU | SnapKind::AxisV | SnapKind::AxisZ | SnapKind::Origin) {
                continue;
            }
            let dist = screen_on(state, rect, pane, plane, want, z)
                .zip(screen_on(state, rect, pane, plane, got, z))
                .map_or(f64::MAX, |(a, b)| (a - b).length());
            let delta = [got[0] - v0[0], got[1] - v0[1]];
            if best_ax.as_ref().is_none_or(|b| (is_end && !b.2) || (is_end == b.2 && dist < b.3)) {
                best_ax = Some((delta, sn, is_end, dist));
            }
        }
    }
    if let Some((delta, sn, _, _)) = best_ax {
        return (delta, Some(sn));
    }

    // 3. Fallback: snap the selection's centre (to Origin, other spline Centres, Axes, or integer mm).
    let want_mid = [mid[0] + raw_delta[0], mid[1] + raw_delta[1]];
    let mid_ctx = SnapCtx {
        approach_from: Some(mid),
        ..ctx.clone()
    };
    let (got, sn) = snap_point(state, rect, pane, plane, z, want_mid, &mid_ctx);
    ([got[0] - mid[0], got[1] - mid[1]], sn)
}

/// `p` (plate mm on the horizontal plane at `z`) snapped using the active snapping settings.
pub fn snap(state: &AppState, rect: Rect, pane: PaneId, z: f64, p: [f64; 2], skip: &[Key]) -> ([f64; 2], Option<Snapped>) {
    snap_point(state, rect, pane, None, z, p, &SnapCtx { skip_splines: skip, ..Default::default() })
}

/// Snap `p` on an arbitrary 3D sketch plane `plane` at local offset `z`.
pub fn snap_on(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    plane: Option<SketchPlane>,
    z: f64,
    p: [f64; 2],
    skip: &[Key],
) -> ([f64; 2], Option<Snapped>) {
    snap_point(state, rect, pane, plane, z, p, &SnapCtx { skip_splines: skip, ..Default::default() })
}

/// Live state while dragging an extrusion/wall taper handle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaperDrag {
    pub xy: [f64; 2],
    pub start: [f64; 2],
    pub locked_y: f64,
}

#[derive(Clone, Debug)]
pub struct Lift {
    pub instance: String,
    pub solid: String,
    pub make: SketchMake,
    pub from: DVec2,
    pub per_up: DVec2,
    pub height: f64,
    /// The taper knob held: live `[tx, ty]` scale, start `[tx0, ty0]`, and `locked_y` frozen while Shift is held.
    pub taper: Option<TaperDrag>,
    /// The top end rotation (twist) handle held: `(last_pointer_angle_rad, current_twist_deg)`.
    pub twist: Option<(f64, f64)>,
    /// A fill pushed up that has no solid yet: let go, it is extruded this high.
    pub fresh: bool,
    /// A bevel knob held: whether the top's (else the bottom's), the bevel depth (mm), and
    /// whether dragging past the rim turned it into a chamfer.
    pub bevel: Option<(bool, f64, bool)>,
    /// An open Lathe's wall-thickness handle held: signed thickness in mm (`> 0` outward,
    /// `< 0` inward, `0.0` closed solid).
    pub lathe_wall: Option<f64>,
    /// A flat sheet or wall's perpendicular thickness handle held: `(thickness_mm, outward, is_sheet)`.
    pub sheet_thickness: Option<(f64, bool, bool)>,
    /// Extra composed regions or multi-selected splines to extrude alongside `(instance, make)` in
    /// one atomic batch on release.
    pub extra_makes: Vec<(String, SketchMake)>,
    /// When dragging the outward extrude arrow on a projected spline: `(target_object, dir, conformal)`.
    pub project_extrude: Option<(String, [f64; 3], bool)>,
    /// When dragging the extrusion arrow on a closed spline drawn directly on a 3D object's face:
    /// positive height unions onto this target, negative height subtracts from it.
    pub surface_target: Option<String>,
}

/// An extrusion or loft with its top (or its bottom) bevel `v` mm (keeping its current fillet/chamfer style).
pub fn with_bevel(m: &SketchMake, top: bool, v: f64) -> SketchMake {
    let mut m = m.clone();
    if let SketchMake::Extrude { top: t, bottom: b, .. }
        | SketchMake::ExtrudeRegion { top: t, bottom: b, .. }
        | SketchMake::Loft { top: t, bottom: b, .. } = &mut m
    {
        *if top { t } else { b } = v;
    }
    m
}

/// An extrusion or loft with its top (or bottom) bevel `v` mm and independent style
/// (`chamfer: true` for chamfer, `false` for round fillet). Leaves the opposite edge's depth
/// and style untouched.
pub fn with_bevel_style(m: &SketchMake, is_top: bool, v: f64, chamfer: bool) -> SketchMake {
    let mut m = m.clone();
    if let SketchMake::Extrude { top, bottom, top_chamfer, bottom_chamfer, .. }
        | SketchMake::ExtrudeRegion { top, bottom, top_chamfer, bottom_chamfer, .. }
        | SketchMake::Loft { top, bottom, top_chamfer, bottom_chamfer, .. } = &mut m
    {
        if is_top {
            *top = v;
            if v > 0.0 {
                *top_chamfer = chamfer;
            }
        } else {
            *bottom = v;
            if v > 0.0 {
                *bottom_chamfer = chamfer;
            }
        }
    }
    m
}

/// Signed drag offset (positive inward into the solid, negative outward past the rim) converted
/// into `(depth_mm, is_chamfer)`.
pub fn bevel_from_signed(signed: f64, max_depth: f64, prev_chamfer: bool) -> (f64, bool) {
    let steps = if max_depth > 0.0 && max_depth <= 2.5 { 20.0 } else { 10.0 };
    let v = (signed.abs().clamp(0.0, max_depth.max(0.0)) * steps).round() / steps;
    let chamfer = if v > 0.0 { signed < 0.0 } else { prev_chamfer };
    (v, chamfer)
}

/// Distance along unit 2D direction `dir` from `c` to the closed outline, so 3D handles anchor
/// directly on the model wall for circles, ellipses, rectangles (straight or rotated), triangles,
/// polygons, stars, and freeform splines alike.
fn outline_reach_dir(s: &SketchSpline, c: [f64; 2], dir: [f64; 2]) -> f64 {
    if let Some(shape) = s.shape {
        if shape.kind == ShapeKind::Circle && shape.is_circular() {
            return shape.size[0].abs().max(1.0);
        }
    }
    let ring = curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, PER);
    let mut best = 0.0f64;
    for w in ring.windows(2) {
        let (a, b) = (w[0], w[1]);
        let pa = -(a[0] - c[0]) * dir[1] + (a[1] - c[1]) * dir[0];
        let pb = -(b[0] - c[0]) * dir[1] + (b[1] - c[1]) * dir[0];
        if (pa <= 0.0 && pb >= 0.0) || (pb <= 0.0 && pa >= 0.0) {
            let aa = (a[0] - c[0]) * dir[0] + (a[1] - c[1]) * dir[1];
            let ab = (b[0] - c[0]) * dir[0] + (b[1] - c[1]) * dir[1];
            let dp = pb - pa;
            if dp.abs() < 1e-12 {
                best = best.max(aa).max(ab);
            } else {
                let t = -pa / dp;
                let d = aa + (ab - aa) * t;
                if d > best {
                    best = d;
                }
            }
        }
    }
    if best > 1e-6 {
        return best.max(1.0);
    }
    s.points
        .iter()
        .map(|p| (p[0] - c[0]) * dir[0] + (p[1] - c[1]) * dir[1])
        .fold(0.0, f64::max)
        .max(1.0)
}

/// Distance along the horizontal line `y = c[1]` from `c[0]` to the closed outline in direction
/// `dir_sign` (`+1.0` for +X taper, `-1.0` for -X).
fn x_reach_on_outline(s: &SketchSpline, c: [f64; 2], dir_sign: f64) -> f64 {
    outline_reach_dir(s, c, [dir_sign, 0.0])
}

/// Pick a camera-facing or silhouette cardinal side in the sketch plane (leaving +U free for the
/// taper knob) so both top and bottom bevel handles sit on a visible front/side wall instead of
/// the occluded far side behind the solid.
fn bevel_side_dir(state: &AppState, pane: PaneId, plane: Option<SketchPlane>) -> [f64; 2] {
    let cam = *state.view.camera(pane);
    let frame = plane.unwrap_or_else(|| SketchPlane::horizontal(0.0));
    let fwd3 = cam.forward();
    let toward = [-fwd3.x as f64, -fwd3.y as f64, -fwd3.z as f64];
    let right3 = cam.right();
    let right = [right3.x as f64, right3.y as f64, right3.z as f64];

    let dot3 = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let tu = dot3(toward, frame.u);
    let tv = dot3(toward, frame.v);
    let t_len = tu.hypot(tv);
    if !t_len.is_finite() || t_len < 0.08 {
        return [-1.0, 0.0];
    }
    let (fu, fv) = (tu / t_len, tv / t_len);
    let ru = dot3(right, frame.u);
    let rv = dot3(right, frame.v);
    let r_len = ru.hypot(rv);
    let (xu, xv) = if r_len.is_finite() && r_len > 1e-6 {
        (ru / r_len, rv / r_len)
    } else {
        (0.0, 0.0)
    };

    const DIRS: [[f64; 2]; 3] = [[-1.0, 0.0], [0.0, -1.0], [0.0, 1.0]];
    let mut best_dir = [-1.0, 0.0];
    let mut best_score = f64::NEG_INFINITY;
    for dir in DIRS {
        let fwd = dir[0] * fu + dir[1] * fv;
        let scr_x = dir[0] * xu + dir[1] * xv;
        let score = if fwd < -0.15 {
            fwd - 10.0
        } else {
            0.6 * fwd + scr_x.abs() - 0.08 * scr_x
        };
        if score > best_score {
            best_score = score;
            best_dir = dir;
        }
    }
    best_dir
}

/// Scale `p` non-uniformly by `[sx, sy]` and rotate `deg` degrees CCW about `about` in plate XY.
pub fn transform_2d_xy(p: [f64; 2], about: [f64; 2], scale: [f64; 2], deg: f64) -> [f64; 2] {
    let rx = (p[0] - about[0]) * scale[0];
    let ry = (p[1] - about[1]) * scale[1];
    if deg.abs() < 1e-9 {
        return [about[0] + rx, about[1] + ry];
    }
    let (sn, cs) = deg.to_radians().sin_cos();
    [about[0] + rx * cs - ry * sn, about[1] + rx * sn + ry * cs]
}

/// Scale `p` uniformly by `scale` and rotate `deg` degrees CCW about `about` in plate XY.
pub fn transform_2d(p: [f64; 2], about: [f64; 2], scale: f64, deg: f64) -> [f64; 2] {
    transform_2d_xy(p, about, [scale, scale], deg)
}

/// Lowest and highest splines of a loft (ordered along the base plane normal for parallel
/// sections, or in section progression order for non-parallel 3D lofts), with any active
/// transform pose applied.
fn loft_ends<'a>(state: &'a AppState, instance: &str, of: &[String]) -> Option<(SketchSpline, SketchSpline)> {
    let mut secs: Vec<SketchSpline> = of
        .iter()
        .filter_map(|name| {
            let s = state.plate.sketches.iter().find(|s| s.instance == instance && s.name == *name)?;
            Some(crate::tools::transform::spline_shown(state, s).unwrap_or_else(|| s.clone()))
        })
        .collect();
    if secs.len() < 2 {
        return None;
    }
    let base_pl = secs[0].plane_frame();
    let parallel = secs.iter().all(|s| {
        let n = s.plane_frame().normal;
        (base_pl.normal[0] * n[0] + base_pl.normal[1] * n[1] + base_pl.normal[2] * n[2]).abs() >= 0.999
    });
    if parallel {
        secs.sort_by(|a, b| {
            let ha = base_pl.project_plate(a.plane_frame().to_plate(centre(&a.points), a.z)).1;
            let hb = base_pl.project_plate(b.plane_frame().to_plate(centre(&b.points), b.z)).1;
            ha.total_cmp(&hb)
        });
    }
    let lo = secs.first()?.clone();
    let hi = secs.last()?.clone();
    Some((lo, hi))
}

/// The bevel knobs of the one selected spline's extrusion or loft, anchored on a camera-facing
/// or silhouette side wall (clear of the +U taper knob): fillets sit inward along the side wall,
/// chamfers sit outward past the rim, and each handle stands off outward on a short leader so it
/// never overlaps 2D sketch vertices when the bevel is 0.
pub fn bevel_knobs(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Vec<BevelKnob> {
    let Some((s, Some((_, make)))) = lift_target(state, d) else { return Vec::new() };
    let held = d.lift.as_ref();
    if let SketchMake::Loft { ref of, top, bottom, top_chamfer, bottom_chamfer, wall } = make {
        if wall.is_some() {
            return Vec::new();
        }
        let Some((lo, hi)) = loft_ends(state, &s.instance, of) else { return Vec::new() };
        let (tb, tch, bb, bch) = match held.and_then(|l| l.bevel) {
            Some((true, v, c_flag)) => (v, c_flag, bottom, bottom_chamfer),
            Some((false, v, c_flag)) => (top, top_chamfer, v, c_flag),
            None => (top, top_chamfer, bottom, bottom_chamfer),
        };
        let mut out = Vec::new();
        for (is_top, v, ch, sec) in [(true, tb, tch, &hi), (false, bb, bch, &lo)] {
            let c = centre(&sec.points);
            let dir = bevel_side_dir(state, pane, sec.plane);
            let reach = outline_reach_dir(sec, c, dir);
            let sign = if ch && v > 0.0 { -1.0 } else { 1.0 };
            let z = if is_top { hi.z - sign * v } else { lo.z + sign * v };
            let xy = [c[0] + dir[0] * reach, c[1] + dir[1] * reach];
            let Some(rim) = screen_on(state, rect, pane, sec.plane, xy, z) else { continue };
            let out_dir = screen_on(state, rect, pane, sec.plane, c, z)
                .map(|cs| rim - cs)
                .filter(|v| v.length() > 1e-4)
                .map(|v| v / v.length())
                .unwrap_or(dvec2(-1.0, 0.0));
            let up_dir = per_up_on(state, rect, pane, sec.plane, xy, z)
                .filter(|v| v.length() > 1e-4)
                .map(|v| v / v.length())
                .unwrap_or(dvec2(0.0, -1.0));
            let at = rim + out_dir * BEVEL_STANDOFF;
            out.push(BevelKnob { at, rim, out: out_dir, up: up_dir, is_top, xy, plane: sec.plane, value: v, chamfer: ch && v > 0.0 });
        }
        if let [a, b] = &mut out[..] {
            if (a.at - b.at).length() < 12.0 {
                b.at = a.at + b.out * 20.0;
            }
        }
        return out;
    }
    let (SketchMake::Extrude { height, top, bottom, top_chamfer, bottom_chamfer, taper, .. }
        | SketchMake::ExtrudeRegion { height, top, bottom, top_chamfer, bottom_chamfer, taper, .. }) = make
    else {
        return Vec::new();
    };
    let c = centre(&s.points);
    let dir = bevel_side_dir(state, pane, s.plane);
    let reach = outline_reach_dir(&s, c, dir);
    let base_pt = [c[0] + dir[0] * reach, c[1] + dir[1] * reach];
    let h_signed = held.filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height, |l| l.height);
    let h_abs = h_signed.abs().max(1e-6);
    let (z_lo, z_hi) = if h_signed < 0.0 { (s.z + h_signed, s.z) } else { (s.z, s.z + h_signed) };
    let t = held.and_then(|l| l.taper).map_or(taper, |td| td.xy);
    let tw = held.and_then(|l| l.twist).map(|(_, deg)| deg).or_else(|| twist_of(&make)).unwrap_or(0.0);
    let (tb, tch, bb, bch) = match held.and_then(|l| l.bevel) {
        Some((true, v, c_flag)) => (v, c_flag, bottom, bottom_chamfer),
        Some((false, v, c_flag)) => (top, top_chamfer, v, c_flag),
        None => (top, top_chamfer, bottom, bottom_chamfer),
    };
    // (the side leans with taper and rotates with twist: the anchor follows the wall at height z)
    let side = |z: f64| {
        let u = if h_signed < 0.0 {
            ((s.z - z) / h_abs).clamp(0.0, 1.0)
        } else {
            ((z - s.z) / h_abs).clamp(0.0, 1.0)
        };
        let sc = [1.0 + (t[0] - 1.0) * u, 1.0 + (t[1] - 1.0) * u];
        transform_2d_xy(base_pt, c, sc, tw * u)
    };
    let mut out = Vec::new();
    for (is_top, v, ch) in [(true, tb, tch), (false, bb, bch)] {
        let sign = if ch && v > 0.0 { -1.0 } else { 1.0 };
        let z = if is_top { z_hi - sign * v } else { z_lo + sign * v };
        let xy = side(z.clamp(z_lo, z_hi));
        let Some(rim) = screen_on(state, rect, pane, s.plane, xy, z) else { continue };
        let out_dir = screen_on(state, rect, pane, s.plane, c, z)
            .map(|cs| rim - cs)
            .filter(|v| v.length() > 1e-4)
            .map(|v| v / v.length())
            .unwrap_or(dvec2(-1.0, 0.0));
        let up_dir = per_up_on(state, rect, pane, s.plane, xy, z)
            .filter(|v| v.length() > 1e-4)
            .map(|v| v / v.length())
            .unwrap_or(dvec2(0.0, -1.0));
        let at = rim + out_dir * BEVEL_STANDOFF;
        out.push(BevelKnob { at, rim, out: out_dir, up: up_dir, is_top, xy, plane: s.plane, value: v, chamfer: ch && v > 0.0 });
    }
    // (seen straight down both are one point: the bottom's stands further out along its leader)
    if let [a, b] = &mut out[..] {
        if (a.at - b.at).length() < 12.0 {
            b.at = a.at + b.out * 20.0;
        }
    }
    out
}

/// How deep an extrusion's bevels may go: 40 % of its height and of its outline's narrowest side
/// at that end (scaled by `taper` on the top edge, and tightened to the 12-point spline wall's
/// minimum curvature radius for ellipses so drags never overshoot B-rep curvature limits).
fn bevel_most(s: &SketchSpline, height: f64, is_top: bool, taper: [f64; 2]) -> f64 {
    if let Some(ref text) = s.text {
        let cap_limit = (text.size.abs() * 0.12).max(0.2);
        return (height.abs() * 0.4).min(cap_limit).max(0.0);
    }
    let scale = if is_top { taper } else { [1.0, 1.0] };
    let cap_limit = match s.shape {
        Some(sh) if sh.kind == ShapeKind::Circle => {
            // Mirrors `fab_model::sketch::ellipse_bevel_limit`: circles allow 40% of diameter;
            // ellipses are bounded by the 12-point spline wall's minimum radius of curvature.
            let (rx, ry) = sh.radii();
            let (sx, sy) = ((rx * scale[0]).abs(), (ry * scale[1]).abs());
            let (a, b) = (sx.max(sy), sx.min(sy));
            if a <= 1e-9 || b <= 1e-9 {
                0.0
            } else if (a - b) <= 1e-4 * a.max(1.0) {
                b * 0.8
            } else {
                (b * 0.8).min(0.81 * b * b / a)
            }
        }
        Some(sh) if sh.kind == ShapeKind::Rect => {
            (sh.size[0].abs() * scale[0]).min(sh.size[1].abs() * scale[1]) * 0.4
        }
        _ => {
            let (lo, hi) = s.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
            });
            (hi[0] - lo[0]).min(hi[1] - lo[1]) * scale[0].min(scale[1]) * 0.4
        }
    };
    (height.abs() * 0.4).min(cap_limit).max(0.0)
}

/// Closest signed coordinate `t` (mm) along the 3D axis line `origin_3d + t * axis_3d` to the
/// pointer's ray.
fn height_on_axis(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, origin_3d: [f64; 3], axis_3d: [f64; 3]) -> Option<f64> {
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(pos);
    let o = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
    let d = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
    let w = [origin_3d[0] - o[0], origin_3d[1] - o[1], origin_3d[2] - o[2]];
    let a = axis_3d;
    let aa = a[0] * a[0] + a[1] * a[1] + a[2] * a[2];
    let dd = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let b = a[0] * d[0] + a[1] * d[1] + a[2] * d[2];
    let denom = aa * dd - b * b;
    if denom.abs() < 1e-9 {
        return None;
    }
    let aw = a[0] * w[0] + a[1] * w[1] + a[2] * w[2];
    let dw = d[0] * w[0] + d[1] * w[1] + d[2] * w[2];
    Some((b * dw - dd * aw) / denom)
}

/// Where along the plane-normal line through `xy` (mm on `plane`) the pointer's ray passes closest.
fn height_on_plane(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, plane: Option<SketchPlane>, xy: [f64; 2]) -> Option<f64> {
    match plane {
        Some(pl) => height_on_axis(state, rect, pane, pos, pl.to_plate(xy, 0.0), pl.normal),
        None => height_on_axis(state, rect, pane, pos, [xy[0], xy[1], 0.0], [0.0, 0.0, 1.0]),
    }
}

/// An extrusion's or a wall's `[scale_x, scale_y]` taper (`[1.0, 1.0]`: straight up).
pub fn taper_of(m: &SketchMake) -> Option<[f64; 2]> {
    match m {
        SketchMake::Extrude { taper, .. } | SketchMake::ExtrudeRegion { taper, .. } | SketchMake::Wall { taper, .. } => Some(*taper),
        _ => None,
    }
}

/// `m` tapered to `[scale_x, scale_y]`.
pub fn with_taper(m: &SketchMake, t: [f64; 2]) -> SketchMake {
    let mut m = m.clone();
    if let SketchMake::Extrude { taper, .. } | SketchMake::ExtrudeRegion { taper, .. } | SketchMake::Wall { taper, .. } = &mut m {
        *taper = t;
    }
    m
}

/// An extrusion's top end rotation in degrees CCW (0: unrotated).
pub fn twist_of(m: &SketchMake) -> Option<f64> {
    match m {
        SketchMake::Extrude { twist, .. } | SketchMake::ExtrudeRegion { twist, .. } => Some(*twist),
        _ => None,
    }
}

/// `m` with its top end rotated to `deg` degrees CCW.
pub fn with_twist(m: &SketchMake, deg: f64) -> SketchMake {
    let mut m = m.clone();
    if let SketchMake::Extrude { twist, .. } | SketchMake::ExtrudeRegion { twist, .. } = &mut m {
        *twist = deg;
    }
    m
}

/// Signed wall thickness (mm) of a `SketchMake::Lathe` (`> 0` outward, `< 0` inward, `0` solid).
pub fn lathe_wall_of(m: &SketchMake) -> Option<f64> {
    match m {
        SketchMake::Lathe { wall, .. } => Some(*wall),
        _ => None,
    }
}

/// `m` with its Lathe wall thickness set to `w` mm.
pub fn with_lathe_wall(m: &SketchMake, w: f64) -> SketchMake {
    let mut m = m.clone();
    if let SketchMake::Lathe { wall, .. } = &mut m {
        *wall = w;
    }
    m
}

/// The spline name an extrusion, wall, lathe, or loft stands on.
pub fn spline_of(m: &SketchMake) -> Option<&str> {
    match m {
        SketchMake::Extrude { of, .. } | SketchMake::Wall { of, .. } | SketchMake::Lathe { of, .. } => Some(of.as_str()),
        SketchMake::Loft { of, .. } => of.first().map(String::as_str),
        _ => None,
    }
}

/// Synthesize a `SketchSpline` carrying an `ExtrudeRegion`'s outer boundary and Z for shared
/// 3D handle positioning and preview logic.
pub fn region_spline(instance: &str, z: f64, outer: &[[f64; 2]]) -> SketchSpline {
    SketchSpline {
        instance: instance.to_string(),
        name: String::new(),
        points: outer.to_vec(),
        z,
        smooth: false,
        closed: true,
        handles: Vec::new(),
        shape: None,
        text: None,
        plane: None,
        project: None,
    }
}

/// Whether `focus` names sketch solid `(instance, solid)` itself (or one of its generated
/// bevel/body steps) rather than a separate child feature like a boolean cutter.
fn focus_is_own_solid(focus: &str, instance: &str, solid: &str) -> bool {
    let Some(rest) = focus.strip_prefix(instance).and_then(|r| r.strip_prefix('/')) else {
        return false;
    };
    rest == solid
        || rest.strip_prefix(solid).is_some_and(|suffix| matches!(suffix, "_body" | "_up" | "_done"))
}

/// The selected 3D sketch extrusion or wall solid that uses the unified on-canvas 3D handles,
/// along with its source spline (or synthesized outer boundary for `ExtrudeRegion`), transformed
/// through the part's live pose (`nudge * placement`) so overlays and handles move in lockstep
/// with the 3D solid. Yields to pick commands, step previews, non-edit modes, and sub-feature focus.
pub fn selected_part_extrusion(state: &AppState) -> Option<(std::borrow::Cow<'_, SketchSpline>, String, SketchMake)> {
    if crate::ui::test_prints::picked(state).is_some()
        || state.steps.marker.is_some()
        || state.params.command.is_some()
        || crate::tools::picks::active(state)
        || !editing(state)
        || state.tool != Tool::Select
        || !matches!(state.ui.gizmo, GizmoMode::Off | GizmoMode::Shape)
    {
        return None;
    }
    let i = crate::ui::parts::active_part(state)?;
    let part = state.plate.parts.get(i)?;
    let (instance, solid, make) = crate::tools::transform::sketch_solid(state, part)?;
    if state.params.focus.as_deref().is_some_and(|f| !focus_is_own_solid(f, &instance, &solid)) {
        return None;
    }
    let pose = crate::tools::transform::part_live_pose(state, part);
    let posed = pose != crate::model::state::POSE_IDENTITY;
    let make = crate::tools::transform::make_posed(&make, &pose);
    if let SketchMake::ExtrudeRegion { z, ref outer, .. } = make {
        return Some((std::borrow::Cow::Owned(region_spline(&instance, z, outer)), solid, make));
    }
    let of = spline_of(&make)?;
    let s = state.plate.sketches.iter().find(|s| s.instance == instance && s.name == of)?;
    let cow = if posed {
        std::borrow::Cow::Owned(crate::tools::transform::spline_posed(s, &pose))
    } else {
        std::borrow::Cow::Borrowed(s)
    };
    Some((cow, solid, make))
}

/// Resolve an explicitly selected extruded top end shape (`d.selected_end`) into its live-posed
/// source spline, solid name, and `SketchMake`.
pub fn selected_end_extrusion<'a>(
    state: &'a AppState,
    d: &SketchDraft,
) -> Option<(std::borrow::Cow<'a, SketchSpline>, String, SketchMake)> {
    if !editing(state)
        || crate::ui::test_prints::picked(state).is_some()
        || state.steps.marker.is_some()
        || state.params.command.is_some()
    {
        return None;
    }
    let (instance, solid) = d.selected_end.as_ref()?;
    let (_, _, raw_make) = state.plate.sketch_solids.iter().find(|(i, n, m)| {
        i == instance
            && n == solid
            && matches!(m, SketchMake::Extrude { .. } | SketchMake::ExtrudeRegion { .. })
    })?;
    let pose = crate::tools::transform::solid_live_pose(state, instance, solid);
    let posed = pose != crate::model::state::POSE_IDENTITY;
    let make = crate::tools::transform::make_posed(raw_make, &pose);
    if let SketchMake::ExtrudeRegion { z, ref outer, .. } = make {
        return Some((std::borrow::Cow::Owned(region_spline(instance, z, outer)), solid.clone(), make));
    }
    let of = spline_of(&make)?;
    let s = state.plate.sketches.iter().find(|s| s.instance == *instance && s.name == of)?;
    let cow = if posed {
        std::borrow::Cow::Owned(crate::tools::transform::spline_posed(s, &pose))
    } else {
        std::borrow::Cow::Borrowed(s)
    };
    Some((cow, solid.clone(), make))
}

/// True when an extruded top end shape is actively selected (lets the whole-part 3D transform
/// gizmo step aside so the top shape and its conversion/taper/rotation controls stay in focus).
pub fn end_shape_selected(state: &AppState) -> bool {
    session::with(|s| selected_end_extrusion(state, &s.sketch).is_some())
}

/// What the unified 3D extrusion handles (height arrow, taper double-arrow, bevel/chamfer
/// diamonds) stand on:
/// 1. An explicitly selected extruded top end shape (`d.selected_end`), OR
/// 2. The one selected spline, with its extrusion/wall/loft when it has one (else its selected
///    fill ready to push up), OR
/// 3. An active composed selection of overlapping fill region(s) or closed line segments ready
///    to push up into a composed extrusion, OR
/// 4. The selected 3D sketch extrusion/wall itself (`active_part`), so selecting the 3D object
///    provides the exact same handle workflow and fast live preview as selecting its base shape.
fn lift_target<'a>(state: &'a AppState, d: &SketchDraft) -> Option<(std::borrow::Cow<'a, SketchSpline>, Option<(String, SketchMake)>)> {
    if !editing(state)
        || d.change.is_some()
        || d.grip.is_some()
        || state.params.command.is_some()
        || state.steps.marker.is_some()
        || crate::ui::test_prints::picked(state).is_some()
    {
        return None;
    }
    if let Some((s, solid, make)) = selected_end_extrusion(state, d) {
        return Some((s, Some((solid, make))));
    }
    let pose = |s: std::borrow::Cow<'a, SketchSpline>| -> std::borrow::Cow<'a, SketchSpline> {
        match crate::tools::transform::spline_shown(state, &s) {
            Some(posed) => std::borrow::Cow::Owned(posed),
            None => s,
        }
    };
    if let [k] = d.selected.as_slice() {
        let s = find_live(state, d, k)?;
        return match extrusion_of(state, &s) {
            Some((e_name, e_make)) => {
                if height_of(&e_make).is_some() || matches!(e_make, SketchMake::Loft { .. }) {
                    let e_pose = crate::tools::transform::solid_live_pose(state, &s.instance, &e_name);
                    let e_make = crate::tools::transform::make_posed(&e_make, &e_pose);
                    let s_cow = if e_pose != crate::model::state::POSE_IDENTITY {
                        std::borrow::Cow::Owned(crate::tools::transform::spline_posed(&s, &e_pose))
                    } else {
                        pose(s)
                    };
                    Some((s_cow, Some((e_name, e_make))))
                } else {
                    None
                }
            }
            None => ((s.closed && s.points.len() >= 3) || (!s.closed && s.points.len() >= 2)).then(|| (pose(s), None)),
        };
    }
    if let Some(batch) = batch_extrude_splines(state, d) {
        return Some((batch.into_iter().next().unwrap(), None));
    }
    if d.selected.is_empty() {
        // Fresh composed fill regions or closed line segments ready to push up.
        let composed = composed_selection(state, d);
        if let Some(first) = composed.composed_regions().first() {
            return Some((std::borrow::Cow::Owned(region_spline(&first.instance, first.z, &first.outer)), None));
        }
        if let Some((s, solid, make)) = selected_part_extrusion(state) {
            return Some((s, Some((solid, make))));
        }
        if let Some(l) = d.lift.as_ref().filter(|l| !l.fresh) {
            let l_pose = crate::tools::transform::solid_live_pose(state, &l.instance, &l.solid);
            let make = crate::tools::transform::make_posed(&l.make, &l_pose);
            if let SketchMake::ExtrudeRegion { z, ref outer, .. } = make {
                return Some((std::borrow::Cow::Owned(region_spline(&l.instance, z, outer)), Some((l.solid.clone(), make))));
            }
            if let Some(of) = spline_of(&make) {
                if let Some(s) = state.plate.sketches.iter().find(|s| s.instance == l.instance && s.name == of) {
                    let s_cow = if l_pose != crate::model::state::POSE_IDENTITY {
                        std::borrow::Cow::Owned(crate::tools::transform::spline_posed(s, &l_pose))
                    } else {
                        pose(std::borrow::Cow::Borrowed(s))
                    };
                    return Some((s_cow, Some((l.solid.clone(), make))));
                }
            }
        }
    }
    None
}

/// When two or more splines are selected and ALL of them can be batch-extruded together
/// (each has no extrusion standing on it yet, is valid, is not projected, and they share the
/// same extrusion normal), return the live-posed splines in selection order.
fn batch_extrude_splines<'a>(
    state: &'a AppState,
    d: &SketchDraft,
) -> Option<Vec<std::borrow::Cow<'a, SketchSpline>>> {
    if !editing(state)
        || d.change.is_some()
        || d.grip.is_some()
        || !d.picked_points.is_empty()
        || d.selected_end.is_some()
        || state.params.command.is_some()
        || state.steps.marker.is_some()
        || crate::ui::test_prints::picked(state).is_some()
        || d.selected.len() < 2
    {
        return None;
    }
    let mut out = Vec::with_capacity(d.selected.len());
    for k in &d.selected {
        let s = find_live(state, d, k)?;
        if s.project.is_some() {
            return None;
        }
        let valid = (s.closed && s.points.len() >= 3) || (!s.closed && s.points.len() >= 2);
        if !valid {
            return None;
        }
        let extrudable = match extrusion_of(state, &s) {
            None => true,
            Some((_, SketchMake::Loft { wall: None, .. })) => s.closed && !has_solid_above(state, &s),
            _ => false,
        };
        if !extrudable {
            return None;
        }
        let cow = match crate::tools::transform::spline_shown(state, &s) {
            Some(posed) => std::borrow::Cow::Owned(posed),
            None => s,
        };
        out.push(cow);
    }
    if out.len() < 2 {
        return None;
    }
    let n0 = out[0].plane_frame().normal;
    if !out[1..].iter().all(|s| {
        let n = s.plane_frame().normal;
        n[0] * n0[0] + n[1] * n0[1] + n[2] * n0[2] > 0.999
    }) {
        return None;
    }
    Some(out)
}

/// How far up a fill's arrow shows before it is pushed (screen points).
pub const STUB: f64 = 40.0;

    /// Screen travel per mm along an arbitrary 3D unit axis `axis` from 3D point `p3` (plate mm).
fn per_axis_3d(state: &AppState, rect: Rect, pane: PaneId, p3: [f64; 3], axis: [f64; 3]) -> Option<DVec2> {
    let a = screen_3d(state, rect, pane, p3)?;
    let b = screen_3d(state, rect, pane, [p3[0] + axis[0], p3[1] + axis[1], p3[2] + axis[2]])?;
    Some(if (b - a).length() < 0.3 { dvec2(0.0, -2.0) } else { b - a })
}

/// Densely sample a 2D spline or parametric shape so even straight polygons drape smoothly across
/// curved 3D objects (spheres, cylinders, toruses, organic SDF/STL meshes).
pub fn sample_dense_2d(s: &SketchSpline) -> Vec<[f64; 2]> {
    let base: Vec<[f64; 2]> = if let Some(sh) = s.shape {
        if sh.kind == ShapeKind::Circle {
            let (rx, ry) = sh.radii();
            let (sn, cs) = sh.turn.to_radians().sin_cos();
            let mut pts = Vec::with_capacity(73);
            for i in 0..=72 {
                let a = std::f64::consts::TAU * i as f64 / 72.0;
                let (lx, ly) = (rx * a.cos(), ry * a.sin());
                pts.push([sh.center[0] + lx * cs - ly * sn, sh.center[1] + lx * sn + ly * cs]);
            }
            return pts;
        }
        curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, PER)
    } else {
        curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, PER)
    };
    if base.len() < 2 {
        return base;
    }
    let total_len: f64 = base.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
    if total_len <= 1e-6 {
        return base;
    }
    let max_step = (total_len / 84.0).clamp(0.4, 2.0);
    let mut out = Vec::with_capacity(96);
    out.push(base[0]);
    for w in base.windows(2) {
        let len = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        let steps = (len / max_step).ceil().clamp(1.0, 24.0) as usize;
        for k in 1..=steps {
            let t = k as f64 / steps as f64;
            out.push([w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]);
        }
    }
    out
}

/// Resolve the scene `ElementId` of a projection target object (`instance/object`).
pub fn project_target_element(state: &AppState, target: &str) -> Option<ElementId> {
    state.plate.parts.iter()
        .find(|p| p.object == target)
        .or_else(|| {
            let mut matches = state.plate.parts.iter().filter(|p| p.name == target);
            let first = matches.next()?;
            matches.next().is_none().then_some(first)
        })
        .and_then(|p| p.element)
}

/// True when a spline is an open straight 2-point line segment (not a closed shape, arc, spiral, or
/// custom-handled curve). Projecting a straight line onto a 3D solid intersects the target surface
/// with the full plane spanned by the line and the projection direction (e.g. a horizontal line
/// projected onto a cylinder yields a closed circle around the cylinder).
pub fn is_straight_line_projection(
    closed: bool,
    has_shape: bool,
    has_text: bool,
    points: &[[f64; 2]],
    handles: &[[f64; 2]],
    smooth: bool,
) -> bool {
    if closed || has_shape || has_text || points.len() != 2 {
        return false;
    }
    let len = (points[1][0] - points[0][0]).hypot(points[1][1] - points[0][1]);
    if !len.is_finite() || len < 1e-4 {
        return false;
    }
    if handles.len() == 2 {
        return handles.iter().all(|h| h[0].abs() < 1e-4 && h[1].abs() < 1e-4);
    }
    !smooth || handles.is_empty()
}

/// Plane `(origin, unit_normal)` spanned by line segment `(a, b)` and projection direction `dir`.
pub fn line_projection_plane(a: [f64; 3], b: [f64; 3], dir: [f64; 3]) -> Option<([f64; 3], [f64; 3])> {
    let lx = b[0] - a[0];
    let ly = b[1] - a[1];
    let lz = b[2] - a[2];
    let ll = (lx * lx + ly * ly + lz * lz).sqrt();
    if !ll.is_finite() || ll < 1e-6 {
        return None;
    }
    let ld = [lx / ll, ly / ll, lz / ll];
    let nx = ld[1] * dir[2] - ld[2] * dir[1];
    let ny = ld[2] * dir[0] - ld[0] * dir[2];
    let nz = ld[0] * dir[1] - ld[1] * dir[0];
    let nl = (nx * nx + ny * ny + nz * nz).sqrt();
    if !nl.is_finite() || nl < 1e-4 {
        return None;
    }
    let origin = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5];
    Some((origin, [nx / nl, ny / nl, nz / nl]))
}

/// Intersect triangle `(a, b, c)` (mm) with plane `(origin, unit_normal)` returning the intersection
/// segment endpoints and outward unit face normal when the plane crosses the triangle.
pub fn triangle_plane_segment(
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
    origin: [f64; 3],
    normal: [f64; 3],
) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
    let signed = |p: [f64; 3]| {
        let d = (p[0] - origin[0]) * normal[0]
            + (p[1] - origin[1]) * normal[1]
            + (p[2] - origin[2]) * normal[2];
        // Tiny consistent tie-break keeps every vertex strictly off the plane so shared edges
        // between adjacent triangles slice identically with zero gaps or duplicates.
        if d.abs() < 1e-7 { 1e-7 } else { d }
    };
    let da = signed(a);
    let db = signed(b);
    let dc = signed(c);
    let sa = da > 0.0;
    let sb = db > 0.0;
    let sc = dc > 0.0;
    if sa == sb && sb == sc {
        return None;
    }
    let lerp = |p: [f64; 3], q: [f64; 3], dp: f64, dq: f64| {
        let t = dp / (dp - dq);
        [
            p[0] + (q[0] - p[0]) * t,
            p[1] + (q[1] - p[1]) * t,
            p[2] + (q[2] - p[2]) * t,
        ]
    };
    let (p0, p1) = if sa != sb && sa != sc {
        (lerp(a, b, da, db), lerp(a, c, da, dc))
    } else if sb != sa && sb != sc {
        (lerp(b, a, db, da), lerp(b, c, db, dc))
    } else {
        (lerp(c, a, dc, da), lerp(c, b, dc, db))
    };
    let dx = p1[0] - p0[0];
    let dy = p1[1] - p0[1];
    let dz = p1[2] - p0[2];
    if (dx * dx + dy * dy + dz * dz) < 1e-10 {
        return None;
    }
    let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let fx = e1[1] * e2[2] - e1[2] * e2[1];
    let fy = e1[2] * e2[0] - e1[0] * e2[2];
    let fz = e1[0] * e2[1] - e1[1] * e2[0];
    let fl = (fx * fx + fy * fy + fz * fz).sqrt();
    let fnrm = if fl > 1e-9 { [fx / fl, fy / fl, fz / fl] } else { normal };
    Some((p0, p1, fnrm))
}

/// Chain unordered plane-triangle intersection segments `(p0, p1, face_normal)` into ordered loops
/// and open polylines (largest perimeter first). Closed loops repeat their first point at the end.
pub fn plane_segments_to_loops(
    segs: &[([f64; 3], [f64; 3], [f64; 3])],
) -> (Vec<Vec<[f64; 3]>>, Vec<Vec<[f64; 3]>>) {
    use std::collections::HashMap;
    if segs.is_empty() {
        return (Vec::new(), Vec::new());
    }
    const CELL: f64 = 0.05;
    const WELD: f64 = 0.08;
    const WELD2: f64 = WELD * WELD;
    let key_of = |p: [f64; 3]| -> [i64; 3] {
        [
            (p[0] / CELL).floor() as i64,
            (p[1] / CELL).floor() as i64,
            (p[2] / CELL).floor() as i64,
        ]
    };
    let mut grid: HashMap<[i64; 3], Vec<(usize, u8)>> = HashMap::with_capacity(segs.len() * 2);
    for (i, &(p0, p1, _)) in segs.iter().enumerate() {
        grid.entry(key_of(p0)).or_default().push((i, 0));
        grid.entry(key_of(p1)).or_default().push((i, 1));
    }
    let find_next = |pt: [f64; 3], used: &[bool]| -> Option<(usize, u8)> {
        let base = key_of(pt);
        let mut best: Option<(f64, usize, u8)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(list) = grid.get(&[base[0] + dx, base[1] + dy, base[2] + dz]) {
                        for &(si, end) in list {
                            if used[si] {
                                continue;
                            }
                            let ep = if end == 0 { segs[si].0 } else { segs[si].1 };
                            let d2 = (ep[0] - pt[0]).powi(2) + (ep[1] - pt[1]).powi(2) + (ep[2] - pt[2]).powi(2);
                            if d2 <= WELD2 && best.is_none_or(|b| d2 < b.0) {
                                best = Some((d2, si, end));
                            }
                        }
                    }
                }
            }
        }
        best.map(|(_, si, end)| (si, end))
    };

    let mut used = vec![false; segs.len()];
    let mut chains: Vec<(f64, Vec<[f64; 3]>, Vec<[f64; 3]>)> = Vec::new();
    for start in 0..segs.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let (a, b, n0) = segs[start];
        let mut pts = vec![a, b];
        let mut nrms = vec![n0, n0];
        // Walk forward from `b`.
        while let Some((si, end)) = find_next(*pts.last().unwrap(), &used) {
            used[si] = true;
            let (p0, p1, n) = segs[si];
            let next_pt = if end == 0 { p1 } else { p0 };
            pts.push(next_pt);
            nrms.push(n);
        }
        // Walk backward from `a` if still open.
        let gap2 = {
            let (f, l) = (pts[0], *pts.last().unwrap());
            (l[0] - f[0]).powi(2) + (l[1] - f[1]).powi(2) + (l[2] - f[2]).powi(2)
        };
        if gap2 > WELD2 {
            let mut back_pts: Vec<[f64; 3]> = Vec::new();
            let mut back_nrms: Vec<[f64; 3]> = Vec::new();
            let mut cur = pts[0];
            while let Some((si, end)) = find_next(cur, &used) {
                used[si] = true;
                let (p0, p1, n) = segs[si];
                let prev_pt = if end == 0 { p1 } else { p0 };
                back_pts.push(prev_pt);
                back_nrms.push(n);
                cur = prev_pt;
            }
            if !back_pts.is_empty() {
                back_pts.reverse();
                back_nrms.reverse();
                back_pts.extend(pts);
                back_nrms.extend(nrms);
                pts = back_pts;
                nrms = back_nrms;
            }
        }
        if pts.len() < 2 {
            continue;
        }
        // Smooth duplicate vertices that sit closer than 1e-3 mm (keep closing vertex).
        let (f, l) = (pts[0], *pts.last().unwrap());
        let is_closed = pts.len() >= 3
            && (l[0] - f[0]).powi(2) + (l[1] - f[1]).powi(2) + (l[2] - f[2]).powi(2) <= 0.15 * 0.15;
        if is_closed {
            let last_i = pts.len() - 1;
            pts[last_i] = f;
            let nl = (
                (nrms[0][0] + nrms[last_i][0]),
                (nrms[0][1] + nrms[last_i][1]),
                (nrms[0][2] + nrms[last_i][2]),
            );
            let len = (nl.0 * nl.0 + nl.1 * nl.1 + nl.2 * nl.2).sqrt();
            if len > 1e-6 {
                let avg = [nl.0 / len, nl.1 / len, nl.2 / len];
                nrms[0] = avg;
                nrms[last_i] = avg;
            }
        }
        let perim: f64 = pts
            .windows(2)
            .map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt())
            .sum();
        if perim > 1e-3 {
            chains.push((perim, pts, nrms));
        }
    }
    chains.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out_pts = Vec::with_capacity(chains.len());
    let mut out_nrms = Vec::with_capacity(chains.len());
    for (_, p, n) in chains {
        out_pts.push(p);
        out_nrms.push(n);
    }
    (out_pts, out_nrms)
}

/// Project `s` onto `target_el` along unit direction `dir` (plate space) using the live BVH.
pub fn project_spline_onto_element(
    state: &AppState,
    s: &SketchSpline,
    target_el: ElementId,
    dir: [f64; 3],
) -> Option<ProjectedCurve> {
    let dlen = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if !dlen.is_finite() || dlen < 1e-9 {
        return None;
    }
    let dir = [dir[0] / dlen, dir[1] / dlen, dir[2] / dlen];
    let samples = sample_dense_2d(s);
    if samples.len() < 2 {
        return None;
    }
    let sc = s.point_3d(centre(&s.points), 0.0);
    let back = state.plate.parts.iter()
        .find(|p| p.element == Some(target_el))
        .map(|p| {
            let diag = (p.max_mm[0] - p.min_mm[0]).hypot(p.max_mm[1] - p.min_mm[1]).hypot(p.max_mm[2] - p.min_mm[2]);
            let pc = p.center();
            let dist = ((sc[0] - pc[0]).powi(2) + (sc[1] - pc[1]).powi(2) + (sc[2] - pc[2]).powi(2)).sqrt();
            diag + dist + 100.0
        })
        .unwrap_or(1000.0);

    let sdf = state.sdf.as_ref().map(|l| l.borrow());
    let use_sdf = sdf.as_ref().is_some_and(|l| l.picks(state, target_el));

    let cast = |p3: [f64; 3]| -> Option<([f64; 3], [f64; 3])> {
        let orig_mm = [p3[0] - dir[0] * back, p3[1] - dir[1] * back, p3[2] - dir[2] * back];
        let (pt, mut n) = if use_sdf {
            let (_, hit) = sdf.as_ref()?.pick(state, orig_mm, dir, &|el| el == target_el)?;
            let pt = [orig_mm[0] + dir[0] * hit.t, orig_mm[1] + dir[1] * hit.t, orig_mm[2] + dir[2] * hit.t];
            (pt, hit.normal)
        } else {
            let orig = vec3((orig_mm[0] * 1e-3) as f32, (orig_mm[1] * 1e-3) as f32, (orig_mm[2] * 1e-3) as f32);
            let ray = crate::Ray::new(orig, vec3(dir[0] as f32, dir[1] as f32, dir[2] as f32));
            let hit = state.scene.bvh.raycast(&state.scene.batches, &ray, &|el| el == target_el)?;
            (
                [hit.point.x as f64 * 1000.0, hit.point.y as f64 * 1000.0, hit.point.z as f64 * 1000.0],
                [hit.normal.x as f64, hit.normal.y as f64, hit.normal.z as f64],
            )
        };
        let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if nl > 1e-9 {
            n = [n[0] / nl, n[1] / nl, n[2] / nl];
            if n[0] * dir[0] + n[1] * dir[1] + n[2] * dir[2] > 0.0 {
                n = [-n[0], -n[1], -n[2]];
            }
        } else {
            n = [-dir[0], -dir[1], -dir[2]];
        }
        Some((pt, n))
    };

    // Straight 2-point line projection onto a triangle mesh: intersect the target solid with the
    // full plane spanned by the line and projection direction (e.g. a horizontal line projected onto
    // a cylinder creates a closed circle wrapping all the way around the cylinder).
    if !use_sdf && is_straight_line_projection(s.closed, s.shape.is_some(), s.text.is_some(), &s.points, &s.handles, s.smooth) {
        let p0 = s.point_3d(s.points[0], 0.0);
        let p1 = s.point_3d(s.points[1], 0.0);
        if let Some((plane_orig, plane_nrm)) = line_projection_plane(p0, p1, dir) {
            let mut tris = Vec::new();
            state.scene.bvh.triangles_on_plane(
                target_el,
                vec3((plane_orig[0] * 1e-3) as f32, (plane_orig[1] * 1e-3) as f32, (plane_orig[2] * 1e-3) as f32),
                vec3(plane_nrm[0] as f32, plane_nrm[1] as f32, plane_nrm[2] as f32),
                &mut tris,
            );
            let mut segs = Vec::with_capacity(tris.len());
            for (bi, ti) in tris {
                let batch = &state.scene.batches[bi as usize];
                let (va, vb, vc) = batch.triangle(ti);
                let a = [va.x as f64 * 1000.0, va.y as f64 * 1000.0, va.z as f64 * 1000.0];
                let b = [vb.x as f64 * 1000.0, vb.y as f64 * 1000.0, vb.z as f64 * 1000.0];
                let c = [vc.x as f64 * 1000.0, vc.y as f64 * 1000.0, vc.z as f64 * 1000.0];
                if let Some(seg) = triangle_plane_segment(a, b, c, plane_orig, plane_nrm) {
                    segs.push(seg);
                }
            }
            let (segments, normals) = plane_segments_to_loops(&segs);
            if !segments.is_empty() {
                let (center, center_normal) = if let Some((cp, cn)) = cast(sc) {
                    (cp, cn)
                } else {
                    let first = &segments[0];
                    let fnrm = &normals[0];
                    let inv = 1.0 / first.len() as f64;
                    let mut sp = [0.0; 3];
                    let mut sn = [0.0; 3];
                    for (p, n) in first.iter().zip(fnrm) {
                        for k in 0..3 {
                            sp[k] += p[k];
                            sn[k] += n[k];
                        }
                    }
                    let nl = (sn[0] * sn[0] + sn[1] * sn[1] + sn[2] * sn[2]).sqrt();
                    let cn = if nl > 1e-9 { [sn[0] / nl, sn[1] / nl, sn[2] / nl] } else { [-dir[0], -dir[1], -dir[2]] };
                    ([sp[0] * inv, sp[1] * inv, sp[2] * inv], cn)
                };
                return Some(ProjectedCurve { segments, normals, center, center_normal, dir, hit_ratio: 1.0 });
            }
        }
    }

    let mut segments: Vec<Vec<[f64; 3]>> = Vec::new();
    let mut normals: Vec<Vec<[f64; 3]>> = Vec::new();
    let mut cur_pts: Vec<[f64; 3]> = Vec::new();
    let mut cur_nrms: Vec<[f64; 3]> = Vec::new();
    let mut prev_depth: Option<f64> = None;
    let mut hit_count = 0usize;
    let mut sum_pt = [0.0; 3];
    let mut sum_n = [0.0; 3];

    for p2 in &samples {
        let p3 = s.point_3d(*p2, 0.0);
        if let Some((hp, hn)) = cast(p3) {
            hit_count += 1;
            for k in 0..3 {
                sum_pt[k] += hp[k];
                sum_n[k] += hn[k];
            }
            let depth = hp[0] * dir[0] + hp[1] * dir[1] + hp[2] * dir[2];
            if prev_depth.is_some_and(|pd| (depth - pd).abs() > 15.0) && !cur_pts.is_empty() {
                segments.push(std::mem::take(&mut cur_pts));
                normals.push(std::mem::take(&mut cur_nrms));
            }
            cur_pts.push(hp);
            cur_nrms.push(hn);
            prev_depth = Some(depth);
        } else if !cur_pts.is_empty() {
            segments.push(std::mem::take(&mut cur_pts));
            normals.push(std::mem::take(&mut cur_nrms));
            prev_depth = None;
        }
    }
    if !cur_pts.is_empty() {
        segments.push(cur_pts);
        normals.push(cur_nrms);
    }
    if hit_count < 2 {
        return None;
    }
    let hit_ratio = hit_count as f64 / samples.len() as f64;
    let (center, center_normal) = if let Some((cp, cn)) = cast(sc) {
        (cp, cn)
    } else {
        let inv = 1.0 / hit_count as f64;
        let avg_pt = [sum_pt[0] * inv, sum_pt[1] * inv, sum_pt[2] * inv];
        let nl = (sum_n[0] * sum_n[0] + sum_n[1] * sum_n[1] + sum_n[2] * sum_n[2]).sqrt();
        let avg_n = if nl > 1e-9 { [sum_n[0] / nl, sum_n[1] / nl, sum_n[2] / nl] } else { [-dir[0], -dir[1], -dir[2]] };
        (avg_pt, avg_n)
    };
    Some(ProjectedCurve { segments, normals, center, center_normal, dir, hit_ratio })
}

/// Live draped 3D curve for a spline that has `s.project == Some(...)`.
pub fn project_spline_live(state: &AppState, s: &SketchSpline) -> Option<ProjectedCurve> {
    let proj = s.project.as_ref()?;
    let target_el = project_target_element(state, &proj.target)?;
    project_spline_onto_element(state, s, target_el, proj.dir)
}

/// Resolve the projected spline (re-seating cleanly onto a facing workplane if the shape sits
/// off to the side of the clicked face) and its draped 3D preview curve for interactive picking.
pub fn resolve_projection_for_hit(
    state: &AppState,
    s: &SketchSpline,
    target_obj: &str,
    target_el: ElementId,
    hit_mm: [f64; 3],
    hit_normal: [f64; 3],
) -> Option<(SketchSpline, ProjectedCurve)> {
    let pl = s.plane_frame();
    let dot_n = pl.normal[0] * hit_normal[0] + pl.normal[1] * hit_normal[1] + pl.normal[2] * hit_normal[2];
    if dot_n.abs() >= 0.35 {
        let primary_dir = if dot_n >= 0.0 {
            [-pl.normal[0], -pl.normal[1], -pl.normal[2]]
        } else {
            pl.normal
        };
        let opposite_dir = [-primary_dir[0], -primary_dir[1], -primary_dir[2]];
        for dir in [primary_dir, opposite_dir] {
            if let Some(pc) = project_spline_onto_element(state, s, target_el, dir) {
                if pc.hit_ratio >= 0.25 {
                    let mut next = s.clone();
                    next.project = Some(SketchProject { target: target_obj.to_string(), dir });
                    return Some((next, pc));
                }
            }
        }
    }
    // Off to the side or edge-on: re-seat onto a clean plane facing the hovered/clicked surface.
    let facing = SketchPlane::from_point_normal(
        [
            hit_mm[0] + hit_normal[0] * 15.0,
            hit_mm[1] + hit_normal[1] * 15.0,
            hit_mm[2] + hit_normal[2] * 15.0,
        ],
        hit_normal,
    );
    let c = s.shape.map_or_else(|| centre(&s.points), |sh| sh.center);
    let mut seated = s.clone();
    if facing.is_horizontal_up() {
        seated.plane = None;
        seated.z = ((hit_mm[2] + 15.0) * 1000.0).round() / 1000.0;
        let dx = hit_mm[0] - c[0];
        let dy = hit_mm[1] - c[1];
        for p in &mut seated.points {
            p[0] = ((p[0] + dx) * 1000.0).round() / 1000.0;
            p[1] = ((p[1] + dy) * 1000.0).round() / 1000.0;
        }
        if let Some(mut sh) = seated.shape {
            sh.center = [
                ((sh.center[0] + dx) * 1000.0).round() / 1000.0,
                ((sh.center[1] + dy) * 1000.0).round() / 1000.0,
            ];
            seated.shape = Some(sh);
        }
    } else {
        seated.plane = Some(facing);
        seated.z = 0.0;
        for p in &mut seated.points {
            p[0] = ((p[0] - c[0]) * 1000.0).round() / 1000.0;
            p[1] = ((p[1] - c[1]) * 1000.0).round() / 1000.0;
        }
        if let Some(mut sh) = seated.shape {
            sh.center = [0.0, 0.0];
            seated.shape = Some(sh);
        }
    }
    let dir = [-facing.normal[0], -facing.normal[1], -facing.normal[2]];
    let pc = project_spline_onto_element(state, &seated, target_el, dir)?;
    seated.project = Some(SketchProject { target: target_obj.to_string(), dir });
    Some((seated, pc))
}

/// Enter interactive projection mode to project the currently selected spline(s) onto any 3D object.
pub fn start_project_pick(cx: &mut Cx, state: &AppState) -> bool {
    if !editing(state) || selected(state).is_empty() {
        return false;
    }
    edit(cx, |d| {
        d.project_pick = true;
        d.project_hover = None;
        d.slice_pick = false;
        d.slice_hover = None;
        d.sweep_pick = None;
        d.sweep_hover = None;
        d.change = None;
        d.grip = None;
        d.lift = None;
        d.hover_widget = None;
    });
    cx.action(ShellAction::Notice {
        view: NoticeView::Plate,
        text: "Click a 3D object to project onto · Esc to cancel".into(),
    });
    true
}

pub fn cancel_project_pick(cx: &mut Cx) {
    let had = session::with(|s| {
        let h = s.sketch.project_pick || s.sketch.project_hover.is_some();
        s.sketch.project_pick = false;
        s.sketch.project_hover = None;
        h
    });
    if had {
        cx.set_cursor(MouseCursor::Default);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
}

pub fn is_project_picking() -> bool {
    session::with(|s| s.sketch.project_pick)
}

/// Distinct selected visible non-insert non-board 3D objects eligible to be sliced.
pub fn selected_slice_targets(state: &AppState) -> Vec<String> {
    if !editing(state) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for el in &state.scene_state.selection.set {
        let Some(i) = state.plate.part_of(*el) else { continue };
        let part = &state.plate.parts[i];
        if part.hidden || part.insert || part.is_board() {
            continue;
        }
        if !out.contains(&part.object) {
            out.push(part.object.clone());
        }
    }
    out
}

/// True when `part` is a sketch solid whose own base outline includes `(s.instance, s.name)`.
fn is_own_sketch_solid(state: &AppState, part: &PlatePart, s: &SketchSpline) -> bool {
    state.plate.sketch_solids.iter().any(|(inst, name, make)| {
        *inst == part.script
            && *name == part.name
            && *inst == s.instance
            && match make {
                SketchMake::Extrude { of, .. } | SketchMake::Lathe { of, .. } => *of == s.name,
                SketchMake::Wall { of, rim, .. } => *of == s.name || (!rim.is_empty() && *rim == s.name),
                SketchMake::Loft { of, .. } => of.iter().any(|n| n == &s.name),
                SketchMake::Sweep { profile, path } => *profile == s.name || *path == s.name,
                SketchMake::ExtrudeRegion { .. } => false,
            }
    })
}

/// Visible non-insert non-board 3D objects on the plate whose projected 2D footprint in the
/// drawing plane of at least one spline in `sel` is overlapped or crossed by that spline.
pub fn overlapping_slice_targets(state: &AppState, sel: &[&SketchSpline]) -> Vec<String> {
    if !editing(state) || sel.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for part in &state.plate.parts {
        if part.hidden || part.insert || part.is_board() {
            continue;
        }
        let mut hits = false;
        for s in sel {
            if is_own_sketch_solid(state, part, s) {
                continue;
            }
            if let Some(proj) = &s.project {
                if proj.target == part.object {
                    hits = true;
                    break;
                }
            }
            if !s.closed {
                if let Some(cam) = SliceCamera::from_camera(state.view.camera(state.view.active_plate())) {
                    let ring = curve_with_handles(&s.points, &s.handles, s.smooth, false, 8);
                    if ring.is_empty() {
                        continue;
                    }
                    let ring3: Vec<[f64; 3]> = if s.is_3d_spiral() {
                        spline_curve_3d(s, 8)
                    } else {
                        ring.iter().map(|&p| s.point_3d(p, 0.0)).collect()
                    };
                    let mut corners3 = [[0.0; 3]; 8];
                    for i in 0..8 {
                        corners3[i] = [
                            if i & 1 == 0 { part.min_mm[0] } else { part.max_mm[0] },
                            if i & 2 == 0 { part.min_mm[1] } else { part.max_mm[1] },
                            if i & 4 == 0 { part.min_mm[2] } else { part.max_mm[2] },
                        ];
                    }
                    let use_persp = !cam.ortho
                        && corners3.iter().all(|&p| cam.depth_mm(p) > 1.0)
                        && ring3.iter().all(|&p| cam.depth_mm(p) > 1.0);
                    let project_pt = |p: [f64; 3]| -> [f64; 2] {
                        let dx = p[0] - cam.eye_mm[0];
                        let dy = p[1] - cam.eye_mm[1];
                        let dz = p[2] - cam.eye_mm[2];
                        let u = dx * cam.right[0] + dy * cam.right[1] + dz * cam.right[2];
                        let v = dx * cam.up[0] + dy * cam.up[1] + dz * cam.up[2];
                        if use_persp {
                            let d = dx * cam.forward[0] + dy * cam.forward[1] + dz * cam.forward[2];
                            [u / d, v / d]
                        } else {
                            [u, v]
                        }
                    };
                    let (mut tu0, mut tv0) = (f64::INFINITY, f64::INFINITY);
                    let (mut tu1, mut tv1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
                    for &c in &corners3 {
                        let [u, v] = project_pt(c);
                        tu0 = tu0.min(u);
                        tv0 = tv0.min(v);
                        tu1 = tu1.max(u);
                        tv1 = tv1.max(v);
                    }
                    let (mut su0, mut sv0) = (f64::INFINITY, f64::INFINITY);
                    let (mut su1, mut sv1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
                    for &p in &ring3 {
                        let [u, v] = project_pt(p);
                        su0 = su0.min(u);
                        sv0 = sv0.min(v);
                        su1 = su1.max(u);
                        sv1 = sv1.max(v);
                    }
                    let pad = if use_persp { 0.002 } else { 0.5 };
                    if su0 <= tu1 + pad && su1 + pad >= tu0 && sv0 <= tv1 + pad && sv1 + pad >= tv0 {
                        hits = true;
                        break;
                    }
                    continue;
                }
            }
            let pl = s.plane.unwrap_or_else(|| SketchPlane {
                origin: [0.0, 0.0, 0.0],
                u: [1.0, 0.0, 0.0],
                v: [0.0, 1.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            });
            let (mut tu0, mut tv0, mut tw0) = (f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let (mut tu1, mut tv1, mut tw1) = (f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
            for i in 0..8 {
                let c = [
                    if i & 1 == 0 { part.min_mm[0] } else { part.max_mm[0] },
                    if i & 2 == 0 { part.min_mm[1] } else { part.max_mm[1] },
                    if i & 4 == 0 { part.min_mm[2] } else { part.max_mm[2] },
                ];
                let d = [c[0] - pl.origin[0], c[1] - pl.origin[1], c[2] - pl.origin[2]];
                let u = d[0] * pl.u[0] + d[1] * pl.u[1] + d[2] * pl.u[2];
                let v = d[0] * pl.v[0] + d[1] * pl.v[1] + d[2] * pl.v[2];
                let w = d[0] * pl.normal[0] + d[1] * pl.normal[1] + d[2] * pl.normal[2];
                tu0 = tu0.min(u);
                tv0 = tv0.min(v);
                tw0 = tw0.min(w);
                tu1 = tu1.max(u);
                tv1 = tv1.max(v);
                tw1 = tw1.max(w);
            }
            let ring = curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, 8);
            if ring.is_empty() {
                continue;
            }
            let (mut su0, mut sv0) = (f64::INFINITY, f64::INFINITY);
            let (mut su1, mut sv1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
            for p in &ring {
                su0 = su0.min(p[0]);
                sv0 = sv0.min(p[1]);
                su1 = su1.max(p[0]);
                sv1 = sv1.max(p[1]);
            }
            let pad = 0.5;
            if su0 <= tu1 + pad && su1 + pad >= tu0 && sv0 <= tv1 + pad && sv1 + pad >= tv0 {
                // An oversized closed shape that completely surrounds the target's UV bounds cuts
                // along its plane, so require the plane to actually intersect the solid's W span.
                let surrounds_uv = s.closed
                    && s.text.is_none()
                    && su0 < tu0 - pad
                    && su1 > tu1 + pad
                    && sv0 < tv0 - pad
                    && sv1 > tv1 + pad;
                if !surrounds_uv || (tw0 < s.z - 0.05 && tw1 > s.z + 0.05) {
                    hits = true;
                    break;
                }
            }
        }
        if hits && !out.contains(&part.object) {
            out.push(part.object.clone());
        }
    }
    out
}

/// True when the current selection is ready to slice a 3D object immediately (either a 3D target is
/// selected alongside the drawing object(s), or a drawing object overlaps at least one 3D part).
pub fn slice_ready(state: &AppState) -> bool {
    let sel = selected(state);
    if sel.is_empty() {
        return false;
    }
    !selected_slice_targets(state).is_empty() || !overlapping_slice_targets(state, &sel).is_empty()
}

/// Keys of selected drawing curves/shapes eligible as cutters: `d.selected` when non-empty,
/// falling back to the unique source splines of any selected overlapping segment(s).
pub fn selected_cutter_keys(state: &AppState) -> Vec<Key> {
    let d = draft();
    let direct: Vec<Key> = d.selected.iter().filter(|k| find(state, k).is_some()).cloned().collect();
    if !direct.is_empty() {
        return direct;
    }
    if d.selected_segments.is_empty() {
        return Vec::new();
    }
    let arr = arrangement(state);
    let mut out = Vec::new();
    for &seg_id in &d.selected_segments {
        if let Some(seg) = arr.segment(seg_id) {
            for k in &seg.source_splines {
                if find(state, k).is_some() && !out.contains(k) {
                    out.push(k.clone());
                }
            }
        }
    }
    out
}

/// Execute a pending `slice_pick` cut against the chosen 3D `targets` using `pane`'s camera
/// projection and exit pick mode.
pub fn execute_slice_pick_targets_in_pane(
    cx: &mut Cx,
    state: &AppState,
    pane: PaneId,
    targets: Vec<String>,
) -> bool {
    if !is_slice_picking() || targets.is_empty() {
        return false;
    }
    let splines: Vec<(String, String)> = selected_cutter_keys(state);
    if splines.is_empty() {
        cancel_slice_pick(cx);
        return false;
    }
    let camera = SliceCamera::from_camera(state.view.camera(pane));
    cx.action(PartAction::SketchSlice { splines, targets, camera });
    cancel_slice_pick(cx);
    true
}

/// Execute a pending `slice_pick` cut against the chosen 3D `targets` using the active 3D
/// viewport's camera projection and exit pick mode.
pub fn execute_slice_pick_targets(cx: &mut Cx, state: &AppState, targets: Vec<String>) -> bool {
    execute_slice_pick_targets_in_pane(cx, state, state.view.active_plate(), targets)
}

/// Enter interactive slice/cut target-picking mode for the currently selected drawing object(s).
pub fn start_slice_pick(cx: &mut Cx, state: &AppState) -> bool {
    if !editing(state) {
        return false;
    }
    let cutters = selected_cutter_keys(state);
    if cutters.is_empty() {
        return false;
    }
    let has_3d = state.plate.parts.iter().any(|p| !p.hidden && !p.insert && !p.is_board());
    if !has_3d {
        cx.action(ShellAction::Notice {
            view: NoticeView::Plate,
            text: "Add a 3D object first, then press B to cut it with the selected line.".into(),
        });
        return false;
    }
    edit(cx, |d| {
        if d.selected.is_empty() {
            d.selected = cutters.clone();
            d.selected_segments.clear();
        }
        d.slice_pick = true;
        d.slice_hover = None;
        d.project_pick = false;
        d.project_hover = None;
        d.sweep_pick = None;
        d.sweep_hover = None;
        d.change = None;
        d.grip = None;
        d.lift = None;
        d.hover_widget = None;
    });
    cx.action(ShellAction::Notice {
        view: NoticeView::Plate,
        text: "Cut: click a 3D object to cut · Esc to cancel".into(),
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport), ids!(model_ui)]);
    true
}

pub fn cancel_slice_pick(cx: &mut Cx) {
    let had = session::with(|s| {
        let h = s.sketch.slice_pick || s.sketch.slice_hover.is_some();
        s.sketch.slice_pick = false;
        s.sketch.slice_hover = None;
        h
    });
    if had {
        cx.set_cursor(MouseCursor::Default);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
}

pub fn is_slice_picking() -> bool {
    session::with(|s| s.sketch.slice_pick)
}

/// Trigger Slice for the currently selected drawing object(s):
/// - If 1+ 3D objects are already selected alongside the spline(s), slice them immediately.
/// - Else if exactly 1 visible 3D object overlaps the selected spline(s), slice it immediately.
/// - Otherwise enter interactive 3D object pick mode (`slice_pick`).
pub fn trigger_slice(cx: &mut Cx, state: &AppState) -> bool {
    if is_slice_picking() {
        cancel_slice_pick(cx);
        return true;
    }
    let sel = selected(state);
    if sel.is_empty() {
        return false;
    }
    let splines: Vec<(String, String)> = sel.iter().map(|s| (s.instance.clone(), s.name.clone())).collect();
    let explicit = selected_slice_targets(state);
    let camera = SliceCamera::from_camera(state.view.camera(state.view.active_plate()));
    if !explicit.is_empty() {
        cancel_slice_pick(cx);
        cancel_project_pick(cx);
        cx.action(PartAction::SketchSlice { splines, targets: explicit, camera });
        return true;
    }
    let candidates = overlapping_slice_targets(state, &sel);
    if candidates.len() == 1 {
        cancel_slice_pick(cx);
        cancel_project_pick(cx);
        cx.action(PartAction::SketchSlice { splines, targets: candidates, camera });
        return true;
    }
    start_slice_pick(cx, state)
}

/// Enter interactive Sweep rail-picking mode with `profile` as the cross-section profile.
pub fn start_sweep_pick(cx: &mut Cx, state: &AppState) -> bool {
    if !editing(state) {
        return false;
    }
    let sel = selected(state);
    let Some(prof) = sel.iter().find(|s| s.closed && s.text.is_none() && s.points.len() >= 3) else {
        return false;
    };
    let prof_key = key(prof);
    edit(cx, |d| {
        d.sweep_pick = Some(prof_key);
        d.sweep_hover = None;
        d.project_pick = false;
        d.project_hover = None;
        d.slice_pick = false;
        d.slice_hover = None;
        d.change = None;
        d.grip = None;
        d.lift = None;
        d.hover_widget = None;
    });
    cx.action(ShellAction::Notice {
        view: NoticeView::Plate,
        text: "Sweep: click a curve or shape to sweep along · Esc to cancel".into(),
    });
    true
}

pub fn cancel_sweep_pick(cx: &mut Cx) {
    let had = session::with(|s| {
        let h = s.sketch.sweep_pick.is_some() || s.sketch.sweep_hover.is_some();
        s.sketch.sweep_pick = None;
        s.sketch.sweep_hover = None;
        h
    });
    if had {
        cx.set_cursor(MouseCursor::Default);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
}

pub fn is_sweep_picking() -> bool {
    session::with(|s| s.sketch.sweep_pick.is_some())
}

fn emit_sweep_pair(cx: &mut Cx, profile: &Key, rail: &Key) {
    if profile.0 == rail.0 {
        cx.action(PartAction::SketchMake {
            instance: profile.0.clone(),
            make: SketchMake::Sweep { profile: profile.1.clone(), path: rail.1.clone() },
        });
    } else {
        cx.action(PartAction::SketchSweep {
            profile: profile.clone(),
            path: rail.clone(),
        });
    }
}

/// Trigger Sweep for the currently selected drawing object(s):
/// - If already picking a rail, cancels rail-picking mode.
/// - If 2 compatible shapes/splines are selected (one closed profile + one open, closed, or
///   projected rail), sweeps immediately.
/// - If 1 closed shape/spline is selected, enters interactive rail-picking mode (`sweep_pick`)
///   so the user can click any open, closed, or projected curve as the sweep rail.
pub fn trigger_sweep(cx: &mut Cx, state: &AppState) -> bool {
    if is_sweep_picking() {
        cancel_sweep_pick(cx);
        return true;
    }
    let sel = selected(state);
    if sel.len() == 2 {
        let a = sel[0];
        let b = sel[1];
        if a.text.is_some() || b.text.is_some() {
            return false;
        }
        let pair = match (a.closed, b.closed) {
            (true, false) if a.points.len() >= 3 && b.points.len() >= 2 => Some((a, b)),
            (false, true) if b.points.len() >= 3 && a.points.len() >= 2 => Some((b, a)),
            (true, true) if a.points.len() >= 3 && b.points.len() >= 3 => {
                // When one closed shape is projected onto a 3D surface and the other is not,
                // treat the 2D shape as the cross-section profile and the draped 3D curve as the rail.
                if a.project.is_some() && b.project.is_none() {
                    Some((b, a))
                } else {
                    Some((a, b))
                }
            }
            _ => None,
        };
        if let Some((prof, rail)) = pair {
            cancel_sweep_pick(cx);
            cancel_project_pick(cx);
            cancel_slice_pick(cx);
            emit_sweep_pair(cx, &key(prof), &key(rail));
            return true;
        }
        return false;
    }
    if sel.len() == 1 && sel[0].closed && sel[0].text.is_none() && sel[0].points.len() >= 3 {
        return start_sweep_pick(cx, state);
    }
    false
}

pub fn set_project_conformal(cx: &mut Cx, conformal: bool) {
    edit(cx, |d| {
        d.project_conformal = conformal;
    });
}

/// Remove the 3D surface projection from all selected projected splines (one undo step per sketch).
pub fn unproject_selected(cx: &mut Cx, state: &AppState) -> bool {
    let mut by_sketch: Vec<(String, Vec<String>)> = Vec::new();
    for s in selected(state) {
        if s.project.is_none() {
            continue;
        }
        match by_sketch.iter_mut().find(|(i, _)| *i == s.instance) {
            Some((_, list)) => list.push(s.name.clone()),
            None => by_sketch.push((s.instance.clone(), vec![s.name.clone()])),
        }
    }
    if by_sketch.is_empty() {
        return false;
    }
    for (instance, splines) in by_sketch {
        cx.action(PartAction::SketchUnproject { instance, splines });
    }
    cancel_project_pick(cx);
    true
}

/// Screen travel per mm along `plane`'s normal from `c` at offset `z`.
fn per_up_on(state: &AppState, rect: Rect, pane: PaneId, plane: Option<SketchPlane>, c: [f64; 2], z: f64) -> Option<DVec2> {
    let (a, b) = (screen_on(state, rect, pane, plane, c, z)?, screen_on(state, rect, pane, plane, c, z + 1.0)?);
    Some(if (b - a).length() < 0.3 { dvec2(0.0, -2.0) } else { b - a })
}

/// True when an existing solid already rises *above* spline `s` (an `Extrude` or `Wall`
/// rooted on `s`, or a `Loft` that includes `s` below a higher-Z section). When false on a
/// closed spline (including the converted top spline of a `Loft`), a fresh upward extrusion can
/// be chained directly from `s`.
pub fn has_solid_above(state: &AppState, s: &SketchSpline) -> bool {
    state.plate.sketch_solids.iter().any(|(i, _, m)| {
        if *i != s.instance {
            return false;
        }
        match m {
            SketchMake::Extrude { of, .. } | SketchMake::Wall { of, .. } => *of == s.name,
            SketchMake::Loft { of, .. } => {
                of.iter().any(|n| n == &s.name)
                    && of.iter().any(|other| {
                        other != &s.name
                            && state.plate.sketches.iter().any(|sp| {
                                sp.instance == s.instance && sp.name == *other && sp.z > s.z + 1e-6
                            })
                    })
            }
            _ => false,
        }
    })
}

/// True when `lift_arrow` should present a fresh upward extrusion stub on `s` (either a standalone
/// closed spline/composed region with no solid yet, or a selected closed top spline of a `Loft`
/// ready to chain another extrusion upward).
fn can_chain_extrude(
    state: &AppState,
    d: &SketchDraft,
    s: &SketchSpline,
    made: &Option<(String, SketchMake)>,
) -> bool {
    match made {
        None => true,
        Some((_, SketchMake::Loft { wall: None, .. })) => {
            d.selected.len() == 1 && s.closed && s.points.len() >= 3 && !has_solid_above(state, s)
        }
        _ => false,
    }
}

/// The extrusion, sheet, wall, or loft standing on spline `s`, if one does: its solid's name and
/// how it is made. Prioritizes an `Extrude`/`Wall` rooted directly on `s` (e.g. a chained
/// extrusion rising from a loft's top spline) over a `Loft` ending below `s`.
pub fn extrusion_of(state: &AppState, s: &SketchSpline) -> Option<(String, SketchMake)> {
    state.plate.sketch_solids.iter()
        .find(|(i, _, m)| {
            *i == s.instance && matches!(m, SketchMake::Extrude { of, .. } | SketchMake::Wall { of, .. } if *of == s.name)
        })
        .or_else(|| {
            state.plate.sketch_solids.iter().find(|(i, _, m)| {
                *i == s.instance
                    && matches!(m, SketchMake::Loft { of, .. } if of.iter().any(|n| n == &s.name)
                        && of.iter().any(|other| other != &s.name && state.plate.sketches.iter().any(|sp| sp.instance == s.instance && sp.name == *other && sp.z > s.z + 1e-6)))
            })
        })
        .or_else(|| {
            state.plate.sketch_solids.iter().find(|(i, _, m)| {
                *i == s.instance && matches!(m, SketchMake::Loft { of, .. } if of.iter().any(|n| n == &s.name))
            })
        })
        .map(|(_, n, m)| (n.clone(), m.clone()))
}

/// How high an extrusion, a sheet or a wall stands.
pub fn height_of(m: &SketchMake) -> Option<f64> {
    match m {
        SketchMake::Extrude { height, .. } | SketchMake::ExtrudeRegion { height, .. } | SketchMake::Wall { height, .. } => Some(*height),
        _ => None,
    }
}

/// `m` standing `h` mm high.
pub fn with_height(m: &SketchMake, h: f64) -> SketchMake {
    let mut m = m.clone();
    if let SketchMake::Extrude { height, .. } | SketchMake::ExtrudeRegion { height, .. } | SketchMake::Wall { height, .. } = &mut m {
        *height = h;
    }
    m
}

/// The `SketchMake::Lathe` solid built from spline `s`, if any.
pub fn lathe_of(state: &AppState, s: &SketchSpline) -> Option<(String, SketchMake)> {
    state.plate.sketch_solids.iter()
        .find(|(i, _, m)| *i == s.instance && matches!(m, SketchMake::Lathe { of, .. } if *of == s.name))
        .map(|(_, n, m)| (n.clone(), m.clone()))
}

/// The active open Lathe (selected spline or selected 3D Lathe part) eligible for the
/// wall-thickness drag handle.
pub fn lathe_target(state: &AppState, d: &SketchDraft) -> Option<(SketchSpline, String, SketchMake)> {
    if !editing(state) || d.change.is_some() || d.grip.is_some() || (active(state) && (!d.points.is_empty() || d.anchor.is_some())) {
        return None;
    }
    if !d.selected.is_empty() {
        let sel = selected(state);
        let [s] = sel.as_slice() else { return None };
        if s.closed || s.points.len() < 2 {
            return None;
        }
        let (solid, make) = lathe_of(state, s)?;
        return Some(((*s).clone(), solid, make));
    }
    let (s, solid, make) = selected_part_extrusion(state)?;
    if matches!(make, SketchMake::Lathe { .. }) && !s.closed && s.points.len() >= 2 {
        Some((s.into_owned(), solid, make))
    } else {
        None
    }
}

/// Screen-space geometry of an open Lathe's wall-thickness drag handle beside its defining spline.
pub fn lathe_wall_knob(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<LatheWallKnob> {
    let (s, _, make) = lathe_target(state, d)?;
    let base_wall = lathe_wall_of(&make)?;
    let wall = d.lift.as_ref().and_then(|l| l.lathe_wall).unwrap_or(base_wall);
    let mut pts = curve_with_handles(&s.points, &s.handles, s.smooth, false, 8);
    pts.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4);
    if pts.len() < 2 {
        return None;
    }
    if pts[0][1] > pts[pts.len() - 1][1] {
        pts.reverse();
    }
    let (min_u, max_u) = pts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])));
    let mirrored = s.plane.is_some() && max_u <= 1e-4;
    let side_sign = if mirrored { -1.0 } else { 1.0 };
    let axis_u = if s.plane.is_some() && (min_u >= -1e-4 || max_u <= 1e-4) { 0.0 } else { min_u };
    // Arc-length midpoint along the spline curve.
    let mut lengths = Vec::with_capacity(pts.len());
    lengths.push(0.0_f64);
    for w in pts.windows(2) {
        let prev = *lengths.last().unwrap();
        lengths.push(prev + (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]));
    }
    let half_len = lengths.last().copied().unwrap_or(0.0) * 0.5;
    let mid = lengths.iter().position(|&l| l >= half_len).unwrap_or(pts.len() / 2).min(pts.len() - 1);
    let anchor = pts[mid];
    let normal_at = |i: usize| -> [f64; 2] {
        let tv = if i == 0 {
            [pts[1][0] - pts[0][0], pts[1][1] - pts[0][1]]
        } else if i + 1 >= pts.len() {
            [pts[pts.len() - 1][0] - pts[pts.len() - 2][0], pts[pts.len() - 1][1] - pts[pts.len() - 2][1]]
        } else {
            [pts[i + 1][0] - pts[i - 1][0], pts[i + 1][1] - pts[i - 1][1]]
        };
        let l = tv[0].hypot(tv[1]);
        if l > 1e-9 { [side_sign * tv[1] / l, -side_sign * tv[0] / l] } else { [side_sign, 0.0] }
    };
    let normal_2d = normal_at(mid);
    let r_mid = (anchor[0] - axis_u).abs();
    let r_min = pts
        .iter()
        .enumerate()
        .filter(|&(i, p)| !((i == 0 || i + 1 == pts.len()) && (p[0] - axis_u).abs() <= 1e-4))
        .map(|(_, p)| (p[0] - axis_u).abs())
        .fold(f64::MAX, f64::min);
    let max_inward = if r_min.is_finite() { (r_min.min(r_mid) - 0.3).clamp(0.4, 50.0) } else { 0.4 };
    let rim = screen_on(state, rect, pane, s.plane, anchor, s.z)?;
    let step_sc = screen_on(state, rect, pane, s.plane, [anchor[0] + normal_2d[0], anchor[1] + normal_2d[1]], s.z)?;
    let raw_dir = step_sc - rim;
    let dir = if raw_dir.length() > 1e-4 { raw_dir.normalize() } else { dvec2(1.0, 0.0) };
    let at = if wall.abs() >= 0.05 {
        let wall_pt = [anchor[0] + normal_2d[0] * wall, anchor[1] + normal_2d[1] * wall];
        let wall_sc = screen_on(state, rect, pane, s.plane, wall_pt, s.z)?;
        let v = wall_sc - rim;
        if v.length() < 18.0 { rim + dir * (wall.signum() * 18.0) } else { wall_sc }
    } else {
        rim + dir * 22.0
    };
    let mut preview_curve = Vec::new();
    let mut preview_caps = Vec::new();
    if wall.abs() >= 0.05 {
        let start_ax = (pts[0][0] - axis_u).abs() <= 1e-4;
        let end_ax = (pts[pts.len() - 1][0] - axis_u).abs() <= 1e-4;
        let off_pts: Vec<[f64; 2]> = (0..pts.len())
            .map(|i| {
                let n = normal_at(i);
                let mut q = [pts[i][0] + n[0] * wall, pts[i][1] + n[1] * wall];
                if (i == 0 && start_ax) || (i + 1 == pts.len() && end_ax) {
                    q[0] = axis_u;
                } else if !mirrored && q[0] < axis_u + 0.25 {
                    q[0] = axis_u + 0.25;
                } else if mirrored && q[0] > axis_u - 0.25 {
                    q[0] = axis_u - 0.25;
                }
                q
            })
            .collect();
        preview_curve = off_pts.iter().filter_map(|p| screen_on(state, rect, pane, s.plane, *p, s.z)).collect();
        if let (Some(a0), Some(b0)) = (
            screen_on(state, rect, pane, s.plane, pts[0], s.z),
            screen_on(state, rect, pane, s.plane, off_pts[0], s.z),
        ) {
            preview_caps.push((a0, b0));
        }
        let li = pts.len() - 1;
        if let (Some(a1), Some(b1)) = (
            screen_on(state, rect, pane, s.plane, pts[li], s.z),
            screen_on(state, rect, pane, s.plane, off_pts[li], s.z),
        ) {
            preview_caps.push((a1, b1));
        }
    }
    Some(LatheWallKnob { at, rim, dir, anchor, normal_2d, max_inward, plane: s.plane, z: s.z, wall, preview_curve, preview_caps })
}

/// Find the 3D plate object whose surface hosts closed spline `s` (drawn directly on one of its
/// faces). Checks remembered `d.surface_hosts` first, then probes placed 3D parts behind `-normal`
/// at the spline's centre so auto-boolean works seamlessly after reload or undo/redo as well.
pub fn surface_host_of(state: &AppState, d: &SketchDraft, s: &SketchSpline) -> Option<String> {
    if !s.closed || s.points.len() < 3 || s.project.is_some() {
        return None;
    }
    let c3 = s.point_3d(centre(&s.points), 0.0);
    let n3 = s.plane_frame().normal;
    let back = [c3[0] - n3[0] * 0.6, c3[1] - n3[1] * 0.6, c3[2] - n3[2] * 0.6];
    let has_mesh = !state.scene.elements.is_empty();
    let is_own_solid = |p: &PlatePart| -> bool {
        if p.script != s.instance {
            return false;
        }
        state.plate.sketch_solids.iter().any(|(inst, solid, make)| {
            inst == &s.instance && solid == &p.name && spline_of(make) == Some(s.name.as_str())
        })
    };
    let aabb_face_match = |p: &PlatePart| -> bool {
        if p.hidden || is_own_solid(p) {
            return false;
        }
        let near_box = (0..3).all(|k| c3[k] >= p.min_mm[k] - 1.5 && c3[k] <= p.max_mm[k] + 1.5);
        let back_in = (0..3).all(|k| back[k] >= p.min_mm[k] - 0.15 && back[k] <= p.max_mm[k] + 0.15);
        if !near_box || !back_in {
            return false;
        }
        // Verify c3 sits close to the surface (not deep inside the solid's bulk).
        let front = [c3[0] + n3[0] * 0.6, c3[1] + n3[1] * 0.6, c3[2] + n3[2] * 0.6];
        let front_out = (0..3).any(|k| front[k] < p.min_mm[k] + 0.05 || front[k] > p.max_mm[k] - 0.05);
        front_out
    };
    let ray_matches = |p: &PlatePart| -> bool {
        if p.hidden || is_own_solid(p) {
            return false;
        }
        let Some(el) = p.element else {
            return aabb_face_match(p);
        };
        if !has_mesh || state.scene.batches.is_empty() || !state.scene.elements.iter().any(|e| e.id == el) {
            return aabb_face_match(p);
        }
        let orig = vec3(
            ((c3[0] + n3[0] * 0.5) / 1000.0) as f32,
            ((c3[1] + n3[1] * 0.5) / 1000.0) as f32,
            ((c3[2] + n3[2] * 0.5) / 1000.0) as f32,
        );
        let ray = Ray::new(orig, vec3(-n3[0] as f32, -n3[1] as f32, -n3[2] as f32));
        if let Some(hit) = state.scene.bvh.raycast(&state.scene.batches, &ray, &|id| id == el) {
            let dot_n = hit.normal.x as f64 * n3[0] + hit.normal.y as f64 * n3[1] + hit.normal.z as f64 * n3[2];
            if hit.t <= 0.0025 && dot_n > 0.65 {
                return true;
            }
        }
        false
    };
    if let Some(host_obj) = d.surface_hosts.get(&key(s)) {
        if let Some(p) = state.plate.parts.iter().find(|p| &p.object == host_obj) {
            let perimeter_match = s
                .points
                .iter()
                .step_by((s.points.len() / 8).max(1))
                .any(|&pt| point_on_part_surface(state, s, pt, p));
            if aabb_face_match(p) || ray_matches(p) || perimeter_match {
                return Some(host_obj.clone());
            }
        }
    }
    for p in &state.plate.parts {
        if ray_matches(p) {
            return Some(p.object.clone());
        }
    }
    None
}

fn point_on_part_surface(state: &AppState, s: &SketchSpline, pt_2d: [f64; 2], p: &PlatePart) -> bool {
    if p.hidden {
        return false;
    }
    if p.script == s.instance
        && state.plate.sketch_solids.iter().any(|(inst, solid, make)| {
            inst == &s.instance && solid == &p.name && spline_of(make) == Some(s.name.as_str())
        })
    {
        return false;
    }
    let c3 = s.point_3d(pt_2d, 0.0);
    let n3 = s.plane_frame().normal;
    let back = [c3[0] - n3[0] * 0.6, c3[1] - n3[1] * 0.6, c3[2] - n3[2] * 0.6];
    let aabb_face_match = || -> bool {
        let near_box = (0..3).all(|k| c3[k] >= p.min_mm[k] - 1.5 && c3[k] <= p.max_mm[k] + 1.5);
        let back_in = (0..3).all(|k| back[k] >= p.min_mm[k] - 0.15 && back[k] <= p.max_mm[k] + 0.15);
        if !near_box || !back_in {
            return false;
        }
        let front = [c3[0] + n3[0] * 0.6, c3[1] + n3[1] * 0.6, c3[2] + n3[2] * 0.6];
        (0..3).any(|k| front[k] < p.min_mm[k] + 0.05 || front[k] > p.max_mm[k] - 0.05)
    };
    let Some(el) = p.element else {
        return aabb_face_match();
    };
    if state.scene.elements.is_empty() || state.scene.batches.is_empty() || !state.scene.elements.iter().any(|e| e.id == el) {
        return aabb_face_match();
    }
    let orig = vec3(
        ((c3[0] + n3[0] * 0.5) / 1000.0) as f32,
        ((c3[1] + n3[1] * 0.5) / 1000.0) as f32,
        ((c3[2] + n3[2] * 0.5) / 1000.0) as f32,
    );
    let ray = Ray::new(orig, vec3(-n3[0] as f32, -n3[1] as f32, -n3[2] as f32));
    if let Some(hit) = state.scene.bvh.raycast(&state.scene.batches, &ray, &|id| id == el) {
        let dot_n = hit.normal.x as f64 * n3[0] + hit.normal.y as f64 * n3[1] + hit.normal.z as f64 * n3[2];
        if hit.t <= 0.0025 && dot_n > 0.65 {
            return true;
        }
    }
    false
}

/// Find the shared 3D surface host object when all splines in `splines` are closed shapes lying
/// on the same 3D solid's surface (allowing edge-overhanging shapes whose perimeter touches the
/// same surface).
fn batch_surface_host(
    state: &AppState,
    d: &SketchDraft,
    splines: &[std::borrow::Cow<'_, SketchSpline>],
) -> Option<String> {
    if splines.is_empty() || !splines.iter().all(|s| s.closed && s.points.len() >= 3 && s.project.is_none()) {
        return None;
    }
    let hosts: Vec<Option<String>> = splines.iter().map(|s| surface_host_of(state, d, s)).collect();
    let target = hosts.iter().find_map(|h| h.clone())?;
    if hosts.iter().any(|h| h.as_ref().is_some_and(|t| t != &target)) {
        return None;
    }
    let part = state.plate.parts.iter().find(|p| p.object == target)?;
    for (s, h) in splines.iter().zip(hosts.iter()) {
        if h.is_some() {
            continue;
        }
        let touches = s.points.iter().any(|&pt| point_on_part_surface(state, s, pt, part));
        if !touches {
            return None;
        }
    }
    Some(target)
}

/// Find the shared 3D surface host for the current selection (single closed spline or batch of
/// multi-selected closed splines on the same surface).
pub fn selected_surface_host(state: &AppState, d: &SketchDraft) -> Option<String> {
    if let [k] = d.selected.as_slice() {
        return find(state, k).and_then(|s| surface_host_of(state, d, s));
    }
    let batch = batch_extrude_splines(state, d)?;
    batch_surface_host(state, d, &batch)
}

/// `SketchMake::Wall` or wall-backed `SketchMake::Loft` with its thickness, outward direction,
/// and flat-sheet state updated.
pub fn with_wall_state(m: &SketchMake, thickness: f64, outward: bool, is_sheet: bool) -> SketchMake {
    let mut m = m.clone();
    match &mut m {
        SketchMake::Wall { thickness: t, outward: o, sheet, .. } => {
            *t = thickness;
            *o = outward;
            *sheet = is_sheet;
        }
        SketchMake::Loft { wall: Some(w), .. } => {
            w.thickness = thickness;
            w.outward = outward;
            w.sheet = is_sheet;
        }
        _ => {}
    }
    m
}

/// `SketchMake::Wall` with its thickness and outward direction updated (and converted to a solid
/// `sheet: false`).
pub fn with_wall_thickness(m: &SketchMake, thickness: f64, outward: bool) -> SketchMake {
    with_wall_state(m, thickness, outward, false)
}

/// Apply inline `WallParams` (`Height`, signed `Thickness`) values onto `make`.
pub fn wall_make_from_dim(make: &SketchMake, input: &DimInput) -> SketchMake {
    let mut next = make.clone();
    if let SketchMake::Wall { height, thickness, outward, sheet, .. } = &mut next {
        let raw_h = input.value(0).clamp(-400.0, 400.0);
        *height = if raw_h.abs() < 0.2 {
            0.2 * if raw_h < 0.0 || (raw_h == 0.0 && *height < 0.0) { -1.0 } else { 1.0 }
        } else {
            (raw_h * 10.0).round() / 10.0
        };
        let raw_t = input.value(1).clamp(-100.0, 100.0);
        if raw_t.abs() < 0.2 {
            *sheet = true;
        } else {
            *sheet = false;
            *outward = raw_t >= 0.0;
            *thickness = ((raw_t.abs() * 10.0).round() / 10.0).clamp(0.4, 100.0);
        }
    }
    next
}

/// The active flat Sheet or Wall (`SketchMake::Wall` or wall-backed `SketchMake::Loft`) eligible
/// for the perpendicular thickness extrude drag handle (selected via its spline or 3D part).
pub fn sheet_target(state: &AppState, d: &SketchDraft) -> Option<(SketchSpline, String, SketchMake)> {
    if !editing(state) || d.change.is_some() || d.grip.is_some() || (active(state) && (!d.points.is_empty() || d.anchor.is_some())) {
        return None;
    }
    let is_sheet_or_wall = |m: &SketchMake| matches!(m, SketchMake::Wall { .. } | SketchMake::Loft { wall: Some(_), .. });
    if let [k] = d.selected.as_slice() {
        let s = find(state, k)?;
        let (solid, make) = extrusion_of(state, s)?;
        if is_sheet_or_wall(&make) {
            let pose = crate::tools::transform::solid_live_pose(state, &s.instance, &solid);
            if pose != crate::model::state::POSE_IDENTITY {
                return Some((
                    crate::tools::transform::spline_posed(s, &pose),
                    solid,
                    crate::tools::transform::make_posed(&make, &pose),
                ));
            }
            return Some((s.clone(), solid, make));
        }
        return None;
    }
    if d.selected.is_empty() {
        let (s, solid, make) = selected_part_extrusion(state)?;
        if is_sheet_or_wall(&make) {
            return Some((s.into_owned(), solid, make));
        }
    }
    None
}

/// Screen-space geometry of a flat Sheet (or Wall)'s perpendicular thickness extrude handle.
pub fn sheet_thickness_knob(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<SheetThicknessKnob> {
    let (s, _, make) = sheet_target(state, d)?;
    let (base_s, top_s, height, base_t, base_out, base_sheet, taper) = match &make {
        SketchMake::Wall { height, thickness, outward, sheet, taper, .. } => {
            (s.clone(), None, *height, *thickness, *outward, *sheet, *taper)
        }
        SketchMake::Loft { of, wall: Some(w), .. } => {
            let (lo, hi) = loft_ends(state, &s.instance, of)?;
            let h = hi.z - lo.z;
            (lo, Some(hi), h, w.thickness, w.outward, w.sheet, [1.0, 1.0])
        }
        _ => return None,
    };
    let s = base_s;
    let dim_make = d.dim_entry.as_ref().and_then(|e| {
        matches!(e.mode, SketchDimMode::WallParams { .. }).then(|| wall_make_from_dim(&make, &e.input))
    });
    let (h, thickness, outward, is_sheet) = if let Some(SketchMake::Wall { height: dh, thickness: dt, outward: dout, sheet: dsh, .. }) = dim_make {
        (dh, dt, dout, dsh)
    } else {
        let h = d.lift.as_ref()
            .filter(|l| l.sheet_thickness.is_none() && l.taper.is_none() && l.twist.is_none() && l.bevel.is_none())
            .map_or(height, |l| l.height);
        let (t, out, sh) = d.lift.as_ref().and_then(|l| l.sheet_thickness).unwrap_or((base_t, base_out, base_sheet));
        (h, t, out, sh)
    };
    let dragging = d.lift.as_ref().is_some_and(|l| l.sheet_thickness.is_some());
    let z_mid = s.z + h * 0.5;
    let mut pts = curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, 8);
    pts.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4);
    if pts.len() < 2 {
        return None;
    }
    let top_pts_opt: Option<Vec<[f64; 2]>> = top_s.as_ref().and_then(|hi| {
        let mut raw = curve_with_handles(&hi.points, &hi.handles, hi.smooth, hi.closed, 8);
        raw.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4);
        if raw.len() < 2 {
            return None;
        }
        // Resample `raw` to match `pts.len()` for clean 1-to-1 interpolation between bottom & top.
        let n = pts.len();
        let seg = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
        let mut lens = Vec::with_capacity(raw.len());
        lens.push(0.0);
        for w in raw.windows(2) {
            lens.push(*lens.last().unwrap() + seg(w[0], w[1]));
        }
        let total = *lens.last().unwrap();
        let mut out = Vec::with_capacity(n);
        if total <= 1e-6 {
            out.resize(n, raw[0]);
        } else {
            let mut j = 0usize;
            for k in 0..n {
                let want = total * (k as f64 / (n - 1).max(1) as f64);
                while j + 2 < raw.len() && lens[j + 1] < want {
                    j += 1;
                }
                let span = (lens[j + 1] - lens[j]).max(1e-9);
                let u = ((want - lens[j]) / span).clamp(0.0, 1.0);
                out.push([
                    raw[j][0] + (raw[j + 1][0] - raw[j][0]) * u,
                    raw[j][1] + (raw[j + 1][1] - raw[j][1]) * u,
                ]);
            }
        }
        if !s.closed {
            let same = seg(pts[0], out[0]) + seg(*pts.last().unwrap(), *out.last().unwrap());
            let opp = seg(pts[0], *out.last().unwrap()) + seg(*pts.last().unwrap(), out[0]);
            if opp < same {
                out.reverse();
            }
        }
        Some(out)
    });
    let c = centre(&s.points);
    let mid = if s.closed {
        pts.iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a[0].total_cmp(&b[0]))
            .map(|(i, _)| i)
            .unwrap_or(0)
    } else {
        let mut lengths = Vec::with_capacity(pts.len());
        lengths.push(0.0_f64);
        for w in pts.windows(2) {
            lengths.push(*lengths.last().unwrap() + (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]));
        }
        let half = lengths.last().copied().unwrap_or(0.0) * 0.5;
        lengths.iter().position(|&l| l >= half).unwrap_or(pts.len() / 2).min(pts.len() - 1)
    };
    let normal_of = |line: &[[f64; 2]], c_ref: [f64; 2], i: usize| -> [f64; 2] {
        let tv = if s.closed {
            let prev = line[(i + line.len() - 1) % line.len()];
            let next = line[(i + 1) % line.len()];
            [next[0] - prev[0], next[1] - prev[1]]
        } else if i == 0 {
            [line[1][0] - line[0][0], line[1][1] - line[0][1]]
        } else if i + 1 >= line.len() {
            [line[line.len() - 1][0] - line[line.len() - 2][0], line[line.len() - 1][1] - line[line.len() - 2][1]]
        } else {
            [line[i + 1][0] - line[i - 1][0], line[i + 1][1] - line[i - 1][1]]
        };
        let l = tv[0].hypot(tv[1]);
        let mut n = if l > 1e-9 { [tv[1] / l, -tv[0] / l] } else { [1.0, 0.0] };
        if s.closed {
            let radial = [line[i][0] - c_ref[0], line[i][1] - c_ref[1]];
            if n[0] * radial[0] + n[1] * radial[1] < 0.0 {
                n = [-n[0], -n[1]];
            }
        }
        n
    };
    let normal_at = |i: usize| normal_of(&pts, c, i);
    let anchor = if let Some(ref tp) = top_pts_opt {
        [(pts[mid][0] + tp[mid][0]) * 0.5, (pts[mid][1] + tp[mid][1]) * 0.5]
    } else {
        pts[mid]
    };
    let normal_2d = normal_at(mid);
    let anchor_3d = if let (Some(ref hi), Some(ref tp)) = (&top_s, &top_pts_opt) {
        let a = s.point_3d(pts[mid], 0.0);
        let b = hi.point_3d(tp[mid], 0.0);
        [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5]
    } else {
        s.point_3d(anchor, h * 0.5)
    };
    let frame = s.plane_frame();
    let n3_raw = [
        frame.u[0] * normal_2d[0] + frame.v[0] * normal_2d[1],
        frame.u[1] * normal_2d[0] + frame.v[1] * normal_2d[1],
        frame.u[2] * normal_2d[0] + frame.v[2] * normal_2d[1],
    ];
    let n3_len = (n3_raw[0] * n3_raw[0] + n3_raw[1] * n3_raw[1] + n3_raw[2] * n3_raw[2]).sqrt().max(1e-9);
    let normal_3d = [n3_raw[0] / n3_len, n3_raw[1] / n3_len, n3_raw[2] / n3_len];
    let rim = screen_3d(state, rect, pane, anchor_3d)?;
    let step_sc = screen_3d(
        state,
        rect,
        pane,
        [anchor_3d[0] + normal_3d[0], anchor_3d[1] + normal_3d[1], anchor_3d[2] + normal_3d[2]],
    )?;
    let raw_dir = step_sc - rim;
    let dir = if raw_dir.length() > 1e-4 { raw_dir.normalize() } else { dvec2(1.0, 0.0) };
    let sign = if outward { 1.0 } else { -1.0 };
    let shown_t = if is_sheet { 0.0 } else { thickness };
    let at = if shown_t >= 0.05 {
        let wall_3d = [
            anchor_3d[0] + normal_3d[0] * sign * shown_t,
            anchor_3d[1] + normal_3d[1] * sign * shown_t,
            anchor_3d[2] + normal_3d[2] * sign * shown_t,
        ];
        let wall_sc = screen_3d(state, rect, pane, wall_3d)?;
        let v = wall_sc - rim;
        if v.length() < 20.0 { rim + dir * (sign * 20.0) } else { wall_sc }
    } else {
        rim + dir * 24.0
    };
    let mut preview_curve = Vec::new();
    let mut preview_bottom = Vec::new();
    let mut preview_top = Vec::new();
    let mut preview_caps = Vec::new();
    let mut preview_struts = Vec::new();
    if shown_t >= 0.05 && (dragging || dim_make.is_some()) {
        let off_pts: Vec<[f64; 2]> = (0..pts.len())
            .map(|i| {
                let n = normal_at(i);
                [pts[i][0] + n[0] * sign * shown_t, pts[i][1] + n[1] * sign * shown_t]
            })
            .collect();
        if let (Some(ref hi), Some(ref tp)) = (&top_s, &top_pts_opt) {
            let c_top = centre(&hi.points);
            let off_top: Vec<[f64; 2]> = (0..tp.len())
                .map(|i| {
                    let n = normal_of(tp, c_top, i);
                    [tp[i][0] + n[0] * sign * shown_t, tp[i][1] + n[1] * sign * shown_t]
                })
                .collect();
            preview_bottom = off_pts.iter().filter_map(|&p| screen_3d(state, rect, pane, s.point_3d(p, 0.0))).collect();
            preview_top = off_top.iter().filter_map(|&p| screen_3d(state, rect, pane, hi.point_3d(p, 0.0))).collect();
            preview_curve = off_pts
                .iter()
                .zip(&off_top)
                .filter_map(|(&a, &b)| {
                    let pa = s.point_3d(a, 0.0);
                    let pb = hi.point_3d(b, 0.0);
                    screen_3d(state, rect, pane, [(pa[0] + pb[0]) * 0.5, (pa[1] + pb[1]) * 0.5, (pa[2] + pb[2]) * 0.5])
                })
                .collect();
            if s.closed {
                for poly in [&mut preview_curve, &mut preview_bottom, &mut preview_top] {
                    if poly.len() >= 2 {
                        let first = poly[0];
                        poly.push(first);
                    }
                }
            } else {
                let last = pts.len() - 1;
                for (orig_3d, off_3d) in [
                    (s.point_3d(pts[0], 0.0), s.point_3d(off_pts[0], 0.0)),
                    (hi.point_3d(tp[0], 0.0), hi.point_3d(off_top[0], 0.0)),
                    (s.point_3d(pts[last], 0.0), s.point_3d(off_pts[last], 0.0)),
                    (hi.point_3d(tp[last], 0.0), hi.point_3d(off_top[last], 0.0)),
                ] {
                    if let (Some(a), Some(b)) = (screen_3d(state, rect, pane, orig_3d), screen_3d(state, rect, pane, off_3d)) {
                        preview_caps.push((a, b));
                    }
                }
            }
            let stride = (off_pts.len() / 6).max(1);
            for i in (0..off_pts.len()).step_by(stride) {
                if let (Some(a), Some(b)) = (
                    screen_3d(state, rect, pane, s.point_3d(off_pts[i], 0.0)),
                    screen_3d(state, rect, pane, hi.point_3d(off_top[i], 0.0)),
                ) {
                    preview_struts.push((a, b));
                }
            }
            if !s.closed {
                let last = off_pts.len() - 1;
                if last % stride != 0 {
                    if let (Some(a), Some(b)) = (
                        screen_3d(state, rect, pane, s.point_3d(off_pts[last], 0.0)),
                        screen_3d(state, rect, pane, hi.point_3d(off_top[last], 0.0)),
                    ) {
                        preview_struts.push((a, b));
                    }
                }
            }
        } else {
            let top_taper = |p: [f64; 2]| [c[0] + (p[0] - c[0]) * taper[0], c[1] + (p[1] - c[1]) * taper[1]];
            let mid_taper = |p: [f64; 2]| {
                let mx = 0.5 + 0.5 * taper[0];
                let my = 0.5 + 0.5 * taper[1];
                [c[0] + (p[0] - c[0]) * mx, c[1] + (p[1] - c[1]) * my]
            };
            let z_bot = s.z;
            let z_top = s.z + h;
            preview_curve = off_pts.iter().filter_map(|&p| screen_on(state, rect, pane, s.plane, mid_taper(p), z_mid)).collect();
            preview_bottom = off_pts.iter().filter_map(|&p| screen_on(state, rect, pane, s.plane, p, z_bot)).collect();
            preview_top = off_pts.iter().filter_map(|&p| screen_on(state, rect, pane, s.plane, top_taper(p), z_top)).collect();
            if s.closed {
                for poly in [&mut preview_curve, &mut preview_bottom, &mut preview_top] {
                    if poly.len() >= 2 {
                        let first = poly[0];
                        poly.push(first);
                    }
                }
            } else {
                let last = pts.len() - 1;
                for (orig, off, z) in [
                    (pts[0], off_pts[0], z_bot),
                    (top_taper(pts[0]), top_taper(off_pts[0]), z_top),
                    (pts[last], off_pts[last], z_bot),
                    (top_taper(pts[last]), top_taper(off_pts[last]), z_top),
                ] {
                    if let (Some(a), Some(b)) = (
                        screen_on(state, rect, pane, s.plane, orig, z),
                        screen_on(state, rect, pane, s.plane, off, z),
                    ) {
                        preview_caps.push((a, b));
                    }
                }
            }
            let stride = (off_pts.len() / 6).max(1);
            for i in (0..off_pts.len()).step_by(stride) {
                if let (Some(a), Some(b)) = (
                    screen_on(state, rect, pane, s.plane, off_pts[i], z_bot),
                    screen_on(state, rect, pane, s.plane, top_taper(off_pts[i]), z_top),
                ) {
                    preview_struts.push((a, b));
                }
            }
            if !s.closed {
                let last = off_pts.len() - 1;
                if last % stride != 0 {
                    if let (Some(a), Some(b)) = (
                        screen_on(state, rect, pane, s.plane, off_pts[last], z_bot),
                        screen_on(state, rect, pane, s.plane, top_taper(off_pts[last]), z_top),
                    ) {
                        preview_struts.push((a, b));
                    }
                }
            }
        }
    } else if shown_t >= 0.05 {
        let off_pts: Vec<[f64; 2]> = (0..pts.len())
            .map(|i| {
                let n = normal_at(i);
                [pts[i][0] + n[0] * sign * shown_t, pts[i][1] + n[1] * sign * shown_t]
            })
            .collect();
        if let (Some(ref hi), Some(ref tp)) = (&top_s, &top_pts_opt) {
            let c_top = centre(&hi.points);
            let off_top: Vec<[f64; 2]> = (0..tp.len())
                .map(|i| {
                    let n = normal_of(tp, c_top, i);
                    [tp[i][0] + n[0] * sign * shown_t, tp[i][1] + n[1] * sign * shown_t]
                })
                .collect();
            preview_curve = off_pts
                .iter()
                .zip(&off_top)
                .filter_map(|(&a, &b)| {
                    let pa = s.point_3d(a, 0.0);
                    let pb = hi.point_3d(b, 0.0);
                    screen_3d(state, rect, pane, [(pa[0] + pb[0]) * 0.5, (pa[1] + pb[1]) * 0.5, (pa[2] + pb[2]) * 0.5])
                })
                .collect();
        } else {
            preview_curve = off_pts.iter().filter_map(|&p| screen_on(state, rect, pane, s.plane, p, z_mid)).collect();
        }
        if s.closed && preview_curve.len() >= 2 {
            let first = preview_curve[0];
            preview_curve.push(first);
        }
    }
    Some(SheetThicknessKnob {
        at,
        rim,
        dir,
        anchor,
        normal_2d,
        anchor_3d,
        normal_3d,
        plane: s.plane,
        z_mid,
        thickness: shown_t,
        outward,
        is_sheet,
        preview_curve,
        preview_bottom,
        preview_top,
        preview_caps,
        preview_struts,
    })
}

/// Clickable top-cap handle for a closed flat Sheet (`Make::Wall { sheet: true }` or closed
/// `Make::Loft { wall: Some(LoftWall { sheet: true, .. }) }`), replacing the contextual toolbar's
/// "Fill solid" button with a direct 3D handle.
pub fn sheet_fill_knob(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<SheetFillKnob> {
    if d.lift.is_some() {
        return None;
    }
    let (s, solid, make) = sheet_target(state, d)?;
    let (top_sp, top_z, taper, filled_make) = match make {
        SketchMake::Wall { of, height, sheet: true, taper, .. } => {
            let filled = SketchMake::Extrude {
                of,
                height,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper,
                twist: 0.0,
            };
            let tz = s.z + height;
            (s, tz, taper, filled)
        }
        SketchMake::Loft { of, top, bottom, top_chamfer, bottom_chamfer, wall: Some(w) } if w.sheet => {
            let (_, hi) = loft_ends(state, &s.instance, &of)?;
            let tz = hi.z;
            let filled = SketchMake::Loft { of, top, bottom, top_chamfer, bottom_chamfer, wall: None };
            (hi, tz, [1.0, 1.0], filled)
        }
        _ => return None,
    };
    if !top_sp.closed || top_sp.points.len() < 3 {
        return None;
    }
    let c = centre(&top_sp.points);
    let pts = curve_with_handles(&top_sp.points, &top_sp.handles, top_sp.smooth, true, 8);
    let mut top_loop: Vec<DVec2> = pts
        .iter()
        .filter_map(|p| {
            let q = [c[0] + (p[0] - c[0]) * taper[0], c[1] + (p[1] - c[1]) * taper[1]];
            screen_on(state, rect, pane, top_sp.plane, q, top_z)
        })
        .collect();
    if top_loop.len() < 3 {
        return None;
    }
    let first = top_loop[0];
    top_loop.push(first);
    let reach = x_reach_on_outline(&top_sp, c, 1.0);
    let tip = screen_on(state, rect, pane, top_sp.plane, c, top_z)?;
    let raw_at = screen_on(state, rect, pane, top_sp.plane, [c[0] - reach * 0.45 * taper[0], c[1]], top_z)?;
    let at = if (raw_at - tip).length() < 28.0 {
        tip + dvec2(-32.0, -10.0)
    } else {
        raw_at
    };
    Some(SheetFillKnob { at, top_loop, instance: top_sp.instance, solid, filled_make })
}

/// The height arrow of the selected spline's extrusion, multi-selected batch, or composed region:
/// its foot and its tip on screen, and the height. None while something else changes.
/// Screen-space offset from the move widget's origin to the center of the rectangle formed by its
/// two planar axis arrows (`+U` red and `+V` green), keeping the extrusion arrow clear of the
/// normal (`+N` blue) axis movement arrow.
fn axis_rect_center_offset(per: [DVec2; 3]) -> DVec2 {
    let max_len = per.iter().map(|w| w.length()).fold(0.0, f64::max);
    if max_len <= 1e-6 {
        return dvec2(0.0, 0.0);
    }
    let arm = |v: DVec2| {
        if v.length() > 1e-6 && v.length() / max_len > 0.15 {
            v.normalize() * ARM
        } else {
            dvec2(0.0, 0.0)
        }
    };
    (arm(per[0]) + arm(per[1])) * 0.5
}

pub fn lift_arrow(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<(DVec2, DVec2, f64)> {
    if let Some(batch) = batch_extrude_splines(state, d) {
        let n = batch.len() as f64;
        let mut foot_3d = [0.0; 3];
        for s in &batch {
            let c3 = s.point_3d(centroid(&s.points), 0.0);
            foot_3d[0] += c3[0] / n;
            foot_3d[1] += c3[1] / n;
            foot_3d[2] += c3[2] / n;
        }
        let frame = batch[0].plane_frame();
        let normal = frame.normal;
        let raw_foot = screen_3d(state, rect, pane, foot_3d)?;
        let up = per_axis_3d(state, rect, pane, foot_3d, normal)?;
        let offset = match (
            per_axis_3d(state, rect, pane, foot_3d, frame.u),
            per_axis_3d(state, rect, pane, foot_3d, frame.v),
        ) {
            (Some(u), Some(v)) => axis_rect_center_offset([u, v, up]),
            _ => dvec2(0.0, 0.0),
        };
        let foot = raw_foot + offset;
        let h = d.lift.as_ref().filter(|l| l.fresh).map_or(0.0, |l| l.height);
        let up_dir = up / up.length().max(1e-9);
        let tip = if h.abs() < 1e-4 {
            foot + up_dir * STUB
        } else {
            let raw = foot + up * h;
            if (raw - foot).length() < 14.0 { foot + up_dir * (h.signum() * 14.0) } else { raw }
        };
        return Some((foot, tip, h));
    }
    let (s, made) = lift_target(state, d)?;
    let fresh = can_chain_extrude(state, d, &s, &made);
    // Projected closed spline: anchor the outward Extrude arrow directly on the draped 3D surface!
    if fresh && s.project.is_some() {
        if let Some(pc) = project_spline_live(state, &s) {
            let outward = [-pc.dir[0], -pc.dir[1], -pc.dir[2]];
            let foot = screen_3d(state, rect, pane, pc.center)?;
            let h = d.lift.as_ref().filter(|l| l.fresh).map_or(0.0, |l| l.height);
            let up = per_axis_3d(state, rect, pane, pc.center, outward)?;
            let up_dir = up / up.length().max(1e-9);
            let tip = if h.abs() < 1e-4 {
                foot + up_dir * STUB
            } else {
                let raw = foot + up * h;
                if (raw - foot).length() < 14.0 { foot + up_dir * (h.signum() * 14.0) } else { raw }
            };
            return Some((foot, tip, h));
        }
    }
    let c = match &made {
        Some((_, SketchMake::ExtrudeRegion { outer, holes, .. })) => sketch_regions::interior_anchor(outer, holes),
        None if d.selected.is_empty() => composed_selection(state, d)
            .composed_regions()
            .first()
            .map_or_else(|| centroid(&s.points), |r| r.anchor),
        _ => centroid(&s.points),
    };
    let raw_foot = screen_on(state, rect, pane, s.plane, c, s.z)?;
    let offset = per_mm_on(state, rect, pane, s.plane, c, s.z)
        .map(axis_rect_center_offset)
        .unwrap_or_else(|| dvec2(0.0, 0.0));
    let foot = raw_foot + offset;
    if fresh {
        // A fill, open spline, or converted top loft spline ready to push up OR down into a
        // fresh/chained extrusion (or flat sheet for open splines): a stub up while idle, then
        // extending along signed height `h` during drag.
        let h = d.lift.as_ref().filter(|l| l.fresh).map_or(0.0, |l| l.height);
        let up = per_up_on(state, rect, pane, s.plane, c, s.z)?;
        let up_dir = up / up.length().max(1e-9);
        let tip = if h.abs() < 1e-4 {
            foot + up_dir * STUB
        } else {
            let raw = foot + up * h;
            if (raw - foot).length() < 14.0 { foot + up_dir * (h.signum() * 14.0) } else { raw }
        };
        return Some((foot, tip, h));
    }
    let (_, make) = made?;
    let base_h = height_of(&make)?;
    let dim_h = d.dim_entry.as_ref().and_then(|e| {
        if let SketchDimMode::WallParams { make: ref wm, .. } = e.mode {
            height_of(&wall_make_from_dim(wm, &e.input))
        } else {
            None
        }
    });
    let h = dim_h.unwrap_or_else(|| {
        d.lift.as_ref()
            .filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none() && l.sheet_thickness.is_none())
            .map_or(base_h, |l| l.height)
    });
    let top = screen_on(state, rect, pane, s.plane, c, s.z + h)? + offset;
    // (seen straight down the tip is on the foot: it stands off along sign(h))
    let tip = if (top - foot).length() < 12.0 { foot + dvec2(0.0, if h < 0.0 { STUB } else { -STUB }) } else { top };
    Some((foot, tip, h))
}

/// The taper knob of the one selected spline's extrusion: anchored right on the top end shape's
/// rim (rotated by current `twist` and scaled by `taper`), with its outward radial screen unit
/// vector for the double-arrow scale gizmo.
pub fn taper_knob(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<TaperKnob> {
    let (s, Some((_, make))) = lift_target(state, d)? else { return None };
    if s.text.is_some() {
        return None;
    }
    let c = centre(&s.points);
    let reach = x_reach_on_outline(&s, c, 1.0);
    let held = d.lift.as_ref();
    let h = held.filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height_of(&make)?, |l| l.height);
    let t = held.and_then(|l| l.taper).map_or_else(|| taper_of(&make), |td| Some(td.xy))?;
    let tw = held.and_then(|l| l.twist).map(|(_, deg)| deg).or_else(|| twist_of(&make)).unwrap_or(0.0);
    let top = s.z + h;
    let rim_pt = transform_2d_xy([c[0] + reach, c[1]], c, t, tw);
    let raw = screen_on(state, rect, pane, s.plane, rim_pt, top)?;
    // (seen straight down the knob sits on the height arrow's tip: it stands off to the side)
    let tip = screen_on(state, rect, pane, s.plane, c, top)?;
    let at = if (raw - tip).length() < 16.0 { tip + dvec2(24.0, 0.0) } else { raw };
    let delta = at - tip;
    let dir = if delta.length() > 1e-4 { delta / delta.length() } else { dvec2(1.0, 0.0) };
    Some(TaperKnob { at, dir, center: c, plane: s.plane, reach, top, taper: t, twist: tw })
}

/// The top end rotation (twist) ring and draggable knob on the top plane (`z + height`) of an
/// active extrusion, orthogonal to the taper scale knob (`+90° + twist`).
pub fn twist_knob(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<TwistKnob> {
    let (s, Some((_, make))) = lift_target(state, d)? else { return None };
    if s.text.is_some() {
        return None;
    }
    let base_tw = twist_of(&make)?;
    let base_t = taper_of(&make)?;
    let c = centre(&s.points);
    let reach = x_reach_on_outline(&s, c, 1.0);
    let held = d.lift.as_ref();
    let h = held.filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height_of(&make)?, |l| l.height);
    let t = held.and_then(|l| l.taper).map_or(base_t, |td| td.xy);
    let tw = held.and_then(|l| l.twist).map(|(_, deg)| deg).unwrap_or(base_tw);
    let top = s.z + h;
    let center_screen = screen_on(state, rect, pane, s.plane, c, top)?;
    let per = per_mm_on(state, rect, pane, s.plane, c, top)?;
    let px_per_mm = ((per[0].length() + per[1].length()) * 0.5).max(1e-4);
    let ring_r = (reach * t[0].min(t[1]) * 0.65).max(26.0 / px_per_mm);
    let ring: Vec<DVec2> = (0..=48)
        .filter_map(|i| {
            let a = i as f64 / 48.0 * std::f64::consts::TAU;
            screen_on(state, rect, pane, s.plane, [c[0] + ring_r * a.cos(), c[1] + ring_r * a.sin()], top)
        })
        .collect();
    let handle_ang = (tw + 90.0).to_radians();
    let at = screen_on(state, rect, pane, s.plane, [c[0] + ring_r * handle_ang.cos(), c[1] + ring_r * handle_ang.sin()], top)?;
    Some(TwistKnob { at, center_screen, ring, center: c, plane: s.plane, top, twist: tw })
}

/// Screen-space outline of the extruded shape at its top end (`z + height`), transformed by live
/// `taper` and `twist` so the user sees the end shape directly and watches it scale and rotate.
pub fn end_shape_overlay(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<EndShapeOverlay> {
    let (s, Some((solid, make))) = lift_target(state, d)? else { return None };
    if s.text.is_some() {
        return None;
    }
    let base_tw = twist_of(&make)?;
    let base_t = taper_of(&make)?;
    let held = d.lift.as_ref();
    let h = held.filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height_of(&make)?, |l| l.height);
    let t = held.and_then(|l| l.taper).map_or(base_t, |td| td.xy);
    let tw = held.and_then(|l| l.twist).map(|(_, deg)| deg).unwrap_or(base_tw);
    let c = centre(&s.points);
    let top_z = s.z + h;
    let can_to_spline = match &make {
        SketchMake::Extrude { .. } => true,
        SketchMake::ExtrudeRegion { holes, .. } => holes.is_empty(),
        _ => false,
    };
    let selected = d.selected_end.as_ref().is_some_and(|(i, n)| *i == s.instance && *n == solid);

    let mut loops = Vec::new();
    let mut guides = Vec::new();
    let mut push_ring = |ring: &[[f64; 2]], want_guides: bool| {
        let top_pts: Vec<DVec2> = ring
            .iter()
            .filter_map(|p| screen_on(state, rect, pane, s.plane, transform_2d_xy(*p, c, t, tw), top_z))
            .collect();
        if top_pts.len() >= 2 {
            loops.push(top_pts);
        }
        if want_guides {
            let step = (ring.len() / 8).max(1);
            for p in ring.iter().step_by(step) {
                if let (Some(a), Some(b)) = (
                    screen_on(state, rect, pane, s.plane, *p, s.z),
                    screen_on(state, rect, pane, s.plane, transform_2d_xy(*p, c, t, tw), top_z),
                ) {
                    guides.push((a, b));
                }
            }
        }
    };
    let want_guides = held.is_some_and(|l| l.taper.is_some() || l.twist.is_some());
    match &make {
        SketchMake::Extrude { .. } => {
            let ring = curve_with_handles(&s.points, &s.handles, s.smooth, true, PER);
            push_ring(&ring, want_guides);
        }
        SketchMake::ExtrudeRegion { outer, holes, .. } => {
            push_ring(outer, want_guides);
            for hole in holes {
                push_ring(hole, false);
            }
        }
        _ => return None,
    }
    if loops.is_empty() {
        return None;
    }
    Some(EndShapeOverlay {
        instance: s.instance.clone(),
        solid,
        can_to_spline,
        selected,
        loops,
        guides,
        center: c,
        top_z,
        taper: t,
        twist: tw,
    })
}

impl Default for SketchDraft {
    fn default() -> Self {
        Self {
            points: Vec::new(), z: 0.0, hover: None, smooth: true,
            shape: None, sides: 6, spiral_turns: 3.0, spiral_cw: false, spiral_height: 0.0, spiral_stage2: None,
            circle_mode: CircleMode::Center, arc_mode: ArcMode::ThreePoint,
            rect_mode: RectMode::Corner, poly_mode: PolyMode::Inscribed,
            shape_points: Vec::new(), tangent_refs: Vec::new(), hover_tangent: None, hover_tangent_plane: None, arc_sweep_hint: None,
            text_mode: false,
            text_value: "Text".into(),
            text_size: 16.0,
            text_mono: false,
            text_font: makepad_csg_graph::font::BUILTIN_SANS.into(),
            text_style: "SemiBold".into(),
            text_weight: 600,
            text_italic: false,
            text_spacing: 0.0,
            text_line_height: 1.4,
            text_align: 1,
            text_kerning: true,
            text_uppercase: false,
            anchor: None, sketch: None,
            selected: Vec::new(), picked: None, picked_points: Vec::new(), change: None, grip: None, lift: None,
            fills: Vec::new(), selected_regions: Vec::new(), selected_segments: Vec::new(), selected_end: None,
            hover_region: None, hover_segment: None, snap: true, shift_held: false, alt_held: false, ctrl_held: false, insert_vertex_mode: false, hover_insert: None, snapped: None, grab_by: None, hover_widget: None,
            hover_close: false, hover_surface: None, draw_plane: None, draw_z: None,
            draw_on_surface: false, draw_surface_target: None, surface_hosts: std::collections::HashMap::new(),
            draw_label: "Floor", secondary_down: None,
            project_pick: false, project_hover: None, project_conformal: true,
            slice_pick: false, slice_hover: None,
            sweep_pick: None, sweep_hover: None,
            dim_entry: None,
            offset_op: None,
            bridge_op: None,
            edge_loop_op: None,
            face_inset_op: None,
            modal_click_swallow: false,
            pending_inset_splines: Vec::new(),
            inset_extrude_focus: false,
            center_press: None,
            text_edit: None,
        }
    }
}

/// Cached 2D planar arrangement of all overlapping sketch shapes/splines in `state`.
pub fn arrangement(state: &AppState) -> Arc<Arrangement> {
    sketch_regions::cached_arrangement(&state.plate.sketches)
}

/// Resolve the active overlapping region or line-segment selection into composed geometry.
pub fn composed_selection(state: &AppState, d: &SketchDraft) -> ComposedSelection {
    if d.selected_regions.is_empty() && d.selected_segments.is_empty() {
        return ComposedSelection::None;
    }
    let arr = arrangement(state);
    if !d.selected_regions.is_empty() {
        let valid: Vec<RegionId> = d.selected_regions.iter().copied().filter(|id| arr.region(*id).is_some()).collect();
        if valid.is_empty() {
            return ComposedSelection::None;
        }
        let regions = arr.compose_regions(&valid);
        return ComposedSelection::Regions { count: valid.len(), regions };
    }
    let valid: Vec<SegId> = d.selected_segments.iter().copied().filter(|id| arr.segment(*id).is_some()).collect();
    if valid.is_empty() {
        return ComposedSelection::None;
    }
    match arr.compose_segments(&valid) {
        SegmentCompose::Empty => ComposedSelection::None,
        SegmentCompose::Open { z, open_ends } => ComposedSelection::SegmentsOpen { z, open_ends, count: valid.len() },
        SegmentCompose::Closed(regions) => ComposedSelection::SegmentsClosed { regions, count: valid.len() },
    }
}

/// World-space (metres) bounding box of the currently selected 2D sketch vertices, splines,
/// inline-edited text, or overlapping regions/segments — used by viewport framing (`.`) and orbit.
pub fn selected_bounds_world(state: &AppState) -> Option<Aabb> {
    let d = draft();
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    fn push(lo: &mut [f64; 3], hi: &mut [f64; 3], p: [f64; 3]) {
        if p.iter().all(|v| v.is_finite()) {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    if let Some(te) = &d.text_edit {
        for pt in te.current.bounding_box_points() {
            push(&mut lo, &mut hi, te.base.point_3d(pt, 0.0));
        }
    }
    if lo[0] > hi[0] && !d.picked_points.is_empty() {
        if let Some(s) = d.picked.as_ref().and_then(|k| find(state, k)) {
            for &idx in &d.picked_points {
                if let Some(&pt) = s.points.get(idx) {
                    push(&mut lo, &mut hi, s.point_3d(pt, 0.0));
                }
            }
        }
    }
    if lo[0] > hi[0] && !d.selected.is_empty() {
        for s in selected_or_pending_inset(state) {
            for &pt in &s.points {
                push(&mut lo, &mut hi, s.point_3d(pt, 0.0));
            }
        }
    }
    if lo[0] > hi[0] && (!d.selected_regions.is_empty() || !d.selected_segments.is_empty()) {
        match composed_selection(state, &d) {
            ComposedSelection::Regions { regions, .. }
            | ComposedSelection::SegmentsClosed { regions, .. } => {
                for r in &regions {
                    for p in &r.outer {
                        push(&mut lo, &mut hi, [p[0], p[1], r.z]);
                    }
                }
            }
            ComposedSelection::SegmentsOpen { z, open_ends, .. } => {
                for p in open_ends {
                    push(&mut lo, &mut hi, [p[0], p[1], z]);
                }
            }
            ComposedSelection::None => {}
        }
    }
    if lo[0] <= hi[0] {
        Some(Aabb {
            min: vec3((lo[0] * 0.001) as f32, (lo[1] * 0.001) as f32, (lo[2] * 0.001) as f32),
            max: vec3((hi[0] * 0.001) as f32, (hi[1] * 0.001) as f32, (hi[2] * 0.001) as f32),
        })
    } else {
        None
    }
}

/// World-space (metres) centre of the currently selected 2D sketch vertices, splines, or
/// overlapping regions/segments — used by viewport navigation to orbit around the selection.
pub fn selected_pivot_world(state: &AppState) -> Option<Vec3f> {
    selected_bounds_world(state).map(|b| aabb_center(&b))
}

/// Clear all 2D sketch selections (whole splines, overlapping fill regions, and line segments).
pub fn clear_selection(cx: &mut Cx) {
    let had = session::with(|s| {
        let d = &mut s.sketch;
        let wall_dim = matches!(d.dim_entry, Some(SketchDimEntry { mode: SketchDimMode::WallParams { .. }, .. }));
        let had = !d.selected.is_empty()
            || !d.fills.is_empty()
            || !d.selected_regions.is_empty()
            || !d.selected_segments.is_empty()
            || d.selected_end.is_some()
            || d.picked.is_some()
            || !d.picked_points.is_empty()
            || d.slice_pick
            || d.slice_hover.is_some()
            || d.sweep_pick.is_some()
            || d.sweep_hover.is_some()
            || d.offset_op.is_some()
            || d.bridge_op.is_some()
            || d.edge_loop_op.is_some()
            || d.face_inset_op.is_some()
            || d.center_press.is_some()
            || d.insert_vertex_mode
            || wall_dim;
        if had {
            d.center_press = None;
            d.selected.clear();
            d.fills.clear();
            d.inset_extrude_focus = false;
            d.selected_regions.clear();
            d.offset_op = None;
            d.bridge_op = None;
            d.edge_loop_op = None;
            d.face_inset_op = None;
            d.modal_click_swallow = false;
            d.pending_inset_splines.clear();
            d.inset_extrude_focus = false;
            d.insert_vertex_mode = false;
            d.hover_insert = None;
            d.selected_segments.clear();
            d.selected_end = None;
            d.picked = None;
            d.picked_points.clear();
            d.slice_pick = false;
            d.slice_hover = None;
            d.sweep_pick = None;
            d.sweep_hover = None;
            if wall_dim {
                d.dim_entry = None;
            }
        }
        had
    });
    if had {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
}

/// Collect base splines whose 3D solid is already in `picked_parts` so selecting a 3D extrusion
/// or revolved/lofted/swept solid doesn't redundantly dual-select its underlying 2D sketch spline.
fn covered_splines(state: &AppState, picked_parts: &[ElementId]) -> std::collections::HashSet<(String, String)> {
    let mut covered: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    for &el in picked_parts {
        if let Some(i) = state.plate.part_of(el) {
            let p = &state.plate.parts[i];
            if let Some((inst, _, make)) = state.plate.sketch_solids.iter().find(|(inst, name, _)| *inst == p.script && *name == p.name) {
                match make {
                    SketchMake::Extrude { of, .. } | SketchMake::Lathe { of, .. } => {
                        covered.insert((inst.clone(), of.clone()));
                    }
                    SketchMake::Wall { of, rim, .. } => {
                        covered.insert((inst.clone(), of.clone()));
                        if !rim.is_empty() {
                            covered.insert((inst.clone(), rim.clone()));
                        }
                    }
                    SketchMake::Loft { of, .. } => {
                        for n in of {
                            covered.insert((inst.clone(), n.clone()));
                        }
                    }
                    SketchMake::Sweep { profile, path } => {
                        covered.insert((inst.clone(), profile.clone()));
                        covered.insert((inst.clone(), path.clone()));
                    }
                    SketchMake::ExtrudeRegion { .. } => {}
                }
            }
        }
    }
    covered
}

/// Every selectable 2D sketch spline/shape/polyline on the plate (omitting base splines whose
/// resulting 3D solids are already selected in `picked_parts`), used by Select All (`Cmd/Ctrl+A`).
pub fn all_selectable(state: &AppState, picked_parts: &[ElementId]) -> Vec<Key> {
    if !editing(state) || state.plate.sketches.is_empty() {
        return Vec::new();
    }
    let covered = covered_splines(state, picked_parts);
    state
        .plate
        .sketches
        .iter()
        .map(key)
        .filter(|k| !covered.contains(k))
        .collect()
}

/// The 2D sketch splines/shapes/polylines completely encompassed by a screen-space marquee from
/// `from` to `to` (regardless of drag direction), omitting base splines whose extruded 3D solids
/// are already selected in `picked_parts`.
pub fn marquee_pick(
    state: &AppState,
    pane: PaneId,
    rect: Rect,
    from: DVec2,
    to: DVec2,
    picked_parts: &[ElementId],
) -> Vec<Key> {
    if !editing(state) || state.plate.sketches.is_empty() {
        return Vec::new();
    }
    let lo = dvec2(from.x.min(to.x), from.y.min(to.y));
    let hi = dvec2(from.x.max(to.x), from.y.max(to.y));
    let covered = covered_splines(state, picked_parts);

    let mut out = Vec::new();
    for s in &state.plate.sketches {
        let k = key(s);
        if covered.contains(&k) {
            continue;
        }
        let ring = spline_curve_3d(s, PER);
        if ring.is_empty() {
            continue;
        }
        let mut sl = dvec2(f64::MAX, f64::MAX);
        let mut sh = dvec2(f64::MIN, f64::MIN);
        let mut seen = true;
        for p in &ring {
            match screen_3d(state, rect, pane, *p) {
                Some(pt) => {
                    sl = dvec2(sl.x.min(pt.x), sl.y.min(pt.y));
                    sh = dvec2(sh.x.max(pt.x), sh.y.max(pt.y));
                }
                None => {
                    seen = false;
                    break;
                }
            }
        }
        if !seen {
            continue;
        }
        let inside = sl.x >= lo.x && sl.y >= lo.y && sh.x <= hi.x && sh.y <= hi.y;
        if inside {
            out.push(k);
        }
    }
    out
}

/// Apply the 2D sketch spline/shape keys picked by a marquee drag (`additive` adds to existing
/// selection; non-additive replaces it).
pub fn apply_marquee(cx: &mut Cx, state: &AppState, keys: Vec<Key>, additive: bool) {
    edit(cx, |d| {
        if !additive {
            d.selected.clear();
            d.fills.clear();
        }
        d.selected_regions.clear();
        d.selected_segments.clear();
        d.picked = None;
        d.picked_points.clear();
        for k in keys {
            if !d.selected.contains(&k) {
                d.selected.push(k.clone());
            }
            let closed = find(state, &k).is_some_and(|s| s.closed && s.points.len() >= 3);
            if closed && !d.fills.contains(&k) {
                d.fills.push(k.clone());
            }
            d.sketch = Some(k.0);
        }
    });
}

/// Whether any 2D spline, overlapping fill region, line segment, or extruded top end shape is selected.
pub fn has_any_selection(state: &AppState) -> bool {
    let d = draft();
    !selected(state).is_empty()
        || !composed_selection(state, &d).is_none()
        || selected_end_extrusion(state, &d).is_some()
}

/// A shape's handles: a rectangle's corners (0..4: -x-y, +x-y, +x+y, -x+y) and its rounding, a
/// round shape's radius, a star's inner radius, and an arc's start and end endpoints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    Corner(u8),
    Rounding,
    Radius,
    RadiusX,
    Inner,
    ArcStart,
    ArcEnd,
    Height,
}

/// A shape's handles where they are (plate mm on its plane).
pub fn grips(shape: &SketchShape) -> Vec<(Grip, [f64; 2])> {
    let (s, c) = shape.turn.to_radians().sin_cos();
    let place = |p: [f64; 2]| [shape.center[0] + p[0] * c - p[1] * s, shape.center[1] + p[0] * s + p[1] * c];
    let up = std::f64::consts::FRAC_PI_2;
    match shape.kind {
        ShapeKind::Rect => {
            let (hw, hh) = (shape.size[0].abs() * 0.5, shape.size[1].abs() * 0.5);
            let r = shape.corner.clamp(0.0, hw.min(hh));
            let mut out: Vec<(Grip, [f64; 2])> = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]].iter().enumerate().map(|(i, p)| (Grip::Corner(i as u8), place(*p))).collect();
            // the rounding: on the top edge where the corner's arc begins (at the corner while square)
            out.push((Grip::Rounding, place([hw - r.max(hw.min(hh) * 0.15), hh])));
            out
        }
        ShapeKind::Circle => {
            let (rx, ry) = shape.radii();
            if shape.is_circular() {
                vec![(Grip::Radius, place([0.0, ry]))]
            } else {
                vec![(Grip::Radius, place([0.0, ry])), (Grip::RadiusX, place([rx, 0.0]))]
            }
        }
        ShapeKind::Arc => {
            let r = shape.size[0].abs().max(0.5);
            let a0 = shape.turn.to_radians();
            let am = (shape.turn + shape.size[1] * 0.5).to_radians();
            let a1 = (shape.turn + shape.size[1]).to_radians();
            vec![
                (Grip::ArcStart, [shape.center[0] + r * a0.cos(), shape.center[1] + r * a0.sin()]),
                (Grip::Radius, [shape.center[0] + r * am.cos(), shape.center[1] + r * am.sin()]),
                (Grip::ArcEnd, [shape.center[0] + r * a1.cos(), shape.center[1] + r * a1.sin()]),
            ]
        }
        ShapeKind::Polygon => {
            let (rx, ry) = shape.radii();
            if shape.is_circular() {
                vec![(Grip::Radius, place([rx * up.cos(), ry * up.sin()]))]
            } else {
                vec![(Grip::Radius, place([0.0, ry])), (Grip::RadiusX, place([rx, 0.0]))]
            }
        }
        ShapeKind::Star => {
            let n = shape.sides.max(3) as f64;
            let inner = up + std::f64::consts::PI / n;
            vec![(Grip::Radius, place([0.0, shape.size[0]])), (Grip::Inner, place([shape.size[1] * inner.cos(), shape.size[1] * inner.sin()]))]
        }
        ShapeKind::Spiral => {
            let (outer, inner) = shape.spiral_radii();
            let turns = shape.corner.clamp(0.25, 20.0);
            let dir = if shape.sides == 1 { -1.0 } else { 1.0 };
            let a0 = shape.turn.to_radians();
            let a1 = a0 + dir * turns * std::f64::consts::TAU;
            let r_in_show = inner.max(outer * 0.08);
            vec![
                (Grip::Radius, [shape.center[0] + outer * a1.cos(), shape.center[1] + outer * a1.sin()]),
                (Grip::Inner, [shape.center[0] + r_in_show * a0.cos(), shape.center[1] + r_in_show * a0.sin()]),
            ]
        }
    }
}

/// Parametric shape handles with their per-grip offset along the sketch plane normal (mm).
/// For 3D helical spirals, `Grip::Inner` rides up with the center (`extra_h = shape.height`)
/// while `Grip::Radius` stays anchored at the outer base (`extra_h = 0.0`).
pub fn grips_3d(shape: &SketchShape) -> Vec<(Grip, [f64; 2], f64)> {
    let h = shape.spiral_height();
    grips(shape)
        .into_iter()
        .map(|(g, p)| {
            let eh = if shape.kind == ShapeKind::Spiral && g == Grip::Inner { h } else { 0.0 };
            (g, p, eh)
        })
        .collect()
}

/// Inner endpoint UV (plate mm on the spiral's sketch plane) of a `ShapeKind::Spiral` (the end
/// that lifts vertically when `height != 0`, matching `Grip::Inner`'s handle position).
pub fn spiral_inner_uv(shape: &SketchShape) -> [f64; 2] {
    let (outer, inner) = shape.spiral_radii();
    let a0 = shape.turn.to_radians();
    let r_in_show = inner.max(outer * 0.08);
    [shape.center[0] + r_in_show * a0.cos(), shape.center[1] + r_in_show * a0.sin()]
}

/// Outer endpoint UV (plate mm on the spiral's sketch plane) of a `ShapeKind::Spiral`.
pub fn spiral_outer_uv(shape: &SketchShape) -> [f64; 2] {
    let (outer, _) = shape.spiral_radii();
    let turns = shape.corner.clamp(0.25, 20.0);
    let dir = if shape.sides == 1 { -1.0 } else { 1.0 };
    let a1 = shape.turn.to_radians() + dir * turns * std::f64::consts::TAU;
    [shape.center[0] + outer * a1.cos(), shape.center[1] + outer * a1.sin()]
}

/// Screen-space geometry for a Spiral's vertical 3D `Grip::Height` handle:
/// `(base_inner_screen, top_inner_screen, height_handle_screen)`.
pub fn spiral_height_grip_screen(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    plane: Option<SketchPlane>,
    z: f64,
    shape: &SketchShape,
) -> Option<(DVec2, DVec2, DVec2)> {
    if shape.kind != ShapeKind::Spiral {
        return None;
    }
    let p_inner = spiral_inner_uv(shape);
    let h = shape.spiral_height();
    let base_sc = screen_on(state, rect, pane, plane, p_inner, z)?;
    let top_sc = screen_on(state, rect, pane, plane, p_inner, z + h)?;
    let up_dir = screen_on(state, rect, pane, plane, p_inner, z + h + 10.0)
        .map(|u| u - top_sc)
        .filter(|v| v.length() > 2.0)
        .map(|v| v.normalize())
        .unwrap_or(dvec2(0.0, -1.0));
    let sign = if h < -1e-3 { -1.0 } else { 1.0 };
    let handle_sc = top_sc + up_dir * (sign * 24.0);
    Some((base_sc, top_sc, handle_sc))
}

/// Magnetic snap band for balanced aspect states (ellipse → circle, rectangle → square,
/// stretched polygon → regular polygon, coil → cylindrical): ~4% of target, clamped `[0.5, 4.0] mm`.
fn balanced_tol(target: f64) -> f64 {
    (target.abs() * 0.04).clamp(0.5, 4.0)
}

/// `shape` with handle `grip` moved to `to` (plate mm on its plane), snapping to balanced
/// aspect states (square / circle / regular polygon / cylindrical coil).
pub fn gripped(shape: &SketchShape, grip: Grip, to: [f64; 2]) -> SketchShape {
    gripped_ex(shape, grip, to, false)
}

/// `shape` with handle `grip` moved to `to` (plate mm on its plane): a corner opposite the fixed
/// one, the rounding along the top edge, a radius from the middle, or an arc's start/end angle.
/// When `!shift`, scaling shapes with balanced states snaps to square (`w == h`) / circle (`rx == ry`);
/// holding Shift (`shift == true`) deactivates that snap behavior.
pub fn gripped_ex(shape: &SketchShape, grip: Grip, to: [f64; 2], shift: bool) -> SketchShape {
    let (s, c) = shape.turn.to_radians().sin_cos();
    let local = |p: [f64; 2]| {
        let (x, y) = (p[0] - shape.center[0], p[1] - shape.center[1]);
        [x * c + y * s, -x * s + y * c]
    };
    let place = |p: [f64; 2]| [shape.center[0] + p[0] * c - p[1] * s, shape.center[1] + p[0] * s + p[1] * c];
    let mut out = *shape;
    let l = local(to);
    match grip {
        Grip::Corner(i) => {
            let (hw, hh) = (shape.size[0].abs() * 0.5, shape.size[1].abs() * 0.5);
            let corners = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]];
            let fixed = corners[(i as usize + 2) % 4];
            let mut w = (l[0] - fixed[0]).abs().max(0.5);
            let mut h = (l[1] - fixed[1]).abs().max(0.5);
            let avg = 0.5 * (w + h);
            if !shift && (w - h).abs() <= balanced_tol(avg) {
                w = avg;
                h = avg;
            }
            let sx = if l[0] >= fixed[0] { 1.0 } else { -1.0 };
            let sy = if l[1] >= fixed[1] { 1.0 } else { -1.0 };
            let corner = [fixed[0] + sx * w, fixed[1] + sy * h];
            let mid = [(fixed[0] + corner[0]) * 0.5, (fixed[1] + corner[1]) * 0.5];
            out.size = [w, h];
            out.center = place(mid);
            out.corner = out.corner.min(out.size[0].min(out.size[1]) * 0.5);
        }
        Grip::Rounding => {
            let (hw, hh) = (shape.size[0].abs() * 0.5, shape.size[1].abs() * 0.5);
            out.corner = (hw - l[0]).clamp(0.0, hw.min(hh));
        }
        Grip::Radius => {
            if matches!(shape.kind, ShapeKind::Circle | ShapeKind::Polygon) && !shape.is_circular() {
                let rx = shape.size[0].abs().max(0.5);
                let ry = l[1].abs().max(0.5);
                if !shift && (ry - rx).abs() <= balanced_tol(rx) {
                    out.size = [rx, 0.0];
                } else {
                    out.size[1] = ry;
                }
            } else {
                let r = l[0].hypot(l[1]).max(0.5);
                out.size[0] = r;
                if matches!(shape.kind, ShapeKind::Circle | ShapeKind::Polygon) && out.size[1] > 1e-6 {
                    out.size[1] = r;
                }
            }
            if shape.kind == ShapeKind::Star || (shape.kind == ShapeKind::Spiral && shape.height.abs() <= 1e-3) {
                out.size[1] = out.size[1].min(out.size[0] * 0.95);
            }
            if shape.kind == ShapeKind::Spiral {
                let dir = if shape.sides == 1 { -1.0 } else { 1.0 };
                let end_deg = (to[1] - shape.center[1]).atan2(to[0] - shape.center[0]).to_degrees();
                out.turn = norm_deg_pos(end_deg - dir * shape.corner.clamp(0.25, 20.0) * 360.0);
            }
        }
        Grip::RadiusX => {
            let (_, ry_old) = shape.radii();
            let rx = l[0].abs().max(0.5);
            if !shift && (rx - ry_old).abs() <= balanced_tol(ry_old) {
                out.size = [ry_old, 0.0];
            } else {
                out.size = [rx, ry_old];
            }
        }
        Grip::Inner => {
            if shape.kind == ShapeKind::Spiral && shape.height.abs() > 1e-3 {
                let r = l[0].hypot(l[1]).clamp(0.0, 250.0);
                // Snap cleanly to outer radius for exact cylindrical coil springs / helices unless Shift is held.
                out.size[1] = if !shift && (r - shape.size[0]).abs() <= balanced_tol(shape.size[0]) {
                    shape.size[0]
                } else {
                    r
                };
            } else {
                let min_r = if shape.kind == ShapeKind::Spiral { 0.0 } else { 0.2 };
                out.size[1] = l[0].hypot(l[1]).clamp(min_r, shape.size[0] * 0.95);
            }
        }
        Grip::Height => {}
        Grip::ArcStart => {
            let end_deg = shape.turn + shape.size[1];
            let new_start = norm_deg_pos((to[1] - shape.center[1]).atan2(to[0] - shape.center[0]).to_degrees());
            let mut sweep = if shape.size[1] >= 0.0 {
                norm_deg_pos(end_deg - new_start)
            } else {
                -norm_deg_pos(new_start - end_deg)
            };
            if sweep.abs() < 2.0 {
                sweep = if shape.size[1] >= 0.0 { 2.0 } else { -2.0 };
            }
            out.turn = new_start;
            out.size[1] = sweep.clamp(-359.0, 359.0);
        }
        Grip::ArcEnd => {
            let new_end = norm_deg_pos((to[1] - shape.center[1]).atan2(to[0] - shape.center[0]).to_degrees());
            let delta = norm_deg_signed(new_end - (shape.turn + shape.size[1]));
            let mut sweep = (shape.size[1] + delta).clamp(-359.0, 359.0);
            if sweep.abs() < 2.0 {
                sweep = if shape.size[1] >= 0.0 { 2.0 } else { -2.0 };
            }
            out.size[1] = sweep;
        }
    }
    out
}

/// `shape` with its 3D spiral height updated (clamped to `±500 mm`, snapping near zero to flat `0.0`).
pub fn gripped_height(shape: &SketchShape, height: f64) -> SketchShape {
    let mut out = *shape;
    if out.kind == ShapeKind::Spiral {
        let mut h = height.clamp(-500.0, 500.0);
        if h.abs() < 0.05 {
            h = 0.0;
        } else {
            h = (h * 10.0).round() / 10.0;
        }
        out.height = h;
        if h == 0.0 {
            out.size[1] = out.size[1].min(out.size[0] * 0.95);
        }
    }
    out
}

/// A spline of `shape`: its outline as the spline's points.
pub fn shaped(base: &SketchSpline, shape: SketchShape) -> SketchSpline {
    let (points, smooth) = shape.outline();
    SketchSpline { points, smooth, closed: shape.is_closed(), handles: Vec::new(), shape: Some(shape), text: None, ..base.clone() }
}

/// A spline of `text`: its tight 4-corner bounding box as `points` and its vector text spec in `text`.
pub fn text_spline(base: &SketchSpline, text: SketchText) -> SketchSpline {
    let points = text.bounding_box_points();
    SketchSpline { points, smooth: false, closed: true, handles: Vec::new(), shape: None, text: Some(text), ..base.clone() }
}

pub fn draft_text_template(d: &SketchDraft, center: [f64; 2], size: f64) -> SketchText {
    let label = if d.text_value.trim().is_empty() { "Text".to_string() } else { d.text_value.clone() };
    SketchText {
        text: label,
        size: size.clamp(1.0, 500.0),
        mono: d.text_mono,
        font: d.text_font.clone(),
        style: d.text_style.clone(),
        weight: d.text_weight,
        italic: d.text_italic,
        spacing: d.text_spacing,
        line_height: d.text_line_height,
        align: d.text_align,
        kerning: d.text_kerning,
        uppercase: d.text_uppercase,
        center,
        turn: 0.0,
    }
}

/// Preview/commit `SketchText` for a click or drag from `a` to `b` on the active sketch plane.
pub fn drawn_text(d: &SketchDraft, a: [f64; 2], b: [f64; 2]) -> SketchText {
    if let Some(SketchDimEntry { mode: SketchDimMode::Text { center }, input }) = d.dim_entry.as_ref() {
        return draft_text_template(d, *center, input.value(0));
    }
    let drag = (b[0] - a[0]).hypot(b[1] - a[1]);
    let size = if drag >= 2.0 {
        (drag.clamp(2.0, 500.0) * 10.0).round() / 10.0
    } else {
        d.text_size.clamp(1.0, 500.0)
    };
    draft_text_template(d, a, size)
}

/// Resolve the live `SketchShape` defined by an active `Tab` textual dimension entry.
pub fn dim_entry_shape(entry: &SketchDimEntry) -> Option<SketchShape> {
    match &entry.mode {
        SketchDimMode::Rect { anchor, centered, dir, turn } => {
            let w = entry.input.value(0).clamp(1.0, 500.0);
            let h = entry.input.value(1).clamp(1.0, 500.0);
            let center = if *centered {
                *anchor
            } else if turn.abs() > 1e-4 {
                let (s, c) = turn.to_radians().sin_cos();
                let u = [c, s];
                let v = [-s, c];
                [
                    anchor[0] + u[0] * dir[0] * w * 0.5 + v[0] * dir[1] * h * 0.5,
                    anchor[1] + u[1] * dir[0] * w * 0.5 + v[1] * dir[1] * h * 0.5,
                ]
            } else {
                [anchor[0] + dir[0] * w * 0.5, anchor[1] + dir[1] * h * 0.5]
            };
            Some(SketchShape { kind: ShapeKind::Rect, center, size: [w, h], corner: 0.0, sides: 4, turn: *turn, height: 0.0 })
        }
        SketchDimMode::Circle { anchor, two_point, dir, elliptical } => {
            if *elliptical && entry.input.fields.len() >= 2 {
                let (rx, ry, center) = if *two_point {
                    let rx = (entry.input.value(0) * 0.5).clamp(1.0, 250.0);
                    let ry = (entry.input.value(1) * 0.5).clamp(1.0, 250.0);
                    let sx = if dir[0] < 0.0 { -1.0 } else { 1.0 };
                    let sy = if dir[1] < 0.0 { -1.0 } else { 1.0 };
                    (rx, ry, [anchor[0] + sx * rx, anchor[1] + sy * ry])
                } else {
                    (entry.input.value(0).clamp(1.0, 250.0), entry.input.value(1).clamp(1.0, 250.0), *anchor)
                };
                let size = if (rx - ry).abs() <= 1e-4 * rx.max(ry) { [rx, 0.0] } else { [rx, ry] };
                Some(SketchShape { kind: ShapeKind::Circle, center, size, corner: 0.0, sides: 0, turn: 0.0, height: 0.0 })
            } else {
                let v = entry.input.value(0);
                let (center, r) = if *two_point {
                    let r = (v * 0.5).clamp(1.0, 250.0);
                    ([anchor[0] + dir[0] * r, anchor[1] + dir[1] * r], r)
                } else {
                    (*anchor, v.clamp(1.0, 250.0))
                };
                Some(SketchShape { kind: ShapeKind::Circle, center, size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 })
            }
        }
        SketchDimMode::Arc { center, start_deg, ccw } => {
            let r = entry.input.value(0).clamp(1.0, 250.0);
            let ang = entry.input.value(1).clamp(5.0, 355.0);
            let sweep = if *ccw { ang } else { -ang };
            Some(SketchShape { kind: ShapeKind::Arc, center: *center, size: [r, sweep], corner: 0.0, sides: 0, turn: *start_deg, height: 0.0 })
        }
        SketchDimMode::Polygon { anchor, edge_mode, dir, turn } => {
            let sides = (entry.input.value(1).round() as u32).clamp(3, 32);
            if *edge_mode {
                let edge = entry.input.value(0).clamp(1.0, 400.0);
                let b = [anchor[0] + dir[0] * edge, anchor[1] + dir[1] * edge];
                poly_shape_from_points(PolyMode::Edge, sides, &[*anchor, b])
            } else {
                let r = entry.input.value(0).clamp(1.0, 250.0);
                Some(SketchShape { kind: ShapeKind::Polygon, center: *anchor, size: [r, 0.0], corner: 0.0, sides, turn: *turn, height: 0.0 })
            }
        }
        SketchDimMode::Star { center, turn } => {
            let r_out = entry.input.value(0).clamp(1.0, 250.0);
            let r_in = entry.input.value(1).clamp(0.5, (r_out * 0.95).max(0.5));
            let sides = (entry.input.value(2).round() as u32).clamp(3, 32);
            Some(SketchShape { kind: ShapeKind::Star, center: *center, size: [r_out, r_in], corner: 0.0, sides, turn: *turn, height: 0.0 })
        }
        SketchDimMode::Spiral { center, turn, cw } => {
            let r_out = entry.input.value(0).clamp(1.0, 250.0);
            let height = if entry.input.fields.len() > 3 {
                entry.input.value(3).clamp(-500.0, 500.0)
            } else {
                0.0
            };
            let max_in = if height.abs() > 1e-3 { 250.0 } else { (r_out * 0.95).max(0.0) };
            let r_in = entry.input.value(1).clamp(0.0, max_in);
            let turns = entry.input.value(2).clamp(0.25, 20.0);
            Some(SketchShape {
                kind: ShapeKind::Spiral,
                center: *center,
                size: [r_out, r_in],
                corner: turns,
                sides: u32::from(*cw),
                turn: *turn,
                height,
            })
        }
        SketchDimMode::Text { .. } | SketchDimMode::SplineSegment { .. } | SketchDimMode::WallParams { .. } => None,
    }
}

/// Target point on the active sketch plane for a `Tab`-typed spline segment (`Length`, `Angle°`).
pub fn spline_dim_target(from: [f64; 2], input: &DimInput) -> [f64; 2] {
    let len = input.value(0).clamp(0.5, 500.0);
    let ang = input.value(1).to_radians();
    [from[0] + len * ang.cos(), from[1] + len * ang.sin()]
}

/// 2D workplane anchor point for each field of `entry`, used to place dynamic pills beside the object.
pub fn dim_pill_anchors_2d(entry: &SketchDimEntry) -> Vec<[f64; 2]> {
    match &entry.mode {
        SketchDimMode::Rect { .. } => {
            if let Some(sh) = dim_entry_shape(entry) {
                let (s, c) = sh.turn.to_radians().sin_cos();
                let u = [c, s];
                let v = [-s, c];
                let (w, h) = (sh.size[0], sh.size[1]);
                vec![
                    [sh.center[0] + v[0] * h * 0.5, sh.center[1] + v[1] * h * 0.5],
                    [sh.center[0] + u[0] * w * 0.5, sh.center[1] + u[1] * w * 0.5],
                ]
            } else {
                Vec::new()
            }
        }
        SketchDimMode::Circle { dir, elliptical, .. } => {
            if let Some(sh) = dim_entry_shape(entry) {
                let (rx, ry) = sh.radii();
                if *elliptical {
                    vec![
                        [sh.center[0] + rx * 0.5, sh.center[1]],
                        [sh.center[0], sh.center[1] + ry * 0.5],
                    ]
                } else {
                    vec![[sh.center[0] + dir[0] * rx * 0.5, sh.center[1] + dir[1] * rx * 0.5]]
                }
            } else {
                Vec::new()
            }
        }
        SketchDimMode::Arc { center, start_deg, .. } => {
            if let Some(sh) = dim_entry_shape(entry) {
                let r = sh.size[0];
                let a0 = start_deg.to_radians();
                let am = (start_deg + sh.size[1] * 0.5).to_radians();
                vec![
                    [center[0] + r * 0.5 * a0.cos(), center[1] + r * 0.5 * a0.sin()],
                    [center[0] + r * am.cos(), center[1] + r * am.sin()],
                ]
            } else {
                Vec::new()
            }
        }
        SketchDimMode::Polygon { .. } => {
            if let Some(sh) = dim_entry_shape(entry) {
                let r = sh.size[0];
                vec![
                    [sh.center[0] + r * 0.5, sh.center[1]],
                    [sh.center[0], sh.center[1] + r],
                ]
            } else {
                Vec::new()
            }
        }
        SketchDimMode::Star { .. } => {
            if let Some(sh) = dim_entry_shape(entry) {
                let (ro, ri) = (sh.size[0], sh.size[1]);
                vec![
                    [sh.center[0] + ro * 0.6, sh.center[1]],
                    [sh.center[0] - ri.max(ro * 0.25) * 0.6, sh.center[1] - ri.max(ro * 0.25) * 0.45],
                    [sh.center[0], sh.center[1] + ro],
                ]
            } else {
                Vec::new()
            }
        }
        SketchDimMode::Spiral { .. } => {
            if let Some(sh) = dim_entry_shape(entry) {
                let (ro, ri) = sh.spiral_radii();
                let inner_uv = spiral_inner_uv(&sh);
                vec![
                    [sh.center[0] + ro * 0.6, sh.center[1]],
                    [sh.center[0] - ri.max(ro * 0.25) * 0.6, sh.center[1] - ri.max(ro * 0.25) * 0.45],
                    [sh.center[0], sh.center[1] + ro],
                    inner_uv,
                ]
            } else {
                Vec::new()
            }
        }
        SketchDimMode::Text { center } => {
            let sz = entry.input.value(0);
            vec![[center[0], center[1] + sz * 0.65]]
        }
        SketchDimMode::SplineSegment { from } => {
            let to = spline_dim_target(*from, &entry.input);
            vec![
                [(from[0] + to[0]) * 0.5, (from[1] + to[1]) * 0.5],
                *from,
            ]
        }
        SketchDimMode::WallParams { .. } => Vec::new(),
    }
}

/// `(uv_mm, extra_h_mm)` workplane anchors for each dimension pill so 3D spiral pills
/// float at their true 3D elevation along the helix.
pub fn dim_pill_anchors_3d(entry: &SketchDimEntry) -> Vec<([f64; 2], f64)> {
    let base = dim_pill_anchors_2d(entry);
    if let SketchDimMode::Spiral { .. } = &entry.mode {
        if let Some(sh) = dim_entry_shape(entry) {
            let h = sh.spiral_height();
            return base
                .into_iter()
                .enumerate()
                .map(|(i, uv)| {
                    let eh = match i {
                        0 => 0.0,
                        1 => h,
                        2 => h * 0.5,
                        _ => h * 0.5,
                    };
                    (uv, eh)
                })
                .collect();
        }
    }
    base.into_iter().map(|uv| (uv, 0.0)).collect()
}

/// The shape a drag from `a` to `b` draws (plate mm): a rectangle across them, a round shape
/// about `a` through `b`. None while it is too small.
pub fn drawn_shape(kind: ShapeKind, sides: u32, a: [f64; 2], b: [f64; 2]) -> Option<SketchShape> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let r = dx.hypot(dy);
    let shape = match kind {
        ShapeKind::Rect => SketchShape { kind, center: [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], size: [dx.abs(), dy.abs()], corner: 0.0, sides: 4, turn: 0.0, height: 0.0 },
        ShapeKind::Circle => SketchShape { kind, center: a, size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 },
        ShapeKind::Arc => SketchShape { kind, center: a, size: [r, 90.0], corner: 0.0, sides: 0, turn: dy.atan2(dx).to_degrees(), height: 0.0 },
        ShapeKind::Polygon => SketchShape { kind, center: a, size: [r, 0.0], corner: 0.0, sides: sides.max(3), turn: 0.0, height: 0.0 },
        ShapeKind::Star => SketchShape { kind, center: a, size: [r, r * 0.45], corner: 0.0, sides: sides.max(3), turn: 0.0, height: 0.0 },
        ShapeKind::Spiral => SketchShape { kind, center: a, size: [r, r * 0.15], corner: 3.0, sides: 0, turn: dy.atan2(dx).to_degrees(), height: 0.0 },
    };
    let big = if kind == ShapeKind::Rect { shape.size[0] >= 1.0 && shape.size[1] >= 1.0 } else { r >= 1.0 };
    big.then_some(shape)
}

/// True when a multi-step shape creation (2-point click-click, 3-point, arc, tangent, or Tab entry) is underway.
pub fn shape_in_progress(d: &SketchDraft) -> bool {
    d.anchor.is_some()
        || !d.shape_points.is_empty()
        || !d.tangent_refs.is_empty()
        || d.spiral_stage2.is_some()
        || d.dim_entry.as_ref().is_some_and(|e| !matches!(e.mode, SketchDimMode::WallParams { .. }))
}

/// True when the active shape tool expects picking an existing tangent entity (`TangentRef`).
pub fn shape_wants_tangent(d: &SketchDraft) -> bool {
    match d.shape {
        Some(ShapeKind::Circle) if d.circle_mode == CircleMode::Tangent => true,
        Some(ShapeKind::Arc) if d.arc_mode == ArcMode::Tangent => d.tangent_refs.is_empty(),
        _ => false,
    }
}

/// True when the active shape tool is multi-step (shows Undo Point button in `sketch_bar`).
pub fn shape_is_multistep(d: &SketchDraft) -> bool {
    if d.spiral_stage2.is_some() {
        return true;
    }
    match d.shape {
        Some(ShapeKind::Arc) | Some(ShapeKind::Spiral) => true,
        Some(ShapeKind::Circle) => matches!(d.circle_mode, CircleMode::TwoPoint | CircleMode::ThreePoint | CircleMode::Tangent),
        Some(ShapeKind::Rect) => d.rect_mode == RectMode::ThreePoint,
        _ => false,
    }
}

/// Clear all half-placed points/anchors/tangent refs for the current shape draft.
pub fn clear_shape_progress(d: &mut SketchDraft) {
    d.anchor = None;
    d.shape_points.clear();
    d.tangent_refs.clear();
    d.hover_tangent = None;
    d.hover_tangent_plane = None;
    d.arc_sweep_hint = None;
    d.draw_plane = None;
    d.draw_z = None;
    d.draw_on_surface = false;
    d.draw_surface_target = None;
    d.draw_label = "Floor";
    d.secondary_down = None;
    d.hover_surface = None;
    d.dim_entry = None;
    d.spiral_stage2 = None;
}

/// Pop one placed step from an in-progress multi-step shape (Backspace / Undo point).
pub fn undo_shape_point(d: &mut SketchDraft) -> bool {
    if let Some(st) = d.spiral_stage2.take() {
        d.shape_points = vec![st.base.center];
        d.draw_plane = st.plane;
        d.draw_z = Some(st.z);
        d.anchor = None;
        return true;
    }
    if d.tangent_refs.pop().is_some() {
        if d.shape == Some(ShapeKind::Arc) && d.arc_mode == ArcMode::Tangent {
            d.shape_points.clear();
        }
        d.anchor = None;
        d.arc_sweep_hint = None;
        if !shape_in_progress(d) {
            clear_shape_progress(d);
        }
        return true;
    }
    if d.shape_points.pop().is_some() {
        d.anchor = None;
        d.arc_sweep_hint = None;
        if !shape_in_progress(d) {
            clear_shape_progress(d);
        }
        return true;
    }
    if d.anchor.take().is_some() {
        clear_shape_progress(d);
        return true;
    }
    false
}

/// Remove the last created anchor/vertex while actively drawing a freeform spline/polyline,
/// multi-step parametric shape, or sketch text. Resets locked workplane state once empty.
pub fn undo_draft_step(d: &mut SketchDraft) -> bool {
    if d.shape.is_some() || d.text_mode {
        if d.dim_entry.as_ref().is_some_and(|e| !matches!(e.mode, SketchDimMode::WallParams { .. })) {
            d.dim_entry = None;
            if !shape_in_progress(d) {
                clear_shape_progress(d);
            }
            return true;
        }
        return undo_shape_point(d);
    }
    let had_seg_dim = d
        .dim_entry
        .as_ref()
        .is_some_and(|e| matches!(e.mode, SketchDimMode::SplineSegment { .. }));
    if had_seg_dim {
        d.dim_entry = None;
    }
    if d.points.pop().is_some() {
        if d.points.len() < 3 {
            d.hover_close = false;
        }
        if d.points.is_empty() {
            d.draw_plane = None;
            d.draw_z = None;
            d.draw_on_surface = false;
            d.draw_surface_target = None;
            d.draw_label = "Floor";
            d.secondary_down = None;
            d.hover_surface = None;
            d.dim_entry = None;
        }
        return true;
    }
    had_seg_dim
}

/// Undo the last placed anchor/vertex in the active sketch drawing session (`Cmd/Ctrl+Z` / Undo).
pub fn undo_drawing_step(cx: &mut Cx, state: &AppState) -> bool {
    if !active(state) {
        return false;
    }
    let undone = session::with(|s| undo_draft_step(&mut s.sketch));
    if undone {
        cx.set_cursor(MouseCursor::Crosshair);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    undone
}

/// Live `SketchShape` preview for the current shape tool, creation mode, placed steps, and `hover`.
pub fn preview_shape(d: &SketchDraft, hover: Option<[f64; 2]>) -> Option<SketchShape> {
    if let Some(shape) = d.dim_entry.as_ref().and_then(dim_entry_shape) {
        return Some(shape);
    }
    if let Some(st) = d.spiral_stage2.as_ref() {
        let mut sh = st.base;
        let h = if st.moved { st.height } else { d.spiral_height };
        sh.height = h;
        if d.shift_held && h.abs() > 1e-3 {
            sh.size[1] = sh.size[0];
        }
        return Some(sh);
    }
    let kind = d.shape?;
    match kind {
        ShapeKind::Circle => match effective_circle_mode(d) {
            CircleMode::Center | CircleMode::TwoPoint => {
                let a = d.anchor.or_else(|| d.shape_points.first().copied())?;
                let b = hover?;
                circle_shape_from_points_ex(effective_circle_mode(d), &[a, b], d.shift_held)
            }
            CircleMode::ThreePoint => {
                if d.shape_points.len() == 2 {
                    let c = hover?;
                    circle_shape_from_points_ex(CircleMode::ThreePoint, &[d.shape_points[0], d.shape_points[1], c], true)
                } else {
                    None
                }
            }
            CircleMode::Tangent => {
                if d.tangent_refs.len() == 2 {
                    let cur = hover.unwrap_or(d.tangent_refs[1].pick);
                    let solved = if let Some(t3) = d.hover_tangent.filter(|t| {
                        !same_tangent_geom(t.geom, d.tangent_refs[0].geom)
                            && !same_tangent_geom(t.geom, d.tangent_refs[1].geom)
                    }) {
                        circle_tangent_3(&d.tangent_refs[0], &d.tangent_refs[1], &t3, cur)
                    } else {
                        hover.and_then(|pt| circle_tangent_2_point(&d.tangent_refs[0], &d.tangent_refs[1], pt))
                    };
                    let (center, r) = solved?;
                    Some(SketchShape { kind: ShapeKind::Circle, center, size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 })
                } else {
                    None
                }
            }
        },
        ShapeKind::Arc => match d.arc_mode {
            ArcMode::ThreePoint => {
                if d.shape_points.len() == 2 {
                    arc_from_3_points(d.shape_points[0], d.shape_points[1], hover?)
                } else {
                    None
                }
            }
            ArcMode::Center => {
                if d.shape_points.len() == 2 {
                    arc_from_center(d.shape_points[0], d.shape_points[1], hover?, d.arc_sweep_hint)
                } else {
                    None
                }
            }
            ArcMode::Tangent => {
                let t0 = d.tangent_refs.first()?;
                arc_from_tangent(t0, hover?)
            }
        },
        ShapeKind::Rect => match effective_rect_mode(d) {
            RectMode::Corner | RectMode::Center => {
                let a = d.anchor.or_else(|| d.shape_points.first().copied())?;
                rect_shape_from_points_ex(effective_rect_mode(d), &[a, hover?], d.shift_held)
            }
            RectMode::ThreePoint => {
                if d.shape_points.len() == 2 {
                    rect_shape_from_points_ex(RectMode::ThreePoint, &[d.shape_points[0], d.shape_points[1], hover?], d.shift_held)
                } else {
                    None
                }
            }
        },
        ShapeKind::Polygon => {
            let a = d.anchor.or_else(|| d.shape_points.first().copied())?;
            poly_shape_from_points_ex(effective_poly_mode(d), d.sides, &[a, hover?], d.shift_held)
        }
        ShapeKind::Star => {
            let a = d.anchor.or_else(|| d.shape_points.first().copied())?;
            drawn_shape(ShapeKind::Star, d.sides, a, hover?)
        }
        ShapeKind::Spiral => {
            let a = d.anchor.or_else(|| d.shape_points.first().copied())?;
            let b = hover?;
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let r = dx.hypot(dy);
            if r < 1.0 {
                return None;
            }
            let turns = d.spiral_turns.clamp(0.25, 20.0);
            let dir = if d.spiral_cw { -1.0 } else { 1.0 };
            let end_deg = dy.atan2(dx).to_degrees();
            let turn = norm_deg_pos(end_deg - dir * turns * 360.0);
            Some(SketchShape {
                kind: ShapeKind::Spiral,
                center: a,
                size: [r, r * 0.15],
                corner: turns,
                sides: u32::from(d.spiral_cw),
                turn,
                height: d.spiral_height,
            })
        }
    }
}

/// Concise cursor guidance string for the active shape creation mode & current step.
pub fn shape_cursor_hint(d: &SketchDraft, plane_prefix: &str, live: Option<&SketchShape>) -> String {
    let Some(kind) = d.shape else { return String::new() };
    if let Some(sh) = live {
        return match sh.kind {
            ShapeKind::Circle => {
                let (rx, ry) = sh.radii();
                let aspect_mode = matches!(d.circle_mode, CircleMode::Center | CircleMode::TwoPoint);
                if sh.is_circular() {
                    if aspect_mode && d.shift_held {
                        format!("R {:.1} mm · Ø {:.1} mm (circle)", rx, rx * 2.0)
                    } else {
                        format!("R {:.1} mm · Ø {:.1} mm", rx, rx * 2.0)
                    }
                } else {
                    format!("{:.1} × {:.1} mm (Rx {:.1}, Ry {:.1}) · Shift: circle", rx * 2.0, ry * 2.0, rx, ry)
                }
            }
            ShapeKind::Arc => format!("R {:.1} mm · {:.0}°", sh.size[0], sh.size[1].abs()),
            ShapeKind::Rect => {
                if d.shift_held {
                    format!("{:.1} × {:.1} mm (square)", sh.size[0], sh.size[1])
                } else {
                    format!("{:.1} × {:.1} mm · Shift: square", sh.size[0], sh.size[1])
                }
            }
            ShapeKind::Polygon => {
                let (rx, ry) = sh.radii();
                if sh.is_circular() {
                    if effective_poly_mode(d) == PolyMode::Inscribed && d.shift_held {
                        format!("R {:.1} mm (regular)", rx)
                    } else {
                        format!("R {:.1} mm", rx)
                    }
                } else {
                    format!("Rx {:.1} × Ry {:.1} mm · Shift: regular", rx, ry)
                }
            }
            ShapeKind::Star => format!("R {:.1} mm", sh.size[0]),
            ShapeKind::Spiral => {
                if d.spiral_stage2.is_some() {
                    if sh.height.abs() > 1e-3 {
                        let cyl = if d.shift_held { " (cylinder)" } else { " · Shift: cylinder" };
                        format!("R {:.1} mm · {:.2} turns · H {:+.1} mm{cyl}", sh.size[0], sh.corner, sh.height)
                    } else {
                        format!("R {:.1} mm · {:.2} turns · Flat (move up/down for height)", sh.size[0], sh.corner)
                    }
                } else if sh.height.abs() > 1e-3 {
                    format!("R {:.1} mm · {:.2} turns · H {:+.1} mm", sh.size[0], sh.corner, sh.height)
                } else {
                    format!("R {:.1} mm · {:.2} turns", sh.size[0], sh.corner)
                }
            }
        };
    }
    match kind {
        ShapeKind::Circle => match effective_circle_mode(d) {
            CircleMode::Center => {
                if shape_in_progress(d) {
                    "Click or release perimeter".into()
                } else {
                    format!("{plane_prefix} · click or drag center")
                }
            }
            CircleMode::TwoPoint => {
                if shape_in_progress(d) {
                    "Click or release 2nd diameter point".into()
                } else {
                    format!("{plane_prefix} · click or drag 1st diameter point")
                }
            }
            CircleMode::ThreePoint => match d.shape_points.len() {
                0 => format!("{plane_prefix} · click point 1 of 3"),
                1 => "Click point 2 of 3".into(),
                _ => "Click point 3 of 3".into(),
            },
            CircleMode::Tangent => match d.tangent_refs.len() {
                0 => format!("{plane_prefix} · click 1st tangent edge or circle"),
                1 => "Click 2nd tangent edge or circle".into(),
                _ => "Click 3rd tangent edge/circle or a point".into(),
            },
        },
        ShapeKind::Arc => match d.arc_mode {
            ArcMode::ThreePoint => match d.shape_points.len() {
                0 => format!("{plane_prefix} · click start point of arc"),
                1 => "Click end point of arc".into(),
                _ => "Click point along arc bulge".into(),
            },
            ArcMode::Center => match d.shape_points.len() {
                0 => format!("{plane_prefix} · click arc center"),
                1 => "Click arc start point (sets radius)".into(),
                _ => "Click arc end angle".into(),
            },
            ArcMode::Tangent => {
                if d.tangent_refs.is_empty() {
                    format!("{plane_prefix} · click line, arc, or circle to start tangent")
                } else {
                    "Click end point of tangent arc".into()
                }
            }
        },
        ShapeKind::Rect => match effective_rect_mode(d) {
            RectMode::Corner => {
                if shape_in_progress(d) { "Click opposite corner".into() } else { format!("{plane_prefix} · drag or click 1st corner") }
            }
            RectMode::Center => {
                if shape_in_progress(d) { "Click corner".into() } else { format!("{plane_prefix} · drag or click center") }
            }
            RectMode::ThreePoint => match d.shape_points.len() {
                0 => format!("{plane_prefix} · click 1st edge corner"),
                1 => "Click 2nd edge corner".into(),
                _ => "Click width point".into(),
            },
        },
        ShapeKind::Polygon => match effective_poly_mode(d) {
            PolyMode::Inscribed => format!("{plane_prefix} · drag or click center -> corner"),
            PolyMode::Circumscribed => format!("{plane_prefix} · drag or click center -> flat"),
            PolyMode::Edge => {
                if shape_in_progress(d) { "Click 2nd edge endpoint".into() } else { format!("{plane_prefix} · drag or click edge start") }
            }
        },
        ShapeKind::Star => format!("{plane_prefix} · drag or click center -> tip"),
        ShapeKind::Spiral => format!("{plane_prefix} · drag or click center -> outer end"),
    }
}

impl SketchDraft {
    /// Active 3D workplane for drawing (locked while placing points/dragging a shape; otherwise
    /// the hovered non-horizontal 3D part face, or `None` for the horizontal bed plane).
    pub fn active_plane(&self) -> Option<SketchPlane> {
        if !self.points.is_empty() || shape_in_progress(self) {
            self.draw_plane
        } else if let Some((pl, _)) = self.hover_surface {
            if pl.is_horizontal_up() { None } else { Some(pl) }
        } else {
            None
        }
    }

    /// Active Z offset for drawing (`0.0` on a non-horizontal face plane, the hit face's Z on a
    /// horizontal top face, or `self.z` on empty space).
    pub fn active_z(&self) -> f64 {
        if !self.points.is_empty() || shape_in_progress(self) {
            self.draw_z.unwrap_or(self.z)
        } else if let Some((pl, _)) = self.hover_surface {
            if pl.is_horizontal_up() { (pl.origin[2] * 1000.0).round() / 1000.0 } else { 0.0 }
        } else {
            self.z
        }
    }

    /// The spline being drawn, ended (closed on its first point, or open): taken from the draft
    /// (the plane raised by [`STEP`] when drawing freely on the bed) to be written into the plate.
    /// None for too few points (three to close, two to end open).
    pub fn finish(&mut self, closed: bool) -> Option<SketchSection> {
        if self.points.len() < if closed { 3 } else { 2 } {
            return None;
        }
        let points = std::mem::take(&mut self.points);
        let plane = self.draw_plane.take();
        let locked_z = self.draw_z.take();
        self.draw_on_surface = false;
        self.draw_surface_target = None;
        self.draw_label = "Floor";
        self.secondary_down = None;
        self.hover_surface = None;
        self.dim_entry = None;
        let z = locked_z.unwrap_or(self.z);
        let section = SketchSection { z, points, smooth: self.smooth, closed, handles: Vec::new(), shape: None, text: None, plane };
        if plane.is_none() && locked_z.is_none() {
            self.z += STEP;
        }
        Some(section)
    }
}

/// Threshold on `|camera.forward().axis|` at or above which the view is aligned to a cardinal
/// world axis (`0.97` ≈ within ~14° of ±X, ±Y, or ±Z), positioning drawings on the world XY, XZ,
/// or YZ plane passing through the world/bed origin `[ox, oy, 0]`.
pub const SCREEN_AXIS_ALIGN: f32 = 0.97;

/// Threshold on `dot(face_normal, -view_ray)` below which a 3D surface hit is nearly
/// edge-on/grazing (~4.6°) and ignored so plane intersections stay numerically stable.
const SURFACE_FACING_MIN: f64 = 0.08;

/// True when the active camera draws on the horizontal Floor (XY) plane — i.e. top/bottom
/// views and any freely orbited view (everything except axis-aligned Front/Back ±Y and
/// Left/Right ±X side views).
pub fn is_floor_view(state: &AppState, pane: PaneId) -> bool {
    let fwd = state.view.camera(pane).forward();
    fwd.z.abs() >= SCREEN_AXIS_ALIGN
        || (fwd.y.abs() < SCREEN_AXIS_ALIGN && fwd.x.abs() < SCREEN_AXIS_ALIGN)
}

/// Upright Front (XZ) workplane through the bed center (`+U = +X`, `+V = +Z`, `normal = -Y`).
pub fn front_plane(state: &AppState) -> SketchPlane {
    let [ox, oy] = origin(state);
    SketchPlane {
        origin: [ox, oy, 0.0],
        u: [1.0, 0.0, 0.0],
        v: [0.0, 0.0, 1.0],
        normal: [0.0, -1.0, 0.0],
    }
}

/// Upright Side (YZ) workplane through the bed center (`+U = +Y`, `+V = +Z`, `normal = +X`).
pub fn side_plane(state: &AppState) -> SketchPlane {
    let [ox, oy] = origin(state);
    SketchPlane {
        origin: [ox, oy, 0.0],
        u: [0.0, 1.0, 0.0],
        v: [0.0, 0.0, 1.0],
        normal: [1.0, 0.0, 0.0],
    }
}

/// Free 3D screen-space (camera-facing) workplane through the camera target (`+U = right`,
/// `+V = true_up`, `normal = u × v = -forward`) for freely orbited views.
pub fn view_plane(state: &AppState, pane: PaneId) -> SketchPlane {
    let cam = *state.view.camera(pane);
    let r = cam.right();
    let u_raw = [r.x as f64, r.y as f64, r.z as f64];
    let ul = (u_raw[0] * u_raw[0] + u_raw[1] * u_raw[1] + u_raw[2] * u_raw[2]).sqrt();
    if !ul.is_finite() || ul < 1e-6 {
        return front_plane(state);
    }
    let u = [u_raw[0] / ul, u_raw[1] / ul, u_raw[2] / ul];
    let tu = cam.true_up();
    let v_raw = [tu.x as f64, tu.y as f64, tu.z as f64];
    let vl = (v_raw[0] * v_raw[0] + v_raw[1] * v_raw[1] + v_raw[2] * v_raw[2]).sqrt();
    if !vl.is_finite() || vl < 1e-6 {
        return front_plane(state);
    }
    let v = [v_raw[0] / vl, v_raw[1] / vl, v_raw[2] / vl];
    let n_raw = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let nl = (n_raw[0] * n_raw[0] + n_raw[1] * n_raw[1] + n_raw[2] * n_raw[2]).sqrt();
    if !nl.is_finite() || nl < 1e-6 {
        return front_plane(state);
    }
    let normal = [n_raw[0] / nl, n_raw[1] / nl, n_raw[2] / nl];
    let t = cam.target;
    let origin = if t.x.is_finite() && t.y.is_finite() && t.z.is_finite() {
        [
            (t.x as f64 * 1000.0 * 1000.0).round() / 1000.0,
            (t.y as f64 * 1000.0 * 1000.0).round() / 1000.0,
            (t.z as f64 * 1000.0 * 1000.0).round() / 1000.0,
        ]
    } else {
        let [ox, oy] = origin(state);
        [ox, oy, 0.0]
    };
    SketchPlane { origin, u, v, normal }
}

/// Resolve the active 3D sketch workplane for drawing, snapping, and rendering the viewport grid.
/// While a spline, shape, or text is mid-stroke, returns the locked plane so orbiting the camera
/// mid-sketch keeps all subsequent points on the same 3D plane.
///
/// Outside an active stroke:
/// - Hovering a clearly visible 3D part face snaps onto that surface (`"On surface"`).
/// - When the view is aligned to a cardinal world axis (±Z Top/Bottom, ±Y Front/Back, ±X Left/Right),
///   shapes are positioned directly on the canonical plane the view is looking at (`XY` at `Z = 0`,
///   `XZ` at `Y = oy`, or `YZ` at `X = ox`, anchored at the world origin `[ox, oy, 0]`).
/// - When freely orbited (not looking flat down onto an axis-aligned vertical plane), shapes
///   draw on the horizontal Floor (`XY`) plane.
pub fn resolve_workplane(
    state: &AppState,
    pane: PaneId,
    d: &SketchDraft,
    surf: Option<(SketchPlane, ElementId)>,
) -> ResolvedWorkplane {
    if !d.points.is_empty() || shape_in_progress(d) {
        return ResolvedWorkplane {
            plane: d.draw_plane,
            z: d.draw_z.unwrap_or(d.z),
            on_surface: d.draw_on_surface,
            label: d.draw_label,
        };
    }
    let cam = *state.view.camera(pane);
    let fwd = cam.forward();
    if let Some((pl, _)) = surf {
        // Evaluate facing against the actual ray to the hit point in perspective (and camera
        // forward in orthographic) so low-angle, curved, beveled, and off-center 3D surfaces
        // reliably align drawings directly onto the object in free-orbit views.
        let view_dir = if cam.ortho {
            [fwd.x as f64, fwd.y as f64, fwd.z as f64]
        } else {
            let dx = pl.origin[0] * 0.001 - cam.eye.x as f64;
            let dy = pl.origin[1] * 0.001 - cam.eye.y as f64;
            let dz = pl.origin[2] * 0.001 - cam.eye.z as f64;
            let len = (dx * dx + dy * dy + dz * dz).sqrt();
            if len > 1e-9 {
                [dx / len, dy / len, dz / len]
            } else {
                [fwd.x as f64, fwd.y as f64, fwd.z as f64]
            }
        };
        let facing = -(pl.normal[0] * view_dir[0] + pl.normal[1] * view_dir[1] + pl.normal[2] * view_dir[2]);
        if facing >= SURFACE_FACING_MIN {
            return if pl.is_horizontal_up() {
                ResolvedWorkplane {
                    plane: None,
                    z: (pl.origin[2] * 1000.0).round() / 1000.0,
                    on_surface: true,
                    label: "On surface",
                }
            } else {
                ResolvedWorkplane {
                    plane: Some(pl),
                    z: 0.0,
                    on_surface: true,
                    label: "On surface",
                }
            };
        }
    }
    if fwd.z.abs() >= SCREEN_AXIS_ALIGN {
        return ResolvedWorkplane { plane: None, z: d.z, on_surface: false, label: "Floor" };
    }
    let up_z = if cam.true_up().z < 0.0 { -1.0 } else { 1.0 };
    let [ox, oy] = origin(state);
    if fwd.y.abs() >= SCREEN_AXIS_ALIGN {
        let (u, normal, label) = if fwd.y > 0.0 {
            ([up_z, 0.0, 0.0], [0.0, -1.0, 0.0], "Front")
        } else {
            ([-up_z, 0.0, 0.0], [0.0, 1.0, 0.0], "Back")
        };
        let pl = SketchPlane { origin: [ox, oy, 0.0], u, v: [0.0, 0.0, up_z], normal };
        return ResolvedWorkplane { plane: Some(pl), z: d.z, on_surface: false, label };
    }
    if fwd.x.abs() >= SCREEN_AXIS_ALIGN {
        let (u, normal, label) = if fwd.x < 0.0 {
            ([0.0, up_z, 0.0], [1.0, 0.0, 0.0], "Right")
        } else {
            ([0.0, -up_z, 0.0], [-1.0, 0.0, 0.0], "Left")
        };
        let pl = SketchPlane { origin: [ox, oy, 0.0], u, v: [0.0, 0.0, up_z], normal };
        return ResolvedWorkplane { plane: Some(pl), z: d.z, on_surface: false, label };
    }
    ResolvedWorkplane { plane: None, z: d.z, on_surface: false, label: "Floor" }
}

/// Extract a canonical 3D surface workplane from a viewport BVH hit on a plate part.
pub fn surface_from_hit(state: &AppState, hit: Option<RayHit>) -> Option<(SketchPlane, ElementId)> {
    let h = hit?;
    state.plate.part_of(h.element)?;
    let origin = [h.point.x as f64 * 1000.0, h.point.y as f64 * 1000.0, h.point.z as f64 * 1000.0];
    let normal = [h.normal.x as f64, h.normal.y as f64, h.normal.z as f64];
    Some((SketchPlane::from_point_normal(origin, normal), h.element))
}

const TOO_FEW: &str = "A spline needs two points (three to close it on its first)";
const OFF_THE_PLANE: &str = "Sketch: click over the bed";
const OFF_THE_WORKPLANE: &str = "Sketch: click on the active 3D workplane";

/// Whether the sketch tool draws: chosen, in Design, with edits allowed.
pub fn active(state: &AppState) -> bool {
    state.tool == Tool::Sketch && state.ui.in_mode(PlateMode::Design) && !state.slice_blocks_edits()
}

/// True while Tab textual dimension entry is active during sketch creation or Sheet/Wall editing.
pub fn text_input_active() -> bool {
    session::with(|s| s.sketch.dim_entry.is_some())
}

/// True while inline `WallParams` (`Height`, signed `Thickness`) numeric entry is open.
pub fn wall_dim_active() -> bool {
    session::with(|s| matches!(s.sketch.dim_entry, Some(SketchDimEntry { mode: SketchDimMode::WallParams { .. }, .. })))
}

fn emit_wall_dim_preview(cx: &mut Cx, entry: &SketchDimEntry) {
    if let SketchDimMode::WallParams { instance, solid, make } = &entry.mode {
        let next = wall_make_from_dim(make, &entry.input);
        cx.action(PartAction::SketchPreview(Some(SketchLive {
            instance: instance.clone(),
            splines: Vec::new(),
            remake: Some((solid.clone(), next)),
        })));
    }
}

/// Open floating inline Height & Thickness numeric entry for the selected Sheet or Wall,
/// focusing `focus` (`0` = Height, `1` = Thickness).
pub fn open_wall_dim_entry(cx: &mut Cx, state: &AppState, focus: usize) -> bool {
    let d = draft();
    let Some((s, solid, make)) = sheet_target(state, &d) else {
        return false;
    };
    let SketchMake::Wall { height, thickness, outward, sheet, .. } = make else {
        return false;
    };
    let live_h = d.lift.as_ref()
        .filter(|l| l.sheet_thickness.is_none() && l.taper.is_none() && l.twist.is_none() && l.bevel.is_none())
        .map_or(height, |l| l.height);
    let (live_t, live_out, live_sheet) = d.lift.as_ref()
        .and_then(|l| l.sheet_thickness)
        .unwrap_or((thickness, outward, sheet));
    let signed_t = if live_sheet {
        0.0
    } else if live_out {
        live_t
    } else {
        -live_t
    };
    let mut input = DimInput::new(vec![
        DimField::mm("Height", live_h, -400.0, 400.0),
        DimField::mm("Thickness", signed_t, -100.0, 100.0),
    ]);
    input.focus = focus.min(1);
    input.replace_on_type = true;
    session::with(|st| {
        st.sketch.lift = None;
        st.sketch.hover_widget = None;
        st.sketch.dim_entry = Some(SketchDimEntry {
            mode: SketchDimMode::WallParams { instance: s.instance.clone(), solid, make },
            input,
        });
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    true
}

/// Fallback `Tab` opener for a selected Sheet/Wall when no fresher post-operation adjustment is active.
pub fn open_selected_wall_dim(cx: &mut Cx, state: &AppState, _pane: PaneId) -> bool {
    if !editing(state) {
        return false;
    }
    let d_now = draft();
    if sheet_target(state, &d_now).is_none() {
        return false;
    }
    let focus = if d_now.lift.as_ref().is_some_and(|l| l.sheet_thickness.is_some())
        || matches!(d_now.hover_widget, Some(HoverWidget::SheetThickness { .. }))
    {
        1
    } else {
        0
    };
    open_wall_dim_entry(cx, state, focus)
}

/// Recompute spline(s) for a post-operation `Tab` adjustment of a direct sketch edit
/// (`Move`, `Rotate`, `Scale`, or single-vertex `VertexTangent`).
pub fn apply_post_op_direct_edit(
    base_splines: &[SketchSpline],
    picked_points: &[usize],
    mid: [f64; 2],
    op: &crate::tools::post_op::SketchDirectOp,
    values: &[f64],
    modeling: bool,
) -> Vec<SketchSpline> {
    use crate::tools::post_op::SketchDirectOp;
    match op {
        SketchDirectOp::VertexTangent { point_index, .. } => {
            let turn_deg = wrap_deg(*values.first().unwrap_or(&0.0));
            let softness = values.get(1).copied().unwrap_or(1.0).clamp(0.0, VERTEX_SCALE_MAX);
            base_splines
                .iter()
                .map(|s| {
                    let mut handles: Vec<[f64; 2]> =
                        (0..s.points.len()).map(|i| vertex_handle_at(&s.handles, s.smooth, i)).collect();
                    if *point_index < handles.len() {
                        handles[*point_index] = [if turn_deg.abs() < 1e-6 { 0.0 } else { turn_deg }, softness];
                    }
                    let handles = normalize_handles(handles, s.smooth);
                    SketchSpline { handles, ..s.clone() }
                })
                .collect()
        }
        SketchDirectOp::Move { allow_z, .. } => {
            let dx = values.first().copied().unwrap_or(0.0);
            let dy = values.get(1).copied().unwrap_or(0.0);
            let dz = if *allow_z { values.get(2).copied().unwrap_or(0.0) } else { 0.0 };
            let map = |p: [f64; 2]| [p[0] + dx, p[1] + dy];
            base_splines
                .iter()
                .map(|s| {
                    if !picked_points.is_empty() {
                        let points = s
                            .points
                            .iter()
                            .enumerate()
                            .map(|(i, p)| if picked_points.contains(&i) { map(*p) } else { *p })
                            .collect();
                        return SketchSpline { points, ..s.clone() };
                    }
                    let next_z = s.z + dz;
                    let z = if modeling || s.plane.is_some() { next_z } else { next_z.max(0.0) };
                    if let Some(txt) = &s.text {
                        let mut out = txt.clone();
                        out.center = map(txt.center);
                        return SketchSpline { z, ..text_spline(s, out) };
                    }
                    if let Some(shape) = s.shape {
                        let mut out = shape;
                        out.center = map(shape.center);
                        return SketchSpline { z, ..shaped(s, out) };
                    }
                    SketchSpline { z, points: s.points.iter().map(|p| map(*p)).collect(), ..s.clone() }
                })
                .collect()
        }
        SketchDirectOp::Tilt { origin_3d, axis_vec, .. } => {
            let deg = values.first().copied().unwrap_or(0.0);
            base_splines.iter().map(|s| tilt_spline_about(s, *origin_3d, *axis_vec, deg)).collect()
        }
        SketchDirectOp::Rotate { .. } => {
            let deg = values.first().copied().unwrap_or(0.0);
            let (sn, cs) = deg.to_radians().sin_cos();
            let map = |p: [f64; 2]| {
                let (x, y) = (p[0] - mid[0], p[1] - mid[1]);
                [mid[0] + x * cs - y * sn, mid[1] + x * sn + y * cs]
            };
            base_splines
                .iter()
                .map(|s| {
                    if !picked_points.is_empty() {
                        let points = s
                            .points
                            .iter()
                            .enumerate()
                            .map(|(i, p)| if picked_points.contains(&i) { map(*p) } else { *p })
                            .collect();
                        return SketchSpline { points, ..s.clone() };
                    }
                    if let Some(txt) = &s.text {
                        let mut out = txt.clone();
                        out.center = map(txt.center);
                        out.turn = ((txt.turn + deg) * 1000.0).round() / 1000.0;
                        return text_spline(s, out);
                    }
                    if let Some(shape) = s.shape {
                        let mut out = shape;
                        out.center = map(shape.center);
                        out.turn = shape.turn + deg;
                        return shaped(s, out);
                    }
                    SketchSpline { points: s.points.iter().map(|p| map(*p)).collect(), ..s.clone() }
                })
                .collect()
        }
        SketchDirectOp::Scale { uniform, .. } => {
            let sx = values.first().copied().unwrap_or(1.0).clamp(0.02, 50.0);
            let sy = if *uniform { sx } else { values.get(1).copied().unwrap_or(sx).clamp(0.02, 50.0) };
            let ratio = sx.min(sy);
            let map = |p: [f64; 2]| [mid[0] + (p[0] - mid[0]) * sx, mid[1] + (p[1] - mid[1]) * sy];
            base_splines
                .iter()
                .map(|s| {
                    if !picked_points.is_empty() {
                        let points = s
                            .points
                            .iter()
                            .enumerate()
                            .map(|(i, p)| if picked_points.contains(&i) { map(*p) } else { *p })
                            .collect();
                        return SketchSpline { points, ..s.clone() };
                    }
                    if let Some(txt) = &s.text {
                        let mut out = txt.clone();
                        out.center = map(txt.center);
                        out.size = (txt.size * sx).clamp(2.0, 400.0);
                        return text_spline(s, out);
                    }
                    if let Some(shape) = s.shape {
                        let mut out = shape;
                        out.center = map(shape.center);
                        out.size = match shape.kind {
                            ShapeKind::Rect => [(shape.size[0] * sx).max(0.5), (shape.size[1] * sy).max(0.5)],
                            ShapeKind::Circle | ShapeKind::Polygon => {
                                let (rx0, ry0) = shape.radii();
                                let rx = (rx0 * sx).max(0.5);
                                let ry = (ry0 * sy).max(0.5);
                                if (rx - ry).abs() <= 1e-4 * rx.max(ry).max(1.0) { [rx, 0.0] } else { [rx, ry] }
                            }
                            ShapeKind::Arc => [(shape.size[0] * sx).max(0.5), shape.size[1]],
                            _ => [(shape.size[0] * sx).max(0.5), (shape.size[1] * sy).max(0.5)],
                        };
                        out.corner = if shape.kind == ShapeKind::Spiral {
                            shape.corner
                        } else {
                            shape.corner * ratio
                        };
                        if shape.kind == ShapeKind::Spiral {
                            out.height = shape.height * sx;
                        }
                        return shaped(s, out);
                    }
                    SketchSpline { points: s.points.iter().map(|p| map(*p)).collect(), ..s.clone() }
                })
                .collect()
        }
    }
}

/// Activate inline textual dimension input (`Tab`) during sketch creation or Sheet/Wall editing,
/// or cycle to the next field.
pub fn enter_or_tab(cx: &mut Cx, state: &AppState, pane: PaneId, reverse: bool) -> bool {
    if !editing(state) {
        return false;
    }
    let already_open = session::with(|s| {
        if let Some(entry) = s.sketch.dim_entry.as_mut() {
            entry.input.focus_next(reverse);
            if let SketchDimMode::SplineSegment { from } = entry.mode {
                s.sketch.hover = Some(spline_dim_target(from, &entry.input));
            }
            return true;
        }
        false
    });
    if already_open {
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
        return true;
    }
    let d_now = draft();
    let in_draw = active(state) && (!d_now.points.is_empty() || shape_in_progress(&d_now));
    if !in_draw && sheet_target(state, &d_now).is_some() {
        let focus = if d_now.lift.as_ref().is_some_and(|l| l.sheet_thickness.is_some())
            || matches!(d_now.hover_widget, Some(HoverWidget::SheetThickness { .. }))
        {
            1
        } else {
            0
        };
        return open_wall_dim_entry(cx, state, focus);
    }
    if !active(state) {
        return false;
    }
    let changed = session::with(|s| {
        if let Some(entry) = s.sketch.dim_entry.as_mut() {
            entry.input.focus_next(reverse);
            if let SketchDimMode::SplineSegment { from } = entry.mode {
                s.sketch.hover = Some(spline_dim_target(from, &entry.input));
            }
            return true;
        }
        let d = s.sketch.clone();
        // Lock the active workplane if no stroke is locked yet.
        let already_locked = !d.points.is_empty() || shape_in_progress(&d);
        let wp = resolve_workplane(state, pane, &d, d.hover_surface);
        if !already_locked {
            let surf_obj = d.hover_surface.and_then(|(_, el)| state.plate.parts.iter().find(|p| p.element == Some(el)).map(|p| p.object.clone()));
            s.sketch.draw_plane = wp.plane;
            s.sketch.draw_z = if wp.on_surface || wp.plane.is_some() { Some(wp.z) } else { None };
            s.sketch.draw_on_surface = wp.on_surface;
            s.sketch.draw_surface_target = if wp.on_surface { surf_obj } else { None };
            s.sketch.draw_label = wp.label;
        }
        let fallback_pt = if wp.plane.is_none() { origin(state) } else { [0.0, 0.0] };
        let cur_hover = d.hover.unwrap_or(fallback_pt);
        let anchor_pt = d.anchor.or_else(|| d.shape_points.first().copied()).unwrap_or(cur_hover);

        if d.text_mode {
            let sz = d.anchor.map_or(d.text_size, |a| drawn_text(&d, a, cur_hover).size);
            s.sketch.dim_entry = Some(SketchDimEntry {
                mode: SketchDimMode::Text { center: anchor_pt },
                input: DimInput::new(vec![DimField::mm("Size", sz, 2.0, 200.0)]),
            });
            s.sketch.hover = Some(anchor_pt);
            return true;
        }

        if let Some(kind) = d.shape {
            let live = preview_shape(&d, d.hover);
            let entry = match kind {
                ShapeKind::Rect => {
                    let (w, h, turn, centered, dir) = if let Some(sh) = live {
                        if effective_rect_mode(&d) == RectMode::Center || (d.anchor.is_none() && d.shape_points.is_empty()) {
                            (sh.size[0], sh.size[1], sh.turn, true, [1.0, 1.0])
                        } else if d.rect_mode == RectMode::ThreePoint && d.shape_points.len() == 2 {
                            let p0 = d.shape_points[0];
                            let p1 = d.shape_points[1];
                            let (s0, c0) = sh.turn.to_radians().sin_cos();
                            let v = [-s0, c0];
                            let h_sign = ((cur_hover[0] - p0[0]) * v[0] + (cur_hover[1] - p0[1]) * v[1]).signum();
                            let w_sign = ((p1[0] - p0[0]) * c0 + (p1[1] - p0[1]) * s0).signum();
                            (sh.size[0], sh.size[1], sh.turn, false, [if w_sign < 0.0 { -1.0 } else { 1.0 }, if h_sign < 0.0 { -1.0 } else { 1.0 }])
                        } else {
                            let dx = cur_hover[0] - anchor_pt[0];
                            let dy = cur_hover[1] - anchor_pt[1];
                            (sh.size[0], sh.size[1], 0.0, false, [if dx < -1e-4 { -1.0 } else { 1.0 }, if dy < -1e-4 { -1.0 } else { 1.0 }])
                        }
                    } else {
                        let centered = effective_rect_mode(&d) == RectMode::Center || (d.anchor.is_none() && d.shape_points.is_empty());
                        let dx = cur_hover[0] - anchor_pt[0];
                        let dy = cur_hover[1] - anchor_pt[1];
                        (20.0, 20.0, 0.0, centered, [if dx < -1e-4 { -1.0 } else { 1.0 }, if dy < -1e-4 { -1.0 } else { 1.0 }])
                    };
                    SketchDimEntry {
                        mode: SketchDimMode::Rect { anchor: anchor_pt, centered, dir, turn },
                        input: DimInput::new(vec![
                            DimField::mm("W", w, 1.0, 500.0),
                            DimField::mm("H", h, 1.0, 500.0),
                        ]),
                    }
                }
                ShapeKind::Circle => {
                    let two_pt = effective_circle_mode(&d) == CircleMode::TwoPoint && (d.anchor.is_some() || !d.shape_points.is_empty());
                    let dx = cur_hover[0] - anchor_pt[0];
                    let dy = cur_hover[1] - anchor_pt[1];
                    let dl = dx.hypot(dy);
                    let dir = if dl > 1e-4 { [dx / dl, dy / dl] } else { [1.0, 0.0] };
                    let elliptical = live.is_some_and(|sh| !sh.is_circular());
                    let (rx, ry) = live.map_or((10.0, 10.0), |sh| sh.radii());
                    let center = if two_pt { anchor_pt } else { live.map_or(anchor_pt, |sh| sh.center) };
                    let fields = if elliptical {
                        if two_pt {
                            vec![DimField::mm("W", rx * 2.0, 2.0, 500.0), DimField::mm("H", ry * 2.0, 2.0, 500.0)]
                        } else {
                            vec![DimField::mm("Rx", rx, 1.0, 250.0), DimField::mm("Ry", ry, 1.0, 250.0)]
                        }
                    } else if two_pt {
                        vec![DimField::mm("Ø", rx * 2.0, 2.0, 500.0)]
                    } else {
                        vec![DimField::mm("R", rx, 1.0, 250.0)]
                    };
                    SketchDimEntry {
                        mode: SketchDimMode::Circle { anchor: center, two_point: two_pt, dir, elliptical },
                        input: DimInput::new(fields),
                    }
                }
                ShapeKind::Arc => {
                    let (center, r, start_deg, sweep) = if let Some(sh) = live {
                        (sh.center, sh.size[0], sh.turn, sh.size[1])
                    } else {
                        (anchor_pt, 15.0, 0.0, 90.0)
                    };
                    SketchDimEntry {
                        mode: SketchDimMode::Arc { center, start_deg, ccw: sweep >= 0.0 },
                        input: DimInput::new(vec![
                            DimField::mm("R", r, 1.0, 250.0),
                            DimField::deg("∠", sweep.abs(), 5.0, 355.0),
                        ]),
                    }
                }
                ShapeKind::Polygon => {
                    let edge_mode = effective_poly_mode(&d) == PolyMode::Edge && (d.anchor.is_some() || !d.shape_points.is_empty());
                    let dx = cur_hover[0] - anchor_pt[0];
                    let dy = cur_hover[1] - anchor_pt[1];
                    let dl = dx.hypot(dy);
                    let dir = if dl > 1e-4 { [dx / dl, dy / dl] } else { [1.0, 0.0] };
                    let sides = d.sides.clamp(3, 32);
                    let (val0, label0, turn) = if edge_mode {
                        let edge = if dl >= 1.0 { dl } else { 15.0 };
                        (edge, "Edge", 0.0)
                    } else {
                        let r = live.map_or(12.0, |sh| sh.size[0]);
                        let t = live.map_or(0.0, |sh| sh.turn);
                        (r, "R", t)
                    };
                    SketchDimEntry {
                        mode: SketchDimMode::Polygon { anchor: anchor_pt, edge_mode, dir, turn },
                        input: DimInput::new(vec![
                            DimField::mm(label0, val0, 1.0, 250.0),
                            DimField::count("Sides", sides, 3, 32),
                        ]),
                    }
                }
                ShapeKind::Star => {
                    let sides = d.sides.clamp(3, 32);
                    let (r_out, r_in, turn) = live.map_or((15.0, 6.8, 0.0), |sh| (sh.size[0], sh.size[1], sh.turn));
                    SketchDimEntry {
                        mode: SketchDimMode::Star { center: anchor_pt, turn },
                        input: DimInput::new(vec![
                            DimField::mm("R", r_out, 1.0, 250.0),
                            DimField::mm("Inner", r_in, 0.5, 249.0),
                            DimField::count("Pts", sides, 3, 32),
                        ]),
                    }
                }
                ShapeKind::Spiral => {
                    let in_stage2 = d.spiral_stage2.is_some();
                    let (center, r_out, r_in, turns, turn, cw, height) = live.map_or(
                        (anchor_pt, 20.0, 3.0, d.spiral_turns.clamp(0.25, 20.0), 0.0, d.spiral_cw, d.spiral_height),
                        |sh| (sh.center, sh.size[0], sh.size[1], sh.corner.clamp(0.25, 20.0), sh.turn, sh.sides == 1, sh.height),
                    );
                    let mut input = DimInput::new(vec![
                        DimField::mm("R", r_out, 1.0, 250.0),
                        DimField::mm("Inner", r_in, 0.0, 250.0),
                        DimField::unit("Turns", "", turns, 0.25, 20.0, 2, 0.25),
                        DimField::mm("Height", height, -500.0, 500.0),
                    ]);
                    if in_stage2 {
                        input.focus = 3;
                    }
                    SketchDimEntry {
                        mode: SketchDimMode::Spiral { center, turn, cw },
                        input,
                    }
                }
            };
            s.sketch.dim_entry = Some(entry);
            return true;
        }

        // Freeform spline / polyline: if no point placed yet, start at hover/origin, then enter exact segment (Len, Angle°).
        let from = if let Some(&last) = s.sketch.points.last() {
            last
        } else {
            s.sketch.points.push(cur_hover);
            cur_hover
        };
        let dx = cur_hover[0] - from[0];
        let dy = cur_hover[1] - from[1];
        let d_len = dx.hypot(dy);
        let (len, ang) = if d_len >= 0.5 {
            (d_len, dy.atan2(dx).to_degrees())
        } else {
            (20.0, 0.0)
        };
        let input = DimInput::new(vec![
            DimField::mm("Len", len, 0.5, 500.0),
            DimField::deg("∠", ang, -360.0, 360.0),
        ]);
        let next = spline_dim_target(from, &input);
        s.sketch.hover = Some(next);
        s.sketch.dim_entry = Some(SketchDimEntry {
            mode: SketchDimMode::SplineSegment { from },
            input,
        });
        true
    });
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    }
    changed
}

/// Commit the sketch object, spline segment, or Sheet/Wall currently being edited via Tab textual input.
pub fn commit_dim_input(cx: &mut Cx, state: &AppState) -> bool {
    if !active(state) && !wall_dim_active() {
        return false;
    }
    let taken = session::with(|s| {
        let mut entry = s.sketch.dim_entry.take()?;
        entry.input.finalize();
        let cur_pl = s.sketch.draw_plane;
        let cur_z = s.sketch.draw_z.unwrap_or(s.sketch.z);
        Some((entry, cur_pl, cur_z, s.sketch.clone()))
    });
    let Some((entry, cur_pl, cur_z, d_snap)) = taken else { return false };
    match &entry.mode {
        SketchDimMode::WallParams { instance, solid, make } => {
            let next = wall_make_from_dim(make, &entry.input);
            if next != *make {
                cx.action(PartAction::SketchRemake {
                    instance: instance.clone(),
                    name: solid.clone(),
                    make: next,
                });
            } else {
                cx.action(PartAction::SketchPreview(None));
            }
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            true
        }
        SketchDimMode::SplineSegment { from } => {
            let pt = spline_dim_target(*from, &entry.input);
            session::with(|s| {
                let same = s.sketch.points.last().is_some_and(|l| (l[0] - pt[0]).hypot(l[1] - pt[1]) < SAME_POINT);
                if !same {
                    s.sketch.points.push(pt);
                }
                s.sketch.hover = Some(pt);
                s.sketch.snapped = None;
            });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            true
        }
        SketchDimMode::Text { center } => {
            let txt = draft_text_template(&d_snap, *center, entry.input.value(0));
            let points = txt.bounding_box_points();
            let instance = target(state);
            let name = next_spline_name(state, &instance);
            let k = (instance.clone(), name.clone());
            let base = SketchSpline {
                instance: instance.clone(),
                name,
                points: points.clone(),
                z: cur_z,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                text: Some(txt.clone()),
                plane: cur_pl,
                project: None,
            };
            let text_len = txt.text.len();
            session::with(|s| {
                if let Some(host) = s.sketch.draw_surface_target.take() {
                    s.sketch.surface_hosts.insert(k.clone(), host);
                }
                clear_shape_progress(&mut s.sketch);
                s.sketch.text_size = txt.size;
                s.sketch.sketch = Some(instance.clone());
                s.sketch.selected = vec![k.clone()];
                s.sketch.fills = vec![k.clone()];
                s.sketch.selected_regions.clear();
                s.sketch.selected_segments.clear();
                s.sketch.selected_end = None;
                s.sketch.picked = None;
                s.sketch.picked_points.clear();
                s.sketch.hover = None;
                s.sketch.snapped = None;
                s.sketch.text_edit = Some(ActiveTextEdit {
                    key: k,
                    base,
                    current: txt.clone(),
                    pane: state.view.active_plate(),
                    cursor: text_len,
                    anchor: 0,
                    desired_x: None,
                    dragging: false,
                    is_new: true,
                    from_3d: false,
                    blink_epoch: Cx::time_now(),
                    undo_stack: Vec::new(),
                });
            });
            cx.action(PartAction::SketchAdd {
                instance,
                section: SketchSection {
                    z: cur_z,
                    points,
                    smooth: false,
                    closed: true,
                    handles: Vec::new(),
                    shape: None,
                    text: Some(txt),
                    plane: cur_pl,
                },
            });
            cx.action(ShellAction::SetTool(Tool::Select));
            cx.set_key_focus(Area::Empty);
            super::sync_creation_ime(cx);
            cx.set_cursor(MouseCursor::Text);
            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport), ids!(part_gizmo), ids!(ai_prompt)]);
            true
        }
        _ => {
            if let Some(shape) = dim_entry_shape(&entry) {
                if let SketchDimMode::Polygon { .. } = &entry.mode {
                    session::with(|s| { s.sketch.sides = shape.sides; });
                } else if let SketchDimMode::Star { .. } = &entry.mode {
                    session::with(|s| { s.sketch.sides = shape.sides; });
                }
                let _ = commit_shape(cx, state, shape, cur_pl, cur_z);
                true
            } else {
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                false
            }
        }
    }
}

/// Append OS text input into the active sketch dimension field.
pub fn handle_text_input(cx: &mut Cx, state: &AppState, text: &str) -> bool {
    if !active(state) && !wall_dim_active() {
        return false;
    }
    let mut changed = false;
    let mut preview_entry: Option<SketchDimEntry> = None;
    let handled = session::with(|s| {
        let Some(entry) = s.sketch.dim_entry.as_mut() else { return false };
        if entry.input.push_str(text) {
            changed = true;
            if let SketchDimMode::SplineSegment { from } = entry.mode {
                s.sketch.hover = Some(spline_dim_target(from, &entry.input));
            } else if matches!(entry.mode, SketchDimMode::WallParams { .. }) {
                preview_entry = Some(entry.clone());
            }
        }
        true
    });
    if let Some(entry) = preview_entry {
        emit_wall_dim_preview(cx, &entry);
    }
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    }
    handled
}

/// Activate a specific sketch creation tool (used by keyboard shortcuts).
pub fn activate_tool(cx: &mut Cx, shape: Option<ShapeKind>, smooth: bool, text_mode: bool, sides: Option<u32>) {
    edit(cx, |d| {
        clear_shape_progress(d);
        d.text_mode = text_mode;
        d.smooth = smooth;
        d.shape = shape;
        if let Some(s) = sides {
            d.sides = s;
        }
        if shape.is_some() || text_mode {
            d.points.clear();
        }
    });
    cx.action(ShellAction::SetTool(Tool::Sketch));
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// Activate a sketch drawing tool, or if the same tool is already active, cycle through its
/// creation-mode sub-options on a fresh key press (`!is_repeat`):
/// - Line (`Ctrl+L`): Polyline ↔ Spline
/// - Circle (`Ctrl+O`): Center → 2-Point → 3-Point → Tangent
/// - Rectangle (`Ctrl+Q`): Corner → Center → 3-Point
/// - Arc (`Ctrl+A`): 3-Point → Center → Tangent
/// - Polygon (`Ctrl+G`): Inscribed → Circumscribed → Edge
/// - Spiral (`Ctrl+S`): CCW ↔ CW
pub fn activate_or_cycle_tool(
    cx: &mut Cx,
    current_tool: Tool,
    shape: Option<ShapeKind>,
    smooth: bool,
    text_mode: bool,
    sides: Option<u32>,
    is_repeat: bool,
) {
    let already_active = current_tool == Tool::Sketch && session::with(|s| {
        let d = &s.sketch;
        if text_mode {
            d.text_mode
        } else if shape.is_some() {
            !d.text_mode && d.shape == shape
        } else if !smooth {
            // `L` activates Polyline from other tools, then cycles Polyline ↔ Spline on repeat presses.
            !d.text_mode && d.shape.is_none()
        } else {
            !d.text_mode && d.shape.is_none() && d.smooth
        }
    });
    if already_active {
        if !is_repeat && !(!text_mode && shape.is_none() && smooth) {
            let _ = cycle_shape_mode(cx);
        }
        return;
    }
    activate_tool(cx, shape, smooth, text_mode, sides);
}

/// Cycle the active sketch tool's creation method (`Space` or repeated tool shortcut while
/// sketching a Line/Spline, Circle, Arc, Rectangle, Polygon/Triangle, or Spiral).
pub fn cycle_shape_mode(cx: &mut Cx) -> bool {
    let label = session::with(|s| {
        let d = &mut s.sketch;
        if d.text_mode {
            return None;
        }
        let next_label = match d.shape {
            None => {
                d.smooth = !d.smooth;
                if d.smooth { "Spline".to_string() } else { "Polyline".to_string() }
            }
            Some(ShapeKind::Circle) => {
                d.circle_mode = match d.circle_mode {
                    CircleMode::Center => CircleMode::TwoPoint,
                    CircleMode::TwoPoint => CircleMode::ThreePoint,
                    CircleMode::ThreePoint => CircleMode::Tangent,
                    CircleMode::Tangent => CircleMode::Center,
                };
                format!("Circle: {}", d.circle_mode.label())
            }
            Some(ShapeKind::Arc) => {
                d.arc_mode = match d.arc_mode {
                    ArcMode::ThreePoint => ArcMode::Center,
                    ArcMode::Center => ArcMode::Tangent,
                    ArcMode::Tangent => ArcMode::ThreePoint,
                };
                format!("Arc: {}", d.arc_mode.label())
            }
            Some(ShapeKind::Rect) => {
                d.rect_mode = match d.rect_mode {
                    RectMode::Corner => RectMode::Center,
                    RectMode::Center => RectMode::ThreePoint,
                    RectMode::ThreePoint => RectMode::Corner,
                };
                format!("Rectangle: {}", d.rect_mode.label())
            }
            Some(ShapeKind::Polygon) => {
                d.poly_mode = match d.poly_mode {
                    PolyMode::Inscribed => PolyMode::Circumscribed,
                    PolyMode::Circumscribed => PolyMode::Edge,
                    PolyMode::Edge => PolyMode::Inscribed,
                };
                format!("Polygon: {}", d.poly_mode.label())
            }
            Some(ShapeKind::Spiral) => {
                d.spiral_cw = !d.spiral_cw;
                format!("Spiral: {}", if d.spiral_cw { "CW" } else { "CCW" })
            }
            _ => return None,
        };
        if d.shape.is_some() || d.points.is_empty() {
            clear_shape_progress(d);
        }
        s.hint = next_label.clone();
        Some(next_label)
    });
    if label.is_some() {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport), ids!(model_ui)]);
        true
    } else {
        false
    }
}

/// Handle Tab / Enter / Escape / Backspace / Arrow / numeric keys for sketch textual dimension input.
pub fn handle_key_event(
    cx: &mut Cx,
    state: &AppState,
    pane: PaneId,
    key: KeyCode,
    mods: KeyModifiers,
    repeat: bool,
    allow_char_keys: bool,
) -> bool {
    if !editing(state) {
        return false;
    }
    if key == KeyCode::Tab && !mods.control && !mods.logo && !mods.alt {
        if !repeat {
            return enter_or_tab(cx, state, pane, mods.shift);
        }
        return text_input_active() || active(state) || sheet_target(state, &draft()).is_some();
    }
    if !text_input_active() {
        if key == KeyCode::Space
            && !repeat
            && active(state)
            && !mods.control
            && !mods.logo
            && !mods.alt
            && !mods.shift
            && state.print.showing().is_none()
        {
            return cycle_shape_mode(cx);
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
                let was_wall = wall_dim_active();
                if was_wall {
                    session::with(|s| { s.sketch.dim_entry = None; });
                    cx.action(PartAction::SketchPreview(None));
                } else {
                    session::with(|s| {
                        s.sketch.points.clear();
                        s.sketch.hover_close = false;
                        clear_shape_progress(&mut s.sketch);
                    });
                    cx.action(ShellAction::SetTool(Tool::Select));
                    if state.ui.gizmo != GizmoMode::Off {
                        cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
                    }
                }
                cx.set_cursor(MouseCursor::Default);
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
            }
            true
        }
        KeyCode::KeyA if mods.is_primary() && !mods.alt && !mods.shift => {
            if session::with(|s| s.sketch.dim_entry.as_mut().is_some_and(|e| e.input.select_all())) {
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            true
        }
        KeyCode::Backspace => {
            let mut preview_entry: Option<SketchDimEntry> = None;
            let changed = session::with(|s| {
                let Some(entry) = s.sketch.dim_entry.as_mut() else { return false };
                let ok = entry.input.backspace();
                if ok {
                    if let SketchDimMode::SplineSegment { from } = entry.mode {
                        s.sketch.hover = Some(spline_dim_target(from, &entry.input));
                    } else if matches!(entry.mode, SketchDimMode::WallParams { .. }) {
                        preview_entry = Some(entry.clone());
                    }
                }
                ok
            });
            if let Some(entry) = preview_entry {
                emit_wall_dim_preview(cx, &entry);
            }
            if changed {
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            true
        }
        KeyCode::ArrowUp | KeyCode::ArrowDown => {
            let sign = if key == KeyCode::ArrowUp { 1.0 } else { -1.0 };
            let mut preview_entry: Option<SketchDimEntry> = None;
            let changed = session::with(|s| {
                let Some(entry) = s.sketch.dim_entry.as_mut() else { return false };
                let ok = entry.input.nudge(sign, mods);
                if ok {
                    if let SketchDimMode::SplineSegment { from } = entry.mode {
                        s.sketch.hover = Some(spline_dim_target(from, &entry.input));
                    } else if matches!(entry.mode, SketchDimMode::WallParams { .. }) {
                        preview_entry = Some(entry.clone());
                    }
                }
                ok
            });
            if let Some(entry) = preview_entry {
                emit_wall_dim_preview(cx, &entry);
            }
            if changed {
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            true
        }
        _ if !mods.control && !mods.logo && !mods.alt => {
            if allow_char_keys {
                let mut preview_entry: Option<SketchDimEntry> = None;
                let changed = session::with(|s| {
                    let Some(entry) = s.sketch.dim_entry.as_mut() else { return false };
                    let ok = entry.input.push_key(key, mods);
                    if ok {
                        if let SketchDimMode::SplineSegment { from } = entry.mode {
                            s.sketch.hover = Some(spline_dim_target(from, &entry.input));
                        } else if matches!(entry.mode, SketchDimMode::WallParams { .. }) {
                            preview_entry = Some(entry.clone());
                        }
                    }
                    ok
                });
                if let Some(entry) = preview_entry {
                    emit_wall_dim_preview(cx, &entry);
                }
                if changed {
                    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                }
                changed
            } else {
                true
            }
        }
        _ => false,
    }
}

/// Whether splines and sketch extrusion handles are picked and changed here (the Select tool
/// outside Paint/Sculpt/Force, or the sketch tool, in Design).
pub fn editing(state: &AppState) -> bool {
    state.modeling()
        && matches!(state.tool, Tool::Select | Tool::Sketch)
        && !(state.tool == Tool::Select && matches!(state.ui.gizmo, GizmoMode::Paint | GizmoMode::Sculpt | GizmoMode::Force))
        && state.ui.in_mode(PlateMode::Design)
        && !state.slice_blocks_edits()
}

/// The tool's draft, for the overlay and the tool's rows.
pub fn draft() -> SketchDraft {
    session::with(|s| s.sketch.clone())
}

/// Change the draft and redraw the overlay; with `rows`, the Plate's body too (the tool's rows
/// show the draft: the plane's height, the splines selected).
pub fn edit(cx: &mut Cx, f: impl FnOnce(&mut SketchDraft)) {
    session::with(|s| f(&mut s.sketch));
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

/// A spline as a change under way began with it (its snapshot), else as the plate (or pending
/// inset cache) has it.
fn look(state: &AppState, d: &SketchDraft, key: &Key) -> Option<SketchSpline> {
    d.change
        .as_ref()
        .and_then(|e| e.base.iter().find(|s| s.instance == key.0 && s.name == key.1))
        .cloned()
        .or_else(|| find_live(state, d, key).map(std::borrow::Cow::into_owned))
}

/// The splines a change would start from: the selected ones and the picked points' one.
fn base(state: &AppState, d: &SketchDraft) -> Vec<SketchSpline> {
    d.selected.iter().chain(d.picked.iter()).filter_map(|k| find_live(state, d, k).map(std::borrow::Cow::into_owned)).collect()
}

pub fn find<'a>(state: &'a AppState, key: &Key) -> Option<&'a SketchSpline> {
    state.plate.sketches.iter().find(|s| s.instance == key.0 && s.name == key.1)
}

/// Look up `key` in `state.plate.sketches`, falling back to `d.pending_inset_splines` while a
/// freshly committed inset edit is still compiling on the model worker.
pub fn find_live<'a>(state: &'a AppState, d: &SketchDraft, key: &Key) -> Option<std::borrow::Cow<'a, SketchSpline>> {
    if let Some(s) = find(state, key) {
        Some(std::borrow::Cow::Borrowed(s))
    } else {
        d.pending_inset_splines
            .iter()
            .find(|s| s.instance == key.0 && s.name == key.1)
            .cloned()
            .map(std::borrow::Cow::Owned)
    }
}

/// Whether the freshly committed inset's automatic extrusion gizmo focus is active.
pub fn inset_extrude_focus() -> bool {
    session::with(|s| s.sketch.inset_extrude_focus)
}

/// Clear automatic post-inset extrusion gizmo focus (e.g. when the user explicitly picks a gizmo
/// mode in the pie menu).
pub fn clear_inset_extrude_focus() {
    session::with(|s| s.sketch.inset_extrude_focus = false);
}

pub fn key(s: &SketchSpline) -> Key {
    (s.instance.clone(), s.name.clone())
}

/// The selected splines, as the plate has them.
pub fn selected(state: &AppState) -> Vec<&SketchSpline> {
    draft().selected.iter().filter_map(|k| find(state, k)).collect()
}

/// The selected splines, falling back to `pending_inset_splines` for freshly committed inset
/// curves whose async rebuild has not landed in `state.plate.sketches` yet.
pub fn selected_or_pending_inset(state: &AppState) -> Vec<SketchSpline> {
    let d = draft();
    d.selected
        .iter()
        .filter_map(|k| {
            find(state, k).cloned().or_else(|| {
                d.pending_inset_splines
                    .iter()
                    .find(|s| s.instance == k.0 && s.name == k.1)
                    .cloned()
            })
        })
        .collect()
}

/// Whether the current 2D sketch selection (curves, freshly committed inset areas, or selected
/// fill regions) can immediately trigger an Inset (`I`) operation.
pub fn can_inset_selection(state: &AppState) -> bool {
    if selected_or_pending_inset(state)
        .iter()
        .any(|s| s.text.is_none() && s.points.len() >= 2)
    {
        return true;
    }
    let d = draft();
    if !d.selected_regions.is_empty() {
        let arr = arrangement(state);
        return d.selected_regions.iter().any(|rid| arr.region(*rid).is_some());
    }
    false
}

/// The sketch a new spline goes to: the selected spline's, else the one drawn into last (if it is
/// not occupied by a non-sketch part), else a new one (`sketch1`, `sketch2`, ... free among the
/// plate's scripts).
pub fn target(state: &AppState) -> String {
    if let Some(s) = selected_or_pending_inset(state).first() {
        return s.instance.clone();
    }
    let non_sketch_part = |n: &str| {
        state.plate.parts.iter().any(|p| p.script == n)
            && !state.plate.sketches.iter().any(|s| s.instance == n)
    };
    if let Some(name) = session::with(|s| s.sketch.sketch.clone()) {
        if !non_sketch_part(&name) {
            return name;
        }
    }
    let taken = |n: &str| state.plate.parts.iter().any(|p| p.script == n) || state.plate.sketches.iter().any(|s| s.instance == n);
    (1..).map(|i| format!("sketch{i}")).find(|n| !taken(n)).unwrap()
}

/// The name `PartAction::SketchAdd` will assign to the next spline added to `instance`
/// (matches `fab_model::sketch::Sketch::free_name("spline")`).
pub fn next_spline_name(state: &AppState, instance: &str) -> String {
    (1..)
        .map(|i| format!("spline{i}"))
        .find(|n| {
            !state.plate.sketches.iter().any(|s| s.instance == instance && s.name == *n)
                && !state.plate.sketch_solids.iter().any(|(i, s, _)| i == instance && s == n)
        })
        .unwrap()
}

/// The point (plate mm) on the plane at height `z` under the pointer, kept over the bed in
/// Print (Design has no plate). None off the plane in front of the eye.
pub fn on_plane(state: &AppState, rect: Rect, pos: DVec2, z: f64, pane: PaneId) -> Option<[f64; 2]> {
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(pos);
    let t = (z as f32 * 0.001 - ray.origin.z) / ray.dir.z;
    let p = ray.origin + ray.dir * t;
    if ray.dir.z.abs() < 1e-6 || t <= 0.0 || !p.is_finite() {
        return None;
    }
    let (lo, hi) = (state.plate.bed_min, state.plate.bed_max);
    let p = [p.x as f64 * 1000.0, p.y as f64 * 1000.0];
    // Design models free of the plate: only Print keeps a point over the bed
    Some(if hi[0] > lo[0] && hi[1] > lo[1] && !state.modeling() { std::array::from_fn(|k| p[k].clamp(lo[k], hi[k])) } else { p })
}

/// The point (plate mm) on `plane` at local offset `z` under the pointer (`plane == None`
/// delegates to [`on_plane`]).
pub fn on_plane_frame(state: &AppState, rect: Rect, pos: DVec2, plane: Option<SketchPlane>, z: f64, pane: PaneId) -> Option<[f64; 2]> {
    let Some(pl) = plane else {
        return on_plane(state, rect, pos, z, pane);
    };
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(pos);
    let o = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
    let d = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
    let denom = d[0] * pl.normal[0] + d[1] * pl.normal[1] + d[2] * pl.normal[2];
    if denom.abs() < 1e-6 {
        return None;
    }
    let p0 = pl.to_plate([0.0, 0.0], z);
    let num = (p0[0] - o[0]) * pl.normal[0] + (p0[1] - o[1]) * pl.normal[1] + (p0[2] - o[2]) * pl.normal[2];
    let t = num / denom;
    if t <= 0.0 || !t.is_finite() {
        return None;
    }
    let hit = [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
    Some(pl.project_plate(hit).0)
}

/// Where a 3D plate point (mm) shows in the view.
pub fn screen_3d(state: &AppState, rect: Rect, pane: PaneId, p3: [f64; 3]) -> Option<DVec2> {
    ViewProjector::new(*state.view.camera(pane), rect).project(vec3((p3[0] * 1e-3) as f32, (p3[1] * 1e-3) as f32, (p3[2] * 1e-3) as f32))
}

/// Where a point on `plane` at local offset `z` (plate mm) shows in the view.
pub fn screen_on(state: &AppState, rect: Rect, pane: PaneId, plane: Option<SketchPlane>, p: [f64; 2], z: f64) -> Option<DVec2> {
    match plane {
        Some(pl) => screen_3d(state, rect, pane, pl.to_plate(p, z)),
        None => screen_3d(state, rect, pane, [p[0], p[1], z]),
    }
}

/// Where a horizontal plate point (mm) shows in the view.
pub fn screen(state: &AppState, rect: Rect, pane: PaneId, p: [f64; 2], z: f64) -> Option<DVec2> {
    screen_3d(state, rect, pane, [p[0], p[1], z])
}

/// Default per-vertex `[turn_deg, scale]` handle for a spline (`smooth`: `[0, 1]`, straight: `[0, 0]`).
pub fn default_vertex_handle(smooth: bool) -> [f64; 2] {
    [0.0, if smooth { 1.0 } else { 0.0 }]
}

/// Resolve per-vertex `[turn_deg, scale]` for vertex `i`.
pub fn vertex_handle_at(handles: &[[f64; 2]], smooth: bool, i: usize) -> [f64; 2] {
    handles.get(i).copied().unwrap_or_else(|| default_vertex_handle(smooth))
}

fn wrap_deg(mut deg: f64) -> f64 {
    deg = ((deg + 180.0).rem_euclid(360.0)) - 180.0;
    if deg <= -180.0 { deg + 360.0 } else { deg }
}

fn angle_delta(a: DVec2, b: DVec2) -> f64 {
    let mut d = b.y.atan2(b.x) - a.y.atan2(a.x);
    if d > std::f64::consts::PI {
        d -= std::f64::consts::TAU;
    } else if d < -std::f64::consts::PI {
        d += std::f64::consts::TAU;
    }
    d
}

fn normalize_handles(handles: Vec<[f64; 2]>, smooth: bool) -> Vec<[f64; 2]> {
    let def = default_vertex_handle(smooth);
    if handles.iter().all(|h| h[0].abs() < 1e-4 && (h[1] - def[1]).abs() < 1e-4) {
        Vec::new()
    } else {
        handles
    }
}

/// Toggle vertex `idx` of a freeform spline between sharp corner (`scale = 0.0`) and smooth
/// (`scale = 1.0`), preserving its tangent rotation angle.
pub fn toggle_vertex_corner(s: &SketchSpline, idx: usize) -> Option<SketchSpline> {
    if s.shape.is_some() || s.text.is_some() || s.points.len() < 3 || idx >= s.points.len() {
        return None;
    }
    let mut handles: Vec<[f64; 2]> =
        (0..s.points.len()).map(|i| vertex_handle_at(&s.handles, s.smooth, i)).collect();
    let [turn_deg, scale] = handles[idx];
    handles[idx] = [turn_deg, if scale > 1e-4 { 0.0 } else { 1.0 }];
    let handles = normalize_handles(handles, s.smooth);
    Some(SketchSpline { handles, ..s.clone() })
}

/// Unit tangent direction at vertex `i` after applying its `turn_deg` rotation (even when `scale == 0`).
pub fn vertex_tangent_dir(points: &[[f64; 2]], handles: &[[f64; 2]], smooth: bool, closed: bool, i: usize) -> [f64; 2] {
    let n = points.len();
    if n < 2 || i >= n {
        return [1.0, 0.0];
    }
    let at = |idx: isize| -> [f64; 2] {
        if closed { points[idx.rem_euclid(n as isize) as usize] } else { points[idx.clamp(0, n as isize - 1) as usize] }
    };
    let prev = at(i as isize - 1);
    let next = at(i as isize + 1);
    let base = [0.5 * (next[0] - prev[0]), 0.5 * (next[1] - prev[1])];
    let len = base[0].hypot(base[1]);
    let unit = if len > 1e-9 { [base[0] / len, base[1] / len] } else { [1.0, 0.0] };
    let [turn_deg, _] = vertex_handle_at(handles, smooth, i);
    let (sn, cs) = turn_deg.to_radians().sin_cos();
    [unit[0] * cs - unit[1] * sn, unit[0] * sn + unit[1] * cs]
}

/// Incoming and outgoing cubic-Hermite tangent vectors `(m_in, m_out)` at vertex `i` (plate mm).
/// Blends smoothly from straight chord tangents at `scale == 0` (pointy, finite curvature) to
/// exact C1 Catmull-Rom at `scale == 1` and wider soft curves for `scale > 1`, rotated by `turn_deg`.
pub fn vertex_tangents(points: &[[f64; 2]], handles: &[[f64; 2]], smooth: bool, closed: bool, i: usize) -> ([f64; 2], [f64; 2]) {
    let n = points.len();
    if n < 3 || i >= n {
        return ([0.0, 0.0], [0.0, 0.0]);
    }
    let at = |idx: isize| -> [f64; 2] {
        if closed { points[idx.rem_euclid(n as isize) as usize] } else { points[idx.clamp(0, n as isize - 1) as usize] }
    };
    let prev = at(i as isize - 1);
    let curr = points[i];
    let next = at(i as isize + 1);
    let d_in = [curr[0] - prev[0], curr[1] - prev[1]];
    let d_out = [next[0] - curr[0], next[1] - curr[1]];
    let m_smooth = [0.5 * (next[0] - prev[0]), 0.5 * (next[1] - prev[1])];
    let [turn_deg, scale] = vertex_handle_at(handles, smooth, i);
    let s = scale.clamp(0.0, 4.0);
    let (in_base, out_base) = if s <= 1.0 {
        (
            [d_in[0] * (1.0 - s) + m_smooth[0] * s, d_in[1] * (1.0 - s) + m_smooth[1] * s],
            [d_out[0] * (1.0 - s) + m_smooth[0] * s, d_out[1] * (1.0 - s) + m_smooth[1] * s],
        )
    } else {
        ([m_smooth[0] * s, m_smooth[1] * s], [m_smooth[0] * s, m_smooth[1] * s])
    };
    let (sn, cs) = turn_deg.to_radians().sin_cos();
    let rot = |v: [f64; 2]| [v[0] * cs - v[1] * sn, v[0] * sn + v[1] * cs];
    (rot(in_base), rot(out_base))
}

/// The points a spline draws through, honoring per-vertex `[turn_deg, scale]` handles:
/// `scale == 0` gives a sharp pointy corner, `scale == 1` gives standard Catmull-Rom, `scale > 1`
/// gives a wider/softer curve, and `turn_deg` rotates the tangents passing through the vertex.
pub fn curve_with_handles(points: &[[f64; 2]], handles: &[[f64; 2]], smooth: bool, closed: bool, per: usize) -> Vec<[f64; 2]> {
    let n = points.len();
    let any_curve = n >= 3 && (smooth || handles.iter().any(|h| h[1] > 1e-6 || h[0].abs() > 1e-4));
    if !any_curve {
        let mut out = points.to_vec();
        if closed && n > 2 {
            out.push(points[0]);
        }
        return out;
    }
    let spans = if closed { n } else { n - 1 };
    let tangents: Vec<([f64; 2], [f64; 2])> = (0..n).map(|i| vertex_tangents(points, handles, smooth, closed, i)).collect();
    let mut out = Vec::with_capacity(spans * per + 1);
    for i in 0..spans {
        let j = (i + 1) % n;
        let (p1, p2) = (points[i], points[j]);
        let h1 = vertex_handle_at(handles, smooth, i);
        let h2 = vertex_handle_at(handles, smooth, j);
        if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
            out.push(p1);
            continue;
        }
        let m1 = tangents[i].1;
        let m2 = tangents[j].0;
        let b1 = [p1[0] + m1[0] / 3.0, p1[1] + m1[1] / 3.0];
        let b2 = [p2[0] - m2[0] / 3.0, p2[1] - m2[1] / 3.0];
        for k in 0..per {
            let t = k as f64 / per as f64;
            let u = 1.0 - t;
            let (u2, t2) = (u * u, t * t);
            let (w0, w1, w2, w3) = (u2 * u, 3.0 * u2 * t, 3.0 * u * t2, t2 * t);
            out.push([
                w0 * p1[0] + w1 * b1[0] + w2 * b2[0] + w3 * p2[0],
                w0 * p1[1] + w1 * b1[1] + w2 * b2[1] + w3 * p2[1],
            ]);
        }
    }
    out.push(if closed { points[0] } else { points[n - 1] });
    out
}

/// The points a spline draws through: smooth, a Catmull-Rom curve (`per` steps a span) through
/// every point, closed or open; straight, its corners. What the view draws and picks.
pub fn curve(points: &[[f64; 2]], smooth: bool, closed: bool, per: usize) -> Vec<[f64; 2]> {
    curve_with_handles(points, &[], smooth, closed, per)
}

/// 3D plate-space polyline (mm) sampled along `s` (for 3D helical spirals, evaluates the exact
/// smooth 3D helix rising linearly along the sketch plane normal from `0` to `height`).
pub fn spline_curve_3d(s: &SketchSpline, per: usize) -> Vec<[f64; 3]> {
    if let Some(sh) = s.shape.filter(|sh| sh.is_3d_spiral()) {
        return sh.spiral_curve_3d(s.plane, s.z, per.max(12) * 2);
    }
    curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, per)
        .into_iter()
        .map(|p| s.point_3d(p, 0.0))
        .collect()
}

/// Screen pixels per mm along `plane`'s local U axis at `anchor_3d` (for top-down height pull fallback).
fn px_per_mm_at(state: &AppState, rect: Rect, pane: PaneId, plane: Option<SketchPlane>, anchor_3d: [f64; 3]) -> f64 {
    let u_vec = plane.map_or([1.0, 0.0, 0.0], |pl| pl.u);
    let p_a = screen_3d(state, rect, pane, anchor_3d);
    let p_b = screen_3d(
        state,
        rect,
        pane,
        [anchor_3d[0] + u_vec[0] * 10.0, anchor_3d[1] + u_vec[1] * 10.0, anchor_3d[2] + u_vec[2] * 10.0],
    );
    match (p_a, p_b) {
        (Some(a), Some(b)) => ((b - a).length() * 0.1).max(0.25),
        _ => 4.0,
    }
}

/// Signed height (mm) along `plane`'s normal from `anchor_3d` computed from pointer `pos` via exact
/// 3D ray-to-axis closest point in oblique/perspective views, falling back cleanly to vertical
/// screen travel in top-down/face-on views looking nearly straight along the normal.
fn pull_axis_height_mm(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    plane: Option<SketchPlane>,
    anchor_3d: [f64; 3],
    start_screen: DVec2,
    px_per_mm: f64,
    pos: DVec2,
) -> f64 {
    let cam = *state.view.camera(pane);
    let view = cam.target - cam.eye;
    let vlen = view.length() as f64;
    let n = plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal);
    let view_dot_n = if vlen > 1e-6 {
        ((view.x as f64 * n[0] + view.y as f64 * n[1] + view.z as f64 * n[2]) / vlen).abs()
    } else {
        1.0
    };
    if view_dot_n < 0.90 {
        let ray = ViewProjector::new(cam, rect).ray(pos);
        let r0 = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
        let d = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
        let w0 = [anchor_3d[0] - r0[0], anchor_3d[1] - r0[1], anchor_3d[2] - r0[2]];
        let b = n[0] * d[0] + n[1] * d[1] + n[2] * d[2];
        let denom = 1.0 - b * b;
        if denom > 1e-3 {
            let c = n[0] * w0[0] + n[1] * w0[1] + n[2] * w0[2];
            let e = d[0] * w0[0] + d[1] * w0[1] + d[2] * w0[2];
            let h = (b * e - c) / denom;
            let t = e + h * b;
            if h.is_finite() && t > 0.0 {
                return h.clamp(-500.0, 500.0);
            }
        }
    }
    (-(pos.y - start_screen.y) / px_per_mm.max(0.25)).clamp(-500.0, 500.0)
}

pub fn centre(points: &[[f64; 2]]) -> [f64; 2] {
    let (lo, hi) = points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
    });
    [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5]
}

/// Rotation- and translation-invariant 2D vertex centroid (falls back to `[0.0; 2]` if empty).
pub fn centroid(points: &[[f64; 2]]) -> [f64; 2] {
    if points.is_empty() {
        return [0.0; 2];
    }
    let n = points.len() as f64;
    let sum = points.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0], a[1] + p[1]]);
    [sum[0] / n, sum[1] / n]
}

/// What a change turns and scales about (plate mm, with its offset and shared 3D plane):
/// the picked points' middle, else the selected splines' (the middle of their middles).
fn middle(state: &AppState, d: &SketchDraft, points: bool) -> Option<([f64; 2], f64, Option<SketchPlane>)> {
    if points {
        let s = look(state, d, d.picked.as_ref()?)?;
        let picked: Vec<[f64; 2]> = d.picked_points.iter().filter_map(|&i| s.points.get(i).copied()).collect();
        return (!picked.is_empty()).then(|| (centroid(&picked), s.z, s.plane));
    }
    let sel: Vec<SketchSpline> = d.selected.iter().filter_map(|k| look(state, d, k)).collect();
    if sel.is_empty() {
        return None;
    }
    let plane = sel[0].plane.filter(|pl| sel.iter().all(|s| s.plane == Some(*pl)));
    let n = sel.len() as f64;
    let (c, z) = sel.iter().fold(([0.0; 2], 0.0), |(c, z), s| {
        let m = centroid(&s.points);
        ([c[0] + m[0] / n, c[1] + m[1] / n], z + s.z / n)
    });
    Some((c, z, plane))
}

/// Screen points per mm along `plane`'s `(u, v, normal)` axes at `c` (offset `z`).
fn per_mm_on(state: &AppState, rect: Rect, pane: PaneId, plane: Option<SketchPlane>, c: [f64; 2], z: f64) -> Option<[DVec2; 3]> {
    let o = screen_on(state, rect, pane, plane, c, z)?;
    Some([
        screen_on(state, rect, pane, plane, [c[0] + 1.0, c[1]], z)? - o,
        screen_on(state, rect, pane, plane, [c[0], c[1] + 1.0], z)? - o,
        screen_on(state, rect, pane, plane, c, z + 1.0)? - o,
    ])
}

/// Screen points per mm along X, Y and Z at `c` (height `z`).
#[allow(dead_code)]
fn per_mm(state: &AppState, rect: Rect, pane: PaneId, c: [f64; 2], z: f64) -> Option<[DVec2; 3]> {
    per_mm_on(state, rect, pane, None, c, z)
}

/// Rotate 3D vector `v` by `deg` degrees right-handedly about unit vector `axis`.
fn rotate_vec_around_axis(v: [f64; 3], axis: [f64; 3], deg: f64) -> [f64; 3] {
    let (sn, cs) = deg.to_radians().sin_cos();
    let k_dot_v = axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2];
    let cx = axis[1] * v[2] - axis[2] * v[1];
    let cy = axis[2] * v[0] - axis[0] * v[2];
    let cz = axis[0] * v[1] - axis[1] * v[0];
    let omc = 1.0 - cs;
    [
        v[0] * cs + cx * sn + axis[0] * k_dot_v * omc,
        v[1] * cs + cy * sn + axis[1] * k_dot_v * omc,
        v[2] * cs + cz * sn + axis[2] * k_dot_v * omc,
    ]
}

fn norm3_unit(v: [f64; 3], fallback: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-9 { [v[0] / l, v[1] / l, v[2] / l] } else { fallback }
}

/// Tilt a 2D sketch spline (including `SketchText` and `SketchShape`) in 3D about `origin_3d`
/// around unit `axis_vec` by `deg` degrees, promoting horizontal bed splines onto a 3D
/// `SketchPlane` while preserving all text, shape, and curve parameters.
pub(crate) fn tilt_spline_about(s: &SketchSpline, origin_3d: [f64; 3], axis_vec: [f64; 3], deg: f64) -> SketchSpline {
    if !deg.is_finite() || deg.abs() < 1e-6 {
        return s.clone();
    }
    let axis = norm3_unit(axis_vec, [1.0, 0.0, 0.0]);
    let mut promoted = super::transform::promote_horizontal_spline(s);
    let Some(pl) = promoted.plane else {
        return promoted;
    };
    let rel = [
        pl.origin[0] - origin_3d[0],
        pl.origin[1] - origin_3d[1],
        pl.origin[2] - origin_3d[2],
    ];
    let rot_rel = rotate_vec_around_axis(rel, axis, deg);
    let r3 = |v: f64| (v * 1000.0).round() / 1000.0;
    let new_origin = [
        r3(origin_3d[0] + rot_rel[0]),
        r3(origin_3d[1] + rot_rel[1]),
        r3(origin_3d[2] + rot_rel[2]),
    ];
    let u = norm3_unit(rotate_vec_around_axis(pl.u, axis, deg), pl.u);
    let n = norm3_unit(rotate_vec_around_axis(pl.normal, axis, deg), pl.normal);
    let v = norm3_unit(
        [
            n[1] * u[2] - n[2] * u[1],
            n[2] * u[0] - n[0] * u[2],
            n[0] * u[1] - n[1] * u[0],
        ],
        pl.v,
    );
    promoted.plane = Some(SketchPlane { origin: new_origin, u, v, normal: n });
    promoted
}

/// Effective tilt degrees for an active [`EditKind::Tilt`] change (Shift snaps to 5°).
pub fn effective_tilt_deg(e: &Change) -> f64 {
    let raw = e.tilt.deg;
    let v = if e.shift {
        (raw / 5.0).round() * 5.0
    } else {
        (raw * 10.0).round() / 10.0
    };
    if v.abs() < 1e-6 { 0.0 } else { v }
}

/// Magnetic snap window (degrees) for spline vertex / tangent handle angles during free drag.
const HANDLE_ANGLE_SNAP_DEG: f64 = 4.0;

/// Snap a spline vertex's tangent rotation (`raw_turn_deg`, relative to `m_smooth`) to meaningful
/// angles: with `shift`, strict `15°` increments; otherwise magnetically snaps within ±4° to
/// neutral `0°`, workplane cardinal/45° axes (`0°, ±45°, ±90°, ±135°, 180°` on the absolute handle
/// direction), and adjacent chord directions (`curr - prev`, `next - curr`).
fn snap_handle_turn_deg(
    raw_turn_deg: f64,
    m_smooth: [f64; 2],
    prev: [f64; 2],
    curr: [f64; 2],
    next: [f64; 2],
    out: bool,
    shift: bool,
) -> f64 {
    if shift {
        let s = wrap_deg((raw_turn_deg / 15.0).round() * 15.0);
        return if s.abs() < 1e-6 { 0.0 } else { s };
    }
    let sign = if out { 1.0 } else { -1.0 };
    let base_len = m_smooth[0].hypot(m_smooth[1]);
    let base_deg = if base_len > 1e-6 {
        (m_smooth[1] * sign).atan2(m_smooth[0] * sign).to_degrees()
    } else {
        0.0
    };
    let abs_deg = wrap_deg(base_deg + raw_turn_deg);

    let mut best_turn: Option<(f64, f64)> = None;
    let mut consider_turn = |cand_turn: f64| {
        let cand_turn = wrap_deg(cand_turn);
        let err = wrap_deg(cand_turn - raw_turn_deg).abs();
        if err <= HANDLE_ANGLE_SNAP_DEG && best_turn.is_none_or(|(be, _)| err < be) {
            best_turn = Some((err, cand_turn));
        }
    };

    // Neutral relative tangent.
    consider_turn(0.0);

    if base_len > 1e-6 {
        // Workplane cardinal & 45° diagonal directions on the absolute tangent angle.
        let nearest_45 = (abs_deg / 45.0).round() * 45.0;
        consider_turn(nearest_45 - base_deg);

        // Collinear with adjacent incoming/outgoing chord segments.
        for seg in [
            [curr[0] - prev[0], curr[1] - prev[1]],
            [next[0] - curr[0], next[1] - curr[1]],
        ] {
            if seg[0].hypot(seg[1]) > 1e-6 {
                let seg_deg = seg[1].atan2(seg[0]).to_degrees();
                consider_turn(seg_deg - base_deg);
                consider_turn(seg_deg + 180.0 - base_deg);
            }
        }
    }

    let snapped = match best_turn {
        Some((_, t)) => t,
        None => wrap_deg((raw_turn_deg * 2.0).round() * 0.5),
    };
    if snapped.abs() < 1e-6 { 0.0 } else { snapped }
}

/// Effective in-plane rotation degrees for an active whole-shape [`EditKind::Turn`] change.
pub fn effective_turn_deg(e: &Change) -> f64 {
    let (a, b) = (e.from - e.pivot, e.to - e.pivot);
    let raw_hand = {
        let (x, y) = (e.per_mm[0], e.per_mm[1]);
        x.x * y.y - x.y * y.x
    };
    let hand = if raw_hand.abs() < 1e-9 { 1.0 } else { raw_hand.signum() };
    (angle_delta(a, b) * hand).to_degrees()
}

/// Ray-plane tilt angle (degrees) for tilting about local U (`axis == 0`) or V (`axis == 1`) of `frame`.
fn sketch_tilt_angle(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    origin_3d: [f64; 3],
    frame: [[f64; 3]; 3],
    axis: u8,
) -> Option<f64> {
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(pos);
    let [u, v, n] = frame;
    if axis == 0 {
        super::transform::ray_ring_angle(&ray, origin_3d, v, n, u)
    } else {
        super::transform::ray_ring_angle(&ray, origin_3d, n, u, v)
    }
}

fn plane_origin_and_frame(plane: Option<SketchPlane>, c: [f64; 2], z: f64) -> ([f64; 3], [[f64; 3]; 3]) {
    let frame = plane.unwrap_or_else(|| SketchPlane::horizontal(z));
    let origin = match plane {
        Some(pl) => pl.to_plate(c, z),
        None => [c[0], c[1], z],
    };
    (origin, [frame.u, frame.v, frame.normal])
}

/// Ray-plane intersection in plate mm against the plane `(origin_3d, normal)`.
fn ray_plane_3d_mm(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    origin_3d: [f64; 3],
    normal: [f64; 3],
) -> Option<[f64; 3]> {
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(pos);
    let o = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
    let d = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
    let denom = d[0] * normal[0] + d[1] * normal[1] + d[2] * normal[2];
    if denom.abs() < 0.06 {
        return None;
    }
    let num = (origin_3d[0] - o[0]) * normal[0]
        + (origin_3d[1] - o[1]) * normal[1]
        + (origin_3d[2] - o[2]) * normal[2];
    let t = num / denom;
    if t <= 0.0 || !t.is_finite() {
        return None;
    }
    Some([o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t])
}

/// Exact 3D ray-to-axis delta (mm) along unit `axis_dir` through `origin_3d`, falling back cleanly
/// to screen-projected `per_mm` when looking nearly straight down the axis.
fn grab_axis_delta_mm(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    origin_3d: [f64; 3],
    axis_dir: [f64; 3],
    from: DVec2,
    to: DVec2,
    per_mm: DVec2,
) -> f64 {
    let cam = *state.view.camera(pane);
    let view = cam.target - cam.eye;
    let vlen = view.length() as f64;
    let view_dot = if vlen > 1e-6 {
        ((view.x as f64 * axis_dir[0] + view.y as f64 * axis_dir[1] + view.z as f64 * axis_dir[2]) / vlen).abs()
    } else {
        1.0
    };
    if view_dot < 0.92 {
        if let (Some(a), Some(b)) = (
            height_on_axis(state, rect, pane, from, origin_3d, axis_dir),
            height_on_axis(state, rect, pane, to, origin_3d, axis_dir),
        ) {
            let delta = b - a;
            if delta.is_finite() && delta.abs() < 5000.0 {
                return delta;
            }
        }
    }
    if per_mm.lengthsquared() < 1e-9 {
        0.0
    } else {
        dot(to - from, per_mm) / per_mm.lengthsquared()
    }
}

/// Exact 3D delta expressed in local `frame = [u, v, n]` coordinates when dragging in a constrained
/// coordinate plane (`Some(normal_axis)`) or in the camera-facing view plane (`None`).
fn grab_plane_delta_local(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    origin_3d: [f64; 3],
    frame: [[f64; 3]; 3],
    normal_axis: Option<Axis>,
    from: DVec2,
    to: DVec2,
) -> Option<[f64; 3]> {
    let normal = match normal_axis {
        Some(ax) => frame[ax as usize],
        None => {
            let fwd = state.view.camera(pane).forward();
            norm3_unit([fwd.x as f64, fwd.y as f64, fwd.z as f64], [0.0, 0.0, 1.0])
        }
    };
    let p0 = ray_plane_3d_mm(state, rect, pane, from, origin_3d, normal)?;
    let p1 = ray_plane_3d_mm(state, rect, pane, to, origin_3d, normal)?;
    let d3 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    if d3[0].hypot(d3[1]).hypot(d3[2]) > 5000.0 {
        return None;
    }
    let dot3 = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut out = [dot3(d3, frame[0]), dot3(d3, frame[1]), dot3(d3, frame[2])];
    if let Some(ax) = normal_axis {
        out[ax as usize] = 0.0;
    }
    Some(out)
}

/// The splines as the change under way leaves them (the ones it changes; none without one).
pub fn changed(state: &AppState, d: &SketchDraft) -> Vec<SketchSpline> {
    if let Some(te) = &d.text_edit {
        return vec![text_spline(&te.base, te.current.clone())];
    }
    if let Some(ag) = &d.grip {
        return find(state, &ag.key)
            .map(|s| {
                let next = if ag.grip == Grip::Height {
                    gripped_height(&ag.base, ag.height)
                } else {
                    gripped_ex(&ag.base, ag.grip, ag.to, ag.shift)
                };
                vec![shaped(s, next)]
            })
            .unwrap_or_default();
    }
    let Some(e) = d.change.as_ref().filter(|e| e.started) else { return Vec::new() };
    let Some((mid, _, _)) = middle(state, d, e.points) else { return Vec::new() };
    // the move: along an axis (the pointer's travel read along it on screen), else over the plane
    let along = |a: Axis| {
        let v = e.per_mm[a as usize];
        if v.lengthsquared() < 1e-9 { 0.0 } else { dot(e.to - e.from, v) / v.lengthsquared() }
    };
    let is_grab = matches!(e.kind, EditKind::Grab | EditKind::GrabPlane(_));
    let by = if is_grab {
        d.grab_by.unwrap_or_else(|| match (e.kind, e.axis) {
            (EditKind::Grab, Some(Axis::X)) => [along(Axis::X), 0.0, 0.0],
            (EditKind::Grab, Some(Axis::Y)) => [0.0, along(Axis::Y), 0.0],
            (EditKind::Grab, Some(Axis::Z)) if !e.points => [0.0, 0.0, along(Axis::Z)],
            (EditKind::Grab, Some(Axis::Z)) => [0.0; 3],
            (EditKind::GrabPlane(Axis::X), _) if !e.points => [0.0, along(Axis::Y), along(Axis::Z)],
            (EditKind::GrabPlane(Axis::Y), _) if !e.points => [along(Axis::X), 0.0, along(Axis::Z)],
            _ => [e.to_plane[0] - e.from_plane[0], e.to_plane[1] - e.from_plane[1], 0.0],
        })
    } else {
        [0.0; 3]
    };
    // the turn and the scale read the pointer about the pivot on screen; a turn's sense follows
    // how the plate's X and Y lie on screen (seen from below, the other way)
    let (a, b) = (e.from - e.pivot, e.to - e.pivot);
    let raw_hand = { let (x, y) = (e.per_mm[0], e.per_mm[1]); x.x * y.y - x.y * y.x };
    let hand = if raw_hand.abs() < 1e-9 { 1.0 } else { raw_hand.signum() };
    let turn = angle_delta(a, b) * hand;
    let ratio = if a.length() > 1.0 { b.length() / a.length() } else { 1.0 };
    let scale = match e.axis { Some(Axis::X) => [ratio, 1.0], Some(Axis::Y) => [1.0, ratio], _ => [ratio, ratio] };
    let (sn, cs) = turn.sin_cos();
    let map = |p: [f64; 2]| -> [f64; 2] {
        match e.kind {
            EditKind::Grab | EditKind::GrabPlane(_) => [p[0] + by[0], p[1] + by[1]],
            EditKind::Turn => {
                let (x, y) = (p[0] - mid[0], p[1] - mid[1]);
                [mid[0] + x * cs - y * sn, mid[1] + x * sn + y * cs]
            }
            EditKind::Scale => [mid[0] + (p[0] - mid[0]) * scale[0], mid[1] + (p[1] - mid[1]) * scale[1]],
            EditKind::Tilt(_) | EditKind::Tangent { .. } => p,
        }
    };
    if e.points {
        let Some(s) = d.picked.as_ref().and_then(|k| look(state, d, k)) else { return Vec::new() };
        // Single-vertex Turn / Scale / Tangent edits that vertex's tangent rotation and pointy-to-soft scale.
        if d.picked_points.len() == 1 && s.shape.is_none() && s.points.len() >= 3 && matches!(e.kind, EditKind::Turn | EditKind::Scale | EditKind::Tangent { .. }) {
            let idx = d.picked_points[0];
            if idx < s.points.len() {
                let n = s.points.len();
                let at_p = |j: isize| -> [f64; 2] {
                    if s.closed {
                        s.points[j.rem_euclid(n as isize) as usize]
                    } else {
                        s.points[j.clamp(0, n as isize - 1) as usize]
                    }
                };
                let prev = at_p(idx as isize - 1);
                let curr = s.points[idx];
                let next = at_p(idx as isize + 1);
                let m_smooth = [0.5 * (next[0] - prev[0]), 0.5 * (next[1] - prev[1])];
                let mut handles: Vec<[f64; 2]> = (0..n).map(|i| vertex_handle_at(&s.handles, s.smooth, i)).collect();
                match e.kind {
                    EditKind::Turn => {
                        let raw = wrap_deg(handles[idx][0] + turn.to_degrees());
                        handles[idx][0] = snap_handle_turn_deg(raw, m_smooth, prev, curr, next, true, e.shift);
                    }
                    EditKind::Scale => {
                        let mm = (e.per_mm[0].length() + e.per_mm[1].length()) * 0.5;
                        let (sq_sn, sq_cs) = VERTEX_SCALE_ANGLE.sin_cos();
                        let spoke_mm_px = (e.per_mm[0] * sq_cs + e.per_mm[1] * sq_sn).length();
                        let px_per_unit = if e.held && mm > 1e-6 && spoke_mm_px > 1e-6 {
                            (VERTEX_SCALE_PER_UNIT_PX / mm * spoke_mm_px).max(8.0)
                        } else {
                            VERTEX_SCALE_PER_UNIT_PX
                        };
                        let delta_px = if e.held && a.length() > 1.0 {
                            dot(e.to - e.from, a.normalize())
                        } else {
                            b.length() - a.length()
                        };
                        let raw = (handles[idx][1] + delta_px / px_per_unit).clamp(0.0, VERTEX_SCALE_MAX);
                        let snapped = if e.shift {
                            (raw / 0.25).round() * 0.25
                        } else {
                            let r = (raw * 100.0).round() / 100.0;
                            if r < 0.025 { 0.0 } else { r }
                        };
                        handles[idx][1] = snapped.clamp(0.0, VERTEX_SCALE_MAX);
                    }
                    EditKind::Tangent { out } => {
                        let base_len = (m_smooth[0].hypot(m_smooth[1]) / 3.0).max(1e-4);
                        let v0 = [e.from_plane[0] - curr[0], e.from_plane[1] - curr[1]];
                        let v1 = [e.to_plane[0] - curr[0], e.to_plane[1] - curr[1]];
                        let l0 = v0[0].hypot(v0[1]);
                        let l1 = v1[0].hypot(v1[1]);
                        let [base_turn, base_scale] = handles[idx];

                        // Radial distance adjusts smoothness 1:1 in sketch-plane mm with zero jump on down.
                        let raw_scale = (base_scale + (l1 - l0) / base_len).clamp(0.0, VERTEX_SCALE_MAX);
                        let snapped_scale = if e.shift {
                            (raw_scale / 0.25).round() * 0.25
                        } else {
                            let r = (raw_scale * 100.0).round() / 100.0;
                            if r < 0.025 { 0.0 } else { r }
                        };
                        handles[idx][1] = snapped_scale.clamp(0.0, VERTEX_SCALE_MAX);

                        // Angular travel around the vertex rotates the tangent handle directly on the sketch plane.
                        if l1 > (0.12 * base_len).min(1.0).max(1e-4) {
                            let raw_turn = if l0 > 1e-4 {
                                let cross = v0[0] * v1[1] - v0[1] * v1[0];
                                let d_dot = v0[0] * v1[0] + v0[1] * v1[1];
                                wrap_deg(base_turn + cross.atan2(d_dot).to_degrees())
                            } else {
                                let sign = if out { 1.0 } else { -1.0 };
                                let ref_v = [m_smooth[0] * sign, m_smooth[1] * sign];
                                if ref_v[0].hypot(ref_v[1]) > 1e-4 {
                                    let cross = ref_v[0] * v1[1] - ref_v[1] * v1[0];
                                    let d_dot = ref_v[0] * v1[0] + ref_v[1] * v1[1];
                                    wrap_deg(cross.atan2(d_dot).to_degrees())
                                } else {
                                    base_turn
                                }
                            };
                            handles[idx][0] = snap_handle_turn_deg(raw_turn, m_smooth, prev, curr, next, out, e.shift);
                        }
                    }
                    EditKind::Grab | EditKind::GrabPlane(_) | EditKind::Tilt(_) => {}
                }
                let handles = normalize_handles(handles, s.smooth);
                return vec![SketchSpline { handles, ..s.clone() }];
            }
        }
        if d.hover_close && !s.closed && s.shape.is_none() && s.points.len() >= 4 && d.picked_points.len() == 1 {
            let idx = d.picked_points[0];
            if idx == 0 || idx + 1 == s.points.len() {
                let mut points = s.points.clone();
                points.remove(idx);
                let mut handles = s.handles.clone();
                if idx < handles.len() {
                    handles.remove(idx);
                }
                let handles = normalize_handles(handles, s.smooth);
                return vec![SketchSpline { points, closed: true, handles, ..s.clone() }];
            }
        }
        let points = s.points.iter().enumerate().map(|(i, p)| if d.picked_points.contains(&i) { map(*p) } else { *p }).collect();
        return vec![SketchSpline { points, ..s.clone() }];
    }
    if let EditKind::Tilt(axis) = e.kind {
        let deg = effective_tilt_deg(e);
        let axis_vec = e.tilt.frame[(axis as usize).min(1)];
        return d
            .selected
            .iter()
            .filter_map(|k| look(state, d, k))
            .map(|s| tilt_spline_about(&s, e.tilt.origin, axis_vec, deg))
            .collect();
    }
    let shared_plane = middle(state, d, false).and_then(|(_, _, pl)| pl);
    let gizmo_frame = shared_plane.unwrap_or_else(|| SketchPlane::horizontal(0.0));
    let world_d3 = [
        gizmo_frame.u[0] * by[0] + gizmo_frame.v[0] * by[1] + gizmo_frame.normal[0] * by[2],
        gizmo_frame.u[1] * by[0] + gizmo_frame.v[1] * by[1] + gizmo_frame.normal[1] * by[2],
        gizmo_frame.u[2] * by[0] + gizmo_frame.v[2] * by[1] + gizmo_frame.normal[2] * by[2],
    ];
    let dot3 = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    d.selected.iter().filter_map(|k| look(state, d, k)).map(|s| {
        // When moving a mixed-plane selection, project the 3D displacement into each spline's own frame.
        let s_by = if is_grab && s.plane != shared_plane {
            let sf = s.plane.unwrap_or_else(|| SketchPlane::horizontal(0.0));
            [dot3(world_d3, sf.u), dot3(world_d3, sf.v), dot3(world_d3, sf.normal)]
        } else {
            by
        };
        let map_s = |p: [f64; 2]| -> [f64; 2] {
            if is_grab { [p[0] + s_by[0], p[1] + s_by[1]] } else { map(p) }
        };
        // Design models free of the plate: only Print clamps sketch elevation to Z >= 0.
        let z = if is_grab {
            let next = s.z + s_by[2];
            if state.modeling() || s.plane.is_some() { next } else { next.max(0.0) }
        } else {
            s.z
        };
        // a text sketch keeps its centre, rotation, and cap size
        if let Some(txt) = &s.text {
            let mut out = txt.clone();
            out.center = map_s(txt.center);
            match e.kind {
                EditKind::Turn => out.turn = ((txt.turn + turn.to_degrees()) * 1000.0).round() / 1000.0,
                EditKind::Scale => out.size = (txt.size * ratio).clamp(2.0, 400.0),
                EditKind::Grab | EditKind::GrabPlane(_) | EditKind::Tilt(_) | EditKind::Tangent { .. } => {}
            }
            return SketchSpline { z, ..text_spline(&s, out) };
        }
        // a shape keeps its parameters: its middle moves, its turn and its size change
        if let Some(shape) = s.shape {
            let mut out = shape;
            out.center = map_s(shape.center);
            match e.kind {
                EditKind::Turn => out.turn = shape.turn + turn.to_degrees(),
                // Scale along the constrained axis (or uniformly) and snap balanced aspect states
                // (rect → square, ellipse → circle, stretched polygon → regular) unless Shift is held.
                EditKind::Scale => {
                    out.size = match shape.kind {
                        ShapeKind::Rect => {
                            let mut w = (shape.size[0] * scale[0]).max(0.5);
                            let mut h = (shape.size[1] * scale[1]).max(0.5);
                            if !e.shift {
                                match e.axis {
                                    Some(Axis::X) if (w - h).abs() <= balanced_tol(h) => w = h,
                                    Some(Axis::Y) if (h - w).abs() <= balanced_tol(w) => h = w,
                                    _ => {}
                                }
                            }
                            [w, h]
                        }
                        ShapeKind::Circle | ShapeKind::Polygon => {
                            let (rx0, ry0) = shape.radii();
                            let mut rx = (rx0 * scale[0]).max(0.5);
                            let mut ry = (ry0 * scale[1]).max(0.5);
                            if !e.shift {
                                match e.axis {
                                    Some(Axis::X) if (rx - ry).abs() <= balanced_tol(ry) => rx = ry,
                                    Some(Axis::Y) if (ry - rx).abs() <= balanced_tol(rx) => ry = rx,
                                    _ => {}
                                }
                            }
                            if (rx - ry).abs() <= 1e-4 * rx.max(ry).max(1.0) {
                                [rx, 0.0]
                            } else {
                                [rx, ry]
                            }
                        }
                        ShapeKind::Arc => [shape.size[0] * ratio, shape.size[1]],
                        _ => [shape.size[0] * ratio, shape.size[1] * ratio],
                    };
                    out.corner = if shape.kind == ShapeKind::Spiral {
                        shape.corner
                    } else {
                        shape.corner * scale[0].min(scale[1])
                    };
                    if shape.kind == ShapeKind::Spiral {
                        out.height = shape.height * ratio;
                    }
                }
                EditKind::Grab | EditKind::GrabPlane(_) | EditKind::Tilt(_) | EditKind::Tangent { .. } => {}
            }
            return SketchSpline { z, ..shaped(&s, out) };
        }
        SketchSpline { points: s.points.iter().map(|p| map_s(*p)).collect(), z, ..s.clone() }
    }).collect()
}

/// Extra single-vertex shaping geometry shown alongside the transform widget:
/// tangent rotation cue on the ring, Bezier tangent whiskers, and radial pointy-to-soft track.
#[derive(Clone, Copy, Debug)]
pub struct VertexWidget {
    pub turn: f64,
    pub scale: f64,
    pub tangents: Option<(DVec2, DVec2)>,
    pub ring_tick: Option<DVec2>,
    pub scale_track: Option<(DVec2, DVec2)>,
}

/// The transform widget of the picked control points, else of the selected splines: its middle
/// on screen, each axis's arm end (none for an axis seen end on, nor Z for points), the ring and
/// the scale square.
pub struct Widget {
    pub at: DVec2,
    pub arms: [Option<DVec2>; 3],
    /// Planar 3D move squares perpendicular to X (`[0]` = YZ/VN), Y (`[1]` = XZ/UN), and
    /// Z (`[2]` = XY/UV) for whole-shape positioning in 3D space (empty in vertex edit mode).
    pub planes: [Option<[DVec2; 4]>; 3],
    pub ring: Vec<DVec2>,
    /// Orthogonal 3D tilt rings about local U (`[0]`, red X) and local V (`[1]`, green Y)
    /// for whole-shape / text rotation in 3D space (empty in vertex edit mode).
    pub tilt: [Vec<DVec2>; 2],
    pub square: Option<DVec2>,
    pub vertex: Option<VertexWidget>,
}

pub fn widget(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<Widget> {
    if d.text_edit.is_some() || d.selected.is_empty() || d.change.as_ref().is_some_and(|e| e.started && !e.held) {
        return None;
    }
    // the picked points' (they stay on their plane: no Z), else the selected splines'; while a
    // drag moves them, where it has them
    let points = !d.picked_points.is_empty();
    let moved = changed(state, d);
    let (c, z, plane) = match moved.as_slice() {
        moved if !moved.is_empty() && d.change.as_ref().is_some_and(|e| e.held && matches!(e.kind, EditKind::Grab | EditKind::GrabPlane(_))) => {
            if points {
                let s = &moved[0];
                let picked: Vec<[f64; 2]> = d.picked_points.iter().filter_map(|&i| s.points.get(i).copied()).collect();
                (centroid(&picked), s.z, s.plane)
            } else {
                let pl = moved[0].plane.filter(|p| moved.iter().all(|s| s.plane == Some(*p)));
                let n = moved.len() as f64;
                let (c, z) = moved.iter().fold(([0.0; 2], 0.0), |(c, z), s| { let m = centroid(&s.points); ([c[0] + m[0] / n, c[1] + m[1] / n], z + s.z / n) });
                (c, z, pl)
            }
        }
        _ => middle(state, d, points)?,
    };
    let at = screen_on(state, rect, pane, plane, c, z)?;
    let per = per_mm_on(state, rect, pane, plane, c, z)?;
    let mut arms = per.map(|v| (v.length() > 1e-6 && v.length() / per.iter().map(|w| w.length()).fold(0.0, f64::max) > 0.15).then(|| at + v.normalize() * ARM));
    if points {
        arms[2] = None;
    }
    let planes = if points {
        [None; 3]
    } else {
        let mk_plane = |a: usize, b: usize, third: usize| -> Option<[DVec2; 4]> {
            let (ea, eb) = (arms[a]?, arms[b]?);
            let (mut va, mut vb) = (ea - at, eb - at);
            let denom = va.length() * vb.length();
            if denom < 1e-6 || (va.x * vb.y - va.y * vb.x).abs() / denom <= 0.22 {
                return None;
            }
            // If the 3rd positive axis arm cuts through the (+a, +b) quadrant from this camera
            // angle, mirror the planar square to (-a, -b) (same geometric plane, completely clear).
            if let Some(ec) = arms[third] {
                let mid = at + va * 0.45 + vb * 0.45;
                if to_segment(mid, at + (ec - at) * 0.2, ec) <= REACH * 1.4 {
                    va = dvec2(-va.x, -va.y);
                    vb = dvec2(-vb.x, -vb.y);
                }
            }
            Some([
                at + va * 0.34 + vb * 0.34,
                at + va * 0.56 + vb * 0.34,
                at + va * 0.56 + vb * 0.56,
                at + va * 0.34 + vb * 0.56,
            ])
        };
        [mk_plane(1, 2, 0), mk_plane(0, 2, 1), mk_plane(0, 1, 2)]
    };
    let mm = (per[0].length() + per[1].length()) * 0.5;
    let mm_iso = per[0].length().max(per[1].length()).max(per[2].length()).max(mm);
    if mm_iso < 1e-6 {
        return Some(Widget { at, arms, planes, ring: Vec::new(), tilt: [Vec::new(), Vec::new()], square: None, vertex: None });
    }
    let r = if points { RING / mm.max(1e-6) } else { RING / mm_iso };
    let ring: Vec<DVec2> = (0..=48).filter_map(|i| {
        let a = i as f64 / 48.0 * std::f64::consts::TAU;
        screen_on(state, rect, pane, plane, [c[0] + r * a.cos(), c[1] + r * a.sin()], z)
    }).collect();
    let tilt = if points {
        [Vec::new(), Vec::new()]
    } else {
        let (center_3d, [u, v, n]) = plane_origin_and_frame(plane, c, z);
        let mk_ring = |e1: [f64; 3], e2: [f64; 3]| -> Vec<DVec2> {
            (0..=48)
                .filter_map(|i| {
                    let a = i as f64 / 48.0 * std::f64::consts::TAU;
                    let (ca, sa) = (r * a.cos(), r * a.sin());
                    let p3 = [
                        center_3d[0] + e1[0] * ca + e2[0] * sa,
                        center_3d[1] + e1[1] * ca + e2[1] * sa,
                        center_3d[2] + e1[2] * ca + e2[2] * sa,
                    ];
                    screen_3d(state, rect, pane, p3)
                })
                .collect()
        };
        [mk_ring(v, n), mk_ring(n, u)]
    };
    if points && d.picked_points.len() == 1 {
        let live = if !moved.is_empty() && d.change.as_ref().is_some_and(|e| e.points) {
            moved.first().cloned()
        } else {
            d.picked.as_ref().and_then(|k| look(state, d, k))
        };
        if let Some(s) = live.filter(|s| s.shape.is_none() && s.points.len() >= 3) {
            let idx = d.picked_points[0];
            if idx < s.points.len() {
                let [turn, scale] = vertex_handle_at(&s.handles, s.smooth, idx);
                let dir = vertex_tangent_dir(&s.points, &s.handles, s.smooth, s.closed, idx);
                let ring_tick = screen_on(state, rect, pane, plane, [c[0] + r * dir[0], c[1] + r * dir[1]], z);
                let (m_in, m_out) = vertex_tangents(&s.points, &s.handles, s.smooth, s.closed, idx);
                let p_in = [c[0] - m_in[0] / 3.0, c[1] - m_in[1] / 3.0];
                let p_out = [c[0] + m_out[0] / 3.0, c[1] + m_out[1] / 3.0];
                let tangents = (m_in[0].hypot(m_in[1]) > 1e-4 || m_out[0].hypot(m_out[1]) > 1e-4)
                    .then(|| screen_on(state, rect, pane, plane, p_in, z).zip(screen_on(state, rect, pane, plane, p_out, z)))
                    .flatten();
                let (sq_sn, sq_cs) = VERTEX_SCALE_ANGLE.sin_cos();
                let s_px = VERTEX_SCALE_MIN_PX + VERTEX_SCALE_PER_UNIT_PX * scale.clamp(0.0, VERTEX_SCALE_MAX);
                let s_r = s_px / mm;
                let square = screen_on(state, rect, pane, plane, [c[0] + s_r * sq_cs, c[1] + s_r * sq_sn], z);
                let t0 = screen_on(state, rect, pane, plane, [c[0] + (VERTEX_SCALE_MIN_PX / mm) * sq_cs, c[1] + (VERTEX_SCALE_MIN_PX / mm) * sq_sn], z);
                let t1 = screen_on(
                    state,
                    rect,
                    pane,
                    plane,
                    [
                        c[0] + ((VERTEX_SCALE_MIN_PX + VERTEX_SCALE_PER_UNIT_PX * VERTEX_SCALE_MAX) / mm) * sq_cs,
                        c[1] + ((VERTEX_SCALE_MIN_PX + VERTEX_SCALE_PER_UNIT_PX * VERTEX_SCALE_MAX) / mm) * sq_sn,
                    ],
                    z,
                );
                let vertex = Some(VertexWidget { turn, scale, tangents, ring_tick, scale_track: t0.zip(t1) });
                return Some(Widget { at, arms, planes: [None; 3], ring, tilt: [Vec::new(), Vec::new()], square, vertex });
            }
        }
    }
    // Place the uniform scale square on the opposite (-135 deg) quadrant of the ring so the
    // center of the (+U, +V) axis rectangle stays clear for the extrusion arrow.
    let q = 5.0 * std::f64::consts::FRAC_PI_4;
    let square = screen_on(state, rect, pane, plane, [c[0] + r * q.cos(), c[1] + r * q.sin()], z);
    Some(Widget { at, arms, planes, ring, tilt, square, vertex: None })
}

fn dot(a: DVec2, b: DVec2) -> f64 {
    a.x * b.x + a.y * b.y
}

fn to_segment(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = if ab.lengthsquared() < 1e-9 { 0.0 } else { (dot(p - a, ab) / ab.lengthsquared()).clamp(0.0, 1.0) };
    (p - (a + ab * t)).length()
}

fn to_polyline(p: DVec2, line: &[DVec2]) -> f64 {
    line.windows(2).map(|w| to_segment(p, w[0], w[1])).fold(f64::MAX, f64::min)
}

fn to_closed_loop(p: DVec2, loop_pts: &[DVec2]) -> f64 {
    let mut d = to_polyline(p, loop_pts);
    if loop_pts.len() >= 3 {
        d = d.min(to_segment(p, loop_pts[loop_pts.len() - 1], loop_pts[0]));
    }
    d
}

/// Hit-test the active extrusion's top end-shape outline (`end_shape_overlay`).
fn end_shape_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, d: &SketchDraft) -> Option<(EndShapeOverlay, DVec2)> {
    let end = end_shape_overlay(state, rect, pane, d)?;
    let dist = end.loops.iter().map(|ring| to_closed_loop(pos, ring)).fold(f64::MAX, f64::min);
    (dist <= END_SHAPE_REACH).then_some((end, pos))
}

/// Hit-test a single selected vertex's Bezier tangent handle dots (`t_in`, `t_out`), taking
/// priority over the vertex center only when the pointer is clearly closer to the handle dot.
fn tangent_handle_at(w: &Widget, pos: DVec2) -> Option<(EditKind, DVec2)> {
    let (t_in, t_out) = w.vertex.and_then(|vw| vw.tangents)?;
    let tan_reach = REACH + 3.0;
    let d_center = (pos - w.at).length();
    let d_in = if (t_in - w.at).length() > 4.0 { (t_in - pos).length() } else { f64::MAX };
    let d_out = if (t_out - w.at).length() > 4.0 { (t_out - pos).length() } else { f64::MAX };
    let (out, tip, dist) = if d_out <= d_in { (true, t_out, d_out) } else { (false, t_in, d_in) };
    (dist <= tan_reach && dist + 1.0 < d_center).then_some((EditKind::Tangent { out }, tip))
}

/// Whether a 2D sketch or sketch-vertex transform widget is currently active in Design view
/// (used by the shared center pie menu to stay open while the sketch selection remains valid).
pub fn has_widget(state: &AppState) -> bool {
    if !editing(state) {
        return false;
    }
    let d = draft();
    if d.selected.is_empty() || d.change.as_ref().is_some_and(|e| e.started && !e.held) {
        return false;
    }
    middle(state, &d, !d.picked_points.is_empty()).is_some()
}

/// Effective `(move_axes, rotate, scale, extrude)` visibility for the active 2D sketch / vertex
/// gizmo, guaranteeing at least one applicable mode stays active. Automatically includes Extrude
/// while `d.inset_extrude_focus` is set on a freshly committed closed inset surface.
pub fn sketch_gizmo_modes(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> (bool, bool, bool, bool) {
    let has_extrude = !d.selected.is_empty() && d.picked_points.is_empty() && lift_arrow(state, rect, pane, d).is_some();
    let (mv, rt, sc, ex) = super::transform::effective_handles(state.ui.gizmo, state.ui.gizmo_handles, has_extrude);
    if d.inset_extrude_focus && has_extrude {
        (mv, rt, sc, true)
    } else {
        (mv, rt, sc, ex)
    }
}

fn lift_arrow_hit(foot: DVec2, tip: DVec2, pos: DVec2) -> bool {
    if (tip - pos).length() <= BEVEL_REACH {
        return true;
    }
    let span = tip - foot;
    span.length() > 1e-3 && to_segment(pos, foot + span * 0.25, tip) <= REACH * 0.75
}

/// The extrusion/height arrow when it should currently be displayed and interactive:
/// gated by the Extrude pie mode whenever a 2D sketch transform widget is active (unless already
/// mid-drag), and always shown for 3D extruded solids or composed overlapping regions without a
/// 2D sketch widget.
pub fn lift_arrow_shown(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<(DVec2, DVec2, f64)> {
    let arrow = lift_arrow(state, rect, pane, d)?;
    if !d.selected.is_empty() && d.lift.is_none() {
        let (_, _, _, show_ex) = sketch_gizmo_modes(state, rect, pane, d);
        if !show_ex {
            return None;
        }
    }
    Some(arrow)
}

/// What of the widget is under `pos`: the change it starts, along which axis.
/// Honors the active gizmo mode toggles (`sketch_gizmo_modes`), while always keeping single-vertex
/// Bezier tangent handles and the center hub (for opening the pie menu) interactive.
fn widget_at(w: &Widget, state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft, pos: DVec2) -> Option<(EditKind, Option<Axis>)> {
    if let Some((kind, _)) = tangent_handle_at(w, pos) {
        return Some((kind, None));
    }
    let (mv, rt, sc, _) = sketch_gizmo_modes(state, rect, pane, d);
    if sc && w.square.is_some_and(|s| (s - pos).length() <= REACH) {
        return Some((EditKind::Scale, None));
    }
    if mv {
        for (i, axis) in [Axis::X, Axis::Y, Axis::Z].into_iter().enumerate() {
            if let Some(end) = w.arms[i] {
                if to_segment(pos, w.at + (end - w.at) * 0.2, end) <= REACH * 0.75 {
                    return Some((EditKind::Grab, Some(axis)));
                }
            }
        }
    }
    if (pos - w.at).length() <= REACH * 1.4 {
        return Some((EditKind::Grab, None));
    }
    if mv {
        for (i, axis) in [Axis::X, Axis::Y, Axis::Z].into_iter().enumerate() {
            if let Some(quad) = w.planes[i] {
                if inside(&quad, pos) {
                    return Some((EditKind::GrabPlane(axis), None));
                }
            }
        }
    }
    if rt {
        let mut best: Option<(EditKind, f64)> = None;
        let reach = REACH * 0.75;
        let candidates = [
            (EditKind::Turn, &w.ring),
            (EditKind::Tilt(0), &w.tilt[0]),
            (EditKind::Tilt(1), &w.tilt[1]),
        ];
        for (kind, pts) in candidates {
            if pts.len() >= 2 {
                let d_ring = to_polyline(pos, pts);
                if d_ring <= reach && best.is_none_or(|(_, bd)| d_ring < bd) {
                    best = Some((kind, d_ring));
                }
            }
        }
        if let Some((kind, _)) = best {
            return Some((kind, None));
        }
    }
    None
}

/// The parametric basic shape whose 2D grips (corners, rounding, radii) are currently editable:
/// either the one selected 2D shape, or the base shape of the selected 3D sketch extrusion/wall
/// (`active_part`), so selecting a 3D extruded basic shape exposes its 2D parametric grips
/// alongside its 3D height/taper/bevel gizmos.
pub fn active_shape_grip_spline<'a>(
    state: &'a AppState,
    d: &SketchDraft,
) -> Option<(Key, std::borrow::Cow<'a, SketchSpline>, SketchShape)> {
    if !editing(state)
        || d.change.is_some()
        || d.lift.is_some()
        || d.selected_end.is_some()
        || state.params.command.is_some()
        || state.steps.marker.is_some()
        || crate::ui::test_prints::picked(state).is_some()
    {
        return None;
    }
    let (k, cow) = if let [k] = d.selected.as_slice() {
        let s = find(state, k)?;
        let cow = match crate::tools::transform::spline_shown(state, s) {
            Some(p) => std::borrow::Cow::Owned(p),
            None => std::borrow::Cow::Borrowed(s),
        };
        (key(s), cow)
    } else if d.selected.is_empty() {
        let (cow, _, _) = selected_part_extrusion(state)?;
        if cow.name.is_empty() {
            return None;
        }
        ((cow.instance.clone(), cow.name.clone()), cow)
    } else {
        return None;
    };
    let shape = cow.shape?;
    Some((k, cow, shape))
}

/// The handle under `pos` of the selected shape (or selected 3D extrusion of a basic shape).
fn grip_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, d: &SketchDraft) -> Option<(Key, Grip, SketchShape)> {
    let (k, s, shape) = active_shape_grip_spline(state, d)?;
    if let Some((_, _, h_sc)) = spiral_height_grip_screen(state, rect, pane, s.plane, s.z, &shape) {
        if (h_sc - pos).length() <= REACH + 2.0 {
            return Some((k, Grip::Height, shape));
        }
    }
    grips_3d(&shape)
        .into_iter()
        .find(|(_, p, eh)| screen_on(state, rect, pane, s.plane, *p, s.z + *eh).is_some_and(|at| (at - pos).length() <= REACH))
        .map(|(g, _, _)| (k, g, shape))
}

/// The control point under `pos` of a selected spline: its spline and index.
fn point_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, d: &SketchDraft) -> Option<(Key, usize)> {
    let mut best: Option<(Key, usize, f64)> = None;
    for s in d.selected.iter().filter_map(|k| find(state, k)).filter(|s| s.shape.is_none() && s.text.is_none()) {
        for (i, p) in s.points.iter().enumerate() {
            let Some(at) = screen_on(state, rect, pane, s.plane, *p, s.z) else { continue };
            let dist = (at - pos).length();
            if dist <= REACH && best.as_ref().is_none_or(|b| dist < b.2) {
                best = Some((key(s), i, dist));
            }
        }
    }
    best.map(|(k, i, _)| (k, i))
}

/// Hit-test spline curve segments under `pos` for Ctrl+click vertex insertion.
/// Checks selected non-text splines first, then all visible non-text splines; ignores hits right
/// on top of an existing control vertex so Ctrl+clicking never inserts duplicates.
pub fn spline_segment_insert_at(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    d: &SketchDraft,
) -> Option<InsertPreview> {
    let reach = REACH + 2.0;
    let check_spline = |s: &SketchSpline| -> Option<(InsertPreview, f64)> {
        if s.text.is_some() || s.points.len() < 2 {
            return None;
        }
        // Skip if pointer sits right over an existing control vertex of a freeform spline.
        if s.shape.is_none() {
            for p in &s.points {
                if let Some(sc) = screen_on(state, rect, pane, s.plane, *p, s.z) {
                    if (sc - pos).length() <= REACH * 0.85 {
                        return None;
                    }
                }
            }
        }
        let n = s.points.len();
        let spans = if s.closed { n } else { n - 1 };
        let any_curve = n >= 3 && (s.smooth || s.handles.iter().any(|h| h[1] > 1e-6 || h[0].abs() > 1e-4));
        let tangents: Vec<([f64; 2], [f64; 2])> = if any_curve {
            (0..n).map(|i| vertex_tangents(&s.points, &s.handles, s.smooth, s.closed, i)).collect()
        } else {
            Vec::new()
        };
        let mut best: Option<(InsertPreview, f64)> = None;
        for seg_idx in 0..spans {
            let j = (seg_idx + 1) % n;
            let (p1, p2) = (s.points[seg_idx], s.points[j]);
            let curved = any_curve && {
                let h1 = vertex_handle_at(&s.handles, s.smooth, seg_idx);
                let h2 = vertex_handle_at(&s.handles, s.smooth, j);
                !(h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4)
            };
            let steps = if curved { PER } else { 1 };
            let (b1, b2) = if curved {
                let m1 = tangents[seg_idx].1;
                let m2 = tangents[j].0;
                (
                    [p1[0] + m1[0] / 3.0, p1[1] + m1[1] / 3.0],
                    [p2[0] - m2[0] / 3.0, p2[1] - m2[1] / 3.0],
                )
            } else {
                (p1, p2)
            };
            let eval = |t: f64| -> [f64; 2] {
                if !curved {
                    [p1[0] + (p2[0] - p1[0]) * t, p1[1] + (p2[1] - p1[1]) * t]
                } else {
                    let u = 1.0 - t;
                    let (u2, t2) = (u * u, t * t);
                    let (w0, w1, w2, w3) = (u2 * u, 3.0 * u2 * t, 3.0 * u * t2, t2 * t);
                    [
                        w0 * p1[0] + w1 * b1[0] + w2 * b2[0] + w3 * p2[0],
                        w0 * p1[1] + w1 * b1[1] + w2 * b2[1] + w3 * p2[1],
                    ]
                }
            };
            let mut prev_pt = eval(0.0);
            let mut prev_sc = screen_on(state, rect, pane, s.plane, prev_pt, s.z);
            for k in 1..=steps {
                let t1 = k as f64 / steps as f64;
                let cur_pt = eval(t1);
                let cur_sc = screen_on(state, rect, pane, s.plane, cur_pt, s.z);
                if let (Some(a), Some(b)) = (prev_sc, cur_sc) {
                    let ab = b - a;
                    let l2 = ab.x * ab.x + ab.y * ab.y;
                    let local_t = if l2 > 1e-9 {
                        (((pos.x - a.x) * ab.x + (pos.y - a.y) * ab.y) / l2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let proj = a + ab * local_t;
                    let dist = (proj - pos).length();
                    if dist <= reach && best.as_ref().is_none_or(|b| dist < b.1) {
                        let t0 = (k - 1) as f64 / steps as f64;
                        let pt = eval(t0 + (t1 - t0) * local_t);
                        let sc = screen_on(state, rect, pane, s.plane, pt, s.z).unwrap_or(proj);
                        best = Some((
                            InsertPreview {
                                key: key(s),
                                seg_idx,
                                point_2d: pt,
                                screen: sc,
                                plane: s.plane,
                                z: s.z,
                            },
                            dist,
                        ));
                    }
                }
                prev_pt = cur_pt;
                prev_sc = cur_sc;
            }
        }
        best
    };

    // Prioritize currently selected splines before falling back to any spline in the scene.
    let mut best: Option<(InsertPreview, f64)> = None;
    for s in d.selected.iter().filter_map(|k| find(state, k)) {
        if let Some(hit) = check_spline(s) {
            if best.as_ref().is_none_or(|b| hit.1 < b.1) {
                best = Some(hit);
            }
        }
    }
    if let Some((ins, _)) = best {
        return Some(ins);
    }
    for s in &state.plate.sketches {
        if let Some(hit) = check_spline(s) {
            if best.as_ref().is_none_or(|b| hit.1 < b.1) {
                best = Some(hit);
            }
        }
    }
    best.map(|(ins, _)| ins)
}

/// Insert a new control vertex at `seg_idx + 1` on `s`, promoting parametric shapes to freeform
/// and keeping per-vertex `handles` synchronized. Returns `(updated_spline, inserted_index)`.
pub fn insert_vertex_into_spline(s: &SketchSpline, seg_idx: usize, point_2d: [f64; 2]) -> (SketchSpline, usize) {
    let mut out = s.clone();
    out.shape = None;
    let insert_idx = (seg_idx + 1).min(out.points.len());
    out.points.insert(insert_idx, point_2d);
    if !out.handles.is_empty() {
        let def = [0.0, if out.smooth { 1.0 } else { 0.0 }];
        while out.handles.len() + 1 < out.points.len() {
            out.handles.push(def);
        }
        let h_idx = insert_idx.min(out.handles.len());
        out.handles.insert(h_idx, def);
    }
    (out, insert_idx)
}

/// Whether `p` lies inside the closed polygon `poly` (screen points).
fn inside(poly: &[DVec2], p: DVec2) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

/// A closed spline's fill on screen: its line as a polygon.
pub fn fill_polygon(state: &AppState, rect: Rect, pane: PaneId, s: &SketchSpline) -> Option<Vec<DVec2>> {
    if !s.closed || s.points.len() < 3 {
        return None;
    }
    curve_with_handles(&s.points, &s.handles, s.smooth, true, PER).into_iter().map(|p| screen_on(state, rect, pane, s.plane, p, s.z)).collect()
}

/// The closed spline whose fill is under `pos`: the smallest one round it.
/// Yields when an opaque 3D part hit (`hit`) lies strictly in front of the sketch plane (or
/// belongs to an already-extruded solid standing on this spline) so extruded 3D objects remain
/// directly clickable for selection and deletion.
fn fill_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, hit: Option<RayHit>) -> Option<Key> {
    let (ray, hit_depth) = part_hit_depth(state, rect, pane, pos, hit);
    state.plate.sketches.iter().filter_map(|s| {
        let depth = plane_frame_ray_depth(&ray, s.plane, s.z).unwrap_or(f64::MAX);
        if hit_depth.is_some_and(|hd| hd + 5e-4 < depth || extrusion_of(state, s).is_some()) {
            return None;
        }
        let poly = fill_polygon(state, rect, pane, s)?;
        inside(&poly, pos).then(|| {
            let area: f64 = (0..poly.len()).map(|i| { let (a, b) = (poly[i], poly[(i + 1) % poly.len()]); a.x * b.y - b.x * a.y }).sum::<f64>().abs();
            (key(s), area)
        })
    }).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(k, _)| k)
}

/// The spline whose line passes under `pos`, nearest first.
/// Yields when an opaque 3D part hit (`hit`) lies strictly in front of the spline's plane so
/// clicking the body of an extruded 3D solid selects the 3D solid rather than the base curve.
fn spline_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, hit: Option<RayHit>) -> Option<Key> {
    let (ray, hit_depth) = part_hit_depth(state, rect, pane, pos, hit);
    let mut best: Option<(Key, f64)> = None;
    for s in &state.plate.sketches {
        if s.project.is_some() {
            if let Some(pc) = project_spline_live(state, s) {
                for seg in &pc.segments {
                    let line: Vec<DVec2> = seg.iter().filter_map(|&p| screen_3d(state, rect, pane, p)).collect();
                    let dist = to_polyline(pos, &line);
                    if dist <= REACH && best.as_ref().is_none_or(|b| dist < b.1) {
                        // Reject back-side segments occluded by the front of the target mesh.
                        let front_ok = hit_depth.is_none_or(|hd| {
                            seg.iter().any(|&p| {
                                let d = (vec3((p[0] * 1e-3) as f32, (p[1] * 1e-3) as f32, (p[2] * 1e-3) as f32) - ray.origin).dot(ray.dir) as f64;
                                d > 0.0 && d <= hd + 5e-3
                            })
                        });
                        if front_ok {
                            best = Some((key(s), dist));
                        }
                    }
                }
            }
        }
        if s.is_3d_spiral() {
            let pts3 = spline_curve_3d(s, PER);
            let line: Vec<DVec2> = pts3.iter().filter_map(|&p| screen_3d(state, rect, pane, p)).collect();
            let dist = to_polyline(pos, &line);
            if dist <= REACH && best.as_ref().is_none_or(|b| dist < b.1) {
                let front_ok = hit_depth.is_none_or(|hd| {
                    pts3.iter().any(|&p| {
                        let d = (vec3((p[0] * 1e-3) as f32, (p[1] * 1e-3) as f32, (p[2] * 1e-3) as f32) - ray.origin).dot(ray.dir) as f64;
                        d > 0.0 && d <= hd + 5e-3
                    })
                });
                if front_ok {
                    best = Some((key(s), dist));
                }
            }
            continue;
        }
        let plane_depth = plane_frame_ray_depth(&ray, s.plane, s.z);
        if let Some(depth) = plane_depth {
            if hit_depth.is_some_and(|hd| hd + 5e-4 < depth) {
                continue;
            }
        }
        let edge_on_visible = |pts_2d: &[[f64; 2]]| -> bool {
            if plane_depth.is_some() {
                return true;
            }
            let Some(hd) = hit_depth else { return true };
            pts_2d.iter().any(|&p| {
                let Some(sc) = screen_on(state, rect, pane, s.plane, p, s.z) else { return false };
                if (sc - pos).length() > REACH * 2.5 {
                    return false;
                }
                let p3 = sketch_point_3d(s.plane, p, s.z);
                let d = (vec3((p3[0] * 1e-3) as f32, (p3[1] * 1e-3) as f32, (p3[2] * 1e-3) as f32) - ray.origin).dot(ray.dir) as f64;
                d > 0.0 && d <= hd + 5e-3
            })
        };
        if let Some(txt) = &s.text {
            for r in txt.glyph_regions() {
                for loop_pts in std::iter::once(&r.outer).chain(&r.holes) {
                    let mut line: Vec<DVec2> = loop_pts.iter().filter_map(|p| screen_on(state, rect, pane, s.plane, *p, s.z)).collect();
                    if let Some(&first) = line.first() {
                        line.push(first);
                    }
                    let dist = to_polyline(pos, &line);
                    if dist <= REACH && best.as_ref().is_none_or(|b| dist < b.1) && edge_on_visible(loop_pts) {
                        best = Some((key(s), dist));
                    }
                }
            }
        }
        let curve_2d = curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, PER);
        let line: Vec<DVec2> = curve_2d.iter().filter_map(|p| screen_on(state, rect, pane, s.plane, *p, s.z)).collect();
        let dist = to_polyline(pos, &line);
        if dist <= REACH && best.as_ref().is_none_or(|b| dist < b.1) && edge_on_visible(&curve_2d) {
            best = Some((key(s), dist));
        }
    }
    best.map(|(k, _)| k)
}

/// Nearest candidate sweep rail under `pos` (excluding `profile_key` and text objects), with a
/// slightly wider hit radius so thin projected 3D curves on solid surfaces are effortless to pick.
fn sweep_rail_at(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    hit: Option<RayHit>,
    profile_key: &Key,
) -> Option<Key> {
    let reach = REACH * 1.6;
    let (ray, hit_depth) = part_hit_depth(state, rect, pane, pos, hit);
    let mut best: Option<(Key, f64)> = None;
    for s in &state.plate.sketches {
        let k = key(s);
        if k == *profile_key || s.text.is_some() {
            continue;
        }
        let min_pts = if s.closed { 3 } else { 2 };
        if s.points.len() < min_pts {
            continue;
        }
        if s.project.is_some() {
            if let Some(pc) = project_spline_live(state, s) {
                for seg in &pc.segments {
                    let mut line: Vec<DVec2> = seg.iter().filter_map(|&p| screen_3d(state, rect, pane, p)).collect();
                    if s.closed && pc.segments.len() == 1 && line.len() >= 3 {
                        if let Some(&first) = line.first() {
                            line.push(first);
                        }
                    }
                    let dist = to_polyline(pos, &line);
                    if dist <= reach && best.as_ref().is_none_or(|b| dist < b.1) {
                        let front_ok = hit_depth.is_none_or(|hd| {
                            seg.iter().any(|&p| {
                                let d = (vec3((p[0] * 1e-3) as f32, (p[1] * 1e-3) as f32, (p[2] * 1e-3) as f32) - ray.origin).dot(ray.dir) as f64;
                                d > 0.0 && d <= hd + 8e-3
                            })
                        });
                        if front_ok {
                            best = Some((k.clone(), dist));
                        }
                    }
                }
            }
            continue;
        }
        if s.is_3d_spiral() {
            let pts3 = spline_curve_3d(s, PER);
            let line: Vec<DVec2> = pts3.iter().filter_map(|&p| screen_3d(state, rect, pane, p)).collect();
            let dist = to_polyline(pos, &line);
            if dist <= reach && best.as_ref().is_none_or(|b| dist < b.1) {
                let front_ok = hit_depth.is_none_or(|hd| {
                    pts3.iter().any(|&p| {
                        let d = (vec3((p[0] * 1e-3) as f32, (p[1] * 1e-3) as f32, (p[2] * 1e-3) as f32) - ray.origin).dot(ray.dir) as f64;
                        d > 0.0 && d <= hd + 5e-3
                    })
                });
                if front_ok {
                    best = Some((k.clone(), dist));
                }
            }
            continue;
        }
        let depth = plane_frame_ray_depth(&ray, s.plane, s.z).unwrap_or(f64::MAX);
        if hit_depth.is_some_and(|hd| hd + 5e-4 < depth) {
            continue;
        }
        let line: Vec<DVec2> = curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, PER)
            .into_iter()
            .filter_map(|p| screen_on(state, rect, pane, s.plane, p, s.z))
            .collect();
        let dist = to_polyline(pos, &line);
        if dist <= reach && best.as_ref().is_none_or(|b| dist < b.1) {
            best = Some((k, dist));
        }
    }
    best.map(|(k, _)| k)
}

/// The ray distance along `ray` to the struck opaque 3D plate part, if any.
fn part_hit_depth(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, hit: Option<RayHit>) -> (crate::Ray, Option<f64>) {
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(pos);
    let hit_depth = hit.and_then(|h| {
        state.plate.part_of(h.element)?;
        let d = (h.point - ray.origin).dot(ray.dir) as f64;
        (d > 0.0).then_some(d)
    });
    (ray, hit_depth)
}

/// Ray distance to horizontal plane `z` (mm), or `None` if behind the eye or parallel.
fn plane_ray_depth(ray: &crate::Ray, z_mm: f64) -> Option<f64> {
    if ray.dir.z.abs() <= 1e-6 {
        return None;
    }
    let t = (z_mm * 0.001 - ray.origin.z as f64) / ray.dir.z as f64;
    (t > 0.0).then_some(t)
}

/// Ray distance to `plane` at local offset `z_mm` (mm), or `None` if behind the eye or parallel.
fn plane_frame_ray_depth(ray: &crate::Ray, plane: Option<SketchPlane>, z_mm: f64) -> Option<f64> {
    let Some(pl) = plane else {
        return plane_ray_depth(ray, z_mm);
    };
    let o = [ray.origin.x as f64, ray.origin.y as f64, ray.origin.z as f64];
    let d = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
    let denom = d[0] * pl.normal[0] + d[1] * pl.normal[1] + d[2] * pl.normal[2];
    if denom.abs() <= 1e-6 {
        return None;
    }
    let p0 = pl.to_plate([0.0, 0.0], z_mm);
    let num = (p0[0] * 1e-3 - o[0]) * pl.normal[0]
        + (p0[1] * 1e-3 - o[1]) * pl.normal[1]
        + (p0[2] * 1e-3 - o[2]) * pl.normal[2];
    let t = num / denom;
    (t > 0.0 && t.is_finite()).then_some(t)
}

/// The individual line/arc segment of an overlapping cluster passing under `pos`, nearest first.
/// Yields when an opaque 3D part hit (`hit`) lies strictly in front of the sketch plane so
/// extruded 3D solids standing over overlapping sketches remain directly clickable.
fn segment_at<'a>(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, hit: Option<RayHit>, arr: &'a Arrangement) -> Option<&'a ChainSegment> {
    if arr.clusters.is_empty() {
        return None;
    }
    let (ray, hit_depth) = part_hit_depth(state, rect, pane, pos, hit);
    let mut best: Option<(&'a ChainSegment, f64)> = None;
    for cl in &arr.clusters {
        let depth = plane_ray_depth(&ray, cl.z).unwrap_or(f64::MAX);
        if hit_depth.is_some_and(|hd| hd + 5e-4 < depth) {
            continue;
        }
        for seg in &cl.segments {
            let line: Vec<DVec2> = seg.points.iter().filter_map(|p| screen(state, rect, pane, *p, seg.z)).collect();
            let dist = to_polyline(pos, &line);
            if dist <= REACH && best.as_ref().is_none_or(|b| dist < b.1) {
                best = Some((seg, dist));
            }
        }
    }
    best.map(|(s, _)| s)
}

/// The elementary fill region of an overlapping cluster under `pos` (frontmost plane first).
/// Yields when an opaque 3D part hit (`hit`) lies strictly in front of the sketch plane so
/// extruded 3D solids standing over a sketch remain directly selectable.
fn region_at<'a>(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, hit: Option<RayHit>, arr: &'a Arrangement) -> Option<&'a FillRegion> {
    if arr.clusters.is_empty() {
        return None;
    }
    let (ray, hit_depth) = part_hit_depth(state, rect, pane, pos, hit);
    let mut best: Option<(&'a FillRegion, f64)> = None;
    for cl in &arr.clusters {
        // Depth along camera ray to this cluster's Z plane (smaller = closer to eye).
        let depth = match plane_ray_depth(&ray, cl.z) {
            Some(t) => t,
            None if ray.dir.z.abs() > 1e-6 => continue,
            None => f64::MAX,
        };
        if hit_depth.is_some_and(|hd| hd + 5e-4 < depth) {
            continue;
        }
        if let Some(plane_pt) = on_plane(state, rect, pos, cl.z, pane) {
            for r in &cl.regions {
                if makepad_csg_cad::region::contains(&r.outer, plane_pt)
                    && !r.holes.iter().any(|h| makepad_csg_cad::region::contains(h, plane_pt))
                {
                    if best.is_none_or(|(_, bd)| depth < bd) {
                        best = Some((r, depth));
                    }
                    break;
                }
            }
        } else {
            for r in &cl.regions {
                let Some(outer_s) = r.outer.iter().map(|p| screen(state, rect, pane, *p, cl.z)).collect::<Option<Vec<_>>>() else { continue };
                if inside(&outer_s, pos) {
                    let in_hole = r.holes.iter().any(|h| {
                        h.iter().map(|p| screen(state, rect, pane, *p, cl.z)).collect::<Option<Vec<_>>>().is_some_and(|hs| inside(&hs, pos))
                    });
                    if !in_hole && best.is_none_or(|(_, bd)| depth < bd) {
                        best = Some((r, depth));
                    }
                }
            }
        }
    }
    best.map(|(r, _)| r)
}

/// Apply a single/double click on a sketch segment, overlapping fill region, or isolated spline.
/// Returns `true` if a sketch element was hit and handled.
fn pick_sketch_at(
    cx: &mut Cx,
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    hit: Option<RayHit>,
    mods: KeyModifiers,
    tap_count: u32,
    allow_fills: bool,
) -> bool {
    let arr = arrangement(state);

    // 1. Overlapping line/arc segment hit (additive toggle on single click; double-click selects whole parent spline).
    if let Some(seg) = segment_at(state, rect, pane, pos, hit, &arr) {
        if tap_count >= 2 {
            if let Some(k) = seg.source_splines.first().cloned() {
                let closed = find(state, &k).is_some_and(|s| s.closed && s.points.len() >= 3);
                edit(cx, |d| {
                    d.selected = vec![k.clone()];
                    d.fills = if closed { vec![k.clone()] } else { Vec::new() };
                    d.inset_extrude_focus = false;
                    d.selected_regions.clear();
                    d.selected_segments.clear();
                    d.selected_end = None;
                    d.sketch = Some(k.0.clone());
                    d.picked = None;
                    d.picked_points.clear();
                });
                cx.action(ShellAction::SelectSet(Vec::new()));
                return true;
            }
        }
        let seg_id = seg.id;
        let seg_zk = seg.z_key;
        let inst = seg.instance.clone();
        edit(cx, |d| {
            // Keep segments on one Z plane; switching planes starts a fresh additive selection.
            let same_plane = d.selected_segments.first().and_then(|id| arr.segment(*id)).is_none_or(|s| s.z_key == seg_zk);
            if !same_plane {
                d.selected_segments.clear();
            }
            if let Some(idx) = d.selected_segments.iter().position(|id| *id == seg_id) {
                d.selected_segments.remove(idx);
            } else {
                d.selected_segments.push(seg_id);
            }
            d.selected.clear();
            d.fills.clear();
            d.inset_extrude_focus = false;
            d.selected_regions.clear();
            d.selected_end = None;
            d.sketch = Some(inst);
            d.picked = None;
            d.picked_points.clear();
        });
        cx.action(ShellAction::SelectSet(Vec::new()));
        return true;
    }

    // 2. Overlapping fill region hit (additive toggle on single click; double-click selects whole parent spline).
    if allow_fills {
        if let Some(reg) = region_at(state, rect, pane, pos, hit, &arr) {
            if tap_count >= 2 {
                if let Some(k) = reg.source_splines.first().cloned() {
                    let closed = find(state, &k).is_some_and(|s| s.closed && s.points.len() >= 3);
                    edit(cx, |d| {
                        d.selected = vec![k.clone()];
                        d.fills = if closed { vec![k.clone()] } else { Vec::new() };
                        d.selected_regions.clear();
                        d.selected_segments.clear();
                        d.sketch = Some(k.0.clone());
                        d.picked = None;
                        d.picked_points.clear();
                    });
                    cx.action(ShellAction::SelectSet(Vec::new()));
                    return true;
                }
            }
            let reg_id = reg.id;
            let reg_zk = reg.z_key;
            let inst = reg.instance.clone();
            edit(cx, |d| {
                let same_plane = d.selected_regions.first().and_then(|id| arr.region(*id)).is_none_or(|r| r.z_key == reg_zk);
                if !same_plane {
                    d.selected_regions.clear();
                }
                if let Some(idx) = d.selected_regions.iter().position(|id| *id == reg_id) {
                    d.selected_regions.remove(idx);
                } else {
                    d.selected_regions.push(reg_id);
                }
                d.selected.clear();
                d.fills.clear();
                d.inset_extrude_focus = false;
                d.selected_segments.clear();
                d.selected_end = None;
                d.sketch = Some(inst);
                d.picked = None;
                d.picked_points.clear();
            });
            cx.action(ShellAction::SelectSet(Vec::new()));
            return true;
        }
    }

    // 3. Isolated (non-overlapping) spline or shape hit: classic whole-shape selection.
    let hit = spline_at(state, rect, pane, pos, hit)
        .filter(|k| !arr.overlapping_splines.contains(k))
        .or_else(|| allow_fills.then(|| fill_at(state, rect, pane, pos, hit)).flatten().filter(|k| !arr.overlapping_splines.contains(k)));
    if let Some(k) = hit {
        let closed = find(state, &k).is_some_and(|s| s.closed && s.points.len() >= 3);
        edit(cx, |d| {
            let had = d.selected.contains(&k);
            if mods.shift && had {
                d.selected.retain(|s| *s != k);
            } else if mods.shift {
                d.selected.push(k.clone());
            } else {
                d.selected = vec![k.clone()];
            }
            d.fills.retain(|f| *f != k && d.selected.contains(f));
            if closed && d.selected.contains(&k) {
                d.fills.push(k.clone());
            }
            d.inset_extrude_focus = false;
            d.selected_regions.clear();
            d.selected_segments.clear();
            d.selected_end = None;
            d.sketch = Some(k.0.clone());
            d.picked = None;
            d.picked_points.clear();
        });
        cx.action(ShellAction::SelectSet(Vec::new()));
        return true;
    }

    false
}

/// Screen position of the start point when drawing a 3+ point polyline/spline and hovering
/// within [`CLOSE_REACH`] of its first vertex to suggest closing the loop.
pub fn close_hover_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, d: &SketchDraft) -> Option<DVec2> {
    if !active(state) || d.shape.is_some() || d.points.len() < 3 {
        return None;
    }
    let first = screen_on(state, rect, pane, d.active_plane(), d.points[0], d.active_z())?;
    ((first - pos).length() <= CLOSE_REACH).then_some(first)
}

/// Target endpoint (`(screen_pos, smooth)`) when dragging an endpoint vertex of an existing open
/// 4+ point polyline/spline onto its opposite endpoint to close the loop.
pub fn drag_close_target(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<(DVec2, bool)> {
    if !d.hover_close {
        return None;
    }
    let e = d.change.as_ref()?;
    if !e.started || !e.points || e.kind != EditKind::Grab || d.picked_points.len() != 1 {
        return None;
    }
    let s = d.picked.as_ref().and_then(|k| look(state, d, k))?;
    if s.closed || s.shape.is_some() || s.points.len() < 4 {
        return None;
    }
    let drag_i = d.picked_points[0];
    let target_i = if drag_i == 0 {
        s.points.len() - 1
    } else if drag_i + 1 == s.points.len() {
        0
    } else {
        return None;
    };
    let at = screen_on(state, rect, pane, s.plane, s.points[target_i], s.z)?;
    Some((at, s.smooth))
}

/// Close all selected open polylines/splines that have at least 3 points, enabling their fills
/// so they can immediately be extruded. Returns `true` if any were closed.
pub fn close_selected(cx: &mut Cx, state: &AppState) -> bool {
    let mut by_sketch: Vec<(String, Vec<SketchSpline>)> = Vec::new();
    let mut closed_keys: Vec<Key> = Vec::new();
    for s in selected(state) {
        if s.closed || s.points.len() < 3 {
            continue;
        }
        closed_keys.push(key(s));
        let updated = SketchSpline { closed: true, ..s.clone() };
        match by_sketch.iter_mut().find(|(i, _)| *i == s.instance) {
            Some((_, list)) => list.push(updated),
            None => by_sketch.push((s.instance.clone(), vec![updated])),
        }
    }
    if by_sketch.is_empty() {
        return false;
    }
    for (instance, splines) in by_sketch {
        cx.action(PartAction::SketchSet { instance, splines });
    }
    edit(cx, |d| {
        for k in closed_keys {
            if !d.fills.contains(&k) {
                d.fills.push(k);
            }
        }
    });
    true
}

/// Open / break all selected closed splines/shapes (except text) back into open editable paths,
/// reversing `Close`. Returns `true` if any were opened.
pub fn open_selected(cx: &mut Cx, state: &AppState) -> bool {
    let mut by_sketch: Vec<(String, Vec<SketchSpline>)> = Vec::new();
    let mut opened_keys: Vec<Key> = Vec::new();
    for s in selected(state) {
        if !s.closed || s.text.is_some() || s.points.len() < 2 {
            continue;
        }
        opened_keys.push(key(s));
        let updated = SketchSpline { closed: false, shape: None, ..s.clone() };
        match by_sketch.iter_mut().find(|(i, _)| *i == s.instance) {
            Some((_, list)) => list.push(updated),
            None => by_sketch.push((s.instance.clone(), vec![updated])),
        }
    }
    if by_sketch.is_empty() {
        return false;
    }
    for (instance, splines) in by_sketch {
        cx.action(PartAction::SketchSet { instance, splines });
    }
    edit(cx, |d| {
        d.fills.retain(|k| !opened_keys.contains(k));
    });
    true
}

/// Which on-canvas handle is under `pos` (in hit-test priority order), for hover highlight,
/// cursor feedback, and tooltips.
pub fn hover_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, d: &SketchDraft) -> Option<HoverWidget> {
    if d.text_edit.is_some() || d.change.is_some() || d.grip.is_some() || d.lift.is_some() {
        return None;
    }
    if let Some(lw) = lathe_wall_knob(state, rect, pane, d) {
        if (lw.at - pos).length() <= TAPER_REACH {
            return Some(HoverWidget::LatheWall { wall: lw.wall, at: lw.at });
        }
    }
    if let Some(sk) = sheet_thickness_knob(state, rect, pane, d) {
        if (sk.at - pos).length() <= TAPER_REACH {
            return Some(HoverWidget::SheetThickness { thickness: sk.thickness, outward: sk.outward, is_sheet: sk.is_sheet, at: sk.at });
        }
    }
    if let Some(sf) = sheet_fill_knob(state, rect, pane, d) {
        if (sf.at - pos).length() <= TAPER_REACH {
            return Some(HoverWidget::SheetFill { at: sf.at });
        }
    }
    if let Some(k) = bevel_knobs(state, rect, pane, d).into_iter().find(|k| (k.at - pos).length() <= BEVEL_REACH) {
        return Some(HoverWidget::Bevel { is_top: k.is_top, value: k.value, chamfer: k.chamfer, at: k.at });
    }
    if let Some(t) = taper_knob(state, rect, pane, d) {
        if (t.at - pos).length() <= TAPER_REACH {
            return Some(HoverWidget::Taper { taper: t.taper, at: t.at });
        }
    }
    if let Some(tw) = twist_knob(state, rect, pane, d) {
        if (tw.at - pos).length() <= TAPER_REACH || to_polyline(pos, &tw.ring) <= REACH * 0.75 {
            return Some(HoverWidget::Twist { twist: tw.twist, at: tw.at });
        }
    }
    if let Some((foot, tip, h)) = lift_arrow_shown(state, rect, pane, d) {
        if lift_arrow_hit(foot, tip, pos) {
            let fresh = lift_target(state, d).is_some_and(|(s, made)| can_chain_extrude(state, d, &s, &made));
            return Some(HoverWidget::Height { height: h, fresh, at: tip });
        }
    }
    if let Some((k, grip, shape)) = grip_at(state, rect, pane, pos, d) {
        let (z, plane) = find(state, &k).map_or((0.0, None), |s| (s.z, s.plane));
        let at = if grip == Grip::Height {
            spiral_height_grip_screen(state, rect, pane, plane, z, &shape)
                .map(|(_, _, h)| h)
                .unwrap_or(pos)
        } else {
            grips_3d(&shape)
                .into_iter()
                .find(|(g, _, _)| *g == grip)
                .and_then(|(_, p, eh)| screen_on(state, rect, pane, plane, p, z + eh))
                .unwrap_or(pos)
        };
        return Some(HoverWidget::ShapeGrip { grip, at });
    }
    if !d.selected.is_empty() {
        let active_widget = widget(state, rect, pane, d);
        if let Some(ref w) = active_widget {
            if let Some((kind, tip)) = tangent_handle_at(w, pos) {
                return Some(HoverWidget::Widget { kind, axis: None, at: tip, vertex: w.vertex.map(|v| [v.turn, v.scale]) });
            }
        }
        if let Some((k, i)) = point_at(state, rect, pane, pos, d) {
            if d.picked.as_ref() == Some(&k) && d.picked_points.len() == 1 && d.picked_points[0] == i {
                if let Some(w) = active_widget {
                    return Some(HoverWidget::Widget { kind: EditKind::Grab, axis: None, at: w.at, vertex: w.vertex.map(|v| [v.turn, v.scale]) });
                }
            }
            let at = find(state, &k)
                .and_then(|s| s.points.get(i).and_then(|p| screen_on(state, rect, pane, s.plane, *p, s.z)))
                .unwrap_or(pos);
            return Some(HoverWidget::Vertex { index: i, at });
        }
        if let Some(w) = active_widget {
            if let Some((kind, axis)) = widget_at(&w, state, rect, pane, d, pos) {
                return Some(HoverWidget::Widget { kind, axis, at: pos, vertex: w.vertex.map(|v| [v.turn, v.scale]) });
            }
        }
    }
    if let Some((end, at)) = end_shape_at(state, rect, pane, pos, d) {
        return Some(HoverWidget::EndShape { at, can_to_spline: end.can_to_spline, selected: end.selected });
    }
    None
}

/// Whether `pos` hits one of the unified 3D extrusion/wall handles (bevel, taper, twist, height,
/// or selectable top end-shape outline) or an active 2D basic-shape grip, or one of them is
/// currently being dragged. Lets `FabPartGizmo` and `FabShapeHandles` yield cleanly to these
/// handles without stealing clicks, cursors, or triggering picks.
pub fn extrude_handle_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2) -> bool {
    if !editing(state) {
        return false;
    }
    let d = draft();
    if d.text_edit.is_some() || d.lift.is_some() || d.grip.is_some() || d.center_press.is_some() || d.offset_op.is_some() || d.bridge_op.is_some() || d.edge_loop_op.is_some() || d.face_inset_op.is_some() || d.modal_click_swallow {
        return true;
    }
    if d.change.is_some() || (active(state) && (!d.points.is_empty() || d.anchor.is_some())) {
        return false;
    }
    lathe_wall_knob(state, rect, pane, &d).is_some_and(|lw| (lw.at - pos).length() <= TAPER_REACH)
        || sheet_thickness_knob(state, rect, pane, &d).is_some_and(|sk| (sk.at - pos).length() <= TAPER_REACH)
        || sheet_fill_knob(state, rect, pane, &d).is_some_and(|sf| (sf.at - pos).length() <= TAPER_REACH)
        || bevel_knobs(state, rect, pane, &d).iter().any(|k| (k.at - pos).length() <= BEVEL_REACH)
        || taper_knob(state, rect, pane, &d).is_some_and(|t| (t.at - pos).length() <= TAPER_REACH)
        || twist_knob(state, rect, pane, &d).is_some_and(|tw| (tw.at - pos).length() <= TAPER_REACH || to_polyline(pos, &tw.ring) <= REACH * 0.75)
        || lift_arrow_shown(state, rect, pane, &d).is_some_and(|(foot, tip, _)| lift_arrow_hit(foot, tip, pos))
        || grip_at(state, rect, pane, pos, &d).is_some()
        || (!d.selected.is_empty() && (point_at(state, rect, pane, pos, &d).is_some() || widget(state, rect, pane, &d).is_some_and(|w| widget_at(&w, state, rect, pane, &d, pos).is_some())))
        || end_shape_at(state, rect, pane, pos, &d).is_some()
}

/// True while the pointer is hovering or actively dragging any on-canvas sketch or extrusion handle.
pub fn handle_busy() -> bool {
    session::with(|s| {
        s.sketch.text_edit.is_some()
            || s.sketch.hover_widget.is_some()
            || s.sketch.lift.is_some()
            || s.sketch.grip.is_some()
            || s.sketch.change.is_some()
            || s.sketch.center_press.is_some()
            || s.sketch.offset_op.as_ref().is_some_and(|o| o.dragging)
            || s.sketch.bridge_op.as_ref().is_some_and(|b| b.dragging_handle.is_some())
            || s.sketch.edge_loop_op.is_some()
            || s.sketch.face_inset_op.is_some()
            || s.sketch.modal_click_swallow
    })
}

fn hover_cursor(w: HoverWidget) -> MouseCursor {
    match w {
        HoverWidget::Bevel { .. } | HoverWidget::Height { .. } => MouseCursor::NsResize,
        HoverWidget::Taper { .. }
        | HoverWidget::LatheWall { .. }
        | HoverWidget::SheetThickness { .. }
        | HoverWidget::Widget { kind: EditKind::Scale, vertex: Some(_), .. } => MouseCursor::EwResize,
        HoverWidget::Twist { .. }
        | HoverWidget::SheetFill { .. }
        | HoverWidget::EndShape { .. }
        | HoverWidget::Widget { kind: EditKind::Turn | EditKind::Tilt(_) | EditKind::Tangent { .. }, .. } => MouseCursor::Hand,
        HoverWidget::ShapeGrip { grip: Grip::Height, .. } => MouseCursor::NsResize,
        HoverWidget::ShapeGrip { .. } | HoverWidget::Vertex { .. } | HoverWidget::Widget { .. } => MouseCursor::Move,
    }
}

/// Whether `nav` binds right-drag to camera motion even while `Tool::Sketch` is active.
fn nav_uses_secondary_while_sketching(nav: NavScheme) -> bool {
    matches!(nav, NavScheme::Onshape)
}

/// Whether the sketch tool claims the scroll wheel right now (used by Edge Loop Cut mode to
/// adjust the number of evenly spaced cuts without zooming the camera).
pub fn owns_scroll(state: &AppState) -> bool {
    editing(state) && session::with(|s| s.sketch.edge_loop_op.is_some())
}

/// True while inline text-editing mode (entered by double-clicking 2D or 3D text) is active.
pub fn text_editing() -> bool {
    session::with(|s| s.sketch.text_edit.is_some())
}

/// Snapshot of the active inline text-editing session, if any.
pub fn active_text_edit() -> Option<ActiveTextEdit> {
    session::with(|s| s.sketch.text_edit.clone())
}

/// Intersect pointer ray at `pos` with `(plane, z)` in sketch-plane 2D mm.
pub fn point_on_plane(
    state: &AppState,
    rect: Rect,
    pos: DVec2,
    plane: Option<SketchPlane>,
    z: f64,
    pane: PaneId,
) -> Option<[f64; 2]> {
    on_plane_frame(state, rect, pos, plane, z, pane)
}

/// Active typography sample for the contextual toolbar: active inline edit, selected 2D text
/// spline(s), selected 3D extruded text part, or the Sketch Text tool draft when active.
/// Returns `Some((text, is_tool_draft_only))`.
pub fn contextual_text(state: &AppState) -> Option<(SketchText, bool)> {
    let d = draft();
    if let Some(te) = &d.text_edit {
        return Some((te.current.clone(), false));
    }
    if editing(state) {
        if !d.selected.is_empty() && d.selected.iter().all(|k| find(state, k).is_some_and(|s| s.text.is_some())) {
            if let Some(t) = d.selected.first().and_then(|k| find(state, k)).and_then(|s| s.text.clone()) {
                return Some((t, false));
            }
        }
        if let Some((k, true)) = selected_or_active_text_key(state) {
            if let Some(t) = find(state, &k).and_then(|s| s.text.clone()) {
                return Some((t, false));
            }
        }
    }
    if active(state) && d.text_mode {
        return Some((draft_text_template(&d, [0.0, 0.0], d.text_size), true));
    }
    None
}

fn sync_draft_from_text(s: &mut SketchDraft, t: &SketchText) {
    s.text_value = t.text.clone();
    s.text_size = t.size;
    s.text_mono = t.mono;
    s.text_font = t.font.clone();
    s.text_style = t.style.clone();
    s.text_weight = t.weight;
    s.text_italic = t.italic;
    s.text_spacing = t.spacing;
    s.text_line_height = t.line_height;
    s.text_align = t.align;
    s.text_kerning = t.kerning;
    s.text_uppercase = t.uppercase;
}

/// Apply a typography mutation from the contextual toolbar to whatever text is active:
/// - active inline 3D edit (`update_text_edit`),
/// - selected 2D text spline(s) or selected 3D extruded text (`SketchPreview` if `preview_only`, else `SketchSet`),
/// - or Sketch Text tool defaults when placing new text.
pub fn apply_contextual_text(
    cx: &mut Cx,
    state: &AppState,
    preview_only: bool,
    mut mutate: impl FnMut(&mut SketchText),
) -> bool {
    if text_editing() {
        return update_text_edit(cx, |t| mutate(t));
    }
    let d = draft();
    // 1. Selected 2D text splines
    let sel_2d: Vec<SketchSpline> = if editing(state)
        && !d.selected.is_empty()
        && d.selected.iter().all(|k| find(state, k).is_some_and(|s| s.text.is_some()))
    {
        d.selected.iter().filter_map(|k| find(state, k).cloned()).collect()
    } else {
        Vec::new()
    };
    if !sel_2d.is_empty() {
        let mut by_inst: Vec<(String, Vec<SketchSpline>)> = Vec::new();
        let mut first_updated: Option<SketchText> = None;
        for sp in sel_2d {
            let Some(mut t) = sp.text.clone() else { continue };
            mutate(&mut t);
            t.size = t.size.clamp(1.0, 500.0);
            t.spacing = t.spacing.clamp(-20.0, 100.0);
            t.line_height = t.line_height.clamp(0.4, 6.0);
            if first_updated.is_none() {
                first_updated = Some(t.clone());
            }
            let updated = text_spline(&sp, t);
            if let Some((_, list)) = by_inst.iter_mut().find(|(i, _)| *i == sp.instance) {
                list.push(updated);
            } else {
                by_inst.push((sp.instance.clone(), vec![updated]));
            }
        }
        if let Some(t) = &first_updated {
            session::with(|s| sync_draft_from_text(&mut s.sketch, t));
        }
        for (instance, splines) in by_inst {
            if preview_only {
                cx.action(PartAction::SketchPreview(Some(SketchLive { instance, splines, remake: None })));
            } else {
                cx.action(PartAction::SketchSet { instance, splines });
            }
        }
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
        return true;
    }
    // 2. Selected 3D extruded text object
    if let Some((k, true)) = selected_or_active_text_key(state) {
        if let Some(sp) = find(state, &k).cloned() {
            if let Some(mut t) = sp.text.clone() {
                mutate(&mut t);
                t.size = t.size.clamp(1.0, 500.0);
                t.spacing = t.spacing.clamp(-20.0, 100.0);
                t.line_height = t.line_height.clamp(0.4, 6.0);
                session::with(|s| sync_draft_from_text(&mut s.sketch, &t));
                let updated = text_spline(&sp, t);
                if preview_only {
                    cx.action(PartAction::SketchPreview(Some(SketchLive {
                        instance: sp.instance,
                        splines: vec![updated],
                        remake: None,
                    })));
                } else {
                    cx.action(PartAction::SketchSet { instance: sp.instance, splines: vec![updated] });
                }
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
                return true;
            }
        }
    }
    // 3. Sketch Text tool creation defaults
    if active(state) && d.text_mode {
        session::with(|s| {
            let mut t = draft_text_template(&s.sketch, [0.0, 0.0], s.sketch.text_size);
            mutate(&mut t);
            t.size = t.size.clamp(1.0, 500.0);
            t.spacing = t.spacing.clamp(-20.0, 100.0);
            t.line_height = t.line_height.clamp(0.4, 6.0);
            sync_draft_from_text(&mut s.sketch, &t);
        });
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
        return true;
    }
    false
}

/// The underlying `SketchText` spline for an extruded 3D text `PlatePart`, if `part` is one.
pub fn text_spline_of_part<'a>(state: &'a AppState, part: &PlatePart) -> Option<&'a SketchSpline> {
    let (instance, _, SketchMake::Extrude { of, .. }) = super::transform::sketch_solid(state, part)? else {
        return None;
    };
    state
        .plate
        .sketches
        .iter()
        .find(|s| s.instance == instance && s.name == of && s.text.is_some())
}

/// If the current 2D sketch selection or active 3D part selection is a single text object,
/// return `(key, from_3d)`.
pub fn selected_or_active_text_key(state: &AppState) -> Option<(Key, bool)> {
    if !editing(state) {
        return None;
    }
    let d = draft();
    if d.selected.len() == 1 {
        let k = &d.selected[0];
        if find(state, k).is_some_and(|s| s.text.is_some()) {
            return Some((k.clone(), false));
        }
    }
    let part = state
        .scene_state
        .selection
        .active
        .and_then(|el| state.plate.part_of(el))
        .and_then(|i| state.plate.parts.get(i))?;
    let sp = text_spline_of_part(state, part)?;
    Some((key(sp), true))
}

/// Resolve the text spline `(key, from_3d)` under a primary double-click at `pos` / `hit`.
fn text_at_double_click(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    hit: Option<RayHit>,
    d: &SketchDraft,
) -> Option<(Key, bool)> {
    if !editing(state) {
        return None;
    }
    if let Some(h) = hit {
        if let Some(part) = state.plate.part_of(h.element).and_then(|i| state.plate.parts.get(i)) {
            if let Some(sp) = text_spline_of_part(state, part) {
                return Some((key(sp), true));
            }
        }
    }
    if let Some(k) = spline_at(state, rect, pane, pos, hit).or_else(|| fill_at(state, rect, pane, pos, hit)) {
        if find(state, &k).is_some_and(|s| s.text.is_some()) {
            return Some((k, false));
        }
    }
    if d.selected.len() == 1 {
        let k = &d.selected[0];
        if find(state, k).is_some_and(|s| s.text.is_some()) {
            if let Some(w) = widget(state, rect, pane, d) {
                if (pos - w.at).length() <= REACH * 1.6 {
                    return Some((k.clone(), false));
                }
            }
        }
    }
    None
}

/// True when a primary double-click at `(pos, hit)` hits a 2D or 3D text object (so the camera
/// navigator skips recentering and lets text editing take the gesture).
pub fn double_click_targets_text(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    hit: Option<RayHit>,
) -> bool {
    if !editing(state) || active(state) {
        return false;
    }
    let d = draft();
    text_at_double_click(state, rect, pane, pos, hit, &d).is_some()
}

/// Enter inline text-editing mode for text spline `key` (2D sketch text or 3D extruded text).
pub fn begin_text_edit(cx: &mut Cx, state: &AppState, key: Key, pane: PaneId, from_3d: bool) -> bool {
    if !editing(state) || state.slice_blocks_edits() {
        return false;
    }
    let Some(base) = find(state, &key).cloned() else {
        return false;
    };
    let Some(txt) = base.text.clone() else {
        return false;
    };
    session::with(|s| {
        s.sketch.change = None;
        s.sketch.center_press = None;
        s.sketch.lift = None;
        s.sketch.grip = None;
        s.sketch.hover_widget = None;
        s.sketch.grab_by = None;
        s.sketch.snapped = None;
        s.sketch.dim_entry = None;
        sync_draft_from_text(&mut s.sketch, &txt);
        s.sketch.sketch = Some(key.0.clone());
        s.sketch.selected_regions.clear();
        s.sketch.selected_segments.clear();
        s.sketch.selected_end = None;
        s.sketch.picked = None;
        s.sketch.picked_points.clear();
        if from_3d {
            s.sketch.selected.clear();
            s.sketch.fills.clear();
        } else {
            s.sketch.selected = vec![key.clone()];
            s.sketch.fills = vec![key.clone()];
        }
        let text_len = txt.text.len();
        s.sketch.text_edit = Some(ActiveTextEdit {
            key: key.clone(),
            base,
            current: txt,
            pane,
            cursor: text_len,
            anchor: 0,
            desired_x: None,
            dragging: false,
            is_new: false,
            from_3d,
            blink_epoch: Cx::time_now(),
            undo_stack: Vec::new(),
        });
    });
    cx.set_key_focus(Area::Empty);
    super::sync_creation_ime(cx);
    if !from_3d {
        cx.action(ShellAction::SelectSet(Vec::new()));
    } else if state.picks.sequential || super::picks::active(state) {
        cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
    }
    crate::ui::redraw(
        cx,
        &[ids!(tool_overlay), ids!(tab_viewport), ids!(part_gizmo), ids!(ai_prompt)],
    );
    true
}

/// Apply a live edit (`text`, font, cut, `size`, tracking, line height, alignment, etc.)
/// to the active inline text-editing session.
pub fn update_text_edit(cx: &mut Cx, mutate: impl FnOnce(&mut SketchText)) -> bool {
    let updated = session::with(|s| {
        let Some(te) = &mut s.sketch.text_edit else { return None };
        mutate(&mut te.current);
        te.current.size = te.current.size.clamp(1.0, 500.0);
        te.current.spacing = te.current.spacing.clamp(-20.0, 100.0);
        te.current.line_height = te.current.line_height.clamp(0.4, 6.0);
        let len = te.current.text.len();
        te.cursor = te.cursor.min(len);
        te.anchor = te.anchor.min(len);
        te.blink_epoch = Cx::time_now();
        let cur_snap = te.current.clone();
        let out = (te.key.0.clone(), te.current.text.trim().is_empty(), text_spline(&te.base, cur_snap.clone()));
        sync_draft_from_text(&mut s.sketch, &cur_snap);
        Some(out)
    });
    let Some((instance, empty, spline)) = updated else {
        return false;
    };
    if !empty {
        cx.action(PartAction::SketchPreview(Some(SketchLive {
            instance,
            splines: vec![spline],
            remake: None,
        })));
    }
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    true
}

/// Commit (`apply == true`) or cancel (`apply == false`) the active inline text-editing session.
pub fn finish_text_edit(cx: &mut Cx, apply: bool) -> bool {
    let taken = session::with(|s| s.sketch.text_edit.take());
    let Some(te) = taken else {
        return false;
    };
    super::sync_creation_ime(cx);
    let changed_text = te.base.text.as_ref() != Some(&te.current);
    if apply && !te.current.text.trim().is_empty() && changed_text {
        let updated = text_spline(&te.base, te.current);
        cx.action(PartAction::SketchSet {
            instance: te.key.0,
            splines: vec![updated],
        });
    } else {
        cx.action(PartAction::SketchPreview(None));
    }
    crate::ui::redraw(
        cx,
        &[ids!(tool_overlay), ids!(tab_viewport), ids!(part_gizmo), ids!(ai_prompt)],
    );
    true
}

/// Screen bounding box `(lo, hi)` of the active inline text-editing target (2D glyph box or 3D extrusion box).
pub fn text_edit_screen_bounds(state: &AppState, rect: Rect, pane: PaneId) -> Option<(DVec2, DVec2)> {
    let te = active_text_edit()?;
    let live = text_spline(&te.base, te.current);
    let extrude_h = if te.from_3d {
        state
            .plate
            .sketch_solids
            .iter()
            .find_map(|(inst, _, make)| match make {
                SketchMake::Extrude { of, height, .. } if *inst == te.key.0 && *of == te.key.1 => Some(*height),
                _ => None,
            })
            .unwrap_or(0.0)
    } else {
        0.0
    };
    let mut lo = dvec2(f64::MAX, f64::MAX);
    let mut hi = dvec2(f64::MIN, f64::MIN);
    let mut any = false;
    for &p in &live.points {
        for z_off in [0.0, extrude_h] {
            if let Some(s) = screen_on(state, rect, pane, live.plane, p, live.z + z_off) {
                lo.x = lo.x.min(s.x);
                lo.y = lo.y.min(s.y);
                hi.x = hi.x.max(s.x);
                hi.y = hi.y.max(s.y);
                any = true;
            }
        }
    }
    any.then_some((lo, hi))
}

/// Whether the press is the splines' (the navigator leaves it to [`handle`]): a change under
/// way, a control point, the widget, a spline's line; a middle or secondary (two-finger) click
/// ending a spline being drawn.
pub fn owns_input(state: &AppState, input: &ViewportInput, pane: PaneId) -> bool {
    if !editing(state) {
        return false;
    }
    let d = draft();
    if d.project_pick || d.slice_pick || d.sweep_pick.is_some() {
        return matches!(
            input.kind,
            ViewportInputKind::PointerDown { button: PointerButton::Primary | PointerButton::Secondary, .. }
        );
    }
    if d.offset_op.is_some() {
        return match input.kind {
            ViewportInputKind::PointerDown { button: PointerButton::Middle, .. } => true,
            ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
                offset_gizmo_screen(state, input.rect, pane, &d)
                    .is_some_and(|g| (g.knob - pos).length() <= TAPER_REACH + 4.0)
            }
            ViewportInputKind::PointerMove { buttons, .. } => {
                d.offset_op.as_ref().is_some_and(|o| o.dragging && buttons & 1 != 0)
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => {
                d.offset_op.as_ref().is_some_and(|o| o.dragging)
            }
            _ => false,
        };
    }
    if d.bridge_op.is_some() {
        return match input.kind {
            ViewportInputKind::PointerDown { button: PointerButton::Middle, .. } => true,
            ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
                bridge_gizmo_screen(state, input.rect, pane, &d)
                    .and_then(|g| bridge_gizmo_hit(&g, pos))
                    .is_some()
            }
            ViewportInputKind::PointerMove { buttons, .. } => {
                d.bridge_op.as_ref().is_some_and(|b| b.dragging_handle.is_some() && buttons & 1 != 0)
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => {
                d.bridge_op.as_ref().is_some_and(|b| b.dragging_handle.is_some())
            }
            _ => false,
        };
    }
    if d.center_press.is_some() {
        return matches!(
            input.kind,
            ViewportInputKind::PointerMove { .. }
                | ViewportInputKind::PointerUp { button: PointerButton::Primary, .. }
                | ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. }
        );
    }
    if let Some(ref op) = d.edge_loop_op {
        return match input.kind {
            ViewportInputKind::PointerDown { button: PointerButton::Middle, pos, .. } => {
                let hit_obj = input.hit.and_then(|h| state.plate.part_of(h.element)).map(|i| state.plate.parts[i].object.as_str());
                op.hover.is_some() || super::edge_loop::hit_test(state, input.rect, pane, pos, hit_obj).is_some()
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary | PointerButton::Secondary, .. } => true,
            _ => false,
        };
    }
    if let Some(te) = &d.text_edit {
        if te.pane == pane {
            return match input.kind {
                ViewportInputKind::PointerDown { button: PointerButton::Primary, .. } => true,
                ViewportInputKind::PointerMove { .. } | ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => te.dragging,
                _ => false,
            };
        }
    }
    if d.face_inset_op.is_some() {
        return matches!(
            input.kind,
            ViewportInputKind::PointerDown { button: PointerButton::Primary | PointerButton::Middle | PointerButton::Secondary, .. }
                | ViewportInputKind::PointerUp { button: PointerButton::Primary | PointerButton::Secondary, .. }
                | ViewportInputKind::PointerMove { .. }
        );
    }
    if d.modal_click_swallow {
        return matches!(
            input.kind,
            ViewportInputKind::PointerUp { .. } | ViewportInputKind::HoverOut
        );
    }
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, tap_count } => {
            if !active(state) && tap_count >= 2 && !mods.shift && !mods.control && !mods.logo && !mods.alt
                && text_at_double_click(state, input.rect, pane, pos, input.hit, &d).is_some()
            {
                return true;
            }
            let arr = arrangement(state);
            d.change.is_some()
                || d.dim_entry.as_ref().is_some_and(|e| matches!(e.mode, SketchDimMode::WallParams { .. }))
                || (mods.control && !mods.logo && !mods.alt && spline_segment_insert_at(state, input.rect, pane, pos, &d).is_some())
                || lathe_wall_knob(state, input.rect, pane, &d).is_some_and(|lw| (lw.at - pos).length() <= TAPER_REACH)
                || sheet_thickness_knob(state, input.rect, pane, &d).is_some_and(|sk| (sk.at - pos).length() <= TAPER_REACH)
                || sheet_fill_knob(state, input.rect, pane, &d).is_some_and(|sf| (sf.at - pos).length() <= TAPER_REACH)
                || lift_arrow_shown(state, input.rect, pane, &d).is_some_and(|(_, tip, _)| (tip - pos).length() <= BEVEL_REACH)
                || taper_knob(state, input.rect, pane, &d).is_some_and(|t| (t.at - pos).length() <= TAPER_REACH)
                || twist_knob(state, input.rect, pane, &d).is_some_and(|tw| (tw.at - pos).length() <= TAPER_REACH || to_polyline(pos, &tw.ring) <= REACH * 0.75)
                || bevel_knobs(state, input.rect, pane, &d).iter().any(|k| (k.at - pos).length() <= BEVEL_REACH)
                || active(state)
                || grip_at(state, input.rect, pane, pos, &d).is_some()
                || point_at(state, input.rect, pane, pos, &d).is_some()
                || widget(state, input.rect, pane, &d).is_some_and(|w| widget_at(&w, state, input.rect, pane, &d, pos).is_some())
                || end_shape_at(state, input.rect, pane, pos, &d).is_some()
                || segment_at(state, input.rect, pane, pos, input.hit, &arr).is_some()
                || (!active(state) && region_at(state, input.rect, pane, pos, input.hit, &arr).is_some())
                || spline_at(state, input.rect, pane, pos, input.hit).is_some_and(|k| !arr.overlapping_splines.contains(&k))
                || (!active(state) && fill_at(state, input.rect, pane, pos, input.hit).is_some_and(|k| !arr.overlapping_splines.contains(&k)))
        }
        // a middle click or secondary (two-finger) click concludes a spline being drawn
        ViewportInputKind::PointerDown { button: PointerButton::Middle, .. } => (active(state) && d.points.len() >= 2) || d.change.as_ref().is_some_and(|e| !e.held),
        ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. } => {
            d.change.is_some()
                || (active(state) && !d.points.is_empty() && !nav_uses_secondary_while_sketching(state.ui.nav))
        }
        _ => false,
    }
}

/// Whether a change after the pointer is under way (the app's keys give it Enter, Escape and the
/// axes).
pub fn changing() -> bool {
    session::with(|s| s.sketch.change.as_ref().is_some_and(|e| !e.held))
}

/// True while an interactive sketch lift or shape-grip drag is in progress.
pub fn lift_or_grip_active() -> bool {
    session::with(|s| s.sketch.lift.is_some() || s.sketch.grip.is_some())
}

/// Cancel any in-flight sketch lift/grip drag or wall numeric entry without committing.
pub fn cancel_active_edit(cx: &mut Cx) -> bool {
    let had = session::with(|s| {
        let wall_dim = matches!(s.sketch.dim_entry, Some(SketchDimEntry { mode: SketchDimMode::WallParams { .. }, .. }));
        let had = s.sketch.text_edit.is_some()
            || s.sketch.lift.is_some()
            || s.sketch.grip.is_some()
            || s.sketch.offset_op.is_some()
            || s.sketch.bridge_op.is_some()
            || s.sketch.edge_loop_op.is_some()
            || s.sketch.face_inset_op.is_some()
            || s.sketch.center_press.is_some()
            || s.sketch.sweep_pick.is_some()
            || s.sketch.project_pick
            || s.sketch.slice_pick
            || wall_dim;
        s.sketch.text_edit = None;
        s.sketch.lift = None;
        s.sketch.center_press = None;
        s.sketch.grip = None;
        s.sketch.offset_op = None;
        s.sketch.bridge_op = None;
        s.sketch.edge_loop_op = None;
        s.sketch.face_inset_op = None;
        s.sketch.sweep_pick = None;
        s.sketch.sweep_hover = None;
        s.sketch.project_pick = false;
        s.sketch.project_hover = None;
        s.sketch.slice_pick = false;
        s.sketch.slice_hover = None;
        s.sketch.snapped = None;
        if wall_dim {
            s.sketch.dim_entry = None;
        }
        had
    });
    if had {
        cx.action(PartAction::SketchPreview(None));
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    had
}

/// G, R or S with points picked or splines selected: their change after the pointer begins (the
/// app's keys ask first). False with neither: the key is the gizmo's.
pub fn modal(cx: &mut Cx, state: &AppState, kind: EditKind) -> bool {
    let d = draft();
    if !editing(state) || d.change.is_some() {
        return false;
    }
    let points = !d.picked_points.is_empty();
    if !points && selected(state).is_empty() {
        return false;
    }
    let base = base(state, &d);
    edit(cx, |d| {
        d.grab_by = None;
        d.change = Some(Change {
            kind, points, held: false, axis: None, started: false, from: DVec2::default(), to: DVec2::default(),
            pivot: DVec2::default(), from_plane: [0.0; 2], to_plane: [0.0; 2], per_mm: [DVec2::default(); 3], base,
            shift: false,
            tilt: TiltState::default(),
        });
    });
    true
}

/// Shift Z during a change after the pointer: free over its plane again.
pub fn free_axis(cx: &mut Cx) {
    edit(cx, |d| {
        if let Some(e) = &mut d.change {
            if matches!(e.kind, EditKind::GrabPlane(_)) {
                e.kind = EditKind::Grab;
            }
            e.axis = None;
        }
    });
}

/// X, Y or Z during a change after the pointer: keeps Move/Scale to that axis, or switches
/// whole-shape Rotate between Tilt X, Tilt Y, and in-plane Turn Z.
pub fn axis_key(cx: &mut Cx, axis: Axis) -> bool {
    if !changing() {
        return false;
    }
    edit(cx, |d| {
        if let Some(e) = &mut d.change {
            if !e.points && matches!(e.kind, EditKind::Turn | EditKind::Tilt(_)) {
                let next = match axis {
                    Axis::X => if e.kind == EditKind::Tilt(0) { EditKind::Turn } else { EditKind::Tilt(0) },
                    Axis::Y => if e.kind == EditKind::Tilt(1) { EditKind::Turn } else { EditKind::Tilt(1) },
                    Axis::Z => EditKind::Turn,
                };
                e.kind = next;
                e.axis = None;
                e.from = e.to;
                e.tilt.prev = None;
                e.tilt.deg = 0.0;
            } else if !e.points && matches!(e.kind, EditKind::Grab | EditKind::GrabPlane(_)) {
                if matches!(e.kind, EditKind::GrabPlane(_)) {
                    e.kind = EditKind::Grab;
                    e.axis = Some(axis);
                } else {
                    e.axis = if e.axis == Some(axis) { None } else { Some(axis) };
                }
            } else {
                e.axis = if e.axis == Some(axis) { None } else { Some(axis) };
            }
        }
    });
    true
}

/// Shift+X, Shift+Y, or Shift+Z during a change after the pointer: constrains whole-shape Move
/// to the plane perpendicular to `axis` (YZ, XZ, or XY), or keeps vertex Move in its 2D plane.
pub fn plane_key(cx: &mut Cx, axis: Axis) -> bool {
    if !changing() {
        return false;
    }
    edit(cx, |d| {
        if let Some(e) = &mut d.change {
            if !e.points && matches!(e.kind, EditKind::Grab | EditKind::GrabPlane(_)) {
                e.kind = if e.kind == EditKind::GrabPlane(axis) {
                    EditKind::Grab
                } else {
                    EditKind::GrabPlane(axis)
                };
                e.axis = None;
            } else if e.points && e.kind == EditKind::Grab {
                match axis {
                    Axis::X => e.axis = if e.axis == Some(Axis::Y) { None } else { Some(Axis::Y) },
                    Axis::Y => e.axis = if e.axis == Some(Axis::X) { None } else { Some(Axis::X) },
                    Axis::Z => e.axis = None,
                }
            }
        }
    });
    true
}

/// Live 3D axis guide line and readout for an active sketch gizmo drag or modal `G`/`R`/`S` edit.
pub fn active_transform_hud(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<TransformHud> {
    let e = d.change.as_ref().filter(|e| e.started)?;
    if e.points && d.picked_points.len() == 1 && matches!(e.kind, EditKind::Turn | EditKind::Scale | EditKind::Tangent { .. }) {
        return None;
    }
    let (mid, z, pl) = middle(state, d, e.points)?;
    let (origin_3d, frame) = plane_origin_and_frame(pl, mid, z);
    let guide_for = |ax: usize| -> Option<(DVec2, DVec2, usize)> {
        let dir = frame[ax];
        let a = screen_3d(state, rect, pane, [origin_3d[0] - dir[0] * 120.0, origin_3d[1] - dir[1] * 120.0, origin_3d[2] - dir[2] * 120.0])?;
        let b = screen_3d(state, rect, pane, [origin_3d[0] + dir[0] * 120.0, origin_3d[1] + dir[1] * 120.0, origin_3d[2] + dir[2] * 120.0])?;
        Some((a, b, ax))
    };
    let anchor = e.to + dvec2(14.0, -10.0);
    match e.kind {
        EditKind::Grab | EditKind::GrabPlane(_) => {
            let delta = d.grab_by.unwrap_or([e.to_plane[0] - e.from_plane[0], e.to_plane[1] - e.from_plane[1], 0.0]);
            let (guide, label, color_idx) = match (e.kind, e.axis) {
                (EditKind::Grab, Some(Axis::X)) => (guide_for(0), format!("X {:+.1} mm", delta[0]), Some(0)),
                (EditKind::Grab, Some(Axis::Y)) => (guide_for(1), format!("Y {:+.1} mm", delta[1]), Some(1)),
                (EditKind::Grab, Some(Axis::Z)) => (guide_for(2), format!("Z {:+.1} mm", delta[2]), Some(2)),
                (EditKind::GrabPlane(Axis::X), _) => (None, format!("YZ {:+.1}, {:+.1} mm", delta[1], delta[2]), Some(0)),
                (EditKind::GrabPlane(Axis::Y), _) => (None, format!("XZ {:+.1}, {:+.1} mm", delta[0], delta[2]), Some(1)),
                (EditKind::GrabPlane(Axis::Z), _) => (None, format!("XY {:+.1}, {:+.1} mm", delta[0], delta[1]), Some(2)),
                _ => {
                    let lbl = if delta[2].abs() > 0.05 {
                        format!("Move {:+.1}, {:+.1}, {:+.1} mm", delta[0], delta[1], delta[2])
                    } else {
                        format!("Move {:+.1}, {:+.1} mm", delta[0], delta[1])
                    };
                    (None, lbl, None)
                }
            };
            Some(TransformHud { axis_guide: guide, label, anchor, color_idx })
        }
        EditKind::Turn => {
            let deg = effective_turn_deg(e);
            let label = if e.held {
                format!("Z {deg:+.1}°")
            } else {
                format!("Rotate Z {deg:+.1}°  (X/Y/Z axis)")
            };
            Some(TransformHud { axis_guide: (!e.held).then(|| guide_for(2)).flatten(), label, anchor, color_idx: Some(2) })
        }
        EditKind::Tilt(a) => {
            let deg = effective_tilt_deg(e);
            let idx = (a as usize).min(1);
            let ax = if idx == 0 { "X" } else { "Y" };
            let label = if e.held {
                format!("{ax} {deg:+.1}°")
            } else {
                format!("Rotate {ax} {deg:+.1}°  (X/Y/Z axis)")
            };
            Some(TransformHud { axis_guide: (!e.held).then(|| guide_for(idx)).flatten(), label, anchor, color_idx: Some(idx) })
        }
        EditKind::Scale => {
            let (a, b) = (e.from - e.pivot, e.to - e.pivot);
            let ratio = if a.length() > 1.0 { b.length() / a.length() } else { 1.0 };
            let (guide, label, color_idx) = match e.axis {
                Some(Axis::X) => (guide_for(0), format!("Scale X {ratio:.2}×"), Some(0)),
                Some(Axis::Y) => (guide_for(1), format!("Scale Y {ratio:.2}×"), Some(1)),
                _ => (None, format!("Scale {ratio:.2}×"), None),
            };
            Some(TransformHud { axis_guide: guide, label, anchor, color_idx })
        }
        EditKind::Tangent { .. } => None,
    }
}

/// The splines as the change under way leaves them, shown live with their solids (the app
/// evaluates only the newest; the change's own edit commits it).
fn preview(cx: &mut Cx, state: &AppState) {
    let moved = changed(state, &draft());
    if let Some(first) = moved.first() {
        let instance = first.instance.clone();
        let splines = moved.into_iter().filter(|s| s.instance == instance).collect();
        cx.action(PartAction::SketchPreview(Some(SketchLive { instance, splines, remake: None })));
    }
}

/// The change under way applied (one undo step a sketch), or put back.
pub fn finish(cx: &mut Cx, state: &AppState, apply: bool) {
    let d = draft();
    let mut newly_closed: Vec<Key> = Vec::new();
    if apply {
        let mut by_sketch: Vec<(String, Vec<SketchSpline>)> = Vec::new();
        for s in changed(state, &d) {
            if let Some(old) = look(state, &d, &key(&s)) {
                if old == s {
                    continue;
                }
                if !old.closed && s.closed {
                    newly_closed.push(key(&s));
                }
            }
            match by_sketch.iter_mut().find(|(i, _)| *i == s.instance) {
                Some((_, list)) => list.push(s),
                None => by_sketch.push((s.instance.clone(), vec![s])),
            }
        }
        if by_sketch.is_empty() {
            cx.action(PartAction::SketchPreview(None));
        } else {
            if by_sketch.len() == 1 && !d.hover_close {
                if let Some(e) = d.change.as_ref().filter(|e| e.started) {
                    if let Some((mid, _, _)) = middle(state, &d, e.points) {
                        let (ref inst, ref new_splines) = by_sketch[0];
                        let base_splines: Vec<SketchSpline> = new_splines
                            .iter()
                            .filter_map(|s| look(state, &d, &key(s)))
                            .collect();
                        if !base_splines.is_empty() {
                            let along = |a: Axis| {
                                let v = e.per_mm[a as usize];
                                if v.lengthsquared() < 1e-9 { 0.0 } else { dot(e.to - e.from, v) / v.lengthsquared() }
                            };
                            let (a, b) = (e.from - e.pivot, e.to - e.pivot);
                            let hand = { let (x, y) = (e.per_mm[0], e.per_mm[1]); (x.x * y.y - x.y * y.x).signum() };
                            let turn_deg = (angle_delta(a, b) * hand).to_degrees();
                            let ratio = if a.length() > 1.0 { b.length() / a.length() } else { 1.0 };
                            let direct_op = if e.points
                                && d.picked_points.len() == 1
                                && base_splines[0].shape.is_none()
                                && base_splines[0].points.len() >= 3
                                && matches!(e.kind, EditKind::Turn | EditKind::Scale | EditKind::Tangent { .. })
                            {
                                let idx = d.picked_points[0];
                                let [t_deg, soft] = vertex_handle_at(&new_splines[0].handles, new_splines[0].smooth, idx);
                                Some(crate::tools::post_op::SketchDirectOp::VertexTangent {
                                    point_index: idx,
                                    turn_deg: t_deg,
                                    softness: soft,
                                    focus_softness: matches!(e.kind, EditKind::Scale),
                                })
                            } else {
                                match e.kind {
                                    EditKind::Grab | EditKind::GrabPlane(_) => {
                                        let delta = d.grab_by.unwrap_or_else(|| match (e.kind, e.axis) {
                                            (EditKind::Grab, Some(Axis::X)) => [along(Axis::X), 0.0, 0.0],
                                            (EditKind::Grab, Some(Axis::Y)) => [0.0, along(Axis::Y), 0.0],
                                            (EditKind::Grab, Some(Axis::Z)) if !e.points => [0.0, 0.0, along(Axis::Z)],
                                            (EditKind::Grab, Some(Axis::Z)) => [0.0; 3],
                                            (EditKind::GrabPlane(Axis::X), _) if !e.points => [0.0, along(Axis::Y), along(Axis::Z)],
                                            (EditKind::GrabPlane(Axis::Y), _) if !e.points => [along(Axis::X), 0.0, along(Axis::Z)],
                                            _ => [e.to_plane[0] - e.from_plane[0], e.to_plane[1] - e.from_plane[1], 0.0],
                                        });
                                        let axis_focus = match (e.kind, e.axis) {
                                            (EditKind::Grab, Some(Axis::Y)) | (EditKind::GrabPlane(Axis::X), _) => 1,
                                            (EditKind::Grab, Some(Axis::Z)) if !e.points => 2,
                                            _ => 0,
                                        };
                                        Some(crate::tools::post_op::SketchDirectOp::Move {
                                            delta,
                                            axis_focus,
                                            allow_z: !e.points,
                                        })
                                    }
                                    EditKind::Turn => Some(crate::tools::post_op::SketchDirectOp::Rotate { deg: turn_deg }),
                                    EditKind::Tilt(axis) => Some(crate::tools::post_op::SketchDirectOp::Tilt {
                                        axis,
                                        deg: effective_tilt_deg(e),
                                        origin_3d: e.tilt.origin,
                                        axis_vec: e.tilt.frame[(axis as usize).min(1)],
                                    }),
                                    EditKind::Scale => {
                                        let factor = match e.axis {
                                            Some(Axis::X) => [ratio, 1.0],
                                            Some(Axis::Y) => [1.0, ratio],
                                            _ => [ratio, ratio],
                                        };
                                        let axis_focus = if e.axis == Some(Axis::Y) { 1 } else { 0 };
                                        Some(crate::tools::post_op::SketchDirectOp::Scale {
                                            factor,
                                            uniform: e.axis.is_none(),
                                            axis_focus,
                                        })
                                    }
                                    EditKind::Tangent { .. } => None,
                                }
                            };
                            if let Some(op) = direct_op {
                                let pl = base_splines[0].plane;
                                let z = new_splines[0].z;
                                let anchor_2d = if e.points && d.picked_points.len() == 1 {
                                    new_splines[0].points.get(d.picked_points[0]).copied().unwrap_or(mid)
                                } else {
                                    mid
                                };
                                let anchor_mm = if matches!(e.kind, EditKind::Tilt(_)) {
                                    e.tilt.origin
                                } else {
                                    match pl {
                                        Some(p) => p.to_plate(anchor_2d, z),
                                        None => [anchor_2d[0], anchor_2d[1], z],
                                    }
                                };
                                crate::tools::post_op::stage_gesture(crate::tools::post_op::GestureHint::SketchDirectEdit {
                                    instance: inst.clone(),
                                    base_splines,
                                    picked_points: if e.points { d.picked_points.clone() } else { Vec::new() },
                                    mid,
                                    op,
                                    anchor_mm,
                                    pane: state.view.active_plate(),
                                });
                            }
                        }
                    }
                }
            }
            for (instance, splines) in by_sketch {
                cx.action(PartAction::SketchSet { instance, splines });
            }
        }
    } else {
        cx.action(PartAction::SketchPreview(None));
    }
    edit(cx, |d| {
        d.change = None;
        d.center_press = None;
        d.snapped = None;
        d.grab_by = None;
        d.hover_close = false;
        if !newly_closed.is_empty() {
            for k in newly_closed {
                if !d.fills.contains(&k) {
                    d.fills.push(k);
                }
            }
            d.picked = None;
            d.picked_points.clear();
        }
    });
}

/// Take the selected splines out (Delete), with the solids made of them.
pub fn delete_selected(cx: &mut Cx, state: &AppState) -> bool {
    let sel = selected(state);
    if sel.is_empty() {
        return false;
    }
    let mut by_sketch: Vec<(String, Vec<String>)> = Vec::new();
    for s in sel {
        match by_sketch.iter_mut().find(|(i, _)| *i == s.instance) {
            Some((_, list)) => list.push(s.name.clone()),
            None => by_sketch.push((s.instance.clone(), vec![s.name.clone()])),
        }
    }
    for (instance, splines) in by_sketch {
        cx.action(PartAction::SketchDelete { instance, splines });
    }
    edit(cx, |d| { d.selected.clear(); d.fills.clear(); d.selected_end = None; d.picked = None; d.picked_points.clear(); });
    true
}

/// The view's input for splines. None for what it leaves to the view and the other tools.
pub fn handle(cx: &mut Cx, input: &ViewportInput, state: &AppState, pane: PaneId) -> Option<InputResponse> {
    if !editing(state) {
        return None;
    }
    let crosshair = InputResponse { cursor: Some(MouseCursor::Crosshair), ..InputResponse::consumed() };
    let d = draft();
    // Interactive Offset Curve mode: drag the perpendicular handle to adjust signed distance live,
    // Enter / MMB commits offset spline(s), Esc cancels.
    if let Some(op) = d.offset_op.clone() {
        match input.kind {
            ViewportInputKind::KeyDown { key: KeyCode::ReturnKey | KeyCode::NumpadEnter, repeat: false, .. }
            | ViewportInputKind::PointerDown { button: PointerButton::Middle, .. } => {
                commit_offset_op(cx, state);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, repeat: false, .. } => {
                cancel_offset_op(cx);
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
                if let Some(g) = offset_gizmo_screen(state, input.rect, pane, &d) {
                    if (g.knob - pos).length() <= TAPER_REACH + 4.0 {
                        edit(cx, |d| if let Some(o) = &mut d.offset_op { o.dragging = true; });
                        return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
                    }
                }
            }
            ViewportInputKind::PointerMove { pos, buttons, mods, .. } => {
                if op.dragging && buttons & 1 != 0 {
                    if let Some(p) = on_plane_frame(state, input.rect, pos, op.plane, op.z, pane) {
                        let raw = (p[0] - op.anchor_2d[0]) * op.normal_2d[0] + (p[1] - op.anchor_2d[1]) * op.normal_2d[1];
                        let step = if mods.shift { 1.0 } else if mods.alt { 0.1 } else { 0.5 };
                        let dist = ((raw / step).round() * step).clamp(-200.0, 200.0);
                        set_offset_distance(cx, dist);
                    }
                    return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
                }
                if let Some(g) = offset_gizmo_screen(state, input.rect, pane, &d) {
                    if (g.knob - pos).length() <= TAPER_REACH + 4.0 {
                        return Some(InputResponse { cursor: Some(MouseCursor::Move), ..Default::default() });
                    }
                }
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } if op.dragging => {
                edit(cx, |d| if let Some(o) = &mut d.offset_op { o.dragging = false; });
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            _ => {}
        }
    }
    // Interactive Bridge Splines mode: drag the midpoint smoothness gizmo (or either tangent arm)
    // to tune transition smoothness live, Enter / MMB commits, Esc cancels.
    if let Some(op) = d.bridge_op.clone() {
        match input.kind {
            ViewportInputKind::KeyDown { key: KeyCode::ReturnKey | KeyCode::NumpadEnter, repeat: false, .. }
            | ViewportInputKind::PointerDown { button: PointerButton::Middle, .. } => {
                commit_bridge_op(cx, state);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, repeat: false, .. } => {
                cancel_bridge_op(cx);
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
                if let Some(g) = bridge_gizmo_screen(state, input.rect, pane, &d) {
                    if let Some(h) = bridge_gizmo_hit(&g, pos) {
                        edit(cx, |d| if let Some(b) = &mut d.bridge_op { b.dragging_handle = Some(h); });
                        return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
                    }
                }
            }
            ViewportInputKind::PointerMove { pos, buttons, mods, .. } => {
                if let (Some(h), true) = (op.dragging_handle, buttons & 1 != 0) {
                    if let Some(g) = bridge_gizmo_screen(state, input.rect, pane, &d) {
                        let raw = match h {
                            0 => {
                                let proj = (pos.x - g.track_start.x) * g.dir_sc.x + (pos.y - g.track_start.y) * g.dir_sc.y;
                                let span = (g.track_end - g.track_start).length().max(1.0);
                                (proj / span) * 2.0
                            }
                            1 | 2 => {
                                if let Some(p) = on_plane_frame(state, input.rect, pos, op.plane, op.z, pane) {
                                    let chord = (g.preview.b[0] - g.preview.a[0]).hypot(g.preview.b[1] - g.preview.a[1]).max(1e-3);
                                    let ep = if h == 1 { g.preview.a } else { g.preview.b };
                                    let d_mm = (p[0] - ep[0]).hypot(p[1] - ep[1]);
                                    d_mm / (chord * 0.42)
                                } else {
                                    op.smoothness
                                }
                            }
                            _ => op.smoothness,
                        };
                        let step = if mods.shift { 0.25 } else { 0.05 };
                        let sm = ((raw / step).round() * step).clamp(0.0, 2.0);
                        set_bridge_smoothness(cx, sm);
                    }
                    return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
                }
                if let Some(g) = bridge_gizmo_screen(state, input.rect, pane, &d) {
                    if bridge_gizmo_hit(&g, pos).is_some() {
                        return Some(InputResponse { cursor: Some(MouseCursor::Move), ..Default::default() });
                    }
                }
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } if op.dragging_handle.is_some() => {
                edit(cx, |d| if let Some(b) = &mut d.bridge_op { b.dragging_handle = None; });
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            _ => {}
        }
    }
    // Interactive Face Inset mode (`I` on selected face): move mouse to dial inset distance,
    // LMB / Enter commits curve(s) onto the surface, RMB / Esc cancels.
    if let Some(mut op) = d.face_inset_op.clone() {
        match input.kind {
            ViewportInputKind::PointerMove { pos, mods, .. } => {
                if op.typed.is_empty() {
                    super::face_inset::update_from_pointer(state, input.rect, pane, pos, mods.shift, &mut op);
                    session::with(|s| {
                        s.sketch.face_inset_op = Some(op);
                    });
                    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                }
                return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary | PointerButton::Middle, .. } => {
                commit_face_inset_op(cx, state);
                session::with(|s| s.sketch.modal_click_swallow = true);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. } => {
                cancel_face_inset_op(cx);
                session::with(|s| s.sketch.modal_click_swallow = true);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, repeat: false, .. } => {
                cancel_face_inset_op(cx);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::KeyDown { key: KeyCode::ReturnKey | KeyCode::NumpadEnter, repeat: false, .. } => {
                commit_face_inset_op(cx, state);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            _ => {}
        }
    }
    if d.modal_click_swallow {
        match input.kind {
            ViewportInputKind::PointerUp { .. } | ViewportInputKind::HoverOut => {
                session::with(|s| s.sketch.modal_click_swallow = false);
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::PointerMove { buttons: 0, .. } => {
                session::with(|s| s.sketch.modal_click_swallow = false);
            }
            _ => {}
        }
    }
    // Interactive Edge Loop Cut mode (`Ctrl+R`): hover an extruded/lofted/wall solid's edges to
    // ghost evenly spaced cuts, scroll wheel adjusts cut count, MMB / LMB / Enter executes, Esc / RMB cancels.
    if let Some(op) = d.edge_loop_op.clone() {
        let hit_obj = input.hit.and_then(|h| state.plate.part_of(h.element)).map(|i| state.plate.parts[i].object.as_str());
        match input.kind {
            ViewportInputKind::PointerMove { pos, .. } => {
                let next_hover = super::edge_loop::hit_test(state, input.rect, pane, pos, hit_obj);
                let cursor = if next_hover.is_some() { MouseCursor::Hand } else { MouseCursor::Crosshair };
                session::with(|s| {
                    if let Some(el) = &mut s.sketch.edge_loop_op {
                        el.hover = next_hover;
                        el.pointer = Some(pos);
                    }
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse { cursor: Some(cursor), ..InputResponse::consumed() });
            }
            ViewportInputKind::Scroll { delta, pos, trackpad, momentum, .. } => {
                if op.hover.is_none() {
                    let next_hover = super::edge_loop::hit_test(state, input.rect, pane, pos, hit_obj);
                    session::with(|s| {
                        if let Some(el) = &mut s.sketch.edge_loop_op {
                            el.hover = next_hover;
                            el.pointer = Some(pos);
                        }
                    });
                }
                if !momentum {
                    let dy = if state.ui.invert_wheel { -delta.y } else { delta.y };
                    let step = if trackpad {
                        let mut acc = op.scroll_accum + dy;
                        let mut s_cnt = 0isize;
                        while acc <= -24.0 {
                            acc += 24.0;
                            s_cnt += 1;
                        }
                        while acc >= 24.0 {
                            acc -= 24.0;
                            s_cnt -= 1;
                        }
                        session::with(|s| {
                            if let Some(el) = &mut s.sketch.edge_loop_op {
                                el.scroll_accum = acc;
                            }
                        });
                        s_cnt
                    } else if dy < -1e-3 {
                        1
                    } else if dy > 1e-3 {
                        -1
                    } else {
                        0
                    };
                    if step != 0 {
                        step_edge_loop_cuts(cx, step);
                    }
                }
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::PointerDown { button: PointerButton::Middle | PointerButton::Primary, pos, .. } => {
                let target = super::edge_loop::hit_test(state, input.rect, pane, pos, hit_obj).or(op.hover);
                if let Some(t) = target {
                    session::with(|s| {
                        if let Some(el) = &mut s.sketch.edge_loop_op {
                            el.hover = Some(t);
                            el.pointer = Some(pos);
                        }
                    });
                    commit_edge_loop_op(cx, state);
                    return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
                }
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. }
            | ViewportInputKind::KeyDown { key: KeyCode::Escape, repeat: false, .. } => {
                cancel_edge_loop_op(cx);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::KeyDown { key: KeyCode::ReturnKey | KeyCode::NumpadEnter, repeat: false, .. } => {
                if op.hover.is_some() {
                    commit_edge_loop_op(cx, state);
                }
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::KeyDown { key: KeyCode::Equals | KeyCode::NumpadAdd | KeyCode::ArrowUp, .. } => {
                step_edge_loop_cuts(cx, 1);
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::KeyDown { key: KeyCode::Minus | KeyCode::NumpadSubtract | KeyCode::ArrowDown, .. } => {
                step_edge_loop_cuts(cx, -1);
                return Some(InputResponse::consumed());
            }
            _ => {}
        }
    }
    // Interactive projection target picking: hover any 3D object for live draped curve preview,
    // click to commit projection onto that object, Esc or right-click to cancel.
    if d.project_pick {
        match input.kind {
            ViewportInputKind::PointerMove { .. } => {
                let hovered = input.hit.and_then(|h| {
                    let i = state.plate.part_of(h.element)?;
                    let obj = state.plate.parts[i].object.clone();
                    let pt = [h.point.x as f64 * 1000.0, h.point.y as f64 * 1000.0, h.point.z as f64 * 1000.0];
                    let n = [h.normal.x as f64, h.normal.y as f64, h.normal.z as f64];
                    Some((obj, h.element, pt, n))
                });
                let cursor = if hovered.is_some() { MouseCursor::Hand } else { MouseCursor::Crosshair };
                session::with(|s| s.sketch.project_hover = hovered);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse { cursor: Some(cursor), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary, .. } => {
                let picked = input.hit.and_then(|h| {
                    let i = state.plate.part_of(h.element)?;
                    let obj = state.plate.parts[i].object.clone();
                    let pt = [h.point.x as f64 * 1000.0, h.point.y as f64 * 1000.0, h.point.z as f64 * 1000.0];
                    let n = [h.normal.x as f64, h.normal.y as f64, h.normal.z as f64];
                    Some((obj, h.element, pt, n))
                }).or_else(|| d.project_hover.clone());
                let Some((target_obj, target_el, hit_mm, hit_n)) = picked else {
                    cx.action(ShellAction::Notice {
                        view: NoticeView::Plate,
                        text: "Click a 3D object to project onto · Esc to cancel".into(),
                    });
                    return Some(crosshair);
                };
                let mut by_sketch: Vec<(String, Vec<SketchSpline>)> = Vec::new();
                for s in selected(state) {
                    if let Some((updated, _)) = resolve_projection_for_hit(state, s, &target_obj, target_el, hit_mm, hit_n) {
                        match by_sketch.iter_mut().find(|(inst, _)| *inst == updated.instance) {
                            Some((_, list)) => list.push(updated),
                            None => by_sketch.push((updated.instance.clone(), vec![updated])),
                        }
                    }
                }
                if by_sketch.is_empty() {
                    cx.action(ShellAction::NoticeError {
                        view: NoticeView::Plate,
                        text: "Could not project onto that surface — try hovering another spot".into(),
                    });
                    return Some(crosshair);
                }
                for (instance, splines) in by_sketch {
                    cx.action(PartAction::SketchSet { instance, splines });
                }
                cancel_project_pick(cx);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. }
            | ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                cancel_project_pick(cx);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::HoverOut => {
                session::with(|s| s.sketch.project_hover = None);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return None;
            }
            _ => return None,
        }
    }
    // Interactive slice target picking: hover any 3D object to highlight it, click to slice it
    // with the selected drawing object(s), Esc or right-click to cancel.
    if d.slice_pick {
        match input.kind {
            ViewportInputKind::PointerMove { .. } => {
                let hovered = input.hit.and_then(|h| {
                    let i = state.plate.part_of(h.element)?;
                    let part = &state.plate.parts[i];
                    if part.hidden || part.insert || part.is_board() {
                        return None;
                    }
                    let pt = [h.point.x as f64 * 1000.0, h.point.y as f64 * 1000.0, h.point.z as f64 * 1000.0];
                    Some((part.object.clone(), h.element, pt))
                });
                let cursor = if hovered.is_some() { MouseCursor::Hand } else { MouseCursor::Crosshair };
                session::with(|s| s.sketch.slice_hover = hovered);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse { cursor: Some(cursor), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary, .. } => {
                let picked = input.hit.and_then(|h| {
                    let i = state.plate.part_of(h.element)?;
                    let part = &state.plate.parts[i];
                    if part.hidden || part.insert || part.is_board() {
                        return None;
                    }
                    let pt = [h.point.x as f64 * 1000.0, h.point.y as f64 * 1000.0, h.point.z as f64 * 1000.0];
                    Some((part.object.clone(), h.element, pt))
                }).or_else(|| d.slice_hover.clone());
                let Some((target_obj, _, _)) = picked else {
                    cx.action(ShellAction::Notice {
                        view: NoticeView::Plate,
                        text: "Cut: click a 3D object to cut · Esc to cancel".into(),
                    });
                    return Some(crosshair);
                };
                let _ = execute_slice_pick_targets_in_pane(cx, state, pane, vec![target_obj]);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. }
            | ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                cancel_slice_pick(cx);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::HoverOut => {
                session::with(|s| s.sketch.slice_hover = None);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return None;
            }
            _ => return None,
        }
    }
    // Interactive sweep rail picking: hover any other open, closed, or projected curve/shape to
    // highlight it as the rail, click to sweep the selected profile along it, Esc/RMB to cancel.
    if let Some(profile_key) = d.sweep_pick.clone() {
        match input.kind {
            ViewportInputKind::PointerMove { pos, .. } => {
                let hovered = sweep_rail_at(state, input.rect, pane, pos, input.hit, &profile_key);
                let cursor = if hovered.is_some() { MouseCursor::Hand } else { MouseCursor::Crosshair };
                session::with(|s| s.sketch.sweep_hover = hovered);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse { cursor: Some(cursor), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
                let picked = sweep_rail_at(state, input.rect, pane, pos, input.hit, &profile_key)
                    .or_else(|| d.sweep_hover.clone());
                let Some(rail_key) = picked else {
                    cx.action(ShellAction::Notice {
                        view: NoticeView::Plate,
                        text: "Sweep: click a curve or shape to sweep along · Esc to cancel".into(),
                    });
                    return Some(crosshair);
                };
                if find(state, &profile_key).is_none() || find(state, &rail_key).is_none() {
                    cancel_sweep_pick(cx);
                    return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
                }
                emit_sweep_pair(cx, &profile_key, &rail_key);
                cancel_sweep_pick(cx);
                clear_selection(cx);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. }
            | ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                cancel_sweep_pick(cx);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::HoverOut => {
                session::with(|s| s.sketch.sweep_hover = None);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return None;
            }
            _ => return None,
        }
    }
    // Pending press on the gizmo center hub: drag past threshold (when Move is on) begins free
    // move; a short click opens the shared radial gizmo pie menu with the center AI button.
    if let Some(cp) = d.center_press.clone() {
        match input.kind {
            ViewportInputKind::PointerMove { pos, mods, buttons, .. } => {
                if buttons & 1 == 0 {
                    edit(cx, |d| { d.center_press = None; });
                    return None;
                }
                if cp.can_move_free && (pos - cp.start).length() >= SKETCH_CENTER_DRAG_THRESHOLD {
                    let promoted = Change {
                        kind: EditKind::Grab,
                        points: cp.points,
                        held: true,
                        axis: None,
                        started: true,
                        from: cp.start,
                        to: cp.start,
                        pivot: cp.pivot,
                        from_plane: cp.plane,
                        to_plane: cp.plane,
                        per_mm: cp.per,
                        base: cp.base,
                        shift: mods.shift,
                        tilt: TiltState::default(),
                    };
                    edit(cx, |d| {
                        d.center_press = None;
                        d.grab_by = None;
                        d.change = Some(promoted);
                    });
                    return handle(cx, input, state, pane);
                }
                return Some(InputResponse {
                    cursor: Some(if cp.can_move_free { MouseCursor::Move } else { MouseCursor::Hand }),
                    ..InputResponse::consumed()
                });
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, .. } => {
                edit(cx, |d| { d.center_press = None; });
                let limit = if cp.can_move_free { SKETCH_CENTER_DRAG_THRESHOLD } else { 14.0 };
                if (pos - cp.start).length() < limit {
                    cx.action(super::transform::GizmoPieRequest {
                        pane,
                        at: cp.pivot,
                        has_extrude: cp.has_extrude,
                    });
                }
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. }
            | ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                edit(cx, |d| { d.center_press = None; });
                return Some(InputResponse::consumed());
            }
            _ => return Some(InputResponse::consumed()),
        }
    }
    // a change under way follows the pointer
    if let Some(e) = d.change.clone() {
        match input.kind {
            ViewportInputKind::PointerMove { pos, mods, .. } => {
                let (mid_c, z, pl) = middle(state, &d, e.points).unwrap_or(([0.0; 2], 0.0, None));
                let (origin_3d, frame) = plane_origin_and_frame(pl, mid_c, z);
                let hit_plane = on_plane_frame(state, input.rect, pos, pl, z, pane);
                let mut plane = hit_plane.unwrap_or(e.to_plane);
                let mut grab_by: Option<[f64; 3]> = None;
                let mut snapped = None;
                let mut hover_close = false;
                if e.started && matches!(e.kind, EditKind::Grab | EditKind::GrabPlane(_)) {
                    let allow_snap = snap_enabled(&d, mods.shift);
                    let along = |a: Axis| {
                        let idx = a as usize;
                        grab_axis_delta_mm(state, input.rect, pane, origin_3d, frame[idx], e.from, pos, e.per_mm[idx])
                    };
                    let snap_z_delta = |dz_raw: f64, snapped_out: &mut Option<Snapped>| -> f64 {
                        if !allow_snap {
                            return dz_raw;
                        }
                        let base_z = e.base.first().map_or(z, |s| s.z);
                        let want_z = base_z + dz_raw;
                        let per_z = e.per_mm[2].length().max(1e-6);
                        let crossing_zero = base_z.abs() > 1e-4 && base_z * want_z <= 0.0;
                        let zero_reach = if crossing_zero { SNAP_AXIS_CROSS } else { SNAP_AXIS };
                        if want_z.abs() * per_z <= zero_reach {
                            *snapped_out = Some(Snapped {
                                at: mid_c,
                                z: 0.0,
                                plane: pl,
                                what: if pl.is_some() { "Plane" } else { "Bed (Z = 0)" },
                                kind: SnapKind::AxisZ,
                                guide: None,
                            });
                            return -base_z;
                        }
                        let mut best_z: Option<(f64, f64)> = None;
                        for s in &state.plate.sketches {
                            if d.selected.iter().any(|k| k.0 == s.instance && k.1 == s.name) || s.plane != pl {
                                continue;
                            }
                            let px = (s.z - want_z).abs() * per_z;
                            if px <= SNAP && best_z.is_none_or(|b| px < b.1) {
                                best_z = Some((s.z, px));
                            }
                        }
                        if let Some((tz, _)) = best_z {
                            *snapped_out = Some(Snapped {
                                at: mid_c,
                                z: tz,
                                plane: pl,
                                what: "Align Z",
                                kind: SnapKind::AxisZ,
                                guide: None,
                            });
                            tz - base_z
                        } else {
                            want_z.round() - base_z
                        }
                    };
                    let edge_on_free = !e.points
                        && e.kind == EditKind::Grab
                        && e.axis.is_none()
                        && {
                            let fwd = state.view.camera(pane).forward();
                            let view_dot_n = (fwd.x as f64 * frame[2][0] + fwd.y as f64 * frame[2][1] + fwd.z as f64 * frame[2][2]).abs();
                            view_dot_n < 0.25 || hit_plane.is_none()
                        };
                    if edge_on_free {
                        let mut dloc = grab_plane_delta_local(state, input.rect, pane, origin_3d, frame, None, e.from, pos)
                            .unwrap_or([along(Axis::X), along(Axis::Y), along(Axis::Z)]);
                        if allow_snap {
                            dloc[0] = (mid_c[0] + dloc[0]).round() - mid_c[0];
                            dloc[1] = (mid_c[1] + dloc[1]).round() - mid_c[1];
                            dloc[2] = snap_z_delta(dloc[2], &mut snapped);
                        }
                        plane = [e.from_plane[0] + dloc[0], e.from_plane[1] + dloc[1]];
                        grab_by = Some(dloc);
                    } else if let EditKind::GrabPlane(norm_ax @ (Axis::X | Axis::Y)) = e.kind {
                        if !e.points {
                            let mut dloc = grab_plane_delta_local(state, input.rect, pane, origin_3d, frame, Some(norm_ax), e.from, pos)
                                .unwrap_or_else(|| match norm_ax {
                                    Axis::X => [0.0, along(Axis::Y), along(Axis::Z)],
                                    Axis::Y => [along(Axis::X), 0.0, along(Axis::Z)],
                                    Axis::Z => unreachable!(),
                                });
                            if allow_snap {
                                if norm_ax != Axis::X {
                                    dloc[0] = (mid_c[0] + dloc[0]).round() - mid_c[0];
                                }
                                if norm_ax != Axis::Y {
                                    dloc[1] = (mid_c[1] + dloc[1]).round() - mid_c[1];
                                }
                                dloc[2] = snap_z_delta(dloc[2], &mut snapped);
                            }
                            plane = [e.from_plane[0] + dloc[0], e.from_plane[1] + dloc[1]];
                            grab_by = Some(dloc);
                        }
                    } else {
                    match e.axis {
                        Some(Axis::Z) if !e.points => {
                            let dz = snap_z_delta(along(Axis::Z), &mut snapped);
                            grab_by = Some([0.0, 0.0, dz]);
                        }
                        Some(Axis::Z) => {
                            grab_by = Some([0.0, 0.0, 0.0]);
                        }
                        axis @ (None | Some(Axis::X | Axis::Y)) => {
                            let raw_delta = match axis {
                                Some(Axis::X) => [along(Axis::X), 0.0],
                                Some(Axis::Y) => [0.0, along(Axis::Y)],
                                None => [plane[0] - e.from_plane[0], plane[1] - e.from_plane[1]],
                                Some(Axis::Z) => unreachable!(),
                            };
                            // Dragging an endpoint of an open 4+ point polyline/spline onto its
                            // opposite endpoint closes the loop (unless snapping is disabled / Shift held).
                            if axis.is_none() && allow_snap && e.points && d.picked_points.len() == 1 {
                                if let Some(s) = d.picked.as_ref().and_then(|k| look(state, &d, k)) {
                                    let drag_i = d.picked_points[0];
                                    if !s.closed && s.shape.is_none() && s.points.len() >= 4 && (drag_i == 0 || drag_i + 1 == s.points.len()) {
                                        let target_i = if drag_i == 0 { s.points.len() - 1 } else { 0 };
                                        let target_pt = s.points[target_i];
                                        if screen_on(state, input.rect, pane, s.plane, target_pt, s.z).is_some_and(|at| (at - pos).length() <= CLOSE_REACH) {
                                            let drag_pt = s.points[drag_i];
                                            let delta = [target_pt[0] - drag_pt[0], target_pt[1] - drag_pt[1]];
                                            plane = [e.from_plane[0] + delta[0], e.from_plane[1] + delta[1]];
                                            grab_by = Some([delta[0], delta[1], 0.0]);
                                            snapped = Some(Snapped {
                                                at: target_pt,
                                                z: s.z,
                                                plane: s.plane,
                                                what: "Close",
                                                kind: SnapKind::Endpoint,
                                                guide: None,
                                            });
                                            hover_close = true;
                                        }
                                    }
                                }
                            }
                            if !hover_close {
                                if !allow_snap {
                                    grab_by = Some([raw_delta[0], raw_delta[1], 0.0]);
                                } else if e.points {
                                    if let (Some(k), Some(s)) = (d.picked.as_ref(), d.picked.as_ref().and_then(|k| look(state, &d, k))) {
                                        if d.picked_points.len() == 1 {
                                            let idx = d.picked_points[0];
                                            if let Some(&v0) = s.points.get(idx) {
                                                let want = [v0[0] + raw_delta[0], v0[1] + raw_delta[1]];
                                                let mut refs = Vec::with_capacity(2);
                                                let n = s.points.len();
                                                if idx > 0 {
                                                    refs.push(s.points[idx - 1]);
                                                } else if s.closed && n >= 2 {
                                                    refs.push(s.points[n - 1]);
                                                }
                                                if idx + 1 < n {
                                                    refs.push(s.points[idx + 1]);
                                                } else if s.closed && n >= 2 {
                                                    refs.push(s.points[0]);
                                                }
                                                let ctx = SnapCtx {
                                                    skip_vertices: Some((k, &d.picked_points)),
                                                    ref_points: &refs,
                                                    approach_from: Some(v0),
                                                    constrain: axis,
                                                    shift_held: mods.shift,
                                                    ..Default::default()
                                                };
                                                let (got, what) = snap_point(state, input.rect, pane, s.plane, s.z, want, &ctx);
                                                let delta = [got[0] - v0[0], got[1] - v0[1]];
                                                plane = [e.from_plane[0] + delta[0], e.from_plane[1] + delta[1]];
                                                grab_by = Some([delta[0], delta[1], 0.0]);
                                                snapped = what;
                                            }
                                        } else if let Some((mid, _, pl)) = middle(state, &d, true) {
                                            let n = s.points.len();
                                            let anchors: Vec<([f64; 2], bool)> = d.picked_points.iter()
                                                .filter_map(|&i| s.points.get(i).map(|&pt| (pt, !s.closed && (i == 0 || i + 1 == n))))
                                                .collect();
                                            let ctx = SnapCtx {
                                                skip_vertices: Some((k, &d.picked_points)),
                                                constrain: axis,
                                                shift_held: mods.shift,
                                                ..Default::default()
                                            };
                                            let (delta, what) = snap_group_move(state, input.rect, pane, pl, z, mid, &anchors, raw_delta, &ctx);
                                            plane = [e.from_plane[0] + delta[0], e.from_plane[1] + delta[1]];
                                            grab_by = Some([delta[0], delta[1], 0.0]);
                                            snapped = what;
                                        }
                                    }
                                } else if let Some((mid, _, pl)) = middle(state, &d, false) {
                                    // Moving whole spline(s): snap endpoints & vertices onto other splines
                                    // (connecting them) or onto axes before crossing, else snap centre.
                                    let mut anchors: Vec<([f64; 2], bool)> = Vec::new();
                                    for k in &d.selected {
                                        if let Some(s) = look(state, &d, k) {
                                            if s.shape.is_none_or(|sh| sh.kind != ShapeKind::Circle) {
                                                let n = s.points.len();
                                                if n <= 32 {
                                                    for (i, &pt) in s.points.iter().enumerate() {
                                                        anchors.push((pt, !s.closed && n >= 2 && (i == 0 || i + 1 == n)));
                                                    }
                                                } else if !s.closed && n >= 2 {
                                                    anchors.push((s.points[0], true));
                                                    anchors.push((s.points[n - 1], true));
                                                }
                                            }
                                        }
                                    }
                                    let ctx = SnapCtx {
                                        skip_splines: &d.selected,
                                        constrain: axis,
                                        shift_held: mods.shift,
                                        ..Default::default()
                                    };
                                    let (delta, what) = snap_group_move(state, input.rect, pane, pl, z, mid, &anchors, raw_delta, &ctx);
                                    plane = [e.from_plane[0] + delta[0], e.from_plane[1] + delta[1]];
                                    grab_by = Some([delta[0], delta[1], 0.0]);
                                    snapped = what;
                                }
                            }
                        }
                    }
                    }
                }
                session::with(|s| {
                    s.sketch.snapped = snapped;
                    s.sketch.hover_close = hover_close;
                    s.sketch.grab_by = grab_by;
                });
                let start = (!e.started).then(|| {
                    let (c, z, pl) = middle(state, &d, e.points).unwrap_or(([0.0; 2], 0.0, None));
                    let (origin_3d, frame) = plane_origin_and_frame(pl, c, z);
                    (
                        screen_on(state, input.rect, pane, pl, c, z).unwrap_or(pos),
                        per_mm_on(state, input.rect, pane, pl, c, z).unwrap_or([DVec2::default(); 3]),
                        origin_3d,
                        frame,
                    )
                });
                let tilt_update = match e.kind {
                    EditKind::Tilt(a) => {
                        let (origin_3d, frame, prev_opt, prev_deg, prev_to, per_mm) = if let Some((_, per, o3, fr)) = start {
                            (o3, fr, None, 0.0, pos, per)
                        } else {
                            (e.tilt.origin, e.tilt.frame, e.tilt.prev, e.tilt.deg, e.to, e.per_mm)
                        };
                        let ang = sketch_tilt_angle(state, input.rect, pane, pos, origin_3d, frame, a);
                        let (next_prev, next_deg) = if let Some(ang) = ang {
                            let d_deg = prev_opt.map_or(0.0, |prev| super::transform::angle_delta_deg(prev, ang));
                            (Some(ang), prev_deg + d_deg)
                        } else {
                            // Edge-on view fallback: project screen delta onto the longer in-plane drag direction.
                            let alt = if a == 0 {
                                if per_mm[1].length() >= per_mm[2].length() { per_mm[1] } else { per_mm[2] }
                            } else if per_mm[0].length() >= per_mm[2].length() {
                                per_mm[0]
                            } else {
                                per_mm[2]
                            };
                            let dir = if alt.length() > 1e-6 { alt.normalize() } else { dvec2(1.0, 0.0) };
                            let d_deg = dot(pos - prev_to, dir) * 0.6;
                            (None, prev_deg + d_deg)
                        };
                        Some((origin_3d, frame, next_prev, next_deg))
                    }
                    _ => None,
                };
                edit(cx, |d| if let Some(e) = &mut d.change {
                    if let Some((pivot, per, origin_3d, frame)) = start {
                        (e.started, e.from, e.from_plane, e.pivot, e.per_mm) = (true, pos, plane, pivot, per);
                        e.tilt.origin = origin_3d;
                        e.tilt.frame = frame;
                    }
                    if let Some((origin_3d, frame, next_prev, next_deg)) = tilt_update {
                        e.tilt = TiltState { origin: origin_3d, frame, prev: next_prev, deg: next_deg };
                    }
                    (e.to, e.to_plane, e.shift) = (pos, plane, mods.shift);
                });
                preview(cx, state);
                let cursor = match e.kind {
                    EditKind::Tilt(_) => MouseCursor::Grabbing,
                    EditKind::Turn | EditKind::Tangent { .. } if e.points && d.picked_points.len() == 1 => MouseCursor::Grabbing,
                    EditKind::Scale if e.points && d.picked_points.len() == 1 => MouseCursor::EwResize,
                    _ => MouseCursor::Move,
                };
                return Some(InputResponse { cursor: Some(cursor), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } if e.held => {
                finish(cx, state, true);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary | PointerButton::Middle, .. } if !e.held => finish(cx, state, true),
            ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, .. } => finish(cx, state, true),
            ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. } | ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => finish(cx, state, false),
            _ => return None,
        }
        return Some(InputResponse::consumed());
    }
    // an extrusion's height arrow held: the height follows the pointer up and down, live;
    // letting go applies it
    if let Some(lift) = d.lift.clone() {
        match input.kind {
            // an open Lathe's wall-thickness handle: drag outward (+wall), inward (-wall), or all
            // the way to the Z axis (0.0 = closed solid)
            ViewportInputKind::PointerMove { pos, mods, .. } if lift.lathe_wall.is_some() => {
                let prev = lift.lathe_wall?;
                let knob = lathe_wall_knob(state, input.rect, pane, &d)?;
                let p = on_plane_frame(state, input.rect, pos, knob.plane, knob.z, pane)?;
                let d_mm = (p[0] - knob.anchor[0]) * knob.normal_2d[0] + (p[1] - knob.anchor[1]) * knob.normal_2d[1];
                let step = if mods.shift { 0.5 } else { 0.1 };
                let wall = if d_mm <= -(knob.max_inward + 1.5) {
                    0.0
                } else if d_mm >= 0.2 {
                    ((d_mm / step).round() * step).clamp(0.4, 50.0)
                } else if d_mm <= -0.2 {
                    -((-d_mm / step).round() * step).clamp(0.4, knob.max_inward)
                } else if prev < 0.0 {
                    -0.4
                } else {
                    0.4
                };
                if (wall - prev).abs() > 1e-6 {
                    edit(cx, |d| if let Some(l) = &mut d.lift { l.lathe_wall = Some(wall); });
                    let remake = Some((lift.solid.clone(), with_lathe_wall(&lift.make, wall)));
                    cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                }
                return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
            }
            // a flat sheet / wall's perpendicular thickness handle: dragging extrudes a flat
            // sheet into a printable solid, adjusts a solid wall's thickness outward or inward,
            // or collapses it back to a flat sheet when dragged onto the sheet face (0 mm).
            ViewportInputKind::PointerMove { pos, mods, .. } if lift.sheet_thickness.is_some() => {
                let (prev_t, prev_out, prev_sheet) = lift.sheet_thickness?;
                let knob = sheet_thickness_knob(state, input.rect, pane, &d)?;
                let per_n = per_axis_3d(state, input.rect, pane, knob.anchor_3d, knob.normal_3d)
                    .filter(|v| v.lengthsquared() > 1e-4);
                let d_mm = if let Some(pn) = per_n {
                    dot(pos - knob.rim, pn) / pn.lengthsquared()
                } else if let Some(p) = on_plane_frame(state, input.rect, pos, knob.plane, knob.z_mid, pane) {
                    (p[0] - knob.anchor[0]) * knob.normal_2d[0] + (p[1] - knob.anchor[1]) * knob.normal_2d[1]
                } else {
                    return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
                };
                let step = if mods.shift { 0.5 } else { 0.1 };
                let (thickness, outward, is_sheet) = if d_mm.abs() < 0.25 {
                    (prev_t, prev_out, true)
                } else {
                    let outward = d_mm >= 0.0;
                    let thickness = ((d_mm.abs() / step).round() * step).clamp(0.4, 100.0);
                    (thickness, outward, false)
                };
                if is_sheet != prev_sheet || (!is_sheet && ((thickness - prev_t).abs() > 1e-6 || outward != prev_out)) {
                    edit(cx, |d| if let Some(l) = &mut d.lift { l.sheet_thickness = Some((thickness, outward, is_sheet)); });
                    let remake = Some((lift.solid.clone(), with_wall_state(&lift.make, thickness, outward, is_sheet)));
                    cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                }
                return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
            }
            // a bevel knob: dragging inward along the side creates a fillet; dragging in the
            // opposite direction past the top/bottom rim creates a chamfer
            ViewportInputKind::PointerMove { pos, .. } if lift.bevel.is_some() => {
                let (is_top, prev_v, prev_ch) = lift.bevel?;
                let (s, _) = lift_target(state, &d)?;
                let knob = bevel_knobs(state, input.rect, pane, &d).into_iter().find(|k| k.is_top == is_top)?;
                let z = height_on_plane(state, input.rect, pane, pos, knob.plane, knob.xy)?;
                let (signed, max_depth) = if let SketchMake::Loft { ref of, .. } = lift.make {
                    let (lo, hi) = loft_ends(state, &lift.instance, of)?;
                    let h = (hi.z - lo.z).abs().max(0.2);
                    let signed = if is_top { hi.z - z } else { z - lo.z };
                    let max_d = bevel_most(if is_top { &hi } else { &lo }, h, is_top, [1.0, 1.0]);
                    (signed, max_d)
                } else {
                    let (z_lo, z_hi) = if lift.height < 0.0 { (s.z + lift.height, s.z) } else { (s.z, s.z + lift.height) };
                    let signed = if is_top { z_hi - z } else { z - z_lo };
                    let taper = taper_of(&lift.make).unwrap_or([1.0, 1.0]);
                    (signed, bevel_most(&s, lift.height, is_top, taper))
                };
                let (v, chamfer) = bevel_from_signed(signed, max_depth, prev_ch);
                if (v - prev_v).abs() > 1e-6 || (v > 0.0 && chamfer != prev_ch) {
                    edit(cx, |d| if let Some(l) = &mut d.lift { l.bevel = Some((is_top, v, chamfer)); });
                    let remake = Some((lift.solid.clone(), with_bevel_style(&lift.make, is_top, v, chamfer)));
                    cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                }
                return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
            }
            // the taper knob: the top's reach along its rotated axis, over the top's plane;
            // holding Shift unlocks non-uniform scaling (so a circle tapers into an ellipse)
            ViewportInputKind::PointerMove { pos, mods, .. } if lift.taper.is_some() => {
                let prev = lift.taper?;
                let knob = taper_knob(state, input.rect, pane, &d)?;
                let p = on_plane_frame(state, input.rect, pos, knob.plane, knob.top, pane)?;
                let (sn, cs) = knob.twist.to_radians().sin_cos();
                let proj = (p[0] - knob.center[0]) * cs + (p[1] - knob.center[1]) * sn;
                let tx = ((proj / knob.reach).clamp(0.05, 8.0) * 100.0).round() / 100.0;
                let (next_xy, next_locked_y) = if mods.shift {
                    ([tx, prev.locked_y], prev.locked_y)
                } else {
                    let ratio = if (prev.start[0] - prev.start[1]).abs() < 1e-4 {
                        1.0
                    } else {
                        prev.start[1] / prev.start[0].max(0.05)
                    };
                    let ty = ((tx * ratio).clamp(0.05, 8.0) * 100.0).round() / 100.0;
                    ([tx, ty], ty)
                };
                // (the app bends the part's mesh to it at once, no build: a taper is a loft, too
                // slow to rebuild at every move; letting go builds it once)
                if (next_xy[0] - prev.xy[0]).abs() > 1e-6
                    || (next_xy[1] - prev.xy[1]).abs() > 1e-6
                    || (next_locked_y - prev.locked_y).abs() > 1e-6
                {
                    let updated = TaperDrag { xy: next_xy, start: prev.start, locked_y: next_locked_y };
                    edit(cx, |d| if let Some(l) = &mut d.lift { l.taper = Some(updated); });
                    let remake = Some((lift.solid.clone(), with_taper(&lift.make, next_xy)));
                    cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                }
                return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
            }
            // the top rotation ring/knob: rotates the extruded end shape about its center
            ViewportInputKind::PointerMove { pos, mods, .. } if lift.twist.is_some() => {
                let (last_ang, prev_raw) = lift.twist?;
                let knob = twist_knob(state, input.rect, pane, &d)?;
                let p = on_plane_frame(state, input.rect, pos, knob.plane, knob.top, pane)?;
                let dx = p[0] - knob.center[0];
                let dy = p[1] - knob.center[1];
                if dx.hypot(dy) > 1e-3 {
                    let ang = dy.atan2(dx);
                    let mut delta = ang - last_ang;
                    if delta > std::f64::consts::PI { delta -= std::f64::consts::TAU; }
                    if delta < -std::f64::consts::PI { delta += std::f64::consts::TAU; }
                    let raw = (prev_raw + delta.to_degrees()).clamp(-720.0, 720.0);
                    let step = if mods.shift { 15.0 } else { 1.0 };
                    let snapped = (raw / step).round() * step;
                    let prev_snapped = (prev_raw / step).round() * step;
                    edit(cx, |d| if let Some(l) = &mut d.lift { l.twist = Some((ang, raw)); });
                    if (snapped - prev_snapped).abs() > 1e-6 || (raw - prev_raw).abs() > 1e-4 {
                        let remake = Some((lift.solid.clone(), with_twist(&lift.make, snapped)));
                        cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                    }
                }
                return Some(InputResponse { cursor: Some(MouseCursor::Grabbing), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerMove { pos, .. } => {
                let up = lift.per_up;
                let by = if up.lengthsquared() < 1e-9 { 0.0 } else { dot(pos - lift.from, up) / up.lengthsquared() };
                let height = height_of(&lift.make)?;
                let raw = (height + by).clamp(-400.0, 400.0);
                let mut h = (raw * 10.0).round() / 10.0;
                if !lift.fresh && h.abs() < 0.2 {
                    let sgn = if raw < 0.0 { -1.0 } else if raw > 0.0 { 1.0 } else if lift.height < 0.0 { -1.0 } else { 1.0 };
                    h = 0.2 * sgn;
                }
                if (h - lift.height).abs() > 1e-6 {
                    edit(cx, |d| if let Some(l) = &mut d.lift { l.height = h; });
                    // (a fill not yet extruded shows its solid's outline over the view: see the overlay)
                    if !lift.fresh {
                        let remake = Some((lift.solid.clone(), with_height(&lift.make, h)));
                        cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                    }
                }
                return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, mods, .. } => {
                if let Some(wall) = lift.lathe_wall {
                    if lathe_wall_of(&lift.make).is_some_and(|was| (wall - was).abs() > 1e-6) {
                        cx.action(PartAction::SketchRemake { instance: lift.instance.clone(), name: lift.solid.clone(), make: with_lathe_wall(&lift.make, wall) });
                    } else {
                        cx.action(PartAction::SketchPreview(None));
                    }
                } else if let Some((thickness, outward, is_sheet)) = lift.sheet_thickness {
                    let changed = match &lift.make {
                        SketchMake::Wall { thickness: was_t, outward: was_out, sheet: was_sheet, .. } => {
                            is_sheet != *was_sheet
                                || (!is_sheet && ((thickness - *was_t).abs() > 1e-6 || outward != *was_out))
                        }
                        SketchMake::Loft { wall: Some(w), .. } => {
                            is_sheet != w.sheet
                                || (!is_sheet && ((thickness - w.thickness).abs() > 1e-6 || outward != w.outward))
                        }
                        _ => false,
                    };
                    if changed {
                        cx.action(PartAction::SketchRemake {
                            instance: lift.instance.clone(),
                            name: lift.solid.clone(),
                            make: with_wall_state(&lift.make, thickness, outward, is_sheet),
                        });
                    } else {
                        cx.action(PartAction::SketchPreview(None));
                    }
                } else if let Some((is_top, v, chamfer)) = lift.bevel {
                    let (was_v, was_ch) = match &lift.make {
                        SketchMake::Extrude { top, bottom, top_chamfer, bottom_chamfer, .. }
                        | SketchMake::ExtrudeRegion { top, bottom, top_chamfer, bottom_chamfer, .. }
                        | SketchMake::Loft { top, bottom, top_chamfer, bottom_chamfer, .. } => {
                            if is_top { (*top, *top_chamfer) } else { (*bottom, *bottom_chamfer) }
                        }
                        _ => (v, chamfer),
                    };
                    if (v - was_v).abs() > 1e-6 || (v > 0.0 && chamfer != was_ch) {
                        cx.action(PartAction::SketchRemake { instance: lift.instance.clone(), name: lift.solid.clone(), make: with_bevel_style(&lift.make, is_top, v, chamfer) });
                    } else {
                        cx.action(PartAction::SketchPreview(None));
                    }
                } else if let Some(td) = lift.taper {
                    if taper_of(&lift.make).is_some_and(|was| (td.xy[0] - was[0]).abs() > 1e-6 || (td.xy[1] - was[1]).abs() > 1e-6) {
                        cx.action(PartAction::SketchRemake { instance: lift.instance.clone(), name: lift.solid.clone(), make: with_taper(&lift.make, td.xy) });
                    } else {
                        cx.action(PartAction::SketchPreview(None));
                    }
                } else if let Some((_, raw)) = lift.twist {
                    let step = if mods.shift { 15.0 } else { 1.0 };
                    let tw = (raw / step).round() * step;
                    if twist_of(&lift.make).is_some_and(|was| (tw - was).abs() > 1e-6) {
                        cx.action(PartAction::SketchRemake { instance: lift.instance.clone(), name: lift.solid.clone(), make: with_twist(&lift.make, tw) });
                    } else {
                        cx.action(PartAction::SketchPreview(None));
                    }
                } else if lift.fresh {
                    if lift.height.abs() >= 0.2 {
                        if let Some((target, dir, conformal)) = lift.project_extrude.clone() {
                            if let Some(of) = spline_of(&lift.make) {
                                cx.action(PartAction::SketchProjectExtrude {
                                    instance: lift.instance.clone(),
                                    spline: of.to_string(),
                                    target,
                                    dir,
                                    height: lift.height,
                                    conformal,
                                });
                            }
                        } else if let Some(target) = lift.surface_target.clone() {
                            let mut splines = Vec::with_capacity(1 + lift.extra_makes.len());
                            if let Some(of) = spline_of(&lift.make) {
                                splines.push((lift.instance.clone(), of.to_string()));
                            }
                            for (inst, m) in &lift.extra_makes {
                                if let Some(of) = spline_of(m) {
                                    splines.push((inst.clone(), of.to_string()));
                                }
                            }
                            if splines.len() == 1 {
                                let (instance, spline) = splines.into_iter().next().unwrap();
                                cx.action(PartAction::SketchSurfaceExtrude {
                                    instance,
                                    spline,
                                    target,
                                    height: lift.height,
                                });
                            } else if splines.len() > 1 {
                                cx.action(PartAction::SketchSurfaceExtrudeMany {
                                    splines,
                                    target,
                                    height: lift.height,
                                });
                            }
                        } else if lift.extra_makes.is_empty() {
                            cx.action(PartAction::SketchMake { instance: lift.instance.clone(), make: with_height(&lift.make, lift.height) });
                        } else {
                            // If all batch-extruded splines are closed horizontal shapes on the
                            // same Z plane and contain nested holes (e.g. a standalone annular
                            // inset ring), compose them into `ExtrudeRegion` solid(s) with holes
                            // instead of overlapping solid discs.
                            let all_closed_horiz: Option<Vec<SketchSpline>> = std::iter::once((&lift.instance, &lift.make))
                                .chain(lift.extra_makes.iter().map(|(i, m)| (i, m)))
                                .map(|(inst, m)| {
                                    let of = spline_of(m)?;
                                    let sp = find_live(state, &d, &(inst.clone(), of.to_string()))?.into_owned();
                                    (sp.closed && sp.points.len() >= 3 && sp.plane.is_none()).then_some(sp)
                                })
                                .collect();
                            let nested_regions = all_closed_horiz.and_then(|sps| {
                                if sps.len() < 2 {
                                    return None;
                                }
                                let z0 = sps[0].z;
                                if !sps.iter().all(|s| (s.z - z0).abs() <= 1e-3) {
                                    return None;
                                }
                                let rings: Vec<Vec<[f64; 2]>> = sps
                                    .iter()
                                    .map(|s| {
                                        let mut pts = curve_with_handles(&s.points, &s.handles, s.smooth, true, 12);
                                        if pts.len() > 1 && (pts[0][0] - pts.last().unwrap()[0]).hypot(pts[0][1] - pts.last().unwrap()[1]) < 1e-6 {
                                            pts.pop();
                                        }
                                        pts
                                    })
                                    .collect();
                                let area = |poly: &[[f64; 2]]| -> f64 {
                                    let n = poly.len();
                                    let mut a = 0.0;
                                    for i in 0..n {
                                        let j = (i + 1) % n;
                                        a += poly[i][0] * poly[j][1] - poly[j][0] * poly[i][1];
                                    }
                                    (0.5 * a).abs()
                                };
                                let pt_in = |p: [f64; 2], poly: &[[f64; 2]]| -> bool {
                                    let n = poly.len();
                                    if n < 3 { return false; }
                                    let mut inside = false;
                                    let mut j = n - 1;
                                    for i in 0..n {
                                        let (xi, yi) = (poly[i][0], poly[i][1]);
                                        let (xj, yj) = (poly[j][0], poly[j][1]);
                                        if ((yi > p[1]) != (yj > p[1]))
                                            && (p[0] < (xj - xi) * (p[1] - yi) / (yj - yi) + xi)
                                        {
                                            inside = !inside;
                                        }
                                        j = i;
                                    }
                                    inside
                                };
                                let areas: Vec<f64> = rings.iter().map(|r| area(r)).collect();
                                let mut parent = vec![None; sps.len()];
                                let mut depth = vec![0usize; sps.len()];
                                let mut any_nested = false;
                                for i in 0..sps.len() {
                                    if rings[i].is_empty() || areas[i] <= 1e-6 { continue; }
                                    let sample = rings[i][0];
                                    let mut best: Option<(usize, f64)> = None;
                                    let mut cnt = 0usize;
                                    for j in 0..sps.len() {
                                        if i == j || areas[j] <= areas[i] * 1.001 { continue; }
                                        if pt_in(sample, &rings[j]) {
                                            cnt += 1;
                                            if best.is_none_or(|(_, ba)| areas[j] < ba) {
                                                best = Some((j, areas[j]));
                                            }
                                        }
                                    }
                                    if cnt > 0 { any_nested = true; }
                                    depth[i] = cnt;
                                    parent[i] = best.map(|(j, _)| j);
                                }
                                if !any_nested {
                                    return None;
                                }
                                let mut holes_of: Vec<Vec<usize>> = vec![Vec::new(); sps.len()];
                                for i in 0..sps.len() {
                                    if depth[i] % 2 == 1 {
                                        if let Some(p) = parent[i] {
                                            holes_of[p].push(i);
                                        }
                                    }
                                }
                                let mut makes = Vec::new();
                                for i in 0..sps.len() {
                                    if depth[i] % 2 == 0 {
                                        makes.push(SketchMake::ExtrudeRegion {
                                            z: z0,
                                            outer: rings[i].clone(),
                                            holes: holes_of[i].iter().map(|&h| rings[h].clone()).collect(),
                                            height: lift.height,
                                            top: 0.0,
                                            bottom: 0.0,
                                            top_chamfer: false,
                                            bottom_chamfer: false,
                                            taper: [1.0, 1.0],
                                            twist: 0.0,
                                        });
                                    }
                                }
                                (!makes.is_empty()).then_some((sps[0].instance.clone(), makes))
                            });
                            if let Some((instance, makes)) = nested_regions {
                                if makes.len() == 1 {
                                    cx.action(PartAction::SketchMake { instance, make: makes.into_iter().next().unwrap() });
                                } else {
                                    cx.action(PartAction::SketchMakeMany { instance, makes });
                                }
                            } else {
                                let mut batches: Vec<(String, Vec<SketchMake>)> = Vec::new();
                                let mut push_make = |inst: &str, m: SketchMake| {
                                    if let Some((_, list)) = batches.iter_mut().find(|(i, _)| i == inst) {
                                        list.push(m);
                                    } else {
                                        batches.push((inst.to_string(), vec![m]));
                                    }
                                };
                                push_make(&lift.instance, with_height(&lift.make, lift.height));
                                for (inst, m) in &lift.extra_makes {
                                    push_make(inst, with_height(m, lift.height));
                                }
                                if batches.len() == 1 {
                                    let (instance, makes) = batches.into_iter().next().unwrap();
                                    cx.action(PartAction::SketchMakeMany { instance, makes });
                                } else {
                                    cx.action(PartAction::SketchMakeBatch { batches });
                                }
                            }
                        }
                        clear_selection(cx);
                    }
                } else if height_of(&lift.make).is_some_and(|h| (lift.height - h).abs() > 1e-6) {
                    let h_commit = if lift.height.abs() < 0.2 { 0.2 * lift.height.signum() } else { lift.height };
                    cx.action(PartAction::SketchRemake { instance: lift.instance.clone(), name: lift.solid.clone(), make: with_height(&lift.make, h_commit) });
                } else {
                    cx.action(PartAction::SketchPreview(None));
                }
                edit(cx, |d| d.lift = None);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }
                if !mods.control && !mods.logo && !mods.alt && matches!(lift.make, SketchMake::Wall { .. }) && !lift.fresh =>
            {
                let focus = if lift.sheet_thickness.is_some() { 1 } else { 0 };
                if open_wall_dim_entry(cx, state, focus) {
                    return Some(InputResponse::consumed());
                }
                return None;
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                edit(cx, |d| d.lift = None);
                cx.action(PartAction::SketchPreview(None));
                return Some(InputResponse::consumed());
            }
            _ => return None,
        }
    }
    // a shape's handle held follows the pointer on its plane (or normal axis for 3D spiral height); letting go applies it
    if let Some(ag) = d.grip.clone() {
        let (z, pl) = find(state, &ag.key).map_or((0.0, None), |s| (s.z, s.plane));
        let grip_z = if ag.grip == Grip::Inner && ag.base.kind == ShapeKind::Spiral {
            z + ag.base.spiral_height()
        } else {
            z
        };
        let drag_cursor = if ag.grip == Grip::Height { MouseCursor::NsResize } else { MouseCursor::Move };
        match input.kind {
            ViewportInputKind::PointerMove { pos, mods, .. } => {
                if ag.grip == Grip::Height {
                    let raw = pull_axis_height_mm(
                        state,
                        input.rect,
                        pane,
                        pl,
                        ag.axis_origin_3d,
                        ag.start_screen,
                        ag.px_per_mm,
                        pos,
                    ) - ag.start_h_offset;
                    let h = if raw.abs() < 1.0 && !mods.shift {
                        0.0
                    } else if mods.shift {
                        ((raw / 5.0).round() * 5.0).clamp(-500.0, 500.0)
                    } else {
                        ((raw * 10.0).round() / 10.0).clamp(-500.0, 500.0)
                    };
                    edit(cx, |d| {
                        if let Some(g) = &mut d.grip { g.height = h; }
                        d.snapped = None;
                    });
                    preview(cx, state);
                } else if let Some(raw_at) = on_plane_frame(state, input.rect, pos, pl, grip_z, pane) {
                    let skip = [ag.key.clone()];
                    let (at, sn) = if matches!(ag.grip, Grip::Rounding) {
                        (raw_at, None)
                    } else {
                        let ctx = SnapCtx {
                            skip_splines: &skip,
                            approach_from: Some(ag.base.center),
                            shift_held: mods.shift,
                            ..Default::default()
                        };
                        snap_point(state, input.rect, pane, pl, grip_z, raw_at, &ctx)
                    };
                    edit(cx, |d| {
                        if let Some(g) = &mut d.grip {
                            g.to = at;
                            g.shift = mods.shift;
                        }
                        d.snapped = sn;
                    });
                    preview(cx, state);
                }
                return Some(InputResponse { cursor: Some(drag_cursor), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, mods, .. } => {
                // (against the shape as it was: a live preview has the plate's moved already)
                if let Some(s) = find(state, &ag.key) {
                    let moved = if ag.grip == Grip::Height {
                        let h = d.grip.as_ref().map_or(ag.base.height, |g| g.height);
                        gripped_height(&ag.base, h)
                    } else {
                        let to = d.grip.as_ref().map_or(ag.base.center, |g| g.to);
                        let shift = mods.shift || d.grip.as_ref().is_some_and(|g| g.shift);
                        gripped_ex(&ag.base, ag.grip, to, shift)
                    };
                    if moved != ag.base {
                        let grip_kind = match ag.grip {
                            Grip::Corner(_) => crate::tools::post_op::SketchGripKind::Corner,
                            Grip::Rounding => crate::tools::post_op::SketchGripKind::Rounding,
                            Grip::Radius => crate::tools::post_op::SketchGripKind::Radius,
                            Grip::RadiusX => crate::tools::post_op::SketchGripKind::RadiusX,
                            Grip::Inner => crate::tools::post_op::SketchGripKind::Inner,
                            Grip::ArcStart => crate::tools::post_op::SketchGripKind::ArcStart,
                            Grip::ArcEnd => crate::tools::post_op::SketchGripKind::ArcEnd,
                            Grip::Height => crate::tools::post_op::SketchGripKind::Height,
                        };
                        let anchor_mm = match s.plane {
                            Some(pl) => pl.to_plate(moved.center, s.z),
                            None => [moved.center[0], moved.center[1], s.z],
                        };
                        crate::tools::post_op::stage_gesture(crate::tools::post_op::GestureHint::SketchGrip {
                            instance: ag.key.0.clone(),
                            base: shaped(s, ag.base),
                            shape: moved,
                            grip: grip_kind,
                            anchor_mm,
                            pane,
                        });
                        cx.action(PartAction::SketchSet { instance: ag.key.0.clone(), splines: vec![shaped(s, moved)] });
                    } else {
                        cx.action(PartAction::SketchPreview(None));
                    }
                } else {
                    cx.action(PartAction::SketchPreview(None));
                }
                edit(cx, |d| { d.grip = None; d.snapped = None; });
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                edit(cx, |d| { d.grip = None; d.snapped = None; });
                cx.action(PartAction::SketchPreview(None));
                return Some(InputResponse::consumed());
            }
            _ => return None,
        }
    }
    // Active inline 3D text editing: click/drag inside text moves caret/selection; click outside commits.
    if let Some(te) = &d.text_edit {
        if te.pane == pane {
            match input.kind {
                ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, tap_count } => {
                    return super::text_editor::handle_pointer_down(cx, state, input.rect, pane, pos, mods, tap_count);
                }
                ViewportInputKind::PointerMove { pos, .. } => {
                    if let Some(resp) = super::text_editor::handle_pointer_move(cx, state, input.rect, pane, pos) {
                        return Some(resp);
                    }
                }
                ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => {
                    if let Some(resp) = super::text_editor::handle_pointer_up() {
                        return Some(resp);
                    }
                }
                _ => {}
            }
        }
    }
    // Inline Tab textual dimension input during sketch creation (shapes, text, spline segments)
    // or while a Sheet/Wall dim entry is already open (opening a fresh Wall dim falls back via
    // PostOpAction::RequestOpen so fresher post-op adjustments like Rotate/Move take priority).
    if active(state) || wall_dim_active() {
        if let ViewportInputKind::KeyDown { key, mods, repeat } = input.kind {
            if handle_key_event(cx, state, pane, key, mods, repeat, true) {
                return Some(InputResponse::consumed());
            }
        }
    }
    if let Some(entry) = d.dim_entry.as_ref() {
        let is_wall_dim = matches!(entry.mode, SketchDimMode::WallParams { .. });
        if active(state) || is_wall_dim {
            match input.kind {
                ViewportInputKind::PointerMove { .. } => {
                    return Some(InputResponse {
                        cursor: Some(if is_wall_dim { MouseCursor::Default } else { MouseCursor::Crosshair }),
                        ..Default::default()
                    });
                }
                ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => {
                    // Releasing LMB after pressing Tab mid-drag keeps textual input open.
                    session::with(|s| { s.sketch.anchor = None; });
                    return Some(if is_wall_dim { InputResponse::consumed() } else { crosshair });
                }
                ViewportInputKind::PointerDown { button: PointerButton::Primary, mods, .. }
                    if !mods.control && !mods.logo && !mods.shift =>
                {
                    commit_dim_input(cx, state);
                    return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
                }
                ViewportInputKind::HoverOut => {
                    return Some(InputResponse::default());
                }
                _ => {}
            }
        }
    }
    // Stage 2 of sequential Spiral creation: pull 3D height up/down along the sketch plane normal,
    // click or press Enter to commit, Backspace to step back to base radius, Tab to type exact values.
    if let (true, Some(st)) = (active(state), d.spiral_stage2.clone()) {
        match input.kind {
            ViewportInputKind::PointerMove { pos, mods, .. } => {
                let moved = st.moved || (pos - st.start_screen).length() > 2.5;
                let h = if moved {
                    let raw = pull_axis_height_mm(
                        state,
                        input.rect,
                        pane,
                        st.plane,
                        st.anchor_3d,
                        st.start_screen,
                        st.px_per_mm,
                        pos,
                    );
                    if raw.abs() < 1.0 {
                        0.0
                    } else {
                        ((raw * 10.0).round() / 10.0).clamp(-500.0, 500.0)
                    }
                } else {
                    d.spiral_height
                };
                session::with(|s| {
                    s.sketch.shift_held = mods.shift;
                    if let Some(stage) = s.sketch.spiral_stage2.as_mut() {
                        stage.moved = moved;
                        stage.height = h;
                    }
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerDown { button: PointerButton::Primary, mods, .. }
                if !mods.control && !mods.logo && !mods.alt =>
            {
                let mut sh = st.base;
                sh.height = if st.moved { st.height } else { d.spiral_height };
                if mods.shift && sh.height.abs() > 1e-3 {
                    sh.size[1] = sh.size[0];
                }
                return Some(commit_shape(cx, state, sh, st.plane, st.z));
            }
            ViewportInputKind::KeyDown { key: KeyCode::ReturnKey | KeyCode::NumpadEnter, .. } => {
                let mut sh = st.base;
                sh.height = if st.moved { st.height } else { d.spiral_height };
                if d.shift_held && sh.height.abs() > 1e-3 {
                    sh.size[1] = sh.size[0];
                }
                return Some(commit_shape(cx, state, sh, st.plane, st.z));
            }
            ViewportInputKind::KeyDown { key: KeyCode::Backspace, .. } => {
                session::with(|s| { undo_shape_point(&mut s.sketch); });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(crosshair);
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                session::with(|s| clear_shape_progress(&mut s.sketch));
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(crosshair);
            }
            _ => return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() }),
        }
    }
    // text being placed (click for default size, or drag to size interactively)
    if let (true, true, Some(a)) = (active(state), d.text_mode, d.anchor) {
        let cur_pl = d.draw_plane;
        let cur_z = d.draw_z.unwrap_or(d.z);
        match input.kind {
            ViewportInputKind::PointerMove { pos, mods, .. } => {
                let refs = [a];
                let ctx = SnapCtx { ref_points: &refs, approach_from: Some(a), shift_held: mods.shift, skip_origin_axes: d.draw_on_surface && cur_pl.is_some(), focus_element: d.hover_surface.map(|(_, el)| el), ..Default::default() };
                let got = on_plane_frame(state, input.rect, pos, cur_pl, cur_z, pane).map(|at| snap_point(state, input.rect, pane, cur_pl, cur_z, at, &ctx));
                session::with(|s| { s.sketch.hover = got.as_ref().map(|g| g.0); s.sketch.snapped = got.and_then(|g| g.1); });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(crosshair);
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods } => {
                let refs = [a];
                let ctx = SnapCtx { ref_points: &refs, approach_from: Some(a), shift_held: mods.shift, skip_origin_axes: d.draw_on_surface && cur_pl.is_some(), focus_element: d.hover_surface.map(|(_, el)| el), ..Default::default() };
                let b = on_plane_frame(state, input.rect, pos, cur_pl, cur_z, pane)
                    .map(|b| snap_point(state, input.rect, pane, cur_pl, cur_z, b, &ctx).0)
                    .or(d.hover)
                    .unwrap_or(a);
                let txt = drawn_text(&d, a, b);
                let points = txt.bounding_box_points();
                let instance = target(state);
                let name = next_spline_name(state, &instance);
                let k = (instance.clone(), name.clone());
                let base = SketchSpline {
                    instance: instance.clone(),
                    name,
                    points: points.clone(),
                    z: cur_z,
                    smooth: false,
                    closed: true,
                    handles: Vec::new(),
                    shape: None,
                    text: Some(txt.clone()),
                    plane: cur_pl,
                    project: None,
                };
                let text_len = txt.text.len();
                session::with(|s| {
                    if let Some(host) = s.sketch.draw_surface_target.take() {
                        s.sketch.surface_hosts.insert(k.clone(), host);
                    }
                    s.sketch.anchor = None;
                    s.sketch.draw_plane = None;
                    s.sketch.draw_z = None;
                    s.sketch.draw_on_surface = false;
                    s.sketch.draw_label = "Floor";
                    s.sketch.secondary_down = None;
                    s.sketch.hover_surface = None;
                    s.sketch.text_size = txt.size;
                    s.sketch.sketch = Some(instance.clone());
                    s.sketch.selected = vec![k.clone()];
                    s.sketch.fills = vec![k.clone()];
                    s.sketch.selected_regions.clear();
                    s.sketch.selected_segments.clear();
                    s.sketch.selected_end = None;
                    s.sketch.picked = None;
                    s.sketch.picked_points.clear();
                    s.sketch.hover = None;
                    s.sketch.snapped = None;
                    s.sketch.text_edit = Some(ActiveTextEdit {
                        key: k,
                        base,
                        current: txt.clone(),
                        pane,
                        cursor: text_len,
                        anchor: 0,
                        desired_x: None,
                        dragging: false,
                        is_new: true,
                        from_3d: false,
                        blink_epoch: Cx::time_now(),
                        undo_stack: Vec::new(),
                    });
                });
                cx.action(PartAction::SketchAdd {
                    instance,
                    section: SketchSection {
                        z: cur_z,
                        points,
                        smooth: false,
                        closed: true,
                        handles: Vec::new(),
                        shape: None,
                        text: Some(txt),
                        plane: cur_pl,
                    },
                });
                cx.action(ShellAction::SetTool(Tool::Select));
                cx.set_key_focus(Area::Empty);
                super::sync_creation_ime(cx);
                cx.set_cursor(MouseCursor::Text);
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport), ids!(part_gizmo), ids!(ai_prompt)]);
                return Some(InputResponse { cursor: Some(MouseCursor::Text), ..InputResponse::consumed() });
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                session::with(|s| {
                    s.sketch.anchor = None;
                    s.sketch.draw_plane = None;
                    s.sketch.draw_z = None;
                    s.sketch.draw_on_surface = false;
                    s.sketch.draw_label = "Floor";
                    s.sketch.secondary_down = None;
                    s.sketch.hover_surface = None;
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse::consumed());
            }
            _ => return Some(crosshair),
        }
    }
    // a shape being drawn with the primary mouse button held down (drag-release OR 1st click of multi-step)
    if let (true, Some(kind), Some(a)) = (active(state), d.shape, d.anchor) {
        let cur_pl = d.draw_plane;
        let cur_z = d.draw_z.unwrap_or(d.z);
        let wf = shape_workflow(kind, &d);
        match input.kind {
            ViewportInputKind::PointerMove { pos, mods, .. } => {
                let refs = [a];
                let ctx = SnapCtx { ref_points: &refs, approach_from: Some(a), shift_held: false, skip_origin_axes: d.draw_on_surface && cur_pl.is_some(), focus_element: d.hover_surface.map(|(_, el)| el), ..Default::default() };
                let got = on_plane_frame(state, input.rect, pos, cur_pl, cur_z, pane).map(|at| snap_point(state, input.rect, pane, cur_pl, cur_z, at, &ctx));
                session::with(|s| { s.sketch.shift_held = mods.shift; s.sketch.alt_held = mods.alt; s.sketch.hover = got.as_ref().map(|g| g.0); s.sketch.snapped = got.and_then(|g| g.1); });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(crosshair);
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods } => {
                let refs = [a];
                let ctx = SnapCtx { ref_points: &refs, approach_from: Some(a), shift_held: false, skip_origin_axes: d.draw_on_surface && cur_pl.is_some(), focus_element: d.hover_surface.map(|(_, el)| el), ..Default::default() };
                let b = on_plane_frame(state, input.rect, pos, cur_pl, cur_z, pane).map(|b| snap_point(state, input.rect, pane, cur_pl, cur_z, b, &ctx).0).or(d.hover).unwrap_or(a);
                let drag_dist = (b[0] - a[0]).hypot(b[1] - a[1]);
                let mut d_eff = d.clone();
                d_eff.shift_held = mods.shift;
                d_eff.alt_held = mods.alt;
                match wf {
                    ShapeWorkflow::TwoPoint => {
                        if let Some(shape) = preview_shape(&d_eff, Some(b)) {
                            if shape.kind == ShapeKind::Spiral {
                                return Some(enter_spiral_stage2(cx, state, input.rect, pane, shape, cur_pl, cur_z, b, pos));
                            }
                            return Some(commit_shape(cx, state, shape, cur_pl, cur_z));
                        }
                        // Plain click without dragging: store P0 so a 2nd click completes the shape!
                        session::with(|s| {
                            s.sketch.anchor = None;
                            s.sketch.shape_points = vec![a];
                            s.sketch.hover = Some(b);
                        });
                    }
                    ShapeWorkflow::ThreePoint => {
                        session::with(|s| {
                            s.sketch.anchor = None;
                            if drag_dist >= 2.0 {
                                s.sketch.shape_points = vec![a, b];
                            } else {
                                s.sketch.shape_points = vec![a];
                            }
                            s.sketch.arc_sweep_hint = None;
                            s.sketch.hover = Some(b);
                        });
                    }
                    ShapeWorkflow::TangentArc => {
                        if drag_dist >= 1.5 {
                            if let Some(shape) = preview_shape(&d, Some(b)) {
                                return Some(commit_shape(cx, state, shape, cur_pl, cur_z));
                            }
                        }
                        // Plain click on tangent entity: keep tangent_refs[0] and await 2nd click for arc end.
                        session::with(|s| {
                            s.sketch.anchor = None;
                            s.sketch.hover = Some(b);
                        });
                    }
                    ShapeWorkflow::TangentCircle => {
                        session::with(|s| {
                            s.sketch.anchor = None;
                            s.sketch.hover = Some(b);
                        });
                    }
                }
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
                return Some(crosshair);
            }
            ViewportInputKind::KeyDown { key: KeyCode::Backspace, .. } => {
                session::with(|s| { undo_shape_point(&mut s.sketch); });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                session::with(|s| clear_shape_progress(&mut s.sketch));
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse::consumed());
            }
            _ => return Some(crosshair),
        }
    }
    let drawing_spline = active(state) && !d.points.is_empty();
    let shape_busy = active(state) && shape_in_progress(&d);
    let drawing = drawing_spline || shape_busy;
    // Clicking the start point of a 3+ point polyline or spline being drawn ALWAYS closes it
    // (even on a fast click whose tap_count >= 2 would otherwise fall through to double-click open).
    if drawing_spline && d.shape.is_none() && d.points.len() >= 3 {
        if let ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, .. } = input.kind {
            if !mods.shift && close_hover_at(state, input.rect, pane, pos, &d).is_some() {
                let _done = end(cx, state, true);
                return Some(crosshair);
            }
        }
    }
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, tap_count } if !drawing_spline || tap_count < 2 => {
            // an open Lathe's wall-thickness handle beside the spline: held
            if let (false, Some(knob)) = (drawing, lathe_wall_knob(state, input.rect, pane, &d)) {
                if (knob.at - pos).length() <= TAPER_REACH {
                    let (s, solid, make) = lathe_target(state, &d)?;
                    let lift = Lift { instance: s.instance.clone(), solid, make, from: pos, per_up: DVec2::default(), height: 0.0, taper: None, twist: None, fresh: false, bevel: None, lathe_wall: Some(knob.wall), sheet_thickness: None, extra_makes: Vec::new(), project_extrude: None, surface_target: None };
                    edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                    return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
                }
            }
            // a flat sheet or wall's perpendicular thickness extrude handle: held (or double-clicked
            // for exact signed thickness entry)
            if let (false, Some(knob)) = (drawing, sheet_thickness_knob(state, input.rect, pane, &d)) {
                if (knob.at - pos).length() <= TAPER_REACH {
                    if tap_count >= 2 && open_wall_dim_entry(cx, state, 1) {
                        return Some(InputResponse::consumed());
                    }
                    let (s, solid, make) = sheet_target(state, &d)?;
                    let (base_t, base_out, base_sheet) = match make {
                        SketchMake::Wall { thickness, outward, sheet, .. } => (thickness, outward, sheet),
                        SketchMake::Loft { wall: Some(w), .. } => (w.thickness, w.outward, w.sheet),
                        _ => (knob.thickness.max(0.4), knob.outward, knob.is_sheet),
                    };
                    let height = height_of(&make).unwrap_or(0.0);
                    let lift = Lift { instance: s.instance.clone(), solid, make, from: pos, per_up: DVec2::default(), height, taper: None, twist: None, fresh: false, bevel: None, lathe_wall: None, sheet_thickness: Some((base_t, base_out, base_sheet)), extra_makes: Vec::new(), project_extrude: None, surface_target: None };
                    edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                    return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
                }
            }
            // a closed flat sheet's top cap handle: clicking fills & caps the sheet into a solid extrusion or loft
            if let (false, Some(knob)) = (drawing, sheet_fill_knob(state, input.rect, pane, &d)) {
                if (knob.at - pos).length() <= TAPER_REACH {
                    edit(cx, |d| { d.hover_widget = None; });
                    cx.action(PartAction::SketchRemake {
                        instance: knob.instance,
                        name: knob.solid,
                        make: knob.filled_make,
                    });
                    return Some(InputResponse { cursor: Some(MouseCursor::Hand), ..InputResponse::consumed() });
                }
            }
            // a bevel knob: held
            if !drawing {
                if let Some(knob) = bevel_knobs(state, input.rect, pane, &d).into_iter().find(|k| (k.at - pos).length() <= BEVEL_REACH) {
                    let (s, Some((solid, make))) = lift_target(state, &d)? else { return None };
                    let ch = match &make {
                        SketchMake::Extrude { top_chamfer, bottom_chamfer, .. }
                        | SketchMake::ExtrudeRegion { top_chamfer, bottom_chamfer, .. }
                        | SketchMake::Loft { top_chamfer, bottom_chamfer, .. } => {
                            if knob.is_top { *top_chamfer } else { *bottom_chamfer }
                        }
                        _ => false,
                    };
                    let height = height_of(&make).unwrap_or(0.0);
                    let lift = Lift { instance: s.instance.clone(), solid, height, make, from: pos, per_up: DVec2::default(), taper: None, twist: None, fresh: false, bevel: Some((knob.is_top, knob.value, ch)), lathe_wall: None, sheet_thickness: None, extra_makes: Vec::new(), project_extrude: None, surface_target: None };
                    edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                    return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
                }
            }
            // the taper knob beside it: held
            if let (false, Some(knob)) = (drawing, taper_knob(state, input.rect, pane, &d)) {
                if (knob.at - pos).length() <= TAPER_REACH {
                    let (s, Some((solid, make))) = lift_target(state, &d)? else { return None };
                    let lift = Lift { instance: s.instance.clone(), solid, make: make.clone(), from: pos, per_up: DVec2::default(), height: height_of(&make)?, taper: Some(TaperDrag { xy: knob.taper, start: knob.taper, locked_y: knob.taper[1] }), twist: None, fresh: false, bevel: None, lathe_wall: None, sheet_thickness: None, extra_makes: Vec::new(), project_extrude: None, surface_target: None };
                    edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                    return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
                }
            }
            // the top rotation ring/knob on the extruded end shape: held
            if let (false, Some(knob)) = (drawing, twist_knob(state, input.rect, pane, &d)) {
                if (knob.at - pos).length() <= TAPER_REACH || to_polyline(pos, &knob.ring) <= REACH * 0.75 {
                    let (s, Some((solid, make))) = lift_target(state, &d)? else { return None };
                    let start_ang = on_plane_frame(state, input.rect, pos, knob.plane, knob.top, pane)
                        .map(|p| (p[1] - knob.center[1]).atan2(p[0] - knob.center[0]))
                        .unwrap_or((knob.twist + 90.0).to_radians());
                    let lift = Lift { instance: s.instance.clone(), solid, make: make.clone(), from: pos, per_up: DVec2::default(), height: height_of(&make)?, taper: None, twist: Some((start_ang, knob.twist)), fresh: false, bevel: None, lathe_wall: None, sheet_thickness: None, extra_makes: Vec::new(), project_extrude: None, surface_target: None };
                    edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                    return Some(InputResponse { cursor: Some(MouseCursor::Grabbing), ..InputResponse::consumed() });
                }
            }
            if let (false, Some((foot, tip, _))) = (drawing, lift_arrow_shown(state, input.rect, pane, &d)) {
                if lift_arrow_hit(foot, tip, pos) {
                    if let Some(batch) = batch_extrude_splines(state, &d) {
                        let to_make = |sp: &SketchSpline| -> SketchMake {
                            if !sp.closed {
                                SketchMake::Wall { of: sp.name.clone(), rim: String::new(), height: 0.0, thickness: 2.0, outward: true, sheet: true, taper: [1.0, 1.0] }
                            } else {
                                SketchMake::Extrude { of: sp.name.clone(), height: 0.0, top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false, taper: [1.0, 1.0], twist: 0.0 }
                            }
                        };
                        let n = batch.len() as f64;
                        let mut foot_3d = [0.0; 3];
                        for sp in &batch {
                            let c3 = sp.point_3d(centroid(&sp.points), 0.0);
                            foot_3d[0] += c3[0] / n;
                            foot_3d[1] += c3[1] / n;
                            foot_3d[2] += c3[2] / n;
                        }
                        let normal = batch[0].plane_frame().normal;
                        let per_up = per_axis_3d(state, input.rect, pane, foot_3d, normal)?;
                        let surface_target = batch_surface_host(state, &d, &batch);
                        let make = to_make(&batch[0]);
                        let extra_makes: Vec<(String, SketchMake)> = batch[1..]
                            .iter()
                            .map(|sp| (sp.instance.clone(), to_make(sp)))
                            .collect();
                        let lift = Lift {
                            instance: batch[0].instance.clone(),
                            solid: String::new(),
                            height: height_of(&make)?,
                            make,
                            from: pos,
                            per_up,
                            taper: None,
                            twist: None,
                            fresh: true,
                            bevel: None,
                            lathe_wall: None,
                            sheet_thickness: None,
                            extra_makes,
                            project_extrude: None,
                            surface_target,
                        };
                        edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                        return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
                    }
                    let (s, made) = lift_target(state, &d)?;
                    // A fill, open spline (flat sheet), composed region, or converted loft top
                    // spline with no extrusion above it yet: pushed up or down from 0.
                    let fresh = can_chain_extrude(state, &d, &s, &made);
                    if tap_count >= 2 && !fresh && matches!(&made, Some((_, SketchMake::Wall { .. }))) {
                        if open_wall_dim_entry(cx, state, 0) {
                            return Some(InputResponse::consumed());
                        }
                    }
                    let (anchor, solid, make, extra_makes) = if fresh {
                        if d.selected.is_empty() {
                            let composed = composed_selection(state, &d);
                            let regs = composed.composed_regions();
                            let first = regs.first()?;
                            let to_make = |r: &ComposedRegion| SketchMake::ExtrudeRegion {
                                z: r.z,
                                outer: r.outer.clone(),
                                holes: r.holes.clone(),
                                height: 0.0,
                                top: 0.0,
                                bottom: 0.0,
                                top_chamfer: false,
                                bottom_chamfer: false,
                                taper: [1.0, 1.0],
                                twist: 0.0,
                            };
                            let extra = regs[1..].iter().map(|r| (r.instance.clone(), to_make(r))).collect();
                            (first.anchor, String::new(), to_make(first), extra)
                        } else if !s.closed {
                            (
                                centroid(&s.points),
                                String::new(),
                                SketchMake::Wall { of: s.name.clone(), rim: String::new(), height: 0.0, thickness: 2.0, outward: true, sheet: true, taper: [1.0, 1.0] },
                                Vec::new(),
                            )
                        } else {
                            (
                                centroid(&s.points),
                                String::new(),
                                SketchMake::Extrude { of: s.name.clone(), height: 0.0, top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false, taper: [1.0, 1.0], twist: 0.0 },
                                Vec::new(),
                            )
                        }
                    } else {
                        let (solid, make) = made?;
                        let c = match &make {
                            SketchMake::ExtrudeRegion { outer, holes, .. } => sketch_regions::interior_anchor(outer, holes),
                            _ => centroid(&s.points),
                        };
                        (c, solid, make, Vec::new())
                    };
                    let (per_up, project_extrude) = if fresh && s.project.is_some() {
                        if let (Some(proj), Some(pc)) = (s.project.as_ref(), project_spline_live(state, &s)) {
                            let outward = [-pc.dir[0], -pc.dir[1], -pc.dir[2]];
                            let pu = per_axis_3d(state, input.rect, pane, pc.center, outward)?;
                            (pu, Some((proj.target.clone(), proj.dir, d.project_conformal)))
                        } else {
                            (per_up_on(state, input.rect, pane, s.plane, anchor, s.z)?, None)
                        }
                    } else {
                        (per_up_on(state, input.rect, pane, s.plane, anchor, s.z)?, None)
                    };
                    let surface_target = if fresh && project_extrude.is_none() && s.closed && d.selected.len() == 1 {
                        surface_host_of(state, &d, &s)
                    } else {
                        None
                    };
                    let lift = Lift { instance: s.instance.clone(), solid, height: height_of(&make)?, make, from: pos, per_up, taper: None, twist: None, fresh, bevel: None, lathe_wall: None, sheet_thickness: None, extra_makes, project_extrude, surface_target };
                    edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                    return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
                }
            }
            // a handle of the selected shape: held
            if let (false, Some((k, grip, shape))) = (drawing, grip_at(state, input.rect, pane, pos, &d)) {
                let (z, pl) = find(state, &k).map_or((0.0, None), |s| (s.z, s.plane));
                let grip_z = if grip == Grip::Inner && shape.kind == ShapeKind::Spiral {
                    z + shape.spiral_height()
                } else {
                    z
                };
                let at = on_plane_frame(state, input.rect, pos, pl, grip_z, pane).unwrap_or(shape.center);
                let p_axis = if shape.kind == ShapeKind::Spiral { spiral_inner_uv(&shape) } else { shape.center };
                let axis_origin_3d = match pl {
                    Some(plane) => plane.to_plate(p_axis, z),
                    None => [p_axis[0], p_axis[1], z],
                };
                let px_per_mm = px_per_mm_at(state, input.rect, pane, pl, axis_origin_3d);
                let start_h_offset = if grip == Grip::Height {
                    let raw = pull_axis_height_mm(state, input.rect, pane, pl, axis_origin_3d, pos, px_per_mm, pos);
                    raw - shape.spiral_height()
                } else {
                    0.0
                };
                let cursor = if grip == Grip::Height { MouseCursor::NsResize } else { MouseCursor::Move };
                edit(cx, |d| {
                    d.grip = Some(ActiveGrip {
                        key: k,
                        grip,
                        base: shape,
                        to: at,
                        height: shape.spiral_height(),
                        axis_origin_3d,
                        start_screen: pos,
                        px_per_mm,
                        start_h_offset,
                        shift: mods.shift,
                    });
                    d.hover_widget = None;
                });
                return Some(InputResponse { cursor: Some(cursor), ..InputResponse::consumed() });
            }
            // Ctrl+click (or plain click while "Insert vertex" toolbar toggle is active) on a spline
            // segment inserts a new control vertex right on the curve (and lets the user drag it).
            if !drawing && (mods.control || d.insert_vertex_mode) && !mods.logo && !mods.alt {
                if let Some(ins) = spline_segment_insert_at(state, input.rect, pane, pos, &d) {
                    if let Some(orig) = find(state, &ins.key) {
                        let (updated, insert_idx) = insert_vertex_into_spline(orig, ins.seg_idx, ins.point_2d);
                        let (z, pl) = (updated.z, updated.plane);
                        let plane = on_plane_frame(state, input.rect, pos, pl, z, pane).unwrap_or(ins.point_2d);
                        let per = per_mm_on(state, input.rect, pane, pl, plane, z).unwrap_or([DVec2::default(); 3]);
                        let k = ins.key.clone();
                        edit(cx, |d| {
                            d.hover_widget = None;
                            d.hover_insert = None;
                            d.selected = vec![k.clone()];
                            d.fills = if updated.closed { vec![k.clone()] } else { Vec::new() };
                            d.selected_regions.clear();
                            d.selected_segments.clear();
                            d.selected_end = None;
                            d.picked = Some(k);
                            d.picked_points = vec![insert_idx];
                            d.grab_by = None;
                            d.change = Some(Change {
                                kind: EditKind::Grab,
                                points: true,
                                held: true,
                                axis: None,
                                started: true,
                                from: pos,
                                to: pos,
                                pivot: ins.screen,
                                from_plane: plane,
                                to_plane: plane,
                                per_mm: per,
                                base: vec![updated],
                                shift: mods.shift,
                                tilt: TiltState::default(),
                            });
                        });
                        preview(cx, state);
                        return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
                    }
                }
            }
            // Single-vertex Bezier tangent handle dots take priority over nearby vertices when
            // clicked directly so tangent arms remain easy to grab even when zoomed out.
            if let (false, Some(w)) = (drawing, widget(state, input.rect, pane, &d)) {
                if let Some((kind, _)) = tangent_handle_at(&w, pos) {
                    let points = !d.picked_points.is_empty();
                    let (c, z, pl) = middle(state, &d, points)?;
                    let plane = on_plane_frame(state, input.rect, pos, pl, z, pane).unwrap_or(c);
                    let per = per_mm_on(state, input.rect, pane, pl, c, z).unwrap_or([DVec2::default(); 3]);
                    let base = base(state, &d);
                    edit(cx, |d| { d.hover_widget = None; d.grab_by = None; d.change = Some(Change { kind, points, held: true, axis: None, started: true, from: pos, to: pos, pivot: w.at, from_plane: plane, to_plane: plane, per_mm: per, base, shift: mods.shift, tilt: TiltState::default() }); });
                    return Some(InputResponse { cursor: Some(MouseCursor::Grabbing), ..InputResponse::consumed() });
                }
            }
            // a control point of a selected spline: Cmd+click toggles sharp corner <-> smooth mode;
            // plain click picks (Shift adds or takes it off) or drags; clicking an already-picked
            // single vertex acts as the gizmo center hub (click -> pie, drag -> free move when Move is active).
            if let (false, Some((k, i))) = (drawing, point_at(state, input.rect, pane, pos, &d)) {
                if mods.logo && !mods.control && !mods.alt {
                    if let Some(orig) = find(state, &k) {
                        if let Some(updated) = toggle_vertex_corner(orig, i) {
                            let instance = updated.instance.clone();
                            let closed = updated.closed;
                            edit(cx, |d| {
                                d.hover_widget = None;
                                d.selected = vec![k.clone()];
                                d.fills = if closed { vec![k.clone()] } else { Vec::new() };
                                d.selected_regions.clear();
                                d.selected_segments.clear();
                                d.selected_end = None;
                                d.picked = Some(k.clone());
                                d.picked_points = vec![i];
                                d.grab_by = None;
                            });
                            cx.action(PartAction::SketchSet { instance, splines: vec![updated] });
                            crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
                            return Some(InputResponse { cursor: Some(MouseCursor::Hand), ..InputResponse::consumed() });
                        }
                    }
                }
                let (z, pl) = find(state, &k).map_or((0.0, None), |s| (s.z, s.plane));
                let plane = on_plane_frame(state, input.rect, pos, pl, z, pane).unwrap_or([0.0; 2]);
                let per = per_mm_on(state, input.rect, pane, pl, plane, z).unwrap_or([DVec2::default(); 3]);
                let snapshot = find(state, &k).cloned().into_iter().collect::<Vec<_>>();
                if !mods.shift && d.picked.as_ref() == Some(&k) && d.picked_points.len() == 1 && d.picked_points[0] == i {
                    let mv = sketch_gizmo_modes(state, input.rect, pane, &d).0;
                    let pivot = widget(state, input.rect, pane, &d).map_or(pos, |w| w.at);
                    edit(cx, |d| {
                        d.hover_widget = None;
                        d.grab_by = None;
                        d.center_press = Some(SketchCenterPress {
                            start: pos,
                            pivot,
                            points: true,
                            can_move_free: mv,
                            has_extrude: false,
                            plane,
                            per,
                            base: snapshot,
                            shift: false,
                        });
                    });
                    return Some(InputResponse {
                        cursor: Some(if mv { MouseCursor::Move } else { MouseCursor::Hand }),
                        ..InputResponse::consumed()
                    });
                }
                edit(cx, |d| {
                    d.hover_widget = None;
                    if d.picked.as_ref() != Some(&k) {
                        d.picked = Some(k);
                        d.picked_points.clear();
                    }
                    if mods.shift {
                        if let Some(at) = d.picked_points.iter().position(|&p| p == i) {
                            // Keep a single already-picked vertex selected so Shift+drag immediately
                            // drags it with snapping temporarily disabled; multi-point Shift+click
                            // still toggles points off.
                            if d.picked_points.len() > 1 {
                                d.picked_points.remove(at);
                            }
                        } else {
                            d.picked_points.push(i);
                        }
                    } else if !d.picked_points.contains(&i) {
                        d.picked_points = vec![i];
                    }
                    if d.picked_points.contains(&i) {
                        d.grab_by = None;
                        d.change = Some(Change { kind: EditKind::Grab, points: true, held: true, axis: None, started: true, from: pos, to: pos, pivot: pos, from_plane: plane, to_plane: plane, per_mm: per, base: snapshot, shift: mods.shift, tilt: TiltState::default() });
                    }
                });
                return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
            }
            // Double-clicking any 2D sketch text or 3D extruded text enters inline text editing mode.
            if !active(state)
                && !drawing
                && tap_count >= 2
                && !mods.shift
                && !mods.control
                && !mods.logo
                && !mods.alt
            {
                if let Some((k, from_3d)) = text_at_double_click(state, input.rect, pane, pos, input.hit, &d) {
                    if begin_text_edit(cx, state, k, pane, from_3d) {
                        return Some(InputResponse::consumed());
                    }
                }
            }
            // the widget: a drag along an axis, over the plane, about the upright, from the middle
            // (of the picked points, else of the selected splines); clicking the center hub opens
            // the shared radial gizmo pie menu.
            if let (false, Some(w)) = (drawing, widget(state, input.rect, pane, &d)) {
                if let Some((kind, axis)) = widget_at(&w, state, input.rect, pane, &d, pos) {
                    let points = !d.picked_points.is_empty();
                    let (c, z, pl) = middle(state, &d, points)?;
                    let plane = on_plane_frame(state, input.rect, pos, pl, z, pane).unwrap_or(c);
                    let per = per_mm_on(state, input.rect, pane, pl, c, z).unwrap_or([DVec2::default(); 3]);
                    let base = base(state, &d);
                    if kind == EditKind::Grab && axis.is_none() {
                        let mv = sketch_gizmo_modes(state, input.rect, pane, &d).0;
                        let has_extrude = !points && lift_arrow(state, input.rect, pane, &d).is_some();
                        edit(cx, |d| {
                            d.hover_widget = None;
                            d.grab_by = None;
                            d.center_press = Some(SketchCenterPress {
                                start: pos,
                                pivot: w.at,
                                points,
                                can_move_free: mv,
                                has_extrude,
                                plane,
                                per,
                                base,
                                shift: mods.shift,
                            });
                        });
                        return Some(InputResponse {
                            cursor: Some(if mv { MouseCursor::Move } else { MouseCursor::Hand }),
                            ..InputResponse::consumed()
                        });
                    }
                    let (origin_3d, frame) = plane_origin_and_frame(pl, c, z);
                    let tilt_prev = match kind {
                        EditKind::Tilt(a) => sketch_tilt_angle(state, input.rect, pane, pos, origin_3d, frame, a),
                        _ => None,
                    };
                    let tilt = TiltState { origin: origin_3d, frame, prev: tilt_prev, deg: 0.0 };
                    let cursor = match kind {
                        EditKind::Tilt(_) => MouseCursor::Grabbing,
                        EditKind::Turn | EditKind::Tangent { .. } if points && d.picked_points.len() == 1 => MouseCursor::Grabbing,
                        EditKind::Scale if points && d.picked_points.len() == 1 => MouseCursor::EwResize,
                        _ => MouseCursor::Move,
                    };
                    edit(cx, |d| { d.hover_widget = None; d.grab_by = None; d.change = Some(Change { kind, points, held: true, axis, started: true, from: pos, to: pos, pivot: w.at, from_plane: plane, to_plane: plane, per_mm: per, base, shift: mods.shift, tilt }); });
                    return Some(InputResponse { cursor: Some(cursor), ..InputResponse::consumed() });
                }
            }
            let subpick_yield = super::picks::active(state);
            // Clicking the blue extruded top end-shape outline selects it (focusing the top shape
            // for conversion to an editable vector spline); double-clicking converts it directly.
            if !subpick_yield {
                if let (false, Some((end, _))) = (drawing, end_shape_at(state, input.rect, pane, pos, &d)) {
                    if tap_count >= 2 && end.can_to_spline {
                        edit(cx, |d| {
                            d.selected_end = None;
                            d.hover_widget = None;
                        });
                        cx.action(PartAction::SketchExtrudeToLoft { instance: end.instance, name: end.solid });
                    } else {
                        edit(cx, |d| {
                            d.selected_end = Some((end.instance, end.solid));
                            d.selected.clear();
                            d.fills.clear();
                            d.selected_regions.clear();
                            d.selected_segments.clear();
                            d.picked = None;
                            d.picked_points.clear();
                            d.hover_widget = None;
                        });
                    }
                    return Some(InputResponse { cursor: Some(MouseCursor::Hand), ..InputResponse::consumed() });
                }
            }
            // Overlapping line segment, overlapping fill region (both additive toggle), or
            // isolated spline/shape. When a sketch drawing tool (`Tool::Sketch`) is active,
            // primary clicks always draw on the active workplane (allowing both snapped
            // connections onto existing splines and Shift-unsnapped points right beside them).
            let on_vertex_dot = subpick_yield
                && input.hit.is_none()
                && state.picks.filter.has_vertex()
                && crate::tools::picks::vertex_dot_at(state, pane, &ViewProjector::new(*state.view.camera(pane), input.rect), pos, 18.0).is_some();
            if !active(state) && !drawing && !(subpick_yield && (input.hit.is_some() || on_vertex_dot)) && pick_sketch_at(cx, state, input.rect, pane, pos, input.hit, mods, tap_count, true) {
                return Some(InputResponse::consumed());
            }
            if !active(state) {
                return None;
            }
            // sketch text: click/drag places vector text on the active 3D workplane
            if d.text_mode {
                let surf = surface_from_hit(state, input.hit);
                let wp = resolve_workplane(state, pane, &d, surf);
                let lock_plane = wp.plane;
                let lock_z = if wp.on_surface || wp.plane.is_some() { Some(wp.z) } else { None };
                let eff_z = wp.z;
                let raw_p = if wp.on_surface && lock_plane.is_some() {
                    [0.0, 0.0]
                } else {
                    let Some(p) = on_plane_frame(state, input.rect, pos, lock_plane, eff_z, pane) else {
                        let text = if lock_plane.is_some() { OFF_THE_WORKPLANE } else { OFF_THE_PLANE };
                        cx.action(ShellAction::Notice { view: NoticeView::Plate, text: text.into() });
                        return Some(crosshair);
                    };
                    p
                };
                let ctx = SnapCtx {
                    shift_held: mods.shift,
                    skip_origin_axes: wp.on_surface && lock_plane.is_some(),
                    focus_element: surf.map(|(_, el)| el),
                    ..Default::default()
                };
                let at = snap_point(state, input.rect, pane, lock_plane, eff_z, raw_p, &ctx).0;
                let surf_obj = surf.and_then(|(_, el)| state.plate.parts.iter().find(|p| p.element == Some(el)).map(|p| p.object.clone()));
                session::with(|s| {
                    s.sketch.draw_plane = lock_plane;
                    s.sketch.draw_z = lock_z;
                    s.sketch.draw_on_surface = wp.on_surface;
                    s.sketch.draw_surface_target = if wp.on_surface { surf_obj } else { None };
                    s.sketch.draw_label = wp.label;
                    s.sketch.hover_surface = surf;
                    s.sketch.anchor = Some(at);
                    s.sketch.hover = Some(at);
                });
                return Some(crosshair);
            }
            // parametric shapes (Circle, Arc, Rect, Polygon, Star) across all creation methods
            if let Some(kind) = d.shape {
                let wf = shape_workflow(kind, &d);
                let (lock_plane, lock_z, eff_z, wp_on_surface, wp_label, surf_opt) = if shape_busy {
                    (d.draw_plane, d.draw_z, d.draw_z.unwrap_or(d.z), d.draw_on_surface, d.draw_label, d.hover_surface)
                } else {
                    let surf = surface_from_hit(state, input.hit);
                    let wp = resolve_workplane(state, pane, &d, surf);
                    let lz = if wp.on_surface || wp.plane.is_some() { Some(wp.z) } else { None };
                    (wp.plane, lz, wp.z, wp.on_surface, wp.label, surf)
                };
                let lock_wp = |sk: &mut SketchDraft, pl: Option<SketchPlane>, lz: Option<f64>, on_s: bool, lbl: &'static str, surf: Option<(SketchPlane, ElementId)>| {
                    if !shape_in_progress(sk) {
                        let surf_obj = surf.and_then(|(_, el)| state.plate.parts.iter().find(|p| p.element == Some(el)).map(|p| p.object.clone()));
                        sk.draw_plane = pl;
                        sk.draw_z = lz;
                        sk.draw_on_surface = on_s;
                        sk.draw_surface_target = if on_s { surf_obj } else { None };
                        sk.draw_label = lbl;
                        sk.hover_surface = surf;
                    }
                };
                match wf {
                    ShapeWorkflow::TangentCircle => {
                        let picked = pick_tangent_ref(state, input.rect, pane, lock_plane, eff_z, pos, &d.tangent_refs, false, !shape_busy);
                        match d.tangent_refs.len() {
                            0 | 1 => {
                                if let Some((tr, sp, sz)) = picked {
                                    session::with(|s| {
                                        if !shape_in_progress(&s.sketch) {
                                            let lbl = if sp.is_some() { "Sketch plane" } else { wp_label };
                                            lock_wp(&mut s.sketch, sp, Some(sz), false, lbl, None);
                                        }
                                        s.sketch.tangent_refs.push(tr);
                                        s.sketch.hover_tangent = None;
                                        s.sketch.hover_tangent_plane = None;
                                        s.sketch.hover = Some(tr.pick);
                                    });
                                } else {
                                    cx.action(ShellAction::Notice {
                                        view: NoticeView::Plate,
                                        text: "Click an existing sketch edge, arc, or circle to define a tangent".into(),
                                    });
                                }
                            }
                            _ => {
                                let raw_p = on_plane_frame(state, input.rect, pos, lock_plane, eff_z, pane);
                                let solved = if let Some((t3, _, _)) = picked {
                                    let hint = raw_p.unwrap_or(t3.pick);
                                    circle_tangent_3(&d.tangent_refs[0], &d.tangent_refs[1], &t3, hint)
                                } else if let Some(p) = raw_p {
                                    let ctx = SnapCtx { shift_held: mods.shift, ..Default::default() };
                                    let snapped = snap_point(state, input.rect, pane, lock_plane, eff_z, p, &ctx).0;
                                    circle_tangent_2_point(&d.tangent_refs[0], &d.tangent_refs[1], snapped)
                                } else {
                                    None
                                };
                                if let Some((center, r)) = solved {
                                    let shape = SketchShape { kind: ShapeKind::Circle, center, size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 };
                                    return Some(commit_shape(cx, state, shape, lock_plane, eff_z));
                                } else {
                                    cx.action(ShellAction::NoticeError {
                                        view: NoticeView::Plate,
                                        text: "No tangent circle exists there — pick a 3rd edge/circle or another side".into(),
                                    });
                                }
                            }
                        }
                        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                        return Some(crosshair);
                    }
                    ShapeWorkflow::TangentArc => {
                        if d.tangent_refs.is_empty() {
                            if let Some((tr, sp, sz)) = pick_tangent_ref(state, input.rect, pane, lock_plane, eff_z, pos, &[], true, true) {
                                session::with(|s| {
                                    let lbl = if sp.is_some() { "Sketch plane" } else { wp_label };
                                    lock_wp(&mut s.sketch, sp, Some(sz), false, lbl, None);
                                    s.sketch.tangent_refs.push(tr);
                                    s.sketch.anchor = Some(tr.pick);
                                    s.sketch.hover_tangent = None;
                                    s.sketch.hover_tangent_plane = None;
                                    s.sketch.hover = Some(tr.pick);
                                });
                            } else {
                                cx.action(ShellAction::Notice {
                                    view: NoticeView::Plate,
                                    text: "Click an existing sketch line, arc, or circle (or open endpoint) to start a tangent arc".into(),
                                });
                            }
                            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                            return Some(crosshair);
                        }
                        let Some(p) = on_plane_frame(state, input.rect, pos, lock_plane, eff_z, pane) else {
                            let text = if lock_plane.is_some() { OFF_THE_WORKPLANE } else { OFF_THE_PLANE };
                            cx.action(ShellAction::Notice { view: NoticeView::Plate, text: text.into() });
                            return Some(crosshair);
                        };
                        let refs = [d.tangent_refs[0].pick];
                        let ctx = SnapCtx { ref_points: &refs, approach_from: Some(refs[0]), shift_held: mods.shift, ..Default::default() };
                        let at = snap_point(state, input.rect, pane, lock_plane, eff_z, p, &ctx).0;
                        if let Some(shape) = preview_shape(&d, Some(at)) {
                            return Some(commit_shape(cx, state, shape, lock_plane, eff_z));
                        }
                        cx.action(ShellAction::NoticeError {
                            view: NoticeView::Plate,
                            text: "Pick an end point off the tangent line to form a tangent arc".into(),
                        });
                        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                        return Some(crosshair);
                    }
                    ShapeWorkflow::TwoPoint | ShapeWorkflow::ThreePoint => {
                        let raw_p = if !shape_busy && wp_on_surface && lock_plane.is_some() {
                            [0.0, 0.0]
                        } else {
                            let Some(p) = on_plane_frame(state, input.rect, pos, lock_plane, eff_z, pane) else {
                                let text = if lock_plane.is_some() { OFF_THE_WORKPLANE } else { OFF_THE_PLANE };
                                cx.action(ShellAction::Notice { view: NoticeView::Plate, text: text.into() });
                                return Some(crosshair);
                            };
                            p
                        };
                        let ctx = SnapCtx {
                            ref_points: &d.shape_points,
                            approach_from: d.shape_points.last().copied(),
                            shift_held: false,
                            skip_origin_axes: wp_on_surface && lock_plane.is_some(),
                            focus_element: surf_opt.map(|(_, el)| el),
                            ..Default::default()
                        };
                        let at = snap_point(state, input.rect, pane, lock_plane, eff_z, raw_p, &ctx).0;
                        let mut d_eff = d.clone();
                        d_eff.shift_held = mods.shift;
                        d_eff.alt_held = mods.alt;
                        if wf == ShapeWorkflow::TwoPoint {
                            if !d.shape_points.is_empty() {
                                if let Some(shape) = preview_shape(&d_eff, Some(at)) {
                                    if shape.kind == ShapeKind::Spiral {
                                        return Some(enter_spiral_stage2(cx, state, input.rect, pane, shape, lock_plane, eff_z, at, pos));
                                    }
                                    return Some(commit_shape(cx, state, shape, lock_plane, eff_z));
                                }
                                return Some(crosshair);
                            }
                            session::with(|s| {
                                lock_wp(&mut s.sketch, lock_plane, lock_z, wp_on_surface, wp_label, surf_opt);
                                s.sketch.shift_held = mods.shift;
                                s.sketch.alt_held = mods.alt;
                                s.sketch.anchor = Some(at);
                                s.sketch.hover = Some(at);
                            });
                            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                            return Some(crosshair);
                        }
                        // ThreePoint: P0 (click or drag P0->P1), P1, P2 (commit)
                        match d.shape_points.len() {
                            0 => {
                                session::with(|s| {
                                    lock_wp(&mut s.sketch, lock_plane, lock_z, wp_on_surface, wp_label, surf_opt);
                                    s.sketch.shift_held = mods.shift;
                                    s.sketch.anchor = Some(at);
                                    s.sketch.hover = Some(at);
                                });
                            }
                            1 => {
                                let p0 = d.shape_points[0];
                                if (at[0] - p0[0]).hypot(at[1] - p0[1]) >= SAME_POINT {
                                    session::with(|s| {
                                        s.sketch.shift_held = mods.shift;
                                        s.sketch.shape_points.push(at);
                                        s.sketch.arc_sweep_hint = None;
                                        s.sketch.hover = Some(at);
                                    });
                                }
                            }
                            _ => {
                                if let Some(shape) = preview_shape(&d_eff, Some(at)) {
                                    return Some(commit_shape(cx, state, shape, lock_plane, eff_z));
                                }
                                cx.action(ShellAction::NoticeError {
                                    view: NoticeView::Plate,
                                    text: "Pick a non-collinear third point to complete the shape".into(),
                                });
                            }
                        }
                        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                        return Some(crosshair);
                    }
                }
            }
            // drawing: on the first point (with three placed) it closes
            if !mods.shift && close_hover_at(state, input.rect, pane, pos, &d).is_some() {
                let _done = end(cx, state, true);
                return Some(crosshair);
            }
            // First point of a spline/polyline locks onto the active screen-space or 3D surface
            // workplane so orbiting mid-sketch keeps all subsequent points on that plane.
            let (cur_plane, cur_z, at) = if d.points.is_empty() {
                let surf = surface_from_hit(state, input.hit);
                let wp = resolve_workplane(state, pane, &d, surf);
                let lock_plane = wp.plane;
                let lock_z = if wp.on_surface || wp.plane.is_some() { Some(wp.z) } else { None };
                let eff_z = wp.z;
                let raw_p = if wp.on_surface && lock_plane.is_some() {
                    [0.0, 0.0]
                } else {
                    let Some(p) = on_plane_frame(state, input.rect, pos, lock_plane, eff_z, pane) else {
                        let text = if lock_plane.is_some() { OFF_THE_WORKPLANE } else { OFF_THE_PLANE };
                        cx.action(ShellAction::Notice { view: NoticeView::Plate, text: text.into() });
                        return Some(crosshair);
                    };
                    p
                };
                let ctx = SnapCtx {
                    shift_held: mods.shift,
                    skip_origin_axes: wp.on_surface && lock_plane.is_some(),
                    focus_element: surf.map(|(_, el)| el),
                    ..Default::default()
                };
                let pt = snap_point(state, input.rect, pane, lock_plane, eff_z, raw_p, &ctx).0;
                let surf_obj = surf.and_then(|(_, el)| state.plate.parts.iter().find(|p| p.element == Some(el)).map(|p| p.object.clone()));
                session::with(|s| {
                    s.sketch.draw_plane = lock_plane;
                    s.sketch.draw_z = lock_z;
                    s.sketch.draw_on_surface = wp.on_surface;
                    s.sketch.draw_surface_target = if wp.on_surface { surf_obj } else { None };
                    s.sketch.draw_label = wp.label;
                    s.sketch.hover_surface = surf;
                });
                (lock_plane, eff_z, pt)
            } else {
                let cur_pl = d.draw_plane;
                let cur_z = d.draw_z.unwrap_or(d.z);
                let Some(p) = on_plane_frame(state, input.rect, pos, cur_pl, cur_z, pane) else {
                    let text = if cur_pl.is_some() { OFF_THE_WORKPLANE } else { OFF_THE_PLANE };
                    cx.action(ShellAction::Notice { view: NoticeView::Plate, text: text.into() });
                    return Some(crosshair);
                };
                let mut refs = Vec::with_capacity(2);
                if let Some(&last) = d.points.last() { refs.push(last); }
                if d.points.len() >= 2 { refs.push(d.points[0]); }
                let ctx = SnapCtx {
                    ref_points: &refs,
                    approach_from: d.points.last().copied(),
                    shift_held: mods.shift,
                    skip_origin_axes: d.draw_on_surface && cur_pl.is_some(),
                    ..Default::default()
                };
                let (pt, _) = snap_point(state, input.rect, pane, cur_pl, cur_z, p, &ctx);
                (cur_pl, cur_z, pt)
            };
            let _ = (cur_plane, cur_z);
            let same = d.points.last().is_some_and(|l| (l[0] - at[0]).hypot(l[1] - at[1]) < SAME_POINT);
            if !same {
                if d.points.is_empty() && !d.selected.is_empty() {
                    edit(cx, |d| { d.selected.clear(); d.fills.clear(); d.selected_end = None; d.picked = None; d.picked_points.clear(); });
                }
                session::with(|s| s.sketch.points.push(at));
            }
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(crosshair)
        }
        // a double click ends the spline open
        ViewportInputKind::PointerDown { button: PointerButton::Primary, .. } => {
            let _done = end(cx, state, false);
            Some(crosshair)
        }
        // a middle click ends the spline being drawn open
        ViewportInputKind::PointerDown { button: PointerButton::Middle, .. } if active(state) && d.points.len() >= 2 => {
            let _done = end(cx, state, false);
            Some(crosshair)
        }
        // a right-click / macOS two-finger trackpad click confirms/concludes the spline being drawn
        // (closes it if hovering the start point with 3+ points, otherwise concludes open).
        // Under nav schemes where RMB-drag orbits (Onshape), defer to release if no drag occurred.
        ViewportInputKind::PointerDown { button: PointerButton::Secondary, pos, .. } if drawing_spline => {
            if nav_uses_secondary_while_sketching(state.ui.nav) {
                session::with(|s| s.sketch.secondary_down = Some(pos));
                return None;
            }
            let close = d.points.len() >= 3 && close_hover_at(state, input.rect, pane, pos, &d).is_some();
            let _done = end(cx, state, close);
            Some(crosshair)
        }
        ViewportInputKind::PointerUp { button: PointerButton::Secondary, pos, .. } if d.secondary_down.is_some() => {
            let p0 = session::with(|s| s.sketch.secondary_down.take());
            if drawing_spline && p0.is_some_and(|a| (pos - a).length() < crate::nav::DRAG_THRESHOLD_PT) {
                let close = d.points.len() >= 3 && close_hover_at(state, input.rect, pane, pos, &d).is_some();
                let _done = end(cx, state, close);
                return Some(crosshair);
            }
            None
        }
        ViewportInputKind::PointerMove { pos, mods, buttons: 0, .. } => {
            let hw = if drawing || d.anchor.is_some() {
                None
            } else {
                hover_at(state, input.rect, pane, pos, &d)
            };
            let (h_seg, h_reg) = if hw.is_some() || drawing || d.anchor.is_some() || d.change.is_some() || d.grip.is_some() || d.lift.is_some() {
                (None, None)
            } else {
                let arr = arrangement(state);
                if let Some(seg) = segment_at(state, input.rect, pane, pos, input.hit, &arr) {
                    (Some(seg.id), None)
                } else if !active(state) {
                    (None, region_at(state, input.rect, pane, pos, input.hit, &arr).map(|r| r.id))
                } else {
                    (None, None)
                }
            };
            let h_ins = if !drawing && (mods.control || d.ctrl_held || d.insert_vertex_mode) && !mods.logo && !mods.alt {
                spline_segment_insert_at(state, input.rect, pane, pos, &d)
            } else {
                None
            };
            let changed = hw != d.hover_widget || h_seg != d.hover_segment || h_reg != d.hover_region || h_ins != d.hover_insert;
            if active(state) {
                let surf = if !drawing && d.anchor.is_none() && hw.is_none() {
                    surface_from_hit(state, input.hit)
                } else if drawing || d.anchor.is_some() {
                    d.hover_surface
                } else {
                    None
                };
                let wp = resolve_workplane(state, pane, &d, surf);
                let close_hov = drawing_spline && !mods.shift && close_hover_at(state, input.rect, pane, pos, &d).is_some();
                let got = if close_hov {
                    Some((d.points[0], None))
                } else {
                    let mut refs = Vec::with_capacity(3);
                    if d.shape.is_some() {
                        refs.extend_from_slice(&d.shape_points);
                        if let Some(t0) = d.tangent_refs.first() {
                            refs.push(t0.pick);
                        }
                    } else {
                        if let Some(&last) = d.points.last() { refs.push(last); }
                        if d.points.len() >= 2 { refs.push(d.points[0]); }
                    }
                    let approach = if d.shape.is_some() {
                        d.shape_points.last().copied().or_else(|| d.tangent_refs.last().map(|t| t.pick))
                    } else {
                        d.points.last().copied()
                    };
                    let ctx = SnapCtx {
                        ref_points: &refs,
                        approach_from: approach,
                        shift_held: if d.shape.is_some() { false } else { mods.shift },
                        skip_origin_axes: wp.on_surface && wp.plane.is_some(),
                        focus_element: surf.map(|(_, el)| el),
                        ..Default::default()
                    };
                    on_plane_frame(state, input.rect, pos, wp.plane, wp.z, pane)
                        .map(|at| snap_point(state, input.rect, pane, wp.plane, wp.z, at, &ctx))
                };
                let ht = if shape_wants_tangent(&d) {
                    let prefer_ep = d.shape == Some(ShapeKind::Arc) && d.arc_mode == ArcMode::Tangent;
                    pick_tangent_ref(state, input.rect, pane, wp.plane, wp.z, pos, &d.tangent_refs, prefer_ep, !shape_busy)
                } else {
                    None
                };
                let new_sweep = if d.shape == Some(ShapeKind::Arc) && d.arc_mode == ArcMode::Center && d.shape_points.len() == 2 {
                    got.as_ref()
                        .and_then(|(pt, _)| arc_from_center(d.shape_points[0], d.shape_points[1], *pt, d.arc_sweep_hint))
                        .map(|sh| sh.size[1])
                        .or(d.arc_sweep_hint)
                } else {
                    None
                };
                session::with(|s| {
                    if s.sketch.shape.is_some() {
                        s.sketch.shift_held = mods.shift;
                        s.sketch.alt_held = mods.alt;
                    }
                    s.sketch.hover_surface = surf;
                    s.sketch.hover = got.as_ref().map(|g| g.0);
                    s.sketch.snapped = got.and_then(|g| g.1);
                    s.sketch.hover_tangent = ht.map(|(tr, _, _)| tr);
                    s.sketch.hover_tangent_plane = ht.map(|(_, sp, sz)| (sp, sz));
                    s.sketch.arc_sweep_hint = new_sweep;
                    s.sketch.hover_close = close_hov;
                    s.sketch.hover_widget = hw;
                    s.sketch.hover_segment = h_seg;
                    s.sketch.hover_region = h_reg;
                    s.sketch.hover_insert = h_ins.clone();
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                let cursor = if close_hov || ht.is_some() {
                    MouseCursor::Hand
                } else if h_ins.is_some() {
                    MouseCursor::Crosshair
                } else {
                    hw.map_or(MouseCursor::Crosshair, |w| {
                        if matches!(w, HoverWidget::Widget { kind: EditKind::Grab, axis: None, .. })
                            && !sketch_gizmo_modes(state, input.rect, pane, &d).0
                        {
                            MouseCursor::Hand
                        } else {
                            hover_cursor(w)
                        }
                    })
                };
                return Some(InputResponse { cursor: Some(cursor), ..Default::default() });
            }
            if changed {
                session::with(|s| {
                    s.sketch.hover_widget = hw;
                    s.sketch.hover_segment = h_seg;
                    s.sketch.hover_region = h_reg;
                    s.sketch.hover_insert = h_ins.clone();
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            if h_ins.is_some() {
                return Some(InputResponse { cursor: Some(MouseCursor::Crosshair), ..Default::default() });
            }
            if let Some(w) = hw {
                let cursor = if matches!(w, HoverWidget::Widget { kind: EditKind::Grab, axis: None, .. })
                    && !sketch_gizmo_modes(state, input.rect, pane, &d).0
                {
                    MouseCursor::Hand
                } else {
                    hover_cursor(w)
                };
                return Some(InputResponse { cursor: Some(cursor), ..Default::default() });
            }
            if h_seg.is_some() || h_reg.is_some() {
                return Some(InputResponse { cursor: Some(MouseCursor::Hand), ..Default::default() });
            }
            None
        }
        ViewportInputKind::HoverOut => {
            let changed = session::with(|s| {
                let had_close = std::mem::take(&mut s.sketch.hover_close);
                s.sketch.secondary_down = None;
                s.sketch.hover_tangent_plane = None;
                s.sketch.hover_widget.take().is_some()
                    | s.sketch.hover_insert.take().is_some()
                    | s.sketch.hover_segment.take().is_some()
                    | s.sketch.hover_region.take().is_some()
                    | s.sketch.hover_surface.take().is_some()
                    | s.sketch.hover_tangent.take().is_some()
                    | had_close
                    | (active(state) && s.sketch.hover.take().is_some())
            });
            if changed {
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            None
        }
        ViewportInputKind::KeyDown { key: KeyCode::ReturnKey | KeyCode::NumpadEnter, .. } if drawing_spline => {
            let _done = end(cx, state, false);
            Some(crosshair)
        }
        ViewportInputKind::KeyDown { key: KeyCode::Backspace, .. } if shape_busy => {
            session::with(|s| { undo_shape_point(&mut s.sketch); });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(InputResponse::consumed())
        }
        ViewportInputKind::KeyDown { key: KeyCode::Backspace, .. } if drawing_spline => {
            session::with(|s| { undo_draft_step(&mut s.sketch); });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(InputResponse::consumed())
        }
        ViewportInputKind::KeyDown { key: KeyCode::Backspace | KeyCode::Delete, .. } if !d.selected.is_empty() => {
            delete_selected(cx, state);
            Some(InputResponse::consumed())
        }
        ViewportInputKind::KeyDown { key: KeyCode::Escape, .. }
            if d.insert_vertex_mode || drawing || d.selected_end.is_some() || !d.selected.is_empty() || !d.selected_regions.is_empty() || !d.selected_segments.is_empty() || active(state) =>
        {
            if d.insert_vertex_mode {
                set_insert_vertex_mode(cx, false);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            } else if shape_busy {
                session::with(|s| clear_shape_progress(&mut s.sketch));
            } else if drawing_spline {
                session::with(|s| {
                    s.sketch.points.clear();
                    s.sketch.hover_close = false;
                    s.sketch.draw_plane = None;
                    s.sketch.draw_z = None;
                    s.sketch.draw_on_surface = false;
                    s.sketch.draw_label = "Floor";
                    s.sketch.secondary_down = None;
                    s.sketch.hover_surface = None;
                });
            } else if active(state) {
                cx.action(ShellAction::SetTool(Tool::Select));
                if state.ui.gizmo != GizmoMode::Off {
                    cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
                }
                cx.set_cursor(MouseCursor::Default);
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            } else if d.selected_end.is_some() {
                edit(cx, |d| { d.selected_end = None; d.hover_widget = None; });
            } else if !d.selected.is_empty() || !d.selected_regions.is_empty() || !d.selected_segments.is_empty() {
                clear_selection(cx);
            }
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(InputResponse::consumed())
        }
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShapeWorkflow {
    TwoPoint,
    ThreePoint,
    TangentCircle,
    TangentArc,
}

fn shape_workflow(kind: ShapeKind, d: &SketchDraft) -> ShapeWorkflow {
    match kind {
        ShapeKind::Circle => match d.circle_mode {
            CircleMode::Center | CircleMode::TwoPoint => ShapeWorkflow::TwoPoint,
            CircleMode::ThreePoint => ShapeWorkflow::ThreePoint,
            CircleMode::Tangent => ShapeWorkflow::TangentCircle,
        },
        ShapeKind::Arc => match d.arc_mode {
            ArcMode::ThreePoint | ArcMode::Center => ShapeWorkflow::ThreePoint,
            ArcMode::Tangent => ShapeWorkflow::TangentArc,
        },
        ShapeKind::Rect => match d.rect_mode {
            RectMode::Corner | RectMode::Center => ShapeWorkflow::TwoPoint,
            RectMode::ThreePoint => ShapeWorkflow::ThreePoint,
        },
        ShapeKind::Polygon | ShapeKind::Star | ShapeKind::Spiral => ShapeWorkflow::TwoPoint,
    }
}

/// Transition a Spiral from Stage 1 (center -> outer radius) into Stage 2 (interactive 3D height pull).
#[allow(clippy::too_many_arguments)]
fn enter_spiral_stage2(
    cx: &mut Cx,
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    shape: SketchShape,
    cur_pl: Option<SketchPlane>,
    cur_z: f64,
    end_uv: [f64; 2],
    end_pos: DVec2,
) -> InputResponse {
    let anchor_3d = match cur_pl {
        Some(pl) => pl.to_plate(end_uv, cur_z),
        None => [end_uv[0], end_uv[1], cur_z],
    };
    let px_per_mm = px_per_mm_at(state, rect, pane, cur_pl, anchor_3d);
    session::with(|s| {
        let init_h = s.sketch.spiral_height;
        s.sketch.anchor = None;
        s.sketch.shape_points.clear();
        s.sketch.snapped = None;
        s.sketch.spiral_stage2 = Some(SpiralHeightStage {
            base: SketchShape { height: init_h, ..shape },
            plane: cur_pl,
            z: cur_z,
            anchor_3d,
            start_screen: end_pos,
            px_per_mm,
            moved: false,
            height: init_h,
        });
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() }
}

/// Commit a completed parametric shape (closed or open, e.g. `ShapeKind::Arc`) into the active
/// sketch, select it immediately so its handles appear, and return to Select mode.
fn commit_shape(
    cx: &mut Cx,
    state: &AppState,
    shape: SketchShape,
    cur_pl: Option<SketchPlane>,
    cur_z: f64,
) -> InputResponse {
    let closed = shape.is_closed();
    let (points, smooth) = shape.outline();
    let instance = target(state);
    let name = next_spline_name(state, &instance);
    let k = (instance.clone(), name);
    session::with(|s| {
        if let Some(host) = s.sketch.draw_surface_target.take() {
            s.sketch.surface_hosts.insert(k.clone(), host);
        }
        clear_shape_progress(&mut s.sketch);
        s.sketch.sketch = Some(instance.clone());
        s.sketch.selected = vec![k.clone()];
        s.sketch.fills = if closed { vec![k] } else { Vec::new() };
        s.sketch.selected_regions.clear();
        s.sketch.selected_segments.clear();
        s.sketch.selected_end = None;
        s.sketch.picked = None;
        s.sketch.picked_points.clear();
        s.sketch.hover = None;
        s.sketch.snapped = None;
    });
    cx.action(PartAction::SketchAdd {
        instance,
        section: SketchSection {
            z: cur_z,
            points,
            smooth,
            closed,
            handles: Vec::new(),
            shape: Some(shape),
            text: None,
            plane: cur_pl,
        },
    });
    cx.set_cursor(MouseCursor::Crosshair);
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    InputResponse { cursor: Some(MouseCursor::Crosshair), ..InputResponse::consumed() }
}

/// The spline being drawn ended (closed or open) and written into the plate, into [`target`]'s
/// sketch (which it is then drawn into until another is picked), switching back to Select mode
/// with the arrow cursor; too few points say so.
fn end(cx: &mut Cx, state: &AppState, closed: bool) -> bool {
    let instance = target(state);
    let surf_host = session::with(|s| s.sketch.draw_surface_target.clone());
    let created = match session::with(|s| s.sketch.finish(closed)) {
        Some(section) => {
            let name = next_spline_name(state, &instance);
            let k = (instance.clone(), name);
            session::with(|s| {
                if let Some(host) = surf_host {
                    s.sketch.surface_hosts.insert(k.clone(), host);
                }
                s.sketch.sketch = Some(instance.clone());
                s.sketch.selected = vec![k.clone()];
                s.sketch.fills = if closed { vec![k] } else { Vec::new() };
                s.sketch.selected_end = None;
                s.sketch.picked = None;
                s.sketch.picked_points.clear();
                s.sketch.hover = None;
                s.sketch.snapped = None;
                s.sketch.hover_close = false;
            });
            cx.action(PartAction::SketchAdd { instance, section });
            cx.set_cursor(MouseCursor::Crosshair);
            true
        }
        None => {
            cx.action(ShellAction::NoticeError { view: NoticeView::Plate, text: TOO_FEW.into() });
            false
        }
    };
    // the plane rose: the tool's row shows its height (the Plate's body)
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    created
}

// ---- Interactive Offset Curve & Bridge Splines controllers + gizmos ----

/// Screen-space geometry for the interactive Offset Curve preview and drag handle.
#[derive(Clone, Debug)]
pub struct OffsetGizmoScreen {
    pub anchor: DVec2,
    pub knob: DVec2,
    pub distance: f64,
    pub dragging: bool,
    pub previews: Vec<SketchSection>,
}

/// Start interactive Offset Curve mode on the currently selected non-text spline(s).
/// True while interactive Edge Loop Cut mode (`Ctrl+R`) is active.
pub fn is_edge_loop_active() -> bool {
    session::with(|s| s.sketch.edge_loop_op.is_some())
}

fn edge_loop_hint(cuts: usize) -> String {
    let w = if cuts == 1 { "1 cut".to_string() } else { format!("{cuts} cuts") };
    format!("Edge loop ({w}): hover an edge · Scroll: cuts · MMB / LMB / Enter: execute · Esc: cancel")
}

/// Enter interactive Edge Loop Cut mode (`Ctrl+R`). Returns `false` if no cuttable sketch solid
/// exists on the plate or not in Design mode.
pub fn start_edge_loop_op(cx: &mut Cx, state: &AppState) -> bool {
    if !editing(state) {
        return false;
    }
    let has_target = state.plate.sketch_solids.iter().any(|(_, _, m)| {
        matches!(
            m,
            SketchMake::Extrude { .. }
                | SketchMake::ExtrudeRegion { .. }
                | SketchMake::Loft { .. }
                | SketchMake::Wall { .. }
        )
    });
    if !has_target {
        cx.action(ShellAction::NoticeError {
            view: NoticeView::Plate,
            text: "Edge loop cut works on extruded, lofted, or wall sketch solids.".into(),
        });
        return false;
    }
    edit(cx, |d| {
        d.points.clear();
        d.anchor = None;
        d.change = None;
        d.lift = None;
        d.grip = None;
        d.hover_widget = None;
        d.offset_op = None;
        d.bridge_op = None;
        d.project_pick = false;
        d.project_hover = None;
        d.slice_pick = false;
        d.slice_hover = None;
        d.sweep_pick = None;
        d.sweep_hover = None;
        d.edge_loop_op = Some(super::edge_loop::EdgeLoopOp::default());
    });
    session::with(|s| s.hint = edge_loop_hint(1));
    if state.tool != Tool::Select {
        cx.action(ShellAction::SetTool(Tool::Select));
    }
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    true
}

/// Cancel interactive Edge Loop Cut mode cleanly.
pub fn cancel_edge_loop_op(cx: &mut Cx) {
    let had = session::with(|s| {
        let was = s.sketch.edge_loop_op.take().is_some();
        if was {
            s.hint.clear();
        }
        was
    });
    if had {
        cx.set_cursor(MouseCursor::Default);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
}

/// Adjust the active edge-loop cut count by `delta` (`+1` / `-1`), clamped to `1..=MAX_CUTS`.
pub fn step_edge_loop_cuts(cx: &mut Cx, delta: isize) {
    let updated = session::with(|s| {
        let op = s.sketch.edge_loop_op.as_mut()?;
        let next = (op.cuts as isize + delta).clamp(1, super::edge_loop::MAX_CUTS as isize) as usize;
        if next != op.cuts {
            op.cuts = next;
            s.hint = edge_loop_hint(next);
            Some(next)
        } else {
            None
        }
    });
    if updated.is_some() {
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    }
}

/// Execute the currently ghosted edge-loop cut via `PartAction::SketchEdgeLoopCut` and exit mode.
pub fn commit_edge_loop_op(cx: &mut Cx, _state: &AppState) -> bool {
    let taken = session::with(|s| {
        let op = s.sketch.edge_loop_op.as_ref()?;
        let target = op.hover.clone()?;
        let cuts = op.cuts.clamp(1, super::edge_loop::MAX_CUTS);
        s.sketch.edge_loop_op = None;
        s.hint.clear();
        Some((target, cuts))
    });
    let Some((target, cuts)) = taken else {
        return false;
    };
    cx.set_cursor(MouseCursor::Default);
    cx.action(PartAction::SketchEdgeLoopCut {
        instance: target.instance,
        name: target.solid,
        axis: target.axis,
        cuts,
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    true
}

/// Screen-space geometry for the interactive Face Inset preview (`I` on selected face).
#[derive(Clone, Debug)]
pub struct FaceInsetGizmoScreen {
    pub anchor: DVec2,
    pub knob: DVec2,
    pub inset: f64,
    pub typed: String,
    pub previews: Vec<(SketchSection, String, [f64; 3], bool)>,
}

/// True while interactive Face Inset mode (`I`) is active.
pub fn is_face_inset_active() -> bool {
    session::with(|s| s.sketch.face_inset_op.is_some())
}

pub fn face_inset_allows_signed() -> bool {
    session::with(|s| s.sketch.face_inset_op.as_ref().is_some_and(|op| op.allow_signed))
}

pub fn face_inset_has_typed() -> bool {
    session::with(|s| s.sketch.face_inset_op.as_ref().is_some_and(|op| !op.typed.is_empty()))
}

/// Enter interactive Inset mode (`I`) for the currently selected face(s), edge(s)/chain(s), or
/// sketch curve(s)/shape(s)/region(s).
pub fn start_face_inset_op(cx: &mut Cx, state: &AppState) -> bool {
    if !editing(state) {
        return false;
    }
    let has_pick_targets = state
        .picks
        .list
        .iter()
        .any(|p| matches!(p.kind.as_str(), "face" | "feature" | "edge" | "chain"));
    let selected_splines = selected_or_pending_inset(state);
    let has_curve_targets = selected_splines
        .iter()
        .any(|s| s.text.is_none() && s.points.len() >= 2)
        || !draft().selected_regions.is_empty();
    let mut faces = Vec::new();
    let mut open_edges = Vec::new();
    let mut curves = Vec::new();
    if (super::picks::active(state) && has_pick_targets) || (has_pick_targets && !has_curve_targets) {
        faces = super::face_inset::extract_selected_faces(state);
        let (edge_faces, edges) = super::face_inset::extract_selected_edges(state);
        faces.extend(edge_faces);
        open_edges = edges;
    } else if has_curve_targets {
        let (area_faces, single_curves) =
            super::face_inset::extract_selected_regions_and_curves(state, &selected_splines);
        faces.extend(area_faces);
        curves = single_curves;
    }
    if faces.is_empty() && open_edges.is_empty() && curves.is_empty() {
        cx.action(ShellAction::NoticeError {
            view: NoticeView::Plate,
            text: "Inset: select a face, edge, or curve first".into(),
        });
        return false;
    }
    let has_closed = !faces.is_empty() || curves.iter().any(|c| c.is_closed);
    let allow_signed = !has_closed;
    let max_inset = if has_closed {
        faces
            .iter()
            .map(|f| f.max_inset)
            .chain(curves.iter().filter(|c| c.is_closed).map(|c| c.max_inset))
            .fold(f64::MAX, f64::min)
            .max(0.1)
    } else {
        open_edges
            .iter()
            .map(|e| e.max_inset)
            .chain(curves.iter().map(|c| c.max_inset))
            .fold(f64::MAX, f64::min)
            .max(1.0)
    };
    let inset = if allow_signed {
        super::face_inset::default_inset_for(max_inset.min(25.0))
    } else {
        super::face_inset::default_inset_for(max_inset)
    };
    let hint = if allow_signed {
        "Inset / offset: move mouse or type mm (+/-), Click / Enter to apply, Esc to cancel"
    } else {
        "Inset: move mouse or type mm, Click / Enter to apply, Esc to cancel"
    };
    let pane = state.view.active_plate();
    session::with(|s| {
        let d = &mut s.sketch;
        d.offset_op = None;
        d.bridge_op = None;
        d.edge_loop_op = None;
        d.project_pick = false;
        d.project_hover = None;
        d.slice_pick = false;
        d.slice_hover = None;
        d.sweep_pick = None;
        d.sweep_hover = None;
        d.face_inset_op = Some(super::face_inset::FaceInsetOp {
            faces,
            open_edges,
            curves,
            inset,
            max_inset,
            allow_signed,
            drag_anchor: None,
            typed: String::new(),
            pane,
        });
        s.hint = hint.into();
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(part_gizmo), ids!(tab_viewport)]);
    true
}

/// Cancel interactive Face Inset mode without creating a curve.
pub fn cancel_face_inset_op(cx: &mut Cx) -> bool {
    let had = session::with(|s| {
        let was = s.sketch.face_inset_op.take().is_some();
        if was {
            s.hint.clear();
        }
        was
    });
    if had {
        cx.set_cursor(MouseCursor::Default);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(part_gizmo), ids!(tab_viewport)]);
    }
    had
}

fn clamp_inset_value(val: f64, max_inset: f64, allow_signed: bool) -> f64 {
    if allow_signed {
        let clamped = val.clamp(-max_inset, max_inset);
        if clamped.abs() < 0.1 {
            if val < 0.0 { -0.1 } else { 0.1 }
        } else {
            clamped
        }
    } else {
        val.clamp(0.1, max_inset)
    }
}

/// Step the active Face Inset distance by `delta_mm`.
pub fn step_face_inset(cx: &mut Cx, delta_mm: f64) {
    let changed = session::with(|s| {
        let Some(op) = s.sketch.face_inset_op.as_mut() else { return false };
        op.typed.clear();
        let next = clamp_inset_value(op.inset + delta_mm, op.max_inset, op.allow_signed);
        if (next - op.inset).abs() < 1e-6 {
            return false;
        }
        op.inset = next;
        true
    });
    if changed {
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    }
}

/// Append a numeric character (`'0'..='9'`, `'.'`, or leading `'-'` when signed) while Inset mode
/// is active.
pub fn face_inset_push_char(cx: &mut Cx, ch: char) -> bool {
    let handled = session::with(|s| {
        let Some(op) = s.sketch.face_inset_op.as_mut() else { return false };
        if ch == '-' {
            if !op.allow_signed || !op.typed.is_empty() {
                return false;
            }
            op.typed.push('-');
            return true;
        }
        if ch == '.' && op.typed.contains('.') {
            return true;
        }
        if op.typed.len() >= 10 {
            return true;
        }
        op.typed.push(ch);
        if let Ok(val) = op.typed.parse::<f64>() {
            if val.is_finite() && val.abs() >= 0.05 {
                op.inset = clamp_inset_value(val, op.max_inset, op.allow_signed);
            }
        }
        true
    });
    if handled {
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    }
    handled
}

/// Remove the last typed character while Face Inset mode is active.
pub fn face_inset_pop_char(cx: &mut Cx) -> bool {
    let handled = session::with(|s| {
        let Some(op) = s.sketch.face_inset_op.as_mut() else { return false };
        op.typed.pop();
        if let Ok(val) = op.typed.parse::<f64>() {
            if val.is_finite() && val.abs() >= 0.05 {
                op.inset = clamp_inset_value(val, op.max_inset, op.allow_signed);
            }
        }
        true
    });
    if handled {
        crate::ui::redraw(cx, &[ids!(tool_overlay)]);
    }
    handled
}

/// Commit the active Inset preview as editable curve(s) and auto-select them.
pub fn commit_face_inset_op(cx: &mut Cx, state: &AppState) -> bool {
    let Some(op) = session::with(|s| {
        let taken = s.sketch.face_inset_op.take();
        if taken.is_some() {
            s.hint.clear();
        }
        taken
    }) else {
        return false;
    };
    let instance = target(state);
    // Reserve consecutive free spline names matching `Sketch::free_name("spline")`.
    let pending_names: Vec<String> = session::with(|s| {
        s.sketch
            .pending_inset_splines
            .iter()
            .filter(|sp| sp.instance == instance)
            .map(|sp| sp.name.clone())
            .collect()
    });
    let mut used_names: std::collections::HashSet<String> = state
        .plate
        .sketches
        .iter()
        .filter(|s| s.instance == instance)
        .map(|s| s.name.clone())
        .chain(
            state
                .plate
                .sketch_solids
                .iter()
                .filter(|(i, _, _)| *i == instance)
                .map(|(_, s, _)| s.clone()),
        )
        .chain(pending_names)
        .collect();
    let mut alloc_name = || -> String {
        let n = (1..)
            .map(|i| format!("spline{i}"))
            .find(|n| !used_names.contains(n))
            .unwrap();
        used_names.insert(n.clone());
        n
    };

    // `(name, section, optional (host_object, proj_dir, needs_project))`
    let mut planned: Vec<(String, SketchSection, Option<(String, [f64; 3], bool)>)> = Vec::new();
    for face in &op.faces {
        for section in super::face_inset::face_inset_sections(face, op.inset) {
            let name = alloc_name();
            let dir = [-face.normal_plate[0], -face.normal_plate[1], -face.normal_plate[2]];
            let host = (!face.object.is_empty()).then(|| (face.object.clone(), dir, !face.planar));
            planned.push((name, section, host));
        }
    }
    for edge in &op.open_edges {
        if let Some(section) = super::face_inset::open_edge_inset_section(edge, op.inset) {
            let name = alloc_name();
            let dir = [-edge.normal_plate[0], -edge.normal_plate[1], -edge.normal_plate[2]];
            let host = (!edge.object.is_empty()).then(|| (edge.object.clone(), dir, !edge.planar));
            planned.push((name, section, host));
        }
    }
    for curve in &op.curves {
        if let Some(section) = super::face_inset::curve_inset_section(curve, op.inset) {
            let name = alloc_name();
            let host = curve
                .spline
                .project
                .as_ref()
                .map(|p| (p.target.clone(), p.dir, true));
            planned.push((name, section, host));
        }
    }
    if planned.is_empty() {
        cx.action(ShellAction::NoticeError {
            view: NoticeView::Plate,
            text: "Inset distance collapses the boundary — try a smaller inset".into(),
        });
        cx.set_cursor(MouseCursor::Default);
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
        return false;
    }

    let mut new_keys: Vec<Key> = Vec::with_capacity(planned.len());
    let mut closed_keys: Vec<Key> = Vec::with_capacity(planned.len());
    let mut pending_splines: Vec<SketchSpline> = Vec::with_capacity(planned.len());
    for (name, section, host) in &planned {
        let k = (instance.clone(), name.clone());
        new_keys.push(k.clone());
        if section.closed && section.points.len() >= 3 {
            closed_keys.push(k.clone());
        }
        let project = host
            .as_ref()
            .filter(|(_, _, needs)| *needs)
            .map(|(target_obj, dir, _)| SketchProject {
                target: target_obj.clone(),
                dir: *dir,
            });
        pending_splines.push(SketchSpline {
            instance: instance.clone(),
            name: name.clone(),
            points: section.points.clone(),
            z: section.z,
            smooth: section.smooth,
            closed: section.closed,
            handles: section.handles.clone(),
            shape: section.shape,
            text: section.text.clone(),
            plane: section.plane,
            project,
        });
        if let Some((host_obj, _, _)) = host {
            let host_obj = host_obj.clone();
            session::with(|s| {
                s.sketch.surface_hosts.insert(k, host_obj);
            });
        }
    }
    session::with(|s| {
        s.sketch.sketch = Some(instance.clone());
        s.sketch.selected = new_keys.clone();
        s.sketch.inset_extrude_focus = !closed_keys.is_empty();
        s.sketch.fills = closed_keys;
        s.sketch.pending_inset_splines.retain(|ps| {
            !state
                .plate
                .sketches
                .iter()
                .any(|existing| existing.instance == ps.instance && existing.name == ps.name)
                && !pending_splines
                    .iter()
                    .any(|np| np.instance == ps.instance && np.name == ps.name)
        });
        s.sketch.pending_inset_splines.extend(pending_splines);
        s.sketch.selected_regions.clear();
        s.sketch.selected_segments.clear();
        s.sketch.selected_end = None;
        s.sketch.picked = None;
        s.sketch.picked_points.clear();
        s.sketch.hover = None;
        s.sketch.snapped = None;
    });

    if planned.len() == 1 && op.faces.len() == 1 && op.open_edges.is_empty() && op.curves.is_empty() && op.faces[0].planar && op.faces[0].cylinder.is_none() {
        let face = &op.faces[0];
        let anchor_mm = face.point_3d([
            face.anchor_2d[0] + face.inward_2d[0] * op.inset,
            face.anchor_2d[1] + face.inward_2d[1] * op.inset,
        ]);
        crate::tools::post_op::stage_gesture(crate::tools::post_op::GestureHint::FaceInset {
            instance: instance.clone(),
            face: face.clone(),
            inset: op.inset,
            max_inset: op.max_inset,
            anchor_mm,
            pane: op.pane,
        });
    } else if planned.len() == 1 && op.curves.len() == 1 && op.faces.is_empty() && op.open_edges.is_empty() {
        let c = &op.curves[0];
        let anchor_mm = c.point_3d(c.anchor_2d);
        crate::tools::post_op::stage_gesture(crate::tools::post_op::GestureHint::SketchOffset {
            instance: instance.clone(),
            base_splines: vec![c.spline.clone()],
            dist: op.inset * c.offset_sign,
            anchor_mm,
            pane: op.pane,
        });
    }

    let mut sections: Vec<SketchSection> = Vec::with_capacity(planned.len());
    let mut projects: Vec<(String, [f64; 3], Vec<String>)> = Vec::new();
    for (name, section, host) in planned {
        sections.push(section);
        if let Some((host_obj, dir, true)) = host {
            if let Some((_, _, names)) = projects.iter_mut().find(|(t, d, _)| *t == host_obj && *d == dir) {
                names.push(name);
            } else {
                projects.push((host_obj, dir, vec![name]));
            }
        }
    }
    if sections.len() == 1 {
        cx.action(PartAction::SketchAdd {
            instance: instance.clone(),
            section: sections.pop().unwrap(),
        });
    } else {
        cx.action(PartAction::SketchAddMany {
            instance: instance.clone(),
            sections,
        });
    }
    for (target_obj, dir, splines) in projects {
        cx.action(PartAction::SketchProject {
            instance: instance.clone(),
            splines,
            target: target_obj,
            dir,
        });
    }
    // Use `SelectSet(Vec::new())` (not `ClearSelection`) to clear 3D part selection while keeping
    // the freshly created inset area selected so the user can immediately trigger a follow-up inset.
    cx.action(ShellAction::SelectSet(Vec::new()));
    cx.action(crate::tools::picks::PickAction::Clear);
    cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
    cx.action(ShellAction::SetTool(Tool::Select));
    cx.set_cursor(MouseCursor::Default);
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(part_gizmo), ids!(tab_viewport)]);
    true
}

pub fn face_inset_gizmo_screen(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    d: &SketchDraft,
) -> Option<FaceInsetGizmoScreen> {
    let op = d.face_inset_op.as_ref()?;
    let (anchor, knob) = if let Some(first) = op.faces.first() {
        if let Some(cyl) = &first.cylinder {
            let a = screen_3d(state, rect, pane, cyl.anchor_plate)?;
            let tip_3d = [
                cyl.anchor_plate[0] + cyl.axis[0] * op.inset,
                cyl.anchor_plate[1] + cyl.axis[1] * op.inset,
                cyl.anchor_plate[2] + cyl.axis[2] * op.inset,
            ];
            let k = screen_3d(state, rect, pane, tip_3d)?;
            (a, k)
        } else {
            let a = screen_on(state, rect, pane, first.plane, first.anchor_2d, first.z)?;
            let tip_2d = [
                first.anchor_2d[0] + first.inward_2d[0] * op.inset,
                first.anchor_2d[1] + first.inward_2d[1] * op.inset,
            ];
            let k = screen_on(state, rect, pane, first.plane, tip_2d, first.z)?;
            (a, k)
        }
    } else if let Some(first) = op.curves.first() {
        let a = screen_on(state, rect, pane, first.spline.plane, first.anchor_2d, first.spline.z)?;
        let tip_2d = [
            first.anchor_2d[0] + first.inward_2d[0] * op.inset,
            first.anchor_2d[1] + first.inward_2d[1] * op.inset,
        ];
        let k = screen_on(state, rect, pane, first.spline.plane, tip_2d, first.spline.z)?;
        (a, k)
    } else if let Some(first) = op.open_edges.first() {
        let a = screen_on(state, rect, pane, first.plane, first.anchor_2d, first.z)?;
        let tip_2d = [
            first.anchor_2d[0] + first.inward_2d[0] * op.inset,
            first.anchor_2d[1] + first.inward_2d[1] * op.inset,
        ];
        let k = screen_on(state, rect, pane, first.plane, tip_2d, first.z)?;
        (a, k)
    } else {
        return None;
    };
    let mut previews = Vec::new();
    for face in &op.faces {
        for sec in super::face_inset::face_inset_sections(face, op.inset) {
            previews.push((sec, face.object.clone(), face.normal_plate, face.planar));
        }
    }
    for edge in &op.open_edges {
        if let Some(sec) = super::face_inset::open_edge_inset_section(edge, op.inset) {
            previews.push((sec, edge.object.clone(), edge.normal_plate, edge.planar));
        }
    }
    for curve in &op.curves {
        if let Some(sec) = super::face_inset::curve_inset_section(curve, op.inset) {
            let (host, norm, planar) = match &curve.spline.project {
                Some(p) => (p.target.clone(), [-p.dir[0], -p.dir[1], -p.dir[2]], false),
                None => (String::new(), [0.0, 0.0, 1.0], true),
            };
            previews.push((sec, host, norm, planar));
        }
    }
    Some(FaceInsetGizmoScreen {
        anchor,
        knob,
        inset: op.inset,
        typed: op.typed.clone(),
        previews,
    })
}

pub fn start_offset_op(cx: &mut Cx, state: &AppState) -> bool {
    let sel: Vec<&SketchSpline> = selected(state).into_iter().filter(|s| s.text.is_none() && s.points.len() >= 2).collect();
    let Some(first) = sel.first() else {
        cx.action(ShellAction::NoticeError {
            view: NoticeView::Plate,
            text: "Offset: select one or more curves or shapes first".into(),
        });
        return false;
    };
    let Some((anchor_2d, normal_2d)) = super::curve_ops::offset_gizmo_anchor(first) else {
        return false;
    };
    let keys: Vec<Key> = sel.iter().map(|s| key(s)).collect();
    let plane = first.plane;
    let z = first.z;
    edit(cx, |d| {
        d.bridge_op = None;
        d.project_pick = false;
        d.slice_pick = false;
        d.sweep_pick = None;
        d.sweep_hover = None;
        d.offset_op = Some(super::curve_ops::OffsetOp {
            keys,
            distance: 5.0,
            dragging: false,
            anchor_2d,
            normal_2d,
            plane,
            z,
        });
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    true
}

pub fn set_offset_distance(cx: &mut Cx, distance: f64) {
    let dist = distance.clamp(-200.0, 200.0);
    edit(cx, |d| {
        if let Some(o) = &mut d.offset_op {
            o.distance = dist;
        }
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

pub fn is_offset_active() -> bool {
    session::with(|s| s.sketch.offset_op.is_some())
}

pub fn cancel_offset_op(cx: &mut Cx) -> bool {
    let had = session::with(|s| s.sketch.offset_op.take().is_some());
    if had {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    had
}

pub fn commit_offset_op(cx: &mut Cx, state: &AppState) -> bool {
    let Some(op) = session::with(|s| s.sketch.offset_op.take()) else {
        return false;
    };
    let mut added = 0usize;
    let anchor_mm = match op.plane {
        Some(pl) => pl.to_plate(op.anchor_2d, op.z),
        None => [op.anchor_2d[0], op.anchor_2d[1], op.z],
    };
    let pane = state.view.active_plate();
    let single = op.keys.len() == 1;
    let mut by_inst: Vec<(String, Vec<SketchSection>)> = Vec::new();
    let mut single_base: Option<SketchSpline> = None;
    for k in &op.keys {
        let Some(s) = find(state, k) else { continue };
        if let Some(section) = super::curve_ops::offset_spline(s, op.distance) {
            if single {
                single_base = Some(s.clone());
            }
            match by_inst.iter_mut().find(|(inst, _)| *inst == s.instance) {
                Some((_, list)) => list.push(section),
                None => by_inst.push((s.instance.clone(), vec![section])),
            }
            added += 1;
        }
    }
    if single && added == 1 {
        if let Some(base) = single_base {
            crate::tools::post_op::stage_gesture(crate::tools::post_op::GestureHint::SketchOffset {
                instance: base.instance.clone(),
                base_splines: vec![base],
                dist: op.distance,
                anchor_mm,
                pane,
            });
        }
    }
    for (instance, mut sections) in by_inst {
        if sections.len() == 1 {
            cx.action(PartAction::SketchAdd {
                instance,
                section: sections.pop().unwrap(),
            });
        } else {
            cx.action(PartAction::SketchAddMany { instance, sections });
        }
    }
    if added == 0 {
        cx.action(ShellAction::NoticeError {
            view: NoticeView::Plate,
            text: "Offset distance collapses the curve — try a smaller or outward offset".into(),
        });
    }
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    added > 0
}

pub fn offset_gizmo_screen(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    d: &SketchDraft,
) -> Option<OffsetGizmoScreen> {
    let op = d.offset_op.as_ref()?;
    let anchor = screen_on(state, rect, pane, op.plane, op.anchor_2d, op.z)?;
    let tip_2d = [
        op.anchor_2d[0] + op.normal_2d[0] * op.distance,
        op.anchor_2d[1] + op.normal_2d[1] * op.distance,
    ];
    let knob = screen_on(state, rect, pane, op.plane, tip_2d, op.z)?;
    let previews: Vec<SketchSection> = op
        .keys
        .iter()
        .filter_map(|k| find(state, k))
        .filter_map(|s| super::curve_ops::offset_spline(s, op.distance))
        .collect();
    Some(OffsetGizmoScreen {
        anchor,
        knob,
        distance: op.distance,
        dragging: op.dragging,
        previews,
    })
}

/// Screen-space geometry for the interactive Bridge Splines preview and smoothness gizmo.
#[derive(Clone, Debug)]
pub struct BridgeGizmoScreen {
    pub preview: super::curve_ops::BridgePreview,
    pub smoothness: f64,
    pub dragging_handle: Option<u8>,
    pub a_sc: DVec2,
    pub b_sc: DVec2,
    pub c1_sc: DVec2,
    pub c2_sc: DVec2,
    pub mid_sc: DVec2,
    pub dir_sc: DVec2,
    pub track_start: DVec2,
    pub track_end: DVec2,
    pub knob_sc: DVec2,
}

/// Start interactive Bridge Splines mode on 2 selected open splines (or 1 open spline to bridge closed).
pub fn start_bridge_op(cx: &mut Cx, state: &AppState) -> bool {
    let open: Vec<&SketchSpline> = selected(state)
        .into_iter()
        .filter(|s| !s.closed && s.text.is_none() && s.points.len() >= 2)
        .collect();
    let (s1, s2, same) = match open.as_slice() {
        [a, b] => (*a, *b, false),
        [a] if a.points.len() >= 2 => (*a, *a, true),
        _ => {
            cx.action(ShellAction::NoticeError {
                view: NoticeView::Plate,
                text: "Bridge: select two open splines (Shift+click) or one open spline to bridge".into(),
            });
            return false;
        }
    };
    let pair_idx = if same {
        0
    } else {
        match super::curve_ops::best_bridge_pair(s1, s2) {
            Some(p) => p,
            None => {
                cx.action(ShellAction::NoticeError {
                    view: NoticeView::Plate,
                    text: "Bridge: selected splines must lie on the same plane".into(),
                });
                return false;
            }
        }
    };
    let op = super::curve_ops::BridgeOp {
        keys: [key(s1), key(s2)],
        pair_idx,
        smoothness: 1.0,
        join: true,
        dragging_handle: None,
        plane: s1.plane,
        z: s1.z,
    };
    if super::curve_ops::evaluate_bridge(s1, s2, &op).is_none() {
        cx.action(ShellAction::NoticeError {
            view: NoticeView::Plate,
            text: "Bridge: endpoints are already coincident".into(),
        });
        return false;
    }
    edit(cx, |d| {
        d.offset_op = None;
        d.project_pick = false;
        d.slice_pick = false;
        d.sweep_pick = None;
        d.sweep_hover = None;
        d.bridge_op = Some(op);
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    true
}

pub fn set_bridge_smoothness(cx: &mut Cx, smoothness: f64) {
    let sm = smoothness.clamp(0.0, 2.0);
    edit(cx, |d| {
        if let Some(b) = &mut d.bridge_op {
            b.smoothness = sm;
        }
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

pub fn swap_bridge_ends(cx: &mut Cx) {
    edit(cx, |d| {
        if let Some(b) = &mut d.bridge_op {
            if b.keys[0] != b.keys[1] {
                b.pair_idx = (b.pair_idx + 1) % 4;
            }
        }
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

pub fn set_bridge_join(cx: &mut Cx, join: bool) {
    edit(cx, |d| {
        if let Some(b) = &mut d.bridge_op {
            b.join = join;
        }
    });
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
}

pub fn is_bridge_active() -> bool {
    session::with(|s| s.sketch.bridge_op.is_some())
}

pub fn cancel_bridge_op(cx: &mut Cx) -> bool {
    let had = session::with(|s| s.sketch.bridge_op.take().is_some());
    if had {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
    had
}

pub fn commit_bridge_op(cx: &mut Cx, state: &AppState) -> bool {
    let Some(op) = session::with(|s| s.sketch.bridge_op.take()) else {
        return false;
    };
    let (Some(s1), Some(s2)) = (find(state, &op.keys[0]), find(state, &op.keys[1])) else {
        return false;
    };
    let Some(commit) = super::curve_ops::build_bridge_commit(s1, s2, &op) else {
        return false;
    };
    let pv = super::curve_ops::evaluate_bridge(s1, s2, &op);
    let anchor_mm = pv
        .map(|p| match p.plane {
            Some(pl) => pl.to_plate(p.mid, p.z),
            None => [p.mid[0], p.mid[1], p.z],
        })
        .unwrap_or([0.0, 0.0, s1.z]);
    let pane = state.view.active_plate();
    match commit {
        super::curve_ops::BridgeCommit::Join { primary, remove } => {
            let keep_key = key(&primary);
            let closed = primary.closed;
            crate::tools::post_op::stage_gesture(crate::tools::post_op::GestureHint::SketchBridge {
                instance: primary.instance.clone(),
                spline_a: s1.clone(),
                spline_b: s2.clone(),
                op: op.clone(),
                anchor_mm,
                pane,
            });
            cx.action(PartAction::SketchBridge { primary, remove });
            edit(cx, |d| {
                d.selected = vec![keep_key.clone()];
                d.fills = if closed { vec![keep_key] } else { Vec::new() };
                d.picked = None;
                d.picked_points.clear();
            });
        }
        super::curve_ops::BridgeCommit::Standalone { instance, section } => {
            crate::tools::post_op::stage_gesture(crate::tools::post_op::GestureHint::SketchBridge {
                instance: instance.clone(),
                spline_a: s1.clone(),
                spline_b: s2.clone(),
                op: op.clone(),
                anchor_mm,
                pane,
            });
            cx.action(PartAction::SketchAdd { instance, section });
        }
    }
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    true
}

pub fn bridge_gizmo_screen(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    d: &SketchDraft,
) -> Option<BridgeGizmoScreen> {
    let op = d.bridge_op.as_ref()?;
    let (s1, s2) = (find(state, &op.keys[0])?, find(state, &op.keys[1])?);
    let pv = super::curve_ops::evaluate_bridge(s1, s2, op)?;
    let a_sc = screen_on(state, rect, pane, pv.plane, pv.a, pv.z)?;
    let b_sc = screen_on(state, rect, pane, pv.plane, pv.b, pv.z)?;
    let c1_sc = screen_on(state, rect, pane, pv.plane, pv.c1, pv.z).unwrap_or(a_sc);
    let c2_sc = screen_on(state, rect, pane, pv.plane, pv.c2, pv.z).unwrap_or(b_sc);
    let mid_sc = screen_on(state, rect, pane, pv.plane, pv.mid, pv.z)?;
    let n_tip = [pv.mid[0] + pv.normal[0] * 10.0, pv.mid[1] + pv.normal[1] * 10.0];
    let dir_sc = screen_on(state, rect, pane, pv.plane, n_tip, pv.z)
        .map(|t| {
            let v = t - mid_sc;
            let l = v.length();
            if l > 1e-4 { v / l } else { dvec2(0.0, -1.0) }
        })
        .unwrap_or(dvec2(0.0, -1.0));
    let track_start = mid_sc + dir_sc * 20.0;
    let track_end = mid_sc + dir_sc * 96.0;
    let knob_sc = mid_sc + dir_sc * (20.0 + op.smoothness.clamp(0.0, 2.0) * 38.0);
    Some(BridgeGizmoScreen {
        preview: pv,
        smoothness: op.smoothness,
        dragging_handle: op.dragging_handle,
        a_sc,
        b_sc,
        c1_sc,
        c2_sc,
        mid_sc,
        dir_sc,
        track_start,
        track_end,
        knob_sc,
    })
}

fn bridge_gizmo_hit(g: &BridgeGizmoScreen, pos: DVec2) -> Option<u8> {
    if (g.knob_sc - pos).length() <= TAPER_REACH + 4.0 {
        return Some(0);
    }
    if g.smoothness >= 0.05 && (g.c1_sc - pos).length() <= REACH + 3.0 {
        return Some(1);
    }
    if g.smoothness >= 0.05 && (g.c2_sc - pos).length() <= REACH + 3.0 {
        return Some(2);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(at: f64, half: f64) -> Vec<[f64; 2]> {
        vec![[at - half, at - half], [at + half, at - half], [at + half, at + half], [at - half, at + half]]
    }

    /// A spline closes with three points or more and ends open with two, raising the plane by
    /// the step.
    #[test]
    fn a_spline_ends_closed_or_open_and_raises_the_plane() {
        let mut d = SketchDraft::default();
        d.points = vec![[0.0, 0.0], [10.0, 0.0]];
        assert!(d.finish(true).is_none(), "two points close nothing");
        let open = d.finish(false).expect("two points end open");
        assert!(!open.closed && open.points.len() == 2 && d.z == STEP);
        d.points = square(100.0, 10.0);
        let s = d.finish(true).expect("four points close");
        assert_eq!((s.points.len(), s.z, s.closed, d.z), (4, STEP, true, 2.0 * STEP));
    }

    /// A rectangle drawn corner to corner spans them; its corner handle resizes it against the
    /// opposite corner, its rounding handle rounds it (never past half its short side); a star's
    /// inner handle stays inside its points; the shape reads back from its text.
    #[test]
    fn shapes_draw_grip_and_round_trip() {
        let rect = drawn_shape(ShapeKind::Rect, 4, [10.0, 20.0], [50.0, 40.0]).expect("a rectangle");
        assert_eq!((rect.center, rect.size), ([30.0, 30.0], [40.0, 20.0]));
        assert!(drawn_shape(ShapeKind::Circle, 0, [0.0, 0.0], [0.2, 0.0]).is_none(), "too small");
        let bigger = gripped(&rect, Grip::Corner(2), [60.0, 50.0]);
        assert_eq!((bigger.center, bigger.size), ([35.0, 35.0], [50.0, 30.0]), "against the opposite corner");
        let round = gripped(&rect, Grip::Rounding, [44.0, 40.0]);
        assert_eq!(round.corner, 6.0);
        assert_eq!(gripped(&rect, Grip::Rounding, [-90.0, 40.0]).corner, 10.0, "at most half the short side");
        let (points, smooth) = round.outline();
        assert!(!smooth && points.len() == 28 && points.iter().all(|p| (10.0..=50.0).contains(&p[0]) && (20.0..=40.0).contains(&p[1])));
        let star = drawn_shape(ShapeKind::Star, 5, [0.0, 0.0], [0.0, 10.0]).expect("a star");
        assert_eq!(gripped(&star, Grip::Inner, [0.0, 50.0]).size[1], 9.5, "the inner radius stays inside");
        assert_eq!(star.outline().0.len(), 10);
        let text = SketchShape { turn: 15.0, corner: 2.5, ..rect }.to_text();
        assert_eq!(SketchShape::from_text(&text), Some(SketchShape { turn: 15.0, corner: 2.5, ..rect }));
    }

    /// The drawn curve passes through every point: closed, back to the first; open, not.
    #[test]
    fn the_curve_passes_through_its_points_closed_or_open() {
        let pts = square(0.0, 5.0);
        let closed = curve(&pts, true, true, 8);
        assert_eq!(closed.len(), 33);
        for (i, p) in pts.iter().enumerate() {
            assert_eq!(closed[i * 8], *p);
        }
        assert_eq!(closed[32], pts[0]);
        let open = curve(&pts, true, false, 8);
        assert_eq!((open.len(), open[0], open[24]), (25, pts[0], pts[3]));
        assert_eq!(curve(&pts, false, false, 8), pts, "straight: its corners");
    }

    /// Dragging a bevel handle inward creates a fillet; dragging in the opposite direction
    /// (negative signed depth) switches ONLY that edge to a chamfer without affecting the other edge.
    #[test]
    fn bevel_drag_in_opposite_direction_creates_chamfer() {
        let base = SketchMake::Extrude { of: "spline1".into(), height: 20.0, top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false, taper: [1.0, 1.0], twist: 0.0 };
        let (v_fillet, ch_fillet) = bevel_from_signed(2.34, 8.0, false);
        assert_eq!((v_fillet, ch_fillet), (2.3, false));
        let top_filleted = with_bevel_style(&base, true, v_fillet, ch_fillet);
        assert!(matches!(top_filleted, SketchMake::Extrude { top, top_chamfer: false, bottom_chamfer: false, .. } if (top - 2.3).abs() < 1e-9));

        // Switching the bottom edge to a chamfer leaves the top edge's fillet untouched.
        let (v_chamfer, ch_chamfer) = bevel_from_signed(-1.76, 8.0, false);
        assert_eq!((v_chamfer, ch_chamfer), (1.8, true));
        let mixed = with_bevel_style(&top_filleted, false, v_chamfer, ch_chamfer);
        assert!(matches!(
            mixed,
            SketchMake::Extrude { top, bottom, top_chamfer: false, bottom_chamfer: true, .. }
                if (top - 2.3).abs() < 1e-9 && (bottom - 1.8).abs() < 1e-9
        ));

        // Flipping top to chamfer and bottom back to fillet stays independent too.
        let flipped = with_bevel_style(&with_bevel_style(&mixed, true, 3.0, true), false, 2.0, false);
        assert!(matches!(
            flipped,
            SketchMake::Extrude { top, bottom, top_chamfer: true, bottom_chamfer: false, .. }
                if (top - 3.0).abs() < 1e-9 && (bottom - 2.0).abs() < 1e-9
        ));

        // Clamps to max_depth on either side and preserves style at 0 mm.
        assert_eq!(bevel_from_signed(-25.0, 6.0, false), (6.0, true));
        assert_eq!(bevel_from_signed(0.0, 6.0, true), (0.0, true));
    }

    /// Selecting a 3D sketch extrusion directly produces the exact same on-canvas handles
    /// (height arrow, taper double-arrow, and bidirectional bevel/chamfer diamonds + hover)
    /// as selecting its original 2D shape, while yielding to non-edit gizmos, pick commands,
    /// and unrelated child feature focus.
    #[test]
    fn selecting_3d_extrusion_unifies_handles_with_shape_selection() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.ui.gizmo = GizmoMode::Shape;
        state.tool = Tool::Select;
        let spline = SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            points: square(100.0, 20.0),
            z: 0.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        let make = SketchMake::Extrude { of: "spline1".into(), height: 40.0, top: 6.0, bottom: 4.0, top_chamfer: false, bottom_chamfer: true, taper: [0.85, 0.85], twist: 0.0 };
        state.plate.sketches.push(spline);
        state.plate.sketch_solids.push(("sketch1".into(), "extrude1".into(), make));
        state.plate.parts.push(PlatePart {
            element: Some(ElementId(1)),
            object: "sketch1/extrude1".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            ..Default::default()
        });
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;

        // 1. Original 2D shape selected.
        let mut shape_draft = SketchDraft::default();
        shape_draft.selected.push(("sketch1".into(), "spline1".into()));
        let arrow_shape = lift_arrow(&state, rect, pane, &shape_draft).expect("height arrow on shape selection");
        let taper_shape = taper_knob(&state, rect, pane, &shape_draft).expect("taper arrow on shape selection");
        let bevels_shape = bevel_knobs(&state, rect, pane, &shape_draft);
        assert_eq!(bevels_shape.len(), 2);

        // 2. 3D object itself selected (no spline selected).
        let part_draft = SketchDraft::default();
        state.scene_state.select_only(ElementId(1));
        let arrow_part = lift_arrow(&state, rect, pane, &part_draft).expect("height arrow on 3D object selection");
        let taper_part = taper_knob(&state, rect, pane, &part_draft).expect("taper arrow on 3D object selection");
        let bevels_part = bevel_knobs(&state, rect, pane, &part_draft);
        assert_eq!(bevels_part.len(), 2);
        assert!((arrow_part.0 - arrow_shape.0).length() < 1e-6 && (arrow_part.1 - arrow_shape.1).length() < 1e-6);
        assert!((taper_part.at - taper_shape.at).length() < 1e-6);
        for (a, b) in bevels_part.iter().zip(&bevels_shape) {
            assert!((a.at - b.at).length() < 1e-6 && a.is_top == b.is_top && (a.value - b.value).abs() < 1e-6);
        }

        // Hover works identically on 3D object selection even though d.selected is empty.
        assert!(matches!(hover_at(&state, rect, pane, bevels_part[0].at, &part_draft), Some(HoverWidget::Bevel { is_top: true, .. })));
        assert!(matches!(hover_at(&state, rect, pane, taper_part.at, &part_draft), Some(HoverWidget::Taper { .. })));
        assert!(matches!(hover_at(&state, rect, pane, arrow_part.1, &part_draft), Some(HoverWidget::Height { fresh: false, .. })));

        // Still active in default Select (GizmoMode::Off) and when focusing the extrusion's own body.
        state.ui.gizmo = GizmoMode::Off;
        state.params.focus = Some("sketch1/extrude1_body".into());
        assert!(selected_part_extrusion(&state).is_some());

        // Yields when focusing an unrelated child feature or in Paint/Sculpt/Force/Move modes.
        state.params.focus = Some("sketch1/cut1".into());
        assert!(selected_part_extrusion(&state).is_none());
        state.params.focus = None;
        for mode in [GizmoMode::Paint, GizmoMode::Sculpt, GizmoMode::Force, GizmoMode::Move] {
            state.ui.gizmo = mode;
            assert!(selected_part_extrusion(&state).is_none(), "yields in {mode:?}");
        }
    }

    /// Basic shapes (circle, sharp/rounded/rotated rectangle, triangle, polygon, star) get the
    /// exact same extrusion, bevel/chamfer, taper, hover, and 2D parametric grip gizmos as
    /// splines — both when selecting the 2D shape (even without `d.fills`) and when selecting
    /// its extruded 3D object directly.
    #[test]
    fn basic_shapes_share_full_extrude_bevel_taper_and_grip_gizmos() {
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;

        let shapes = [
            ("circle", SketchShape { kind: ShapeKind::Circle, center: [100.0, 100.0], size: [20.0, 0.0], corner: 0.0, sides: 0, turn: 15.0, height: 0.0 }),
            ("rect_sharp", SketchShape { kind: ShapeKind::Rect, center: [100.0, 100.0], size: [40.0, 26.0], corner: 0.0, sides: 4, turn: 0.0, height: 0.0 }),
            ("rect_round", SketchShape { kind: ShapeKind::Rect, center: [100.0, 100.0], size: [40.0, 26.0], corner: 5.0, sides: 4, turn: 30.0, height: 0.0 }),
            ("triangle", SketchShape { kind: ShapeKind::Polygon, center: [100.0, 100.0], size: [22.0, 0.0], corner: 0.0, sides: 3, turn: 0.0, height: 0.0 }),
            ("hexagon", SketchShape { kind: ShapeKind::Polygon, center: [100.0, 100.0], size: [22.0, 0.0], corner: 0.0, sides: 6, turn: 0.0, height: 0.0 }),
            ("star", SketchShape { kind: ShapeKind::Star, center: [100.0, 100.0], size: [24.0, 11.0], corner: 0.0, sides: 5, turn: 0.0, height: 0.0 }),
        ];

        for (label, sh) in shapes {
            let mut state = AppState::default();
            state.ui.enter(Workspace::Design);
            state.ui.gizmo = GizmoMode::Off;
            state.tool = Tool::Sketch;

            let (points, smooth) = sh.outline();
            let spline = SketchSpline {
                instance: "sketch1".into(),
                name: "spline1".into(),
                points,
                z: 0.0,
                smooth,
                closed: true,
                handles: Vec::new(),
                shape: Some(sh),
                text: None,
                plane: None,
                project: None,
            };
            state.plate.sketches.push(spline.clone());

            // 1. Unextruded basic shape selected (even with empty `fills` and active shape tool):
            // push-up extrude arrow and 2D grips are both live and hoverable.
            let mut draft = SketchDraft { shape: Some(sh.kind), ..Default::default() };
            draft.selected.push(("sketch1".into(), "spline1".into()));
            let fresh = lift_arrow(&state, rect, pane, &draft)
                .unwrap_or_else(|| panic!("{label}: fresh extrude arrow must appear"));
            state.ui.gizmo_handles.extrude = true;
            assert!(
                matches!(hover_at(&state, rect, pane, fresh.1, &draft), Some(HoverWidget::Height { fresh: true, .. })),
                "{label}: hovering push-up arrow in sketch mode must work"
            );
            let first_grip = grips(&sh)[0];
            let grip_pos = screen(&state, rect, pane, first_grip.1, 0.0).unwrap();
            assert!(
                matches!(hover_at(&state, rect, pane, grip_pos, &draft), Some(HoverWidget::ShapeGrip { grip, .. }) if grip == first_grip.0),
                "{label}: hovering 2D shape grip in sketch mode must work"
            );

            // 2. After extrusion: 2D shape selection and 3D object selection expose identical
            // height, taper, top/bottom bevel/chamfer handles AND 2D parametric shape grips.
            state.tool = Tool::Select;
            let make = SketchMake::Extrude { of: "spline1".into(), height: 30.0, top: 3.0, bottom: 2.0, top_chamfer: false, bottom_chamfer: true, taper: [0.8, 0.8], twist: 0.0 };
            state.plate.sketch_solids.push(("sketch1".into(), "extrude1".into(), make));
            state.plate.parts.push(PlatePart {
                element: Some(ElementId(1)),
                object: "sketch1/extrude1".into(),
                script: "sketch1".into(),
                name: "extrude1".into(),
                ..Default::default()
            });
            state.scene_state.select_only(ElementId(1));

            let arrow_2d = lift_arrow(&state, rect, pane, &draft).unwrap();
            let taper_2d = taper_knob(&state, rect, pane, &draft).unwrap();
            let bevels_2d = bevel_knobs(&state, rect, pane, &draft);
            assert_eq!(bevels_2d.len(), 2, "{label}: top and bottom bevel knobs");
            assert!(!bevels_2d[0].chamfer && bevels_2d[1].chamfer, "{label}: top fillet and bottom chamfer must remain independent");

            let part_draft = SketchDraft::default();
            let arrow_3d = lift_arrow(&state, rect, pane, &part_draft).unwrap();
            let taper_3d = taper_knob(&state, rect, pane, &part_draft).unwrap();
            let bevels_3d = bevel_knobs(&state, rect, pane, &part_draft);
            assert_eq!(bevels_3d.len(), 2, "{label}: top and bottom bevel knobs on 3D pick");
            assert!((arrow_3d.0 - arrow_2d.0).length() < 1e-6 && (arrow_3d.1 - arrow_2d.1).length() < 1e-6);
            assert!((taper_3d.at - taper_2d.at).length() < 1e-6);
            for (a, b) in bevels_3d.iter().zip(&bevels_2d) {
                assert!((a.at - b.at).length() < 1e-6 && a.is_top == b.is_top);
            }
            assert!(
                matches!(hover_at(&state, rect, pane, bevels_3d[0].at, &part_draft), Some(HoverWidget::Bevel { is_top: true, .. })),
                "{label}: top bevel hover on 3D object"
            );
            assert!(
                matches!(hover_at(&state, rect, pane, taper_3d.at, &part_draft), Some(HoverWidget::Taper { .. })),
                "{label}: taper hover on 3D object"
            );
            assert!(
                grips(&sh).into_iter().any(|(want, p)| {
                    screen(&state, rect, pane, p, 0.0).is_some_and(|gp| {
                        matches!(hover_at(&state, rect, pane, gp, &part_draft), Some(HoverWidget::ShapeGrip { grip, .. }) if grip == want)
                    })
                }),
                "{label}: 2D shape grip hover on 3D object"
            );
            assert_eq!(next_spline_name(&state, "sketch1"), "spline2");
        }

        // Circle's radius grip sits at +Y (disjoint from +X taper and -X bevel axes) and its
        // reach matches exact radius regardless of rotation.
        let circle_sh = SketchShape { kind: ShapeKind::Circle, center: [100.0, 80.0], size: [20.0, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 };
        let circle_grips = grips(&circle_sh);
        assert_eq!(circle_grips.len(), 1);
        assert!((circle_grips[0].1[0] - 100.0).abs() < 1e-9 && (circle_grips[0].1[1] - 100.0).abs() < 1e-9);
        let (pts, smooth) = SketchShape { turn: 15.0, ..circle_sh }.outline();
        let circle_sp = SketchSpline { instance: "s".into(), name: "c".into(), points: pts, z: 0.0, smooth, closed: true, handles: Vec::new(), shape: Some(SketchShape { turn: 15.0, ..circle_sh }), text: None, plane: None, project: None };
        let c = centre(&circle_sp.points);
        assert!((x_reach_on_outline(&circle_sp, c, 1.0) - 20.0).abs() < 1e-9);
        assert!((x_reach_on_outline(&circle_sp, c, -1.0) - 20.0).abs() < 1e-9);

        // Triangle wall intersection sits on the actual slanted wall (~0.5 * half-base at y = c[1])
        // rather than floating out at the bottom corner's X.
        let tri_sh = SketchShape { kind: ShapeKind::Polygon, center: [100.0, 80.0], size: [20.0, 0.0], corner: 0.0, sides: 3, turn: 0.0, height: 0.0 };
        let (tpts, tsmooth) = tri_sh.outline();
        let tri_sp = SketchSpline { instance: "s".into(), name: "t".into(), points: tpts, z: 0.0, smooth: tsmooth, closed: true, handles: Vec::new(), shape: Some(tri_sh), text: None, plane: None, project: None };
        let tc = centre(&tri_sp.points);
        let expected_tri_reach = 20.0 * 30.0f64.to_radians().cos() * 0.5;
        assert!((x_reach_on_outline(&tri_sp, tc, 1.0) - expected_tri_reach).abs() < 0.05);
        assert!((x_reach_on_outline(&tri_sp, tc, -1.0) - expected_tri_reach).abs() < 0.05);

        // Top bevel limit narrows with taper so narrowed tapered tops cannot exceed valid bevel depth.
        assert!(bevel_most(&circle_sp, 50.0, true, [0.4, 0.4]) < bevel_most(&circle_sp, 50.0, false, [0.4, 0.4]));
        assert!((bevel_most(&circle_sp, 50.0, true, [0.4, 0.4]) - 40.0 * 0.4 * 0.4).abs() < 0.1);
    }

    #[test]
    fn design_view_allows_moving_sketch_below_zero_while_plate_view_clamps() {
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) };
        let sh = SketchShape { kind: ShapeKind::Circle, center: [100.0, 80.0], size: [20.0, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 };
        let (pts, smooth) = sh.outline();
        let sp = SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            points: pts,
            z: 0.0,
            smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(sh),
            text: None,
            plane: None,
            project: None,
        };
        state.plate.sketches = vec![sp.clone()];
        let k = ("sketch1".to_string(), "spline1".to_string());
        let drag_down = SketchDraft {
            selected: vec![k],
            change: Some(Change {
                kind: EditKind::Grab,
                points: false,
                held: true,
                axis: Some(Axis::Z),
                started: true,
                from: dvec2(400.0, 300.0),
                to: dvec2(400.0, 360.0), // +60 px along -Z when per_mm[2] is (0, -2) => -30 mm
                pivot: dvec2(400.0, 300.0),
                from_plane: [100.0, 80.0],
                to_plane: [100.0, 80.0],
                per_mm: [dvec2(2.0, 0.0), dvec2(0.0, 2.0), dvec2(0.0, -2.0)],
                base: vec![sp],
                shift: false,
                tilt: TiltState::default(),
            }),
            ..Default::default()
        };

        // Design view (modeling = true): moving along Z may go below 0.
        state.ui.modeling = true;
        let design_moved = changed(&state, &drag_down);
        assert_eq!(design_moved.len(), 1);
        assert!((design_moved[0].z - (-30.0)).abs() < 1e-6, "Design view must allow Z < 0, got {}", design_moved[0].z);
        assert!(on_plane(&state, rect, dvec2(400.0, 300.0), -30.0, pane).is_some(), "on_plane works below Z = 0");

        // Print/Plate view (modeling = false): Z clamps to >= 0 on the bed.
        state.ui.modeling = false;
        let plate_moved = changed(&state, &drag_down);
        assert_eq!(plate_moved.len(), 1);
        assert_eq!(plate_moved[0].z, 0.0, "Print/Plate view must clamp Z >= 0");
    }

    #[test]
    fn overlapping_shapes_additive_region_segment_selection_and_3d_gizmos() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.ui.gizmo = GizmoMode::Off;
        state.tool = Tool::Select;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;

        let make_circle = |name: &str, cx: f64, cy: f64, r: f64| -> SketchSpline {
            let sh = SketchShape { kind: ShapeKind::Circle, center: [cx, cy], size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 };
            let (points, smooth) = sh.outline();
            SketchSpline { instance: "sketch1".into(), name: name.into(), points, z: 0.0, smooth, closed: true, handles: Vec::new(), shape: Some(sh), text: None, plane: None, project: None }
        };
        state.plate.sketches = vec![
            make_circle("spline1", 100.0, 100.0, 20.0),
            make_circle("spline2", 120.0, 100.0, 20.0),
        ];

        let arr = arrangement(&state);
        assert_eq!(arr.clusters.len(), 1);
        assert_eq!(arr.clusters[0].regions.len(), 3);
        assert_eq!(arr.clusters[0].segments.len(), 4);

        // Hit-testing each of the 3 distinct overlapping fills by screen coordinate.
        let p_left = screen(&state, rect, pane, [88.0, 100.0], 0.0).unwrap();
        let p_lens = screen(&state, rect, pane, [110.0, 100.0], 0.0).unwrap();
        let p_right = screen(&state, rect, pane, [132.0, 100.0], 0.0).unwrap();
        let r_left = region_at(&state, rect, pane, p_left, None, &arr).expect("left crescent fill").id;
        let r_lens = region_at(&state, rect, pane, p_lens, None, &arr).expect("center lens fill").id;
        let r_right = region_at(&state, rect, pane, p_right, None, &arr).expect("right crescent fill").id;
        assert_ne!(r_left, r_lens);
        assert_ne!(r_lens, r_right);
        assert_ne!(r_left, r_right);

        // Additive fill selection: 2 adjacent regions merge into 1 composed shape with a live push-up arrow.
        let mut draft = SketchDraft::default();
        draft.selected_regions = vec![r_left, r_lens];
        let comp = composed_selection(&state, &draft);
        assert_eq!(comp.composed_regions().len(), 1, "left + lens merges into 1 circle");
        let arrow = lift_arrow(&state, rect, pane, &draft).expect("push-up arrow on composed fill union");
        assert!(matches!(hover_at(&state, rect, pane, arrow.1, &draft), Some(HoverWidget::Height { fresh: true, .. })));

        // Additive disjoint fill selection: left + right (skipping lens) yields 2 independent composed regions.
        draft.selected_regions = vec![r_left, r_right];
        assert_eq!(composed_selection(&state, &draft).composed_regions().len(), 2);

        // Hit-testing individual arc segments & additive segment closure detection.
        let p_seg_left = screen(&state, rect, pane, [80.0, 100.0], 0.0).unwrap();
        let p_seg_right = screen(&state, rect, pane, [140.0, 100.0], 0.0).unwrap();
        let s_left = segment_at(&state, rect, pane, p_seg_left, None, &arr).expect("left outer arc").id;
        let s_right = segment_at(&state, rect, pane, p_seg_right, None, &arr).expect("right outer arc").id;
        assert_ne!(s_left, s_right);

        draft.selected_regions.clear();
        draft.selected_segments = vec![s_left];
        assert!(matches!(composed_selection(&state, &draft), ComposedSelection::SegmentsOpen { ref open_ends, .. } if open_ends.len() == 2));
        assert!(lift_arrow(&state, rect, pane, &draft).is_none(), "open segment chain cannot extrude yet");

        // Adding the closing arc closes the loop and enables the push-up extrusion arrow!
        draft.selected_segments.push(s_right);
        assert!(matches!(composed_selection(&state, &draft), ComposedSelection::SegmentsClosed { ref regions, .. } if regions.len() == 1));
        assert!(lift_arrow(&state, rect, pane, &draft).is_some(), "closed segment composition exposes push-up arrow");

        // An opaque 3D solid strictly in front of z = 0 causes region_at and segment_at to yield cleanly.
        let composed = composed_selection(&state, &draft).composed_regions()[0].clone();
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude1".into(),
            SketchMake::ExtrudeRegion {
                z: composed.z,
                outer: composed.outer.clone(),
                holes: composed.holes.clone(),
                height: 25.0,
                top: 2.0,
                bottom: 1.5,
                top_chamfer: false,
                bottom_chamfer: true,
                taper: [0.9, 0.9],
                twist: 0.0,
            },
        ));
        state.plate.parts.push(PlatePart {
            element: Some(ElementId(7)),
            object: "sketch1/extrude1".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            ..Default::default()
        });
        let hit_front_fill = RayHit {
            element: ElementId(7),
            batch: 0,
            triangle: 0,
            t: 0.1,
            point: vec3(0.110, 0.100, 0.025), // top of extruded solid at z = 25mm
            normal: vec3(0.0, 0.0, 1.0),
            bary: [0.0, 0.0],
        };
        let p_top_fill = screen(&state, rect, pane, [110.0, 100.0], 25.0).unwrap();
        assert!(region_at(&state, rect, pane, p_top_fill, Some(hit_front_fill), &arr).is_none(), "region_at yields to 3D solid in front");
        let hit_front_seg = RayHit {
            element: ElementId(7),
            batch: 0,
            triangle: 0,
            t: 0.1,
            point: vec3(0.080, 0.100, 0.025),
            normal: vec3(0.0, 0.0, 1.0),
            bary: [0.0, 0.0],
        };
        assert!(segment_at(&state, rect, pane, p_seg_left, Some(hit_front_seg), &arr).is_none(), "segment_at yields to 3D solid in front");

        // Selecting the extruded ExtrudeRegion 3D solid directly exposes unified height, taper, and independent bevels!
        let part_draft = SketchDraft::default();
        state.scene_state.select_only(ElementId(7));
        assert!(lift_arrow(&state, rect, pane, &part_draft).is_some(), "ExtrudeRegion 3D solid shows height arrow");
        assert!(taper_knob(&state, rect, pane, &part_draft).is_some(), "ExtrudeRegion 3D solid shows taper knob");
        let bevels = bevel_knobs(&state, rect, pane, &part_draft);
        assert_eq!(bevels.len(), 2);
        assert!(!bevels[0].chamfer && bevels[1].chamfer, "ExtrudeRegion preserves independent top fillet and bottom chamfer");
    }

    #[test]
    fn end_shape_overlay_taper_twist_gizmos_and_loft_bevels() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };

        let shape = SketchShape { kind: ShapeKind::Rect, center: [100.0, 100.0], size: [40.0, 26.0], corner: 0.0, sides: 4, turn: 0.0, height: 0.0 };
        let (points, smooth) = shape.outline();
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            z: 0.0,
            points,
            smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(shape),
            text: None,
            plane: None,
            project: None,
        });
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude1".into(),
            SketchMake::Extrude {
                of: "spline1".into(),
                height: 30.0,
                top: 3.0,
                bottom: 2.0,
                top_chamfer: false,
                bottom_chamfer: true,
                taper: [0.75, 0.75],
                twist: 35.0,
            },
        ));
        state.plate.parts.push(PlatePart {
            element: Some(ElementId(4)),
            object: "sketch1/extrude1".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            ..Default::default()
        });

        let mut shape_draft = SketchDraft::default();
        shape_draft.selected = vec![("sketch1".into(), "spline1".into())];
        shape_draft.fills = vec![("sketch1".into(), "spline1".into())];

        // 1. Both spline selection and 3D part selection show identical end shape overlay, rotated taper, and twist knob.
        let end_from_shape = end_shape_overlay(&state, rect, pane, &shape_draft).expect("end shape via base shape");
        let taper_from_shape = taper_knob(&state, rect, pane, &shape_draft).expect("taper knob via base shape");
        let twist_from_shape = twist_knob(&state, rect, pane, &shape_draft).expect("twist knob via base shape");

        let part_draft = SketchDraft::default();
        state.scene_state.select_only(ElementId(4));
        let end_from_part = end_shape_overlay(&state, rect, pane, &part_draft).expect("end shape via 3D part");
        let taper_from_part = taper_knob(&state, rect, pane, &part_draft).expect("taper knob via 3D part");
        let twist_from_part = twist_knob(&state, rect, pane, &part_draft).expect("twist knob via 3D part");

        assert_eq!(end_from_shape.loops.len(), 1);
        assert_eq!(end_from_part.loops.len(), 1);
        assert!((end_from_shape.top_z - 30.0).abs() < 1e-6);
        assert!((end_from_shape.taper[0] - 0.75).abs() < 1e-6 && (end_from_shape.taper[1] - 0.75).abs() < 1e-6);
        assert!((end_from_shape.twist - 35.0).abs() < 1e-6);
        assert!((taper_from_shape.at - taper_from_part.at).length() < 1e-6);
        assert!((twist_from_shape.at - twist_from_part.at).length() < 1e-6);
        assert!((taper_from_shape.twist - 35.0).abs() < 1e-6);
        assert!((twist_from_shape.twist - 35.0).abs() < 1e-6);
        assert!(twist_from_shape.ring.len() >= 40, "rotation ring has smooth screen polyline");
        assert!(matches!(hover_at(&state, rect, pane, twist_from_part.at, &part_draft), Some(HoverWidget::Twist { twist, .. }) if (twist - 35.0).abs() < 1e-6));
        assert!(matches!(hover_at(&state, rect, pane, taper_from_part.at, &part_draft), Some(HoverWidget::Taper { taper, .. }) if (taper[0] - 0.75).abs() < 1e-6 && (taper[1] - 0.75).abs() < 1e-6));
        assert_eq!(hover_cursor(HoverWidget::Twist { twist: 35.0, at: twist_from_part.at }), MouseCursor::Hand);

        // 2. Verify converted Loft exposes independent Top fillet and Bottom chamfer handles on both spline and 3D part selection.
        let top_pts: Vec<[f64; 2]> = state.plate.sketches[0].points.iter().map(|p| transform_2d(*p, [100.0, 100.0], 0.75, 35.0)).collect();
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "spline2".into(),
            z: 30.0,
            points: top_pts,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        });
        state.plate.sketch_solids[0].2 = SketchMake::Loft {
            of: vec!["spline1".into(), "spline2".into()],
            top: 3.0,
            bottom: 2.0,
            top_chamfer: false,
            bottom_chamfer: true,
            wall: None,
        };

        let mut top_spline_draft = SketchDraft::default();
        top_spline_draft.selected = vec![("sketch1".into(), "spline2".into())];
        top_spline_draft.fills = vec![("sketch1".into(), "spline2".into())];
        for d in [&top_spline_draft, &part_draft] {
            assert!(end_shape_overlay(&state, rect, pane, d).is_none(), "converted loft has real splines instead of virtual end overlay");
            assert!(twist_knob(&state, rect, pane, d).is_none());
            assert!(taper_knob(&state, rect, pane, d).is_none());
            let b = bevel_knobs(&state, rect, pane, d);
            assert_eq!(b.len(), 2, "converted loft keeps both top and bottom bevel handles");
            assert!(b[0].is_top && (b[0].value - 3.0).abs() < 1e-6 && !b[0].chamfer);
            assert!(!b[1].is_top && (b[1].value - 2.0).abs() < 1e-6 && b[1].chamfer);
        }
    }

    #[test]
    fn creating_shape_or_spline_switches_back_to_select_with_arrow_cursor() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Sketch;
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Rect), snap: false, ..Default::default() };
        });

        let p0 = screen(&state, rect, pane, [80.0, 80.0], 0.0).unwrap();
        let p1 = screen(&state, rect, pane, [120.0, 110.0], 0.0).unwrap();

        // 1. Draw a rectangle: PointerDown -> PointerMove -> PointerUp.
        let down = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p0, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        let mv = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: p1, delta: p1 - p0, mods: KeyModifiers::default(), buttons: 1 },
            hit: None,
        };
        let up = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p1, mods: KeyModifiers::default() },
            hit: None,
        };
        let down_resp = handle(&mut cx, &down, &state, pane).expect("rect down consumed");
        assert_eq!(down_resp.cursor, Some(MouseCursor::Crosshair));
        let mv_resp = handle(&mut cx, &mv, &state, pane).expect("rect drag consumed");
        assert_eq!(mv_resp.cursor, Some(MouseCursor::Crosshair));

        let mut up_resp = None;
        let actions = cx.capture_actions(|cx| {
            up_resp = handle(cx, &up, &state, pane);
        });
        let up_resp = up_resp.expect("rect up consumed");
        assert_eq!(up_resp.cursor, Some(MouseCursor::Crosshair), "shape creation keeps crosshair cursor");
        assert_eq!(cx.mouse_cursor(), MouseCursor::Crosshair, "cx cursor stays crosshair for continuous drawing");
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchAdd { .. }))), "SketchAdd emitted");
        assert!(!actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Select)))), "stays in drawing tool");
        assert_eq!(draft().selected, vec![("sketch1".to_string(), "spline1".to_string())], "new shape stays selected");

        // Apply ShellAction::SetTool(Tool::Select) and verify pointer hover keeps arrow cursor cleanly.
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        crate::tools::apply(&mut cx, &mut state, &ShellAction::SetTool(Tool::Select));
        assert_eq!(state.tool, Tool::Select);
        assert_eq!(cx.mouse_cursor(), MouseCursor::Default);
        assert_eq!(draft().selected, vec![("sketch1".to_string(), "spline1".to_string())], "SetTool(Select) keeps new shape selected");

        // 2. Finish a closed spline by clicking its first point: also returns to Select with arrow cursor.
        state.tool = Tool::Sketch;
        session::with(|s| {
            s.sketch = SketchDraft {
                shape: None,
                smooth: true,
                snap: false,
                points: vec![[80.0, 80.0], [120.0, 80.0], [100.0, 120.0]],
                ..Default::default()
            };
        });
        let close_click = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p0, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        let mut close_resp = None;
        let actions = cx.capture_actions(|cx| {
            close_resp = handle(cx, &close_click, &state, pane);
        });
        assert_eq!(close_resp.expect("spline close consumed").cursor, Some(MouseCursor::Crosshair));
        assert_eq!(cx.mouse_cursor(), MouseCursor::Crosshair);
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchAdd { .. }))));
        assert!(!actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Select)))));
    }

    #[test]
    fn polyline_and_spline_start_point_hover_highlights_and_closes() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };
        state.ui.enter(Workspace::Design);

        let p0 = screen(&state, rect, pane, [80.0, 80.0], 0.0).unwrap();
        let p_away = screen(&state, rect, pane, [150.0, 150.0], 0.0).unwrap();

        for smooth in [false, true] {
            state.tool = Tool::Sketch;

            session::with(|s| {
                s.sketch = SketchDraft {
                    shape: None,
                    smooth,
                    snap: false,
                    points: vec![[80.0, 80.0], [120.0, 80.0]],
                    ..Default::default()
                };
            });
            let hover_start = ViewportInput {
                rect,
                kind: ViewportInputKind::PointerMove { pos: p0 + dvec2(3.0, -2.0), delta: DVec2::default(), mods: KeyModifiers::default(), buttons: 0 },
                hit: None,
            };
            let resp2 = handle(&mut cx, &hover_start, &state, pane).expect("2-pt hover handled");
            assert_eq!(resp2.cursor, Some(MouseCursor::Crosshair));
            assert!(!draft().hover_close);

            session::with(|s| s.sketch.points.push([100.0, 120.0]));
            let hover_away = ViewportInput {
                rect,
                kind: ViewportInputKind::PointerMove { pos: p_away, delta: DVec2::default(), mods: KeyModifiers::default(), buttons: 0 },
                hit: None,
            };
            let resp_away = handle(&mut cx, &hover_away, &state, pane).expect("3-pt away hover");
            assert_eq!(resp_away.cursor, Some(MouseCursor::Crosshair));
            assert!(!draft().hover_close);

            let resp_close_hov = handle(&mut cx, &hover_start, &state, pane).expect("3-pt start hover");
            assert_eq!(resp_close_hov.cursor, Some(MouseCursor::Hand));
            let d = draft();
            assert!(d.hover_close);
            assert_eq!(d.hover, Some([80.0, 80.0]));
            assert!(close_hover_at(&state, rect, pane, p0 + dvec2(3.0, -2.0), &d).is_some());

            // Fast click (tap_count == 2) on start point still closes instead of ending open!
            let fast_close_click = ViewportInput {
                rect,
                kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p0 + dvec2(3.0, -2.0), mods: KeyModifiers::default(), tap_count: 2 },
                hit: None,
            };
            let mut close_resp = None;
            let actions = cx.capture_actions(|cx| {
                close_resp = handle(cx, &fast_close_click, &state, pane);
            });
            assert_eq!(close_resp.expect("close click consumed").cursor, Some(MouseCursor::Crosshair));
            assert!(!draft().hover_close);
            assert!(actions.iter().any(|a| matches!(
                a.downcast_ref::<PartAction>(),
                Some(PartAction::SketchAdd { section, .. }) if section.closed && section.smooth == smooth && section.points.len() == 3
            )));
            assert!(!actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Select)))));
        }

        // Closing an already-created open polyline via close_selected sets closed: true and activates fill.
        state.tool = Tool::Select;
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "poly1".into(),
            z: 0.0,
            points: vec![[60.0, 60.0], [100.0, 60.0], [100.0, 100.0], [60.0, 100.0]],
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        });
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![("sketch1".into(), "poly1".into())];
        });
        let mut did_close = false;
        let actions = cx.capture_actions(|cx| {
            did_close = close_selected(cx, &state);
        });
        assert!(did_close);
        assert!(actions.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchSet { splines, .. }) if splines.len() == 1 && splines[0].closed && !splines[0].smooth
        )));
        assert_eq!(draft().fills, vec![("sketch1".to_string(), "poly1".to_string())]);

        // Dragging endpoint vertex 3 of an open 4-point polyline onto vertex 0 sets hover_close and closes on changed().
        let v0_s = screen(&state, rect, pane, [60.0, 60.0], 0.0).unwrap();
        let v3_s = screen(&state, rect, pane, [60.0, 100.0], 0.0).unwrap();
        let base_sp = state.plate.sketches[0].clone();
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![("sketch1".into(), "poly1".into())];
            s.sketch.picked = Some(("sketch1".into(), "poly1".into()));
            s.sketch.picked_points = vec![3];
            s.sketch.change = Some(Change {
                kind: EditKind::Grab,
                points: true,
                held: true,
                axis: None,
                started: true,
                from: v3_s,
                to: v3_s,
                pivot: v3_s,
                from_plane: [60.0, 100.0],
                to_plane: [60.0, 100.0],
                per_mm: [DVec2::default(); 3],
                base: vec![base_sp],
                shift: false,
                tilt: TiltState::default(),
            });
        });
        let drag_to_start = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: v0_s, delta: v0_s - v3_s, mods: KeyModifiers::default(), buttons: 1 },
            hit: None,
        };
        assert!(handle(&mut cx, &drag_to_start, &state, pane).is_some());
        let d_drag = draft();
        assert!(d_drag.hover_close);
        assert!(drag_close_target(&state, rect, pane, &d_drag).is_some());
        let preview_splines = changed(&state, &d_drag);
        assert_eq!(preview_splines.len(), 1);
        assert!(preview_splines[0].closed && preview_splines[0].points.len() == 3);
    }

    #[test]
    fn clicking_extruded_3d_solid_yields_to_3d_selection_instead_of_selecting_base_shape() {
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Select;

        let shape = SketchShape { kind: ShapeKind::Circle, center: [100.0, 100.0], size: [20.0, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 };
        let (points, smooth) = shape.outline();
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            points,
            z: 0.0,
            smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(shape),
            text: None,
            plane: None,
            project: None,
        });
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude1".into(),
            SketchMake::Extrude {
                of: "spline1".into(),
                height: 25.0,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [1.0, 1.0],
                twist: 0.0,
            },
        ));
        state.plate.parts.push(PlatePart {
            element: Some(ElementId(9)),
            object: "sketch1/extrude1".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            ..Default::default()
        });
        session::with(|s| { s.sketch = SketchDraft::default(); });

        // Clicking on the extruded 3D cylinder (z = 25 mm, strictly in front of the z = 0 base circle)
        // must yield so normal 3D part selection selects `sketch1/extrude1` rather than `spline1`.
        let p_top = screen(&state, rect, pane, [100.0, 100.0], 25.0).unwrap();
        let hit_top = RayHit {
            element: ElementId(9),
            batch: 0,
            triangle: 0,
            t: 0.1,
            point: vec3(0.100, 0.100, 0.025),
            normal: vec3(0.0, 0.0, 1.0),
            bary: [0.0, 0.0],
        };
        assert!(fill_at(&state, rect, pane, p_top, Some(hit_top)).is_none(), "fill_at yields to 3D extrusion in front");
        assert!(spline_at(&state, rect, pane, p_top, Some(hit_top)).is_none(), "spline_at yields to 3D extrusion in front");
        let press_top = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p_top, mods: KeyModifiers::default(), tap_count: 1 },
            hit: Some(hit_top),
        };
        assert!(!owns_input(&state, &press_top, pane), "owns_input leaves 3D extrusion click to 3D part selection");

        // Once the extruded 3D solid is deleted, clicking the remaining 2D circle picks `spline1` again.
        state.plate.sketch_solids.clear();
        state.plate.parts.clear();
        let p_base = screen(&state, rect, pane, [100.0, 100.0], 0.0).unwrap();
        assert_eq!(fill_at(&state, rect, pane, p_base, None), Some(("sketch1".into(), "spline1".into())));
    }

    #[test]
    fn single_vertex_circle_widget_rotates_and_scale_handle_shifts_pointy_to_soft() {
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Select;

        let sp = SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            points: vec![[60.0, 60.0], [130.0, 80.0], [60.0, 110.0]],
            z: 0.0,
            smooth: true,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        state.plate.sketches = vec![sp.clone()];
        let k = ("sketch1".to_string(), "spline1".to_string());
        let mut d = SketchDraft {
            selected: vec![k.clone()],
            picked: Some(k.clone()),
            picked_points: vec![1],
            ..Default::default()
        };

        // 1. Single-vertex widget exposes VertexWidget (ring tick, Bezier tangents, radial scale track)
        //    and hover metadata / cursors for both ring rotation and vertex scaling.
        let w = widget(&state, rect, pane, &d).expect("single-vertex widget");
        let vw = w.vertex.expect("single-vertex metadata");
        assert!((vw.turn - 0.0).abs() < 1e-6);
        assert!((vw.scale - 1.0).abs() < 1e-6);
        assert!(vw.tangents.is_some(), "smooth vertex draws Bezier tangent whiskers");
        assert!(vw.ring_tick.is_some(), "vertex ring draws angle cue");
        assert!(vw.scale_track.is_some(), "vertex widget draws radial pointy-to-soft track");
        let sq = w.square.expect("vertex scale handle");
        let ring_pt = w.ring[18]; // 135 deg: clear of +X/+Y arms and 225 deg scale handle
        state.ui.gizmo_handles.rotate = true;
        state.ui.gizmo_handles.scale = true;
        let hov_ring = hover_at(&state, rect, pane, ring_pt, &d).expect("hover ring");
        assert!(matches!(hov_ring, HoverWidget::Widget { kind: EditKind::Turn, vertex: Some(_), .. }));
        assert_eq!(hover_cursor(hov_ring), MouseCursor::Hand);
        let hov_sq = hover_at(&state, rect, pane, sq, &d).expect("hover scale handle");
        assert!(matches!(hov_sq, HoverWidget::Widget { kind: EditKind::Scale, vertex: Some(_), .. }));
        assert_eq!(hover_cursor(hov_sq), MouseCursor::EwResize);

        // 2. Dragging the circle widget rotates the vertex's tangent and bends the sampled curve.
        let per = per_mm(&state, rect, pane, sp.points[1], 0.0).unwrap();
        let hand = (per[0].x * per[1].y - per[0].y * per[1].x).signum();
        let start_arm = dvec2(RING, 0.0);
        let rot_rad = 45.0_f64.to_radians() * hand;
        let end_arm = dvec2(RING * rot_rad.cos(), RING * rot_rad.sin());
        d.change = Some(Change {
            kind: EditKind::Turn,
            points: true,
            held: true,
            axis: None,
            started: true,
            from: w.at + start_arm,
            to: w.at + end_arm,
            pivot: w.at,
            from_plane: sp.points[1],
            to_plane: sp.points[1],
            per_mm: per,
            base: vec![sp.clone()],
            shift: false,
            tilt: TiltState::default(),
        });
        let turned = changed(&state, &d);
        assert_eq!(turned.len(), 1);
        assert_eq!(turned[0].points, sp.points, "rotating a single vertex keeps its position");
        assert_eq!(turned[0].handles.len(), 3);
        assert!((turned[0].handles[1][0] - 45.0).abs() < 1.0, "expected ~+45 deg turn, got {:?}", turned[0].handles[1]);
        assert!((turned[0].handles[1][1] - 1.0).abs() < 1e-6);
        let base_curve = curve_with_handles(&sp.points, &sp.handles, true, true, 12);
        let turned_curve = curve_with_handles(&turned[0].points, &turned[0].handles, true, true, 12);
        let max_diff = base_curve.iter().zip(&turned_curve).map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1])).fold(0.0, f64::max);
        assert!(max_diff > 2.0, "rotating vertex tangent must visibly deform spline (max_diff={max_diff})");

        // Shift snaps rotation to 15-degree increments.
        let rot_38 = 38.0_f64.to_radians() * hand;
        d.change.as_mut().unwrap().to = w.at + dvec2(RING * rot_38.cos(), RING * rot_38.sin());
        d.change.as_mut().unwrap().shift = true;
        let snapped_turn = changed(&state, &d);
        assert!((snapped_turn[0].handles[1][0] - 45.0).abs() < 1e-6, "Shift snaps 38 deg to 45 deg, got {}", snapped_turn[0].handles[1][0]);

        // 3. Dragging the scale handle inward makes the vertex pointy (0.0); dragging outward makes it soft (> 1.0),
        //    and dragging outward from pointy (0.0) smoothly recovers back to soft without getting stuck.
        let spoke = (sq - w.at).normalize();
        d.change = Some(Change {
            kind: EditKind::Scale,
            points: true,
            held: true,
            axis: None,
            started: true,
            from: sq,
            to: sq - spoke * 45.0, // drag inward past 0%
            pivot: w.at,
            from_plane: sp.points[1],
            to_plane: sp.points[1],
            per_mm: per,
            base: vec![sp.clone()],
            shift: false,
            tilt: TiltState::default(),
        });
        let pointy = changed(&state, &d);
        assert_eq!(pointy[0].handles[1][1], 0.0, "dragging inward reaches exact pointy (0.0)");
        let w_pointy = widget(&state, rect, pane, &d).expect("widget while pointy");
        assert!(w_pointy.vertex.unwrap().tangents.is_some(), "pointy vertex shows V-shaped chord tangent arms");
        let sq_pointy = w_pointy.square.unwrap();
        assert!((sq_pointy - w_pointy.at).length() < (sq - w.at).length(), "scale handle pulls inward toward vertex when pointy");

        // Recover smoothly from 0.0 back out to soft!
        state.plate.sketches = vec![pointy[0].clone()];
        d.change = Some(Change {
            kind: EditKind::Scale,
            points: true,
            held: true,
            axis: None,
            started: true,
            from: sq_pointy,
            to: sq_pointy + spoke * 60.0, // drag outward from pointy
            pivot: w.at,
            from_plane: sp.points[1],
            to_plane: sp.points[1],
            per_mm: per,
            base: vec![pointy[0].clone()],
            shift: false,
            tilt: TiltState::default(),
        });
        let soft = changed(&state, &d);
        assert!(soft[0].handles[1][1] > 1.2, "dragging outward from 0.0 recovers cleanly to soft (>1.2), got {}", soft[0].handles[1][1]);
        let w_soft = widget(&state, rect, pane, &d).expect("widget while soft");
        assert!(w_soft.vertex.unwrap().tangents.is_some(), "soft vertex restores Bezier tangent whiskers");
        assert!((w_soft.square.unwrap() - w_soft.at).length() > (sq - w.at).length(), "scale handle pushes outward past ring when extra soft");

        // 3b. Direct Bezier tangent handle dots are clickable, hoverable, yield 3D gizmos, and drag smoothly.
        state.plate.sketches = vec![sp.clone()];
        d.change = None;
        let w_tan = widget(&state, rect, pane, &d).expect("widget for tangent test");
        let (t_in, t_out) = w_tan.vertex.unwrap().tangents.expect("tangent handle dots");
        let hov_in = hover_at(&state, rect, pane, t_in, &d).expect("hover incoming tangent dot");
        assert!(matches!(hov_in, HoverWidget::Widget { kind: EditKind::Tangent { out: false }, vertex: Some(_), .. }));
        assert_eq!(hover_cursor(hov_in), MouseCursor::Hand);
        let hov_out = hover_at(&state, rect, pane, t_out, &d).expect("hover outgoing tangent dot");
        assert!(matches!(hov_out, HoverWidget::Widget { kind: EditKind::Tangent { out: true }, vertex: Some(_), .. }));
        assert_eq!(hover_cursor(hov_out), MouseCursor::Hand);
        session::with(|s| s.sketch = d.clone());
        assert!(extrude_handle_at(&state, rect, pane, t_out), "3D gizmos yield to spline tangent handle");
        session::with(|s| s.sketch = SketchDraft::default());
        // Drag outgoing handle dot outward (1.5x length) and rotated by +30 deg on the 2D sketch plane.
        let curr = sp.points[1];
        let (_, m_out0) = vertex_tangents(&sp.points, &sp.handles, true, true, 1);
        let from_p = [curr[0] + m_out0[0] / 3.0, curr[1] + m_out0[1] / 3.0];
        let a30 = 30.0_f64.to_radians();
        let (sn30, cs30) = a30.sin_cos();
        let vx = (from_p[0] - curr[0]) * 1.5;
        let vy = (from_p[1] - curr[1]) * 1.5;
        let to_p = [curr[0] + vx * cs30 - vy * sn30, curr[1] + vx * sn30 + vy * cs30];
        d.change = Some(Change {
            kind: EditKind::Tangent { out: true },
            points: true,
            held: true,
            axis: None,
            started: true,
            from: t_out,
            to: t_out,
            pivot: w_tan.at,
            from_plane: from_p,
            to_plane: to_p,
            per_mm: per,
            base: vec![sp.clone()],
            shift: false,
            tilt: TiltState::default(),
        });
        let dragged = changed(&state, &d);
        assert_eq!(dragged.len(), 1);
        assert!((dragged[0].handles[1][0] - 30.0).abs() < 1.0, "tangent drag rotates ~30 deg, got {:?}", dragged[0].handles[1]);
        assert!((dragged[0].handles[1][1] - 1.5).abs() < 0.05, "tangent drag scales 1:1 to 1.5, got {:?}", dragged[0].handles[1]);
        // Zero-move click on tangent dot produces zero jump.
        d.change.as_mut().unwrap().to_plane = from_p;
        let unchanged = changed(&state, &d);
        assert!(unchanged[0].handles.is_empty(), "zero-delta tangent click leaves default handles unchanged");
        d.change = None;

        // 4. Straight polyline vertex can also be scaled from pointy (0.0) to soft (> 0.0).
        let poly = SketchSpline {
            smooth: false,
            handles: Vec::new(),
            ..sp.clone()
        };
        state.plate.sketches = vec![poly.clone()];
        d.change = None;
        let w_poly = widget(&state, rect, pane, &d).expect("polyline vertex widget");
        assert_eq!(w_poly.vertex.unwrap().scale, 0.0, "straight polyline vertex starts pointy (0.0)");
        let sq_poly = w_poly.square.unwrap();
        let poly_spoke = (sq_poly - w_poly.at).normalize();
        d.change = Some(Change {
            kind: EditKind::Scale,
            points: true,
            held: true,
            axis: None,
            started: true,
            from: sq_poly,
            to: sq_poly + poly_spoke * 30.0,
            pivot: w_poly.at,
            from_plane: poly.points[1],
            to_plane: poly.points[1],
            per_mm: per,
            base: vec![poly.clone()],
            shift: true,
            tilt: TiltState::default(),
        });
        let softened_poly = changed(&state, &d);
        assert!(softened_poly[0].handles[1][1] >= 0.75, "scaling straight vertex outward softens it: {:?}", softened_poly[0].handles);
        assert_eq!(softened_poly[0].handles[0][1], 0.0, "other polyline vertices remain pointy");
        assert!(softened_poly[0].has_curves(), "softened polyline activates curve evaluation");

        // 5. Multi-vertex selection (2 vertices) keeps rotating and scaling their positions around their midpoint.
        state.plate.sketches = vec![sp.clone()];
        d.picked_points = vec![0, 2];
        let mid_pt = centre(&[sp.points[0], sp.points[2]]);
        let mid_s = screen(&state, rect, pane, mid_pt, 0.0).unwrap();
        let per_mid = per_mm(&state, rect, pane, mid_pt, 0.0).unwrap();
        d.change = Some(Change {
            kind: EditKind::Scale,
            points: true,
            held: true,
            axis: None,
            started: true,
            from: mid_s + dvec2(40.0, 0.0),
            to: mid_s + dvec2(80.0, 0.0),
            pivot: mid_s,
            from_plane: mid_pt,
            to_plane: mid_pt,
            per_mm: per_mid,
            base: vec![sp.clone()],
            shift: false,
            tilt: TiltState::default(),
        });
        let multi = changed(&state, &d);
        assert!(multi[0].handles.is_empty(), "multi-vertex scale modifies positions, not single-vertex handle");
        assert!((multi[0].points[0][1] - 35.0).abs() < 1e-6 && (multi[0].points[2][1] - 135.0).abs() < 1e-6);
    }

    #[test]
    fn extrude_region_overlays_and_handles_follow_3d_move_rotate_and_scale() {
        use crate::api::PlatePart;
        use crate::model::state::{pose_scale_about, pose_turn_shift};
        use crate::model::ElementId;
        use crate::tools::transform::mm_to_world;

        let mut state = AppState::default();
        state.ui.modeling = true;
        state.tool = Tool::Select;
        state.ui.gizmo = GizmoMode::Off;
        let el = ElementId(11);
        let outer = vec![
            [80.0, 80.0],
            [120.0, 80.0],
            [120.0, 120.0],
            [80.0, 120.0],
        ];
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude1".into(),
            SketchMake::ExtrudeRegion {
                z: 0.0,
                outer: outer.clone(),
                holes: Vec::new(),
                height: 20.0,
                top: 2.0,
                bottom: 1.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [1.0, 1.0],
                twist: 0.0,
            },
        ));
        state.plate.parts.push(PlatePart {
            object: "sketch1/extrude1".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            element: Some(el),
            min_mm: [80.0, 80.0, 0.0],
            max_mm: [120.0, 120.0, 20.0],
            origin: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
            ..PlatePart::default()
        });
        state.scene_state.selection.set.insert(el);
        state.scene_state.selection.active = Some(el);

        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(900.0, 700.0) };
        let pane = state.view.lead_plate();
        state.view.camera_mut(pane).eye = vec3(0.10, -0.30, 0.35);
        state.view.camera_mut(pane).target = vec3(0.06, 0.10, 0.01);
        let d = SketchDraft::default();

        // Baseline handles before dragging.
        let (foot0, _, h0) = lift_arrow(&state, rect, pane, &d).expect("baseline lift_arrow");
        let taper0 = taper_knob(&state, rect, pane, &d).expect("baseline taper_knob");
        let twist0 = twist_knob(&state, rect, pane, &d).expect("baseline twist_knob");
        let bevels0 = bevel_knobs(&state, rect, pane, &d);
        let end0 = end_shape_overlay(&state, rect, pane, &d).expect("baseline end_shape_overlay");
        assert!((h0 - 20.0).abs() < 1e-6);
        assert_eq!(bevels0.len(), 2);

        // 1. Live 3D Move (-86.7 mm in X, +12 mm in Y, +5 mm in Z).
        let shift = pose_turn_shift(vec3(0.0, 0.0, 0.0), 0.0, mm_to_world([-86.7, 12.0, 5.0]));
        state.scene_state.set_nudge(Some((el, shift)));

        let (s1, _, make1) = selected_part_extrusion(&state).expect("posed ExtrudeRegion");
        assert!((s1.z - 5.0).abs() < 1e-3, "ExtrudeRegion z follows Z move: {}", s1.z);
        assert!((s1.points[0][0] - (80.0 - 86.7)).abs() < 1e-3 && (s1.points[0][1] - (80.0 + 12.0)).abs() < 1e-3);
        let SketchMake::ExtrudeRegion { outer: ref outer1, .. } = make1 else { panic!("expected ExtrudeRegion") };
        assert!((outer1[0][0] - (80.0 - 86.7)).abs() < 1e-3);

        let (foot1, _, _) = lift_arrow(&state, rect, pane, &d).expect("shifted lift_arrow");
        let taper1 = taper_knob(&state, rect, pane, &d).expect("shifted taper_knob");
        let twist1 = twist_knob(&state, rect, pane, &d).expect("shifted twist_knob");
        let bevels1 = bevel_knobs(&state, rect, pane, &d);
        let end1 = end_shape_overlay(&state, rect, pane, &d).expect("shifted end_shape_overlay");
        assert!((foot1 - foot0).length() > 20.0, "lift_arrow moves with ExtrudeRegion");
        assert!((taper1.center[0] - (taper0.center[0] - 86.7)).abs() < 1e-2, "taper_knob center moves with ExtrudeRegion");
        assert!((twist1.center[0] - (twist0.center[0] - 86.7)).abs() < 1e-2, "twist_knob center moves with ExtrudeRegion");
        assert!((bevels1[0].xy[0] - (bevels0[0].xy[0] - 86.7)).abs() < 1e-2, "bevel_knobs move with ExtrudeRegion");
        assert!((end1.loops[0][0] - end0.loops[0][0]).length() > 20.0, "end_shape_overlay moves with ExtrudeRegion");

        // 2. Live 3D Scale (1.5x about pivot [100, 100, 0]): height, bevels, and outline all scale.
        let scale_pose = pose_scale_about(mm_to_world([100.0, 100.0, 0.0]), 1.5);
        state.scene_state.set_nudge(Some((el, scale_pose)));
        let (_, _, make_s) = selected_part_extrusion(&state).expect("scaled ExtrudeRegion");
        let SketchMake::ExtrudeRegion { height: hs, top: ts, bottom: bs, outer: ref os, .. } = make_s else { panic!() };
        assert!((hs - 30.0).abs() < 1e-3, "height scales by 1.5x: {hs}");
        assert!((ts - 3.0).abs() < 1e-3 && (bs - 1.5).abs() < 1e-3, "bevels scale by 1.5x: {ts}, {bs}");
        assert!((os[0][0] - 70.0).abs() < 1e-2 && (os[1][0] - 130.0).abs() < 1e-2, "outer scales about center: {os:?}");
        let (_, _, h_scaled) = lift_arrow(&state, rect, pane, &d).expect("scaled lift_arrow");
        assert!((h_scaled - 30.0).abs() < 1e-3);
    }

    #[test]
    fn rotated_rect_extrusion_and_wall_rim_stay_synced_under_3d_move_and_scale() {
        use crate::api::PlatePart;
        use crate::model::state::{pose_scale_about, pose_turn_shift};
        use crate::model::ElementId;
        use crate::tools::transform::{mm_to_world, sketch_scaled, sketch_turned, spline_shown};

        let mut state = AppState::default();
        state.ui.modeling = true;
        state.tool = Tool::Select;
        state.ui.gizmo = GizmoMode::Off;

        // 1. Rotated Rect extrusion (turn = 35 deg): translating MUST preserve turn = 35 deg!
        let sh = SketchShape { kind: ShapeKind::Rect, center: [100.0, 100.0], size: [40.0, 20.0], corner: 3.0, sides: 4, turn: 35.0, height: 0.0 };
        let (pts, smooth) = sh.outline();
        let sp = SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            points: pts,
            z: 0.0,
            smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(sh),
            text: None,
            plane: None,
            project: None,
        };
        let el = ElementId(21);
        state.plate.sketches.push(sp.clone());
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude1".into(),
            SketchMake::Extrude {
                of: "spline1".into(),
                height: 15.0,
                top: 1.5,
                bottom: 0.5,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [1.0, 1.0],
                twist: 0.0,
            },
        ));
        state.plate.parts.push(PlatePart {
            object: "sketch1/extrude1".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            element: Some(el),
            min_mm: [80.0, 80.0, 0.0],
            max_mm: [120.0, 120.0, 15.0],
            origin: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
            ..PlatePart::default()
        });
        state.scene_state.selection.set.insert(el);
        state.scene_state.selection.active = Some(el);

        let shift = pose_turn_shift(vec3(0.0, 0.0, 0.0), 0.0, mm_to_world([25.0, -10.0, 0.0]));
        state.scene_state.set_nudge(Some((el, shift)));

        let shown = spline_shown(&state, &sp).expect("rotated rect moves with extrusion");
        let shown_sh = shown.shape.expect("rect stays a parametric shape");
        assert!((shown_sh.center[0] - 125.0).abs() < 1e-2 && (shown_sh.center[1] - 90.0).abs() < 1e-2);
        assert!((shown_sh.turn - 35.0).abs() < 1e-2, "translating must keep shape.turn = 35 deg, got {}", shown_sh.turn);

        // Parametric shape grips follow the posed solid too!
        let d = SketchDraft::default();
        let (_, _, grip_sh) = active_shape_grip_spline(&state, &d).expect("grips stay active while moved");
        assert!((grip_sh.center[0] - 125.0).abs() < 1e-2 && (grip_sh.turn - 35.0).abs() < 1e-2);

        // Scaling the extrusion 2x scales height & bevels in selected_part_extrusion too!
        let sc = pose_scale_about(mm_to_world([100.0, 100.0, 0.0]), 2.0);
        state.scene_state.set_nudge(Some((el, sc)));
        let (s_sc, _, make_sc) = selected_part_extrusion(&state).expect("scaled extrusion");
        assert!((s_sc.shape.unwrap().size[0] - 80.0).abs() < 1e-2);
        assert!((s_sc.shape.unwrap().turn - 35.0).abs() < 1e-2);
        let SketchMake::Extrude { height, top, bottom, .. } = make_sc else { panic!() };
        assert!((height - 30.0).abs() < 1e-2 && (top - 3.0).abs() < 1e-2 && (bottom - 1.0).abs() < 1e-2);

        // Part panel Rotate & Scale helpers emit SketchMove (updating the spline & remake).
        state.scene_state.set_nudge(None);
        let Some(PartAction::SketchMove { splines: rot_sp, .. }) = sketch_turned(&state, &state.plate.parts[0], 20.0) else {
            panic!("expected SketchMove for Part panel rotation");
        };
        assert!((rot_sp[0].shape.unwrap().turn - 55.0).abs() < 1e-2, "35 + 20 = 55 deg, got {}", rot_sp[0].shape.unwrap().turn);
        let Some(PartAction::SketchMove { splines: sc_sp, remake: Some((_, sc_mk)), .. }) = sketch_scaled(&state, &state.plate.parts[0], [1.0, 1.0, 2.0]) else {
            panic!("expected SketchMove with remake for Part panel Z scale");
        };
        assert!((sc_sp[0].shape.unwrap().turn - 35.0).abs() < 1e-2);
        let SketchMake::Extrude { height: h_z, .. } = sc_mk else { panic!() };
        assert!((h_z - 30.0).abs() < 1e-2);

        // 2. Wall's top `rim` spline moves together with its base `of` spline during 3D drag!
        let rim = SketchSpline { name: "rim1".into(), z: 12.0, ..sp.clone() };
        let wall_el = ElementId(22);
        state.plate.sketches.push(rim.clone());
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "wall1".into(),
            SketchMake::Wall { of: "spline1".into(), rim: "rim1".into(), height: 12.0, thickness: 2.0, outward: true, sheet: false, taper: [1.0, 1.0] },
        ));
        state.plate.parts.push(PlatePart {
            object: "sketch1/wall1".into(),
            script: "sketch1".into(),
            name: "wall1".into(),
            element: Some(wall_el),
            min_mm: [80.0, 80.0, 0.0],
            max_mm: [120.0, 120.0, 12.0],
            origin: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
            ..PlatePart::default()
        });
        state.scene_state.set_nudge(Some((wall_el, shift)));
        let shown_rim = spline_shown(&state, &rim).expect("wall rim spline follows 3D wall drag");
        assert!((shown_rim.shape.unwrap().center[0] - 125.0).abs() < 1e-2);
        assert!((shown_rim.z - 12.0).abs() < 1e-2);
    }

    #[test]
    fn selecting_extruded_end_shape_and_chaining_extrusions_on_converted_top_spline() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };

        let shape = SketchShape { kind: ShapeKind::Circle, center: [100.0, 100.0], size: [70.0, 70.0], corner: 0.0, sides: 12, turn: 0.0, height: 0.0 };
        let (points, smooth) = shape.outline();
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            z: 0.0,
            points: points.clone(),
            smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(shape),
            text: None,
            plane: None,
            project: None,
        });
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude1".into(),
            SketchMake::Extrude {
                of: "spline1".into(),
                height: 30.0,
                top: 2.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [0.85, 0.85],
                twist: 20.0,
            },
        ));
        state.plate.parts.push(PlatePart {
            element: Some(ElementId(40)),
            object: "sketch1/extrude1".into(),
            script: "sketch1".into(),
            name: "extrude1".into(),
            ..Default::default()
        });
        state.scene_state.select_only(ElementId(40));
        session::with(|s| { s.sketch = SketchDraft::default(); });

        // 1. Pick a screen point on the blue extruded top end shape well away from the taper & twist knobs.
        let part_draft = draft();
        let end = end_shape_overlay(&state, rect, pane, &part_draft).expect("extrusion shows top end shape");
        let taper = taper_knob(&state, rect, pane, &part_draft).expect("taper knob");
        let twist = twist_knob(&state, rect, pane, &part_draft).expect("twist knob");
        let arrow = lift_arrow(&state, rect, pane, &part_draft).expect("lift arrow");
        let bevels = bevel_knobs(&state, rect, pane, &part_draft);
        let rim_pt = end.loops[0]
            .iter()
            .copied()
            .find(|&p| {
                (p - taper.at).length() > 18.0
                    && (p - twist.at).length() > 18.0
                    && to_polyline(p, &twist.ring) > 10.0
                    && (p - arrow.1).length() > 18.0
                    && bevels.iter().all(|b| (b.at - p).length() > 18.0)
            })
            .expect("found unobstructed point on blue end-shape loop");

        assert!(matches!(
            hover_at(&state, rect, pane, rim_pt, &part_draft),
            Some(HoverWidget::EndShape { can_to_spline: true, selected: false, .. })
        ));
        assert_eq!(hover_cursor(HoverWidget::EndShape { at: rim_pt, can_to_spline: true, selected: false }), MouseCursor::Hand);
        assert!(extrude_handle_at(&state, rect, pane, rim_pt), "FabPartGizmo yields to blue end-shape clicks");

        let click_end = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: rim_pt, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(owns_input(&state, &click_end, pane));
        assert!(handle(&mut cx, &click_end, &state, pane).is_some(), "single-clicking blue end shape selects it");

        let d_sel = draft();
        assert_eq!(d_sel.selected_end, Some(("sketch1".into(), "extrude1".into())));
        assert!(end_shape_selected(&state), "part gizmo hides while top end shape is focused");
        let end_sel = end_shape_overlay(&state, rect, pane, &d_sel).expect("end shape stays visible when selected");
        assert!(end_sel.selected);
        assert!(taper_knob(&state, rect, pane, &d_sel).is_some() && twist_knob(&state, rect, pane, &d_sel).is_some());
        assert!(active_shape_grip_spline(&state, &d_sel).is_none(), "base shape grips yield while top end shape is selected");
        assert!(matches!(
            hover_at(&state, rect, pane, rim_pt, &d_sel),
            Some(HoverWidget::EndShape { can_to_spline: true, selected: true, .. })
        ));

        // 2. Double-clicking the blue end shape emits PartAction::SketchExtrudeToLoft directly.
        let dbl_end = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: rim_pt, mods: KeyModifiers::default(), tap_count: 2 },
            hit: None,
        };
        assert!(handle(&mut cx, &dbl_end, &state, pane).is_some());
        assert!(draft().selected_end.is_none());

        // 3. Simulate conversion to Loft (`spline1` at z=0 -> `spline2` at z=30) with `spline2` auto-selected.
        let top_pts: Vec<[f64; 2]> = points.iter().map(|p| transform_2d(*p, [100.0, 100.0], 0.85, 20.0)).collect();
        let top_sp = SketchSpline {
            instance: "sketch1".into(),
            name: "spline2".into(),
            z: 30.0,
            points: top_pts,
            smooth: true,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        state.plate.sketches.push(top_sp.clone());
        state.plate.sketch_solids[0].2 = SketchMake::Loft {
            of: vec!["spline1".into(), "spline2".into()],
            top: 2.0,
            bottom: 0.0,
            top_chamfer: false,
            bottom_chamfer: false,
            wall: None,
        };
        state.scene_state.clear_selection();

        assert!(has_solid_above(&state, &state.plate.sketches[0]), "bottom spline1 already has loft rising above it");
        assert!(!has_solid_above(&state, &top_sp), "top spline2 has no solid rising above it and can chain extrusions");

        session::with(|s| {
            s.sketch = SketchDraft {
                selected: vec![("sketch1".into(), "spline2".into())],
                fills: vec![("sketch1".into(), "spline2".into())],
                ..Default::default()
            };
        });
        let top_draft = draft();
        state.ui.gizmo_handles.extrude = true;
        let chain_arrow = lift_arrow(&state, rect, pane, &top_draft)
            .expect("converted top spline of a Loft exposes a fresh upward Extrude arrow");
        assert_eq!(chain_arrow.2, 0.0);
        assert!(matches!(
            hover_at(&state, rect, pane, chain_arrow.1, &top_draft),
            Some(HoverWidget::Height { fresh: true, .. })
        ));

        // Dragging that fresh upward arrow prepares a chained SketchMake::Extrude rooted on `spline2`.
        let down_chain = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: chain_arrow.1, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(handle(&mut cx, &down_chain, &state, pane).is_some());
        let l = draft().lift.expect("lift drag started on converted top spline");
        assert!(l.fresh, "chained extrusion lift starts fresh");
        assert!(matches!(l.make, SketchMake::Extrude { ref of, .. } if of == "spline2"));

        // 4. Once chained `extrude2` is added on `spline2`, `extrusion_of` prioritizes `extrude2` over `extrude1`.
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude2".into(),
            SketchMake::Extrude {
                of: "spline2".into(),
                height: 22.0,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [0.9, 0.9],
                twist: 0.0,
            },
        ));
        session::with(|s| { s.sketch.lift = None; });
        assert!(has_solid_above(&state, &top_sp));
        let (ex_name, ex_make) = extrusion_of(&state, &top_sp).expect("extrusion_of finds chained extrude2");
        assert_eq!(ex_name, "extrude2");
        assert!(matches!(ex_make, SketchMake::Extrude { ref of, height, .. } if of == "spline2" && (height - 22.0).abs() < 1e-6));
        let end2 = end_shape_overlay(&state, rect, pane, &draft()).expect("chained extrude2 shows its own top end shape");
        assert!((end2.top_z - 52.0).abs() < 1e-6 && end2.solid == "extrude2");
    }

    fn sphere_scene_mm(center_mm: [f64; 3], radius_mm: f64, el: ElementId) -> crate::model::Scene {
        use crate::model::{ElementData, MeshData, MeshId, MeshRef, ModelData, Scene};
        let (rings, segs) = (24usize, 36usize);
        let mut mesh = MeshData::default();
        for r in 0..=rings {
            let phi = std::f64::consts::PI * r as f64 / rings as f64;
            for s in 0..=segs {
                let theta = std::f64::consts::TAU * s as f64 / segs as f64;
                let x = center_mm[0] + radius_mm * phi.sin() * theta.cos();
                let y = center_mm[1] + radius_mm * phi.sin() * theta.sin();
                let z = center_mm[2] + radius_mm * phi.cos();
                mesh.positions.push([(x * 1e-3) as f32, (y * 1e-3) as f32, (z * 1e-3) as f32]);
            }
        }
        let stride = (segs + 1) as u32;
        for r in 0..rings as u32 {
            for s in 0..segs as u32 {
                let a = r * stride + s;
                let b = a + 1;
                let c = (r + 1) * stride + s;
                let d = c + 1;
                mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        let model = ModelData {
            meshes: vec![mesh],
            elements: vec![ElementData {
                id: el,
                name: "sphere1/ball".into(),
                meshes: vec![MeshRef::identity(MeshId::from_index(0))],
                ..Default::default()
            }],
            ..Default::default()
        };
        Scene::from_model(model, &mut |_| {})
    }

    #[test]
    fn drawing_on_3d_faces_and_live_projection_onto_curved_sphere() {
        // 1. SketchPlane basis orthonormal, right-handed, cardinal snapping, and round-trip.
        let xp = SketchPlane::from_point_normal([125.0, 100.0, 25.0], [0.99999, 0.002, 0.0]);
        assert!((xp.normal[0] - 1.0).abs() < 1e-9 && xp.normal[1].abs() < 1e-9 && xp.normal[2].abs() < 1e-9, "near-+X snaps cleanly: {xp:?}");
        assert!(!xp.is_horizontal_up());
        let tp = SketchPlane::from_point_normal([100.0, 100.0, 30.0], [0.0, 1.0, 1.0]);
        let p3 = tp.to_plate([7.5, -4.2], 12.0);
        let (uv, dz) = tp.project_plate(p3);
        assert!((uv[0] - 7.5).abs() < 1e-6 && (uv[1] + 4.2).abs() < 1e-6 && (dz - 12.0).abs() < 1e-6);

        let up = SketchPlane::from_point_normal([100.0, 100.0, 20.0], [0.0, 0.0, 1.0]);
        assert!(up.is_horizontal_up());

        // 2. Build a sphere BVH scene (center [100, 100, 25], R=25mm) and test face-locked drawing + handles.
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Sketch;
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };
        let sphere_el = ElementId::from_index(0);
        state.scene = std::sync::Arc::new(sphere_scene_mm([100.0, 100.0, 25.0], 25.0, sphere_el));
        state.plate.parts.push(PlatePart {
            element: Some(sphere_el),
            object: "sphere1/ball".into(),
            script: "sphere1".into(),
            name: "ball".into(),
            min_mm: [75.0, 75.0, 0.0],
            max_mm: [125.0, 125.0, 50.0],
            ..Default::default()
        });

        // Clicking on a vertical +X face hit in shape-draw mode locks `draw_plane` to that 3D face.
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Circle), ..Default::default() };
        });
        let hit_pos = screen_3d(&state, rect, pane, [125.0, 100.0, 25.0]).expect("hit point on screen");
        let face_hit = crate::RayHit {
            element: sphere_el,
            batch: 0,
            triangle: 0,
            t: 1.0,
            point: vec3(0.125, 0.100, 0.025),
            normal: vec3(1.0, 0.0, 0.0),
            bary: [0.0, 0.0],
        };
        let down = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: hit_pos, mods: KeyModifiers::default(), tap_count: 1 },
            hit: Some(face_hit),
        };
        assert!(handle(&mut cx, &down, &state, pane).is_some());
        let locked = draft().draw_plane.expect("vertical 3D face hit locks draw_plane");
        assert!((locked.normal[0] - 1.0).abs() < 1e-6 && (locked.origin[0] - 125.0).abs() < 1e-3);

        // 3. Off-axis +X extruded spline exposes lift_arrow, taper, twist, bevel knobs & end shape along +X.
        let circ_sh = SketchShape { kind: ShapeKind::Circle, center: [0.0, 0.0], size: [10.0, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 };
        let (cpts, csmooth) = circ_sh.outline();
        let x_sp = SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            z: 0.0,
            points: cpts,
            smooth: csmooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(circ_sh),
            text: None,
            plane: Some(locked),
            project: None,
        };
        state.plate.sketches.push(x_sp.clone());
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "extrude1".into(),
            SketchMake::Extrude {
                of: "spline1".into(),
                height: 18.0,
                top: 1.5,
                bottom: 0.5,
                top_chamfer: false,
                bottom_chamfer: true,
                taper: [0.85, 0.85],
                twist: 15.0,
            },
        ));
        state.tool = Tool::Select;
        session::with(|s| {
            s.sketch = SketchDraft {
                selected: vec![("sketch1".into(), "spline1".into())],
                fills: vec![("sketch1".into(), "spline1".into())],
                ..Default::default()
            };
        });
        let d_off = draft();
        let arrow = lift_arrow(&state, rect, pane, &d_off).expect("off-axis extrusion has lift arrow");
        assert!((arrow.2 - 18.0).abs() < 1e-6);
        let off_want = axis_rect_center_offset(per_mm_on(&state, rect, pane, state.plate.sketches[0].plane, [0.0, 0.0], 0.0).unwrap());
        let tip_want = screen_3d(&state, rect, pane, [143.0, 100.0, 25.0]).unwrap() + off_want;
        let base_want = screen_3d(&state, rect, pane, [125.0, 100.0, 25.0]).unwrap() + off_want;
        assert!((arrow.0 - base_want).length() < 2.0, "lift arrow base sits at (+U, +V) rectangle center on +X face");
        assert!((arrow.1 - tip_want).length() < 2.0 && (arrow.1 - arrow.0).length() > 5.0, "lift arrow tip sits at +18mm along +X normal");
        assert!(taper_knob(&state, rect, pane, &d_off).is_some(), "off-axis taper knob present");
        assert!(twist_knob(&state, rect, pane, &d_off).is_some(), "off-axis twist knob present");
        assert_eq!(bevel_knobs(&state, rect, pane, &d_off).len(), 2, "off-axis top & bottom bevel knobs present");
        assert!(end_shape_overlay(&state, rect, pane, &d_off).is_some(), "off-axis top end shape present");

        // 4. Live BVH projection: overhead circle drapes onto sphere surface (R ≈ 25mm).
        let top_sh = SketchShape { kind: ShapeKind::Circle, center: [100.0, 100.0], size: [10.0, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 };
        let (tpts, tsmooth) = top_sh.outline();
        let top_sp = SketchSpline {
            instance: "sketch1".into(),
            name: "spline2".into(),
            z: 60.0,
            points: tpts,
            smooth: tsmooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(top_sh),
            text: None,
            plane: None,
            project: Some(SketchProject { target: "sphere1/ball".into(), dir: [0.0, 0.0, -1.0] }),
        };
        let draped_top = project_spline_onto_element(&state, &top_sp, sphere_el, [0.0, 0.0, -1.0])
            .expect("overhead circle drapes onto sphere BVH");
        assert!(!draped_top.segments.is_empty());
        for seg in &draped_top.segments {
            for p in seg {
                let r = ((p[0] - 100.0).powi(2) + (p[1] - 100.0).powi(2) + (p[2] - 25.0).powi(2)).sqrt();
                assert!((r - 25.0).abs() < 0.6, "draped point lies on R=25 sphere surface: {p:?} (r={r:.2})");
            }
        }

        // 5. Auto-reseating: a 5-point star drawn off to the side at [20, 20, 0] projected onto the
        //    +X side of the sphere auto-seats onto a clean +X workplane and drapes without distortion!
        let star_sh = SketchShape { kind: ShapeKind::Star, center: [20.0, 20.0], size: [9.0, 4.5], corner: 0.0, sides: 5, turn: 0.0, height: 0.0 };
        let (spts, ssmooth) = star_sh.outline();
        let side_star = SketchSpline {
            instance: "sketch1".into(),
            name: "spline3".into(),
            z: 0.0,
            points: spts,
            smooth: ssmooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(star_sh),
            text: None,
            plane: None,
            project: None,
        };
        let (reseated, draped_side) = resolve_projection_for_hit(
            &state,
            &side_star,
            "sphere1/ball",
            sphere_el,
            [125.0, 100.0, 25.0],
            [1.0, 0.0, 0.0],
        )
        .expect("off-to-the-side star auto-reseats and drapes onto +X sphere side");
        let proj = reseated.project.as_ref().expect("projection link attached");
        assert_eq!(proj.target, "sphere1/ball");
        assert!((proj.dir[0] + 1.0).abs() < 1e-6, "projects inward along -X: {:?}", proj.dir);
        assert!(reseated.plane.is_some(), "re-seated onto facing +X workplane");
        assert!(draped_side.segments.iter().map(Vec::len).sum::<usize>() >= 40, "star subdivided densely to hug curved sphere");
        for seg in &draped_side.segments {
            for p in seg {
                let r = ((p[0] - 100.0).powi(2) + (p[1] - 100.0).powi(2) + (p[2] - 25.0).powi(2)).sqrt();
                assert!((r - 25.0).abs() < 0.6, "draped side star point lies on R=25 sphere: {p:?} (r={r:.2})");
            }
        }

        // Selecting a projected spline shows an outward lift arrow wired for SketchProjectExtrude!
        state.plate.sketches.push(reseated.clone());
        state.ui.gizmo_handles.extrude = true;
        session::with(|s| {
            s.sketch = SketchDraft {
                selected: vec![("sketch1".into(), "spline3".into())],
                fills: vec![("sketch1".into(), "spline3".into())],
                ..Default::default()
            };
        });
        let p_arrow = lift_arrow(&state, rect, pane, &draft()).expect("projected spline exposes outward extrude arrow");
        let down_proj = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p_arrow.1, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(handle(&mut cx, &down_proj, &state, pane).is_some());
        let l = draft().lift.expect("lift drag started on projected spline");
        assert!(l.fresh && l.project_extrude.is_some(), "projected lift drag targets SketchProjectExtrude");
        session::with(|s| { s.sketch = SketchDraft::default(); });
    }

    #[test]
    fn sketch_text_round_trips_places_on_bed_and_transforms_cleanly() {
        let txt = SketchText { text: "FAB 3D".into(), size: 18.0, center: [110.0, 90.0], turn: 15.0, ..Default::default() };
        let encoded = txt.to_text();
        assert!(encoded.starts_with("text2 "));
        let legacy = SketchText::from_text("text 110 90 18 0 15 FAB 3D").expect("decodes legacy text tag");
        assert_eq!(legacy.text, "FAB 3D");
        let decoded = SketchText::from_text(&encoded).expect("round-trips SketchText");
        assert_eq!(decoded, txt);

        let regions = txt.glyph_regions();
        assert!(regions.len() >= 5, "FAB 3D yields multiple glyph regions, got {}", regions.len());
        let bbox = txt.bounding_box_points();
        assert_eq!(bbox.len(), 4);

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Sketch;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(900.0, 700.0) };
        let pane = PaneId::PLATE_ZERO;
        session::with(|s| {
            s.sketch = SketchDraft {
                text_mode: true,
                text_value: "HELLO".into(),
                text_size: 20.0,
                text_mono: true,
                snap: false,
                ..Default::default()
            };
        });
        let pos = screen(&state, rect, pane, [100.0, 100.0], 0.0).unwrap();
        let down = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        let up = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, mods: KeyModifiers::default() },
            hit: None,
        };
        let _ = cx.capture_actions(|cx| { let _ = handle(cx, &down, &state, pane); });
        let actions = cx.capture_actions(|cx| { let _ = handle(cx, &up, &state, pane); });
        let added = actions.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("clicking in Sketch Text mode emits SketchAdd");
        let placed = added.text.expect("SketchAdd carries SketchText");
        assert_eq!(placed.text, "HELLO");
        assert!((placed.size - 20.0).abs() < 1e-6);
        assert!(placed.mono);
        assert_eq!(added.points.len(), 4);
        assert!(added.closed);
        session::with(|s| s.sketch = Default::default());
    }

    #[test]
    fn screen_space_workplanes_top_side_orbited_surface_and_mid_stroke_lock() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.plate.bed_min = [0.0, 0.0];
        state.plate.bed_max = [200.0, 200.0];
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Sketch;
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };

        let d_idle = SketchDraft::default();

        // 1. Top-down view -> Floor (XY) plane (`plane: None`).
        state.view.camera_mut(pane).eye = vec3(0.1, 0.1, 0.5);
        state.view.camera_mut(pane).target = vec3(0.1, 0.1, 0.0);
        state.view.camera_mut(pane).up = vec3(0.0, 1.0, 0.0);
        let wp_top = resolve_workplane(&state, pane, &d_idle, None);
        assert!(wp_top.plane.is_none() && wp_top.label == "Floor", "top-down view draws on Floor: {wp_top:?}");
        assert!(is_floor_view(&state, pane));

        // 2. Side / Front / Back / Right / Left axis-aligned views -> positioned squarely on the
        //    canonical world XZ (`Y = oy`) or YZ (`X = ox`) plane even when `cam.target` is panned off-origin!
        state.view.camera_mut(pane).up = vec3(0.0, 0.0, 1.0);
        state.view.camera_mut(pane).eye = vec3(0.14, -0.35, 0.05);
        state.view.camera_mut(pane).target = vec3(0.14, 0.14, 0.05);
        let wp_front = resolve_workplane(&state, pane, &d_idle, None);
        assert_eq!(wp_front.label, "Front");
        let fp = wp_front.plane.expect("front plane");
        assert_eq!(fp, front_plane(&state), "Front view aligns to canonical XZ plane at [ox, oy, 0]");

        state.view.camera_mut(pane).eye = vec3(0.14, 0.55, 0.05);
        state.view.camera_mut(pane).target = vec3(0.14, 0.14, 0.05);
        let wp_back = resolve_workplane(&state, pane, &d_idle, None);
        assert_eq!(wp_back.label, "Back");
        let bp = wp_back.plane.expect("back plane");
        assert_eq!(bp.origin, [100.0, 100.0, 0.0]);
        assert_eq!(bp.u, [-1.0, 0.0, 0.0]);
        assert_eq!(bp.v, [0.0, 0.0, 1.0]);
        assert_eq!(bp.normal, [0.0, 1.0, 0.0]);

        state.view.camera_mut(pane).eye = vec3(0.55, 0.14, 0.05);
        state.view.camera_mut(pane).target = vec3(0.14, 0.14, 0.05);
        let wp_right = resolve_workplane(&state, pane, &d_idle, None);
        assert_eq!(wp_right.label, "Right");
        let rp = wp_right.plane.expect("right plane");
        assert_eq!(rp, side_plane(&state), "Right view aligns to canonical YZ plane at [ox, oy, 0]");

        state.view.camera_mut(pane).eye = vec3(-0.35, 0.14, 0.05);
        state.view.camera_mut(pane).target = vec3(0.14, 0.14, 0.05);
        let wp_left = resolve_workplane(&state, pane, &d_idle, None);
        assert_eq!(wp_left.label, "Left");
        let lp = wp_left.plane.expect("left plane");
        assert_eq!(lp.origin, [100.0, 100.0, 0.0]);
        assert_eq!(lp.u, [0.0, -1.0, 0.0]);
        assert_eq!(lp.v, [0.0, 0.0, 1.0]);
        assert_eq!(lp.normal, [-1.0, 0.0, 0.0]);

        // 3. Freely orbited 3/4 perspective -> draws flat on the Floor (XY) plane (`plane: None`),
        //    NOT on a camera-aligned screen-space plane.
        state.view.camera_mut(pane).eye = vec3(0.35, -0.25, 0.28);
        state.view.camera_mut(pane).target = vec3(0.1, 0.1, 0.04);
        assert!(is_floor_view(&state, pane));
        let wp_free = resolve_workplane(&state, pane, &d_idle, None);
        assert_eq!(wp_free.label, "Floor");
        assert!(wp_free.plane.is_none(), "freely orbited view draws on Floor (XY) plane: {wp_free:?}");

        // 4. Hovering a visible 3D part face snaps onto that surface (`On surface`), while a
        //    grazing edge-on surface hit falls back cleanly to screen space.
        let top_face = SketchPlane::from_point_normal([100.0, 100.0, 22.0], [0.0, 0.0, 1.0]);
        let wp_surf = resolve_workplane(&state, pane, &d_idle, Some((top_face, ElementId(1))));
        assert!(wp_surf.on_surface && wp_surf.plane.is_none() && (wp_surf.z - 22.0).abs() < 1e-6);
        // From a horizontal Front view, a horizontal top face is edge-on (grazing) -> ignored!
        state.view.camera_mut(pane).eye = vec3(0.1, -0.4, 0.05);
        state.view.camera_mut(pane).target = vec3(0.1, 0.1, 0.05);
        let wp_graze = resolve_workplane(&state, pane, &d_idle, Some((top_face, ElementId(1))));
        assert!(!wp_graze.on_surface && wp_graze.label == "Front", "edge-on grazing face yields to screen space: {wp_graze:?}");

        // 5. Drawing from Front view preserves exact clicked coordinates, locks mid-stroke when
        //    orbiting, and commits on Enter.
        session::with(|s| {
            s.sketch = SketchDraft { z: 12.0, snap: false, smooth: true, ..Default::default() };
        });
        let click = |cx: &mut Cx, state: &AppState, pl: SketchPlane, pt: [f64; 2], z: f64| {
            let pos = screen_on(state, rect, pane, Some(pl), pt, z).expect("point projects");
            let inp = ViewportInput {
                rect,
                kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: KeyModifiers::default(), tap_count: 1 },
                hit: None,
            };
            assert!(handle(cx, &inp, state, pane).is_some());
        };
        click(&mut cx, &state, fp, [12.0, 5.0], 12.0);
        assert_eq!(draft().draw_plane, Some(fp));
        assert_eq!(draft().draw_z, Some(12.0));
        assert!((draft().points[0][0] - 12.0).abs() < 0.5 && (draft().points[0][1] - 5.0).abs() < 0.5);

        // Orbit mid-sketch; subsequent clicks stay locked on `fp` at z=12.
        state.view.camera_mut(pane).eye = vec3(0.28, -0.25, 0.10);
        click(&mut cx, &state, fp, [18.0, 22.0], 12.0);
        click(&mut cx, &state, fp, [10.0, 38.0], 12.0);
        let finish_inp = ViewportInput {
            rect,
            kind: ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods: KeyModifiers::default(), repeat: false },
            hit: None,
        };
        let actions = cx.capture_actions(|cx| { let _ = handle(cx, &finish_inp, &state, pane); });
        let added = actions.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("Enter finishes open 3D Front spline");
        assert_eq!(added.plane, Some(fp));
        assert!((added.z - 12.0).abs() < 1e-6);
        assert!(added.smooth && !added.closed && added.points.len() == 3);

        // 6. Freely orbited drawing places points on the Floor, stays locked to Floor even when
        //    orbiting to a cardinal side view mid-stroke, and concludes on Secondary click.
        state.view.camera_mut(pane).eye = vec3(0.35, -0.25, 0.28);
        state.view.camera_mut(pane).target = vec3(0.1, 0.1, 0.04);
        session::with(|s| {
            s.sketch = SketchDraft { z: 0.0, snap: false, smooth: true, ..Default::default() };
        });
        let p_floor1 = screen_on(&state, rect, pane, None, [115.0, 108.0], 0.0).expect("floor point projects");
        let down_floor1 = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p_floor1, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(handle(&mut cx, &down_floor1, &state, pane).is_some());
        assert_eq!(draft().draw_plane, None);
        // Orbiting camera to an axis-aligned Front view after click 1 keeps `resolve_workplane` locked to Floor.
        state.view.camera_mut(pane).eye = vec3(0.1, -0.4, 0.05);
        state.view.camera_mut(pane).target = vec3(0.1, 0.1, 0.05);
        let locked_wp = resolve_workplane(&state, pane, &draft(), None);
        assert_eq!(locked_wp.plane, None);
        assert_eq!(locked_wp.label, "Floor");

        // Orbit back to a 3/4 view for point 2 on the Floor.
        state.view.camera_mut(pane).eye = vec3(-0.2, -0.4, 0.25);
        state.view.camera_mut(pane).target = vec3(0.1, 0.1, 0.0);
        let p_floor2 = screen_on(&state, rect, pane, None, [135.0, 124.0], 0.0).expect("second floor point");
        let down_floor2 = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p_floor2, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(handle(&mut cx, &down_floor2, &state, pane).is_some());
        let sec_down = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Secondary, pos: p_floor2, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(owns_input(&state, &sec_down, pane), "secondary (two-finger) click while drawing is owned by sketch");
        let sec_actions = cx.capture_actions(|cx| {
            let resp = handle(cx, &sec_down, &state, pane).expect("secondary click concludes drawing");
            assert!(resp.consumed && resp.cursor == Some(MouseCursor::Default));
        });
        assert!(
            sec_actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchAdd { section, .. }) if !section.closed && section.points.len() == 2 && section.plane.is_none() && (section.z - 0.0).abs() < 1e-6)),
            "two-finger click commits open spline on the Floor plane"
        );
        assert!(sec_actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Select)))));

        // Under Onshape nav scheme, secondary click without drag concludes on PointerUp, while drag does not.
        state.ui.nav = NavScheme::Onshape;
        session::with(|s| {
            s.sketch = SketchDraft {
                points: vec![[10.0, 0.0], [18.0, 20.0]],
                draw_plane: Some(fp),
                draw_z: Some(0.0),
                ..Default::default()
            };
        });
        let p_on = dvec2(400.0, 300.0);
        let on_down = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Secondary, pos: p_on, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(!owns_input(&state, &on_down, pane), "Onshape keeps RMB available for drag orbit");
        assert!(handle(&mut cx, &on_down, &state, pane).is_none());
        let on_up = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerUp { button: PointerButton::Secondary, pos: p_on + dvec2(1.0, 1.0), mods: KeyModifiers::default() },
            hit: None,
        };
        let on_actions = cx.capture_actions(|cx| {
            let resp = handle(cx, &on_up, &state, pane).expect("short RMB release concludes drawing in Onshape");
            assert!(resp.consumed);
        });
        assert!(on_actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchAdd { .. }))));
        session::with(|s| s.sketch = Default::default());
    }

    #[test]
    fn free_orbit_surface_drawing_aligns_to_3d_object_faces() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let mut state = AppState::default();
        state.plate.bed_min = [0.0, 0.0];
        state.plate.bed_max = [200.0, 200.0];
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Sketch));
        let elem = ElementId(42);
        state.plate.parts.push(PlatePart {
            element: Some(elem),
            object: "disk/disk".into(),
            script: "disk".into(),
            name: "disk".into(),
            ..Default::default()
        });

        // 1. Shallow free-orbit angle (~10° above a flat top face at z = 22 mm):
        //    hover + drag-release Circle must align to z = 22 mm (not fall back to floating Screen plane!).
        state.view.camera_mut(pane).eye = vec3(0.32, -0.18, 0.085);
        state.view.camera_mut(pane).target = vec3(0.10, 0.10, 0.022);
        state.view.camera_mut(pane).up = vec3(0.0, 0.0, 1.0);
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Circle), z: 39.0, snap: true, ..Default::default() };
        });
        let top_hit = RayHit {
            element: elem,
            batch: 0,
            triangle: 0,
            t: 0.35,
            point: vec3(0.10, 0.10, 0.022),
            normal: vec3(0.0, 0.0, 1.0),
            bary: [0.0, 0.0],
        };
        let p_top = screen_3d(&state, rect, pane, [100.0, 100.0, 22.0]).unwrap();
        let p_top_edge = screen_3d(&state, rect, pane, [115.0, 110.0, 22.0]).unwrap();
        let _ = handle(&mut cx, &ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: p_top, delta: dvec2(0.0, 0.0), mods: KeyModifiers::default(), buttons: 0 },
            hit: Some(top_hit),
        }, &state, pane);
        assert!(draft().hover_surface.is_some(), "hover on shallow top face records hover_surface");
        let wp_top = resolve_workplane(&state, pane, &draft(), draft().hover_surface);
        assert!(wp_top.on_surface && wp_top.plane.is_none() && (wp_top.z - 22.0).abs() < 1e-6, "shallow top face aligns to surface z=22: {wp_top:?}");

        let _ = handle(&mut cx, &ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p_top, mods: KeyModifiers::default(), tap_count: 1 },
            hit: Some(top_hit),
        }, &state, pane);
        let _ = handle(&mut cx, &ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: p_top_edge, delta: p_top_edge - p_top, mods: KeyModifiers::default(), buttons: 1 },
            hit: None,
        }, &state, pane);
        let acts = cx.capture_actions(|cx| {
            let _ = handle(cx, &ViewportInput {
                rect,
                kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p_top_edge, mods: KeyModifiers::default() },
                hit: None,
            }, &state, pane);
        });
        let top_circle = acts.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("Circle on shallow top face commits");
        assert!(top_circle.plane.is_none() && (top_circle.z - 22.0).abs() < 1e-6, "Circle sits on top surface z=22, not Depth 39: {top_circle:?}");

        // 2. Sloped 45° chamfer/bevel face in free orbit:
        //    hover sets hover_surface without fake "Origin" snap, and drag-release Rectangle commits
        //    aligned to the bevel face normal and positioned directly on the bevel surface.
        state.view.camera_mut(pane).eye = vec3(0.30, -0.22, 0.18);
        state.view.camera_mut(pane).target = vec3(0.10, 0.10, 0.02);
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Rect), z: 39.0, snap: true, ..Default::default() };
        });
        let inv_s2 = std::f32::consts::FRAC_1_SQRT_2;
        let bevel_hit = RayHit {
            element: elem,
            batch: 0,
            triangle: 1,
            t: 0.30,
            point: vec3(0.10, 0.06, 0.015),
            normal: vec3(0.0, -inv_s2, inv_s2),
            bary: [0.0, 0.0],
        };
        let expected_bevel = SketchPlane::from_point_normal([100.0, 60.0, 15.0], [0.0, -std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2]);
        let p_bevel = screen_3d(&state, rect, pane, [100.0, 60.0, 15.0]).unwrap();
        let p_bevel2 = screen_on(&state, rect, pane, Some(expected_bevel), [14.0, 8.0], 0.0).unwrap();
        let _ = handle(&mut cx, &ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: p_bevel, delta: dvec2(0.0, 0.0), mods: KeyModifiers::default(), buttons: 0 },
            hit: Some(bevel_hit),
        }, &state, pane);
        assert!(draft().hover_surface.is_some(), "hover on bevel face records hover_surface");
        assert!(draft().snapped.is_none(), "hover on 3D surface must not emit fake Origin snap: {:?}", draft().snapped);

        let _ = handle(&mut cx, &ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p_bevel, mods: KeyModifiers::default(), tap_count: 1 },
            hit: Some(bevel_hit),
        }, &state, pane);
        let _ = handle(&mut cx, &ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: p_bevel2, delta: p_bevel2 - p_bevel, mods: KeyModifiers::default(), buttons: 1 },
            hit: None,
        }, &state, pane);
        let bevel_acts = cx.capture_actions(|cx| {
            let _ = handle(cx, &ViewportInput {
                rect,
                kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p_bevel2, mods: KeyModifiers::default() },
                hit: None,
            }, &state, pane);
        });
        let bevel_rect = bevel_acts.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("Rect on 45° bevel face commits");
        let pl = bevel_rect.plane.expect("bevel rect has surface plane");
        let ndot = pl.normal[0] * expected_bevel.normal[0] + pl.normal[1] * expected_bevel.normal[1] + pl.normal[2] * expected_bevel.normal[2];
        assert!(ndot > 0.9999, "bevel rect normal aligns to bevel face: {pl:?}");
        assert!((pl.origin[0] - 100.0).abs() < 0.05 && (pl.origin[1] - 60.0).abs() < 0.05 && (pl.origin[2] - 15.0).abs() < 0.05, "bevel rect positioned on surface: {:?}", pl.origin);
        assert!(bevel_rect.z.abs() < 1e-6, "bevel rect sits flush at local z=0: {}", bevel_rect.z);
        session::with(|s| s.sketch = Default::default());
    }

    #[test]
    fn tab_textual_input_scales_rect_circle_polygon_and_spline_segments() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let mods = KeyModifiers::default();
        let mut state = AppState::default();
        state.plate.bed_min = [0.0, 0.0];
        state.plate.bed_max = [200.0, 200.0];
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Sketch));
        state.view.camera_mut(pane).eye = vec3(0.1, 0.1, 0.5);
        state.view.camera_mut(pane).target = vec3(0.1, 0.1, 0.0);
        state.view.camera_mut(pane).up = vec3(0.0, 1.0, 0.0);

        // 1. Mid-drag Rectangle: press Tab, release LMB (keeps textual input open), type 42 / 18, Enter.
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Rect), snap: false, ..Default::default() };
        });
        let p0 = screen(&state, rect, pane, [80.0, 80.0], 0.0).unwrap();
        let p1 = screen(&state, rect, pane, [100.0, 95.0], 0.0).unwrap();
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: p0, mods, tap_count: 1 }, hit: None }, &state, pane);
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: p1, delta: p1 - p0, mods, buttons: 1 }, hit: None }, &state, pane);
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, hit: None }, &state, pane);
        let up_acts = cx.capture_actions(|cx| {
            let _ = handle(cx, &ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p1, mods }, hit: None }, &state, pane);
        });
        assert!(up_acts.is_empty() && text_input_active(), "PointerUp after mid-drag Tab keeps sketch textual input open");
        assert!(handle_text_input(&mut cx, &state, "42"));
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, hit: None }, &state, pane);
        assert!(handle_text_input(&mut cx, &state, "18"));
        let live_rect = preview_shape(&draft(), None).expect("live Tab-scaled rect");
        assert!((live_rect.size[0] - 42.0).abs() < 1e-6 && (live_rect.size[1] - 18.0).abs() < 1e-6);
        let rect_acts = cx.capture_actions(|cx| {
            let _ = handle(cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, hit: None }, &state, pane);
        });
        let rect_sec = rect_acts.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("Enter commits exact Tab-scaled Rect");
        let sh = rect_sec.shape.expect("rect shape");
        assert!((sh.size[0] - 42.0).abs() < 1e-6 && (sh.size[1] - 18.0).abs() < 1e-6, "exact rect dims: {sh:?}");

        // 2. Circle hover: Tab -> type "30/2" -> Enter => exact R=15 mm.
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Circle), snap: false, ..Default::default() };
        });
        let pc = screen(&state, rect, pane, [110.0, 120.0], 0.0).unwrap();
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: pc, delta: dvec2(0.0, 0.0), mods, buttons: 0 }, hit: None }, &state, pane);
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, hit: None }, &state, pane);
        assert!(handle_text_input(&mut cx, &state, "30/2"));
        let circ_acts = cx.capture_actions(|cx| {
            let _ = handle(cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, hit: None }, &state, pane);
        });
        let circ_sec = circ_acts.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("Enter commits exact Tab-scaled Circle");
        let csh = circ_sec.shape.expect("circle shape");
        assert!((csh.size[0] - 15.0).abs() < 1e-6 && (csh.center[0] - 110.0).abs() < 1.0 && (csh.center[1] - 120.0).abs() < 1.0, "exact circle: {csh:?}");

        // 3. Polygon hover: Tab -> R=18 -> Tab -> Sides=8 -> Enter => exact 8-sided polygon.
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Polygon), sides: 6, snap: false, ..Default::default() };
        });
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, hit: None }, &state, pane);
        assert!(handle_text_input(&mut cx, &state, "18"));
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, hit: None }, &state, pane);
        assert!(handle_text_input(&mut cx, &state, "8"));
        let poly_acts = cx.capture_actions(|cx| {
            let _ = handle(cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, hit: None }, &state, pane);
        });
        let poly_sec = poly_acts.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("Enter commits exact Tab-scaled Polygon");
        let psh = poly_sec.shape.expect("polygon shape");
        assert_eq!(psh.sides, 8);
        assert!((psh.size[0] - 18.0).abs() < 1e-6);

        // 4. Spline segment: click [100, 100], Tab -> Len=25 -> Tab -> Angle=90 -> Enter => pushes [100, 125].
        session::with(|s| {
            s.sketch = SketchDraft { smooth: false, snap: false, ..Default::default() };
        });
        let ps = screen(&state, rect, pane, [100.0, 100.0], 0.0).unwrap();
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: ps, mods, tap_count: 1 }, hit: None }, &state, pane);
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, hit: None }, &state, pane);
        assert!(handle_text_input(&mut cx, &state, "25"));
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::Tab, mods, repeat: false }, hit: None }, &state, pane);
        assert!(handle_text_input(&mut cx, &state, "90"));
        let _ = handle(&mut cx, &ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, mods, repeat: false }, hit: None }, &state, pane);
        let pts = draft().points;
        assert_eq!(pts.len(), 2, "spline gained exact segment endpoint: {pts:?}");
        assert!((pts[1][0] - 100.0).abs() < 0.2 && (pts[1][1] - 125.0).abs() < 0.2, "exact segment endpoint [100, 125]: {:?}", pts[1]);
        session::with(|s| s.sketch = Default::default());
    }

    #[test]
    fn lathe_wall_drag_handle_updates_wall_and_snaps_solid_past_axis() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let front = SketchPlane {
            origin: [100.0, 100.0, 0.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        };
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        state.view.camera_mut(pane).eye = vec3(0.10, -0.15, 0.08);
        state.view.camera_mut(pane).target = vec3(0.10, 0.10, 0.02);
        state.plate.parts.push(PlatePart {
            object: "sketch1/lathe1".into(),
            script: "sketch1".into(),
            name: "lathe1".into(),
            element: Some(ElementId(0)),
            ..Default::default()
        });
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            points: vec![[12.0, 0.0], [16.0, 20.0], [10.0, 40.0]],
            z: 0.0,
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: Some(front),
            project: None,
        });
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "lathe1".into(),
            SketchMake::Lathe { of: "spline1".into(), wall: 2.0 },
        ));
        session::with(|s| s.sketch = Default::default());

        let screen_at_wall = |state: &AppState, knob: &LatheWallKnob, mm: f64| -> DVec2 {
            let pt = [knob.anchor[0] + knob.normal_2d[0] * mm, knob.anchor[1] + knob.normal_2d[1] * mm];
            screen_on(state, rect, pane, knob.plane, pt, knob.z).expect("drag target projects")
        };

        // 1. Selecting the 3D Lathe part exposes the spline wall handle directly beside the spline.
        state.scene_state.select_only(ElementId(0));
        let knob = lathe_wall_knob(&state, rect, pane, &draft()).expect("wall handle shown for selected open Lathe part");
        assert!((knob.wall - 2.0).abs() < 1e-6);
        assert!(knob.preview_curve.len() >= 2, "dashed offset wall preview line built");
        assert!(extrude_handle_at(&state, rect, pane, knob.at), "gizmo yields hit area to wall handle");
        assert!(matches!(hover_at(&state, rect, pane, knob.at, &draft()), Some(HoverWidget::LatheWall { wall, .. }) if (wall - 2.0).abs() < 1e-6));

        let down = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: knob.at, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(owns_input(&state, &down, pane));
        assert!(handle(&mut cx, &down, &state, pane).is_some());

        // Drag outward to +5.0 mm -> thickens outward wall live & commits on PointerUp.
        let out_pos = screen_at_wall(&state, &knob, 5.0);
        let mv = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: out_pos, delta: out_pos - knob.at, buttons: 1, mods: KeyModifiers::default() },
            hit: None,
        };
        let preview_actions = cx.capture_actions(|cx| { assert!(handle(cx, &mv, &state, pane).is_some()); });
        let preview_wall = preview_actions.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchPreview(Some(live))) => match live.remake.as_ref() {
                Some((_, SketchMake::Lathe { wall, .. })) => Some(*wall),
                _ => None,
            },
            _ => None,
        }).expect("dragging wall handle emits live SketchPreview");
        assert!((preview_wall - 5.0).abs() < 0.25, "expected ~5mm outward wall, got {preview_wall}");

        let up = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: out_pos, mods: KeyModifiers::default() },
            hit: None,
        };
        let commit_actions = cx.capture_actions(|cx| { assert!(handle(cx, &up, &state, pane).is_some()); });
        let commit_wall = commit_actions.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchRemake { make: SketchMake::Lathe { wall, .. }, .. }) => Some(*wall),
            _ => None,
        }).expect("releasing wall handle commits SketchRemake");
        assert!((commit_wall - preview_wall).abs() < 1e-6);

        // 2. Drag inward moderately (-2.5 mm) -> flips cleanly to negative (inward) wall thickness.
        let knob2 = lathe_wall_knob(&state, rect, pane, &draft()).expect("knob ready");
        let down2 = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: knob2.at, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(handle(&mut cx, &down2, &state, pane).is_some());
        let in_pos = screen_at_wall(&state, &knob2, -2.5);
        let mv_in = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: in_pos, delta: in_pos - knob2.at, buttons: 1, mods: KeyModifiers::default() }, hit: None };
        let up_in = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: in_pos, mods: KeyModifiers::default() }, hit: None };
        let _ = cx.capture_actions(|cx| { let _ = handle(cx, &mv_in, &state, pane); });
        let in_actions = cx.capture_actions(|cx| { let _ = handle(cx, &up_in, &state, pane); });
        let in_wall = in_actions.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchRemake { make: SketchMake::Lathe { wall, .. }, .. }) => Some(*wall),
            _ => None,
        }).expect("inward drag commits");
        assert!((in_wall + 2.5).abs() < 0.25, "inward drag gives -2.5mm wall thickness, got {in_wall}");

        // 3. Drag inward past the Z axis -> snaps cleanly to wall == 0.0 (closed Solid).
        let knob3 = lathe_wall_knob(&state, rect, pane, &draft()).expect("knob ready");
        let down3 = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: knob3.at, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(handle(&mut cx, &down3, &state, pane).is_some());
        let solid_pos = screen_at_wall(&state, &knob3, -(knob3.max_inward + 3.0));
        let mv_sol = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: solid_pos, delta: solid_pos - knob3.at, buttons: 1, mods: KeyModifiers::default() }, hit: None };
        let up_sol = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: solid_pos, mods: KeyModifiers::default() }, hit: None };
        let _ = cx.capture_actions(|cx| { let _ = handle(cx, &mv_sol, &state, pane); });
        let sol_actions = cx.capture_actions(|cx| { let _ = handle(cx, &up_sol, &state, pane); });
        let sol_wall = sol_actions.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
            Some(PartAction::SketchRemake { make: SketchMake::Lathe { wall, .. }, .. }) => Some(*wall),
            _ => None,
        }).expect("past-axis drag commits solid");
        assert_eq!(sol_wall, 0.0, "dragging inward past Z axis snaps to closed Solid (wall = 0.0)");

        // 4. Selecting the spline directly (instead of the part) also shows the handle; a closed spline does not.
        state.scene_state.clear_selection();
        session::with(|s| {
            s.sketch.selected = vec![("sketch1".into(), "spline1".into())];
            s.sketch.picked = Some(("sketch1".into(), "spline1".into()));
        });
        assert!(lathe_wall_knob(&state, rect, pane, &draft()).is_some(), "wall handle also shown when Lathe spline is selected");
        state.plate.sketches[0].closed = true;
        assert!(lathe_wall_knob(&state, rect, pane, &draft()).is_none(), "closed spline Lathe hides wall handle");
        session::with(|s| s.sketch = Default::default());
    }

    #[test]
    fn spline_editing_snaps_endpoints_axes_before_crossing_and_shift_disables_snap() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let front = SketchPlane {
            origin: [100.0, 100.0, 0.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        };
        let mut state = AppState::default();
        state.plate.bed_min = [0.0, 0.0];
        state.plate.bed_max = [200.0, 200.0];
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        // Straight-on Front elevation so 1 mm ≈ ~6-8 px and axis distances are clean.
        state.view.camera_mut(pane).eye = vec3(0.10, -0.15, 0.02);
        state.view.camera_mut(pane).target = vec3(0.10, 0.10, 0.02);

        // Existing open Front spline A (ends at [20, 20]), open Front spline B ([12, 10] -> [30, 20]),
        // and an open Floor spline C whose endpoint [115, 100, 0] meets Front plane at [15, 0].
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "splineA".into(),
            points: vec![[5.0, 35.0], [20.0, 20.0]],
            z: 0.0,
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: Some(front),
            project: None,
        });
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "splineB".into(),
            points: vec![[12.0, 10.0], [30.0, 20.0]],
            z: 0.0,
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: Some(front),
            project: None,
        });
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "floorC".into(),
            points: vec![[115.0, 120.0], [115.0, 100.0]],
            z: 0.0,
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        });

        let proj = |pt: [f64; 2]| screen_on(&state, rect, pane, Some(front), pt, 0.0).expect("projects");
        let per = per_mm_on(&state, rect, pane, Some(front), [12.0, 10.0], 0.0).expect("per_mm");

        // 1. Vertex drag connects splineB's endpoint [30, 20] cleanly onto splineA's endpoint [20, 20].
        let v1_s = proj([30.0, 20.0]);
        let near_a_end = proj([20.8, 20.4]);
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![("sketch1".into(), "splineB".into())];
            s.sketch.picked = Some(("sketch1".into(), "splineB".into()));
            s.sketch.picked_points = vec![1];
            s.sketch.change = Some(Change {
                kind: EditKind::Grab,
                points: true,
                held: true,
                axis: None,
                started: true,
                from: v1_s,
                to: v1_s,
                pivot: v1_s,
                from_plane: [30.0, 20.0],
                to_plane: [30.0, 20.0],
                per_mm: per,
                base: vec![state.plate.sketches[1].clone()],
                shift: false,
                tilt: TiltState::default(),
            });
        });
        let mv_connect = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: near_a_end, delta: near_a_end - v1_s, buttons: 1, mods: KeyModifiers::default() },
            hit: None,
        };
        assert!(handle(&mut cx, &mv_connect, &state, pane).is_some());
        let d_conn = draft();
        let sn = d_conn.snapped.as_ref().expect("snapped to splineA endpoint");
        assert_eq!(sn.kind, SnapKind::Endpoint);
        assert_eq!(sn.what, "Endpoint");
        assert_eq!(sn.at, [20.0, 20.0]);
        let moved = changed(&state, &d_conn);
        assert!((moved[0].points[1][0] - 20.0).abs() < 1e-6 && (moved[0].points[1][1] - 20.0).abs() < 1e-6, "connected cleanly: {:?}", moved[0].points[1]);

        // Holding Shift during the exact same vertex drag temporarily disables snapping.
        let mv_shift = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: near_a_end, delta: near_a_end - v1_s, buttons: 1, mods: KeyModifiers { shift: true, ..Default::default() } },
            hit: None,
        };
        assert!(handle(&mut cx, &mv_shift, &state, pane).is_some());
        let d_un = draft();
        assert!(d_un.snapped.is_none(), "Shift disables snapping");
        let un_moved = changed(&state, &d_un);
        assert!((un_moved[0].points[1][0] - 20.8).abs() < 0.15, "unsnapped vertex stays near raw 20.8, got {:?}", un_moved[0].points[1]);

        // 2. Dragging vertex 0 of splineB ([12, 10]) across the Z axis (u = 0) to u = -1.8 snaps
        //    onto the Z axis BEFORE crossing, both in free drag and along the X axis arm.
        let v0_s = proj([12.0, 10.0]);
        let past_z_s = proj([-1.8, 10.0]);
        for axis in [None, Some(Axis::X)] {
            session::with(|s| {
                s.sketch = SketchDraft::default();
                s.sketch.selected = vec![("sketch1".into(), "splineB".into())];
                s.sketch.picked = Some(("sketch1".into(), "splineB".into()));
                s.sketch.picked_points = vec![0];
                s.sketch.change = Some(Change {
                    kind: EditKind::Grab,
                    points: true,
                    held: true,
                    axis,
                    started: true,
                    from: v0_s,
                    to: v0_s,
                    pivot: v0_s,
                    from_plane: [12.0, 10.0],
                    to_plane: [12.0, 10.0],
                    per_mm: per,
                    base: vec![state.plate.sketches[1].clone()],
                    shift: false,
                    tilt: TiltState::default(),
                });
            });
            let mv_z = ViewportInput {
                rect,
                kind: ViewportInputKind::PointerMove { pos: past_z_s, delta: past_z_s - v0_s, buttons: 1, mods: KeyModifiers::default() },
                hit: None,
            };
            assert!(handle(&mut cx, &mv_z, &state, pane).is_some());
            let d_z = draft();
            let sn_z = d_z.snapped.as_ref().expect("snaps onto Z axis before crossing");
            assert_eq!(sn_z.what, "Z axis");
            assert_eq!(sn_z.kind, SnapKind::AxisV);
            assert!(matches!(sn_z.guide, Some(SnapGuide::Segment { axis: Some(Axis::Z), .. })));
            let mv_pts = changed(&state, &d_z);
            assert!(mv_pts[0].points[0][0].abs() < 1e-6, "vertex stopped cleanly on Z axis (u=0) for axis={axis:?}: {:?}", mv_pts[0].points[0]);
        }

        // Pulling clearly far past the Z axis breaks free to negative u.
        let far_neg_s = proj([-12.0, 10.0]);
        let mv_far = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: far_neg_s, delta: far_neg_s - v0_s, buttons: 1, mods: KeyModifiers::default() },
            hit: None,
        };
        assert!(handle(&mut cx, &mv_far, &state, pane).is_some());
        let far_pts = changed(&state, &draft());
        assert!(far_pts[0].points[0][0] < -8.0, "pulling well past Z axis releases cleanly: {:?}", far_pts[0].points[0]);

        // 3. Moving WHOLE splineB connects its endpoint to splineA's endpoint AND stops its
        //    leftmost vertex on the Z axis before crossing.
        let mid_b = proj([21.0, 15.0]);
        let move_to_connect = proj([11.3, 15.2]); // raw delta [-9.7, +0.2] -> endpoint [30, 20] lands near [20.3, 20.2]
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![("sketch1".into(), "splineB".into())];
            s.sketch.change = Some(Change {
                kind: EditKind::Grab,
                points: false,
                held: true,
                axis: None,
                started: true,
                from: mid_b,
                to: mid_b,
                pivot: mid_b,
                from_plane: [21.0, 15.0],
                to_plane: [21.0, 15.0],
                per_mm: per,
                base: vec![state.plate.sketches[1].clone()],
                shift: false,
                tilt: TiltState::default(),
            });
        });
        let mv_whole = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: move_to_connect, delta: move_to_connect - mid_b, buttons: 1, mods: KeyModifiers::default() },
            hit: None,
        };
        assert!(handle(&mut cx, &mv_whole, &state, pane).is_some());
        let d_w = draft();
        assert_eq!(d_w.snapped.as_ref().map(|s| s.kind), Some(SnapKind::Endpoint));
        let w_pts = changed(&state, &d_w);
        assert!((w_pts[0].points[1][0] - 20.0).abs() < 1e-6 && (w_pts[0].points[1][1] - 20.0).abs() < 1e-6, "whole spline connected endpoint: {:?}", w_pts[0].points);

        // Moving whole splineB leftward so leftmost vertex [12, 10] starts crossing Z axis (-1.5) catches on u = 0!
        let move_to_z = proj([7.5, 15.0]); // raw delta [-13.5, 0] -> vertex 0 wants [-1.5, 10]
        let mv_wz = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: move_to_z, delta: move_to_z - mid_b, buttons: 1, mods: KeyModifiers::default() },
            hit: None,
        };
        assert!(handle(&mut cx, &mv_wz, &state, pane).is_some());
        let wz_pts = changed(&state, &draft());
        assert!(wz_pts[0].points[0][0].abs() < 1e-6, "whole spline leftmost vertex catches Z axis before crossing: {:?}", wz_pts[0].points);

        // 4. Cross-plane 3D endpoint snap: sketching from Front view snaps to Floor spline C's endpoint [115, 100, 0] -> [15, 0].
        state.view.camera_mut(pane).eye = vec3(0.10, -0.30, 0.0);
        state.view.camera_mut(pane).target = vec3(0.10, 0.10, 0.0);
        state.view.camera_mut(pane).up = vec3(0.0, 0.0, 1.0);
        state.tool = Tool::Sketch;
        session::with(|s| {
            s.sketch = SketchDraft { z: 0.0, snap: true, ..Default::default() };
        });
        let near_floor_end = screen_on(&state, rect, pane, Some(front), [15.4, 0.3], 0.0).expect("projects");
        let (pt_cross, sn_cross) = snap_point(&state, rect, pane, Some(front), 0.0, [15.4, 0.3], &SnapCtx::default());
        assert_eq!(pt_cross, [15.0, 0.0], "cross-plane 3D endpoint snaps cleanly");
        assert_eq!(sn_cross.as_ref().map(|s| s.kind), Some(SnapKind::Endpoint));

        // 5. Clicking with Shift held in Sketch mode places an unsnapped fractional point instead of
        //    snapping or dropping the click.
        let shift_down = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: near_floor_end, mods: KeyModifiers { shift: true, ..Default::default() }, tap_count: 1 },
            hit: None,
        };
        assert!(owns_input(&state, &shift_down, pane));
        assert!(handle(&mut cx, &shift_down, &state, pane).is_some());
        let placed = draft().points;
        assert_eq!(placed.len(), 1, "Shift+click still places spline point");
        assert!((placed[0][0] - 15.4).abs() < 0.15 && (placed[0][1] - 0.3).abs() < 0.15, "Shift+click places exact unsnapped coords: {placed:?}");

        session::with(|s| s.sketch = Default::default());
    }

    #[test]
    fn open_break_sheet_thickness_handle_and_bidirectional_surface_extrude() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) };
        let pane = PaneId::PLATE_ZERO;
        let mut state = AppState::default();
        state.view.camera_mut(pane).eye = vec3(0.35, -0.35, 0.28);
        state.view.camera_mut(pane).target = vec3(0.15, 0.15, 0.02);

        // 1. Open/Break reverses Close on a selected closed spline.
        state.plate.sketches = vec![
            SketchSpline {
                instance: "sketch1".into(),
                name: "open1".into(),
                points: vec![[100.0, 100.0], [120.0, 115.0], [140.0, 100.0]],
                z: 0.0,
                smooth: true,
                closed: false,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: None,
                project: None,
            },
            SketchSpline {
                instance: "sketch1".into(),
                name: "surf_circ".into(),
                points: vec![[142.0, 150.0], [150.0, 158.0], [158.0, 150.0], [150.0, 142.0]],
                z: 20.0,
                smooth: true,
                closed: true,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: None,
                project: None,
            },
        ];
        state.plate.parts.push(PlatePart {
            object: "box1/box1".into(),
            script: "box1".into(),
            name: "box1".into(),
            min_mm: [130.0, 130.0, 0.0],
            max_mm: [170.0, 170.0, 20.0],
            ..Default::default()
        });

        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![("sketch1".into(), "open1".into())];
        });
        let close_actions = cx.capture_actions(|cx| {
            assert!(close_selected(cx, &state));
        });
        assert!(close_actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchSet { splines, .. }) if splines[0].closed)));
        state.plate.sketches[0].closed = true;
        let open_actions = cx.capture_actions(|cx| {
            assert!(open_selected(cx, &state));
        });
        assert!(open_actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchSet { splines, .. }) if !splines[0].closed)));
        state.plate.sketches[0].closed = false;

        // 2. Open spline has a bidirectional lift_arrow -> dragging DOWN emits negative-height flat sheet.
        state.ui.gizmo_handles.extrude = true;
        let (_, tip, _) = lift_arrow(&state, rect, pane, &draft()).expect("open spline shows lift arrow");
        let down = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: tip, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        assert!(owns_input(&state, &down, pane));
        assert!(handle(&mut cx, &down, &state, pane).is_some());
        let dn_pos = tip + dvec2(0.0, 48.0);
        let mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: dn_pos, delta: dvec2(0.0, 48.0), buttons: 1, mods: KeyModifiers::default() }, hit: None };
        assert!(handle(&mut cx, &mv, &state, pane).is_some());
        assert!(draft().lift.as_ref().unwrap().height < -1.0, "dragging down gives negative height");
        let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: dn_pos, mods: KeyModifiers::default() }, hit: None };
        let sheet_actions = cx.capture_actions(|cx| { handle(cx, &up, &state, pane); });
        assert!(sheet_actions.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchMake { make: SketchMake::Wall { sheet: true, height, .. }, .. }) if *height < -1.0
        )), "open spline drag down creates negative-height flat sheet");

        // 3. Flat sheet exposes SheetThicknessKnob -> dragging perpendicularly extrudes it into a solid (sheet: false).
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "sheet1".into(),
            SketchMake::Wall { of: "open1".into(), rim: "rim1".into(), height: 14.0, thickness: 2.0, outward: true, sheet: true, taper: [1.0, 1.0] },
        ));
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![("sketch1".into(), "open1".into())];
        });
        let sknob = sheet_thickness_knob(&state, rect, pane, &draft()).expect("flat sheet exposes thickness extrude handle");
        assert!(sknob.is_sheet);
        assert!(matches!(hover_at(&state, rect, pane, sknob.at, &draft()), Some(HoverWidget::SheetThickness { is_sheet: true, .. })));
        let s_dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: sknob.at, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        assert!(handle(&mut cx, &s_dn, &state, pane).is_some());
        let drag_to = screen_on(&state, rect, pane, sknob.plane, [sknob.anchor[0] + sknob.normal_2d[0] * 5.0, sknob.anchor[1] + sknob.normal_2d[1] * 5.0], sknob.z_mid).unwrap();
        let s_mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: drag_to, delta: drag_to - sknob.at, buttons: 1, mods: KeyModifiers::default() }, hit: None };
        assert!(handle(&mut cx, &s_mv, &state, pane).is_some());
        let s_up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: drag_to, mods: KeyModifiers::default() }, hit: None };
        let solid_actions = cx.capture_actions(|cx| { handle(cx, &s_up, &state, pane); });
        assert!(solid_actions.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchRemake { make: SketchMake::Wall { sheet: false, thickness, .. }, .. }) if (*thickness - 5.0).abs() < 0.6
        )), "dragging sheet handle converts flat sheet into solid");

        // 4. Surface-drawn circle detects host box: drag DOWN -> SketchSurfaceExtrude(<0), drag UP -> SketchSurfaceExtrude(>0).
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![("sketch1".into(), "surf_circ".into())];
        });
        assert_eq!(surface_host_of(&state, &draft(), &state.plate.sketches[1]).as_deref(), Some("box1/box1"));
        for (dy, expect_neg) in [(50.0, true), (-50.0, false)] {
            session::with(|s| {
                s.sketch.selected = vec![("sketch1".into(), "surf_circ".into())];
                s.sketch.lift = None;
            });
            let (_, tip, _) = lift_arrow(&state, rect, pane, &draft()).expect("surface circle lift arrow");
            let dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: tip, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
            assert!(handle(&mut cx, &dn, &state, pane).is_some());
            let mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: tip + dvec2(0.0, dy), delta: dvec2(0.0, dy), buttons: 1, mods: KeyModifiers::default() }, hit: None };
            assert!(handle(&mut cx, &mv, &state, pane).is_some());
            let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: tip + dvec2(0.0, dy), mods: KeyModifiers::default() }, hit: None };
            let acts = cx.capture_actions(|cx| { handle(cx, &up, &state, pane); });
            assert!(acts.iter().any(|a| matches!(
                a.downcast_ref::<PartAction>(),
                Some(PartAction::SketchSurfaceExtrude { target, height, .. }) if target == "box1/box1" && if expect_neg { *height < -1.0 } else { *height > 1.0 }
            )), "surface circle drag dy={dy} emits SketchSurfaceExtrude (expect_neg={expect_neg})");
        }

        session::with(|s| s.sketch = Default::default());
    }

    /// Interactive viewport verification for Arc (3-Point, Center, Tangent + grips/round-trip)
    /// and all shape creation methods: Circle (Center, 2-Point, 3-Point, Tangent LLL & 2T+Pt),
    /// Rectangle (Center, 3-Point), Polygon (Circumscribed, Edge), plus Backspace/Escape handling.
    #[test]
    fn arc_and_creation_modes_interactive_viewport_workflows() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        state.view.camera_mut(pane).eye = vec3(0.10, 0.10, 0.45);
        state.view.camera_mut(pane).target = vec3(0.10, 0.10, 0.0);
        state.view.camera_mut(pane).up = vec3(0.0, 1.0, 0.0);
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Sketch));
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(900.0, 650.0) };
        let click_at = |cx: &mut Cx, state: &AppState, pt: [f64; 2]| -> Vec<Action> {
            let sp = screen_on(state, rect, pane, None, pt, 0.0).expect("bed point on screen");
            let mut out = Vec::new();
            let mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: sp, delta: dvec2(0.0, 0.0), buttons: 0, mods: KeyModifiers::default() }, hit: None };
            out.extend(cx.capture_actions(|cx| { handle(cx, &mv, state, pane); }));
            let dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: sp, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
            out.extend(cx.capture_actions(|cx| { handle(cx, &dn, state, pane); }));
            let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: sp, mods: KeyModifiers::default() }, hit: None };
            out.extend(cx.capture_actions(|cx| { handle(cx, &up, state, pane); }));
            out
        };
        let extract_added = |acts: &[Action]| -> Option<SketchSection> {
            acts.iter().find_map(|a| match a.downcast_ref::<PartAction>() {
                Some(PartAction::SketchAdd { section, .. }) => Some(section.clone()),
                _ => None,
            })
        };

        let click_at_mods = |cx: &mut Cx, state: &AppState, pt: [f64; 2], mods: KeyModifiers| -> Vec<Action> {
            let sp = screen_on(state, rect, pane, None, pt, 0.0).expect("bed point on screen");
            let mut out = Vec::new();
            let mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: sp, delta: dvec2(0.0, 0.0), buttons: 0, mods }, hit: None };
            out.extend(cx.capture_actions(|cx| { handle(cx, &mv, state, pane); }));
            let dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: sp, mods, tap_count: 1 }, hit: None };
            out.extend(cx.capture_actions(|cx| { handle(cx, &dn, state, pane); }));
            let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: sp, mods }, hit: None };
            out.extend(cx.capture_actions(|cx| { handle(cx, &up, state, pane); }));
            out
        };
        let shift_mods = KeyModifiers { shift: true, ..Default::default() };

        // 1a. Circle/Ellipse: Center default draws free ellipse (click-move-click)
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Circle), circle_mode: CircleMode::Center, snap: false, ..Default::default() };
        });
        assert!(extract_added(&click_at(&mut cx, &state, [100.0, 100.0])).is_none());
        assert_eq!(draft().shape_points.len(), 1);
        let c1e = extract_added(&click_at(&mut cx, &state, [130.0, 115.0])).expect("2nd click commits center ellipse");
        let sh1e = c1e.shape.expect("ellipse shape");
        assert!(c1e.closed && sh1e.kind == ShapeKind::Circle && !sh1e.is_circular());
        let (rx1e, ry1e) = sh1e.radii();
        assert!((sh1e.center[0] - 100.0).abs() < 0.2 && (sh1e.center[1] - 100.0).abs() < 0.2 && (rx1e - 30.0).abs() < 0.2 && (ry1e - 15.0).abs() < 0.2);

        // 1b. Circle: Center + Shift locks to exact circle
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Circle), circle_mode: CircleMode::Center, snap: false, ..Default::default() };
        });
        assert!(extract_added(&click_at(&mut cx, &state, [100.0, 100.0])).is_none());
        let c1 = extract_added(&click_at_mods(&mut cx, &state, [120.0, 110.0], shift_mods)).expect("Shift 2nd click commits exact center circle");
        let sh1 = c1.shape.expect("circle shape");
        assert!(c1.closed && sh1.kind == ShapeKind::Circle && sh1.is_circular());
        assert!((sh1.center[0] - 100.0).abs() < 0.2 && (sh1.center[1] - 100.0).abs() < 0.2 && (sh1.size[0] - 20.0).abs() < 0.2);

        // 2a. Circle/Ellipse: 2-Point default draws bounding-box ellipse
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Circle), circle_mode: CircleMode::TwoPoint, snap: false, ..Default::default() };
        });
        assert!(extract_added(&click_at(&mut cx, &state, [80.0, 90.0])).is_none());
        let c2e = extract_added(&click_at(&mut cx, &state, [120.0, 110.0])).expect("2-point ellipse commits");
        let sh2e = c2e.shape.expect("2-pt ellipse");
        let (rx2e, ry2e) = sh2e.radii();
        assert!(!sh2e.is_circular() && (sh2e.center[0] - 100.0).abs() < 0.2 && (sh2e.center[1] - 100.0).abs() < 0.2 && (rx2e - 20.0).abs() < 0.2 && (ry2e - 10.0).abs() < 0.2);

        // 2b. Circle: 2-Point + Shift locks to exact circle
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Circle), circle_mode: CircleMode::TwoPoint, snap: false, ..Default::default() };
        });
        assert!(extract_added(&click_at(&mut cx, &state, [80.0, 100.0])).is_none());
        let c2 = extract_added(&click_at_mods(&mut cx, &state, [120.0, 100.0], shift_mods)).expect("2-point Shift circle commits");
        let sh2 = c2.shape.expect("2-pt circle");
        assert!(sh2.is_circular() && (sh2.center[0] - 100.0).abs() < 0.2 && (sh2.center[1] - 100.0).abs() < 0.2 && (sh2.size[0] - 20.0).abs() < 0.2);

        // 2c. Rect: Corner default draws rect; Shift locks to square
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Rect), rect_mode: RectMode::Corner, snap: false, ..Default::default() };
        });
        assert!(extract_added(&click_at(&mut cx, &state, [80.0, 80.0])).is_none());
        let r_free = extract_added(&click_at(&mut cx, &state, [120.0, 100.0])).expect("free rect commits");
        let shr = r_free.shape.expect("rect shape");
        assert!((shr.size[0] - 40.0).abs() < 0.3 && (shr.size[1] - 20.0).abs() < 0.3);

        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Rect), rect_mode: RectMode::Corner, snap: false, ..Default::default() };
        });
        assert!(extract_added(&click_at(&mut cx, &state, [80.0, 80.0])).is_none());
        let r_sq = extract_added(&click_at_mods(&mut cx, &state, [120.0, 100.0], shift_mods)).expect("Shift square commits");
        let shsq = r_sq.shape.expect("square shape");
        assert!((shsq.size[0] - 40.0).abs() < 0.3 && (shsq.size[1] - 40.0).abs() < 0.3);
        assert!((shsq.center[0] - 100.0).abs() < 0.3 && (shsq.center[1] - 100.0).abs() < 0.3);

        // 3. Circle: 3-Point + Backspace undo + Escape cancel (keeps Tool::Sketch)
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Circle), circle_mode: CircleMode::ThreePoint, snap: false, ..Default::default() };
        });
        click_at(&mut cx, &state, [120.0, 100.0]);
        click_at(&mut cx, &state, [100.0, 120.0]);
        assert_eq!(draft().shape_points.len(), 2);
        // Backspace removes point 2
        let bs = ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::Backspace, mods: KeyModifiers::default(), repeat: false }, hit: None };
        handle(&mut cx, &bs, &state, pane);
        assert_eq!(draft().shape_points.len(), 1);
        // Escape cancels in-progress shape without emitting SetTool(Select)
        let esc = ViewportInput { rect, kind: ViewportInputKind::KeyDown { key: KeyCode::Escape, mods: KeyModifiers::default(), repeat: false }, hit: None };
        let esc_acts = cx.capture_actions(|cx| { handle(cx, &esc, &state, pane); });
        assert!(draft().shape_points.is_empty());
        assert!(!esc_acts.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Select)))));
        // Now place all 3 points cleanly
        click_at(&mut cx, &state, [120.0, 100.0]);
        click_at(&mut cx, &state, [100.0, 120.0]);
        let c3 = extract_added(&click_at(&mut cx, &state, [80.0, 100.0])).expect("3-point circle commits");
        let sh3 = c3.shape.expect("3-pt circle");
        assert!((sh3.center[0] - 100.0).abs() < 0.3 && (sh3.center[1] - 100.0).abs() < 0.3 && (sh3.size[0] - 20.0).abs() < 0.3);

        // 4. Circle: Tangent (LLL incircle of a 30-40-50 right triangle -> center (110, 110), r = 10)
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "tri".into(),
            z: 0.0,
            points: vec![[100.0, 100.0], [130.0, 100.0], [100.0, 140.0]],
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        });
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Circle), circle_mode: CircleMode::Tangent, snap: false, ..Default::default() };
        });
        assert!(extract_added(&click_at(&mut cx, &state, [115.0, 100.0])).is_none());
        assert!(extract_added(&click_at(&mut cx, &state, [100.0, 120.0])).is_none());
        assert_eq!(draft().tangent_refs.len(), 2);
        let ct = extract_added(&click_at(&mut cx, &state, [115.0, 120.0])).expect("3-tangent circle commits");
        let sht = ct.shape.expect("tangent circle");
        assert!((sht.center[0] - 110.0).abs() < 0.5 && (sht.center[1] - 110.0).abs() < 0.5 && (sht.size[0] - 10.0).abs() < 0.5, "got {sht:?}");

        // 4b. Circle: Tangent (2-tangent + open-space point)
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Circle), circle_mode: CircleMode::Tangent, snap: false, ..Default::default() };
        });
        click_at(&mut cx, &state, [115.0, 100.0]);
        click_at(&mut cx, &state, [100.0, 120.0]);
        let ct2 = extract_added(&click_at(&mut cx, &state, [108.0, 108.0])).expect("2-tangent + point circle commits");
        let sht2 = ct2.shape.expect("2T+pt circle");
        assert!((sht2.center[0] - 100.0 - sht2.size[0]).abs() < 0.5 && (sht2.center[1] - 100.0 - sht2.size[0]).abs() < 0.5);

        // 5. Arc: 3-Point -> open ShapeKind::Arc, round-trips via to_text/from_text, editable grips
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Arc), arc_mode: ArcMode::ThreePoint, snap: false, ..Default::default() };
        });
        click_at(&mut cx, &state, [120.0, 100.0]);
        click_at(&mut cx, &state, [80.0, 100.0]);
        let a3 = extract_added(&click_at(&mut cx, &state, [100.0, 120.0])).expect("3-point arc commits");
        assert!(!a3.closed, "arc must be open");
        let sha3 = a3.shape.expect("arc shape");
        assert_eq!(sha3.kind, ShapeKind::Arc);
        assert!((sha3.center[0] - 100.0).abs() < 0.3 && (sha3.center[1] - 100.0).abs() < 0.3 && (sha3.size[0] - 20.0).abs() < 0.3);
        let rt = SketchShape::from_text(&sha3.to_text()).expect("arc round-trips via text");
        assert_eq!(rt.kind, ShapeKind::Arc);
        assert!((rt.size[0] - sha3.size[0]).abs() < 1e-2 && (rt.size[1] - sha3.size[1]).abs() < 1e-2);
        let gs = grips(&sha3);
        assert_eq!(gs.len(), 3);
        let grown = gripped(&sha3, Grip::Radius, [100.0, 130.0]);
        assert!((grown.size[0] - 30.0).abs() < 0.3);
        let extended = gripped(&sha3, Grip::ArcEnd, [100.0, 80.0]);
        assert!(extended.size[1].abs() > sha3.size[1].abs());

        // 6. Arc: Center -> Center + Start + End
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Arc), arc_mode: ArcMode::Center, snap: false, ..Default::default() };
        });
        click_at(&mut cx, &state, [100.0, 100.0]);
        click_at(&mut cx, &state, [120.0, 100.0]);
        let ac = extract_added(&click_at(&mut cx, &state, [100.0, 120.0])).expect("center arc commits");
        let shac = ac.shape.expect("center arc shape");
        assert!(!ac.closed && shac.kind == ShapeKind::Arc);
        assert!((shac.size[0] - 20.0).abs() < 0.3 && (shac.size[1] - 90.0).abs() < 2.0);

        // 7. Arc: Tangent off an existing open horizontal line endpoint (even when draft.z != line.z!)
        state.plate.sketches.clear();
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "base_line".into(),
            z: 0.0,
            points: vec![[70.0, 100.0], [100.0, 100.0]],
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        });
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Arc), arc_mode: ArcMode::Tangent, z: 10.0, snap: false, ..Default::default() };
        });
        assert!(extract_added(&click_at(&mut cx, &state, [100.0, 100.0])).is_none());
        assert_eq!(draft().tangent_refs.len(), 1);
        assert!(draft().tangent_refs[0].at_endpoint, "snapped to open line endpoint");
        let at_sec = extract_added(&click_at(&mut cx, &state, [115.0, 115.0])).expect("tangent arc commits");
        assert!((at_sec.z - 0.0).abs() < 1e-6, "adopted existing line's Z height");
        let shat = at_sec.shape.expect("tangent arc shape");
        assert!(!at_sec.closed && shat.kind == ShapeKind::Arc);
        assert!((shat.center[0] - 100.0).abs() < 0.5 && (shat.center[1] - 115.0).abs() < 0.5 && (shat.size[0] - 15.0).abs() < 0.5);

        // 8. Rect (Center & 3-Point) and Polygon (Edge)
        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Rect), rect_mode: RectMode::Center, snap: false, ..Default::default() };
        });
        click_at(&mut cx, &state, [100.0, 100.0]);
        let rc = extract_added(&click_at(&mut cx, &state, [115.0, 110.0])).expect("center rect commits");
        let shrc = rc.shape.expect("center rect");
        assert!((shrc.size[0] - 30.0).abs() < 0.3 && (shrc.size[1] - 20.0).abs() < 0.3);

        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Rect), rect_mode: RectMode::ThreePoint, snap: false, ..Default::default() };
        });
        click_at(&mut cx, &state, [100.0, 100.0]);
        click_at(&mut cx, &state, [120.0, 120.0]);
        let r3 = extract_added(&click_at(&mut cx, &state, [110.0, 130.0])).expect("3-point rect commits");
        let shr3 = r3.shape.expect("3-point rect");
        assert!((shr3.turn - 45.0).abs() < 1.5);

        session::with(|s| {
            s.sketch = SketchDraft { shape: Some(ShapeKind::Polygon), sides: 4, poly_mode: PolyMode::Edge, snap: false, ..Default::default() };
        });
        click_at(&mut cx, &state, [100.0, 100.0]);
        let pe = extract_added(&click_at(&mut cx, &state, [120.0, 100.0])).expect("edge polygon commits");
        let shpe = pe.shape.expect("edge polygon");
        assert!((shpe.center[0] - 110.0).abs() < 0.5 && (shpe.center[1] - 110.0).abs() < 0.5);

        session::with(|s| s.sketch = Default::default());
    }

    #[test]
    fn multi_select_batch_extrude_surface_and_standalone() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        state.view.camera_mut(pane).eye = vec3(0.05, -0.22, 0.28);
        state.view.camera_mut(pane).target = vec3(0.10, 0.10, 0.02);
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(900.0, 650.0) };

        // Host solid: 80 × 80 × 20 mm box spanning x=[60..140], y=[60..140], z=[0..20].
        state.plate.parts.push(PlatePart {
            object: "box1/box1".into(),
            script: "box1".into(),
            name: "box1".into(),
            min_mm: [60.0, 60.0, 0.0],
            max_mm: [140.0, 140.0, 20.0],
            ..Default::default()
        });

        let make_circle = |inst: &str, name: &str, cx_mm: f64, cy_mm: f64, r: f64, z: f64| -> SketchSpline {
            let pts: Vec<[f64; 2]> = (0..12)
                .map(|i| {
                    let a = i as f64 / 12.0 * std::f64::consts::TAU;
                    [cx_mm + r * a.cos(), cy_mm + r * a.sin()]
                })
                .collect();
            SketchSpline {
                instance: inst.into(),
                name: name.into(),
                z,
                points: pts,
                smooth: true,
                closed: true,
                handles: Vec::new(),
                shape: Some(SketchShape { kind: ShapeKind::Circle, center: [cx_mm, cy_mm], size: [r, r], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 }),
                text: None,
                plane: None,
                project: None,
            }
        };

        // Four arrayed circles on the top face (z = 20 mm) of box1.
        for (i, x) in [75.0, 92.0, 108.0, 125.0].into_iter().enumerate() {
            state.plate.sketches.push(make_circle("sketch1", &format!("c{}", i + 1), x, 100.0, 5.0, 20.0));
        }
        // Three standalone circles on the floor (z = 0 mm) spanning two sketches.
        state.plate.sketches.push(make_circle("sketch1", "f1", 20.0, 20.0, 6.0, 0.0));
        state.plate.sketches.push(make_circle("sketch1", "f2", 40.0, 20.0, 6.0, 0.0));
        state.plate.sketches.push(make_circle("sketch2", "f3", 60.0, 20.0, 6.0, 0.0));

        let surf_keys: Vec<Key> = (1..=4).map(|i| ("sketch1".into(), format!("c{i}"))).collect();

        // 1. Multi-selecting 4 surface-hosted circles exposes lift_arrow at their combined centroid,
        //    detects shared surface host, and dragging DOWN / UP emits ONE SketchSurfaceExtrudeMany!
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = surf_keys.clone();
        });
        state.ui.gizmo_handles.extrude = true;
        assert_eq!(selected_surface_host(&state, &draft()).as_deref(), Some("box1/box1"));
        let (foot, tip, h0) = lift_arrow(&state, rect, pane, &draft()).expect("4-circle multi-select shows lift arrow");
        assert!(h0.abs() < 1e-6);
        let off_batch = axis_rect_center_offset(per_mm_on(&state, rect, pane, None, [100.0, 100.0], 20.0).unwrap());
        let expected_foot = screen_on(&state, rect, pane, None, [100.0, 100.0], 20.0).unwrap() + off_batch;
        assert!((foot - expected_foot).length() < 1.0, "lift arrow anchored at combined centroid + planar axes rectangle center");
        assert!(extrude_handle_at(&state, rect, pane, tip));
        assert!(matches!(hover_at(&state, rect, pane, tip, &draft()), Some(HoverWidget::Height { fresh: true, .. })));

        for (dy, expect_neg) in [(54.0, true), (-54.0, false)] {
            session::with(|s| {
                s.sketch.selected = surf_keys.clone();
                s.sketch.lift = None;
            });
            let (_, tip, _) = lift_arrow(&state, rect, pane, &draft()).expect("lift arrow");
            let dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: tip, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
            assert!(owns_input(&state, &dn, pane));
            assert!(handle(&mut cx, &dn, &state, pane).is_some());
            {
                let d_live = draft();
                let l = d_live.lift.as_ref().expect("lift drag active");
                assert_eq!(l.extra_makes.len(), 3, "lift carries all 4 splines in batch");
                assert_eq!(l.surface_target.as_deref(), Some("box1/box1"));
            }
            let mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: tip + dvec2(0.0, dy), delta: dvec2(0.0, dy), buttons: 1, mods: KeyModifiers::default() }, hit: None };
            assert!(handle(&mut cx, &mv, &state, pane).is_some());
            let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: tip + dvec2(0.0, dy), mods: KeyModifiers::default() }, hit: None };
            let acts = cx.capture_actions(|cx| { handle(cx, &up, &state, pane); });
            assert!(acts.iter().any(|a| matches!(
                a.downcast_ref::<PartAction>(),
                Some(PartAction::SketchSurfaceExtrudeMany { splines, target, height })
                    if splines.len() == 4
                        && target == "box1/box1"
                        && if expect_neg { *height < -1.0 } else { *height > 1.0 }
            )), "4-circle drag dy={dy} emits one atomic SketchSurfaceExtrudeMany (expect_neg={expect_neg}): {acts:?}");
        }

        // 2. Standalone same-sketch multi-select -> emits SketchMakeMany with 2 Extrudes.
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![("sketch1".into(), "f1".into()), ("sketch1".into(), "f2".into())];
        });
        assert!(selected_surface_host(&state, &draft()).is_none());
        let (_, tip, _) = lift_arrow(&state, rect, pane, &draft()).expect("standalone batch lift arrow");
        let dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: tip, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        assert!(handle(&mut cx, &dn, &state, pane).is_some());
        let mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: tip + dvec2(0.0, -54.0), delta: dvec2(0.0, -54.0), buttons: 1, mods: KeyModifiers::default() }, hit: None };
        assert!(handle(&mut cx, &mv, &state, pane).is_some());
        let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: tip + dvec2(0.0, -54.0), mods: KeyModifiers::default() }, hit: None };
        let acts = cx.capture_actions(|cx| { handle(cx, &up, &state, pane); });
        assert!(acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchMakeMany { instance, makes })
                if instance == "sketch1"
                    && makes.len() == 2
                    && makes.iter().all(|m| matches!(m, SketchMake::Extrude { height, .. } if *height > 1.0))
        )), "same-sketch standalone batch emits SketchMakeMany: {acts:?}");

        // 3. Standalone cross-sketch multi-select -> emits SketchMakeBatch across both sketches.
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![
                ("sketch1".into(), "f1".into()),
                ("sketch1".into(), "f2".into()),
                ("sketch2".into(), "f3".into()),
            ];
        });
        let (_, tip, _) = lift_arrow(&state, rect, pane, &draft()).expect("cross-sketch batch lift arrow");
        let dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: tip, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        assert!(handle(&mut cx, &dn, &state, pane).is_some());
        let mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: tip + dvec2(0.0, -54.0), delta: dvec2(0.0, -54.0), buttons: 1, mods: KeyModifiers::default() }, hit: None };
        assert!(handle(&mut cx, &mv, &state, pane).is_some());
        let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: tip + dvec2(0.0, -54.0), mods: KeyModifiers::default() }, hit: None };
        let acts = cx.capture_actions(|cx| { handle(cx, &up, &state, pane); });
        assert!(acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchMakeBatch { batches })
                if batches.len() == 2 && batches[0].1.len() == 2 && batches[1].1.len() == 1
        )), "cross-sketch standalone batch emits SketchMakeBatch: {acts:?}");

        session::with(|s| s.sketch = Default::default());
    }

    #[test]
    fn selected_sheet_direct_gizmos_side_on_drag_fill_solid_and_tab_numeric_entry() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) };
        let pane = PaneId::PLATE_ZERO;
        let mut state = AppState::default();
        let sheet_el = ElementId::from_index(0);
        let closed_sheet_el = ElementId::from_index(1);
        state.plate.sketches = vec![
            SketchSpline {
                instance: "sketch1".into(),
                name: "open1".into(),
                points: vec![[100.0, 100.0], [120.0, 110.0], [140.0, 100.0]],
                z: 0.0,
                smooth: true,
                closed: false,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: None,
                project: None,
            },
            SketchSpline {
                instance: "sketch1".into(),
                name: "closed1".into(),
                points: vec![[100.0, 100.0], [130.0, 100.0], [130.0, 130.0], [100.0, 130.0]],
                z: 0.0,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: None,
                project: None,
            },
        ];
        state.plate.parts = vec![
            PlatePart {
                object: "sketch1/sheet1".into(),
                script: "sketch1".into(),
                name: "sheet1".into(),
                element: Some(sheet_el),
                printed: false,
                min_mm: [100.0, 100.0, 0.0],
                max_mm: [140.0, 110.0, 30.0],
                ..Default::default()
            },
            PlatePart {
                object: "sketch1/sheet2".into(),
                script: "sketch1".into(),
                name: "sheet2".into(),
                element: Some(closed_sheet_el),
                printed: false,
                min_mm: [100.0, 100.0, 0.0],
                max_mm: [130.0, 130.0, 30.0],
                ..Default::default()
            },
        ];
        state.plate.sketch_solids = vec![
            (
                "sketch1".into(),
                "sheet1".into(),
                SketchMake::Wall {
                    of: "open1".into(),
                    rim: "rim1".into(),
                    height: 30.0,
                    thickness: 2.0,
                    outward: true,
                    sheet: true,
                    taper: [1.0, 1.0],
                },
            ),
            (
                "sketch1".into(),
                "sheet2".into(),
                SketchMake::Wall {
                    of: "closed1".into(),
                    rim: "rim2".into(),
                    height: 30.0,
                    thickness: 2.0,
                    outward: true,
                    sheet: true,
                    taper: [1.0, 1.0],
                },
            ),
        ];

        // 1. Selecting the flat Sheet 3D part directly (with no spline selected) exposes height,
        //    thickness, and taper gizmos — even from a strictly side-on camera where ray-plane
        //    intersection with the XY plane fails.
        session::with(|s| s.sketch = SketchDraft::default());
        state.scene_state.select_only(sheet_el);
        state.view.camera_mut(pane).eye = vec3(0.45, 0.105, 0.015);
        state.view.camera_mut(pane).target = vec3(0.12, 0.105, 0.015);

        assert!(lift_arrow(&state, rect, pane, &draft()).is_some(), "selected sheet exposes height arrow");
        assert!(taper_knob(&state, rect, pane, &draft()).is_some(), "selected sheet exposes taper knob");
        assert!(sheet_fill_knob(&state, rect, pane, &draft()).is_none(), "open sheet has no fill-solid cap handle");
        let sknob = sheet_thickness_knob(&state, rect, pane, &draft()).expect("selected sheet exposes thickness knob");
        assert!(sknob.is_sheet);

        // Single click without dragging on a flat Sheet's thickness knob must NOT accidentally thicken it.
        let click_dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: sknob.at, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        let click_up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: sknob.at, mods: KeyModifiers::default() }, hit: None };
        assert!(handle(&mut cx, &click_dn, &state, pane).is_some());
        let no_drag_actions = cx.capture_actions(|cx| { handle(cx, &click_up, &state, pane); });
        assert!(
            !no_drag_actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchRemake { .. }))),
            "clicking without dragging must not convert flat sheet to solid: {no_drag_actions:?}"
        );

        // Side-on drag outward (+6 mm) and inward (-5 mm) cleanly extrude to solid in either direction.
        for (signed_mm, expect_outward) in [(6.0_f64, true), (-5.0_f64, false)] {
            let sknob = sheet_thickness_knob(&state, rect, pane, &draft()).unwrap();
            let dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: sknob.at, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
            assert!(handle(&mut cx, &dn, &state, pane).is_some());
            let target_3d = [
                sknob.anchor_3d[0] + sknob.normal_3d[0] * signed_mm,
                sknob.anchor_3d[1] + sknob.normal_3d[1] * signed_mm,
                sknob.anchor_3d[2] + sknob.normal_3d[2] * signed_mm,
            ];
            let drag_to = screen_3d(&state, rect, pane, target_3d).unwrap();
            let mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: drag_to, delta: drag_to - sknob.at, buttons: 1, mods: KeyModifiers::default() }, hit: None };
            assert!(handle(&mut cx, &mv, &state, pane).is_some());
            let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: drag_to, mods: KeyModifiers::default() }, hit: None };
            let acts = cx.capture_actions(|cx| { handle(cx, &up, &state, pane); });
            assert!(acts.iter().any(|a| matches!(
                a.downcast_ref::<PartAction>(),
                Some(PartAction::SketchRemake { name, make: SketchMake::Wall { sheet: false, outward, thickness, .. }, .. })
                    if name == "sheet1" && *outward == expect_outward && (*thickness - signed_mm.abs()).abs() < 0.8
            )), "side-on drag ({signed_mm} mm) converts sheet to solid (outward={expect_outward}): {acts:?}");
        }

        // 2. Dragging an existing solid Wall's thickness handle back onto the sheet surface (0 mm)
        //    collapses it cleanly back to a flat Sheet (`sheet: true`).
        if let SketchMake::Wall { sheet, thickness, .. } = &mut state.plate.sketch_solids[0].2 {
            *sheet = false;
            *thickness = 4.0;
        }
        let wknob = sheet_thickness_knob(&state, rect, pane, &draft()).expect("wall exposes thickness knob");
        assert!(!wknob.is_sheet);
        let dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: wknob.at, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        assert!(handle(&mut cx, &dn, &state, pane).is_some());
        let mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: wknob.rim, delta: wknob.rim - wknob.at, buttons: 1, mods: KeyModifiers::default() }, hit: None };
        assert!(handle(&mut cx, &mv, &state, pane).is_some());
        let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: wknob.rim, mods: KeyModifiers::default() }, hit: None };
        let back_to_sheet = cx.capture_actions(|cx| { handle(cx, &up, &state, pane); });
        assert!(back_to_sheet.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchRemake { name, make: SketchMake::Wall { sheet: true, .. }, .. }) if name == "sheet1"
        )), "dragging wall back to 0 mm collapses it to flat sheet: {back_to_sheet:?}");

        // 3. Pressing Tab on a selected Sheet opens inline Height & Thickness numeric entry.
        if let SketchMake::Wall { sheet, .. } = &mut state.plate.sketch_solids[0].2 {
            *sheet = true;
        }
        let mods = KeyModifiers::default();
        assert!(handle_key_event(&mut cx, &state, pane, KeyCode::Tab, mods, false, false));
        assert!(wall_dim_active(), "Tab opens inline WallParams entry on selected sheet");
        assert!(handle_text_input(&mut cx, &state, "45"));
        assert!(handle_key_event(&mut cx, &state, pane, KeyCode::Tab, mods, false, false));
        assert!(handle_text_input(&mut cx, &state, "-3.5"));
        let tab_actions = cx.capture_actions(|cx| {
            assert!(handle_key_event(cx, &state, pane, KeyCode::ReturnKey, mods, false, false));
        });
        assert!(!wall_dim_active());
        assert!(tab_actions.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchRemake {
                name,
                make: SketchMake::Wall { height, thickness, outward: false, sheet: false, .. },
                ..
            }) if name == "sheet1" && (*height - 45.0).abs() < 1e-6 && (*thickness - 3.5).abs() < 1e-6
        )), "Tab numeric entry commits exact height and inward wall thickness: {tab_actions:?}");

        // 4. Selecting a closed flat Sheet exposes the top Fill solid cap handle; clicking it
        //    converts the closed sheet into a capped solid Extrude.
        state.view.camera_mut(pane).eye = vec3(0.35, -0.35, 0.28);
        state.view.camera_mut(pane).target = vec3(0.115, 0.115, 0.015);
        state.scene_state.select_only(closed_sheet_el);
        let fknob = sheet_fill_knob(&state, rect, pane, &draft()).expect("closed flat sheet exposes fill-solid handle");
        assert!(matches!(hover_at(&state, rect, pane, fknob.at, &draft()), Some(HoverWidget::SheetFill { .. })));
        let f_dn = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: fknob.at, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        assert!(owns_input(&state, &f_dn, pane));
        let fill_actions = cx.capture_actions(|cx| { assert!(handle(cx, &f_dn, &state, pane).is_some()); });
        assert!(fill_actions.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchRemake {
                name,
                make: SketchMake::Extrude { of, height, taper, .. },
                ..
            }) if name == "sheet2" && of == "closed1" && (*height - 30.0).abs() < 1e-6 && (taper[0] - 1.0).abs() < 1e-6 && (taper[1] - 1.0).abs() < 1e-6
        )), "clicking closed sheet fill handle caps & fills into solid Extrude: {fill_actions:?}");

        session::with(|s| s.sketch = Default::default());
    }

    #[test]
    fn ctrl_click_inserts_vertex_into_spline_and_preserves_handles() {
        let s = SketchSpline {
            instance: "sk1".into(),
            name: "s1".into(),
            z: 0.0,
            points: vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0]],
            smooth: true,
            closed: false,
            handles: vec![[0.0, 1.0], [15.0, 1.4], [0.0, 1.0]],
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        let (updated, idx) = insert_vertex_into_spline(&s, 0, [10.0, 1.5]);
        assert_eq!(idx, 1);
        assert_eq!(updated.points.len(), 4);
        assert_eq!(updated.points[1], [10.0, 1.5]);
        assert_eq!(updated.handles.len(), 4);
        assert_eq!(updated.handles[1], [0.0, 1.0]);
        assert_eq!(updated.handles[2], [15.0, 1.4]);
    }

    #[test]
    fn spiral_shape_outline_and_text_roundtrip() {
        let sp = SketchShape {
            kind: ShapeKind::Spiral,
            center: [10.0, 20.0],
            size: [30.0, 5.0],
            corner: 2.5,
            sides: 0,
            turn: 45.0,
            height: 0.0,
        };
        assert!(!sp.is_closed());
        let (pts, smooth) = sp.outline();
        assert!(smooth);
        assert!(pts.len() >= 40);
        let r0 = (pts[0][0] - 10.0).hypot(pts[0][1] - 20.0);
        let r1 = (pts.last().unwrap()[0] - 10.0).hypot(pts.last().unwrap()[1] - 20.0);
        assert!((r0 - 5.0).abs() < 1e-6);
        assert!((r1 - 30.0).abs() < 1e-6);
        let parsed = SketchShape::from_text(&sp.to_text()).expect("spiral roundtrips via text");
        assert_eq!(parsed, sp);
        assert_eq!(sp.to_text().split_whitespace().count(), 8, "flat spiral keeps compact 7-number text format");
    }

    #[test]
    fn spiral_3d_height_helix_grips_dim_entry_and_stage2() {
        // 1. 3D cylindrical helix (inner == outer allowed when height != 0) + text roundtrip.
        let helix = SketchShape {
            kind: ShapeKind::Spiral,
            center: [10.0, 20.0],
            size: [25.0, 25.0],
            corner: 3.0,
            sides: 0,
            turn: 0.0,
            height: 60.0,
        };
        assert!(helix.is_3d_spiral());
        assert_eq!(helix.spiral_radii(), (25.0, 25.0));
        let txt = helix.to_text();
        assert_eq!(txt.split_whitespace().count(), 9, "3D spiral emits optional 8th height token");
        assert_eq!(SketchShape::from_text(&txt), Some(helix));

        // 2. 3D curve lifts the inner/center end to base_z + height while keeping the outer rim on base_z.
        let pts3 = helix.spiral_curve_3d(None, 5.0, 24);
        assert!(pts3.len() >= 70);
        assert!((pts3[0][2] - 65.0).abs() < 1e-6, "inner start lifts to base_z + height");
        assert!((pts3.last().unwrap()[2] - 5.0).abs() < 1e-6, "outer rim stays anchored at base_z");
        for q in &pts3 {
            let r = (q[0] - 10.0).hypot(q[1] - 20.0);
            assert!((r - 25.0).abs() < 1e-6, "cylindrical helix keeps constant radius: got {r}");
        }
        let cone = SketchShape { size: [25.0, 3.0], height: 40.0, ..helix };
        let cone3 = cone.spiral_curve_3d(None, 0.0, 24);
        let r_inner_end = (cone3[0][0] - 10.0).hypot(cone3[0][1] - 20.0);
        let r_outer_end = (cone3.last().unwrap()[0] - 10.0).hypot(cone3.last().unwrap()[1] - 20.0);
        assert!((r_inner_end - 3.0).abs() < 1e-6 && (cone3[0][2] - 40.0).abs() < 1e-6, "conical spiral lifts inner center up");
        assert!((r_outer_end - 25.0).abs() < 1e-6 && cone3.last().unwrap()[2].abs() < 1e-6, "conical spiral keeps outer rim on floor");

        // 3. grips_3d puts Inner at top (height) and Radius at base (0); gripped_height updates & flattens cleanly.
        let g3 = grips_3d(&helix);
        let rad_g = g3.iter().find(|(g, _, _)| *g == Grip::Radius).unwrap();
        let in_g = g3.iter().find(|(g, _, _)| *g == Grip::Inner).unwrap();
        assert!(rad_g.2.abs() < 1e-6);
        assert!((in_g.2 - 60.0).abs() < 1e-6);

        let flattened = gripped_height(&helix, 0.0);
        assert_eq!(flattened.height, 0.0);
        assert!(flattened.size[1] <= flattened.size[0] * 0.95 + 1e-6, "flattening clamps inner <= 0.95 * outer");

        // 4. Tab exact-value entry with 4 fields (R, Inner, Turns, Height) supports negative height & cylindrical coils.
        let entry = SketchDimEntry {
            mode: SketchDimMode::Spiral { center: [0.0, 0.0], turn: 0.0, cw: false },
            input: DimInput::new(vec![
                DimField::mm("R", 18.0, 1.0, 250.0),
                DimField::mm("Inner", 18.0, 0.0, 250.0),
                DimField::unit("Turns", "", 4.0, 0.25, 20.0, 2, 0.25),
                DimField::mm("Height", -32.0, -500.0, 500.0),
            ]),
        };
        let typed = dim_entry_shape(&entry).expect("4-field spiral dim entry builds shape");
        assert!((typed.size[0] - 18.0).abs() < 1e-6);
        assert!((typed.size[1] - 18.0).abs() < 1e-6);
        assert!((typed.height + 32.0).abs() < 1e-6);
        let anchors3 = dim_pill_anchors_3d(&entry);
        assert_eq!(anchors3.len(), 4);
        assert!(anchors3[0].1.abs() < 1e-6, "outer radius pill sits at base elevation");
        assert!((anchors3[1].1 + 32.0).abs() < 1e-6, "inner radius pill sits at top elevation");
        assert!((anchors3[3].1 + 16.0).abs() < 1e-6, "height pill sits at mid height");

        // 5. Stage 2 sequential creation: preview_shape applies live height + Shift cylindrical lock, and undo_shape_point steps back.
        let mut d = SketchDraft::default();
        d.shape = Some(ShapeKind::Spiral);
        d.spiral_stage2 = Some(SpiralHeightStage {
            base: SketchShape { kind: ShapeKind::Spiral, center: [0.0, 0.0], size: [20.0, 3.0], corner: 3.0, sides: 0, turn: 0.0, height: 0.0 },
            plane: None,
            z: 0.0,
            anchor_3d: [20.0, 0.0, 0.0],
            start_screen: dvec2(100.0, 100.0),
            px_per_mm: 2.0,
            moved: true,
            height: 40.0,
        });
        assert!(shape_in_progress(&d));
        let prev = preview_shape(&d, None).unwrap();
        assert!((prev.height - 40.0).abs() < 1e-6);
        assert!((prev.size[1] - 3.0).abs() < 1e-6);
        d.shift_held = true;
        let prev_cyl = preview_shape(&d, None).unwrap();
        assert!((prev_cyl.size[1] - 20.0).abs() < 1e-6, "Shift in Stage 2 locks inner == outer for cylindrical helix");
        assert!(undo_shape_point(&mut d));
        assert!(d.spiral_stage2.is_none());
        assert_eq!(d.shape_points, vec![[0.0, 0.0]]);
    }

    #[test]
    fn all_selectable_skips_base_splines_of_selected_solids() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        let make_spline = |inst: &str, name: &str| SketchSpline {
            instance: inst.into(),
            name: name.into(),
            z: 0.0,
            points: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        state.plate.sketches.push(make_spline("sk1", "base"));
        state.plate.sketches.push(make_spline("sk2", "free"));
        state.plate.parts.push(PlatePart {
            object: "sk1/extrude1".into(),
            script: "sk1".into(),
            name: "extrude1".into(),
            element: Some(ElementId(7)),
            ..Default::default()
        });
        state.plate.sketch_solids.push((
            "sk1".into(),
            "extrude1".into(),
            SketchMake::Extrude {
                of: "base".into(),
                height: 10.0,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [1.0, 1.0],
                twist: 0.0,
            },
        ));
        assert_eq!(
            all_selectable(&state, &[ElementId(7)]),
            vec![("sk2".to_string(), "free".to_string())],
            "base spline of already-selected 3D extrusion is skipped while standalone spline is selected"
        );
        assert_eq!(
            all_selectable(&state, &[]),
            vec![
                ("sk1".to_string(), "base".to_string()),
                ("sk2".to_string(), "free".to_string()),
            ],
            "both splines selected when no 3D solid covers them"
        );
    }

    #[test]
    fn loft_wall_exposes_sheet_thickness_and_fill_handles() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) };
        let pane = PaneId(0);
        state.view.camera_mut(pane).eye = vec3(0.08, -0.09, 0.07);
        state.view.camera_mut(pane).target = vec3(0.02, 0.01, 0.01);

        let base_open = SketchSpline {
            instance: "sk1".into(),
            name: "open1".into(),
            z: 0.0,
            points: vec![[0.0, 0.0], [20.0, 12.0], [40.0, 0.0]],
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        let rim_open = SketchSpline {
            name: "rim1".into(),
            z: 20.0,
            points: vec![[0.0, 0.0], [24.0, 22.0], [40.0, 0.0]],
            ..base_open.clone()
        };
        state.plate.sketches = vec![base_open, rim_open];
        state.plate.parts.push(PlatePart {
            object: "sk1/sheet1".into(),
            script: "sk1".into(),
            name: "sheet1".into(),
            element: Some(ElementId(11)),
            ..Default::default()
        });
        state.plate.sketch_solids.push((
            "sk1".into(),
            "sheet1".into(),
            SketchMake::Loft {
                of: vec!["open1".into(), "rim1".into()],
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                wall: Some(crate::api::LoftWall { thickness: 2.0, outward: true, sheet: true }),
            },
        ));

        assert!(state.plate.is_sheet_part(&state.plate.parts[0]), "lofted sheet stays in translucent sheet pass");

        let mut rim_draft = SketchDraft::default();
        rim_draft.selected = vec![("sk1".into(), "rim1".into())];
        assert!(sheet_target(&state, &rim_draft).is_some(), "selecting lofted rim exposes sheet target");
        let knob = sheet_thickness_knob(&state, rect, pane, &rim_draft).expect("lofted open sheet exposes thickness knob");
        assert!(knob.is_sheet);
        assert!(sheet_fill_knob(&state, rect, pane, &rim_draft).is_none(), "open lofted sheet has no top cap fill knob");
        assert!(bevel_knobs(&state, rect, pane, &rim_draft).is_empty(), "wall-backed loft hides solid bevel knobs");

        let thickened = with_wall_state(&state.plate.sketch_solids[0].2, 4.0, false, false);
        assert_eq!(
            thickened,
            SketchMake::Loft {
                of: vec!["open1".into(), "rim1".into()],
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                wall: Some(crate::api::LoftWall { thickness: 4.0, outward: false, sheet: false }),
            }
        );

        // Closed hollow sheet loft exposes sheet_fill_knob that fills it into a solid loft (wall: None).
        state.plate.sketches[0].closed = true;
        state.plate.sketches[0].points = vec![[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]];
        state.plate.sketches[1].closed = true;
        state.plate.sketches[1].points = vec![[0.0, 0.0], [38.0, 0.0], [30.0, 30.0], [0.0, 30.0]];
        let fknob = sheet_fill_knob(&state, rect, pane, &rim_draft).expect("closed hollow sheet loft exposes fill knob");
        assert_eq!(
            fknob.filled_make,
            SketchMake::Loft {
                of: vec!["open1".into(), "rim1".into()],
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                wall: None,
            }
        );
    }

    #[test]
    fn alt_switches_shape_creation_to_center_mode() {
        // 1. Rectangle (default Corner) with Alt held centers on anchor [10, 20] with half-extents [15, 10] -> size [30, 20].
        let mut d = SketchDraft { shape: Some(ShapeKind::Rect), rect_mode: RectMode::Corner, anchor: Some([10.0, 20.0]), ..Default::default() };
        let corner = preview_shape(&d, Some([25.0, 30.0])).expect("corner rect");
        assert!((corner.center[0] - 17.5).abs() < 1e-6 && (corner.size[0] - 15.0).abs() < 1e-6);
        d.alt_held = true;
        let centered = preview_shape(&d, Some([25.0, 30.0])).expect("alt center rect");
        assert!((centered.center[0] - 10.0).abs() < 1e-6 && (centered.center[1] - 20.0).abs() < 1e-6);
        assert!((centered.size[0] - 30.0).abs() < 1e-6 && (centered.size[1] - 20.0).abs() < 1e-6);
        assert_eq!(effective_rect_mode(&d), RectMode::Center);

        // 2. Circle (TwoPoint) with Alt held switches to Center mode (anchor is center!).
        let mut dc = SketchDraft { shape: Some(ShapeKind::Circle), circle_mode: CircleMode::TwoPoint, anchor: Some([10.0, 20.0]), alt_held: true, ..Default::default() };
        let cc = preview_shape(&dc, Some([25.0, 30.0])).expect("alt center circle");
        assert!((cc.center[0] - 10.0).abs() < 1e-6 && (cc.center[1] - 20.0).abs() < 1e-6);
        assert!((cc.size[0] - 15.0).abs() < 1e-6 && (cc.size[1] - 10.0).abs() < 1e-6);
        assert_eq!(effective_circle_mode(&dc), CircleMode::Center);
        dc.alt_held = false;
        assert_eq!(effective_circle_mode(&dc), CircleMode::TwoPoint);

        // 3. Polygon (Edge) with Alt held switches to Inscribed (center) mode.
        let dp = SketchDraft { shape: Some(ShapeKind::Polygon), sides: 6, poly_mode: PolyMode::Edge, anchor: Some([10.0, 20.0]), alt_held: true, ..Default::default() };
        let cp = preview_shape(&dp, Some([25.0, 30.0])).expect("alt center polygon");
        assert!((cp.center[0] - 10.0).abs() < 1e-6 && (cp.center[1] - 20.0).abs() < 1e-6);
        assert_eq!(effective_poly_mode(&dp), PolyMode::Inscribed);
    }

    #[test]
    fn lift_arrow_sits_at_center_of_planar_axes_rectangle_clear_of_z_axis() {
        let mut state = AppState::default();
        state.tool = Tool::Select;
        state.plate.sketches.push(SketchSpline {
            instance: "sk1".into(),
            name: "rect1".into(),
            z: 0.0,
            plane: None,
            points: vec![[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [0.0, 40.0]],
            handles: Vec::new(),
            smooth: false,
            closed: true,
            shape: None,
            text: None,
            project: None,
        });
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;
        let mut d = SketchDraft::default();
        d.selected.push(("sk1".into(), "rect1".into()));

        let w = widget(&state, rect, pane, &d).expect("move widget");
        let (foot, tip, _) = lift_arrow(&state, rect, pane, &d).expect("extrusion lift arrow");
        let arm_u = w.arms[0].expect("+U axis arm") - w.at;
        let arm_v = w.arms[1].expect("+V axis arm") - w.at;
        let expected_foot = w.at + (arm_u + arm_v) * 0.5;
        assert!((foot - expected_foot).length() < 1e-6, "foot {foot:?} must sit at center of (+U, +V) rectangle {expected_foot:?}");
        assert!((foot - w.at).length() > 20.0, "extrusion arrow must be offset off the +Z axis arrow");
        let z_tip = w.arms[2].expect("+Z axis arm");
        assert!((tip - z_tip).length() > 20.0, "extrusion arrow tip {tip:?} must not overlap +Z axis tip {z_tip:?}");
        if let Some(sq) = w.square {
            assert!((foot - sq).length() > 20.0, "scale square {sq:?} must stay clear of extrusion arrow foot {foot:?}");
        }
    }

    #[test]
    fn bevel_handles_sit_on_camera_facing_top_and_bottom_edges() {
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        let shape = SketchShape {
            kind: ShapeKind::Rect,
            center: [0.0, 0.0],
            size: [120.0, 120.0],
            corner: 18.0,
            sides: 4,
            turn: 0.0,
            height: 0.0,
        };
        let (points, smooth) = shape.outline();
        state.plate.sketches.push(SketchSpline {
            instance: "sk1".into(),
            name: "rect1".into(),
            z: 0.0,
            plane: None,
            points,
            handles: Vec::new(),
            smooth,
            closed: true,
            shape: Some(shape),
            text: None,
            project: None,
        });
        state.plate.sketch_solids.push((
            "sk1".into(),
            "extrude1".into(),
            SketchMake::Extrude {
                of: "rect1".into(),
                height: 30.0,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [0.72, 0.72],
                twist: 0.0,
            },
        ));
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;
        let mut d = SketchDraft::default();
        d.selected.push(("sk1".into(), "rect1".into()));

        // Default isometric camera (+X, -Y, +Z): bevels must sit on the front-left (-Y) wall,
        // NOT the occluded back-left (-X) wall where the bottom rim projects up near the top face.
        let knobs = bevel_knobs(&state, rect, pane, &d);
        assert_eq!(knobs.len(), 2);
        let (top_k, bot_k) = (&knobs[0], &knobs[1]);
        assert!(top_k.is_top && !bot_k.is_top);
        assert!(bot_k.xy[1] < -50.0 && bot_k.xy[0].abs() < 1e-3, "default iso bottom bevel anchors on front-left -Y edge: {:?}", bot_k.xy);
        assert!(bot_k.rim.y > top_k.rim.y + 40.0, "bottom rim {:?} must sit clearly below top rim {:?}", bot_k.rim, top_k.rim);
        let base_center = screen(&state, rect, pane, [0.0, 0.0], 0.0).unwrap();
        assert!(bot_k.rim.y > base_center.y + 20.0, "bottom rim {:?} must sit below base center {:?} (near bottom of solid)", bot_k.rim, base_center);
        let taper = taper_knob(&state, rect, pane, &d).expect("taper knob");
        assert!((top_k.at - taper.at).length() > 40.0 && (bot_k.at - taper.at).length() > 40.0);

        // Orbit around all 8 azimuths at elevated 3D angle: chosen side is never back-facing
        // and the bottom bevel rim always sits clearly below the top bevel rim on screen.
        for deg in (0..360).step_by(45) {
            let rad = (deg as f64).to_radians();
            state.view.camera_mut(pane).eye = vec3((0.45 * rad.cos()) as f32, (0.45 * rad.sin()) as f32, 0.30);
            state.view.camera_mut(pane).target = vec3(0.0, 0.0, 0.015);
            let dir = bevel_side_dir(&state, pane, None);
            let fwd = dir[0] * rad.cos() + dir[1] * rad.sin();
            assert!(fwd >= -0.15, "azimuth {deg}° chose back-facing side {dir:?} (fwd={fwd:.2})");
            let ks = bevel_knobs(&state, rect, pane, &d);
            assert_eq!(ks.len(), 2, "azimuth {deg}°");
            assert!(ks[1].rim.y > ks[0].rim.y + 20.0, "azimuth {deg}°: bottom {:?} not clearly below top {:?}", ks[1].rim, ks[0].rim);
        }

        // Top-down view falls back to -X opposite the +X taper knob.
        state.view.camera_mut(pane).eye = vec3(0.0, 0.0, 0.60);
        state.view.camera_mut(pane).target = vec3(0.0, 0.0, 0.0);
        state.view.camera_mut(pane).up = vec3(0.0, 1.0, 0.0);
        assert_eq!(bevel_side_dir(&state, pane, None), [-1.0, 0.0]);
    }

    #[test]
    fn taper_gizmo_shift_scales_non_uniformly_into_ellipse() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        let shape = SketchShape {
            kind: ShapeKind::Circle,
            center: [0.0, 0.0],
            size: [25.0, 0.0],
            corner: 0.0,
            sides: 0,
            turn: 0.0,
            height: 0.0,
        };
        let (points, smooth) = shape.outline();
        state.plate.sketches.push(SketchSpline {
            instance: "sk1".into(),
            name: "c1".into(),
            z: 0.0,
            plane: None,
            points,
            handles: Vec::new(),
            smooth,
            closed: true,
            shape: Some(shape),
            text: None,
            project: None,
        });
        state.plate.sketch_solids.push((
            "sk1".into(),
            "extrude1".into(),
            SketchMake::Extrude {
                of: "c1".into(),
                height: 30.0,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [1.0, 1.0],
                twist: 0.0,
            },
        ));
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected.push(("sk1".into(), "c1".into()));
        });

        let knob0 = taper_knob(&state, rect, pane, &draft()).expect("taper knob");
        // 1. Grab taper knob.
        let down = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: knob0.at, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(handle(&mut cx, &down, &state, pane).is_some());

        // 2. Drag inward WITHOUT Shift to x = 20 mm (0.8x): uniform [0.8, 0.8].
        let p_uni = screen(&state, rect, pane, [20.0, 0.0], 30.0).unwrap();
        let mv_uni = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: p_uni, delta: DVec2::default(), buttons: 1, mods: KeyModifiers::default() },
            hit: None,
        };
        assert!(handle(&mut cx, &mv_uni, &state, pane).is_some());
        let d_uni = draft();
        let td_uni = d_uni.lift.as_ref().and_then(|l| l.taper).expect("active uniform taper drag");
        assert!((td_uni.xy[0] - 0.8).abs() < 0.02 && (td_uni.xy[1] - 0.8).abs() < 0.02, "uniform taper {td_uni:?}");

        // 3. Hold Shift mid-drag and pull outward to x = 35 mm (1.4x): non-uniform ellipse [1.4, 0.8].
        let p_ell = screen(&state, rect, pane, [35.0, 0.0], 30.0).unwrap();
        let mv_shift = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: p_ell, delta: DVec2::default(), buttons: 1, mods: KeyModifiers { shift: true, ..Default::default() } },
            hit: None,
        };
        let preview_actions = cx.capture_actions(|cx| {
            assert!(handle(cx, &mv_shift, &state, pane).is_some());
        });
        let d_ell = draft();
        let td_ell = d_ell.lift.as_ref().and_then(|l| l.taper).expect("active non-uniform taper drag");
        assert!((td_ell.xy[0] - 1.4).abs() < 0.02 && (td_ell.xy[1] - 0.8).abs() < 0.02, "elliptical taper {td_ell:?}");
        assert!(preview_actions.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchPreview(Some(live)))
                if matches!(live.remake.as_ref().map(|(_, m)| m), Some(SketchMake::Extrude { taper, .. }) if (taper[0] - 1.4).abs() < 0.02 && (taper[1] - 0.8).abs() < 0.02)
        )));
        let end = end_shape_overlay(&state, rect, pane, &d_ell).expect("elliptical end overlay");
        assert!((end.taper[0] - 1.4).abs() < 0.02 && (end.taper[1] - 0.8).abs() < 0.02);

        // 4. Release with Shift held -> commits SketchRemake with elliptical taper [1.4, 0.8].
        let up = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: p_ell, mods: KeyModifiers { shift: true, ..Default::default() } },
            hit: None,
        };
        let commit_actions = cx.capture_actions(|cx| {
            assert!(handle(cx, &up, &state, pane).is_some());
        });
        assert!(commit_actions.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchRemake { make: SketchMake::Extrude { taper, .. }, .. })
                if (taper[0] - 1.4).abs() < 0.02 && (taper[1] - 0.8).abs() < 0.02
        )));

        // 5. Subsequent drag WITHOUT Shift on an already-elliptical [1.4, 0.8] extrusion scales proportionally.
        if let SketchMake::Extrude { taper, .. } = &mut state.plate.sketch_solids[0].2 {
            *taper = [1.4, 0.8];
        }
        let knob1 = taper_knob(&state, rect, pane, &draft()).expect("elliptical taper knob");
        let down2 = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: knob1.at, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        assert!(handle(&mut cx, &down2, &state, pane).is_some());
        let p_half = screen(&state, rect, pane, [17.5, 0.0], 30.0).unwrap();
        let mv_prop = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: p_half, delta: DVec2::default(), buttons: 1, mods: KeyModifiers::default() },
            hit: None,
        };
        assert!(handle(&mut cx, &mv_prop, &state, pane).is_some());
        let td_prop = draft().lift.as_ref().and_then(|l| l.taper).expect("proportional drag");
        assert!((td_prop.xy[0] - 0.7).abs() < 0.02 && (td_prop.xy[1] - 0.4).abs() < 0.02, "proportional scale {td_prop:?}");
    }

    #[test]
    fn interactive_sweep_picks_closed_circle_rail_and_supports_preselected_closed_pair() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        let mk_circle = |inst: &str, name: &str, center: [f64; 2], r: f64, project: Option<SketchProject>| {
            let shape = SketchShape {
                kind: ShapeKind::Circle,
                center,
                size: [r, 0.0],
                corner: 0.0,
                sides: 0,
                turn: 0.0,
                height: 0.0,
            };
            let (points, smooth) = shape.outline();
            SketchSpline {
                instance: inst.into(),
                name: name.into(),
                z: 0.0,
                plane: None,
                points,
                handles: Vec::new(),
                smooth,
                closed: true,
                shape: Some(shape),
                text: None,
                project,
            }
        };
        state.plate.sketches.push(mk_circle("sk1", "prof", [-40.0, 0.0], 4.0, None));
        state.plate.sketches.push(mk_circle("sk2", "rail", [30.0, 0.0], 20.0, None));
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;

        // 1. Select ONLY the profile circle -> trigger_sweep enters interactive rail-picking mode.
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected.push(("sk1".into(), "prof".into()));
        });
        assert!(trigger_sweep(&mut cx, &state));
        assert!(is_sweep_picking(), "single closed shape enters interactive sweep rail picking");

        // 2. Hover the closed circle rail -> highlights it; clicking emits SketchSweep and exits pick mode.
        let on_rail = screen(&state, rect, pane, [50.0, 0.0], 0.0).expect("rail point on screen");
        let mv = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: on_rail, delta: DVec2::default(), buttons: 0, mods: KeyModifiers::default() },
            hit: None,
        };
        assert!(handle(&mut cx, &mv, &state, pane).is_some());
        assert_eq!(draft().sweep_hover, Some(("sk2".into(), "rail".into())));

        let click = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: on_rail, mods: KeyModifiers::default(), tap_count: 1 },
            hit: None,
        };
        let acts = cx.capture_actions(|cx| {
            assert!(handle(cx, &click, &state, pane).is_some());
        });
        assert!(acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchSweep { profile, path })
                if profile == &("sk1".to_string(), "prof".to_string())
                && path == &("sk2".to_string(), "rail".to_string())
        )), "clicking closed circle rail emits SketchSweep: {acts:?}");
        assert!(!is_sweep_picking(), "sweep pick cleared after picking rail");

        // 3. Pre-selecting two closed circles where one is projected picks the 2D circle as profile
        //    and the projected circle as rail regardless of selection order.
        state.plate.sketches[1].project = Some(SketchProject { target: "cone1/cone".into(), dir: [-1.0, 0.0, 0.0] });
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![("sk2".into(), "rail".into()), ("sk1".into(), "prof".into())];
        });
        let acts2 = cx.capture_actions(|cx| {
            assert!(trigger_sweep(cx, &state));
        });
        assert!(acts2.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchSweep { profile, path })
                if profile == &("sk1".to_string(), "prof".to_string())
                && path == &("sk2".to_string(), "rail".to_string())
        )), "pre-selected projected closed pair picks non-projected profile & projected rail: {acts2:?}");
    }

    #[test]
    fn scaling_shapes_snaps_to_balanced_circle_or_square_unless_shift_held() {
        // 1. Ellipse resized via Radius (ry) near rx snaps to exact circle; Shift disables snap.
        let ellipse = SketchShape {
            kind: ShapeKind::Circle,
            center: [0.0, 0.0],
            size: [40.0, 20.0],
            corner: 0.0,
            sides: 0,
            turn: 0.0,
            height: 0.0,
        };
        let snapped_c = gripped_ex(&ellipse, Grip::Radius, [0.0, 39.2], false);
        assert!(snapped_c.is_circular(), "ellipse near ry==rx must snap to circle: {snapped_c:?}");
        assert_eq!(snapped_c.radii(), (40.0, 40.0));
        let free_c = gripped_ex(&ellipse, Grip::Radius, [0.0, 39.2], true);
        assert!(!free_c.is_circular(), "Shift must deactivate ellipse->circle snap: {free_c:?}");
        assert!((free_c.size[1] - 39.2).abs() < 1e-6);

        // 2. Ellipse resized via RadiusX (rx) near ry snaps to exact circle; Shift disables snap.
        let snapped_cx = gripped_ex(&ellipse, Grip::RadiusX, [20.5, 0.0], false);
        assert!(snapped_cx.is_circular(), "ellipse RadiusX near ry must snap to circle: {snapped_cx:?}");
        assert_eq!(snapped_cx.radii(), (20.0, 20.0));
        let free_cx = gripped_ex(&ellipse, Grip::RadiusX, [20.5, 0.0], true);
        assert!(!free_cx.is_circular());
        assert!((free_cx.size[0] - 20.5).abs() < 1e-6);

        // 3. Rectangle resized via Corner grip near w==h snaps to exact square keeping opposite corner fixed.
        let rect = SketchShape {
            kind: ShapeKind::Rect,
            center: [0.0, 0.0],
            size: [60.0, 30.0],
            corner: 0.0,
            sides: 0,
            turn: 0.0,
            height: 0.0,
        };
        // Corner(2) is (+30, +15), opposite fixed corner is (-30, -15). Dragging to (+10.5, +24.5) -> w=40.5, h=39.5.
        let snapped_sq = gripped_ex(&rect, Grip::Corner(2), [10.5, 24.5], false);
        assert!((snapped_sq.size[0] - snapped_sq.size[1]).abs() < 1e-9, "rect near square snaps w==h: {snapped_sq:?}");
        assert!((snapped_sq.size[0] - 40.0).abs() < 1e-9);
        // Opposite fixed corner (-30, -15) stays anchored:
        assert!((snapped_sq.center[0] - snapped_sq.size[0] * 0.5 - (-30.0)).abs() < 1e-9);
        assert!((snapped_sq.center[1] - snapped_sq.size[1] * 0.5 - (-15.0)).abs() < 1e-9);
        let free_sq = gripped_ex(&rect, Grip::Corner(2), [10.5, 24.5], true);
        assert!((free_sq.size[0] - 40.5).abs() < 1e-9 && (free_sq.size[1] - 39.5).abs() < 1e-9, "Shift disables square snap");
    }

    #[test]
    fn repeated_shape_shortcuts_cycle_creation_submodes() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        session::with(|s| { s.sketch = SketchDraft::default(); });

        // Circle (O): first press activates Circle in Center mode; repeated presses cycle Center -> 2-Point -> 3-Point -> Tangent -> Center.
        activate_or_cycle_tool(&mut cx, Tool::Select, Some(ShapeKind::Circle), true, false, None, false);
        assert_eq!(draft().shape, Some(ShapeKind::Circle));
        assert_eq!(draft().circle_mode, CircleMode::Center);
        // Key repeats do not advance the mode.
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Circle), true, false, None, true);
        assert_eq!(draft().circle_mode, CircleMode::Center);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Circle), true, false, None, false);
        assert_eq!(draft().circle_mode, CircleMode::TwoPoint);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Circle), true, false, None, false);
        assert_eq!(draft().circle_mode, CircleMode::ThreePoint);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Circle), true, false, None, false);
        assert_eq!(draft().circle_mode, CircleMode::Tangent);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Circle), true, false, None, false);
        assert_eq!(draft().circle_mode, CircleMode::Center);

        // Rectangle (R): first press switches to Rect (Corner); repeated presses cycle Corner -> Center -> 3-Point -> Corner.
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Rect), true, false, None, false);
        assert_eq!(draft().shape, Some(ShapeKind::Rect));
        assert_eq!(draft().rect_mode, RectMode::Corner);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Rect), true, false, None, false);
        assert_eq!(draft().rect_mode, RectMode::Center);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Rect), true, false, None, false);
        assert_eq!(draft().rect_mode, RectMode::ThreePoint);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Rect), true, false, None, false);
        assert_eq!(draft().rect_mode, RectMode::Corner);

        // Arc (A): 3-Point -> Center -> Tangent -> 3-Point.
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Arc), true, false, None, false);
        assert_eq!(draft().arc_mode, ArcMode::ThreePoint);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Arc), true, false, None, false);
        assert_eq!(draft().arc_mode, ArcMode::Center);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Arc), true, false, None, false);
        assert_eq!(draft().arc_mode, ArcMode::Tangent);

        // Polygon (Shift+P): Inscribed -> Circumscribed -> Edge, preserving custom sides count.
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Polygon), true, false, Some(6), false);
        session::with(|s| { s.sketch.sides = 8; });
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Polygon), true, false, Some(6), false);
        assert_eq!(draft().poly_mode, PolyMode::Circumscribed);
        assert_eq!(draft().sides, 8);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Polygon), true, false, Some(6), false);
        assert_eq!(draft().poly_mode, PolyMode::Edge);

        // Spiral (Shift+S): toggles CCW <-> CW.
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Spiral), true, false, None, false);
        assert!(!draft().spiral_cw);
        activate_or_cycle_tool(&mut cx, Tool::Sketch, Some(ShapeKind::Spiral), true, false, None, false);
        assert!(draft().spiral_cw);

        // Line (L): first press activates Polyline; repeated presses cycle Polyline <-> Spline.
        activate_or_cycle_tool(&mut cx, Tool::Select, None, false, false, None, false);
        assert_eq!(draft().shape, None);
        assert!(!draft().text_mode);
        assert!(!draft().smooth, "first L activates Polyline");
        // Key repeats do not toggle Polyline/Spline.
        activate_or_cycle_tool(&mut cx, Tool::Sketch, None, false, false, None, true);
        assert!(!draft().smooth, "key repeat must not cycle Polyline/Spline");
        activate_or_cycle_tool(&mut cx, Tool::Sketch, None, false, false, None, false);
        assert!(draft().smooth, "second L switches Polyline -> Spline");
        activate_or_cycle_tool(&mut cx, Tool::Sketch, None, false, false, None, false);
        assert!(!draft().smooth, "third L switches Spline -> Polyline");
        activate_or_cycle_tool(&mut cx, Tool::Sketch, None, false, false, None, false);
        assert!(draft().smooth, "fourth L switches Polyline -> Spline");
        // Toggling L mid-stroke preserves placed points and locked draw plane.
        session::with(|s| {
            s.sketch.points = vec![[0.0, 0.0], [20.0, 0.0]];
            s.sketch.draw_z = Some(10.0);
        });
        activate_or_cycle_tool(&mut cx, Tool::Sketch, None, false, false, None, false);
        assert!(!draft().smooth);
        assert_eq!(draft().points.len(), 2, "toggling L mid-stroke keeps placed points");
        assert_eq!(draft().draw_z, Some(10.0), "toggling L mid-stroke keeps draw Z");

        session::with(|s| { s.sketch = SketchDraft::default(); });
    }

    #[test]
    fn line_cut_pick_workflow_cuts_clicked_or_selected_3d_object() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetModeling(true));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        state.ui.gizmo = GizmoMode::Off;

        let el_box = ElementId(77);
        state.plate.parts.push(PlatePart {
            object: "box1/cube".into(),
            script: "box1".into(),
            name: "cube".into(),
            element: Some(el_box),
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [40.0, 40.0, 20.0],
            printed: true,
            ..Default::default()
        });
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "line1".into(),
            z: 0.0,
            points: vec![[-5.0, 20.0], [45.0, 20.0]],
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        });

        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![("sketch1".into(), "line1".into())];
        });

        // 1. Pressing B with a line selected starts interactive cut picking (slice_pick).
        assert!(start_slice_pick(&mut cx, &state), "start_slice_pick activates for selected line");
        assert!(is_slice_picking());

        // 2. Clicking a 3D object in the viewport emits PartAction::SketchSlice and exits pick mode.
        let hit_box = Some(RayHit {
            element: el_box,
            batch: 0,
            triangle: 0,
            t: 0.2,
            point: vec3(0.02, 0.02, 0.01),
            normal: vec3(0.0, 0.0, 1.0),
            bary: [0.0; 2],
        });
        let vp_in = ViewportInput {
            rect: Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) },
            kind: ViewportInputKind::PointerDown {
                button: PointerButton::Primary,
                pos: dvec2(400.0, 300.0),
                mods: KeyModifiers::default(),
                tap_count: 1,
            },
            hit: hit_box,
        };
        let acts = cx.capture_actions(|cx| {
            let _ = handle(cx, &vp_in, &state, PaneId::PLATE_ZERO);
        });
        assert!(
            acts.iter().any(|a| matches!(
                a.downcast_ref::<PartAction>(),
                Some(PartAction::SketchSlice { splines, targets, camera })
                    if splines == &[("sketch1".to_string(), "line1".to_string())]
                    && targets == &["box1/cube".to_string()]
                    && camera.is_some()
            )),
            "clicking 3D object after line + B must emit PartAction::SketchSlice"
        );
        assert!(!is_slice_picking(), "slice_pick exits after target click");

        // 3. Selecting a 3D object via SelectSet (e.g. Parts outliner) while in cut pick mode also emits SketchSlice.
        assert!(start_slice_pick(&mut cx, &state));
        let acts_outliner = cx.capture_actions(|cx| {
            let _ = crate::tools::apply(cx, &mut state, &ShellAction::SelectSet(vec![el_box]));
        });
        assert!(
            acts_outliner.iter().any(|a| matches!(
                a.downcast_ref::<PartAction>(),
                Some(PartAction::SketchSlice { splines, targets, camera })
                    if splines == &[("sketch1".to_string(), "line1".to_string())]
                    && targets == &["box1/cube".to_string()]
                    && camera.is_some()
            )),
            "selecting 3D object via SelectSet during line cut pick must emit PartAction::SketchSlice"
        );
        assert!(!is_slice_picking());

        session::with(|s| { s.sketch = SketchDraft::default(); });
    }

    #[test]
    fn sketch_gizmo_defaults_to_move_only_and_center_click_opens_pie_menu() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Select;
        state.ui.gizmo = GizmoMode::Off;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;

        let sp = SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            points: vec![[-60.0, -50.0], [60.0, -50.0], [60.0, 50.0], [-60.0, 50.0]],
            z: 0.0,
            smooth: true,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        state.plate.sketches.push(sp.clone());
        let k = ("sketch1".to_string(), "spline1".to_string());
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![k.clone()];
        });
        assert!(has_widget(&state), "selected 2D sketch exposes active widget");

        // 1. Default handles show ONLY Move axes (Rotate ring, Scale square, Extrude arrow hidden & unhittable).
        let d0 = draft();
        assert_eq!(sketch_gizmo_modes(&state, rect, pane, &d0), (true, false, false, false));
        let w = widget(&state, rect, pane, &d0).expect("sketch widget");
        assert!(lift_arrow(&state, rect, pane, &d0).is_some(), "underlying shape is extrudable");
        assert!(lift_arrow_shown(&state, rect, pane, &d0).is_none(), "extrude arrow stays hidden until enabled via pie");
        let sq = w.square.expect("scale handle geometry");
        let ring_pt = w.ring[18];
        assert!(
            !matches!(hover_at(&state, rect, pane, sq, &d0), Some(HoverWidget::Widget { kind: EditKind::Scale, .. })),
            "scale handle is not hittable by default"
        );
        assert!(
            !matches!(hover_at(&state, rect, pane, ring_pt, &d0), Some(HoverWidget::Widget { kind: EditKind::Turn, .. })),
            "rotate ring is not hittable by default"
        );
        let arm_pt = w.arms[0].expect("+X move arm");
        assert!(
            matches!(hover_at(&state, rect, pane, arm_pt, &d0), Some(HoverWidget::Widget { kind: EditKind::Grab, axis: Some(Axis::X), .. })),
            "Move X arm is active by default"
        );
        assert!(
            matches!(hover_at(&state, rect, pane, w.at, &d0), Some(HoverWidget::Widget { kind: EditKind::Grab, axis: None, .. })),
            "center hub is hoverable"
        );

        // 2. Short click on center hub emits GizmoPieRequest with has_extrude: true (no free move).
        let down = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: w.at, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: w.at + dvec2(1.0, -1.0), mods: KeyModifiers::default() }, hit: None };
        assert!(owns_input(&state, &down, pane));
        let acts = cx.capture_actions(|cx| {
            assert!(handle(cx, &down, &state, pane).is_some());
            assert!(draft().center_press.is_some());
            assert!(draft().change.is_none());
            assert!(handle(cx, &up, &state, pane).is_some());
        });
        assert!(draft().center_press.is_none());
        let pie_req = acts
            .iter()
            .find_map(|a| a.downcast_ref::<crate::tools::transform::GizmoPieRequest>())
            .copied()
            .expect("center click emits GizmoPieRequest");
        assert_eq!(pie_req.pane, pane);
        assert!((pie_req.at - w.at).length() < 1e-6);
        assert!(pie_req.has_extrude, "extrudable 2D sketch includes Extrude in its pie menu");

        // 3. Dragging center hub >= 5 px when Move is ON promotes to free move (no pie request).
        let mv_drag = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: w.at + dvec2(24.0, 12.0), delta: dvec2(24.0, 12.0), buttons: 1, mods: KeyModifiers::default() }, hit: None };
        let up_drag = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: w.at + dvec2(24.0, 12.0), mods: KeyModifiers::default() }, hit: None };
        let drag_acts = cx.capture_actions(|cx| {
            assert!(handle(cx, &down, &state, pane).is_some());
            assert!(handle(cx, &mv_drag, &state, pane).is_some());
            assert!(draft().center_press.is_none());
            assert!(matches!(draft().change.as_ref().map(|c| (c.kind, c.axis)), Some((EditKind::Grab, None))));
            assert!(handle(cx, &up_drag, &state, pane).is_some());
        });
        assert!(
            drag_acts.iter().all(|a| a.downcast_ref::<crate::tools::transform::GizmoPieRequest>().is_none()),
            "center drag does not open pie menu"
        );
        assert!(
            drag_acts.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchSet { .. }))),
            "center drag commits sketch move"
        );

        // 4. Soloing Extrude shows the Extrude arrow, hides Move axes, keeps center hub clickable for pie, and blocks free-move drag.
        state.ui.gizmo_handles = GizmoHandles { move_axes: false, rotate: false, scale: false, extrude: true };
        let d_ex = draft();
        assert_eq!(sketch_gizmo_modes(&state, rect, pane, &d_ex), (false, false, false, true));
        assert!(lift_arrow_shown(&state, rect, pane, &d_ex).is_some(), "Extrude arrow appears when Extrude mode is selected");
        assert!(hover_at(&state, rect, pane, arm_pt, &d_ex).is_none(), "Move axes hide when Extrude is soloed");
        let ex_acts = cx.capture_actions(|cx| {
            assert!(handle(cx, &down, &state, pane).is_some());
            assert!(handle(cx, &mv_drag, &state, pane).is_some());
            assert!(draft().change.is_none(), "center drag does not free-move when Move is OFF");
            assert!(handle(cx, &up, &state, pane).is_some());
        });
        assert!(
            ex_acts.iter().any(|a| a.downcast_ref::<crate::tools::transform::GizmoPieRequest>().is_some()),
            "center hub stays clickable to reopen pie menu when Move is OFF"
        );

        // 5. Picking a single vertex: Extrude falls back to Move (`has_extrude = false`), Bezier tangent
        //    handles stay directly accessible, and clicking the picked vertex emits GizmoPieRequest(has_extrude: false).
        session::with(|s| {
            s.sketch.picked = Some(k.clone());
            s.sketch.picked_points = vec![1];
        });
        let d_v = draft();
        assert_eq!(sketch_gizmo_modes(&state, rect, pane, &d_v), (true, false, false, false), "single vertex falls back to Move when Extrude-only was active");
        let wv = widget(&state, rect, pane, &d_v).expect("vertex widget");
        let (_, t_out) = wv.vertex.unwrap().tangents.expect("tangent handle dots");
        assert!(
            matches!(hover_at(&state, rect, pane, t_out, &d_v), Some(HoverWidget::Widget { kind: EditKind::Tangent { out: true }, .. })),
            "Bezier tangent handles stay accessible even when Rotate/Scale are off"
        );
        let v_down = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: wv.at, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        let v_up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: wv.at, mods: KeyModifiers::default() }, hit: None };
        let v_acts = cx.capture_actions(|cx| {
            assert!(handle(cx, &v_down, &state, pane).is_some());
            assert!(handle(cx, &v_up, &state, pane).is_some());
        });
        let v_req = v_acts
            .iter()
            .find_map(|a| a.downcast_ref::<crate::tools::transform::GizmoPieRequest>())
            .copied()
            .expect("clicking already-picked single vertex opens pie menu");
        assert!(!v_req.has_extrude, "vertex pie menu omits Extrude");

        session::with(|s| { s.sketch = SketchDraft::default(); });
    }

    #[test]
    fn sketch_text_exposes_all_three_rotation_rings_and_tilts_in_3d() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetModeling(true));
        state.tool = Tool::Select;
        state.ui.gizmo = GizmoMode::Off;
        state.ui.gizmo_handles = GizmoHandles { move_axes: false, rotate: true, scale: false, extrude: false };
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;

        let txt = SketchText {
            text: "FAB".into(),
            size: 16.0,
            center: [100.0, 80.0],
            turn: 0.0,
            ..Default::default()
        };
        let sp = SketchSpline {
            instance: "sketch1".into(),
            name: "text1".into(),
            points: txt.bounding_box_points(),
            z: 0.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: Some(txt),
            plane: None,
            project: None,
        };
        state.plate.sketches.push(sp.clone());
        let k = ("sketch1".to_string(), "text1".to_string());
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![k.clone()];
        });

        // 1. 2D SketchText widget exposes all 3 rotation rings (Z, X, Y) when Rotate mode is active.
        let d0 = draft();
        let w = widget(&state, rect, pane, &d0).expect("2D text sketch widget");
        assert!(!w.ring.is_empty(), "Z rotation ring present on 2D text");
        assert!(!w.tilt[0].is_empty(), "X rotation ring present on 2D text");
        assert!(!w.tilt[1].is_empty(), "Y rotation ring present on 2D text");

        // All 3 rings are hoverable / hittable (avoid intersections by sampling distinct quadrants).
        assert!(
            w.ring.iter().any(|&pt| matches!(hover_at(&state, rect, pane, pt, &d0), Some(HoverWidget::Widget { kind: EditKind::Turn, .. }))),
            "Z ring is hittable on 2D text"
        );
        assert!(
            w.tilt[0].iter().any(|&pt| matches!(hover_at(&state, rect, pane, pt, &d0), Some(HoverWidget::Widget { kind: EditKind::Tilt(0), .. }))),
            "X tilt ring is hittable on 2D text"
        );
        assert!(
            w.tilt[1].iter().any(|&pt| matches!(hover_at(&state, rect, pane, pt, &d0), Some(HoverWidget::Widget { kind: EditKind::Tilt(1), .. }))),
            "Y tilt ring is hittable on 2D text"
        );

        // 2. Tilting 2D text on X (+90°) then Y (+45°) preserves SketchText and builds orthonormal 3D planes.
        let x90 = tilt_spline_about(&sp, [100.0, 80.0, 0.0], [1.0, 0.0, 0.0], 90.0);
        let pl_x = x90.plane.expect("X tilt promotes 2D text to 3D SketchPlane");
        assert_eq!(x90.text.as_ref().map(|t| t.text.as_str()), Some("FAB"));
        assert!((pl_x.u[0] - 1.0).abs() < 1e-4 && (pl_x.v[2] - 1.0).abs() < 1e-4 && (pl_x.normal[1] + 1.0).abs() < 1e-4);

        let xy = tilt_spline_about(&x90, pl_x.origin, [0.0, 1.0, 0.0], 45.0);
        let pl_xy = xy.plane.expect("Y tilt preserves 3D SketchPlane");
        assert_eq!(xy.text.as_ref().map(|t| t.text.as_str()), Some("FAB"));
        let cross = [
            pl_xy.u[1] * pl_xy.v[2] - pl_xy.u[2] * pl_xy.v[1],
            pl_xy.u[2] * pl_xy.v[0] - pl_xy.u[0] * pl_xy.v[2],
            pl_xy.u[0] * pl_xy.v[1] - pl_xy.u[1] * pl_xy.v[0],
        ];
        assert!((cross[0] - pl_xy.normal[0]).abs() < 1e-4 && (cross[1] - pl_xy.normal[1]).abs() < 1e-4 && (cross[2] - pl_xy.normal[2]).abs() < 1e-4);

        // 3. Modal Rotate (R) switches between Tilt X, Tilt Y, and Turn Z with X / Y / Z keys.
        assert!(modal(&mut cx, &state, EditKind::Turn));
        assert_eq!(draft().change.as_ref().map(|c| c.kind), Some(EditKind::Turn));
        assert!(axis_key(&mut cx, Axis::X));
        assert_eq!(draft().change.as_ref().map(|c| c.kind), Some(EditKind::Tilt(0)));
        assert!(axis_key(&mut cx, Axis::Y));
        assert_eq!(draft().change.as_ref().map(|c| c.kind), Some(EditKind::Tilt(1)));
        assert!(axis_key(&mut cx, Axis::Z));
        assert_eq!(draft().change.as_ref().map(|c| c.kind), Some(EditKind::Turn));
        finish(&mut cx, &state, false);

        // 4. Post-op Tab numeric adjustment works for SketchDirectOp::Tilt.
        let op = crate::tools::post_op::SketchDirectOp::Tilt {
            axis: 0,
            deg: 30.0,
            origin_3d: [100.0, 80.0, 0.0],
            axis_vec: [1.0, 0.0, 0.0],
        };
        let adjusted = apply_post_op_direct_edit(&[sp.clone()], &[], [100.0, 80.0], &op, &[90.0], true);
        let pl_adj = adjusted[0].plane.expect("post-op Tilt produces 3D SketchPlane");
        assert!((pl_adj.v[2] - 1.0).abs() < 1e-4 && (pl_adj.normal[1] + 1.0).abs() < 1e-4);

        session::with(|s| { s.sketch = SketchDraft::default(); });
    }

    #[test]
    fn extruded_text_exposes_top_and_bottom_bevel_knobs_and_clamps_to_text_size() {
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;
        let txt = SketchText { text: "FAB".into(), size: 14.0, center: [100.0, 80.0], turn: 0.0, ..Default::default() };
        let sp_flat = SketchSpline {
            instance: "sketch1".into(),
            name: "text1".into(),
            points: txt.bounding_box_points(),
            z: 0.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: Some(txt.clone()),
            plane: None,
            project: None,
        };
        let mut sp_tilted = sp_flat.clone();
        sp_tilted.name = "text2".into();
        sp_tilted.plane = Some(SketchPlane {
            origin: [110.0, 120.0, 30.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        });

        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetModeling(true));
        state.tool = Tool::Select;
        state.plate.sketches.push(sp_flat.clone());
        state.plate.sketches.push(sp_tilted.clone());
        let mk_ext = |of: &str| SketchMake::Extrude {
            of: of.into(),
            height: 6.0,
            top: 0.25,
            bottom: 0.25,
            top_chamfer: false,
            bottom_chamfer: true,
            taper: [1.0, 1.0],
            twist: 0.0,
        };
        state.plate.sketch_solids.push(("sketch1".into(), "ext1".into(), mk_ext("text1")));
        state.plate.sketch_solids.push(("sketch1".into(), "ext2".into(), mk_ext("text2")));
        state.plate.parts.push(PlatePart {
            element: Some(ElementId(41)),
            object: "sketch1/ext1".into(),
            script: "sketch1".into(),
            name: "ext1".into(),
            ..Default::default()
        });
        state.plate.parts.push(PlatePart {
            element: Some(ElementId(42)),
            object: "sketch1/ext2".into(),
            script: "sketch1".into(),
            name: "ext2".into(),
            ..Default::default()
        });

        let expected_max = (14.0 * 0.12_f64).max(0.2).min(6.0 * 0.4);
        assert!((bevel_most(&sp_flat, 6.0, true, [1.0, 1.0]) - expected_max).abs() < 1e-6);
        assert!((bevel_most(&sp_flat, 6.0, false, [1.0, 1.0]) - expected_max).abs() < 1e-6);
        assert_eq!(bevel_from_signed(0.24, expected_max, false), (0.25, false));
        assert_eq!(bevel_from_signed(-0.24, expected_max, false), (0.25, true));

        let d0 = SketchDraft::default();
        for (eid, label) in [(ElementId(41), "flat"), (ElementId(42), "tilted")] {
            state.scene_state.select_only(eid);
            let knobs = bevel_knobs(&state, rect, pane, &d0);
            assert_eq!(knobs.len(), 2, "{label} extruded text exposes top and bottom bevel knobs");
            let top = knobs.iter().find(|k| k.is_top).unwrap_or_else(|| panic!("{label} text missing top knob"));
            let bot = knobs.iter().find(|k| !k.is_top).unwrap_or_else(|| panic!("{label} text missing bottom knob"));
            assert!((top.value - 0.25).abs() < 1e-6 && !top.chamfer);
            assert!((bot.value - 0.25).abs() < 1e-6 && bot.chamfer);
        }
    }

    #[test]
    fn shape_can_be_freely_positioned_and_rotated_in_3d_space_for_plane_cutting() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetModeling(true));
        state.tool = Tool::Select;
        state.ui.gizmo = GizmoMode::Off;
        state.ui.gizmo_handles = GizmoHandles { move_axes: true, rotate: false, scale: false, extrude: false };
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 800.0) };
        let pane = PaneId::PLATE_ZERO;
        // Oblique 3/4 view so X, Y, Z arms and all 3 planar move squares are visible.
        state.view.camera_mut(pane).eye = vec3(0.28, -0.14, 0.20);
        state.view.camera_mut(pane).target = vec3(0.10, 0.10, 0.0);

        let rect_sh = SketchShape {
            kind: ShapeKind::Rect,
            center: [100.0, 100.0],
            size: [80.0, 80.0],
            corner: 0.0,
            sides: 4,
            turn: 0.0,
            height: 0.0,
        };
        let (pts, smooth) = rect_sh.outline();
        let sp = SketchSpline {
            instance: "sketch1".into(),
            name: "plane_rect".into(),
            points: pts,
            z: 0.0,
            smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(rect_sh),
            text: None,
            plane: None,
            project: None,
        };
        state.plate.sketches.push(sp.clone());
        let k = ("sketch1".to_string(), "plane_rect".to_string());
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![k.clone()];
        });

        // 1. Move gizmo exposes all 3 axis arms + all 3 planar move squares (YZ, XZ, XY).
        let d0 = draft();
        let w = widget(&state, rect, pane, &d0).expect("rect widget");
        assert!(w.arms.iter().all(Option::is_some), "all 3 Move axis arms visible in 3/4 view");
        assert!(w.planes.iter().all(Option::is_some), "all 3 planar move squares (YZ, XZ, XY) visible");
        let xz_quad = w.planes[1].expect("XZ planar square");
        let xz_mid = (xz_quad[0] + xz_quad[1] + xz_quad[2] + xz_quad[3]) * 0.25;
        assert!(
            matches!(hover_at(&state, rect, pane, xz_mid, &d0), Some(HoverWidget::Widget { kind: EditKind::GrabPlane(Axis::Y), .. })),
            "hovering XZ square resolves EditKind::GrabPlane(Axis::Y)"
        );

        // 2. Dragging the XZ planar square moves the shape in BOTH X and Z simultaneously.
        let down_xz = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: xz_mid, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        assert!(handle(&mut cx, &down_xz, &state, pane).is_some());
        assert_eq!(draft().change.as_ref().map(|c| c.kind), Some(EditKind::GrabPlane(Axis::Y)));
        let up_pt = screen_3d(&state, rect, pane, [115.0, 100.0, 22.0]).expect("target screen");
        let base_pt = screen_3d(&state, rect, pane, [100.0, 100.0, 0.0]).expect("base screen");
        let target_pos = xz_mid + (up_pt - base_pt);
        let mv_xz = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: target_pos, delta: target_pos - xz_mid, buttons: 1, mods: KeyModifiers::default() }, hit: None };
        assert!(handle(&mut cx, &mv_xz, &state, pane).is_some());
        let moved_xz = changed(&state, &draft());
        assert!(moved_xz[0].z > 10.0, "XZ planar drag raises shape in Z: z={}", moved_xz[0].z);
        let c_xz = moved_xz[0].shape.expect("keeps Rect shape").center;
        assert!((c_xz[0] - 100.0).abs() > 5.0, "XZ planar drag also moves X: {c_xz:?}");
        assert!((c_xz[1] - 100.0).abs() < 1e-6, "XZ planar drag locks Y: {c_xz:?}");
        finish(&mut cx, &state, false);

        // 3. Edge-on side view: free center drag moves smoothly in Z instead of stalling on grazing plane.
        state.view.camera_mut(pane).eye = vec3(0.10, -0.25, 0.005);
        state.view.camera_mut(pane).target = vec3(0.10, 0.10, 0.005);
        let w_side = widget(&state, rect, pane, &draft()).expect("side widget");
        let down_c = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: w_side.at, mods: KeyModifiers::default(), tap_count: 1 }, hit: None };
        let drag_up = w_side.at + dvec2(12.0, -40.0);
        let mv_up = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: drag_up, delta: drag_up - w_side.at, buttons: 1, mods: KeyModifiers::default() }, hit: None };
        assert!(handle(&mut cx, &down_c, &state, pane).is_some());
        assert!(handle(&mut cx, &mv_up, &state, pane).is_some());
        let moved_side = changed(&state, &draft());
        assert!(moved_side[0].z > 5.0, "edge-on free drag raises horizontal shape smoothly in 3D: z={}", moved_side[0].z);
        finish(&mut cx, &state, false);

        // 4. Modal G + Shift+Y enters GrabPlane(Axis::Y) (XZ) and G + Z enters Axis::Z; HUD reports active axis.
        assert!(modal(&mut cx, &state, EditKind::Grab));
        assert!(plane_key(&mut cx, Axis::Y));
        assert_eq!(draft().change.as_ref().map(|c| c.kind), Some(EditKind::GrabPlane(Axis::Y)));
        assert!(axis_key(&mut cx, Axis::Z));
        assert_eq!(draft().change.as_ref().map(|c| (c.kind, c.axis)), Some((EditKind::Grab, Some(Axis::Z))));
        finish(&mut cx, &state, false);

        // 5. Rotate mode exposes all 3 rotation rings on Rect; tilting preserves Rect shape + orthonormal plane.
        state.view.camera_mut(pane).eye = vec3(0.28, -0.14, 0.20);
        state.view.camera_mut(pane).target = vec3(0.10, 0.10, 0.0);
        state.ui.gizmo_handles = GizmoHandles { move_axes: false, rotate: true, scale: false, extrude: false };
        let d_rot = draft();
        let w_rot = widget(&state, rect, pane, &d_rot).expect("rot widget");
        assert!(!w_rot.ring.is_empty() && !w_rot.tilt[0].is_empty() && !w_rot.tilt[1].is_empty());
        let tilted = tilt_spline_about(&sp, [100.0, 100.0, 0.0], [1.0, 0.0, 0.0], 45.0);
        let pl_t = tilted.plane.expect("tilted rect has 3D SketchPlane");
        assert_eq!(tilted.shape.map(|s| s.kind), Some(ShapeKind::Rect));
        assert!((pl_t.normal[2] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-4);

        // 6. Mixed-plane multi-selection moves both horizontal & tilted shapes by identical 3D world Z delta.
        let mut sp2 = tilted.clone();
        sp2.name = "tilted_rect".into();
        state.plate.sketches.push(sp2.clone());
        let k2 = ("sketch1".to_string(), "tilted_rect".to_string());
        let p0_before = sp.point_3d(centroid(&sp.points), 0.0);
        let p1_before = sp2.point_3d(centroid(&sp2.points), 0.0);
        session::with(|s| {
            s.sketch = SketchDraft::default();
            s.sketch.selected = vec![k.clone(), k2.clone()];
            s.sketch.grab_by = Some([0.0, 0.0, 10.0]);
            s.sketch.change = Some(Change {
                kind: EditKind::Grab,
                points: false,
                held: true,
                axis: Some(Axis::Z),
                started: true,
                from: dvec2(100.0, 100.0),
                to: dvec2(100.0, 80.0),
                pivot: dvec2(100.0, 100.0),
                from_plane: [0.0; 2],
                to_plane: [0.0; 2],
                per_mm: [dvec2(1.0, 0.0), dvec2(0.0, -1.0), dvec2(0.0, -1.0)],
                base: vec![sp.clone(), sp2.clone()],
                shift: false,
                tilt: TiltState::default(),
            });
        });
        let moved_both = changed(&state, &draft());
        assert_eq!(moved_both.len(), 2);
        let p0_after = moved_both[0].point_3d(centroid(&moved_both[0].points), 0.0);
        let p1_after = moved_both[1].point_3d(centroid(&moved_both[1].points), 0.0);
        assert!((p0_after[2] - p0_before[2] - 10.0).abs() < 1e-4, "horizontal moved +10 Z: {p0_before:?} -> {p0_after:?}");
        assert!(
            (p1_after[0] - p1_before[0]).abs() < 1e-4
                && (p1_after[1] - p1_before[1]).abs() < 1e-4
                && (p1_after[2] - p1_before[2] - 10.0).abs() < 1e-4,
            "tilted moved identical +10 world Z: {p1_before:?} -> {p1_after:?}"
        );

        // 7. Oversized cutting plane overlaps a 3D box only when its elevation intersects the box.
        state.plate.parts.push(PlatePart {
            element: Some(ElementId(99)),
            object: "box1/blk".into(),
            script: "box1".into(),
            name: "blk".into(),
            min_mm: [80.0, 80.0, 0.0],
            max_mm: [120.0, 120.0, 20.0],
            ..Default::default()
        });
        let mut cut_inside = sp.clone();
        cut_inside.z = 10.0;
        let mut cut_above = sp.clone();
        cut_above.z = 35.0;
        assert_eq!(overlapping_slice_targets(&state, &[&cut_inside]), vec!["box1/blk".to_string()]);
        assert!(overlapping_slice_targets(&state, &[&cut_above]).is_empty());

        // 8. Open cutting line uses the active camera projection for overlap detection: a line in
        //    front of the box at Y=60, Z=30 misses vertically, overlaps from an oblique camera
        //    looking down across it into the box, and misses again from Top view.
        let cam_line = SketchSpline {
            instance: "sketch1".into(),
            name: "cam_line".into(),
            z: 30.0,
            points: vec![[70.0, 60.0], [130.0, 60.0]],
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        let active = state.view.active_plate();
        // Oblique perspective view looking through Y=60, Z=30 into box at Y=80..120, Z=0..20.
        state.view.camera_mut(active).ortho = false;
        state.view.camera_mut(active).eye = vec3(0.10, -0.02, 0.09);
        state.view.camera_mut(active).target = vec3(0.10, 0.10, 0.01);
        assert_eq!(
            overlapping_slice_targets(&state, &[&cam_line]),
            vec!["box1/blk".to_string()],
            "open line in front of box overlaps target along camera projection"
        );
        // Top ortho view: line at Y=60 is strictly outside box Y=80..120.
        state.view.camera_mut(active).ortho = true;
        state.view.camera_mut(active).eye = vec3(0.10, 0.10, 0.40);
        state.view.camera_mut(active).target = vec3(0.10, 0.10, 0.0);
        state.view.camera_mut(active).up = vec3(0.0, 1.0, 0.0);
        assert!(
            overlapping_slice_targets(&state, &[&cam_line]).is_empty(),
            "same open line does not overlap box from Top view"
        );

        session::with(|s| { s.sketch = SketchDraft::default(); });
    }
}
