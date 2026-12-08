//! A building's face at a point: its storey-and-bay grid (a half pier at each corner, a taller ground storey), glass
//! and frame, recessed windows with jambs, sills, lintels, courses, cornices, shopfronts, a parapet band, and behind
//! the glass an interior-mapped room lit by the daylight coming in. Walls are the room engine's render and brick, and
//! precast and coursed stone after the cathedral's; grime from the top, at the foot and under the sills (`curtain`).
//!
//! Every pattern is box-filtered over the texel's footprint (`pulse`, `span`) and each window's variation fades to
//! its mean under the footprint, so a far facade is its mean colour without moiré or sparkle.
use makepad_draw::*;
use std::f32::consts::PI;

use super::lots::{mix, pick, Kind, Part, Role, Style, Wall, Zone};
use super::interior::{lum, Interiors, Met, Template};
use super::trace::{Face, Hit};
use crate::noise::{hash3_u32, value2};
use crate::patterns::{curtain, edge, fbm, gl, h01, lod, smooth};
use crate::room_material::{surface, RoomMaterial, Side, Weather};

/// The share of a footprint `f` wide round `x` that lies in [a, b) + k p for any whole k: a periodic pulse box
/// filtered exactly (its integral's difference), so its mean (b - a) / p once the footprint spans periods.
#[inline(never)]
pub(crate) fn pulse(x: f32, a: f32, b: f32, p: f32, f: f32) -> f32 {
    let w = b - a;
    if w <= 0.0 {
        return 0.0;
    }
    if f < 1.0e-4 * p {
        return if (x - a).rem_euclid(p) < w { 1.0 } else { 0.0 };
    }
    let prim = |x: f32| {
        let k = ((x - a) / p).floor();
        k * w + (x - a - k * p).clamp(0.0, w)
    };
    ((prim(x + 0.5 * f) - prim(x - 0.5 * f)) / f).clamp(0.0, 1.0)
}

/// The share of a footprint `f` wide round `x` inside [a, b).
#[inline(never)]
pub(crate) fn span(x: f32, a: f32, b: f32, f: f32) -> f32 {
    if b <= a {
        return 0.0;
    }
    if f < 1.0e-5 {
        return if x >= a && x < b { 1.0 } else { 0.0 };
    }
    (((x + 0.5 * f).min(b) - (x - 0.5 * f).max(a)) / f).clamp(0.0, 1.0)
}

/// A face where a texel meets it: the albedo of its opaque share (wall, trim), the jambs' albedo share and how
/// squarely the sun meets the jamb that shows, the share of glass, what the room behind the glass gives back (a
/// factor on the face's irradiance over pi, the glass's tint in), each pane's tilt (along, up; radians).
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    pub opaque: Vec3f,
    pub jamb: Vec3f,
    pub jamb_sun: f32,
    /// The share of the reveal seen that is its head's soffit (negative) or its sill (positive), the rest a jamb.
    pub jamb_up: f32,
    pub glass: f32,
    pub room: Vec3f,
    /// The room's lamps seen through the glass (radiance, scene units, the glass's tint in).
    pub glow: Vec3f,
    pub tilt: (f32, f32),
    /// A leaf turned open on its hinge (its tilt in `tilt`): it mirrors the outside, its ray kept off its wall.
    pub open: bool,
    /// What the face gives off itself (radiance, scene units): a shop's lit sign.
    pub emit: Vec3f,
    /// The light a lit window throws on the jamb that shows (radiance on a white jamb, scene units): its room's glow
    /// through the glass times the reveal's view of the glass.
    pub jamb_glow: Vec3f,
    /// The opaque share the reveal's own shadow keeps from the sun (the frame and pane under the head and the jamb
    /// toward the sun; the sky's light only), and the share of the glass so shaded (the room's sun through it).
    pub shaded: Vec3f,
    pub room_shade: f32,
    /// The share of the glass whose mirror image runs into its reveal (seen from below, under the head; at a graze, by
    /// the jamb it turns toward), and that reveal's albedo there: it mirrors the reveal's faces in their shade.
    pub cave: f32,
    pub cave_c: Vec3f,
    /// An albedo share the sun lights but not the sky: a frame the sun reaches in its reveal, whose sky the reveal
    /// hides (its sky in `opaque` at the share it sees, I3).
    pub sun_only: Vec3f,
}

/// The kit's own lamps at night: the owner's Lit windows, how far the evening has come (0 by day, 1 at night,
/// from the light the sky gives: `Buildings::new`), the rooms' lamp colours by the skyline's draw (city.rs: its 3200 K,
/// 1.9 times that, the green-white fluorescent; luminance 1) and their mean, a shop's two whites, the signs' colours.
#[derive(Clone, Copy, Debug)]
pub struct Lamps {
    pub lit: f32,
    pub night: f32,
    pub colours: [Vec3f; 3],
    pub mean: Vec3f,
    pub shop: [Vec3f; 2],
    pub signs: [Vec3f; 7],
    /// An office floor's white (the office kit's 4000 K) and the offices' mean (`room_of`'s draw).
    pub office: [Vec3f; 2],
    /// The street lamps' colour (luminance 1) times how far they are on (they come on as the evening deepens).
    pub street: Vec3f,
}

/// A pane's coating: its mirror's share past a single pane's f0 0.1, half at 0.35; none on a precast grid's or a
/// ribbon's plain double glazing (f0 0.15).
pub(crate) fn coat(st: &Style) -> f32 {
    if st.kind == Kind::Frame && matches!(st.sys, 1 | 3) { 0.0 } else { (st.f0 - 0.1).clamp(0.0, 0.25) * 2.0 }
}

/// What a building's glass passes each way: plain double glazing about 0.78, a coated pane less as its coating mirrors
/// more, in its hue.
fn pass_of(st: &Style) -> Vec3f {
    st.glass * ((0.78 - 1.1 * coat(st)).max(0.2) / lum(st.glass).max(1.0e-3))
}

impl Lamps {
    pub fn new(lit: f32, night: f32, seed: u32) -> Lamps {
        let k = crate::studio::kelvin_to_rgb;
        let one = |c: Vec3f| c / lum(c);
        let colours = [k(3200.0), k(6080.0), one(vec3f(0.78, 1.0, 0.8))];
        let mean = colours[0] * 0.62 + colours[1] * 0.24 + colours[2] * 0.14;
        // a light box's or channel letters' colours: red, blue, green, amber, magenta, cyan, white
        let signs = [vec3f(1.0, 0.07, 0.05), vec3f(0.12, 0.3, 1.0), vec3f(0.15, 1.0, 0.3), vec3f(1.0, 0.5, 0.08), vec3f(1.0, 0.1, 0.65), vec3f(0.1, 0.85, 1.0), k(5500.0)].map(one);
        // a city's street lamps: white LEDs, or the old low orange sodium in a third of them
        let street = if h01(seed, 71) < 0.33 { k(2050.0) } else { k(4000.0) } * crate::patterns::smooth(0.25, 0.55, night);
        let o = k(4000.0);
        // (the offices' mean: the floors' whites, and by night the cleaners' floors' share of the light in their cool
        // white or the fluorescent's)
        let w = night * 0.15 * CLEAN / NIGHT_LEVEL;
        let office = [o, (o * 0.7 + colours[0] * 0.14 + colours[1] * 0.1 + colours[2] * 0.06) * (1.0 - w) + (colours[1] + colours[2]) * (0.5 * w)];
        Lamps { lit, night, colours, mean, shop: [k(2900.0), o], signs, street, office }
    }

    /// The skyline's Lit windows for the kit's (its 0.45 at the kit's 0.25), so the near and far city agree.
    fn win_d(&self) -> f32 {
        (1.8 * self.lit).min(1.0)
    }

    /// The share of shops lit, by how far the evening has come.
    fn shops_lit(&self) -> f32 {
        SHOP_LIT + (SHOP_LIT_NIGHT - SHOP_LIT) * self.night
    }

    /// The share of rooms lit at night by the skyline's rule, for a window under the footprint (the mean of `room_of`'s
    /// draw: 0.95 pfl (0.5 + 0.5 occ) occ over its hashes).
    fn night_share(&self) -> f32 {
        0.49 * self.win_d()
    }
}

/// Coursed stone laid in world height (after the cathedral's `stone.rs`, rewritten): courses about 0.4 m, blocks
/// about 0.9 m staggered course by course, each block its own tone within 6 %, the joints a shade darker; its mean
/// once the courses are under the footprint.
fn ashlar(u: f32, y: f32, foot: f32, seed: u32) -> f32 {
    let (c, b) = (0.42, 0.95);
    let k = lod(c, foot);
    let mean = 0.97;
    if k <= 0.0 {
        return mean;
    }
    let row = (y / c).floor();
    let hr = hash3_u32(row as i32, 0, 21, seed);
    let x = u + b * h01(hr, 1);
    let col = (x / b).floor();
    let (fy, fx) = (y / c - row, x / b - col);
    let dj = ((fy.min(1.0 - fy)) * c).min(fx.min(1.0 - fx) * b);
    let joint = 1.0 - edge(dj - 0.008, foot, c, 0.04);
    let tone = 1.0 + 0.12 * (h01(hash3_u32(row as i32, col as i32, 22, seed), 2) - 0.5);
    mean * (1.0 - k) + k * tone * (1.0 - 0.4 * joint)
}

/// The wall's own surface at (u, y) (m), `below` m under the wall's top, seen at `foot`.
fn wall(st: &Style, u: f32, y: f32, foot: f32, wear: f32, below: f32, seed: u32) -> Vec3f {
    // the room's brick and render bare: their wear is a room's (plaster remnants and salt bloom on brick, peeling paint
    // and water marks on render), pale blotches on a facade; a facade's own is the grime running down from the wall's
    // top as the room's leaks draw it
    let bare = Weather { side: Side::Wall, seam_m: y.max(0.3), top_m: below.max(0.0), amount: 0.0, open_m: f32::INFINITY, mouths: [(f32::INFINITY, 0.0); 4], uneven: 0.0, look: (0.0, 0.0), dew: 0.0, rain: 0.0, barrel: None };
    let grime = |c: Vec3f| {
        let a = 0.3 * wear;
        let (cov, near) = if a > 0.0 { curtain(u, bare.top_m, foot, 0.9, (0.8 + 4.5 * a).min(0.6 * (y + bare.top_m)), (0.2 + 0.8 * a).min(0.95), true, seed ^ 78) } else { (0.0, 0.0) };
        c * (1.0 - 0.85 * cov * (0.4 + 0.22 * near))
    };
    let c = match st.wall {
        Wall::Brick => grime(surface(RoomMaterial::Brick, st.base, u, y, foot, &bare, seed).albedo),
        Wall::Render => grime(surface(RoomMaterial::Plaster, st.base, u, y, foot, &bare, seed).albedo),
        // precast panels a bay wide and a storey high, each its own tone, the joints a shade darker
        Wall::Concrete => {
            // (a ribbon's a structural bay wide: Portland's 4.3-4.6 m)
            let (pw, ph) = (st.bay * if st.sys == 3 { (4.5 / st.bay).round() } else { 1.0 }, st.storey);
            let k = lod(ph.min(pw), foot);
            // (a joint a sealed groove 2-4 cm wide in its own shadow, each panel cast apart: its tone, its mottle)
            // (cast storey-high and hung from the slab: their joints along the sills' line)
            let yj = y - st.ground - st.sill + 0.02;
            let iv0 = (yj / ph).floor() as i32;
            // never a perfect grid: each row hung up to 4 cm along, each horizontal joint up to 1.5 cm high or low and
            // its own width, a fifth of the panels proud and a fifth sunk (a joint under a proud one darker, over one
            // lighter); a joint drawn once for the panels either side (`jn`, the nearest); randoms bytes of a hash
            let b = |h: u32, s: u32| ((h >> s) & 0xff) as f32 * (1.0 / 256.0);
            let us = u + k * 0.08 * (h01(hash3_u32(0, iv0, 33, seed), 1) - 0.5);
            let iu = (us / pw).floor() as i32;
            let jn = (yj / ph).round() as i32;
            let hj = hash3_u32(iu, jn, 34, seed);
            let yl = yj - k * 0.03 * (b(hj, 0) - 0.5);
            let iv = (yl / ph).floor() as i32;
            let hp = hash3_u32(iu, iv, 31, seed);
            let proud = |h: u32| smooth(0.75, 0.8, b(h, 24)) - smooth(0.2, 0.25, b(h, 24));
            let other = proud(hash3_u32(iu, 2 * jn - 1 - iv, 31, seed));
            let (lo, hi) = if iv == jn { (other, proud(hp)) } else { (proud(hp), other) };
            let (wv, wh) = (0.01 + 0.01 * b(hp, 8), 0.01 + 0.01 * b(hj, 8));
            let joint = 1.0 - (1.0 - 0.45 * pulse(us, -wv, wv, pw, foot)) * (1.0 - (0.45 + 0.25 * k * (hi - lo)).max(0.05) * pulse(yl, -wh, wh, ph, foot));
            // (an office's precast as Portland's: panels 2.8 % apart in a course, each storey's row its own)
            let tone = 1.0 + if st.sys > 0 { k * (0.1 * h01(hp, 1) + 0.09 * h01(hash3_u32(0, iv, 32, seed), 1) - 0.095) } else { 0.09 * k * (h01(hp, 1) - 0.5) };
            // cast concrete (not a contemporary block's smooth fibre-cement or precast panels): repairs, one panel in
            // fourteen patched, fresh mortar lighter or a resin darker; its mottle soft clouds as Portland's (2-4 %
            // at its 0.27 m texel, as long as wide, half-correlated over 1.2-1.3 m) and a broad wash
            let cast = st.kind != Kind::Contemporary;
            let (px, py) = (us - iu as f32 * pw, yl - iv as f32 * ph);
            let patch = if cast && k > 0.0 && b(hp, 16) < 0.07 {
                let (cx, cy, hx, hy) = (mix(0.2, 0.8, h01(hp, 9)) * pw, mix(0.25, 0.75, h01(hp, 10)) * ph, mix(0.15, 0.45, h01(hp, 11)), mix(0.1, 0.3, h01(hp, 12)));
                k * span(px, cx - hx, cx + hx, foot) * span(py, cy - hy, cy + hy, foot) * if h01(hp, 13) < 0.65 { 0.11 } else { -0.1 }
            } else {
                0.0
            };
            let mottle = if cast { 0.11 * fbm(u, y, 4.0, 4, foot, seed ^ 7) + 0.05 * gl(u, y, 5.0, foot, seed ^ 8) } else { 0.05 * fbm(u, y, 5.0, 3, foot, seed ^ 7) + 0.04 * gl(u, y, 0.7, foot, seed ^ 8) };
            st.base * tone * (1.0 - joint) * (1.0 + patch + mottle)
        }
        Wall::Stone => st.base * ashlar(u, y, foot, seed) * (1.0 + 0.06 * fbm(u, y, 6.0, 3, foot, seed ^ 5)),
        Wall::Panel => st.base * (1.0 + 0.05 * gl(u, y, 3.0, foot, seed)),
    };
    // a dark foot 0.5-1.5 m up with a ragged top; washes of dirt down the wall a few metres wide, in fine vertical
    // tracks, strongest under the top; on concrete (its sills and joints throw the water clear) a few soft clouds as
    // long as wide, the rest clean (Portland's: no streak)
    let conc = st.wall == Wall::Concrete;
    let runs = if conc { 1.0 } else { 0.45 + 0.55 * smooth(-0.25, 0.35, gl(u, 0.04 * y, 0.45, foot, seed ^ 0x79)) };
    let src = 0.55 + 0.45 * (-below.max(0.0) / 9.0).exp();
    let (sq, t0, a, l) = if conc { (1.0, 0.2, 0.45, 4.0) } else { (0.35, 0.02, 0.95, 3.0) };
    let c = c * (1.0 - a * wear * runs * src * smooth(t0, t0 + 0.28, fbm(u, sq * y, l, 3, foot, seed ^ 0x77)));
    let ft = 0.6 + 0.5 * wear + 0.35 * gl(u, 0.0, 1.8, foot, seed ^ 0x3f) + 0.12 * gl(u, 0.0, 0.4, foot, seed ^ 0x40);
    c * (1.0 - (0.08 + 0.4 * wear) * (1.0 - smooth(ft - 0.3 - foot, ft + 0.05 + foot, y)) * (1.0 - 0.4 * (y / ft).clamp(0.0, 1.0)) - 0.1 * wear * (-y / 6.0).exp())
}

/// How a window is dressed (every window its own state, by its room and its own hash): bare to a dark room, net
/// curtains over the glass, heavy curtains open to the sides or half drawn, a roller blind or a venetian blind down
/// to a height of its own; an office's vertical blinds drawn across from one side.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cover {
    Bare,
    Sheer,
    Drapes,
    Roller,
    Venetian,
    Vertical,
}

/// A room behind the facade (interior mapping: one ray-box test per window cell): its side walls along the face (u,
/// m), its depth, the clear height under its ceiling, its seed; planes' colours from the seed; how its windows are
/// dressed (one room dresses its windows alike, each window's blind at its own height), its fabric's colour, its lamps
/// on.
#[derive(Clone, Copy)]
struct Room {
    x0: f32,
    x1: f32,
    depth: f32,
    clear: f32,
    seed: u32,
    office: bool,
    cover: Cover,
    fabric: Vec3f,
    lit: bool,
    /// A shop's floor (a dark depth under a light panel, EN 12464-1's 300 lx).
    shop: bool,
    /// Its lamps' colour (luminance 1), how far the evening has come.
    lamp: Vec3f,
    night: f32,
    /// An office's template behind its glass (interior.rs): its index, its offset along the wing (m), mirrored or not.
    tpl: Option<(u8, f32, f32)>,
    /// A home's type: 1 a living room, 2 one lit by its TV alone, 3 a bedroom, 4 a kitchen; 0 none.
    kind: u8,
    /// An office floor's lamps at night (`level`): 0 all on, 1 a few desks, 2 the cleaners'.
    state: u8,
    /// An office floor's core along the face (m, the same on every floor): its back the core's wall, open through the
    /// floor to the far side's windows either side of it (`far_side`).
    core: (f32, f32),
    /// Its building's face's hash: its structural grid (the column line), the same on every floor and in every wing.
    frame: u32,
}

/// An office tower at night is lit by floor and by zone: a floor with all its panels on, one dark but for a few desks
/// (the panels over them on, a pool of light round each: POOL m), or the cleaners' lights (one panel in three, CLEAN
/// of the light, a cooler white). The lamps' level at (`uc` along the face, `c` in from the glass) in room `r`.
const POOL: f32 = 2.8;
const CLEAN: f32 = 0.4;
/// The night's mean level over the floors' states (`room_of`'s draw), for the mean of many windows (`room_mean`): a
/// floor of a few desks at POOL_MEAN, its pools' mean over a wing of about 11 m (`mean_level` takes each room's own).
const POOL_MEAN: f32 = 0.25;
const NIGHT_LEVEL: f32 = 0.55 + 0.3 * POOL_MEAN + 0.15 * CLEAN;

fn level(r: &Room, uc: f32, c: f32) -> f32 {
    match r.state {
        1 => (0..1 + (h01(r.seed, 70) < 0.4) as u32).fold(0.0f32, |g, i| {
            let (pu, pc) = (mix(r.x0, r.x1, h01(r.seed, 71 + 2 * i)), mix(1.5, (r.depth - 1.5).max(1.5), h01(r.seed, 72 + 2 * i)));
            g + (-((uc - pu) * (uc - pu) + (c - pc) * (c - pc)) / (POOL * POOL)).exp()
        }).min(1.0),
        2 => CLEAN,
        _ => 1.0,
    }
}

/// A room's mean level (`level` over its floor): a few desks' pools by their share of the room (each pool's light
/// inside it along the face and in from the glass, two overlapping under the cap; within 7 % of the mean of `level`
/// from a one-bay wing to a 25 m one).
fn mean_level(r: &Room) -> f32 {
    match r.state {
        1 => {
            let (n, w) = (1.0 + (h01(r.seed, 70) < 0.4) as i32 as f32, (r.x1 - r.x0).max(0.5));
            let m = n * 1.12 * pool_in(w) * pool_in(r.depth) / (w * r.depth);
            (m / (1.0 + 0.2 * m * m)).min(1.0)
        }
        2 => CLEAN,
        _ => 1.0,
    }
}

/// A pool's light inside a span `x` m long, its middle anywhere in it: the integral of exp(-t^2 / POOL^2) over the
/// span, its mean over the middle's places (m; erf by Abramowitz and Stegun 7.1.25).
fn pool_in(x: f32) -> f32 {
    let q = x.max(0.5) / POOL;
    let (e, t) = ((-q * q).exp(), 1.0 / (1.0 + 0.47047 * q));
    POOL * (PI.sqrt() * (1.0 - t * (0.348_024_2 + t * (-0.095_879_8 + t * 0.747_855_6)) * e) - (1.0 - e) / q)
}

/// A home's lamps by its type, on HOME_LAMP_LIGHT (about 1 over the types' shares).
fn gain(r: &Room) -> f32 {
    [1.0, 1.0, 0.3, 0.65, 1.4][r.kind as usize]
}

/// A downlight's lens seen off its axis (scene units, about 4000 cd/m2), a TV's screen (about 250 cd/m2).
const DOWN_NITS: f32 = 0.6;
const TV_NITS: f32 = 0.04;

/// The light a room's lamps give (scene units, 1 = 6690 cd/m2, atmosphere.rs): a shop's ceiling panels' lumens as a
/// 2700 cd/m2 Lambert face's (on axis 1.5x that, by cos) and an office's light at its window wall, 250 lx (its
/// coverings' backs take 0.7 of it; a shop's 1.2x; an office's own planes and fittings are the office kit's,
/// interior.rs); a home's ceiling lamp's shade and its planes; times the lamp's colour (luminance 1).
const PANEL_NITS: f32 = 0.4;
const OFFICE_LAMP_LIGHT: f32 = 0.012;
const HOME_SHADE: f32 = 0.27;
const HOME_LAMP_LIGHT: f32 = 0.0071;
/// What a covering passes of the lit room behind it (diffuse transmission): an office's screen blind (office/scene.rs
/// BLIND_PASS), a home's roller blind, a closed venetian, a curtain (times its fabric's colour, a dark one less), a
/// net curtain.
const PASS_SCREEN: f32 = 0.12;
const PASS_ROLLER: f32 = 0.22;
const PASS_VENETIAN: f32 = 0.1;
const PASS_DRAPE: f32 = 0.3;
const PASS_NET: f32 = 0.3;
/// Dirt and moss on a coping or a cornice's top.
pub const MOSS: Vec3f = Vec3f { x: 0.27, y: 0.28, z: 0.21 };
/// A light box sign's face (scene units: about 200 cd/m2, a sign's at night in a lit street).
const SIGN_NITS: f32 = 0.03;
/// The view factor from a window's reveal to its pane (a jamb about a fifth of the window deep, seen from its middle).
const JAMB_SEES_GLASS: f32 = 0.3;
/// The share of shops lit (the skyline's 82 % in the evening, 45 % at night) and a lit shop's mean light behind its
/// glass (its planes under 300 lx, its panels 0.007 of the views at a fifth of their faces, 75-88 deg off axis; scene
/// units, times its lamps' colour).
const SHOP_LIT: f32 = 0.82;
const SHOP_LIT_NIGHT: f32 = 0.45;
const SHOP_GLOW: f32 = 1.2 * OFFICE_LAMP_LIGHT * 0.35 + 0.0014 * PANEL_NITS;

/// The shopfront `k` bays from the one at `u` (m along the face from its left end, seen from outside) on the ground
/// storey of `part`'s face with normal `n`: its glass along the face (from, to), the glass's top over the street (m)
/// and the light leaving it (radiance, scene units: the lit shop's mean through its glass); None where the face has no
/// shops there or the shop is dark. The same draw as `face`'s.
pub fn shopfront(part: &Part, st: &Style, n: Vec3f, u: f32, k: i32, lamps: &Lamps) -> Option<(f32, f32, f32, Vec3f, Vec3f)> {
    if part.lo.y >= 0.5 || part.role.plant() || !(st.shops || st.kind == Kind::Glass) {
        return None;
    }
    let len = super::relief::ends(part, n).1;
    let side = if n.x > 0.5 { 1 } else if n.x < -0.5 { 2 } else if n.z > 0.5 { 3 } else { 4 };
    let sw = 2.0 * len / (len / st.bay).round().max(1.0);
    let i = (u / sw).floor() + k as f32;
    if i < 0.0 || i * sw >= len {
        return None;
    }
    let hs = hash3_u32(i as i32, 0, side as i32, st.seed ^ 0x51);
    if h01(hs, 3) >= lamps.shops_lit() {
        return None;
    }
    // (an office's lobby: its piers wider and no sign, as `face` draws it)
    let lobby = st.kind == Kind::Frame && st.sys > 0;
    let pier = if st.kind == Kind::Glass { 0.25 } else if lobby { 0.7 } else { 0.45 };
    let pass = pass_of(st);
    let lamp = lamps.shop[(h01(hs, 5) < 0.5) as usize];
    // (and its sign's mean light over the fascia: `face`'s light box over 0.8 of it, or its letters)
    let sign = lamps.signs[(h01(hs, 7) * 7.0) as usize % 7] * (SIGN_NITS * if h01(hs, 4) >= 0.5 || lobby { 0.0 } else if h01(hs, 8) < 0.5 { 0.8 } else { 0.7 });
    Some((i * sw + 0.5 * pier, ((i + 1.0) * sw - 0.5 * pier).min(len), st.ground - 1.1, pass * lamp * SHOP_GLOW, sign))
}

/// An office tower's plant storeys (Portland's solid band two storeys high): a tall one's two at a third to two
/// thirds of its height, or its top storey screening the roof's plant (`roof` its roof over the street): solid wall, no
/// window, no light from one at night (`face`, `window_light`).
fn plant_storey(st: &Style, roof: f32, iv: f32) -> bool {
    if st.kind != Kind::Frame || st.sys == 0 {
        return false;
    }
    let ns = ((roof - st.ground) / st.storey).floor();
    let p0 = (ns * mix(0.35, 0.65, h01(st.seed, 62))).floor();
    ns >= 14.0 && h01(st.seed, 61) < 0.7 && (iv == p0 || iv == p0 + 1.0) || ns >= 5.0 && h01(st.seed, 63) < 0.4 && iv == ns - 1.0
}

/// The lit window of bay `iu`, storey `iv` on `part`'s face on `side` (`len` long): its glass along the face and up (m:
/// u from the face's left end seen from outside, y over the street) and the light leaving it (radiance, scene units:
/// its room's lamps through its coverings and the glass); None where the room is dark.
pub fn window_light(part: &Part, st: &Style, side: u32, len: f32, iu: i32, iv: i32, lamps: &Lamps) -> Option<(f32, f32, f32, f32, Vec3f)> {
    let nb = (len / st.bay).round().max(1.0);
    if st.kind == Kind::Glass || iu < 0 || iu as f32 >= nb || iv < 0 || plant_storey(st, part.hi.y - part.parapet, iv as f32) {
        return None;
    }
    let bay = len / nb;
    let r = room_of(st, iu as f32, iv as f32, nb, bay, side, lamps);
    if !r.lit {
        return None;
    }
    let pass = pass_of(st);
    let col = hash3_u32(iu, 0, side as i32, st.seed ^ 0x77);
    let door = matches!(st.kind, Kind::Flats | Kind::Tower | Kind::Slab) && h01(col, 1) < 0.25 || super::relief::opens(part, st, side, len, iu, iv);
    let y0 = st.ground + iv as f32 * st.storey;
    let a = 0.5 * bay * (1.0 - st.win);
    Some((iu as f32 * bay + a, (iu + 1) as f32 * bay - a, y0 + if door { 0.05 } else { st.sill }, y0 + st.storey - st.head, pass * room_glow(&r)))
}

/// A curtain's folds lit, as a factor on its flat face's light (the owner's fabric-tension-folds recipe): the hooks
/// are the pull points, crisp pinched pleats at their spacing `s` under them, slack lower down (rounder, deeper,
/// wandering, merging), broad folds three hooks or more apart over them; one height lit through its normal by the
/// window's light (`lu`). `x` across from the gathered edge, `y` down from the rail (m); each layer at its mean under
/// `foot`, the level kept. Second, the folds lit from behind: less light through more cloth (1 / cos).
fn folds(x: f32, y: f32, s: f32, lu: f32, foot: f32, seed: u32) -> (f32, f32) {
    let sb = (3.2 * s).max(0.3);
    let (k1, k2) = (lod(0.5 * s, foot), lod(0.5 * sb, foot));
    if k2 <= 0.0 {
        return (0.93, 1.0);
    }
    let (taut, slack) = ((-y / 0.5).exp(), (y / 1.5).min(1.0));
    // a fold every spacing, its phase wandering and the folds merging lower down, each fold its own depth; the crease
    // profile a pinched ridge where the hooks pull, a soft fold where the cloth hangs slack
    let fold = |x: f32, s: f32, warp: f32, sd: u32| {
        let xf = x / s + warp * (value2(x / s * 0.23, y * 0.45, sd) - 0.5) * (0.4 + 0.6 * slack);
        let v = 0.5 + 0.5 * (2.0 * PI * xf).sin();
        (0.55 + 0.45 * value2(x / s * 0.5, y * 0.3, sd ^ 0x5f)) * ((1.0 - (2.0 * v - 1.0).abs()) * (0.3 + 0.5 * taut) + v * (0.7 - 0.5 * taut))
    };
    let (a1, a2) = (0.5 * s * k1, 0.3 * sb * (0.6 + 0.4 * slack) * k2);
    let h = |x: f32| (if k1 > 0.0 { a1 * fold(x, s, 0.4, seed) } else { 0.0 }) + a2 * fold(x, sb, 0.5, seed ^ 0x2b);
    let e = 0.18 * s;
    let slope = (h(x + e) - h(x - e)) / (2.0 * e);
    // (the folds' hollows darker, faded to their mean 0.342 with the broad layer, so no band where it ends)
    let hm = 0.342 + k2 * (h(x) / (a1 + a2) - 0.342);
    let n = (1.0 + slope * slope).sqrt();
    let shade = ((1.0 - slope * lu) / n).max(0.0) * (0.78 + 0.22 * hm);
    let thru = (-1.2 * (n - 1.0)).exp();
    // (the layers' means over a panel, measured)
    let (ms, mt) = (0.855 - 0.05 * k2 * k2 - 0.047 * k1, 1.0 - 0.085 * k2 * k2 - 0.075 * k1 * k1);
    (0.93 * shade / ms, thru / mt)
}

/// What the room gives back where the ray from the glass at (u along the face, v up from the storey's floor) runs in
/// along `dl` (along, up, in; dn > 0): a factor on the face's irradiance over pi, and its lamps' light (radiance). The
/// window spans `win` along, `sill` to `head` up; `hw` its hash, `lu` the light's share along the face. First what
/// hangs behind the glass (a blind 8 cm in, curtains 15, nets 10), box-filtered; then the room's planes (`room_seen`).
#[allow(clippy::too_many_arguments)]
fn room(u: f32, v: f32, dl: (f32, f32, f32), r: Room, win: (f32, f32), sill: f32, head: f32, hw: u32, foot: f32, lu: f32, ins: &Interiors) -> (Vec3f, Vec3f) {
    let (du, dv, dn) = (dl.0, dl.1, dl.2.max(0.05));
    let at = |depth: f32| (u + du * (depth / dn), v + dv * (depth / dn));
    let width = (win.1 - win.0).max(0.2);
    // (an office window's lights, about 1.35 m each: each its own blind, I4 by Portland's and the Lipstick view's)
    let (lj, lw) = if r.office {
        let lw = width / (width / 1.35).round().max(1.0);
        (((at(0.08).0 - win.0) / lw).floor().clamp(0.0, (width / lw).round() - 1.0), lw)
    } else {
        (0.0, width)
    };
    let hl = hash3_u32(lj as i32, 0, 81, hw);
    // the window's own share of the coverings: a blind's bottom (0 up, 1 down to the sill), a curtain's panels
    let drop = if r.office {
        // an office's blinds, each light's its own: up, down, anywhere, or near its room's height
        let x = h01(hl, 1);
        if x < 0.2 { 0.0 } else if x < 0.32 { 1.0 } else if x < 0.75 { h01(hl, 2) } else { (mix(0.1, 0.8, h01(r.seed, 21)) + 0.3 * (h01(hl, 2) - 0.5)).clamp(0.0, 1.0) }
    } else if h01(hw, 16) < 0.5 * r.night {
        // at night half the homes' blinds come down
        1.0
    } else {
        [0.0, 0.1, 0.3, 0.5, 0.7, 0.9, 1.0][(h01(hw, 8) * 7.0) as usize % 7]
    };
    // what the lit room throws on the back of a covering (its planes' and its lamp's light at the window wall)
    // (a home's or a hotel's lamp lights the back of its coverings unevenly: most where it is nearest, a bedside lamp
    // low at one side or a ceiling light, 1-2.2 m behind them; over its mean on the window)
    let spot = |r: &Room| {
        let (xl, yl, d2) = (mix(r.x0, r.x1, h01(r.seed, 80)), if h01(r.seed, 81) < 0.5 { 0.7 } else { r.clear - 0.3 }, mix(1.0, 4.8, h01(r.seed, 82)));
        let (cu, cv) = at(0.12);
        let q = |dd: f32| (1.0 + dd / d2).powf(-1.5);
        let (wm, vm) = (0.5 * (win.0 + win.1), 0.5 * (sill + head));
        q((cu - xl) * (cu - xl) + (cv - yl) * (cv - yl)) / q((wm - xl) * (wm - xl) + (vm - yl) * (vm - yl) + (width * width + (head - sill) * (head - sill)) / 12.0)
    };
    let behind = if r.lit && r.cover != Cover::Bare { r.lamp * if r.office { OFFICE_LAMP_LIGHT * 0.7 * level(&r, u, 1.0) } else { HOME_LAMP_LIGHT * 1.1 * gain(&r) * spot(&r) } } else { Vec3f::default() };
    let (mut cover_k, mut cover_c, mut cover_g) = (0.0f32, Vec3f::default(), Vec3f::default());
    let mut sheer = 0.0f32;
    match r.cover {
        Cover::Roller | Cover::Venetian => {
            // (pulled up, a venetian's stack of slats or a roller's head box stays at the head)
            let ven = r.cover == Cover::Venetian;
            let bottom = head - ((head - sill) * drop).max(if ven { 0.1 } else { 0.06 });
            let (_, cv) = at(0.08);
            let k = span(cv, bottom, 1.0e3, foot);
            // a venetian blind's slats (2.5 cm, under a texel across the street) at their mean: tilted shut, half
            // open or open, each light's own (the room through the rest), the stack lighter, the bottom rail's shadow
            // under it
            let shut = if ven { [1.0, 1.0, 0.85, 0.7, 0.5][(h01(hl, 3) * 5.0) as usize % 5].max(span(cv, head - 0.1, 1.0e3, foot)) } else { 1.0 };
            let slats = if ven { 0.82 + 0.18 * span(cv, head - 0.12, 1.0e3, foot) - 0.4 * span(cv, bottom - 0.02, bottom + 0.01, foot) } else { 1.0 };
            cover_k = k * shut;
            cover_c = r.fabric * slats;
            let pass = if ven { PASS_VENETIAN } else if r.office { PASS_SCREEN } else { PASS_ROLLER };
            cover_g = behind * (pass * (0.5 + 0.8 * lum(r.fabric)));
        }
        Cover::Vertical => {
            // vertical vanes (89 mm) drawn across each light from one side, stacked there when open; turned shut or
            // half open (the room between them)
            let x = at(0.1).0 - win.0 - lj * lw;
            let x = if h01(hl, 4) < 0.5 { x } else { lw - x };
            cover_k = span(x, -1.0, lw * drop.max(0.1), foot) * if drop < 0.15 { 1.0 } else { [1.0, 0.85, 0.6][(h01(hl, 3) * 3.0) as usize % 3] };
            cover_c = r.fabric * (1.0 - 0.15 * pulse(x, 0.0, 0.01, 0.089, foot));
            cover_g = behind * (PASS_ROLLER * (0.5 + 0.8 * lum(r.fabric)));
        }
        Cover::Drapes | Cover::Sheer => {
            if r.cover == Cover::Drapes {
                // two panels gathered to the sides, or half drawn (a gap in the middle), by the window's hash; at night
                // most are drawn, closed but for a gap
                let drawn = h01(hw, 9) < 0.35 + 0.5 * r.night;
                let closed = drawn && h01(hw, 17) < r.night;
                let half = |k: u32| if closed { 0.42 + 0.08 * h01(hw, k) } else if drawn { 0.25 + 0.25 * h01(hw, k) } else { 0.12 + 0.12 * h01(hw, k) };
                let (cl, cr) = (half(10), half(11));
                let (cu, cv) = at(0.15);
                let y = (head + 0.15 - cv).max(0.0);
                let (wl, wr) = (cl * width, cr * width);
                let kl = span(cu, win.0 - 1.0, win.0 + wl, foot);
                let kr = span(cu, win.1 - wr, win.1 + 1.0, foot);
                // the hooks of a panel 0.9 of the window wide hang 0.11 m apart, closer as it is gathered
                // (each panel's folds only where it covers)
                let fl = if kl > 0.0 { folds(win.0 + wl - cu, y, (0.11 * wl / (0.45 * width)).clamp(0.035, 0.16), lu, foot, r.seed) } else { (0.93, 1.0) };
                let fr = if kr > 0.0 { folds(cu - (win.1 - wr), y, (0.11 * wr / (0.45 * width)).clamp(0.035, 0.16), -lu, foot, r.seed ^ 0x33) } else { (0.93, 1.0) };
                cover_k = (kl + kr).min(1.0);
                let w = 1.0 / cover_k.max(1.0e-4);
                cover_c = r.fabric * ((kl * fl.0 + kr * fr.0) * w);
                // lit from behind: the cloth passes its colour, less of a dark one
                cover_g = behind * r.fabric * (PASS_DRAPE * 1.6 * (kl * fl.1 + kr * fr.1) * w);
                // (net curtains over the gap between the panels: `net` below takes the share the panels leave)
                sheer = if h01(r.seed, 23) < 0.5 { 1.0 } else { 0.0 };
            } else {
                sheer = 1.0;
            }
        }
        Cover::Bare => {}
    }
    // net curtains over the rest: white voile 10 cm in, half translucent, in fine folds
    let net = if sheer > 0.0 {
        let (_, cv) = at(0.1);
        let below = span(cv, sill + 0.02, 1.0e3, foot);
        sheer * below * (1.0 - cover_k)
    } else {
        0.0
    };
    let (net_c, net_g) = if net > 0.0 {
        let (cu, cv) = at(0.1);
        let f = folds(cu - win.0, (head - cv).max(0.0), 0.06, lu, foot, r.seed ^ 0x71);
        (vec3f(0.74, 0.73, 0.69) * (0.5 * f.0), behind * (PASS_NET * f.1))
    } else {
        (Vec3f::default(), Vec3f::default())
    };
    let open = (1.0 - cover_k - net).max(0.0);
    let (planes, glow) = if open + 0.32 * net > 0.0 { room_seen(u, v, (du, dv, dn), r, foot, ins) } else { (Vec3f::default(), Vec3f::default()) };
    // the voile passes about a third of the room's light behind it
    let back = open + 0.32 * net;
    (cover_c * cover_k + net_c * net + planes * back, glow * back + cover_g * cover_k + net_g * net)
}

/// The room through the texel's footprint `foot` on the glass: four rays on a rotated grid over it, parallel, their
/// mean (the corners where two of the room's planes meet, a lit ceiling against a dark floor, and the edges of the
/// office's pieces are a texel's share, not a stair).
fn room_seen(u: f32, v: f32, dl: (f32, f32, f32), r: Room, foot: f32, ins: &Interiors) -> (Vec3f, Vec3f) {
    let h = 0.5 * foot;
    [(0.125f32, 0.375f32), (-0.375, 0.125), (-0.125, -0.375), (0.375, -0.125)].iter().fold((Vec3f::default(), Vec3f::default()), |(a, b), &(du, dv)| {
        let (c, g) = room_planes(u + du * h * 2.0, v + dv * h * 2.0, dl, r, 0.5 * foot, ins);
        (a + c * 0.25, b + g * 0.25)
    })
}

/// An office's room by its template (interior.rs): the ray from the glass at (u, v) walks the template's pieces up to
/// the room's plane at `t` (`plane`: 0 back, 1 side, 2 ceiling, 3 floor), lit by the daylight and, when lit, the
/// template's light map; the fittings glow. The pieces fade to their mean cover once under the footprint.
#[allow(clippy::too_many_arguments)]
fn office_room(u: f32, v: f32, (du, dv, dn): (f32, f32, f32), r: &Room, foot: f32, (tp, off, sgn): (&Template, f32, f32), t: f32, plane: u8) -> (Vec3f, Vec3f) {
    let o = vec3f(off + (u - r.x0) * sgn, v, 0.0);
    let d = vec3f(du * sgn, dv, dn);
    let fp = foot.max(0.01) * (1.0 + t);
    let kf = lod(0.8, fp);
    // (the lamps on where the ray meets the room: an office floor's state at night, `level`)
    let on = |t: f32| if r.lit { r.lamp * level(r, u + du * t, dn * t) } else { Vec3f::default() };
    // (people at their desks by day, a few late at night, a cleaner now and then)
    let who = if r.night < 0.5 { if r.lit { (0.4, 0.06) } else { (0.12, 0.02) } } else { [(0.1, 0.03), (0.15, 0.02), (0.0, 0.05)][r.state as usize] };
    let piece = if kf > 0.0 { tp.meet(o, d, t, (r.seed, who.0, who.1)) } else { None };
    let shade = |m: &Met| {
        let c = dn * m.t;
        (m.albedo * (day(c, 1.6) * m.day), on(m.t) * (m.night_e / PI * m.albedo + m.emit))
    };
    // a column line a structural bay apart (painted, or clad dark): the building's own grid, the same on every floor and
    // in every wing, its line's depth within the room's
    let g = r.frame;
    let (cw, cz, cs) = (mix(0.25, 0.35, h01(g, 91)), mix(2.5, 6.0, h01(g, 92)).min((0.6 * r.depth).max(2.5)), mix(7.2, 9.0, h01(g, 93)));
    let t1 = (cz - cw) / dn;
    if let Some(m) = &piece {
        if kf >= 1.0 && (m.t < t1 || t1 >= t) {
            return shade(m);
        }
    }
    let p = o + d * t;
    let (x, z) = (p.x.rem_euclid(tp.size.x), p.z);
    let c = dn * t;
    let fs = if plane == 0 { far_side(r.core, u + du * t, p.y, fp) } else { (0.0, 0.0, 0.0) };
    let (albedo, daylight, lamps, fit) = match plane {
        3 => {
            // the floor, under the furniture's mean cover where the pieces are under the footprint
            let k = tp.cover * (1.0 - kf);
            let a = tp.floor * (1.0 - k) + tp.cover_c * k;
            (a, day(c, 1.6), a * (tp.light(x, z, false) / PI), 0.0)
        }
        2 => {
            // the ceiling lit from the floor under it (the fittings' rows, darker toward the glass), and the fittings'
            // faces: all, those over the lit desks, or one in three (the cleaners')
            let a = vec3f(0.78, 0.78, 0.76);
            let on_fit = if !r.lit { 0.0 } else if r.state == 1 { smooth(0.3, 0.6, level(r, u + du * t, c)) } else { 1.0 };
            // (seen from the ray: from across the street 75-88 degrees off their axis, where their optics cut them off)
            let fit = if on_fit > 0.0 { on_fit * tp.fittings_at(x, z, fp, if r.state == 2 { 3 } else { 1 }, dv / (du * du + dv * dv + dn * dn).sqrt()) } else { 0.0 };
            (a, 0.6 * day(c, 2.2), a * (0.3 * tp.light(x, z, false) / PI), fit)
        }
        _ => {
            // the back wall the core's face: doors in it, one to about every other 3.6 m, dark wood or painted metal
            let a = if plane == 0 && kf > 0.0 {
                let (i, hd) = ((x / 3.6).floor(), r.seed ^ 0x2d);
                let hc = hash3_u32(i as i32, 0, 77, hd);
                let at = i * 3.6 + 0.3 + 2.2 * h01(hc, 1);
                let k = kf * (h01(hc, 2) < 0.55) as i32 as f32 * (1.0 - fs.2) * span(x, at, at + 0.95, fp) * span(p.y, -1.0, 2.1, fp);
                tp.wall * (1.0 - k) + pick(hc, 3, &[[0.3, 0.2, 0.12], [0.18, 0.18, 0.19], [0.45, 0.44, 0.42]]) * k
            } else {
                tp.wall
            };
            // (the back wall in the last row's scallops, falling toward the floor, and the light between the planes)
            let (dl, e) = if plane == 0 { (0.85 * (0.04 + 0.6 / (1.0 + (r.depth / 2.2).powi(2))), tp.wall_light(x, p.y) + 0.15 * tp.mean_e) } else { (day(c, 1.8), 0.4 * tp.light(x, z.min(tp.size.z), true)) };
            (a, dl, a * (e / PI), 0.0)
        }
    };
    let (mut pc, mut pl) = (albedo * daylight, on(t) * lamps + r.lamp * fit);
    if plane == 0 {
        (pc, pl) = far_look(pc, pl, fs);
    }
    let (pc, pl) = match &piece {
        Some(m) => {
            let (mc, ml) = shade(m);
            (mc * kf + pc * (1.0 - kf), ml * kf + pl * (1.0 - kf))
        }
        None => (pc, pl),
    };
    // the column: its face toward the glass and the side the ray passes, box filtered at their depth, in front of what
    // lies behind them
    if t1 >= t || piece.as_ref().is_some_and(|m| m.t < t1) {
        return (pc, pl);
    }
    let a = du / dn;
    let x1 = u + a * (cz - cw) - cs * h01(g, 94);
    let fc = foot.max(0.01) * (1.0 + t1);
    let w = (2.0 * cw * a.abs()).min(cs - 2.0 * cw);
    let front = pulse(x1, -cw, cw, cs, fc);
    let side = if a > 0.0 { pulse(x1, -cw - w, -cw, cs, fc) } else { pulse(x1, cw, cw + w, cs, fc) };
    let k = (front + side).min(1.0);
    if k <= 0.0 {
        return (pc, pl);
    }
    let ca = if h01(g, 95) < 0.7 { vec3f(0.62, 0.61, 0.58) } else { vec3f(0.3, 0.3, 0.31) };
    let e = tp.light((off + (u + a * cz - r.x0) * sgn).rem_euclid(tp.size.x), cz, true);
    (pc * (1.0 - k) + ca * (day(cz, 1.6) * (1.3 * front + 0.7 * side)), pl * (1.0 - k) + on(t1) * ca * (e * (0.45 * front + 0.3 * side) / PI))
}

/// The back of an office floor: the core's wall (its doors in it) along `core`, open
/// through the floor to the far side's windows either side of it: over a 0.8 m upstand, glass with a mullion every
/// 1.5 m. At `x` along the face and `y` up (footprint `f`) the shares of that far glass, of its frames, and of the
/// back open.
fn far_side(core: (f32, f32), x: f32, y: f32, f: f32) -> (f32, f32, f32) {
    let open = 1.0 - span(x, core.0, core.1, f);
    let (o, m) = (open * span(y, 0.8, 1.0e3, f), pulse(x, 0.0, 0.06, 1.5, f));
    (o * (1.0 - m), o * m, open)
}

/// The back wall's look `pc` (by day) and `pl` (its lamps' light) where `far_side`'s shares `fs` open it: the outside
/// through the far glass by day (0.4 of the face's irradiance over pi), dark at night but for the room mirrored in it
/// (0.08 of the wall's light); its frames dark metal lit as the wall.
fn far_look(pc: Vec3f, pl: Vec3f, fs: (f32, f32, f32)) -> (Vec3f, Vec3f) {
    let (g, m, _) = fs;
    (pc * (1.0 - g - 0.84 * m) + vec3f(0.4, 0.4, 0.4) * g, pl * (1.0 - 0.92 * g - 0.84 * m))
}

/// The daylight a room's plane gets at depth `c` (m) from its window wall, as a share of the face's (the window wall's
/// form factor, and a little light between the planes).
fn day(c: f32, k: f32) -> f32 {
    0.04 + 0.45 / (1.0 + (c / k) * (c / k))
}

/// The room's planes along the ray: a factor on the face's irradiance over pi and the lamps' light.
fn room_planes(u: f32, v: f32, (du, dv, dn): (f32, f32, f32), r: Room, foot: f32, ins: &Interiors) -> (Vec3f, Vec3f) {
    // the glass above the ceiling's plane (a window's head higher than an office's suspended ceiling) shows the dark
    // void over it, not the ceiling at no depth; the entry point otherwise inside the room (a footprint's middle can
    // lie just past its window)
    if v > r.clear {
        return (vec3f(0.05, 0.05, 0.05), Vec3f::default());
    }
    let (u, v) = (u.clamp(r.x0, r.x1), v.max(0.0));
    let tb = r.depth / dn;
    let ts = if du > 1.0e-6 { (r.x1 - u) / du } else if du < -1.0e-6 { (r.x0 - u) / du } else { f32::INFINITY };
    let tv = if dv > 1.0e-6 { (r.clear - v) / dv } else if dv < -1.0e-6 { -v / dv } else { f32::INFINITY };
    let t = tb.min(ts.max(0.0)).min(tv.max(0.0));
    let c = dn * t;
    if let Some((i, off, sgn)) = r.tpl {
        if let Some(tp) = ins.templates.get(i as usize) {
            let plane = if t == tb { 0 } else if t == ts { 1 } else if dv > 0.0 { 2 } else { 3 };
            return office_room(u, v, (du, dv, dn), &r, foot, (tp, off, sgn), t, plane);
        }
    }
    let h = r.seed;
    let wall = if r.office && !r.shop { ins.far.wall } else if r.office { vec3f(0.68, 0.67, 0.64) } else { pick(h, 1, &[[0.70, 0.69, 0.66], [0.72, 0.67, 0.58], [0.58, 0.58, 0.57], [0.45, 0.52, 0.46], [0.44, 0.48, 0.56]]) };
    let floor = if r.office {
        pick(h, 2, &[[0.09, 0.10, 0.12], [0.14, 0.14, 0.15], [0.30, 0.29, 0.27]])
    } else if r.kind == 4 {
        // a kitchen's tiles
        pick(h, 2, &[[0.55, 0.54, 0.5], [0.3, 0.3, 0.3], [0.45, 0.38, 0.3]])
    } else {
        pick(h, 2, &[[0.30, 0.20, 0.12], [0.52, 0.50, 0.46], [0.12, 0.11, 0.10], [0.36, 0.34, 0.31]])
    };
    let ceiling = vec3f(0.78, 0.78, 0.76);
    let (mut albedo, mut daylight) = if t == tb {
        (wall, 0.04 + 0.6 / (1.0 + (r.depth / 2.2).powi(2)))
    } else if t == ts {
        (wall, day(c, 1.8))
    } else if dv > 0.0 {
        (ceiling, 0.6 * day(c, 2.2))
    } else {
        (floor, day(c, 1.6))
    };
    let fp = foot.max(0.01) * (1.0 + t);
    // a home's furniture by its type as boxes (u, v, c in from the glass), faded to the planes under the footprint:
    // a sofa at the back wall (a TV's cabinet by the left one), a bed, a kitchen's counters and cupboards, an island
    let (t0, mut t, mut up) = (t, t, false);
    let kf = lod(0.8, fp);
    if r.kind > 0 && kf > 0.0 {
        let (d, m, w) = (r.depth, 0.5 * (r.x0 + r.x1), r.x1 - r.x0);
        let b = |u0: f32, u1: f32, v0: f32, v1: f32, c0: f32, c1: f32| (vec3f(u0, v0, c0), vec3f(u1, v1, c1));
        let sw = (0.5 * w - 0.3).min(1.1);
        let boxes = match r.kind {
            1 | 2 => [b(m - sw, m + sw, 0.0, 0.45, d - 0.95, d), b(m - sw, m + sw, 0.0, 0.85, d - 0.25, d), if r.kind == 2 { b(r.x0, r.x0 + 0.45, 0.0, 0.5, 0.3 * d, 0.3 * d + 1.6) } else { b(0.0, 0.0, 0.0, 0.0, 0.0, 0.0) }],
            3 => {
                let bw = if w < 2.6 { 0.45 } else { 0.8 };
                [b(m - bw, m + bw, 0.0, 0.55, d - 2.05, d), b(m - bw - 0.05, m + bw + 0.05, 0.0, 1.05, d - 0.1, d), b(m + bw + 0.1, m + bw + 0.55, 0.0, 0.5, d - 0.45, d)]
            }
            _ => [b(r.x0, r.x1, 0.0, 0.92, d - 0.62, d), b(r.x0, r.x1, 1.5, 2.2, d - 0.36, d), if d > 5.0 { b(m - 0.9, m + 0.9, 0.0, 0.92, d - 2.6, d - 1.7) } else { b(0.0, 0.0, 0.0, 0.0, 0.0, 0.0) }],
        };
        let (o, dd) = (vec3f(u, v, 0.0), vec3f(du, dv, dn));
        let inv = vec3f(1.0 / du, 1.0 / dv, 1.0 / dn);
        for (k, (lo, hi)) in boxes.into_iter().enumerate() {
            if let Some((tb_, n)) = super::trace::hit_box(lo, hi, o, dd, inv).filter(|h| h.0 < t) {
                t = tb_;
                up = n.y > 0.5;
                let fab = pick(h, 40 + k as u32, &[[0.55, 0.54, 0.52], [0.25, 0.25, 0.27], [0.2, 0.26, 0.4], [0.45, 0.32, 0.22], [0.62, 0.6, 0.56]]);
                let a = if r.kind == 4 { if k == 0 && up { vec3f(0.5, 0.48, 0.44) } else { pick(h, 44, &[[0.8, 0.79, 0.76], [0.42, 0.3, 0.2], [0.3, 0.32, 0.33]]) } } else { fab };
                albedo = a * kf + albedo * (1.0 - kf);
                daylight = day(dn * t, 1.6) * if up { 1.0 } else { 0.7 };
            }
        }
    }
    let c = dn * t;
    let mut lamps = Vec3f::default();
    if r.lit {
        if r.office {
            // a shop's floor EN 12464-1's 300 lx, its 0.6 m panels on the 2.4 m grid their lumens give, faces by a cos
            // cut-off; an office floor's planes and fittings as the templates' (interior.rs `Far`), so far and near agree
            let fr = &ins.far;
            let uc = u + du * t;
            let lv = level(&r, uc, c);
            let e = if r.shop { 1.2 * OFFICE_LAMP_LIGHT } else if t == tb { fr.back } else if t == ts { fr.side } else if dv > 0.0 { 0.3 * fr.floor } else { fr.floor };
            lamps = albedo * r.lamp * (e * lv);
            if t == tv && dv > 0.0 {
                // (their mean where only some are on)
                let (grid, face) = if r.shop { (2.4, 1.5 * PANEL_NITS * dv.min(1.0)) } else { (0.6 / fr.cover.sqrt(), fr.face(dv)) };
                let k = pulse(uc, 0.6, 1.2, grid, fp) * pulse(c, 0.6, 1.2, grid, fp);
                lamps = lamps * (1.0 - k) + r.lamp * (face * k * lv);
            }
        } else {
            // a TV's light falls off from its left wall; a box's sides take less than its top
            let uc = u + du * t;
            let tv_k = if r.kind == 2 { 0.4 + 1.6 * (-(uc - r.x0) / 1.4).exp() } else { 1.0 };
            lamps = albedo * r.lamp * (HOME_LAMP_LIGHT * gain(&r) * tv_k * if t < t0 && !up { 0.7 } else { 1.0 });
            if t == t0 && t == tv && dv > 0.0 {
                let k = if r.kind == 4 || r.kind == 1 && h01(h, 26) < 0.5 {
                    // downlights on a 1.2 m grid (a kitchen's, half the living rooms'): 12 cm lenses
                    pulse(uc - r.x0, 0.54, 0.66, 1.2, fp) * pulse(c, 0.54, 0.66, 1.2, fp) * (DOWN_NITS / HOME_SHADE)
                } else if r.kind == 2 {
                    0.0
                } else {
                    // the lamp's shade under the ceiling, in the room's middle
                    let mid = 0.5 * r.depth;
                    span(uc - 0.5 * (r.x0 + r.x1), -0.22, 0.22, fp) * span(c, mid - 0.22, mid + 0.22, fp)
                };
                lamps = lamps * (1.0 - k.min(1.0)) + r.lamp * (HOME_SHADE * k);
            } else if t == t0 && dv < 0.0 && t == tv && (r.kind == 4 || r.kind == 1 && h01(h, 26) < 0.5) {
                // their warm pools on the floor (mean 1 over the grid)
                let q = |x: f32| 0.5 + 0.5 * (2.0 * PI * (x - 0.6) / 1.2).cos();
                lamps = lamps * (1.0 + 1.3 * lod(1.2, fp) * (q(uc - r.x0) * q(c) - 0.25));
            } else if r.kind == 2 && t == t0 && t == ts && du < 0.0 {
                // the TV's screen on the left wall over its cabinet
                let k = kf * span(v + dv * t, 0.7, 1.35, fp) * span(c, 0.3 * r.depth + 0.15, 0.3 * r.depth + 1.45, fp);
                albedo = albedo * (1.0 - k) + vec3f(0.02, 0.02, 0.02) * k;
                lamps = lamps * (1.0 - k) + r.lamp * (TV_NITS * k);
            }
        }
    }
    let k = if t == tb { 0.85 } else { 1.0 };
    if t == tb && r.office && !r.shop {
        return far_look(albedo * (daylight * k), lamps, far_side(r.core, u + du * t, v + dv * t, fp));
    }
    (albedo * (daylight * k), lamps)
}

/// An office building's blinds (one kind a building, `office_cover`): the share of a window they cover (the mean of
/// `room`'s drops with the stack, a venetian's slats and the vertical vanes as they are turned),
/// what they pass of the room's light behind them (times their palette's mean `0.5 + 0.8 lum`), and their mean colour
/// by day (the palette's, a venetian's slats 0.83 of it).
fn blind_of(cover: Cover) -> (f32, f32, Vec3f) {
    match cover {
        Cover::Venetian => (0.38, PASS_VENETIAN * 1.04, vec3f(0.575, 0.567, 0.545)),
        Cover::Vertical => (0.39, PASS_ROLLER * 1.04, vec3f(0.681, 0.671, 0.646)),
        _ => (0.455, PASS_SCREEN * 0.9, vec3f(0.505, 0.498, 0.478)),
    }
}

/// An office building's kind of blinds: screen roller blinds (white, beige, grey, dark), pale venetians, or vertical
/// blinds (Portland's, the Lipstick view's).
fn office_cover(st: &Style) -> Cover {
    let b = h01(st.seed, 30);
    if b < 0.3 { Cover::Venetian } else if b < 0.5 { Cover::Vertical } else { Cover::Roller }
}

/// The mean over the views of a far office room's lamps' light through its open glass (`room_planes` without a
/// template, scene units): each plane's share of the views (35 degrees along, 25 up into rooms 6-13 m deep, 2.9 m
/// clear; the floor's times its colour 0.177) times its light and colour, and the fittings' faces by their cut-off.
fn far_mean(fr: &super::interior::Far) -> f32 {
    let w = lum(fr.wall);
    0.1605 * w * fr.back + 0.2386 * w * fr.side + 0.3148 * 0.78 * 0.3 * fr.floor + 0.0373 * fr.floor + fr.cover * fr.face * ((1.0 - fr.cut2) * 0.1267 + fr.cut2 * 0.0516)
}

/// What a lit room gives a window it is under the footprint of (its lamps' light, nothing when they are off): an
/// office's panels and planes where its blinds are up, its screens' glow where they are down; a home's lamp on the
/// planes in the open half, through the coverings in the rest. The skyline's rule: the far windows still burn room
/// by room until the window itself is under the footprint.
fn room_glow(r: &Room) -> Vec3f {
    if !r.lit {
        return Vec3f::default();
    }
    if r.office {
        let (b, pass, _) = blind_of(r.cover);
        r.lamp * (mean_level(r) * ((1.0 - b) * far_mean(&Interiors::shared().far) + b * OFFICE_LAMP_LIGHT * 0.7 * pass))
    } else {
        r.lamp * (HOME_LAMP_LIGHT * gain(r) * (0.5 * 0.45 + 1.1 * 0.2 * 0.55))
    }
}

/// A lit room seen through a far window (a mass's): the room's planes along the one ray (`room_planes`) where
/// nothing hangs in front, the coverings' glow over the rest; no furniture. Its mean over the views is `room_glow`'s.
fn far_glow(u: f32, v: f32, dl: (f32, f32, f32), r: Room, foot: f32, ins: &Interiors) -> Vec3f {
    let planes = room_planes(u, v, dl, Room { tpl: None, ..r }, foot, ins).1;
    if r.office {
        let (b, pass, _) = blind_of(r.cover);
        planes * (1.0 - b) + r.lamp * (b * OFFICE_LAMP_LIGHT * 0.7 * pass * mean_level(&r))
    } else {
        // the open half shows the room, the coverings over the rest pass their share
        planes * 0.45 + r.lamp * (HOME_LAMP_LIGHT * gain(&r) * 1.1 * 0.2 * 0.55)
    }
}

/// The mean of `room` over many windows (the last level of detail): the coverings' shares as `room_of` draws
/// them, a blind down over about half its window, the planes in their mean daylight; the lamps' mean light (`room_glow`
/// times the share lit, in the lamps' mean colour).
fn room_mean(st: &Style, lamps: &Lamps) -> (Vec3f, Vec3f) {
    let planes = vec3f(0.42, 0.41, 0.39) * 0.09;
    let office = st.zone == Zone::Office;
    let probe = |office: bool| Room { x0: 0.0, x1: 1.0, depth: 1.0, clear: 1.0, seed: 0, office, cover: if office { office_cover(st) } else { Cover::Bare }, fabric: Vec3f::default(), lit: true, shop: false, lamp: if office { lamps.office[1] } else { lamps.mean }, night: lamps.night, tpl: None, kind: 0, state: 0, core: (0.0, 0.0), frame: 0 };
    if office {
        let (blind, _, bc) = blind_of(office_cover(st));
        let on = mix(office_lit(lamps.lit), lamps.night_share() * NIGHT_LEVEL, lamps.night);
        (bc * blind + planes * (1.0 - blind), room_glow(&probe(true)) * on)
    } else {
        // bare 0.18, net 0.28, curtains 0.22 (open to the sides 0.35 of the width, the middle half net), blinds 0.32
        let fabric = vec3f(0.5, 0.45, 0.38);
        let net = vec3f(0.74, 0.73, 0.69) * (0.5 * 0.93);
        let f = planes * 0.18 + (net + planes * 0.32) * (0.28 + 0.22 * 0.65 * 0.5) + fabric * (0.93 * 0.22 * 0.35) + planes * (0.22 * 0.65 * 0.5) + (fabric * 0.5 + planes * 0.5) * 0.32;
        let on = mix(home_lit(lamps.lit), lamps.night_share(), lamps.night);
        (f, room_glow(&probe(false)) * on)
    }
}

/// The share of office floors with their lamps on (offices are lit by day), of homes with a lamp on, from the owner's
/// Lit windows (0..1, 0.25 by default): none at 0, 70 % of the offices at the default, all at 1.
fn office_lit(lit: f32) -> f32 {
    if lit < 0.25 { 2.8 * lit } else { (0.7 + 0.4 * (lit - 0.25)).min(1.0) }
}

fn home_lit(lit: f32) -> f32 {
    0.2 * lit
}

/// The room a window opens into: rooms of one to three windows in flats and masonry (the skyline's rooms), a wing of
/// a third of the face on an office floor, deep to its core; how it is dressed and whether its lamps are on.
fn room_of(st: &Style, iu: f32, iv: f32, nb: f32, bay: f32, side: u32, lamps: &Lamps) -> Room {
    let office = st.zone == Zone::Office;
    let hr = |b: f32| hash3_u32(b as i32, iv as i32, side as i32 + 8, st.seed);
    // (a hotel's rooms one bay each, alike: sheers, or curtains of the hotel's one colour, a bed)
    let hotel = st.zone == Zone::Hotel;
    let (a, b) = if office {
        let ws = (nb / 3.0).round().max(1.0);
        let a = (iu / ws).floor() * ws;
        (a, (a + ws).min(nb))
    } else if hotel {
        (iu, iu + 1.0)
    } else {
        // a wall after bay k where its hash says so, at most three bays a room
        let (mut a, mut b) = (iu, iu + 1.0);
        while a > 0.0 && iu - a < 2.0 && h01(hr(a - 1.0), 1) > 0.5 {
            a -= 1.0;
        }
        while b < nb && b - a < 3.0 && h01(hr(b - 1.0), 1) > 0.5 {
            b += 1.0;
        }
        (a, b)
    };
    let seed = hr(a + 1000.0);
    let depth = if office { mix(6.0, 13.0, h01(seed, 3)) } else { mix(3.5, 6.0, h01(seed, 3)) };
    let pick = |k: u32, c: &[[f32; 3]]| pick(seed, k, c);
    let (cover, fabric) = if office {
        // an office's blinds, a building's kind of them (`office_cover`); every room has them
        let cover = office_cover(st);
        (cover, if cover != Cover::Roller { pick(25, &[[0.78, 0.78, 0.76], [0.66, 0.66, 0.66], [0.64, 0.61, 0.55]]) } else { pick(25, &[[0.7, 0.69, 0.66], [0.62, 0.6, 0.55], [0.5, 0.5, 0.49], [0.2, 0.2, 0.21]]) })
    } else if hotel {
        let r = h01(seed, 22);
        (if r < 0.12 { Cover::Bare } else if r < 0.4 { Cover::Sheer } else { Cover::Drapes }, super::lots::pick(st.seed, 25, &[[0.62, 0.56, 0.45], [0.5, 0.42, 0.32], [0.32, 0.08, 0.09], [0.7, 0.68, 0.64], [0.3, 0.3, 0.3]]))
    } else {
        let r = h01(seed, 22);
        if r < 0.18 {
            (Cover::Bare, Vec3f::default())
        } else if r < 0.46 {
            (Cover::Sheer, Vec3f::default())
        } else if r < 0.68 {
            let c = &[[0.62, 0.56, 0.45], [0.5, 0.42, 0.32], [0.32, 0.08, 0.09], [0.12, 0.2, 0.14], [0.12, 0.16, 0.28], [0.3, 0.3, 0.3], [0.55, 0.42, 0.2], [0.7, 0.68, 0.64]];
            (Cover::Drapes, pick(25, c))
        } else if r < 0.84 {
            (Cover::Roller, pick(25, &[[0.62, 0.6, 0.55], [0.55, 0.55, 0.55], [0.5, 0.45, 0.36], [0.35, 0.36, 0.38], [0.75, 0.74, 0.7]]))
        } else {
            (Cover::Venetian, pick(25, &[[0.72, 0.72, 0.7], [0.56, 0.57, 0.58], [0.4, 0.28, 0.17]]))
        }
    };
    // whether its lamps are on: by day an office's floors and a few homes (the owner's Lit windows); at night the
    // skyline's rule (city.rs): floors lit in zones of three (a zone's share 0.35 or 1.5 times the building's), a
    // floor's occupancy, wings of a third of the face, rooms within them; the evening moves room by room from one to
    // the other
    let day_on = h01(seed, 24) < if office { office_lit(lamps.lit) } else { home_lit(lamps.lit) };
    let zone = h01(hash3_u32((iv / 3.0).floor() as i32, side as i32, 51, st.seed), 1);
    let hf = hash3_u32(iv as i32, side as i32, 52, st.seed);
    let pfl = ((lamps.win_d() * (0.3 + 1.4 * h01(st.seed, 50))).clamp(0.0, 1.0) * if zone < 0.5 { 0.35 } else { 1.5 }).clamp(0.0, 1.0);
    let occ = 0.3 + 0.7 * h01(hf, 3);
    let wing = h01(hash3_u32(iv as i32, side as i32 * 4 + ((iu / nb * 3.0).floor() as i32).min(2), 53, st.seed), 1);
    let night_on = h01(hf, 1) < 0.95 * pfl && wing < 0.5 + 0.5 * occ && h01(seed, 54) < occ;
    let by_night = h01(seed, 55) < lamps.night;
    let lit = if by_night { night_on } else { day_on };
    // an office floor at night (the owner's H3): all its panels on, a few desks lit on a dark floor, or the cleaners'
    let s = h01(hf, 4);
    let state = if office && by_night { if s < 0.3 { 1 } else if s < 0.45 { 2 } else { 0 } } else { 0 };
    // the lamps' colour by the floor's draw: the skyline's warm, its cool, its green-white fluorescent; an office floor
    // the office kit's 4000 K, now and then a floor at another white (the cleaners' a cool one)
    let x = h01(hf, 2);
    let mut lamp = if !office {
        lamps.colours[if x < 0.62 { 0 } else if x < 0.86 { 1 } else { 2 }]
    } else if state == 2 {
        lamps.colours[1 + (x < 0.5) as usize]
    } else {
        [lamps.office[0], lamps.colours[0], lamps.colours[1], lamps.colours[2]][if x < 0.7 { 0 } else if x < 0.84 { 1 } else if x < 0.94 { 2 } else { 3 }]
    };
    // a home's room by its type (Procedural Interiors' idea): a TV's room in its screen's tint, a kitchen's neutral
    let x = h01(seed, 27);
    let kind = if office { 0 } else if hotel { 3 } else if x < 0.22 { 1 } else if x < 0.42 { 2 } else if x < 0.72 { 3 } else { 4 };
    if kind == 2 {
        lamp = pick(28, &[[0.45, 0.62, 1.0], [0.6, 0.75, 1.0], [0.85, 0.9, 1.0], [0.7, 0.8, 0.75]]);
        lamp = lamp / lum(lamp);
    } else if kind == 4 && h01(seed, 29) < 0.3 {
        lamp = lamps.shop[1];
    }
    // an office's room: one of the office kit's templates (interior.rs), offset along the wing and mirrored by its seed
    let tpl = office.then(|| (((h01(seed, 60) * 6.0) as u8).min(5), 40.0 * h01(seed, 61), if h01(seed, 62) < 0.5 { 1.0 } else { -1.0 }));
    // (an office's core 0.4-0.65 of the face long, off its middle by up to a fifth of it, the same up the building)
    let (len, hc) = (nb * bay, hash3_u32(side as i32, 0, 79, st.seed));
    let (cl, cm) = (len * mix(0.4, 0.65, h01(hc, 1)), len * mix(0.3, 0.7, h01(hc, 2)));
    let core = (cm - 0.5 * cl, cm + 0.5 * cl);
    Room { x0: a * bay, x1: b * bay, depth, clear: st.storey - if office { 0.9 } else { 0.35 }, seed, office, cover, fabric, lit, shop: false, lamp, night: lamps.night, tpl, kind, state, core, frame: hc }
}

/// A face of `part` (style `st`) where `h` met it; `dl` the view ray in the face's frame (along, up, into the face),
/// `sl` the sun's (toward it), `foot` the footprint along and up (m); `inner` a parapet's inner face (plain wall);
/// `lamps` the kit's own light (the owner's Lit windows, the evening).
#[allow(clippy::too_many_arguments)]
pub fn face(part: &Part, st: &Style, h: &Hit, dl: (f32, f32, f32), sl: (f32, f32, f32), foot: (f32, f32), wear: f32, inner: bool, lamps: &Lamps, ins: &Interiors) -> Look {
    let n = h.n;
    let ta = vec3f(n.z, 0.0, -n.x);
    let (e0, len) = super::relief::ends(part, n);
    let u = h.p.dot(ta) - e0;
    let y = h.p.y;
    let (fu, fv) = foot;
    let f = fu.max(fv);
    let side = if n.x > 0.5 { 1 } else if n.x < -0.5 { 2 } else if n.z > 0.5 { 3 } else { 4 };
    let seed = st.seed ^ (side * 0x9e37);
    let top = part.hi.y;
    // (a corner's cut has no relief and no neighbour) whether the face's ends at u 0 and at its length are open corners
    // (no building against the face beside them)
    let bit = if n.x.abs() < 0.9 && n.z.abs() < 0.9 { 0 } else { 1u8 << (side - 1) };
    let open = |k: u8| bit != 0 && part.party & (1 << (k - 1)) == 0;
    let (exl, exr) = (open([0, 3, 4, 2, 1][side as usize]), open([0, 4, 3, 1, 2][side as usize]));
    // the foreground's buildings (the owner's rule: detail only where the eye looks) are drawn in full; the rest are
    // masses with the grid's mean pattern: the wall its tone, no room, no jambs, no streaks
    let mut w0 = if st.detail { wall(st, u, y, f, wear, top - y, seed) } else { st.base * (1.0 + 0.05 * gl(u, y, 4.0, f, seed)) * (1.0 - 0.18 * wear * (-y / 6.0).exp()) };
    let mut look = Look::default();
    if part.role == Role::Sign {
        (look.opaque, look.emit) = sign(part, st, u, len, y, foot, side, lamps);
        return look;
    }
    if part.role.plant() {
        look.opaque = plant_side(part, st, h, u, len, y, foot, w0, side);
        return look;
    }
    if !inner && part.party & bit != 0 {
        // a party wall (another building stands against it): blank where it rises over its neighbour, under its coping;
        // its material and wear at any distance (a mass's too: no windows to give it a pattern), weathered as an
        // exposed end wall is, and the runs off its coping the whole length of it (a clean city's clean: none at Wear 0)
        let wa = 1.0f32.min(wear * 1.4 + wear.min(0.1));
        let mut w = wall(st, u, y, f, wa, top - y, seed);
        let (cov, near) = curtain(u, top - 0.06 - y, fu, 1.1, 1.5 + 5.0 * wa, 0.35 + 0.5 * wa, false, seed ^ 0x9a);
        w *= 1.0 - cov * (0.15 + 0.3 * wa) * (0.6 + 0.4 * near);
        let lip = span(y, top - 0.06, top + 0.01, fv);
        look.opaque = w * (1.0 - lip) + vec3f(0.6, 0.59, 0.56) * lip;
        return look;
    }
    if inner {
        // a parapet's inner face: the wall under its coping (the coping's lip, lighter, its drip's shadow under it),
        // streaked where water runs off the coping's joints (a metre apart), and at its foot the roof's membrane turned
        // up under a metal flashing
        let roof = top - part.parapet;
        let lip = span(y, top - 0.06, top + 0.01, fv);
        let drip = span(y, top - 0.13, top - 0.06, fv);
        let kl = lod(1.0, fu);
        let joint = h01(hash3_u32(u.floor() as i32, side as i32, 31, st.seed), 1) * kl + 0.5 * (1.0 - kl);
        let streak = pulse(u, 0.0, 0.2, 1.0, fu) * joint * ((top - y) / part.parapet.max(0.1)).clamp(0.0, 1.0) * (0.25 + 0.4 * wear);
        let up = span(y, roof - 0.01, roof + 0.3, fv);
        let flash = span(y, roof + 0.3, roof + 0.36, fv);
        let wall = w0 * (0.9 * (1.0 - 0.35 * drip) * (1.0 - streak));
        let wall = wall * (1.0 - lip) + vec3f(0.6, 0.59, 0.56) * lip;
        look.opaque = wall * (1.0 - up - flash) + st.roof * (0.8 * up) + vec3f(0.5, 0.5, 0.5) * flash;
        return look;
    }
    // whole bays, a half pier at each corner
    let nb = (len / st.bay).round().max(1.0);
    let bay = len / nb;
    // a colour accent's column of bays; the streaks water leaves under the relief (the balconies' slabs, AC boxes)
    let paint = st.relief.column_at(st.seed, side, nb, bay, u, fu);
    if paint > 0.0 {
        w0 += (w0 * st.relief.paint / st.base - w0) * paint;
    }
    if st.detail && part.shell & bit != 0 {
        let (cov, rust) = super::relief::wall_stain(part, st, side, len, u, y, fu, wear);
        if cov > 0.0 {
            w0 = w0 * (vec3f(1.0, 1.0, 1.0) - vec3f(0.2, 0.32, 0.42) * (rust * cov)) * (1.0 - cov * (0.25 + 0.8 * wear));
        }
    }
    let roof = top - part.parapet;
    let ground = st.ground;
    let storey = st.storey;
    // a cornice standing out of this face (relief.rs) casts its own shadow: none painted
    let cornice = part.shell & bit != 0 && st.relief.cornice > 0.0;
    // the plinth at the foot, darker; quoins up a brick building's open corners, long and short blocks course by course;
    // render chipped off the corners by wear, the brick under it showing
    let e = if exl { u } else { f32::INFINITY }.min(if exr { len - u } else { f32::INFINITY });
    if st.detail && !inner {
        if part.lo.y < 0.5 && st.plinth > 0.0 {
            let k = span(y, -1.0, st.plinth, fv);
            w0 = w0 * (1.0 - k) + (st.base * 0.5 + vec3f(0.12, 0.12, 0.12)) * (k * (1.0 + 0.3 * span(y, st.plinth - 0.05, st.plinth, fv)));
        }
        if st.corner == 3 && st.wall == Wall::Brick && e < 1.0 {
            let kq = lod(0.32, fv);
            let wq = 0.7 + 0.2 * kq * if ((y / 0.32).floor() as i32) & 1 == 0 { 1.0 } else { -1.0 };
            let q = span(e, -1.0, wq, fu) * (1.0 - 0.35 * kq * pulse(y, 0.0, 0.015, 0.32, fv));
            w0 = w0 * (1.0 - q) + st.trim * q;
        }
        if st.wall == Wall::Render && wear > 0.0 && e < 0.6 {
            let c = smooth(0.0, 0.15, gl(u, y, 0.6, f, seed ^ 0xc4) + 0.5 * gl(u, y, 0.2, f, seed ^ 0xc5) - 1.6 * e + 0.6 * wear - 0.3);
            w0 = w0 * (1.0 - c) + vec3f(0.36, 0.22, 0.16) * c;
        }
    }
    let (zg, zu, zt) = if part.lo.y < 0.5 { (span(y, 0.0, ground, fv), span(y, ground, roof, fv), span(y, roof, top + 1.0, fv)) } else { (0.0, span(y, part.lo.y, roof, fv), span(y, roof, top + 1.0, fv)) };
    let vs = y - ground;
    let (iu, iv) = ((u / bay).floor(), (vs / storey).floor());
    let hw = hash3_u32(iu as i32, iv as i32, side as i32, st.seed);
    // each window's own variation, faded to its mean once the window is under the footprint
    let kw = if st.detail { lod(bay.min(storey), f) } else { 0.0 };
    let mut tilt = (st.wobble * kw * (h01(hw, 1) - 0.5) * 2.0, st.wobble * kw * (h01(hw, 2) - 0.5) * 2.0);
    if st.kind == Kind::Glass {
        // a curtain wall's pane is never flat: each sealed unit pillowed (two in three) or dished by its own gas's
        // pressure, its normal swinging across it from edge to edge (at an edge up to about its wobble), so each pane
        // mirrors its own piece of the sky and the city
        let p = 1.5 * st.wobble * kw * (h01(hw, 3) - 0.35);
        tilt.0 += p * (2.0 * (u / bay - iu) - 1.0);
        tilt.1 += p * (2.0 * (vs / storey - iv) - 1.0);
    }
    // what the glass passes: daylight in the room passes it twice, a lamp's light once
    let pass = pass_of(st);
    let tint = pass * pass;
    let mean = room_mean(st, lamps);
    // the light coming in through the window, its share along the face (the sun's where it is in front, else the sky's
    // from straight out), for the curtains' folds
    let lu = if sl.2 < 0.0 { (0.5 * sl.0 / (-sl.2).max(0.3)).clamp(-0.6, 0.6) } else { 0.0 };
    let room_at = |u: f32, v: f32, win: (f32, f32), sill: f32, head: f32| {
        if kw <= 0.0 {
            // a mass's window (or one under its detail's level): its room's lamps on or off by the rule, until the
            // window itself is under the footprint; a lit one shows its room's planes along the ray (its ceiling's
            // band with the panels' rows on an office floor, the floor below it), not a flat panel of its mean
            let kl = lod(bay.min(storey), f);
            if kl <= 0.0 {
                return mean;
            }
            let r = room_of(st, iu, iv, nb, bay, side, lamps);
            let g = if r.lit { far_glow(u.clamp(win.0, win.1), v, dl, r, f, ins) } else { Vec3f::default() };
            return (mean.0, g * kl + mean.1 * (1.0 - kl));
        }
        let r = room_of(st, iu, iv, nb, bay, side, lamps);
        let (c, g) = room(u, v, dl, r, win, sill, head, hw, f, lu, ins);
        (c * kw + mean.0 * (1.0 - kw), g * kw + mean.1 * (1.0 - kw))
    };
    let trim = st.trim;
    let (mut opaque, mut glass, mut room_k, mut glow_k) = (Vec3f::default(), 0.0f32, Vec3f::default(), Vec3f::default());
    let mut jamb = 0.0f32;
    let mut jc = Vec3f::default();
    // (an office's frame facade continuous along the face, a ribbon (sys 3), or up it between piers (sys 2))
    let (cu, cv) = (st.kind == Kind::Frame && st.sys == 3, st.kind == Kind::Frame && st.sys == 2);
    let mut shade_k = 0.0f32;
    let (mut cave_k, mut cave_c) = (0.0f32, Vec3f::default());
    // (a sys 1 curtain wall's opaque spandrel panels: dark bronze, stone, white frit or anthracite, each panel its own
    // tone; the frit and the anthracite are glass over their coat and still mirror a little)
    let panel = (st.kind == Kind::Glass && st.sys == 1).then(|| {
        let i = ((h01(st.seed, 59) * 4.0) as usize).min(3);
        let c = [[0.12, 0.1, 0.08], [0.55, 0.53, 0.5], [0.62, 0.63, 0.63], [0.09, 0.09, 0.1]][i];
        (vec3f(c[0], c[1], c[2]) * (1.0 + 0.16 * kw * (h01(hw, 4) - 0.5)), [0.0, 0.0, 0.3, 0.3][i])
    });
    // the parapet band: spandrel glass on a curtain wall (its spandrel panels where they are opaque), the wall's own
    // on the others (a masonry cornice's moulding a lighter band with its shadow line under it)
    if zt > 0.0 {
        match st.kind {
            Kind::Glass => {
                let m = pulse(u, 0.0, st.mullion, bay, fu).max(span(y, top - 0.12, top + 1.0, fv));
                if let Some((sp, sg)) = panel {
                    opaque += (trim * m + sp * (1.0 - m)) * zt;
                    glass += zt * (1.0 - m) * sg;
                } else {
                    opaque += trim * (zt * m);
                    glass += zt * (1.0 - m);
                }
            }
            Kind::Masonry => {
                opaque += trim * (zt * (0.98 - 0.25 * span(y, roof + 0.45, roof + 0.55, fv)));
            }
            _ => {
                opaque += w0 * zt * (1.0 - 0.3 * span(y, top - 0.1, top + 1.0, fv)) + trim * (zt * 0.3 * span(y, top - 0.1, top + 1.0, fv));
            }
        }
    }
    // the storeys (a painted cornice's shadow line under it on masonry without one in relief)
    let shadow = if st.kind == Kind::Masonry && !cornice { span(y, roof - 0.3, roof, fv) } else { 0.0 };
    opaque += w0 * (0.45 * shadow * zu);
    let upper = zu * (1.0 - shadow);
    if upper > 0.0 {
        match st.kind {
            Kind::Glass => {
                // a curtain wall: mullions at each bay's edge, transoms at the sill and the head; vision glass
                // between them, spandrel glass (dark behind) over the slabs
                // (sys 1: pressure caps `reveal` proud, the side toward the eye showing at a graze; opaque spandrel
                // panels of metal, stone or fritted glass, where the others' are glass over a dark void)
                let t = if st.sys == 1 && st.detail { st.reveal * dl.0 / dl.2.max(0.05) } else { 0.0 };
                let m = 0.5 * st.mullion;
                let mu = pulse(u, -m - t.max(0.0), m + (-t).max(0.0), bay, fu);
                let side = (mu - pulse(u, -m, m, bay, fu)).max(0.0);
                jamb += upper * side;
                jc += trim * (upper * side);
                let tr = pulse(vs, st.sill - 0.04, st.sill + 0.04, storey, fv).max(pulse(vs, storey - st.head - 0.04, storey - st.head + 0.04, storey, fv));
                let frame = 1.0 - (1.0 - mu) * (1.0 - 0.7 * tr);
                let vision = pulse(vs, st.sill, storey - st.head, storey, fv) * (1.0 - frame);
                let spandrel = (1.0 - frame - vision).max(0.0);
                let (sp, sg) = panel.unwrap_or((st.base * 0.6, 0.4));
                opaque += (trim * (frame - side).max(0.0) + sp * spandrel) * upper;
                glass += upper * (vision + sg * spandrel);
                if vision > 0.0 {
                    let (c, g) = room_at(u, vs - iv * storey, (iu * bay, (iu + 1.0) * bay), st.sill, storey - st.head);
                    room_k += c * (upper * vision);
                    glow_k += g * (upper * vision);
                }
            }
            _ => {
                // punched windows: the opening, the glass at the reveal's depth (the rest a jamb), a frame and a
                // mullion; sills, lintels; french doors by column; a contemporary block's each at its own place in its
                // bay (faded to the bay's mean only at a footprint of half a bay, so it keeps its place)
                let u = if st.kind == Kind::Contemporary && st.win < 0.9 && st.detail { u - (h01(hw, 18) - 0.5) * bay * (1.0 - st.win) * 0.9 * lod(2.0 * bay.min(storey), f) } else { u };
                let col = hash3_u32(iu as i32, 0, side as i32, st.seed ^ 0x77);
                // french doors by column on flats, and onto every balcony
                let door = matches!(st.kind, Kind::Flats | Kind::Tower | Kind::Slab) && h01(col, 1) < 0.25 || super::relief::opens(part, st, side, len, iu as i32, iv as i32);
                let sill = if door { 0.05 } else { st.sill };
                let a = 0.5 * bay * (1.0 - st.win);
                let b = bay - a;
                // a corner unlike the sides (the bay at an open end): its window wrapping round the corner, or a solid
                // pier; the sides' once the bay is under the footprint
                let kc = lod(bay, f) * kw * ((iu == 0.0 && exl) || (iu == nb - 1.0 && exr)) as i32 as f32;
                let (a, b) = if st.corner == 1 { (if iu == 0.0 { a * (1.0 - kc) } else { a }, if iu == nb - 1.0 { b + a * kc } else { b }) } else { (a, b) };
                let pu = |x: f32, a: f32, b: f32| pulse(x, a, b, bay, fu);
                let keep = if st.corner == 2 { 1.0 - kc } else { 1.0 };
                // an office tower's plant storeys: solid wall
                let keep = if plant_storey(st, roof, iv) { 0.0 } else { keep };
                // a warehouse's window: a segmental arch over it (its head rising 0.3 m to the middle), steel glazing bars
                let t = 2.0 * (u - iu * bay - a) / (b - a) - 1.0;
                let head = storey - st.head + if st.ware { 0.3 * (1.0 - t * t).max(0.0) } else { 0.0 };
                let o = pu(u, a, b) * if cv { 1.0 } else { pulse(vs, sill, head, storey, fv) } * keep;
                // the glass at the reveal's depth seen through the opening: the opening and its image shifted by the
                // reveal's parallax, both of the same window (at a graze a deep reveal shows its jamb, never the
                // next window's glass); the pane the same inside its frame
                let dn = dl.2.max(0.05);
                let reveal = if st.detail { st.reveal } else { 0.0 };
                let (su, sv) = (reveal * dl.0 / dn, reveal * dl.1 / dn);
                let (gu, gv) = (u + su, vs + sv);
                // (a ribbon's glass runs on along the face, a mullion at each bay; between piers the recess runs on up
                // the face, the spandrel and the glass in its plane)
                let tu = |i: f32| if cu { if i > 0.0 { pu(gu, 0.5 * i, bay - 0.5 * i) } else { 1.0 } } else { pu(u, a.max(a + i - su), b.min(b - i - su)) };
                let tv = |i: f32| if cv { pulse(gv, sill + i, head - i, storey, fv) } else { pulse(vs, sill.max(sill + i - sv), head.min(head - i - sv), storey, fv) };
                let through = |i: f32| tu(i) * tv(i) * keep;
                let seen = if cv { tu(0.0) * keep } else { through(0.0) };
                let pane = through(st.mullion);
                // (an office's window a fixed pane, a mullion only in a wide one, a top light over a transom in some
                // buildings; a home's or a hotel's its two leaves)
                let ofc = st.zone == Zone::Office;
                let centre = pu(gu, 0.5 * bay - 0.5 * st.mullion, 0.5 * bay + 0.5 * st.mullion);
                let mid = if ofc {
                    // (lights about 1.35 m wide: a wide window two or three, a ribbon's bay one)
                    let n = ((b - a) / 1.35).round().max(1.0);
                    let c = if n > 1.0 { pulse(gu - iu * bay - a, -0.5 * st.mullion, 0.5 * st.mullion, (b - a) / n, fu) } else { 0.0 };
                    let t = if h01(st.seed, 57) < 0.55 { pulse(gv, head - 0.55 - 0.5 * st.mullion, head - 0.55 + 0.5 * st.mullion, storey, fv) } else { 0.0 };
                    1.0 - (1.0 - c) * (1.0 - t)
                } else {
                    centre * (st.kind != Kind::Masonry || st.win * bay > 0.9) as i32 as f32
                };
                let mut g = (pane * (1.0 - mid)).max(0.0);
                if st.ware {
                    let km = lod(0.45, f);
                    let bars = 1.0 - (1.0 - pulse(gu - iu * bay - a, 0.0, 0.035, (b - a) / ((b - a) / 0.45).round().max(1.0), fu)) * (1.0 - pulse(gv - iv * storey - sill, 0.0, 0.035, 0.5, fv));
                    g *= 1.0 - bars * km - 0.15 * (1.0 - km);
                }
                let frame = (through(0.0) - g).max(0.0);
                // the reveal's own shadow: what lies under the head and beside the jamb toward the sun (the window's
                // plane walked toward the sun by the reveal's depth leaves the opening)
                let sh = if reveal > 0.0 && sl.2 < -0.02 {
                    // (this window's own opening, never the next one's: walked past it, all of it lies in the shadow;
                    // the repeating mean once the footprint spans a bay or a storey)
                    let (ru, rv) = (reveal * sl.0 / -sl.2, reveal * sl.1 / -sl.2);
                    let (ku, kv) = (lod(bay, fu), lod(storey, fv));
                    let lu = if cu { 1.0 } else { ku * span(gu - iu * bay + ru, a, b, fu) + (1.0 - ku) * pu(gu + ru, a, b) };
                    let lv = if cv { 1.0 } else { kv * span(gv - iv * storey + rv, sill, head, fv) + (1.0 - kv) * pulse(gv + rv, sill, head, storey, fv) };
                    1.0 - lu * lv
                } else {
                    0.0
                };
                // the reveal hides the sky from what lies in it: a point s under the head sees it over the soffit's edge
                // only (s / hypot(s, d)), between the jambs likewise; its frame takes that share (its mean once under the
                // footprint). Its glass mirrors the reveal's faces where its image runs into them: from below a band
                // under the head d * up / in high
                let (ao, cave) = if reveal > 0.0 {
                    let x = gu - iu * bay;
                    let open = |l: f32| l.max(0.0) / (l * l + reveal * reveal).sqrt();
                    let mo = |h: f32| ((h * h + reveal * reveal).sqrt() - reveal) / h.max(0.01);
                    let kv = lod(head - sill, fv);
                    let oh = if cv { 1.0 } else { kv * open(head - (gv - iv * storey)) + (1.0 - kv) * mo(head - sill) };
                    let os = if cu { 1.0 } else { let ku = lod(b - a, fu); ku * 0.5 * (open(x - a) + open(b - x)) + (1.0 - ku) * mo(b - a) };
                    let band = |w: f32, x: f32, lo: f32, hi: f32, p: f32, f: f32| if w > 0.0 { pulse(x, lo.max(hi - w), hi, p, f) } else { 0.0 };
                    let up = if cv { 0.0 } else { band(reveal * dl.1 / dn, gv, sill, head, storey, fv) };
                    let along = if cu { 0.0 } else { band(reveal * dl.0 / dn, gu, a, b, bay, fu).max(band(-reveal * dl.0 / dn, -gu, -b, -a, bay, fu)) };
                    (0.15 + 0.85 * oh * os, 1.0 - (1.0 - up) * (1.0 - along))
                } else {
                    (1.0, 0.0)
                };
                // homes' external roller shutters (a building has them or not), or exterior louvres in their box over the
                // window (offices, new flats), each down to its own height: their slats in the opening over the glass
                let home = matches!(st.zone, Zone::Mixed | Zone::Homes);
                let shutters = home && h01(st.seed, 31) < if st.kind == Kind::Flats { 0.45 } else { 0.2 };
                let lv = st.louvre && !shutters;
                let ec = if lv { pick(st.seed, 34, &[[0.6, 0.61, 0.6], [0.16, 0.16, 0.17], [0.74, 0.74, 0.72], [0.33, 0.27, 0.2]]) } else { pick(st.seed, 32, &[[0.72, 0.71, 0.68], [0.6, 0.55, 0.45], [0.45, 0.45, 0.44], [0.3, 0.2, 0.12], [0.18, 0.28, 0.2]]) };
                if (shutters || lv) && g > 0.0 {
                    let drops = if lv { [0.0, 0.0, 0.25, 0.6, 1.0, 1.0, 1.0] } else { [0.0, 0.0, 0.0, 0.3, 0.5, 0.8, 1.0] };
                    let s = drops[(h01(hw, 12) * 7.0) as usize % 7] * kw + if lv { 0.58 } else { 0.37 } * (1.0 - kw);
                    let gl = gv - iv * storey;
                    let shut = span(gl, head - s * (head - sill), head + 1.0, fv);
                    let (pitch, gap, dp) = if lv { (0.09, 0.025, 0.25) } else { (0.045, 0.006, 0.07) };
                    let slats = 1.0 - dp + dp * lod(pitch, f) * (1.0 - 2.0 * pulse(gl, 0.0, gap, pitch, fv));
                    opaque += ec * (slats * g * shut * upper);
                    g *= 1.0 - shut;
                }
                // now and then a leaf stands open (a casement turned in on its hinge): its pane mirrors another part
                // of the sky or the street
                if home && !door && kw > 0.0 && h01(hw, 13) < 0.08 {
                    let left = (gu - iu * bay) < 0.5 * bay;
                    if left == (h01(hw, 14) < 0.5) {
                        tilt.0 += kw * (0.3 + 0.5 * h01(hw, 15)) * if left { 1.0 } else { -1.0 };
                        look.open = true;
                    }
                }
                jamb += upper * (o - seen).max(0.0);
                jc += w0 * (upper * (o - seen).max(0.0));
                // sills and lintels in stone on masonry, a thin sill on the others; or a band along the storey's sills
                // (the course stack); the louvres' box over the window
                let band = if st.band > 0.0 { pulse(vs, st.sill - st.band, st.sill, storey, fv) * (1.0 - o) } else { 0.0 };
                // (a precast grid's and a ribbon's too, the shadow of their drip under it)
                let ls = pu(u, a - 0.08, b + 0.08) * (!door && st.band <= 0.0 && st.sys != 2) as i32 as f32 * keep;
                let sill_band = ls * pulse(vs, sill - 0.14, sill, storey, fv);
                let lintel = if st.kind == Kind::Masonry { pu(u, a - 0.06, b + 0.06) * pulse(vs, head, head + 0.28, storey, fv) * keep } else { 0.0 };
                let bands = (sill_band + lintel).min(1.0) * (1.0 - o);
                let lbox = if lv { pu(u, a - 0.03, b + 0.03) * pulse(vs, head, head + 0.16, storey, fv) * keep * (1.0 - o) } else { 0.0 };
                // streaks of grime under the sills (under the whole band where there is one), by wear
                // (water leaves a sill at its ends, where its drip stops, each sill as it was laid and kept, many
                // clean; a band at its units' joints a bay apart, in stretches)
                let (xu, cs, mask, sl) = if st.band > 0.0 {
                    let cs = hash3_u32(iv as i32, side as i32, 0x5b, st.seed);
                    // (on concrete clean between the stretches that run)
                    let (f, t) = if st.wall == Wall::Concrete { (0.0, 0.1) } else { (0.2, -0.1) };
                    (u, cs, (f + (1.0 - f) * smooth(t, 0.45, gl(u, 7.3 * iv, 3.5, fu, cs))) * (1.0 - 0.8 * pu(u, 0.35, bay - 0.35)), st.sill - st.band)
                } else {
                    (u - iu * bay - a, hw, pu(u, a - 0.05, b + 0.05) * (1.0 - 0.75 * pu(u, a + 0.3, b - 0.3)) * smooth(0.3, 1.0, h01(hw, 19)), sill - 0.14)
                };
                let d = (vs - iv * storey - sl).min(0.0).abs();
                let (cov, _) = if st.detail && wear > 0.0 && d > 0.0 && d < 2.5 && mask > 0.0 { curtain(xu, d, fu, 0.25, 1.2 + 1.5 * wear, 0.3 + 0.5 * wear, false, cs) } else { (0.0, 0.0) };
                let streak = cov * mask * (0.12 + 0.6 * wear);
                let w = w0 * (1.0 - streak - 0.45 * ls * pulse(vs, sill - 0.2, sill - 0.14, storey, fv) * (st.sys != 0) as i32 as f32);
                let bc = if st.kind == Kind::Masonry { st.trim } else { st.base * 0.45 + vec3f(0.42, 0.41, 0.39) };
                // (an office's frames anodised or powder-coated metal of the building's own, its sills cast in the wall's
                // stone)
                let fc = if st.ware { vec3f(0.09, 0.1, 0.09) } else if ofc { pick(st.seed, 56, &[[0.08, 0.075, 0.07], [0.07, 0.075, 0.08], [0.26, 0.27, 0.28], [0.45, 0.44, 0.41]]) } else { st.trim };
                let sc = if ofc && st.kind != Kind::Masonry { w0 * 1.1 } else { st.trim };
                opaque += (w * (1.0 - o - bands - band - lbox).max(0.0) + sc * bands + fc * (frame * (1.0 - sh) * ao) + bc * band + ec * lbox) * upper;
                // (a frame the sun reaches takes all its sun and the sky's light at the share it sees; one in shade the
                // sky's alone)
                look.sun_only += fc * (frame * (1.0 - sh) * (1.0 - ao) * upper);
                look.shaded += fc * (frame * sh * ao * upper);
                if cv {
                    // the spandrel between the piers in the glass's plane, dark metal or the wall's own: in the recess's
                    // shade (the sky the piers leave it) and the piers' shadow
                    let sp = (seen - through(0.0)).max(0.0) * upper * (1.0 - 0.6 * reveal / (reveal + b - a));
                    let spc = if h01(st.seed, 58) < 0.6 { st.trim * 0.4 + vec3f(0.05, 0.05, 0.05) } else { w0 * 0.75 };
                    opaque += spc * (sp * (1.0 - sh));
                    look.shaded += spc * (sp * sh);
                }
                glass += upper * g;
                if g > 0.0 {
                    let (c, gl) = room_at(gu, gv - iv * storey, (iu * bay + a, iu * bay + b), sill, head);
                    room_k += c * (upper * g);
                    glow_k += gl * (upper * g);
                    shade_k += sh * upper * g;
                    cave_k += cave * upper * g;
                    cave_c += w0 * (cave * upper * g);
                }
            }
        }
    }
    // the ground storey: shopfronts (glass, a fascia over it, piers between) or a lobby's glass
    if zg > 0.0 {
        let shops = st.shops || st.kind == Kind::Glass;
        if shops {
            // (an office's lobby: tall glass between piers clad in polished stone, the band over it the same, no sign)
            let lobby = st.kind == Kind::Frame && st.sys > 0;
            let pier = if st.kind == Kind::Glass { 0.25 } else if lobby { 0.7 } else { 0.45 };
            let fascia = (ground - 1.1, ground - 0.35);
            let gl_ = pulse(u, 0.5 * pier, bay * 2.0 - 0.5 * pier, bay * 2.0, fu) * span(y, 0.25, fascia.0, fv);
            let fas = span(y, fascia.0, fascia.1, fv);
            let sw = bay * 2.0;
            let hs = hash3_u32((u / sw).floor() as i32, 0, side as i32, st.seed ^ 0x51);
            let ks = lod(sw, f);
            let sign = {
                let c = [vec3f(0.08, 0.08, 0.09), vec3f(0.45, 0.08, 0.06), vec3f(0.07, 0.17, 0.35), vec3f(0.55, 0.52, 0.48), vec3f(0.06, 0.25, 0.12)];
                c[(h01(hs, 1) * 5.0) as usize % 5] * ks + vec3f(0.24, 0.2, 0.18) * (1.0 - ks)
            };
            let (w0, sign) = if lobby { let c = pick(st.seed, 60, &[[0.1, 0.095, 0.09], [0.2, 0.19, 0.18], [0.3, 0.27, 0.24], [0.5, 0.48, 0.45]]); (c, c) } else { (w0, sign) };
            opaque += (w0 * (1.0 - gl_ - fas).max(0.0) + sign * fas) * zg;
            glass += zg * gl_;
            // the shop behind its glass (the owner's minimum: a dark depth under a light panel, no furniture): most
            // shops lit (the skyline's 82 %), in a warm or a neutral white, at 300 lx; its mean
            // once the shop is under the footprint
            let shop_lit = h01(hs, 3) < lamps.shops_lit();
            let lamp = lamps.shop[(h01(hs, 5) < 0.5) as usize];
            let shop_mean = (vec3f(0.03, 0.028, 0.026), (lamps.shop[0] + lamps.shop[1]) * (0.5 * lamps.shops_lit() * SHOP_GLOW));
            let (c, g) = if gl_ > 0.0 && ks > 0.0 {
                let i = (u / sw).floor();
                let r = Room { x0: i * sw, x1: (i + 1.0) * sw, depth: mix(8.0, 14.0, h01(hs, 6)), clear: fascia.0, seed: hs, office: true, cover: Cover::Bare, fabric: Vec3f::default(), lit: shop_lit, shop: true, lamp, night: lamps.night, tpl: None, kind: 0, state: 0, core: (0.0, 0.0), frame: 0 };
                // (a mass's shop by the one ray: its panels' rows and its dark floor, not a flat panel)
                let (c, g) = if st.detail { room_seen(u, y, dl, r, f, ins) } else { room_planes(u, y, dl, r, f, ins) };
                // the floor of goods and shelving darker than an office's
                (c * 0.5 * ks + shop_mean.0 * (1.0 - ks), g * ks + shop_mean.1 * (1.0 - ks))
            } else {
                shop_mean
            };
            room_k += c * (zg * gl_);
            glow_k += g * (zg * gl_);
            // a lit sign on half the fascias in a colour of its own: a light box, or channel letters (glyphs of a few
            // strokes of a seven-stroke cell by hash, twice as bright); their mean once under the footprint
            let band = span(y, fascia.0 + 0.12, fascia.1 - 0.1, fv);
            let ur = u - (u / sw).floor() * sw;
            let on = (h01(hs, 4) < 0.5 && !lobby) as i32 as f32 * pulse(u, 0.1 * sw, 0.9 * sw, sw, fu) * band;
            let on = if h01(hs, 8) < 0.5 {
                on
            } else {
                // (the word centred on the fascia, 3-9 letters 0.52 m apart)
                let (n, hgt) = ((3.0 + 6.99 * h01(hs, 9)).floor().min((0.8 * sw / 0.52).floor()), fascia.1 - fascia.0 - 0.22);
                let x = ur - 0.5 * sw + 0.26 * n;
                let (j, gx, gy) = ((x / 0.52).floor(), x - (x / 0.52).floor() * 0.52, y - fascia.0 - 0.12);
                // (strokes 0 1 the left's lower and upper halves, 6 5 the right's, 2 3 4 across)
                let bits = hash3_u32(j as i32, 7, side as i32, hs) | 1;
                let seg = |k: u32, a: f32| (bits >> k & 1) as f32 * a;
                let (vl, vr, hx) = (span(gx, 0.0, 0.08, fu), span(gx, 0.32, 0.4, fu), span(gx, 0.0, 0.4, fu));
                let (ht, hm, hb) = (span(gy, hgt - 0.08, hgt, fv), span(gy, 0.5 * hgt - 0.04, 0.5 * hgt + 0.04, fv), span(gy, 0.0, 0.08, fv));
                let (lo, hi) = (span(gy, 0.0, 0.5 * hgt + 0.04, fv), span(gy, 0.5 * hgt - 0.04, hgt, fv));
                let g = 1.0 - (1.0 - seg(0, vl * lo)) * (1.0 - seg(1, vl * hi)) * (1.0 - seg(5, vr * hi)) * (1.0 - seg(6, vr * lo)) * (1.0 - seg(2, ht * hx)) * (1.0 - seg(3, hm * hx)) * (1.0 - seg(4, hb * hx));
                let kl = lod(0.15, f);
                2.0 * (h01(hs, 4) < 0.5 && !lobby) as i32 as f32 * span(x, 0.0, 0.52 * n, fu) * (g * kl + 0.33 * (1.0 - kl)) * band
            };
            let sc = lamps.signs[(h01(hs, 7) * 7.0) as usize % 7];
            let mean_sign = lamps.signs.iter().fold(Vec3f::default(), |a, &b| a + b) * (0.5 * 0.8 / 7.0 * (!lobby) as i32 as f32) * band;
            look.emit += (sc * on * ks + mean_sign * (1.0 - ks)) * (SIGN_NITS * zg);
            // its light on the fascia and the wall just over it (from the box's or the letters' returns: a flat face
            // lights no wall in its own plane)
            let top = fascia.1 - 0.1;
            if h01(hs, 4) < 0.5 && !lobby && y > top {
                let e = SIGN_NITS * if h01(hs, 8) < 0.5 { 0.1 } else { 0.2 } * (-(y - top) / 0.25).exp() * pulse(u, 0.1 * sw, 0.9 * sw, sw, fu.max(0.4));
                look.emit += (w0 * (1.0 - gl_ - fas).max(0.0) + sign * fas) * sc * (e * zg * (1.0 - band));
            }
            // lobby uplights at each pier's foot (offices, a quarter of the shops): a scallop widening up the pier
            if lamps.night > 0.0 && (matches!(st.zone, Zone::Office | Zone::Hotel) || h01(st.seed, 42) < 0.25) {
                let x = (ur + 0.5 * sw).rem_euclid(sw) - 0.5 * sw;
                let kp = lod(pier, f);
                let cone = ((0.04 + 0.2 * y - x.abs()) / f.max(0.01) + 0.5).clamp(0.0, 1.0) * kp + 0.8 * (1.0 - kp);
                let e = 0.12 * cone * smooth(0.0, 0.15 + f, y) / (1.0 + (y / 1.5) * (y / 1.5));
                look.emit += w0 * lamps.shop[0] * (e / PI * smooth(0.2, 0.6, lamps.night) * zg * (1.0 - gl_ - fas).max(0.0) * span(y, 0.0, fascia.0, fv));
            }
        } else {
            // (a warehouse's loading doors every other bay, steel roller doors)
            let a = 0.5 * bay * (1.0 - st.win);
            let dr = if st.ware { pulse(u, 0.12 * bay, 0.88 * bay, 2.0 * bay, fu) * span(y, 0.0, ground - 0.8, fv) } else { 0.0 };
            let o = pulse(u, a, bay - a, bay, fu) * span(y, st.sill + 0.2, ground - 0.6, fv) * (1.0 - st.ware as i32 as f32 * pulse(u, 0.0, bay, 2.0 * bay, fu));
            opaque += (w0 * (1.0 - o - dr) + trim * (0.15 * o) + vec3f(0.2, 0.22, 0.21) * (dr * (0.85 + 0.15 * pulse(y, 0.0, 0.03, 0.12, fv)))) * zg;
            glass += zg * o * 0.85;
            room_k += mean.0 * (zg * o * 0.85);
            glow_k += mean.1 * (zg * o * 0.85);
        }
        // a string course over the ground storey on masonry
        if st.kind == Kind::Masonry {
            let sc = span(y, ground - 0.3, ground, fv);
            opaque = opaque * (1.0 - sc) + trim * sc;
        }
    }
    // an LED screen over the ground storey (`screen`): blocks of colour, its modules' seams; dimmed at night
    if bit != 0 && !part.role.plant() && part.lo.y < 0.5 && screen(st) == Some(side) {
        let w = (0.6 * len).min(mix(6.0, 12.0, h01(st.seed, 45)));
        let (a, y0) = ((len - w) * h01(st.seed, 46), ground + 0.4);
        let hgt = (0.6 * w).min(2.0 * storey - 0.8);
        let k = span(u, a, a + w, fu) * span(y, y0, y0 + hgt, fv);
        if k > 0.0 {
            let (x, yy) = (u - a, y - y0);
            let fig = span(x, mix(0.2, 0.6, h01(st.seed, 47)) * w, w, fu) * span(yy, 0.1 * hgt, 0.9 * hgt, fv);
            let bar = (1.0 - fig) * span(yy, 0.15 * hgt, 0.35 * hgt, fv);
            let c = (pick(st.seed, 48, &VIVID) * (1.0 - fig - bar) + pick(st.seed, 49, &VIVID) * fig + pick(st.seed, 50, &VIVID) * bar) * 1.4;
            let seams = 1.0 - 0.5 * (1.0 - (1.0 - pulse(x, 0.0, 0.015, 0.5, fu)) * (1.0 - pulse(yy, 0.0, 0.015, 0.5, fv)));
            let l = mix(1.0, 0.025, smooth(0.0, 1.0, lamps.night)) * 0.5;
            opaque = opaque * (1.0 - k) + vec3f(0.03, 0.03, 0.03) * k;
            look.shaded *= 1.0 - k;
            look.sun_only *= 1.0 - k;
            shade_k *= 1.0 - k;
            (glass, room_k, glow_k, jamb, jc) = (glass * (1.0 - k), room_k * (1.0 - k), glow_k * (1.0 - k), jamb * (1.0 - k), jc * (1.0 - k));
            (cave_k, cave_c) = (cave_k * (1.0 - k), cave_c * (1.0 - k));
            look.emit = look.emit * (1.0 - k) + c * (l * seams * k);
        }
    }
    look.opaque = opaque;
    look.glass = glass.clamp(0.0, 1.0);
    look.room = if glass > 0.0 { tint * room_k / glass } else { Vec3f::default() };
    look.glow = if glass > 0.0 { pass * glow_k / glass } else { Vec3f::default() };
    look.tilt = tilt;
    look.room_shade = if glass > 0.0 { (shade_k / glass).min(1.0) } else { 0.0 };
    (look.cave, look.cave_c) = if glass > 0.0 { ((cave_k / glass).min(1.0), cave_c / glass) } else { (0.0, Vec3f::default()) };
    // the jamb that shows (and the reveal face the glass mirrors): on the side the view comes from (its normal along
    // -du) or the sill or the head; the sun on it
    if jamb + look.cave > 0.0 {
        let ju = dl.0.abs() * st.win * bay * (!cu) as i32 as f32;
        let jv = dl.1.abs() * (storey - st.head - st.sill) * (!cv && st.kind != Kind::Glass) as i32 as f32;
        // (each face by its share of the reveal seen, so no seam where the one seen most turns)
        let (nu, nv, wv) = (-dl.0.signum(), -dl.1.signum(), jv / (ju + jv).max(1.0e-9));
        (look.jamb, look.jamb_up) = (jc, nv * wv);
        look.jamb_sun = ((sl.0 * nu).max(0.0) * (1.0 - wv) + (sl.1 * nv).max(0.0) * wv) * if sl.2 < 0.0 { 1.0 } else { 0.0 };
        // a lit room's light on its reveal: the glass's glow (its coverings' mean) over the reveal's view of the pane
        if iv >= 0.0 {
            let r = room_of(st, iu, iv, nb, bay, side, lamps);
            if r.lit {
                look.jamb_glow = pass * room_glow(&r) * JAMB_SEES_GLASS;
            }
        }
    }
    look
}

/// The face (as `face` counts sides) an LED screen hangs on over the ground storey, on some offices and shop blocks.
pub fn screen(st: &Style) -> Option<u32> {
    ((st.shops || st.zone == Zone::Office) && h01(st.seed, 43) < 0.12).then(|| 1 + (h01(st.seed, 44) * 4.0) as u32 % 4)
}

/// A print's or a screen's colours.
static VIVID: [[f32; 3]; 7] = [[0.7, 0.12, 0.08], [0.1, 0.2, 0.5], [0.85, 0.7, 0.1], [0.08, 0.4, 0.2], [0.85, 0.85, 0.82], [0.12, 0.12, 0.13], [0.55, 0.15, 0.45]];

/// A sign's side (`u` along it, `len` long, `y` up): its albedo and its light. A blade's faces (across x) a light box;
/// a billboard's (across z) a print of colour blocks, lit at night by spots along its top; the rest a dark frame.
#[allow(clippy::too_many_arguments)]
fn sign(part: &Part, st: &Style, u: f32, len: f32, y: f32, (fu, fv): (f32, f32), side: u32, lamps: &Lamps) -> (Vec3f, Vec3f) {
    let ph = part_hash(part, st);
    let (y0, y1) = (part.lo.y, part.hi.y);
    let frame = vec3f(0.1, 0.1, 0.11);
    let blade = part.var == 2;
    if blade != (side <= 2) {
        return (frame, Vec3f::default());
    }
    let b = if blade { 0.05 } else { 0.12 };
    let inner = span(u, b, len - b, fu) * span(y, y0 + b, y1 - b, fv);
    let c = lamps.signs[(h01(ph, 3) * 7.0) as usize % 7];
    if blade {
        return (c * (0.6 * inner / c.x.max(c.y).max(c.z)) + frame * (1.0 - inner), c * (inner * 0.6 * SIGN_NITS));
    }
    // the picture: a ground, a block of its own colour over one side, a bar across the other
    let left = h01(ph, 4) < 0.5;
    let (a, k) = (mix(0.35, 0.6, h01(ph, 5)) * len, if left { 1.0 } else { -1.0 });
    let pic = span(k * (u - a), -len, 0.0, fu);
    let bar = (1.0 - pic) * span(y, y0 + 0.4 * (y1 - y0), y0 + 0.62 * (y1 - y0), fv);
    let art = pick(ph, 6, &VIVID) * (1.0 - pic - bar) + pick(ph, 7, &VIVID) * pic + pick(ph, 8, &VIVID) * bar;
    let alb = art * inner + vec3f(0.35, 0.35, 0.34) * (1.0 - inner);
    let e = 0.12 * (0.35 + 0.65 * (-(y1 - y) / 1.2).exp()) * (1.0 + 0.3 * lod(1.8, fu) * (2.0 * PI * u / 1.8).cos());
    (alb, alb * lamps.shop[1] * (e / PI * smooth(0.2, 0.6, lamps.night)))
}

/// A hash for one plant part (its place on the roof), so each unit, tank or drum keeps its own look.
fn part_hash(part: &Part, st: &Style) -> u32 {
    hash3_u32((part.lo.x * 8.0) as i32, (part.lo.z * 8.0) as i32, part.role as i32, st.seed)
}

/// A flat roof's floor at `p`: its covering by the building's hash (felt in 1 m rolls, a membrane in 2 m sheets,
/// gravel, pavers), patches newer and older, repairs, tide-marked rings round the drains (most 10 m squares), dirt by
/// the parapet.
fn roof_floor(part: &Part, st: &Style, p: Vec3f, foot: f32, wear: f32) -> Vec3f {
    let kind = (h01(st.seed, 41) * 4.0) as u32 % 4;
    let surface = match kind {
        0 => 1.0 - 0.12 * pulse(p.x, 0.0, 0.05, 1.0, foot),
        1 => 1.0 + 0.1 * pulse(p.z, 0.0, 0.06, 2.0, foot) - 0.05 * pulse(p.x, 0.0, 0.04, 2.6, foot),
        2 => 1.0 + 0.1 * lod(0.08, foot) * (gl(p.x, p.z, 0.05, foot, st.seed ^ 61) * 2.0),
        _ => 1.0 - 0.18 * (1.0 - (1.0 - pulse(p.x, 0.0, 0.015, 0.6, foot)) * (1.0 - pulse(p.z, 0.0, 0.015, 0.6, foot))),
    };
    let patch = 1.0 + 0.18 * fbm(p.x, p.z, 7.0, 3, foot, st.seed ^ 9) + 0.08 * gl(p.x, p.z, 1.2, foot, st.seed ^ 3);
    // repairs: a sheet of newer or older membrane in a few 4 m squares
    let (cx, cz) = ((p.x / 4.0).floor(), (p.z / 4.0).floor());
    let hr = hash3_u32(cx as i32, cz as i32, 43, st.seed);
    let repair = if h01(hr, 1) < 0.1 && kind != 2 {
        let (a, b) = (0.3 + 1.0 * h01(hr, 2), 0.3 + 1.0 * h01(hr, 3));
        let k = span(p.x - 4.0 * cx, a, 4.0 - b, foot) * span(p.z - 4.0 * cz, b, 4.0 - a, foot);
        1.0 + k * (0.3 * h01(hr, 4) - 0.15)
    } else {
        1.0
    };
    // ponding round the drains: the floor darker where water stood, its rim darkest
    let (dx, dz) = ((p.x / 10.0).floor(), (p.z / 10.0).floor());
    let hd = hash3_u32(dx as i32, dz as i32, 47, st.seed);
    let stain = if h01(hd, 1) < 0.7 {
        let (c0, c1) = (10.0 * dx + 3.0 + 4.0 * h01(hd, 2), 10.0 * dz + 3.0 + 4.0 * h01(hd, 3));
        let rr = mix(1.2, 2.8, h01(hd, 4));
        let r = ((p.x - c0).powi(2) + (p.z - c1).powi(2)).sqrt() * (1.0 + 0.35 * (value2(p.x * 0.7, p.z * 0.7, hd) - 0.5));
        let inside = 1.0 - smooth(rr - 0.3 - foot, rr + foot, r);
        let rim = (-((r - rr) / (0.15 + foot)).powi(2)).exp() * (0.15 / (0.15 + foot));
        1.0 - (0.18 + 0.3 * wear) * inside - 0.25 * rim
    } else {
        1.0
    };
    let edge_d = (p.x - part.lo.x).min(part.hi.x - p.x).min(p.z - part.lo.z).min(part.hi.z - p.z);
    let dirt = 1.0 - 0.25 * wear * (-(edge_d - 0.3).max(0.0) / 0.8).exp();
    st.roof * (surface * patch * repair * stain * dirt)
}

/// A roof, a coping or a plant part's top at `p` (`sun`: toward it, for the solar rows' shadows on the walkways).
pub fn roof(part: &Part, st: &Style, p: Vec3f, face: Face, foot: f32, wear: f32, sun: Vec3f) -> Vec3f {
    if face == Face::Roof {
        return roof_floor(part, st, p, foot, wear);
    }
    let (lx, lz) = (p.x - part.lo.x, p.z - part.lo.z);
    let (sx, sz) = (part.hi.x - part.lo.x, part.hi.z - part.lo.z);
    let ph = part_hash(part, st);
    match part.role {
        Role::Plant => vec3f(0.36, 0.36, 0.35) * (1.0 - 0.15 * pulse(p.x, 0.0, 0.6, 1.8, foot)),
        // the cap's slab: pale concrete, darker where water sits
        Role::Cap | Role::Head => vec3f(0.56, 0.55, 0.52) * (1.0 + 0.1 * fbm(p.x, p.z, 1.5, 2, foot, st.seed ^ 17)),
        Role::Unit => {
            // the top of a packaged unit: its panels, and its fans along its length (dark wells in a pale guard ring)
            let body = unit_paint(ph);
            let along_x = sx >= sz;
            let (a, w, l) = if along_x { (lx, lz, sx) } else { (lz, lx, sz) };
            let n = part.var.max(1) as f32;
            let pitch = l / n;
            let rf = (0.42 * if along_x { sz } else { sx }).min(0.42 * pitch);
            let c = ((a / pitch).floor() + 0.5) * pitch;
            let r = ((a - c).powi(2) + (w - 0.5 * if along_x { sz } else { sx }).powi(2)).sqrt();
            let well = (0.5 - (r - (rf - 0.08)) / foot.max(1.0e-3)).clamp(0.0, 1.0);
            let ring = (0.5 - (r - rf) / foot.max(1.0e-3)).clamp(0.0, 1.0) - well;
            let seams = 1.0 - 0.1 * pulse(a, 0.0, 0.03, 1.0, foot);
            body * seams * (1.0 - well - ring) + vec3f(0.035, 0.037, 0.04) * well + vec3f(0.3, 0.3, 0.3) * ring
        }
        Role::Tank => {
            if face == Face::Leg {
                vec3f(0.14, 0.13, 0.12)
            } else {
                tank_paint(part.var, ph) * 0.65
            }
        }
        Role::Solar => {
            // rows 3 m apart along z, each a strip of panels 1.6 m deep (tilted up toward the south, +z) with its
            // aluminium frames every metre, the walkway between it and the next: the roof, in the next row's shadow
            // on the sun's far side
            let panel = pulse(lz, 0.0, 1.6, 3.0, foot);
            let frame = pulse(lx, 0.0, 0.04, 1.0, foot);
            let glass = vec3f(0.055, 0.065, 0.1) * (1.0 - frame) + vec3f(0.42, 0.43, 0.44) * frame;
            let ls = if sun.y > 0.05 { (0.9 * sun.z / sun.y).clamp(-1.4, 1.4) } else { 1.4 };
            let shade = if ls >= 0.0 { pulse(lz, 3.0 - ls, 3.0, 3.0, foot) } else { pulse(lz, 1.6, 1.6 - 0.35 * ls, 3.0, foot) };
            let walk = roof_floor(part, st, p, foot, 0.0) * (1.0 - 0.75 * shade.min(1.0 - panel));
            glass * panel + walk * (1.0 - panel)
        }
        Role::Skylight => {
            let frame = 1.0 - (1.0 - pulse(lx, -0.05, 0.05, 0.6, foot)) * (1.0 - span(lz, 0.0, 0.08, foot) - span(lz, sz - 0.08, sz, foot));
            vec3f(0.05, 0.055, 0.06) * (1.0 - frame) + vec3f(0.48, 0.48, 0.47) * frame
        }
        Role::Ballast => vec3f(0.44, 0.43, 0.41),
        Role::Split => unit_paint(ph) * 1.05,
        Role::Vent => vec3f(0.2, 0.2, 0.2),
        Role::Pole | Role::Sign => vec3f(0.34, 0.34, 0.33),
        Role::Drum | Role::Gondola => vec3f(0.68, 0.68, 0.66),
        // a coping: dirt and moss gathering on it by wear
        _ => {
            let m = smooth(-0.2, 0.4, gl(p.x, p.z, 0.3, foot, st.seed ^ 0x3a) + 0.5 * gl(p.x, p.z, 0.1, foot, st.seed ^ 0x3b)) * (0.1 + 0.45 * wear);
            vec3f(0.42, 0.41, 0.39) * (1.0 + 0.05 * gl(p.x, p.z, 0.8, foot, st.seed)) * (1.0 - m) + MOSS * m
        }
    }
}

/// A packaged unit's paint: beige, light grey, galvanised or white.
fn unit_paint(ph: u32) -> Vec3f {
    pick(ph, 1, &[[0.6, 0.56, 0.46], [0.58, 0.58, 0.56], [0.48, 0.49, 0.48], [0.7, 0.7, 0.68]])
}

/// A tank's staves or plates: weathered wood or painted steel.
fn tank_paint(kind: u32, ph: u32) -> Vec3f {
    if kind == 0 {
        pick(ph, 2, &[[0.34, 0.28, 0.22], [0.3, 0.27, 0.24]])
    } else {
        pick(ph, 2, &[[0.5, 0.5, 0.48], [0.42, 0.44, 0.45]])
    }
}

/// A roof plant's side where `h` met it: `u` along the face from its edge (`len` long), `y` up, `foot` along and up,
/// `w0` the building's wall there, `side` which way the face looks (as `face` counts).
#[allow(clippy::too_many_arguments)]
fn plant_side(part: &Part, st: &Style, h: &Hit, u: f32, len: f32, y: f32, (fu, fv): (f32, f32), w0: Vec3f, side: u32) -> Vec3f {
    let (y0, y1) = (part.lo.y, part.hi.y);
    let ph = part_hash(part, st);
    match part.role {
        Role::Head => {
            // the building's own wall on a plinth, a door toward the roof's middle, a louvre high on the others, the
            // wall darker under the cap's drip
            let plinth = span(y, y0, y0 + 0.25, fv);
            let mut c = w0 * (1.0 - plinth) + vec3f(0.36, 0.35, 0.33) * plinth;
            if part.var == side {
                let a = 0.4 + (len - 1.8) * h01(ph, 3);
                let door = span(u, a, a + 1.0, fu) * span(y, y0 + 0.05, y0 + 2.1, fv);
                c = c * (1.0 - door) + vec3f(0.07, 0.075, 0.08) * door;
            } else {
                let slot = span(u, 0.5 * len - 0.45, 0.5 * len + 0.45, fu) * span(y, y1 - 0.9, y1 - 0.45, fv);
                c = c * (1.0 - slot) + vec3f(0.1, 0.1, 0.1) * slot;
            }
            c * (1.0 - 0.25 * span(y, y1 - 0.35, y1, fv))
        }
        Role::Cap => vec3f(0.6, 0.59, 0.56),
        Role::Plant => {
            let louvre = 1.0 - 0.15 * pulse(y, 0.0, 0.04, 0.12, fv) * span(y, y0 + 0.3, y0 + 1.8, fv);
            vec3f(0.42, 0.42, 0.41) * louvre * (1.0 - 0.5 * span(y, y0, y0 + 0.2, fv))
        }
        Role::Unit => {
            // its panels, a dark coil on its ends and at one end of its long sides, the skid under it
            let body = unit_paint(ph);
            let short = len < 2.4;
            let coil_u = if short { span(u, 0.15, len - 0.15, fu) } else if h01(ph, 4) < 0.5 { span(u, 0.1, 1.1, fu) } else { span(u, len - 1.1, len - 0.1, fu) };
            let coil = coil_u * span(y, y0 + 0.3, y1 - 0.15, fv);
            let skid = span(y, y0, y0 + 0.18, fv);
            let seams = 1.0 - 0.12 * pulse(u, 0.0, 0.03, 1.1, fu);
            let louvre = 0.85 + 0.15 * lod(0.1, fv) * (1.0 - 2.0 * pulse(y, 0.0, 0.02, 0.1, fv));
            let c = body * seams * (1.0 - coil) + vec3f(0.17, 0.175, 0.18) * (coil * louvre);
            c * (1.0 - skid) + vec3f(0.06, 0.06, 0.06) * skid
        }
        Role::Tank => {
            if h.face == Face::Leg {
                return vec3f(0.14, 0.13, 0.12);
            }
            // hoops or plate seams round it, staves standing (their tone by stave, faded with distance), streaks
            let ang = (h.p.z - 0.5 * (part.lo.z + part.hi.z)).atan2(h.p.x - 0.5 * (part.lo.x + part.hi.x)) * 0.5 * (part.hi.x - part.lo.x);
            let hoops = 1.0 - 0.3 * pulse(y, 0.0, 0.05, if part.var == 0 { 0.45 } else { 1.2 }, fv);
            let stave = 1.0 + 0.1 * lod(0.12, fu) * (h01(hash3_u32((ang / 0.12).floor() as i32, 0, 5, ph), 1) - 0.5);
            tank_paint(part.var, ph) * hoops * stave * (1.0 + 0.08 * gl(ang, y, 0.6, fu.max(fv), ph))
        }
        Role::Solar => {
            // the rows' ends: a panel's dark edge over the legs and the shadow under it
            let edge = span(y, y1 - 0.25, y1, fv);
            let legs = pulse(u, 0.0, 0.08, 1.5, fu);
            vec3f(0.08, 0.085, 0.1) * edge + (vec3f(0.04, 0.04, 0.045) * (1.0 - legs) + vec3f(0.35, 0.35, 0.35) * legs) * (1.0 - edge)
        }
        Role::Skylight => {
            let glass = span(y, y0 + 0.3, y1, fv);
            vec3f(0.45, 0.45, 0.44) * (1.0 - glass) + vec3f(0.06, 0.065, 0.07) * glass
        }
        Role::Ballast => vec3f(0.44, 0.43, 0.41) * (1.0 - 0.2 * pulse(u, 0.0, 0.02, 1.0, fu)),
        Role::Split => {
            // on its rack (dark angle legs, the shadow under it), its fan a dark disc in a pale guard on its face
            let rack = span(y, y0, y0 + 0.25, fv);
            let legs = pulse(u, 0.0, 0.05, 0.8, fu);
            let body = unit_paint(ph) * 1.05;
            let c = if part.var == side {
                let (cu, cv, rf) = (0.42 * len, y0 + 0.25 + 0.5 * (y1 - y0 - 0.25), 0.3 * (y1 - y0 - 0.25).min(0.8));
                let r = ((u - cu).powi(2) + (y - cv).powi(2)).sqrt();
                let fan = (0.5 - (r - rf) / fu.max(fv).max(1.0e-3)).clamp(0.0, 1.0);
                body * (1.0 - fan) + vec3f(0.06, 0.06, 0.065) * fan
            } else {
                body * 0.95
            };
            c * (1.0 - rack) + (vec3f(0.03, 0.03, 0.03) * (1.0 - legs) + vec3f(0.2, 0.18, 0.15) * legs) * rack
        }
        Role::Vent => vec3f(0.44, 0.45, 0.45) * (1.0 - 0.3 * span(y, y1 - 0.12, y1, fv)),
        // a gondola's trolley: pale, its cab's dark window high on it; the cradle's aluminium with its guard rails
        Role::Gondola => {
            if part.var == 0 {
                vec3f(0.72, 0.72, 0.7) * (1.0 - 0.85 * span(y, y1 - 0.9, y1 - 0.4, fv) * span(u, 0.3, len - 0.3, fu))
            } else {
                vec3f(0.55, 0.56, 0.57) * (1.0 - 0.4 * pulse(y, y0 + 0.5, y0 + 0.55, 0.5, fv))
            }
        }
        Role::Pole => vec3f(0.36, 0.36, 0.35) * (1.0 - 0.35 * pulse(y, 0.0, 0.25, 1.2, fv)),
        // a drum's white face out, its sides a little grey
        Role::Drum => {
            if part.var == side {
                vec3f(0.78, 0.78, 0.76)
            } else {
                vec3f(0.6, 0.6, 0.58)
            }
        }
        _ => vec3f(0.42, 0.41, 0.39),
    }
}
