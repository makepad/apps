//! Picks: what the person points at in the Edit shape mode (E), for the AI. A click picks what is
//! under the pointer, Shift adds or takes off, a double click picks the whole body; holding the
//! press still opens Select Other, everything along the pointer's ray. The kind filter (Any,
//! Face, Edge, Vertex, Body) says what a click takes; on a part drawn from its field a face is
//! the edit there and an edge a crease or an edit's own edges. The model worker resolves and
//! describes each pick (`fab.select`); the view keeps what it draws: a marker at each pick's spot
//! (a box for a pick named without one), an exact part's face or edge outlined, what a click
//! would take at the pointer (its words, and its outline on an exact part), and Select Other's
//! list. Every pick is also a chip on the chat's composer.
//!
//! Hold the right button in Edit shape mode for a ring of commands that fit the picks. A stroke
//! toward a command runs it on release. Releasing in the hub leaves the ring open for a click.
//! A held press starts one timer. While open, a pointer move checks the pills and one sector.
//!
//! On a part drawn from its field the edits picked, and the one a click would take, are tinted
//! where the part draws them (each tile holds its edit's ordinal; a mask row per part says how
//! strongly), and a crease under the pointer gets a tick along it. An exact part's outlines draw
//! in the viewport against its G-buffer: what is behind a part dimmed and dashed.
//!
//! Cost: at rest nothing; a pointer move in E sends one ray to the worker (the app keeps one in
//! flight, the newest waiting); while picks exist, a marker each in the tool overlay, their
//! outlines' points carried to the world each frame (geometry made again only when they move),
//! and per field part they tint one mask compare; a changed tint writes one mask row.

use crate::api::*;
use crate::api::PaneId;
use crate::model::state::{pose_apply, POSE_IDENTITY};
use crate::ui::command_palette::COMMANDS;
use makepad_widgets_core::*;
use std::f64::consts::{FRAC_1_SQRT_2 as DIAGONAL, FRAC_PI_4};
use std::sync::Arc;

type V3 = [f64; 3];

/// Compact triangle surface of a picked or hovered exact face, in the solid's model frame (mm).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickSurface {
    pub positions: Vec<V3>,
    pub indices: Vec<u32>,
}

/// One pick as the view draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct PickView {
    /// The worker's name for it (`p3`): the chat's chip says it back.
    pub id: String,
    /// edit, crease, edges, spot, feature or body.
    pub kind: String,
    pub label: String,
    /// The printed object it is on (`instance/object`).
    pub object: String,
    /// Where it was pointed at, in the object's model frame: point and outward normal.
    pub at: Option<(V3, V3)>,
    /// Its solid's box in that frame.
    pub bounds: Option<(V3, V3)>,
    /// An exact part's face outline or edge curves, in that frame.
    pub outline: Arc<Vec<Vec<V3>>>,
    /// On an exact face pick, the face's triangle mesh in that frame so the viewport highlights
    /// the face surface itself rather than its boundary edges.
    pub surface: Option<Arc<PickSurface>>,
    /// On a part drawn from its field, the features it lights up and how strongly
    /// (`csg_sdf::SdfNode::Id` ids): an edit's, a crease's two at half.
    pub tint: Vec<(u32, f32)>,
}

/// What a click picks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PickKind {
    /// As it lands: on an exact part the edge near the pointer, else the face; on a part drawn
    /// from its field a crease near where two edits meet, an edit's edges near its own edge, else
    /// the edit; on any other the feature.
    #[default]
    Any,
    /// An exact part's face (falling back to its feature); the feature/edit on a field or mesh part.
    Face,
    /// An exact part's edge; a crease or an edit's own edges on a part drawn from its field.
    Edge,
    /// An exact part's corner vertex (where three or more sharp edges meet).
    Vertex,
    Body,
}

impl PickKind {
    pub const ALL: [PickKind; 5] = [PickKind::Vertex, PickKind::Edge, PickKind::Face, PickKind::Body, PickKind::Any];

    /// As the worker takes it.
    pub fn name(self) -> &'static str {
        match self {
            PickKind::Any => "any",
            PickKind::Face => "face",
            PickKind::Edge => "edge",
            PickKind::Vertex => "vertex",
            PickKind::Body => "body",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PickKind::Any => "Any",
            PickKind::Face => "Face",
            PickKind::Edge => "Edge",
            PickKind::Vertex => "Vertex",
            PickKind::Body => "Body",
        }
    }
}

/// Active set of selectable element kinds (combinable via Shift-click).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PickFilter {
    /// Bitmask of concrete element kinds (`VERTEX | EDGE | FACE | BODY`). Always non-zero.
    bits: u8,
    /// True when activated via the single `Any` preset (`VERTEX | EDGE | FACE` lit as `k_any`).
    any_preset: bool,
}

impl Default for PickFilter {
    fn default() -> Self {
        Self::ANY
    }
}

impl PickFilter {
    pub const VERTEX: u8 = 1 << 0;
    pub const EDGE: u8 = 1 << 1;
    pub const FACE: u8 = 1 << 2;
    pub const BODY: u8 = 1 << 3;
    const SUB_ALL: u8 = Self::VERTEX | Self::EDGE | Self::FACE;

    pub const ANY: Self = Self { bits: Self::SUB_ALL, any_preset: true };
    pub const VERTEX_ONLY: Self = Self { bits: Self::VERTEX, any_preset: false };
    pub const EDGE_ONLY: Self = Self { bits: Self::EDGE, any_preset: false };
    pub const FACE_ONLY: Self = Self { bits: Self::FACE, any_preset: false };
    pub const BODY_ONLY: Self = Self { bits: Self::BODY, any_preset: false };

    pub const fn from_kind(kind: PickKind) -> Self {
        match kind {
            PickKind::Any => Self::ANY,
            PickKind::Vertex => Self::VERTEX_ONLY,
            PickKind::Edge => Self::EDGE_ONLY,
            PickKind::Face => Self::FACE_ONLY,
            PickKind::Body => Self::BODY_ONLY,
        }
    }

    pub const fn has_vertex(self) -> bool { (self.bits & Self::VERTEX) != 0 }
    pub const fn has_edge(self) -> bool { (self.bits & Self::EDGE) != 0 }
    pub const fn has_face(self) -> bool { (self.bits & Self::FACE) != 0 }
    pub const fn has_body(self) -> bool { (self.bits & Self::BODY) != 0 }

    /// True when at least one sub-element kind (Vertex, Edge, or Face) is enabled.
    pub const fn has_subelement(self) -> bool {
        (self.bits & Self::SUB_ALL) != 0
    }

    /// True when this filter is the single `Any` preset (`k_any` lights up instead of 3 buttons).
    pub const fn is_any_preset(self) -> bool {
        self.any_preset && self.bits == Self::SUB_ALL
    }

    /// True when the given toolbar button should render as active (lit blue).
    pub const fn button_active(self, kind: PickKind) -> bool {
        match kind {
            PickKind::Any => self.is_any_preset(),
            PickKind::Vertex => !self.is_any_preset() && self.has_vertex(),
            PickKind::Edge => !self.is_any_preset() && self.has_edge(),
            PickKind::Face => !self.is_any_preset() && self.has_face(),
            PickKind::Body => self.has_body(),
        }
    }

    /// True when a plain click (without Shift) on `kind` should toggle Shape picking off.
    pub const fn is_sole_kind(self, kind: PickKind) -> bool {
        match kind {
            PickKind::Any => self.is_any_preset(),
            PickKind::Vertex => self.bits == Self::VERTEX,
            PickKind::Edge => self.bits == Self::EDGE,
            PickKind::Face => self.bits == Self::FACE,
            PickKind::Body => self.bits == Self::BODY,
        }
    }

    /// Shift-click toggle: adds or removes `kind` from the active selection set while always
    /// keeping at least one mode active.
    pub const fn toggle_kind(self, kind: PickKind) -> Self {
        let bit = match kind {
            PickKind::Vertex => Self::VERTEX,
            PickKind::Edge => Self::EDGE,
            PickKind::Face => Self::FACE,
            PickKind::Body => Self::BODY,
            PickKind::Any => {
                let next = self.bits | Self::SUB_ALL;
                return Self {
                    bits: next,
                    any_preset: next == Self::SUB_ALL,
                };
            }
        };
        let next = if (self.bits & bit) != 0 {
            let cleared = self.bits & !bit;
            if cleared == 0 { self.bits } else { cleared }
        } else {
            self.bits | bit
        };
        Self { bits: next, any_preset: false }
    }

    /// True when the user explicitly narrowed to sub-elements (Vertex/Edge/Face, without Body or
    /// generic Any), so picking inside subtracted holes takes priority over floating overlays.
    pub const fn is_explicit_subpick(self) -> bool {
        !self.is_any_preset() && !self.has_body() && self.has_subelement()
    }

    /// Canonical wire token passed as `kind` to the model worker (`fab.select`).
    pub const fn worker_name(self) -> &'static str {
        match self.bits {
            Self::VERTEX => "vertex",
            Self::EDGE => "edge",
            Self::FACE => "face",
            Self::BODY => "body",
            0b0011 => "vertex+edge",
            0b0101 => "vertex+face",
            0b0110 => "edge+face",
            0b0111 => "any",
            0b1001 => "vertex+body",
            0b1010 => "edge+body",
            0b1100 => "face+body",
            0b1011 => "vertex+edge+body",
            0b1101 => "vertex+face+body",
            0b1110 => "edge+face+body",
            0b1111 => "vertex+edge+face+body",
            _ => "any",
        }
    }
}

/// One row of Select Other.
#[derive(Clone, Debug, PartialEq)]
pub struct OtherRow {
    pub kind: String,
    pub label: String,
    /// The pick as `fab.select`'s `add` takes it (JSON).
    pub pick: String,
}

/// Select Other's list, at the pointer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OtherList {
    pub at: DVec2,
    pub rows: Vec<OtherRow>,
    pub hover: Option<usize>,
    /// The press that opened it was with Shift: a row adds.
    pub add: bool,
}

/// A command the person can run on compatible picks from the strip or the marking menu.
pub struct PickCommand {
    /// The string handed to the app's command runner.
    pub command: &'static str,
    /// The short name drawn on the strip and the ring.
    pub label: &'static str,
    /// The command's fixed direction on the ring, clockwise from north.
    pub slot: u8,
    /// The pick kinds this command takes. An empty slice accepts any pick.
    pub kinds: &'static [&'static str],
    /// Whether to offer this command on the strip.
    pub strip: bool,
}

impl PickCommand {
    fn takes(&self, picks: &[PickView]) -> bool {
        picks.iter().any(|p| self.kinds.is_empty() || self.kinds.contains(&p.kind.as_str()))
    }
}

/// The pick commands in the order the strip offers them.
pub const PICK_COMMANDS: &[PickCommand] = &[
    PickCommand { command: "round", label: "Round", slot: 2, kinds: &["edge", "chain", "vertex", "crease", "edges"], strip: true },
    PickCommand { command: "chamfer", label: "Chamfer", slot: 3, kinds: &["edge", "chain", "vertex"], strip: true },
    PickCommand { command: "pull", label: "Pull", slot: 1, kinds: &["face"], strip: true },
    PickCommand { command: "shell", label: "Shell", slot: 5, kinds: &["face"], strip: true },
    PickCommand { command: "insert selector", label: "Insert Selector", slot: 4, kinds: &[], strip: false },
];

/// The person's last committed pick command, for Repeat Last.
#[derive(Clone, Debug)]
pub struct Repeat {
    /// The command to plan on the current picks.
    pub command: String,
    /// The value the person committed, in millimetres.
    pub value: f64,
    /// The command and its value as shown to the person.
    pub words: String,
}

/// One command offered in the open ring and the chip that follows the pointer.
#[derive(Clone, Debug)]
pub struct MenuItem {
    pub disabled: bool,
    /// The compass slot the command occupies.
    pub slot: u8,
    /// The name on the pill.
    pub label: String,
    /// The command sent when the person releases on this item.
    pub command: &'static str,
    /// The words on the pointer's chip.
    pub words: String,
}

/// The marking menu from the opening press until a command runs or the person dismisses it.
#[derive(Clone, Debug)]
pub struct MarkingMenu {
    /// The opening press, in window points. Strokes keep this origin even if the pills move.
    pub at: DVec2,
    /// Where the pointer and its chip are now, in window points.
    pub pointer: DVec2,
    /// The commands offered for the picks when the menu opened.
    pub items: Vec<MenuItem>,
    /// The slot lit up under the pointer or in the stroke's direction.
    pub hot: Option<u8>,
    /// Whether the opening right press is still held.
    pub stroke: bool,
    /// Whether a click-mode press is waiting for its release.
    pub press: bool,
    /// The Plate view that received the opening press.
    pub(crate) pane: PaneId,
    view: Rect,
    /// The same pill bounds for drawing, hit testing and the semantic tree.
    pub(super) layout: Arc<MenuLayout>,
}

impl MarkingMenu {
    /// Open around the right press with the commands offered for these picks.
    pub(super) fn open(pane: PaneId, view: Rect, at: DVec2, items: Vec<MenuItem>) -> Self {
        let layout = Arc::new(menu_layout(view, at, &items));
        Self { pane, view, layout, at, pointer: at, items, hot: None, stroke: true, press: false }
    }

    /// Rewrap the pills if the view moved or resized while the ring was open.
    pub(super) fn fit(&mut self, view: Rect) {
        if self.view != view {
            self.view = view;
            self.layout = Arc::new(menu_layout(view, self.at, &self.items));
            self.hot = menu_hot(self, &self.layout, self.pointer);
        }
    }
}

/// The ring's fitted centre and the pills as they draw in window points.
#[derive(Debug)]
pub struct MenuLayout {
    /// The centre of the fitted ring, which can shift inward near an edge.
    pub centre: DVec2,
    /// Each visible pill's compass slot, bounds and wrapped label.
    pub pills: Vec<(u8, Rect, Vec<String>)>,
}

/// The picks and what the view shows of them.
#[derive(Clone, Debug, Default)]
pub struct PickState {
    pub list: Arc<Vec<PickView>>,
    /// The worker's revision of `list`.
    pub rev: u64,
    pub filter: PickFilter,
    /// The pick lit up: its chat chip under the pointer.
    pub lit: Option<String>,
    /// What a click under the pointer would pick, in words, at the pointer.
    pub under: Option<Under>,
    /// Select Other, while it is open.
    pub other: Option<OtherList>,
    /// The marking menu, while it is open.
    pub menu: Option<MarkingMenu>,
    /// The last command the person committed on a pick.
    pub repeat: Option<Repeat>,
    /// True when `GizmoMode::Shape` was entered via a sequential second click on a selected model
    /// (rather than explicitly choosing a pick filter in the toolbar / pressing E / arming Modify).
    pub sequential: bool,
}

/// Where the pointer rests: its ray (plate mm), plate mm per pixel at the eye and per mm of
/// depth, the window point, the view it rests on (camera and rect), and whether Alt is held for
/// live edge-loop preview.
#[derive(Clone, Copy, Debug)]
pub struct Hover {
    pub scene: SceneHit,
    pub from: V3,
    pub dir: V3,
    pub pixel: [f64; 2],
    pub at: DVec2,
    pub view: (Camera, Rect),
    pub edge_loop: bool,
}

/// What a click at the pointer would pick, in words. It speaks for the view it was asked in:
/// once the camera or the view's rect moves (a panel opens, the camera glides), it is not shown
/// until the pointer asks again.
#[derive(Clone, Debug)]
pub struct Under {
    pub at: DVec2,
    pub words: String,
    pub view: (Camera, Rect),
    /// On an exact part: the printed object, and the outline of what a click would take there
    /// (model frame).
    pub outline: Option<(String, Vec<Vec<V3>>)>,
    /// On an exact face hover: the face's triangle mesh in `object`'s model frame (mm).
    pub surface: Option<Arc<PickSurface>>,
    /// The printed object it is on.
    pub object: String,
    /// On a part drawn from its field: as [`PickView::tint`]; on a crease, its point and way
    /// along it (model frame).
    pub tint: Vec<(u32, f32)>,
    pub tick: Option<(V3, V3)>,
    /// Snapped 3D corner point in `object`'s model frame when hovering a vertex.
    pub point: Option<V3>,
}

/// A hit (or miss) on the scene installed when the pointer event arrived.
#[derive(Clone, Copy, Debug)]
pub struct SceneHit {
    pub revision: u64,
    pub hit: Option<crate::model::RayHit>,
}

/// What the view asks of the app (which asks the model worker).
#[derive(Clone, Debug)]
pub enum PickAction {
    /// A click: the pointer's ray (plate mm), plate mm per pixel at the eye and per mm of depth,
    /// Shift (adds, or takes off what is picked), a double click (the body), and Alt (edge loop).
    At { scene: SceneHit, from: V3, dir: V3, pixel: [f64; 2], add: bool, body: bool, edge_loop: bool },
    /// A sequential second click on an already-selected model in Select mode: enters sub-element
    /// selection (`GizmoMode::Shape`, `PickKind::Any`, `sequential: true`) and picks the sub-element
    /// (face, edge, edge loop when Alt is held, or vertex) under the pointer.
    SequentialEnter { scene: SceneHit, from: V3, dir: V3, pixel: [f64; 2], edge_loop: bool },
    /// The pointer rests; None: it left.
    Hover(Option<Hover>),
    /// Press and hold: Select Other at `at`.
    Other { scene: SceneHit, from: V3, dir: V3, pixel: [f64; 2], at: DVec2, add: bool },
    /// Select Other's row `n` was chosen; None: it closed.
    Row(Option<usize>),
    /// Set the pick filter exclusively to `PickKind`.
    Filter(PickKind),
    /// Shift-click toggle: add or remove `PickKind` in the active filter combination.
    ToggleFilter(PickKind),
    /// Clear all active picks (and end any running pick command).
    Clear,
}

/// Plate mm per pixel of a view: at the eye, and per mm of depth.
pub fn pixel(cam: &Camera, rect: Rect) -> [f64; 2] {
    let h = rect.size.y.max(1.0);
    if cam.ortho {
        [cam.ortho_height as f64 * 1000.0 / h, 0.0]
    } else {
        [0.0, 2.0 * ((cam.fov_y_deg as f64).to_radians() * 0.5).tan() / h]
    }
}

/// The pick controls share the bottom of the lead viewport with the marked step's status bar.
pub fn strip_view(state: &AppState, pane: PaneId, mut view: Rect) -> Rect {
    if state.steps.shown.is_some() && pane == state.view.lead_plate() {
        view.size.y -= 32.0;
    }
    view
}

/// Where the pick commands' strip starts: along the view's bottom left, right of the tool rail.
/// (The kind filter lives in the plate view's tool row, `stage.rs`.)
const STRIP_LEFT: f64 = 58.0;

/// Boxes of `widths` laid left to right from `x` on the row at `y`, a row up where one would
/// pass the view's right edge: the strip wraps as the view narrows.
fn flow(view: Rect, mut x: f64, mut y: f64, widths: impl Iterator<Item = f64>) -> Vec<Rect> {
    let left = view.pos.x + STRIP_LEFT;
    let right = view.pos.x + view.size.x - 8.0;
    widths
        .map(|w| {
            if x + w > right && x > left {
                x = left;
                y -= 26.0;
            }
            let r = Rect { pos: dvec2(x, y), size: dvec2(w, 22.0) };
            x += w + 4.0;
            r
        })
        .collect()
}

/// Whether `pos` is on a command's box: a press there is the box's, not the view's.
pub fn on_strip(view: Rect, picks: &[PickView], pos: DVec2) -> bool {
    commands(view, picks).iter().any(|(r, ..)| r.contains(pos))
}

/// The commands that act on the picks there are, along the view's bottom left: each one's box
/// and its palette command. Round for an exact part's edges or chains, a crease or an edit's
/// edges; Chamfer for exact edges alone; Pull, Hole and Shell for an exact part's faces.
pub fn commands(view: Rect, picks: &[PickView]) -> Vec<(Rect, &'static str, &'static str)> {
    let (x, y) = (view.pos.x + STRIP_LEFT, view.pos.y + view.size.y - 36.0);
    let on: Vec<_> = PICK_COMMANDS.iter().filter(|entry| entry.strip && entry.takes(picks)).collect();
    flow(view, x, y, on.iter().map(|entry| pill_width(entry.label.chars().count())))
        .into_iter().zip(on).map(|(r, entry)| (r, entry.label, entry.command)).collect()
}

pub fn modelling_command(name: &str) -> bool {
    matches!(name, "repeat last" | "offset" | "mirror") || PICK_COMMANDS.iter().any(|entry| entry.strip && entry.command == name)
}

/// The ring commands that take the current picks, including a compatible Repeat Last.
pub fn menu_items(picks: &[PickView], repeat: Option<&Repeat>) -> Vec<MenuItem> {
    let mut items = Vec::new();
    for entry in PICK_COMMANDS.iter().filter(|entry| entry.takes(picks)) {
        let (_, words, _) = COMMANDS.iter().find(|row| row.0 == entry.command).expect("a pick command has a palette label");
        items.push(MenuItem { disabled: false, slot: entry.slot, label: entry.label.into(), command: entry.command, words: (*words).into() });
    }
    if let Some(repeat) = repeat.filter(|r| items.iter().any(|item| item.command == r.command)) {
        items.insert(0, MenuItem {
            disabled: false, slot: 0, label: format!("Repeat {}", repeat.words), command: "repeat last",
            words: format!("Repeat {} on the picks", repeat.words),
        });
    }
    items
}

/// The radius of the drawn hub and the stroke's dead zone, in window points.
pub(super) const HUB_RADIUS: f64 = 14.0;
const DIRECTIONS: [DVec2; 8] = [
    dvec2(0.0, -1.0), dvec2(DIAGONAL, -DIAGONAL), dvec2(1.0, 0.0), dvec2(DIAGONAL, DIAGONAL),
    dvec2(0.0, 1.0), dvec2(-DIAGONAL, DIAGONAL), dvec2(-1.0, 0.0), dvec2(-DIAGONAL, -DIAGONAL),
];

fn pill_width(chars: usize) -> f64 {
    chars as f64 * 6.5 + 18.0
}

/// Wrap only at spaces. A word that cannot fit asks the caller to try a smaller ring.
pub(super) fn wrap_pill(text: &str, room: f64) -> Option<(Vec<String>, DVec2)> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    let mut longest = 0;
    for word in text.split_whitespace() {
        let chars = word.chars().count();
        if pill_width(chars) > room {
            return None;
        }
        if used > 0 {
            if pill_width(used + 1 + chars) > room {
                lines.push(std::mem::take(&mut line));
                used = 0;
            } else {
                line.push(' ');
                used += 1;
            }
        }
        line.push_str(word);
        used += chars;
        longest = longest.max(used);
    }
    lines.push(line);
    let size = dvec2(pill_width(longest), lines.len() as f64 * 14.0 + 8.0);
    Some((lines, size))
}

/// Attach the inward-facing edge of the pill to the ring.
fn pill_rect(anchor: DVec2, dir: DVec2, size: DVec2) -> Rect {
    let offset = if dir.x > 0.3 {
        dvec2(0.0, size.y * 0.5)
    } else if dir.x < -0.3 {
        dvec2(size.x, size.y * 0.5)
    } else {
        dvec2(size.x * 0.5, if dir.y < 0.0 { size.y } else { 0.0 })
    };
    Rect { pos: anchor - offset, size }
}

fn ring(bounds: Rect, mut centre: DVec2, items: &[MenuItem], radius: f64, move_inward: bool) -> Option<MenuLayout> {
    let end = bounds.pos + bounds.size;
    if move_inward {
        // Each label needs at least its longest word on its side. Move only as far as needed.
        let mut left = bounds.pos.x + radius;
        let mut right = end.x - radius;
        for item in items {
            let dir = DIRECTIONS[item.slot as usize];
            let width = pill_width(item.label.split_whitespace().map(|word| word.chars().count()).max().unwrap_or(0));
            let pill = pill_rect(dir * radius, dir, dvec2(width, 0.0));
            left = left.max(bounds.pos.x - pill.pos.x);
            right = right.min(end.x - (pill.pos.x + width));
        }
        if left > right {
            return None;
        }
        centre.x = centre.x.clamp(left, right);
    }

    let mut pills = Vec::with_capacity(items.len());
    let mut top = -radius;
    let mut bottom = radius;
    for item in items {
        let dir = DIRECTIONS[item.slot as usize];
        let offset = dir * radius;
        let anchor_x = centre.x + offset.x;
        let left = anchor_x - bounds.pos.x;
        let right = end.x - anchor_x;
        let room = if dir.x > 0.3 { right } else if dir.x < -0.3 { left } else { 2.0 * left.min(right) };
        let (lines, size) = wrap_pill(&item.label, room)?;
        // Wrapped heights determine how far the whole ring reaches above and below the centre.
        let rect = pill_rect(offset, dir, size);
        top = top.min(rect.pos.y);
        bottom = bottom.max(rect.pos.y + size.y);
        pills.push((item.slot, rect, lines));
    }
    if move_inward && bottom - top <= bounds.size.y {
        centre.y = centre.y.max(bounds.pos.y - top).min(end.y - bottom);
    }
    for (_, rect, _) in &mut pills {
        *rect = bounds.contain(rect.translate(centre));
        if !rect.is_inside_of(bounds) {
            return None;
        }
        let nearest = dvec2(centre.x.clamp(rect.pos.x, rect.pos.x + rect.size.x), centre.y.clamp(rect.pos.y, rect.pos.y + rect.size.y));
        if centre.distance(&nearest) <= HUB_RADIUS {
            return None;
        }
    }
    for (i, (_, rect, _)) in pills.iter().enumerate() {
        if pills[..i].iter().any(|(_, other, _)| rect.intersects(*other)) {
            return None;
        }
    }
    Some(MenuLayout { centre, pills })
}

/// Fit the offered pills around the press, moving the smallest ring inward when needed.
pub fn menu_layout(view: Rect, at: DVec2, items: &[MenuItem]) -> MenuLayout {
    let bounds = view.add_margin(dvec2(-8.0, -8.0));
    for (radius, move_inward) in [(72.0, false), (56.0, false), (40.0, false), (40.0, true)] {
        if let Some(layout) = ring(bounds, at, items, radius, move_inward) {
            return layout;
        }
    }
    // A view too small for the pills still has all its stroke directions.
    MenuLayout { centre: at, pills: Vec::new() }
}

/// Where the hot command's words show, and their lines: beside its pill on the side away from
/// the hub (right of a right-hand pill, left of a left-hand one, above north, below south), else
/// below or above the pill, else below or above the whole ring: the first place inside the view
/// that covers no pill and not the hub. With no pills drawn (a view too small for them) the words ride the pointer.
pub fn chip_rect(view: Rect, layout: &MenuLayout, slot: u8, pointer: DVec2, words: &str) -> Option<(Rect, Vec<String>)> {
    const GAP: f64 = 6.0;
    let bounds = view.add_margin(dvec2(-8.0, -8.0));
    let end = bounds.pos + bounds.size;
    let Some((_, pill, _)) = layout.pills.iter().find(|(s, ..)| *s == slot) else {
        let pos = pointer + dvec2(16.0, 14.0);
        let (lines, size) = wrap_pill(words, (end.x - pos.x).max(bounds.size.x.min(160.0)))?;
        return Some((bounds.contain(Rect { pos, size }), lines));
    };
    #[derive(Clone, Copy)]
    enum Side { Right, Left, Below, Above, UnderRing, OverRing }
    let dir = DIRECTIONS[slot as usize];
    let order = if dir.x > 0.3 {
        [Side::Right, Side::Below, Side::Above, Side::UnderRing, Side::OverRing]
    } else if dir.x < -0.3 {
        [Side::Left, Side::Below, Side::Above, Side::UnderRing, Side::OverRing]
    } else if dir.y < 0.0 {
        [Side::Above, Side::Right, Side::Left, Side::OverRing, Side::UnderRing]
    } else {
        [Side::Below, Side::Right, Side::Left, Side::UnderRing, Side::OverRing]
    };
    let ring_top = layout.pills.iter().map(|(_, p, _)| p.pos.y).fold(layout.centre.y - HUB_RADIUS, f64::min);
    let ring_bottom = layout.pills.iter().map(|(_, p, _)| p.pos.y + p.size.y).fold(layout.centre.y + HUB_RADIUS, f64::max);
    let hub = Rect { pos: layout.centre, size: DVec2::default() }.add_margin(DVec2::all(HUB_RADIUS));
    let mut first = None;
    for side in order {
        let room = match side {
            Side::Right => end.x - (pill.pos.x + pill.size.x) - GAP,
            Side::Left => pill.pos.x - GAP - bounds.pos.x,
            Side::Below | Side::Above | Side::UnderRing | Side::OverRing => bounds.size.x,
        };
        let Some((lines, size)) = wrap_pill(words, room) else { continue };
        let pos = match side {
            Side::Right => dvec2(pill.pos.x + pill.size.x + GAP, pill.center().y - size.y * 0.5),
            Side::Left => dvec2(pill.pos.x - GAP - size.x, pill.center().y - size.y * 0.5),
            Side::Below => dvec2(pill.center().x - size.x * 0.5, pill.pos.y + pill.size.y + GAP),
            Side::Above => dvec2(pill.center().x - size.x * 0.5, pill.pos.y - GAP - size.y),
            Side::UnderRing => dvec2(pill.center().x - size.x * 0.5, ring_bottom + GAP),
            Side::OverRing => dvec2(pill.center().x - size.x * 0.5, ring_top - GAP - size.y),
        };
        let rect = bounds.contain(Rect { pos, size });
        if rect.is_inside_of(bounds) && !rect.intersects(hub) && layout.pills.iter().all(|(_, p, _)| !rect.intersects(*p)) {
            return Some((rect, lines));
        }
        first.get_or_insert((rect, lines));
    }
    first
}

/// The pill under the pointer or, beyond the hub, the offered slot in the stroke's direction.
pub fn menu_hot(menu: &MarkingMenu, layout: &MenuLayout, pointer: DVec2) -> Option<u8> {
    if let Some((slot, ..)) = layout.pills.iter().find(|(_, rect, _)| rect.contains(pointer)) {
        return Some(*slot);
    }
    let stroke = pointer - menu.at;
    if stroke.length() <= HUB_RADIUS {
        return None;
    }
    let slot = ((stroke.x.atan2(-stroke.y) / FRAC_PI_4).round() as i32).rem_euclid(8) as u8;
    menu.items.iter().find(|item| item.slot == slot).map(|item| item.slot)
}

/// Picks are made in the Edit shape mode of the Select tool, in Design.
pub fn active(state: &AppState) -> bool {
    state.ui.gizmo == GizmoMode::Shape && state.tool == Tool::Select && state.ui.in_mode(PlateMode::Design)
}

/// True when one model is selected in Design Select mode (`GizmoMode::Off`), so hovering over
/// that selected model previews its sub-elements (face, edge, vertex) and a second click drills
/// straight into sub-element selection.
pub fn sequential_ready(state: &AppState) -> bool {
    state.ui.gizmo == GizmoMode::Off
        && state.tool == Tool::Select
        && state.ui.in_mode(PlateMode::Design)
        && !state.ui.lay_flat
        && !state.parts_under_slice()
        && state.scene_state.selection.len() == 1
}

/// True when sub-element hover feedback should be queried and shown: either in Edit shape mode
/// (`active`) or while hovering an already-selected model in `sequential_ready`.
pub fn hover_active(state: &AppState) -> bool {
    active(state) || sequential_ready(state)
}

/// True when the user explicitly chose Face, Edge or Vertex selection mode (or a combination of
/// them) in Edit shape, so picking sub-elements (including inside subtracted holes) takes priority
/// over floating overlays.
pub fn explicit_subpick(state: &AppState) -> bool {
    active(state) && state.picks.filter.is_explicit_subpick()
}

/// A point in `object`'s model frame mapped onto the plate (mm), including any live whole-part
/// pose (`SceneState::pose`) or focused subobject transform nudge so pick markers & outlines
/// follow drags in realtime.
pub fn on_plate_for(state: &AppState, object: &str, label: Option<&str>, p: V3) -> Option<V3> {
    let part = state.plate.parts.iter().find(|part| part.object == object)?;
    let m = invert(&part.model_from_printer)?;
    let q = xf(&m, p);
    let mut pose = part.element.and_then(|el| state.scene_state.pose(el)).unwrap_or(POSE_IDENTITY);
    if pose == POSE_IDENTITY {
        if let Some((el, sub_pose)) = state.scene_state.nudge {
            let is_sub = state.scene.element(el).is_some_and(|e| {
                e.name.strip_prefix(object) == Some("~sub")
            });
            let active_feature = state
                .params
                .focus
                .as_deref()
                .or_else(|| state.params.dragging.as_ref().map(|(k, _)| k.split('.').next().unwrap_or(k.as_str())));
            let same_feature = label.is_some_and(|l| {
                active_feature.and_then(|f| f.rsplit_once('/').map(|(_, n)| n)).or(active_feature) == Some(l)
            });
            if is_sub && same_feature {
                pose = sub_pose;
            }
        }
    }
    if pose == POSE_IDENTITY {
        return Some(q);
    }
    let w = pose_apply(&pose, vec3((q[0] * 1e-3) as f32, (q[1] * 1e-3) as f32, (q[2] * 1e-3) as f32));
    Some([w.x as f64 * 1000.0, w.y as f64 * 1000.0, w.z as f64 * 1000.0])
}

pub fn on_plate(state: &AppState, object: &str, p: V3) -> Option<V3> {
    on_plate_for(state, object, None, p)
}

/// Returns whether a projected corner vertex `plate_m` (meters) at screen point `sp` is visible
/// (not occluded behind another front-facing surface of the scene).
pub fn vertex_visible(state: &AppState, pane: PaneId, proj: &ViewProjector, plate_m: Vec3f, sp: DVec2) -> bool {
    let vis_ray = proj.ray(sp);
    let t_v = (plate_m - vis_ray.origin).dot(vis_ray.dir);
    if t_v <= 0.0 {
        return false;
    }
    if state.scene.is_empty() {
        return true;
    }
    let visible = |id: ElementId| state.is_visible(id) && !state.plate.is_context(id) && !state.case_hidden_in(pane, id);
    !state
        .scene
        .bvh
        .raycast(&state.scene.batches, &vis_ray, &visible)
        .is_some_and(|h| h.t < t_v - 0.0015)
}

/// If `pos` is within `radius_px` of a visible, unoccluded exact-part corner vertex dot, returns
/// the owning part's `ElementId`. Used so clicking the outer silhouette half of a vertex dot does
/// not clear selection before the worker resolves the off-mesh vertex ray pick.
pub fn vertex_dot_at(state: &AppState, pane: PaneId, proj: &ViewProjector, pos: DVec2, radius_px: f64) -> Option<ElementId> {
    let has_sel = !state.scene_state.selection.set.is_empty();
    let mut best: Option<(f64, ElementId)> = None;
    for part in &state.plate.parts {
        if part.hidden || part.insert || part.engine != PartEngine::Exact {
            continue;
        }
        let Some(el) = part.element else { continue };
        if has_sel && !state.scene_state.selection.contains(el) {
            continue;
        }
        let Some(topo) = &part.sub_topology else { continue };
        for &v in &topo.vertices {
            let Some(plate_mm) = on_plate(state, &part.object, v) else { continue };
            let plate_m = vec3(plate_mm[0] as f32 * 0.001, plate_mm[1] as f32 * 0.001, plate_mm[2] as f32 * 0.001);
            let Some(sp) = proj.project(plate_m) else { continue };
            let dist = (sp - pos).length();
            if dist > radius_px {
                continue;
            }
            if best.is_some_and(|(d, _)| dist >= d) {
                continue;
            }
            if !vertex_visible(state, pane, proj, plate_m, sp) {
                continue;
            }
            best = Some((dist, el));
        }
    }
    best.map(|(_, el)| el)
}

/// If `pos` is within `radius_px` of a visible, unoccluded sharp edge of an exact part, returns
/// the owning part's `ElementId`. Used so hovering/clicking the outer silhouette half of an outer
/// edge does not drop hover or clear selection before the worker resolves the off-mesh edge ray.
pub fn edge_near_at(state: &AppState, pane: PaneId, proj: &ViewProjector, pos: DVec2, radius_px: f64) -> Option<ElementId> {
    let has_sel = !state.scene_state.selection.set.is_empty();
    let mut best: Option<(f64, ElementId)> = None;
    for part in &state.plate.parts {
        if part.hidden || part.insert || part.engine != PartEngine::Exact {
            continue;
        }
        let Some(el) = part.element else { continue };
        if has_sel && !state.scene_state.selection.contains(el) {
            continue;
        }
        let Some(topo) = &part.sub_topology else { continue };
        for poly in &topo.edges {
            if poly.len() < 2 {
                continue;
            }
            let mut prev: Option<(DVec2, Vec3f)> = None;
            for &pt in poly {
                let Some(plate_mm) = on_plate(state, &part.object, pt) else {
                    prev = None;
                    continue;
                };
                let plate_m = vec3(plate_mm[0] as f32 * 0.001, plate_mm[1] as f32 * 0.001, plate_mm[2] as f32 * 0.001);
                let Some(sp) = proj.project(plate_m) else {
                    prev = None;
                    continue;
                };
                if let Some((a2, a3)) = prev {
                    let ab = sp - a2;
                    let len2 = ab.x * ab.x + ab.y * ab.y;
                    let t = if len2 > 1e-9 { (((pos.x - a2.x) * ab.x + (pos.y - a2.y) * ab.y) / len2).clamp(0.0, 1.0) } else { 0.0 };
                    let q2 = dvec2(a2.x + ab.x * t, a2.y + ab.y * t);
                    let dist = (q2 - pos).length();
                    if dist <= radius_px && best.is_none_or(|(d, _)| dist < d) {
                        let q3 = a3 + (plate_m - a3) * (t as f32);
                        if vertex_visible(state, pane, proj, q3, q2) {
                            best = Some((dist, el));
                        }
                    }
                }
                prev = Some((sp, plate_m));
            }
        }
    }
    best.map(|(_, el)| el)
}

fn xf(m: &[[f64; 4]; 3], p: V3) -> V3 {
    std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
}

/// The inverse of an affine map (row-major 3x4).
fn invert(m: &[[f64; 4]; 3]) -> Option<[[f64; 4]; 3]> {
    let a = |r: usize, c: usize| m[r][c];
    let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0)) + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
    if det.abs() < 1e-15 {
        return None;
    }
    let inv = [
        [(a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) / det, (a(0, 2) * a(2, 1) - a(0, 1) * a(2, 2)) / det, (a(0, 1) * a(1, 2) - a(0, 2) * a(1, 1)) / det],
        [(a(1, 2) * a(2, 0) - a(1, 0) * a(2, 2)) / det, (a(0, 0) * a(2, 2) - a(0, 2) * a(2, 0)) / det, (a(0, 2) * a(1, 0) - a(0, 0) * a(1, 2)) / det],
        [(a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0)) / det, (a(0, 1) * a(2, 0) - a(0, 0) * a(2, 1)) / det, (a(0, 0) * a(1, 1) - a(0, 1) * a(1, 0)) / det],
    ];
    let t = [m[0][3], m[1][3], m[2][3]];
    Some(std::array::from_fn(|r| [inv[r][0], inv[r][1], inv[r][2], -(inv[r][0] * t[0] + inv[r][1] * t[1] + inv[r][2] * t[2])]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marking_menu_lays_out_and_strokes() {
        let pick = |kind: &str| PickView {
            id: String::new(), kind: kind.into(), label: String::new(), object: String::new(),
            at: None, bounds: None, outline: Arc::default(), surface: None, tint: Vec::new(),
        };
        let slots = |items: &[MenuItem]| {
            let mut slots: Vec<_> = items.iter().map(|item| (item.slot, item.command)).collect();
            slots.sort_unstable();
            slots
        };
        let repeat = Repeat { command: "round".into(), value: 2.0, words: "Round 2 mm".into() };
        let edge = menu_items(&[pick("edge")], None);
        assert_eq!(slots(&edge), [(2, "round"), (3, "chamfer"), (4, "insert selector")],
            "an exact edge offers both edge commands and Insert Selector in their fixed slots");
        let face = menu_items(&[pick("face")], Some(&repeat));
        assert_eq!(slots(&face), [(1, "pull"), (4, "insert selector"), (5, "shell")],
            "a face offers Pull, Shell and Insert Selector, excluding an edge repeat");
        let repeated = menu_items(&[pick("edge")], Some(&repeat));
        let north = repeated.iter().find(|item| item.slot == 0).expect("a compatible repeat occupies north");
        assert_eq!((north.command, north.label.as_str(), north.words.as_str()),
            ("repeat last", "Repeat Round 2 mm", "Repeat Round 2 mm on the picks"),
            "Repeat names the last operation and value on the pill and chip");
        assert_eq!(face.iter().find(|item| item.slot == 5).unwrap().words, "Shell, Open at the Picked Faces", "the Shell chip uses its full palette label");
        assert!(menu_items(&[], Some(&repeat)).is_empty(), "even Insert Selector needs a pick");

        let mixed = [pick("edge"), pick("face")];
        let view = Rect { pos: dvec2(20.0, 35.0), size: dvec2(1200.0, 800.0) };
        let strip: Vec<_> = commands(view, &mixed).into_iter().map(|(_, _, command)| command).collect();
        assert_eq!(strip, ["round", "chamfer", "pull", "shell"], "mixed picks keep the four strip commands in their order");
        let items = menu_items(&mixed, Some(&repeat));
        let at = view.center();
        let layout = menu_layout(view, at, &items);
        let narrow_view = Rect { pos: view.pos, size: dvec2(220.0, 600.0) };
        let narrow = menu_layout(narrow_view, narrow_view.center(), &items);
        let right_press = dvec2(view.pos.x + view.size.x - 10.0, at.y);
        let right = menu_layout(view, right_press, &items);
        for (case, view, layout) in [("middle", view, &layout), ("narrow", narrow_view, &narrow), ("right edge", view, &right)] {
            assert_eq!(layout.pills.len(), items.len(), "{case}: every offered command has a pill");
            for item in &items {
                let index = layout.pills.iter().position(|p| p.0 == item.slot).expect("the layout preserves each offered slot");
                let (_, rect, lines) = &layout.pills[index];
                assert_eq!(lines.join(" "), item.label, "{case}: wrapping preserves the entire label in slot {}", item.slot);
                assert!(rect.is_inside_of(view.add_margin(dvec2(-8.0, -8.0))), "{case}: slot {} keeps the view margin", item.slot);
                assert!(layout.pills[..index].iter().all(|(_, other, _)| !rect.intersects(*other)), "{case}: slot {} is separate from every other pill", item.slot);
                let offset = rect.center() - layout.centre;
                let dx = (offset.x.abs() - rect.size.x * 0.5).max(0.0);
                let dy = (offset.y.abs() - rect.size.y * 0.5).max(0.0);
                assert!(dx.hypot(dy) > 14.0, "{case}: slot {} clears the circular hub", item.slot);
            }
        }
        assert_eq!(layout.centre, at, "a spacious view keeps the ring at the press");
        for (slot, rect, _) in &layout.pills {
            let end = rect.pos + rect.size;
            let aligned = match slot {
                0 => rect.center().x == at.x && end.y < at.y,
                1 => rect.pos.x > at.x && end.y < at.y,
                2 => rect.pos.x > at.x && rect.center().y == at.y,
                3 => rect.pos.x > at.x && rect.pos.y > at.y,
                4 => rect.center().x == at.x && rect.pos.y > at.y,
                5 => end.x < at.x && rect.pos.y > at.y,
                6 => end.x < at.x && rect.center().y == at.y,
                _ => false,
            };
            assert!(aligned, "slot {slot} places its pill in its assigned compass direction");
        }
        let narrow_round = narrow.pills.iter().find(|p| p.0 == 2).unwrap().1;
        assert!(narrow.pills.iter().any(|p| p.2.len() > 1) || narrow_round.pos.x - narrow.centre.x < 72.0, "in a narrow view labels wrap or the ring shrinks");
        assert!(right.centre.x < right_press.x, "a press near the right edge moves the smallest ring inward");
        // the hot command's words sit beside its pill, inside the view, over no pill and not the hub
        for (case, view, layout) in [("middle", view, &layout), ("narrow", narrow_view, &narrow), ("right edge", view, &right)] {
            let bounds = view.add_margin(dvec2(-8.0, -8.0));
            let hub = Rect { pos: layout.centre, size: DVec2::default() }.add_margin(DVec2::all(HUB_RADIUS));
            for item in &items {
                let (chip, lines) = chip_rect(view, layout, item.slot, layout.centre, &item.words).expect("every hot command has its words");
                assert_eq!(lines.join(" "), item.words, "{case}: the chip of slot {} keeps all its words", item.slot);
                assert!(chip.is_inside_of(bounds), "{case}: the chip of slot {} stays inside the view", item.slot);
                assert!(!chip.intersects(hub), "{case}: the chip of slot {} leaves the hub clear", item.slot);
                assert!(layout.pills.iter().all(|(_, pill, _)| !chip.intersects(*pill)), "{case}: the chip of slot {} covers no pill", item.slot);
            }
        }

        let selector = menu_items(&[pick("body")], None);
        let wrapped = menu_layout(view, dvec2(view.pos.x + 45.0, at.y), &selector);
        assert_eq!(wrapped.pills[0].2, ["Insert", "Selector"], "a body offers Insert Selector and its pill wraps at the space when both words fit separately");

        let mut menu = MarkingMenu::open(PaneId::PLATE_ZERO, view, at, items);
        assert_eq!(menu_hot(&menu, &layout, at + dvec2(10.0, 0.0)), None, "the dead radius leaves the ring idle");
        assert_eq!(menu_hot(&menu, &layout, at + dvec2(40.0, 0.0)), Some(2), "a 40 pt east stroke selects Round");
        assert_eq!(menu_hot(&menu, &layout, at + dvec2(-DIAGONAL, -DIAGONAL) * 40.0), None, "a 40 pt north-west stroke leaves the empty slot idle");
        let shell = layout.pills.iter().find(|p| p.0 == 5).unwrap().1;
        assert_eq!(menu_hot(&menu, &layout, shell.center()), Some(5), "pointing at the Shell pill selects Shell");
        menu.at = right_press;
        let chamfer = right.pills.iter().find(|p| p.0 == 3).unwrap().1;
        assert_eq!(menu_hot(&menu, &right, chamfer.center()), Some(3), "a shifted pill takes precedence over the sector from the press");
        assert_eq!(menu_hot(&menu, &right, right_press - dvec2(0.0, 20.0)), Some(0), "an inward shift keeps the stroke origin at the press");
    }

    #[test]
    fn pick_filter_combinations_and_wire_names() {
        let f = PickFilter::EDGE_ONLY;
        assert_eq!(f.worker_name(), "edge");
        assert!(f.button_active(PickKind::Edge) && !f.button_active(PickKind::Vertex) && !f.button_active(PickKind::Any));

        // Shift-click Vertex adds it alongside Edge.
        let ve = f.toggle_kind(PickKind::Vertex);
        assert_eq!(ve.worker_name(), "vertex+edge");
        assert!(ve.button_active(PickKind::Vertex) && ve.button_active(PickKind::Edge) && !ve.button_active(PickKind::Face));
        assert!(ve.is_explicit_subpick());

        // Shift-click Face adds all three sub-elements while keeping individual buttons lit.
        let vef = ve.toggle_kind(PickKind::Face);
        assert_eq!(vef.worker_name(), "any");
        assert!(!vef.is_any_preset());
        assert!(vef.button_active(PickKind::Vertex) && vef.button_active(PickKind::Edge) && vef.button_active(PickKind::Face));
        assert!(!vef.button_active(PickKind::Any));

        // Shift-clicking Edge off from ANY leaves Vertex + Face.
        let vf = PickFilter::ANY.toggle_kind(PickKind::Edge);
        assert_eq!(vf.worker_name(), "vertex+face");
        assert!(vf.button_active(PickKind::Vertex) && vf.button_active(PickKind::Face) && !vf.button_active(PickKind::Edge));

        // Shift-clicking the sole active kind keeps it active (never empty).
        assert_eq!(PickFilter::VERTEX_ONLY.toggle_kind(PickKind::Vertex), PickFilter::VERTEX_ONLY);

        // Body combines with sub-elements cleanly.
        let eb = PickFilter::EDGE_ONLY.toggle_kind(PickKind::Body);
        assert_eq!(eb.worker_name(), "edge+body");
        assert!(eb.button_active(PickKind::Edge) && eb.button_active(PickKind::Body));
        assert!(!eb.is_explicit_subpick());
    }
}
