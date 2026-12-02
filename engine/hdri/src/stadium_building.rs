//! The stadium's brick buildings: the main stand's stair towers and the back wall of its stand building, as a brick
//! building's faces are (plan hdri-stadium, round 5 W1), judged beside small club grounds' stands at night.
//!
//! What is the building kit's (plan hdri-buildings) and taken as it is: the brick (room_material.rs `Brick`: metric
//! bricks 215 x 65 mm in 10 mm joints, a running bond laid by hand, each brick its own tone, chipped arrises, the bed
//! joint's top in the shade of the brick above, all fading to the wall's mean under the footprint) and the kit's grime
//! (patterns.rs `curtain`: streaks hanging from a sill, a course or the coping; a dark splash along the foot), as the
//! kit's `facade::wall` lays them. What follows the kit's method but is written here, because the kit's `face` reads a
//! building of its city lattice (lots.rs `Part` and `Style`, trace.rs `Hit`, the office kit's interiors) that a
//! stadium's walls are not part of, and that code is not on this branch: windows set in reveals (the reveal's faces
//! seen by the look's own slope, the glass a mirror by Fresnel's law of what lies in the mirrored direction and a
//! window onto a room behind it, one box per window: interior mapping), their frames, stone sills with a drip, a
//! soldier course over each head, doors with their bulkhead lamps, signs fixed to the wall and downpipes.
//!
//! A face is evaluated at a point (s along it to the viewer's right, y up from its foot) for a look's slope in the
//! face's frame; everything thin is box-filtered over the footprint. The light is the caller's: the irradiance on a
//! face of a given normal (the stand's cubes, which carry the floods and the stand's own lamps), and the radiance a
//! mirror sees along a direction.
use makepad_draw::*;

use super::noise::hash01;
use super::patterns::{curtain, fbm, gl, smooth};
use super::room_material::{surface, RoomMaterial, Side, Weather};
use super::stadium::pulse;
use super::stadium_text::{words, SIGNS};

/// What face of a building is met.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FaceKind {
    /// A stair tower's face toward the pitch: a door at its foot, a stair window over each landing.
    TowerFront,
    /// A stair tower's long side (or its back): a building's bays of windows, doors at the foot, downpipes.
    TowerSide,
    /// The main stand's back wall over the walkway behind the top row: doors to the concourse, kiosks, lounge windows.
    Facade,
}

/// A face: its kind, width (m, along s) and height (m, over its foot), its brick's mean colour, its seed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Face {
    pub kind: FaceKind,
    pub width: f32,
    pub height: f32,
    pub base: [f32; 3],
    pub seed: u32,
}

/// A storey's height (m), and the heights of the proud courses (m over a face's foot): the tower's plinth, its string
/// course at each floor and its coping; the facade's at its floors and its coping.
pub(crate) const STOREY: f32 = 3.2;
pub(crate) const PLINTH_M: f32 = 0.75;
pub(crate) const COURSE_M: f32 = 0.15;
pub(crate) const COPING_M: f32 = 0.30;
/// How far the plinth, a course and the coping stand proud of the brick (m).
pub(crate) const PLINTH_PROUD: f32 = 0.05;
pub(crate) const COURSE_PROUD: f32 = 0.05;
pub(crate) const COPING_PROUD: f32 = 0.08;

/// The share of the facade's lounge windows lit at night, and a lit room's planes' light (lux, warm white).
const ROOM_LUX: f32 = 220.0;
/// A ceiling panel's face (cd/m^2) and a bulkhead lamp's diffuser (cd/m^2) and intensity (cd) at night.
const PANEL_NITS: f32 = 900.0;
const BULKHEAD_NITS: f32 = 3500.0;
const BULKHEAD_CD: f32 = 160.0;
/// A bulkhead lamp's centre over its door's head (m) and its diffuser's half height (m).
const LAMP_UP: f32 = 0.32;
const LAMP_HH: f32 = 0.08;
/// The doors' heads (m over the face's foot): a tower's front door, the double doors, a toilets' door; a tower's front
/// door's half width (m).
const TOWER_DOOR_TOP: f32 = 2.2;
const DOOR_TOP: f32 = 2.25;
const TOILET_DOOR_TOP: f32 = 2.15;
const TOWER_DOOR_HW: f32 = 0.55;

fn h(a: i32, b: i32, c: i32, seed: u32) -> f32 {
    hash01(a, b, c, seed)
}

/// The share of a footprint `f` wide round `x` inside [a, b).
fn span(x: f32, a: f32, b: f32, f: f32) -> f32 {
    if b <= a {
        return 0.0;
    }
    let f = f.max(1.0e-5);
    (((x + 0.5 * f).min(b) - (x - 0.5 * f).max(a)) / f).clamp(0.0, 1.0)
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn add3(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

fn mul3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

fn sc3(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// What fills an opening.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fill {
    /// Glazing: its panes across, a transom (its height from the head), the frame's colour, the room behind (its
    /// depth, its floor under the sill, lit at night, a blind down to a share of the height).
    Window { cols: u8, transom: f32, frame: [f32; 3], depth: f32, sill_h: f32, lit: bool, blind: f32, stair: bool },
    /// A steel door (one or two leaves) in its frame, a bulkhead lamp over it.
    Door { leaves: u8, colour: [f32; 3] },
    /// A kiosk's roller shutter, down.
    Shutter,
    /// A plant room's louvres.
    Louvre,
}

/// An opening: its rectangle on the face (s, y), its reveal's depth, what fills it, its id.
#[derive(Clone, Copy, Debug)]
struct Opening {
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    depth: f32,
    fill: Fill,
    id: i32,
}

/// The tower's floors: the string courses' heights over its foot.
pub(crate) fn tower_courses(h: f32) -> impl Iterator<Item = f32> {
    (1..).map(|k| k as f32 * STOREY).take_while(move |y| *y < h - 1.5)
}

/// The facade's string courses (over its foot, the walkway).
pub(crate) const FACADE_COURSES: [f32; 2] = [STOREY, 2.0 * STOREY];

/// The opening of face `f` round (s, y), if (s, y) lies within `m` of one.
fn opening_at(f: &Face, s: f32, y: f32, m: f32) -> Option<Opening> {
    let seed = f.seed;
    let inside = |o: Opening| (s > o.x0 - m && s < o.x1 + m && y > o.y0 - m && y < o.y1 + m).then_some(o);
    let k = (y / STOREY).floor();
    let ki = k as i32;
    match f.kind {
        FaceKind::TowerFront => {
            let c = 0.5 * f.width;
            if ki == 0 {
                let colour = if h(0, 1, 0, seed) < 0.5 { [0.05, 0.11, 0.08] } else { [0.13, 0.14, 0.155] };
                return inside(Opening { x0: c - TOWER_DOOR_HW, x1: c + TOWER_DOOR_HW, y0: 0.0, y1: TOWER_DOOR_TOP, depth: 0.14, fill: Fill::Door { leaves: 1, colour }, id: 0 });
            }
            // a stair window over each landing, half a storey up from the floor's course
            let y0 = k * STOREY + 0.95;
            if y0 + 1.5 > f.height - 1.0 {
                return None;
            }
            let lit = h(ki, 7, 0, seed) < 0.85;
            inside(Opening { x0: c - 0.45, x1: c + 0.45, y0, y1: y0 + 1.5, depth: 0.2, fill: Fill::Window { cols: 1, transom: 0.45, frame: [0.13, 0.13, 0.14], depth: 2.4, sill_h: 0.95, lit, blind: 0.0, stair: true }, id: ki })
        }
        FaceKind::TowerSide => {
            // bays of 3.6 m from 1.2 m in; each bay its own kind on each floor (most a window, some blank)
            let bay = 3.6;
            let b = ((s - 1.2) / bay).floor();
            if b < 0.0 || s > f.width - 1.0 {
                return None;
            }
            let bi = b as i32;
            let c = 1.2 + (b + 0.5) * bay;
            if c + 0.9 > f.width - 0.6 {
                return None;
            }
            if ki == 0 {
                // the foot: a door every third bay (a turnstile block's exit, a store), else a high window
                return match bi.rem_euclid(3) {
                    1 => {
                        let colour = [[0.05, 0.11, 0.08], [0.13, 0.14, 0.155], [0.04, 0.07, 0.17]][(h(bi, 2, 0, seed) * 3.0) as usize % 3];
                        inside(Opening { x0: c - 0.9, x1: c + 0.9, y0: 0.0, y1: DOOR_TOP, depth: 0.14, fill: Fill::Door { leaves: 2, colour }, id: bi * 16 })
                    }
                    _ if h(bi, 3, 0, seed) < 0.6 => inside(Opening { x0: c - 0.6, x1: c + 0.6, y0: 1.6, y1: 2.4, depth: 0.2, fill: Fill::Window { cols: 2, transom: 0.0, frame: [0.13, 0.13, 0.14], depth: 3.5, sill_h: 1.6, lit: false, blind: 0.0, stair: false }, id: bi * 16 }),
                    _ => None,
                };
            }
            let y0 = k * STOREY + 0.9;
            if y0 + 1.4 > f.height - 1.0 {
                return None;
            }
            let r = h(bi, ki, 4, seed);
            if r < 0.12 {
                return None;
            }
            let id = bi * 16 + ki;
            if r < 0.2 {
                return inside(Opening { x0: c - 0.6, x1: c + 0.6, y0: y0 + 0.3, y1: y0 + 1.1, depth: 0.12, fill: Fill::Louvre, id });
            }
            let lit = h(id, 5, 0, seed) < 0.3;
            let blind = if h(id, 6, 0, seed) < 0.4 { 0.2 + 0.7 * h(id, 8, 0, seed) } else { 0.0 };
            inside(Opening { x0: c - 0.75, x1: c + 0.75, y0, y1: y0 + 1.4, depth: 0.2, fill: Fill::Window { cols: 2, transom: 0.4, frame: [0.13, 0.13, 0.14], depth: 4.0, sill_h: 0.9, lit, blind, stair: false }, id })
        }
        FaceKind::Facade => {
            // 7.8 m modules, each its kind (the rig's facade: no even window grid)
            let module = 7.8;
            let mi = (s / module).floor();
            let ms = s - mi * module;
            let im = mi as i32;
            let t = h(im, 3, 0, 61 ^ seed);
            if ki == 0 {
                // the walkway's storey: double doors to the concourse, a kiosk's shutter, toilets' door, or brick
                let c = 0.5 * module;
                return if t < 0.35 {
                    let colour = [[0.04, 0.07, 0.17], [0.13, 0.14, 0.155]][(h(im, 2, 0, seed) * 2.0) as usize % 2];
                    inside(Opening { x0: c - 0.9, x1: c + 0.9, y0: 0.0, y1: DOOR_TOP, depth: 0.15, fill: Fill::Door { leaves: 2, colour }, id: im * 8 })
                } else if t < 0.6 {
                    inside(Opening { x0: c - 1.6, x1: c + 1.6, y0: 1.0, y1: 2.3, depth: 0.12, fill: Fill::Shutter, id: im * 8 })
                } else if t < 0.75 {
                    inside(Opening { x0: c - 2.4, x1: c - 1.4, y0: 0.0, y1: TOILET_DOOR_TOP, depth: 0.12, fill: Fill::Door { leaves: 1, colour: [0.13, 0.14, 0.155] }, id: im * 8 })
                } else {
                    None
                };
            }
            if ki >= 2 {
                // over the lounges, a band of high windows in some modules
                if ki == 2 && t > 0.7 {
                    let n = 4.0;
                    let cw = module / n;
                    let ci = (ms / cw).floor();
                    let c = (ci + 0.5) * cw;
                    let id = im * 8 + 4 + ci as i32;
                    return inside(Opening { x0: mi * module + c - 0.6, x1: mi * module + c + 0.6, y0: k * STOREY + 0.8, y1: k * STOREY + 1.6, depth: 0.2, fill: Fill::Window { cols: 1, transom: 0.0, frame: [0.13, 0.13, 0.14], depth: 4.0, sill_h: 1.8, lit: h(id, 5, 0, seed) < 0.3, blind: 0.0, stair: false }, id });
                }
                return None;
            }
            // the lounges' storey: three windows, two wide ones, or a plant room's louvres
            let (n, ww, wh) = if t < 0.45 {
                (3.0, 1.2 + 0.3 * h(im, 5, 0, seed), 1.5)
            } else if t < 0.85 {
                (2.0, 2.4 + 0.5 * h(im, 5, 0, seed), 1.5)
            } else {
                let x0 = mi * module + 1.0;
                return inside(Opening { x0, x1: x0 + 5.8, y0: STOREY + 0.8, y1: STOREY + 2.2, depth: 0.12, fill: Fill::Louvre, id: im * 8 });
            };
            let cw = module / n;
            let ci = (ms / cw).floor();
            let c = mi * module + (ci + 0.5) * cw;
            let id = im * 8 + ci as i32;
            let lit = h(id, 5, 0, seed) < 0.45;
            let blind = if h(id, 6, 0, seed) < 0.35 { 0.15 + 0.6 * h(id, 8, 0, seed) } else { 0.0 };
            let y0 = STOREY + 0.85;
            inside(Opening { x0: c - 0.5 * ww, x1: c + 0.5 * ww, y0, y1: y0 + wh, depth: 0.2, fill: Fill::Window { cols: if ww > 2.0 { 3 } else { 2 }, transom: 0.4, frame: [0.13, 0.13, 0.14], depth: 5.0, sill_h: 0.85, lit, blind, stair: false }, id })
        }
    }
}

/// A sign fixed to the face round (s, y): its rectangle, its text's index in `SIGNS`.
fn sign_at(f: &Face, s: f32, y: f32) -> Option<(f32, f32, f32, f32, usize)> {
    let w = words();
    let place = |idx: usize, cx: f32, cy: f32| -> Option<(f32, f32, f32, f32, usize)> {
        let l = w.signs.get(idx)?;
        let (hw, hh) = (0.5 * l.width_m + 0.08, 0.5 * l.height_m + 0.05);
        // (only a sign that fits under the coping: on a wall lower than a storey, the low stand's back wall, one over
        // a door ran off the wall's top)
        if cy + hh + 0.05 > f.height - COPING_M {
            return None;
        }
        (s > cx - hw - 0.05 && s < cx + hw + 0.05 && y > cy - hh - 0.05 && y < cy + hh + 0.05).then_some((cx - hw, cx + hw, cy - hh, cy + hh, idx))
    };
    // (a sign over a door stands clear over its bulkhead lamp, its panel's foot 0.1 m over the lamp's top)
    let over = |idx: usize, cx: f32, door_top: f32| -> Option<(f32, f32, f32, f32, usize)> {
        let l = w.signs.get(idx)?;
        place(idx, cx, door_top + LAMP_UP + LAMP_HH + 0.10 + 0.5 * l.height_m + 0.05)
    };
    match f.kind {
        FaceKind::TowerFront => {
            // its name beside the door at eye height, its panel clear of the door's frame and the tower's corner; a
            // name too long for that is over the door
            let idx = if h(1, 9, 0, f.seed) < 0.5 { 0 } else { 1 };
            let l = w.signs.get(idx)?;
            let c = 0.5 * f.width;
            let cx = (c + 0.75 + 0.5 * l.width_m + 0.1).min(f.width - 0.5 * l.width_m - 0.2);
            if cx - 0.5 * l.width_m - 0.08 >= c + TOWER_DOOR_HW + 0.15 {
                place(idx, cx, 1.75)
            } else {
                over(idx, c, TOWER_DOOR_TOP)
            }
        }
        FaceKind::TowerSide => {
            let bay = 3.6;
            let b = ((s - 1.2) / bay).floor();
            if b < 0.0 || y > STOREY {
                return None;
            }
            let bi = b as i32;
            let c = 1.2 + (b + 0.5) * bay;
            if bi.rem_euclid(3) != 1 || c + 0.9 > f.width - 0.6 {
                return None;
            }
            // over a door: what it is
            let idx = [1usize, 3, 2, 9, 10][(h(bi, 9, 0, f.seed) * 5.0) as usize % 5];
            over(idx, c, DOOR_TOP)
        }
        FaceKind::Facade => {
            if y > STOREY {
                return None;
            }
            let module = 7.8;
            let mi = (s / module).floor();
            let im = mi as i32;
            let t = h(im, 3, 0, 61 ^ f.seed);
            let c = mi * module + 0.5 * module;
            if t < 0.35 {
                // the block over its doors
                over(5 + (im.rem_euclid(3)) as usize, c, DOOR_TOP)
            } else if t < 0.6 {
                place(11 * (h(im, 9, 0, f.seed) < 0.5) as usize, c, 2.65)
            } else if t < 0.75 {
                over(4, c - 1.9, TOILET_DOOR_TOP)
            } else {
                None
            }
        }
    }
}

/// The downpipes' places along a face (s), each from the top to the foot.
fn downpipe_near(f: &Face, s: f32) -> Option<f32> {
    match f.kind {
        FaceKind::TowerFront => None,
        FaceKind::TowerSide => {
            let p = 0.35 + 3.6 * 3.0 * ((s - 0.35) / 10.8).round();
            (p > 0.0 && p < f.width - 0.2 && (s - p).abs() < 0.3).then_some(p)
        }
        FaceKind::Facade => {
            let p = 7.8 * 2.0 * ((s - 0.25) / 15.6).round() + 0.25;
            (p > 0.0 && p < f.width && (s - p).abs() < 0.3).then_some(p)
        }
    }
}

/// The proud bands that may lie near `y` on face `f`: (bottom, top, how far proud, the plinth): the tower's plinth,
/// the nearest string course, the coping.
fn bands_near(f: &Face, y: f32) -> impl Iterator<Item = (f32, f32, f32, bool)> {
    let course = match f.kind {
        FaceKind::Facade => FACADE_COURSES.iter().copied().min_by(|a, b| (a - y).abs().total_cmp(&(b - y).abs())),
        _ => {
            let k = (y / STOREY).round().max(1.0);
            let c = k * STOREY;
            (c < f.height - 1.5).then_some(c)
        }
    };
    let plinth = (f.kind != FaceKind::Facade).then_some((0.0, PLINTH_M, PLINTH_PROUD, true));
    plinth.into_iter().chain(course.map(|c| (c, c + COURSE_M, COURSE_PROUD, false))).chain([(f.height - COPING_M, f.height, COPING_PROUD, false)])
}

/// The heights of the ledges over the face's foot that shade the brick under them: (height of the ledge's underside,
/// how far it stands proud).
fn ledge_above(f: &Face, y: f32) -> Option<(f32, f32)> {
    let top = (f.height - COPING_M, COPING_PROUD);
    let course = match f.kind {
        FaceKind::Facade => FACADE_COURSES.iter().copied().find(|c| *c > y),
        _ => tower_courses(f.height).find(|c| *c > y),
    };
    match course {
        Some(c) if c < top.0 => Some((c, COURSE_PROUD)),
        _ => (y < top.0).then_some(top),
    }
}

/// The light a face is lit by: the irradiance on a face of normal `n` (the face's frame: along, up, out) and the
/// radiance a mirror sees along `r` (the face's frame), and the stadium's lit units at night (`night`, 0 by day).
pub(crate) struct Light<'a> {
    pub e: &'a dyn Fn([f32; 3]) -> [f32; 3],
    pub mirror: &'a dyn Fn([f32; 3]) -> [f32; 3],
    pub night: f32,
}

/// The brick at (s, y) on face `f`: the building kit's bricks, weathered by the kit's grime from the sills, the
/// courses and the coping, and the splash at the foot.
fn brick(f: &Face, s: f32, y: f32, foot: f32, open: Option<&Opening>) -> [f32; 3] {
    let bare = Weather { side: Side::Wall, seam_m: y.max(0.3), top_m: (f.height - y).max(0.0), amount: 0.0, open_m: f32::INFINITY, mouths: [(f32::INFINITY, 0.0); 4], uneven: 0.0, look: (0.0, 0.0), dew: 0.0, rain: 0.0, barrel: None };
    let base = vec3f(f.base[0], f.base[1], f.base[2]);
    let c = surface(RoomMaterial::Brick, base, s, y, foot, &bare, f.seed).albedo;
    let mut c = [c.x, c.y, c.z];
    // the grime: from the coping and the courses, streaks of a wet wall hanging down; under a sill, its ends' runs
    let mut cov = 0.0f32;
    let (dc, _) = curtain(s, f.height - COPING_M - y, foot, 0.9, 2.6, 0.55, true, f.seed ^ 78);
    cov = cov.max(dc);
    if let Some((ly, _)) = ledge_above(f, y) {
        if ly < f.height - COPING_M {
            let (d, _) = curtain(s + 31.0 * ly, ly - y, foot, 0.7, 0.9, 0.35, true, f.seed ^ 79);
            cov = cov.max(0.8 * d);
        }
    }
    if let Some(o) = open {
        if let Fill::Window { .. } = o.fill {
            if s > o.x0 - 0.15 && s < o.x1 + 0.15 && y < o.y0 - 0.08 {
                let (d, near) = curtain(s, o.y0 - 0.08 - y, foot, 0.25, 1.1, 0.7, true, f.seed ^ (o.id as u32).wrapping_mul(7919));
                // (the sill's ends run the most)
                let ends = 0.6 + 0.4 * (1.0 - smooth(0.0, 0.25, (s - o.x0).min(o.x1 - s).abs()));
                cov = cov.max(d * ends * (0.7 + 0.3 * near));
            }
        }
    }
    let k = 1.0 - 0.6 * cov;
    c = sc3(c, k);
    // the splash and dirt at the foot, a ragged top 0.3-0.7 m up, darkest at the ground
    let ft = 0.45 + 0.2 * gl(s, 0.0, 1.6, foot, f.seed ^ 0x3f) + 0.08 * gl(s, 0.0, 0.35, foot, f.seed ^ 0x40);
    let splash = (1.0 - smooth(ft - 0.25 - foot, ft + 0.05 + foot, y)) * (1.0 - 0.5 * (y / ft).clamp(0.0, 1.0));
    c = sc3(c, 1.0 - 0.45 * splash);
    // a damp wall's broad mottle
    sc3(c, 1.0 + 0.06 * fbm(s, y, 2.5, 3, foot, f.seed ^ 0x51))
}

/// The share of the light a point of the brick gets under a ledge (its shade falls a few times its depth down).
fn ledge_shade(f: &Face, y: f32, foot: f32) -> f32 {
    match ledge_above(f, y) {
        Some((ly, proud)) => {
            let d = ly - y;
            let w = 2.5 * proud + 0.5 * foot;
            0.55 + 0.45 * smooth(0.0, w, d)
        }
        None => 1.0,
    }
}

/// The face `f` at (s, y) for a look `d` (unit, the face's frame: along, up, out; its out part negative) at footprint
/// `foot` (m): its radiance (scene units).
pub(crate) fn radiance(f: &Face, s: f32, y: f32, d: [f32; 3], foot: f32, light: &Light) -> [f32; 3] {
    let open = opening_at(f, s, y, foot.max(0.3));
    let mut sum = [0.0f32; 3];
    let mut left = 1.0f32;
    // an opening: its share of the footprint, the reveal and what fills it
    if let Some(o) = open.as_ref() {
        let inside = span(s, o.x0, o.x1, foot) * span(y, o.y0, o.y1, foot);
        if inside > 0.0 {
            let c = opening(f, o, s, y, d, foot, light);
            sum = add3(sum, c, inside);
            left -= inside;
        }
    }
    if left <= 1.0e-4 {
        return sum;
    }
    // the plinth, the string courses and the coping standing proud of the brick: their fronts, and the underside a
    // look from below meets (the top a look from above meets) as a strip under (over) each, as deep as the look's
    // slope makes the ledge; all box-filtered (drawn as the wall's, not met as boxes: a 15 cm course 60 m off is a
    // texel and a half, and an opaque box takes one hit a texel, its edges in stair steps)
    let slope = d[1] / (-d[2]).max(0.05);
    let pi = std::f32::consts::PI;
    for (y0, y1, proud, plinth) in bands_near(f, y) {
        let (under, over) = ((proud * slope).max(0.0), (-proud * slope).max(0.0));
        if y < y0 - under - foot || y > y1 + over + foot {
            continue;
        }
        let front = span(y, y0, y1, foot);
        let us = if under > 0.0 { span(y, y0 - under, y0, foot) } else { 0.0 };
        let ts = if over > 0.0 { span(y, y1, y1 + over, foot) } else { 0.0 };
        let alb = if plinth {
            // engineering brick: blue-black, hard-fired, the kit's bond
            let bare = Weather { side: Side::Wall, seam_m: y.max(0.3), top_m: 1.0, amount: 0.0, open_m: f32::INFINITY, mouths: [(f32::INFINITY, 0.0); 4], uneven: 0.0, look: (0.0, 0.0), dew: 0.0, rain: 0.0, barrel: None };
            let c = surface(RoomMaterial::Brick, vec3f(0.11, 0.095, 0.095), s, y, foot, &bare, f.seed ^ 0x91).albedo;
            [c.x, c.y, c.z]
        } else {
            // reconstituted stone, its joints every metre, dirt washed down its face
            let joint = 1.0 - 0.3 * span((s + 0.5).rem_euclid(1.0), 0.0, 0.008, foot);
            sc3([0.44, 0.42, 0.38], joint * (1.0 + 0.1 * fbm(s, y, 0.6, 3, foot, f.seed ^ 0x93)) * (1.0 - 0.2 * smooth(0.0, 0.6, gl(s, 0.0, 0.4, foot, f.seed ^ 0x96))))
        };
        let shade = ledge_shade(f, y1 + 0.01, foot);
        let mut c = sc3(mul3(alb, (light.e)([0.0, 0.0, 1.0])), front * shade / pi);
        if us > 0.0 {
            c = add3(c, mul3(alb, (light.e)([0.0, -1.0, 0.0])), us * 0.8 / pi);
        }
        if ts > 0.0 {
            // (its top weathered dark, dirt lying on it)
            c = add3(c, mul3(sc3(alb, 0.75), (light.e)([0.0, 1.0, 0.0])), ts / pi);
        }
        // (its share is what the opening before it left: a door's jamb over the plinth is the door's on one side of the
        // footprint and the plinth's on the other, never both whole)
        let all = front + us + ts;
        let k = all.min(left);
        if all > 0.0 {
            sum = add3(sum, c, k / all);
        }
        left -= k;
        if left <= 1.0e-4 {
            return sum;
        }
    }
    let e_wall = (light.e)([0.0, 0.0, 1.0]);
    let wall_shade = ledge_shade(f, y, foot);
    let mut alb = brick(f, s, y, foot, open.as_ref());
    let mut emit = [0.0f32; 3];
    let mut e = sc3(e_wall, wall_shade);
    // a sill under each window (reconstituted stone, 75 mm, 50 mm proud, past the jambs), its drip's shade under it,
    // and a soldier course over each head (the bricks on end)
    if let Some(o) = open.as_ref() {
        if let Fill::Window { .. } = o.fill {
            let (sx0, sx1) = (o.x0 - 0.08, o.x1 + 0.08);
            let ins = span(s, sx0, sx1, foot);
            if ins > 0.0 {
                let sill = ins * span(y, o.y0 - 0.075, o.y0, foot);
                let stone = sc3([0.46, 0.44, 0.40], 1.0 + 0.08 * fbm(s, y, 0.4, 3, foot, f.seed ^ 0x61));
                alb = mix3(alb, stone, sill);
                // (its top, seen from below, never; its front lit as the wall, a little more from above)
                let drip = ins * span(y, o.y0 - 0.075 - 0.07, o.y0 - 0.075, foot);
                e = sc3(e, 1.0 - 0.35 * drip);
                let sold = ins * span(y, o.y1, o.y1 + 0.225, foot);
                if sold > 0.0 {
                    let bare = Weather { side: Side::Wall, seam_m: 1.0, top_m: 1.0, amount: 0.0, open_m: f32::INFINITY, mouths: [(f32::INFINITY, 0.0); 4], uneven: 0.0, look: (0.0, 0.0), dew: 0.0, rain: 0.0, barrel: None };
                    let b = surface(RoomMaterial::Brick, vec3f(f.base[0] * 0.9, f.base[1] * 0.9, f.base[2] * 0.9), y - o.y1 + 0.3, s, foot, &bare, f.seed ^ 0x77).albedo;
                    alb = mix3(alb, [b.x, b.y, b.z], sold);
                }
            }
        }
        if let Fill::Door { leaves, .. } = o.fill {
            // a bulkhead lamp over the door: its diffuser, and its pool on the wall round it
            // (only where it fits under the coping: over a door in a wall lower than a storey, the low stand's back
            // wall, it sat in the coping, lit)
            let (lx, ly) = (0.5 * (o.x0 + o.x1), o.y1 + LAMP_UP);
            let fits = ly + LAMP_HH + 0.05 <= f.height - COPING_M;
            let on = fits && h(o.id, 21, 0, f.seed) < 0.9 && light.night > 0.0;
            let lamp = if fits { span(s, lx - 0.15, lx + 0.15, foot) * span(y, ly - LAMP_HH, ly + LAMP_HH, foot) } else { 0.0 };
            if lamp > 0.0 {
                alb = mix3(alb, [0.55, 0.55, 0.52], lamp);
                if on {
                    emit = add3(emit, [1.0, 0.97, 0.9], BULKHEAD_NITS * light.night * lamp);
                }
            }
            if on {
                // (a wall lamp lights the wall at a graze: its intensity toward a point r away along the wall, the lamp
                // 0.12 m out from it)
                let (dx, dy) = (s - lx, y - ly);
                let r2 = dx * dx + dy * dy + 0.0144;
                let down = if dy < 0.0 { 1.0 } else { 0.35 };
                let ew = BULKHEAD_CD * light.night * down * 0.12 / (r2 * r2.sqrt());
                e = add3(e, [1.0, 0.97, 0.9], ew);
            }
            let _ = leaves;
        }
    }
    // a sign fixed to the wall: its panel, its lettering, its border; the shade it casts under and beside it
    if let Some((x0, x1, y0, y1, idx)) = sign_at(f, s, y) {
        let ins = span(s, x0, x1, foot) * span(y, y0, y1, foot);
        let shadow = span(s, x0 + 0.02, x1 + 0.02, foot) * span(y, y0 - 0.03, y0, foot);
        e = sc3(e, 1.0 - 0.35 * shadow * (1.0 - ins));
        if ins > 0.0 {
            let style = SIGNS[idx].1;
            let (panel, ink) = match style {
                0 => ([0.03, 0.10, 0.42], [0.85, 0.85, 0.83]),
                1 => ([0.80, 0.80, 0.77], [0.03, 0.05, 0.20]),
                _ => ([0.02, 0.36, 0.13], [0.85, 0.85, 0.83]),
            };
            let l = &words().signs[idx];
            let (cx, cy) = (0.5 * (x0 + x1), 0.5 * (y0 + y1));
            let t = l.cover(s - cx + 0.5 * l.width_m, y - cy + 0.5 * l.height_m, foot);
            // (a thin border in the ink's colour, 15 mm in)
            let border = 1.0 - span(s, x0 + 0.015, x1 - 0.015, foot) * span(y, y0 + 0.015, y1 - 0.015, foot);
            let dirt = 1.0 - 0.15 * smooth(0.0, 1.0, (y1 - y) / (y1 - y0)) * (0.5 + 0.5 * gl(s, y, 0.3, foot, f.seed ^ 0x99));
            let sc = sc3(mix3(panel, ink, t.max(0.8 * border)), dirt);
            alb = mix3(alb, sc, ins);
        }
    }
    // a downpipe: a cast pipe 110 mm across standing 40 mm off the wall, its brackets every 1.8 m; lit round its
    // curve, its shade on the wall either side
    if let Some(p) = downpipe_near(f, s) {
        let r = 0.055;
        let x = s - p;
        let cover = span(s, p - r, p + r, foot);
        let near = span(s, p - r - 0.05, p + r + 0.05, foot);
        e = sc3(e, 1.0 - 0.3 * (near - cover).max(0.0));
        if cover > 0.0 && y < f.height - COPING_M {
            let sn = (x / r).clamp(-1.0, 1.0) * (1.0 - smooth(r, 3.0 * r, foot));
            let n = [sn, 0.0, (1.0 - sn * sn).max(0.0).sqrt()];
            let ep = (light.e)(n);
            let bracket = span(y.rem_euclid(1.8), 0.0, 0.05, foot);
            let pipe = sc3([0.10, 0.10, 0.105], 1.0 + 0.4 * bracket);
            let c = mul3(pipe, ep);
            sum = add3(sum, c, left * cover / std::f32::consts::PI);
            left *= 1.0 - cover;
        }
    }
    let c = [alb[0] * e[0] / pi + emit[0], alb[1] * e[1] / pi + emit[1], alb[2] * e[2] / pi + emit[2]];
    add3(sum, c, left)
}

/// An opening at (s, y) for the look `d`: the reveal's faces the look meets before the glass or the door's plane, then
/// the frame and what fills it.
fn opening(f: &Face, o: &Opening, s: f32, y: f32, d: [f32; 3], foot: f32, light: &Light) -> [f32; 3] {
    let pi = std::f32::consts::PI;
    let din = (-d[2]).max(0.05);
    let (a, b) = (d[0] / din, d[1] / din);
    let r = o.depth;
    // the reveal's bands on the opening: a jamb where the look reaches the side before the depth, the head (looking up)
    // or the reveal's floor (looking down)
    let jamb = if a > 0.0 { span(s, o.x1 - r * a, o.x1, foot) } else { span(s, o.x0, o.x0 - r * a, foot) };
    let headb = if b > 0.0 { span(y, o.y1 - r * b, o.y1, foot) } else { span(y, o.y0, o.y0 - r * b, foot) };
    // (where both, the one the look reaches first)
    let (zs, zy) = (if a > 0.0 { (o.x1 - s) / a } else if a < 0.0 { (o.x0 - s) / a } else { f32::INFINITY }, if b > 0.0 { (o.y1 - y) / b } else if b < 0.0 { (o.y0 - y) / b } else { f32::INFINITY });
    let both = jamb * headb;
    let (js, hs) = if zs < zy { (jamb, headb - both) } else { (jamb - both, headb) };
    let fill_share = (1.0 - js - hs).max(0.0);
    let mut out = [0.0f32; 3];
    // the reveal's faces: brick, in the reveal's own shade
    let open_k = ((o.x1 - o.x0) / (o.x1 - o.x0 + 2.0 * r) * (o.y1 - o.y0) / (o.y1 - o.y0 + 2.0 * r)).sqrt();
    if js > 0.0 {
        let n = [if a > 0.0 { -1.0 } else { 1.0 }, 0.0, 0.0];
        let alb = brick(f, y * 0.37 + s, y, foot, None);
        let e = (light.e)(n);
        out = add3(out, mul3(alb, e), js * open_k / pi);
    }
    if hs > 0.0 {
        let n = [0.0, if b > 0.0 { -1.0 } else { 1.0 }, 0.0];
        // (the head's soffit is the lintel's concrete; the reveal's floor under a window is the sill's inner stone)
        let alb = if b > 0.0 { [0.36, 0.35, 0.33] } else { [0.42, 0.40, 0.37] };
        let e = (light.e)(n);
        out = add3(out, mul3(alb, e), hs * open_k / pi);
    }
    if fill_share <= 0.0 {
        return out;
    }
    // the fill's plane at the reveal's depth: the point the look reaches there
    let (gs, gy) = (s + r * a, y + r * b);
    let (fx, fy) = (gs - o.x0, gy - o.y0);
    let (w, hh) = (o.x1 - o.x0, o.y1 - o.y0);
    // the head's shade on the fill: its top a reveal's depth down in the reveal's shade
    let shade = open_k * (0.6 + 0.4 * smooth(0.0, 1.2 * r + foot, o.y1 - gy));
    let e_out = sc3((light.e)([0.0, 0.0, 1.0]), shade);
    let c = match o.fill {
        Fill::Door { leaves, colour } => {
            // the frame (60 mm), the leaves' meeting stile, a kick plate, a push bar's shade; the steel a little glossy
            let frame = 1.0 - span(fx, 0.06, w - 0.06, foot) * span(fy, -1.0, hh - 0.06, foot);
            let meet = if leaves == 2 { span(fx, 0.5 * w - 0.012, 0.5 * w + 0.012, foot) } else { 0.0 };
            let kick = span(fy, 0.0, 0.25, foot);
            let bar = span(fy, 1.0, 1.06, foot) * span(fx, 0.15, w - 0.15, foot);
            let wear = 1.0 + 0.12 * fbm(fx, fy, 0.5, 3, foot, f.seed ^ (o.id as u32)) - 0.25 * smooth(0.6, 0.0, fy);
            let leaf = sc3(colour, wear * (1.0 - 0.5 * bar));
            let alb = mix3(mix3(leaf, [0.32, 0.33, 0.34], kick * 0.7), sc3(colour, 0.7), frame.max(meet));
            let refl = (light.mirror)([d[0], d[1], -d[2]]);
            add3(sc3(mul3(alb, e_out), 1.0 / pi), refl, 0.03)
        }
        Fill::Shutter => {
            // a roller shutter's slats (80 mm), galvanised, its guides either side, dirt toward the foot
            let slat = 0.75 + 0.25 * pulse(fy, 0.0, 0.05, 0.08, foot);
            let guide = 1.0 - span(fx, 0.07, w - 0.07, foot);
            let alb = sc3(mix3([0.40, 0.41, 0.42], [0.22, 0.22, 0.23], guide), slat * (1.0 - 0.25 * smooth(0.5, 0.0, fy)));
            sc3(mul3(alb, e_out), 1.0 / pi)
        }
        Fill::Louvre => {
            let blade = 0.55 + 0.45 * pulse(fy, 0.0, 0.06, 0.1, foot);
            sc3(mul3(sc3([0.22, 0.22, 0.21], blade), e_out), 1.0 / pi)
        }
        Fill::Window { cols, transom, frame, depth, sill_h, lit, blind, stair } => {
            // the frame (55 mm all round), the mullions between the panes, the transom; the glass inside them
            let fw = 0.055;
            let mut glass = span(fx, fw, w - fw, foot) * span(fy, fw, hh - fw, foot);
            let pane = (w - 2.0 * fw) / cols as f32;
            for k in 1..cols {
                let m = fw + k as f32 * pane;
                glass *= 1.0 - span(fx, m - 0.03, m + 0.03, foot);
            }
            if transom > 0.0 {
                let ty = hh - transom;
                glass *= 1.0 - span(fy, ty - 0.03, ty + 0.03, foot);
            }
            let frame_c = sc3(mul3(frame, e_out), 1.0 / pi);
            let mut c = sc3(frame_c, 1.0 - glass);
            if glass > 0.0 {
                // the glass: Fresnel's mirror of what lies along the mirrored look, and the room behind it
                let cos = din.clamp(0.0, 1.0);
                let fr = 0.04 + 0.96 * (1.0 - cos).powi(5);
                let refl = (light.mirror)([d[0], d[1], -d[2]]);
                let room = room(f, o, gs, gy, a, b, depth, sill_h, lit, blind, stair, foot, light, e_out);
                let g = add3(sc3(refl, fr), room, 0.78 * (1.0 - fr));
                c = add3(c, g, glass);
            }
            c
        }
    };
    add3(out, c, fill_share)
}

/// The room behind a window, met through the glass at (gs, gy) by a look of slopes (a, b) per metre in: a box from a
/// little past the jambs, from its floor `sill_h` under the sill to 2.7 m over it, `depth` deep (interior mapping);
/// its planes lit by its ceiling's panel when it is `lit` at night, else by the light through its windows; a blind
/// down from the head to a share `blind` of the height; a stair's flights across its back wall.
#[allow(clippy::too_many_arguments)]
fn room(f: &Face, o: &Opening, gs: f32, gy: f32, a: f32, b: f32, depth: f32, sill_h: f32, lit: bool, blind: f32, stair: bool, foot: f32, light: &Light, e_out: [f32; 3]) -> [f32; 3] {
    let pi = std::f32::consts::PI;
    let (rx0, rx1) = (o.x0 - 0.8, o.x1 + 0.8);
    let (ry0, ry1) = (o.y0 - sill_h, o.y0 - sill_h + 2.7);
    let night = light.night;
    let on = lit && night > 0.0;
    // its lamp: a ceiling panel over the room's middle 0.4 of its depth in, its light falling off as a panel's does
    // (cos down from it, cos onto the plane, the inverse square), the room's own bounce as an even share; a stair's
    // cool fluorescent, a lounge's warm white, an office's neutral one. Unlit, a share of the light outside the window.
    let tint = if stair { [1.0, 0.97, 0.92] } else if h(o.id, 33, 0, f.seed) < 0.6 { [1.0, 0.82, 0.62] } else { [1.0, 0.93, 0.84] };
    let (lx, ly, lz) = (0.5 * (o.x0 + o.x1), ry1 - 0.03, 0.4 * depth);
    let lamp_e = |p: [f32; 3], n: [f32; 3]| -> [f32; 3] {
        if !on {
            return sc3(e_out, 0.06 * (0.5 + 0.5 * n[2].abs()));
        }
        let v = [lx - p[0], ly - p[1], lz - p[2]];
        let d2 = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).max(0.05);
        let d = d2.sqrt();
        let cl = (v[1] / d).max(0.0);
        let cs = ((n[0] * v[0] + n[1] * v[1] + n[2] * v[2]) / d).max(0.0);
        sc3(tint, (ROOM_LUX * 3.6 * cl * cs / d2 + 0.25 * ROOM_LUX) * night)
    };
    let lux = |k: f32| if on { sc3(tint, ROOM_LUX * k * night) } else { sc3(e_out, 0.06 * k) };
    // the blind, just behind the glass
    if blind > 0.0 {
        let by = o.y1 - blind * (o.y1 - o.y0);
        let cov = span(gy, by, o.y1 + 1.0, foot);
        if cov > 0.999 {
            let alb = [0.62, 0.60, 0.55];
            let behind = if on { sc3(lux(1.0), 0.35 / pi) } else { [0.0; 3] };
            return add3(sc3(mul3(alb, e_out), 0.25 / pi), behind, 1.0);
        }
    }
    let tz = depth;
    let ts = if a > 0.0 { (rx1 - gs) / a } else if a < 0.0 { (rx0 - gs) / a } else { f32::INFINITY };
    let ty = if b > 0.0 { (ry1 - gy) / b } else if b < 0.0 { (ry0 - gy) / b } else { f32::INFINITY };
    let t = tz.min(ts).min(ty).max(0.0);
    let (ps, py) = (gs + a * t, gy + b * t);
    let foot_in = foot + 0.002 * t;
    let (alb, n, panel) = if t == tz {
        // the back wall: painted block (a stair's cream), a stair's flight rising across it, a door or a notice
        let mut c = if stair { [0.62, 0.58, 0.47] } else { [0.56, 0.54, 0.50] };
        if stair {
            let flight = span((py - ry0) - 0.55 * (ps - rx0), 0.9, 1.25, foot_in);
            c = mix3(c, [0.30, 0.30, 0.29], flight);
            let rail = span((py - ry0) - 0.55 * (ps - rx0), 1.95, 2.0, foot_in);
            c = mix3(c, [0.08, 0.08, 0.08], rail);
        } else {
            let id = o.id;
            let pin = h(id, 31, 0, f.seed);
            let dx = rx0 + (0.2 + 0.6 * pin) * (rx1 - rx0);
            c = mix3(c, [0.75, 0.72, 0.62], span(ps, dx, dx + 0.6, foot_in) * span(py, ry0 + 1.3, ry0 + 1.9, foot_in));
        }
        (c, [0.0, 0.0, -1.0], 0.0)
    } else if t == ts {
        ([0.55, 0.53, 0.49], [if a > 0.0 { -1.0 } else { 1.0 }, 0.0, 0.0], 0.0)
    } else if b > 0.0 {
        // the ceiling: tiles, and the panel in the middle
        let cx = 0.5 * (o.x0 + o.x1);
        let p = span(ps, cx - 0.3, cx + 0.3, foot_in) * span(t, 0.4 * depth - 0.3, 0.4 * depth + 0.3, foot_in);
        ([0.70, 0.70, 0.68], [0.0, -1.0, 0.0], p)
    } else {
        // the floor: a dark carpet or a stair's concrete
        (if stair { [0.30, 0.30, 0.29] } else { [0.16, 0.15, 0.15] }, [0.0, 1.0, 0.0], 0.0)
    };
    let mut c = sc3(mul3(alb, lamp_e([ps, py, t], n)), 1.0 / pi);
    if on && panel > 0.0 {
        c = add3(c, tint, PANEL_NITS * night * panel);
    }
    // (the blind's lower edge seen in part)
    if blind > 0.0 {
        let by = o.y1 - blind * (o.y1 - o.y0);
        let cov = span(gy, by, o.y1 + 1.0, foot);
        let alb = [0.62, 0.60, 0.55];
        let bc = add3(sc3(mul3(alb, e_out), 0.25 / pi), if on { sc3(lux(1.0), 0.35 / pi) } else { [0.0; 3] }, 1.0);
        c = mix3(c, bc, cov);
    }
    c
}
