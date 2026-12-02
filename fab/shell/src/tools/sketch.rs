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
use crate::tools::session;
use makepad_widgets_core::*;

/// How far over the plane each finished spline moves it (mm).
pub const STEP: f64 = 10.0;
/// How near a point or a line (points on screen) a click takes it.
const REACH: f64 = 8.0;
/// Two points nearer than this (mm) are one: a double click places no second point.
const SAME_POINT: f64 = 0.3;
/// The widget's arms and ring on screen (points).
pub const ARM: f64 = 72.0;
pub const RING: f64 = 52.0;
/// Curve steps a span, drawn and picked.
const PER: usize = 12;

/// A spline by its sketch and name.
pub type Key = (String, String);

/// A change under way: a drag (the pointer held: it applies when let go), or G (grab), R (turn),
/// S (scale) after the pointer (it applies on a click or Enter).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EditKind {
    Grab,
    Turn,
    Scale,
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
    pub anchor: Option<[f64; 2]>,
    pub sketch: Option<String>,
    pub selected: Vec<Key>,
    pub picked: Option<Key>,
    pub picked_points: Vec<usize>,
    pub change: Option<Change>,
    /// A shape's handle held: the spline, which handle, the shape as it was, and the pointer on
    /// its plane now.
    pub grip: Option<(Key, Grip, SketchShape, [f64; 2])>,
    /// An extrusion's height arrow held: its sketch and solid, how it was made, where the
    /// pointer pressed, screen points per mm up, and the height now.
    pub lift: Option<Lift>,
    /// The selected splines whose fill is selected (the rest: their outline).
    pub fills: Vec<Key>,
    /// Snapping on (the sketch row's Snap), and what the pointer snapped to last: drawn.
    pub snap: bool,
    pub snapped: Option<Snapped>,
}

/// What a point snapped to: where, and what it is (`Origin`, `Centre`, `Point`, `X axis`...).
#[derive(Clone, Debug, PartialEq)]
pub struct Snapped {
    pub at: [f64; 2],
    pub z: f64,
    pub what: &'static str,
}

/// How near (points on screen) a snap target takes the pointer.
const SNAP: f64 = 10.0;

/// Where the world's axes cross (Design's origin: the bed's middle, where the ground grid's red
/// and green lines meet).
pub fn origin(state: &AppState) -> [f64; 2] {
    [(state.plate.bed_min[0] + state.plate.bed_max[0]) * 0.5, (state.plate.bed_min[1] + state.plate.bed_max[1]) * 0.5]
}

/// `p` (plate mm on the plane at `z`) snapped, while snapping is on: to the origin, the splines'
/// points and middles (above or below: one drawn over another lines up with it) within reach on
/// screen, else onto an axis through the origin, else to the millimetre. The splines `skip`
/// names (those moving) are no targets. What it snapped to, if anything but the millimetre.
pub fn snap(state: &AppState, rect: Rect, pane: PaneId, z: f64, p: [f64; 2], skip: &[Key]) -> ([f64; 2], Option<Snapped>) {
    if !session::with(|s| s.sketch.snap) {
        return (p, None);
    }
    let Some(at) = screen(state, rect, pane, p, z) else { return (p, None) };
    let o = origin(state);
    let mut targets: Vec<([f64; 2], &'static str)> = vec![(o, "Origin")];
    for s in state.plate.sketches.iter().filter(|s| !skip.iter().any(|k| k.0 == s.instance && k.1 == s.name)) {
        targets.push((s.shape.map_or_else(|| centre(&s.points), |sh| sh.center), "Centre"));
        if s.shape.is_none_or(|sh| sh.kind != ShapeKind::Circle) {
            targets.extend(s.points.iter().map(|q| (*q, "Point")));
        }
    }
    let near = targets.iter().filter_map(|(q, what)| {
        let d = (screen(state, rect, pane, *q, z)? - at).length();
        (d <= SNAP).then_some((*q, *what, d))
    }).min_by(|a, b| a.2.total_cmp(&b.2));
    if let Some((q, what, _)) = near {
        return (q, Some(Snapped { at: q, z, what }));
    }
    // onto an axis: its line through the origin within reach
    let off_x = screen(state, rect, pane, [p[0], o[1]], z).map(|q| (q - at).length());
    let off_y = screen(state, rect, pane, [o[0], p[1]], z).map(|q| (q - at).length());
    let mm = |v: f64| v.round();
    match (off_x.filter(|d| *d <= SNAP), off_y.filter(|d| *d <= SNAP)) {
        (Some(dx), Some(dy)) if dx <= dy => { let q = [mm(p[0]), o[1]]; (q, Some(Snapped { at: q, z, what: "X axis" })) }
        (_, Some(_)) => { let q = [o[0], mm(p[1])]; (q, Some(Snapped { at: q, z, what: "Y axis" })) }
        (Some(_), None) => { let q = [mm(p[0]), o[1]]; (q, Some(Snapped { at: q, z, what: "X axis" })) }
        (None, None) => ([mm(p[0]), mm(p[1])], None),
    }
}

#[derive(Clone, Debug)]
pub struct Lift {
    pub instance: String,
    pub solid: String,
    pub make: SketchMake,
    pub from: DVec2,
    pub per_up: DVec2,
    pub height: f64,
    /// The taper knob held: the taper it is at (else the height arrow is).
    pub taper: Option<f64>,
    /// A fill pushed up that has no solid yet: let go, it is extruded this high.
    pub fresh: bool,
    /// A bevel knob held: whether the top's (else the bottom's), and the bevel it is at.
    pub bevel: Option<(bool, f64)>,
}

/// An extrusion with its top (or its bottom) bevel `v` mm.
pub fn with_bevel(m: &SketchMake, top: bool, v: f64) -> SketchMake {
    let mut m = m.clone();
    if let SketchMake::Extrude { top: t, bottom: b, .. } = &mut m {
        *if top { t } else { b } = v;
    }
    m
}

/// The bevel knobs of the one selected spline's extrusion, across from the taper knob (on its
/// outline's -X side): the top edge's, down the side as far as the top bevel reaches, and the
/// bottom edge's, up it as far as the bottom one. Each: where it shows, whether it is the top's,
/// the side's point under it (plate mm) and its bevel. None for a wall or nothing extruded.
pub fn bevel_knobs(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Vec<(DVec2, bool, [f64; 2], f64)> {
    let Some((s, Some((_, SketchMake::Extrude { height, top, bottom, taper, .. })))) = lift_target(state, d) else { return Vec::new() };
    let c = centre(&s.points);
    let reach = s.points.iter().map(|p| c[0] - p[0]).fold(0.0, f64::max).max(1.0);
    let held = d.lift.as_ref();
    let h = held.filter(|l| l.taper.is_none() && l.bevel.is_none()).map_or(height, |l| l.height).max(1e-6);
    let t = held.and_then(|l| l.taper).unwrap_or(taper);
    let (tb, bb) = match held.and_then(|l| l.bevel) {
        Some((true, v)) => (v, bottom),
        Some((false, v)) => (top, v),
        None => (top, bottom),
    };
    // (the side leans with the taper: the knob on it at its height)
    let side = |z: f64| [c[0] - reach * (1.0 + (t - 1.0) * ((z - s.z) / h).clamp(0.0, 1.0)), c[1]];
    let mut out = Vec::new();
    for (is_top, z, v) in [(true, s.z + h - tb, tb), (false, s.z + bb, bb)] {
        let xy = side(z);
        if let Some(at) = screen(state, rect, pane, xy, z) {
            out.push((at, is_top, xy, v));
        }
    }
    // (seen straight down both are one point: the bottom's stands off to the side)
    if let [a, b] = &mut out[..] {
        if (a.0 - b.0).length() < 10.0 {
            b.0 = a.0 + dvec2(-18.0, 0.0);
        }
    }
    out
}

/// How deep an extrusion's bevels may go: 40 % of its height and of its outline's narrowest side
/// (the script's own limit).
fn bevel_most(s: &SketchSpline, height: f64) -> f64 {
    let (lo, hi) = s.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
    (height * 0.4).min((hi[0] - lo[0]).min(hi[1] - lo[1]) * 0.4).max(0.0)
}

/// Where along the upright through `xy` (plate mm) the pointer's ray passes closest: a height.
fn height_on(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, xy: [f64; 2]) -> Option<f64> {
    let ray = ViewProjector::new(*state.view.camera(pane), rect).ray(pos);
    let o = [ray.origin.x as f64 * 1000.0, ray.origin.y as f64 * 1000.0, ray.origin.z as f64 * 1000.0];
    let d = [ray.dir.x as f64, ray.dir.y as f64, ray.dir.z as f64];
    let w = [xy[0] - o[0], xy[1] - o[1], -o[2]];
    let (b, dd) = (d[2], d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    let denom = dd - b * b;
    if denom < 1e-9 {
        return None;
    }
    let e = d[0] * w[0] + d[1] * w[1] + d[2] * w[2];
    Some((b * e - dd * w[2]) / denom)
}

/// An extrusion's or a wall's taper (1: straight up).
pub fn taper_of(m: &SketchMake) -> Option<f64> {
    match m {
        SketchMake::Extrude { taper, .. } | SketchMake::Wall { taper, .. } => Some(*taper),
        _ => None,
    }
}

/// `m` tapered to `t`.
pub fn with_taper(m: &SketchMake, t: f64) -> SketchMake {
    let mut m = m.clone();
    if let SketchMake::Extrude { taper, .. } | SketchMake::Wall { taper, .. } = &mut m {
        *taper = t;
    }
    m
}

/// What the height arrow stands on: the one selected spline, with its extrusion (sheet or wall)
/// when it has one, else with its fill selected (pushed up, it is extruded).
fn lift_target<'a>(state: &'a AppState, d: &SketchDraft) -> Option<(&'a SketchSpline, Option<(String, SketchMake)>)> {
    let [k] = d.selected.as_slice() else { return None };
    if d.change.is_some() || d.grip.is_some() {
        return None;
    }
    let s = find(state, k)?;
    match extrusion_of(state, s) {
        Some(e) => height_of(&e.1).map(|_| (s, Some(e))),
        None => (s.closed && s.points.len() >= 3 && d.fills.contains(k)).then_some((s, None)),
    }
}

/// How far up a fill's arrow shows before it is pushed (screen points).
pub const STUB: f64 = 40.0;

/// Screen travel per mm up from `c` at height `z` (seen straight down: a screen-up stand-in).
fn per_up_at(state: &AppState, rect: Rect, pane: PaneId, c: [f64; 2], z: f64) -> Option<DVec2> {
    let (a, b) = (screen(state, rect, pane, c, z)?, screen(state, rect, pane, c, z + 1.0)?);
    Some(if (b - a).length() < 0.3 { dvec2(0.0, -2.0) } else { b - a })
}

/// The extrusion, sheet or wall standing on spline `s`, if one does: its solid's name and how
/// it is made.
pub fn extrusion_of(state: &AppState, s: &SketchSpline) -> Option<(String, SketchMake)> {
    state.plate.sketch_solids.iter()
        .find(|(i, _, m)| *i == s.instance && matches!(m, SketchMake::Extrude { of, .. } | SketchMake::Wall { of, .. } if *of == s.name))
        .map(|(_, n, m)| (n.clone(), m.clone()))
}

/// How high an extrusion, a sheet or a wall stands.
pub fn height_of(m: &SketchMake) -> Option<f64> {
    match m {
        SketchMake::Extrude { height, .. } | SketchMake::Wall { height, .. } => Some(*height),
        _ => None,
    }
}

/// `m` standing `h` mm high.
pub fn with_height(m: &SketchMake, h: f64) -> SketchMake {
    let mut m = m.clone();
    if let SketchMake::Extrude { height, .. } | SketchMake::Wall { height, .. } = &mut m {
        *height = h;
    }
    m
}

/// The height arrow of the one selected spline's extrusion: its foot and its tip on screen, and
/// the height. None while something else changes.
pub fn lift_arrow(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<(DVec2, DVec2, f64)> {
    let (s, made) = lift_target(state, d)?;
    let c = centre(&s.points);
    let foot = screen(state, rect, pane, c, s.z)?;
    let Some((_, make)) = made else {
        // a fill not yet pushed: a stub up from its middle, then as high as it is pushed
        let h = d.lift.as_ref().map_or(0.0, |l| l.height);
        let up = per_up_at(state, rect, pane, c, s.z)?;
        let stub = foot + up / up.length().max(1e-9) * STUB;
        let tip = foot + up * h;
        return Some((foot, if (tip - foot).length() > STUB { tip } else { stub }, h));
    };
    let h = d.lift.as_ref().filter(|l| l.taper.is_none()).map_or(height_of(&make)?, |l| l.height);
    let top = screen(state, rect, pane, c, s.z + h)?;
    // (seen straight down the tip is on the foot: it stands off up the screen)
    let tip = if (top - foot).length() < 12.0 { foot + dvec2(0.0, -STUB) } else { top };
    Some((foot, tip, h))
}

/// The taper knob of the one selected spline's extrusion: on its top's rim across from the
/// middle, along the plate's X. Where it shows, the top's middle, the rim's reach at a taper of
/// 1, the top's height, the taper.
pub fn taper_knob(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<(DVec2, [f64; 2], f64, f64, f64)> {
    let (s, Some((_, make))) = lift_target(state, d)? else { return None };
    let c = centre(&s.points);
    let reach = s.points.iter().map(|p| p[0] - c[0]).fold(0.0, f64::max).max(1.0);
    let held = d.lift.as_ref();
    let h = held.filter(|l| l.taper.is_none()).map_or(height_of(&make)?, |l| l.height);
    let t = held.and_then(|l| l.taper).unwrap_or(taper_of(&make)?);
    let top = s.z + h;
    let at = screen(state, rect, pane, [c[0] + reach * t, c[1]], top)?;
    // (seen straight down the knob sits on the height arrow's tip: it stands off to the side)
    let tip = screen(state, rect, pane, c, top)?;
    let at = if (at - tip).length() < 16.0 { tip + dvec2(24.0, 0.0) } else { at };
    Some((at, c, reach, top, t))
}

impl Default for SketchDraft {
    fn default() -> Self {
        Self {
            points: Vec::new(), z: 0.0, hover: None, smooth: true, shape: None, sides: 6, anchor: None, sketch: None,
            selected: Vec::new(), picked: None, picked_points: Vec::new(), change: None, grip: None, lift: None,
            fills: Vec::new(), snap: true, snapped: None,
        }
    }
}

/// A shape's handles: a rectangle's corners (0..4: -x-y, +x-y, +x+y, -x+y) and its rounding, a
/// round shape's radius, a star's inner radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    Corner(u8),
    Rounding,
    Radius,
    Inner,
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
        ShapeKind::Circle => vec![(Grip::Radius, place([shape.size[0], 0.0]))],
        ShapeKind::Polygon => vec![(Grip::Radius, place([shape.size[0] * up.cos(), shape.size[0] * up.sin()]))],
        ShapeKind::Star => {
            let n = shape.sides.max(3) as f64;
            let inner = up + std::f64::consts::PI / n;
            vec![(Grip::Radius, place([0.0, shape.size[0]])), (Grip::Inner, place([shape.size[1] * inner.cos(), shape.size[1] * inner.sin()]))]
        }
    }
}

/// `shape` with handle `grip` moved to `to` (plate mm on its plane): a corner opposite the fixed
/// one, the rounding along the top edge, a radius from the middle.
pub fn gripped(shape: &SketchShape, grip: Grip, to: [f64; 2]) -> SketchShape {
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
            let mid = [(fixed[0] + l[0]) * 0.5, (fixed[1] + l[1]) * 0.5];
            out.size = [(l[0] - fixed[0]).abs().max(0.5), (l[1] - fixed[1]).abs().max(0.5)];
            out.center = place(mid);
            out.corner = out.corner.min(out.size[0].min(out.size[1]) * 0.5);
        }
        Grip::Rounding => {
            let (hw, hh) = (shape.size[0].abs() * 0.5, shape.size[1].abs() * 0.5);
            out.corner = (hw - l[0]).clamp(0.0, hw.min(hh));
        }
        Grip::Radius => {
            out.size[0] = l[0].hypot(l[1]).max(0.5);
            if shape.kind == ShapeKind::Star {
                out.size[1] = out.size[1].min(out.size[0] * 0.95);
            }
        }
        Grip::Inner => out.size[1] = l[0].hypot(l[1]).clamp(0.2, shape.size[0] * 0.95),
    }
    out
}

/// A spline of `shape`: its outline as the spline's points.
pub fn shaped(base: &SketchSpline, shape: SketchShape) -> SketchSpline {
    let (points, smooth) = shape.outline();
    SketchSpline { points, smooth, closed: true, shape: Some(shape), ..base.clone() }
}

/// The shape a drag from `a` to `b` draws (plate mm): a rectangle across them, a round shape
/// about `a` through `b`. None while it is too small.
pub fn drawn_shape(kind: ShapeKind, sides: u32, a: [f64; 2], b: [f64; 2]) -> Option<SketchShape> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let r = dx.hypot(dy);
    let shape = match kind {
        ShapeKind::Rect => SketchShape { kind, center: [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], size: [dx.abs(), dy.abs()], corner: 0.0, sides: 4, turn: 0.0 },
        ShapeKind::Circle => SketchShape { kind, center: a, size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0 },
        ShapeKind::Polygon => SketchShape { kind, center: a, size: [r, 0.0], corner: 0.0, sides: sides.max(3), turn: 0.0 },
        ShapeKind::Star => SketchShape { kind, center: a, size: [r, r * 0.45], corner: 0.0, sides: sides.max(3), turn: 0.0 },
    };
    let big = if kind == ShapeKind::Rect { shape.size[0] >= 1.0 && shape.size[1] >= 1.0 } else { r >= 1.0 };
    big.then_some(shape)
}

impl SketchDraft {
    /// The spline being drawn, ended (closed on its first point, or open): taken from the draft
    /// (the plane raised by [`STEP`]) to be written into the plate. None for too few points
    /// (three to close, two to end open).
    pub fn finish(&mut self, closed: bool) -> Option<SketchSection> {
        if self.points.len() < if closed { 3 } else { 2 } {
            return None;
        }
        let points = std::mem::take(&mut self.points);
        let section = SketchSection { z: self.z, points, smooth: self.smooth, closed, shape: None };
        self.z += STEP;
        Some(section)
    }
}

const TOO_FEW: &str = "A spline needs two points (three to close it on its first)";
const OFF_THE_PLANE: &str = "Sketch: click over the bed";

/// Whether the sketch tool draws: chosen, in Design, with edits allowed.
pub fn active(state: &AppState) -> bool {
    state.tool == Tool::Sketch && state.ui.in_mode(PlateMode::Design) && !state.slice_blocks_edits()
}

/// Whether splines are picked and changed here (the Select tool or the sketch tool, in Design).
pub fn editing(state: &AppState) -> bool {
    matches!(state.tool, Tool::Select | Tool::Sketch) && state.ui.in_mode(PlateMode::Design) && !state.slice_blocks_edits()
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

/// A spline as a change under way began with it (its snapshot), else as the plate has it.
fn look(state: &AppState, d: &SketchDraft, key: &Key) -> Option<SketchSpline> {
    d.change.as_ref().and_then(|e| e.base.iter().find(|s| s.instance == key.0 && s.name == key.1)).or_else(|| find(state, key)).cloned()
}

/// The splines a change would start from: the selected ones and the picked points' one.
fn base(state: &AppState, d: &SketchDraft) -> Vec<SketchSpline> {
    d.selected.iter().chain(d.picked.iter()).filter_map(|k| find(state, k)).cloned().collect()
}

fn find<'a>(state: &'a AppState, key: &Key) -> Option<&'a SketchSpline> {
    state.plate.sketches.iter().find(|s| s.instance == key.0 && s.name == key.1)
}

fn key(s: &SketchSpline) -> Key {
    (s.instance.clone(), s.name.clone())
}

/// The selected splines, as the plate has them.
pub fn selected(state: &AppState) -> Vec<&SketchSpline> {
    draft().selected.iter().filter_map(|k| find(state, k)).collect()
}

/// The sketch a new spline goes to: the selected spline's, else the one drawn into last, else a
/// new one (`sketch1`, `sketch2`, ... free among the plate's scripts).
pub fn target(state: &AppState) -> String {
    if let Some(s) = selected(state).first() {
        return s.instance.clone();
    }
    if let Some(name) = session::with(|s| s.sketch.sketch.clone()) {
        return name;
    }
    let taken = |n: &str| state.plate.parts.iter().any(|p| p.script == n) || state.plate.sketches.iter().any(|s| s.instance == n);
    (1..).map(|i| format!("sketch{i}")).find(|n| !taken(n)).unwrap()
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

/// Where a plate point (mm) shows in the view.
pub fn screen(state: &AppState, rect: Rect, pane: PaneId, p: [f64; 2], z: f64) -> Option<DVec2> {
    ViewProjector::new(*state.view.camera(pane), rect).project(vec3((p[0] * 1e-3) as f32, (p[1] * 1e-3) as f32, (z * 1e-3) as f32))
}

/// The points a spline draws through: smooth, a Catmull-Rom curve (`per` steps a span) through
/// every point, closed or open; straight, its corners. What the view draws and picks.
pub fn curve(points: &[[f64; 2]], smooth: bool, closed: bool, per: usize) -> Vec<[f64; 2]> {
    let n = points.len();
    if !smooth || n < 3 {
        let mut out = points.to_vec();
        if closed && n > 2 {
            out.push(points[0]);
        }
        return out;
    }
    let at = |i: isize| -> [f64; 2] {
        if closed { points[i.rem_euclid(n as isize) as usize] } else { points[i.clamp(0, n as isize - 1) as usize] }
    };
    let spans = if closed { n } else { n - 1 };
    let mut out = Vec::with_capacity(spans * per + 1);
    for i in 0..spans as isize {
        let [p0, p1, p2, p3] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
        for k in 0..per {
            let t = k as f64 / per as f64;
            let (t2, t3) = (t * t, t * t * t);
            out.push(std::array::from_fn(|c| {
                0.5 * (2.0 * p1[c] + (p2[c] - p0[c]) * t + (2.0 * p0[c] - 5.0 * p1[c] + 4.0 * p2[c] - p3[c]) * t2
                    + (3.0 * p1[c] - p0[c] - 3.0 * p2[c] + p3[c]) * t3)
            }));
        }
    }
    out.push(if closed { points[0] } else { points[n - 1] });
    out
}

pub fn centre(points: &[[f64; 2]]) -> [f64; 2] {
    let (lo, hi) = points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
    });
    [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5]
}

/// What a change turns and scales about (plate mm, with its height): the picked points' middle,
/// else the selected splines' (the middle of their middles).
fn middle(state: &AppState, d: &SketchDraft, points: bool) -> Option<([f64; 2], f64)> {
    if points {
        let s = look(state, d, d.picked.as_ref()?)?;
        let picked: Vec<[f64; 2]> = d.picked_points.iter().filter_map(|&i| s.points.get(i).copied()).collect();
        return (!picked.is_empty()).then(|| (centre(&picked), s.z));
    }
    let sel: Vec<SketchSpline> = d.selected.iter().filter_map(|k| look(state, d, k)).collect();
    if sel.is_empty() {
        return None;
    }
    let n = sel.len() as f64;
    let (c, z) = sel.iter().fold(([0.0; 2], 0.0), |(c, z), s| {
        let m = centre(&s.points);
        ([c[0] + m[0] / n, c[1] + m[1] / n], z + s.z / n)
    });
    Some((c, z))
}

/// Screen points per mm along X, Y and Z at `c` (height `z`).
fn per_mm(state: &AppState, rect: Rect, pane: PaneId, c: [f64; 2], z: f64) -> Option<[DVec2; 3]> {
    let o = screen(state, rect, pane, c, z)?;
    Some([
        screen(state, rect, pane, [c[0] + 1.0, c[1]], z)? - o,
        screen(state, rect, pane, [c[0], c[1] + 1.0], z)? - o,
        screen(state, rect, pane, c, z + 1.0)? - o,
    ])
}

/// The splines as the change under way leaves them (the ones it changes; none without one).
pub fn changed(state: &AppState, d: &SketchDraft) -> Vec<SketchSpline> {
    if let Some((k, grip, shape, to)) = &d.grip {
        return find(state, k).map(|s| vec![shaped(s, gripped(shape, *grip, *to))]).unwrap_or_default();
    }
    let Some(e) = d.change.as_ref().filter(|e| e.started) else { return Vec::new() };
    let Some((mid, _)) = middle(state, d, e.points) else { return Vec::new() };
    // the move: along an axis (the pointer's travel read along it on screen), else over the plane
    let along = |a: Axis| {
        let v = e.per_mm[a as usize];
        if v.lengthsquared() < 1e-9 { 0.0 } else { dot(e.to - e.from, v) / v.lengthsquared() }
    };
    let by = match e.axis {
        Some(Axis::X) => [along(Axis::X), 0.0, 0.0],
        Some(Axis::Y) => [0.0, along(Axis::Y), 0.0],
        Some(Axis::Z) if !e.points => [0.0, 0.0, along(Axis::Z)],
        Some(Axis::Z) => [0.0; 3],
        None => [e.to_plane[0] - e.from_plane[0], e.to_plane[1] - e.from_plane[1], 0.0],
    };
    // the turn and the scale read the pointer about the pivot on screen; a turn's sense follows
    // how the plate's X and Y lie on screen (seen from below, the other way)
    let (a, b) = (e.from - e.pivot, e.to - e.pivot);
    let hand = { let (x, y) = (e.per_mm[0], e.per_mm[1]); (x.x * y.y - x.y * y.x).signum() };
    let turn = (b.y.atan2(b.x) - a.y.atan2(a.x)) * hand;
    let ratio = if a.length() > 1.0 { b.length() / a.length() } else { 1.0 };
    let scale = match e.axis { Some(Axis::X) => [ratio, 1.0], Some(Axis::Y) => [1.0, ratio], _ => [ratio, ratio] };
    let (sn, cs) = turn.sin_cos();
    let map = |p: [f64; 2]| -> [f64; 2] {
        match e.kind {
            EditKind::Grab => [p[0] + by[0], p[1] + by[1]],
            EditKind::Turn => {
                let (x, y) = (p[0] - mid[0], p[1] - mid[1]);
                [mid[0] + x * cs - y * sn, mid[1] + x * sn + y * cs]
            }
            EditKind::Scale => [mid[0] + (p[0] - mid[0]) * scale[0], mid[1] + (p[1] - mid[1]) * scale[1]],
        }
    };
    if e.points {
        let Some(s) = d.picked.as_ref().and_then(|k| look(state, d, k)) else { return Vec::new() };
        let points = s.points.iter().enumerate().map(|(i, p)| if d.picked_points.contains(&i) { map(*p) } else { *p }).collect();
        return vec![SketchSpline { points, ..s.clone() }];
    }
    d.selected.iter().filter_map(|k| look(state, d, k)).map(|s| {
        let z = if e.kind == EditKind::Grab { (s.z + by[2]).max(0.0) } else { s.z };
        // a shape keeps its parameters: its middle moves, its turn and its size change
        if let Some(shape) = s.shape {
            let mut out = shape;
            out.center = map(shape.center);
            match e.kind {
                EditKind::Turn => out.turn = shape.turn + turn.to_degrees(),
                // (a rectangle along the axis a scale keeps to; round shapes alike all round)
                EditKind::Scale => {
                    out.size = if shape.kind == ShapeKind::Rect { [shape.size[0] * scale[0], shape.size[1] * scale[1]] } else { [shape.size[0] * ratio, shape.size[1] * ratio] };
                    out.corner = shape.corner * scale[0].min(scale[1]);
                }
                EditKind::Grab => {}
            }
            return SketchSpline { z, ..shaped(&s, out) };
        }
        SketchSpline { points: s.points.iter().map(|p| map(*p)).collect(), z, ..s.clone() }
    }).collect()
}

/// The transform widget of the picked control points, else of the selected splines: its middle
/// on screen, each axis's arm end (none for an axis seen end on, nor Z for points), the ring and
/// the scale square.
pub struct Widget {
    pub at: DVec2,
    pub arms: [Option<DVec2>; 3],
    pub ring: Vec<DVec2>,
    pub square: Option<DVec2>,
}

pub fn widget(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<Widget> {
    if d.selected.is_empty() || d.change.as_ref().is_some_and(|e| e.started && !e.held) {
        return None;
    }
    // the picked points' (they stay on their plane: no Z), else the selected splines'; while a
    // drag moves them, where it has them
    let points = !d.picked_points.is_empty();
    let (c, z) = match changed(state, d).as_slice() {
        moved if !moved.is_empty() && d.change.as_ref().is_some_and(|e| e.held && e.kind == EditKind::Grab) => {
            if points {
                let s = &moved[0];
                let picked: Vec<[f64; 2]> = d.picked_points.iter().filter_map(|&i| s.points.get(i).copied()).collect();
                (centre(&picked), s.z)
            } else {
                let n = moved.len() as f64;
                moved.iter().fold(([0.0; 2], 0.0), |(c, z), s| { let m = centre(&s.points); ([c[0] + m[0] / n, c[1] + m[1] / n], z + s.z / n) })
            }
        }
        _ => middle(state, d, points)?,
    };
    let at = screen(state, rect, pane, c, z)?;
    let per = per_mm(state, rect, pane, c, z)?;
    let mut arms = per.map(|v| (v.length() > 1e-6 && v.length() / per.iter().map(|w| w.length()).fold(0.0, f64::max) > 0.15).then(|| at + v.normalize() * ARM));
    if points {
        arms[2] = None;
    }
    let mm = (per[0].length() + per[1].length()) * 0.5;
    if mm < 1e-6 {
        return Some(Widget { at, arms, ring: Vec::new(), square: None });
    }
    let r = RING / mm;
    let ring: Vec<DVec2> = (0..=48).filter_map(|i| {
        let a = i as f64 / 48.0 * std::f64::consts::TAU;
        screen(state, rect, pane, [c[0] + r * a.cos(), c[1] + r * a.sin()], z)
    }).collect();
    let q = std::f64::consts::FRAC_PI_4;
    let square = screen(state, rect, pane, [c[0] + r * q.cos(), c[1] + r * q.sin()], z);
    Some(Widget { at, arms, ring, square })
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

/// What of the widget is under `pos`: the change it starts, along which axis.
fn widget_at(w: &Widget, pos: DVec2) -> Option<(EditKind, Option<Axis>)> {
    if w.square.is_some_and(|s| (s - pos).length() <= REACH) {
        return Some((EditKind::Scale, None));
    }
    for (i, axis) in [Axis::X, Axis::Y, Axis::Z].into_iter().enumerate() {
        if let Some(end) = w.arms[i] {
            if to_segment(pos, w.at + (end - w.at) * 0.2, end) <= REACH * 0.75 {
                return Some((EditKind::Grab, Some(axis)));
            }
        }
    }
    if (pos - w.at).length() <= REACH * 1.4 {
        return Some((EditKind::Grab, None));
    }
    if to_polyline(pos, &w.ring) <= REACH * 0.75 {
        return Some((EditKind::Turn, None));
    }
    None
}

/// The handle under `pos` of the selected shape (one selected, none of it changing).
fn grip_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, d: &SketchDraft) -> Option<(Key, Grip, SketchShape)> {
    let [k] = d.selected.as_slice() else { return None };
    let s = find(state, k)?;
    let shape = s.shape?;
    grips(&shape).into_iter().find(|(_, p)| screen(state, rect, pane, *p, s.z).is_some_and(|at| (at - pos).length() <= REACH)).map(|(g, _)| (k.clone(), g, shape))
}

/// The control point under `pos` of a selected spline: its spline and index.
fn point_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, d: &SketchDraft) -> Option<(Key, usize)> {
    let mut best: Option<(Key, usize, f64)> = None;
    for s in d.selected.iter().filter_map(|k| find(state, k)).filter(|s| s.shape.is_none()) {
        for (i, p) in s.points.iter().enumerate() {
            let Some(at) = screen(state, rect, pane, *p, s.z) else { continue };
            let dist = (at - pos).length();
            if dist <= REACH && best.as_ref().is_none_or(|b| dist < b.2) {
                best = Some((key(s), i, dist));
            }
        }
    }
    best.map(|(k, i, _)| (k, i))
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
    curve(&s.points, s.smooth, true, PER).into_iter().map(|p| screen(state, rect, pane, p, s.z)).collect()
}

/// The closed spline whose fill is under `pos`: the smallest one round it.
fn fill_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2) -> Option<Key> {
    state.plate.sketches.iter().filter_map(|s| {
        let poly = fill_polygon(state, rect, pane, s)?;
        inside(&poly, pos).then(|| {
            let area: f64 = (0..poly.len()).map(|i| { let (a, b) = (poly[i], poly[(i + 1) % poly.len()]); a.x * b.y - b.x * a.y }).sum::<f64>().abs();
            (key(s), area)
        })
    }).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(k, _)| k)
}

/// The spline whose line passes under `pos`, nearest first.
fn spline_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2) -> Option<Key> {
    let mut best: Option<(Key, f64)> = None;
    for s in &state.plate.sketches {
        let line: Vec<DVec2> = curve(&s.points, s.smooth, s.closed, PER).into_iter().filter_map(|p| screen(state, rect, pane, p, s.z)).collect();
        let dist = to_polyline(pos, &line);
        if dist <= REACH && best.as_ref().is_none_or(|b| dist < b.1) {
            best = Some((key(s), dist));
        }
    }
    best.map(|(k, _)| k)
}

/// Whether the press is the splines' (the navigator leaves it to [`handle`]): a change under
/// way, a control point, the widget, a spline's line; a middle click ending a spline.
pub fn owns_input(state: &AppState, input: &ViewportInput, pane: PaneId) -> bool {
    if !editing(state) {
        return false;
    }
    let d = draft();
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, .. } => {
            d.change.is_some()
                || lift_arrow(state, input.rect, pane, &d).is_some_and(|(_, tip, _)| (tip - pos).length() <= REACH)
                || taper_knob(state, input.rect, pane, &d).is_some_and(|(at, ..)| (at - pos).length() <= REACH)
                || bevel_knobs(state, input.rect, pane, &d).iter().any(|k| (k.0 - pos).length() <= REACH)
                || (active(state) && d.shape.is_some())
                || grip_at(state, input.rect, pane, pos, &d).is_some()
                || point_at(state, input.rect, pane, pos, &d).is_some()
                || widget(state, input.rect, pane, &d).is_some_and(|w| widget_at(&w, pos).is_some())
                || spline_at(state, input.rect, pane, pos).is_some()
                || (!active(state) && fill_at(state, input.rect, pane, pos).is_some())
        }
        // a middle click ends a spline being drawn and confirms a change after the pointer
        ViewportInputKind::PointerDown { button: PointerButton::Middle, .. } => (active(state) && d.points.len() >= 2) || d.change.as_ref().is_some_and(|e| !e.held),
        ViewportInputKind::PointerDown { button: PointerButton::Secondary, .. } => d.change.is_some(),
        _ => false,
    }
}

/// Whether a change after the pointer is under way (the app's keys give it Enter, Escape and the
/// axes).
pub fn changing() -> bool {
    session::with(|s| s.sketch.change.as_ref().is_some_and(|e| !e.held))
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
    edit(cx, |d| d.change = Some(Change {
        kind, points, held: false, axis: None, started: false, from: DVec2::default(), to: DVec2::default(),
        pivot: DVec2::default(), from_plane: [0.0; 2], to_plane: [0.0; 2], per_mm: [DVec2::default(); 3], base,
    }));
    true
}

/// Shift Z during a change after the pointer: free over its plane again.
pub fn free_axis(cx: &mut Cx) {
    edit(cx, |d| if let Some(e) = &mut d.change { e.axis = None; });
}

/// X, Y or Z during a change after the pointer: it keeps to that axis (again: free).
pub fn axis_key(cx: &mut Cx, axis: Axis) -> bool {
    if !changing() {
        return false;
    }
    edit(cx, |d| if let Some(e) = &mut d.change { e.axis = if e.axis == Some(axis) { None } else { Some(axis) }; });
    true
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
    if apply {
        let mut by_sketch: Vec<(String, Vec<SketchSpline>)> = Vec::new();
        for s in changed(state, &d) {
            if look(state, &d, &key(&s)).is_some_and(|old| old == s) {
                continue;
            }
            match by_sketch.iter_mut().find(|(i, _)| *i == s.instance) {
                Some((_, list)) => list.push(s),
                None => by_sketch.push((s.instance.clone(), vec![s])),
            }
        }
        for (instance, splines) in by_sketch {
            cx.action(PartAction::SketchSet { instance, splines });
        }
    } else {
        cx.action(PartAction::SketchPreview(None));
    }
    edit(cx, |d| { d.change = None; d.snapped = None; });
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
    edit(cx, |d| { d.selected.clear(); d.picked = None; d.picked_points.clear(); });
    true
}

/// The view's input for splines. None for what it leaves to the view and the other tools.
pub fn handle(cx: &mut Cx, input: &ViewportInput, state: &AppState, pane: PaneId) -> Option<InputResponse> {
    if !editing(state) {
        return None;
    }
    let crosshair = InputResponse { cursor: Some(MouseCursor::Crosshair), ..InputResponse::consumed() };
    let d = draft();
    // a change under way follows the pointer
    if let Some(e) = d.change.clone() {
        match input.kind {
            ViewportInputKind::PointerMove { pos, .. } => {
                let z = middle(state, &d, e.points).map_or(0.0, |(_, z)| z);
                let mut plane = on_plane(state, input.rect, pos, z, pane).unwrap_or(e.to_plane);
                // a move over the plane snaps where the middle would land (the moving splines no
                // targets): a circle onto the origin, a section over another's middle
                let mut snapped = None;
                if e.started && e.kind == EditKind::Grab && e.axis.is_none() {
                    if let Some((mid, _)) = middle(state, &d, e.points) {
                        let want = [mid[0] + plane[0] - e.from_plane[0], mid[1] + plane[1] - e.from_plane[1]];
                        let skip: Vec<Key> = if e.points { Vec::new() } else { d.selected.clone() };
                        let (got, what) = snap(state, input.rect, pane, z, want, &skip);
                        plane = [e.from_plane[0] + got[0] - mid[0], e.from_plane[1] + got[1] - mid[1]];
                        snapped = what;
                    }
                }
                session::with(|s| s.sketch.snapped = snapped);
                let start = (!e.started).then(|| {
                    let (c, z) = middle(state, &d, e.points).unwrap_or(([0.0; 2], 0.0));
                    (screen(state, input.rect, pane, c, z).unwrap_or(pos), per_mm(state, input.rect, pane, c, z).unwrap_or([DVec2::default(); 3]))
                });
                edit(cx, |d| if let Some(e) = &mut d.change {
                    if let Some((pivot, per)) = start {
                        (e.started, e.from, e.from_plane, e.pivot, e.per_mm) = (true, pos, plane, pivot, per);
                    }
                    (e.to, e.to_plane) = (pos, plane);
                });
                preview(cx, state);
                return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } if e.held => finish(cx, state, true),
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
            // a bevel knob: the pointer's height up the side, from the top edge down (the top's)
            // or from the foot up (the bottom's), as far as the script lets it go
            ViewportInputKind::PointerMove { pos, .. } if lift.bevel.is_some() => {
                let (is_top, _) = lift.bevel?;
                let (s, _) = lift_target(state, &d)?;
                let (_, _, xy, _) = bevel_knobs(state, input.rect, pane, &d).into_iter().find(|k| k.1 == is_top)?;
                let z = height_on(state, input.rect, pane, pos, xy)?;
                let v = if is_top { s.z + lift.height - z } else { z - s.z };
                let v = (v.clamp(0.0, bevel_most(s, lift.height)) * 10.0).round() / 10.0;
                edit(cx, |d| if let Some(l) = &mut d.lift { l.bevel = Some((is_top, v)); });
                let remake = Some((lift.solid.clone(), with_bevel(&lift.make, is_top, v)));
                cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
            }
            // the taper knob: the top's reach across from its middle, over the top's plane
            ViewportInputKind::PointerMove { pos, .. } if lift.taper.is_some() => {
                let (_, c, reach, top, _) = taper_knob(state, input.rect, pane, &d)?;
                let p = on_plane(state, input.rect, pos, top, pane)?;
                let t = (((p[0] - c[0]) / reach).clamp(0.05, 8.0) * 100.0).round() / 100.0;
                // (the app bends the part's mesh to it at once, no build: a taper is a loft, too
                // slow to rebuild at every move; letting go builds it once)
                edit(cx, |d| if let Some(l) = &mut d.lift { l.taper = Some(t); });
                let remake = Some((lift.solid.clone(), with_taper(&lift.make, t)));
                cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerMove { pos, .. } => {
                let up = lift.per_up;
                let by = if up.lengthsquared() < 1e-9 { 0.0 } else { dot(pos - lift.from, up) / up.lengthsquared() };
                let height = height_of(&lift.make)?;
                let h = ((height + by).max(if lift.fresh { 0.0 } else { 0.2 }) * 10.0).round() / 10.0;
                edit(cx, |d| if let Some(l) = &mut d.lift { l.height = h; });
                // (a fill not yet extruded shows its solid's outline over the view: see the overlay)
                if !lift.fresh {
                    let remake = Some((lift.solid.clone(), with_height(&lift.make, h.max(0.2))));
                    cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                }
                return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => {
                if let Some((is_top, v)) = lift.bevel {
                    let now = match &lift.make { SketchMake::Extrude { top, bottom, .. } => if is_top { *top } else { *bottom }, _ => v };
                    if (v - now).abs() > 1e-6 {
                        cx.action(PartAction::SketchRemake { instance: lift.instance.clone(), name: lift.solid.clone(), make: with_bevel(&lift.make, is_top, v) });
                    } else {
                        cx.action(PartAction::SketchPreview(None));
                    }
                } else if let Some(t) = lift.taper {
                    if taper_of(&lift.make).is_some_and(|was| (t - was).abs() > 1e-6) {
                        cx.action(PartAction::SketchRemake { instance: lift.instance.clone(), name: lift.solid.clone(), make: with_taper(&lift.make, t) });
                    }
                } else if lift.fresh {
                    if lift.height >= 0.2 {
                        cx.action(PartAction::SketchMake { instance: lift.instance.clone(), make: with_height(&lift.make, lift.height) });
                    }
                } else if height_of(&lift.make).is_some_and(|h| (lift.height - h).abs() > 1e-6) {
                    cx.action(PartAction::SketchRemake { instance: lift.instance.clone(), name: lift.solid.clone(), make: with_height(&lift.make, lift.height.max(0.2)) });
                }
                edit(cx, |d| d.lift = None);
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                edit(cx, |d| d.lift = None);
                cx.action(PartAction::SketchPreview(None));
                return Some(InputResponse::consumed());
            }
            _ => return None,
        }
    }
    // a shape's handle held follows the pointer on its plane; letting go applies it
    if let Some((k, grip, shape, _)) = d.grip.clone() {
        let z = find(state, &k).map_or(0.0, |s| s.z);
        match input.kind {
            ViewportInputKind::PointerMove { pos, .. } => {
                if let Some(at) = on_plane(state, input.rect, pos, z, pane) {
                    edit(cx, |d| if let Some(g) = &mut d.grip { g.3 = at; });
                    preview(cx, state);
                }
                return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } => {
                // (against the shape as it was: a live preview has the plate's moved already)
                if let Some(s) = find(state, &k) {
                    let to = d.grip.as_ref().map_or(shape.center, |g| g.3);
                    let moved = gripped(&shape, grip, to);
                    if moved != shape {
                        cx.action(PartAction::SketchSet { instance: k.0.clone(), splines: vec![shaped(s, moved)] });
                    }
                }
                edit(cx, |d| d.grip = None);
                return Some(InputResponse::consumed());
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                edit(cx, |d| d.grip = None);
                cx.action(PartAction::SketchPreview(None));
                return Some(InputResponse::consumed());
            }
            _ => return None,
        }
    }
    // a shape being drawn: from where the drag began to the pointer; letting go writes it
    if let (true, Some(kind), Some(a)) = (active(state), d.shape, d.anchor) {
        match input.kind {
            ViewportInputKind::PointerMove { pos, .. } => {
                let got = on_plane(state, input.rect, pos, d.z, pane).map(|at| snap(state, input.rect, pane, d.z, at, &[]));
                session::with(|s| { s.sketch.hover = got.as_ref().map(|g| g.0); s.sketch.snapped = got.and_then(|g| g.1); });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(crosshair);
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, pos, .. } => {
                let b = on_plane(state, input.rect, pos, d.z, pane).map(|b| snap(state, input.rect, pane, d.z, b, &[]).0).or(d.hover).unwrap_or(a);
                session::with(|s| s.sketch.anchor = None);
                match drawn_shape(kind, d.sides, a, b) {
                    Some(shape) => {
                        let (points, smooth) = shape.outline();
                        let instance = target(state);
                        session::with(|s| { s.sketch.sketch = Some(instance.clone()); s.sketch.z += STEP; });
                        cx.action(PartAction::SketchAdd { instance, section: SketchSection { z: d.z, points, smooth, closed: true, shape: Some(shape) } });
                    }
                    None => cx.action(ShellAction::Notice { view: NoticeView::Plate, text: "Drag to draw the shape: a rectangle corner to corner, the others from their middle out".into() }),
                }
                crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
                return Some(crosshair);
            }
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
                session::with(|s| s.sketch.anchor = None);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse::consumed());
            }
            _ => return Some(crosshair),
        }
    }
    let drawing = active(state) && !d.points.is_empty();
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, tap_count } if !drawing || tap_count < 2 => {
            // the selected spline's extrusion height arrow: held
            // a bevel knob: held
            if !drawing {
                if let Some((_, is_top, _, v)) = bevel_knobs(state, input.rect, pane, &d).into_iter().find(|k| (k.0 - pos).length() <= REACH) {
                    let (s, Some((solid, make))) = lift_target(state, &d)? else { return None };
                    let lift = Lift { instance: s.instance.clone(), solid, height: height_of(&make)?, make, from: pos, per_up: DVec2::default(), taper: None, fresh: false, bevel: Some((is_top, v)) };
                    edit(cx, |d| d.lift = Some(lift));
                    return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
                }
            }
            // the taper knob beside it: held
            if let (false, Some((at, _, _, _, t))) = (drawing, taper_knob(state, input.rect, pane, &d)) {
                if (at - pos).length() <= REACH {
                    let (s, Some((solid, make))) = lift_target(state, &d)? else { return None };
                    let lift = Lift { instance: s.instance.clone(), solid, make: make.clone(), from: pos, per_up: DVec2::default(), height: height_of(&make)?, taper: Some(t), fresh: false, bevel: None };
                    edit(cx, |d| d.lift = Some(lift));
                    return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
                }
            }
            if let (false, Some((_, tip, _))) = (drawing, lift_arrow(state, input.rect, pane, &d)) {
                if (tip - pos).length() <= REACH {
                    let (s, made) = lift_target(state, &d)?;
                    let per_up = per_up_at(state, input.rect, pane, centre(&s.points), s.z)?;
                    // a fill with no solid yet: pushed up from nothing, an extrusion once let go
                    let fresh = made.is_none();
                    let (solid, make) = made.unwrap_or_else(|| (String::new(), SketchMake::Extrude { of: s.name.clone(), height: 0.0, top: 0.0, bottom: 0.0, chamfer: false, taper: 1.0 }));
                    let lift = Lift { instance: s.instance.clone(), solid, height: height_of(&make)?, make, from: pos, per_up, taper: None, fresh, bevel: None };
                    edit(cx, |d| d.lift = Some(lift));
                    return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
                }
            }
            // a handle of the selected shape: held
            if let (false, Some((k, grip, shape))) = (drawing, grip_at(state, input.rect, pane, pos, &d)) {
                let z = find(state, &k).map_or(0.0, |s| s.z);
                let at = on_plane(state, input.rect, pos, z, pane).unwrap_or(shape.center);
                edit(cx, |d| d.grip = Some((k, grip, shape, at)));
                return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
            }
            // a control point of a selected spline: picked (Shift adds or takes it off), dragged
            if let (false, Some((k, i))) = (drawing, point_at(state, input.rect, pane, pos, &d)) {
                let z = find(state, &k).map_or(0.0, |s| s.z);
                let plane = on_plane(state, input.rect, pos, z, pane).unwrap_or([0.0; 2]);
                let per = per_mm(state, input.rect, pane, plane, z).unwrap_or([DVec2::default(); 3]);
                let snapshot = find(state, &k).cloned().into_iter().collect::<Vec<_>>();
                edit(cx, |d| {
                    if d.picked.as_ref() != Some(&k) {
                        d.picked = Some(k);
                        d.picked_points.clear();
                    }
                    if mods.shift {
                        if let Some(at) = d.picked_points.iter().position(|&p| p == i) { d.picked_points.remove(at); } else { d.picked_points.push(i); }
                    } else if !d.picked_points.contains(&i) {
                        d.picked_points = vec![i];
                    }
                    if d.picked_points.contains(&i) {
                        d.change = Some(Change { kind: EditKind::Grab, points: true, held: true, axis: None, started: true, from: pos, to: pos, pivot: pos, from_plane: plane, to_plane: plane, per_mm: per, base: snapshot });
                    }
                });
                return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
            }
            // the widget: a drag along an axis, over the plane, about the upright, from the middle
            // (of the picked points, else of the selected splines)
            if let (false, Some(w)) = (drawing, widget(state, input.rect, pane, &d)) {
                if let Some((kind, axis)) = widget_at(&w, pos) {
                    let points = !d.picked_points.is_empty();
                    let (c, z) = middle(state, &d, points)?;
                    let plane = on_plane(state, input.rect, pos, z, pane).unwrap_or(c);
                    let per = per_mm(state, input.rect, pane, c, z).unwrap_or([DVec2::default(); 3]);
                    let base = base(state, &d);
                    edit(cx, |d| d.change = Some(Change { kind, points, held: true, axis, started: true, from: pos, to: pos, pivot: w.at, from_plane: plane, to_plane: plane, per_mm: per, base }));
                    return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
                }
            }
            // a spline's line (its outline) or, in the Select tool, a closed one's fill (the sketch
            // tool draws there): selected, Shift adds it or takes it off
            let hit = spline_at(state, input.rect, pane, pos).map(|k| (k, false))
                .or_else(|| (!active(state)).then(|| fill_at(state, input.rect, pane, pos)).flatten().map(|k| (k, true)));
            if let (false, Some((k, fill))) = (drawing, hit) {
                edit(cx, |d| {
                    let had = d.selected.contains(&k) && d.fills.contains(&k) == fill;
                    if mods.shift && had {
                        d.selected.retain(|s| *s != k);
                    } else if mods.shift {
                        if !d.selected.contains(&k) { d.selected.push(k.clone()); }
                    } else {
                        d.selected = vec![k.clone()];
                    }
                    d.fills.retain(|f| *f != k && d.selected.contains(f));
                    if fill && d.selected.contains(&k) {
                        d.fills.push(k.clone());
                    }
                    d.sketch = Some(k.0.clone());
                    d.picked = None;
                    d.picked_points.clear();
                });
                return Some(InputResponse::consumed());
            }
            if !active(state) {
                // a click on nothing in the Select tool lets the splines go (and picks as ever)
                if !d.selected.is_empty() && !mods.shift {
                    edit(cx, |d| { d.selected.clear(); d.picked = None; d.picked_points.clear(); });
                }
                return None;
            }
            if mods.shift {
                return None;
            }
            // a shape: a drag draws it
            if d.shape.is_some() {
                let Some(at) = on_plane(state, input.rect, pos, d.z, pane) else {
                    cx.action(ShellAction::Notice { view: NoticeView::Plate, text: OFF_THE_PLANE.into() });
                    return Some(crosshair);
                };
                let (at, _) = snap(state, input.rect, pane, d.z, at, &[]);
                session::with(|s| { s.sketch.anchor = Some(at); s.sketch.hover = Some(at); });
                if !d.selected.is_empty() {
                    edit(cx, |d| { d.selected.clear(); d.picked = None; d.picked_points.clear(); });
                }
                return Some(crosshair);
            }
            // drawing: on the first point (with three placed) it closes
            let first = d.points.first().and_then(|p| screen(state, input.rect, pane, *p, d.z));
            if d.points.len() >= 3 && first.is_some_and(|f| (f - pos).length() <= REACH) {
                end(cx, state, true);
                return Some(crosshair);
            }
            let Some(at) = on_plane(state, input.rect, pos, d.z, pane) else {
                cx.action(ShellAction::Notice { view: NoticeView::Plate, text: OFF_THE_PLANE.into() });
                return Some(crosshair);
            };
            let (at, _) = snap(state, input.rect, pane, d.z, at, &[]);
            let same = d.points.last().is_some_and(|l| (l[0] - at[0]).hypot(l[1] - at[1]) < SAME_POINT);
            if !same {
                if d.points.is_empty() && !d.selected.is_empty() {
                    edit(cx, |d| { d.selected.clear(); d.picked = None; d.picked_points.clear(); });
                }
                session::with(|s| s.sketch.points.push(at));
            }
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(crosshair)
        }
        // a double click ends the spline open
        ViewportInputKind::PointerDown { button: PointerButton::Primary, .. } => {
            end(cx, state, false);
            Some(crosshair)
        }
        // a middle click ends the spline being drawn open
        ViewportInputKind::PointerDown { button: PointerButton::Middle, .. } if active(state) && d.points.len() >= 2 => {
            end(cx, state, false);
            Some(crosshair)
        }
        ViewportInputKind::PointerMove { pos, buttons: 0, .. } if active(state) => {
            let got = on_plane(state, input.rect, pos, d.z, pane).map(|at| snap(state, input.rect, pane, d.z, at, &[]));
            session::with(|s| { s.sketch.hover = got.as_ref().map(|g| g.0); s.sketch.snapped = got.and_then(|g| g.1); });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(InputResponse { cursor: Some(MouseCursor::Crosshair), ..Default::default() })
        }
        ViewportInputKind::HoverOut if active(state) => {
            session::with(|s| s.sketch.hover = None);
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            None
        }
        ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, .. } if drawing => {
            end(cx, state, false);
            Some(InputResponse::consumed())
        }
        ViewportInputKind::KeyDown { key: KeyCode::Backspace, .. } if drawing => {
            session::with(|s| { s.sketch.points.pop(); });
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(InputResponse::consumed())
        }
        ViewportInputKind::KeyDown { key: KeyCode::Backspace | KeyCode::Delete, .. } if !d.selected.is_empty() => {
            delete_selected(cx, state);
            Some(InputResponse::consumed())
        }
        ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } if drawing || !d.selected.is_empty() || active(state) => {
            if drawing {
                session::with(|s| s.sketch.points.clear());
            } else if !d.selected.is_empty() {
                edit(cx, |d| { d.selected.clear(); d.picked = None; d.picked_points.clear(); });
            } else {
                cx.action(ShellAction::SetTool(Tool::Select));
            }
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(InputResponse::consumed())
        }
        _ => None,
    }
}

/// The spline being drawn ended (closed or open) and written into the plate, into [`target`]'s
/// sketch (which it is then drawn into until another is picked); too few points say so.
fn end(cx: &mut Cx, state: &AppState, closed: bool) {
    let instance = target(state);
    match session::with(|s| s.sketch.finish(closed)) {
        Some(section) => {
            session::with(|s| s.sketch.sketch = Some(instance.clone()));
            cx.action(PartAction::SketchAdd { instance, section });
        }
        None => cx.action(ShellAction::Notice { view: NoticeView::Plate, text: TOO_FEW.into() }),
    }
    // the plane rose: the tool's row shows its height (the Plate's body)
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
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
}
