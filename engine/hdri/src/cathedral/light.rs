//! Light in the nave (plan hdri-cathedral, stage 1): the sun by one exact ray per point, which reaches the stone
//! only through a window's glass and takes the glass's colour there; each window's own light, its glass's colours
//! times the sky or the ground outside it (windows.rs); the bounce of both, from light probes with four bounces
//! (probes.rs); and a contact shadow from a few occlusion taps of the nave's distance field. Nothing is painted
//! darker: a vault web gets from the clerestory under it only what the reveals' mouths let it see of the glass, and
//! that shows it the aisles' roofs outside, not the sky.
//!
//! `Lighting::new` builds what is built once (the window list and the probes); `texel` is the whole lookup for one
//! map texel: it casts the texel's centre and, where the hit lies on an edge (a silhouette, a tracery bar's side, a
//! rib passed close by), four more rays on a rotated grid inside the texel, so a map baked once is antialiased by
//! the lookup itself. In hazy air (haze.rs) each of those rays' light is seen through the air: dimmed by it, the
//! room's veil laid over it and the sunlit dust in the windows' beams added.

use makepad_draw::*;

use super::haze::{sun_out, Air};
use super::nave::{Hit, Kind, Nave};
use super::probes::{Probes, Seen};
use super::stone;
use super::windows::{Windows, SUN_DIRECT};

/// The sun's angular diameter (rad), and how far old glass spreads the part of the beam that keeps its way (its
/// uneven, seedy and reamy cylinder sheets bend it by a degree or two; what the corroded skin scatters wide is taken
/// out of the beam as the windows' milkiness, windows.rs `SUN_DIRECT`): together, how far the glass's pattern blurs
/// per metre in a pool and in a shaft (whose light grid is dark past the window, haze.rs `padded`, so it spreads its
/// light and adds none), so a shaft leaves its window as a soft glow, not a sheaf of rays cut by the bars (the
/// reference's soft halo), and a pool 15 m under a clerestory window is soft patches of its glass's colours about
/// 70 cm across. A pool's shadow edges keep the sun's disc alone (nave.rs `Nave::sun`): their fade darkens only the
/// lit side, so widened by the spread it dimmed every far pool as a whole.
pub(super) const SUN_ANGLE: f32 = 0.0093;
pub(super) const GLASS_SPREAD: f32 = 0.035;
/// The lead's albedo, lit from the room.
const LEAD: f32 = 0.06;
/// The bounces the probes carry.
const BOUNCES: usize = 4;

/// The sky outside and the sun.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Light {
    /// Toward the sun (unit), and its irradiance on a surface facing it.
    pub sun: Vec3f,
    pub sun_e: Vec3f,
    /// The sky's radiance at the zenith, at the horizon away from the sun and at the horizon under the sun, the
    /// ground's, and the aisles' lead roofs' (what a clerestory window shows looking down).
    pub zenith: Vec3f,
    pub horizon: Vec3f,
    pub glow: Vec3f,
    pub ground: Vec3f,
    pub roof: Vec3f,
    /// The sun's bearing: the unit level direction toward it.
    pub bearing: Vec3f,
}

impl Light {
    /// A clear day: the sun `elevation` degrees up, from `azimuth` degrees (0 along -z, 90 from +x). The sky is the
    /// engine's own clear sky (the "Clear noon" preset's air with the sun 45 degrees up, cathedral_look sky) in
    /// proportion to the sun: it puts on a level surface about 0.12 of what the sun puts on a surface facing it, its
    /// zenith a deep blue, its horizon pale and brighter toward the sun; the ground a meadow's fifth of the sun and
    /// sky on it.
    pub fn afternoon(azimuth: f32, elevation: f32) -> Light {
        let (az, el) = (azimuth.to_radians(), elevation.to_radians());
        Light {
            sun: vec3f(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos()),
            bearing: vec3f(az.sin(), 0.0, -az.cos()),
            sun_e: vec3f(6.0, 5.4, 4.6),
            zenith: vec3f(0.070, 0.115, 0.222),
            horizon: vec3f(0.382, 0.454, 0.503),
            glow: vec3f(0.685, 0.737, 0.723),
            ground: vec3f(0.20, 0.19, 0.16),
            roof: vec3f(0.085, 0.085, 0.09),
        }
    }

    /// A clear morning: the sun low, `elevation` degrees up from `azimuth`, its light warmer and weaker through the
    /// longer air. The sun and the sky are the engine's own clear ones at that elevation (cathedral_look sky:
    /// between the rows of `SKY`), all scaled by one factor that puts the sun at 25 degrees at a luminance of 4.44;
    /// so at 15 degrees the sun is 1.25 red and 0.60 blue to its green and the horizon under it about 6 times the
    /// horizon away from it, at 45 degrees 1.08 and 0.83 and 1.6 times. The ground is a meadow's fifth of the sun and
    /// sky on it.
    pub fn morning(azimuth: f32, elevation: f32) -> Light {
        let l = Light::afternoon(azimuth, elevation);
        // the engine's clear sky by the sun's elevation: the sun's irradiance on a surface facing it, the sky's on a
        // level surface, the zenith's radiance and the horizon's away from the sun and under it
        type Row = (f32, [f32; 3], f32, [f32; 3], [f32; 3], [f32; 3]);
        const SKY: [Row; 5] = [
            (15.0, [12.0116, 9.6336, 5.8000], 1.155, [0.0863, 0.1548, 0.3070], [0.8294, 0.9079, 0.8073], [6.3021, 5.3814, 3.3579]),
            (25.0, [14.5554, 12.7299, 9.2922], 1.473, [0.1158, 0.2044, 0.4155], [0.9739, 1.1259, 1.1415], [3.9749, 3.7840, 2.9597]),
            (30.0, [15.2749, 13.6446, 10.4480], 1.587, [0.1318, 0.2295, 0.4648], [1.0138, 1.1859, 1.2438], [3.2028, 3.1645, 2.6611]),
            (45.0, [16.5147, 15.2568, 12.6201], 1.831, [0.1963, 0.3224, 0.6235], [1.0709, 1.2717, 1.4094], [1.9183, 2.0653, 2.0243]),
            (60.0, [17.1005, 16.0333, 13.7274], 1.983, [0.3252, 0.4883, 0.8552], [1.0827, 1.2899, 1.4644], [1.4210, 1.6134, 1.7262]),
        ];
        // the morning sun at 25 degrees has a luminance of 4.44 (the engine's 12.870 there)
        const SCALE: f32 = 4.44 / 12.870;
        let el = elevation.clamp(SKY[0].0, SKY[4].0);
        let i = SKY.iter().rposition(|c| c.0 <= el).unwrap_or(0).min(3);
        let (a, b) = (&SKY[i], &SKY[i + 1]);
        let t = (el - a.0) / (b.0 - a.0);
        let at = |x: &[f32; 3], y: &[f32; 3]| vec3f(x[0] + (y[0] - x[0]) * t, x[1] + (y[1] - x[1]) * t, x[2] + (y[2] - x[2]) * t) * SCALE;
        let sun_e = at(&a.1, &b.1);
        let level = (a.2 + (b.2 - a.2) * t) * SCALE;
        // a fifth of the sun's and sky's light on the ground, over pi, in the sun's colour
        let ground = sun_e * ((el.to_radians().sin() + level / (0.2126 * sun_e.x + 0.7152 * sun_e.y + 0.0722 * sun_e.z)) * 0.2 / std::f32::consts::PI);
        Light { sun_e, zenith: at(&a.3, &b.3), horizon: at(&a.4, &b.4), glow: at(&a.5, &b.5), ground, ..l }
    }

    /// This light's sky alone (the sun's irradiance none): the part of the windows' light and the bounce that a
    /// change of the sun's strength or colour leaves as it is.
    pub fn sky_part(&self) -> Light {
        Light { sun_e: Vec3f::default(), ..*self }
    }

    /// This light's sun alone at a unit irradiance in every channel, its sky, ground and roofs dark: the part that
    /// scales by channel with the sun's irradiance.
    pub fn sun_part(&self) -> Light {
        let dark = Vec3f::default();
        Light { sun_e: vec3f(1.0, 1.0, 1.0), zenith: dark, horizon: dark, glow: dark, ground: dark, roof: dark, ..*self }
    }

    /// The sky's radiance in the direction `d`: the horizon's (brighter the nearer its bearing comes to the sun's,
    /// read from the unit direction itself, so the glow fades upward with the horizon's own share) blended toward the
    /// zenith's as the square root of its height.
    pub fn sky(&self, d: Vec3f) -> Vec3f {
        if d.y < 0.0 {
            return self.ground;
        }
        let near = 0.5 + 0.5 * (d.x * self.bearing.x + d.z * self.bearing.z);
        let horizon = self.horizon + (self.glow - self.horizon) * (near * near);
        let t = d.y.sqrt();
        horizon + (self.zenith - horizon) * t
    }
}

/// What the light in a nave is built from once: the sky and sun, the window list, the probes and, in hazy air,
/// the air's veil and beams.
#[derive(Clone, Debug)]
pub struct Lighting {
    pub light: Light,
    pub windows: Windows,
    pub probes: Probes,
    pub air: Option<Air>,
    /// The bounce in its two parts (the sky's, the sun's per unit of its irradiance), which `probes` puts together.
    sky: Probes,
    sun: Probes,
}

/// One texel's radiance, the march steps its rays took and whether it was sampled again for an edge.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub rgb: Vec3f,
    pub steps: u32,
    pub edge: bool,
}

fn mul3(a: Vec3f, b: Vec3f) -> Vec3f {
    vec3f(a.x * b.x, a.y * b.y, a.z * b.z)
}

/// How open the stone round `p` is along its normal at the scale the probes do not see (they are 2 to 3 m apart):
/// taps of the nave's field from 5 cm to 0.9 m out, each short of its height by how much stone is near. They darken
/// hollows, feet and the inner corners of mouldings.
pub fn occlusion(nave: &Nave, p: Vec3f, n: Vec3f) -> f32 {
    let mut occ = 0.0;
    for (h, w) in [(0.05f32, 0.30f32), (0.15, 0.28), (0.40, 0.24), (0.90, 0.18)] {
        let f = nave.field(p + n * h);
        occ += w * ((h - f) / h).clamp(0.0, 1.0);
    }
    (1.0 - 0.85 * occ).clamp(0.0, 1.0)
}

/// The sun's light reaching `p` with normal `n`, a texel `foot` wide there: one ray toward it, which must leave
/// through a window's glass (the share of it that keeps its way through the glass, windows.rs `SUN_DIRECT`); its
/// shadow edges are softened over the sun's disc and the texel's footprint. A point whose ray cannot reach any
/// window's glass (windows.rs `sun_path`) skips the ray. In hazy air the dust on the way from the glass takes out its
/// share and the motes what they scatter of it past their forward peak, as they do from the beam the shafts show
/// (haze.rs `sun_through`).
/// `smear` is how much farther the texel reaches along a grazing surface than across (nave.rs `Nave::sun`).
pub fn sunlight(nave: &Nave, lit: &Lighting, p: Vec3f, n: Vec3f, foot: f32, smear: f32) -> Vec3f {
    if n.dot(lit.light.sun) <= 0.0 {
        return vec3f(0.0, 0.0, 0.0);
    }
    sunlight_on(nave, lit, p, n, foot, smear, lit.windows.sun_path(nave, lit.light.sun, p))
}

/// `sunlight` at `p` whose path to the glass (`sun_path`) is known.
fn sunlight_on(nave: &Nave, lit: &Lighting, p: Vec3f, n: Vec3f, foot: f32, smear: f32, path: Option<f32>) -> Vec3f {
    let light = &lit.light;
    let c = n.dot(light.sun);
    if c <= 0.0 {
        return vec3f(0.0, 0.0, 0.0);
    }
    let Some(path) = path else {
        return vec3f(0.0, 0.0, 0.0);
    };
    let (t, _) = nave.sun(p + n * 0.01, light.sun, SUN_ANGLE, GLASS_SPREAD, foot, smear);
    let air = lit.air.as_ref().map_or(1.0, |air| air.sun_through(path));
    mul3(light.sun_e, t) * (c * SUN_DIRECT * air)
}

/// The sun's light over a texel's footprint on `hit` (normal `n` as the light falls on it), seen along `d`: `across`
/// wide across the view and `foot` long along it. The sun's penumbra is a few centimetres from an aisle window to the
/// floor, so where a grazing texel reaches several times farther along the surface than across, one ray at its centre
/// picks one side of a pool's edge and the window's border (its fillet and coloured pieces, a few centimetres each) as
/// single texels: the edge stepped and a dotted fringe of colours. On a plane face (the floor, a wall, a reveal, a
/// plinth's top, a sill's step) the footprint is cut along its length on the face's plane into parts no longer than about two of its
/// widths (four at most, as `shade` holds the length under seven widths), each lit by its own ray with its penumbra
/// over its width and the glass's picture blurred over its own length, and the parts that lie in the air are averaged
/// (one that the plane carries into a pier's plinth or a wall's foot would be lit from inside the stone): the pool's
/// edge and border are filtered over the whole texel, and a pool thinner than a texel keeps its mean.
fn sun_over(nave: &Nave, lit: &Lighting, hit: &Hit, n: Vec3f, d: Vec3f, across: f32, foot: f32) -> Vec3f {
    // the faces that are planes over a texel: the floor, the walls and the reveals, and every level face (a plinth's
    // top, a sill's step); a pier's drum or a moulding's roll turns away within the footprint, so it keeps one ray
    let plane = matches!(hit.kind, Kind::Floor | Kind::Wall | Kind::Reveal) || hit.n.y.abs() > 0.9;
    let parts = if plane { (foot / (2.0 * across)).ceil().max(1.0) } else { 1.0 };
    if parts <= 1.0 || n.dot(lit.light.sun) <= 0.0 {
        return sunlight(nave, lit, hit.p, n, across, foot - across);
    }
    let along = d - hit.n * hit.n.dot(d);
    let len = along.length();
    if len < 1.0e-4 {
        return sunlight(nave, lit, hit.p, n, across, foot - across);
    }
    let along = along / len;
    let part = foot / parts;
    let at = |i: usize| hit.p + along * (((i as f32 + 0.5) / parts - 0.5) * foot);
    // where no part's ray (nor the centre's) can leave through a window's glass the texel is in shade whichever parts
    // lie in the air: no part's place is tested. The parts' paths are kept for their own light (`shade` holds a
    // footprint under seven widths, so four parts at most; any past them finds its own)
    let sun = lit.light.sun;
    let mut paths = [None; 4];
    for (i, path) in paths.iter_mut().enumerate().take(parts as usize) {
        *path = lit.windows.sun_path(nave, sun, at(i));
    }
    let path = |i: usize| if i < 4 { paths[i] } else { lit.windows.sun_path(nave, sun, at(i)) };
    if (0..parts as usize).all(|i| path(i).is_none()) && lit.windows.sun_path(nave, sun, hit.p).is_none() {
        return Vec3f::default();
    }
    let (mut e, mut m) = (Vec3f::default(), 0.0f32);
    for i in 0..parts as usize {
        let p = at(i);
        if nave.field(p + hit.n * 0.01) <= 0.0 {
            continue;
        }
        e += sunlight_on(nave, lit, p, n, across, (part - across).max(0.0), path(i));
        m += 1.0;
    }
    if m == 0.0 {
        return sunlight(nave, lit, hit.p, n, across, foot - across);
    }
    e / m
}

/// The stone's face at a hit: its albedo and how it leans off the surface (stone.rs `Face`).
pub fn albedo(hit: &Hit, foot: f32) -> stone::Face {
    let p = hit.p;
    match hit.kind {
        Kind::Floor => stone::flags(hit.u, hit.v, foot, 7),
        Kind::Wall | Kind::Reveal => stone::ashlar(hit.u, hit.v, foot, 7),
        Kind::Pier => stone::drums(hit.u, p.y, foot, 7 + hit.element),
        Kind::Arch => stone::voussoirs(hit.u, hit.v, foot, 7 + hit.element),
        Kind::Web => stone::plaster(hit.u, hit.v, foot, 7),
        Kind::Rib => stone::jointed(hit.u, hit.v, 0.6, foot, hit.element, 7),
        Kind::String => stone::jointed(hit.u, p.y, 0.9, foot, hit.element, 11),
        // the screen and the windows' bars lie in their walls' planes, jointed as the wall is
        Kind::Tracery => stone::ashlar(hit.u, p.y, foot, 13),
        Kind::Glass => stone::Face::default(),
        // a wall's thin shaft is cut in lengths of a metre or so, each a single stone through its girth
        Kind::Shaft => stone::jointed(hit.u, hit.v, 1.1, foot, hit.element, 17),
        Kind::Door => stone::door(hit.u, hit.v, foot, 19 + hit.element),
    }
}

/// The normal `n` leaned by a face's leans along its pattern's `u` and `v` (stone.rs `Face`), toward the world
/// directions `du` and `dv` in which they grow on this surface (nave.rs `Hit`), each taken into the surface's plane:
/// a lean shrinks where its direction stands off the plane, as on a moulding's curve.
fn bend(n: Vec3f, tilt: [f32; 2], du: Vec3f, dv: Vec3f) -> Vec3f {
    if tilt[0] == 0.0 && tilt[1] == 0.0 {
        return n;
    }
    let tu = du - n * n.dot(du);
    let tv = dv - n * n.dot(dv);
    (n + tu * tilt[0] + tv * tilt[1]).normalize()
}

/// What a probe's ray from `o` along `d` meets: the stone, its albedo over pi (weathered as the view sees it, its
/// grime where it is shut in included, so the bounce it sends is the stone's the view shows) and its direct light
/// (the sun's pool, and the windows' light under the hit's contact shadow, `open`, which the bounce read there takes
/// too, as `shade` gives them); nothing for glass or no hit.
fn probe_ray(nave: &Nave, light: &Light, windows: &Windows, o: Vec3f, d: Vec3f) -> Seen {
    let hit = nave.cast(o, d, 0.02);
    if hit.kind == Kind::Glass || hit.t > 1.0e5 {
        return Seen::default();
    }
    let foot = 0.3 * hit.t;
    let open = occlusion(nave, hit.p, hit.n) * (1.0 - 0.6 * hit.cavity);
    let a = stone::weathered(albedo(&hit, foot).albedo, hit.p, hit.n, open, foot, &nave.weather, nave.seed);
    // the sun's pool, dimmed on its way from the glass by the air and its motes as the view's pools are (`sunlight`)
    let path = if hit.n.dot(light.sun) > 0.0 { windows.sun_path(nave, light.sun, hit.p) } else { None };
    let pool = if let Some(path) = path {
        let air = if nave.haze > 0.0 { (-sun_out(nave.haze, nave.motes) * path).exp() } else { 1.0 };
        nave.sun(hit.p + hit.n * 0.01, light.sun, SUN_ANGLE, GLASS_SPREAD, foot, 0.0).0 * (hit.n.dot(light.sun) * SUN_DIRECT * air)
    } else {
        Vec3f::default()
    };
    let w = windows.split_at(nave, light, hit.p, hit.n);
    // the windows' light and (probes.rs `fill`) the bounce under the hit's contact shadow, as `shade` gives them
    Seen { p: hit.p, n: hit.n, albedo: a * (1.0 / std::f32::consts::PI), direct: w.sky * open, sun: pool + w.sun * open, open }
}

impl Lighting {
    /// The light of `nave` under `light`: its windows, its probes filled with `BOUNCES` bounces and its air when it has
    /// haze. `run(n, f)` must call f(i) for every i in 0..n; it spreads the probes and the beams' cookies over the
    /// caller's workers.
    pub fn new(nave: &Nave, light: Light, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Lighting {
        Self::new_until(nave, light, run, &|| false).expect("a build that is never cancelled ends")
    }

    /// `new`, stopped between its steps once `cancelled` says so (a studio's base given up for another, as the room's
    /// build is, studio.rs `build_room`): None then.
    pub fn new_until(nave: &Nave, light: Light, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Lighting> {
        // the designed windows' glass is dealt on the workers first, each window on one
        nave.draw_glass(run);
        if cancelled() {
            return None;
        }
        let mut windows = Windows::new(nave);
        let dark = Probes::layout(nave);
        // the far windows' light held on the probes' grid first, so the probes' rays read it as every lookup does
        windows.bake(nave, &light, run);
        if cancelled() {
            return None;
        }
        // the probes' rays are cast once; each further bounce lights the same hits again with the last one's light.
        // The pale stone sends on about half of what falls on it, so the room's light builds up over several
        // bounces: after `BOUNCES` the next would add under a twentieth of the first
        // The sky's light and the sun's are bounced apart (the bounce is linear in the light), so a change of the
        // sun's strength or colour puts them together again (`sun_to`) instead of building it all
        let rays = dark.trace(&|o, d| probe_ray(nave, &light, &windows, o, d), run);
        let bounce = |direct: &(dyn Fn(&Seen) -> Vec3f + Sync)| {
            let mut probes = dark.fill(nave, &rays, direct, None, run);
            for _ in 1..BOUNCES {
                if cancelled() {
                    return None;
                }
                probes = probes.fill(nave, &rays, direct, Some(&probes), run);
            }
            Some(probes)
        };
        let sky = bounce(&|s: &Seen| s.direct)?;
        let sun = bounce(&|s: &Seen| s.sun)?;
        let probes = sky.sum(&sun, light.sun_e);
        // the bounce held on the far windows' grid, so a lookup reads both from one grid
        windows.add_bounce(nave, &probes, run);
        if cancelled() {
            return None;
        }
        let air = (nave.haze > 0.0).then(|| Air::new(nave, &light, &windows, &sky, &sun, run));
        Some(Lighting { light, windows, probes, air, sky, sun })
    }

    /// This light under `light`, for the same `nave`. When only the sun's irradiance differs from the light it holds
    /// (its direction, the sky, the ground and the roofs as they were) the far windows' grid and the bounce are put
    /// together again from their parts, the bounce held on the grid again and the air's veil put together again (it
    /// holds the sky's part and the sun's per unit of its irradiance); the sun's pools, its beams and glow in the air
    /// and the glass's light work it out per texel from `light`. A few sums over the grids, where building the light
    /// casts every probe's rays and works out every window at every probe of the grid. Any other change (the time of
    /// day, the sky) moves the glass's milky lobe, the sky's glow and the pools, which the parts do not hold apart: the
    /// light is built again. `run` as for `new`.
    pub fn sun_to(&mut self, nave: &Nave, light: Light, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) {
        if light.sky_part() != self.light.sky_part() {
            *self = Lighting::new(nave, light, run);
            return;
        }
        let sun_e = light.sun_e;
        self.light.sun_e = sun_e;
        self.probes = self.sky.sum(&self.sun, sun_e);
        self.windows.sun_to(sun_e);
        self.windows.add_bounce(nave, &self.probes, run);
        if let Some(air) = &mut self.air {
            air.sun_to(sun_e);
        }
    }
}

/// The radiance leaving a hit toward the viewer along `d`.
pub fn shade(nave: &Nave, lit: &Lighting, hit: &Hit, d: Vec3f, pix: f32) -> Vec3f {
    let foot = hit.t * pix / hit.n.dot(d).abs().max(0.15);
    if hit.kind == Kind::Glass {
        // the outside through the glass, and the lead's and iron's own face lit from the room
        let roofed = nave.seats.get(hit.element as usize).map_or(false, |s| s.roofed);
        let through = mul3(hit.glass * hit.keeps, Windows::outside(&lit.light, d, -hit.n, roofed, pix))
            + Windows::scattered(&lit.light, -hit.n, roofed, hit.glass * (1.0 - hit.keeps));
        let place = Windows::place(nave, hit.p + hit.n * 0.3);
        let room = lit.windows.room_in(nave, &lit.light, &lit.probes, place, hit.p, hit.n);
        return through + room * (hit.opaque * LEAD / std::f32::consts::PI);
    }
    let contact = occlusion(nave, hit.p, hit.n) * (1.0 - 0.6 * hit.cavity);
    let face = albedo(hit, foot);
    let a = stone::weathered(face.albedo, hit.p, hit.n, contact, foot, &nave.weather, nave.seed);
    // the light falls on the stone's own face, as it lies (a block set skew, its rounded arris)
    let n = bend(hit.n, face.tilt, hit.du, hit.dv);
    let place = Windows::place(nave, hit.p + hit.n * 0.3);
    let room = lit.windows.room_in(nave, &lit.light, &lit.probes, place, hit.p, n);
    let e = sun_over(nave, lit, hit, n, d, hit.t * pix, foot) + room * contact;
    mul3(a, e) * (1.0 / std::f32::consts::PI)
}

/// The rotated grid of the extra samples inside a texel (in texels from its centre), and the two a texel on a turning
/// surface takes (nave.rs `Hit::turn`: the crease or moulding inside it runs one way, so two rays across it see its
/// light and shade; four on every moulding made pano_high 8 % dearer, one left the hollows dotted): square to the
/// crease's way on the screen (`Hit::crease`), or across the diagonal where that is not known (on one fixed
/// diagonal, a crease running along it had all three rays on its one side).
const GRID: [(f32, f32); 4] = [(-0.375, -0.125), (0.125, -0.375), (0.375, 0.125), (-0.125, 0.375)];
const TURN: [(f32, f32); 2] = [(-0.3, -0.3), (0.3, 0.3)];
const TURN_OFF: f32 = 0.42;

/// A texel seen from `o`: `dir(dx, dy)` gives the direction through the point (`dx`, `dy`) texels from its centre,
/// `pix` the angle a texel spans.
pub fn texel(nave: &Nave, lit: &Lighting, o: Vec3f, dir: impl Fn(f32, f32) -> Vec3f, pix: f32) -> Sample {
    let d = dir(0.0, 0.0);
    let hit = nave.cast(o, d, pix);
    let mut rgb = shade(nave, lit, &hit, d, pix);
    let mut steps = hit.steps;
    // the beams the centre ray crosses, which an edge's other rays share unless they end much nearer or farther
    let beams = lit.air.as_ref().map(|air| air.beams(nave, &lit.light, o, d, hit.t));
    if let (Some(air), Some(b)) = (&lit.air, beams) {
        rgb = air.veil(rgb, d, hit.t) + b;
    }
    if !hit.edge && !hit.turn {
        return Sample { rgb, steps, edge: false };
    }
    let across = if hit.edge { TURN } else { turn_pair(&hit, d, &dir) };
    let grid: &[(f32, f32)] = if hit.edge { &GRID } else { &across };
    for &(dx, dy) in grid {
        let d = dir(dx, dy);
        let h = nave.cast(o, d, pix);
        steps += h.steps;
        let mut c = shade(nave, lit, &h, d, pix);
        if let (Some(air), Some(b)) = (&lit.air, beams) {
            let b = if (h.t - hit.t).abs() <= 0.05 * hit.t { b } else { air.beams(nave, &lit.light, o, d, h.t) };
            c = air.veil(c, d, h.t) + b;
        }
        rgb = rgb + c;
    }
    Sample { rgb: rgb * (1.0 / (1 + grid.len()) as f32), steps, edge: true }
}

/// The two samples across a turning texel's crease: its way on the screen from the texel's axes as world offsets
/// (`dir` a texel along each, less the centre's), the pair square to it.
fn turn_pair(hit: &Hit, d: Vec3f, dir: &impl Fn(f32, f32) -> Vec3f) -> [(f32, f32); 2] {
    let (ax, ay) = (dir(1.0, 0.0) - d, dir(0.0, 1.0) - d);
    let (tx, ty) = (hit.crease.dot(ax) / ax.dot(ax).max(1.0e-20), hit.crease.dot(ay) / ay.dot(ay).max(1.0e-20));
    let l = (tx * tx + ty * ty).sqrt();
    if l.is_nan() || l <= 1.0e-6 {
        return TURN;
    }
    let (cx, cy) = (-ty / l * TURN_OFF, tx / l * TURN_OFF);
    [(cx, cy), (-cx, -cy)]
}
