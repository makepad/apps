//! A roof's plant (`RoomParams::plant`): what stands on a real flat roof besides its stair head, built from rules after
//! the kinds of plant real roofs carry (their shapes and how each stands, never anyone's meshes): split condensers in a
//! row on a galvanised rack, a packaged rooftop unit on two steel beams with its fan shrouds on top, a telecom mast on a concrete ballast box with drum dishes, vents (mushroom caps, turbines on their
//! curbs, a stack), a duct run on pipe stands up a riser under a rain cap, and a water tank on a braced stand. Nothing
//! stands straight on the deck: each on its skids, rack, beams, ballast, curb or stand.
//!
//! The bodies are the room's solid parts (room.rs `Part`): boxes along the room's axes and cylinders standing up or
//! lying along one of them (`Shape`), so they are cast, mirrored by the wet deck, throw the sun's shadow and stand in
//! the floods' light. The thin steel (the rack's legs, the lattice, the stands, a ladder, whips) is rods drawn over the
//! room with their faded edge, as a light's stand is. Every piece of one plant is in one group (`Plant::groups`) whose
//! box a ray tests before its pieces, so a roof's plant costs a ray that passes it one box test.
//!
//! Their faces (`surface`) are drawn in metres on the face: a condenser's fan behind its guard of rings and spokes, a
//! packaged unit's panel seams and its coil's fins, a drum's radome, a duct's flanges, a tank's plate courses. Every
//! fine thing (a guard's wires 2 cm apart, fins 3 mm apart, louvre blades) is box-filtered over the footprint
//! (`bars`): it reads within a few metres and is its mean further off, never a moire.
use makepad_draw::*;

use super::params::{RoomPlant, ROOM_WALL_NAMES};
use super::patterns::{fbm, gl, h01, smooth};
use super::room_material::{self, RoomMaterial, Side, Surface, Weather};
use crate::noise::hash3_u32;

/// What a solid part of the plant is (`Piece`), for its face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// A split condenser's painted casing: its fan's guard on its front, louvre slots in its service end.
    Condenser,
    /// Galvanised or painted steel: a rack's rails and legs, beams, a base rail, a curb, a ring beam, a cable tray.
    Steel,
    /// A rubber pad under a leg.
    Pad,
    /// A packaged unit's casing: panels with their seams and latches, the condenser coil at its end.
    Unit,
    /// A rain hood over an intake: a louvre on its face, dark under it.
    Hood,
    /// A fan shroud standing on a unit: galvanised round its side, the fan dark under its guard on top.
    Shroud,
    /// Precast concrete: a mast's ballast box.
    Ballast,
    /// A microwave drum dish: its white radome toward its bearing, its grey drum and back.
    Drum,
    /// A panel antenna: a tall white box.
    Antenna,
    /// A vent's galvanised pipe, cap or curb.
    Vent,
    /// A turbine vent's ribbed head.
    Turbine,
    /// A rectangular galvanised duct: flanges every section, a cross break on its faces.
    Duct,
    /// A water tank's painted plates in courses, its lid.
    Tank,
}

/// A solid part's shape: a box along the room's axes, or a cylinder whose axis runs along the room's axis 0 (x), 1 (y,
/// standing) or 2 (z), its round section filling the box across.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Box,
    Cylinder(u8),
}

/// One solid part of the plant (map frame, metres from the camera): its box, its shape, what it is and its look.
#[derive(Clone, Copy, Debug)]
pub struct PlantPart {
    pub lo: Vec3f,
    pub hi: Vec3f,
    pub shape: Shape,
    pub piece: Piece,
    pub look: u16,
}

/// How one piece of the plant looks: its paint, the way its front faces (out of it, level), its fans (centre, radius:
/// on a condenser's front, on a shroud's top), the box of the body it belongs to (for a face's place on it), how worn
/// it is and its own seed.
#[derive(Clone, Copy, Debug)]
pub struct PlantLook {
    pub paint: Vec3f,
    pub front: Vec3f,
    pub fans: [(Vec3f, f32); 2],
    pub fan_count: u8,
    pub lo: Vec3f,
    pub hi: Vec3f,
    pub seed: u32,
}

/// A roof's plant built from its settings: the solid parts, grouped one group a plant item (its box and its parts'
/// range), each part's look, and the thin steel as rods (from, to, radius, albedo), grouped the same way.
#[derive(Debug, Default)]
pub struct Plant {
    pub parts: Vec<PlantPart>,
    pub groups: Vec<(Vec3f, Vec3f, usize, usize)>,
    pub looks: Vec<PlantLook>,
    pub rods: Vec<Vec<(Vec3f, Vec3f, f32, f32)>>,
}

/// Galvanised steel's albedo, a rack's or a stand's; a dark painted beam's; rubber's; precast concrete's.
const GALVANISED: f32 = 0.42;
const DARK_STEEL: f32 = 0.12;
const RUBBER: f32 = 0.04;
const CONCRETE: [f32; 3] = [0.4, 0.4, 0.38];
/// A condenser's guard: its rings' pitch and its wires' width, its spokes and their width, metres; the fan's recess
/// and the blades' and the hub's albedo.
const GUARD_PITCH: f32 = 0.022;
const GUARD_WIRE: f32 = 0.0035;
const GUARD_SPOKES: f32 = 8.0;
const GUARD_SPOKE: f32 = 0.005;
const GUARD_ALBEDO: f32 = 0.32;
const FAN_RECESS: f32 = 0.03;
const FAN_BLADE: f32 = 0.08;
/// A coil's fins (pitch, width) and its frame, metres; its albedo: dark aluminium between dark copper tubes.
const FIN_PITCH: f32 = 0.004;
const FIN_WIDTH: f32 = 0.0012;
const COIL_ALBEDO: f32 = 0.07;
const FIN_ALBEDO: f32 = 0.3;

/// The share of a footprint `foot` wide round `x` that bars `width` wide, one every `period` from 0 (each centred on
/// k period), cover: the box filter of the bars, exact at any footprint (a footprint over many periods reads their
/// mean, width over period).
pub fn bars(x: f32, period: f32, width: f32, foot: f32) -> f32 {
    // the bars' cover summed from 0 to x, with the bars shifted to start at 0
    let to = |x: f32| {
        let s = x + 0.5 * width;
        let whole = (s / period).floor();
        whole * width + (s - whole * period).min(width)
    };
    let f = foot.max(1.0e-6);
    ((to(x + 0.5 * f) - to(x - 0.5 * f)) / f).clamp(0.0, 1.0)
}

/// The period nearest `period` (m) that a whole number of fit round a circle of radius `r`, so a pattern drawn by its
/// angle from atan2 meets itself where the angle wraps.
fn round_period(r: f32, period: f32) -> f32 {
    let turn = std::f32::consts::TAU * r;
    turn / (turn / period).round().max(1.0)
}

/// A band `half` either side of 0 at `x`, box-filtered over `foot`.
fn band(x: f32, half: f32, foot: f32) -> f32 {
    let w = foot.max(1.0e-6);
    let lo = (x - 0.5 * w).max(-half);
    let hi = (x + 0.5 * w).min(half);
    ((hi - lo) / w).clamp(0.0, 1.0)
}

fn mix(a: Vec3f, b: Vec3f, t: f32) -> Vec3f {
    a + (b - a) * t
}

/// `v` with each component made positive (a level axis' extent along the room's axes).
fn absv(v: Vec3f) -> Vec3f {
    vec3f(v.x.abs(), v.y.abs(), v.z.abs())
}

fn rgb(c: [f32; 3]) -> Vec3f {
    vec3f(c[0], c[1], c[2])
}

/// The way out of a face toward `side` (`ROOM_WALL_NAMES`), map frame (north is -z).
pub(crate) fn out_of(side: &str) -> Vec3f {
    match ROOM_WALL_NAMES.iter().position(|n| side.trim().eq_ignore_ascii_case(n)) {
        Some(0) => vec3f(0.0, 0.0, -1.0),
        Some(1) => vec3f(0.0, 0.0, 1.0),
        Some(2) => vec3f(1.0, 0.0, 0.0),
        _ => vec3f(-1.0, 0.0, 0.0),
    }
}

/// A plant item's frame on the floor: its foot (map frame), the way it faces (`f`) and the way across it (`s`), both
/// level and along the room's axes.
#[derive(Clone, Copy)]
struct Frame {
    at: Vec3f,
    f: Vec3f,
    s: Vec3f,
}

impl Frame {
    /// The point `a` along f, `b` along s and `y` up from the foot.
    fn p(&self, a: f32, b: f32, y: f32) -> Vec3f {
        self.at + self.f * a + self.s * b + vec3f(0.0, y, 0.0)
    }

    /// A box round `a` along f and `b` along s, `ha` and `hb` either side, from `y0` to `y1` over the foot.
    fn cuboid(&self, a: f32, b: f32, ha: f32, hb: f32, y0: f32, y1: f32) -> (Vec3f, Vec3f) {
        let c = self.p(a, b, 0.0);
        let ex = self.f.x.abs() * ha + self.s.x.abs() * hb;
        let ez = self.f.z.abs() * ha + self.s.z.abs() * hb;
        (vec3f(c.x - ex, self.at.y + y0, c.z - ez), vec3f(c.x + ex, self.at.y + y1, c.z + ez))
    }
}

/// Collects one plant item's parts, looks and rods.
struct Build<'a> {
    plant: &'a mut Plant,
    rods: Vec<(Vec3f, Vec3f, f32, f32)>,
}

impl Build<'_> {
    fn look(&mut self, look: PlantLook) -> u16 {
        self.plant.looks.push(look);
        (self.plant.looks.len() - 1) as u16
    }

    fn part(&mut self, (lo, hi): (Vec3f, Vec3f), shape: Shape, piece: Piece, look: u16) {
        self.plant.parts.push(PlantPart { lo, hi, shape, piece, look });
    }

    /// A cylinder standing up round (x, z) of radius `r` from `y0` to `y1` (map frame).
    fn upright(&mut self, c: Vec3f, r: f32, y0: f32, y1: f32, piece: Piece, look: u16) {
        self.part((vec3f(c.x - r, y0, c.z - r), vec3f(c.x + r, y1, c.z + r)), Shape::Cylinder(1), piece, look);
    }

    /// A cylinder lying along room axis `axis` (0 or 2) round `c`, radius `r`, from `a0` to `a1` along that axis.
    fn lying(&mut self, c: Vec3f, axis: u8, r: f32, a0: f32, a1: f32, piece: Piece, look: u16) {
        let (lo, hi) = if axis == 0 { (vec3f(a0, c.y - r, c.z - r), vec3f(a1, c.y + r, c.z + r)) } else { (vec3f(c.x - r, c.y - r, a0), vec3f(c.x + r, c.y + r, a1)) };
        self.part((lo, hi), Shape::Cylinder(axis), piece, look);
    }

    fn rod(&mut self, a: Vec3f, b: Vec3f, radius: f32, albedo: f32) {
        self.rods.push((a, b, radius, albedo));
    }
}

/// Whether a plant item is a helipad (its paint and its lights, room_marks.rs `Helipad`, not a solid piece).
pub(crate) fn is_helipad(item: &RoomPlant) -> bool {
    item.kind.trim().eq_ignore_ascii_case("helipad")
}

/// The plant `items` in the room box `min..max` (map frame), its middle `mid`: each item's parts held inside the room
/// (an item whose parts would leave the box, or stand on the camera, is left out whole).
pub fn build(items: &[RoomPlant], min: Vec3f, max: Vec3f) -> Plant {
    let mut plant = Plant::default();
    let mid = (min + max) * 0.5;
    // (a helipad is paint and lights on the deck, no solid part: room_marks.rs `Helipad`)
    for item in items.iter().filter(|item| !is_helipad(item)) {
        let f = out_of(&item.facing);
        let s = vec3f(-f.z, 0.0, f.x);
        let frame = Frame { at: vec3f(mid.x + item.east_m, min.y, mid.z - item.north_m), f, s };
        let start = plant.parts.len();
        let looks = plant.looks.len();
        let mut b = Build { plant: &mut plant, rods: Vec::new() };
        let seed = hash3_u32(item.seed as i32, 0x706c, 0x616e, 0x7417);
        match item.kind.trim().to_ascii_lowercase().as_str() {
            "packaged_unit" => packaged_unit(&mut b, frame, item.count.clamp(1, 3), seed),
            "mast" => mast(&mut b, frame, item.length_m.clamp(6.0, 16.0), item.count.clamp(1, 6), seed),
            "vents" => vents(&mut b, frame, item.count.clamp(1, 6), seed),
            "duct" => duct(&mut b, frame, item.length_m, seed),
            "tank" => tank(&mut b, frame, item.length_m.clamp(2.0, 6.0), seed),
            _ => condensers(&mut b, frame, item.count, seed),
        }
        let Build { rods, .. } = b;
        // the item's box: its parts' and its rods'
        let (mut lo, mut hi) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
        for p in &plant.parts[start..] {
            lo = vec3f(lo.x.min(p.lo.x), lo.y.min(p.lo.y), lo.z.min(p.lo.z));
            hi = vec3f(hi.x.max(p.hi.x), hi.y.max(p.hi.y), hi.z.max(p.hi.z));
        }
        for &(a, c, r, _) in &rods {
            lo = vec3f(lo.x.min(a.x.min(c.x) - r), lo.y.min(a.y.min(c.y) - r), lo.z.min(a.z.min(c.z) - r));
            hi = vec3f(hi.x.max(a.x.max(c.x) + r), hi.y.max(a.y.max(c.y) + r), hi.z.max(a.z.max(c.z) + r));
        }
        // (held inside the room and off the camera: else the item is left out whole)
        let inside = lo.x >= min.x && lo.z >= min.z && hi.x <= max.x && hi.z <= max.z && hi.y <= max.y;
        let clear = 0.4;
        let on_camera = lo.x - clear < 0.0 && hi.x + clear > 0.0 && lo.z - clear < 0.0 && hi.z + clear > 0.0 && lo.y < 0.0;
        if start == plant.parts.len() || !inside || on_camera {
            if start < plant.parts.len() {
                let why = if on_camera { "it would stand on the camera" } else { "it would leave the room (its walls or its height)" };
                log!("hdri room: the roof's {} at {:.1} m east, {:.1} m north is left out: {why}", item.kind.trim(), item.east_m, item.north_m);
            }
            plant.parts.truncate(start);
            plant.looks.truncate(looks);
            continue;
        }
        plant.groups.push((lo, hi, start, plant.parts.len()));
        plant.rods.push(rods);
    }
    plant
}

/// A condenser's casing paint from its hash: cream, white or light grey, a little each its own.
fn casing(h: u32) -> Vec3f {
    let c = match (h01(h, 11) * 3.0) as u32 {
        0 => [0.72, 0.7, 0.64],
        1 => [0.75, 0.75, 0.73],
        _ => [0.6, 0.62, 0.62],
    };
    rgb(c) * (0.95 + 0.07 * h01(h, 12))
}

/// `count` split condensers side by side along s on a galvanised rack, their fans toward f: each a single-fan unit, a
/// tall one with two fans stacked or a wide one with two side by side (its hash); the rack two rails on legs every
/// 1.6 m standing on rubber pads, a cable tray along its back.
fn condensers(b: &mut Build, fr: Frame, count: u32, seed: u32) {
    let rail_top = 0.38;
    let gap = 0.2;
    // (width, depth, height, fans: 1 single, 2 stacked, 3 side by side)
    let units: Vec<(f32, f32, f32, u8, u32)> = (0..count)
        .map(|k| {
            let h = hash3_u32(k as i32, 1, 2, seed);
            let v = h01(h, 1);
            if v < 0.55 {
                (0.88 + 0.08 * h01(h, 2), 0.36, 0.68 + 0.08 * h01(h, 3), 1, h)
            } else if v < 0.8 {
                (0.95, 0.38, 1.3, 2, h)
            } else {
                (1.25, 0.4, 0.92, 3, h)
            }
        })
        .collect();
    let total: f32 = units.iter().map(|u| u.0).sum::<f32>() + gap * (count.max(1) - 1) as f32;
    let half = 0.5 * total + 0.1;
    let rack = b.look(PlantLook { paint: Vec3f::all(GALVANISED), front: fr.f, fans: [(Vec3f::default(), 0.0); 2], fan_count: 0, lo: fr.at, hi: fr.at, seed });
    // the rails, front and back, under the casings' feet
    for a in [-0.13, 0.13] {
        b.part(fr.cuboid(a, 0.0, 0.025, half, rail_top - 0.05, rail_top), Shape::Box, Piece::Steel, rack);
    }
    // legs every 1.6 m or less, front and back, each on its pad
    let legs = (2.0 * half / 1.6).ceil().max(1.0) as i32;
    let pad = b.look(PlantLook { paint: Vec3f::all(RUBBER), ..b.plant.looks[rack as usize] });
    for k in 0..=legs {
        let along = -half + 0.04 + (2.0 * half - 0.08) * k as f32 / legs as f32;
        for a in [-0.13, 0.13] {
            b.part(fr.cuboid(a, along, 0.025, 0.025, 0.03, rail_top - 0.05), Shape::Box, Piece::Steel, rack);
            b.part(fr.cuboid(a, along, 0.08, 0.08, 0.0, 0.03), Shape::Box, Piece::Pad, pad);
        }
    }
    // the cable tray behind the rack, low
    b.part(fr.cuboid(-0.3, 0.0, 0.09, half, 0.1, 0.16), Shape::Box, Piece::Steel, rack);
    let mut along = -0.5 * total;
    for &(w, d, h, kind, hu) in &units {
        let mid = along + 0.5 * w;
        along += w + gap;
        let (lo, hi) = fr.cuboid(0.0, mid, 0.5 * d, 0.5 * w, rail_top, rail_top + h);
        let face = rail_top;
        let fan = |b_off: f32, y: f32, r: f32| (fr.p(0.5 * d, mid + b_off, face + y), r);
        let (fans, n) = match kind {
            1 => ([fan(-0.12 * w, 0.5 * h, 0.27), (Vec3f::default(), 0.0)], 1),
            2 => ([fan(0.0, 0.27 * h, 0.27), fan(0.0, 0.73 * h, 0.27)], 2),
            _ => ([fan(-0.25 * w, 0.5 * h, 0.29), fan(0.25 * w, 0.5 * h, 0.29)], 2),
        };
        let look = b.look(PlantLook { paint: casing(hu), front: fr.f, fans, fan_count: n, lo, hi, seed: hu });
        b.part((lo, hi), Shape::Box, Piece::Condenser, look);
    }
}

/// A packaged rooftop unit: its casing 3.4 m long along f, 1.9 wide and 1.16 high on a base rail, on two steel beams
/// across it standing on pads; the condenser coil at its end toward f and along its sides' last 1.5 m, `fans` shrouds
/// on its top over the coil, a rain hood over the intake on one side at the other end.
fn packaged_unit(b: &mut Build, fr: Frame, fans: u32, seed: u32) {
    let (l, w) = (3.4, 1.9);
    let (beam_top, rail_top, top) = (0.22, 0.34, 1.5);
    let paint = match (h01(seed, 1) * 3.0) as u32 {
        0 => vec3f(0.6, 0.57, 0.48),
        1 => vec3f(0.55, 0.56, 0.55),
        _ => vec3f(0.62, 0.62, 0.6),
    };
    let steel = b.look(PlantLook { paint: Vec3f::all(DARK_STEEL), front: fr.f, fans: [(Vec3f::default(), 0.0); 2], fan_count: 0, lo: fr.at, hi: fr.at, seed });
    for a in [-1.1, 1.1] {
        b.part(fr.cuboid(a, 0.0, 0.08, 0.5 * w + 0.3, 0.03, beam_top), Shape::Box, Piece::Steel, steel);
        for s in [-0.5 * w - 0.2, 0.5 * w + 0.2] {
            b.part(fr.cuboid(a, s, 0.12, 0.12, 0.0, 0.03), Shape::Box, Piece::Pad, steel);
        }
    }
    let rail = b.look(PlantLook { paint: Vec3f::all(GALVANISED * 0.8), ..b.plant.looks[steel as usize] });
    b.part(fr.cuboid(0.0, 0.0, 0.5 * l, 0.5 * w, beam_top, rail_top), Shape::Box, Piece::Steel, rail);
    let body = fr.cuboid(0.0, 0.0, 0.5 * l - 0.01, 0.5 * w - 0.01, rail_top, top);
    let fan_at = |k: u32| fr.p(0.5 * l - 0.55 - 0.95 * k as f32, 0.0, top);
    let r = 0.38;
    let shroud_fans = [(fan_at(0), r), (fan_at(1), r)];
    let look = b.look(PlantLook { paint, front: fr.f, fans: shroud_fans, fan_count: fans.min(2) as u8, lo: body.0, hi: body.1, seed });
    b.part(body, Shape::Box, Piece::Unit, look);
    for k in 0..fans {
        let c = fan_at(k);
        let shroud = b.look(PlantLook { fans: [(vec3f(c.x, top + 0.22, c.z), r - 0.02), (Vec3f::default(), 0.0)], fan_count: 1, ..b.plant.looks[look as usize] });
        b.upright(c, r, fr.at.y + top, fr.at.y + top + 0.22, Piece::Shroud, shroud);
    }
    // the rain hood over the intake, on the side its seed picks, near the far end
    let side = if h01(seed, 2) < 0.5 { 1.0 } else { -1.0 };
    let hood = fr.cuboid(-0.5 * l + 0.75, side * (0.5 * w + 0.14), 0.45, 0.14, 0.72, 1.32);
    let hood_look = b.look(PlantLook { paint: paint * 0.95, front: fr.s * side, lo: hood.0, hi: hood.1, ..b.plant.looks[look as usize] });
    b.part(hood, Shape::Box, Piece::Hood, hood_look);
}

/// A telecom mast: a precast ballast box 3 m square, a square lattice 1.2 m across up 70 % of `height` (legs, ties
/// every 1.25 m and a diagonal on each face of each panel, as rods), a pole on to the top and two whips over it;
/// `dishes` drum dishes on the lattice's faces (the first toward f, then round), each its own size; three panel
/// antennas high on three faces.
fn mast(b: &mut Build, fr: Frame, height: f32, dishes: u32, seed: u32) {
    let base = 0.75;
    let ballast = b.look(PlantLook { paint: rgb(CONCRETE), front: fr.f, fans: [(Vec3f::default(), 0.0); 2], fan_count: 0, lo: fr.at, hi: fr.at, seed });
    b.part(fr.cuboid(0.0, 0.0, 1.5, 1.5, 0.0, base), Shape::Box, Piece::Ballast, ballast);
    let half = 0.6;
    let lattice_top = base + 0.7 * height;
    let corners = [(-half, -half), (half, -half), (half, half), (-half, half)];
    let leg = |k: usize, y: f32| fr.p(corners[k % 4].0, corners[k % 4].1, y);
    for k in 0..4 {
        b.rod(leg(k, base), leg(k, lattice_top), 0.035, GALVANISED);
    }
    let panels = ((lattice_top - base) / 1.25).round().max(1.0) as usize;
    let step = (lattice_top - base) / panels as f32;
    for i in 0..=panels {
        let y = base + i as f32 * step;
        for k in 0..4 {
            b.rod(leg(k, y), leg(k + 1, y), 0.018, GALVANISED);
        }
        if i < panels {
            for k in 0..4 {
                let (a, c) = if (i + k) % 2 == 0 { (leg(k, y), leg(k + 1, y + step)) } else { (leg(k + 1, y), leg(k, y + step)) };
                b.rod(a, c, 0.014, GALVANISED);
            }
        }
    }
    let top = base + height;
    b.rod(fr.p(0.0, 0.0, lattice_top - 0.5), fr.p(0.0, 0.0, top), 0.055, GALVANISED);
    // (struts from the lattice's top corners to the pole)
    for k in 0..4 {
        b.rod(leg(k, lattice_top), fr.p(0.0, 0.0, lattice_top + 0.6), 0.015, GALVANISED);
    }
    b.rod(fr.p(0.15, 0.0, top - 0.3), fr.p(0.15, 0.0, top + 2.4), 0.012, 0.25);
    b.rod(fr.p(-0.12, 0.1, top - 0.2), fr.p(-0.12, 0.1, top + 1.6), 0.01, 0.25);
    let white = b.look(PlantLook { paint: vec3f(0.74, 0.74, 0.72), ..b.plant.looks[ballast as usize] });
    // three panel antennas high on three faces, a hand off the lattice
    for (dir, along) in [(fr.f, 0.0f32), (fr.s, 0.2), (fr.s * -1.0, -0.2)] {
        let side = vec3f(-dir.z, 0.0, dir.x);
        let c = fr.at + dir * (half + 0.22) + side * along;
        let (ex, ez) = (dir.x.abs() * 0.06 + side.x.abs() * 0.15, dir.z.abs() * 0.06 + side.z.abs() * 0.15);
        let (y0, y1) = (lattice_top - 1.55, lattice_top - 0.1);
        b.part((vec3f(c.x - ex, fr.at.y + y0, c.z - ez), vec3f(c.x + ex, fr.at.y + y1, c.z + ez)), Shape::Box, Piece::Antenna, white);
        b.rod(fr.at + dir * half + side * along + vec3f(0.0, y0 + 0.3, 0.0), c - dir * 0.06 + vec3f(0.0, y0 + 0.3, 0.0), 0.02, GALVANISED);
        b.rod(fr.at + dir * half + side * along + vec3f(0.0, y1 - 0.3, 0.0), c - dir * 0.06 + vec3f(0.0, y1 - 0.3, 0.0), 0.02, GALVANISED);
    }
    // the drums: round the faces from f, up the lattice between a third of it and under the antennas
    let bearings = [fr.f, fr.s, fr.f * -1.0, fr.s * -1.0];
    let (low, high) = (base + 0.3 * (lattice_top - base), lattice_top - 2.0);
    for k in 0..dishes {
        let h = hash3_u32(k as i32, 7, 9, seed);
        let dir = bearings[(k as usize + (k as usize / 4)) % 4];
        let side = vec3f(-dir.z, 0.0, dir.x);
        let r = 0.3 + 0.28 * h01(h, 1);
        let depth = 0.2 + 0.4 * r;
        let y = if dishes > 1 { low + (high - low) * ((k as f32 + 0.35 * h01(h, 2)) / dishes as f32) } else { 0.5 * (low + high) };
        let off = 0.3 * (h01(h, 3) - 0.5);
        let back = half + 0.14;
        let c = fr.at + side * off + vec3f(0.0, y, 0.0);
        let axis = if dir.x.abs() > 0.5 { 0 } else { 2 };
        let along = |d: f32| if axis == 0 { c.x + dir.x * d } else { c.z + dir.z * d };
        let (a0, a1) = (along(back), along(back + depth));
        let look = b.look(PlantLook { paint: vec3f(0.78, 0.78, 0.76), front: dir, fans: [(c + dir * (back + depth), r), (Vec3f::default(), 0.0)], fan_count: 1, lo: c, hi: c, seed: h });
        b.lying(c, axis, r, a0.min(a1), a0.max(a1), Piece::Drum, look);
        // its mount: two arms back to the lattice
        for dy in [-0.5 * r, 0.5 * r] {
            b.rod(c + dir * half + vec3f(0.0, dy, 0.0), c + dir * back + vec3f(0.0, dy, 0.0), 0.025, GALVANISED);
        }
    }
}

/// `count` vents round the point (each its own kind, size and place from the seed, none closer than 0.9 m to
/// another): a mushroom vent (a pipe under a wider cap), a turbine on its curb, a stack under a rain cap; each pipe's
/// foot in a lead flashing.
fn vents(b: &mut Build, fr: Frame, count: u32, seed: u32) {
    let metal = b.look(PlantLook { paint: Vec3f::all(0.48), front: fr.f, fans: [(Vec3f::default(), 0.0); 2], fan_count: 0, lo: fr.at, hi: fr.at, seed });
    let lead = b.look(PlantLook { paint: Vec3f::all(0.2), ..b.plant.looks[metal as usize] });
    let mut placed: Vec<Vec3f> = Vec::new();
    for k in 0..count {
        let h = hash3_u32(k as i32, 3, 5, seed);
        // a place: the first of a few tries clear of the others
        let mut at = fr.at;
        for t in 0..8u32 {
            let a = std::f32::consts::TAU * h01(h, 20 + t);
            let r = if k == 0 && t == 0 { 0.0 } else { 0.6 + 1.4 * h01(h, 40 + t) };
            let p = fr.at + vec3f(a.cos() * r, 0.0, a.sin() * r);
            at = p;
            if placed.iter().all(|q| (*q - p).length() > 0.9) {
                break;
            }
        }
        placed.push(at);
        let y0 = fr.at.y;
        let tone = b.look(PlantLook { paint: Vec3f::all(0.42 + 0.12 * h01(h, 2)), seed: h, ..b.plant.looks[metal as usize] });
        // (each kind in turn from one the seed picks, so a cluster mixes them)
        match (k + (h01(seed, 1) * 3.0) as u32) % 3 {
            0 => {
                let (rp, tall) = (0.07 + 0.04 * h01(h, 3), 0.5 + 0.4 * h01(h, 4));
                b.upright(at, rp + 0.05, y0, y0 + 0.06, Piece::Vent, lead);
                b.upright(at, rp, y0 + 0.06, y0 + tall, Piece::Vent, tone);
                b.upright(at, 2.4 * rp, y0 + tall + 0.06, y0 + tall + 0.16, Piece::Vent, tone);
                for k in 0..3 {
                    let a = k as f32 * std::f32::consts::TAU / 3.0;
                    let o = vec3f(a.cos(), 0.0, a.sin()) * rp;
                    b.rod(at + o + vec3f(0.0, tall - 0.04, 0.0), at + o * 1.6 + vec3f(0.0, tall + 0.06, 0.0), 0.006, 0.45);
                }
            }
            1 => {
                b.part((vec3f(at.x - 0.29, y0, at.z - 0.29), vec3f(at.x + 0.29, y0 + 0.24, at.z + 0.29)), Shape::Box, Piece::Vent, tone);
                b.upright(at, 0.19, y0 + 0.24, y0 + 0.33, Piece::Vent, tone);
                b.upright(at, 0.27, y0 + 0.33, y0 + 0.71, Piece::Turbine, tone);
                b.upright(at, 0.13, y0 + 0.71, y0 + 0.76, Piece::Vent, tone);
            }
            _ => {
                let (rp, tall) = (0.11 + 0.04 * h01(h, 3), 1.1 + 0.5 * h01(h, 4));
                b.upright(at, rp + 0.05, y0, y0 + 0.06, Piece::Vent, lead);
                b.upright(at, rp, y0 + 0.06, y0 + tall, Piece::Vent, tone);
                b.upright(at, 2.0 * rp, y0 + tall + 0.12, y0 + tall + 0.17, Piece::Vent, tone);
                for k in 0..3 {
                    let a = k as f32 * std::f32::consts::TAU / 3.0 + 0.4;
                    let o = vec3f(a.cos(), 0.0, a.sin()) * rp;
                    b.rod(at + o + vec3f(0.0, tall - 0.05, 0.0), at + o * 1.5 + vec3f(0.0, tall + 0.12, 0.0), 0.006, 0.45);
                }
            }
        }
    }
}

/// A duct run: up out of a curb at the point, along the deck toward f for `length` metres on pipe stands (a pair of
/// legs and a bar every 2 m), up a riser at its end to a rain cap on four short legs.
fn duct(b: &mut Build, fr: Frame, length: f32, seed: u32) {
    let (w, y0, y1) = (0.3, 0.55, 1.0);
    let galv = b.look(PlantLook { paint: Vec3f::all(0.5), front: fr.f, fans: [(Vec3f::default(), 0.0); 2], fan_count: 0, lo: fr.at, hi: fr.at, seed });
    b.part(fr.cuboid(0.0, 0.0, 0.42, 0.42, 0.0, 0.3), Shape::Box, Piece::Steel, galv);
    b.part(fr.cuboid(0.0, 0.0, 0.3, w, 0.3, y1), Shape::Box, Piece::Duct, galv);
    b.part(fr.cuboid(0.5 * length, 0.0, 0.5 * length - 0.3, w, y0, y1), Shape::Box, Piece::Duct, galv);
    let riser_top = 2.4;
    b.part(fr.cuboid(length, 0.0, 0.3, w, y0, riser_top), Shape::Box, Piece::Duct, galv);
    b.part(fr.cuboid(length, 0.0, 0.48, w + 0.18, riser_top + 0.22, riser_top + 0.28), Shape::Box, Piece::Steel, galv);
    for (da, db) in [(-0.25, -0.25), (-0.25, 0.25), (0.25, -0.25), (0.25, 0.25)] {
        b.rod(fr.p(length + da, db, riser_top), fr.p(length + da, db, riser_top + 0.22), 0.01, GALVANISED);
    }
    let stands = ((length - 0.8) / 2.0).floor().max(0.0) as i32;
    for k in 1..=stands {
        let a = 0.3 + (length - 0.6) * k as f32 / (stands + 1) as f32;
        for db in [-w - 0.08, w + 0.08] {
            b.rod(fr.p(a, db, 0.0), fr.p(a, db, y0 - 0.02), 0.021, GALVANISED);
        }
        b.part(fr.cuboid(a, 0.0, 0.025, w + 0.12, y0 - 0.05, y0), Shape::Box, Piece::Steel, galv);
    }
}

/// A steel water tank on a braced stand `stand` metres high: four legs on pads at the corners of a 2 m square, a ring
/// beam over them, crossed braces in each face, the tank 2.6 m across and 2.4 m high in plate courses under a lid and
/// its hatch, a ladder up the side toward f.
fn tank(b: &mut Build, fr: Frame, stand: f32, seed: u32) {
    let paint = if h01(seed, 1) < 0.5 { vec3f(0.42, 0.45, 0.42) } else { vec3f(0.62, 0.62, 0.6) };
    let steel = b.look(PlantLook { paint: Vec3f::all(DARK_STEEL), front: fr.f, fans: [(Vec3f::default(), 0.0); 2], fan_count: 0, lo: fr.at, hi: fr.at, seed });
    let pads = b.look(PlantLook { paint: rgb(CONCRETE), ..b.plant.looks[steel as usize] });
    let half = 1.0;
    let corners = [(-half, -half), (half, -half), (half, half), (-half, half)];
    let leg = |k: usize, y: f32| fr.p(corners[k % 4].0, corners[k % 4].1, y);
    for k in 0..4 {
        let (a, c) = corners[k];
        b.part(fr.cuboid(a, c, 0.2, 0.2, 0.0, 0.1), Shape::Box, Piece::Ballast, pads);
        b.rod(leg(k, 0.1), leg(k, stand), 0.07, DARK_STEEL);
        b.rod(leg(k, 0.4), leg(k + 1, stand - 0.3), 0.022, DARK_STEEL);
        b.rod(leg(k + 1, 0.4), leg(k, stand - 0.3), 0.022, DARK_STEEL);
    }
    for (a, c, ha, hc) in [(0.0, -half, half + 0.08, 0.08), (0.0, half, half + 0.08, 0.08), (-half, 0.0, 0.08, half - 0.08), (half, 0.0, 0.08, half - 0.08)] {
        b.part(fr.cuboid(a, c, ha, hc, stand, stand + 0.16), Shape::Box, Piece::Steel, steel);
    }
    let (r, y0, y1) = (1.3, stand + 0.16, stand + 2.56);
    let body = fr.cuboid(0.0, 0.0, r, r, y0, y1);
    let look = b.look(PlantLook { paint, lo: body.0, hi: body.1, ..b.plant.looks[steel as usize] });
    b.upright(fr.at, r, fr.at.y + y0, fr.at.y + y1, Piece::Tank, look);
    b.upright(fr.at, r + 0.04, fr.at.y + y1, fr.at.y + y1 + 0.06, Piece::Tank, look);
    b.upright(fr.p(0.4, 0.2, 0.0), 0.32, fr.at.y + y1 + 0.06, fr.at.y + y1 + 0.2, Piece::Tank, look);
    // the ladder up the side toward f, from the deck to the lid
    let off = r + 0.2;
    for s in [-0.22, 0.22] {
        b.rod(fr.p(off, s, 0.0), fr.p(off, s, y1 + 0.9), 0.02, DARK_STEEL);
    }
    let mut y = 0.3;
    while y < y1 + 0.1 {
        b.rod(fr.p(off, -0.22, y), fr.p(off, 0.22, y), 0.012, DARK_STEEL);
        y += 0.3;
    }
}

/// Where a ray from `o` along `d` (unit) first enters plant part `p` within `reach`: its distance and the face's
/// normal (out of it). None from inside it.
pub fn cast(p: &PlantPart, o: Vec3f, d: Vec3f, reach: f32) -> Option<(f32, Vec3f)> {
    match p.shape {
        Shape::Box => {
            let (mut t0, mut t1) = (0.0f32, reach);
            let mut normal = Vec3f::default();
            for (o, d, lo, hi, axis) in [
                (o.x, d.x, p.lo.x, p.hi.x, vec3f(1.0, 0.0, 0.0)),
                (o.y, d.y, p.lo.y, p.hi.y, vec3f(0.0, 1.0, 0.0)),
                (o.z, d.z, p.lo.z, p.hi.z, vec3f(0.0, 0.0, 1.0)),
            ] {
                if d.abs() < 1.0e-9 {
                    if o < lo || o > hi {
                        return None;
                    }
                    continue;
                }
                let (a, b, n) = if d > 0.0 { ((lo - o) / d, (hi - o) / d, -axis) } else { ((hi - o) / d, (lo - o) / d, axis) };
                if a > t0 {
                    t0 = a;
                    normal = n;
                }
                t1 = t1.min(b);
                if t0 > t1 {
                    return None;
                }
            }
            (t0 > 1.0e-5).then_some((t0, normal))
        }
        Shape::Cylinder(axis) => {
            let get = |v: Vec3f, i: u8| match i {
                0 => v.x,
                1 => v.y,
                _ => v.z,
            };
            let (i, j) = match axis {
                0 => (1u8, 2u8),
                1 => (0, 2),
                _ => (0, 1),
            };
            let unit = |k: u8| match k {
                0 => vec3f(1.0, 0.0, 0.0),
                1 => vec3f(0.0, 1.0, 0.0),
                _ => vec3f(0.0, 0.0, 1.0),
            };
            let (ci, cj) = (0.5 * (get(p.lo, i) + get(p.hi, i)), 0.5 * (get(p.lo, j) + get(p.hi, j)));
            let r = 0.5 * (get(p.hi, i) - get(p.lo, i));
            let (a0, a1) = (get(p.lo, axis), get(p.hi, axis));
            let (oi, oj, oa) = (get(o, i) - ci, get(o, j) - cj, get(o, axis));
            let (di, dj, da) = (get(d, i), get(d, j), get(d, axis));
            let mut best: Option<(f32, Vec3f)> = None;
            // the round side
            let qa = di * di + dj * dj;
            if qa > 1.0e-12 {
                let qb = oi * di + oj * dj;
                let qc = oi * oi + oj * oj - r * r;
                let disc = qb * qb - qa * qc;
                if disc >= 0.0 {
                    let t = (-qb - disc.sqrt()) / qa;
                    if t > 1.0e-5 && t < reach {
                        let a = oa + da * t;
                        if a >= a0 && a <= a1 {
                            let n = (unit(i) * (oi + di * t) + unit(j) * (oj + dj * t)) * (1.0 / r);
                            best = Some((t, n));
                        }
                    }
                }
            }
            // the two ends
            if da.abs() > 1.0e-9 {
                for (plane, sign) in [(a0, -1.0f32), (a1, 1.0)] {
                    if (sign > 0.0 && da >= 0.0) || (sign < 0.0 && da <= 0.0) {
                        continue;
                    }
                    let t = (plane - oa) / da;
                    if t > 1.0e-5 && t < best.map_or(reach, |b| b.0) {
                        let (pi, pj) = (oi + di * t, oj + dj * t);
                        if pi * pi + pj * pj <= r * r {
                            best = Some((t, unit(axis) * sign));
                        }
                    }
                }
            }
            best
        }
    }
}

/// How near a ray from the camera along `d` passes part `p`'s silhouette, in metres at its distance, and that
/// distance (None where it passes nowhere near in front of the camera): a cylinder's round side and its ends' rims.
pub fn cylinder_edge(p: &PlantPart, d: Vec3f) -> Option<(f32, f32)> {
    let Shape::Cylinder(axis) = p.shape else { return None };
    let c = (p.lo + p.hi) * 0.5;
    let (u, r) = match axis {
        0 => (vec3f(1.0, 0.0, 0.0), 0.5 * (p.hi.y - p.lo.y)),
        1 => (vec3f(0.0, 1.0, 0.0), 0.5 * (p.hi.x - p.lo.x)),
        _ => (vec3f(0.0, 0.0, 1.0), 0.5 * (p.hi.x - p.lo.x)),
    };
    let half = 0.5 * (p.hi - p.lo).dot(u);
    let (a, b) = (c - u * half, c + u * half);
    // the side: the ray's closest approach to the axis
    let ab = b - a;
    let (du, da, ua, uu) = (d.dot(ab), d.dot(a), ab.dot(a), ab.dot(ab));
    let denom = uu - du * du;
    let s = if denom.abs() > 1.0e-9 { ((du * da - ua) / denom).clamp(0.0, 1.0) } else { 0.5 };
    let q = a + ab * s;
    let t = d.dot(q).max(0.0);
    let gap = (d * t - q).length();
    let mut best = ((gap - r).abs(), t);
    // the ends' rims
    let dn = d.dot(u);
    if dn.abs() > 1.0e-6 {
        for e in [a, b] {
            let t = e.dot(u) / dn;
            if t > 0.0 {
                let rho = (d * t - e).length();
                if (rho - r).abs() < best.0 {
                    best = ((rho - r).abs(), t);
                }
            }
        }
    }
    (best.1 > 0.0).then_some(best)
}

/// A condenser's fan behind its guard at a point `q` metres from its centre on its face, the fan `radius` across, at
/// the footprint `foot`: (the guard's and the fan's albedo over the casing's, the share they take: 1 inside, falling
/// off over the bezel). The fan's recess is dark, its blades a little lighter; over them the guard's rings and spokes
/// box-filtered (a far fan is the mean of wires and recess).
fn fan_face(q: (f32, f32), radius: f32, foot: f32, seed: u32) -> (f32, f32) {
    let r = (q.0 * q.0 + q.1 * q.1).sqrt();
    let inside = band(r, radius, foot);
    if !(inside > 0.0) {
        return (0.0, 0.0);
    }
    let ang = q.1.atan2(q.0);
    // the blades (four, swept), seen through the guard: a footprint wider than their spacing reads their mean
    let spacing = std::f32::consts::TAU * r.max(0.02) / 4.0;
    let sweep = ang + 1.2 * r / radius + 0.7 * h01(seed, 5);
    let blade = bars(sweep / std::f32::consts::TAU * 4.0 * spacing, spacing, 0.55 * spacing, foot);
    let hub = band(r, 0.2 * radius, foot);
    let deep = FAN_RECESS + (FAN_BLADE - FAN_RECESS) * blade;
    let deep = deep + (0.22 - deep) * hub;
    // the guard: rings every GUARD_PITCH and spokes, their wires box-filtered
    let rings = bars(r, GUARD_PITCH, GUARD_WIRE, foot);
    let arc = std::f32::consts::TAU * r / GUARD_SPOKES;
    let spokes = bars(ang / std::f32::consts::TAU * GUARD_SPOKES * arc, arc.max(1.0e-4), GUARD_SPOKE, foot) * smooth(0.0, 0.03, r);
    let wire = (rings + spokes - rings * spokes).min(1.0);
    (deep + (GUARD_ALBEDO - deep) * wire, inside)
}

/// The face of plant part `p` (its look `look`) at `pos` facing `n`, seen at a footprint `foot` (m), worn by `wear`.
pub fn surface(p: &PlantPart, look: &PlantLook, pos: Vec3f, n: Vec3f, foot: f32, wear: f32) -> Surface {
    let flat = |c: Vec3f| Surface { albedo: c, gloss: 1.0, roughness: 0.0, pits: 0.0, tilt: (0.0, 0.0), skin: 0.0 };
    // the face's own metres: across it (level) and up
    let across = if n.y.abs() > 0.5 { pos.x } else if n.x.abs() > 0.5 { pos.z } else { pos.x };
    let up = pos.y - p.lo.y;
    let grime = |c: Vec3f, u: f32, v: f32, seed: u32| {
        // dirt washed down a face from its top and gathered at its foot
        let runs = (0.5 + 0.5 * gl(u, v * 0.06, 0.12, foot, seed) + 0.3 * gl(u, v * 0.2, 0.5, foot, seed ^ 3)).clamp(0.0, 1.0);
        let foot_dirt = 1.0 - smooth(0.0, 0.12, v);
        let mottle = 1.0 + 0.04 * fbm(u, v, 0.6, 3, foot, seed ^ 9);
        c * (mottle * (1.0 - wear * (0.12 * runs + 0.18 * foot_dirt)))
    };
    match p.piece {
        Piece::Pad => Surface { gloss: 0.0, ..flat(Vec3f::all(RUBBER)) },
        Piece::Steel => {
            let tone = look.paint * (1.0 + 0.05 * gl(across, up, 0.4, foot, look.seed));
            // a level top holds a little dust; an underside is a beam's dark web
            flat(if n.y < -0.5 { tone * 0.6 } else { grime(tone, across, up, look.seed) })
        }
        Piece::Condenser => {
            let paint = grime(look.paint, across, up, look.seed);
            if n.y < -0.5 {
                return flat(paint * 0.3);
            }
            if n.dot(look.front) > 0.5 {
                // the front: the fans in their bezels, a label up in the corner away from the fan
                let side = vec3f(-look.front.z, 0.0, look.front.x);
                let mut c = paint;
                for &(centre, radius) in look.fans.iter().take(look.fan_count as usize) {
                    let q = ((pos - centre).dot(side), pos.y - centre.y);
                    let r = (q.0 * q.0 + q.1 * q.1).sqrt();
                    // the bezel: a moulded ring a little shaded on its lower inside
                    let bezel = band(r - radius - 0.012, 0.012, foot) * (0.12 + 0.08 * (q.1 / r.max(1.0e-3)).max(0.0));
                    c = c * (1.0 - bezel);
                    let (fan, share) = fan_face(q, radius, foot, look.seed);
                    c = c + (Vec3f::all(fan) - c) * share;
                }
                let s = (pos - look.lo).dot(absv(side));
                let label = band(s - 0.85 * (look.hi - look.lo).dot(absv(side)), 0.05, foot) * band(pos.y - (look.hi.y - 0.09), 0.03, foot);
                return flat(c + (Vec3f::all(0.85) - c) * (0.8 * label * smooth(0.0, 0.3, 1.0 - h01(look.seed, 7))));
            }
            if n.dot(look.front) < -0.5 {
                // the back: the coil behind a coarse mesh
                let mesh = bars(across, 0.02, 0.002, foot).max(bars(up, 0.02, 0.002, foot));
                let coil = COIL_ALBEDO + (FIN_ALBEDO - COIL_ALBEDO) * bars(across, FIN_PITCH, FIN_WIDTH, foot);
                let inner = band(up - 0.5 * (look.hi.y - look.lo.y), 0.5 * (look.hi.y - look.lo.y) - 0.05, foot);
                let c = Vec3f::all(coil + (0.4 - coil) * mesh);
                return flat(paint + (c - paint) * inner);
            }
            if n.y.abs() < 0.5 {
                // a side: louvre slots high on the service end
                let slots = bars(up, 0.03, 0.012, foot) * band(up - 0.7 * (look.hi.y - look.lo.y), 0.12, foot);
                let mid = 0.5 * (look.hi + look.lo);
                let s_end = (pos - mid).dot(n) > 0.0 && h01(look.seed, 8) < 0.7;
                let slots = if s_end { slots * band((pos - mid).dot(look.front), 0.12, foot) } else { 0.0 };
                return flat(paint * (1.0 - 0.75 * slots));
            }
            flat(paint)
        }
        Piece::Unit => {
            let paint = grime(look.paint, across, up, look.seed);
            if n.y > 0.5 {
                return flat(paint * 0.92);
            }
            if n.y < -0.5 {
                return flat(paint * 0.3);
            }
            let front = look.front;
            let along = (pos - 0.5 * (look.lo + look.hi)).dot(front);
            let length = (look.hi - look.lo).dot(absv(front));
            let to_end = 0.5 * length - along;
            let h = look.hi.y - look.lo.y;
            // the condenser coil: the end toward the front and its sides' last 1.5 m, in a frame
            let coil_zone = if n.dot(front) > 0.5 { 1.0 } else { band(to_end - 0.8, 0.7, foot) };
            if coil_zone > 0.0 {
                let fins = bars(across, FIN_PITCH, FIN_WIDTH, foot);
                let tubes = bars(up, 0.025, 0.006, foot);
                let coil = COIL_ALBEDO + (FIN_ALBEDO - COIL_ALBEDO) * fins * 0.6 + 0.08 * tubes;
                let frame = band(up - 0.5 * h, 0.5 * h - 0.06, foot);
                let c = mix(paint, Vec3f::all(coil), coil_zone * frame);
                return flat(c);
            }
            // panels: a seam every 0.85 m along the casing, latches on the access doors
            let seam = bars(along, 0.85, 0.008, foot);
            let rib = band(up - (h - 0.06), 0.02, foot);
            let latch = bars(along + 0.3, 0.85, 0.05, foot) * band(up - 0.5 * h, 0.04, foot);
            flat(paint * ((1.0 - 0.45 * seam) * (1.0 - 0.15 * rib) * (1.0 - 0.5 * latch)))
        }
        Piece::Hood => {
            let paint = grime(look.paint, across, up, look.seed);
            if n.y < -0.5 {
                return flat(Vec3f::all(0.03));
            }
            if n.dot(look.front) > 0.5 {
                let blades = bars(up, 0.06, 0.03, foot);
                return flat(paint * (0.35 + 0.65 * blades));
            }
            flat(paint)
        }
        Piece::Shroud => {
            if n.y > 0.5 {
                let (centre, radius) = look.fans[0];
                let q = (pos.x - centre.x, pos.z - centre.z);
                let (fan, share) = fan_face(q, radius, foot, look.seed);
                let rim = Vec3f::all(0.4);
                // (the fan's opening has no sheen: it is a hole under a guard)
                return Surface { gloss: 1.0 - share, ..flat(rim + (Vec3f::all(fan) - rim) * share) };
            }
            if n.y < -0.5 {
                return flat(Vec3f::all(0.1));
            }
            let a = (pos.z - 0.5 * (p.lo.z + p.hi.z)).atan2(pos.x - 0.5 * (p.lo.x + p.hi.x));
            let r = 0.5 * (p.hi.x - p.lo.x);
            let ribs = bars(a * r, round_period(r, 0.12), 0.02, foot);
            flat(Vec3f::all(0.45) * (1.0 - 0.2 * ribs) * (1.0 - 0.3 * wear * (1.0 - smooth(0.0, 0.1, up))))
        }
        Piece::Ballast => {
            let weather = Weather { side: Side::Wall, seam_m: up, top_m: p.hi.y - pos.y, amount: wear, open_m: f32::INFINITY, mouths: [(f32::INFINITY, 0.0); 4], uneven: 0.0, look: (0.0, 0.0), dew: 0.0, rain: 0.0, barrel: None };
            let (u, v) = if n.y.abs() > 0.5 { (pos.x, pos.z) } else { (across, up) };
            room_material::surface(RoomMaterial::FormConcrete, look.paint, u, v, foot, &weather, look.seed ^ 0x6261)
        }
        Piece::Drum => {
            let (centre, radius) = look.fans[0];
            if n.dot(look.front) > 0.5 {
                // the radome: a white face, a little darker toward its rim where it curves back, a seam ring
                let side = vec3f(-look.front.z, 0.0, look.front.x);
                let q = ((pos - centre).dot(side), pos.y - centre.y);
                let r = (q.0 * q.0 + q.1 * q.1).sqrt() / radius;
                let seam = band(r - 0.93, 0.01, foot / radius);
                let c = look.paint * ((1.0 - 0.12 * r * r) * (1.0 - 0.3 * seam));
                return flat(c * (1.0 - 0.06 * wear * (0.5 + 0.5 * gl(q.0, q.1, 0.3, foot, look.seed))));
            }
            if n.dot(look.front) < -0.5 {
                return flat(Vec3f::all(0.3));
            }
            // the drum's side: white, its back third a darker band (the shroud's rim and the mount)
            let depth = (pos - centre).dot(look.front) * -1.0;
            let back = smooth(0.0, 0.05, depth - 0.15);
            flat(look.paint * (0.85 - 0.35 * back))
        }
        Piece::Antenna => {
            let c = grime(look.paint, across, up, look.seed);
            flat(c * (1.0 - 0.1 * band(up - 0.03, 0.03, foot)))
        }
        Piece::Vent => {
            let tone = look.paint * (1.0 + 0.06 * gl(across, up, 0.3, foot, look.seed));
            if n.y < -0.5 {
                return flat(tone * 0.35);
            }
            flat(grime(tone, across, up, look.seed))
        }
        Piece::Turbine => {
            let a = (pos.z - 0.5 * (p.lo.z + p.hi.z)).atan2(pos.x - 0.5 * (p.lo.x + p.hi.x));
            let r = 0.5 * (p.hi.x - p.lo.x);
            if n.y.abs() > 0.5 {
                return flat(look.paint * if n.y > 0.0 { 0.9 } else { 0.25 });
            }
            // the vanes: a curved slat every 5 cm round it, turning as they rise, a shaded gap between each
            let vanes = bars(a * r + 0.12 * up, round_period(r, 0.05), 0.035, foot);
            flat(look.paint * (0.6 + 0.45 * vanes))
        }
        Piece::Duct => {
            let tone = look.paint * (1.0 + 0.05 * gl(across, up, 0.5, foot, look.seed));
            if n.y < -0.5 {
                return flat(tone * 0.5);
            }
            // flanges every 1.2 m along the run (on a level face along it; on a riser up it), a cross break on its sides
            let along = if n.y.abs() > 0.5 { (pos - look.lo).dot(look.front) } else if (p.hi.y - p.lo.y) > 1.2 { up } else { (pos - look.lo).dot(look.front) };
            let flange = bars(along, 1.2, 0.04, foot);
            let lip = bars(along - 0.025, 1.2, 0.008, foot);
            let c = tone * ((1.0 + 0.12 * flange) * (1.0 - 0.45 * lip));
            flat(grime(c, across, up, look.seed))
        }
        Piece::Tank => {
            let tone = grime(look.paint, across, up, look.seed);
            if n.y.abs() > 0.5 {
                return flat(tone * if n.y > 0.0 { 0.95 } else { 0.35 });
            }
            // plate courses every 1.2 m up, a seam between them; a vertical seam every 2 m round; rust run from the seams
            let a = (pos.z - 0.5 * (p.lo.z + p.hi.z)).atan2(pos.x - 0.5 * (p.lo.x + p.hi.x));
            let r = 0.5 * (p.hi.x - p.lo.x);
            let course = bars(up, 1.2, 0.012, foot);
            let joint = bars(a * r, round_period(r, 2.0), 0.012, foot);
            let rust = wear * (0.5 + 0.5 * gl(a * r, up * 0.08, 0.2, foot, look.seed ^ 5)).clamp(0.0, 1.0) * (1.0 - smooth(0.0, 0.6, (up / 1.2).fract() * 1.2));
            let c = tone * ((1.0 - 0.4 * course) * (1.0 - 0.3 * joint));
            flat(mix(c, c * vec3f(0.8, 0.6, 0.45), 0.5 * rust))
        }
    }
}

/// The share of the sky a point `x` on the floor (facing up) sees hidden by a box `lo..hi` over it: the box's faces
/// turned to the point, each a polygon's form factor (Lambert's formula over its edges; a box raised on legs hides
/// the sky over a point under it by its underside), 0 inside it.
pub fn box_hides_sky(x: Vec3f, lo: Vec3f, hi: Vec3f) -> f32 {
    if x.x > lo.x && x.x < hi.x && x.z > lo.z && x.z < hi.z && x.y >= lo.y {
        return 0.0;
    }
    let corner = |i: u32| vec3f(if i & 1 != 0 { hi.x } else { lo.x }, if i & 2 != 0 { hi.y } else { lo.y }, if i & 4 != 0 { hi.z } else { lo.z });
    // the faces the point sees (its side of their planes), each wound so its normal points away from the point
    let mut faces: [[u32; 4]; 3] = [[0; 4]; 3];
    let mut n = 0;
    if x.x < lo.x {
        faces[n] = [0, 2, 6, 4];
        n += 1;
    } else if x.x > hi.x {
        faces[n] = [1, 5, 7, 3];
        n += 1;
    }
    if x.z < lo.z {
        faces[n] = [0, 1, 3, 2];
        n += 1;
    } else if x.z > hi.z {
        faces[n] = [4, 6, 7, 5];
        n += 1;
    }
    if x.y < lo.y {
        faces[n] = [0, 4, 5, 1];
        n += 1;
    }
    let mut hidden = 0.0;
    for face in &faces[..n] {
        let mut sum = 0.0;
        for k in 0..4 {
            let a = (corner(face[k]) - x).normalize();
            let b = (corner(face[(k + 1) % 4]) - x).normalize();
            let c = Vec3f::cross(a, b);
            let len = c.length();
            if len > 1.0e-7 {
                let angle = a.dot(b).clamp(-1.0, 1.0).acos();
                sum += angle * (c.y / len);
            }
        }
        hidden += sum.abs();
    }
    (hidden / (2.0 * std::f32::consts::PI)).clamp(0.0, 1.0)
}
