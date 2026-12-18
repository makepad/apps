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
//! arrange, clip, measure) at the left, the view cube at the bottom left, the part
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
    (ids!(s_spraypaint), StrokeOp::Spraypaint { slot: 0 }),
    (ids!(s_grab), StrokeOp::Grab),
    (ids!(s_surface_follow), StrokeOp::SurfaceFollow),
];
/// The sculpt bar's clay pitches (mm): `makepad_csg_sdf::clay::CLAY_PITCHES_MM`.
const SCULPT_PITCHES: &[(&[LiveId], f32)] = &[(ids!(s_pitch_01), 0.10), (ids!(s_pitch_02), 0.20), (ids!(s_pitch_04), 0.40), (ids!(s_pitch_08), 0.80)];
/// The sculpt bar's finishes, `[roughness, metallic]` (`None`: the part's own).
const SCULPT_FINISHES: &[(&[LiveId], Option<[f32; 2]>)] = &[
    (ids!(s_finish_default), None),
    (ids!(s_finish_matte), Some([0.85, 0.0])),
    (ids!(s_finish_gloss), Some([0.12, 0.0])),
    (ids!(s_finish_metallic), Some([0.22, 0.85])),
];

/// Light the sculpt bar's pitch and finish as picked.
fn select_sculpt_style(cx: &mut Cx, bar: &WidgetRef, pitch: f32, finish: Option<[f32; 2]>) {
    for &(id, p) in SCULPT_PITCHES {
        bar.radio_button(cx, id).set_active(cx, p == pitch, Animate::No);
    }
    for &(id, f) in SCULPT_FINISHES {
        bar.radio_button(cx, id).set_active(cx, f == finish, Animate::No);
    }
}

fn select_sculpt_brush(cx: &mut Cx, bar: &WidgetRef, op: StrokeOp) {
    for &(id, brush) in SCULPT_BRUSHES {
        bar.radio_button(cx, id).set_active(cx, std::mem::discriminant(&op) == std::mem::discriminant(&brush), Animate::No);
    }
}

const CONTEXT_MENU: LiveId = live_id!(fab_stage_context);
const POSE_JOINTS_MENU: LiveId = live_id!(fab_pose_joints);
const TEXT_FONT_MENU: LiveId = live_id!(fab_text_font);
const TEXT_CUT_MENU: LiveId = live_id!(fab_text_cut);

fn truncate_toolbar_label(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}
/// The navigation gizmo's bottom inset in the viewport's bottom-left corner.
const NAV_BOTTOM: f64 = 8.0;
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

/// The selected open Lathe: the one selected spline's Lathe when any spline is selected, else the
/// picked 3D Lathe part's (matches `tools::sketch::lathe_target`).
fn selected_lathe(state: &AppState) -> Option<(String, String, SketchMake)> {
    let draft = crate::tools::sketch::draft();
    let (s, name, make) = crate::tools::sketch::lathe_target(state, &draft)?;
    Some((s.instance, name, make))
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
                .filter(|(_, m)| matches!(m, SketchMake::Extrude { .. } | SketchMake::Loft { wall: None, .. }))
                .map(|(name, make)| (s.instance.clone(), name, make)),
            _ => None,
        };
    }
    let (s, name, make) = crate::tools::sketch::selected_part_extrusion(state)?;
    matches!(
        make,
        SketchMake::Extrude { .. } | SketchMake::ExtrudeRegion { .. } | SketchMake::Loft { wall: None, .. }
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

fn set_value_input_step_precision(cx: &mut Cx, field: &ValueInputRef, step: f64, precision: f64) {
    if let Some(mut inner) = field.borrow_mut() {
        if (inner.step - step).abs() > 1e-9 || (inner.precision - precision).abs() > 1e-9 {
            inner.step = step;
            inner.precision = precision;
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
/// Geometry and timing for the separate floating sub-toolbars (Sketch, 3D Primitives, Images)
/// that slide smoothly out to the right of the main vertical toolbar (`tools`).
const SUB_CARD_W: f64 = 38.0;
const SUB_GAP: f64 = 8.0;
const SUB_SHADOW_PAD: f64 = 14.0;
const SUB_HOST_W: f64 = SUB_GAP + SUB_CARD_W + SUB_SHADOW_PAD;
const SUB_CLOSED_X: f64 = -SUB_CARD_W;
const SUB_OPEN_X: f64 = SUB_GAP;
const SUB_OPEN_S: f64 = 0.24;
const SUB_CLOSE_S: f64 = 0.18;

/// Fast-launch, silky-settle quartic ease-out curve (`1 - (1 - t)^4`).
fn sketch_drawer_ease(t: f64) -> f64 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u * u
}

fn prim_button_id(kind: PrimitiveKind) -> Option<&'static [LiveId]> {
    match kind {
        PrimitiveKind::Box => Some(ids!(pr_box)),
        PrimitiveKind::Cylinder => Some(ids!(pr_cylinder)),
        PrimitiveKind::Sphere => Some(ids!(pr_sphere)),
        PrimitiveKind::Cone => Some(ids!(pr_cone)),
        PrimitiveKind::Torus => Some(ids!(pr_torus)),
        PrimitiveKind::Loft | PrimitiveKind::Sweep | PrimitiveKind::Revolve => None,
    }
}

/// Which floating sub-toolbar is open to the right of the main vertical toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ToolbarDrawer {
    #[default]
    Line,
    Sketch,
    Primitive,
    Image,
}

impl ToolbarDrawer {
    const ALL: [Self; 4] = [Self::Line, Self::Sketch, Self::Primitive, Self::Image];

    fn idx(self) -> usize {
        match self {
            Self::Line => 0,
            Self::Sketch => 1,
            Self::Primitive => 2,
            Self::Image => 3,
        }
    }

    fn widget_id(self) -> &'static [LiveId] {
        match self {
            Self::Line => ids!(line_sub),
            Self::Sketch => ids!(sketch_sub),
            Self::Primitive => ids!(prim_sub),
            Self::Image => ids!(image_sub),
        }
    }

    fn rail_button_id(self) -> &'static [LiveId] {
        match self {
            Self::Line => ids!(t_line),
            Self::Sketch => ids!(t_sketch),
            Self::Primitive => ids!(t_prim),
            Self::Image => ids!(t_image),
        }
    }

    fn default_top(self) -> f64 {
        match self {
            Self::Line => 0.0,
            Self::Sketch => 33.0,
            Self::Primitive => 99.0,
            Self::Image => 132.0,
        }
    }
}

/// Which image-to-part action lives inside the Images 2nd column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImageToolKind {
    ColourPicture,
    FromImage,
}

impl ImageToolKind {
    const ALL: [Self; 2] = [Self::ColourPicture, Self::FromImage];

    fn button_id(self) -> &'static [LiveId] {
        match self {
            Self::ColourPicture => ids!(img_colour),
            Self::FromImage => ids!(img_from_image),
        }
    }

    fn action(self) -> ShellAction {
        match self {
            Self::ColourPicture => ShellAction::ColourPictureDialog,
            Self::FromImage => ShellAction::ImageToPartDialog,
        }
    }
}

/// Which sketch object type is currently selected to create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SketchToolKind {
    Spline,
    Polyline,
    Arc,
    Spiral,
    Rect,
    Circle,
    Triangle,
    Polygon,
    Star,
    Text,
}

impl SketchToolKind {
    #[cfg(test)]
    const ALL: [Self; 10] = [
        Self::Spline,
        Self::Polyline,
        Self::Arc,
        Self::Spiral,
        Self::Rect,
        Self::Circle,
        Self::Triangle,
        Self::Polygon,
        Self::Star,
        Self::Text,
    ];

    const LINE_ALL: [Self; 2] = [Self::Polyline, Self::Spline];

    const SHAPE_ALL: [Self; 7] = [
        Self::Rect,
        Self::Circle,
        Self::Triangle,
        Self::Polygon,
        Self::Star,
        Self::Arc,
        Self::Spiral,
    ];

    fn is_line(self) -> bool {
        matches!(self, Self::Polyline | Self::Spline)
    }

    fn is_shape(self) -> bool {
        matches!(
            self,
            Self::Arc | Self::Spiral | Self::Rect | Self::Circle | Self::Triangle | Self::Polygon | Self::Star
        )
    }

    fn from_draft(d: &crate::tools::sketch::SketchDraft, remembered: Option<Self>) -> Self {
        if d.text_mode {
            return Self::Text;
        }
        match d.shape {
            None => if d.smooth { Self::Spline } else { Self::Polyline },
            Some(ShapeKind::Arc) => Self::Arc,
            Some(ShapeKind::Spiral) => Self::Spiral,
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
            Self::Arc => "self://resources/icons/shape_arc.svg",
            Self::Spiral => "self://resources/icons/shape_spiral.svg",
            Self::Rect => "self://resources/icons/shape_rect.svg",
            Self::Circle => "self://resources/icons/shape_circle.svg",
            Self::Triangle => "self://resources/icons/shape_triangle.svg",
            Self::Polygon => "self://resources/icons/shape_polygon.svg",
            Self::Star => "self://resources/icons/shape_star.svg",
            Self::Text => "self://resources/icons/shape_text.svg",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Spline => "Spline",
            Self::Polyline => "Polyline",
            Self::Arc => "Arc",
            Self::Spiral => "Spiral",
            Self::Rect => "Rectangle",
            Self::Circle => "Circle",
            Self::Triangle => "Triangle",
            Self::Polygon => "Polygon",
            Self::Star => "Star",
            Self::Text => "Text",
        }
    }

    fn has_corners(self) -> bool {
        matches!(self, Self::Polygon | Self::Star)
    }

    fn has_undo_point(self) -> bool {
        matches!(self, Self::Spline | Self::Polyline | Self::Arc)
    }

    fn button_id(self) -> &'static [LiveId] {
        match self {
            Self::Spline => ids!(sk_spline),
            Self::Polyline => ids!(sk_poly),
            Self::Arc => ids!(sk_arc),
            Self::Spiral => ids!(sk_spiral),
            Self::Rect => ids!(sk_rect),
            Self::Circle => ids!(sk_circle),
            Self::Triangle => ids!(sk_triangle),
            Self::Polygon => ids!(sk_polygon),
            Self::Star => ids!(sk_star),
            Self::Text => ids!(sk_text),
        }
    }

    fn apply_to_draft(self, d: &mut crate::tools::sketch::SketchDraft, prev: Option<Self>) {
        crate::tools::sketch::clear_shape_progress(d);
        d.text_mode = false;
        match self {
            Self::Spline => {
                d.smooth = true;
                d.shape = None;
            }
            Self::Polyline => {
                d.smooth = false;
                d.shape = None;
            }
            Self::Arc => {
                d.shape = Some(ShapeKind::Arc);
                d.points.clear();
            }
            Self::Spiral => {
                d.shape = Some(ShapeKind::Spiral);
                d.points.clear();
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
            Self::Text => {
                d.shape = None;
                d.text_mode = true;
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
    // A floating card of the chosen tool's contextual options: as wide as its controls while they
    // fit between the left tool rail and right sidebar, wrapping cleanly onto extra rows otherwise.
    let ToolRow = Float{
        width: Fit{max: FitBound.Rel{base: Base.Parent factor: 1.0}}
        height: Fit
        flow: Flow.Right{wrap: true row_align: RowAlign.Center}
        wrap_spacing: 4
        align: Align{x: 0.0 y: 0.5}
        cursor: MouseCursor.Default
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
    // Compact icon button for horizontal contextual bars (matching theme.prop_row_height / 24 px).
    let BarIconBtn = mod.widgets.FabIconButton{
        width: 26
        height: 24
        padding: Inset{left: 5 right: 5 top: 4 bottom: 4}
        icon_walk: Walk{width: fab.icon_size height: fab.icon_size}
    }
    let BarIconBtnAccent = BarIconBtn{
        draw_bg +: {
            color: fab.color_accent
            color_hover: fab.color_accent_hover
            color_down: fab.color_accent_down
            color_focus: fab.color_accent
        }
        draw_icon +: {
            color: fab.color_text_on_accent
            color_hover: fab.color_text_on_accent
            color_down: fab.color_text_on_accent
            color_focus: fab.color_text_on_accent
        }
    }
    // Icon-only segment pill inside a FabButtonGroup (sketch creation modes):
    // 16 px glyph in a 24×18 well, centred via padding (DrawSvg is DrawVector, never turtle-aligned).
    let ModeIconTab = mod.widgets.FabSegmentTab{
        width: 24
        height: theme.prop_row_height
        align: Align{x: 0.0 y: 0.0}
        padding: Inset{left: 4 right: 4 top: 1 bottom: 1}
        text: ""
        label_walk: Walk{ width: 0 height: 0 margin: Inset{left: 0 right: 0 top: 0 bottom: 0} }
        icon_walk: Walk{ width: fab.icon_size height: fab.icon_size }
    }
    // A choice of the sculpt bar's pitch and finish rows.
    let SculptSeg = mod.widgets.FabSegmentTab{ height: 22 padding: Inset{left: 7 right: 7 top: 0 bottom: 0} }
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
            color_focus: fab.color_toggle_label_hover
            color_active: fab.color_toggle_ink_active
            text_style: theme.font_regular{font_size: fab.font_size_small}
        }
    }
    // A foldable accordion section in View options' flyout: rounded header bar with disclosure
    // chevron and no drag grip; vertical padding lives on its inner grid so folded sections
    // take only the header height without a first-frame flash.
    let OptionSection = PropSection{
        grip: false
        margin: Inset{}
        header +: {hdr +: {
            margin: Inset{}
            padding: Inset{left: theme.prop_label_gap right: theme.prop_pad}
            draw_bg +: {
                color: fab.color_section
                color_hover: fab.color_menu_row_hover
                radius: fab.radius
            }
        }}
        body +: {
            spacing: 0
            padding: Inset{}
        }
    }
    let OptionSeg = mod.widgets.FabSegmentTab{
        height: 20
        independent: true
        padding: Inset{left: 5 right: 5 top: 0 bottom: 0}
        draw_bg +: { color_active: fab.color_button_active }
        draw_text +: {
            color_active: fab.color_text_on_accent
            text_style: theme.font_regular{font_size: fab.font_size_small}
        }
    }
    let OptionRow = View{
        width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 6
        padding: Inset{left: 2 right: 2}
    }
    let OptionFieldLabel = mod.widgets.FabLabelSmall{
        width: 64 height: Fit
    }
    let OptionSlider = mod.widgets.Slider{
        width: Fill height: 18 text: ""
        margin: Inset{}
    }
    // Live GPU-shaded 3D sphere swatch for View options' MATCAP section (5 per row = 268 px,
    // matching the 3-column OptionTile grid's exact width).
    let MatcapSwatch = mod.widgets.FabIconCheck{
        width: 52 height: 54
        flow: Down align: Align{x: 0.5 y: 1.0}
        padding: Inset{left: 2 right: 2 top: 4 bottom: 4}
        icon_walk: Walk{width: 0 height: 0}
        label_walk: Walk{width: Fit height: Fit}
        draw_bg +: {
            matcap_kind: uniform(0.0)
            pixel: fn() -> vec4f {
                let p = self.pos * self.rect_size
                let sdf = Sdf2d.viewport(p)
                sdf.box(1.0, 1.0, self.rect_size.x - 2.0, self.rect_size.y - 2.0, 5.0)
                let fill = vec4(1.0, 1.0, 1.0, 0.03)
                    .mix(vec4(1.0, 1.0, 1.0, 0.09), self.hover)
                    .mix(vec4(1.0, 1.0, 1.0, 0.14), self.down)
                    .mix(vec4(fab.color_accent.xyz, 0.22), self.active)
                let stroke = vec4(1.0, 1.0, 1.0, 0.06)
                    .mix(vec4(1.0, 1.0, 1.0, 0.16), self.hover)
                    .mix(fab.color_accent, self.active)
                sdf.fill_keep(fill)
                sdf.stroke(stroke, 1.0 + self.active * 0.5)
                var out = sdf.result

                // 3D lit sphere centered in the upper well
                let c = vec2(self.rect_size.x * 0.5, 20.0)
                let r = 13.5
                let d = p - c
                let dist = length(d)
                let mask = smoothstep(r + 0.75, r - 0.75, dist)
                if mask > 0.001 {
                    let nx = clamp(d.x / r, -1.0, 1.0)
                    let ny = clamp((0.0 - d.y) / r, -1.0, 1.0)
                    let nz = sqrt(max(0.0, 1.0 - nx * nx - ny * ny))
                    let n = normalize(vec3(nx, ny, nz))
                    let key = normalize(vec3(-0.42, 0.58, 0.70))
                    let fill_l = normalize(vec3(0.65, -0.20, 0.73))
                    let dv = max(dot(n, key), 0.0)
                    let wrap = clamp((dot(n, key) + 0.38) / 1.38, 0.0, 1.0)
                    let h = normalize(key + vec3(0.0, 0.0, 1.0))
                    let spec = pow(max(dot(n, h), 0.0), 42.0)
                    let spec_sharp = pow(max(dot(n, h), 0.0), 96.0)
                    let rim = pow(1.0 - max(n.z, 0.0), 3.0)
                    let k = self.matcap_kind
                    var srgb = vec3(0.22, 0.23, 0.25)
                    if k < 0.5 {
                        // Off: subtle neutral sphere with clean diagonal slash
                        let base = vec3(0.22, 0.23, 0.25) * (0.35 + 0.65 * wrap) + vec3(0.08, 0.09, 0.10) * rim
                        let slash = 1.0 - smoothstep(1.0, 1.8, abs(d.x + d.y))
                        srgb = base.mix(vec3(0.75, 0.77, 0.80), slash * 0.85)
                    } else if k < 6.5 {
                        var lin = vec3(0.0, 0.0, 0.0)
                        if k < 1.5 {
                            let base = vec3(0.60, 0.44, 0.36)
                            lin = base * (0.14 + 0.86 * wrap) + vec3(0.06, 0.08, 0.11) * max(dot(n, fill_l), 0.0) + vec3(spec * 0.08, spec * 0.08, spec * 0.08) + vec3(0.11, 0.12, 0.14) * rim
                        } else if k < 2.5 {
                            let base = vec3(0.76, 0.78, 0.81)
                            lin = base * (0.20 + 0.78 * wrap) + vec3(0.07, 0.09, 0.13) * max(0.0 - n.y, 0.0) + vec3(spec_sharp * 0.55, spec_sharp * 0.56, spec_sharp * 0.58) + vec3(0.14, 0.16, 0.20) * rim
                        } else if k < 3.5 {
                            let y = n.y
                            let sky = vec3(0.45, 0.56, 0.72).mix(vec3(0.96, 0.98, 1.0), smoothstep(0.0, 0.75, y))
                            let ground = vec3(0.04, 0.04, 0.045).mix(vec3(0.18, 0.17, 0.16), smoothstep(-0.85, -0.04, y))
                            var ch = ground.mix(sky, smoothstep(-0.03, 0.03, y))
                            let band = 1.0 - smoothstep(0.0, 0.055, abs(y + 0.015))
                            let softbox = smoothstep(0.62, 0.78, dot(n, normalize(vec3(-0.35, 0.65, 0.67))))
                            ch = ch + vec3(band * 0.55, band * 0.55, band * 0.55) + vec3(softbox * 0.45, softbox * 0.46, softbox * 0.48)
                            lin = ch * (0.62 + 0.38 * rim) + vec3(spec * 1.1, spec * 1.1, spec * 1.1)
                        } else if k < 4.5 {
                            let y = n.y
                            let sky = vec3(0.55, 0.38, 0.12).mix(vec3(1.0, 0.86, 0.46), smoothstep(0.0, 0.78, y))
                            let ground = vec3(0.08, 0.035, 0.01).mix(vec3(0.32, 0.17, 0.04), smoothstep(-0.85, -0.04, y))
                            var g = ground.mix(sky, smoothstep(-0.04, 0.04, y))
                            let band = 1.0 - smoothstep(0.0, 0.065, abs(y + 0.02))
                            g = g + vec3(band * 0.65, band * 0.48, band * 0.16)
                            lin = g * (0.65 + 0.35 * rim) + vec3(spec * 1.15, spec * 0.95, spec * 0.52)
                        } else if k < 5.5 {
                            let base = vec3(0.46, 0.045, 0.035)
                            let through = vec3(0.32, 0.04, 0.025) * pow(1.0 - max(n.z, 0.0), 1.6) * 0.75 + vec3(0.18, 0.02, 0.015) * (1.0 - dv) * 0.4
                            lin = base * (0.14 + 0.86 * wrap) + through + vec3(spec * 0.68, spec * 0.55, spec * 0.52) + vec3(0.26, 0.045, 0.035) * rim
                        } else {
                            let base = vec3(0.09, 0.36, 0.22)
                            let glow = vec3(0.12, 0.32, 0.20) * pow(1.0 - max(n.z, 0.0), 1.8) * 0.6
                            lin = base * (0.28 + 0.72 * wrap) + glow + vec3(0.22, 0.34, 0.27) * rim * 0.8 + vec3(spec * 0.36, spec * 0.44, spec * 0.38)
                        }
                        let mapped = lin / (lin + vec3(0.55, 0.55, 0.55)) * 1.38
                        srgb = pow(clamp(mapped, vec3(0.0, 0.0, 0.0), vec3(1.0, 1.0, 1.0)), vec3(0.4545, 0.4545, 0.4545))
                    } else if k < 7.5 {
                        let ry = 2.0 * n.z * n.y
                        let stripe = smoothstep(-0.08, 0.08, sin(ry * 28.0))
                        srgb = vec3(0.05, 0.06, 0.07).mix(vec3(0.95, 0.96, 0.98), stripe)
                    } else if k < 8.5 {
                        srgb = clamp(n * 0.5 + vec3(0.5, 0.5, 0.5), vec3(0.0, 0.0, 0.0), vec3(1.0, 1.0, 1.0))
                    } else {
                        // Custom placeholder: subtle dark sphere with crisp '+' icon
                        let base = vec3(0.18, 0.19, 0.22) * (0.45 + 0.55 * wrap) + vec3(0.08, 0.09, 0.12) * rim
                        let bar_h = step(abs(d.x), 5.0) * (1.0 - smoothstep(0.6, 1.2, abs(d.y)))
                        let bar_v = step(abs(d.y), 5.0) * (1.0 - smoothstep(0.6, 1.2, abs(d.x)))
                        let plus = max(bar_h, bar_v)
                        srgb = base.mix(vec3(0.85, 0.88, 0.92), plus)
                    }
                    let sphere = vec4(srgb, 1.0)
                    out = out.mix(sphere, mask)
                }
                // Crisp sphere outline (accent when active)
                let ring = (1.0 - smoothstep(0.0, 1.1, abs(dist - r)))
                let ring_col = vec4(1.0, 1.0, 1.0, 0.18).mix(fab.color_accent, self.active)
                out = out.mix(vec4(ring_col.xyz, 1.0), ring * ring_col.w)
                return out
            }
        }
        draw_text +: {
            color: fab.color_toggle_ink
            color_hover: fab.color_toggle_label_hover
            color_down: fab.color_toggle_label_down
            color_focus: fab.color_toggle_label_hover
            color_active: fab.color_text_active
            text_style: theme.font_regular{font_size: 9.5}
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
    let VSep = View{ width: 1 height: 16 margin: Inset{left: 5 right: 5} show_bg: true draw_bg +: {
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
        pose_tool := mod.widgets.FabPoseTool{}
        ai_prompt := mod.widgets.FabAiPromptFloat{}

        // ---- model view ----
        model_ui := View{
            width: Fill
            height: Fill
            flow: Overlay
            left := View{
                width: Fit
                height: Fill
                flow: Overlay
                event_order: EventOrder.Up
                clip_x: false
                clip_y: false
                // under the view's toolbar, a gap clear of it
                padding: Inset{left: 10 top: #(crate::ui::area_notch::TOOLBAR_H + 10.0)}
                // Separate floating sub-toolbars (Sketch, 3D Primitives, Images) drawn behind
                // `tools` and horizontally clipped at `tools`'s right edge so each card slides
                // smoothly out to float 8 px to the right without shadow bleed or clipping.
                sub_host := View{
                    visible: false
                    new_batch: true
                    width: #(SUB_HOST_W)
                    height: Fill
                    flow: Overlay
                    clip_x: true
                    clip_y: false
                    margin: Inset{left: #(SUB_CARD_W)}
                    line_sub := Float{
                        visible: false
                        width: #(SUB_CARD_W)
                        height: Fit
                        flow: Down
                        padding: 3
                        spacing: 1
                        margin: Inset{left: #(SUB_CLOSED_X)}
                        a11y: {label: "Line and spline tools"}
                        FabTip{ text: #(format!("Polyline ({}): straight edges between the points (press again to cycle Polyline / Spline)", keymap::shortcut(Key::SketchPolyline)))
                            sk_poly := Tool{ independent: true a11y: {label: "Polyline"} draw_icon +: { svg: crate_resource("self://resources/icons/polyline.svg") } }
                        }
                        FabTip{ text: #(format!("Spline ({}): a smooth curve through the points (Ctrl+click a segment to insert a vertex)", keymap::shortcut(Key::SketchSpline)))
                            sk_spline := Tool{ independent: true a11y: {label: "Spline"} draw_icon +: { svg: crate_resource("self://resources/icons/sketch.svg") } }
                        }
                    }
                    sketch_sub := Float{
                        visible: false
                        width: #(SUB_CARD_W)
                        height: Fit
                        flow: Down
                        padding: 3
                        spacing: 1
                        margin: Inset{left: #(SUB_CLOSED_X) top: 33}
                        a11y: {label: "2D Sketch shapes"}
                        // parametric shapes with selectable creation methods in the top sketch bar;
                        // their handles edit them afterwards
                        FabTip{ text: #(format!("Rectangle ({}): corner-to-corner, center-out, or 3-point rotated ({} cycles mode)", keymap::shortcut(Key::SketchRect), keymap::shortcut(Key::CycleCreationMode)))
                            sk_rect := Tool{ independent: true a11y: {label: "Rectangle"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_rect.svg") } }
                        }
                        FabTip{ text: #(format!("Circle ({}): from center, 2-point diameter, 3-point, or tangent ({} cycles mode)", keymap::shortcut(Key::SketchCircle), keymap::shortcut(Key::CycleCreationMode)))
                            sk_circle := Tool{ independent: true a11y: {label: "Circle"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_circle.svg") } }
                        }
                        FabTip{ text: "Triangle: inscribed, circumscribed, or from one edge"
                            sk_triangle := Tool{ independent: true a11y: {label: "Triangle"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_triangle.svg") } }
                        }
                        FabTip{ text: #(format!("Polygon ({}): inscribed, circumscribed, or from one edge ({} cycles mode)", keymap::shortcut(Key::SketchPolygon), keymap::shortcut(Key::CycleCreationMode)))
                            sk_polygon := Tool{ independent: true a11y: {label: "Polygon"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_polygon.svg") } }
                        }
                        FabTip{ text: "Star: drag from its middle out; its inner handle sets its points' depth (Points sets how many)"
                            sk_star := Tool{ independent: true a11y: {label: "Star"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_star.svg") } }
                        }
                        Sep{}
                        FabTip{ text: #(format!("Arc ({}): circular arc by 3 points, center-start-end, or tangent ({} cycles mode)", keymap::shortcut(Key::SketchArc), keymap::shortcut(Key::CycleCreationMode)))
                            sk_arc := Tool{ independent: true a11y: {label: "Arc"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_arc.svg") } }
                        }
                        FabTip{ text: #(format!("Spiral ({}): smooth Archimedean spiral curve; drag center to outer radius, edit turns & inner radius", keymap::shortcut(Key::SketchSpiral)))
                            sk_spiral := Tool{ independent: true a11y: {label: "Spiral"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_spiral.svg") } }
                        }
                    }
                    prim_sub := Float{
                        visible: false
                        width: #(SUB_CARD_W)
                        height: Fit
                        flow: Down
                        padding: 3
                        spacing: 1
                        margin: Inset{left: #(SUB_CLOSED_X) top: 99}
                        a11y: {label: "3D Primitives"}
                        FabTip{ text: #(format!("Box ({}): corner-to-corner, center-out, or 3-point rotated ({} cycles mode)", keymap::shortcut(Key::PrimBox), keymap::shortcut(Key::CycleCreationMode)))
                            pr_box := Tool{ independent: true a11y: {label: "Box"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_box.svg") } }
                        }
                        FabTip{ text: #(format!("Cylinder ({}): center, 2-point diameter, or 3-point ({} cycles mode)", keymap::shortcut(Key::PrimCylinder), keymap::shortcut(Key::CycleCreationMode)))
                            pr_cylinder := Tool{ independent: true a11y: {label: "Cylinder"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_cylinder.svg") } }
                        }
                        FabTip{ text: #(format!("Sphere ({}): center, 2-point diameter, or 3-point ({} cycles mode)", keymap::shortcut(Key::PrimSphere), keymap::shortcut(Key::CycleCreationMode)))
                            pr_sphere := Tool{ independent: true a11y: {label: "Sphere"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_sphere.svg") } }
                        }
                        FabTip{ text: #(format!("Cone ({}): center, 2-point diameter, or 3-point ({} cycles mode)", keymap::shortcut(Key::PrimCone), keymap::shortcut(Key::CycleCreationMode)))
                            pr_cone := Tool{ independent: true a11y: {label: "Cone"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_cone.svg") } }
                        }
                        FabTip{ text: #(format!("Torus ({}): center, 2-point diameter, or 3-point ({} cycles mode)", keymap::shortcut(Key::PrimTorus), keymap::shortcut(Key::CycleCreationMode)))
                            pr_torus := Tool{ independent: true a11y: {label: "Torus"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_torus.svg") } }
                        }
                    }
                    image_sub := Float{
                        visible: false
                        width: #(SUB_CARD_W)
                        height: Fit
                        flow: Down
                        padding: 3
                        spacing: 1
                        margin: Inset{left: #(SUB_CLOSED_X) top: 132}
                        a11y: {label: "Image tools"}
                        FabTip{ text: "Colour picture…: turn an image into a multi-colour flat print on the plate"
                            img_colour := Tool{ independent: true a11y: {label: "Colour picture"} draw_icon +: { svg: crate_resource("self://resources/icons/palette.svg") } }
                        }
                        FabTip{ text: "From image…: generate a 3D part from a reference image"
                            img_from_image := Tool{ independent: true a11y: {label: "From image"} draw_icon +: { svg: crate_resource("self://resources/icons/spark.svg") } }
                        }
                    }
                }
                // Main vertical toolbar (drawn LAST / frontmost so sub-toolbars emerge smoothly
                // from behind it; the rail stays fixed-width and never resizes).
                tools := Float{
                    new_batch: true
                    flow: Down
                    padding: 3
                    spacing: 0
                    rail := View{
                        width: Fit
                        height: Fit
                        flow: Down
                        spacing: 1
                        // Polyline / Spline: top-level curve tool with a 2-option flyout for Polyline & Spline
                        line_tip := FabTip{ text: #(format!("Polyline ({}): click to pick Polyline or Spline", keymap::shortcut(Key::SketchPolyline)))
                            t_line := Tool{ independent: true a11y: {label: "Polyline / Spline"} draw_icon +: { svg: crate_resource("self://resources/icons/polyline.svg") } }
                        }
                        // 2D Shapes: opens a separate floating sub-toolbar with 2D shapes; its icon shows the active option
                        sketch_tip := FabTip{ text: "Sketch (Rectangle): click to pick a 2D shape to draw"
                            t_sketch := Tool{ independent: true a11y: {label: "Sketch"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_rect.svg") } }
                        }
                        // Text: top-level vector text placement tool
                        text_tip := FabTip{ text: #(format!("Text ({}): click on the bed or any 3D face to place vector text, or drag to size it", keymap::shortcut(Key::SketchText)))
                            t_text := Tool{ independent: true a11y: {label: "Text"} draw_icon +: { svg: crate_resource("self://resources/icons/shape_text.svg") } }
                        }
                        // 3D Primitives: opens a separate floating sub-toolbar with 3D primitive shapes; its icon shows the active primitive
                        prim_tip := FabTip{ text: "3D Primitives (Box): click or drag in the viewport to create"
                            t_prim := Tool{ independent: true a11y: {label: "3D Primitives"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_box.svg") } }
                        }
                        // Images: opens a separate floating sub-toolbar for Colour picture and From image
                        image_tip := FabTip{ text: "Images: create a colour picture or 3D part from an image"
                            t_image := Tool{ independent: true a11y: {label: "Images"} draw_icon +: { svg: crate_resource("self://resources/icons/image.svg") } }
                        }
                        rail_sep_create := Sep{}
                        paint_tip := FabTip{ text: #(format!("{}: its tools open at the top of the view", keymap::tooltip(Key::Paint)))
                            t_paint := Tool{ a11y: {label: "Paint"} draw_icon +: { svg: crate_resource("self://resources/icons/paint.svg") } }
                        }
                        sculpt_tip := FabTip{ text: #(format!("{}: its tools open at the top of the view", keymap::tooltip(Key::Sculpt)))
                            t_sculpt := Tool{ a11y: {label: "Sculpt"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt.svg") } }
                        }
                        force_tip := FabTip{ text: #(format!("{}: its kinds open at the top of the view", keymap::tooltip(Key::Force)))
                            t_force := Tool{ a11y: {label: "Force"} draw_icon +: { svg: crate_resource("self://resources/icons/force.svg") } }
                        }
                        array_tip := FabTip{ text: "Array: repeat selected 2D shapes or 3D objects in a line, grid, or circular pattern"
                            t_array := Tool{ independent: true a11y: {label: "Object array"} draw_icon +: { svg: crate_resource("self://resources/icons/array.svg") } }
                        }
                        pose_tip := FabTip{ visible: false text: #(format!("{}: drag links with IK or spin joints with FK", keymap::tooltip(Key::Pose)))
                            t_pose := Tool{ independent: true a11y: {label: "Pose (FK/IK)"} draw_icon +: { svg: crate_resource("self://resources/icons/pose.svg") } }
                        }
                        rail_sep_inspect := Sep{}
                        section_tip := FabTip{ text: #(keymap::tooltip(Key::Section))
                            t_clip := Tool{ a11y: {label: "Clip"} draw_icon +: { svg: crate_resource("self://resources/icons/clip.svg") } }
                        }
                        measure_tip := FabTip{ text: #(format!("{}: its modes open at the top of the view", keymap::tooltip(Key::Measure)))
                            t_measure := Tool{ independent: true a11y: {label: "Measure"} draw_icon +: { svg: crate_resource("self://resources/icons/measure.svg") } }
                        }
                        arrange_sep := Sep{ visible: false }
                        no_trees_tip := FabTip{ visible: false text: "No trees here: drag on the bed where no tree support may stand or grow (m.no_trees in the nearest object's script). Alt draws a disc"
                            t_no_trees := Tool{ a11y: {label: "No trees here"} draw_icon +: { svg: crate_resource("self://resources/icons/no_trees.svg") } }
                        }
                        settings_here_tip := FabTip{ visible: false text: #(SETTINGS_HERE_TIP)
                            t_settings_here := Tool{ a11y: {label: "Print settings here"} draw_icon +: { svg: crate_resource("self://resources/icons/settings_here.svg") } }
                        }
                    }
                }
            }
            // Test prints: the tests and their properties in a floating sidebar at the view's bottom
            // right (the toolbar's Tests), growing upward under the toolbar
            tests_side := View{
                visible: false
                width: Fill height: Fill flow: Right
                align: Align{x: 1.0 y: 1.0}
                padding: Inset{top: #(crate::ui::area_notch::TOOLBAR_H + 10.0) right: 10 bottom: 10}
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
            // Design: unified top-right floating sidebar growing downward under the toolbar,
            // with top tabs to switch between the Parts outliner and the picked Part properties.
            part_side := View{
                visible: false
                width: Fill height: Fill flow: Right
                align: Align{x: 0.0 y: 0.0}
                padding: Inset{top: #(crate::ui::area_notch::TOOLBAR_H + 10.0) right: #(PART_SIDE_RIGHT) bottom: 10}
                part_room := View{
                    width: Fit height: Fill flow: Down
                    align: Align{y: 0.0}
                    part_card := Float{
                        width: #(PART_SIDE_W) height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}} flow: Overlay
                        padding: Inset{left: 3 right: 3 top: 3 bottom: 3}
                        // on the panels' ground, so its sections sit on their own colour
                        draw_bg +: { color: fab.color_editor }
                        side_body := View{
                            width: Fill height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}} flow: Down
                            side_bar := mod.widgets.FabCardBar{
                                padding: Inset{left: 2 right: 2}
                                spacing: 4
                                side_tabs := View{
                                    width: Fit height: Fit flow: Right align: Align{y: 0.5}
                                    a11y: {role: "tab_list" label: "Sidebar view"}
                                    tab_parts := mod.widgets.FabUnderlineTab{ text: "Parts" a11y: {label: "Parts"} }
                                    tab_part := mod.widgets.FabUnderlineTab{ text: "Part" a11y: {label: "Part"} }
                                }
                                side_search_parts := mod.widgets.FabSearch{
                                    width: Fill{min: 48}
                                    row +: { input +: { empty_text: "Filter" a11y: {label: "Filter parts"} } }
                                }
                                side_search_part := mod.widgets.FabSearch{
                                    visible: false
                                    width: Fill{min: 48}
                                    row +: { input +: { empty_text: "Filter" a11y: {label: "Filter part"} } }
                                }
                                side_spacer := View{ visible: false width: Fill height: 1 }
                                side_close := mod.widgets.FabIconButton{
                                    width: 24 height: 22
                                    a11y: {label: "Minimize sidebar"}
                                    draw_icon +: { color: fab.color_flat_ink_dim svg: crate_resource("self://resources/icons/chevron_up.svg") }
                                }
                                side_open := mod.widgets.FabIconButton{
                                    visible: false
                                    width: 24 height: 22
                                    a11y: {label: "Expand sidebar"}
                                    draw_icon +: { color: fab.color_flat_ink_dim svg: crate_resource("self://resources/icons/chevron_down.svg") }
                                }
                            }
                            parts := mod.widgets.FabPartsPanel{
                                is_sidebar: true
                                show_bg: false
                                height: Fit
                                tools +: { visible: false }
                                hr +: { visible: false }
                            }
                            part := mod.widgets.FabPartPanel{
                                visible: false
                                is_sidebar: true
                                show_bg: false
                                height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}}
                                editor_bar +: { visible: false }
                                body +: { height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}} }
                            }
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
            // Analysis: floating top-right Printability inspection card (matches Design's sidebar aesthetic,
            // with FabEditorBar header + search + flat Repair mesh action + folding accordion sections).
            analysis_side := View{
                visible: false
                width: Fill height: Fill flow: Right
                align: Align{x: 0.0 y: 0.0}
                padding: Inset{top: #(crate::ui::area_notch::TOOLBAR_H + 10.0) right: 10 bottom: 10}
                analysis_card := Float{
                    width: 340 height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}} flow: Down
                    padding: Inset{left: 3 right: 3 top: 3 bottom: 3}
                    draw_bg +: { color: fab.color_editor }
                    analysis_panel := mod.widgets.FabAnalysisSide{}
                }
            }
            // The chosen tool's contextual options: a floating bar across the top of the view under
            // its toolbar, centered strictly in the open space between the left rail and any right
            // sidebar, wrapping onto extra rows when narrower so it never overlaps the sidebar.
            context := View{
                width: Fill
                height: Fit
                flow: Down spacing: 6
                align: Align{x: 0.5}
                // dynamically updated in draw_walk to clear the left rail and right sidebar
                padding: Inset{left: 58 right: 58 top: #(crate::ui::area_notch::TOOLBAR_H + 10.0)}
                    // Contextual top bar shown while Measure is active.
                    measure_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 3 right: 3 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Measure modes"}
                        mod.widgets.FabButtonGroup{
                            width: Fit{max: FitBound.Rel{base: Base.Line factor: 1.0}}
                            flow: Flow.Right{wrap: true row_align: RowAlign.Center}
                            wrap_spacing: 2
                            a11y: {role: "radio_group" label: "Measure mode"}
                            FabTip{ text: "Measure distance between two points"
                                m_dist := mod.widgets.FabSegmentTab{ text: "Distance" a11y: {label: "Distance"} }
                            }
                            FabTip{ text: "Measure angle across three points"
                                m_angle := mod.widgets.FabSegmentTab{ text: "Angle" a11y: {label: "Angle"} }
                            }
                            FabTip{ text: "Measure polygon area"
                                m_area := mod.widgets.FabSegmentTab{ text: "Area" a11y: {label: "Area"} }
                            }
                            FabTip{ text: "Measure edge length"
                                m_edge := mod.widgets.FabSegmentTab{ text: "Edge" a11y: {label: "Edge"} }
                            }
                            FabTip{ text: "Measure curve or hole radius"
                                m_radius := mod.widgets.FabSegmentTab{ text: "Radius" a11y: {label: "Radius"} }
                            }
                            FabTip{ text: "Measure distance between two faces"
                                m_faces := mod.widgets.FabSegmentTab{ text: "Faces" a11y: {label: "Faces"} }
                            }
                            FabTip{ text: "Measure how a part fits into an opening"
                                m_fit := mod.widgets.FabSegmentTab{ text: "Fit" a11y: {label: "Fit"} }
                            }
                        }
                    }
                    // The paint tools and the brush's settings and colour, for as long as Paint is the tool.
                    paint_bar := ToolRow{
                        visible: false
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
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 1
                        a11y: {role: "radio_group" label: "Shape tools"}
                        FabTip{ text: "Mirror: mirror across a picked face or side, then drag its plane"
                            s_mirror := Tool{ a11y: {label: "Mirror"} draw_icon +: { svg: crate_resource("self://resources/icons/mirror.svg") } }
                        }
                        FabTip{ text: "Keep both halves, add pins: split the part where its cut plane is (or level through its middle) with alignment pins sized for the printer; each half goes on the plate flat side down"
                            s_split := Tool{ a11y: {label: "Keep both halves, add pins"} draw_icon +: { svg: crate_resource("self://resources/icons/split_pins.svg") } }
                        }
                        FabTip{ text: "Shell: pick faces to leave open (or click one next) and drag wall thickness"
                            s_shell := Tool{ a11y: {label: "Shell"} draw_icon +: { svg: crate_resource("self://resources/icons/shell.svg") } }
                        }
                        FabTip{ text: "Offset: drag the part's surface outward (or inward to shrink)"
                            s_offset := Tool{ a11y: {label: "Offset"} draw_icon +: { svg: crate_resource("self://resources/icons/offset.svg") } }
                        }
                        VSep{}
                        FabTip{ text: "Cut bottom: cut everything below a level just over the bed (drag its handle to set the height)"
                            s_cut_bottom := Tool{ a11y: {label: "Cut bottom"} draw_icon +: { svg: crate_resource("self://resources/icons/cut_bottom.svg") } }
                        }
                        FabTip{ text: "Cut with a plane: a slab to move and turn; keeps the other side"
                            s_cut_plane := Tool{ a11y: {label: "Cut with plane"} draw_icon +: { svg: crate_resource("self://resources/icons/cut_plane.svg") } }
                        }
                        s_print_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 1
                            VSep{}
                            FabTip{ text: "Place on plate: sit the part's lowest point on the bed"
                                s_place := Tool{ a11y: {label: "Place on plate"} draw_icon +: { svg: crate_resource("self://resources/icons/place_plate.svg") } }
                            }
                            FabTip{ text: #(format!("Lay flat: click a surface of the part, or of a test print's piece, to turn it face down onto the bed ({} cancels)", keymap::shortcut(Key::Cancel)))
                                s_lay_flat := Tool{ independent: true a11y: {label: "Lay flat"} draw_icon +: { svg: crate_resource("self://resources/icons/lay_flat.svg") } }
                            }
                        }
                    }
                    sculpt_bar := ToolRow{
                        visible: false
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
                        FabTip{ text: #(format!("{}: spray colour onto the facing clay surface", keymap::tooltip(Key::SculptSpraypaint)))
                            s_spraypaint := Tool{ a11y: {label: "Spraypaint"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt_spraypaint.svg") } }
                        }
                        FabTip{ text: #(format!("{}: drag the clay under the brush, its colour and finish with it; the drag goes on past the part's edge. Hold {} at the press to slide it along the surface", keymap::tooltip(Key::SculptGrab), keymap::shortcut(Key::SculptInvert)))
                            s_grab := Tool{ a11y: {label: "Grab"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt_grab.svg") } }
                        }
                        FabTip{ text: #(format!("{}: lay one even layer that follows the surface; going over it again in the same stroke adds nothing", keymap::tooltip(Key::SculptSurfaceFollow)))
                            s_surface_follow := Tool{ a11y: {label: "Surface Follow"} draw_icon +: { svg: crate_resource("self://resources/icons/sculpt_surface_follow.svg") } }
                        }
                        VSep{}
                        FabTip{ text: #(format!("Brush diameter in mm ({} in the view, {} and {}): drag up or down, or scroll", keymap::shortcut(Key::SculptSizeScroll), keymap::shortcut(Key::SculptSmaller), keymap::shortcut(Key::SculptLarger)))
                            diameter := mod.widgets.FabBrushDial{ width: 38 sculpt: true }
                        }
                        FabTip{ text: "Sculpt strength (0.1 to 1.0): drag up or down, or scroll"
                            strength := mod.widgets.FabBrushDial{ width: 38 sculpt: true strength: true }
                        }
                        VSep{}
                        FabTip{ text: "Clay pitch in mm: the size of a clay cell. A finer pitch holds finer detail and takes longer; the part's strokes replay at the new pitch"
                            View{
                                width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 1
                                a11y: {role: "radio_group" label: "Clay pitch"}
                                s_pitch_01 := SculptSeg{ text: "0.1" a11y: {label: "Clay pitch 0.1 mm"} }
                                s_pitch_02 := SculptSeg{ text: "0.2" a11y: {label: "Clay pitch 0.2 mm"} }
                                s_pitch_04 := SculptSeg{ text: "0.4" a11y: {label: "Clay pitch 0.4 mm"} }
                                s_pitch_08 := SculptSeg{ text: "0.8" a11y: {label: "Clay pitch 0.8 mm"} }
                            }
                        }
                        VSep{}
                        FabTip{ text: "Finish of new clay and spraypaint: the part's own, matte, gloss or metallic"
                            View{
                                width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 1
                                a11y: {role: "radio_group" label: "Clay finish"}
                                s_finish_default := SculptSeg{ text: "Default" }
                                s_finish_matte := SculptSeg{ text: "Matte" }
                                s_finish_gloss := SculptSeg{ text: "Gloss" }
                                s_finish_metallic := SculptSeg{ text: "Metallic" }
                            }
                        }
                        sculpt_palette_sep := VSep{}
                        sculpt_palette_tip := FabTip{ text: "Click a swatch to colour new clay or spraypaint"
                            sculpt_palette := mod.widgets.FabPaintPalette{ width: Fit }
                        }
                    }
                    // Sketch: options for the currently active sketch object type (creation buttons live
                    // in the vertical toolbar's expandable 2nd column).
                    sketch_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 2
                        a11y: {label: "Sketch"}
                        sk_kind := mod.widgets.FabLabelSmall{ text: "Polyline" margin: Inset{right: 4} draw_text +: { color: fab.color_text_dim } }
                        VSep{}
                        sk_line_mode := mod.widgets.FabButtonGroup{
                            visible: false
                            a11y: {role: "radio_group" label: "Line or spline mode"}
                            FabTip{ text: #(format!("Polyline ({}): straight edges between the points", keymap::shortcut(Key::SketchPolyline)))
                                sk_lm_poly := ModeIconTab{ a11y: {label: "Polyline"} draw_icon +: { svg: crate_resource("self://resources/icons/polyline.svg") } }
                            }
                            FabTip{ text: #(format!("Spline ({}): smooth curve through the points", keymap::shortcut(Key::SketchSpline)))
                                sk_lm_spline := ModeIconTab{ a11y: {label: "Spline"} draw_icon +: { svg: crate_resource("self://resources/icons/sketch.svg") } }
                            }
                        }
                        sk_circle_mode := mod.widgets.FabButtonGroup{
                            visible: false
                            a11y: {role: "radio_group" label: "Circle creation method"}
                            FabTip{ text: "Center circle: click or drag from center out to perimeter"
                                sk_cm_center := ModeIconTab{ a11y: {label: "Center circle"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_circle_center.svg") } }
                            }
                            FabTip{ text: "2-Point circle: click or drag two opposite diameter points"
                                sk_cm_2pt := ModeIconTab{ a11y: {label: "2-Point circle"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_circle_2pt.svg") } }
                            }
                            FabTip{ text: "3-Point circle: click three points along the circumference"
                                sk_cm_3pt := ModeIconTab{ a11y: {label: "3-Point circle"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_circle_3pt.svg") } }
                            }
                            FabTip{ text: "Tangent circle: click 3 existing edges/circles (or 2 edges/circles + a point)"
                                sk_cm_tangent := ModeIconTab{ a11y: {label: "Tangent circle"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_circle_tangent.svg") } }
                            }
                        }
                        sk_arc_mode := mod.widgets.FabButtonGroup{
                            visible: false
                            a11y: {role: "radio_group" label: "Arc creation method"}
                            FabTip{ text: "3-Point arc: click start point, end point, then bulge point"
                                sk_am_3pt := ModeIconTab{ a11y: {label: "3-Point arc"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_arc_3pt.svg") } }
                            }
                            FabTip{ text: "Center arc: click center, start point (sets radius), then sweep end angle"
                                sk_am_center := ModeIconTab{ a11y: {label: "Center arc"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_arc_center.svg") } }
                            }
                            FabTip{ text: "Tangent arc: click an existing line, arc, circle, or open endpoint, then end point"
                                sk_am_tangent := ModeIconTab{ a11y: {label: "Tangent arc"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_arc_tangent.svg") } }
                            }
                        }
                        sk_rect_mode := mod.widgets.FabButtonGroup{
                            visible: false
                            a11y: {role: "radio_group" label: "Rectangle creation method"}
                            FabTip{ text: "Corner rectangle: drag or click two opposite corners"
                                sk_rm_corner := ModeIconTab{ a11y: {label: "Corner rectangle"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_rect_corner.svg") } }
                            }
                            FabTip{ text: "Center rectangle: drag or click from center to a corner"
                                sk_rm_center := ModeIconTab{ a11y: {label: "Center rectangle"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_rect_center.svg") } }
                            }
                            FabTip{ text: "3-Point rectangle: click two edge corners (sets angle), then width"
                                sk_rm_3pt := ModeIconTab{ a11y: {label: "3-Point rectangle"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_rect_3pt.svg") } }
                            }
                        }
                        sk_poly_mode := mod.widgets.FabButtonGroup{
                            visible: false
                            a11y: {role: "radio_group" label: "Polygon creation method"}
                            FabTip{ text: "Inscribed: drag or click from center out to a corner"
                                sk_pm_inscribed := ModeIconTab{ a11y: {label: "Inscribed polygon"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_poly_inscribed.svg") } }
                            }
                            FabTip{ text: "Circumscribed: drag or click from center out to a flat edge midpoint"
                                sk_pm_circumscribed := ModeIconTab{ a11y: {label: "Circumscribed polygon"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_poly_circumscribed.svg") } }
                            }
                            FabTip{ text: "Edge: drag or click two endpoints of one side edge"
                                sk_pm_edge := ModeIconTab{ a11y: {label: "Edge polygon"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_poly_edge.svg") } }
                            }
                        }
                        sk_sides_tip := FabTip{ visible: false text: "How many corners the polygon has (and any selected polygon)"
                            sk_sides := mod.widgets.ValueInput{width: 100 height: theme.prop_row_height label: "Corners" a11y: {label: "Corners"} min: 3.0 max: 32.0 step: 1.0 precision: 0}
                        }
                        sk_spiral_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            FabTip{ text: "Number of full revolutions for the spiral (and any selected spiral)"
                                sk_spiral_turns := mod.widgets.ValueInput{ width: 96 height: theme.prop_row_height label: "Turns" a11y: {label: "Spiral turns"} min: 0.25 max: 20.0 step: 0.25 precision: 2 }
                            }
                            FabTip{ text: "3D vertical rise of the spiral in mm (0 mm = flat spiral; pull vertically in Stage 2 or edit here)"
                                sk_spiral_height := mod.widgets.ValueInput{ width: 108 height: theme.prop_row_height label: "Height" a11y: {label: "Spiral height"} min: -500.0 max: 500.0 step: 1.0 precision: 1 suffix: " mm" }
                            }
                            mod.widgets.FabButtonGroup{
                                a11y: {role: "radio_group" label: "Spiral direction"}
                                FabTip{ text: "Counter-clockwise spiral"
                                    sk_spiral_ccw := mod.widgets.FabSegmentTab{ text: "CCW" a11y: {label: "Spiral CCW"} }
                                }
                                FabTip{ text: "Clockwise spiral"
                                    sk_spiral_cw := mod.widgets.FabSegmentTab{ text: "CW" a11y: {label: "Spiral CW"} }
                                }
                            }
                        }
                        VSep{}
                        sk_height_tip := FabTip{ text: "Height of the floor plane (mm) when freely orbited or viewing top-down, or depth offset when aligned to a vertical axis plane"
                            sk_height := mod.widgets.ValueInput{width: 120 height: theme.prop_row_height label: "Height" a11y: {label: "Sketch height"} min: -400.0 max: 400.0 step: 1.0 precision: 0 suffix: " mm"}
                        }
                        sk_undo_sep := VSep{}
                        sk_undo_tip := FabTip{ text: #(format!("Take the last point back ({} or Backspace)", keymap::shortcut(Key::Undo)))
                            sk_undo := Tool{ independent: true a11y: {label: "Undo point"} draw_icon +: { svg: crate_resource("self://resources/icons/undo.svg") } }
                        }
                    }
                    // Contextual Typography bar: shown when placing text, selecting 2D/3D text, or editing text inline.
                    text_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Typography"}
                        FabTip{ text: "Font family (built-in and installed system fonts)"
                            tx_font_btn := mod.widgets.FabDropdownButton{
                                a11y: {label: "Font family"}
                                tag: @fab_text_font
                                owner: @fab_text_font
                                label +: { text: "IBM Plex Sans" }
                            }
                        }
                        FabTip{ text: "Font cut (weight and italic style)"
                            tx_cut_btn := mod.widgets.FabDropdownButton{
                                a11y: {label: "Font cut"}
                                tag: @fab_text_cut
                                owner: @fab_text_cut
                                label +: { text: "Regular" }
                            }
                        }
                        VSep{}
                        FabTip{ text: "Capital letter height (mm)"
                            tx_size := mod.widgets.ValueInput{ width: 94 height: theme.prop_row_height label: "Size" a11y: {label: "Text size"} min: 1.0 max: 500.0 step: 0.5 precision: 1 suffix: " mm" }
                        }
                        FabTip{ text: "Tracking / letter spacing (mm added between characters)"
                            tx_tracking := mod.widgets.ValueInput{ width: 108 height: theme.prop_row_height label: "Track" a11y: {label: "Letter tracking"} min: -20.0 max: 100.0 step: 0.1 precision: 1 suffix: " mm" }
                        }
                        FabTip{ text: "Line height multiplier for multi-line text"
                            tx_line_height := mod.widgets.ValueInput{ width: 98 height: theme.prop_row_height label: "Line" a11y: {label: "Line height"} min: 0.5 max: 4.0 step: 0.05 precision: 2 suffix: "×" }
                        }
                        VSep{}
                        tx_align_group := mod.widgets.FabButtonGroup{
                            a11y: {role: "radio_group" label: "Text alignment"}
                            FabTip{ text: "Align left"
                                tx_align_left := ModeIconTab{ a11y: {label: "Align left"} draw_icon +: { svg: crate_resource("self://resources/icons/align_left.svg") } }
                            }
                            FabTip{ text: "Align center"
                                tx_align_center := ModeIconTab{ a11y: {label: "Align center"} draw_icon +: { svg: crate_resource("self://resources/icons/align_center.svg") } }
                            }
                            FabTip{ text: "Align right"
                                tx_align_right := ModeIconTab{ a11y: {label: "Align right"} draw_icon +: { svg: crate_resource("self://resources/icons/align_right.svg") } }
                            }
                        }
                        VSep{}
                        FabTip{ text: "Optical kerning (uses the font's GPOS/kern pairs)"
                            tx_kern := mod.widgets.FabSegmentTab{ independent: true padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "AV" a11y: {label: "Optical kerning"} }
                        }
                        FabTip{ text: "All caps (uppercase transformation)"
                            tx_caps := mod.widgets.FabSegmentTab{ independent: true padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "AA" a11y: {label: "All caps"} }
                        }
                    }
                    // 3D Primitives contextual creation bar: Corner/Center/3-Point for Box,
                    // Center/2-Point/3-Point for radial primitives, plus 2-step height pull.
                    prim_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "3D Primitive creation"}
                        pr_kind := mod.widgets.FabLabelSmall{ text: "Box" margin: Inset{right: 4} draw_text +: { color: fab.color_text_dim } }
                        VSep{}
                        pr_box_mode := mod.widgets.FabButtonGroup{
                            visible: false
                            a11y: {role: "radio_group" label: "Box creation method"}
                            FabTip{ text: "Corner box: drag corner-to-corner (or click for default) (Space to cycle)"
                                pr_bm_corner := ModeIconTab{ a11y: {label: "Corner box"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_rect_corner.svg") } }
                            }
                            FabTip{ text: "Center box: drag from center out to a corner (Space to cycle)"
                                pr_bm_center := ModeIconTab{ a11y: {label: "Center box"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_rect_center.svg") } }
                            }
                            FabTip{ text: "3-Point rotated box: click two edge corners (sets angle), then depth (Space to cycle)"
                                pr_bm_3pt := ModeIconTab{ a11y: {label: "3-Point box"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_rect_3pt.svg") } }
                            }
                        }
                        pr_radial_mode := mod.widgets.FabButtonGroup{
                            visible: false
                            a11y: {role: "radio_group" label: "Radial primitive creation method"}
                            FabTip{ text: "Center: drag from center out to radius (or click for default) (Space to cycle)"
                                pr_rm_center := ModeIconTab{ a11y: {label: "Center primitive"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_circle_center.svg") } }
                            }
                            FabTip{ text: "2-Point diameter: click or drag two opposite perimeter points (Space to cycle)"
                                pr_rm_2pt := ModeIconTab{ a11y: {label: "2-Point primitive"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_circle_2pt.svg") } }
                            }
                            FabTip{ text: "3-Point perimeter: click three points along the circular base (Space to cycle)"
                                pr_rm_3pt := ModeIconTab{ a11y: {label: "3-Point primitive"} draw_icon +: { svg: crate_resource("self://resources/icons/mode_circle_3pt.svg") } }
                            }
                        }
                        pr_undo_wrap := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            VSep{}
                            FabTip{ text: "Step back one placement point (Backspace)"
                                pr_undo := Tool{ independent: true a11y: {label: "Undo primitive step"} draw_icon +: { svg: crate_resource("self://resources/icons/undo.svg") } }
                            }
                        }
                    }
                    // The selected splines: the solids made of them, and taking them out.
                    spline_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Splines"}
                        spline_count := mod.widgets.FabLabelSmall{ text: "" margin: Inset{right: 4} draw_text +: { color: fab.color_text_dim } }
                        sp_close_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            sp_close_tip := FabTip{ text: "Close: join the selected open polyline or spline into a closed loop"
                                sp_close := BarIconBtn{ a11y: {label: "Close"} draw_icon +: { svg: crate_resource("self://resources/icons/curve_close.svg") } }
                            }
                            sp_open_tip := FabTip{ text: "Open: break the selected closed loop back into an open curve or polyline"
                                sp_open := BarIconBtn{ a11y: {label: "Open"} draw_icon +: { svg: crate_resource("self://resources/icons/curve_open.svg") } }
                            }
                            VSep{}
                        }
                        sp_spiral_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            FabTip{ text: "Number of full revolutions of the selected spiral"
                                sp_spiral_turns := mod.widgets.ValueInput{ width: 96 height: theme.prop_row_height label: "Turns" a11y: {label: "Selected spiral turns"} min: 0.25 max: 20.0 step: 0.25 precision: 2 }
                            }
                            FabTip{ text: "Inner starting radius of the selected spiral (mm; matches Outer R for cylindrical coils when Height != 0)"
                                sp_spiral_inner := mod.widgets.ValueInput{ width: 108 height: theme.prop_row_height label: "Inner R" a11y: {label: "Selected spiral inner radius"} min: 0.0 max: 250.0 step: 0.5 precision: 1 suffix: " mm" }
                            }
                            FabTip{ text: "3D height / vertical rise of the selected spiral in mm (0 mm = flat spiral; drag the diamond grip in 3D or edit here)"
                                sp_spiral_height := mod.widgets.ValueInput{ width: 108 height: theme.prop_row_height label: "Height" a11y: {label: "Selected spiral height"} min: -500.0 max: 500.0 step: 1.0 precision: 1 suffix: " mm" }
                            }
                            VSep{}
                        }
                        sp_offset_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            FabTip{ text: "Signed offset distance in mm (positive = outward, negative = inward; or drag the handle in 3D)"
                                sp_offset_val := mod.widgets.ValueInput{ width: 118 height: theme.prop_row_height label: "Offset" a11y: {label: "Offset distance"} min: -200.0 max: 200.0 step: 0.5 precision: 1 suffix: " mm" }
                            }
                            FabTip{ text: "Create the offset curve(s) (Enter)"
                                sp_offset_apply := mod.widgets.FabButtonAccent{ text: "Apply" height: theme.prop_row_height padding: Inset{left: 10 right: 10} }
                            }
                            FabTip{ text: "Cancel offset preview (Esc)"
                                sp_offset_cancel := mod.widgets.FabButton{ text: "Cancel" height: theme.prop_row_height }
                            }
                        }
                        sp_bridge_group := View{
                            visible: false
                            width: Fit{max: FitBound.Rel{base: Base.Line factor: 1.0}} height: Fit flow: Flow.Right{wrap: true row_align: RowAlign.Center} wrap_spacing: 4 spacing: 4
                            FabTip{ text: "Transition smoothness (0 = straight, 1 = natural smooth, 2 = broad soft; or drag the smoothness gizmo in 3D)"
                                sp_bridge_smooth := mod.widgets.ValueInput{ width: 136 height: theme.prop_row_height label: "Smoothness" a11y: {label: "Bridge smoothness"} min: 0.0 max: 2.0 step: 0.05 precision: 2 }
                            }
                            sp_bridge_swap_tip := FabTip{ text: "Cycle which endpoints of the two splines are connected"
                                sp_bridge_swap := mod.widgets.FabButton{ text: "Swap ends" height: theme.prop_row_height }
                            }
                            sp_bridge_join_tip := FabTip{ text: "Join both splines and the bridge into one continuous spline (off creates a separate connector spline)"
                                sp_bridge_join := mod.widgets.FabSegmentTab{ text: "Join" a11y: {label: "Join bridged splines"} }
                            }
                            FabTip{ text: "Commit bridged spline (Enter)"
                                sp_bridge_apply := mod.widgets.FabButtonAccent{ text: "Apply" height: theme.prop_row_height padding: Inset{left: 10 right: 10} }
                            }
                            FabTip{ text: "Cancel bridge preview (Esc)"
                                sp_bridge_cancel := mod.widgets.FabButton{ text: "Cancel" height: theme.prop_row_height }
                            }
                        }
                        sp_curve_ops_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            sp_insert_tip := FabTip{ text: "Insert vertex: click a spline segment to insert a new control vertex (same as Ctrl+click)"
                                sp_insert := BarIconBtn{ a11y: {label: "Insert vertex"} draw_icon +: { svg: crate_resource("self://resources/icons/insert_vertex.svg") } }
                            }
                            sp_insert_accent_tip := FabTip{ visible: false text: "Insert vertex (active): click any spline segment to insert a vertex · click again or press Esc to turn off"
                                sp_insert_accent := BarIconBtnAccent{ a11y: {label: "Insert vertex (active)"} draw_icon +: { svg: crate_resource("self://resources/icons/insert_vertex.svg") } }
                            }
                            sp_offset_tip := FabTip{ text: #(format!("Offset curve ({}): create a parallel offset copy of the selected curve(s) or shape(s) with an interactive drag gizmo", keymap::shortcut(Key::OffsetCurve)))
                                sp_offset := BarIconBtn{ a11y: {label: "Offset"} draw_icon +: { svg: crate_resource("self://resources/icons/offset.svg") } }
                            }
                            sp_bridge_tip := FabTip{ text: #(format!("Bridge splines ({}): connect two open splines (or close one open spline) with a smooth transition gizmo", keymap::shortcut(Key::BridgeSplines)))
                                sp_bridge := BarIconBtn{ a11y: {label: "Bridge"} draw_icon +: { svg: crate_resource("self://resources/icons/curve_bridge.svg") } }
                            }
                            VSep{}
                        }
                        sp_extrude_tip := FabTip{ text: "Extrude: raise or lower selected shapes/splines into 3D solids (open splines extrude as flat sheets; surface-drawn shapes union up or subtract down)"
                            sp_extrude := BarIconBtn{ a11y: {label: "Extrude"} draw_icon +: { svg: crate_resource("self://resources/icons/extrude.svg") } }
                        }
                        sp_sheet_tip := FabTip{ text: "Sheet: extrude selected spline(s) as flat sheets (which can then be extruded into solids)"
                            sp_sheet := BarIconBtn{ a11y: {label: "Sheet"} draw_icon +: { svg: crate_resource("self://resources/icons/make_sheet.svg") } }
                        }
                        sp_wall_tip := FabTip{ text: "Wall: raise a thickened wall along each selected outline (open or closed)"
                            sp_wall := BarIconBtn{ a11y: {label: "Wall"} draw_icon +: { svg: crate_resource("self://resources/icons/make_wall.svg") } }
                        }
                        sp_height_tip := FabTip{ text: "Extrusion height (negative extrudes downward; on a 3D object surface, negative subtracts and positive unions)"
                            sp_height := mod.widgets.ValueInput{width: 104 height: theme.prop_row_height label: "Height" a11y: {label: "Extrude height"} min: -400.0 max: 400.0 step: 1.0 precision: 1 suffix: " mm"}
                        }
                        sp_curve_group := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            VSep{}
                            sp_loft_tip := FabTip{ text: "Loft: build a smooth 3D solid or sheet through two or more selected splines (works across sketches and open or closed profiles)"
                                sp_loft := BarIconBtn{ a11y: {label: "Loft"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_loft.svg") } }
                            }
                            sp_sweep_tip := FabTip{ text: "Sweep: sweep a closed profile along an open, closed, or projected rail (select profile then click rail, or select both)"
                                sp_sweep := BarIconBtn{ a11y: {label: "Sweep"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_sweep.svg") } }
                            }
                            sp_sweep_accent_tip := FabTip{ visible: false text: "Sweep: click any open, closed, or projected rail curve in the viewport · Esc to cancel"
                                sp_sweep_accent := BarIconBtnAccent{ a11y: {label: "Sweep (picking rail)"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_sweep.svg") } }
                            }
                            sp_lathe_tip := FabTip{ text: "Revolve: revolves the selected spline(s) as a profile around the vertical Z axis"
                                sp_lathe := BarIconBtn{ a11y: {label: "Revolve"} draw_icon +: { svg: crate_resource("self://resources/icons/prim_revolve.svg") } }
                            }
                        }
                        sp_lathe_wall_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            sp_lathe_wall_sep := VSep{}
                            FabTip{ text: "Revolve wall thickness (+ outward, - inward, 0 mm: closed solid; drag the handle beside the spline to adjust live)"
                                la_wall := mod.widgets.ValueInput{width: 112 height: theme.prop_row_height label: "Wall" a11y: {label: "Revolve wall thickness"} min: -50.0 max: 50.0 step: 0.2 precision: 1 suffix: " mm"}
                            }
                        }
                        sp_project_wrap := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            VSep{}
                            FabTip{ text: "Project: drape the selected 2D shape or spline onto any 3D object's surface (flat or irregular/curved), ready to extrude off the surface"
                                sp_project := BarIconBtn{ a11y: {label: "Project"} draw_icon +: { svg: crate_resource("self://resources/icons/curve_project.svg") } }
                            }
                        }
                        sp_proj_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            mod.widgets.FabButtonGroup{
                                a11y: {role: "radio_group" label: "Projected extrusion cap style"}
                                FabTip{ text: "Conformal: extrude uniformly along the curved 3D surface"
                                    sp_proj_conformal := mod.widgets.FabSegmentTab{ text: "Conformal" a11y: {label: "Conformal"} }
                                }
                                FabTip{ text: "Flat cap: extrude off the curved surface to a flat top face"
                                    sp_proj_flat := mod.widgets.FabSegmentTab{ text: "Flat cap" a11y: {label: "Flat cap"} }
                                }
                            }
                            FabTip{ text: "Unproject: remove the 3D surface projection and return the shape to its sketch plane"
                                sp_unproject := BarIconBtn{ a11y: {label: "Unproject"} draw_icon +: { svg: crate_resource("self://resources/icons/curve_unproject.svg") } }
                            }
                        }
                        sp_slice_wrap := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            VSep{}
                            sp_slice_tip := FabTip{ text: "Slice: cut the selected or overlapping 3D object(s) along the selected spline or drawing shape into separate pieces"
                                sp_slice := BarIconBtn{ a11y: {label: "Slice"} draw_icon +: { svg: crate_resource("self://resources/icons/cut_plane.svg") } }
                            }
                            sp_slice_accent_tip := FabTip{ visible: false text: "Slice: cut the selected or overlapping 3D object(s) along the selected spline or drawing shape into separate pieces"
                                sp_slice_accent := BarIconBtnAccent{ a11y: {label: "Slice"} draw_icon +: { svg: crate_resource("self://resources/icons/cut_plane.svg") } }
                            }
                        }
                        sp_array_wrap := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            VSep{}
                            FabTip{ text: "Array: repeat selected 2D shapes or splines in a line, grid, or circular pattern"
                                sp_array := BarIconBtn{ a11y: {label: "Array"} draw_icon +: { svg: crate_resource("self://resources/icons/array.svg") } }
                            }
                        }
                    }
                    // The selected extrusion or loft: height/taper/rotation (for extrusions),
                    // independent top & bottom bevel/chamfer controls, and Convert to spline.
                    bevel_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Extrusion"}
                        ex_end_group := View{
                            visible: false
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 6
                            ex_end_label := mod.widgets.FabLabelSmall{ text: "Extruded shape" draw_text +: { color: fab.color_text_dim } }
                            FabTip{ text: "Convert this extruded top shape into an editable vector spline (lets you manipulate vectors and chain further extrusions)"
                                ex_to_spline_accent := mod.widgets.FabButtonAccent{ text: "To spline" height: theme.prop_row_height padding: Inset{left: 12 right: 12} }
                            }
                            VSep{}
                        }
                        ex_shape_group := View{
                            width: Fit{max: FitBound.Rel{base: Base.Line factor: 1.0}} height: Fit flow: Flow.Right{wrap: true row_align: RowAlign.Center} wrap_spacing: 4 spacing: 4
                            ex_height_tip := FabTip{ text: "How high the spline is raised (negative extrudes downward; the arrow on the part sets it too)"
                                ex_height := mod.widgets.ValueInput{width: 108 height: theme.prop_row_height label: "Height" a11y: {label: "Extrusion height"} min: -400.0 max: 400.0 step: 0.5 precision: 1 suffix: " mm"}
                            }
                            ex_taper_tip := FabTip{ text: "Scale of the extruded top shape relative to the base (100%: straight)"
                                ex_taper := mod.widgets.ValueInput{width: 96 height: theme.prop_row_height label: "Taper" a11y: {label: "Extrusion taper"} min: 5.0 max: 800.0 step: 5.0 precision: 0 suffix: "%"}
                            }
                            ex_twist_tip := FabTip{ text: "Rotation of the extruded top shape about its center (twist)"
                                ex_twist := mod.widgets.ValueInput{width: 96 height: theme.prop_row_height label: "Rotate" a11y: {label: "Extruded end rotation"} min: -360.0 max: 360.0 step: 5.0 precision: 0 suffix: "°"}
                            }
                            ex_shape_sep := VSep{}
                        }
                        ex_bevels_group := View{
                            width: Fit{max: FitBound.Rel{base: Base.Line factor: 1.0}} height: Fit flow: Flow.Right{wrap: true row_align: RowAlign.Center} wrap_spacing: 4 spacing: 4
                            FabTip{ text: "Top edge bevel or chamfer size (0: sharp; drag below 0 or drag the edge handle up to switch between bevel and chamfer)"
                                ex_top := mod.widgets.ValueInput{width: 148 height: theme.prop_row_height label: "Top bevel" a11y: {label: "Top bevel"} min: -100.0 max: 100.0 step: 0.2 precision: 1 suffix: " mm"}
                            }
                            FabTip{ text: "Bottom edge bevel or chamfer size (0: sharp; drag below 0 or drag the edge handle down to switch between bevel and chamfer)"
                                ex_bottom := mod.widgets.ValueInput{width: 168 height: theme.prop_row_height label: "Bottom bevel" a11y: {label: "Bottom bevel"} min: -100.0 max: 100.0 step: 0.2 precision: 1 suffix: " mm"}
                            }
                        }
                        ex_spline_group := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                            VSep{}
                            FabTip{ text: "Convert the extruded top shape into an editable spline (switches this extrusion to a loft while preserving bevel and chamfer properties)"
                                ex_to_spline := mod.widgets.FabButton{ text: "To spline" height: theme.prop_row_height }
                            }
                        }
                    }
                    // Interactive Object Array bar (Line / Grid / Circular for 2D shapes and 3D objects).
                    array_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Object array"}
                        ar_label := mod.widgets.FabLabelSmall{ text: "Array" margin: Inset{right: 4} draw_text +: { color: fab.color_text_dim } }
                        mod.widgets.FabButtonGroup{
                            a11y: {role: "radio_group" label: "Array pattern"}
                            FabTip{ text: "Linear array along a line"
                                ar_line := mod.widgets.FabSegmentTab{ text: "Line" a11y: {label: "Line array"} }
                            }
                            FabTip{ text: "Rectangular 2D or 3D stacked grid array"
                                ar_grid := mod.widgets.FabSegmentTab{ text: "Grid" a11y: {label: "Grid array"} }
                            }
                            FabTip{ text: "Circular radial array around a pivot"
                                ar_circular := mod.widgets.FabSegmentTab{ text: "Circular" a11y: {label: "Circular array"} }
                            }
                        }
                        VSep{}
                        ar_line_group := View{
                            width: Fit{max: FitBound.Rel{base: Base.Line factor: 1.0}} height: Fit flow: Flow.Right{wrap: true row_align: RowAlign.Center} wrap_spacing: 4 spacing: 4
                            FabTip{ text: "Total number of copies (including the original)"
                                ar_count := mod.widgets.ValueInput{ width: 88 height: theme.prop_row_height label: "Count" a11y: {label: "Line count"} min: 2.0 max: 64.0 step: 1.0 precision: 0 suffix: "" }
                            }
                            FabTip{ text: "X spacing between consecutive copies"
                                ar_dx := mod.widgets.ValueInput{ width: 96 height: theme.prop_row_height label: "X" a11y: {label: "Line X step"} min: -400.0 max: 400.0 step: 1.0 precision: 1 suffix: " mm" }
                            }
                            FabTip{ text: "Y spacing between consecutive copies"
                                ar_dy := mod.widgets.ValueInput{ width: 96 height: theme.prop_row_height label: "Y" a11y: {label: "Line Y step"} min: -400.0 max: 400.0 step: 1.0 precision: 1 suffix: " mm" }
                            }
                            ar_dz_tip := FabTip{ text: "Z spacing between consecutive copies"
                                ar_dz := mod.widgets.ValueInput{ width: 96 height: theme.prop_row_height label: "Z" a11y: {label: "Line Z step"} min: -400.0 max: 400.0 step: 1.0 precision: 1 suffix: " mm" }
                            }
                        }
                        ar_grid_group := View{
                            visible: false
                            width: Fit{max: FitBound.Rel{base: Base.Line factor: 1.0}} height: Fit flow: Flow.Right{wrap: true row_align: RowAlign.Center} wrap_spacing: 4 spacing: 4
                            FabTip{ text: "Number of columns along X"
                                ar_cols := mod.widgets.ValueInput{ width: 72 height: theme.prop_row_height label: "Cols" a11y: {label: "Grid columns"} min: 1.0 max: 20.0 step: 1.0 precision: 0 suffix: "" }
                            }
                            FabTip{ text: "Number of rows along Y"
                                ar_rows := mod.widgets.ValueInput{ width: 72 height: theme.prop_row_height label: "Rows" a11y: {label: "Grid rows"} min: 1.0 max: 20.0 step: 1.0 precision: 0 suffix: "" }
                            }
                            ar_layers_tip := FabTip{ text: "Number of stacked layers along Z"
                                ar_layers := mod.widgets.ValueInput{ width: 82 height: theme.prop_row_height label: "Layers" a11y: {label: "Grid layers"} min: 1.0 max: 20.0 step: 1.0 precision: 0 suffix: "" }
                            }
                            VSep{}
                            FabTip{ text: "X spacing between columns"
                                ar_sx := mod.widgets.ValueInput{ width: 88 height: theme.prop_row_height label: "X" a11y: {label: "Grid X spacing"} min: -400.0 max: 400.0 step: 1.0 precision: 1 suffix: " mm" }
                            }
                            FabTip{ text: "Y spacing between rows"
                                ar_sy := mod.widgets.ValueInput{ width: 88 height: theme.prop_row_height label: "Y" a11y: {label: "Grid Y spacing"} min: -400.0 max: 400.0 step: 1.0 precision: 1 suffix: " mm" }
                            }
                            ar_sz_tip := FabTip{ text: "Z spacing between stacked layers"
                                ar_sz := mod.widgets.ValueInput{ width: 88 height: theme.prop_row_height label: "Z" a11y: {label: "Grid Z spacing"} min: -400.0 max: 400.0 step: 1.0 precision: 1 suffix: " mm" }
                            }
                        }
                        ar_circ_group := View{
                            visible: false
                            width: Fit{max: FitBound.Rel{base: Base.Line factor: 1.0}} height: Fit flow: Flow.Right{wrap: true row_align: RowAlign.Center} wrap_spacing: 4 spacing: 4
                            FabTip{ text: "Total number of copies around the circle"
                                ar_ccount := mod.widgets.ValueInput{ width: 88 height: theme.prop_row_height label: "Count" a11y: {label: "Circular count"} min: 2.0 max: 64.0 step: 1.0 precision: 0 suffix: "" }
                            }
                            FabTip{ text: "Distance from circular pivot to the original object"
                                ar_radius := mod.widgets.ValueInput{ width: 102 height: theme.prop_row_height label: "Radius" a11y: {label: "Circular radius"} min: 1.0 max: 500.0 step: 1.0 precision: 1 suffix: " mm" }
                            }
                            FabTip{ text: "Total angular span (360° distributes evenly around the full circle)"
                                ar_angle := mod.widgets.ValueInput{ width: 98 height: theme.prop_row_height label: "Angle" a11y: {label: "Circular sweep angle"} min: -360.0 max: 360.0 step: 15.0 precision: 0 suffix: "°" }
                            }
                            ar_axis_group := mod.widgets.FabButtonGroup{
                                a11y: {role: "radio_group" label: "Circular array axis"}
                                FabTip{ text: "Revolve array around X axis"
                                    ar_ax_x := mod.widgets.FabSegmentTab{ text: "X" a11y: {label: "Axis X"} }
                                }
                                FabTip{ text: "Revolve array around Y axis"
                                    ar_ax_y := mod.widgets.FabSegmentTab{ text: "Y" a11y: {label: "Axis Y"} }
                                }
                                FabTip{ text: "Revolve array around Z axis"
                                    ar_ax_z := mod.widgets.FabSegmentTab{ text: "Z" a11y: {label: "Axis Z"} }
                                }
                            }
                            FabTip{ text: "Rotate copies to follow the circular angle (off keeps original orientation)"
                                ar_rotate := mod.widgets.FabSegmentTab{ text: "Rotate" a11y: {label: "Rotate copies"} }
                            }
                        }
                        ar_copy_sep := VSep{}
                        ar_copy_group := mod.widgets.FabButtonGroup{
                            a11y: {role: "radio_group" label: "Copy mode"}
                            FabTip{ text: "Linked clones: share the source script so edits apply to all copies"
                                ar_linked := mod.widgets.FabSegmentTab{ text: "Linked" a11y: {label: "Linked clones"} }
                            }
                            FabTip{ text: "Full copies: independent copies you can edit individually"
                                ar_full_copy := mod.widgets.FabSegmentTab{ text: "Full copy" a11y: {label: "Full copies"} }
                            }
                        }
                        VSep{}
                        FabTip{ text: "Commit array copies in one undoable step (Enter)"
                            ar_apply := mod.widgets.FabButtonAccent{ text: "Apply" height: theme.prop_row_height padding: Inset{left: 12 right: 12} }
                        }
                        FabTip{ text: "Cancel array preview (Esc)"
                            ar_cancel := mod.widgets.FabButton{ text: "Cancel" height: theme.prop_row_height }
                        }
                    }
                    // Contextual bar when one or more linked instances (e.g. from an Array or
                    // Linked Duplicate) are selected: converts them in-place into full copies.
                    instance_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 6
                        a11y: {label: "Linked instance actions"}
                        inst_label := mod.widgets.FabLabelSmall{ text: "Linked instance" draw_text +: { color: fab.color_text_dim } }
                        FabTip{ text: "Turn selected linked instance(s) into independent full copies so they can be edited individually"
                            inst_make_real := mod.widgets.FabButton{ text: "Make real" height: theme.prop_row_height padding: Inset{left: 10 right: 10} }
                        }
                    }
                    // Contextual boolean composition options whenever selected 3D object(s)
                    // overlap other 3D objects on the plate. Clicking Combine / Subtract /
                    // Intersect lets the user click the actual target object next in 3D.
                    merge_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 6
                        a11y: {label: "Overlapping object actions"}
                        merge_count := mod.widgets.FabLabelSmall{ text: "" margin: Inset{right: 2} draw_text +: { color: fab.color_text_dim } }
                        mod.widgets.FabButtonGroup{
                            a11y: {role: "radio_group" label: "Boolean operation"}
                            merge_combine_tip := FabTip{ text: "Combine (union): join the selected object with the target (B to cycle)"
                                merge_combine := mod.widgets.FabModeTab{ independent: true text: "Combine" a11y: {label: "Combine"} }
                            }
                            merge_subtract_tip := FabTip{ text: "Subtract: subtract the selected object from the clicked target (B to cycle)"
                                merge_subtract := mod.widgets.FabModeTab{ independent: true text: "Subtract" a11y: {label: "Subtract"} }
                            }
                            merge_intersect_tip := FabTip{ text: "Intersect: keep only the shared volume with the target (B to cycle)"
                                merge_intersect := mod.widgets.FabModeTab{ independent: true text: "Intersect" a11y: {label: "Intersect"} }
                            }
                        }
                        merge_cancel_tip := FabTip{ text: "Cancel boolean mode (Esc)"
                            visible: false
                            merge_cancel := mod.widgets.FabButton{ text: "Cancel" height: theme.prop_row_height }
                        }
                    }
                    // The selected merged object's intersection seam bevel / chamfer control
                    // (matching the extrusion bevel bar's Round / Chamfer UX).
                    seam_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Intersection bevel"}
                        FabTip{ text: "Bevel size along the merged objects' intersection line (0: sharp intersection)"
                            seam_val := mod.widgets.ValueInput{width: 148 height: theme.prop_row_height label: "Intersection" a11y: {label: "Intersection bevel"} min: 0.0 max: 200.0 step: 0.2 precision: 1 suffix: " mm"}
                        }
                        mod.widgets.FabButtonGroup{
                            a11y: {role: "radio_group" label: "Intersection bevel style"}
                            FabTip{ text: "Round intersection line (fillet)"
                                seam_round := mod.widgets.FabSegmentTab{ text: "Round" a11y: {label: "Round intersection"} }
                            }
                            FabTip{ text: "Chamfered intersection line"
                                seam_chamfer := mod.widgets.FabSegmentTab{ text: "Chamfer" a11y: {label: "Chamfer intersection"} }
                            }
                        }
                        FabTip{ text: "Reset intersection bevel back to sharp (0.0 mm)"
                            seam_reset := mod.widgets.FabButton{ text: "Reset" height: theme.prop_row_height visible: false }
                        }
                    }
                    // Contextual bar for picked edges / faces / features and live pick commands
                    // (Round, Chamfer, Pull, Hole, Shell, Offset, Mirror).
                    pick_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 6 top: 3 bottom: 3}
                        spacing: 4
                        a11y: {label: "Selection actions"}
                        pk_label := mod.widgets.FabLabelSmall{ text: "" margin: Inset{right: 2} draw_text +: { color: fab.color_text_dim } }
                        pk_val_tip := FabTip{
                            visible: false
                            text: "Bevel or command value in mm (drag to scrub or type a number)"
                            pk_val := mod.widgets.ValueInput{width: 142 height: theme.prop_row_height label: "Round" a11y: {label: "Command value"} min: 0.0 max: 50.0 step: 0.1 precision: 1 suffix: " mm"}
                        }
                        pk_style_group := mod.widgets.FabButtonGroup{
                            visible: false
                            width: Fit{max: FitBound.Rel{base: Base.Line factor: 1.0}}
                            flow: Flow.Right{wrap: true row_align: RowAlign.Center}
                            wrap_spacing: 2
                            a11y: {role: "radio_group" label: "Bevel style"}
                            FabTip{ text: "Round (circular G1 fillet) on the selected edge(s)"
                                pk_mode_round := mod.widgets.FabSegmentTab{ independent: true text: "Round" a11y: {label: "Round mode"} }
                            }
                            pk_mode_chordal_tip := FabTip{ visible: false text: "Chordal fillet (constant width across the blend)"
                                pk_mode_chordal := mod.widgets.FabSegmentTab{ independent: true text: "Chordal" a11y: {label: "Chordal mode"} }
                            }
                            pk_mode_g2_tip := FabTip{ visible: false text: "G2 curvature-continuous smooth fillet"
                                pk_mode_g2 := mod.widgets.FabSegmentTab{ independent: true text: "G2" a11y: {label: "G2 mode"} }
                            }
                            pk_mode_g3_tip := FabTip{ visible: false text: "G3 torsion-continuous ultra-smooth fillet"
                                pk_mode_g3 := mod.widgets.FabSegmentTab{ independent: true text: "G3" a11y: {label: "G3 mode"} }
                            }
                            FabTip{ text: "Chamfer (bevel) the selected edge(s)"
                                pk_mode_chamfer := mod.widgets.FabSegmentTab{ independent: true text: "Chamfer" a11y: {label: "Chamfer mode"} }
                            }
                        }
                        pk_tension_tip := FabTip{
                            visible: false
                            text: "Bevel profile tension for G2/G3 fillets (0.05 flat to 0.95 tight; 0.50 balanced)"
                            pk_tension := mod.widgets.ValueInput{width: 124 height: theme.prop_row_height label: "Tension" a11y: {label: "Bevel tension"} min: 0.05 max: 0.95 step: 0.05 precision: 2}
                        }
                        pk_round_tip := FabTip{ visible: false text: "Round (fillet) the selected edge(s)"
                            pk_round := mod.widgets.FabButton{ text: "Round" height: theme.prop_row_height }
                        }
                        pk_chamfer_tip := FabTip{ visible: false text: "Chamfer (bevel) the selected edge(s)"
                            pk_chamfer := mod.widgets.FabButton{ text: "Chamfer" height: theme.prop_row_height }
                        }
                        pk_pull_tip := FabTip{ visible: false text: "Pull or push the selected flat face"
                            pk_pull := mod.widgets.FabButton{ text: "Pull" height: theme.prop_row_height }
                        }
                        pk_shell_tip := FabTip{ visible: false text: "Hollow out the part, leaving the selected face(s) open"
                            pk_shell := mod.widgets.FabButton{ text: "Shell" height: theme.prop_row_height }
                        }
                        pk_done_tip := FabTip{ visible: false text: "Finish command (Esc)"
                            pk_done := mod.widgets.FabButtonAccent{ text: "Done" height: theme.prop_row_height padding: Inset{left: 10 right: 10} }
                        }
                        pk_clear_tip := FabTip{ visible: false text: "Clear selection (Esc)"
                            pk_clear := ViewButton{ a11y: {label: "Clear selection"} draw_icon +: { svg: crate_resource("self://resources/icons/close.svg") } }
                        }
                    }
                    // Selected subobject of a composed/boolean object: composition mode options.
                    compose_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 6
                        a11y: {label: "Composition mode"}
                        compose_label := mod.widgets.FabLabelSmall{ text: "" margin: Inset{right: 2} draw_text +: { color: fab.color_text_dim } }
                        mod.widgets.FabButtonGroup{
                            a11y: {role: "radio_group" label: "Composition mode"}
                            cm_combine_tip := FabTip{ text: "Combine (union): join this subobject with the rest"
                                cm_combine := mod.widgets.FabModeTab{ text: "Combine" a11y: {label: "Combine"} }
                            }
                            cm_subtract_tip := FabTip{ text: "Subtract (difference): cut this subobject away from the rest"
                                cm_subtract := mod.widgets.FabModeTab{ text: "Subtract" a11y: {label: "Subtract"} }
                            }
                            cm_intersect_tip := FabTip{ text: "Intersect: keep only the volume shared with this subobject"
                                cm_intersect := mod.widgets.FabModeTab{ text: "Intersect" a11y: {label: "Intersect"} }
                            }
                        }
                        cm_swap_tip := FabTip{ text: "Swap which subobject is kept and which is subtracted (A − B ↔ B − A)"
                            visible: false
                            cm_swap := mod.widgets.FabButton{ text: "Swap" height: theme.prop_row_height }
                        }
                    }
                    // Arrange: the room it keeps between parts, and the button that arranges them all.
                    arrange_bar := ToolRow{
                        visible: false
                        padding: Inset{left: 8 right: 8 top: 3 bottom: 3}
                        spacing: 6
                        a11y: {label: "Arrange"}
                        FabTip{ text: "The gap Arrange keeps between parts"
                            arrange_gap := mod.widgets.ValueInput{width: 110 height: theme.prop_row_height label: "Gap" a11y: {label: "Arrange gap"} min: 0.0 max: 0.0 step: 0.5 precision: 1 suffix: " mm"}
                        }
                        FabTip{ text: "Arrange every part on the plate with this gap"
                            arrange_go := mod.widgets.FabButtonAccent{ text: "Arrange" height: theme.prop_row_height padding: Inset{left: 12 right: 12} }
                        }
                    }
                    // Measure Fit: turn the fitted part a quarter, or clear the fit.
                    fit_bar := ToolRow{
                        visible: false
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
                    margin: Inset{left: 112 bottom: 8}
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
            padding: Inset{left: 12 right: 12 top: 44}
            card := mod.widgets.FabJobCard{ width: 620 }
            jobs := mod.widgets.FabJobList{ width: 620 }
        }

        // ---- Product: build steps & product shot progress ----
        product_ui := View{
            visible: false
            new_batch: true
            width: Fill
            height: Fill
            flow: Down
            align: Align{x: 1.0 y: 0.0}
            padding: Inset{left: 8 right: 8 top: #(crate::ui::area_notch::TOOLBAR_H + 8.0) bottom: 8}
            spacing: 4
            // the shot's progress while it traces
            shot_row := Float{
                visible: false
                padding: Inset{left: 8 right: 8 top: 4 bottom: 4}
                shot_progress := mod.widgets.FabLabel{ text: "" }
            }
            // the build instructions: the plan's steps one at a time
            steps := Float{
                visible: false
                flow: Right
                spacing: 2
                padding: Inset{left: 2 right: 2 top: 2 bottom: 2}
                align: Align{y: 0.5}
                prev := mod.widgets.FabFlatButton{
                    height: 22
                    padding: Inset{left: 8 right: 8 top: 0 bottom: 0}
                    draw_text +: { color: fab.color_text_dim }
                    text: "Back"
                }
                step_label := mod.widgets.FabLabel{ text: "" padding: Inset{left: 6 right: 6} }
                next := mod.widgets.FabFlatButton{
                    height: 22
                    padding: Inset{left: 8 right: 8 top: 0 bottom: 0}
                    draw_text +: { color: fab.color_text_dim }
                    text: "Next"
                }
            }
        }

        // ---- Pose (FK/IK) contextual bar: visible in both Design and Product modes ----
        pose_ui := View{
            visible: false
            width: Fill
            height: Fit
            flow: Down
            align: Align{x: 0.5}
            padding: Inset{left: 58 right: 58 top: #(crate::ui::area_notch::TOOLBAR_H + 10.0)}
            pose_bar := ToolRow{
                visible: true
                padding: Inset{left: 6 right: 6 top: 3 bottom: 3}
                spacing: 4
                a11y: {label: "Pose kinematics"}
                mod.widgets.FabButtonGroup{
                    a11y: {role: "radio_group" label: "Pose mode"}
                    FabTip{ text: "Inverse Kinematics (I): drag any link directly, right-click a link to pin it, wheel adjusts depth"
                        pose_ik := mod.widgets.FabSegmentTab{ text: "IK" a11y: {label: "IK"} }
                    }
                    FabTip{ text: "Forward Kinematics (F): drag individual joint rings, slider tracks, or ball gimbals"
                        pose_fk := mod.widgets.FabSegmentTab{ text: "FK" a11y: {label: "FK"} }
                    }
                }
                VSep{}
                FabTip{ text: "Select a joint to inspect, scrub, or lock"
                    pose_joint_btn := mod.widgets.FabDropdownButton{
                        height: theme.prop_row_height
                        tag: @fab_pose_joints
                        owner: @fab_pose_joints
                        a11y: {label: "Joint"}
                        label +: { text: "Joint" }
                    }
                }
                pose_scalar_wrap := View{
                    visible: false
                    width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                    FabTip{ text: "Joint angle (°) or travel (mm): drag to scrub or click to type"
                        pose_val := mod.widgets.ValueInput{ width: 112 height: theme.prop_row_height label: "Angle" a11y: {label: "Joint value"} min: -360.0 max: 360.0 step: 1.0 precision: 1 suffix: "°" }
                    }
                }
                pose_ball_wrap := View{
                    visible: false
                    width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                    FabTip{ text: "Ball joint swing X (°)"
                        pose_bx := mod.widgets.ValueInput{ width: 78 height: theme.prop_row_height label: "X" a11y: {label: "Ball swing X"} min: -180.0 max: 180.0 step: 1.0 precision: 1 suffix: "°" }
                    }
                    FabTip{ text: "Ball joint swing Y (°)"
                        pose_by := mod.widgets.ValueInput{ width: 78 height: theme.prop_row_height label: "Y" a11y: {label: "Ball swing Y"} min: -180.0 max: 180.0 step: 1.0 precision: 1 suffix: "°" }
                    }
                    FabTip{ text: "Ball joint twist (°)"
                        pose_bt := mod.widgets.ValueInput{ width: 82 height: theme.prop_row_height label: "Tw" a11y: {label: "Ball twist"} min: -180.0 max: 180.0 step: 1.0 precision: 1 suffix: "°" }
                    }
                }
                pose_lock_tip := FabTip{ text: "Lock this joint so IK holds its current position (L)"
                    pose_lock := mod.widgets.FabSegmentTab{
                        height: theme.prop_row_height
                        independent: true
                        text: "Lock"
                        padding: Inset{left: 8 right: 8 top: 0 bottom: 0}
                        a11y: {label: "Lock joint"}
                        draw_bg +: { color_active: fab.color_button_active }
                        draw_text +: { color_active: fab.color_text_on_accent }
                    }
                }
                pose_unpin_wrap := View{
                    visible: false
                    width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                    VSep{}
                    FabTip{ text: "Clear all pinned links"
                        pose_unpin := mod.widgets.FabButton{ text: "Unpin" height: theme.prop_row_height }
                    }
                }
                VSep{}
                FabTip{ text: "Reset all joints to their rest pose (R)"
                    pose_reset := mod.widgets.FabButton{ text: "Reset" height: theme.prop_row_height }
                }
            }
        }

        // ---- always ----
        render_row := View{
            width: Fill
            height: Fit
            flow: Down
            // The 3D view's toolbar, as every editor's: the area's editor selector (the notch
            // layer draws it at the bar's left end), the mode button group (Design, Print with
            // sub-modes, Product with sub-modes) followed by a vertical rule, then the active
            // mode's own controls; at its right end the render mode and View options.
            // A held job keeps only the mode (it has no other look); Mechanics has its own bar.
            modes_row := mod.widgets.FabEditorBar{
                // (a solid bar over the view, as every editor's toolbar)
                // Leftmost item: 3D mode switch (Design / Print [sub-modes] / Product [sub-modes]),
                // separated from the mode's controls by a vertical rule.
                mode_group := mod.widgets.FabViewportModeGroup{}
                mode_rule := mod.widgets.FabVRule{}
                // What changes parts: Modify (the selected part's features and shape edits, handled
                // for the app in `main`) and Drop to plate.
                create_card := View{
                    width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 1
                    FabTip{ text: "Change the selected part: add a feature, cut it flat or along a plane, split it, or add print settings"
                        modify := mod.widgets.FabDropdownButton{ a11y: {label: "Modify"}
                            tag: @fab_modify
                            owner: @fab_modify
                            height: 24
                            label +: { text: "Modify" }
                        }
                    }
                    // the selected part down onto the bed (Print workflow only)
                    drop_part_tip := FabTip{ visible: false text: "Drop to plate: sit the selected part on the bed"
                        drop_part := ViewButton{ a11y: {label: "Drop to plate"} draw_icon +: { svg: crate_resource("self://resources/icons/drop.svg") } }
                    }
                }
                // Pick kind filter (granular Vertex -> Edge -> Face/Feature -> Body -> Any) in the 3D tab toolbar.
                pick_rule := mod.widgets.FabVRule{}
                pick_group := View{
                    width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 1
                    a11y: {role: "radio_group" label: "Pick filter"}
                    FabTip{ text: #(format!("Pick vertices ({}): corner vertices to round or chamfer (Shift-click to combine)", keymap::shortcut(Key::PickVertex)))
                        k_vertex := ViewToggle{ independent: true a11y: {label: "Pick vertices"} draw_icon +: { svg: crate_resource("self://resources/icons/pick_vertex.svg") } }
                    }
                    FabTip{ text: #(format!("Pick edges ({}): edges, or creases on field parts (Shift-click to combine)", keymap::shortcut(Key::PickEdge)))
                        k_edge := ViewToggle{ independent: true a11y: {label: "Pick edges"} draw_icon +: { svg: crate_resource("self://resources/icons/pick_edge.svg") } }
                    }
                    FabTip{ text: #(format!("Pick faces / features ({}): faces, or named features on field and mesh parts (Shift-click to combine)", keymap::shortcut(Key::PickFace)))
                        k_face := ViewToggle{ independent: true a11y: {label: "Pick faces / features"} draw_icon +: { svg: crate_resource("self://resources/icons/pick_face.svg") } }
                    }
                    FabTip{ text: #(format!("Pick bodies ({}): the whole solid under the pointer (Shift-click to combine)", keymap::shortcut(Key::PickBody)))
                        k_body := ViewToggle{ independent: true a11y: {label: "Pick bodies"} draw_icon +: { svg: crate_resource("self://resources/icons/pick_body.svg") } }
                    }
                    FabTip{ text: #(format!("Pick any ({}): vertex, edge, face, or feature under the pointer (Shift-click to combine)", keymap::shortcut(Key::PickAny)))
                        k_any := ViewToggle{ independent: true a11y: {label: "Pick any"} draw_icon +: { svg: crate_resource("self://resources/icons/pick_any.svg") } }
                    }
                }
                // Contextual Snap toggle in the 3D tab toolbar (shown only during sketching or
                // spline editing; reflects live active state, temporarily deactivating while Shift is held).
                snap_rule := mod.widgets.FabVRule{ visible: false }
                snap_tip := FabTip{
                    visible: false
                    text: "Snap: connect spline endpoints, snap to axes before crossing, and align points (hold Shift to temporarily disable)"
                    snap_toggle := ViewToggle{
                        independent: true
                        width: Fit
                        align: Align{x: 0.5 y: 0.5}
                        padding: Inset{left: 6 right: 8 top: 0 bottom: 0}
                        text: "Snap"
                        icon_walk: Walk{width: fab.icon_size height: fab.icon_size}
                        label_walk: Walk{width: Fit height: Fit margin: Inset{left: 5}}
                        label_align: Align{x: 0.0 y: 0.5}
                        a11y: {label: "Snap"}
                        draw_icon +: { svg: crate_resource("self://resources/icons/snap_magnet.svg") }
                        draw_text +: {
                            ink_centered: true
                            color: fab.color_toggle_ink
                            color_hover: fab.color_toggle_label_hover
                            color_down: fab.color_toggle_label_down
                            color_focus: fab.color_toggle_label_hover
                            color_active: fab.color_toggle_ink_active
                            text_style: theme.font_regular{font_size: fab.font_size_ui}
                        }
                    }
                }
                // Print mode Auto-arrange indicator/toggle in the 3D tab toolbar: visibly shows
                // when any parts are auto-arranged (`at: None`), never active in Design mode.
                auto_arrange_rule := mod.widgets.FabVRule{ visible: false }
                auto_arrange_tip := FabTip{
                    visible: false
                    text: "Auto-arrange: automatically pack parts on the print bed (click to toggle)"
                    auto_arrange_toggle := ViewToggle{
                        independent: true
                        width: Fit
                        align: Align{x: 0.5 y: 0.5}
                        padding: Inset{left: 6 right: 8 top: 0 bottom: 0}
                        text: "Auto-arrange"
                        icon_walk: Walk{width: fab.icon_size height: fab.icon_size}
                        label_walk: Walk{width: Fit height: Fit margin: Inset{left: 5}}
                        label_align: Align{x: 0.0 y: 0.5}
                        a11y: {label: "Auto-arrange"}
                        draw_icon +: { svg: crate_resource("self://resources/icons/arrange.svg") }
                        draw_text +: {
                            ink_centered: true
                            color: fab.color_toggle_ink
                            color_hover: fab.color_toggle_label_hover
                            color_down: fab.color_toggle_label_down
                            color_focus: fab.color_toggle_label_hover
                            color_active: fab.color_toggle_ink_active
                            text_style: theme.font_regular{font_size: fab.font_size_ui}
                        }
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
                            align: Align{x: 0.5 y: 0.5}
                            padding: Inset{left: 6 right: 8 top: 0 bottom: 0}
                            text: "Tests"
                            icon_walk: Walk{width: fab.icon_size height: fab.icon_size}
                            label_walk: Walk{width: Fit height: Fit margin: Inset{left: 5}}
                            label_align: Align{x: 0.0 y: 0.5}
                            a11y: {label: "Tests"}
                            draw_icon +: { svg: crate_resource("self://resources/icons/cut_box.svg") }
                            draw_text +: {
                                ink_centered: true
                                color: fab.color_toggle_ink
                                color_hover: fab.color_toggle_label_hover
                                color_down: fab.color_toggle_label_down
                                color_focus: fab.color_toggle_label_hover
                                color_active: fab.color_toggle_ink_active
                                text_style: theme.font_regular{font_size: fab.font_size_ui}
                            }
                        }
                    }
                }
                // Product mode controls: Case visibility and path-traced Product shot.
                product_bar := View{
                    visible: false
                    width: Fit height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                    FabTip{ text: "Case: show or hide the enclosure around the boards"
                        prod_case := mod.widgets.FabSegmentTab{
                            height: 24
                            independent: true
                            text: "Case"
                            padding: Inset{left: 10 right: 10 top: 0 bottom: 0}
                            a11y: {label: "Case"}
                            draw_bg +: { color_active: fab.color_button_active }
                            draw_text +: { color_active: fab.color_text_on_accent }
                        }
                    }
                    FabTip{ text: "Product shot: path-trace this studio view"
                        prod_shot := mod.widgets.FabSegmentTab{
                            height: 24
                            independent: true
                            text: "Product shot"
                            padding: Inset{left: 10 right: 10 top: 0 bottom: 0}
                            a11y: {label: "Product shot"}
                            draw_bg +: { color_active: fab.color_button_active }
                            draw_text +: { color_active: fab.color_text_on_accent }
                        }
                    }
                    prod_pose_tip := FabTip{ visible: false text: #(format!("{}: pose jointed models directly in the Product view", keymap::tooltip(Key::Pose)))
                        prod_pose := mod.widgets.FabSegmentTab{
                            height: 24
                            independent: true
                            text: "Pose"
                            padding: Inset{left: 10 right: 10 top: 0 bottom: 0}
                            a11y: {label: "Pose"}
                            draw_bg +: { color_active: fab.color_button_active }
                            draw_text +: { color_active: fab.color_text_on_accent }
                        }
                    }
                }
                // The view's options (what it shows, its framing, the filament colours) in their
                // flyout, at the bar's right end
                Filler{}
                // Analysis view filters (All / Overhangs / Thin walls / Flimsy / Gaps) on the right
                // alongside view-related options, shown only in Analysis mode.
                analysis_filters := mod.widgets.FabButtonGroup{
                    visible: false
                    a11y: {role: "radio_group" label: "Analysis filters"}
                    FabTip{ text: "All: combined printability risk across overhangs, thin walls, flimsy details, stability, gaps and mesh defects"
                        an_all := mod.widgets.FabModeTab{ text: "All" a11y: {label: "All"} }
                    }
                    FabTip{ text: "Overhangs: steep downward faces, long bridges, hanging tips and floating islands"
                        an_overhangs := mod.widgets.FabModeTab{ text: "Overhangs" a11y: {label: "Overhangs"} }
                    }
                    FabTip{ text: "Thin walls: walls and fine features below nozzle and two-perimeter thickness"
                        an_thin := mod.widgets.FabModeTab{ text: "Thin walls" a11y: {label: "Thin walls"} }
                    }
                    FabTip{ text: "Flimsy: slender pins, Z layer-line shear, thin necks, tipping stability and warping corners"
                        an_flimsy := mod.widgets.FabModeTab{ text: "Flimsy" a11y: {label: "Flimsy"} }
                    }
                    FabTip{ text: "Gaps: narrow slots that fuse shut, small holes, overlaps and mesh topology errors"
                        an_gaps := mod.widgets.FabModeTab{ text: "Gaps" a11y: {label: "Gaps"} }
                    }
                }
                analysis_pins_tip := FabTip{ visible: false text: "Pins: show or hide 3D printability warning pins in the viewport"
                    analysis_pins := mod.widgets.FabSegmentTab{
                        height: 24
                        independent: true
                        text: "Pins"
                        padding: Inset{left: 10 right: 10 top: 0 bottom: 0}
                        a11y: {label: "Pins"}
                        draw_bg +: { color_active: fab.color_button_active }
                        draw_text +: { color_active: fab.color_text_on_accent }
                    }
                }
                // why the colours shown are not what will print (a missing spool's colour, ...):
                // a warning mark, the reason in its tooltip
                colour_notice_tip := FabTip{
                    colour_notice := View{
                        visible: false width: 24 height: 24 align: Align{x: 0.5 y: 0.5}
                        cursor: MouseCursor.Hand
                        FabIconSmall{ icon_walk: Walk{width: 14 height: 14} draw_icon +: { color: fab.color_warning svg: crate_resource("self://resources/icons/warning.svg") } }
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
                FabTip{ text: "View options: lighting rigs, depth of field, X-Ray, filament colours, projection, framing, matcaps and slice display"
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
                margin: Inset{left: #(crate::ui::area_notch::TOOLBAR_MARGIN_X) top: 4}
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
            height: Fill
            flow: Down
            align: Align{x: 0.0 y: 1.0}
            // Bottom-left corner of the 3D viewport (`NAV_BOTTOM`, lifting above the slice playback card).
            padding: Inset{left: 8 bottom: 8}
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
        // View options' flyout: a card under its button at the toolbar's right end, organized into
        // foldable accordion sections (Display & camera, Matcap, and Slice when sliced). A press
        // outside it, Escape or the button again closes it.
        view_flyout := View{
            visible: false
            width: Fill height: Fill flow: Right
            align: Align{x: 1.0 y: 0.0}
            padding: Inset{top: #(crate::ui::area_notch::TOOLBAR_H + 4.0) right: #(crate::ui::area_notch::TOOLBAR_MARGIN_X + crate::ui::area_notch::TOOLBAR_END)}
            options_card := Float{
                width: 284 height: Fit flow: Down
                padding: 6 spacing: 4
                sec_lighting := OptionSection{
                    visible: false
                    header +: {hdr +: {title +: {text: "Lighting"}}}
                    body +: {
                        lighting_body := View{
                            visible: false
                            width: Fill height: Fit flow: Down spacing: 6
                            margin: Inset{top: 6 bottom: 2}
                            rig_group := mod.widgets.FabButtonGroup{
                                width: Fill height: Fit flow: Right{wrap: true} spacing: 2 wrap_spacing: 2
                                a11y: {role: "radio_group" label: "Light rig"}
                                FabTip{ text: "3-Point studio rig: warm-neutral softbox key, cool fill scrim, and back-right rim kicker"
                                    o_rig_three_point := OptionSeg{ text: "3-Point" a11y: {label: "3-Point lighting"} }
                                }
                                FabTip{ text: "Diffuse softbox cyclorama: even, wrap-around light tent illumination with minimal shadows"
                                    o_rig_diffuse := OptionSeg{ text: "Diffuse" a11y: {label: "Diffuse lighting"} }
                                }
                                FabTip{ text: "Dark editorial product table: softbox key and specular edge strips for glossy/metallic parts"
                                    o_rig_studio := OptionSeg{ text: "Studio" a11y: {label: "Studio lighting"} }
                                }
                                FabTip{ text: "Dramatic chiaroscuro: tight warm key disc and cool rim strip on a dark stage"
                                    o_rig_dramatic := OptionSeg{ text: "Dramatic" a11y: {label: "Dramatic lighting"} }
                                }
                                FabTip{ text: "Daylight: physical Preetham Sun & Sky dome"
                                    o_rig_daylight := OptionSeg{ text: "Daylight" a11y: {label: "Daylight"} }
                                }
                            }
                            o_rig_rot_row := OptionRow{
                                FabTip{ text: "Rotate the studio light rig horizontally around the product (degrees)"
                                    OptionFieldLabel{ text: "Rotation" }
                                }
                                o_rig_rot := OptionSlider{ min: -180.0 max: 180.0 step: 1.0 default: 0.0 precision: 0 }
                            }
                            o_exposure_row := OptionRow{
                                FabTip{ text: "Exposure trim in stops (EV); updates immediately without restarting path-tracing"
                                    OptionFieldLabel{ text: "Exposure" }
                                }
                                o_exposure := OptionSlider{ min: -2.0 max: 2.0 step: 0.05 default: 0.0 precision: 2 }
                            }
                            o_floor_row := OptionRow{
                                FabTip{ text: "Studio floor surface under the product (catches soft contact shadows, acrylic reflections, or backdrop shadow catcher)"
                                    OptionFieldLabel{ text: "Floor" }
                                }
                                floor_group := mod.widgets.FabButtonGroup{
                                    a11y: {role: "radio_group" label: "Studio floor"}
                                    FabTip{ text: "Matte cyclorama floor catching soft contact shadows"
                                        o_floor_matte := OptionSeg{ padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "Matte" a11y: {label: "Matte floor"} }
                                    }
                                    FabTip{ text: "Satin-gloss reflective acrylic tabletop with clearcoat"
                                        o_floor_reflective := OptionSeg{ padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "Reflective" a11y: {label: "Reflective floor"} }
                                    }
                                    FabTip{ text: "Invisible shadow catcher blending contact shadows onto the backdrop"
                                        o_floor_shadow := OptionSeg{ padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "Shadow" a11y: {label: "Shadow catcher floor"} }
                                    }
                                    FabTip{ text: "No studio floor (floating product)"
                                        o_floor_none := OptionSeg{ padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "None" a11y: {label: "No floor"} }
                                    }
                                }
                            }
                            OptionRow{
                                FabTip{ text: "Pair physical analytical softbox lights with the active studio rig for crisp specular catchlights and contact shadows"
                                    o_studio_lights := mod.widgets.FabCheckBox{ text: "Studio softboxes" a11y: {label: "Analytical studio softboxes"} }
                                }
                                Filler{}
                                FabTip{ text: "Load a custom OpenEXR (.exr) equirectangular HDRI environment map"
                                    o_hdri_load := mod.widgets.FabButton{
                                        width: Fit height: 20
                                        padding: Inset{left: 7 right: 7 top: 0 bottom: 0}
                                        text: "Load EXR…"
                                        a11y: {label: "Load OpenEXR HDRI"}
                                        draw_text +: { text_style: theme.font_regular{font_size: fab.font_size_small} }
                                    }
                                }
                                FabTip{ text: "Clear custom OpenEXR HDRI and return to the studio rig"
                                    o_hdri_clear := mod.widgets.FabButton{
                                        visible: false
                                        width: Fit height: 20
                                        padding: Inset{left: 6 right: 6 top: 0 bottom: 0}
                                        text: "Reset"
                                        a11y: {label: "Reset custom HDRI"}
                                        draw_text +: { text_style: theme.font_regular{font_size: fab.font_size_small} }
                                    }
                                }
                            }
                        }
                    }
                }
                sec_dof := OptionSection{
                    visible: false
                    header +: {hdr +: {title +: {text: "Depth of field"}}}
                    body +: {
                        dof_body := View{
                            visible: false
                            width: Fill height: Fit flow: Down spacing: 6
                            margin: Inset{top: 6 bottom: 2}
                            OptionRow{
                                FabTip{ text: "Enable physical thin-lens depth of field in Product shot"
                                    o_dof_enable := mod.widgets.FabCheckBox{ text: "Enable DOF" a11y: {label: "Enable depth of field"} }
                                }
                                Filler{}
                                FabTip{ text: "Click any point on the product in the viewport to lock crisp focus onto it"
                                    o_dof_pick := OptionSeg{
                                        padding: Inset{left: 7 right: 7 top: 0 bottom: 0}
                                        text: "Pick focus"
                                        a11y: {label: "Pick focus point"}
                                        draw_bg +: { color: fab.color_button }
                                    }
                                }
                                FabTip{ text: "Reset focus back to the camera target"
                                    o_dof_reset := mod.widgets.FabButton{
                                        width: Fit height: 20
                                        padding: Inset{left: 6 right: 6 top: 0 bottom: 0}
                                        text: "Auto"
                                        a11y: {label: "Reset focus to target"}
                                        draw_text +: { text_style: theme.font_regular{font_size: fab.font_size_small} }
                                    }
                                }
                            }
                            OptionRow{
                                FabTip{ text: "Quick lens aperture stops (smaller f-number = shallower focus and stronger background bokeh)"
                                    OptionFieldLabel{ text: "Aperture" }
                                }
                                fstop_group := mod.widgets.FabButtonGroup{
                                    a11y: {role: "radio_group" label: "Aperture stop"}
                                    o_f_14 := OptionSeg{ text: "1.4" a11y: {label: "f/1.4"} }
                                    o_f_20 := OptionSeg{ text: "2" a11y: {label: "f/2"} }
                                    o_f_28 := OptionSeg{ text: "2.8" a11y: {label: "f/2.8"} }
                                    o_f_40 := OptionSeg{ text: "4" a11y: {label: "f/4"} }
                                    o_f_80 := OptionSeg{ text: "8" a11y: {label: "f/8"} }
                                    o_f_16 := OptionSeg{ text: "16" a11y: {label: "f/16"} }
                                }
                            }
                            OptionRow{
                                FabTip{ text: "Fine aperture f-number (1.4 = creamy macro bokeh, 16 = deep focus)"
                                    OptionFieldLabel{ text: "f-stop" }
                                }
                                o_dof_fstop := OptionSlider{ min: 1.4 max: 16.0 step: 0.1 default: 2.8 precision: 1 }
                            }
                            OptionRow{
                                FabTip{ text: "Equivalent 35 mm focal length (longer lens narrows depth of field)"
                                    OptionFieldLabel{ text: "Focal mm" }
                                }
                                o_dof_focal := OptionSlider{ min: 24.0 max: 135.0 step: 1.0 default: 50.0 precision: 0 }
                            }
                            OptionRow{
                                FabTip{ text: "Shift the focus plane nearer (-) or farther (+) from the camera target"
                                    OptionFieldLabel{ text: "Focus shift" }
                                }
                                o_dof_focus := OptionSlider{ min: -0.5 max: 0.5 step: 0.01 default: 0.0 precision: 2 }
                            }
                            o_dof_focus_info := mod.widgets.FabLabelSmall{
                                width: Fill height: Fit
                                margin: Inset{left: 2 right: 2}
                                text: "Focus: auto (camera target)"
                                draw_text +: { color: fab.color_text_dim }
                            }
                            OptionRow{
                                FabTip{ text: "Artistic bokeh scale (1.0 = physically accurate 35 mm lens)"
                                    OptionFieldLabel{ text: "Bokeh" }
                                }
                                o_dof_bokeh := OptionSlider{ min: 0.5 max: 3.0 step: 0.05 default: 1.0 precision: 2 }
                            }
                            OptionRow{
                                FabTip{ text: "Aperture iris shape for out-of-focus highlights"
                                    OptionFieldLabel{ text: "Iris blades" }
                                }
                                blades_group := mod.widgets.FabButtonGroup{
                                    a11y: {role: "radio_group" label: "Iris blades"}
                                    o_blades_0 := OptionSeg{ padding: Inset{left: 7 right: 7 top: 0 bottom: 0} text: "Round" a11y: {label: "Round iris"} }
                                    o_blades_5 := OptionSeg{ padding: Inset{left: 8 right: 8 top: 0 bottom: 0} text: "5" a11y: {label: "5 iris blades"} }
                                    o_blades_6 := OptionSeg{ padding: Inset{left: 8 right: 8 top: 0 bottom: 0} text: "6" a11y: {label: "6 iris blades"} }
                                    o_blades_8 := OptionSeg{ padding: Inset{left: 8 right: 8 top: 0 bottom: 0} text: "8" a11y: {label: "8 iris blades"} }
                                }
                            }
                        }
                    }
                }
                sec_render := OptionSection{
                    visible: false
                    header +: {hdr +: {title +: {text: "Path tracing"}}}
                    body +: {
                        render_body := View{
                            visible: false
                            width: Fill height: Fit flow: Down spacing: 6
                            margin: Inset{top: 6 bottom: 2}
                            OptionRow{
                                FabTip{ text: "Target path-tracing samples per pixel for Product shot"
                                    OptionFieldLabel{ text: "Samples" }
                                }
                                spp_group := mod.widgets.FabButtonGroup{
                                    a11y: {role: "radio_group" label: "Path-tracing samples"}
                                    o_spp_64 := OptionSeg{ padding: Inset{left: 7 right: 7 top: 0 bottom: 0} text: "64" a11y: {label: "64 samples"} }
                                    o_spp_128 := OptionSeg{ padding: Inset{left: 7 right: 7 top: 0 bottom: 0} text: "128" a11y: {label: "128 samples"} }
                                    o_spp_256 := OptionSeg{ padding: Inset{left: 7 right: 7 top: 0 bottom: 0} text: "256" a11y: {label: "256 samples"} }
                                    o_spp_512 := OptionSeg{ padding: Inset{left: 7 right: 7 top: 0 bottom: 0} text: "512" a11y: {label: "512 samples"} }
                                }
                            }
                            OptionRow{
                                FabTip{ text: "Maximum path-tracing ray bounce depth (higher values enrich glass and inter-reflections)"
                                    OptionFieldLabel{ text: "Bounces" }
                                }
                                bounce_group := mod.widgets.FabButtonGroup{
                                    a11y: {role: "radio_group" label: "Max ray bounces"}
                                    o_bounce_4 := OptionSeg{ padding: Inset{left: 8 right: 8 top: 0 bottom: 0} text: "4" a11y: {label: "4 bounces"} }
                                    o_bounce_8 := OptionSeg{ padding: Inset{left: 8 right: 8 top: 0 bottom: 0} text: "8" a11y: {label: "8 bounces"} }
                                    o_bounce_12 := OptionSeg{ padding: Inset{left: 7 right: 7 top: 0 bottom: 0} text: "12" a11y: {label: "12 bounces"} }
                                    o_bounce_16 := OptionSeg{ padding: Inset{left: 7 right: 7 top: 0 bottom: 0} text: "16" a11y: {label: "16 bounces"} }
                                }
                            }
                            OptionRow{
                                FabTip{ text: "Clamp indirect bounce fireflies (0 = unbiased off; 10 = clean default)"
                                    OptionFieldLabel{ text: "Clamp" }
                                }
                                o_clamp_indirect := OptionSlider{ min: 0.0 max: 20.0 step: 0.5 default: 10.0 precision: 1 }
                            }
                            OptionRow{
                                FabTip{ text: "Inspect Beauty, Raw undenoised, Albedo AOV, Normal AOV, or Noise heatmap live without restarting samples"
                                    OptionFieldLabel{ text: "Pass" }
                                }
                                pass_group := mod.widgets.FabButtonGroup{
                                    width: Fill height: Fit flow: Right{wrap: true} spacing: 2 wrap_spacing: 2
                                    a11y: {role: "radio_group" label: "Render pass"}
                                    o_pass_beauty := OptionSeg{ padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "Beauty" a11y: {label: "Beauty pass"} }
                                    o_pass_raw := OptionSeg{ padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "Raw" a11y: {label: "Raw undenoised pass"} }
                                    o_pass_albedo := OptionSeg{ padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "Albedo" a11y: {label: "Albedo AOV"} }
                                    o_pass_normal := OptionSeg{ padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "Normal" a11y: {label: "Normal AOV"} }
                                    o_pass_noise := OptionSeg{ padding: Inset{left: 6 right: 6 top: 0 bottom: 0} text: "Noise" a11y: {label: "Noise heatmap"} }
                                }
                            }
                            OptionRow{
                                FabTip{ text: "Apply albedo-demodulated edge-preserving denoiser to the path-traced Product shot (toggles live without restarting samples)"
                                    o_denoise := mod.widgets.FabCheckBox{ text: "Denoise image" a11y: {label: "Denoise path-traced image"} }
                                }
                            }
                            OptionRow{
                                FabTip{ text: "Export linear 32-bit HDR OpenEXR with Beauty, Albedo, Normal, and Depth AOV channels"
                                    o_export_exr := mod.widgets.FabButton{
                                        width: Fit height: 22
                                        padding: Inset{left: 8 right: 8 top: 0 bottom: 0}
                                        text: "Export EXR…"
                                        a11y: {label: "Export OpenEXR HDR"}
                                        draw_text +: { text_style: theme.font_regular{font_size: fab.font_size_small} }
                                    }
                                }
                                FabTip{ text: "Export tonemapped Product shot as an 8-bit PNG image"
                                    o_export_png := mod.widgets.FabButton{
                                        width: Fit height: 22
                                        padding: Inset{left: 8 right: 8 top: 0 bottom: 0}
                                        text: "Export PNG…"
                                        a11y: {label: "Export PNG image"}
                                        draw_text +: { text_style: theme.font_regular{font_size: fab.font_size_small} }
                                    }
                                }
                            }
                        }
                    }
                }
                sec_display := OptionSection{
                    header +: {hdr +: {title +: {text: "Display & camera"}}}
                    body +: {
                        display_grid := View{
                            width: Fill height: Fit flow: Right{wrap: true} spacing: 2
                            margin: Inset{top: 6 bottom: 2}
                            FabTip{ text: #(keymap::tooltip(Key::Xray))
                                o_xray := OptionTile{ text: "X-Ray" a11y: {label: "X-Ray"} draw_icon +: { svg: crate_resource("self://resources/icons/xray.svg") } }
                            }
                            FabTip{ text: "Each part in the colour of the filament it prints with (off: the model's own colours)"
                                o_colours := OptionTile{ text: "Filament colours" a11y: {label: "Filament colours"} draw_icon +: { svg: crate_resource("self://resources/icons/palette.svg") } }
                            }
                            o_board_tip := FabTip{ text: "Show the circuit board in place: it is never printed or sliced"
                                o_board := OptionTile{ text: "Circuit board" a11y: {label: "Circuit board"} draw_icon +: { svg: crate_resource("self://resources/icons/board.svg") } }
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
                        }
                    }
                }
                sec_matcap := OptionSection{
                    header +: {hdr +: {title +: {text: "Matcap"}}}
                    body +: {
                        matcap_body := View{
                            visible: false
                            width: Fill height: Fit flow: Down spacing: 4
                            margin: Inset{top: 6 bottom: 2}
                            matcap_grid := View{
                                width: Fill height: Fit flow: Right{wrap: true} spacing: 2
                                a11y: {role: "radio_group" label: "Matcap"}
                                FabTip{ text: "No matcap: show standard viewport shading"
                                    o_mc_off := MatcapSwatch{ text: "Off" a11y: {label: "No Matcap"} draw_bg +: { matcap_kind: 0.0 } }
                                }
                                FabTip{ text: "Clay matcap: warm sculpting studio clay"
                                    o_mc_clay := MatcapSwatch{ text: "Clay" a11y: {label: "Clay Matcap"} draw_bg +: { matcap_kind: 1.0 } }
                                }
                                FabTip{ text: "Ceramic matcap: crisp white studio porcelain"
                                    o_mc_ceramic := MatcapSwatch{ text: "Ceramic" a11y: {label: "Ceramic Matcap"} draw_bg +: { matcap_kind: 2.0 } }
                                }
                                FabTip{ text: "Chrome matcap: studio reflection for checking curves and fillets"
                                    o_mc_chrome := MatcapSwatch{ text: "Chrome" a11y: {label: "Chrome Matcap"} draw_bg +: { matcap_kind: 3.0 } }
                                }
                                FabTip{ text: "Gold matcap: warm anodized metallic reflection"
                                    o_mc_gold := MatcapSwatch{ text: "Gold" a11y: {label: "Gold Matcap"} draw_bg +: { matcap_kind: 4.0 } }
                                }
                                FabTip{ text: "Red Wax matcap: translucent sculpting wax"
                                    o_mc_wax := MatcapSwatch{ text: "Red Wax" a11y: {label: "Red Wax Matcap"} draw_bg +: { matcap_kind: 5.0 } }
                                }
                                FabTip{ text: "Jade matcap: soft milky green jade"
                                    o_mc_jade := MatcapSwatch{ text: "Jade" a11y: {label: "Jade Matcap"} draw_bg +: { matcap_kind: 6.0 } }
                                }
                                FabTip{ text: "Zebra stripes: CAD surface continuity and curvature inspection"
                                    o_mc_zebra := MatcapSwatch{ text: "Zebra" a11y: {label: "Zebra Stripes"} draw_bg +: { matcap_kind: 7.0 } }
                                }
                                FabTip{ text: "Normals matcap: RGB view-space surface normals"
                                    o_mc_normals := MatcapSwatch{ text: "Normals" a11y: {label: "Normals Matcap"} draw_bg +: { matcap_kind: 8.0 } }
                                }
                                FabTip{ text: "Custom matcap image: click to use (or load a PNG, JPG, or WebP sphere)"
                                    o_mc_custom_wrap := View{
                                        width: 52 height: 54 flow: Overlay align: Align{x: 0.5 y: 0.0}
                                        o_mc_custom := MatcapSwatch{ text: "Image" a11y: {label: "Custom Matcap"} draw_bg +: { matcap_kind: 9.0 } }
                                        o_mc_custom_ball := View{
                                            visible: false
                                            width: 27 height: 27
                                            margin: Inset{top: 6.5}
                                            show_bg: true
                                            draw_bg +: {
                                                matcap_tex: texture_2d(float)
                                                pixel: fn() -> vec4f {
                                                    let p = self.pos * self.rect_size
                                                    let c = self.rect_size * 0.5
                                                    let r = min(c.x, c.y) - 0.5
                                                    let d = p - c
                                                    let dist = length(d)
                                                    let mask = smoothstep(r + 0.7, r - 0.7, dist)
                                                    if mask < 0.001 { return vec4(0.0, 0.0, 0.0, 0.0) }
                                                    let nx = clamp(d.x / r, -1.0, 1.0)
                                                    let ny = clamp((0.0 - d.y) / r, -1.0, 1.0)
                                                    let uv = vec2(nx * 0.49 + 0.5, 0.5 - ny * 0.49)
                                                    let col = self.matcap_tex.sample(uv).xyz
                                                    return vec4(col, mask)
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            matcap_foot := View{
                                width: Fill height: Fit flow: Right align: Align{y: 0.5}
                                padding: Inset{left: 2 right: 2}
                                Filler{}
                                FabTip{ text: "Load a custom spherical matcap image (PNG, JPG, WebP, BMP, QOI)"
                                    o_mc_load := mod.widgets.FabButton{
                                        width: Fit height: 20
                                        padding: Inset{left: 8 right: 8 top: 0 bottom: 0}
                                        text: "Load image…"
                                        a11y: {label: "Load matcap image"}
                                        draw_text +: { text_style: theme.font_regular{font_size: fab.font_size_small} }
                                    }
                                }
                            }
                        }
                    }
                }
                sec_slice := OptionSection{
                    visible: false
                    header +: {hdr +: {title +: {text: "Slice"}}}
                    body +: {
                        slice_grid := View{
                            visible: false
                            width: Fill height: Fit flow: Right{wrap: true} spacing: 2
                            margin: Inset{top: 6 bottom: 2}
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
                    }
                }
                notice := mod.widgets.FabLabelSmall{ visible: false width: Fill margin: Inset{left: 4 right: 4 top: 2} text: "" draw_text +: { color: fab.color_warning } }
            }
        }
        // Searchable system font family dropdown anchored under text_bar.tx_font_btn.
        font_flyout := View{
            visible: false
            width: Fill height: Fill flow: Overlay
            font_card := Float{
                width: 244 height: 312 flow: Down
                padding: Inset{left: 6 right: 6 top: 6 bottom: 6}
                spacing: 6
                font_search := mod.widgets.FabInput{
                    width: Fill height: theme.prop_row_height
                    empty_text: "Search fonts..."
                    a11y: {label: "Search fonts"}
                }
                font_empty := mod.widgets.FabLabelSmall{
                    visible: false
                    width: Fill height: Fit
                    margin: Inset{left: 6 right: 6 top: 4}
                    text: "No matching fonts"
                    draw_text +: { color: fab.color_text_dim }
                }
                font_list := PortalList{
                    width: Fill height: Fill flow: Down auto_tail: false drag_scrolling: false reuse_items: true
                    FontRow := View{
                        width: Fill height: 24 flow: Right align: Align{y: 0.5}
                        padding: Inset{left: 6 right: 8 top: 0 bottom: 0}
                        spacing: 6
                        cursor: MouseCursor.Hand
                        show_bg: true
                        draw_bg +: {
                            selected: instance(0.0)
                            hover: instance(0.0)
                            pixel: fn() {
                                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, fab.radius)
                                let bg = vec4(0.0, 0.0, 0.0, 0.0)
                                    .mix(fab.color_button_hover, self.hover)
                                    .mix(fab.color_selection_bg, self.selected)
                                sdf.fill(bg)
                                return sdf.result
                            }
                        }
                        animator: Animator{
                            hover: {
                                default: @off
                                off: AnimatorState{
                                    from: {all: Forward {duration: fab.anim_fast}}
                                    apply: { draw_bg: {hover: 0.0} }
                                }
                                on: AnimatorState{
                                    from: {all: Snap}
                                    apply: { draw_bg: {hover: 1.0} }
                                }
                            }
                        }
                        check_slot := View{
                            width: 12 height: 12 align: Align{x: 0.5 y: 0.5}
                            check := mod.widgets.FabIconSmall{
                                visible: false
                                icon_walk: Walk{width: 11 height: 11}
                                draw_icon +: {
                                    svg: crate_resource("self://resources/icons/check.svg")
                                    color: fab.color_accent
                                }
                            }
                        }
                        name := mod.widgets.FabLabel{ width: Fill height: Fit }
                    }
                }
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
    /// The mode button group (Design / Print / Product + sub-modes) and Test prints' toolbar
    /// group and sidebar (plate mode, test_mode, show_tests_ui, tests_shown, has_part, print rev,
    /// modeling, device kit, device step, analysis lens, hide_markers).
    tests: Option<(Option<PlateMode>, bool, bool, bool, bool, u64, bool, bool, Option<usize>, AnalysisLens, bool)>,
    /// Design's unified right sidebar card: Parts offered, Part offered, part selected, active tab, expanded, over a slice.
    part_side: Option<(bool, bool, bool, PartSideTab, bool, bool)>,
    /// Analysis mode's floating Printability sidebar state: (shown, expanded, errors, warnings, infos, can_repair, lens, picked_issue).
    analysis_side: Option<(bool, bool, usize, usize, usize, bool, AnalysisLens, Option<usize>)>,
    /// Cached `(left_pad, scroll_max_h)` for Analysis sidebar placement and scroll height cap.
    analysis_side_geom: Option<(f64, f64)>,
    /// The colours' warning mark beside View options (why they differ from the print's).
    colours: Option<(fab_plate::ColourMode, (usize, bool), bool, usize, bool, bool, crate::print::ColorBy, bool)>,
    /// The three Design tool buttons and the paint, shape, sculpt and force strips and their controls.
    tools: Option<ToolBarsKey>,
    /// Visibility of the see-through row.
    see_row: Option<bool>,
    /// Frame selected's and Drop's states (a part picked, plate editable, print workflow).
    part_actions: Option<(bool, bool, bool)>,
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
    analysis: bool,
    product: bool,
    lead: bool,
    print: PrintChrome,
    camera_pip: bool,
}


#[derive(Clone, Copy, PartialEq, Eq)]
enum MeasureBarMode {
    Measure(MeasureKind),
    Fit,
}

#[derive(Clone, Copy, PartialEq)]
struct ToolBarsKey {
    design: bool,
    /// Measure's contextual top bar (shown while Measure or Measure Fit is active).
    measure: Option<MeasureBarMode>,
    paint: Option<PaintBarKey>,
    /// Arrange's row (its gap as last shown).
    arrange: Option<u64>,
    /// Measure Fit's Turn and Clear.
    fit: bool,
    /// Top tab toolbar's pick kind filter (shown in Design; inner `Some(filter)` only while picking is active).
    pick_bar: Option<Option<crate::tools::picks::PickFilter>>,
    /// Contextual bar for picked edges/faces/features or an active pick command (Round/Chamfer/Pull/Hole/Shell).
    pick_context: Option<PickContextKey>,
    /// Top tab toolbar's contextual Snap button (shown only during sketching / spline editing;
    /// `Some(true)` = active, `Some(false)` = off or temporarily disabled via Shift).
    snap_btn: Option<bool>,
    /// Top tab toolbar's Auto-arrange indicator/toggle (shown only in Print Plate mode;
    /// `(auto_arranged_count, has_parts)`).
    auto_arrange_btn: Option<(usize, bool)>,
    /// Edit shape: `(lay_flat_active, show_print_plate_tools)`.
    lay_flat: Option<(bool, bool)>,
    sculpt: Option<StrokeOp>,
    /// The sculpt bar's pitch (mm) and finish as shown.
    sculpt_style: Option<(f32, Option<[f32; 2]>)>,
    force: Option<ForceKind>,
    /// The sketch's row: active object type, corners, workplane mode, plane offset, modeling
    /// flag, and snap state.
    sketch: Option<SketchBarKey>,
    /// Contextual typography row for placing text, selected 2D/3D text, or inline 3D text editing.
    text: Option<TextBarKey>,
    /// The 3D primitives contextual creation row.
    prim: Option<PrimBarKey>,
    /// The selected splines'/shapes'/regions'/segments'/text's row.
    splines: Option<SplineBarKey>,
    /// The selected extrusion's or loft's row: geometry & bevel controls.
    bevel: Option<BevelBarKey>,
    /// The selected open Lathe's wall thickness (signed mm bits: >0 outward, <0 inward, 0 solid).
    lathe: Option<u64>,
    /// Active Object Array bar state.
    array: Option<ArrayBarKey>,
    /// Contextual overlapping objects bar (Combine / Subtract / Intersect + target-pick prompt).
    merge: Option<MergeBarKey>,
    /// Selected merged object's intersection bevel (value bits, chamfer, max bits).
    seam: Option<(u64, bool, u64)>,
    /// Selected subobject of a composed/boolean object: composition mode options.
    compose: Option<ComposeBarKey>,
    /// Number of selected linked instances eligible for "Make real".
    make_real: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PrimBarKey {
    kind: PrimitiveKind,
    box_mode: crate::tools::primitive::PrimBoxMode,
    radial_mode: crate::tools::primitive::PrimRadialMode,
    can_undo: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SketchBarKey {
    kind: SketchToolKind,
    sides: u32,
    spiral_turns: u64,
    spiral_height: u64,
    spiral_cw: bool,
    circle_mode: crate::tools::sketch::CircleMode,
    arc_mode: crate::tools::sketch::ArcMode,
    rect_mode: crate::tools::sketch::RectMode,
    poly_mode: crate::tools::sketch::PolyMode,
    z: u64,
    modeling: bool,
    is_floor: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TextBarKey {
    family_hash: u64,
    cut_hash: u64,
    size: u64,
    spacing: u64,
    line_height: u64,
    align: u8,
    kerning: bool,
    uppercase: bool,
    cut_count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MergeBarKey {
    picking: Option<(ComposeOp, bool)>,
    count: usize,
    multi_selected: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PickCmdKey {
    label_hash: u64,
    val_bits: u64,
    min_bits: u64,
    max_bits: u64,
    step_bits: u64,
    bevel_style: crate::params::BevelStyle,
    is_round_fallback: bool,
    is_chamfer_fallback: bool,
    can_switch_bevel: bool,
    can_bevel_modes: bool,
    tension_bits: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PickContextKey {
    cmd: Option<PickCmdKey>,
    label_hash: u64,
    can_round: bool,
    can_chamfer: bool,
    can_pull: bool,
    can_shell: bool,
    blocked: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct ComposeBarKey {
    label_hash: u64,
    smooth: bool,
    active_role: u8,
    can_swap: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct ArrayBarKey {
    has_target: bool,
    target_count: usize,
    is_2d: bool,
    kind: crate::tools::array::ArrayKind,
    count: u32,
    line_step: [u64; 3],
    cols: u32,
    rows: u32,
    layers: u32,
    step_x: u64,
    step_y: u64,
    step_z: u64,
    circ_count: u32,
    circ_radius: u64,
    circ_angle: u64,
    circ_axis: crate::tools::array::ArrayAxis,
    circ_rotate: bool,
    full_copy: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct SplineBarKey {
    count: usize,
    kind: u8,
    can_close: bool,
    can_open: bool,
    can_insert_vertex: bool,
    insert_vertex: bool,
    can_offset: bool,
    can_bridge: bool,
    offset_dist: Option<u64>,
    bridge_state: Option<(u64, bool, bool)>,
    spiral_edit: Option<(u64, u64, u64)>,
    any_proj: bool,
    project_pick: bool,
    project_conformal: bool,
    slice_pick: bool,
    slice_ready: bool,
    sweep_pick: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct BevelBarKey {
    is_extrude: bool,
    is_text: bool,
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

/// Independent horizontal glide animation state for one floating sub-toolbar card.
#[derive(Clone, Copy, Debug)]
struct SubAnim {
    open: bool,
    progress: f64,
    from_x: f64,
    to_x: f64,
    current_x: f64,
    duration: f64,
}

impl Default for SubAnim {
    fn default() -> Self {
        Self {
            open: false,
            progress: 1.0,
            from_x: SUB_CLOSED_X,
            to_x: SUB_CLOSED_X,
            current_x: SUB_CLOSED_X,
            duration: SUB_CLOSE_S,
        }
    }
}

impl SubAnim {
    fn set_open(&mut self, open: bool) -> bool {
        if self.open == open {
            return false;
        }
        self.open = open;
        let target_x = if open { SUB_OPEN_X } else { SUB_CLOSED_X };
        let base_s = if open { SUB_OPEN_S } else { SUB_CLOSE_S };
        let travel = (SUB_OPEN_X - SUB_CLOSED_X).abs();
        let span_frac = ((target_x - self.current_x).abs() / travel).clamp(0.35, 1.0);
        self.from_x = self.current_x;
        self.to_x = target_x;
        self.duration = base_s * span_frac;
        self.progress = 0.0;
        true
    }

    fn is_moving(&self) -> bool {
        (self.current_x - self.to_x).abs() > 1e-3 || self.progress < 1.0 - 1e-4
    }

    fn is_shown(&self) -> bool {
        self.open || self.current_x > SUB_CLOSED_X + 0.25
    }

    fn tick(&mut self, dt: f64) -> bool {
        if !self.is_moving() {
            self.current_x = self.to_x;
            self.progress = 1.0;
            return false;
        }
        let dur = self.duration.max(1e-3);
        self.progress = (self.progress + dt / dur).min(1.0);
        let eased = sketch_drawer_ease(self.progress);
        self.current_x = self.from_x + (self.to_x - self.from_x) * eased;
        if self.progress >= 1.0 - 1e-4 {
            self.progress = 1.0;
            self.current_x = self.to_x;
            false
        } else {
            true
        }
    }
}

#[derive(Default)]
struct SketchMenu {
    open: bool,
    /// Which floating sub-toolbar (`Line`, `Sketch`, `Primitive`, or `Image`) is currently open.
    drawer: ToolbarDrawer,
    /// Independent animation state for each of the 4 floating sub-toolbars so switching
    /// smoothly glides the outgoing card back behind the rail while the incoming card glides out.
    anims: [SubAnim; 4],
    last: Option<f64>,
    frame: NextFrame,
    /// Last explicitly selected sketch object type (keeps Polygon distinct from Triangle at 3 sides).
    kind: Option<SketchToolKind>,
    /// Last explicitly selected Polyline / Spline kind (shown on `t_line`).
    line_kind: Option<SketchToolKind>,
    /// Last explicitly selected 2D shape kind (shown on `t_sketch`).
    shape_kind: Option<SketchToolKind>,
    /// SVG currently shown on the vertical toolbar's Polyline / Spline button.
    line_icon_svg: Option<&'static str>,
    /// SVG currently shown on the vertical toolbar's Sketch (2D Shapes) button.
    icon_svg: Option<&'static str>,
    /// Last selected 3D primitive (remembered so the rail icon shows it).
    prim_kind: Option<PrimitiveKind>,
    /// True while `Tool::Primitive(_)` is armed so `t_prim` stays highlighted after the drawer closes.
    prim_active: bool,
    /// SVG currently shown on the vertical toolbar's 3D Primitives button.
    prim_icon_svg: Option<&'static str>,
}

impl SketchMenu {
    fn active_kind(&self) -> SketchToolKind {
        let d = crate::tools::sketch::draft();
        SketchToolKind::from_draft(&d, self.kind)
    }

    fn active_line_kind(&self) -> SketchToolKind {
        self.line_kind.filter(|k| k.is_line()).unwrap_or(SketchToolKind::Polyline)
    }

    fn active_shape_kind(&self) -> SketchToolKind {
        self.shape_kind.filter(|k| k.is_shape()).unwrap_or(SketchToolKind::Rect)
    }

    fn active_prim(&self) -> PrimitiveKind {
        self.prim_kind.unwrap_or(PrimitiveKind::Box)
    }

    fn reset(&mut self, cx: &mut Cx, view: &View, clear_icon: bool) {
        self.open = false;
        self.drawer = ToolbarDrawer::Line;
        self.prim_active = false;
        self.anims = [SubAnim::default(); 4];
        self.last = None;
        self.frame = NextFrame::default();
        if clear_icon {
            self.line_icon_svg = None;
            self.icon_svg = None;
            self.prim_icon_svg = None;
        }
        self.apply(cx, view);
    }

    fn sync_active_items(&self, cx: &mut Cx, view: &View, which: ToolbarDrawer) {
        match which {
            ToolbarDrawer::Line => {
                let kind = self.active_kind();
                let line = if kind.is_line() { kind } else { self.active_line_kind() };
                Self::sync_line_drawer_active(cx, view, line);
            }
            ToolbarDrawer::Sketch => {
                let kind = self.active_kind();
                let shape = if kind.is_shape() { kind } else { self.active_shape_kind() };
                Self::sync_drawer_active(cx, view, shape);
            }
            ToolbarDrawer::Primitive => {
                let kind = self.active_prim();
                Self::sync_prim_drawer_active(cx, view, kind);
            }
            ToolbarDrawer::Image => {
                Self::sync_image_drawer_active(cx, view);
            }
        }
    }

    fn open_drawer(&mut self, cx: &mut Cx, view: &View, which: ToolbarDrawer) {
        self.drawer = which;
        self.open = true;
        self.sync_active_items(cx, view, which);
        let mut any_changed = false;
        for d in ToolbarDrawer::ALL {
            any_changed |= self.anims[d.idx()].set_open(d == which);
        }
        if any_changed {
            self.last = None;
        }
        self.apply(cx, view);
        self.schedule_if_moving(cx);
    }

    fn set_open(&mut self, cx: &mut Cx, view: &View, open: bool) {
        if self.open == open && (!open || self.anims[self.drawer.idx()].open) {
            return;
        }
        self.open = open;
        self.last = None;
        if open {
            self.sync_active_items(cx, view, self.drawer);
            for d in ToolbarDrawer::ALL {
                self.anims[d.idx()].set_open(d == self.drawer);
            }
        } else {
            for d in ToolbarDrawer::ALL {
                self.anims[d.idx()].set_open(false);
            }
        }
        self.apply(cx, view);
        self.schedule_if_moving(cx);
    }

    fn schedule_if_moving(&mut self, cx: &mut Cx) {
        if self.anims.iter().any(SubAnim::is_moving) {
            self.frame = cx.new_next_frame();
        } else {
            self.last = None;
            self.frame = NextFrame::default();
        }
    }

    fn tick(&mut self, cx: &mut Cx, view: &View, time: f64) {
        let dt = self.last.map_or(1.0 / 60.0, |t| (time - t).clamp(0.0, 0.05));
        self.last = Some(time);
        let mut moving = false;
        for anim in &mut self.anims {
            moving |= anim.tick(dt);
        }
        if moving {
            self.frame = cx.new_next_frame();
        } else {
            self.last = None;
            self.frame = NextFrame::default();
        }
        self.apply(cx, view);
    }

    fn active_sub_rect(&self, cx: &Cx, view: &View) -> Option<Rect> {
        if !self.open {
            return None;
        }
        let sub = view.view(cx, ids!(model_ui.left.sub_host)).view(cx, self.drawer.widget_id());
        let r = sub.area().rect(cx);
        (r.size.x > 0.0 && r.size.y > 0.0).then_some(r)
    }

    fn apply(&self, cx: &mut Cx, view: &View) {
        let left = view.view(cx, ids!(model_ui.left));
        let tools = left.view(cx, ids!(tools));
        let sub_host = left.view(cx, ids!(sub_host));
        let tools_rect = tools.area().rect(cx);
        let rail_w = if tools_rect.size.x > 10.0 { tools_rect.size.x } else { SUB_CARD_W };
        let base_btn = tools.radio_button(cx, ids!(t_line)).area().rect(cx);
        let has_layout = base_btn.size.y > 0.0;
        let any_shown = self.anims.iter().any(SubAnim::is_shown);
        sub_host.set_visible(cx, any_shown);
        if let Some(mut inner) = sub_host.borrow_mut() {
            inner.walk.margin.left = rail_w;
        }
        for which in ToolbarDrawer::ALL {
            let anim = self.anims[which.idx()];
            let shown = anim.is_shown();
            let sub = sub_host.view(cx, which.widget_id());
            sub.set_visible(cx, shown);
            let top_y = if has_layout {
                let btn = tools.radio_button(cx, which.rail_button_id()).area().rect(cx);
                if btn.size.y > 0.0 { (btn.pos.y - base_btn.pos.y).max(0.0) } else { which.default_top() }
            } else {
                which.default_top()
            };
            if let Some(mut inner) = sub.borrow_mut() {
                inner.walk.margin.left = anim.current_x.clamp(SUB_CLOSED_X, SUB_OPEN_X);
                inner.walk.margin.top = top_y;
            }
            sub.redraw(cx);
        }
        tools.radio_button(cx, ids!(t_prim)).set_active(cx, self.prim_active || (self.open && self.drawer == ToolbarDrawer::Primitive), Animate::No);
        tools.radio_button(cx, ids!(t_image)).set_active(cx, self.open && self.drawer == ToolbarDrawer::Image, Animate::No);
        sub_host.redraw(cx);
        tools.redraw(cx);
        left.redraw(cx);
    }

    fn sync_line_drawer_active(cx: &mut Cx, view: &View, kind: SketchToolKind) {
        let sub = view.view(cx, ids!(model_ui.left.sub_host.line_sub));
        for item in SketchToolKind::LINE_ALL {
            sub.radio_button(cx, item.button_id()).set_active(cx, item == kind, Animate::No);
        }
    }

    fn sync_drawer_active(cx: &mut Cx, view: &View, kind: SketchToolKind) {
        let sub = view.view(cx, ids!(model_ui.left.sub_host.sketch_sub));
        for item in SketchToolKind::SHAPE_ALL {
            sub.radio_button(cx, item.button_id()).set_active(cx, item == kind, Animate::No);
        }
    }

    fn sync_prim_drawer_active(cx: &mut Cx, view: &View, kind: PrimitiveKind) {
        let sub = view.view(cx, ids!(model_ui.left.sub_host.prim_sub));
        for item in PrimitiveKind::TOOLBAR {
            if let Some(id) = prim_button_id(item) {
                sub.radio_button(cx, id).set_active(cx, item == kind, Animate::No);
            }
        }
    }

    fn sync_image_drawer_active(cx: &mut Cx, view: &View) {
        let sub = view.view(cx, ids!(model_ui.left.sub_host.image_sub));
        for item in ImageToolKind::ALL {
            sub.radio_button(cx, item.button_id()).set_active(cx, false, Animate::No);
        }
    }

    fn sync_icon(&mut self, cx: &mut Cx, view: &View, active: bool) {
        let kind = self.active_kind();
        if active {
            if kind.is_line() {
                self.line_kind = Some(kind);
            } else if kind.is_shape() {
                self.shape_kind = Some(kind);
            }
        }
        let line_shown = self.active_line_kind();
        let shape_shown = self.active_shape_kind();
        let line_lit = (active && kind.is_line()) || (self.open && self.drawer == ToolbarDrawer::Line);
        let shape_lit = (active && kind.is_shape()) || (self.open && self.drawer == ToolbarDrawer::Sketch);
        let text_lit = active && kind == SketchToolKind::Text;
        let tv = view.view(cx, ids!(model_ui.left.tools));
        let mut changed = false;
        let line_svg = line_shown.svg();
        if self.line_icon_svg != Some(line_svg) {
            self.line_icon_svg = Some(line_svg);
            let mut btn = tv.widget(cx, ids!(t_line));
            script_apply_eval!(cx, btn, { draw_icon +: { svg: mod.res.crate_resource(#(line_svg)) } });
            let chord = if line_shown == SketchToolKind::Spline {
                keymap::shortcut(Key::SketchSpline)
            } else {
                keymap::shortcut(Key::SketchPolyline)
            };
            tv.tip(cx, ids!(line_tip)).set_text(&format!(
                "{} ({}): click to pick Polyline or Spline",
                line_shown.label(),
                chord
            ));
            changed = true;
        }
        let shape_svg = shape_shown.svg();
        if self.icon_svg != Some(shape_svg) {
            self.icon_svg = Some(shape_svg);
            let mut btn = tv.widget(cx, ids!(t_sketch));
            script_apply_eval!(cx, btn, { draw_icon +: { svg: mod.res.crate_resource(#(shape_svg)) } });
            tv.tip(cx, ids!(sketch_tip)).set_text(&format!(
                "Sketch ({}): click to pick a 2D shape to draw",
                shape_shown.label()
            ));
            changed = true;
        }
        let mut lit_changed = false;
        for (id, lit) in [(ids!(t_line), line_lit), (ids!(t_sketch), shape_lit), (ids!(t_text), text_lit)] {
            let rb = tv.radio_button(cx, id);
            if rb.active(cx) != lit {
                rb.set_active(cx, lit, Animate::No);
                lit_changed = true;
            }
        }
        if changed || lit_changed {
            tv.redraw(cx);
        }
    }

    fn sync_prim_icon(&mut self, cx: &mut Cx, view: &View, active: bool) {
        let kind = self.active_prim();
        let svg = kind.svg();
        if self.prim_icon_svg != Some(svg) {
            self.prim_icon_svg = Some(svg);
            let tv = view.view(cx, ids!(model_ui.left.tools));
            let mut btn = tv.widget(cx, ids!(t_prim));
            script_apply_eval!(cx, btn, { draw_icon +: { svg: mod.res.crate_resource(#(svg)) } });
            let lit = active || (self.open && self.drawer == ToolbarDrawer::Primitive);
            tv.radio_button(cx, ids!(t_prim)).set_active(cx, lit, Animate::No);
            tv.tip(cx, ids!(prim_tip)).set_text(&format!(
                "3D Primitives ({}): click or drag in the viewport to create",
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
    /// The Part sidebar's `(stage_width, card_width)` as last laid out so `part_side` can place
    /// `part_room` at the right edge with `padding.left` instead of a deferred `Align{x: 1.0}` shift.
    #[rust]
    part_w_shown: Option<(f64, f64)>,
    /// Last applied `(left_pad, right_pad)` on `model_ui.context` so contextual bars stay clear
    /// of the left tool rail and any visible right sidebar and wrap cleanly instead of overlapping.
    #[rust]
    context_geom: Option<(f64, f64)>,
    /// The no-trees area the context menu was opened on (`instance/solid`).
    #[rust]
    menu_area: Option<String>,
    /// The part under the context menu's click (its object).
    #[rust]
    menu_part: Option<String>,
    /// The feature under the menu's click (`instance/solid`).
    menu_feature: Option<String>,
    /// Start-of-gesture `(instance, solid_name, top_chamfer, bottom_chamfer)` captured when
    /// scrubbing `bevel_bar`'s `ex_top` / `ex_bottom`, so negative drags flipping bevel <-> chamfer
    /// stay anchored to the style the drag began in even after live previews update `state.plate`.
    #[rust]
    bevel_drag_base: Option<(String, String, bool, bool)>,
    /// Last synced active merged seam `(instance, value, chamfer, max)`, kept so a text edit in
    /// `seam_bar` still commits on focus loss if the click that stole focus also deselected it.
    #[rust]
    last_seam: Option<(String, f64, bool, f64)>,
    /// Last synced active extrusion/loft `(instance, name, make)`, kept so a text edit in
    /// `bevel_bar` still commits on focus loss if the click that stole focus also deselected it.
    #[rust]
    last_extrusion: Option<(String, String, SketchMake)>,
    #[rust]
    draw_keys: StageDrawKeys,
    #[rust]
    synced: Option<((Tool, GizmoMode, bool, fab_printability::SurfaceOverlay, bool, bool), (bool, bool, bool, RenderMode, bool, bool, bool, bool))>,
    #[rust]
    workspace_shown: Option<(Option<PlateMode>, bool)>,
    #[rust]
    print_revision: Option<(u64, u64, Option<PlateMode>, bool, Option<(u32, u32)>, bool)>,
    /// Arrange's row shows (the rail's Arrange pressed): the gap, and the button that arranges.
    #[rust]
    arranging: bool,
    /// Live Shift modifier state tracked across key & pointer events (for Shift-click combining).
    #[rust]
    shift_held: bool,
    /// How high the spline row's Extrude raises a spline (mm).
    #[rust(10.0)]
    extrude_h: f64,
    /// View options' flyout is open.
    #[rust]
    options_open: bool,
    /// Searchable font family flyout is open (anchored below `text_bar.tx_font_btn`).
    #[rust]
    font_flyout_open: bool,
    /// Last screen anchor rect of `text_bar.tx_font_btn` when opening `font_flyout`.
    #[rust]
    font_flyout_anchor: Rect,
    /// Live search query typed into `font_flyout.font_card.font_search`.
    #[rust]
    font_filter: String,
    /// Filtered list of built-in + installed system font families shown in `font_list`.
    #[rust]
    font_filtered: Vec<String>,
    /// Row indices drawn in `font_list` on the most recent pass (for click matching).
    #[rust]
    font_visible_rows: Vec<usize>,
    /// Font cuts populated in the most recently opened `TEXT_CUT_MENU` popover.
    #[rust]
    text_cut_menu_items: Vec<makepad_csg_graph::font::SystemCut>,
    /// Currently expanded accordion section in View options (0 = Display & camera, 1 = Matcap,
    /// 2 = Slice), or `None` when all sections are folded.
    #[rust]
    options_section: Option<usize>,
    /// Whether View options' accordion sections have been initialized on first open.
    #[rust]
    options_accordion_init: bool,
    /// Last Product-rig visibility seen by View options' accordion so entering Product mode opens Lighting.
    #[rust]
    options_product_mode: bool,
    /// Cached GPU preview texture for `o_mc_custom_ball` in View options, keyed by `MatcapImage::rev`.
    #[rust]
    matcap_preview: Option<(u64, Texture)>,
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
    /// Camera auto-framer for Product mode when an electronics device/case is present.
    #[rust]
    product_framer: crate::ui::device3d::ProductFramer,
    /// Last synced Product mode controls (kit, case, step, steps ptr, steps len, pane mode, trace, picking, pose).
    #[rust]
    product_controls_shown: Option<(bool, bool, Option<usize>, usize, usize, PaneMode, TraceProgress, bool, bool, bool)>,
    /// Last synced Pose contextual bar state `(active, pose_revision)`.
    #[rust]
    pose_bar_shown: Option<(bool, u64)>,
    #[rust]
    pose_ctx_geom: Option<(f64, f64)>,
}

const OWN_VIEWPORT: &[LiveId] = ids!(viewport);

/// A stage's pane and its viewport: one, its own (an Underside or Traced view is a Plate view
/// of its own).
fn bound_panes(own: PaneId) -> impl Iterator<Item = (PaneId, &'static [LiveId])> {
    std::iter::once((own, OWN_VIEWPORT))
}

/// Sync a `FabViewportModeGroup` (main Design/Print/Analysis/Product group + sibling sub-mode group) to `state`.
pub(crate) fn sync_viewport_mode_group(cx: &mut Cx, group: &ViewRef, state: &AppState) {
    let plate_mode = state.ui.mode();
    let modeling = state.modeling();
    let analysis = plate_mode == Some(PlateMode::Analysis);
    let product = plate_mode == Some(PlateMode::Product);
    let in_print = plate_mode.is_some() && !modeling && !analysis && !product;
    let tests_mode = plate_mode == Some(PlateMode::Design) && state.print.test_mode;
    let kit = state.device.kit;
    let step = state.device.step;

    let main = group.view(cx, ids!(main));
    for (id, on) in [
        (ids!(m_design), modeling),
        (ids!(m_print), in_print),
        (ids!(m_analysis), analysis),
        (ids!(m_product), product),
    ] {
        let b = main.radio_button(cx, id);
        if b.active(cx) != on {
            b.set_active(cx, on, Animate::No);
        }
    }

    let print_sub = group.view(cx, ids!(sub_print));
    if print_sub.visible() != in_print {
        print_sub.set_visible(cx, in_print);
    }
    for (id, on) in [
        (ids!(pm_plate), in_print && plate_mode == Some(PlateMode::Design) && !tests_mode),
        (ids!(pm_tests), in_print && tests_mode),
        (ids!(pm_monitor), in_print && plate_mode == Some(PlateMode::Monitor)),
        (ids!(pm_mechanics), in_print && plate_mode == Some(PlateMode::Mechanics)),
    ] {
        let b = print_sub.radio_button(cx, id);
        if b.active(cx) != on {
            b.set_active(cx, on, Animate::No);
        }
    }

    let prod_sub = group.view(cx, ids!(sub_product));
    if prod_sub.visible() != product {
        prod_sub.set_visible(cx, product);
    }
    for (id, on) in [
        (ids!(pr_assembled), product && step.is_none() && !kit),
        (ids!(pr_kit), product && step.is_none() && kit),
    ] {
        let b = prod_sub.radio_button(cx, id);
        if b.active(cx) != on {
            b.set_active(cx, on, Animate::No);
        }
    }
}

/// Dispatch clicks from a `FabViewportModeGroup` into the corresponding mode and sub-mode actions.
fn handle_viewport_mode_group(cx: &mut Cx, group: &ViewRef, actions: &Actions, state: &AppState) {
    let switch_print = |cx: &mut Cx, mode: PlateMode, tests: bool| {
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
    let main = group.view(cx, ids!(main));
    if main.radio_button(cx, ids!(m_design)).clicked(actions) {
        cx.action(ShellAction::SetModeling(true));
        if !state.ui.in_mode(PlateMode::Design) {
            cx.action(ShellAction::SetPlateMode(PlateMode::Design));
        }
        if state.print.test_mode {
            cx.action(PrintAction::TestMode(false));
        }
        if state.render_mode() == RenderMode::Slice {
            cx.action(ShellAction::SetRenderMode(state.normal_mode()));
        }
    }
    if main.radio_button(cx, ids!(m_print)).clicked(actions) {
        switch_print(cx, PlateMode::Design, false);
    }
    if main.radio_button(cx, ids!(m_analysis)).clicked(actions) && !state.ui.in_mode(PlateMode::Analysis) {
        cx.action(ShellAction::SetPlateMode(PlateMode::Analysis));
    }
    if main.radio_button(cx, ids!(m_product)).clicked(actions) && !state.ui.in_mode(PlateMode::Product) {
        cx.action(ShellAction::SetPlateMode(PlateMode::Product));
    }
    let print_sub = group.view(cx, ids!(sub_print));
    if print_sub.radio_button(cx, ids!(pm_plate)).clicked(actions) {
        switch_print(cx, PlateMode::Design, false);
    }
    if print_sub.radio_button(cx, ids!(pm_tests)).clicked(actions) {
        switch_print(cx, PlateMode::Design, true);
    }
    if print_sub.radio_button(cx, ids!(pm_monitor)).clicked(actions) {
        switch_print(cx, PlateMode::Monitor, false);
    }
    if print_sub.radio_button(cx, ids!(pm_mechanics)).clicked(actions) {
        let on = !state.ui.in_mode(PlateMode::Mechanics);
        switch_print(cx, if on { PlateMode::Mechanics } else { PlateMode::Design }, false);
    }
    let prod_sub = group.view(cx, ids!(sub_product));
    if prod_sub.radio_button(cx, ids!(pr_assembled)).clicked(actions) {
        if !state.ui.in_mode(PlateMode::Product) {
            cx.action(ShellAction::SetPlateMode(PlateMode::Product));
        }
        cx.action(ShellAction::SetDeviceKit(false));
    }
    if prod_sub.radio_button(cx, ids!(pr_kit)).clicked(actions) {
        if !state.ui.in_mode(PlateMode::Product) {
            cx.action(ShellAction::SetPlateMode(PlateMode::Product));
        }
        cx.action(ShellAction::SetDeviceKit(true));
    }
}

impl FabStage {
    fn sync_workspace_visibility(&mut self, cx: &mut Cx, state: &mut AppState, plate_mode: Option<PlateMode>, slice: bool) {
        let workspace = (plate_mode, slice);
        if self.workspace_shown == Some(workspace) { return; }
        self.workspace_shown = Some(workspace);
        let mechanics = plate_mode == Some(PlateMode::Mechanics);
        let analysis = plate_mode == Some(PlateMode::Analysis);
        let product = plate_mode == Some(PlateMode::Product);
        let v = &self.view;
        // A tool hidden since launch has no draw list of its own to redraw.
        v.view(cx, ids!(model_ui.left.tools)).redraw(cx);
        v.view(cx, ids!(model_ui)).set_visible(cx, !mechanics && !product && (!slice || plate_mode == Some(PlateMode::Design)));
        // Mechanics keeps tool_overlay for its joint check marks; Analysis uses it for stability/pin overlays; Product hides all modeling overlays.
        let tool_overlay = v.widget(cx, ids!(design_overlay.tool_overlay));
        let gizmo = v.widget(cx, ids!(design_overlay.part_gizmo));
        let handles = v.widget(cx, ids!(design_overlay.shape_handles));
        let cube = v.widget(cx, ids!(design_overlay.test_cube));
        let force = v.widget(cx, ids!(design_overlay.force_editor));
        if mechanics || product || analysis {
            // Release previews owned by these tools before hiding them discards their gestures.
            if let Some(w) = gizmo.borrow::<crate::tools::transform::FabPartGizmo>() { w.cancel_part_preview(state); }
            if let Some(w) = handles.borrow::<crate::tools::handles::FabShapeHandles>() { w.cancel_preview(state); }
            if let Some(w) = cube.borrow::<crate::tools::test_cube::FabTestCube>() { w.cancel_preview(state); }
            if let Some(w) = force.borrow::<crate::tools::force_edit::FabForceEditor>() { w.cancel_preview(state); }
        }
        tool_overlay.set_visible(cx, !product);
        for overlay in [gizmo, handles, cube, force] {
            overlay.set_visible(cx, !mechanics && !product && !analysis);
        }
        v.view(cx, ids!(mechanics_ui)).set_visible(cx, mechanics);
        v.view(cx, ids!(product_ui)).set_visible(cx, product);
        if product {
            self.product_controls_shown = None;
        }
        let mgroup = v.view(cx, ids!(mechanics_ui.actions.mode_group));
        sync_viewport_mode_group(cx, &mgroup, state);
    }


    #[cfg(test)]
    pub(crate) fn set_options_open(&mut self, open: bool) {
        self.options_open = open;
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
        if let Some(mut w) = v.widget(cx, ids!(pose_tool)).borrow_mut::<crate::tools::pose::FabPoseTool>() { w.pane = pane; }
        if let Some(mut w) = v.widget(cx, ids!(ai_prompt)).borrow_mut::<crate::tools::ai_prompt::FabAiPromptFloat>() { w.pane = pane; }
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
            crate::tools::sketch::set_shift_held(cx, false);
            crate::tools::sketch::set_alt_held(cx, false);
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

    const SEC_LIGHTING: usize = 0;
    const SEC_DOF: usize = 1;
    const SEC_RENDER: usize = 2;
    const SEC_DISPLAY: usize = 3;
    const SEC_SLICE: usize = 5;

    /// The foldable accordion sections inside View options (`(section_path, body_path)`).
    const VIEW_OPTION_SECTIONS: [(&'static [LiveId], &'static [LiveId]); 6] = [
        (ids!(sec_lighting), ids!(lighting_body)),
        (ids!(sec_dof), ids!(dof_body)),
        (ids!(sec_render), ids!(render_body)),
        (ids!(sec_display), ids!(display_grid)),
        (ids!(sec_matcap), ids!(matcap_body)),
        (ids!(sec_slice), ids!(slice_grid)),
    ];

    /// View options' controls as the view has them: lighting rigs, DOF and path-tracing in Product
    /// mode / Product shot, display & camera tiles, matcaps, slice options, accordion fold state,
    /// and colour notices.
    #[allow(clippy::too_many_arguments)]
    fn sync_options(
        cx: &mut Cx,
        view: &View,
        pane: PaneId,
        state: &AppState,
        matcap_preview: &mut Option<(u64, Texture)>,
        options_section: &mut Option<usize>,
        options_accordion_init: &mut bool,
        options_product_mode: &mut bool,
    ) {
        let p = &state.print;
        let card = view.view(cx, ids!(view_flyout.options_card));
        let product_opts = state.view.uses_product_rig(&state.ui, pane);
        let sliced = state.render_mode() == RenderMode::Slice;
        let default_sec = if product_opts { Self::SEC_LIGHTING } else { Self::SEC_DISPLAY };
        if !*options_accordion_init {
            *options_accordion_init = true;
            *options_product_mode = product_opts;
            *options_section = Some(default_sec);
            for (idx, (sec_path, _)) in Self::VIEW_OPTION_SECTIONS.iter().enumerate() {
                card.widget(cx, sec_path).as_prop_section().set_is_open(cx, Some(idx) == *options_section, Animate::No);
            }
        } else if *options_product_mode != product_opts {
            *options_product_mode = product_opts;
            let switch = product_opts || matches!(*options_section, Some(Self::SEC_LIGHTING | Self::SEC_DOF | Self::SEC_RENDER));
            if switch {
                *options_section = Some(default_sec);
                for (idx, (sec_path, _)) in Self::VIEW_OPTION_SECTIONS.iter().enumerate() {
                    card.widget(cx, sec_path).as_prop_section().set_is_open(cx, Some(idx) == *options_section, Animate::No);
                }
            }
        } else if !sliced && *options_section == Some(Self::SEC_SLICE) {
            *options_section = Some(default_sec);
            card.widget(cx, ids!(sec_slice)).as_prop_section().set_is_open(cx, false, Animate::No);
            card.widget(cx, Self::VIEW_OPTION_SECTIONS[default_sec].0).as_prop_section().set_is_open(cx, true, Animate::No);
        }
        card.widget(cx, ids!(sec_lighting)).set_visible(cx, product_opts);
        card.widget(cx, ids!(sec_dof)).set_visible(cx, product_opts);
        card.widget(cx, ids!(sec_render)).set_visible(cx, product_opts);
        card.widget(cx, ids!(sec_slice)).set_visible(cx, sliced);
        for (sec_path, grid_path) in Self::VIEW_OPTION_SECTIONS {
            let sec = card.widget(cx, sec_path).as_prop_section();
            let show_body = sec.is_open(cx) || sec.opened(cx) > 0.001;
            card.widget(cx, grid_path).set_visible(cx, show_body);
        }
        let set = |cx: &mut Cx, path: &[LiveId], on: bool, works: bool| {
            let tile = card.radio_button(cx, path);
            if tile.active(cx) != on { tile.set_active(cx, on, Animate::No); }
            if tile.disabled(cx) == works { tile.set_disabled(cx, !works); }
        };
        let sync_slider = |cx: &mut Cx, path: &[LiveId], value: f32| {
            let slider = card.slider(cx, path);
            if !slider.has_text_focus(cx) && (slider.value().unwrap_or(f64::NAN) - value as f64).abs() > 1e-4 {
                slider.set_value(cx, value as f64);
            }
        };
        if product_opts {
            let ps = state.view.product_shot.clamped();
            for (path, rig) in [
                (ids!(o_rig_three_point), LightRig::ThreePoint),
                (ids!(o_rig_diffuse), LightRig::Diffuse),
                (ids!(o_rig_studio), LightRig::Studio),
                (ids!(o_rig_dramatic), LightRig::Dramatic),
                (ids!(o_rig_daylight), LightRig::Daylight),
            ] {
                set(cx, path, ps.rig == rig, true);
            }
            card.widget(cx, ids!(o_rig_rot_row)).set_visible(cx, ps.rig.is_studio() || state.view.custom_hdri.is_some());
            sync_slider(cx, ids!(o_rig_rot), ps.rig_rotation_deg);
            sync_slider(cx, ids!(o_exposure), ps.exposure_ev);
            for (path, floor) in [
                (ids!(o_floor_matte), StudioFloor::Matte),
                (ids!(o_floor_reflective), StudioFloor::Reflective),
                (ids!(o_floor_shadow), StudioFloor::ShadowCatcher),
                (ids!(o_floor_none), StudioFloor::None),
            ] {
                set(cx, path, ps.floor == floor, true);
            }
            let lights_cb = card.check_box(cx, ids!(o_studio_lights));
            if lights_cb.active(cx) != ps.studio_lights {
                lights_cb.set_active(cx, ps.studio_lights, Animate::No);
            }
            card.widget(cx, ids!(o_hdri_clear)).set_visible(cx, state.view.custom_hdri.is_some());

            let dof = ps.dof;
            let dof_cb = card.check_box(cx, ids!(o_dof_enable));
            if dof_cb.active(cx) != dof.enabled {
                dof_cb.set_active(cx, dof.enabled, Animate::No);
            }
            set(cx, ids!(o_dof_pick), dof.picking_focus, true);
            for (path, stop) in [
                (ids!(o_f_14), 1.4f32),
                (ids!(o_f_20), 2.0),
                (ids!(o_f_28), 2.8),
                (ids!(o_f_40), 4.0),
                (ids!(o_f_80), 8.0),
                (ids!(o_f_16), 16.0),
            ] {
                set(cx, path, dof.enabled && (dof.f_stop - stop).abs() < 0.08, true);
            }
            sync_slider(cx, ids!(o_dof_fstop), dof.f_stop);
            sync_slider(cx, ids!(o_dof_focal), dof.focal_mm);
            sync_slider(cx, ids!(o_dof_focus), dof.focus_offset);
            let focus_info = if dof.picking_focus {
                "Click a point on the product to focus…".to_string()
            } else if let Some(d) = dof.focus_override {
                format!("Focus: {:.0} mm (picked)", d * 1000.0)
            } else if dof.focus_offset.abs() > 0.005 {
                let d = dof.focus_distance(state.view.camera(pane).distance());
                format!("Focus: {:.0} mm (shifted)", d * 1000.0)
            } else {
                let d = state.view.camera(pane).distance();
                format!("Focus: {:.0} mm (camera target)", d * 1000.0)
            };
            card.label(cx, ids!(o_dof_focus_info)).set_text(cx, &focus_info);
            sync_slider(cx, ids!(o_dof_bokeh), dof.bokeh_scale);
            for (path, blades) in [
                (ids!(o_blades_0), 0u32),
                (ids!(o_blades_5), 5),
                (ids!(o_blades_6), 6),
                (ids!(o_blades_8), 8),
            ] {
                set(cx, path, dof.blades == blades, true);
            }

            for (path, spp) in [
                (ids!(o_spp_64), 64u32),
                (ids!(o_spp_128), 128),
                (ids!(o_spp_256), 256),
                (ids!(o_spp_512), 512),
            ] {
                set(cx, path, ps.samples == spp, true);
            }
            for (path, bounces) in [
                (ids!(o_bounce_4), 4u32),
                (ids!(o_bounce_8), 8),
                (ids!(o_bounce_12), 12),
                (ids!(o_bounce_16), 16),
            ] {
                set(cx, path, ps.max_bounces == bounces, true);
            }
            sync_slider(cx, ids!(o_clamp_indirect), ps.clamp_indirect);
            for (path, pass) in [
                (ids!(o_pass_beauty), RenderPass::Beauty),
                (ids!(o_pass_raw), RenderPass::Raw),
                (ids!(o_pass_albedo), RenderPass::Albedo),
                (ids!(o_pass_normal), RenderPass::Normal),
                (ids!(o_pass_noise), RenderPass::Noise),
            ] {
                set(cx, path, ps.pass == pass, true);
            }
            let denoise_cb = card.check_box(cx, ids!(o_denoise));
            if denoise_cb.active(cx) != ps.denoise {
                denoise_cb.set_active(cx, ps.denoise, Animate::No);
            }
        }
        set(cx, ids!(o_ortho), state.view.camera(pane).ortho, true);
        set(cx, ids!(o_xray), state.view.xray, true);
        set(cx, ids!(o_frame_all), false, true);
        set(cx, ids!(o_frame_sel), false, state.selection_bounds().is_some());
        set(cx, ids!(o_colours), state.view.colours == fab_plate::ColourMode::Material, true);
        // Matcap selection section: sync active sphere swatch & custom sphere preview texture.
        for (path, matcap) in [
            (ids!(o_mc_off), Matcap::Off),
            (ids!(o_mc_clay), Matcap::Clay),
            (ids!(o_mc_ceramic), Matcap::Ceramic),
            (ids!(o_mc_chrome), Matcap::Chrome),
            (ids!(o_mc_gold), Matcap::Gold),
            (ids!(o_mc_wax), Matcap::Wax),
            (ids!(o_mc_jade), Matcap::Jade),
            (ids!(o_mc_zebra), Matcap::Zebra),
            (ids!(o_mc_normals), Matcap::Normals),
            (ids!(o_mc_custom), Matcap::Custom),
        ] {
            set(cx, path, state.view.matcap == matcap, true);
        }
        let custom_ball = card.view(cx, ids!(o_mc_custom_ball));
        if let Some(img) = state.view.custom_matcap.as_ref() {
            if matcap_preview.as_ref().is_none_or(|(rev, _)| *rev != img.rev) {
                *matcap_preview = Some((img.rev, img.to_texture(cx)));
            }
            if let (Some((_, tex)), Some(mut v)) = (matcap_preview.as_ref(), custom_ball.borrow_mut()) {
                v.draw_bg.draw_vars.set_texture(0, tex);
            }
            custom_ball.set_visible(cx, true);
        } else {
            *matcap_preview = None;
            custom_ball.set_visible(cx, false);
        }
        // what the slice shows (the printed surface draws neither travel nor the parts under it;
        // a resin printer's layers are no toolpaths)
        if sliced {
            let resin = p.resin_shown().is_some();
            set(cx, ids!(o_supports), p.play.supports, !resin);
            set(cx, ids!(o_travel), p.play.travel, !resin && !p.finish);
            set(cx, ids!(o_parts), p.play.show_model, !resin && !p.finish);
        }
        let board = state.board_shown();
        card.widget(cx, ids!(o_board_tip)).set_visible(cx, board.is_some());
        card.widget(cx, ids!(o_board)).set_visible(cx, board.is_some());
        set(cx, ids!(o_board), board == Some(true), true);
        let notice = state.colour_notice();
        card.label(cx, ids!(notice)).set_visible(cx, notice.is_some());
        card.label(cx, ids!(notice)).set_text(cx, notice.as_deref().unwrap_or(""));
    }

    /// A tile pressed in View options' flyout.
    fn view_option(cx: &mut Cx, state: &AppState, pick: LiveId) {
        let p = &state.print;
        match pick {
            id if id == live_id!(vo_ortho) => cx.action(ShellAction::ToggleOrtho),
            id if id == live_id!(vo_xray) => cx.action(ShellAction::ToggleXray),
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
        self.matcap_preview = None;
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
        let label = (own.mode == PaneMode::Traced && !state.product_mode()) || own.link.source().is_some();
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

    fn filter_fonts(query: &str) -> Vec<String> {
        let all = makepad_csg_graph::font::available_families();
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return all;
        }
        let mut prefix = Vec::new();
        let mut contains = Vec::new();
        for fam in all {
            let low = fam.to_ascii_lowercase();
            if low.starts_with(&q) {
                prefix.push(fam);
            } else if low.contains(&q) {
                contains.push(fam);
            }
        }
        prefix.extend(contains);
        prefix
    }

    fn close_font_flyout_with(cx: &mut Cx, view: &View, open: &mut bool) {
        if !*open {
            return;
        }
        *open = false;
        let search = view.text_input(cx, ids!(font_flyout.font_card.font_search));
        if cx.has_key_focus(search.area()) {
            cx.set_key_focus(Area::Empty);
        }
        crate::tools::sync_creation_ime(cx);
        cx.redraw_area(view.area());
    }

    fn close_font_flyout(&mut self, cx: &mut Cx) {
        Self::close_font_flyout_with(cx, &self.view, &mut self.font_flyout_open);
    }

    fn sync_escape_flags(&self) {
        let bit = 1u32.checked_shl(self.pane.0 as u32).unwrap_or(1);
        let popup = self.options_open || self.font_flyout_open || (self.sketch_menu.open && self.sketch_menu.drawer == ToolbarDrawer::Image);
        if popup {
            STAGE_POPUP_PANES.fetch_or(bit, std::sync::atomic::Ordering::Relaxed);
        } else {
            STAGE_POPUP_PANES.fetch_and(!bit, std::sync::atomic::Ordering::Relaxed);
        }
        if self.arranging {
            STAGE_ARRANGE_PANES.fetch_or(bit, std::sync::atomic::Ordering::Relaxed);
        } else {
            STAGE_ARRANGE_PANES.fetch_and(!bit, std::sync::atomic::Ordering::Relaxed);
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
            let slice_lbl = if crate::tools::sketch::slice_ready(state) { "Slice 3D object" } else { "Slice 3D object…" };
            items.push(MenuItem::new(live_id!(ctx_slice_spline), slice_lbl));
            items.push(MenuItem::new(live_id!(ctx_project_spline), "Project onto 3D object…"));
            if open_sel.iter().any(|s| s.project.is_some()) {
                items.push(MenuItem::new(live_id!(ctx_unproject_spline), "Unproject from 3D object"));
            }
        }
        if state.print_mode() {
            items.push(MenuItem::new(live_id!(ctx_drop), "Drop to plate").enabled_if(has));
        }
        items.extend(override_feature);
        items.push(settings);
        items.push(test_cube);
        items.extend(crate::ui::parts::part_menu(state, &Self::selected_objects(state), has));
        items.extend([
            MenuItem::sep(),
            MenuItem::new(live_id!(ctx_frame_sel), "Frame selection").key(&keymap::shortcut(Key::FrameSelected)).enabled_if(has || state.selection_bounds().is_some()),
            MenuItem::new(live_id!(ctx_frame_all), "Frame plate").key(&keymap::shortcut(Key::FrameAll)),
            MenuItem::sep(),
        ]);
        if state.print_mode() {
            items.push(MenuItem::new(live_id!(ctx_arrange), "Arrange plate"));
        }
        items.extend([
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

/// The focused subobject of a composed/boolean part eligible for composition-mode switching.
pub fn active_compose_target(state: &AppState) -> Option<crate::ui::code::ComposeTarget> {
    if !state.ui.in_mode(PlateMode::Design)
        || state.slice_blocks_edits()
        || state.tool != Tool::Select
        || matches!(state.ui.gizmo, GizmoMode::Paint | GizmoMode::Sculpt | GizmoMode::Force)
        || state.params.command.is_some()
        || state.steps.marker.is_some()
        || crate::ui::test_prints::picked(state).is_some()
    {
        return None;
    }
    let i = active_part(state)?;
    let part = state.plate.parts.get(i)?;
    if part.hidden {
        return None;
    }
    let (instance, _) = part.object.split_once('/')?;
    state.source.compose_target(instance, state.params.focus.as_deref(), &part.object)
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
    /// Design's Parts outliner sidebar in the Plate view, expanded or minimized.
    PartsSidebar(bool),
    /// Design's Part sidebar in the Plate view, shown or put away.
    PartSidebar(bool),
    /// Switch the active tab in Design's unified right-edge sidebar (`Parts` vs `Part`).
    PartSideTab(PartSideTab),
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
    /// The clay pitch (mm) picked in the sculpt bar.
    SculptPitch(f32),
    /// The finish new clay and spraypaint take, `[roughness, metallic]` (`None`: the part's own).
    SculptFinish(Option<[f32; 2]>),
    /// What a click of the Force tool adds.
    ForceKind(ForceKind),
    /// The size a new load of this kind takes.
    ForceSize(ForceKind, f64),
}

/// The Edit shape row's pick kinds.
const PICK_KINDS: [(&[LiveId], crate::tools::picks::PickKind); 5] = [
    (ids!(k_vertex), crate::tools::picks::PickKind::Vertex),
    (ids!(k_edge), crate::tools::picks::PickKind::Edge),
    (ids!(k_face), crate::tools::picks::PickKind::Face),
    (ids!(k_body), crate::tools::picks::PickKind::Body),
    (ids!(k_any), crate::tools::picks::PickKind::Any),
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

static STAGE_POPUP_PANES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static STAGE_ARRANGE_PANES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// True while a stage-owned transient popup (View options flyout or Image sub-drawer) is open.
pub fn transient_popup_open() -> bool {
    STAGE_POPUP_PANES.load(std::sync::atomic::Ordering::Relaxed) != 0
}

/// True while the stage Arrange bar is open.
pub fn arranging_open() -> bool {
    STAGE_ARRANGE_PANES.load(std::sync::atomic::Ordering::Relaxed) != 0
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
        StageAction::PartsSidebar(on) => {
            state.ui.parts_sidebar = *on;
            state.ui.part_sidebar = *on;
            if *on {
                state.ui.part_side_tab = PartSideTab::Parts;
                state.ui.tests_sidebar = false;
            }
        }
        StageAction::PartSidebar(on) => {
            state.ui.part_sidebar = *on;
            state.ui.parts_sidebar = *on;
            if *on {
                state.ui.part_side_tab = PartSideTab::Part;
                state.ui.tests_sidebar = false;
            }
        }
        StageAction::PartSideTab(tab) => {
            state.ui.part_side_tab = *tab;
            state.ui.parts_sidebar = true;
            state.ui.part_sidebar = true;
            state.ui.tests_sidebar = false;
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
        StageAction::SculptPitch(p) => state.ui.sculpt_pitch = makepad_csg_sdf::clay::valid_clay_pitch(*p),
        StageAction::SculptFinish(f) => state.ui.sculpt_finish = f.map(|f| f.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 })),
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
        // Track Shift live so holding Shift temporarily disables spline/sketch snapping and
        // immediately updates the contextual Snap button in the top tab toolbar.
        let shift_change = match event {
            Event::KeyDown(ke) if ke.key_code == KeyCode::Shift => Some(true),
            Event::KeyUp(ke) if ke.key_code == KeyCode::Shift => Some(false),
            Event::MouseMove(e) => Some(e.modifiers.shift),
            Event::MouseDown(e) => Some(e.modifiers.shift),
            Event::MouseUp(e) => Some(e.modifiers.shift),
            Event::WindowLostFocus(_) | Event::Pause | Event::Background => Some(false),
            _ => None,
        };
        if let Some(held) = shift_change {
            self.shift_held = held;
            if crate::tools::sketch::set_shift_held(cx, held) {
                self.draw_keys.tools = None;
                self.view.redraw(cx);
            }
        }
        // Track Ctrl live so holding Ctrl previews spline segment vertex insertion (`+` cue).
        let ctrl_change = match event {
            Event::KeyDown(ke) if ke.key_code == KeyCode::Control => Some(true),
            Event::KeyUp(ke) if ke.key_code == KeyCode::Control => Some(false),
            Event::MouseMove(e) => Some(e.modifiers.control),
            Event::MouseDown(e) => Some(e.modifiers.control),
            Event::MouseUp(e) => Some(e.modifiers.control),
            Event::WindowLostFocus(_) | Event::Pause | Event::Background => Some(false),
            _ => None,
        };
        if let Some(held) = ctrl_change {
            crate::tools::sketch::set_ctrl_held(cx, held);
        }
        // Track Alt live so holding Alt temporarily switches 2D shapes & 3D primitives to Center mode.
        let alt_change = match event {
            Event::KeyDown(ke) if ke.key_code == KeyCode::Alt => Some(true),
            Event::KeyUp(ke) if ke.key_code == KeyCode::Alt => Some(false),
            Event::MouseMove(e) => Some(e.modifiers.alt),
            Event::MouseDown(e) => Some(e.modifiers.alt),
            Event::MouseUp(e) => Some(e.modifiers.alt),
            Event::WindowLostFocus(_) | Event::Pause | Event::Background => Some(false),
            _ => None,
        };
        if let Some(held) = alt_change {
            if crate::tools::sketch::set_alt_held(cx, held) {
                self.draw_keys.tools = None;
                self.view.redraw(cx);
            }
        }
        if let Some(state) = scope.data.get_mut::<AppState>() {
            if let Some(mut pie) = self.view.widget(cx, ids!(pie_layer)).borrow_mut::<crate::ui::view_pie::FabViewPie>() {
                if pie.take_event(cx, event, state) {
                    return;
                }
            }
            if let Some(pie_centre) = crate::tools::transform::pie_anchor()
                .filter(|(p, _)| *p == self.pane)
                .map(|(_, c)| c)
            {
                let mut ai_consumed = false;
                let mut close_pie = false;
                let mut set_hub_hot = false;
                if let Some(mut ai) = self.view.widget(cx, ids!(ai_prompt)).borrow_mut::<crate::tools::ai_prompt::FabAiPromptFloat>() {
                    match event {
                        Event::MouseMove(e) => {
                            let over = ai.hit_center_pill(e.abs, pie_centre, state);
                            ai.set_pie_hover(cx, over);
                            if over {
                                e.handled.set(ai.area());
                                cx.set_cursor(MouseCursor::Hand);
                                set_hub_hot = true;
                                ai_consumed = true;
                            }
                        }
                        Event::MouseDown(e) if e.button.is_primary() && ai.hit_center_pill(e.abs, pie_centre, state) => {
                            e.handled.set(ai.area());
                            let entered_text = crate::tools::transform::pie_recently_opened()
                                && !e.modifiers.shift
                                && crate::tools::sketch::selected_or_active_text_key(state).is_some_and(|(k, from_3d)| {
                                    crate::tools::sketch::begin_text_edit(cx, state, k, self.pane, from_3d)
                                });
                            if !entered_text {
                                ai.open_from_pie(cx, pie_centre, state);
                            }
                            close_pie = true;
                            ai_consumed = true;
                        }
                        Event::MouseDown(_) | Event::KeyDown(_) | Event::WindowLostFocus(_) | Event::Pause | Event::Background => {
                            ai.set_pie_hover(cx, false);
                        }
                        _ => {}
                    }
                }
                if set_hub_hot {
                    if let Some(mut gizmo) = self.view.widget(cx, ids!(design_overlay.part_gizmo)).borrow_mut::<crate::tools::transform::FabPartGizmo>() {
                        gizmo.set_pie_hot_hub(cx);
                    }
                }
                if close_pie {
                    if let Some(mut gizmo) = self.view.widget(cx, ids!(design_overlay.part_gizmo)).borrow_mut::<crate::tools::transform::FabPartGizmo>() {
                        gizmo.close_pie(cx);
                    }
                }
                if ai_consumed {
                    return;
                }
            }
            if let Some(mut gizmo) = self.view.widget(cx, ids!(design_overlay.part_gizmo)).borrow_mut::<crate::tools::transform::FabPartGizmo>() {
                if gizmo.take_pie_event(cx, event, state) {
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
        // Floating sub-toolbar closes on a click outside the main toolbar and active sub-toolbar, or on Escape.
        if self.sketch_menu.open {
            let close = match event {
                Event::MouseDown(e) => {
                    let card = self.view.view(cx, ids!(model_ui.left.tools)).area().rect(cx);
                    let sub = self.sketch_menu.active_sub_rect(cx, &self.view);
                    !card.contains(e.abs) && !sub.is_some_and(|r| r.contains(e.abs))
                }
                Event::KeyDown(k) => k.key_code == KeyCode::Escape,
                _ => false,
            };
            if close {
                let was_esc = matches!(event, Event::KeyDown(_));
                self.sketch_menu.set_open(cx, &self.view, false);
                if was_esc {
                    self.sync_escape_flags();
                    return;
                }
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
                let was_esc = matches!(event, Event::KeyDown(_));
                self.options_open = false;
                self.view.redraw(cx);
                crate::ui::redraw(cx, &[ids!(area_nubs)]);
                if was_esc {
                    self.sync_escape_flags();
                    return;
                }
            }
        }
        // Font family flyout closes on a press outside its card/button or on Escape.
        if self.font_flyout_open {
            let close = match event {
                Event::MouseDown(e) => {
                    let card = self.view.view(cx, ids!(font_flyout.font_card)).area().rect(cx);
                    let button = self.view.widget(cx, ids!(model_ui.context.text_bar.tx_font_btn)).area().rect(cx);
                    !card.contains(e.abs) && !button.contains(e.abs)
                }
                Event::KeyDown(k) => k.key_code == KeyCode::Escape,
                _ => false,
            };
            if close {
                let was_esc = matches!(event, Event::KeyDown(_));
                if let Event::MouseDown(e) = event {
                    let bar = self.view.view(cx, ids!(model_ui.context.text_bar)).area().rect(cx);
                    if crate::tools::sketch::text_editing() && !bar.contains(e.abs) {
                        e.handled.set(self.view.view(cx, ids!(font_flyout)).area());
                    }
                }
                self.close_font_flyout(cx);
                if was_esc {
                    self.sync_escape_flags();
                    return;
                }
            }
        }
        // Focus picking cancels on Escape.
        if matches!(event, Event::KeyDown(k) if k.key_code == KeyCode::Escape && !k.is_repeat) {
            if let Some(state) = scope.data.get::<AppState>() {
                if state.view.product_shot.dof.picking_focus {
                    let mut next = state.view.product_shot;
                    next.dof.picking_focus = false;
                    cx.action(ShellAction::SetProductShot(next));
                    self.view.redraw(cx);
                    return;
                }
            }
        }
        // Arrange bar closes on Escape.
        if self.arranging && matches!(event, Event::KeyDown(k) if k.key_code == KeyCode::Escape && !k.is_repeat) {
            self.arranging = false;
            self.draw_keys.tools = None;
            self.view.redraw(cx);
            self.sync_escape_flags();
            return;
        }
        self.sync_escape_flags();
        // The unified right sidebar card's left edge: a drag makes it wider or narrower.
        if self.view.view(cx, ids!(model_ui.part_side)).visible() {
            let grip = self.view.view(cx, ids!(model_ui.part_side.part_room.part_card.part_grip));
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
            let vp_rect = self.view.widget(cx, ids!(viewport)).area().rect(cx);
            let grab = self.view.widget(cx, ids!(mech_grab));
            let holding = grab.borrow::<crate::tools::mech_grab::FabMechGrab>().is_some_and(|g| g.is_holding());
            if holding && vp_rect.contains(scroll.abs) {
                grab.handle_event(cx, event, scope);
                return;
            }
            let pose = self.view.widget(cx, ids!(pose_tool));
            let posing = pose.borrow::<crate::tools::pose::FabPoseTool>().is_some_and(|p| p.is_dragging());
            if posing && vp_rect.contains(scroll.abs) {
                pose.handle_event(cx, event, scope);
                return;
            }
            let ff = self.view.view(cx, ids!(font_flyout));
            if self.font_flyout_open && ff.visible() {
                let card_rect = ff.view(cx, ids!(font_card)).area().rect(cx);
                if card_rect.size.x > 0.0 && card_rect.contains(scroll.abs) {
                    ff.handle_event(cx, event, scope);
                    scroll.handled_x.set(true);
                    scroll.handled_y.set(true);
                    return;
                }
            }
            let aside = self.view.view(cx, ids!(model_ui.analysis_side));
            if aside.visible() {
                let flyout = self.view.view(cx, ids!(view_flyout));
                let over_flyout = flyout.visible()
                    && flyout.view(cx, ids!(options_card)).area().rect(cx).contains(scroll.abs);
                let card_rect = aside.view(cx, ids!(analysis_card)).area().rect(cx);
                if !over_flyout && card_rect.size.x > 0.0 && card_rect.contains(scroll.abs) {
                    aside.handle_event(cx, event, scope);
                    scroll.handled_x.set(true);
                    scroll.handled_y.set(true);
                    return;
                }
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
                if !state.ui.in_mode(PlateMode::Mechanics) && !state.ui.in_mode(PlateMode::Product) {
                    if let Some(mut overlay) = self.view.widget(cx, ids!(design_overlay.tool_overlay)).borrow_mut::<crate::tools::overlay::FabToolOverlay>() {
                        overlay.handle_viewport_input(cx, &input, state);
                    }
                    let mut gizmo_busy = false;
                    if let Some(mut gizmo) = self.view.widget(cx, ids!(design_overlay.part_gizmo)).borrow_mut::<crate::tools::transform::FabPartGizmo>() {
                        gizmo.handle_viewport_input(cx, &input, state);
                        gizmo_busy = match input.kind {
                            crate::api::ViewportInputKind::PointerDown { pos, .. } => gizmo.is_busy_at(cx, state, pos),
                            _ => gizmo.is_hovered_or_dragging(),
                        };
                    }
                    if let Some(mut handles) = self.view.widget(cx, ids!(design_overlay.shape_handles)).borrow_mut::<crate::tools::handles::FabShapeHandles>() {
                        handles.handle_viewport_input(cx, &input, state, gizmo_busy);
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
            if state.ui.in_mode(PlateMode::Product) {
                continue;
            } else if state.ui.in_mode(PlateMode::Mechanics) {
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
            crate::ui::redraw(cx, &[ids!(area_nubs)]);
        }
        let card = v.view(cx, ids!(view_flyout.options_card));
        // Accordion behavior for View options' foldable sections: opening one section smoothly
        // collapses its sibling sections.
        for (idx, (sec_path, _)) in Self::VIEW_OPTION_SECTIONS.iter().enumerate() {
            let sec = card.widget(cx, sec_path);
            match actions.find_widget_action(sec.widget_uid()).map(|a| a.cast::<makepad_widgets_core::fold_header::FoldHeaderAction>()) {
                Some(makepad_widgets_core::fold_header::FoldHeaderAction::Opening) => {
                    self.options_section = Some(idx);
                    self.options_accordion_init = true;
                    for (other_idx, (other_path, _)) in Self::VIEW_OPTION_SECTIONS.iter().enumerate() {
                        if other_idx != idx {
                            card.widget(cx, other_path).as_prop_section().set_is_open(cx, false, Animate::Yes);
                        }
                    }
                    cx.redraw_area(v.area());
                }
                Some(makepad_widgets_core::fold_header::FoldHeaderAction::Closing) => {
                    if self.options_section == Some(idx) {
                        self.options_section = None;
                        self.options_accordion_init = true;
                    }
                    cx.redraw_area(v.area());
                }
                _ => {}
            }
        }
        for (path, pick) in [
            (ids!(o_ortho), live_id!(vo_ortho)), (ids!(o_xray), live_id!(vo_xray)), (ids!(o_frame_all), live_id!(vo_frame_all)),
            (ids!(o_frame_sel), live_id!(vo_frame_sel)), (ids!(o_colours), live_id!(vo_colours)), (ids!(o_supports), live_id!(vo_supports)),
            (ids!(o_travel), live_id!(vo_travel)), (ids!(o_parts), live_id!(vo_parts)), (ids!(o_board), live_id!(vo_board)),
        ] {
            let tile = card.radio_button(cx, path);
            if tile.clicked(actions) {
                // (a framing tile is an action: it does not stay lit)
                if matches!(pick, p if p == live_id!(vo_frame_all) || p == live_id!(vo_frame_sel)) {
                    tile.set_active(cx, false, Animate::No);
                }
                Self::view_option(cx, state, pick);
            }
        }
        if state.view.uses_product_rig(&state.ui, self.pane) {
            let mut ps = state.view.product_shot;
            let mut ps_changed = false;
            for (path, rig) in [
                (ids!(o_rig_three_point), LightRig::ThreePoint),
                (ids!(o_rig_diffuse), LightRig::Diffuse),
                (ids!(o_rig_studio), LightRig::Studio),
                (ids!(o_rig_dramatic), LightRig::Dramatic),
                (ids!(o_rig_daylight), LightRig::Daylight),
            ] {
                if card.radio_button(cx, path).clicked(actions) && ps.rig != rig {
                    ps.rig = rig;
                    ps_changed = true;
                }
            }
            if let Some(rot) = card.slider(cx, ids!(o_rig_rot)).slided(actions)
                .or_else(|| card.slider(cx, ids!(o_rig_rot)).end_slide(actions))
            {
                let rot = (rot as f32).clamp(-180.0, 180.0);
                if (ps.rig_rotation_deg - rot).abs() > 1e-4 {
                    ps.rig_rotation_deg = rot;
                    ps_changed = true;
                }
            }
            if let Some(ev) = card.slider(cx, ids!(o_exposure)).slided(actions)
                .or_else(|| card.slider(cx, ids!(o_exposure)).end_slide(actions))
            {
                let ev = (ev as f32).clamp(-2.0, 2.0);
                if (ps.exposure_ev - ev).abs() > 1e-4 {
                    ps.exposure_ev = ev;
                    ps_changed = true;
                }
            }
            for (path, floor) in [
                (ids!(o_floor_matte), StudioFloor::Matte),
                (ids!(o_floor_reflective), StudioFloor::Reflective),
                (ids!(o_floor_shadow), StudioFloor::ShadowCatcher),
                (ids!(o_floor_none), StudioFloor::None),
            ] {
                if card.radio_button(cx, path).clicked(actions) && ps.floor != floor {
                    ps.floor = floor;
                    ps_changed = true;
                }
            }
            if let Some(on) = card.check_box(cx, ids!(o_studio_lights)).changed(actions) {
                if ps.studio_lights != on {
                    ps.studio_lights = on;
                    ps_changed = true;
                }
            }
            if card.button(cx, ids!(o_hdri_load)).clicked(actions) {
                cx.action(ShellAction::LoadEnvironmentExrDialog);
            }
            if card.button(cx, ids!(o_hdri_clear)).clicked(actions) {
                cx.action(ShellAction::ClearCustomEnvironmentExr);
            }

            if let Some(on) = card.check_box(cx, ids!(o_dof_enable)).changed(actions) {
                if ps.dof.enabled != on {
                    ps.dof.enabled = on;
                    if !on {
                        ps.dof.picking_focus = false;
                    }
                    ps_changed = true;
                }
            }
            if card.radio_button(cx, ids!(o_dof_pick)).clicked(actions) {
                ps.dof.picking_focus = !ps.dof.picking_focus;
                if ps.dof.picking_focus {
                    self.options_open = false;
                }
                ps_changed = true;
            }
            if card.button(cx, ids!(o_dof_reset)).clicked(actions) {
                if ps.dof.focus_override.is_some() || ps.dof.focus_offset != 0.0 || ps.dof.picking_focus {
                    ps.dof.focus_override = None;
                    ps.dof.focus_offset = 0.0;
                    ps.dof.picking_focus = false;
                    ps_changed = true;
                }
            }
            for (path, stop) in [
                (ids!(o_f_14), 1.4f32),
                (ids!(o_f_20), 2.0),
                (ids!(o_f_28), 2.8),
                (ids!(o_f_40), 4.0),
                (ids!(o_f_80), 8.0),
                (ids!(o_f_16), 16.0),
            ] {
                if card.radio_button(cx, path).clicked(actions) {
                    ps.dof.enabled = true;
                    ps.dof.f_stop = stop;
                    ps_changed = true;
                }
            }
            if let Some(f) = card.slider(cx, ids!(o_dof_fstop)).slided(actions)
                .or_else(|| card.slider(cx, ids!(o_dof_fstop)).end_slide(actions))
            {
                let f = (f as f32).clamp(1.2, 22.0);
                if !ps.dof.enabled || (ps.dof.f_stop - f).abs() > 1e-4 {
                    ps.dof.enabled = true;
                    ps.dof.f_stop = f;
                    ps_changed = true;
                }
            }
            if let Some(mm) = card.slider(cx, ids!(o_dof_focal)).slided(actions)
                .or_else(|| card.slider(cx, ids!(o_dof_focal)).end_slide(actions))
            {
                let mm = (mm as f32).clamp(18.0, 200.0);
                if !ps.dof.enabled || (ps.dof.focal_mm - mm).abs() > 1e-4 {
                    ps.dof.enabled = true;
                    ps.dof.focal_mm = mm;
                    ps_changed = true;
                }
            }
            if let Some(shift) = card.slider(cx, ids!(o_dof_focus)).slided(actions)
                .or_else(|| card.slider(cx, ids!(o_dof_focus)).end_slide(actions))
            {
                let shift = (shift as f32).clamp(-0.5, 0.5);
                if !ps.dof.enabled || ps.dof.focus_override.is_some() || (ps.dof.focus_offset - shift).abs() > 1e-4 {
                    ps.dof.enabled = true;
                    ps.dof.focus_override = None;
                    ps.dof.focus_offset = shift;
                    ps_changed = true;
                }
            }
            if let Some(bokeh) = card.slider(cx, ids!(o_dof_bokeh)).slided(actions)
                .or_else(|| card.slider(cx, ids!(o_dof_bokeh)).end_slide(actions))
            {
                let bokeh = (bokeh as f32).clamp(0.25, 4.0);
                if !ps.dof.enabled || (ps.dof.bokeh_scale - bokeh).abs() > 1e-4 {
                    ps.dof.enabled = true;
                    ps.dof.bokeh_scale = bokeh;
                    ps_changed = true;
                }
            }
            for (path, blades) in [
                (ids!(o_blades_0), 0u32),
                (ids!(o_blades_5), 5),
                (ids!(o_blades_6), 6),
                (ids!(o_blades_8), 8),
            ] {
                if card.radio_button(cx, path).clicked(actions) && (ps.dof.blades != blades || !ps.dof.enabled) {
                    ps.dof.enabled = true;
                    ps.dof.blades = blades;
                    ps_changed = true;
                }
            }
            for (path, spp) in [
                (ids!(o_spp_64), 64u32),
                (ids!(o_spp_128), 128),
                (ids!(o_spp_256), 256),
                (ids!(o_spp_512), 512),
            ] {
                if card.radio_button(cx, path).clicked(actions) && ps.samples != spp {
                    ps.samples = spp;
                    ps_changed = true;
                }
            }
            for (path, bounces) in [
                (ids!(o_bounce_4), 4u32),
                (ids!(o_bounce_8), 8),
                (ids!(o_bounce_12), 12),
                (ids!(o_bounce_16), 16),
            ] {
                if card.radio_button(cx, path).clicked(actions) && ps.max_bounces != bounces {
                    ps.max_bounces = bounces;
                    ps_changed = true;
                }
            }
            if let Some(cl) = card.slider(cx, ids!(o_clamp_indirect)).slided(actions)
                .or_else(|| card.slider(cx, ids!(o_clamp_indirect)).end_slide(actions))
            {
                let cl = (cl as f32).clamp(0.0, 20.0);
                if (ps.clamp_indirect - cl).abs() > 1e-4 {
                    ps.clamp_indirect = cl;
                    ps_changed = true;
                }
            }
            for (path, pass) in [
                (ids!(o_pass_beauty), RenderPass::Beauty),
                (ids!(o_pass_raw), RenderPass::Raw),
                (ids!(o_pass_albedo), RenderPass::Albedo),
                (ids!(o_pass_normal), RenderPass::Normal),
                (ids!(o_pass_noise), RenderPass::Noise),
            ] {
                if card.radio_button(cx, path).clicked(actions) && ps.pass != pass {
                    ps.pass = pass;
                    ps_changed = true;
                }
            }
            if let Some(on) = card.check_box(cx, ids!(o_denoise)).changed(actions) {
                if ps.denoise != on {
                    ps.denoise = on;
                    ps_changed = true;
                }
            }
            if card.button(cx, ids!(o_export_exr)).clicked(actions) {
                cx.action(ShellAction::ExportRenderExrDialog);
            }
            if card.button(cx, ids!(o_export_png)).clicked(actions) {
                cx.action(ShellAction::ExportRenderPngDialog);
            }
            if ps_changed {
                cx.action(ShellAction::SetProductShot(ps));
                cx.redraw_area(v.area());
            }
        }
        if card.button(cx, ids!(o_mc_load)).clicked(actions) {
            cx.action(ShellAction::LoadMatcapDialog);
        }
        for (path, matcap) in [
            (ids!(o_mc_off), Matcap::Off),
            (ids!(o_mc_clay), Matcap::Clay),
            (ids!(o_mc_ceramic), Matcap::Ceramic),
            (ids!(o_mc_chrome), Matcap::Chrome),
            (ids!(o_mc_gold), Matcap::Gold),
            (ids!(o_mc_wax), Matcap::Wax),
            (ids!(o_mc_jade), Matcap::Jade),
            (ids!(o_mc_zebra), Matcap::Zebra),
            (ids!(o_mc_normals), Matcap::Normals),
            (ids!(o_mc_custom), Matcap::Custom),
        ] {
            if card.radio_button(cx, path).clicked(actions) {
                if matcap == Matcap::Custom && state.view.custom_matcap.is_none() {
                    cx.action(ShellAction::LoadMatcapDialog);
                } else {
                    let next = if matcap != Matcap::Off && state.view.matcap == matcap { Matcap::Off } else { matcap };
                    cx.action(ShellAction::SetMatcap(next));
                }
                cx.redraw_area(v.area());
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
        if tv.radio_button(cx, ids!(t_paint)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            self.sketch_menu.set_open(cx, v, false);
            Self::set_mode(cx, state, toggle_mode(GizmoMode::Paint));
            cx.redraw_area(v.area());
        }
        if tv.radio_button(cx, ids!(t_sculpt)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            self.sketch_menu.set_open(cx, v, false);
            Self::set_mode(cx, state, toggle_mode(GizmoMode::Sculpt));
            cx.redraw_area(v.area());
        }
        let arrange = v.widget(cx, ids!(model_ui.context.arrange_bar));
        if arrange.button(cx, ids!(arrange_go)).clicked(actions) && !state.slice_blocks_edits() {
            cx.action(PartAction::Arrange);
        }
        // its gap: a finite length, none below zero, and only a change
        if let Some(gap) = arrange.value_input(cx, ids!(arrange_gap)).ended(actions) {
            let now = state.plate.arrange_gap.unwrap_or(8.0);
            if gap.is_finite() && gap >= 0.0 && (gap - now).abs() > 1e-9 && !state.slice_blocks_edits() {
                cx.action(PartAction::SetArrangeGap(gap));
            }
        }
        if tv.radio_button(cx, ids!(t_force)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            self.sketch_menu.set_open(cx, v, false);
            if state.force_tool() {
                Self::set_mode(cx, state, GizmoMode::Off);
            } else {
                Self::force_tool(cx, state);
            }
            cx.redraw_area(v.area());
        }
        if tv.radio_button(cx, ids!(t_array)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            self.sketch_menu.set_open(cx, v, false);
            if crate::tools::array::active() {
                crate::tools::array::cancel(cx);
            } else {
                crate::tools::array::open_from_selection(cx, state);
            }
            self.draw_keys.tools = None;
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
        for (id, cmd) in [
            (ids!(s_mirror), "mirror"),
            (ids!(s_shell), "shell"),
            (ids!(s_offset), "offset"),
        ] {
            if sb.radio_button(cx, id).clicked(actions) {
                self.draw_keys.tools = None;
                cx.action(ShellAction::Command(cmd.into()));
                cx.redraw_area(v.area());
            }
        }
        let pg = v.view(cx, ids!(render_row.modes_row.pick_group));
        for (id, kind) in PICK_KINDS {
            if pg.radio_button(cx, id).clicked(actions) {
                self.draw_keys.tools = None;
                self.sketch_menu.prim_active = false;
                self.sketch_menu.set_open(cx, v, false);
                if crate::tools::array::active() {
                    crate::tools::array::cancel(cx);
                }
                if self.shift_held && crate::tools::picks::active(state) {
                    cx.action(crate::tools::picks::PickAction::ToggleFilter(kind));
                } else if !self.shift_held && crate::tools::picks::active(state) && state.picks.filter.is_sole_kind(kind) {
                    cx.action(StageAction::Gizmo(GizmoMode::Off));
                } else {
                    if state.tool != Tool::Select {
                        cx.action(ShellAction::SetTool(Tool::Select));
                    }
                    if state.ui.gizmo != GizmoMode::Shape {
                        cx.action(StageAction::Gizmo(GizmoMode::Shape));
                    }
                    cx.action(crate::tools::picks::PickAction::Filter(kind));
                }
                cx.redraw_area(v.area());
            }
        }
        if v.radio_button(cx, ids!(render_row.modes_row.snap_toggle)).clicked(actions) {
            crate::tools::sketch::edit(cx, |d| d.snap = !d.snap);
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        if v.radio_button(cx, ids!(render_row.modes_row.auto_arrange_toggle)).clicked(actions) && state.print_mode() {
            if state.plate.auto_arranged > 0 {
                cx.action(PartAction::PinArranged);
            } else if !state.plate.parts.is_empty() {
                cx.action(PartAction::Arrange);
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        if sb.radio_button(cx, ids!(s_lay_flat)).clicked(actions) && state.print_mode() {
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
        for &(id, pitch) in SCULPT_PITCHES {
            if sb.radio_button(cx, id).clicked(actions) {
                self.draw_keys.tools = None;
                cx.action(StageAction::SculptPitch(pitch));
            }
        }
        for &(id, finish) in SCULPT_FINISHES {
            if sb.radio_button(cx, id).clicked(actions) {
                self.draw_keys.tools = None;
                cx.action(StageAction::SculptFinish(finish));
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
        if tv.radio_button(cx, ids!(t_pose)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            self.sketch_menu.set_open(cx, v, false);
            cx.action(ShellAction::SetTool(if state.tool == Tool::Pose { Tool::Select } else { Tool::Pose }));
        }
        if tv.radio_button(cx, ids!(t_clip)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            self.sketch_menu.set_open(cx, v, false);
            cx.action(ShellAction::SetTool(if state.tool == Tool::Section { Tool::Select } else { Tool::Section }));
        }
        if tv.radio_button(cx, ids!(t_measure)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            self.sketch_menu.set_open(cx, v, false);
            let m = Tool::Measure(MeasureKind::Distance);
            cx.action(ShellAction::SetTool(if matches!(state.tool, Tool::Measure(_) | Tool::MeasureFit) { Tool::Select } else { m }));
            self.draw_keys.tools = None;
        }
        let mb = v.widget(cx, ids!(model_ui.context.measure_bar));
        for (id, tool) in [
            (ids!(m_dist), Tool::Measure(MeasureKind::Distance)),
            (ids!(m_angle), Tool::Measure(MeasureKind::Angle)),
            (ids!(m_area), Tool::Measure(MeasureKind::Area)),
            (ids!(m_edge), Tool::Measure(MeasureKind::EdgeLength)),
            (ids!(m_radius), Tool::Measure(MeasureKind::Radius)),
            (ids!(m_faces), Tool::Measure(MeasureKind::FaceDistance)),
            (ids!(m_fit), Tool::MeasureFit),
        ] {
            if mb.radio_button(cx, id).clicked(actions) {
                cx.action(ShellAction::SetTool(tool));
                self.draw_keys.tools = None;
            }
        }
        if tv.radio_button(cx, ids!(t_no_trees)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            self.sketch_menu.set_open(cx, v, false);
            cx.action(ShellAction::SetTool(if state.tool == Tool::NoTrees { Tool::Select } else { Tool::NoTrees }));
        }
        if tv.radio_button(cx, ids!(t_prim)).clicked(actions) {
            let kind = self.sketch_menu.active_prim();
            if !matches!(state.tool, Tool::Primitive(_)) {
                if !state.slice_blocks_edits() {
                    cx.action(ShellAction::SetTool(Tool::Primitive(kind)));
                    self.sketch_menu.prim_active = true;
                }
                tv.radio_button(cx, ids!(t_line)).set_active(cx, false, Animate::No);
                tv.radio_button(cx, ids!(t_sketch)).set_active(cx, false, Animate::No);
                tv.radio_button(cx, ids!(t_text)).set_active(cx, false, Animate::No);
                self.sketch_menu.open_drawer(cx, v, ToolbarDrawer::Primitive);
                tv.radio_button(cx, ids!(t_prim)).set_active(cx, true, Animate::No);
            } else if !self.sketch_menu.open || self.sketch_menu.drawer != ToolbarDrawer::Primitive {
                self.sketch_menu.prim_active = true;
                self.sketch_menu.open_drawer(cx, v, ToolbarDrawer::Primitive);
                tv.radio_button(cx, ids!(t_prim)).set_active(cx, true, Animate::No);
            } else {
                self.sketch_menu.prim_active = false;
                self.sketch_menu.set_open(cx, v, false);
                cx.action(ShellAction::SetTool(Tool::Select));
                tv.radio_button(cx, ids!(t_prim)).set_active(cx, false, Animate::No);
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        if tv.radio_button(cx, ids!(t_image)).clicked(actions) {
            if matches!(state.tool, Tool::Sketch | Tool::Primitive(_)) {
                cx.action(ShellAction::SetTool(Tool::Select));
                tv.radio_button(cx, ids!(t_line)).set_active(cx, false, Animate::No);
                tv.radio_button(cx, ids!(t_sketch)).set_active(cx, false, Animate::No);
                tv.radio_button(cx, ids!(t_text)).set_active(cx, false, Animate::No);
                tv.radio_button(cx, ids!(t_prim)).set_active(cx, false, Animate::No);
            }
            self.sketch_menu.prim_active = false;
            if self.sketch_menu.open && self.sketch_menu.drawer == ToolbarDrawer::Image {
                self.sketch_menu.set_open(cx, v, false);
            } else {
                self.sketch_menu.open_drawer(cx, v, ToolbarDrawer::Image);
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        if tv.radio_button(cx, ids!(t_line)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            tv.radio_button(cx, ids!(t_prim)).set_active(cx, false, Animate::No);
            let in_line = state.tool == Tool::Sketch && self.sketch_menu.active_kind().is_line();
            if !in_line {
                let kind = self.sketch_menu.active_line_kind();
                let prev = self.sketch_menu.kind;
                crate::tools::sketch::edit(cx, |d| kind.apply_to_draft(d, prev));
                self.sketch_menu.kind = Some(kind);
                self.sketch_menu.line_kind = Some(kind);
                if state.tool != Tool::Sketch {
                    cx.action(ShellAction::SetTool(Tool::Sketch));
                }
                self.sketch_menu.open_drawer(cx, v, ToolbarDrawer::Line);
                self.sketch_menu.sync_icon(cx, v, true);
            } else if !self.sketch_menu.open || self.sketch_menu.drawer != ToolbarDrawer::Line {
                self.sketch_menu.open_drawer(cx, v, ToolbarDrawer::Line);
                self.sketch_menu.sync_icon(cx, v, true);
            } else {
                self.sketch_menu.set_open(cx, v, false);
                cx.action(ShellAction::SetTool(Tool::Select));
                self.sketch_menu.sync_icon(cx, v, false);
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        if tv.radio_button(cx, ids!(t_sketch)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            tv.radio_button(cx, ids!(t_prim)).set_active(cx, false, Animate::No);
            let in_shape = state.tool == Tool::Sketch && self.sketch_menu.active_kind().is_shape();
            if !in_shape {
                let kind = self.sketch_menu.active_shape_kind();
                let prev = self.sketch_menu.kind;
                crate::tools::sketch::edit(cx, |d| kind.apply_to_draft(d, prev));
                self.sketch_menu.kind = Some(kind);
                self.sketch_menu.shape_kind = Some(kind);
                if state.tool != Tool::Sketch {
                    cx.action(ShellAction::SetTool(Tool::Sketch));
                }
                self.sketch_menu.open_drawer(cx, v, ToolbarDrawer::Sketch);
                self.sketch_menu.sync_icon(cx, v, true);
            } else if !self.sketch_menu.open || self.sketch_menu.drawer != ToolbarDrawer::Sketch {
                self.sketch_menu.open_drawer(cx, v, ToolbarDrawer::Sketch);
                self.sketch_menu.sync_icon(cx, v, true);
            } else {
                self.sketch_menu.set_open(cx, v, false);
                cx.action(ShellAction::SetTool(Tool::Select));
                self.sketch_menu.sync_icon(cx, v, false);
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        if tv.radio_button(cx, ids!(t_text)).clicked(actions) {
            self.sketch_menu.prim_active = false;
            tv.radio_button(cx, ids!(t_prim)).set_active(cx, false, Animate::No);
            self.sketch_menu.set_open(cx, v, false);
            let in_text = state.tool == Tool::Sketch && self.sketch_menu.active_kind() == SketchToolKind::Text;
            if !in_text {
                let prev = self.sketch_menu.kind;
                crate::tools::sketch::edit(cx, |d| SketchToolKind::Text.apply_to_draft(d, prev));
                self.sketch_menu.kind = Some(SketchToolKind::Text);
                if state.tool != Tool::Sketch {
                    cx.action(ShellAction::SetTool(Tool::Sketch));
                }
                self.sketch_menu.sync_icon(cx, v, true);
            } else {
                cx.action(ShellAction::SetTool(Tool::Select));
                self.sketch_menu.sync_icon(cx, v, false);
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        // Separate floating sub-toolbars (Line/Spline, 2D Shapes, 3D Primitives, Images) to the right of `tools`:
        // picking an item arms its tool, updates the rail button icon, and smoothly slides closed.
        let sub_host = v.view(cx, ids!(model_ui.left.sub_host));
        let line_sub = sub_host.view(cx, ids!(line_sub));
        for kind in SketchToolKind::LINE_ALL {
            if line_sub.radio_button(cx, kind.button_id()).clicked(actions) {
                let prev = self.sketch_menu.kind;
                crate::tools::sketch::edit(cx, |d| kind.apply_to_draft(d, prev));
                self.sketch_menu.kind = Some(kind);
                self.sketch_menu.line_kind = Some(kind);
                self.sketch_menu.prim_active = false;
                if state.tool != Tool::Sketch {
                    cx.action(ShellAction::SetTool(Tool::Sketch));
                }
                SketchMenu::sync_line_drawer_active(cx, v, kind);
                self.sketch_menu.set_open(cx, v, false);
                self.sketch_menu.sync_icon(cx, v, true);
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        let sketch_sub = sub_host.view(cx, ids!(sketch_sub));
        for kind in SketchToolKind::SHAPE_ALL {
            if sketch_sub.radio_button(cx, kind.button_id()).clicked(actions) {
                let prev = self.sketch_menu.kind;
                crate::tools::sketch::edit(cx, |d| kind.apply_to_draft(d, prev));
                self.sketch_menu.kind = Some(kind);
                self.sketch_menu.shape_kind = Some(kind);
                self.sketch_menu.prim_active = false;
                if state.tool != Tool::Sketch {
                    cx.action(ShellAction::SetTool(Tool::Sketch));
                }
                SketchMenu::sync_drawer_active(cx, v, kind);
                self.sketch_menu.set_open(cx, v, false);
                self.sketch_menu.sync_icon(cx, v, true);
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        let prim_sub = sub_host.view(cx, ids!(prim_sub));
        for kind in PrimitiveKind::TOOLBAR {
            let Some(id) = prim_button_id(kind) else { continue };
            if prim_sub.radio_button(cx, id).clicked(actions) {
                self.sketch_menu.prim_kind = Some(kind);
                if !state.slice_blocks_edits() {
                    self.sketch_menu.prim_active = true;
                    cx.action(ShellAction::SetTool(Tool::Primitive(kind)));
                } else {
                    self.sketch_menu.prim_active = false;
                }
                SketchMenu::sync_prim_drawer_active(cx, v, kind);
                self.sketch_menu.sync_prim_icon(cx, v, self.sketch_menu.prim_active);
                self.sketch_menu.set_open(cx, v, false);
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        let image_sub = sub_host.view(cx, ids!(image_sub));
        for kind in ImageToolKind::ALL {
            if image_sub.radio_button(cx, kind.button_id()).clicked(actions) {
                if !state.slice_blocks_edits() {
                    cx.action(kind.action());
                }
                self.sketch_menu.prim_active = false;
                if matches!(state.tool, Tool::Sketch | Tool::Primitive(_)) {
                    cx.action(ShellAction::SetTool(Tool::Select));
                }
                SketchMenu::sync_image_drawer_active(cx, v);
                self.sketch_menu.set_open(cx, v, false);
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        // Contextual horizontal toolbar for 3D primitive creation workflows (Corner/Center/2pt/3pt/Height).
        let pr = v.widget(cx, ids!(model_ui.context.prim_bar));
        for (id, mode) in [
            (ids!(pr_bm_corner), crate::tools::primitive::PrimBoxMode::Corner),
            (ids!(pr_bm_center), crate::tools::primitive::PrimBoxMode::Center),
            (ids!(pr_bm_3pt), crate::tools::primitive::PrimBoxMode::ThreePoint),
        ] {
            if pr.radio_button(cx, id).clicked(actions) {
                crate::tools::primitive::edit(cx, |d| {
                    d.clear_drag();
                    d.box_mode = mode;
                });
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        for (id, mode) in [
            (ids!(pr_rm_center), crate::tools::primitive::PrimRadialMode::Center),
            (ids!(pr_rm_2pt), crate::tools::primitive::PrimRadialMode::TwoPoint),
            (ids!(pr_rm_3pt), crate::tools::primitive::PrimRadialMode::ThreePoint),
        ] {
            if pr.radio_button(cx, id).clicked(actions) {
                crate::tools::primitive::edit(cx, |d| {
                    d.clear_drag();
                    d.radial_mode = mode;
                });
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        if pr.radio_button(cx, ids!(pr_undo)).clicked(actions) {
            crate::tools::primitive::undo_step(cx);
            pr.radio_button(cx, ids!(pr_undo)).set_active(cx, false, Animate::No);
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        // Contextual horizontal toolbar for the currently active sketch object type.
        let sk = v.widget(cx, ids!(model_ui.context.sketch_bar));
        for (id, kind) in [
            (ids!(sk_lm_poly), SketchToolKind::Polyline),
            (ids!(sk_lm_spline), SketchToolKind::Spline),
        ] {
            if sk.radio_button(cx, id).clicked(actions) {
                let prev = self.sketch_menu.kind;
                crate::tools::sketch::edit(cx, |d| kind.apply_to_draft(d, prev));
                self.sketch_menu.kind = Some(kind);
                self.sketch_menu.line_kind = Some(kind);
                self.sketch_menu.sync_icon(cx, v, state.tool == Tool::Sketch);
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        for (id, mode) in [
            (ids!(sk_cm_center), crate::tools::sketch::CircleMode::Center),
            (ids!(sk_cm_2pt), crate::tools::sketch::CircleMode::TwoPoint),
            (ids!(sk_cm_3pt), crate::tools::sketch::CircleMode::ThreePoint),
            (ids!(sk_cm_tangent), crate::tools::sketch::CircleMode::Tangent),
        ] {
            if sk.radio_button(cx, id).clicked(actions) {
                crate::tools::sketch::edit(cx, |d| {
                    if d.circle_mode != mode {
                        crate::tools::sketch::clear_shape_progress(d);
                        d.circle_mode = mode;
                    }
                });
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        for (id, mode) in [
            (ids!(sk_am_3pt), crate::tools::sketch::ArcMode::ThreePoint),
            (ids!(sk_am_center), crate::tools::sketch::ArcMode::Center),
            (ids!(sk_am_tangent), crate::tools::sketch::ArcMode::Tangent),
        ] {
            if sk.radio_button(cx, id).clicked(actions) {
                crate::tools::sketch::edit(cx, |d| {
                    if d.arc_mode != mode {
                        crate::tools::sketch::clear_shape_progress(d);
                        d.arc_mode = mode;
                    }
                });
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        for (id, mode) in [
            (ids!(sk_rm_corner), crate::tools::sketch::RectMode::Corner),
            (ids!(sk_rm_center), crate::tools::sketch::RectMode::Center),
            (ids!(sk_rm_3pt), crate::tools::sketch::RectMode::ThreePoint),
        ] {
            if sk.radio_button(cx, id).clicked(actions) {
                crate::tools::sketch::edit(cx, |d| {
                    if d.rect_mode != mode {
                        crate::tools::sketch::clear_shape_progress(d);
                        d.rect_mode = mode;
                    }
                });
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        for (id, mode) in [
            (ids!(sk_pm_inscribed), crate::tools::sketch::PolyMode::Inscribed),
            (ids!(sk_pm_circumscribed), crate::tools::sketch::PolyMode::Circumscribed),
            (ids!(sk_pm_edge), crate::tools::sketch::PolyMode::Edge),
        ] {
            if sk.radio_button(cx, id).clicked(actions) {
                crate::tools::sketch::edit(cx, |d| {
                    if d.poly_mode != mode {
                        crate::tools::sketch::clear_shape_progress(d);
                        d.poly_mode = mode;
                    }
                });
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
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
        // Spiral turns & direction in sketch_bar (also live-edits any selected spiral).
        if let Some(turns) = sk.value_input(cx, ids!(sk_spiral_turns)).ended(actions).filter(|v| v.is_finite()) {
            let turns = turns.clamp(0.25, 20.0);
            crate::tools::sketch::edit(cx, |d| d.spiral_turns = turns);
            let mut by: Vec<(String, Vec<SketchSpline>)> = Vec::new();
            for s in crate::tools::sketch::selected(state) {
                let Some(shape) = s.shape.filter(|sh| sh.kind == ShapeKind::Spiral) else { continue };
                let after = crate::tools::sketch::shaped(s, SketchShape { corner: turns, ..shape });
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
        if let Some(h) = sk.value_input(cx, ids!(sk_spiral_height)).ended(actions).filter(|v| v.is_finite()) {
            let h = h.clamp(-500.0, 500.0);
            crate::tools::sketch::edit(cx, |d| d.spiral_height = h);
            let mut by: Vec<(String, Vec<SketchSpline>)> = Vec::new();
            for s in crate::tools::sketch::selected(state) {
                let Some(shape) = s.shape.filter(|sh| sh.kind == ShapeKind::Spiral) else { continue };
                let after = crate::tools::sketch::shaped(s, crate::tools::sketch::gripped_height(&shape, h));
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
        for (id, cw) in [(ids!(sk_spiral_ccw), false), (ids!(sk_spiral_cw), true)] {
            if sk.radio_button(cx, id).clicked(actions) {
                crate::tools::sketch::edit(cx, |d| d.spiral_cw = cw);
                let mut by: Vec<(String, Vec<SketchSpline>)> = Vec::new();
                for s in crate::tools::sketch::selected(state) {
                    let Some(shape) = s.shape.filter(|sh| sh.kind == ShapeKind::Spiral) else { continue };
                    let after = crate::tools::sketch::shaped(s, SketchShape { sides: u32::from(cw), ..shape });
                    match by.iter_mut().find(|(i, _)| *i == s.instance) {
                        Some((_, list)) => list.push(after),
                        None => by.push((s.instance.clone(), vec![after])),
                    }
                }
                for (instance, splines) in by {
                    cx.action(PartAction::SketchSet { instance, splines });
                }
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        if let Some(z) = sk.value_input(cx, ids!(sk_height)).ended(actions).filter(|z| z.is_finite()) {
            let allow_neg = state.modeling() || !crate::tools::sketch::is_floor_view(state, self.pane);
            let z = if allow_neg { z } else { z.max(0.0) };
            crate::tools::sketch::edit(cx, |d| d.z = z);
            self.draw_keys.tools = None;
        }
        let undo_btn = sk.radio_button(cx, ids!(sk_undo));
        if undo_btn.clicked(actions) {
            undo_btn.set_active(cx, false, Animate::No);
            crate::tools::sketch::edit(cx, |d| {
                crate::tools::sketch::undo_draft_step(d);
            });
        }
        // Unified contextual Typography bar (text placement, selected 2D/3D text, and inline 3D editing).
        if let Some(anchor) = dropdown_clicked(actions, TEXT_FONT_MENU) {
            if self.font_flyout_open {
                Self::close_font_flyout_with(cx, v, &mut self.font_flyout_open);
            } else {
                self.font_flyout_open = true;
                self.font_flyout_anchor = anchor;
                self.font_filter.clear();
                self.font_filtered = Self::filter_fonts("");
                let search = v.text_input(cx, ids!(font_flyout.font_card.font_search));
                search.set_text(cx, "");
                let list = v.portal_list(cx, ids!(font_flyout.font_card.font_list));
                let active_fam = crate::tools::sketch::contextual_text(state)
                    .map(|(t, _)| t.display_family().to_string())
                    .unwrap_or_default();
                let start_idx = self.font_filtered.iter()
                    .position(|f| f.eq_ignore_ascii_case(&active_fam))
                    .map_or(0, |i| i.saturating_sub(2));
                list.set_first_id_and_scroll(start_idx, 0.0);
                cx.set_key_focus(search.area());
                cx.redraw_area(v.area());
            }
        }
        if self.font_flyout_open {
            let search = v.text_input(cx, ids!(font_flyout.font_card.font_search));
            if let Some(q) = search.changed(actions) {
                self.font_filter = q;
                self.font_filtered = Self::filter_fonts(&self.font_filter);
                v.portal_list(cx, ids!(font_flyout.font_card.font_list)).set_first_id_and_scroll(0, 0.0);
                v.view(cx, ids!(font_flyout)).redraw(cx);
            }
            if search.returned(actions).is_some() {
                if let Some(fam) = self.font_filtered.first().cloned() {
                    crate::tools::sketch::apply_contextual_text(cx, state, false, |t| t.set_font_family(&fam));
                    self.draw_keys.tools = None;
                }
                Self::close_font_flyout_with(cx, v, &mut self.font_flyout_open);
            } else if search.escaped(actions) {
                Self::close_font_flyout_with(cx, v, &mut self.font_flyout_open);
            } else {
                let list = v.portal_list(cx, ids!(font_flyout.font_card.font_list));
                let mut picked_fam: Option<String> = None;
                for &row_idx in &self.font_visible_rows {
                    if let Some((_, item)) = list.get_item(row_idx) {
                        if item.as_view().finger_up(actions).is_some_and(|e| {
                            e.is_over && !e.cancelled && !e.is_sweep && e.device.mouse_button().is_none_or(|b| b.is_primary())
                        }) {
                            picked_fam = self.font_filtered.get(row_idx).cloned();
                            break;
                        }
                    }
                }
                if let Some(fam) = picked_fam {
                    crate::tools::sketch::apply_contextual_text(cx, state, false, |t| t.set_font_family(&fam));
                    self.draw_keys.tools = None;
                    Self::close_font_flyout_with(cx, v, &mut self.font_flyout_open);
                }
            }
        }
        if let Some(anchor) = dropdown_clicked(actions, TEXT_CUT_MENU) {
            Self::close_font_flyout_with(cx, v, &mut self.font_flyout_open);
            if let Some((txt, _)) = crate::tools::sketch::contextual_text(state) {
                let fam = txt.display_family();
                let active_cut = txt.display_cut();
                let cuts = makepad_csg_graph::font::family_cuts(&fam);
                let items: Vec<MenuItem> = cuts.iter().enumerate().map(|(i, cut)| {
                    let id = LiveId::from_str(&format!("tx_cut_{i}"));
                    MenuItem::new(id, &cut.style).radio(cut.style.eq_ignore_ascii_case(&active_cut))
                }).collect();
                self.text_cut_menu_items = cuts;
                open_menu(cx, TEXT_CUT_MENU, items, anchor, MenuPlace::Below);
            }
        }
        if let Some(picked) = menu_picked(actions, TEXT_CUT_MENU) {
            for (i, cut) in self.text_cut_menu_items.iter().enumerate() {
                if picked == LiveId::from_str(&format!("tx_cut_{i}")) {
                    let cut_clone = cut.clone();
                    crate::tools::sketch::apply_contextual_text(cx, state, false, |t| t.set_cut(&cut_clone));
                    self.draw_keys.tools = None;
                    if crate::tools::sketch::text_editing() {
                        crate::tools::sync_creation_ime(cx);
                    }
                    break;
                }
            }
        }
        let tb = v.widget(cx, ids!(model_ui.context.text_bar));
        if let Some(sz) = tb.value_input(cx, ids!(tx_size)).ended(actions).filter(|v| v.is_finite() && *v >= 1.0) {
            let sz = sz.clamp(1.0, 500.0);
            crate::tools::sketch::apply_contextual_text(cx, state, false, |t| t.size = sz);
            if crate::tools::sketch::text_editing() {
                cx.set_key_focus(Area::Empty);
                crate::tools::sync_creation_ime(cx);
            }
            self.draw_keys.tools = None;
        } else if let Some(sz) = tb.value_input(cx, ids!(tx_size)).changed(actions).filter(|v| v.is_finite() && *v >= 1.0) {
            let sz = sz.clamp(1.0, 500.0);
            crate::tools::sketch::apply_contextual_text(cx, state, true, |t| t.size = sz);
            self.draw_keys.tools = None;
        }
        if let Some(sp_val) = tb.value_input(cx, ids!(tx_tracking)).ended(actions).filter(|v| v.is_finite()) {
            let sp_val = sp_val.clamp(-20.0, 100.0);
            crate::tools::sketch::apply_contextual_text(cx, state, false, |t| t.spacing = sp_val);
            if crate::tools::sketch::text_editing() {
                cx.set_key_focus(Area::Empty);
                crate::tools::sync_creation_ime(cx);
            }
            self.draw_keys.tools = None;
        } else if let Some(sp_val) = tb.value_input(cx, ids!(tx_tracking)).changed(actions).filter(|v| v.is_finite()) {
            let sp_val = sp_val.clamp(-20.0, 100.0);
            crate::tools::sketch::apply_contextual_text(cx, state, true, |t| t.spacing = sp_val);
            self.draw_keys.tools = None;
        }
        if let Some(lh) = tb.value_input(cx, ids!(tx_line_height)).ended(actions).filter(|v| v.is_finite() && *v >= 0.4) {
            let lh = lh.clamp(0.4, 6.0);
            crate::tools::sketch::apply_contextual_text(cx, state, false, |t| t.line_height = lh);
            if crate::tools::sketch::text_editing() {
                cx.set_key_focus(Area::Empty);
                crate::tools::sync_creation_ime(cx);
            }
            self.draw_keys.tools = None;
        } else if let Some(lh) = tb.value_input(cx, ids!(tx_line_height)).changed(actions).filter(|v| v.is_finite() && *v >= 0.4) {
            let lh = lh.clamp(0.4, 6.0);
            crate::tools::sketch::apply_contextual_text(cx, state, true, |t| t.line_height = lh);
            self.draw_keys.tools = None;
        }
        for (id, align) in [
            (ids!(tx_align_left), 0u8),
            (ids!(tx_align_center), 1u8),
            (ids!(tx_align_right), 2u8),
        ] {
            if tb.radio_button(cx, id).clicked(actions) {
                crate::tools::sketch::apply_contextual_text(cx, state, false, |t| t.set_align(align));
                if crate::tools::sketch::text_editing() {
                    crate::tools::sync_creation_ime(cx);
                }
                self.draw_keys.tools = None;
            }
        }
        if tb.radio_button(cx, ids!(tx_kern)).clicked(actions) {
            crate::tools::sketch::apply_contextual_text(cx, state, false, |t| t.kerning = !t.kerning);
            if crate::tools::sketch::text_editing() {
                crate::tools::sync_creation_ime(cx);
            }
            self.draw_keys.tools = None;
        }
        if tb.radio_button(cx, ids!(tx_caps)).clicked(actions) {
            crate::tools::sketch::apply_contextual_text(cx, state, false, |t| t.uppercase = !t.uppercase);
            if crate::tools::sketch::text_editing() {
                crate::tools::sync_creation_ime(cx);
            }
            self.draw_keys.tools = None;
        }
        // the selected splines' row: the solids made of them (of one sketch: the first's)
        let sp = v.widget(cx, ids!(model_ui.context.spline_bar));
        if let Some(h) = sp.value_input(cx, ids!(sp_height)).ended(actions).filter(|h| h.is_finite() && h.abs() >= 0.1) {
            self.extrude_h = h;
        }
        let sel = crate::tools::sketch::selected(state);
        let instance = sel.first().map(|s| s.instance.clone());
        let of: Vec<&SketchSpline> = sel.iter().copied().filter(|s| Some(&s.instance) == instance.as_ref()).collect();
        let say = |cx: &mut Cx, why: &str| cx.action(ShellAction::Notice { view: NoticeView::Plate, text: why.into() });
        if sp.button(cx, ids!(sp_close)).clicked(actions) {
            crate::tools::sketch::close_selected(cx, state);
            self.draw_keys.tools = None;
        }
        if sp.button(cx, ids!(sp_open)).clicked(actions) {
            crate::tools::sketch::open_selected(cx, state);
            self.draw_keys.tools = None;
        }
        // Selected Spiral parametric controls in spline_bar.
        if let Some(turns) = sp.value_input(cx, ids!(sp_spiral_turns)).ended(actions).filter(|v| v.is_finite()) {
            let turns = turns.clamp(0.25, 20.0);
            if let [s] = sel.as_slice() {
                if let Some(shape) = s.shape.filter(|sh| sh.kind == ShapeKind::Spiral) {
                    let after = crate::tools::sketch::shaped(s, SketchShape { corner: turns, ..shape });
                    cx.action(PartAction::SketchSet { instance: s.instance.clone(), splines: vec![after] });
                    self.draw_keys.tools = None;
                }
            }
        }
        if let Some(inner) = sp.value_input(cx, ids!(sp_spiral_inner)).ended(actions).filter(|v| v.is_finite()) {
            if let [s] = sel.as_slice() {
                if let Some(shape) = s.shape.filter(|sh| sh.kind == ShapeKind::Spiral) {
                    let max_in = if shape.height.abs() > 1e-3 { 250.0 } else { (shape.size[0] * 0.95).max(0.0) };
                    let inner = inner.clamp(0.0, max_in);
                    let after = crate::tools::sketch::shaped(s, SketchShape { size: [shape.size[0], inner], ..shape });
                    cx.action(PartAction::SketchSet { instance: s.instance.clone(), splines: vec![after] });
                    self.draw_keys.tools = None;
                }
            }
        }
        if let Some(h) = sp.value_input(cx, ids!(sp_spiral_height)).ended(actions).filter(|v| v.is_finite()) {
            if let [s] = sel.as_slice() {
                if let Some(shape) = s.shape.filter(|sh| sh.kind == ShapeKind::Spiral) {
                    let after = crate::tools::sketch::shaped(s, crate::tools::sketch::gripped_height(&shape, h));
                    cx.action(PartAction::SketchSet { instance: s.instance.clone(), splines: vec![after] });
                    self.draw_keys.tools = None;
                }
            }
        }
        // Insert vertex mode toggle (same behavior as Ctrl+click on a spline segment).
        if sp.button(cx, ids!(sp_insert)).clicked(actions) || sp.button(cx, ids!(sp_insert_accent)).clicked(actions) {
            let next = !crate::tools::sketch::insert_vertex_mode();
            crate::tools::sketch::set_insert_vertex_mode(cx, next);
            self.draw_keys.tools = None;
        }
        // Interactive Offset Curve controls.
        if sp.button(cx, ids!(sp_offset)).clicked(actions) {
            crate::tools::sketch::start_offset_op(cx, state);
            self.draw_keys.tools = None;
        }
        if let Some(dist) = sp.value_input(cx, ids!(sp_offset_val)).changed(actions).or_else(|| sp.value_input(cx, ids!(sp_offset_val)).ended(actions)).filter(|v| v.is_finite()) {
            crate::tools::sketch::set_offset_distance(cx, dist);
            self.draw_keys.tools = None;
        }
        if sp.button(cx, ids!(sp_offset_apply)).clicked(actions) {
            crate::tools::sketch::commit_offset_op(cx, state);
            self.draw_keys.tools = None;
        }
        if sp.button(cx, ids!(sp_offset_cancel)).clicked(actions) {
            crate::tools::sketch::cancel_offset_op(cx);
            self.draw_keys.tools = None;
        }
        // Interactive Bridge Splines controls.
        if sp.button(cx, ids!(sp_bridge)).clicked(actions) {
            crate::tools::sketch::start_bridge_op(cx, state);
            self.draw_keys.tools = None;
        }
        if let Some(sm) = sp.value_input(cx, ids!(sp_bridge_smooth)).changed(actions).or_else(|| sp.value_input(cx, ids!(sp_bridge_smooth)).ended(actions)).filter(|v| v.is_finite()) {
            crate::tools::sketch::set_bridge_smoothness(cx, sm);
            self.draw_keys.tools = None;
        }
        if sp.button(cx, ids!(sp_bridge_swap)).clicked(actions) {
            crate::tools::sketch::swap_bridge_ends(cx);
            self.draw_keys.tools = None;
        }
        if sp.radio_button(cx, ids!(sp_bridge_join)).clicked(actions) {
            let next = !crate::tools::sketch::draft().bridge_op.is_some_and(|b| b.join);
            crate::tools::sketch::set_bridge_join(cx, next);
            self.draw_keys.tools = None;
        }
        if sp.button(cx, ids!(sp_bridge_apply)).clicked(actions) {
            crate::tools::sketch::commit_bridge_op(cx, state);
            self.draw_keys.tools = None;
        }
        if sp.button(cx, ids!(sp_bridge_cancel)).clicked(actions) {
            crate::tools::sketch::cancel_bridge_op(cx);
            self.draw_keys.tools = None;
        }
        if sp.button(cx, ids!(sp_loft)).clicked(actions) {
            let splines: Vec<(String, String)> = sel.iter().map(|s| (s.instance.clone(), s.name.clone())).collect();
            if splines.len() < 2 {
                say(cx, "Loft: select two or more splines (Shift+click)");
            } else {
                cx.action(PartAction::SketchLoft { splines });
            }
        }
        // Extrude raises or lowers any selected shape, spline (open splines as flat sheets;
        // surface-drawn closed shapes auto-union up or auto-subtract down), overlapping fill
        // region(s), or closed line-segment composition.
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
                            taper: [1.0, 1.0],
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
                    let sk_draft = crate::tools::sketch::draft();
                    let conformal = sk_draft.project_conformal;
                    if sel.len() >= 2 {
                        if let Some(target) = crate::tools::sketch::selected_surface_host(state, &sk_draft) {
                            let splines: Vec<(String, String)> = sel.iter().map(|s| (s.instance.clone(), s.name.clone())).collect();
                            cx.action(PartAction::SketchSurfaceExtrudeMany {
                                splines,
                                target,
                                height: self.extrude_h,
                            });
                            crate::tools::sketch::clear_selection(cx);
                        } else {
                            let mut make_batches: Vec<(String, Vec<SketchMake>)> = Vec::new();
                            let mut surface_groups: Vec<(String, Vec<(String, String)>)> = Vec::new();
                            let mut special_any = false;
                            let mut push_make = |inst: &str, m: SketchMake| {
                                if let Some((_, list)) = make_batches.iter_mut().find(|(i, _)| i == inst) {
                                    list.push(m);
                                } else {
                                    make_batches.push((inst.to_string(), vec![m]));
                                }
                            };
                            for s in &sel {
                                if !s.closed {
                                    if s.points.len() >= 2 {
                                        push_make(&s.instance, SketchMake::Wall { of: s.name.clone(), rim: String::new(), height: self.extrude_h, thickness: 2.0, outward: true, sheet: true, taper: [1.0, 1.0] });
                                    } else {
                                        say(cx, "Extrude: spline needs at least 2 points");
                                    }
                                } else if let Some(proj) = &s.project {
                                    cx.action(PartAction::SketchProjectExtrude {
                                        instance: s.instance.clone(),
                                        spline: s.name.clone(),
                                        target: proj.target.clone(),
                                        dir: proj.dir,
                                        height: self.extrude_h,
                                        conformal,
                                    });
                                    special_any = true;
                                } else if let Some(target) = crate::tools::sketch::surface_host_of(state, &sk_draft, s) {
                                    if let Some((_, list)) = surface_groups.iter_mut().find(|(t, _)| *t == target) {
                                        list.push((s.instance.clone(), s.name.clone()));
                                    } else {
                                        surface_groups.push((target, vec![(s.instance.clone(), s.name.clone())]));
                                    }
                                } else {
                                    push_make(&s.instance, SketchMake::Extrude { of: s.name.clone(), height: self.extrude_h, top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false, taper: [1.0, 1.0], twist: 0.0 });
                                }
                            }
                            for (target, splines) in surface_groups {
                                if splines.len() == 1 {
                                    let (instance, spline) = splines.into_iter().next().unwrap();
                                    cx.action(PartAction::SketchSurfaceExtrude { instance, spline, target, height: self.extrude_h });
                                } else if splines.len() > 1 {
                                    cx.action(PartAction::SketchSurfaceExtrudeMany { splines, target, height: self.extrude_h });
                                }
                                special_any = true;
                            }
                            let made_any = if make_batches.len() == 1 {
                                let (inst, makes) = make_batches.into_iter().next().unwrap();
                                if makes.len() == 1 {
                                    cx.action(PartAction::SketchMake { instance: inst, make: makes.into_iter().next().unwrap() });
                                    true
                                } else if !makes.is_empty() {
                                    cx.action(PartAction::SketchMakeMany { instance: inst, makes });
                                    true
                                } else {
                                    false
                                }
                            } else if make_batches.len() > 1 {
                                cx.action(PartAction::SketchMakeBatch { batches: make_batches });
                                true
                            } else {
                                false
                            };
                            if made_any || special_any {
                                crate::tools::sketch::clear_selection(cx);
                            }
                        }
                    } else {
                        let mut makes = Vec::new();
                        let mut special_any = false;
                        for s in &of {
                            if !s.closed {
                                if s.points.len() >= 2 {
                                    makes.push(SketchMake::Wall { of: s.name.clone(), rim: String::new(), height: self.extrude_h, thickness: 2.0, outward: true, sheet: true, taper: [1.0, 1.0] });
                                } else {
                                    say(cx, "Extrude: spline needs at least 2 points");
                                }
                            } else if let Some(proj) = &s.project {
                                cx.action(PartAction::SketchProjectExtrude {
                                    instance: s.instance.clone(),
                                    spline: s.name.clone(),
                                    target: proj.target.clone(),
                                    dir: proj.dir,
                                    height: self.extrude_h,
                                    conformal,
                                });
                                special_any = true;
                            } else if let Some(target) = crate::tools::sketch::surface_host_of(state, &sk_draft, s) {
                                cx.action(PartAction::SketchSurfaceExtrude {
                                    instance: s.instance.clone(),
                                    spline: s.name.clone(),
                                    target,
                                    height: self.extrude_h,
                                });
                                special_any = true;
                            } else {
                                makes.push(SketchMake::Extrude { of: s.name.clone(), height: self.extrude_h, top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false, taper: [1.0, 1.0], twist: 0.0 });
                            }
                        }
                        if let Some(inst) = instance.clone() {
                            if makes.len() == 1 {
                                cx.action(PartAction::SketchMake { instance: inst, make: makes.into_iter().next().unwrap() });
                                crate::tools::sketch::clear_selection(cx);
                            } else if !makes.is_empty() {
                                cx.action(PartAction::SketchMakeMany { instance: inst, makes });
                                crate::tools::sketch::clear_selection(cx);
                            } else if special_any {
                                crate::tools::sketch::clear_selection(cx);
                            }
                        }
                    }
                }
            }
        }
        if sp.button(cx, ids!(sp_sheet)).clicked(actions) {
            let mut batches: Vec<(String, Vec<SketchMake>)> = Vec::new();
            for s in &sel {
                if (s.closed && s.points.len() >= 3) || (!s.closed && s.points.len() >= 2) {
                    let m = SketchMake::Wall { of: s.name.clone(), rim: String::new(), height: self.extrude_h, thickness: 2.0, outward: true, sheet: true, taper: [1.0, 1.0] };
                    if let Some((_, list)) = batches.iter_mut().find(|(i, _)| i == &s.instance) {
                        list.push(m);
                    } else {
                        batches.push((s.instance.clone(), vec![m]));
                    }
                }
            }
            if batches.len() == 1 {
                let (inst, makes) = batches.into_iter().next().unwrap();
                if makes.len() == 1 {
                    cx.action(PartAction::SketchMake { instance: inst, make: makes.into_iter().next().unwrap() });
                    crate::tools::sketch::clear_selection(cx);
                } else if !makes.is_empty() {
                    cx.action(PartAction::SketchMakeMany { instance: inst, makes });
                    crate::tools::sketch::clear_selection(cx);
                }
            } else if batches.len() > 1 {
                cx.action(PartAction::SketchMakeBatch { batches });
                crate::tools::sketch::clear_selection(cx);
            }
        }
        if sp.button(cx, ids!(sp_wall)).clicked(actions) {
            let mut batches: Vec<(String, Vec<SketchMake>)> = Vec::new();
            for s in &sel {
                if (s.closed && s.points.len() >= 3) || (!s.closed && s.points.len() >= 2) {
                    let m = SketchMake::Wall { of: s.name.clone(), rim: String::new(), height: self.extrude_h, thickness: 2.0, outward: true, sheet: false, taper: [1.0, 1.0] };
                    if let Some((_, list)) = batches.iter_mut().find(|(i, _)| i == &s.instance) {
                        list.push(m);
                    } else {
                        batches.push((s.instance.clone(), vec![m]));
                    }
                }
            }
            if batches.len() == 1 {
                let (inst, makes) = batches.into_iter().next().unwrap();
                if makes.len() == 1 {
                    cx.action(PartAction::SketchMake { instance: inst, make: makes.into_iter().next().unwrap() });
                    crate::tools::sketch::clear_selection(cx);
                } else if !makes.is_empty() {
                    cx.action(PartAction::SketchMakeMany { instance: inst, makes });
                    crate::tools::sketch::clear_selection(cx);
                }
            } else if batches.len() > 1 {
                cx.action(PartAction::SketchMakeBatch { batches });
                crate::tools::sketch::clear_selection(cx);
            }
        }
        if sp.button(cx, ids!(sp_lathe)).clicked(actions) {
            let mut batches: Vec<(String, Vec<SketchMake>)> = Vec::new();
            for s in &sel {
                if (s.closed && s.points.len() >= 3) || (!s.closed && s.points.len() >= 2) {
                    let wall = if s.closed { 0.0 } else { 2.0 };
                    let m = SketchMake::Lathe { of: s.name.clone(), wall };
                    if let Some((_, list)) = batches.iter_mut().find(|(i, _)| i == &s.instance) {
                        list.push(m);
                    } else {
                        batches.push((s.instance.clone(), vec![m]));
                    }
                }
            }
            if batches.len() == 1 {
                let (inst, makes) = batches.into_iter().next().unwrap();
                if makes.len() == 1 {
                    cx.action(PartAction::SketchMake { instance: inst, make: makes.into_iter().next().unwrap() });
                } else if !makes.is_empty() {
                    cx.action(PartAction::SketchMakeMany { instance: inst, makes });
                }
            } else if batches.len() > 1 {
                cx.action(PartAction::SketchMakeBatch { batches });
            } else {
                say(cx, "Revolve: select a spline or shape first");
            }
        }
        if sp.button(cx, ids!(sp_sweep)).clicked(actions)
            || sp.button(cx, ids!(sp_sweep_accent)).clicked(actions)
        {
            if !crate::tools::sketch::trigger_sweep(cx, state) {
                say(cx, "Sweep: select a closed shape or spline (profile), then click Sweep and pick a rail curve");
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        if sp.button(cx, ids!(sp_project)).clicked(actions) {
            if crate::tools::sketch::is_project_picking() {
                crate::tools::sketch::cancel_project_pick(cx);
            } else if !crate::tools::sketch::start_project_pick(cx, state) {
                say(cx, "Project: select a 2D shape or spline first");
            }
        }
        if sp.button(cx, ids!(sp_slice)).clicked(actions)
            || sp.button(cx, ids!(sp_slice_accent)).clicked(actions)
        {
            if !crate::tools::sketch::trigger_slice(cx, state) {
                say(cx, "Slice: select a 2D spline or drawing shape first");
            }
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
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
        if sp.button(cx, ids!(sp_array)).clicked(actions) {
            crate::tools::array::open_from_selection(cx, state);
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        // the selected open Lathe: wall thickness (+ outward, - inward, 0 mm: closed solid)
        if let Some((instance, name, SketchMake::Lathe { of, wall })) = selected_lathe(state) {
            let sp = v.widget(cx, ids!(model_ui.context.spline_bar));
            if let Some(w) = sp.value_input(cx, ids!(la_wall)).ended(actions).filter(|v| v.is_finite()) {
                let w = w.clamp(-50.0, 50.0);
                let next = if w.abs() < 0.05 { 0.0 } else { w };
                if (next - wall).abs() > 1e-6 {
                    cx.action(PartAction::SketchRemake { instance, name, make: SketchMake::Lathe { of, wall: next } });
                    self.draw_keys.tools = None;
                }
            }
        }
        // the selected extrusion's or loft's geometry, bevels, and Convert-to-spline action
        let ex = v.widget(cx, ids!(model_ui.context.bevel_bar));
        let ended_any_bevel = ex.value_input(cx, ids!(ex_height)).ended(actions).is_some()
            || ex.value_input(cx, ids!(ex_taper)).ended(actions).is_some()
            || ex.value_input(cx, ids!(ex_twist)).ended(actions).is_some()
            || ex.value_input(cx, ids!(ex_top)).ended(actions).is_some()
            || ex.value_input(cx, ids!(ex_bottom)).ended(actions).is_some();
        let active_extrusion = selected_extrusion(state).or_else(|| {
            if !ended_any_bevel {
                return None;
            }
            let (inst, name, _) = self.last_extrusion.as_ref()?;
            state
                .plate
                .sketch_solids
                .iter()
                .find(|(i, n, _)| i == inst && n == name)
                .filter(|(_, _, m)| {
                    matches!(m, SketchMake::Extrude { .. } | SketchMake::ExtrudeRegion { .. } | SketchMake::Loft { wall: None, .. })
                })
                .cloned()
        });
        if let Some((instance, name, make)) = active_extrusion {
            if ex.button(cx, ids!(ex_to_spline)).clicked(actions)
                || ex.button(cx, ids!(ex_to_spline_accent)).clicked(actions)
            {
                self.bevel_drag_base = None;
                cx.action(PartAction::SketchExtrudeToLoft { instance, name });
            } else {
                let (height, taper, twist, top, bottom, top_chamfer, bottom_chamfer) = match &make {
                    SketchMake::Extrude { height, taper, twist, top, bottom, top_chamfer, bottom_chamfer, .. }
                    | SketchMake::ExtrudeRegion { height, taper, twist, top, bottom, top_chamfer, bottom_chamfer, .. } => {
                        (*height, *taper, *twist, *top, *bottom, *top_chamfer, *bottom_chamfer)
                    }
                    SketchMake::Loft { top, bottom, top_chamfer, bottom_chamfer, .. } => {
                        (0.0, [1.0, 1.0], 0.0, *top, *bottom, *top_chamfer, *bottom_chamfer)
                    }
                    _ => unreachable!(),
                };
                let (base_top_ch, base_bot_ch) = match &self.bevel_drag_base {
                    Some((bi, bn, tch, bch)) if *bi == instance && *bn == name => (*tch, *bch),
                    _ => (top_chamfer, bottom_chamfer),
                };
                let with_vals = |h: f64, tp: [f64; 2], tw: f64, t: f64, b: f64, tch: bool, bch: bool| -> SketchMake {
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
                if let Some(h) = ex.value_input(cx, ids!(ex_height)).ended(actions).filter(|h| h.is_finite() && h.abs() >= 0.1) { next.0 = h; ended = true; }
                if let Some(tp) = ex.value_input(cx, ids!(ex_taper)).ended(actions).filter(|v| v.is_finite() && *v > 0.0) { let s = (tp / 100.0).clamp(0.05, 8.0); next.1 = [s, s]; ended = true; }
                if let Some(tw) = ex.value_input(cx, ids!(ex_twist)).ended(actions).filter(|v| v.is_finite()) { next.2 = tw.clamp(-360.0, 360.0); ended = true; }
                if let Some(t) = ex.value_input(cx, ids!(ex_top)).ended(actions).filter(|t| t.is_finite()) {
                    let (v, ch) = signed_edge_bevel(t, base_top_ch);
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
                    let (v, ch) = signed_edge_bevel(b, base_bot_ch);
                    next.4 = v;
                    next.6 = ch;
                    let field = ex.value_input(cx, ids!(ex_bottom));
                    set_value_input_label(cx, &field, edge_bevel_label(false, ch));
                    if b < 0.0 {
                        field.set_value(cx, v);
                    }
                    ended = true;
                }
                if ended {
                    self.bevel_drag_base = None;
                }
                // While a live preview is on screen, `state.plate.sketch_solids` already holds the
                // previewed values, so compare against committed state in the app rather than
                // dropping the commit on release.
                if next != (height, taper, twist, top, bottom, top_chamfer, bottom_chamfer) || (ended && state.plate.preview) {
                    let (h, tp, tw, t, b, tch, bch) = next;
                    cx.action(PartAction::SketchRemake { instance, name, make: with_vals(h, tp, tw, t, b, tch, bch) });
                } else if ended {
                    cx.action(PartAction::SketchPreview(None));
                } else {
                    let mut live = (height, taper, twist, top, bottom, top_chamfer, bottom_chamfer);
                    let mut changed = false;
                    if let Some(h) = ex.value_input(cx, ids!(ex_height)).changed(actions).filter(|h| h.is_finite() && h.abs() >= 0.1) { live.0 = h; changed = true; }
                    if let Some(tp) = ex.value_input(cx, ids!(ex_taper)).changed(actions).filter(|v| v.is_finite() && *v > 0.0) { let s = (tp / 100.0).clamp(0.05, 8.0); live.1 = [s, s]; changed = true; }
                    if let Some(tw) = ex.value_input(cx, ids!(ex_twist)).changed(actions).filter(|v| v.is_finite()) { live.2 = tw.clamp(-360.0, 360.0); changed = true; }
                    if let Some(t) = ex.value_input(cx, ids!(ex_top)).changed(actions).filter(|t| t.is_finite()) {
                        if self.bevel_drag_base.as_ref().is_none_or(|(bi, bn, _, _)| *bi != instance || *bn != name) {
                            self.bevel_drag_base = Some((instance.clone(), name.clone(), top_chamfer, bottom_chamfer));
                        }
                        let (v, ch) = signed_edge_bevel(t, base_top_ch);
                        live.3 = v;
                        live.5 = ch;
                        set_value_input_label(cx, &ex.value_input(cx, ids!(ex_top)), edge_bevel_label(true, ch));
                        changed = true;
                    }
                    if let Some(b) = ex.value_input(cx, ids!(ex_bottom)).changed(actions).filter(|b| b.is_finite()) {
                        if self.bevel_drag_base.as_ref().is_none_or(|(bi, bn, _, _)| *bi != instance || *bn != name) {
                            self.bevel_drag_base = Some((instance.clone(), name.clone(), top_chamfer, bottom_chamfer));
                        }
                        let (v, ch) = signed_edge_bevel(b, base_bot_ch);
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
        // Contextual overlapping 3D object actions (Combine / Subtract / Intersect + Cancel pick).
        let mb = v.widget(cx, ids!(model_ui.context.merge_bar));
        for (id, op) in [
            (ids!(merge_combine), ComposeOp::Combine),
            (ids!(merge_subtract), ComposeOp::Subtract),
            (ids!(merge_intersect), ComposeOp::Intersect),
        ] {
            if mb.radio_button(cx, id).clicked(actions) {
                crate::tools::merge::trigger_overlap_op(cx, state, op);
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        if mb.button(cx, ids!(merge_cancel)).clicked(actions) {
            crate::tools::merge::cancel_overlap_pick(cx);
            self.draw_keys.tools = None;
            cx.redraw_area(v.area());
        }
        // Interactive Object Array bar (Line / Grid / Circular for 2D shapes and 3D objects).
        if crate::tools::array::active() {
            use crate::tools::array::{ArrayAxis, ArrayKind};
            let ab = v.widget(cx, ids!(model_ui.context.array_bar));
            if ab.radio_button(cx, ids!(ar_line)).clicked(actions) {
                crate::tools::array::set_kind(cx, ArrayKind::Line);
                self.draw_keys.tools = None;
            }
            if ab.radio_button(cx, ids!(ar_grid)).clicked(actions) {
                crate::tools::array::set_kind(cx, ArrayKind::Grid);
                self.draw_keys.tools = None;
            }
            if ab.radio_button(cx, ids!(ar_circular)).clicked(actions) {
                crate::tools::array::set_kind(cx, ArrayKind::Circular);
                self.draw_keys.tools = None;
            }
            let mut apply_num = |id: &[LiveId], mark_steps: bool, apply: &dyn Fn(&mut crate::tools::array::ArrayDraft, f64)| {
                let field = ab.value_input(cx, id);
                if let Some(val) = field.ended(actions).filter(|v| v.is_finite()) {
                    crate::tools::array::commit_value_edit(cx, mark_steps, |d| apply(d, val));
                    self.draw_keys.tools = None;
                } else if let Some(val) = field.changed(actions).filter(|v| v.is_finite()) {
                    crate::tools::array::preview_value_edit(cx, mark_steps, |d| apply(d, val));
                    self.draw_keys.tools = None;
                }
            };
            for (id, idx) in [(ids!(ar_dx), 0usize), (ids!(ar_dy), 1), (ids!(ar_dz), 2)] {
                apply_num(id, true, &|d, val| d.line_step[idx] = val.clamp(-400.0, 400.0));
            }
            apply_num(ids!(ar_count), false, &|d, cnt| d.count = (cnt.round() as i64).clamp(2, 64) as u32);
            apply_num(ids!(ar_cols), false, &|d, cols| {
                d.cols = (cols.round() as i64).clamp(1, 20) as u32;
                if d.cols == 1 && d.rows == 1 && d.layers == 1 { d.rows = 2; }
            });
            apply_num(ids!(ar_rows), false, &|d, rows| {
                d.rows = (rows.round() as i64).clamp(1, 20) as u32;
                if d.cols == 1 && d.rows == 1 && d.layers == 1 { d.cols = 2; }
            });
            apply_num(ids!(ar_layers), false, &|d, layers| {
                d.layers = (layers.round() as i64).clamp(1, 20) as u32;
                if d.cols == 1 && d.rows == 1 && d.layers == 1 { d.cols = 2; }
            });
            apply_num(ids!(ar_sx), true, &|d, sx| d.step_x = sx.clamp(-400.0, 400.0));
            apply_num(ids!(ar_sy), true, &|d, sy| d.step_y = sy.clamp(-400.0, 400.0));
            apply_num(ids!(ar_sz), true, &|d, sz| d.step_z = sz.clamp(-400.0, 400.0));
            apply_num(ids!(ar_ccount), false, &|d, cnt| d.circ_count = (cnt.round() as i64).clamp(2, 64) as u32);
            apply_num(ids!(ar_angle), false, &|d, ang| d.circ_angle = ang.clamp(-360.0, 360.0));
            {
                let field = ab.value_input(cx, ids!(ar_radius));
                if let Some(r) = field.ended(actions).filter(|v| v.is_finite() && *v >= 1.0) {
                    crate::tools::array::set_circ_radius(cx, r);
                    self.draw_keys.tools = None;
                } else if let Some(r) = field.changed(actions).filter(|v| v.is_finite() && *v >= 1.0) {
                    crate::tools::array::preview_circ_radius(cx, r);
                    self.draw_keys.tools = None;
                }
            }
            for (id, ax) in [(ids!(ar_ax_x), ArrayAxis::X), (ids!(ar_ax_y), ArrayAxis::Y), (ids!(ar_ax_z), ArrayAxis::Z)] {
                if ab.radio_button(cx, id).clicked(actions) {
                    crate::tools::array::set_circ_axis(cx, ax);
                    self.draw_keys.tools = None;
                }
            }
            if ab.radio_button(cx, ids!(ar_rotate)).clicked(actions) {
                crate::tools::array::edit_undoable(cx, false, |d| d.circ_rotate = !d.circ_rotate);
                self.draw_keys.tools = None;
            }
            if ab.radio_button(cx, ids!(ar_linked)).clicked(actions) {
                crate::tools::array::edit_undoable(cx, false, |d| d.full_copy = false);
                self.draw_keys.tools = None;
            }
            if ab.radio_button(cx, ids!(ar_full_copy)).clicked(actions) {
                crate::tools::array::edit_undoable(cx, false, |d| d.full_copy = true);
                self.draw_keys.tools = None;
            }
            if ab.button(cx, ids!(ar_apply)).clicked(actions) {
                crate::tools::array::apply(cx, state);
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
            if ab.button(cx, ids!(ar_cancel)).clicked(actions) {
                crate::tools::array::cancel(cx);
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        // Linked instance(s) contextual "Make real" button.
        if v.widget(cx, ids!(model_ui.context.instance_bar)).button(cx, ids!(inst_make_real)).clicked(actions)
            && !state.slice_blocks_edits()
        {
            let objects = crate::ui::parts::selected_linked_objects(state);
            if !objects.is_empty() {
                cx.action(PartAction::MakeReal { objects });
                self.draw_keys.tools = None;
                cx.redraw_area(v.area());
            }
        }
        // Selected merged object's intersection seam bevel / chamfer (live preview while scrubbing).
        let sb = v.widget(cx, ids!(model_ui.context.seam_bar));
        let seam_ended_val = sb.value_input(cx, ids!(seam_val)).ended(actions).filter(|v| v.is_finite());
        let active_seam_ctx = crate::tools::merge::active_seam(state)
            .map(|s| (s.instance.clone(), s.value, s.chamfer, s.max))
            .or_else(|| {
                seam_ended_val?;
                let (inst, val, ch, max) = self.last_seam.as_ref()?;
                state
                    .plate
                    .merged_seams
                    .iter()
                    .find(|s| s.instance == *inst)
                    .map(|s| (s.instance.clone(), s.value, s.chamfer, s.max))
                    .or_else(|| Some((inst.clone(), *val, *ch, *max)))
            });
        if let Some((seam_instance, seam_value, seam_chamfer, seam_max)) = active_seam_ctx {
            let mut next = (seam_value, seam_chamfer);
            let mut ended = false;
            if let Some(val) = seam_ended_val {
                next.0 = val.clamp(0.0, seam_max);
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
            // While a live preview is active, `state.plate.merged_seams` already carries the
            // previewed value, so commit on release and let the app compare against committed state.
            if next != (seam_value, seam_chamfer) || (ended && state.plate.preview) {
                cx.action(PartAction::SeamBevel {
                    instance: seam_instance,
                    value: next.0,
                    chamfer: next.1,
                });
            } else if ended {
                cx.action(PartAction::SeamBevelPreview(None));
            } else if let Some(val) = sb.value_input(cx, ids!(seam_val)).changed(actions).filter(|v| v.is_finite()) {
                cx.action(PartAction::SeamBevelPreview(Some((seam_instance, val.clamp(0.0, seam_max), seam_chamfer))));
            }
        }
        // Contextual pick selection / active command bar (`pick_bar`).
        let pkb = v.widget(cx, ids!(model_ui.context.pick_bar));
        if let Some(cmd) = state.params.command.as_ref() {
            let is_edge_bevel = cmd.param.label == "Edge bevel";
            let cur_val = state.params.shown_value(&cmd.param).num().unwrap_or(0.0);
            let active_chamfer = if is_edge_bevel {
                cur_val < -1e-6 || (cur_val.abs() <= 1e-6 && cmd.prefer_chamfer)
            } else {
                cmd.param.label == "Chamfer"
            };
            let to_signed = |val: f64| -> f64 {
                if is_edge_bevel {
                    let mag = val.abs().clamp(0.0, cmd.param.max);
                    if active_chamfer && mag > 0.0 { -mag } else { mag }
                } else {
                    val.clamp(cmd.param.min, cmd.param.max)
                }
            };
            let ended_val = pkb.value_input(cx, ids!(pk_val)).ended(actions).filter(|v| v.is_finite());
            if let Some(val) = ended_val {
                cx.action(crate::params::ParamAction::Commit {
                    object: cmd.object.clone(),
                    key: cmd.param.key.clone(),
                    value: crate::params::ParamValue::Num(to_signed(val)),
                });
            } else if let Some(val) = pkb.value_input(cx, ids!(pk_val)).changed(actions).filter(|v| v.is_finite()) {
                cx.action(crate::params::ParamAction::Preview {
                    object: cmd.object.clone(),
                    key: cmd.param.key.clone(),
                    value: crate::params::ParamValue::Num(to_signed(val)),
                });
            }
            let active_style = if is_edge_bevel {
                if active_chamfer {
                    crate::params::BevelStyle::Chamfer
                } else if cmd.bevel_style == crate::params::BevelStyle::Chamfer {
                    crate::params::BevelStyle::Round
                } else {
                    cmd.bevel_style
                }
            } else if active_chamfer {
                crate::params::BevelStyle::Chamfer
            } else {
                crate::params::BevelStyle::Round
            };
            if pkb.radio_button(cx, ids!(pk_mode_round)).clicked(actions)
                && (active_style != crate::params::BevelStyle::Round || (!is_edge_bevel && cmd.param.label != "Round"))
            {
                self.draw_keys.tools = None;
                cx.action(ShellAction::Command("round".into()));
            }
            if cmd.can_bevel_modes {
                for (id, style) in [
                    (ids!(pk_mode_chordal), crate::params::BevelStyle::Chordal),
                    (ids!(pk_mode_g2), crate::params::BevelStyle::G2),
                    (ids!(pk_mode_g3), crate::params::BevelStyle::G3),
                ] {
                    if pkb.radio_button(cx, id).clicked(actions) && active_style != style {
                        self.draw_keys.tools = None;
                        cx.action(crate::params::ParamAction::SetBevelStyle(style));
                    }
                }
                if active_style.supports_tension() {
                    let t_field = pkb.value_input(cx, ids!(pk_tension));
                    if let Some(t) = t_field.ended(actions).filter(|v| v.is_finite()) {
                        cx.action(crate::params::ParamAction::SetBevelTension { tension: t.clamp(0.05, 0.95), commit: true });
                    } else if let Some(t) = t_field.changed(actions).filter(|v| v.is_finite()) {
                        cx.action(crate::params::ParamAction::SetBevelTension { tension: t.clamp(0.05, 0.95), commit: false });
                    }
                }
            }
            if pkb.radio_button(cx, ids!(pk_mode_chamfer)).clicked(actions)
                && (active_style != crate::params::BevelStyle::Chamfer || (!is_edge_bevel && cmd.param.label != "Chamfer"))
            {
                self.draw_keys.tools = None;
                cx.action(ShellAction::Command("chamfer".into()));
            }
            if pkb.button(cx, ids!(pk_done)).clicked(actions) {
                self.draw_keys.tools = None;
                cx.action(ShellAction::Command("cancel command".into()));
            }
        } else if crate::tools::picks::active(state) && !state.picks.list.is_empty() {
            for (id, cmd) in [
                (ids!(pk_round), "round"),
                (ids!(pk_chamfer), "chamfer"),
                (ids!(pk_pull), "pull"),
                (ids!(pk_shell), "shell"),
            ] {
                if pkb.button(cx, id).clicked(actions) {
                    self.draw_keys.tools = None;
                    cx.action(ShellAction::Command(cmd.into()));
                }
            }
            if pkb.button(cx, ids!(pk_clear)).clicked(actions) {
                self.draw_keys.tools = None;
                cx.action(crate::tools::picks::PickAction::Clear);
            }
        }
        // Selected subobject of a composed/boolean object: composition mode options.
        if let Some(target) = active_compose_target(state) {
            let cb = v.widget(cx, ids!(model_ui.context.compose_bar));
            let picked = if cb.radio_button(cx, ids!(cm_combine)).clicked(actions) {
                Some("+")
            } else if cb.radio_button(cx, ids!(cm_subtract)).clicked(actions) {
                Some("-")
            } else if !target.smooth && cb.radio_button(cx, ids!(cm_intersect)).clicked(actions) {
                Some("&")
            } else if target.parent_role == "-" && target.can_swap && cb.button(cx, ids!(cm_swap)).clicked(actions) {
                Some("swap")
            } else {
                None
            };
            if let Some(role) = picked {
                self.draw_keys.tools = None;
                cx.action(PartAction::SetComposeRole {
                    instance: target.instance,
                    id: target.id,
                    role,
                });
            }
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
        // 3D editor mode button group (Design / Print [sub-modes] / Product [sub-modes]),
        // mirrored on Mechanics' own bar so switching modes works identically from every mode.
        handle_viewport_mode_group(cx, &v.view(cx, ids!(render_row.modes_row.mode_group)), actions, state);
        handle_viewport_mode_group(cx, &v.view(cx, ids!(mechanics_ui.actions.mode_group)), actions, state);
        if state.analysis_mode() {
            let af = v.view(cx, ids!(render_row.modes_row.analysis_filters));
            for (id, lens) in [
                (ids!(an_all), AnalysisLens::All),
                (ids!(an_overhangs), AnalysisLens::Overhangs),
                (ids!(an_thin), AnalysisLens::ThinWalls),
                (ids!(an_flimsy), AnalysisLens::Flimsy),
                (ids!(an_gaps), AnalysisLens::Gaps),
            ] {
                if af.radio_button(cx, id).clicked(actions) {
                    cx.action(ShellAction::SetAnalysisLens(lens));
                }
            }
            if v.radio_button(cx, ids!(render_row.modes_row.analysis_pins_tip.analysis_pins)).clicked(actions) {
                cx.action(PrintAction::Markers(state.print.hide_markers));
            }
        }
        // Product mode's toolbar toggles (Case, Product shot) and build step stepper.
        if state.product_mode() {
            let pb = v.view(cx, ids!(render_row.modes_row.product_bar));
            if pb.radio_button(cx, ids!(prod_case)).clicked(actions) {
                cx.action(ShellAction::SetPaneCase { pane: self.pane, shown: state.view.pane(self.pane).case_hidden });
            }
            if pb.radio_button(cx, ids!(prod_shot)).clicked(actions) {
                let mode = if state.view.pane(self.pane).mode == PaneMode::Traced { PaneMode::Raster } else { PaneMode::Traced };
                cx.action(ShellAction::SetPaneMode { pane: self.pane, mode });
            }
            if pb.radio_button(cx, ids!(prod_pose)).clicked(actions) && state.pose.has_joints() {
                cx.action(ShellAction::SetTool(if state.tool == Tool::Pose { Tool::Select } else { Tool::Pose }));
            }
            let steps_card = v.view(cx, ids!(product_ui.steps));
            let n = state.device.steps.len();
            let done = state.device.step.map_or(if state.device.kit { 0 } else { n }, |k| (k + 1).min(n));
            for (id, to) in [(ids!(prev), done.saturating_sub(1)), (ids!(next), (done + 1).min(n))] {
                if steps_card.button(cx, id).clicked(actions) && n > 0 && to != done {
                    cx.action(if to == 0 { ShellAction::SetDeviceKit(true) } else { ShellAction::SetDeviceStep(Some(to - 1)) });
                }
            }
        }
        // Pose (FK/IK) contextual bar actions (active in both Design and Product modes).
        if state.tool == Tool::Pose && state.pose.has_joints() && !state.print_mode() {
            let pb = v.widget(cx, ids!(pose_ui.pose_bar));
            if pb.radio_button(cx, ids!(pose_ik)).clicked(actions) {
                cx.action(PoseAction::SetMode(PoseMode::Ik));
            }
            if pb.radio_button(cx, ids!(pose_fk)).clicked(actions) {
                cx.action(PoseAction::SetMode(PoseMode::Fk));
            }
            if let Some(anchor) = dropdown_clicked(actions, POSE_JOINTS_MENU) {
                let items: Vec<MenuItem> = state.pose.joints.iter().map(|j| {
                    let is_sel = state.pose.selected_joint == Some(j.index);
                    let val = if j.kind.is_linear() {
                        format!("{:.1} mm", j.value)
                    } else if j.kind == PoseJointKind::Ball {
                        format!("{:.0}°/{:.0}°/{:.0}°", j.ball_angles[0], j.ball_angles[1], j.ball_angles[2])
                    } else {
                        format!("{:.1}°", j.value)
                    };
                    let readout = if j.locked { format!("{val} · Locked") } else { val };
                    let id = LiveId::from_str(&format!("pose_j_{}", j.index));
                    MenuItem::new(id, &j.name).radio(is_sel).key(&readout)
                }).collect();
                open_menu(cx, POSE_JOINTS_MENU, items, anchor, MenuPlace::Below);
            }
            if let Some(picked) = menu_picked(actions, POSE_JOINTS_MENU) {
                for j in &state.pose.joints {
                    if picked == LiveId::from_str(&format!("pose_j_{}", j.index)) {
                        cx.action(PoseAction::SelectJoint(Some(j.index)));
                        break;
                    }
                }
            }
            let active_ji = state.pose.selected_joint.or_else(|| state.pose.joints.first().map(|j| j.index));
            if let Some(ji) = active_ji {
                if let Some(j) = state.pose.joint(ji) {
                    if j.kind == PoseJointKind::Ball {
                        let fx = pb.value_input(cx, ids!(pose_bx));
                        let fy = pb.value_input(cx, ids!(pose_by));
                        let ft = pb.value_input(cx, ids!(pose_bt));
                        let mut angles = j.ball_angles;
                        let mut ended = false;
                        let mut changed = false;
                        if let Some(v) = fx.ended(actions).filter(|v| v.is_finite()) { angles[0] = v as f32; ended = true; }
                        else if let Some(v) = fx.changed(actions).filter(|v| v.is_finite()) { angles[0] = v as f32; changed = true; }
                        if let Some(v) = fy.ended(actions).filter(|v| v.is_finite()) { angles[1] = v as f32; ended = true; }
                        else if let Some(v) = fy.changed(actions).filter(|v| v.is_finite()) { angles[1] = v as f32; changed = true; }
                        if let Some(v) = ft.ended(actions).filter(|v| v.is_finite()) { angles[2] = v as f32; ended = true; }
                        else if let Some(v) = ft.changed(actions).filter(|v| v.is_finite()) { angles[2] = v as f32; changed = true; }
                        if ended || changed {
                            cx.action(PoseAction::SetBall { joint: ji, angles, preview: !ended });
                        }
                    } else {
                        let fv = pb.value_input(cx, ids!(pose_val));
                        if let Some(val) = fv.ended(actions).filter(|v| v.is_finite()) {
                            cx.action(PoseAction::SetJoint { joint: ji, value: val as f32, preview: false });
                        } else if let Some(val) = fv.changed(actions).filter(|v| v.is_finite()) {
                            cx.action(PoseAction::SetJoint { joint: ji, value: val as f32, preview: true });
                        }
                    }
                }
                if pb.radio_button(cx, ids!(pose_lock)).clicked(actions) {
                    cx.action(PoseAction::ToggleLock(ji));
                }
            }
            if pb.button(cx, ids!(pose_unpin)).clicked(actions) {
                cx.action(PoseAction::ClearPins);
            }
            if pb.button(cx, ids!(pose_reset)).clicked(actions) {
                cx.action(PoseAction::ResetAll);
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
        // Design's unified Parts/Part sidebar: tabs switch views, chevron minimizes/expands,
        // and each tab's search input drives its panel's filter.
        let side_bar = v.view(cx, ids!(model_ui.part_side.part_room.part_card.side_body.side_bar));
        if side_bar.radio_button(cx, ids!(side_tabs.tab_parts)).clicked(actions) {
            cx.action(StageAction::PartSideTab(PartSideTab::Parts));
        }
        if side_bar.radio_button(cx, ids!(side_tabs.tab_part)).clicked(actions)
            && (active_part(state).is_some() || !state.ui.parts_side_offered)
        {
            cx.action(StageAction::PartSideTab(PartSideTab::Part));
        }
        let picked = active_part(state).is_some();
        let active_tab = match state.ui.part_side_tab {
            PartSideTab::Parts if state.ui.parts_side_offered => PartSideTab::Parts,
            PartSideTab::Part if state.ui.part_side_offered && (picked || !state.ui.parts_side_offered) => PartSideTab::Part,
            _ if state.ui.parts_side_offered => PartSideTab::Parts,
            _ => PartSideTab::Part,
        };
        if side_bar.button(cx, ids!(side_close)).clicked(actions) {
            cx.action(match active_tab {
                PartSideTab::Parts => StageAction::PartsSidebar(false),
                PartSideTab::Part => StageAction::PartSidebar(false),
            });
        }
        if side_bar.button(cx, ids!(side_open)).clicked(actions) {
            cx.action(match active_tab {
                PartSideTab::Parts => StageAction::PartsSidebar(true),
                PartSideTab::Part => StageAction::PartSidebar(true),
            });
        }
        if let Some(text) = side_bar.text_input(cx, ids!(side_search_parts.row.input)).changed(actions) {
            if let Some(mut parts) = v.widget(cx, ids!(model_ui.part_side.part_room.part_card.side_body.parts)).borrow_mut::<crate::ui::parts::FabPartsPanel>() {
                parts.set_filter(cx, text);
            }
        }
        if let Some(text) = side_bar.text_input(cx, ids!(side_search_part.row.input)).changed(actions) {
            if let Some(mut part) = v.widget(cx, ids!(model_ui.part_side.part_room.part_card.side_body.part)).borrow_mut::<crate::ui::parts::FabPartPanel>() {
                part.set_sidebar_filter(cx, text);
            }
        }
        // the render mode's flyout: Normal, Sliced (Print only), and Force on Design's plate
        if let Some(anchor) = dropdown_clicked(actions, live_id!(fab_render_mode)) {
            let mode = state.render_mode();
            let normal = !matches!(mode, RenderMode::Slice | RenderMode::Force);
            let mut items = vec![MenuItem::new(live_id!(rm_normal), "Normal").radio(normal).key(&keymap::shortcut(Key::SliceView))];
            // (Design models and Product previews: nothing is sliced there)
            if state.print_mode() {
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
                id if id == live_id!(ctx_slice_spline) => {
                    crate::tools::sketch::trigger_slice(cx, state);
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
                id if id == live_id!(ctx_arrange) && state.print_mode() => cx.action(PartAction::Arrange),
                id if id == live_id!(ctx_add_box) => {
                    self.sketch_menu.prim_kind = Some(PrimitiveKind::Box);
                    self.sketch_menu.prim_active = true;
                    cx.action(ShellAction::SetTool(Tool::Primitive(PrimitiveKind::Box)));
                }
                id if id == live_id!(ctx_add_cyl) => {
                    self.sketch_menu.prim_kind = Some(PrimitiveKind::Cylinder);
                    self.sketch_menu.prim_active = true;
                    cx.action(ShellAction::SetTool(Tool::Primitive(PrimitiveKind::Cylinder)));
                }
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
        self.sync_escape_flags();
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
            let analysis = plate_mode == Some(PlateMode::Analysis);
            let product = plate_mode == Some(PlateMode::Product);
            self.sync_workspace_visibility(cx, state, plate_mode, slice);
            if product {
                let size = cx.peek_walk_turtle(walk).size - dvec2(0.0, crate::ui::area_notch::TOOLBAR_H);
                self.product_framer.sync(state, self.pane, size, false);
            }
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
            // Keep the bottom-left navigation gizmo clear of the slice playback card while Slice view shows.
            let nav_bottom = if slice && lead {
                let bar_h = v.view(cx, ids!(slice_ui.bottom.bar_row.bar)).area().rect(cx).size.y;
                if bar_h > 1.0 { bar_h + 20.0 } else { 244.0 }
            } else {
                NAV_BOTTOM
            };
            let nav = v.widget(cx, ids!(primary.nav));
            let moved = nav.borrow_mut::<View>().is_some_and(|mut nav| {
                let moved = (nav.layout.padding.bottom - nav_bottom).abs() > 0.25;
                if moved {
                    nav.layout.padding.bottom = nav_bottom;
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
                slice, mechanics, analysis, product, lead, print, camera_pip: state.ui.camera_pip,
            };
            if self.draw_keys.chrome != Some(chrome) {
                self.draw_keys.chrome = Some(chrome);
                v.view(cx, ids!(model_ui.bottom)).set_visible(cx, !slice && !product && !analysis);
                // Every Plate view has its toolbar; the sim's view has none (its bar holds the mode).
                v.view(cx, ids!(render_row)).set_visible(cx, !mechanics);
                v.widget(cx, ids!(render_row.modes_row.mode_rule)).set_visible(cx, (looks && !analysis) || product);
                v.widget(cx, ids!(render_row.render_tip)).set_visible(cx, looks && !product && !analysis);
                v.view(cx, ids!(render_row.create_card)).set_visible(cx, looks && !product && !analysis);
                v.view(cx, ids!(render_row.modes_row.product_bar)).set_visible(cx, product);
                // a group's rule goes with it (a held job's bar holds only the mode)
                for path in [ids!(render_row.view_options)] {
                    v.widget(cx, path).set_visible(cx, looks || product || analysis);
                }
                v.view(cx, ids!(slice_ui)).set_visible(cx, slice && lead);
                v.view(cx, ids!(slice_ui.resin_ui)).set_visible(cx, resin);
                // Monitor stopped following the resin job when the layers moved by hand
                v.button(cx, ids!(slice_ui.resin_ui.resin_row.resin_live)).set_visible(cx, resin_live);
                v.widget(cx, ids!(progress_card)).set_visible(cx, lead);
            }
            // The 3D mode button group (Design / Print [sub-modes] / Product [sub-modes]), and
            // Test prints' toolbar group and sidebar of tests.
            let tests_mode = design && p.test_mode;
            let show_tests_ui = design && (p.test_mode || !state.test_prints.is_empty());
            let tests_shown = show_tests_ui && state.ui.tests_sidebar && lead;
            let has_part = show_tests_ui && state.steps.shown.is_none() && crate::ui::test_prints::target_part(state, None).is_some();
            let modeling = state.modeling();
            let tests_key = (plate_mode, tests_mode, show_tests_ui, tests_shown, has_part, p.revision, modeling, state.device.kit, state.device.step, state.ui.analysis_lens, p.hide_markers);
            if self.draw_keys.tests != Some(tests_key) {
                self.draw_keys.tests = Some(tests_key);
                let mg = v.view(cx, ids!(render_row.modes_row.mode_group));
                sync_viewport_mode_group(cx, &mg, state);
                let af = v.view(cx, ids!(render_row.modes_row.analysis_filters));
                af.set_visible(cx, analysis);
                for (id, on) in [
                    (ids!(an_all), analysis && state.ui.analysis_lens == AnalysisLens::All),
                    (ids!(an_overhangs), analysis && state.ui.analysis_lens == AnalysisLens::Overhangs),
                    (ids!(an_thin), analysis && state.ui.analysis_lens == AnalysisLens::ThinWalls),
                    (ids!(an_flimsy), analysis && state.ui.analysis_lens == AnalysisLens::Flimsy),
                    (ids!(an_gaps), analysis && state.ui.analysis_lens == AnalysisLens::Gaps),
                ] {
                    let b = af.radio_button(cx, id);
                    if b.active(cx) != on {
                        b.set_active(cx, on, Animate::No);
                    }
                }
                v.widget(cx, ids!(render_row.modes_row.analysis_pins_tip)).set_visible(cx, analysis);
                let pins_btn = v.radio_button(cx, ids!(render_row.modes_row.analysis_pins_tip.analysis_pins));
                let pins_on = analysis && !p.hide_markers;
                if pins_btn.active(cx) != pins_on {
                    pins_btn.set_active(cx, pins_on, Animate::No);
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
            if product {
                let device = &state.device;
                let (kit, step, n) = (device.kit, device.step, device.steps.len());
                let case = !state.view.pane(self.pane).case_hidden;
                let (pane_mode, trace) = (state.view.pane(self.pane).mode, state.view.pane(self.pane).trace);
                let picking_focus = state.view.product_shot.dof.picking_focus;
                let has_joints = state.pose.has_joints();
                let posing = state.tool == Tool::Pose && has_joints;
                let shown = (kit, case, step, device.steps.as_ptr() as usize, n, pane_mode, trace, picking_focus, has_joints, posing);
                if self.product_controls_shown != Some(shown) {
                    self.product_controls_shown = Some(shown);
                    let traced = pane_mode == PaneMode::Traced;
                    let pb = v.view(cx, ids!(render_row.modes_row.product_bar));
                    pb.radio_button(cx, ids!(prod_case)).set_active(cx, case, Animate::No);
                    pb.radio_button(cx, ids!(prod_shot)).set_active(cx, traced, Animate::No);
                    pb.widget(cx, ids!(prod_pose_tip)).set_visible(cx, has_joints);
                    pb.widget(cx, ids!(prod_pose)).set_visible(cx, has_joints);
                    pb.radio_button(cx, ids!(prod_pose)).set_active(cx, posing, Animate::No);
                    let pui = v.view(cx, ids!(product_ui));
                    pui.widget(cx, ids!(shot_row)).set_visible(cx, traced || picking_focus);
                    if picking_focus {
                        pui.label(cx, ids!(shot_row.shot_progress)).set_text(cx, "Click product to focus · Esc to cancel");
                    } else if traced {
                        let mut text = if trace.samples >= trace.target {
                            format!("Product shot · {} samples", trace.samples)
                        } else {
                            format!("Tracing · {} of {} samples", trace.samples, trace.target)
                        };
                        for (on, note) in [(trace.stale, "stale"), (trace.fields_not_traced, "fields not traced"), (trace.bodies_not_traced, "bodies not traced"), (trace.unavailable, "unavailable")] {
                            if on {
                                text.push_str(" · ");
                                text.push_str(note);
                            }
                        }
                        pui.label(cx, ids!(shot_row.shot_progress)).set_text(cx, &text);
                    }
                    pui.widget(cx, ids!(steps)).set_visible(cx, n > 0);
                    let text = match step {
                        Some(k) => {
                            let k = k.min(n.saturating_sub(1));
                            format!("Step {} of {n} · {}", k + 1, device.steps.get(k).map_or("", String::as_str))
                        }
                        None => format!("{n} steps"),
                    };
                    pui.label(cx, ids!(steps.step_label)).set_text(cx, &text);
                }
            }
            // Design's unified right sidebar card: top tabs switch between Parts and Part views.
            // When no part is selected, automatically switch back to the Parts tab.
            let parts_offered = lead && state.ui.parts_side_offered;
            let part_offered = lead && state.ui.part_side_offered;
            let offered = parts_offered || part_offered;
            let picked = active_part(state).is_some();
            if lead && parts_offered && !picked && state.ui.part_side_tab == PartSideTab::Part {
                state.ui.part_side_tab = PartSideTab::Parts;
            }
            let active_tab = match state.ui.part_side_tab {
                PartSideTab::Parts if parts_offered => PartSideTab::Parts,
                PartSideTab::Part if part_offered && (picked || !parts_offered) => PartSideTab::Part,
                _ if parts_offered => PartSideTab::Parts,
                _ => PartSideTab::Part,
            };
            let side_open = match active_tab {
                PartSideTab::Parts => state.ui.parts_sidebar,
                PartSideTab::Part => state.ui.part_sidebar,
            };
            let part_key = (parts_offered, part_offered, picked, active_tab, side_open, slice);
            if self.draw_keys.part_side != Some(part_key) {
                self.draw_keys.part_side = Some(part_key);
                let (parts_on, part_on, has_picked, tab, open, _) = part_key;
                let any_on = parts_on || part_on;
                let show_parts = tab == PartSideTab::Parts;
                let show_part = tab == PartSideTab::Part;
                v.view(cx, ids!(model_ui.part_side)).set_visible(cx, any_on);
                let side_bar = v.view(cx, ids!(model_ui.part_side.part_room.part_card.side_body.side_bar));
                let tab_parts = side_bar.radio_button(cx, ids!(side_tabs.tab_parts));
                let tab_part = side_bar.radio_button(cx, ids!(side_tabs.tab_part));
                tab_parts.set_visible(cx, parts_on);
                tab_part.set_visible(cx, part_on);
                tab_part.set_disabled(cx, parts_on && !has_picked);
                tab_parts.set_active(cx, open && show_parts, Animate::No);
                tab_part.set_active(cx, open && show_part, Animate::No);
                side_bar.widget(cx, ids!(side_search_parts)).set_visible(cx, open && show_parts);
                side_bar.widget(cx, ids!(side_search_part)).set_visible(cx, open && show_part);
                side_bar.widget(cx, ids!(side_spacer)).set_visible(cx, !open);
                side_bar.widget(cx, ids!(side_close)).set_visible(cx, open);
                side_bar.widget(cx, ids!(side_open)).set_visible(cx, !open);
                v.widget(cx, ids!(model_ui.part_side.part_room.part_card.side_body.parts)).set_visible(cx, show_parts);
                v.widget(cx, ids!(model_ui.part_side.part_room.part_card.side_body.part)).set_visible(cx, show_part);
                v.view(cx, ids!(model_ui.part_side)).redraw(cx);
            }
            if lead {
                state.ui.parts_side_shown = offered && active_tab == PartSideTab::Parts;
                state.ui.part_side_shown = offered && active_tab == PartSideTab::Part;
            }
            let peek = cx.peek_walk_turtle(walk).size;
            if offered && active_tab == PartSideTab::Parts {
                let avail_h = (peek.y - (crate::ui::area_notch::TOOLBAR_H + 20.0)).max(160.0);
                let mut clear_search = false;
                if let Some(mut panel) = v.widget(cx, ids!(model_ui.part_side.part_room.part_card.side_body.parts)).borrow_mut::<crate::ui::parts::FabPartsPanel>() {
                    panel.set_sidebar_max_h(avail_h);
                    clear_search = panel.take_filter_cleared();
                }
                if clear_search {
                    v.text_input(cx, ids!(model_ui.part_side.part_room.part_card.side_body.side_bar.side_search_parts.row.input)).set_text(cx, "");
                }
            }
            // Width and right-edge placement for the unified sidebar card (using explicit
            // `padding.left` instead of deferred `Align{x: 1.0}` so custom-drawn children like
            // `FabFeatureTree` receive exact screen-space X coordinates during `draw_walk`).
            let part_w = part_sidebar_width(state.ui.part_side_w, peek.x).round();
            let side_geom = (peek.x.round(), part_w);
            if offered && self.part_w_shown != Some(side_geom) {
                self.part_w_shown = Some(side_geom);
                let side_left = (peek.x - PART_SIDE_RIGHT - part_w).max(0.0).round();
                let side = v.view(cx, ids!(model_ui.part_side));
                if let Some(mut inner) = side.borrow_mut() {
                    inner.layout.padding.left = side_left;
                }
                let card = v.view(cx, ids!(model_ui.part_side.part_room.part_card));
                if let Some(mut inner) = card.borrow_mut() {
                    inner.walk.width = Size::Fixed(part_w);
                }
                card.redraw(cx);
                side.redraw(cx);
            }
            // Keep contextual toolbars strictly inside the open canvas space between the left tool
            // rail and any visible right-hand sidebar (`part_side` or `tests_side`) so wide bars
            // wrap onto extra rows instead of overlapping the sidebar.
            let rail_shown = v.view(cx, ids!(model_ui.left)).visible();
            let ctx_left = if !rail_shown {
                10.0
            } else if self.sketch_menu.open {
                102.0
            } else {
                58.0
            };
            // Floating Printability sidebar in Analysis mode.
            const ANALYSIS_SIDE_W: f64 = 340.0;
            let analysis_shown = analysis && lead;
            let (err_n, warn_n, info_n, can_repair) = if analysis_shown {
                crate::ui::analysis_side::analysis_summary(state)
            } else {
                (0, 0, 0, false)
            };
            let a_key = (
                analysis_shown,
                state.ui.analysis_sidebar,
                err_n,
                warn_n,
                info_n,
                can_repair,
                state.ui.analysis_lens,
                p.picked_issue,
            );
            if self.draw_keys.analysis_side != Some(a_key) {
                self.draw_keys.analysis_side = Some(a_key);
                let aside = v.view(cx, ids!(model_ui.analysis_side));
                aside.set_visible(cx, analysis_shown);
                if analysis_shown {
                    if let Some(mut panel) = aside
                        .widget(cx, ids!(analysis_card.analysis_panel))
                        .borrow_mut::<crate::ui::analysis_side::FabAnalysisSide>()
                    {
                        panel.sync(cx, state);
                    }
                }
                aside.redraw(cx);
            }
            if analysis_shown {
                let target_left = (peek.x - 10.0 - ANALYSIS_SIDE_W).max(0.0).round();
                let avail_h = (peek.y - (crate::ui::area_notch::TOOLBAR_H + 20.0)).max(160.0);
                // Reserve vertical room for card padding (6) + FabEditorBar (34) + controls row (28) + spacing (6).
                let scroll_max_h = (avail_h - 76.0).max(80.0).floor();
                let geom = (target_left, scroll_max_h);
                if self.draw_keys.analysis_side_geom != Some(geom) {
                    self.draw_keys.analysis_side_geom = Some(geom);
                    let aside = v.view(cx, ids!(model_ui.analysis_side));
                    if let Some(mut inner) = aside.borrow_mut() {
                        inner.layout.padding.left = target_left;
                    }
                    if let Some(mut panel) = aside
                        .widget(cx, ids!(analysis_card.analysis_panel))
                        .borrow_mut::<crate::ui::analysis_side::FabAnalysisSide>()
                    {
                        panel.set_scroll_max_h(cx, scroll_max_h);
                    }
                    aside.redraw(cx);
                }
            }
            let right_bar = (if offered { PART_SIDE_RIGHT + part_w + 10.0 } else { 0.0 })
                .max(if tests_shown { 380.0 + 20.0 } else { 0.0 })
                .max(if analysis_shown { ANALYSIS_SIDE_W + 20.0 } else { 0.0 });
            let ctx_right = if right_bar > 0.0 {
                if peek.x > 0.0 {
                    right_bar.min((peek.x - ctx_left - 140.0).max(10.0))
                } else {
                    right_bar
                }
            } else if rail_shown {
                58.0
            } else {
                10.0
            };
            let ctx_geom = (ctx_left, ctx_right);
            if self.context_geom != Some(ctx_geom) {
                self.context_geom = Some(ctx_geom);
                let ctx_view = v.view(cx, ids!(model_ui.context));
                if let Some(mut inner) = ctx_view.borrow_mut() {
                    inner.layout.padding.left = ctx_left;
                    inner.layout.padding.right = ctx_right;
                }
                ctx_view.redraw(cx);
            }
            let pose_active = state.tool == Tool::Pose && state.pose.has_joints() && !state.print_mode();
            let pose_pad = if product { (10.0, 10.0) } else { ctx_geom };
            if self.pose_ctx_geom != Some(pose_pad) {
                self.pose_ctx_geom = Some(pose_pad);
                let pui = v.view(cx, ids!(pose_ui));
                if let Some(mut inner) = pui.borrow_mut() {
                    inner.layout.padding.left = pose_pad.0;
                    inner.layout.padding.right = pose_pad.1;
                }
                pui.redraw(cx);
            }
            let pose_key = (pose_active, state.pose.revision);
            if self.pose_bar_shown != Some(pose_key) {
                self.pose_bar_shown = Some(pose_key);
                v.view(cx, ids!(pose_ui)).set_visible(cx, pose_active);
                if pose_active {
                    let pb = v.widget(cx, ids!(pose_ui.pose_bar));
                    pb.radio_button(cx, ids!(pose_ik)).set_active(cx, state.pose.mode == PoseMode::Ik, Animate::No);
                    pb.radio_button(cx, ids!(pose_fk)).set_active(cx, state.pose.mode == PoseMode::Fk, Animate::No);
                    let sel = state.pose.selected_joint.and_then(|i| state.pose.joint(i)).or_else(|| state.pose.joints.first());
                    let joint_lbl = sel.map_or_else(|| "Joint".to_string(), |j| {
                        let kind = match j.kind {
                            PoseJointKind::Hinge => "Hinge",
                            PoseJointKind::Bearing => "Bearing",
                            PoseJointKind::Slider => "Slider",
                            PoseJointKind::Ball => "Ball",
                            PoseJointKind::Flex => "Flex",
                        };
                        format!("{} ({kind})", j.name)
                    });
                    pb.widget(cx, ids!(pose_joint_btn.label)).set_text(cx, &joint_lbl);
                    if let Some(j) = sel {
                        let is_ball = j.kind == PoseJointKind::Ball;
                        pb.widget(cx, ids!(pose_scalar_wrap)).set_visible(cx, !is_ball);
                        pb.widget(cx, ids!(pose_ball_wrap)).set_visible(cx, is_ball);
                        if is_ball {
                            let cone = j.cone_deg.max(1.0) as f64;
                            for (id, idx, lo, hi) in [
                                (ids!(pose_bx), 0usize, -cone, cone),
                                (ids!(pose_by), 1, -cone, cone),
                                (ids!(pose_bt), 2, j.lower as f64, j.upper as f64),
                            ] {
                                let field = pb.value_input(cx, id);
                                if let Some(mut f) = field.borrow_mut() {
                                    f.min = lo;
                                    f.max = hi;
                                }
                                if !field.borrow().is_some_and(|f| f.is_interacting()) {
                                    field.set_value(cx, j.ball_angles[idx] as f64);
                                }
                            }
                        } else {
                            let field = pb.value_input(cx, ids!(pose_val));
                            if let Some(mut f) = field.borrow_mut() {
                                if j.kind.is_linear() {
                                    f.min = j.lower as f64;
                                    f.max = j.upper as f64;
                                    f.step = 0.5;
                                    f.suffix = " mm".to_string();
                                } else {
                                    f.min = if j.turns_freely { -360.0 } else { j.lower as f64 };
                                    f.max = if j.turns_freely { 360.0 } else { j.upper as f64 };
                                    f.step = 1.0;
                                    f.suffix = "°".to_string();
                                }
                            }
                            set_value_input_label(cx, &field, if j.kind.is_linear() { "Travel" } else { "Angle" });
                            if !field.borrow().is_some_and(|f| f.is_interacting()) {
                                field.set_value(cx, j.value as f64);
                            }
                        }
                        pb.widget(cx, ids!(pose_lock_tip)).set_visible(cx, true);
                        pb.radio_button(cx, ids!(pose_lock)).set_active(cx, j.locked, Animate::No);
                    } else {
                        pb.widget(cx, ids!(pose_scalar_wrap)).set_visible(cx, false);
                        pb.widget(cx, ids!(pose_ball_wrap)).set_visible(cx, false);
                        pb.widget(cx, ids!(pose_lock_tip)).set_visible(cx, false);
                    }
                    let has_pins = !state.pose.pins.is_empty();
                    pb.widget(cx, ids!(pose_unpin_wrap)).set_visible(cx, has_pins);
                    if has_pins {
                        let lbl = if state.pose.pins.len() == 1 { "Unpin (1)".to_string() } else { format!("Unpin ({})", state.pose.pins.len()) };
                        pb.button(cx, ids!(pose_unpin)).set_text(cx, &lbl);
                    }
                    pb.button(cx, ids!(pose_reset)).set_enabled(cx, state.pose.posed || has_pins);
                    pb.redraw(cx);
                }
            }
            // View options' flyout, while open: each tile as the view has it (Mechanics' bar has
            // its button too)
            let open = self.options_open && lead;
            let flyout = v.view(cx, ids!(view_flyout));
            if flyout.visible() != open {
                flyout.set_visible(cx, open);
            }
            if let Some(mut vo) = v.widget(cx, ids!(render_row.view_options)).borrow_mut::<crate::ui::dropdown::FabDropdownButton>() {
                vo.set_open(cx, open);
            }
            if open {
                Self::sync_options(cx, &self.view, self.pane, state, &mut self.matcap_preview, &mut self.options_section, &mut self.options_accordion_init, &mut self.options_product_mode);
            }
            // Searchable system font flyout anchored below text_bar's font dropdown.
            let has_text_ctx = design && !crate::tools::array::active() && crate::tools::sketch::contextual_text(state).is_some();
            if !has_text_ctx && self.font_flyout_open {
                self.font_flyout_open = false;
            }
            let font_open = self.font_flyout_open && has_text_ctx;
            let font_flyout = v.view(cx, ids!(font_flyout));
            if font_flyout.visible() != font_open {
                font_flyout.set_visible(cx, font_open);
            }
            if let Some(mut fb) = v.widget(cx, ids!(model_ui.context.text_bar.tx_font_btn)).borrow_mut::<crate::ui::dropdown::FabDropdownButton>() {
                fb.set_open(cx, font_open);
            }
            if font_open {
                let btn_rect = v.widget(cx, ids!(model_ui.context.text_bar.tx_font_btn)).area().rect(cx);
                let stage_rect = v.area().rect(cx);
                let anchor = if btn_rect.size.x > 1.0 && btn_rect.size.y > 1.0 { btn_rect } else { self.font_flyout_anchor };
                let card_w = 244.0_f64;
                let card_h = 312.0_f64;
                let max_left = (stage_rect.size.x - card_w - 8.0).max(8.0);
                let max_top = (stage_rect.size.y - card_h - 8.0).max(8.0);
                let left = (anchor.pos.x - stage_rect.pos.x).clamp(8.0, max_left);
                let top = (anchor.pos.y + anchor.size.y + 4.0 - stage_rect.pos.y).clamp(8.0, max_top);
                if let Some(mut card) = v.view(cx, ids!(font_flyout.font_card)).borrow_mut() {
                    card.walk.margin.left = left;
                    card.walk.margin.top = top;
                }
                v.widget(cx, ids!(font_flyout.font_card.font_empty)).set_visible(cx, self.font_filtered.is_empty());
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

            // Drop and Frame selected act on the selected part: off without one (Drop also while
            // the slice holds the plate)
            let picked = active_part(state).is_some();
            let in_print = state.print_mode();
            let part_actions = (picked, picked && !state.slice_blocks_edits(), in_print);
            if self.draw_keys.part_actions != Some(part_actions) {
                self.draw_keys.part_actions = Some(part_actions);
                v.widget(cx, ids!(render_row.modes_row.create_card.drop_part_tip)).set_visible(cx, in_print);
                v.button(cx, ids!(render_row.drop_part)).set_enabled(cx, part_actions.1 && in_print);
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
            let gizmo = (design && state.tool == Tool::Select).then_some(state.ui.gizmo);
            let sculpt_on = gizmo == Some(GizmoMode::Sculpt);
            let compose_target = design.then(|| active_compose_target(state)).flatten();
            let compose_label_text = compose_target.as_ref().map(|t| {
                if t.is_base && t.parent_role == "-" {
                    format!("{} (base)", t.id)
                } else {
                    t.id.clone()
                }
            });
            let mut tools = ToolBarsKey {
                design,
                measure: if design {
                    match state.tool {
                        Tool::Measure(kind) => Some(MeasureBarMode::Measure(kind)),
                        Tool::MeasureFit => Some(MeasureBarMode::Fit),
                        _ => None,
                    }
                } else {
                    None
                },
                paint: (gizmo == Some(GizmoMode::Paint)).then(|| PaintBarKey {
                    mode: state.ui.paint_mode,
                    erasing: crate::tools::paint::erasing(state),
                    target: state.ui.paint_target,
                    scaled: state.ui.paint_pattern.kind.scaled(),
                }),
                arrange: (self.arranging && design && !modeling).then(|| state.plate.arrange_gap.unwrap_or(8.0).to_bits()),
                fit: state.tool == Tool::MeasureFit,
                pick_bar: (design && looks).then(|| crate::tools::picks::active(state).then_some(state.picks.filter)),
                pick_context: None,
                snap_btn: (design && looks).then(|| {
                    let d = crate::tools::sketch::draft();
                    (crate::tools::sketch::editing_spline(state, &d) || matches!(state.tool, Tool::Primitive(_)))
                        .then(|| crate::tools::sketch::snap_effective_for_tool(state, &d))
                }).flatten(),
                auto_arrange_btn: (design && !modeling && looks)
                    .then_some((state.plate.auto_arranged, !state.plate.parts.is_empty())),
                lay_flat: (gizmo == Some(GizmoMode::Shape)).then_some((state.ui.lay_flat, state.print_mode())),
                sculpt: sculpt_on.then(|| crate::tools::sculpt::operation(state)),
                sculpt_style: sculpt_on.then(|| (crate::tools::sculpt::shown_pitch(state), state.ui.sculpt_finish)),
                force: (gizmo == Some(GizmoMode::Force) && mode == RenderMode::Force).then_some(state.ui.force_kind),
                sketch: (design && state.tool == Tool::Sketch && !crate::tools::sketch::text_editing()).then(|| {
                    let d = crate::tools::sketch::draft();
                    let kind = SketchToolKind::from_draft(&d, self.sketch_menu.kind);
                    SketchBarKey {
                        kind,
                        sides: d.sides,
                        spiral_turns: d.spiral_turns.to_bits(),
                        spiral_height: d.spiral_height.to_bits(),
                        spiral_cw: d.spiral_cw,
                        circle_mode: crate::tools::sketch::effective_circle_mode(&d),
                        arc_mode: d.arc_mode,
                        rect_mode: crate::tools::sketch::effective_rect_mode(&d),
                        poly_mode: crate::tools::sketch::effective_poly_mode(&d),
                        z: d.z.to_bits(),
                        modeling,
                        is_floor: crate::tools::sketch::is_floor_view(state, self.pane),
                    }
                }),
                text: (design && !crate::tools::array::active()).then(|| {
                    crate::tools::sketch::contextual_text(state).map(|(t, _)| {
                        use std::hash::{DefaultHasher, Hash, Hasher};
                        let fam = t.display_family();
                        let cut = t.display_cut();
                        let mut fh = DefaultHasher::new();
                        fam.hash(&mut fh);
                        let mut ch = DefaultHasher::new();
                        cut.hash(&mut ch);
                        let cut_count = makepad_csg_graph::font::family_cuts(&fam).len();
                        TextBarKey {
                            family_hash: fh.finish(),
                            cut_hash: ch.finish(),
                            size: t.size.to_bits(),
                            spacing: t.spacing.to_bits(),
                            line_height: t.line_height.to_bits(),
                            align: t.align,
                            kerning: t.kerning,
                            uppercase: t.uppercase,
                            cut_count,
                        }
                    })
                }).flatten(),
                prim: (design && matches!(state.tool, Tool::Primitive(_))).then(|| {
                    let Tool::Primitive(kind) = state.tool else { unreachable!() };
                    let pd = crate::tools::primitive::draft();
                    PrimBarKey {
                        kind,
                        box_mode: crate::tools::primitive::effective_box_mode(&pd),
                        radial_mode: crate::tools::primitive::effective_radial_mode(&pd),
                        can_undo: !pd.base_points.is_empty() || pd.secondary.is_some(),
                    }
                }),
                splines: if design && !crate::tools::array::active() && !crate::tools::sketch::text_editing() && crate::tools::sketch::editing(state) {
                    let d = crate::tools::sketch::draft();
                    let sel = crate::tools::sketch::selected(state);
                    if !sel.is_empty() {
                        let can_close = sel.iter().any(|s| !s.closed && s.points.len() >= 3);
                        let can_open = sel.iter().any(|s| s.closed && s.text.is_none() && s.points.len() >= 2);
                        let any_proj = sel.iter().any(|s| s.project.is_some());
                        let all_text = sel.iter().all(|s| s.text.is_some());
                        let kind = if all_text {
                            6
                        } else if sel.iter().all(|s| s.shape.is_some()) {
                            1
                        } else if sel.iter().all(|s| !s.smooth) {
                            5
                        } else {
                            0
                        };
                        let can_offset = sel.iter().any(|s| s.text.is_none() && s.points.len() >= 2);
                        let open_non_text = sel.iter().filter(|s| !s.closed && s.text.is_none() && s.points.len() >= 2).count();
                        let can_bridge = (sel.len() == 2 && open_non_text == 2) || (sel.len() == 1 && open_non_text == 1);
                        let offset_dist = d.offset_op.as_ref().map(|o| o.distance.to_bits());
                        let bridge_state = d.bridge_op.as_ref().map(|b| (b.smoothness.to_bits(), b.join, b.keys[0] != b.keys[1]));
                        let spiral_edit = if let [s] = sel.as_slice() {
                            s.shape.filter(|sh| sh.kind == ShapeKind::Spiral).map(|sh| (sh.corner.to_bits(), sh.size[1].to_bits(), sh.height.to_bits()))
                        } else {
                            None
                        };
                        Some(SplineBarKey {
                            count: sel.len(),
                            kind,
                            can_close,
                            can_open,
                            can_insert_vertex: kind != 6 && !any_proj,
                            insert_vertex: d.insert_vertex_mode,
                            can_offset,
                            can_bridge,
                            offset_dist,
                            bridge_state,
                            spiral_edit,
                            any_proj,
                            project_pick: d.project_pick,
                            project_conformal: d.project_conformal,
                            slice_pick: d.slice_pick,
                            slice_ready: crate::tools::sketch::slice_ready(state),
                            sweep_pick: d.sweep_pick.is_some(),
                        })
                    } else {
                        match crate::tools::sketch::composed_selection(state, &d) {
                            crate::tools::sketch::ComposedSelection::Regions { count, .. } => Some(SplineBarKey { count, kind: 2, can_close: false, can_open: false, can_insert_vertex: false, insert_vertex: false, can_offset: false, can_bridge: false, offset_dist: None, bridge_state: None, spiral_edit: None, any_proj: false, project_pick: false, project_conformal: true, slice_pick: false, slice_ready: false, sweep_pick: false }),
                            crate::tools::sketch::ComposedSelection::SegmentsClosed { count, .. } => Some(SplineBarKey { count, kind: 3, can_close: false, can_open: false, can_insert_vertex: false, insert_vertex: false, can_offset: false, can_bridge: false, offset_dist: None, bridge_state: None, spiral_edit: None, any_proj: false, project_pick: false, project_conformal: true, slice_pick: false, slice_ready: false, sweep_pick: false }),
                            crate::tools::sketch::ComposedSelection::SegmentsOpen { count, .. } => Some(SplineBarKey { count, kind: 4, can_close: false, can_open: false, can_insert_vertex: false, insert_vertex: false, can_offset: false, can_bridge: false, offset_dist: None, bridge_state: None, spiral_edit: None, any_proj: false, project_pick: false, project_conformal: true, slice_pick: false, slice_ready: false, sweep_pick: false }),
                            crate::tools::sketch::ComposedSelection::None => None,
                        }
                    }
                } else {
                    None
                },
                lathe: selected_lathe(state).filter(|_| design && !crate::tools::array::active()).and_then(|(inst, name, m)| match m {
                    SketchMake::Lathe { wall, .. } => {
                        let live = crate::tools::sketch::draft()
                            .lift
                            .filter(|l| l.instance == inst && l.solid == name)
                            .and_then(|l| l.lathe_wall)
                            .unwrap_or(wall);
                        Some(live.to_bits())
                    }
                    _ => None,
                }),
                array: (design && crate::tools::array::active()).then(|| {
                    crate::tools::array::sync_selection_in_draw(state);
                    let ad = crate::tools::array::draft();
                    ArrayBarKey {
                        has_target: ad.target.is_some(),
                        target_count: crate::tools::array::target_count(&ad),
                        is_2d: crate::tools::array::is_2d(&ad),
                        kind: ad.kind,
                        count: ad.count,
                        line_step: ad.line_step.map(f64::to_bits),
                        cols: ad.cols,
                        rows: ad.rows,
                        layers: ad.layers,
                        step_x: ad.step_x.to_bits(),
                        step_y: ad.step_y.to_bits(),
                        step_z: ad.step_z.to_bits(),
                        circ_count: ad.circ_count,
                        circ_radius: ad.circ_radius.to_bits(),
                        circ_angle: ad.circ_angle.to_bits(),
                        circ_axis: ad.circ_axis,
                        circ_rotate: ad.circ_rotate,
                        full_copy: ad.full_copy,
                    }
                }),
                bevel: selected_extrusion(state).filter(|_| design && !crate::tools::array::active() && !crate::tools::sketch::text_editing() && state.params.command.is_none() && !(crate::tools::picks::active(state) && !state.picks.list.is_empty())).and_then(|(inst, name, m)| {
                    let draft = crate::tools::sketch::draft();
                    let end_selected = draft.selected_end.as_ref().is_some_and(|(i, n)| *i == inst && *n == name);
                    let lift = draft.lift.filter(|l| l.instance == inst && l.solid == name);
                    match m {
                        SketchMake::Extrude { of, height, taper, twist, top, bottom, top_chamfer, bottom_chamfer } => {
                            let is_text = state.plate.sketches.iter().any(|s| s.instance == inst && s.name == of && s.text.is_some());
                            let h = lift.as_ref().filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height, |l| l.height);
                            let tp = lift.as_ref().and_then(|l| l.taper).map_or(taper[0], |td| td.xy[0]);
                            let tw = lift.as_ref().and_then(|l| l.twist).map(|(_, deg)| deg.round()).unwrap_or(twist);
                            let (t, tch, b, bch) = match lift.as_ref().and_then(|l| l.bevel) {
                                Some((true, v, c)) => (v, c, bottom, bottom_chamfer),
                                Some((false, v, c)) => (top, top_chamfer, v, c),
                                None => (top, top_chamfer, bottom, bottom_chamfer),
                            };
                            Some(BevelBarKey {
                                is_extrude: true,
                                is_text,
                                end_selected: end_selected && !is_text,
                                can_to_spline: !is_text,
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
                            let tp = lift.as_ref().and_then(|l| l.taper).map_or(taper[0], |td| td.xy[0]);
                            let tw = lift.as_ref().and_then(|l| l.twist).map(|(_, deg)| deg.round()).unwrap_or(twist);
                            let (t, tch, b, bch) = match lift.as_ref().and_then(|l| l.bevel) {
                                Some((true, v, c)) => (v, c, bottom, bottom_chamfer),
                                Some((false, v, c)) => (top, top_chamfer, v, c),
                                None => (top, top_chamfer, bottom, bottom_chamfer),
                            };
                            Some(BevelBarKey {
                                is_extrude: true,
                                is_text: false,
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
                                is_text: false,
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
                merge: if design && !crate::tools::array::active() && compose_target.is_none() {
                    if let Some(pick) = crate::tools::merge::active_overlap_pick() {
                        Some(MergeBarKey {
                            picking: Some((pick.op, pick.pick_from_selected && pick.sources.len() > 2)),
                            count: pick.candidates.len(),
                            multi_selected: pick.pick_from_selected,
                        })
                    } else {
                        crate::tools::merge::overlap_context(state).map(|ctx| MergeBarKey {
                            picking: None,
                            count: ctx.targets.len(),
                            multi_selected: ctx.multi_selected,
                        })
                    }
                } else {
                    None
                },
                seam: crate::tools::merge::active_seam(state)
                    .filter(|_| design && !crate::tools::array::active() && compose_target.is_none() && state.params.command.is_none() && !(crate::tools::picks::active(state) && !state.picks.list.is_empty()))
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
                compose: compose_target.as_ref().filter(|_| !crate::tools::array::active()).map(|t| {
                    use std::hash::{DefaultHasher, Hash, Hasher};
                    let mut h = DefaultHasher::new();
                    compose_label_text.as_deref().unwrap_or("").hash(&mut h);
                    let active_role = match t.active_role() {
                        "+" => 1,
                        "-" => 2,
                        "&" => 3,
                        _ => 0,
                    };
                    ComposeBarKey {
                        label_hash: h.finish(),
                        smooth: t.smooth,
                        active_role,
                        can_swap: t.parent_role == "-" && t.can_swap,
                    }
                }),
                make_real: if design
                    && state.tool == Tool::Select
                    && !matches!(state.ui.gizmo, GizmoMode::Paint | GizmoMode::Sculpt | GizmoMode::Force)
                    && !crate::tools::array::active()
                    && !self.arranging
                    && !state.slice_blocks_edits()
                {
                    crate::ui::parts::selected_linked_objects(state).len()
                } else {
                    0
                },
            };
            let pick_label_text: String;
            if design && !crate::tools::array::active() {
                use std::hash::{DefaultHasher, Hash, Hasher};
                if let Some(cmd) = state.params.command.as_ref() {
                    let shown = state.params.shown_value(&cmd.param).num().unwrap_or(0.0);
                    let is_edge_bevel = cmd.param.label == "Edge bevel";
                    let is_chamfer = if is_edge_bevel {
                        shown < -1e-6 || (shown.abs() <= 1e-6 && cmd.prefer_chamfer)
                    } else {
                        cmd.param.label == "Chamfer"
                    };
                    let is_round = if is_edge_bevel { !is_chamfer } else { cmd.param.label == "Round" };
                    let bevel_style = if is_edge_bevel {
                        if is_chamfer {
                            crate::params::BevelStyle::Chamfer
                        } else if cmd.bevel_style == crate::params::BevelStyle::Chamfer {
                            crate::params::BevelStyle::Round
                        } else {
                            cmd.bevel_style
                        }
                    } else if is_chamfer {
                        crate::params::BevelStyle::Chamfer
                    } else {
                        crate::params::BevelStyle::Round
                    };
                    let can_switch_bevel = is_edge_bevel
                        || ((is_round || is_chamfer)
                            && state.picks.list.iter().any(|p| matches!(p.kind.as_str(), "edge" | "chain" | "vertex")));
                    let display_label = if is_edge_bevel {
                        bevel_style.label()
                    } else {
                        cmd.param.label.as_str()
                    };
                    let (disp_val, disp_min, disp_max) = if is_edge_bevel {
                        (shown.abs(), 0.0, cmd.param.max)
                    } else {
                        (shown, cmd.param.min, cmd.param.max)
                    };
                    let mut lh = DefaultHasher::new();
                    display_label.hash(&mut lh);
                    pick_label_text = String::new();
                    tools.pick_context = Some(PickContextKey {
                        cmd: Some(PickCmdKey {
                            label_hash: lh.finish(),
                            val_bits: disp_val.to_bits(),
                            min_bits: disp_min.to_bits(),
                            max_bits: disp_max.to_bits(),
                            step_bits: cmd.param.step.to_bits(),
                            bevel_style,
                            is_round_fallback: is_round,
                            is_chamfer_fallback: is_chamfer,
                            can_switch_bevel,
                            can_bevel_modes: cmd.can_bevel_modes,
                            tension_bits: cmd.bevel_tension.to_bits(),
                        }),
                        label_hash: 0,
                        can_round: false,
                        can_chamfer: false,
                        can_pull: false,
                        can_shell: false,
                        blocked: state.pick_tool_block_reason().is_some(),
                    });
                } else if crate::tools::picks::active(state) && !state.picks.list.is_empty() {
                    let picks = &state.picks.list;
                    let edges = picks.iter().filter(|p| matches!(p.kind.as_str(), "edge" | "chain")).count();
                    let vertices = picks.iter().filter(|p| p.kind == "vertex").count();
                    let faces = picks.iter().filter(|p| p.kind == "face").count();
                    pick_label_text = if edges == picks.len() {
                        if edges == 1 { "1 edge".to_string() } else { format!("{edges} edges") }
                    } else if vertices == picks.len() {
                        if vertices == 1 { "1 vertex".to_string() } else { format!("{vertices} vertices") }
                    } else if faces == picks.len() {
                        if faces == 1 { "1 face".to_string() } else { format!("{faces} faces") }
                    } else if picks.len() == 1 {
                        let p = &picks[0];
                        match p.kind.as_str() {
                            "feature" | "edit" => format!("Feature {}", p.label),
                            "body" => format!("Body {}", p.label),
                            "crease" => "1 crease".to_string(),
                            "edges" => format!("Edges {}", p.label),
                            other => format!("1 {other}"),
                        }
                    } else {
                        format!("{} selected", picks.len())
                    };
                    let mut lh = DefaultHasher::new();
                    pick_label_text.hash(&mut lh);
                    let non_exact = picks.iter().any(|p| {
                        state.plate.parts.iter().find(|pt| pt.object == p.object).is_some_and(|pt| pt.engine != PartEngine::Exact)
                    });
                    let can_round = picks.iter().any(|p| matches!(p.kind.as_str(), "edge" | "chain" | "vertex" | "crease" | "edges")) || non_exact;
                    let can_chamfer = picks.iter().any(|p| matches!(p.kind.as_str(), "edge" | "chain" | "vertex")) || non_exact;
                    let can_pull = faces > 0;
                    let can_shell = faces > 0 || non_exact;
                    tools.pick_context = Some(PickContextKey {
                        cmd: None,
                        label_hash: lh.finish(),
                        can_round,
                        can_chamfer,
                        can_pull,
                        can_shell,
                        blocked: state.pick_tool_block_reason().is_some(),
                    });
                } else {
                    pick_label_text = String::new();
                }
            } else {
                pick_label_text = String::new();
            }
            let was_sketch = self.synced.is_some_and(|k| k.0.0 == Tool::Sketch);
            let was_prim = self.synced.is_some_and(|k| matches!(k.0.0, Tool::Primitive(_)));
            let is_prim = matches!(state.tool, Tool::Primitive(_));
            if let Tool::Primitive(kind) = state.tool {
                self.sketch_menu.prim_kind = Some(kind);
            }
            self.sketch_menu.prim_active = is_prim;
            let cur_sketch_kind = (state.tool == Tool::Sketch).then(|| self.sketch_menu.active_kind());
            if self.sketch_menu.open
                && (!design
                    || !modeling
                    || (matches!(self.sketch_menu.drawer, ToolbarDrawer::Line | ToolbarDrawer::Sketch)
                        && was_sketch
                        && state.tool != Tool::Sketch)
                    || (self.sketch_menu.drawer == ToolbarDrawer::Line
                        && cur_sketch_kind.is_some_and(|k| !k.is_line()))
                    || (self.sketch_menu.drawer == ToolbarDrawer::Sketch
                        && cur_sketch_kind.is_some_and(|k| !k.is_shape()))
                    || (self.sketch_menu.drawer == ToolbarDrawer::Primitive && was_prim && !is_prim))
            {
                self.sketch_menu.set_open(cx, v, false);
            }
            self.sketch_menu.sync_icon(cx, v, state.tool == Tool::Sketch);
            self.sketch_menu.sync_prim_icon(cx, v, is_prim);
            // one tool row at a time: another tool's row coming up closes Arrange's
            let rows = |k: &ToolBarsKey| (k.paint.is_some(), k.measure.is_some(), k.fit, k.lay_flat.is_some(), k.sculpt.is_some(), k.force.is_some(), k.sketch.is_some(), k.array.is_some());
            let other_row = { let r = rows(&tools); r.0 || r.1 || r.2 || r.3 || r.4 || r.5 || r.6 || r.7 };
            if self.arranging && other_row && self.draw_keys.tools.is_some_and(|k| rows(&k) != rows(&tools)) {
                self.arranging = false;
                tools.arrange = None;
            }
            self.sync_escape_flags();
            let ex_bar = v.widget(cx, ids!(model_ui.context.bevel_bar));
            if let Some((inst, name, make)) = selected_extrusion(state) {
                if self.bevel_drag_base.as_ref().is_some_and(|(bi, bn, _, _)| *bi != inst || *bn != name) {
                    self.bevel_drag_base = None;
                }
                self.last_extrusion = Some((inst, name, make));
            } else {
                let any_ex_interacting = [ids!(ex_height), ids!(ex_taper), ids!(ex_twist), ids!(ex_top), ids!(ex_bottom)]
                    .into_iter()
                    .any(|id| ex_bar.value_input(cx, id).borrow().is_some_and(|f| f.is_interacting()));
                if !any_ex_interacting {
                    self.bevel_drag_base = None;
                    self.last_extrusion = None;
                }
            }
            let seam_bar = v.widget(cx, ids!(model_ui.context.seam_bar));
            if let Some(s) = crate::tools::merge::active_seam(state) {
                self.last_seam = Some((s.instance.clone(), s.value, s.chamfer, s.max));
            } else if !seam_bar.value_input(cx, ids!(seam_val)).borrow().is_some_and(|f| f.is_interacting()) {
                self.last_seam = None;
            }
            if self.draw_keys.tools != Some(tools) {
                self.draw_keys.tools = Some(tools);
                let tv = v.view(cx, ids!(model_ui.left.tools));
                tv.radio_button(cx, ids!(t_array)).set_active(cx, tools.array.is_some(), Animate::No);
                tv.radio_button(cx, ids!(t_measure)).set_active(cx, tools.measure.is_some(), Animate::No);
                // Measure's contextual top bar (shown while Measure or Measure Fit is active).
                let mb = v.widget(cx, ids!(model_ui.context.measure_bar));
                mb.set_visible(cx, tools.measure.is_some());
                if let Some(mmode) = tools.measure {
                    for (id, on) in [
                        (ids!(m_dist), mmode == MeasureBarMode::Measure(MeasureKind::Distance)),
                        (ids!(m_angle), mmode == MeasureBarMode::Measure(MeasureKind::Angle)),
                        (ids!(m_area), mmode == MeasureBarMode::Measure(MeasureKind::Area)),
                        (ids!(m_edge), mmode == MeasureBarMode::Measure(MeasureKind::EdgeLength)),
                        (ids!(m_radius), mmode == MeasureBarMode::Measure(MeasureKind::Radius)),
                        (ids!(m_faces), mmode == MeasureBarMode::Measure(MeasureKind::FaceDistance)),
                        (ids!(m_fit), mmode == MeasureBarMode::Fit),
                    ] {
                        mb.radio_button(cx, id).set_active(cx, on, Animate::No);
                    }
                }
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
                let ab = v.widget(cx, ids!(model_ui.context.array_bar));
                ab.set_visible(cx, tools.array.is_some());
                if let Some(ak) = tools.array {
                    use crate::tools::array::{ArrayAxis, ArrayKind};
                    let lbl = if !ak.has_target {
                        "Select to array".to_string()
                    } else if ak.is_2d {
                        if ak.target_count > 1 { format!("2D Array ({})", ak.target_count) } else { "2D Array".to_string() }
                    } else if ak.target_count > 1 {
                        format!("3D Array ({})", ak.target_count)
                    } else {
                        "3D Array".to_string()
                    };
                    ab.label(cx, ids!(ar_label)).set_text(cx, &lbl);
                    ab.radio_button(cx, ids!(ar_line)).set_active(cx, ak.kind == ArrayKind::Line, Animate::No);
                    ab.radio_button(cx, ids!(ar_grid)).set_active(cx, ak.kind == ArrayKind::Grid, Animate::No);
                    ab.radio_button(cx, ids!(ar_circular)).set_active(cx, ak.kind == ArrayKind::Circular, Animate::No);
                    ab.widget(cx, ids!(ar_line_group)).set_visible(cx, ak.kind == ArrayKind::Line);
                    ab.widget(cx, ids!(ar_grid_group)).set_visible(cx, ak.kind == ArrayKind::Grid);
                    ab.widget(cx, ids!(ar_circ_group)).set_visible(cx, ak.kind == ArrayKind::Circular);
                    ab.widget(cx, ids!(ar_axis_group)).set_visible(cx, !ak.is_2d);
                    let show_copy_mode = ak.has_target && !ak.is_2d;
                    ab.widget(cx, ids!(ar_copy_sep)).set_visible(cx, show_copy_mode);
                    ab.widget(cx, ids!(ar_copy_group)).set_visible(cx, show_copy_mode);
                    ab.radio_button(cx, ids!(ar_linked)).set_active(cx, !ak.full_copy, Animate::No);
                    ab.radio_button(cx, ids!(ar_full_copy)).set_active(cx, ak.full_copy, Animate::No);
                    ab.widget(cx, ids!(ar_apply)).set_disabled(cx, !ak.has_target);
                    for (path, value) in [
                        (ids!(ar_count), ak.count as f64),
                        (ids!(ar_dx), f64::from_bits(ak.line_step[0])),
                        (ids!(ar_dy), f64::from_bits(ak.line_step[1])),
                        (ids!(ar_dz), f64::from_bits(ak.line_step[2])),
                        (ids!(ar_cols), ak.cols as f64),
                        (ids!(ar_rows), ak.rows as f64),
                        (ids!(ar_layers), ak.layers as f64),
                        (ids!(ar_sx), f64::from_bits(ak.step_x)),
                        (ids!(ar_sy), f64::from_bits(ak.step_y)),
                        (ids!(ar_sz), f64::from_bits(ak.step_z)),
                        (ids!(ar_ccount), ak.circ_count as f64),
                        (ids!(ar_radius), f64::from_bits(ak.circ_radius)),
                        (ids!(ar_angle), f64::from_bits(ak.circ_angle)),
                    ] {
                        let field = ab.value_input(cx, path);
                        if !field.borrow().is_some_and(|f| f.is_interacting()) {
                            field.set_value(cx, value);
                        }
                    }
                    ab.radio_button(cx, ids!(ar_ax_x)).set_active(cx, ak.circ_axis == ArrayAxis::X, Animate::No);
                    ab.radio_button(cx, ids!(ar_ax_y)).set_active(cx, ak.circ_axis == ArrayAxis::Y, Animate::No);
                    ab.radio_button(cx, ids!(ar_ax_z)).set_active(cx, ak.circ_axis == ArrayAxis::Z, Animate::No);
                    ab.radio_button(cx, ids!(ar_rotate)).set_active(cx, ak.circ_rotate, Animate::No);
                }
                let ex = v.widget(cx, ids!(model_ui.context.bevel_bar));
                ex.set_visible(cx, tools.bevel.is_some());
                if let Some(bk) = tools.bevel {
                    ex.widget(cx, ids!(ex_end_group)).set_visible(cx, bk.end_selected);
                    ex.widget(cx, ids!(ex_to_spline_accent)).set_visible(cx, bk.end_selected && bk.can_to_spline);
                    ex.widget(cx, ids!(ex_shape_group)).set_visible(cx, bk.is_extrude);
                    ex.widget(cx, ids!(ex_height_tip)).set_visible(cx, !bk.end_selected);
                    ex.widget(cx, ids!(ex_taper_tip)).set_visible(cx, !bk.is_text);
                    ex.widget(cx, ids!(ex_twist_tip)).set_visible(cx, !bk.is_text);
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
                    let (b_step, b_prec) = if bk.is_text { (0.05, 2.0) } else { (0.2, 1.0) };
                    let top_field = ex.value_input(cx, ids!(ex_top));
                    if !top_field.borrow().is_some_and(|f| f.is_interacting()) {
                        set_value_input_label(cx, &top_field, edge_bevel_label(true, bk.top_chamfer));
                        set_value_input_step_precision(cx, &top_field, b_step, b_prec);
                    }
                    let bot_field = ex.value_input(cx, ids!(ex_bottom));
                    if !bot_field.borrow().is_some_and(|f| f.is_interacting()) {
                        set_value_input_label(cx, &bot_field, edge_bevel_label(false, bk.bottom_chamfer));
                        set_value_input_step_precision(cx, &bot_field, b_step, b_prec);
                    }
                }
                let mb = v.widget(cx, ids!(model_ui.context.merge_bar));
                mb.set_visible(cx, tools.merge.is_some());
                if let Some(mk) = tools.merge {
                    let active_op = mk.picking.map(|(op, _)| op);
                    let picking = active_op.is_some();
                    mb.widget(cx, ids!(merge_combine_tip)).set_visible(cx, true);
                    mb.widget(cx, ids!(merge_subtract_tip)).set_visible(cx, true);
                    mb.widget(cx, ids!(merge_intersect_tip)).set_visible(cx, true);
                    mb.radio_button(cx, ids!(merge_combine)).set_active(cx, active_op == Some(ComposeOp::Combine), Animate::No);
                    mb.radio_button(cx, ids!(merge_subtract)).set_active(cx, active_op == Some(ComposeOp::Subtract), Animate::No);
                    mb.radio_button(cx, ids!(merge_intersect)).set_active(cx, active_op == Some(ComposeOp::Intersect), Animate::No);
                    mb.widget(cx, ids!(merge_cancel_tip)).set_visible(cx, picking);
                    let text = match mk.picking {
                        Some((_, true)) => "Click body to keep".to_string(),
                        Some((_, false)) => "Click target".to_string(),
                        None if mk.multi_selected => format!("{} overlapping objects", mk.count),
                        None => format!("{} overlapping", mk.count),
                    };
                    mb.label(cx, ids!(merge_count)).set_text(cx, &text);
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
                let pkb = v.widget(cx, ids!(model_ui.context.pick_bar));
                pkb.set_visible(cx, tools.pick_context.is_some());
                if let Some(pk) = tools.pick_context {
                    if let Some(ck) = pk.cmd {
                        pkb.widget(cx, ids!(pk_label)).set_visible(cx, false);
                        pkb.widget(cx, ids!(pk_val_tip)).set_visible(cx, true);
                        let field = pkb.value_input(cx, ids!(pk_val));
                        if let Some(mut f) = field.borrow_mut() {
                            f.min = f64::from_bits(ck.min_bits).min(f64::from_bits(ck.val_bits));
                            f.max = f64::from_bits(ck.max_bits).max(f64::from_bits(ck.val_bits));
                            f.step = f64::from_bits(ck.step_bits).max(0.1);
                        }
                        if !field.borrow().is_some_and(|f| f.is_interacting()) {
                            if let Some(cmd) = state.params.command.as_ref() {
                                let label = if cmd.param.label == "Edge bevel" {
                                    ck.bevel_style.label()
                                } else {
                                    cmd.param.label.as_str()
                                };
                                set_value_input_label(cx, &field, label);
                            }
                            field.set_value(cx, f64::from_bits(ck.val_bits));
                        }
                        pkb.widget(cx, ids!(pk_style_group)).set_visible(cx, ck.can_switch_bevel);
                        let show_modes = ck.can_switch_bevel && ck.can_bevel_modes;
                        pkb.widget(cx, ids!(pk_mode_chordal_tip)).set_visible(cx, show_modes);
                        pkb.widget(cx, ids!(pk_mode_g2_tip)).set_visible(cx, show_modes);
                        pkb.widget(cx, ids!(pk_mode_g3_tip)).set_visible(cx, show_modes);
                        if ck.can_switch_bevel {
                            use crate::params::BevelStyle;
                            if show_modes {
                                pkb.radio_button(cx, ids!(pk_mode_round)).set_active(cx, ck.bevel_style == BevelStyle::Round, Animate::No);
                                pkb.radio_button(cx, ids!(pk_mode_chordal)).set_active(cx, ck.bevel_style == BevelStyle::Chordal, Animate::No);
                                pkb.radio_button(cx, ids!(pk_mode_g2)).set_active(cx, ck.bevel_style == BevelStyle::G2, Animate::No);
                                pkb.radio_button(cx, ids!(pk_mode_g3)).set_active(cx, ck.bevel_style == BevelStyle::G3, Animate::No);
                                pkb.radio_button(cx, ids!(pk_mode_chamfer)).set_active(cx, ck.bevel_style == BevelStyle::Chamfer, Animate::No);
                            } else {
                                pkb.radio_button(cx, ids!(pk_mode_round)).set_active(cx, ck.is_round_fallback, Animate::No);
                                pkb.radio_button(cx, ids!(pk_mode_chamfer)).set_active(cx, ck.is_chamfer_fallback, Animate::No);
                            }
                        }
                        let show_tension = show_modes && ck.bevel_style.supports_tension();
                        pkb.widget(cx, ids!(pk_tension_tip)).set_visible(cx, show_tension);
                        if show_tension {
                            let tf = pkb.value_input(cx, ids!(pk_tension));
                            if !tf.borrow().is_some_and(|f| f.is_interacting()) {
                                tf.set_value(cx, f64::from_bits(ck.tension_bits));
                            }
                        }
                        for id in [ids!(pk_round_tip), ids!(pk_chamfer_tip), ids!(pk_pull_tip), ids!(pk_shell_tip), ids!(pk_clear_tip)] {
                            pkb.widget(cx, id).set_visible(cx, false);
                        }
                        pkb.widget(cx, ids!(pk_done_tip)).set_visible(cx, true);
                    } else {
                        pkb.widget(cx, ids!(pk_label)).set_visible(cx, true);
                        pkb.label(cx, ids!(pk_label)).set_text(cx, &pick_label_text);
                        pkb.widget(cx, ids!(pk_val_tip)).set_visible(cx, false);
                        pkb.widget(cx, ids!(pk_style_group)).set_visible(cx, false);
                        pkb.widget(cx, ids!(pk_tension_tip)).set_visible(cx, false);
                        pkb.widget(cx, ids!(pk_done_tip)).set_visible(cx, false);
                        pkb.widget(cx, ids!(pk_round_tip)).set_visible(cx, pk.can_round && !pk.blocked);
                        pkb.widget(cx, ids!(pk_chamfer_tip)).set_visible(cx, pk.can_chamfer && !pk.blocked);
                        pkb.widget(cx, ids!(pk_pull_tip)).set_visible(cx, pk.can_pull && !pk.blocked);
                        pkb.widget(cx, ids!(pk_shell_tip)).set_visible(cx, pk.can_shell && !pk.blocked);
                        pkb.widget(cx, ids!(pk_clear_tip)).set_visible(cx, true);
                    }
                }
                let cb = v.widget(cx, ids!(model_ui.context.compose_bar));
                cb.set_visible(cx, tools.compose.is_some());
                if let Some(ck) = tools.compose {
                    cb.label(cx, ids!(compose_label)).set_text(cx, compose_label_text.as_deref().unwrap_or(""));
                    let combine_btn = cb.radio_button(cx, ids!(cm_combine));
                    WidgetRef::set_text(&combine_btn, cx, if ck.smooth { "Blend" } else { "Combine" });
                    combine_btn.set_active(cx, ck.active_role == 1, Animate::No);
                    let subtract_btn = cb.radio_button(cx, ids!(cm_subtract));
                    WidgetRef::set_text(&subtract_btn, cx, if ck.smooth { "Carve" } else { "Subtract" });
                    subtract_btn.set_active(cx, ck.active_role == 2, Animate::No);
                    cb.widget(cx, ids!(cm_intersect_tip)).set_visible(cx, !ck.smooth);
                    cb.radio_button(cx, ids!(cm_intersect)).set_active(cx, !ck.smooth && ck.active_role == 3, Animate::No);
                    cb.widget(cx, ids!(cm_swap_tip)).set_visible(cx, ck.can_swap);
                    if let Some(mut tip) = cb.widget(cx, ids!(cm_combine_tip)).borrow_mut::<makepad_widgets_core::tip::Tip>() {
                        tip.text = if ck.smooth {
                            "Blend (smooth union): smoothly join this subobject with the rest"
                        } else {
                            "Combine (union): join this subobject with the rest"
                        }.to_string();
                    }
                    if let Some(mut tip) = cb.widget(cx, ids!(cm_subtract_tip)).borrow_mut::<makepad_widgets_core::tip::Tip>() {
                        tip.text = if ck.smooth {
                            "Carve (smooth difference): smoothly cut this subobject away from the rest"
                        } else {
                            "Subtract (difference): cut this subobject away from the rest"
                        }.to_string();
                    }
                }
                let ib = v.widget(cx, ids!(model_ui.context.instance_bar));
                ib.set_visible(cx, tools.make_real > 0);
                if tools.make_real > 0 {
                    let lbl = if tools.make_real == 1 {
                        "Linked instance".to_string()
                    } else {
                        format!("{} linked instances", tools.make_real)
                    };
                    ib.label(cx, ids!(inst_label)).set_text(cx, &lbl);
                }
                let sp = v.widget(cx, ids!(model_ui.context.spline_bar));
                let show_splines = tools.splines.is_some();
                let show_lathe = tools.lathe.is_some();
                sp.set_visible(cx, show_splines || show_lathe);
                if let Some(sbk) = tools.splines {
                    let is_text = sbk.kind == 6;
                    let in_offset = sbk.offset_dist.is_some();
                    let in_bridge = sbk.bridge_state.is_some();
                    let in_op = in_offset || in_bridge;
                    sp.widget(cx, ids!(sp_spiral_group)).set_visible(cx, sbk.spiral_edit.is_some() && !in_op);
                    if let Some((turns_bits, inner_bits, height_bits)) = sbk.spiral_edit {
                        let tf = sp.value_input(cx, ids!(sp_spiral_turns));
                        if !tf.borrow().is_some_and(|f| f.is_interacting()) {
                            tf.set_value(cx, f64::from_bits(turns_bits));
                        }
                        let inf = sp.value_input(cx, ids!(sp_spiral_inner));
                        if !inf.borrow().is_some_and(|f| f.is_interacting()) {
                            inf.set_value(cx, f64::from_bits(inner_bits));
                        }
                        let hf = sp.value_input(cx, ids!(sp_spiral_height));
                        if !hf.borrow().is_some_and(|f| f.is_interacting()) {
                            hf.set_value(cx, f64::from_bits(height_bits));
                        }
                    }
                    sp.widget(cx, ids!(sp_offset_group)).set_visible(cx, in_offset);
                    if let Some(dist_bits) = sbk.offset_dist {
                        let of = sp.value_input(cx, ids!(sp_offset_val));
                        if !of.borrow().is_some_and(|f| f.is_interacting()) {
                            of.set_value(cx, f64::from_bits(dist_bits));
                        }
                    }
                    sp.widget(cx, ids!(sp_bridge_group)).set_visible(cx, in_bridge);
                    if let Some((sm_bits, join, two_splines)) = sbk.bridge_state {
                        let sf = sp.value_input(cx, ids!(sp_bridge_smooth));
                        if !sf.borrow().is_some_and(|f| f.is_interacting()) {
                            sf.set_value(cx, f64::from_bits(sm_bits));
                        }
                        sp.widget(cx, ids!(sp_bridge_swap_tip)).set_visible(cx, two_splines);
                        sp.widget(cx, ids!(sp_bridge_join_tip)).set_visible(cx, two_splines);
                        if two_splines {
                            sp.radio_button(cx, ids!(sp_bridge_join)).set_active(cx, join, Animate::No);
                        }
                    }
                    sp.widget(cx, ids!(sp_curve_ops_group)).set_visible(cx, !in_op && (sbk.can_insert_vertex || sbk.can_offset || sbk.can_bridge) && !sbk.any_proj && !is_text);
                    let show_insert = !in_op && sbk.can_insert_vertex && !sbk.any_proj && !is_text;
                    sp.widget(cx, ids!(sp_insert_tip)).set_visible(cx, show_insert && !sbk.insert_vertex);
                    sp.widget(cx, ids!(sp_insert_accent_tip)).set_visible(cx, show_insert && sbk.insert_vertex);
                    sp.widget(cx, ids!(sp_offset_tip)).set_visible(cx, !in_op && sbk.can_offset && !sbk.any_proj && !is_text);
                    sp.widget(cx, ids!(sp_bridge_tip)).set_visible(cx, !in_op && sbk.can_bridge && !sbk.any_proj && !is_text);
                    sp.widget(cx, ids!(sp_close_group)).set_visible(cx, !in_op && (sbk.can_close || sbk.can_open) && !sbk.any_proj && !is_text);
                    sp.widget(cx, ids!(sp_close_tip)).set_visible(cx, !in_op && sbk.can_close && !sbk.any_proj && !is_text);
                    sp.widget(cx, ids!(sp_open_tip)).set_visible(cx, !in_op && sbk.can_open && !sbk.any_proj && !is_text);
                    sp.widget(cx, ids!(sp_extrude_tip)).set_visible(cx, !in_op);
                    sp.widget(cx, ids!(sp_sheet_tip)).set_visible(cx, !in_op && !sbk.any_proj && !is_text);
                    sp.widget(cx, ids!(sp_wall_tip)).set_visible(cx, !in_op && !sbk.any_proj && !is_text);
                    sp.widget(cx, ids!(sp_height_tip)).set_visible(cx, !in_op);
                    let show_curve_grp = !in_op && matches!(sbk.kind, 0 | 1 | 5) && (!sbk.any_proj || sbk.count >= 2);
                    sp.widget(cx, ids!(sp_curve_group)).set_visible(cx, show_curve_grp);
                    sp.widget(cx, ids!(sp_loft_tip)).set_visible(cx, show_curve_grp && !sbk.any_proj);
                    sp.widget(cx, ids!(sp_lathe_tip)).set_visible(cx, show_curve_grp && !sbk.any_proj);
                    sp.widget(cx, ids!(sp_sweep_tip)).set_visible(cx, show_curve_grp && !sbk.sweep_pick);
                    sp.widget(cx, ids!(sp_sweep_accent_tip)).set_visible(cx, show_curve_grp && sbk.sweep_pick);
                    sp.widget(cx, ids!(sp_project_wrap)).set_visible(cx, !in_op && !is_text);
                    sp.widget(cx, ids!(sp_proj_group)).set_visible(cx, !in_op && sbk.any_proj && !is_text);
                    let can_slice = !in_op && matches!(sbk.kind, 0 | 1 | 5 | 6);
                    sp.widget(cx, ids!(sp_slice_wrap)).set_visible(cx, can_slice);
                    let show_slice_accent = can_slice && (sbk.slice_ready || sbk.slice_pick);
                    sp.widget(cx, ids!(sp_slice_accent_tip)).set_visible(cx, show_slice_accent);
                    sp.widget(cx, ids!(sp_slice_tip)).set_visible(cx, can_slice && !show_slice_accent);
                    sp.button(cx, ids!(sp_slice)).set_text(cx, if sbk.slice_pick { "Pick 3D object…" } else { "Slice" });
                    sp.widget(cx, ids!(sp_array_wrap)).set_visible(cx, !in_op && !sbk.any_proj && matches!(sbk.kind, 0 | 1 | 5 | 6));
                    sp.button(cx, ids!(sp_project)).set_text(cx, if sbk.project_pick { "Pick 3D object…" } else { "Project" });
                    if sbk.any_proj && !is_text {
                        sp.radio_button(cx, ids!(sp_proj_conformal)).set_active(cx, sbk.project_conformal, Animate::No);
                        sp.radio_button(cx, ids!(sp_proj_flat)).set_active(cx, !sbk.project_conformal, Animate::No);
                    }
                    let n = sbk.count;
                    let word = match sbk.kind {
                        1 => if n == 1 { "1 shape".to_string() } else { format!("{n} shapes") },
                        2 => if n == 1 { "1 region".to_string() } else { format!("{n} regions") },
                        3 => if n == 1 { "1 segment (closed)".to_string() } else { format!("{n} segments (closed)") },
                        4 => if n == 1 { "1 segment (open)".to_string() } else { format!("{n} segments (open)") },
                        5 => if n == 1 { "1 polyline".to_string() } else { format!("{n} polylines") },
                        6 => if n == 1 { "1 text".to_string() } else { format!("{n} texts") },
                        _ => if n == 1 { "1 spline".to_string() } else { format!("{n} splines") },
                    };
                    sp.label(cx, ids!(spline_count)).set_text(cx, &word);
                    let field = sp.value_input(cx, ids!(sp_height));
                    if !field.borrow().is_some_and(|f| f.is_interacting()) {
                        field.set_value(cx, self.extrude_h);
                    }
                } else if show_lathe {
                    sp.widget(cx, ids!(sp_spiral_group)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_offset_group)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_bridge_group)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_curve_ops_group)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_close_group)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_extrude_tip)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_sheet_tip)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_wall_tip)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_height_tip)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_curve_group)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_project_wrap)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_proj_group)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_slice_wrap)).set_visible(cx, false);
                    sp.widget(cx, ids!(sp_array_wrap)).set_visible(cx, false);
                    sp.label(cx, ids!(spline_count)).set_text(cx, "Revolve");
                }
                sp.widget(cx, ids!(sp_lathe_wall_group)).set_visible(cx, show_lathe);
                if let Some(wall_bits) = tools.lathe {
                    sp.widget(cx, ids!(sp_lathe_wall_sep)).set_visible(cx, show_splines);
                    let raw = f64::from_bits(wall_bits);
                    let wall = if raw.abs() < 0.05 { 0.0 } else { raw };
                    let field = sp.value_input(cx, ids!(la_wall));
                    if !field.borrow().is_some_and(|f| f.is_interacting()) {
                        field.set_value(cx, wall);
                    }
                }
                let sk = v.widget(cx, ids!(model_ui.context.sketch_bar));
                sk.set_visible(cx, tools.sketch.is_some());
                if let Some(skk) = tools.sketch {
                    let SketchBarKey {
                        kind,
                        sides,
                        spiral_turns,
                        spiral_height,
                        spiral_cw,
                        circle_mode,
                        arc_mode,
                        rect_mode,
                        poly_mode,
                        z,
                        modeling,
                        is_floor,
                    } = skk;
                    sk.label(cx, ids!(sk_kind)).set_text(cx, kind.label());
                    let is_line = kind.is_line();
                    sk.widget(cx, ids!(sk_line_mode)).set_visible(cx, is_line);
                    if is_line {
                        sk.radio_button(cx, ids!(sk_lm_poly)).set_active(cx, kind == SketchToolKind::Polyline, Animate::No);
                        sk.radio_button(cx, ids!(sk_lm_spline)).set_active(cx, kind == SketchToolKind::Spline, Animate::No);
                    }
                    let is_circle = kind == SketchToolKind::Circle;
                    sk.widget(cx, ids!(sk_circle_mode)).set_visible(cx, is_circle);
                    if is_circle {
                        for (id, mode) in [
                            (ids!(sk_cm_center), crate::tools::sketch::CircleMode::Center),
                            (ids!(sk_cm_2pt), crate::tools::sketch::CircleMode::TwoPoint),
                            (ids!(sk_cm_3pt), crate::tools::sketch::CircleMode::ThreePoint),
                            (ids!(sk_cm_tangent), crate::tools::sketch::CircleMode::Tangent),
                        ] {
                            sk.radio_button(cx, id).set_active(cx, circle_mode == mode, Animate::No);
                        }
                    }
                    let is_arc = kind == SketchToolKind::Arc;
                    sk.widget(cx, ids!(sk_arc_mode)).set_visible(cx, is_arc);
                    if is_arc {
                        for (id, mode) in [
                            (ids!(sk_am_3pt), crate::tools::sketch::ArcMode::ThreePoint),
                            (ids!(sk_am_center), crate::tools::sketch::ArcMode::Center),
                            (ids!(sk_am_tangent), crate::tools::sketch::ArcMode::Tangent),
                        ] {
                            sk.radio_button(cx, id).set_active(cx, arc_mode == mode, Animate::No);
                        }
                    }
                    let is_rect = kind == SketchToolKind::Rect;
                    sk.widget(cx, ids!(sk_rect_mode)).set_visible(cx, is_rect);
                    if is_rect {
                        for (id, mode) in [
                            (ids!(sk_rm_corner), crate::tools::sketch::RectMode::Corner),
                            (ids!(sk_rm_center), crate::tools::sketch::RectMode::Center),
                            (ids!(sk_rm_3pt), crate::tools::sketch::RectMode::ThreePoint),
                        ] {
                            sk.radio_button(cx, id).set_active(cx, rect_mode == mode, Animate::No);
                        }
                    }
                    let is_poly_like = matches!(kind, SketchToolKind::Triangle | SketchToolKind::Polygon);
                    sk.widget(cx, ids!(sk_poly_mode)).set_visible(cx, is_poly_like);
                    if is_poly_like {
                        for (id, mode) in [
                            (ids!(sk_pm_inscribed), crate::tools::sketch::PolyMode::Inscribed),
                            (ids!(sk_pm_circumscribed), crate::tools::sketch::PolyMode::Circumscribed),
                            (ids!(sk_pm_edge), crate::tools::sketch::PolyMode::Edge),
                        ] {
                            sk.radio_button(cx, id).set_active(cx, poly_mode == mode, Animate::No);
                        }
                    }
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
                    let is_spiral = kind == SketchToolKind::Spiral;
                    sk.widget(cx, ids!(sk_spiral_group)).set_visible(cx, is_spiral);
                    if is_spiral {
                        let turns_field = sk.value_input(cx, ids!(sk_spiral_turns));
                        if !turns_field.borrow().is_some_and(|f| f.is_interacting()) {
                            turns_field.set_value(cx, f64::from_bits(spiral_turns));
                        }
                        let h_field = sk.value_input(cx, ids!(sk_spiral_height));
                        if !h_field.borrow().is_some_and(|f| f.is_interacting()) {
                            h_field.set_value(cx, f64::from_bits(spiral_height));
                        }
                        sk.radio_button(cx, ids!(sk_spiral_ccw)).set_active(cx, !spiral_cw, Animate::No);
                        sk.radio_button(cx, ids!(sk_spiral_cw)).set_active(cx, spiral_cw, Animate::No);
                    }
                    let show_undo = kind.has_undo_point()
                        || (is_circle && circle_mode != crate::tools::sketch::CircleMode::Center)
                        || (is_rect && rect_mode == crate::tools::sketch::RectMode::ThreePoint);
                    sk.widget(cx, ids!(sk_undo_sep)).set_visible(cx, show_undo);
                    sk.widget(cx, ids!(sk_undo_tip)).set_visible(cx, show_undo);
                    sk.tip(cx, ids!(sk_height_tip)).set_text(if is_floor {
                        "Height of the floor plane the next section is drawn on (in Design view, may be below 0; each closed section raises it)"
                    } else {
                        "Depth offset along the vertical drawing plane (mm), closer to or farther from the camera"
                    });
                    let field = sk.value_input(cx, ids!(sk_height));
                    let allow_neg = modeling || !is_floor;
                    if let Some(mut f) = field.borrow_mut() {
                        f.min = if allow_neg { -400.0 } else { 0.0 };
                        let want = if is_floor { "Height" } else { "Depth" };
                        if f.label != want {
                            f.label = want.to_string();
                        }
                    }
                    if !field.borrow().is_some_and(|f| f.is_interacting()) {
                        field.set_value(cx, f64::from_bits(z));
                    }
                    field.redraw(cx);
                    if self.sketch_menu.kind != Some(kind) {
                        self.sketch_menu.kind = Some(kind);
                        self.sketch_menu.sync_icon(cx, v, true);
                    }
                    SketchMenu::sync_drawer_active(cx, v, kind);
                }
                let tb = v.widget(cx, ids!(model_ui.context.text_bar));
                tb.set_visible(cx, tools.text.is_some());
                if let Some(tk) = tools.text {
                    if let Some((txt, _)) = crate::tools::sketch::contextual_text(state) {
                        let fam_lbl = truncate_toolbar_label(&txt.display_family(), 22);
                        let cut_lbl = truncate_toolbar_label(&txt.display_cut(), 16);
                        tb.widget(cx, ids!(tx_font_btn.label)).set_text(cx, &fam_lbl);
                        tb.widget(cx, ids!(tx_cut_btn.label)).set_text(cx, &cut_lbl);
                    }
                    let sz_f = tb.value_input(cx, ids!(tx_size));
                    if !sz_f.borrow().is_some_and(|f| f.is_interacting()) {
                        sz_f.set_value(cx, f64::from_bits(tk.size));
                    }
                    let tr_f = tb.value_input(cx, ids!(tx_tracking));
                    if !tr_f.borrow().is_some_and(|f| f.is_interacting()) {
                        tr_f.set_value(cx, f64::from_bits(tk.spacing));
                    }
                    let lh_f = tb.value_input(cx, ids!(tx_line_height));
                    if !lh_f.borrow().is_some_and(|f| f.is_interacting()) {
                        lh_f.set_value(cx, f64::from_bits(tk.line_height));
                    }
                    tb.radio_button(cx, ids!(tx_align_left)).set_active(cx, tk.align == 0, Animate::No);
                    tb.radio_button(cx, ids!(tx_align_center)).set_active(cx, tk.align == 1, Animate::No);
                    tb.radio_button(cx, ids!(tx_align_right)).set_active(cx, tk.align == 2, Animate::No);
                    tb.radio_button(cx, ids!(tx_kern)).set_active(cx, tk.kerning, Animate::No);
                    tb.radio_button(cx, ids!(tx_caps)).set_active(cx, tk.uppercase, Animate::No);
                }
                let pr = v.widget(cx, ids!(model_ui.context.prim_bar));
                pr.set_visible(cx, tools.prim.is_some());
                if let Some(pk) = tools.prim {
                    if self.sketch_menu.prim_kind != Some(pk.kind) || !self.sketch_menu.prim_active {
                        self.sketch_menu.prim_kind = Some(pk.kind);
                        self.sketch_menu.prim_active = true;
                        self.sketch_menu.sync_prim_icon(cx, v, true);
                    }
                    pr.label(cx, ids!(pr_kind)).set_text(cx, pk.kind.label());
                    let is_box = pk.kind == PrimitiveKind::Box;
                    pr.widget(cx, ids!(pr_box_mode)).set_visible(cx, is_box);
                    pr.widget(cx, ids!(pr_radial_mode)).set_visible(cx, !is_box);
                    if is_box {
                        for (id, mode) in [
                            (ids!(pr_bm_corner), crate::tools::primitive::PrimBoxMode::Corner),
                            (ids!(pr_bm_center), crate::tools::primitive::PrimBoxMode::Center),
                            (ids!(pr_bm_3pt), crate::tools::primitive::PrimBoxMode::ThreePoint),
                        ] {
                            pr.radio_button(cx, id).set_active(cx, pk.box_mode == mode, Animate::No);
                        }
                    } else {
                        for (id, mode) in [
                            (ids!(pr_rm_center), crate::tools::primitive::PrimRadialMode::Center),
                            (ids!(pr_rm_2pt), crate::tools::primitive::PrimRadialMode::TwoPoint),
                            (ids!(pr_rm_3pt), crate::tools::primitive::PrimRadialMode::ThreePoint),
                        ] {
                            pr.radio_button(cx, id).set_active(cx, pk.radial_mode == mode, Animate::No);
                        }
                    }
                    pr.widget(cx, ids!(pr_undo_wrap)).set_visible(cx, pk.can_undo);
                }
                let arrange = v.widget(cx, ids!(model_ui.context.arrange_bar));
                arrange.set_visible(cx, tools.arrange.is_some());
                if let Some(gap) = tools.arrange {
                    let field = arrange.value_input(cx, ids!(arrange_gap));
                    if !field.borrow().is_some_and(|f| f.is_interacting()) {
                        field.set_value(cx, f64::from_bits(gap));
                    }
                }
                v.widget(cx, ids!(render_row.modes_row.pick_rule)).set_visible(cx, tools.pick_bar.is_some());
                let pg = v.view(cx, ids!(render_row.modes_row.pick_group));
                pg.set_visible(cx, tools.pick_bar.is_some());
                if let Some(active_filter) = tools.pick_bar {
                    for (id, kind) in PICK_KINDS {
                        let on = active_filter.is_some_and(|f| f.button_active(kind));
                        pg.radio_button(cx, id).set_active(cx, on, Animate::No);
                    }
                }
                v.widget(cx, ids!(render_row.modes_row.snap_rule)).set_visible(cx, tools.snap_btn.is_some());
                v.widget(cx, ids!(render_row.modes_row.snap_tip)).set_visible(cx, tools.snap_btn.is_some());
                if let Some(snap_active) = tools.snap_btn {
                    v.radio_button(cx, ids!(render_row.modes_row.snap_toggle)).set_active(cx, snap_active, Animate::No);
                }
                v.widget(cx, ids!(render_row.modes_row.auto_arrange_rule)).set_visible(cx, tools.auto_arrange_btn.is_some());
                v.widget(cx, ids!(render_row.modes_row.auto_arrange_tip)).set_visible(cx, tools.auto_arrange_btn.is_some());
                if let Some((auto_arranged, has_parts)) = tools.auto_arrange_btn {
                    let active = auto_arranged > 0;
                    let btn = v.radio_button(cx, ids!(render_row.modes_row.auto_arrange_toggle));
                    btn.set_active(cx, active, Animate::No);
                    btn.set_disabled(cx, !has_parts && !active);
                    let tip_text = if active {
                        format!(
                            "Auto-arrange is active ({auto_arranged} {} auto-packed on the bed): click to keep current positions and turn Auto-arrange off",
                            if auto_arranged == 1 { "part" } else { "parts" }
                        )
                    } else if has_parts {
                        "Auto-arrange is off: click to pack all parts on the bed and keep them arranged automatically".to_string()
                    } else {
                        "Add parts to arrange on the bed".to_string()
                    };
                    if let Some(mut tip) = v.widget(cx, ids!(render_row.modes_row.auto_arrange_tip)).borrow_mut::<makepad_widgets_core::tip::Tip>() {
                        tip.text = tip_text;
                    }
                }
                let sb = v.widget(cx, ids!(model_ui.context.shape_bar));
                sb.set_visible(cx, tools.lay_flat.is_some());
                if let Some((lay_flat, show_print)) = tools.lay_flat {
                    sb.widget(cx, ids!(s_print_group)).set_visible(cx, show_print);
                    for id in [ids!(s_mirror), ids!(s_shell), ids!(s_offset), ids!(s_cut_bottom), ids!(s_cut_plane), ids!(s_split), ids!(s_place)] {
                        sb.radio_button(cx, id).set_active(cx, false, Animate::No);
                    }
                    sb.radio_button(cx, ids!(s_lay_flat)).set_active(cx, lay_flat && show_print, Animate::No);
                }
                let sb = v.widget(cx, ids!(model_ui.context.sculpt_bar));
                sb.set_visible(cx, sculpt_on);
                if let Some(op) = tools.sculpt {
                    select_sculpt_brush(cx, &sb, op);
                }
                if let Some((pitch, finish)) = tools.sculpt_style {
                    select_sculpt_style(cx, &sb, pitch, finish);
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
            if modeling && self.arranging {
                self.arranging = false;
            }
            let has_joints = state.pose.has_joints();
            let key = ((state.tool, state.ui.gizmo, state.ui.show_zones, p.overlay, p.play.travel, p.play.show_model), (design, modeling, analysis, mode, !state.scene_state.selection.set.is_empty(), state.plate.parts.len() > 1, has_part, has_joints));
            if self.synced != Some(key) {
                self.synced = Some(key);
                let tv = v.view(cx, ids!(model_ui.left.tools));
                tv.redraw(cx);
                tv.tip(cx, ids!(section_tip)).set_text(&if sculpt_on { keymap::entry(Key::Section).action.into() } else { keymap::tooltip(Key::Section) });
                // Modeling toolset (including Paint) is shown only in Design (modeling) mode, not in Print or Analysis mode.
                let show_modeling = design && modeling;
                tv.widget(cx, ids!(rail_sep_create)).set_visible(cx, show_modeling);
                tv.widget(cx, ids!(rail_sep_inspect)).set_visible(cx, show_modeling);
                for (tip_id, btn_id) in [
                    (ids!(line_tip), ids!(t_line)),
                    (ids!(sketch_tip), ids!(t_sketch)),
                    (ids!(text_tip), ids!(t_text)),
                    (ids!(prim_tip), ids!(t_prim)),
                    (ids!(image_tip), ids!(t_image)),
                    (ids!(paint_tip), ids!(t_paint)),
                    (ids!(sculpt_tip), ids!(t_sculpt)),
                    (ids!(force_tip), ids!(t_force)),
                    (ids!(array_tip), ids!(t_array)),
                ] {
                    tv.widget(cx, tip_id).set_visible(cx, show_modeling);
                    tv.widget(cx, btn_id).set_visible(cx, show_modeling);
                }
                // Mechanical FK/IK Pose tool: shown in Design whenever the model defines joints.
                tv.widget(cx, ids!(pose_tip)).set_visible(cx, show_modeling && has_joints);
                tv.widget(cx, ids!(t_pose)).set_visible(cx, show_modeling && has_joints);
                // Inspection tools (Section Clip + Measure) are available in Design, Print, and Analysis.
                tv.widget(cx, ids!(measure_tip)).set_visible(cx, design || analysis);
                tv.widget(cx, ids!(t_measure)).set_visible(cx, design || analysis);
                // Print-only tools (No trees, Print settings here) appear only in Print mode.
                let show_print = design && !modeling;
                let show_no_trees = show_print && mode == RenderMode::Slice;
                let show_settings_here = show_print && mode != RenderMode::Force;
                tv.widget(cx, ids!(arrange_sep)).set_visible(cx, show_no_trees || show_settings_here);
                tv.widget(cx, ids!(no_trees_tip)).set_visible(cx, show_no_trees);
                tv.widget(cx, ids!(t_no_trees)).set_visible(cx, show_no_trees);
                tv.widget(cx, ids!(settings_here_tip)).set_visible(cx, show_settings_here);
                tv.widget(cx, ids!(t_settings_here)).set_visible(cx, show_settings_here);
                // a box goes on the picked part: none picked, the tool waits for one
                tv.widget(cx, ids!(t_settings_here)).set_disabled(cx, !has_part);
                tv.tip(cx, ids!(settings_here_tip)).set_text(if has_part { SETTINGS_HERE_TIP } else { SELECT_A_PART });
                // the render mode in its flyout's button
                let shown = match mode { RenderMode::Slice => "Sliced", RenderMode::Force => "Force", _ => "Normal" };
                v.widget(cx, ids!(render_row.render_mode.label)).set_text(cx, shown);
                let select = state.tool == Tool::Select;
                for (id, on) in [
                    (ids!(t_paint), select && state.ui.gizmo == GizmoMode::Paint),
                    (ids!(t_sculpt), select && state.ui.gizmo == GizmoMode::Sculpt),
                    (ids!(t_force), state.force_tool()),
                    (ids!(t_clip), state.tool == Tool::Section),
                    (ids!(t_pose), state.tool == Tool::Pose),
                    (ids!(t_measure), matches!(state.tool, Tool::Measure(_) | Tool::MeasureFit)),
                    (ids!(t_no_trees), state.tool == Tool::NoTrees),
                    (ids!(t_settings_here), state.tool == Tool::SettingsHere),
                    (ids!(t_line), (state.tool == Tool::Sketch && self.sketch_menu.active_kind().is_line()) || (self.sketch_menu.open && self.sketch_menu.drawer == ToolbarDrawer::Line)),
                    (ids!(t_sketch), (state.tool == Tool::Sketch && self.sketch_menu.active_kind().is_shape()) || (self.sketch_menu.open && self.sketch_menu.drawer == ToolbarDrawer::Sketch)),
                    (ids!(t_text), state.tool == Tool::Sketch && self.sketch_menu.active_kind() == SketchToolKind::Text),
                    (ids!(t_prim), matches!(state.tool, Tool::Primitive(_)) || (self.sketch_menu.open && self.sketch_menu.drawer == ToolbarDrawer::Primitive)),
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
        self.font_visible_rows.clear();
        let font_list_uid = self.view.widget(cx, ids!(font_flyout.font_card.font_list)).widget_uid();
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            if step.widget_uid() == font_list_uid {
                if let Some(mut list) = step.borrow_mut::<PortalList>() {
                    let active_family = scope.data.get::<AppState>()
                        .and_then(|s| crate::tools::sketch::contextual_text(s))
                        .map(|(t, _)| t.display_family().to_string())
                        .unwrap_or_default();
                    list.set_item_range(cx, 0, self.font_filtered.len());
                    while let Some(i) = list.next_visible_item(cx) {
                        let Some(family) = self.font_filtered.get(i) else { continue };
                        self.font_visible_rows.push(i);
                        let item = list.item(cx, i, live_id!(FontRow));
                        let is_sel = family.eq_ignore_ascii_case(&active_family);
                        item.label(cx, ids!(name)).set_text(cx, family);
                        item.widget(cx, ids!(check_slot.check)).set_visible(cx, is_sel);
                        if let Some(mut v) = item.as_view().borrow_mut() {
                            v.draw_bg.set_dyn_instance(cx, live_id!(selected), &[if is_sel { 1.0 } else { 0.0 }]);
                        }
                        item.draw_all(cx, &mut Scope::empty());
                    }
                }
            }
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sculpt_bar_selects_spraypaint_by_discriminant() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let stage = cx.with_vm(|vm| {
            makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[
                makepad_widgets_fab::fab_mod, makepad_widgets_pickers::pickers_mod,
                makepad_widgets_data::dock_mod, makepad_widgets_data::data_mod,
                makepad_widgets_extras::glass_mod, makepad_widgets_extras::color_mod,
                makepad_widgets_extras::charts_mod, makepad_widgets_rich_text::rich_text_mod,
            ]);
            crate::script_mod(vm);
            FabStage::script_new_with_default(vm)
        });
        let bar = stage.view.widget(&cx, ids!(model_ui.context.sculpt_bar));
        let mut state = AppState::default();
        select_sculpt_brush(&mut cx, &bar, StrokeOp::ClayAdd);
        assert!(bar.radio_button(&cx, ids!(s_clay_add)).active(&cx));
        apply(&mut state, &StageAction::SculptOp(StrokeOp::Spraypaint { slot: 7 }));
        select_sculpt_brush(&mut cx, &bar, crate::tools::sculpt::operation(&state));
        for &(id, _) in SCULPT_BRUSHES {
            let button = bar.radio_button(&cx, id);
            assert!(button.borrow().is_some(), "missing brush button {id:?}");
            assert_eq!(button.active(&cx), id == ids!(s_spraypaint), "selection of {id:?}");
        }
    }

    #[test]
    fn sculpt_bar_selects_grab_surface_follow_and_pitch() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let stage = cx.with_vm(|vm| {
            makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[
                makepad_widgets_fab::fab_mod, makepad_widgets_pickers::pickers_mod,
                makepad_widgets_data::dock_mod, makepad_widgets_data::data_mod,
                makepad_widgets_extras::glass_mod, makepad_widgets_extras::color_mod,
                makepad_widgets_extras::charts_mod, makepad_widgets_rich_text::rich_text_mod,
            ]);
            crate::script_mod(vm);
            FabStage::script_new_with_default(vm)
        });
        let bar = stage.view.widget(&cx, ids!(model_ui.context.sculpt_bar));
        let mut state = AppState::default();
        let lit = |cx: &Cx, ids: &[&[LiveId]]| -> Vec<bool> {
            ids.iter().map(|id| {
                let button = bar.radio_button(cx, id);
                assert!(button.borrow().is_some(), "missing sculpt bar button {id:?}");
                button.active(cx)
            }).collect()
        };
        let brushes: Vec<&[LiveId]> = SCULPT_BRUSHES.iter().map(|b| b.0).collect();
        let pitches: Vec<&[LiveId]> = SCULPT_PITCHES.iter().map(|p| p.0).collect();
        let finishes: Vec<&[LiveId]> = SCULPT_FINISHES.iter().map(|f| f.0).collect();
        // The two brushes: the action sets the brush, and the bar lights that button alone.
        for (op, id) in [(StrokeOp::Grab, ids!(s_grab)), (StrokeOp::SurfaceFollow, ids!(s_surface_follow))] {
            apply(&mut state, &StageAction::SculptOp(op));
            assert_eq!((state.ui.sculpt_op, crate::tools::sculpt::operation(&state)), (op, op));
            select_sculpt_brush(&mut cx, &bar, crate::tools::sculpt::operation(&state));
            assert_eq!(lit(&cx, &brushes), brushes.iter().map(|b| *b == id).collect::<Vec<_>>(), "{op:?}");
        }
        // The pitch and the finish: the bar opens on the defaults.
        assert_eq!((state.ui.sculpt_pitch, state.ui.sculpt_finish, crate::tools::sculpt::shown_pitch(&state)), (0.20, None, 0.20));
        select_sculpt_style(&mut cx, &bar, crate::tools::sculpt::shown_pitch(&state), state.ui.sculpt_finish);
        assert_eq!((lit(&cx, &pitches), lit(&cx, &finishes)), (vec![false, true, false, false], vec![true, false, false, false]));
        apply(&mut state, &StageAction::SculptPitch(0.10));
        apply(&mut state, &StageAction::SculptFinish(Some([0.22, 0.85])));
        assert_eq!((state.ui.sculpt_pitch, state.ui.sculpt_finish), (0.10, Some([0.22, 0.85])));
        select_sculpt_style(&mut cx, &bar, crate::tools::sculpt::shown_pitch(&state), state.ui.sculpt_finish);
        assert_eq!((lit(&cx, &pitches), lit(&cx, &finishes)), (vec![true, false, false, false], vec![false, false, false, true]));
        // A pitch that is none of the four takes the nearest; a finish stays within 0..1.
        apply(&mut state, &StageAction::SculptPitch(0.7));
        apply(&mut state, &StageAction::SculptFinish(Some([1.5, f32::NAN])));
        assert_eq!((state.ui.sculpt_pitch, state.ui.sculpt_finish), (0.80, Some([1.0, 0.0])));
        // A selected part with clay shows the pitch its clay is baked at, whatever was picked.
        let mut island = makepad_csg_sdf::clay::ClayIsland::new(0.40);
        island.materialize_region([0.0; 3], [1.0; 3], &|p| p[2]);
        let of = Box::new(makepad_csg_sdf::SdfNode::Box { size: [4.0; 3], radius: 0.0 });
        let shape = makepad_csg_sdf::SdfShape { root: makepad_csg_sdf::SdfNode::Clay { island: std::sync::Arc::new(island), of }, min: [-2.0; 3], max: [2.0; 3], materials: vec![] };
        let sdf = PartSdf { key: shape.key(), shape: std::sync::Arc::new(shape), to_printer: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
        state.plate.parts.push(PlatePart { element: Some(ElementId(0)), object: "vase/vase".into(), sdf: Some(sdf), ..Default::default() });
        assert_eq!(crate::tools::sculpt::selected_clay(&state), None, "nothing is selected");
        state.scene_state.select_only(ElementId(0));
        assert_eq!(crate::tools::sculpt::selected_clay(&state), Some(("vase/vase".into(), 0.40)));
        assert_eq!((crate::tools::sculpt::shown_pitch(&state), state.ui.sculpt_pitch), (0.40, 0.80));
        select_sculpt_style(&mut cx, &bar, crate::tools::sculpt::shown_pitch(&state), state.ui.sculpt_finish);
        assert_eq!(lit(&cx, &pitches), vec![false, false, true, false]);
    }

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
            (SketchToolKind::Arc, "self://resources/icons/shape_arc.svg", "Arc", false, true),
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
        test.draw_sized(dvec2(1100.0, 600.0));

        let tools = test.root.view(&test.cx, ids!(model_ui.left.tools));
        let sub_host = test.root.view(&test.cx, ids!(model_ui.left.sub_host));
        let line_drawer = sub_host.view(&test.cx, ids!(line_sub));
        let drawer = sub_host.view(&test.cx, ids!(sketch_sub));
        let sk_bar = test.root.widget(&test.cx, ids!(model_ui.context.sketch_bar));

        // Polyline/Spline live in top-level `t_line` + `line_sub`; Text lives directly in top-level `t_text`;
        // 2D shapes live in `t_sketch` + `sketch_sub`; none live as creation buttons in `sketch_bar`.
        assert!(!tools.widget(&test.cx, ids!(t_line)).is_empty(), "Polyline / Spline button lives in top-level rail");
        assert!(!tools.widget(&test.cx, ids!(t_text)).is_empty(), "Text button lives in top-level rail");
        for kind in SketchToolKind::ALL {
            assert!(
                sk_bar.widget(&test.cx, kind.button_id()).is_empty(),
                "top sketch_bar must not contain creation button {:?}",
                kind
            );
        }
        for kind in SketchToolKind::LINE_ALL {
            assert!(!line_drawer.widget(&test.cx, kind.button_id()).is_empty(), "line_sub contains {:?}", kind);
            assert!(drawer.widget(&test.cx, kind.button_id()).is_empty(), "sketch_sub no longer contains {:?}", kind);
        }
        for kind in SketchToolKind::SHAPE_ALL {
            assert!(!drawer.widget(&test.cx, kind.button_id()).is_empty(), "sketch_sub contains {:?}", kind);
        }
        assert!(drawer.widget(&test.cx, ids!(sk_text)).is_empty(), "sketch_sub no longer contains Text");
        assert!(!sub_host.visible() && !drawer.visible() && !line_drawer.visible(), "floating sub-toolbars start hidden");
        assert!(!sk_bar.visible(), "sketch_bar starts hidden in Select tool");
        let closed_tools_w = tools.area().rect(&test.cx).size.x;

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

        // Helper to tick the floating sub-toolbar's NextFrame glide animation to completion and
        // return sampled horizontal offsets (`margin.left`).
        let run_anim = |test: &mut PartTest, mut t: f64| -> (Vec<f64>, f64) {
            let mut xs = Vec::new();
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
                let x = test.root.view(&test.cx, ids!(model_ui.left.sub_host.sketch_sub)).borrow().unwrap().walk.margin.left;
                xs.push(x);
            }
            (xs, t)
        };

        // 1. Clicking Sketch enters Tool::Sketch and smoothly glides out the separate floating Sketch sub-toolbar.
        let emitted = click_radio(&mut test, &tools, ids!(t_sketch), 1.0);
        assert!(emitted.contains(&Tool::Sketch), "clicking Sketch enters Tool::Sketch: {emitted:?}");
        assert!(test.root.borrow::<FabStage>().unwrap().sketch_menu.open);
        let (open_xs, mut now) = run_anim(&mut test, 1.05);
        assert!(open_xs.len() >= 3, "open glide should animate across multiple frames: {open_xs:?}");
        assert!(open_xs.windows(2).all(|w| w[1] >= w[0]), "open glide offsets must be monotonic: {open_xs:?}");
        let mid_x = open_xs[open_xs.len() / 2];
        let travel = SUB_OPEN_X - SUB_CLOSED_X;
        assert!(
            mid_x - SUB_CLOSED_X > travel * 0.75,
            "quartic ease-out should cover >75% of travel by midpoint (non-linear): mid={mid_x:.2}, xs={open_xs:?}"
        );
        assert!((open_xs.last().unwrap() - SUB_OPEN_X).abs() < 1e-6);
        assert!(sub_host.visible() && drawer.visible());
        test.draw();
        // Verify main toolbar stays constant width and floating sketch_sub sits SUB_GAP px to its right, aligned with t_sketch.
        let tools_rect = tools.area().rect(&test.cx);
        let sub_rect = drawer.area().rect(&test.cx);
        let top_left = tools.radio_button(&test.cx, ids!(t_sketch)).area().rect(&test.cx);
        let top_right = drawer.radio_button(&test.cx, ids!(sk_rect)).area().rect(&test.cx);
        assert!(
            (tools_rect.size.x - closed_tools_w).abs() < 0.5,
            "main vertical toolbar width must stay fixed when floating sub-toolbar opens: before={closed_tools_w} after={}",
            tools_rect.size.x
        );
        assert!(
            (sub_rect.pos.x - (tools_rect.pos.x + tools_rect.size.x + SUB_GAP)).abs() < 0.5,
            "floating sketch_sub must sit {SUB_GAP}px right of main tools card: tools={tools_rect:?} sub={sub_rect:?}"
        );
        assert!(
            (top_left.pos.y - top_right.pos.y).abs() < 0.5,
            "sketch_sub top button must align with t_sketch: left.y={} right.y={}",
            top_left.pos.y,
            top_right.pos.y
        );
        assert!(sk_bar.visible(), "top contextual sketch_bar appears in Sketch tool");
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Rectangle");
        assert!(sk_bar.widget(&test.cx, ids!(sk_rect_mode)).visible(), "Rectangle shows creation modes");
        assert!(!sk_bar.widget(&test.cx, ids!(sk_sides_tip)).visible(), "Rectangle hides Corners");

        // 2. Picking Circle glides the floating sub-toolbar smoothly closed, updates t_sketch icon, and shows Circle options only.
        now += 0.05;
        click_radio(&mut test, &drawer, ids!(sk_circle), now);
        assert!(!test.root.borrow::<FabStage>().unwrap().sketch_menu.open);
        assert_eq!(
            test.root.borrow::<FabStage>().unwrap().sketch_menu.icon_svg,
            Some("self://resources/icons/shape_circle.svg")
        );
        let (close_xs, t2) = run_anim(&mut test, now + 0.05);
        now = t2;
        assert!(close_xs.len() >= 3 && close_xs.windows(2).all(|w| w[1] <= w[0]));
        assert!((close_xs.last().unwrap() - SUB_CLOSED_X).abs() < 1e-6);
        assert!(!drawer.visible() && !sub_host.visible(), "floating sub-toolbar hides once closed");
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

        // 5b. Clicking top-level t_line switches to Polyline, opens line_sub aligned with t_line,
        //     lights t_line (and dims t_sketch), and picking Spline updates t_line's icon.
        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_line), now);
        let (_, t7) = run_anim(&mut test, now + 0.05);
        now = t7;
        test.draw();
        assert!(line_drawer.visible() && !drawer.visible(), "t_line opens line_sub");
        assert!(tools.radio_button(&test.cx, ids!(t_line)).active(&test.cx), "t_line active");
        assert!(!tools.radio_button(&test.cx, ids!(t_sketch)).active(&test.cx), "t_sketch deactivates when t_line clicked");
        let line_btn = tools.radio_button(&test.cx, ids!(t_line)).area().rect(&test.cx);
        let line_top = line_drawer.radio_button(&test.cx, ids!(sk_poly)).area().rect(&test.cx);
        assert!((line_btn.pos.y - line_top.pos.y).abs() < 0.5, "line_sub aligns with t_line");
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Polyline");
        assert!(sk_bar.widget(&test.cx, ids!(sk_line_mode)).visible(), "Line mode switch shown in sketch_bar");
        assert!(sk_bar.widget(&test.cx, ids!(sk_undo_tip)).visible(), "Polyline shows Undo point");

        now += 0.05;
        click_radio(&mut test, &line_drawer, ids!(sk_spline), now);
        let (_, t8) = run_anim(&mut test, now + 0.05);
        now = t8;
        test.draw();
        assert!(!line_drawer.visible());
        assert_eq!(
            test.root.borrow::<FabStage>().unwrap().sketch_menu.line_icon_svg,
            Some("self://resources/icons/sketch.svg")
        );
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Spline");
        assert!(!sk_bar.widget(&test.cx, ids!(sk_sides_tip)).visible(), "Spline hides Corners");
        assert!(sk_bar.widget(&test.cx, ids!(sk_undo_tip)).visible(), "Spline shows Undo point");

        // 5c. Top-bar sk_lm_poly switches back to Polyline and updates t_line icon immediately.
        now += 0.05;
        let sk_bar_view = test.root.view(&test.cx, ids!(model_ui.context.sketch_bar));
        click_radio(&mut test, &sk_bar_view, ids!(sk_lm_poly), now);
        test.draw();
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Polyline");
        assert_eq!(
            test.root.borrow::<FabStage>().unwrap().sketch_menu.line_icon_svg,
            Some("self://resources/icons/polyline.svg")
        );

        // 5d. Clicking top-level t_text activates Text directly (no drawer) and clicking again exits Sketch.
        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_text), now);
        test.draw();
        assert!(!sub_host.visible() && !drawer.visible() && !line_drawer.visible(), "t_text has no sub-drawer");
        assert!(tools.radio_button(&test.cx, ids!(t_text)).active(&test.cx), "t_text active");
        assert!(!tools.radio_button(&test.cx, ids!(t_line)).active(&test.cx), "t_line dims when t_text clicked");
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Text");
        assert!(test.root.widget(&test.cx, ids!(model_ui.context.text_bar)).visible());
        now += 0.05;
        let emitted_text_off = click_radio(&mut test, &tools, ids!(t_text), now);
        assert!(emitted_text_off.contains(&Tool::Select), "clicking active t_text exits Tool::Sketch");
        test.draw();
        assert!(!tools.radio_button(&test.cx, ids!(t_text)).active(&test.cx));

        // 6. Reopen t_sketch (remembers Star) and click outside the toolbar -> closes drawer while keeping Sketch active.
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
        // while keeping the active Star icon on the Sketch button.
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
            Some("self://resources/icons/shape_star.svg")
        );
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
    }

    #[test]
    fn sketch_bar_arc_and_creation_mode_selectors() {
        use crate::tools::sketch::{ArcMode, CircleMode, PolyMode, RectMode};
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
            state.apply_core(&ShellAction::SetTool(Tool::Sketch));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw_sized(dvec2(1280.0, 700.0));

        let sk_bar = test.root.widget(&test.cx, ids!(model_ui.context.sketch_bar));
        let click_tab = |test: &mut PartTest, id: &[LiveId], time: f64| {
            let r = sk_bar.radio_button(&test.cx, id).area().rect(&test.cx);
            assert!(r.size.x > 0.0 && r.size.y > 0.0, "mode tab {:?} has empty rect", id);
            let at = r.pos + r.size * 0.5;
            let dispatch = |test: &mut PartTest, ev: &Event| {
                let actions = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !actions.is_empty() {
                    let aev = Event::Actions(actions);
                    test.cx.capture_actions(|cx| {
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                }
            };
            dispatch(
                test,
                &Event::MouseDown(MouseDownEvent {
                    abs: at,
                    button: MouseButton::PRIMARY,
                    window_id: WindowId(1, 1),
                    modifiers: KeyModifiers::default(),
                    handled: Default::default(),
                    time,
                }),
            );
            dispatch(
                test,
                &Event::MouseUp(MouseUpEvent {
                    abs: at,
                    button: MouseButton::PRIMARY,
                    window_id: WindowId(1, 1),
                    modifiers: KeyModifiers::default(),
                    time: time + 0.01,
                }),
            );
            test.draw();
        };

        // 1. Arc tool shows sk_arc_mode (3-Point, Center, Tangent) and Undo point; switches modes cleanly.
        crate::tools::sketch::edit(&mut test.cx, |d| SketchToolKind::Arc.apply_to_draft(d, None));
        test.root.borrow_mut::<FabStage>().unwrap().sketch_menu.kind = Some(SketchToolKind::Arc);
        test.root.borrow_mut::<FabStage>().unwrap().draw_keys.tools = None;
        test.draw();
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Arc");
        assert!(sk_bar.widget(&test.cx, ids!(sk_arc_mode)).visible());
        assert!(!sk_bar.widget(&test.cx, ids!(sk_circle_mode)).visible());
        assert!(!sk_bar.widget(&test.cx, ids!(sk_rect_mode)).visible());
        assert!(!sk_bar.widget(&test.cx, ids!(sk_poly_mode)).visible());
        assert!(sk_bar.widget(&test.cx, ids!(sk_undo_tip)).visible());
        click_tab(&mut test, ids!(sk_am_center), 1.0);
        assert_eq!(crate::tools::sketch::draft().arc_mode, ArcMode::Center);
        click_tab(&mut test, ids!(sk_am_tangent), 1.1);
        assert_eq!(crate::tools::sketch::draft().arc_mode, ArcMode::Tangent);

        // 2. Circle tool shows sk_circle_mode (Center, 2-Point, 3-Point, Tangent); multistep modes reveal Undo.
        crate::tools::sketch::edit(&mut test.cx, |d| SketchToolKind::Circle.apply_to_draft(d, Some(SketchToolKind::Arc)));
        test.root.borrow_mut::<FabStage>().unwrap().sketch_menu.kind = Some(SketchToolKind::Circle);
        test.root.borrow_mut::<FabStage>().unwrap().draw_keys.tools = None;
        test.draw();
        assert_eq!(sk_bar.label(&test.cx, ids!(sk_kind)).text(), "Circle");
        assert!(sk_bar.widget(&test.cx, ids!(sk_circle_mode)).visible());
        assert!(!sk_bar.widget(&test.cx, ids!(sk_arc_mode)).visible());
        assert!(!sk_bar.widget(&test.cx, ids!(sk_undo_tip)).visible(), "Center circle hides Undo");
        click_tab(&mut test, ids!(sk_cm_2pt), 1.2);
        assert_eq!(crate::tools::sketch::draft().circle_mode, CircleMode::TwoPoint);
        assert!(sk_bar.widget(&test.cx, ids!(sk_undo_tip)).visible(), "2-Point circle shows Undo");
        click_tab(&mut test, ids!(sk_cm_3pt), 1.3);
        assert_eq!(crate::tools::sketch::draft().circle_mode, CircleMode::ThreePoint);
        click_tab(&mut test, ids!(sk_cm_tangent), 1.4);
        assert_eq!(crate::tools::sketch::draft().circle_mode, CircleMode::Tangent);

        // 3. Rectangle tool shows sk_rect_mode (Corner, Center, 3-Point).
        crate::tools::sketch::edit(&mut test.cx, |d| SketchToolKind::Rect.apply_to_draft(d, Some(SketchToolKind::Circle)));
        test.root.borrow_mut::<FabStage>().unwrap().sketch_menu.kind = Some(SketchToolKind::Rect);
        test.root.borrow_mut::<FabStage>().unwrap().draw_keys.tools = None;
        test.draw();
        assert!(sk_bar.widget(&test.cx, ids!(sk_rect_mode)).visible());
        click_tab(&mut test, ids!(sk_rm_center), 1.5);
        assert_eq!(crate::tools::sketch::draft().rect_mode, RectMode::Center);
        click_tab(&mut test, ids!(sk_rm_3pt), 1.6);
        assert_eq!(crate::tools::sketch::draft().rect_mode, RectMode::ThreePoint);
        assert!(sk_bar.widget(&test.cx, ids!(sk_undo_tip)).visible(), "3-Point rect shows Undo");

        // 4. Polygon tool shows sk_poly_mode (Inscribed, Circumscribed, Edge) + Corners.
        crate::tools::sketch::edit(&mut test.cx, |d| SketchToolKind::Polygon.apply_to_draft(d, Some(SketchToolKind::Rect)));
        test.root.borrow_mut::<FabStage>().unwrap().sketch_menu.kind = Some(SketchToolKind::Polygon);
        test.root.borrow_mut::<FabStage>().unwrap().draw_keys.tools = None;
        test.draw();
        assert!(sk_bar.widget(&test.cx, ids!(sk_poly_mode)).visible());
        assert!(sk_bar.widget(&test.cx, ids!(sk_sides_tip)).visible());
        click_tab(&mut test, ids!(sk_pm_circumscribed), 1.7);
        assert_eq!(crate::tools::sketch::draft().poly_mode, PolyMode::Circumscribed);
        click_tab(&mut test, ids!(sk_pm_edge), 1.8);
        assert_eq!(crate::tools::sketch::draft().poly_mode, PolyMode::Edge);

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
                text: None,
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
                    taper: [1.0, 1.0],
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
        test.draw_sized(dvec2(1100.0, 600.0));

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
                text: None,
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
        test.draw_sized(dvec2(1100.0, 600.0));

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
    fn spline_bar_slice_button_slices_selected_overlapping_and_pick_targets() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        let (el_a, el_b) = {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            let el_a = ElementId(10);
            let el_b = ElementId(11);
            s.plate.parts.push(PlatePart {
                element: Some(el_a),
                object: "sketch1/extrude1".into(),
                script: "sketch1".into(),
                name: "extrude1".into(),
                min_mm: [100.0, 90.0, 0.0],
                max_mm: [140.0, 150.0, 20.0],
                ..Default::default()
            });
            s.plate.parts.push(PlatePart {
                element: Some(el_b),
                object: "box2/blk".into(),
                script: "box2".into(),
                name: "blk".into(),
                min_mm: [145.0, 90.0, 0.0],
                max_mm: [185.0, 150.0, 20.0],
                ..Default::default()
            });
            s.plate.sketches.push(SketchSpline {
                instance: "sketch1".into(),
                name: "spline2".into(),
                z: 0.0,
                points: vec![[80.0, 120.0], [120.0, 124.0], [160.0, 112.0]],
                smooth: true,
                closed: false,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: None,
                project: None,
            });
            // 1. Screenshot constellation: both the 3D solid AND the crossing open spline selected.
            s.apply_core(&ShellAction::SelectSet(vec![el_a]));
            (el_a, el_b)
        };
        crate::tools::sketch::edit(&mut test.cx, |d| {
            d.selected = vec![("sketch1".into(), "spline2".into())];
        });
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw_sized(dvec2(1200.0, 600.0));

        let sp = test.root.widget(&test.cx, ids!(model_ui.context.spline_bar));
        assert!(sp.visible(), "spline_bar visible for selected spline + solid");
        assert!(sp.widget(&test.cx, ids!(sp_slice_wrap)).visible(), "Slice group visible");
        assert!(sp.widget(&test.cx, ids!(sp_slice_accent_tip)).visible(), "Slice highlighted when ready");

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

        let sl_rect = sp.button(&test.cx, ids!(sp_slice_accent)).area().rect(&test.cx);
        let acts = click_rect(&mut test, sl_rect, 1.0);
        assert!(
            acts.iter().any(|a| matches!(a, PartAction::SketchSlice { splines, targets }
                if splines == &[("sketch1".to_string(), "spline2".to_string())]
                && targets == &["sketch1/extrude1".to_string()])),
            "clicking Slice with selected solid + spline emits SketchSlice immediately: {acts:?}"
        );

        // 2. Deselect 3D solids while spline2 overlaps TWO solids -> clicking Slice enters slice_pick mode.
        test.state.borrow_mut().apply_core(&ShellAction::ClearSelection);
        test.draw_sized(dvec2(1200.0, 600.0));
        let sl_rect2 = sp.button(&test.cx, ids!(sp_slice_accent)).area().rect(&test.cx);
        let acts2 = click_rect(&mut test, sl_rect2, 1.2);
        assert!(acts2.is_empty(), "ambiguous multi-overlap enters interactive pick mode");
        assert!(crate::tools::sketch::is_slice_picking(), "slice_pick mode active");

        // 3. Clicking box2 in viewport while in slice_pick mode emits SketchSlice for box2/blk and exits pick mode.
        let hit_b = Some(RayHit { element: el_b, batch: 0, triangle: 0, t: 0.2, point: vec3(0.16, 0.12, 0.01), normal: vec3(0.0, 0.0, 1.0), bary: [0.0; 2] });
        let vp_in = ViewportInput {
            rect: Rect { pos: dvec2(0.0, 0.0), size: dvec2(1200.0, 600.0) },
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: dvec2(400.0, 300.0), mods: KeyModifiers::default(), tap_count: 1 },
            hit: hit_b,
        };
        let pick_acts = test.cx.capture_actions(|cx| {
            let st = test.state.borrow();
            let _ = crate::tools::sketch::handle(cx, &vp_in, &st, PaneId::PLATE_ZERO);
        });
        assert!(
            pick_acts.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchSlice { splines, targets })
                if splines == &[("sketch1".to_string(), "spline2".to_string())]
                && targets == &["box2/blk".to_string()])),
            "clicking target in slice_pick emits SketchSlice for clicked target"
        );
        assert!(!crate::tools::sketch::is_slice_picking(), "slice_pick cleared after target click");

        // 4. With only 1 overlapping solid (hide box2) and 0 selected solids -> clicking Slice slices immediately!
        let _ = el_a;
        test.state.borrow_mut().plate.parts[1].hidden = true;
        test.draw_sized(dvec2(1200.0, 600.0));
        let sl_rect3 = sp.button(&test.cx, ids!(sp_slice_accent)).area().rect(&test.cx);
        let acts3 = click_rect(&mut test, sl_rect3, 1.4);
        assert!(
            acts3.iter().any(|a| matches!(a, PartAction::SketchSlice { splines, targets }
                if splines == &[("sketch1".to_string(), "spline2".to_string())]
                && targets == &["sketch1/extrude1".to_string()])),
            "single overlapping solid slices in one click without extra target pick: {acts3:?}"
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
        test.draw_sized(dvec2(1100.0, 600.0));

        let tools = test.root.view(&test.cx, ids!(model_ui.left.tools));
        let sub_host = test.root.view(&test.cx, ids!(model_ui.left.sub_host));
        let prim_sub = sub_host.view(&test.cx, ids!(prim_sub));
        let sketch_sub = sub_host.view(&test.cx, ids!(sketch_sub));

        for kind in PrimitiveKind::TOOLBAR {
            let id = prim_button_id(kind).expect("toolbar primitive has button id");
            assert!(
                !prim_sub.widget(&test.cx, id).is_empty(),
                "3D primitives floating sub-toolbar must contain button {:?}",
                kind
            );
        }
        for removed in [ids!(pr_loft), ids!(pr_sweep), ids!(pr_revolve)] {
            assert!(
                prim_sub.widget(&test.cx, removed).is_empty(),
                "Loft, Sweep, and Revolve must not be in the 3D primitives toolbar"
            );
        }
        assert!(!sub_host.visible() && !prim_sub.visible(), "floating sub-toolbars start hidden");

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
        let run_anim = |test: &mut PartTest, which: ToolbarDrawer, mut t: f64| -> (Vec<f64>, f64) {
            let mut xs = Vec::new();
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
                let x = test.root.view(&test.cx, ids!(model_ui.left.sub_host)).view(&test.cx, which.widget_id()).borrow().unwrap().walk.margin.left;
                xs.push(x);
            }
            (xs, t)
        };

        // 1. Clicking t_prim glides out a separate floating Primitives sub-toolbar aligned with t_prim.
        click_radio(&mut test, &tools, ids!(t_prim), 1.0);
        {
            let st = test.root.borrow::<FabStage>().unwrap();
            assert!(st.sketch_menu.open && st.sketch_menu.drawer == ToolbarDrawer::Primitive);
        }
        let (open_x, mut now) = run_anim(&mut test, ToolbarDrawer::Primitive, 1.05);
        let travel = SUB_OPEN_X - SUB_CLOSED_X;
        assert!(open_x.len() >= 3 && (open_x[open_x.len() / 2] - SUB_CLOSED_X) > travel * 0.75);
        assert!((open_x.last().unwrap() - SUB_OPEN_X).abs() < 1e-6);
        test.draw();
        assert!(sub_host.visible() && prim_sub.visible() && !sketch_sub.visible());
        assert!(tools.radio_button(&test.cx, ids!(t_prim)).active(&test.cx));
        let line_btn = tools.radio_button(&test.cx, ids!(t_line)).area().rect(&test.cx);
        let top_left = tools.radio_button(&test.cx, ids!(t_sketch)).area().rect(&test.cx);
        let text_btn = tools.radio_button(&test.cx, ids!(t_text)).area().rect(&test.cx);
        let prim_btn = tools.radio_button(&test.cx, ids!(t_prim)).area().rect(&test.cx);
        let image_btn = tools.radio_button(&test.cx, ids!(t_image)).area().rect(&test.cx);
        let paint_btn = tools.radio_button(&test.cx, ids!(t_paint)).area().rect(&test.cx);
        assert!(tools.widget(&test.cx, ids!(t_shape)).is_empty(), "Edit shape is activated via tab toolbar pick filters, not the tool rail");
        let top_right = prim_sub.radio_button(&test.cx, ids!(pr_box)).area().rect(&test.cx);
        let tools_rect = tools.area().rect(&test.cx);
        let prim_rect = prim_sub.area().rect(&test.cx);
        assert!(
            (prim_rect.pos.x - (tools_rect.pos.x + tools_rect.size.x + SUB_GAP)).abs() < 0.5,
            "floating prim_sub sits {SUB_GAP}px right of main toolbar: tools={tools_rect:?} prim={prim_rect:?}"
        );
        assert!(
            (prim_btn.pos.y - top_right.pos.y).abs() < 0.5,
            "primitives floating sub-toolbar aligns with t_prim: prim_btn={prim_btn:?} pr_box={top_right:?}"
        );
        assert!(
            line_btn.pos.y < top_left.pos.y
                && top_left.pos.y < text_btn.pos.y
                && text_btn.pos.y < prim_btn.pos.y
                && prim_btn.pos.y < image_btn.pos.y
                && image_btn.pos.y < paint_btn.pos.y,
            "toolbar order must be Line -> Sketch -> Text -> 3D Primitives -> Images -> Paint: line={line_btn:?} sketch={top_left:?} text={text_btn:?} prim={prim_btn:?} image={image_btn:?} paint={paint_btn:?}"
        );

        // 2. Picking Sphere does NOT create a part yet: it arms Tool::Primitive(Sphere),
        //    updates t_prim icon, glides the drawer closed, and keeps t_prim active.
        now += 0.05;
        let (parts_added, tools_set) = click_radio(&mut test, &prim_sub, ids!(pr_sphere), now);
        assert!(
            parts_added.is_empty(),
            "picking Sphere must NOT immediately emit PartAction::Add: {parts_added:?}"
        );
        assert!(
            tools_set.contains(&Tool::Primitive(PrimitiveKind::Sphere)),
            "picking Sphere arms Tool::Primitive(Sphere): {tools_set:?}"
        );
        assert_eq!(test.state.borrow().tool, Tool::Primitive(PrimitiveKind::Sphere));
        assert_eq!(
            test.root.borrow::<FabStage>().unwrap().sketch_menu.prim_icon_svg,
            Some("self://resources/icons/prim_sphere.svg")
        );
        let (_, t2) = run_anim(&mut test, ToolbarDrawer::Primitive, now + 0.05);
        now = t2;
        test.draw();
        assert!(!prim_sub.visible() && !sub_host.visible());
        assert!(tools.radio_button(&test.cx, ids!(t_prim)).active(&test.cx), "t_prim stays highlighted while Tool::Primitive is armed");

        // 3. Reopen 3D Primitives, then click Sketch -> prim_sub smoothly glides closed while sketch_sub glides out!
        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_prim), now);
        let (_, t3) = run_anim(&mut test, ToolbarDrawer::Primitive, now + 0.05);
        now = t3;
        test.draw();
        assert!(prim_sub.visible() && !sketch_sub.visible());

        now += 0.05;
        click_radio(&mut test, &tools, ids!(t_sketch), now);
        let (sk_xs, t4) = run_anim(&mut test, ToolbarDrawer::Sketch, now + 0.05);
        now = t4;
        assert!(sk_xs.len() >= 3, "switching to Sketch smoothly animates sketch_sub in: {sk_xs:?}");
        test.draw();
        assert!(sub_host.visible() && sketch_sub.visible() && !prim_sub.visible());
        assert!(!tools.radio_button(&test.cx, ids!(t_prim)).active(&test.cx));

        // 4. Switch back from Sketch to 3D Primitives -> arms Tool::Primitive(Sphere),
        //    deactivates Sketch, then picking Torus arms Tool::Primitive(Torus) without spawning.
        now += 0.05;
        let (_, switch_tools) = click_radio(&mut test, &tools, ids!(t_prim), now);
        assert!(
            switch_tools.contains(&Tool::Primitive(PrimitiveKind::Sphere)),
            "clicking 3D Primitives switches from Sketch to Tool::Primitive(Sphere): {switch_tools:?}"
        );
        let (_, t5) = run_anim(&mut test, ToolbarDrawer::Primitive, now + 0.05);
        now = t5;
        test.draw();
        assert!(prim_sub.visible() && !sketch_sub.visible());
        assert!(!tools.radio_button(&test.cx, ids!(t_sketch)).active(&test.cx), "t_sketch deactivates when switching to 3D Primitives");
        assert!(tools.radio_button(&test.cx, ids!(t_prim)).active(&test.cx));
        now += 0.05;
        let (torus_added, torus_tools) = click_radio(&mut test, &prim_sub, ids!(pr_torus), now);
        assert!(torus_added.is_empty(), "picking Torus does not immediately create a part: {torus_added:?}");
        assert!(torus_tools.contains(&Tool::Primitive(PrimitiveKind::Torus)));
        assert_eq!(test.state.borrow().tool, Tool::Primitive(PrimitiveKind::Torus));
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
    }

    #[test]
    fn image_toolbar_submenu_expands_and_triggers_picture_and_from_image_dialogs() {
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
        test.draw_sized(dvec2(1100.0, 600.0));

        let tools = test.root.view(&test.cx, ids!(model_ui.left.tools));
        let sub_host = test.root.view(&test.cx, ids!(model_ui.left.sub_host));
        let image_sub = sub_host.view(&test.cx, ids!(image_sub));
        let sketch_sub = sub_host.view(&test.cx, ids!(sketch_sub));
        let prim_sub = sub_host.view(&test.cx, ids!(prim_sub));

        let click_radio = |test: &mut PartTest, host: &ViewRef, id: &[LiveId], time: f64| -> Vec<&'static str> {
            let rect = host.radio_button(&test.cx, id).area().rect(&test.cx);
            assert!(rect.size.x > 0.0 && rect.size.y > 0.0, "button laid out: {rect:?}");
            let pos = rect.pos + rect.size * 0.5;
            let mut dialogs = Vec::new();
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
                        if let Some(sa) = a.downcast_ref::<ShellAction>() {
                            match sa {
                                ShellAction::ColourPictureDialog => dialogs.push("colour_picture"),
                                ShellAction::ImageToPartDialog => dialogs.push("from_image"),
                                _ => {}
                            }
                            test.state.borrow_mut().apply_core(sa);
                        }
                    }
                }
            }
            dialogs
        };
        let run_anim = |test: &mut PartTest, mut t: f64| -> f64 {
            for _ in 0..30 {
                let frame = test.root.borrow::<FabStage>().unwrap().sketch_menu.frame;
                if frame == NextFrame::default() { break; }
                t += 0.02;
                let mut set = std::collections::HashSet::new();
                set.insert(frame);
                let ev = Event::NextFrame(NextFrameEvent { set, time: t, frame: 1 });
                test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            }
            t
        };

        // 1. Clicking t_image glides out the separate compact Images floating sub-toolbar aligned with t_image.
        click_radio(&mut test, &tools, ids!(t_image), 1.0);
        let now = run_anim(&mut test, 1.05);
        test.draw();
        assert!(sub_host.visible() && image_sub.visible() && !sketch_sub.visible() && !prim_sub.visible());
        assert!(tools.radio_button(&test.cx, ids!(t_image)).active(&test.cx));
        let tools_rect = tools.area().rect(&test.cx);
        let img_rect = image_sub.area().rect(&test.cx);
        let image_btn = tools.radio_button(&test.cx, ids!(t_image)).area().rect(&test.cx);
        let top_right = image_sub.radio_button(&test.cx, ids!(img_colour)).area().rect(&test.cx);
        assert!(
            (img_rect.pos.x - (tools_rect.pos.x + tools_rect.size.x + SUB_GAP)).abs() < 0.5,
            "floating image_sub sits {SUB_GAP}px right of main toolbar: tools={tools_rect:?} image={img_rect:?}"
        );
        assert!(
            (image_btn.pos.y - top_right.pos.y).abs() < 0.5,
            "images floating sub-toolbar aligns with t_image: btn={image_btn:?} first={top_right:?}"
        );
        assert!(
            img_rect.size.y < tools_rect.size.y * 0.4,
            "images floating sub-toolbar stays compact (height: Fit) instead of stretching to main toolbar height: img={img_rect:?} tools={tools_rect:?}"
        );

        // 2. Clicking Colour picture emits ColourPictureDialog and glides closed.
        let emitted = click_radio(&mut test, &image_sub, ids!(img_colour), now + 0.05);
        assert!(emitted.contains(&"colour_picture"), "got: {emitted:?}");
        let now = run_anim(&mut test, now + 0.1);
        test.draw();
        assert!(!image_sub.visible() && !sub_host.visible() && !tools.radio_button(&test.cx, ids!(t_image)).active(&test.cx));

        // 3. Reopen and click From image -> emits ImageToPartDialog and glides closed.
        click_radio(&mut test, &tools, ids!(t_image), now + 0.05);
        let now = run_anim(&mut test, now + 0.1);
        test.draw();
        let emitted = click_radio(&mut test, &image_sub, ids!(img_from_image), now + 0.05);
        assert!(emitted.contains(&"from_image"), "got: {emitted:?}");
        let _ = run_anim(&mut test, now + 0.1);
        test.draw();
        assert!(!image_sub.visible() && !sub_host.visible());
    }

    #[test]
    fn sketch_text_option_activates_text_controls_in_sketch_and_spline_bars() {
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
            s.apply_core(&ShellAction::SetTool(Tool::Sketch));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        crate::tools::sketch::edit(&mut test.cx, |d| {
            SketchToolKind::Text.apply_to_draft(d, None);
            d.text_value = "HELLO".into();
            d.text_size = 18.0;
            d.text_mono = true;
            d.text_font = "Liberation Mono".into();
            d.text_style = "Regular".into();
            d.text_spacing = 1.5;
            d.text_line_height = 1.4;
            d.text_align = 2;
            d.text_kerning = false;
            d.text_uppercase = true;
        });
        test.draw();

        let sk = test.root.widget(&test.cx, ids!(model_ui.context.sketch_bar));
        let tb = test.root.widget(&test.cx, ids!(model_ui.context.text_bar));
        assert!(sk.visible());
        assert_eq!(sk.label(&test.cx, ids!(sk_kind)).text(), "Text");
        assert!(tb.visible(), "Contextual Typography bar shows for Sketch Text");
        assert_eq!(tb.widget(&test.cx, ids!(tx_font_btn.label)).text(), "Liberation Mono");
        assert_eq!(tb.widget(&test.cx, ids!(tx_cut_btn.label)).text(), "Regular");
        assert!(tb.radio_button(&test.cx, ids!(tx_align_right)).active(&test.cx));
        assert!(!tb.radio_button(&test.cx, ids!(tx_kern)).active(&test.cx));
        assert!(tb.radio_button(&test.cx, ids!(tx_caps)).active(&test.cx));

        // Selecting a placed Text spline reveals text_bar alongside spline_bar (hiding Loft/Wall/Lathe/Sweep).
        let txt = SketchText {
            text: "FAB".into(),
            size: 14.0,
            center: [100.0, 100.0],
            style: "Bold".into(),
            weight: 700,
            align: 1,
            kerning: true,
            uppercase: false,
            ..Default::default()
        };
        let pts = txt.bounding_box_points();
        {
            let mut s = test.state.borrow_mut();
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.plate.sketches.push(SketchSpline {
                instance: "sketch1".into(),
                name: "spline1".into(),
                points: pts,
                z: 0.0,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                text: Some(txt),
                plane: None,
                project: None,
            });
        }
        crate::tools::sketch::edit(&mut test.cx, |d| {
            d.selected = vec![("sketch1".into(), "spline1".into())];
            d.fills = vec![("sketch1".into(), "spline1".into())];
        });
        test.draw();

        let sp = test.root.widget(&test.cx, ids!(model_ui.context.spline_bar));
        assert!(sp.visible());
        assert!(tb.visible(), "Contextual Typography bar shows for selected 2D text");
        assert_eq!(sp.label(&test.cx, ids!(spline_count)).text(), "1 text");
        assert!(!sp.widget(&test.cx, ids!(sp_wall_tip)).visible());
        assert!(!sp.widget(&test.cx, ids!(sp_curve_group)).visible());
        assert_eq!(tb.widget(&test.cx, ids!(tx_font_btn.label)).text(), "IBM Plex Sans");
        assert_eq!(tb.widget(&test.cx, ids!(tx_cut_btn.label)).text(), "Bold");
        assert!(tb.radio_button(&test.cx, ids!(tx_align_center)).active(&test.cx));
        assert!(tb.radio_button(&test.cx, ids!(tx_kern)).active(&test.cx));
        assert!(!tb.radio_button(&test.cx, ids!(tx_caps)).active(&test.cx));

        // Entering inline 3D text editing hides spline_bar and keeps text_bar visible with system font filtering working.
        {
            let s = test.state.borrow();
            assert!(crate::tools::sketch::begin_text_edit(
                &mut test.cx,
                &s,
                ("sketch1".into(), "spline1".into()),
                PaneId::PLATE_ZERO,
                false,
            ));
        }
        test.draw();
        assert!(tb.visible(), "Contextual Typography bar stays visible during inline 3D text editing");
        assert!(!sp.visible(), "spline_bar hides during inline 3D text editing");
        let fams = FabStage::filter_fonts("");
        assert!(fams.iter().any(|f| f == "IBM Plex Sans"));
        assert!(fams.len() >= 2, "System + built-in font families listed");
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
    }

    #[test]
    fn extruded_text_shows_bevel_controls_in_context_bar() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        let txt = SketchText { text: "FAB".into(), size: 14.0, center: [100.0, 100.0], ..Default::default() };
        let pts = txt.bounding_box_points();
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.plate.sketches.push(SketchSpline {
                instance: "sketch1".into(),
                name: "spline1".into(),
                points: pts,
                z: 0.0,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                text: Some(txt),
                plane: None,
                project: None,
            });
            s.plate.sketch_solids.push((
                "sketch1".into(),
                "extrude1".into(),
                SketchMake::Extrude {
                    of: "spline1".into(),
                    height: 6.0,
                    top: 0.25,
                    bottom: 0.25,
                    top_chamfer: false,
                    bottom_chamfer: true,
                    taper: [1.0, 1.0],
                    twist: 0.0,
                },
            ));
            s.plate.parts.push(PlatePart {
                element: Some(ElementId(19)),
                object: "sketch1/extrude1".into(),
                script: "sketch1".into(),
                name: "extrude1".into(),
                ..Default::default()
            });
            s.scene_state.select_only(ElementId(19));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw_sized(dvec2(1100.0, 600.0));

        let ex = test.root.widget(&test.cx, ids!(model_ui.context.bevel_bar));
        assert!(ex.visible(), "bevel_bar visible for extruded text");
        assert!(test.root.widget(&test.cx, ids!(model_ui.context.text_bar)).visible(), "text_bar also visible for extruded 3D text");
        assert!(ex.widget(&test.cx, ids!(ex_height_tip)).visible());
        assert!(ex.widget(&test.cx, ids!(ex_bevels_group)).visible(), "Top/Bottom bevel inputs visible for extruded text");
        assert!(ex.widget(&test.cx, ids!(ex_shape_sep)).visible());
        assert!(!ex.widget(&test.cx, ids!(ex_taper_tip)).visible(), "Taper stays hidden for extruded text");
        assert!(!ex.widget(&test.cx, ids!(ex_twist_tip)).visible(), "Twist stays hidden for extruded text");
        assert_eq!(ex.value_input(&test.cx, ids!(ex_top)).label(), "Top bevel");
        assert_eq!(ex.value_input(&test.cx, ids!(ex_bottom)).label(), "Bottom chamfer");
        assert!((ex.value_input(&test.cx, ids!(ex_top)).borrow().unwrap().step - 0.05).abs() < 1e-9);
        assert!((ex.value_input(&test.cx, ids!(ex_top)).borrow().unwrap().precision - 2.0).abs() < 1e-9);
    }

    #[test]
    fn measure_button_lives_in_vertical_toolbar_and_opens_measure_mode_bar() {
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
            s.plate.parts.push(PlatePart {
                element: Some(ElementId(11)),
                object: "box1/box".into(),
                script: "box1".into(),
                name: "box".into(),
                ..Default::default()
            });
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw_sized(dvec2(1100.0, 600.0));

        let rail = test.root.view(&test.cx, ids!(model_ui.left.tools.rail));
        let mbar = test.root.widget(&test.cx, ids!(model_ui.context.measure_bar));
        assert!(!rail.widget(&test.cx, ids!(t_measure)).is_empty(), "Measure lives in the vertical rail");
        assert!(mbar.widget(&test.cx, ids!(t_measure)).is_empty(), "Measure toggle removed from top context bar");
        assert!(!mbar.visible(), "measure_bar is hidden when idle");
        assert!(!rail.radio_button(&test.cx, ids!(t_measure)).active(&test.cx));

        let clip_rect = rail.radio_button(&test.cx, ids!(t_clip)).area().rect(&test.cx);
        let measure_rect = rail.radio_button(&test.cx, ids!(t_measure)).area().rect(&test.cx);
        assert!(clip_rect.pos.y < measure_rect.pos.y, "Measure sits below Clip in the vertical rail: clip={clip_rect:?} measure={measure_rect:?}");

        let click_at = |test: &mut PartTest, pos: Vec2d, time: f64| {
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
                        if let Some(sa) = a.downcast_ref::<ShellAction>() {
                            test.state.borrow_mut().apply_core(sa);
                        }
                    }
                }
            }
        };

        // 1. Clicking Measure in the vertical toolbar activates Tool::Measure(Distance) and shows measure_bar.
        click_at(&mut test, measure_rect.pos + measure_rect.size * 0.5, 1.0);
        test.draw();
        assert_eq!(test.state.borrow().tool, Tool::Measure(MeasureKind::Distance));
        assert!(rail.radio_button(&test.cx, ids!(t_measure)).active(&test.cx));
        assert!(mbar.visible(), "measure_bar opens while Measure is active");
        assert!(mbar.radio_button(&test.cx, ids!(m_dist)).active(&test.cx));

        // 2. Switching mode inside measure_bar updates the active tool.
        let angle_rect = mbar.radio_button(&test.cx, ids!(m_angle)).area().rect(&test.cx);
        click_at(&mut test, angle_rect.pos + angle_rect.size * 0.5, 1.2);
        test.draw();
        assert_eq!(test.state.borrow().tool, Tool::Measure(MeasureKind::Angle));
        assert!(mbar.radio_button(&test.cx, ids!(m_angle)).active(&test.cx));

        // 3. Clicking Measure in the vertical toolbar again exits Measure and hides measure_bar.
        click_at(&mut test, measure_rect.pos + measure_rect.size * 0.5, 1.4);
        test.draw();
        assert_eq!(test.state.borrow().tool, Tool::Select);
        assert!(!rail.radio_button(&test.cx, ids!(t_measure)).active(&test.cx));
        assert!(!mbar.visible(), "measure_bar hides once Measure exits");
    }

    #[test]
    fn pick_filters_live_in_top_tab_toolbar_and_shape_bar_removes_primitive_boolean_and_bevel_buttons() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::merge::cancel_overlap_pick(&mut test.cx);
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.plate.parts.push(PlatePart {
                name: "box".into(),
                object: "plate/box".into(),
                element: Some(ElementId(11)),
                ..Default::default()
            });
            s.scene_state.select_only(ElementId(11));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw_sized(dvec2(1100.0, 600.0));

        // 1. All five pick filter options live in the top tab toolbar (`render_row.modes_row.pick_group`)
        //    and are visible immediately in Design view (even before entering Edit shape mode).
        let pg = test.root.view(&test.cx, ids!(render_row.modes_row.pick_group));
        assert!(pg.visible(), "pick filter group is visible in top tab toolbar");
        for (id, _kind) in PICK_KINDS {
            let btn = pg.radio_button(&test.cx, id);
            assert!(!btn.is_empty(), "top tab toolbar contains pick filter {id:?}");
            assert!(!btn.active(&test.cx), "pick filter {id:?} stays unlit while Edit shape picking is inactive");
        }

        // Clicking Pick edges in the top tab toolbar emits PickAction::Filter(Edge) and enables Shape picking.
        let edge_rect = pg.radio_button(&test.cx, ids!(k_edge)).area().rect(&test.cx);
        let pos = edge_rect.pos + edge_rect.size * 0.5;
        let mut got_filter = None;
        let mut got_gizmo = None;
        for ev in [
            Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 1.0 }),
            Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 1.01 }),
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
                    if let Some(crate::tools::picks::PickAction::Filter(k)) = a.downcast_ref::<crate::tools::picks::PickAction>() {
                        got_filter = Some(*k);
                        test.state.borrow_mut().picks.filter = crate::tools::picks::PickFilter::from_kind(*k);
                    }
                    if let Some(sa @ StageAction::Gizmo(g)) = a.downcast_ref::<StageAction>() {
                        got_gizmo = Some(*g);
                        apply(&mut test.state.borrow_mut(), sa);
                    }
                }
            }
        }
        assert_eq!(got_filter, Some(crate::tools::picks::PickKind::Edge));
        assert_eq!(got_gizmo, Some(GizmoMode::Shape));

        // Verify Face & Feature are unified into one option and buttons progress left-to-right from granular (Vertex) to general (Body / Any).
        assert!(pg.widget(&test.cx, ids!(k_feature)).is_empty(), "Face and Feature are merged into one option");
        let xs: Vec<f64> = [ids!(k_vertex), ids!(k_edge), ids!(k_face), ids!(k_body), ids!(k_any)]
            .iter()
            .map(|id| pg.radio_button(&test.cx, *id).area().rect(&test.cx).pos.x)
            .collect();
        for w in xs.windows(2) {
            assert!(w[0] < w[1], "pick filters must be ordered granular -> general: {xs:?}");
        }

        // 2. Verify shape_bar no longer hosts pick filters, Hole, primitive add/subtract, or fillet/chamfer buttons,
        //    while keeping the remaining direct modify buttons (Mirror, Split, Shell, Offset).
        test.draw_sized(dvec2(1100.0, 600.0));
        let sb = test.root.widget(&test.cx, ids!(model_ui.context.shape_bar));
        assert!(sb.visible(), "shape_bar is visible in Edit shape mode");
        assert!(!sb.widget(&test.cx, ids!(s_print_group)).visible(), "Place on plate & Lay flat hide in Design workflow");
        assert!(!test.root.widget(&test.cx, ids!(render_row.modes_row.create_card.drop_part_tip)).visible(), "Drop to plate hides in Design workflow");
        for removed in [
            ids!(k_any), ids!(k_face), ids!(k_edge), ids!(k_vertex), ids!(k_feature), ids!(k_body),
            ids!(s_hole),
            ids!(s_cut_box), ids!(s_cut_cyl), ids!(s_cut_sphere),
            ids!(s_add_box), ids!(s_add_cyl), ids!(s_add_sphere),
            ids!(s_fillet), ids!(s_chamfer),
        ] {
            assert!(sb.widget(&test.cx, removed).is_empty(), "shape_bar must not contain {removed:?}");
        }
        for (id, expected) in [
            (ids!(s_mirror), "mirror"),
            (ids!(s_split), "split"),
            (ids!(s_shell), "shell"),
            (ids!(s_offset), "offset"),
        ] {
            let btn = sb.radio_button(&test.cx, id);
            assert!(!btn.is_empty(), "shape_bar contains {id:?}");
            let rect = btn.area().rect(&test.cx);
            let pos = rect.pos + rect.size * 0.5;
            let mut cmds = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 1.0 }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 1.01 }),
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
                        if let Some(ShellAction::Command(cmd)) = a.downcast_ref::<ShellAction>() {
                            cmds.push(cmd.clone());
                        } else if let Some(PartAction::Shape { op: ShapeOp::Split, .. }) = a.downcast_ref::<PartAction>() {
                            cmds.push("split".into());
                        }
                    }
                }
            }
            assert_eq!(cmds, vec![expected.to_string()], "shape_bar button {id:?} emits {expected}");
        }

        // 3. Switching to Print workflow reveals Place on plate, Lay flat, and Drop to plate; returning to Design hides them and disarms Lay flat.
        {
            let mut s = test.state.borrow_mut();
            s.apply_core(&ShellAction::SetModeling(false));
            s.ui.lay_flat = true;
        }
        test.draw_sized(dvec2(1100.0, 600.0));
        assert!(sb.widget(&test.cx, ids!(s_print_group)).visible(), "Place on plate & Lay flat show in Print workflow");
        assert!(sb.radio_button(&test.cx, ids!(s_lay_flat)).active(&test.cx));
        assert!(test.root.widget(&test.cx, ids!(render_row.modes_row.create_card.drop_part_tip)).visible(), "Drop to plate shows in Print workflow");

        test.state.borrow_mut().apply_core(&ShellAction::SetModeling(true));
        test.draw_sized(dvec2(1100.0, 600.0));
        assert!(!test.state.borrow().ui.lay_flat, "returning to Design disarms Lay flat");
        assert!(!sb.widget(&test.cx, ids!(s_print_group)).visible(), "Place on plate & Lay flat hide again in Design workflow");
    }

    #[test]
    fn top_bar_pick_modes_reclick_toggle_and_contextual_pick_bar_drive_bevel_commands() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::merge::cancel_overlap_pick(&mut test.cx);
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.plate.parts.push(PlatePart {
                name: "merged".into(),
                object: "merge1/merged_done".into(),
                element: Some(ElementId(21)),
                engine: PartEngine::Exact,
                ..Default::default()
            });
            s.plate.merged_seams.push(MergedSeam {
                object: "merge1/merged_done".into(),
                instance: "merge1".into(),
                param_key: "merge1/merged_seam".into(),
                value: 3.8,
                chamfer: false,
                max: 20.0,
                curves: vec![vec![[0.0, 0.0, 10.0], [10.0, 0.0, 10.0]]],
                curve_normals: vec![vec![[0.0, 0.0, 1.0], [0.0, 0.0, 1.0]]],
                anchor: [5.0, 0.0, 10.0],
                normal: [0.0, 0.0, 1.0],
            });
            s.scene_state.select_only(ElementId(21));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let click_at = |test: &mut PartTest, pos: DVec2| -> Vec<Action> {
            let mut out = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 1.0 }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 1.01 }),
            ] {
                let actions = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !actions.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(actions);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    out.extend(follow);
                }
            }
            out
        };
        let apply_follow = |test: &mut PartTest, follow: &[Action]| {
            let mut s = test.state.borrow_mut();
            for a in follow {
                match a.downcast_ref::<crate::tools::picks::PickAction>() {
                    Some(crate::tools::picks::PickAction::Filter(k)) => {
                        s.picks.filter = crate::tools::picks::PickFilter::from_kind(*k);
                    }
                    Some(crate::tools::picks::PickAction::ToggleFilter(k)) => {
                        s.picks.filter = s.picks.filter.toggle_kind(*k);
                    }
                    _ => {}
                }
                if let Some(sa) = a.downcast_ref::<StageAction>() {
                    apply(&mut s, sa);
                }
            }
        };

        // 1. Clicking k_any from default GizmoMode::Off activates GizmoMode::Shape + PickFilter::ANY.
        test.draw_sized(dvec2(1200.0, 700.0));
        let pg = test.root.view(&test.cx, ids!(render_row.modes_row.pick_group));
        assert!(!pg.radio_button(&test.cx, ids!(k_any)).active(&test.cx));
        let any_pos = pg.radio_button(&test.cx, ids!(k_any)).area().rect(&test.cx).center();
        let follow = click_at(&mut test, any_pos);
        apply_follow(&mut test, &follow);
        assert_eq!(test.state.borrow().ui.gizmo, GizmoMode::Shape);
        assert_eq!(test.state.borrow().picks.filter, crate::tools::picks::PickFilter::ANY);

        // 2. Switch to k_edge -> leave Shape mode -> re-clicking k_edge STILL re-enters Shape + Edge!
        test.draw_sized(dvec2(1200.0, 700.0));
        let edge_pos = pg.radio_button(&test.cx, ids!(k_edge)).area().rect(&test.cx).center();
        let follow = click_at(&mut test, edge_pos);
        apply_follow(&mut test, &follow);
        assert_eq!(test.state.borrow().picks.filter, crate::tools::picks::PickFilter::EDGE_ONLY);
        test.draw_sized(dvec2(1200.0, 700.0));
        assert!(pg.radio_button(&test.cx, ids!(k_edge)).active(&test.cx));

        test.state.borrow_mut().ui.gizmo = GizmoMode::Move;
        test.draw_sized(dvec2(1200.0, 700.0));
        assert!(!pg.radio_button(&test.cx, ids!(k_edge)).active(&test.cx), "k_edge unlights when leaving Shape mode");
        let follow = click_at(&mut test, edge_pos);
        apply_follow(&mut test, &follow);
        assert_eq!(test.state.borrow().ui.gizmo, GizmoMode::Shape, "re-clicking k_edge re-enters Shape mode");
        assert_eq!(test.state.borrow().picks.filter, crate::tools::picks::PickFilter::EDGE_ONLY);

        // 3. Picking an edge shows contextual pick_bar (Round / Chamfer / Clear) and yields seam_bar.
        {
            let mut s = test.state.borrow_mut();
            s.picks.rev += 1;
            s.picks.list = std::sync::Arc::new(vec![crate::tools::picks::PickView {
                id: "p1".into(),
                kind: "edge".into(),
                label: "op2.bottom, op2.side(0)".into(),
                object: "merge1/merged_done".into(),
                at: None,
                bounds: None,
                outline: std::sync::Arc::default(),
                surface: None,
                tint: Vec::new(),
            }]);
        }
        test.draw_sized(dvec2(1200.0, 700.0));
        let pkb = test.root.widget(&test.cx, ids!(model_ui.context.pick_bar));
        let sb = test.root.widget(&test.cx, ids!(model_ui.context.seam_bar));
        assert!(pkb.visible(), "pick_bar appears when an edge is selected");
        assert!(!sb.visible(), "seam_bar yields while pick_bar shows edge actions");
        assert!(pkb.widget(&test.cx, ids!(pk_round_tip)).visible());
        assert!(pkb.widget(&test.cx, ids!(pk_chamfer_tip)).visible());
        assert!(!pkb.widget(&test.cx, ids!(pk_pull_tip)).visible());

        let round_pos = pkb.button(&test.cx, ids!(pk_round)).area().rect(&test.cx).center();
        let follow = click_at(&mut test, round_pos);
        assert!(follow.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::Command(c)) if c == "round")));

        let clear_pos = pkb.button(&test.cx, ids!(pk_clear)).area().rect(&test.cx).center();
        let follow = click_at(&mut test, clear_pos);
        assert!(follow.iter().any(|a| matches!(a.downcast_ref::<crate::tools::picks::PickAction>(), Some(crate::tools::picks::PickAction::Clear))));

        // 4. Active Round command switches pick_bar to live ValueInput + Round/Chamfer mode toggle + Done.
        {
            let mut s = test.state.borrow_mut();
            s.params.command = Some(crate::params::CommandView {
                object: "merge1/merged_done".into(),
                says: "rounds 1 edge".into(),
                rev: 1,
                passive: false,
                prefer_chamfer: false,
                bevel_style: crate::params::BevelStyle::Round,
                can_bevel_modes: false,
                bevel_tension: 0.50,
                param: crate::params::ParamView {
                    key: "merge1/@round".into(),
                    label: "Round".into(),
                    kind: crate::params::ParamKind::Radius,
                    unit: "mm".into(),
                    value: crate::params::ParamValue::Num(2.0),
                    min: 0.1,
                    max: 50.0,
                    step: 0.1,
                    ..Default::default()
                },
            });
        }
        test.draw_sized(dvec2(1200.0, 700.0));
        assert!(pkb.visible());
        assert!(pkb.widget(&test.cx, ids!(pk_val_tip)).visible());
        assert!(pkb.widget(&test.cx, ids!(pk_style_group)).visible());
        assert!(pkb.widget(&test.cx, ids!(pk_done_tip)).visible());

        let ch_pos = pkb.radio_button(&test.cx, ids!(pk_mode_chamfer)).area().rect(&test.cx).center();
        let follow = click_at(&mut test, ch_pos);
        assert!(follow.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::Command(c)) if c == "chamfer")));

        let done_pos = pkb.button(&test.cx, ids!(pk_done)).area().rect(&test.cx).center();
        let follow = click_at(&mut test, done_pos);
        assert!(follow.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::Command(c)) if c == "cancel command")));

        // 5. Switching to k_vertex enables Vertex mode and shows Round / Chamfer on a vertex pick.
        test.state.borrow_mut().params.command = None;
        test.draw_sized(dvec2(1200.0, 700.0));
        let vertex_pos = pg.radio_button(&test.cx, ids!(k_vertex)).area().rect(&test.cx).center();
        let follow = click_at(&mut test, vertex_pos);
        apply_follow(&mut test, &follow);
        assert_eq!(test.state.borrow().ui.gizmo, GizmoMode::Shape);
        assert_eq!(test.state.borrow().picks.filter, crate::tools::picks::PickFilter::VERTEX_ONLY);
        {
            let mut s = test.state.borrow_mut();
            s.picks.rev += 1;
            s.picks.list = std::sync::Arc::new(vec![crate::tools::picks::PickView {
                id: "p2".into(),
                kind: "vertex".into(),
                label: "block.front, block.right, block.top".into(),
                object: "merge1/merged_done".into(),
                at: Some(([10.0, 10.0, 10.0], [0.577, 0.577, 0.577])),
                bounds: None,
                outline: std::sync::Arc::default(),
                surface: None,
                tint: Vec::new(),
            }]);
        }
        test.draw_sized(dvec2(1200.0, 700.0));
        assert!(pg.radio_button(&test.cx, ids!(k_vertex)).active(&test.cx));
        assert!(pkb.visible(), "pick_bar appears when a vertex is selected");
        assert!(pkb.widget(&test.cx, ids!(pk_round_tip)).visible(), "Round is offered for vertex picks");
        assert!(pkb.widget(&test.cx, ids!(pk_chamfer_tip)).visible(), "Chamfer is offered for vertex picks");
        assert!(!pkb.widget(&test.cx, ids!(pk_pull_tip)).visible(), "Pull is hidden for vertex picks");

        // 6. Shift-clicking k_edge and k_face combines multiple selection modes simultaneously,
        //    lights all active buttons, never drops to zero modes, and plain-clicking narrows or exits.
        let shift_click_at = |test: &mut PartTest, pos: DVec2| -> Vec<Action> {
            let mut out = Vec::new();
            let mods = KeyModifiers { shift: true, ..Default::default() };
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: mods, handled: Default::default(), time: 2.0 }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: mods, time: 2.01 }),
            ] {
                let actions = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !actions.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(actions);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    out.extend(follow);
                }
            }
            out
        };
        let face_pos = pg.radio_button(&test.cx, ids!(k_face)).area().rect(&test.cx).center();
        let follow = shift_click_at(&mut test, edge_pos);
        apply_follow(&mut test, &follow);
        assert_eq!(test.state.borrow().picks.filter.worker_name(), "vertex+edge");
        test.draw_sized(dvec2(1200.0, 700.0));
        assert!(pg.radio_button(&test.cx, ids!(k_vertex)).active(&test.cx));
        assert!(pg.radio_button(&test.cx, ids!(k_edge)).active(&test.cx));
        assert!(!pg.radio_button(&test.cx, ids!(k_face)).active(&test.cx));

        let follow = shift_click_at(&mut test, face_pos);
        apply_follow(&mut test, &follow);
        test.draw_sized(dvec2(1200.0, 700.0));
        assert!(pg.radio_button(&test.cx, ids!(k_vertex)).active(&test.cx));
        assert!(pg.radio_button(&test.cx, ids!(k_edge)).active(&test.cx));
        assert!(pg.radio_button(&test.cx, ids!(k_face)).active(&test.cx));
        assert!(!pg.radio_button(&test.cx, ids!(k_any)).active(&test.cx));

        // Shift-clicking k_edge off leaves Vertex + Face.
        let follow = shift_click_at(&mut test, edge_pos);
        apply_follow(&mut test, &follow);
        assert_eq!(test.state.borrow().picks.filter.worker_name(), "vertex+face");
        test.draw_sized(dvec2(1200.0, 700.0));
        assert!(pg.radio_button(&test.cx, ids!(k_vertex)).active(&test.cx));
        assert!(!pg.radio_button(&test.cx, ids!(k_edge)).active(&test.cx));
        assert!(pg.radio_button(&test.cx, ids!(k_face)).active(&test.cx));

        // Plain-clicking k_vertex from a multi-mode combo narrows to Vertex-only (staying in Shape mode).
        let follow = click_at(&mut test, vertex_pos);
        apply_follow(&mut test, &follow);
        assert_eq!(test.state.borrow().ui.gizmo, GizmoMode::Shape);
        assert_eq!(test.state.borrow().picks.filter, crate::tools::picks::PickFilter::VERTEX_ONLY);

        // Shift-clicking the sole remaining mode keeps it active (never leaves 0 modes).
        let follow = shift_click_at(&mut test, vertex_pos);
        apply_follow(&mut test, &follow);
        assert_eq!(test.state.borrow().ui.gizmo, GizmoMode::Shape);
        assert_eq!(test.state.borrow().picks.filter, crate::tools::picks::PickFilter::VERTEX_ONLY);

        // 7. Plain-clicking sole active k_vertex in Shape mode toggles cleanly back to GizmoMode::Off.
        let follow = click_at(&mut test, vertex_pos);
        apply_follow(&mut test, &follow);
        assert_eq!(test.state.borrow().ui.gizmo, GizmoMode::Off, "re-clicking active pick filter exits Shape mode");
    }

    #[test]
    fn bidirectional_edge_bevel_yields_extrusion_bevel_bar_and_toggles_style_in_pick_bar() {
        use crate::ui::shell::tests::PartTest;
        use crate::model::ElementId;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::merge::cancel_overlap_pick(&mut test.cx);
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.plate.parts.push(crate::api::PlatePart {
                element: Some(ElementId(0)),
                object: "sketch1/extrude1_done".into(),
                script: "sketch1".into(),
                name: "extrude1".into(),
                printed: true,
                ..Default::default()
            });
            s.plate.sketch_solids.push((
                "sketch1".into(),
                "extrude1".into(),
                crate::api::SketchMake::Extrude {
                    of: "spline1".into(),
                    height: 60.0,
                    top: 5.0,
                    bottom: 0.0,
                    top_chamfer: false,
                    bottom_chamfer: false,
                    taper: [1.0, 1.0],
                    twist: 0.0,
                },
            ));
            s.scene_state.select_only(ElementId(0));
            s.tool = Tool::Select;
            s.ui.gizmo = GizmoMode::Shape;
            s.picks.filter = crate::tools::picks::PickFilter::EDGE_ONLY;
            s.picks.list = std::sync::Arc::new(vec![crate::tools::picks::PickView {
                id: "p1".into(),
                kind: "edge".into(),
                label: "extrude1_body.side(0), extrude1_body.side(1)".into(),
                object: "sketch1/extrude1_done".into(),
                at: Some(([140.0, 30.0, -100.0], [1.0, 0.0, 0.0])),
                bounds: None,
                outline: std::sync::Arc::default(),
                surface: None,
                tint: Vec::new(),
            }]);
            s.params.command = Some(crate::params::CommandView {
                object: "sketch1/extrude1_done".into(),
                says: "rounds 1 edge".into(),
                rev: 1,
                passive: true,
                prefer_chamfer: false,
                bevel_style: crate::params::BevelStyle::Round,
                can_bevel_modes: true,
                bevel_tension: 0.50,
                param: crate::params::ParamView {
                    key: "sketch1/@round".into(),
                    label: "Edge bevel".into(),
                    kind: crate::params::ParamKind::Radius,
                    unit: "mm".into(),
                    value: crate::params::ParamValue::Num(3.0),
                    min: -50.0,
                    max: 50.0,
                    step: 0.1,
                    ..Default::default()
                },
            });
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let click_at = |test: &mut PartTest, pos: DVec2| -> Vec<Action> {
            let mut out = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 1.0 }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 1.01 }),
            ] {
                let actions = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !actions.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(actions);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    out.extend(follow);
                }
            }
            out
        };
        test.draw_sized(dvec2(1200.0, 700.0));
        let pkb = test.root.widget(&test.cx, ids!(model_ui.context.pick_bar));
        let bb = test.root.widget(&test.cx, ids!(model_ui.context.bevel_bar));
        assert!(pkb.visible(), "pick_bar must show for active bidirectional Edge bevel");
        assert!(!bb.visible(), "whole-solid bevel_bar must yield while picking/beveling edges");
        assert!(pkb.widget(&test.cx, ids!(pk_val_tip)).visible());
        assert!(pkb.widget(&test.cx, ids!(pk_style_group)).visible());
        assert!(pkb.radio_button(&test.cx, ids!(pk_mode_round)).active(&test.cx));
        assert!(!pkb.radio_button(&test.cx, ids!(pk_mode_chamfer)).active(&test.cx));

        // Clicking Chamfer emits "chamfer" even while active bevel is positive Fillet.
        let ch_pos = pkb.radio_button(&test.cx, ids!(pk_mode_chamfer)).area().rect(&test.cx).center();
        let follow = click_at(&mut test, ch_pos);
        assert!(follow.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::Command(c)) if c == "chamfer")));

        // Negative signed value switches active toggle to Chamfer and exposes Round click.
        test.state.borrow_mut().params.command.as_mut().unwrap().param.value = crate::params::ParamValue::Num(-2.5);
        test.draw_sized(dvec2(1200.0, 700.0));
        assert!(pkb.radio_button(&test.cx, ids!(pk_mode_chamfer)).active(&test.cx));
        let rd_pos = pkb.radio_button(&test.cx, ids!(pk_mode_round)).area().rect(&test.cx).center();
        let follow = click_at(&mut test, rd_pos);
        assert!(follow.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::Command(c)) if c == "round")));

        // Exact edge bevel exposes Chordal / G2 / G3 tabs, and selecting G2 reveals Tension control.
        assert!(pkb.widget(&test.cx, ids!(pk_mode_chordal_tip)).visible());
        assert!(pkb.widget(&test.cx, ids!(pk_mode_g2_tip)).visible());
        assert!(pkb.widget(&test.cx, ids!(pk_mode_g3_tip)).visible());
        assert!(!pkb.widget(&test.cx, ids!(pk_tension_tip)).visible(), "Tension is hidden in Round/Chamfer mode");
        let g2_pos = pkb.radio_button(&test.cx, ids!(pk_mode_g2)).area().rect(&test.cx).center();
        let follow = click_at(&mut test, g2_pos);
        assert!(follow.iter().any(|a| matches!(
            a.downcast_ref::<crate::params::ParamAction>(),
            Some(crate::params::ParamAction::SetBevelStyle(crate::params::BevelStyle::G2))
        )));
        {
            let mut s = test.state.borrow_mut();
            let cmd = s.params.command.as_mut().unwrap();
            cmd.param.value = crate::params::ParamValue::Num(3.0);
            cmd.bevel_style = crate::params::BevelStyle::G2;
            cmd.bevel_tension = 0.75;
        }
        test.draw_sized(dvec2(1200.0, 700.0));
        assert!(pkb.radio_button(&test.cx, ids!(pk_mode_g2)).active(&test.cx));
        assert!(pkb.widget(&test.cx, ids!(pk_tension_tip)).visible(), "Tension appears in G2 mode");
    }

    #[test]
    fn overlapping_objects_show_contextual_compose_options_and_pick_target_flow() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::merge::cancel_overlap_pick(&mut test.cx);

        let el_tool = ElementId(20);
        let el_a = ElementId(21);
        let el_b = ElementId(22);
        let el_far = ElementId(23);
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.plate.parts.extend([
                PlatePart {
                    name: "cylinder".into(),
                    object: "plate/tool".into(),
                    element: Some(el_tool),
                    min_mm: [0.0, 0.0, 0.0],
                    max_mm: [20.0, 20.0, 20.0],
                    ..Default::default()
                },
                PlatePart {
                    name: "box_a".into(),
                    object: "plate/target_a".into(),
                    element: Some(el_a),
                    min_mm: [-15.0, 0.0, 0.0],
                    max_mm: [5.0, 20.0, 20.0],
                    ..Default::default()
                },
                PlatePart {
                    name: "box_b".into(),
                    object: "plate/target_b".into(),
                    element: Some(el_b),
                    min_mm: [15.0, 0.0, 0.0],
                    max_mm: [35.0, 20.0, 20.0],
                    ..Default::default()
                },
                PlatePart {
                    name: "far_box".into(),
                    object: "plate/far".into(),
                    element: Some(el_far),
                    min_mm: [100.0, 100.0, 0.0],
                    max_mm: [120.0, 120.0, 20.0],
                    ..Default::default()
                },
            ]);
            s.scene_state.select_only(el_far);
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;

        let click_btn = |test: &mut PartTest, rect: Rect| -> Vec<PartAction> {
            let pos = rect.pos + rect.size * 0.5;
            let mut out = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 1.0 }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 1.01 }),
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
                            out.push(pa.clone());
                        }
                    }
                }
            }
            out
        };

        // 1. Non-overlapping object selected: overlap bar stays hidden.
        test.draw_sized(dvec2(1100.0, 600.0));
        let mb = test.root.widget(&test.cx, ids!(model_ui.context.merge_bar));
        assert!(!mb.visible(), "overlap bar hidden when selected object overlaps nothing");

        // 2. Single object overlapping 2 others selected: Combine / Subtract / Intersect appear contextually.
        test.state.borrow_mut().scene_state.select_only(el_tool);
        test.draw_sized(dvec2(1100.0, 600.0));
        assert!(mb.visible(), "overlap bar appears when selected object overlaps others");
        assert_eq!(mb.label(&test.cx, ids!(merge_count)).text(), "2 overlapping");
        assert!(mb.widget(&test.cx, ids!(merge_combine_tip)).visible());
        assert!(mb.widget(&test.cx, ids!(merge_subtract_tip)).visible());
        assert!(mb.widget(&test.cx, ids!(merge_intersect_tip)).visible());
        assert!(!mb.widget(&test.cx, ids!(merge_cancel_tip)).visible());

        // 3. Clicking Subtract enters target-pick mode keeping all 3 options visible with Subtract active (blue pill).
        let sub_rect = mb.radio_button(&test.cx, ids!(merge_subtract)).area().rect(&test.cx);
        let immediate = click_btn(&mut test, sub_rect);
        assert!(immediate.is_empty(), "single-selected Subtract waits for user to pick target object");
        let pick = crate::tools::merge::active_overlap_pick().expect("OverlapPick is active");
        assert_eq!(pick.op, ComposeOp::Subtract);
        assert_eq!(pick.candidates, vec!["plate/target_a".to_string(), "plate/target_b".to_string()]);
        assert!(crate::tools::merge::handle_busy(), "merge tool claims viewport while picking target");

        test.draw_sized(dvec2(1100.0, 600.0));
        assert!(mb.widget(&test.cx, ids!(merge_cancel_tip)).visible());
        assert!(mb.widget(&test.cx, ids!(merge_combine_tip)).visible());
        assert!(mb.widget(&test.cx, ids!(merge_subtract_tip)).visible());
        assert!(mb.widget(&test.cx, ids!(merge_intersect_tip)).visible());
        assert!(mb.radio_button(&test.cx, ids!(merge_subtract)).active(&test.cx));
        assert!(!mb.radio_button(&test.cx, ids!(merge_combine)).active(&test.cx));
        assert_eq!(mb.label(&test.cx, ids!(merge_count)).text(), "Click target");

        // 4. Clicking target_b in the viewport subtracts selected `tool` FROM clicked `target_b` (`[target_b, tool]`).
        let hit_b = crate::model::RayHit {
            element: el_b,
            batch: 0,
            triangle: 0,
            t: 0.1,
            point: vec3(0.025, 0.010, 0.010),
            normal: vec3(0.0, 0.0, 1.0),
            bary: [0.0, 0.0],
        };
        let input_down = crate::api::ViewportInput {
            kind: crate::api::ViewportInputKind::PointerDown {
                button: crate::api::PointerButton::Primary,
                pos: dvec2(300.0, 300.0),
                mods: KeyModifiers::default(),
                tap_count: 1,
            },
            rect: Rect { pos: dvec2(0.0, 0.0), size: dvec2(1100.0, 600.0) },
            hit: Some(hit_b),
        };
        let mut emitted = Vec::new();
        {
            let s = test.state.borrow();
            let acts = test.cx.capture_actions(|cx| {
                let resp = crate::tools::merge::handle(cx, &input_down, &s, PaneId(0));
                assert!(resp.is_some(), "target click is consumed");
            });
            for a in &acts {
                if let Some(pa) = a.downcast_ref::<PartAction>() {
                    emitted.push(pa.clone());
                }
            }
        }
        assert_eq!(
            emitted,
            vec![PartAction::Compose {
                op: ComposeOp::Subtract,
                objects: vec!["plate/target_b".into(), "plate/tool".into()],
            }]
        );
        assert!(crate::tools::merge::active_overlap_pick().is_none(), "pick mode exits after choosing target");

        // 5. Clicking Combine, cycling with B, then Cancel cleanly updates active button and cancels target-pick mode.
        test.draw_sized(dvec2(1100.0, 600.0));
        let comb_rect = mb.radio_button(&test.cx, ids!(merge_combine)).area().rect(&test.cx);
        click_btn(&mut test, comb_rect);
        assert!(crate::tools::merge::active_overlap_pick().is_some());
        test.draw_sized(dvec2(1100.0, 600.0));
        assert!(mb.radio_button(&test.cx, ids!(merge_combine)).active(&test.cx));
        {
            let s = test.state.borrow();
            assert!(crate::tools::merge::cycle_bool_mode(&mut test.cx, &s));
        }
        test.draw_sized(dvec2(1100.0, 600.0));
        assert!(mb.radio_button(&test.cx, ids!(merge_subtract)).active(&test.cx));
        let cancel_rect = mb.button(&test.cx, ids!(merge_cancel)).area().rect(&test.cx);
        click_btn(&mut test, cancel_rect);
        assert!(crate::tools::merge::active_overlap_pick().is_none());

        // 6. Multi-selected overlapping objects: Combine applies directly; Subtract asks which object to keep.
        {
            let mut s = test.state.borrow_mut();
            s.scene_state.select_only(el_tool);
            s.scene_state.select_add(el_a);
        }
        test.draw_sized(dvec2(1100.0, 600.0));
        assert_eq!(mb.label(&test.cx, ids!(merge_count)).text(), "2 overlapping objects");
        let comb_rect2 = mb.radio_button(&test.cx, ids!(merge_combine)).area().rect(&test.cx);
        let comb_out = click_btn(&mut test, comb_rect2);
        assert!(
            matches!(comb_out.as_slice(), [PartAction::Compose { op: ComposeOp::Combine, objects }] if objects.len() == 2),
            "multi-selected Combine applies immediately: {comb_out:?}"
        );
        let sub_rect2 = mb.radio_button(&test.cx, ids!(merge_subtract)).area().rect(&test.cx);
        assert!(click_btn(&mut test, sub_rect2).is_empty());
        let pick2 = crate::tools::merge::active_overlap_pick().expect("multi-selected Subtract enters pick-object-to-keep");
        assert!(pick2.pick_from_selected);
        crate::tools::merge::cancel_overlap_pick(&mut test.cx);
    }

    #[test]
    fn view_options_hosts_matcap_selection_section() {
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
        {
            let mut st = test.root.borrow_mut::<FabStage>().unwrap();
            st.bound = true;
            st.options_open = true;
        }
        test.draw_sized(dvec2(1100.0, 720.0));

        let card = test.root.view(&test.cx, ids!(view_flyout.options_card));
        assert!(test.root.view(&test.cx, ids!(view_flyout)).visible(), "View options flyout is open");
        let btn_rect = test.root.widget(&test.cx, ids!(render_row.view_options)).area().rect(&test.cx);
        let card_rect = card.area().rect(&test.cx);
        assert!(
            ((card_rect.pos.x + card_rect.size.x) - (btn_rect.pos.x + btn_rect.size.x)).abs() <= 1.0,
            "View options flyout right edge must align with View options button: card={card_rect:?} btn={btn_rect:?}"
        );
        let sec_display = card.widget(&test.cx, ids!(sec_display));
        let sec_matcap = card.widget(&test.cx, ids!(sec_matcap));
        let sec_slice = card.widget(&test.cx, ids!(sec_slice));
        assert!(card.widget(&test.cx, ids!(sec_camera)).is_empty(), "Camera options are merged into Display & camera");
        assert!(sec_display.as_prop_section().is_open(&test.cx), "Display & camera section starts open");
        assert!(!sec_display.view(&test.cx, ids!(display_grid)).radio_button(&test.cx, ids!(o_xray)).is_empty(), "Display options live in merged section");
        assert!(!sec_display.view(&test.cx, ids!(display_grid)).radio_button(&test.cx, ids!(o_ortho)).is_empty(), "Camera options live in merged section");
        assert!(!sec_matcap.as_prop_section().is_open(&test.cx), "Matcap section starts folded");
        assert!(!sec_slice.visible(), "Slice section is hidden outside Slice mode");
        assert!(sec_matcap.area().rect(&test.cx).size.y <= 26.0, "folded Matcap section has zero first-frame flash");
        assert!(card.radio_button(&test.cx, ids!(o_mc_off)).active(&test.cx), "Off swatch active by default");
        assert!(!card.button(&test.cx, ids!(o_mc_load)).is_empty(), "Load matcap button exists");

        // Helper to click a rect and deliver resulting widget actions back into FabStage.
        let mut click_t = 1.0;
        let click_rect = |test: &mut PartTest, rect: Rect, t: &mut f64| -> Vec<String> {
            let pos = rect.pos + rect.size * 0.5;
            let mut out = Vec::new();
            *t += 0.05;
            let down = Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: *t });
            let up = Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: *t + 0.01 });
            let mut claimed = Area::Empty;
            for ev in [&down, &up] {
                if let Event::MouseDown(e) = ev {
                    test.cx.fingers.first_mouse_button = Some((e.button, e.window_id));
                }
                let actions = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if let Event::MouseDown(e) = ev {
                    claimed = e.handled.get();
                } else if matches!(ev, Event::MouseUp(_)) {
                    down.unhandle(&mut test.cx, &claimed);
                    test.cx.fingers.first_mouse_button = None;
                }
                if !actions.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(actions);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    for a in &follow {
                        if let Some(sa) = a.downcast_ref::<ShellAction>() {
                            match sa {
                                ShellAction::SetMatcap(m) => {
                                    out.push(format!("matcap:{}", m.key()));
                                    test.state.borrow_mut().apply_core(sa);
                                }
                                ShellAction::LoadMatcapDialog => out.push("load_matcap".into()),
                                _ => {}
                            }
                        }
                    }
                }
            }
            out
        };
        let settle = |test: &mut PartTest, t: &mut f64| {
            let sz = dvec2(1100.0, 720.0);
            test.draw_sized(sz);
            for step in 0..30 {
                *t += 0.02;
                let set: std::collections::HashSet<NextFrame> = (0..=test.cx.next_frame_id()).map(NextFrame).collect();
                let nf = Event::NextFrame(NextFrameEvent { set, time: *t, frame: step as u64 });
                test.root.handle_event(&mut test.cx, &nf, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                test.draw_incremental(sz);
            }
            test.draw_sized(sz);
        };

        // Clicking Matcap header expands Matcap and accordion-collapses Display & camera.
        let mc_hdr = sec_matcap.as_prop_section().header().widget(&test.cx, ids!(hdr)).area().rect(&test.cx);
        let _ = click_rect(&mut test, mc_hdr, &mut click_t);
        settle(&mut test, &mut click_t);
        assert!(sec_matcap.as_prop_section().is_open(&test.cx), "Matcap section opened");
        assert!(!sec_display.as_prop_section().is_open(&test.cx), "Display & camera section folded by accordion");

        let ceramic_rect = card.radio_button(&test.cx, ids!(o_mc_ceramic)).area().rect(&test.cx);
        assert_eq!(click_rect(&mut test, ceramic_rect, &mut click_t), vec!["matcap:ceramic"]);
        test.draw_sized(dvec2(1100.0, 720.0));
        assert_eq!(test.state.borrow().view.matcap, Matcap::Ceramic);
        assert_eq!(test.state.borrow().view.shading, Shading::Realtime, "picking a matcap keeps Realtime shading intact");
        assert!(card.radio_button(&test.cx, ids!(o_mc_ceramic)).active(&test.cx));

        // Clicking the active matcap toggles back to Off.
        assert_eq!(click_rect(&mut test, ceramic_rect, &mut click_t), vec!["matcap:off"]);
        test.draw_sized(dvec2(1100.0, 720.0));
        assert_eq!(test.state.borrow().view.matcap, Matcap::Off);

        // Clicking Zebra selects Zebra stripes.
        let zebra_rect = card.radio_button(&test.cx, ids!(o_mc_zebra)).area().rect(&test.cx);
        assert_eq!(click_rect(&mut test, zebra_rect, &mut click_t), vec!["matcap:zebra"]);

        // Clicking Custom when no image is loaded triggers LoadMatcapDialog.
        let custom_rect = card.radio_button(&test.cx, ids!(o_mc_custom)).area().rect(&test.cx);
        assert_eq!(click_rect(&mut test, custom_rect, &mut click_t), vec!["load_matcap"]);

        // Clicking Load image… inside Matcap triggers LoadMatcapDialog without folding Matcap.
        let load_rect = card.button(&test.cx, ids!(o_mc_load)).area().rect(&test.cx);
        assert_eq!(click_rect(&mut test, load_rect, &mut click_t), vec!["load_matcap"]);
        assert!(sec_matcap.as_prop_section().is_open(&test.cx), "clicking Load… keeps Matcap section open");

        // Clicking the open Matcap header collapses it cleanly.
        let mc_hdr2 = sec_matcap.as_prop_section().header().widget(&test.cx, ids!(hdr)).area().rect(&test.cx);
        let _ = click_rect(&mut test, mc_hdr2, &mut click_t);
        settle(&mut test, &mut click_t);
        assert!(!sec_matcap.as_prop_section().is_open(&test.cx), "clicking open Matcap header folds it");
    }

    #[test]
    fn selecting_subobject_of_composed_object_shows_composition_mode_bar() {
        use crate::ui::code::FeatureRow;
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());

        let make_rows = |parent_op: &str, op2_role: &'static str| -> Vec<FeatureRow> {
            vec![
                FeatureRow {
                    id: "merged_done".into(),
                    op: "brepplace".into(),
                    object: "merge1/merged_done".into(),
                    depth: 0,
                    editable: true,
                    root: true,
                    children: 1,
                    ..Default::default()
                },
                FeatureRow {
                    id: "merged_body".into(),
                    op: parent_op.into(),
                    object: "merge1/merged_body".into(),
                    depth: 1,
                    parent: Some("merged_done".into()),
                    editable: true,
                    children: 2,
                    ..Default::default()
                },
                FeatureRow {
                    id: "op1".into(),
                    op: "brepplace".into(),
                    object: "merge1/op1".into(),
                    depth: 2,
                    parent: Some("merged_body".into()),
                    role: "",
                    editable: true,
                    ..Default::default()
                },
                FeatureRow {
                    id: "op2".into(),
                    op: "brepplace".into(),
                    object: "merge1/op2".into(),
                    depth: 2,
                    parent: Some("merged_body".into()),
                    role: op2_role,
                    editable: true,
                    can_role: !op2_role.is_empty(),
                    children: 1,
                    ..Default::default()
                },
                FeatureRow {
                    id: "op2_inner".into(),
                    op: "brepcylinder".into(),
                    object: "merge1/op2_inner".into(),
                    depth: 3,
                    parent: Some("op2".into()),
                    editable: true,
                    ..Default::default()
                },
            ]
        };

        let el = crate::model::ElementId(1);
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.plate.parts.push(PlatePart {
                object: "merge1/merged".into(),
                element: Some(el),
                ..Default::default()
            });
            s.plate.merged_seams.push(MergedSeam {
                object: "merge1/merged".into(),
                instance: "merge1".into(),
                param_key: "merge1/merged_seam".into(),
                value: 0.0,
                chamfer: false,
                max: 10.0,
                curves: Vec::new(),
                curve_normals: Vec::new(),
                anchor: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
            });
            s.scene_state.selection.set.insert(el);
            s.scene_state.selection.active = Some(el);
            s.source.instance = "merge1".into();
            s.source.install_features(make_rows("brepunion", "+"));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;

        let click_compose = |test: &mut PartTest, rect: Rect| -> Vec<(String, String, &'static str)> {
            let pos = rect.pos + rect.size * 0.5;
            let mut out = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 1.0 }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 1.01 }),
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
                        if let Some(PartAction::SetComposeRole { instance, id, role }) = a.downcast_ref::<PartAction>() {
                            out.push((instance.clone(), id.clone(), *role));
                        }
                    }
                }
            }
            out
        };

        // 1. Whole merged object selected (no subobject focused): seam_bar visible, compose_bar hidden.
        test.draw_sized(dvec2(1100.0, 720.0));
        let cb = test.root.widget(&test.cx, ids!(model_ui.context.compose_bar));
        let sb = test.root.widget(&test.cx, ids!(model_ui.context.seam_bar));
        assert!(!cb.visible(), "compose_bar hidden when whole object is selected");
        assert!(sb.visible(), "seam_bar visible when whole merged object is selected");

        // 2. Focus subobject op2: compose_bar shows with Combine active and hides seam_bar.
        test.state.borrow_mut().params.focus = Some("merge1/op2".into());
        test.draw_sized(dvec2(1100.0, 720.0));
        assert!(cb.visible(), "compose_bar visible when subobject op2 is focused");
        assert!(!sb.visible(), "seam_bar yields while subobject compose_bar is shown");
        assert_eq!(cb.label(&test.cx, ids!(compose_label)).text(), "op2");
        assert!(cb.radio_button(&test.cx, ids!(cm_combine)).active(&test.cx));
        assert!(!cb.radio_button(&test.cx, ids!(cm_subtract)).active(&test.cx));
        assert!(!cb.radio_button(&test.cx, ids!(cm_intersect)).active(&test.cx));
        assert!(cb.widget(&test.cx, ids!(cm_intersect_tip)).visible());
        assert!(!cb.widget(&test.cx, ids!(cm_swap_tip)).visible(), "Swap hidden in union mode");

        // Clicking Subtract and Intersect emit PartAction::SetComposeRole for merge1/op2.
        let sub_rect = cb.radio_button(&test.cx, ids!(cm_subtract)).area().rect(&test.cx);
        assert_eq!(click_compose(&mut test, sub_rect), vec![("merge1".into(), "op2".into(), "-")]);
        let int_rect = cb.radio_button(&test.cx, ids!(cm_intersect)).area().rect(&test.cx);
        assert_eq!(click_compose(&mut test, int_rect), vec![("merge1".into(), "op2".into(), "&")]);

        // 3. Focusing a nested inner solid under op2 climbs to op2.
        test.state.borrow_mut().params.focus = Some("merge1/op2_inner".into());
        test.draw_sized(dvec2(1100.0, 720.0));
        assert!(cb.visible());
        assert_eq!(cb.label(&test.cx, ids!(compose_label)).text(), "op2");

        // 4. Subtraction mode: Subtract active + Swap visible on op2; base op1 shows "(base)" and Swap.
        {
            let mut s = test.state.borrow_mut();
            s.source.install_features(make_rows("brepdifference", "-"));
            s.params.focus = Some("merge1/op2".into());
        }
        test.draw_sized(dvec2(1100.0, 720.0));
        assert!(cb.radio_button(&test.cx, ids!(cm_subtract)).active(&test.cx));
        assert!(cb.widget(&test.cx, ids!(cm_swap_tip)).visible(), "Swap visible in subtract mode");
        let swap_rect = cb.button(&test.cx, ids!(cm_swap)).area().rect(&test.cx);
        assert_eq!(click_compose(&mut test, swap_rect), vec![("merge1".into(), "op2".into(), "swap")]);

        test.state.borrow_mut().params.focus = Some("merge1/op1".into());
        test.draw_sized(dvec2(1100.0, 720.0));
        assert_eq!(cb.label(&test.cx, ids!(compose_label)).text(), "op1 (base)");
        assert!(!cb.radio_button(&test.cx, ids!(cm_combine)).active(&test.cx));
        assert!(!cb.radio_button(&test.cx, ids!(cm_subtract)).active(&test.cx));
        assert!(cb.widget(&test.cx, ids!(cm_swap_tip)).visible());
        let sub_rect2 = cb.radio_button(&test.cx, ids!(cm_subtract)).area().rect(&test.cx);
        assert_eq!(click_compose(&mut test, sub_rect2), vec![("merge1".into(), "op1".into(), "-")]);

        // 5. Smooth SDF Carve: hides Intersect and switches labels to Blend / Carve.
        {
            let mut s = test.state.borrow_mut();
            s.source.install_features(make_rows("carve", "-"));
            s.params.focus = Some("merge1/op2".into());
        }
        test.draw_sized(dvec2(1100.0, 720.0));
        assert!(!cb.widget(&test.cx, ids!(cm_intersect_tip)).visible(), "smooth carve hides intersect");
        assert_eq!(cb.radio_button(&test.cx, ids!(cm_combine)).text(), "Blend");
        assert_eq!(cb.radio_button(&test.cx, ids!(cm_subtract)).text(), "Carve");
        assert!(cb.radio_button(&test.cx, ids!(cm_subtract)).active(&test.cx));

        // 6. Unfocusing returns to whole-object seam_bar.
        test.state.borrow_mut().params.focus = None;
        test.draw_sized(dvec2(1100.0, 720.0));
        assert!(!cb.visible());
        assert!(sb.visible());
    }

    #[test]
    fn sketch_bar_uses_screen_space_without_plane_tabs_and_tracks_camera_label() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| {
            *d = crate::tools::sketch::SketchDraft { z: 25.0, ..Default::default() };
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Sketch));
            let pane = PaneId::PLATE_ZERO;
            s.view.camera_mut(pane).eye = vec3(0.1, 0.1, 0.5);
            s.view.camera_mut(pane).target = vec3(0.1, 0.1, 0.0);
            s.view.camera_mut(pane).up = vec3(0.0, 1.0, 0.0);
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw_sized(dvec2(1280.0, 720.0));

        let sk = test.root.widget(&test.cx, ids!(model_ui.context.sketch_bar));
        assert!(sk.visible(), "sketch_bar visible while sketching");
        assert!(sk.radio_button(&test.cx, ids!(sk_pl_auto)).is_empty(), "workplane mode tabs removed");
        assert!(sk.radio_button(&test.cx, ids!(sk_pl_front)).is_empty(), "Front tab removed");
        assert_eq!(sk.value_input(&test.cx, ids!(sk_height)).borrow().unwrap().label, "Height");

        // Freely orbited 3/4 perspective keeps Height (drawings land on the floor).
        {
            let mut s = test.state.borrow_mut();
            let pane = PaneId::PLATE_ZERO;
            s.view.camera_mut(pane).eye = vec3(0.35, -0.35, 0.25);
            s.view.camera_mut(pane).target = vec3(0.1, 0.1, 0.02);
            s.view.camera_mut(pane).up = vec3(0.0, 0.0, 1.0);
        }
        test.draw_sized(dvec2(1280.0, 720.0));
        assert_eq!(sk.value_input(&test.cx, ids!(sk_height)).borrow().unwrap().label, "Height");

        // Aligning flat to a vertical axis plane (Front) switches the offset label to Depth.
        {
            let mut s = test.state.borrow_mut();
            let pane = PaneId::PLATE_ZERO;
            s.view.camera_mut(pane).eye = vec3(0.1, -0.4, 0.05);
            s.view.camera_mut(pane).target = vec3(0.1, 0.1, 0.05);
            s.view.camera_mut(pane).up = vec3(0.0, 0.0, 1.0);
        }
        test.draw_sized(dvec2(1280.0, 720.0));
        assert_eq!(sk.value_input(&test.cx, ids!(sk_height)).borrow().unwrap().label, "Depth");

        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
    }

    #[test]
    fn lathe_defaults_open_spline_to_hollow_wall_and_lathe_bar_controls_wall() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        let front = crate::api::SketchPlane {
            origin: [100.0, 100.0, 0.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        };
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.plate.sketches.push(crate::api::SketchSpline {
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
        }
        crate::tools::sketch::edit(&mut test.cx, |d| {
            *d = crate::tools::sketch::SketchDraft {
                selected: vec![("sketch1".into(), "spline1".into())],
                picked: Some(("sketch1".into(), "spline1".into())),
                ..Default::default()
            };
        });
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw_sized(dvec2(1280.0, 720.0));

        let click_rect = |test: &mut PartTest, r: Rect| -> Vec<PartAction> {
            assert!(r.size.x > 0.0 && r.size.y > 0.0, "control laid out");
            let pos = r.pos + r.size * 0.5;
            let mut out = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 1.0 }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 1.01 }),
            ] {
                let actions = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !actions.is_empty() {
                    let aev = Event::Actions(actions);
                    let emitted = test.cx.capture_actions(|cx| {
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    for a in emitted {
                        if let Some(pa) = a.downcast_ref::<PartAction>() {
                            out.push(pa.clone());
                        }
                    }
                }
            }
            out
        };

        // 1. Clicking Lathe on an open spline defaults to hollow wall = 2.0 mm (not closed solid).
        let sp = test.root.widget(&test.cx, ids!(model_ui.context.spline_bar));
        assert!(sp.visible(), "spline_bar shown for selected spline");
        let lathe_btn = sp.button(&test.cx, ids!(sp_lathe)).area().rect(&test.cx);
        let made = click_rect(&mut test, lathe_btn);
        assert!(
            made.iter().any(|a| matches!(a, PartAction::SketchMake { make: crate::api::SketchMake::Lathe { of, wall }, .. } if of == "spline1" && (*wall - 2.0).abs() < 1e-6)),
            "Lathe on open spline defaults to 2mm hollow wall: {made:?}"
        );

        // 2. Selecting the resulting Lathe part (or its spline) puts la_wall inside the single upper
        // spline_bar — no second horizontal lathe_bar exists.
        assert!(
            test.root.widget(&test.cx, ids!(model_ui.context.lathe_bar)).is_empty(),
            "second horizontal lathe_bar must be removed"
        );
        {
            let mut s = test.state.borrow_mut();
            s.plate.parts.push(PlatePart {
                object: "sketch1/lathe1".into(),
                script: "sketch1".into(),
                name: "lathe1".into(),
                element: Some(ElementId(0)),
                ..Default::default()
            });
            s.plate.sketch_solids.push((
                "sketch1".into(),
                "lathe1".into(),
                crate::api::SketchMake::Lathe { of: "spline1".into(), wall: 2.0 },
            ));
            s.scene_state.select_only(ElementId(0));
            s.plate.revision += 1;
        }
        // 2a. With the Lathe spline selected alongside the Lathe part: spline_bar shows both spline
        // actions and la_wall in one horizontal toolbar.
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(sp.visible(), "spline_bar visible for selected Lathe spline");
        assert!(sp.widget(&test.cx, ids!(sp_extrude_tip)).visible());
        assert!(sp.widget(&test.cx, ids!(sp_lathe_wall_group)).visible());
        assert!(sp.value_input(&test.cx, ids!(la_wall)).visible());
        assert!((sp.value_input(&test.cx, ids!(la_wall)).borrow().unwrap().value() - 2.0).abs() < 1e-6);

        let commit_wall = |test: &mut PartTest, val: f64| -> Vec<PartAction> {
            let uid = sp.value_input(&test.cx, ids!(la_wall)).widget_uid();
            let actions = test.cx.capture_actions(|cx| {
                cx.widget_action(uid, makepad_widgets_core::value_input::ValueInputAction::Ended(val));
            });
            let aev = Event::Actions(actions);
            let emitted = test.cx.capture_actions(|cx| {
                test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            });
            emitted.into_iter().filter_map(|a| a.downcast_ref::<PartAction>().cloned()).collect()
        };

        let in_acts = commit_wall(&mut test, -3.5);
        assert!(
            in_acts.iter().any(|a| matches!(a, PartAction::SketchRemake { make: crate::api::SketchMake::Lathe { wall, .. }, .. } if (*wall + 3.5).abs() < 1e-6)),
            "negative la_wall remakes Lathe inward: {in_acts:?}"
        );

        let solid_acts = commit_wall(&mut test, 0.0);
        assert!(
            solid_acts.iter().any(|a| matches!(a, PartAction::SketchRemake { make: crate::api::SketchMake::Lathe { wall, .. }, .. } if wall.abs() < 1e-6)),
            "zero la_wall remakes Lathe as closed solid: {solid_acts:?}"
        );

        // 2b. Selecting only the 3D Revolve part (spline deselected) still shows la_wall in the same
        // single upper toolbar with spline creation actions hidden and label "Revolve".
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        {
            let mut s = test.state.borrow_mut();
            s.plate.sketch_solids[0].2 = crate::api::SketchMake::Lathe { of: "spline1".into(), wall: -4.2 };
            s.plate.revision += 1;
        }
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(sp.visible(), "spline_bar visible when only the 3D Revolve part is selected");
        assert!(!sp.widget(&test.cx, ids!(sp_extrude_tip)).visible());
        assert!(sp.widget(&test.cx, ids!(sp_lathe_wall_group)).visible());
        assert!(!sp.widget(&test.cx, ids!(sp_lathe_wall_sep)).visible());
        assert_eq!(sp.label(&test.cx, ids!(spline_count)).text(), "Revolve");
        assert!((sp.value_input(&test.cx, ids!(la_wall)).borrow().unwrap().value() + 4.2).abs() < 1e-6);

        let out_acts = commit_wall(&mut test, 2.8);
        assert!(
            out_acts.iter().any(|a| matches!(a, PartAction::SketchRemake { make: crate::api::SketchMake::Lathe { wall, .. }, .. } if (*wall - 2.8).abs() < 1e-6)),
            "positive la_wall remakes Lathe outward: {out_acts:?}"
        );

        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
    }

    #[test]
    fn tab_toolbar_snap_button_is_contextual_and_reflects_shift_held() {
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
            s.plate.parts.push(PlatePart {
                object: "box1/box".into(),
                script: "box1".into(),
                name: "box".into(),
                element: Some(ElementId(0)),
                ..Default::default()
            });
            s.plate.sketches.push(crate::api::SketchSpline {
                instance: "sketch1".into(),
                name: "spline1".into(),
                points: vec![[10.0, 0.0], [20.0, 20.0]],
                z: 0.0,
                smooth: true,
                closed: false,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: None,
                project: None,
            });
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        test.draw_sized(dvec2(1280.0, 720.0));

        let snap_tip = test.root.widget(&test.cx, ids!(render_row.modes_row.snap_tip));
        let snap_btn = test.root.radio_button(&test.cx, ids!(render_row.modes_row.snap_toggle));

        // 1. Hidden when idle or when a plain 3D part is selected.
        assert!(!snap_tip.visible(), "Snap button hidden when idle");
        test.state.borrow_mut().scene_state.select_only(ElementId(0));
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(!snap_tip.visible(), "Snap button hidden when selecting a regular 3D part");
        test.state.borrow_mut().scene_state.clear_selection();

        // 2. Visible and active during sketching (Tool::Sketch).
        test.state.borrow_mut().apply_core(&ShellAction::SetTool(Tool::Sketch));
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(snap_tip.visible(), "Snap button shown in top tab toolbar while sketching");
        assert!(snap_btn.active(&test.cx), "Snap button active by default");

        // 3. Holding Shift immediately deactivates the Snap button; releasing Shift reactivates it.
        let shift_down = Event::KeyDown(KeyEvent { key_code: KeyCode::Shift, is_repeat: false, modifiers: KeyModifiers { shift: true, ..Default::default() }, time: 1.0 });
        test.root.handle_event(&mut test.cx, &shift_down, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(snap_tip.visible(), "Snap button stays visible while Shift held");
        assert!(!snap_btn.active(&test.cx), "Snap button reflects temporarily disabled state while Shift is held");

        let shift_up = Event::KeyUp(KeyEvent { key_code: KeyCode::Shift, is_repeat: false, modifiers: KeyModifiers::default(), time: 1.1 });
        test.root.handle_event(&mut test.cx, &shift_up, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(snap_btn.active(&test.cx), "Snap button reactivates when Shift is released");

        // 4. Visible and active during spline editing (Tool::Select with a spline selected), and
        //    also responds live to Shift and click toggling.
        test.state.borrow_mut().apply_core(&ShellAction::SetTool(Tool::Select));
        crate::tools::sketch::edit(&mut test.cx, |d| {
            d.selected = vec![("sketch1".into(), "spline1".into())];
        });
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(snap_tip.visible(), "Snap button shown in top tab toolbar during spline editing");
        assert!(snap_btn.active(&test.cx));

        test.root.handle_event(&mut test.cx, &shift_down, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(!snap_btn.active(&test.cx), "Shift deactivates Snap button during spline editing");
        test.root.handle_event(&mut test.cx, &shift_up, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(snap_btn.active(&test.cx));

        // Clicking the Snap button toggles snapping off & back on.
        let r = snap_btn.area().rect(&test.cx);
        assert!(r.size.x > 0.0 && r.size.y > 0.0, "Snap button laid out in top tab toolbar");
        let pos = r.pos + r.size * 0.5;
        for ev in [
            Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 2.0 }),
            Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 2.01 }),
        ] {
            let actions = test.cx.capture_actions(|cx| {
                test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            });
            if !actions.is_empty() {
                let aev = Event::Actions(actions);
                test.root.handle_event(&mut test.cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            }
        }
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(!crate::tools::sketch::draft().snap, "clicking Snap button disables snapping");
        assert!(!snap_btn.active(&test.cx));

        // 5. Deselecting the spline hides the Snap button again.
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        test.draw_sized(dvec2(1280.0, 720.0));
        assert!(!snap_tip.visible(), "Snap button hides once spline editing ends");
    }

    #[test]
    fn spline_bar_sheet_open_cross_sketch_loft_and_array_bar_end_to_end() {
        use crate::ui::shell::tests::PartTest;
        crate::tools::session::with(|s| {
            s.sketch = Default::default();
            s.array = Default::default();
        });
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.plate.parts.push(crate::api::PlatePart {
                object: "box1/box1".into(),
                script: "box1".into(),
                name: "box1".into(),
                element: Some(ElementId(0)),
                min_mm: [100.0, 100.0, 0.0],
                max_mm: [120.0, 120.0, 20.0],
                ..Default::default()
            });
            s.plate.sketches = vec![
                crate::api::SketchSpline {
                    instance: "sketch1".into(),
                    name: "open1".into(),
                    points: vec![[10.0, 10.0], [30.0, 20.0], [50.0, 10.0]],
                    z: 0.0,
                    smooth: true,
                    closed: false,
                    handles: Vec::new(),
                    shape: None,
                    text: None,
                    plane: None,
                    project: None,
                },
                crate::api::SketchSpline {
                    instance: "sketch2".into(),
                    name: "closed2".into(),
                    points: vec![[10.0, 10.0], [30.0, 10.0], [30.0, 30.0], [10.0, 30.0]],
                    z: 15.0,
                    smooth: false,
                    closed: true,
                    handles: Vec::new(),
                    shape: None,
                    text: None,
                    plane: None,
                    project: None,
                },
            ];
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let click_rect = |test: &mut PartTest, r: Rect| -> Vec<Action> {
            let pos = r.pos + r.size * 0.5;
            let mut emitted = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 1.0 }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 1.02 }),
            ] {
                let acts = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !acts.is_empty() {
                    let aev = Event::Actions(acts);
                    let inner = test.cx.capture_actions(|cx| {
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    emitted.extend(inner);
                }
            }
            emitted
        };

        // 1. Open spline: Close visible, Open hidden, Sheet creates flat sheet (Wall { sheet: true }).
        crate::tools::sketch::edit(&mut test.cx, |d| {
            d.selected = vec![("sketch1".into(), "open1".into())];
        });
        test.draw_sized(dvec2(1400.0, 760.0));
        let sp = test.root.widget(&test.cx, ids!(model_ui.context.spline_bar));
        assert!(sp.visible());
        assert!(sp.widget(&test.cx, ids!(sp_close_tip)).visible(), "Close shown for open spline");
        assert!(!sp.widget(&test.cx, ids!(sp_open_tip)).visible(), "Open hidden for open spline");
        let r = sp.button(&test.cx, ids!(sp_sheet)).area().rect(&test.cx);
        let sh_acts = click_rect(&mut test, r);
        assert!(sh_acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchMake { make: SketchMake::Wall { sheet: true, .. }, .. })
        )), "Sheet button emits flat sheet Wall");

        // 2. Closed spline: Open visible, Close hidden, clicking Open emits SketchSet { closed: false }.
        crate::tools::sketch::edit(&mut test.cx, |d| {
            d.selected = vec![("sketch2".into(), "closed2".into())];
        });
        test.draw_sized(dvec2(1400.0, 760.0));
        assert!(!sp.widget(&test.cx, ids!(sp_close_tip)).visible(), "Close hidden for closed spline");
        assert!(sp.widget(&test.cx, ids!(sp_open_tip)).visible(), "Open shown for closed spline");
        let r = sp.button(&test.cx, ids!(sp_open)).area().rect(&test.cx);
        let open_acts = click_rect(&mut test, r);
        assert!(open_acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchSet { splines, .. }) if !splines[0].closed
        )), "Open button breaks closed spline");

        // 3. Multi-sketch Loft: selecting splines across sketch1 & sketch2 emits PartAction::SketchLoft with BOTH.
        crate::tools::sketch::edit(&mut test.cx, |d| {
            d.selected = vec![("sketch1".into(), "open1".into()), ("sketch2".into(), "closed2".into())];
        });
        test.draw_sized(dvec2(1400.0, 760.0));
        let r = sp.button(&test.cx, ids!(sp_loft)).area().rect(&test.cx);
        let loft_acts = click_rect(&mut test, r);
        assert!(loft_acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchLoft { splines }) if splines.len() == 2 && splines[0].0 == "sketch1" && splines[1].0 == "sketch2"
        )), "Loft button emits cross-sketch SketchLoft");
        // Selection stays intact until the committed loft solid replaces it (so failures don't silently deselect).
        assert_eq!(crate::tools::sketch::draft().selected.len(), 2, "sp_loft preserves selection until commit");

        // 3b. Loft, Sweep, and Revolve live together in the context toolbar (not the 3D Primitives drawer),
        //     and cross-sketch Sweep & Revolve emit cross-sketch PartActions.
        let prim_sub = test.root.view(&test.cx, ids!(model_ui.left.sub_host.prim_sub));
        assert!(prim_sub.widget(&test.cx, ids!(pr_loft)).is_empty(), "Loft removed from prim_sub");
        assert!(prim_sub.widget(&test.cx, ids!(pr_sweep)).is_empty(), "Sweep removed from prim_sub");
        assert!(prim_sub.widget(&test.cx, ids!(pr_revolve)).is_empty(), "Revolve removed from prim_sub");
        let curve_grp = sp.widget(&test.cx, ids!(sp_curve_group));
        assert!(curve_grp.visible(), "Loft/Sweep/Revolve group visible in context toolbar");
        assert!(!curve_grp.button(&test.cx, ids!(sp_loft)).is_empty());
        assert!(!curve_grp.button(&test.cx, ids!(sp_sweep)).is_empty());
        assert!(!curve_grp.button(&test.cx, ids!(sp_lathe)).is_empty());

        let sweep_r = sp.button(&test.cx, ids!(sp_sweep)).area().rect(&test.cx);
        let sweep_acts = click_rect(&mut test, sweep_r);
        assert!(sweep_acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchSweep { profile, path })
                if profile.0 == "sketch2" && profile.1 == "closed2" && path.0 == "sketch1" && path.1 == "open1"
        )), "Sweep button emits cross-sketch SketchSweep: {sweep_acts:?}");

        let rev_r = sp.button(&test.cx, ids!(sp_lathe)).area().rect(&test.cx);
        let rev_acts = click_rect(&mut test, rev_r);
        assert!(rev_acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchMakeBatch { batches }) if batches.len() == 2
        )), "Revolve button emits cross-sketch SketchMakeBatch for splines across sketches: {rev_acts:?}");

        // 4. 2D Array via sp_array -> switches Line/Grid/Circular and emits PartAction::SketchArray.
        crate::tools::sketch::edit(&mut test.cx, |d| {
            d.selected = vec![("sketch2".into(), "closed2".into())];
        });
        test.draw_sized(dvec2(1400.0, 760.0));
        let r = sp.button(&test.cx, ids!(sp_array)).area().rect(&test.cx);
        click_rect(&mut test, r);
        test.draw_sized(dvec2(1400.0, 760.0));
        let ab = test.root.widget(&test.cx, ids!(model_ui.context.array_bar));
        assert!(ab.visible(), "array_bar opens for 2D spline selection");
        assert!(ab.widget(&test.cx, ids!(ar_line_group)).visible());
        let r = ab.radio_button(&test.cx, ids!(ar_grid)).area().rect(&test.cx);
        click_rect(&mut test, r);
        test.draw_sized(dvec2(1400.0, 760.0));
        assert!(ab.widget(&test.cx, ids!(ar_grid_group)).visible(), "Grid mode shows cols/rows/step controls");
        let r = ab.button(&test.cx, ids!(ar_apply)).area().rect(&test.cx);
        let arr2_acts = click_rect(&mut test, r);
        assert!(arr2_acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::SketchArray { instance, copies, .. }) if instance == "sketch2" && copies.len() >= 3
        )), "Apply emits 2D SketchArray");

        // 5. 3D Array via t_array -> Grid supports 3rd dimension (Layers / Z), Full copy mode, in-flow undo/redo, and multiselection.
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        test.state.borrow_mut().scene_state.select_only(ElementId(0));
        test.draw_sized(dvec2(1400.0, 760.0));
        let tv = test.root.view(&test.cx, ids!(model_ui.left.tools));
        let r = tv.radio_button(&test.cx, ids!(t_array)).area().rect(&test.cx);
        click_rect(&mut test, r);
        test.draw_sized(dvec2(1400.0, 760.0));
        assert!(ab.visible(), "array_bar opens for 3D object selection");
        assert!(ab.widget(&test.cx, ids!(ar_grid_group)).visible(), "stays in Grid mode");
        assert!(ab.widget(&test.cx, ids!(ar_layers_tip)).visible(), "3D Grid exposes Layers input");
        assert!(ab.widget(&test.cx, ids!(ar_sz_tip)).visible(), "3D Grid exposes Z spacing input");
        assert!(ab.widget(&test.cx, ids!(ar_copy_group)).visible(), "3D Array exposes Linked / Full copy toggle");
        // Adjust spacing via commit_value_edit and verify in-flow Undo/Redo restores the spacing.
        let orig_sx = crate::tools::array::draft().step_x;
        crate::tools::array::commit_value_edit(&mut test.cx, true, |d| d.step_x = 95.0);
        test.draw_sized(dvec2(1400.0, 760.0));
        assert!((ab.value_input(&test.cx, ids!(ar_sx)).value() - 95.0).abs() < 1e-4);
        assert!(crate::tools::array::undo(&mut test.cx), "undo reverts grid spacing adjustment in-flow");
        test.draw_sized(dvec2(1400.0, 760.0));
        assert!((ab.value_input(&test.cx, ids!(ar_sx)).value() - orig_sx).abs() < 1e-4);
        assert!(crate::tools::array::redo(&mut test.cx), "redo restores grid spacing adjustment in-flow");
        test.draw_sized(dvec2(1400.0, 760.0));
        assert!((ab.value_input(&test.cx, ids!(ar_sx)).value() - 95.0).abs() < 1e-4);
        // Switch to Full copy and configure 2x2x3 stack.
        let r = ab.radio_button(&test.cx, ids!(ar_full_copy)).area().rect(&test.cx);
        click_rect(&mut test, r);
        crate::tools::array::edit(&mut test.cx, |d| {
            d.cols = 2;
            d.rows = 2;
            d.layers = 3;
            d.step_z = 28.0;
        });
        test.draw_sized(dvec2(1400.0, 760.0));
        let r = ab.button(&test.cx, ids!(ar_apply)).area().rect(&test.cx);
        let arr3_grid_acts = click_rect(&mut test, r);
        assert!(arr3_grid_acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::ObjectArray { objects, copies, full_copy, .. })
                if objects == &["box1/box1"]
                    && *full_copy
                    && copies.len() == 2 * 2 * 3 - 1
                    && copies.iter().any(|(d, _)| (d[2] - 56.0).abs() < 1e-6)
        )), "3D Grid Apply emits full-copy copies stacked upwards along +Z");

        // Reopen for Circular mode check.
        let r = tv.radio_button(&test.cx, ids!(t_array)).area().rect(&test.cx);
        click_rect(&mut test, r);
        test.draw_sized(dvec2(1400.0, 760.0));
        let r = ab.radio_button(&test.cx, ids!(ar_circular)).area().rect(&test.cx);
        click_rect(&mut test, r);
        test.draw_sized(dvec2(1400.0, 760.0));
        assert!(ab.widget(&test.cx, ids!(ar_circ_group)).visible());
        assert!(ab.widget(&test.cx, ids!(ar_axis_group)).visible(), "3D circular array shows X/Y/Z axis selector");
        let r = ab.button(&test.cx, ids!(ar_apply)).area().rect(&test.cx);
        let arr3_acts = click_rect(&mut test, r);
        assert!(arr3_acts.iter().any(|a| matches!(
            a.downcast_ref::<PartAction>(),
            Some(PartAction::ObjectArray { objects, copies, .. }) if objects == &["box1/box1"] && copies.len() >= 2
        )), "Apply emits 3D ObjectArray");

        crate::tools::session::with(|s| {
            s.sketch = Default::default();
            s.array = Default::default();
        });
    }

    #[test]
    fn import_button_removed_from_toolbar_and_lives_in_file_menu() {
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
        test.draw_sized(dvec2(1100.0, 600.0));

        // 1. Removed from both the 3D tab toolbar (`create_card`) and the vertical toolbar rail.
        let create_card = test.root.view(&test.cx, ids!(render_row.modes_row.create_card));
        assert!(create_card.widget(&test.cx, ids!(add)).is_empty(), "Add/Import button removed from tab toolbar");
        let tools = test.root.view(&test.cx, ids!(model_ui.left.tools));
        assert!(tools.widget(&test.cx, ids!(t_import)).is_empty(), "Import button removed from vertical toolbar rail");
        assert!(tools.widget(&test.cx, ids!(import_tip)).is_empty(), "Import tooltip wrapper removed from vertical toolbar rail");
        assert!(tools.widget(&test.cx, ids!(rail_sep_inspect)).visible(), "Inspect separator shown below modeling tools in Design mode");

        // 2. Print mode hides both create and inspect separators so no orphan divider sits at the top of the rail.
        test.state.borrow_mut().ui.modeling = false;
        test.draw_sized(dvec2(1100.0, 600.0));
        assert!(!tools.widget(&test.cx, ids!(rail_sep_create)).visible(), "Create separator hidden in Print mode");
        assert!(!tools.widget(&test.cx, ids!(rail_sep_inspect)).visible(), "Inspect separator hidden in Print mode");

        // 3. Import Meshes lives in the File application menu and emits ShellAction::ImportDialog.
        let st = test.state.borrow();
        let file = crate::ui::menus::file_menu(&st);
        let item = file.iter().find(|row| row.id == live_id!(file_import)).expect("Import Meshes in File menu");
        assert_eq!(item.label, "Import Meshes…");
        assert_eq!(item.shortcut, keymap::shortcut(Key::Import));
        assert!(matches!(crate::ui::menus::action_for(&st, live_id!(file_import)), Some(ShellAction::ImportDialog)));
    }

    #[test]
    fn linked_instance_selection_shows_make_real_bar_and_emits_action() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::array::cancel(&mut test.cx);
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.plate.parts = vec![
                PlatePart {
                    object: "box1/box1".into(),
                    script: "box1".into(),
                    name: "box1".into(),
                    link: 0,
                    element: Some(ElementId(10)),
                    ..Default::default()
                },
                PlatePart {
                    object: "box1~1/box1".into(),
                    script: "box1".into(),
                    name: "box1 2".into(),
                    link: 1,
                    element: Some(ElementId(11)),
                    ..Default::default()
                },
                PlatePart {
                    object: "solo/solo".into(),
                    script: "solo".into(),
                    name: "solo".into(),
                    link: 0,
                    element: Some(ElementId(12)),
                    ..Default::default()
                },
            ];
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;

        // 1. Selecting a standalone (non-linked) object hides instance_bar.
        test.state.borrow_mut().scene_state.select_only(ElementId(12));
        test.draw_sized(dvec2(1200.0, 700.0));
        let ib = test.root.widget(&test.cx, ids!(model_ui.context.instance_bar));
        assert!(!ib.visible(), "instance_bar hidden for non-linked object");

        // 2. Selecting a linked instance shows instance_bar with Make real button.
        test.state.borrow_mut().scene_state.select_only(ElementId(11));
        test.draw_sized(dvec2(1200.0, 700.0));
        assert!(ib.visible(), "instance_bar shown when linked instance is selected");

        // 3. Clicking Make real emits PartAction::MakeReal for the selected linked instance.
        let r = ib.button(&test.cx, ids!(inst_make_real)).area().rect(&test.cx);
        let pos = r.pos + r.size * 0.5;
        let mut emitted = false;
        for ev in [
            Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 1.0 }),
            Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 1.01 }),
        ] {
            let acts = test.cx.capture_actions(|cx| {
                test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            });
            if !acts.is_empty() {
                let inner = test.cx.capture_actions(|cx| {
                    let aev = Event::Actions(acts);
                    test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if inner.iter().any(|a| matches!(
                    a.downcast_ref::<PartAction>(),
                    Some(PartAction::MakeReal { objects }) if objects == &["box1~1/box1"]
                )) {
                    emitted = true;
                }
            }
        }
        assert!(emitted, "clicking Make real emits PartAction::MakeReal");
    }

    #[test]
    fn part_sidebar_tabs_switch_between_parts_and_part_and_minimize() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::array::cancel(&mut test.cx);
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.ui.parts_side_offered = true;
            s.ui.part_side_offered = true;
            s.plate.parts = vec![
                PlatePart {
                    object: "box1/box1".into(),
                    script: "box1".into(),
                    name: "box1".into(),
                    element: Some(ElementId(10)),
                    ..Default::default()
                },
                PlatePart {
                    object: "cyl1/cyl1".into(),
                    script: "cyl1".into(),
                    name: "cyl1".into(),
                    element: Some(ElementId(11)),
                    ..Default::default()
                },
            ];
            s.plate.revision = 1;
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;

        let click_stage = |test: &mut PartTest, pos: DVec2, t: f64| -> Vec<StageAction> {
            let mut emitted = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: t + 0.01 }),
            ] {
                let acts = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !acts.is_empty() {
                    let inner = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(acts);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    for a in &inner {
                        if let Some(sa) = a.downcast_ref::<StageAction>() {
                            emitted.push(sa.clone());
                            apply(&mut *test.state.borrow_mut(), sa);
                        }
                    }
                }
            }
            emitted
        };

        // 1. Open by default on the Parts tab inside a single unified sidebar card.
        assert!(test.state.borrow().ui.parts_sidebar, "sidebar defaults to open");
        assert_eq!(test.state.borrow().ui.part_side_tab, PartSideTab::Parts);
        test.draw_sized(dvec2(1280.0, 800.0));
        let side = test.root.view(&test.cx, ids!(model_ui.part_side));
        let card = test.root.view(&test.cx, ids!(model_ui.part_side.part_room.part_card));
        let side_bar = test.root.view(&test.cx, ids!(model_ui.part_side.part_room.part_card.side_body.side_bar));
        let tab_parts = side_bar.radio_button(&test.cx, ids!(side_tabs.tab_parts));
        let tab_part = side_bar.radio_button(&test.cx, ids!(side_tabs.tab_part));
        let parts_view = test.root.widget(&test.cx, ids!(model_ui.part_side.part_room.part_card.side_body.parts));
        let part_view = test.root.widget(&test.cx, ids!(model_ui.part_side.part_room.part_card.side_body.part));
        let close_btn = side_bar.widget(&test.cx, ids!(side_close));
        let open_btn = side_bar.widget(&test.cx, ids!(side_open));
        assert!(side.visible() && card.visible(), "unified sidebar card is visible");
        assert!(parts_view.visible() && !part_view.visible(), "Parts view active by default");
        assert!(tab_parts.active(&test.cx) && !tab_part.active(&test.cx), "Parts tab underlined");
        assert!(test.state.borrow().ui.parts_side_shown && !test.state.borrow().ui.part_side_shown);
        let card_parts_rect = card.area().rect(&test.cx);
        assert!(card_parts_rect.size.y > 90.0, "expanded Parts tab shows rows, got {}", card_parts_rect.size.y);
        assert!(!parts_view.view(&test.cx, ids!(footer)).visible(), "Parts card hides its own footer (shown in app status bar)");
        let parts_top = card_parts_rect.pos.y;
        let expected_top = crate::ui::area_notch::TOOLBAR_H + 10.0;
        assert!((parts_top - expected_top).abs() < 2.0, "sidebar card is top-aligned under the toolbar, got top={parts_top} (expected {expected_top})");

        // 2. With no part selected, Part tab is disabled and stays on Parts.
        assert!(tab_part.disabled(&test.cx), "Part tab disabled while no part is selected");
        let r = tab_part.area().rect(&test.cx);
        let acts = click_stage(&mut test, r.pos + r.size * 0.5, 0.5);
        assert!(acts.is_empty(), "clicking disabled Part tab with no selection does nothing");
        assert_eq!(test.state.borrow().ui.part_side_tab, PartSideTab::Parts);

        // 3. Selecting a part enables the Part tab; clicking it switches to Part view anchored at top-right.
        test.state.borrow_mut().scene_state.select_only(ElementId(10));
        test.state.borrow_mut().ui.part_side_w = 360.0;
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(!tab_part.disabled(&test.cx), "Part tab enabled once a part is selected");
        let r = tab_part.area().rect(&test.cx);
        let acts = click_stage(&mut test, r.pos + r.size * 0.5, 1.0);
        assert!(acts.iter().any(|a| matches!(a, StageAction::PartSideTab(PartSideTab::Part))));
        assert_eq!(test.state.borrow().ui.part_side_tab, PartSideTab::Part);
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(!parts_view.visible() && part_view.visible(), "Part view active after tab click");
        assert!(!tab_parts.active(&test.cx) && tab_part.active(&test.cx), "Part tab underlined");
        assert!(!test.state.borrow().ui.parts_side_shown && test.state.borrow().ui.part_side_shown);
        assert!(!part_view.widget(&test.cx, ids!(none)).visible() && part_view.widget(&test.cx, ids!(body)).visible());
        let card_part_rect = card.area().rect(&test.cx);
        assert!((card_part_rect.pos.y - parts_top).abs() < 1.5,
            "sidebar stays top-aligned when switching tabs ({card_part_rect:?} vs top {parts_top})");
        assert!((card_part_rect.size.x - 360.0).abs() < 1.5,
            "unified card resized to 360pt, got {}", card_part_rect.size.x);

        // 4. Deselecting the part automatically switches the sidebar back to the Parts tab.
        test.state.borrow_mut().scene_state.clear_selection();
        test.draw_sized(dvec2(1280.0, 800.0));
        assert_eq!(test.state.borrow().ui.part_side_tab, PartSideTab::Parts);
        assert!(parts_view.visible() && !part_view.visible(), "deselecting switches back to Parts tab");
        assert!(tab_parts.active(&test.cx) && !tab_part.active(&test.cx) && tab_part.disabled(&test.cx));

        // 5. Re-select, switch to Part, minimize via side_close, and expand directly onto Parts by clicking Parts tab.
        test.state.borrow_mut().scene_state.select_only(ElementId(10));
        test.draw_sized(dvec2(1280.0, 800.0));
        let r = tab_part.area().rect(&test.cx);
        let _ = click_stage(&mut test, r.pos + r.size * 0.5, 1.5);
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(close_btn.visible() && !open_btn.visible());
        let r = close_btn.area().rect(&test.cx);
        let acts = click_stage(&mut test, r.pos + r.size * 0.5, 2.0);
        assert!(acts.iter().any(|a| matches!(a, StageAction::PartSidebar(false))));
        assert!(!test.state.borrow().ui.part_sidebar && !test.state.borrow().ui.parts_sidebar);
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(!close_btn.visible() && open_btn.visible(), "header toggles chevron to expand button");
        assert!(!tab_parts.active(&test.cx) && !tab_part.active(&test.cx), "neither tab underlined while minimized");

        let r = tab_parts.area().rect(&test.cx);
        let acts = click_stage(&mut test, r.pos + r.size * 0.5, 3.0);
        assert!(acts.iter().any(|a| matches!(a, StageAction::PartSideTab(PartSideTab::Parts))));
        assert!(test.state.borrow().ui.parts_sidebar && test.state.borrow().ui.part_sidebar);
        test.draw_sized(dvec2(1280.0, 800.0));
        assert!(parts_view.visible() && !part_view.visible(), "clicking Parts tab while minimized expands onto Parts");
        assert!(tab_parts.active(&test.cx) && close_btn.visible());
    }

    #[test]
    fn part_sidebar_section_reorder_tracks_pointer_and_preserves_height() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::array::cancel(&mut test.cx);
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.ui.parts_side_offered = true;
            s.ui.part_side_offered = true;
            s.ui.part_side_tab = PartSideTab::Part;
            s.plate.parts = vec![
                PlatePart {
                    object: "box1/box1".into(),
                    script: "box1".into(),
                    name: "box1".into(),
                    element: Some(ElementId(10)),
                    ..Default::default()
                },
            ];
            s.plate.revision = 1;
            s.scene_state.select_only(ElementId(10));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let size = dvec2(1280.0, 800.0);
        // First draw initializes follow_folds for box1/box1.
        test.draw_sized(size);
        let part = test.root.widget(&test.cx, ids!(model_ui.part_side.part_room.part_card.side_body.part));
        let part_card = test.root.view(&test.cx, ids!(model_ui.part_side.part_room.part_card));
        let rest = part.widget(&test.cx, ids!(body.rest));
        let t_hdr = part.widget(&test.cx, ids!(body.rest.transform_slot.transform)).as_prop_section().header().widget(&test.cx, ids!(hdr));
        let p_hdr = part.widget(&test.cx, ids!(body.rest.params_slot.params)).as_prop_section().header().widget(&test.cx, ids!(hdr));
        let c_hdr = part.widget(&test.cx, ids!(body.rest.colours_slot.colours)).as_prop_section().header().widget(&test.cx, ids!(hdr));

        // Open Transform so sections have asymmetric heights (Transform tall, Parameters & Colours closed).
        part.widget(&test.cx, ids!(body.rest.transform_slot.transform)).as_prop_section().set_is_open(&mut test.cx, true, Animate::No);
        part.widget(&test.cx, ids!(body.rest.params_slot.params)).as_prop_section().set_is_open(&mut test.cx, false, Animate::No);
        part.widget(&test.cx, ids!(body.rest.colours_slot.colours)).as_prop_section().set_is_open(&mut test.cx, false, Animate::No);
        test.draw_sized(size);
        test.draw_sized(size);

        let rest_list = rest.area().draw_list_id().expect("body.rest has its own new_batch draw list");
        let card0 = part_card.area().rect(&test.cx);
        let th0 = t_hdr.area().rect(&test.cx);
        let ph0 = p_hdr.area().rect(&test.cx);
        let ch0 = c_hdr.area().rect(&test.cx);
        assert!(th0.pos.y < ph0.pos.y && ph0.pos.y < ch0.pos.y, "initial order is Transform, Parameters, Colours");

        let mut time = 1.0;
        let advance = |test: &mut PartTest, time: &mut f64, frames: usize, card_expected: Rect| {
            for step in 0..frames {
                *time += 0.016;
                let set: std::collections::HashSet<NextFrame> = (0..=test.cx.next_frame_id()).map(NextFrame).collect();
                let nf = Event::NextFrame(NextFrameEvent { set, time: *time, frame: step as u64 });
                test.root.handle_event(&mut test.cx, &nf, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                test.draw_incremental(size);
                let card = part_card.area().rect(&test.cx);
                assert!((card.pos.y - card_expected.pos.y).abs() < 1.0 && (card.size.y - card_expected.size.y).abs() < 1.0,
                    "Part card stayed anchored at {card_expected:?}, got {card:?}");
            }
        };

        // 1. Drag tall open Transform down: +10px stays in slot 0, +30px crosses Parameters into slot 1,
        //    +52px crosses Colours into slot 2, then dragging back up to +30px returns to slot 1!
        let grip_t = dvec2(th0.pos.x + th0.size.x - 10.0, th0.pos.y + th0.size.y * 0.5);
        let down = Event::MouseDown(MouseDownEvent { abs: grip_t, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time });
        test.root.handle_event(&mut test.cx, &down, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        assert!(test.cx.new_draw_event.draw_lists.contains(&rest_list), "MouseDown dirties body.rest's draw list");
        test.draw_incremental(size);

        // +10px (< half of Parameters' 26px height): Transform follows pointer, Parameters stays below.
        time += 0.05;
        let mv1 = Event::MouseMove(MouseMoveEvent { abs: grip_t + dvec2(0.0, 10.0), window_id: WindowId(1, 1), modifiers: Default::default(), time, handled: Default::default(), lock_delta: dvec2(0.0, 0.0) });
        test.root.handle_event(&mut test.cx, &mv1, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        assert!(test.cx.new_draw_event.draw_lists.contains(&rest_list), "MouseMove dirties body.rest's draw list");
        test.draw_incremental(size);
        assert!((t_hdr.area().rect(&test.cx).pos.y - (th0.pos.y + 10.0)).abs() < 1.5, "Transform header tracks +10px");
        advance(&mut test, &mut time, 8, card0);
        assert!((p_hdr.area().rect(&test.cx).pos.y - ph0.pos.y).abs() < 1.5, "Parameters did not prematurely swap at +10px");

        // +52px (all the way down): crosses both Parameters and Colours.
        time += 0.05;
        let mv_bot = Event::MouseMove(MouseMoveEvent { abs: grip_t + dvec2(0.0, 52.0), window_id: WindowId(1, 1), modifiers: Default::default(), time, handled: Default::default(), lock_delta: dvec2(0.0, 0.0) });
        test.root.handle_event(&mut test.cx, &mv_bot, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_incremental(size);
        advance(&mut test, &mut time, 16, card0);
        assert!(c_hdr.area().rect(&test.cx).pos.y < t_hdr.area().rect(&test.cx).pos.y, "Colours slid above Transform at bottom");

        // Back up to +30px: must cleanly cross back above Colours into slot 1!
        time += 0.05;
        let mv_mid = Event::MouseMove(MouseMoveEvent { abs: grip_t + dvec2(0.0, 30.0), window_id: WindowId(1, 1), modifiers: Default::default(), time, handled: Default::default(), lock_delta: dvec2(0.0, 0.0) });
        test.root.handle_event(&mut test.cx, &mv_mid, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_incremental(size);
        advance(&mut test, &mut time, 16, card0);

        time += 0.05;
        let up = Event::MouseUp(MouseUpEvent { abs: grip_t + dvec2(0.0, 30.0), button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time });
        test.root.handle_event(&mut test.cx, &up, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        assert!(test.cx.new_draw_event.draw_lists.contains(&rest_list), "MouseUp dirties body.rest's draw list");
        test.draw_incremental(size);
        advance(&mut test, &mut time, 30, card0);

        let ph1 = p_hdr.area().rect(&test.cx);
        let th1 = t_hdr.area().rect(&test.cx);
        let ch1 = c_hdr.area().rect(&test.cx);
        assert!(ph1.pos.y < th1.pos.y && th1.pos.y < ch1.pos.y,
            "settled order is Parameters ({}) < Transform ({}) < Colours ({})", ph1.pos.y, th1.pos.y, ch1.pos.y);

        // 2. Drag short closed Colours UP over tall open Transform and Parameters to slot 0!
        let grip_c = dvec2(ch1.pos.x + ch1.size.x - 10.0, ch1.pos.y + ch1.size.y * 0.5);
        time += 0.05;
        let down_c = Event::MouseDown(MouseDownEvent { abs: grip_c, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time });
        test.root.handle_event(&mut test.cx, &down_c, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_incremental(size);

        let top_target = dvec2(grip_c.x, ph1.pos.y + 4.0);
        time += 0.05;
        let mv_top = Event::MouseMove(MouseMoveEvent { abs: top_target, window_id: WindowId(1, 1), modifiers: Default::default(), time, handled: Default::default(), lock_delta: dvec2(0.0, 0.0) });
        test.root.handle_event(&mut test.cx, &mv_top, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_incremental(size);
        advance(&mut test, &mut time, 16, card0);

        time += 0.05;
        let up_c = Event::MouseUp(MouseUpEvent { abs: top_target, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time });
        test.root.handle_event(&mut test.cx, &up_c, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_incremental(size);
        advance(&mut test, &mut time, 30, card0);

        let ch2 = c_hdr.area().rect(&test.cx);
        let ph2 = p_hdr.area().rect(&test.cx);
        let th2 = t_hdr.area().rect(&test.cx);
        assert!(ch2.pos.y < ph2.pos.y && ph2.pos.y < th2.pos.y,
            "settled order after upward drag is Colours ({}) < Parameters ({}) < Transform ({})", ch2.pos.y, ph2.pos.y, th2.pos.y);

        // 3. Also test with all sections closed (equal height, compact bottom-anchored card)
        //    and with a constrained height where part_card hits its Fit max cap.
        part.widget(&test.cx, ids!(body.rest.transform_slot.transform)).as_prop_section().set_is_open(&mut test.cx, false, Animate::No);
        test.draw_sized(size);
        test.draw_sized(size);
        let card_closed = part_card.area().rect(&test.cx);
        let ch3 = c_hdr.area().rect(&test.cx);
        let grip_c3 = dvec2(ch3.pos.x + ch3.size.x - 10.0, ch3.pos.y + ch3.size.y * 0.5);
        time += 0.05;
        let down3 = Event::MouseDown(MouseDownEvent { abs: grip_c3, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time });
        test.root.handle_event(&mut test.cx, &down3, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_incremental(size);
        // +5px (< half row): must stay in slot 0.
        time += 0.05;
        let mv3a = Event::MouseMove(MouseMoveEvent { abs: grip_c3 + dvec2(0.0, 5.0), window_id: WindowId(1, 1), modifiers: Default::default(), time, handled: Default::default(), lock_delta: dvec2(0.0, 0.0) });
        test.root.handle_event(&mut test.cx, &mv3a, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_incremental(size);
        advance(&mut test, &mut time, 10, card_closed);
        assert!(c_hdr.area().rect(&test.cx).pos.y < p_hdr.area().rect(&test.cx).pos.y, "equal-height +5px drag stays in slot 0");
        // +20px (> half row): swaps cleanly with Parameters.
        time += 0.05;
        let mv3b = Event::MouseMove(MouseMoveEvent { abs: grip_c3 + dvec2(0.0, 20.0), window_id: WindowId(1, 1), modifiers: Default::default(), time, handled: Default::default(), lock_delta: dvec2(0.0, 0.0) });
        test.root.handle_event(&mut test.cx, &mv3b, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_incremental(size);
        advance(&mut test, &mut time, 16, card_closed);
        time += 0.05;
        let up3 = Event::MouseUp(MouseUpEvent { abs: grip_c3 + dvec2(0.0, 20.0), button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time });
        test.root.handle_event(&mut test.cx, &up3, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        test.draw_incremental(size);
        advance(&mut test, &mut time, 30, card_closed);
        assert!(p_hdr.area().rect(&test.cx).pos.y < c_hdr.area().rect(&test.cx).pos.y && c_hdr.area().rect(&test.cx).pos.y < t_hdr.area().rect(&test.cx).pos.y,
            "equal-height settled order is Parameters < Colours < Transform");
    }

    #[test]
    fn parts_sidebar_sublevel_feature_tree_folding_works_for_selected_and_unselected_parts() {
        use crate::ui::code::{FabFeatureTree, FeatureProjection, FeatureRow, SourceAction};
        use crate::ui::shell::tests::PartTest;
        use std::sync::Arc;

        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::array::cancel(&mut test.cx);

        let vase_rows = vec![
            FeatureRow { id: "vase".into(), named: true, op: "difference".into(), verb: "subtract".into(), children: 2, editable: true, ..Default::default() },
            FeatureRow { id: "shell".into(), named: true, depth: 1, parent: Some("vase".into()), op: "union".into(), verb: "union".into(), children: 1, editable: true, ..Default::default() },
            FeatureRow { id: "lip".into(), named: true, depth: 2, parent: Some("shell".into()), verb: "torus".into(), role: "+", editable: true, ..Default::default() },
            FeatureRow { id: "hollow".into(), named: true, depth: 1, parent: Some("vase".into()), verb: "cylinder".into(), role: "-", editable: true, ..Default::default() },
        ];
        let cyl_rows = vec![
            FeatureRow { id: "body".into(), named: true, op: "call".into(), verb: "call".into(), group: true, children: 1, ..Default::default() },
            FeatureRow { id: "shaft".into(), named: true, depth: 1, parent: Some("body".into()), verb: "cylinder".into(), ..Default::default() },
        ];
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.ui.parts_side_offered = true;
            s.ui.part_side_offered = true;
            s.plate.parts = vec![
                PlatePart { object: "vase/vase".into(), script: "vase".into(), name: "vase".into(), element: Some(ElementId(10)), ..Default::default() },
                PlatePart { object: "cyl/cyl".into(), script: "cyl".into(), name: "cyl".into(), element: Some(ElementId(11)), ..Default::default() },
            ];
            s.plate.revision = 1;
            s.scene_state.select_only(ElementId(10));
            s.source.instance = "vase".into();
            s.source.install_features(vase_rows.clone());
            s.source.trees.insert("vase".into(), Arc::new(FeatureProjection::new(vase_rows.clone())));
            s.source.trees.insert("cyl".into(), Arc::new(FeatureProjection::new(cyl_rows.clone())));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let size = dvec2(1280.0, 800.0);
        test.draw_sized(size);

        let parts_card = test.root.view(&test.cx, ids!(model_ui.part_side.part_room.part_card));
        let parts_list = test.root.portal_list(&test.cx, ids!(model_ui.part_side.part_room.part_card.side_body.parts.list_wrap.list));
        let card0 = parts_card.area().rect(&test.cx);
        assert!(card0.pos.x > 800.0, "Parts sidebar sits at the right edge, got {card0:?}");

        let tree_state = |test: &PartTest, pos: usize| -> (Vec<String>, Vec<(String, Rect)>, DVec2) {
            let (_, item) = parts_list.get_item(pos).expect("feature tree item materialized");
            let t = item.borrow::<FabFeatureTree>().expect("item is FabFeatureTree");
            let shift = t.area().rect(&test.cx).pos - t.draw_origin_for_test();
            let ids = t.row_ids_for_test();
            let folds = t.fold_rects_for_test(shift);
            (ids, folds, shift)
        };
        let click = |test: &mut PartTest, at: DVec2, time: &mut f64| -> ActionsBuf {
            let mut collected = ActionsBuf::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: at, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: *time }),
                Event::MouseUp(MouseUpEvent { abs: at, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: *time + 0.01 }),
            ] {
                let acts = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                collected.extend(acts);
            }
            *time += 0.05;
            collected
        };
        let settle = |test: &mut PartTest, time: &mut f64| {
            test.draw_incremental(size);
            for step in 0..25 {
                *time += 0.02;
                let set: std::collections::HashSet<NextFrame> = (0..=test.cx.next_frame_id()).map(NextFrame).collect();
                let nf = Event::NextFrame(NextFrameEvent { set, time: *time, frame: step as u64 });
                test.root.handle_event(&mut test.cx, &nf, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                test.draw_incremental(size);
            }
        };

        let mut time = 1.0;

        // 1. Selected part (`vase`, pos 1): initially 4 rows with zero deferred X shift.
        let (vase_ids, vase_folds, shift) = tree_state(&test, 1);
        assert_eq!(vase_ids, vec!["vase", "shell", "lip", "hollow"]);
        assert!(shift.x.abs() < 0.5, "part_side places cards without deferred X shift, got {shift:?}");
        assert!(test.named("base subtract vase level 1").bounds.x > 800.0,
            "feature row a11y bounds sit at the right-edge sidebar");

        // Click nested level-2 sub-level chevron (`shell`): collapses `lip` and shrinks card.
        let shell_fold = vase_folds.iter().find(|(id, _)| id == "shell").expect("shell fold chevron").1;
        let acts = click(&mut test, shell_fold.pos + shell_fold.size * 0.5, &mut time);
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<SourceAction>(), Some(SourceAction::FoldIn { instance, id }) if instance == "vase" && id == "shell")),
            "clicking nested sub-level chevron emits FoldIn for vase/shell");
        assert!(!acts.iter().any(|a| matches!(a.downcast_ref::<SourceAction>(), Some(SourceAction::Focus(_)))),
            "folding does not hijack selection");
        test.state.borrow_mut().source.toggle_fold(Some("vase"), "shell");
        settle(&mut test, &mut time);

        let (vase_ids, vase_folds, _) = tree_state(&test, 1);
        assert_eq!(vase_ids, vec!["vase", "shell", "hollow"], "folding shell hides its nested child lip");
        let card1 = parts_card.area().rect(&test.cx);
        assert!(card1.size.y < card0.size.y - 15.0, "Parts card shrank from {} to {} after folding shell", card0.size.y, card1.size.y);

        // Click level-1 sub-level chevron (`vase`): collapses remaining children.
        let vase_fold = vase_folds.iter().find(|(id, _)| id == "vase").expect("vase fold chevron").1;
        let acts = click(&mut test, vase_fold.pos + vase_fold.size * 0.5, &mut time);
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<SourceAction>(), Some(SourceAction::FoldIn { instance, id }) if instance == "vase" && id == "vase")));
        test.state.borrow_mut().source.toggle_fold(Some("vase"), "vase");
        settle(&mut test, &mut time);

        let (vase_ids, _, _) = tree_state(&test, 1);
        assert_eq!(vase_ids, vec!["vase"], "folding vase hides shell and hollow");
        let card2 = parts_card.area().rect(&test.cx);
        assert!(card2.size.y < card1.size.y - 30.0, "Parts card shrank further from {} to {}", card1.size.y, card2.size.y);

        // 2. Unselected part (`cyl`, pos 3): its `call` group starts folded (1 row) and unfolds on
        //    the very first click without disturbing `vase`'s folds.
        let (cyl_ids, cyl_folds, _) = tree_state(&test, 3);
        assert_eq!(cyl_ids, vec!["body"], "call group on unselected part starts folded");
        let body_fold = cyl_folds.iter().find(|(id, _)| id == "body").expect("body fold chevron").1;
        let acts = click(&mut test, body_fold.pos + body_fold.size * 0.5, &mut time);
        assert!(acts.iter().any(|a| matches!(a.downcast_ref::<SourceAction>(), Some(SourceAction::FoldIn { instance, id }) if instance == "cyl" && id == "body")),
            "clicking unselected part sub-level chevron emits FoldIn for cyl/body");
        assert!(!acts.iter().any(|a| matches!(a.downcast_ref::<SourceAction>(), Some(SourceAction::Focus(_)))),
            "folding an unselected part's sub-level does not emit Focus");
        test.state.borrow_mut().source.toggle_fold(Some("cyl"), "body");
        settle(&mut test, &mut time);

        let (cyl_ids, _, _) = tree_state(&test, 3);
        let (vase_ids_after, _, _) = tree_state(&test, 1);
        assert_eq!(cyl_ids, vec!["body", "shaft"], "unselected call group unfolds on the first click");
        assert_eq!(vase_ids_after, vec!["vase"], "selected part's folds stay intact");

        // 3. Switching selection preserves both parts' sub-level folds.
        {
            let mut s = test.state.borrow_mut();
            s.source.switch_instance_folds("cyl", &cyl_rows);
            s.source.instance = "cyl".into();
            s.source.install_features(cyl_rows.clone());
        }
        test.draw_incremental(size);
        assert_eq!(tree_state(&test, 1).0, vec!["vase"], "vase stays folded after switching active instance to cyl");
        assert_eq!(tree_state(&test, 3).0, vec!["body", "shaft"], "cyl stays unfolded after becoming active instance");
    }

    #[test]
    fn seam_bar_and_3d_handle_commit_after_live_preview_and_focus_loss_on_deselect() {
        use crate::ui::shell::tests::PartTest;

        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::merge::cancel_overlap_pick(&mut test.cx);

        let el = crate::model::ElementId(11);
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.ui.part_sidebar = false;
            s.ui.part_side_offered = false;
            s.ui.parts_side_offered = false;
            s.plate.revision = 1;
            s.plate.parts.push(PlatePart {
                object: "merge1/merged".into(),
                script: "merge1".into(),
                name: "merged".into(),
                element: Some(el),
                ..Default::default()
            });
            s.plate.merged_seams.push(MergedSeam {
                object: "merge1/merged".into(),
                instance: "merge1".into(),
                param_key: "merge1/merged_seam".into(),
                value: 0.0,
                chamfer: false,
                max: 40.0,
                curves: Vec::new(),
                curve_normals: Vec::new(),
                anchor: [0.0, 0.0, 40.0],
                normal: [0.0, 0.0, 1.0],
            });
            s.scene_state.select_only(el);
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let size = dvec2(1280.0, 820.0);
        test.draw_incremental(size);

        let mut last_down: Option<(Event, Area)> = None;
        let mut dispatch_part_actions = |test: &mut PartTest, ev: Event| -> Vec<PartAction> {
            let mut all = Vec::new();
            if let Event::MouseDown(e) = &ev {
                test.cx.fingers.first_mouse_button = Some((e.button, e.window_id));
            }
            let acts = test.cx.capture_actions(|cx| {
                test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            });
            if let Event::MouseDown(e) = &ev {
                let claimed = e.handled.get();
                last_down = Some((ev, claimed));
            } else if matches!(ev, Event::MouseUp(_)) {
                if let Some((down, claimed)) = last_down.take() {
                    down.unhandle(&mut test.cx, &claimed);
                }
                test.cx.fingers.first_mouse_button = None;
            }
            let mut queue = acts;
            for _ in 0..3 {
                if queue.is_empty() {
                    break;
                }
                let next = test.cx.capture_actions(|cx| {
                    let aev = Event::Actions(queue);
                    test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    if let Event::Actions(ref inner) = aev {
                        for a in inner {
                            if let Some(pa) = a.downcast_ref::<PartAction>() {
                                all.push(pa.clone());
                            }
                        }
                    }
                });
                queue = next;
            }
            all
        };

        // 1. Scrub `seam_val` in the top `seam_bar`; live preview updates `state.plate.merged_seams`
        //    and sets `state.plate.preview = true` before MouseUp. Releasing must emit `SeamBevel`
        //    (commit), NEVER `SeamBevelPreview(None)` (cancel/revert on deselect).
        let seam_val = test.root.widget(&test.cx, ids!(model_ui.context.seam_bar.seam_val));
        let seam_val_rect = seam_val.area().rect(&test.cx);
        let start = seam_val_rect.pos + seam_val_rect.size * 0.5;
        let mut t = 1.0;
        let _ = dispatch_part_actions(&mut test, Event::MouseDown(MouseDownEvent { abs: start, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        t += 0.02;
        let _ = dispatch_part_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: dvec2(start.x + 8.0, start.y), lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        t += 0.02;
        let move_acts = dispatch_part_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: dvec2(start.x + 60.0, start.y), lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        let preview_val = move_acts
            .iter()
            .rev()
            .find_map(|a| match a {
                PartAction::SeamBevelPreview(Some((inst, v, false))) if inst == "merge1" => Some(*v),
                _ => None,
            })
            .expect("scrubbing seam_val emits live SeamBevelPreview");
        assert!(preview_val > 1.0, "expected positive seam preview value, got {preview_val}");

        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = true;
            s.plate.revision += 1;
            s.plate.merged_seams[0].value = preview_val;
        }
        test.draw_incremental(size);
        t += 0.02;
        let up_acts = dispatch_part_actions(&mut test, Event::MouseUp(MouseUpEvent { abs: dvec2(start.x + 60.0, start.y), button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: t }));
        assert!(
            up_acts.iter().any(|a| matches!(a, PartAction::SeamBevel { instance, value, chamfer: false } if instance == "merge1" && (*value - preview_val).abs() < 1e-6)),
            "releasing seam_val after live preview must commit SeamBevel({preview_val}), got {up_acts:?}"
        );
        assert!(
            !up_acts.iter().any(|a| matches!(a, PartAction::SeamBevelPreview(None))),
            "releasing seam_val after live preview must not cancel preview, got {up_acts:?}"
        );

        // 2. Switching Round -> Chamfer while preview is still active commits SeamBevel(chamfer: true).
        let ch_rect = test.root.widget(&test.cx, ids!(model_ui.context.seam_bar.seam_chamfer)).area().rect(&test.cx);
        let ch_pt = ch_rect.pos + ch_rect.size * 0.5;
        t += 0.1;
        let _ = dispatch_part_actions(&mut test, Event::MouseDown(MouseDownEvent { abs: ch_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        t += 0.02;
        let ch_acts = dispatch_part_actions(&mut test, Event::MouseUp(MouseUpEvent { abs: ch_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: t }));
        assert!(
            ch_acts.iter().any(|a| matches!(a, PartAction::SeamBevel { instance, value, chamfer: true } if instance == "merge1" && (*value - preview_val).abs() < 1e-6)),
            "clicking Chamfer radio button commits SeamBevel(chamfer: true), got {ch_acts:?}"
        );

        // 3. Typing a value in `seam_val` and losing focus AFTER selection is cleared still commits
        //    via `last_seam` rather than dropping the edit on deselect.
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = false;
            s.plate.revision += 1;
            s.plate.merged_seams[0].value = 2.0;
            s.plate.merged_seams[0].chamfer = false;
        }
        test.draw_incremental(size);
        let seam_uid = test.root.value_input(&test.cx, ids!(model_ui.context.seam_bar.seam_val)).widget_uid();
        {
            test.state.borrow_mut().scene_state.selection = Default::default();
        }
        let ended_acts = test.cx.capture_actions(|cx| cx.widget_action(seam_uid, ValueInputAction::Ended(12.5)));
        let deselect_acts = dispatch_part_actions(&mut test, Event::Actions(ended_acts));
        assert!(
            deselect_acts.iter().any(|a| matches!(a, PartAction::SeamBevel { instance, value, chamfer: false } if instance == "merge1" && (*value - 12.5).abs() < 1e-6)),
            "seam_val focus-loss commit after deselect must still emit SeamBevel(12.5), got {deselect_acts:?}"
        );

        // 4. 3D cyan seam handle drag (`tools/merge.rs`) with GizmoMode::Move active: when a live
        //    preview arrives mid-drag and dispatches `ShellAction::SceneUpdated { frame: false }`,
        //    the active drag must NOT be wiped by `reset_for_scene()`; further dragging must keep
        //    tracking and MouseUp must commit `PartAction::SeamBevel`.
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = false;
            s.plate.revision += 1;
            s.plate.merged_seams[0].value = 0.0;
            s.plate.merged_seams[0].chamfer = false;
            s.ui.gizmo = GizmoMode::Move;
            s.scene_state.select_only(el);
        }
        test.draw_sized(size);
        let vp_rect = test.root.widget(&test.cx, ids!(viewport)).area().rect(&test.cx);
        let knob = {
            let s = test.state.borrow();
            crate::tools::merge::seam_knob(&s, vp_rect, PaneId::default(), &crate::tools::merge::draft())
                .expect("3D seam knob visible")
        };
        t += 0.1;
        let _ = dispatch_part_actions(&mut test, Event::MouseDown(MouseDownEvent { abs: knob.at, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        assert!(crate::tools::merge::draft().drag.is_some(), "pressing 3D seam knob starts drag");
        t += 0.02;
        let to1 = knob.at + knob.dir * 20.0;
        let m3_acts = dispatch_part_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: to1, lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        let (v3, ch3) = m3_acts
            .iter()
            .rev()
            .find_map(|a| match a {
                PartAction::SeamBevelPreview(Some((inst, v, ch))) if inst == "merge1" => Some((*v, *ch)),
                _ => None,
            })
            .expect("3D seam handle drag emits first live preview");
        // Simulate real app `show_preview_plate` -> `ShellAction::SceneUpdated { frame: false }` -> `tools::apply`.
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = true;
            s.plate.revision += 1;
            s.plate.merged_seams[0].value = v3;
            s.plate.merged_seams[0].chamfer = ch3;
            let preview_scene = std::sync::Arc::new(crate::model::Scene::empty());
            crate::tools::apply(&mut test.cx, &mut s, &ShellAction::SceneUpdated { scene: preview_scene, frame: false });
        }
        assert!(
            crate::tools::merge::draft().drag.is_some(),
            "live preview SceneUpdated must preserve active 3D seam drag"
        );
        test.draw_incremental(size);
        t += 0.02;
        let to2 = knob.at + knob.dir * 45.0;
        let m3_acts2 = dispatch_part_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: to2, lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        let (v4, ch4) = m3_acts2
            .iter()
            .rev()
            .find_map(|a| match a {
                PartAction::SeamBevelPreview(Some((inst, v, ch))) if inst == "merge1" => Some((*v, *ch)),
                _ => None,
            })
            .expect("3D seam handle keeps emitting live previews after SceneUpdated");
        assert!(v4 > v3, "dragging further after SceneUpdated increases bevel ({v3} -> {v4})");
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = true;
            s.plate.revision += 1;
            s.plate.merged_seams[0].value = v4;
            s.plate.merged_seams[0].chamfer = ch4;
            let preview_scene = std::sync::Arc::new(crate::model::Scene::empty());
            crate::tools::apply(&mut test.cx, &mut s, &ShellAction::SceneUpdated { scene: preview_scene, frame: false });
        }
        test.draw_incremental(size);
        t += 0.02;
        let u3_acts = dispatch_part_actions(&mut test, Event::MouseUp(MouseUpEvent { abs: to2, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: t }));
        assert!(
            u3_acts.iter().any(|a| matches!(a, PartAction::SeamBevel { instance, value, chamfer } if instance == "merge1" && (*value - v4).abs() < 1e-6 && *chamfer == ch4)),
            "releasing 3D seam handle after live preview SceneUpdated must commit SeamBevel({v4}), got {u3_acts:?}"
        );
        assert!(crate::tools::merge::draft().drag.is_none(), "drag clears cleanly on MouseUp");
    }

    #[test]
    fn bevel_bar_drag_commits_after_live_preview_and_negative_chamfer_does_not_oscillate() {
        use crate::ui::shell::tests::PartTest;

        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::merge::cancel_overlap_pick(&mut test.cx);

        let el = ElementId(7);
        let base_make = SketchMake::Extrude {
            of: "spline1".into(),
            height: 30.0,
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
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.ui.gizmo = GizmoMode::Off;
            s.ui.part_sidebar = false;
            s.ui.part_side_offered = false;
            s.ui.parts_side_offered = false;
            s.plate.sketches.push(SketchSpline {
                instance: "sketch1".into(),
                name: "spline1".into(),
                z: 0.0,
                points: vec![[80.0, 80.0], [120.0, 80.0], [120.0, 120.0], [80.0, 120.0]],
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: None,
                project: None,
            });
            s.plate.sketch_solids.push(("sketch1".into(), "extrude1".into(), base_make.clone()));
            s.plate.parts.push(PlatePart {
                element: Some(el),
                object: "sketch1/extrude1".into(),
                script: "sketch1".into(),
                name: "extrude1".into(),
                ..Default::default()
            });
            s.plate.revision = 1;
            s.scene_state.select_only(el);
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let size = dvec2(1280.0, 820.0);
        test.draw_sized(size);

        let mut last_down: Option<(Event, Area)> = None;
        let mut dispatch_part_actions = |test: &mut PartTest, ev: Event| -> Vec<PartAction> {
            let mut all = Vec::new();
            if let Event::MouseDown(e) = &ev {
                test.cx.fingers.first_mouse_button = Some((e.button, e.window_id));
            }
            let acts = test.cx.capture_actions(|cx| {
                test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            });
            if let Event::MouseDown(e) = &ev {
                let claimed = e.handled.get();
                last_down = Some((ev, claimed));
            } else if matches!(ev, Event::MouseUp(_)) {
                if let Some((down, claimed)) = last_down.take() {
                    down.unhandle(&mut test.cx, &claimed);
                }
                test.cx.fingers.first_mouse_button = None;
            }
            let mut queue = acts;
            for _ in 0..3 {
                if queue.is_empty() {
                    break;
                }
                let next = test.cx.capture_actions(|cx| {
                    let aev = Event::Actions(queue);
                    test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    if let Event::Actions(ref inner) = aev {
                        for a in inner {
                            if let Some(pa) = a.downcast_ref::<PartAction>() {
                                all.push(pa.clone());
                            }
                        }
                    }
                });
                queue = next;
            }
            all
        };

        // 1. Positive drag on `ex_top` (round bevel): live preview updates `sketch_solids` and
        //    sets `state.plate.preview = true`. MouseUp must commit `SketchRemake` (NOT `SketchPreview(None)`).
        let ex_top_rect = test.root.widget(&test.cx, ids!(model_ui.context.bevel_bar.ex_top)).area().rect(&test.cx);
        let es = ex_top_rect.pos + ex_top_rect.size * 0.5;
        let mut t = 1.0;
        let _ = dispatch_part_actions(&mut test, Event::MouseDown(MouseDownEvent { abs: es, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        t += 0.02;
        let _ = dispatch_part_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: dvec2(es.x + 8.0, es.y), lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        t += 0.02;
        let ex_move = dispatch_part_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: dvec2(es.x + 50.0, es.y), lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        let preview_make = ex_move
            .iter()
            .rev()
            .find_map(|a| match a {
                PartAction::SketchPreview(Some(live)) => live.remake.as_ref().map(|(_, m)| m.clone()),
                _ => None,
            })
            .expect("dragging ex_top emits live SketchPreview");
        let preview_top = match &preview_make {
            SketchMake::Extrude { top, top_chamfer: false, .. } => *top,
            other => panic!("expected round bevel preview, got {other:?}"),
        };
        assert!(preview_top > 0.5);
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = true;
            s.plate.revision += 1;
            s.plate.sketch_solids[0].2 = preview_make;
        }
        test.draw_incremental(size);
        t += 0.02;
        let ex_up = dispatch_part_actions(&mut test, Event::MouseUp(MouseUpEvent { abs: dvec2(es.x + 50.0, es.y), button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: t }));
        assert!(
            ex_up.iter().any(|a| matches!(a, PartAction::SketchRemake { instance, name, make: SketchMake::Extrude { top, top_chamfer: false, .. } } if instance == "sketch1" && name == "extrude1" && (*top - preview_top).abs() < 1e-6)),
            "releasing ex_top after live preview must commit SketchRemake({preview_top}), got {ex_up:?}"
        );
        assert!(
            !ex_up.iter().any(|a| matches!(a, PartAction::SketchPreview(None))),
            "releasing ex_top after live preview must not cancel preview, got {ex_up:?}"
        );

        // 2. Negative drag on `ex_top` (flipping round bevel -> chamfer): after the first preview
        //    flips `state.plate.sketch_solids[0].top_chamfer = true`, dragging further negative
        //    must stay a chamfer (`top_chamfer == true`) and commit `top_chamfer == true` on release.
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = false;
            s.plate.revision += 1;
            s.plate.sketch_solids[0].2 = base_make.clone();
        }
        test.draw_incremental(size);
        t += 0.1;
        let _ = dispatch_part_actions(&mut test, Event::MouseDown(MouseDownEvent { abs: es, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        t += 0.02;
        let _ = dispatch_part_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: dvec2(es.x - 8.0, es.y), lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        t += 0.02;
        let neg1 = dispatch_part_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: dvec2(es.x - 30.0, es.y), lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        let make1 = neg1
            .iter()
            .rev()
            .find_map(|a| match a {
                PartAction::SketchPreview(Some(live)) => live.remake.as_ref().map(|(_, m)| m.clone()),
                _ => None,
            })
            .expect("first negative drag step emits chamfer preview");
        assert!(
            matches!(make1, SketchMake::Extrude { top, top_chamfer: true, .. } if top > 0.2),
            "first negative step must select top_chamfer=true, got {make1:?}"
        );
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = true;
            s.plate.revision += 1;
            s.plate.sketch_solids[0].2 = make1;
        }
        test.draw_incremental(size);
        t += 0.02;
        let neg2 = dispatch_part_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: dvec2(es.x - 65.0, es.y), lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        let make2 = neg2
            .iter()
            .rev()
            .find_map(|a| match a {
                PartAction::SketchPreview(Some(live)) => live.remake.as_ref().map(|(_, m)| m.clone()),
                _ => None,
            })
            .expect("second negative drag step emits chamfer preview");
        let chamfer_val = match &make2 {
            SketchMake::Extrude { top, top_chamfer: true, .. } => *top,
            other => panic!("continuing negative drag must stay top_chamfer=true without oscillating, got {other:?}"),
        };
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = true;
            s.plate.revision += 1;
            s.plate.sketch_solids[0].2 = make2;
        }
        test.draw_incremental(size);
        t += 0.02;
        let neg_up = dispatch_part_actions(&mut test, Event::MouseUp(MouseUpEvent { abs: dvec2(es.x - 65.0, es.y), button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: t }));
        assert!(
            neg_up.iter().any(|a| matches!(a, PartAction::SketchRemake { instance, name, make: SketchMake::Extrude { top, top_chamfer: true, .. } } if instance == "sketch1" && name == "extrude1" && (*top - chamfer_val).abs() < 1e-6)),
            "releasing negative ex_top drag must commit top_chamfer=true ({chamfer_val}), got {neg_up:?}"
        );

        // 3. Focus-loss commit on `ex_bottom` after selection is cleared still emits SketchRemake.
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = false;
            s.plate.revision += 1;
            s.plate.sketch_solids[0].2 = base_make;
        }
        test.draw_incremental(size);
        let ex_bot_uid = test.root.value_input(&test.cx, ids!(model_ui.context.bevel_bar.ex_bottom)).widget_uid();
        test.state.borrow_mut().scene_state.selection = Default::default();
        let ended_acts = test.cx.capture_actions(|cx| cx.widget_action(ex_bot_uid, ValueInputAction::Ended(-3.5)));
        let deselect_acts = dispatch_part_actions(&mut test, Event::Actions(ended_acts));
        assert!(
            deselect_acts.iter().any(|a| matches!(a, PartAction::SketchRemake { instance, name, make: SketchMake::Extrude { bottom, bottom_chamfer: true, .. } } if instance == "sketch1" && name == "extrude1" && (*bottom - 3.5).abs() < 1e-6)),
            "ex_bottom focus-loss commit after deselect must still emit SketchRemake(bottom=3.5, chamfer=true), got {deselect_acts:?}"
        );
    }

    #[test]
    fn param_panel_seam_drag_and_deselect_focus_loss_commit() {
        use crate::params::{ParamAction, ParamKind, ParamValue, ParamView, PartParamsView};
        use crate::ui::shell::tests::PartTest;
        use std::sync::Arc;

        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        crate::tools::merge::cancel_overlap_pick(&mut test.cx);

        let el = ElementId(11);
        let make_params = |val: f64| {
            Arc::new(PartParamsView {
                object: "merge1/merged".into(),
                params: vec![ParamView {
                    key: "merge1/merged_seam".into(),
                    label: "Intersection bevel".into(),
                    group: "merged".into(),
                    kind: ParamKind::Length,
                    unit: "mm".into(),
                    value: ParamValue::Num(val),
                    min: -40.0,
                    max: 40.0,
                    limits: [Some(-40.0), Some(40.0)],
                    step: 0.2,
                    declared: true,
                    objects: vec!["merge1/merged".into()],
                    ..Default::default()
                }],
                ..Default::default()
            })
        };

        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.ui.part_sidebar = true;
            s.ui.part_side_offered = true;
            s.ui.parts_side_offered = false;
            s.plate.revision = 1;
            s.plate.parts.push(PlatePart {
                object: "merge1/merged".into(),
                script: "merge1".into(),
                name: "merged".into(),
                element: Some(el),
                ..Default::default()
            });
            s.params.parts = vec![make_params(0.0)];
            s.scene_state.select_only(el);
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let size = dvec2(1280.0, 820.0);
        test.draw_sized(size);

        // Ensure the Part sidebar's Parameters section is open so the row is clickable.
        let part = test.root.widget(&test.cx, ids!(model_ui.part_side.part_room.part_card.side_body.part));
        part.widget(&test.cx, ids!(body.rest.transform_slot.transform))
            .as_prop_section()
            .set_is_open(&mut test.cx, false, Animate::No);
        part.widget(&test.cx, ids!(body.rest.params_slot.params))
            .as_prop_section()
            .set_is_open(&mut test.cx, true, Animate::No);
        test.draw_sized(size);
        test.draw_incremental(size);

        let mut last_down: Option<(Event, Area)> = None;
        let mut dispatch_param_actions = |test: &mut PartTest, ev: Event| -> Vec<ParamAction> {
            let mut all = Vec::new();
            if let Event::MouseDown(e) = &ev {
                test.cx.fingers.first_mouse_button = Some((e.button, e.window_id));
            }
            let acts = test.cx.capture_actions(|cx| {
                test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            });
            if let Event::MouseDown(e) = &ev {
                let claimed = e.handled.get();
                last_down = Some((ev, claimed));
            } else if matches!(ev, Event::MouseUp(_)) {
                if let Some((down, claimed)) = last_down.take() {
                    down.unhandle(&mut test.cx, &claimed);
                }
                test.cx.fingers.first_mouse_button = None;
            }
            let mut queue = acts;
            for _ in 0..3 {
                if queue.is_empty() {
                    break;
                }
                let next = test.cx.capture_actions(|cx| {
                    let aev = Event::Actions(queue);
                    test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    if let Event::Actions(ref inner) = aev {
                        for a in inner {
                            if let Some(pa) = a.downcast_ref::<ParamAction>() {
                                all.push(pa.clone());
                            }
                        }
                    }
                });
                queue = next;
            }
            all
        };

        // 1. Scrub `Intersection bevel` in the Part sidebar past the panel's right edge while live
        //    preview updates `state.params.parts`; releasing must emit `ParamAction::Commit`.
        let param_panel = part.widget(&test.cx, ids!(body.rest.params_slot.params.panel));
        let param_row_id = live_id!(param).str_append("merge1/merged_seam");
        let num_w = param_panel.widget(&test.cx, &[param_row_id, live_id!(num)]);
        let p_clip = num_w.area().clipped_rect(&test.cx);
        assert!(p_clip.size.x > 20.0 && p_clip.size.y > 10.0, "Intersection bevel input should be laid out: {p_clip:?}");
        let p_start = p_clip.pos + p_clip.size * 0.5;
        let mut t = 1.0;
        let _ = dispatch_param_actions(&mut test, Event::MouseDown(MouseDownEvent { abs: p_start, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        t += 0.02;
        let _ = dispatch_param_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: dvec2(p_start.x + 8.0, p_start.y), lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        t += 0.02;
        let move1 = dispatch_param_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: dvec2(p_start.x + 40.0, p_start.y), lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        let v1 = move1
            .iter()
            .rev()
            .find_map(|a| match a {
                ParamAction::Preview { key, value: ParamValue::Num(v), .. } if key == "merge1/merged_seam" => Some(*v),
                _ => None,
            })
            .expect("dragging Intersection bevel emits ParamAction::Preview");
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = true;
            s.plate.revision += 1;
            s.params.parts = vec![make_params(v1)];
            s.params.dragging = Some(("merge1/merged_seam".into(), ParamValue::Num(v1)));
            s.params.set_pending("merge1/merged_seam", ParamValue::Num(v1));
        }
        test.draw_incremental(size);
        t += 0.02;
        let move2 = dispatch_param_actions(&mut test, Event::MouseMove(MouseMoveEvent { abs: dvec2(p_start.x + 180.0, p_start.y), lock_delta: Default::default(), window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }));
        let v2 = move2
            .iter()
            .rev()
            .find_map(|a| match a {
                ParamAction::Preview { key, value: ParamValue::Num(v), .. } if key == "merge1/merged_seam" => Some(*v),
                _ => None,
            })
            .expect("continuing drag past panel edge still updates preview");
        assert!(v2 > v1, "dragging further right increases value ({v1} -> {v2})");
        t += 0.02;
        let up = dispatch_param_actions(&mut test, Event::MouseUp(MouseUpEvent { abs: dvec2(p_start.x + 180.0, p_start.y), button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: t }));
        assert!(
            up.iter().any(|a| matches!(a, ParamAction::Commit { key, value: ParamValue::Num(v), .. } if key == "merge1/merged_seam" && (*v - v2).abs() < 1e-6)),
            "releasing Intersection bevel drag must emit ParamAction::Commit({v2}), got {up:?}"
        );

        // 2. Focus-loss commit from `FabParamPanel` AFTER the part is deselected still emits
        //    `ParamAction::Commit` via `shown_part` instead of returning early.
        {
            let mut s = test.state.borrow_mut();
            s.plate.preview = false;
            s.params.dragging = None;
            s.params.pending.clear();
            s.params.parts = vec![make_params(0.0)];
        }
        test.draw_incremental(size);
        let num_uid = num_w.widget_uid();
        test.state.borrow_mut().scene_state.selection = Default::default();
        let ended_acts = test.cx.capture_actions(|cx| cx.widget_action(num_uid, ValueInputAction::Ended(9.4)));
        let deselect_acts = dispatch_param_actions(&mut test, Event::Actions(ended_acts));
        assert!(
            deselect_acts.iter().any(|a| matches!(a, ParamAction::Commit { key, value: ParamValue::Num(v), .. } if key == "merge1/merged_seam" && (*v - 9.4).abs() < 1e-6)),
            "FabParamPanel focus-loss commit after deselect must still emit ParamAction::Commit(9.4), got {deselect_acts:?}"
        );
    }

    #[test]
    fn arrange_rail_button_only_shows_in_print_workflow() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetModeling(true));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let size = dvec2(1280.0, 800.0);
        test.draw_sized(size);

        let tv = test.root.view(&test.cx, ids!(model_ui.left.tools));
        assert!(tv.widget(&test.cx, ids!(arrange_tip)).is_empty(), "Arrange button removed from tool rail");
        assert!(tv.widget(&test.cx, ids!(shape_tip)).is_empty(), "Edit shape button removed from tool rail");
        assert!(tv.widget(&test.cx, ids!(t_shape)).is_empty(), "t_shape button removed from tool rail");
        assert!(!tv.widget(&test.cx, ids!(arrange_sep)).visible(), "Print separator hidden in Design modeling workflow");
        assert!(!tv.widget(&test.cx, ids!(settings_here_tip)).visible(), "Print settings hidden in Design modeling workflow");
        assert!(!tv.widget(&test.cx, ids!(no_trees_tip)).visible(), "No trees hidden in Design modeling workflow");
        assert!(tv.widget(&test.cx, ids!(rail_sep_create)).visible(), "Create separator visible in Design mode");
        for id in [ids!(line_tip), ids!(sketch_tip), ids!(text_tip), ids!(prim_tip), ids!(image_tip), ids!(paint_tip), ids!(sculpt_tip), ids!(force_tip), ids!(array_tip)] {
            assert!(tv.widget(&test.cx, id).visible(), "modeling tool {id:?} visible in Design mode");
        }
        assert!(crate::tools::sketch::editing(&test.state.borrow()), "sketches are editable in Design modeling view");
        // X-Ray lives in the View options flyout, not redundantly in the top bar.
        assert!(test.root.widget(&test.cx, ids!(render_row.modes_row.xray_toggle)).is_empty(), "redundant X-Ray toggle removed from top bar");
        assert!(!test.root.view(&test.cx, ids!(view_flyout.options_card)).radio_button(&test.cx, ids!(o_xray)).is_empty(), "X-Ray tile stays in View options flyout");

        // Force mode while still in Design modeling keeps Print settings and No trees hidden.
        test.state.borrow_mut().apply_core(&ShellAction::SetRenderMode(RenderMode::Force));
        test.draw_sized(size);
        assert!(!tv.widget(&test.cx, ids!(settings_here_tip)).visible(), "Print settings still hidden in Design Force");
        assert!(!tv.widget(&test.cx, ids!(no_trees_tip)).visible(), "No trees still hidden in Design Force");
        test.state.borrow_mut().apply_core(&ShellAction::SetRenderMode(RenderMode::Field));

        // Entering Sliced render mode transitions from Design to Print: Print tools (including No trees) appear and modeling/Paint hide.
        test.state.borrow_mut().apply_core(&ShellAction::SetRenderMode(RenderMode::Slice));
        test.draw_sized(size);
        assert!(!test.state.borrow().modeling(), "Sliced render mode enters Print workflow");
        assert!(!crate::tools::sketch::editing(&test.state.borrow()), "sketches are hidden and non-editable in Print view");
        assert!(tv.widget(&test.cx, ids!(settings_here_tip)).visible(), "Print settings shown in Print Sliced");
        assert!(tv.widget(&test.cx, ids!(no_trees_tip)).visible(), "No trees shown in Print Sliced");
        assert!(!tv.widget(&test.cx, ids!(rail_sep_create)).visible(), "Create separator hidden in Print mode");
        for id in [ids!(line_tip), ids!(sketch_tip), ids!(text_tip), ids!(prim_tip), ids!(image_tip), ids!(paint_tip), ids!(sculpt_tip), ids!(force_tip), ids!(array_tip)] {
            assert!(!tv.widget(&test.cx, id).visible(), "modeling/Paint tool {id:?} hidden in Print Sliced");
        }

        // Returning to Normal while still in Print workflow: Print settings stay visible, No trees hides, modeling & Paint stay hidden.
        test.state.borrow_mut().apply_core(&ShellAction::SetRenderMode(RenderMode::Field));
        test.draw_sized(size);
        assert!(tv.widget(&test.cx, ids!(arrange_sep)).visible(), "Print separator shown in Print workflow");
        assert!(tv.widget(&test.cx, ids!(settings_here_tip)).visible(), "Print settings shown in Print workflow");
        assert!(!tv.widget(&test.cx, ids!(no_trees_tip)).visible(), "No trees hidden in Print Normal");
        for id in [ids!(line_tip), ids!(sketch_tip), ids!(text_tip), ids!(prim_tip), ids!(image_tip), ids!(paint_tip), ids!(sculpt_tip), ids!(force_tip), ids!(array_tip)] {
            assert!(!tv.widget(&test.cx, id).visible(), "modeling/Paint tool {id:?} hidden in Print mode");
        }
        assert!(!tv.widget(&test.cx, ids!(rail_sep_inspect)).visible(), "Inspect separator hidden in Print mode");
        for id in [ids!(section_tip), ids!(measure_tip)] {
            assert!(tv.widget(&test.cx, id).visible(), "shared print/inspect tool {id:?} visible in Print mode");
        }
        assert!(!crate::tools::sketch::editing(&test.state.borrow()), "sketches stay hidden/non-editable in Print Normal");

        test.state.borrow_mut().apply_core(&ShellAction::SetModeling(true));
        test.draw_sized(size);
        assert!(!tv.widget(&test.cx, ids!(settings_here_tip)).visible(), "Print settings hides again in Design");
        assert!(tv.widget(&test.cx, ids!(paint_tip)).visible(), "Paint tool returns in Design");
    }

    #[test]
    fn contextual_toolbar_wraps_and_never_overlaps_right_sidebar() {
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
            s.apply_core(&ShellAction::SetModeling(true));
            s.apply_core(&ShellAction::SetTool(Tool::Select));
            s.ui.parts_side_offered = true;
            s.ui.parts_sidebar = true;
            s.plate.sketches.push(SketchSpline {
                instance: "sketch1".into(),
                name: "open1".into(),
                z: 0.0,
                points: vec![[0.0, 0.0], [20.0, 10.0], [40.0, 0.0]],
                smooth: true,
                closed: false,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: None,
                project: None,
            });
        }
        crate::tools::sketch::edit(&mut test.cx, |d| {
            d.selected = vec![("sketch1".into(), "open1".into())];
        });
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;

        // Narrow/medium viewport where a single-row spline_bar would otherwise overlap the right sidebar.
        test.draw_sized(dvec2(720.0, 760.0));
        let sp = test.root.widget(&test.cx, ids!(model_ui.context.spline_bar));
        let sp_rect = sp.area().rect(&test.cx);
        let side_rect = test.root.view(&test.cx, ids!(model_ui.part_side.part_room.part_card)).area().rect(&test.cx);
        let rail_rect = test.root.view(&test.cx, ids!(model_ui.left.tools)).area().rect(&test.cx);
        assert!(sp.visible(), "spline_bar is visible");
        assert!(
            sp_rect.pos.x + sp_rect.size.x <= side_rect.pos.x - 9.5,
            "contextual toolbar must stay strictly left of sidebar: bar={sp_rect:?} side={side_rect:?}"
        );
        assert!(
            sp_rect.pos.x >= rail_rect.pos.x + rail_rect.size.x + 9.5,
            "contextual toolbar must stay strictly right of left tool rail: bar={sp_rect:?} rail={rail_rect:?}"
        );
        let extrude_rect = sp.button(&test.cx, ids!(sp_extrude)).area().rect(&test.cx);
        let array_rect = sp.button(&test.cx, ids!(sp_array)).area().rect(&test.cx);
        assert!(
            sp_rect.size.y >= 42.0 && array_rect.pos.y > extrude_rect.pos.y + 16.0,
            "contextual toolbar wraps onto multiple rows when space is constrained: bar={sp_rect:?} extrude={extrude_rect:?} array={array_rect:?}"
        );
        assert!(
            array_rect.pos.x + array_rect.size.x <= sp_rect.pos.x + sp_rect.size.x + 0.5,
            "wrapped button remains inside contextual toolbar card: array={array_rect:?} bar={sp_rect:?}"
        );

        // Wide viewport where everything fits on a single row: collapses back to one line and still clears sidebar.
        test.draw_sized(dvec2(1800.0, 760.0));
        let wide_sp = sp.area().rect(&test.cx);
        let wide_side = test.root.view(&test.cx, ids!(model_ui.part_side.part_room.part_card)).area().rect(&test.cx);
        assert!(
            wide_sp.size.y < 34.0,
            "contextual toolbar returns to a single row when wide enough: wide_sp={wide_sp:?}"
        );
        assert!(
            wide_sp.pos.x + wide_sp.size.x <= wide_side.pos.x - 9.5,
            "wide contextual toolbar still stays clear of sidebar: bar={wide_sp:?} side={wide_side:?}"
        );

        // Narrow viewport with Measure bar's nested FabButtonGroup (Base.Line): wraps inside bar without overlapping sidebar.
        crate::tools::sketch::edit(&mut test.cx, |d| *d = Default::default());
        test.state.borrow_mut().apply_core(&ShellAction::SetTool(Tool::Measure(MeasureKind::Distance)));
        test.draw_sized(dvec2(620.0, 760.0));
        let mb = test.root.widget(&test.cx, ids!(model_ui.context.measure_bar));
        let mb_rect = mb.area().rect(&test.cx);
        let narrow_side = test.root.view(&test.cx, ids!(model_ui.part_side.part_room.part_card)).area().rect(&test.cx);
        assert!(mb.visible(), "measure_bar is visible");
        assert!(
            mb_rect.pos.x + mb_rect.size.x <= narrow_side.pos.x - 9.5,
            "narrow measure_bar with nested FabButtonGroup must not overlap sidebar: bar={mb_rect:?} side={narrow_side:?}"
        );
        let dist_rect = mb.widget(&test.cx, ids!(m_dist)).area().rect(&test.cx);
        let fit_rect = mb.widget(&test.cx, ids!(m_fit)).area().rect(&test.cx);
        assert!(
            mb_rect.size.y >= 44.0 && fit_rect.pos.y > dist_rect.pos.y + 14.0,
            "measure_bar nested FabButtonGroup wraps onto multiple rows when narrow: bar={mb_rect:?} dist={dist_rect:?} fit={fit_rect:?}"
        );
    }

    #[test]
    fn tab_toolbar_auto_arrange_toggle_encodes_state_in_print_and_hides_in_design() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetModeling(true));
            s.plate.parts.push(PlatePart {
                object: "box1/box1".into(),
                script: "box1".into(),
                file: "box1.cad.splash".into(),
                name: "box1".into(),
                ..Default::default()
            });
            s.plate.auto_arranged = 1;
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let size = dvec2(1280.0, 800.0);
        test.draw_sized(size);

        let aa_tip = test.root.widget(&test.cx, ids!(render_row.modes_row.auto_arrange_tip));
        let aa_btn = test.root.radio_button(&test.cx, ids!(render_row.modes_row.auto_arrange_toggle));
        assert!(!aa_tip.visible(), "Auto-arrange toggle hidden in Design mode even if plate has unplaced parts");
        assert!(
            !FabStage::context_menu(&test.state.borrow(), false, None, false, None).iter().any(|i| i.id == live_id!(ctx_arrange)),
            "Arrange plate omitted from viewport context menu in Design mode"
        );

        // Switch to Print mode with 1 auto-arranged part: toggle appears and is visibly active.
        test.state.borrow_mut().apply_core(&ShellAction::SetModeling(false));
        test.draw_sized(size);
        assert!(aa_tip.visible(), "Auto-arrange toggle visible in Print mode");
        assert!(aa_btn.active(&test.cx), "Auto-arrange toggle encodes active state when parts are auto-arranged");
        assert!(
            FabStage::context_menu(&test.state.borrow(), false, None, false, None).iter().any(|i| i.id == live_id!(ctx_arrange)),
            "Arrange plate present in viewport context menu in Print mode"
        );

        // Clicking active Auto-arrange emits PartAction::PinArranged to freeze current positions.
        let click_auto_arrange = |test: &mut PartTest| -> Vec<PartAction> {
            let rect = test.root.radio_button(&test.cx, ids!(render_row.modes_row.auto_arrange_toggle)).area().rect(&test.cx);
            let pos = rect.pos + rect.size * 0.5;
            let mut out = Vec::new();
            for (t, ev) in [
                (1.0, Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 1.0 })),
                (1.01, Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 1.01 })),
            ] {
                let _ = t;
                let acts = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !acts.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(acts);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    for a in follow {
                        if let Some(pa) = a.downcast_ref::<PartAction>() {
                            out.push(pa.clone());
                        }
                    }
                }
            }
            out
        };
        let off_acts = click_auto_arrange(&mut test);
        assert!(
            off_acts.iter().any(|a| matches!(a, PartAction::PinArranged)),
            "clicking active Auto-arrange emits PartAction::PinArranged, got {off_acts:?}"
        );

        // Once pinned (`auto_arranged == 0`), toggle shows inactive and clicking emits PartAction::Arrange.
        test.state.borrow_mut().plate.auto_arranged = 0;
        test.draw_sized(size);
        assert!(aa_tip.visible(), "Auto-arrange toggle stays visible in Print mode when off");
        assert!(!aa_btn.active(&test.cx), "Auto-arrange toggle shows inactive when all parts are pinned");
        let on_acts = click_auto_arrange(&mut test);
        assert!(
            on_acts.iter().any(|a| matches!(a, PartAction::Arrange)),
            "clicking inactive Auto-arrange emits PartAction::Arrange, got {on_acts:?}"
        );

        // Returning to Design mode hides the toggle again.
        test.state.borrow_mut().apply_core(&ShellAction::SetModeling(true));
        test.draw_sized(size);
        assert!(!aa_tip.visible(), "Auto-arrange toggle hides again when returning to Design mode");
    }

    #[test]
    fn mechanics_keeps_print_mode_group_and_toolbar_toggle_labels_are_centered() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetModeling(false));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let size = dvec2(1400.0, 800.0);
        test.draw_sized(size);

        // Verify icon+label toolbar buttons actually draw both icon and text centered vertically.
        for path in [
            ids!(render_row.modes_row.auto_arrange_toggle).as_slice(),
            ids!(render_row.modes_row.mode_group.sub_print.pm_mechanics).as_slice(),
        ] {
            let rb = test.root.radio_button(&test.cx, path);
            let btn_rect = rb.area().rect(&test.cx);
            let inner = rb.borrow().expect("toolbar toggle exists");
            let icon_rect = inner.draw_icon_area().rect(&test.cx);
            let text_rect = inner.draw_text_area().rect(&test.cx);
            assert!(btn_rect.size.y >= 17.5 && text_rect.size.y > 4.0, "{path:?} drawn: btn={btn_rect:?} text={text_rect:?}");
            assert!(
                (icon_rect.center().y - btn_rect.center().y).abs() <= 1.5,
                "{path:?} icon vertically centered: icon={icon_rect:?} btn={btn_rect:?}"
            );
            assert!(
                (text_rect.center().y - btn_rect.center().y).abs() <= 2.0,
                "{path:?} text vertically centered: text={text_rect:?} btn={btn_rect:?}"
            );
        }
        let print_mg_rect = test.root.view(&test.cx, ids!(render_row.modes_row.mode_group)).area().rect(&test.cx);

        // Switch into Mechanics mode: the Mechanics strip keeps the shared leftmost mode button
        // group with Print's sub-group (Plate / Test prints / Monitor / Mechanics) expanded at the
        // exact same origin, and its Mechanics button also centers its icon and text vertically.
        test.state.borrow_mut().apply_core(&ShellAction::SetPlateMode(PlateMode::Mechanics));
        test.draw_sized(size);
        let mmg = test.root.view(&test.cx, ids!(mechanics_ui.actions.mode_group));
        let mpm = mmg.view(&test.cx, ids!(sub_print));
        assert!(test.root.view(&test.cx, ids!(mechanics_ui)).visible(), "mechanics UI visible");
        assert!(mpm.visible(), "Print sub-mode group stays visible in Mechanics");
        assert!(mpm.radio_button(&test.cx, ids!(pm_mechanics)).active(&test.cx), "Mechanics tab active in Mechanics");
        assert!(!mpm.radio_button(&test.cx, ids!(pm_plate)).active(&test.cx), "Plate tab inactive in Mechanics");
        let mech_mg_rect = mmg.area().rect(&test.cx);
        assert!(
            (mech_mg_rect.pos.x - print_mg_rect.pos.x).abs() < 0.5 && (mech_mg_rect.pos.y - print_mg_rect.pos.y).abs() < 0.5,
            "mode_group stays pinned at identical toolbar coordinates in Mechanics: print={print_mg_rect:?} mech={mech_mg_rect:?}"
        );
        {
            let rb = mpm.radio_button(&test.cx, ids!(pm_mechanics));
            let btn_rect = rb.area().rect(&test.cx);
            let inner = rb.borrow().expect("mechanics pm_mechanics exists");
            let icon_rect = inner.draw_icon_area().rect(&test.cx);
            let text_rect = inner.draw_text_area().rect(&test.cx);
            assert!((icon_rect.center().y - btn_rect.center().y).abs() <= 1.5, "Mechanics icon centered: icon={icon_rect:?} btn={btn_rect:?}");
            assert!((text_rect.center().y - btn_rect.center().y).abs() <= 2.0, "Mechanics text centered: text={text_rect:?} btn={btn_rect:?}");
        }

        // Clicking Plate in the Mechanics print sub-group returns cleanly to PlateMode::Design.
        let plate_rect = mpm.radio_button(&test.cx, ids!(pm_plate)).area().rect(&test.cx);
        let pos = plate_rect.pos + plate_rect.size * 0.5;
        let mut returned_to_plate = false;
        for ev in [
            Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 2.0 }),
            Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 2.01 }),
        ] {
            let acts = test.cx.capture_actions(|cx| {
                test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            });
            if !acts.is_empty() {
                let follow = test.cx.capture_actions(|cx| {
                    let aev = Event::Actions(acts);
                    test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                returned_to_plate |= follow.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetPlateMode(PlateMode::Design))));
            }
        }
        assert!(returned_to_plate, "clicking Plate in Mechanics mode returns to PlateMode::Design");
    }

    #[test]
    fn mode_button_group_sits_left_of_modify_with_vr_and_drives_print_and_product_submodes() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.scene = std::sync::Arc::new(Scene::from_model(crate::model::fixture::parts(), &mut |_| {}));
            let part = s.scene.elements[0].id;
            std::sync::Arc::make_mut(&mut s.device.case).insert(part);
            s.device.steps = std::sync::Arc::new(["Place board".into(), "Close lid".into()]);
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetModeling(true));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let size = dvec2(1500.0, 800.0);
        test.draw_sized(size);

        let click_rect = |test: &mut PartTest, rect: Rect, t: f64| -> Vec<Box<dyn ActionTrait>> {
            let pos = rect.pos + rect.size * 0.5;
            let mut out = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: t + 0.01 }),
            ] {
                let acts = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !acts.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(acts);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    out.extend(follow);
                }
            }
            out
        };
        let apply_shell = |test: &mut PartTest, acts: &[Box<dyn ActionTrait>]| {
            let mut s = test.state.borrow_mut();
            for a in acts {
                if let Some(sa) = a.downcast_ref::<ShellAction>() {
                    s.apply_core(sa);
                }
            }
        };

        // 1. In Design mode: mode_group sits leftmost, left of mode_rule (VR), which is left of Modify.
        let mg = test.root.view(&test.cx, ids!(render_row.modes_row.mode_group));
        let vr = test.root.widget(&test.cx, ids!(render_row.modes_row.mode_rule));
        let modify = test.root.widget(&test.cx, ids!(render_row.modes_row.create_card.modify));
        let mg_rect = mg.area().rect(&test.cx);
        let vr_rect = vr.area().rect(&test.cx);
        let mod_rect = modify.area().rect(&test.cx);
        assert!(vr.visible(), "vertical rule separates mode_group from Modify");
        assert!(mg_rect.pos.x + mg_rect.size.x <= vr_rect.pos.x + 0.5, "mode_group left of VR: mg={mg_rect:?} vr={vr_rect:?}");
        assert!(vr_rect.pos.x + vr_rect.size.x <= mod_rect.pos.x + 0.5, "VR left of Modify: vr={vr_rect:?} mod={mod_rect:?}");
        let main_group = mg.view(&test.cx, ids!(main));
        assert!(main_group.radio_button(&test.cx, ids!(m_design)).active(&test.cx), "Design active");
        assert!(!mg.view(&test.cx, ids!(sub_print)).visible(), "Print sub-group hidden in Design");
        assert!(!mg.view(&test.cx, ids!(sub_product)).visible(), "Product sub-group hidden in Design");
        assert!(!test.root.view(&test.cx, ids!(render_row.modes_row.product_bar)).visible(), "product_bar hidden in Design");
        assert!(!test.root.view(&test.cx, ids!(product_ui)).visible(), "product_ui hidden in Design");

        // 2. Clicking Print switches to Print and reveals Print's separate sub-group right of main.
        let print_rect = main_group.radio_button(&test.cx, ids!(m_print)).area().rect(&test.cx);
        let acts = click_rect(&mut test, print_rect, 1.0);
        apply_shell(&mut test, &acts);
        test.draw_sized(size);
        assert!(test.state.borrow().print_mode(), "Print click enters print_mode");
        let print_sub = mg.view(&test.cx, ids!(sub_print));
        assert!(print_sub.visible(), "Print sub-group shows beside main in Print mode");
        let main_rect = main_group.area().rect(&test.cx);
        let psub_rect = print_sub.area().rect(&test.cx);
        assert!(psub_rect.pos.x >= main_rect.pos.x + main_rect.size.x + 5.0,
            "Print sub-group sits as a separate group right of main: main={main_rect:?} sub={psub_rect:?}");
        assert!(print_sub.radio_button(&test.cx, ids!(pm_plate)).active(&test.cx), "Plate active by default in Print");
        assert!(!mg.view(&test.cx, ids!(sub_product)).visible(), "Product sub-group remains hidden in Print");

        // 3. Clicking Product switches to PlateMode::Product, hides Print's sub-group,
        //    reveals Product's separate sub-group (Assembled / Kit), shows Case & Product shot, and sets DEVICE poses.
        let prod_rect = main_group.radio_button(&test.cx, ids!(m_product)).area().rect(&test.cx);
        let acts = click_rect(&mut test, prod_rect, 2.0);
        assert!(
            acts.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetPlateMode(PlateMode::Product)))),
            "clicking Product emits SetPlateMode(Product)"
        );
        apply_shell(&mut test, &acts);
        test.draw_sized(size);
        assert!(test.state.borrow().product_mode(), "state is in product_mode");
        assert!(test.state.borrow().device_shown(), "lead pane shows PoseSetId::DEVICE in Product mode");
        assert!(!mg.view(&test.cx, ids!(sub_print)).visible(), "Print sub-group hides in Product");
        let prod_sub = mg.view(&test.cx, ids!(sub_product));
        assert!(prod_sub.visible(), "Product sub-group shows beside main in Product");
        let prod_sub_rect = prod_sub.area().rect(&test.cx);
        assert!(prod_sub_rect.pos.x >= main_rect.pos.x + main_rect.size.x + 5.0,
            "Product sub-group sits as a separate group right of main: main={main_rect:?} sub={prod_sub_rect:?}");
        assert!(prod_sub.radio_button(&test.cx, ids!(pr_assembled)).active(&test.cx), "Assembled active by default");
        assert!(!test.root.view(&test.cx, ids!(render_row.modes_row.create_card)).visible(), "Modify hides in Product mode");
        assert!(test.root.view(&test.cx, ids!(render_row.modes_row.product_bar)).visible(), "product_bar shows in Product mode");
        assert!(test.root.view(&test.cx, ids!(product_ui)).visible(), "product_ui shows in Product mode");
        assert!(test.root.widget(&test.cx, ids!(product_ui.steps)).visible(), "build steps float visible when steps exist");

        // 4. Clicking Kit, Case, and Product shot toggles device state & traced pane mode.
        let kit_rect = prod_sub.radio_button(&test.cx, ids!(pr_kit)).area().rect(&test.cx);
        let acts = click_rect(&mut test, kit_rect, 3.0);
        apply_shell(&mut test, &acts);
        test.draw_sized(size);
        assert!(test.state.borrow().device.kit, "Kit sub-mode enables device.kit");
        assert!(prod_sub.radio_button(&test.cx, ids!(pr_kit)).active(&test.cx), "Kit active");

        let case_rect = test.root.radio_button(&test.cx, ids!(render_row.modes_row.product_bar.prod_case)).area().rect(&test.cx);
        let acts = click_rect(&mut test, case_rect, 4.0);
        apply_shell(&mut test, &acts);
        let part_id = test.state.borrow().scene.elements[0].id;
        assert!(test.state.borrow().case_hidden_in(PaneId::PLATE_ZERO, part_id), "Case off hides case parts in Product mode");

        let shot_rect = test.root.radio_button(&test.cx, ids!(render_row.modes_row.product_bar.prod_shot)).area().rect(&test.cx);
        let acts = click_rect(&mut test, shot_rect, 5.0);
        apply_shell(&mut test, &acts);
        test.draw_sized(size);
        assert_eq!(test.state.borrow().view.pane(PaneId::PLATE_ZERO).mode, PaneMode::Traced, "Product shot enables Traced pane mode");
        assert!(test.root.widget(&test.cx, ids!(product_ui.shot_row)).visible(), "shot progress row visible when tracing");

        // 5. Clicking Design exits Product cleanly, restores Stage poses & Raster mode, and reveals case parts again.
        let design_rect = mg.radio_button(&test.cx, ids!(m_design)).area().rect(&test.cx);
        let acts = click_rect(&mut test, design_rect, 6.0);
        apply_shell(&mut test, &acts);
        test.draw_sized(size);
        assert!(test.state.borrow().modeling(), "returned to Design modeling mode");
        assert_eq!(test.state.borrow().pane_poses(PaneId::PLATE_ZERO), PanePoses::Stage, "leaving Product restores Stage poses");
        assert_eq!(test.state.borrow().view.pane(PaneId::PLATE_ZERO).mode, PaneMode::Raster, "leaving Product resets Traced back to Raster");
        assert!(!test.state.borrow().case_hidden_in(PaneId::PLATE_ZERO, part_id), "case parts are never hidden outside Product poses");
        assert!(test.root.view(&test.cx, ids!(render_row.modes_row.create_card)).visible(), "Modify returns in Design mode");
    }
    #[test]
    fn product_shot_view_options_exposes_lighting_rigs_and_dof() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        let size = dvec2(1200.0, 760.0);
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        }
        {
            let mut st = test.root.borrow_mut::<FabStage>().unwrap();
            st.bound = true;
            st.options_open = true;
        }
        test.draw_sized(size);

        let card = test.root.view(&test.cx, ids!(view_flyout.options_card));
        assert!(!card.widget(&test.cx, ids!(sec_lighting)).visible(), "Lighting section hidden in Design mode");
        assert!(!card.widget(&test.cx, ids!(sec_dof)).visible(), "DOF section hidden in Design mode");
        assert!(!card.widget(&test.cx, ids!(sec_render)).visible(), "Path tracing section hidden in Design mode");
        assert!(card.widget(&test.cx, ids!(sec_display)).as_prop_section().is_open(&test.cx), "Display & camera open in Design mode");

        // Switch to Product mode: Lighting, Depth of field, and Path tracing appear, with Lighting open by default.
        test.state.borrow_mut().apply_core(&ShellAction::SetPlateMode(PlateMode::Product));
        test.draw_sized(size);
        let sec_lighting = card.widget(&test.cx, ids!(sec_lighting));
        let sec_dof = card.widget(&test.cx, ids!(sec_dof));
        let sec_render = card.widget(&test.cx, ids!(sec_render));
        assert!(sec_lighting.visible(), "Lighting section visible in Product mode");
        assert!(sec_dof.visible(), "DOF section visible in Product mode");
        assert!(sec_render.visible(), "Path tracing section visible in Product mode");
        assert!(sec_lighting.as_prop_section().is_open(&test.cx), "Lighting section opens by default in Product mode");
        assert!(!sec_dof.as_prop_section().is_open(&test.cx), "DOF starts folded by accordion");
        assert!(card.radio_button(&test.cx, ids!(o_rig_three_point)).active(&test.cx), "3-Point light rig active by default");
        assert!(card.radio_button(&test.cx, ids!(o_floor_matte)).active(&test.cx), "Matte studio floor active by default");
        assert!(card.widget(&test.cx, ids!(o_rig_rot_row)).visible(), "Rotation visible for studio light rigs");

        let card_rect = card.area().rect(&test.cx);
        for rig_id in [ids!(o_rig_three_point), ids!(o_rig_diffuse), ids!(o_rig_studio), ids!(o_rig_dramatic), ids!(o_rig_daylight)] {
            let r = card.radio_button(&test.cx, rig_id).area().rect(&test.cx);
            assert!(r.size.x > 10.0 && r.pos.x + r.size.x <= card_rect.pos.x + card_rect.size.x + 1.0,
                "light rig button must fit cleanly inside options_card: {r:?} vs {card_rect:?}");
        }

        let mut click_t = 1.0;
        let click_rect = |test: &mut PartTest, rect: Rect, t: &mut f64| {
            let pos = rect.pos + rect.size * 0.5;
            *t += 0.05;
            let down = Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: *t });
            let up = Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: *t + 0.01 });
            let mut claimed = Area::Empty;
            for ev in [&down, &up] {
                if let Event::MouseDown(e) = ev {
                    test.cx.fingers.first_mouse_button = Some((e.button, e.window_id));
                }
                let actions = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if let Event::MouseDown(e) = ev {
                    claimed = e.handled.get();
                } else if matches!(ev, Event::MouseUp(_)) {
                    down.unhandle(&mut test.cx, &claimed);
                    test.cx.fingers.first_mouse_button = None;
                }
                if !actions.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(actions);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    for a in &follow {
                        if let Some(sa) = a.downcast_ref::<ShellAction>() {
                            test.state.borrow_mut().apply_core(sa);
                        }
                    }
                }
            }
        };
        let settle = |test: &mut PartTest, t: &mut f64| {
            test.draw_sized(size);
            for step in 0..30 {
                *t += 0.02;
                let set: std::collections::HashSet<NextFrame> = (0..=test.cx.next_frame_id()).map(NextFrame).collect();
                let nf = Event::NextFrame(NextFrameEvent { set, time: *t, frame: step as u64 });
                test.root.handle_event(&mut test.cx, &nf, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                test.draw_incremental(size);
            }
            test.draw_sized(size);
        };

        // Pick Diffuse lighting and Reflective studio floor.
        let diffuse_rect = card.radio_button(&test.cx, ids!(o_rig_diffuse)).area().rect(&test.cx);
        click_rect(&mut test, diffuse_rect, &mut click_t);
        test.draw_sized(size);
        assert_eq!(test.state.borrow().view.product_shot.rig, LightRig::Diffuse);
        assert!(card.radio_button(&test.cx, ids!(o_rig_diffuse)).active(&test.cx));

        let refl_rect = card.radio_button(&test.cx, ids!(o_floor_reflective)).area().rect(&test.cx);
        click_rect(&mut test, refl_rect, &mut click_t);
        test.draw_sized(size);
        assert_eq!(test.state.borrow().view.product_shot.floor, StudioFloor::Reflective);

        // Pick Daylight -> hides studio Rotation row.
        let day_rect = card.radio_button(&test.cx, ids!(o_rig_daylight)).area().rect(&test.cx);
        click_rect(&mut test, day_rect, &mut click_t);
        test.draw_sized(size);
        assert_eq!(test.state.borrow().view.product_shot.rig, LightRig::Daylight);
        assert!(!card.widget(&test.cx, ids!(o_rig_rot_row)).visible(), "Rotation row hides in Daylight rig");

        // Expand Depth of field section (folds Lighting).
        let dof_hdr = sec_dof.as_prop_section().header().widget(&test.cx, ids!(hdr)).area().rect(&test.cx);
        click_rect(&mut test, dof_hdr, &mut click_t);
        settle(&mut test, &mut click_t);
        assert!(sec_dof.as_prop_section().is_open(&test.cx), "DOF section opened");
        assert!(!sec_lighting.as_prop_section().is_open(&test.cx), "Lighting section folded by accordion");

        // Clicking an f-stop preset (1.4) automatically enables DOF and sets f_stop = 1.4.
        let f14_rect = card.radio_button(&test.cx, ids!(o_f_14)).area().rect(&test.cx);
        click_rect(&mut test, f14_rect, &mut click_t);
        test.draw_sized(size);
        assert!(test.state.borrow().view.product_shot.dof.enabled, "clicking f/1.4 enables DOF");
        assert!((test.state.borrow().view.product_shot.dof.f_stop - 1.4).abs() < 1e-4);

        // Pick 6 iris blades.
        let b6_rect = card.radio_button(&test.cx, ids!(o_blades_6)).area().rect(&test.cx);
        click_rect(&mut test, b6_rect, &mut click_t);
        test.draw_sized(size);
        assert_eq!(test.state.borrow().view.product_shot.dof.blades, 6);

        // Expand Path tracing section (folds DOF) and pick 512 samples + toggle denoise off.
        let render_hdr = sec_render.as_prop_section().header().widget(&test.cx, ids!(hdr)).area().rect(&test.cx);
        click_rect(&mut test, render_hdr, &mut click_t);
        settle(&mut test, &mut click_t);
        assert!(sec_render.as_prop_section().is_open(&test.cx), "Path tracing section opened");
        assert!(!sec_dof.as_prop_section().is_open(&test.cx), "DOF section folded by accordion");

        let spp512_rect = card.radio_button(&test.cx, ids!(o_spp_512)).area().rect(&test.cx);
        click_rect(&mut test, spp512_rect, &mut click_t);
        test.draw_sized(size);
        assert_eq!(test.state.borrow().view.product_shot.samples, 512);

        let denoise_rect = card.check_box(&test.cx, ids!(o_denoise)).area().rect(&test.cx);
        click_rect(&mut test, denoise_rect, &mut click_t);
        test.draw_sized(size);
        assert!(!test.state.borrow().view.product_shot.denoise, "clicking Denoise toggles it off");

        // Returning to Design mode hides Product sections and re-opens Display & camera.
        test.state.borrow_mut().apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        test.draw_sized(size);
        assert!(!sec_lighting.visible() && !sec_dof.visible() && !sec_render.visible());
        assert!(card.widget(&test.cx, ids!(sec_display)).as_prop_section().is_open(&test.cx));
    }
    #[test]
    fn analysis_mode_expands_submodes_hides_modeling_rail_and_shows_floating_sidebar() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetModeling(true));
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;
        let size = dvec2(1500.0, 800.0);
        test.draw_sized(size);

        let click_rect = |test: &mut PartTest, rect: Rect, t: f64| -> Vec<Box<dyn ActionTrait>> {
            let pos = rect.pos + rect.size * 0.5;
            let mut out = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: t }),
                Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: t + 0.01 }),
            ] {
                let acts = test.cx.capture_actions(|cx| {
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if !acts.is_empty() {
                    let follow = test.cx.capture_actions(|cx| {
                        let aev = Event::Actions(acts);
                        test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                    });
                    out.extend(follow);
                }
            }
            out
        };
        let apply_shell = |test: &mut PartTest, acts: &[Box<dyn ActionTrait>]| {
            let mut s = test.state.borrow_mut();
            for a in acts {
                if let Some(sa) = a.downcast_ref::<ShellAction>() {
                    s.apply_core(sa);
                }
            }
        };

        let mg = test.root.view(&test.cx, ids!(render_row.modes_row.mode_group));
        let af = test.root.view(&test.cx, ids!(render_row.modes_row.analysis_filters));
        let pins_tip = test.root.widget(&test.cx, ids!(render_row.modes_row.analysis_pins_tip));
        let pins_btn = test.root.radio_button(&test.cx, ids!(render_row.modes_row.analysis_pins_tip.analysis_pins));
        assert!(!af.visible(), "Analysis view filters hidden in Design");
        assert!(!pins_tip.visible(), "Pins view toggle hidden in Design");

        // Clicking Analysis enters PlateMode::Analysis with SurfaceOverlay::All and shows the right-aligned view filters.
        let r = mg.radio_button(&test.cx, ids!(m_analysis)).area().rect(&test.cx);
        let acts = click_rect(&mut test, r, 1.0);
        apply_shell(&mut test, &acts);
        test.draw_sized(size);
        {
            let s = test.state.borrow();
            assert!(s.analysis_mode(), "Analysis button activates PlateMode::Analysis");
            assert_eq!(s.ui.analysis_lens, AnalysisLens::All);
            assert_eq!(s.print.overlay, fab_printability::SurfaceOverlay::All);
        }
        assert!(af.visible(), "Analysis view filters shown on the right of the tab toolbar");
        assert!(pins_tip.visible(), "Pins view toggle shown on the right of the tab toolbar in Analysis mode");
        assert!(pins_btn.active(&test.cx), "Pins toggle is active while markers are shown");
        let mg_rect = mg.area().rect(&test.cx);
        let af_rect = af.area().rect(&test.cx);
        let pins_rect = pins_btn.area().rect(&test.cx);
        let vo_rect = test.root.widget(&test.cx, ids!(render_row.modes_row.view_options)).area().rect(&test.cx);
        assert!(af_rect.pos.x > mg_rect.pos.x + mg_rect.size.x + 100.0, "Analysis filters sit on the right of the toolbar, separated from mode switcher");
        assert!(pins_rect.pos.x >= af_rect.pos.x + af_rect.size.x - 0.5, "Pins toggle sits right of Analysis filters");
        assert!(pins_rect.pos.x + pins_rect.size.x <= vo_rect.pos.x + 0.5, "Pins toggle sits immediately alongside View options on the right");
        assert!(test.root.view(&test.cx, ids!(model_ui.analysis_side)).visible(), "Floating Printability sidebar visible");
        assert!(
            !test.root.widget(&test.cx, ids!(model_ui.left.tools.t_line)).visible()
                && !test.root.widget(&test.cx, ids!(model_ui.left.tools.t_sketch)).visible()
                && !test.root.widget(&test.cx, ids!(model_ui.left.tools.t_text)).visible(),
            "Modeling tools hidden"
        );
        assert!(
            test.root.widget(&test.cx, ids!(model_ui.left.tools.t_clip)).visible()
                && test.root.widget(&test.cx, ids!(model_ui.left.tools.t_measure)).visible(),
            "Section Clip and Measure inspection tools remain available in Analysis mode"
        );

        // Clicking right-aligned view filters switches both AnalysisLens and SurfaceOverlay live.
        let mut t = 2.0;
        for (btn, expected_lens, expected_ov) in [
            (ids!(an_overhangs), AnalysisLens::Overhangs, fab_printability::SurfaceOverlay::Overhangs),
            (ids!(an_thin), AnalysisLens::ThinWalls, fab_printability::SurfaceOverlay::ThinWalls),
            (ids!(an_flimsy), AnalysisLens::Flimsy, fab_printability::SurfaceOverlay::Flimsy),
            (ids!(an_gaps), AnalysisLens::Gaps, fab_printability::SurfaceOverlay::Clearance),
        ] {
            let br = af.radio_button(&test.cx, btn).area().rect(&test.cx);
            let acts = click_rect(&mut test, br, t);
            t += 1.0;
            apply_shell(&mut test, &acts);
            test.draw_sized(size);
            let s = test.state.borrow();
            assert_eq!(s.ui.analysis_lens, expected_lens);
            assert_eq!(s.print.overlay, expected_ov);
        }

        // Clicking Pins on the right of the tab toolbar emits PrintAction::Markers to hide/show 3D pins.
        let acts = click_rect(&mut test, pins_rect, t);
        t += 1.0;
        assert!(
            acts.iter().any(|a| matches!(a.downcast_ref::<PrintAction>(), Some(PrintAction::Markers(false)))),
            "Clicking active Pins toggle requests hiding pins"
        );
        test.state.borrow_mut().print.hide_markers = true;
        test.draw_sized(size);
        assert!(!pins_btn.active(&test.cx), "Pins toggle reflects hidden state");

        let acts = click_rect(&mut test, pins_rect, t);
        t += 1.0;
        assert!(
            acts.iter().any(|a| matches!(a.downcast_ref::<PrintAction>(), Some(PrintAction::Markers(true)))),
            "Clicking inactive Pins toggle requests showing pins"
        );
        test.state.borrow_mut().print.hide_markers = false;
        test.draw_sized(size);
        assert!(pins_btn.active(&test.cx), "Pins toggle reflects shown state");

        // Returning to Design hides the analysis filters, pins toggle & sidebar and clears the surface heatmap overlay.
        let dr = mg.radio_button(&test.cx, ids!(m_design)).area().rect(&test.cx);
        let acts = click_rect(&mut test, dr, t);
        apply_shell(&mut test, &acts);
        test.draw_sized(size);
        {
            let s = test.state.borrow();
            assert!(s.modeling());
            assert_eq!(s.print.overlay, fab_printability::SurfaceOverlay::None);
        }
        assert!(!af.visible(), "Analysis view filters hidden outside Analysis mode");
        assert!(!pins_tip.visible(), "Pins view toggle hidden outside Analysis mode");
        assert!(!test.root.view(&test.cx, ids!(model_ui.analysis_side)).visible());
    }

    #[test]
    fn analysis_sidebar_scrolls_long_findings_without_clipping_footer_or_print_button() {
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabStage{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Analysis));
            let mut report = fab_printability::Report::default();
            for i in 0..12 {
                report.issues.push(fab_printability::Issue {
                    severity: if i < 6 { fab_printability::Severity::Error } else { fab_printability::Severity::Warning },
                    kind: "flimsy_detail",
                    object: Some("part1".into()),
                    at_mm: [0.0, 0.0, 10.0 + i as f64],
                    footprint: fab_printability::Footprint::square([0.0, 0.0, 10.0], 4.0),
                    layer: None,
                    layer_to: None,
                    measure: 25.0 + i as f64,
                    message: format!("Unbraced thin fin/tab #{i}: 0.15 mm thick × 25.3 mm span (aspect ratio well past printable limit)"),
                    hint: "Thin unbraced wall or tab can wobble during printing and snap in use: thicken to at least 1.6 mm or add a stiffening rib or gusset along the base.".into(),
                    fix: if i == 0 { Some("make_printable") } else { None },
                    area_mm2: 0.0,
                    lowest_z: 0.0,
                    highest_z: 20.0,
                    flags: 0,
                });
            }
            s.print.printability = std::sync::Arc::new(report);
        }
        test.root.borrow_mut::<FabStage>().unwrap().bound = true;

        let size = dvec2(1280.0, 560.0);
        test.draw_sized(size);
        test.draw_sized(size);

        let aside = test.root.view(&test.cx, ids!(model_ui.analysis_side));
        let card = aside.view(&test.cx, ids!(analysis_card));
        let panel = card.widget(&test.cx, ids!(analysis_panel));
        let bar = panel.view(&test.cx, ids!(side_bar));
        let body = panel.view(&test.cx, ids!(body));
        let scroll_w = body.widget(&test.cx, ids!(findings_scroll));

        // Repair mesh lives in the sidebar header bar (flat FabButton, full text width), alongside FabSearch.
        let repair = bar.widget(&test.cx, ids!(repair_tip.repair));
        assert!(bar.widget(&test.cx, ids!(repair_tip)).visible(), "Repair mesh button visible in header when repairable issues exist");
        let repair_rect = repair.area().rect(&test.cx);
        assert!(repair_rect.size.x > 60.0, "Repair mesh header button renders full text width: {repair_rect:?}");
        assert!(bar.widget(&test.cx, ids!(search)).visible(), "Search input visible in Printability sidebar header");

        // Accordion sections exist with right-aligned legend pills in their headers; Flimsy is open with findings.
        let sec_flimsy = scroll_w.widget(&test.cx, ids!(sec_flimsy));
        let sec_overhangs = scroll_w.widget(&test.cx, ids!(sec_overhangs));
        assert!(sec_flimsy.visible() && sec_flimsy.as_prop_section().is_open(&test.cx), "Flimsy section visible and open");
        assert!(sec_overhangs.visible(), "Overhangs section visible when Only show problems is off");
        let legend_rect = sec_flimsy.as_prop_section().header().widget(&test.cx, ids!(hdr.trail.legend)).area().rect(&test.cx);
        let title_rect = sec_flimsy.as_prop_section().header().widget(&test.cx, ids!(hdr.title)).area().rect(&test.cx);
        assert!(legend_rect.pos.x >= title_rect.pos.x && legend_rect.size.x > 80.0, "Legend pills sit on the right of section header: legend={legend_rect:?} title={title_rect:?}");

        let card_rect = card.area().rect(&test.cx);
        let scroll_rect = scroll_w.area().rect(&test.cx);
        let ext = scroll_w.as_scroll_shadow_view().scroll_extent();
        assert!(ext.max().y > 100.0, "Long unwrapped findings overflow into vertical scroll: {ext:?}");
        assert!(
            card_rect.pos.y + card_rect.size.y <= size.y - 9.0,
            "Analysis sidebar card must stay within viewport height: card={card_rect:?} viewport={size:?}"
        );

        let center = dvec2(scroll_rect.pos.x + scroll_rect.size.x * 0.5, scroll_rect.pos.y + ext.visible.y * 0.5);
        let ev = Event::Scroll(makepad_widgets_core::event::ScrollEvent {
            window_id: WindowId(1, 1),
            scroll: dvec2(0.0, 120.0),
            abs: center,
            modifiers: Default::default(),
            handled_x: std::cell::Cell::new(false),
            handled_y: std::cell::Cell::new(false),
            is_mouse: true,
            time: 1.0,
            phase: makepad_widgets_core::studio::ScrollPhase::None,
        });
        let mut s = test.state.borrow_mut();
        test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *s));
        drop(s);
        test.draw_sized(size);
        if let Event::Scroll(se) = &ev {
            assert!(se.handled_y.get(), "Scroll inside Analysis sidebar is consumed and does not leak to 3D viewport");
        }
        assert!(
            scroll_w.as_scroll_shadow_view().scroll_pos().y > 0.0,
            "Wheel scroll inside Analysis sidebar advances vertical scroll offset"
        );

        // Enabling "Only show problems" hides OK sections (e.g. Overhangs with 0 issues) and shows
        // the Ready-to-print banner once all issues are cleared.
        let cb_rect = body.check_box(&test.cx, ids!(controls.only_problems)).area().rect(&test.cx);
        let cb_pt = dvec2(cb_rect.pos.x + 8.0, cb_rect.pos.y + cb_rect.size.y * 0.5);
        for ev in [
            Event::MouseDown(MouseDownEvent { abs: cb_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 2.0 }),
            Event::MouseUp(MouseUpEvent { abs: cb_pt, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 2.05 }),
        ] {
            let acts = test.cx.capture_actions(|cx| {
                let mut s = test.state.borrow_mut();
                test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *s));
            });
            if !acts.is_empty() {
                let mut s = test.state.borrow_mut();
                test.root.handle_event(&mut test.cx, &Event::Actions(acts), &mut Scope::with_data(&mut *s));
            }
        }
        test.draw_sized(size);
        assert!(sec_flimsy.visible(), "Flimsy section with errors stays visible under Only show problems");
        assert!(!sec_overhangs.visible(), "OK Overhangs section is hidden under Only show problems");

        test.state.borrow_mut().print.printability = std::sync::Arc::new(fab_printability::Report::default());
        test.draw_sized(size);
        assert!(!sec_flimsy.visible(), "All sections vanish when no problems remain");
        assert!(scroll_w.view(&test.cx, ids!(ready_banner)).visible(), "Ready-to-print banner shown when problem list is empty");
    }
}
