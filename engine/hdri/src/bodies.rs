//! Bodies in the sky (plan hdri-space, `SkyParams::bodies`): planets drawn over the stars behind them, each lit by
//! the sun as the one key. A body is a function of the look's direction: the share of the texel it covers, and its
//! light there. The sky composes them far to near (`order`), each over what lies behind it, so a body hides the stars,
//! the band and a farther body behind its night side too, and the discs (the sun, the moon) behind it.
//!
//! **The gas giant** (from the space prototypes' `planets.GasGiant`, the advected-dye recipe):
//! - Geometry: an oblate globe (its style's flattening) at a distance of 1, the ray met in the body's own axes with the
//!   pole axis scaled to a sphere; the unit body point `u` (x, y on the equator, z the pole) is where the face and the
//!   latitude are read, so there is no seam and no pole pinch. The edge is a coverage ramp a texel wide.
//! - Face: the cloud tops' albedo, a passive dye carried back along a flow (12 steps for Jupiter): alternating zonal
//!   jets, the curl of two stream functions (eddies of two sizes) and the storms' vortices, the background flow held out
//!   of each storm so it keeps together. The dye is bands of a warped latitude (a 1D table only for the band's middle:
//!   the flow shears it into filaments, festoons and curls along the band as well as across), mottling and blobs at
//!   the band edges, dark festoons and the storms' own colours; above the style's polar latitude a bluish mottle.
//! - The face is baked into a cube map (six faces, a texel's border on every side so a lookup never clamps at a
//!   face's edge) of levels 1024 down to 16 texels a face, each level's texel the mean of the four point samples of its
//!   children; a level's rows are made as lookups first read them (`LazyGrid`, the nebulas' pattern: on the bake's
//!   own threads, never the UI's), and the flow's smooth part is itself a cube map 256 a face read bilinearly by the
//!   steps. A lookup reads the two levels round its footprint on the body and blends them, and where its footprint is
//!   finer than the finest level a faint fbm adds detail along and across the bands.
//! - Light: Minnaert's law (mu0^k mu^(k-1)), a whitish haze toward the limb, and a thin atmosphere by single
//!   scattering (Rayleigh and a Henyey-Greenstein haze): in-scatter and extinction over the disc, and past the limb a
//!   rim from the tangent ray's column, averaged over the texel's height span, its sun path through the ray's perigee
//!   so the rim reddens and the high air stays lit just past the terminator. The night side is black (stars hidden).
//!
//! **Rings** (the prototypes' `rings.RingedGiant`), a giant's option, in its equator's plane: Saturn's rings as the
//! template (`RING_TEMPLATE`), their ringlets seeded noise over the radius, kept as a table of 8192 samples with running
//! sums, so a lookup takes the mean over its own radial footprint (no ringlet aliases at any size or slant). A look
//! meets the plane once: in front of the globe where it meets it nearer than the globe's surface, else behind it, and
//! covers what lies behind as far as the rings are opaque along the slant. Their light: the icy particles' backscatter
//! and the dust's forward lobe, the face the sun lights (single scattering with Chandrasekhar's H functions for a dense
//! ring) or the light through from the far face (the backlit glow), the globe's shadow across them over the sun's own
//! width, and the day side's light on them. The globe in turn takes the rings' shadow (their optical depth where its
//! sun ray crosses the plane, along the slant, over the sun's width there) and the lit face's light on its side.
//!
//! **A star** (the prototypes' `star.Star`): a disc limb-darkened from its temperature, its colour against the Sun's,
//! spots, a little bloom and its corona (`StarLook`). The first star in the list is the scene's sun, which the sky draws
//! as its sun disc (lib.rs, `Atmosphere::with_star`); a later one is drawn here, as light in the map only.
//!
//! **A black hole** (black_hole.rs) stands among them at its distance: what lies behind it, the deep sky and the
//! farther bodies, is seen along the looks it bends (`SkyBodies::lens`, `Env::through_hole`), its disk and shadow over
//! that, the nearer bodies over all. One hole is drawn, the farthest (the first in the drawing order: by distance, then
//! order, then the list); another draws nothing.
//!
//! Faces are kept by their settings (style, seed, bands, turbulence, storms; the hue turns the albedo as it is read) in
//! a memo the maps share: built once, kept while a map holds them, and FACE_KEEP more besides.

use makepad_draw::*;
use super::black_hole::{BlackHole, Lens};
use super::lazy_grid::LazyGrid;
use super::atmosphere::DISC_LIMB_TERMS;
use super::moon_face::{self, RockyFace};
use super::world_face::WorldFace;
use super::night::{lunar_lambert_share, moon_face as lunar_lambert};
use super::noise::{fbm3, fbm3_slopes, hash01, hash_u32, octaves_for, warp3, worley3_on_shell};
use super::studio::kelvin_to_rgb;
use super::{dir_from_az_el, GasGiantParams, RingParams, SkyBodyParams, GAS_GIANT_STYLE_NAMES};
use std::f32::consts::{FRAC_1_PI, PI, TAU};
use std::sync::{Arc, Mutex};

/// Faces the memo keeps beside those a map still holds.
const FACE_KEEP: usize = 2;
/// The face's cube-map levels, texels a face side, finest first.
const FACE_LEVELS: [usize; 7] = [1024, 512, 256, 128, 64, 32, 16];
/// The flow's smooth part, texels a face side: its finest eddies (28 cycles a radius) about four texels a wave.
const FLOW_SIDE: usize = 256;
/// A level's texel as an arc on the unit body, against 2 / side at a face's middle: a mean over the face.
const FACE_TEXEL_ARC: f32 = 1.6;
/// The levels (finest first) whose texel is its centre's albedo alone; a coarser one's is the mean of four.
const FACE_POINT_LEVELS: usize = 3;
/// How many levels finer than the lookup's footprint the face is read: a level whose texel matches the footprint,
/// read bilinearly and then resampled again by the viewer, blurs the eddies away.
const FACE_LEVEL_BIAS: f32 = 0.75;
/// How far past the outline a body is looked at: its air's rim, as a share of its angular radius.
const RIM_MARGIN: f32 = 0.08;

/// A gas giant style (`GAS_GIANT_STYLE_NAMES`): albedos per channel (linear) of the zones, the belts, the third tone
/// (festoons, blue-grey), the poles and the big storm; the band count, contrast and turbulence; the flow's curl gain,
/// frequency and octaves, its steps and the jets' shear; the polar latitude (degrees), Minnaert's k, the haze's colour
/// and the flattening.
struct Style {
    zone: Vec3f,
    belt: Vec3f,
    alt: Vec3f,
    pole: Vec3f,
    spot: Vec3f,
    bands: f32,
    contrast: f32,
    turb: f32,
    curl: f32,
    curl_f: f32,
    curl_octaves: u32,
    steps: usize,
    shear: f32,
    pole_lat_deg: f32,
    minnaert: f32,
    haze: Vec3f,
    flat: f32,
    /// The big storm's size against Jupiter's.
    spot_size: f32,
}

const STYLES: [Style; 3] = [
    Style {
        zone: vec3f(0.68, 0.60, 0.46),
        belt: vec3f(0.36, 0.22, 0.13),
        alt: vec3f(0.27, 0.29, 0.31),
        pole: vec3f(0.30, 0.31, 0.34),
        spot: vec3f(0.55, 0.25, 0.15),
        bands: 8.0,
        contrast: 1.0,
        turb: 1.0,
        curl: 0.045,
        curl_f: 7.0,
        curl_octaves: 3,
        steps: 12,
        shear: 0.9,
        pole_lat_deg: 58.0,
        minnaert: 0.9,
        haze: vec3f(0.85, 0.9, 1.0),
        flat: 0.065,
        spot_size: 1.0,
    },
    Style {
        zone: vec3f(0.72, 0.58, 0.36),
        belt: vec3f(0.56, 0.42, 0.24),
        alt: vec3f(0.62, 0.55, 0.42),
        pole: vec3f(0.45, 0.47, 0.50),
        spot: vec3f(0.75, 0.70, 0.58),
        bands: 5.0,
        contrast: 0.55,
        turb: 0.45,
        curl: 0.03,
        curl_f: 6.0,
        curl_octaves: 3,
        steps: 10,
        shear: 0.5,
        pole_lat_deg: 70.0,
        minnaert: 0.95,
        haze: vec3f(1.0, 0.92, 0.75),
        flat: 0.098,
        spot_size: 0.6,
    },
    Style {
        zone: vec3f(0.42, 0.62, 0.66),
        belt: vec3f(0.36, 0.55, 0.62),
        alt: vec3f(0.40, 0.58, 0.66),
        pole: vec3f(0.50, 0.66, 0.68),
        spot: vec3f(0.20, 0.30, 0.45),
        bands: 4.0,
        contrast: 0.35,
        turb: 0.25,
        curl: 0.02,
        curl_f: 5.0,
        curl_octaves: 3,
        steps: 8,
        shear: 0.3,
        pole_lat_deg: 62.0,
        minnaert: 0.95,
        haze: vec3f(0.8, 0.95, 1.0),
        flat: 0.02,
        spot_size: 0.6,
    },
];

/// The giant's thin atmosphere: Rayleigh and haze optical depths at the zenith per channel, the haze's asymmetry,
/// the scale height over the radius, and the multiple scattering single scattering leaves out (a look factor).
const AIR_TAU_R: Vec3f = vec3f(0.01, 0.02, 0.045);
const AIR_TAU_M: f32 = 0.05;
const AIR_G: f32 = 0.65;
const AIR_H: f32 = 0.0015;
const AIR_BOOST: f32 = 1.6;

/// The bodies of one map, built once per map: the giants' faces fill as the bake reads them.
pub(crate) struct SkyBodies {
    /// Far to near.
    bodies: Vec<Body>,
    /// The sun's direction (the map's own frame), its light above any air, per channel, and its angular radius (the
    /// penumbra of the shadows a giant and its rings cast on each other).
    sun: Vec3f,
    light: Vec3f,
    sun_radius: f32,
    /// The black hole and where it stands among the bodies: those before it are farther, seen through it.
    hole: Option<(usize, BlackHole)>,
}

struct Body {
    centre: Vec3f,
    /// The cosine of the angle within which it (its air's rim, its rings, a star's halo) can show.
    cos_reach: f32,
    /// Where it stands from the viewer (its centre times its distance) and its radius there: the shadows it casts on
    /// the moons and worlds and the light it sends them.
    at: Vec3f,
    size: f32,
    kind: Kind,
}

enum Kind {
    Giant(Box<Giant>),
    /// A star that is not the scene's sun (the first star is, `Env`): light in the map only, its bloom times the share
    /// of its disc the nearer bodies leave.
    Star(Box<StarLook>, f32),
    Moon(Box<Moon>),
    World(Box<World>),
}

struct Giant {
    /// The body's own axes: two on its equator, then its pole.
    axes: [Vec3f; 3],
    /// Its equatorial radius at a distance of 1 (the sine of its angular radius).
    radius: f32,
    /// The pole axis' scale that makes the oblate globe a sphere, 1 / (1 - flattening).
    sz: f32,
    /// The viewer in the body's scaled axes.
    eye: Vec3f,
    face: Arc<GiantFace>,
    style: usize,
    /// The palette's hue turn, as a matrix's rows (None: no turn).
    hue: Option<[Vec3f; 3]>,
    /// The face's turbulence (the style's times the setting): the fine detail's strength.
    turb: f32,
    seed: u32,
    air: Air,
    rings: Option<Rings>,
    /// The cosine of the angle from its centre within which its globe and its air's rim can show (its rings may reach
    /// far wider).
    cos_globe: f32,
}

impl SkyBodies {
    /// The bodies of `list` (as clamp() holds it) but the first star (the scene's sun, which the sky draws as its
    /// disc), lit from `sun` (unit, the map's own frame) by `light` per channel above any air, the sun `sun_radius`
    /// radians in angular radius; None when none is left. The face levels a bake `width` wide reads over most of each
    /// disc are made now, their rows of the side seen spread by `run` (`pool.fan_out` inside the bake's job, never on
    /// the UI thread): made as the bake read them, a level's rows kept every bake thread waiting on the one that made
    /// each. A row `run` skips (an overtaken job) is made on its first read instead, the same bits.
    pub(crate) fn new(list: &[SkyBodyParams], sun: Vec3f, light: Vec3f, sun_radius: f32, width: usize, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<SkyBodies> {
        let key = list.iter().position(|b| b.is_star());
        // (far to near: by distance where any body has one, so a body drawn over another is the nearer one its shadows
        // and its light reckon with; then by order, ties keeping the list's order)
        let placed = list.iter().enumerate().any(|(i, b)| Some(i) != key && b.distance.is_some());
        let mut order: Vec<(f32, f32, usize)> = list
            .iter()
            .enumerate()
            .filter(|&(i, _)| Some(i) != key)
            .map(|(i, b)| (if placed { -b.distance.unwrap_or(1.0) } else { 0.0 }, b.order, i))
            .collect();
        if order.is_empty() {
            return None;
        }
        let by = |x: f32, y: f32| x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
        order.sort_by(|a, b| by(a.0, b.0).then(by(a.1, b.1)).then(a.2.cmp(&b.2)));
        // (the first black hole in the far-to-near order stands where that order puts it; another is not drawn)
        let mut hole = None;
        let mut bodies: Vec<Body> = Vec::new();
        for (_, _, i) in order {
            if list[i].is_black_hole() {
                if hole.is_none() {
                    hole = Some((bodies.len(), BlackHole::new(&list[i])));
                }
            } else {
                bodies.push(Body::new(&list[i], sun));
            }
        }
        // A star's bloom is its disc's: it goes with the share of the disc the nearer bodies hide.
        for i in 0..bodies.len() {
            if let Kind::Star(look, _) = &bodies[i].kind {
                let shown = look.shown_past(&|d| bodies[i + 1..].iter().fold(1.0, |t, b| t * (1.0 - b.cover(d, 0.0))));
                if let Kind::Star(_, s) = &mut bodies[i].kind {
                    *s = shown;
                }
            }
        }
        // The light each moon takes from the other bodies' lit faces (their planetshine), from where they stand.
        let shine: Vec<Vec<(Vec3f, Vec3f)>> = (0..bodies.len())
            .map(|i| match &bodies[i].kind {
                Kind::Moon(_) | Kind::World(_) => bodies.iter().enumerate().filter(|&(j, _)| j != i).filter_map(|(_, b)| b.shine_on(bodies[i].at, sun, light)).collect(),
                _ => Vec::new(),
            })
            .collect();
        for (body, shine) in bodies.iter_mut().zip(shine) {
            match &mut body.kind {
                Kind::Moon(moon) => moon.shine = shine,
                Kind::World(world) => world.shine = shine,
                _ => {}
            }
        }
        let texel = TAU / width.max(2) as f32;
        let mut rows: Vec<(&Giant, usize, usize, usize)> = Vec::new();
        for body in &bodies {
            let Kind::Giant(giant) = &body.kind else { continue };
            // the footprint at the disc's middle (the near surface 1 - r away), and the two levels it reads
            let footprint = texel * (1.0 - giant.radius) / giant.radius;
            let level = giant.face.level_of(footprint);
            let toward = giant.local(body.centre * -1.0);
            for i in [level.floor() as usize, (level.floor() as usize + 1).min(FACE_LEVELS.len() - 1)] {
                if rows.iter().any(|&(g, l, _, _)| std::ptr::eq(g.face.as_ref(), giant.face.as_ref()) && l == i) {
                    continue;
                }
                let cube = &giant.face.levels[i];
                for f in 0..6 {
                    for y in 0..cube.side + 2 {
                        if cube.row_faces(f, y, toward) {
                            rows.push((giant, i, f, y));
                        }
                    }
                }
            }
        }
        if !rows.is_empty() {
            run(rows.len(), &|j| {
                let (giant, i, f, y) = rows[j];
                giant.face.fill_row(i, f, y);
            });
        }
        if let Some((_, hole)) = &hole {
            hole.prefill(run);
        }
        Some(SkyBodies { bodies, sun, light, sun_radius, hole })
    }

    /// The bodies along `d` (the map's own frame) for a lookup `texel` wide (radians; 0 exact), their outlines'
    /// coverage ramps `edge` wide (the texel, or a refinement's sub-sample over a bright disc behind them): their light
    /// as seen (above any air) and the share of what lies behind them that shows through.
    pub(crate) fn at(&self, d: Vec3f, texel: f32, edge: f32) -> (Vec3f, f32) {
        self.at_range(d, texel, edge, 0..self.bodies.len())
    }

    /// [`Self::at`] over the bodies `range` of the far-to-near list alone (those behind a black hole, or before it).
    pub(crate) fn at_range(&self, d: Vec3f, texel: f32, edge: f32, range: std::ops::Range<usize>) -> (Vec3f, f32) {
        let (mut c, mut through) = (Vec3f::default(), 1.0f32);
        let start = range.start;
        for (i, body) in self.bodies[range].iter().enumerate() {
            let i = start + i;
            // (cos(x + 2 texel) >= cos x - 2 texel: a cull a little wide, never too narrow)
            if !(d.dot(body.centre) > body.cos_reach - 2.0 * texel) {
                continue;
            }
            let (rgb, cover) = match &body.kind {
                Kind::Giant(giant) => giant.shade(body.centre, d, texel, edge, self),
                Kind::Star(look, shown) => (look.disc(d, edge) + look.halo(d, texel, look.peak, *shown), look.cover(d, edge)),
                Kind::Moon(moon) => moon.shade(i, body, d, texel, edge, self),
                Kind::World(world) => world.shade(i, body, d, texel, edge, self),
            };
            if cover > 0.0 {
                c = c * (1.0 - cover) + rgb;
                through *= 1.0 - cover;
            } else {
                c += rgb;
            }
        }
        (c, through)
    }

    /// The black hole along `d` for a lookup `texel` wide: how many of the far-to-near bodies lie behind it and what the
    /// look through it sees (`BlackHole::lens`); None without one or outside its reach (one cone test).
    pub(crate) fn lens(&self, d: Vec3f, texel: f32) -> Option<(usize, Lens)> {
        let (at, hole) = self.hole.as_ref()?;
        hole.lens(d, texel).map(|lens| (*at, lens))
    }

    /// How many bodies the far-to-near list holds.
    pub(crate) fn count(&self) -> usize {
        self.bodies.len()
    }

    /// The share of what lies behind the bodies that shows through them along `d`, exactly (no texel): what the sun's
    /// disc passes where a body stands in front of it (`DiscCovers`). A black hole is not counted: the key does not see
    /// it (keep the sun out of its reach).
    pub(crate) fn through(&self, d: Vec3f) -> f32 {
        self.bodies.iter().filter(|b| !(d.dot(b.centre) < b.cos_reach)).fold(1.0, |t, b| t * (1.0 - b.cover(d, 0.0)))
    }

    /// The stars drawn as bodies, their centre, angular radius and whether a nearer body hides any of the disc: the bake
    /// refines their texels as the sun's, on a lattice where an outline crosses one.
    pub(crate) fn star_discs(&self) -> impl Iterator<Item = (Vec3f, f32, bool)> + '_ {
        self.bodies.iter().filter_map(|b| match &b.kind {
            Kind::Star(look, shown) => Some((look.centre, look.radius, *shown < 1.0)),
            Kind::Giant(_) | Kind::Moon(_) | Kind::World(_) => None,
        })
    }

    /// The share of the sun the other bodies leave at `p` (from the viewer, the bodies' own units) on body `me`: each
    /// globe the sun's ray from p passes, over the sun's width there, and each ring system's optical depth where it
    /// crosses their plane; `footprint` the lookup's width there.
    fn sun_past(&self, me: usize, p: Vec3f, footprint: f32) -> f32 {
        let mut pass = 1.0f32;
        for (j, b) in self.bodies.iter().enumerate() {
            if j == me || matches!(b.kind, Kind::Star(..)) {
                continue;
            }
            let v = b.at - p;
            let s = v.dot(self.sun);
            if s > 0.0 {
                let m = (v - self.sun * s).length();
                let pen = s * self.sun_radius + footprint;
                pass *= smoothstep(b.size - pen, b.size + pen, m);
            }
            if let Kind::Giant(giant) = &b.kind {
                if let Some(rings) = &giant.rings {
                    let k = b.at.length().max(1.0e-9);
                    pass *= rings.shadow_on(giant, b.centre, p / k, self.sun, self.sun_radius, footprint / k);
                }
            }
        }
        pass
    }
}

impl Body {
    fn new(p: &SkyBodyParams, sun: Vec3f) -> Body {
        let centre = dir_from_az_el(p.azimuth_deg, p.elevation_deg).normalize();
        let angle = (0.5 * p.size_deg).to_radians().min(0.5 * PI - 1.0e-3);
        let (at, size) = (centre * p.distance(), p.distance() * angle.sin());
        if p.is_star() {
            let look = StarLook::new(p, None);
            let cos_reach = look.reach().min(PI).cos();
            return Body { centre, cos_reach, at, size, kind: Kind::Star(Box::new(look), 1.0) };
        }
        if p.kind == "rocky moon" {
            let moon = Moon::new(p, centre, sun);
            return Body { centre, cos_reach: (angle + 1.0e-3).min(PI).cos(), at, size, kind: Kind::Moon(Box::new(moon)) };
        }
        if p.kind == "earthlike world" {
            let world = World::new(p, centre);
            let reach = angle * (1.0 + RIM_MARGIN);
            let cos_reach = if reach < PI { reach.cos() } else { -2.0 };
            return Body { centre, cos_reach, at, size, kind: Kind::World(Box::new(world)) };
        }
        let g = p.giant.clone().unwrap_or_default();
        let style = GAS_GIANT_STYLE_NAMES.iter().position(|s| *s == g.style).unwrap_or(0);
        let st = &STYLES[style];
        let axes = body_axes(centre, p);
        let angle = (0.5 * p.size_deg).to_radians().min(0.5 * PI - 1.0e-3);
        let radius = angle.sin();
        let sz = 1.0 / (1.0 - st.flat);
        let local = |v: Vec3f| vec3f(v.dot(axes[0]), v.dot(axes[1]), v.dot(axes[2]));
        let o = local(centre * -1.0);
        let eye = vec3f(o.x, o.y, o.z * sz);
        let seed = hash_u32(p.seed ^ 0x4749_414e);
        let hue = (g.hue_deg != 0.0).then(|| hue_turn(g.hue_deg));
        let face = face_for(FaceKey { style, seed, bands: g.bands.to_bits(), turbulence: g.turbulence.to_bits(), storms: g.storms.to_bits() }, &g);
        let air = Air::new(AIR_TAU_R, Vec3f::all(AIR_TAU_M) * st.haze, AIR_G, AIR_H, AIR_BOOST);
        let rings = g.rings.as_ref().filter(|r| r.opacity > 0.0).map(|r| Rings::new(hash_u32(p.seed.wrapping_add(500) ^ 0x5249_4e47), r));
        // The rings reach their outer edge's angle (the whole sky once they reach round the viewer).
        let globe = angle * (1.0 + RIM_MARGIN);
        let mut reach = globe;
        if let Some(rings) = &rings {
            let outer = rings.r1 * radius;
            reach = if outer < 0.999 { reach.max(outer.asin() * 1.02) } else { PI };
        }
        let cos_reach = if reach < PI { reach.cos() } else { -2.0 };
        let cos_globe = if globe < PI { globe.cos() } else { -2.0 };
        let giant = Giant { axes, radius, sz, eye, face, style, hue, turb: st.turb * g.turbulence, seed, air, rings, cos_globe };
        Body { centre, cos_reach, at, size, kind: Kind::Giant(Box::new(giant)) }
    }

    /// The light this body's lit face sends to a point at `to` (from the viewer, the bodies' units) and the direction
    /// it comes from: a Lambert sphere of its mean albedo, (2/3) A E (R / D)^2 times its phase seen from there. None
    /// from a star (a second star is light in the map only) or from inside it.
    fn shine_on(&self, to: Vec3f, sun: Vec3f, light: Vec3f) -> Option<(Vec3f, Vec3f)> {
        let albedo = match &self.kind {
            Kind::Star(..) => return None,
            Kind::Giant(giant) => (STYLES[giant.style].zone + STYLES[giant.style].belt) * 0.5,
            Kind::Moon(moon) => ROCKY_TINT * (0.85 * moon.albedo),
            Kind::World(_) => WORLD_MEAN_ALBEDO,
        };
        let v = self.at - to;
        let dist = v.length();
        if !(dist > self.size * 1.001) {
            return None;
        }
        let w = v / dist;
        let beta = (w * -1.0).dot(sun).clamp(-1.0, 1.0).acos();
        let k = self.size / dist;
        Some((light * albedo * ((2.0 / 3.0) * k * k * lambert_sphere_phase(beta)), w))
    }

    /// The share of the texel along `d` it covers, its outline's ramp `edge` wide (0 exact): a giant's globe and its
    /// rings' opacity, a star's disc. (Its air's rim and a star's halo left out.)
    fn cover(&self, d: Vec3f, edge: f32) -> f32 {
        match &self.kind {
            Kind::Giant(giant) => giant.cover(self.centre, d, edge),
            Kind::Star(look, _) => look.cover(d, edge),
            Kind::Moon(moon) => globe_hit(&moon.axes, moon.radius, 1.0, moon.eye, d, edge).cover,
            Kind::World(world) => globe_hit(&world.axes, world.radius, 1.0, world.eye, d, edge).cover,
        }
    }
}

/// A body's own axes, from its centre and its pole: two on its equator (the first toward the viewer, turned by the
/// spin), then its pole. A pole toward the viewer takes up as its reference.
fn body_axes(centre: Vec3f, p: &SkyBodyParams) -> [Vec3f; 3] {
    let pole = dir_from_az_el(p.pole_azimuth_deg, p.pole_elevation_deg).normalize();
    let toward = centre * -1.0;
    let reference = if pole.dot(toward).abs() > 0.99 { vec3f(0.0, 1.0, 0.0) } else { toward };
    let reference = if pole.dot(reference).abs() > 0.99 { vec3f(1.0, 0.0, 0.0) } else { reference };
    let e1 = (reference - pole * pole.dot(reference)).normalize();
    let e2 = Vec3f::cross(pole, e1);
    let (s, c) = p.spin_deg.to_radians().sin_cos();
    [e1 * c + e2 * s, e2 * c - e1 * s, pole]
}

/// What the globe along a look is: the share of the texel it covers, the ray's distance to its surface (to the
/// point nearest its outline where it misses), the unit body point and the normal there (the map's frame).
struct GlobeHit {
    cover: f32,
    t: f32,
    /// The ray's closest approach to the globe's middle, in radii past the surface (its air's rim), and its distance.
    h: f32,
    tc: f32,
    u: Vec3f,
    n: Vec3f,
}

/// A globe along `d`: its own `axes` (two on its equator, then its pole), its equatorial radius `r` at a distance of
/// 1, the pole axis' scale `sz` that makes it a sphere and the viewer `eye` in those scaled axes; its outline's ramp
/// `edge` wide (radians at the body).
fn globe_hit(axes: &[Vec3f; 3], r: f32, sz: f32, eye: Vec3f, d: Vec3f, edge: f32) -> GlobeHit {
    // the ray in the scaled axes, where the globe is a sphere of radius r round the origin
    let l = vec3f(d.dot(axes[0]), d.dot(axes[1]), d.dot(axes[2]));
    let dl = vec3f(l.x, l.y, l.z * sz);
    let a = dl.dot(dl);
    let b = eye.dot(dl);
    let cc = eye.dot(eye) - r * r;
    let tc = (-b / a).max(1.0e-9);
    let close = eye + dl * tc;
    let m = close.length();
    let disc = b * b - a * cc;
    let hit = disc >= 0.0;
    let t = if hit { (-b - disc.max(0.0).sqrt()) / a } else { tc };
    // outside the outline (its ramp) the limb point is shaded
    let ps = if hit { eye + dl * t } else { close * (r / m.max(1.0e-12)) };
    let u = (ps / r).normalize();
    let q = vec3f(u.x, u.y, u.z * sz).normalize();
    let n = axes[0] * q.x + axes[1] * q.y + axes[2] * q.z;
    let cover = ((r - m) / (tc * edge).max(1.0e-12) + 0.5).clamp(0.0, 1.0);
    GlobeHit { cover, t, h: (m / r - 1.0).max(0.0), tc, u, n }
}

impl Giant {
    fn local(&self, v: Vec3f) -> Vec3f {
        vec3f(v.dot(self.axes[0]), v.dot(self.axes[1]), v.dot(self.axes[2]))
    }

    /// The globe along `d`, its outline's ramp `edge` wide (radians at the body).
    fn hit(&self, d: Vec3f, edge: f32) -> GlobeHit {
        globe_hit(&self.axes, self.radius, self.sz, self.eye, d, edge)
    }

    /// The share of the texel along `d` the globe and its rings cover, the outlines' ramps `edge` wide.
    fn cover(&self, centre: Vec3f, d: Vec3f, edge: f32) -> f32 {
        let globe = self.hit(d, edge).cover;
        let ring = self.rings.as_ref().and_then(|rings| rings.crossing(self, centre, d, edge)).map_or(0.0, |x| rings_opacity(self, &x, edge));
        1.0 - (1.0 - globe) * (1.0 - ring)
    }

    /// The giant along `d`: its light (over the disc, its air's rim past the limb, its rings in front of it or behind
    /// it) and the share of the texel it covers (the disc's ramp `edge` wide, the rim's and the rings' opacity).
    fn shade(&self, centre: Vec3f, d: Vec3f, texel: f32, edge: f32, sky: &SkyBodies) -> (Vec3f, f32) {
        // Past the globe and its rim (the rings of a large giant reach round much of the sky) only the rings can show:
        // one plane crossing, not the globe's hit and its air.
        // (cos(x + 2 texel) >= cos x - 2 texel: a cull a little wide, never too narrow)
        if !(d.dot(centre) > self.cos_globe - 2.0 * texel) {
            return match self.rings.as_ref().and_then(|rings| rings.crossing(self, centre, d, edge).map(|x| (rings, x))) {
                Some((rings, x)) => rings.shade(self, centre, d, &x, edge, sky),
                None => (Vec3f::default(), 0.0),
            };
        }
        let (sun, light) = (sky.sun, sky.light);
        let st = &STYLES[self.style];
        let g = self.hit(d, edge);
        let mu = (-g.n.dot(d)).clamp(0.0, 1.0);
        let mu0 = g.n.dot(sun);
        let cos_t = d.dot(sun);
        let mut rgb = Vec3f::default();
        if g.cover > 0.0 {
            // the lookup's footprint on the body (in radii) at the surface's own distance, the foreshortened axis taken
            // as the mean of the two (the prefill in `SkyBodies::new` reads the same at the disc's middle)
            let footprint = texel * g.t / self.radius / mu.max(0.05).sqrt();
            let albedo = self.albedo(g.u, footprint);
            let k = st.minnaert;
            let mus = mu.max(0.04);
            let lit = if mu0 > 0.0 { mu0.powf(k) * mus.powf(k - 1.0) } else { 0.0 };
            // the limb's thin whitish haze over the bands
            let haze = 0.25 * (1.0 - mus).powi(4);
            // the rings' shadow on the cloud tops: the sun's light through them where its ray crosses them
            let pass = self.rings.as_ref().map_or(1.0, |rings| rings.shadow_on(self, centre, d * g.t, sun, sky.sun_radius, texel * g.t));
            let lit = light * (FRAC_1_PI * lit * pass);
            let mut c = albedo * lit * (1.0 - haze) + st.haze * lit * (0.5 * haze);
            // the rings' light on the side they face (their lit face's mean light, from the pole's side)
            if let Some(rings) = &self.rings {
                let sp = sun.dot(self.axes[2]);
                let toward = self.axes[2] * if sp < 0.0 { -1.0 } else { 1.0 };
                let shine = light * RING_TAN * (0.25 * rings.mean_albedo * sp.abs() * FRAC_1_PI);
                c += albedo * shine * g.n.dot(toward).max(0.0);
            }
            let (scattered, through) = self.air.over_disc(mu, mu0, cos_t, light);
            c = c * through + scattered;
            rgb = c * g.cover;
        }
        // past the limb, the tangent ray's air
        let tangent = (d * g.tc - centre).normalize();
        let (rim, opacity) = self.air.limb(g.h, tangent.dot(sun), cos_t, g.tc * texel / self.radius, light);
        rgb += rim * (1.0 - g.cover);
        let cover = g.cover + (1.0 - g.cover) * opacity;
        let Some(rings) = &self.rings else {
            return (rgb, cover);
        };
        // The rings: in front of the globe where they cross the look nearer than its surface, else behind it.
        // (their ringlets read over the outline's ramp: a refinement's sub-sample over a bright disc behind them reads
        // its own)
        let Some(x) = rings.crossing(self, centre, d, edge) else {
            return (rgb, cover);
        };
        let (ring, opacity) = rings.shade(self, centre, d, &x, edge, sky);
        let front = g.cover <= 0.0 || x.t < g.t;
        if front {
            (ring + rgb * (1.0 - opacity), opacity + (1.0 - opacity) * cover)
        } else {
            (rgb + ring * (1.0 - cover), cover + (1.0 - cover) * opacity)
        }
    }

    /// The cloud tops' albedo at body point `u` for a lookup `footprint` radii wide on the body.
    fn albedo(&self, u: Vec3f, footprint: f32) -> Vec3f {
        let mut c = self.face.sample(u, footprint);
        // detail finer than the finest level: a faint fbm, longer along the bands than across, faded in as the lookup
        // passes the level's texel
        let finest = FACE_TEXEL_ARC / FACE_LEVELS[0] as f32;
        if footprint < finest && self.turb > 0.0 {
            let fade = 1.0 - smoothstep(0.5 * finest, finest, footprint);
            let f = 0.5 / finest;
            let octaves = octaves_for(2.0 * finest, footprint, 6.0).floor() as u32;
            let fine = fbm3(u.x * f, u.y * f, u.z * 3.0 * f, octaves, self.seed.wrapping_add(41)) - 0.5;
            c *= 1.0 + 0.25 * self.turb * fade * fine;
        }
        if let Some(rows) = &self.hue {
            c = vec3f(rows[0].dot(c), rows[1].dot(c), rows[2].dot(c));
        }
        vec3f(c.x.clamp(0.0, 1.0), c.y.clamp(0.0, 1.0), c.z.clamp(0.0, 1.0))
    }
}

// ---- the rocky moon ----

/// The rocky moons' colour: the night moon's (a little redder than sunlight), its luminance about 1.
const ROCKY_TINT: Vec3f = vec3f(1.05, 1.0, 0.92);

/// A rocky airless moon (the prototypes' `moon.RockyMoon`, on moon_face.rs's recipe): a sphere whose face is the
/// Moon's recipe on a seeded layout (`RockyFace`), worked out at each lookup over its footprint on the body, so its
/// detail follows the size it has in the map. No air: a hard terminator, the relief's bent normal lighting the slopes
/// along it, each crater's own shadow across its floor and past its rim, and the peaks and rims that stand above the
/// horizon's dip still lit past it. Its light the lunar-Lambert mix of night.rs's moon fitted to its phase; the night
/// side black but for the light the other bodies' lit faces send it, and the shadows of the bodies between it and the
/// sun across it.
struct Moon {
    axes: [Vec3f; 3],
    radius: f32,
    eye: Vec3f,
    face: RockyFace,
    /// The highlands' albedo.
    albedo: f32,
    /// The face's Lommel-Seeliger share at its phase (night.rs's fit to Hapke's law).
    ls: f32,
    /// The light the other bodies' lit faces send it, per channel, and the direction it comes from (`SkyBodies::new`).
    shine: Vec<(Vec3f, Vec3f)>,
}

impl Moon {
    fn new(p: &SkyBodyParams, centre: Vec3f, sun: Vec3f) -> Moon {
        let r = p.rocky.clone().unwrap_or_default();
        let axes = body_axes(centre, p);
        let radius = (0.5 * p.size_deg).to_radians().min(0.5 * PI - 1.0e-3).sin();
        let o = centre * -1.0;
        let eye = vec3f(o.dot(axes[0]), o.dot(axes[1]), o.dot(axes[2]));
        // its maria crowd round its first axis, toward the viewer at spin 0 (a tidally locked moon's near side)
        let face = RockyFace::new(hash_u32(p.seed ^ 0x524f_434b), [1.0, 0.0, 0.0], r.maria, r.craters, r.rays);
        // its phase: the angle at the moon between the sun and the viewer
        let phase = sun.dot(o).clamp(-1.0, 1.0).acos().to_degrees();
        Moon { axes, radius, eye, face, albedo: r.albedo, ls: lunar_lambert_share(phase.min(165.0)), shine: Vec::new() }
    }

    fn local(&self, v: Vec3f) -> Vec3f {
        vec3f(v.dot(self.axes[0]), v.dot(self.axes[1]), v.dot(self.axes[2]))
    }

    /// The moon along `d`: its light and the share of the texel it covers (`body` is its place, `me` its index among
    /// the sky's bodies, for the shadows the others cast on it).
    fn shade(&self, me: usize, body: &Body, d: Vec3f, texel: f32, edge: f32, sky: &SkyBodies) -> (Vec3f, f32) {
        let g = globe_hit(&self.axes, self.radius, 1.0, self.eye, d, edge);
        if !(g.cover > 0.0) {
            return (Vec3f::default(), 0.0);
        }
        let mu = (-g.n.dot(d)).clamp(0.0, 1.0);
        // the lookup's footprint on the body (in radii) at the surface's own distance (as a giant's)
        let footprint = texel * g.t / self.radius / mu.max(0.05).sqrt();
        let (sun, view, p) = (self.local(sky.sun), self.local(d * -1.0), g.u);
        let s = self.face.at([p.x, p.y, p.z], footprint, Some([sun.x, sun.y, sun.z]), sky.sun_radius);
        let slope = vec3f(s.slope[0], s.slope[1], s.slope[2]);
        let n = (p - slope).normalize();
        let (cos_i, cos_e) = (p.dot(sun), p.dot(view).max(0.0));
        let (bent, bent_e) = (n.dot(sun), n.dot(view));
        // The bent facet counts by its share of its texel's apparent area (night.rs's face_light): a slope turned to
        // the limb is foreshortened, and one turned from the viewer is hidden behind the surface round it.
        let facet = (bent_e / (n.dot(p) * cos_e).max(1.0e-6)).clamp(0.0, 1.0);
        let relief = lunar_lambert(self.ls, bent, bent_e.max(0.0));
        let lit = if cos_i > 0.0 {
            // over the footprint from the terminator the light passes from the smooth sphere's law to the relief's, so
            // the terminator does not alias and a crescent a few texels wide keeps its light
            let smooth = lunar_lambert(self.ls, cos_i, cos_e);
            smooth + (relief - smooth) * smoothstep(0.0, footprint.max(1.0e-4), cos_i) * facet
        } else {
            // past the terminator only what stands above the horizon's dip, cos² i / 2, catches the sun; its edge over
            // what the relief's height spans in the footprint
            let w = (0.5 * slope.length() * footprint).max(2.0e-5);
            relief * facet * smoothstep(0.0, 2.0 * w, s.height - 0.5 * cos_i * cos_i) * smoothstep(-0.06, 0.0, cos_i)
        };
        let a = moon_face::albedo_rgb([s.albedo, s.albedo * s.color, 0.0, 0.0]);
        let albedo = ROCKY_TINT * vec3f(a[0], a[1], a[2]) * self.albedo;
        let mut c = Vec3f::default();
        if lit > 0.0 {
            let dist = body.at.length();
            let pass = sky.sun_past(me, d * (g.t * dist), texel * g.t * dist);
            c = albedo * sky.light * (FRAC_1_PI * lit * s.shade * pass);
        }
        for &(e, w) in &self.shine {
            c += albedo * e * (FRAC_1_PI * g.n.dot(w).max(0.0));
        }
        (c * g.cover, g.cover)
    }
}

// ---- the earthlike world ----

/// An earthlike world's thin air (the prototypes' `earth.EarthWorld`): Earth's Rayleigh and haze optical depths at
/// the zenith, the haze's asymmetry and Earth's scale height over its radius (times the world's `air`); the rim's
/// look factor over the disc's (single scattering leaves out the rim's multiple scattering).
const WORLD_TAU_R: Vec3f = vec3f(0.036, 0.097, 0.236);
const WORLD_TAU_M: f32 = 0.03;
const WORLD_G: f32 = 0.75;
const WORLD_H: f32 = 0.00126;
const WORLD_RIM_BOOST: f32 = 1.8;
/// The clouds' albedo, and the world's mean albedo as another body's light on it.
const WORLD_CLOUD: f32 = 0.75;
const WORLD_MEAN_ALBEDO: Vec3f = vec3f(0.28, 0.30, 0.34);
/// The cloud deck's height over the radius (its shadows near the terminator).
const WORLD_CLOUD_HEIGHT: f32 = 0.0016;

/// An earthlike world: a sphere whose ground and clouds (`WorldFace`) are worked out at each lookup over its footprint
/// on the body. Its ground by Lambert's law under the clouds' shadows, the sun's glint on its open water (Cox and Munk
/// for its wind, widened by the sun's own size), the clouds bright by a law a little flatter than Lambert's, all seen
/// through its thin air (the plane-parallel single scattering over the disc: the blue over the day side, reddening
/// toward the terminator) and past the limb the air's rim, its sun path through the tangent ray's perigee so the high
/// air stays lit a little past the terminator. The night side black but for the light the other bodies send it.
struct World {
    axes: [Vec3f; 3],
    radius: f32,
    eye: Vec3f,
    face: WorldFace,
    /// The glint's slope variance (the wind's, widened by the sun's angular size).
    sig2: f32,
    /// The air over the disc and its rim past the limb (None: an airless world).
    air: Option<(Air, Air)>,
    shine: Vec<(Vec3f, Vec3f)>,
}

impl World {
    fn new(p: &SkyBodyParams, centre: Vec3f) -> World {
        let w = p.world.clone().unwrap_or_default();
        let axes = body_axes(centre, p);
        let radius = (0.5 * p.size_deg).to_radians().min(0.5 * PI - 1.0e-3).sin();
        let o = centre * -1.0;
        let eye = vec3f(o.dot(axes[0]), o.dot(axes[1]), o.dot(axes[2]));
        let face = WorldFace::new(hash_u32(p.seed ^ 0x5752_4c44), w.land, w.clouds, w.ice);
        let air = (w.air > 0.0).then(|| {
            let h = WORLD_H * w.air;
            let tau_m = Vec3f::all(WORLD_TAU_M);
            (Air::new(WORLD_TAU_R, tau_m, WORLD_G, h, 1.0), Air::new(WORLD_TAU_R, tau_m, WORLD_G, h, WORLD_RIM_BOOST))
        });
        World { axes, radius, eye, face, sig2: 0.003 + 0.00512 * w.wind, air, shine: Vec::new() }
    }

    fn local(&self, v: Vec3f) -> Vec3f {
        vec3f(v.dot(self.axes[0]), v.dot(self.axes[1]), v.dot(self.axes[2]))
    }

    /// The world along `d`: its light and the share of the texel it covers (its disc's and its air rim's).
    fn shade(&self, me: usize, body: &Body, d: Vec3f, texel: f32, edge: f32, sky: &SkyBodies) -> (Vec3f, f32) {
        let (sun, light) = (sky.sun, sky.light);
        let g = globe_hit(&self.axes, self.radius, 1.0, self.eye, d, edge);
        let mu = (-g.n.dot(d)).clamp(0.0, 1.0);
        let mu0 = g.n.dot(sun);
        let cos_t = d.dot(sun);
        let mut rgb = Vec3f::default();
        if g.cover > 0.0 {
            let footprint = texel * g.t / self.radius / mu.max(0.05).sqrt();
            let u = g.u;
            let ground = self.face.ground(u, footprint);
            // (the clouds' sharp edges are read over the footprint's long axis, foreshortened toward the limb, so they
            // never step there)
            let cloud = self.face.clouds(u, texel * g.t / self.radius / mu.max(0.02), false);
            let lit = mu0.max(0.0);
            let mut c = Vec3f::default();
            // (the clouds' own share of it: their tops stand above half the air)
            let mut cloud_light = Vec3f::default();
            if mu0 > -0.02 {
                // the clouds' shadows on the ground: the deck read again toward the sun, where it falls beside its cloud
                // (only near the terminator does it fall far enough to show)
                let shade = if mu0 < 0.3 {
                    let sl = self.local(sun);
                    let tangent = sl - u * u.dot(sl);
                    let off = tangent * (WORLD_CLOUD_HEIGHT / mu0.max(0.02));
                    1.0 - 0.85 * self.face.clouds((u + off).normalize(), footprint, true) * smoothstep(0.0, 0.05, mu0)
                } else {
                    1.0
                };
                let dist = body.at.length();
                let pass = sky.sun_past(me, d * (g.t * dist), texel * g.t * dist);
                let mut lg = ground.albedo * light * (FRAC_1_PI * lit * shade);
                // the sun's glint on open water (Cox and Munk; Schlick's Fresnel from 0.02)
                if ground.water > 0.0 && mu0 > 0.0 {
                    let v = d * -1.0;
                    let hv = (sun + v).normalize();
                    let ch = g.n.dot(hv).clamp(1.0e-3, 1.0);
                    let t2 = (1.0 - ch * ch) / (ch * ch);
                    let sig2 = self.sig2 + 0.5 * sky.sun_radius * sky.sun_radius;
                    let dd = (-t2 / sig2).exp() / (PI * sig2 * ch.powi(4));
                    let f = 0.02 + 0.98 * (1.0 - hv.dot(v).clamp(0.0, 1.0)).powi(5);
                    lg += light * (f * dd / (4.0 * mu.max(0.02)) * ground.water * shade);
                }
                let lc = light * (WORLD_CLOUD * FRAC_1_PI * lit.powf(0.9));
                c = (lg * (1.0 - cloud) + lc * cloud) * pass;
                cloud_light = lc * (cloud * pass);
            }
            let albedo = ground.albedo * (1.0 - cloud) + Vec3f::all(WORLD_CLOUD) * cloud;
            for &(e, w) in &self.shine {
                c += albedo * e * (FRAC_1_PI * g.n.dot(w).max(0.0));
            }
            if let Some((disc, _)) = &self.air {
                let (scattered, through) = disc.over_disc(mu, mu0, cos_t, light);
                let half = vec3f(through.x.sqrt(), through.y.sqrt(), through.z.sqrt());
                c = (c - cloud_light) * through + cloud_light * half + scattered;
            }
            rgb = c * g.cover;
        }
        let mut cover = g.cover;
        if let Some((_, rim)) = &self.air {
            let tangent = (d * g.tc - body.centre).normalize();
            let (light_rim, opacity) = rim.limb(g.h, tangent.dot(sun), cos_t, g.tc * texel / self.radius, light);
            rgb += light_rim * (1.0 - g.cover);
            cover = g.cover + (1.0 - g.cover) * opacity;
        }
        (rgb, cover)
    }
}

// ---- the rings ----

/// Saturn's rings in planet radii (NSSDC), the template: where each runs from and to, its optical depth's low and
/// high (the ringlets between), its particles' albedo, whether it is grey (the C ring, the divisions, the dust) or
/// tan, and the dust's share of its light.
const RING_TEMPLATE: [(f32, f32, f32, f32, f32, bool, f32); 7] = [
    // D: faint dust
    (1.110, 1.236, 0.002, 0.004, 0.30, true, 1.0),
    // C: grey, plateaus and ringlets
    (1.239, 1.526, 0.05, 0.30, 0.35, true, 0.25),
    // B: the bright, dense one
    (1.526, 1.950, 0.6, 2.5, 0.85, false, 0.0),
    // the Cassini Division: faint ringlets
    (1.950, 2.030, 0.02, 0.12, 0.45, true, 0.3),
    // A (the Encke and Keeler gaps are cut below)
    (2.030, 2.270, 0.4, 0.9, 0.75, false, 0.05),
    // F: narrow, dusty
    (2.315, 2.325, 0.15, 0.15, 0.6, false, 0.8),
    // G: dust
    (2.75, 2.87, 0.0008, 0.0008, 0.5, true, 1.0),
];
/// The Encke and Keeler gaps: their middle and half width (radii).
const RING_GAPS: [(f32, f32); 2] = [(2.214, 0.0045), (2.265, 0.0006)];
const RING_TAN: Vec3f = vec3f(1.0, 0.84, 0.64);
const RING_GREY: Vec3f = vec3f(0.86, 0.84, 0.80);
/// The table's samples over the rings' span, and the span (radii, times the scale).
const RING_SAMPLES: usize = 8192;
const RING_SPAN: (f32, f32) = (1.10, 2.90);

/// A giant's rings in its equator's plane: their optical depth, albedo, dust share and colour over the radius in a
/// table made once, with its running sums so a lookup takes their mean over its own radial footprint (a box filter of
/// any width, so no ringlet aliases at any size).
struct Rings {
    r0: f32,
    r1: f32,
    dr: f32,
    /// Running sums from the span's start: tau, the albedo where there is ring, the dust share, the colour (f64: a
    /// lookup one sample wide takes the difference of two sums in the thousands).
    sums: Vec<[f64; 6]>,
    /// The rings' mean albedo over their light (what lights the globe's side they face).
    mean_albedo: f32,
}

/// Where a look crosses the rings' plane: its distance, the radius there (in the globe's radii), the cosine of the
/// look against the plane's normal, and the crossing point (the map's frame, from the viewer).
struct RingCrossing {
    t: f32,
    r: f32,
    mu: f32,
    x: Vec3f,
}

impl Rings {
    fn new(seed: u32, p: &RingParams) -> Rings {
        let (r0, r1) = (RING_SPAN.0 * p.scale, RING_SPAN.1 * p.scale);
        let n = RING_SAMPLES;
        let mut sums = Vec::with_capacity(n + 1);
        sums.push([0.0f64; 6]);
        let (mut acc, mut lit, mut weight) = ([0.0f64; 6], 0.0f64, 0.0f64);
        for i in 0..n {
            let rr = i as f32 / (n - 1) as f32;
            let r = r0 + (r1 - r0) * rr;
            // ringlets: noise over the radius at three scales
            let n1 = fbm3(rr * 40.0, 0.31, 0.77, 3, seed.wrapping_add(1));
            let n2 = fbm3(rr * 400.0, 1.31, 2.77, 3, seed.wrapping_add(2));
            let n3 = fbm3(rr * 2500.0, 2.31, 4.77, 2, seed.wrapping_add(3));
            let (mut tau, mut albedo, mut dust, mut colour) = (0.0f32, 0.3f32, 0.0f32, Vec3f::default());
            for &(a, b, lo, hi, w, grey, du) in &RING_TEMPLATE {
                let (a, b) = (a * p.scale, b * p.scale);
                if !(r >= a && r < b) {
                    continue;
                }
                let x = (0.5 + 1.6 * (n1 * 0.55 + n2 * 0.3 + n3 * 0.25 - 0.55)).clamp(0.0, 1.0);
                // the inner and outer edges: sharp outside, a short ramp inside
                let edge = ((r - a) / 0.004).min((b - r) / 0.002).clamp(0.0, 1.0);
                tau = (lo + (hi - lo) * x) * edge;
                albedo = w * (0.62 + 0.75 * (n1 * 0.7 + n2 * 0.3).clamp(0.0, 1.0)) * (0.85 + 0.15 * (r - a) / (b - a));
                colour = if grey { RING_GREY } else { RING_TAN };
                dust = du;
            }
            for &(c, hw) in &RING_GAPS {
                tau *= smoothstep(hw * 0.6, hw, (r - c * p.scale).abs());
            }
            tau *= p.opacity;
            let kept = 1.0 - (-tau).exp();
            lit += (albedo * kept) as f64;
            weight += kept as f64;
            let has = if tau > 0.0 { albedo } else { 0.0 };
            for (k, v) in [tau, has, dust, colour.x, colour.y, colour.z].into_iter().enumerate() {
                acc[k] += v as f64;
            }
            sums.push(acc);
        }
        let mean_albedo = if weight > 0.0 { (lit / weight) as f32 } else { 0.0 };
        Rings { r0, r1, dr: (r1 - r0) / (n - 1) as f32, sums, mean_albedo }
    }

    /// The running sums at fractional sample `x` (0..=RING_SAMPLES), interpolated.
    fn sum_at(&self, x: f32) -> [f64; 6] {
        let i = (x.floor() as usize).min(RING_SAMPLES - 1);
        let f = (x - i as f32) as f64;
        let (a, b) = (&self.sums[i], &self.sums[i + 1]);
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f)
    }

    /// The mean optical depth, albedo, dust share and colour over radii `r` +- `width` / 2 (radii); a footprint
    /// outside the span reads none.
    fn lookup(&self, r: f32, width: f32) -> (f32, f32, f32, Vec3f) {
        let hw = (0.5 * width).max(0.5 * self.dr);
        if !(r + hw > self.r0 && r - hw < self.r1) {
            return (0.0, 0.0, 0.0, Vec3f::default());
        }
        let n = RING_SAMPLES as f32;
        let a = ((r - hw - self.r0) / self.dr).clamp(0.0, n);
        let b = ((r + hw - self.r0) / self.dr).clamp(0.0, n);
        let span = ((b - a) as f64).max(1.0e-6);
        let (sa, sb) = (self.sum_at(a), self.sum_at(b));
        let m = |k: usize| ((sb[k] - sa[k]) / span) as f32;
        (m(0).max(0.0), m(1).clamp(0.0, 1.0), m(2).clamp(0.0, 1.0), vec3f(m(3), m(4), m(5)))
    }

    /// Where the look `d` crosses the rings' plane in front of the viewer, near enough the rings to be read (a lookup
    /// `texel` wide adds its footprint); None elsewhere.
    fn crossing(&self, g: &Giant, centre: Vec3f, d: Vec3f, texel: f32) -> Option<RingCrossing> {
        let pole = g.axes[2];
        let dp = d.dot(pole);
        let t = centre.dot(pole) / dp;
        if !(t.is_finite() && t > 0.0) {
            return None;
        }
        let x = d * t;
        let r = (x - centre).length() / g.radius;
        let mu = dp.abs();
        let slack = 0.05 + t * texel / (g.radius * mu.max(1.0e-3));
        (r > self.r0 - slack && r < self.r1 + slack).then_some(RingCrossing { t, r, mu, x })
    }

    /// The rings' light where the look crosses them at `x` (lit by the sun from its side or through them from the
    /// other, the globe's shadow across them, the globe's day side's light on them) and their opacity there, for a
    /// lookup `texel` wide.
    fn shade(&self, g: &Giant, centre: Vec3f, d: Vec3f, x: &RingCrossing, texel: f32, sky: &SkyBodies) -> (Vec3f, f32) {
        let (sun, light) = (sky.sun, sky.light);
        let pole = g.axes[2];
        // the lookup's radial footprint on the plane (foreshortened by mu)
        let width = x.t * texel / (g.radius * x.mu.max(1.0e-3));
        let (tau, albedo, dust, colour) = self.lookup(x.r, width.min(0.5));
        let edge = smoothstep(self.r0 - 0.002, self.r0 + 0.002, x.r) * (1.0 - smoothstep(self.r1 - 0.002, self.r1, x.r));
        if !(tau > 0.0) || !(edge > 0.0) {
            return (Vec3f::default(), 0.0);
        }
        let m = x.mu.max(1.0e-4);
        let sp = sun.dot(pole);
        let m0 = sp.abs().max(1.0e-4);
        // particles: icy, backscattering (bright toward opposition); dust: a forward lobe (bright backlit)
        let alpha = sun.dot(d * -1.0).clamp(-1.0, 1.0).acos();
        let ice = (8.0 / 3.0) * lambert_sphere_phase(alpha) * (1.0 + 0.4 * (-alpha / 0.05).exp());
        let forward = henyey_greenstein(0.75, sun.dot(d));
        // The face the viewer sees is lit when the sun stands on the viewer's side of the plane.
        let lit_face = if sp.abs() > 1.0e-6 { (sp > 0.0) == (-centre.dot(pole) > 0.0) } else { true };
        let geo = if lit_face {
            let geo = m0 / (m0 + m) * (1.0 - (-tau * (1.0 / m0 + 1.0 / m)).exp());
            // multiple scattering between a dense ring's particles: Chandrasekhar's H functions (Hapke's
            // (1 + 2x) / (1 + 2x sqrt(1 - w))), weighted by the ring's opacity
            let sq = (1.0 - albedo).max(0.0).sqrt();
            let hm = (1.0 + 2.0 * m) / (1.0 + 2.0 * m * sq);
            let h0 = (1.0 + 2.0 * m0) / (1.0 + 2.0 * m0 * sq);
            geo * (1.0 + (hm * h0 - 1.0) * (1.0 - (-tau).exp()))
        } else if (m0 - m).abs() < 1.0e-3 {
            tau / m0 * (-tau / m0).exp()
        } else {
            (m0 / (m0 - m) * ((-tau / m0).exp() - (-tau / m).exp())).max(0.0)
        };
        let reflect = albedo / 4.0 * ((1.0 - dust) * ice + dust * forward * 1.6) * geo;
        // the globe's shadow on the rings: the sun's ray from the crossing passes within its radius of its middle,
        // softened over the sun's own width at that distance
        let tc = (centre - x.x).dot(sun);
        let shadow = if tc > 0.0 {
            let dist = (x.x + sun * tc - centre).length();
            let rs = g.radius * (1.0 - 0.5 * (1.0 - 1.0 / g.sz));
            let pen = (tc * 2.0 * sky.sun_radius).max(0.002 * g.radius);
            1.0 - smoothstep(rs - pen, rs + pen, dist)
        } else {
            0.0
        };
        let mut c = light * colour * (FRAC_1_PI * reflect * (1.0 - shadow));
        // the globe's day side lights the rings near it (both faces, diffusely)
        let to_c = centre - x.x;
        let beta = (to_c * -1.0).normalize().dot(sun).clamp(-1.0, 1.0).acos();
        let shine = (2.0 / 3.0) * 0.5 * (g.radius * g.radius / to_c.dot(to_c)) * lambert_sphere_phase(beta);
        let opacity = 1.0 - (-tau / m).exp();
        c += light * colour * (FRAC_1_PI * albedo / 4.0 * shine * opacity);
        (c * edge, opacity * edge)
    }

    /// The sun's light that reaches the globe's point `p` (from the viewer, the map's frame) through the rings: their
    /// optical depth where its ray crosses the plane, along the slant, over the sun's width at that distance.
    fn shadow_on(&self, g: &Giant, centre: Vec3f, p: Vec3f, sun: Vec3f, sun_radius: f32, footprint: f32) -> f32 {
        let pole = g.axes[2];
        let sp = sun.dot(pole);
        if !(sp.abs() > 1.0e-5) {
            return 1.0;
        }
        let t = (centre - p).dot(pole) / sp;
        if !(t > 0.0) {
            return 1.0;
        }
        let r = (p + sun * t - centre).length() / g.radius;
        let width = (0.002f32).max(footprint / g.radius).max(t * 2.0 * sun_radius / g.radius);
        let (tau, _, _, _) = self.lookup(r, width);
        (-tau / sp.abs()).exp()
    }
}

/// The rings' opacity at a crossing for the cover alone (`Giant::cover`): their optical depth along the slant over
/// a footprint `edge` wide.
fn rings_opacity(g: &Giant, x: &RingCrossing, edge: f32) -> f32 {
    let Some(rings) = &g.rings else { return 0.0 };
    let width = x.t * edge / (g.radius * x.mu.max(1.0e-3));
    let (tau, _, _, _) = rings.lookup(x.r, width.min(0.5));
    let fade = smoothstep(rings.r0 - 0.002, rings.r0 + 0.002, x.r) * (1.0 - smoothstep(rings.r1 - 0.002, rings.r1, x.r));
    (1.0 - (-tau / x.mu.max(1.0e-4)).exp()) * fade
}

/// A Lambert sphere's light at phase angle `alpha` (radians) against its full phase: (sin a + (pi - a) cos a) / pi.
fn lambert_sphere_phase(alpha: f32) -> f32 {
    let a = alpha.clamp(0.0, PI);
    ((a.sin() + (PI - a) * a.cos()) / PI).max(0.0)
}

/// Henyey-Greenstein's phase function (over 4 pi) at asymmetry `g` and the scattering angle's cosine.
fn henyey_greenstein(g: f32, cos_t: f32) -> f32 {
    (1.0 - g * g) / (1.0 + g * g - 2.0 * g * cos_t).max(1.0e-6).powf(1.5)
}

/// A turn of linear RGB about the grey axis by `deg` (Rodrigues), as matrix rows.
fn hue_turn(deg: f32) -> [Vec3f; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    let k = 1.0 / 3.0f32.sqrt();
    let t = 1.0 - c;
    // R = c I + s K + t k k^T, with K the cross-product matrix of the unit grey axis (k, k, k)
    let (a, b) = (c + t * k * k, t * k * k);
    [vec3f(a, b - s * k, b + s * k), vec3f(b + s * k, a, b - s * k), vec3f(b - s * k, b + s * k, a)]
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---- the giant's thin air ----

struct Air {
    tau_r: Vec3f,
    tau_m: Vec3f,
    g: f32,
    h: f32,
    /// The air mass at the horizon is 1 / cm.
    cm: f32,
    /// A tangent column over a zenith column.
    tangent: f32,
    boost: f32,
}

impl Air {
    fn new(tau_r: Vec3f, tau_m: Vec3f, g: f32, h: f32, boost: f32) -> Air {
        Air { tau_r, tau_m, g, h, cm: 1.0 / (PI / (2.0 * h)).sqrt(), tangent: 2.0 * (PI / (2.0 * h)).sqrt(), boost }
    }

    /// The air mass toward a direction of cosine `mu` from the vertical: 1 / (mu + cm), all but opaque under the
    /// horizon.
    fn airmass(&self, mu: f32) -> f32 {
        let x = mu + self.cm;
        if x > 1.0e-4 { 1.0 / x } else { 1.0e4 }
    }

    /// The single-scattering albedo times the phase over 4 pi, per channel, at the scattering angle's cosine.
    fn phase(&self, cos_t: f32) -> Vec3f {
        let ray = 0.75 * (1.0 + cos_t * cos_t);
        let g = self.g;
        let hg = (1.0 - g * g) / (1.0 + g * g - 2.0 * g * cos_t).max(1.0e-6).powf(1.5);
        let tau = self.tau_r + self.tau_m;
        vec3f(
            (self.tau_r.x * ray + self.tau_m.x * hg) / tau.x,
            (self.tau_r.y * ray + self.tau_m.y * hg) / tau.y,
            (self.tau_r.z * ray + self.tau_m.z * hg) / tau.z,
        )
    }

    /// Over the disc: the air's own light and what it passes of the cloud tops' (the sun in and the look out), by the
    /// plane-parallel single-scattering reflection with Chapman-like air masses.
    fn over_disc(&self, mu: f32, mu0: f32, cos_t: f32, light: Vec3f) -> (Vec3f, Vec3f) {
        let (mv, ms) = (self.airmass(mu), self.airmass(mu0));
        let tau = (self.tau_r + self.tau_m) * (ms + mv);
        let through = vec3f((-tau.x).exp(), (-tau.y).exp(), (-tau.z).exp());
        let lit = smoothstep(-self.cm, self.cm, mu0);
        let scattered = light * self.phase(cos_t) * (FRAC_1_PI * 0.25 * mv / (ms + mv) * lit * self.boost) * (Vec3f::all(1.0) - through);
        (scattered, through)
    }

    /// The sun's path to a point `h` radii up whose vertical faces it by `mu_s`, in zenith columns of the ground:
    /// above its horizon exp(-h / H) times the air mass; below it the ray grazes down to its perigee h - mu_s² / 2 and
    /// crosses a tangent column there; under the ground no sun (a soft cut over a scale height).
    fn sun_mass(&self, h: f32, mu_s: f32) -> f32 {
        let up = (-h / self.h).exp() * self.airmass(mu_s.max(0.0));
        if mu_s >= 0.0 {
            return up;
        }
        let perigee = h - 0.5 * mu_s * mu_s;
        let under = ((-perigee) / self.h).clamp(0.0, 1.0);
        let down = self.tangent * (-perigee.max(0.0) / self.h).exp() + 1.0e3 * under * under * (3.0 - 2.0 * under);
        up.max(down)
    }

    /// Past the limb: the tangent ray `h` radii over the ground, the tangent point's vertical facing the sun by `mu_s`,
    /// its density averaged over the texel's height span `width` (radii). The rim's light and its opacity.
    fn limb(&self, h: f32, mu_s: f32, cos_t: f32, width: f32, light: Vec3f) -> (Vec3f, f32) {
        let (h, w) = (h.max(0.0), width.max(1.0e-9));
        let (lo, hi) = ((h - 0.5 * w).max(0.0), h + 0.5 * w);
        let density = self.h * ((-lo / self.h).exp() - (-hi / self.h).exp()) / (hi - lo).max(1.0e-12);
        let zenith = self.tau_r + self.tau_m;
        let tau = zenith * (self.tangent * density);
        if !(tau.max_elem() > 1.0e-7) {
            return (Vec3f::default(), 0.0);
        }
        let ms = self.sun_mass(h, mu_s);
        let sun = vec3f((-zenith.x * ms).exp(), (-zenith.y * ms).exp(), (-zenith.z * ms).exp());
        let kept = vec3f(1.0 - (-tau.x).exp(), 1.0 - (-tau.y).exp(), 1.0 - (-tau.z).exp());
        let rim = light * self.phase(cos_t) * sun * kept * (0.25 * FRAC_1_PI * self.boost);
        (rim, 1.0 - (-(tau.x + tau.y + tau.z) / 3.0).exp())
    }
}

// ---- the face ----

/// What a face is built from: two bodies of the same style, seed and settings share one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct FaceKey {
    style: usize,
    seed: u32,
    bands: u32,
    turbulence: u32,
    storms: u32,
}

/// A storm: its centre on the unit body, its half-length (radians of arc), its spin, its kind (0 the big spot, 1 a
/// white oval, 2 a brown barge, 3 an eddy that only twists the clouds) and its elongation along the latitude.
#[derive(Clone, Copy, Debug)]
struct Storm {
    centre: Vec3f,
    spin: f32,
    kind: u8,
    elongation: f32,
    /// 1 / r0², and the squared distance within which it holds the flow or turns it.
    inv_r02: f32,
    reach2: f32,
}

impl Storm {
    fn new(centre: Vec3f, r0: f32, spin: f32, kind: u8, elongation: f32) -> Storm {
        Storm { centre, spin, kind, elongation, inv_r02: 1.0 / (r0 * r0), reach2: 6.0 * r0 * r0 }
    }
}

/// A giant's face: its storms and settings, the flow's smooth part and the albedo's levels, each a cube map whose rows
/// are made on their first read.
struct GiantFace {
    style: usize,
    seed: u32,
    bands: f32,
    turb: f32,
    curl: f32,
    storms: Vec<Storm>,
    flow: Cube<3>,
    levels: Vec<Cube<3>>,
}

/// Six faces of `side` texels and a texel's border all round, over the cube's face coordinates s, t in [-1, 1] (the
/// giants' faces, and the space nebula's clouds for the coarse lookups, space_nebula.rs).
pub(super) struct Cube<const C: usize> {
    side: usize,
    faces: [LazyGrid<C>; 6],
}

/// The cube's faces: the axis each faces along and its s and t axes.
const CUBE_AXES: [(Vec3f, Vec3f, Vec3f); 6] = [
    (vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, 0.0, 1.0)),
    (vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, 0.0, 1.0)),
    (vec3f(0.0, 1.0, 0.0), vec3f(0.0, 0.0, 1.0), vec3f(1.0, 0.0, 0.0)),
    (vec3f(0.0, -1.0, 0.0), vec3f(0.0, 0.0, 1.0), vec3f(1.0, 0.0, 0.0)),
    (vec3f(0.0, 0.0, 1.0), vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0)),
    (vec3f(0.0, 0.0, -1.0), vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0)),
];

/// The face a direction falls on and its face coordinates.
fn cube_face(u: Vec3f) -> (usize, f32, f32) {
    let (ax, ay, az) = (u.x.abs(), u.y.abs(), u.z.abs());
    let f = if ax >= ay && ax >= az {
        if u.x >= 0.0 { 0 } else { 1 }
    } else if ay >= az {
        if u.y >= 0.0 { 2 } else { 3 }
    } else if u.z >= 0.0 {
        4
    } else {
        5
    };
    let (n, a, b) = CUBE_AXES[f];
    let w = u.dot(n).max(1.0e-12);
    (f, u.dot(a) / w, u.dot(b) / w)
}

impl<const C: usize> Cube<C> {
    pub(super) fn new(side: usize) -> Cube<C> {
        Cube { side, faces: std::array::from_fn(|_| LazyGrid::new(side + 2, side + 2, false)) }
    }

    /// The direction (unit) of texel (x, y) of face `f`, border texels included.
    pub(super) fn texel_dir(&self, f: usize, x: f32, y: f32) -> Vec3f {
        let step = 2.0 / self.side as f32;
        let (s, t) = (-1.0 + (x - 0.5) * step, -1.0 + (y - 0.5) * step);
        let (n, a, b) = CUBE_AXES[f];
        (n + a * s + b * t).normalize()
    }

    /// Whether row `y` of face `f` holds a texel on the side `toward` (unit) looks at, or just past its limb: a few
    /// texels along the row are tried (a row bends over the sphere, but no row turns twice).
    fn row_faces(&self, f: usize, y: usize, toward: Vec3f) -> bool {
        let last = (self.side + 1) as f32;
        (0..=8).any(|k| self.texel_dir(f, last * k as f32 / 8.0, y as f32).dot(toward) > -0.2)
    }

    /// The cube along `u` (unit), its rows made by `fill(face, x, y)` on their first read.
    pub(super) fn sample(&self, u: Vec3f, fill: &(dyn Fn(usize, usize, usize) -> [f32; C] + Sync)) -> [f32; C] {
        let (f, s, t) = cube_face(u);
        let side = self.side as f32;
        let to_grid = |s: f32| ((s + 1.0) * 0.5 * side + 1.0) / (side + 2.0);
        self.faces[f].sample(to_grid(s), to_grid(t), &|x, y| fill(f, x, y))
    }
}

/// The faces the maps share, by key (the nebulas' sprites' precedent): built once, kept while a map holds them, and
/// FACE_KEEP more besides.
static FACES: Mutex<Vec<(FaceKey, Arc<GiantFace>)>> = Mutex::new(Vec::new());

/// The face for `key`, shared by every map that draws it. Making one only lists its storms and allocates its empty
/// rows, so it is done under the lock; room is made by dropping the oldest no map holds (never refusing a new one).
fn face_for(key: FaceKey, g: &GasGiantParams) -> Arc<GiantFace> {
    let mut kept = FACES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, face)) = kept.iter().find(|(k, _)| *k == key) {
        return face.clone();
    }
    // (only the faces no map holds count against FACE_KEEP; the oldest of them goes first)
    while kept.iter().filter(|(_, face)| Arc::strong_count(face) == 1).count() > FACE_KEEP {
        if let Some(i) = kept.iter().position(|(_, face)| Arc::strong_count(face) == 1) {
            kept.remove(i);
        }
    }
    let face = Arc::new(GiantFace::new(key, g));
    kept.push((key, face.clone()));
    face
}

impl GiantFace {
    fn new(key: FaceKey, g: &GasGiantParams) -> GiantFace {
        let st = &STYLES[key.style];
        GiantFace {
            style: key.style,
            seed: key.seed,
            bands: st.bands * g.bands,
            turb: st.turb * g.turbulence,
            curl: st.curl * g.turbulence,
            storms: storms(key.seed, st, g.storms),
            flow: Cube::new(FLOW_SIDE),
            levels: FACE_LEVELS.iter().map(|&side| Cube::new(side)).collect(),
        }
    }

    /// The level a lookup `footprint` radii wide reads, fractional (between two levels it blends them).
    fn level_of(&self, footprint: f32) -> f32 {
        let last = (FACE_LEVELS.len() - 1) as f32;
        if footprint > 0.0 { ((footprint * FACE_LEVELS[0] as f32 / FACE_TEXEL_ARC).log2() - FACE_LEVEL_BIAS).clamp(0.0, last) } else { 0.0 }
    }

    /// Makes row `y` of face `f` of level `i` now (`SkyBodies::new`'s prefill).
    fn fill_row(&self, i: usize, f: usize, y: usize) {
        self.levels[i].faces[f].fill_row(y, &|x, y| self.level_texel(i, f, x, y));
    }

    /// The albedo at body point `u` for a lookup `footprint` radii wide: the two levels round the footprint, blended.
    fn sample(&self, u: Vec3f, footprint: f32) -> Vec3f {
        let level = self.level_of(footprint);
        let lo = level.floor() as usize;
        let part = level - lo as f32;
        let a = self.level(lo, u);
        if part > 0.0 {
            a + (self.level(lo + 1, u) - a) * part
        } else {
            a
        }
    }

    fn level(&self, i: usize, u: Vec3f) -> Vec3f {
        let cube = &self.levels[i];
        let c = cube.sample(u, &|f, x, y| self.level_texel(i, f, x, y));
        vec3f(c[0], c[1], c[2])
    }

    /// Texel (x, y) of face `f` of level `i`: the finest level's is its centre's albedo, a coarser one's the mean of its
    /// four children's centres.
    /// (the finest FACE_POINT_LEVELS take their centre's alone: as fine as the prototypes' 2048 face or finer, where four
    /// samples a texel cost more than the bake they serve)
    fn level_texel(&self, i: usize, f: usize, x: usize, y: usize) -> [f32; 3] {
        let cube = &self.levels[i];
        let arc = FACE_TEXEL_ARC / cube.side as f32;
        let c = if i < FACE_POINT_LEVELS {
            self.albedo(cube.texel_dir(f, x as f32, y as f32), arc)
        } else {
            let mut sum = Vec3f::default();
            for (dx, dy) in [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)] {
                sum += self.albedo(cube.texel_dir(f, x as f32 + dx, y as f32 + dy), arc);
            }
            sum * 0.25
        };
        [c.x, c.y, c.z]
    }

    /// The cloud tops' albedo at body point `u`: the dye carried back along the flow, then the poles' mottle (its
    /// octaves held to what a texel `arc` wide shows).
    fn albedo(&self, u: Vec3f, arc: f32) -> Vec3f {
        let st = &STYLES[self.style];
        let mut p = u;
        let dt = 1.0 / st.steps as f32;
        for _ in 0..st.steps {
            p = (p - self.velocity(p) * dt).normalize();
        }
        let c = self.dye(p);
        let lat = u.z.clamp(-1.0, 1.0).asin();
        let pl = st.pole_lat_deg.to_radians();
        let polar = smoothstep(pl - 0.12, pl + 0.12, lat.abs());
        if polar > 0.0 {
            let octaves = octaves_for(0.1, arc, 8.0).floor() as u32;
            let mottle = fbm3(u.x * 10.0, u.y * 10.0, u.z * 10.0, octaves, self.seed.wrapping_add(21));
            return c + (st.pole * (0.7 + 0.6 * mottle) - c) * polar;
        }
        c
    }

    /// The flow at body point `u`: its smooth part read from its cube map, the background held out of each storm, and
    /// the storms' own turn.
    fn velocity(&self, u: Vec3f) -> Vec3f {
        let v = self.flow.sample(u, &|f, x, y| {
            let v = self.smooth_flow(self.flow.texel_dir(f, x as f32, y as f32));
            [v.x, v.y, v.z]
        });
        let v = vec3f(v[0], v[1], v[2]);
        // one pass over the storms: the background held out of each (all but the eddies), and each one's own turn
        // (only the storms within reach of `u`, 6 r0² for the turn and 1.6 r0² along the latitude for the hold)
        let (mut shield, mut turn) = (1.0f32, Vec3f::default());
        for s in &self.storms {
            let d = u - s.centre;
            let d2 = d.dot(d);
            if !(d2 < s.reach2) {
                continue;
            }
            let r2 = d2 * s.inv_r02;
            if s.kind != 3 {
                let e2 = (d2 + d.z * d.z * (s.elongation * s.elongation - 1.0)) * s.inv_r02;
                shield = shield.min(smoothstep(0.8, 1.6, e2));
            }
            if r2 < 6.0 {
                let w = s.spin * (-r2 * if s.kind == 3 { 1.2 } else { 0.6 }).exp();
                turn += Vec3f::cross(s.centre, u) * w;
            }
        }
        v * shield + turn
    }

    /// The flow's smooth part at body point `u`: alternating zonal jets, wobbled, with a strong equatorial one, and the
    /// curl of two stream functions (eddies of two sizes).
    fn smooth_flow(&self, u: Vec3f) -> Vec3f {
        let st = &STYLES[self.style];
        let lat = u.z.clamp(-1.0, 1.0).asin();
        let rot = vec3f(-u.y, u.x, 0.0);
        let east = rot / (u.x * u.x + u.y * u.y).sqrt().max(1.0e-4);
        let north = Vec3f::cross(u, east);
        let wob = fbm3(lat * 3.0, 0.3, 0.6, 2, self.seed.wrapping_add(7)) - 0.5;
        let jet = st.shear * ((lat * self.bands * 2.0 + 1.4 * wob).sin() + 0.8 * (-(lat / 0.12) * (lat / 0.12)).exp());
        let mut v = rot * jet;
        if self.curl > 0.0 {
            let (e, n) = ([east.x, east.y, east.z], [north.x, north.y, north.z]);
            let f = st.curl_f;
            let (de, dn) = fbm3_slopes([u.x * f, u.y * f, u.z * f], e, n, 0.25, st.curl_octaves, self.seed.wrapping_add(31));
            v += (east * dn - north * de) * (self.curl * f);
            let f2 = 0.4 * f;
            let (de, dn) = fbm3_slopes([u.x * f2, u.y * f2, u.z * f2], e, n, 0.1, 2, self.seed.wrapping_add(37));
            v += (east * dn - north * de) * (0.8 * self.curl * f2);
        }
        v
    }

    /// The dye before the flow at body point `u`: bands of a warped latitude, mottling and blobs at their edges, dark
    /// festoons, and the storms' own colours.
    fn dye(&self, u: Vec3f) -> Vec3f {
        let st = &STYLES[self.style];
        let seed = self.seed;
        let lat = u.z.clamp(-1.0, 1.0).asin();
        let latw = lat + 0.02 * (fbm3(u.x * 8.0, u.y * 8.0, u.z * 8.0, 3, seed.wrapping_add(5)) - 0.5);
        let bands = self.bands;
        let b1 = fbm3(latw * bands * 0.95, 0.37, 0.71, 3, seed);
        let b2 = fbm3(latw * bands * 3.1, 1.37, 0.21, 2, seed.wrapping_add(1));
        let band = smoothstep(0.45, 0.6, b1 + 0.18 * (b2 - 0.5));
        let edge = 1.0 - (2.0 * band - 1.0).abs();
        let mottle = fbm3(u.x * 14.0, u.y * 14.0, u.z * 42.0, 4, seed.wrapping_add(13)) - 0.5;
        let blobs = fbm3(u.x * 30.0, u.y * 30.0, u.z * 60.0, 3, seed.wrapping_add(14)) - 0.5;
        let hue = fbm3(latw * bands * 0.6, 4.1, 2.2, 2, seed.wrapping_add(3));
        let belt = st.belt + (st.alt - st.belt) * smoothstep(0.55, 0.8, hue);
        let mut c = belt + (st.zone - belt) * (0.5 + st.contrast * (band - 0.5));
        c *= 1.0 + self.turb * (0.5 * (1.0 - band + 0.25) * mottle + 0.35 * edge * blobs);
        // festoons and dark patches: dark blue-grey dye at the belts' edges
        let festoon = smoothstep(0.12, 0.22, mottle) * edge * self.turb;
        c = c + (st.alt * 0.8 - c) * (0.7 * festoon);
        for s in &self.storms {
            if s.kind == 3 {
                continue;
            }
            let d = u - s.centre;
            let d2 = d.dot(d);
            if !(d2 < s.reach2) {
                continue;
            }
            let e2 = (d2 + d.z * d.z * (s.elongation * s.elongation - 1.0)) * s.inv_r02;
            if !(e2 < 4.0) {
                continue;
            }
            let core = 1.0 - smoothstep(0.55, 1.0, e2);
            // (a storm's own dye carries the mottle the vortex winds into it: its colour alone is the same all round
            // its centre, and the turn could not show)
            let wound = 1.0 + self.turb * (0.8 * mottle + 0.5 * blobs);
            match s.kind {
                0 => {
                    let spot = st.spot * ((0.85 + 0.3 * smoothstep(0.7, 0.0, e2)) * wound);
                    c = c + (spot - c) * core;
                    let collar = smoothstep(0.85, 1.05, e2) * (1.0 - smoothstep(1.2, 2.2, e2));
                    c = c + (st.zone * 1.08 - c) * (0.75 * collar);
                }
                1 => c = c + (st.zone * (1.15 * wound) - c) * core,
                _ => c = c + (st.belt * 0.7 - c) * core,
            }
        }
        c
    }
}

/// A giant's storms, seeded: the big spot about 22 degrees south, white ovals in the southern temperate chain, brown
/// barges in the northern equatorial belt, and small eddies anywhere that only twist the clouds; their number and
/// size scaled by `amount` (0 none).
fn storms(seed: u32, st: &Style, amount: f32) -> Vec<Storm> {
    let mut out = Vec::new();
    if !(amount > 0.0) {
        return out;
    }
    let mut n = 0u32;
    let mut roll = || {
        n += 1;
        hash01(n as i32, 0, 0, seed ^ 0x5354_524d)
    };
    let size = 0.75 + 0.25 * amount;
    let at = |lat_deg: f32, lon: f32| {
        let (sl, cl) = lat_deg.to_radians().sin_cos();
        let (so, co) = lon.sin_cos();
        vec3f(cl * co, cl * so, sl)
    };
    let lat = -22.0 + 6.0 * (roll() - 0.5);
    let lon = TAU * roll() - PI;
    out.push(Storm::new(at(lat, lon), 0.115 * st.spot_size * size, 1.6, 0, 1.4));
    let count = |lo: f32, span: f32, r: f32| ((lo + span * r) * amount).round() as usize;
    for _ in 0..count(6.0, 4.0, roll()) {
        let (lat, lon) = (-42.0 + 12.0 * roll(), TAU * roll() - PI);
        let (r0, spin) = (0.015 + 0.015 * roll(), 1.5 + roll());
        out.push(Storm::new(at(lat, lon), r0 * size, spin, 1, 1.25));
    }
    for _ in 0..count(3.0, 3.0, roll()) {
        let (lat, lon) = (12.0 + 6.0 * roll(), TAU * roll() - PI);
        let (r0, spin) = (0.02 + 0.015 * roll(), -(1.0 + roll()));
        out.push(Storm::new(at(lat, lon), r0 * size, spin, 2, 2.2));
    }
    for _ in 0..count(10.0, 6.0, roll()) {
        let (lat, lon) = (-55.0 + 110.0 * roll(), TAU * roll() - PI);
        let r0 = 0.01 + 0.02 * roll();
        let spin = if roll() < 0.5 { -1.0 } else { 1.0 } * (2.0 + 1.5 * roll());
        out.push(Storm::new(at(lat, lon), r0 * size, spin, 3, 1.1));
    }
    out
}

// ---- the star ----

/// The three channels' wavelengths (micrometres) the star's limb and spots are read at: where a Rec.709 primary's
/// matching weight peaks, roughly.
const STAR_CHANNEL_UM: [f64; 3] = [0.610, 0.550, 0.465];
/// The second radiation constant, micrometre kelvin.
const STAR_C2: f64 = 14388.0;
/// The star whose colour is the Sun's own (the sky's white sun): a star's tint is its colour against this one's.
const STAR_SUN_KELVIN: f32 = 5772.0;

/// A star's spots (the Sun's and a red dwarf's kinds): their cells' frequency on the unit star, the belt of latitudes
/// (degrees) they keep to, the umbra's and penumbra's radii in a cell, the share of cells that hold one and how they
/// clump into active regions, how much longer they run east-west, and the umbra's, penumbra's and faculae's light
/// against the photosphere's, per channel.
struct SpotLook {
    freq: f32,
    belt: (f32, f32),
    ru: f32,
    rp: f32,
    keep: f32,
    clump: f32,
    squash: f32,
    umbra: Vec3f,
    penumbra: Vec3f,
    faculae: Vec3f,
}

/// A star seen from nearby (the space prototypes' `star.Star`): its disc limb-darkened from its temperature (a grey
/// atmosphere read with Eddington-Barbier: a cool star's limb darkens and reddens strongly, a hot one's little), its
/// colour against the Sun's, spots in belts on a Sun-like star and big starspots on a red dwarf (none on a hot star),
/// a little bloom round its disc (two short exponential skirts, the halo a bright light has) and its own corona
/// (Baumbach's law, with helmet streamers, fine radial filaments and polar plumes: it shows only round a covered disc).
/// The first star in the sky's bodies is the scene's sun, drawn as the sun's disc (`Atmosphere::with_star`, its limb
/// and colour from here, its spots and halo laid over it); a later one is drawn as a body.
pub(crate) struct StarLook {
    pub(crate) centre: Vec3f,
    /// Its angular radius, and that angle's sine and cosine.
    pub(crate) radius: f32,
    sin_r: f32,
    /// Its own axes (two on its equator, then its pole), and its pole projected on the sky with the third axis across
    /// it (the corona's position angle).
    axes: [Vec3f; 3],
    sky_pole: Vec3f,
    sky_across: Vec3f,
    /// The limb darkening per channel: sum_i limb[i] mu^i, 1 at the centre (`SunDiscLook::limb`'s polynomial).
    pub(crate) limb: [Vec3f; DISC_LIMB_TERMS],
    /// Its colour against the Sun's (luminance 1), and the light it gives a surface facing it, per channel.
    pub(crate) tint: Vec3f,
    pub(crate) light: Vec3f,
    spots: Option<SpotLook>,
    /// The bloom's two skirts: their share of the centre's radiance at the limb and their widths (radians); where
    /// they are windowed to nothing.
    bloom: [f32; 4],
    bloom_reach: f32,
    /// The cosine of `reach`.
    cos_reach: f32,
    corona: f32,
    /// The disc's mean radiance (luminance): the corona's scale.
    mean_disc: f32,
    seed: u32,
    /// The centre's radiance per channel, drawn as a body: its disc with its spots carries `light`.
    pub(crate) peak: Vec3f,
    /// The mean of what its spots leave of the photosphere over its disc, per channel, at the texel it was made for
    /// (`spot_mean`).
    pub(crate) spots_kept: Vec3f,
}

impl StarLook {
    /// The star of body `p` (kind "star"); `texel` is the bake's (radians) its spots' mean dimming is taken at (None:
    /// the exact one), so its disc as drawn carries its light.
    pub(crate) fn new(p: &SkyBodyParams, texel: Option<f32>) -> StarLook {
        let s = p.star.clone().unwrap_or_default();
        let centre = dir_from_az_el(p.azimuth_deg, p.elevation_deg).normalize();
        let radius = (0.5 * p.size_deg).to_radians().min(0.5 * PI - 1.0e-3);
        let sin_r = radius.sin();
        let axes = body_axes(centre, p);
        let sky_pole = (axes[2] - centre * axes[2].dot(centre)).normalize();
        let sky_pole = if sky_pole.is_finite() { sky_pole } else { axes[0] };
        let sky_across = Vec3f::cross(centre, sky_pole);
        let kelvin = s.kelvin;
        let tint = {
            let (k, sun) = (kelvin_to_rgb(kelvin), kelvin_to_rgb(STAR_SUN_KELVIN));
            let t = vec3f(k.x / sun.x, k.y / sun.y, k.z / sun.z);
            t / crate::sky::luminance(t).max(1.0e-6)
        };
        let planck_ratio = |f: f64| {
            let c: [f32; 3] = std::array::from_fn(|c| (planck_rel(STAR_CHANNEL_UM[c], kelvin as f64 * f) / planck_rel(STAR_CHANNEL_UM[c], kelvin as f64)) as f32);
            vec3f(c[0], c[1], c[2])
        };
        let spots = (s.spots > 0.0 && kelvin <= 10000.0).then(|| {
            let red = kelvin < 4000.0;
            let (freq, belt, ru, rp, keep, clump, t_u, t_p, squash) =
                if red { (3.2, (0.0, 90.0), 0.12, 0.28, 0.04, 0.0, 0.85, 0.95, 1.3) } else { (7.0, (5.0, 35.0), 0.11, 0.25, 0.10, 3.0, 0.70, 0.93, 1.7) };
            SpotLook {
                freq,
                belt,
                ru,
                rp,
                keep: keep * s.spots.min(2.0),
                clump,
                squash,
                umbra: planck_ratio(t_u),
                penumbra: planck_ratio(t_p),
                faculae: planck_ratio(1.04),
            }
        });
        let r_deg = radius.to_degrees();
        let (w1, w2) = ((0.01 * r_deg + 0.02).to_radians(), (0.06 * r_deg + 0.08).to_radians());
        let light = tint * s.irradiance;
        let omega = TAU * (1.0 - radius.cos());
        let mut look = StarLook {
            centre,
            radius,
            sin_r,
            axes,
            sky_pole,
            sky_across,
            limb: limb_polynomial(kelvin),
            tint,
            light,
            spots,
            bloom: [0.02 * s.bloom, w1, 0.004 * s.bloom, w2],
            bloom_reach: radius + 10.0 * w2,
            cos_reach: 1.0,
            corona: s.corona,
            mean_disc: crate::sky::luminance(light) / omega.max(1.0e-12),
            seed: hash_u32(p.seed ^ 0x5354_4152),
            peak: Vec3f::default(),
            spots_kept: Vec3f::all(1.0),
        };
        // The centre's radiance: the light over the disc's limb-darkened solid angle and its spots' mean dimming.
        let rel = look.disc_light();
        let spots = look.spot_mean(texel.unwrap_or(0.0));
        let peak = |l: f32, r: f32, s: f32| if r > 0.0 && s > 0.0 { l / (r * s) } else { 0.0 };
        look.peak = vec3f(peak(light.x, rel.x, spots.x), peak(light.y, rel.y, spots.y), peak(light.z, rel.z, spots.z));
        look.spots_kept = spots;
        look.cos_reach = look.reach().min(PI).cos();
        look
    }

    /// How far from its centre it can show: its bloom's reach, and its corona's (8 radii) when it has one.
    pub(crate) fn reach(&self) -> f32 {
        // (no further than a right angle from its centre: past it no ray passes the star)
        let corona = if self.corona > 0.0 { (8.0 * self.sin_r).min(1.0).asin() } else { 0.0 };
        self.bloom_reach.max(corona)
    }

    /// The angle between `d` and its centre (from the chord: exact for a fraction of a degree).
    fn theta(&self, d: Vec3f) -> f32 {
        2.0 * (0.5 * (d - self.centre).length()).min(1.0).asin()
    }

    /// The limb darkening per channel at mu (1 at the centre, the disc's middle).
    fn limb_at(&self, mu: f32) -> Vec3f {
        let mut l = self.limb[DISC_LIMB_TERMS - 1];
        for i in (0..DISC_LIMB_TERMS - 1).rev() {
            l = l * mu + self.limb[i];
        }
        vec3f(l.x.max(0.0), l.y.max(0.0), l.z.max(0.0))
    }

    /// The disc's mu at angle `theta` from its centre (a sphere: the ray's impact parameter in radii).
    fn mu(&self, theta: f32) -> f32 {
        let x = (theta.min(0.5 * PI).sin() / self.sin_r).min(1.0);
        (1.0 - x * x).max(0.0).sqrt()
    }

    /// The disc's light for a centre radiance of 1, per channel: its limb darkening over its solid angle.
    fn disc_light(&self) -> Vec3f {
        const RINGS: usize = 256;
        let dt = self.radius / RINGS as f32;
        let mut sum = Vec3f::default();
        for i in 0..RINGS {
            let theta = (i as f32 + 0.5) * dt;
            sum += self.limb_at(self.mu(theta)) * (TAU * theta.sin() * dt);
        }
        sum
    }

    /// The mean of what its spots leave of the photosphere over the disc, per channel, weighted by the disc's light
    /// there (512 sunflower points), for a lookup `texel` wide: its disc with the spots carries its light.
    fn spot_mean(&self, texel: f32) -> Vec3f {
        if self.spots.is_none() {
            return Vec3f::all(1.0);
        }
        let (mut sum, mut weight) = (Vec3f::default(), Vec3f::default());
        self.disc_points(&mut |d, w| {
            sum += w * self.surface(d, texel);
            weight += w;
        });
        let m = |s: f32, w: f32| if w > 0.0 { s / w } else { 1.0 };
        vec3f(m(sum.x, weight.x), m(sum.y, weight.y), m(sum.z, weight.z))
    }

    /// The share of its disc's light `pass` lets through, the disc's light weighing each point (the bloom goes with it).
    pub(crate) fn shown_past(&self, pass: &dyn Fn(Vec3f) -> f32) -> f32 {
        let (mut sum, mut weight) = (0.0f32, 0.0f32);
        self.disc_points(&mut |d, w| {
            let w = crate::sky::luminance(w);
            sum += w * pass(d);
            weight += w;
        });
        if weight > 0.0 { (sum / weight).clamp(0.0, 1.0) } else { 1.0 }
    }

    /// 512 sunflower points over the disc, each with the limb darkening there (per channel).
    fn disc_points(&self, f: &mut dyn FnMut(Vec3f, Vec3f)) {
        const POINTS: usize = 512;
        const GOLDEN_ANGLE: f32 = 2.399_963;
        for k in 0..POINTS {
            let r = ((k as f32 + 0.5) / POINTS as f32).sqrt() * self.radius;
            let (s, c) = (k as f32 * GOLDEN_ANGLE).sin_cos();
            let d = self.centre * r.cos() + (self.sky_pole * c + self.sky_across * s) * r.sin();
            f(d, self.limb_at(self.mu(r)));
        }
    }

    /// The share of the texel along `d` its disc covers, its edge ramped over `edge` (0 exact).
    pub(crate) fn cover(&self, d: Vec3f, edge: f32) -> f32 {
        let theta = self.theta(d);
        if edge > 0.0 { ((self.radius - theta) / edge + 0.5).clamp(0.0, 1.0) } else if theta < self.radius { 1.0 } else { 0.0 }
    }

    /// Its disc along `d` drawn as a body: the centre's radiance, the limb darkening, the edge ramped over `edge` and
    /// the spots.
    fn disc(&self, d: Vec3f, edge: f32) -> Vec3f {
        let cover = self.cover(d, edge);
        if !(cover > 0.0) {
            return Vec3f::default();
        }
        self.peak * self.limb_at(self.mu(self.theta(d))) * self.surface(d, edge) * cover
    }

    /// What its spots leave of the photosphere along `d` (on the disc), per channel, for a lookup `texel` wide: a spot
    /// under about two texels across fades out. 1 off the disc and with no spots.
    pub(crate) fn surface(&self, d: Vec3f, texel: f32) -> Vec3f {
        let one = Vec3f::all(1.0);
        let Some(sp) = &self.spots else { return one };
        let lod = if texel > 0.0 { smoothstep(1.0, 3.0, 2.0 * sp.rp / sp.freq * self.radius / texel) } else { 1.0 };
        if !(lod > 0.0) {
            return one;
        }
        // where the look meets the star's sphere (at a distance of 1, radius sin_r)
        let b = d.dot(self.centre);
        let disc = b * b - 1.0 + self.sin_r * self.sin_r;
        if !(disc >= 0.0) {
            return one;
        }
        let n = (d * (b - disc.sqrt()) - self.centre) * (1.0 / self.sin_r);
        let q = vec3f(n.dot(self.axes[0]), n.dot(self.axes[1]), n.dot(self.axes[2]));
        let lat = q.z.clamp(-1.0, 1.0).asin().to_degrees().abs();
        let belt = smoothstep(sp.belt.0 - 4.0, sp.belt.0 + 4.0, lat) * (1.0 - smoothstep(sp.belt.1 - 6.0, sp.belt.1 + 4.0, lat));
        if !(belt > 0.0) {
            return one;
        }
        // drawn east-west (the pole axis read finer), their outlines made irregular by a low warp
        let p = warp3([q.x * sp.freq, q.y * sp.freq, q.z * sp.squash * sp.freq], 0.12, 2, self.seed.wrapping_add(7), 1.6);
        let (dist, site) = worley3_on_shell(p[0], p[1], p[2], self.seed.wrapping_add(11), sp.keep, sp.clump);
        // (nothing of a spot, its pores or its faculae reaches past 0.85 of a cell)
        if !(dist < 0.85) {
            return one;
        }
        // the site's own rolls: its size
        let roll = hash_u32(site ^ 0x2545_f491);
        let size = 0.6 + 0.75 * (roll & 0xff) as f32 / 255.0;
        // pores round a group: a finer cell's nearest points
        let (d2, _) = worley3_on_shell(p[0] * 3.1, p[1] * 3.1, p[2] * 3.1, self.seed.wrapping_add(13), 1.0, 0.0);
        let group = belt * (1.0 - smoothstep(0.30, 0.42, dist / size));
        let (ru, rp) = (sp.ru * size, sp.rp * size);
        // the penumbra's ragged edge and its fibres
        let jag = fbm3(p[0] * 4.0, p[1] * 4.0, p[2] * 4.0, 3, self.seed.wrapping_add(17));
        let mut umbra = belt * (1.0 - smoothstep(ru * 0.75, ru, dist));
        let mut pen = belt * (1.0 - smoothstep(rp * (0.8 + 0.3 * jag), rp * (1.0 + 0.3 * jag), dist));
        let pores = group * (1.0 - smoothstep(0.035, 0.065, d2));
        pen = pen.max(pores);
        umbra = umbra.max(pores * 0.55);
        let fibres = fbm3(p[0] * 9.0, p[1] * 9.0, p[2] * 3.0, 2, self.seed.wrapping_add(23));
        pen *= 0.8 + 0.4 * fibres;
        // faculae: brighter, broader patches round the groups, seen toward the limb
        let mu = (-n.dot(d)).max(0.0);
        let fac = belt * (1.0 - smoothstep(0.3, 0.6, dist / size)) * fbm3(p[0] * 2.0, p[1] * 2.0, p[2] * 2.0, 3, self.seed.wrapping_add(19)) * (1.0 - mu) * (1.0 - mu) * 1.6;
        // each through its temperature: a cooler patch is darker and redder
        let mut k = one + (sp.penumbra - one) * pen;
        k += (sp.umbra - sp.penumbra) * umbra;
        k = k * (one + (sp.faculae - one) * fac);
        one + (k - one) * lod
    }

    /// Its bloom and its corona along `d` for a lookup `texel` wide, the disc's centre `peak` (radiance per channel),
    /// the bloom times `shown` (the share of the disc nothing hides: the bloom is the disc's light). Nothing on the
    /// disc itself.
    pub(crate) fn halo(&self, d: Vec3f, texel: f32, peak: Vec3f, shown: f32) -> Vec3f {
        // (most of the sky is past its reach: one dot turns it away)
        if !(d.dot(self.centre) > self.cos_reach - texel) {
            return Vec3f::default();
        }
        let theta = self.theta(d);
        let s = theta - self.radius;
        let mut out = Vec3f::default();
        let [a1, w1, a2, w2] = self.bloom;
        if a1 > 0.0 && theta < self.bloom_reach && shown > 0.0 && s + 0.5 * texel > 0.0 {
            // each skirt's mean over the texel's span of angles past the limb (the disc's own ramp holds the rest)
            let skirt = |w: f32| {
                if texel > 0.0 {
                    let (lo, hi) = ((s - 0.5 * texel).max(0.0), s + 0.5 * texel);
                    w * ((-lo / w).exp() - (-hi / w).exp()) / texel
                } else {
                    (-s / w).exp()
                }
            };
            let window = 1.0 - smoothstep(0.0, 1.0, s.max(0.0) / (self.bloom_reach - self.radius));
            // its colour is between the limb's and white (the light it spreads is the edge's)
            let colour = self.limb[0] * 0.5 + Vec3f::all(0.5);
            out += peak * colour * ((a1 * skirt(w1) + a2 * skirt(w2)) * window * shown);
        }
        if self.corona > 0.0 && s > 0.0 && theta < 0.5 * PI {
            let rho = (theta.min(0.5 * PI).sin() / self.sin_r).max(1.0);
            if rho < 8.0 {
                out += self.corona_at(d, rho);
            }
        }
        out
    }

    /// The corona at `rho` radii from the centre along `d`: Baumbach's law (1937) round the disc's mean radiance, with
    /// a few helmet streamers along the star's equator narrowing outward, fine radial filaments, short polar plumes;
    /// drawn out to 8 radii.
    fn corona_at(&self, d: Vec3f, rho: f32) -> Vec3f {
        let rel = 1.0e-6 * (0.0532 * rho.powf(-2.5) + 1.425 * rho.powf(-7.0) + 2.565 * rho.powf(-17.0));
        // the position angle round the disc from the star's pole as the sky shows it (0 along the equator)
        let v = d - self.centre * d.dot(self.centre);
        let (cy, cx) = (v.dot(self.sky_pole), v.dot(self.sky_across));
        let l = (cx * cx + cy * cy).sqrt();
        let (cos_psi, sin_psi) = if l > 0.0 { (cx / l, cy / l) } else { (1.0, 0.0) };
        let equator = (-(sin_psi * sin_psi) / 0.18).exp();
        let lr = rho.ln();
        // helmet streamers: a few, picked by a low noise round the disc (seamless in the angle), their light falling
        // slower than the K corona's
        let n = fbm3(cos_psi * 1.6, sin_psi * 1.6, lr * 0.35, 3, self.seed.wrapping_add(31));
        let narrow = (-(sin_psi * sin_psi) / (0.14 * rho.powf(-0.9))).exp();
        let streamers = narrow * 10.0 * smoothstep(0.42, 0.72, n).powi(2) * rho.powf(1.3);
        // fine radial filaments everywhere: ridges of a noise read finely round the disc, slowly outward
        let nh = fbm3(cos_psi * 30.0, sin_psi * 30.0, lr * 0.6, 3, self.seed.wrapping_add(37));
        let filaments = (1.0 - (2.0 * nh - 1.0).abs()).powi(4);
        let plumes = (1.0 - equator) * 1.2 * filaments * rho.powf(-1.5);
        let structure = 0.45 + 0.6 * filaments + streamers + plumes;
        let fade = 1.0 - smoothstep(5.0, 8.0, rho);
        // scattered photosphere light, a little whiter than the disc
        (self.tint * 0.85 + Vec3f::all(0.15)) * (rel * structure * fade * self.corona * self.mean_disc)
    }
}

/// Planck's spectral radiance at `um` micrometres and `kelvin`, up to a constant (it cancels in every ratio taken).
fn planck_rel(um: f64, kelvin: f64) -> f64 {
    1.0 / (((STAR_C2 / (um * kelvin)).exp() - 1.0) * um.powi(5))
}

/// A star's limb darkening per channel as `SunDiscLook::limb`'s polynomial in mu: a grey (Eddington) atmosphere,
/// T(tau)^4 = 3/4 Teff^4 (tau + 2/3), whose light at mu is its source at tau = mu (Eddington-Barbier), read at the
/// channels' wavelengths and fitted by least squares over 201 mu (weighted by the disc's area a mu ring holds), held
/// to exactly 1 at the centre.
fn limb_polynomial(kelvin: f32) -> [Vec3f; DISC_LIMB_TERMS] {
    const N: usize = 201;
    let k = kelvin as f64;
    let t1 = k * (0.75 * (1.0 + 2.0 / 3.0f64)).powf(0.25);
    let mut out = [Vec3f::default(); DISC_LIMB_TERMS];
    for (c, &um) in STAR_CHANNEL_UM.iter().enumerate() {
        // normal equations of the weighted fit
        let mut a = [[0.0f64; DISC_LIMB_TERMS]; DISC_LIMB_TERMS];
        let mut b = [0.0f64; DISC_LIMB_TERMS];
        for i in 0..N {
            let mu = i as f64 / (N - 1) as f64;
            let t = k * (0.75 * (mu + 2.0 / 3.0)).powf(0.25);
            let target = planck_rel(um, t) / planck_rel(um, t1);
            let w = ((1.0 - mu * mu).sqrt() + 0.05).sqrt();
            let w2 = w * w;
            let powers: [f64; DISC_LIMB_TERMS] = std::array::from_fn(|j| mu.powi(j as i32));
            for r in 0..DISC_LIMB_TERMS {
                b[r] += w2 * powers[r] * target;
                for s in 0..DISC_LIMB_TERMS {
                    a[r][s] += w2 * powers[r] * powers[s];
                }
            }
        }
        let mut coef = solve(a, b);
        // exactly 1 at the centre
        let total: f64 = coef.iter().sum();
        coef[0] += 1.0 - total;
        for (j, v) in coef.iter().enumerate() {
            match c {
                0 => out[j].x = *v as f32,
                1 => out[j].y = *v as f32,
                _ => out[j].z = *v as f32,
            }
        }
    }
    out
}

/// `a x = b` by Gaussian elimination with partial pivoting (the limb fit's small symmetric system).
fn solve(mut a: [[f64; DISC_LIMB_TERMS]; DISC_LIMB_TERMS], mut b: [f64; DISC_LIMB_TERMS]) -> [f64; DISC_LIMB_TERMS] {
    let n = DISC_LIMB_TERMS;
    for col in 0..n {
        let pivot = (col..n).max_by(|&i, &j| a[i][col].abs().partial_cmp(&a[j][col].abs()).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(col);
        a.swap(col, pivot);
        b.swap(col, pivot);
        let p = a[col][col];
        if p.abs() < 1.0e-300 {
            continue;
        }
        for row in col + 1..n {
            let f = a[row][col] / p;
            for k in col..n {
                a[row][k] -= f * a[col][k];
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = [0.0f64; DISC_LIMB_TERMS];
    for row in (0..n).rev() {
        let mut s = b[row];
        for k in row + 1..n {
            s -= a[row][k] * x[k];
        }
        x[row] = if a[row][row].abs() > 1.0e-300 { s / a[row][row] } else { 0.0 };
    }
    x
}
