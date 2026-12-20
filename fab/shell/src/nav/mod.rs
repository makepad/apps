//! `Navigator`: the camera controller behind the plate view (owned by
//! `FabViewport`), implementing `api::NavController`:
//!
//! * **Orbit** — which drags orbit, pan and dolly is the person's [`NavScheme`] (Settings › 3D
//!   navigation; [`gesture`]). Fab's own: MMB drags, Shift+MMB pans, primary+MMB dollies; in
//!   Select a bare LMB drag orbits, RMB or Alt+LMB pans, primary+LMB dollies; Shift+LMB drags
//!   orbit in every tool, starting on a part or off it (a click without travel still reaches the
//!   tool). The wheel zooms *to the cursor* in every scheme. Turntable by
//!   default (up-locked, so twenty mixed drags cannot tilt the horizon),
//!   trackball on request. An orbit picks its pivot as it starts: on an object
//!   the view shows whole, the object's centre, so it turns in place; on an
//!   object zoomed into (`FRAMED_VIEW_SHARE`) or on the plate, the point under
//!   the pointer; off both, the selection's centre, else the plate's. That
//!   point keeps its pixel while the orbit (and its coast) lasts. Zoom never
//!   moves it; pan takes the view along.
//!   Releasing a flick keeps the view coasting for a moment.
//! * **Presets** — numpad 1/3/7 (+Ctrl for the opposite), 9 isometric, 5
//!   orthographic, 2/4/6/8 step 15°, Home frames the model, `.` frames the
//!   selection. Laptops have no numpad, so the top-row digits do the same.
//!   Every move is an eased 100–250 ms glide that lands exactly on its mark.
//!
//! Never: draws into the 3D pass, touches `SceneState`, or knows about any
//! widget other than its own gizmo.

pub mod gizmo;
pub mod orbit;

use crate::api::*;
use crate::model::aabb_union_point;
use crate::model::state::pose_apply;
use crate::viewport::sdf::instance_of;
use makepad_widgets_core::*;
use orbit::CameraAnim;

/// Camera glides: a numpad orbit step (the same as `fab.anim_fast`, the
/// UI's motion token), and a frame / preset move.
const ANIM_FAST: f32 = 0.10;
const ANIM_SLOW: f32 = 0.25;

/// A flick or trackpad orbit eases smoothly to rest with subtle energy conservation.
/// Long enough to feel fluid and never stop harshly, short enough to stay crisp and controlled.
const INERTIA_TAU: f32 = 0.14;
/// Below this the coast has visually settled to a sub-pixel stop (layout points per second).
const INERTIA_MIN: f64 = 4.0;
const INERTIA_MAX: f64 = 6000.0;
/// Release speed (layout points per second) above which a drag eases smoothly to rest.
const INERTIA_START: f64 = 45.0;
/// Subtle exponential damping time constant (seconds) applied on top of macOS trackpad momentum
/// events during two-finger orbiting/panning so the gesture slows gently without feeling floaty.
const TRACKPAD_MOMENTUM_TAU: f64 = 0.15;
const TRACKPAD_MOMENTUM_MIN_ENERGY: f64 = 0.03;
const TRACKPAD_MOMENTUM_MIN_DELTA: f64 = 0.04;
/// Pointer travel (points) before a held primary/secondary button turns
/// from a click into a drag — under it the press stays a click for the
/// select tool or the context menu.
pub(crate) const DRAG_THRESHOLD_PT: f64 = 4.0;

/// An object fits the view while its box on screen is no wider and no taller than this share of
/// the view: an orbit that starts on it turns about its centre. Past it the view is zoomed into
/// the object, and the orbit turns about the point pressed, as on the plate. Frame Selected leaves
/// an object's box at up to 1/1.05 of the view (its corners lie on the sphere it fits), so the
/// share is the whole view: whatever framing shows whole turns in place.
pub(crate) const FRAMED_VIEW_SHARE: f64 = 1.0;

/// What a press with `button` and `mods` drags under `scheme`, and whether it starts at once (a
/// middle press, which clicks nothing) or once the pointer travels (a left or right press stays a
/// click for the tool or the context menu until then). `select`: the Select tool is on, whose bare
/// left drag the schemes that orbit with it take; other tools own a bare left drag. O(1).
fn gesture(scheme: NavScheme, button: PointerButton, mods: KeyModifiers, select: bool) -> Option<(Drag, bool)> {
    use PointerButton::{Middle, Primary, Secondary};
    let ctrl = mods.control || mods.logo;
    let bare = !mods.shift && !mods.alt && !ctrl;
    let now = |drag| Some((drag, true));
    let later = |drag| Some((drag, false));
    match scheme {
        NavScheme::Fab => match button {
            Middle if mods.shift => now(Drag::Pan),
            Middle if mods.is_primary() => now(Drag::Dolly),
            Middle => now(Drag::Orbit),
            // Shift+LMB orbits in every tool
            Primary if mods.shift && !mods.alt && !ctrl => later(Drag::Orbit),
            Secondary if select => later(Drag::Pan),
            Primary if select && mods.alt => later(Drag::Pan),
            Primary if select && mods.is_primary() => later(Drag::Dolly),
            Primary if select => later(Drag::Orbit),
            _ => None,
        },
        NavScheme::Slicer => match button {
            Middle => now(Drag::Pan),
            // Shift+LMB orbits in every tool, matching NavScheme::Fab.
            Primary if mods.shift && !mods.alt && !ctrl => later(Drag::Orbit),
            Primary if select && bare => later(Drag::Orbit),
            Secondary if select && bare => later(Drag::Pan),
            _ => None,
        },
        NavScheme::Blender => match button {
            // Alt+LMB stands in for the middle button, in every tool
            Middle | Primary if button == Middle || mods.alt => {
                let drag = if mods.shift { Drag::Pan } else if ctrl { Drag::Dolly } else { Drag::Orbit };
                if button == Middle { now(drag) } else { later(drag) }
            }
            _ => None,
        },
        NavScheme::Fusion => match button {
            Middle if mods.shift => now(Drag::Orbit),
            Middle => now(Drag::Pan),
            _ => None,
        },
        NavScheme::SolidWorks => match button {
            Middle if ctrl => now(Drag::Pan),
            Middle if mods.shift => now(Drag::Dolly),
            Middle => now(Drag::Orbit),
            _ => None,
        },
        NavScheme::Onshape => match button {
            Middle => now(Drag::Pan),
            Secondary if ctrl => later(Drag::Pan),
            Secondary => later(Drag::Orbit),
            _ => None,
        },
        NavScheme::Maya => match button {
            Primary if mods.alt => later(Drag::Orbit),
            Middle if mods.alt => now(Drag::Pan),
            Secondary if mods.alt => later(Drag::Dolly),
            _ => None,
        },
    }
}

/// A primary press with `mods` under `scheme` may drag a marquee (in the Select tool):
/// dragging over the empty canvas (`empty_canvas == true`) always starts a marquee without
/// modifiers (and Shift+LMB starts an additive marquee anywhere, even starting over a part);
/// Alt+LMB stays a camera gesture. O(1).
fn marquee_gesture(scheme: NavScheme, mods: KeyModifiers, select: bool, empty_canvas: bool) -> bool {
    let ctrl = mods.control || mods.logo;
    select && !mods.alt && match scheme {
        NavScheme::Fab | NavScheme::Slicer => !ctrl && (empty_canvas || mods.shift),
        _ => true,
    }
}

/// A marquee dragged in the view: where it began and is now, whether it adds to the selection,
/// and whether it travelled far enough to be one (until then the press is a click).
#[derive(Clone, Copy, Debug)]
struct Marquee {
    from: DVec2,
    to: DVec2,
    additive: bool,
    active: bool,
}

/// The parts a marquee from `m.from` to `m.to` takes in the view `rect`: only parts whose
/// projected screen-space bounding boxes are completely encompassed by the marquee (regardless of
/// drag direction). Parts out of the view or partly behind the eye are not taken. O(parts).
fn marquee_pick(state: &AppState, pane: PaneId, rect: Rect, m: &Marquee) -> Vec<ElementId> {
    let lo = dvec2(m.from.x.min(m.to.x), m.from.y.min(m.to.y));
    let hi = dvec2(m.from.x.max(m.to.x), m.from.y.max(m.to.y));
    let proj = ViewProjector::new(*state.view.camera(pane), rect);
    let mut out = Vec::new();
    for p in state.plate.parts.iter().filter(|p| !p.hidden) {
        let Some(e) = p.element.filter(|e| state.is_visible(*e)) else { continue };
        let Some(b) = state.scene.element(e).map(|el| el.bounds).filter(|b| !aabb_is_empty(b)) else { continue };
        let pose = state.pose_in(pane, e);
        let mut sl = dvec2(f64::MAX, f64::MAX);
        let mut sh = dvec2(f64::MIN, f64::MIN);
        let mut seen = true;
        for i in 0..8 {
            let c = vec3(if i & 1 == 0 { b.min.x } else { b.max.x }, if i & 2 == 0 { b.min.y } else { b.max.y }, if i & 4 == 0 { b.min.z } else { b.max.z });
            match proj.project(pose.map_or(c, |p| pose_apply(&p, c))) {
                Some(s) => { sl = dvec2(sl.x.min(s.x), sl.y.min(s.y)); sh = dvec2(sh.x.max(s.x), sh.y.max(s.y)); }
                None => { seen = false; break; }
            }
        }
        if !seen { continue; }
        let inside = sl.x >= lo.x && sl.y >= lo.y && sh.x <= hi.x && sh.y <= hi.y;
        if inside {
            out.push(e);
        }
    }
    if m.additive {
        let mut all: Vec<ElementId> = state.scene_state.selection.set.iter().copied().filter(|e| !out.contains(e)).collect();
        all.extend(out);
        return all;
    }
    out
}

/// What a press that may turn into an orbit is on.
#[derive(Clone, Copy, Debug)]
struct Press {
    /// The surface point: a part's, else the plate's face.
    point: Vec3f,
    /// The part (scene element) the point is on; `None` on the plate.
    part: Option<ElementId>,
}

/// Where the object `element` belongs to shows: the box corners of each of its solids (every solid
/// its object script makes, `instance/solid`; just `element` when it is no plate part, such as a
/// chain link in Mechanics), each moved with its pose in `pane`.
fn object_corners(state: &AppState, pane: PaneId, element: ElementId) -> Vec<Vec3f> {
    let plate = &state.plate;
    let elements: Vec<ElementId> = match plate.part_of(element) {
        Some(i) => {
            let instance = instance_of(&plate.parts[i].object);
            plate.parts.iter().filter(|p| instance_of(&p.object) == instance).filter_map(|p| p.element).filter(|e| *e == element || state.is_visible(*e)).collect()
        }
        None => vec![element],
    };
    let mut corners = Vec::with_capacity(elements.len() * 8);
    for e in elements {
        let Some(b) = state.scene.element(e).map(|el| el.bounds).filter(|b| !aabb_is_empty(b)) else {
            continue;
        };
        let pose = state.pose_in(pane, e);
        for i in 0..8 {
            let c = vec3(if i & 1 == 0 { b.min.x } else { b.max.x }, if i & 2 == 0 { b.min.y } else { b.max.y }, if i & 4 == 0 { b.min.z } else { b.max.z });
            corners.push(pose.map_or(c, |p| pose_apply(&p, c)));
        }
    }
    corners
}

/// The centre of the object `element` belongs to while the view in `rect` shows it whole
/// ([`FRAMED_VIEW_SHARE`]); `None` when it is larger (the view is zoomed into it) or some of it
/// is behind the eye.
fn framed_centre(state: &AppState, pane: PaneId, rect: Rect, element: ElementId) -> Option<Vec3f> {
    let corners = object_corners(state, pane, element);
    if corners.is_empty() {
        return None;
    }
    let proj = ViewProjector::new(*state.view.camera(pane), rect);
    let (mut lo, mut hi) = (dvec2(f64::INFINITY, f64::INFINITY), dvec2(f64::NEG_INFINITY, f64::NEG_INFINITY));
    let mut world = aabb_empty();
    for c in &corners {
        let at = proj.project(*c)?;
        (lo.x, lo.y, hi.x, hi.y) = (lo.x.min(at.x), lo.y.min(at.y), hi.x.max(at.x), hi.y.max(at.y));
        world = aabb_union_point(&world, *c);
    }
    let size = hi - lo;
    (size.x <= rect.size.x * FRAMED_VIEW_SHARE && size.y <= rect.size.y * FRAMED_VIEW_SHARE).then(|| aabb_center(&world))
}

/// One numpad-orbit step, in the same screen units the drag path uses.
/// A held orbit key's speed once up to it (steps of 15° a second), and how long it takes to
/// get there (seconds).
const HELD_ORBIT_STEPS: f32 = 6.0;
const HELD_ORBIT_RAMP: f64 = 0.35;

fn orbit_step_points() -> f32 {
    (15.0f32).to_radians() / orbit::ORBIT_SENS
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    Orbit,
    Pan,
    Dolly,
}

pub struct Navigator {
    pub pane: PaneId,
    last_aspect: f32,
    last_rect: Rect,
    opening: Option<Aabb>,
    /// The camera was put back from the plate's view file, or kept from the plate before: the
    /// next frame frames the plate if, at this view's own aspect, it sees nothing of it.
    check_camera: bool,
    drag: Option<Drag>,
    /// A primary/secondary button held but not yet dragged past
    /// `DRAG_THRESHOLD_PT`: the emulated three-button mouse (Fab's
    /// option, on by default here — Mac trackpads have no middle button).
    /// Bare LMB drag orbits, Alt+LMB and RMB drag pan, primary+LMB dollies.
    pending: Option<(Drag, DVec2, Option<Press>)>,
    /// Pointer travel waiting for the next frame. Camera transforms consume
    /// this once per frame; input callbacks only add physical pointer delta.
    move_accum: DVec2,
    /// Total travel from `drag_origin`. Re-evaluating from the press camera
    /// makes even trackball motion independent of how frames divide the path.
    drag_total: DVec2,
    drag_origin: Option<Camera>,
    /// The release velocity (points per second): pointer travel per frame, filtered
    /// ([`Self::sample_drag_velocity`]).
    drag_vel: DVec2,
    /// The frame time the velocity filter has come to; None before a drag's first frame.
    vel_time: Option<f64>,
    /// The last frame found the drag's pointer still: the drag asks for no more frames, and the
    /// filter takes the rest's frames that did not come when the pointer moves or lets go.
    resting: bool,
    /// The refresh interval while frames come one after another (seconds): what one frame's
    /// pointer travel spans after a rest.
    cadence: f64,
    /// A coast released from a rest starts at the frame after the release, which slows it by the
    /// rest first: the frame time the rest counts from ([`Self::coast_after_rest`]).
    coast_rest: Option<f64>,
    inertia: Option<(Drag, DVec2)>,
    /// Active two-finger trackpad gesture (`Orbit` or `Pan`) and its decaying momentum envelope
    /// so lifting fingers off a macOS trackpad slows smoothly instead of stopping harshly.
    trackpad_scroll_drag: Option<Drag>,
    trackpad_momentum_energy: f64,
    trackpad_momentum_at: Option<std::time::Instant>,
    /// Ignore trailing OS scroll momentum from a gesture that ended before a glide/stop_motion.
    suppress_scroll_momentum: bool,
    /// Whether a fresh trackpad scroll gesture has begun (`began: true`) since the current glide
    /// started; prevents leftover `Changed`/`Ended` events from a pre-glide gesture from aborting it.
    trackpad_glide_armed: bool,
    /// Frames the navigation asked for after one it took (the description's `nav_frames`).
    frames_asked: u64,
    /// The point the current orbit (drag or coast) turns about.
    pivot: Option<Vec3f>,
    anim: Option<CameraAnim>,
    /// Fab's auto-perspective: orbiting away from an axis view by hand
    /// leaves orthographic behind.
    auto_persp: bool,
    /// Laptops have no numpad; the top-row digits drive the preset views too.
    emulate_numpad: bool,
    /// A primary press that may drag a marquee (`marquee_gesture`), or one being dragged.
    marquee: Option<Marquee>,
    /// The person's last switch of projection: the camera before it and the one it gave. Switched
    /// straight back (the view untouched since), the camera before comes back to the bit: worked
    /// back from the orthographic height in f32 the eye can land a step off.
    switched: Option<(Camera, Camera)>,
    /// The orbit keys held (numpad 4/6/8/2), each with its step's direction: a press turns the
    /// view a step; held on past the step's glide, the view keeps turning, easing up to
    /// `HELD_ORBIT_STEPS` steps a second, until the key comes up.
    held_orbit: Vec<(KeyCode, (f32, f32))>,
    /// When the held orbit began turning on its own (the frame time after the step's glide).
    held_since: Option<f64>,
}

impl Default for Navigator {
    fn default() -> Self {
        Navigator {
            pane: PaneId::PLATE_ZERO,
            last_aspect: 0.0,
            last_rect: Rect::default(),
            opening: None,
            check_camera: false,
            drag: None,
            pending: None,
            move_accum: DVec2::default(),
            drag_total: DVec2::default(),
            drag_origin: None,
            drag_vel: DVec2::default(),
            vel_time: None,
            resting: false,
            cadence: 1.0 / 60.0,
            coast_rest: None,
            inertia: None,
            trackpad_scroll_drag: None,
            trackpad_momentum_energy: 1.0,
            trackpad_momentum_at: None,
            suppress_scroll_momentum: false,
            trackpad_glide_armed: false,
            frames_asked: 0,
            pivot: None,
            anim: None,
            auto_persp: false,
            emulate_numpad: false,
            marquee: None,
            switched: None,
            held_orbit: Vec::new(),
            held_since: None,
        }
    }
}

impl Navigator {
    /// An opening is a layout operation, not an animation from the previous document.
    pub(crate) fn open(&mut self, bounds: Aabb) {
        self.stop_motion();
        self.opening = Some(bounds);
    }

    /// The next frame checks the camera once, at the view's own aspect ([`Self::prepare_frame`]).
    pub(crate) fn check_camera(&mut self) {
        self.check_camera = true;
    }

    /// Called with the viewport's actual rectangle before recording its first picture.
    pub(crate) fn prepare_frame(&mut self, state: &mut AppState, rect: Rect) {
        self.last_rect = rect;
        self.last_aspect = (rect.size.x / rect.size.y) as f32;
        if std::mem::take(&mut self.check_camera) && self.opening.is_none() {
            self.opening = state.restored_frame(self.pane, self.last_aspect);
        }
        if let Some(bounds) = self.opening.take() {
            // The window keeps its projection from one document to the next.
            let mut camera = Camera { ortho: state.view.camera(self.pane).ortho, ..Camera::default() };
            camera.frame_bounds(&bounds, self.last_aspect);
            self.glide(state, camera, 0.0, None);
        }
        // A resin printer's stack hangs from its plate as it prints: while the Slice render
        // mode shows it, the camera turns over (the plate on top), and back after.
        let hang = state.print.resin_hangs();
        let to = self.heading(state);
        if to.hung != hang {
            let mut to = to;
            (to.hung, to.up) = (hang, -to.up);
            let preset = state.view.pane(self.pane).preset;
            self.glide(state, to, ANIM_SLOW, preset);
        }
    }

    /// Where the camera is headed: a glide's end while one is on its way, else where it stands. A
    /// move that builds on the camera (a framing, a preset view, a turn by a step) builds on this,
    /// so one asked during a glide ends where it would after the glide: Frame Selected pressed
    /// during the View: Front glide framed along the glide's direction of the moment, degrees off
    /// the front.
    fn heading(&self, state: &AppState) -> Camera {
        self.anim.as_ref().map_or(*state.view.camera(self.pane), |a| a.to)
    }

    /// Whatever the camera was doing on its own stops.
    /// A drag is in flight and nothing glides: the camera moves only on the pointer's own moves,
    /// each of which redraws the view, so a resting pointer needs no frames.
    pub fn dragging(&self) -> bool {
        self.drag.is_some() && self.anim.is_none() && self.inertia.is_none()
    }

    /// The navigation asks for the next frame: a glide or a coast runs, or a drag has travel to
    /// apply or has not yet found its pointer resting. A drag whose pointer rests asks for none
    /// (it is still in flight: [`NavController::is_animating`]); its next move or release asks.
    pub fn needs_frames(&self) -> bool {
        self.anim.is_some()
            || !self.held_orbit.is_empty()
            || self.inertia.is_some()
            || (self.drag.is_some() && (!self.resting || self.move_accum != DVec2::default()))
    }

    /// Frames the navigation asked for after one it took (the view's description's `nav_frames`).
    pub fn frames_asked(&self) -> u64 {
        self.frames_asked
    }

    pub fn stop_motion(&mut self) {
        self.opening = None;
        self.anim = None;
        self.inertia = None;
        self.coast_rest = None;
        self.trackpad_scroll_drag = None;
        self.trackpad_momentum_energy = 1.0;
        self.trackpad_momentum_at = None;
        self.suppress_scroll_momentum = true;
        self.trackpad_glide_armed = false;
        self.held_orbit.clear();
        self.held_since = None;
    }

    /// The orbit keys held are let go (their release goes elsewhere: the focus or the window
    /// went).
    pub fn release_keys(&mut self) {
        self.held_orbit.clear();
        self.held_since = None;
    }

    fn aspect(&self) -> f32 {
        if self.last_aspect > 0.0 {
            self.last_aspect
        } else {
            16.0 / 9.0
        }
    }

    fn rect_height(&self) -> f32 {
        let h = self.last_rect.size.y as f32;
        if h > 1.0 {
            h
        } else {
            1000.0
        }
    }

    /// Publish navigation to this pane and, when it moved, its link source.
    fn commit(&self, state: &mut AppState, camera: Camera, preset: Option<PresetView>) {
        let pane = state.view.pane_mut(self.pane);
        let write_back = pane.link.source().is_some() && pane.camera != camera;
        pane.camera = camera;
        pane.preset = preset;
        if write_back {
            state.view.write_back(self.pane);
        }
    }

    /// Start (or, with `dur <= 0`, immediately finish) a camera move.
    fn glide(
        &mut self,
        state: &mut AppState,
        to: Camera,
        dur: f32,
        preset: Option<PresetView>,
    ) {
        self.inertia = None;
        self.coast_rest = None;
        self.trackpad_scroll_drag = None;
        self.trackpad_momentum_energy = 1.0;
        self.trackpad_momentum_at = None;
        self.suppress_scroll_momentum = true;
        self.trackpad_glide_armed = false;
        self.drag = None;
        self.drag_origin = None;
        self.pending = None;
        self.move_accum = DVec2::default();
        self.drag_total = DVec2::default();
        self.drag_vel = DVec2::default();
        self.vel_time = None;
        self.resting = false;
        self.pivot = None;
        self.held_orbit.clear();
        self.held_since = None;
        let from = *state.view.camera(self.pane);
        if dur <= 1e-4 {
            self.anim = None;
            self.commit(state, to, preset);
            return;
        }
        // Show the first eased frame as the key is pressed.
        let mut anim = CameraAnim::new(from, to, dur, preset);
        let (camera, done) = anim.step(0.0);
        self.anim = (!done).then_some(anim);
        self.commit(state, camera, preset);
    }
}

fn aabb_of_mm_box(
    min_mm: [f64; 3],
    max_mm: [f64; 3],
    pose: Option<&crate::model::state::Pose>,
) -> Option<Aabb> {
    if !min_mm.iter().chain(max_mm.iter()).all(|v| v.is_finite())
        || min_mm[0] > max_mm[0]
        || min_mm[1] > max_mm[1]
        || min_mm[2] > max_mm[2]
    {
        return None;
    }
    let mut out = aabb_empty();
    for bits in 0..8 {
        let mut p = vec3(
            (if bits & 1 == 0 { min_mm[0] } else { max_mm[0] } * 0.001) as f32,
            (if bits & 2 == 0 { min_mm[1] } else { max_mm[1] } * 0.001) as f32,
            (if bits & 4 == 0 { min_mm[2] } else { max_mm[2] } * 0.001) as f32,
        );
        if let Some(pose) = pose {
            p = crate::model::state::pose_apply(pose, p);
        }
        if p.is_finite() {
            out = aabb_union_point(&out, p);
        }
    }
    (!aabb_is_empty(&out)).then_some(out)
}

/// World-space (metres) bounding box of the active selection, preferring the most specific
/// selected feature first: picked sub-element(s) (face, edge, vertex, feature, body) -> focused /
/// selected feature in the Parts tree -> selected 2D sketch vertices/curves/regions -> selected
/// measurement -> selected 3D object(s) (honouring live poses).
pub fn selected_bounds(state: &AppState) -> Option<Aabb> {
    // 1. Sub-element picks (selected faces, edges, vertices, features, bodies).
    if !state.picks.list.is_empty() {
        let mut b = aabb_empty();
        let mut push_mm = |p: [f64; 3]| {
            if p.iter().all(|v| v.is_finite()) {
                let w = vec3((p[0] * 0.001) as f32, (p[1] * 0.001) as f32, (p[2] * 0.001) as f32);
                if w.is_finite() {
                    b = aabb_union_point(&b, w);
                }
            }
        };
        for pick in state.picks.list.iter() {
            let mut had_geom = false;
            if let Some(surface) = &pick.surface {
                for &pt in &surface.positions {
                    if let Some(q) = crate::tools::picks::on_plate_for(state, &pick.object, Some(&pick.label), pt) {
                        push_mm(q);
                        had_geom = true;
                    }
                }
            }
            for line in pick.outline.iter() {
                for &pt in line {
                    if let Some(q) = crate::tools::picks::on_plate_for(state, &pick.object, Some(&pick.label), pt) {
                        push_mm(q);
                        had_geom = true;
                    }
                }
            }
            if !had_geom {
                if let Some((b_lo, b_hi)) = pick.bounds {
                    for bits in 0..8 {
                        let pt = [
                            if bits & 1 == 0 { b_lo[0] } else { b_hi[0] },
                            if bits & 2 == 0 { b_lo[1] } else { b_hi[1] },
                            if bits & 4 == 0 { b_lo[2] } else { b_hi[2] },
                        ];
                        if let Some(q) = crate::tools::picks::on_plate_for(state, &pick.object, Some(&pick.label), pt) {
                            push_mm(q);
                            had_geom = true;
                        }
                    }
                }
            }
            if !had_geom {
                if let Some((pt, _)) = pick.at {
                    if let Some(q) = crate::tools::picks::on_plate_for(state, &pick.object, Some(&pick.label), pt) {
                        push_mm(q);
                    }
                }
            }
        }
        if !aabb_is_empty(&b) {
            return Some(b);
        }
    }

    // 2. Focused or tree-selected feature in the Parts / Features outliner or viewport.
    if state.scene_state.selection.set.len() <= 1 {
        let focus_owned: Option<String> = state.params.focus.clone().or_else(|| {
            let id = state.source.selected.as_deref()?;
            if let Some(f) = state.source.feature(id) {
                if !f.object.is_empty() {
                    return Some(f.object.clone());
                }
            }
            (!state.source.instance.is_empty()).then(|| format!("{}/{id}", state.source.instance))
        });
        if let Some(focus) = focus_owned.as_deref() {
            let sel_el = state.scene_state.selection.set.iter().next().copied();
            for pp in &state.params.parts {
                let el = state.plate.parts.iter().find(|p| p.object == pp.object).and_then(|p| p.element);
                if let (Some(sel), Some(part_el)) = (sel_el, el) {
                    if part_el != sel {
                        continue;
                    }
                }
                if let Some(ob) = pp.object_box(focus) {
                    let pose = el.and_then(|e| state.scene_state.pose(e));
                    if let Some(b) = aabb_of_mm_box(ob.min, ob.max, pose.as_ref()) {
                        return Some(b);
                    }
                }
            }
            if let Some(area) = state.params.areas.iter().find(|a| a.object == focus) {
                let mut b = aabb_empty();
                for body in area.shown_bodies(&state.params) {
                    for pt in body.positions {
                        if pt.iter().all(|v| v.is_finite()) {
                            let w = vec3((pt[0] * 0.001) as f32, (pt[1] * 0.001) as f32, (pt[2] * 0.001) as f32);
                            if w.is_finite() {
                                b = aabb_union_point(&b, w);
                            }
                        }
                    }
                }
                if !aabb_is_empty(&b) {
                    return Some(b);
                }
            }
        }
    }

    // 3. Selected 2D sketch vertices, curves, text, or overlapping regions/segments.
    if let Some(b) = crate::tools::sketch::selected_bounds_world(state) {
        if !aabb_is_empty(&b) && b.min.is_finite() && b.max.is_finite() {
            return Some(b);
        }
    }

    // 4. Selected measurement.
    if let Some(m) = state.selected_measure.and_then(|i| state.measurements.get(i)) {
        let mut b = aabb_empty();
        for &p in &m.points {
            if p.is_finite() {
                b = aabb_union_point(&b, p);
            }
        }
        if let Some(c) = &m.circle {
            let center = vec3(c.center[0] as f32, c.center[1] as f32, c.center[2] as f32);
            let r = (c.radius as f32).max(0.0);
            if center.is_finite() && r.is_finite() {
                let pad = vec3(r, r, r);
                b = aabb_union(&b, &Aabb { min: center - pad, max: center + pad });
            }
        }
        if !aabb_is_empty(&b) {
            return Some(b);
        }
    }

    // 5. Selected 3D object(s), honouring live poses.
    if !state.scene_state.selection.set.is_empty() {
        let mut b = aabb_empty();
        for &id in &state.scene_state.selection.set {
            let el_bounds = state
                .scene
                .element(id)
                .map(|e| e.bounds)
                .filter(|eb| !aabb_is_empty(eb))
                .or_else(|| {
                    let i = state.plate.part_of(id)?;
                    let p = &state.plate.parts[i];
                    let min = vec3((p.min_mm[0] * 0.001) as f32, (p.min_mm[1] * 0.001) as f32, (p.min_mm[2] * 0.001) as f32);
                    let max = vec3((p.max_mm[0] * 0.001) as f32, (p.max_mm[1] * 0.001) as f32, (p.max_mm[2] * 0.001) as f32);
                    (min.x <= max.x && min.y <= max.y && min.z <= max.z).then_some(Aabb { min, max })
                });
            if let Some(eb) = el_bounds {
                if let Some(pose) = state.scene_state.pose(id) {
                    for bits in 0..8 {
                        let c = vec3(
                            if bits & 1 == 0 { eb.min.x } else { eb.max.x },
                            if bits & 2 == 0 { eb.min.y } else { eb.max.y },
                            if bits & 4 == 0 { eb.min.z } else { eb.max.z },
                        );
                        let p = crate::model::state::pose_apply(&pose, c);
                        if p.is_finite() {
                            b = aabb_union_point(&b, p);
                        }
                    }
                } else {
                    b = aabb_union(&b, &eb);
                }
            }
        }
        if !aabb_is_empty(&b) {
            return Some(b);
        }
    }

    None
}

/// World-space (metres) centre of the active selection, preferring the most specific selected
/// feature first: picked sub-element(s) (face, edge, vertex, feature) -> focused feature ->
/// selected sketch curve/vertices -> selected measurement -> selected 3D object(s) (including live poses).
pub fn selected_orbit_pivot(state: &AppState) -> Option<Vec3f> {
    selected_bounds(state).map(|b| aabb_center(&b))
}

impl Navigator {
    /// Turn to the selection's centre (else the plate's) and orbit about it from where the
    /// camera stands: the way back to orbiting a thing after the pivot ended up next to the eye.
    pub fn orbit_around_selection(&mut self, state: &mut AppState) {
        let centre = selected_orbit_pivot(state).or_else(|| {
            let b = state.scene.bounds;
            (!aabb_is_empty(&b)).then(|| aabb_center(&b))
        });
        let Some(centre) = centre else {
            return;
        };
        let mut to = self.heading(state);
        if (to.eye - centre).length() < orbit::MIN_DISTANCE * 10.0 {
            return;
        }
        to.target = centre;
        let preset = state.view.pane(self.pane).preset;
        self.glide(state, to, ANIM_SLOW, preset);
    }

    fn apply_orbit(&self, cam: &mut Camera, style: OrbitStyle, dx: f32, dy: f32) {
        match style {
            OrbitStyle::Trackball => orbit::orbit_trackball(cam, dx, dy),
            OrbitStyle::Turntable => orbit::orbit_turntable(cam, dx, dy),
        }
    }

    /// Start a drag. An ORBIT picks its pivot ([`Self::orbit_pivot`]); the camera does not move or
    /// turn for it.
    fn begin_drag_at(&mut self, drag: Drag, state: &mut AppState, press: Option<Press>) {
        self.pivot = (drag == Drag::Orbit).then(|| self.orbit_pivot(state, press));
        self.begin_drag(drag, *state.view.camera(self.pane));
    }

    /// What an orbit turns about: always the selected object / feature when something is selected;
    /// otherwise, on an object the view shows whole its centre, on an object zoomed into or the
    /// plate the point pressed, else the plate's centre / look point.
    fn orbit_pivot(&self, state: &AppState, press: Option<Press>) -> Vec3f {
        if let Some(p) = selected_orbit_pivot(state) {
            return p;
        }
        match press.filter(|p| p.point.is_finite()) {
            Some(press) => press.part.and_then(|e| framed_centre(state, self.pane, self.last_rect, e)).unwrap_or(press.point),
            None => {
                let b = state.scene.bounds;
                if aabb_is_empty(&b) {
                    state.view.camera(self.pane).target
                } else {
                    aabb_center(&b)
                }
            }
        }
    }

    /// Orbit `cam` about the current pivot (the look point when there is none).
    fn orbit_cam(&self, cam: &mut Camera, style: OrbitStyle, dx: f32, dy: f32) {
        match self.pivot {
            Some(p) => orbit::orbit_about(cam, p, style, dx, dy),
            None => self.apply_orbit(cam, style, dx, dy),
        }
    }

    fn begin_drag(&mut self, drag: Drag, camera: Camera) {
        self.drag = Some(drag);
        self.drag_origin = Some(camera);
        self.drag_total = DVec2::default();
        self.move_accum = DVec2::default();
        self.drag_vel = DVec2::default();
        self.vel_time = None;
        self.resting = false;
    }

    /// Apply one cumulative drag sample from the camera at pointer-down.
    /// No frame-time term belongs here: these are layout points, not a rate.
    fn apply_drag_total(&self, state: &mut AppState, drag: Drag) {
        let mut cam = self
            .drag_origin
            .unwrap_or_else(|| *state.view.camera(self.pane));
        let dx = self.drag_total.x as f32;
        let dy = self.drag_total.y as f32;
        let preset = state.view.pane(self.pane).preset;
        let keep = match drag {
            Drag::Orbit => {
                self.break_auto_ortho(&mut cam, preset);
                self.orbit_cam(&mut cam, state.view.orbit_style, dx, dy);
                None
            }
            Drag::Pan => {
                orbit::pan(&mut cam, dx, dy, self.rect_height());
                preset
            }
            Drag::Dolly => {
                orbit::dolly(&mut cam, 1.01f32.powf(dy), None);
                preset
            }
        };
        self.commit(state, cam, keep);
    }

    fn flush_drag_motion(&mut self, state: &mut AppState) -> bool {
        let Some(drag) = self.drag else {
            return false;
        };
        let delta = std::mem::take(&mut self.move_accum);
        if delta.x == 0.0 && delta.y == 0.0 {
            return false;
        }
        self.drag_total += delta;
        self.apply_drag_total(state, drag);
        true
    }

    /// Orbiting by hand out of an axis view returns to perspective, exactly
    /// as Fab's auto-perspective preference does.
    fn break_auto_ortho(&self, cam: &mut Camera, preset: Option<PresetView>) {
        if self.auto_persp && preset.is_some() && cam.ortho {
            orbit::set_ortho(cam, false);
        }
    }

    // -----------------------------------------------------------------
    // orbit mode
    // -----------------------------------------------------------------

    fn handle_orbit(
        &mut self,
        cx: &mut Cx,
        input: &ViewportInput,
        state: &mut AppState,
    ) -> InputResponse {
        if state.picks.menu.is_some() {
            self.pending = None;
            if matches!(input.kind, ViewportInputKind::PointerDown { .. } | ViewportInputKind::PointerMove { .. } | ViewportInputKind::PointerUp { .. }) {
                return InputResponse { consumed: true, ..Default::default() };
            }
        }
        match input.kind {
            ViewportInputKind::PointerDown {
                button,
                pos,
                mods,
                tap_count,
            } => {
                self.inertia = None;
                self.trackpad_scroll_drag = None;
                self.trackpad_momentum_energy = 1.0;
                self.trackpad_momentum_at = None;
                self.pivot = None;
                self.pending = None;
                // What the press is on: a part's surface, else the plate's face (drawn or not, so
                // from under the bed too); an orbit picks its pivot from it.
                let press = match input.hit {
                    Some(hit) => Some(Press { point: hit.point, part: Some(hit.element) }),
                    None => state.plate.bed_point(&ViewProjector::new(*state.view.camera(self.pane), input.rect).ray(pos)).map(|point| Press { point, part: None }),
                };
                if crate::tools::annotate::owns_input(state, input) || crate::tools::paint::owns_input(state, input) || crate::tools::sculpt::owns_input(state, input) || crate::tools::array::owns_input(state, input, self.pane) || crate::tools::merge::owns_input(state, input, self.pane) || crate::tools::primitive::owns_input(state, input) || crate::tools::sketch::owns_input(state, input, self.pane) {
                    // A brush press stops camera motion and leaves the drag to the tool.
                    self.anim = None;
                    return InputResponse::default();
                }
                // A marquee in the Select tool (`marquee_gesture`): once the pointer travels; a click
                // without travel stays the tool's, so nothing is consumed here.
                self.marquee = None;
                // (not while the marker, Paint, Sculpt, or Edit shape picks are active: their drags are their own)
                let selecting = state.tool == Tool::Select
                    && !crate::tools::annotate::active(state)
                    && !crate::tools::picks::active(state)
                    && !crate::tools::paint::active(state)
                    && !crate::tools::sculpt::active(state);
                let empty_canvas = input.hit.is_none();
                if button == PointerButton::Primary && tap_count < 2 && marquee_gesture(state.ui.nav, mods, selecting, empty_canvas) {
                    let additive = mods.is_primary() || mods.shift || state.ui.nav == NavScheme::Onshape;
                    self.marquee = Some(Marquee { from: pos, to: pos, additive, active: false });
                    return InputResponse::default();
                }
                // The scheme's drags: a middle press drags at once; a left or right one only once
                // the pointer travels, until then a click for the tool or the context menu, so
                // nothing is consumed here (a second click of a double is the tool's). What the
                // press is on gives the orbit its pivot once it turns into one.
                let held = gesture(state.ui.nav, button, mods, state.tool == Tool::Select);
                if let Some((kind, false)) = held {
                    if button != PointerButton::Primary || tap_count < 2 {
                        self.pending = Some((kind, DVec2::default(), press));
                    }
                }
                if let Some((drag, true)) = held {
                    self.anim = None;
                    self.begin_drag_at(drag, state, press);
                    return InputResponse {
                        consumed: true,
                        redraw: false,
                        cursor: Some(MouseCursor::Grabbing),
                        wants_frames: true,
                        ..Default::default()
                    };
                }
                // Double-click on a surface moves the pivot there without
                // turning the camera. Deliberately *not* consumed: the same
                // click also selects the part. The Force tool's double-click
                // opens a load's editor instead.
                let force = state.force_tool() && state.heatmap_part().is_some();
                let on_text = crate::tools::sketch::double_click_targets_text(state, input.rect, self.pane, pos, input.hit);
                if button == PointerButton::Primary && tap_count >= 2 && !mods.shift && !force && !on_text {
                    if let Some(hit) = input.hit {
                        let mut to = *state.view.camera(self.pane);
                        orbit::recenter(&mut to, hit.point);
                        let preset = state.view.pane(self.pane).preset;
                        self.glide(state, to, ANIM_SLOW, preset);
                        return InputResponse {
                            consumed: false,
                            redraw: true,
                            wants_frames: true,
                            ..Default::default()
                        };
                    }
                }
                InputResponse::default()
            }
            ViewportInputKind::PointerMove { pos, delta, buttons, .. } if self.marquee.is_some() => {
                let Some(m) = self.marquee.as_mut() else { return InputResponse::default() };
                if buttons == 0 {
                    // the release went elsewhere (a menu took it)
                    self.marquee = None;
                    if state.ui.marquee.take().is_some() { crate::ui::redraw(cx, &[ids!(tool_overlay)]); }
                    return InputResponse::default();
                }
                let _ = delta;
                m.to = pos;
                if !m.active && (m.to - m.from).length() < DRAG_THRESHOLD_PT {
                    return InputResponse::default();
                }
                m.active = true;
                state.ui.marquee = Some((self.pane, m.from, m.to));
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                InputResponse { consumed: true, cursor: Some(MouseCursor::Crosshair), ..Default::default() }
            }
            ViewportInputKind::PointerMove { delta, buttons, mods, .. } => {
                let mut initial_delta = None;
                if self.drag.is_none() {
                    if let Some((kind, travel, press)) = self.pending.as_mut() {
                        if buttons == 0 {
                            // The release went elsewhere (a menu took it).
                            self.pending = None;
                            return InputResponse::default();
                        }
                        *travel += delta;
                        let thresh = if crate::tools::picks::active(state) && mods.shift { 8.0 } else { DRAG_THRESHOLD_PT };
                        if travel.length() < thresh {
                            return InputResponse::default();
                        }
                        let (kind, press) = (*kind, *press);
                        initial_delta = Some(*travel);
                        self.pending = None;
                        self.anim = None;
                        self.begin_drag_at(kind, state, press);
                    }
                }
                if self.drag.is_none() {
                    return InputResponse::default();
                }
                // `initial_delta` already contains the threshold-crossing
                // event; established drags add this event here.
                self.move_accum += initial_delta.unwrap_or(delta);
                InputResponse {
                    consumed: true,
                    redraw: false,
                    wants_frames: true,
                    ..Default::default()
                }
            }
            ViewportInputKind::PointerUp { .. } if self.marquee.is_some() => {
                let m = self.marquee.take().expect("a marquee");
                state.ui.marquee = None;
                if !m.active {
                    // no travel: a click, the tool's
                    return InputResponse::default();
                }
                let picked = marquee_pick(state, self.pane, input.rect, &m);
                let picked_splines = crate::tools::sketch::marquee_pick(state, self.pane, input.rect, m.from, m.to, &picked);
                crate::tools::sketch::apply_marquee(cx, state, picked_splines, m.additive);
                cx.action(ShellAction::SelectSet(picked));
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                InputResponse { consumed: true, redraw: true, cursor: Some(MouseCursor::Default), ..Default::default() }
            }
            ViewportInputKind::PointerUp { .. } => {
                self.pending = None;
                self.flush_drag_motion(state);
                let Some(drag) = self.drag.take() else {
                    return InputResponse::default();
                };
                let v = self.drag_vel;
                // A release from a rest: the rest's frames did not come, so the coast slows by
                // them at the next frame ([`Self::coast_after_rest`]), which may stop it.
                self.coast_rest = if self.resting { self.vel_time } else { None };
                self.move_accum = DVec2::default();
                self.drag_total = DVec2::default();
                self.drag_origin = None;
                self.drag_vel = DVec2::default();
                self.vel_time = None;
                self.resting = false;
                let speed = v.length();
                if matches!(drag, Drag::Orbit | Drag::Pan) && speed > INERTIA_START {
                    self.inertia = Some((drag, if self.coast_rest.is_some() { v } else { coast_velocity(v) }));
                }
                if self.inertia.is_none() {
                    self.pivot = None;
                }
                InputResponse {
                    consumed: true,
                    redraw: true,
                    cursor: Some(MouseCursor::Default),
                    wants_frames: self.inertia.is_some(),
                    ..Default::default()
                }
            }
            ViewportInputKind::Scroll { delta, pos, mods, trackpad, began, momentum } => {
                // The brush takes Shift+scroll (its size) and edge-loop mode takes scroll (cut count)
                // before the camera zooms or pans.
                if crate::tools::paint::owns_scroll(state, &mods)
                    || crate::tools::sculpt::owns_scroll(state, &mods)
                    || crate::tools::sketch::owns_scroll(state)
                {
                    return InputResponse::default();
                }
                // Passive OS momentum (e.g. macOS trackpad inertia still draining after a prior
                // orbit/zoom) must never abort an active preset/frame camera glide or drift the
                // camera after a glide or stop_motion ended the previous gesture.
                if momentum {
                    if self.anim.is_some() || self.suppress_scroll_momentum || delta == DVec2::default() {
                        if delta == DVec2::default() {
                            self.suppress_scroll_momentum = false;
                        }
                        self.trackpad_scroll_drag = None;
                        self.trackpad_momentum_energy = 1.0;
                        self.trackpad_momentum_at = None;
                        self.pivot = None;
                        return InputResponse::consumed();
                    }
                } else {
                    if trackpad && began {
                        self.trackpad_glide_armed = true;
                    }
                    // Zero-delta phase boundaries (Touched, Began before travel, Ended) brake
                    // active coasting without cancelling a camera preset/frame animation.
                    if delta == DVec2::default() {
                        if began {
                            if self.anim.is_none() {
                                self.suppress_scroll_momentum = false;
                            }
                            self.inertia = None;
                            self.trackpad_scroll_drag = None;
                            self.trackpad_momentum_energy = 1.0;
                            self.trackpad_momentum_at = None;
                            self.pivot = None;
                        }
                        return InputResponse::consumed();
                    }
                    // Leftover trackpad Changed/Ended events from a gesture that started before
                    // a preset/frame glide must not abort the glide before a fresh gesture begins.
                    if trackpad && self.anim.is_some() && !self.trackpad_glide_armed {
                        return InputResponse::consumed();
                    }
                    self.suppress_scroll_momentum = false;
                }
                let preset = state.view.pane(self.pane).preset;
                let rect_h = input.rect.size.y as f32;
                let mut cam = *state.view.camera(self.pane);
                // Blender's trackpad: two fingers orbit, with Shift pan, with Ctrl zoom (up and
                // down), as their drag would (the content follows the fingers). After fingers lift,
                // native momentum events are softly energy-damped so the orbit eases to rest
                // smoothly without stopping harshly or drifting like a document scroll; touching
                // down again (`began`) brakes it immediately.
                if trackpad && state.ui.nav == NavScheme::Blender && !mods.control {
                    if began {
                        self.inertia = None;
                        self.pivot = None;
                        self.trackpad_scroll_drag = None;
                        self.trackpad_momentum_energy = 1.0;
                        self.trackpad_momentum_at = None;
                    }
                    if momentum {
                        let Some(kind) = self.trackpad_scroll_drag else {
                            return InputResponse::consumed();
                        };
                        let dt = self
                            .trackpad_momentum_at
                            .map_or(1.0 / 60.0, |t| t.elapsed().as_secs_f64().clamp(0.002, 0.05));
                        self.trackpad_momentum_at = Some(std::time::Instant::now());
                        self.trackpad_momentum_energy *= (-dt / TRACKPAD_MOMENTUM_TAU).exp();
                        let scaled = delta * self.trackpad_momentum_energy;
                        if self.trackpad_momentum_energy < TRACKPAD_MOMENTUM_MIN_ENERGY
                            || scaled.length() < TRACKPAD_MOMENTUM_MIN_DELTA
                        {
                            self.trackpad_scroll_drag = None;
                            self.trackpad_momentum_at = None;
                            self.pivot = None;
                            return InputResponse::consumed();
                        }
                        self.inertia = None;
                        let (dx, dy) = (-scaled.x as f32, -scaled.y as f32);
                        match kind {
                            Drag::Pan => {
                                self.pivot = None;
                                orbit::pan(&mut cam, dx, dy, rect_h);
                                self.commit(state, cam, preset);
                            }
                            _ => {
                                self.break_auto_ortho(&mut cam, preset);
                                self.orbit_cam(&mut cam, state.view.orbit_style, dx, dy);
                                self.commit(state, cam, None);
                            }
                        }
                        return InputResponse::consumed();
                    }
                    self.inertia = None;
                    self.anim = None;
                    let (dx, dy) = (-delta.x as f32, -delta.y as f32);
                    self.trackpad_momentum_energy = 1.0;
                    self.trackpad_momentum_at = None;
                    if mods.shift {
                        self.trackpad_scroll_drag = Some(Drag::Pan);
                        self.pivot = None;
                        orbit::pan(&mut cam, dx, dy, rect_h);
                        self.commit(state, cam, preset);
                    } else {
                        self.trackpad_scroll_drag = Some(Drag::Orbit);
                        if self.pivot.is_none() {
                            let press = input.hit.map(|h| Press { point: h.point, part: Some(h.element) });
                            self.pivot = Some(self.orbit_pivot(state, press));
                        }
                        self.break_auto_ortho(&mut cam, preset);
                        self.orbit_cam(&mut cam, state.view.orbit_style, dx, dy);
                        self.commit(state, cam, None);
                    }
                    return InputResponse::consumed();
                }
                self.trackpad_scroll_drag = None;
                self.trackpad_momentum_energy = 1.0;
                self.trackpad_momentum_at = None;
                self.pivot = None;
                if trackpad && momentum && state.ui.nav == NavScheme::Blender {
                    return InputResponse::consumed();
                }
                // (Blender's Ctrl+two fingers: the zoom below, up and down)
                let blender_zoom = trackpad && mods.control && state.ui.nav == NavScheme::Blender;
                if mods.shift && !blender_zoom {
                    self.inertia = None;
                    self.anim = None;
                    orbit::pan(&mut cam, 0.0, -delta.y as f32, rect_h);
                } else if mods.control && !blender_zoom {
                    self.inertia = None;
                    self.anim = None;
                    orbit::pan(&mut cam, -delta.y as f32, 0.0, rect_h);
                } else {
                    // Positive scroll is away from the model, everywhere in
                    // this repo. Dolly about a point on the cursor ray, which
                    // leaves that point on exactly the same pixel.
                    // (Settings' Invert zoom wheel turns it round)
                    let dy = if state.ui.invert_wheel { -delta.y } else { delta.y };
                    let steps = (dy as f32 / 80.0).clamp(-1.5, 1.5);
                    if steps.abs() < 1e-4 {
                        return InputResponse::default();
                    }
                    self.inertia = None;
                    self.anim = None;
                    let anchor = match input.hit {
                        Some(hit) => hit.point,
                        None => {
                            let proj = ViewProjector::new(cam, input.rect);
                            orbit::anchor_on_pivot_plane(&cam, &proj.ray(pos))
                        }
                    };
                    orbit::dolly(&mut cam, 1.25f32.powf(steps), Some(anchor));
                }
                self.commit(state, cam, preset);
                InputResponse::consumed()
            }
            // A pinch zooms about the point under the fingers, in every scheme: spread, nearer.
            ViewportInputKind::Pinch { scale, pos } => {
                if !(scale.is_finite() && scale > 0.0) || (scale - 1.0).abs() < 1e-6 {
                    return InputResponse::consumed();
                }
                self.inertia = None;
                self.trackpad_scroll_drag = None;
                self.trackpad_momentum_energy = 1.0;
                self.trackpad_momentum_at = None;
                self.pivot = None;
                self.anim = None;
                let preset = state.view.pane(self.pane).preset;
                let mut cam = *state.view.camera(self.pane);
                let anchor = match input.hit {
                    Some(hit) => hit.point,
                    None => orbit::anchor_on_pivot_plane(&cam, &ViewProjector::new(cam, input.rect).ray(pos)),
                };
                orbit::dolly(&mut cam, (1.0 / scale) as f32, Some(anchor));
                self.commit(state, cam, preset);
                InputResponse::consumed()
            }
            ViewportInputKind::KeyDown { key, mods, repeat } => {
                if crate::tools::creation_text_active() {
                    return InputResponse::default();
                }
                self.handle_orbit_key(cx, state, key, mods, repeat)
            }
            ViewportInputKind::KeyUp { key, .. } => {
                let held = self.held_orbit.len();
                self.held_orbit.retain(|(k, _)| *k != key);
                if self.held_orbit.is_empty() {
                    self.held_since = None;
                }
                InputResponse { consumed: held != self.held_orbit.len(), ..Default::default() }
            }
            _ => InputResponse::default(),
        }
    }

    fn handle_orbit_key(
        &mut self,
        cx: &mut Cx,
        state: &mut AppState,
        key: KeyCode,
        mods: KeyModifiers,
        repeat: bool,
    ) -> InputResponse {
        if repeat {
            // Held preset or orbit keys would fight their own animation / held-orbit loop;
            // still consume them so OS repeats do not leak to other handlers.
            let handled = !mods.logo && !mods.alt && !mods.shift
                && (self.preset_for_key(key, mods).is_some()
                    || (!mods.control && self.orbit_step_for_key(key).is_some()));
            return InputResponse { consumed: handled, ..Default::default() };
        }
        // Shift+O: orbit around the selection (else the plate) from where the camera is.
        if key == KeyCode::KeyO && mods.shift && !mods.logo && !mods.alt && !mods.control {
            self.orbit_around_selection(state);
            return InputResponse {
                consumed: true,
                redraw: true,
                wants_frames: true,
                ..Default::default()
            };
        }
        if mods.logo || mods.alt || mods.shift {
            return InputResponse::default();
        }
        if let Some(preset) = self.preset_for_key(key, mods) {
            self.preset(cx, state, preset, true);
            return InputResponse {
                consumed: true,
                redraw: true,
                wants_frames: true,
                ..Default::default()
            };
        }
        if mods.control {
            return InputResponse::default();
        }
        if let Some((dx, dy)) = self.orbit_step_for_key(key) {
            // 4 and 6 turn the view about its own vertical axis, 8 and 2 about its own horizontal
            // one: the screen's axes, whatever the drag's orbit style (a turntable's step from
            // the top view spins the plate instead)
            let preset = state.view.pane(self.pane).preset;
            let mut to = self.heading(state);
            self.break_auto_ortho(&mut to, preset);
            if let Some(pivot) = selected_orbit_pivot(state) {
                orbit::orbit_about(&mut to, pivot, OrbitStyle::Trackball, dx, dy);
            } else {
                orbit::orbit_trackball(&mut to, dx, dy);
            }
            let held = self.held_orbit.clone();
            self.glide(state, to, ANIM_FAST, None);
            self.held_orbit = held;
            if !self.held_orbit.iter().any(|(k, _)| *k == key) {
                self.held_orbit.push((key, (dx, dy)));
            }
            return InputResponse {
                consumed: true,
                redraw: true,
                wants_frames: true,
                ..Default::default()
            };
        }
        match key {
            KeyCode::Numpad5 | KeyCode::Key5 if self.numpad_key(key) => {
                let ortho = !state.view.camera(self.pane).ortho;
                self.set_ortho(cx, state, ortho);
                InputResponse::consumed()
            }
            KeyCode::Home => {
                let b = state.frame_all_bounds_in(self.pane);
                self.frame(cx, state, b, true);
                InputResponse {
                    consumed: true,
                    redraw: true,
                    wants_frames: true,
                    ..Default::default()
                }
            }
            KeyCode::Period | KeyCode::NumpadDecimal => {
                let b = state
                    .selection_bounds()
                    .unwrap_or_else(|| state.frame_all_bounds_in(self.pane));
                self.frame(cx, state, b, true);
                state.request_parts_reveal();
                cx.redraw_all();
                InputResponse {
                    consumed: true,
                    redraw: true,
                    wants_frames: true,
                    ..Default::default()
                }
            }
            _ => InputResponse::default(),
        }
    }

    /// True when this key counts as its numpad twin (top-row emulation).
    fn numpad_key(&self, key: KeyCode) -> bool {
        match key {
            KeyCode::Numpad0
            | KeyCode::Numpad1
            | KeyCode::Numpad2
            | KeyCode::Numpad3
            | KeyCode::Numpad4
            | KeyCode::Numpad5
            | KeyCode::Numpad6
            | KeyCode::Numpad7
            | KeyCode::Numpad8
            | KeyCode::Numpad9 => true,
            KeyCode::Key0
            | KeyCode::Key1
            | KeyCode::Key2
            | KeyCode::Key3
            | KeyCode::Key4
            | KeyCode::Key5
            | KeyCode::Key6
            | KeyCode::Key7
            | KeyCode::Key8
            | KeyCode::Key9 => self.emulate_numpad,
            _ => false,
        }
    }

    fn preset_for_key(&self, key: KeyCode, mods: KeyModifiers) -> Option<PresetView> {
        if !self.numpad_key(key) || mods.logo || mods.alt || mods.shift {
            return None;
        }
        let flip = mods.control;
        match key {
            KeyCode::Numpad1 | KeyCode::Key1 => Some(if flip {
                PresetView::Back
            } else {
                PresetView::Front
            }),
            KeyCode::Numpad3 | KeyCode::Key3 => Some(if flip {
                PresetView::Left
            } else {
                PresetView::Right
            }),
            KeyCode::Numpad7 | KeyCode::Key7 => Some(if flip {
                PresetView::Bottom
            } else {
                PresetView::Top
            }),
            KeyCode::Numpad9 | KeyCode::Key9 if !mods.control => Some(PresetView::Isometric),
            _ => None,
        }
    }

    fn orbit_step_for_key(&self, key: KeyCode) -> Option<(f32, f32)> {
        if !self.numpad_key(key) {
            return None;
        }
        let s = orbit_step_points();
        match key {
            KeyCode::Numpad4 | KeyCode::Key4 => Some((-s, 0.0)),
            KeyCode::Numpad6 | KeyCode::Key6 => Some((s, 0.0)),
            KeyCode::Numpad8 | KeyCode::Key8 => Some((0.0, -s)),
            KeyCode::Numpad2 | KeyCode::Key2 => Some((0.0, s)),
            _ => None,
        }
    }

    // -----------------------------------------------------------------
    // per-frame
    // -----------------------------------------------------------------

    /// One frame's pointer travel (`accum`) into the release velocity. Exponential filtering is
    /// cadence-independent (0.5 blend at 60 Hz, with the equivalent blend at other rates), and a
    /// frame without travel pulls the velocity toward zero. A resting pointer asks for no frames,
    /// so when frames come again (the pointer moves, or something else draws) the filter first
    /// takes the rest's frames that did not come, as it would have one by one, and the travel
    /// spans the last of them (one refresh interval).
    fn sample_drag_velocity(&mut self, accum: DVec2, dt: f32, time: f64) {
        let dt = match self.vel_time.map(|from| (time - from).max(0.0)) {
            Some(span) if self.resting => {
                let step = span.min(self.cadence);
                self.drag_vel *= rest_decay(span - step);
                step
            }
            Some(_) => {
                if dt > 1e-4 {
                    self.cadence = dt as f64;
                }
                dt as f64
            }
            None => dt as f64,
        };
        if dt > 1e-4 {
            let inst = accum / dt;
            self.drag_vel += (inst - self.drag_vel) * (1.0 - rest_decay(dt));
        }
        self.vel_time = Some(time);
        self.resting = accum == DVec2::default();
    }

    /// A coast released from a rest (`coast_rest`), at the first frame after the release: the
    /// rest's frames before the release slow it as the filter would have (the rest ends a refresh
    /// interval before this frame); too slow then, it does not coast. Returns the step this frame
    /// takes: one refresh interval, not the time since the frame before the rest.
    fn coast_after_rest(&mut self, time: f64, dt: f32) -> f32 {
        let Some(from) = self.coast_rest.take() else { return dt };
        let Some((drag, v)) = self.inertia else { return dt };
        let v = v * rest_decay((time - from - self.cadence).max(0.0));
        if v.length() > INERTIA_START {
            self.inertia = Some((drag, coast_velocity(v)));
        } else {
            self.inertia = None;
            self.pivot = None;
        }
        dt.min(self.cadence as f32)
    }

    fn tick(&mut self, state: &mut AppState, dt: f32, time: f64) -> InputResponse {
        let mut dt = dt.clamp(0.0, 0.1);
        let mut redraw = false;
        let mut wants = false;

        // Camera motion consumes physical pointer travel once. Frame time is
        // used only to estimate release velocity, never to scale the drag.
        if self.drag.is_some() {
            let accum = self.move_accum;
            if self.flush_drag_motion(state) {
                redraw = true;
            }
            self.sample_drag_velocity(accum, dt, time);
            // A resting pointer asks for no frames: its next move or its release asks again.
            wants = !self.resting;
        }
        dt = self.coast_after_rest(time, dt);

        if let Some(anim) = &mut self.anim {
            let (cam, done) = anim.step(dt);
            let preset = anim.preset;
            self.commit(state, cam, preset);
            if done {
                self.anim = None;
                if !self.held_orbit.is_empty() {
                    wants = true;
                }
            } else {
                wants = true;
            }
            redraw = true;
        } else if !self.held_orbit.is_empty() && self.drag.is_none() {
            // an orbit key held past its step: the view keeps turning, easing up to speed
            let since = *self.held_since.get_or_insert(time);
            let ramp = ((time - since) / HELD_ORBIT_RAMP).clamp(0.0, 1.0) as f32;
            let ease = ramp * ramp * (3.0 - 2.0 * ramp);
            let sign0 = |v: f32| if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { 0.0 };
            let (dx, dy) = self
                .held_orbit
                .iter()
                .fold((0.0f32, 0.0f32), |(x, y), (_, (dx, dy))| (x + sign0(*dx), y + sign0(*dy)));
            if dx != 0.0 || dy != 0.0 {
                let rate = orbit_step_points() * HELD_ORBIT_STEPS * ease * dt;
                let preset = state.view.pane(self.pane).preset;
                let mut cam = *state.view.camera(self.pane);
                self.break_auto_ortho(&mut cam, preset);
                if let Some(pivot) = selected_orbit_pivot(state) {
                    orbit::orbit_about(&mut cam, pivot, OrbitStyle::Trackball, dx * rate, dy * rate);
                } else {
                    orbit::orbit_trackball(&mut cam, dx * rate, dy * rate);
                }
                self.commit(state, cam, None);
                redraw = true;
            }
            wants = true;
        } else if let Some((drag, vel)) = self.inertia {
            let step = vel * dt as f64;
            let style = state.view.orbit_style;
            let preset = state.view.pane(self.pane).preset;
            let rect_h = self.rect_height();
            let mut cam = *state.view.camera(self.pane);
            let keep = match drag {
                Drag::Orbit => {
                    self.break_auto_ortho(&mut cam, preset);
                    self.orbit_cam(&mut cam, style, step.x as f32, step.y as f32);
                    None
                }
                _ => {
                    orbit::pan(&mut cam, step.x as f32, step.y as f32, rect_h);
                    preset
                }
            };
            self.commit(state, cam, keep);
            let decay = (-dt / INERTIA_TAU).exp() as f64;
            let next = vel * decay;
            if next.length() < INERTIA_MIN {
                self.inertia = None;
                self.pivot = None;
            } else {
                self.inertia = Some((drag, next));
                wants = true;
            }
            redraw = true;
        }

        if wants || self.needs_frames() {
            self.frames_asked += 1;
        }
        InputResponse {
            consumed: false,
            redraw,
            wants_frames: wants,
            ..Default::default()
        }
    }
}

/// What the release-velocity filter keeps of the velocity over `secs` without pointer travel:
/// half per frame at 60 Hz.
fn rest_decay(secs: f64) -> f64 {
    let tau = (1.0f64 / 60.0) / std::f64::consts::LN_2;
    (-secs / tau).exp()
}

/// A release velocity as a coast takes it: at most `INERTIA_MAX`.
fn coast_velocity(v: DVec2) -> DVec2 {
    let speed = v.length();
    if speed > INERTIA_MAX { v * (INERTIA_MAX / speed) } else { v }
}

impl NavController for Navigator {
    fn handle(&mut self, cx: &mut Cx, input: &ViewportInput, state: &mut AppState) -> InputResponse {
        self.last_rect = input.rect;
        if input.rect.size.y > 1.0 {
            self.last_aspect = (input.rect.size.x / input.rect.size.y) as f32;
        }
        match input.kind {
            // Escape lets go of a marquee being dragged.
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } if self.marquee.is_some_and(|m| m.active) => {
                self.marquee = None;
                state.ui.marquee = None;
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                InputResponse { consumed: true, cursor: Some(MouseCursor::Default), ..Default::default() }
            }
            // Escape stops any glide or drag in flight.
            ViewportInputKind::KeyDown { key: KeyCode::Escape, .. } if self.is_animating() => {
                self.anim = None;
                self.inertia = None;
                self.trackpad_scroll_drag = None;
                self.trackpad_momentum_energy = 1.0;
                self.trackpad_momentum_at = None;
                self.drag = None;
                self.drag_origin = None;
                self.move_accum = DVec2::default();
                self.pivot = None;
                InputResponse {
                    consumed: true,
                    redraw: true,
                    cursor: Some(MouseCursor::Default),
                    ..Default::default()
                }
            }
            ViewportInputKind::Frame { dt, time } => self.tick(state, dt, time),
            _ => self.handle_orbit(cx, input, state),
        }
    }

    fn frame(
        &mut self,
        _cx: &mut Cx,
        state: &mut AppState,
        bounds: Aabb,
        animate: bool,
    ) {
        if aabb_is_empty(&bounds) {
            return;
        }
        let aspect = self.aspect();
        let preset = state.view.pane(self.pane).preset;
        let mut to = self.heading(state);
        to.frame_bounds(&bounds, aspect);
        // Keep clip planes wide enough for the whole scene so framing a small feature on a large
        // object never slices away the surrounding geometry in orthographic or perspective views.
        let clip = aabb_union(&bounds, &state.scene.bounds);
        if !aabb_is_empty(&clip) {
            to.fit_clip_planes(&clip, aspect);
        }
        self.glide(
            state,
            to,
            if animate { ANIM_SLOW } else { 0.0 },
            preset,
        );
    }

    fn preset(
        &mut self,
        _cx: &mut Cx,
        state: &mut AppState,
        preset: PresetView,
        animate: bool,
    ) {
        let cam = self.heading(state);
        let was = state.view.pane(self.pane).preset;
        let mut to = orbit::preset_camera(&cam, preset, self.auto_persp);
        // Auto-perspective the other way round: leaving an axis view for a
        // free angle gives the perspective back, but only when it was the
        // axis view that took it away — a deliberate `5` is left alone.
        if self.auto_persp
            && preset == PresetView::Isometric
            && to.ortho
            && matches!(was, Some(p) if p != PresetView::Isometric)
        {
            orbit::set_ortho(&mut to, false);
        }
        self.glide(
            state,
            to,
            if animate { ANIM_SLOW } else { 0.0 },
            Some(preset),
        );
    }

    fn frame_from(&mut self, _cx: &mut Cx, state: &mut AppState, bounds: Aabb, look: Vec3f, up: Vec3f) {
        if aabb_is_empty(&bounds) {
            return;
        }
        let mut to = self.heading(state);
        to.eye = to.target - look.normalize() * to.distance().clamp(orbit::MIN_DISTANCE, orbit::MAX_DISTANCE);
        to.up = up;
        to.frame_bounds(&bounds, self.aspect());
        self.glide(state, to, ANIM_SLOW, None);
    }

    /// The person's choice of projection (View › Orthographic, its key, the view bar's button):
    /// kept for the next start, the camera fitted to the scene at once, so a pick before the next
    /// frame starts behind it too. Switched straight back, the view is the one before, exactly
    /// ([`Self::switched`]). Cost: one camera copied and compared per switch.
    fn set_ortho(&mut self, _cx: &mut Cx, state: &mut AppState, ortho: bool) {
        let preset = state.view.pane(self.pane).preset;
        let was = *state.view.camera(self.pane);
        if was.ortho == ortho {
            return;
        }
        // the clip planes aside, as each frame fits them
        let untouched = |a: &Camera, b: &Camera| Camera { near: b.near, far: b.far, ..*a } == *b;
        let mut cam = match self.switched.take() {
            Some((before, gave)) if before.ortho == ortho && untouched(&gave, &was) => before,
            _ => {
                let mut cam = was;
                orbit::set_ortho(&mut cam, ortho);
                cam
            }
        };
        cam.fit_clip_planes(&state.scene.bounds, self.aspect());
        self.switched = Some((was, cam));
        crate::view_prefs::save_ortho(ortho);
        // A glide on its way goes on in the new projection: its next step would take the old
        // one back. Else the projection changes in a glide of its own (a narrowing perspective
        // between the two: `orbit::lerp_camera`).
        if let Some(anim) = &mut self.anim {
            orbit::set_ortho(&mut anim.from, ortho);
            orbit::set_ortho(&mut anim.to, ortho);
            self.commit(state, cam, preset);
        } else {
            self.glide(state, cam, ANIM_SLOW, preset);
        }
    }

    fn orbit_by(&mut self, _cx: &mut Cx, state: &mut AppState, dx: f32, dy: f32) {
        self.anim = None;
        let style = state.view.orbit_style;
        let preset = state.view.pane(self.pane).preset;
        let mut cam = *state.view.camera(self.pane);
        self.break_auto_ortho(&mut cam, preset);
        if let Some(pivot) = selected_orbit_pivot(state) {
            orbit::orbit_about(&mut cam, pivot, style, dx, dy);
        } else {
            self.apply_orbit(&mut cam, style, dx, dy);
        }
        self.commit(state, cam, None);
    }

    fn is_animating(&self) -> bool {
        self.anim.is_some() || self.inertia.is_some() || self.drag.is_some()
    }
}
script_mod! {
    use mod.prelude.fab.*
    #(gizmo::script_mod(vm))
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
