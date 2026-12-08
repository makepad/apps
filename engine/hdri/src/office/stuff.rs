//! What stands in the office, placed by one layout of zones from the room's size and a seed, out of a few general
//! pieces: a frame wall (a glazed partition's caps and tracks with its doors, a cubicle screen's plain panel with a
//! glass strip), a desk (a top on four legs or end panels, with or without an L return), a chair (a seat and a back
//! on five legs and castors or on four), a monitor, what lies on a desk, a pedestal, a cupboard, shelving with books,
//! a plant, a rack, the fittings (a pendant on rods, a downlight, a desk lamp, a batten) and the shell's own pieces
//! (a column, a beam or a bulkhead, a door, a board).
//!
//! Sizes are real ones (desks at 0.75 m, a 24-inch monitor, a task chair's 0.49 m seat, a pedestal 0.4 x 0.5 x
//! 0.6 m on castors, screens to 1.16 m, partitions to the ceiling with caps every 1.5 m, doors 0.95 x 2.07 m). Each
//! object has its own hashed stream (`Rng`), so a change to one leaves the others where they were. Nothing stands on
//! a perfect grid: clusters are turned a few degrees, desks jog, chairs are pulled out and turned, a desk is cleared.
use makepad_draw::*;
use std::f32::consts::{FRAC_PI_2, PI};

use super::material::Mat;
use super::scene::{Floor, Panel, Prim, Scene, Shape, Style, Thing, Window, BLIND_PASS};
use super::{Fitting, Kind, Settings};
use crate::noise::hash3_u32;
use crate::params::{RoomWindow, WindowKit};
use crate::room_window::Styled;

/// One object's stream of values in 0..1.
struct Rng {
    seed: u32,
    k: i32,
}

impl Rng {
    fn new(seed: u32, object: i32) -> Rng {
        Rng { seed: hash3_u32(object, 17, 3, seed), k: 0 }
    }

    fn f(&mut self) -> f32 {
        self.k += 1;
        (hash3_u32(self.k, 5, 11, self.seed) >> 8) as f32 / 16777216.0
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f()
    }

    fn seed(&mut self) -> u32 {
        self.k += 1;
        hash3_u32(self.k, 9, 2, self.seed)
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[((self.f() * of.len() as f32) as usize).min(of.len() - 1)]
    }
}

/// A placement: a point and a turn about the vertical (radians); a point in it goes to the room by `at`.
#[derive(Clone, Copy)]
struct Frame {
    o: Vec3f,
    yaw: f32,
}

fn rot(yaw: f32, v: Vec3f) -> Vec3f {
    let (s, c) = yaw.sin_cos();
    vec3f(c * v.x + s * v.z, v.y, -s * v.x + c * v.z)
}

impl Frame {
    fn new(x: f32, z: f32, yaw: f32) -> Frame {
        Frame { o: vec3f(x, 0.0, z), yaw }
    }

    fn at(&self, p: Vec3f) -> Vec3f {
        self.o + rot(self.yaw, p)
    }

    fn then(&self, p: Vec3f, yaw: f32) -> Frame {
        Frame { o: self.at(p), yaw: self.yaw + yaw }
    }
}

fn cs(yaw: f32) -> Vec2f {
    let (s, c) = yaw.sin_cos();
    vec2f(c, s)
}

/// Gathers primitives into things, and the lamps among them.
#[derive(Default)]
struct Build {
    prims: Vec<Prim>,
    things: Vec<Thing>,
    panels: Vec<Panel>,
    start: usize,
}

impl Build {
    fn begin(&mut self) {
        self.start = self.prims.len();
    }

    fn end(&mut self) {
        if self.prims.len() == self.start {
            return;
        }
        let (mut lo, mut hi) = self.prims[self.start].bounds();
        for p in &self.prims[self.start + 1..] {
            let (a, b) = p.bounds();
            lo = vec3f(lo.x.min(a.x), lo.y.min(a.y), lo.z.min(a.z));
            hi = vec3f(hi.x.max(b.x), hi.y.max(b.y), hi.z.max(b.z));
        }
        self.things.push(Thing { lo, hi, first: self.start as u32, count: (self.prims.len() - self.start) as u32 });
    }

    /// A box of half sizes `h` (rounded by `r`) at `p` in frame `f`, turned `yaw` more.
    #[allow(clippy::too_many_arguments)]
    fn cube(&mut self, f: &Frame, p: Vec3f, yaw: f32, h: Vec3f, r: f32, mat: Mat, color: Vec3f, seed: u32) {
        self.prims.push(Prim { c: f.at(p), yaw: cs(f.yaw + yaw), shape: Shape::Box { h, r: r.min(h.x).min(h.y).min(h.z) }, mat, color, seed });
    }

    /// A box from `lo` to `hi` in frame `f`.
    fn span(&mut self, f: &Frame, lo: Vec3f, hi: Vec3f, r: f32, mat: Mat, color: Vec3f, seed: u32) {
        self.cube(f, (lo + hi) * 0.5, 0.0, (hi - lo) * 0.5, r, mat, color, seed);
    }

    fn cyl(&mut self, f: &Frame, p: Vec3f, r: f32, h: f32, mat: Mat, color: Vec3f, seed: u32) {
        self.prims.push(Prim { c: f.at(p), yaw: cs(f.yaw), shape: Shape::Cyl { r, h }, mat, color, seed });
    }

    fn cap(&mut self, f: &Frame, a: Vec3f, b: Vec3f, r: f32, mat: Mat, color: Vec3f) {
        let (a, b) = (f.at(a), f.at(b));
        self.prims.push(Prim { c: (a + b) * 0.5, yaw: vec2f(1.0, 0.0), shape: Shape::Cap { a, b, r }, mat, color, seed: 0 });
    }

    /// Capsules along a path of points.
    fn path(&mut self, f: &Frame, pts: &[Vec3f], r: f32, mat: Mat, color: Vec3f) {
        for w in pts.windows(2) {
            self.cap(f, w[0], w[1], r, mat, color);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shell(&mut self, f: &Frame, p: Vec3f, h: Vec3f, r: f32, bend: Vec2f, tilt: f32, mat: Mat, color: Vec3f, seed: u32) {
        let (s, c) = tilt.sin_cos();
        self.prims.push(Prim { c: f.at(p), yaw: cs(f.yaw), shape: Shape::Shell { h, r, bend, tilt: vec2f(c, s) }, mat, color, seed });
    }

    /// A flush lamp's face in the ceiling at `c` (room frame), half sizes along x and z.
    fn lamp(&mut self, c: Vec3f, half: Vec2f, radiance: Vec3f, troffer: bool) {
        self.panels.push(Panel { center: c, half, u: vec2f(1.0, 0.0), normal: vec3f(0.0, -1.0, 0.0), radiance, flush: true, troffer, beam: 0 });
    }

    /// A fitting's face at `c` of frame `f` (its long side along the frame's x), half sizes along and across, looking
    /// down, or (`front`) toward the frame's +z.
    fn fitting(&mut self, f: &Frame, c: Vec3f, half: Vec2f, radiance: Vec3f, front: bool) {
        let u = rot(f.yaw, vec3f(1.0, 0.0, 0.0));
        let normal = if front { rot(f.yaw, vec3f(0.0, 0.0, 1.0)) } else { vec3f(0.0, -1.0, 0.0) };
        self.panels.push(Panel { center: f.at(c), half, u: vec2f(u.x, u.z), normal, radiance, flush: false, troffer: false, beam: 0 });
    }
}

/// The windows' glass amount (room_window.rs: each amount takes 12 % of the light): a low-e double unit's 70 %.
pub const GLAZING: f32 = 2.5;

const WHITE_STEEL: Vec3f = Vec3f { x: 0.74, y: 0.74, z: 0.72 };
const BLACK: Vec3f = Vec3f { x: 0.028, y: 0.029, z: 0.031 };
const ALU: Vec3f = Vec3f { x: 0.55, y: 0.56, z: 0.57 };
const CHROME: Vec3f = Vec3f { x: 0.75, y: 0.75, z: 0.76 };
const CLEAR: Vec3f = Vec3f { x: 0.95, y: 0.97, z: 0.96 };
const OAK: Vec3f = Vec3f { x: 0.52, y: 0.38, z: 0.24 };

/// What a frame wall holds between its posts: glass up to its head rail (`tint`; a frosted band at 1.0-1.45 m when
/// `band`) over a plain fabric panel up to `panel` m (a cubicle screen: a panel with a glass strip; 0 for none, a
/// glazed partition on its base rail).
#[derive(Clone, Copy)]
struct Infill {
    tint: Vec3f,
    band: bool,
    panel: f32,
    fabric: Vec3f,
    frame: Vec3f,
}

impl Infill {
    /// Glass in frames of colour `frame`.
    fn glass(tint: Vec3f, band: bool, frame: Vec3f) -> Infill {
        Infill { tint, band, panel: 0.0, fabric: tint, frame }
    }

    fn screen(fabric: Vec3f, panel: f32) -> Infill {
        Infill { tint: CLEAR, band: false, panel, fabric, frame: ALU }
    }
}

/// A frame wall along +x of `f` from 0 to `len`, `top` high, its posts about every `module` (a glazed partition's
/// caps, a cubicle screen's frames), `post` wide: a head rail and the infill under it; in a glazed one a door
/// (`door`: its start along the wall and its width), a timber leaf with a glass transom over it: no post and no base
/// rail through its opening. Each module is a thing of its own. Without `first` the wall starts at the post of
/// the wall it adjoins (a run of rooms' fronts, a cross wall from a front: one post where they meet).
#[allow(clippy::too_many_arguments)]
fn frame_wall(b: &mut Build, f: &Frame, len: f32, top: f32, module: f32, post: f32, first: bool, inf: Infill, door: Option<(f32, f32)>, r: &mut Rng) {
    let n = (len / module).round().max(1.0) as usize;
    // (a glazed partition's head and base rails 60 mm, or as deep as 0.8 of a wider post)
    let rail = if inf.panel > 0.0 { post } else { (0.8 * post).max(0.06) };
    let deep = 0.5 * post.min(0.045);
    let alu = |b: &mut Build, lo: Vec3f, hi: Vec3f| b.span(f, lo, hi, 0.002, Mat::Steel, inf.frame, 0);
    let pane = |b: &mut Build, x0: f32, x1: f32, y0: f32, y1: f32| {
        if x1 - x0 > 0.02 && y1 - y0 > 0.02 {
            b.span(f, vec3f(x0, y0, -0.004), vec3f(x1, y1, 0.004), 0.0, Mat::Glass, inf.tint, inf.band as u32);
        }
    };
    for k in 0..n {
        let (x0, x1) = (k as f32 * len / n as f32, (k + 1) as f32 * len / n as f32);
        b.begin();
        // (the opening, as a share of this module: none, or where the door stands in it)
        let (g0, g1) = door.map_or((x1, x1), |(dx, dw)| (dx.clamp(x0, x1), (dx + dw).clamp(x0, x1)));
        for x in [x0, x1].into_iter().take(1 + (k + 1 == n) as usize).skip((k == 0 && !first) as usize) {
            let x = x.clamp(0.5 * post, len - 0.5 * post);
            if door.is_some_and(|(dx, dw)| x + 0.5 * post > dx && x - 0.5 * post < dx + dw) {
                continue;
            }
            alu(b, vec3f(x - 0.5 * post, 0.0, -deep), vec3f(x + 0.5 * post, top, deep));
        }
        alu(b, vec3f(x0, top - rail, -0.9 * deep), vec3f(x1, top, 0.9 * deep));
        let y0 = if inf.panel > 0.0 {
            b.span(f, vec3f(x0, 0.03, -0.015), vec3f(x1, inf.panel, 0.015), 0.003, Mat::Fabric, inf.fabric, r.seed());
            inf.panel
        } else {
            for (a, e) in [(x0, g0), (g1, x1)] {
                if e - a > 0.005 {
                    alu(b, vec3f(a, 0.0, -0.9 * deep), vec3f(e, rail, 0.9 * deep));
                }
            }
            rail
        };
        let y1 = top - rail;
        match door {
            Some((dx, dw)) if dx < x1 && dx + dw > x0 => {
                pane(b, x0, dx, y0, y1);
                pane(b, dx + dw, x1, y0, y1);
                if dx >= x0 {
                    // the door: its frame, a timber leaf, a knob, the transom glass over it
                    let head = 2.1;
                    for x in [dx, dx + dw] {
                        b.span(f, vec3f(x - 0.025, 0.0, -0.03), vec3f(x + 0.025, top, 0.03), 0.002, Mat::Steel, inf.frame, 0);
                    }
                    b.span(f, vec3f(dx, head, -0.03), vec3f(dx + dw, head + 0.05, 0.03), 0.002, Mat::Steel, inf.frame, 0);
                    b.span(f, vec3f(dx + 0.03, 0.01, -0.02), vec3f(dx + dw - 0.03, head - 0.005, 0.02), 0.002, Mat::Veneer, OAK * r.range(0.9, 1.1), r.seed());
                    for s in [-1.0f32, 1.0] {
                        b.cap(f, vec3f(dx + dw - 0.1, 1.02, s * 0.02), vec3f(dx + dw - 0.1, 1.02, s * 0.065), 0.022, Mat::Chrome, CHROME);
                    }
                    pane(b, dx + 0.025, dx + dw - 0.025, head + 0.05, y1);
                }
            }
            _ => pane(b, x0, x1, y0, y1),
        }
        b.end();
    }
}

/// How a desk stands: end panels and a modesty panel in the top's melamine, or four legs and rails under the top in
/// a finish (`Mat::Steel` powder coat or `Mat::Chrome`) and colour.
#[derive(Clone, Copy, PartialEq)]
enum Legs {
    Panel,
    Four(Mat, Vec3f),
}

/// A desk `w` x `d` with its top at 0.75 m (`top_y` otherwise), centred on `f`'s origin on the floor, +z toward the
/// sitter; `ret` an L return (its width along x, its length toward the sitter) at the right end.
#[allow(clippy::too_many_arguments)]
fn desk(b: &mut Build, f: &Frame, w: f32, d: f32, top_y: f32, mat: Mat, col: Vec3f, legs: Legs, ret: Option<(f32, f32)>, r: &mut Rng) {
    b.begin();
    let (hx, hz, t) = (0.5 * w, 0.5 * d, 0.025);
    let (lm, leg) = match legs {
        Legs::Panel => (Mat::Melamine, col * 0.97),
        Legs::Four(m, c) => (m, c),
    };
    let top_seed = r.seed();
    b.cube(f, vec3f(0.0, top_y - 0.5 * t, 0.0), 0.0, vec3f(hx, 0.5 * t, hz), 0.003, mat, col, top_seed);
    let under = top_y - t;
    match legs {
        Legs::Four(..) => {
            let (lw, ld) = (0.022, 0.03);
            for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                b.cube(f, vec3f(sx * (hx - 0.06), 0.5 * under, sz * (hz - 0.06)), 0.0, vec3f(lw, 0.5 * under, ld), 0.003, lm, leg, 0);
            }
            for sz in [-1.0, 1.0] {
                b.cube(f, vec3f(0.0, under - 0.03, sz * (hz - 0.06)), 0.0, vec3f(hx - 0.08, 0.03, 0.01), 0.002, lm, leg, 0);
            }
        }
        Legs::Panel => {
            for sx in [-1.0, 1.0] {
                b.cube(f, vec3f(sx * (hx - 0.03), 0.5 * under, -0.02), 0.0, vec3f(0.0125, 0.5 * under, hz - 0.06), 0.002, lm, leg, 0);
            }
            b.cube(f, vec3f(0.0, under - 0.2, -(hz - 0.05)), 0.0, vec3f(hx - 0.045, 0.17, 0.009), 0.002, lm, leg, 0);
        }
    }
    if let Some((rw, rl)) = ret {
        let x = hx - 0.5 * rw;
        b.cube(f, vec3f(x, top_y - 0.5 * t, hz + 0.5 * rl), 0.0, vec3f(0.5 * rw, 0.5 * t, 0.5 * rl + 0.001), 0.003, mat, col, top_seed);
        // the inner corner rounded off: a quarter of a disc in the angle, a hair under the tops (no equal hits)
        b.cyl(f, vec3f(x - 0.5 * rw, top_y - 0.5 * t - 3.0e-4, hz), 0.12, 0.5 * t, mat, col, top_seed);
        b.cube(f, vec3f(x, 0.5 * under, hz + rl - 0.03), 0.0, vec3f(0.5 * rw - 0.03, 0.5 * under, 0.0125), 0.002, lm, leg, 0);
    }
    b.end();
}

/// A monitor (lit or dark) at `at` of a desk's frame `df`, turned `yaw` more: a thin box on a neck and a foot, its
/// glass toward the sitter.
fn monitor(b: &mut Build, df: &Frame, at: Vec3f, yaw: f32, top: f32, lit: bool, r: &mut Rng) {
    let f = &df.then(at, yaw);
    b.begin();
    let y = r.range(0.0, 0.04) + top - 0.75;
    let (case, stand) = (BLACK, vec3f(0.05, 0.05, 0.055));
    let glass = if lit { Mat::MonitorOn } else { Mat::MonitorOff };
    b.cube(f, vec3f(0.0, 1.035 + y, -0.03), 0.0, vec3f(0.272, 0.165, 0.021), 0.003, glass, case, r.seed());
    b.cube(f, vec3f(0.0, 0.86 + 0.5 * y, -0.061), 0.0, vec3f(0.03, 0.11 + 0.5 * y, 0.012), 0.006, Mat::Plastic, stand, 0);
    b.cube(f, vec3f(0.0, top + 0.006, -0.05), 0.0, vec3f(0.11, 0.006, 0.09), 0.005, Mat::Plastic, stand, 0);
    b.end();
}

/// A chair, the one family: a seat and a back, bent shells, on a base. `star`: five legs on castors under a gas
/// column, arms on posts, the shells padded in fabric (a task chair; its base chrome when its back is a tall one);
/// else moulded shells on four chrome legs (a café's or a meeting table's). `back` the back's half height.
#[derive(Clone, Copy)]
struct Chair {
    star: bool,
    back: f32,
    col: Vec3f,
}

const TASK: Chair = Chair { star: true, back: 0.27, col: Vec3f { x: 0.05, y: 0.05, z: 0.06 } };

/// A chair as `c` says; its frame's +z is where the sitter looks.
fn chair(b: &mut Build, f: &Frame, c: Chair, r: &mut Rng) {
    b.begin();
    let (mat, t, y) = if c.star { (Mat::Fabric, 0.04, 0.49) } else { (Mat::Plastic, 0.006, 0.45) };
    let base = if !c.star || c.back > 0.28 { (Mat::Chrome, CHROME) } else { (Mat::Plastic, BLACK) };
    if c.star {
        let spin = r.range(0.0, 1.2);
        for k in 0..5 {
            let (s, cs) = (spin + k as f32 * std::f32::consts::TAU / 5.0).sin_cos();
            b.cap(f, vec3f(0.0, 0.095, 0.0), vec3f(0.3 * cs, 0.065, 0.3 * s), 0.017, base.0, base.1);
            // the castor: a twin wheel turned its own way under the leg's end
            let (ts, tc) = r.range(0.0, 3.1).sin_cos();
            let (at, w) = (vec3f(0.3 * cs, 0.027, 0.3 * s), vec3f(0.017 * tc, 0.0, 0.017 * ts));
            b.cap(f, at - w, at + w, 0.027, Mat::Plastic, vec3f(0.035, 0.035, 0.038));
        }
        b.cyl(f, vec3f(0.0, 0.16, 0.0), 0.034, 0.06, Mat::Plastic, BLACK, 0);
        b.cyl(f, vec3f(0.0, 0.3, 0.0), 0.023, 0.12, Mat::Steel, vec3f(0.12, 0.12, 0.13), 0);
        b.cube(f, vec3f(0.0, 0.43, -0.02), 0.0, vec3f(0.1, 0.025, 0.13), 0.01, Mat::Plastic, BLACK, 0);
        b.cap(f, vec3f(0.0, 0.46, -0.16), vec3f(0.0, 0.66, -0.29), 0.028, Mat::Plastic, BLACK);
        for sx in [-1.0, 1.0] {
            b.cap(f, vec3f(sx * 0.24, 0.47, -0.04), vec3f(sx * 0.27, 0.66, -0.02), 0.014, base.0, base.1);
            b.cube(f, vec3f(sx * 0.27, 0.673, 0.0), 0.0, vec3f(0.035, 0.014, 0.12), 0.012, Mat::Plastic, vec3f(0.04, 0.04, 0.045), 0);
        }
    } else {
        for (sx, sz) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            b.cap(f, vec3f(sx * 0.21, 0.012, sz * 0.2), vec3f(sx * 0.07, 0.42, sz * 0.06), 0.008, Mat::Chrome, CHROME);
        }
        b.cyl(f, vec3f(0.0, 0.42, 0.0), 0.07, 0.012, Mat::Steel, BLACK, 0);
    }
    b.shell(f, vec3f(0.0, y, 0.02), vec3f(0.24, t, 0.23), t, vec2f(0.45, 0.0), 0.0, mat, c.col, r.seed());
    let back = if c.star { vec3f(0.23, c.back, 0.035) } else { vec3f(0.22, c.back, 0.006) };
    b.shell(f, vec3f(0.0, y + 0.12 + c.back, if c.star { -0.3 } else { -0.24 }), back, back.z, vec2f(0.0, if c.star { 0.9 } else { 1.3 }), -0.18, mat, c.col, r.seed());
    b.end();
}

/// What lies on a desk whose top is at `top`: a keyboard and mouse at the front, now and then a mug, a phone, a
/// sticky note, a stack of papers (in the desk's frame, +z toward the sitter).
fn desk_things(b: &mut Build, f: &Frame, top: f32, r: &mut Rng, white_keys: bool) {
    b.begin();
    let kx = r.range(-0.12, 0.08);
    let kc = if white_keys { vec3f(0.72, 0.72, 0.70) } else { vec3f(0.05, 0.05, 0.055) };
    b.cube(f, vec3f(kx, top + 0.011, 0.14 + r.range(-0.03, 0.04)), r.range(-0.08, 0.08), vec3f(0.215, 0.011, 0.068), 0.004, Mat::Keys, kc, 0);
    b.end();
    b.begin();
    b.cube(f, vec3f(kx + 0.33 + r.range(0.0, 0.08), top + 0.016, 0.16 + r.range(-0.05, 0.05)), r.range(-0.4, 0.4), vec3f(0.031, 0.016, 0.056), 0.015, Mat::Plastic, kc * 0.9, 0);
    b.end();
    if r.f() < 0.8 {
        mug(b, f, vec3f(r.range(-0.7, -0.45), top, r.range(0.0, 0.25)), r);
    }
    if r.f() < 0.5 {
        // a desk phone: a flat base, the handset across its back
        b.begin();
        let pf = f.then(vec3f(r.range(-0.75, -0.55), top, r.range(-0.25, -0.1)), r.range(-0.5, 0.2));
        let grey = vec3f(0.06, 0.062, 0.068);
        b.cube(&pf, vec3f(0.0, 0.02, 0.0), 0.0, vec3f(0.095, 0.02, 0.09), 0.008, Mat::Plastic, grey, 0);
        b.cap(&pf, vec3f(-0.07, 0.058, -0.05), vec3f(0.07, 0.058, -0.05), 0.02, Mat::Plastic, grey * 0.85);
        b.end();
    }
    if r.f() < 0.5 {
        b.begin();
        b.cube(f, vec3f(r.range(-0.3, 0.0), top + 0.002, r.range(0.25, 0.35)), r.range(-0.6, 0.6), vec3f(0.038, 0.002, 0.038), 0.0, Mat::Paper, vec3f(0.85, 0.75, 0.25), 0);
        b.end();
    }
    if r.f() < 0.85 {
        papers(b, f, vec3f(r.range(0.35, 0.6), top, r.range(-0.05, 0.2)), 2 + (r.f() * 6.0) as usize, r);
    }
}

/// A mug standing at `at`, its handle turned its own way.
fn mug(b: &mut Build, f: &Frame, at: Vec3f, r: &mut Rng) {
    b.begin();
    let c = r.pick(&[vec3f(0.78, 0.77, 0.73), vec3f(0.55, 0.08, 0.06), vec3f(0.08, 0.2, 0.45), vec3f(0.12, 0.12, 0.12)]);
    b.cyl(f, at + vec3f(0.0, 0.048, 0.0), 0.041, 0.048, Mat::Mug, c, 0);
    let (s, cc) = r.range(0.0, 6.28).sin_cos();
    let o = vec3f(0.05 * cc, 0.0, 0.05 * s);
    b.cap(f, at + o + vec3f(0.0, 0.025, 0.0), at + o + vec3f(0.0, 0.07, 0.0), 0.009, Mat::Mug, c);
    b.end();
}

/// A loose stack of `n` A4 sheets at `at`.
fn papers(b: &mut Build, f: &Frame, at: Vec3f, n: usize, r: &mut Rng) {
    b.begin();
    let base_yaw = r.range(-0.4, 0.4);
    for k in 0..n {
        let off = vec3f(r.range(-0.015, 0.015), 0.0007 + 0.0014 * k as f32, r.range(-0.015, 0.015));
        let shade = r.range(0.93, 1.0);
        b.cube(f, at + off, base_yaw + r.range(-0.08, 0.08), vec3f(0.105, 0.0006, 0.1485), 0.0, Mat::Paper, vec3f(0.86, 0.86, 0.83) * shade, r.seed());
    }
    b.end();
}

/// A pedestal of three drawers on castors at `p` of `f`.
fn pedestal(b: &mut Build, f: &Frame, p: Vec3f, col: Vec3f, r: &mut Rng) {
    b.begin();
    let pf = f.then(p, r.range(-0.05, 0.05));
    b.cube(&pf, vec3f(0.0, 0.32, 0.0), 0.0, vec3f(0.2, 0.28, 0.25), 0.004, Mat::Melamine, col, 1);
    for (cx, cz) in [(-0.16f32, -0.21f32), (0.16, -0.21), (-0.16, 0.21), (0.16, 0.21)] {
        b.cyl(&pf, vec3f(cx, 0.02, cz), 0.02, 0.02, Mat::Plastic, BLACK, 0);
    }
    b.end();
}

/// A workstation at a desk of frame `df` (top at 0.75 m): a monitor at its own small angle, lit or dark, what lies on
/// the desk (white keys where `white`), now and then a tower and a bin on the floor, its chair pulled out and turned;
/// an empty desk keeps only a monitor and papers.
#[allow(clippy::too_many_arguments)]
fn workstation(b: &mut Build, df: &Frame, w: f32, ret: Option<(f32, f32)>, empty: bool, white: bool, seat: Chair, r: &mut Rng) {
    let lit = !empty && r.f() < 0.7;
    let at = vec3f(r.range(-0.19, 0.14), 0.0, -0.2 + r.range(-0.03, 0.05));
    monitor(b, df, at, r.range(-0.08, 0.08), 0.75, lit, r);
    if empty {
        if r.f() < 0.6 {
            papers(b, df, vec3f(r.range(-0.4, 0.4), 0.75, r.range(0.0, 0.2)), 3, r);
        }
    } else {
        let white = white || r.f() < 0.3;
        desk_things(b, df, 0.75, r, white);
    }
    if r.f() < 0.4 {
        b.begin();
        b.cube(df, vec3f(-0.5 * w + 0.15, 0.215, -0.1), r.range(-0.1, 0.1), vec3f(0.095, 0.215, 0.225), 0.004, Mat::Tower, BLACK, 0);
        b.end();
    }
    if r.f() < 0.3 {
        b.begin();
        b.cyl(df, vec3f(r.range(-0.3, 0.2), 0.17, r.range(-0.15, 0.0)), 0.145, 0.17, Mat::Mug, vec3f(0.11, 0.115, 0.12), 0);
        b.end();
    }
    // the chair: pulled out 0.1-0.5 m and turned up to 25 degrees, now and then rolled away; beside an L return
    // it keeps its reach (0.42 m, its back turned) clear of the return and the pedestal under it
    let away = r.f() < 0.12;
    let (pull, turn, side) = if away { (r.range(0.7, 1.1), r.range(-1.2, 1.2), r.range(-0.6, 0.6)) } else { (r.range(0.1, 0.5), r.range(-0.44, 0.44), r.range(-0.15, 0.15)) };
    let side = match ret {
        // the same spread, moved into the room the return leaves (away: all of it; at the desk: its last 0.3 m)
        Some((rw, _)) => {
            let (lo, hi) = (-0.5 * w + 0.48, 0.5 * w - rw - 0.42);
            if away { lo + (hi - lo) * (side + 0.6) / 1.2 } else { hi - 0.3 + 0.3 * (side + 0.15) / 0.3 }
        }
        None => side,
    };
    let cf = df.then(vec3f(side, 0.0, 0.2 + pull), PI + turn);
    chair(b, &cf, seat, r);
}

/// A low cupboard or a tall cabinet `w` x `d` x `h` against a wall, its doors toward +z of `f`.
fn cupboard(b: &mut Build, f: &Frame, w: f32, d: f32, h: f32, col: Vec3f) {
    b.begin();
    b.cube(f, vec3f(0.0, 0.5 * h, 0.0), 0.0, vec3f(0.5 * w, 0.5 * h, 0.5 * d), 0.004, Mat::Melamine, col, if h > 1.5 { 2 } else { 3 });
    for sx in [-1.0, 1.0] {
        b.cube(f, vec3f(sx * 0.03, h - 0.25, 0.5 * d + 0.007), 0.0, vec3f(0.007, 0.07, 0.01), 0.004, Mat::Steel, ALU, 0);
    }
    b.end();
}

/// Shelving `w` wide, `h` tall and `d` deep against a wall (fronts toward +z of `f`): a carcass of `col` (its back
/// too) with uprights about every 0.9 m and shelves about every 0.4 m, each bay holding books, binders, a frame or
/// nothing.
fn shelving(b: &mut Build, f: &Frame, w: f32, h: f32, d: f32, col: Vec3f, r: &mut Rng) {
    let bays = (w / 0.9).round().max(1.0) as usize;
    let rows = (h / 0.4).round().max(1.0) as usize;
    let (bw, rh, t) = (w / bays as f32, h / rows as f32, 0.02);
    for i in 0..bays {
        b.begin();
        let x0 = -0.5 * w + i as f32 * bw;
        b.span(f, vec3f(x0, 0.0, -0.5 * d), vec3f(x0 + t, h, 0.5 * d), 0.002, Mat::Wood, col, 3);
        if i + 1 == bays {
            b.span(f, vec3f(x0 + bw - t, 0.0, -0.5 * d), vec3f(x0 + bw, h, 0.5 * d), 0.002, Mat::Wood, col, 3);
        }
        b.span(f, vec3f(x0, 0.0, -0.5 * d), vec3f(x0 + bw, h, -0.5 * d + 0.008), 0.0, Mat::Wood, col, 4);
        for j in 0..=rows {
            let y = (j as f32 * rh).min(h - t);
            b.span(f, vec3f(x0 + t, y, -0.5 * d), vec3f(x0 + bw - t, y + t, 0.5 * d), 0.002, Mat::Wood, col, 4);
        }
        b.end();
        for j in 0..rows {
            let y = j as f32 * rh + t;
            let roll = r.f();
            b.begin();
            if roll < 0.45 {
                // a row of books from one side, its length its own
                let len = r.range(0.35, 1.0) * (bw - 2.0 * t - 0.02);
                let x = if r.f() < 0.5 { x0 + t + 0.005 } else { x0 + bw - t - 0.005 - len };
                let bh = (rh - t - 0.04).min(r.range(0.2, 0.3));
                b.span(f, vec3f(x, y, -0.5 * d + 0.02), vec3f(x + len, y + bh, 0.5 * d - 0.03), 0.0, Mat::Books, vec3f(0.5, 0.5, 0.5), r.seed());
            } else if roll < 0.7 {
                // binders, a few leaning
                let n = 3 + (r.f() * 6.0) as usize;
                let mut x = x0 + t + 0.01;
                let c = r.pick(&[vec3f(0.05, 0.12, 0.35), vec3f(0.06, 0.06, 0.07), vec3f(0.6, 0.6, 0.6), vec3f(0.5, 0.06, 0.05)]);
                for _ in 0..n {
                    let bwid = 0.03 + 0.012 * r.f();
                    let bh = (rh - t - 0.03).min(0.31);
                    b.cube(f, vec3f(x + bwid, y + 0.5 * bh, 0.0), r.range(-0.03, 0.03), vec3f(bwid, 0.5 * bh, (0.5 * d - 0.04).min(0.14)), 0.003, Mat::Binder, c * r.range(0.85, 1.1), r.seed());
                    x += 2.0 * bwid + 0.003;
                    if x > x0 + bw - 0.1 {
                        break;
                    }
                }
            }
            b.end();
        }
    }
}

/// A plant in a white pot `h` tall overall: strap leaves arching from the stems, each its own length, turn and
/// droop.
fn plant(b: &mut Build, f: &Frame, h: f32, r: &mut Rng) {
    b.begin();
    let pr = 0.12 + 0.08 * h;
    let ph = 0.25 + 0.1 * h;
    b.cyl(f, vec3f(0.0, 0.5 * ph, 0.0), pr, 0.5 * ph, Mat::Mug, vec3f(0.82, 0.82, 0.8), 0);
    b.cyl(f, vec3f(0.0, ph - 0.02, 0.0), pr - 0.012, 0.004, Mat::Plastic, vec3f(0.07, 0.05, 0.035), 0);
    let n = 9 + (r.f() * 6.0) as usize;
    let green = vec3f(0.05, 0.13, 0.045) * r.range(0.8, 1.2);
    for k in 0..n {
        let a = k as f32 * 2.39996 + r.range(-0.3, 0.3);
        let up = ph + r.range(0.2, 1.0) * (h - ph);
        let len = r.range(0.25, 0.45) * h.max(0.6);
        let lf = f.then(vec3f(0.04 * a.cos(), 0.0, 0.04 * a.sin()), a);
        b.cap(f, vec3f(0.02 * a.cos(), ph - 0.02, 0.02 * a.sin()), vec3f(0.04 * a.cos(), up, 0.04 * a.sin()), 0.006, Mat::Leaf, green * 0.8);
        let droop = r.range(0.08, 0.25);
        let hx = 0.5 * len;
        b.shell(&lf, vec3f(0.0, up + 0.004, 0.0), vec3f(hx, 0.003, r.range(0.025, 0.05)), 0.002, vec2f(-droop / (hx * hx), 0.0), r.range(-0.3, 0.3), Mat::Leaf, green, r.seed());
    }
    b.end();
}

/// A linear pendant `len` long hung on two rods from the ceiling at `ceil`, its face at `y` looking down, along x of
/// a frame turned a whole number of quarters.
fn pendant(b: &mut Build, f: &Frame, len: f32, y: f32, ceil: f32, radiance: Vec3f) {
    b.begin();
    for s in [-1.0f32, 1.0] {
        b.cap(f, vec3f(s * (0.5 * len - 0.15), y + 0.04, 0.0), vec3f(s * (0.5 * len - 0.15), ceil, 0.0), 0.003, Mat::Chrome, CHROME);
    }
    b.cyl(f, vec3f(0.0, ceil - 0.004, 0.0), 0.04, 0.004, Mat::Steel, WHITE_STEEL, 0);
    b.cube(f, vec3f(0.0, y + 0.025, 0.0), 0.0, vec3f(0.5 * len, 0.019, 0.065), 0.006, Mat::Steel, vec3f(0.62, 0.62, 0.63), 0);
    b.cube(f, vec3f(0.0, y + 0.003, 0.0), 0.0, vec3f(0.5 * len - 0.012, 0.003, 0.053), 0.0, Mat::Lamp, radiance, 0);
    b.end();
    b.fitting(f, vec3f(0.0, y - 0.0005, 0.0), vec2f(0.5 * len - 0.012, 0.053), radiance, false);
}

/// A recessed downlight in a surface at height `y`: a disc of 75 mm radius.
fn downlight(b: &mut Build, x: f32, y: f32, z: f32, radiance: Vec3f) {
    let f = Frame::new(x, z, 0.0);
    b.begin();
    b.cyl(&f, vec3f(0.0, y - 0.003, 0.0), 0.09, 0.003, Mat::Steel, WHITE_STEEL, 0);
    b.cyl(&f, vec3f(0.0, y - 0.0065, 0.0), 0.075, 0.0005, Mat::Lamp, radiance, 0);
    b.end();
    b.fitting(&f, vec3f(0.0, y - 0.0075, 0.0), vec2f(0.0665, 0.0665), radiance, false);
}

/// A batten as the Parking garage's (presets.rs `batten_row`): a 1.5 m tube 0.07 m wide in a narrow grey housing,
/// along x at (x, z), hung 0.3 m under `ceil` (the ceiling, or the height it hangs at under an open one) on two rods
/// up to the ceiling at `deck`.
fn batten(b: &mut Build, x: f32, z: f32, ceil: f32, deck: f32, radiance: Vec3f) {
    let f = Frame::new(x, z, 0.0);
    let y = ceil - 0.3;
    b.begin();
    for s in [-0.55f32, 0.55] {
        b.cap(&f, vec3f(s, y + 0.06, 0.0), vec3f(s, deck, 0.0), 0.003, Mat::Steel, ALU);
    }
    b.cube(&f, vec3f(0.0, y + 0.04, 0.0), 0.0, vec3f(0.78, 0.025, 0.05), 0.004, Mat::Steel, vec3f(0.5, 0.5, 0.5), 0);
    b.cube(&f, vec3f(0.0, y + 0.0075, 0.0), 0.0, vec3f(0.75, 0.0075, 0.035), 0.0, Mat::Lamp, radiance, 0);
    b.end();
    b.fitting(&f, vec3f(0.0, y - 0.0005, 0.0), vec2f(0.75, 0.035), radiance, false);
}

/// The ceiling's lights over lo..hi (x, z) under a ceiling at `ceil`, as the settings' `Lights` say: fittings
/// `spacing` apart each way (a batten's row at least 1.85 m a fitting), the share `off` dark; one whose footprint
/// meets an `avoid` box (a beam, a column, a partition's line) moves off it across the box's narrow side, or is left
/// out where that is not clear either. In a tile ceiling (lines on `tiles` + 0.6 k) a panel or a troffer fills the
/// tile its place falls in; elsewhere each sits a little off its grid.
fn ceiling_lights(b: &mut Build, s: &Settings, lo: Vec2f, hi: Vec2f, ceil: f32, avoid: &[(Vec2f, Vec2f)], tiles: Option<Vec2f>, r: &mut Rng) {
    let l = s.lights.clamped();
    let bat = l.fitting == Fitting::Battens;
    let half = if bat { vec2f(0.78, 0.05) } else { vec2f(0.29, 0.29) };
    // a batten's tube as much brighter than a panel's face as gives the same light
    let face = s.lamp(l.nits) * if bat { 0.58 * 0.58 / (1.5 * 0.07) } else { 1.0 };
    let span = hi - lo;
    let n = vec2f((span.x / if bat { l.spacing.max(1.85) } else { l.spacing }).round().max(1.0), (span.y / l.spacing).round().max(1.0));
    for j in 0..n.y as usize {
        for i in 0..n.x as usize {
            let (mut x, mut z) = (lo.x + (i as f32 + 0.5) * span.x / n.x, lo.y + (j as f32 + 0.5) * span.y / n.y);
            let (jx, jz) = (r.range(-0.15, 0.15), r.range(-0.15, 0.15));
            let on = r.f() >= l.off;
            match tiles {
                Some(o) if !bat => {
                    x = o.x + 0.6 * ((x - o.x) / 0.6 - 0.5).round() + 0.3;
                    z = o.y + 0.6 * ((z - o.y) / 0.6 - 0.5).round() + 0.3;
                }
                _ => {
                    x += jx;
                    z += jz;
                }
            }
            let reach = half + vec2f(0.1, 0.1);
            let meets = |x: f32, z: f32| avoid.iter().find(|(a, c)| x + reach.x > a.x && x - reach.x < c.x && z + reach.y > a.y && z - reach.y < c.y).copied();
            if let Some((a, c)) = meets(x, z) {
                let step = if tiles.is_some() { 0.6 } else { 0.0 };
                if c.x - a.x < c.y - a.y {
                    let to = if x < 0.5 * (a.x + c.x) { a.x - reach.x } else { c.x + reach.x };
                    x = if step > 0.0 { x + step * ((to - x) / step).abs().ceil() * (to - x).signum() } else { to };
                } else {
                    let to = if z < 0.5 * (a.y + c.y) { a.y - reach.y } else { c.y + reach.y };
                    z = if step > 0.0 { z + step * ((to - z) / step).abs().ceil() * (to - z).signum() } else { to };
                }
                if meets(x, z).is_some() || x < lo.x || x > hi.x || z < lo.y || z > hi.y {
                    continue;
                }
            }
            let radiance = if on { face } else { Vec3f::default() };
            if bat {
                batten(b, x, z, ceil, s.size.y, radiance);
            } else {
                b.lamp(vec3f(x, ceil, z), half, radiance, l.fitting == Fitting::Troffers);
            }
        }
    }
}

/// The height a server room's battens hang at under its open ceiling, as under the tile ceiling it had (m).
const HUNG: f32 = 2.7;

/// A server room's open ceiling (as in Meanwhile and Pleiades 2): the slab's steel beams across the room between its
/// bays, and a rectangular duct along every other row of racks (over the rows, clear of the battens over the aisles),
/// under the slab and through the trays' rods; each a box (lo, hi). Both keep above the hung battens and the trays:
/// in a room too low for that (`size=`) a beam is shallower or left out, and so is a duct.
fn open_ceiling_plan(s: &Settings, aisles: &[(f32, f32)], x0: f32) -> (Vec<(Vec3f, Vec3f)>, Vec<(Vec3f, Vec3f)>) {
    let z = s.size;
    let bays = (z.x / 6.0).round().max(1.0);
    let under = if z.y - 0.4 >= HUNG { Some(z.y - 0.4) } else { (z.y - HUNG >= 0.15).then_some(HUNG + 0.05) };
    let beams = under.map_or(Vec::new(), |y| (1..bays as usize).map(|k| k as f32 * z.x / bays).map(|x| (vec3f(x - 0.09, y, 0.0), vec3f(x + 0.09, z.y, z.z))).collect());
    // the rows lie between the aisles
    let rows: Vec<f32> = aisles.windows(2).map(|w| 0.5 * (w[0].1 + w[1].0)).collect();
    let mut ducts = Vec::new();
    for (i, &rz) in rows.iter().enumerate().filter(|(i, _)| i % 2 == 0) {
        let mut rr = Rng::new(s.seed, 95 + i as i32);
        let (w, h) = (rr.range(0.5, 0.7), rr.range(0.3, 0.4));
        let top = z.y - rr.range(0.08, 0.15);
        // clear of the trays' lips (2.42 m) and the hung battens' rods
        if top - h >= HUNG - 0.2 {
            ducts.push((vec3f(x0 - 0.6, top - h, rz - 0.5 * w), vec3f(z.x, top, rz + 0.5 * w)));
        }
    }
    (beams, ducts)
}

/// The open ceiling's beams and ducts (`open_ceiling_plan`), in the slab's paint (`Finish::ceiling_rgb`), the ducts a
/// little lighter.
fn open_ceiling(b: &mut Build, s: &Settings, beams: &[(Vec3f, Vec3f)], ducts: &[(Vec3f, Vec3f)]) {
    let paint = s.finish.clamped().ceiling_rgb;
    let o = Frame::new(0.0, 0.0, 0.0);
    for &(lo, hi) in beams {
        b.begin();
        b.span(&o, lo, hi, 0.004, Mat::Paint, paint, 41);
        b.end();
    }
    let duct = paint * 1.4;
    for &(lo, hi) in ducts {
        b.begin();
        b.span(&o, lo, hi, 0.006, Mat::Paint, vec3f(duct.x.min(0.9), duct.y.min(0.9), duct.z.min(0.9)), 43);
        b.end();
    }
}

/// The LED strip low along the walls (over the skirting, 12 mm high, its face down: it washes the floor in a band
/// along the wall), as the settings say, on every wall but one whose windows come down near the floor; its light in
/// pieces of at most 2.5 m.
fn led_strip(b: &mut Build, s: &Settings, windows: &[Window]) {
    let l = s.lights.clamped();
    if l.strip <= 0.0 {
        return;
    }
    let radiance = l.strip_color * (l.strip * s.per_nit);
    let z = s.size;
    for wall in 0..4u8 {
        if wall == 0 && windows.iter().any(|w| w.center.y - w.half.y < 0.3) {
            continue;
        }
        let len = if wall % 2 == 0 { z.x } else { z.z } - 0.2;
        let f = on_wall(s, wall, 0.5 * (len + 0.2), 0.0);
        b.begin();
        b.cube(&f, vec3f(0.0, 0.126, 0.005), 0.0, vec3f(0.5 * len, 0.006, 0.005), 0.0, Mat::Lamp, radiance, 0);
        b.end();
        let pieces = (len / 2.5).ceil();
        for k in 0..pieces as usize {
            let x = -0.5 * len + (k as f32 + 0.5) * len / pieces;
            b.fitting(&f, vec3f(x, 0.1199, 0.005), vec2f(0.5 * len / pieces, 0.005), radiance, false);
        }
    }
}

/// A desk lamp at `p` of the desk's frame: a weighted foot, two arms, a head (lit or not).
fn desk_lamp(b: &mut Build, f: &Frame, p: Vec3f, on: Option<Vec3f>, r: &mut Rng) {
    let lf = f.then(p, r.range(-0.6, 0.6));
    let white = vec3f(0.72, 0.72, 0.7);
    b.begin();
    b.cyl(&lf, vec3f(0.0, 0.008, 0.0), 0.075, 0.008, Mat::Plastic, white, 0);
    let elbow = vec3f(0.0, 0.36, -0.06);
    let head = vec3f(0.0, 0.42, 0.2);
    b.path(&lf, &[vec3f(0.0, 0.016, 0.0), elbow, head], 0.007, Mat::Chrome, CHROME);
    b.cube(&lf, head + vec3f(0.0, -0.005, 0.02), 0.0, vec3f(0.035, 0.018, 0.07), 0.012, Mat::Plastic, white, 0);
    match on {
        Some(c) => {
            b.cube(&lf, head + vec3f(0.0, -0.0235, 0.02), 0.0, vec3f(0.028, 0.0005, 0.06), 0.0, Mat::Lamp, c, 0);
            b.fitting(&lf, head + vec3f(0.0, -0.0245, 0.02), vec2f(0.028, 0.06), c, false);
        }
        None => {}
    }
    b.end();
}

/// A window of the room's north wall: its middle along the wall, width, sill and head; a kit's or (None) a curtain
/// wall's grid of tall panes in a slim aluminium frame.
fn window(s: &Settings, style: &Style, x: f32, width: f32, sill: f32, head: f32, kit: Option<WindowKit>, i: u32) -> Window {
    let size = s.size;
    let base = RoomWindow { wall: "north".to_string(), along_m: x - 0.5 * size.x, sill_m: sill, width_m: width, height_m: head - sill, ..Default::default() };
    let (rw, depth) = match kit {
        Some(k) => (base.with_kit(k, s.seed.wrapping_add(i * 7919), false), 0.25),
        None => {
            let panes = ((width / 1.4).round() as u32).max(1);
            (RoomWindow { panes_x: panes, panes_y: 1, frame_m: 0.06, depth_m: Some(0.12), frame_color: Some([0.55, 0.56, 0.57]), ..base }, 0.12)
        }
    };
    let half = vec2f(0.5 * width, 0.5 * (head - sill));
    let styled = Styled::new(&rw, half, depth, GLAZING, style.wall, style.floor_tone, sill, size.y - head);
    // its roller blind: as the settings have every window's, or each its own: up, or down to somewhere in its upper
    // half
    let r = Rng::new(s.seed, 500 + i as i32).f();
    let blind = match s.blinds {
        Some(down) if down > 0.0 => head - down.min(1.0) * (head - sill),
        Some(_) => head + 1.0,
        None if r < 0.35 => head + 1.0,
        None => head - (0.15 + 0.4 * (r - 0.35) / 0.65) * (head - sill),
    };
    let fabric = if s.blackout { 0.0 } else { BLIND_PASS };
    Window { center: vec3f(x, 0.5 * (sill + head), 0.0), half, styled, blind, fabric }
}

/// A cluster of desks in two rows back to back about a spine at `c` (its long side along x of `c`): `n` a row, each
/// `w` x `d`, with an L return when `ret` (its width and length); a frame wall along the spine and, for L desks,
/// across between them; the workstations at them, with a desk lamp at each seat (one lit) and white keys when
/// `lamps`.
#[allow(clippy::too_many_arguments)]
fn cluster(b: &mut Build, c: &Frame, n: usize, w: f32, d: f32, legs: Legs, ret: Option<(f32, f32)>, screen: Option<Infill>, seat: Chair, lamps: bool, s: &Settings, r: &mut Rng) {
    let len = n as f32 * w;
    let gap = if screen.is_some() { 0.025 } else { 0.0 };
    let top_col = s.finish.clamped().desk_rgb * r.range(0.97, 1.03);
    let lamp_on = r.f() < 0.5;
    let mut lamped = false;
    for row in [1.0f32, -1.0] {
        for k in 0..n {
            let mut dr = Rng::new(s.seed, r.seed() as i32 & 0xffff);
            let jog = vec3f(dr.range(-0.012, 0.012), 0.0, dr.range(-0.01, 0.01));
            let x = -0.5 * len + (k as f32 + 0.5) * w;
            let turn = if row > 0.0 { 0.0 } else { PI } + dr.range(-0.008, 0.008);
            let df = c.then(vec3f(x, 0.0, row * (0.5 * d + gap)) + jog, turn);
            desk(b, &df, w - if screen.is_some() { 0.04 } else { 0.01 }, d, 0.75, Mat::Laminate, top_col, legs, ret, &mut dr);
            let empty = dr.f() < 0.12;
            workstation(b, &df, w, ret, empty, lamps, seat, &mut dr);
            if ret.is_some() && !empty {
                pedestal(b, &df, vec3f(0.5 * w - 0.32, 0.0, 0.5 * d + 0.35), top_col, &mut dr);
            }
            if lamps {
                // a desk lamp at each seat, one lit
                let on = (lamp_on && !lamped).then(|| s.lamp(9000.0));
                lamped |= on.is_some();
                desk_lamp(b, &df, vec3f(-0.5 * w + 0.18, 0.75, -0.2), on, &mut dr);
            }
        }
    }
    if let Some(inf) = screen {
        let post = 0.028;
        let spine = c.then(vec3f(-0.5 * len - 0.01, 0.0, 0.0), 0.0);
        frame_wall(b, &spine, len + 0.02, 1.16, w, post, true, inf, None, r);
        if let Some((_, rl)) = ret {
            // cross screens between the workstations and at the ends, out to the returns' ends
            for k in 0..=n {
                let x = -0.5 * len + k as f32 * w;
                for row in [1.0f32, -1.0] {
                    let cf = c.then(vec3f(x, 0.0, row * 0.02), if row > 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 });
                    frame_wall(b, &cf, d + rl, 1.16, d + rl, post, true, inf, None, r);
                }
            }
        }
    }
}

/// A meeting table `w` x `d` with chairs round it, at `f` (its long side along x), `room` m free from its middle to
/// either side across it (a chair is pulled out no further than that holds, and left out where none fits); now and
/// then papers, a mug, an open laptop on it.
#[allow(clippy::too_many_arguments)]
fn meeting(b: &mut Build, f: &Frame, w: f32, d: f32, room: f32, legs: Legs, seat: Chair, r: &mut Rng) {
    let col = if legs == Legs::Four(Mat::Chrome, CHROME) { OAK } else { vec3f(0.12, 0.09, 0.07) };
    desk(b, f, w, d, 0.74, Mat::Veneer, col, legs, None, r);
    let per = ((w / 0.75).floor() as usize).max(1);
    for side in [1.0f32, -1.0] {
        for k in 0..per {
            if r.f() < 0.15 {
                continue;
            }
            let x = -0.5 * w + (k as f32 + 0.5) * w / per as f32 + r.range(-0.06, 0.06);
            // a chair reaches about 0.35 m behind its middle
            let pull = r.range(0.15, 0.45).min(room - 0.5 * d - 0.35);
            let cf = f.then(vec3f(x, 0.0, side * (0.5 * d + pull)), if side > 0.0 { PI } else { 0.0 } + r.range(-0.4, 0.4));
            if pull > -0.1 {
                chair(b, &cf, seat, r);
            }
        }
    }
    if r.f() < 0.7 {
        papers(b, f, vec3f(r.range(-0.3, 0.3), 0.74, r.range(-0.15, 0.15)), 3, r);
    }
    if r.f() < 0.6 {
        mug(b, f, vec3f(r.range(-0.6, 0.6), 0.74, r.range(-0.2, 0.2)), r);
    }
    if r.f() < 0.4 {
        b.begin();
        let lf = f.then(vec3f(r.range(-0.5, 0.5), 0.74, r.range(-0.1, 0.1)), r.range(-0.5, 0.5));
        b.cube(&lf, vec3f(0.0, 0.009, 0.0), 0.0, vec3f(0.16, 0.009, 0.11), 0.006, Mat::Steel, vec3f(0.5, 0.5, 0.52), 0);
        b.shell(&lf, vec3f(0.0, 0.12, -0.13), vec3f(0.16, 0.11, 0.004), 0.003, vec2f(0.0, 0.0), -0.25, Mat::MonitorOn, vec3f(0.5, 0.5, 0.52), r.seed());
        b.end();
    }
}

/// A door `w` wide (leaves) against a wall at `f` (its face toward +z), with long bar handles.
fn door(b: &mut Build, f: &Frame, w: f32, leaves: u32, col: Vec3f) {
    b.begin();
    b.span(f, vec3f(-0.5 * w - 0.06, 0.0, 0.0), vec3f(0.5 * w + 0.06, 2.15, 0.025), 0.003, Mat::Paint, vec3f(0.7, 0.69, 0.66), 0);
    b.span(f, vec3f(-0.5 * w, 0.0, 0.0), vec3f(0.5 * w, 2.09, 0.045), 0.003, Mat::Door, col, leaves);
    for k in 0..leaves {
        let x = if leaves < 2 { 0.5 * w - 0.09 } else if k == 0 { -0.07 } else { 0.07 };
        b.cap(f, vec3f(x, 0.9, 0.08), vec3f(x, 1.3, 0.08), 0.012, Mat::Chrome, CHROME);
        for y in [0.95f32, 1.25] {
            b.cap(f, vec3f(x, y, 0.045), vec3f(x, y, 0.08), 0.008, Mat::Chrome, CHROME);
        }
    }
    b.end();
}

/// A whiteboard `w` x `h` with its pen tray, its face toward +z of `f`, its middle at 1.45 m.
fn board(b: &mut Build, f: &Frame, w: f32, h: f32, seed: u32) {
    b.begin();
    b.cube(f, vec3f(0.0, 1.45, 0.008), 0.0, vec3f(0.5 * w, 0.5 * h, 0.008), 0.004, Mat::Whiteboard, vec3f(0.84, 0.85, 0.85), seed);
    b.cube(f, vec3f(0.0, 1.45 - 0.5 * h - 0.01, 0.03), 0.0, vec3f(0.25 * w, 0.006, 0.03), 0.003, Mat::Steel, ALU, 0);
    b.end();
}

/// Frames against each wall, their +z into the room: north, east, south, west, at a place along it.
fn on_wall(s: &Settings, wall: u8, along: f32, out: f32) -> Frame {
    let z = s.size;
    match wall {
        0 => Frame::new(along, out, 0.0),
        1 => Frame::new(z.x - out, along, -FRAC_PI_2),
        2 => Frame::new(along, z.z - out, PI),
        _ => Frame::new(out, along, FRAC_PI_2),
    }
}

/// `n` places spread over lo..hi, each a little off its share's middle by `jitter`.
fn spread(lo: f32, hi: f32, n: usize, jitter: f32, r: &mut Rng) -> impl Iterator<Item = f32> + '_ {
    (0..n).map(move |i| lo + (i as f32 + 0.5) * (hi - lo) / n as f32 + r.range(-jitter, jitter))
}

/// How many of `pitch` fit in `len` (at least one).
fn fit(len: f32, pitch: f32) -> usize {
    ((len / pitch).floor() as usize).max(1)
}

/// The office of `s`: one layout of zones for every kind, from the room's size and the seed. Windows along the north
/// wall (a curtain wall, or a kit's about every 4.3 m); columns or beams between structural bays; along the south
/// wall meeting rooms behind glass over part of its width, or a service strip with its door; storage on the west
/// wall, an open floor's café by the glass; the rest the work field (clusters of desks, one to a bay where they fit,
/// or rows of racks); the ceiling's lights clear of the structure and partitions; plants in free corners.
pub fn build(s: &Settings) -> Scene {
    let (kind, z) = (s.kind, s.size);
    let fin = s.finish.clamped();
    let (tiles, skirting) = match kind {
        Kind::Open => (None, vec3f(0.2, 0.2, 0.21)),
        Kind::Cubicles => (Some(vec2f(0.05, 0.05)), vec3f(0.035, 0.035, 0.037)),
        Kind::Bench => (None, vec3f(0.15, 0.15, 0.15)),
        Kind::Server => (None, vec3f(0.1, 0.1, 0.1)),
    };
    let (wall, ceiling) = (fin.wall_rgb, fin.ceiling_rgb);
    let mut style = Style { floor: fin.floor, floor_tone: fin.floor_rgb, tone2: fin.floor_rgb2, cell: fin.cell, zone: None, tiles, wall, ceiling, skirting };
    let windows: Vec<Window> = match kind {
        Kind::Open | Kind::Server => vec![window(s, &style, 0.5 * z.x, z.x - 0.3, 0.08, z.y - 0.1, None, 0)],
        _ => {
            let (w, sill, head) = if kind == Kind::Cubicles { (2.6, 0.85, 2.3) } else { (3.2, 0.35, 2.55) };
            let n = (z.x / 4.3).round().max(1.0);
            (0..n as u32).map(|i| window(s, &style, (i as f32 + 0.5) * z.x / n, w, sill, head.min(z.y - 0.25), Some(WindowKit::Modern), i)).collect()
        }
    };
    let mut b = Build::default();
    let mut r = Rng::new(s.seed, 1);
    let o = Frame::new(0.0, 0.0, 0.0);
    // the zones: the back's depth and the meeting rooms' run along it (a share of the width from the west, or from
    // the east when negative); the storage strip along the west wall; where the café starts
    let (back, rooms, store, cafe) = match kind {
        Kind::Open => (0.31 * z.z, 0.6, 0.7, 0.48 * z.x),
        Kind::Bench => (0.36 * z.z, -0.27, 0.45, z.x),
        Kind::Cubicles => (1.6, 0.0, 0.65, z.x),
        Kind::Server => (1.6, 0.0, 1.2, z.x),
    };
    let front = z.z - back;
    let (m0, m1) = if rooms >= 0.0 { (0.0, rooms * z.x) } else { (z.x * (1.0 + rooms), z.x) };
    // where the ceiling's lights may not go
    let mut avoid = Vec::new();
    // the structure: a round column in the floor's middle (open floor) or a beam with a grille (bench room) between
    // the bays
    let bays = match kind {
        Kind::Open => (z.x / 6.0).round().max(1.0),
        Kind::Bench => (z.x / 4.8).round().max(1.0),
        _ => 1.0,
    };
    let bay = z.x / bays;
    for k in 1..bays as usize {
        let x = k as f32 * bay;
        b.begin();
        if kind == Kind::Open {
            let cz = 0.5 * front;
            b.cyl(&Frame::new(x, cz, 0.0), vec3f(0.0, 0.5 * z.y, 0.0), 0.38, 0.5 * z.y, Mat::Paint, vec3f(0.62, 0.61, 0.58), 11);
            avoid.push((vec2f(x - 0.4, cz - 0.4), vec2f(x + 0.4, cz + 0.4)));
        } else {
            b.span(&o, vec3f(x - 0.25, z.y - 0.32, 0.0), vec3f(x + 0.25, z.y, z.z), 0.004, Mat::Paint, vec3f(0.78, 0.78, 0.77), 31);
            b.end();
            b.begin();
            b.span(&o, vec3f(x - 0.09, z.y - 0.333, 1.0), vec3f(x + 0.09, z.y - 0.32, 1.0 + 0.45 * z.z), 0.002, Mat::Grille, vec3f(0.08, 0.08, 0.085), 0);
            avoid.push((vec2f(x - 0.25, 0.0), vec2f(x + 0.25, z.z)));
        }
        b.end();
    }
    // the back zone: meeting rooms of about 3.6 m behind glass, a door in each, a table and chairs; or the service
    // strip
    if rooms != 0.0 {
        let n = fit(m1 - m0 + 1.8, 3.6);
        let rw = (m1 - m0) / n as f32;
        let (glass, post, legs, seat) = match kind {
            Kind::Open => (Infill::glass(CLEAR, true, fin.frame_rgb), fin.frame_w, Legs::Four(Mat::Chrome, CHROME), Chair { star: false, back: 0.12, col: fin.shell_rgb }),
            _ => (Infill::glass(vec3f(0.42, 0.44, 0.46), false, fin.frame_rgb), fin.frame_w, Legs::Four(Mat::Steel, BLACK), Chair { star: true, back: 0.3, col: vec3f(0.04, 0.04, 0.045) }),
        };
        for k in 0..n {
            let x0 = m0 + k as f32 * rw;
            let mut rr = Rng::new(s.seed, 40 + k as i32);
            let at = rr.range(0.3, (rw - 1.4).max(0.35));
            frame_wall(&mut b, &Frame::new(x0, front, 0.0), rw, z.y, 1.5, post, k == 0, glass, Some((at, 0.95)), &mut rr);
            avoid.push((vec2f(x0, front - 0.05), vec2f(x0 + rw, front + 0.05)));
            let along = back > rw;
            let len = (if along { back } else { rw } - 1.8).clamp(1.2, 2.4);
            let mf = Frame::new(x0 + 0.5 * rw + rr.range(-0.1, 0.1), front + 0.5 * back + 0.05, if along { FRAC_PI_2 } else { 0.0 } + rr.range(-0.06, 0.06));
            meeting(&mut b, &mf, len, 0.95, 0.5 * if along { rw } else { back } - 0.15, legs, seat, &mut rr);
        }
        // the cross walls, each from the middle of the front's post where they meet (the first room's first, the
        // others' last)
        for k in 0..=n {
            let x = m0 + k as f32 * rw;
            if x > 0.05 && x < z.x - 0.05 {
                let x = x + if k == 0 { 0.5 } else { -0.5 } * post;
                frame_wall(&mut b, &Frame::new(x, front, -FRAC_PI_2), back, z.y, 1.5, post, false, glass, None, &mut Rng::new(s.seed, 50 + k as i32));
                avoid.push((vec2f(x - 0.05, front), vec2f(x + 0.05, z.z)));
            }
        }
    } else {
        let at = 0.81 * z.x;
        if kind == Kind::Cubicles {
            // a bulkhead over the strip carrying slot grilles (flush, so the downlights' light grazing it is not cut)
            // and, nearer the wall, downlights; a breaker box and switches; a red double door
            let by = z.y - 0.35;
            b.begin();
            b.span(&o, vec3f(0.0, by, front), vec3f(z.x, z.y, z.z), 0.004, Mat::Paint, wall * 1.02, 21);
            b.end();
            for x in spread(0.0, z.x, (z.x / 4.0).round().max(1.0) as usize, 0.0, &mut r) {
                b.begin();
                b.span(&Frame::new(x, front + 0.45, 0.0), vec3f(-0.75, by - 0.004, -0.14), vec3f(0.75, by, 0.14), 0.001, Mat::Grille, vec3f(0.78, 0.78, 0.76), 0);
                b.end();
            }
            for x in spread(0.0, z.x, fit(z.x, 1.8), 0.0, &mut r) {
                downlight(&mut b, x, by, front + 1.05, s.lamp(15000.0));
            }
            door(&mut b, &on_wall(s, 2, at, 0.0), 1.53, 2, vec3f(0.3, 0.055, 0.045));
            b.begin();
            let bx = on_wall(s, 1, front + 0.5, 0.0);
            b.cube(&bx, vec3f(0.0, 1.45, 0.05), 0.0, vec3f(0.18, 0.24, 0.05), 0.006, Mat::Melamine, vec3f(0.6, 0.6, 0.58), 0);
            for f in [bx.then(vec3f(0.42, 0.0, 0.0), 0.0), on_wall(s, 2, 0.7 * z.x, 0.0)] {
                b.cube(&f, vec3f(0.0, 1.22, 0.006), 0.0, vec3f(0.04, 0.04, 0.006), 0.004, Mat::Plastic, vec3f(0.8, 0.8, 0.78), 0);
            }
            b.end();
        } else {
            // cooling units against the wall before the door, a grey door
            let n = fit(at - 1.2, 6.0);
            for (i, x) in spread(0.0, at - 1.2, n, 0.3, &mut r).collect::<Vec<_>>().into_iter().enumerate() {
                // kept clear of the west wall and the door; none where it would not fit
                let w = 1.8 + 0.3 * (i % 2) as f32;
                let half = 0.5 * w;
                if at - 0.7 - half >= half + 0.05 {
                    cupboard(&mut b, &on_wall(s, 2, x.clamp(half + 0.05, at - 0.7 - half), 0.45), w, 0.85, 1.95, vec3f(0.72, 0.72, 0.7));
                }
            }
            door(&mut b, &on_wall(s, 2, at, 0.0), 1.0, 1, vec3f(0.5, 0.52, 0.53));
        }
    }
    // storage along the west wall
    match kind {
        Kind::Open => {
            for (k, along) in [1.2f32, 2.15].into_iter().enumerate() {
                cupboard(&mut b, &on_wall(s, 3, along, 0.24), 0.9, 0.45, 2.0, vec3f(0.7, 0.7, 0.68) * (1.0 - 0.03 * k as f32));
            }
            board(&mut b, &on_wall(s, 3, 0.73 * front, 0.0), 1.8, 1.2, s.seed ^ 0x77);
        }
        Kind::Cubicles => {
            for k in 0..fit(0.5 * front, 0.74) {
                let mut rr = Rng::new(s.seed, 30 + k as i32);
                let f = on_wall(s, 3, 1.2 + 0.74 * k as f32 + rr.range(-0.01, 0.01), 0.22 + rr.range(0.0, 0.02)).then(vec3f(0.0, 0.0, 0.0), rr.range(-0.015, 0.015));
                cupboard(&mut b, &f, 0.71, 0.43, 1.07, vec3f(0.66, 0.66, 0.63));
                if rr.f() < 0.5 {
                    papers(&mut b, &f, vec3f(rr.range(-0.2, 0.2), 1.07, 0.0), 4, &mut rr);
                }
            }
        }
        Kind::Bench => {
            // shelving in office.blend's shelving wall's dark grey (its diffuse albedo over his v4 frame, a neutral
            // 0.168: black shelving held the frame's meter down), and timber slats along the south wall up to the
            // meeting room
            shelving(&mut b, &on_wall(s, 3, 0.46 * z.z, 0.2), 0.63 * z.z, (z.y - 0.5).min(2.3), 0.4, vec3f(0.168, 0.168, 0.168), &mut Rng::new(s.seed, 50));
            if m0 > 3.0 {
                b.begin();
                b.span(&o, vec3f(0.6, 0.0, z.z - 0.04), vec3f(m0 - 1.4, z.y, z.z), 0.0, Mat::Slats, vec3f(0.2, 0.12, 0.07), 5);
                b.end();
            }
        }
        Kind::Server => {}
    }
    // the café: tables on chrome frames with shell chairs either side on a wood floor, each its own small turn, as
    // full as Ofis's (his tables stand with their length across the glass, about 2.7 m apart along it and 2.8 m
    // across it); an aisle of 1.2 m along the end wall; none where a column stands (a table, its chairs pulled out,
    // its end as far as its shift and turn take it) or where the café is narrower than a table and its chairs
    if cafe < z.x {
        let (w, d) = (z.x - cafe, front - 0.6);
        style.zone = Some((vec2f(cafe, 0.0), vec2f(z.x, d), Floor::Planks, vec3f(0.42, 0.29, 0.18)));
        let w = w - 1.2;
        let (nx, nz) = if w < 2.0 { (0, 0) } else { (fit(w, 2.7), fit(d, 2.75)) };
        let pitch = w / nx as f32;
        for k in 0..nx * nz {
            let mut rr = Rng::new(s.seed, 60 + k as i32);
            let (cx, cz) = (cafe + ((k % nx) as f32 + 0.5) * pitch, ((k / nx) as f32 + 0.5) * d / nz as f32);
            let reach = vec2f(0.5 * pitch, 1.1);
            if avoid.iter().any(|(a, c)| cx + reach.x > a.x && cx - reach.x < c.x && cz + reach.y > a.y && cz - reach.y < c.y) {
                continue;
            }
            let tf = Frame::new(cx + rr.range(-0.1, 0.1), cz + rr.range(-0.15, 0.15), FRAC_PI_2 + rr.range(-0.1, 0.1));
            meeting(&mut b, &tf, 1.8, 0.8, 0.5 * pitch - 0.05, Legs::Four(Mat::Chrome, CHROME), Chair { star: false, back: 0.12, col: fin.shell_rgb }, &mut rr);
        }
    }
    // the work field: the strip in front of the back zone, or beside meeting rooms that take under half the width
    // (to just past their front)
    let beside = rooms != 0.0 && rooms.abs() < 0.5;
    let (mut x0, mut x1) = (store, cafe);
    if beside {
        (x0, x1) = if rooms > 0.0 { (x0.max(m1), x1) } else { (x0, x1.min(m0)) };
    }
    let (z0, z1) = (1.2, if beside { front + 0.5 } else if rooms != 0.0 { front - 1.5 } else { front - 1.0 });
    if kind == Kind::Server {
        // rows of racks; the lamps over their aisles; a console by the glass
        let lo = vec2f(x0 + r.range(0.0, 0.6), 1.6 + r.range(0.0, 0.3));
        // battens hang at the height a tile ceiling would have (2.7 m) from the open ceiling's slab; flush panels lie
        // in its plane, clear of the beams and the ducts
        let battens = s.lights.clamped().fitting == Fitting::Battens;
        let hang = if battens { HUNG.min(z.y) } else { z.y };
        let aisles = racks(&mut b, s, lo, vec2f(z.x - x0 - r.range(0.0, 0.6), front), &mut r);
        let (beams, ducts) = open_ceiling_plan(s, &aisles, lo.x);
        let flush: Vec<(Vec2f, Vec2f)> = if battens { Vec::new() } else { beams.iter().chain(&ducts).map(|(a, c)| (vec2f(a.x, a.z), vec2f(c.x, c.z))).collect() };
        for &(a, e) in &aisles {
            ceiling_lights(&mut b, s, vec2f(lo.x, a), vec2f(z.x - lo.x, e), hang, &flush, None, &mut r);
        }
        open_ceiling(&mut b, s, &beams, &ducts);
        let mut rr = Rng::new(s.seed, 90);
        let df = on_wall(s, 1, 0.9 + rr.range(0.0, 0.2), 0.45);
        desk(&mut b, &df, 1.2, 0.7, 0.75, Mat::Laminate, s.finish.clamped().desk_rgb, Legs::Four(Mat::Steel, WHITE_STEEL), None, &mut rr);
        workstation(&mut b, &df, 1.2, None, false, false, TASK, &mut rr);
    } else {
        // clusters: (desks a row, width, depth, legs, return, screen, chair, desk lamps and pendants, pitch across
        // and along)
        let (n, w, d, legs, ret, screen, seat, lamps, pitch) = match kind {
            Kind::Open => (2, 1.6, 0.8, Legs::Four(Mat::Steel, WHITE_STEEL), None, Some(Infill::screen(vec3f(0.2, 0.235, 0.285), 1.16)), TASK, false, vec2f(5.0, 4.5)),
            Kind::Cubicles => (3, 1.96, 0.7, Legs::Panel, Some((0.6, 0.95)), Some(Infill::screen(vec3f(0.55, 0.16, 0.05), 0.94)), TASK, false, vec2f(6.6, 5.5)),
            _ => (2, 1.25, 0.8, Legs::Panel, None, None, Chair { star: true, back: 0.3, col: vec3f(0.4, 0.4, 0.39) }, true, vec2f(5.0, 4.5)),
        };
        // as many desks a row as the field's width holds
        let mut n = n.min(((x1 - x0 - 0.6) / w).floor().max(1.0) as usize);
        let half = 0.5 * n as f32 * w + 0.3;
        let mut xs: Vec<f32> = (0..bays as usize).map(|k| (k as f32 + 0.5) * bay).filter(|&x| bays > 1.0 && x - half >= x0 && x + half <= x1).collect();
        if xs.is_empty() {
            // no bay holds one: spread them over the widest stretch of the field clear of the columns, as many desks
            // a row as it holds
            let (mut a, mut e) = (x0, x1);
            if kind == Kind::Open {
                let cuts: Vec<f32> = (1..bays as usize).map(|k| k as f32 * bay).filter(|&c| c > x0 && c < x1).collect();
                let ends = std::iter::once(x0 - 0.45).chain(cuts.iter().copied()).chain(std::iter::once(x1 + 0.45));
                let gaps: Vec<(f32, f32)> = ends.clone().zip(ends.skip(1)).map(|(l, h)| (l + 0.45, h - 0.45)).collect();
                (a, e) = gaps.into_iter().fold((x0, x0), |b, g| if g.1 - g.0 > b.1 - b.0 { g } else { b });
            }
            n = n.min(((e - a - 0.6) / w).floor().max(1.0) as usize);
            xs = spread(a, e, fit(e - a, pitch.x), 0.0, &mut r).collect();
        }
        let zs: Vec<f32> = spread(z0, z1, fit(z1 - z0, pitch.y), 0.0, &mut r).collect();
        for (k, (x, cz)) in zs.iter().flat_map(|&cz| xs.iter().map(move |&x| (x, cz))).enumerate() {
            let mut rr = Rng::new(s.seed, 70 + k as i32);
            let cf = Frame::new(x + rr.range(-0.1, 0.1), cz + rr.range(-0.1, 0.1), rr.range(-0.03, 0.03));
            cluster(&mut b, &cf, n, w, d, legs, ret, screen, seat, lamps, s, &mut rr);
            if lamps {
                // linear pendants on rods over the bench, their diffusers at 1,500 cd/m2 (about 500 lm a metre). In
                // office.blend's scene his two pendants are slabs whose undersides are a diffuser on one and dark on
                // the other; under the lit one it gives 28-30 % of the desk tops' light (Cycles' light groups at his
                // cameras v1 and v2), his daylight the rest. At 6,000 cd/m2 ours gave 62-67 %, the desk tops at
                // twice his against the frame and clipped under the near row: a quarter of it gives his share
                for side in [-0.3f32, 0.3] {
                    pendant(&mut b, &Frame::new(cf.o.x, cf.o.z + side, 0.0), n as f32 * w - 0.6, 1.95, z.y, s.lamp(1500.0));
                }
            }
        }
        let tiled = (kind == Kind::Cubicles).then_some(style.tiles).flatten();
        ceiling_lights(&mut b, s, vec2f(0.0, 0.0), vec2f(z.x, if tiled.is_some() { front } else { z.z }), z.y, &avoid, tiled, &mut Rng::new(s.seed, 3));
    }
    // plants in free corners: by the glass in the east, at the meeting rooms' open end, and the far corner
    let plants = match kind {
        Kind::Open | Kind::Bench => 3,
        Kind::Cubicles => 1,
        Kind::Server => 0,
    };
    let corner = if rooms > 0.0 { vec2f(m1 + 0.5, front - 0.4) } else { vec2f(m0 - 0.6, front - 0.4) };
    let far = if rooms > 0.0 { vec2f(z.x - 0.7, front - 1.0) } else { vec2f(0.7, z.z - 1.1) };
    for (k, p) in [vec2f(z.x - 0.6, 0.6), corner, far].into_iter().take(plants).enumerate() {
        let mut rr = Rng::new(s.seed, 80 + k as i32);
        let h = rr.range(1.0, 1.5);
        plant(&mut b, &Frame::new(p.x, p.y, rr.range(0.0, 6.0)), h, &mut rr);
    }
    led_strip(&mut b, s, &windows);
    let mut scene = Scene::new(z, style, windows, b.panels, b.prims, b.things);
    let rk = s.racks.clamped();
    scene.racks = super::Racks { nits: rk.nits * s.per_nit, ..rk };
    scene
}

/// Rows of racks over lo..hi (x, z) running along x, as many as the depth holds, in pairs: fronts facing across a
/// cold aisle, backs across a hot one, each row in its make's coat with trays on rods over it; a row longer than 9 m
/// is broken by a cross aisle. The aisles between the rows (z ranges).
fn racks(b: &mut Build, s: &Settings, lo: Vec2f, hi: Vec2f, r: &mut Rng) -> Vec<(f32, f32)> {
    let mut segs = vec![(lo.x, hi.x)];
    if hi.x - lo.x > 9.0 {
        let c = lo.x + (hi.x - lo.x) * r.range(0.35, 0.65);
        segs = vec![(lo.x, c - 0.6), (c + 0.6, hi.x)];
    }
    let depth = r.pick(&[1.07f32, 1.2]);
    let (cold, hot) = (r.range(1.2, 1.6), r.range(0.9, 1.2));
    let rk = s.racks.clamped();
    let unit = rk.nits * s.per_nit;
    let (mut zz, mut k, mut aisles) = (lo.y, 0, Vec::new());
    while zz + depth <= hi.y {
        // a row: its fronts toward +z on even rows (the cold aisle after it), its make's coat, the trays over it
        let mut rr = Rng::new(s.seed, 200 + k);
        let south = k % 2 == 0;
        let coat = if rr.f() < rk.rows2 { rk.coat2 } else { rk.coat };
        for &(a, e) in &segs {
            rack_row(b, s, a, e, zz, depth, south, coat, unit, &mut rr);
            b.begin();
            let f = Frame::new(0.5 * (a + e), zz + 0.5 * depth, 0.0);
            let tray = if rr.f() < 0.5 { vec3f(0.6, 0.45, 0.06) } else { vec3f(0.5, 0.5, 0.5) };
            b.span(&f, vec3f(-0.5 * (e - a), 2.36, -0.15), vec3f(0.5 * (e - a), 2.365, 0.15), 0.0, Mat::Steel, tray, 0);
            for sz in [-0.15f32, 0.15] {
                b.span(&f, vec3f(-0.5 * (e - a), 2.365, sz - 0.002), vec3f(0.5 * (e - a), 2.42, sz + 0.002), 0.0, Mat::Steel, tray, 0);
            }
            let n = ((e - a) / 1.5).ceil() as usize;
            for i in 0..=n {
                let x = -0.5 * (e - a) + (e - a) * i as f32 / n as f32;
                b.cap(&f, vec3f(x, 2.36, 0.0), vec3f(x, s.size.y, 0.0), 0.004, Mat::Steel, ALU);
            }
            b.end();
        }
        zz += depth;
        let gap = if south { cold } else { hot };
        if zz + gap < hi.y + 0.6 {
            aisles.push((zz, zz + gap));
        }
        zz += gap;
        k += 1;
    }
    aisles
}

/// A row of racks from `a` to `e` along x, its back at z `zb`, `depth` deep, fronts toward +z (`south`) or -z: 0.6 m
/// racks of 42 units (some 47), now and then a 0.8 m network rack or a gap, each a few millimetres out of line, mostly
/// in the row's `coat` (now and then one in the other, `Racks::odd`) and its door make (now and then another), a
/// front door ajar now and then, cable bundles dropping from the tray into some. Each face of the row gives its
/// lights' light as lamps in front of it, a piece of at most 3.6 m each, `unit` a light's radiance per cd/m² of its
/// face.
#[allow(clippy::too_many_arguments)]
fn rack_row(b: &mut Build, s: &Settings, a: f32, e: f32, zb: f32, depth: f32, south: bool, coat: Vec3f, unit: f32, r: &mut Rng) {
    let yaw = if south { 0.0 } else { PI };
    let rk = s.racks.clamped();
    let other = if coat == rk.coat { rk.coat2 } else { rk.coat };
    // the row's door make (server.rs MAKES: round holes, fine hexagons, glass), held in a rack seed's low bits
    let main = (r.f() < 0.3) as u32;
    // each rack: its middle along x, width, height, seed (its make and whether its front door is ajar)
    let mut racks = Vec::new();
    let mut x = a;
    while x + 0.6 <= e + 1.0e-3 {
        let w = if r.f() < 0.1 && x + 0.8 <= e { 0.8 } else { 0.6 };
        if r.f() >= 0.04 {
            let make = if r.f() < 0.15 { (main + 1 + (r.f() < 0.5) as u32) % 3 } else { main };
            let ajar = if r.f() < 0.05 { super::server::AJAR } else { 0 };
            racks.push((x + 0.5 * w, w, if r.f() < 0.15 { 2.2 } else { 2.0 }, (r.seed() & !15) | make | ajar));
        }
        x += w;
    }
    for &(cx, w, h, seed) in &racks {
        let col = if r.f() >= rk.odd { coat } else { other };
        let f = Frame::new(cx, zb + 0.5 * depth + r.range(-0.004, 0.004), yaw + r.range(-0.003, 0.003));
        b.begin();
        b.cube(&f, vec3f(0.0, 0.5 * h, 0.0), 0.0, vec3f(0.5 * w - 0.001, 0.5 * h, 0.5 * depth), 0.002, Mat::Rack, col, seed);
        // cable bundles from the tray down into its top
        for _ in 0..(r.f() * 2.6) as usize {
            let (bx, bz) = (r.range(-0.2, 0.2) * w, r.range(-0.12, 0.12));
            b.cap(&f, vec3f(bx, h - 0.01, bz), vec3f(bx, 2.36, bz), r.range(0.008, 0.016), Mat::Plastic, super::server::bundle(r.f()));
        }
        b.end();
        if seed & super::server::AJAR != 0 {
            // the front door's leaf open on its hinge (0.3-1.1 rad), its outer face toward the aisle
            let left = super::server::hinge_left(seed);
            let (side, turn) = if left { (-1.0, -r.range(0.3, 1.1)) } else { (1.0, r.range(0.3, 1.1)) };
            let lw = w - 0.01;
            let c = vec3f(side * (0.5 * w - 0.004), 0.0, 0.5 * depth + 0.014) + rot(turn, vec3f(-side * 0.5 * lw, 0.0, 0.0));
            b.begin();
            b.cube(&f, vec3f(c.x, 0.5 * h + 0.004, c.z), turn, vec3f(0.5 * lw, 0.5 * h - 0.012, 0.01), 0.002, Mat::Rack, col, seed | super::server::LEAF);
            b.end();
        }
    }
    // racks side by side stand as one block: a dark core through each run of them, seen only in the joints, so the
    // joints let through no light (a beam's soft edge, half covered by each of two racks, would pass a quarter)
    let mut k = 0;
    while k < racks.len() {
        let mut j = k;
        while j + 1 < racks.len() && racks[j + 1].0 - 0.5 * racks[j + 1].1 - (racks[j].0 + 0.5 * racks[j].1) < 0.01 {
            j += 1;
        }
        let (x0, x1) = (racks[k].0 - 0.5 * racks[k].1 + 0.02, racks[j].0 + 0.5 * racks[j].1 - 0.02);
        b.begin();
        b.span(&Frame::new(0.0, zb, 0.0), vec3f(x0, 0.01, 0.02), vec3f(x1, 1.98, depth - 0.02), 0.0, Mat::Steel, BLACK, 0);
        b.end();
        k = j + 1;
    }
    // the faces' light: per face, pieces of at most 3.6 m, each the summed light of the racks standing in it, from
    // the floor of their lights to the top of a 42-unit rack, 3 mm in front of the faces (out of line by up to 5 mm)
    let pieces = ((e - a) / 3.6).ceil().max(1.0);
    let len = (e - a) / pieces;
    for side in 0..2u32 {
        let out = if (side == 0) == south { 1.0 } else { -1.0 };
        let f = Frame::new(0.0, zb + 0.5 * depth + out * (0.5 * depth + 0.008), if out > 0.0 { 0.0 } else { PI });
        for k in 0..pieces as usize {
            let (p0, p1) = (a + k as f32 * len, a + (k + 1) as f32 * len);
            let mut power = Vec3f::default();
            for &(_, w, h, seed) in racks.iter().filter(|q| q.0 >= p0 && q.0 < p1) {
                power += super::server::face_power(&rk, seed, w - 0.002, h, side);
            }
            let (y0, y1) = (0.15, 1.94);
            let radiance = power * (unit / (len * (y1 - y0)));
            let cx = if out > 0.0 { 0.5 * (p0 + p1) } else { -0.5 * (p0 + p1) };
            b.fitting(&f, vec3f(cx, 0.5 * (y0 + y1), 0.0), vec2f(0.5 * len, 0.5 * (y1 - y0)), radiance, true);
            b.panels.last_mut().unwrap().beam = super::server::BEAM;
        }
    }
}
