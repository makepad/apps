//! The cathedral's stone as albedo patterns in metres on each surface, seen at a footprint `foot` (what a texel
//! covers there): coursed ashlar for the walls and piers, voussoirs on the arches, flag stones on the floor, the vault's
//! plastered webs.
//!
//! Coursed stone is laid as masons lay it, so the courses are read in world height wherever they appear: a bed joint on
//! a pier lines up with the one in the wall behind it, within the few millimetres the wall's joints wander. Courses
//! and blocks are not ruled: each bed joint and each head joint sits up to 0.06 of a course or 0.30 of a block off its
//! grid, so courses run about 0.25 to 0.31 m high and blocks about 0.29 to 1.15 m long. A block's tone is within 8 %
//! of its neighbour's, enough that the eye counts the stones; what varies over a wall comes from the building
//! (`weathered`): runs of damp hanging from the openings' sills, the ledges and the walls' top, dust settled in
//! streaks, grime where the stone is sheltered, damp low on the walls.
//!
//! These are the cathedral's own beside room_material.rs `bond`: a bond lays blocks of one length in each course
//! (bricks), these vary every block's length and every course's height, and keeping the room's brick untouched keeps
//! every existing map bit for bit. Every detail fades to its mean as the footprint passes it (patterns.rs `lod`; a
//! joint by its own box filter, `line`), so a far wall is its mean colour and never shimmers.

use makepad_draw::*;

use crate::noise::{fbm3_frac_full, hash3_u32};
use crate::patterns::{fbm, gl, gn, h01, lod, smooth};

/// The walls' stone: a pale limestone cleaned of its soot, a light grey with a pink cast, reflecting about 0.55 (a
/// cleaned Caen or Bath limestone reflects 0.5 to 0.6; iron in the bed gives some limestones and the pale sandstones a
/// rosy grey). The reference's stone reads about 1.33 red and 0.82 blue to its green in the shade, in the open and in
/// the light alike (the pink of 1.44 and more round her sunlit lancets is her air's). The light a room of it holds is
/// warmer than its stone: the sun's through warm glass, and the bounce, which carries 40 % of the open stone's light
/// and 60 % of the vault's, deepens the stone's own cast at every bounce (by channel R / (1 - R): about 1.27 times the
/// light that enters, for a stone of 1.14 red, which read brown, 1.45 red and 0.72 blue, beside hers). So the stone
/// itself is a near grey, about 1.08 red and 1.03 blue: the bounce makes it hers (stage 10, measured beside her bar).
pub const STONE: Vec3f = vec3f(0.585, 0.543, 0.557);
/// The floor's flags: the same stone worn and walked dirty, darker than the walls, about 0.37.
pub const FLAG: Vec3f = vec3f(0.395, 0.372, 0.386);
/// The vault's webs: lime over rubble limewashed the stone's grey, a shade under the walls.
pub const PLASTER: Vec3f = vec3f(0.537, 0.508, 0.526);
/// A joint as the eye sees it: lime mortar a shade under the stone, set back about a centimetre behind the arrises,
/// so its groove sees about 0.4 of the room the face sees (a slot as deep as it is wide) and reads as a dark line.
const JOINT: Vec3f = vec3f(0.204, 0.194, 0.202);
/// The courses' height: fine ashlar, as the reference's (about 22 courses to a bay's width, 0.27 m against our 6 m
/// bay), and the blocks' mean length (about two and a half courses: her blocks run 0.6 to 1.2 m).
const COURSE: f32 = 0.28;
const BLOCK: f32 = 0.72;

fn mul3(a: Vec3f, b: Vec3f) -> Vec3f {
    vec3f(a.x * b.x, a.y * b.y, a.z * b.z)
}

fn mix3(a: Vec3f, b: Vec3f, t: f32) -> Vec3f {
    a + (b - a) * t
}

/// A stone's face where a texel meets it: its albedo, and how its face leans off the surface's plane (slopes along
/// `u` and up `v`, the units the patterns are read in): a stone set a little skew in its bed, a rounded arris
/// catching the light. light.rs bends the shading normal by it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Face {
    pub albedo: Vec3f,
    pub tilt: [f32; 2],
}

/// A block of laid stone where a point meets it: its hash, the distance in from its nearest joint, which way that
/// joint lies (a unit step in (u, v) out of the block) and how far in from the other joint at that corner (for a
/// broken corner).
struct Block {
    h: u32,
    e: f32,
    side: [f32; 2],
    corner: f32,
}

/// How far a bed or head joint wanders off its line (m) along `t` metres: joints are laid by hand, not ruled.
fn wander(t: f32, row: f32, seed: u32) -> f32 {
    0.004 * gn(t / 0.7, row * 1.37, seed ^ 59)
}

/// The course under the height `v` at `u` along, courses `course` high with each bed joint up to `jc` of that off its
/// grid and wandering along its length: the course's number and its lower and upper beds there.
fn course_at(u: f32, v: f32, course: f32, jc: f32, seed: u32) -> (f32, f32, f32) {
    let bed = |r: f32| r * course + jc * course * (2.0 * h01(hash3_u32(r as i32, 0, 60, seed), 1) - 1.0) + wander(u, r, seed);
    // each bed is read once (a bed's wander is a noise read)
    let mut row = (v / course).floor();
    let (mut b0, mut b1) = (bed(row), bed(row + 1.0));
    if v < b0 {
        row -= 1.0;
        (b0, b1) = (bed(row), b0);
    } else if v >= b1 {
        row += 1.0;
        (b0, b1) = (b1, bed(row + 1.0));
    }
    (row, b0, b1)
}

/// The nearest of a block's four joints, from the distances in from its lower and upper bed and its left and right
/// heads.
fn nearest(h: u32, b0: f32, b1: f32, a0: f32, a1: f32) -> Block {
    let (mut e, mut side) = (b0, [0.0, -1.0]);
    if b1 < e {
        (e, side) = (b1, [0.0, 1.0]);
    }
    if a0 < e {
        (e, side) = (a0, [-1.0, 0.0]);
    }
    if a1 < e {
        (e, side) = (a1, [1.0, 0.0]);
    }
    Block { h, e, side, corner: b0.min(b1) + a0.min(a1) }
}

/// The block under (`u` along, `v` up) of coursed stone, courses `course` high and blocks `block` long, each joint
/// set off its grid by up to `jc` (beds) and `jb` (heads) of the grid either way and wandering a few millimetres.
fn coursed(u: f32, v: f32, course: f32, block: f32, jc: f32, jb: f32, seed: u32) -> Block {
    let (row, b0, b1) = course_at(u, v, course, jc, seed);
    let uu = u + block * h01(hash3_u32(row as i32, 0, 61, seed), 2) + wander(v, row + 0.5, seed ^ 7);
    let head = |c: f32| c * block + jb * block * (2.0 * h01(hash3_u32(c as i32, row as i32, 62, seed), 3) - 1.0);
    let mut col = (uu / block).floor();
    let (mut a0, mut a1) = (head(col), head(col + 1.0));
    if uu < a0 {
        col -= 1.0;
        (a0, a1) = (head(col), a0);
    } else if uu >= a1 {
        col += 1.0;
        (a0, a1) = (a1, head(col + 1.0));
    }
    nearest(hash3_u32(col as i32, row as i32, 63, seed), v - b0, b1 - v, uu - a0, a1 - uu)
}

/// A block's own colour round 1: fine ashlar from one quarry, so a block's tone differs from its neighbour's by a few
/// percent (within 8 % either way, most within 4: enough that the eye counts the stones, as on the reference's walls),
/// one in eight from a darker bed, and its hue barely (a lean of a percent or two warmer or cooler): the colour that
/// varies over a wall is large and comes from the building (`weathered`), not from the blocks.
fn block_tint(h: u32) -> Vec3f {
    let bed = if h01(h, 10) < 0.125 { 0.93 } else { 1.0 };
    let tone = bed * (0.92 + 0.08 * (h01(h, 11) + h01(h, 13)));
    let lean = 0.015 * (2.0 * h01(h, 12) - 1.0);
    vec3f(1.0 + lean, 1.0, 1.0 - lean) * tone
}

/// The share of a footprint `foot` wide, its middle `d` from a joint's middle line, that the joint `w` wide covers:
/// the joint's box filter, so a joint thinner than the texel darkens it by the share it covers and no more, however
/// the texel falls on it.
fn line(d: f32, w: f32, foot: f32) -> f32 {
    let f = foot.max(2.0e-4);
    ((0.5 * w).min(d + 0.5 * f) - (-0.5 * w).max(d - 0.5 * f)).max(0.0) / f
}

/// How a hand-laid block lies (the Plaza's paving, engine/floor/src/kinds/plaza.rs: every unit its own small tilt,
/// about one in four set worse): most a few tenths of a degree off true, one in five up to two degrees skew in its
/// bed; one in four with its arrises rounded over 6 mm instead of 2, so they catch a wider line of light or shadow
/// (the face itself is not set forward or back). The face's leans along and up, and the arris's radius (m).
fn laid(h: u32, crooked: f32) -> ([f32; 2], f32) {
    let skew = if h01(h, 14) < 0.2 { crooked } else { 0.2 * crooked };
    let tilt = [skew * (2.0 * h01(h, 15) - 1.0), skew * (2.0 * h01(h, 16) - 1.0)];
    let proud = if h01(h, 17) < 0.25 { 0.006 } else { 0.002 };
    (tilt, proud)
}

/// Dressed stone round `base`: the block's tint, a tooled face with a mottle, its arrises rubbed a little paler and
/// rounded (the round leaning the face toward the joint), now and then a corner broken off into the joint; the joint
/// about `joint` wide (some a little narrower, some wider), its mortar set back in a dark groove. `spacing` is the
/// finer of the pattern's two spacings and `lines` how many joints a metre crosses on average (both ways): once the
/// footprint passes the spacing the joints are their mean share, `joint` times `lines`. Its face as the block lies
/// (`laid`).
fn dressed(base: Vec3f, b: &Block, u: f32, v: f32, foot: f32, joint: f32, spacing: f32, lines: f32, crooked: f32, seed: u32) -> Face {
    let kb = lod(2.0 * spacing, foot);
    let tint = mix3(vec3f(1.0, 1.0, 1.0), block_tint(b.h), kb);
    // the face: a slow mottle over the block, the stone's grain and the dirt in its pores (seen from across the nave
    // as a fine speckle), the fine tooling, a few pits
    let face = 1.0 + 0.08 * fbm(u, v, 0.4, 4, foot, seed ^ 70) + 0.07 * gl(u, v, 0.08, foot, seed ^ 75) + 0.05 * gl(u, v, 0.02, foot, seed ^ 71)
        - 0.12 * smooth(0.55, 0.85, gl(u, v, 0.006, foot, seed ^ 72));
    let w = joint * (0.75 + 0.5 * h01(b.h, 18));
    // one corner in six broken off along a ragged line, the mortar showing there: the joint's band, and all of the
    // break inside the ragged line (its share of the footprint, a filtered half plane)
    let chip = if h01(b.h, 19) < 0.17 { 0.03 + 0.012 * gl(u, v, 0.01, foot, seed ^ 74) } else { 0.0 };
    let broken = b.corner - chip;
    let e = b.e.min(broken);
    let worn = 1.0 + 0.06 * (1.0 - smooth(0.0, 0.012, e - 0.5 * w)) * lod(0.02, foot);
    let stone = mul3(base, tint) * (face * worn);
    let k = lod(spacing, foot);
    let mut near = line(e, w, foot);
    if chip > 0.0 {
        near = near.max(((0.5 * w - broken) / foot.max(2.0e-4) + 0.5).clamp(0.0, 1.0));
    }
    let j = k * near + (1.0 - k) * (joint * lines);
    // a bed joint's groove lies under the block over it, which shades it from the light coming down from the
    // windows; a head joint's opens sideways and is lighter; and some joints were pointed again nearly flush
    let deep = if b.side[1] != 0.0 { 1.0 } else { 0.55 };
    let depth = deep * (0.55 + 0.45 * h01(b.h, 20));
    let mortar = mix3(stone * 0.85, JOINT * (1.0 + 0.15 * gl(u, v, 0.01, foot, seed ^ 73)), depth);
    let albedo = mix3(stone, mortar, j);
    let (mut tilt, proud) = laid(b.h, crooked);
    tilt = [tilt[0] * kb, tilt[1] * kb];
    // the arris: the face rounds down toward the joint over the radius, faded once it is under the footprint
    let round = (1.0 - ((b.e - 0.5 * w) / proud).clamp(0.0, 1.0)) * lod(4.0 * proud, foot);
    Face { albedo, tilt: [tilt[0] + 0.8 * round * b.side[0], tilt[1] + 0.8 * round * b.side[1]] }
}

/// Coursed ashlar at (`u` along the wall, `v` up from the floor).
pub fn ashlar(u: f32, v: f32, foot: f32, seed: u32) -> Face {
    let b = coursed(u, v, COURSE, BLOCK, 0.06, 0.30, seed);
    dressed(STONE, &b, u, v, foot, 0.007, COURSE, 1.0 / COURSE + 1.0 / BLOCK, 0.035, seed)
}

/// An arch's voussoirs: wedges `along` (m round the arc) half a metre long, through the arch's depth.
pub fn voussoirs(along: f32, across: f32, foot: f32, seed: u32) -> Face {
    let mut b = coursed(across, along, 0.50, 3.0, 0.15, 0.0, seed ^ 5);
    // the voussoirs are courses up `along`; the face is drawn with `along` first, so the joint's side turns with it
    b.side = [b.side[1], b.side[0]];
    dressed(STONE, &b, along, across, foot, 0.007, 0.5, 1.0 / 0.5 + 1.0 / 3.0, 0.02, seed)
}

/// A pier's drums at `angle` (rad) round its axis and `v` up: courses in world height (as the wall's), each course
/// a ring of `DRUM_STONES` stones of uneven length with their own tones, the ring turned from course to course so
/// the vertical joints break as a mason sets them. The angle wraps on a joint (the first stone's is never moved),
/// so the wrap never shows as a seam in the stone's mottle.
pub fn drums(angle: f32, v: f32, foot: f32, seed: u32) -> Face {
    // the drum's radius for lengths round it (the cluster's mean), and the stones a course
    const R: f32 = 0.8;
    const DRUM_STONES: i32 = 9;
    let round = std::f32::consts::TAU * R;
    let len = round / DRUM_STONES as f32;
    let (row, b0, b1) = course_at(0.0, v, COURSE, 0.06, seed);
    let turn = h01(hash3_u32(row as i32, 0, 65, seed), 4);
    let uu = (angle / std::f32::consts::TAU + 0.5 + turn).fract() * round;
    let head = |c: i32| {
        let i = c.rem_euclid(DRUM_STONES);
        let jit = if i == 0 { 0.0 } else { 0.32 * (2.0 * h01(hash3_u32(i, row as i32, 66, seed), 5) - 1.0) };
        (c as f32 + jit) * len
    };
    let mut col = (uu / len).floor() as i32;
    if uu < head(col) {
        col -= 1;
    } else if uu >= head(col + 1) {
        col += 1;
    }
    let h = hash3_u32(col.rem_euclid(DRUM_STONES), row as i32, 63, seed);
    let b = nearest(h, v - b0, b1 - v, uu - head(col), head(col + 1) - uu);
    dressed(STONE, &b, uu, v, foot, 0.007, COURSE, 1.0 / COURSE + 1.0 / len, 0.03, seed ^ 3)
}

/// A member laid as a line of stones (a rib, a string course): at `along` metres, stones about `length` long
/// (each joint up to a third of that off its grid), each its own tone; `element` keeps members apart.
pub fn jointed(along: f32, across: f32, length: f32, foot: f32, element: u32, seed: u32) -> Face {
    let seed = seed ^ element.wrapping_mul(0x9e37_79b9);
    let (row, b0, b1) = course_at(across, along, length, 0.33, seed ^ 13);
    let h = hash3_u32(row as i32, element as i32, 64, seed);
    // the joints cross the member, so the nearest lies along it: the arris leans along `along`
    let b = Block { h, e: (along - b0).min(b1 - along), side: [if along - b0 < b1 - along { -1.0 } else { 1.0 }, 0.0], corner: 1.0 };
    dressed(STONE, &b, along, across, foot, 0.007, length, 1.0 / length, 0.02, seed ^ 9)
}

/// Flag stones on the floor at (`x`, `z`): courses across the nave 0.6 to 0.9 m, flags of uneven length, joints
/// filled dark; a few flags rocked or sunk (about one in four up to a degree and a half off level, as the Plaza's
/// slabs), the rest within a few tenths.
pub fn flags(x: f32, z: f32, foot: f32, seed: u32) -> Face {
    let b = coursed(x, z, 0.75, 0.80, 0.12, 0.35, seed ^ 11);
    let kb = lod(1.5, foot);
    let tone = 1.0 + kb * (0.30 * h01(b.h, 21) - 0.15);
    let lean = 1.0 + kb * (0.06 * h01(b.h, 22) - 0.03);
    let face = 1.0 + 0.10 * fbm(x, z, 0.5, 4, foot, seed ^ 80) + 0.06 * gl(x, z, 0.03, foot, seed ^ 81);
    let worn = 1.0 + 0.08 * (1.0 - smooth(0.0, 0.02, b.e)) * lod(0.04, foot);
    let stone = vec3f(FLAG.x * lean, FLAG.y, FLAG.z / lean) * (tone * face * worn);
    // the joints 8 mm wide, filled dark with the dirt the feet push into them
    let k = lod(0.75, foot);
    let j = k * line(b.e, 0.008, foot) + (1.0 - k) * 0.008 * (1.0 / 0.75 + 1.0 / 0.80);
    let skew = if h01(b.h, 23) < 0.25 { 0.026 } else { 0.005 };
    let tilt = [kb * skew * (2.0 * h01(b.h, 24) - 1.0), kb * skew * (2.0 * h01(b.h, 25) - 1.0)];
    Face { albedo: mix3(stone, vec3f(0.143, 0.146, 0.151), j), tilt }
}

/// The vault's plastered web at plan (`x`, `z`): lime over rubble, a slow mottle and faint lines of the stones under
/// it.
pub fn plaster(x: f32, z: f32, foot: f32, seed: u32) -> Face {
    let m = 1.0 + 0.08 * fbm(x, z, 1.5, 4, foot, seed ^ 90) + 0.03 * gl(x, z, 0.05, foot, seed ^ 91);
    Face { albedo: PLASTER * m, tilt: [0.0, 0.0] }
}

/// Oak: old, dark and dry, a brown barely warm.
const OAK: Vec3f = vec3f(0.115, 0.085, 0.06);
/// Wrought iron gone black, and the strap's width (m).
const IRON: Vec3f = vec3f(0.035, 0.033, 0.032);
const STRAP: f32 = 0.06;

/// A doorway's oak leaves at (`u` across from the doorway's axis, `v` up from its arch's springing): two leaves
/// meeting on the axis, each of upright boards 17 to 27 cm wide, the gaps between them dark, each board its own tone
/// with the oak's grain running up it; across each leaf three iron straps from its hinge side nearly to the meeting
/// stile, nailed every 12 cm, as the hinges of a church door are. Every detail fades to its mean as the footprint
/// passes it.
pub fn door(u: f32, v: f32, foot: f32, seed: u32) -> Face {
    let au = u.abs();
    // the boards from the meeting stile out, their widths uneven
    let w0 = 0.22;
    let mut i = (au / w0).floor();
    let edge = |k: f32| k * w0 + 0.05 * (2.0 * h01(hash3_u32(k as i32, (u < 0.0) as i32, 96, seed), 1) - 1.0) * (k > 0.0) as i32 as f32;
    if au < edge(i) {
        i -= 1.0;
    } else if au >= edge(i + 1.0) {
        i += 1.0;
    }
    let (a0, a1) = (edge(i), edge(i + 1.0));
    let h = hash3_u32(i as i32, (u < 0.0) as i32, 97, seed);
    let kb = lod(0.4, foot);
    let tone = 1.0 + kb * (0.24 * h01(h, 1) - 0.12);
    let grain = 1.0 + 0.12 * lod(0.02, foot) * gn(au / 0.006 + 13.0 * h01(h, 2), v / 0.5, seed ^ 98) + 0.06 * fbm(au, v, 0.3, 3, foot, seed ^ 99);
    let gap = (au - a0).min(a1 - au);
    let k = lod(0.3, foot);
    let dark = k * line(gap, 0.008, foot) + (1.0 - k) * 0.008 / w0;
    let wood = mix3(OAK * (tone * grain), OAK * 0.25, dark);
    // the straps: at three heights on each leaf, from its hinge side (1.8 m out) to 0.25 m from the meeting stile,
    // their nails' heads every 12 cm
    let ks = lod(0.15, foot);
    let mut strap = 0.0f32;
    for y in [-3.4f32, -1.7, 0.1] {
        let d = (v - y).abs();
        let along = smooth(0.2, 0.3, au) * (1.0 - smooth(1.70, 1.76, au));
        strap = strap.max(along * (ks * line(d, STRAP, foot) + (1.0 - ks) * STRAP * 3.0 / 4.2));
    }
    let nail = lod(0.05, foot) * (1.0 - smooth(0.006, 0.012, ((au / 0.12).fract() - 0.5).abs() * 0.12 + (v - (v / 1.7).round() * 1.7 - 0.1).abs())) * strap;
    let iron = mix3(IRON, IRON * 2.2, nail);
    Face { albedo: mix3(wood, iron, strap.min(1.0)), tilt: [0.0, 0.0] }
}

/// An opening's sill, where water and dust run down the wall under it: its height, how far it runs either side of
/// its opening's middle, how far that middle stands either side of its bay's (0: one opening in the bay's middle),
/// and the band of |x| the wall's face lies in under it.
#[derive(Clone, Copy, Debug)]
pub struct Sill {
    pub y: f32,
    pub half: f32,
    pub at: f32,
    pub x0: f32,
    pub x1: f32,
}

/// A sill of an opening in an end wall (a wall across the nave, its face at z = `face`, `far` if the room lies
/// toward -z of it): its height, how far it runs either side of the opening's axis, and that axis's x.
#[derive(Clone, Copy, Debug)]
pub struct EndSill {
    pub y: f32,
    pub half: f32,
    pub x: f32,
    pub far: bool,
    pub face: f32,
}

/// What the building weathers its stone by: the heights of the ledges that shelter the wall under them (the string
/// courses, the capitals' abaci), the sills of its openings in the side walls (one of each storey's, repeated every
/// bay `bay` long) and in the end walls (each its own), and the height the walls' tops reach (the vault's springing),
/// where the damp from the roof comes in. The string courses run along the nave's walls (their faces at x =
/// +-`face`) and across the end walls (at z = 0 and `length`), so the damp hangs from them only there.
#[derive(Clone, Debug)]
pub struct Weather {
    pub ledges: [f32; 3],
    pub sills: [Sill; 3],
    pub ends: Vec<EndSill>,
    pub bay: f32,
    pub top: f32,
    pub face: f32,
    pub length: f32,
}

/// Streaks running down a wall at `along` metres along it and `y` up, seen at `foot`: about 0..1, narrow (10 to 35
/// cm) and long (a metre and more), each its own length, gathered in loose groups a metre or so apart with bare
/// stone between. Each of the three scales fades as the footprint passes it (the streaks first, the groups last),
/// and the threshold widens by what has faded, so the mean stays where it is, about 0.11 (the widths are solved by a
/// Monte Carlo of this sum: 0.098 once the streaks are gone, 0.144 once the 0.35 m groups are, 0.193 for none).
fn streaks(along: f32, y: f32, foot: f32, seed: u32) -> f32 {
    const MEAN: f32 = 0.112;
    let (k1, k2, k3) = (lod(0.10, foot), lod(0.35, foot), lod(1.1, foot));
    if k3 <= 0.0 {
        return MEAN;
    }
    let mut s = 0.5 + 0.3 * k3 * gn(along / 1.1, y / 4.0, seed ^ 9);
    if k2 > 0.0 {
        s += 0.25 * k2 * gn(along / 0.35, y / 2.4, seed ^ 5);
    }
    if k1 > 0.0 {
        s += 0.3 * k1 * gn(along / 0.10, y / 1.5, seed);
    }
    let w = 0.098 * (1.0 - k1) + 0.046 * (1.0 - k2) + 0.049 * (1.0 - k3);
    smooth(0.55 - w, 0.85 + w, s)
}

/// A run of damp and dirt hanging `dy` under its source (a ledge, a sill, the wall's top) at `along` metres along it:
/// the source is cut into runs of 0.2 to 0.5 m, each its own length up to `len` (most short, a few long), and each
/// run into trickles a few centimetres wide that end at their own lengths, so its foot is a ragged fringe of streaks
/// and not a rounded edge; darkest at the source and thinning down. 0 above the source and past the run. Once the
/// footprint passes the trickles and then the runs their lengths fade to the mean one, so a far wall carries the
/// stain's mean band and never a flicker.
fn tongue(along: f32, dy: f32, len: f32, foot: f32, seed: u32) -> f32 {
    if dy <= 0.0 || dy >= len {
        return 0.0;
    }
    let r = 0.5 + 0.4 * gl(along, 0.0, 0.45, foot, seed) + 0.2 * gl(along, 3.1, 0.15, foot, seed ^ 3) + 0.3 * gl(along, 7.3, 0.035, foot, seed ^ 11);
    let r = r.clamp(0.05, 1.0);
    let t = dy / (len * r * r);
    (1.0 - smooth(0.25, 1.0, t)) * (1.0 - 0.6 * t.min(1.0))
}

/// The share of the stone the damp's stains (`weathered`) cover where they hang, as a far footprint reads them:
/// measured over the noise's one octave where they fade (0.33 at a footprint of 0.6 m to 0.38 at 1.25 m, their edges
/// widened with it; 0.31 near, with both octaves and sharp edges).
const STAIN_MEAN: f32 = 0.36;
/// How much of a stain is left between the streaks it runs down in (`streaks`, whose mean is 0.112).
const STREAK_LOW: f32 = 0.6;

/// The building's own weathering over the albedo `a` of stone at `p` (normal `n`, seen at `foot`) and how open the
/// stone is there `open` (light.rs `occlusion`: 1 in the open, 0 shut in), as on the reference's walls, where the
/// stone is cleaned and pale and every stain is the water's: runs, streaky, greenish grey and faint, hanging from what
/// sheds the water, and the damp's cloudy patches over many blocks, never a round blot on one:
/// - a faint drift of tone over many blocks (a world-space noise of 1.6 m, so the piers, walls and vault share it and
///   no surface's own frame shows a seam), the dust settled in streaks (a noise six times taller than wide) and a
///   fine grain of dirt in the stone's pores;
/// - runs down from each opening's sill (condensation off the glass, rain through the tracery), across the opening's
///   width, each its own length;
/// - runs from under each ledge (the strings, the capitals' abaci), shorter, and long ones from the walls' top
///   under the vault, where the damp comes in from the roof;
/// - grime where the stone is shut in (the hollows of the mouldings, the corners, the recesses: dust and soot settle
///   where the air is still and nothing rubs it off);
/// - damp rising up the walls' and piers' feet;
/// - the damp's stains: cloudy patches over many blocks where the drift's noise runs high, greenish grey, hanging
///   from what sheds the water over them and streaked down (the reference's walls: dark curtains a metre or two
///   across under the strings and over the spandrels, darkest under the ledge, cloudy at their edges).
/// Every run is streaked along its length (`streaks`), read once at the point for all of them.
pub fn weathered(a: Vec3f, p: Vec3f, n: Vec3f, open: f32, foot: f32, w: &Weather, seed: u32) -> Vec3f {
    let upright = 1.0 - smooth(0.4, 0.7, n.y.abs());
    let along = p.x + p.z;
    // the drift and the damp's stains: one world-space noise of 1.6 m, a little taller than wide, its 0.8 m octave
    // cutting the stains' edges into clouds (faded out as the footprint passes it)
    let b = fbm3_frac_full(p.x / 1.6 + 4.1, p.y / 1.9 - 2.2, p.z / 1.6 + 9.7, 1.0 + lod(0.5, foot), 2.0, seed ^ 0x3a7d);
    let drift = 1.0 + 0.12 * (b - 0.5);
    let feet = upright * (1.0 - smooth(0.5, 1.6 + 1.2 * (b - 0.5), p.y));
    // the dust settled in streaks 0.3 m wide and 1.8 m tall, faded to its mean as the footprint passes them, fainter
    // on the faces that look down (the vault's webs) and on the floor, which is swept and walked smooth
    let k = lod(0.6, foot);
    let settle = (1.0 - 0.6 * (-n.y).max(0.0)) * (0.25 + 0.75 * upright.max(-n.y));
    let dirt = if k > 0.0 { 1.0 + 0.45 * k * settle * (fbm3_frac_full(p.x / 0.3 + 2.9, p.y / 1.8, p.z / 0.3 - 1.3, 1.0, 1.0, seed ^ 0x2b4c) - 0.5) } else { 1.0 };
    // the grain the dust and soot leave in the stone's pores: a mottle of 8 cm, faded to its mean as the footprint
    // passes it
    let kg = lod(0.16, foot);
    let grain = if kg > 0.0 { 1.0 + 0.16 * kg * (fbm3_frac_full(p.x / 0.08 - 5.1, p.y / 0.11, p.z / 0.08 + 3.3, 1.0, 1.0, seed ^ 0x61e5) - 0.5) } else { 1.0 };
    let mut streaked: Option<f32> = None;
    let mut st = || *streaked.get_or_insert_with(|| streaks(along, p.y, foot, seed ^ 43));
    let mut runs = 0.0f32;
    // how far below the nearest thing that sheds water onto this stone it lies (a sill over it, a ledge, the wall's
    // top): the damp's stains hang from there
    let mut below = f32::MAX;
    if upright > 0.0 {
        // from the sills: across the opening's width (a little wider, soft at the ends)
        let ax = p.x.abs();
        let zl = (p.z / w.bay - (p.z / w.bay).floor() - 0.5) * w.bay;
        for (i, s) in w.sills.iter().enumerate() {
            let dy = s.y - p.y;
            if ax < s.x0 || ax > s.x1 || dy <= 0.0 || dy > 4.0 {
                continue;
            }
            let across = 1.0 - smooth(s.half - 0.1, s.half + 0.4, (zl.abs() - s.at).abs());
            if across > 0.0 {
                runs = runs.max(across * tongue(along, dy, 4.0, foot, seed ^ (41 + i as u32)));
                below = below.min(dy);
            }
        }
        // from the end walls' sills, on the wall's face under each
        for (i, s) in w.ends.iter().enumerate() {
            let off = if s.far { s.face - p.z } else { p.z - s.face };
            let dy = s.y - p.y;
            if !(-0.3..=0.6).contains(&off) || dy <= 0.0 || dy > 4.0 {
                continue;
            }
            let across = 1.0 - smooth(s.half - 0.1, s.half + 0.4, (p.x - s.x).abs());
            if across > 0.0 {
                runs = runs.max(across * tongue(along, dy, 4.0, foot, seed ^ (51 + i as u32)));
                below = below.min(dy);
            }
        }
        // from under the ledges, and from the walls' top under the vault. The stains hang from the string courses
        // only on the walls they run along (the nave's walls' faces and the shafts on them, the end walls), not on a
        // pier standing free under them or the arcade wall's aisle face; the capitals are no ledge over a wall
        let ax = p.x.abs();
        let on_side = ax > w.face - 0.8 && ax < w.face + 0.3 && n.x * p.x.signum() < 0.5;
        let on_end = ax < w.face + 0.3 && (p.z < 0.8 || p.z > w.length - 0.8);
        for (i, &s) in w.ledges.iter().enumerate() {
            runs = runs.max(0.8 * tongue(along, s - p.y, 2.2, foot, seed ^ (31 + i as u32)));
            if s > p.y && i < 2 && (on_side || on_end) {
                below = below.min(s - p.y);
            }
        }
        runs = runs.max(tongue(along, w.top - p.y, 6.0, foot, seed ^ 37));
        if w.top > p.y {
            below = below.min(w.top - p.y);
        }
        if runs > 0.0 {
            runs *= 0.6 + 0.4 * st();
        }
    }
    let shut = (1.0 - open).clamp(0.0, 1.0);
    let grime = 0.7 * shut * shut.sqrt();
    // the damp's stains: cloudy patches a metre or two across over many blocks where the drift's noise runs high,
    // HANGING from what sheds the water over them (a sill, a ledge, the wall's top: the reference's dark curtains
    // under the strings over the spandrels), darkest under it and fading out 1.2 to 3.5 m down (each stretch of the
    // source its own length), streaked down their length; on the webs, over the walls' top, as patches. Their edges
    // (about a quarter of a metre of the noise) widen with the footprint so a grazing or far wall reads them filtered,
    // and once the footprint passes the patches they keep their mean under each source
    let soft = 0.3 * foot;
    let k = lod(2.5, foot);
    // (and on what looks down, an arch's soffit or a moulding's underside, as patches, as before they hung)
    let hangs = if p.y >= w.top || n.y < -0.4 {
        1.0
    } else if below < 3.5 {
        let reach = 2.35 + 1.15 * gl(along, 0.41, 1.5, foot, seed ^ 61);
        1.0 - smooth(0.1 * reach, reach, below)
    } else {
        0.0
    };
    let stain = if hangs > 0.0 {
        let patch = if k > 0.0 { smooth(0.5 - soft, 0.66 + soft, b) } else { 0.0 };
        let near = if patch > 0.0 { patch * (STREAK_LOW + (1.0 - STREAK_LOW) * st()) } else { 0.0 };
        (k * near + (1.0 - k) * STAIN_MEAN * (STREAK_LOW + (1.0 - STREAK_LOW) * 0.112)) * hangs
    } else {
        0.0
    };
    let stain = stain * (upright + 0.6 * (-n.y).max(0.0)).min(1.0);
    let dark = (1.0 - 0.48 * upright * runs) * (1.0 - grime) * (1.0 - 0.22 * feet) * (1.0 - 0.7 * stain) * drift * dirt * grain;
    // damp leans the stone greenish grey, the grime a little warmer
    let damp = runs + 0.6 * feet + 0.8 * stain;
    let tint = vec3f(1.0 - 0.07 * damp + 0.04 * grime, 1.0, 1.0 - 0.04 * damp - 0.04 * grime);
    mul3(a, tint) * dark
}
