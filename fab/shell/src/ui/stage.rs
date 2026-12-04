//! The plate view: Fab's primary 3D view with everything that works on it drawn
//! over it. Its Underside and Traced views are Plate views of their own beside it.
//!
//! The render switch sits at the top of the view: Normal (the look View ›
//! Shading sets), Sliced or Force, with the view bar beside it: the
//! orthographic toggle in every mode, and in Sliced what the slice shows (its
//! supports, its travel, the parts under it). The bar changes with the mode
//! alone, and each of its toggles is the View menu's too.
//!
//! Model: a tool strip (select, move, turn, scale, drop to the plate,
//! arrange, clip, measure) at the left, the view cube at the right, the part
//! gizmo on the selected part. The plate notice names its blocking issues.
//!
//! Sliced, a render mode over the same plate: the tool strip, gizmo and handles
//! stay (in Design), the vertical layer slider joins at the right edge, the
//! playback bar with the move slider along the bottom, and, while there is no
//! current slice, its state and progress. The legend is the Slice panel's.
//!
//! Monitor: while the printer runs a job Fab sliced, the slice view follows
//! it (the playback bar gets a "Following printer" toggle and the job's
//! layer bar); a job Fab has no slice of gets a card that says so, with what
//! the printer reports (`print::follow`).
//!
//! The printer camera can sit in the bottom-right corner (picture in
//! picture). Every control edits through the existing actions.

use crate::api::*;
use crate::api::PaneId;
use crate::params::AreaKind;
use crate::ui::keymap::{self, ShortcutId as Key};
use crate::print::timeline::{layer_span, shown_top_layer};
use crate::print::{format_time, PrintAction};
use crate::ui::parts::active_part;
use crate::ui::popover::{dropdown_clicked, menu_picked, open_menu, speed_in_menu, speed_label, speed_menu, speed_pick, MenuItem, MenuPlace, SpeedMenuKind};
use crate::ui::editors::Editor;
use crate::ui::shell::ShowPanel;
use fab_paint_field::StrokeOp;
use makepad_widgets_core::event::TouchState;
use makepad_widgets_core::tip::TipWidgetRefExt;
use makepad_widgets_core::*;

const SPEED_MENU: LiveId = live_id!(fab_stage_speed);
const SCULPT_BRUSHES: &[(&[LiveId], StrokeOp)] = &[
    (ids!(s_clay_add), StrokeOp::ClayAdd),
    (ids!(s_clay_carve), StrokeOp::ClayCarve),
    (ids!(s_raise), StrokeOp::Raise),
    (ids!(s_lower), StrokeOp::Lower),
    (ids!(s_crease), StrokeOp::Crease),
    (ids!(s_smooth), StrokeOp::Smooth),
    (ids!(s_flatten), StrokeOp::Flatten),
];
const CONTEXT_MENU: LiveId = live_id!(fab_stage_context);
/// The navigation gizmo's row's top inset; Mechanics adds its header strip's height, the other
/// modes the top toolbar's.
const NAV_TOP: f64 = 6.0;
/// The room the chosen tool's row takes under the toolbar (its gap above, its tallest, the Paint
/// row with its dials, and a gap below), that the navigation gizmo keeps clear of.
const CONTEXT_ROW: f64 = 10.0 + 50.0 + 6.0;
/// The top toolbar's top inset (`render_row`: none, it is the view's toolbar) and its height (an
/// editor toolbar's).
const RENDER_ROW_TOP: f64 = 0.0;
const RENDER_ROW_H: f64 = crate::ui::area_notch::TOOLBAR_H;
/// One row of Mechanics' header strip (a toolbar's height), and the gap under the strip before
/// Mechanics' tools.
const MECH_STRIP_ROW: f64 = crate::ui::area_notch::TOOLBAR_H;
const MECH_TOOLS_GAP: f64 = 12.0;
const PANE_LABEL_LEFT: f64 = 56.0;
const PANE_LABEL_PAD: f64 = 10.0;
/// The chip's small icon (`fab.icon_size_sm`) and its gap to the number.
const PANE_LABEL_ICON: f64 = 12.0 + 4.0;

/// How far down the view a slice's layer slider starts (px): the render modes and the slice's
/// chip sit above it. Its tags never reach higher, so a progress card over the slice ends above
/// it ([`crate::ui::progress_card`]).
pub const SLIDER_TOP: f64 = 300.0;

/// The Part sidebar's width at first, its range as its left edge is dragged, and the narrowest
/// Plate view that shows it (narrower, the view keeps its room and the toolbar's Part stays off).
pub const PART_SIDE_W: f64 = 300.0;
pub const PART_SIDE_MIN_W: f64 = 240.0;
pub const PART_SIDE_MAX_W: f64 = 640.0;
pub const PART_SIDE_MIN_VIEW: f64 = 640.0;
pub const PART_SIDE_HYST: f64 = 16.0;
/// Playback card, its margin and the space on either side of the sidebar.
pub const PART_SIDE_CLEAR_W: f64 = 340.0;

fn part_sidebar_width(preferred: f64, view_w: f64) -> f64 {
    let max_w = (view_w - PART_SIDE_CLEAR_W).clamp(PART_SIDE_MIN_W, PART_SIDE_MAX_W);
    preferred.clamp(PART_SIDE_MIN_W, max_w)
}

/// The selected sketch sheet or wall: the one selected spline's sheet or wall when any spline is
/// selected, else the picked 3D part's (matches `tools::sketch::lift_target`).
fn selected_wall(state: &AppState) -> Option<(String, String, SketchMake)> {
    let draft = crate::tools::sketch::draft();
    if !draft.selected.is_empty() {
        return match crate::tools::sketch::selected(state).as_slice() {
            [s] => crate::tools::sketch::extrusion_of(state, s)
                .filter(|(_, m)| matches!(m, SketchMake::Wall { .. }))
                .map(|(name, make)| (s.instance.clone(), name, make)),
            _ => None,
        };
    }
    let (s, name, make) = crate::tools::sketch::selected_part_extrusion(state)?;
    matches!(make, SketchMake::Wall { .. }).then(|| (s.instance.clone(), name, make))
}

/// The selected sketch extrusion or loft: an explicitly selected extruded top end shape first,
/// else the one selected spline's solid when any spline is selected, else the picked 3D part's
/// (matches `tools::sketch::lift_target`).
fn selected_extrusion(state: &AppState) -> Option<(String, String, SketchMake)> {
    let draft = crate::tools::sketch::draft();
    if let Some((s, name, make)) = crate::tools::sketch::selected_end_extrusion(state, &draft) {
        return Some((s.instance.clone(), name, make));
    }
    if !draft.selected.is_empty() {
        return match crate::tools::sketch::selected(state).as_slice() {
            [s] => crate::tools::sketch::extrusion_of(state, s)
                .filter(|(_, m)| matches!(m, SketchMake::Extrude { .. } | SketchMake::Loft { .. }))
                .map(|(name, make)| (s.instance.clone(), name, make)),
            _ => None,
        };
    }
    let (s, name, make) = crate::tools::sketch::selected_part_extrusion(state)?;
    matches!(
        make,
        SketchMake::Extrude { .. } | SketchMake::ExtrudeRegion { .. } | SketchMake::Loft { .. }
    )
    .then(|| (s.instance.clone(), name, make))
}

/// Contextual label for an extrusion/loft top or bottom edge input (`bevel` vs `chamfer`).
fn edge_bevel_label(is_top: bool, chamfer: bool) -> &'static str {
    match (is_top, chamfer) {
        (true, false) => "Top bevel",
        (true, true) => "Top chamfer",
        (false, false) => "Bottom bevel",
        (false, true) => "Bottom chamfer",
    }
}

/// Interpret a scrub or typed value from `ex_top` / `ex_bottom`: non-negative values keep the
/// current style (`bevel` or `chamfer`), while crossing below `0` flips to the opposite style
/// with magnitude `|raw|`.
fn signed_edge_bevel(raw: f64, current_chamfer: bool) -> (f64, bool) {
    if raw < -1e-6 {
        ((-raw).min(100.0), !current_chamfer)
    } else {
        (raw.clamp(0.0, 100.0), current_chamfer)
    }
}

fn set_value_input_label(cx: &mut Cx, field: &ValueInputRef, label: &str) {
    if let Some(mut inner) = field.borrow_mut() {
        if inner.label != label {
            inner.label = label.to_string();
            inner.redraw(cx);
        }
    }
}

/// An active extrusion eligible to convert its extruded top end shape into an editable loft spline.
fn convertible_extrusion(state: &AppState) -> Option<(String, String)> {
    let (instance, name, make) = selected_extrusion(state)?;
    let ok = match &make {
        SketchMake::Extrude { .. } => true,
        SketchMake::ExtrudeRegion { holes, .. } => holes.is_empty(),
        _ => false,
    };
    ok.then_some((instance, name))
}

/// The Part sidebar's gap to the view's right edge.
const PART_SIDE_RIGHT: f64 = 10.0;
/// The playback card's width (its pad as wide, less its padding).
const PAD_CARD_W: f64 = 264.0;
/// The slice pad's height in its card: the layer reads in its top left, what prints there in its
/// bottom left.
const PAD_H: f64 = 172.0;
/// Width of the vertical toolbar's expandable sketch sub-column (1 px vertical ruler + 8 px
/// horizontal margin + 32 px button column) and its expand/collapse durations in seconds.
const SKETCH_DRAWER_W: f64 = 41.0;
const SKETCH_DRAWER_OPEN_S: f64 = 0.24;
const SKETCH_DRAWER_CLOSE_S: f64 = 0.18;

/// Fast-launch, silky-settle quartic ease-out curve (`1 - (1 - t)^4`).
fn sketch_drawer_ease(t: f64) -> f64 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u * u
}

/// Which 3D primitive preset is offered in the floating toolbar's primitives sub-column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrimitiveKind {
    Box,
    Cylinder,
    Sphere,
    Cone,
    Torus,
    Loft,
    Sweep,
    Revolve,
}

impl PrimitiveKind {
    const ALL: [Self; 8] = [
        Self::Box,
        Self::Cylinder,
        Self::Sphere,
        Self::Cone,
        Self::Torus,
        Self::Loft,
        Self::Sweep,
        Self::Revolve,
    ];

    fn shape_id(self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Cylinder => "cylinder",
            Self::Sphere => "sphere",
            Self::Cone => "cone",
            Self::Torus => "torus",
            Self::Loft => "loft",
            Self::Sweep => "sweep",
            Self::Revolve => "revolve",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Box => "Box",
            Self::Cylinder => "Cylinder",
            Self::Sphere => "Sphere",
            Self::Cone => "Cone",
            Self::Torus => "Torus",
            Self::Loft => "Loft",
            Self::Sweep => "Sweep",
            Self::Revolve => "Revolve",
        }
    }

    fn svg(self) -> &'static str {
        match self {
            Self::Box => "self://resources/icons/prim_box.svg",
            Self::Cylinder => "self://resources/icons/prim_cylinder.svg",
            Self::Sphere => "self://resources/icons/prim_sphere.svg",
            Self::Cone => "self://resources/icons/prim_cone.svg",
            Self::Torus => "self://resources/icons/prim_torus.svg",
            Self::Loft => "self://resources/icons/prim_loft.svg",
            Self::Sweep => "self://resources/icons/prim_sweep.svg",
            Self::Revolve => "self://resources/icons/prim_revolve.svg",
        }
    }

    fn button_id(self) -> &'static [LiveId] {
        match self {
            Self::Box => ids!(pr_box),
            Self::Cylinder => ids!(pr_cylinder),
            Self::Sphere => ids!(pr_sphere),
            Self::Cone => ids!(pr_cone),
            Self::Torus => ids!(pr_torus),
            Self::Loft => ids!(pr_loft),
            Self::Sweep => ids!(pr_sweep),
            Self::Revolve => ids!(pr_revolve),
        }
    }
}

/// Which expandable submenu currently occupies the floating vertical toolbar's 2nd column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ToolbarDrawer {
    #[default]
    Sketch,
    Primitive,
}

/// Which sketch object type is currently selected to create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SketchToolKind {
    Spline,
    Polyline,
    Rect,
    Circle,
    Triangle,
    Polygon,
    Star,
}

impl SketchToolKind {
    const ALL: [Self; 7] = [
        Self::Spline,
        Self::Polyline,
        Self::Rect,
        Self::Circle,
        Self::Triangle,
        Self::Polygon,
        Self::Star,
    ];

    fn from_draft(d: &crate::tools::sketch::SketchDraft, remembered: Option<Self>) -> Self {
        match d.shape {
            None => if d.smooth { Self::Spline } else { Self::Polyline },
            Some(ShapeKind::Rect) => Self::Rect,
            Some(ShapeKind::Circle) => Self::Circle,
            Some(ShapeKind::Polygon) => {
                if remembered == Some(Self::Polygon) {
                    Self::Polygon
                } else if remembered == Some(Self::Triangle) || d.sides == 3 {
                    Self::Triangle
                } else {
                    Self::Polygon
                }
            }
            Some(ShapeKind::Star) => Self::Star,
        }
    }

    fn svg(self) -> &'static str {
        match self {
            Self::Spline => "self://resources/icons/sketch.svg",
            Self::Polyline => "self://resources/icons/polyline.svg",
            Self::Rect => "self://resources/icons/shape_rect.svg",
            Self::Circle => "self://resources/icons/shape_circle.svg",
            Self::Triangle => "self://resources/icons/shape_triangle.svg",
            Self::Polygon => "self://resources/icons/shape_polygon.svg",
            Self::Star => "self://resources/icons/shape_star.svg",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Spline => "Spline",
            Self::Polyline => "Polyline",
            Self::Rect => "Rectangle",
            Self::Circle => "Circle",
            Self::Triangle => "Triangle",
            Self::Polygon => "Polygon",
            Self::Star => "Star",
        }
    }

    fn has_corners(self) -> bool {
        matches!(self, Self::Polygon | Self::Star)
    }

    fn has_undo_point(self) -> bool {
        matches!(self, Self::Spline | Self::Polyline)
    }

    fn button_id(self) -> &'static [LiveId] {
        match self {
            Self::Spline => ids!(sk_spline),
            Self::Polyline => ids!(sk_poly),
            Self::Rect => ids!(sk_rect),
            Self::Circle => ids!(sk_circle),
            Self::Triangle => ids!(sk_triangle),
            Self::Polygon => ids!(sk_polygon),
            Self::Star => ids!(sk_star),
        }
    }

    fn apply_to_draft(self, d: &mut crate::tools::sketch::SketchDraft, prev: Option<Self>) {
        match self {
            Self::Spline => {
                d.smooth = true;
                d.shape = None;
            }
            Self::Polyline => {
                d.smooth = false;
                d.shape = None;
            }
            Self::Rect => {
                d.shape = Some(ShapeKind::Rect);
                d.points.clear();
            }
            Self::Circle => {
                d.shape = Some(ShapeKind::Circle);
                d.points.clear();
            }
            Self::Triangle => {
                d.shape = Some(ShapeKind::Polygon);
                d.sides = 3;
                d.points.clear();
            }
            Self::Polygon => {
                let prev_shape = d.shape;
                d.shape = Some(ShapeKind::Polygon);
                if prev != Some(Self::Polygon) && (prev_shape != Some(ShapeKind::Polygon) || d.sides <= 3) {
                    d.sides = 6;
                }
                d.points.clear();
            }
            Self::Star => {
                let prev_shape = d.shape;
                d.shape = Some(ShapeKind::Star);
                if prev != Some(Self::Star) && (prev_shape != Some(ShapeKind::Star) || d.sides < 3) {
                    d.sides = 5;
                }
                d.points.clear();
            }
        }
    }
}

/// What a playhead step ([`PrintAction::moves_playhead`]) changes: the slice in the view, the
/// layer slider, the transport with its time and layer readouts, a resin printer's layer and
/// the headset's view. Everything else in the stage and the panels stays as it was drawn.
pub const PLAYHEAD: &[&[LiveId]] = &[ids!(viewport), ids!(slice_ui.bottom.bar_row.bar), ids!(slice_ui.resin_ui), ids!(xr)];

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    // A floating card over the view (the tool strips' card).
    let Float = mod.widgets.FabFloat{}
    // A floating row of the chosen tool's tools: as wide as its tools, never wider than the view
    // (then it scrolls sideways: drag it, or the wheel).
    let ToolRow = mod.widgets.FabToolScroll{
        width: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}}
        height: Fit
        cursor: MouseCursor.Default
        show_bg: true
        draw_bg: mod.draw.FabFloatBg{}
    }
    // The slice status chip's floating face, sized for a pane caption.
    let PaneLabel = Float{
        visible: false
        grab_key_focus: false
        flow: Right
        align: Align{y: 0.5}
        margin: Inset{left: 10 top: 10}
        padding: Inset{left: #(PANE_LABEL_PAD) right: #(PANE_LABEL_PAD) top: 5 bottom: 5}
        icon := mod.widgets.FabIconSmall{ visible: false margin: Inset{right: 4} }
        label := mod.widgets.FabLabelSmall{ text: "" }
    }
    let Tool = mod.widgets.FabTool{}
    // A toggle of the view bar, as tall as the render switch's segments.
    // A tile of View options' grid: its icon over its name, lit (the accent, black ink) while on.
    let OptionTile = mod.widgets.FabIconCheck{
        width: 88 height: 60
        flow: Down align: Align{x: 0.5 y: 0.5}
        padding: Inset{left: 4 right: 4 top: 8 bottom: 6}
        icon_walk: Walk{width: 18 height: 18}
        label_walk: Walk{width: Fit height: Fit margin: Inset{top: 6}}
        draw_text +: {
            color: fab.color_toggle_ink
            color_hover: fab.color_toggle_label_hover
            color_down: fab.color_toggle_label_down
            color_focus: fab.color_toggle_ink
            color_active: fab.color_toggle_ink_active
            text_style: theme.font_regular{font_size: fab.font_size_small}
        }
    }
    let ViewToggle = mod.widgets.FabIconCheck{
        width: 28
        height: 24
        padding: Inset{left: 6 right: 6 top: 4 bottom: 4}
    }
    // A button of the view bar (an action, not a toggle), as big as its toggles.
    let ViewButton = mod.widgets.FabIconButton{
        width: 28
        height: 24
        padding: Inset{left: 6 right: 6 top: 4 bottom: 4}
        icon_walk: Walk{width: 16 height: 16}
    }
    let Sep = mod.widgets.FabToolSep{}
    // the separator in a row of tools (the context bar's)
    let VSep = View{ width: 1 height: 20 margin: Inset{left: 5 right: 5} show_bg: true draw_bg +: {
        color: uniform(#xffffff1a)
        pixel: fn() { return vec4(self.color.xyz * self.color.w, self.color.w) }
    } }

    // The primary pane keeps all tools and gizmos, clipped to its own rectangle.
    let Primary = View{
        width: Fill
        height: Fill
        flow: Overlay
        // Frontmost controls, then Mechanics' picker, then the viewport.
        event_order: EventOrder.Up
        show_bg: true
        draw_bg +: { color: fab.color_vp_bg_bottom }

        viewport := FabViewport{}
        design_overlay := View{
            width: Fill height: Fill flow: Overlay
            tool_overlay := FabToolOverlay{}
            part_gizmo := mod.widgets.FabPartGizmo{}
            shape_handles := mod.widgets.FabShapeHandles{}
            test_cube := mod.widgets.FabTestCube{}
            force_editor := mod.widgets.FabForceEditor{}
        }
        mech_grab := mod.widgets.FabMechGrab{}

        // ---- model view ----
        model_ui := View{
            width: Fill
            height: Fill
            flow: Overlay
            left := View{
                width: Fit
                height: Fill
                flow: Right
                spacing: 4
                // under the view's toolbar, a gap clear of it
                padding: Inset{left: 10 top: #(crate::ui::area_notch::TOOLBAR_H + 10.0)}
                // The rail and the shape bar draw in lists of their own: the view redrawing
                // (each step of a drag) reuses them. What they show is set as the stage draws.
                tools := Float{
                    new_batch: true
                    flow: Right
                    align: Align{y: 0.0}
                    padding: 3
                    spacing: 0
                    rail := View{
                        width: Fit
                        height: Fit
                        flow: Down
                        spacing: 1
                        FabTip{ text: #(keymap::tooltip(Key::Shape))
                            t_shape := Tool{ a11y: {label: "Edit shape"} draw_icon +: { svg: crate_resource("self://resources/icons/shape.svg") } }
                        }
                        FabTip{ text: #(format!("{}: its tools open at the top of the view", keymap::tooltip(Key::Paint)))
                            t_paint := Tool{ a11y: {label: "Paint"} draw_icon +: { svg: crate_resource("self://resources/icons/paint.svg") } }
                        }
                        FabTip{ text: #(format!("{}: its tools open at the top of the view", keymap::tooltip(Key::Sculpt)))
                            t_sculpt := Tool{ a11y: {label: "Sculpt"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt.svg") } }
                        }
                        FabTip{ text: #(format!("{}: its kinds open at the top of the view", keymap::tooltip(Key::Force)))
                            t_force := Tool{ a11y: {label: "Force"} draw_icon +: { svg: crate_resource("self://resources/icons/force.svg") } }
                        }
                        Sep{}
                        section_tip := FabTip{ text: #(keymap::tooltip(Key::Section))
                            t_clip := Tool{ a11y: {label: "Clip"} draw_icon +: { svg: crate_resource("self://resources/icons/clip.svg") } }
                        }
                        FabTip{ text: #(keymap::tooltip(Key::Measure))
                            t_measure := Tool{ a11y: {label: "Measure"} draw_icon +: { svg: crate_resource("self://resources/icons/measure.svg") } }
                        }
                        no_trees_tip := FabTip{ text: "No trees here: drag on the bed where no tree support may stand or grow (m.no_trees in the nearest object's script). Alt draws a disc"
                            t_no_trees := Tool{ a11y: {label: "No trees here"} draw_icon +: { svg: crate_resource("self://resources/icons/no_trees.svg") } }
                        }
                        settings_here_tip := FabTip{ text: #(SETTINGS_HERE_TIP)
                            t_settings_here := Tool{ a11y: {label: "Print settings here"} draw_icon +: { svg: crate_resource("self://resources/icons/settings_here.svg") } }
                        }
                        Sep{}
                        // 3D Primitives: expands a 2nd vertical column with 3D primitive shapes; its icon shows the last added primitive
                        prim_tip := FabTip{ text: "3D Primitives (Box): click to add a 3D primitive"
                            t_prim := Tool{ independent: true a11y: {label: "3D Primitives"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_box.svg") } }
                        }
                        // Sketch: expands a 2nd vertical column with sketch objects; its icon shows the active option
                        sketch_tip := FabTip{ text: "Sketch (Spline): click to pick a sketch object to draw"
                            t_sketch := Tool{ independent: true a11y: {label: "Sketch"} draw_icon +: { svg: crate_resource("self://resources/icons/sketch.svg") } }
                        }
                        Sep{}
                        // Arrange: its row across the top (the gap, and the button that arranges)
                        FabTip{ text: "Arrange every part on the plate: set the gap, then Arrange"
                            arrange_all := Tool{ independent: true a11y: {label: "Arrange plate"} draw_icon +: { svg: crate_resource("self://resources/icons/arrange.svg") } }
                        }
                    }
                    // Expandable 2nd column revealing 2D sketch or 3D primitive creation options
                    sketch_drawer := View{
                        visible: false
                        clip_x: true
                        clip_y: true
                        width: 0.0
                        height: Fit
                        flow: Right
                        align: Align{y: 0.0}
                        sketch_div := mod.widgets.FabVRule{
                            width: 1
                            height: 232
                            margin: Inset{left: 4 right: 4 top: 4 bottom: 4}
                            draw_bg +: { color: uniform(#xffffff28) }
                        }
                        sketch_col := View{
                            width: 32
                            height: Fit
                            flow: Down
                            spacing: 1
                            FabTip{ text: "Spline: a smooth curve through the points"
                                sk_spline := Tool{ independent: true a11y: {label: "Spline"} draw_icon +: { svg: crate_resource("self://resources/icons/sketch.svg") } }
                            }
                            FabTip{ text: "Polyline: straight edges between the points"
                                sk_poly := Tool{ independent: true a11y: {label: "Polyline"} draw_icon +: { svg: crate_resource("self://resources/icons/polyline.svg") } }
                            }
                            Sep{}
                            // parametric shapes, drawn with a drag: a rectangle corner to corner, the
                            // others from their middle out; their handles change them afterwards
                            FabTip{ text: "Rectangle: drag corner to corner; its corner handle rounds it"
                                sk_rect := Tool{ independent: true a11y: {label: "Rectangle"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_rect.svg") } }
                            }
                            FabTip{ text: "Circle: drag from its middle out"
                                sk_circle := Tool{ independent: true a11y: {label: "Circle"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_circle.svg") } }
                            }
                            FabTip{ text: "Triangle: drag from its middle out"
                                sk_triangle := Tool{ independent: true a11y: {label: "Triangle"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_triangle.svg") } }
                            }
                            FabTip{ text: "Polygon: drag from its middle out (Corners sets how many)"
                                sk_polygon := Tool{ independent: true a11y: {label: "Polygon"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_polygon.svg") } }
                            }
                            FabTip{ text: "Star: drag from its middle out; its inner handle sets its points' depth (Points sets how many)"
                                sk_star := Tool{ independent: true a11y: {label: "Star"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_star.svg") } }
                            }
                        }
                        prim_col := View{
                            visible: false
                            width: 32
                            height: Fit
                            flow: Down
                            spacing: 1
                            FabTip{ text: "Box: add a 3D box primitive onto the plate"
                                pr_box := Tool{ independent: true a11y: {label: "Box"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_box.svg") } }
                            }
                            FabTip{ text: "Cylinder: add a 3D cylinder primitive onto the plate"
                                pr_cylinder := Tool{ independent: true a11y: {label: "Cylinder"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_cylinder.svg") } }
                            }
                            FabTip{ text: "Sphere: add a 3D sphere primitive onto the plate"
                                pr_sphere := Tool{ independent: true a11y: {label: "Sphere"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_sphere.svg") } }
                            }
                            FabTip{ text: "Cone: add a 3D cone primitive onto the plate"
                                pr_cone := Tool{ independent: true a11y: {label: "Cone"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_cone.svg") } }
                            }
                            FabTip{ text: "Torus: add a 3D torus primitive onto the plate"
                                pr_torus := Tool{ independent: true a11y: {label: "Torus"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_torus.svg") } }
                            }
                            Sep{}
                            FabTip{ text: "Loft: add a lofted 3D form through sections"
                                pr_loft := Tool{ independent: true a11y: {label: "Loft"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_loft.svg") } }
                            }
                            FabTip{ text: "Sweep: add a swept 3D form along a path"
                                pr_sweep := Tool{ independent: true a11y: {label: "Sweep"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_sweep.svg") } }
                            }
                            FabTip{ text: "Revolve: add a revolved 3D form about an axis"
                                pr_revolve := Tool{ independent: true a11y: {label: "Revolve"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_revolve.svg") } }
                            }
                        }
                    }
                }
            }
            // Test prints: the tests and their properties in a floating sidebar at the view's bottom
            // right (the toolbar's Tests), growing upward no higher than under the gizmo's column
            tests_side := View{
                visible: false
                width: Fill height: Fill flow: Right
                align: Align{x: 1.0 y: 1.0}
                padding: Inset{top: #(crate::ui::area_notch::TOOLBAR_H + 116.0) right: 10 bottom: 10}
                // as high as its tests need, never past the view's room
                tests_card := Float{
                    width: 380 height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}} flow: Down
                    padding: Inset{left: 4 right: 4 top: 6 bottom: 6}
                    View{
                        width: Fill height: Fit flow: Right align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 2 bottom: 4}
                        mod.widgets.FabLabel{ width: Fill text: "Tests" draw_text +: { text_style: theme.font_bold{font_size: fab.font_size_ui} } }
                        side_add_tip := FabTip{ text: #(crate::ui::test_prints::ADD_TIP)
                            side_add := ViewButton{ a11y: {label: "Add test cube"} draw_icon +: { svg: crate_resource("self://resources/icons/plus.svg") } }
                        }
                        FabTip{ text: "Close the tests"
                            tests_close := ViewButton{ a11y: {label: "Close tests"} draw_icon +: { svg: crate_resource("self://resources/icons/close.svg") } }
                        }
                    }
                    tests_totals := mod.widgets.FabLabelSmall{ visible: false width: Fill margin: Inset{left: 8 right: 8 bottom: 4} text: "" }
                    tests_scroll := mod.widgets.FabScroll{
                        height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}}
                        padding: Inset{left: 2 right: 2 top: 0}
                        tests := mod.widgets.FabTestSections{}
                    }
                }
            }
            // Design: the picked part's editor in a sidebar at the view's right edge, under the
            // gizmo's column (the toolbar's Part), while a part is picked and the view has room
            // for it; at the view's foot, as tall as its sections, never past the view's room
            // (then it scrolls).
            part_side := View{
                visible: false
                width: Fill height: Fill flow: Right
                align: Align{x: 1.0 y: 0.0}
                padding: Inset{top: #(crate::ui::area_notch::TOOLBAR_H + 116.0) right: #(PART_SIDE_RIGHT) bottom: 10}
                part_col := View{
                    width: Fit height: Fill flow: Down
                    // the room the card may grow into, upward from its foot
                    part_room := View{
                        width: Fit height: Fill flow: Down
                        align: Align{y: 1.0}
                        part_card := Float{
                            width: #(PART_SIDE_W) height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}} flow: Overlay
                            padding: Inset{left: 3 right: 3 top: 3 bottom: 3}
                            // on the panels' ground, so its sections sit on their own colour
                            draw_bg +: { color: fab.color_editor }
                            part := mod.widgets.FabPartPanel{
                                is_sidebar: true
                                show_bg: false
                                height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}}
                                editor_bar +: {
                                    padding: Inset{left: 8 right: 2}
                                    draw_bg +: { line: 0.0 }
                                    rule +: { visible: false }
                                    title +: { visible: true }
                                    side_close +: { visible: true }
                                }
                                body +: { height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}} }
                            }
                            // its left edge: a drag makes the sidebar wider or narrower
                            part_grip := View{
                                width: 6 height: Fill
                                margin: Inset{left: -3}
                                cursor: MouseCursor.EwResize
                                show_bg: true
                                draw_bg +: {
                                    hover: instance(0.0)
                                    pixel: fn() {
                                        let line = 1.0 - step(1.0, abs(self.pos.x * self.rect_size.x - 3.0))
                                        return vec4(fab.color_accent.xyz, 1.0) * line * self.hover
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // The chosen tool's own tools (Paint, Edit shape, Sculpt, Force): a floating row across the
            // top of the view under its toolbar, centred in the room right of the rail.
            // (rows stack, each at most the view's width and scrolling past it: none reaches
            // into the next area)
            context := View{
                width: Fill
                height: Fit
                flow: Down spacing: 6
                align: Align{x: 0.5}
                // clear of the rail on the left and the axis gizmo on the right
                padding: Inset{left: 58 right: 96 top: #(crate::ui::area_notch::TOOLBAR_H + 10.0)}
                    // The paint tools and the brush's settings and colour, for as long as Paint is the tool.
                    paint_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 1
                        a11y: {role: "radio_group" label: "Paint tools"}
                        FabTip{ text: #(format!("{}: drag on a part. Hold {} to erase", keymap::tooltip(Key::PaintBrush), keymap::shortcut(Key::PaintInvert)))
                            p_brush := Tool{ a11y: {label: "Paint brush"} draw_icon +: { svg: crate_resource("self://resources/icons/paint.svg") } }
                        }
                        FabTip{ text: #(format!("{}: paint the part's own colour back. Hold {} to paint", keymap::tooltip(Key::PaintErase), keymap::shortcut(Key::PaintInvert)))
                            p_erase := Tool{ a11y: {label: "Erase"} draw_icon +: { svg: crate_resource("self://resources/icons/erase.svg") } }
                        }
                        FabTip{ text: #(format!("{}: click a feature to fill it; {} adds more. Hold {} to erase", keymap::tooltip(Key::PaintFeature), keymap::shortcut(Key::PaintExtend), keymap::shortcut(Key::PaintInvert)))
                            p_feature := Tool{ a11y: {label: "Fill feature"} draw_icon +: { svg: crate_resource("self://resources/icons/fill_feature.svg") } }
                        }
                        FabTip{ text: #(format!("{}: click a part to fill all of it. Hold {} to erase", keymap::tooltip(Key::PaintPart), keymap::shortcut(Key::PaintInvert)))
                            p_part := Tool{ a11y: {label: "Fill part"} draw_icon +: { svg: crate_resource("self://resources/icons/fill_part.svg") } }
                        }
                        FabTip{ text: #(format!("{}: the fill spreads until an edge sharper than the angle. Hold {} to erase", keymap::tooltip(Key::PaintFlood), keymap::shortcut(Key::PaintInvert)))
                            p_smooth := Tool{ a11y: {label: "Smooth fill"} draw_icon +: { svg: crate_resource("self://resources/icons/fill_smooth.svg") } }
                        }
                        FabTip{ text: #(format!("{}: click a part to fill it with a pattern of its own colour and the paint colour, through its volume", keymap::tooltip(Key::PaintPattern)))
                            p_pattern := Tool{ a11y: {label: "Pattern fill"} draw_icon +: { svg: crate_resource("self://resources/icons/fill_pattern.svg") } }
                        }
                        dials_sep := VSep{}
                        FabTip{ text: #(format!("Brush diameter in mm ({} in the view, {} and {}): drag up or down, or scroll", keymap::shortcut(Key::PaintSizeScroll), keymap::shortcut(Key::PaintSmaller), keymap::shortcut(Key::PaintLarger)))
                            diameter := mod.widgets.FabBrushDial{ width: 38}
                        }
                        FabTip{ text: "Smooth fill angle: the sharpest edge it spreads over. Drag up or down, or scroll"
                            angle := mod.widgets.FabBrushDial{ width: 38 angle: true }
                        }
                        FabTip{ text: "Pattern: cells, noise, marble, bands or a ramp up the part. Click for the next"
                            pattern_kind := mod.widgets.FabPatternDial{ width: 38 which: 0 }
                        }
                        FabTip{ text: "Pattern size in mm: a cell, a swirl, a band. Drag up or down, or scroll"
                            pattern_scale := mod.widgets.FabPatternDial{ width: 38 which: 1 }
                        }
                        FabTip{ text: "Pattern seed: another number, another pattern of the kind. Drag up or down, or scroll"
                            pattern_seed := mod.widgets.FabPatternDial{ width: 38 which: 2 }
                        }
                        FabTip{ text: "Sharpness: 0 blends the colours (printed dithered), 1 turns one into the other at once. Drag up or down, or scroll"
                            pattern_sharp := mod.widgets.FabPatternDial{ width: 38 which: 3 }
                        }
                        FabTip{ text: "Balance: more of the paint colour (up) or of the part's own (down). Drag up or down, or scroll"
                            pattern_balance := mod.widgets.FabPatternDial{ width: 38 which: 4 }
                        }
                        palette_sep := VSep{}
                        palette_tip := FabTip{ text: "Material colour: click a swatch to paint with it"
                            palette := mod.widgets.FabPaintPalette{ width: Fit }
                        }
                        supports_sep := VSep{}
                        FabTip{ text: "Block supports: paint where no support may stand or touch (m.support_block). Erase takes it off"
                            p_block := Tool{ independent: true a11y: {label: "Block supports"} draw_icon +: { svg: crate_resource("self://resources/icons/support_block.svg") } }
                        }
                        FabTip{ text: "Enforce supports: paint where supports always go, however shallow the face (m.support_enforce). Erase takes it off"
                            p_enforce := Tool{ independent: true a11y: {label: "Enforce supports"} draw_icon +: { svg: crate_resource("self://resources/icons/supports.svg") } }
                        }
                    }
                    shape_bar := ToolRow{
                        new_batch: true
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 1
                        a11y: {role: "radio_group" label: "Shape tools"}
                        // What a click picks (for the AI's chat): the kind filter.
                        FabTip{ text: "Pick any: what lies under the pointer, an edge near it, else the face or feature"
                            k_any := Tool{ a11y: {label: "Pick any"} draw_icon +: { svg: crate_resource("self://resources/icons/pick_any.svg") } }
                        }
                        FabTip{ text: "Pick faces: a part's face (on a part drawn from its field, the edit)"
                            k_face := Tool{ a11y: {label: "Pick faces"} draw_icon +: { svg: crate_resource("self://resources/icons/pick_face.svg") } }
                        }
                        FabTip{ text: "Pick edges: a part's edge (on a part drawn from its field, a crease or an edit's edges)"
                            k_edge := Tool{ a11y: {label: "Pick edges"} draw_icon +: { svg: crate_resource("self://resources/icons/pick_edge.svg") } }
                        }
                        FabTip{ text: "Pick features: a hole, a boss, a fillet, as the model names them"
                            k_feature := Tool{ a11y: {label: "Pick features"} draw_icon +: { svg: crate_resource("self://resources/icons/pick_feature.svg") } }
                        }
                        FabTip{ text: "Pick bodies: the whole solid under the pointer"
                            k_body := Tool{ a11y: {label: "Pick bodies"} draw_icon +: { svg: crate_resource("self://resources/icons/pick_body.svg") } }
                        }
                        VSep{}
                        FabTip{ text: "Subtract a box from the picked node (or the part): drag its handles to place it"
                            s_cut_box := Tool{ a11y: {label: "Subtract box"} draw_icon +: { svg: crate_resource("self://resources/icons/cut_box.svg") } }
                        }
                        FabTip{ text: "Subtract a cylinder from the picked node (or the part): drag its handles to place it"
                            s_cut_cyl := Tool{ a11y: {label: "Subtract cylinder"} draw_icon +: { svg: crate_resource("self://resources/icons/cut_cylinder.svg") } }
                        }
                        FabTip{ text: "Subtract a sphere from the picked node (or the part): drag its handles to place it"
                            s_cut_sphere := Tool{ a11y: {label: "Subtract sphere"} draw_icon +: { svg: crate_resource("self://resources/icons/cut_sphere.svg") } }
                        }
                        VSep{}
                        FabTip{ text: "Add box to part: a plinth under the part to stand it on"
                            s_add_box := Tool{ a11y: {label: "Add box to part"} draw_icon +: { svg: crate_resource("self://resources/icons/add_box.svg") } }
                        }
                        FabTip{ text: "Add cylinder to part: a disc under the part to stand it on"
                            s_add_cyl := Tool{ a11y: {label: "Add cylinder to part"} draw_icon +: { svg: crate_resource("self://resources/icons/add_cylinder.svg") } }
                        }
                        FabTip{ text: "Add sphere to part: attach it to the picked node (or the part) and drag its handles to place it"
                            s_add_sphere := Tool{ a11y: {label: "Add sphere to part"} draw_icon +: { svg: crate_resource("self://resources/icons/add_sphere.svg") } }
                        }
                        VSep{}
                        FabTip{ text: "Cut bottom: cut everything below a level just over the bed (drag its handle to set the height)"
                            s_cut_bottom := Tool{ a11y: {label: "Cut bottom"} draw_icon +: { svg: crate_resource("self://resources/icons/cut_bottom.svg") } }
                        }
                        FabTip{ text: "Cut with a plane: a slab to move and turn; keeps the other side"
                            s_cut_plane := Tool{ a11y: {label: "Cut with plane"} draw_icon +: { svg: crate_resource("self://resources/icons/cut_plane.svg") } }
                        }
                        FabTip{ text: "Keep both halves, add pins: split the part where its cut plane is (or level through its middle) with alignment pins sized for the printer; each half goes on the plate flat side down"
                            s_split := Tool{ a11y: {label: "Keep both halves, add pins"} draw_icon +: { svg: crate_resource("self://resources/icons/split_pins.svg") } }
                        }
                        VSep{}
                        FabTip{ text: "Place on plate: sit the part's lowest point on the bed"
                            s_place := Tool{ a11y: {label: "Place on plate"} draw_icon +: { svg: crate_resource("self://resources/icons/place_plate.svg") } }
                        }
                        FabTip{ text: #(format!("Lay flat: click a surface of the part, or of a test print's piece, to turn it face down onto the bed ({} cancels)", keymap::shortcut(Key::Cancel)))
                            s_lay_flat := Tool{ independent: true a11y: {label: "Lay flat"} draw_icon +: { svg: crate_resource("self://resources/icons/lay_flat.svg") } }
                        }
                    }
                    sculpt_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 1
                        a11y: {role: "radio_group" label: "Sculpt tools"}
                        FabTip{ text: #(keymap::tooltip(Key::SculptClayAdd))
                            s_clay_add := Tool{ a11y: {label: "Clay Add"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt_clay_add.svg") } }
                        }
                        FabTip{ text: #(keymap::tooltip(Key::SculptClayCarve))
                            s_clay_carve := Tool{ a11y: {label: "Clay Carve"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt_clay_carve.svg") } }
                        }
                        FabTip{ text: #(format!("{}: drag on a part. Hold {} to lower", keymap::tooltip(Key::SculptRaise), keymap::shortcut(Key::SculptInvert)))
                            s_raise := Tool{ a11y: {label: "Raise"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt_raise.svg") } }
                        }
                        FabTip{ text: #(format!("{}: drag on a part. Hold {} to raise", keymap::tooltip(Key::SculptLower), keymap::shortcut(Key::SculptInvert)))
                            s_lower := Tool{ a11y: {label: "Lower"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt_lower.svg") } }
                        }
                        FabTip{ text: #(format!("{}: cut a sharp groove", keymap::tooltip(Key::SculptCrease)))
                            s_crease := Tool{ a11y: {label: "Crease"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt_crease.svg") } }
                        }
                        FabTip{ text: #(keymap::tooltip(Key::SculptSmooth))
                            s_smooth := Tool{ a11y: {label: "Smooth"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt_smooth.svg") } }
                        }
                        FabTip{ text: #(keymap::tooltip(Key::SculptFlatten))
                            s_flatten := Tool{ a11y: {label: "Flatten"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt_flatten.svg") } }
                        }
                        VSep{}
                        FabTip{ text: #(format!("Brush diameter in mm ({} in the view, {} and {}): drag up or down, or scroll", keymap::shortcut(Key::SculptSizeScroll), keymap::shortcut(Key::SculptSmaller), keymap::shortcut(Key::SculptLarger)))
                            diameter := mod.widgets.FabBrushDial{ width: 38 sculpt: true }
                        }
                        FabTip{ text: "Sculpt strength (0.1 to 1.0): drag up or down, or scroll"
                            strength := mod.widgets.FabBrushDial{ width: 38 sculpt: true strength: true }
                        }
                    }
                    // Sketch: options for the currently active sketch object type (creation buttons live
                    // in the vertical toolbar's expandable 2nd column).
                    sketch_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 4 top: 3 bottom: 3}
                        spacing: 2
                        a11y: {label: "Sketch"}
                        sk_kind := mod.widgets.FabLabelSmall{ text: "Spline" margin: Inset{right: 4} draw_text +: { color: fab.color_text_dim } }
                        VSep{}
                        FabTip{ text: "Snap: points and moves catch the origin, the splines' points and middles, the axes, else whole millimetres"
                            sk_snap := Tool{ independent: true a11y: {label: "Snap"} draw_icon +: { svg: crate_resource("self://resources/icons/frame_sel.svg") } }
                        }
                        sk_sides_tip := FabTip{ visible: false text: "How many corners the polygon has (and any selected polygon)"
                            sk_sides := mod.widgets.ValueInput{width: 100 height: 26 label: "Corners" a11y: {label: "Corners"} min: 3.0 max: 32.0 step: 1.0 precision: 0}
                        }
                        VSep{}
                        FabTip{ text: "The height of the plane the next section is drawn on (in Design view, may be below 0; each closed section raises it)"
                            sk_height := mod.widgets.ValueInput{width: 120 height: 26 label: "Height" a11y: {label: "Sketch height"} min: -400.0 max: 400.0 step: 1.0 precision: 0 suffix: " mm"}
                        }
                        VSep{}
                        sk_undo_tip := FabTip{ text: "Take the last point back (Backspace)"
                            sk_undo := Tool{ independent: true a11y: {label: "Undo point"} draw_icon +: { svg: crate_resource("self://resources/icons/undo.svg") } }
                        }
                        FabTip{ text: "New sketch: the next curve or shape starts a fresh sketch on the bed"
                            sk_clear := Tool{ independent: true a11y: {label: "New sketch"} draw_icon +: { svg: crate_resource("self://resources/icons/plus.svg") } }
                        }
                        VSep{}
                        FabTip{ text: "Done sketching (Escape)"
                            sk_done := ViewButton{ a11y: {label: "Done sketching"} draw_icon +: { svg: crate_resource("self://resources/icons/close.svg") } }
                        }
                    }
                    // The selected splines: the solids made of them, and taking them out.
                    spline_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Splines"}
                        spline_count := mod.widgets.FabLabelSmall{ text: "" margin: Inset{right: 4} draw_text +: { color: fab.color_text_dim } }
                        sp_close_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            FabTip{ text: "Close the selected open polyline or spline into a closed loop so it can be extruded"
                                sp_close := mod.widgets.FabButton{ text: "Close" height: 26 }
                            }
                            VSep{}
                        }
                        sp_loft_group := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            FabTip{ text: "Loft: a part through the selected closed splines, bottom to top (each at its own height)"
                                sp_loft := mod.widgets.FabButton{ text: "Loft" height: 26 }
                            }
                            VSep{}
                        }
                        FabTip{ text: "Extrude: raise each selected closed shape or spline into a 3D solid (with height, bevel, chamfer and taper handles)"
                            sp_extrude := mod.widgets.FabButton{ text: "Extrude" height: 26 }
                        }
                        sp_wall_tip := FabTip{ text: "Wall: raise a hollow wall along each selected closed outline (height, thickness, side and taper editable)"
                            sp_wall := mod.widgets.FabButton{ text: "Wall" height: 26 }
                        }
                        FabTip{ text: "How high Extrude raises a spline"
                            sp_height := mod.widgets.ValueInput{width: 104 height: 26 label: "Height" a11y: {label: "Extrude height"} min: 0.1 max: 400.0 step: 1.0 precision: 1 suffix: " mm"}
                        }
                        sp_curve_group := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            VSep{}
                            FabTip{ text: "Lathe: the spline read as a profile (across from its leftmost point the radius, along Y the height) turned about the upright through that point"
                                sp_lathe := mod.widgets.FabButton{ text: "Lathe" height: 26 }
                            }
                            FabTip{ text: "Sweep: a closed spline (the profile) along an open one (the path); select one of each"
                                sp_sweep := mod.widgets.FabButton{ text: "Sweep" height: 26 }
                            }
                        }
                        VSep{}
                        FabTip{ text: "Project: drape the selected 2D shape or spline onto any 3D object's surface (flat or irregular/curved), ready to extrude off the surface"
                            sp_project := mod.widgets.FabButton{ text: "Project" height: 26 }
                        }
                        sp_proj_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            View{
                                width: Fit height: Fit flow: Right align: Align{y: 0.5}
                                a11y: {role: "radio_group" label: "Projected extrusion cap style"}
                                FabTip{ text: "Conformal: extrude uniformly along the curved 3D surface"
                                    sp_proj_conformal := mod.widgets.FabSegmentTab{ text: "Conformal" a11y: {label: "Conformal"} }
                                }
                                FabTip{ text: "Flat cap: extrude off the curved surface to a flat top face"
                                    sp_proj_flat := mod.widgets.FabSegmentTab{ text: "Flat cap" a11y: {label: "Flat cap"} }
                                }
                            }
                            FabTip{ text: "Unproject: remove the 3D surface projection and return the shape to its sketch plane"
                                sp_unproject := mod.widgets.FabButton{ text: "Unproject" height: 26 }
                            }
                        }
                    }
                    // The selected extrusion or loft: height/taper/rotation (for extrusions),
                    // independent top & bottom bevel/chamfer controls, and Convert to spline.
                    bevel_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Extrusion"}
                        ex_end_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 6
                            ex_end_label := mod.widgets.FabLabelSmall{ text: "Extruded shape" draw_text +: { color: fab.color_text_dim } }
                            FabTip{ text: "Convert this extruded top shape into an editable vector spline (lets you manipulate vectors and chain further extrusions)"
                                ex_to_spline_accent := mod.widgets.FabButtonAccent{ text: "To spline" height: 26 padding: Inset{left: 12 right: 12} }
                            }
                            VSep{}
                        }
                        ex_shape_group := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            ex_height_tip := FabTip{ text: "How high the spline is raised (the arrow on the part sets it too)"
                                ex_height := mod.widgets.ValueInput{width: 108 height: 26 label: "Height" a11y: {label: "Extrusion height"} min: 0.2 max: 400.0 step: 0.5 precision: 1 suffix: " mm"}
                            }
                            FabTip{ text: "Scale of the extruded top shape relative to the base (100%: straight)"
                                ex_taper := mod.widgets.ValueInput{width: 96 height: 26 label: "Taper" a11y: {label: "Extrusion taper"} min: 5.0 max: 800.0 step: 5.0 precision: 0 suffix: "%"}
                            }
                            FabTip{ text: "Rotation of the extruded top shape about its center (twist)"
                                ex_twist := mod.widgets.ValueInput{width: 96 height: 26 label: "Rotate" a11y: {label: "Extruded end rotation"} min: -360.0 max: 360.0 step: 5.0 precision: 0 suffix: "°"}
                            }
                            ex_shape_sep := VSep{}
                        }
                        ex_bevels_group := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            FabTip{ text: "Top edge bevel or chamfer size (0: sharp; drag below 0 or drag the edge handle up to switch between bevel and chamfer)"
                                ex_top := mod.widgets.ValueInput{width: 148 height: 26 label: "Top bevel" a11y: {label: "Top bevel"} min: -100.0 max: 100.0 step: 0.2 precision: 1 suffix: " mm"}
                            }
                            FabTip{ text: "Bottom edge bevel or chamfer size (0: sharp; drag below 0 or drag the edge handle down to switch between bevel and chamfer)"
                                ex_bottom := mod.widgets.ValueInput{width: 168 height: 26 label: "Bottom bevel" a11y: {label: "Bottom bevel"} min: -100.0 max: 100.0 step: 0.2 precision: 1 suffix: " mm"}
                            }
                        }
                        ex_spline_group := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            VSep{}
                            FabTip{ text: "Convert the extruded top shape into an editable spline (switches this extrusion to a loft while preserving bevel and chamfer properties)"
                                ex_to_spline := mod.widgets.FabButton{ text: "To spline" height: 26 }
                            }
                        }
                    }
                    // The selected sheet or wall: its height, how thick it grows and to which side;
                    // Thicken makes a sheet a wall (a circle's: a pipe).
                    wall_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Wall"}
                        wall_kind := mod.widgets.FabLabelSmall{ text: "" margin: Inset{right: 4} draw_text +: { color: fab.color_text_dim } }
                        FabTip{ text: "How high the wall stands on its outline"
                            wl_height := mod.widgets.ValueInput{width: 112 height: 26 label: "Height" a11y: {label: "Wall height"} min: 0.2 max: 400.0 step: 0.5 precision: 1 suffix: " mm"}
                        }
                        FabTip{ text: "How thick the wall grows from its outline"
                            wl_thickness := mod.widgets.ValueInput{width: 120 height: 26 label: "Thickness" a11y: {label: "Wall thickness"} min: 0.2 max: 100.0 step: 0.2 precision: 1 suffix: " mm"}
                        }
                        View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5}
                            a11y: {role: "radio_group" label: "Wall side"}
                            FabTip{ text: "Grow inward from the outline (the outline is the outside)"
                                wl_in := mod.widgets.FabSegmentTab{ text: "Inward" a11y: {label: "Inward"} }
                            }
                            FabTip{ text: "Grow outward from the outline (the outline is the inside)"
                                wl_out := mod.widgets.FabSegmentTab{ text: "Outward" a11y: {label: "Outward"} }
                            }
                        }
                        FabTip{ text: "Thicken the sheet into a wall of this thickness"
                            wl_thicken := mod.widgets.FabButtonAccent{ text: "Thicken" height: 26 padding: Inset{left: 12 right: 12} margin: Inset{left: 4} }
                        }
                    }
                    // Overlapping selected 3D objects: merge into one exact B-rep solid with an
                    // interactive intersection seam.
                    merge_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 6
                        a11y: {label: "Merge overlapping objects"}
                        merge_count := mod.widgets.FabLabelSmall{ text: "" margin: Inset{right: 4} draw_text +: { color: fab.color_text_dim } }
                        FabTip{ text: "Merge the selected overlapping 3D objects into one solid with an editable intersection line"
                            merge_go := mod.widgets.FabButtonAccent{ text: "Merge" height: 26 padding: Inset{left: 12 right: 12} }
                        }
                    }
                    // The selected merged object's intersection seam bevel / chamfer control
                    // (matching the extrusion bevel bar's Round / Chamfer UX).
                    seam_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Intersection bevel"}
                        FabTip{ text: "Bevel size along the merged objects' intersection line (0: sharp intersection)"
                            seam_val := mod.widgets.ValueInput{width: 148 height: 26 label: "Intersection" a11y: {label: "Intersection bevel"} min: 0.0 max: 200.0 step: 0.2 precision: 1 suffix: " mm"}
                        }
                        View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5}
                            a11y: {role: "radio_group" label: "Intersection bevel style"}
                            FabTip{ text: "Round intersection line (fillet)"
                                seam_round := mod.widgets.FabSegmentTab{ text: "Round" a11y: {label: "Round intersection"} }
                            }
                            FabTip{ text: "Chamfered intersection line"
                                seam_chamfer := mod.widgets.FabSegmentTab{ text: "Chamfer" a11y: {label: "Chamfer intersection"} }
                            }
                        }
                        FabTip{ text: "Reset intersection bevel back to sharp (0.0 mm)"
                            seam_reset := mod.widgets.FabButton{ text: "Reset" height: 26 visible: false }
                        }
                    }
                    // Arrange: the room it keeps between parts, and the button that arranges them all.
                    arrange_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 4 top: 3 bottom: 3}
                        spacing: 6
                        a11y: {label: "Arrange"}
                        FabTip{ text: "The gap Arrange keeps between parts"
                            arrange_gap := mod.widgets.ValueInput{width: 110 height: 26 label: "Gap" a11y: {label: "Arrange gap"} min: 0.0 max: 0.0 step: 0.5 precision: 1 suffix: " mm"}
                        }
                        FabTip{ text: "Arrange every part on the plate with this gap"
                            arrange_go := mod.widgets.FabButtonAccent{ text: "Arrange" height: 26 padding: Inset{left: 12 right: 12} }
                        }
                        VSep{}
                        FabTip{ text: "Done arranging"
                            arrange_done := ViewButton{ a11y: {label: "Done arranging"} draw_icon +: { svg: crate_resource("self://resources/icons/close.svg") } }
                        }
                    }
                    // Measure Fit: turn the fitted part a quarter, or clear the fit.
                    fit_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: 3
                        spacing: 1
                        a11y: {label: "Measure Fit tools"}
                        FabTip{ text: #(keymap::tooltip(Key::FitTurn))
                            fit_turn := Tool{ independent: true a11y: {label: "Turn 90°"} draw_icon +: { svg: crate_resource("self://resources/icons/rotate.svg") } }
                        }
                        FabTip{ text: #(keymap::tooltip(Key::FitClear))
                            fit_clear := Tool{ independent: true a11y: {label: "Clear fit"} draw_icon +: { svg: crate_resource("self://resources/icons/close.svg") } }
                        }
                    }
                    // The Force tool's kinds: what a click on the studied part adds. Fab reads the
                    // click as a face or a hole's wall by itself; Alt takes the other reading.
                    force_bar := ToolRow{
                        visible: false
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 1
                        a11y: {role: "radio_group" label: "Force kinds"}
                        FabTip{ text: #(format!("{}. {} reads a hole's wall as a face", keymap::tooltip(Key::ForceFixed), keymap::shortcut(Key::ForceFlip)))
                            f_fixed := Tool{ a11y: {label: "Fixed"} draw_icon +: { svg: crate_resource("self://resources/icons/force_fixed.svg") } }
                        }
                        FabTip{ text: #(format!("{}. {} reads a hole's wall as a face", keymap::tooltip(Key::ForceLoad), keymap::shortcut(Key::ForceFlip)))
                            f_force := Tool{ a11y: {label: "Force"} draw_icon +: { svg: crate_resource("self://resources/icons/force_arrow.svg") } }
                        }
                        FabTip{ text: #(format!("{}. {} reads a hole's wall as a face", keymap::tooltip(Key::ForcePressure), keymap::shortcut(Key::ForceFlip)))
                            f_pressure := Tool{ a11y: {label: "Pressure"} draw_icon +: { svg: crate_resource("self://resources/icons/force_pressure.svg") } }
                        }
                        FabTip{ text: #(format!("{}. {} reads a hole's wall as a face", keymap::tooltip(Key::ForceTorque), keymap::shortcut(Key::ForceFlip)))
                            f_torque := Tool{ a11y: {label: "Torque"} draw_icon +: { svg: crate_resource("self://resources/icons/force_torque.svg") } }
                        }
                        VSep{}
                        FabTip{ text: "Size: of the next load (N, MPa or N mm), or of the load picked. Drag up or down, or scroll"
                            force_size := mod.widgets.FabBrushDial{ width: 38 force: true }
                        }
                        VSep{}
                        FabTip{ text: #(format!("{}: the load picked (click it, or in the feature tree)", keymap::tooltip(Key::ForceRemove)))
                            f_remove := Tool{ independent: true a11y: {label: "Remove load"} draw_icon +: { svg: crate_resource("self://resources/icons/trash.svg") } }
                        }
                    }
            }
            bottom := View{
                width: Fill
                height: Fill
                flow: Down
                Filler{}
                // (why the plate does not slice is the status bar's: `statusbar::slice_line`)
                // The part shows as it was at a step of its build (the Steps editor's marker).
                step_shown := Float{
                    visible: false
                    width: Fit
                    height: Fit
                    flow: Right
                    spacing: 10
                    align: Align{y: 0.5}
                    margin: Inset{left: 10 bottom: 6}
                    padding: Inset{left: 12 right: 8 top: 4 bottom: 4}
                    step_shown_text := mod.widgets.FabLabel{ text: "" a11y: {label: "The step the view shows"} }
                    step_back := mod.widgets.FabButton{ text: "Back to the end" a11y: {label: "Back to the end"} }
                    step_rollback := mod.widgets.FabButton{ text: "Roll back to here" }
                }
            }
        }

        // ---- Mechanics: tools (each tool's help is its tooltip) ----
        mechanics_ui := View{
            visible: false width: Fill height: Fill flow: Overlay
            left := View{
                // under the header strip (`MECH_TOOLS_GAP` below it)
                width: Fit height: Fill flow: Down padding: Inset{left: 10 top: 40}
                tools := Float{
                    flow: Down padding: 3 spacing: 1
                    a11y: {role: "radio_group" label: "Mechanics tools"}
                    FabTip{ place: TipPlace.Right wrap_width: 360 text: #(format!("{}: drag a part to hold and move it. {} moves it nearer or farther. {} to orbit (bare drag off a part).", keymap::tooltip(Key::MechGrab), keymap::shortcut(Key::MechDepth), keymap::shortcut(Key::MechOrbit)))
                        t_grab := Tool{ a11y: {label: "Grab"} draw_icon +: { svg: crate_resource("self://resources/icons/grab.svg") } }
                    }
                    FabTip{ place: TipPlace.Right wrap_width: 360 text: #(format!("{}: drag a part, let go to throw it. {} moves it nearer or farther. {} to orbit (bare drag off a part).", keymap::tooltip(Key::MechThrow), keymap::shortcut(Key::MechDepth), keymap::shortcut(Key::MechOrbit)))
                        t_throw := Tool{ a11y: {label: "Throw"} draw_icon +: { svg: crate_resource("self://resources/icons/throw.svg") } }
                    }
                    FabTip{ place: TipPlace.Right wrap_width: 360 text: #(format!("{}: click a part to pin it at that point; click a pinned part to unpin it. {} to orbit (bare drag off a part).", keymap::tooltip(Key::MechPin), keymap::shortcut(Key::MechOrbit)))
                        t_pin := Tool{ a11y: {label: "Pin"} draw_icon +: { svg: crate_resource("self://resources/icons/pin.svg") } }
                    }
                    FabTip{ place: TipPlace.Right wrap_width: 360 text: #(format!("{}: drag a part to hang it from the pointer and let it swing. {} moves it nearer or farther. {} to orbit (bare drag off a part).", keymap::tooltip(Key::MechDangle), keymap::shortcut(Key::MechDepth), keymap::shortcut(Key::MechOrbit)))
                        t_dangle := Tool{ a11y: {label: "Dangle"} draw_icon +: { svg: crate_resource("self://resources/icons/dangle.svg") } }
                    }
                    FabTip{ place: TipPlace.Right wrap_width: 360 text: #(format!("{}: click a part to push it away from you. {} to orbit (bare drag off a part).", keymap::tooltip(Key::MechPoke), keymap::shortcut(Key::MechOrbit)))
                        t_poke := Tool{ a11y: {label: "Poke"} draw_icon +: { svg: crate_resource("self://resources/icons/poke.svg") } }
                    }
                }
            }
            actions := mod.widgets.FabMechActions{}
        }

        // ---- slice view ----
        slice_ui := View{
            visible: false
            width: Fill
            height: Fill
            flow: Overlay
            // a resin printer's slice: the shown layer flat, beside the playback card (whose pad
            // walks the stack)
            resin_ui := View{
                visible: false
                width: Fill
                height: Fill
                flow: Down
                Filler{}
                resin_row := View{
                    width: Fill
                    height: Fit
                    flow: Right
                    align: Align{y: 1.0}
                    spacing: 10
                    padding: Inset{left: #(56.0 + PAD_CARD_W + 10.0) bottom: 12}
                    resin_panel := mod.widgets.FabResinPanel{}
                    FabTip{ text: "Follow the printer again: the view shows the layer it cured last"
                        resin_live := mod.widgets.FabButton{ visible: false text: "Back to live" }
                    }
                }
            }
            // The playback, in a floating card at the view's bottom left: the pad (a Kaoss pad's
            // square: up it the layers, across it the moves within the layer), the transport and
            // the time under it, then the layer and what prints there.
            bottom := View{
                width: Fill
                height: Fill
                flow: Down
                align: Align{x: 0.0}
                Filler{}
                bar_row := View{
                    width: Fill height: Fit flow: Right
                    // Clear of the tool strip that stays over Design's slice.
                    legend_gap := View{ width: 44 height: 1 }
                    bar := Float{
                        width: #(PAD_CARD_W)
                        flow: Down
                        margin: Inset{left: 12 bottom: 12}
                        padding: Inset{left: 8 right: 8 top: 8 bottom: 8}
                        spacing: 6
                        follow_row := View{
                            visible: false
                            width: Fill height: Fit flow: Down spacing: 6 padding: Inset{left: 2 top: 2}
                            FabTip{ text: "Follow the printer again: the view shows the layer it prints, the head where Fab's slice timing puts it"
                                back_live := mod.widgets.FabButton{ visible: false text: "Back to live" }
                            }
                            follow_text := mod.widgets.FabLabelSmall{ width: Fill text: "" }
                        }
                        job_box := View{
                            visible: false
                            width: Fill height: Fit padding: Inset{left: 2 right: 2 bottom: 4}
                            job_bar := mod.widgets.FabJobTimeline{}
                        }
                        row := View{
                            width: Fill height: Fit flow: Down spacing: 6
                            // the pad, the layer and its height dimmed in its top left and what
                            // prints there in its bottom left (clear of the floor's rail)
                            pad_box := View{
                                width: Fill height: Fit flow: Overlay
                                FabTip{ text: "Drag on the pad: up it the layers, across it the moves within the layer"
                                    time_scrub := mod.widgets.FabSlicePad{ height: #(PAD_H) }
                                }
                                info := View{
                                    width: Fill height: #(PAD_H) flow: Down spacing: 2
                                    padding: Inset{left: 11 right: 28 top: 9 bottom: 9}
                                    layer_label := mod.widgets.FabLabelSmall{ width: Fill text: "" draw_text +: { color: fab.color_text_dim } }
                                    Filler{}
                                    now := mod.widgets.FabLabelSmall{ width: Fill text: "" draw_text +: { color: fab.color_text_dim } }
                                }
                            }
                            // to the start of the layer, play, to its end, the speed; the time at
                            // the right end
                            transport := View{
                                width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 2
                                FabTip{ text: "Back to the start of the layer"
                                    to_start := mod.widgets.FabIconButton{ a11y: {label: "Start of layer"} width: 28 height: 28 padding: Inset{left: 7 right: 7 top: 7 bottom: 7} draw_icon +: { svg: crate_resource("self://resources/icons/skip_back.svg") } }
                                }
                                FabTip{ text: "Play the print"
                                    print_play := mod.widgets.FabIconButton{ a11y: {label: "Play"} width: 32 height: 32 padding: Inset{left: 8 right: 8 top: 8 bottom: 8} draw_icon +: { svg: crate_resource("self://resources/icons/play.svg") } }
                                }
                                FabTip{ text: "Pause"
                                    print_pause := mod.widgets.FabIconButton{ a11y: {label: "Pause"} visible: false width: 32 height: 32 padding: Inset{left: 8 right: 8 top: 8 bottom: 8} draw_icon +: { svg: crate_resource("self://resources/icons/pause.svg") } }
                                }
                                FabTip{ text: "To the end of the layer"
                                    to_end := mod.widgets.FabIconButton{ a11y: {label: "End of layer"} width: 28 height: 28 padding: Inset{left: 7 right: 7 top: 7 bottom: 7} draw_icon +: { svg: crate_resource("self://resources/icons/skip_fwd.svg") } }
                                }
                                FabTip{ text: "Playback speed"
                                    speed := mod.widgets.FabDropdownButton{ tag: @fab_stage_speed owner: @fab_stage_speed label +: { text: "60×" } }
                                }
                                Filler{}
                                time_label := mod.widgets.FabLabelSmall{ width: Fit text: "" margin: Inset{right: 2} }
                            }
                        }
                    }
                }
            }
            // (the slice's state is the status bar's: `statusbar::slice_line`)
        }

        // ---- Monitor: a job Fab has no slice of ----
        monitor_ui := View{
            visible: false
            width: Fill
            height: Fill
            flow: Down
            align: Align{x: 0.5 y: 0.5}
            unknown := Float{
                width: 420
                flow: Down
                spacing: 8
                padding: Inset{left: 20 right: 20 top: 16 bottom: 16}
                unknown_title := mod.widgets.FabTitleLabel{ text: "" }
                unknown_why := mod.widgets.FabLabelDim{ width: Fill text: "" }
                unknown_bar := mod.widgets.FabJobTimeline{}
            }
        }

        // The sent job, at the top of the view.
        monitor_job := View{
            visible: false
            width: Fill
            height: Fit
            flow: Down
            padding: Inset{left: 12 right: 112 top: 44}
            card := mod.widgets.FabJobCard{ width: 620 }
            jobs := mod.widgets.FabJobList{ width: 620 }
        }

        // ---- always ----
        render_row := View{
            width: Fill
            height: Fit
            flow: Down
            // The plate view's toolbar, as every editor's: the area's editor selector (the notch
            // layer draws it at the bar's left end), what makes and changes parts, Test prints'
            // group; at its right end what the view shows: the plate's mode, the render mode and
            // the view's options.
            // A held job keeps only the mode (it has no other look); Mechanics has its own bar.
            modes_row := mod.widgets.FabEditorBar{
                // (a solid bar over the view, as every editor's toolbar)
                // What makes and changes parts: Add (a new part) and Modify (the selected part's
                // features and shape edits). Handled for the app (`main`).
                create_card := View{
                    width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 1
                    FabTip{ text: "Import a model or create from an image"
                        add := mod.widgets.FabDropdownButton{ a11y: {label: "Add"}
                            tag: @fab_parts_add
                            owner: @fab_parts_add
                            height: 24
                            label +: { text: "Add" }
                        }
                    }
                    FabTip{ text: "Change the selected part: add a feature, cut away or join a primitive, cut it flat or along a plane, split it"
                        modify := mod.widgets.FabDropdownButton{ a11y: {label: "Modify"}
                            tag: @fab_modify
                            owner: @fab_modify
                            height: 24
                            label +: { text: "Modify" }
                        }
                    }
                    // the selected part down onto the bed
                    FabTip{ text: "Drop to plate: sit the selected part on the bed"
                        drop_part := ViewButton{ a11y: {label: "Drop to plate"} draw_icon +: { svg: crate_resource("self://resources/icons/drop.svg") } }
                    }
                }
                // Test prints: a cube on the picked part, and the tests' sidebar
                tests_rule := mod.widgets.FabVRule{ visible: false }
                tests_group := View{
                    visible: false
                    width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 1
                    add_test_tip := FabTip{ text: #(crate::ui::test_prints::ADD_TIP)
                        add_test := ViewButton{ a11y: {label: "Add test cube"} draw_icon +: { svg: crate_resource("self://resources/icons/add_box.svg") } }
                    }
                    FabTip{ text: "Tests: the test prints and their properties, in a sidebar at the view's right"
                        tests_toggle := ViewToggle{
                            width: Fit
                            padding: Inset{left: 6 right: 8 top: 4 bottom: 4}
                            text: "Tests"
                            label_walk: Walk{width: Fit height: Fit margin: Inset{left: 5}}
                            a11y: {label: "Tests"}
                            draw_icon +: { svg: crate_resource("self://resources/icons/cut_box.svg") }
                            draw_text +: {
                                color: fab.color_toggle_ink
                                color_hover: fab.color_toggle_label_hover
                                color_down: fab.color_toggle_label_down
                                color_focus: fab.color_toggle_ink
                                color_active: fab.color_toggle_ink_active
                                text_style: theme.font_regular{font_size: fab.font_size_ui}
                            }
                        }
                    }
                }
                // The view's options (what it shows, its framing, the filament colours) in their
                // flyout, at the bar's right end
                Filler{}
                // why the colours shown are not what will print (a missing spool's colour, ...):
                // a warning mark, the reason in its tooltip
                colour_notice_tip := FabTip{
                    colour_notice := View{
                        visible: false width: 24 height: 24 align: Align{x: 0.5 y: 0.5}
                        cursor: MouseCursor.Hand
                        FabIconSmall{ icon_walk: Walk{width: 14 height: 14} draw_icon +: { color: fab.color_warning svg: crate_resource("self://resources/icons/warning.svg") } }
                    }
                }
                // what the view shows: the plate's mode, its render mode (Normal, Sliced, Force) and
                // the view's options, together at the bar's right end
                mode_card := View{
                    width: Fit height: Fit flow: Right align: Align{y: 0.5}
                    FabTip{ text: "What the plate is for: Design edits it, Mechanics runs it in a physics sim, Monitor shows the printer's job. It stays as it is across workspaces."
                        plate_mode := mod.widgets.FabDropdownButton{
                            height: 24
                            a11y: {label: "Plate mode"}
                            tag: @fab_plate_mode
                            owner: @fab_plate_mode
                            label +: { text: "Design" }
                        }
                    }
                }
                // Print's own: the plate, its test prints or the printer's job (Monitor), and Mechanics
                // (the plate in a physics sim) on or off
                print_modes := View{
                    visible: false
                    width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 1
                    a11y: {role: "radio_group" label: "Print"}
                    FabTip{ text: "Plate: arrange the parts on the plate and slice them"
                        pm_plate := mod.widgets.FabSegmentTab{ text: "Plate" a11y: {label: "Plate"} }
                    }
                    FabTip{ text: "Test prints: small prints that try a setting before the whole plate"
                        pm_tests := mod.widgets.FabSegmentTab{ text: "Test prints" a11y: {label: "Test prints"} }
                    }
                    FabTip{ text: "Monitor: the printer's own camera and job"
                        pm_monitor := mod.widgets.FabSegmentTab{ text: "Monitor" a11y: {label: "Monitor"} }
                    }
                    FabTip{ text: "Mechanics: the plate in a physics sim, to put parts on it the way they stand"
                        pm_mechanics := ViewToggle{
                            width: Fit
                            padding: Inset{left: 6 right: 8 top: 4 bottom: 4}
                            margin: Inset{left: 6}
                            text: "Mechanics"
                            label_walk: Walk{width: Fit height: Fit margin: Inset{left: 5}}
                            a11y: {label: "Mechanics"}
                            draw_icon +: { svg: crate_resource("self://resources/icons/shake.svg") }
                            draw_text +: {
                                color: fab.color_toggle_ink
                                color_hover: fab.color_toggle_label_hover
                                color_down: fab.color_toggle_label_down
                                color_focus: fab.color_toggle_ink
                                color_active: fab.color_toggle_ink_active
                                text_style: theme.font_regular{font_size: fab.font_size_ui}
                            }
                        }
                    }
                }
                render_tip := FabTip{ text: #(format!("How the plate shows: Normal, Sliced (the print over the plate, reslicing live as you edit) or Force (the selected part's stress) ({})", keymap::shortcut(Key::SliceView)))
                    render_mode := mod.widgets.FabDropdownButton{
                        height: 24
                        a11y: {label: "Render mode"}
                        tag: @fab_render_mode
                        owner: @fab_render_mode
                        label +: { text: "Normal" }
                    }
                }
                FabTip{ text: "View options: the tool rails, the projection, framing, the filament colours and what the slice shows"
                    view_options := mod.widgets.FabDropdownButton{
                        a11y: {label: "View options"}
                        tag: @fab_view_options
                        owner: @fab_view_options
                        height: 24
                        label +: { text: "View options" }
                    }
                }
            }
            // View › See-Through's opacity and glow, while it is on
            see_row := Float{
                visible: false
                flow: Right
                align: Align{y: 0.5}
                spacing: 20
                margin: Inset{top: 4}
                padding: Inset{left: 10 right: 10 top: 3 bottom: 3}
                // Each label sits right before its own slider, the value at the slider's end
                View{
                    width: Fit
                    height: Fit
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 6
                    FabTip{ text: "How much the part hides what lies behind it: low shows the paint inside and every surface, high shows the outside"
                        mod.widgets.FabLabelSmall{ text: "Opacity" }
                    }
                    see_opacity := mod.widgets.Slider{ width: 150 height: 18 text: "" min: 0.0 max: 1.0 step: 0.01 default: 0.35 precision: 2 }
                }
                View{
                    width: Fit
                    height: Fit
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 6
                    FabTip{ text: "How brightly the paint glows outside the part: the pattern the shape cuts through, around it"
                        mod.widgets.FabLabelSmall{ text: "Glow" }
                    }
                    see_glow := mod.widgets.Slider{ width: 110 height: 18 text: "" min: 0.0 max: 1.0 step: 0.01 default: 0.35 precision: 2 }
                }
            }
        }
        nav := View{
            width: Fill
            height: Fit
            flow: Right
            // `NAV_TOP`, under Mechanics' header strip
            padding: Inset{top: 6 right: 8}
            Filler{}
            nav_col := View{
                width: 96
                height: Fit
                flow: Down
                align: Align{x: 0.5}
                spacing: 4
                gizmo := FabNavGizmo{ width: 96 }
            }
        }
        // The view pie (Q held over this view): `view_pie::FabViewPie`
        pie_layer := mod.widgets.FabViewPie{}
        // View options' flyout: a card under its button at the toolbar's right end, a grid of
        // tiles (icon and name, lit while on); what the slice shows and the board only when they
        // apply. A press outside it, Escape or the button again closes it.
        view_flyout := View{
            visible: false
            width: Fill height: Fill flow: Right
            align: Align{x: 1.0 y: 0.0}
            padding: Inset{top: #(crate::ui::area_notch::TOOLBAR_H + 4.0) right: 44}
            options_card := Float{
                width: 284 height: Fit flow: Down
                padding: 6 spacing: 6
                grid := View{
                    width: Fill height: Fit flow: Right{wrap: true} spacing: 2
                        FabTip{ text: "The tool rails at the view's left"
                            o_rails := OptionTile{ text: "Tool rails" a11y: {label: "Tool rails"} draw_icon +: { svg: crate_resource("self://resources/icons/select.svg") } }
                        }
                        FabTip{ text: #(keymap::tooltip(Key::Ortho))
                            o_ortho := OptionTile{ text: "Orthographic" a11y: {label: "Orthographic"} draw_icon +: { svg: crate_resource("self://resources/icons/ortho.svg") } }
                        }
                        FabTip{ text: #(keymap::tooltip(Key::FrameAll))
                            o_frame_all := OptionTile{ text: "Frame plate" a11y: {label: "Frame plate"} draw_icon +: { svg: crate_resource("self://resources/icons/fit.svg") } }
                        }
                        FabTip{ text: #(keymap::tooltip(Key::FrameSelected))
                            o_frame_sel := OptionTile{ text: "Frame selected" a11y: {label: "Frame selected"} draw_icon +: { svg: crate_resource("self://resources/icons/frame_sel.svg") } }
                        }
                        FabTip{ text: "Each part in the colour of the filament it prints with (off: the model's own colours)"
                            o_colours := OptionTile{ text: "Filament colours" a11y: {label: "Filament colours"} draw_icon +: { svg: crate_resource("self://resources/icons/palette.svg") } }
                        }
                        FabTip{ text: "Show the circuit board in place: it is never printed or sliced"
                            o_board := OptionTile{ text: "Circuit board" a11y: {label: "Circuit board"} draw_icon +: { svg: crate_resource("self://resources/icons/board.svg") } }
                        }
                }
                slice_title := mod.widgets.FabLabelSmall{ visible: false margin: Inset{left: 4 top: 2} text: "SLICE" }
                slice_grid := View{
                    visible: false
                    width: Fill height: Fit flow: Right{wrap: true} spacing: 2
                        FabTip{ text: #(keymap::tooltip(Key::ShowSupports))
                            o_supports := OptionTile{ text: "Supports" a11y: {label: "Supports"} draw_icon +: { svg: crate_resource("self://resources/icons/supports.svg") } }
                        }
                        FabTip{ text: "Show travel"
                            o_travel := OptionTile{ text: "Travel" a11y: {label: "Travel"} draw_icon +: { svg: crate_resource("self://resources/icons/travel.svg") } }
                        }
                        FabTip{ text: "Show the parts under the toolpaths"
                            o_parts := OptionTile{ text: "Parts" a11y: {label: "Parts"} draw_icon +: { svg: crate_resource("self://resources/icons/cube.svg") } }
                        }
                }
                notice := mod.widgets.FabLabelSmall{ visible: false width: Fill margin: Inset{left: 4 right: 4} text: "" draw_text +: { color: fab.color_warning } }
            }
        }
        // Beside the primary tool rail, still in the pane's top-left corner.
        pane_label := PaneLabel{ margin: Inset{left: #(PANE_LABEL_LEFT) top: 10} cursor: MouseCursor.Hand }
        // A job the person waits on (another plate on its way to the bed), over the view
        // (frontmost: its Cancel takes the press).
        progress_card := mod.widgets.FabProgressCard{}
    }

    mod.widgets.FabStageBase = #(FabStage::register_widget(vm))
    mod.widgets.FabStage = set_type_default() do mod.widgets.FabStageBase{
        width: Fill height: Fill flow: Right
        event_order: EventOrder.Up
        primary := Primary{}
    }
}

#[derive(Default)]
struct StageDrawKeys {
    /// Index hint for reading the current workspace's shape without searching the row each draw.
    workspace_index: usize,
    /// Plate and render mode resolution, which can search the workspace's editor tree.
    modes: Option<(ModeKey, Option<PlateMode>, RenderMode)>,
    /// The Monitor job and resin selectors, which can search the saved job list.
    print_chrome: Option<(PrintChromeKey, PrintChrome)>,
    /// Whether the chip shows (an Underside, Synced or traced view).
    pane_layout: Option<bool>,
    /// The five selections in the visible Mechanics tool rail.
    mechanics_tool: Option<MechTool>,
    /// Visibility of the model bottom, render and slice rows, resin, camera and progress overlays.
    chrome: Option<ChromeKey>,
    /// The three slice tips and toggles and this pane's orthographic toggle.
    /// The plate's mode label, Test prints' toolbar group and its sidebar (the mode, the
    /// sidebar open in the lead pane, a part picked, the print's revision for the totals).
    tests: Option<(Option<PlateMode>, bool, bool, bool, bool, u64, bool)>,
    /// Design's Part sidebar: offered in this view, a part picked, opened, over a slice.
    part_side: Option<(bool, bool, bool, bool)>,
    /// The colours' warning mark beside View options (why they differ from the print's).
    colours: Option<(fab_plate::ColourMode, (usize, bool), bool, usize, bool, bool, crate::print::ColorBy, bool)>,
    /// The three Design tool buttons and the paint, shape, sculpt and force strips and their controls.
    tools: Option<ToolBarsKey>,
    /// Visibility of the see-through row.
    see_row: Option<bool>,
    /// Frame selected's and Drop's enabled states (a part picked; and the plate editable).
    part_actions: Option<(bool, bool)>,
    /// The active-part lookup for the existing tool rail key.
    has_part: Option<((u64, u64, u64), bool)>,
    /// The layer and height lookups for the slice's layer label.
    layer: Option<(u64, f64, u32)>,
    /// Preview selection for the time, layer and timeline readouts.
    playback: Option<PlaybackKey>,
}

#[derive(Clone, Copy, PartialEq)]
struct ModeKey {
    workspace: crate::workspaces::WorkspaceId,
    shape: u64,
    plate_mode: PlateMode,
    force: bool,
    slice: bool,
    look: PartLook,
}

#[derive(Clone, Copy, PartialEq)]
struct PlaybackKey {
    revision: u64,
    held: bool,
    resin: bool,
    playing: bool,
    play_time: f64,
    layer_hi: u32,
    live: Option<f64>,
}

#[derive(Clone, Copy, PartialEq)]
struct PrintChromeKey {
    // Printer reports, job selection and the resin job all advance the print revision.
    revision: u64,
    monitor: bool,
    following: bool,
    slice_active: bool,
    // The resin stack can arrive or go away before a print revision.
    stack: Option<(u64, u32)>,
}

#[derive(Clone, Copy, PartialEq)]
struct PrintChrome {
    held: bool,
    resin: bool,
    resin_live: bool,
}

impl StageDrawKeys {
    fn modes(&mut self, state: &AppState) -> (Option<PlateMode>, RenderMode) {
        let ws = &state.ui.workspaces;
        let def = if let Some(def) = ws.list.get(self.workspace_index).filter(|d| d.id == ws.current) {
            def
        } else if let Some(temp) = ws.temp.as_ref().filter(|t| t.def.id == ws.current) {
            &temp.def
        } else {
            self.workspace_index = ws.position(ws.current).unwrap_or(0);
            &ws.list[self.workspace_index]
        };
        let key = ModeKey {
            workspace: def.id, shape: def.shape, plate_mode: state.ui.plate_mode,
            force: state.force.active, slice: state.print.play.active, look: state.view.look,
        };
        if let Some((old, plate, render)) = self.modes {
            if key == old {
                return (plate, render);
            }
        }
        let plate = state.ui.mode();
        let render = state.render_mode();
        self.modes = Some((key, plate, render));
        (plate, render)
    }

    fn print_chrome(&mut self, p: &crate::print::PrintState) -> PrintChrome {
        let key = PrintChromeKey {
            revision: p.revision, monitor: p.follow.monitor, following: p.follow.on,
            slice_active: p.play.active, stack: p.resin.as_ref().map(|r| (r.stack, r.count)),
        };
        if let Some((old, chrome)) = self.print_chrome {
            if key == old {
                return chrome;
            }
        }
        let chrome = PrintChrome {
            held: p.monitor_holds(),
            resin: p.resin_shown().is_some(),
            resin_live: !p.follow.on && p.resin_followed().is_some(),
        };
        self.print_chrome = Some((key, chrome));
        chrome
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ChromeKey {
    slice: bool,
    mechanics: bool,
    lead: bool,
    print: PrintChrome,
    camera_pip: bool,
}


#[derive(Clone, Copy, PartialEq)]
struct ToolBarsKey {
    design: bool,
    paint: Option<PaintBarKey>,
    /// Arrange's row (its gap as last shown).
    arrange: Option<u64>,
    /// Measure Fit's Turn and Clear.
    fit: bool,
    /// Edit shape: Lay flat's toggle and the pick kind filter.
    lay_flat: Option<(bool, crate::tools::picks::PickKind)>,
    sculpt: Option<StrokeOp>,
    force: Option<ForceKind>,
    /// The sketch's row: active object type, its corners/points, the plane's height (bits),
    /// whether Design modeling mode is active (controls negative Z bounds), and snap state.
    sketch: Option<(SketchToolKind, u32, u64, bool, bool)>,
    /// The selected splines'/shapes'/regions'/segments' row: count, kind tag, can_close, any_projected, project_pick, project_conformal.
    splines: Option<(usize, u8, bool, bool, bool, bool)>,
    /// The selected extrusion's or loft's row: geometry & bevel controls.
    bevel: Option<BevelBarKey>,
    /// The selected sheet's or wall's row: its height and thickness (bits), its side, a sheet.
    wall: Option<(u64, u64, bool, bool)>,
    /// Number of selected overlapping 3D objects eligible for Merge.
    merge: Option<usize>,
    /// Selected merged object's intersection bevel (value bits, chamfer, max bits).
    seam: Option<(u64, bool, u64)>,
}

#[derive(Clone, Copy, PartialEq)]
struct BevelBarKey {
    is_extrude: bool,
    end_selected: bool,
    can_to_spline: bool,
    height: u64,
    taper_pct: u64,
    twist: u64,
    top: u64,
    bottom: u64,
    top_chamfer: bool,
    bottom_chamfer: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct PaintBarKey {
    mode: PaintMode,
    erasing: bool,
    target: PaintTarget,
    scaled: bool,
}

#[derive(Default)]
struct SketchMenu {
    open: bool,
    /// Which submenu (`Sketch` vs `Primitive`) currently fills the expanded 2nd column.
    drawer: ToolbarDrawer,
    /// Normalized 0..1 progress along the current open/close transition.
    progress: f64,
    /// Transition start/target/current drawer widths (points) so mid-flight reversals stay smooth.
    from_w: f64,
    to_w: f64,
    current_w: f64,
    duration: f64,
    last: Option<f64>,
    frame: NextFrame,
    /// Last explicitly selected sketch object type (keeps Polygon distinct from Triangle at 3 sides).
    kind: Option<SketchToolKind>,
    /// SVG currently shown on the vertical toolbar's Sketch button.
    icon_svg: Option<&'static str>,
    /// Last added 3D primitive (remembered so the rail icon shows it).
    prim_kind: Option<PrimitiveKind>,
    /// SVG currently shown on the vertical toolbar's 3D Primitives button.
    prim_icon_svg: Option<&'static str>,
}

impl SketchMenu {
    fn active_kind(&self) -> SketchToolKind {
        let d = crate::tools::sketch::draft();
        SketchToolKind::from_draft(&d, self.kind)
    }

    fn active_prim(&self) -> PrimitiveKind {
        self.prim_kind.unwrap_or(PrimitiveKind::Box)
    }

    fn reset(&mut self, cx: &mut Cx, view: &View, clear_icon: bool) {
        self.open = false;
        self.drawer = ToolbarDrawer::Sketch;
        self.progress = 1.0;
        self.from_w = 0.0;
        self.to_w = 0.0;
        self.current_w = 0.0;
        self.duration = SKETCH_DRAWER_CLOSE_S;
        self.last = None;
        self.frame = NextFrame::default();
        if clear_icon {
            self.icon_svg = None;
            self.prim_icon_svg = None;
        }
        self.apply(cx, view);
    }

    fn open_drawer(&mut self, cx: &mut Cx, view: &View, which: ToolbarDrawer) {
        self.drawer = which;
        match which {
            ToolbarDrawer::Sketch => {
                let kind = self.active_kind();
                Self::sync_drawer_active(cx, view, kind);
            }
            ToolbarDrawer::Primitive => {
                let kind = self.active_prim();
                Self::sync_prim_drawer_active(cx, view, kind);
            }
        }
        if self.open {
            // Already open (switching between Sketch and 3D Primitives): swap column immediately.
            self.apply(cx, view);
            return;
        }
        self.set_open(cx, view, true);
    }

    fn set_open(&mut self, cx: &mut Cx, view: &View, open: bool) {
        if self.open == open {
            return;
        }
        self.open = open;
        self.last = None;
        let target_w = if open { SKETCH_DRAWER_W } else { 0.0 };
        let base_s = if open { SKETCH_DRAWER_OPEN_S } else { SKETCH_DRAWER_CLOSE_S };
        let span_frac = ((target_w - self.current_w).abs() / SKETCH_DRAWER_W).clamp(0.35, 1.0);
        self.from_w = self.current_w;
        self.to_w = target_w;
        self.duration = base_s * span_frac;
        self.progress = 0.0;
        if open {
            match self.drawer {
                ToolbarDrawer::Sketch => {
                    let kind = self.active_kind();
                    Self::sync_drawer_active(cx, view, kind);
                }
                ToolbarDrawer::Primitive => {
                    let kind = self.active_prim();
                    Self::sync_prim_drawer_active(cx, view, kind);
                }
            }
        }
        self.apply(cx, view);
        if (self.current_w - self.to_w).abs() > 1e-3 {
            self.frame = cx.new_next_frame();
        } else {
            self.current_w = self.to_w;
            self.progress = 1.0;
            self.frame = NextFrame::default();
        }
    }

    fn tick(&mut self, cx: &mut Cx, view: &View, time: f64) {
        let dt = self.last.map_or(1.0 / 60.0, |t| (time - t).clamp(0.0, 0.05));
        self.last = Some(time);
        let dur = self.duration.max(1e-3);
        self.progress = (self.progress + dt / dur).min(1.0);
        let eased = sketch_drawer_ease(self.progress);
        self.current_w = self.from_w + (self.to_w - self.from_w) * eased;
        if self.progress >= 1.0 - 1e-4 {
            self.progress = 1.0;
            self.current_w = self.to_w;
            self.last = None;
            self.frame = NextFrame::default();
        } else {
            self.frame = cx.new_next_frame();
        }
        self.apply(cx, view);
    }

    fn apply(&self, cx: &mut Cx, view: &View) {
        let w = self.current_w.clamp(0.0, SKETCH_DRAWER_W);
        let shown = self.open || w > 0.25;
        let left = view.view(cx, ids!(model_ui.left));
        let tools = left.view(cx, ids!(tools));
        let rail = tools.view(cx, ids!(rail));
        let drawer = tools.view(cx, ids!(sketch_drawer));
        let div = drawer.view(cx, ids!(sketch_div));
        let sketch_col = drawer.view(cx, ids!(sketch_col));
        let prim_col = drawer.view(cx, ids!(prim_col));
        let is_prim = self.drawer == ToolbarDrawer::Primitive;
        sketch_col.set_visible(cx, !is_prim);
        prim_col.set_visible(cx, is_prim);
        drawer.set_visible(cx, shown);
        tools.radio_button(cx, ids!(t_prim)).set_active(cx, self.open && is_prim, Animate::No);
        if let Some(mut inner) = drawer.borrow_mut() {
            inner.walk.width = Size::Fixed(w);
        }
        // Match the vertical ruler's height to the taller of the two columns (minus top/bottom inset).
        let rail_h = rail.area().rect(cx).size.y;
        let col_h = if is_prim {
            prim_col.area().rect(cx).size.y
        } else {
            sketch_col.area().rect(cx).size.y
        };
        let ruler_h = (rail_h.max(col_h) - 8.0).max(200.0);
        if let Some(mut d_inner) = div.borrow_mut() {
            d_inner.walk.height = Size::Fixed(ruler_h);
        }
        drawer.redraw(cx);
        tools.redraw(cx);
        left.redraw(cx);
    }

    fn sync_drawer_active(cx: &mut Cx, view: &View, kind: SketchToolKind) {
        let drawer = view.view(cx, ids!(model_ui.left.tools.sketch_drawer));
        for item in SketchToolKind::ALL {
            drawer.radio_button(cx, item.button_id()).set_active(cx, item == kind, Animate::No);
        }
    }

    fn sync_prim_drawer_active(cx: &mut Cx, view: &View, kind: PrimitiveKind) {
        let drawer = view.view(cx, ids!(model_ui.left.tools.sketch_drawer.prim_col));
        for item in PrimitiveKind::ALL {
            drawer.radio_button(cx, item.button_id()).set_active(cx, item == kind, Animate::No);
        }
    }

    fn sync_icon(&mut self, cx: &mut Cx, view: &View, active: bool) {
        let kind = self.active_kind();
        let svg = kind.svg();
        if self.icon_svg != Some(svg) {
            self.icon_svg = Some(svg);
            let tv = view.view(cx, ids!(model_ui.left.tools));
            let mut btn = tv.widget(cx, ids!(t_sketch));
            script_apply_eval!(cx, btn, { draw_icon +: { svg: mod.res.crate_resource(#(svg)) } });
            tv.radio_button(cx, ids!(t_sketch)).set_active(cx, active, Animate::No);
            tv.tip(cx, ids!(sketch_tip)).set_text(&format!(
                "Sketch ({}): click to pick a sketch object to draw",
                kind.label()
            ));
            tv.redraw(cx);
        }
    }

    fn sync_prim_icon(&mut self, cx: &mut Cx, view: &View) {
        let kind = self.active_prim();
        let svg = kind.svg();
        if self.prim_icon_svg != Some(svg) {
            self.prim_icon_svg = Some(svg);
            let tv = view.view(cx, ids!(model_ui.left.tools));
            let mut btn = tv.widget(cx, ids!(t_prim));
            script_apply_eval!(cx, btn, { draw_icon +: { svg: mod.res.crate_resource(#(svg)) } });
            let active = self.open && self.drawer == ToolbarDrawer::Primitive;
            tv.radio_button(cx, ids!(t_prim)).set_active(cx, active, Animate::No);
            tv.tip(cx, ids!(prim_tip)).set_text(&format!(
                "3D Primitives ({}): click to add a 3D primitive",
                kind.label()
            ));
            tv.redraw(cx);
        }
    }
}

#[derive(Script, Widget)]
pub struct FabStage {
    #[deref]
    view: View,
    /// The Part sidebar's left edge held: where the press was and the width then.
    #[rust]
    part_drag: Option<(f64, f64)>,
    /// The Part sidebar's width as last set on its card and the slider's room.
    #[rust]
    part_w_shown: Option<f64>,
    /// The no-trees area the context menu was opened on (`instance/solid`).
    #[rust]
    menu_area: Option<String>,
    /// The part under the context menu's click (its object).
    #[rust]
    menu_part: Option<String>,
    /// The feature under the menu's click (`instance/solid`).
    menu_feature: Option<String>,
    #[rust]
    draw_keys: StageDrawKeys,
    #[rust]
    synced: Option<(Tool, GizmoMode, bool, bool, bool, bool, bool, RenderMode, bool, bool, bool)>,
    #[rust]
    workspace_shown: Option<(Option<PlateMode>, bool)>,
    #[rust]
    print_revision: Option<(u64, u64, Option<PlateMode>, bool, Option<(u32, u32)>, bool)>,
    /// Arrange's row shows (the rail's Arrange pressed): the gap, and the button that arranges.
    #[rust]
    arranging: bool,
    /// How high the spline row's Extrude raises a spline (mm).
    #[rust(10.0)]
    extrude_h: f64,
    /// View options' flyout is open.
    #[rust]
    options_open: bool,
    /// Expandable sketch creation sub-column in the vertical toolbar.
    #[rust]
    sketch_menu: SketchMenu,
    /// The step line over the view as last set: the step and the part's step count.
    #[rust]
    step_line: Option<(usize, usize)>,
    #[rust]
    time_shown: Option<(u64, u64, bool)>,
    #[rust]
    layer_shown: Option<(u64, u32, u32, f32)>,
    #[rust]
    now_shown: Option<(u64, f64)>,
    #[rust]
    pane_label_shown: Option<(Option<LinkHow>, Option<u32>, PaneMode, TraceProgress)>,
    #[rust]
    pane_label_text: String,
    /// The chip's short caption and the number shown beside its icon.
    #[rust]
    pane_label_compact: [String; 2],
    /// Whole points last fitted for the current caption.
    #[rust]
    pane_label_room: Option<f64>,
    #[rust]
    pane_label_svg: Option<&'static str>,
    /// Its viewport's pane: Plate 0's until the stage binds its own.
    #[rust(PaneId::PLATE_ZERO)]
    pane: PaneId,
    /// The Plate instance it shows: whether the dock shows it decides its events.
    #[rust(crate::ui::areas::Instance::first(Editor::Viewport))]
    instance: crate::ui::areas::Instance,
    /// A later Plate view's own pane (Plate 0 shows pane 0 and leases none).
    #[rust]
    lease: Option<PaneLease>,
    /// The shell bound it ([`FabStage::ensure_bound`]): until then, and after its release, it
    /// hears no event and draws nothing.
    #[rust]
    bound: bool,
}

const OWN_VIEWPORT: &[LiveId] = ids!(viewport);

/// View options' Tool rails: this Plate view's rails on or off (the shell keeps them per view).
#[derive(Clone, Copy, Debug)]
pub struct ToolRailsAsked(pub crate::ui::areas::Instance);

/// A stage's pane and its viewport: one, its own (an Underside or Traced view is a Plate view
/// of its own).
fn bound_panes(own: PaneId) -> impl Iterator<Item = (PaneId, &'static [LiveId])> {
    std::iter::once((own, OWN_VIEWPORT))
}

impl FabStage {
    fn sync_workspace_visibility(&mut self, cx: &mut Cx, state: &mut AppState, plate_mode: Option<PlateMode>, slice: bool) {
        let workspace = (plate_mode, slice);
        if self.workspace_shown == Some(workspace) { return; }
        self.workspace_shown = Some(workspace);
        let mechanics = plate_mode == Some(PlateMode::Mechanics);
        let v = &self.view;
        // A tool hidden since launch has no draw list of its own to redraw.
        v.view(cx, ids!(model_ui.left.tools)).redraw(cx);
        v.view(cx, ids!(model_ui)).set_visible(cx, !mechanics && (!slice || plate_mode == Some(PlateMode::Design)));
        // Mechanics keeps tool_overlay for its joint check marks.
        let gizmo = v.widget(cx, ids!(design_overlay.part_gizmo));
        let handles = v.widget(cx, ids!(design_overlay.shape_handles));
        let cube = v.widget(cx, ids!(design_overlay.test_cube));
        let force = v.widget(cx, ids!(design_overlay.force_editor));
        if mechanics {
            // Release previews owned by these tools before hiding them discards their gestures.
            if let Some(w) = gizmo.borrow::<crate::tools::transform::FabPartGizmo>() { w.cancel_part_preview(state); }
            if let Some(w) = handles.borrow::<crate::tools::handles::FabShapeHandles>() { w.cancel_preview(state); }
            if let Some(w) = cube.borrow::<crate::tools::test_cube::FabTestCube>() { w.cancel_preview(state); }
            if let Some(w) = force.borrow::<crate::tools::force_edit::FabForceEditor>() { w.cancel_preview(state); }
        }
        for overlay in [gizmo, handles, cube, force] {
            overlay.set_visible(cx, !mechanics);
        }
        v.view(cx, ids!(mechanics_ui)).set_visible(cx, mechanics);
        // (Mechanics' toggle on its bar: on while it shows)
        v.radio_button(cx, ids!(mechanics_ui.actions.mech_off)).set_active(cx, mechanics, Animate::No);
    }


    /// Binds the stage to its Plate view once; the shell calls it after each layout load,
    /// before the body hears an event or draws. Plate 0 shows pane 0; a later Plate leases a
    /// pane of its own, at the camera the plate's view file kept for it, else at the lead's.
    /// O(1) once bound.
    pub fn ensure_bound(&mut self, cx: &mut Cx, state: &mut AppState, instance: crate::ui::areas::Instance) {
        if self.bound && self.instance == instance {
            return;
        }
        let mut restored = false;
        let pane = if instance.n == 0 {
            PaneId::PLATE_ZERO
        } else {
            let lease = state.lease_pane(PaneRole::Plate);
            let pane = lease.id();
            let lead = state.view.lead_plate();
            let saved = state.view.saved_plates.iter().find(|(n, ..)| *n == instance.n).map(|&(_, camera, preset)| (camera, preset));
            restored = saved.is_some();
            let (camera, preset) = saved.unwrap_or_else(|| (*state.view.camera(lead), state.view.pane(lead).preset));
            let view = state.view.pane_mut(pane);
            (view.camera, view.preset) = (camera, preset);
            self.lease = Some(lease);
            pane
        };
        self.bind(cx, state, pane, instance);
        // a camera the plate's view file kept is checked against the scene at its first frame
        if restored {
            if let Some(mut viewport) = self.view.widget(cx, OWN_VIEWPORT).borrow_mut::<crate::viewport::FabViewport>() {
                viewport.check_camera();
            }
        }
    }

    /// No workspace holds its Plate view any more: its viewport lets go of its passes and its
    /// target, its pane goes back to the pool, and it does nothing until it binds again (a later
    /// Plate view of the same number starts afresh). Plate 0 stays bound.
    pub fn release(&mut self, cx: &mut Cx, state: &mut AppState) {
        let Some(lease) = self.lease.take() else { return };
        let n = self.instance.n;
        state.view.saved_plates.retain(|(m, ..)| *m != n);
        if let Some(mut viewport) = self.view.widget(cx, OWN_VIEWPORT).borrow_mut::<crate::viewport::FabViewport>() {
            viewport.park(cx, state);
        }
        drop(lease);
        self.bound = false;
    }

    /// Its Plate view's instance and pane, once bound.
    pub fn bound_plate(&self) -> Option<(crate::ui::areas::Instance, PaneId)> {
        self.bound.then_some((self.instance, self.pane))
    }

    /// Show `instance` through `pane`: the viewport, the tool overlays, the mechanics grab and
    /// the navigation gizmo draw and act through it. The panes it leaves let go of the scene
    /// host: no pane holds it that no Plate draws.
    pub fn bind(&mut self, cx: &mut Cx, state: &mut AppState, pane: PaneId, instance: crate::ui::areas::Instance) {
        if pane != self.pane {
            for (left, _) in bound_panes(self.pane) {
                state.let_go_of_host(left);
            }
        }
        self.pane = pane;
        self.instance = instance;
        self.bound = true;
        self.draw_keys = StageDrawKeys::default();
        self.pane_label_shown = Default::default();
        self.pane_label_room = None;
        self.pane_label_svg = None;
        self.sketch_menu.reset(cx, &self.view, true);
        let v = &self.view;
        if let Some(mut w) = v.widget(cx, OWN_VIEWPORT).borrow_mut::<crate::viewport::FabViewport>() { w.bind_pane(pane, PaneRole::Plate); }
        if let Some(mut w) = v.widget(cx, ids!(design_overlay.tool_overlay)).borrow_mut::<crate::tools::overlay::FabToolOverlay>() { w.pane = pane; }
        if let Some(mut w) = v.widget(cx, ids!(design_overlay.part_gizmo)).borrow_mut::<crate::tools::transform::FabPartGizmo>() { w.pane = pane; }
        if let Some(mut w) = v.widget(cx, ids!(design_overlay.shape_handles)).borrow_mut::<crate::tools::handles::FabShapeHandles>() { w.pane = pane; }
        if let Some(mut w) = v.widget(cx, ids!(design_overlay.test_cube)).borrow_mut::<crate::tools::test_cube::FabTestCube>() { w.pane = pane; }
        if let Some(mut w) = v.widget(cx, ids!(design_overlay.force_editor)).borrow_mut::<crate::tools::force_edit::FabForceEditor>() { w.pane = pane; }
        if let Some(mut w) = v.widget(cx, ids!(mech_grab)).borrow_mut::<crate::tools::mech_grab::FabMechGrab>() { w.pane = pane; }
        if let Some(mut w) = v.widget(cx, ids!(nav_col.gizmo)).borrow_mut::<crate::nav::gizmo::FabNavGizmo>() { w.pane = pane; }
        if let Some(mut w) = v.widget(cx, ids!(pie_layer)).borrow_mut::<crate::ui::view_pie::FabViewPie>() { w.pane = Some(pane); }
        self.view.redraw(cx);
    }

    /// The Plate it shows and that Plate's pane.
    pub fn bound(&self) -> (crate::ui::areas::Instance, PaneId) {
        (self.instance, self.pane)
    }

    /// The dock holds this Plate but does not show it: nothing in it can be pressed and nothing
    /// it shows needs a redraw, so its rails, overlays, gizmos and grab hear nothing. Its
    /// viewports hear only what they need to come back whole
    /// ([`crate::viewport::FabViewport::handle_hidden`]); a lost focus still ends a stroke. Per
    /// event: a viewport lookup per bound pane and a match.
    fn handle_hidden(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if matches!(event, Event::WindowLostFocus(_) | Event::Pause | Event::Background) {
            crate::tools::paint::cancel();
            crate::tools::sculpt::cancel();
            if let Some(state) = scope.data.get_mut::<AppState>() {
                for (id, _) in bound_panes(self.pane) {
                    if let Some(pane) = state.view.panes.get_mut(id.0 as usize).and_then(Option::as_mut) { pane.pointer_held = false; }
                }
            }
        }
        for (id, path) in bound_panes(self.pane) {
            if id != self.pane && scope.data.get::<AppState>().is_some_and(|state| state.view.panes.get(id.0 as usize).is_none_or(Option::is_none)) {
                continue;
            }
            if let Some(mut viewport) = self.view.widget(cx, path).borrow_mut::<crate::viewport::FabViewport>() {
                viewport.handle_hidden(cx, event, scope);
            }
        }
    }

    /// View options' tiles as the view has them: on or off, offered or not (a slice's options in
    /// Sliced, the board's on a plate with one), and why the colours shown differ from the print's.
    /// A dozen lookups while the flyout is open.
    fn sync_options(cx: &mut Cx, view: &View, pane: PaneId, state: &AppState) {
        let p = &state.print;
        let card = view.view(cx, ids!(view_flyout.options_card));
        let set = |cx: &mut Cx, path: &[LiveId], on: bool, works: bool| {
            let tile = card.radio_button(cx, path);
            if tile.active(cx) != on { tile.set_active(cx, on, Animate::No); }
            if tile.disabled(cx) == works { tile.set_disabled(cx, !works); }
        };
        set(cx, ids!(o_rails), view.view(cx, ids!(model_ui.left)).visible(), true);
        set(cx, ids!(o_ortho), state.view.camera(pane).ortho, true);
        set(cx, ids!(o_frame_all), false, true);
        set(cx, ids!(o_frame_sel), false, active_part(state).is_some());
        set(cx, ids!(o_colours), state.view.colours == fab_plate::ColourMode::Material, true);
        // what the slice shows (the printed surface draws neither travel nor the parts under it;
        // a resin printer's layers are no toolpaths)
        let sliced = state.render_mode() == RenderMode::Slice;
        card.widget(cx, ids!(slice_title)).set_visible(cx, sliced);
        card.widget(cx, ids!(slice_grid)).set_visible(cx, sliced);
        if sliced {
            let resin = p.resin_shown().is_some();
            set(cx, ids!(o_supports), p.play.supports, !resin);
            set(cx, ids!(o_travel), p.play.travel, !resin && !p.finish);
            set(cx, ids!(o_parts), p.play.show_model, !resin && !p.finish);
        }
        let board = state.board_shown();
        card.widget(cx, ids!(o_board)).set_visible(cx, board.is_some());
        set(cx, ids!(o_board), board == Some(true), true);
        let notice = state.colour_notice();
        card.label(cx, ids!(notice)).set_visible(cx, notice.is_some());
        card.label(cx, ids!(notice)).set_text(cx, notice.as_deref().unwrap_or(""));
    }

    /// A tile pressed in View options' flyout (`instance`: this Plate view).
    fn view_option(cx: &mut Cx, instance: crate::ui::areas::Instance, state: &AppState, pick: LiveId) {
        let p = &state.print;
        match pick {
            id if id == live_id!(vo_rails) => cx.action(ToolRailsAsked(instance)),
            id if id == live_id!(vo_ortho) => cx.action(ShellAction::ToggleOrtho),
            id if id == live_id!(vo_frame_all) => cx.action(ShellAction::FrameAll),
            id if id == live_id!(vo_frame_sel) => cx.action(ShellAction::FrameSelected),
            id if id == live_id!(vo_colours) => {
                let on = state.view.colours == fab_plate::ColourMode::Material;
                cx.action(ShellAction::SetColourMode(if on { fab_plate::ColourMode::Model } else { fab_plate::ColourMode::Material }));
            }
            id if id == live_id!(vo_supports) => cx.action(PrintAction::ShowSupports(!p.play.supports)),
            id if id == live_id!(vo_travel) => cx.action(PrintAction::ShowTravel(!p.play.travel)),
            id if id == live_id!(vo_parts) => cx.action(PrintAction::ShowModel(!p.play.show_model)),
            id if id == live_id!(vo_board) => {
                if let Some(shown) = state.board_shown() {
                    cx.action(ShellAction::ShowBoard(!shown));
                }
            }
            _ => {}
        }
    }

    /// The two rail containers (and the chosen tool's row at the top) keep their visibility as
    /// the plate mode switches their parents; the toolbar's Tools toggle says which.
    pub fn set_tools_shown(&mut self, cx: &mut Cx, shown: bool) {
        if !shown {
            self.sketch_menu.set_open(cx, &self.view, false);
        }
        self.view.view(cx, ids!(model_ui.left)).set_visible(cx, shown);
        self.view.view(cx, ids!(model_ui.context)).set_visible(cx, shown);
        self.view.view(cx, ids!(mechanics_ui.left)).set_visible(cx, shown);
    }

    /// Its Plate left the screen: its panes let go of the scene host, so the Plate on screen
    /// takes it at its next draw with the studio and environment work all panes' pictures share.
    /// The panes keep their tiles and passes for the Plate's return.
    pub fn hidden(&self, state: &mut AppState) {
        for (pane, _) in bound_panes(self.pane) {
            state.let_go_of_host(pane);
        }
    }

    /// Its Plate is on screen again: what changed while it was hidden draws, as its hidden
    /// viewports skipped the redraws ([`crate::viewport::FabViewport::handle_hidden`]).
    pub fn shown_again(&mut self, cx: &mut Cx) {
        self.draw_keys = StageDrawKeys::default();
        self.view.redraw(cx);
        for (_, path) in bound_panes(self.pane) {
            self.view.widget(cx, path).redraw(cx);
        }
    }

    /// Called before the dock hides the stage on a workspace switch.
    pub fn park(&mut self, cx: &mut Cx, state: &mut AppState) {
        self.draw_keys = StageDrawKeys::default();
        self.workspace_shown = None;
        self.sketch_menu.reset(cx, &self.view, false);
        for (_, path) in bound_panes(self.pane) {
            if let Some(mut viewport) = self.view.widget(cx, path).borrow_mut::<crate::viewport::FabViewport>() {
                viewport.park(cx, state);
            }
        }
    }

    /// Returns whether the Plate view's chip needs a draw to fit new text.
    fn sync_panes(&mut self, cx: &mut Cx, state: &mut AppState) -> bool {
        // the chip on every Plate view says what the view is when it is no plain one: an
        // Underside view, a Synced or a traced view
        let own = state.view.pane(self.pane);
        let label = own.mode == PaneMode::Traced || own.link.source().is_some();
        if self.draw_keys.pane_layout != Some(label) {
            self.draw_keys.pane_layout = Some(label);
            self.pane_label_shown = None;
            self.pane_label_room = None;
            self.view.view(cx, ids!(pane_label)).set_visible(cx, label);
        }
        let mut refit = false;
        for (id, path) in bound_panes(self.pane) {
            let Some(pane) = state.view.panes.get(id.0 as usize).and_then(Option::as_ref) else { continue };
            // Raster mode releases any live tracer the viewport still owns.
            let viewport = self.view.widget(cx, path);
            if let Some(mut viewport) = viewport.borrow_mut::<crate::viewport::FabViewport>() {
                viewport.set_pane_mode(cx, pane.mode);
            }
            let how = pane.link.how();
            // the Plate view it follows, by its number
            let source = pane.link.source().and_then(|s| state.view.plate_number(s));
            let key = (how, source, pane.mode, pane.trace);
            if self.pane_label_shown != Some(key) {
                self.pane_label_shown = Some(key);
                use std::fmt::Write;
                let text = &mut self.pane_label_text;
                text.clear();
                if pane.mode == PaneMode::Traced {
                    let _ = write!(text, "Traced · {} / {}", pane.trace.samples, pane.trace.target);
                    if pane.trace.stale { text.push_str(" · stale"); }
                    if pane.trace.fields_not_traced { text.push_str(" · fields not traced"); }
                    if pane.trace.bodies_not_traced { text.push_str(" · bodies not traced"); }
                    if pane.trace.unavailable { text.push_str(" · unavailable"); }
                } else if let Some(how) = how {
                    text.push_str(match how {
                        LinkHow::Flipped | LinkHow::Through => "Underside of Plate",
                        LinkHow::Synced => "Synced with Plate",
                    });
                    if let Some(n) = source.filter(|n| *n > 0) {
                        let _ = write!(text, " {}", u64::from(n) + 1);
                    }
                    if how == LinkHow::Through { text.push_str(" · see through"); }
                }
                // the next draw fits it to the room it has
                self.pane_label_room = None;
                refit = label;
            }
        }
        refit
    }

    fn fit_pane_label(&mut self, cx: &mut Cx2d, walk: Walk) {
        if self.draw_keys.pane_layout != Some(true) { return; }
        // Leave ten points clear at the area's right edge.
        let room = (cx.peek_walk_turtle(walk).size.x - PANE_LABEL_LEFT - 2.0 * PANE_LABEL_PAD - 10.0).round();
        if self.pane_label_room == Some(room) { return; }
        let Some((how, source, mode, trace)) = self.pane_label_shown else { return };
        let [short, number] = &mut self.pane_label_compact;
        if self.pane_label_room.is_none() {
            use std::fmt::Write;
            short.clear();
            number.clear();
            if mode == PaneMode::Traced {
                let _ = write!(number, "{}", trace.samples);
                let _ = write!(short, "{number} / {}", trace.target);
            } else if let Some(how) = how {
                let _ = write!(number, "{}", u64::from(source.unwrap_or(0)) + 1);
                short.push_str(if how == LinkHow::Synced { "Sync " } else { "Under " });
                short.push_str(number);
                if how == LinkHow::Through { short.push_str(" · thru"); }
            }
        }

        let label = self.view.label(cx, ids!(pane_label.label));
        let Some(mut label) = label.borrow_mut() else { return };
        let full = &self.pane_label_text;
        let (caption, show_icon) = if family_api::measure(&label.draw_text, cx, full) <= room {
            (full.as_str(), false)
        } else if family_api::measure(&label.draw_text, cx, short) <= room {
            (short.as_str(), false)
        } else {
            (number.as_str(), true)
        };
        // a view too narrow for even the icon and its number shows no chip, not a sliver of one
        let fits = !show_icon || family_api::measure(&label.draw_text, cx, number) + PANE_LABEL_ICON <= room;
        label.set_text(cx, caption);
        drop(label);
        self.view.view(cx, ids!(pane_label)).set_visible(cx, fits);
        let mut icon = self.view.widget(cx, ids!(pane_label.icon));
        if show_icon {
            let svg = match (mode, how) {
                (PaneMode::Traced, _) => "self://resources/icons/spark.svg",
                (_, Some(LinkHow::Synced)) => "self://resources/icons/sync.svg",
                _ => "self://resources/icons/swap_sides.svg",
            };
            if self.pane_label_svg != Some(svg) {
                script_apply_eval!(cx, icon, { draw_icon +: { svg: mod.res.crate_resource(#(svg)) } });
                self.pane_label_svg = Some(svg);
            }
        }
        icon.set_visible(cx, show_icon);
        self.pane_label_room = Some(room);
    }

    fn sync_trace_interaction(&self, cx: &mut Cx, state: &mut AppState) {
        if !state.view.panes.iter().flatten().any(|pane| !pane.parked && pane.mode == PaneMode::Traced) { return; }
        for (id, path) in bound_panes(self.pane) {
            let Some(pane) = state.view.panes.get_mut(id.0 as usize).and_then(Option::as_mut) else { continue };
            let viewport = self.view.widget(cx, path);
            pane.interacting = pane.pointer_held || viewport.borrow::<crate::viewport::FabViewport>()
                .is_some_and(|viewport| viewport.trace_interacting());
        }
    }

    fn set_mode(cx: &mut Cx, state: &AppState, mode: GizmoMode) {
        if state.tool != Tool::Select {
            cx.action(ShellAction::SetTool(Tool::Select));
        }
        cx.action(StageAction::Gizmo(mode));
    }

    /// The Force tool: its strip opens, and the Force render mode comes on with it (leaving the
    /// tool keeps the mode; Normal or Sliced ends both).
    fn force_tool(cx: &mut Cx, state: &AppState) {
        Self::set_mode(cx, state, GizmoMode::Force);
        if !state.force.active {
            cx.action(ShellAction::SetRenderMode(RenderMode::Force));
        }
    }

    fn selected_objects(state: &AppState) -> Vec<String> {
        state.scene_state.selection.set.iter().filter_map(|e| state.plate.part_of(*e)).map(|i| state.plate.parts[i].object.clone()).collect()
    }

    fn context_menu(state: &AppState, branch: bool, area: Option<AreaKind>, over_part: bool, feature: Option<&str>) -> Vec<MenuItem> {
        let has = active_part(state).is_some();
        // A branch of the Sliced view's supports under the click (or picked): Delete takes it out.
        let tree = (branch || state.print.picked_branch().is_some())
            .then(|| MenuItem::new(live_id!(ctx_delete_branch), "Delete branch").key(&keymap::shortcut(Key::Delete)));
        // A marked area under the click: its statement goes, the trees replan or the plate reslices.
        let what = match area {
            Some(AreaKind::NoTrees) => Some("Delete no-trees area"),
            Some(AreaKind::Settings) => Some("Delete settings volume"),
            None => None,
        };
        let tree = tree.or_else(|| what.map(|w| MenuItem::new(live_id!(ctx_delete_area), w).key(&keymap::shortcut(Key::Delete))));
        // a volume over the part under the click (or picked; none, it is off); from a slice
        // another workspace shows, it goes back to Design's to make it
        let settings = MenuItem::new(live_id!(ctx_settings_here), crate::ui::code::SETTINGS_HERE).enabled_if(over_part || has);
        let test_cube = MenuItem::new(live_id!(ctx_test_cube), "Test cube").enabled_if(
            state.steps.shown.is_none() && (over_part || crate::ui::test_prints::target_part(state, None).is_some()));
        // the feature under the click: a volume that follows it
        let override_feature = feature.map(|f| MenuItem::new(live_id!(ctx_override_feature), &format!("Override settings: {}", f.split_once('/').map_or(f, |(_, n)| n))));
        if state.slice_blocks_edits() {
            // Keep Delete discoverable; the app explains that editing needs Design.
            let part = if tree.is_some() { "Delete part" } else { "Delete" };
            let copy = MenuItem::new(live_id!(part_copy), "Copy").key(&keymap::shortcut(Key::Copy)).enabled_if(has || !crate::tools::sketch::selected(state).is_empty());
            return tree.into_iter().chain([settings, test_cube, copy, MenuItem::new(live_id!(part_delete), part).key(&keymap::shortcut(Key::Delete)).enabled_if(has)]).collect();
        }
        let mut items: Vec<MenuItem> = tree.into_iter().collect();
        let can_merge = crate::tools::merge::overlapping_selection(state).len() >= 2;
        if can_merge {
            items.push(MenuItem::new(live_id!(ctx_merge), "Merge overlapping objects"));
        }
        if convertible_extrusion(state).is_some() {
            items.push(MenuItem::new(live_id!(ctx_extrude_to_spline), "Convert extruded end to spline"));
        }
        let open_sel = crate::tools::sketch::selected(state);
        if open_sel.iter().any(|s| !s.closed && s.points.len() >= 3) {
            let label = if open_sel.iter().filter(|s| !s.closed && s.points.len() >= 3).all(|s| !s.smooth) {
                "Close polyline"
            } else {
                "Close spline"
            };
            items.push(MenuItem::new(live_id!(ctx_close_spline), label));
        }
        if !open_sel.is_empty() {
            items.push(MenuItem::new(live_id!(ctx_project_spline), "Project onto 3D object…"));
            if open_sel.iter().any(|s| s.project.is_some()) {
                items.push(MenuItem::new(live_id!(ctx_unproject_spline), "Unproject from 3D object"));
            }
        }
        items.push(MenuItem::new(live_id!(ctx_drop), "Drop to plate").enabled_if(has));
        items.extend(override_feature);
        items.push(settings);
        items.push(test_cube);
        items.extend(crate::ui::parts::part_menu(state, &Self::selected_objects(state), has));
        items.extend([
            MenuItem::sep(),
            MenuItem::new(live_id!(ctx_frame_sel), "Frame selection").key(&keymap::shortcut(Key::FrameSelected)).enabled_if(has),
            MenuItem::new(live_id!(ctx_frame_all), "Frame plate").key(&keymap::shortcut(Key::FrameAll)),
            MenuItem::sep(),
            MenuItem::new(live_id!(ctx_arrange), "Arrange plate"),
            MenuItem::new(live_id!(ctx_add_box), "Add box"),
            MenuItem::new(live_id!(ctx_add_cyl), "Add cylinder"),
        ]);
        items
    }
}

/// What the box tool and Add box say while no part is picked: a box goes on a part, the one
/// picked, so they wait for one.
pub const SELECT_A_PART: &str = "Select a part first";

/// The box tool's tip while a part is picked.
pub const SETTINGS_HERE_TIP: &str = "Print settings here: drag across the picked part (in the Sliced view, on the shown layer) for a box with its own infill and wall loops (m.settings in its script). Alt draws a sphere";

/// The shapes a print settings volume offers beside following a feature: its action's name, and
/// the menu's words.
const VOLUME_SHAPES: [(&str, &str); 4] = [("box", "Box"), ("sphere", "Sphere"), ("cylinder", "Cylinder"), ("capsule", "Capsule")];

// Low bits select a shape or Follows. The other bits identify the target named at open.
const VOLUME_FOLLOWS: usize = VOLUME_SHAPES.len();
const VOLUME_ROW_MASK: u64 = ((VOLUME_FOLLOWS + 1).next_power_of_two() - 1) as u64;

/// The feature a new print settings volume goes on: the Features tree's row, or the view's second
/// click on the model (`instance/solid`). A marked area is none, nor is the part's own body.
pub fn picked_feature(state: &AppState) -> Option<String> {
    let row = state.source.selected.as_ref().map(|id| format!("{}/{id}", state.source.instance));
    row.or_else(|| state.params.focus.clone()).filter(|f| {
        !state.params.areas.iter().any(|a| a.object == *f) && !state.plate.parts.iter().any(|p| p.object == *f)
    })
}

struct VolumeMenuTarget {
    object: Option<String>,
    feature: Option<String>,
    base: u64,
}

impl VolumeMenuTarget {
    fn current(state: &AppState) -> Self {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let object = active_part(state).map(|i| state.plate.parts[i].object.clone());
        let feature = picked_feature(state);
        let mut hash = DefaultHasher::new();
        (&state.plates.on_bed, state.plates.on_demo, &object, &feature).hash(&mut hash);
        Self { object, feature, base: hash.finish() & !VOLUME_ROW_MASK }
    }

    fn row(&self, shape: usize) -> LiveId {
        LiveId(self.base | shape as u64)
    }
}

/// "+ Settings volume": following the picked feature first, or shapes round it; with no feature, a
/// box first over the picked part, as it always was.
pub fn volume_menu(state: &AppState) -> Vec<MenuItem> {
    let shapes = VOLUME_SHAPES.iter().enumerate();
    let target = VolumeMenuTarget::current(state);
    match &target.feature {
        Some(feature) => {
            let name = feature.split_once('/').map_or(feature.as_str(), |(_, n)| n);
            let mut items = vec![MenuItem::new(target.row(VOLUME_FOLLOWS), &format!("Follows {name}")), MenuItem::sep()];
            items.extend(shapes.map(|(i, (_, label))| MenuItem::new(target.row(i), &format!("{label} round {name}"))));
            items
        }
        None => shapes.map(|(i, (_, label))| MenuItem::new(target.row(i), label)).collect(),
    }
}

fn resolve_volume_pick(state: &AppState, pick: LiveId) -> Option<(VolumeMenuTarget, &'static str)> {
    let target = VolumeMenuTarget::current(state);
    if pick.0 & !VOLUME_ROW_MASK != target.base || (target.object.is_none() && target.feature.is_none()) {
        return None;
    }
    if let Some(feature) = &target.feature {
        // The selected name can outlast the tree row or the viewport feature box that supplied it.
        let exists = match &state.source.selected {
            Some(id) => state.source.feature(id).is_some(),
            None => state.params.parts.iter().any(|part| part.object_box(feature).is_some()),
        };
        if !exists { return None; }
    }
    let shape = match (pick.0 & VOLUME_ROW_MASK) as usize {
        VOLUME_FOLLOWS if target.feature.is_some() => "follows",
        i => VOLUME_SHAPES.get(i)?.0,
    };
    Some((target, shape))
}

/// A shape picked from [`volume_menu`]: the volume, its panel to the front.
pub fn volume_picked(cx: &mut Cx, state: &AppState, pick: LiveId) {
    let Some((target, shape)) = resolve_volume_pick(state, pick) else {
        return cx.action(ShellAction::Notice { view: NoticeView::Plate, text: format!("Print settings: {SELECT_A_PART}, the volume goes on it") });
    };
    add_volume(cx, state, target.object, target.feature, shape);
}

fn add_volume(cx: &mut Cx, state: &AppState, object: Option<String>, feature: Option<String>, shape: &'static str) {
    if !state.ui.in_mode(PlateMode::Design) {
        cx.action(ShellAction::SetWorkspace(Workspace::Design));
    }
    cx.action(PartAction::SettingsVolume { object, feature, shape });
    cx.action(ShowPanel(Editor::Overrides));
}

/// "Print settings here" from a menu or Add box: on the part under the click (`under`) or else
/// the picked one, a volume over its bounds ([`PartAction::SettingsVolume`]); with none, nothing
/// (the entries are off then) but the status saying why. The Overrides editor, which holds the
/// volumes, comes forward: the new one is picked there. The view stays as it is (Normal or
/// Sliced): the person switches.
pub fn settings_here(cx: &mut Cx, state: &AppState, under: Option<String>) {
    match under.or_else(|| active_part(state).map(|i| state.plate.parts[i].object.clone())) {
        Some(object) => add_volume(cx, state, Some(object), None, "box"),
        None => cx.action(ShellAction::Notice { view: NoticeView::Plate, text: format!("Print settings here: {SELECT_A_PART}, the box goes on it") }),
    }
}

/// The tool that draws a print settings volume on the picked part, from anywhere in Design: the
/// tool armed, the Overrides editor forward; the view stays (the Force mode's study, which takes no
/// volume, goes back to the Normal view). With no part picked, the status says to pick one.
pub fn arm_settings_here(cx: &mut Cx, state: &AppState) {
    if active_part(state).is_none() {
        cx.action(ShellAction::Notice { view: NoticeView::Plate, text: format!("Print settings here: {SELECT_A_PART}, the box goes on it") });
        return;
    }
    if !state.ui.in_mode(PlateMode::Design) {
        cx.action(ShellAction::SetWorkspace(Workspace::Design));
    }
    if state.render_mode() == RenderMode::Force {
        cx.action(ShellAction::SetRenderMode(state.normal_mode()));
    }
    cx.action(ShellAction::SetTool(Tool::SettingsHere));
    cx.action(ShowPanel(Editor::Overrides));
}

/// The stage's own UI state changes (kept in `AppState::ui`).
#[derive(Clone, Copy, Debug)]
pub enum StageAction {
    Gizmo(GizmoMode),
    LayFlat(bool),
    Zones(bool),
    CameraPip(bool),
    /// The Test prints mode's sidebar of tests, open or closed.
    TestsSidebar(bool),
    /// How the 3D views take the mouse (the caption's Settings), kept per machine.
    Nav(NavScheme),
    Modelling(Modelling),
    /// The wheel zooms the other way (Settings), kept per machine.
    InvertWheel(bool),
    /// Design's Part sidebar in the Plate view, shown or put away.
    PartSidebar(bool),
    /// Q pressed: the view pie opens round the pointer in the Plate view under it.
    ViewPie,
    /// The brush radius (mm).
    PaintRadius(f64),
    /// Erase on or off (Alt flips it while held).
    PaintErase(bool),
    /// Paint in the print colour at this index of `PlateInfo::colors`.
    PaintColor(usize),
    /// Paint a support channel, or the colour again.
    PaintTarget(PaintTarget),
    PaintMode(PaintMode),
    /// The smooth fill's largest angle between neighbouring normals (degrees).
    PaintAngle(f64),
    /// What a Pattern fill writes.
    PaintPattern(PaintPattern),
    SculptOp(StrokeOp),
    SculptRadius(f64),
    SculptStrength(f64),
    /// What a click of the Force tool adds.
    ForceKind(ForceKind),
    /// The size a new load of this kind takes.
    ForceSize(ForceKind, f64),
}

/// The Edit shape row's pick kinds.
const PICK_KINDS: [(&[LiveId], crate::tools::picks::PickKind); 5] = [
    (ids!(k_any), crate::tools::picks::PickKind::Any),
    (ids!(k_face), crate::tools::picks::PickKind::Face),
    (ids!(k_edge), crate::tools::picks::PickKind::Edge),
    (ids!(k_feature), crate::tools::picks::PickKind::Feature),
    (ids!(k_body), crate::tools::picks::PickKind::Body),
];

/// The Force strip's kinds.
const FORCE_KINDS: [(&[LiveId], ForceKind); 4] = [
    (ids!(f_fixed), ForceKind::Fixed),
    (ids!(f_force), ForceKind::Force),
    (ids!(f_pressure), ForceKind::Pressure),
    (ids!(f_torque), ForceKind::Torque),
];

/// Remove the load the feature tree picked (the Force strip's bin, Delete in the Force tool).
pub fn remove_focused_load(cx: &mut Cx, state: &AppState) {
    match state.force.focus {
        Some(i) => cx.action(ForceAction::Remove(i)),
        None => cx.action(ShellAction::Notice { view: NoticeView::Plate, text: "Pick a load first (click it with the Force tool, or in the feature tree), then remove it.".into() }),
    }
}

/// Apply a [`StageAction`]; the app calls this from its dispatch.
pub fn apply(state: &mut AppState, action: &StageAction) {
    match action {
        StageAction::Gizmo(m) => {
            state.ui.gizmo = *m;
            if *m != GizmoMode::Shape {
                state.ui.lay_flat = false;
            }
            crate::tools::paint::cancel();
            crate::tools::sculpt::cancel();
        }
        StageAction::LayFlat(on) => state.ui.lay_flat = *on,
        StageAction::Zones(on) => state.ui.show_zones = *on,
        StageAction::CameraPip(on) => state.ui.camera_pip = *on,
        StageAction::TestsSidebar(on) => state.ui.tests_sidebar = *on,
        StageAction::Modelling(mode) => {
            state.ui.modelling = *mode;
            crate::view_prefs::save_modelling(*mode);
        }
        StageAction::Nav(scheme) => {
            state.ui.nav = *scheme;
            crate::view_prefs::save_nav(*scheme);
        }
        StageAction::InvertWheel(on) => {
            state.ui.invert_wheel = *on;
            crate::view_prefs::save_invert_wheel(*on);
        }
        StageAction::PartSidebar(on) => {
            state.ui.part_sidebar = *on;
            if *on { state.ui.tests_sidebar = false; }
        }
        // (the view under the pointer opens its pie: `view_pie::FabViewPie`)
        StageAction::ViewPie => {}
        StageAction::PaintRadius(r) => state.ui.paint_radius = r.clamp(crate::tools::paint::MIN_RADIUS, crate::tools::paint::MAX_RADIUS),
        StageAction::PaintColor(i) => {
            // Picking a material paints with it.
            if let Some(c) = state.plate.colors.get(*i) {
                let shown = state.print.colors.row(&c.name).map(|r| r.shown).unwrap_or([c.fallback[0], c.fallback[1], c.fallback[2], 1.0]);
                state.ui.paint_color = [shown[0], shown[1], shown[2]];
                state.ui.paint_name = Some(c.name.clone());
            }
            state.ui.paint_erase = false;
            state.ui.paint_target = PaintTarget::Color;
        }
        StageAction::PaintTarget(t) => {
            state.ui.paint_target = *t;
            state.ui.paint_erase = false;
            crate::tools::paint::cancel();
        }
        StageAction::PaintErase(on) => state.ui.paint_erase = *on,
        StageAction::PaintAngle(a) => state.ui.paint_angle = a.clamp(1.0, 180.0),
        StageAction::PaintPattern(p) => state.ui.paint_pattern = p.held(),
        StageAction::PaintMode(m) => {
            state.ui.paint_mode = *m;
            crate::tools::paint::cancel();
        }
        StageAction::SculptOp(op) => {
            state.ui.sculpt_op = *op;
            crate::tools::sculpt::cancel();
        }
        StageAction::SculptRadius(r) => state.ui.sculpt_radius = r.clamp(crate::tools::paint::MIN_RADIUS, crate::tools::paint::MAX_RADIUS),
        StageAction::SculptStrength(s) => state.ui.sculpt_strength = s.clamp(0.1, 1.0),
        StageAction::ForceKind(k) => state.ui.force_kind = *k,
        StageAction::ForceSize(k, v) => {
            if let Some((lo, hi)) = k.sizes() {
                state.ui.force_size[*k as usize] = v.clamp(lo, hi);
            }
        }
    }
}

impl ScriptHook for FabStage {
    fn on_after_apply(&mut self, _vm: &mut ScriptVm, apply: &Apply, _scope: &mut Scope, _value: ScriptValue) {
        if !apply.is_eval() {
            self.draw_keys = StageDrawKeys::default();
            self.synced = None;
            self.workspace_shown = None;
            self.print_revision = None;
            self.step_line = None;
            self.time_shown = None;
            self.layer_shown = None;
            self.now_shown = None;
            self.pane_label_shown = None;
            self.pane_label_room = None;
            self.pane_label_svg = None;
        }
    }
}

impl Widget for FabStage {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Group;
        makepad_platform::a11y::set_string(&mut node.name, "Plate view");
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if !self.bound {
            return;
        }
        if scope.data.get::<AppState>().is_some_and(|state| !state.ui.plate_shown(self.instance)) {
            self.handle_hidden(cx, event, scope);
            return;
        }
        // the view pie: open on Q over this view, aim with the pointer, release Q to take it
        if let Some(state) = scope.data.get_mut::<AppState>() {
            if let Some(mut pie) = self.view.widget(cx, ids!(pie_layer)).borrow_mut::<crate::ui::view_pie::FabViewPie>() {
                if pie.take_event(cx, event, state) {
                    return;
                }
            }
        }
        // Sketch sub-column animation (smoothly expands/collapses the vertical toolbar's 2nd column).
        if let Event::NextFrame(ne) = event {
            if ne.set.contains(&self.sketch_menu.frame) {
                self.sketch_menu.tick(cx, &self.view, ne.time);
            }
        }
        // Sketch sub-column closes on a click outside the vertical toolbar card or on Escape.
        if self.sketch_menu.open {
            let close = match event {
                Event::MouseDown(e) => {
                    let card = self.view.view(cx, ids!(model_ui.left.tools)).area().rect(cx);
                    !card.contains(e.abs)
                }
                Event::KeyDown(k) => k.key_code == KeyCode::Escape,
                _ => false,
            };
            if close {
                self.sketch_menu.set_open(cx, &self.view, false);
            }
        }
        // View options' flyout closes on a press outside it (its button toggles it) and on Escape
        if self.options_open {
            let close = match event {
                Event::MouseDown(e) => {
                    let card = self.view.view(cx, ids!(view_flyout.options_card)).area().rect(cx);
                    let button = self.view.widget(cx, ids!(render_row.view_options)).area().rect(cx);
                    let mech_button = self.view.widget(cx, ids!(mechanics_ui.actions.view_options)).area().rect(cx);
                    !card.contains(e.abs) && !button.contains(e.abs) && !mech_button.contains(e.abs)
                }
                Event::KeyDown(k) => k.key_code == KeyCode::Escape,
                _ => false,
            };
            if close {
                self.options_open = false;
                self.view.redraw(cx);
            }
        }
        // the Part sidebar's left edge: a drag sets its width (kept when it lets go)
        let grip = self.view.view(cx, ids!(model_ui.part_side.part_col.part_room.part_card.part_grip));
        let lit = |cx: &mut Cx, on: f32| {
            if let Some(mut g) = grip.borrow_mut() { g.draw_bg.set_dyn_instance(cx, id!(hover), &[on]); }
            grip.redraw(cx);
        };
        if grip.visible() {
            match event.hits(cx, grip.area()) {
                Hit::FingerHoverIn(_) => {
                    cx.set_cursor(MouseCursor::EwResize);
                    lit(cx, 1.0);
                }
                Hit::FingerHoverOut(_) if self.part_drag.is_none() => lit(cx, 0.0),
                Hit::FingerDown(fe) if fe.device.is_primary_hit() => {
                    if let Some(state) = scope.data.get::<AppState>() {
                        self.part_drag = Some((fe.abs.x, part_sidebar_width(state.ui.part_side_w, self.view.area().rect(cx).size.x).round()));
                    }
                }
                Hit::FingerMove(fe) => {
                    if let (Some((x0, w0)), Some(state)) = (self.part_drag, scope.data.get_mut::<AppState>()) {
                        state.ui.part_side_w = part_sidebar_width(w0 + x0 - fe.abs.x, self.view.area().rect(cx).size.x);
                        self.view.redraw(cx);
                    }
                }
                Hit::FingerUp(_) => {
                    self.part_drag = None;
                    lit(cx, 0.0);
                    if let Some(state) = scope.data.get::<AppState>() {
                        crate::view_prefs::save_part_side_w(state.ui.part_side_w);
                    }
                    self.view.redraw(cx);
                }
                _ => {}
            }
        }
        if let Some(state) = scope.data.get_mut::<AppState>() {
            match event {
                Event::MouseDown(event) => {
                    // A press anywhere in this view (its toolbar too) makes it the Plate that
                    // Frame all, Ortho and the presets act on.
                    if self.view.area().rect(cx).contains(event.abs) && state.view.plate_number(self.pane).is_some() {
                        state.view.pressed_plate = self.pane;
                    }
                    for (id, path) in bound_panes(self.pane) {
                        let Some(pane) = state.view.panes.get_mut(id.0 as usize).and_then(Option::as_mut) else { continue };
                        let viewport = self.view.widget(cx, path);
                        pane.pointer_held |= viewport.area().rect(cx).contains(event.abs);
                    }
                }
                Event::MouseUp(_) | Event::WindowLostFocus(_) | Event::Pause | Event::Background => {
                    for (id, _) in bound_panes(self.pane) {
                        if let Some(pane) = state.view.panes.get_mut(id.0 as usize).and_then(Option::as_mut) { pane.pointer_held = false; }
                    }
                }
                Event::TouchUpdate(event) => {
                    for (id, path) in bound_panes(self.pane) {
                        let Some(pane) = state.view.panes.get_mut(id.0 as usize).and_then(Option::as_mut) else { continue };
                        let viewport = self.view.widget(cx, path);
                        let rect = viewport.area().rect(cx);
                        let held = event.touches.iter().any(|touch| !matches!(touch.state, TouchState::Stop | TouchState::Cancel));
                        pane.pointer_held = held && (pane.pointer_held || event.touches.iter()
                            .any(|touch| touch.state == TouchState::Start && rect.contains(touch.abs)));
                    }
                }
                _ => {}
            }
            if self.sync_panes(cx, state) {
                self.view.widget(cx, ids!(pane_label.label)).redraw(cx);
            }
        }
        // The viewport's generic FingerScroll path respects handled_x/y.
        // A held part owns the wheel: dispatch it once, without also zooming.
        if let Event::Scroll(scroll) = event {
            let grab = self.view.widget(cx, ids!(mech_grab));
            let holding = grab.borrow::<crate::tools::mech_grab::FabMechGrab>().is_some_and(|g| g.is_holding());
            if holding && self.view.widget(cx, ids!(viewport)).area().rect(cx).contains(scroll.abs) {
                grab.handle_event(cx, event, scope);
                return;
            }
        }
        if matches!(event, Event::WindowLostFocus(_) | Event::Pause | Event::Background) {
            crate::tools::paint::cancel();
            crate::tools::sculpt::cancel();
            self.view.redraw(cx);
        }
        self.view.handle_event(cx, event, scope);
        if let Some(state) = scope.data.get_mut::<AppState>() {
            self.sync_trace_interaction(cx, state);
        }
        if matches!(event, Event::MouseDown(_) | Event::MouseMove(_) | Event::MouseUp(_) | Event::TouchUpdate(_)) {
            let viewport = self.view.widget(cx, ids!(viewport));
            let input = viewport.borrow_mut::<crate::viewport::FabViewport>().and_then(|mut v| v.take_pointer_input());
            if let (Some(input), Some(state)) = (input, scope.data.get_mut::<AppState>()) {
                if !state.ui.in_mode(PlateMode::Mechanics) {
                    if let Some(mut overlay) = self.view.widget(cx, ids!(design_overlay.tool_overlay)).borrow_mut::<crate::tools::overlay::FabToolOverlay>() {
                        overlay.handle_viewport_input(cx, &input, state);
                    }
                    if let Some(mut gizmo) = self.view.widget(cx, ids!(design_overlay.part_gizmo)).borrow_mut::<crate::tools::transform::FabPartGizmo>() {
                        gizmo.handle_viewport_input(cx, &input, state);
                    }
                    if let Some(mut handles) = self.view.widget(cx, ids!(design_overlay.shape_handles)).borrow_mut::<crate::tools::handles::FabShapeHandles>() {
                        handles.handle_viewport_input(cx, &input, state);
                    }
                    if let Some(mut cube) = self.view.widget(cx, ids!(design_overlay.test_cube)).borrow_mut::<crate::tools::test_cube::FabTestCube>() {
                        cube.handle_viewport_input(cx, &input, state);
                    }
                }
            }
        }
        let Event::Actions(actions) = event else { return };
        let Some(state) = scope.data.get::<AppState>() else { return };
        let v = &self.view;
        // a press on an Underside view's own chip turns See through on or off
        if v.view(cx, ids!(pane_label)).finger_up(actions).is_some_and(|e|
            e.is_over && !e.cancelled && !e.is_sweep && e.device.mouse_button().is_none_or(|b| b.is_primary())
        ) {
            let link = state.view.pane(self.pane).link;
            let next = match link.how() {
                Some(LinkHow::Flipped) => Some(LinkHow::Through),
                Some(LinkHow::Through) => Some(LinkHow::Flipped),
                _ => None,
            };
            if let (Some(how), Some(to)) = (next, link.source()) {
                cx.action(ShellAction::SetPaneLink { pane: self.pane, link: PaneLink::Linked { how, to } });
            }
        }
        for action in actions.filter_widget_actions(v.widget(cx, ids!(viewport)).widget_uid()) {
            let Some(click) = action.action.downcast_ref::<crate::viewport::ViewportContextMenu>() else { continue };
            if state.ui.in_mode(PlateMode::Mechanics) {
                if let Some(menu) = v.widget(cx, ids!(mechanics_ui.actions)).borrow::<crate::ui::mech_actions::FabMechActions>() {
                    menu.open_context(cx, state, self.pane, click.at);
                }
            } else {
                self.menu_area = click.area.clone();
                self.menu_part = click.part.clone();
                self.menu_feature = click.feature.clone();
                let area = click.area.as_ref().and_then(|o| state.params.areas.iter().find(|a| a.object == *o)).map(|a| a.kind);
                open_menu(cx, CONTEXT_MENU, Self::context_menu(state, click.branch.is_some(), area, click.part.is_some(), click.feature.as_deref()), Rect { pos: click.at, size: dvec2(0.0, 0.0) }, MenuPlace::At);
            }
        }
        if state.ui.in_mode(PlateMode::Mechanics) {
            if actions.iter().any(|a| matches!(a.downcast_ref::<MechAction>(), Some(MechAction::Tool(_)))) {
                self.draw_keys.mechanics_tool = None;
            }
            let tools = v.view(cx, ids!(mechanics_ui.left.tools));
            crate::ui::mechanics::handle_tools(cx, &tools, actions);
        }
        // View options: its button opens and closes the flyout; a tile acts as its option
        if dropdown_clicked(actions, live_id!(fab_view_options)).is_some() {
            self.options_open = !self.options_open;
            cx.redraw_area(v.area());
        }
        let card = v.view(cx, ids!(view_flyout.options_card));
        for (path, pick) in [
            (ids!(o_rails), live_id!(vo_rails)), (ids!(o_ortho), live_id!(vo_ortho)), (ids!(o_frame_all), live_id!(vo_frame_all)),
            (ids!(o_frame_sel), live_id!(vo_frame_sel)), (ids!(o_colours), live_id!(vo_colours)), (ids!(o_supports), live_id!(vo_supports)),
            (ids!(o_travel), live_id!(vo_travel)), (ids!(o_parts), live_id!(vo_parts)), (ids!(o_board), live_id!(vo_board)),
        ] {
            let tile = card.radio_button(cx, path);
            if tile.clicked(actions) {
                // (a framing tile is an action: it does not stay lit)
                if matches!(pick, p if p == live_id!(vo_frame_all) || p == live_id!(vo_frame_sel)) {
                    tile.set_active(cx, false, Animate::No);
                }
                Self::view_option(cx, self.instance, state, pick);
            }
        }
        if v.button(cx, ids!(render_row.drop_part)).clicked(actions) {
            if let Some(i) = active_part(state).filter(|_| !state.slice_blocks_edits()) {
                cx.action(PartAction::Drop { object: state.plate.parts[i].object.clone() });
            }
        }
        let tools = ids!(model_ui.left.tools);
        let tv = v.view(cx, tools);
        let toggle_mode = |mode: GizmoMode| {
            if state.tool == Tool::Select && state.ui.gizmo == mode { GizmoMode::Off } else { mode }
        };
        if tv.radio_button(cx, ids!(t_shape)).clicked(actions) {
            self.sketch_menu.set_open(cx, v, false);
            Self::set_mode(cx, state, toggle_mode(GizmoMode::Shape));
        }
        if tv.radio_button(cx, ids!(t_paint)).clicked(actions) {
            self.sketch_menu.set_open(cx, v, false);
            Self::set_mode(cx, state, toggle_mode(GizmoMode::Paint));
            cx.redraw_area(v.area());
        }
        if tv.radio_button(cx, ids!(t_sculpt)).clicked(actions) {
            self.sketch_menu.set_open(cx, v, false);
            Self::set_mode(cx, state, toggle_mode(GizmoMode::Sculpt));
            cx.redraw_area(v.area());
        }
        // Arrange: the rail's button opens its row (and closes it); the row's Arrange arranges
        // (one tool row at a time: opening it puts away the tool whose row shows; choosing
        // another such tool closes it, `draw_walk`)
        if tv.radio_button(cx, ids!(arrange_all)).clicked(actions) {
            self.sketch_menu.set_open(cx, v, false);
            self.arranging = !self.arranging;
            let row_tool = matches!(state.ui.gizmo, GizmoMode::Paint | GizmoMode::Shape | GizmoMode::Sculpt | GizmoMode::Force)
                || matches!(state.tool, Tool::MeasureFit | Tool::Sketch);
            if self.arranging && row_tool {
                Self::set_mode(cx, state, GizmoMode::Off);
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        let arrange = v.widget(cx, ids!(model_ui.context.arrange_bar));
        if arrange.button(cx, ids!(arrange_go)).clicked(actions) && !state.slice_blocks_edits() {
            cx.action(PartAction::Arrange);
        }
        if arrange.button(cx, ids!(arrange_done)).clicked(actions) {
            self.arranging = false;
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        // its gap: a finite length, none below zero, and only a change
        if let Some(gap) = arrange.value_input(cx, ids!(arrange_gap)).ended(actions) {
            let now = state.plate.arrange_gap.unwrap_or(8.0);
            if gap.is_finite() && gap >= 0.0 && (gap - now).abs() > 1e-9 && !state.slice_blocks_edits() {
                cx.action(PartAction::SetArrangeGap(gap));
            }
        }
        if tv.radio_button(cx, ids!(t_force)).clicked(actions) {
            self.sketch_menu.set_open(cx, v, false);
            if state.force_tool() {
                Self::set_mode(cx, state, GizmoMode::Off);
            } else {
                Self::force_tool(cx, state);
            }
            cx.redraw_area(v.area());
        }
        // The paint strip beside the rail.
        let pb = v.widget(cx, ids!(model_ui.context.paint_bar));
        if pb.radio_button(cx, ids!(p_brush)).clicked(actions) {
            self.draw_keys.tools = None;
            cx.action(StageAction::PaintErase(false));
            cx.action(StageAction::PaintMode(PaintMode::Brush));
        }
        if pb.radio_button(cx, ids!(p_erase)).clicked(actions) {
            self.draw_keys.tools = None;
            cx.action(StageAction::PaintErase(!state.ui.paint_erase));
        }
        for (id, mode) in [(ids!(p_feature), PaintMode::Feature), (ids!(p_part), PaintMode::Part), (ids!(p_smooth), PaintMode::Flood), (ids!(p_pattern), PaintMode::Pattern)] {
            if pb.radio_button(cx, id).clicked(actions) {
                self.draw_keys.tools = None;
                cx.action(StageAction::PaintMode(mode));
            }
        }
        // A support channel toggles: a second click paints the colour again.
        for (id, target) in [(ids!(p_block), PaintTarget::SupportBlock), (ids!(p_enforce), PaintTarget::SupportEnforce)] {
            if pb.radio_button(cx, id).clicked(actions) {
                self.draw_keys.tools = None;
                cx.action(StageAction::PaintTarget(if state.ui.paint_target == target { PaintTarget::Color } else { target }));
            }
        }
        let sb = v.widget(cx, ids!(model_ui.context.shape_bar));
        for (id, op) in [
            (ids!(s_cut_box), Some(ShapeOp::Subtract(ShapePrim::Box))),
            (ids!(s_cut_cyl), Some(ShapeOp::Subtract(ShapePrim::Cylinder))),
            (ids!(s_cut_sphere), Some(ShapeOp::Subtract(ShapePrim::Sphere))),
            (ids!(s_add_box), Some(ShapeOp::Add(ShapePrim::Box))),
            (ids!(s_add_cyl), Some(ShapeOp::Add(ShapePrim::Cylinder))),
            (ids!(s_add_sphere), Some(ShapeOp::Add(ShapePrim::Sphere))),
            (ids!(s_cut_bottom), Some(ShapeOp::CutBottom)),
            (ids!(s_cut_plane), Some(ShapeOp::CutPlane)),
            (ids!(s_split), Some(ShapeOp::Split)),
            (ids!(s_place), None),
        ] {
            if sb.radio_button(cx, id).clicked(actions) {
                self.draw_keys.tools = None;
                if let Some(object) = active_part(state).map(|i| state.plate.parts[i].object.clone()) {
                    cx.action(match op {
                        Some(op) => PartAction::Shape { object, op },
                        None => PartAction::Drop { object },
                    });
                } else {
                    cx.action(ShellAction::Notice { view: NoticeView::Plate, text: "Select a part first.".into() });
                }
                cx.redraw_area(v.area());
            }
        }
        for (id, kind) in PICK_KINDS {
            if sb.radio_button(cx, id).clicked(actions) {
                self.draw_keys.tools = None;
                cx.action(crate::tools::picks::PickAction::Filter(kind));
            }
        }
        if sb.radio_button(cx, ids!(s_lay_flat)).clicked(actions) {
            self.draw_keys.tools = None;
            cx.action(StageAction::LayFlat(!state.ui.lay_flat));
        }
        let fit = v.widget(cx, ids!(model_ui.context.fit_bar));
        for (id, action) in [(ids!(fit_turn), ShellAction::TurnFit), (ids!(fit_clear), ShellAction::ClearFit)] {
            let button = fit.radio_button(cx, id);
            if button.clicked(actions) {
                button.set_active(cx, false, Animate::No);
                cx.action(action);
            }
        }
        let sb = v.widget(cx, ids!(model_ui.context.sculpt_bar));
        for &(id, op) in SCULPT_BRUSHES {
            if sb.radio_button(cx, id).clicked(actions) {
                self.draw_keys.tools = None;
                cx.action(StageAction::SculptOp(op));
            }
        }
        let fb = v.widget(cx, ids!(model_ui.context.force_bar));
        for (id, kind) in FORCE_KINDS {
            if fb.radio_button(cx, id).clicked(actions) {
                self.draw_keys.tools = None;
                cx.action(StageAction::ForceKind(kind));
            }
        }
        if fb.radio_button(cx, ids!(f_remove)).clicked(actions) {
            self.draw_keys.tools = None;
            remove_focused_load(cx, state);
            cx.redraw_area(v.area());
        }
        if tv.radio_button(cx, ids!(t_clip)).clicked(actions) {
            self.sketch_menu.set_open(cx, v, false);
            cx.action(ShellAction::SetTool(if state.tool == Tool::Section { Tool::Select } else { Tool::Section }));
        }
        if tv.radio_button(cx, ids!(t_measure)).clicked(actions) {
            self.sketch_menu.set_open(cx, v, false);
            let m = Tool::Measure(MeasureKind::Distance);
            cx.action(ShellAction::SetTool(if matches!(state.tool, Tool::Measure(_) | Tool::MeasureFit) { Tool::Select } else { m }));
        }
        if tv.radio_button(cx, ids!(t_no_trees)).clicked(actions) {
            self.sketch_menu.set_open(cx, v, false);
            cx.action(ShellAction::SetTool(if state.tool == Tool::NoTrees { Tool::Select } else { Tool::NoTrees }));
        }
        if tv.radio_button(cx, ids!(t_prim)).clicked(actions) {
            if self.sketch_menu.open && self.sketch_menu.drawer == ToolbarDrawer::Primitive {
                self.sketch_menu.set_open(cx, v, false);
            } else {
                self.sketch_menu.open_drawer(cx, v, ToolbarDrawer::Primitive);
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        if tv.radio_button(cx, ids!(t_sketch)).clicked(actions) {
            if state.tool != Tool::Sketch {
                cx.action(ShellAction::SetTool(Tool::Sketch));
                self.sketch_menu.open_drawer(cx, v, ToolbarDrawer::Sketch);
                tv.radio_button(cx, ids!(t_sketch)).set_active(cx, true, Animate::No);
            } else if !self.sketch_menu.open || self.sketch_menu.drawer != ToolbarDrawer::Sketch {
                self.sketch_menu.open_drawer(cx, v, ToolbarDrawer::Sketch);
                tv.radio_button(cx, ids!(t_sketch)).set_active(cx, true, Animate::No);
            } else {
                self.sketch_menu.set_open(cx, v, false);
                cx.action(ShellAction::SetTool(Tool::Select));
                tv.radio_button(cx, ids!(t_sketch)).set_active(cx, false, Animate::No);
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        // Sketch and 3D primitive creation sub-columns inside the expanded vertical toolbar:
        // picking an item applies/adds it, updates the rail button icon, and smoothly collapses.
        let drawer = tv.view(cx, ids!(sketch_drawer));
        for kind in SketchToolKind::ALL {
            if drawer.radio_button(cx, kind.button_id()).clicked(actions) {
                let prev = self.sketch_menu.kind;
                crate::tools::sketch::edit(cx, |d| kind.apply_to_draft(d, prev));
                self.sketch_menu.kind = Some(kind);
                if state.tool != Tool::Sketch {
                    cx.action(ShellAction::SetTool(Tool::Sketch));
                }
                SketchMenu::sync_drawer_active(cx, v, kind);
                self.sketch_menu.sync_icon(cx, v, true);
                self.sketch_menu.set_open(cx, v, false);
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        let prim_col = drawer.view(cx, ids!(prim_col));
        for kind in PrimitiveKind::ALL {
            if prim_col.radio_button(cx, kind.button_id()).clicked(actions) {
                if !state.slice_blocks_edits() {
                    cx.action(PartAction::Add { shape: kind.shape_id().into() });
                }
                if state.tool == Tool::Sketch {
                    cx.action(ShellAction::SetTool(Tool::Select));
                }
                self.sketch_menu.prim_kind = Some(kind);
                SketchMenu::sync_prim_drawer_active(cx, v, kind);
                self.sketch_menu.sync_prim_icon(cx, v);
                self.sketch_menu.set_open(cx, v, false);
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        // Contextual horizontal toolbar for the currently active sketch object type.
        let sk = v.widget(cx, ids!(model_ui.context.sketch_bar));
        if sk.radio_button(cx, ids!(sk_snap)).clicked(actions) {
            crate::tools::sketch::edit(cx, |d| d.snap = !d.snap);
            self.draw_keys.tools = None;
        }
        // the corners of the shapes to draw, and of the selected polygons and stars
        if let Some(n) = sk.value_input(cx, ids!(sk_sides)).ended(actions).filter(|n| n.is_finite()) {
            let n = n.round().clamp(3.0, 32.0) as u32;
            crate::tools::sketch::edit(cx, |d| d.sides = n);
            let mut by: Vec<(String, Vec<SketchSpline>)> = Vec::new();
            for s in crate::tools::sketch::selected(state) {
                let Some(shape) = s.shape.filter(|sh| matches!(sh.kind, ShapeKind::Polygon | ShapeKind::Star)) else { continue };
                let after = crate::tools::sketch::shaped(s, SketchShape { sides: n, ..shape });
                match by.iter_mut().find(|(i, _)| *i == s.instance) {
                    Some((_, list)) => list.push(after),
                    None => by.push((s.instance.clone(), vec![after])),
                }
            }
            for (instance, splines) in by {
                cx.action(PartAction::SketchSet { instance, splines });
            }
            self.draw_keys.tools = None;
        }
        if let Some(z) = sk.value_input(cx, ids!(sk_height)).ended(actions).filter(|z| z.is_finite()) {
            let z = if state.modeling() { z } else { z.max(0.0) };
            crate::tools::sketch::edit(cx, |d| d.z = z);
        }
        let undo_btn = sk.radio_button(cx, ids!(sk_undo));
        if undo_btn.clicked(actions) {
            undo_btn.set_active(cx, false, Animate::No);
            crate::tools::sketch::edit(cx, |d| { d.points.pop(); });
        }
        // a new sketch: the next spline or shape starts one, on the bed (a spline closed is the
        // plate's: Undo takes it back)
        let clear_btn = sk.radio_button(cx, ids!(sk_clear));
        if clear_btn.clicked(actions) {
            clear_btn.set_active(cx, false, Animate::No);
            crate::tools::sketch::edit(cx, |d| *d = crate::tools::sketch::SketchDraft {
                smooth: d.smooth,
                shape: d.shape,
                sides: d.sides,
                snap: d.snap,
                ..Default::default()
            });
            self.draw_keys.tools = None;
            cx.action(ShellAction::ClearSelection);
        }
        // the selected splines' row: the solids made of them (of one sketch: the first's)
        let sp = v.widget(cx, ids!(model_ui.context.spline_bar));
        if let Some(h) = sp.value_input(cx, ids!(sp_height)).ended(actions).filter(|h| h.is_finite() && *h > 0.0) {
            self.extrude_h = h;
        }
        let sel = crate::tools::sketch::selected(state);
        let instance = sel.first().map(|s| s.instance.clone());
        let of: Vec<&SketchSpline> = sel.iter().copied().filter(|s| Some(&s.instance) == instance.as_ref()).collect();
        let names = || of.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        let make = |cx: &mut Cx, make: SketchMake| if let Some(instance) = instance.clone() { cx.action(PartAction::SketchMake { instance, make }) };
        let say = |cx: &mut Cx, why: &str| cx.action(ShellAction::Notice { view: NoticeView::Plate, text: why.into() });
        if sp.button(cx, ids!(sp_close)).clicked(actions) {
            crate::tools::sketch::close_selected(cx, state);
        }
        if sp.button(cx, ids!(sp_loft)).clicked(actions) {
            make(cx, SketchMake::Loft { of: names(), top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false });
        }
        // Extrude raises any selected closed shape, spline, overlapping fill region(s), or
        // closed line-segment composition into a solid with height/bevel/taper/twist gizmos;
        // Wall raises a hollow wall along the closed outline.
        let composed_sel = crate::tools::sketch::composed_selection(state, &crate::tools::sketch::draft());
        if sp.button(cx, ids!(sp_extrude)).clicked(actions) {
            match &composed_sel {
                crate::tools::sketch::ComposedSelection::Regions { regions, .. }
                | crate::tools::sketch::ComposedSelection::SegmentsClosed { regions, .. } if !regions.is_empty() => {
                    let inst = regions[0].instance.clone();
                    let makes: Vec<SketchMake> = regions
                        .iter()
                        .map(|r| SketchMake::ExtrudeRegion {
                            z: r.z,
                            outer: r.outer.clone(),
                            holes: r.holes.clone(),
                            height: self.extrude_h,
                            top: 0.0,
                            bottom: 0.0,
                            top_chamfer: false,
                            bottom_chamfer: false,
                            taper: 1.0,
                            twist: 0.0,
                        })
                        .collect();
                    if makes.len() == 1 {
                        cx.action(PartAction::SketchMake { instance: inst, make: makes.into_iter().next().unwrap() });
                    } else {
                        cx.action(PartAction::SketchMakeMany { instance: inst, makes });
                    }
                    crate::tools::sketch::clear_selection(cx);
                }
                crate::tools::sketch::ComposedSelection::SegmentsOpen { .. } => {
                    say(cx, "Extrude: select closing line segments to form a closed shape first");
                }
                _ => {
                    let conformal = crate::tools::sketch::draft().project_conformal;
                    let mut makes = Vec::new();
                    let mut projected_any = false;
                    for s in &of {
                        if !s.closed {
                            say(cx, "Extrude: close the spline first (click its first point) to extrude it into a solid");
                        } else if let Some(proj) = &s.project {
                            cx.action(PartAction::SketchProjectExtrude {
                                instance: s.instance.clone(),
                                spline: s.name.clone(),
                                target: proj.target.clone(),
                                dir: proj.dir,
                                height: self.extrude_h,
                                conformal,
                            });
                            projected_any = true;
                        } else {
                            makes.push(SketchMake::Extrude { of: s.name.clone(), height: self.extrude_h, top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false, taper: 1.0, twist: 0.0 });
                        }
                    }
                    if let Some(inst) = instance.clone() {
                        if makes.len() == 1 {
                            cx.action(PartAction::SketchMake { instance: inst, make: makes.into_iter().next().unwrap() });
                            crate::tools::sketch::clear_selection(cx);
                        } else if !makes.is_empty() {
                            cx.action(PartAction::SketchMakeMany { instance: inst, makes });
                            crate::tools::sketch::clear_selection(cx);
                        } else if projected_any {
                            crate::tools::sketch::clear_selection(cx);
                        }
                    }
                }
            }
        }
        if sp.button(cx, ids!(sp_wall)).clicked(actions) {
            for s in &of {
                if s.closed {
                    make(cx, SketchMake::Wall { of: s.name.clone(), rim: String::new(), height: self.extrude_h, thickness: 2.0, outward: true, sheet: false, taper: 1.0 });
                } else {
                    say(cx, "Wall: close the spline first (click its first point) to raise a wall on it");
                }
            }
        }
        if sp.button(cx, ids!(sp_lathe)).clicked(actions) {
            for s in &of {
                make(cx, SketchMake::Lathe(s.name.clone()));
            }
        }
        if sp.button(cx, ids!(sp_sweep)).clicked(actions) {
            let profile = of.iter().find(|s| s.closed);
            let path = of.iter().find(|s| !s.closed);
            match (profile, path, of.len()) {
                (Some(p), Some(w), 2) => make(cx, SketchMake::Sweep { profile: p.name.clone(), path: w.name.clone() }),
                _ => say(cx, "Sweep: select one closed spline (the profile) and one open spline (the path)"),
            }
        }
        if sp.button(cx, ids!(sp_project)).clicked(actions) {
            if crate::tools::sketch::is_project_picking() {
                crate::tools::sketch::cancel_project_pick(cx);
            } else if !crate::tools::sketch::start_project_pick(cx, state) {
                say(cx, "Project: select a 2D shape or spline first");
            }
        }
        if sp.button(cx, ids!(sp_unproject)).clicked(actions) {
            crate::tools::sketch::unproject_selected(cx, state);
        }
        if sp.radio_button(cx, ids!(sp_proj_conformal)).clicked(actions) {
            crate::tools::sketch::set_project_conformal(cx, true);
        }
        if sp.radio_button(cx, ids!(sp_proj_flat)).clicked(actions) {
            crate::tools::sketch::set_project_conformal(cx, false);
        }
        // the selected sheet or wall: its height, thickness and side; a sheet thickens into a wall
        if let Some((instance, name, SketchMake::Wall { of, rim, height, thickness, outward, sheet, taper })) = selected_wall(state) {
            let wb = v.widget(cx, ids!(model_ui.context.wall_bar));
            let mut next = (height, thickness, outward, sheet);
            if let Some(h) = wb.value_input(cx, ids!(wl_height)).ended(actions).filter(|h| h.is_finite() && *h > 0.0) { next.0 = h; }
            if let Some(t) = wb.value_input(cx, ids!(wl_thickness)).ended(actions).filter(|t| t.is_finite() && *t > 0.0) { next.1 = t; }
            if wb.radio_button(cx, ids!(wl_in)).clicked(actions) { next.2 = false; }
            if wb.radio_button(cx, ids!(wl_out)).clicked(actions) { next.2 = true; }
            if wb.button(cx, ids!(wl_thicken)).clicked(actions) { next.3 = false; }
            if next != (height, thickness, outward, sheet) {
                let (height, thickness, outward, sheet) = next;
                cx.action(PartAction::SketchRemake { instance, name, make: SketchMake::Wall { of, rim, height, thickness, outward, sheet, taper } });
            }
        }
        // the selected extrusion's or loft's geometry, bevels, and Convert-to-spline action
        if let Some((instance, name, make)) = selected_extrusion(state) {
            let ex = v.widget(cx, ids!(model_ui.context.bevel_bar));
            if ex.button(cx, ids!(ex_to_spline)).clicked(actions)
                || ex.button(cx, ids!(ex_to_spline_accent)).clicked(actions)
            {
                cx.action(PartAction::SketchExtrudeToLoft { instance, name });
            } else {
                let (height, taper, twist, top, bottom, top_chamfer, bottom_chamfer) = match &make {
                    SketchMake::Extrude { height, taper, twist, top, bottom, top_chamfer, bottom_chamfer, .. }
                    | SketchMake::ExtrudeRegion { height, taper, twist, top, bottom, top_chamfer, bottom_chamfer, .. } => {
                        (*height, *taper, *twist, *top, *bottom, *top_chamfer, *bottom_chamfer)
                    }
                    SketchMake::Loft { top, bottom, top_chamfer, bottom_chamfer, .. } => {
                        (0.0, 1.0, 0.0, *top, *bottom, *top_chamfer, *bottom_chamfer)
                    }
                    _ => unreachable!(),
                };
                let with_vals = |h: f64, tp: f64, tw: f64, t: f64, b: f64, tch: bool, bch: bool| -> SketchMake {
                    let mut m = make.clone();
                    match &mut m {
                        SketchMake::Extrude { height, taper, twist, top, bottom, top_chamfer, bottom_chamfer, .. }
                        | SketchMake::ExtrudeRegion { height, taper, twist, top, bottom, top_chamfer, bottom_chamfer, .. } => {
                            (*height, *taper, *twist, *top, *bottom, *top_chamfer, *bottom_chamfer) = (h, tp, tw, t, b, tch, bch);
                        }
                        SketchMake::Loft { top, bottom, top_chamfer, bottom_chamfer, .. } => {
                            (*top, *bottom, *top_chamfer, *bottom_chamfer) = (t, b, tch, bch);
                        }
                        _ => {}
                    }
                    m
                };
                let mut next = (height, taper, twist, top, bottom, top_chamfer, bottom_chamfer);
                let mut ended = false;
                if let Some(h) = ex.value_input(cx, ids!(ex_height)).ended(actions).filter(|h| h.is_finite() && *h > 0.0) { next.0 = h; ended = true; }
                if let Some(tp) = ex.value_input(cx, ids!(ex_taper)).ended(actions).filter(|v| v.is_finite() && *v > 0.0) { next.1 = (tp / 100.0).clamp(0.05, 8.0); ended = true; }
                if let Some(tw) = ex.value_input(cx, ids!(ex_twist)).ended(actions).filter(|v| v.is_finite()) { next.2 = tw.clamp(-360.0, 360.0); ended = true; }
                if let Some(t) = ex.value_input(cx, ids!(ex_top)).ended(actions).filter(|t| t.is_finite()) {
                    let (v, ch) = signed_edge_bevel(t, top_chamfer);
                    next.3 = v;
                    next.5 = ch;
                    let field = ex.value_input(cx, ids!(ex_top));
                    set_value_input_label(cx, &field, edge_bevel_label(true, ch));
                    if t < 0.0 {
                        field.set_value(cx, v);
                    }
                    ended = true;
                }
                if let Some(b) = ex.value_input(cx, ids!(ex_bottom)).ended(actions).filter(|b| b.is_finite()) {
                    let (v, ch) = signed_edge_bevel(b, bottom_chamfer);
                    next.4 = v;
                    next.6 = ch;
                    let field = ex.value_input(cx, ids!(ex_bottom));
                    set_value_input_label(cx, &field, edge_bevel_label(false, ch));
                    if b < 0.0 {
                        field.set_value(cx, v);
                    }
                    ended = true;
                }
                if next != (height, taper, twist, top, bottom, top_chamfer, bottom_chamfer) {
                    let (h, tp, tw, t, b, tch, bch) = next;
                    cx.action(PartAction::SketchRemake { instance, name, make: with_vals(h, tp, tw, t, b, tch, bch) });
                } else if ended {
                    cx.action(PartAction::SketchPreview(None));
                } else {
                    let mut live = (height, taper, twist, top, bottom, top_chamfer, bottom_chamfer);
                    let mut changed = false;
                    if let Some(h) = ex.value_input(cx, ids!(ex_height)).changed(actions).filter(|h| h.is_finite() && *h > 0.0) { live.0 = h; changed = true; }
                    if let Some(tp) = ex.value_input(cx, ids!(ex_taper)).changed(actions).filter(|v| v.is_finite() && *v > 0.0) { live.1 = (tp / 100.0).clamp(0.05, 8.0); changed = true; }
                    if let Some(tw) = ex.value_input(cx, ids!(ex_twist)).changed(actions).filter(|v| v.is_finite()) { live.2 = tw.clamp(-360.0, 360.0); changed = true; }
                    if let Some(t) = ex.value_input(cx, ids!(ex_top)).changed(actions).filter(|t| t.is_finite()) {
                        let (v, ch) = signed_edge_bevel(t, top_chamfer);
                        live.3 = v;
                        live.5 = ch;
                        set_value_input_label(cx, &ex.value_input(cx, ids!(ex_top)), edge_bevel_label(true, ch));
                        changed = true;
                    }
                    if let Some(b) = ex.value_input(cx, ids!(ex_bottom)).changed(actions).filter(|b| b.is_finite()) {
                        let (v, ch) = signed_edge_bevel(b, bottom_chamfer);
                        live.4 = v;
                        live.6 = ch;
                        set_value_input_label(cx, &ex.value_input(cx, ids!(ex_bottom)), edge_bevel_label(false, ch));
                        changed = true;
                    }
                    if changed {
                        let (h, tp, tw, t, b, tch, bch) = live;
                        let remake = Some((name, with_vals(h, tp, tw, t, b, tch, bch)));
                        cx.action(PartAction::SketchPreview(Some(SketchLive { instance, splines: Vec::new(), remake })));
                    }
                }
            }
        }
        // Overlapping selected 3D objects: Merge button.
        let mb = v.widget(cx, ids!(model_ui.context.merge_bar));
        if mb.button(cx, ids!(merge_go)).clicked(actions) {
            let objects = crate::tools::merge::overlapping_selection(state);
            if objects.len() >= 2 {
                cx.action(PartAction::Merge { objects });
            }
        }
        // Selected merged object's intersection seam bevel / chamfer (live preview while scrubbing).
        if let Some(seam) = crate::tools::merge::active_seam(state).cloned() {
            let sb = v.widget(cx, ids!(model_ui.context.seam_bar));
            let mut next = (seam.value, seam.chamfer);
            let mut ended = false;
            if let Some(val) = sb.value_input(cx, ids!(seam_val)).ended(actions).filter(|v| v.is_finite()) {
                next.0 = val.clamp(0.0, seam.max);
                ended = true;
            }
            if sb.radio_button(cx, ids!(seam_round)).clicked(actions) {
                next.1 = false;
                ended = true;
            }
            if sb.radio_button(cx, ids!(seam_chamfer)).clicked(actions) {
                next.1 = true;
                ended = true;
            }
            if sb.button(cx, ids!(seam_reset)).clicked(actions) {
                next.0 = 0.0;
                ended = true;
            }
            if next != (seam.value, seam.chamfer) {
                cx.action(PartAction::SeamBevel {
                    instance: seam.instance,
                    value: next.0,
                    chamfer: next.1,
                });
            } else if ended {
                cx.action(PartAction::SeamBevelPreview(None));
            } else if let Some(val) = sb.value_input(cx, ids!(seam_val)).changed(actions).filter(|v| v.is_finite()) {
                cx.action(PartAction::SeamBevelPreview(Some((seam.instance, val.clamp(0.0, seam.max), seam.chamfer))));
            }
        }
        if sk.button(cx, ids!(sk_done)).clicked(actions) {
            self.sketch_menu.set_open(cx, v, false);
            cx.action(ShellAction::SetTool(Tool::Select));
        }
        if tv.radio_button(cx, ids!(t_settings_here)).clicked(actions) {
            self.sketch_menu.set_open(cx, v, false);
            if state.tool == Tool::SettingsHere {
                cx.action(ShellAction::SetTool(Tool::Select));
            } else {
                arm_settings_here(cx, state);
            }
        }
        if let Some(o) = v.slider(cx, ids!(render_row.see_row.see_opacity)).slided(actions) {
            cx.action(ShellAction::SetSeeOpacity(o as f32));
        }
        if let Some(g) = v.slider(cx, ids!(render_row.see_row.see_glow)).slided(actions) {
            cx.action(ShellAction::SetSeeGlow(g as f32));
        }
        // the plate's mode: a menu of the three, the one in force ticked
        if let Some(anchor) = dropdown_clicked(actions, live_id!(fab_plate_mode)) {
            // Design shows the whole plate; Test prints is Design with only the ticked tests
            // Design models (no plate); Print is the plate: arranging, slicing, and its own modes
            // (Test prints, Monitor, Mechanics) in the toolbar
            let items = vec![
                MenuItem::new(live_id!(fab_mode_design), "Design").radio(state.modeling()),
                MenuItem::new(live_id!(fab_mode_print), "Print").radio(!state.modeling()),
            ];
            open_menu(cx, live_id!(fab_plate_mode), items, anchor, MenuPlace::Below);
        }
        if let Some(pick) = menu_picked(actions, live_id!(fab_plate_mode)) {
            if pick == live_id!(fab_mode_design) || pick == live_id!(fab_mode_print) {
                let design = pick == live_id!(fab_mode_design);
                cx.action(ShellAction::SetModeling(design));
                if design {
                    if !state.ui.in_mode(PlateMode::Design) {
                        cx.action(ShellAction::SetPlateMode(PlateMode::Design));
                    }
                    if state.print.test_mode {
                        cx.action(PrintAction::TestMode(false));
                    }
                    // nothing is sliced while modelling
                    if state.render_mode() == RenderMode::Slice {
                        cx.action(ShellAction::SetRenderMode(state.normal_mode()));
                    }
                }
            } else if pick == live_id!(fab_plate_mode_tests) {
                if !state.ui.in_mode(PlateMode::Design) {
                    cx.action(ShellAction::SetPlateMode(PlateMode::Design));
                }
                if !state.print.test_mode {
                    cx.action(PrintAction::TestMode(true));
                }
                if state.test_prints.is_empty() && !state.ui.tests_sidebar {
                    cx.action(StageAction::TestsSidebar(true));
                }
            } else if let Some(mode) = [PlateMode::Design, PlateMode::Mechanics, PlateMode::Monitor].into_iter().find(|m| pick.0 == live_id!(fab_plate_mode).0 ^ (*m as u64 + 1)) {
                cx.action(ShellAction::SetPlateMode(mode));
                // every other mode prints the whole plate
                if state.print.test_mode {
                    cx.action(PrintAction::TestMode(false));
                    if state.test_prints.is_empty() && state.ui.tests_sidebar {
                        cx.action(StageAction::TestsSidebar(false));
                    }
                }
            }
        }
        // Test prints: a cube on the picked part, and the tests' sidebar
        if v.button(cx, ids!(render_row.add_test)).clicked(actions) || v.button(cx, ids!(tests_side.side_add)).clicked(actions) {
            crate::ui::test_prints::add(cx, state, None);
        }
        if v.radio_button(cx, ids!(render_row.tests_toggle)).clicked(actions) {
            cx.action(StageAction::TestsSidebar(!state.ui.tests_sidebar));
        }
        if v.button(cx, ids!(tests_side.tests_close)).clicked(actions) {
            cx.action(StageAction::TestsSidebar(false));
        }
        // Design's Part sidebar: its own button minimizes it to its bar at the view's foot, and
        // expands it again (its sections folded)
        let bar = v.view(cx, ids!(part_side.part_col.part_room.part_card.part.editor_bar));
        if bar.button(cx, ids!(side_close)).clicked(actions) {
            cx.action(StageAction::PartSidebar(false));
        }
        if bar.button(cx, ids!(side_open)).clicked(actions) {
            cx.action(StageAction::PartSidebar(true));
        }
        // Print's modes: the plate, its test prints, Monitor; Mechanics on or off
        let pm = v.view(cx, ids!(render_row.print_modes));
        let print_mode = |cx: &mut Cx, mode: PlateMode, tests: bool| {
            cx.action(ShellAction::SetModeling(false));
            if !state.ui.in_mode(mode) {
                cx.action(ShellAction::SetPlateMode(mode));
            }
            if state.print.test_mode != tests {
                cx.action(PrintAction::TestMode(tests));
            }
            if tests && state.test_prints.is_empty() && !state.ui.tests_sidebar {
                cx.action(StageAction::TestsSidebar(true));
            }
        };
        if pm.radio_button(cx, ids!(pm_plate)).clicked(actions) {
            print_mode(cx, PlateMode::Design, false);
        }
        if pm.radio_button(cx, ids!(pm_tests)).clicked(actions) {
            print_mode(cx, PlateMode::Design, true);
        }
        if pm.radio_button(cx, ids!(pm_monitor)).clicked(actions) {
            print_mode(cx, PlateMode::Monitor, false);
        }
        if v.radio_button(cx, ids!(mechanics_ui.actions.mech_off)).clicked(actions) {
            print_mode(cx, PlateMode::Design, false);
        }
        if pm.radio_button(cx, ids!(pm_mechanics)).clicked(actions) {
            let on = !state.ui.in_mode(PlateMode::Mechanics);
            print_mode(cx, if on { PlateMode::Mechanics } else { PlateMode::Design }, false);
        }
        // the render mode's flyout: Normal, Sliced, and Force on Design's plate
        if let Some(anchor) = dropdown_clicked(actions, live_id!(fab_render_mode)) {
            let mode = state.render_mode();
            let normal = !matches!(mode, RenderMode::Slice | RenderMode::Force);
            let mut items = vec![MenuItem::new(live_id!(rm_normal), "Normal").radio(normal).key(&keymap::shortcut(Key::SliceView))];
            // (Design models: nothing is sliced there)
            if !state.modeling() {
                items.push(MenuItem::new(live_id!(rm_slice), "Sliced").radio(mode == RenderMode::Slice).key(&keymap::shortcut(Key::SliceView)));
            }
            if state.ui.in_mode(PlateMode::Design) {
                items.push(MenuItem::new(live_id!(rm_force), "Force").radio(mode == RenderMode::Force));
            }
            open_menu(cx, live_id!(fab_render_mode), items, anchor, MenuPlace::Below);
        }
        match menu_picked(actions, live_id!(fab_render_mode)) {
            Some(id) if id == live_id!(rm_normal) => cx.action(ShellAction::SetRenderMode(state.normal_mode())),
            Some(id) if id == live_id!(rm_slice) => cx.action(ShellAction::SetRenderMode(RenderMode::Slice)),
            Some(id) if id == live_id!(rm_force) => cx.action(ShellAction::SetRenderMode(RenderMode::Force)),
            _ => {}
        }
        // ---- slice view ----
        let sv = v.view(cx, ids!(slice_ui));
        if let Some(anchor) = dropdown_clicked(actions, SPEED_MENU) {
            let items = speed_menu(state.print.play.speed).into_iter().filter(|item| speed_in_menu(item.id, SpeedMenuKind::Print)).collect();
            open_menu(cx, SPEED_MENU, items, anchor, MenuPlace::Below);
        }
        if let Some(id) = menu_picked(actions, SPEED_MENU) {
            if let Some(speed) = speed_pick(id) {
                cx.action(PrintAction::SetSpeed(speed));
            }
        }
        let row = sv.view(cx, ids!(bottom.bar_row.bar.row));
        if row.button(cx, ids!(print_play)).clicked(actions) {
            cx.action(PrintAction::Play(true));
        }
        if row.button(cx, ids!(print_pause)).clicked(actions) {
            cx.action(PrintAction::Play(false));
        }
        if let Some(pv) = state.print.showing() {
            let (a, b) = layer_span(pv, shown_top_layer(&state.print, pv));
            if row.button(cx, ids!(to_start)).clicked(actions) {
                cx.action(PrintAction::Scrub(a));
            }
            if row.button(cx, ids!(to_end)).clicked(actions) {
                cx.action(PrintAction::Scrub(b));
            }
        }
        if v.button(cx, ids!(model_ui.bottom.step_shown.step_back)).clicked(actions) {
            cx.action(crate::ui::steps::StepsAction::Show(None));
        }
        if v.button(cx, ids!(model_ui.bottom.step_shown.step_rollback)).clicked(actions) {
            if let Some(i) = state.steps.shown.filter(|i| i + 1 < state.steps.chips.len()) {
                cx.action(crate::ui::steps::StepsAction::RollBack(i));
            }
        }
        if sv.button(cx, ids!(bottom.bar_row.bar.follow_row.back_live)).clicked(actions) || sv.button(cx, ids!(resin_ui.resin_row.resin_live)).clicked(actions) {
            cx.action(PrintAction::FollowPrinter(true));
        }
        // ---- the part menu ----
        if let Some(pick) = menu_picked(actions, CONTEXT_MENU) {
            let objects = Self::selected_objects(state);
            crate::ui::parts::part_menu_action(cx, state, &objects, pick);
            match pick {
                id if id == live_id!(ctx_merge) => {
                    let merge_objs = crate::tools::merge::overlapping_selection(state);
                    if merge_objs.len() >= 2 {
                        cx.action(PartAction::Merge { objects: merge_objs });
                    }
                }
                id if id == live_id!(ctx_extrude_to_spline) => {
                    if let Some((instance, name)) = convertible_extrusion(state) {
                        cx.action(PartAction::SketchExtrudeToLoft { instance, name });
                    }
                }
                id if id == live_id!(ctx_close_spline) => {
                    crate::tools::sketch::close_selected(cx, state);
                }
                id if id == live_id!(ctx_project_spline) => {
                    crate::tools::sketch::start_project_pick(cx, state);
                }
                id if id == live_id!(ctx_unproject_spline) => {
                    crate::tools::sketch::unproject_selected(cx, state);
                }
                id if id == live_id!(ctx_drop) => objects.into_iter().for_each(|object| cx.action(PartAction::Drop { object })),
                id if id == live_id!(ctx_frame_sel) => cx.action(ShellAction::FrameSelected),
                id if id == live_id!(ctx_frame_all) => cx.action(ShellAction::FrameAll),
                id if id == live_id!(ctx_arrange) => cx.action(PartAction::Arrange),
                id if id == live_id!(ctx_add_box) => cx.action(PartAction::Add { shape: "box".into() }),
                id if id == live_id!(ctx_add_cyl) => cx.action(PartAction::Add { shape: "cylinder".into() }),
                id if id == live_id!(ctx_settings_here) => settings_here(cx, state, self.menu_part.take()),
                id if id == live_id!(ctx_test_cube) => crate::ui::test_prints::add(cx, state, self.menu_part.take()),
                id if id == live_id!(ctx_override_feature) => {
                    if let Some(feature) = self.menu_feature.take() {
                        add_volume(cx, state, self.menu_part.take(), Some(feature), "follows");
                    }
                }
                id if id == live_id!(ctx_delete_area) => {
                    if let Some(object) = self.menu_area.take() {
                        cx.action(PartAction::DeleteArea { object });
                    }
                }
                id if id == live_id!(ctx_delete_branch) => {
                    if let (Some(_), Some((object, tips))) = (state.print.picked_branch(), state.print.picked_branch.clone()) {
                        cx.action(PrintAction::PickBranch(None));
                        cx.action(PartAction::DeleteTree { object, tips });
                    }
                }
                _ => {}
            }
        }
        // a playhead step redraws only what shows the playhead (the app asks for that)
        if actions.iter().any(|a| a.downcast_ref::<PrintAction>().is_some_and(|a| !a.moves_playhead()) || a.downcast_ref::<StageAction>().is_some()) {
            self.view.redraw(cx);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.bound {
            return DrawStep::done();
        }
        if let Some(state) = scope.data.get_mut::<AppState>() {
            self.sync_trace_interaction(cx.cx, state);
            self.sync_panes(cx, state);
            self.fit_pane_label(cx, walk);
            // the one-per-window chrome (the view's render row, the slice bars, the job and
            // loading cards, the camera picture) shows in the lead Plate alone
            let lead = self.pane == state.view.lead_plate();
            let print = self.draw_keys.print_chrome(&state.print);
            let PrintChrome { held, resin, resin_live } = print;
            let slice = state.print.play.active || held;
            let (plate_mode, mode) = self.draw_keys.modes(state);
            let design = plate_mode == Some(PlateMode::Design);
            let mechanics = plate_mode == Some(PlateMode::Mechanics);
            self.sync_workspace_visibility(cx, state, plate_mode, slice);
            let v = &self.view;
            let p = &state.print;
            let mech_tool = mechanics.then_some(state.mech.tool);
            if self.draw_keys.mechanics_tool != mech_tool {
                self.draw_keys.mechanics_tool = mech_tool;
                if let Some(tool) = mech_tool {
                    let tools = v.view(cx, ids!(mechanics_ui.left.tools));
                    crate::ui::mechanics::sync_tools(cx, &tools, tool);
                }
            }
            // The gizmo and Mechanics' tools sit under Mechanics' header strip, as tall as the
            // strip last drew (a narrow view wraps it); a height that changed draws once more.
            // Per draw: three lookups.
            let strip = if mechanics {
                let actions = v.widget(cx, ids!(mechanics_ui.actions));
                let h = actions.borrow::<crate::ui::mech_actions::FabMechActions>().map_or(0.0, |a| a.strip_height());
                h
            } else {
                0.0
            };
            // and under the top toolbar while it shows, so the gizmo takes none of its width (its
            // height is fixed: an area of the last frame reads empty here, mid-draw)
            let toolbar = if !mechanics && v.view(cx, ids!(render_row)).visible() { RENDER_ROW_TOP + RENDER_ROW_H } else { 0.0 };
            // and under the chosen tool's row across the top (Paint, Edit shape, Sculpt, Force),
            // while it shows: the rails shown, the tool one with a row
            let row_tool = match state.ui.gizmo {
                GizmoMode::Paint | GizmoMode::Shape | GizmoMode::Sculpt => true,
                GizmoMode::Force => mode == RenderMode::Force,
                _ => false,
            };
            let context = !mechanics && design && ((state.tool == Tool::Select && row_tool) || state.tool == Tool::MeasureFit || self.arranging) && v.view(cx, ids!(model_ui.context)).visible();
            let nav_top = NAV_TOP + strip + toolbar + if context { CONTEXT_ROW } else { 0.0 };
            let nav = v.widget(cx, ids!(primary.nav));
            let moved = nav.borrow_mut::<View>().is_some_and(|mut nav| {
                let moved = (nav.layout.padding.top - nav_top).abs() > 0.25;
                if moved {
                    nav.layout.padding.top = nav_top;
                }
                moved
            });
            if moved {
                nav.redraw(cx);
            }
            if mechanics {
                let tools_top = strip.max(MECH_STRIP_ROW) + MECH_TOOLS_GAP;
                let left = v.widget(cx, ids!(mechanics_ui.left));
                let moved = left.borrow_mut::<View>().is_some_and(|mut left| {
                    let moved = (left.layout.padding.top - tools_top).abs() > 0.25;
                    if moved {
                        left.layout.padding.top = tools_top;
                    }
                    moved
                });
                if moved {
                    left.redraw(cx);
                }
            }
            let looks = !held;
            let chrome = ChromeKey {
                slice, mechanics, lead, print, camera_pip: state.ui.camera_pip,
            };
            if self.draw_keys.chrome != Some(chrome) {
                self.draw_keys.chrome = Some(chrome);
                v.view(cx, ids!(model_ui.bottom)).set_visible(cx, !slice);
                // Every Plate view has its toolbar; the sim's view has none (its bar holds the mode).
                v.view(cx, ids!(render_row)).set_visible(cx, !mechanics);
                v.widget(cx, ids!(render_row.render_tip)).set_visible(cx, looks);
                v.view(cx, ids!(render_row.create_card)).set_visible(cx, looks);
                // a group's rule goes with it (a held job's bar holds only the mode)
                for path in [ids!(render_row.view_options)] {
                    v.widget(cx, path).set_visible(cx, looks);
                }
                v.view(cx, ids!(slice_ui)).set_visible(cx, slice && lead);
                v.view(cx, ids!(slice_ui.resin_ui)).set_visible(cx, resin);
                // Monitor stopped following the resin job when the layers moved by hand
                v.button(cx, ids!(slice_ui.resin_ui.resin_row.resin_live)).set_visible(cx, resin_live);
                v.widget(cx, ids!(progress_card)).set_visible(cx, lead);
            }
            // The plate's mode in its flyout (Test prints: Design with the ticked tests alone), and
            // Test prints' toolbar group and sidebar of tests
            let tests_mode = design && p.test_mode;
            let show_tests_ui = design && (p.test_mode || !state.test_prints.is_empty());
            let tests_shown = show_tests_ui && state.ui.tests_sidebar && lead;
            let has_part = show_tests_ui && state.steps.shown.is_none() && crate::ui::test_prints::target_part(state, None).is_some();
            let modeling = state.modeling();
            let tests_key = (plate_mode, tests_mode, show_tests_ui, tests_shown, has_part, p.revision, modeling);
            if self.draw_keys.tests != Some(tests_key) {
                self.draw_keys.tests = Some(tests_key);
                v.widget(cx, ids!(render_row.plate_mode.label)).set_text(cx, if modeling { "Design" } else { "Print" });
                let pm = v.view(cx, ids!(render_row.print_modes));
                pm.set_visible(cx, !modeling);
                for (path, on) in [(ids!(pm_plate), plate_mode == Some(PlateMode::Design) && !tests_mode), (ids!(pm_tests), tests_mode),
                                   (ids!(pm_monitor), plate_mode == Some(PlateMode::Monitor)), (ids!(pm_mechanics), plate_mode == Some(PlateMode::Mechanics))] {
                    pm.radio_button(cx, path).set_active(cx, on, Animate::No);
                }
                v.widget(cx, ids!(render_row.tests_rule)).set_visible(cx, show_tests_ui);
                v.widget(cx, ids!(render_row.tests_group)).set_visible(cx, show_tests_ui);
                v.radio_button(cx, ids!(render_row.tests_toggle)).set_active(cx, tests_shown, Animate::No);
                v.widget(cx, ids!(render_row.add_test)).set_disabled(cx, !has_part);
                v.widget(cx, ids!(tests_side.side_add)).set_disabled(cx, !has_part);
                for tip in [ids!(render_row.add_test_tip), ids!(tests_side.side_add_tip)] {
                    if let Some(mut tip) = v.widget(cx, tip).borrow_mut::<makepad_widgets_core::tip::Tip>() {
                        tip.text = if has_part { crate::ui::test_prints::ADD_TIP } else { SELECT_A_PART }.to_string();
                    }
                }
                let sidebar = v.view(cx, ids!(model_ui.tests_side));
                if sidebar.visible() && !tests_shown {
                    // The overlay is leaving the plate. Its pending or visible tip goes with it.
                    cx.clear_all_hovers();
                }
                sidebar.set_visible(cx, tests_shown);
                let totals = crate::ui::test_prints::totals(state);
                v.label(cx, ids!(tests_side.tests_totals)).set_visible(cx, totals.is_some());
                v.label(cx, ids!(tests_side.tests_totals)).set_text(cx, totals.as_deref().unwrap_or(""));
            }
            // Design's Part sidebar: in the lead view of Design (not its test prints, whose tests
            // take that side) while a part is picked and the view is wide enough, left of a
            // slice's layer slider; minimized, only its bar at the view's foot (its button
            // expands it again, every section folded)
            let offered = lead && state.ui.part_side_offered;
            let picked = offered && active_part(state).is_some();
            let part_key = (offered, picked, state.ui.part_sidebar, slice);
            if self.draw_keys.part_side != Some(part_key) {
                self.draw_keys.part_side = Some(part_key);
                let (_, picked, on, _) = part_key;
                v.view(cx, ids!(model_ui.part_side)).set_visible(cx, picked);
                let bar = v.view(cx, ids!(part_side.part_col.part_room.part_card.part.editor_bar));
                bar.widget(cx, ids!(side_close)).set_visible(cx, on);
                bar.widget(cx, ids!(side_open)).set_visible(cx, !on);
                v.view(cx, ids!(model_ui.part_side)).redraw(cx);
            }
            if lead {
                state.ui.part_side_shown = part_key.1;
            }
            // its width, as dragged: the card's, and the room a slice's layer slider keeps beside it
            let part_w = part_sidebar_width(state.ui.part_side_w, cx.peek_walk_turtle(walk).size.x).round();
            if offered && self.part_w_shown != Some(part_w) {
                self.part_w_shown = Some(part_w);
                let paths: [(&[LiveId], f64); 1] = [(ids!(model_ui.part_side.part_col.part_room.part_card), part_w)];
                for (path, w) in paths {
                    let view = v.view(cx, path);
                    if let Some(mut inner) = view.borrow_mut() {
                        inner.walk.width = Size::Fixed(w);
                    }
                    view.redraw(cx);
                }
            }
            // View options' flyout, while open: each tile as the view has it (Mechanics' bar has
            // its button too)
            let open = self.options_open && lead;
            let flyout = v.view(cx, ids!(view_flyout));
            if flyout.visible() != open {
                flyout.set_visible(cx, open);
            }
            if open {
                Self::sync_options(cx, &self.view, self.pane, state);
            }
            // Filament colours' toggle and the notice beside it.
            let colours = state.view.colours;
            let key = (colours, state.colour_notice_tools(), p.target_printer().is_some(), state.view.missing_spool_colours, slice, held, p.play.color, p.finish);
            if self.draw_keys.colours != Some(key) {
                self.draw_keys.colours = Some(key);
                let notice = state.colour_notice();
                v.widget(cx, ids!(colour_notice)).set_visible(cx, notice.is_some());
                if let Some(mut tip) = v.widget(cx, ids!(colour_notice_tip)).borrow_mut::<makepad_widgets_core::tip::Tip>() {
                    tip.text = notice.unwrap_or_default();
                }
            }
            // the tool overlay's lines start under the gizmo
            let overlay = v.widget(cx, ids!(design_overlay.tool_overlay));
            let moved = overlay.borrow_mut::<crate::tools::overlay::FabToolOverlay>().is_some_and(|mut o| {
                let moved = (o.nav_top - nav_top).abs() > 0.25;
                o.nav_top = nav_top;
                moved
            });
            if moved {
                overlay.redraw(cx);
            }
            // Drop and Frame selected act on the selected part: off without one (Drop also while
            // the slice holds the plate)
            let picked = active_part(state).is_some();
            let part_actions = (picked, picked && !state.slice_blocks_edits());
            if self.draw_keys.part_actions != Some(part_actions) {
                self.draw_keys.part_actions = Some(part_actions);
                v.button(cx, ids!(render_row.drop_part)).set_enabled(cx, part_actions.1);
            }
            let gizmo = (design && state.tool == Tool::Select).then_some(state.ui.gizmo);
            let sculpt_on = gizmo == Some(GizmoMode::Sculpt);
            let mut tools = ToolBarsKey {
                design,
                paint: (gizmo == Some(GizmoMode::Paint)).then(|| PaintBarKey {
                    mode: state.ui.paint_mode,
                    erasing: crate::tools::paint::erasing(state),
                    target: state.ui.paint_target,
                    scaled: state.ui.paint_pattern.kind.scaled(),
                }),
                arrange: (self.arranging && design).then(|| state.plate.arrange_gap.unwrap_or(8.0).to_bits()),
                fit: state.tool == Tool::MeasureFit,
                lay_flat: (gizmo == Some(GizmoMode::Shape)).then_some((state.ui.lay_flat, state.picks.filter)),
                sculpt: sculpt_on.then(|| crate::tools::sculpt::operation(state)),
                force: (gizmo == Some(GizmoMode::Force) && mode == RenderMode::Force).then_some(state.ui.force_kind),
                sketch: (design && state.tool == Tool::Sketch).then(|| {
                    let d = crate::tools::sketch::draft();
                    let kind = SketchToolKind::from_draft(&d, self.sketch_menu.kind);
                    (kind, d.sides, d.z.to_bits(), modeling, d.snap)
                }),
                splines: if design && crate::tools::sketch::editing(state) {
                    let d = crate::tools::sketch::draft();
                    let sel = crate::tools::sketch::selected(state);
                    if !sel.is_empty() {
                        let can_close = sel.iter().any(|s| !s.closed && s.points.len() >= 3);
                        let any_proj = sel.iter().any(|s| s.project.is_some());
                        let kind = if sel.iter().all(|s| s.shape.is_some()) {
                            1
                        } else if sel.iter().all(|s| !s.smooth) {
                            5
                        } else {
                            0
                        };
                        Some((sel.len(), kind, can_close, any_proj, d.project_pick, d.project_conformal))
                    } else {
                        match crate::tools::sketch::composed_selection(state, &d) {
                            crate::tools::sketch::ComposedSelection::Regions { count, .. } => Some((count, 2, false, false, false, true)),
                            crate::tools::sketch::ComposedSelection::SegmentsClosed { count, .. } => Some((count, 3, false, false, false, true)),
                            crate::tools::sketch::ComposedSelection::SegmentsOpen { count, .. } => Some((count, 4, false, false, false, true)),
                            crate::tools::sketch::ComposedSelection::None => None,
                        }
                    }
                } else {
                    None
                },
                wall: selected_wall(state).filter(|_| design).and_then(|(_, _, m)| match m {
                    SketchMake::Wall { height, thickness, outward, sheet, .. } => Some((height.to_bits(), thickness.to_bits(), outward, sheet)),
                    _ => None,
                }),
                bevel: selected_extrusion(state).filter(|_| design).and_then(|(inst, name, m)| {
                    let draft = crate::tools::sketch::draft();
                    let end_selected = draft.selected_end.as_ref().is_some_and(|(i, n)| *i == inst && *n == name);
                    let lift = draft.lift.filter(|l| l.instance == inst && l.solid == name);
                    match m {
                        SketchMake::Extrude { height, taper, twist, top, bottom, top_chamfer, bottom_chamfer, .. } => {
                            let h = lift.as_ref().filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height, |l| l.height);
                            let tp = lift.as_ref().and_then(|l| l.taper).unwrap_or(taper);
                            let tw = lift.as_ref().and_then(|l| l.twist).map(|(_, deg)| deg.round()).unwrap_or(twist);
                            let (t, tch, b, bch) = match lift.as_ref().and_then(|l| l.bevel) {
                                Some((true, v, c)) => (v, c, bottom, bottom_chamfer),
                                Some((false, v, c)) => (top, top_chamfer, v, c),
                                None => (top, top_chamfer, bottom, bottom_chamfer),
                            };
                            Some(BevelBarKey {
                                is_extrude: true,
                                end_selected,
                                can_to_spline: true,
                                height: h.to_bits(),
                                taper_pct: (tp * 100.0).round().to_bits(),
                                twist: tw.to_bits(),
                                top: t.to_bits(),
                                bottom: b.to_bits(),
                                top_chamfer: tch,
                                bottom_chamfer: bch,
                            })
                        }
                        SketchMake::ExtrudeRegion { holes, height, taper, twist, top, bottom, top_chamfer, bottom_chamfer, .. } => {
                            let h = lift.as_ref().filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height, |l| l.height);
                            let tp = lift.as_ref().and_then(|l| l.taper).unwrap_or(taper);
                            let tw = lift.as_ref().and_then(|l| l.twist).map(|(_, deg)| deg.round()).unwrap_or(twist);
                            let (t, tch, b, bch) = match lift.as_ref().and_then(|l| l.bevel) {
                                Some((true, v, c)) => (v, c, bottom, bottom_chamfer),
                                Some((false, v, c)) => (top, top_chamfer, v, c),
                                None => (top, top_chamfer, bottom, bottom_chamfer),
                            };
                            Some(BevelBarKey {
                                is_extrude: true,
                                end_selected,
                                can_to_spline: holes.is_empty(),
                                height: h.to_bits(),
                                taper_pct: (tp * 100.0).round().to_bits(),
                                twist: tw.to_bits(),
                                top: t.to_bits(),
                                bottom: b.to_bits(),
                                top_chamfer: tch,
                                bottom_chamfer: bch,
                            })
                        }
                        SketchMake::Loft { top, bottom, top_chamfer, bottom_chamfer, .. } => {
                            let (t, tch, b, bch) = match lift.as_ref().and_then(|l| l.bevel) {
                                Some((true, v, c)) => (v, c, bottom, bottom_chamfer),
                                Some((false, v, c)) => (top, top_chamfer, v, c),
                                None => (top, top_chamfer, bottom, bottom_chamfer),
                            };
                            Some(BevelBarKey {
                                is_extrude: false,
                                end_selected: false,
                                can_to_spline: false,
                                height: 0.0f64.to_bits(),
                                taper_pct: 100.0f64.to_bits(),
                                twist: 0.0f64.to_bits(),
                                top: t.to_bits(),
                                bottom: b.to_bits(),
                                top_chamfer: tch,
                                bottom_chamfer: bch,
                            })
                        }
                        _ => None,
                    }
                }),
                merge: {
                    let n = crate::tools::merge::overlapping_selection(state).len();
                    (design && n >= 2).then_some(n)
                },
                seam: crate::tools::merge::active_seam(state)
                    .filter(|_| design)
                    .map(|s| {
                        let d = crate::tools::merge::draft();
                        let (mut val, mut ch) = match &d.drag {
                            Some(dr) if dr.object == s.object => (dr.value, dr.chamfer),
                            _ => (s.value, s.chamfer),
                        };
                        if let Some((cap_mm, cap_ch)) = crate::tools::merge::live_cap_for(state, s) {
                            if cap_ch == ch && val > cap_mm + 1e-6 {
                                val = cap_mm;
                                ch = cap_ch;
                            }
                        }
                        (val.to_bits(), ch, s.max.to_bits())
                    }),
            };
            let was_sketch = self.synced.is_some_and(|k| k.0 == Tool::Sketch);
            if self.sketch_menu.open
                && (!design || (self.sketch_menu.drawer == ToolbarDrawer::Sketch && was_sketch && state.tool != Tool::Sketch))
            {
                self.sketch_menu.set_open(cx, v, false);
            }
            self.sketch_menu.sync_icon(cx, v, state.tool == Tool::Sketch);
            self.sketch_menu.sync_prim_icon(cx, v);
            // one tool row at a time: another tool's row coming up closes Arrange's
            let rows = |k: &ToolBarsKey| (k.paint.is_some(), k.fit, k.lay_flat.is_some(), k.sculpt.is_some(), k.force.is_some(), k.sketch.is_some());
            let other_row = { let r = rows(&tools); r.0 || r.1 || r.2 || r.3 || r.4 || r.5 };
            if self.arranging && other_row && self.draw_keys.tools.is_some_and(|k| rows(&k) != rows(&tools)) {
                self.arranging = false;
                tools.arrange = None;
            }
            if self.draw_keys.tools != Some(tools) {
                self.draw_keys.tools = Some(tools);
                let tv = v.view(cx, ids!(model_ui.left.tools));
                tv.widget(cx, ids!(t_paint)).set_visible(cx, design);
                tv.widget(cx, ids!(t_sculpt)).set_visible(cx, design);
                tv.widget(cx, ids!(t_force)).set_visible(cx, design);
                tv.widget(cx, ids!(prim_tip)).set_visible(cx, design);
                // The paint strip stays for as long as Paint is the tool, and goes when another is chosen.
                let pb = v.widget(cx, ids!(model_ui.context.paint_bar));
                pb.set_visible(cx, tools.paint.is_some());
                if let Some(PaintBarKey { mode, erasing, target, scaled }) = tools.paint {
                    for (id, on) in [
                        (ids!(p_brush), mode == PaintMode::Brush && !erasing),
                        (ids!(p_erase), erasing),
                        (ids!(p_feature), mode == PaintMode::Feature),
                        (ids!(p_part), mode == PaintMode::Part),
                        (ids!(p_smooth), mode == PaintMode::Flood),
                        (ids!(p_pattern), mode == PaintMode::Pattern),
                        (ids!(p_block), target == PaintTarget::SupportBlock),
                        (ids!(p_enforce), target == PaintTarget::SupportEnforce),
                    ] {
                        pb.radio_button(cx, id).set_active(cx, on, Animate::No);
                    }
                    pb.widget(cx, ids!(diameter)).set_visible(cx, mode == PaintMode::Brush);
                    pb.widget(cx, ids!(angle)).set_visible(cx, mode == PaintMode::Flood);
                    for (id, on) in [(ids!(pattern_kind), true), (ids!(pattern_scale), scaled), (ids!(pattern_seed), scaled), (ids!(pattern_sharp), true), (ids!(pattern_balance), true)] {
                        pb.widget(cx, id).set_visible(cx, mode == PaintMode::Pattern && on);
                    }
                }
                v.widget(cx, ids!(model_ui.context.fit_bar)).set_visible(cx, tools.fit);
                let wb = v.widget(cx, ids!(model_ui.context.wall_bar));
                wb.set_visible(cx, tools.wall.is_some());
                if let Some((h, t, outward, sheet)) = tools.wall {
                    wb.label(cx, ids!(wall_kind)).set_text(cx, if sheet { "Sheet" } else { "Wall" });
                    for (path, value) in [(ids!(wl_height), h), (ids!(wl_thickness), t)] {
                        let field = wb.value_input(cx, path);
                        if !field.borrow().is_some_and(|f| f.is_interacting()) {
                            field.set_value(cx, f64::from_bits(value));
                        }
                    }
                    wb.radio_button(cx, ids!(wl_in)).set_active(cx, !outward, Animate::No);
                    wb.radio_button(cx, ids!(wl_out)).set_active(cx, outward, Animate::No);
                    wb.widget(cx, ids!(wl_thicken)).set_visible(cx, sheet);
                }
                let ex = v.widget(cx, ids!(model_ui.context.bevel_bar));
                ex.set_visible(cx, tools.bevel.is_some());
                if let Some(bk) = tools.bevel {
                    ex.widget(cx, ids!(ex_end_group)).set_visible(cx, bk.end_selected);
                    ex.widget(cx, ids!(ex_to_spline_accent)).set_visible(cx, bk.end_selected && bk.can_to_spline);
                    ex.widget(cx, ids!(ex_shape_group)).set_visible(cx, bk.is_extrude);
                    ex.widget(cx, ids!(ex_height_tip)).set_visible(cx, !bk.end_selected);
                    ex.widget(cx, ids!(ex_shape_sep)).set_visible(cx, !bk.end_selected);
                    ex.widget(cx, ids!(ex_bevels_group)).set_visible(cx, !bk.end_selected);
                    ex.widget(cx, ids!(ex_spline_group)).set_visible(cx, !bk.end_selected && bk.can_to_spline);
                    for (path, value) in [
                        (ids!(ex_height), bk.height),
                        (ids!(ex_taper), bk.taper_pct),
                        (ids!(ex_twist), bk.twist),
                        (ids!(ex_top), bk.top),
                        (ids!(ex_bottom), bk.bottom),
                    ] {
                        let field = ex.value_input(cx, path);
                        if !field.borrow().is_some_and(|f| f.is_interacting()) {
                            field.set_value(cx, f64::from_bits(value));
                        }
                    }
                    let top_field = ex.value_input(cx, ids!(ex_top));
                    if !top_field.borrow().is_some_and(|f| f.is_interacting()) {
                        set_value_input_label(cx, &top_field, edge_bevel_label(true, bk.top_chamfer));
                    }
                    let bot_field = ex.value_input(cx, ids!(ex_bottom));
                    if !bot_field.borrow().is_some_and(|f| f.is_interacting()) {
                        set_value_input_label(cx, &bot_field, edge_bevel_label(false, bk.bottom_chamfer));
                    }
                }
                let mb = v.widget(cx, ids!(model_ui.context.merge_bar));
                mb.set_visible(cx, tools.merge.is_some());
                if let Some(n) = tools.merge {
                    mb.label(cx, ids!(merge_count)).set_text(cx, &format!("{n} overlapping objects"));
                }
                let seam_b = v.widget(cx, ids!(model_ui.context.seam_bar));
                seam_b.set_visible(cx, tools.seam.is_some());
                if let Some((val_bits, chamfer, max_bits)) = tools.seam {
                    let val = f64::from_bits(val_bits);
                    let field = seam_b.value_input(cx, ids!(seam_val));
                    if let Some(mut f) = field.borrow_mut() {
                        f.min = 0.0;
                        f.max = f64::from_bits(max_bits);
                    }
                    if !field.borrow().is_some_and(|f| f.is_interacting()) {
                        field.set_value(cx, val);
                    }
                    seam_b.radio_button(cx, ids!(seam_round)).set_active(cx, !chamfer, Animate::No);
                    seam_b.radio_button(cx, ids!(seam_chamfer)).set_active(cx, chamfer, Animate::No);
                    seam_b.widget(cx, ids!(seam_reset)).set_visible(cx, val > 0.0);
                }
                let sp = v.widget(cx, ids!(model_ui.context.spline_bar));
                sp.set_visible(cx, tools.splines.is_some());
                if let Some((n, kind, can_close, any_proj, project_pick, project_conformal)) = tools.splines {
                    sp.widget(cx, ids!(sp_close_group)).set_visible(cx, can_close);
                    sp.widget(cx, ids!(sp_loft_group)).set_visible(cx, !any_proj);
                    sp.widget(cx, ids!(sp_wall_tip)).set_visible(cx, !any_proj);
                    sp.widget(cx, ids!(sp_curve_group)).set_visible(cx, !any_proj);
                    sp.widget(cx, ids!(sp_proj_group)).set_visible(cx, any_proj);
                    sp.button(cx, ids!(sp_project)).set_text(cx, if project_pick { "Pick 3D object…" } else { "Project" });
                    if any_proj {
                        sp.radio_button(cx, ids!(sp_proj_conformal)).set_active(cx, project_conformal, Animate::No);
                        sp.radio_button(cx, ids!(sp_proj_flat)).set_active(cx, !project_conformal, Animate::No);
                    }
                    let word = match kind {
                        1 => if n == 1 { "1 shape".to_string() } else { format!("{n} shapes") },
                        2 => if n == 1 { "1 region".to_string() } else { format!("{n} regions") },
                        3 => if n == 1 { "1 segment (closed)".to_string() } else { format!("{n} segments (closed)") },
                        4 => if n == 1 { "1 segment (open)".to_string() } else { format!("{n} segments (open)") },
                        5 => if n == 1 { "1 polyline".to_string() } else { format!("{n} polylines") },
                        _ => if n == 1 { "1 spline".to_string() } else { format!("{n} splines") },
                    };
                    sp.label(cx, ids!(spline_count)).set_text(cx, &word);
                    let field = sp.value_input(cx, ids!(sp_height));
                    if !field.borrow().is_some_and(|f| f.is_interacting()) {
                        field.set_value(cx, self.extrude_h);
                    }
                }
                let sk = v.widget(cx, ids!(model_ui.context.sketch_bar));
                sk.set_visible(cx, tools.sketch.is_some());
                if let Some((kind, sides, z, _, snap)) = tools.sketch {
                    sk.label(cx, ids!(sk_kind)).set_text(cx, kind.label());
                    sk.radio_button(cx, ids!(sk_snap)).set_active(cx, snap, Animate::No);
                    let show_corners = kind.has_corners();
                    sk.widget(cx, ids!(sk_sides_tip)).set_visible(cx, show_corners);
                    if show_corners {
                        let is_star = kind == SketchToolKind::Star;
                        sk.tip(cx, ids!(sk_sides_tip)).set_text(if is_star {
                            "How many points the star has (and any selected star)"
                        } else {
                            "How many corners the polygon has (and any selected polygon)"
                        });
                        let corners = sk.value_input(cx, ids!(sk_sides));
                        if let Some(mut f) = corners.borrow_mut() {
                            let want = if is_star { "Points" } else { "Corners" };
                            if f.label != want {
                                f.label = want.to_string();
                            }
                        }
                        if !corners.borrow().is_some_and(|f| f.is_interacting()) {
                            corners.set_value(cx, sides as f64);
                        }
                        corners.redraw(cx);
                    }
                    sk.widget(cx, ids!(sk_undo_tip)).set_visible(cx, kind.has_undo_point());
                    let field = sk.value_input(cx, ids!(sk_height));
                    if let Some(mut f) = field.borrow_mut() {
                        f.min = if modeling { -400.0 } else { 0.0 };
                    }
                    if !field.borrow().is_some_and(|f| f.is_interacting()) {
                        field.set_value(cx, f64::from_bits(z));
                    }
                    SketchMenu::sync_drawer_active(cx, v, kind);
                }
                let arrange = v.widget(cx, ids!(model_ui.context.arrange_bar));
                arrange.set_visible(cx, tools.arrange.is_some());
                v.radio_button(cx, ids!(arrange_all)).set_active(cx, tools.arrange.is_some(), Animate::No);
                if let Some(gap) = tools.arrange {
                    let field = arrange.value_input(cx, ids!(arrange_gap));
                    if !field.borrow().is_some_and(|f| f.is_interacting()) {
                        field.set_value(cx, f64::from_bits(gap));
                    }
                }
                let sb = v.widget(cx, ids!(model_ui.context.shape_bar));
                sb.set_visible(cx, tools.lay_flat.is_some());
                if let Some((lay_flat, filter)) = tools.lay_flat {
                    for (id, kind) in PICK_KINDS {
                        sb.radio_button(cx, id).set_active(cx, filter == kind, Animate::No);
                    }
                    for id in [ids!(s_cut_box), ids!(s_cut_cyl), ids!(s_cut_sphere), ids!(s_add_box), ids!(s_add_cyl), ids!(s_add_sphere), ids!(s_cut_bottom), ids!(s_cut_plane), ids!(s_split), ids!(s_place)] {
                        sb.radio_button(cx, id).set_active(cx, false, Animate::No);
                    }
                    sb.radio_button(cx, ids!(s_lay_flat)).set_active(cx, lay_flat, Animate::No);
                }
                let sb = v.widget(cx, ids!(model_ui.context.sculpt_bar));
                sb.set_visible(cx, sculpt_on);
                if let Some(op) = tools.sculpt {
                    for &(id, brush) in SCULPT_BRUSHES {
                        sb.radio_button(cx, id).set_active(cx, op == brush, Animate::No);
                    }
                }
                let fb = v.widget(cx, ids!(model_ui.context.force_bar));
                fb.set_visible(cx, tools.force.is_some());
                if let Some(selected) = tools.force {
                    for (id, kind) in FORCE_KINDS {
                        fb.radio_button(cx, id).set_active(cx, selected == kind, Animate::No);
                    }
                    fb.radio_button(cx, ids!(f_remove)).set_active(cx, false, Animate::No);
                }
            }

            let see_on = state.view.see.on && !matches!(mode, RenderMode::Slice | RenderMode::Force);
            let see_row = see_on && looks;
            if self.draw_keys.see_row != Some(see_row) {
                self.draw_keys.see_row = Some(see_row);
                v.view(cx, ids!(render_row.see_row)).set_visible(cx, see_row);
            }
            if see_on {
                for (path, value) in [(ids!(render_row.see_row.see_opacity), state.view.see.opacity), (ids!(render_row.see_row.see_glow), state.view.see.glow)] {
                    let slider = v.slider(cx, path);
                    if !slider.has_text_focus(cx) && (slider.value().unwrap_or(-1.0) - value as f64).abs() > 1e-4 {
                        slider.set_value(cx, value as f64);
                    }
                }
            }
            let selection = (state.plate.revision, state.scene_revision, state.scene_state.revision);
            let has_part = match self.draw_keys.has_part {
                Some((key, has_part)) if key == selection => has_part,
                _ => {
                    let has_part = active_part(state).is_some();
                    self.draw_keys.has_part = Some((selection, has_part));
                    has_part
                }
            };
            let key = (state.tool, state.ui.gizmo, state.ui.show_zones, p.overhangs, p.play.travel, p.play.show_model, design, mode, !state.scene_state.selection.set.is_empty(), state.plate.parts.len() > 1, has_part);
            if self.synced != Some(key) {
                self.synced = Some(key);
                let tv = v.view(cx, ids!(model_ui.left.tools));
                tv.redraw(cx);
                tv.tip(cx, ids!(section_tip)).set_text(&if sculpt_on { keymap::entry(Key::Section).action.into() } else { keymap::tooltip(Key::Section) });
                tv.widget(cx, ids!(t_shape)).set_visible(cx, design);
                // The area tools draw on the shown slice: where its trees stand, on its layers.
                tv.widget(cx, ids!(no_trees_tip)).set_visible(cx, design && mode == RenderMode::Slice);
                // (a print settings volume draws in the Normal view and the Sliced one alike)
                tv.widget(cx, ids!(settings_here_tip)).set_visible(cx, design);
                // a box goes on the picked part: none picked, the tool waits for one
                tv.widget(cx, ids!(t_settings_here)).set_disabled(cx, !has_part);
                tv.tip(cx, ids!(settings_here_tip)).set_text(if has_part { SETTINGS_HERE_TIP } else { SELECT_A_PART });
                // the render mode in its flyout's button
                let shown = match mode { RenderMode::Slice => "Sliced", RenderMode::Force => "Force", _ => "Normal" };
                v.widget(cx, ids!(render_row.render_mode.label)).set_text(cx, shown);
                let select = state.tool == Tool::Select;
                for (id, on) in [
                    (ids!(t_shape), select && state.ui.gizmo == GizmoMode::Shape),
                    (ids!(t_paint), select && state.ui.gizmo == GizmoMode::Paint),
                    (ids!(t_sculpt), select && state.ui.gizmo == GizmoMode::Sculpt),
                    (ids!(t_force), state.force_tool()),
                    (ids!(t_clip), state.tool == Tool::Section),
                    (ids!(t_measure), matches!(state.tool, Tool::Measure(_) | Tool::MeasureFit)),
                    (ids!(t_no_trees), state.tool == Tool::NoTrees),
                    (ids!(t_settings_here), state.tool == Tool::SettingsHere),
                    (ids!(t_sketch), state.tool == Tool::Sketch),
                ] {
                    tv.radio_button(cx, id).set_active(cx, on, Animate::No);
                }
            }
            // the line over the view that says a step shows, with the way back
            let step = state.steps.shown.filter(|_| lead).map(|i| (i, state.steps.chips.len()));
            if self.step_line != step {
                self.step_line = step;
                let line = v.view(cx, ids!(model_ui.bottom.step_shown));
                line.set_visible(cx, step.is_some());
                if let Some((i, of)) = step {
                    line.label(cx, ids!(step_shown_text)).set_text(cx, &format!("Step {} of {of} · the part still prints all {of} · Esc: back to the end", i + 1));
                    let rollback = line.widget(cx, ids!(step_rollback));
                    rollback.set_visible(cx, i + 1 < of);
                    if i + 1 < of {
                        crate::ui::print_settings::name_control(cx, &rollback, &format!("Roll back to step {} of {of}", i + 1), "button");
                    }
                }
            }
            let checking = p.streamed.as_ref().and_then(|s| s.checking());
            let print_key = (p.revision, state.plate.revision, plate_mode, slice, checking, lead);
            if self.print_revision != Some(print_key) {
                self.print_revision = Some(print_key);

                let has_job_card = crate::print::job_card::job_view(p, Cx::time_now()).is_some();
                v.view(cx, ids!(monitor_job)).set_visible(cx, lead && state.ui.in_mode(PlateMode::Monitor) && (has_job_card || !p.follow.jobs.is_empty()));
                v.widget(cx, ids!(monitor_job.card)).set_visible(cx, has_job_card);
                v.widget(cx, ids!(monitor_job.jobs)).set_visible(cx, true);
                // Monitor: the printer's job, followed or said.
                let job = p.follow.shown_printing().filter(|_| state.ui.in_mode(PlateMode::Monitor));
                let unknown = job.filter(|j| j.preview.is_none());
                let mon = v.view(cx, ids!(monitor_ui));
                mon.set_visible(cx, lead && unknown.is_some());
                if let Some(j) = unknown {
                    let name = j.name.as_deref().unwrap_or("a job");
                    mon.label(cx, ids!(unknown.unknown_title)).set_text(cx, &format!("The printer is printing {name}"));
                    mon.label(cx, ids!(unknown.unknown_why)).set_text(cx, j.unmatched.as_deref().unwrap_or(""));
                }

                if slice {
                    let sv = v.view(cx, ids!(slice_ui));
                    let showing = p.showing().cloned();
                    let has = showing.is_some();
                    sv.view(cx, ids!(bottom.bar_row.legend_gap)).set_visible(cx, design);
                    // the pad walks a slice's layers, or a resin printer's (its stack alone: no
                    // transport, no moves)
                    let resin_stack = p.resin_shown().is_some();
                    sv.view(cx, ids!(bottom)).set_visible(cx, has || resin_stack);
                    sv.view(cx, ids!(bottom.bar_row.bar.row.transport)).set_visible(cx, !resin_stack);
                    let bar = sv.view(cx, ids!(bottom.bar_row.bar));
                    let job_view = p.monitor_preview();
                    bar.view(cx, ids!(follow_row)).set_visible(cx, job_view.is_some());
                    bar.view(cx, ids!(job_box)).set_visible(cx, job.is_some_and(|j| j.preview.is_some()));
                    if let Some(pv) = job_view {
                        let back = bar.button(cx, ids!(follow_row.back_live));
                        back.set_visible(cx, p.following().is_none());
                        back.set_text(cx, if job.is_some() { "Back to live" } else { "Whole job" });
                        bar.label(cx, ids!(follow_row.follow_text)).set_text(cx, &crate::print::follow::view_text(p, pv));
                    }
                    let row = sv.view(cx, ids!(bottom.bar_row.bar.row));
                    row.view(cx, ids!(speed)).label(cx, ids!(label)).set_text(cx, &speed_label(p.play.speed));
                    // The print time ahead of its playing preview: no transport until the preview comes.
                    let playable = !p.making_preview();
                    row.button(cx, ids!(print_play)).set_visible(cx, playable && !p.play.playing);
                    row.button(cx, ids!(print_pause)).set_visible(cx, playable && p.play.playing);
                    row.button(cx, ids!(to_start)).set_visible(cx, playable);
                    row.button(cx, ids!(to_end)).set_visible(cx, playable);
                }
            }
            let playback = slice.then_some(PlaybackKey {
                revision: p.revision, held, resin, playing: p.play.playing,
                play_time: p.play.time, layer_hi: p.play.layer_hi,
                live: (held && p.follow.on).then_some(p.follow.live),
            });
            if self.draw_keys.playback != playback {
                self.draw_keys.playback = playback;
                if let Some(r) = playback.and_then(|_| p.resin_shown()) {
                    // a resin printer's stack: its layer and height (no time, nothing printing)
                    let top = p.play.layer_hi.min(r.count.saturating_sub(1));
                    let info = v.view(cx, ids!(slice_ui.bottom.bar_row.bar.info));
                    info.label(cx, ids!(layer_label)).set_text(cx, &format!("Layer {} / {}  ·  {:.2} mm", top + 1, r.count, r.top_of(top)));
                    info.label(cx, ids!(now)).set_text(cx, "");
                    self.layer_shown = None;
                    self.time_shown = None;
                } else if let Some(pv) = playback.and_then(|_| p.showing()) {
                    // Following a job: where the head is, also while the whole job shows.
                    let at = if p.following().is_some() { p.follow.live } else { p.play.time };
                    let time = (at.max(0.0).round() as u64, pv.total.max(0.0).round() as u64, p.making_preview());
                    if self.time_shown != Some(time) {
                        self.time_shown = Some(time);
                        let text = if time.2 { "Making the preview to play…".to_string() } else { format!("{} / {}", format_time(at), format_time(pv.total)) };
                        v.view(cx, ids!(slice_ui.bottom.bar_row.bar.row)).label(cx, ids!(time_label)).set_text(cx, &text);
                    }
                    let layer_inputs = (pv.id, p.play.time, p.play.layer_hi);
                    if self.draw_keys.layer != Some(layer_inputs) {
                        self.draw_keys.layer = Some(layer_inputs);
                        let top = shown_top_layer(p, pv);
                        let z = pv.layers.iter().find(|l| l.layer == top).map(|l| l.z).unwrap_or(0.0);
                        let max_layer = pv.max_layer();
                        let layer = (pv.id, top, max_layer, z);
                        if self.layer_shown != Some(layer) {
                            self.layer_shown = Some(layer);
                            v.view(cx, ids!(slice_ui.bottom.bar_row.bar.info)).label(cx, ids!(layer_label)).set_text(cx, &format!("Layer {} / {}  ·  {:.2} mm", top + 1, max_layer + 1, z));
                        }
                    }
                    let now_key = (p.revision, p.play.time);
                    if self.now_shown != Some(now_key) {
                        self.now_shown = Some(now_key);
                        let now = if p.play.time > 0.0 && p.play.time < pv.total {
                            let n = pv.timeline.now(p.play.time);
                            format!("{}  ·  filament {}  ·  {:.0} mm/s  ·  {}  ·  bed {} °C  ·  fan {} %", n.doing_text(), n.filament, n.speed, n.temps_text(), n.bed_temp, n.fan)
                        } else { String::new() };
                        v.view(cx, ids!(slice_ui.bottom.bar_row.bar.info)).label(cx, ids!(now)).set_text(cx, &now);
                    }
                }
            }
        }
        while self.view.draw_walk(cx, scope, walk).is_step() {}
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mechanics_hides_design_handles_and_releases_their_hit_targets() {
        use crate::params::{ParamHandle, ParamKind, ParamValue, ParamView, PartParamsView};
        use crate::ui::shell::tests::PartTest;

        let mut test = PartTest::new(|vm| {
            crate::ui::script_mod_kit(vm);
            crate::tools::script_mod(vm);
            let stage = FabStage::register_widget(vm);
            let template = script! {
                use mod.prelude.widgets_internal.*
                use mod.widgets.*
                let Stage = #(stage)
                Stage{width: Fill height: Fill
                    design_overlay := View{width: Fill height: Fill flow: Overlay
                        tool_overlay := FabToolOverlay{}
                        part_gizmo := FabPartGizmo{}
                        shape_handles := FabShapeHandles{}
                        test_cube := FabTestCube{}
                        force_editor := FabForceEditor{}
                    }
                }
            };
            let value = vm.eval(template);
            WidgetRef::script_from_value(vm, value)
        });
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        {
            let mut state = test.state.borrow_mut();
            state.ui.enter(Workspace::Design);
            state.plate.parts.push(PlatePart { object: "bracket".into(), element: Some(ElementId(0)), ..Default::default() });
            let copies = ParamView { key: "copies".into(), label: "Copies".into(), kind: ParamKind::Count,
                value: ParamValue::Num(2.0), min: 1., max: 3., declared: true,
                handle: Some(ParamHandle::Count { at: [0.; 3], axis: [1., 0., 0.] }), ..Default::default() };
            state.params.parts.push(std::sync::Arc::new(PartParamsView { object: "bracket".into(), params: vec![copies], ..Default::default() }));
            state.scene_state.select_only(ElementId(0));
            state.apply_core(&ShellAction::SetPlateMode(PlateMode::Mechanics));
        }
        let overlays = [ids!(design_overlay.part_gizmo), ids!(design_overlay.shape_handles),
            ids!(design_overlay.test_cube), ids!(design_overlay.force_editor)].map(|id| test.root.widget(&test.cx, id));
        let marks = test.root.widget(&test.cx, ids!(design_overlay.tool_overlay));
        assert!(overlays.iter().all(|w| !w.is_empty() && w.visible()), "each Design widget starts visible");
        test.draw();
        assert!(overlays.iter().all(|w| !w.visible()), "launching directly in Mechanics hides all four");
        assert!(!marks.is_empty() && marks.visible(), "joint check marks keep their overlay");

        test.state.borrow_mut().apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        test.draw();
        assert!(overlays.iter().all(WidgetRef::visible));
        let count = test.named("Copies more").id;
        // A hide followed by a show before the next draw must not revive the old hit map.
        for overlay in &overlays {
            overlay.set_visible(&mut test.cx, false);
            assert!(!overlay.visible());
            overlay.set_visible(&mut test.cx, true);
        }
        let mut parts = Vec::new();
        overlays[1].borrow::<crate::tools::handles::FabShapeHandles>().unwrap().semantics_parts(&test.cx, &mut parts);
        assert!(parts.is_empty(), "showing a hidden overlay cannot republish the previous frame's handles");
        test.draw();
        let (x, y) = test.named("Copies more").bounds.center();
        let press = Event::MouseDown(MouseDownEvent { abs: dvec2(x as f64, y as f64), button: MouseButton::PRIMARY,
            window_id: WindowId(1, 1), modifiers: Default::default(), time: 1., handled: Default::default() });
        let actions = test.cx.capture_actions(|cx| {
            overlays[1].handle_event(cx, &press, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        });
        let owner = press.pointer_claimed_area();
        assert!(!owner.is_empty() && actions.iter().any(|a| a.downcast_ref::<crate::params::ParamAction>().is_some()),
            "in Design the projected count handle takes this press");
        press.unhandle(&mut test.cx, &owner);
        test.state.borrow_mut().apply_core(&ShellAction::SetPlateMode(PlateMode::Mechanics));
        // A press can arrive after the mode switch, before the stage redraws and hides its children.
        let actions = test.cx.capture_actions(|cx| {
            for w in &overlays {
                w.handle_event(cx, &press, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            }
        });
        assert!(actions.is_empty() && press.pointer_claimed_area() == Area::Empty, "the old grip leaves the physics press alone");
        test.draw();
        assert!(overlays.iter().all(|w| !w.visible()) && marks.visible());
        assert!(test.tree.node(count).is_none(), "the Design handle left the semantic tree");
        test.state.borrow_mut().apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        test.draw();
        assert!(!test.named("Copies more").bounds.is_empty(), "returning to Design rebuilds its handles");
    }

    #[test]
    fn volume_pick_names_the_feature_and_part() {
        use crate::ui::code::FeatureRow;
        let mut state = AppState::default();
        state.plate.parts = ["part/body", "other/body"].iter().enumerate().map(|(i, object)| PlatePart {
            object: object.to_string(), element: Some(ElementId(i as u32)), ..Default::default()
        }).collect();
        state.scene_state.selection.active = Some(ElementId(0));
        state.source.instance = "part".into();
        state.source.features = ["Hole", "Slot"].map(|id| FeatureRow { id: id.into(), ..Default::default() }).into();
        state.source.selected = Some("Hole".into());
        let menu = volume_menu(&state);
        let row = |label| menu.iter().find(|row| row.label == label).expect("named volume shape was offered").id;
        let sphere = row("Sphere round Hole");
        let follows = row("Follows Hole");
        let (target, shape) = resolve_volume_pick(&state, sphere).expect("the original target still exists");
        assert_eq!((target.object.as_deref(), target.feature.as_deref(), shape), (Some("part/body"), Some("part/Hole"), "sphere"), "the shape acts on its named feature and active part");
        assert!(matches!(resolve_volume_pick(&state, follows), Some((_, "follows"))), "Follows remains distinct from the fixed shapes");

        state.source.selected = Some("Slot".into());
        assert!(resolve_volume_pick(&state, sphere).is_none(), "a stale shape cannot move to the newly selected feature");
        state.source.selected = Some("Hole".into());
        state.scene_state.selection.active = Some(ElementId(1));
        assert!(resolve_volume_pick(&state, follows).is_none(), "keeping the same feature cannot move the volume to a different part");
        state.scene_state.selection.active = Some(ElementId(0));
        state.source.features.remove(0);
        assert!(resolve_volume_pick(&state, sphere).is_none(), "a deleted feature refuses the pick even when its name is still selected");

        state.source.selected = None;
        let plain = volume_menu(&state).into_iter().find(|row| row.label == "Box").expect("the whole part offers a box").id;
        assert!(matches!(resolve_volume_pick(&state, plain), Some((target, "box")) if target.feature.is_none() && target.object.as_deref() == Some("part/body")), "a plain shape acts on the part selected at open");
        state.scene_state.selection.active = Some(ElementId(1));
        assert!(resolve_volume_pick(&state, plain).is_none(), "a plain shape also refuses a changed part");
    }

    #[test]
    fn part_sidebar_width_clamps_to_clear_slice_pad() {
        for (room, expected) in [(1000.0, 550.0), (680.0, 340.0), (624.0, 284.0)] {
            assert_eq!(part_sidebar_width(550.0, room), expected);
        }
    }

    #[test]
    fn sketch_tool_kind_maps_draft_options_and_icons() {
        let mut d = crate::tools::sketch::SketchDraft::default();
        assert_eq!(SketchToolKind::from_draft(&d, None), SketchToolKind::Spline);

        for (kind, svg, label, corners, undo) in [
            (SketchToolKind::Spline, "self://resources/icons/sketch.svg", "Spline", false, true),
            (SketchToolKind::Polyline, "self://resources/icons/polyline.svg", "Polyline", false, true),
            (SketchToolKind::Rect, "self://resources/icons/shape_rect.svg", "Rectangle", false, false),
            (SketchToolKind::Circle, "self://resources/icons/shape_circle.svg", "Circle", false, false),
            (SketchToolKind::Triangle, "self://resources/icons/shape_triangle.svg", "Triangle", false, false),
            (SketchToolKind::Polygon, "self://resources/icons/shape_polygon.svg", "Polygon", true, false),
            (SketchToolKind::Star, "self://resources/icons/shape_star.svg", "Star", true, false),
        ] {
            assert_eq!(kind.svg(), svg);
            assert_eq!(kind.label(), label);
            assert_eq!(kind.has_corners(), corners);
            assert_eq!(kind.has_undo_point(), undo);
        }

        // Triangle sets 3 sides; switching to Polygon resets default to 6; dialing Polygon down to 3 keeps Polygon.
        SketchToolKind::Triangle.apply_to_draft(&mut d, None);
        assert_eq!((d.shape, d.sides), (Some(ShapeKind::Polygon), 3));
        assert_eq!(SketchToolKind::from_draft(&d, Some(SketchToolKind::Triangle)), SketchToolKind::Triangle);

        SketchToolKind::Polygon.apply_to_draft(&mut d, Some(SketchToolKind::Triangle));
        assert_eq!((d.shape, d.sides), (Some(ShapeKind::Polygon), 6));
        d.sides = 3;
        assert_eq!(SketchToolKind::from_draft(&d, Some(SketchToolKind::Polygon)), SketchToolKind::Polygon);

        // Star defaults to 5 points when switched from Polygon, and preserves custom count when re-selected.
        SketchToolKind::Star.apply_to_draft(&mut d, Some(SketchToolKind::Polygon));
        assert_eq!((d.shape, d.sides), (Some(ShapeKind::Star), 5));
        d.sides = 7;
        SketchToolKind::Star.apply_to_draft(&mut d, Some(SketchToolKind::Star));
        assert_eq!(d.sides, 7);
    }

    #[test]
    fn sketch_toolbar_expands_picks_updates_icon_and_filters_context_bar() {
        use crate::ui::shell::tests::PartTest;

        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        {
            let mut state = test.state.borrow_mut();
            state.ui.enter(Workspace::Design);
            state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            state.apply_core(&ShellAction::SetTool(Tool::Select));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw();

        let tools = test.root.view(&test.cx, ids!(model_ui.left.tools));
        let drawer = tools.view(&test.cx, ids!(sketch_drawer));
        let sk_bar = test.root.widget(&test.cx, ids!(model_ui.context.sketch_bar));

        // Creation buttons moved out of the top contextual toolbar into the vertical sub-column.
        for kind in SketchToolKind::ALL {
            assert!(
                sk_bar.widget(&test.cx, kind.button_id()).is_empty(),
                "top sketch_bar must not contain creation button {:?}",
                kind
            );
            assert!(
                !drawer.widget(&test.cx, kind.button_id()).is_empty(),
                "vertical sketch_drawer must contain creation button {:?}",
                kind
            );
        }
        assert!(!drawer.visible(), "sketch sub-column starts collapsed");
        assert!(!sk_bar.visible(), "sketch_bar starts hidden in Select tool");

        // Helper to deliver a real primary click (MouseDown + MouseUp) at a point and route any
        // emitted actions back through FabStage (matching the real event loop) and AppState.
        let click_at = |test: &mut PartTest, pos: DVec2, time: f64| -> Vec<Tool> {
            let mut tools_set = Vec::new();
            let dispatch = |test: &mut PartTest, ev: &Event, tools_set: &mut Vec<Tool>| {
                let actions = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !actions.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(actions);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    for a in &follow {
                        if let Some(sa) = a.downcast_ref::<ShellAction>() {
                            if let ShellAction::SetTool(t) = sa {
                                tools_set.push(*t);
                            }
                            test.state.borrow_mut().apply_core(sa);
                        }
                    }
                }
            };
            let down = Event::MouseDown(MouseDownEvent {
                abs: pos,
                button: MouseButton::PRIMARY,
                window_id: WindowId(1, 1),
                modifiers: Default::default(),
                time,
                handled: Default::default(),
            });
            let up = Event::MouseUp(MouseUpEvent {
                abs: pos,
                button: MouseButton::PRIMARY,
                window_id: WindowId(1, 1),
                modifiers: Default::default(),
                time: time + 0.01,
            });
            dispatch(test, &down, &mut tools_set);
            dispatch(test, &up, &mut tools_set);
            tools_set
        };
        let click_radio = |test: &mut PartTest, host: &ViewRef, id: &[LiveId], time: f64| -> Vec<Tool> {
            let btn = host.radio_button(&test.cx, id);
            let rect = btn.area().rect(&test.cx);
            assert!(rect.size.x > 0.0 && rect.size.y > 0.0, "button must be laid out before click: {rect:?}");
            click_at(test, rect.pos + rect.size * 0.5, time)
        };

        // Helper to tick the drawer's NextFrame animation to completion and return sampled widths.
        let run_anim = |test: &mut PartTest, mut t: f64| -> (Vec<f64>, f64) {
            let mut widths = Vec::new();
            for _ in 0..30 {
                let frame = test.root.borrow::<FabStage>().unwrap().sketch_menu.frame;
                if frame == NextFrame::default() {
                    break;
                }
                t += 0.02;
                let mut set = std::collections::HashSet::new();
                set.insert(frame);
                let ev = Event::NextFrame(NextFrameEvent { set, time: t, frame: 1 });
                test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                let w = match test.root.view(&test.cx, ids!(model_ui.left.tools.sketch_drawer)).borrow().unwrap().walk.width {
                    Size::Fixed(v) => v,
                    other => panic!("expected fixed drawer width, got {other:?}"),
                };
                widths.push(w);
            }
            (widths, t)
        };

        // 1. Clicking Sketch enters Tool::Sketch and smoothly expands the 2nd vertical column.
        let emitted = click_radio(&mut test, &tools, ids!(t_sketch), 1.0);
        assert!(emitted.contains(&Tool::Sketch), "clicking Sketch enters Tool::Sketch: {emitted:?}");
        assert!(test.root.borrow::<FabStage>().unwrap().sketch_menu.open);
        let (open_widths, mut now) = run_anim(&mut test, 1.05);
        assert!(open_widths.len() >= 3, "expansion should animate across multiple frames: {open_widths:?}");
        assert!(open_widths.windows(2).all(|w| w[1] >= w[0]), "expansion widths must be monotonic: {open_widths:?}");
        let mid_w = open_widths[open_widths.len() / 2];
        assert!(
            mid_w > SKETCH_DRAWER_W * 0.75,
            "quartic ease-out should cover >75% of travel by midpoint (non-linear): mid={mid_w:.2} of {SKETCH_DRAWER_W}, widths={open_widths:?}"
        );
        assert_eq!(*open_widths.last().unwrap(), SKETCH_DRAWER_W);
        assert!(drawer.visible());
        test.draw();
        // Verify both columns are top-aligned and separated by a full-height 1px vertical ruler.
        let top_left = tools.radio_button(&test.cx, ids!(t_shape)).area().rect(&test.cx);
        let top_right = drawer.radio_button(&test.cx, ids!(sk_spline)).area().rect(&test.cx);
        let ruler = drawer.view(&test.cx, ids!(sketch_div)).area().rect(&test.cx);
        let rail_rect = tools.view(&test.cx, ids!(rail)).area().rect(&test.cx);
        assert!(
            (top_left.pos.y - top_right.pos.y).abs() < 0.5,
            "both toolbar columns must be top-aligned: left.y={} right.y={}",
            top_left.pos.y,
            top_right.pos.y
        );
        assert!(
            (ruler.size.x - 1.0).abs() < 0.1
                && ruler.pos.x >= top_left.pos.x + top_left.size.x
                && ruler.pos.x + ruler.size.x <= top_right.pos.x
                && ruler.size.y >= rail_rect.size.y - 10.0,
            "1px vertical ruler must sit between the two columns and span the toolbar height: ruler={ruler:?} left={top_left:?} right={top_right:?} rail={rail_rect:?}"
        );
        assert!(sk_bar.visible(), "top contextual sketch_bar appears in Sketch tool");
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Spline");
        assert!(sk_bar.widget(&test.cx, ids!(sk_undo_tip)).visible(), "Spline shows Undo point");
        assert!(!sk_bar.widget(&test.cx, ids!(sk_sides_tip)).visible(), "Spline hides Corners");

        // 2. Picking Circle closes the 2nd column smoothly, updates t_sketch icon, and shows Circle options only.
        now += 0.05;
        click_radio(&mut test, &drawer, ids!(sk_circle), now);
        assert!(!test.root.borrow::<FabStage>().unwrap().sketch_menu.open);
        assert_eq!(
            test.root.borrow::<FabStage>().unwrap().sketch_menu.icon_svg,
            Some("self://resources/icons/shape_circle.svg")
        );
        let (close_widths, t2) = run_anim(&mut test, now + 0.05);
        now = t2;
        assert!(close_widths.len() >= 3 && close_widths.windows(2).all(|w| w[1] <= w[0]));
        assert_eq!(*close_widths.last().unwrap(), 0.0);
        assert!(!drawer.visible(), "drawer hides once collapsed");
        test.draw();
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Circle");
        assert!(!sk_bar.widget(&test.cx, ids!(sk_sides_tip)).visible(), "Circle hides Corners");
        assert!(!sk_bar.widget(&test.cx, ids!(sk_undo_tip)).visible(), "Circle hides Undo point");

        // 3. Clicking t_sketch while in Sketch mode (drawer closed) reopens the drawer without leaving Sketch.
        now += 0.05;
        let emitted = click_radio(&mut test, &tools, ids!(t_sketch), now);
        assert!(emitted.is_empty(), "reopening the sub-column stays in Tool::Sketch: {emitted:?}");
        assert!(test.root.borrow::<FabStage>().unwrap().sketch_menu.open);
        assert!(tools.radio_button(&test.cx, ids!(t_sketch)).active(&test.cx), "t_sketch stays lit");
        let (_, t3) = run_anim(&mut test, now + 0.05);
        now = t3;
        test.draw();

        // 4. Picking Polygon updates icon, closes drawer, and shows Corners in the top bar.
        now += 0.05;
        click_radio(&mut test, &drawer, ids!(sk_polygon), now);
        assert_eq!(
            test.root.borrow::<FabStage>().unwrap().sketch_menu.icon_svg,
            Some("self://resources/icons/shape_polygon.svg")
        );
        let (_, t4) = run_anim(&mut test, now + 0.05);
        now = t4;
        test.draw();
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Polygon");
        assert!(sk_bar.widget(&test.cx, ids!(sk_sides_tip)).visible(), "Polygon shows Corners");
        assert_eq!(sk_bar.value_input(&test.cx, ids!(sk_sides)).borrow().unwrap().label, "Corners");
        assert!(!sk_bar.widget(&test.cx, ids!(sk_undo_tip)).visible(), "Polygon hides Undo point");

        // 5. Reopen and pick Star -> Points label; then pick Polyline -> Undo point visible, Points hidden.
        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_sketch), now);
        let (_, t5) = run_anim(&mut test, now + 0.05);
        now = t5;
        test.draw();
        now += 0.05;
        click_radio(&mut test, &drawer, ids!(sk_star), now);
        let (_, t6) = run_anim(&mut test, now + 0.05);
        now = t6;
        test.draw();
        assert_eq!(
            test.root.borrow::<FabStage>().unwrap().sketch_menu.icon_svg,
            Some("self://resources/icons/shape_star.svg")
        );
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Star");
        assert!(sk_bar.widget(&test.cx, ids!(sk_sides_tip)).visible(), "Star shows Points");
        assert_eq!(sk_bar.value_input(&test.cx, ids!(sk_sides)).borrow().unwrap().label, "Points");

        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_sketch), now);
        let (_, t7) = run_anim(&mut test, now + 0.05);
        now = t7;
        test.draw();
        now += 0.05;
        click_radio(&mut test, &drawer, ids!(sk_poly), now);
        let (_, t8) = run_anim(&mut test, now + 0.05);
        now = t8;
        test.draw();
        assert_eq!(
            test.root.borrow::<FabStage>().unwrap().sketch_menu.icon_svg,
            Some("self://resources/icons/polyline.svg")
        );
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Polyline");
        assert!(!sk_bar.widget(&test.cx, ids!(sk_sides_tip)).visible(), "Polyline hides Corners");
        assert!(sk_bar.widget(&test.cx, ids!(sk_undo_tip)).visible(), "Polyline shows Undo point");

        // 6. Reopen and click outside the toolbar -> closes drawer while keeping Sketch active.
        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_sketch), now);
        let (_, t9) = run_anim(&mut test, now + 0.05);
        now = t9;
        test.draw();
        assert!(test.root.borrow::<FabStage>().unwrap().sketch_menu.open);
        click_at(&mut test, dvec2(400.0, 300.0), now + 0.05);
        assert!(!test.root.borrow::<FabStage>().unwrap().sketch_menu.open, "outside press closes drawer");
        let (_, t10) = run_anim(&mut test, now + 0.1);
        now = t10;
        test.draw();
        assert!(!drawer.visible());
        assert_eq!(test.state.borrow().tool, Tool::Sketch);

        // 7. Reopen and click t_sketch again while open -> closes drawer and exits Tool::Sketch,
        // while keeping the active Polyline icon on the Sketch button.
        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_sketch), now);
        let (_, t11) = run_anim(&mut test, now + 0.05);
        test.draw();
        let emitted = click_radio(&mut test, &tools, ids!(t_sketch), t11 + 0.05);
        assert!(emitted.contains(&Tool::Select), "clicking Sketch while open exits Tool::Sketch: {emitted:?}");
        let (_, _) = run_anim(&mut test, t11 + 0.1);
        test.draw();
        assert!(!drawer.visible());
        assert!(!sk_bar.visible());
        assert_eq!(
            test.root.borrow::<FabStage>().unwrap().sketch_menu.icon_svg,
            Some("self://resources/icons/polyline.svg")
        );
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
    }

    #[test]
    fn extrusion_bevel_bar_uses_contextual_bevel_and_chamfer_labels_without_toggle_buttons() {
        use crate::ui::shell::tests::PartTest;
        assert_eq!(edge_bevel_label(true, false), "Top bevel");
        assert_eq!(edge_bevel_label(true, true), "Top chamfer");
        assert_eq!(edge_bevel_label(false, false), "Bottom bevel");
        assert_eq!(edge_bevel_label(false, true), "Bottom chamfer");
        assert_eq!(signed_edge_bevel(2.5, false), (2.5, false));
        assert_eq!(signed_edge_bevel(-2.5, false), (2.5, true));
        assert_eq!(signed_edge_bevel(3.0, true), (3.0, true));
        assert_eq!(signed_edge_bevel(-3.0, true), (3.0, false));

        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.plate.sketches.push(SketchSpline {
                instance: "sketch1".into(),
                name: "spline1".into(),
                z: 0.0,
                points: vec![[80.0, 80.0], [120.0, 80.0], [120.0, 120.0], [80.0, 120.0]],
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                plane: None,
                project: None,
            });
            s.plate.sketch_solids.push((
                "sketch1".into(),
                "extrude1".into(),
                SketchMake::Extrude {
                    of: "spline1".into(),
                    height: 30.0,
                    top: 1.3,
                    bottom: 0.0,
                    top_chamfer: false,
                    bottom_chamfer: true,
                    taper: 1.0,
                    twist: 0.0,
                },
            ));
            s.plate.parts.push(PlatePart {
                element: Some(ElementId(7)),
                object: "sketch1/extrude1".into(),
                script: "sketch1".into(),
                name: "extrude1".into(),
                ..Default::default()
            });
            s.scene_state.select_only(ElementId(7));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw();

        let ex = test.root.widget(&test.cx, ids!(model_ui.context.bevel_bar));
        assert!(ex.visible());
        assert!(ex.widget(&test.cx, ids!(ex_top_round)).is_empty(), "Round button removed");
        assert!(ex.widget(&test.cx, ids!(ex_top_chamfer)).is_empty(), "Chamfer button removed");
        assert!(ex.widget(&test.cx, ids!(ex_bottom_round)).is_empty(), "Bottom Round button removed");
        assert!(ex.widget(&test.cx, ids!(ex_bottom_chamfer)).is_empty(), "Bottom Chamfer button removed");
        assert_eq!(ex.value_input(&test.cx, ids!(ex_top)).label(), "Top bevel");
        assert_eq!(ex.value_input(&test.cx, ids!(ex_bottom)).label(), "Bottom chamfer");

        // Flip top to chamfer and bottom to bevel -> labels update immediately on redraw.
        {
            let mut s = test.state.borrow_mut();
            if let SketchMake::Extrude { top_chamfer, bottom_chamfer, .. } = &mut s.plate.sketch_solids[0].2 {
                *top_chamfer = true;
                *bottom_chamfer = false;
            }
        }
        test.draw();
        assert_eq!(ex.value_input(&test.cx, ids!(ex_top)).label(), "Top chamfer");
        assert_eq!(ex.value_input(&test.cx, ids!(ex_bottom)).label(), "Bottom bevel");
    }

    #[test]
    fn spline_bar_shows_projection_controls_and_emits_project_extrude() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.plate.sketches.push(SketchSpline {
                instance: "sketch1".into(),
                name: "spline1".into(),
                z: 50.0,
                points: vec![[90.0, 90.0], [110.0, 90.0], [110.0, 110.0], [90.0, 110.0]],
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                plane: None,
                project: None,
            });
            s.plate.parts.push(PlatePart {
                element: Some(ElementId(5)),
                object: "sphere1/ball".into(),
                script: "sphere1".into(),
                name: "ball".into(),
                ..Default::default()
            });
        }
        crate::tools::sketch::edit(&mut test.cx, |d| {
            d.selected = vec![("sketch1".into(), "spline1".into())];
            d.fills = vec![("sketch1".into(), "spline1".into())];
        });
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw();

        let sp = test.root.widget(&test.cx, ids!(model_ui.context.spline_bar));
        assert!(sp.visible(), "spline_bar visible for selected spline");
        assert!(sp.button(&test.cx, ids!(sp_project)).visible(), "Project button visible");
        assert!(!sp.widget(&test.cx, ids!(sp_proj_group)).visible(), "Conformal/Flat/Unproject hidden before projection");

        // Attach a projection onto sphere1/ball -> conformal/flat/unproject controls appear!
        {
            let mut s = test.state.borrow_mut();
            s.plate.sketches[0].project = Some(crate::api::SketchProject {
                target: "sphere1/ball".into(),
                dir: [0.0, 0.0, -1.0],
            });
        }
        test.draw();
        assert!(sp.widget(&test.cx, ids!(sp_proj_group)).visible(), "projection controls visible once projected");
        assert!(sp.radio_button(&test.cx, ids!(sp_proj_conformal)).active(&test.cx), "Conformal active by default");
        assert!(!sp.radio_button(&test.cx, ids!(sp_proj_flat)).active(&test.cx));

        let click_rect = |test: &mut PartTest, rect: Rect, t: f64| -> Vec<PartAction> {
            assert!(rect.size.x > 0.0 && rect.size.y > 0.0, "widget must be laid out before click: {rect:?}");
            let mut emitted = Vec::new();
            let pos = rect.pos + rect.size * 0.5;
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: KeyModifiers::default(), handled: Default::default(), time: t }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: KeyModifiers::default(), time: t + 0.01 }),
            ] {
                let actions = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                for a in &actions {
                    if let Some(pa) = a.downcast_ref::<PartAction>() {
                        emitted.push(pa.clone());
                    }
                }
                if !actions.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(actions);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    for a in &follow {
                        if let Some(pa) = a.downcast_ref::<PartAction>() {
                            emitted.push(pa.clone());
                        }
                    }
                }
            }
            emitted
        };

        // Switch to Flat cap and click Extrude -> emits SketchProjectExtrude { conformal: false }.
        let flat_rect = sp.radio_button(&test.cx, ids!(sp_proj_flat)).area().rect(&test.cx);
        click_rect(&mut test, flat_rect, 1.0);
        test.draw();
        assert!(sp.radio_button(&test.cx, ids!(sp_proj_flat)).active(&test.cx));

        // Clicking Unproject while the projected spline is selected emits SketchUnproject.
        let un_rect = sp.button(&test.cx, ids!(sp_unproject)).area().rect(&test.cx);
        let un_actions = click_rect(&mut test, un_rect, 1.1);
        assert!(
            un_actions.iter().any(|a| matches!(a, PartAction::SketchUnproject { instance, splines } if instance == "sketch1" && splines == &["spline1"])),
            "Unproject emits SketchUnproject: {un_actions:?}"
        );

        // Clicking Extrude emits SketchProjectExtrude { conformal: false }.
        let ex_rect = sp.button(&test.cx, ids!(sp_extrude)).area().rect(&test.cx);
        let actions = click_rect(&mut test, ex_rect, 1.2);
        assert!(
            actions.iter().any(|a| matches!(a, PartAction::SketchProjectExtrude { target, conformal: false, .. } if target == "sphere1/ball")),
            "Extrude on projected spline emits SketchProjectExtrude(conformal: false): {actions:?}"
        );
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
    }

    #[test]
    fn primitive_toolbar_submenu_expands_adds_primitives_and_switches_with_sketch() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw();

        let tools = test.root.view(&test.cx, ids!(model_ui.left.tools));
        let drawer = tools.view(&test.cx, ids!(sketch_drawer));
        let prim_col = drawer.view(&test.cx, ids!(prim_col));
        let sketch_col = drawer.view(&test.cx, ids!(sketch_col));

        for kind in PrimitiveKind::ALL {
            assert!(
                !prim_col.widget(&test.cx, kind.button_id()).is_empty(),
                "3D primitives submenu must contain button {:?}",
                kind
            );
        }
        assert!(!drawer.visible(), "2nd column starts collapsed");

        let click_at = |test: &mut PartTest, pos: DVec2, time: f64| -> (Vec<PartAction>, Vec<Tool>) {
            let mut parts_added = Vec::new();
            let mut tools_set = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: time + 0.01 }),
            ] {
                let actions = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !actions.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(actions);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    for a in &follow {
                        if let Some(pa) = a.downcast_ref::<PartAction>() {
                            parts_added.push(pa.clone());
                        }
                        if let Some(sa) = a.downcast_ref::<ShellAction>() {
                            if let ShellAction::SetTool(t) = sa {
                                tools_set.push(*t);
                            }
                            test.state.borrow_mut().apply_core(sa);
                        }
                    }
                }
            }
            (parts_added, tools_set)
        };
        let click_radio = |test: &mut PartTest, host: &ViewRef, id: &[LiveId], time: f64| -> (Vec<PartAction>, Vec<Tool>) {
            let rect = host.radio_button(&test.cx, id).area().rect(&test.cx);
            assert!(rect.size.x > 0.0 && rect.size.y > 0.0, "button laid out before click: {rect:?}");
            click_at(test, rect.pos + rect.size * 0.5, time)
        };
        let run_anim = |test: &mut PartTest, mut t: f64| -> (Vec<f64>, f64) {
            let mut widths = Vec::new();
            for _ in 0..30 {
                let frame = test.root.borrow::<FabStage>().unwrap().sketch_menu.frame;
                if frame == NextFrame::default() {
                    break;
                }
                t += 0.02;
                let mut set = std::collections::HashSet::new();
                set.insert(frame);
                let ev = Event::NextFrame(NextFrameEvent { set, time: t, frame: 1 });
                test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                let w = match test.root.view(&test.cx, ids!(model_ui.left.tools.sketch_drawer)).borrow().unwrap().walk.width {
                    Size::Fixed(v) => v,
                    other => panic!("expected fixed drawer width, got {other:?}"),
                };
                widths.push(w);
            }
            (widths, t)
        };

        // 1. Clicking t_prim smoothly expands the 2nd column showing prim_col (top-aligned with 1px vertical ruler).
        click_radio(&mut test, &tools, ids!(t_prim), 1.0);
        {
            let st = test.root.borrow::<FabStage>().unwrap();
            assert!(st.sketch_menu.open && st.sketch_menu.drawer == ToolbarDrawer::Primitive);
        }
        let (open_w, mut now) = run_anim(&mut test, 1.05);
        assert!(open_w.len() >= 3 && open_w[open_w.len() / 2] > SKETCH_DRAWER_W * 0.75);
        assert_eq!(*open_w.last().unwrap(), SKETCH_DRAWER_W);
        test.draw();
        assert!(drawer.visible() && prim_col.visible() && !sketch_col.visible());
        assert!(tools.radio_button(&test.cx, ids!(t_prim)).active(&test.cx));
        let top_left = tools.radio_button(&test.cx, ids!(t_shape)).area().rect(&test.cx);
        let top_right = prim_col.radio_button(&test.cx, ids!(pr_box)).area().rect(&test.cx);
        assert!((top_left.pos.y - top_right.pos.y).abs() < 0.5, "primitives submenu top-aligned with rail");

        // 2. Picking Sphere emits PartAction::Add { shape: "sphere" }, updates t_prim icon, and collapses smoothly.
        now += 0.05;
        let (parts_added, _) = click_radio(&mut test, &prim_col, ids!(pr_sphere), now);
        assert!(
            parts_added.iter().any(|a| matches!(a, PartAction::Add { shape } if shape == "sphere")),
            "picking Sphere emits PartAction::Add(sphere): {parts_added:?}"
        );
        assert_eq!(
            test.root.borrow::<FabStage>().unwrap().sketch_menu.prim_icon_svg,
            Some("self://resources/icons/prim_sphere.svg")
        );
        let (_, t2) = run_anim(&mut test, now + 0.05);
        now = t2;
        test.draw();
        assert!(!drawer.visible() && !tools.radio_button(&test.cx, ids!(t_prim)).active(&test.cx));

        // 3. Open 3D Primitives again, then click Sketch -> swaps 2nd column cleanly to sketch_col!
        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_prim), now);
        let (_, t3) = run_anim(&mut test, now + 0.05);
        now = t3;
        test.draw();
        assert!(prim_col.visible() && !sketch_col.visible());

        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_sketch), now);
        test.draw();
        assert!(drawer.visible() && sketch_col.visible() && !prim_col.visible());
        assert!(!tools.radio_button(&test.cx, ids!(t_prim)).active(&test.cx));

        // 4. Switch back from Sketch to 3D Primitives, pick Torus -> emits Add("torus") & exits Sketch to Select.
        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_prim), now);
        test.draw();
        assert!(prim_col.visible() && !sketch_col.visible());
        now += 0.05;
        let (torus_added, tools_set) = click_radio(&mut test, &prim_col, ids!(pr_torus), now);
        assert!(torus_added.iter().any(|a| matches!(a, PartAction::Add { shape } if shape == "torus")));
        assert!(tools_set.contains(&Tool::Select), "adding a 3D primitive exits Sketch back to Select");
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
    }
}
