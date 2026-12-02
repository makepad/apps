//! The near buildings (plan hdri-buildings): a procedural kit round the viewer from a seed and `BuildingsParams`,
//! drawn from the true eye out to where the skyline's lots begin. Everything generated: no data files, meshes, textures.
//!
//! `lots.rs` the city (blocks, streets, lots, roof plant, signs); `trace.rs` the lattice walked per ray; `facade.rs` a
//! face at a point, the roofs; `relief.rs` what stands out of the foreground's faces; `street.rs` the ground; `life.rs`
//! the cars, lamp posts and people, and where the street trees stand.
//!
//! The street trees are the mesh carrier's (bush.rs `street_tree`: a plane, a lime), one source of plants with the
//! island's: a mesh scene round an eye (`with_trees`) drawn over the kit's map by the mesh pass (`trees_layer`), their
//! shade on the street and the walls through its sun maps and on the street's sky through its ground sky.
//!
//! Light: the sun with a shadow ray through the lattice, the sky per face less what the street's far side hides, the
//! street's bounce; glass mirrors the sky and the buildings by one ray; haze. A ray that misses meets the generator's
//! outside, its ground seated for the eye's height by the owner's storey rule (`seat`).
pub mod facade;
pub mod interior;
pub mod life;
pub mod lots;
pub mod relief;
pub mod street;
pub mod trace;

use makepad_draw::*;
use std::f32::consts::PI;

pub use lots::{City, Kind, Viewer};
use trace::{Face, Hit};

use crate::mesh_light::{GroundSky, SunMaps};
use crate::mesh_pass::{MeshLayer, MeshLight, MeshPassStats, MeshQuality};
use crate::mesh_scene::{Instance, MeshScene};
use crate::BuildingsParams;
use makepad_render_material::ibl::EnvMap;
use std::sync::{Arc, Mutex};

/// How far the kit reaches from the viewer (m): where the skyline's lots begin (decision 5).
pub const REACH_M: f32 = 560.0;
/// A texel a lamp post's model reaches is taken on a grid this many looks a side.
const LAMP_GRID: usize = 4;
/// The haze's extinction (1/m): a city's air, about 35 km of visual range.
const HAZE: f32 = 1.0 / 9000.0;
/// What the street's ground reflects on average, for the bounce onto the walls.
const STREET_BOUNCE: f32 = 0.16;
/// How far across the street a shopfront's light is followed (m): past it a front's spill is under a lux; it fades
/// out over the last SPILL_FADE_M.
const SPILL_M: f32 = 16.0;
const SPILL_FADE_M: f32 = 4.0;
/// How far along the street either side the spill's side rays look for fronts (m): about a shop's width.
const SPILL_ALONG_M: f32 = 7.0;

/// The sun as the kit receives it: toward it, its disc's radiance, the cosine of its radius.
#[derive(Clone, Copy, Debug)]
pub struct KitSun {
    pub dir: Vec3f,
    pub radiance: Vec3f,
    pub cos_radius: f32,
}

/// The kit, built once: the city and the light it is lit by.
pub struct Buildings {
    pub city: City,
    sun: Option<KitSun>,
    /// The sun's irradiance on a surface facing it.
    sun_e: Vec3f,
    /// The sky's irradiance (its upper half) on a surface facing +x, -x, +y, -y, +z, -z.
    sky_e: [Vec3f; 6],
    /// The height the outside's own ground was drawn from (m): its eye.
    env_eye: f32,
    /// The air's colour toward the horizon by azimuth (HAZE_BINS round from north): the sky's mean between 4 and 14
    /// degrees up and 20 degrees to either side, so a lit sign or a tower in the outside's skyline never streaks the haze.
    haze: Vec<Vec3f>,
    /// The kit's own lamps: the rooms', the shops' and the signs', and how far the evening has come.
    pub lamps: facade::Lamps,
    /// The red obstruction lights on the tall towers' roofs (points).
    beacons: Vec<Vec3f>,
    /// The beacons by the azimuth they stand at from the viewer's middle (BEACON_BINS round from north), each listed in
    /// every bin it can be seen in from within `beacon_near` of that middle, three texels of a 256 map either side.
    beacon_bins: Vec<Vec<u32>>,
    beacon_from: Vec3f,
    /// How far from `beacon_from` the eye may stand for the bins to hold (m).
    beacon_near: f32,
    /// The office kit's rooms behind the offices' glass (interior.rs), laid out once and shared by every kit.
    pub interiors: &'static interior::Interiors,
    /// `night_light`'s (empty by day).
    glow: Vec<[Vec3f; 2]>,
    glow_mean: [Vec3f; 2],
    street_l: Vec3f,
    /// The map's unit over the kit's own (`night::adaptation_at`, `in_map_unit`): the kit is lit and drawn in its own
    /// unit (its lamps absolute, its evening read from the sky's absolute light) and handed back in the map's, so its
    /// lamps are multiplied by the night's adaptation where they meet a twilight or night sky. 1 with an absolute
    /// outside (`new`).
    unit: f32,
    /// The street trees as a mesh scene round an eye (`with_trees`); none before.
    trees: Option<Trees>,
}

/// The street trees as the mesh carrier's (`Buildings::with_trees`): their scene, set down round `origin` (the kit's
/// point that is the scene's and the map's origin: the eye), what they leave of the sun on the ground and walls under
/// them (made for the kit's sun) and of the sky on the street, and the highest of their tops.
struct Trees {
    scene: Arc<MeshScene>,
    origin: Vec3f,
    sun: Option<Arc<SunMaps>>,
    sky: Option<Arc<GroundSky>>,
    top: f32,
}

/// How many seeds each species of street tree is drawn from, and how near (m, across the ground from the eye) a tree
/// takes its full leaves (bush.rs's NEAR_M: past it fewer, larger ones).
const TREE_SEEDS: u32 = 3;
const TREE_NEAR_M: f32 = 50.0;

/// The street trees' prototypes, built once and shared by every kit: per species (plane, lime), per seed, far then
/// near.
static TREE_PROTOTYPES: Mutex<Option<Vec<Arc<crate::mesh_scene::Prototype>>>> = Mutex::new(None);

fn tree_prototypes(run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Vec<Arc<crate::mesh_scene::Prototype>>> {
    if let Some(made) = TREE_PROTOTYPES.lock().ok().and_then(|m| m.clone()) {
        return Some(made);
    }
    let kinds = [crate::bush::StreetTree::Plane, crate::bush::StreetTree::Lime];
    let n = kinds.len() * TREE_SEEDS as usize * 2;
    let slots: Vec<Mutex<Option<crate::mesh_scene::Prototype>>> = (0..n).map(|_| Mutex::new(None)).collect();
    let make = |i: usize| crate::bush::street_tree(kinds[i / (2 * TREE_SEEDS as usize)], 1 + (i / 2) as u32 % TREE_SEEDS, i % 2 == 1);
    run(n, &|i| {
        if let Ok(mut slot) = slots[i].lock() {
            *slot = Some(make(i));
        }
    });
    if cancelled() {
        return None;
    }
    let made: Vec<_> = slots.into_iter().enumerate().map(|(i, slot)| slot.into_inner().ok().flatten().unwrap_or_else(|| make(i))).collect();
    let built = MeshScene::build_prototypes(made, &crate::bush::surface, run, cancelled)?;
    if let Ok(mut m) = TREE_PROTOTYPES.lock() {
        *m = Some(built.clone());
    }
    Some(built)
}

/// An obstruction light's intensity (cd, a low-intensity steady red, ICAO type B), in scene units (1 = 6690 cd/m2).
const BEACON_CD: f32 = 32.0 / 6690.0;
/// A tower carries them from this height (m).
const BEACON_FROM_M: f32 = 60.0;
const BEACON_BINS: usize = 512;
/// The eye may stand this far from the viewer's middle, beyond the viewer's own footprint, for the bins to hold (m).
const BEACON_NEAR_M: f32 = 30.0;
/// The widest texel the bins cover (rad): a 256 map's.
const BEACON_PIX: f32 = 2.0 * PI / 256.0;

const HAZE_BINS: usize = 72;

/// The index of an axis-aligned normal in `sky_e`.
fn face_index(n: Vec3f) -> usize {
    if n.x > 0.5 {
        0
    } else if n.x < -0.5 {
        1
    } else if n.y > 0.5 {
        2
    } else if n.y < -0.5 {
        3
    } else if n.z > 0.5 {
        4
    } else {
        5
    }
}

impl Buildings {
    /// The kit for `p` round `viewer`'s building, lit by the outside `sky` (radiance along a direction, its sun
    /// left out) and `sun`; `env_eye` the height the outside's ground was drawn from.
    pub fn new(p: &BuildingsParams, viewer: Option<Viewer>, sun: Option<KitSun>, env_eye: f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Buildings {
        Buildings::new_in(p, viewer, sun, env_eye, REACH_M, sky)
    }

    /// [`Self::new`] for an outside in the generator's map unit (`night::adaptation`: twilight and night lifted by
    /// the night's adaptation, the Env's sky as it is drawn), with the true sun `sun_elevation_deg` degrees up: one
    /// unit for the night. The kit is built from that sky and sun brought back to its own unit (over
    /// `night::adaptation_at`), so its evening is read from the sky's real light, and `view` hands its radiance back in
    /// the map's unit: the sky it shows and lights with is the map's again, and its absolute lamps (the rooms', the
    /// shops', the signs', the street's and the beacons') come out multiplied by the adaptation. By day the adaptation
    /// is 1 and this is `new`. The kit reaches `reach` metres from the viewer (REACH_M for `new`).
    pub fn in_map_unit(p: &BuildingsParams, viewer: Option<Viewer>, sun: Option<KitSun>, env_eye: f32, reach: f32, sky: &dyn Fn(Vec3f) -> Vec3f, sun_elevation_deg: f32) -> Buildings {
        let unit = crate::night::adaptation_at(sun_elevation_deg);
        if unit == 1.0 {
            return Buildings::new_in(p, viewer, sun, env_eye, reach, sky);
        }
        let sun = sun.map(|s| KitSun { radiance: s.radiance / unit, ..s });
        let mut b = Buildings::new_in(p, viewer, sun, env_eye, reach, &|d| sky(d) / unit);
        b.unit = unit;
        b
    }

    fn new_in(p: &BuildingsParams, viewer: Option<Viewer>, sun: Option<KitSun>, env_eye: f32, reach: f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Buildings {
        let city = City::new(p, viewer, reach);
        // the sky's irradiance on the six faces, its upper half only (the ground under it is the kit's own)
        let (w, h) = (96usize, 24usize);
        let mut sky_e = [Vec3f::default(); 6];
        let normals = [vec3f(1.0, 0.0, 0.0), vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, -1.0, 0.0), vec3f(0.0, 0.0, 1.0), vec3f(0.0, 0.0, -1.0)];
        for j in 0..h {
            let theta = 0.5 * PI * (j as f32 + 0.5) / h as f32;
            let dw = (2.0 * PI / w as f32) * (0.5 * PI / h as f32) * theta.sin();
            for i in 0..w {
                let phi = 2.0 * PI * (i as f32 + 0.5) / w as f32;
                let d = vec3f(theta.sin() * phi.sin(), theta.cos(), -theta.sin() * phi.cos());
                let l = sky(d);
                for (e, n) in sky_e.iter_mut().zip(normals) {
                    let c = d.dot(n);
                    if c > 0.0 {
                        *e += l * (c * dw);
                    }
                }
            }
        }
        let sun_e = sun.map_or(Vec3f::default(), |s| s.radiance * (2.0 * PI * (1.0 - s.cos_radius)));
        let ring: Vec<Vec3f> = (0..HAZE_BINS * 4)
            .map(|i| {
                let phi = 2.0 * PI * (i as f32 + 0.5) / (HAZE_BINS * 4) as f32;
                (0..6).map(|k| {
                    let e = (4.0 + 2.0 * k as f32).to_radians();
                    sky(vec3f(e.cos() * phi.sin(), e.sin(), -e.cos() * phi.cos()))
                }).fold(Vec3f::default(), |a, b| a + b) / 6.0
            })
            .collect();
        let spread = 2 * 4 * HAZE_BINS * 20 / 360 / 2;
        let haze = (0..HAZE_BINS)
            .map(|b| {
                let c = (b * 4 + 2) as i32;
                let n = (2 * spread + 1) as f32;
                (-(spread as i32)..=spread as i32).map(|k| ring[(c + k).rem_euclid((HAZE_BINS * 4) as i32) as usize]).fold(Vec3f::default(), |a, b| a + b) / n
            })
            .collect();
        // the evening: how much light the sky gives a level surface, from about 2000 lux (none of the lamps the
        // evening lights yet) down to 20 lux (night), on a log scale; the sky's alone, so a moon does not hold the
        // evening off
        let e = sky_e[2];
        let e = (0.2126 * e.x + 0.7152 * e.y + 0.0722 * e.z).max(1.0e-9);
        let x = ((0.3f32.ln() - e.ln()) / (0.3f32 / 0.003).ln()).clamp(0.0, 1.0);
        let lamps = facade::Lamps::new(city.lit, x * x * (3.0 - 2.0 * x), city.seed);
        // a red light at two opposite corners of each tall tower's roof, 0.4 m over its parapet, on most of them
        let mut beacons = Vec::new();
        for q in city.parts.iter().filter(|q| q.role == lots::Role::Body && q.hi.y >= BEACON_FROM_M) {
            if crate::patterns::h01(crate::noise::hash3_u32((q.lo.x * 4.0) as i32, (q.lo.z * 4.0) as i32, 91, city.seed), 1) < 0.75 {
                let y = q.hi.y + 0.4;
                beacons.push(vec3f(q.lo.x + 0.3, y, q.lo.z + 0.3));
                beacons.push(vec3f(q.hi.x - 0.3, y, q.hi.z - 0.3));
            }
        }
        // and one at the tip of each antenna mast, of each crane's tower head and jib
        for q in city.parts.iter() {
            match (q.role, q.var) {
                (lots::Role::Pole | lots::Role::Mast, 1) => beacons.push(vec3f(0.5 * (q.lo.x + q.hi.x), q.hi.y + 0.15, 0.5 * (q.lo.z + q.hi.z))),
                (lots::Role::Jib, 1 | 2) => beacons.push(vec3f(if q.var == 1 { q.hi.x } else { q.lo.x }, q.hi.y + 0.15, 0.5 * (q.lo.z + q.hi.z))),
                _ => {}
            }
        }
        // (they burn from dusk to dawn: none by day)
        if lamps.night <= 0.0 {
            beacons.clear();
        }
        let beacon_from = viewer.map_or(Vec3f::default(), |v| vec3f(0.5 * (v.lo.0 + v.hi.0), 0.0, 0.5 * (v.lo.1 + v.hi.1)));
        let near = viewer.map_or(0.0, |v| 0.5 * ((v.hi.0 - v.lo.0).powi(2) + (v.hi.1 - v.lo.1).powi(2)).sqrt()) + BEACON_NEAR_M;
        let mut beacon_bins = vec![Vec::new(); BEACON_BINS];
        for (k, b) in beacons.iter().enumerate() {
            let (dx, dz) = (b.x - beacon_from.x, b.z - beacon_from.z);
            let dist = (dx * dx + dz * dz).sqrt();
            let spread = if dist > near { (near / dist).asin() + 3.0 * BEACON_PIX } else { PI };
            let a = dx.atan2(-dz);
            let n = (spread / (2.0 * PI) * BEACON_BINS as f32).ceil() as i32 + 1;
            let c = ((a / (2.0 * PI)).rem_euclid(1.0) * BEACON_BINS as f32) as i32;
            for i in (c - n)..=(c + n).min(c - n + BEACON_BINS as i32 - 1) {
                beacon_bins[i.rem_euclid(BEACON_BINS as i32) as usize].push(k as u32);
            }
        }
        let mut b = Buildings { city, sun: None, sun_e: Vec3f::default(), sky_e: [Vec3f::default(); 6], env_eye: env_eye.max(0.1), haze, lamps, beacons, beacon_bins, beacon_from, beacon_near: near, interiors: interior::Interiors::shared(), glow: Vec::new(), glow_mean: [Vec3f::default(); 2], street_l: Vec3f::default(), unit: 1.0, trees: None };
        if b.lamps.night > 0.0 || b.lamps.street.x > 0.0 {
            b.night_light();
        }
        (b.sun, b.sun_e, b.sky_e) = (sun, sun_e, sky_e);
        b
    }

    /// `night_wall`'s light, measured once in the dark (the lamps alone, nothing thrown across yet) by the kit's own
    /// shading at a storey or two's footprint: each style's mean radiance over its ground storey and its storeys above
    /// (on its faces that front the open, not its party walls), their mean over the city by their area, and the open
    /// ground's round the viewer (a point every half lamp step, under no building).
    #[inline(never)]
    fn night_light(&mut self) {
        let city = &self.city;
        let none = |_: Vec3f| Vec3f::default();
        // (a part of each style to measure, on the street where it has one; each style's walls' area over its parts)
        let (mut rep, mut area) = (vec![u32::MAX; city.styles.len()], vec![[0.0f32; 2]; city.styles.len()]);
        for (k, q) in city.parts.iter().enumerate() {
            if !matches!(q.role, lots::Role::Body | lots::Role::Podium | lots::Role::Viewer) {
                continue;
            }
            let (s, w) = (q.style as usize, 2.0 * (q.hi.x - q.lo.x + q.hi.z - q.lo.z));
            let g = if q.lo.y < 0.5 { city.styles[s].ground } else { q.lo.y };
            area[s][0] += w * (g - q.lo.y);
            area[s][1] += w * (q.hi.y - q.parapet - g).max(0.0);
            let r = &mut rep[s];
            if q.hi.y - q.lo.y > 3.0 && (*r == u32::MAX || q.lo.y < 0.5 && city.parts[*r as usize].lo.y >= 0.5) {
                *r = k as u32;
            }
        }
        let mut glow = vec![[Vec3f::default(); 2]; city.styles.len()];
        let mut sum = [Vec3f::default(), Vec3f::default(), vec3f(1.0e-6, 0.0, 0.0), vec3f(1.0e-6, 0.0, 0.0)];
        // (a kit reaching past REACH_M round a roof over a low district, `NearCity::reach`: its styles past REACH_M are
        // masses under a texel's light across a street, whose glow no wall reads (`night_wall` reads a detailed wall's
        // across its own street, a mass's from the district's mean), so they are not measured and the mean is the
        // inner district's)
        let far = |k: u32| {
            let q = &city.parts[k as usize];
            let (mx, mz) = (0.5 * (q.lo.x + q.hi.x), 0.5 * (q.lo.z + q.hi.z));
            city.reach > REACH_M && mx * mx + mz * mz > REACH_M * REACH_M
        };
        for (s, &k) in rep.iter().enumerate().filter(|r| *r.1 != u32::MAX && !far(*r.1)) {
            let (q, st) = (&city.parts[k as usize], &city.styles[s]);
            let ground = if q.lo.y < 0.5 { st.ground } else { 0.0 };
            let roof = (q.hi.y - q.parapet).max(ground + 1.0);
            // (the foreground's styles on every open face, the rest on two, at three places along each)
            let (mut g, mut nf) = ([Vec3f::default(); 2], 0.0);
            for (f, _) in [(1.0f32, 1u8), (2.0, 4), (-1.0, 2), (-2.0, 8)].into_iter().filter(|f| q.party & f.1 == 0 || q.party & 15 == 15).take(if st.detail { 4 } else { 2 }) {
                nf += 6.0;
                let n = if f.abs() < 1.5 { vec3f(f, 0.0, 0.0) } else { vec3f(0.0, 0.0, 0.5 * f) };
                for a in [0.2, 0.5, 0.8] {
                    let at = |y: f32, foot: f32| {
                        let p = vec3f(if n.x != 0.0 { if n.x > 0.0 { q.hi.x } else { q.lo.x } } else { lots::mix(q.lo.x, q.hi.x, a) }, y, if n.z != 0.0 { if n.z > 0.0 { q.hi.z } else { q.lo.z } } else { lots::mix(q.lo.z, q.hi.z, a) });
                        self.radiance_of(p + n, -n, foot, 0.0, false, y, &none, (f32::INFINITY, Some(Hit { t: 1.0, p, n, part: k, face: Face::Side, var: 0 })))
                    };
                    g[1] += at(lots::mix(ground, roof, 0.3), 2.0 * st.storey) + at(lots::mix(ground, roof, 0.7), 2.0 * st.storey);
                    // (a style without a ground storey of its own takes its upper storeys' for it)
                    g[0] += if ground > 0.0 { at(0.5 * ground, ground) * 2.0 } else { Vec3f::default() };
                }
            }
            let g = [if ground > 0.0 { g[0] } else { g[1] } / nf, g[1] / nf];
            for b in 0..2 {
                sum[b] += g[b] * area[s][b];
                sum[b + 2].x += area[s][b];
            }
            glow[s] = g;
        }
        let (up, (mut l, mut nl)) = (vec3f(0.0, 1.0, 0.0), (Vec3f::default(), 0.0f32));
        for i in -9..=9 {
            for j in -9..=9 {
                // (open where nothing built stands over it: a ray from above meets the ground first)
                let p = self.beacon_from + vec3f(i as f32, 0.0, j as f32) * (0.5 * street::LAMP_STEP);
                if city.trace_built(p + up * 1.0e3, -up, 1.0e3 - 0.05).is_none() {
                    l += self.radiance_of(p + up * 10.0, -up, 0.1, 0.0, false, 10.0, &none, (10.0, None));
                    nl += 1.0;
                }
            }
        }
        (self.glow, self.glow_mean, self.street_l) = (glow, [sum[0] / sum[2].x, sum[1] / sum[3].x], l / nl.max(1.0));
    }

    /// The light a wall at `p` facing `n` takes at night from across the street (`night_light`'s), each a parallel
    /// rectangle's view factor: the building at the far side's foot (a ray to it) foot to roof, its neighbours, a taller
    /// one behind it over its roof, the district's mean far side past them, the street (a strip). A mass's wall: the
    /// district's mean canyon. From above `p` and from below it (the far side split at its height, the street).
    #[inline(never)]
    fn night_wall(&self, p: Vec3f, n: Vec3f, detail: bool) -> (Vec3f, Vec3f) {
        if self.glow.is_empty() {
            return Default::default();
        }
        let (y, c, up, ta) = (p.y.max(0.0), &self.city, vec3f(0.0, 1.0, 0.0), vec3f(n.z, 0.0, -n.x));
        let w0 = c.street + 2.0 * c.pave;
        let built = |q: &lots::Part| matches!(q.role, lots::Role::Body | lots::Role::Podium | lots::Role::Viewer);
        // (a part's near face's distance: past the wall's own relief, not a lower neighbour against it)
        let near = |q: &lots::Part| ((if n.x + n.z > 0.0 { q.lo } else { q.hi }) - p).dot(n);
        let meet = |d: Vec3f| {
            let mut o = p + n * 0.05;
            while let Some(h) = c.trace_built(o, d, 4.0 * c.reach) {
                if built(&c.parts[h.part as usize]) && near(&c.parts[h.part as usize]) > 3.0 {
                    return Some(h);
                }
                o = h.p + d * 0.01;
            }
            None
        };
        // a part across: its near face's distance and its span along the face (to the right seen from outside)
        let at = |q: &lots::Part| {
            let (s0, s1) = ((q.lo - p).dot(ta), (q.hi - p).dot(ta));
            (near(q).max(0.05), (s0.min(s1), s0.max(s1)))
        };
        // (each a plane's distance, a span along, three heights and the light between them: the parts across from the
        // height each shows from, the district's mean either side)
        let mut e = [None; 6];
        let own = |k: u32, from: f32| {
            let q = &c.parts[k as usize];
            let (w, a) = at(q);
            let h0 = from.max(q.lo.y);
            let h1 = (if q.lo.y < 0.5 { c.styles[q.style as usize].ground } else { 0.0 }).max(h0);
            Some((w, a, [h0, h1, q.hi.y.max(h1)], self.glow[q.style as usize]))
        };
        let (mut w, mut span) = (w0, if detail { (-1.0e4, 1.0e4) } else { (0.0, 0.0) });
        if let Some(h) = if detail { [w0 + 1.0, 2.0 * w0 + 1.0].into_iter().find_map(|d| meet((n * d + up * (1.0 - y).min(0.0)).normalize())).or_else(|| meet(n)) } else { None } {
            let q = &c.parts[h.part as usize];
            (w, span, e[0]) = (at(q).0, at(q).1, own(h.part, 0.0));
            // (its neighbours: a level ray from a metre inside it at either end, a metre over its foot)
            for (k, s) in [(1, -1.0f32), (2, 1.0)] {
                let o = p + ta * (if s > 0.0 { span.1 } else { span.0 } - 0.1 * s) + n * (w + 1.0) + up * (q.lo.y + 1.0 - p.y);
                if let Some(g) = if q.party != 0 { c.trace_built(o, ta * s, 1.3) } else { None }.filter(|g| built(&c.parts[g.part as usize]) && c.parts[g.part as usize].style != q.style) {
                    let sp = at(&c.parts[g.part as usize]).1;
                    (span, e[k]) = ((span.0.min(sp.0), span.1.max(sp.1)), own(g.part, 0.0));
                }
            }
            // (a taller one in its block behind it, past its roof's plant: what a ray over its roof's edge meets, under
            // the edge hidden)
            let top = c.cell_x(h.p.x).zip(c.cell_z(h.p.z)).map_or(0.0, |(i, j)| c.cells[j * c.columns() + i].top);
            if let Some(g) = if top > q.hi.y + 6.0 { meet((n * w + up * ((q.hi.y + 0.3).max(y) - y)).normalize()) } else { None }.filter(|g| g.part != h.part) {
                e[3] = own(g.part, y + (q.hi.y - y) * at(&c.parts[g.part as usize]).0 / w);
            }
        }
        let hd = [0.0, 4.5, c.mean_h.max(4.5)];
        (e[4], e[5]) = (Some((w, (-1.0e4, span.0), hd, self.glow_mean)), Some((w, (span.1, 1.0e4), hd, self.glow_mean)));
        // (2 pi times the view factor of a rectangle from the foot of the normal to (a, b) on a plane w off, b a
        // height; odd in both)
        let f = |w: f32, a: f32, b: f32| {
            let (x, z) = (a / w, (b - y) / w);
            let (sx, sz) = ((1.0 + x * x).sqrt(), (1.0 + z * z).sqrt());
            x / sx * (z / sx).atan() + z / sz * (x / sz).atan()
        };
        // (the part over y: f is 0 at b = y and rises with b, so a height under y counts as y)
        let far = e.iter().flatten().fold([Vec3f::default(); 2], |l, &(w, a, hs, g)| {
            let c = hs.map(|b| f(w, a.1, b) - f(w, a.0, b));
            let o = [0, 1, 2].map(|i| c[i] * (hs[i] > y) as i32 as f32);
            [l[0] + g[0] * (c[1] - c[0]) + g[1] * (c[2] - c[1]), l[1] + g[0] * (o[1] - o[0]) + g[1] * (o[2] - o[1])]
        });
        (far[1] * 0.5, (far[0] - far[1]) * 0.5 + self.street_l * (0.5 * PI * (1.0 - y / (y * y + w * w).sqrt())))
    }

    /// The outside's direction for a ray from height `y` along `d` that the kit lets through: below the horizon the
    /// ground there lies where the outside's own eye sees it at the same distance (the storey rule: the ground drops
    /// away with the eye; the skyline above the horizon keeps its own perspective).
    pub fn seat(&self, y: f32, d: Vec3f) -> Vec3f {
        if d.y >= 0.0 || y <= self.env_eye {
            return d;
        }
        let hl = (d.x * d.x + d.z * d.z).sqrt().max(1.0e-6);
        let t = -d.y / hl * self.env_eye / y;
        vec3f(d.x / hl, -t, d.z / hl).normalize()
    }

    /// The height the outside's ground was drawn from (m), once it is known after the kit was built (a roof's skyline
    /// strip, handed in after the map: its own eye, `SkylineBand::eye_m`).
    pub fn set_env_eye(&mut self, env_eye: f32) {
        self.env_eye = env_eye.max(0.1);
    }

    /// What the eye at `o` (the kit's frame: x east, y up from the street, z south) sees along `d` (unit) at an
    /// angular footprint `pix` (radians a texel spans); `sky` is the outside along a direction (in the map's unit for a
    /// kit made `in_map_unit`, as the radiance returned).
    ///
    /// Silhouettes are filtered: four rays on a rotated grid in the texel; where all meet the same face of the same
    /// part (or the street, or the outside) the texel is shaded once along its middle, else the four's mean.
    pub fn view(&self, o: Vec3f, d: Vec3f, pix: f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        self.view_spread(o, d, pix, pix, sky)
    }

    /// [`Self::view`], the beacons' light spread over `spread` radians (no less than `pix`): the cell a sparse lookup
    /// stands for (a room's daylight looks), so a look that meets a beacon takes its share of that cell.
    pub fn view_spread(&self, o: Vec3f, d: Vec3f, pix: f32, spread: f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        if self.unit == 1.0 {
            return self.view_own(o, d, pix, spread, sky);
        }
        // (in the kit's own unit, and back: the outside's light as it was, the kit's lamps times the adaptation)
        let unit = self.unit;
        self.view_own(o, d, pix, spread, &|v| sky(v) / unit) * unit
    }

    /// `view` in the kit's own unit.
    fn view_own(&self, o: Vec3f, d: Vec3f, pix: f32, spread: f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        let e1 = Vec3f::cross(d, if d.y.abs() < 0.99 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) }).normalize();
        let e2 = Vec3f::cross(e1, d);
        let subs = [(0.125f32, 0.375f32), (-0.375, 0.125), (-0.125, -0.375), (0.375, -0.125)].map(|(a, b)| (d + e1 * (a * pix) + e2 * (b * pix)).normalize());
        let keys = subs.map(|s| self.what(o, s));
        let lamp = |k: (u32, u32)| k.0 < u32::MAX - 1 && self.city.parts[k.0 as usize].role == lots::Role::Lamp;
        let rgb = if keys.iter().any(|&k| lamp(k)) {
            // a lamp post: the road scenes' model, its pole thinner than a texel from a storey up, taken on a finer grid
            // (LAMP_GRID a side) as the road's lamps are, so it stays a line and never breaks into dashes
            let n = LAMP_GRID;
            let mut sum = Vec3f::default();
            for i in 0..n {
                for j in 0..n {
                    let (a, b) = ((i as f32 + 0.5) / n as f32 - 0.5, (j as f32 + 0.5) / n as f32 - 0.5);
                    sum += self.radiance(o, (d + e1 * (a * pix) + e2 * (b * pix)).normalize(), pix / n as f32, 0.0, true, o.y, sky);
                }
            }
            sum * (1.0 / (n * n) as f32)
        } else if keys.iter().all(|&k| k == keys[0]) {
            // the middle meets what the four met: that part alone is tested (no fifth walk), the street or the
            // outside not at all
            let ground_t = if d.y < 0.0 { -o.y / d.y } else { f32::INFINITY };
            let tmax = ground_t.min(4.0 * self.city.reach);
            let hit = if keys[0].0 < u32::MAX - 1 { self.city.trace_part(keys[0].0, o, d, tmax).or_else(|| self.city.trace(o, d, tmax)) } else { None };
            self.radiance_of(o, d, pix, 0.0, true, o.y, sky, (ground_t, hit))
        } else {
            subs.iter().fold(Vec3f::default(), |a, &s| a + self.radiance(o, s, 0.5 * pix, 0.0, true, o.y, sky)) * 0.25
        };
        rgb + self.beacons_at(o, d, spread)
    }

    /// The obstruction lights seen along `d` from `o`: each a point of BEACON_CD, its light spread over the texels
    /// round it by a Gaussian of 0.6 texel (its energy kept at any distance, as the skyline's beacon core), unless a
    /// building stands in front of it.
    fn beacons_at(&self, o: Vec3f, d: Vec3f, pix: f32) -> Vec3f {
        if self.beacons.is_empty() {
            return Vec3f::default();
        }
        // the bin the ray's azimuth falls in, where the eye is near the viewer's middle and the texel no wider than the
        // bins allow for; else every beacon
        let (ox, oz) = (o.x - self.beacon_from.x, o.z - self.beacon_from.z);
        let all = ox * ox + oz * oz > self.beacon_near * self.beacon_near || pix > BEACON_PIX || d.y.abs() > 0.99;
        let bin = ((d.x.atan2(-d.z) / (2.0 * PI)).rem_euclid(1.0) * BEACON_BINS as f32) as usize % BEACON_BINS;
        let list: &mut dyn Iterator<Item = &Vec3f> = if all { &mut self.beacons.iter() } else { &mut self.beacon_bins[bin].iter().map(|&k| &self.beacons[k as usize]) };
        let mut e = 0.0f32;
        for &b in list {
            let v = b - o;
            let t = v.dot(d);
            if t <= 0.0 {
                continue;
            }
            let w = v - d * t;
            let q2 = w.dot(w) / (t * pix).powi(2);
            if q2 > 9.0 {
                continue;
            }
            let dist = v.length();
            if self.city.blocked(o, v / dist, dist - 0.5) {
                continue;
            }
            let sigma2 = 0.36;
            e += BEACON_CD / (dist * dist * pix * pix) * (-q2 / (2.0 * sigma2)).exp() / (2.0 * PI * sigma2) * (-(dist * HAZE)).exp();
        }
        vec3f(1.0, 0.06, 0.02) * (e / 0.2574)
    }

    /// The street trees round the eye `origin` (the kit's frame: the point the map is drawn from, `trees_layer`) as the
    /// mesh carrier's (bush.rs `street_tree`, a plane or a lime as `City::trees` says), each stretched to its pit's crown
    /// and height, full leaves within TREE_NEAR_M: their scene, its sun maps for the kit's sun and its ground sky, over
    /// `run`'s workers (the prototypes once for every kit). The kit as it was once `cancelled`.
    pub fn with_trees(mut self, origin: Vec3f, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Buildings {
        if self.city.trees.is_empty() {
            return self;
        }
        let Some(prototypes) = tree_prototypes(run, cancelled) else { return self };
        let (h, w) = (crate::bush::STREET_TREE_H, crate::bush::STREET_TREE_CROWN);
        let instances = self
            .city
            .trees
            .iter()
            .map(|t| {
                let kind = match t.kind {
                    crate::bush::StreetTree::Plane => 0,
                    crate::bush::StreetTree::Lime => 1,
                };
                let near = ((t.foot.x - origin.x).powi(2) + (t.foot.z - origin.z).powi(2)).sqrt() < TREE_NEAR_M;
                let k = (kind * TREE_SEEDS + t.seed % TREE_SEEDS) * 2 + near as u32;
                let yaw = crate::patterns::h01(t.seed, 21) * 2.0 * PI;
                let across = 2.3 * t.r / w;
                Instance::standing(k, t.foot - origin, yaw, 0.0, 0.0, 1.0, t.seed).stretched(vec3f(across, t.top / h, across))
            })
            .collect();
        let ground = -origin.y;
        let Some(scene) = MeshScene::of_built(prototypes, instances, Arc::new(crate::bush::surface), run, cancelled) else { return self };
        let scene = Arc::new(scene.with_ground(Arc::new(move |_, _| ground)));
        let sun = self.sun.and_then(|s| scene.sun_maps(s.dir, false, run, cancelled));
        let sky = scene.ground_sky(false, run, cancelled);
        if cancelled() {
            return self;
        }
        let top = self.city.trees.iter().fold(0.0f32, |m, t| m.max(t.top));
        self.trees = Some(Trees { scene, origin, sun, sky, top });
        self
    }

    /// The street trees (`with_trees`) drawn over `map`, the kit's view from their origin (the eye) at the turn
    /// `rotation_deg` (as `HdriParams::rotation_deg` turns a map), by the mesh pass (mesh_pass.rs) at `quality`, under the
    /// kit's own light in the map's unit: its sun through its lattice (the buildings' shade) and the trees' sun maps, its
    /// lamps, its haze. What stands nearer along a look than a tree (a building, a car, a lamp post: the kit's trace from
    /// the eye at the texel's middle) and what `covered` says hides the map (a roof's own deck and parapet round the
    /// eye) is left as the map has it. None without trees, and once `cancelled`.
    #[allow(clippy::too_many_arguments)]
    pub fn trees_layer(&self, map: &EnvMap, rotation_deg: f32, quality: MeshQuality, covered: &(dyn Fn(Vec3f) -> bool + Sync), run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(MeshLayer, MeshPassStats)> {
        let trees = self.trees.as_ref()?;
        let o = trees.origin;
        let unit = self.unit;
        let key = self.sun.filter(|s| s.dir.y > -0.02).map(|s| (s.dir, self.sun_e * unit));
        let key_reach = self.sun.map_or(0.0, |s| 1.5 * s.cos_radius.clamp(-1.0, 1.0).acos()).max(3.0 * crate::floor::KEY_DISC);
        let blocked = |p: Vec3f, to: Vec3f| self.city.blocked(p + o + to * 0.02, to, 3000.0);
        let nearer = |_: Vec3f, _: f32| false;
        let hides = |_: Vec3f, _: f32| 0.0;
        let behind = |d: Vec3f| {
            if covered(d) {
                return 0.0;
            }
            let ground_t = if d.y < 0.0 { -o.y / d.y } else { f32::INFINITY };
            match self.city.trace(o, d, ground_t.min(4.0 * self.city.reach)) {
                Some(h) if !self.city.is_viewer(h.part) => h.t,
                _ => f32::INFINITY,
            }
        };
        let lamps = |p: Vec3f, n: Vec3f| if self.lamps.street.x > 0.0 { self.lamps.street * (street::lamp_light(&self.city, p + o, n) * unit) } else { Vec3f::default() };
        let emit = |_: &crate::mesh_scene::SurfacePoint| Vec3f::default();
        let air = |d: Vec3f, dist: f32| {
            let k = (-(dist * HAZE)).exp();
            (Vec3f::all(k), self.haze_toward(d) * ((1.0 - k) * unit))
        };
        let light = MeshLight {
            key,
            disc: crate::floor::KEY_DISC,
            key_reach,
            eye: o.y,
            ground: true,
            rotation_deg,
            blocked: &blocked,
            nearer: &nearer,
            hides: &hides,
            behind: &behind,
            lamps: &lamps,
            emit: &emit,
            mirror_faces: false,
            air: &air,
            sun: trees.sun.as_deref().filter(|sun| key.is_some_and(|(k, _)| sun.key().dot(k) > 1.0 - 1.0e-6)),
            looks_key: None,
        };
        let (stats, layer) = crate::mesh_pass::draw(&trees.scene, &light, map, quality, run, cancelled);
        layer.map(|layer| (layer, stats))
    }

    /// The share of the sun the street trees leave at `p` (the kit's frame; a footprint of half-extents `a`, `b` round
    /// it): on the street their sun maps over the footprint (a crown's shade as soft as its penumbra), elsewhere (a wall,
    /// a car) a look through them toward the sun; 1 without trees and over the highest of them.
    fn trees_pass(&self, p: Vec3f, a: Vec3f, b: Vec3f) -> f32 {
        let (Some(trees), Some(s)) = (&self.trees, self.sun) else { return 1.0 };
        if p.y > trees.top + 0.5 {
            return 1.0;
        }
        let q = p - trees.origin;
        match &trees.sun {
            Some(maps) if p.y < 0.1 => maps.kept(q, (a, b), [crate::floor::KEY_DISC, 0.0])[0],
            sun => {
                let k = trees.scene.transmit(q, s.dir, f32::INFINITY, None, crate::floor::KEY_DISC, sun.as_deref());
                0.2126 * k.x + 0.7152 * k.y + 0.0722 * k.z
            }
        }
    }

    /// The share of the street's sky the street trees leave at the ground's `p` over a footprint `wide` (their ground
    /// sky); 1 without them.
    fn trees_sky(&self, p: Vec3f, wide: f32) -> f32 {
        match &self.trees {
            Some(Trees { scene, origin, sky: Some(sky), .. }) => 1.0 - sky.hidden(scene, p - *origin, vec3f(0.0, 1.0, 0.0), wide).0,
            _ => 1.0,
        }
    }

    /// The air's colour toward the horizon along `d`'s azimuth (the haze's bins).
    fn haze_toward(&self, d: Vec3f) -> Vec3f {
        let a = (d.x.atan2(-d.z) / (2.0 * PI)).rem_euclid(1.0) * HAZE_BINS as f32 - 0.5;
        let (i, f) = (a.floor(), a - a.floor());
        let bin = |i: f32| self.haze[(i as i32).rem_euclid(HAZE_BINS as i32) as usize];
        bin(i) * (1.0 - f) + bin(i + 1.0) * f
    }

    /// What a ray meets, as a key: a part and its face's normal, the street, or the outside.
    fn what(&self, o: Vec3f, d: Vec3f) -> (u32, u32) {
        let ground_t = if d.y < 0.0 { -o.y / d.y } else { f32::INFINITY };
        match self.city.trace(o, d, ground_t.min(4.0 * self.city.reach)) {
            // (a 45-degree cut corner its own face)
            Some(h) => {
                let f = if h.n.x.abs() > 0.5 && (h.n.x.abs() - h.n.z.abs()).abs() < 1.0e-3 { 6 + (h.n.x > 0.0) as u32 + 2 * (h.n.z > 0.0) as u32 } else { face_index(h.n) as u32 };
                (h.part, ((f * 8 + h.face as u32) << 8) | h.var as u32)
            }
            None if ground_t.is_finite() => {
                let p = o + d * ground_t;
                (u32::MAX - 1, (p.x * p.x + p.z * p.z > self.city.reach * self.city.reach) as u32)
            }
            None => (u32::MAX, 0),
        }
    }

    /// The radiance along a ray from `o` that has come `t0` metres already (its footprint grows from there);
    /// `mirror`: glass met mirrors the kit by one more ray (a mirrored ray's glass mirrors the outside only);
    /// `seat_y`: the height the outside is seated from (the eye's, a mirror's; a ray going on past a railing keeps
    /// the one it came with).
    #[allow(clippy::too_many_arguments)]
    fn radiance(&self, o: Vec3f, d: Vec3f, pix: f32, t0: f32, mirror: bool, seat_y: f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        let ground_t = if d.y < 0.0 { -o.y / d.y } else { f32::INFINITY };
        let hit = self.city.trace(o, d, ground_t.min(4.0 * self.city.reach));
        self.radiance_of(o, d, pix, t0, mirror, seat_y, sky, (ground_t, hit))
    }

    /// `radiance` with the ray's ground distance and what it meets already found.
    #[allow(clippy::too_many_arguments)]
    fn radiance_of(&self, o: Vec3f, d: Vec3f, pix: f32, t0: f32, mirror: bool, seat_y: f32, sky: &dyn Fn(Vec3f) -> Vec3f, (ground_t, hit): (f32, Option<Hit>)) -> Vec3f {
        let (rgb, t) = match hit {
            Some(h) => (self.shade(&h, d, pix, t0, mirror, seat_y, sky), h.t),
            None if ground_t.is_finite() => {
                let p = o + d * ground_t;
                if p.x * p.x + p.z * p.z > self.city.reach * self.city.reach {
                    return sky(self.seat(seat_y, d));
                }
                (self.ground(p, d, ground_t + t0, pix, mirror, sky), ground_t)
            }
            None => return sky(self.seat(seat_y, d)),
        };
        // haze: the near air between, toward the horizon's own colour in the ray's direction
        let k = (-(t * HAZE)).exp();
        if k > 0.999 {
            return rgb;
        }
        rgb * k + self.haze_toward(d) * (1.0 - k)
    }

    /// How much of the sun reaches the texel's footprint round `p` (a surface facing `n`; `a`, `b` the footprint's
    /// half extents on it), times the cosine: four shadow rays on a rotated grid over the footprint (one on a mirrored
    /// ray, `soft` false), so a shadow's edge is filtered as the silhouettes are, and what the street trees leave of it
    /// (`trees_pass`).
    fn sunlit(&self, p: Vec3f, n: Vec3f, a: Vec3f, b: Vec3f, soft: bool) -> f32 {
        match self.sun {
            Some(s) if s.dir.dot(n) > 0.0 && s.dir.y > -0.02 => {
                let q = p + n * 0.02;
                let lit = if soft {
                    [(0.25f32, 0.75f32), (-0.75, 0.25), (-0.25, -0.75), (0.75, -0.25)].iter().filter(|(u, v)| !self.city.blocked(q + a * *u + b * *v, s.dir, 3000.0)).count() as f32 * 0.25
                } else if self.city.blocked(q, s.dir, 3000.0) {
                    0.0
                } else {
                    1.0
                };
                if lit > 0.0 {
                    lit * self.trees_pass(q, a, b) * s.dir.dot(n)
                } else {
                    0.0
                }
            }
            _ => 0.0,
        }
    }

    /// The light falling on a vertical face (normal `n`) at height `y`: the sky above what the street's far side
    /// hides (a canyon as wide as the street, its far side as tall as the district's mean), the far side's own light
    /// in place of the hidden sky, and the street's bounce from below.
    fn ambient_wall(&self, n: Vec3f, y: f32) -> Vec3f {
        let (over, under) = self.ambient_wall_split(n, y);
        over + under
    }

    /// `ambient_wall`'s light from above (the sky and the far side) and from below (the street's bounce).
    fn ambient_wall_split(&self, n: Vec3f, y: f32) -> (Vec3f, Vec3f) {
        let up = self.sky_e[face_index(n)];
        let width = self.city.street + 2.0 * self.city.pave;
        let a = ((self.city.mean_h - y).max(0.0) / width).atan();
        // a vertical face's share of a uniform sky above elevation a: 1 - (2a + sin 2a) / pi
        let open = 1.0 - (2.0 * a + (2.0 * a).sin()) / PI;
        let ground = self.sky_e[2] * self.street_open() + self.sun_e * self.sun.map_or(0.0, |s| s.dir.y.max(0.0)) * 0.5;
        (up * (open + 0.25 * (1.0 - open)), ground * (0.5 * STREET_BOUNCE))
    }

    /// The share of the sky the street sees between its walls (the canyon's view factor at its middle).
    fn street_open(&self) -> f32 {
        let width = self.city.street + 2.0 * self.city.pave;
        (2.0 * self.city.mean_h / width).atan().cos().clamp(0.2, 1.0)
    }

    /// A building's face where `h` met it.
    #[allow(clippy::too_many_arguments)]
    fn shade(&self, h: &Hit, d: Vec3f, pix: f32, t0: f32, mirror: bool, seat_y: f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        let part = &self.city.parts[h.part as usize];
        if part.role.life() {
            return self.shade_life(h, d, pix, t0, mirror, sky);
        }
        let st = &self.city.styles[part.style as usize];
        let reach = h.t + t0;
        let dn = h.n.dot(d).abs().max(0.05);
        let sun_dir = self.sun.map_or(vec3f(0.0, 1.0, 0.0), |s| s.dir);
        if h.face == Face::Relief {
            return self.shade_relief(h, d, pix, t0, mirror, seat_y, sky);
        }
        if matches!(part.role, lots::Role::Mast | lots::Role::Jib) {
            return self.shade_lattice(h, d, pix, t0, mirror, seat_y, sky);
        }
        if h.n.y.abs() > 0.5 {
            // a roof, a coping, the top of a plant room; a soffit never shows (nothing is seen from below)
            let foot = reach * pix / dn;
            let a = facade::roof(part, st, h.p, h.face, foot, self.city.wear, sun_dir);
            let half = 0.5 * foot;
            let e = self.sky_e[2] * if h.face == Face::Roof { 0.85 } else { 1.0 } + self.sun_e * self.sunlit(h.p, h.n, vec3f(half, 0.0, 0.0), vec3f(0.0, 0.0, half), mirror);
            return a * e / PI;
        }
        // a party wall only where a neighbour stands: past its end along the face (a neighbour shorter than the
        // face, a plot's gap) the face is a face again (a level ray a metre over the part's foot, from inside it, finds
        // the other's wall, a flush one too)
        let bit = [1u8, 2, 0, 0, 4, 8][face_index(h.n)];
        let lone;
        let part = if part.party & bit != 0 && h.face != Face::Inner && !self.city.trace(vec3f(h.p.x, part.lo.y + 1.0, h.p.z) - h.n * 0.1, h.n, 1.3).map_or(false, |g| {
            let q = &self.city.parts[g.part as usize];
            matches!(q.role, lots::Role::Body | lots::Role::Podium | lots::Role::Viewer) && q.style != part.style
        }) {
            lone = lots::Part { party: part.party & !bit, ..*part };
            &lone
        } else {
            part
        };
        // the face's frame: along it (u, to the right seen from outside) and up
        let ta = vec3f(h.n.z, 0.0, -h.n.x);
        let foot_u = reach * pix * (1.0 + (d.dot(ta) / dn).powi(2)).sqrt();
        let foot_v = reach * pix * (1.0 + (d.y / dn).powi(2)).sqrt();
        let local = |v: Vec3f| (v.dot(ta), v.y, -v.dot(h.n));
        let look = facade::face(part, st, h, local(d), local(sun_dir), (foot_u, foot_v), self.city.wear, h.face == Face::Inner, &self.lamps, self.interiors);
        let lit = self.sunlit(h.p, h.n, ta * (0.5 * foot_u), vec3f(0.0, 0.5 * foot_v, 0.0), mirror);
        let sun = self.sun_e * lit;
        let side = (h.var >> 4) as u32;
        // (a wall behind relief: the sky the balcony over it, a band's dividers, a loggia's sides leave it)
        let open = if side > 0 && h.face != Face::Inner { relief::sky_open(part, st, side, h.p, h.n) } else { 1.0 };
        // (the street's bounce from below as it is)
        let (over, under) = self.ambient_wall_split(h.n, h.p.y);
        let sl = if h.face == Face::Inner { self.sky_e[face_index(h.n)] * 0.6 } else { over * (open + 0.25 * (1.0 - open)) + under };
        // (the night's light on the wall from above, the lamps and the far side over it, and from below)
        let (mut na, mut nb) = (Vec3f::default(), Vec3f::default());
        if h.face != Face::Inner {
            // (past a balcony the far side's at the sky's share it leaves, half at least)
            let (a, b) = self.night_wall(h.p, h.n, st.detail);
            (na, nb) = (a * (0.5 + 0.5 * open), b * (0.5 + 0.5 * open));
            if self.lamps.street.x > 0.0 {
                na += self.lamps.street * street::lamp_light(&self.city, h.p, h.n);
            }
        }
        let amb = sl + na + nb;
        let mut rgb = (look.opaque * (amb + sun) + look.shaded * amb + look.sun_only * sun) / PI + look.emit;
        // a reveal's faces lit from where they face, each by its share of the reveal seen: a jamb half the wall's
        // light, a soffit the wall's from below, a sill its from above
        let wv = look.jamb_up.abs();
        let su = interior::lum(under) / interior::lum(over + under).max(1.0e-9);
        let ja = amb * (0.45 * (1.0 - wv)) + (if look.jamb_up < 0.0 { sl * su + nb } else { sl * (1.0 - su) + na }) * wv;
        if look.jamb.x + look.jamb.y + look.jamb.z > 0.0 {
            // (the jamb takes the share of the footprint the wall's shadow rays found sunlit)
            let share = self.sun.map_or(0.0, |s| (lit / s.dir.dot(h.n).max(1.0e-4)).clamp(0.0, 1.0));
            let jsun = self.sun_e * (look.jamb_sun * share);
            rgb += look.jamb * ((ja + jsun) / PI + look.jamb_glow);
        }
        if look.glass > 0.0 {
            // the glass: Fresnel's mix of what it mirrors and the room behind it; each pane's plane a little off
            let n = (h.n + ta * look.tilt.0 + vec3f(0.0, look.tilt.1, 0.0)).normalize();
            let c = n.dot(-d).clamp(0.0, 1.0);
            let f = st.f0 + (1.0 - st.f0) * (1.0 - c).powi(5);
            let r = d - n * (2.0 * d.dot(n));
            // (the owner's foreground rule: only the foreground's glass mirrors the kit, the rest the outside; a leaf
            // turned open mirrors the outside, its ray kept off the wall it stands out of: along the wall at a graze it
            // met the facade's own grid, a zone plate of moire)
            let open = look.open;
            let r = if open && r.dot(h.n) < 0.05 { (r + h.n * (0.05 - r.dot(h.n))).normalize() } else { r };
            // (where its image runs into its own reveal, the reveal's faces in their shade, lit as a jamb is; no ray)
            let cave = look.cave_c * (ja / PI);
            let mirrored = if look.cave >= 1.0 {
                cave
            } else {
                let m = if mirror && st.detail && reach * pix < 1.0 && !open { self.radiance(h.p + h.n * 0.02, r, pix, reach, false, h.p.y, sky) } else { sky(self.seat(h.p.y, r)) };
                m * (1.0 - look.cave) + cave
            };
            let inside = look.room * ((amb + sun * (0.5 * (1.0 - look.room_shade))) / PI) + look.glow;
            // a coated pane mirrors in its coating's colour (silver, blue, bronze, green: its tint, half of it), plain glass white
            let coat = facade::coat(st);
            let tint = st.glass / interior::lum(st.glass).max(1.0e-3);
            let refl = vec3f(1.0, 1.0, 1.0) * (1.0 - coat) + tint * coat;
            rgb += (mirrored * refl * f + inside * (1.0 - f)) * look.glass;
        }
        rgb
    }

    /// A crane's lattice where `h` met its box: its members' cover of the face met (chords along its long edges, two
    /// zigzags of diagonals crossing, a member 12 cm wide; box filtered over the footprint, so a far crane is a veil of
    /// their mean) and of the face behind it, in its paint (yellow, white or red) under the sky's and the sun's light
    /// (no shadow ray: its members are thinner than a shadow ray's footprint), over what lies behind it.
    #[allow(clippy::too_many_arguments)]
    fn shade_lattice(&self, h: &Hit, d: Vec3f, pix: f32, t0: f32, mirror: bool, seat_y: f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        let q = &self.city.parts[h.part as usize];
        let reach = h.t + t0;
        let foot = reach * pix / h.n.dot(d).abs().max(0.2);
        let (p, e) = (h.p - q.lo, q.hi - q.lo);
        let (p, e) = ([p.x, p.y, p.z], [e.x, e.y, e.z]);
        // the long axis along, the other across
        let long = if q.role == lots::Role::Mast { 1 } else { 0 };
        // the members' cover of the face across axis `nk` at `p` (box relative) seen `foot` wide: the chords along its
        // long edges, two zigzags of diagonals crossing
        let m = 0.12;
        let cover = |p: [f32; 3], nk: usize, foot: f32| {
            let (ka, kb) = if nk == long { ((long + 1) % 3, (long + 2) % 3) } else { (long, 3 - long - nk) };
            let (a, b, w) = (p[ka], p[kb], e[kb]);
            let chord = facade::span(b, 0.0, m, foot) + facade::span(b, w - m, w, foot);
            let x = |v: f32| facade::pulse(v, 0.0, 1.4 * m, 2.0 * w, foot);
            1.0 - (1.0 - chord.min(1.0)) * (1.0 - x(a + b)) * (1.0 - x(a - b))
        };
        // what lies behind: the ray goes on from where it leaves the box, through the members of the face it leaves by
        let inv = [d.x, d.y, d.z].map(|x| 1.0 / x);
        let (out, ko) = (0..3).map(|k| (((if inv[k] > 0.0 { e[k] } else { 0.0 }) - p[k]) * inv[k], k)).fold((f32::INFINITY, 0), |a, b| if b.0 < a.0 { b } else { a });
        let out = out.max(0.0);
        let po = [p[0] + d.x * out, p[1] + d.y * out, p[2] + d.z * out];
        let dd = [d.x, d.y, d.z];
        let c_in = cover(p, face_index(h.n) / 2, foot);
        let c_out = cover(po, ko, (reach + out) * pix / dd[ko].abs().max(0.2));
        let c = 1.0 - (1.0 - c_in) * (1.0 - c_out);
        let paint = [vec3f(0.62, 0.47, 0.06), vec3f(0.7, 0.7, 0.68), vec3f(0.5, 0.09, 0.06)][(crate::patterns::h01(self.city.styles[q.style as usize].seed, 97) * 3.0) as usize % 3];
        let light = self.ambient_wall(h.n, h.p.y) + self.sun.map_or(Vec3f::default(), |s| self.sun_e * s.dir.dot(h.n).max(0.0));
        let behind = self.radiance(h.p + d * (out + 0.01), d, pix, reach + out, mirror, seat_y, sky);
        paint * light * (c / PI) + behind * (1.0 - c)
    }

    /// A relief element where `h` met it (relief.rs): its albedo lit by the sun (shadowed through the same lattice,
    /// the relief's own shells in it), the sky it sees past the relief round it, the street lamps and, at night, the
    /// lit windows beside it; a railing over what stands behind it.
    #[allow(clippy::too_many_arguments)]
    fn shade_relief(&self, h: &Hit, d: Vec3f, pix: f32, t0: f32, mirror: bool, seat_y: f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        let part = &self.city.parts[h.part as usize];
        let st = &self.city.styles[part.style as usize];
        let (var, side) = (h.var & 15, (h.var >> 4) as u32);
        let reach = h.t + t0;
        let dn = h.n.dot(d).abs().max(0.05);
        let f = relief::frame(part, side);
        let lamps_e = |p: Vec3f, n: Vec3f| if self.lamps.street.x > 0.0 { self.lamps.street * street::lamp_light(&self.city, p, n) } else { Vec3f::default() };
        if var >= relief::VEIL {
            // the bars, rails or glass over what is behind them (the ray goes on past the veil)
            let ta = f.ta;
            let fu = reach * pix * (1.0 + (d.dot(if h.n.dot(ta).abs() > 0.5 { f.nw } else { ta }) / dn).powi(2)).sqrt();
            let fv = reach * pix * (1.0 + (d.y / dn).powi(2)).sqrt();
            let (cov, c, glass) = relief::veil(part, st, side, var, h.p, h.n, fu, fv);
            let behind = self.radiance(h.p + d * 0.004, d, pix, reach, mirror, seat_y, sky);
            let ns = if self.sun.map_or(0.0, |s| s.dir.dot(h.n)) >= 0.0 { h.n } else { -h.n };
            let sun = self.sun_e * (0.7 * self.sunlit(h.p, ns, Vec3f::default(), Vec3f::default(), false));
            let light = (self.ambient_wall(ns, h.p.y) + sun + lamps_e(h.p, -d)) / PI;
            if glass {
                // clear or frosted glass: it dims what is behind, mirrors the sky by Fresnel's law
                let c0 = h.n.dot(-d).abs();
                let fr = 0.04 + 0.96 * (1.0 - c0).powi(5);
                let r = d - h.n * (2.0 * d.dot(h.n));
                return behind * ((1.0 - cov) + cov * 0.75 * (1.0 - fr)) + c * light * (0.15 * cov) + sky(self.seat(h.p.y, r)) * (fr * cov);
            }
            return behind * (1.0 - cov) + c * light * cov;
        }
        let foot = reach * pix / dn;
        let w0 = st.base;
        let a = relief::albedo(part, st, side, var, h.p, h.n, foot, w0, self.city.wear);
        // the footprint's half extents on the surface, for the sun's shadow rays
        let e1 = if h.n.y.abs() > 0.5 { f.ta } else { Vec3f::cross(h.n, vec3f(0.0, 1.0, 0.0)).normalize() };
        let e2 = Vec3f::cross(h.n, e1);
        let lit = self.sunlit(h.p, h.n, e1 * (0.5 * foot), e2 * (0.5 * foot), mirror);
        let mut e = self.sun_e * lit;
        let open = relief::sky_open(part, st, side, h.p, h.n);
        let k = open + 0.25 * (1.0 - open);
        let (na, nb) = self.night_wall(h.p, if h.n.y.abs() > 0.5 { f.nw } else { h.n }, st.detail);
        let wall = |n: Vec3f| self.ambient_wall(n, h.p.y) + na + nb;
        if h.n.y > 0.5 {
            // the sky it sees, and through the front of a balcony the light the street and the facades opposite throw
            // in (a wall's own light, over the share of its view that opening is)
            e += self.sky_e[2] * k + wall(f.nw) * (0.3 * (1.0 - open));
        } else if h.n.y < -0.5 {
            // a soffit sees no sky: the light the balcony's floor under it, the wall and the street throw up
            let floor_e = self.sky_e[2] * 0.5 + self.sun_e * self.sun.map_or(0.0, |s| s.dir.y.max(0.0)) * 0.4;
            e += floor_e * 0.2 + wall(f.nw) * 0.15;
        } else {
            let (over, under) = self.ambient_wall_split(h.n, h.p.y);
            e += over * k + under + na + nb;
        }
        e += lamps_e(h.p, h.n);
        if self.lamps.night > 0.0 {
            let light = |iu: i32, iv: i32| facade::window_light(part, st, side, f.len, iu, iv, &self.lamps);
            e += relief::window_spill(part, st, side, h.p, h.n, &light);
        }
        a * e / PI
    }

    /// A car, a tree, a lamp post or a person where `h` met it (life.rs): its albedo under the sun (shadowed through the
    /// lattice), the sky by its normal (the street's canyon at the sides, the street's bounce from below), the street
    /// lamps; a car's paint and glass mirror the sky by Fresnel's law; a moving car's lamps at night.
    fn shade_life(&self, h: &Hit, d: Vec3f, pix: f32, t0: f32, mirror: bool, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        let q = &self.city.parts[h.part as usize];
        let n = h.n;
        let foot = (h.t + t0) * pix / n.dot(d).abs().max(0.1);
        let lk = life::look(q, h, foot, self.lamps.night);
        let e1 = Vec3f::cross(n, if n.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) }).normalize();
        let e2 = Vec3f::cross(n, e1);
        let sun = self.sun_e * self.sunlit(h.p, n, e1 * (0.5 * foot), e2 * (0.5 * foot), mirror);
        let flat = vec3f(n.x, 0.0, n.z);
        let top = self.sky_e[2] * self.street_open();
        let wall = if flat.length() > 1.0e-3 { self.ambient_wall(flat.normalize(), h.p.y) } else { top };
        let mut e = (top * n.y.max(0.0) + wall * (1.0 - n.y.abs()) + top * (STREET_BOUNCE * (-n.y).max(0.0))) * lk.open + sun;
        if self.lamps.street.x > 0.0 {
            e += self.lamps.street * street::lamp_light(&self.city, h.p, n);
        }
        let mut rgb = lk.albedo * e / PI + lk.emit;
        if q.role == lots::Role::Lamp && h.var == life::LAMP_LENS && self.lamps.street.x > 0.0 {
            // (a lit lens: its light over its area, as the road's lamps draw theirs)
            rgb += self.lamps.street * life::lamp_lens(q);
        }
        if lk.f0 > 0.0 {
            let c = n.dot(-d).clamp(0.0, 1.0);
            let f = lk.f0 + (1.0 - lk.f0) * (1.0 - c).powi(5);
            let r = d - n * (2.0 * d.dot(n));
            // (low in the street a mirrored ray meets the far side's walls more than the sky)
            let k = 0.35 + 0.65 * crate::patterns::smooth(0.0, 0.5, r.y);
            rgb = rgb * (1.0 - f) + sky(self.seat(h.p.y, r)) * (f * k);
        }
        rgb
    }

    /// The street's ground at `p`.
    fn ground(&self, p: Vec3f, d: Vec3f, reach: f32, pix: f32, mirror: bool, _sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        let s = (-d.y).max(0.02);
        let hl = (d.x * d.x + d.z * d.z).sqrt().max(1.0e-6);
        // the footprint along the look's azimuth (stretched by the grazing angle) and across it, onto x and z
        let along = reach * pix / s;
        let across = reach * pix;
        let (ax, az) = (d.x.abs() / hl, d.z.abs() / hl);
        let (fx, fz) = (along * ax + across * az, along * az + across * ax);
        let foot = fx.max(fz).max(across);
        let a = street::ground(&self.city, p.x, p.z, fx.max(1.0e-4), fz.max(1.0e-4), foot);
        let up = vec3f(0.0, 1.0, 0.0);
        let mut e = self.sky_e[2] * (self.street_open() * life::sky_seen(&self.city, p.x, p.z) * self.trees_sky(p, foot)) + self.sun_e * self.sunlit(p, up, vec3f(0.5 * fx, 0.0, 0.0), vec3f(0.0, 0.0, 0.5 * fz), mirror);
        if self.lamps.street.x > 0.0 {
            e += self.lamps.street * street::lamp_light(&self.city, p, up);
        }
        if self.lamps.night > 0.0 {
            e += self.shop_spill(p);
        }
        a * e / PI
    }

    /// The light the lit shopfronts and their signs throw on the street at `p` (irradiance on the ground) within
    /// SPILL_M of a block's edge, fading over SPILL_FADE_M: the fronts three level rays meet and their neighbours as
    /// lit panels (`facade::shopfront`), each once, by its exact view from `p`.
    fn shop_spill(&self, p: Vec3f) -> Vec3f {
        let up = vec3f(0.0, 1.0, 0.0);
        let mut e = Vec3f::default();
        for (dir, dist) in street::across(&self.city, p.x, p.z) {
            let fade = ((SPILL_M - dist) / SPILL_FADE_M).clamp(0.0, 1.0);
            if dir.x == 0.0 && dir.z == 0.0 || fade <= 0.0 {
                continue;
            }
            let fade = fade * fade * (3.0 - 2.0 * fade);
            let along = vec3f(dir.z, 0.0, -dir.x);
            let mut seen = [(u32::MAX, 0i32); 11];
            let mut n_seen = 0;
            // (the side rays only where the front met straight across ends within SPILL_ALONG_M that way, or none was met)
            let mut sides = [true; 2];
            for (m, off) in [0.0, -SPILL_ALONG_M, SPILL_ALONG_M].into_iter().enumerate() {
                if m > 0 && !sides[m - 1] {
                    continue;
                }
                // (a front may stand back from the building line: the ray runs on past it as far as a front can)
                let o = vec3f(p.x, 1.2, p.z) + along * off;
                let Some(h) = self.city.trace_built(o, dir, dist + street::FRONT_BACK_M) else { continue };
                if h.n.dot(dir) > -0.5 {
                    continue;
                }
                let part = &self.city.parts[h.part as usize];
                let st = &self.city.styles[part.style as usize];
                let ta = vec3f(h.n.z, 0.0, -h.n.x);
                let (e0, len) = relief::ends(part, h.n);
                let u = h.p.dot(ta) - e0;
                if m == 0 {
                    // (an offset `off` along the street moves u by -off times along . ta)
                    let toward_u = along.dot(ta) < 0.0;
                    let (up_u, down_u) = (len - u < SPILL_ALONG_M, u < SPILL_ALONG_M);
                    sides = if toward_u { [up_u, down_u] } else { [down_u, up_u] };
                }
                let at = |s: f32, y: f32| vec3f(h.p.x, y, h.p.z) + ta * (s - u);
                // (two shops either side of the front met straight across, so a side ray's turning off where that front
                // runs on leaves no seam; one either side of a side ray's)
                let reach = if m == 0 { 2 } else { 1 };
                for k in -reach..=reach {
                    let Some((u0, u1, top, l, sl)) = facade::shopfront(part, st, h.n, u, k, &self.lamps) else { continue };
                    let key = (h.part, (u0 * 4.0) as i32);
                    if seen[..n_seen].contains(&key) {
                        continue;
                    }
                    seen[n_seen] = key;
                    n_seen += 1;
                    e += l * (fade * street::polygon_light(p, up, &[at(u0, 0.25), at(u1, 0.25), at(u1, top), at(u0, top)]));
                    if sl.x + sl.y + sl.z > 0.0 {
                        e += sl * (fade * street::polygon_light(p, up, &[at(u0, top + 0.12), at(u1, top + 0.12), at(u1, top + 0.65), at(u0, top + 0.65)]));
                    }
                }
            }
        }
        e
    }
}
