//! Light stands as 3D models (the owner, 2026-11-25: "so these light should stand on actual tripods" and "trying to
//! combine these 2d tripods with our 3d lamps looks rediculous!").
//!
//! A light with a model that stands on the floor of a room stands on one of these instead of the room's line-drawn
//! pole and legs (room.rs `Stand::modelled`). Each is generated here in code, in metres along the map's own axes
//! (y up), its origin on the floor under its column; the light's model places it under its head's mount
//! (`LightModel::set_stand`) and casts it beside the head, the nearer hit winning. Its proportions are those of real
//! stands (catalogue sizes, checked against reference models and a studio photograph; nothing of them is used).
//! - A light stand (`light_stand`): three 20 mm legs splayed about 42 degrees from a hub collar a quarter of the way
//!   up, each with a rubber foot and a hinge lug; a sliding brace collar low on the column with two flat straps to
//!   each leg; a column of one to three telescoping sections (30, 23, 19 mm) as the height needs, each joint a collar
//!   with a T-knob; a 16 mm spigot into the head's clamp. Satin black anodised aluminium.
//! - A heavy head (a big LED panel, a fluorescent bank) stands on a roller base instead of the tripod (`Base::Roller`,
//!   the owner's Black / Silver Stands Module): three flat channel legs low and wide from a hub, braced from a collar
//!   under it, each on a swivel caster with its brake; a heavier column (36, 30, 24 mm).
//! - A C-stand with its arm (`c_stand`), for grip gear (a reflector, a scrim on a frame): a turtle base of three legs
//!   on stacked mounts, a 40/35/25 mm column, a grip head at its top holding a 25 mm arm out to the light's mount with
//!   a second grip head and a pin up into it. Chrome steel, the grip heads black.
//! - A head tilted steeply down or hanging over the subject hangs off a boom (`boom_stand`): on a tripod or a roller
//!   base, a column to a grip head that holds a long 28 mm arm, a counterweight on its back end, a grip head and a pin
//!   up into the head's mount at its front. Satin black.
//! - A panel's or a bank's yoke (`yoke`) at real size: two flat arms from the pivots on its sides down to a bar under
//!   it, a lock knob on each pivot, and under the bar's middle the receiver the stand's spigot goes into (the head's
//!   own yoke, its bars, block and clamp sized with its face, is left out: `LightModel::set_stand`).
//! - Low lights (a mount under 0.3 m) sit on a turtle plate with a short spigot.
use makepad_draw::*;

use super::panel::tube;
use super::{Albedo, Mesh, Part};

/// Satin black anodised aluminium and chrome steel.
const BLACK: Part = Part::Solid(Albedo::Anodised);
const STEEL: Part = Part::Solid(Albedo::Chrome);

/// A roller base: its hub's height, how far out its casters stand, the casters' top, the wheels' radius and trail,
/// the brace collar's height (catalogue roller stands, as the owner's Stands Module: casters out about 0.29 of the
/// stand's height, its hub low).
const ROLLER_HUB_M: f32 = 0.3;
const ROLLER_REACH_M: f32 = 0.56;
const CASTER_TOP_M: f32 = 0.14;
const WHEEL_R_M: f32 = 0.05;
const WHEEL_TRAIL_M: f32 = 0.03;
const ROLLER_BRACE_M: f32 = 0.17;
/// A yoke at real size: its arms' gap to the head's side, their thickness and width, the bar's thickness, the
/// receiver's height and half width.
const YOKE_GAP_M: f32 = 0.012;
const YOKE_T_M: f32 = 0.01;
const YOKE_W_M: f32 = 0.036;
const YOKE_BAR_M: f32 = 0.014;
const RECEIVER_M: f32 = 0.05;
const RECEIVER_HALF_M: f32 = 0.019;

/// What a stand's column stands on: three legs splayed from a hub (a tripod), or a roller base on casters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Base {
    Tripod,
    Roller,
}

/// A box round `c` along the unit axes `a` (each its half size `h`).
fn obox(mesh: &mut Mesh, c: Vec3f, a: [Vec3f; 3], h: [f32; 3]) {
    let p = |i: usize| c + a[0] * (if i & 1 == 0 { -h[0] } else { h[0] }) + a[1] * (if i & 2 == 0 { -h[1] } else { h[1] }) + a[2] * (if i & 4 == 0 { -h[2] } else { h[2] });
    let faces: [([usize; 4], Vec3f); 6] = [([0, 2, 6, 4], -a[0]), ([1, 5, 7, 3], a[0]), ([0, 4, 5, 1], -a[1]), ([2, 3, 7, 6], a[1]), ([0, 1, 3, 2], -a[2]), ([4, 6, 7, 5], a[2])];
    for (k, n) in faces {
        mesh.quad([p(k[0]), p(k[1]), p(k[2]), p(k[3])], [n; 4], BLACK);
    }
}

/// The unit vector along the floor at bearing `a` (radians from +z toward +x).
fn along(a: f32) -> Vec3f {
    vec3f(a.sin(), 0.0, a.cos())
}

/// A T-knob on a collar `r` round at height `y`, pointing along `out` (unit, level): its stem and its bar.
fn t_knob(mesh: &mut Mesh, y: f32, r: f32, out: Vec3f, size: f32) {
    t_knob_at(mesh, vec3f(0.0, y, 0.0), r, out, size);
}

/// `t_knob` on a collar round `c`.
fn t_knob_at(mesh: &mut Mesh, c: Vec3f, r: f32, out: Vec3f, size: f32) {
    let up = vec3f(0.0, 1.0, 0.0);
    let (a, b) = (c + out * (0.9 * r), c + out * (r + 0.026 * size));
    tube(mesh, a, b, 0.0042 * size, 8, true, BLACK);
    let across = Vec3f::cross(up, out);
    tube(mesh, b - across * (0.018 * size), b + across * (0.018 * size), 0.0058 * size, 8, true, BLACK);
}

/// Two flat straps side by side across `side` (unit, level) from `from` to `to`.
fn straps(mesh: &mut Mesh, from: Vec3f, to: Vec3f, side: Vec3f) {
    let s = (to - from).normalize();
    let flat = Vec3f::cross(s, side).normalize();
    for t in [-1.0f32, 1.0] {
        obox(mesh, (from + to) * 0.5 + side * (0.011 * t), [s, flat, side], [0.5 * (to - from).length(), 0.0065, 0.0016]);
    }
}

/// A column from `from` up to `top` (metres over the floor) in telescoping sections of `radii` (bottom first), as many
/// as the height needs (one to 1.15 m, two to 1.95 m, three above), each joint a collar 1.55 times its lower tube
/// with a T-knob along `knob`, in `part`.
fn column(mesh: &mut Mesh, from: f32, top: f32, radii: [f32; 3], knob: Vec3f, part: Part, collar: Part) {
    let up = vec3f(0.0, 1.0, 0.0);
    let n = if top < 1.15 { 1 } else if top < 1.95 { 2 } else { 3 };
    let joints: Vec<f32> = match n {
        1 => vec![],
        2 => vec![(from + 0.55 * (top - from)).min(1.0)],
        _ => {
            let t1 = (from + 0.42 * (top - from)).min(0.95);
            vec![t1, t1 + 0.5 * (top - t1)]
        }
    };
    let mut lo = from;
    for k in 0..n {
        let hi = if k < joints.len() { joints[k] } else { top };
        // (a riser starts inside the collar below it)
        let start = if k == 0 { lo } else { lo - 0.06 };
        tube(mesh, up * start, up * hi, radii[k], 12, true, part);
        if k < joints.len() {
            let rc = 1.55 * radii[k];
            tube(mesh, up * (hi - 0.055), up * (hi + 0.008), rc, 12, true, collar);
            t_knob(mesh, hi - 0.024, rc, knob, 1.0);
        }
        lo = hi;
    }
}

/// A tripod's legs under a column whose top stands `top` metres over the floor, its first leg along bearing `bearing`
/// (radians): the hub a quarter of the way up, the legs about 42 degrees out from it (wider for a low one), each with
/// a rubber foot, a hinge lug and two flat straps from the brace collar. The height its column starts at.
fn tripod_base(mesh: &mut Mesh, top: f32, bearing: f32) -> f32 {
    let up = vec3f(0.0, 1.0, 0.0);
    let hub = (0.28 * top).clamp(0.1, 0.55);
    let reach = (0.9 * hub).max(0.26);
    let hub_r = 0.03;
    let brace_y = (0.28 * hub).max(0.06);
    for k in 0..3 {
        let a = bearing + k as f32 * std::f32::consts::TAU / 3.0;
        let out = along(a);
        let side = Vec3f::cross(up, out);
        let knee = out * (hub_r + 0.008) + up * (hub - 0.006);
        let foot = out * (hub_r + 0.008 + reach) + up * 0.016;
        tube(mesh, knee, foot, 0.0095, 8, true, BLACK);
        let w = (foot - knee).normalize();
        // its rubber foot and the hinge lug on the hub
        tube(mesh, foot - w * 0.03, foot + w * 0.004, 0.0135, 10, true, BLACK);
        obox(mesh, out * (hub_r + 0.004) + up * (hub - 0.004), [out, up, side], [0.012, 0.017, 0.011]);
        // two flat straps from the brace collar to the leg 0.45 of its way down
        straps(mesh, out * 0.026 + up * brace_y, knee + (foot - knee) * 0.45, side);
    }
    // the hub collar with its lock knob, the brace collar
    tube(mesh, up * (hub - 0.032), up * (hub + 0.012), hub_r, 12, true, BLACK);
    t_knob(mesh, hub - 0.01, hub_r, along(bearing + std::f32::consts::PI / 3.0), 1.0);
    tube(mesh, up * (brace_y - 0.013), up * (brace_y + 0.013), 0.026, 12, true, BLACK);
    brace_y - 0.03
}

/// A roller base, its first leg along bearing `bearing` (radians): three flat channel legs from a hub ROLLER_HUB_M up,
/// low and wide out to swivel casters ROLLER_REACH_M out, each braced by two straps from a collar under the hub to
/// its middle; each caster a swivel plate and stem, a fork's two plates, its wheel on an axle trailing outward and a
/// brake tab. The height its column starts at.
fn roller_base(mesh: &mut Mesh, bearing: f32) -> f32 {
    let up = vec3f(0.0, 1.0, 0.0);
    let hub_r = 0.036;
    for k in 0..3 {
        let out = along(bearing + k as f32 * std::f32::consts::TAU / 3.0);
        let side = Vec3f::cross(up, out);
        let knee = out * (hub_r + 0.012) + up * (ROLLER_HUB_M - 0.02);
        let end = out * ROLLER_REACH_M + up * (CASTER_TOP_M + 0.008);
        let w = (end - knee).normalize();
        let flat = Vec3f::cross(w, side).normalize();
        // the leg, a flat channel 28 x 16 mm, and its hinge lug on the hub
        obox(mesh, (knee + end) * 0.5, [w, flat, side], [0.5 * (end - knee).length() + 0.012, 0.008, 0.014]);
        obox(mesh, out * (hub_r + 0.006) + up * (ROLLER_HUB_M - 0.012), [out, up, side], [0.014, 0.024, 0.017]);
        straps(mesh, out * 0.03 + up * ROLLER_BRACE_M, knee + (end - knee) * 0.5, side);
        // the caster
        let c = out * ROLLER_REACH_M;
        tube(mesh, c + up * (CASTER_TOP_M - 0.004), c + up * (CASTER_TOP_M + 0.004), 0.03, 16, true, BLACK);
        tube(mesh, c + up * (CASTER_TOP_M - 0.022), c + up * (CASTER_TOP_M - 0.004), 0.012, 10, true, BLACK);
        let axle = c + out * WHEEL_TRAIL_M + up * WHEEL_R_M;
        let top = c + up * (CASTER_TOP_M - 0.022);
        let f = (axle - top).normalize();
        let across = Vec3f::cross(f, side).normalize();
        for t in [-1.0f32, 1.0] {
            obox(mesh, (top + axle) * 0.5 + side * (0.019 * t), [f, across, side], [0.5 * (axle - top).length() + 0.008, 0.012, 0.0018]);
        }
        tube(mesh, top - side * 0.021, top + side * 0.021, 0.012, 10, true, BLACK);
        tube(mesh, axle - side * 0.014, axle + side * 0.014, WHEEL_R_M, 20, true, BLACK);
        tube(mesh, axle - side * 0.024, axle + side * 0.024, 0.009, 10, true, BLACK);
        obox(mesh, c + out * 0.045 + up * (CASTER_TOP_M - 0.012), [out, up, side], [0.02, 0.003, 0.012]);
    }
    // the hub with its lock knob, the brace collar
    tube(mesh, up * (ROLLER_HUB_M - 0.05), up * (ROLLER_HUB_M + 0.012), hub_r, 12, true, BLACK);
    t_knob(mesh, ROLLER_HUB_M - 0.02, hub_r, along(bearing + std::f32::consts::PI / 3.0), 1.2);
    tube(mesh, up * (ROLLER_BRACE_M - 0.016), up * (ROLLER_BRACE_M + 0.016), 0.03, 12, true, BLACK);
    ROLLER_BRACE_M - 0.03
}

/// `base`'s legs under a column to `top`, and the column's sections' radii.
fn base_of(mesh: &mut Mesh, base: Base, top: f32, bearing: f32) -> (f32, [f32; 3]) {
    match base {
        Base::Tripod => (tripod_base(mesh, top, bearing), [0.015, 0.0115, 0.0095]),
        Base::Roller => (roller_base(mesh, bearing), [0.018, 0.015, 0.012]),
    }
}

/// A light stand whose spigot's top stands `top` metres over the floor on `base`, its first leg along bearing
/// `bearing` (radians): mesh in metres, map axes, origin on the floor under its column.
pub(super) fn light_stand(top: f32, bearing: f32, base: Base) -> Mesh {
    let mut mesh = Mesh::new();
    let up = vec3f(0.0, 1.0, 0.0);
    if top < 0.3 {
        // a turtle plate and a short spigot
        tube(&mut mesh, vec3f(0.0, 0.0, 0.0), vec3f(0.0, 0.014, 0.0), 0.11, 20, true, BLACK);
        tube(&mut mesh, vec3f(0.0, 0.014, 0.0), up * top.max(0.03), 0.008, 10, true, BLACK);
        return mesh;
    }
    let (from, radii) = base_of(&mut mesh, base, top, bearing);
    // the column in its sections up to a collar under the spigot, the spigot into the head's clamp
    let knob = along(bearing + std::f32::consts::PI / 3.0);
    let col_top = top - 0.045;
    column(&mut mesh, from, col_top, radii, knob, BLACK, BLACK);
    tube(&mut mesh, up * (col_top - 0.012), up * (col_top + 0.004), radii[2] + 0.0035, 12, true, BLACK);
    tube(&mut mesh, up * col_top, up * (top + 0.01), 0.008, 10, true, BLACK);
    mesh
}

/// A grip head round `c`: two discs `r` round on a bolt along `side` (unit), its T-handle out past them; an arm goes
/// through the gap between the discs.
fn grip_head(mesh: &mut Mesh, c: Vec3f, r: f32, side: Vec3f) {
    let up = vec3f(0.0, 1.0, 0.0);
    tube(mesh, c - side * 0.03, c - side * 0.002, r, 16, true, BLACK);
    tube(mesh, c + side * 0.002, c + side * 0.03, r, 16, true, BLACK);
    tube(mesh, c + side * 0.03, c + side * 0.07, 0.005, 8, true, BLACK);
    tube(mesh, c + side * 0.07 - up * 0.03, c + side * 0.07 + up * 0.03, 0.006, 8, true, BLACK);
}

/// A C-stand whose arm reaches `arm` metres along `dir` (unit, level) from its column's top to a pin `pin` metres
/// long up into the light's mount, that mount `top` metres over the floor; its base's riser leg along `bearing`.
/// Mesh in metres, map axes, origin on the floor under its column; the mount lies at `dir * arm + side * 0.016`
/// (`side` = up x `dir`) and `top` up from it (`c_stand_mount`).
pub(super) fn c_stand(top: f32, arm: f32, dir: Vec3f, bearing: f32) -> Mesh {
    let mut mesh = Mesh::new();
    let up = vec3f(0.0, 1.0, 0.0);
    let pin = 0.07;
    let head_y = top - pin;
    // The turtle base: three legs on stacked mounts, each down to a round pad; the top one the riser leg, its far
    // part higher so a second stand's base can sit under it.
    for (k, h) in [0.045f32, 0.1, 0.155].into_iter().enumerate() {
        let out = along(bearing + k as f32 * std::f32::consts::TAU / 3.0);
        tube(&mut mesh, up * (h - 0.024), up * (h + 0.024), 0.031, 12, true, STEEL);
        let reach = [0.44f32, 0.47, 0.5][k];
        let from = out * 0.028 + up * h;
        let foot = out * reach + up * 0.022;
        if k == 2 {
            let bend = out * (0.45 * reach) + up * 0.17;
            tube(&mut mesh, from, bend, 0.0105, 8, true, STEEL);
            tube(&mut mesh, bend, foot, 0.0105, 8, true, STEEL);
        } else {
            tube(&mut mesh, from, foot, 0.0105, 8, true, STEEL);
        }
        tube(&mut mesh, out * reach, out * reach + up * 0.016, 0.021, 12, true, BLACK);
        t_knob(&mut mesh, h, 0.031, along(bearing + (k as f32 + 0.5) * std::f32::consts::TAU / 3.0), 1.2);
    }
    // The column to the grip head.
    let side = Vec3f::cross(up, dir).normalize();
    column(&mut mesh, 0.02, head_y - 0.035, [0.02, 0.0175, 0.0125], -side, STEEL, BLACK);
    let g0 = up * head_y;
    grip_head(&mut mesh, g0, 0.032, side);
    tube(&mut mesh, up * (head_y - 0.06), up * (head_y - 0.028), 0.0145, 12, true, BLACK);
    // the arm through the grip head's gap, past it behind, to the second grip head and the pin up into the mount
    let a0 = g0 - dir * 0.2 + side * 0.016;
    let a1 = g0 + dir * arm + side * 0.016;
    tube(&mut mesh, a0, a1 + dir * 0.03, 0.0125, 10, true, STEEL);
    let g1 = g0 + dir * arm + side * 0.016;
    grip_head(&mut mesh, g1 - side * 0.016, 0.027, side);
    tube(&mut mesh, g1 + up * 0.02, g1 + up * (pin + 0.01), 0.008, 10, true, STEEL);
    mesh
}

/// A boom on `base` whose arm reaches `arm` metres along `dir` (unit, level) from the grip head at its column's top to
/// a pin up into the light's mount, that mount `top` metres over the floor, and as far again as a third of it behind
/// to its counterweight; its base's first leg along `bearing`. Mesh in metres, map axes, origin on the floor under its
/// column; the mount lies where a C-stand's would (`c_stand_mount`).
pub(super) fn boom_stand(top: f32, arm: f32, dir: Vec3f, bearing: f32, base: Base) -> Mesh {
    let mut mesh = Mesh::new();
    let up = vec3f(0.0, 1.0, 0.0);
    let pin = 0.07;
    let head_y = top - pin;
    let side = Vec3f::cross(up, dir).normalize();
    let (from, radii) = base_of(&mut mesh, base, head_y, bearing);
    column(&mut mesh, from, head_y - 0.035, radii, -side, BLACK, BLACK);
    let g0 = up * head_y;
    grip_head(&mut mesh, g0, 0.034, side);
    tube(&mut mesh, up * (head_y - 0.06), up * (head_y - 0.028), radii[2] + 0.004, 12, true, BLACK);
    // the arm through the grip head, its counterweight on the back end, the grip head and the pin at the front
    let back = (0.35 * arm).clamp(0.3, 0.7);
    let a0 = g0 - dir * back + side * 0.016;
    let a1 = g0 + dir * (arm + 0.03) + side * 0.016;
    tube(&mut mesh, a0, a1, 0.014, 12, true, BLACK);
    tube(&mut mesh, a0 - dir * 0.01, a0 + dir * 0.11, 0.055, 18, true, BLACK);
    let g1 = g0 + dir * arm + side * 0.016;
    grip_head(&mut mesh, g1 - side * 0.016, 0.027, side);
    tube(&mut mesh, g1 + up * 0.02, g1 + up * (pin + 0.01), 0.008, 10, true, BLACK);
    mesh
}

/// Where a C-stand's (`c_stand`) or a boom's (`boom_stand`) mount lies from its column's foot, level: along its arm and
/// the grip head's gap.
pub(super) fn c_stand_mount(arm: f32, dir: Vec3f) -> Vec3f {
    let side = Vec3f::cross(vec3f(0.0, 1.0, 0.0), dir).normalize();
    dir * arm + side * 0.016
}

/// A head's yoke at real size into `mesh` (metres, map axes, from the stand's origin): its pivots on the head's left
/// and right sides at `pivots`, its bar's underside `bar` over the floor, the receiver under the bar's middle (where
/// the stand's spigot or a boom's pin stands): two flat arms from just over the pivots down to the bar, outside the
/// head's sides; at each pivot the bolt through the arm and a lock knob with its lever; the bar from arm to arm; the
/// receiver block with its T-screw. Its arms stand plumb: the head tilts in the yoke.
pub(super) fn yoke(mesh: &mut Mesh, pivots: [Vec3f; 2], bar: f32) {
    let up = vec3f(0.0, 1.0, 0.0);
    let span = pivots[1] - pivots[0];
    let level = vec3f(span.x, 0.0, span.z);
    let a = if level.length() > 1.0e-4 { level.normalize() } else { vec3f(1.0, 0.0, 0.0) };
    let fwd = Vec3f::cross(up, a);
    let mut centres = [Vec3f::default(); 2];
    for (k, (p, o)) in [(pivots[0], -a), (pivots[1], a)].into_iter().enumerate() {
        let c = vec3f(p.x, 0.0, p.z) + o * (YOKE_GAP_M + 0.5 * YOKE_T_M);
        centres[k] = c;
        let (y0, y1) = (bar, p.y + 0.035);
        obox(mesh, c + up * (0.5 * (y0 + y1)), [o, up, fwd], [0.5 * YOKE_T_M, 0.5 * (y1 - y0), 0.5 * YOKE_W_M]);
        // the bolt from the head's side through the arm, the lock knob outside it and its lever
        let at = c + up * p.y + o * (0.5 * YOKE_T_M);
        tube(mesh, p, at + o * 0.004, 0.009, 10, true, BLACK);
        tube(mesh, at, at + o * 0.016, 0.026, 16, true, BLACK);
        tube(mesh, at + o * 0.016, at + o * 0.03, 0.01, 10, true, BLACK);
        tube(mesh, at + o * 0.03 - up * 0.03, at + o * 0.03 + up * 0.012, 0.006, 8, true, BLACK);
    }
    let mid = (centres[0] + centres[1]) * 0.5;
    let half = 0.5 * (centres[1] - centres[0]).length() + 0.5 * YOKE_T_M;
    obox(mesh, mid + up * (bar + 0.5 * YOKE_BAR_M), [a, up, fwd], [half, 0.5 * YOKE_BAR_M, 0.5 * YOKE_W_M]);
    let receiver = vec3f(mid.x, bar - 0.5 * RECEIVER_M, mid.z);
    obox(mesh, receiver, [a, up, fwd], [RECEIVER_HALF_M, 0.5 * RECEIVER_M, RECEIVER_HALF_M]);
    t_knob_at(mesh, receiver, RECEIVER_HALF_M, fwd, 1.0);
}
