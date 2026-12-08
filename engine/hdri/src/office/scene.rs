//! The office's shape: the shell, the windows in it, and the furniture as exact primitives in a floor grid.
//!
//! - The shell is a box of six planes round the camera (floor, ceiling, four walls), cast exactly.
//! - The windows are the room engine's styled windows (room_window.rs `Styled`, a kit's frames, reveals and glass at
//!   depth) set into the north wall: a ray that meets the wall inside one's outline is handed to its own trace, in
//!   its own frame (u along the wall, v up, w out through the wall).
//! - The ceiling's LED panels lie flush in its plane.
//! - Furniture is primitives (`Prim`): rounded boxes, vertical cylinders, capsules and bent shells (a chair's seat
//!   and back), each placed and turned about the vertical. A piece of furniture is a `Thing`, its primitives and
//!   their bounding box. The things stand in a grid of 0.5 m cells over the floor: a ray walks the cells it crosses
//!   (DDA, only through the layer the furniture fills), tests the things listed there (their boxes first) and stops
//!   in the cell its nearest hit lies in. Flat faces are hit in closed form; a rounded edge, a cylinder and a capsule
//!   too; only a shell is marched, inside its own box.
//! - Each cell also lists the things within MARGIN of it, so the distance field at a point is exact up to MARGIN from
//!   that cell's list alone: the occlusion reads it. The area lights' shadows read the same lists: each primitive
//!   near the way to a light is seen as its silhouette in closed form, and a few beams to points of the light cross
//!   it (`Scene::seen`).
//! - A ray that passes within a texel's footprint of a primitive it misses, or hits one within a footprint of its
//!   edge, says so (`Hit::edge`): the texel then takes four more rays.
use makepad_draw::*;
use std::cell::RefCell;

use super::material::{pane_pass, Mat};
use crate::patterns::smooth;
use crate::room_window::{Met, Styled};

/// How far beyond a cell its distance list reaches (m): a cell's field is exact up to this.
pub const MARGIN: f32 = 0.5;
/// How far beyond a cell its shadow list reaches (m): the beams to a light are looked for among the things within
/// this of the cells their middle crosses. A beam can pass further out than this where it nears a wide light: to a
/// window past a thing near the glass, or to a panel past a thing within a few tenths of a metre of the ceiling
/// (nothing in stage 0 stands that high).
const SHADE_GROW: f32 = 0.25;
/// The floor grid's cell (m).
const CELL: f32 = 0.25;

/// A primitive's shape in its own frame (its middle at the origin, turned by its yaw; a capsule's ends are in the
/// room's frame).
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// A box of half sizes `h`, its edges rounded by `r`.
    Box { h: Vec3f, r: f32 },
    /// A vertical cylinder, radius `r`, half height `h`.
    Cyl { r: f32, h: f32 },
    /// A capsule round the segment `a`..`b`, radius `r`.
    Cap { a: Vec3f, b: Vec3f, r: f32 },
    /// A rounded box bent along x (`bend.x` lifts y by x², `bend.y` pushes z by x²) and tilted about x by the angle
    /// whose cosine and sine are `tilt`: a chair's dished seat and its wrapped back.
    Shell { h: Vec3f, r: f32, bend: Vec2f, tilt: Vec2f },
}

/// One primitive: where its middle is, its yaw (cosine, sine), its shape, its material and that material's colour
/// and seed.
#[derive(Clone, Copy, Debug)]
pub struct Prim {
    pub c: Vec3f,
    pub yaw: Vec2f,
    pub shape: Shape,
    pub mat: Mat,
    pub color: Vec3f,
    pub seed: u32,
}

/// A piece of furniture: its primitives `first..first + count` and their bounding box.
#[derive(Clone, Copy, Debug)]
pub struct Thing {
    pub lo: Vec3f,
    pub hi: Vec3f,
    pub first: u32,
    pub count: u32,
}

/// A window in the north wall: its middle on the wall's room face, its half sizes, its styled shape.
#[derive(Clone, Debug)]
pub struct Window {
    pub center: Vec3f,
    pub half: Vec2f,
    pub(crate) styled: Styled,
    /// The bottom of its roller blind (m over the floor; at the head or over it when the blind is up).
    pub blind: f32,
    /// What its blind's fabric lets through: `BLIND_PASS`, or 0 for a blackout blind.
    pub fabric: f32,
}

/// Which of the things on the way a visibility counts (`Scene::seen`): all of them; those nearer the point than
/// `SPLIT` and the tall ones (`TALL`) wherever they stand (a window's shadows the texel walks itself); or the low ones
/// past the split (those the far grid holds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    All,
    Within,
    Beyond,
}

/// Where a window's shadow passes from the things near the point to those past it (m along the way): wholly the
/// near's before the first, the far's after the second, shared between as powers of what each thing lets by on the
/// mean over the beams (`Prim::shade_beams`), so the two parts multiply to the whole. A window is a metre and more across, so what stands past the split shades the point over a
/// penumbra wider than the far grid's step; the band is wider than a corner of the grid lies from a point.
pub const SPLIT: (f32, f32) = (1.0, 2.0);

/// From how high a thing's top is counted at any depth (m): a shelf, a rack row, a partition or a column cuts a slit
/// or an edge in a window's light that a step of the far grid would move, so the point's beams walk to it; what is
/// lower (desks, chairs, the things on them) shades softly from afar.
pub const TALL: f32 = 1.5;

/// What a roller blind's fabric lets through.
pub const BLIND_PASS: f32 = 0.12;

impl Window {
    /// Whether height `y` of its glass lies behind a blackout blind (drawn down past it, passing nothing).
    pub fn blacked(&self, y: f32) -> bool {
        self.fabric == 0.0 && y > self.blind
    }

    /// What the window passes at height `y` of its glass, `g` the glass amount: each amount 12 %, the blind's
    /// fabric where it is down.
    pub fn pass_at(&self, y: f32, g: f32) -> f32 {
        (1.0 - 0.12 * g) * if y > self.blind { self.fabric } else { 1.0 }
    }
}

/// A light's face, looking down: its middle, half sizes (along `u` and across it) and radiance. A flush one (an LED
/// panel, a troffer) lies in the ceiling's plane, square to the room, and is met there; another is the underside of a
/// fitting's primitive (`Mat::Lamp`: a downlight, a pendant, a desk lamp's head) and is met as that primitive, turned
/// as it is.
#[derive(Clone, Copy, Debug)]
pub struct Panel {
    pub center: Vec3f,
    pub half: Vec2f,
    /// Its long side's direction in the floor's plane (x, z).
    pub u: Vec2f,
    /// The way it faces: down, or into the room (an LED strip on a wall).
    pub normal: Vec3f,
    pub radiance: Vec3f,
    pub flush: bool,
    /// A louvre troffer's face (three tubes behind cross blades) rather than a flat diffuser.
    pub troffer: bool,
    /// How its light leaves the face: 0 evenly, as a diffuser's (Lambert's); `m` (even) as the cosine's m-th power
    /// of the angle from its normal, with the same power (a rack face's status lights, each aimed out through the
    /// hole in front of it).
    pub beam: u32,
}

/// What a floor or a ceiling is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Floor {
    Carpet,
    /// Glossy 600 mm ceramic tiles, dark joints.
    Tile,
    /// Lacquered planks.
    Planks,
    /// Ground and sealed concrete.
    Concrete,
    /// Tiles of two tones laid as a checker (`Style::tone2`, `Style::cell`).
    Checker,
    /// A raised access floor's 600 mm laminate tiles, glossy: a blurred mirror of the lights (a server room's).
    Raised,
}

/// The shell's finishes: the floor (and a zone of another floor, lo..hi in x and z), the ceiling (painted plaster, or
/// 600 mm mineral tiles in a T-bar grid whose lines fall on `tiles` + 0.6 k), the walls' paint and the skirting's.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub floor: Floor,
    pub floor_tone: Vec3f,
    /// A checker's second tone and its square (m).
    pub tone2: Vec3f,
    pub cell: f32,
    pub zone: Option<(Vec2f, Vec2f, Floor, Vec3f)>,
    pub tiles: Option<Vec2f>,
    pub wall: Vec3f,
    /// A plaster ceiling's paint (a tile ceiling's tiles are their own).
    pub ceiling: Vec3f,
    pub skirting: Vec3f,
}

/// What a ray meets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Prim(u32),
    Floor,
    Ceiling,
    /// 0 north, 1 east, 2 south, 3 west.
    Wall(u8),
    /// A window's glass (how much glass) or its open hole: the outside shows through.
    Pane(u8, f32),
    /// A window's frame, bars, reveal or surround, painted this albedo.
    Frame(u8, Vec3f),
    Panel(u16),
}

/// Where a ray meets the office: how far, the point, the normal (toward the ray), what, and whether it lies within a
/// footprint of an edge.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f32,
    pub p: Vec3f,
    pub n: Vec3f,
    pub what: What,
    pub edge: bool,
}

struct Lists {
    start: Vec<u32>,
    items: Vec<u32>,
}

/// A box as the beams' cull reads it: its middle, its half sizes, and the radius of a ball round it (a little over
/// its half diagonal).
#[derive(Clone, Copy)]
struct Ball {
    c: Vec3f,
    h: Vec3f,
    r: f32,
}

impl Ball {
    fn of(lo: Vec3f, hi: Vec3f) -> Ball {
        Ball { c: (lo + hi) * 0.5, h: (hi - lo) * 0.5, r: ((hi - lo) * 0.5).length() * 1.05 + 1.0e-3 }
    }
}

thread_local! {
    /// Per thread, kept from call to call (grown to the things once): the walk's mark on each thing it has looked at,
    /// and the mark of the current walk, so a thing listed in several cells is looked at once.
    static MARKS: RefCell<(u32, Vec<u32>)> = const { RefCell::new((0, Vec::new())) };
}

pub struct Scene {
    pub size: Vec3f,
    pub prims: Vec<Prim>,
    /// Each primitive's box in the room's frame, as a ball for the beams' cull, and its silhouette's half axes.
    boxes: Vec<(Vec3f, Vec3f)>,
    balls: Vec<Ball>,
    axes: Vec<[Vec3f; 3]>,
    /// Each thing's box as a ball.
    thing_balls: Vec<Ball>,
    pub things: Vec<Thing>,
    pub windows: Vec<Window>,
    pub panels: Vec<Panel>,
    /// The top of the furniture layer (m): rays above it skip the grid.
    pub top: f32,
    nx: usize,
    nz: usize,
    cast_lists: Lists,
    near_lists: Lists,
    shade_lists: Lists,
    /// Each cell's top in its cast and its shadow list: the highest point of the things in it (0 for none).
    cast_tops: Vec<f32>,
    shade_tops: Vec<f32>,
    pub style: Style,
    /// The server racks' lights, their `nits` in the map's units (set by the builder of a server room).
    pub racks: super::Racks,
}

fn sgn(x: f32) -> f32 {
    if x < 0.0 { -1.0 } else { 1.0 }
}

fn vmax(a: Vec3f, b: Vec3f) -> Vec3f {
    vec3f(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z))
}

fn vmin(a: Vec3f, b: Vec3f) -> Vec3f {
    vec3f(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z))
}

/// A ray's way through the box lo..hi: (entry, exit, the entry face's axis). Entry > exit: it misses.
fn slab(o: Vec3f, d: Vec3f, lo: Vec3f, hi: Vec3f) -> (f32, f32, usize) {
    let (mut t0, mut t1, mut axis) = (f32::NEG_INFINITY, f32::INFINITY, 0);
    for (k, (oc, dc, l, h)) in [(o.x, d.x, lo.x, hi.x), (o.y, d.y, lo.y, hi.y), (o.z, d.z, lo.z, hi.z)].into_iter().enumerate() {
        let inv = 1.0 / if dc.abs() < 1.0e-12 { 1.0e-12f32.copysign(dc) } else { dc };
        let (a, b) = ((l - oc) * inv, (h - oc) * inv);
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        if a > t0 {
            t0 = a;
            axis = k;
        }
        t1 = t1.min(b);
    }
    (t0, t1, axis)
}

fn comp(v: Vec3f, k: usize) -> f32 {
    match k {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

fn unit(k: usize, s: f32) -> Vec3f {
    match k {
        0 => vec3f(s, 0.0, 0.0),
        1 => vec3f(0.0, s, 0.0),
        _ => vec3f(0.0, 0.0, s),
    }
}

pub fn sd_rbox(p: Vec3f, h: Vec3f, r: f32) -> f32 {
    let q = vec3f(p.x.abs() - h.x + r, p.y.abs() - h.y + r, p.z.abs() - h.z + r);
    vmax(q, Vec3f::default()).length() + q.x.max(q.y).max(q.z).min(0.0) - r
}

/// The outward normal of a rounded box at a point on (or near) it.
fn rbox_normal(p: Vec3f, h: Vec3f, r: f32) -> Vec3f {
    let q = vec3f(p.x.abs() - h.x + r, p.y.abs() - h.y + r, p.z.abs() - h.z + r);
    let m = vmax(q, Vec3f::default());
    if m.length() > 1.0e-7 {
        vec3f(sgn(p.x) * m.x, sgn(p.y) * m.y, sgn(p.z) * m.z).normalize()
    } else if q.x >= q.y && q.x >= q.z {
        vec3f(sgn(p.x), 0.0, 0.0)
    } else if q.y >= q.z {
        vec3f(0.0, sgn(p.y), 0.0)
    } else {
        vec3f(0.0, 0.0, sgn(p.z))
    }
}

fn sd_cyl(p: Vec3f, r: f32, h: f32) -> f32 {
    let (dx, dy) = ((p.x * p.x + p.z * p.z).sqrt() - r, p.y.abs() - h);
    dx.max(dy).min(0.0) + (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt()
}

fn sd_cap(p: Vec3f, a: Vec3f, b: Vec3f, r: f32) -> f32 {
    let (pa, ba) = (p - a, b - a);
    let k = (pa.dot(ba) / ba.dot(ba).max(1.0e-12)).clamp(0.0, 1.0);
    (pa - ba * k).length() - r
}

/// The shell's distance in its tilted frame: the box bent, scaled down by the bend's steepest slope so the field
/// stays a bound.
fn sd_shell(p: Vec3f, h: Vec3f, r: f32, bend: Vec2f) -> f32 {
    let x2 = p.x * p.x;
    let q = vec3f(p.x, p.y - bend.x * x2, p.z - bend.y * x2);
    let slope = 2.0 * bend.x.abs().max(bend.y.abs()) * h.x;
    sd_rbox(q, h, r) / (1.0 + slope * slope).sqrt()
}

impl Prim {
    pub fn to_local(&self, v: Vec3f) -> Vec3f {
        vec3f(self.yaw.x * v.x - self.yaw.y * v.z, v.y, self.yaw.y * v.x + self.yaw.x * v.z)
    }

    pub fn to_world(&self, v: Vec3f) -> Vec3f {
        vec3f(self.yaw.x * v.x + self.yaw.y * v.z, v.y, -self.yaw.y * v.x + self.yaw.x * v.z)
    }

    /// A shell's frame from its yawed one (and back): turned about x by its tilt.
    fn untilt(v: Vec3f, tilt: Vec2f) -> Vec3f {
        vec3f(v.x, tilt.x * v.y + tilt.y * v.z, -tilt.y * v.y + tilt.x * v.z)
    }

    fn retilt(v: Vec3f, tilt: Vec2f) -> Vec3f {
        vec3f(v.x, tilt.x * v.y - tilt.y * v.z, tilt.y * v.y + tilt.x * v.z)
    }

    /// The point `p` (room frame) in the primitive's own frame (a shell's tilted one).
    pub fn local_point(&self, p: Vec3f) -> Vec3f {
        match self.shape {
            Shape::Shell { tilt, .. } => Self::untilt(self.to_local(p - self.c), tilt),
            Shape::Cap { .. } => p - self.c,
            _ => self.to_local(p - self.c),
        }
    }

    /// A direction in the primitive's own frame.
    pub fn local_dir(&self, d: Vec3f) -> Vec3f {
        match self.shape {
            Shape::Shell { tilt, .. } => Self::untilt(self.to_local(d), tilt),
            Shape::Cap { .. } => d,
            _ => self.to_local(d),
        }
    }

    pub fn world_dir(&self, d: Vec3f) -> Vec3f {
        match self.shape {
            Shape::Shell { tilt, .. } => self.to_world(Self::retilt(d, tilt)),
            Shape::Cap { .. } => d,
            _ => self.to_world(d),
        }
    }

    /// How much of the light a beam meeting it loses: glass passes its tint (a clear pane about 85 %), the rest
    /// nothing.
    pub fn opacity(&self) -> f32 {
        if self.mat == Mat::Glass { 1.0 - 0.3 * (self.color.x + self.color.y + self.color.z) } else { 1.0 }
    }

    /// Where a ray from `o` along `d` leaves the primitive's box (a pane's far face).
    pub fn exit(&self, o: Vec3f, d: Vec3f) -> f32 {
        let e = self.half();
        slab(self.local_point(o), self.local_dir(d), -e, e).1
    }

    /// Its half sizes in its own frame (a shell's with its bend).
    pub fn half(&self) -> Vec3f {
        match self.shape {
            Shape::Box { h, .. } => h,
            Shape::Cyl { r, h } => vec3f(r, h, r),
            Shape::Cap { a, b, r } => (vmax(a, b) - vmin(a, b)) * 0.5 + r,
            Shape::Shell { h, bend, .. } => {
                let x2 = h.x * h.x;
                vec3f(h.x, h.y + bend.x.abs() * x2, h.z + bend.y.abs() * x2)
            }
        }
    }

    /// Its box in the room's frame.
    pub fn bounds(&self) -> (Vec3f, Vec3f) {
        match self.shape {
            Shape::Cap { a, b, r } => (vmin(a, b) - r, vmax(a, b) + r),
            Shape::Shell { .. } => {
                let e = self.half().length();
                (self.c - e, self.c + e)
            }
            _ => {
                let h = self.half();
                let (c, s) = (self.yaw.x.abs(), self.yaw.y.abs());
                let e = vec3f(c * h.x + s * h.z, h.y, s * h.x + c * h.z);
                (self.c - e, self.c + e)
            }
        }
    }

    pub fn sdf(&self, p: Vec3f) -> f32 {
        match self.shape {
            Shape::Box { h, r } => sd_rbox(self.to_local(p - self.c), h, r),
            Shape::Cyl { r, h } => sd_cyl(self.to_local(p - self.c), r, h),
            Shape::Cap { a, b, r } => sd_cap(p, a, b, r),
            Shape::Shell { h, r, bend, tilt } => sd_shell(Self::untilt(self.to_local(p - self.c), tilt), h, r, bend),
        }
    }

    /// Where a ray from `o` along `d` first meets it within tmin..tmax: (t, normal in the room's frame, on an edge),
    /// or None; and whether it passes within `foot(t) = widen * t` of it (an edge of the texel's).
    fn hit(&self, o: Vec3f, d: Vec3f, tmin: f32, tmax: f32, widen: f32) -> (Option<(f32, Vec3f, bool)>, bool) {
        let (ol, dl) = (self.local_point(o), self.local_dir(d));
        match self.shape {
            Shape::Box { h, r } => {
                let (t0, t1, axis) = slab(ol, dl, -h, h);
                if t0 > t1 || t1 < tmin || t0 > tmax {
                    let (a0, a1, _) = slab(ol, dl, -h - widen * t0.max(tmin).max(0.0), h + widen * t0.max(tmin).max(0.0));
                    return (None, a0 <= a1 && a1 >= tmin && a0 <= tmax);
                }
                let foot = widen * t0.max(tmin);
                let p = ol + dl * t0;
                let round = |k: usize, m: f32| (0..3).any(|j| j != k && comp(p, j).abs() > comp(h, j) - m);
                if t0 >= tmin && (r <= 0.0 || !round(axis, r)) {
                    let n = unit(axis, -sgn(comp(dl, axis)));
                    return (Some((t0, self.world_dir(n), round(axis, foot))), false);
                }
                // a rounded edge or corner: march the rounded box from its box's entry
                let mut t = t0.max(tmin);
                let end = t1.min(tmax);
                let mut closest = f32::INFINITY;
                for _ in 0..48 {
                    let q = ol + dl * t;
                    let s = sd_rbox(q, h, r);
                    closest = closest.min(s - widen * t);
                    if s < 1.0e-5 * (1.0 + t) {
                        let n = rbox_normal(q, h, r);
                        let edge = n.dot(dl).abs() < 0.35 || round(axis, r + widen * t);
                        return (Some((t, self.world_dir(n), edge)), false);
                    }
                    t += s;
                    if t > end {
                        break;
                    }
                }
                (None, closest < 0.0)
            }
            Shape::Cyl { r, h } => {
                let mut best: Option<(f32, Vec3f, bool)> = None;
                let a = dl.x * dl.x + dl.z * dl.z;
                // the ray's nearest approach to the axis, for the silhouette
                let perp = if a > 1.0e-12 { (ol.x * dl.z - ol.z * dl.x).abs() / a.sqrt() } else { (ol.x * ol.x + ol.z * ol.z).sqrt() };
                if a > 1.0e-12 {
                    let b = ol.x * dl.x + ol.z * dl.z;
                    let c = ol.x * ol.x + ol.z * ol.z - r * r;
                    let disc = b * b - a * c;
                    if disc >= 0.0 {
                        let t = (-b - disc.sqrt()) / a;
                        let y = ol.y + dl.y * t;
                        if t >= tmin && t <= tmax && y.abs() <= h {
                            let foot = widen * t;
                            let n = vec3f(ol.x + dl.x * t, 0.0, ol.z + dl.z * t) / r;
                            best = Some((t, self.world_dir(n), (perp - r).abs() < foot || y.abs() > h - foot));
                        }
                    }
                }
                if dl.y.abs() > 1.0e-9 {
                    let cap = -sgn(dl.y) * h;
                    let t = (cap - ol.y) / dl.y;
                    if t >= tmin && t <= tmax && best.is_none_or(|b| t < b.0) {
                        let (x, z) = (ol.x + dl.x * t, ol.z + dl.z * t);
                        let rr = (x * x + z * z).sqrt();
                        if rr <= r {
                            best = Some((t, self.world_dir(vec3f(0.0, sgn(cap), 0.0)), rr > r - widen * t));
                        }
                    }
                }
                if best.is_some() {
                    return (best, false);
                }
                let (t0, t1, _) = slab(ol, dl, -self.half(), self.half());
                let foot = widen * t0.max(tmin).max(0.0);
                (None, t0 <= t1 && t1 >= tmin && t0 <= tmax && perp < r + foot)
            }
            Shape::Cap { a, b, r } => {
                let hit = |rr: f32| cap_hit(o, d, a, b, rr).filter(|&t| t >= tmin && t <= tmax);
                match hit(r) {
                    Some(t) => {
                        let p = o + d * t;
                        let (pa, ba) = (p - a, b - a);
                        let k = (pa.dot(ba) / ba.dot(ba)).clamp(0.0, 1.0);
                        let n = (pa - ba * k).normalize();
                        let foot = widen * t;
                        (Some((t, n, foot > 0.3 * r || hit((r - foot).max(1.0e-5)).is_none())), false)
                    }
                    None => {
                        let near = cap_hit(o, d, a, b, r + widen * (a - o).length().min((b - o).length())).is_some();
                        (None, near)
                    }
                }
            }
            Shape::Shell { h, r, bend, .. } => {
                let e = self.half();
                let (t0, t1, _) = slab(ol, dl, -e, e);
                if t0 > t1 || t1 < tmin || t0 > tmax {
                    return (None, false);
                }
                let mut t = t0.max(tmin);
                let end = t1.min(tmax);
                let mut closest = f32::INFINITY;
                for _ in 0..80 {
                    let q = ol + dl * t;
                    let s = sd_shell(q, h, r, bend);
                    closest = closest.min(s - widen * t);
                    if s < 1.0e-5 * (1.0 + t) {
                        // the normal from the field's gradient
                        let k = 2.0e-4;
                        let g = vec3f(
                            sd_shell(q + vec3f(k, 0.0, 0.0), h, r, bend) - sd_shell(q - vec3f(k, 0.0, 0.0), h, r, bend),
                            sd_shell(q + vec3f(0.0, k, 0.0), h, r, bend) - sd_shell(q - vec3f(0.0, k, 0.0), h, r, bend),
                            sd_shell(q + vec3f(0.0, 0.0, k), h, r, bend) - sd_shell(q - vec3f(0.0, 0.0, k), h, r, bend),
                        )
                        .normalize();
                        return (Some((t, self.world_dir(g), g.dot(dl).abs() < 0.3)), false);
                    }
                    t += s.max(2.0e-5);
                    if t > end {
                        break;
                    }
                }
                (None, closest < 0.0)
            }
        }
    }
}

impl Prim {
    /// The primitive's silhouette as a box about its middle: its three half axes in the room's frame (a shell by its
    /// bent box).
    fn half_axes(&self) -> [Vec3f; 3] {
        match self.shape {
            Shape::Box { h, .. } => [self.to_world(vec3f(h.x, 0.0, 0.0)), vec3f(0.0, h.y, 0.0), self.to_world(vec3f(0.0, 0.0, h.z))],
            Shape::Shell { .. } | Shape::Cap { .. } | Shape::Cyl { .. } => {
                let e = self.half();
                [self.world_dir(vec3f(e.x, 0.0, 0.0)), self.world_dir(vec3f(0.0, e.y, 0.0)), self.world_dir(vec3f(0.0, 0.0, e.z))]
            }
        }
    }

    /// Covers the beams (`flat`: their offsets at the light, across `d`) from `o` toward a light `len` away by this
    /// primitive's silhouette: each beam's `pass` is multiplied by the share of it that gets by (see `Scene::seen`).
    #[allow(clippy::too_many_arguments)]
    fn shade_beams(&self, axes: &[Vec3f; 3], o: Vec3f, d: Vec3f, len: f32, flat: &[Vec3f; BEAMS], sigma: f32, part: Depth, pass: &mut [f32; BEAMS]) {
        // how deep along the middle beam it stands: where that beam's line enters its box (a cylinder itself), or
        // its middle's depth; nothing that lies wholly behind the point
        let (ol, dl) = (self.local_point(o), self.local_dir(d));
        let e = self.half();
        let (a, b) = match self.shape {
            Shape::Cyl { r, h } => cyl_span(ol, dl, r, h),
            _ => {
                let (a, b, _) = slab(ol, dl, -e, e);
                (a, b)
            }
        };
        let depth = if a <= b {
            if b <= 1.0e-4 || a >= len {
                return;
            }
            a.max(0.0)
        } else {
            let t = (self.c - o).dot(d);
            if t + e.length() < 0.0 || t - e.length() > len {
                return;
            }
            t.clamp(0.0, len)
        };
        // its share of the cover (`Depth`), by how deep its box's nearest part lies along the way (the entry depth
        // above jumps where the middle beam's line leaves the box; this moves smoothly with the point)
        let near = || ((self.c - o).dot(d) - axes.iter().map(|x| x.dot(d).abs()).sum::<f32>()).max(0.0);
        let keep = match part {
            Depth::All => 1.0,
            Depth::Within => 1.0 - smooth(SPLIT.0, SPLIT.1, near()),
            Depth::Beyond => smooth(SPLIT.0, SPLIT.1, near()),
        };
        if keep <= 0.0 {
            return;
        }
        // each beam's cover, laid on `pass` at the end
        let mut cov = [0.0f32; BEAMS];
        let scale = depth / len;
        let soft = (sigma * scale).max(1.0e-3);
        let across = |v: Vec3f| v - d * v.dot(d);
        let op = self.opacity();
        let cover = |dist: f32| {
            let x = ((soft - dist) / (2.0 * soft)).clamp(0.0, 1.0);
            op * x * x * (3.0 - 2.0 * x)
        };
        match self.shape {
            Shape::Cap { a: ca, b: cb, r } => {
                // a rounded segment: the beam's distance to the segment's shadow, less the radius
                let (pa, pb) = (across(ca - o), across(cb - o));
                let ab = pb - pa;
                for k in 0..BEAMS {
                    let x = flat[k] * scale - pa;
                    let s = (x.dot(ab) / ab.length_squared().max(1.0e-12)).clamp(0.0, 1.0);
                    cov[k] = cover((x - ab * s).length() - r);
                }
            }
            Shape::Cyl { r, h } => {
                // an upright cylinder: a band as wide as it is across `d`, as long as its side looks, ended by its
                // discs seen as ellipses (`q` of a circle's height)
                let flat_d = vec3f(d.x, 0.0, d.z);
                let side = if flat_d.length_squared() > 1.0e-12 { vec3f(-flat_d.z, 0.0, flat_d.x).normalize() } else { vec3f(1.0, 0.0, 0.0) };
                let up = Vec3f::cross(side, d);
                let q = d.y.abs().max(0.05);
                let half_len = h * (1.0 - d.y * d.y).max(0.0).sqrt();
                let mid = across(self.c - o);
                for k in 0..BEAMS {
                    let x = flat[k] * scale - mid;
                    let (u, v) = (x.dot(side), (x.dot(up).abs() - half_len).max(0.0) / q);
                    cov[k] = cover((u * u + v * v).sqrt() - r);
                }
            }
            _ => {
                // a box's shadow: within each pair of edges (normal n, half width s) about its middle
                let gf = axes.map(across);
                let mid = across(self.c - o);
                let mut edges = [(Vec3f::default(), 0.0f32); 3];
                let mut count = 0;
                for j in 0..3 {
                    if gf[j].length_squared() < 1.0e-12 {
                        continue;
                    }
                    let n = Vec3f::cross(d, gf[j]).normalize();
                    let s = gf.iter().map(|x| x.dot(n).abs()).sum::<f32>();
                    edges[count] = (n, s);
                    count += 1;
                }
                for k in 0..BEAMS {
                    let x = flat[k] * scale - mid;
                    let dist = edges[..count].iter().map(|(n, s)| x.dot(*n).abs() - s).fold(f32::NEG_INFINITY, f32::max);
                    cov[k] = cover(dist);
                }
            }
        }
        if keep >= 1.0 {
            for k in 0..BEAMS {
                pass[k] *= 1.0 - cov[k];
            }
            return;
        }
        // a share of it (a low thing in the band of `SPLIT`): what it lets by on the mean over the beams goes as the
        // power `keep` of its whole, so the near part and the far grid's (each a mean over its beams) multiply back
        // to the whole for any pattern of cover, laid on the beams as each is covered; a full cover is held a
        // thousandth under whole, so the share fades out where the band ends (0 to any power is 0)
        let mean = cov.iter().sum::<f32>() / BEAMS as f32;
        if mean <= 0.0 {
            return;
        }
        let m = mean.min(1.0 - 1.0e-3);
        let f = (1.0 - (1.0 - m).powf(keep)) / m;
        for k in 0..BEAMS {
            pass[k] *= 1.0 - cov[k] * f;
        }
    }
}

/// How many beams an area light's visibility is read along (`Scene::seen`), and where they end on a light of half
/// sizes 1 x 1: eight rooks on a 8 x 8 board, so each row and column of the light holds one.
pub const BEAMS: usize = 8;
pub const BEAM_AT: [(f32, f32); BEAMS] =
    [(-0.875, -0.125), (-0.625, 0.875), (-0.375, -0.625), (-0.125, 0.375), (0.125, -0.875), (0.375, 0.125), (0.625, -0.375), (0.875, 0.625)];

/// Where the line o + d t crosses an upright cylinder of radius r and half height h about the origin: (in, out),
/// in > out when it misses.
fn cyl_span(o: Vec3f, d: Vec3f, r: f32, h: f32) -> (f32, f32) {
    let (mut t0, mut t1) = (f32::NEG_INFINITY, f32::INFINITY);
    let a = d.x * d.x + d.z * d.z;
    if a > 1.0e-12 {
        let b = o.x * d.x + o.z * d.z;
        let disc = b * b - a * (o.x * o.x + o.z * o.z - r * r);
        if disc < 0.0 {
            return (1.0, 0.0);
        }
        let s = disc.sqrt();
        t0 = (-b - s) / a;
        t1 = (-b + s) / a;
    } else if o.x * o.x + o.z * o.z > r * r {
        return (1.0, 0.0);
    }
    if d.y.abs() > 1.0e-9 {
        let (a, b) = ((-h - o.y) / d.y, (h - o.y) / d.y);
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
    } else if o.y.abs() > h {
        return (1.0, 0.0);
    }
    (t0, t1)
}

/// The nearest t where the ray from `o` along unit `d` enters the capsule a..b of radius r (the body in closed
/// form, then the end spheres).
fn cap_hit(o: Vec3f, d: Vec3f, a: Vec3f, b: Vec3f, r: f32) -> Option<f32> {
    let (ba, oa) = (b - a, o - a);
    let (baba, bard, baoa, rdoa, oaoa) = (ba.dot(ba), ba.dot(d), ba.dot(oa), d.dot(oa), oa.dot(oa));
    let qa = baba - bard * bard;
    let qb = baba * rdoa - baoa * bard;
    let qc = baba * oaoa - baoa * baoa - r * r * baba;
    let disc = qb * qb - qa * qc;
    if disc < 0.0 {
        return None;
    }
    if qa.abs() > 1.0e-12 {
        let t = (-qb - disc.sqrt()) / qa;
        let y = baoa + t * bard;
        if y > 0.0 && y < baba {
            return Some(t);
        }
    }
    // the end sphere the ray comes to first
    let mut best: Option<f32> = None;
    for c in [a, b] {
        let oc = o - c;
        let (sb, sc) = (d.dot(oc), oc.dot(oc) - r * r);
        let h = sb * sb - sc;
        if h > 0.0 {
            let t = -sb - h.sqrt();
            if best.is_none_or(|bt| t < bt) {
                best = Some(t);
            }
        }
    }
    best
}

impl Scene {
    /// The shell `size`, the windows, the panels and the things (each a run of `prims`), with the grid built.
    pub fn new(size: Vec3f, style: Style, windows: Vec<Window>, panels: Vec<Panel>, prims: Vec<Prim>, things: Vec<Thing>) -> Scene {
        let nx = (size.x / CELL).ceil().max(1.0) as usize;
        let nz = (size.z / CELL).ceil().max(1.0) as usize;
        let top = things.iter().map(|t| t.hi.y).fold(0.0f32, f32::max) + 0.01;
        let lists = |grow: f32| {
            let mut cells: Vec<Vec<u32>> = vec![Vec::new(); nx * nz];
            for (i, t) in things.iter().enumerate() {
                let (x0, x1) = (((t.lo.x - grow) / CELL).floor().max(0.0) as usize, (((t.hi.x + grow) / CELL).floor().max(0.0) as usize).min(nx - 1));
                let (z0, z1) = (((t.lo.z - grow) / CELL).floor().max(0.0) as usize, (((t.hi.z + grow) / CELL).floor().max(0.0) as usize).min(nz - 1));
                for z in z0..=z1 {
                    for x in x0..=x1 {
                        cells[z * nx + x].push(i as u32);
                    }
                }
            }
            let mut start = Vec::with_capacity(nx * nz + 1);
            let mut items = Vec::new();
            for c in &cells {
                start.push(items.len() as u32);
                items.extend_from_slice(c);
            }
            start.push(items.len() as u32);
            Lists { start, items }
        };
        let cast_lists = lists(1.0e-3);
        let near_lists = lists(MARGIN);
        let shade_lists = lists(SHADE_GROW);
        let tops = |lists: &Lists| (0..nx * nz).map(|c| Self::list(lists, c).iter().map(|&t| things[t as usize].hi.y).fold(0.0f32, f32::max)).collect();
        let (cast_tops, shade_tops) = (tops(&cast_lists), tops(&shade_lists));
        let boxes: Vec<(Vec3f, Vec3f)> = prims.iter().map(|p| p.bounds()).collect();
        let balls = boxes.iter().map(|&(lo, hi)| Ball::of(lo, hi)).collect();
        let axes = prims.iter().map(|p| p.half_axes()).collect();
        let thing_balls = things.iter().map(|t| Ball::of(t.lo, t.hi)).collect();
        Scene { size, prims, boxes, balls, axes, thing_balls, things, windows, panels, top, nx, nz, cast_lists, near_lists, shade_lists, cast_tops, shade_tops, style, racks: super::Racks { nits: 0.0, ..Default::default() } }
    }

    fn cell_of(&self, x: f32, z: f32) -> usize {
        let cx = ((x / CELL).floor().max(0.0) as usize).min(self.nx - 1);
        let cz = ((z / CELL).floor().max(0.0) as usize).min(self.nz - 1);
        cz * self.nx + cx
    }

    fn list<'a>(lists: &'a Lists, cell: usize) -> &'a [u32] {
        &lists.items[lists.start[cell] as usize..lists.start[cell + 1] as usize]
    }

    /// The part of the ray o + d t, t in t0..t1, inside the furniture layer (the room's floor plan, y 0..top+pad):
    /// its t range, or None.
    fn layer(&self, o: Vec3f, d: Vec3f, t0: f32, t1: f32, pad: f32) -> Option<(f32, f32)> {
        let lo = vec3f(-pad, -pad, -pad);
        let hi = vec3f(self.size.x + pad, self.top + pad, self.size.z + pad);
        let (a, b, _) = slab(o, d, lo, hi);
        let (a, b) = (a.max(t0), b.min(t1));
        (a < b).then_some((a, b))
    }

    /// Calls `visit(cell, t_in, t_out)` for the cells the ray crosses over t0..t1, in order, until it returns false.
    fn walk(&self, o: Vec3f, d: Vec3f, t0: f32, t1: f32, mut visit: impl FnMut(usize, f32, f32) -> bool) {
        let p = o + d * t0;
        let mut cx = ((p.x / CELL).floor().max(0.0) as isize).min(self.nx as isize - 1);
        let mut cz = ((p.z / CELL).floor().max(0.0) as isize).min(self.nz as isize - 1);
        let step_x = if d.x > 0.0 { 1 } else { -1 };
        let step_z = if d.z > 0.0 { 1 } else { -1 };
        let next = |c: isize, s: isize, oc: f32, dc: f32| -> (f32, f32) {
            if dc.abs() < 1.0e-12 {
                return (f32::INFINITY, f32::INFINITY);
            }
            let edge = (c + if s > 0 { 1 } else { 0 }) as f32 * CELL;
            ((edge - oc) / dc, CELL / dc.abs())
        };
        let (mut tx, dtx) = next(cx, step_x, o.x, d.x);
        let (mut tz, dtz) = next(cz, step_z, o.z, d.z);
        let mut t = t0;
        loop {
            let exit = tx.min(tz).min(t1);
            if !visit(cz as usize * self.nx + cx as usize, t, exit) || exit >= t1 {
                return;
            }
            t = exit;
            if tx < tz {
                cx += step_x;
                tx += dtx;
                if cx < 0 || cx >= self.nx as isize {
                    return;
                }
            } else {
                cz += step_z;
                tz += dtz;
                if cz < 0 || cz >= self.nz as isize {
                    return;
                }
            }
        }
    }

    /// The nearest furniture hit along the ray within tmin..tmax: (t, primitive, normal, on an edge), and whether it
    /// passed within a footprint of something it missed.
    pub fn cast_things(&self, o: Vec3f, d: Vec3f, tmin: f32, tmax: f32, widen: f32) -> (Option<(f32, u32, Vec3f, bool)>, bool) {
        let mut best: Option<(f32, u32, Vec3f, bool)> = None;
        let mut near = false;
        let Some((t0, t1)) = self.layer(o, d, tmin, tmax, 0.0) else {
            return (None, false);
        };
        self.walk(o, d, t0, t1, |cell, tin, tout| {
            // the ray passes over all there is here (by a footprint, for the edges)
            let top = self.cast_tops[cell] + widen * tout;
            if o.y + d.y * tin > top && o.y + d.y * tout > top {
                return true;
            }
            for &ti in Self::list(&self.cast_lists, cell) {
                let th = &self.things[ti as usize];
                let reach = best.map_or(tmax, |b| b.0);
                let (a, b, _) = slab(o, d, th.lo, th.hi);
                if a > b || b < tmin || a > reach {
                    if !near && widen > 0.0 {
                        let g = widen * a.max(tmin).max(0.0);
                        let (a2, b2, _) = slab(o, d, th.lo - g, th.hi + g);
                        if a2 <= b2 && b2 >= tmin && a2 <= reach {
                            near = true;
                        }
                    }
                    continue;
                }
                for pi in th.first..th.first + th.count {
                    let reach = best.map_or(tmax, |b| b.0);
                    let (h, n) = self.prims[pi as usize].hit(o, d, tmin, reach, widen);
                    near |= n;
                    if let Some((t, nn, e)) = h {
                        if t < reach {
                            best = Some((t, pi, nn, e));
                        }
                    }
                }
            }
            best.is_none_or(|b| b.0 > tout)
        });
        (best, near)
    }

    /// The furniture's distance at `p`, exact up to MARGIN (MARGIN where nothing is that near).
    pub fn dist(&self, p: Vec3f) -> f32 {
        if p.y > self.top + MARGIN || p.x < -MARGIN || p.z < -MARGIN || p.x > self.size.x + MARGIN || p.z > self.size.z + MARGIN {
            return MARGIN;
        }
        self.dist_in(p, self.cell_of(p.x, p.z), MARGIN)
    }

    /// The furniture's distance at `p` in `cell`, exact where it is under `cap` (at most MARGIN), `cap` elsewhere:
    /// a thing or a primitive whose box is no nearer than that is not looked at.
    fn dist_in(&self, p: Vec3f, cell: usize, cap: f32) -> f32 {
        let mut best = cap.min(MARGIN);
        for &ti in Self::list(&self.near_lists, cell) {
            let th = &self.things[ti as usize];
            let q = vmax(vmax(th.lo - p, p - th.hi), Vec3f::default());
            if q.length() >= best {
                continue;
            }
            for pi in th.first..th.first + th.count {
                // a primitive's box first: its field is no nearer than that
                let (lo, hi) = self.boxes[pi as usize];
                if vmax(vmax(lo - p, p - hi), Vec3f::default()).length() < best {
                    best = best.min(self.prims[pi as usize].sdf(p));
                }
            }
        }
        best
    }

    /// The share of an area light that a point `o` sees past the furniture. The light is BEAMS points spread over it
    /// (`beams`: their offsets from its middle `to`, m), each the end of a beam from `o`. Every primitive near the
    /// way is seen along the middle beam as its silhouette in the plane across it (closed form: a box's projection is
    /// a hexagon of three pairs of edges, a capsule's a rounded segment, an upright cylinder's a band ended by two
    /// ellipses; a shell stands in as its bent box),
    /// and each beam crosses that plane at its offset scaled to the primitive's depth. A beam is covered by how far
    /// inside the silhouette it crosses, smoothed over `sigma` (m at the light, scaled by depth: about half the
    /// beams' spacing), so the mean over the beams is a penumbra with no steps; beams blocked by several things
    /// multiply. A thin top blocks wholly whatever its thickness (a cone march sees only its few millimetres).
    /// `skip` is the primitive the point lies on (its own side is the Lambert term's; a capsule's chained neighbours
    /// are left out with it), u32::MAX for none. `face`, a light's face's normal (toward the point): a primitive
    /// wholly behind the face's plane meets no beam and is left out (the beams end on that plane, so a silhouette
    /// taken at the light's depth would wrongly cover the face's own fitting, or the racks a row's lights lie on).
    /// `part`: which things on the way count, by their depth (`Depth`).
    #[allow(clippy::too_many_arguments)]
    pub fn seen(&self, o: Vec3f, to: Vec3f, beams: &[Vec3f; BEAMS], sigma: f32, skip: u32, face: Option<Vec3f>, part: Depth) -> f32 {
        self.seen_beams(o, to, beams, sigma, skip, face, part).iter().sum::<f32>() / BEAMS as f32
    }

    /// `seen`, beam by beam: the share of each beam that gets by.
    #[allow(clippy::too_many_arguments)]
    pub fn seen_beams(&self, o: Vec3f, to: Vec3f, beams: &[Vec3f; BEAMS], sigma: f32, skip: u32, face: Option<Vec3f>, part: Depth) -> [f32; BEAMS] {
        let mut pass = [1.0f32; BEAMS];
        let to_l = to - o;
        let len = to_l.length();
        if len < 1.0e-4 {
            return pass;
        }
        let d = to_l / len;
        let flat = beams.map(|b| b - d * b.dot(d));
        // a beam's soft edge at least as wide as the beams lie apart across the way: a long light, or one seen edge
        // on, lays them out along a line, eight to its length (sharper, each would cast its own shadow, a row of teeth)
        let sigma = sigma.max(0.3 * flat.iter().map(|b| b.length()).fold(0.0f32, f32::max));
        // how far the lowest beam runs under the middle one at the light (a wide light's beams leave the furniture's
        // layer later than its middle)
        let drop = flat.iter().map(|b| -b.y).fold(0.0f32, f32::max);
        let Some((t0, t1)) = self.layer(o, d, 0.0, len, SHADE_GROW.max(drop)) else {
            return pass;
        };
        // what lies near a beam's own line (out of reach of every beam's soft edge, a box covers none: a wide
        // bundle's beams lie far apart): the line `shade_beams` covers, at `flat` across the middle one at the light
        let lines = flat.map(|b| {
            let e = to_l + b;
            let l = e.length().max(1.0e-6);
            (e / l, l)
        });
        // (a ball's distance to a line through `o` from its middle's: |c|² less its depth's square)
        let near_line = |ball: &Ball| {
            let (c, r) = (ball.c - o, ball.r);
            let cc = c.dot(c);
            lines.iter().any(|&(e, l)| {
                let t = c.dot(e);
                let reach = r + sigma * (t.clamp(0.0, l) / l);
                t + r >= 0.0 && t - r <= l && cc - t * t < reach * reach
            })
        };
        // a capsule's neighbours in its chain (a cable's segments, which share their ends) are its own surface too
        let own_ends = match self.prims.get(skip as usize).map(|p| p.shape) {
            Some(Shape::Cap { a, b, .. }) => Some((a, b)),
            _ => None,
        };
        let chained = |pi: u32| match (own_ends, self.prims[pi as usize].shape) {
            (Some((a, b)), Shape::Cap { a: c, b: e, .. }) => [c, e].iter().any(|q| (*q - a).length_squared() < 1.0e-10 || (*q - b).length_squared() < 1.0e-10),
            _ => false,
        };
        let face_abs = face.map(|n| (n, vec3f(n.x.abs(), n.y.abs(), n.z.abs())));
        MARKS.with_borrow_mut(|(mark, marks)| {
            if marks.len() < self.things.len() {
                marks.resize(self.things.len(), 0);
            }
            *mark = mark.wrapping_add(1);
            if *mark == 0 {
                marks.fill(0);
                *mark = 1;
            }
            let mark = *mark;
            self.walk(o, d, t0, t1, |cell, tin, tout| {
                // the way passes over all there is here (its lowest beam, and a beam's soft edge)
                let top = self.shade_tops[cell] + drop * (tout / len) + sigma;
                if o.y + d.y * tin > top && o.y + d.y * tout > top {
                    return true;
                }
                // past the split (and a cell's list's reach) only the tall things are the walk's
                if part == Depth::Within && tin > SPLIT.1 + SHADE_GROW && self.shade_tops[cell] < TALL {
                    return true;
                }
                for &ti in Self::list(&self.shade_lists, cell) {
                    // a thing listed in the cells before is looked at once
                    if std::mem::replace(&mut marks[ti as usize], mark) == mark {
                        continue;
                    }
                    let (tb, th) = (&self.thing_balls[ti as usize], &self.things[ti as usize]);
                    // a low thing wholly past the split, or one wholly within it, is not this part's
                    let depth = (tb.c - o).dot(d);
                    let out = match part {
                        Depth::All => false,
                        Depth::Within => th.hi.y < TALL && depth - tb.r > SPLIT.1,
                        Depth::Beyond => depth + tb.r < SPLIT.0,
                    };
                    if out || !near_line(tb) {
                        continue;
                    }
                    for pi in th.first..th.first + th.count {
                        if pi == skip || (own_ends.is_some() && chained(pi)) {
                            continue;
                        }
                        let ball = &self.balls[pi as usize];
                        let behind = face_abs.is_some_and(|(n, a)| (ball.c - to).dot(n) + ball.h.dot(a) < 0.0);
                        // a tall primitive is the walk's at any depth, never the grid's
                        let tall = part != Depth::All && self.boxes[pi as usize].1.y >= TALL;
                        let part = match part {
                            Depth::Within if tall => Depth::All,
                            Depth::Beyond if tall => continue,
                            p => p,
                        };
                        if !behind && near_line(ball) {
                            self.prims[pi as usize].shade_beams(&self.axes[pi as usize], o, d, len, &flat, sigma, part, &mut pass);
                        }
                    }
                }
                pass.iter().any(|&p| p > 1.0e-4)
            });
        });
        pass
    }

    /// A window's frame: a point's (u, v, w) from the room's, w out through the north wall.
    fn to_window(w: &Window, p: Vec3f) -> Vec3f {
        vec3f(p.x - w.center.x, p.y - w.center.y, w.center.z - p.z)
    }

    fn from_window_dir(n: Vec3f) -> Vec3f {
        vec3f(n.x, n.y, -n.z)
    }

    /// What a ray from the room meets in window `i` once it crosses the wall's face at `at` (`Met` and how much
    /// further), or None off its opening.
    pub(crate) fn window_meet(&self, i: usize, at: Vec3f, d: Vec3f, widen: f32) -> Option<(f32, Vec3f, Met)> {
        let w = &self.windows[i];
        let (o, dw) = (Self::to_window(w, at), Self::from_window_dir(d));
        if !w.styled.opens_at(vec2f(o.x, o.y)) {
            return None;
        }
        w.styled.trace(o, dw, widen).map(|m| (m.s, Self::from_window_dir(m.normal), m.met))
    }

    /// What a ray from `p` along `d` keeps when it leaves through a window's glass or hole (its glass and its blind),
    /// the furniture left out, or None: the sun's way out.
    pub fn out_through(&self, p: Vec3f, d: Vec3f) -> Option<f32> {
        if d.z >= -1.0e-6 {
            return None;
        }
        let t = -p.z / d.z;
        let at = p + d * t;
        for i in 0..self.windows.len() {
            if let Some((_, _, met)) = self.window_meet(i, at, d, 0.0) {
                return match met {
                    Met::Glass(g) => Some(self.windows[i].pass_at(at.y, g)),
                    Met::Open => Some(self.windows[i].pass_at(at.y, 0.0)),
                    Met::Solid { .. } => None,
                };
            }
        }
        None
    }

    /// The ray from `o` (in the room) along unit `d`: what it meets first. `widen` is the texel's angular size (its
    /// footprint per metre), 0 for a ray that needs no edges.
    pub fn cast(&self, o: Vec3f, d: Vec3f, widen: f32) -> Hit {
        self.cast_on(o, d, widen, widen, 0.0)
    }

    /// `cast` for a ray that has come `before` metres from the eye (through a pane, off a mirror): a panel it meets
    /// reaches as far out as its outline's filter at the whole path's footprint (`pix` a metre).
    pub fn cast_on(&self, o: Vec3f, d: Vec3f, widen: f32, pix: f32, before: f32) -> Hit {
        let s = self.size;
        // the shell: the nearest of the six planes ahead
        let mut t_shell = f32::INFINITY;
        let mut what = What::Floor;
        let mut n = vec3f(0.0, 1.0, 0.0);
        let mut plane = |t: f32, w: What, nn: Vec3f| {
            if t > 0.0 && t < t_shell {
                t_shell = t;
                what = w;
                n = nn;
            }
        };
        if d.y < 0.0 {
            plane(-o.y / d.y, What::Floor, vec3f(0.0, 1.0, 0.0));
        } else if d.y > 0.0 {
            plane((s.y - o.y) / d.y, What::Ceiling, vec3f(0.0, -1.0, 0.0));
        }
        if d.z < 0.0 {
            plane(-o.z / d.z, What::Wall(0), vec3f(0.0, 0.0, 1.0));
        } else if d.z > 0.0 {
            plane((s.z - o.z) / d.z, What::Wall(2), vec3f(0.0, 0.0, -1.0));
        }
        if d.x > 0.0 {
            plane((s.x - o.x) / d.x, What::Wall(1), vec3f(-1.0, 0.0, 0.0));
        } else if d.x < 0.0 {
            plane(-o.x / d.x, What::Wall(3), vec3f(1.0, 0.0, 0.0));
        }
        let mut hit = Hit { t: t_shell, p: o + d * t_shell, n, what, edge: false };
        // the windows' surrounds stand out of the wall into the room; a hit is on an edge where a footprint's corner
        // rays meet another face or miss
        for (i, w) in self.windows.iter().enumerate() {
            let (wo, wd) = (Self::to_window(w, o), Self::from_window_dir(d));
            if let Some((t, nn, paint)) = w.styled.parts(wo, wd, hit.t) {
                if t > 0.0 && t < hit.t {
                    let mut edge = false;
                    if widen > 0.0 {
                        let helper = if d.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
                        let a = Vec3f::cross(helper, d).normalize();
                        let b = Vec3f::cross(d, a);
                        for (x, y) in [(1.0f32, 1.0f32), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0)] {
                            let dd = Self::from_window_dir((d + (a * x + b * y) * (0.5 * widen)).normalize());
                            match w.styled.parts(wo, dd, 2.0 * hit.t) {
                                Some((_, n2, _)) if n2.dot(nn) > 0.99 => {}
                                _ => edge = true,
                            }
                        }
                    }
                    let nn = Self::from_window_dir(nn);
                    hit = Hit { t, p: o + d * t, n: nn, what: What::Frame(i as u8, w.styled.albedo(paint, 1.0)), edge };
                }
            }
        }
        // a window in the north wall
        if hit.what == What::Wall(0) {
            let foot = widen * hit.t;
            for i in 0..self.windows.len() {
                if let Some((sw, nw, met)) = self.window_meet(i, hit.p, d, foot) {
                    let kind = |m: &Met| match m {
                        Met::Glass(_) | Met::Open => 0,
                        Met::Solid { reveal: true, .. } => 1,
                        Met::Solid { .. } => 2,
                    };
                    // an edge where a footprint's corners meet other parts or other faces (the frame's lines, the
                    // reveal's lip, a frame's face beside its side)
                    let mut edge = false;
                    if widen > 0.0 {
                        for (a, b) in [(1.0f32, 1.0f32), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0)] {
                            let at = hit.p + vec3f(a, b, 0.0) * (0.5 * foot);
                            match self.window_meet(i, at, d, foot) {
                                Some((_, n2, m)) if kind(&m) == kind(&met) && (kind(&m) == 0 || n2.dot(nw) > 0.99) => {}
                                _ => edge = true,
                            }
                        }
                    }
                    let t = hit.t + sw;
                    let what = match met {
                        Met::Glass(g) => What::Pane(i as u8, g),
                        Met::Open => What::Pane(i as u8, 0.0),
                        Met::Solid { paint, shade, reveal } => {
                            let w = &self.windows[i];
                            if reveal { What::Wall(0) } else { What::Frame(i as u8, w.styled.albedo(paint, shade)) }
                        }
                    };
                    let nw = if nw.dot(d) > 0.0 { -nw } else { nw };
                    hit = Hit { t, p: o + d * t, n: nw, what, edge };
                    break;
                }
            }
        }
        // a panel in the ceiling
        if hit.what == What::Ceiling {
            let foot = pix * (before + hit.t) / d.y.abs().max(0.05);
            for (i, pnl) in self.panels.iter().enumerate() {
                let (dx, dz) = ((hit.p.x - pnl.center.x).abs(), (hit.p.z - pnl.center.z).abs());
                // (as far out as the outline's footprint filter reaches)
                if pnl.flush && dx < pnl.half.x + 0.5 * foot && dz < pnl.half.y + 0.5 * foot {
                    hit.what = What::Panel(i as u16);
                    break;
                }
            }
        }
        // the room's own corners
        if widen > 0.0 && matches!(hit.what, What::Floor | What::Ceiling | What::Wall(_)) {
            let foot = widen * hit.t * 1.5;
            let p = hit.p;
            let near_plane = |v: f32| v.abs() < foot;
            let corners = [p.y, s.y - p.y, p.x, s.x - p.x, p.z, s.z - p.z].iter().filter(|v| near_plane(**v)).count();
            if corners >= 2 {
                hit.edge = true;
            }
        }
        // the furniture in front of all that
        let (th, near) = self.cast_things(o, d, 1.0e-4, hit.t, widen);
        if let Some((t, pi, nn, e)) = th {
            hit = Hit { t, p: o + d * t, n: if nn.dot(d) > 0.0 { -nn } else { nn }, what: What::Prim(pi), edge: e };
        }
        hit.edge |= near;
        hit
    }

    /// `cast` through the partitions' glass: what a probe's or a path's ray meets behind them, and what the panes it
    /// crossed let through (their tints; a frosted band is met as a surface).
    pub fn cast_past_glass(&self, o: Vec3f, d: Vec3f) -> (Hit, Vec3f) {
        let (mut o, mut gone, mut pass) = (o, 0.0, vec3f(1.0, 1.0, 1.0));
        loop {
            let mut h = self.cast(o, d, 0.0);
            if let What::Prim(i) = h.what {
                let prim = &self.prims[i as usize];
                if prim.mat == Mat::Glass {
                    let (band, through) = pane_pass(prim, h.p.y, 0.0);
                    if band < 0.5 {
                        let t = prim.exit(o, d).max(h.t) + 1.0e-4;
                        gone += t;
                        o = o + d * t;
                        pass = pass * through;
                        continue;
                    }
                }
            }
            h.t += gone;
            return (h, pass);
        }
    }
}
