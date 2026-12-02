//! A server rack's door faces and their status lights (the server room: the owner's words of 2026-11-18, "geven de
//! servers licht met hun eigen lampjes waarvan je kleur en aantal etc kunt instellen net zoiets als de ramen van de
//! gebouwen in de night skyline").
//!
//! A rack is one box (`Mat::Rack`, its seed and its size all it needs): its two door faces (local +z the front, -z
//! the rear) are drawn here, its sides and top are its powder coat. A door is a frame of stiles and rails round a
//! perforated sheet, after branch datacentre's face.rs (its two makes, each hole's edge filtered and the pattern faded
//! to its open share far off; the equipment a little darker for the light the mesh keeps from it): through the holes
//! per unit slot a server's bezel, a blanking panel or the dark of a missing one.
//!
//! A server shows a few status lights by one ear, a switch a row of port lights. A server is dark or lit, and a lit
//! one's lights take a colour of the mix (most of them its own, so they come in groups); each light is lit or dark,
//! blinking or steady, by its own hash, as the skyline lights its windows (a share lit, each window by its hash, the
//! mean once unresolved), and seen only as far as a hole of the mesh shows it (all of it through an open door,
//! through glass what its tint passes).
//!
//! Used, not new: a label on the top rail, an asset tag on the lock stile, cables behind the doors (bundles down the
//! managers by the stiles, a loom across the servers' backs), a door of another make in a row, a front door ajar
//! (the rack's face then shows its equipment bare and the leaf stands open on its hinge, a thing of its own), a
//! maker's badge on a front door (a made-up word, no real name or mark). The perforated sheet has no satin (the lamps'
//! lobe drew arcs across it); its holes' punched edges roll down into them, a tilt of the normal. Their light keeps its
//! energy at any size (datacentre's lights did this by running sums per column): up close each is a 3 mm square
//! summed over its overlap with the footprint; once a footprint spans a few units the lights' expected light is spread
//! over the column they stand in, in closed form. The room is lit by them through `face_power`, each face's lights'
//! own sum; the equipment round each light by a share of its own light coming back from just in front of it, so in a
//! dark room a light's colour lies beside it and is gone a few centimetres off (`Face::glow`), and the camera sees
//! each with a little bloom.
use makepad_draw::*;

use super::light::lobe;
use super::material::Look;
use super::scene::Prim;
use super::Racks;
use crate::noise::hash3_u32;
use crate::patterns::{edge, h01, lod, smooth};

/// A rack unit's height (m), the plinth under the door, a status light's half size (3 mm across).
pub const UNIT: f32 = 0.04445;
const PLINTH: f32 = 0.1;
const LED_R: f32 = 0.0015;
/// How a status light's light leaves the face (scene.rs `Panel::beam`): most of it as the cosine's fourth power of
/// the angle from the face's normal, half as strong 33 degrees off it, as a 3 mm indicator's and the hole in front of
/// it aim it, a quarter evenly (light.rs `HALO`, its lens's scatter), not all evenly over the half sphere as a
/// diffuser's: across the aisle the doors take it, the ceiling and the floor far off little. The camera sees each
/// light by the same lobe.
pub const BEAM: u32 = 4;
/// The share of the face's light that reaches the equipment through the mesh (datacentre's THROUGH).
const THROUGH: f32 = 0.35;
/// What stands in front of a status light (the handles, the ears, the rails, the cables and the door's inside) catches
/// CAUGHT of its light; the rest lights the room (`face_power`). Three quarters, from the dark photograph's floor in its
/// own framing (0.0008-0.0013 cd/m² at its exposure; with a quarter caught the room took three times that, its floor
/// 0.0033 and its ceiling 0.0028 against 0.001).
const CAUGHT: f32 = 0.75;
/// Of what is caught, what comes back onto the light's own face (`Face::glow`): NEAR_SHARE of the light, falling on
/// the equipment round it as from a point 15 mm in front, so its colour lies beside it and is gone a few centimetres
/// off (the dark server rooms' photographs: the handles and cables beside a cluster of lights in its colour, the racks
/// a hand's width off black), read out to NEAR_REACH times that height. The rest of CAUGHT stays in the black metal
/// and cables that caught it (with all of it sent back the glow on the mesh round a cluster spread into a lit block,
/// where the photographs' lights are points).
const NEAR_SHARE: f32 = 0.25;
const NEAR_H: f32 = 0.015;
const NEAR_REACH: f32 = 5.0;
/// The share of a server's lights in its own colour (`Face::led_on`): the rest each take one by the mix.
const SAME: f32 = 0.85;
/// A drive bay's width (m), and the share of servers whose fronts show a light by each of their bays (the
/// photographs' storage servers: a row of lights along the bays besides the few by the ear).
const BAY: f32 = 0.036;
const BAY_LIT: f32 = 0.4;
/// Where a bay light's index starts in its slot's hash (`Face::led_on`): past the most lights by the ear
/// (`Racks::clamped`, 141), so no light by the ear and no bay light share a hash.
const BAY_K: usize = 256;
/// The lens's bloom round each light as the camera sees it (`Face::glow`), a little: its share of the light and the
/// Gaussian's width (radians; the photographs' lights: their clipped cores the lights themselves, a shoulder out to
/// about 0.1-0.15 degrees, no rays). A Gaussian cut at three widths and lowered by its value there (as night.rs's
/// stars): e^-4.5, and the mass left against 2 pi sigma^2, 1 - 5.5 e^-4.5.
const BLOOM: f32 = 0.01;
const BLOOM_SIGMA: f32 = 0.06 * std::f32::consts::PI / 180.0;
const GAUSS_FLOOR: f32 = 0.011_108_997;
const GAUSS_MASS: f32 = 0.938_900_5;
/// The equipment's albedos: a server's bezel, a blanking panel, the rack's dark inside where a panel is missing.
const BEZEL: f32 = 0.13;
const BLANK: f32 = 0.03;
const VOID: f32 = 0.006;
/// Half the width the equipment takes between the 19-inch rails (m); cable managers outside it.
const RAILS: f32 = 0.242;
/// The share of a server's face its drive bays' dark seams take (2.4 mm in 36 mm), and of every slot the seam to
/// the next (1.6 mm a unit).
const BAYS: f32 = 0.0024 / BAY;
const SEAMS: f32 = 0.0016 / UNIT;
/// What a server's vent panel keeps of its bezel's albedo (the share of its face its drive bays leave).
const VENT: f32 = 0.65;

/// A texel's footprint on a face: a box `2 hs` long along (eu, ev) (the way the eye looks across the face, unit) and
/// `2 ht` across it, or (`soft`, a blurred mirror's) a tent as far out each way; and the box round it along u and v
/// (half sizes `hu`, `hv`).
struct Foot {
    eu: f32,
    ev: f32,
    hs: f32,
    ht: f32,
    hu: f32,
    hv: f32,
    soft: bool,
}

impl Foot {
    /// The share of the footprint's weight along one of its axes (half size `h`) that lies in a..b (from its middle):
    /// the box's, or the tent's.
    fn cover(&self, a: f32, b: f32, h: f32) -> f32 {
        if !self.soft {
            return ((b.min(h) - a.max(-h)) / (2.0 * h)).max(0.0);
        }
        let t = |x: f32| {
            let x = x.clamp(-h, h) / h;
            if x < 0.0 { 0.5 * (1.0 + x) * (1.0 + x) } else { 1.0 - 0.5 * (1.0 - x) * (1.0 - x) }
        };
        t(b) - t(a)
    }
}

/// A door make (datacentre's MAKES): holes `pu` apart along a row, rows `pv` apart and every other shifted by half,
/// each a circle or a hexagon of radius `r`, or (`glass`) a tinted glass panel; its hinge and lock stiles, its top
/// and bottom rails (m).
struct Make {
    pu: f32,
    pv: f32,
    r: f32,
    hex: bool,
    glass: bool,
    hinge: f32,
    lock: f32,
    top: f32,
    bottom: f32,
}

/// Round holes about 2 cm across (the Pleiades photographs'), a finer door of 12 mm hexagons, and a glass door in a
/// wide frame (a network cabinet's, as in the CERN and server room photographs). A rack's seed holds its make in its
/// two low bits (stuff.rs `rack_row`: a row's own make, now and then another).
const MAKES: [Make; 3] = [
    Make { pu: 0.028, pv: 0.028 * 0.866, r: 0.0105, hex: false, glass: false, hinge: 0.045, lock: 0.075, top: 0.06, bottom: 0.05 },
    Make { pu: 0.016, pv: 0.016 * 0.866, r: 0.0058, hex: true, glass: false, hinge: 0.032, lock: 0.055, top: 0.045, bottom: 0.04 },
    Make { pu: 1.0, pv: 1.0, r: 1.0, hex: false, glass: true, hinge: 0.06, lock: 0.09, top: 0.09, bottom: 0.08 },
];

/// A rack seed's flags (stuff.rs `rack_row`): its front door stands ajar; the leaf of such a door, a thing of its own.
pub const AJAR: u32 = 4;
pub const LEAF: u32 = 8;

/// Whether a rack's door hangs on its left stile (u from the face's lower left): the rack's, its open front's and
/// its leaf's alike (the flags left out).
pub fn hinge_left(seed: u32) -> bool {
    h01(seed & !(AJAR | LEAF), 2) < 0.5
}

/// Cables' colours: patch blue, yellow fibre, grey, black, orange, white.
const CABLES: [Vec3f; 6] = [
    Vec3f { x: 0.04, y: 0.1, z: 0.36 },
    Vec3f { x: 0.5, y: 0.42, z: 0.04 },
    Vec3f { x: 0.3, y: 0.3, z: 0.31 },
    Vec3f { x: 0.03, y: 0.03, z: 0.032 },
    Vec3f { x: 0.5, y: 0.14, z: 0.03 },
    Vec3f { x: 0.6, y: 0.6, z: 0.58 },
];

/// A bundle's colour for a share `t` in 0..1: mostly black and grey, some blue and yellow.
pub fn bundle(t: f32) -> Vec3f {
    CABLES[[3, 2, 3, 0, 2, 1][((t * 6.0) as usize).min(5)]]
}

impl Make {
    /// The share of the sheet that is holes (a glass door's all of it).
    fn open(&self) -> f32 {
        if self.glass {
            return 1.0;
        }
        let hole = if self.hex { 2.0 * 3.0f32.sqrt() * self.r * self.r } else { std::f32::consts::PI * self.r * self.r };
        hole / (self.pu * self.pv)
    }

    /// What a status light's light keeps through the door: a glass door's tint passes it once (the equipment's light
    /// passes it twice, THROUGH), a hole all of it.
    fn pass(&self) -> f32 {
        if self.glass { THROUGH.sqrt() } else { 1.0 }
    }

    /// The share of the footprint `f` round (u, v) on the sheet that is holes: the nearer hole of the two rows the
    /// point lies between, its edge box-filtered, the pattern faded to its open share as the footprint nears a
    /// quarter of the rows' pitch.
    fn holes(&self, u: f32, v: f32, f: f32) -> f32 {
        let mean = self.open();
        if self.glass {
            return 1.0;
        }
        let k = lod(self.pv, f);
        if k <= 0.0 {
            return mean;
        }
        let j0 = (v / self.pv - 0.5).floor();
        let mut best = f32::INFINITY;
        for j in [j0, j0 + 1.0] {
            let shift = if (j as i32) & 1 != 0 { 0.5 } else { 0.0 };
            let cu = ((u / self.pu - 0.5 - shift).round() + 0.5 + shift) * self.pu;
            let (x, y) = ((u - cu).abs(), (v - (j + 0.5) * self.pv).abs());
            best = best.min(if self.hex { x.max(0.5 * x + 0.866_025 * y) } else { (x * x + y * y).sqrt() });
        }
        k * (0.5 - (best - self.r) / f.max(1.0e-5)).clamp(0.0, 1.0) + (1.0 - k) * mean
    }

    /// The tilt of the sheet's normal at (u, v) on the land between the holes, along u and v: each hole's punched
    /// edge rolls down into it over a quarter of its radius, so the land's normal leans toward the nearest hole's
    /// middle there (up to 40 degrees at the edge); nothing once the footprint `f` passes the roll.
    fn rim(&self, u: f32, v: f32, f: f32) -> (f32, f32) {
        let roll = 0.25 * self.r;
        let k = lod(4.0 * roll, f);
        if self.glass || k <= 0.0 {
            return (0.0, 0.0);
        }
        let j0 = (v / self.pv - 0.5).floor();
        let (mut best, mut to) = (f32::INFINITY, (0.0, 0.0));
        for j in [j0, j0 + 1.0] {
            let shift = if (j as i32) & 1 != 0 { 0.5 } else { 0.0 };
            let cu = ((u / self.pu - 0.5 - shift).round() + 0.5 + shift) * self.pu;
            let (x, y) = (cu - u, (j + 0.5) * self.pv - v);
            let d = if self.hex { x.abs().max(0.5 * x.abs() + 0.866_025 * y.abs()) } else { (x * x + y * y).sqrt() };
            if d < best {
                (best, to) = (d, (x, y));
            }
        }
        let t = 0.85 * k * (1.0 - smooth(0.0, roll, best - self.r)) * (best >= self.r) as u32 as f32;
        let len = (to.0 * to.0 + to.1 * to.1).sqrt().max(1.0e-6);
        (t * to.0 / len, t * to.1 / len)
    }
}

/// A vendor's badge, one a door make (a row's racks come from one maker, a rack of another make from another): a
/// plate on the door's mesh (its middle `at` the share of the mesh's width from its lock edge and m below its top,
/// its half sizes) in its colour, and on it a mark in the ink's: an emblem (0 none, 1 a disc, 2 a triangle) and a
/// made-up word of rounded glyphs (o, l, d, b, p) of x-height `x`. No real maker's name or mark.
struct Badge {
    at: (f32, f32),
    half: (f32, f32),
    plate: Vec3f,
    ink: Vec3f,
    emblem: u8,
    word: &'static [u8],
    x: f32,
}

/// A white plate with a blue word by the lock stile (as Pleiades 3's), a dark steel strip with a disc and a word at
/// the mesh's top, a black tag with a triangle and a white word on a glass door.
const BADGES: [Badge; 3] = [
    Badge { at: (0.16, 0.62), half: (0.06, 0.045), plate: Vec3f { x: 0.78, y: 0.78, z: 0.76 }, ink: Vec3f { x: 0.07, y: 0.2, z: 0.55 }, emblem: 0, word: b"bod", x: 0.026 },
    Badge { at: (0.5, 0.07), half: (0.08, 0.017), plate: Vec3f { x: 0.3, y: 0.31, z: 0.32 }, ink: Vec3f { x: 0.75, y: 0.75, z: 0.74 }, emblem: 1, word: b"plod", x: 0.012 },
    Badge { at: (0.5, 0.06), half: (0.055, 0.016), plate: Vec3f { x: 0.03, y: 0.03, z: 0.035 }, ink: Vec3f { x: 0.8, y: 0.8, z: 0.78 }, emblem: 2, word: b"obl", x: 0.012 },
];

impl Badge {
    /// The share of the footprint `foot` round (x, y) (m from the plate's middle) that the mark's ink covers: its
    /// strokes' distances box-filtered, their mean share once the glyphs are unresolved.
    fn ink(&self, x: f32, y: f32, foot: f32) -> f32 {
        let (h, s) = (self.x, 0.17 * self.x);
        let adv = |g: u8| if g == b'l' { 0.45 } else { 0.95 } * h;
        let lead = if self.emblem > 0 { 1.5 * h } else { 0.0 };
        let width = lead + self.word.iter().map(|&g| adv(g)).sum::<f32>() - 0.15 * h;
        let (mut gx, y) = (x + 0.5 * width, y + 0.5 * h);
        let stem = |gx: f32, y0: f32, y1: f32| (gx.abs() - 0.5 * s).max(y0 - y).max(y - y1);
        let mut d = f32::INFINITY;
        if self.emblem == 1 {
            d = ((gx - 0.55 * h).powi(2) + (y - 0.5 * h).powi(2)).sqrt() - 0.6 * h;
        } else if self.emblem == 2 {
            let (tx, ty) = (gx - 0.55 * h, y + 0.1 * h);
            d = (-ty).max(0.866 * tx.abs() + 0.5 * ty - 0.6 * h);
        }
        gx -= lead;
        for &g in self.word {
            let bowl = (((gx - 0.42 * h).powi(2) + (y - 0.5 * h).powi(2)).sqrt() - 0.42 * h + 0.5 * s).abs() - 0.5 * s;
            let g_d = match g {
                b'l' => stem(gx - 0.15 * h, 0.0, 1.4 * h),
                b'd' => bowl.min(stem(gx - 0.84 * h + 0.5 * s, 0.0, 1.4 * h)),
                b'b' => bowl.min(stem(gx - 0.5 * s, 0.0, 1.4 * h)),
                b'p' => bowl.min(stem(gx - 0.5 * s, -0.45 * h, h)),
                _ => bowl,
            };
            d = d.min(g_d);
            gx -= adv(g);
        }
        let k = lod(h, foot);
        k * edge(d, foot, 1.0e6, 0.0) + (1.0 - k) * 0.22
    }
}

/// One face of a rack as its seed and size make it: its make, its width, the mesh panel (u0, u1, v0, v1:
/// m from the face's lower left corner), its unit slots (from the mesh's foot up) and how many hold equipment; the
/// lights of a slot that has them (how many, the first one's u, their pitch) and the share of slots that have them;
/// whether its door stands open (`bare`: the equipment in the open) or it is a door's lone leaf (nothing behind it),
/// and whether cables show behind it.
struct Face {
    make: &'static Make,
    bare: bool,
    leaf: bool,
    cabled: bool,
    side: u32,
    w: f32,
    mesh: (f32, f32, f32, f32),
    units: usize,
    fill: usize,
    n: usize,
    u0: f32,
    du: f32,
    p: f32,
    seed: u32,
}

impl Face {
    /// Face `side` (0 front, 1 rear) of a rack `w` x `h` of seed `seed`. A rack 0.8 m wide is a network rack: a switch
    /// in about every other unit of its lower half (by hash), each with a row of port lights; another holds servers to its fill, each
    /// with `per_unit` lights by its left ear or its right (by make, the rear by the other).
    fn new(racks: &Racks, seed: u32, w: f32, h: f32, side: u32) -> Face {
        let make = &MAKES[(seed & 3) as usize % MAKES.len()];
        let leaf = seed & LEAF != 0;
        let bare = seed & AJAR != 0 && side == 0 && !leaf;
        // (a leaf's inner face, seen from behind, has its hinge on the other hand)
        let (a, b) = if hinge_left(seed) != (leaf && side == 1) { (make.hinge, make.lock) } else { (make.lock, make.hinge) };
        let foot = if leaf { 0.0 } else { PLINTH };
        let mesh = if bare { (0.025, w - 0.025, PLINTH, h - 0.03) } else { (a, w - b, foot + make.bottom, h - make.top) };
        let units = ((mesh.3 - mesh.2) / UNIT).floor().max(0.0) as usize;
        let s = seed ^ side.wrapping_mul(0x9e37_79b9);
        // cables behind most rear doors and some fronts, always in a network rack
        let cabled = !leaf && (w > 0.7 || h01(s, 9) < if side == 1 { 0.7 } else { 0.25 });
        let base = Face { make, bare, leaf, cabled, side, w, mesh, units, fill: 0, n: 0, u0: 0.0, du: 0.0, p: 0.0, seed: s };
        if leaf {
            return base;
        }
        if w > 0.7 {
            let n = 24;
            return Face { fill: units / 2, n, u0: 0.5 * w - 0.5 * (n - 1) as f32 * 0.0175, du: 0.0175, p: 0.5, ..base };
        }
        // from one ear toward the other, closer together where more than fit at 9 mm (they stay on the mesh)
        let n = racks.per_unit as usize;
        let du = 0.009f32.min(0.42 / n.saturating_sub(1).max(1) as f32);
        let right = (h01(seed, 3) < 0.4) != (side == 1);
        let u0 = if right { 0.5 * w + 0.215 - n.saturating_sub(1) as f32 * du } else { 0.5 * w - 0.215 };
        Face { fill: (units as f32 * (0.45 + 0.55 * h01(seed, 4))) as usize, n, u0, du, p: 0.85, ..base }
    }

    /// The bottom of slot `j`.
    fn slot_v(&self, j: usize) -> f32 {
        self.mesh.2 + j as f32 * UNIT
    }

    /// Whether its servers show their drive bays (a server rack's front).
    fn bayed(&self) -> bool {
        self.side == 0 && self.w <= 0.7
    }

    /// The rows of lights of slot `j` (which has them), each its first light's u, their pitch, how many and their v:
    /// `n` by an ear at the unit's middle, and on some servers' fronts (BAY_LIT) one at the foot of each drive bay.
    fn rows(&self, j: usize) -> [(f32, f32, usize, f32); 2] {
        let bays = if self.bayed() && h01(hash3_u32(j as i32, 11, 43, self.seed), 1) < BAY_LIT { (self.bays(j) / BAY) as usize } else { 0 };
        [(self.u0, self.du, self.n, self.slot_v(j) + 0.5 * UNIT), (0.5 * self.w - RAILS + 0.8 * BAY, BAY, bays, self.slot_v(j) + 0.25 * UNIT)]
    }

    /// The u range the lights take (to a light's edge), and the mean number of lights a slot with them shows.
    fn span(&self) -> (f32, f32, f32) {
        let (mut a, mut b) = (self.u0, self.u0 + self.n.saturating_sub(1) as f32 * self.du);
        let mut count = self.n as f32;
        if self.bayed() {
            // (bays reach 0.25-0.75 of the rails' width: 3 to 10 of them, 6.2 on the mean)
            let first = 0.5 * self.w - RAILS + 0.8 * BAY;
            (a, b) = (a.min(first), b.max(first + ((1.5 * RAILS / BAY).floor() - 1.0) * BAY));
            count += BAY_LIT * (RAILS / BAY - 0.5);
        }
        (a - LED_R, b + LED_R, count)
    }

    /// Whether slot `j` holds equipment with lights (else a blanking panel; above the fill a few are missing).
    fn has(&self, j: usize) -> bool {
        j < self.fill && h01(hash3_u32(j as i32, 3, 43, self.seed), 1) < self.p
    }

    /// Slot `j`'s albedo: a server's bezel (each server its own tone), a blanking panel, the dark of a missing one.
    fn albedo(&self, j: usize) -> f32 {
        if self.has(j) {
            BEZEL * (0.6 + 0.8 * h01(hash3_u32(j as i32, 7, 43, self.seed), 1))
        } else if j < self.fill || h01(hash3_u32(j as i32, 5, 43, self.seed), 1) > 0.08 {
            BLANK
        } else {
            VOID
        }
    }

    /// How far from the left rail server `j`'s drive bays reach (m): a quarter to three quarters of its face, the
    /// rest its vent panel.
    fn bays(&self, j: usize) -> f32 {
        2.0 * RAILS * (0.25 + 0.5 * h01(hash3_u32(j as i32, 9, 43, self.seed), 1))
    }

    /// The equipment's mean albedo over the mesh as `look` draws it, over the hash (each slot's chance of a server, a
    /// blanking panel or none; their bays and seams at their means; the rack's dark sides outside the rails): what
    /// the slots fade to once unresolved, in closed form.
    fn mean(&self) -> f32 {
        let (units, fill) = (self.units.max(1) as f32, self.fill as f32);
        // (a server's front: bays over half its face on the mean, its vent panel over the rest; its back all vent)
        let b = if self.side == 0 { 0.5 } else { 0.0 };
        let server = b * (1.0 - 0.75 * BAYS) + (1.0 - b) * VENT * (1.0 - 0.75 * SEAMS);
        let used = self.p * BEZEL * server + (1.0 - self.p) * BLANK * (1.0 - 0.75 * SEAMS);
        let rest = (0.92 * BLANK + 0.08 * VOID) * (1.0 - 0.75 * SEAMS);
        let slots = (fill * used + (units - fill).max(0.0) * rest) / units;
        let (u0, u1, c) = (self.mesh.0, self.mesh.1, 0.5 * self.w);
        let rails = ((u1.min(c + RAILS) - u0.max(c - RAILS)) / (u1 - u0).max(1.0e-4)).clamp(0.0, 1.0);
        rails * slots + (1.0 - rails) * VOID * 3.0
    }

    /// Light `k` of slot `j` (which has lights; a bay's light k + BAY_K), at (cu, cv): its radiance per unit of the
    /// lights' face, zero when it is dark, times the share of it the mesh's hole there shows.
    fn led(&self, r: &Racks, j: usize, k: usize, cu: f32, cv: f32) -> Vec3f {
        let on = self.led_on(r, j, k);
        if on == Vec3f::default() {
            return on;
        }
        on * self.seen(cu, cv)
    }

    /// The share of a light at (cu, cv) the door lets out: all of it through an open door, a hole's share of it, a
    /// glass door's tint once.
    fn seen(&self, cu: f32, cv: f32) -> f32 {
        if self.bare { 1.0 } else { self.make.pass() * self.make.holes(cu - self.mesh.0, cv - self.mesh.2, LED_R) }
    }

    /// Light `k` of slot `j` behind the door: its colour (per unit of the lights' face) where it is lit, else zero. A
    /// server is dark by its hash (`Racks::dark`); a lit one's lights take its colour from the mix, now and then one
    /// another (1 - SAME of them), each lit, blinking and at the moment shown by its own hash.
    fn led_on(&self, r: &Racks, j: usize, k: usize) -> Vec3f {
        let unit = hash3_u32(j as i32, 1, 61, self.seed);
        let h = hash3_u32(j as i32, k as i32, 41, self.seed);
        let blink_off = h01(h, 3) < r.blink && (r.time / (0.3 + 0.7 * h01(h, 4)) + h01(h, 5)).fract() >= 0.5;
        if h01(unit, 1) < r.dark || h01(h, 2) >= r.lit || blink_off {
            return Vec3f::default();
        }
        r.pick(if h01(h, 6) < SAME { h01(unit, 2) } else { h01(h, 7) })
    }

    /// A light's expected radiance (per unit of the lights' face), over the hash: its server lit, it lit, blinking,
    /// its colour, the share the mesh shows.
    fn led_mean(&self, r: &Racks) -> Vec3f {
        let seen = if self.bare { 1.0 } else { self.make.pass() * self.make.open() };
        r.mean() * seen
    }

    /// The cables behind the door at (u, v), footprint `foot`: the share of it they cover and their colour. Bundles
    /// of strands 6 mm apart down the cable managers by both stiles; on a rear face a loom of two strands across each
    /// server's back, sagging a little. Each strand its colour by hash; their mean once unresolved.
    fn cables(&self, u: f32, v: f32, foot: f32) -> (f32, Vec3f) {
        if !self.cabled || v < self.mesh.2 || v > self.slot_v(self.fill.max(self.units / 3)) {
            return (0.0, Vec3f::default());
        }
        // (three bits of hash over six colours: the first two twice as often; `mean` their expected colour)
        let pick = |a: i32, b: i32| CABLES[(hash3_u32(a, b, 47, self.seed) >> 29) as usize % CABLES.len()];
        let k = lod(0.006, foot);
        let mean = (CABLES.iter().fold(Vec3f::default(), |s, &c| s + c) + CABLES[0] + CABLES[1]) * 0.125;
        // the managers: beside the 19-inch rails, out to the stiles
        let d = (u - 0.5 * self.w).abs() - RAILS;
        if d >= 0.0 {
            let i = (d / 0.006).floor();
            let cover = edge(((d / 0.006).fract() - 0.5).abs() * 0.006 - 0.0026, foot, 0.006, 0.85);
            return (cover, pick(i as i32, (u < 0.5 * self.w) as i32) * k + mean * (1.0 - k));
        }
        if self.side == 0 {
            return (0.0, Vec3f::default());
        }
        let j = ((v - self.mesh.2) / UNIT).floor().max(0.0) as usize;
        if !self.has(j) {
            return (0.0, Vec3f::default());
        }
        // (the two strands never overlap: their covers add, each its 5.2 mm of the unit once unresolved)
        let (mut cover, mut sum) = (0.0f32, Vec3f::default());
        for t in [3i32, 7] {
            let ph = 6.0 * h01(hash3_u32(j as i32, t, 49, self.seed), 1);
            let c = self.slot_v(j) + 0.1 * t as f32 * UNIT - 0.005 * (u * 7.0 + ph).sin().abs();
            let e = edge((v - c).abs() - 0.0026, foot, UNIT, 0.0052 / UNIT);
            cover += e;
            sum += (pick(j as i32, t) * k + mean * (1.0 - k)) * e;
        }
        if cover > 0.0 { (cover.min(1.0), sum / cover) } else { (0.0, mean) }
    }

    /// The lights' radiance over the footprint `ft` round (u, v), `unit` cd/m² in the map's units: up close the sum of
    /// each light's overlap with it (in the footprint's own frame, so a footprint long across the face's diagonal
    /// takes the lights along that diagonal only); past a few units the expected light spread down each column of
    /// lights while the footprint's width still tells the columns apart (a blurred mirror's footprint, long up and
    /// down a face, so keeps a streak under each column), and over their whole span once it does not (over the
    /// footprint's box); between, both.
    fn lights(&self, r: &Racks, u: f32, v: f32, ft: &Foot, unit: f32) -> Vec3f {
        if self.n == 0 || self.fill == 0 {
            return Vec3f::default();
        }
        let (hu, hv, fv) = (ft.hu, ft.hv, 2.0 * ft.hv);
        // (a light's 3 mm square taken square to the footprint's own frame: its area kept, whole where the footprint
        // lies within it; `reach` how far it reaches along u and v as it really lies)
        let l = LED_R;
        let reach = LED_R * (ft.eu.abs() + ft.ev.abs());
        let (ua, ub, count) = self.span();
        let (va, vb) = (self.slot_v(0), self.slot_v(self.fill));
        let over = |a: f32, b: f32, c: f32, h: f32| ((c + h).min(b) - (c - h).max(a)).max(0.0);
        if over(ua, ub, u, hu) <= 0.0 || over(va, vb, v, hv) <= 0.0 {
            return Vec3f::default();
        }
        let k = smooth(2.0 * UNIT, 4.0 * UNIT, fv);
        let mut sum = Vec3f::default();
        if k < 1.0 {
            let j0 = ((v - hv - va) / UNIT).floor().max(0.0) as usize;
            let j1 = (((v + hv - va) / UNIT).floor().max(0.0) as usize).min(self.fill - 1);
            for j in (j0..=j1).filter(|&j| self.has(j)) {
                for (row, (u0, du, n, cv)) in self.rows(j).into_iter().enumerate() {
                    let ov = over(cv - reach, cv + reach, v, hv);
                    if n == 0 || ov <= 0.0 {
                        continue;
                    }
                    let i0 = ((u - hu - reach - u0) / du).ceil().max(0.0) as usize;
                    let i1 = (((u + hu + reach - u0) / du).floor().max(-1.0) as isize).min(n as isize - 1);
                    for i in i0..(i1 + 1).max(0) as usize {
                        let cu = u0 + i as f32 * du;
                        let (a, b) = (cu - u, cv - v);
                        let (fs, fl) = (a * ft.eu + b * ft.ev, b * ft.eu - a * ft.ev);
                        let o = ft.cover(fs - l, fs + l, ft.hs) * ft.cover(fl - l, fl + l, ft.ht);
                        if o > 0.0 {
                            sum += self.led(r, j, i + BAY_K * row, cu, cv) * o;
                        }
                    }
                }
            }
            // (up close the lens spreads BLOOM of each light round it, `glow`)
            sum = sum * ((1.0 - k) * (1.0 - BLOOM));
        }
        if k > 0.0 {
            // the expected light: down each column of lights (by the ear, by each drive bay), the share of the column's
            // length its lights take, while the footprint's width tells the columns apart; then over the whole span,
            // its lights' share of its area; times their mean radiance
            let kc = smooth(2.0 * UNIT, 4.0 * UNIT, 2.0 * hu);
            if kc < 1.0 {
                let first = 0.5 * self.w - RAILS + 0.8 * BAY;
                let bays = if self.bayed() { (1.5 * RAILS / BAY) as usize } else { 0 };
                let mut cols = 0.0f32;
                for (row, (u0, du, n)) in [(self.u0, self.du, self.n), (first, BAY, bays)].into_iter().enumerate() {
                    let i0 = ((u - hu - LED_R - u0) / du).ceil().max(0.0) as usize;
                    let i1 = (((u + hu + LED_R - u0) / du).floor().max(-1.0) as isize).min(n as isize - 1);
                    for i in i0..(i1 + 1).max(0) as usize {
                        // (a bay's light i shows on a server whose bays reach past it: `bays`, 0.25-0.75 of 2 RAILS)
                        let share = if row == 0 { 1.0 } else { BAY_LIT * (1.5 - 2.0 * (i + 1) as f32 * BAY / (2.0 * RAILS)).clamp(0.0, 1.0) };
                        let cu = u0 + i as f32 * du;
                        cols += share * ft.cover(cu - LED_R - u, cu + LED_R - u, hu);
                    }
                }
                let along = 2.0 * LED_R * self.p / UNIT;
                sum += self.led_mean(r) * (along * cols * ft.cover(va - v, vb - v, hv) * k * (1.0 - kc));
            }
            let density = count * (4.0 * LED_R * LED_R) * self.p / (UNIT * (ub - ua));
            sum += self.led_mean(r) * (density * ft.cover(ua - u, ub - u, hu) * ft.cover(va - v, vb - v, hv) * k * kc);
        }
        sum * unit
    }

    /// What lies round the lights at (u, v) under the footprint `fu` x `fv`: the irradiance their own light sends back
    /// onto the face round each (per unit of a light's face: NEAR_SHARE of it from a point NEAR_H in front, falling as
    /// a point's light on a plane does, so a light's colour lies on the equipment and the cables beside it and is gone
    /// a few centimetres off), and the lens's bloom (each light's BLOOM spread over a Gaussian `bu` x `bv` on the face,
    /// BLOOM_SIGMA as the eye sees it; radiance per unit). Each light within their reach, filtered by the footprint
    /// (the height and the Gaussian grown by it); once the footprint spans a few units the near light's mean over the
    /// lights' column (the bloom then lies within the column's mean light, `lights`).
    #[allow(clippy::too_many_arguments)]
    fn glow(&self, r: &Racks, u: f32, v: f32, fu: f32, fv: f32, bu: f32, bv: f32) -> (Vec3f, Vec3f) {
        let none = (Vec3f::default(), Vec3f::default());
        if self.n == 0 || self.fill == 0 {
            return none;
        }
        // (the bloom per light while the footprint's height resolves the units, as `lights`; the near light while
        // both its sides do, else its mean: a footprint long across the face would reach over many units)
        let (kb, kn) = (smooth(2.0 * UNIT, 4.0 * UNIT, fv), smooth(2.0 * UNIT, 4.0 * UNIT, fu.max(fv)));
        let h2 = NEAR_H * NEAR_H + (fu * fu + fv * fv) / 12.0;
        let (su2, sv2) = (bu * bu + fu * fu / 12.0, bv * bv + fv * fv / 12.0);
        let reach = if kn < 1.0 { NEAR_REACH * h2.sqrt() } else { 0.0 };
        let (ru, rv) = if kb < 1.0 { (reach.max(3.0 * su2.sqrt()), reach.max(3.0 * sv2.sqrt())) } else { (reach, reach) };
        let (ua, ub, count) = self.span();
        let (va, vb) = (self.slot_v(0), self.slot_v(self.fill));
        let (hu, hv) = (0.5 * fu.max(1.0e-5), 0.5 * fv.max(1.0e-5));
        let over = |a: f32, b: f32, c: f32, h: f32| ((c + h).min(b) - (c - h).max(a)).max(0.0);
        let column = over(ua - NEAR_H, ub + NEAR_H, u, hu) * over(va, vb, v, hv);
        if column <= 0.0 && (u < ua - ru || u > ub + ru || v < va - rv || v > vb + rv) {
            return none;
        }
        let area = 4.0 * LED_R * LED_R;
        let (mut near, mut bloom) = none;
        if kb < 1.0 || kn < 1.0 {
            let (h, rr2) = (h2.sqrt(), reach * reach);
            let far = if reach > 0.0 { h / (rr2 * reach) } else { 0.0 };
            let j0 = ((v - rv - va) / UNIT).floor().max(0.0) as usize;
            let j1 = (((v + rv - va) / UNIT).floor().max(0.0) as usize).min(self.fill - 1);
            for j in (j0..=j1).filter(|&j| self.has(j)) {
                for (row, (u0, du, n, cv)) in self.rows(j).into_iter().enumerate() {
                    if n == 0 {
                        continue;
                    }
                    let dv = v - cv;
                    let i0 = ((u - ru - u0) / du).ceil().max(0.0) as usize;
                    let i1 = (((u + ru - u0) / du).floor().max(-1.0) as isize).min(n as isize - 1);
                    for i in i0..(i1 + 1).max(0) as usize {
                        let on = self.led_on(r, j, i + BAY_K * row);
                        if on == Vec3f::default() {
                            continue;
                        }
                        let cu = u0 + i as f32 * du;
                        let du = u - cu;
                        let d2 = du * du + dv * dv + h2;
                        if d2 < rr2 {
                            near += on * (h / (d2 * d2.sqrt()) - far);
                        }
                        let q = du * du / su2 + dv * dv / sv2;
                        if q < 9.0 && kb < 1.0 {
                            bloom += on * (self.seen(cu, cv) * ((-0.5 * q).exp() - GAUSS_FLOOR));
                        }
                    }
                }
            }
            // (a light of radiance 1 sends out pi times its area; NEAR_SHARE of it comes back as from a point h
            // in front, h / (2 pi R^3) of it on each square metre; cut at NEAR_REACH h and lowered by its value
            // there, the kernel keeps 1 - 1/N - (N^2 - 1)/(2 N^3) of its light, made whole as the mean's)
            let n = NEAR_REACH;
            let mass = 1.0 - 1.0 / n - (n * n - 1.0) / (2.0 * n * n * n);
            near = near * ((1.0 - kn) * NEAR_SHARE * 0.5 * area / mass);
            bloom = bloom * ((1.0 - kb) * BLOOM * area / (2.0 * std::f32::consts::PI * (su2 * sv2).sqrt() * GAUSS_MASS));
        }
        if kn > 0.0 && column > 0.0 {
            // the column's mean: its lights' light per square metre of it (widened by the near light's height), over
            // the share of the footprint on it
            let on = r.mean();
            let per = count * self.p * area * std::f32::consts::PI / (UNIT * (ub - ua + 2.0 * NEAR_H));
            near += on * (kn * NEAR_SHARE * per * column / (4.0 * hu * hv));
        }
        (near, bloom)
    }
}

/// The light a rack's face `side` sends out into the room: its lights' radiance times their area summed (per cd/m² of
/// a light's face), as the room's lamps take it, less the CAUGHT that what stands in front of each catches (of which
/// NEAR_SHARE comes back onto its own face, `Face::glow`).
pub fn face_power(r: &Racks, seed: u32, w: f32, h: f32, side: u32) -> Vec3f {
    let fc = Face::new(r, seed, w, h, side);
    let mut sum = Vec3f::default();
    for j in (0..fc.fill).filter(|&j| fc.has(j)) {
        for (row, (u0, du, n, cv)) in fc.rows(j).into_iter().enumerate() {
            for i in 0..n {
                sum += fc.led(r, j, i + BAY_K * row, u0 + i as f32 * du, cv);
            }
        }
    }
    sum * (4.0 * LED_R * LED_R * (1.0 - CAUGHT))
}

/// The look of a rack at `pl` (its own frame) facing `nl`, seen along `dl` at footprint `foot` (its widest; `tall`
/// more up and down, a blurred mirror's) from `dist` off; `unit` a light's cd/m² in the map's units. Its sides and top are its powder coat; a door face its
/// frame, its mesh with the equipment behind, the handle on the lock stile, the dark gap to the next rack at its
/// sides, the plinth, and the lights, whose footprint is the texel's own on the face: stretched only along the way the
/// eye looks across it (seen down an aisle a light is as tall as it is, not a streak), and as bright as their beam
/// sends light that way (`BEAM`, as the room's light from them: head on 2.5 times a diffuser's, seen down an aisle a
/// quarter of one), each with a little bloom; round each the equipment in its colour (`Face::glow`).
#[allow(clippy::too_many_arguments)]
pub fn look(r: &Racks, prim: &Prim, pl: Vec3f, nl: Vec3f, dl: Vec3f, foot: f32, tall: f32, dist: f32, unit: f32) -> Look {
    let h = prim.half();
    let coat = prim.color;
    if nl.z.abs() < 0.5 {
        return Look { albedo: coat, sheen: 0.02, ..Default::default() };
    }
    let side = (nl.z < 0.0) as u32;
    let fc = Face::new(r, prim.seed, 2.0 * h.x, 2.0 * h.y, side);
    let (u, v) = (if side == 0 { pl.x + h.x } else { h.x - pl.x }, pl.y + h.y);
    let lone = 1.0e6;
    let (u0, u1, v0, v1) = fc.mesh;
    let mesh = edge((u0 - u).max(u - u1).max(v0 - v).max(v - v1), foot, lone, 0.0);
    let holes = mesh * if fc.bare { 1.0 } else { fc.make.holes(u - u0, v - v0, foot) };
    // the equipment behind: per slot, faded to the rack's mean once the slots are unresolved (a leaf has only the
    // dark behind it); the cables in front of it
    let j = ((v - v0) / UNIT).floor().clamp(0.0, fc.units.max(1) as f32 - 1.0) as usize;
    let k = lod(UNIT, foot);
    let inside = if fc.leaf {
        VOID
    } else {
        // a server's front: from the left rail its drive bays 36 mm apart with dark seams (x the place in a bay,
        // 0..1), then its vent panel, a little darker (its back all vent); the seam to the next slot
        let ux = u - 0.5 * fc.w + RAILS;
        let inb = match (fc.has(j), fc.side) {
            (false, _) => 1.0,
            (true, 0) => edge(ux - fc.bays(j), foot, lone, 0.0),
            _ => 0.0,
        };
        let x = (ux / 0.036).rem_euclid(1.0);
        let bays = if fc.has(j) { inb * edge((0.5 - (x - 0.5).abs()) * 0.036 - 0.0012, foot, 0.036, BAYS) } else { 0.0 };
        let vv = v - fc.slot_v(j);
        let seam = edge(vv.min(UNIT - vv) - 0.0008, foot, UNIT, SEAMS);
        // (outside the rails the rack's dark sides)
        let slot = if (u - 0.5 * fc.w).abs() > RAILS { VOID * 3.0 } else { fc.albedo(j) * (inb + (1.0 - inb) * VENT) * (1.0 - 0.75 * bays.max(seam)) };
        if k >= 1.0 { slot } else { k * slot + (1.0 - k) * fc.mean() }
    };
    let (cover, cable) = fc.cables(u, v, foot);
    let inside = vec3f(inside, inside, inside) * (1.0 - cover) + cable * cover;
    // the handle: a lever on the lock stile at hand height (an open door's is on its leaf)
    let lock = if u0 > fc.w - u1 { 0.5 * u0 } else { 0.5 * (u1 + fc.w) };
    let handle = if fc.bare { 0.0 } else { edge(((u - lock).abs() - 0.008).max((v - 1.12).abs() - 0.1), foot, lone, 0.0) };
    let gap = edge(u.min(fc.w - u) - 0.003, foot, lone, 0.0);
    let plinth = if fc.leaf { 0.0 } else { edge(v - PLINTH, foot, lone, 0.0) };
    let mut solid = (coat + (vec3f(0.3, 0.3, 0.31) - coat) * handle) * ((1.0 - 0.7 * gap) * (1.0 - 0.5 * plinth));
    if !fc.bare {
        solid = stickers(&fc, u, v, v1, lock, foot, solid);
    }
    // the maker's badge on a front door's mesh: over the holes and the lights behind them
    let mut plate = 0.0;
    if !fc.bare && fc.side == 0 {
        let bd = &BADGES[(prim.seed & 3) as usize % BADGES.len()];
        let mw = u1 - u0;
        let bu = if lock > 0.5 * fc.w { u1 - bd.at.0 * mw } else { u0 + bd.at.0 * mw };
        let (x, y) = (u - bu, v - (v1 - bd.at.1));
        plate = edge((x.abs() - bd.half.0).max(y.abs() - bd.half.1), foot, lone, 0.0);
        if plate > 0.0 {
            let ink = bd.ink(x, y, foot);
            solid = solid * (1.0 - plate) + (bd.plate + (bd.ink - bd.plate) * ink) * plate;
        }
    }
    let holes = holes * (1.0 - plate);
    let through = if fc.bare { 1.0 } else { THROUGH };
    let albedo = solid * (1.0 - holes) + inside * (through * holes);
    let c = dl.z.abs().max(0.15);
    let e = (dl.x * dl.x + dl.y * dl.y).sqrt().max(1.0e-6);
    let (eu, ev) = if e > 1.0e-4 { (if side == 0 { dl.x } else { -dl.x } / e, dl.y / e) } else { (1.0, 0.0) };
    let base = foot * c;
    // (stretched along the way the eye looks across the face, `base` / c, and `base` across it; a blurred mirror's
    // `tall` more up and down; the box round it along u and v)
    let (hs, ht) = (0.5 * (base * base / (c * c) + tall * tall * ev * ev).sqrt().max(1.0e-5), 0.5 * (base * base + tall * tall * eu * eu).sqrt().max(1.0e-5));
    // (a blurred mirror's a tent as wide at half its height as the box: twice as far out)
    let (soft, w) = if tall > 0.0 { (true, 2.0) } else { (false, 1.0) };
    let (hs, ht) = (w * hs, w * ht);
    let ft = Foot { eu, ev, hs, ht, hu: eu.abs() * hs + ev.abs() * ht, hv: ev.abs() * hs + eu.abs() * ht, soft };
    let (fu, fv) = (2.0 * ft.hu, 2.0 * ft.hv);
    // round each light the light it sends back on the equipment beside it, and its bloom (BLOOM_SIGMA as the eye
    // sees it, `dist` off, stretched as the footprint is); none where the caller takes the racks' light from their
    // faces' panels (`unit` 0: the probes, a path past its first bounce). The light sent back starts behind the door,
    // so it leaves only through the holes (a glass door's tint once), not THROUGH, the room's light's way in and out
    let emit = if unit > 0.0 {
        let spread = BLOOM_SIGMA * dist / base.max(1.0e-6);
        let (near, glow) = fc.glow(r, u, v, fu, fv, fu * spread, fv * spread);
        let out = if fc.bare { holes } else { fc.make.pass() * holes };
        (fc.lights(r, u, v, &ft, unit) + glow * unit) * ((1.0 - plate) * lobe(BEAM, dl.z.abs()))
            + inside * near * (out * unit / std::f32::consts::PI)
    } else {
        Vec3f::default()
    };
    // the frame's satin; a perforated sheet's lands are too narrow and too rough for the lamps' lobe (it drew their
    // arcs across the mesh), but the punched edges of its holes roll down into them
    let land = mesh * (1.0 - plate);
    let (sheen, bend) = if fc.make.glass || fc.bare {
        (if fc.bare { 0.02 * (1.0 - holes) } else { 0.02 + 0.03 * holes }, Vec3f::default())
    } else {
        let (tu, tv) = fc.make.rim(u - u0, v - v0, foot);
        (0.02 * (1.0 - mesh), vec3f(if side == 0 { tu } else { -tu }, tv, 0.0) * land)
    };
    Look { albedo, emit, sheen, bend, ..Default::default() }
}

/// What is stuck on a door's frame (`solid` its paint): on most racks a label on the top rail (white, five dark
/// characters: its row and number), on some an asset tag on the lock stile (a white tag with a barcode), each drawn
/// at its mean once its marks are unresolved.
fn stickers(fc: &Face, u: f32, v: f32, v1: f32, lock: f32, foot: f32, solid: Vec3f) -> Vec3f {
    let (s, lone) = (fc.seed, 1.0e6);
    let mut c = solid;
    if h01(s, 11) < 0.8 {
        // the label: 100 mm by half the rail, a little off the middle; five characters of 3 x 5 strokes
        let (hw, hh) = (0.05, 0.25 * fc.make.top);
        let (lu, lv) = (0.5 * fc.w + 0.08 * (h01(s, 12) - 0.5), v1 + 0.5 * fc.make.top);
        let on = edge(((u - lu).abs() - hw).max((v - lv).abs() - hh), foot, lone, 0.0);
        if on > 0.0 {
            let (x, y) = ((u - lu + hw - 0.012) / 0.0152, (v - lv + 0.6 * hh) / (0.24 * hh));
            let (ci, cx, cy) = (x.floor(), (x.fract() * 4.0).floor(), y.floor());
            let stroke = x >= 0.0 && x < 5.0 && cx < 3.0 && (0.0..5.0).contains(&cy);
            let ink = if stroke && h01(hash3_u32(ci as i32, (cx + 3.0 * cy) as i32, 53, s), 1) < 0.55 { 1.0 } else { 0.0 };
            let k = lod(0.0076, foot);
            let ink = k * ink + (1.0 - k) * 0.25;
            c = c * (1.0 - on) + (vec3f(0.78, 0.78, 0.76) * (1.0 - ink) + vec3f(0.04, 0.04, 0.05) * ink) * on;
        }
    }
    if h01(s, 13) < 0.6 {
        // the asset tag: 22 x 36 mm, its bars 0.8 mm
        let (tv, hw, hh) = (1.45 + 0.1 * h01(s, 14), 0.011, 0.018);
        let on = edge(((u - lock).abs() - hw).max((v - tv).abs() - hh), foot, lone, 0.0);
        if on > 0.0 {
            let b = ((v - tv + hh) / 0.0008).floor();
            let code = (u - lock).abs() < 0.8 * hw && (v - tv).abs() < 0.7 * hh;
            let bar = if code && h01(hash3_u32(b as i32, 1, 59, s), 1) < 0.5 { 1.0 } else { 0.0 };
            let k = lod(0.0016, foot);
            let bar = k * bar + (1.0 - k) * 0.3;
            c = c * (1.0 - on) + vec3f(0.72, 0.72, 0.7) * ((1.0 - 0.9 * bar) * on);
        }
    }
    c
}
