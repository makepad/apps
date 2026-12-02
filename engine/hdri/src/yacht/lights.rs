//! The aft deck's own lights (the yacht scenes at blue hour and at night; the prototype's night rig, build_hybrid.py):
//! the two downlights in the flybridge's overhang (where the cabin's decal holds them: warm, a 110 degree cone), four
//! spots on the flybridge's aft rail aimed at the sofa (45 degree cones), and the LED strip inside the bulwark 6 cm over
//! the teak all round the deck (a warm line facing in and down). They light the deck's faces as lamps do the ground
//! (`FloorModel::lamp_irradiance`: by the inverse square over a Lambert face, each through its cone, no shadows) and
//! their lenses and the strip glow (`glow`), both as lit as the street lamps are at the sun's elevation
//! (`FloorModel::with_lamps_lit`: off by day, on over civil dusk, in the night's unit).
use makepad_draw::*;
use std::sync::OnceLock;

use super::super::mesh_scene::SurfacePoint;
use super::{aft_deck, LAMP, LED};

/// One light in the yacht's frame: where it is, the way it faces (unit), its cone's inner and outer cosines (a
/// lamp with an outer cosine under 0 lights its whole hemisphere by the cosine), and its intensity (per channel,
/// candela-like, in the street lamps' unit: floor::LAMP_INTENSITY is a street lamp's).
#[derive(Clone, Copy, Debug)]
pub struct DeckLamp {
    pub at: Vec3f,
    pub dir: Vec3f,
    pub cos_in: f32,
    pub cos_out: f32,
    pub intensity: Vec3f,
}

/// The warm white of the deck's lights (about 2700 K) and of the LED strip (about 3000 K), linear.
const WARM: Vec3f = Vec3f { x: 1.0, y: 0.78, z: 0.55 };
const STRIP: Vec3f = Vec3f { x: 1.0, y: 0.82, z: 0.62 };
/// A downlight's and a rail spot's intensity on its axis, and the strip's per metre (in the street lamps' unit).
const DOWNLIGHT_I: f32 = 0.45;
const SPOT_I: f32 = 1.0;
const STRIP_I_PER_M: f32 = 0.08;
/// A roof flood's and a roof spot's intensity on its axis: they light the foredeck from 7 to 20 m off. A tenth of a
/// street lamp's (floor::LAMP_INTENSITY, in the same full night's unit) for a flood, a third for a spot: at 6 and 10
/// they put an eighth of the moon's light on the coach roof (aimed 9 degrees down, they reach the deck 3 m under them
/// at a graze) and the white deck, already on the tone curve's shoulder at the night's view, did not change; here the
/// lounge's cushions and teak take four to five times the moon's light, the white roof stays short of the clip.
const ROOF_FLOOD_I: f32 = 15.0;
const ROOF_SPOT_I: f32 = 50.0;
/// The glow of the lenses and the strip seen straight on (radiance in the same unit).
const LENS_GLOW: f32 = 40.0;
const STRIP_GLOW: f32 = 6.0;
/// The near-field term (m^2) that keeps a lamp's light finite right at it.
const NEAR: f32 = 0.02;

/// The rail spots: where each stands on the flybridge's aft rail (the model's frame) and the point it is aimed at
/// (the sofa's middle).
pub const RAIL_SPOTS: [[f32; 3]; 4] = [[-2.0, 7.83, 4.92], [-0.85, 7.94, 4.92], [0.85, 7.94, 4.92], [2.0, 7.83, 4.92]];
pub const SPOT_AIM: [f32; 3] = [0.0, 10.6, 2.3];

pub fn lamps() -> &'static [DeckLamp] {
    static LAMPS: OnceLock<Vec<DeckLamp>> = OnceLock::new();
    LAMPS.get_or_init(|| {
        let deck = aft_deck();
        let mut list = Vec::new();
        for &(p, n, _) in &deck.downlights {
            let n = if n.y < 0.0 { n } else { vec3f(0.0, -1.0, 0.0) };
            list.push(DeckLamp { at: p + n * 0.02, dir: n.normalize(), cos_in: 35f32.to_radians().cos(), cos_out: 55f32.to_radians().cos(), intensity: WARM * DOWNLIGHT_I });
        }
        let aim = super::to_frame(SPOT_AIM);
        for s in RAIL_SPOTS {
            let at = super::to_frame(s);
            list.push(DeckLamp { at, dir: (aim - at).normalize(), cos_in: 15f32.to_radians().cos(), cos_out: 22.5f32.to_radians().cos(), intensity: WARM * SPOT_I });
        }
        // the strip: a light every piece of it, facing in, its share of the strip's intensity
        for &(a, b, inward) in &deck.strip {
            let len = (b - a).length();
            let dir = (inward + vec3f(0.0, -0.6, 0.0)).normalize();
            list.push(DeckLamp { at: (a + b) * 0.5 + inward * 0.01, dir, cos_in: -1.0, cos_out: -1.0, intensity: STRIP * (STRIP_I_PER_M * len) });
        }
        list
    })
}

/// The foredeck's lights (fore.rs): its LED strip at the bulwark's foot all round the bow, a light every piece of it
/// facing in over the teak and a little down, at the aft strip's intensity a metre.
pub fn fore_lamps() -> &'static [DeckLamp] {
    static LAMPS: OnceLock<Vec<DeckLamp>> = OnceLock::new();
    LAMPS.get_or_init(|| {
        super::fore::fore_deck()
            .strip
            .iter()
            .map(|&(a, b, inward)| {
                let len = (b - a).length();
                let dir = (inward + vec3f(0.0, -0.35, 0.0)).normalize();
                DeckLamp { at: (a + b) * 0.5 + inward * 0.01, dir, cos_in: -1.0, cos_out: -1.0, intensity: STRIP * (STRIP_I_PER_M * len) }
            })
            .collect()
    })
}

/// The deck lights' irradiance on a face at `p` facing `n` (both in the yacht's frame), at full night (the caller
/// takes the lights' switching and the map's exposure).
pub fn irradiance(p: Vec3f, n: Vec3f) -> Vec3f {
    irradiance_from(lamps(), p, n, |_| true)
}

/// [`irradiance`] of the foredeck's lights.
pub fn fore_irradiance(p: Vec3f, n: Vec3f) -> Vec3f {
    irradiance_from(fore_lamps(), p, n, |_| true)
}

/// The foredeck's roof lamps (fore.rs `roof_lamps`): the two floods and the two spots on the wheelhouse's brow, warm
/// white as the strip, each through its cone.
pub fn roof_lamps() -> &'static [DeckLamp] {
    static LAMPS: OnceLock<Vec<DeckLamp>> = OnceLock::new();
    LAMPS.get_or_init(|| {
        super::fore::roof_lamps()
            .iter()
            .map(|l| {
                let flood = l.half_deg > 15.0;
                let half = l.half_deg.to_radians();
                DeckLamp { at: l.lens + l.dir * 0.01, dir: l.dir, cos_in: (0.7 * half).cos(), cos_out: half.cos(), intensity: STRIP * if flood { ROOF_FLOOD_I } else { ROOF_SPOT_I } }
            })
            .collect()
    })
}

/// [`irradiance`] of the roof lamps, from those whose lens `seen` says the point sees (`seen(lamp)` is asked only of
/// a lamp that lights it at all): the deck round the lounge stands in the shade of the roof's edges and the pit's walls.
pub fn roof_irradiance(p: Vec3f, n: Vec3f, seen: &dyn Fn(&DeckLamp) -> bool) -> Vec3f {
    irradiance_from(roof_lamps(), p, n, seen)
}

fn irradiance_from(list: &[DeckLamp], p: Vec3f, n: Vec3f, seen: impl Fn(&DeckLamp) -> bool) -> Vec3f {
    let mut e = Vec3f::default();
    for l in list {
        let v = l.at - p;
        let r2 = v.dot(v);
        let inv = 1.0 / r2.max(1.0e-8).sqrt();
        let at_face = n.dot(v) * inv;
        if !(at_face > 0.0) {
            continue;
        }
        let out = -l.dir.dot(v) * inv;
        let cone = if l.cos_out < -0.5 {
            out.max(0.0)
        } else {
            let t = ((out - l.cos_out) / (l.cos_in - l.cos_out)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        if cone > 0.0 && seen(l) {
            e += l.intensity * (cone * at_face / (r2 + NEAR));
        }
    }
    e
}

/// What a face of the deck sends out of itself at full night: the lenses (the downlights', the spots', the rail's
/// lamp) and the strip, lit; nothing else.
pub fn glow(at: &SurfacePoint) -> Vec3f {
    match at.material {
        LAMP => WARM * LENS_GLOW,
        LED => STRIP * STRIP_GLOW,
        _ => Vec3f::default(),
    }
}

/// The lights under the hull (his words, 2026-11-18: "en het dichtbij omringde water wordt ook belicht door de boot";
/// the photographs of yachts at anchor at night: blue pools along the waterline): lamps set in the hull's sides and its
/// transom a little under the waterline, each lighting the water from below in a pool that reaches out from the hull
/// and widens as it goes (the prototype's hull_glow.osl). The hull's plan at the waterline is the deck's wake's (the
/// presets' numbers: its beam at the stern, its length, where its transom stands), in the yacht's frame (x starboard,
/// z along it, the origin on the water under the eye).
pub struct HullGlow {
    /// The transom's middle (x, z), the way aft (unit, x and z) and the way to starboard square to it.
    stern: [f32; 2],
    back: [f32; 2],
    /// The hull's length and its half beam at the stern.
    length: f32,
    half: f32,
    /// Each lamp: where it stands (x, z), the way its pool reaches out (unit), the way along the hull, its spacing
    /// (the pool's width scales with it) and its own strength (the lamps vary a little).
    lamps: Vec<([f32; 2], [f32; 2], [f32; 2], f32, f32)>,
}

/// The pool's e-folding reach out from the hull (metres) and how far it is drawn (where it is under a thousandth).
const GLOW_REACH_M: f32 = 2.5;
const GLOW_CUT_M: f32 = 7.0 * GLOW_REACH_M;
/// The lamps' blue (the photographs' deep blue in the water, Flying Fox and Lipari: not cyan, linear) and the pool's
/// radiance at the hull (in the deck lights' unit: a lens glows at LENS_GLOW), a deep blue under the clip at the
/// night's view so the ripples' Fresnel and refraction (`FloorModel::hull_glow`) still break it.
const GLOW_BLUE: Vec3f = Vec3f { x: 0.015, y: 0.11, z: 1.0 };
const GLOW_PEAK: f32 = 0.06;

impl HullGlow {
    /// The hull's half beam `s` metres forward of the transom: the stern's beam over its after part, rounding in to the
    /// stem over the forward two fifths.
    fn half_at(&self, s: f32) -> f32 {
        let t = ((s - 0.6 * self.length) / (0.4 * self.length)).clamp(0.0, 1.0);
        self.half * (1.0 - t * t).max(0.0).sqrt()
    }

    fn new(fore: bool) -> HullGlow {
        let floor = if fore { super::super::presets::yacht_fore_sea(0) } else { super::super::presets::yacht_sea(0) };
        let w = floor.open_sea.and_then(|sea| sea.wake).expect("the deck's wake");
        let h = w.heading_deg.to_radians();
        let back = [-h.sin(), h.cos()];
        let mut glow = HullGlow { stern: [back[0] * w.stern_m, back[1] * w.stern_m], back, length: w.length_m, half: 0.5 * w.beam_m, lamps: Vec::new() };
        let side = [-back[1], back[0]];
        let at = |s: f32, u: f32| [glow.stern[0] - back[0] * s + side[0] * u, glow.stern[1] - back[1] * s + side[1] * u];
        let strength = |k: u32| 0.8 + 0.4 * ((k.wrapping_mul(2654435761) >> 8) as f32 / (1u32 << 24) as f32);
        let mut lamps = Vec::new();
        // across the transom, facing aft
        let across = if fore { 4 } else { 3 };
        let spread = 0.8 * glow.half;
        for k in 0..across {
            let u = -spread + 2.0 * spread * k as f32 / (across - 1) as f32;
            lamps.push((at(0.0, u), back, side, 2.0 * spread / (across - 1) as f32, strength(k)));
        }
        // along both sides from the stern to nine tenths of the length (the photographs' lamps run on to the bow's
        // flare), facing out
        let spacing = if fore { 4.5 } else { 3.0 };
        let mut s = 0.5 * spacing;
        let mut k = across;
        while s < 0.9 * glow.length {
            let u = glow.half_at(s);
            for sign in [-1.0f32, 1.0] {
                lamps.push((at(s, sign * u), [side[0] * sign, side[1] * sign], back, spacing, strength(k)));
                k += 1;
            }
            s += spacing;
        }
        glow.lamps = lamps;
        glow
    }

    /// Where the point (x, z) of the water lies from the hull: metres forward of the transom and to starboard.
    fn hull_coords(&self, x: f32, z: f32) -> (f32, f32) {
        let (dx, dz) = (x - self.stern[0], z - self.stern[1]);
        (-(dx * self.back[0] + dz * self.back[1]), -dx * self.back[1] + dz * self.back[0])
    }

    /// Whether the pools may reach the point (x, z) of the water: outside the hull's plan, within GLOW_CUT_M of it.
    pub fn reaches(&self, x: f32, z: f32) -> bool {
        let (s, u) = self.hull_coords(x, z);
        let off = (-s).max(s - self.length).max(u.abs() - self.half);
        off < GLOW_CUT_M && !(s > 0.0 && s < self.length && u.abs() < self.half_at(s))
    }

    /// The radiance the lamps' pools send up out of the water at (x, z), before the surface's Fresnel and the lights'
    /// switching (`reaches` said yes).
    pub fn at(&self, x: f32, z: f32) -> Vec3f {
        let mut g = 0.0f32;
        for &(p, out, along, spacing, strength) in &self.lamps {
            let (dx, dz) = (x - p[0], z - p[1]);
            let o = dx * out[0] + dz * out[1];
            if o < -0.3 {
                continue;
            }
            let a = dx * along[0] + dz * along[1];
            let o = o.max(0.0);
            let w = spacing * (0.35 + 0.2 * o / GLOW_REACH_M);
            g += strength * (-o / GLOW_REACH_M - a * a / (2.0 * w * w)).exp();
        }
        GLOW_BLUE * (GLOW_PEAK * g)
    }
}

/// The lights under the hull of the aft deck's yacht or (`fore`) of the foredeck's, made once.
pub fn hull_glow(fore: bool) -> &'static HullGlow {
    static AFT: OnceLock<HullGlow> = OnceLock::new();
    static FORE: OnceLock<HullGlow> = OnceLock::new();
    if fore { FORE.get_or_init(|| HullGlow::new(true)) } else { AFT.get_or_init(|| HullGlow::new(false)) }
}
