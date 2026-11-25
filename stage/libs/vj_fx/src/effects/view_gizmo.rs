//! THE VIEW OVERRIDE and the gizmo math that edits it.
//!
//! A performer can turn, move and scale the picture of any effect that
//! renders through a camera. The override is five numbers kept by the host
//! (per deck): a rotation of the SCENE about the camera's target, expressed
//! in the stock camera's own axes (yaw about its up, pitch about its side,
//! roll about its line of sight), then a pan in camera space measured in
//! eye-to-target distances. It lands after the document camera and the host
//! zoom are known ([`override_pose`]), so every engine rig (orbit, front,
//! fly, crawl, the tunnel's path, the text engine's own) turns the same way
//! and everything a shader derives from the pass camera follows. Identity
//! is the stock picture bit for bit: the pose is handed back untouched.
//! SCALE is not part of the override: it is the deck's ZOOM knob, one value
//! the gizmo's scale handle and the dolly arrow move ([`GizmoEdit::ZoomKnob`]).
//!
//! THE GIZMO (pure geometry, no drawing here): three rings, one per local
//! axis of the turned scene, so the rings turn with the view; three short
//! arrows for the camera-space pan (x, y) and the dolly (z = the zoom knob);
//! a small square scale handle on the outer ring's corner. The rings and
//! arrows are drawn as seen from a fixed oblique viewpoint
//! ([`GIZMO_TILT_PITCH`], [`GIZMO_TILT_YAW`]) — seen straight down the
//! camera axis two rings would collapse into lines. Screen coordinates are
//! the monitor's layout points, y down.
//!
//! THE FLAT VIEW (an effect without a camera, `VjFxView::is_2d`): three of
//! the same numbers and the same ZOOM, read in the picture's plane. `roll`
//! turns the effect, the pan moves it and the zoom scales it, on the uv the
//! effect draws at ([`flat_view_uv`]; drawn as [`flat_tiles`], so a kit's
//! shaders run unchanged). Its gizmo is a ring (turn), a corner
//! square (scale) and the monitor itself (a drag anywhere else moves), with
//! the effect's own frame outlined where the view puts it
//! ([`flat_gizmo_geometry`], [`flat_gizmo_hit`], [`flat_gizmo_drag`]).

use super::engines::CamPose;
use super::view::{ZOOM_MAX, ZOOM_MIN};
use makepad_widgets::*;
use std::f64::consts::{PI, TAU};

/// The pan's reach, in eye-to-target distances, either way.
pub const PAN_LIMIT: f32 = 2.0;
/// The oblique viewpoint the gizmo is drawn from: the camera-space frame is
/// turned by this yaw, then this pitch (radians), so the rings read as
/// ellipses and the dolly arrow points down-left, toward the viewer.
pub const GIZMO_TILT_PITCH: f64 = 0.35;
pub const GIZMO_TILT_YAW: f64 = -0.45;
/// Ring radii as a multiple of the gizmo radius: the line-of-sight ring
/// (z) is the outer one.
pub const RING_RADIUS_XY: f64 = 1.0;
pub const RING_RADIUS_Z: f64 = 1.12;
/// Segments per ring polyline (the polyline closes: segments + 1 points).
pub const RING_SEGMENTS: usize = 64;
/// Arrow length as a multiple of the gizmo radius (before the tilt
/// shortens the ones that lean toward the viewer).
pub const ARROW_LENGTH: f64 = 0.55;
/// Default pick tolerance in layout points.
pub const HIT_TOLERANCE: f64 = 7.0;
/// The ZOOM knob's stock position (1x).
pub const ZOOM_KNOB_STOCK: f32 = 0.5;

/// THE VIEW OVERRIDE: radians for the turn, eye-to-target distances for the
/// pan. `Default` is identity.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewOverride {
    /// Scene turn about the camera's up axis (positive: the near side of
    /// the scene swings right).
    pub yaw: f32,
    /// Scene turn about the camera's side axis (positive: the top tips
    /// toward the viewer, the near side swings down).
    pub pitch: f32,
    /// Scene turn about the line of sight (positive: counterclockwise).
    pub roll: f32,
    /// Camera-space pan (positive: the scene moves right), in eye-to-target
    /// distances.
    pub pan_x: f32,
    /// Camera-space pan (positive: the scene moves up).
    pub pan_y: f32,
}

type V3 = [f64; 3];
type M3 = [[f64; 3]; 3];

const EX: V3 = [1.0, 0.0, 0.0];
const EY: V3 = [0.0, 1.0, 0.0];
const EZ: V3 = [0.0, 0.0, 1.0];
/// The identity turn, what the tests hold a composed turn against.
#[cfg(test)]
const M_ID: M3 = [EX, EY, EZ];

fn rot_x(a: f64) -> M3 {
    let (s, c) = a.sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

fn rot_y(a: f64) -> M3 {
    let (s, c) = a.sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}

fn rot_z(a: f64) -> M3 {
    let (s, c) = a.sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

fn mm(a: &M3, b: &M3) -> M3 {
    let mut o = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            o[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    o
}

fn mv(m: &M3, v: V3) -> V3 {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// An angle wrapped into [-pi, pi); a non-finite one is 0.
pub fn wrap_angle(a: f32) -> f32 {
    if !a.is_finite() {
        return 0.0;
    }
    let a = a as f64;
    ((a + PI).rem_euclid(TAU) - PI) as f32
}

impl ViewOverride {
    pub const IDENTITY: ViewOverride =
        ViewOverride { yaw: 0.0, pitch: 0.0, roll: 0.0, pan_x: 0.0, pan_y: 0.0 };

    /// True when the override leaves the picture as stock (every field
    /// within 1e-6 of zero; such an override is not applied at all).
    pub fn is_identity(&self) -> bool {
        [self.yaw, self.pitch, self.roll, self.pan_x, self.pan_y]
            .iter()
            .all(|v| v.abs() <= 1e-6)
    }

    /// Angles wrapped into [-pi, pi), pans clamped to [`PAN_LIMIT`], and
    /// anything non-finite back to zero.
    pub fn sanitized(self) -> ViewOverride {
        let pan = |v: f32| if v.is_finite() { v.clamp(-PAN_LIMIT, PAN_LIMIT) } else { 0.0 };
        ViewOverride {
            yaw: wrap_angle(self.yaw),
            pitch: wrap_angle(self.pitch),
            roll: wrap_angle(self.roll),
            pan_x: pan(self.pan_x),
            pan_y: pan(self.pan_y),
        }
    }

    /// The scene turn as a camera-space rotation: roll after pitch after
    /// yaw (`Rz(roll) * Rx(pitch) * Ry(yaw)`), row-major.
    fn rotation(&self) -> M3 {
        let rzx = mm(&rot_z(self.roll as f64), &rot_x(self.pitch as f64));
        mm(&rzx, &rot_y(self.yaw as f64))
    }

    /// The same turn read back from a rotation (the inverse of
    /// [`Self::rotation`]); pitch comes back in [-pi/2, pi/2], the pan is
    /// carried over.
    fn with_rotation(&self, m: &M3) -> ViewOverride {
        let sp = m[2][1].clamp(-1.0, 1.0);
        let pitch = sp.asin();
        let (yaw, roll) = if sp.abs() < 1.0 - 1e-9 {
            ((-m[2][0]).atan2(m[2][2]), (-m[0][1]).atan2(m[1][1]))
        } else {
            // Straight up or down: yaw and roll turn about the same axis;
            // all of it goes to yaw.
            (m[0][2].atan2(m[0][0]), 0.0)
        };
        ViewOverride {
            yaw: yaw as f32,
            pitch: pitch as f32,
            roll: roll as f32,
            pan_x: self.pan_x,
            pan_y: self.pan_y,
        }
        .sanitized()
    }
}

/// The deck's view is at its default: no turn, no pan, the ZOOM knob at
/// its stock centre. The host shows its RESET button whenever this is false.
pub fn view_is_default(over: &ViewOverride, zoom_knob: f32) -> bool {
    over.is_identity() && (zoom_knob - ZOOM_KNOB_STOCK).abs() <= 1e-4
}

/// ZOOM knob position → view zoom; the same law as the console's
/// `FxSlots::zoom_scale` (centre = 1x, left out to 0.5x, right in to 2x).
pub fn zoom_knob_scale(knob: f32) -> f32 {
    let knob = if knob.is_finite() { knob.clamp(0.0, 1.0) } else { ZOOM_KNOB_STOCK };
    2.0f32.powf((knob - 0.5) * 2.0)
}

fn v3(v: Vec3f) -> V3 {
    [v.x as f64, v.y as f64, v.z as f64]
}

fn f3(v: V3) -> Vec3f {
    vec3f(v[0] as f32, v[1] as f32, v[2] as f32)
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: V3) -> Option<V3> {
    let l = dot(a, a).sqrt();
    if l.is_finite() && l > 1e-12 {
        Some([a[0] / l, a[1] / l, a[2] / l])
    } else {
        None
    }
}

/// THE OVERRIDDEN CAMERA: the stock pose (eye, target, fov) with its up
/// vector, turned and panned by `over`. Returns the new pose and the up
/// vector to build the view with (`Mat4f::look_at(eye, target, up)`); the
/// lens is untouched. Identity (or a degenerate stock pose) hands back
/// exactly what came in.
///
/// Turning the scene by R about the target (in the camera's axes) is the
/// camera turning by R⁻¹ about it: the eye goes to `target + d * B Rᵀ ez`
/// and the up to `B Rᵀ ey` (B = the stock camera basis side, up, back).
/// The pan then slides eye and target together along the new side and up
/// by `-pan * d`, so the scene moves by `+pan * d` in camera space.
pub fn override_pose(pose: CamPose, up: Vec3f, over: &ViewOverride) -> (CamPose, Vec3f) {
    if over.is_identity() {
        return (pose, up);
    }
    let over = over.sanitized();
    let eye = v3(pose.eye);
    let target = v3(pose.target);
    let back = [eye[0] - target[0], eye[1] - target[1], eye[2] - target[2]];
    let d = dot(back, back).sqrt();
    // The same basis `Mat4f::look_at` builds.
    let (Some(bz), true) = (norm(back), d.is_finite() && d > 1e-9) else {
        return (pose, up);
    };
    let forward = [-bz[0], -bz[1], -bz[2]];
    let Some(side) = norm(cross(forward, v3(up))) else {
        return (pose, up);
    };
    let upc = cross(side, forward);
    let r = over.rotation();
    // Camera-space vector c → world: B c.
    let world = |c: V3| -> V3 {
        [
            side[0] * c[0] + upc[0] * c[1] + bz[0] * c[2],
            side[1] * c[0] + upc[1] * c[1] + bz[1] * c[2],
            side[2] * c[0] + upc[2] * c[1] + bz[2] * c[2],
        ]
    };
    // Rᵀ e_i = row i of R.
    let side2 = world(r[0]);
    let up2 = world(r[1]);
    let back2 = world(r[2]);
    let px = over.pan_x as f64 * d;
    let py = over.pan_y as f64 * d;
    let shift = [
        side2[0] * px + up2[0] * py,
        side2[1] * px + up2[1] * py,
        side2[2] * px + up2[2] * py,
    ];
    let target2 = [target[0] - shift[0], target[1] - shift[1], target[2] - shift[2]];
    let eye2 = [
        target2[0] + back2[0] * d,
        target2[1] + back2[1] * d,
        target2[2] + back2[2] * d,
    ];
    (CamPose { eye: f3(eye2), target: f3(target2), fov: pose.fov }, f3(up2))
}

/// The view matrix the pass uses for `pose` (with its up vector) under
/// `over`; identity is exactly `Mat4f::look_at(pose.eye, pose.target, up)`.
pub fn override_view_matrix(pose: CamPose, up: Vec3f, over: &ViewOverride) -> Mat4f {
    let (p, u) = override_pose(pose, up, over);
    Mat4f::look_at(p.eye, p.target, u)
}

// ---------------------------------------------------------------------------
// THE GIZMO GEOMETRY

/// One grabbable part of the gizmo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GizmoHandle {
    /// Turn about the scene's own x axis (the camera's side at identity).
    RingX,
    /// Turn about the scene's own y axis (the camera's up at identity).
    RingY,
    /// Turn about the scene's own z axis (the line of sight at identity).
    RingZ,
    /// Pan left and right.
    ArrowX,
    /// Pan up and down.
    ArrowY,
    /// Dolly toward and away (moves the ZOOM knob).
    ArrowZ,
    /// Scale (moves the ZOOM knob): drag up grows, down shrinks.
    Scale,
}

impl GizmoHandle {
    pub const RINGS: [GizmoHandle; 3] = [GizmoHandle::RingX, GizmoHandle::RingY, GizmoHandle::RingZ];
    pub const ARROWS: [GizmoHandle; 3] =
        [GizmoHandle::ArrowX, GizmoHandle::ArrowY, GizmoHandle::ArrowZ];

    pub fn is_ring(self) -> bool {
        matches!(self, GizmoHandle::RingX | GizmoHandle::RingY | GizmoHandle::RingZ)
    }

    pub fn is_arrow(self) -> bool {
        matches!(self, GizmoHandle::ArrowX | GizmoHandle::ArrowY | GizmoHandle::ArrowZ)
    }
}

/// A ring as a closed screen polyline (`RING_SEGMENTS + 1` points, the
/// last equal to the first). `depth[i]` is the point's lean toward the
/// viewer (-1..1 times the ring radius): negative = the far half, which a
/// host may draw dimmer.
#[derive(Clone, Debug)]
pub struct GizmoRing {
    pub handle: GizmoHandle,
    pub points: Vec<DVec2>,
    pub depth: Vec<f64>,
}

/// An arrow: a shaft from the centre to the tip, and a head polyline
/// (barb, tip, barb).
#[derive(Clone, Copy, Debug)]
pub struct GizmoArrow {
    pub handle: GizmoHandle,
    pub from: DVec2,
    pub tip: DVec2,
    pub head: [DVec2; 3],
    /// Unit screen direction centre → tip (the drag axis).
    pub dir: DVec2,
    /// Lean toward the viewer (negative: points away).
    pub depth: f64,
}

/// Everything a host draws and hit-tests, in layout points.
#[derive(Clone, Debug)]
pub struct GizmoGeometry {
    pub center: DVec2,
    pub radius: f64,
    /// RingX, RingY, RingZ in that order.
    pub rings: [GizmoRing; 3],
    /// ArrowX, ArrowY, ArrowZ in that order.
    pub arrows: [GizmoArrow; 3],
    /// The scale handle's square.
    pub scale: Rect,
}

/// A good gizmo radius for a monitor rect: 30% of its shorter side.
pub fn gizmo_radius(monitor: Rect) -> f64 {
    (monitor.size.x.min(monitor.size.y) * 0.3).max(12.0)
}

/// Camera-space vector → (screen offset in radius units, y down; lean
/// toward the viewer), as seen from the gizmo's oblique viewpoint.
fn present(v: V3) -> (DVec2, f64) {
    let g = mv(&mm(&rot_x(GIZMO_TILT_PITCH), &rot_y(GIZMO_TILT_YAW)), v);
    (dvec2(g[0], -g[1]), g[2])
}

/// A ring's frame in camera space: the axis it turns about, and the two
/// in-plane unit vectors (axis × u = w) its points sweep: p(φ) = cos φ u +
/// sin φ w, so increasing φ is a positive turn about the axis. All three
/// are the scene's local axes, carried by the current turn.
fn ring_frame(handle: GizmoHandle, over: &ViewOverride) -> (V3, V3, V3, f64) {
    let r = over.rotation();
    let col = |v: V3| mv(&r, v);
    match handle {
        GizmoHandle::RingX => (col(EX), col(EY), col(EZ), RING_RADIUS_XY),
        GizmoHandle::RingY => (col(EY), col(EZ), col(EX), RING_RADIUS_XY),
        _ => (col(EZ), col(EX), col(EY), RING_RADIUS_Z),
    }
}

fn ring_point(u: V3, w: V3, phi: f64) -> V3 {
    let (s, c) = phi.sin_cos();
    [c * u[0] + s * w[0], c * u[1] + s * w[1], c * u[2] + s * w[2]]
}

fn ring_tangent(u: V3, w: V3, phi: f64) -> V3 {
    let (s, c) = phi.sin_cos();
    [-s * u[0] + c * w[0], -s * u[1] + c * w[1], -s * u[2] + c * w[2]]
}

fn build_ring(handle: GizmoHandle, center: DVec2, radius: f64, over: &ViewOverride) -> GizmoRing {
    let (_, u, w, scale) = ring_frame(handle, over);
    let mut points = Vec::with_capacity(RING_SEGMENTS + 1);
    let mut depth = Vec::with_capacity(RING_SEGMENTS + 1);
    for i in 0..=RING_SEGMENTS {
        let phi = TAU * (i % RING_SEGMENTS) as f64 / RING_SEGMENTS as f64;
        let (s, z) = present(ring_point(u, w, phi));
        points.push(center + s * (radius * scale));
        depth.push(z * scale);
    }
    GizmoRing { handle, points, depth }
}

fn build_arrow(handle: GizmoHandle, center: DVec2, radius: f64) -> GizmoArrow {
    let axis = match handle {
        GizmoHandle::ArrowX => EX,
        GizmoHandle::ArrowY => EY,
        _ => EZ,
    };
    let (s, z) = present(axis);
    let tip = center + s * (radius * ARROW_LENGTH);
    let len = s.length().max(1e-9);
    let dir = s / len;
    let normal = dvec2(-dir.y, dir.x);
    let head_len = (radius * 0.14).clamp(4.0, 12.0);
    let base = tip - dir * head_len;
    GizmoArrow {
        handle,
        from: center,
        tip,
        head: [base + normal * (head_len * 0.5), tip, base - normal * (head_len * 0.5)],
        dir,
        depth: z,
    }
}

/// THE GIZMO over `monitor` for the current override, rings of `radius`
/// layout points (see [`gizmo_radius`]) centred on the monitor.
pub fn gizmo_geometry(monitor: Rect, over: &ViewOverride, radius: f64) -> GizmoGeometry {
    let center = monitor.center();
    let over = over.sanitized();
    let rings = GizmoHandle::RINGS.map(|h| build_ring(h, center, radius, &over));
    let arrows = GizmoHandle::ARROWS.map(|h| build_arrow(h, center, radius));
    // The scale square sits on the outer ring's top-right corner, just
    // outside it.
    let side = (radius * 0.16).clamp(8.0, 14.0);
    let corner = radius * RING_RADIUS_Z * 0.82;
    let c = center + dvec2(corner, -corner);
    let scale = Rect { pos: c - dvec2(side, side) * 0.5, size: dvec2(side, side) };
    GizmoGeometry { center, radius, rings, arrows, scale }
}

/// Distance from `p` to the segment a-b, and where along it (0..1).
fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> (f64, f64) {
    let ab = b - a;
    let l2 = ab.x * ab.x + ab.y * ab.y;
    let t = if l2 > 1e-12 { (((p - a).x * ab.x + (p - a).y * ab.y) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let q = a + ab * t;
    ((p - q).length(), t)
}

/// The ring point nearest `p`: (distance, lean toward the viewer, φ).
/// Where the front and back halves overlap on screen (within a point),
/// the front one wins.
fn ring_nearest(ring: &GizmoRing, p: DVec2) -> (f64, f64, f64) {
    let mut best = (f64::INFINITY, f64::NEG_INFINITY, 0.0);
    for i in 0..RING_SEGMENTS {
        let (dist, t) = segment_distance(p, ring.points[i], ring.points[i + 1]);
        let depth = ring.depth[i] + (ring.depth[i + 1] - ring.depth[i]) * t;
        let phi = TAU * (i as f64 + t) / RING_SEGMENTS as f64;
        let better = if (dist - best.0).abs() <= 1.0 { depth > best.1 } else { dist < best.0 };
        if better {
            best = (dist, depth, phi);
        }
    }
    best
}

fn arrow_distance(arrow: &GizmoArrow, p: DVec2) -> f64 {
    let shaft = segment_distance(p, arrow.from, arrow.tip).0;
    let b0 = segment_distance(p, arrow.head[0], arrow.head[1]).0;
    let b1 = segment_distance(p, arrow.head[1], arrow.head[2]).0;
    shaft.min(b0).min(b1)
}

/// HIT TESTING: the handle under `p` within `tolerance` layout points. The
/// scale square first (it stands alone), then the nearest ring (the front
/// one where two overlap), then the nearest arrow; `None` when nothing is
/// that close.
pub fn gizmo_hit(geom: &GizmoGeometry, p: DVec2, tolerance: f64) -> Option<GizmoHandle> {
    let s = geom.scale;
    if p.x >= s.pos.x - tolerance
        && p.x <= s.pos.x + s.size.x + tolerance
        && p.y >= s.pos.y - tolerance
        && p.y <= s.pos.y + s.size.y + tolerance
    {
        return Some(GizmoHandle::Scale);
    }
    let mut ring: Option<(f64, f64, GizmoHandle)> = None;
    for r in &geom.rings {
        let (dist, depth, _) = ring_nearest(r, p);
        if dist > tolerance {
            continue;
        }
        let better = match ring {
            None => true,
            Some((bd, bz, _)) => {
                if (dist - bd).abs() <= 1.0 { depth > bz } else { dist < bd }
            }
        };
        if better {
            ring = Some((dist, depth, r.handle));
        }
    }
    if let Some((_, _, h)) = ring {
        return Some(h);
    }
    geom.arrows
        .iter()
        .map(|a| (arrow_distance(a, p), a.handle))
        .filter(|(d, _)| *d <= tolerance)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, h)| h)
}

/// What a drag changes: the view override, or the deck's ZOOM knob (0..1),
/// or both at once (the flat gizmo's scale square scales the pan with the
/// zoom).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GizmoEdit {
    View(ViewOverride),
    ZoomKnob(f32),
    ViewAndZoomKnob(ViewOverride, f32),
}

/// The unit screen direction a ring point moves in when the ring turns
/// positively, at the ring point nearest `press`.
fn ring_drag_direction(handle: GizmoHandle, over: &ViewOverride, center: DVec2, radius: f64, press: DVec2) -> DVec2 {
    let ring = build_ring(handle, center, radius, over);
    let (_, _, phi) = ring_nearest(&ring, press);
    let (axis, u, w, _) = ring_frame(handle, over);
    let (t, _) = present(ring_tangent(u, w, phi));
    let len = t.length();
    if len > 1e-6 {
        return t / len;
    }
    // Edge-on and grabbed at its very end: slide across the ring's line.
    let (a, _) = present(axis);
    let n = dvec2(-a.y, a.x);
    let nl = n.length();
    if nl > 1e-9 { n / nl } else { dvec2(1.0, 0.0) }
}

/// THE DRAG LAWS. `handle` was pressed at `press` with `at_press` and
/// `zoom_knob_at_press` in force; the pointer is now at `current`.
/// - A ring turns the scene about that ring's axis by the drag along the
///   ring's screen direction at the press point, divided by the ring's
///   screen radius: dragging a whole circumference is one full turn.
/// - The x and y arrows pan by the drag along the arrow, in monitor
///   heights (one monitor height = one eye-to-target distance), clamped to
///   [`PAN_LIMIT`].
/// - The scale handle moves the ZOOM knob by the upward drag in monitor
///   heights, and the z arrow by the drag along it (toward the viewer
///   grows): half a monitor height doubles or halves the zoom
///   ([`zoom_knob_scale`]). The knob clamps to 0..1.
pub fn gizmo_drag(
    handle: GizmoHandle,
    press: DVec2,
    current: DVec2,
    at_press: &ViewOverride,
    zoom_knob_at_press: f32,
    monitor: Rect,
    radius: f64,
) -> GizmoEdit {
    let over = at_press.sanitized();
    let drag = current - press;
    let height = monitor.size.y.max(1.0);
    let along = |dir: DVec2| (drag.x * dir.x + drag.y * dir.y) / height;
    let knob0 = if zoom_knob_at_press.is_finite() { zoom_knob_at_press } else { ZOOM_KNOB_STOCK };
    match handle {
        GizmoHandle::RingX | GizmoHandle::RingY | GizmoHandle::RingZ => {
            let (_, _, _, scale) = ring_frame(handle, &over);
            let dir = ring_drag_direction(handle, &over, monitor.center(), radius, press);
            let ring_radius = (radius * scale).max(1.0);
            let delta = (drag.x * dir.x + drag.y * dir.y) / ring_radius;
            let turn = match handle {
                GizmoHandle::RingX => rot_x(delta),
                GizmoHandle::RingY => rot_y(delta),
                _ => rot_z(delta),
            };
            // A turn about the ring's own (local) axis: R' = R * turn.
            GizmoEdit::View(over.with_rotation(&mm(&over.rotation(), &turn)))
        }
        GizmoHandle::ArrowX | GizmoHandle::ArrowY => {
            let dir = build_arrow(handle, monitor.center(), radius).dir;
            let mut next = over;
            // Screen y is down; the y arrow points up, so a drag along it
            // is positive and the scene moves up.
            if handle == GizmoHandle::ArrowX {
                next.pan_x = over.pan_x + along(dir) as f32;
            } else {
                next.pan_y = over.pan_y + along(dir) as f32;
            }
            GizmoEdit::View(next.sanitized())
        }
        GizmoHandle::ArrowZ => {
            let dir = build_arrow(handle, monitor.center(), radius).dir;
            GizmoEdit::ZoomKnob((knob0 + along(dir) as f32).clamp(0.0, 1.0))
        }
        GizmoHandle::Scale => {
            GizmoEdit::ZoomKnob((knob0 + ((press.y - current.y) / height) as f32).clamp(0.0, 1.0))
        }
    }
}

// ---------------------------------------------------------------------------
// THE FLAT VIEW

/// Which gizmo a deck shows over the effect it runs (`VjFxView::gizmo`):
/// the rings and arrows for an effect with a camera, the flat gizmo for one
/// whose frame the flat view moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GizmoKind {
    Camera,
    Flat,
}

/// The host zoom as the flat view reads it: 0.5..2, a non-finite one 1.
fn flat_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() { zoom.clamp(ZOOM_MIN, ZOOM_MAX) } else { 1.0 }
}

fn flat_aspect(aspect: f32) -> f32 {
    if aspect.is_finite() { aspect.max(0.001) } else { 1.0 }
}

/// The flat view leaves the picture as stock: no turn in the plane, no
/// pan, the zoom at 1 (each within 1e-6). Such a view is not applied at
/// all. `yaw` and `pitch` are no part of it.
pub fn flat_is_identity(over: &ViewOverride, zoom: f32) -> bool {
    [over.roll, over.pan_x, over.pan_y].iter().all(|v| v.abs() <= 1e-6) && (flat_zoom(zoom) - 1.0).abs() <= 1e-6
}

/// THE FLAT VIEW'S LAW: the uv the effect draws at for frame uv `q` (0..1,
/// top left) of a frame `aspect` wide per unit of height. The view scales
/// the effect by the zoom, turns it by the roll (counterclockwise) and then
/// moves it by the pan (frame heights, right and up), about the frame's
/// centre and in square units; this undoes the three. Not clamped: past the
/// edge of the effect's frame its uv goes on, and the view folds it back in
/// ([`mirror_uv`], [`flat_tiles`]). The kinetic kits' backdrop undoes the
/// same map (`makepad_kinetic_type_live::view::flat_uv`).
pub fn flat_view_uv(q: [f32; 2], aspect: f32, over: &ViewOverride, zoom: f32) -> [f32; 2] {
    let (a, z, over) = (flat_aspect(aspect), flat_zoom(zoom), over.sanitized());
    let (s, c) = over.roll.sin_cos();
    let m = [(q[0] - 0.5) * a - over.pan_x, (q[1] - 0.5) + over.pan_y];
    let r = [(c * m[0] - s * m[1]) / z, (s * m[0] + c * m[1]) / z];
    [r[0] / a + 0.5, r[1] + 0.5]
}

/// [`flat_view_uv`] the other way: the frame uv where the effect's own uv
/// `p` lands under the view.
pub fn flat_frame_uv(p: [f32; 2], aspect: f32, over: &ViewOverride, zoom: f32) -> [f32; 2] {
    let (a, z, over) = (flat_aspect(aspect), flat_zoom(zoom), over.sanitized());
    let (s, c) = over.roll.sin_cos();
    let d = [(p[0] - 0.5) * a * z, (p[1] - 0.5) * z];
    let r = [c * d[0] + s * d[1] + over.pan_x, c * d[1] - s * d[0] - over.pan_y];
    [r[0] / a + 0.5, r[1] + 0.5]
}

/// MIRROR TILING: 0..1 as it is, 1..2 reflected, and so on both ways, so a
/// uv past the frame's edge reads the picture reflected there and never an
/// edge stretched out.
pub fn mirror_uv(u: [f32; 2]) -> [f32; 2] {
    u.map(|v| {
        let f = v - 2.0 * (v * 0.5).floor();
        if f >= 1.0 { 2.0 - f } else { f }
    })
}

/// The most quads [`flat_tiles`] lays (at the zoom's least and the pan's
/// most a frame meets far fewer).
pub const MAX_FLAT_TILES: usize = 64;

/// One quad of the flat view's draw: its corners in frame uv (0..1, top
/// left; may lie past the frame) and the uv the effect draws at there.
pub type FlatQuad = [([f32; 2], [f32; 2]); 4];

/// THE FLAT VIEW AS GEOMETRY: the quads a fullscreen kit draws the frame
/// with under the view, each corner carrying the uv the effect draws at
/// ([`flat_view_uv`]), so the kit's own vertex and pixel code run
/// unchanged and the GPU interpolates the uv exactly (the map is affine on
/// each quad). Without `fold`, one quad over the frame. With it, one quad
/// per mirror tile of the effect's frame that the frame meets (the
/// effect's uv square `[i, i+1] x [j, j+1]` placed by [`flat_frame_uv`],
/// its corners' uv [`mirror_uv`]'d), so past the frame's edge the effect
/// shows reflected and its own uv never leaves 0..1. Every quad's corners
/// run counterclockwise on screen (y down: bottom left, bottom right, top
/// right, top left) while the turn keeps them so.
pub fn flat_tiles(aspect: f32, over: &ViewOverride, zoom: f32, fold: bool) -> Vec<FlatQuad> {
    let frame = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    if !fold {
        return vec![frame.map(|q| (q, flat_view_uv(q, aspect, over, zoom)))];
    }
    let seen = frame.map(|q| flat_view_uv(q, aspect, over, zoom));
    let span = |k: usize| {
        let lo = seen.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
        let hi = seen.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
        (lo.floor() as i32, (hi.ceil() as i32 - 1).max(lo.floor() as i32))
    };
    let ((i0, i1), (j0, j1)) = (span(0), span(1));
    let mut quads = Vec::new();
    for j in j0..=j1 {
        for i in i0..=i1 {
            if quads.len() == MAX_FLAT_TILES {
                return quads;
            }
            let (x0, y0, x1, y1) = (i as f32, j as f32, (i + 1) as f32, (j + 1) as f32);
            // Counterclockwise on screen (y down): bottom left first.
            let corners = [[x0, y1], [x1, y1], [x1, y0], [x0, y0]];
            quads.push(corners.map(|p| (flat_frame_uv(p, aspect, over, zoom), mirror_uv(p))));
        }
    }
    quads
}

// ---------------------------------------------------------------------------
// THE FLAT GIZMO

/// One grabbable part of the flat gizmo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlatHandle {
    /// The monitor anywhere off the other two: move the effect.
    Move,
    /// The ring: turn the effect in the plane, about the frame's centre.
    Ring,
    /// The corner square: scale about the frame's centre (the ZOOM knob).
    Scale,
}

/// Everything a host draws and hit-tests for the flat gizmo, in layout
/// points.
#[derive(Clone, Debug)]
pub struct FlatGizmoGeometry {
    /// The frame's centre (the picture's, which the monitor centres).
    pub center: DVec2,
    /// The ring's radius: the 3D gizmo's outer ring.
    pub radius: f64,
    /// The ring as a closed polyline (`RING_SEGMENTS + 1` points).
    pub ring: Vec<DVec2>,
    /// The turn's mark: a short stroke in from the ring, straight up at no
    /// turn, turning with the effect.
    pub mark: [DVec2; 2],
    /// The scale square on the ring's top-right corner, where the 3D
    /// gizmo has its own.
    pub scale: Rect,
    /// The effect's own frame where the view puts it: its four edges, each
    /// clipped to the picture (`None`: wholly outside it).
    pub frame: [Option<[DVec2; 2]>; 4],
}

/// The rectangle a picture of `size` (pixels, any unit) takes in `monitor`
/// when it is shown contained: centred, bars on the short side (the deck
/// monitors' `FrameFit.Contain`). A picture without a size reads 16 x 9.
pub fn contained_rect(monitor: Rect, size: DVec2) -> Rect {
    let size = if size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0 { size } else { dvec2(16.0, 9.0) };
    let scale = (monitor.size.x / size.x).min(monitor.size.y / size.y).max(0.0);
    let (w, h) = (size.x * scale, size.y * scale);
    Rect { pos: monitor.pos + (monitor.size - dvec2(w, h)) * 0.5, size: dvec2(w, h) }
}

/// The segment a-b cut to `r` (a parametric clip); None when none of it is in.
fn clip_segment(a: DVec2, b: DVec2, r: Rect) -> Option<[DVec2; 2]> {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-d.x, a.x - r.pos.x),
        (d.x, r.pos.x + r.size.x - a.x),
        (-d.y, a.y - r.pos.y),
        (d.y, r.pos.y + r.size.y - a.y),
    ] {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    (t0 <= t1).then(|| [a + d * t0, a + d * t1])
}

/// The screen angle of `v` (layout points, y down), counterclockwise from
/// the right, as the roll counts it.
fn screen_angle(v: DVec2) -> f64 {
    (-v.y).atan2(v.x)
}

/// THE FLAT GIZMO over the picture's rectangle `picture` (layout points,
/// [`contained_rect`]) for the current view: a ring of `radius` points
/// about the frame's centre ([`gizmo_radius`] times [`RING_RADIUS_Z`] is
/// the 3D gizmo's outer ring), its mark at the roll, the scale square on
/// its corner and the effect's frame outline.
pub fn flat_gizmo_geometry(picture: Rect, over: &ViewOverride, zoom_knob: f32, radius: f64) -> FlatGizmoGeometry {
    let over = over.sanitized();
    let center = picture.center();
    let ring = (0..=RING_SEGMENTS)
        .map(|i| {
            let a = TAU * (i % RING_SEGMENTS) as f64 / RING_SEGMENTS as f64;
            center + dvec2(a.cos(), -a.sin()) * radius
        })
        .collect();
    let up = std::f64::consts::FRAC_PI_2 + over.roll as f64;
    let dir = dvec2(up.cos(), -up.sin());
    let mark = [center + dir * radius, center + dir * (radius * 0.78)];
    let side = (radius * 0.16).clamp(8.0, 14.0);
    let corner = radius * 0.82;
    let c = center + dvec2(corner, -corner);
    let scale = Rect { pos: c - dvec2(side, side) * 0.5, size: dvec2(side, side) };
    let aspect = (picture.size.x / picture.size.y.max(1e-9)) as f32;
    let zoom = zoom_knob_scale(zoom_knob);
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|p| {
        let q = flat_frame_uv(p, aspect, &over, zoom);
        picture.pos + dvec2(q[0] as f64 * picture.size.x, q[1] as f64 * picture.size.y)
    });
    let frame = std::array::from_fn(|i| clip_segment(corners[i], corners[(i + 1) % 4], picture));
    FlatGizmoGeometry { center, radius, ring, mark, scale, frame }
}

/// HIT TESTING the flat gizmo: the scale square (within `tolerance`
/// points), then the ring, then anywhere else on `monitor` moves; `None`
/// off the monitor.
pub fn flat_gizmo_hit(geom: &FlatGizmoGeometry, monitor: Rect, p: DVec2, tolerance: f64) -> Option<FlatHandle> {
    let s = geom.scale;
    if p.x >= s.pos.x - tolerance
        && p.x <= s.pos.x + s.size.x + tolerance
        && p.y >= s.pos.y - tolerance
        && p.y <= s.pos.y + s.size.y + tolerance
    {
        return Some(FlatHandle::Scale);
    }
    if ((p - geom.center).length() - geom.radius).abs() <= tolerance {
        return Some(FlatHandle::Ring);
    }
    monitor.contains(p).then_some(FlatHandle::Move)
}

/// THE FLAT DRAG LAWS. `handle` was pressed at `press` with `at_press` and
/// `zoom_knob_at_press` in force; the pointer is now at `current`; the
/// picture fills `picture`. Each keeps the effect under the pointer:
/// - Move: the pan follows the drag, in picture heights (clamped to
///   [`PAN_LIMIT`]).
/// - Ring: the effect turns about the frame's centre by the angle the
///   pointer swept round it; the pan turns with it.
/// - Scale: the effect scales about the frame's centre by how much
///   farther from it the pointer is than at the press (the ZOOM knob:
///   twice as far is twice the zoom, [`zoom_knob_scale`]); the pan scales
///   with it. The knob clamps to 0..1.
pub fn flat_gizmo_drag(
    handle: FlatHandle,
    press: DVec2,
    current: DVec2,
    at_press: &ViewOverride,
    zoom_knob_at_press: f32,
    picture: Rect,
) -> GizmoEdit {
    let over = at_press.sanitized();
    let knob0 = if zoom_knob_at_press.is_finite() { zoom_knob_at_press.clamp(0.0, 1.0) } else { ZOOM_KNOB_STOCK };
    let center = picture.center();
    let height = picture.size.y.max(1.0);
    match handle {
        FlatHandle::Move => {
            let drag = current - press;
            let mut next = over;
            next.pan_x = over.pan_x + (drag.x / height) as f32;
            next.pan_y = over.pan_y - (drag.y / height) as f32;
            GizmoEdit::View(next.sanitized())
        }
        FlatHandle::Ring => {
            let (from, to) = (press - center, current - center);
            if from.length() < 1e-6 || to.length() < 1e-6 {
                return GizmoEdit::View(over);
            }
            let turn = wrap_angle((screen_angle(to) - screen_angle(from)) as f32);
            let (s, c) = turn.sin_cos();
            let mut next = over;
            next.roll = over.roll + turn;
            next.pan_x = c * over.pan_x - s * over.pan_y;
            next.pan_y = s * over.pan_x + c * over.pan_y;
            GizmoEdit::View(next.sanitized())
        }
        FlatHandle::Scale => {
            let (from, to) = ((press - center).length(), (current - center).length());
            if from < 1.0 {
                return GizmoEdit::ZoomKnob(knob0);
            }
            let knob = (knob0 as f64 + (to.max(1e-3) / from).log2() * 0.5).clamp(0.0, 1.0) as f32;
            // The pan scales by what the zoom really did (after the clamp).
            let k = zoom_knob_scale(knob) / zoom_knob_scale(knob0);
            let mut next = over;
            next.pan_x = over.pan_x * k;
            next.pan_y = over.pan_y * k;
            GizmoEdit::ViewAndZoomKnob(next.sanitized(), knob)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose() -> CamPose {
        CamPose { eye: vec3f(3.0, 5.0, 10.0), target: vec3f(1.0, 1.0, -2.0), fov: 50.0 }
    }

    fn monitor() -> Rect {
        Rect { pos: dvec2(100.0, 50.0), size: dvec2(320.0, 180.0) }
    }

    fn cam_space(view: &Mat4f, p: Vec3f) -> V3 {
        let v = view.transform_vec4(vec4(p.x, p.y, p.z, 1.0));
        [v.x as f64, v.y as f64, v.z as f64]
    }

    fn close3(a: V3, b: V3, eps: f64) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() <= eps)
    }

    fn rot_close(a: &M3, b: &M3, eps: f64) -> bool {
        (0..3).all(|r| close3(a[r], b[r], eps))
    }

    #[test]
    fn identity_is_exactly_stock() {
        let up = vec3f(0.0, 1.0, 0.0);
        let over = ViewOverride::default();
        assert!(over.is_identity());
        let (p, u) = override_pose(pose(), up, &over);
        assert_eq!(p.eye.x.to_bits(), pose().eye.x.to_bits());
        assert_eq!((p.eye.y.to_bits(), p.eye.z.to_bits()), (pose().eye.y.to_bits(), pose().eye.z.to_bits()));
        assert_eq!((p.target.x, p.target.y, p.target.z, p.fov), (1.0, 1.0, -2.0, 50.0));
        assert_eq!((u.x, u.y, u.z), (0.0, 1.0, 0.0));
        let stock = Mat4f::look_at(pose().eye, pose().target, up);
        let got = override_view_matrix(pose(), up, &over);
        assert!(stock.v.iter().zip(got.v.iter()).all(|(a, b)| a.to_bits() == b.to_bits()));
    }

    #[test]
    fn the_override_turns_the_scene_about_the_target_then_pans() {
        let up = vec3f(0.0, 1.0, 0.0);
        let over = ViewOverride { yaw: 0.7, pitch: -0.4, roll: 0.25, pan_x: 0.3, pan_y: -0.15 };
        let stock = Mat4f::look_at(pose().eye, pose().target, up);
        let moved = override_view_matrix(pose(), up, &over);
        let d = {
            let b = pose().eye - pose().target;
            (b.x * b.x + b.y * b.y + b.z * b.z).sqrt() as f64
        };
        let r = over.rotation();
        // Every world point: camera coords = R (c - t) + t + pan d, with t
        // the target's stock camera coords (0, 0, -d).
        for p in [vec3f(0.0, 0.0, 0.0), vec3f(2.0, -1.0, 3.0), pose().target, vec3f(-4.0, 2.5, 1.0)] {
            let c = cam_space(&stock, p);
            let rel = [c[0], c[1], c[2] + d];
            let rc = mv(&r, rel);
            let want = [rc[0] + 0.3 * d, rc[1] - 0.15 * d, rc[2] - d];
            let got = cam_space(&moved, p);
            assert!(close3(got, want, 1e-3), "{got:?} vs {want:?}");
        }
        // The target lands where the pan puts it, at the same distance.
        let t = cam_space(&moved, pose().target);
        assert!(close3(t, [0.3 * d, -0.15 * d, -d], 1e-3), "{t:?}");
        // A pure yaw keeps the eye-to-target distance and turns the view.
        let yaw = ViewOverride { yaw: 0.8, ..Default::default() };
        let (p, _) = override_pose(pose(), up, &yaw);
        let b = p.eye - p.target;
        assert!(((b.x * b.x + b.y * b.y + b.z * b.z).sqrt() as f64 - d).abs() < 1e-3);
        assert!(override_view_matrix(pose(), up, &yaw) != stock);
    }

    #[test]
    fn the_euler_read_back_round_trips() {
        for over in [
            ViewOverride { yaw: 0.3, pitch: 0.2, roll: -0.5, ..Default::default() },
            ViewOverride { yaw: -2.9, pitch: 1.2, roll: 2.4, pan_x: 1.0, pan_y: -1.0 },
            ViewOverride::default(),
        ] {
            let back = over.with_rotation(&over.rotation());
            assert!(rot_close(&back.rotation(), &over.rotation(), 1e-6));
            assert!((back.yaw - over.yaw).abs() < 1e-5 && (back.pitch - over.pitch).abs() < 1e-5);
            assert!((back.roll - over.roll).abs() < 1e-5 && back.pan_x == over.pan_x);
        }
    }

    #[test]
    fn sanitized_wraps_angles_and_clamps_the_pan() {
        let s = ViewOverride { yaw: 7.0, pitch: -4.0, roll: f32::NAN, pan_x: 9.0, pan_y: -3.0 }.sanitized();
        assert!((s.yaw - (7.0 - std::f32::consts::TAU)).abs() < 1e-5);
        assert!((s.pitch - (-4.0 + std::f32::consts::TAU)).abs() < 1e-5);
        assert_eq!((s.roll, s.pan_x, s.pan_y), (0.0, PAN_LIMIT, -PAN_LIMIT));
    }

    #[test]
    fn a_reset_is_identity_and_the_default_view() {
        let reset = ViewOverride::default();
        assert!(reset.is_identity() && reset == ViewOverride::IDENTITY);
        assert!(view_is_default(&reset, ZOOM_KNOB_STOCK));
        assert!(!view_is_default(&reset, 0.7));
        assert!(!view_is_default(&ViewOverride { roll: 0.1, ..Default::default() }, ZOOM_KNOB_STOCK));
        assert!(!ViewOverride { pan_y: 0.01, ..Default::default() }.is_identity());
    }

    /// Press on a ring's front-most point, drag a quarter of its screen
    /// circumference along its direction: a quarter turn about its axis.
    #[test]
    fn a_quarter_circumference_drag_is_a_quarter_turn() {
        let m = monitor();
        let radius = gizmo_radius(m);
        for start in [ViewOverride::default(), ViewOverride { yaw: 0.4, pitch: -0.3, roll: 0.2, pan_x: 0.1, pan_y: 0.0 }] {
            let geom = gizmo_geometry(m, &start, radius);
            for (i, handle) in GizmoHandle::RINGS.into_iter().enumerate() {
                let ring = &geom.rings[i];
                let front = (0..RING_SEGMENTS).max_by(|a, b| ring.depth[*a].total_cmp(&ring.depth[*b])).unwrap();
                let press = ring.points[front];
                let dir = ring_drag_direction(handle, &start, m.center(), radius, press);
                let (_, _, _, scale) = ring_frame(handle, &start);
                let arc = std::f64::consts::FRAC_PI_2 * radius * scale;
                let GizmoEdit::View(next) = gizmo_drag(handle, press, press + dir * arc, &start, 0.5, m, radius) else {
                    panic!("a ring edits the view");
                };
                let turn = match handle {
                    GizmoHandle::RingX => rot_x(std::f64::consts::FRAC_PI_2),
                    GizmoHandle::RingY => rot_y(std::f64::consts::FRAC_PI_2),
                    _ => rot_z(std::f64::consts::FRAC_PI_2),
                };
                let want = mm(&start.rotation(), &turn);
                assert!(rot_close(&next.rotation(), &want, 1e-4), "{handle:?} from {start:?}: {next:?}");
                assert_eq!((next.pan_x, next.pan_y), (start.pan_x, start.pan_y));
            }
        }
        // From identity the y ring is exactly the yaw.
        let geom = gizmo_geometry(m, &ViewOverride::default(), radius);
        let ring = &geom.rings[1];
        let front = (0..RING_SEGMENTS).max_by(|a, b| ring.depth[*a].total_cmp(&ring.depth[*b])).unwrap();
        let press = ring.points[front];
        let dir = ring_drag_direction(GizmoHandle::RingY, &ViewOverride::default(), m.center(), radius, press);
        let GizmoEdit::View(next) = gizmo_drag(GizmoHandle::RingY, press, press + dir * (TAU * radius), &ViewOverride::default(), 0.5, m, radius) else {
            panic!()
        };
        // A full circumference is a full turn: back to identity.
        assert!(next.is_identity() || rot_close(&next.rotation(), &M_ID, 1e-4), "{next:?}");
    }

    #[test]
    fn dragging_the_front_of_the_y_ring_right_swings_the_scene_right() {
        let m = monitor();
        let radius = gizmo_radius(m);
        let geom = gizmo_geometry(m, &ViewOverride::default(), radius);
        let ring = &geom.rings[1];
        let front = (0..RING_SEGMENTS).max_by(|a, b| ring.depth[*a].total_cmp(&ring.depth[*b])).unwrap();
        let press = ring.points[front];
        let GizmoEdit::View(next) = gizmo_drag(GizmoHandle::RingY, press, press + dvec2(20.0, 0.0), &ViewOverride::default(), 0.5, m, radius) else {
            panic!()
        };
        assert!(next.yaw > 0.0 && next.pitch.abs() < 1e-5 && next.roll.abs() < 1e-5, "{next:?}");
    }

    #[test]
    fn hit_testing_picks_what_is_under_the_point() {
        let m = monitor();
        let radius = gizmo_radius(m);
        for over in [ViewOverride::default(), ViewOverride { yaw: 1.0, pitch: 0.5, roll: -0.3, ..Default::default() }] {
            let geom = gizmo_geometry(m, &over, radius);
            // A point on a ring's front-most stretch picks that ring.
            for ring in &geom.rings {
                let front = (0..RING_SEGMENTS).max_by(|a, b| ring.depth[*a].total_cmp(&ring.depth[*b])).unwrap();
                let hit = gizmo_hit(&geom, ring.points[front], HIT_TOLERANCE);
                // Where two rings cross the front one wins, so only demand a
                // ring and, when no other ring is within a point, this one.
                assert!(hit.is_some_and(|h| h.is_ring()), "{:?}", ring.handle);
                let others_near = geom
                    .rings
                    .iter()
                    .filter(|r| r.handle != ring.handle)
                    .any(|r| ring_nearest(r, ring.points[front]).0 <= HIT_TOLERANCE);
                if !others_near {
                    assert_eq!(hit, Some(ring.handle));
                }
            }
            // The scale square.
            assert_eq!(gizmo_hit(&geom, geom.scale.center(), HIT_TOLERANCE), Some(GizmoHandle::Scale));
            // Far away: nothing; the monitor corner: nothing.
            assert_eq!(gizmo_hit(&geom, dvec2(-500.0, -500.0), HIT_TOLERANCE), None);
            assert_eq!(gizmo_hit(&geom, m.pos + dvec2(2.0, m.size.y - 2.0), HIT_TOLERANCE), None);
        }
        // The arrow tips, away from the rings at identity.
        let geom = gizmo_geometry(m, &ViewOverride::default(), radius);
        for arrow in &geom.arrows {
            let p = arrow.tip;
            let ring_near = geom.rings.iter().any(|r| ring_nearest(r, p).0 <= HIT_TOLERANCE);
            if !ring_near {
                assert_eq!(gizmo_hit(&geom, p, HIT_TOLERANCE), Some(arrow.handle));
            } else {
                // Rings win over arrows.
                assert!(gizmo_hit(&geom, p, HIT_TOLERANCE).is_some_and(|h| h.is_ring()));
            }
        }
        // At least the dolly arrow's tip is clear of every ring.
        let z = geom.arrows[2].tip;
        assert_eq!(gizmo_hit(&geom, z, HIT_TOLERANCE), Some(GizmoHandle::ArrowZ));
    }

    #[test]
    fn the_rings_turn_with_the_view() {
        let m = monitor();
        let radius = gizmo_radius(m);
        let a = gizmo_geometry(m, &ViewOverride::default(), radius);
        let b = gizmo_geometry(m, &ViewOverride { yaw: 0.8, ..Default::default() }, radius);
        // A yaw turns the x and z rings (the y ring turns within itself).
        let moved = |i: usize| a.rings[i].points.iter().zip(b.rings[i].points.iter()).any(|(p, q)| (*p - *q).length() > 1.0);
        assert!(moved(0) && moved(2));
        // The arrows are camera-space: they stay.
        assert!((a.arrows[0].tip - b.arrows[0].tip).length() < 1e-9);
    }

    #[test]
    fn the_arrows_pan_in_monitor_heights_and_clamp() {
        let m = monitor();
        let radius = gizmo_radius(m);
        let geom = gizmo_geometry(m, &ViewOverride::default(), radius);
        let x = geom.arrows[0];
        let GizmoEdit::View(v) = gizmo_drag(GizmoHandle::ArrowX, x.tip, x.tip + x.dir * (m.size.y * 0.25), &ViewOverride::default(), 0.5, m, radius) else {
            panic!()
        };
        assert!((v.pan_x - 0.25).abs() < 1e-5 && v.pan_y == 0.0, "{v:?}");
        assert!(x.dir.x > 0.9, "the x arrow points right");
        let y = geom.arrows[1];
        assert!(y.dir.y < -0.9, "the y arrow points up");
        // Dragging up along the y arrow: the scene goes up.
        let GizmoEdit::View(v) = gizmo_drag(GizmoHandle::ArrowY, y.tip, y.tip + dvec2(0.0, -m.size.y * 0.5), &ViewOverride::default(), 0.5, m, radius) else {
            panic!()
        };
        assert!((v.pan_y - 0.5).abs() < 1e-5, "{v:?}");
        // Far: clamped.
        let GizmoEdit::View(v) = gizmo_drag(GizmoHandle::ArrowX, x.tip, x.tip + x.dir * (m.size.y * 10.0), &ViewOverride::default(), 0.5, m, radius) else {
            panic!()
        };
        assert_eq!(v.pan_x, PAN_LIMIT);
    }

    #[test]
    fn the_scale_handle_and_the_dolly_move_the_zoom_knob() {
        let m = monitor();
        let radius = gizmo_radius(m);
        let geom = gizmo_geometry(m, &ViewOverride::default(), radius);
        let p = geom.scale.center();
        // Half a monitor height up: the knob goes 0.5 -> 1.0, zoom 1x -> 2x.
        let GizmoEdit::ZoomKnob(k) = gizmo_drag(GizmoHandle::Scale, p, p - dvec2(0.0, m.size.y * 0.5), &ViewOverride::default(), 0.5, m, radius) else {
            panic!()
        };
        assert!((k - 1.0).abs() < 1e-6 && (zoom_knob_scale(k) - 2.0).abs() < 1e-5);
        // A quarter height down from stock: 0.25, zoom 1/sqrt(2).
        let GizmoEdit::ZoomKnob(k) = gizmo_drag(GizmoHandle::Scale, p, p + dvec2(0.0, m.size.y * 0.25), &ViewOverride::default(), 0.5, m, radius) else {
            panic!()
        };
        assert!((k - 0.25).abs() < 1e-6 && (zoom_knob_scale(k) - 0.5f32.sqrt()).abs() < 1e-5);
        // Clamped at the ends.
        let GizmoEdit::ZoomKnob(k) = gizmo_drag(GizmoHandle::Scale, p, p + dvec2(0.0, 1e4), &ViewOverride::default(), 0.5, m, radius) else {
            panic!()
        };
        assert_eq!(k, 0.0);
        // The dolly: along its arrow (toward the viewer) grows.
        let z = geom.arrows[2];
        let GizmoEdit::ZoomKnob(k) = gizmo_drag(GizmoHandle::ArrowZ, z.tip, z.tip + z.dir * (m.size.y * 0.1), &ViewOverride::default(), 0.5, m, radius) else {
            panic!()
        };
        assert!((k - 0.6).abs() < 1e-5);
        assert!(z.depth > 0.0 && z.dir.x < 0.0 && z.dir.y > 0.0, "the dolly arrow leans down-left, toward the viewer");
        // The knob law's centre and ends.
        assert_eq!(zoom_knob_scale(0.5), 1.0);
        assert!((zoom_knob_scale(0.0) - 0.5).abs() < 1e-6 && (zoom_knob_scale(1.0) - 2.0).abs() < 1e-6);
    }

    // -- the flat view ------------------------------------------------------

    fn near2(a: [f32; 2], b: [f32; 2], eps: f32) -> bool {
        (a[0] - b[0]).abs() <= eps && (a[1] - b[1]).abs() <= eps
    }

    fn uv_at(picture: Rect, p: DVec2) -> [f32; 2] {
        [((p.x - picture.pos.x) / picture.size.x) as f32, ((p.y - picture.pos.y) / picture.size.y) as f32]
    }

    fn apply(over: &mut ViewOverride, knob: &mut f32, edit: GizmoEdit) {
        match edit {
            GizmoEdit::View(v) => *over = v,
            GizmoEdit::ZoomKnob(k) => *knob = k,
            GizmoEdit::ViewAndZoomKnob(v, k) => {
                *over = v;
                *knob = k;
            }
        }
    }

    #[test]
    fn the_flat_view_scales_turns_and_moves_the_effects_own_uv() {
        let id = ViewOverride::default();
        assert!(flat_is_identity(&id, 1.0));
        // Yaw and pitch are no part of the flat view.
        assert!(flat_is_identity(&ViewOverride { yaw: 0.5, pitch: -0.2, ..id }, 1.0));
        assert!(!flat_is_identity(&ViewOverride { roll: 0.01, ..id }, 1.0));
        assert!(!flat_is_identity(&ViewOverride { pan_y: 0.01, ..id }, 1.0));
        assert!(!flat_is_identity(&id, 1.2));
        for q in [[0.0, 0.0], [0.3, 0.8], [1.0, 1.0]] {
            assert!(near2(flat_view_uv(q, 16.0 / 9.0, &id, 1.0), q, 1e-6), "{q:?}");
        }
        // Zoom 2: the frame shows the middle half of the effect.
        assert!(near2(flat_view_uv([0.0, 1.0], 1.5, &id, 2.0), [0.25, 0.75], 1e-6));
        // Zoom 0.5: the effect's whole frame in the middle half, its uv past
        // 0..1 outside it (no clamp).
        assert!(near2(flat_view_uv([0.0, 0.0], 1.5, &id, 0.5), [-0.5, -0.5], 1e-6));
        // A pan of 0.25 frame heights right on a 2:1 frame is 0.125 of its
        // width: the frame shows the effect's uv from 0.125 to its left.
        let right = ViewOverride { pan_x: 0.25, ..id };
        assert!(near2(flat_view_uv([0.5, 0.5], 2.0, &right, 1.0), [0.375, 0.5], 1e-6));
        // Up is up: a pan up shows the effect's lower part at the centre.
        let up = ViewOverride { pan_y: 0.2, ..id };
        assert!(near2(flat_view_uv([0.5, 0.5], 2.0, &up, 1.0), [0.5, 0.7], 1e-6));
        // A quarter turn counterclockwise puts the effect's right (a square
        // unit right of the centre, on a 2:1 frame) at the top.
        let turn = ViewOverride { roll: std::f32::consts::FRAC_PI_2, ..id };
        assert!(near2(flat_frame_uv([0.75, 0.5], 2.0, &turn, 1.0), [0.5, 0.0], 1e-6));
        // Square units: a circle stays a circle under a turn on a wide frame.
        let p = flat_frame_uv([0.5 + 0.1 / 2.0, 0.5], 2.0, &ViewOverride { roll: 0.7, ..id }, 1.0);
        let r = (((p[0] - 0.5) * 2.0).powi(2) + (p[1] - 0.5).powi(2)).sqrt();
        assert!((r - 0.1).abs() < 1e-6, "{r}");
        // There and back, under all of it at once.
        let all = ViewOverride { roll: -2.3, pan_x: 0.4, pan_y: -0.7, ..id };
        for q in [[0.1, 0.9], [-0.4, 0.5], [1.7, -0.2]] {
            let p = flat_view_uv(q, 16.0 / 9.0, &all, 0.7);
            assert!(near2(flat_frame_uv(p, 16.0 / 9.0, &all, 0.7), q, 1e-5), "{q:?}");
        }
    }

    /// The uv the GPU interpolates on the quad holding frame uv `q` (the
    /// map is affine on each quad: two triangles, a b c and a c d).
    fn interpolate(quads: &[FlatQuad], q: [f32; 2]) -> Option<[f32; 2]> {
        let bary = |p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
            let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
            let l0 = ((b[1] - c[1]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[1] - c[1])) / det;
            let l1 = ((c[1] - a[1]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[1] - c[1])) / det;
            [l0, l1, 1.0 - l0 - l1]
        };
        for quad in quads {
            for tri in [[0, 1, 2], [0, 2, 3]] {
                let w = bary(q, quad[tri[0]].0, quad[tri[1]].0, quad[tri[2]].0);
                if w.iter().all(|v| *v >= -1e-5) {
                    let uv = |k: usize| (0..3).map(|n| quad[tri[n]].1[k] * w[n]).sum::<f32>();
                    return Some([uv(0), uv(1)]);
                }
            }
        }
        None
    }

    /// THE FLAT VIEW AS GEOMETRY: every point of the frame lies on a quad,
    /// and the uv interpolated there is the flat view's law (folded where
    /// asked); the tiles meet without a seam in the uv.
    #[test]
    fn the_flat_tiles_cover_the_frame_with_the_law() {
        let aspect = 16.0 / 9.0;
        for (over, zoom) in [
            (ViewOverride { roll: 0.0, ..Default::default() }, 0.5),
            (ViewOverride { roll: 0.7, pan_x: 0.4, pan_y: -0.3, ..Default::default() }, 0.8),
            (ViewOverride { roll: -2.5, pan_x: -2.0, pan_y: 2.0, ..Default::default() }, 0.5),
            (ViewOverride { roll: 1.2, ..Default::default() }, 2.0),
        ] {
            for fold in [false, true] {
                let quads = flat_tiles(aspect, &over, zoom, fold);
                assert!(!quads.is_empty() && quads.len() <= MAX_FLAT_TILES, "{} quads", quads.len());
                if !fold {
                    assert_eq!(quads.len(), 1);
                }
                for y in 0..=12 {
                    for x in 0..=12 {
                        let q = [x as f32 / 12.0, y as f32 / 12.0];
                        let got = interpolate(&quads, q).unwrap_or_else(|| panic!("{q:?} is on no quad under {over:?} zoom {zoom}"));
                        let law = flat_view_uv(q, aspect, &over, zoom);
                        let want = if fold { mirror_uv(law) } else { law };
                        assert!(near2(got, want, 2e-4), "{q:?}: {got:?} vs {want:?} ({over:?}, zoom {zoom}, fold {fold})");
                        if fold {
                            assert!((-1e-4..=1.0001).contains(&got[0]) && (-1e-4..=1.0001).contains(&got[1]), "{got:?}");
                        }
                    }
                }
            }
        }
        // Every quad, folded or not, runs counterclockwise on screen (the
        // signed area in y-down frame uv is negative).
        for fold in [false, true] {
            for quad in flat_tiles(aspect, &ViewOverride { roll: 0.9, pan_x: 0.3, ..Default::default() }, 0.6, fold) {
                let area: f32 = (0..4).map(|k| {
                    let (a, b) = (quad[k].0, quad[(k + 1) % 4].0);
                    a[0] * b[1] - b[0] * a[1]
                }).sum();
                assert!(area < 0.0, "fold {fold}: {area}");
            }
        }
        // At zoom 0.5 the frame shows the effect's frame in its middle half
        // and its eight reflections round it.
        let nine = flat_tiles(aspect, &ViewOverride::default(), 0.5, true);
        assert_eq!(nine.len(), 9);
        let centre = nine.iter().find(|q| near2(q[0].1, [0.0, 1.0], 0.0) && near2(q[2].1, [1.0, 0.0], 0.0) && near2(q[0].0, [0.25, 0.75], 1e-6));
        assert!(centre.is_some(), "{nine:?}");
    }

    /// The deck's flat view is one law for every flat effect: the kinetic
    /// kits' backdrop map (kinetic_type `flat_uv`, a `ScreenOver` of the
    /// same roll, pan and zoom) gives the uv `flat_view_uv` gives.
    #[test]
    fn the_kinetic_backdrop_takes_the_same_flat_law() {
        use makepad_kinetic_type_live::view::flat_uv;
        use makepad_kinetic_type_live::ScreenOver;
        for (over, zoom, aspect) in [
            (ViewOverride { roll: 0.0, pan_x: 0.0, pan_y: 0.0, ..Default::default() }, 0.5, 16.0 / 9.0),
            (ViewOverride { roll: 0.7, pan_x: 0.3, pan_y: -0.2, ..Default::default() }, 1.4, 16.0 / 9.0),
            (ViewOverride { roll: -2.4, pan_x: -1.1, pan_y: 0.8, ..Default::default() }, 0.8, 9.0 / 16.0),
            (ViewOverride { roll: 3.0, pan_x: 2.0, pan_y: -2.0, ..Default::default() }, 2.0, 2.35),
        ] {
            let screen = ScreenOver { roll: over.roll, pan_x: over.pan_x, pan_y: over.pan_y, zoom };
            for q in [[0.0, 0.0], [0.5, 0.5], [0.13, 0.91], [1.0, 0.25], [-0.3, 1.4]] {
                let a = flat_view_uv(q, aspect, &over, zoom);
                let b = flat_uv(q, aspect, &screen);
                assert!(near2(a, b, 1e-5), "{q:?} under {over:?} zoom {zoom}: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn mirror_tiling_reflects_past_each_edge() {
        assert_eq!(mirror_uv([0.25, 0.75]), [0.25, 0.75]);
        assert_eq!(mirror_uv([1.25, -0.25]), [0.75, 0.25]);
        assert_eq!(mirror_uv([2.25, -1.25]), [0.25, 0.75]);
        assert_eq!(mirror_uv([1.0, 0.0]), [1.0, 0.0]);
        // Continuous across an edge: no jump.
        let a = mirror_uv([0.999, 1.001]);
        assert!((a[0] - a[1]).abs() < 1e-5, "{a:?}");
    }

    #[test]
    fn the_flat_gizmo_hits_its_square_its_ring_and_moves_anywhere_else() {
        let m = monitor();
        let pic = contained_rect(m, dvec2(1920.0, 1080.0));
        assert_eq!((pic.size.x, pic.size.y), (320.0, 180.0));
        // A square monitor shows a 16:9 picture with bars above and below.
        let sq = contained_rect(Rect { pos: dvec2(0.0, 0.0), size: dvec2(400.0, 400.0) }, dvec2(16.0, 9.0));
        assert_eq!((sq.pos.y, sq.size.x, sq.size.y), (87.5, 400.0, 225.0));
        let radius = gizmo_radius(m) * RING_RADIUS_Z;
        let geom = flat_gizmo_geometry(pic, &ViewOverride::default(), ZOOM_KNOB_STOCK, radius);
        assert_eq!(geom.center, m.center());
        assert_eq!(flat_gizmo_hit(&geom, m, geom.scale.center(), HIT_TOLERANCE), Some(FlatHandle::Scale));
        assert_eq!(flat_gizmo_hit(&geom, m, geom.center + dvec2(-radius, 0.0), HIT_TOLERANCE), Some(FlatHandle::Ring));
        assert_eq!(flat_gizmo_hit(&geom, m, geom.center, HIT_TOLERANCE), Some(FlatHandle::Move));
        assert_eq!(flat_gizmo_hit(&geom, m, m.pos + dvec2(3.0, 3.0), HIT_TOLERANCE), Some(FlatHandle::Move));
        assert_eq!(flat_gizmo_hit(&geom, m, m.pos - dvec2(3.0, 3.0), HIT_TOLERANCE), None);
        // The mark stands straight up at no turn and turns with the roll.
        assert!((geom.mark[0] - (geom.center + dvec2(0.0, -radius))).length() < 1e-9);
        let turned = flat_gizmo_geometry(pic, &ViewOverride { roll: std::f32::consts::FRAC_PI_2, ..Default::default() }, ZOOM_KNOB_STOCK, radius);
        assert!((turned.mark[0] - (geom.center + dvec2(-radius, 0.0))).length() < 1e-4);
        // The outline is the picture's edge at stock, and half of it at
        // zoom 0.5, in the middle.
        let edges = |g: &FlatGizmoGeometry| g.frame.map(|e| e.expect("an edge inside"));
        let e = edges(&geom);
        assert!((e[0][0] - pic.pos).length() < 1e-3 && (e[2][0] - (pic.pos + pic.size)).length() < 1e-3);
        let small = flat_gizmo_geometry(pic, &ViewOverride::default(), 0.0, radius);
        let e = edges(&small);
        assert!((e[0][0] - (pic.pos + pic.size * 0.25)).length() < 1e-3, "{:?}", e[0]);
        // Zoomed in, the outline is outside the picture: nothing to draw.
        let big = flat_gizmo_geometry(pic, &ViewOverride::default(), 1.0, radius);
        assert!(big.frame.iter().all(Option::is_none));
        // Moved half off, the outline is cut at the picture's edge.
        let moved = flat_gizmo_geometry(pic, &ViewOverride { pan_x: 0.8, ..Default::default() }, 0.25, radius);
        for edge in moved.frame.iter().flatten() {
            for p in edge {
                assert!(p.x <= pic.pos.x + pic.size.x + 1e-6 && p.x >= pic.pos.x - 1e-6, "{p:?}");
            }
        }
    }

    /// Whatever the handle, the effect point under the press stays under
    /// the pointer (the scale and turn along their own paths).
    #[test]
    fn a_flat_drag_keeps_the_effect_under_the_pointer() {
        let m = monitor();
        let pic = contained_rect(m, dvec2(1920.0, 1080.0));
        let aspect = (pic.size.x / pic.size.y) as f32;
        let c = pic.center();
        let start = ViewOverride { roll: 0.3, pan_x: 0.15, pan_y: -0.1, ..Default::default() };
        let knob0 = 0.4;
        let under = |over: &ViewOverride, knob: f32, p: DVec2| flat_view_uv(uv_at(pic, p), aspect, over, zoom_knob_scale(knob));
        let cases: [(FlatHandle, DVec2, DVec2); 3] = [
            // Move: anywhere, any way.
            (FlatHandle::Move, c + dvec2(40.0, 20.0), c + dvec2(-35.0, 55.0)),
            // Ring: a third of a turn about the centre.
            (FlatHandle::Ring, c + dvec2(60.0, 0.0), c + dvec2(60.0 * (2.0f64).cos(), -60.0 * (2.0f64).sin())),
            // Scale: straight out from the centre, 1.5 times as far.
            (FlatHandle::Scale, c + dvec2(30.0, -24.0), c + dvec2(45.0, -36.0)),
        ];
        for (handle, press, now) in cases {
            let (mut over, mut knob) = (start, knob0);
            apply(&mut over, &mut knob, flat_gizmo_drag(handle, press, now, &start, knob0, pic));
            assert_ne!((over, knob), (start, knob0), "{handle:?} moved nothing");
            let before = under(&start, knob0, press);
            let after = under(&over, knob, now);
            assert!(near2(before, after, 1e-4), "{handle:?}: {before:?} -> {after:?}");
        }
        // The move is in picture heights, up is up.
        let GizmoEdit::View(v) = flat_gizmo_drag(FlatHandle::Move, c, c + dvec2(pic.size.y * 0.25, -pic.size.y * 0.5), &ViewOverride::default(), 0.5, pic) else {
            panic!()
        };
        assert!((v.pan_x - 0.25).abs() < 1e-6 && (v.pan_y - 0.5).abs() < 1e-6, "{v:?}");
        // A quarter turn counterclockwise is +pi/2 on the roll.
        let GizmoEdit::View(v) = flat_gizmo_drag(FlatHandle::Ring, c + dvec2(50.0, 0.0), c + dvec2(0.0, -50.0), &ViewOverride::default(), 0.5, pic) else {
            panic!()
        };
        assert!((v.roll - std::f32::consts::FRAC_PI_2).abs() < 1e-6, "{v:?}");
        // Twice as far doubles the zoom; the knob clamps at its ends.
        let GizmoEdit::ViewAndZoomKnob(_, k) = flat_gizmo_drag(FlatHandle::Scale, c + dvec2(20.0, 0.0), c + dvec2(40.0, 0.0), &ViewOverride::default(), 0.5, pic) else {
            panic!()
        };
        assert!((zoom_knob_scale(k) - 2.0).abs() < 1e-5, "{k}");
        let GizmoEdit::ViewAndZoomKnob(_, k) = flat_gizmo_drag(FlatHandle::Scale, c + dvec2(20.0, 0.0), c + dvec2(400.0, 0.0), &ViewOverride::default(), 0.5, pic) else {
            panic!()
        };
        assert_eq!(k, 1.0);
        // The pan clamps.
        let GizmoEdit::View(v) = flat_gizmo_drag(FlatHandle::Move, c, c + dvec2(1e5, 0.0), &ViewOverride::default(), 0.5, pic) else {
            panic!()
        };
        assert_eq!(v.pan_x, PAN_LIMIT);
    }
}
