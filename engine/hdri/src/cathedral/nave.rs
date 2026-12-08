//! A gothic nave of identical bays (plan hdri-cathedral, stage 0b), and what a ray meets in it.
//!
//! The frame: metres, y up, the nave's axis on x = 0 running along +z from its east wall (z = 0) to its west wall
//! (z = `length`), the side of +x the south (light.rs: a sun from azimuth 0 stands along -z, in the east, so a morning sun
//! shines in through the east end and the south side). The two sides are alike (everything reads |x|). Each bay is
//! `bay` long between two piers; the piers stand on the arcade wall's middle line (|x| = `axis`). The elevation is the
//! English one of the reference: an arcade of pointed arches on clustered piers, a string course, a triforium of two
//! separate two-light openings a bay with moulded jambs in front of a dark passage, a thin shaft up the bay's middle
//! between them and two more framing the bay's upper wall, a second string course, a clerestory of four-light windows
//! (two pairs under sub-arches, a rose in the head) in deep reveals of three moulded orders, and a quadripartite rib
//! vault springing between the lights' and the window's mid-heights (19.4 m).
//! Aisles run behind the arcades under their own vaults, lit by lancets in their outer walls. The ends are flat, as
//! an English cathedral's are: the east wall holds a great window of eight lights over three graded lancets, the west
//! wall a great window of six lights over a moulded doorway, each aisle's end a lancet; the string courses run on
//! across them. Every window stands in its wall by a seat (`Seat`), so its reveal, glass, light, sun and beams are
//! worked out the same way in a wall along the nave or across it.
//!
//! How a ray is found (`Nave::cast`): the big surfaces are exact. The floor, the walls' faces and the end walls are
//! planes, each with a 2D mask of where it is solid (an end wall's: its windows' and doorway's mouths); the vault's webs are two pointed barrels, the one over the span
//! and the one over each bay stretched to the same arch so the groins fall on the plan's diagonals, and a ray leaves
//! their union through two circle tests. The carved stone is marched as a distance field (section.rs) only inside its
//! thin tube: a pier's bounding cylinder, the band of an arch's mouldings, the string course's box, the band under the
//! web where the ribs hang, the gallery's screen, each shaft on the walls. A window's reveal and tracery are followed
//! from the face plane in.
//! The nearest of all of these is the hit; only the winner's normal and material are worked out.
//!
//! Every repeated part is read in its own bay (the bay's index from z), so a ray costs the bays it passes, not the
//! nave's length.

use makepad_draw::*;

use super::designs::Design as Art;
use super::glass::{pane, Glazing, Palette};
use super::stone;
use super::section::{self, ARCH_FACE, ARCH_REACH, COL_REACH, HOOD_OUT, IMPOST, JAMB_STEP, PIER_REACH, RIB_HANG, SHAFT_REACH_X, SHAFT_REACH_Z};
use super::tracery::{pointed, Head, Window};

/// How the arcade's rolls are drawn: as real stone (the section's distance field marched in the arch's tube), or
/// painted on square steps (the steps are the silhouette, the rolled section gives only the shading).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rolls {
    Field,
    Painted,
}

/// What a ray hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Floor,
    /// A wall's ashlar face (u along it, v up).
    Wall,
    Pier,
    Arch,
    String,
    /// A vault's web and its ribs and bosses.
    Web,
    Rib,
    /// A window's splayed reveal and its tracery bars.
    Reveal,
    Tracery,
    Glass,
    /// A thin shaft standing on a wall (u up it, v round it, m).
    Shaft,
    /// A doorway's oak leaves (u across from its axis, v up from its springing).
    Door,
}

/// A hit: where, its shading normal, what, the surface's own coordinates for its material (m), how deep it lies in a
/// painted hollow (0..1; on glass, how far in from the nearest tracery bar, m), the glass's transmittance and opaque share, whether the texel straddles an edge (the
/// lookup then takes more samples), the march steps it took and a number for the stone element it is on. `du` and
/// `dv` are the world directions in which `u` and `v` grow (unit, or shorter where `u` turns about the point), so a
/// stone's face leans the way its pattern runs on this surface.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f32,
    pub p: Vec3f,
    pub n: Vec3f,
    pub kind: Kind,
    pub u: f32,
    pub v: f32,
    pub du: Vec3f,
    pub dv: Vec3f,
    pub cavity: f32,
    pub glass: Vec3f,
    /// On glass, the share of `glass` that keeps its way (glass.rs `Pane::keeps`).
    pub keeps: f32,
    pub opaque: f32,
    pub edge: bool,
    /// The surface turns within the texel (a crease, or a moulding a footprint or two round) though no silhouette
    /// crosses it: the lookup takes two more samples across it (light.rs `texel`).
    pub turn: bool,
    /// On a turning texel, the way its crease or moulding runs (unit; nought where it is not known): its two samples
    /// lie across it.
    pub crease: Vec3f,
    pub steps: u32,
    pub element: u32,
}

/// A vault over a span of `2 half` round |x| = `xc`, springing at `spring` and rising to `crown`, over bays `bay`
/// long: the pointed barrel over the span, and over each bay the same arch stretched to the bay's length (so every
/// groin lies on a plan diagonal and the crowns are level).
#[derive(Clone, Copy, Debug)]
pub struct Vault {
    pub xc: f32,
    pub half: f32,
    pub bay: f32,
    pub spring: f32,
    pub crown: f32,
    r: f32,
    a: f32,
    k: f32,
}

/// A window in a wall: its tracery, the wall's inner face and the glass's plane (|x|), its springing (y), how far its
/// reveal's mouth stands out from the window's outline at the face, its glass, and how deep in from the face the
/// tracery's front stands (where the reveal's orders end).
#[derive(Clone, Debug)]
pub struct Recess {
    pub win: Window,
    pub face: f32,
    pub glass: f32,
    pub spring: f32,
    pub splay: f32,
    pub palette: Palette,
    pub front: f32,
}

/// What a nave is built from: its bays, how the arcade's rolls are drawn, the glass in the clerestory's and the
/// aisles' windows and the seed every window's glass is drawn with. The rest (the bay's proportions, the storeys'
/// heights, the sections) follows from the English elevation inside `Nave`. The air: how much of the light crossing
/// it the dust takes out and of the diffuse light scatters per metre (`haze`; 0 is clean air, and nothing of the haze
/// is built or read, the motes neither), the dust's colour (the share of the light it takes out that it scatters, per
/// channel, the rest it absorbs; the motes' light is tinted by it too) and how much of the sun's light through the
/// glass its motes scatter per metre (`motes`), which they also take out of that light on its way (haze.rs
/// `sun_through`). Equal settings build an equal nave, so a built nave and its light can be kept by their settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub bays: u32,
    pub rolls: Rolls,
    pub clerestory: Palette,
    pub aisles: Palette,
    pub seed: u32,
    pub haze: f32,
    pub dust: Vec3f,
    pub motes: f32,
    /// The colour of the light the air carries in the nave (`GLASS_HAZE`), a colour of luminance one.
    pub glass_haze: Vec3f,
}

/// The dust of an old church on a morning (stone dust, candle smoke, incense). The room's own diffuse light scattered
/// by the air is laid over everything as an even veil, which grows with the distance and lifts what is dark (the
/// vault, the passages behind the triforium) toward the room's mean: at 0.018 a metre it lifted the vault from 0.9 to
/// 0.4 of a stop under the walls and a dark passage from 2.4 to 1.2, where the reference keeps them at 0.85 and 2.1
/// (its haze glows only where the sun crosses it). So the air takes out and scatters the diffuse light thinly: the far
/// end of a six-bay nave keeps about three quarters of its own light and the stone 10 m off over nine tenths. The
/// sun's light through the glass the motes scatter (`MOTES`) twenty-five times as densely: in the reference the air
/// glows where the sun crosses it and over a third of the frame toward the sun, and lays next to nothing over the
/// shade, which at the room's own rate the veil of the sky's light alone would fill (haze.rs). Measured on her render
/// (bar_1, read back through her curve), the stone beside her sunlit lancets on the beam's side sits 1.34 stops over
/// the same stone on the other side, where nothing glows (no halo round the glass there, nor round her other bright
/// windows: it is light in the air, not her renderer's bloom); the air in ours lifted the stone under its sunlit
/// window on the beam's side by 0.8 of a stop at 0.05 a metre. What the motes scatter into their phase's forward peak
/// stays in the beam (haze.rs `sun_out`) and is seen only as the glass it came through; a view sees the rest at its own
/// phase, so the air sends out what the beam loses and no more. At 0.12 that lifted the stone there by 0.86 of a stop,
/// at 0.20 by 1.03 and at 0.28 by 1.08 (the beams dim as fast as the air gains), against her 1.34; the other side by
/// 0.28 (hers does not rise). The dust takes out a
/// little more blue than red (candle soot, the brown smoke of incense), but the reference's glow keeps nearly its
/// stone's blue to green (0.74 to 0.81 against 0.82), so only a little: its colour is the glass's.
pub const HAZE: f32 = 0.008;
pub const DUST: Vec3f = Vec3f { x: 0.90, y: 0.87, z: 0.85 };
pub const MOTES: f32 = 0.2;
/// The colour the haze in the nave takes from the light that came through the coloured glass and its lead: all the
/// windows' colours together average to a warm peach-brown (his words, 2026-11-25: "het gemiddelde van alle kleuren is
/// bruin ... wij hoeven dat niet na te berekenen en kunnen dat gewoon als waarheid aannemen"). Taken as given, not
/// computed per window: the room's diffuse light the air scatters (the veil) and the glass's lobe round the beams take
/// it on, a colour of luminance one, so the haze's amount stays as it was. The shafts keep their own window's colour.
/// Her render's peach haze down the nave reads (1.6, 0.86, 0.61) over her stone's (1.36, 0.93, 0.68).
pub const GLASS_HAZE: Vec3f = Vec3f { x: 1.45, y: 0.90, z: 0.62 };

impl Settings {
    /// The English nave of `bays` bays with clear glass, in a little dust.
    pub fn english(bays: u32, rolls: Rolls) -> Settings {
        Settings { bays, rolls, clerestory: Palette::Clear, aisles: Palette::Clear, seed: 31, haze: HAZE, dust: DUST, motes: MOTES, glass_haze: GLASS_HAZE }
    }
}

/// The nave and its aisles.
#[derive(Clone, Debug)]
pub struct Nave {
    pub(super) seed: u32,
    /// The air's haze, dust, motes and the glass's colour in it (`Settings`).
    pub(super) haze: f32,
    pub(super) dust: Vec3f,
    pub(super) motes: f32,
    pub(super) glass_haze: Vec3f,
    pub(super) bays: u32,
    pub(super) bay: f32,
    pub(super) length: f32,
    /// The arcade wall's middle (the piers' line), its nave face, its aisle face and the aisle's outer wall (|x|).
    pub(super) axis: f32,
    pub(super) face: f32,
    pub(super) aisle_face: f32,
    pub(super) outer: f32,
    /// The arcade's inner order: its span and arch (radius `arch_k` times the span), springing at the impost.
    pub(super) arch_w: f32,
    pub(super) arch_k: f32,
    pub(super) rolls: Rolls,
    /// The string courses' lines under and over the gallery.
    pub(super) strings: [f32; 2],
    /// The gallery: its screen's depth, the passage's back wall (|x|), floor and ceiling, its openings and their
    /// springing.
    pub(super) screen: f32,
    pub(super) passage_back: f32,
    pub(super) passage_floor: f32,
    pub(super) passage_ceiling: f32,
    pub(super) gallery: Window,
    pub(super) gallery_spring: f32,
    /// How far either side of the bay's middle the gallery's two openings stand (their axes).
    pub(super) gallery_off: f32,
    /// The top of the shaft up the bay's middle (its capital under the foot of the clerestory's reveal), and how far
    /// either side of the bay's middle the two shafts framing the window and the gallery stand (they run up to the
    /// window's springing).
    pub(super) shaft_top: f32,
    pub(super) frame_off: f32,
    /// The share of the gallery's front that is open (its openings over the bay's length and the passage's height):
    /// what of the room's light reaches the passage behind.
    pub(super) passage_open: f32,
    pub(super) clerestory: Recess,
    pub(super) aisle_window: Recess,
    /// The end walls' window designs (`Design::End`).
    pub(super) ends: Vec<Recess>,
    /// Every window, where it stands (the clerestory's, then the aisles', each side, each bay; then the end walls'),
    /// and its glass, each its own (`glazing`, in the same order).
    pub(super) seats: Vec<Seat>,
    pub(super) glazing: Vec<Glazing>,
    /// What the stone weathers by (stone.rs `Weather`).
    pub(super) weather: stone::Weather,
    pub(super) vault: Vault,
    pub(super) aisle_vault: Vault,
}

/// The seed of the glass in the window of bay `k` on side `sigma` of a nave seeded `seed`.
fn glass_seed(seed: u32, aisle: bool, k: i32, sigma: f32) -> u32 {
    seed.wrapping_add((k as u32).wrapping_mul(4)).wrapping_add(2 * aisle as u32 + (sigma > 0.0) as u32)
}

/// The glass a mixed scheme (`Palette::Mixed`) gives the window of bay `k` of `bays` on side `sigma` seeded `seed`,
/// as a church glazed over the centuries has it, so the room is lit as real naves are, mostly through pale glass:
/// - the clerestory on the side of +x in designed windows, given by donors bay by bay, each bay the next of the
///   designs in turn (`CLERESTORY`), all but its westernmost bay, which keeps the grisaille the nave was first glazed
///   with;
/// - the clerestory on the side of -x in that grisaille, one window in four given a design by a later donor;
/// - the aisles in grisaille, one window in four reglazed later in clear quarries inside a coloured border, one in
///   five a designed window (a chantry's) in quarries or a shard mosaic.
/// Every window's seed deals its own design or its own grisaille (glass.rs `grisaille_set`), so no two are alike.
fn scheme(aisle: bool, k: i32, bays: u32, sigma: f32, seed: u32) -> Palette {
    let h = (crate::noise::hash3_u32(seed as i32, k, 77, 0x6c1a) >> 8) as f32 / 16_777_216.0;
    if !aisle {
        let designed = if sigma > 0.0 { k + 1 < bays as i32 } else { h < 0.25 };
        let turn = if sigma > 0.0 { k } else { k + 3 };
        if designed { Palette::Designed(CLERESTORY[turn.rem_euclid(CLERESTORY.len() as i32) as usize]) } else { Palette::Grisaille }
    } else if h < 0.2 {
        Palette::Designed(if (k + (sigma > 0.0) as i32) % 2 == 0 { Art::Quarries } else { Art::Shards })
    } else if h < 0.45 {
        Palette::Plain
    } else {
        Palette::Grisaille
    }
}

/// The clerestory's designs, bay by bay from the east (the pale quarries are the aisles').
const CLERESTORY: [Art; 6] = [Art::Leaves, Art::Shards, Art::Tree, Art::Rose, Art::Leaves, Art::Shards];

/// The clerestory's window: four lights 3.3 m wide under a lancet arch as tall as it is wide, their jambs 3.3 m below
/// its springing, trefoil heads, an eight-foiled rose in the head and a quatrefoil under each sub-arch.
pub fn clerestory_window() -> Window {
    Window::four_light(3.3, 1.25, 3.3, Head::Trefoil, 8, 4)
}

/// One of the gallery's openings: two plain pointed lights on a colonnette under a containing arch 0.95 m wide (1.2 m
/// with its jambs' orders), a quatrefoil pierced in its head, 1.4 m of jamb.
pub fn gallery_window() -> Window {
    Window::gallery_pair(0.95, 1.4, Head::Plain)
}

/// The east wall's great window: eight lights 1.05 m wide under an arch 8.4 m across, in two halves under sub-arches
/// with sexfoils, the pairs under smaller ones with quatrefoils, a twelve-foiled wheel in the head; 4.5 m of jamb, so
/// a light's glass has the clerestory's proportions.
pub fn great_east_window() -> Window {
    Window::great(8.4, 0.7, 4.5, Head::Trefoil, 4, 12, 6, 0.24)
}

/// The west wall's great window: six lights 1.2 m wide under an arch 7.2 m across, in two halves under sub-arches
/// with trefoils, a nine-foiled wheel in the head; 5 m of jamb.
pub fn great_west_window() -> Window {
    Window::great(7.2, 0.7, 5.0, Head::Trefoil, 3, 9, 3, 0.24)
}

/// One of the three graded lancets under the east window, `w` wide with `tall` of jamb.
pub fn east_lancet(w: f32, tall: f32) -> Window {
    Window::lancet(w, 1.25, tall, Head::Trefoil)
}

/// The west doorway: a pointed arch 3.6 m across on 4.2 m of jamb.
pub fn west_door() -> Window {
    Window::lancet(3.6, 1.0, 4.2, Head::Plain)
}

const BIG: f32 = 1.0e9;
/// How far the gallery's tracery stands back from the wall's face, behind its jambs' orders (m).
const SCREEN_SET: f32 = 3.0 * JAMB_STEP + 0.05;
/// The nearest a march comes to a surface as a share of the footprint before the texel counts as on an edge.
const EDGE_NEAR: f32 = 1.0;
/// The smallest distance a march resolves (m).
const EPS_MIN: f32 = 4.0e-4;

/// The far end of a ray's span inside a disc of radius `r` round the origin (from `o` along `d` in 2D), and the near.
#[inline]
fn disc(ox: f32, oy: f32, dx: f32, dy: f32, r: f32) -> Option<(f32, f32)> {
    let a = dx * dx + dy * dy;
    let c = ox * ox + oy * oy - r * r;
    if a < 1.0e-12 {
        // the ray runs across the disc's plane: all of it lies inside or none
        return if c <= 0.0 { Some((-BIG, BIG)) } else { None };
    }
    let b = ox * dx + oy * dy;
    let disc = b * b - a * c;
    if disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    Some(((-b - s) / a, (-b + s) / a))
}

/// A ray's span inside a pointed arch's two discs (radius `r`, centred `a` across the axis on the springing line,
/// the springing at y = 0): the vesica the arch encloses above its springing.
#[inline]
fn vesica(ou: f32, oy: f32, du: f32, dy: f32, a: f32, r: f32) -> Option<(f32, f32)> {
    let (n1, f1) = disc(ou + a, oy, du, dy, r)?;
    let (n2, f2) = disc(ou - a, oy, du, dy, r)?;
    let (n, f) = (n1.max(n2), f1.min(f2));
    if n < f { Some((n, f)) } else { None }
}

#[inline]
fn smooth01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A ray's span between the planes `lo` < `o + d t` < `hi` along one axis.
#[inline]
fn slab(o: f32, d: f32, lo: f32, hi: f32) -> (f32, f32) {
    if d.abs() < 1.0e-12 {
        return if o >= lo && o <= hi { (-BIG, BIG) } else { (BIG, -BIG) };
    }
    let (a, b) = ((lo - o) / d, (hi - o) / d);
    if a < b { (a, b) } else { (b, a) }
}

/// A pointed arch's distance (tracery.rs `pointed`, span `w`, radius `k w`) read with its across coordinate stretched
/// by `sx`, divided by the stretched gradient's length so it stays a distance near the arch.
fn stretched(u: f32, y: f32, w: f32, k: f32, sx: f32) -> f32 {
    let x = u.abs() * sx;
    if y <= 0.0 {
        return (x - 0.5 * w) / sx;
    }
    let r = k * w;
    let a = r - 0.5 * w;
    let h = (r * r - a * a).max(0.0).sqrt();
    let (qx, qy, f) = if (y - h) * a > x * h {
        let (qx, qy) = (x, y - h);
        (qx, qy, (qx * qx + qy * qy).sqrt())
    } else {
        let (qx, qy) = (x + a, y);
        (qx, qy, (qx * qx + qy * qy).sqrt() - r)
    };
    let len = (qx * qx + qy * qy).sqrt().max(1.0e-6);
    f * len / (sx * sx * qx * qx + qy * qy).sqrt().max(1.0e-6)
}

impl Recess {
    /// A window `win` in a wall whose face stands at `face` (|x|), its glass at `glass`, springing at `spring`, its
    /// reveal's mouth `splay` out from its outline at the face.
    pub fn new(win: Window, face: f32, glass: f32, spring: f32, splay: f32, palette: Palette) -> Recess {
        let front = glass - face - win.sections.iter().map(|s| s.depth).fold(0.0f32, f32::max);
        Recess { win, face, glass, spring, splay, palette, front }
    }

    /// How far a point lies in the reveal's air (negative in its stone) `s` out from the window's outline and `e` in
    /// from the wall's face, the reveal in its moulded orders from the mouth to the tracery's front (section.rs
    /// `reveal`).
    #[inline]
    pub(super) fn reveal(&self, s: f32, e: f32) -> f32 {
        section::reveal(s, e, self.splay, self.front)
    }

    /// The reveal's narrowest openings along a straight way through it, as (depth in from the face, how far out from
    /// the window's outline the air reaches there): each order steps in, so a ray that keeps inside the mouth at the
    /// face can still run into a deeper order. Each order's air is bounded at both its ends; the orders' inner corners
    /// lie on one straight line, so a straight ray inside the mouth and inside the last order where it begins is inside
    /// the middle one too, and one inside these three (the last order's end at the tracery's front) is clear of the
    /// reveal's stone from the face to the front.
    #[inline]
    pub(super) fn throats(&self) -> [(f32, f32); 3] {
        let ds = self.splay / 3.0;
        [(0.0, self.splay), (2.0 * self.front / 3.0, ds), (self.front, ds)]
    }

}

/// The space a window's light falls into: the nave's, or an aisle's on side `sigma`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Space {
    Nave,
    Aisle(f32),
}

/// Which of the nave's window designs a seat holds: the clerestory's, the aisles' lancet, or one of the end walls'
/// (`Nave::ends`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Design {
    Clerestory,
    Aisle,
    End(usize),
}

/// Where a window stands, in a wall of any orientation: its design, the wall (`wall`: a side's wall 2 aisle +
/// (sigma > 0), the east wall 4, the west wall 5), the wall's normal from the room into the stone (`into`, level,
/// unit) and the face's toward the room (`room`), the world axis the wall runs along (`along`, unit) and the way
/// across the window as seen from the room (`dir`, `s` times `along`, so the windows facing each other read alike,
/// not as mirror twins), the window's axis on `along` (`mid`), the wall's face and the glass's plane (as `q · into`),
/// the space its light falls into, whether looking down through it shows the aisles' roofs (a clerestory's) or the
/// ground, and its number in its wall (a side's bay, an end wall's window) for the logs. The vectors are built with
/// clean zeros, so a seat in a side wall reads exactly as the side walls' own arithmetic did.
#[derive(Clone, Copy, Debug)]
pub struct Seat {
    pub design: Design,
    pub wall: u8,
    pub into: Vec3f,
    pub room: Vec3f,
    pub along: Vec3f,
    pub dir: Vec3f,
    pub s: f32,
    pub mid: f32,
    pub face: f32,
    pub glass: f32,
    pub space: Space,
    pub roofed: bool,
    pub k: i32,
    /// A doorway: an opening of the same kind, shut by oak leaves at the glass's plane; no window's light.
    pub door: bool,
    /// The box its reveal's mouth fills on the wall's face: along `along` from, to and y from, to (set with the
    /// design, `Seat::with_box`).
    pub mouth: [f32; 4],
}

impl Seat {
    /// The window of bay `k` (middle `zc`) on side `sigma`, its wall's face and glass at |x| = `face`, `glass`.
    fn side(design: Design, aisle: bool, sigma: f32, k: i32, zc: f32, face: f32, glass: f32) -> Seat {
        Seat {
            design,
            wall: 2 * aisle as u8 + (sigma > 0.0) as u8,
            into: vec3f(sigma, 0.0, 0.0),
            room: vec3f(-sigma, 0.0, 0.0),
            along: vec3f(0.0, 0.0, 1.0),
            dir: vec3f(0.0, 0.0, sigma),
            s: sigma,
            mid: zc,
            face,
            glass,
            space: if aisle { Space::Aisle(sigma) } else { Space::Nave },
            roofed: !aisle,
            k,
            door: false,
            mouth: [f32::MAX, f32::MIN, f32::MAX, f32::MIN],
        }
    }

    /// The seat with its mouth's box set from its design `rc`.
    fn with_box(self, rc: &Recess) -> Seat {
        let (l, b, r, t) = rc.win.extent();
        let (a0, a1) = (self.mid + self.s * l, self.mid + self.s * r);
        Seat { mouth: [a0.min(a1) - rc.splay, a0.max(a1) + rc.splay, rc.spring + b - rc.splay, rc.spring + t + rc.splay], ..self }
    }

    /// A window in an end wall (`west`: the wall at z = `length`, else the east wall at z = 0), its axis at x = `mid`,
    /// its reveal `depth` deep, opening into `space`; its number in the wall `k`.
    fn end(design: Design, west: bool, length: f32, mid: f32, depth: f32, space: Space, k: i32) -> Seat {
        let (n, face) = if west { (1.0, length) } else { (-1.0, 0.0) };
        Seat {
            design,
            wall: 4 + west as u8,
            into: vec3f(0.0, 0.0, n),
            room: vec3f(0.0, 0.0, -n),
            along: vec3f(1.0, 0.0, 0.0),
            // seen from the room the window's right lies toward -x in the wall at z = `length`, toward +x in the other
            dir: vec3f(-n, 0.0, 0.0),
            s: -n,
            mid,
            face,
            glass: face + depth,
            space,
            roofed: false,
            k,
            door: false,
            mouth: [f32::MAX, f32::MIN, f32::MAX, f32::MIN],
        }
    }

    /// How far `q` lies in from the wall's face (negative in front of it).
    #[inline]
    pub fn e(&self, q: Vec3f) -> f32 {
        q.dot(self.into) - self.face
    }

    /// A point's coordinates in the window `rc`'s own frame: across it as seen from the room, and up from its
    /// springing.
    #[inline]
    pub fn uv(&self, rc: &Recess, q: Vec3f) -> (f32, f32) {
        (self.s * (q.dot(self.along) - self.mid), q.y - rc.spring)
    }

    /// The point `level` along `into` (as `face` and `glass` are given), `u` across from the window's axis (as `uv`
    /// gives it) and at height `y`.
    #[inline]
    pub fn at(&self, level: f32, u: f32, y: f32) -> Vec3f {
        let a = self.mid + self.s * u;
        vec3f(self.into.x * level + self.along.x * a, y, self.into.z * level + self.along.z * a)
    }

    /// The world direction of `a` across the window (along `along`) and `y` up, its zeros clean.
    #[inline]
    pub fn plane(&self, a: f32, y: f32) -> Vec3f {
        vec3f(self.along.x * a + 0.0, y, self.along.z * a + 0.0)
    }
}

impl Vault {
    pub fn new(xc: f32, half: f32, bay: f32, spring: f32, crown: f32) -> Vault {
        let (s, h) = (2.0 * half, crown - spring);
        let r = (h * h + 0.25 * s * s) / s;
        Vault { xc, half, bay, spring, crown, r, a: r - half, k: r / s }
    }

    /// The ray's exit from the void under the vault (its webs lowered by `lower`), on side `sigma` of the nave: the
    /// void over the springing is the barrel over the span joined with each bay's barrel, so the ray is followed from
    /// where it first lies over the springing inside the span, from barrel to barrel, until it is in neither (at most
    /// three: the span's barrel is convex and is left once, and the bays' barrels touch only at the springing). The
    /// second value says it left through a bay's barrel. None when it never lies under the vault.
    fn exit(&self, o: Vec3f, d: Vec3f, sigma: f32, lower: f32) -> Option<(f32, bool)> {
        let r = self.r - lower;
        let (ox, oy) = (o.x - sigma * self.xc, o.y - self.spring);
        let st = 2.0 * self.half / self.bay;
        let (y0, y1) = slab(oy, d.y, 0.0, BIG);
        let (x0, x1) = slab(ox, d.x, -self.half, self.half);
        let (t0, t1) = (y0.max(x0).max(0.0), y1.min(x1));
        if t0 >= t1 {
            return None;
        }
        let in_discs = |u: f32, y: f32| y >= 0.0 && (u + self.a) * (u + self.a) + y * y < r * r && (u - self.a) * (u - self.a) + y * y < r * r;
        let span = vesica(ox, oy, d.x, d.y, self.a, r);
        let mut t = t0 + 1.0e-4;
        let mut through_bay = false;
        let mut moved = false;
        for _ in 0..3 {
            let (x, y, z) = (ox + d.x * t, oy + d.y * t, o.z + d.z * t);
            let zc = ((z / self.bay).floor() + 0.5) * self.bay;
            let next = if in_discs(x, y) {
                through_bay = false;
                span.map(|s| s.1)
            } else if in_discs((z - zc) * st, y) {
                through_bay = true;
                vesica((o.z - zc) * st, oy, d.z * st, d.y, self.a, r).map(|s| s.1)
            } else {
                None
            };
            match next {
                Some(f) if f > t => {
                    t = f + 1.0e-4;
                    moved = true;
                }
                _ => break,
            }
        }
        let t = t - 1.0e-4;
        if !moved || oy + d.y * t < 0.0 {
            return None;
        }
        Some((t, through_bay))
    }

    /// How far `p` (`ax` across from the vault's axis, `y`, `z`) lies inside the void under the vault, at most:
    /// over the springing the void is the span's barrel joined with the bay's, each the inside of two discs, so the
    /// depth inside the union is at least the deeper of the two (the bay's read in its stretched frame and divided by
    /// the stretch, which only shortens it). Under the springing the vault is not the nearest stone.
    fn void(&self, ax: f32, y: f32, z: f32) -> f32 {
        let y = y - self.spring;
        if y < 0.0 {
            return BIG;
        }
        let pointed_in = |u: f32| self.r - ((u.abs() + self.a) * (u.abs() + self.a) + y * y).sqrt();
        let st = 2.0 * self.half / self.bay;
        let zc = ((z / self.bay).floor() + 0.5) * self.bay;
        pointed_in(ax).max(pointed_in((z - zc) * st) / st)
    }

    /// The ribs and bosses under the web at `p` (`ax` across from the vault's axis): the transverse rib over each
    /// pier line, the two diagonals of each bay on its groins, the wall ribs against the walls over each bay, a boss
    /// where the diagonals cross. Each rib is the section (section.rs `rib`) at (depth under its arch, across its
    /// plane). Under the springing the ribs are no nearer than their feet against the walls: up an arch that springs
    /// upright the rib leans in no faster than it rises, so a point `below` the springing and `side` in from where the
    /// ribs' stone begins there lies at least (below + side) / sqrt 2 from any rib (not `below` alone, which would read
    /// as a ceiling of stone over the whole span at the springing).
    fn ribs(&self, ax: f32, y: f32, z: f32) -> f32 {
        let below = self.spring - y;
        if below > 0.0 {
            let side = (self.half - RIB_HANG - ax).max(0.0);
            return below.max((below + side) * std::f32::consts::FRAC_1_SQRT_2);
        }
        let s = 2.0 * self.half;
        let zp = z - (z / self.bay).round() * self.bay;
        let transverse = section::rib(-pointed(ax, y - self.spring, s, self.k), zp);
        let zc = ((z / self.bay).floor() + 0.5) * self.bay;
        let au = (z - zc).abs();
        let (hx, hz) = (self.half, 0.5 * self.bay);
        let dl = (hx * hx + hz * hz).sqrt();
        let rho = (ax * hx + au * hz) / dl;
        let across = (ax * hz - au * hx) / dl;
        let diagonal = section::rib(-stretched(rho, y - self.spring, s, self.k, hx / dl), across);
        let wall = section::rib(-stretched(au, y - self.spring, s, self.k, s / self.bay), self.half - ax);
        // the boss: a flattened ball under the crown where the diagonals cross
        let (bx, by, bz) = (ax / 0.36, (y - (self.crown - 0.24)) / 0.27, au / 0.36);
        let boss = ((bx * bx + by * by + bz * bz).sqrt() - 1.0) * 0.27;
        transverse.min(diagonal).min(wall).min(boss).max(below)
    }

    /// Which rib a point on the ribs lies on and how far along it from its springing (m round its arc), for its
    /// stones: the nearest of the ribs `ribs` draws, read with `x` across from the vault's axis (signed, so the two
    /// halves of an arch are different stones). The rib's number tells the family, the bay and the quarter. Also the
    /// direction in which the way along it grows, with `x` across as given (unit): up the arc toward its crown.
    fn rib_at(&self, x: f32, y: f32, z: f32) -> (f32, u32, Vec3f) {
        let ax = x.abs();
        let yy = (y - self.spring).max(0.0);
        let s = 2.0 * self.half;
        let kp = (z / self.bay).round();
        let transverse = section::rib(-pointed(ax, yy, s, self.k), z - kp * self.bay);
        let kb = (z / self.bay).floor();
        let zc = (kb + 0.5) * self.bay;
        let au = (z - zc).abs();
        let (hx, hz) = (self.half, 0.5 * self.bay);
        let dl = (hx * hx + hz * hz).sqrt();
        let rho = (ax * hx + au * hz) / dl;
        let diagonal = section::rib(-stretched(rho, yy, s, self.k, hx / dl), (ax * hz - au * hx) / dl);
        let wall = section::rib(-stretched(au, yy, s, self.k, s / self.bay), self.half - ax);
        let side = (x < 0.0) as u32;
        let ahead = (z > zc) as u32;
        // round the arc from the springing (the arc's centre lies `a` across the axis on the springing line); the
        // way along grows as the angle does, up and in: -yy along the arch's own u (whose gradient `g` is given in
        // x and z), u + a up
        let arc = |u: f32, st: f32| self.r * yy.atan2(u + self.a) / st;
        let way = |u: f32, g: (f32, f32)| vec3f(-yy * g.0, u + self.a, -yy * g.1).normalize();
        let (sx, sz) = (if x < 0.0 { -1.0 } else { 1.0 }, if z < zc { -1.0 } else { 1.0 });
        if transverse <= diagonal && transverse <= wall {
            (arc(ax, 1.0), (kp as i32 as u32).wrapping_mul(8) + side, way(ax, (sx, 0.0)))
        } else if diagonal <= wall {
            let u = rho * hx / dl;
            (arc(u, hx / dl), (kb as i32 as u32).wrapping_mul(8) + 2 + 2 * side + ahead, way(u, (sx * hx * hx / (dl * dl), sz * hz * hx / (dl * dl))))
        } else {
            let u = au * s / self.bay;
            (arc(u, s / self.bay), (kb as i32 as u32).wrapping_mul(8) + 6 + side, way(u, (0.0, sz * s / self.bay)))
        }
    }
}

/// What a candidate hit was, worked out fully only for the nearest.
#[derive(Clone, Copy, Debug)]
enum What {
    None,
    Floor,
    EndWall,
    /// A plane facing along x at |x| = the value, on side `sigma`, facing the nave (+1) or away (-1).
    Plane { sigma: f32, facing: f32 },
    /// A horizontal plane of the gallery's passage (its floor faces up).
    Level { up: bool },
    Web { aisle: bool, sigma: f32, bay: bool },
    Pier { k: i32, sigma: f32 },
    Arch { k: i32, sigma: f32 },
    String { i: usize, sigma: f32 },
    /// A string course across an end wall (4 the east, 5 the west).
    EndString { i: usize, wall: u8 },
    Ribs { aisle: bool, sigma: f32 },
    Screen { k: i32, sigma: f32 },
    Shaft { k: i32, sigma: f32 },
    /// A window's reveal, tracery or glass (`Nave::seats`).
    Reveal { seat: u16, part: RevealPart },
}

#[derive(Clone, Copy, Debug)]
enum RevealPart {
    Splay,
    BarFront,
    BarSide,
    /// The glass, and the nearest the ray passed a bar's side on its way to it (m).
    Glass { clear: f32 },
    /// A doorway's leaves.
    Door,
}

/// How many near-misses a ray keeps apart before it merges them (see `Cand::graze`).
const NEARS: usize = 6;

/// The nearest hit so far, the near-misses (how near a march came to a surface it missed, as a share of the ray's
/// cone there, and how far along), the ray's cone (its width at the origin, m, and its angle) and the steps taken.
struct Cand {
    t: f32,
    what: What,
    nears: [(f32, f32); NEARS],
    n_near: usize,
    cone0: f32,
    cone: f32,
    steps: u32,
}

impl Cand {
    fn new(cone0: f32, cone: f32) -> Cand {
        Cand { t: BIG, what: What::None, nears: [(BIG, BIG); NEARS], n_near: 0, cone0, cone, steps: 0 }
    }

    #[inline]
    fn offer(&mut self, t: f32, what: What) {
        if t > 0.0 && t < self.t {
            self.t = t;
            self.what = what;
        }
    }

    /// The ray's cone's half width at `t` (m).
    #[inline]
    fn width(&self, t: f32) -> f32 {
        (self.cone0 + self.cone * t).max(1.0e-6)
    }

    /// Keeps a near-miss (`r` as a share of the cone, at `t`). Only those in front of the final hit count, which is
    /// known only after the walk, so they are kept apart; past `NEARS` the farthest is merged into the new one
    /// (the nearer share at the nearer t), which can only mark more texels as edges, never fewer.
    fn graze(&mut self, r: f32, t: f32) {
        if self.n_near < NEARS {
            self.nears[self.n_near] = (r, t);
            self.n_near += 1;
            return;
        }
        let far = (0..NEARS).max_by(|&a, &b| self.nears[a].1.total_cmp(&self.nears[b].1)).unwrap_or(0);
        let (fr, ft) = self.nears[far];
        self.nears[far] = (fr.min(r), ft.min(t));
    }

    /// The nearest a march came to a surface it missed in front of the hit, as a share of the cone.
    fn near(&self) -> f32 {
        self.nears[..self.n_near].iter().filter(|n| n.1 <= self.t).fold(BIG, |m, n| m.min(n.0))
    }
}

/// The share of a bay's wall between the heights `y0` and `y1` that a window springing at `spring`, set `off` either
/// side of the bay's middle (one at the middle when 0), leaves open, counted on a 64 x 64 grid once when the nave is
/// built.
fn open_share(win: &Window, off: f32, bay: f32, y0: f32, y1: f32, spring: f32) -> f32 {
    let n = 64;
    let mut open = 0;
    for j in 0..n {
        for i in 0..n {
            let u = (((i as f32 + 0.5) / n as f32 - 0.5) * bay).abs() - off;
            let y = y0 + (j as f32 + 0.5) / n as f32 * (y1 - y0);
            if win.probe(u, y - spring, 0.1).sd < 0.0 {
                open += 1;
            }
        }
    }
    open as f32 / (n * n) as f32
}

impl Nave {
    /// The share of the room's light that reaches `p`: all of it in the nave and the aisles, in the gallery's
    /// passage only what comes through its openings.
    pub fn openness(&self, p: Vec3f) -> f32 {
        let ax = p.x.abs();
        if ax > self.face + self.screen && ax < self.passage_back + 0.01 && p.y > self.passage_floor - 0.01 && p.y < self.passage_ceiling + 0.01 {
            self.passage_open
        } else {
            1.0
        }
    }

    /// The English nave `s` sets out: bays 6 m long, its span 12 m between the piers' lines, its vault's crown at
    /// 26 m.
    pub fn new(s: &Settings) -> Nave {
        // a nave has at least one bay (its probes and windows are laid out by bay)
        let (bays, rolls) = (s.bays.max(1), s.rolls);
        let bay = 6.0;
        let axis = 6.0;
        let face = axis - ARCH_FACE;
        let aisle_face = axis + ARCH_FACE;
        let outer = aisle_face + 6.0;
        // the storeys as the reference's bay sets them out: the main string 11.8 m, the gallery's openings from 12.1 m
        // (their sills on the string) to about 14.4, a thin string at 15 m, the clerestory's sill at 16.5 m and its
        // window's apex at about 23 m
        let strings = [11.8, 15.0];
        let gallery = gallery_window();
        let gallery_spring = 12.1 + 1.4;
        let clerestory = Recess::new(clerestory_window(), face, face + 1.0, 16.5 + 3.3, 0.3, s.clerestory);
        let aisle_window = Recess::new(Window::lancet(1.6, 1.3, 3.2, Head::Trefoil), outer, outer + 0.8, 2.8 + 3.2, 0.3, s.aisles);
        let gallery_off = 1.0;
        let passage_open = open_share(&gallery, gallery_off, bay, 12.0, 14.8, gallery_spring);
        // each window and its glass: the clerestory's, then the aisles', each side, each bay (as `side_seat` reads
        // them)
        let mut seats = Vec::with_capacity(4 * bays as usize);
        let mut glazing = Vec::with_capacity(4 * bays as usize);
        for aisle in [false, true] {
            let rc = if aisle { &aisle_window } else { &clerestory };
            for sigma in [-1.0f32, 1.0] {
                for k in 0..bays as i32 {
                    let zc = (k as f32 + 0.5) * bay;
                    seats.push(Seat::side(if aisle { Design::Aisle } else { Design::Clerestory }, aisle, sigma, k, zc, rc.face, rc.glass));
                    let seed = glass_seed(s.seed, aisle, k, sigma);
                    let palette = match if aisle { s.aisles } else { s.clerestory } {
                        Palette::Mixed => scheme(aisle, k, bays, sigma, seed),
                        p => p,
                    };
                    glazing.push(Glazing::new(palette, seed));
                }
            }
        }
        // the end walls: in the east (z = 0) the great window over three graded lancets, in the west (z = length) a
        // great window over the doorway, and a lancet at each aisle's end; their walls 1.2 m deep (the aisles' as their side
        // walls). The glass as a church's mixed glazing has it: the great east window a tree of life, the west a rose, the
        // east lancets leaves between a rose and a shard mosaic, the aisles' ends grisaille in the east and clear
        // quarries in the west.
        let length = bays as f32 * bay;
        let deep = 1.2;
        let ends = vec![
            Recess::new(great_east_window(), 0.0, deep, 20.1, 0.4, s.clerestory),
            Recess::new(east_lancet(1.5, 4.8), 0.0, deep, 3.0 + 4.8, 0.3, s.clerestory),
            Recess::new(east_lancet(1.3, 4.0), 0.0, deep, 3.4 + 4.0, 0.3, s.clerestory),
            Recess::new(great_west_window(), 0.0, deep, 20.6, 0.4, s.clerestory),
            Recess::new(west_door(), 0.0, deep, 4.2, 0.6, Palette::Clear),
        ];
        let aisle_mid = 0.5 * (aisle_face + outer);
        let aisle_deep = aisle_window.glass - aisle_window.face;
        let mixed = |p: Palette, then: Palette| if p == Palette::Mixed { then } else { p };
        let end_seats = [
            (Seat::end(Design::End(0), false, length, 0.0, deep, Space::Nave, 0), mixed(s.clerestory, Palette::Designed(Art::Tree))),
            (Seat::end(Design::End(1), false, length, 0.0, deep, Space::Nave, 1), mixed(s.clerestory, Palette::Designed(Art::Leaves))),
            (Seat::end(Design::End(2), false, length, -2.7, deep, Space::Nave, 2), mixed(s.clerestory, Palette::Designed(Art::Rose))),
            (Seat::end(Design::End(2), false, length, 2.7, deep, Space::Nave, 3), mixed(s.clerestory, Palette::Designed(Art::Shards))),
            (Seat::end(Design::Aisle, false, length, -aisle_mid, aisle_deep, Space::Aisle(-1.0), 4), mixed(s.aisles, Palette::Grisaille)),
            (Seat::end(Design::Aisle, false, length, aisle_mid, aisle_deep, Space::Aisle(1.0), 5), mixed(s.aisles, Palette::Grisaille)),
            (Seat::end(Design::End(3), true, length, 0.0, deep, Space::Nave, 0), mixed(s.clerestory, Palette::Designed(Art::Rose))),
            (Seat { door: true, ..Seat::end(Design::End(4), true, length, 0.0, deep, Space::Nave, 1) }, Palette::Clear),
            (Seat::end(Design::Aisle, true, length, -aisle_mid, aisle_deep, Space::Aisle(-1.0), 2), mixed(s.aisles, Palette::Plain)),
            (Seat::end(Design::Aisle, true, length, aisle_mid, aisle_deep, Space::Aisle(1.0), 3), mixed(s.aisles, Palette::Plain)),
        ];
        for (i, (seat, palette)) in end_seats.into_iter().enumerate() {
            let rc = match seat.design {
                Design::Clerestory => &clerestory,
                Design::Aisle => &aisle_window,
                Design::End(i) => &ends[i],
            };
            seats.push(seat.with_box(rc));
            glazing.push(Glazing::new(palette, s.seed.wrapping_add(1000 + 7 * i as u32)));
        }
        // what the stone weathers by: the ledges that shelter the walls under them (the string courses under and over
        // the gallery, the arcade's capitals), the sills of the clerestory's windows and the gallery's openings over
        // the nave's walls and of the aisles' windows over their outer walls, every end window's sill over its end
        // wall, and the vault's springing
        let sill = |r: &Recess, x0: f32, x1: f32| stone::Sill { y: r.spring + r.win.sill, half: 0.5 * r.win.w + r.splay, at: 0.0, x0, x1 };
        let end_sills = seats[4 * bays as usize..]
            .iter()
            .filter(|seat| !seat.door)
            .map(|seat| {
                let r = match seat.design {
                    Design::Clerestory => &clerestory,
                    Design::Aisle => &aisle_window,
                    Design::End(i) => &ends[i],
                };
                let (_, sill_v, _, _) = r.win.extent();
                stone::EndSill { y: r.spring + sill_v, half: 0.5 * (r.win.extent().2 - r.win.extent().0) + r.splay, x: seat.mid, far: seat.wall == 5, face: if seat.wall == 5 { length } else { 0.0 } }
            })
            .collect();
        let weather = stone::Weather {
            ledges: [strings[0], strings[1], IMPOST],
            sills: [
                sill(&clerestory, face - 0.6, face + 0.3),
                stone::Sill { y: gallery_spring + gallery.sill, half: 0.5 * gallery.w, at: gallery_off, x0: face - 0.6, x1: face + 0.3 },
                sill(&aisle_window, outer - 0.3, outer + 0.3),
            ],
            ends: end_sills,
            bay,
            top: 19.4,
            face,
            length,
        };
        Nave {
            seed: s.seed,
            haze: s.haze.max(0.0),
            dust: s.dust,
            motes: s.motes.max(0.0),
            glass_haze: s.glass_haze,
            passage_open,
            bays,
            bay,
            length: bays as f32 * bay,
            axis,
            face,
            aisle_face,
            outer,
            // the arcade's span 0.72 of the bay, as the reference's
            arch_w: bay - 1.7,
            arch_k: 1.0,
            rolls,
            strings,
            screen: 0.3,
            passage_back: axis + 0.9,
            passage_floor: 12.0,
            passage_ceiling: 14.8,
            gallery,
            gallery_spring,
            gallery_off,
            // the window's sill less its reveal's mouth
            shaft_top: 16.5 - 0.3,
            frame_off: 2.08,
            clerestory,
            aisle_window,
            ends,
            seats,
            glazing,
            // springing between the clerestory lights' mid-height (18.4) and the window's (19.8), as the reference's
            weather,
            vault: Vault::new(0.0, face, bay, 19.4, 27.6),
            // the aisle's crown high enough that its wall rib clears the arcade's hood mould on the aisle side
            aisle_vault: Vault::new(0.5 * (aisle_face + outer), 0.5 * (outer - aisle_face), bay, IMPOST + 0.6, 11.9),
        }
    }

    /// The seat of the window of bay `k` (clamped to the bays) on side `sigma` (the aisle's or the clerestory's).
    #[inline]
    pub(super) fn side_seat(&self, aisle: bool, k: i32, sigma: f32) -> usize {
        let bays = self.bays as usize;
        let k = (k.max(0) as usize).min(bays - 1);
        (2 * aisle as usize + (sigma > 0.0) as usize) * bays + k
    }

    /// The design of the window in `seat`.
    #[inline]
    pub(super) fn recess(&self, seat: &Seat) -> &Recess {
        match seat.design {
            Design::Clerestory => &self.clerestory,
            Design::Aisle => &self.aisle_window,
            Design::End(i) => &self.ends[i],
        }
    }

    /// The end walls' seats, with their numbers among all the seats.
    pub(super) fn end_seats(&self) -> impl Iterator<Item = (usize, &Seat)> {
        let first = 4 * self.bays as usize;
        self.seats.iter().enumerate().skip(first)
    }

    /// The seat in end wall `wall` whose reveal's mouth `p` (on or near the wall's face) lies in, if any: the one it
    /// lies deepest in.
    pub(super) fn end_seat_at(&self, wall: u8, p: Vec3f) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (si, seat) in self.end_seats() {
            let a = p.dot(seat.along);
            let m = &seat.mouth;
            if seat.wall != wall || a < m[0] || a > m[1] || p.y < m[2] || p.y > m[3] {
                continue;
            }
            let rc = self.recess(seat);
            let (u, v) = seat.uv(rc, p);
            let s = rc.win.outer(u, v) - rc.splay;
            if s < 0.0 && best.map_or(true, |b| s < b.1) {
                best = Some((si, s));
            }
        }
        best.map(|b| b.0)
    }

    /// The glass of the window in seat `si`.
    #[inline]
    pub(super) fn glazing(&self, si: usize) -> &Glazing {
        &self.glazing[si]
    }

    /// Deals every designed window's glass now, `run(n, f)` calling f(i) for every i in 0..n on the caller's workers
    /// (each window is otherwise dealt the first time a lookup reads it).
    pub fn draw_glass(&self, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) {
        run(self.glazing.len(), &|i| {
            self.glazing[i].designed(&self.recess(&self.seats[i]).win);
        });
    }

    /// The bay a z lies in (unclamped) and its middle.
    #[inline]
    pub(super) fn bay_of(&self, z: f32) -> (i32, f32) {
        let k = (z / self.bay).floor();
        (k as i32, (k + 0.5) * self.bay)
    }

    /// The arcade arch's distance out from its inner order at a point of bay `k`'s wall plane (negative in the
    /// opening).
    #[inline]
    pub(super) fn arch_s(&self, k: i32, z: f32, y: f32) -> f32 {
        let zc = (k as f32 + 0.5) * self.bay;
        pointed(z - zc, y - IMPOST, self.arch_w, self.arch_k)
    }

    /// The arcade arch of bay `k` on side `sigma` as a field.
    fn arch_field(&self, k: i32, sigma: f32, p: Vec3f, rolls: bool) -> f32 {
        let s = self.arch_s(k, p.z, p.y);
        section::arch(s, sigma * p.x - self.axis, rolls).max(IMPOST - p.y)
    }

    /// Pier `k` on side `sigma` and its vaulting shafts as a field.
    fn pier_field(&self, k: i32, sigma: f32, p: Vec3f) -> f32 {
        let (px, pz) = (sigma * p.x - self.axis, p.z - k as f32 * self.bay);
        let lo = if p.y < IMPOST + 0.05 { section::pier(px, p.y, pz) } else { BIG };
        lo.min(section::vaulting_shafts(px, p.y, pz, &self.strings, self.vault.spring))
    }

    fn string_field(&self, i: usize, sigma: f32, p: Vec3f) -> f32 {
        section::string_course(self.face - sigma * p.x, p.y - self.strings[i])
    }

    /// String course `i` carried across end wall `wall` (4 the east, 5 the west) between the nave's walls.
    fn end_string_field(&self, i: usize, wall: u8, p: Vec3f) -> f32 {
        let e = if wall == 4 { p.z } else { self.length - p.z };
        section::string_course(e, p.y - self.strings[i]).max(p.x.abs() - self.face)
    }

    /// The gallery screen of bay `k` on side `sigma` as a field: the wall's face round each of the two openings, the
    /// openings' jambs and arches stepping in by their moulded orders (the innermost on the containing arch's
    /// outline), and behind them the tracery set back by `SCREEN_SET`, pierced by the lights through the rest of the
    /// screen's depth (the tracery's distance is negative in an opening, so the sign flips).
    fn screen_field(&self, k: i32, sigma: f32, p: Vec3f) -> f32 {
        let zc = (k as f32 + 0.5) * self.bay;
        let (u, v) = ((p.z - zc).abs() - self.gallery_off, p.y - self.gallery_spring);
        let e = sigma * p.x - self.face;
        let s = self.gallery.outer(u, v) - 2.0 * JAMB_STEP;
        if s > 0.1 {
            // clear of the opening's orders: the wall's face, the tracery behind it far away
            return (-e).max(e - self.screen);
        }
        let jamb = section::jamb(s, e);
        let screen = (SCREEN_SET - e).max(-self.gallery.probe(u, v, 0.5).sd);
        jamb.min(screen).max(e - self.screen)
    }

    /// The shafts on the wall of bay `k` on side `sigma` as a field: up the bay's middle from the main string to the
    /// foot of the clerestory's reveal, and either side of the window and the gallery (as the reference frames its
    /// bay's upper wall) from the main string to the window's springing; each plinth seated down into the main
    /// string's sloped top, ringed where the upper string passes.
    fn shaft_field(&self, k: i32, sigma: f32, p: Vec3f) -> f32 {
        let zc = (k as f32 + 0.5) * self.bay;
        let (e, seat, ring) = (sigma * p.x - self.face, self.strings[0], self.strings[1]);
        let foot = seat + 0.10;
        let dz = p.z - zc;
        if dz.abs() < 0.5 * self.frame_off {
            section::colonnette(e, p.y, dz, seat, foot, ring, self.shaft_top)
        } else {
            section::colonnette(e, p.y, dz.abs() - self.frame_off, seat, foot, ring, self.clerestory.spring)
        }
    }

    fn vault_of(&self, aisle: bool) -> &Vault {
        if aisle { &self.aisle_vault } else { &self.vault }
    }

    /// Marches `field` along the ray over [`t0`, `t1`] (cut at the nearest hit so far): a hit within half a
    /// footprint offers itself as `what`; a miss that came within the ray's cone is kept as a near-miss (an edge for
    /// a texel, a penumbra for the sun). Steps never shrink below the resolved distance, so the march always ends.
    fn march(&self, f: impl Fn(Vec3f) -> f32, o: Vec3f, d: Vec3f, t0: f32, t1: f32, pix: f32, c: &mut Cand, what: What) -> bool {
        let mut t = t0.max(0.0);
        let end = t1.min(c.t);
        let (mut near, mut near_t) = (BIG, BIG);
        while t < end {
            let v = f(o + d * t);
            c.steps += 1;
            let foot = t * pix;
            let eps = (0.5 * foot).max(EPS_MIN);
            if v < eps {
                c.offer(t.max(1.0e-4), what);
                return true;
            }
            let r = v / c.width(t);
            if r < near {
                (near, near_t) = (r, t);
            }
            t += v;
        }
        if near < 1.0 {
            c.graze(near, near_t);
        }
        false
    }

    /// The nearest surface along the ray from `o` in the unit direction `d`, with `pix` the angle a texel spans (for
    /// the footprint).
    pub fn cast(&self, o: Vec3f, d: Vec3f, pix: f32) -> Hit {
        let c = self.walk(o, d, pix, Cand::new(0.0, pix));
        self.finish(o, d, pix, c)
    }

    fn walk(&self, o: Vec3f, d: Vec3f, pix: f32, mut c: Cand) -> Cand {
        self.planes(o, d, pix, &mut c);
        self.vaults(o, d, pix, &mut c);
        self.bays_along(o, d, pix, &mut c);
        self.strings_along(o, d, pix, &mut c);
        c
    }

    /// The sun's light let through toward `d` from `o` (its share, coloured by the glass it leaves through; 0 when
    /// stone is in the way), the sun a disc `angle` across, seen from a receiver `foot` wide (what the texel covers
    /// there). Its edges are a penumbra, as the disc makes them, widened to the receiver's footprint so a far texel
    /// averages its shadow edge instead of picking one side: the glass's leads are blurred over that cone's width at
    /// that distance, a tracery bar's edge and any stone the ray passes close by fade the light over the cone (on the
    /// lit side of the edge). The glass bends what keeps its way by `spread` (rad) more: its picture is blurred over
    /// that cone as well, and so is it over `smear`, how much more a receiver seen at a grazing angle covers along its
    /// surface than across, so a far pool's coloured border does not break into single texels; the shadow edges are
    /// not (their fade darkens only the lit side, so widened it would dim a far pool as a whole).
    /// Only the share of the glass's light that keeps its way (`Hit::keeps`: what its paint does not scatter) goes on.
    pub fn sun(&self, o: Vec3f, d: Vec3f, angle: f32, spread: f32, foot: f32, smear: f32) -> (Vec3f, u32) {
        let c = self.walk(o, d, 1.0e-5, Cand::new(0.5 * foot, 0.5 * angle));
        let steps = c.steps;
        if !matches!(c.what, What::Reveal { part: RevealPart::Glass { .. }, .. }) {
            return (vec3f(0.0, 0.0, 0.0), steps);
        }
        let past = smooth01(c.near());
        let width = c.width(c.t);
        let hit = self.finish(o, d, (2.0 * width + smear.max(0.0)) / c.t.max(1.0e-3) + spread.max(0.0), c);
        let bar = smooth01(hit.cavity / width);
        (hit.glass * (past * bar * hit.keeps), steps)
    }

    /// The floor, the end walls, the walls' faces with their masks, the gallery's passage, and the windows' reveals.
    fn planes(&self, o: Vec3f, d: Vec3f, pix: f32, c: &mut Cand) {
        if d.y < 0.0 {
            c.offer(-o.y / d.y, What::Floor);
        }
        if d.z < 0.0 {
            self.end_wall(4, -o.z / d.z, o, d, pix, c);
        } else if d.z > 0.0 {
            self.end_wall(5, (self.length - o.z) / d.z, o, d, pix, c);
        }
        // a ray starting inside an end window's reveal (the sun's ray from its stone or its tracery) follows it from
        // where it is
        for (si, seat) in self.end_seats() {
            let e = seat.e(o);
            if e > 0.0 && e < seat.glass - seat.face {
                self.window_from_face(si, o, d, 0.0, pix, c, What::EndWall);
            }
        }
        for sigma in [-1.0f32, 1.0] {
            let dx = sigma * d.x;
            let ox = sigma * o.x;
            // the nave's faces: open under the impost, the arcade's mouldings marched in their tube (bays_along), the
            // gallery's screen marched (bays_along), the clerestory's reveals followed in
            if dx > 0.0 && ox < self.face {
                let t = (self.face - ox) / dx;
                let p = o + d * t;
                if p.y >= IMPOST && p.y < self.strings[0] + 0.05 {
                    let (k, _) = self.bay_of(p.z);
                    if self.arch_s(k, p.z, p.y) >= ARCH_REACH {
                        c.offer(t, What::Plane { sigma, facing: 1.0 });
                    }
                } else if p.y >= self.strings[1] - 0.05 {
                    self.side_window(false, sigma, o, d, t, pix, c);
                }
            }
            // the arcade wall's aisle face, seen from the aisle (up to the gallery's floor: above it the passage runs
            // out past this plane)
            if dx < 0.0 && ox > self.aisle_face {
                let t = (self.aisle_face - ox) / dx;
                let p = o + d * t;
                if p.y >= IMPOST && p.y < self.passage_floor {
                    let (k, _) = self.bay_of(p.z);
                    if self.arch_s(k, p.z, p.y) >= ARCH_REACH {
                        c.offer(t, What::Plane { sigma, facing: -1.0 });
                    }
                }
            }
            // the aisle's outer wall and its lancets
            if dx > 0.0 && ox < self.outer {
                let t = (self.outer - ox) / dx;
                self.side_window(true, sigma, o, d, t, pix, c);
            }
            // the gallery's passage: its back wall, floor and ceiling between the screen and the back
            let (inner, back) = (self.face + self.screen, self.passage_back);
            if dx > 0.0 && ox < back {
                let t = (back - ox) / dx;
                let y = o.y + d.y * t;
                if y > self.passage_floor && y < self.passage_ceiling {
                    c.offer(t, What::Plane { sigma, facing: 1.0 });
                }
            }
            for (level, up) in [(self.passage_floor, true), (self.passage_ceiling, false)] {
                if (d.y < 0.0) == up && d.y != 0.0 {
                    let t = (level - o.y) / d.y;
                    let x = sigma * (o.x + d.x * t);
                    if x > inner && x < back {
                        c.offer(t, What::Level { up });
                    }
                }
            }
            // a ray starting inside a reveal (the sun's ray from its stone or its tracery) follows it from where it is
            for (rc, aisle) in [(&self.clerestory, false), (&self.aisle_window, true)] {
                let e = ox - rc.face;
                if e > 0.0 && e < rc.glass - rc.face {
                    self.side_window(aisle, sigma, o, d, 0.0, pix, c);
                }
            }
        }
    }

    /// An end wall (`wall`: 4 the east's face at z = 0, 5 the west's at z = `length`) where the ray crosses its face
    /// at `t`: solid, but where a window's reveal opens in it.
    fn end_wall(&self, wall: u8, t: f32, o: Vec3f, d: Vec3f, pix: f32, c: &mut Cand) {
        if t > 0.0 && t < c.t {
            if let Some(si) = self.end_seat_at(wall, o + d * t) {
                self.window_from_face(si, o, d, t, pix, c, What::EndWall);
                return;
            }
        }
        c.offer(t, What::EndWall);
    }

    /// The window of a side's clerestory or aisle wall in the bay where the ray crosses the wall's face (`t_face`),
    /// none outside the bays.
    fn side_window(&self, aisle: bool, sigma: f32, o: Vec3f, d: Vec3f, t_face: f32, pix: f32, c: &mut Cand) {
        if t_face >= c.t {
            return;
        }
        let (k, _) = self.bay_of((o + d * t_face).z);
        if k < 0 || k >= self.bays as i32 {
            return;
        }
        self.window_from_face(self.side_seat(aisle, k, sigma), o, d, t_face, pix, c, What::Plane { sigma, facing: 1.0 });
    }

    /// The reveal, tracery and glass of the window in seat `si`, along the ray from where it crosses the wall's face
    /// (`t_face`): the face is solid (`wall`) where the splayed outline is not; inside it the reveal is marched (the
    /// outline grows toward the face by the splay), then the tracery's front and the glass are tested.
    fn window_from_face(&self, si: usize, o: Vec3f, d: Vec3f, t_face: f32, pix: f32, c: &mut Cand, wall: What) {
        if t_face >= c.t {
            return;
        }
        let seat = &self.seats[si];
        let rc = self.recess(seat);
        let p = o + d * t_face;
        let depth = seat.glass - seat.face;
        let uv = |q: Vec3f| seat.uv(rc, q);
        let outline = |q: Vec3f| {
            let (u, v) = uv(q);
            rc.win.outer(u, v)
        };
        let e_at = |q: Vec3f| seat.e(q);
        let inside = |q: Vec3f| rc.reveal(outline(q), e_at(q));
        if inside(p) <= 0.0 {
            // the face is solid here (a ray starting inside the wall's depth elsewhere, as in the passage, is not in
            // this reveal at all)
            if t_face > 0.0 {
                c.offer(t_face, wall);
            }
            return;
        }
        let de = d.dot(seat.into);
        // the span of the ray inside the reveal, up to the tracery's front
        let front = rc.front;
        let t_front = if de > 1.0e-6 { t_face + (front - e_at(p)) / de } else { BIG };
        let before_front = e_at(p) < front;
        let what = |part| What::Reveal { seat: si as u16, part };
        let reach = 0.3;
        if before_front || de <= 1.0e-6 {
            if self.march(inside, o, d, t_face, t_front, pix, c, what(RevealPart::Splay)) {
                return;
            }
        }
        if de <= 1.0e-6 {
            return;
        }
        // from the bars' front to the glass the tracery is a prism, so the ray is marched in the window's plane: the
        // probe's distance to the nearest glass edge is how far the ray's trace may move before it can meet a bar,
        // so an oblique ray meets a mullion's side instead of jumping from one light to the next
        let t_front = t_front.max(t_face);
        let t_glass = t_face + (depth - e_at(p)) / de;
        if t_front >= c.t {
            return;
        }
        let da = d.dot(seat.along);
        let across = (da * da + d.y * d.y).sqrt();
        let (mut t, mut on_front, mut clear) = (t_front, before_front, BIG);
        loop {
            let q = o + d * t;
            let (u, v) = uv(q);
            let sd = rc.win.probe(u, v, reach).sd;
            c.steps += 1;
            if sd > -(0.5 * t * pix).max(EPS_MIN) {
                c.offer(t, what(if on_front { RevealPart::BarFront } else { RevealPart::BarSide }));
                return;
            }
            clear = clear.min(-sd);
            if t >= t_glass || t >= c.t {
                break;
            }
            on_front = false;
            t = if across > 1.0e-6 { (t - sd / across).min(t_glass) } else { t_glass };
        }
        if clear < t_glass * pix {
            c.graze(0.0, t_glass);
        }
        c.offer(t_glass, what(if seat.door { RevealPart::Door } else { RevealPart::Glass { clear } }));
    }

    /// The webs of the nave's vault and the aisles' vaults, and the band under each where the ribs hang.
    fn vaults(&self, o: Vec3f, d: Vec3f, pix: f32, c: &mut Cand) {
        for (aisle, sigma) in [(false, 1.0f32), (true, -1.0), (true, 1.0)] {
            let v = self.vault_of(aisle);
            let web = v.exit(o, d, sigma, 0.0);
            if let Some((t_web, bay)) = web {
                // the web is the vault's own only where the point lies over its span; a ray leaving sideways
                // (through a wall or a window under a lunette) still passes the ribs hanging along that wall
                let p = o + d * t_web;
                let lx = if aisle { sigma * p.x - v.xc } else { p.x };
                if lx.abs() <= v.half + 0.01 {
                    c.offer(t_web, What::Web { aisle, sigma, bay });
                }
            }
            let ax = |q: Vec3f| if aisle { (sigma * q.x - v.xc).abs() } else { q.x.abs() };
            let ribs = What::Ribs { aisle, sigma };
            if d.y > 0.0 {
                let Some((t_web, _)) = web else { continue };
                // the band the ribs hang in: from where the ray leaves the lowered vault (or crosses the springing)
                let t_cross = (v.spring - o.y) / d.y;
                let t_low = match v.exit(o, d, sigma, RIB_HANG + 0.02) {
                    Some((t, _)) => t.min(t_web),
                    None => t_cross,
                };
                // and only over the vault's span: below the springing a rib's field is its foot's section carried
                // straight down, which past the span stands out of the wall's far face (a ray crossing the springing
                // there would stop on it, a line of false rib along each row of a panorama)
                let lx = if aisle { sigma * o.x - v.xc } else { o.x };
                let (x0, x1) = slab(lx, if aisle { sigma * d.x } else { d.x }, -v.half - 0.2, v.half + 0.2);
                self.march(|q| v.ribs(ax(q), q.y, q.z), o, d, t_low.max(t_cross).max(x0).max(0.0), (t_web + 0.02).min(x1), pix, c, ribs);
            } else if o.y > v.spring {
                // a ray going down from over the springing (a camera high up, or one looking down into an aisle)
                // passes the band over the vault's span between the springing and the crown, up to the web
                let lx = if aisle { sigma * o.x - v.xc } else { o.x };
                let (x0, x1) = slab(lx, if aisle { sigma * d.x } else { d.x }, -v.half - 0.2, v.half + 0.2);
                let (y0, y1) = slab(o.y, d.y, v.spring, v.crown + 0.1);
                let end = web.map_or(BIG, |w| w.0 + 0.02);
                self.march(|q| v.ribs(ax(q), q.y, q.z), o, d, x0.max(y0).max(0.0), x1.min(y1).min(end), pix, c, ribs);
            }
        }
    }

    /// The bays the ray passes before its nearest hit so far: their piers, arcade arches and gallery screens, both
    /// sides, nearest bay first.
    fn bays_along(&self, o: Vec3f, d: Vec3f, pix: f32, c: &mut Cand) {
        let z1 = o.z + d.z * c.t.min(4.0 * self.length + 100.0);
        let (lo, hi) = (o.z.min(z1), o.z.max(z1));
        let k0 = ((lo / self.bay).floor() as i32 - 1).max(0);
        let k1 = ((hi / self.bay).ceil() as i32 + 1).min(self.bays as i32);
        let n = k1 - k0 + 1;
        for j in 0..n.max(0) {
            let k = if d.z >= 0.0 { k0 + j } else { k1 - j };
            // bay k's stone lies between its west pier's reach and its east line: once the ray reaches it only past
            // the nearest hit, so does every bay after it
            if d.z.abs() > 1.0e-6 {
                let z_near = if d.z > 0.0 { k as f32 * self.bay - PIER_REACH } else { (k + 1) as f32 * self.bay };
                if (z_near - o.z) / d.z > c.t {
                    break;
                }
            }
            for sigma in [-1.0f32, 1.0] {
                let (ox, dx) = (sigma * o.x, sigma * d.x);
                // the pier on this bay's west line: a cylinder round its axis to the impost, a box round its shafts
                let zk = k as f32 * self.bay;
                let (px, pz) = (ox - self.axis, o.z - zk);
                if let Some((t0, t1)) = disc(px, pz, dx, d.z, PIER_REACH) {
                    let (y0, y1) = slab(o.y, d.y, 0.0, IMPOST + 0.06);
                    let (a, b) = (t0.max(y0), t1.min(y1));
                    if a < b && a < c.t {
                        self.march(|q| self.pier_field(k, sigma, q), o, d, a, b, pix, c, What::Pier { k, sigma });
                    }
                }
                let (x0, x1) = slab(px, dx, -SHAFT_REACH_X, -0.5);
                let (z0, z1) = slab(pz, d.z, -SHAFT_REACH_Z, SHAFT_REACH_Z);
                let (y0, y1) = slab(o.y, d.y, IMPOST - 0.06, self.vault.spring + 0.01);
                let (a, b) = (x0.max(z0).max(y0), x1.min(z1).min(y1));
                if a < b && a < c.t {
                    self.march(|q| self.pier_field(k, sigma, q), o, d, a, b, pix, c, What::Pier { k, sigma });
                }
                if k >= self.bays as i32 {
                    continue;
                }
                // the arcade arch: the wall's depth and the hood's projection, over the impost, inside the discs of
                // its outermost moulding, within its bay
                let zc = (k as f32 + 0.5) * self.bay;
                let (x0, x1) = slab(ox, dx, self.axis - ARCH_FACE - HOOD_OUT, self.axis + ARCH_FACE + HOOD_OUT);
                let (z0, z1) = slab(o.z, d.z, zc - 0.5 * self.bay, zc + 0.5 * self.bay);
                let (y0, y1) = slab(o.y, d.y, IMPOST, BIG);
                let r = self.arch_k * self.arch_w;
                let a_c = r - 0.5 * self.arch_w;
                if let Some((v0, v1)) = vesica(o.z - zc, o.y - IMPOST, d.z, d.y, a_c, r + ARCH_REACH) {
                    let (a, b) = (x0.max(z0).max(y0).max(v0), x1.min(z1).min(y1).min(v1));
                    if a < b && a < c.t {
                        let rolls = self.rolls == Rolls::Field;
                        self.march(|q| self.arch_field(k, sigma, q, rolls), o, d, a, b, pix, c, What::Arch { k, sigma });
                    }
                }
                // the gallery's screen: the openings through its depth
                let (x0, x1) = slab(ox, dx, self.face, self.face + self.screen);
                let (y0, y1) = slab(o.y, d.y, self.strings[0] + 0.05, self.strings[1] - 0.05);
                let (a, b) = (x0.max(z0).max(y0), x1.min(z1).min(y1));
                if a < b && a < c.t {
                    self.march(|q| self.screen_field(k, sigma, q), o, d, a, b, pix, c, What::Screen { k, sigma });
                }
                // the shafts on the wall's face: up the bay's middle, and either side of the window and the gallery
                let (x0, x1) = slab(ox, dx, self.face - COL_REACH, self.face + 0.01);
                for (z, top) in [(zc, self.shaft_top), (zc - self.frame_off, self.clerestory.spring), (zc + self.frame_off, self.clerestory.spring)] {
                    let (zs0, zs1) = slab(o.z, d.z, z - COL_REACH, z + COL_REACH);
                    let (y0, y1) = slab(o.y, d.y, self.strings[0], top + 0.01);
                    let (a, b) = (x0.max(zs0).max(y0), x1.min(zs1).min(y1));
                    if a < b && a < c.t {
                        self.march(|q| self.shaft_field(k, sigma, q), o, d, a, b, pix, c, What::Shaft { k, sigma });
                    }
                }
            }
        }
    }

    /// The string courses: prisms along the nave and across its end walls, so each is a 2D march in the section's
    /// plane.
    fn strings_along(&self, o: Vec3f, d: Vec3f, pix: f32, c: &mut Cand) {
        for wall in [4u8, 5] {
            let (z0, z1) = if wall == 4 { (-0.005, 0.17) } else { (self.length - 0.17, self.length + 0.005) };
            let (za, zb) = slab(o.z, d.z, z0, z1);
            let (x0, x1) = slab(o.x, d.x, -self.face, self.face);
            for i in 0..2 {
                let (y0, y1) = slab(o.y, d.y, self.strings[i] - 0.14, self.strings[i] + 0.19);
                let (a, b) = (za.max(x0).max(y0), zb.min(x1).min(y1));
                if a < b && a < c.t {
                    self.march(|q| self.end_string_field(i, wall, q), o, d, a, b, pix, c, What::EndString { i, wall });
                }
            }
        }
        for sigma in [-1.0f32, 1.0] {
            let (x0, x1) = slab(sigma * o.x, sigma * d.x, self.face - 0.17, self.face + 0.005);
            for i in 0..2 {
                let (y0, y1) = slab(o.y, d.y, self.strings[i] - 0.14, self.strings[i] + 0.19);
                let (z0, z1) = slab(o.z, d.z, 0.0, self.length);
                let (a, b) = (x0.max(y0).max(z0), x1.min(y1).min(z1));
                if a < b && a < c.t {
                    self.march(|q| self.string_field(i, sigma, q), o, d, a, b, pix, c, What::String { i, sigma });
                }
            }
        }
    }

    /// The gradient of a field at `p` by four taps (a tetrahedron), `h` apart.
    fn gradient(f: impl Fn(Vec3f) -> f32, p: Vec3f, h: f32) -> Vec3f {
        Self::taps(f, p, h).normalize()
    }

    /// The four taps' sum: 4 h times the gradient where the field is a distance to one face; shorter where the taps
    /// straddle a crease between faces (a moulding's arris or hollow inside the texel).
    fn taps(f: impl Fn(Vec3f) -> f32, p: Vec3f, h: f32) -> Vec3f {
        let k = [vec3f(1.0, -1.0, -1.0), vec3f(-1.0, -1.0, 1.0), vec3f(-1.0, 1.0, -1.0), vec3f(1.0, 1.0, 1.0)];
        let mut g = vec3f(0.0, 0.0, 0.0);
        for kk in k {
            g = g + kk * f(p + kk * h);
        }
        g
    }

    /// Works out the winning candidate: its normal, kind, material coordinates and, for glass, its transmittance.
    fn finish(&self, o: Vec3f, d: Vec3f, pix: f32, c: Cand) -> Hit {
        let p = o + d * c.t;
        let foot = c.t * pix;
        let h = (0.5 * foot).clamp(0.002, 0.03);
        let mut hit = Hit {
            t: c.t,
            p,
            n: vec3f(0.0, 1.0, 0.0),
            kind: Kind::Wall,
            u: p.z,
            v: p.y,
            du: vec3f(0.0, 0.0, 1.0),
            dv: vec3f(0.0, 1.0, 0.0),
            cavity: 0.0,
            glass: vec3f(0.0, 0.0, 0.0),
            keeps: 1.0,
            opaque: 0.0,
            edge: c.near() < EDGE_NEAR,
            turn: false,
            crease: vec3f(0.0, 0.0, 0.0),
            steps: c.steps,
            element: 0,
        };
        let grazing = |n: Vec3f| n.dot(d).abs() < 0.25;
        match c.what {
            What::None => {
                hit.kind = Kind::Wall;
                hit.n = -d;
            }
            What::Floor => {
                hit.kind = Kind::Floor;
                hit.u = p.x;
                hit.v = p.z;
                (hit.du, hit.dv) = (vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0));
            }
            What::EndWall => {
                hit.n = vec3f(0.0, 0.0, -d.z.signum());
                hit.u = p.x;
                hit.du = vec3f(1.0, 0.0, 0.0);
                // where a vault's web meets the end wall the two planes cross inside one texel: neither is a march's
                // silhouette, so the texel is marked an edge and sampled again, or the line between them steps
                let ax = p.x.abs();
                let (v, x) = if ax < self.face { (&self.vault, ax) } else { (&self.aisle_vault, (ax - self.aisle_vault.xc).abs()) };
                hit.edge |= p.y > v.spring && v.void(x, p.y, p.z) < foot;
            }
            What::Plane { sigma, facing } => {
                hit.n = vec3f(-sigma * facing, 0.0, 0.0);
            }
            What::Level { up } => {
                hit.n = vec3f(0.0, if up { 1.0 } else { -1.0 }, 0.0);
                hit.u = p.z;
                hit.v = p.x;
                hit.dv = vec3f(1.0, 0.0, 0.0);
            }
            What::Web { aisle, sigma, bay } => {
                // into the air from the barrel the ray left through: over the span (across x) or over the bay
                let v = self.vault_of(aisle);
                let y = p.y - v.spring;
                hit.n = if bay {
                    let (_, zc) = self.bay_of(p.z);
                    let st = 2.0 * v.half / v.bay;
                    let u = (p.z - zc) * st;
                    vec3f(0.0, -y, -(u.abs() + v.a) * u.signum() * st)
                } else {
                    let (lx, s) = if aisle { (sigma * p.x - v.xc, sigma) } else { (p.x, 1.0) };
                    vec3f(-(lx.abs() + v.a) * lx.signum() * s, -y, 0.0)
                }
                .normalize();
                hit.kind = Kind::Web;
                hit.u = p.x;
                hit.v = p.z;
                // (where it meets an end wall, as there)
                hit.edge |= p.z < foot || self.length - p.z < foot;
            }
            What::Pier { k, sigma } => {
                hit.n = Self::gradient(|q| self.pier_field(k, sigma, q), p, h);
                hit.kind = Kind::Pier;
                let (px, pz) = (sigma * p.x - self.axis, p.z - k as f32 * self.bay);
                // the angle round the pier's axis: the drums' material puts a joint where it wraps (stone.rs `drums`)
                hit.u = pz.atan2(px);
                // the angle grows round the axis: px runs along sigma x
                hit.du = vec3f(-sigma * pz, 0.0, px) * (1.0 / (px * px + pz * pz).sqrt().max(1.0e-6));
                hit.element = (k as u32).wrapping_mul(2) + (sigma > 0.0) as u32;
                hit.edge |= grazing(hit.n);
            }
            What::Arch { k, sigma } => {
                let rolled = |q| self.arch_field(k, sigma, q, true);
                let g = Self::taps(rolled, p, h);
                hit.n = g.normalize();
                // a roll's arris or a hollow inside the texel (the mouldings are a few centimetres across, under a texel
                // from across the nave) is sampled again, so a texel landing in a hollow does not show as a dark dot
                // and a sun patch's edge over the rolls does not notch
                hit.edge |= g.length() < 0.8 * 4.0 * h;
                if self.rolls == Rolls::Painted {
                    // the hollows' depth under the square step the ray met
                    hit.cavity = ((rolled)(p) / 0.06).clamp(0.0, 1.0);
                }
                hit.kind = Kind::Arch;
                let zc = (k as f32 + 0.5) * self.bay;
                // along the arch: its angle round the arc's centre, a voussoir every half metre
                let r = self.arch_k * self.arch_w;
                let ac = r - 0.5 * self.arch_w;
                let u = (p.z - zc).abs();
                hit.u = (u + ac).atan2(p.y - IMPOST) * r;
                hit.v = sigma * p.x;
                // round the arc away from its springing, on either half of the arch
                hit.du = vec3f(0.0, -(u + ac), (p.y - IMPOST) * (p.z - zc).signum()).normalize();
                hit.dv = vec3f(sigma, 0.0, 0.0);
                hit.element = 1000 + (k as u32).wrapping_mul(2) + (sigma > 0.0) as u32;
                hit.edge |= grazing(hit.n);
            }
            What::String { i, sigma } => {
                hit.n = Self::gradient(|q| self.string_field(i, sigma, q), p, h);
                hit.kind = Kind::String;
                hit.element = 2 * i as u32 + (sigma > 0.0) as u32;
                hit.edge |= grazing(hit.n);
            }
            What::EndString { i, wall } => {
                hit.n = Self::gradient(|q| self.end_string_field(i, wall, q), p, h);
                hit.kind = Kind::String;
                // its stones run across the nave
                hit.u = p.x;
                hit.du = vec3f(1.0, 0.0, 0.0);
                hit.element = 2 * i as u32 + 4 * wall as u32;
                hit.edge |= grazing(hit.n);
            }
            What::Ribs { aisle, sigma } => {
                let v = self.vault_of(aisle);
                let lx = |q: Vec3f| if aisle { sigma * q.x - v.xc } else { q.x };
                hit.n = Self::gradient(|q| v.ribs(lx(q).abs(), q.y, q.z), p, h);
                hit.kind = Kind::Rib;
                let (along, rib, way) = v.rib_at(lx(p), p.y, p.z);
                hit.u = along;
                hit.v = p.x + p.z;
                // the way along, across in the world's x (an aisle's x runs as sigma x)
                hit.du = vec3f(if aisle { sigma * way.x } else { way.x }, way.y, way.z);
                hit.dv = vec3f(1.0, 0.0, 1.0) * std::f32::consts::FRAC_1_SQRT_2;
                hit.element = rib.wrapping_mul(4) + if aisle { 2 + (sigma > 0.0) as u32 } else { 0 };
                hit.edge |= grazing(hit.n);
            }
            What::Screen { k, sigma } => {
                hit.n = Self::gradient(|q| self.screen_field(k, sigma, q), p, h);
                hit.kind = Kind::Tracery;
                hit.edge |= grazing(hit.n);
            }
            What::Shaft { k, sigma } => {
                hit.n = Self::gradient(|q| self.shaft_field(k, sigma, q), p, h);
                hit.kind = Kind::Shaft;
                // up the shaft, and round its axis in metres of its own girth
                let dz = p.z - (k as f32 + 0.5) * self.bay;
                let which = if dz.abs() < 0.5 * self.frame_off { 0 } else if dz < 0.0 { 1 } else { 2 };
                let pz = if which == 0 { dz } else { dz - dz.signum() * self.frame_off };
                let px = sigma * p.x - self.face + section::COL_AT;
                hit.u = p.y;
                hit.v = pz.atan2(px) * section::COL_R;
                (hit.du, hit.dv) = (vec3f(0.0, 1.0, 0.0), vec3f(-sigma * pz, 0.0, px) * (1.0 / (px * px + pz * pz).sqrt().max(1.0e-6)));
                hit.element = 5000 + (k as u32).wrapping_mul(8) + 2 * which + (sigma > 0.0) as u32;
                hit.edge |= grazing(hit.n);
            }
            What::Reveal { seat: si, part } => {
                let seat = &self.seats[si as usize];
                let rc = self.recess(seat);
                let (wu, wv) = seat.uv(rc, p);
                match part {
                    RevealPart::Splay => {
                        let f = |q: Vec3f| {
                            let (u, v) = seat.uv(rc, q);
                            rc.reveal(rc.win.outer(u, v), seat.e(q))
                        };
                        let k = [vec3f(1.0, -1.0, -1.0), vec3f(-1.0, -1.0, 1.0), vec3f(-1.0, 1.0, -1.0), vec3f(1.0, 1.0, 1.0)];
                        let (mut g, mut sum) = (vec3f(0.0, 0.0, 0.0), 0.0f32);
                        for kk in k {
                            let v = f(p + kk * h);
                            g = g + kk * v;
                            sum += v;
                        }
                        hit.n = g.normalize();
                        // the orders' arrises and hollows are creases inside one surface, not silhouettes: a texel
                        // whose taps straddle one takes two more rays across it (a crease is a line: two, not the
                        // four a silhouette takes), so the order lines do not step. So does one on a roll or in a
                        // hollow whose surface turns by more than half a radian across the footprint while its
                        // radius is still over half the footprint (the field's Laplacian, the taps' sum less four
                        // times the middle over 2 h squared, is the surface's curvature): the hollows and rolls two
                        // or three centimetres round, one or two texels across from the floor, were lit by one ray on
                        // a hollow's shaded upper half (facing down) or on the lit faces beside it, a texel at a time,
                        // a dotted dark line along every sill step (sampled again in hollows alone, the rolls'
                        // undersides still dotted it). A moulding smaller than that lies inside the taps, half a
                        // footprint out, and its normal is already their mean over it
                        // (the middle tap only where the taps do not straddle a crease already)
                        hit.turn = g.length() < 0.8 * 4.0 * h || {
                            let turn = (sum - 4.0 * f(p)).abs() / (2.0 * h * h) * foot;
                            turn > 0.5 && turn < 2.0
                        };
                        // the orders run along the window's outline: their normals lie in the plane of the wall's
                        // normal and the outline's, so the way they run is square to both the normal and the wall's
                        hit.crease = Vec3f::cross(hit.n, seat.room);
                        let cl = hit.crease.length();
                        hit.crease = if cl > 1.0e-3 { hit.crease * (1.0 / cl) } else { vec3f(0.0, 0.0, 0.0) };
                        // a splay facing away from the ray was reached past a lip within the march's tolerance (a
                        // ray grazing the mouth's edge from below or beside): what shows there is the wall's face
                        if hit.n.dot(d) > 0.0 {
                            hit.n = seat.room;
                        }
                        hit.kind = Kind::Reveal;
                        hit.u = wu;
                        hit.v = p.y;
                        hit.du = seat.dir;
                    }
                    RevealPart::BarFront | RevealPart::BarSide => {
                        // the probe reaches past the widest bar's middle and the ring moulded round an opening on a
                        // plate, so its gradient is a bar's side everywhere on the tracery; the wall's own normal
                        // stands in where it is flat
                        let reach = rc.splay + 2.2 * rc.win.sections.iter().map(|s| s.width).fold(0.0f32, f32::max);
                        let g = |q: Vec3f| {
                            let (u, v) = seat.uv(rc, q);
                            rc.win.probe(u, v, reach).sd
                        };
                        let e = 0.004;
                        // the gradient along the wall and up it, by steps from the hit's own probe
                        let probe = rc.win.probe(wu, wv, reach);
                        let ea = seat.along * e;
                        let (gz, gy) = (g(p + ea) - probe.sd, g(p + vec3f(0.0, e, 0.0)) - probe.sd);
                        let side = if gz * gz + gy * gy > 1.0e-12 { seat.plane(-gz, -gy).normalize() } else { seat.room };
                        hit.n = if let RevealPart::BarSide = part {
                            side
                        } else {
                            // the chamfer by the glass edge and the roll over the bar slope toward the opening, and on
                            // a plate the ring moulded round it
                            let s = rc.win.sections[probe.part.order];
                            let (_, slope) = s.face(probe.sd);
                            let slope = slope + s.ring(probe.sd - 0.5 * s.width);
                            let mut n = seat.room + side * slope;
                            // a sub-arch's band carries a roll along its arc, so the arch reads over the plate
                            let (c, band, comes) = rc.win.frame_line(wu, wv, 1.0);
                            let hb = band + 0.5 * rc.win.sections[1].width;
                            if c.abs() < hb && comes > 0.0 {
                                let f = |q: Vec3f| {
                                    let (u, v) = seat.uv(rc, q);
                                    rc.win.frame_line(u, v, 1.0).0
                                };
                                let (fz, fy) = (f(p + ea) - c, f(p + vec3f(0.0, e, 0.0)) - c);
                                if fz * fz + fy * fy > 1.0e-12 {
                                    n = n + seat.plane(fz, fy).normalize() * (0.9 * comes * c / hb);
                                }
                            }
                            // the front faces the room; a moulding's leaned normal seen from low beside it (a window's
                            // head from the floor) may lean away from the ray, which would turn it through the stone
                            // toward its own glass: it is leaned back until it faces the ray, as the stone's face does
                            let n = n.normalize();
                            let k = n.dot(d) + 0.05;
                            if k > 0.0 { (n - d * k).normalize() } else { n }
                        };
                        hit.kind = Kind::Tracery;
                        // jointed as the wall it stands in is, along it
                        hit.u = p.dot(seat.along);
                        hit.edge |= probe.sd.abs() < foot;
                    }
                    RevealPart::Glass { clear } => {
                        let probe = rc.win.probe(wu, wv, 0.3);
                        // each window's glass its own: the bay, the side and the storey in its seed
                        let g = pane(&rc.win, &probe.part, -probe.sd, self.glazing(si as usize), foot / d.dot(seat.into).abs().max(0.1));
                        hit.n = seat.room;
                        hit.kind = Kind::Glass;
                        // (on glass, the window's seat: what it shows outside)
                        hit.element = si as u32;
                        // (on glass, the nearest the ray passed a bar's side: the sun's penumbra reads it)
                        hit.cavity = clear;
                        hit.glass = g.t;
                        hit.keeps = g.keeps;
                        hit.opaque = g.opaque;
                    }
                    RevealPart::Door => {
                        hit.n = seat.room;
                        hit.kind = Kind::Door;
                        hit.u = wu;
                        hit.v = wv;
                        hit.du = seat.dir;
                        hit.element = si as u32;
                    }
                }
            }
        }
        if hit.n.dot(d) > 0.0 && !matches!(hit.kind, Kind::Glass) {
            hit.n = -hit.n;
        }
        hit
    }

    /// The distance to a side's wall holding a window of bay `k` (the aisle's or the clerestory's), from in front
    /// of it or from inside its reveal (`seat_near`); outside the bays its face.
    fn wall_near(&self, aisle: bool, k: i32, p: Vec3f) -> f32 {
        if k < 0 || k >= self.bays as i32 {
            return if aisle { &self.aisle_window } else { &self.clerestory }.face - p.x.abs();
        }
        self.seat_near(self.side_seat(aisle, k, if p.x < 0.0 { -1.0 } else { 1.0 }), p)
    }

    /// The distance to the wall holding the window in seat `si`, from in front of it or from inside its reveal: the
    /// face where it is solid, the reveal's moulded orders inside the opening (the field the march casts).
    fn seat_near(&self, si: usize, p: Vec3f) -> f32 {
        let seat = &self.seats[si];
        let rc = self.recess(seat);
        let depth = seat.glass - seat.face;
        let e = seat.e(p);
        let (u, v) = seat.uv(rc, p);
        let outer = rc.win.outer(u, v);
        if e < 0.0 {
            // in front of the face: the face, or the mouth's edge where the point stands over the opening
            let g = rc.splay - outer;
            if g <= 0.0 { -e } else { (e * e + g * g).sqrt() }
        } else if e < depth {
            rc.reveal(outer, e)
        } else {
            0.0
        }
    }

    /// The distance to end wall `wall` (4 the east, 5 the west) at `p`: its face, or near a window in it that
    /// window's reveal (the one whose outline `p` lies nearest).
    fn end_near(&self, wall: u8, p: Vec3f) -> f32 {
        let plane = if wall == 4 { p.z } else { self.length - p.z };
        if plane > 2.0 {
            return plane;
        }
        let mut strings = BIG;
        if p.x.abs() < self.face + 0.3 {
            for i in 0..2 {
                if (p.y - self.strings[i]).abs() < 0.6 {
                    strings = strings.min(self.end_string_field(i, wall, p));
                }
            }
        }
        let mut best: Option<(usize, f32)> = None;
        for (si, seat) in self.end_seats() {
            if seat.wall != wall {
                continue;
            }
            let rc = self.recess(seat);
            let (u, v) = seat.uv(rc, p);
            let s = rc.win.outer(u, v);
            if best.map_or(true, |b| s < b.1) {
                best = Some((si, s));
            }
        }
        match best {
            Some((si, _)) => self.seat_near(si, p),
            None => plane,
        }
        .min(strings)
    }

    /// The stone's distance at `p`, roughly (a lower bound near the surfaces that matter for occlusion): the floor,
    /// the walls (the arcade's openings and mouldings, the piers and their shafts, the string courses), the vaults
    /// and their ribs, the end walls. What light the occlusion taps read.
    pub fn field(&self, p: Vec3f) -> f32 {
        let ax = p.x.abs();
        let sigma = if p.x < 0.0 { -1.0 } else { 1.0 };
        let mut f = p.y.min(self.end_near(4, p)).min(self.end_near(5, p));
        let (k, _) = self.bay_of(p.z);
        let kp = (p.z / self.bay).round() as i32;
        if (ax - self.axis).abs() < 1.6 && kp >= 0 && kp <= self.bays as i32 {
            if (p.z - kp as f32 * self.bay).abs() < 1.6 {
                f = f.min(self.pier_field(kp, sigma, p));
            }
        }
        let in_bays = k >= 0 && k < self.bays as i32;
        if in_bays && p.y > self.strings[0] && p.y < self.clerestory.spring + 0.1 && (ax - self.face).abs() < 0.4 {
            let (_, zc) = self.bay_of(p.z);
            let dz = (p.z - zc).abs();
            if dz < 0.4 || (dz - self.frame_off).abs() < 0.4 {
                f = f.min(self.shaft_field(k, sigma, p));
            }
        }
        if p.y > self.strings[1] - 0.05 && ax < self.face + 1.2 {
            // the clerestory storey: its wall, the window's reveal, the vault
            f = f.min(self.wall_near(false, k, p));
            if (p.y - self.strings[1]).abs() < 0.6 {
                f = f.min(self.string_field(1, sigma, p));
            }
            // the vault over the bays only: past an end wall's face (in its windows' reveals) the vault's bays do not
            // go on
            if in_bays && p.y > self.vault.spring - 0.6 && ax < self.face {
                f = f.min(self.vault.void(ax, p.y, p.z)).min(self.vault.ribs(ax, p.y, p.z));
            }
        } else if p.y > self.strings[0] + 0.05 && ax < self.passage_back + 0.5 {
            // the gallery storey: the screen's face toward the nave, the passage behind it
            let inner = self.face + self.screen;
            if ax < inner {
                f = f.min(if in_bays { self.screen_field(k, sigma, p) } else { self.face - ax });
            } else {
                f = f.min(p.y - self.passage_floor).min(self.passage_ceiling - p.y).min(self.passage_back - ax).min(ax - inner);
            }
            for i in 0..2 {
                if (p.y - self.strings[i]).abs() < 0.6 {
                    f = f.min(self.string_field(i, sigma, p));
                }
            }
        } else if ax < self.face {
            // the nave under the gallery: the arcade's face and mouldings
            let wall = if p.y < IMPOST {
                BIG
            } else if in_bays && self.arch_s(k, p.z, p.y) < ARCH_REACH + 0.3 {
                self.arch_field(k, sigma, p, self.rolls == Rolls::Field)
            } else {
                self.face - ax
            };
            f = f.min(wall);
            if (p.y - self.strings[0]).abs() < 0.6 {
                f = f.min(self.string_field(0, sigma, p));
            }
        } else if ax > self.aisle_face {
            // an aisle: the arcade's aisle face, the outer wall and its lancets, the aisle's vault
            let v = &self.aisle_vault;
            let a = (ax - v.xc).abs();
            let wall = if p.y < IMPOST {
                BIG
            } else if in_bays && self.arch_s(k, p.z, p.y) < ARCH_REACH + 0.3 {
                self.arch_field(k, sigma, p, self.rolls == Rolls::Field)
            } else {
                ax - self.aisle_face
            };
            f = f.min(wall).min(self.wall_near(true, k, p));
            if ax < self.outer && in_bays {
                f = f.min(v.void(a, p.y, p.z));
                if p.y > v.spring - 0.6 {
                    f = f.min(v.ribs(a, p.y, p.z));
                }
            }
        } else {
            // within the arcade wall's depth: the arch's soffit and orders
            f = f.min(if in_bays { self.arch_field(k, sigma, p, true) } else { BIG });
        }
        f
    }
}
