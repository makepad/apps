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
    /// Selected elementary fill regions of overlapping shapes (additive toggle).
    pub selected_regions: Vec<RegionId>,
    /// Selected individual line/arc segments of overlapping shapes (additive toggle).
    pub selected_segments: Vec<SegId>,
    /// Hovered elementary fill region of overlapping shapes.
    pub hover_region: Option<RegionId>,
    /// Hovered individual line/arc segment of overlapping shapes.
    pub hover_segment: Option<SegId>,
    /// Snapping on (the sketch row's Snap), and what the pointer snapped to last: drawn.
    pub snap: bool,
    pub snapped: Option<Snapped>,
    /// The on-canvas handle under the pointer while idle (for hover highlight, cursor & tooltip).
    pub hover_widget: Option<HoverWidget>,
    /// True while hovering the start point while drawing a 3+ point polyline/spline (or dragging
    /// an open polyline/spline endpoint onto its opposite endpoint), signalling click/release to close.
    pub hover_close: bool,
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
    Taper { taper: f64, at: DVec2 },
    Twist { twist: f64, at: DVec2 },
    Height { height: f64, fresh: bool, at: DVec2 },
    ShapeGrip { grip: Grip, at: DVec2 },
    Vertex { index: usize, at: DVec2 },
    Widget { kind: EditKind, axis: Option<Axis>, at: DVec2 },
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
    pub reach: f64,
    pub top: f64,
    pub taper: f64,
    pub twist: f64,
}

/// Screen-space geometry of the top end-shape rotation (twist) ring and handle knob.
#[derive(Clone, Debug)]
pub struct TwistKnob {
    pub at: DVec2,
    pub center_screen: DVec2,
    pub ring: Vec<DVec2>,
    pub center: [f64; 2],
    pub top: f64,
    pub twist: f64,
}

/// Screen-space outline of the extruded shape at the top end (`z + height`) with live taper & twist.
#[derive(Clone, Debug)]
pub struct EndShapeOverlay {
    pub loops: Vec<Vec<DVec2>>,
    pub guides: Vec<(DVec2, DVec2)>,
    pub center: [f64; 2],
    pub top_z: f64,
    pub taper: f64,
    pub twist: f64,
}

/// Screen standoff (points) separating bevel handles from the 2D base sketch contour.
const BEVEL_STANDOFF: f64 = 15.0;
const BEVEL_REACH: f64 = REACH + 3.0;
const TAPER_REACH: f64 = REACH + 4.0;
/// Generous screen hit radius (points) around the start vertex to highlight and close a polyline or spline.
const CLOSE_REACH: f64 = REACH + 4.0;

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
    /// The top end rotation (twist) handle held: `(last_pointer_angle_rad, current_twist_deg)`.
    pub twist: Option<(f64, f64)>,
    /// A fill pushed up that has no solid yet: let go, it is extruded this high.
    pub fresh: bool,
    /// A bevel knob held: whether the top's (else the bottom's), the bevel depth (mm), and
    /// whether dragging past the rim turned it into a chamfer.
    pub bevel: Option<(bool, f64, bool)>,
    /// Extra composed regions to extrude alongside `make` in one atomic batch on release.
    pub extra_makes: Vec<SketchMake>,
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
    let v = (signed.abs().clamp(0.0, max_depth.max(0.0)) * 10.0).round() / 10.0;
    let chamfer = if v > 0.0 { signed < 0.0 } else { prev_chamfer };
    (v, chamfer)
}

/// Distance along the horizontal line `y = c[1]` from `c[0]` to the closed outline in direction
/// `dir_sign` (`-1.0` for -X bevels, `+1.0` for +X taper), so 3D handles anchor directly on the
/// model wall for circles, rectangles (straight or rotated), triangles, polygons, stars, and
/// freeform splines alike.
fn x_reach_on_outline(s: &SketchSpline, c: [f64; 2], dir_sign: f64) -> f64 {
    if let Some(shape) = s.shape {
        if shape.kind == ShapeKind::Circle {
            return shape.size[0].abs().max(1.0);
        }
    }
    let ring = curve(&s.points, s.smooth, s.closed, PER);
    let mut best = 0.0f64;
    for w in ring.windows(2) {
        let (a, b) = (w[0], w[1]);
        if (a[1] <= c[1] && b[1] >= c[1]) || (b[1] <= c[1] && a[1] >= c[1]) {
            let dy = b[1] - a[1];
            if dy.abs() < 1e-12 {
                for x in [a[0], b[0]] {
                    let dx = (x - c[0]) * dir_sign;
                    if dx > best {
                        best = dx;
                    }
                }
            } else {
                let t = (c[1] - a[1]) / dy;
                let x = a[0] + (b[0] - a[0]) * t;
                let dx = (x - c[0]) * dir_sign;
                if dx > best {
                    best = dx;
                }
            }
        }
    }
    if best > 1e-6 {
        return best.max(1.0);
    }
    s.points.iter().map(|p| (p[0] - c[0]) * dir_sign).fold(0.0, f64::max).max(1.0)
}

/// Scale `p` by `scale` and rotate `deg` degrees CCW about `about` in plate XY.
pub fn transform_2d(p: [f64; 2], about: [f64; 2], scale: f64, deg: f64) -> [f64; 2] {
    let rx = (p[0] - about[0]) * scale;
    let ry = (p[1] - about[1]) * scale;
    if deg.abs() < 1e-9 {
        return [about[0] + rx, about[1] + ry];
    }
    let (sn, cs) = deg.to_radians().sin_cos();
    [about[0] + rx * cs - ry * sn, about[1] + rx * sn + ry * cs]
}

/// Lowest and highest splines of a loft (by `z`), with any active transform pose applied.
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
    secs.sort_by(|a, b| a.z.total_cmp(&b.z));
    let lo = secs.first()?.clone();
    let hi = secs.last()?.clone();
    Some((lo, hi))
}

/// The bevel knobs of the one selected spline's extrusion or loft, across from the taper knob
/// (on its outline's -X side): fillets sit inward along the side wall, chamfers sit outward
/// past the rim, and each handle stands off outward on a short leader so it never overlaps 2D
/// sketch vertices when the bevel is 0.
pub fn bevel_knobs(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Vec<BevelKnob> {
    let Some((s, Some((_, make)))) = lift_target(state, d) else { return Vec::new() };
    let held = d.lift.as_ref();
    if let SketchMake::Loft { ref of, top, bottom, top_chamfer, bottom_chamfer } = make {
        let Some((lo, hi)) = loft_ends(state, &s.instance, of) else { return Vec::new() };
        let (tb, tch, bb, bch) = match held.and_then(|l| l.bevel) {
            Some((true, v, c_flag)) => (v, c_flag, bottom, bottom_chamfer),
            Some((false, v, c_flag)) => (top, top_chamfer, v, c_flag),
            None => (top, top_chamfer, bottom, bottom_chamfer),
        };
        let mut out = Vec::new();
        for (is_top, v, ch, sec) in [(true, tb, tch, &hi), (false, bb, bch, &lo)] {
            let c = centre(&sec.points);
            let reach = x_reach_on_outline(sec, c, -1.0);
            let sign = if ch && v > 0.0 { -1.0 } else { 1.0 };
            let z = if is_top { hi.z - sign * v } else { lo.z + sign * v };
            let xy = [c[0] - reach, c[1]];
            let Some(rim) = screen(state, rect, pane, xy, z) else { continue };
            let out_dir = screen(state, rect, pane, c, z)
                .map(|cs| rim - cs)
                .filter(|v| v.length() > 1e-4)
                .map(|v| v / v.length())
                .unwrap_or(dvec2(-1.0, 0.0));
            let up_dir = per_up_at(state, rect, pane, xy, z)
                .filter(|v| v.length() > 1e-4)
                .map(|v| v / v.length())
                .unwrap_or(dvec2(0.0, -1.0));
            let at = rim + out_dir * BEVEL_STANDOFF;
            out.push(BevelKnob { at, rim, out: out_dir, up: up_dir, is_top, xy, value: v, chamfer: ch && v > 0.0 });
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
    let reach = x_reach_on_outline(&s, c, -1.0);
    let h = held.filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height, |l| l.height).max(1e-6);
    let t = held.and_then(|l| l.taper).unwrap_or(taper);
    let tw = held.and_then(|l| l.twist).map(|(_, deg)| deg).or_else(|| twist_of(&make)).unwrap_or(0.0);
    let (tb, tch, bb, bch) = match held.and_then(|l| l.bevel) {
        Some((true, v, c_flag)) => (v, c_flag, bottom, bottom_chamfer),
        Some((false, v, c_flag)) => (top, top_chamfer, v, c_flag),
        None => (top, top_chamfer, bottom, bottom_chamfer),
    };
    // (the side leans with taper and rotates with twist: the anchor follows the wall at height z)
    let side = |z: f64| {
        let u = ((z - s.z) / h).clamp(0.0, 1.0);
        let sc = 1.0 + (t - 1.0) * u;
        transform_2d([c[0] - reach, c[1]], c, sc, tw * u)
    };
    let mut out = Vec::new();
    for (is_top, v, ch) in [(true, tb, tch), (false, bb, bch)] {
        let sign = if ch && v > 0.0 { -1.0 } else { 1.0 };
        let z = if is_top { s.z + h - sign * v } else { s.z + sign * v };
        let xy = side(z.clamp(s.z, s.z + h));
        let Some(rim) = screen(state, rect, pane, xy, z) else { continue };
        let out_dir = screen(state, rect, pane, c, z)
            .map(|cs| rim - cs)
            .filter(|v| v.length() > 1e-4)
            .map(|v| v / v.length())
            .unwrap_or(dvec2(-1.0, 0.0));
        let up_dir = per_up_at(state, rect, pane, xy, z)
            .filter(|v| v.length() > 1e-4)
            .map(|v| v / v.length())
            .unwrap_or(dvec2(0.0, -1.0));
        let at = rim + out_dir * BEVEL_STANDOFF;
        out.push(BevelKnob { at, rim, out: out_dir, up: up_dir, is_top, xy, value: v, chamfer: ch && v > 0.0 });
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
/// at that end (scaled by `taper` on the top edge so narrowed tops stay within B-rep limits).
fn bevel_most(s: &SketchSpline, height: f64, is_top: bool, taper: f64) -> f64 {
    let base_span = match s.shape {
        Some(sh) if sh.kind == ShapeKind::Circle => sh.size[0].abs() * 2.0,
        Some(sh) if sh.kind == ShapeKind::Rect => sh.size[0].abs().min(sh.size[1].abs()),
        _ => {
            let (lo, hi) = s.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
            });
            (hi[0] - lo[0]).min(hi[1] - lo[1])
        }
    };
    let span = base_span * if is_top { taper } else { 1.0 };
    (height * 0.4).min(span * 0.4).max(0.0)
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
        SketchMake::Extrude { taper, .. } | SketchMake::ExtrudeRegion { taper, .. } | SketchMake::Wall { taper, .. } => Some(*taper),
        _ => None,
    }
}

/// `m` tapered to `t`.
pub fn with_taper(m: &SketchMake, t: f64) -> SketchMake {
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

/// The spline name an extrusion, wall, or loft stands on.
pub fn spline_of(m: &SketchMake) -> Option<&str> {
    match m {
        SketchMake::Extrude { of, .. } | SketchMake::Wall { of, .. } => Some(of.as_str()),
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
        shape: None,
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
/// along with its source spline (or synthesized outer boundary for `ExtrudeRegion`). Yields to
/// pick commands, step previews, non-edit modes, and sub-feature focus.
pub fn selected_part_extrusion(state: &AppState) -> Option<(std::borrow::Cow<'_, SketchSpline>, String, SketchMake)> {
    if crate::ui::test_prints::picked(state).is_some()
        || state.steps.marker.is_some()
        || state.params.command.is_some()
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
    if let SketchMake::ExtrudeRegion { z, ref outer, .. } = make {
        return Some((std::borrow::Cow::Owned(region_spline(&instance, z, outer)), solid, make));
    }
    let of = spline_of(&make)?;
    let s = state.plate.sketches.iter().find(|s| s.instance == instance && s.name == of)?;
    Some((std::borrow::Cow::Borrowed(s), solid, make))
}

/// What the unified 3D extrusion handles (height arrow, taper double-arrow, bevel/chamfer
/// diamonds) stand on:
/// 1. The one selected spline, with its extrusion/wall when it has one (else its selected fill
///    ready to push up), OR
/// 2. An active composed selection of overlapping fill region(s) or closed line segments ready
///    to push up into a composed extrusion, OR
/// 3. The selected 3D sketch extrusion/wall itself (`active_part`), so selecting the 3D object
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
    let pose = |s: std::borrow::Cow<'a, SketchSpline>| -> std::borrow::Cow<'a, SketchSpline> {
        match crate::tools::transform::spline_shown(state, &s) {
            Some(posed) => std::borrow::Cow::Owned(posed),
            None => s,
        }
    };
    if let [k] = d.selected.as_slice() {
        let s = find(state, k)?;
        return match extrusion_of(state, s) {
            Some(e) => {
                if height_of(&e.1).is_some() || matches!(e.1, SketchMake::Loft { .. }) {
                    Some((pose(std::borrow::Cow::Borrowed(s)), Some(e)))
                } else {
                    None
                }
            }
            None => (s.closed && s.points.len() >= 3).then(|| (pose(std::borrow::Cow::Borrowed(s)), None)),
        };
    }
    if d.selected.is_empty() {
        // Fresh composed fill regions or closed line segments ready to push up.
        let composed = composed_selection(state, d);
        if let Some(first) = composed.composed_regions().first() {
            return Some((std::borrow::Cow::Owned(region_spline(&first.instance, first.z, &first.outer)), None));
        }
        if let Some((s, solid, make)) = selected_part_extrusion(state) {
            return Some((pose(s), Some((solid, make))));
        }
        if let Some(l) = d.lift.as_ref().filter(|l| !l.fresh) {
            if let SketchMake::ExtrudeRegion { z, ref outer, .. } = l.make {
                return Some((std::borrow::Cow::Owned(region_spline(&l.instance, z, outer)), Some((l.solid.clone(), l.make.clone()))));
            }
            if let Some(of) = spline_of(&l.make) {
                if let Some(s) = state.plate.sketches.iter().find(|s| s.instance == l.instance && s.name == of) {
                    return Some((pose(std::borrow::Cow::Borrowed(s)), Some((l.solid.clone(), l.make.clone()))));
                }
            }
        }
    }
    None
}

/// How far up a fill's arrow shows before it is pushed (screen points).
pub const STUB: f64 = 40.0;

/// Screen travel per mm up from `c` at height `z` (seen straight down: a screen-up stand-in).
fn per_up_at(state: &AppState, rect: Rect, pane: PaneId, c: [f64; 2], z: f64) -> Option<DVec2> {
    let (a, b) = (screen(state, rect, pane, c, z)?, screen(state, rect, pane, c, z + 1.0)?);
    Some(if (b - a).length() < 0.3 { dvec2(0.0, -2.0) } else { b - a })
}

/// The extrusion, sheet, wall, or loft standing on spline `s`, if one does: its solid's name and
/// how it is made.
pub fn extrusion_of(state: &AppState, s: &SketchSpline) -> Option<(String, SketchMake)> {
    state.plate.sketch_solids.iter()
        .find(|(i, _, m)| *i == s.instance && match m {
            SketchMake::Extrude { of, .. } | SketchMake::Wall { of, .. } => *of == s.name,
            SketchMake::Loft { of, .. } => of.iter().any(|n| n == &s.name),
            _ => false,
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

/// The height arrow of the selected spline's extrusion or composed region: its foot and its tip on
/// screen, and the height. None while something else changes.
pub fn lift_arrow(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<(DVec2, DVec2, f64)> {
    let (s, made) = lift_target(state, d)?;
    let c = match &made {
        Some((_, SketchMake::ExtrudeRegion { outer, holes, .. })) => sketch_regions::interior_anchor(outer, holes),
        None if d.selected.is_empty() => composed_selection(state, d)
            .composed_regions()
            .first()
            .map_or_else(|| centre(&s.points), |r| r.anchor),
        _ => centre(&s.points),
    };
    let foot = screen(state, rect, pane, c, s.z)?;
    let Some((_, make)) = made else {
        // a fill not yet pushed: a stub up from its middle, then as high as it is pushed
        let h = d.lift.as_ref().map_or(0.0, |l| l.height);
        let up = per_up_at(state, rect, pane, c, s.z)?;
        let stub = foot + up / up.length().max(1e-9) * STUB;
        let tip = foot + up * h;
        return Some((foot, if (tip - foot).length() > STUB { tip } else { stub }, h));
    };
    let h = d.lift.as_ref().filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height_of(&make)?, |l| l.height);
    let top = screen(state, rect, pane, c, s.z + h)?;
    // (seen straight down the tip is on the foot: it stands off up the screen)
    let tip = if (top - foot).length() < 12.0 { foot + dvec2(0.0, -STUB) } else { top };
    Some((foot, tip, h))
}

/// The taper knob of the one selected spline's extrusion: anchored right on the top end shape's
/// rim (rotated by current `twist` and scaled by `taper`), with its outward radial screen unit
/// vector for the double-arrow scale gizmo.
pub fn taper_knob(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<TaperKnob> {
    let (s, Some((_, make))) = lift_target(state, d)? else { return None };
    let c = centre(&s.points);
    let reach = x_reach_on_outline(&s, c, 1.0);
    let held = d.lift.as_ref();
    let h = held.filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height_of(&make)?, |l| l.height);
    let t = held.and_then(|l| l.taper).unwrap_or(taper_of(&make)?);
    let tw = held.and_then(|l| l.twist).map(|(_, deg)| deg).or_else(|| twist_of(&make)).unwrap_or(0.0);
    let top = s.z + h;
    let rim_pt = transform_2d([c[0] + reach, c[1]], c, t, tw);
    let raw = screen(state, rect, pane, rim_pt, top)?;
    // (seen straight down the knob sits on the height arrow's tip: it stands off to the side)
    let tip = screen(state, rect, pane, c, top)?;
    let at = if (raw - tip).length() < 16.0 { tip + dvec2(24.0, 0.0) } else { raw };
    let delta = at - tip;
    let dir = if delta.length() > 1e-4 { delta / delta.length() } else { dvec2(1.0, 0.0) };
    Some(TaperKnob { at, dir, center: c, reach, top, taper: t, twist: tw })
}

/// The top end rotation (twist) ring and draggable knob on the top plane (`z + height`) of an
/// active extrusion, orthogonal to the taper scale knob (`+90° + twist`).
pub fn twist_knob(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<TwistKnob> {
    let (s, Some((_, make))) = lift_target(state, d)? else { return None };
    let base_tw = twist_of(&make)?;
    let base_t = taper_of(&make)?;
    let c = centre(&s.points);
    let reach = x_reach_on_outline(&s, c, 1.0);
    let held = d.lift.as_ref();
    let h = held.filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height_of(&make)?, |l| l.height);
    let t = held.and_then(|l| l.taper).unwrap_or(base_t);
    let tw = held.and_then(|l| l.twist).map(|(_, deg)| deg).unwrap_or(base_tw);
    let top = s.z + h;
    let center_screen = screen(state, rect, pane, c, top)?;
    let per = per_mm(state, rect, pane, c, top)?;
    let px_per_mm = ((per[0].length() + per[1].length()) * 0.5).max(1e-4);
    let ring_r = (reach * t * 0.65).max(26.0 / px_per_mm);
    let ring: Vec<DVec2> = (0..=48)
        .filter_map(|i| {
            let a = i as f64 / 48.0 * std::f64::consts::TAU;
            screen(state, rect, pane, [c[0] + ring_r * a.cos(), c[1] + ring_r * a.sin()], top)
        })
        .collect();
    let handle_ang = (tw + 90.0).to_radians();
    let at = screen(state, rect, pane, [c[0] + ring_r * handle_ang.cos(), c[1] + ring_r * handle_ang.sin()], top)?;
    Some(TwistKnob { at, center_screen, ring, center: c, top, twist: tw })
}

/// Screen-space outline of the extruded shape at its top end (`z + height`), transformed by live
/// `taper` and `twist` so the user sees the end shape directly and watches it scale and rotate.
pub fn end_shape_overlay(state: &AppState, rect: Rect, pane: PaneId, d: &SketchDraft) -> Option<EndShapeOverlay> {
    let (s, Some((_, make))) = lift_target(state, d)? else { return None };
    let base_tw = twist_of(&make)?;
    let base_t = taper_of(&make)?;
    let held = d.lift.as_ref();
    let h = held.filter(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none()).map_or(height_of(&make)?, |l| l.height);
    let t = held.and_then(|l| l.taper).unwrap_or(base_t);
    let tw = held.and_then(|l| l.twist).map(|(_, deg)| deg).unwrap_or(base_tw);
    let c = centre(&s.points);
    let top_z = s.z + h;

    let mut loops = Vec::new();
    let mut guides = Vec::new();
    let mut push_ring = |ring: &[[f64; 2]], want_guides: bool| {
        let top_pts: Vec<DVec2> = ring
            .iter()
            .filter_map(|p| screen(state, rect, pane, transform_2d(*p, c, t, tw), top_z))
            .collect();
        if top_pts.len() >= 2 {
            loops.push(top_pts);
        }
        if want_guides {
            let step = (ring.len() / 8).max(1);
            for p in ring.iter().step_by(step) {
                if let (Some(a), Some(b)) = (
                    screen(state, rect, pane, *p, s.z),
                    screen(state, rect, pane, transform_2d(*p, c, t, tw), top_z),
                ) {
                    guides.push((a, b));
                }
            }
        }
    };
    let want_guides = held.is_some_and(|l| l.taper.is_some() || l.twist.is_some());
    match &make {
        SketchMake::Extrude { .. } => {
            let ring = curve(&s.points, s.smooth, true, PER);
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
    Some(EndShapeOverlay { loops, guides, center: c, top_z, taper: t, twist: tw })
}

impl Default for SketchDraft {
    fn default() -> Self {
        Self {
            points: Vec::new(), z: 0.0, hover: None, smooth: true, shape: None, sides: 6, anchor: None, sketch: None,
            selected: Vec::new(), picked: None, picked_points: Vec::new(), change: None, grip: None, lift: None,
            fills: Vec::new(), selected_regions: Vec::new(), selected_segments: Vec::new(),
            hover_region: None, hover_segment: None, snap: true, snapped: None, hover_widget: None,
            hover_close: false,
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

/// Clear all 2D sketch selections (whole splines, overlapping fill regions, and line segments).
pub fn clear_selection(cx: &mut Cx) {
    let had = session::with(|s| {
        let d = &mut s.sketch;
        let had = !d.selected.is_empty()
            || !d.fills.is_empty()
            || !d.selected_regions.is_empty()
            || !d.selected_segments.is_empty()
            || d.picked.is_some()
            || !d.picked_points.is_empty();
        if had {
            d.selected.clear();
            d.fills.clear();
            d.selected_regions.clear();
            d.selected_segments.clear();
            d.picked = None;
            d.picked_points.clear();
        }
        had
    });
    if had {
        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    }
}

/// The 2D sketch splines/shapes/polylines enclosed by (or, dragging right-to-left, touched by) a
/// screen-space marquee from `from` to `to`, omitting base splines whose extruded 3D solids are
/// already selected in `picked_parts`.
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
    let crossing = to.x < from.x;

    // Collect base splines whose 3D solid is already in `picked_parts` so marquee-selecting a 3D
    // extrusion doesn't redundantly dual-select its underlying 2D sketch spline.
    let mut covered: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    for &el in picked_parts {
        if let Some(i) = state.plate.part_of(el) {
            let p = &state.plate.parts[i];
            if let Some((inst, _, make)) = state.plate.sketch_solids.iter().find(|(inst, name, _)| *inst == p.script && *name == p.name) {
                match make {
                    SketchMake::Extrude { of, .. } | SketchMake::Lathe(of) => {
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

    let mut out = Vec::new();
    for s in &state.plate.sketches {
        let k = key(s);
        if covered.contains(&k) {
            continue;
        }
        let ring = curve(&s.points, s.smooth, s.closed, PER);
        if ring.is_empty() {
            continue;
        }
        let mut sl = dvec2(f64::MAX, f64::MAX);
        let mut sh = dvec2(f64::MIN, f64::MIN);
        let mut seen = true;
        let mut any_pt_in = false;
        for p in &ring {
            match screen(state, rect, pane, *p, s.z) {
                Some(pt) => {
                    sl = dvec2(sl.x.min(pt.x), sl.y.min(pt.y));
                    sh = dvec2(sh.x.max(pt.x), sh.y.max(pt.y));
                    if pt.x >= lo.x && pt.x <= hi.x && pt.y >= lo.y && pt.y <= hi.y {
                        any_pt_in = true;
                    }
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
        let touching = any_pt_in || (sl.x <= hi.x && sh.x >= lo.x && sl.y <= hi.y && sh.y >= lo.y);
        if inside || (crossing && touching) {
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

/// Whether any 2D spline, overlapping fill region, or overlapping line segment is selected.
pub fn has_any_selection(state: &AppState) -> bool {
    let d = draft();
    !selected(state).is_empty() || !composed_selection(state, &d).is_none()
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
        ShapeKind::Circle => vec![(Grip::Radius, place([0.0, shape.size[0]]))],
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

/// Whether splines and sketch extrusion handles are picked and changed here (the Select tool
/// outside Paint/Sculpt/Force, or the sketch tool, in Design).
pub fn editing(state: &AppState) -> bool {
    matches!(state.tool, Tool::Select | Tool::Sketch)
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
        if d.hover_close && !s.closed && s.shape.is_none() && s.points.len() >= 4 && d.picked_points.len() == 1 {
            let idx = d.picked_points[0];
            if idx == 0 || idx + 1 == s.points.len() {
                let mut points = s.points.clone();
                points.remove(idx);
                return vec![SketchSpline { points, closed: true, ..s.clone() }];
            }
        }
        let points = s.points.iter().enumerate().map(|(i, p)| if d.picked_points.contains(&i) { map(*p) } else { *p }).collect();
        return vec![SketchSpline { points, ..s.clone() }];
    }
    d.selected.iter().filter_map(|k| look(state, d, k)).map(|s| {
        // Design models free of the plate: only Print clamps sketch elevation to Z >= 0.
        let z = if e.kind == EditKind::Grab {
            let next = s.z + by[2];
            if state.modeling() { next } else { next.max(0.0) }
        } else {
            s.z
        };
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
        || state.params.command.is_some()
        || state.steps.marker.is_some()
        || crate::ui::test_prints::picked(state).is_some()
    {
        return None;
    }
    let s = if let [k] = d.selected.as_slice() {
        find(state, k)?
    } else if d.selected.is_empty() {
        match selected_part_extrusion(state)?.0 {
            std::borrow::Cow::Borrowed(s) => s,
            std::borrow::Cow::Owned(_) => return None,
        }
    } else {
        return None;
    };
    let posed = crate::tools::transform::spline_shown(state, s);
    let cow = match posed {
        Some(p) => std::borrow::Cow::Owned(p),
        None => std::borrow::Cow::Borrowed(s),
    };
    let shape = cow.shape?;
    Some((key(s), cow, shape))
}

/// The handle under `pos` of the selected shape (or selected 3D extrusion of a basic shape).
fn grip_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, d: &SketchDraft) -> Option<(Key, Grip, SketchShape)> {
    let (k, s, shape) = active_shape_grip_spline(state, d)?;
    grips(&shape)
        .into_iter()
        .find(|(_, p)| screen(state, rect, pane, *p, s.z).is_some_and(|at| (at - pos).length() <= REACH))
        .map(|(g, _)| (k, g, shape))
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
            d.selected_regions.clear();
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
                d.selected_segments.clear();
                d.sketch = Some(inst);
                d.picked = None;
                d.picked_points.clear();
            });
            cx.action(ShellAction::SelectSet(Vec::new()));
            return true;
        }
    }

    // 3. Isolated (non-overlapping) spline or shape hit: classic whole-shape selection.
    let hit = spline_at(state, rect, pane, pos)
        .filter(|k| !arr.overlapping_splines.contains(k))
        .or_else(|| allow_fills.then(|| fill_at(state, rect, pane, pos)).flatten().filter(|k| !arr.overlapping_splines.contains(k)));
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
            d.selected_regions.clear();
            d.selected_segments.clear();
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
    let first = screen(state, rect, pane, d.points[0], d.z)?;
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
    let at = screen(state, rect, pane, s.points[target_i], s.z)?;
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

/// Which on-canvas handle is under `pos` (in hit-test priority order), for hover highlight,
/// cursor feedback, and tooltips.
pub fn hover_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2, d: &SketchDraft) -> Option<HoverWidget> {
    if d.change.is_some() || d.grip.is_some() || d.lift.is_some() {
        return None;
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
    if let Some((_, tip, h)) = lift_arrow(state, rect, pane, d) {
        if (tip - pos).length() <= BEVEL_REACH {
            let fresh = lift_target(state, d).is_some_and(|(_, made)| made.is_none());
            return Some(HoverWidget::Height { height: h, fresh, at: tip });
        }
    }
    if let Some((k, grip, shape)) = grip_at(state, rect, pane, pos, d) {
        let z = find(state, &k).map_or(0.0, |s| s.z);
        let at = grips(&shape).into_iter().find(|(g, _)| *g == grip)
            .and_then(|(_, p)| screen(state, rect, pane, p, z))
            .unwrap_or(pos);
        return Some(HoverWidget::ShapeGrip { grip, at });
    }
    if d.selected.is_empty() {
        return None;
    }
    if let Some((k, i)) = point_at(state, rect, pane, pos, d) {
        let at = find(state, &k)
            .and_then(|s| s.points.get(i).and_then(|p| screen(state, rect, pane, *p, s.z)))
            .unwrap_or(pos);
        return Some(HoverWidget::Vertex { index: i, at });
    }
    if let Some(w) = widget(state, rect, pane, d) {
        if let Some((kind, axis)) = widget_at(&w, pos) {
            return Some(HoverWidget::Widget { kind, axis, at: pos });
        }
    }
    None
}

/// Whether `pos` hits one of the unified 3D extrusion/wall handles (bevel, taper, or height) or
/// an active 2D basic-shape grip, or one of them is currently being dragged. Lets `FabPartGizmo`
/// and `FabShapeHandles` yield cleanly to these handles without stealing clicks, cursors, or
/// triggering picks.
pub fn extrude_handle_at(state: &AppState, rect: Rect, pane: PaneId, pos: DVec2) -> bool {
    if !editing(state) {
        return false;
    }
    let d = draft();
    if d.lift.is_some() || d.grip.is_some() {
        return true;
    }
    if d.change.is_some() || (active(state) && (!d.points.is_empty() || d.anchor.is_some())) {
        return false;
    }
    bevel_knobs(state, rect, pane, &d).iter().any(|k| (k.at - pos).length() <= BEVEL_REACH)
        || taper_knob(state, rect, pane, &d).is_some_and(|t| (t.at - pos).length() <= TAPER_REACH)
        || twist_knob(state, rect, pane, &d).is_some_and(|tw| (tw.at - pos).length() <= TAPER_REACH || to_polyline(pos, &tw.ring) <= REACH * 0.75)
        || lift_arrow(state, rect, pane, &d).is_some_and(|(_, tip, _)| (tip - pos).length() <= BEVEL_REACH)
        || grip_at(state, rect, pane, pos, &d).is_some()
}

/// True while the pointer is hovering or actively dragging any on-canvas sketch or extrusion handle.
pub fn handle_busy() -> bool {
    session::with(|s| {
        s.sketch.hover_widget.is_some()
            || s.sketch.lift.is_some()
            || s.sketch.grip.is_some()
            || s.sketch.change.is_some()
    })
}

fn hover_cursor(w: HoverWidget) -> MouseCursor {
    match w {
        HoverWidget::Bevel { .. } | HoverWidget::Height { .. } => MouseCursor::NsResize,
        HoverWidget::Taper { .. } => MouseCursor::EwResize,
        HoverWidget::Twist { .. } => MouseCursor::Hand,
        HoverWidget::ShapeGrip { .. } | HoverWidget::Vertex { .. } | HoverWidget::Widget { .. } => MouseCursor::Move,
    }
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
            let arr = arrangement(state);
            d.change.is_some()
                || lift_arrow(state, input.rect, pane, &d).is_some_and(|(_, tip, _)| (tip - pos).length() <= BEVEL_REACH)
                || taper_knob(state, input.rect, pane, &d).is_some_and(|t| (t.at - pos).length() <= TAPER_REACH)
                || twist_knob(state, input.rect, pane, &d).is_some_and(|tw| (tw.at - pos).length() <= TAPER_REACH || to_polyline(pos, &tw.ring) <= REACH * 0.75)
                || bevel_knobs(state, input.rect, pane, &d).iter().any(|k| (k.at - pos).length() <= BEVEL_REACH)
                || (active(state) && d.shape.is_some())
                || grip_at(state, input.rect, pane, pos, &d).is_some()
                || point_at(state, input.rect, pane, pos, &d).is_some()
                || widget(state, input.rect, pane, &d).is_some_and(|w| widget_at(&w, pos).is_some())
                || segment_at(state, input.rect, pane, pos, input.hit, &arr).is_some()
                || (!active(state) && region_at(state, input.rect, pane, pos, input.hit, &arr).is_some())
                || spline_at(state, input.rect, pane, pos).is_some_and(|k| !arr.overlapping_splines.contains(&k))
                || (!active(state) && fill_at(state, input.rect, pane, pos).is_some_and(|k| !arr.overlapping_splines.contains(&k)))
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
        for (instance, splines) in by_sketch {
            cx.action(PartAction::SketchSet { instance, splines });
        }
    } else {
        cx.action(PartAction::SketchPreview(None));
    }
    edit(cx, |d| {
        d.change = None;
        d.snapped = None;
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
    edit(cx, |d| { d.selected.clear(); d.fills.clear(); d.picked = None; d.picked_points.clear(); });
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
                let mut hover_close = false;
                if e.started && e.kind == EditKind::Grab && e.axis.is_none() {
                    // Dragging an endpoint of an open 4+ point polyline/spline onto its opposite
                    // endpoint lights up the target start/end point and closes the loop on release.
                    if e.points && d.picked_points.len() == 1 {
                        if let Some(s) = d.picked.as_ref().and_then(|k| look(state, &d, k)) {
                            let drag_i = d.picked_points[0];
                            if !s.closed && s.shape.is_none() && s.points.len() >= 4 && (drag_i == 0 || drag_i + 1 == s.points.len()) {
                                let target_i = if drag_i == 0 { s.points.len() - 1 } else { 0 };
                                let target_pt = s.points[target_i];
                                if screen(state, input.rect, pane, target_pt, s.z).is_some_and(|at| (at - pos).length() <= CLOSE_REACH) {
                                    let drag_pt = s.points[drag_i];
                                    plane = [e.from_plane[0] + target_pt[0] - drag_pt[0], e.from_plane[1] + target_pt[1] - drag_pt[1]];
                                    hover_close = true;
                                }
                            }
                        }
                    }
                    if !hover_close {
                        if let Some((mid, _)) = middle(state, &d, e.points) {
                            let want = [mid[0] + plane[0] - e.from_plane[0], mid[1] + plane[1] - e.from_plane[1]];
                            let skip: Vec<Key> = if e.points { Vec::new() } else { d.selected.clone() };
                            let (got, what) = snap(state, input.rect, pane, z, want, &skip);
                            plane = [e.from_plane[0] + got[0] - mid[0], e.from_plane[1] + got[1] - mid[1]];
                            snapped = what;
                        }
                    }
                }
                session::with(|s| { s.sketch.snapped = snapped; s.sketch.hover_close = hover_close; });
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
            // a bevel knob: dragging inward along the side creates a fillet; dragging in the
            // opposite direction past the top/bottom rim creates a chamfer
            ViewportInputKind::PointerMove { pos, .. } if lift.bevel.is_some() => {
                let (is_top, prev_v, prev_ch) = lift.bevel?;
                let (s, _) = lift_target(state, &d)?;
                let knob = bevel_knobs(state, input.rect, pane, &d).into_iter().find(|k| k.is_top == is_top)?;
                let z = height_on(state, input.rect, pane, pos, knob.xy)?;
                let (signed, max_depth) = if let SketchMake::Loft { ref of, .. } = lift.make {
                    let (lo, hi) = loft_ends(state, &lift.instance, of)?;
                    let h = (hi.z - lo.z).abs().max(0.2);
                    let signed = if is_top { hi.z - z } else { z - lo.z };
                    let max_d = bevel_most(if is_top { &hi } else { &lo }, h, is_top, 1.0);
                    (signed, max_d)
                } else {
                    let signed = if is_top { s.z + lift.height - z } else { z - s.z };
                    let taper = taper_of(&lift.make).unwrap_or(1.0);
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
            // the taper knob: the top's reach along its rotated axis, over the top's plane
            ViewportInputKind::PointerMove { pos, .. } if lift.taper.is_some() => {
                let prev = lift.taper?;
                let knob = taper_knob(state, input.rect, pane, &d)?;
                let p = on_plane(state, input.rect, pos, knob.top, pane)?;
                let (sn, cs) = knob.twist.to_radians().sin_cos();
                let proj = (p[0] - knob.center[0]) * cs + (p[1] - knob.center[1]) * sn;
                let t = ((proj / knob.reach).clamp(0.05, 8.0) * 100.0).round() / 100.0;
                // (the app bends the part's mesh to it at once, no build: a taper is a loft, too
                // slow to rebuild at every move; letting go builds it once)
                if (t - prev).abs() > 1e-6 {
                    edit(cx, |d| if let Some(l) = &mut d.lift { l.taper = Some(t); });
                    let remake = Some((lift.solid.clone(), with_taper(&lift.make, t)));
                    cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                }
                return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
            }
            // the top rotation ring/knob: rotates the extruded end shape about its center
            ViewportInputKind::PointerMove { pos, mods, .. } if lift.twist.is_some() => {
                let (last_ang, prev_raw) = lift.twist?;
                let knob = twist_knob(state, input.rect, pane, &d)?;
                let p = on_plane(state, input.rect, pos, knob.top, pane)?;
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
                let h = ((height + by).max(if lift.fresh { 0.0 } else { 0.2 }) * 10.0).round() / 10.0;
                if (h - lift.height).abs() > 1e-6 {
                    edit(cx, |d| if let Some(l) = &mut d.lift { l.height = h; });
                    // (a fill not yet extruded shows its solid's outline over the view: see the overlay)
                    if !lift.fresh {
                        let remake = Some((lift.solid.clone(), with_height(&lift.make, h.max(0.2))));
                        cx.action(PartAction::SketchPreview(Some(SketchLive { instance: lift.instance.clone(), splines: Vec::new(), remake })));
                    }
                }
                return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
            }
            ViewportInputKind::PointerUp { button: PointerButton::Primary, mods, .. } => {
                if let Some((is_top, v, chamfer)) = lift.bevel {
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
                } else if let Some(t) = lift.taper {
                    if taper_of(&lift.make).is_some_and(|was| (t - was).abs() > 1e-6) {
                        cx.action(PartAction::SketchRemake { instance: lift.instance.clone(), name: lift.solid.clone(), make: with_taper(&lift.make, t) });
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
                    if lift.height >= 0.2 {
                        if lift.extra_makes.is_empty() {
                            cx.action(PartAction::SketchMake { instance: lift.instance.clone(), make: with_height(&lift.make, lift.height) });
                        } else {
                            let mut makes = Vec::with_capacity(1 + lift.extra_makes.len());
                            makes.push(with_height(&lift.make, lift.height));
                            makes.extend(lift.extra_makes.iter().map(|m| with_height(m, lift.height)));
                            cx.action(PartAction::SketchMakeMany { instance: lift.instance.clone(), makes });
                        }
                        if matches!(lift.make, SketchMake::ExtrudeRegion { .. }) {
                            clear_selection(cx);
                        }
                    }
                } else if height_of(&lift.make).is_some_and(|h| (lift.height - h).abs() > 1e-6) {
                    cx.action(PartAction::SketchRemake { instance: lift.instance.clone(), name: lift.solid.clone(), make: with_height(&lift.make, lift.height.max(0.2)) });
                } else {
                    cx.action(PartAction::SketchPreview(None));
                }
                edit(cx, |d| d.lift = None);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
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
                    } else {
                        cx.action(PartAction::SketchPreview(None));
                    }
                } else {
                    cx.action(PartAction::SketchPreview(None));
                }
                edit(cx, |d| d.grip = None);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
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
                        let name = next_spline_name(state, &instance);
                        let k = (instance.clone(), name);
                        session::with(|s| {
                            s.sketch.sketch = Some(instance.clone());
                            s.sketch.selected = vec![k.clone()];
                            s.sketch.fills = vec![k];
                            s.sketch.selected_regions.clear();
                            s.sketch.selected_segments.clear();
                            s.sketch.picked = None;
                            s.sketch.picked_points.clear();
                            s.sketch.hover = None;
                            s.sketch.snapped = None;
                        });
                        cx.action(PartAction::SketchAdd { instance, section: SketchSection { z: d.z, points, smooth, closed: true, shape: Some(shape) } });
                        cx.action(ShellAction::SetTool(Tool::Select));
                        cx.set_cursor(MouseCursor::Default);
                        crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
                        return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
                    }
                    None => {
                        // A click without dragging selects an overlapping line segment, overlapping
                        // fill region, or isolated closed shape; clicking outside deselects.
                        if !pick_sketch_at(cx, state, input.rect, pane, pos, input.hit, KeyModifiers::default(), 1, true) {
                            clear_selection(cx);
                            cx.action(ShellAction::Notice { view: NoticeView::Plate, text: "Drag to draw the shape: a rectangle corner to corner, the others from their middle out".into() });
                        }
                    }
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
    // Clicking the start point of a 3+ point polyline or spline being drawn ALWAYS closes it
    // (even on a fast click whose tap_count >= 2 would otherwise fall through to double-click open).
    if drawing && d.shape.is_none() && d.points.len() >= 3 {
        if let ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, .. } = input.kind {
            if !mods.shift && close_hover_at(state, input.rect, pane, pos, &d).is_some() {
                let done = end(cx, state, true);
                return Some(if done { InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() } } else { crosshair });
            }
        }
    }
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, tap_count } if !drawing || tap_count < 2 => {
            // the selected spline's extrusion height arrow: held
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
                    let lift = Lift { instance: s.instance.clone(), solid, height, make, from: pos, per_up: DVec2::default(), taper: None, twist: None, fresh: false, bevel: Some((knob.is_top, knob.value, ch)), extra_makes: Vec::new() };
                    edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                    return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
                }
            }
            // the taper knob beside it: held
            if let (false, Some(knob)) = (drawing, taper_knob(state, input.rect, pane, &d)) {
                if (knob.at - pos).length() <= TAPER_REACH {
                    let (s, Some((solid, make))) = lift_target(state, &d)? else { return None };
                    let lift = Lift { instance: s.instance.clone(), solid, make: make.clone(), from: pos, per_up: DVec2::default(), height: height_of(&make)?, taper: Some(knob.taper), twist: None, fresh: false, bevel: None, extra_makes: Vec::new() };
                    edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                    return Some(InputResponse { cursor: Some(MouseCursor::EwResize), ..InputResponse::consumed() });
                }
            }
            // the top rotation ring/knob on the extruded end shape: held
            if let (false, Some(knob)) = (drawing, twist_knob(state, input.rect, pane, &d)) {
                if (knob.at - pos).length() <= TAPER_REACH || to_polyline(pos, &knob.ring) <= REACH * 0.75 {
                    let (s, Some((solid, make))) = lift_target(state, &d)? else { return None };
                    let start_ang = on_plane(state, input.rect, pos, knob.top, pane)
                        .map(|p| (p[1] - knob.center[1]).atan2(p[0] - knob.center[0]))
                        .unwrap_or((knob.twist + 90.0).to_radians());
                    let lift = Lift { instance: s.instance.clone(), solid, make: make.clone(), from: pos, per_up: DVec2::default(), height: height_of(&make)?, taper: None, twist: Some((start_ang, knob.twist)), fresh: false, bevel: None, extra_makes: Vec::new() };
                    edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                    return Some(InputResponse { cursor: Some(MouseCursor::Grabbing), ..InputResponse::consumed() });
                }
            }
            if let (false, Some((_, tip, _))) = (drawing, lift_arrow(state, input.rect, pane, &d)) {
                if (tip - pos).length() <= BEVEL_REACH {
                    let (s, made) = lift_target(state, &d)?;
                    // a fill or composed region with no solid yet: pushed up from nothing, extruded on release
                    let fresh = made.is_none();
                    let (anchor, solid, make, extra_makes) = match made {
                        Some((solid, make)) => {
                            let c = match &make {
                                SketchMake::ExtrudeRegion { outer, holes, .. } => sketch_regions::interior_anchor(outer, holes),
                                _ => centre(&s.points),
                            };
                            (c, solid, make, Vec::new())
                        }
                        None if d.selected.is_empty() => {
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
                                taper: 1.0,
                                twist: 0.0,
                            };
                            let extra = regs[1..].iter().map(to_make).collect();
                            (first.anchor, String::new(), to_make(first), extra)
                        }
                        None => (
                            centre(&s.points),
                            String::new(),
                            SketchMake::Extrude { of: s.name.clone(), height: 0.0, top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false, taper: 1.0, twist: 0.0 },
                            Vec::new(),
                        ),
                    };
                    let per_up = per_up_at(state, input.rect, pane, anchor, s.z)?;
                    let lift = Lift { instance: s.instance.clone(), solid, height: height_of(&make)?, make, from: pos, per_up, taper: None, twist: None, fresh, bevel: None, extra_makes };
                    edit(cx, |d| { d.lift = Some(lift); d.hover_widget = None; });
                    return Some(InputResponse { cursor: Some(MouseCursor::NsResize), ..InputResponse::consumed() });
                }
            }
            // a handle of the selected shape: held
            if let (false, Some((k, grip, shape))) = (drawing, grip_at(state, input.rect, pane, pos, &d)) {
                let z = find(state, &k).map_or(0.0, |s| s.z);
                let at = on_plane(state, input.rect, pos, z, pane).unwrap_or(shape.center);
                edit(cx, |d| { d.grip = Some((k, grip, shape, at)); d.hover_widget = None; });
                return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
            }
            // a control point of a selected spline: picked (Shift adds or takes it off), dragged
            if let (false, Some((k, i))) = (drawing, point_at(state, input.rect, pane, pos, &d)) {
                let z = find(state, &k).map_or(0.0, |s| s.z);
                let plane = on_plane(state, input.rect, pos, z, pane).unwrap_or([0.0; 2]);
                let per = per_mm(state, input.rect, pane, plane, z).unwrap_or([DVec2::default(); 3]);
                let snapshot = find(state, &k).cloned().into_iter().collect::<Vec<_>>();
                edit(cx, |d| {
                    d.hover_widget = None;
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
                    edit(cx, |d| { d.hover_widget = None; d.change = Some(Change { kind, points, held: true, axis, started: true, from: pos, to: pos, pivot: w.at, from_plane: plane, to_plane: plane, per_mm: per, base }); });
                    return Some(InputResponse { cursor: Some(MouseCursor::Move), ..InputResponse::consumed() });
                }
            }
            // Overlapping line segment, overlapping fill region (both additive toggle), or
            // isolated spline/shape. When a basic-shape drawing tool is active, defer picking to
            // a zero-drag click on PointerUp so drags can start snapped right onto existing edges.
            // Clicking outside lets `ToolSet::PointerUp` deselect cleanly without breaking LMB
            // camera orbit drags!
            let drawing_shape = active(state) && d.shape.is_some();
            if !drawing && !drawing_shape && pick_sketch_at(cx, state, input.rect, pane, pos, input.hit, mods, tap_count, !active(state)) {
                return Some(InputResponse::consumed());
            }
            if !active(state) {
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
                return Some(crosshair);
            }
            // drawing: on the first point (with three placed) it closes
            if close_hover_at(state, input.rect, pane, pos, &d).is_some() {
                let done = end(cx, state, true);
                return Some(if done { InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() } } else { crosshair });
            }
            let Some(at) = on_plane(state, input.rect, pos, d.z, pane) else {
                cx.action(ShellAction::Notice { view: NoticeView::Plate, text: OFF_THE_PLANE.into() });
                return Some(crosshair);
            };
            let (at, _) = snap(state, input.rect, pane, d.z, at, &[]);
            let same = d.points.last().is_some_and(|l| (l[0] - at[0]).hypot(l[1] - at[1]) < SAME_POINT);
            if !same {
                if d.points.is_empty() && !d.selected.is_empty() {
                    edit(cx, |d| { d.selected.clear(); d.fills.clear(); d.picked = None; d.picked_points.clear(); });
                }
                session::with(|s| s.sketch.points.push(at));
            }
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(crosshair)
        }
        // a double click ends the spline open
        ViewportInputKind::PointerDown { button: PointerButton::Primary, .. } => {
            let done = end(cx, state, false);
            Some(if done { InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() } } else { crosshair })
        }
        // a middle click ends the spline being drawn open
        ViewportInputKind::PointerDown { button: PointerButton::Middle, .. } if active(state) && d.points.len() >= 2 => {
            let done = end(cx, state, false);
            Some(if done { InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() } } else { crosshair })
        }
        ViewportInputKind::PointerMove { pos, buttons: 0, .. } => {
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
            let changed = hw != d.hover_widget || h_seg != d.hover_segment || h_reg != d.hover_region;
            if active(state) {
                let close_hov = close_hover_at(state, input.rect, pane, pos, &d).is_some();
                let got = if close_hov {
                    Some((d.points[0], None))
                } else {
                    on_plane(state, input.rect, pos, d.z, pane).map(|at| snap(state, input.rect, pane, d.z, at, &[]))
                };
                session::with(|s| {
                    s.sketch.hover = got.as_ref().map(|g| g.0);
                    s.sketch.snapped = got.and_then(|g| g.1);
                    s.sketch.hover_close = close_hov;
                    s.sketch.hover_widget = hw;
                    s.sketch.hover_segment = h_seg;
                    s.sketch.hover_region = h_reg;
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                let cursor = if close_hov {
                    MouseCursor::Hand
                } else {
                    hw.map_or(MouseCursor::Crosshair, hover_cursor)
                };
                return Some(InputResponse { cursor: Some(cursor), ..Default::default() });
            }
            if changed {
                session::with(|s| {
                    s.sketch.hover_widget = hw;
                    s.sketch.hover_segment = h_seg;
                    s.sketch.hover_region = h_reg;
                });
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            if let Some(w) = hw {
                return Some(InputResponse { cursor: Some(hover_cursor(w)), ..Default::default() });
            }
            if h_seg.is_some() || h_reg.is_some() {
                return Some(InputResponse { cursor: Some(MouseCursor::Hand), ..Default::default() });
            }
            None
        }
        ViewportInputKind::HoverOut => {
            let changed = session::with(|s| {
                let had_close = std::mem::take(&mut s.sketch.hover_close);
                s.sketch.hover_widget.take().is_some()
                    | s.sketch.hover_segment.take().is_some()
                    | s.sketch.hover_region.take().is_some()
                    | had_close
                    | (active(state) && s.sketch.hover.take().is_some())
            });
            if changed {
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            None
        }
        ViewportInputKind::KeyDown { key: KeyCode::ReturnKey, .. } if drawing => {
            let done = end(cx, state, false);
            Some(if done { InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() } } else { InputResponse::consumed() })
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
        ViewportInputKind::KeyDown { key: KeyCode::Escape, .. }
            if drawing || !d.selected.is_empty() || !d.selected_regions.is_empty() || !d.selected_segments.is_empty() || active(state) =>
        {
            if drawing {
                session::with(|s| { s.sketch.points.clear(); s.sketch.hover_close = false; });
            } else if !d.selected.is_empty() || !d.selected_regions.is_empty() || !d.selected_segments.is_empty() {
                clear_selection(cx);
            } else {
                cx.action(ShellAction::SetTool(Tool::Select));
                cx.set_cursor(MouseCursor::Default);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return Some(InputResponse { cursor: Some(MouseCursor::Default), ..InputResponse::consumed() });
            }
            crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            Some(InputResponse::consumed())
        }
        _ => None,
    }
}

/// The spline being drawn ended (closed or open) and written into the plate, into [`target`]'s
/// sketch (which it is then drawn into until another is picked), switching back to Select mode
/// with the arrow cursor; too few points say so.
fn end(cx: &mut Cx, state: &AppState, closed: bool) -> bool {
    let instance = target(state);
    let created = match session::with(|s| s.sketch.finish(closed)) {
        Some(section) => {
            let name = next_spline_name(state, &instance);
            let k = (instance.clone(), name);
            session::with(|s| {
                s.sketch.sketch = Some(instance.clone());
                s.sketch.selected = vec![k.clone()];
                s.sketch.fills = if closed { vec![k] } else { Vec::new() };
                s.sketch.picked = None;
                s.sketch.picked_points.clear();
                s.sketch.hover = None;
                s.sketch.snapped = None;
                s.sketch.hover_close = false;
            });
            cx.action(PartAction::SketchAdd { instance, section });
            cx.action(ShellAction::SetTool(Tool::Select));
            cx.set_cursor(MouseCursor::Default);
            true
        }
        None => {
            cx.action(ShellAction::Notice { view: NoticeView::Plate, text: TOO_FEW.into() });
            false
        }
    };
    // the plane rose: the tool's row shows its height (the Plate's body)
    crate::ui::redraw(cx, &[ids!(tool_overlay), ids!(tab_viewport)]);
    created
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
        let base = SketchMake::Extrude { of: "spline1".into(), height: 20.0, top: 0.0, bottom: 0.0, top_chamfer: false, bottom_chamfer: false, taper: 1.0, twist: 0.0 };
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
            shape: None,
        };
        let make = SketchMake::Extrude { of: "spline1".into(), height: 40.0, top: 6.0, bottom: 4.0, top_chamfer: false, bottom_chamfer: true, taper: 0.85, twist: 0.0 };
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
            ("circle", SketchShape { kind: ShapeKind::Circle, center: [100.0, 100.0], size: [20.0, 0.0], corner: 0.0, sides: 0, turn: 15.0 }),
            ("rect_sharp", SketchShape { kind: ShapeKind::Rect, center: [100.0, 100.0], size: [40.0, 26.0], corner: 0.0, sides: 4, turn: 0.0 }),
            ("rect_round", SketchShape { kind: ShapeKind::Rect, center: [100.0, 100.0], size: [40.0, 26.0], corner: 5.0, sides: 4, turn: 30.0 }),
            ("triangle", SketchShape { kind: ShapeKind::Polygon, center: [100.0, 100.0], size: [22.0, 0.0], corner: 0.0, sides: 3, turn: 0.0 }),
            ("hexagon", SketchShape { kind: ShapeKind::Polygon, center: [100.0, 100.0], size: [22.0, 0.0], corner: 0.0, sides: 6, turn: 0.0 }),
            ("star", SketchShape { kind: ShapeKind::Star, center: [100.0, 100.0], size: [24.0, 11.0], corner: 0.0, sides: 5, turn: 0.0 }),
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
                shape: Some(sh),
            };
            state.plate.sketches.push(spline.clone());

            // 1. Unextruded basic shape selected (even with empty `fills` and active shape tool):
            // push-up extrude arrow and 2D grips are both live and hoverable.
            let mut draft = SketchDraft { shape: Some(sh.kind), ..Default::default() };
            draft.selected.push(("sketch1".into(), "spline1".into()));
            let fresh = lift_arrow(&state, rect, pane, &draft)
                .unwrap_or_else(|| panic!("{label}: fresh extrude arrow must appear"));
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
            let make = SketchMake::Extrude { of: "spline1".into(), height: 30.0, top: 3.0, bottom: 2.0, top_chamfer: false, bottom_chamfer: true, taper: 0.8, twist: 0.0 };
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
        let circle_sh = SketchShape { kind: ShapeKind::Circle, center: [100.0, 80.0], size: [20.0, 0.0], corner: 0.0, sides: 0, turn: 0.0 };
        let circle_grips = grips(&circle_sh);
        assert_eq!(circle_grips.len(), 1);
        assert!((circle_grips[0].1[0] - 100.0).abs() < 1e-9 && (circle_grips[0].1[1] - 100.0).abs() < 1e-9);
        let (pts, smooth) = SketchShape { turn: 15.0, ..circle_sh }.outline();
        let circle_sp = SketchSpline { instance: "s".into(), name: "c".into(), points: pts, z: 0.0, smooth, closed: true, shape: Some(SketchShape { turn: 15.0, ..circle_sh }) };
        let c = centre(&circle_sp.points);
        assert!((x_reach_on_outline(&circle_sp, c, 1.0) - 20.0).abs() < 1e-9);
        assert!((x_reach_on_outline(&circle_sp, c, -1.0) - 20.0).abs() < 1e-9);

        // Triangle wall intersection sits on the actual slanted wall (~0.5 * half-base at y = c[1])
        // rather than floating out at the bottom corner's X.
        let tri_sh = SketchShape { kind: ShapeKind::Polygon, center: [100.0, 80.0], size: [20.0, 0.0], corner: 0.0, sides: 3, turn: 0.0 };
        let (tpts, tsmooth) = tri_sh.outline();
        let tri_sp = SketchSpline { instance: "s".into(), name: "t".into(), points: tpts, z: 0.0, smooth: tsmooth, closed: true, shape: Some(tri_sh) };
        let tc = centre(&tri_sp.points);
        let expected_tri_reach = 20.0 * 30.0f64.to_radians().cos() * 0.5;
        assert!((x_reach_on_outline(&tri_sp, tc, 1.0) - expected_tri_reach).abs() < 0.05);
        assert!((x_reach_on_outline(&tri_sp, tc, -1.0) - expected_tri_reach).abs() < 0.05);

        // Top bevel limit narrows with taper so narrowed tapered tops cannot exceed valid bevel depth.
        assert!(bevel_most(&circle_sp, 50.0, true, 0.4) < bevel_most(&circle_sp, 50.0, false, 0.4));
        assert!((bevel_most(&circle_sp, 50.0, true, 0.4) - 40.0 * 0.4 * 0.4).abs() < 0.1);
    }

    #[test]
    fn design_view_allows_moving_sketch_below_zero_while_plate_view_clamps() {
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) };
        let sh = SketchShape { kind: ShapeKind::Circle, center: [100.0, 80.0], size: [20.0, 0.0], corner: 0.0, sides: 0, turn: 0.0 };
        let (pts, smooth) = sh.outline();
        let sp = SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            points: pts,
            z: 0.0,
            smooth,
            closed: true,
            shape: Some(sh),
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
            let sh = SketchShape { kind: ShapeKind::Circle, center: [cx, cy], size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0 };
            let (points, smooth) = sh.outline();
            SketchSpline { instance: "sketch1".into(), name: name.into(), points, z: 0.0, smooth, closed: true, shape: Some(sh) }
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
                taper: 0.9,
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

        let shape = SketchShape { kind: ShapeKind::Rect, center: [100.0, 100.0], size: [40.0, 26.0], corner: 0.0, sides: 4, turn: 0.0 };
        let (points, smooth) = shape.outline();
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "spline1".into(),
            z: 0.0,
            points,
            smooth,
            closed: true,
            shape: Some(shape),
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
                taper: 0.75,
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
        assert!((end_from_shape.taper - 0.75).abs() < 1e-6);
        assert!((end_from_shape.twist - 35.0).abs() < 1e-6);
        assert!((taper_from_shape.at - taper_from_part.at).length() < 1e-6);
        assert!((twist_from_shape.at - twist_from_part.at).length() < 1e-6);
        assert!((taper_from_shape.twist - 35.0).abs() < 1e-6);
        assert!((twist_from_shape.twist - 35.0).abs() < 1e-6);
        assert!(twist_from_shape.ring.len() >= 40, "rotation ring has smooth screen polyline");
        assert!(matches!(hover_at(&state, rect, pane, twist_from_part.at, &part_draft), Some(HoverWidget::Twist { twist, .. }) if (twist - 35.0).abs() < 1e-6));
        assert!(matches!(hover_at(&state, rect, pane, taper_from_part.at, &part_draft), Some(HoverWidget::Taper { taper, .. }) if (taper - 0.75).abs() < 1e-6));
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
            shape: None,
        });
        state.plate.sketch_solids[0].2 = SketchMake::Loft {
            of: vec!["spline1".into(), "spline2".into()],
            top: 3.0,
            bottom: 2.0,
            top_chamfer: false,
            bottom_chamfer: true,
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
        assert_eq!(up_resp.cursor, Some(MouseCursor::Default), "shape creation returns arrow cursor");
        assert_eq!(cx.mouse_cursor(), MouseCursor::Default, "cx cursor reset to arrow immediately");
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchAdd { .. }))), "SketchAdd emitted");
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Select)))), "switches back to Select mode");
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
        assert_eq!(close_resp.expect("spline close consumed").cursor, Some(MouseCursor::Default));
        assert_eq!(cx.mouse_cursor(), MouseCursor::Default);
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SketchAdd { .. }))));
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Select)))));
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
            assert_eq!(close_resp.expect("close click consumed").cursor, Some(MouseCursor::Default));
            assert!(!draft().hover_close);
            assert!(actions.iter().any(|a| matches!(
                a.downcast_ref::<PartAction>(),
                Some(PartAction::SketchAdd { section, .. }) if section.closed && section.smooth == smooth && section.points.len() == 3
            )));
            assert!(actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SetTool(Tool::Select)))));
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
            shape: None,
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
}
