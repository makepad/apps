//! Surface brush points, kept in the sculpted part's model frame as they are sampled: the views
//! draw the stroke live in the part's field (`viewport::sdf`, a sculpt over the part's strokes
//! log), and release hands the model the same points as one sculpt stroke (one undo step), so
//! the committed field is the one already drawn.

use crate::api::*;
use crate::tools::{paint, session};
use fab_paint_field::StrokeOp;
use makepad_widgets_core::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Counts changes of the live strokes (a point, a new or released stroke, one landed or
/// dropped): what follows them (the live slice) looks for a new count.
static REVISION: AtomicU64 = AtomicU64::new(0);

fn changed() {
    REVISION.fetch_add(1, Ordering::Relaxed);
}

#[derive(Clone, Debug)]
pub struct Stroke {
    /// Unique per press: the views tell a stroke growing from a new one by it.
    pub id: u64,
    part: PlatePart,
    pub op: StrokeOp,
    /// The brush in the model frame (mm) and its strength, as the press began.
    pub radius: f64,
    pub strength: f64,
    /// Flatten's contact point and unit normal at press, in the model frame; a spray's too
    /// (the side of the surface it paints).
    pub plane: Option<([f32; 3], [f32; 3])>,
    /// The colour its clay takes (linear), as the press began; `None`: the part's own.
    pub color: Option<[f32; 3]>,
    /// The print colour paired with the brush RGB at press time.
    pub color_name: Option<String>,
    /// The finish its clay takes, `[roughness, metallic]` as bytes, as the press began; `None`:
    /// the part's own.
    pub finish: Option<[u8; 2]>,
    /// A grab's drag plane through the press point, in printer metres (a point of it and its
    /// normal: the camera's forward, or with Alt the surface's): the pointer drags the brush
    /// in it, on the part and past its edge.
    grab_plane: Option<(Vec3f, Vec3f)>,
    /// Printer mm: the sampling's spacing.
    points: Vec<[f64; 3]>,
    /// The same points in the part's model frame: what the views draw and release records.
    pub model: Vec<[f64; 3]>,
}

impl Stroke {
    pub fn object(&self) -> &str {
        &self.part.object
    }
}

#[derive(Clone, Debug, Default)]
pub struct SculptDraft {
    pub hover: Option<RayHit>,
    /// The released strokes not in the plate yet (oldest first: the model takes them in that
    /// order), then the one being drawn when `drawing`.
    pub strokes: Vec<Stroke>,
    pub drawing: bool,
    pub pressed: bool,
    pub alt: bool,
    pub size_at: f64,
    /// When the newest point was sampled (a frame showing it measures the brush's latency).
    pub sampled: Option<Instant>,
}

impl SculptDraft {
    fn drawn(&mut self) -> Option<&mut Stroke> {
        if self.drawing { self.strokes.last_mut() } else { None }
    }

    /// The stroke being drawn, taken off the list.
    fn take_drawn(&mut self) -> Option<Stroke> {
        if !std::mem::take(&mut self.drawing) {
            return None;
        }
        changed();
        self.strokes.pop()
    }

    /// A new scene: the stroke being drawn goes; the released ones stay until their edits land.
    pub fn reset_for_scene(&mut self) {
        self.take_drawn();
        let strokes = std::mem::take(&mut self.strokes);
        *self = SculptDraft { strokes, ..Default::default() };
    }
}

pub fn active(state: &AppState) -> bool {
    state.ui.gizmo == GizmoMode::Sculpt && state.tool == Tool::Select && state.ui.in_mode(PlateMode::Design)
}

fn with_alt(op: StrokeOp, alt: bool) -> StrokeOp {
    match (op, alt) {
        (StrokeOp::Raise, true) => StrokeOp::Lower,
        (StrokeOp::Lower, true) => StrokeOp::Raise,
        (StrokeOp::ClayAdd, true) => StrokeOp::ClayCarve,
        (StrokeOp::ClayCarve, true) => StrokeOp::ClayAdd,
        _ => op,
    }
}

pub fn operation(state: &AppState) -> StrokeOp {
    with_alt(state.ui.sculpt_op, session::with(|s| s.sculpt.alt))
}

/// Drops the stroke being drawn (the released ones still show until their edits land).
pub fn cancel() {
    session::with(|s| {
        s.sculpt.take_drawn();
        s.sculpt.pressed = false;
        s.sculpt.hover = None;
    });
}

/// The oldest released stroke's edit is in the plate now, or was refused.
pub fn landed() {
    session::with(|s| {
        let drawn = s.sculpt.take_drawn();
        if !s.sculpt.strokes.is_empty() {
            s.sculpt.strokes.remove(0);
            changed();
        }
        if let Some(d) = drawn {
            s.sculpt.strokes.push(d);
            s.sculpt.drawing = true;
        }
    });
}

/// The strokes the views draw live, oldest first, and when the newest point was sampled.
pub fn with_live<R>(f: impl FnOnce(&[Stroke], Option<Instant>) -> R) -> R {
    session::with(|s| f(&s.sculpt.strokes, s.sculpt.sampled))
}

/// The same ordered draft list, with the id of the still-open gesture.
pub(crate) fn with_drafts<R>(f: impl FnOnce(&[Stroke], Option<u64>) -> R) -> R {
    session::with(|s| f(&s.sculpt.strokes, s.sculpt.strokes.last().filter(|_| s.sculpt.drawing).map(|d| d.id)))
}

/// The live slicer also follows completed worker revisions.
pub(crate) fn preview_changed() { changed(); }

/// The selected part's clay, when it has any: its object and the pitch (mm) it is baked at.
pub fn selected_clay(state: &AppState) -> Option<(String, f32)> {
    let part = &state.plate.parts[state.plate.part_of(state.scene_state.selection.active?)?];
    match part.sdf.as_ref()?.shape.sculpt_root() {
        makepad_csg_sdf::SdfNode::Clay { island, .. } => Some((part.object.clone(), island.pitch)),
        _ => None,
    }
}

/// The clay pitch (mm) the sculpt bar shows: the selected part's clay's, or the one picked for
/// clay still to come.
pub fn shown_pitch(state: &AppState) -> f32 {
    selected_clay(state).map_or(state.ui.sculpt_pitch, |(_, pitch)| pitch)
}

pub(crate) fn hover_model(state: &AppState) -> Option<(usize, [f64; 3], f64)> {
    if !active(state) { return None; }
    let h = session::with(|s| s.sculpt.hover)?;
    let i = state.plate.part_of(h.element)?;
    let part = &state.plate.parts[i];
    let point = [h.point.x, h.point.y, h.point.z].map(|v| f64::from(v) * 1000.);
    Some((i, to_model(part, point), state.ui.sculpt_radius / scale_of(part)))
}

/// The live strokes' change count (see [`REVISION`]).
pub fn revision() -> u64 {
    REVISION.load(Ordering::Relaxed)
}

/// The brush while strokes are live: the height (printer mm) of the newest point, and whether
/// a stroke is being drawn (else released ones wait to land).
pub fn brush() -> Option<(f64, bool)> {
    session::with(|s| s.sculpt.strokes.last().and_then(|t| t.points.last()).map(|p| (p[2], s.sculpt.drawing)))
}

pub fn owns_input(state: &AppState, input: &ViewportInput) -> bool {
    active(state) && paint::owns_brush_input(input, session::with(|s| s.sculpt.pressed))
}

pub fn owns_scroll(state: &AppState, mods: &KeyModifiers) -> bool {
    active(state) && mods.shift
}

fn hover(input: &ViewportInput, state: &AppState) -> Option<(usize, RayHit)> {
    let hit = paint::part_hit(input, state);
    session::with(|s| s.sculpt.hover = hit.map(|(_, h)| h));
    hit
}

/// A part's model frame at a printer point (mm).
fn to_model(part: &PlatePart, p: [f64; 3]) -> [f64; 3] {
    let m = &part.model_from_printer;
    std::array::from_fn(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])
}

/// Printer mm per model mm of a part: its placement's scale (of a scale by axis, their
/// geometric mean, so a stroke's tube is the brush's size on the plate on the whole).
fn scale_of(part: &PlatePart) -> f64 {
    let m = &part.model_from_printer;
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    1.0 / det.abs().cbrt().max(1e-12)
}

/// The colour a stroke's clay takes: a spray always paints the brush colour; a sculpt brush
/// that deposits or tints clay takes it once a print colour is picked for the brush (and Erase
/// is off), else the clay is the part's own.
fn swatch(state: &AppState, op: StrokeOp) -> (Option<[f32; 3]>, Option<String>) {
    let name = state.ui.paint_name.as_ref().filter(|_| state.ui.paint_target == PaintTarget::Color && !state.ui.paint_erase);
    if !matches!(op, StrokeOp::Spraypaint { .. }) && !(op.takes_color() && name.is_some()) {
        return (None, None);
    }
    let shown = state.ui.paint_name.as_deref().and_then(|n| state.print.colors.row(n)).map(|r| [r.shown[0], r.shown[1], r.shown[2]]);
    (Some(shown.unwrap_or(state.ui.paint_color)), name.cloned())
}

fn new_stroke(state: &AppState, i: usize, alt: bool) -> Stroke {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let part = state.plate.parts[i].clone();
    let radius = state.ui.sculpt_radius / scale_of(&part);
    let op = with_alt(state.ui.sculpt_op, alt);
    let (color, color_name) = swatch(state, op);
    let finish = state.ui.sculpt_finish.filter(|_| op.takes_finish()).map(|f| f.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
    Stroke { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), part, op, radius, strength: state.ui.sculpt_strength.clamp(0.0, 1.0), plane: None, color, color_name, finish, grab_plane: None, points: Vec::new(), model: Vec::new() }
}

/// The view's projector for the pane under the pointer.
fn projector(state: &AppState, input: &ViewportInput) -> ViewProjector {
    let pane = state.scene_gpu.borrow().hovered_pane.unwrap_or(state.view.active_plate());
    ViewProjector::new(*state.view.camera(pane), input.rect)
}

fn pointer_pos(input: &ViewportInput) -> Option<DVec2> {
    match input.kind {
        ViewportInputKind::PointerDown { pos, .. } | ViewportInputKind::PointerMove { pos, .. } | ViewportInputKind::PointerUp { pos, .. } => Some(pos),
        _ => None,
    }
}

/// A grab's next point: where the pointer's ray meets the stroke's drag plane, whether or not
/// it is over the part. Kept once it is 0.15 of the brush from the last.
fn sample_grab(stroke: &mut Stroke, state: &AppState, input: &ViewportInput) -> bool {
    let (Some((origin, normal)), Some(pos)) = (stroke.grab_plane, pointer_pos(input)) else { return false };
    let ray = projector(state, input).ray(pos);
    let denom = ray.dir.dot(normal);
    if denom.abs() < 1e-5 {
        return false;
    }
    let t = (origin - ray.origin).dot(normal) / denom;
    if !(t > 0.0 && t.is_finite()) {
        return false;
    }
    let at = ray.origin + ray.dir * t;
    let p = [at.x, at.y, at.z].map(|v| f64::from(v) * 1000.0);
    // The stroke's radius is the model's: the spacing is the brush's on the plate.
    let step = 0.15 * stroke.radius * scale_of(&stroke.part);
    if stroke.points.last().is_some_and(|last| (0..3).map(|k| (last[k] - p[k]).powi(2)).sum::<f64>() <= step * step) {
        return false;
    }
    stroke.points.push(p);
    stroke.model.push(to_model(&stroke.part, p));
    changed();
    true
}

fn sample(stroke: &mut Stroke, state: &AppState, i: usize, hit: RayHit) -> bool {
    if !paint::same_placement(&stroke.part, &state.plate.parts[i]) {
        return false;
    }
    let n = stroke.points.len();
    paint::sample_point(&mut stroke.points, state.ui.sculpt_radius, hit);
    if stroke.points.len() == n {
        return false;
    }
    let p = to_model(&stroke.part, stroke.points[n]);
    stroke.model.push(p);
    changed();
    true
}

/// Starts a stroke on part `i` at `hit`, as the one being drawn.
fn start(s: &mut session::ToolSession, state: &AppState, i: usize, hit: RayHit) {
    let mut stroke = new_stroke(state, i, s.sculpt.alt);
    if sample(&mut stroke, state, i, hit) {
        if matches!(stroke.op, StrokeOp::Flatten | StrokeOp::Spraypaint { .. }) {
            let n = hit.normal;
            let normal = stroke.part.model_from_printer.map(|r| r[0] * n.x as f64 + r[1] * n.y as f64 + r[2] * n.z as f64);
            let length = normal.iter().map(|x| x * x).sum::<f64>().sqrt();
            let unit = if length > 0.0 && length.is_finite() { normal.map(|x| (x / length) as f32) } else { [0.0, 0.0, 1.0] };
            stroke.plane = Some((stroke.model[0].map(|x| x as f32), unit));
        }
        s.sculpt.sampled = Some(Instant::now());
    }
    s.sculpt.strokes.push(stroke);
    s.sculpt.drawing = true;
    changed();
}

/// [`start`] from the view's input: a grab also takes its drag plane, through the press point
/// and facing the camera (with Alt: the surface's own tangent plane).
fn start_at(s: &mut session::ToolSession, state: &AppState, input: &ViewportInput, i: usize, hit: RayHit) {
    start(s, state, i, hit);
    let alt = s.sculpt.alt;
    if let Some(stroke) = s.sculpt.drawn().filter(|d| d.op == StrokeOp::Grab) {
        stroke.grab_plane = Some((hit.point, if alt { hit.normal } else { projector(state, input).camera.forward() }));
    }
}

/// Releases the stroke being drawn: to the model, and on the list until its edit lands.
fn commit(cx: &mut Cx) {
    let stroke = session::with(|s| {
        let stroke = s.sculpt.take_drawn()?;
        // A grab that never moved drags nothing.
        if stroke.model.is_empty() || (stroke.op == StrokeOp::Grab && stroke.model.len() < 2) {
            return None;
        }
        s.sculpt.strokes.push(stroke.clone());
        Some(stroke)
    });
    let Some(stroke) = stroke else { return };
    log!("fab sculpt: {:?} of {} points on {}", stroke.op, stroke.model.len(), stroke.part.object);
    cx.action(PartAction::SculptStroke {
        object: stroke.part.object, op: stroke.op, radius: stroke.radius, strength: stroke.strength,
        points: stroke.model, plane: stroke.plane, rgb: stroke.color, color: stroke.color_name, finish: stroke.finish,
    });
}

pub fn handle(cx: &mut Cx, input: &ViewportInput, state: &mut AppState) -> Option<InputResponse> {
    if !active(state) { cancel(); return None; }
    // A queued edit may finish during the next press; keep only an unchanged placement.
    session::with(|s| {
        if s.sculpt.drawing && s.sculpt.strokes.last().is_some_and(|d| !state.plate.parts.iter().any(|p| paint::same_placement(&d.part, p))) { s.sculpt.take_drawn(); }
    });
    let mut flipped = false;
    if let Some(alt) = paint::alt_of(input) {
        flipped = session::with(|s| std::mem::replace(&mut s.sculpt.alt, alt) != alt);
    }
    if flipped && matches!(state.ui.sculpt_op, StrokeOp::Raise | StrokeOp::Lower | StrokeOp::ClayAdd | StrokeOp::ClayCarve) && session::with(|s| s.sculpt.drawing) {
        // Alt starts the opposite stroke here, just as it flips Paint and Erase.
        let at = session::with(|s| s.sculpt.hover);
        let hit = at.and_then(|h| state.plate.part_of(h.element).map(|i| (i, h)));
        commit(cx);
        if let (Some((i, h)), true) = (hit, session::with(|s| s.sculpt.pressed)) {
            session::with(|s| start(s, state, i, h));
        }
    }
    if let ViewportInputKind::Scroll { delta, mods, .. } = input.kind {
        if owns_scroll(state, &mods) {
            // Shift+wheel may arrive as a sideways scroll.
            let d = if delta.y.abs() >= delta.x.abs() { delta.y } else { delta.x };
            let steps = (d / 80.0).clamp(-3.0, 3.0);
            if steps.abs() > 1e-4 {
                state.ui.sculpt_radius = (state.ui.sculpt_radius * 1.1f64.powf(-steps)).clamp(paint::MIN_RADIUS, paint::MAX_RADIUS);
                session::with(|s| s.sculpt.size_at = Cx::time_now());
            }
            return Some(InputResponse { consumed: true, redraw: true, wants_frames: true, ..Default::default() });
        }
    }
    let response = InputResponse { consumed: true, redraw: true, ..Default::default() };
    match input.kind {
        ViewportInputKind::PointerDown { button: PointerButton::Primary, .. } if owns_input(state, input) => {
            let hit = hover(input, state);
            session::with(|s| {
                s.sculpt.pressed = true;
                s.sculpt.take_drawn();
                if let Some((i, h)) = hit {
                    start_at(s, state, input, i, h);
                }
            });
            if let Some((i, _)) = hit { cx.action(PartAction::Select { index: i, toggle: false }); }
            Some(response)
        }
        ViewportInputKind::PointerMove { .. } if owns_input(state, input) => {
            let hit = hover(input, state);
            let started = session::with(|s| {
                // A grab follows the pointer in its drag plane, on the part and off it.
                if let Some(stroke) = s.sculpt.drawn().filter(|d| d.op == StrokeOp::Grab) {
                    if sample_grab(stroke, state, input) {
                        s.sculpt.sampled = Some(Instant::now());
                    }
                    return None;
                }
                let Some((i, h)) = hit else { return None };
                if let Some(stroke) = s.sculpt.drawn() {
                    if sample(stroke, state, i, h) {
                        s.sculpt.sampled = Some(Instant::now());
                    }
                    return None;
                }
                // A press off the parts starts where the drag first reaches one.
                if !s.sculpt.pressed {
                    return None;
                }
                start_at(s, state, input, i, h);
                Some(i)
            });
            if let Some(i) = started { cx.action(PartAction::Select { index: i, toggle: false }); }
            Some(response)
        }
        ViewportInputKind::PointerUp { button: PointerButton::Primary, .. } if owns_input(state, input) => {
            let hit = hover(input, state);
            session::with(|s| {
                s.sculpt.pressed = false;
                if let Some(stroke) = s.sculpt.drawn().filter(|d| d.op == StrokeOp::Grab) {
                    if sample_grab(stroke, state, input) {
                        s.sculpt.sampled = Some(Instant::now());
                    }
                } else if let (Some(stroke), Some((i, h))) = (s.sculpt.drawn(), hit) {
                    if sample(stroke, state, i, h) {
                        s.sculpt.sampled = Some(Instant::now());
                    }
                }
            });
            commit(cx);
            Some(response)
        }
        ViewportInputKind::HoverOut => {
            session::with(|s| s.sculpt.hover = None);
            Some(response)
        }
        ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } => {
            cancel();
            cx.action(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off));
            Some(response)
        }
        _ => flipped.then(|| InputResponse { redraw: true, ..Default::default() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grab pressed on a part keeps sampling where the pointer's ray meets its camera-facing
    /// drag plane once the pointer leaves the part; any other brush samples only on a part.
    #[test]
    fn sculpt_grab_tracks_camera_plane_past_part_silhouette() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.ui.gizmo = GizmoMode::Sculpt;
        state.ui.sculpt_op = StrokeOp::Grab;
        state.ui.sculpt_radius = 2.0;
        state.ui.sculpt_finish = Some([0.2, 0.8]);
        let identity = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        state.plate.parts.push(PlatePart { element: Some(ElementId(0)), object: "vase/vase".into(), model_from_printer: identity, min_mm: [70.0, 155.0, 0.0], max_mm: [90.0, 175.0, 20.0], ..Default::default() });
        assert!(active(&state));
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) };
        let pane = state.view.active_plate();
        let camera = *state.view.camera(pane);
        let proj = ViewProjector::new(camera, rect);
        // The press lands on the part where the centre ray meets it, 60% of the way to the target.
        let centre = dvec2(400.0, 300.0);
        let ray = proj.ray(centre);
        let on_part = ray.origin + ray.dir * (0.6 * (camera.target - camera.eye).length());
        let hit = RayHit { element: ElementId(0), batch: u32::MAX, triangle: 0, t: 0.0, point: on_part, normal: vec3(0.0, 0.0, 1.0), bary: [0.0; 2] };
        let mods = KeyModifiers::default();
        let drag = |x: f64| ViewportInputKind::PointerMove { pos: dvec2(400.0 + x, 300.0), delta: dvec2(20.0, 0.0), mods, buttons: 1 };
        let run = |cx: &mut Cx, state: &mut AppState, op: StrokeOp| {
            session::with(|s| s.sculpt = SculptDraft::default());
            state.ui.sculpt_op = op;
            let actions = cx.capture_actions(|cx| {
                assert!(handle(cx, &ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: centre, mods, tap_count: 1 }, hit: Some(hit) }, state).is_some());
                // Past the part's edge: the view's pick finds nothing under the pointer.
                for step in 1..=6 {
                    handle(cx, &ViewportInput { rect, kind: drag(20.0 * f64::from(step)), hit: None }, state);
                }
            });
            assert!(actions.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::Select { index: 0, .. }))));
            let drawn = with_drafts(|strokes, open| (strokes.to_vec(), open));
            let released = cx.capture_actions(|cx| {
                handle(cx, &ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: dvec2(540.0, 300.0), mods }, hit: None }, state);
            });
            let committed: Vec<PartAction> = released.iter().filter_map(|a| a.downcast_ref::<PartAction>().cloned()).collect();
            (drawn, committed)
        };
        let ((strokes, open), committed) = run(&mut cx, &mut state, StrokeOp::Grab);
        let [stroke] = &strokes[..] else { panic!("one stroke, not {}", strokes.len()) };
        assert_eq!((open, stroke.op, stroke.finish), (Some(stroke.id), StrokeOp::Grab, None), "a grab moves the finish there is; it takes none");
        assert!(stroke.model.len() >= 5, "the drag kept sampling off the part: {} points", stroke.model.len());
        let forward = camera.forward();
        let origin = [on_part.x, on_part.y, on_part.z].map(|v| f64::from(v) * 1000.0);
        for (k, p) in stroke.model.iter().enumerate() {
            let off = (0..3).map(|j| (p[j] - origin[j]) * f64::from([forward.x, forward.y, forward.z][j])).sum::<f64>();
            assert!(off.abs() < 1e-2, "point {k} is {off} mm off the drag plane");
        }
        // Each point is under the pointer: it projects back to where the pointer was, and the
        // points go the way the drag went, a fraction of the brush apart.
        let at = |p: &[f64; 3]| proj.project(vec3(p[0] as f32, p[1] as f32, p[2] as f32) * 0.001).unwrap();
        let screen: Vec<DVec2> = stroke.model.iter().map(at).collect();
        assert!((screen[0] - centre).length() < 0.5 && screen.iter().all(|s| (s.y - 300.0).abs() < 0.5), "{screen:?}");
        assert!(screen.windows(2).all(|w| w[1].x > w[0].x) && screen.last().unwrap().x > 500.0, "{screen:?}");
        let gap = |a: &[f64; 3], b: &[f64; 3]| (0..3).map(|j| (a[j] - b[j]).powi(2)).sum::<f64>().sqrt();
        assert!(stroke.model.windows(2).all(|w| gap(&w[0], &w[1]) > 0.15 * stroke.radius));
        // The release samples the plane once more and hands the whole drag to the model.
        let [PartAction::SculptStroke { object, op: StrokeOp::Grab, points, plane: None, rgb: None, finish: None, .. }] = &committed[..] else { panic!("{committed:?}") };
        assert_eq!((object.as_str(), &points[..stroke.model.len()]), ("vase/vase", &stroke.model[..]));
        assert!((at(points.last().unwrap()).x - 540.0).abs() < 0.5);
        // A raise on the same drag has only its press: off the part it samples nothing, and
        // it takes the bar's finish.
        let ((strokes, _), committed) = run(&mut cx, &mut state, StrokeOp::Raise);
        assert_eq!((strokes[0].model.len(), strokes[0].finish), (1, Some([51, 204])));
        assert!(matches!(&committed[..], [PartAction::SculptStroke { op: StrokeOp::Raise, points, finish: Some([51, 204]), .. }] if points.len() == 1));
        // A grab that never moved is no stroke.
        session::with(|s| s.sculpt = SculptDraft::default());
        state.ui.sculpt_op = StrokeOp::Grab;
        let still = cx.capture_actions(|cx| {
            handle(cx, &ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: centre, mods, tap_count: 1 }, hit: Some(hit) }, &mut state);
            handle(cx, &ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: centre, mods }, hit: Some(hit) }, &mut state);
        });
        assert!(!still.iter().any(|a| matches!(a.downcast_ref::<PartAction>(), Some(PartAction::SculptStroke { .. }))));
        session::with(|s| s.sculpt = SculptDraft::default());
    }
}
