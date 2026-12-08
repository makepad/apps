//! Night layers of the Sky mode: stars, the moon and the night glow.
//!
//! **Brightness.** Everything is scaled against the atmosphere's `SUN_IRRADIANCE`,
//! so the ratios inside the night are physical:
//! - a full moon is about 1/400000 of the sun, and its disc about as bright as a
//!   daytime sky;
//! - a dark moonless sky (glow_strength 1) is about 22 mag/arcsec²;
//! - a star's irradiance follows its magnitude.
//!
//! On top of that the night is *adapted*. As the sun sinks from the horizon to
//! −12°, the night layers are exposed up by NIGHT_ADAPTATION_EV, the way eyes and
//! night photographs adapt, and so is everything the sun lights ([`adaptation`]:
//! the sky and its ground, the clouds, the floors, the key), so the night keeps its
//! real ratio to the twilight: at −12° the natural glow overhead is about a tenth
//! of the twilight (a 22 mag/arcsec² sky against the twilight Koomen et al. 1952
//! measured: a fifth to a seventh), where the night lifted alone made it 90 times.
//! Three things follow:
//! - the daytime moon stays physical, faint against a blue sky;
//! - twilight hands over to night without a jump;
//! - a night map exports at levels a renderer can use.
//!
//! **Stars** sit on the celestial sphere and wheel with the solar hour around the
//! pole for the latitude (`crate::sun::celestial_rows`). They hang on the 3D grid
//! of the sky shader (`shaders/sky_dome.rs:171-193`), evaluated on the CPU:
//! - space is cut into cubes; each cube hashes one jittered point and holds a
//!   star where that point, normalised, meets the unit sphere. A cube lattice cut
//!   by the sphere gives a uniform field with no pinch at the poles;
//! - a star is a Gaussian of the perpendicular distance to it, of a fixed angular
//!   size: a sharp core plus a halo, so it neither aliases away at 512×256 nor
//!   lands on a single pixel at 8K;
//! - brightness follows a magnitude-like distribution, colour a B-V index drawn
//!   as the naked-eye sky's are distributed (Ballesteros 2012 takes it to a
//!   temperature), and the field is thicker along the Milky Way.
//!
//! **Extinction.** Everything from beyond the air (stars, the moon, the airglow's
//! shells, the Milky Way, the nebulas, the aurora) is dimmed and reddened by the
//! scene's own atmosphere: its transmittance to space (`Atmosphere::transmittance`),
//! haze, air and ozone included, tabulated over the elevation once per map.
//!
//! **Moon.** A sphere lit from the sun's direction, so its phase follows the
//! sun-moon geometry.
//! - The terminator is where the surface turns away from the sun (n·sun = 0).
//! - The lit side's light spreads as Hapke's law has it for the Moon's rough
//!   regolith (Helfenstein & Veverka 1987), drawn as its lunar-Lambert fit: a full
//!   moon is flat bright out to the limb (the dust scatters back; a Lambert ball
//!   would darken), and as the phase grows the light gathers toward the middle of
//!   the bright limb and the horns fade in the rough surface's shadows.
//! - Its whole light follows the measured lunar phase law (Allen: m = -12.73 +
//!   0.026|a| + 4e-9 a^4, the opposition surge included), so a quarter moon is
//!   about a tenth of a full one.
//! - Earthshine, the ashen light, lights the night side: the sunlit Earth at its
//!   phase seen from the moon and its measured albedo (Goode et al. 2001), sent
//!   back as a full moon is, and bluer (Thejll et al. 2014). About 11 stops under
//!   a crescent's brightest part, none at full.
//! - Its light scatters in the air through the same `Atmosphere` the sun's day sky
//!   comes from, with the moon as its sun: the blue sky, the aureole, the haze and
//!   the stratosphere, the multiple scattering and the ground's bounce all follow.
//! - Its face is the near side, generated (`moon_face`): the maria where the real ones
//!   are, the bright highlands and ray craters, and the relief, which bends the normal
//!   the light law reads, so it shows along the terminator and never on the night
//!   side. The earthshine lights the night side through the same albedo. The face is
//!   scaled per phase so the disc's whole light is what Allen's law gives, as before.
//! - Its north: the Moon's equator holds the sun (to 1.5 degrees) and faces the Earth
//!   (to its libration), so its axis is square to the plane of the sun, the Earth and
//!   the moon, on the celestial north's side; near full or new moon, where that plane
//!   is lost, the celestial pole (`moon_frame`). The terminator then runs from the
//!   moon's north to its south at every placing, as on the real moon, and a moon east
//!   of the sun (waxing) shows its eastern maria (Crisium) first.
//!
//! **Glow** is the natural night sky's own light, 22 mag/arcsec² at the zenith at
//! strength 1:
//! - airglow's lines, each a thin shell: OI 557.7 nm (green, 97 km), Na 589.3 nm
//!   (92 km) and OI 630.0 nm (red, 250 km), at a quiet night's zenith rayleighs;
//! - the continuum (airglow's own, the zodiacal light, the faint stars), a third
//!   in a shell at 90 km and the rest even over the sky;
//! - the shells brighten toward the horizon by van Rhijn's factor and the air
//!   dims them over the shell's own air mass (Krisciunas & Schaefer 1991: the
//!   light the air scatters back in makes up the rest), so with a clear sky the
//!   glow near the horizon is about 1.2 to 1.3 times the zenith's (dark-sky
//!   photographs: 1.1 to 1.2) and a little warm; haze dims it there.
//!
//! **A town's glow** (light pollution): the light a town sends up, scattered once
//! by the air and the haze toward the viewer (Garstang 1986), tabulated over the
//! elevation and the azimuth from the town once per map.
//!
//! **Open space** (plan hdri-space, `SkyParams::open_space`): the stars, the Milky Way and the nebulas are drawn
//! whatever the sun's height, at their own level instead of the night's lift (the star grain's `bright_ev` for the
//! stars, its `grain_ev` for the band and the nebulas, the light of stars too faint to resolve), with no
//! glow, no moonlit air, no town and no aurora (there is no air), and down to the nadir unless a floor is on.
//!
//! **The star grain** (`NightParams::star_grain`): a second, dense field of faint sharp stars on its own finer grid,
//! each jittered over its whole cell (the middle half of a cell, on a grid this fine, laid the stars out as a visible
//! lattice), and the field's own stars drawn sharper. A star narrower than the lookup is spread over its texel, its
//! light kept, as far as the 3x3x3 gather reaches. With it the deep sky in open space takes a wide-field photograph's
//! statistics (`space_density`): the faint stars' counts rising steeply toward the faint end, a photograph's colours, a
//! density that thickens along a band and thins away from it in clumps and voids, loose clusters, dark rifts along the
//! band that dim and redden what lies behind, the soft glow of the stars too faint to resolve, and the bright stars'
//! little bloom; under air the grain is an even field of faint stars under the night's own.

use makepad_draw::*;
use super::atmosphere::{Atmosphere, SUN_IRRADIANCE};
use super::aurora::{Aurora, AURORA_BARE_TEXEL};
use super::moon_face::{self, MoonFace};
use super::milky_way::MilkyWay;
use super::nebulas::Nebulas;
use super::space_nebula::SpaceNebula;
use super::noise::{fbm3_frac_full, hash01, hash_u32, octaves_for, warp3};
use super::spectrum;
use super::studio::{kelvin_to_rgb, light_frame, project, LightFrame};
use super::{dome_look, AtmosphereParams, EnvSun, LightPollutionParams, NebulaParams, NightParams, StarGrainParams, SunDiscParams, SunMode, SunParams, DOME_COLUMNS, DOME_ROWS};
use crate::sky::luminance;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
use std::sync::Arc;

/// Clamps into [lo, hi]. A NaN becomes `lo`.
fn sane(x: f32, lo: f32, hi: f32) -> f32 {
    x.max(lo).min(hi)
}

/// The local solar hour that turns the star dome (`celestial_rows`).
///
/// **Time mode.** The clock is corrected to the longitude:
/// solar = clock + longitude/15 − tz_offset. The equation of time is ignored, and
/// the stars follow the solar hour, not sidereal time (a known limitation).
///
/// **Manual mode.** There is no clock, so one is read off the sun's azimuth: east
/// is 6 h, the noon side 12 h, west 18 h. The stars therefore turn as the sun is
/// dragged.
pub fn star_hours(sun: &SunParams) -> f32 {
    let hours = match sun.mode() {
        SunMode::Time => sun.hour + sun.longitude / 15.0 - sun.tz_offset,
        SunMode::Manual => {
            let az = sun.azimuth_deg;
            if sun.latitude >= 0.0 {
                12.0 + (az - 180.0) / 15.0
            } else {
                // South of the equator the noon sun stands north, and the day runs
                // from east through north to west.
                let from_north = (az + 180.0).rem_euclid(360.0) - 180.0;
                12.0 - from_north / 15.0
            }
        }
    };
    if hours.is_finite() { hours.rem_euclid(24.0) } else { 12.0 }
}

/// EV the night layers are lifted by once the sun is 12 degrees down (see the module notes).
pub(crate) const NIGHT_ADAPTATION_EV: f32 = 10.0;

/// The night's adaptation for the sun along `sun_dir` (the map's frame): 1 with the sun up, rising smoothly as it
/// sinks (NIGHT_ADAPTATION_EV x smoothstep(0, 12, depression) in EV) to 2^NIGHT_ADAPTATION_EV once it is 12 degrees
/// down. The night layers are lifted by it ([`NightSky::new_par`]), and so is everything the sun lights
/// (`Atmosphere::lifted`, which the Env's sky is built with), so twilight keeps its real ratio to the night.
///
/// **One unit for the night** (the owner's main session, 2026-11-19): the map's unit stays this adapted one, and every
/// absolute lamp composed with a twilight or night sky (a room's lamps beside its windows, the skyline's lit windows,
/// the building kit's and the office's lamps) is multiplied by the same factor, so a lamp keeps its physical ratio to
/// the sky at every sun depth. Callers that hold an elevation read [`adaptation_at`], the same function; [`adaptation_ev`]
/// is its log2, in EV.
///
/// The callers: the Env's sky and everything it lights (lib.rs, `Atmosphere::lifted`), the night layers (here), the
/// skyline's lamps (`SkylineLight::adaptation`, the app's `skyline_strip::lamp_gain`) and a studio's lamps where it
/// looks out at a sky (a hybrid room, a window filled with sky: lib.rs, `Env::new_for_bake_par`, a gain on each lamp's
/// level after clamp() holds its EV, `Studio::new_with`) and a road's street lamps (floor.rs `LAMP_INTENSITY`, set in the
/// full night's unit, by twilight times this over the full night's: lib.rs `Env`, `with_lamps_lit`). Not yet: the lights
/// hung against the sky in Sky mode (a softbox
/// or panel over a night sky stays in the unadapted unit; no preset hangs one at night), and the building kit's and
/// the office's lamps on their branches.
pub fn adaptation(sun_dir: Vec3f) -> f32 {
    adaptation_at(sun_dir.y.clamp(-1.0, 1.0).asin().to_degrees())
}

/// [`adaptation`] for the true sun `sun_elevation_deg` degrees up (negative below the horizon): 1 with the sun up,
/// 2^(10 smoothstep(0, 12, depression)) as it sinks: x49 at -6.5 degrees, x1024 from -12.
pub fn adaptation_at(sun_elevation_deg: f32) -> f32 {
    2.0f32.powf(adaptation_ev_at(sun_elevation_deg))
}

/// [`adaptation`]'s log2, in EV: 0 with the sun up, 10 smoothstep(0, 12, depression) as it sinks, 10 from -12 degrees.
pub fn adaptation_ev(sun_dir: Vec3f) -> f32 {
    adaptation_ev_at(sun_dir.y.clamp(-1.0, 1.0).asin().to_degrees())
}

/// [`adaptation_at`]'s log2, in EV.
pub fn adaptation_ev_at(sun_elevation_deg: f32) -> f32 {
    NIGHT_ADAPTATION_EV * smoothstep(0.0, 12.0, -sun_elevation_deg)
}

// ---- Stars ----

/// Cells per unit along each axis of the 3D grid the stars hang on. At the unit
/// sphere a cell is 1/STAR_GRID rad, about 2.1 degrees, across. About
/// 4π·STAR_GRID²·(2·STAR_SHELL) = 9,200 cells reach the sphere.
const STAR_GRID: f32 = 27.0;
/// A cell holds a star only when its jittered point lies within this many cells
/// of the unit sphere. Together with the reach it keeps every star inside the
/// 3x3x3 gather of the directions that see it: STAR_GRID x reach + STAR_SHELL < 1.
const STAR_SHELL: f32 = 0.5;
/// Share of the shell's cells that hold a star at `stars` = 1 (about 8,200 stars
/// over the sphere before the Milky Way boost; 4,100 at the default 0.5, 4,700
/// with the boost, as measured). The naked-eye sky holds about 9,000 stars to
/// magnitude 6.5.
const STAR_KEEP_MAX: f32 = 0.9;
/// The field is denser along the Milky Way: the keep share is multiplied by
/// 1 + MILKY_WAY_BOOST at the galactic equator, falling off as a Gaussian in the
/// sine of the galactic latitude with MILKY_WAY_SIN_HALF (sin 10 degrees) as its width.
const MILKY_WAY_BOOST: f32 = 1.0;
const MILKY_WAY_SIN_HALF: f32 = 0.17;
/// Faintest magnitude drawn.
///
/// Star counts grow about 3.2x per magnitude (10^0.5). A cell's hash h in (0, 1]
/// therefore maps to the magnitude m = LIMIT + 2·log10(h), and its flux relative to
/// the faintest star is h^-0.8.
pub(super) const STAR_MAG_LIMIT: f32 = 6.5;
/// h is floored so the brightest star is magnitude -1.5 (Sirius is -1.46).
const STAR_HASH_FLOOR: f32 = 1.0e-4;
/// The sun's apparent magnitude. A magnitude 0 star gives SUN_IRRADIANCE x 10^(0.4 x -26.74).
const SUN_MAGNITUDE: f32 = -26.74;
/// The Milky Way and the nebulas show from astronomical twilight on (plan hdri-7 §2: "visible only in astronomical
/// twilight and darker"): smoothstep(12, 18, -sun elevation). The stars are full from -12 already, and the lifted
/// night would otherwise show the band at full contrast in nautical twilight.
pub(super) const ASTRO_FADE_DEG: (f32, f32) = (12.0, 18.0);
/// Square arcseconds in a steradian: (180 / pi x 3600)^2.
const ARCSEC2_PER_SR: f32 = 4.254_517e10;
/// The SQM conversion: a sky of 0 mag/arcsec² shines 10.8e4 cd/m².
const SQM_CD_M2: f32 = 10.8e4;

/// A surface brightness `mu` (mag/arcsec²) as unadapted engine luminance, on the stars' own anchor (a magnitude-mu
/// star in every square arcsecond): 17.13 x 10^(-0.4 mu). Plan hdri-7 (the Milky Way, the nebulas).
pub(super) fn mag_arcsec2_to_radiance(mu: f32) -> f32 {
    SUN_IRRADIANCE * 10.0f32.powf(0.4 * (SUN_MAGNITUDE - mu)) * ARCSEC2_PER_SR
}

/// cd/m² per unadapted engine unit, from the SQM conversion on the same anchor: about 6303 (the sun's 20 units of
/// irradiance are then about 126 klx). Plan hdri-7 (the aurora's lines, `spectrum::line_xyz_per_rayleigh`).
pub fn cd_m2_per_engine_unit() -> f32 {
    SQM_CD_M2 / mag_arcsec2_to_radiance(0.0)
}
/// A star is two parts, both of a fixed angular size:
/// - a sharp core, about a pixel at 4K;
/// - a halo about half a pixel wide at 512x256, which keeps the brighter stars
///   visible in the preview.
const STAR_SIGMA_CORE: f32 = 0.05 * PI / 180.0;
const STAR_SIGMA_HALO: f32 = 0.35 * PI / 180.0;
const STAR_CORE_SHARE: f32 = 0.6;
/// Squared reach of a star: 3 halo sigmas (1.05 degrees), as the sine of the angle.
pub(super) const STAR_REACH2: f32 = 9.0 * STAR_SIGMA_HALO * STAR_SIGMA_HALO;
/// The Gaussians are cut at 3 sigma and lowered by their value there, so they reach
/// zero smoothly. These are e^-4.5, and the mass left relative to 2 pi sigma^2,
/// which is 1 - 5.5·e^-4.5.
const GAUSS_FLOOR: f32 = 0.011_108_997;
const GAUSS_MASS: f32 = 0.938_900_5;
const STAR_COLORS: usize = 16;
/// Stars look paler than their blackbody colour; this share of it is kept.
const STAR_SATURATION: f32 = 0.6;

/// With the star grain on, the field's own stars are drawn sharper: a core and a soft edge, no rays.
const SHARP_SIGMA_CORE: f32 = 0.02 * PI / 180.0;
const SHARP_SIGMA_HALO: f32 = 0.03 * PI / 180.0;
const SHARP_CORE_SHARE: f32 = 0.7;
/// The widest a star of the field may be spread over a lookup and still lie within its 3x3x3 gather: the middle-half
/// jitter keeps a star within half a cell of the shell, so 3 sigma stay under half a cell.
const SHARP_SIGMA_MOST: f32 = 0.5 / (3.0 * STAR_GRID);
/// The star grain: cells per unit (a cell about 0.32 degrees), each holding at most one star jittered over the whole
/// cell, about 4 pi GRAIN_GRID² = 412 000 shell cells; the stars' sharp core and edge; the widest spread (a whole-cell
/// jitter keeps a star within half a cell of the shell, so 3 sigma stay under half a cell, about 0.053 degrees).
const GRAIN_GRID: f32 = 181.0;
const GRAIN_SIGMA_CORE: f32 = 0.015 * PI / 180.0;
const GRAIN_SIGMA_HALO: f32 = 0.025 * PI / 180.0;
const GRAIN_CORE_SHARE: f32 = 0.9;
const GRAIN_SIGMA_MOST: f32 = 0.5 / (3.0 * GRAIN_GRID);
/// The grain's cells hold a star with GRAIN_KEEP_MEAN x density x the field's density where it is (`space_density`,
/// 1 on the sky's mean), at most GRAIN_KEEP_MOST: a third of the cells on the mean, so the stars fall as chance has
/// them (one star in every cell lays them out as evenly as a screen's noise) and a dense band can still double them.
const GRAIN_KEEP_MEAN: f32 = 0.45;
const GRAIN_KEEP_MOST: f32 = 0.95;
/// The grain's magnitudes: counts grow 10^0.35 a magnitude, as faint field stars' do (Bahcall & Soneira 1980, from
/// magnitude 8 to 16), so a cell's hash h in (GRAIN_HASH_FLOOR, 1] is a flux of h^-GRAIN_FLUX_POWER faintest stars
/// (0.4 / 0.35): over nine magnitudes, a few hundred bright among a hundred thousand faint. The faintest are set
/// GRAIN_FAINT under the grain's level, so they sink into the dark as a photograph's do.
const GRAIN_FLUX_POWER: f32 = 1.14;
const GRAIN_HASH_FLOOR: f32 = 5.0e-4;
const GRAIN_FAINT: f32 = 0.5;
/// In space the stars take a photograph's colours, this share of their black body's (the naked eye's STAR_SATURATION
/// is paler): blue-white, white, yellow, orange and a few red.
const SPACE_STAR_SATURATION: f32 = 0.85;
/// The space field's density (`space_density`): a band round the galactic equator (BAND_SIN wide in the sine of the
/// latitude, its course bent by BAND_BEND), over BAND_FLOOR of its peak away from it; clumps and voids, a log-normal of
/// CLUMP over a slow noise (features about 20 degrees); the whole scaled to 1 on the sky's mean (DENSITY_NORM, the
/// band's mean 0.38 times the log-normal's 1.2).
const BAND_SIN: f32 = 0.2;
const BAND_BEND: f32 = 0.12;
const BAND_FLOOR: f32 = 0.25;
const CLUMP: f32 = 5.0;
const DENSITY_NORM: f32 = 2.18;
/// Loose clusters: a coarse grid of CLUSTER_GRID cells a unit (a cell about 9.5 degrees), each holding a cluster with
/// CLUSTER_SHARE (more along the band) at a point anywhere in the cell, kept where that point lies within half a cell of
/// the sphere (so they fall on the sky evenly at random, with no lattice, and the 3x3x3 gather round a look holds every
/// one that reaches it), CLUSTER_RADIUS degrees in radius and its density CLUSTER_BOOST over the field's at its middle,
/// falling as a Gaussian.
const CLUSTER_GRID: f32 = 6.0;
const CLUSTER_SHARE: f32 = 0.43;
const CLUSTER_RADIUS: (f32, f32) = (0.3, 1.6);
const CLUSTER_BOOST: (f32, f32) = (2.0, 7.0);
/// The dust along the band (`space_density`): dark rifts whose optical depth is a log-normal of a warped noise,
/// RIFT_TAU at its mean, within RIFT_SIN of the band's course; they dim and redden what lies behind as interstellar dust
/// does (RIFT_EXTINCTION per channel over V, R_V 3.1).
const RIFT_TAU: f32 = 1.4;
const RIFT_SIN: f32 = 0.16;
const RIFT_EXTINCTION: Vec3f = vec3f(0.78, 1.0, 1.30);
/// The light of the stars too faint to resolve, a soft glow that follows the density: SPACE_GLOW faintest stars' light
/// per steradian on the sky's mean, with the colour of an old population (a little warm).
const SPACE_GLOW: f32 = 4.0e4;
const SPACE_GLOW_RGB: Vec3f = vec3f(1.06, 1.0, 0.9);
/// The field's stars in space carry a little bloom: a soft Moffat halo (beta 2.5, its width BLOOM_ALPHA, cut at
/// BLOOM_REACH degrees) with BLOOM_SHARE of the light, so the bright stars stand out with a soft glow, no rays.
const BLOOM_ALPHA: f32 = 0.025 * PI / 180.0;
const BLOOM_REACH: f32 = 0.4 * PI / 180.0;
const BLOOM_SHARE: f32 = 0.04;
/// Over how much (sine) the stars fade in above a floor's horizon in open space (no air dims them there): about a
/// 4K texel.
const SPACE_HORIZON_SOFT: f32 = 1.5e-3;
/// The grain's own hash stream (it never re-rolls the field's stars).
const GRAIN_SALT: u32 = 0x4752_4149;

// ---- Moon ----

/// The Moon's albedo.
/// - A full moon's disc is ALBEDO x SUN_IRRADIANCE / pi, about 0.76 before extinction.
/// - Its illuminance is about 1/400000 of the sun's.
const MOON_ALBEDO: f32 = 0.12;
/// Moonlight is a little redder than sunlight.
const MOON_TINT: Vec3f = vec3f(1.05, 1.0, 0.92);
/// Earthshine (the ashen light): the sunlit Earth lights the moon's night side (`earthshine`).
/// - The Earth is a Lambert sphere of albedo EARTH_ALBEDO: the earthshine photometry of Big Bear measures the Earth's
///   albedo at 0.297 +- 0.005 (Goode et al. 2001, GRL 28, 1671), as the apparent albedo p* of Qiu et al. 2003 (JGR 108,
///   4709) and Pallé et al. 2003 (JGR 108, 4710): the albedo of the Lambert sphere that reflects as the real Earth does at
///   that phase. The weather moves it by a few percent from night to night; it is held here.
/// - Seen from the moon the Earth shows at the supplement of the moon's phase angle (full at new moon), EARTH_RADIUS_KM
///   across MOON_DISTANCE_KM (the mean distance): its light on the moon is p* x 2/3 Phi x (R / d)^2 of the sunlight, Phi
///   the Lambert sphere's phase function, at most 5.5e-5 (a full Earth).
/// - It lights the moon from almost straight behind us, so the moon sends it back at under a degree of phase
///   (EARTHSHINE_PHASE_DEG; the Earth is 1.9 degrees across from the moon): as a full moon does, even over the disc, the
///   opposition surge included.
/// Against a full moon's disc the ashen light is then 5.4e-5 at new moon, 4.3e-5 on a crescent at 140 degrees of phase
/// (about 11 stops under the crescent's brightest part: photographs show it with the crescent blown out), 1.7e-5 at a
/// quarter and none at full.
const EARTH_ALBEDO: f32 = 0.30;
const MOON_DISTANCE_KM: f32 = 384_400.0;
const EARTHSHINE_PHASE_DEG: f32 = 1.0;
/// Earthlight is bluer than sunlight (the sunlit Earth's Rayleigh sky): the earthlit side of the moon measures 0.150 +-
/// 0.005 mag bluer in B-V than its sunlit side (Thejll et al. 2014, A&A 563, A38). As a smooth spectral slope through B
/// (445 nm) and V (551 nm), lambda^-0.65, at the channels' 610, 550 and 465 nm: 0.94, 1, 1.12 over the moonlight's colour,
/// its luminance kept.
const EARTHSHINE_TINT: Vec3f = vec3f(0.94, 1.0, 1.12);
/// How the moon's light spreads over its face: Hapke's law (Hapke 1981, JGR 86, 3039; 1984, Icarus 59, 41) with the
/// Moon's disk-integrated parameters of Helfenstein & Veverka (1987, Icarus 72, 342): single-scattering albedo 0.21, a
/// Henyey-Greenstein lobe of asymmetry -0.18 (backward), the shadow-hiding opposition surge of amplitude 2.01 and width
/// 0.07, and a mean slope of 20 degrees (the Moon's macroscopic roughness, Hapke 1984).
/// - The surge is the same over the whole face (the phase angle is, to a quarter of a degree), so it shapes only the whole
///   light (Allen's law, which the face is scaled to) and the earthshine.
/// - The roughness and the multiple scattering shape the face: a full moon stays flat out to the limb, and as the phase
///   grows the light gathers toward the middle of the bright limb and the horns fade, where Lommel-Seeliger kept a
///   rim twice the middle's out to the cusps.
const HAPKE_W: f32 = 0.21;
const HAPKE_XI: f32 = -0.18;
const HAPKE_B0: f32 = 2.01;
const HAPKE_H: f32 = 0.07;
const HAPKE_SLOPE_DEG: f32 = 20.0;
/// The face is drawn as the lunar-Lambert mix (McEwen 1991, Icarus 92, 298), L x Lommel-Seeliger + (1 - L) x Lambert,
/// with L fitted to the Hapke face by least squares over a FACE_FIT_N x FACE_FIT_N grid of the disc once per map
/// (`lunar_lambert_share`): within 3 to 9 % RMS of it from 0 to 160 degrees of phase, cheap per texel and the same in
/// the app's preview. L is 1 at full moon, 0.64 at 30 degrees, 0.20 at a quarter and 0 past 120 degrees: within 0.06 of
/// McEwen's lunar L(g) = 1 - 0.019 g + 2.42e-4 g^2 - 1.46e-6 g^3 up to a quarter, where his polynomial holds.
const FACE_FIT_N: usize = 40;
/// Width of the soft limb, as a fraction of the radius.
const MOON_LIMB: f32 = 0.06;
/// The moon's whole light falls with the phase angle a as Allen's lunar phase law (Astrophysical Quantities):
/// m(a) - m(0) = 0.026 |a| + 4e-9 a^4 (a in degrees). Past this angle (a crescent two days from new) the law is
/// not measured, and the scale it gives over the face's own fall is held.
const MOON_PHASE_MAX_DEG: f32 = 165.0;
/// The moonlit sky's atmosphere is built only while the moon is no lower than this (sine of the elevation, about
/// -6 degrees): lower, its twilight in the air is far below the night glow.
const MOON_AIR_MIN_SIN: f32 = -0.1;
/// What share of a lookup's texel the moon's face is filtered over (`NightSky::moon_at`). A bake refines the texels of
/// a disc under HOT_MAX_TEXELS texels in radius as the mean of 8 x 8 lookups over each (`refine_hot_spots`): half a
/// texel each, and the mean does the rest. A larger disc is read once at each texel's centre, so over the whole texel:
/// read over half, the face's detail between the map's Nyquist limit and twice it folded back (a 10 degree quarter
/// moon in an 8K map moved a quarter texel changed by 14 to 20 % RMS against the same image moved without aliasing,
/// 5 to 7 % read over the whole texel, as a fine box filter does).
const MOON_FOOTPRINT_REFINED: f32 = 0.5;
const MOON_FOOTPRINT: f32 = 1.0;
/// How firmly the celestial pole holds the moon's north while the plane of the sun, the Earth and the moon narrows
/// toward full or new moon (`moon_frame`): the pole and the plane weigh the same about 8 degrees from full.
const MOON_POLE_HOLD: f32 = 0.02;

// ---- Glow ----

/// Zenith glow radiance before adaptation at the default glow_color and strength 1 is luminance([0.02, 0.03, 0.06])
/// x GLOW_SCALE (G0, 3.0e-8 at SUN_IRRADIANCE 20): a dark rural sky, about 22 mag/arcsec²; strength 10 is a
/// suburban one. Tied to the sun's scale like every other night level.
const GLOW_SCALE: f32 = 5.0e-8 * SUN_IRRADIANCE;
/// The default glow colour: at it the glow is the physical one (the lines' own colours and CONTINUUM_TINT), and the
/// glow colour tints the whole glow, the lines and the continuum alike, channel by channel against it: black turns it
/// off.
const DEFAULT_GLOW_COLOR: [f32; 3] = [0.02, 0.03, 0.06];
/// The night sky's emission lines: wavelength (nm), zenith intensity on a quiet night at solar mean (rayleighs) and
/// the emitting shell's height (km). OI 557.7 nm 100-250 R over the solar cycle at 95-100 km; Na D 30-150 R
/// (strongest in winter) at about 92 km; OI 630.0 nm 50-100 R in a broad layer near 250 km (Roach & Gordon, The
/// Light of the Night Sky). The green line is taken at a very quiet night's 60 R, measured against Poly Haven's
/// Rogland clear night (the r, g, b shares of its sky at 10, 30 and 70 degrees): its shell gains on the even
/// continuum toward the horizon, almost all of it in green, and at 120 R the sky's green share ran 0.025 over the
/// photograph's at 10 degrees and 0.019 at 30 (olive); at 60 R every share is within 0.015.
const AIRGLOW_LINES: [(f32, f32, f32); 3] = [(557.7, 60.0, 97.0), (589.3, 50.0, 92.0), (630.0, 60.0, 250.0)];
/// The continuum's colour (luminance 1 once normalised): airglow's own, the zodiacal light and the faint stars
/// together, fitted with the green line's strength to the Rogland photograph's shares at 10, 30 and 70 degrees
/// (r, g, b: 0.380, 0.339, 0.281; 0.357, 0.329, 0.314; 0.325, 0.332, 0.343).
const CONTINUUM_TINT: Vec3f = vec3f(0.85, 1.0, 1.27);
/// The continuum's shell height (km), and the share of it that comes from beyond the air and lies evenly over the
/// sky instead: of a dark site's V-band sky the lines are about 30 %, airglow's own continuum about 25 % and the
/// zodiacal light and the faint stars about 45 % (Leinert et al. 1998), so about 0.65 of the continuum.
const CONTINUUM_KM: f32 = 90.0;
const CONTINUUM_EVEN: f32 = 0.65;
/// The share of the direct light's reddening the natural glow keeps toward the horizon (`Airglow::exact`): about half
/// of the light there is scattered back in, and bluer. At 1 the sky from 15 to 40 degrees went khaki and at the
/// horizon orange where photographs are grey.
const GLOW_REDDENING: f32 = 0.5;
const EARTH_RADIUS_KM: f32 = 6371.0;
/// Rows of the extinction table, over sqrt(sin elevation) from the horizon to the zenith.
const EXTINCTION_ROWS: usize = 48;
/// Rows of the natural glow's table (`Airglow::seen`), over sqrt(sin elevation) from the horizon to the zenith as the
/// extinction's. Read linearly it is within 0.04 % of `Airglow::exact` over the whole range of the air (the worst with
/// the haze, the air and the ozone at 10 and the stratosphere at 20, 9 degrees up; 4e-6 in the default air), where
/// 256 rows were 0.15 % off.
const GLOW_ROWS: usize = 512;

// ---- A town's glow ----

/// The town's dome is tabulated over the elevation (squared scale, rows) and the azimuth away from the town
/// (squared scale, columns), along each view ray in DOME_STEPS steps out to where the ray leaves the scattering air,
/// fine where it passes the town and growing away from there (`town_scatter`): at each step the town's light scattered
/// once (its even disc, `TownAir::first`) and twice (`SecondLight`).
const DOME_ROWS_N: usize = 32;
const DOME_COLUMNS_N: usize = 48;
const DOME_STEPS: usize = 96;
/// Light is scattered only below this height (the air above holds a thousandth of it).
const DOME_TOP_M: f32 = 40_000.0;
/// The town's lit area: a disc of this radius at Strength 1 (a town of 100 000), growing as the square root of the
/// people (the same density), held to TOWN_RADIUS_RANGE_M; a city's own radius (`LightPollutionParams::radius_km`)
/// spreads its people over that disc instead, so a dense core is denser. Its light leaves the disc evenly; the town's
/// haze (`URBAN_HAZE`) thins out over TOWN_SOFT of the radius round its edge.
const TOWN_RADIUS_M: f32 = 3_000.0;
const TOWN_RADIUS_RANGE_M: (f32, f32) = (1_000.0, 20_000.0);
const TOWN_SOFT: f32 = 0.5;
/// The even disc's light at a point (`TownAir::first`): rings round the point's foot, one for each of DOME_RINGS angles
/// from the vertical across those the disc fills, each ring's arc inside the disc exactly (`ring_in_disc`). Seven soft
/// lamps read the zenith inside a town of 4 km 0.67 to 0.75 of an even disc's, 61 of them still 0.95. The light scattered
/// twice is smooth over its table's directions, which take SECOND_RINGS.
const DOME_RINGS: usize = 16;
const SECOND_RINGS: usize = 12;
/// Urban aerosol: the haze over a town's lit disc is 1 + URBAN_HAZE times the country's round it, with the haze's
/// albedo, lobe and scale height: at Haze 1 an optical depth of 0.28 at 550 nm against 0.07 outside (a city's is about
/// 0.2 to 0.4, its night air humid under a shallow boundary layer, a visibility of 10 to 15 km). Over a core it scatters
/// the town's own light back down. It thickens the air over the disc alone: in the air round it as on the light's way
/// to there, only the part of that way over the disc (`TownAir::urban_share`).
const URBAN_HAZE: f32 = 3.0;
/// The town's light scattered twice (`SecondLight`): the light scattered once arriving at a point is tabled over the
/// point's height over the town's plane (SECOND_HEIGHTS rows, squared to SECOND_TOP_M), its distance from the town's
/// centre (SECOND_RHOS columns over rho / (rho + R) to SECOND_RHO_T_MAX, then SECOND_FAR in the log of the distance out
/// to SECOND_FAR_M, past the farthest air a town 300 km off lights) and the direction it arrives from (SECOND_POLAR
/// cosines over the sphere times SECOND_AZIMUTHS azimuths over the half turn the town's plane mirrors), each a march of
/// SECOND_STEPS steps; scattered again toward each direction by the air's and the haze's phase (normalised over the
/// table's directions, so the haze's narrow lobe keeps its energy), each per unit of its medium, which the dome takes at
/// the point's own height over the curved ground. Held to a Monte Carlo of every order through the same medium (the
/// town's haze over its disc alone, a flat ground; 16 seeds of 100 000 paths, the next event to the disc taken by area
/// and by solid angle under the balance heuristic): the light scattered once within 0.1 % over a core, 0.5 to 0.8 % low
/// 8 to 50 km off (the same integral by quadrature agrees), the light scattered twice 1.5 % over it over a core, 8 % low
/// 8 km off, 9 % 20 km off (45 degrees) and 5 % 50 km off (10 degrees), every order's sky within 0.5 % over a core and
/// 3, 6 and 1 % low 8, 20 and 50 km off. Those are this grid's, whose errors partly offset: over a core its heights and
/// its polar cosines each read the light scattered twice about 4 % high and its marches' steps about 3 % low (four
/// times the steps: +3 %, +4 % 20 km off); with the rings, heights, distances, cosines and azimuths all refined it
/// reads 2 % low over a core and 6 to 7 % low 8, 20 and 50 km off, before the steps' 3 to 4 %, a remainder of a few
/// per cent whose cause is not named. The light scattered twice arrives at a point far from the town from a narrow
/// fan of azimuths (the town's disc): with 8 azimuths over the half turn it was 27 % low 20 km off and 37 % low 50 km
/// off, with 16 within 12 % and 8 %. Toward a town 20 km off at 15 degrees it is 18 % low (every order 6 %): it
/// arrives there within a few degrees of level, where the nearest of the table's polar cosines lie 6 degrees off (20
/// cosines raise it 36 %, finer distances lower it 10 %, all finer leave it 5 % low). The earlier reference's next
/// event took a point of the disc by area alone, whose 1/r^2 near the ground made the light scattered twice heavy-tailed
/// (a seed spread 37 %, one 2.5 times the median): its median of six seeds read the second order 12 % low over a core,
/// most of the 15 to 20 % excess round 3 found there, the rest the rings' midpoints (`TownAir::first`); and a flat
/// ground lights a town 50 km off 5.6 % more than the dome's curved one, its 10 % deficit there (round 5's S1 of the
/// owner's lane, 2026-11-22).
const SECOND_HEIGHTS: usize = 12;
const SECOND_TOP_M: f32 = 30_000.0;
const SECOND_RHOS: usize = 16;
const SECOND_RHO_T_MAX: f32 = 0.99;
const SECOND_FAR: usize = 6;
const SECOND_FAR_M: f32 = 1_100_000.0;
const SECOND_POLAR: usize = 10;
const SECOND_AZIMUTHS: usize = 16;
const SECOND_STEPS: usize = 16;
/// The third and later orders of the town's light (`SecondLight::higher`): the third is tabled as the second is, from
/// the light scattered twice arriving at each point from every direction; in the Monte Carlo of the same medium each
/// later order is a share of the one before it no larger than the third's of the second's (0.25 to 0.28 within 50 km,
/// 0.4 20 km off at 45 degrees; the fourth and later 0.25 to 0.35 of the third), so the series is closed with that share at each point,
/// r the third order's fluence over the second's there, in each channel (blue's own series is the longer: its air
/// scatters about twice as much): the third's table over 1 - r. Over the series the share cannot reach 1 (each order
/// is a part of the light still in the air), but this pointwise ratio can, where the light scattered once hardly
/// reaches (high and far columns: with a clear air about a twelfth of the points in green and a quarter in blue reach
/// this bound, more in thick air). Those points light the sky a viewer sees very little: a bound of 0.5 in place of
/// 0.9 moves the sky by under 0.1 % within 20 km and blue by 1.4 % 50 km off; one ratio from the luminance for all
/// three channels would cut blue's longer series by 1 to 4 % within 20 km and 4.5 % 50 km off (round 3's review of the
/// owner's lane P2, 2026-11-20).
const HIGHER_RATIO_MAX: f32 = 0.9;
/// The town's tables' resolutions (the dome's rows and columns, its view rays' steps and rings, and the light scattered
/// twice's heights, distances, directions, steps and rings): DOME_FULL a released bake's and an export's, DOME_HELD a
/// held drag's (the owner's lane P3: a drag of Size, Distance, Air or Haze rebuilt the full ones on every step, about
/// 2.2 s serial), as the floor's held drags take a coarse mirror and the release the full one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DomeGrid {
    rows: usize,
    columns: usize,
    steps: usize,
    rings: usize,
    heights: usize,
    rhos: usize,
    far: usize,
    polar: usize,
    azimuths: usize,
    second_steps: usize,
    second_rings: usize,
}

impl DomeGrid {
    /// The light scattered twice's columns: `rhos` over rho / (rho + R) to SECOND_RHO_T_MAX, then `far` more, even in
    /// the log of the distance from there out to SECOND_FAR_M (or twice the near ones' last), so a small town far off
    /// reads the light scattered twice round the viewer where the viewer is, not held at the near columns' edge.
    fn columns2(&self) -> usize {
        self.rhos + self.far
    }

    /// The table's directions: `polar` cosines' midpoints over the sphere and `azimuths` over the half turn.
    fn dirs(&self) -> usize {
        self.polar * self.azimuths
    }
}

const DOME_FULL: DomeGrid = DomeGrid {
    rows: DOME_ROWS_N,
    columns: DOME_COLUMNS_N,
    steps: DOME_STEPS,
    rings: DOME_RINGS,
    heights: SECOND_HEIGHTS,
    rhos: SECOND_RHOS,
    far: SECOND_FAR,
    polar: SECOND_POLAR,
    azimuths: SECOND_AZIMUTHS,
    second_steps: SECOND_STEPS,
    second_rings: SECOND_RINGS,
};
/// Half the full grid's every way and its view rays' steps, the light scattered twice's directions under a third: about
/// 1/30 of the full tables' work.
const DOME_HELD: DomeGrid = DomeGrid { rows: 16, columns: 24, steps: 48, rings: 8, heights: 6, rhos: 8, far: 3, polar: 6, azimuths: 8, second_steps: 8, second_rings: 6 };
/// The houses and trees round the lamps take the light they send within a few degrees of level (Garstang's F term
/// peaks there): what leaves under this elevation sine (about 6 degrees) fades out toward level.
const TOWN_OBSTRUCTION_SIN: f32 = 0.1;
/// The older look's lamps (`town_light_rgb` with no LED temperature): colours on the blackbody's line, high-pressure
/// sodium at about 2100 K, white LED at 4000 K.
const SODIUM_KELVIN: f32 = 2100.0;
const LED_KELVIN: f32 = 4000.0;
/// Garstang's (1986) upward light of a town: 2 G (1 - F) cos psi + 0.554 F psi^4 at the zenith angle psi, the ground's
/// reflectance G and the share F the lamps send straight up and sideways.
const TOWN_GROUND_REFLECTANCE: f32 = 0.15;
const TOWN_DIRECT_SHARE: f32 = 0.1;
/// Walker's law (1977), the calibration: a town of P people D km away lifts the sky 45 degrees up toward it by
/// 0.01 P D^-2.5 of the natural sky's zenith. The dome is scaled once so a town at TOWN_REF_KM does so through a
/// clear sky (haze 1, air 1); other distances, hazes and heights follow from the scattering.
const WALKER: f32 = 0.01;
const TOWN_REF_KM: f32 = 20.0;
const TOWN_PEOPLE_PER_STRENGTH: f32 = 100_000.0;
/// The air's Rayleigh scattering at sea level per metre at the channels' wavelengths (610, 550, 465 nm; 1.24e-6 /
/// lambda^4 in um), with its scale height; the haze's at 550 nm per unit of Haze (the atmosphere's vertical optical
/// depth 0.07 over its 1200 m scale height), its Angstrom exponent, single-scattering albedo and forward lobe.
const DOME_RAYLEIGH: Vec3f = vec3f(8.95e-6, 13.56e-6, 26.6e-6);
const DOME_RAYLEIGH_H: f32 = 8_000.0;
const DOME_MIE_550: f32 = 0.07 / 1_200.0;
const DOME_MIE_H: f32 = 1_200.0;
const DOME_MIE_ANGSTROM: Vec3f = vec3f(0.874, 1.0, 1.244);
const DOME_MIE_ALBEDO: f32 = 0.9;
const DOME_MIE_G: f32 = 0.7;
/// The viewer's height above the ground, as the atmosphere's.
const DOME_VIEWER_M: f32 = 200.0;
/// A town's light under a cloud base (`TownDome::below`): the angles from the vertical each point's integral takes over
/// the ground its town's disc can fill, and the points of its table over the distance from the town's centre
/// (`TownBelow`); once per cloud layer and map.
const BELOW_ANGLES: usize = 128;
const BELOW_TABLE: usize = 256;

/// Stars, moon and glow for one sun position, prepared once per map.
#[derive(Clone, Debug)]
pub struct NightSky {
    /// 0 by day, 1 once the sun is 12 degrees down.
    night_factor: f32,
    sun_dir: Vec3f,
    sun_elevation_deg: f32,
    /// World to star-sphere rotation, as rows (`celestial_rows`). y is the celestial pole.
    rows: [Vec3f; 3],
    /// The galactic pole in star coordinates: the Milky Way runs where a star's
    /// dot with it is near zero.
    gal_pole: Vec3f,
    /// A shell cell holds a star when its density roll is below this (before the
    /// Milky Way boost) ...
    star_keep: f32,
    /// ... and never when it is at or above this (after the boost): the cheap
    /// first test that lets most empty cells cost one hash.
    star_keep_max: f32,
    /// Irradiance of a magnitude-LIMIT star, brightness and adaptation included.
    star_gain: f32,
    star_seed: u32,
    star_colors: [Vec3f; STAR_COLORS],
    /// The air's transmittance to space over sqrt(sin elevation), EXTINCTION_ROWS rows from the horizon up.
    extinction: [Vec3f; EXTINCTION_ROWS],
    /// The natural glow's lines and continuum, adaptation included.
    airglow: Airglow,
    /// The moonlit air: the moon's own atmosphere; None by day, with no moon or with the moon well down.
    moon_air: Option<Arc<MoonAir>>,
    /// A town's glow; None when its block does not draw.
    town: Option<TownDome>,
    moon: Option<Moon>,
    /// Mean upper-hemisphere radiance of the glow and the moonlit air.
    ambient: Vec3f,
    /// Irradiance on flat ground from the night sky and the moon.
    ground_irradiance: Vec3f,
    /// The moon's own part of it, by the night factor.
    moon_ground: Vec3f,
    /// The galactic centre (l 0), pole and l 90 in star space: constants of the star sphere (plan hdri-7 §2).
    gal_axes: [Vec3f; 3],
    /// The Milky Way; Some when its block draws (plan hdri-7 §2).
    milky_way: Option<MilkyWay>,
    /// The nebulas; Some when their block draws (plan hdri-7 §3).
    nebulas: Option<Nebulas>,
    /// The aurora; Some when its block draws and the sun is below the horizon (plan hdri-7 §4).
    aurora_layer: Option<Aurora>,
    /// The sine of the horizon's elevation, 0 or below: the stars and the moon are drawn down to it and the glow fades
    /// into the ground below it. Below level from a viewer height over the planet's ground (`Atmosphere::horizon_dip`),
    /// else 0.
    horizon_sin: f32,
    /// The star grain; Some when its block draws (plan hdri-space). The field's stars are then drawn sharper.
    grain: Option<StarGrain>,
    /// Over how much (sine) the stars and the deep sky fade in above the horizon: 0.03 under air, which dims them
    /// there; a texel's worth in open space, where a floor's horizon cuts them.
    horizon_soft: f32,
    /// The space nebula and its galaxies: Some in open space when its block draws (plan hdri-space).
    space: Option<SpaceNebula>,
}

/// A sky in open space (`SkyParams::open_space`, plan hdri-space), as its night layers draw it: `floor` says whether a
/// floor is on, which alone cuts the sky at the horizon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenSpace {
    pub floor: bool,
}

/// The star grain (`StarGrainParams`), prepared once per map.
#[derive(Clone, Copy, Debug)]
struct StarGrain {
    /// A shell cell holds a star when its roll is under this times the field's density where it is.
    keep: f32,
    /// Irradiance of the faintest star at the grain's own level, Star brightness included.
    gain: f32,
    seed: u32,
    /// The galactic pole in star space: the band runs where a star's dot with it is near zero.
    pole: Vec3f,
    /// The stars' colours, the field's and the grain's alike: in space a photograph's (SPACE_STAR_SATURATION), under
    /// air the naked eye's.
    colors: [Vec3f; STAR_COLORS],
    /// Open space: the field takes a wide-field photograph's statistics (`space_density`) and its stars their bloom.
    /// Under air the grain is an even field under the night's own Milky Way and dusts, which already thicken and dim it.
    space: bool,
}

/// One star of the field, in star space.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Star {
    /// Unit direction on the celestial sphere.
    dir: Vec3f,
    /// Irradiance, adaptation included.
    flux: f32,
    /// Luminance-1 colour.
    color: Vec3f,
    /// Its depth among the space nebula's layers (`depth_of`); 0 without it.
    depth: usize,
}

/// A star's depth group among the space nebula's layers from a hash in [0, 1): half behind every cloud, a quarter
/// between the back and middle layers, 15 % between the middle and front ones, a tenth in front.
fn depth_of(h: f32) -> usize {
    if h < 0.5 {
        0
    } else if h < 0.75 {
        1
    } else if h < 0.9 {
        2
    } else {
        3
    }
}

/// The natural night glow (see the module notes), adaptation, strength and colour included.
#[derive(Clone, Debug)]
struct Airglow {
    /// Each line's zenith radiance above the air and its shell's van Rhijn constant (R / (R + h))².
    lines: [(Vec3f, f32); 3],
    /// The continuum's zenith radiance above the air.
    continuum: Vec3f,
    /// The air's transmittance at the zenith.
    zenith_t: Vec3f,
    /// `exact` over sqrt(sin elevation), GLOW_ROWS rows from the horizon to the zenith: what `seen` reads.
    table: [Vec3f; GLOW_ROWS],
}

impl Airglow {
    /// The glow seen from the ground at elevation sine `y` (the horizon's below it): `exact` as its table holds it,
    /// linear between rows. Every sky texel and every ground texel by night reads it (`glow`, `glow_at_horizon`), and
    /// `exact` costs sixteen powf.
    fn seen(&self, y: f32) -> Vec3f {
        sqrt_rows_at(&self.table, y)
    }

    /// The glow seen from the ground at elevation sine `y` (>= 0), after Krisciunas & Schaefer (1991, after
    /// Garstang): a shell seen through X = van Rhijn's factor times as much of itself is X times as bright, and the
    /// air dims it as T_zenith^X. The air's direct extinction runs over the true air mass (about 38 at the horizon)
    /// and alone would leave the horizon black, but the air scatters most of what it takes out of the view back in
    /// from the rest of the glow; the measured net is the extinction over the shell's own X (at most 5.7). Haze and
    /// air enter through the scene's zenith transmittance.
    ///
    /// Colour: the light the air scatters back in is bluer than the direct light it replaces (Rayleigh), so the
    /// glow reddens toward the horizon by GLOW_REDDENING of the direct light's reddening over the same X, the colour
    /// (Rogland's clear night) dark-sky photographs show: a little warm low down, no blue cast and no orange band.
    fn exact(&self, y: f32) -> Vec3f {
        let x = van_rhijn(y, shell_k(CONTINUUM_KM));
        let mut c = self.continuum * self.through(x) * (CONTINUUM_EVEN + (1.0 - CONTINUUM_EVEN) * x);
        for (rgb, k) in &self.lines {
            let x = van_rhijn(y, *k);
            c += *rgb * self.through(x) * x;
        }
        c
    }

    /// What a shell seen through `x` of itself keeps, channel by channel (`exact`).
    fn through(&self, x: f32) -> Vec3f {
        let grey = luminance(self.zenith_t).max(1.0e-6);
        pow3(self.zenith_t / grey, x * GLOW_REDDENING) * grey.powf(x)
    }
}

/// `t` to the power `x`, channel by channel.
fn pow3(t: Vec3f, x: f32) -> Vec3f {
    vec3f(t.x.max(0.0).powf(x), t.y.max(0.0).powf(x), t.z.max(0.0).powf(x))
}

/// The moonlit air: an atmosphere with the moon as its sun, its radiance per unit of the sun's light scaled by the
/// moon's (`scale`, the moon's irradiance above the air over SUN_IRRADIANCE, adaptation included).
struct MoonAir {
    atmo: Atmosphere,
    scale: Vec3f,
}

impl std::fmt::Debug for MoonAir {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MoonAir").field("moon_dir", &self.atmo.sun_dir()).field("scale", &self.scale).finish()
    }
}

/// A town's light on a level cloud base (`NightSky::town_below`): a white base's radiance where it stands from the
/// town, tabled over its ground distance rho from the town's centre at t = rho / (rho + the disc's radius + the base's
/// height), so the table runs to any distance and is finest round the disc's edge. Built once per cloud layer and map;
/// a look is a square root and one interpolation.
#[derive(Clone, Debug)]
pub struct TownBelow {
    /// The town's centre, metres east (+x) and south (+z) of the viewer, and the base's height.
    centre: Vec2f,
    height: f32,
    /// The disc's radius plus the base's height: rho at the table's middle.
    reach: f32,
    table: Vec<Vec3f>,
}

impl TownBelow {
    /// The light on the base where the view along unit `d` (above the horizon) meets it.
    pub fn along(&self, d: Vec3f) -> Vec3f {
        let reach = self.height / d.y.max(1.0e-3);
        self.at(vec2f(d.x * reach, d.z * reach))
    }

    /// The light on the base over the ground point `xz_m` (metres east and south of the viewer).
    pub fn at(&self, xz_m: Vec2f) -> Vec3f {
        let (x, z) = (xz_m.x - self.centre.x, xz_m.y - self.centre.y);
        let rho = (x * x + z * z).sqrt();
        let f = rho / (rho + self.reach) * (BELOW_TABLE - 1) as f32;
        if !(f < (BELOW_TABLE - 1) as f32) {
            return Vec3f::default();
        }
        let k = f as usize;
        let w = f - k as f32;
        self.table[k] + (self.table[k + 1] - self.table[k]) * w
    }

    /// The same light times `k` (what the clouds under the base pass of it).
    pub fn scaled(mut self, k: f32) -> TownBelow {
        for v in &mut self.table {
            *v = *v * k;
        }
        self
    }
}

/// A town's glow, tabulated (see `TownDome::new`).
#[derive(Clone, Debug)]
struct TownDome {
    /// Unit horizontal direction toward the town, (x, z).
    toward: Vec2f,
    /// The natural log of the radiance for the town's unit light, `grid`'s rows x columns (DOME_FULL's 32 x 48, DOME_HELD's
    /// 16 x 24), rows over the
    /// elevation (squared from the horizon), columns over the azimuth away from the town (squared from it). The dome
    /// falls off about exponentially, so it is interpolated in logs: linear between rows its core showed rings.
    table: Vec<Vec3f>,
    /// The lamps' colour times the town's light, adaptation included.
    gain: Vec3f,
    /// The town's distance, metres, and its air (`town_scatter`'s: its disc's radius in), for its light on a cloud's base.
    distance: f32,
    air: TownAir,
    /// The table's rows and columns (DOME_FULL's, or DOME_HELD's in a held bake).
    grid: DomeGrid,
}

#[derive(Clone, Debug)]
struct Moon {
    /// The moon's own frame (`moon_frame`): its up the moon's north, its right toward its west limb as the sky shows it.
    frame: LightFrame,
    /// The disc's centre direction (the frame's centre), in the map's own frame.
    dir: Vec3f,
    cos_radius: f32,
    tan_radius: f32,
    /// Radiance where the face (`moon_face`) is 1 (a full moon anywhere on the disc),
    /// extinction and adaptation included, and the face's albedo held to its phase's mean (`face_gain`).
    lit: Vec3f,
    /// The generated face, and the sun's direction in the moon's body frame (x east, y north, z toward the Earth).
    face: Arc<MoonFace>,
    sun_body: Vec3f,
    /// The face's Lommel-Seeliger share (`moon_face`, `lunar_lambert_share`).
    ls_share: f32,
    /// Uniform earthshine on the whole disc.
    earthshine: Vec3f,
    /// Mean radiance over the disc.
    mean: Vec3f,
    /// The mean times the disc's solid angle: the disc's whole emission, what the
    /// key carries.
    emission: Vec3f,
    /// The emission as irradiance on a surface facing the moon: it fades out as
    /// the moon sets.
    irradiance: Vec3f,
}

impl NightSky {
    /// `sun_dir` and the moon placement are in the map's own frame.
    /// `star_hours` is the local solar hour that spins the dome (see [`star_hours`])
    /// and `latitude` the sun's: two numbers, each held to its own domain here.
    /// The night is read as clamp() holds it (`NightParams::clamped`, D17), so
    /// its ranges, defaults and NaN rule are `NightParams::clamp_fields`' alone.
    ///
    /// The night's air is the default atmosphere's; [`Self::new_par`] takes the scene's.
    pub fn new(p: &NightParams, seed: u32, sun_dir: Vec3f, star_hours: f32, latitude: f32) -> NightSky {
        let air = AtmosphereParams::default();
        let sun_dir = if sun_dir.is_finite() && sun_dir.length() > 1.0e-6 { sun_dir } else { vec3f(0.0, -1.0, 0.0) };
        let atmo = Atmosphere::new(sun_dir, &air, &SunDiscParams::default());
        NightSky::new_par(p, seed, &atmo, &air, star_hours, latitude, false, &super::caster::serial_rows).expect("a serial runner runs every job")
    }

    /// `new` in the scene's air: `atmo` is the sun's atmosphere (its direction is the sun's, its transmittance dims
    /// everything from beyond the air) and `air` the parameters it was built from (the moonlit air is built from them,
    /// the moon as its sun). The aurora's footprints are built over `run` (Task 4c's fix round: a held drag of its
    /// Height, Width or Folds builds them on every step); None when the runner skipped a job (an overtaken job's). A
    /// `held` bake (a drag's step) builds a town's tables coarse (DOME_HELD), a released one the full ones.
    #[allow(clippy::too_many_arguments)]
    pub fn new_par(p: &NightParams, seed: u32, atmo: &Atmosphere, air: &AtmosphereParams, star_hours: f32, latitude: f32, held: bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<NightSky> {
        NightSky::new_space_par(p, seed, atmo, air, star_hours, latitude, held, None, run)
    }

    /// [`Self::new_par`] in open space when `space` says so (plan hdri-space): the night factor is 1 whatever the sun's
    /// height, the stars are lifted to the star grain's `bright_ev` and the band and the nebulas to its `grain_ev` (its
    /// defaults without the block) instead of the night's adaptation, the moon stays at its real level, nothing of the air draws (glow, moonlit air, town, aurora), and the
    /// stars go down to the nadir unless a floor is on. None is `new_par`'s night, bit for bit.
    #[allow(clippy::too_many_arguments)]
    pub fn new_space_par(p: &NightParams, seed: u32, atmo: &Atmosphere, air: &AtmosphereParams, star_hours: f32, latitude: f32, held: bool, space: Option<OpenSpace>, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<NightSky> {
        let p = &p.clamped();
        let sun_dir = atmo.sun_dir();
        let sun_elevation_deg = sun_dir.y.clamp(-1.0, 1.0).asin().to_degrees();
        let grain_block = p.star_grain_drawn();
        let night_factor = if space.is_some() { 1.0 } else { smoothstep(0.0, 12.0, -sun_elevation_deg) };
        // In space the moon stays at its real level and the deep sky takes its own: the stars the grain's bright level,
        // the band and the nebulas (light of the stars too faint to resolve) the grain's own.
        let lift = if space.is_some() { 1.0 } else { adaptation(sun_dir) };
        let grain_levels = grain_block.map_or_else(|| { let d = StarGrainParams::default(); (d.bright_ev, d.grain_ev) }, |g| (g.bright_ev, g.grain_ev));
        let (deep_lift, diffuse_lift) = match space {
            Some(_) => (2.0f32.powf(grain_levels.0), 2.0f32.powf(grain_levels.1)),
            None => (lift, lift),
        };

        let hours = sane(star_hours, 0.0, 24.0);
        let latitude = sane(latitude, -90.0, 90.0);
        let r = crate::sun::celestial_rows(hours, latitude);
        let rows = [
            vec3f(r[0].x, r[0].y, r[0].z),
            vec3f(r[1].x, r[1].y, r[1].z),
            vec3f(r[2].x, r[2].y, r[2].z),
        ];
        // star_rows are the same rows turned into the galactic frame; its pole row
        // is the galactic pole in world space. Written in star coordinates it is a
        // constant of the sky (the hour turns both frames together).
        let g = crate::sun::star_rows(hours, latitude)[1];
        let g = vec3f(g.x, g.y, g.z);
        let gal_pole = vec3f(rows[0].dot(g), rows[1].dot(g), rows[2].dot(g)).normalize();
        // The galactic centre and l 90 in star space, beside the pole (plan hdri-7 §2): constants of the star sphere,
        // read through the unturned rows as the pole is.
        let galactic = crate::sun::star_rows(hours, latitude);
        let in_star = |w: Vec4f| {
            let w = vec3f(w.x, w.y, w.z);
            vec3f(rows[0].dot(w), rows[1].dot(w), rows[2].dot(w)).normalize()
        };
        let gal_axes = [in_star(galactic[0]), gal_pole, in_star(galactic[2])];
        // The Milky Way turns the whole night sphere, the stars and the band as one (D3); without it the rows are the
        // ones above, untouched.
        let mw = p.milky_way_drawn();
        let rows = match mw {
            Some(m) => night_rows(hours, latitude, m.turn_deg, m.tilt_deg),
            None => rows,
        };

        let star_keep = p.stars * STAR_KEEP_MAX;
        let star_e0 = SUN_IRRADIANCE * 10.0f32.powf(0.4 * SUN_MAGNITUDE);
        let star_gain = star_e0 * 10.0f32.powf(-0.4 * STAR_MAG_LIMIT) * p.star_brightness * deep_lift;
        // The grain in open space at its own level (a look level set beside a space map); under air it keeps its place
        // under the field's stars (grain_ev - bright_ev) at the night's lift, so it fades in with them and never
        // outshines them.
        // Equal shares of the naked-eye sky's B-V spread, each at its temperature, `saturation` of its black body.
        let colors = |saturation: f32| -> [Vec3f; STAR_COLORS] {
            std::array::from_fn(|i| {
                let kelvin = bv_kelvin(bv_quantile((i as f32 + 0.5) / STAR_COLORS as f32));
                let white = Vec3f::all(1.0);
                let c = white + (kelvin_to_rgb(kelvin) - white) * saturation;
                c / luminance(c)
            })
        };
        let grain = grain_block.filter(|g| g.density > 0.0 && p.star_brightness > 0.0).map(|g| StarGrain {
            keep: g.density * GRAIN_KEEP_MEAN,
            gain: star_e0
                * 10.0f32.powf(-0.4 * STAR_MAG_LIMIT)
                * p.star_brightness
                * GRAIN_FAINT
                * if space.is_some() { 2.0f32.powf(g.grain_ev) } else { lift * 2.0f32.powf(g.grain_ev - g.bright_ev) },
            seed: hash_u32(seed ^ GRAIN_SALT),
            pole: gal_pole,
            colors: colors(if space.is_some() { SPACE_STAR_SATURATION } else { STAR_SATURATION }),
            space: space.is_some(),
        });
        let star_colors = colors(STAR_SATURATION);

        let extinction = extinction_table(atmo);
        let airglow = Airglow::new(p, lift, &extinction, night_factor > 0.0 && space.is_none());

        let mut moon_toa = Vec3f::default();
        let moon = if p.moon {
            let face = moon_face::face(run)?;
            let frame = moon_frame(light_frame(p.moon_azimuth_deg, p.moon_elevation_deg, 0.0), sun_dir, crate::sun::celestial_pole(latitude));
            let radius = (0.5 * p.moon_size_deg).to_radians();
            let dir = frame.center;
            let tint = MOON_TINT / luminance(MOON_TINT);
            let full = tint * (MOON_ALBEDO * SUN_IRRADIANCE / PI * p.moon_brightness * lift);
            // The phase angle, seen from the moon between the sun and us: 0 at full moon.
            let phase_deg = (-dir.dot(sun_dir)).clamp(-1.0, 1.0).acos().to_degrees();
            let ls_share = lunar_lambert_share(phase_deg.min(MOON_PHASE_MAX_DEG));
            let sun_body = vec3f(-sun_dir.dot(frame.right), sun_dir.dot(frame.up), -sun_dir.dot(dir));
            let mut moon = Moon {
                frame,
                dir,
                cos_radius: radius.cos(),
                tan_radius: radius.tan(),
                lit: full * moon_phase_scale(phase_deg, ls_share),
                face,
                sun_body,
                ls_share,
                earthshine: full * (EARTHSHINE_TINT / luminance(EARTHSHINE_TINT)) * earthshine(phase_deg),
                mean: Vec3f::default(),
                emission: Vec3f::default(),
                irradiance: Vec3f::default(),
            };
            moon.lit *= face_gain(&moon);
            // The disc's solid angle 2 pi (1 - cos r), written so it keeps its precision for a tiny r.
            let solid_angle = 4.0 * PI * (0.5 * radius).sin().powi(2);
            // Above the air first: what the moonlit air is lit by. The disc is linear in its light, so the air's
            // transmittance along the moon scales the mean as it scales the light.
            let mean_toa = disc_mean(&moon);
            moon_toa = mean_toa * solid_angle;
            let t = extinction_at(&extinction, dir.y);
            moon.lit *= t;
            moon.earthshine *= t;
            moon.mean = mean_toa * t;
            moon.emission = moon.mean * solid_angle;
            moon.irradiance = moon.mean * (solid_angle * smoothstep(-0.01, 0.01, dir.y));
            Some(moon)
        } else {
            None
        };
        let moon_air = match &moon {
            Some(m) if night_factor > 0.0 && space.is_none() && m.dir.y > MOON_AIR_MIN_SIN && moon_toa.max_elem() > 0.0 => {
                let hidden = SunDiscParams { visible: false, ..SunDiscParams::default() };
                Some(Arc::new(MoonAir { atmo: Atmosphere::new(m.dir, air, &hidden), scale: moon_toa / SUN_IRRADIANCE }))
            }
            _ => None,
        };
        let town = match p.light_pollution_drawn().filter(|_| night_factor > 0.0 && space.is_none()) {
            Some(lp) => Some(TownDome::new(lp, air, lift, if held { DOME_HELD } else { DOME_FULL }, run)?),
            None => None,
        };

        // Plan hdri-7 §2: the band shows from astronomical twilight on, lifted as the stars are.
        let astro = if space.is_some() { 1.0 } else { smoothstep(ASTRO_FADE_DEG.0, ASTRO_FADE_DEG.1, -sun_elevation_deg) };
        // Task 3b: the nebulas' Realism sets the whole deep sky's look, the band's too; read from their block whether it
        // draws or not (an off block keeps the look it was set to), its default without one.
        let realism = p.nebulas.as_ref().map_or(NebulaParams::default().realism, |n| n.realism);
        let milky_way = mw.map(|m| MilkyWay::new(m, seed, gal_axes, m.strength * diffuse_lift * astro, realism));
        // Plan hdri-7 §3: the nebulas likewise, along the band when it draws; their stars lifted as the field's are.
        let nebulas = p.nebulas_drawn().map(|n| Nebulas::new(n, mw.map(|_| gal_axes), diffuse_lift * astro, star_gain * astro, &star_colors));
        // Plan hdri-7 §4: the aurora fades with the night as the stars do; built only when it draws and the sun is down.
        let aurora_layer = match p.aurora_drawn().filter(|_| night_factor > 0.0 && space.is_none()) {
            Some(a) => Some(Aurora::new_par(a, a.strength * lift * night_factor, run)?),
            None => None,
        };

        let mut sky = NightSky {
            night_factor,
            sun_dir,
            sun_elevation_deg,
            rows,
            gal_pole,
            star_keep,
            star_keep_max: (star_keep * (1.0 + MILKY_WAY_BOOST)).min(1.0),
            star_gain,
            star_seed: hash_u32(seed ^ 0x5354_4152),
            star_colors,
            extinction,
            airglow,
            moon_air,
            town,
            moon,
            ambient: Vec3f::default(),
            ground_irradiance: Vec3f::default(),
            moon_ground: Vec3f::default(),
            gal_axes,
            milky_way,
            nebulas,
            aurora_layer,
            // (in open space with no floor nothing is cut: every direction is over a horizon below the nadir)
            horizon_sin: match (space, atmo.horizon_dip()) {
                (Some(OpenSpace { floor: false }), _) => -2.0,
                (_, dip) if dip > 0.0 => -dip.sin(),
                _ => 0.0,
            },
            grain,
            horizon_soft: if space.is_some() { SPACE_HORIZON_SOFT } else { 0.03 },
            space: None,
        };
        // the space nebula, its clouds placed through the star sphere's rows as the stars are
        if let (Some(_), Some(block)) = (space, p.space_nebula_drawn()) {
            let to_star = |d: Vec3f| sky.to_star(d);
            sky.space = Some(SpaceNebula::new(block, &to_star));
        }
        let (ambient, sky_irradiance) = sky.integrate_glow();
        let moon_direct = sky.moon.as_ref().map_or(Vec3f::default(), |m| m.irradiance * m.dir.y.max(0.0));
        sky.ambient = ambient;
        sky.moon_ground = moon_direct * night_factor;
        sky.ground_irradiance = sky_irradiance + sky.moon_ground;
        // The aurora lights the scene (plan hdri-7 D9): its mean over the sky (the clouds' ambient) and its light on
        // flat ground join the glow's, only when it draws, so a night without it is what it was.
        if sky.aurora_layer.is_some() {
            let (mean, irradiance) = sky.integrate_aurora();
            sky.ambient += mean;
            sky.ground_irradiance += irradiance;
        }
        Some(sky)
    }

    /// 0 by day, rising from sunset to 1 at the end of nautical twilight (sun at -12 degrees).
    pub fn night_factor(&self) -> f32 {
        self.night_factor
    }

    /// Starlight arriving from `dir`, times the night factor. Near the horizon it is
    /// dimmed and reddened by the air, and below it (`horizon_sin`) there is none.
    pub fn stars(&self, dir: Vec3f) -> Vec3f {
        if self.night_factor <= 0.0 || self.star_keep <= 0.0 || self.star_gain <= 0.0 || !(dir.y > self.horizon_sin) {
            return Vec3f::default();
        }
        let field = self.star_field(self.to_star(dir));
        if field.max_elem() <= 0.0 {
            return field;
        }
        field * self.transmittance(dir.y) * (self.night_factor * smoothstep(0.0, self.horizon_soft, dir.y - self.horizon_sin))
    }

    /// What rides with the points (`Env::sky_layers`' `points`): the stars and, with the Milky Way or the nebulas drawn,
    /// the band and the clouds of gas, the stars behind both dusts and the band behind the clouds'. `self.stars(dir)` bit
    /// for bit when neither draws. `texel`: the lookup's texel in radians (0: exact, the finest detail). Plan hdri-7 D9.
    pub fn deep_sky(&self, dir: Vec3f, texel: f32) -> Vec3f {
        if self.milky_way.is_none() && self.nebulas.is_none() && self.grain.is_none() && self.space.is_none() {
            return self.stars(dir);
        }
        if self.night_factor <= 0.0 || !(dir.y > self.horizon_sin) {
            return Vec3f::default();
        }
        let s = self.to_star(dir);
        if let Some(nebula) = &self.space {
            return self.space_sky(nebula, dir, s, texel);
        }
        let mut field = if self.star_keep > 0.0 && self.star_gain > 0.0 { self.star_field_at(s, texel) } else { Vec3f::default() };
        // the grain behind the dusts as the field is: in space its stars as dense as the field is where they are, the
        // light of those too faint to resolve with them, and the band's rifts in front of both and of the field's stars;
        // under air an even field (the night's Milky Way and dusts thicken and dim it there)
        if let Some(grain) = &self.grain {
            let (density, smooth, rift) = if grain.space { self.space_density(grain, s, texel) } else { (1.0, 0.0, Vec3f::all(1.0)) };
            let g = self.grain_field(grain, s, texel, density);
            field = (field + g[0] + g[1] + g[2] + g[3] + SPACE_GLOW_RGB * (grain.gain * SPACE_GLOW * smooth)) * rift;
        }
        let band = self.milky_way.as_ref().map_or(Vec3f::default(), |m| m.at(s, texel).0);
        let (gas, veil) = self.nebulas.as_ref().map_or((Vec3f::default(), 1.0), |n| n.at(s, texel));
        // Only a lookup a star reaches pays for the dust in front of it.
        let dust = if field.max_elem() > 0.0 { self.dust_before_stars(s) } else { 1.0 };
        // The stars as `stars` writes them (so a dust of 1 and no band are `stars`, bit for bit), behind both dusts.
        let (extinction, horizon) = (self.transmittance(dir.y), smoothstep(0.0, self.horizon_soft, dir.y - self.horizon_sin));
        let stars = field * extinction * (self.night_factor * horizon);
        stars * dust + (band * veil + gas) * extinction * horizon
    }

    /// `deep_sky` with the space nebula: the stars (the field's and the grain's, the faint stars' glow with the farthest)
    /// by depth, dimmed by the band's rifts and the night's dusts, laid between the nebula's layers with its galaxies
    /// (dimmed alike) and the Milky Way and the night's nebulas behind all (`SpaceNebula::compose`).
    fn space_sky(&self, nebula: &SpaceNebula, dir: Vec3f, s: Vec3f, texel: f32) -> Vec3f {
        let mut groups = if self.star_keep > 0.0 && self.star_gain > 0.0 { self.star_groups(s, texel) } else { [Vec3f::default(); 4] };
        let mut rift = Vec3f::all(1.0);
        if let Some(grain) = &self.grain {
            let (density, smooth, through) = self.space_density(grain, s, texel);
            let g = self.grain_field(grain, s, texel, density);
            for (group, grain) in groups.iter_mut().zip(g) {
                *group += grain;
            }
            groups[0] += SPACE_GLOW_RGB * (grain.gain * SPACE_GLOW * smooth);
            rift = through;
        }
        let dust = self.dust_before_stars(s);
        let mut groups = groups.map(|g| g * rift * dust);
        // (the Milky Way's band and the night's nebulas lie behind the space nebula, the farthest stars with them; at
        // their own level, which the night's factor does not scale)
        let band = self.milky_way.as_ref().map_or(Vec3f::default(), |m| m.at(s, texel).0);
        let (gas, veil) = self.nebulas.as_ref().map_or((Vec3f::default(), 1.0), |n| n.at(s, texel));
        groups[0] += (band * veil + gas) * (1.0 / self.night_factor);
        let (extinction, horizon) = (self.transmittance(dir.y), smoothstep(0.0, self.horizon_soft, dir.y - self.horizon_sin));
        nebula.compose(s, texel, groups, rift * dust) * extinction * (self.night_factor * horizon)
    }

    /// The share of a star's light at star-space `s` the dusts let through, the Milky Way's and the nebulas' (1 without
    /// them). A star is a point, not a texture to band-limit, so the dust is read at full detail (texel 0): a star behind
    /// it dims alike at every width. Read at the lookup's texel, the Milky Way's coarse octaves dimmed the stars of a held
    /// bake differently from a released one's (a block's share differed by 34 %, 512 against 1024; 23 %, 1024 against
    /// 2048).
    fn dust_before_stars(&self, s: Vec3f) -> f32 {
        let band = self.milky_way.as_ref().map_or(1.0, |m| m.transmittance(s, 0.0));
        self.nebulas.as_ref().map_or(band, |n| band * n.transmittance(s, 0.0))
    }

    /// The share of the stars' light along `dir` that `deep_sky` lets through: the Milky Way's dust times the nebulas'
    /// (1 without either, off their dust and below the horizon). The width tests compare it as a field (`widths_agree`).
    #[cfg(test)]
    pub(super) fn star_transmittance(&self, dir: Vec3f) -> f32 {
        if dir.y > self.horizon_sin { self.dust_before_stars(self.to_star(dir)) } else { 1.0 }
    }

    /// The nebulas' embedded stars along `dir` as `deep_sky` adds them (none without the nebulas): stars that Star
    /// brightness scales and no dust dims, so `widths_agree` counts them beside the field's.
    #[cfg(test)]
    pub(super) fn embedded_stars(&self, dir: Vec3f) -> Vec3f {
        match &self.nebulas {
            Some(n) if self.night_factor > 0.0 && dir.y > self.horizon_sin => {
                n.embedded_stars(self.to_star(dir)) * self.transmittance(dir.y) * smoothstep(0.0, 0.03, dir.y - self.horizon_sin)
            }
            _ => Vec3f::default(),
        }
    }

    /// Where the night's features are, in the map's own frame (plan hdri-7: the tests' and the screenshots' aim).
    pub fn features(&self) -> NightFeatures {
        NightFeatures {
            galactic_centre: self.milky_way.as_ref().map(|_| self.to_world(self.gal_axes[0])),
            nebulas: self.nebulas.as_ref().map_or(Vec::new(), |n| n.centres().into_iter().map(|(c, r)| (self.to_world(c), r)).collect()),
            aurora_middle: self.aurora_layer.as_ref().map(|a| a.middle()),
        }
    }

    /// Whether the aurora draws: its block on and the sun below the horizon. `Env::sky_layers` and `dome_light` add
    /// nothing otherwise (plan hdri-7).
    pub fn has_aurora(&self) -> bool {
        self.aurora_layer.is_some()
    }

    /// The aurora along `dir` (map frame): the night's lift and fade in, dimmed and reddened toward the horizon as the
    /// stars are; 0 below it and off its arc. `texel` band-limits its folds and rays (AURORA_BARE_TEXEL for a bare
    /// lookup). Diffuse light, never a key (plan 1b D1).
    pub fn aurora(&self, dir: Vec3f, texel: f32) -> Vec3f {
        let Some(a) = &self.aurora_layer else { return Vec3f::default() };
        if !(dir.y > 0.0) {
            return Vec3f::default();
        }
        let c = a.at(dir, texel);
        if !(c.max_elem() > 0.0) {
            return Vec3f::default();
        }
        c * self.transmittance(dir.y) * smoothstep(0.0, 0.03, dir.y)
    }

    /// The moon's disc: lit from the sun's direction, plus earthshine. It is also drawn
    /// by day (physically faint), and the ground hides it once it sets (under `horizon_sin`).
    /// Its face at its finest; [`Self::moon_at`] filters it over a lookup's texel.
    pub fn moon(&self, dir: Vec3f) -> Vec3f {
        self.moon_at(dir, 0.0)
    }

    /// [`Self::moon`] for a lookup `texel` wide (radians): the face filtered over the share of it the bake's sampling
    /// leaves to the lookup (MOON_FOOTPRINT_REFINED, MOON_FOOTPRINT), so the maria hold from a dozen texels across to
    /// a few hundred without aliasing.
    pub fn moon_at(&self, dir: Vec3f, texel: f32) -> Vec3f {
        let Some(m) = &self.moon else { return Vec3f::default() };
        if !(dir.y > self.horizon_sin) || !(dir.dot(m.dir) >= m.cos_radius) {
            return Vec3f::default();
        }
        let Some(p) = project(&m.frame, dir) else { return Vec3f::default() };
        let share = if m.tan_radius.atan() < crate::HOT_MAX_TEXELS * texel { MOON_FOOTPRINT_REFINED } else { MOON_FOOTPRINT };
        let footprint = share * texel.max(0.0) / m.tan_radius;
        moon_shade(m, vec2f(p.x / m.tan_radius, p.y / m.tan_radius), footprint)
    }

    /// The natural glow seen through the air, the moonlit air and a town's glow. Times the night factor. It fades
    /// into the ground over about 2 degrees below the horizon (`horizon_sin`; between level and a dipped horizon it
    /// holds the glow at level).
    pub fn glow(&self, dir: Vec3f) -> Vec3f {
        if self.night_factor <= 0.0 {
            return Vec3f::default();
        }
        let fade = smoothstep(-0.03, 0.0, dir.y - self.horizon_sin);
        if !(fade > 0.0) {
            return Vec3f::default();
        }
        self.air(dir, dir.y.max(0.0)) * (self.night_factor * fade)
    }

    /// Whether a town's glow is drawn, which lights the clouds' undersides from below (`town_below`).
    pub fn has_town(&self) -> bool {
        self.town.is_some()
    }

    /// A town's light on a cloud base `height_m` over the ground, as a white base lit by it shines where it stands from
    /// the town (`TownDome::below`), by the night factor. None without a town's glow (`has_town`).
    pub fn town_below(&self, height_m: f32) -> Option<TownBelow> {
        self.town.as_ref().map(|t| t.below(height_m, self.night_factor))
    }

    /// The air's transmittance from the viewer to space at elevation sine `y` (the horizon's below it): what dims
    /// and reddens everything from beyond the air.
    fn transmittance(&self, y: f32) -> Vec3f {
        extinction_at(&self.extinction, y)
    }

    /// What the air passes of the light from beyond it along `dir` (the sky's bodies, plan hdri-space), as the stars are
    /// dimmed.
    pub fn transmittance_toward(&self, dir: Vec3f) -> Vec3f {
        self.transmittance(dir.y)
    }

    /// Whether `dir` looks over the horizon the night draws down to (`horizon_sin`; every direction in open space with
    /// no floor): where the stars and the sky's bodies show.
    pub fn over_ground(&self, dir: Vec3f) -> bool {
        dir.y > self.horizon_sin
    }

    /// The night air's light at the horizon along `dir`'s azimuth (the airglow there and the moonlit air, as
    /// [`Self::glow`] has them at the horizon, before the night factor and with no fade): what a floor's ground
    /// blends into by the air's transmittance along the look (`Env::floor_ground`) in place of the glow's fade, so a
    /// lit road runs on to the horizon by night and meets the sky there.
    pub fn glow_at_horizon(&self, dir: Vec3f) -> Vec3f {
        if self.night_factor <= 0.0 {
            return Vec3f::default();
        }
        self.air(dir, 0.0) * self.night_factor
    }

    /// The glow before the night factor along `dir`'s azimuth at elevation sine `y` (>= 0): the natural glow
    /// through the air, the moonlit air and a town's glow.
    fn air(&self, dir: Vec3f, y: f32) -> Vec3f {
        let mut c = self.airglow.seen(y);
        if let Some(m) = &self.moon_air {
            c += m.atmo.sky(vec3f(dir.x, y, dir.z)) * m.scale;
        }
        if let Some(t) = &self.town {
            c += t.at(dir, y);
        }
        c
    }

    /// The ground below the horizon, lit by the night sky and the moon: a Lambert
    /// `ground_color` under `ground_irradiance`. It adds to the atmosphere's own
    /// ground, which is black at night. Toward the horizon it fades as the glow fades in.
    pub fn ground(&self, dir: Vec3f, ground_color: Vec3f) -> Vec3f {
        if !(dir.y < 0.0) {
            return Vec3f::default();
        }
        let below = 1.0 - smoothstep(-0.03, 0.0, dir.y - self.horizon_sin);
        ground_color * self.ground_irradiance * (below / PI)
    }

    /// The night's irradiance on flat ground (its sky, the moon and the aurora), which [`Self::ground`] lights its
    /// ground colour with.
    pub fn ground_irradiance(&self) -> Vec3f {
        self.ground_irradiance
    }

    /// [`Self::ground`] for a ground whose albedo times irradiance is `lit` (the floor's planes, plan hdri-8 T2):
    /// `ground(dir, c)` is `ground_lit(dir, c * ground_irradiance())`, bit for bit.
    pub fn ground_lit(&self, dir: Vec3f, lit: Vec3f) -> Vec3f {
        if !(dir.y < 0.0) {
            return Vec3f::default();
        }
        let below = 1.0 - smoothstep(-0.03, 0.0, dir.y - self.horizon_sin);
        lit * (below / PI)
    }

    /// The light the moon's disc puts on flat ground (its part of the ground's
    /// irradiance, by the night factor): what a cloud deck in front of the
    /// moon takes off the ground (the weather's ground, D7).
    pub fn moon_ground_irradiance(&self) -> Vec3f {
        self.moon_ground
    }

    /// Mean radiance of the night sky over the upper hemisphere, glow plus moonlit air.
    /// It is the ambient term for the clouds.
    pub fn ambient(&self) -> Vec3f {
        self.ambient
    }

    /// The moon as the map's key light. It applies only when the moon is enabled and
    /// above the horizon and the sun is below -6 degrees; above that the twilight sky
    /// still outshines it.
    /// - The radiance is the disc's emission (its mean over its true solid angle)
    ///   over the cone its f32 `cos_radius` names, the cone every consumer of the
    ///   key computes, so radiance x 2 pi (1 - cos_radius) is its true irradiance
    ///   at any size (`EnvSun::cone_radiance`).
    /// - The direction is in the map's own frame.
    pub fn moon_key(&self) -> Option<EnvSun> {
        let m = self.moon.as_ref()?;
        if !(self.sun_elevation_deg < -6.0) || !(m.dir.y > self.horizon_sin) {
            return None;
        }
        // A disc a fraction of a degree wide with a hard edge: a surface facing
        // it gets all of its emission, and the disc is its own covering cone.
        Some(EnvSun { dir: m.dir, radiance: EnvSun::cone_radiance(m.emission, m.cos_radius), cos_radius: m.cos_radius, facing: 1.0, cos_cover: m.cos_radius })
    }

    /// The moon's disc as [`Self::moon`] draws it, for a viewer that draws it itself (`Env::sky_discs`): None without a
    /// moon. In the map's own frame.
    pub fn moon_look(&self) -> Option<MoonDiscLook> {
        self.moon.as_ref().map(|m| MoonDiscLook {
            dir: m.dir,
            right: m.frame.right,
            up: m.frame.up,
            tan_radius: m.tan_radius,
            limb: MOON_LIMB,
            lit: m.lit,
            ls_share: m.ls_share,
            earthshine: m.earthshine,
            sun_dir: self.sun_dir,
        })
    }

    /// The moon's disc for the bake's refinement: its direction in the map's own frame and its angular radius.
    pub fn moon_disc(&self) -> Option<(Vec3f, f32)> {
        self.moon.as_ref().map(|m| (m.dir, m.tan_radius.atan()))
    }

    /// World direction to star space (the rows are orthonormal).
    fn to_star(&self, dir: Vec3f) -> Vec3f {
        vec3f(self.rows[0].dot(dir), self.rows[1].dot(dir), self.rows[2].dot(dir))
    }

    /// Star space back to the world: the transpose of the rows.
    fn to_world(&self, s: Vec3f) -> Vec3f {
        self.rows[0] * s.x + self.rows[1] * s.y + self.rows[2] * s.z
    }

    /// Sum of the star splats around unit star-space direction `s`, gathered over the
    /// 3x3x3 grid cells around the cell `s` falls in (see the module notes on why
    /// that block always holds every star within reach).
    fn star_field(&self, s: Vec3f) -> Vec3f {
        self.star_field_at(s, 0.0)
    }

    /// [`Self::star_field`] for a lookup `texel` wide (radians). With the grain on, the stars are the sharper ones,
    /// each spread over the lookup's texel as far as the gather reaches (`sharp_kernel`); without it the texel changes
    /// nothing.
    fn star_field_at(&self, s: Vec3f, texel: f32) -> Vec3f {
        let g = self.star_groups(s, texel);
        if self.space.is_some() { g[0] + g[1] + g[2] + g[3] } else { g[0] }
    }

    /// [`Self::star_field_at`] by depth (`depth_of`): with the space nebula each star joins the group its cell's hash
    /// puts it in, far to near; without it every star is in the first.
    fn star_groups(&self, s: Vec3f, texel: f32) -> [Vec3f; 4] {
        let sharp = self.grain.as_ref().map(|_| SharpKernel::new(SHARP_SIGMA_CORE, SHARP_SIGMA_HALO, SHARP_CORE_SHARE, SHARP_SIGMA_MOST, texel));
        // (in space a star carries a little bloom: its reach the bloom's)
        let bloom_share = if self.grain.is_some_and(|g| g.space) { BLOOM_SHARE } else { 0.0 };
        let reach2 = sharp.as_ref().map_or(STAR_REACH2, |k| if bloom_share > 0.0 { k.reach2.max(BLOOM_REACH * BLOOM_REACH) } else { k.reach2 });
        let base = [
            (s.x * STAR_GRID).floor() as i32,
            (s.y * STAR_GRID).floor() as i32,
            (s.z * STAR_GRID).floor() as i32,
        ];
        let mut sum = [Vec3f::default(); 4];
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let Some(star) = self.star_in_cell([base[0] + dx, base[1] + dy, base[2] + dz]) else { continue };
                    let sum = &mut sum[star.depth];
                    // The perpendicular distance, sin of the angle to the star: the
                    // shader's length(cross(sd, star)).
                    let d2 = Vec3f::cross(s, star.dir).length_squared();
                    match &sharp {
                        Some(kernel) => {
                            if d2 < reach2 {
                                let glow = if bloom_share > 0.0 { bloom_share * bloom(d2) } else { 0.0 };
                                *sum += star.color * (star.flux * ((1.0 - bloom_share) * kernel.at(d2) + glow));
                            }
                        }
                        None => {
                            if !(d2 < STAR_REACH2) {
                                continue;
                            }
                            *sum += star.color * (star.flux * star_kernel(d2));
                        }
                    }
                }
            }
        }
        sum
    }

    /// The star grain round unit star-space direction `s` for a lookup `texel` wide: the 3x3x3 cells of its finer grid
    /// round the cell `s` falls in. A cell no star of which can reach `s` is passed over before any hash: its middle
    /// more than half a cell plus its half diagonal off the sphere, or farther from `s` on the sphere than the kernel's
    /// reach plus the shell's half width and the half diagonal. So about two in five of the 27 are hashed; a kept
    /// cell's star is jittered over the whole cell (no lattice), its magnitude drawn from the faint stars' counts and its
    /// colour as the field's. A cell holds a star as often as the field's `density` at `s` says; a star whose roll lies
    /// near that share fades in over it, so the density's slow change across a star's few texels never cuts it.
    /// The stars come by depth as `star_groups`' do.
    fn grain_field(&self, grain: &StarGrain, s: Vec3f, texel: f32, density: f32) -> [Vec3f; 4] {
        let mut sum = [Vec3f::default(); 4];
        let keep = (grain.keep * density).min(GRAIN_KEEP_MOST);
        if !(keep > 0.0) {
            return sum;
        }
        let kernel = SharpKernel::new(GRAIN_SIGMA_CORE, GRAIN_SIGMA_HALO, GRAIN_CORE_SHARE, GRAIN_SIGMA_MOST, texel);
        let base = [(s.x * GRAIN_GRID).floor() as i32, (s.y * GRAIN_GRID).floor() as i32, (s.z * GRAIN_GRID).floor() as i32];
        let (near2, far2) = ((GRAIN_GRID - 1.4) * (GRAIN_GRID - 1.4), (GRAIN_GRID + 1.4) * (GRAIN_GRID + 1.4));
        // A star p on the shell (|p| - GRAIN_GRID within STAR_SHELL) at angle a from s, sin a under the kernel's reach,
        // lies within (GRAIN_GRID + STAR_SHELL) a + STAR_SHELL of s x GRAIN_GRID, and its cell's middle within half a
        // diagonal more (a little added for the rounding).
        let angle = kernel.reach2.max(0.0).sqrt().min(1.0).asin();
        let lateral = (GRAIN_GRID + STAR_SHELL) * angle + STAR_SHELL + 0.5 * 3f32.sqrt() + 0.01;
        let lateral2 = lateral * lateral;
        let at = s * GRAIN_GRID;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let c = [base[0] + dx, base[1] + dy, base[2] + dz];
                    let middle = vec3f(c[0] as f32 + 0.5, c[1] as f32 + 0.5, c[2] as f32 + 0.5);
                    let m = middle.length_squared();
                    if !(m >= near2 && m <= far2) || !((middle - at).length_squared() <= lateral2) {
                        continue;
                    }
                    let hash = |stream: u32| hash01(c[0], c[1], c[2], grain.seed.wrapping_add(stream));
                    let roll = hash(0);
                    if roll >= keep {
                        continue;
                    }
                    let p = vec3f(c[0] as f32 + hash(1), c[1] as f32 + hash(2), c[2] as f32 + hash(3));
                    let r = p.length();
                    if !((r - GRAIN_GRID).abs() <= STAR_SHELL) {
                        continue;
                    }
                    let d2 = Vec3f::cross(s, p / r).length_squared();
                    if !(d2 < kernel.reach2) {
                        continue;
                    }
                    let h = hash(4).max(GRAIN_HASH_FLOOR);
                    let i = (hash(5) * STAR_COLORS as f32) as usize;
                    let fade = 1.0 - smoothstep(0.9 * keep, keep, roll);
                    let depth = if self.space.is_some() { depth_of(hash(6)) } else { 0 };
                    sum[depth] += grain.colors[i.min(STAR_COLORS - 1)] * (grain.gain * fade * h.powf(-GRAIN_FLUX_POWER) * kernel.at(d2));
                }
            }
        }
        sum
    }

    /// The space field's density at star-space `s` (1 on the sky's mean), the same without its clusters (the faint
    /// stars' glow follows that: a loose cluster is a knot of stars, not a glow), and what its rifts let through, per channel,
    /// for a lookup `texel` wide: the band (its course bent by a slow noise) over a floor, a log-normal of clumps and
    /// voids, and the loose clusters of the coarse grid's 3x3x3 cells round `s` (a cell no cluster of which can reach
    /// `s` passed over before its hash); the rifts a log-normal of a warped noise near the band's course. The noises
    /// keep the octaves the texel shows.
    fn space_density(&self, grain: &StarGrain, s: Vec3f, texel: f32) -> (f32, f32, Vec3f) {
        let seed = grain.seed;
        let bend = fbm3_frac_full(s.x * 1.5 + 3.1, s.y * 1.5, s.z * 1.5, 2.0, 2.0, seed ^ 11) - 0.5;
        let b = grain.pole.dot(s) + 2.0 * BAND_BEND * bend;
        let along = (-(b / BAND_SIN) * (b / BAND_SIN)).exp();
        let band = BAND_FLOOR + (1.0 - BAND_FLOOR) * along;
        let clumps = (CLUMP * (fbm3_frac_full(s.x * 3.0, s.y * 3.0 + 7.7, s.z * 3.0, octaves_for(0.33, texel, 4.0), 4.0, seed ^ 12) - 0.5)).exp();
        let smooth = DENSITY_NORM * band * clumps;
        let mut density = smooth;
        // the clusters: each its own radius and boost, more of them near the band
        let base = [(s.x * CLUSTER_GRID).floor() as i32, (s.y * CLUSTER_GRID).floor() as i32, (s.z * CLUSTER_GRID).floor() as i32];
        let at = s * CLUSTER_GRID;
        // (a cell's point within its half diagonal of its middle, the point's projection within half a cell of it, and the
        // cluster's reach)
        let reach = 0.5 * 3f32.sqrt() + 0.5 + 3.0 * CLUSTER_RADIUS.1.to_radians() * CLUSTER_GRID;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let c = [base[0] + dx, base[1] + dy, base[2] + dz];
                    let middle = vec3f(c[0] as f32 + 0.5, c[1] as f32 + 0.5, c[2] as f32 + 0.5);
                    if !((middle.length() - CLUSTER_GRID).abs() <= 0.5 + 0.5 * 3f32.sqrt()) || !((middle - at).length() <= reach) {
                        continue;
                    }
                    let hash = |stream: u32| hash01(c[0], c[1], c[2], seed.wrapping_add(0x434c_0000 + stream));
                    let point = vec3f(c[0] as f32 + hash(1), c[1] as f32 + hash(2), c[2] as f32 + hash(3));
                    let r = point.length();
                    if !((r - CLUSTER_GRID).abs() <= 0.5) {
                        continue;
                    }
                    let centre = point / r;
                    if hash(0) >= CLUSTER_SHARE * (0.4 + 1.6 * (-(grain.pole.dot(centre) / BAND_SIN).powi(2)).exp()) {
                        continue;
                    }
                    let radius = (CLUSTER_RADIUS.0 + (CLUSTER_RADIUS.1 - CLUSTER_RADIUS.0) * hash(4) * hash(4)).to_radians();
                    let d2 = Vec3f::cross(s, centre).length_squared();
                    if s.dot(centre) > 0.0 && d2 < 9.0 * radius * radius {
                        let boost = CLUSTER_BOOST.0 + (CLUSTER_BOOST.1 - CLUSTER_BOOST.0) * hash(5);
                        density += DENSITY_NORM * boost * (-d2 / (radius * radius)).exp();
                    }
                }
            }
        }
        // the rifts along the band: dark lanes of a warped noise, thick only near its course
        let near = (-(b / RIFT_SIN) * (b / RIFT_SIN)).exp();
        let rift = if near > 0.01 {
            let q = warp3([s.x * 4.0, s.y * 4.0, s.z * 4.0], 0.35, 3, seed ^ 13, 1.0);
            let n = fbm3_frac_full(q[0], q[1], q[2], octaves_for(0.25, texel, 6.0), 6.0, seed ^ 14);
            let tau = RIFT_TAU * near * (7.0 * (n - 0.58)).exp();
            let tau = tau * smoothstep(0.05, 0.4, tau);
            vec3f((-tau * RIFT_EXTINCTION.x).exp(), (-tau * RIFT_EXTINCTION.y).exp(), (-tau * RIFT_EXTINCTION.z).exp())
        } else {
            Vec3f::all(1.0)
        };
        (density, smooth, rift)
    }

    /// The star in grid cell `c`, or None for an empty cell. Streams 0..6 of the
    /// cell's hash give: the density roll, the jitter (x, y, z), the magnitude and the colour.
    fn star_in_cell(&self, c: [i32; 3]) -> Option<Star> {
        // The density roll first, against the densest the field can be, so most
        // empty cells cost a single hash.
        let roll = self.cell_hash(c, 0);
        if roll >= self.star_keep_max {
            return None;
        }
        // The jittered point, as the shader's c + k·0.5 + 0.25: always inside the cell.
        let p = vec3f(
            c[0] as f32 + 0.25 + 0.5 * self.cell_hash(c, 1),
            c[1] as f32 + 0.25 + 0.5 * self.cell_hash(c, 2),
            c[2] as f32 + 0.25 + 0.5 * self.cell_hash(c, 3),
        );
        let r = p.length();
        // Only the cells the sphere passes through hold a star.
        if !((r - STAR_GRID).abs() <= STAR_SHELL) {
            return None;
        }
        let dir = p / r;
        // The Milky Way: a denser field near the galactic equator.
        let sin_b = self.gal_pole.dot(dir) / MILKY_WAY_SIN_HALF;
        let keep = self.star_keep * (1.0 + MILKY_WAY_BOOST * (-sin_b * sin_b).exp());
        if roll >= keep {
            return None;
        }
        // Magnitude LIMIT + 2·log10(h): the flux is h^-0.8 faintest stars.
        let h = self.cell_hash(c, 4).max(STAR_HASH_FLOOR);
        let i = (self.cell_hash(c, 5) * STAR_COLORS as f32) as usize;
        let colors = self.grain.as_ref().map_or(&self.star_colors, |g| &g.colors);
        let depth = if self.space.is_some() { depth_of(self.cell_hash(c, 6)) } else { 0 };
        Some(Star { dir, flux: self.star_gain * h.powf(-0.8), color: colors[i.min(STAR_COLORS - 1)], depth })
    }

    /// A uniform value in [0, 1) for a cell and a stream index, from the seeded hash.
    fn cell_hash(&self, c: [i32; 3], stream: u32) -> f32 {
        hash01(c[0], c[1], c[2], self.star_seed.wrapping_add(stream))
    }

    /// Integrates the glow over the upper hemisphere by midpoint quadrature. Returns:
    /// - the glow's mean radiance there (for cloud lighting);
    /// - the irradiance it puts on flat ground.
    ///
    /// The Mie aureole is narrower than a quadrature cell, but it is a small share of either total.
    fn integrate_glow(&self) -> (Vec3f, Vec3f) {
        const THETA_STEPS: usize = 16;
        const PHI_STEPS: usize = 32;
        let d_theta = FRAC_PI_2 / THETA_STEPS as f32;
        let d_phi = TAU / PHI_STEPS as f32;
        let mut mean = Vec3f::default();
        let mut irradiance = Vec3f::default();
        for i in 0..THETA_STEPS {
            let (sin_t, cos_t) = ((i as f32 + 0.5) * d_theta).sin_cos();
            for j in 0..PHI_STEPS {
                let (sin_p, cos_p) = ((j as f32 + 0.5) * d_phi).sin_cos();
                let l = self.glow(vec3f(sin_t * cos_p, cos_t, sin_t * sin_p));
                let d_omega = sin_t * d_theta * d_phi;
                mean += l * d_omega;
                irradiance += l * (d_omega * cos_t);
            }
        }
        (mean / TAU, irradiance)
    }

    /// The aurora's mean radiance over the upper hemisphere and the irradiance it puts on flat ground, at the bare
    /// lookups' band limit, over the dome's looks (`dome_look`, each an equal share of the hemisphere): the same sums
    /// the map's dome makes of it, so the ground under a deck gains just what the deck's light gains (D9; Task 4c: the
    /// glow's 16 x 32 midpoint quadrature sampled other directions, and against the folded ribbons the two sums differed
    /// by up to 15 %).
    fn integrate_aurora(&self) -> (Vec3f, Vec3f) {
        let count = DOME_ROWS * DOME_COLUMNS;
        let share = TAU / count as f32;
        let (mut mean, mut irradiance) = (Vec3f::default(), Vec3f::default());
        for j in 0..DOME_ROWS {
            for i in 0..DOME_COLUMNS {
                let (d, sine) = dome_look(j, i);
                let l = self.aurora(d, AURORA_BARE_TEXEL);
                mean += l;
                irradiance += l * (sine * share);
            }
        }
        (mean / count as f32, irradiance)
    }
}

/// Where the night's features are, in the map's own frame (before `rotation_deg`): the galactic centre (the Milky
/// Way drawn, turned with the sphere), each visible nebula's centre and angular radius (radians), and the aurora's
/// arc middle at its lower border. Plan hdri-7.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NightFeatures {
    pub galactic_centre: Option<Vec3f>,
    pub nebulas: Vec<(Vec3f, f32)>,
    pub aurora_middle: Option<Vec3f>,
}

/// World to star space for the solar hour and latitude with the night sphere turned by `turn_deg` about the
/// celestial pole (a sidereal offset: a season; +116 puts the galactic centre on the meridian at 22 h) and tilted by
/// `tilt_deg` about the observer's east-west line (+X; positive raises the north). At 0 and 0 these are
/// `celestial_rows`' rows, bit for bit. Plan hdri-7 D3.
fn night_rows(hours: f32, latitude: f32, turn_deg: f32, tilt_deg: f32) -> [Vec3f; 3] {
    let hours = if turn_deg != 0.0 { (hours + turn_deg / 15.0).rem_euclid(24.0) } else { hours };
    let r = crate::sun::celestial_rows(hours, latitude);
    let rows = [vec3f(r[0].x, r[0].y, r[0].z), vec3f(r[1].x, r[1].y, r[1].z), vec3f(r[2].x, r[2].y, r[2].z)];
    if tilt_deg == 0.0 {
        return rows;
    }
    // A star at s shows at the world's R^T s; the sky tilted by T about +X shows it at Rx(T) R^T s, so each row r
    // (r . d) becomes Rx(T) r.
    let (s, c) = tilt_deg.to_radians().sin_cos();
    rows.map(|r| vec3f(r.x, r.y * c - r.z * s, r.y * s + r.z * c))
}

/// Normalised star profile at squared perpendicular distance `d2` (sin² of the
/// angle; radians² to within 1e-4 over the reach).
///
/// It integrates to 1 over the sphere, so a star's flux is its irradiance
/// whatever the sigmas are. The core carries STAR_CORE_SHARE and the halo the rest.
pub(super) fn star_kernel(d2: f32) -> f32 {
    STAR_CORE_SHARE * windowed_gaussian(d2, STAR_SIGMA_CORE)
        + (1.0 - STAR_CORE_SHARE) * windowed_gaussian(d2, STAR_SIGMA_HALO)
}

/// A sharp star (the grain's, or the field's with the grain on): a core and an edge, each widened to cover half the
/// lookup's texel (so a star narrower than the texel keeps its light there instead of falling between texel centres),
/// no wider than `most` (what the grid's gather reaches), unit mass.
struct SharpKernel {
    core: f32,
    halo: f32,
    core_share: f32,
    reach2: f32,
}

impl SharpKernel {
    fn new(core: f32, halo: f32, core_share: f32, most: f32, texel: f32) -> SharpKernel {
        let spread = 0.25 * texel.max(0.0) * texel.max(0.0);
        let widen = |sigma: f32| (sigma * sigma + spread).sqrt().min(most);
        let (core, halo) = (widen(core), widen(halo));
        SharpKernel { core, halo, core_share, reach2: 9.0 * halo * halo }
    }

    fn at(&self, d2: f32) -> f32 {
        self.core_share * windowed_gaussian(d2, self.core) + (1.0 - self.core_share) * windowed_gaussian(d2, self.halo)
    }
}

/// A space star's bloom at squared distance `d2` (sin²): a Moffat profile of width BLOOM_ALPHA and beta 2.5, its long
/// soft wings lowered to meet zero at BLOOM_REACH (the mass that loses is a thousandth), unit mass.
fn bloom(d2: f32) -> f32 {
    const BETA: f32 = 2.5;
    let a2 = BLOOM_ALPHA * BLOOM_ALPHA;
    let at = |d2: f32| (1.0 + d2 / a2).powf(-BETA);
    let edge = at(BLOOM_REACH * BLOOM_REACH);
    if !(d2 < BLOOM_REACH * BLOOM_REACH) {
        return 0.0;
    }
    (at(d2) - edge) * (BETA - 1.0) / (PI * a2)
}

/// A Gaussian cut at 3 sigma, lowered to meet zero there, and normalised to unit mass.
fn windowed_gaussian(d2: f32, sigma: f32) -> f32 {
    let two_s2 = 2.0 * sigma * sigma;
    let x = d2 / two_s2;
    if x >= 4.5 {
        return 0.0;
    }
    ((-x).exp() - GAUSS_FLOOR) / (PI * two_s2 * GAUSS_MASS)
}

/// The moon's disc as `NightSky::moon` draws it ([`NightSky::moon_look`]): along `d` (above the horizon), with
/// `q = (d . right, d . up) / (d . dir) / tan_radius`, r = |q| < 1, the radiance is [`MoonDiscLook::shade`] times
/// `1 - smoothstep(1 - limb, 1, r)`: `(lit x face + earthshine) x albedo`, where face is [`moon_face`],
/// ls_share x 2 cos i / (cos i + cos e) + (1 - ls_share) x cos i for cos i > 0 (else 0), read on the normal the
/// generated face's relief bends (`moon_face::relief_normal`) and let in over the footprint from the terminator and by
/// the bent facet's share of its texel's apparent area, and albedo is the face's (`moon_face::MoonFace::sample` at the
/// body point (-qx, qy), its colour along `moon_face::COLOR_AXIS`). `right` and `up` are the moon's own frame: up its
/// north, right its west limb.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoonDiscLook {
    pub dir: Vec3f,
    pub right: Vec3f,
    pub up: Vec3f,
    pub tan_radius: f32,
    pub limb: f32,
    pub lit: Vec3f,
    /// The face's Lommel-Seeliger share (the lunar-Lambert L): 1 at full moon, 0.2 at a quarter, 0 past 120 degrees.
    pub ls_share: f32,
    pub earthshine: Vec3f,
    pub sun_dir: Vec3f,
}

impl MoonDiscLook {
    /// The face at a point of the disc with these incidence and emission cosines ([`moon_face`]).
    pub fn face(&self, cos_i: f32, cos_e: f32) -> f32 {
        moon_face(self.ls_share, cos_i, cos_e)
    }

    /// The radiance at disc coordinates `q` (in radii, along `right` and `up`), the face filtered over `footprint`
    /// (radii): what the preview's shader draws there, before its limb is box-filtered over the pixel. The process's
    /// face (`moon_face::built_face`, which the bake that made this look built); the even face without one.
    pub fn shade(&self, q: Vec2f, footprint: f32) -> Vec3f {
        let r2 = q.x * q.x + q.y * q.y;
        if r2 >= 1.0 {
            return Vec3f::default();
        }
        let dir = self.dir.normalize();
        let cos_e = (1.0 - r2).sqrt();
        let normal = self.right * q.x + self.up * q.y - dir * cos_e;
        let sun_body = vec3f(-self.sun_dir.dot(self.right), self.sun_dir.dot(self.up), -self.sun_dir.dot(dir));
        let (lit, albedo) = face_light(moon_face::built_face().as_deref(), self.ls_share, sun_body, normal.dot(self.sun_dir), q, cos_e, footprint);
        (self.lit * lit + self.earthshine) * albedo
    }
}

/// The moon's face, what its light is spread by over the disc (see HAPKE_W and FACE_FIT_N): the lunar-Lambert mix
/// `ls_share` x Lommel-Seeliger 2 cos i / (cos i + cos e) + (1 - `ls_share`) x Lambert cos i, 0 where the surface turns
/// away from the sun (cos i <= 0). Both parts are 1 at the centre of a full moon.
pub fn moon_face(ls_share: f32, cos_i: f32, cos_e: f32) -> f32 {
    if !(cos_i > 0.0) {
        return 0.0;
    }
    ls_share * (2.0 * cos_i / (cos_i + cos_e.max(0.0))) + (1.0 - ls_share) * cos_i
}

/// The light law on the generated face at disc coordinates `q` (in radii along the moon's frame), whose sphere point
/// faces the viewer by `cos_e` and the sun by `cos_i`: the face's light (`moon_face`) on the normal its relief bends,
/// and its albedo per channel, the face read over `footprint` (radii). The relief lights only the sunlit side: over the
/// footprint from the terminator the light passes from the smooth sphere's law to the relief's, so a rim never shows
/// beyond the terminator, the terminator does not alias, and the band loses no light (a crescent a few texels wide keeps
/// its whole light). The bent facet counts by its share of its texel's apparent area, n_z / ((n . p) cos e) held to
/// 0..1 (its area over the texel's, 1 / (n . p), times its view cosine over the sphere's): a slope turned toward the
/// limb is foreshortened and the rest of its texel shows the surface round it, the smooth sphere's light; a facet
/// turned from the viewer (n_z <= 0: the inner wall on the disc-centre side of a crater near the limb) is hidden and
/// draws the smooth law, never black at full moon nor at the law's grazing maximum. At the disc's centre, and wherever
/// a facet faces the viewer at least as much as the sphere does, it is 1. `sun_body` is the sun in the body frame (x
/// east, y north, z toward the Earth); the face's x east is the frame's -right. Without a face, the even face of 1.
fn face_light(face: Option<&MoonFace>, ls_share: f32, sun_body: Vec3f, cos_i: f32, q: Vec2f, cos_e: f32, footprint: f32) -> (f32, Vec3f) {
    let Some(face) = face else {
        return (moon_face(ls_share, cos_i, cos_e), Vec3f::all(1.0));
    };
    let (x, y) = (-q.x, q.y);
    let t = face.sample(x, y, footprint);
    let n = moon_face::relief_normal(x, y, cos_e, t[2], t[3]);
    let bent = n[0] * sun_body.x + n[1] * sun_body.y + n[2] * sun_body.z;
    let (relief, smooth) = (moon_face(ls_share, bent, n[2]), moon_face(ls_share, cos_i, cos_e));
    let cover = (n[2] / ((n[0] * x + n[1] * y + n[2] * cos_e) * cos_e).max(1.0e-6)).clamp(0.0, 1.0);
    let lit = smooth + (relief - smooth) * smoothstep(0.0, footprint.max(1.0e-4), cos_i) * cover;
    let a = moon_face::albedo_rgb(t);
    (lit, vec3f(a[0], a[1], a[2]))
}

/// Radiance of the moon at disc coordinates `q`, the face filtered over `footprint` (both in radii).
///
/// `q` is the tangent-plane offset divided by tan(radius) along the moon's own frame: the unit disc is the moon. The
/// moon is far away, so the visible hemisphere is seen orthographically, and the sun lights it from `m.sun_body`.
fn moon_shade(m: &Moon, q: Vec2f, footprint: f32) -> Vec3f {
    let r2 = q.x * q.x + q.y * q.y;
    if r2 >= 1.0 {
        return Vec3f::default();
    }
    // Cosine of the angle toward the viewer, and the smooth sphere's cosine toward the sun.
    let cos_e = (1.0 - r2).sqrt();
    let cos_i = -q.x * m.sun_body.x + q.y * m.sun_body.y + cos_e * m.sun_body.z;
    // The face: flat across a full moon, falling to 0 at the terminator, where the surface turns away from the sun.
    let (lit, albedo) = face_light(Some(&m.face), m.ls_share, m.sun_body, cos_i, q, cos_e, footprint);
    let limb = 1.0 - smoothstep(1.0 - MOON_LIMB, 1.0, r2.sqrt());
    (m.lit * lit + m.earthshine) * albedo * limb
}

/// The cells across the grid `disc_mean` and `face_gain` read the disc on; the face is filtered over a cell.
const DISC_GRID: usize = 24;

/// Mean radiance over the moon's disc, on a DISC_GRID x DISC_GRID grid of the unit disc. The key light and the moon's
/// irradiance therefore agree with what `moon()` draws.
fn disc_mean(m: &Moon) -> Vec3f {
    let cell = 2.0 / DISC_GRID as f32;
    let mut sum = Vec3f::default();
    let mut count = 0usize;
    for j in 0..DISC_GRID {
        for i in 0..DISC_GRID {
            let q = vec2f((i as f32 + 0.5) * cell - 1.0, (j as f32 + 0.5) * cell - 1.0);
            if q.x * q.x + q.y * q.y < 1.0 {
                sum += moon_shade(m, q, cell);
                count += 1;
            }
        }
    }
    sum / count.max(1) as f32
}

/// What the lit face is scaled by, per channel, so its mean over the disc at this phase is the even face's: the
/// albedo's mean is 1 over the whole disc, but a phase lights only part of it (a quarter's half holds more maria or
/// fewer), and the relief takes a little. The disc's whole light then stays Allen's, and the key, the moonlit air and
/// the ground's light are what they were.
fn face_gain(m: &Moon) -> Vec3f {
    let cell = 2.0 / DISC_GRID as f32;
    let (mut plain, mut faced) = (0.0f32, Vec3f::default());
    for j in 0..DISC_GRID {
        for i in 0..DISC_GRID {
            let q = vec2f((i as f32 + 0.5) * cell - 1.0, (j as f32 + 0.5) * cell - 1.0);
            let r2 = q.x * q.x + q.y * q.y;
            if r2 < 1.0 {
                let cos_e = (1.0 - r2).sqrt();
                let cos_i = -q.x * m.sun_body.x + q.y * m.sun_body.y + cos_e * m.sun_body.z;
                let limb = 1.0 - smoothstep(1.0 - MOON_LIMB, 1.0, r2.sqrt());
                let (lit, albedo) = face_light(Some(&m.face), m.ls_share, m.sun_body, cos_i, q, cos_e, cell);
                plain += moon_face(m.ls_share, cos_i, cos_e) * limb;
                faced += albedo * (lit * limb);
            }
        }
    }
    let gain = |f: f32| if f > 1.0e-12 { plain / f } else { 1.0 };
    vec3f(gain(faced.x), gain(faced.y), gain(faced.z))
}

/// The moon's own frame: `base` (its centre the moon's direction) turned so its up is the moon's north and its right
/// the moon's west limb as the sky shows it (`light_frame`'s right lies on the viewer's left; the IAU east, Mare
/// Crisium's limb, on the viewer's right). The Moon's axis is square to the plane of the sun, the Earth and the moon
/// (its equator holds the sun to 1.5 degrees and the Earth to its libration), on the side of the celestial north pole
/// `pole`; as that plane narrows toward full or new moon the pole's direction on the sky takes over (MOON_POLE_HOLD).
/// The plane's normal enters squared (times its own dot with the pole), so the north turns smoothly through every
/// placing. `base` when neither gives a direction (the moon at the pole, at full moon).
fn moon_frame(base: LightFrame, sun_dir: Vec3f, pole: Vec3f) -> LightFrame {
    let dir = base.center;
    let plane = Vec3f::cross(sun_dir, dir);
    let pole_on_sky = pole - dir * dir.dot(pole);
    let north = plane * plane.dot(pole) + pole_on_sky * MOON_POLE_HOLD;
    let north = north - dir * dir.dot(north);
    if !(north.length() > 1.0e-6) {
        return base;
    }
    let up = north.normalize();
    LightFrame { center: dir, right: Vec3f::cross(up, dir), up, face: None }
}

/// Airglow brightening toward the horizon (van Rhijn). A thin emitting shell seen at
/// zenith angle z is looked through 1/sqrt(1 - K·sin²z) times as long; y = cos z.
fn van_rhijn(y: f32, k: f32) -> f32 {
    1.0 / (1.0 - k * (1.0 - y * y)).max(1.0e-4).sqrt()
}

/// Van Rhijn's K for a shell `km` up: (R / (R + h))².
fn shell_k(km: f32) -> f32 {
    let r = EARTH_RADIUS_KM / (EARTH_RADIUS_KM + km);
    r * r
}

/// The air's transmittance from the viewer to space, tabulated over sqrt(sin elevation) from the horizon to the
/// zenith (the atmosphere is the same in every azimuth).
fn extinction_table(atmo: &Atmosphere) -> [Vec3f; EXTINCTION_ROWS] {
    std::array::from_fn(|i| {
        let u = i as f32 / (EXTINCTION_ROWS - 1) as f32;
        let y = u * u;
        atmo.transmittance(vec3f((1.0 - y * y).max(0.0).sqrt(), y, 0.0))
    })
}

/// The table at elevation sine `y`, linear between rows; the horizon's row below it.
fn extinction_at(table: &[Vec3f; EXTINCTION_ROWS], y: f32) -> Vec3f {
    sqrt_rows_at(table, y)
}

/// A table over sqrt(sin elevation), its first row the horizon's and its last the zenith's, at elevation sine `y`,
/// linear between rows; the horizon's row below it.
fn sqrt_rows_at<const N: usize>(table: &[Vec3f; N], y: f32) -> Vec3f {
    let u = if y > 0.0 { y.min(1.0).sqrt() * (N - 1) as f32 } else { 0.0 };
    let i = (u as usize).min(N - 2);
    let f = u - i as f32;
    table[i] + (table[i + 1] - table[i]) * f
}

impl Airglow {
    /// The glow for `p` (as clamp() holds it), lifted by `lift`, seen through the air `extinction` tabulates. Its table
    /// (half a millisecond) is filled only `by_night`: by day nothing reads it (`NightSky::glow`) and it stays black.
    fn new(p: &NightParams, lift: f32, extinction: &[Vec3f; EXTINCTION_ROWS], by_night: bool) -> Airglow {
        let strength = p.glow_strength * lift;
        // The glow colour tints the whole glow, the lines and the continuum alike, channel by channel against the
        // default (at it the tint is 1 exactly; black turns the glow off).
        let d = DEFAULT_GLOW_COLOR;
        let c = p.glow_color;
        let tint = vec3f(c[0] / d[0], c[1] / d[1], c[2] / d[2]);
        let lines = AIRGLOW_LINES.map(|(nm, rayleighs, km)| {
            let rgb = spectrum::xyz_to_rgb_keep_luminance(spectrum::line_xyz_per_rayleigh(nm)) * (rayleighs * strength);
            (rgb * tint, shell_k(km))
        });
        // The continuum makes up the rest of the default glow's zenith (G0), in its own colour.
        let g0 = luminance(vec3f(d[0], d[1], d[2])) * GLOW_SCALE;
        let lines_g0: f32 = AIRGLOW_LINES.iter().map(|&(nm, rayleighs, _)| spectrum::line_xyz_per_rayleigh(nm)[1] * rayleighs).sum();
        let continuum = CONTINUUM_TINT * tint * ((g0 - lines_g0).max(0.0) / luminance(CONTINUUM_TINT) * strength);
        let mut glow = Airglow { lines, continuum, zenith_t: extinction_at(extinction, 1.0), table: [Vec3f::default(); GLOW_ROWS] };
        if by_night {
            glow.table = std::array::from_fn(|i| {
                let u = i as f32 / (GLOW_ROWS - 1) as f32;
                glow.exact(u * u)
            });
        }
        glow
    }
}

/// What the moon's face (`moon_face` with Lommel-Seeliger share `ls_share`) is scaled by at phase angle `phase_deg` so
/// that the disc's whole light follows Allen's lunar phase law, its opposition surge included: Allen over the face's own
/// disc mean, 1 at full moon, about 0.37 at a quarter (where the face's mean is a quarter of a full moon's and the real
/// moon's light 0.09).
fn moon_phase_scale(phase_deg: f32, ls_share: f32) -> f32 {
    let a = phase_deg.abs().min(MOON_PHASE_MAX_DEG);
    let face = ls_share * lommel_seeliger_mean(a) + (1.0 - ls_share) * lambert_mean(a);
    allen(a) / face.max(1.0e-4)
}

/// Allen's lunar phase law (Astrophysical Quantities): the moon's whole light at phase angle `phase_deg` against a full
/// moon's, m(a) - m(0) = 0.026 |a| + 4e-9 a^4 (a in degrees).
fn allen(phase_deg: f32) -> f32 {
    let a = phase_deg.abs();
    10.0f32.powf(-0.4 * (0.026 * a + 4.0e-9 * a.powi(4)))
}

/// The disc's mean of the Lommel-Seeliger face 2 cos i / (cos i + cos e) at phase angle `phase_deg`, 1 at full moon:
/// its disc-integrated phase function 1 - sin(a/2) tan(a/2) ln(cot(a/4)).
fn lommel_seeliger_mean(phase_deg: f32) -> f32 {
    let r = phase_deg.abs().min(180.0).to_radians();
    if r < 1.0e-4 {
        return 1.0;
    }
    (1.0 - (0.5 * r).sin() * (0.5 * r).tan() * (1.0 / (0.25 * r).tan()).ln()).max(0.0)
}

/// The disc's mean of the Lambert face cos i at phase angle `phase_deg`: 2/3 of the Lambert sphere's phase function
/// (sin a + (pi - a) cos a) / pi, 2/3 at full moon. The same sum gives a Lambert sphere's light on what it faces per unit
/// of its albedo and of (radius / distance)^2: the Earth's on the moon (`earthshine`).
fn lambert_mean(phase_deg: f32) -> f32 {
    let a = phase_deg.abs().min(180.0).to_radians();
    (2.0 / 3.0 * (a.sin() + (PI - a) * a.cos()) / PI).max(0.0)
}

/// The earthshine on the moon's night side at the moon's phase angle `phase_deg`, against a full moon's disc (see
/// EARTH_ALBEDO): the Earth's light on the moon at its own phase, the supplement of the moon's, sent back as a full moon
/// sends the sun's (Allen's law at EARTHSHINE_PHASE_DEG). 5.4e-5 at new moon, 0 at full.
fn earthshine(phase_deg: f32) -> f32 {
    let r = EARTH_RADIUS_KM / MOON_DISTANCE_KM;
    EARTH_ALBEDO * lambert_mean(180.0 - phase_deg.abs().min(180.0)) * r * r * allen(EARTHSHINE_PHASE_DEG)
}

/// The face's Lommel-Seeliger share at phase angle `phase_deg` (see FACE_FIT_N): the least-squares fit of
/// a x Lommel-Seeliger + b x Lambert to the Hapke face (`hapke_face`) over the lit cells of a FACE_FIT_N x FACE_FIT_N
/// grid of the disc, a / (a + b), held to 0..1. About 0.1 ms.
pub(crate) fn lunar_lambert_share(phase_deg: f32) -> f32 {
    let (sin_g, cos_g) = phase_deg.abs().min(180.0).to_radians().sin_cos();
    // The viewer along +z, the sun in the x-z plane: a surface point (x, y, cos e) faces the sun by x sin g + cos e cos g.
    let (mut ss, mut sl, mut ll, mut hs, mut hl) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for j in 0..FACE_FIT_N {
        let y = (j as f32 + 0.5) / FACE_FIT_N as f32 * 2.0 - 1.0;
        for i in 0..FACE_FIT_N {
            let x = (i as f32 + 0.5) / FACE_FIT_N as f32 * 2.0 - 1.0;
            let r2 = x * x + y * y;
            if r2 >= 1.0 {
                continue;
            }
            let cos_e = (1.0 - r2).sqrt();
            let cos_i = x * sin_g + cos_e * cos_g;
            if !(cos_i > 0.0) {
                continue;
            }
            let h = hapke_face(cos_i, cos_e, cos_g) as f64;
            let (s, l) = ((2.0 * cos_i / (cos_i + cos_e)) as f64, cos_i as f64);
            ss += s * s;
            sl += s * l;
            ll += l * l;
            hs += h * s;
            hl += h * l;
        }
    }
    let det = ss * ll - sl * sl;
    if !(det > 0.0) {
        return 0.0;
    }
    let (a, b) = ((hs * ll - hl * sl) / det, (hl * ss - hs * sl) / det);
    let share = a / (a + b);
    if share.is_finite() { share.clamp(0.0, 1.0) as f32 } else { 0.0 }
}

/// Hapke's bidirectional reflectance of the moon's regolith (see HAPKE_W) at incidence and emission cosines `cos_i`,
/// `cos_e` (> 0) and the phase angle's cosine `cos_g`, without its constant w / 4 pi: the Lommel-Seeliger kernel of the
/// rough surface's effective cosines, times single scattering by the Henyey-Greenstein lobe raised by the shadow-hiding
/// surge plus isotropic multiple scattering (Chandrasekhar's H function, Hapke's (1 + 2x) / (1 + 2 sqrt(1 - w) x)), times
/// the mean slope's shadowing (`hapke_roughness`).
fn hapke_face(cos_i: f32, cos_e: f32, cos_g: f32) -> f32 {
    let (mu0, mu, shadow) = hapke_roughness(cos_i, cos_e, cos_g);
    let cos_g = cos_g.clamp(-1.0, 1.0);
    let xi = HAPKE_XI;
    let lobe = (1.0 - xi * xi) / (1.0 + 2.0 * xi * cos_g + xi * xi).powf(1.5);
    let surge = HAPKE_B0 / (1.0 + (0.5 * cos_g.acos()).min(1.5).tan() / HAPKE_H);
    let gamma = (1.0 - HAPKE_W).sqrt();
    let h = |x: f32| (1.0 + 2.0 * x) / (1.0 + 2.0 * gamma * x);
    mu0 / (mu0 + mu) * (lobe * (1.0 + surge) + h(mu0) * h(mu) - 1.0) * shadow
}

/// Hapke's (1984) macroscopic roughness for the mean slope HAPKE_SLOPE_DEG at `cos_i`, `cos_e` (> 0) and the phase
/// angle's cosine `cos_g`: the effective cosines of incidence and emission on the rough surface, and its shadowing
/// (1 at zero phase, where every shadow hides behind what casts it).
fn hapke_roughness(cos_i: f32, cos_e: f32, cos_g: f32) -> (f32, f32, f32) {
    let tan_t = HAPKE_SLOPE_DEG.to_radians().tan();
    let cot_t = 1.0 / tan_t;
    let chi = 1.0 / (1.0 + PI * tan_t * tan_t).sqrt();
    let (ci, ce) = (cos_i.clamp(1.0e-6, 1.0), cos_e.clamp(1.0e-6, 1.0));
    let (si, se) = ((1.0 - ci * ci).sqrt(), (1.0 - ce * ce).sqrt());
    // The azimuth psi between the planes of incidence and emission, and f(psi) = exp(-2 tan(psi / 2)).
    let cos_psi = if si * se > 1.0e-6 { ((cos_g - ci * ce) / (si * se)).clamp(-1.0, 1.0) } else { 1.0 };
    let psi = cos_psi.acos();
    let s2 = (0.5 * psi).sin().powi(2);
    let f = (-2.0 * (0.5 * psi).min(1.5).tan()).exp();
    // E1(x) = exp(-2/pi cot t cot x) and E2(x) = exp(-1/pi cot^2 t cot^2 x) for an angle x of cosine c and sine s, and
    // eta(x), the effective cosine of x alone.
    let cot_x = |c: f32, s: f32| c / s.max(1.0e-6);
    let e1 = |c: f32, s: f32| (-2.0 / PI * cot_t * cot_x(c, s)).exp();
    let e2 = |c: f32, s: f32| (-(cot_t * cot_x(c, s)).powi(2) / PI).exp();
    let eta = |c: f32, s: f32| chi * (c + s * tan_t * e2(c, s) / (2.0 - e1(c, s)));
    let (e1i, e2i, e1e, e2e) = (e1(ci, si), e2(ci, si), e1(ce, se), e2(ce, se));
    let (eta_i, eta_e) = (eta(ci, si), eta(ce, se));
    let k = psi / PI;
    if ci >= ce {
        // i <= e
        let d = 2.0 - e1e - k * e1i;
        let mu0 = chi * (ci + si * tan_t * (cos_psi * e2e + s2 * e2i) / d);
        let mu = chi * (ce + se * tan_t * (e2e - s2 * e2i) / d);
        (mu0, mu, mu / eta_e * ci / eta_i * chi / (1.0 - f + f * chi * ci / eta_i))
    } else {
        let d = 2.0 - e1i - k * e1e;
        let mu0 = chi * (ci + si * tan_t * (e2i - s2 * e2e) / d);
        let mu = chi * (ce + se * tan_t * (cos_psi * e2i + s2 * e2e) / d);
        (mu0, mu, mu / eta_e * ci / eta_i * chi / (1.0 - f + f * chi * ce / eta_e))
    }
}

/// The B-V colour index at quantile `q` of the naked-eye stars' (to magnitude 6.5), from the Bright Star
/// Catalogue's spread: the hot A and B stars round 0, the K giants round 1.1, few redder than 1.6.
fn bv_quantile(q: f32) -> f32 {
    // (B-V, share of the stars bluer than it)
    const CDF: [(f32, f32); 10] = [
        (-0.30, 0.0), (-0.10, 0.10), (0.10, 0.27), (0.30, 0.38), (0.50, 0.48),
        (0.80, 0.58), (1.00, 0.70), (1.20, 0.85), (1.50, 0.95), (1.90, 1.0),
    ];
    let q = q.clamp(0.0, 1.0);
    for w in CDF.windows(2) {
        let ((b0, c0), (b1, c1)) = (w[0], w[1]);
        if q <= c1 {
            return b0 + (b1 - b0) * (q - c0) / (c1 - c0);
        }
    }
    CDF[CDF.len() - 1].0
}

/// A star's temperature from its B-V index (Ballesteros 2012, the black-body fit): 4600 (1 / (0.92 B-V + 1.7) +
/// 1 / (0.92 B-V + 0.62)) kelvin.
fn bv_kelvin(bv: f32) -> f32 {
    4600.0 * (1.0 / (0.92 * bv + 1.7) + 1.0 / (0.92 * bv + 0.62))
}

impl TownDome {
    /// The dome of the town `lp` (as clamp() holds it) through the air `air`, lifted by `lift`, its light scattered
    /// twice tabled first (`SecondLight`), its rows and that table's built over `run` on `grid`; None when the runner
    /// skipped a row (an overtaken job's).
    fn new(lp: &LightPollutionParams, air: &AtmosphereParams, lift: f32, grid: DomeGrid, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<TownDome> {
        let air = air.clamped();
        let distance = lp.distance_km * 1000.0;
        let town_air = TownAir::new(air.air, air.haze, town_radius_m(lp));
        // The table is the town's light per unit, a function of its distance, its radius and the air alone, and the light
        // scattered twice in it (`SecondLight`) of its radius and the air alone: the last of each is kept per grid, so a
        // bake that changes anything else (the sun, the clouds, the town's strength with its radius set, its lamps) reads
        // them back, and one that moves the town's distance builds the dome's rows alone. A held bake reads a released
        // bake's full table first when it matches (no work, and the better picture), so a drag of anything else keeps
        // the full table and its release builds nothing; it builds coarse tables only for what changed (the review of
        // the owner's lane P3). A released bake never reads a coarse one.
        type KeptSecond = Option<([u32; 3], std::sync::Arc<SecondLight>)>;
        static LAST_SECOND: std::sync::Mutex<[KeptSecond; 2]> = std::sync::Mutex::new([None, None]);
        let second_key = [town_air.radius.to_bits(), air.air.to_bits(), air.haze.to_bits()];
        type Kept = Option<([u32; 4], Vec<Vec3f>)>;
        static LAST: std::sync::Mutex<[Kept; 2]> = std::sync::Mutex::new([None, None]);
        let key = [distance.to_bits(), second_key[0], second_key[1], second_key[2]];
        let slot = |grid: DomeGrid| (grid == DOME_HELD) as usize;
        let readable: &[DomeGrid] = if grid == DOME_HELD { &[DOME_FULL, DOME_HELD] } else { &[DOME_FULL] };
        let kept = {
            let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            readable.iter().find_map(|&g| last[slot(g)].as_ref().filter(|(k, _)| *k == key).map(|(_, table)| (g, table.clone())))
        };
        let (grid, table) = match kept {
            Some(kept) => kept,
            None => {
                let kept_second = LAST_SECOND.lock().unwrap_or_else(|e| e.into_inner())[slot(grid)].as_ref().filter(|(k, _)| *k == second_key).map(|(_, second)| second.clone());
                let second = match kept_second {
                    Some(second) => second,
                    None => {
                        let second = std::sync::Arc::new(SecondLight::new(&town_air, grid, run)?);
                        LAST_SECOND.lock().unwrap_or_else(|e| e.into_inner())[slot(grid)] = Some((second_key, second.clone()));
                        second
                    }
                };
                let table = TownDome::table(distance, &town_air, &second, run)?;
                LAST.lock().unwrap_or_else(|e| e.into_inner())[slot(grid)] = Some((key, table.clone()));
                (grid, table)
            }
        };
        // Walker's law at the reference town through a clear sky fixes the town's light (its sky there scattered once and
        // twice, as Walker's measured skies were by every order): measured once a process, over `run`, by the first bake
        // that needs it (two at once both measure it, the same; neither waits on the other).
        let natural = luminance(vec3f(DEFAULT_GLOW_COLOR[0], DEFAULT_GLOW_COLOR[1], DEFAULT_GLOW_COLOR[2])) * GLOW_SCALE;
        static REFERENCE: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
        let reference = match REFERENCE.get() {
            Some(reference) => *reference,
            None => {
                let air = TownAir::new(1.0, 1.0, TOWN_RADIUS_M);
                let second = SecondLight::new(&air, DOME_FULL, run)?;
                let at_45 = vec3f(FRAC_PI_4.cos(), FRAC_PI_4.sin(), 0.0);
                let reference = luminance(town_scatter(at_45, TOWN_REF_KM * 1000.0, &air, &second));
                *REFERENCE.get_or_init(|| reference)
            }
        };
        let walker = WALKER * TOWN_PEOPLE_PER_STRENGTH * TOWN_REF_KM.powf(-2.5) * natural;
        let light = lp.strength * walker / reference.max(1.0e-30);
        let gain = town_light_rgb(lp) * (light * lift);
        let (s, c) = lp.azimuth_deg.to_radians().sin_cos();
        // dir_from_az_el's frame: x east, -z north.
        Some(TownDome { toward: vec2f(s, -c), table, gain, distance, air: town_air, grid })
    }

    /// The dome's table (`TownDome::table`'s field) for a town `distance` metres off in the air `air`, its light scattered
    /// twice `second`: the dome's rows over `run` on `second`'s grid (DOME_FULL's about 3.5 M ring steps; the light
    /// scattered twice about 4.5 M); None when the runner skipped a row (an overtaken job's).
    fn table(distance: f32, town_air: &TownAir, second: &SecondLight, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Vec<Vec3f>> {
        let grid = second.grid;
        // one view ray a job (DOME_FULL's 1536), not a row of 48 a job: the rows' 32 jobs left a loaded pool waiting on
        // its slowest (round 5's S2)
        let cells: Vec<std::sync::OnceLock<Vec3f>> = (0..grid.rows * grid.columns).map(|_| std::sync::OnceLock::new()).collect();
        run(cells.len(), &|n| {
            let (j, i) = (n / grid.columns, n % grid.columns);
            let v = j as f32 / (grid.rows - 1) as f32;
            let (sin_e, cos_e) = (v * v * FRAC_PI_2).sin_cos();
            let u = i as f32 / (grid.columns - 1) as f32;
            let (sin_a, cos_a) = (u * u * PI).sin_cos();
            let c = town_scatter(vec3f(cos_e * cos_a, sin_e, cos_e * sin_a), distance, town_air, second);
            let _ = cells[n].set(vec3f(c.x.max(1.0e-30).ln(), c.y.max(1.0e-30).ln(), c.z.max(1.0e-30).ln()));
        });
        cells.into_iter().map(|cell| cell.into_inner()).collect()
    }

    /// The town's light on the underside of a level cloud base `height_m` over the ground, times `scale`, as the
    /// radiance of a white base lit by it (its irradiance over pi), tabled by where the base's point stands from the
    /// town's centre (`TownBelow`): straight over the town an overcast night is many times a clear one, since the
    /// lamps' upward light comes back off the cloud instead of being scattered thinly by the clear air, and the deck
    /// over a town on the horizon glows over the town, not over the viewer. The town's light leaves its disc evenly with
    /// Garstang's spread (`lamp_emission`), each ray through the air below the base. Looking down from the point at
    /// angle a from the vertical, the ground at h tan(a) round it sends i(a) sin(a) da df (its intensity per area i,
    /// the distance's square and both cosines folded) over the share of that ring the disc fills (`ring_in_disc`,
    /// exact), so the integral runs over a alone, across the angles the disc can fill: BELOW_ANGLES of them at any
    /// distance, size and height.
    fn below(&self, height_m: f32, scale: f32) -> TownBelow {
        let h = height_m.max(1.0);
        let radius = self.air.radius;
        // (the air below the base per metre of a path from the ground, its haze thickened where the path runs over the
        // town's disc, `TownAir::urban_share`)
        let below = self.air.below_per_m(h);
        // the town's light (the dome's `gain`, its intensity) spread over its disc, as irradiance over pi
        let gain = self.gain * (scale / (PI * PI * radius * radius));
        let reach = radius + h;
        let table = (0..BELOW_TABLE)
            .map(|k| {
                let t = k as f32 / (BELOW_TABLE - 1) as f32;
                if t >= 1.0 {
                    return Vec3f::default();
                }
                let rho = reach * t / (1.0 - t);
                let (a0, a1) = (((rho - radius).max(0.0) / h).atan(), ((rho + radius) / h).atan());
                let da = (a1 - a0) / BELOW_ANGLES as f32;
                let mut sum = Vec3f::default();
                for j in 0..BELOW_ANGLES {
                    let a = a0 + (j as f32 + 0.5) * da;
                    let (sin_a, cos_a) = a.sin_cos();
                    let inside = ring_in_disc(h * sin_a / cos_a, rho, radius);
                    if !(inside > 0.0) {
                        continue;
                    }
                    // the air below the base along the ray, over a straight path from the ground: the same over the arc
                    // with the point over the town, else its mean over the arc's GAUSS3 nodes (`TownAir::first`)
                    let (g, length) = (h * sin_a / cos_a, h / cos_a);
                    let through = if rho <= radius {
                        TownAir::through_below(below, length, 1.0)
                    } else {
                        GAUSS3.iter().fold(Vec3f::default(), |mean, &(x, w)| mean + TownAir::through_below(below, length, self.air.urban_share(g, rho, (x * PI * inside).cos(), h)) * w)
                    };
                    sum += through * (lamp_emission(cos_a) * sin_a * da * TAU * inside);
                }
                sum * gain
            })
            .collect();
        TownBelow { centre: self.toward * self.distance, height: h, reach, table }
    }

    /// The town's glow along `dir`'s azimuth at elevation sine `y` (>= 0).
    fn at(&self, dir: Vec3f, y: f32) -> Vec3f {
        let horizontal = (dir.x * dir.x + dir.z * dir.z).sqrt();
        let elevation = y.atan2(horizontal);
        let cos_a = if horizontal > 1.0e-6 { (dir.x * self.toward.x + dir.z * self.toward.y) / horizontal } else { 1.0 };
        let away = cos_a.clamp(-1.0, 1.0).acos();
        let (rows, columns) = (self.grid.rows, self.grid.columns);
        let rv = (elevation.max(0.0) / FRAC_PI_2).min(1.0).sqrt() * (rows - 1) as f32;
        let cu = (away / PI).min(1.0).sqrt() * (columns - 1) as f32;
        let (j, i) = ((rv as usize).min(rows - 2), (cu as usize).min(columns - 2));
        let (fj, fi) = (rv - j as f32, cu - i as f32);
        let t = |j: usize, i: usize| self.table[j * columns + i];
        let low = t(j, i) + (t(j, i + 1) - t(j, i)) * fi;
        let high = t(j + 1, i) + (t(j + 1, i + 1) - t(j + 1, i)) * fi;
        let l = low + (high - low) * fj;
        vec3f(l.x.exp(), l.y.exp(), l.z.exp()) * self.gain
    }
}

/// The share of a ring of radius `g` whose centre lies `rho` from a disc's centre that falls inside the disc of radius
/// `radius` (its arc inside over its whole circumference), exactly.
fn ring_in_disc(g: f32, rho: f32, radius: f32) -> f32 {
    if rho + g <= radius {
        1.0
    } else if g >= rho + radius || rho >= g + radius {
        0.0
    } else {
        ((g * g + rho * rho - radius * radius) / (2.0 * g * rho)).clamp(-1.0, 1.0).acos() / PI
    }
}

/// The colour of the town `lp`'s light (as clamp() holds it), at luminance 1. With its LED's colour temperature set
/// (`led_kelvin`), a spectrum mix: the white LED's spectrum at that temperature (spectrum.rs `led`, its standard
/// phosphors) and high-pressure sodium's (`sodium_high_pressure`), each at its share of the light (`lamps` white), summed
/// and taken to colour once, so the sodium's clipped blue is not counted against the LED's. In this model's three
/// channels it lies within 3 % of the two colours' own mix: what moves the sky is the share and the temperature, a
/// 2020s city's a tenth sodium and white at 3500 K (`LightPollutionParams::default`). None: the older look, the
/// lamps' colours on the blackbody's line (SODIUM_KELVIN, LED_KELVIN) mixed by `lamps`.
pub fn town_light_rgb(lp: &LightPollutionParams) -> Vec3f {
    match lp.led_kelvin {
        Some(kelvin) => {
            let (white, sodium) = (crate::spectrum::led(kelvin, crate::spectrum::LED_QUALITY_DEFAULT), crate::spectrum::sodium_high_pressure());
            let unit = |s: &crate::spectrum::Spectrum| 1.0 / crate::spectrum::xyz(s)[1].max(1.0e-12);
            let (w, n) = (lp.lamps * unit(&white), (1.0 - lp.lamps) * unit(&sodium));
            let mix: crate::spectrum::Spectrum = std::array::from_fn(|i| w * white[i] + n * sodium[i]);
            crate::spectrum::spectrum_rgb(&mix)
        }
        None => {
            let lamp = |kelvin: f32| {
                let c = kelvin_to_rgb(kelvin);
                c / luminance(c).max(1.0e-9)
            };
            let (sodium, led) = (lamp(SODIUM_KELVIN), lamp(LED_KELVIN));
            sodium + (led - sodium) * lp.lamps
        }
    }
}

/// The lit disc's radius of the town `lp` (as clamp() holds it), metres: its own `radius_km`, else a town's, TOWN_RADIUS_M
/// at Strength 1 growing as the square root of the people, held to TOWN_RADIUS_RANGE_M.
fn town_radius_m(lp: &LightPollutionParams) -> f32 {
    match lp.radius_km {
        Some(km) => km * 1000.0,
        None => (TOWN_RADIUS_M * lp.strength.sqrt()).clamp(TOWN_RADIUS_RANGE_M.0, TOWN_RADIUS_RANGE_M.1),
    }
}

/// The lit disc's radius of the town `lp` (as clamp() holds it), km, as its glow is drawn (`town_radius_m`): its own
/// `radius_km`, else a town's own, 3 km at Strength 1 growing as the square root of the people, 1 to 20 km. What the
/// inspector's Radius shows until it is moved.
pub fn town_radius_km(lp: &LightPollutionParams) -> f32 {
    town_radius_m(lp) / 1000.0
}

/// A lamp's upward light at `cos_psi` from its ground's up (> 0): Garstang's law, faded toward level by what stands
/// round the lamps (TOWN_OBSTRUCTION_SIN).
fn lamp_emission(cos_psi: f32) -> f32 {
    lamp_emission_at(cos_psi.min(1.0).acos(), cos_psi)
}

/// `lamp_emission` at the angle `psi` from the ground's up, its cosine `cos_psi` given too (`TownAir::first`'s rings know
/// both).
fn lamp_emission_at(psi: f32, cos_psi: f32) -> f32 {
    (2.0 * TOWN_GROUND_REFLECTANCE * (1.0 - TOWN_DIRECT_SHARE) * cos_psi + 0.554 * TOWN_DIRECT_SHARE * psi.powi(4)) * smoothstep(0.0, TOWN_OBSTRUCTION_SIN, cos_psi)
}

/// A point whose foot stands this many of the disc's radii from its centre or farther reads the disc's rings as a chord,
/// at half its rings and no fewer than TOWN_CHORD_RINGS_MIN (`TownAir::first`).
const TOWN_CHORD_FOOT: f32 = 2.0;
const TOWN_CHORD_RINGS_MIN: usize = 4;

/// Gauss-Legendre's three nodes and weights on [0, 1]: the haze's phase over each half of a ring's arc.
const GAUSS3: [(f32, f32); 3] = [(0.112_701_67, 0.277_777_8), (0.5, 0.444_444_45), (0.887_298_3, 0.277_777_8)];

/// Gauss-Legendre's rule of `n` nodes on [0, 1], (node, weight) with the weights summing to 1: the even disc's rings
/// (`TownAir::first`). The rules of up to GAUSS_KEPT nodes (every grid's rings and their pieces) are made once a
/// process; a larger one is made for its call.
fn gauss_legendre(n: usize) -> std::borrow::Cow<'static, [(f32, f32)]> {
    static KEPT: std::sync::OnceLock<Vec<Vec<(f32, f32)>>> = std::sync::OnceLock::new();
    if n <= GAUSS_KEPT {
        std::borrow::Cow::Borrowed(&KEPT.get_or_init(|| (0..=GAUSS_KEPT).map(gauss_legendre_rule).collect())[n])
    } else {
        std::borrow::Cow::Owned(gauss_legendre_rule(n))
    }
}

const GAUSS_KEPT: usize = 64;

/// `gauss_legendre`'s rule: the Legendre polynomial's roots by Newton's method from Chebyshev's guesses, in f64.
fn gauss_legendre_rule(n: usize) -> Vec<(f32, f32)> {
    (0..n)
        .map(|i| {
            let mut x = (std::f64::consts::PI * (i as f64 + 0.75) / (n as f64 + 0.5)).cos();
            let mut dp = 1.0;
            for _ in 0..64 {
                // P_n(x) (p1) and P_n-1(x) (p0) by the recurrence, and P_n'(x)
                let (mut p0, mut p1) = (1.0f64, x);
                for k in 2..=n {
                    let k = k as f64;
                    (p0, p1) = (p1, ((2.0 * k - 1.0) * x * p1 - (k - 1.0) * p0) / k);
                }
                dp = n as f64 * (x * p1 - p0) / (x * x - 1.0);
                let step = p1 / dp;
                x -= step;
                if step.abs() < 1.0e-15 {
                    break;
                }
            }
            // from [-1, 1] to [0, 1], the nodes ascending
            ((0.5 * (1.0 - x)) as f32, (1.0 / ((1.0 - x * x) * dp * dp)) as f32)
        })
        .collect()
}

/// A town's air (`town_scatter`'s, `SecondLight`'s, `TownDome::below`'s): the air's Rayleigh and the haze's extinction at
/// the ground per metre, the haze thickened over the town's disc of `radius` metres (`URBAN_HAZE`).
#[derive(Clone, Copy, Debug)]
struct TownAir {
    rayleigh: Vec3f,
    mie: Vec3f,
    radius: f32,
}

impl TownAir {
    fn new(air: f32, haze: f32, radius: f32) -> TownAir {
        TownAir { rayleigh: DOME_RAYLEIGH * air, mie: DOME_MIE_ANGSTROM * (DOME_MIE_550 * haze), radius }
    }

    /// The haze's thickening `rho` metres from the town's centre: 1 + URBAN_HAZE over the disc, 1 beyond its soft edge.
    fn urban(&self, rho: f32) -> f32 {
        let r = self.radius;
        1.0 + URBAN_HAZE * (1.0 - smoothstep(r * (1.0 - 0.5 * TOWN_SOFT), r * (1.0 + 0.5 * TOWN_SOFT), rho))
    }

    /// The air below height `h` (m) per metre of a straight path up to there from the ground: (the air's, the country's
    /// haze), the town's thickening of the haze apart (`urban_share`).
    fn below_per_m(&self, h: f32) -> (Vec3f, Vec3f) {
        let h = h.max(1.0);
        let column = |beta: Vec3f, scale: f32| beta * (scale * (1.0 - (-h / scale).exp()) / h);
        (column(self.rayleigh, DOME_RAYLEIGH_H), column(self.mie, DOME_MIE_H))
    }

    /// The share of the haze on a straight path from the ground at `g` from a point's foot (`rho` from the town's
    /// centre), `c` the cosine of its way round the foot from the centre's, up to the point `h_air` over its ground,
    /// that lies over the town's disc: the haze thickened there (`urban`) only over the disc, not along the whole path.
    /// The path leaves the disc where it crosses the disc's edge (all of it is over the disc when the foot is, the disc
    /// being convex), and the haze along it falls with its height, which rises evenly from the ground to `h_air`.
    fn urban_share(&self, g: f32, rho: f32, c: f32, h_air: f32) -> f32 {
        let radius = self.radius;
        if rho <= radius {
            return 1.0;
        }
        // the ground point S = foot + g (c e1 + s e2) from the centre (inside the disc), the way from S to the foot of
        // length g: S + t (foot - S) leaves the disc at the larger root of g² t² + 2 b t + |S|² - R² = 0
        let inside = (g * g - 2.0 * g * rho * c + rho * rho - radius * radius).min(0.0);
        let b = rho * g * c - g * g;
        let t = ((-b + (b * b - g * g * inside).max(0.0).sqrt()) / (g * g).max(1.0e-6)).clamp(0.0, 1.0);
        let k = h_air.max(0.0) / DOME_MIE_H;
        if k < 1.0e-3 {
            t
        } else {
            (1.0 - (-k * t).exp()) / (1.0 - (-k).exp())
        }
    }

    /// The light through the air below a point along a path `length` metres from the ground, `below` that air per metre
    /// (`below_per_m`), its haze thickened over the town by `share` of it (`urban_share`).
    fn through_below(below: (Vec3f, Vec3f), length: f32, share: f32) -> Vec3f {
        let tau = (below.0 + below.1 * (1.0 + URBAN_HAZE * share)) * length;
        vec3f((-tau.x).exp(), (-tau.y).exp(), (-tau.z).exp())
    }

    /// The air's and the haze's scattering per metre at height `h_air` (above the ground there), `rho` from the town's
    /// centre: (Rayleigh, haze), the haze's albedo in.
    fn scattering(&self, h_air: f32, rho: f32) -> (Vec3f, Vec3f) {
        (self.rayleigh * (-h_air / DOME_RAYLEIGH_H).exp(), self.mie * (self.urban(rho) * DOME_MIE_ALBEDO * (-h_air / DOME_MIE_H).exp()))
    }

    /// The town's even disc's light scattered once at a point toward unit `out` (the way the light leaves), per metre and
    /// per unit of the town's light (its intensity `lamp_emission` spread over the disc's area), over `rings` rings: the point `h` metres
    /// over the town's plane (whose up is `up`), its foot `rho` from the centre, `e1` the unit way from the foot to the
    /// centre in the plane (any for a foot on the centre) and `e2` = up x e1; `h_air` its height over the ground under it
    /// (the air's). Looking down from the point at angle a from the vertical, the ring of the plane at h tan(a) round the
    /// foot sends its light from the share of it the disc fills (`ring_in_disc`), an arc centred on e1: per unit of a,
    /// tan(a) times the arc's angle, through the air below. Rayleigh's phase over the arc is closed in its moments, the
    /// haze's by GAUSS3 over each half.
    ///
    /// The rings stand at Gauss-Legendre's nodes over the angles (`gauss_legendre`), the range cut where a ring leaves the
    /// disc's full inside (a foot over the disc: g = R - rho, the share's kink) and where the lamps' light starts to
    /// fade toward level (TOWN_OBSTRUCTION_SIN), each piece at least a quarter of the rings and the rest by its share
    /// of the angles. The integrand rises to the lamps' near-level light (Garstang's psi^4 term times tan a) and falls to
    /// nothing at level (the obstruction's fade); even midpoints over that hump read it 2 to 5 % high within 200 m of the
    /// ground with 12 rings, so the light scattered once at the second order's low points was that much high and a
    /// view's light scattered once over a core 2 % (zenith) to 4 % (45 degrees) high against the same integral by
    /// quadrature. Over feet from the centre to twice the radius (a town of 4 km), heights of 2 m to 3 km and the light
    /// leaving every way (level the hardest: the haze's forward lobe meets the near-level rings), these nodes read it
    /// within 0.9 % with 12 rings (0.15 % on average), 0.6 % with 16 (0.04 %), 5 % with 8 (0.8 %) and 9 % with the
    /// held grid's 6 (1.7 %). Cut at the kink alone, by the angles' share, one or two nodes held both the hump and the
    /// share's fall near the disc's edge, and none stood at the fade: the light leaving level read up to 28 % high with
    /// 12 or 16 rings (1.2 and 0.6 % on average) and 31 % with 6 (6 %), a town's sky low over its own houses 2 to 7 %
    /// high (round 5 of the owner's lane, 2026-11-22).
    ///
    /// A foot TOWN_CHORD_FOOT radii or more from the centre sees the disc as a chord of rings whose share of it vanishes
    /// as a square root at both ends of the angles: there the rings stand even in t for a = (a0 + a1) / 2 - (a1 - a0) / 2
    /// cos t, where that share is smooth, and half of them read it within 0.03 % (6) to 0.2 % (4), where Gauss-Legendre's
    /// 12 read it 0.03 % high. Most of the light scattered twice's marches and a far town's view rays stand there: with
    /// the phases made once a table and a full ring's arc once a call, the town's tables take a fifth to two fifths
    /// less work (serial, 4 to 20 km towns), their values within 0.2 % (round 5's S2 of the owner's lane).
    #[allow(clippy::too_many_arguments)]
    fn first(&self, rings: usize, h_air: f32, h: f32, rho: f32, e1: Vec3f, e2: Vec3f, up: Vec3f, out: Vec3f) -> Vec3f {
        if !(h > 0.0) {
            return Vec3f::default();
        }
        let radius = self.radius;
        let (a0, a1) = (((rho - radius).max(0.0) / h).atan(), ((rho + radius) / h).atan());
        let (k_r, k_m) = self.scattering(h_air, rho);
        // (the air below per metre of a path from the ground up to the point, times each ring's path, h / cos(a); the
        // town's haze on it where it runs over the disc, `urban_share`)
        let below = self.below_per_m(h_air);
        let (ua, ub, uc) = (up.dot(out), e1.dot(out), e2.dot(out));
        // A ring wholly inside the disc (most of a point over it) spans the half-angle pi: its arc's sines and GAUSS3's
        // nodes on it are the same for every such ring, so they are taken once a call (round 5's S2).
        let arc = |phi0: f32| ((phi0.sin(), (2.0 * phi0).sin()), GAUSS3.map(|(x, _)| (x * phi0).sin_cos()));
        // (only a foot over the disc has full rings; elsewhere the arc is never read)
        let full = if rho <= radius { arc(PI) } else { ((0.0, 0.0), [(0.0, 1.0); 3]) };
        // the ring at angle a from the vertical, `da` of the angles
        let ring = |a: f32, da: f32| -> Vec3f {
            let (sin_a, cos_a) = a.sin_cos();
            let share = ring_in_disc(h * sin_a / cos_a, rho, radius);
            if !(share > 0.0) {
                return Vec3f::default();
            }
            let emitted = lamp_emission_at(a, cos_a);
            if !(emitted > 0.0) {
                return Vec3f::default();
            }
            let phi0 = PI * share;
            // the light's way u = cos(a) up - sin(a) (cos(f) e1 + sin(f) e2) over the arc |f| < phi0; cos(theta) = u . out
            let (p, q, r) = (cos_a * ua, -sin_a * ub, -sin_a * uc);
            let ((sin_phi0, sin_2phi0), nodes) = if share >= 1.0 { full } else { arc(phi0) };
            let (mean_cos, mean_cos2, mean_sin2) =
                if phi0 > 1.0e-4 { (sin_phi0 / phi0, 0.5 + sin_2phi0 / (4.0 * phi0), 0.5 - sin_2phi0 / (4.0 * phi0)) } else { (1.0, 1.0, 0.0) };
            let mean_square = p * p + 2.0 * p * q * mean_cos + q * q * mean_cos2 + r * r * mean_sin2;
            let phase_r = 3.0 / (16.0 * PI) * (1.0 + mean_square);
            let (g, length) = (h * sin_a / cos_a, h / cos_a);
            // the light through the air below: one over the arc with the foot over the town, else each GAUSS3 node's (its
            // path's share over the disc), the haze's phase taken with its node's and the air's with their mean
            let (mean_through, haze_lit) = if rho <= radius {
                let through = TownAir::through_below(below, length, 1.0);
                let mut phase_m = 0.0;
                for ((_, w), (sf, cf)) in GAUSS3.into_iter().zip(nodes) {
                    let base = p + q * cf;
                    phase_m += 0.5 * w * (henyey_greenstein(base + r * sf, DOME_MIE_G) + henyey_greenstein(base - r * sf, DOME_MIE_G));
                }
                (through, through * phase_m)
            } else {
                let (mut mean, mut lit) = (Vec3f::default(), Vec3f::default());
                for ((_, w), (sf, cf)) in GAUSS3.into_iter().zip(nodes) {
                    let base = p + q * cf;
                    let through = TownAir::through_below(below, length, self.urban_share(g, rho, cf, h_air));
                    mean += through * w;
                    lit += through * (0.5 * w * (henyey_greenstein(base + r * sf, DOME_MIE_G) + henyey_greenstein(base - r * sf, DOME_MIE_G)));
                }
                (mean, lit)
            };
            let scatter = k_r * mean_through * phase_r + k_m * haze_lit;
            scatter * (emitted * (sin_a / cos_a) * da * 2.0 * phi0)
        };
        let mut sum = Vec3f::default();
        if rho >= TOWN_CHORD_FOOT * radius {
            let n = rings.div_ceil(2).max(TOWN_CHORD_RINGS_MIN).min(rings);
            let (middle, half, dt) = (0.5 * (a0 + a1), 0.5 * (a1 - a0), PI / n as f32);
            for j in 0..n {
                let (sin_t, cos_t) = ((j as f32 + 0.5) * dt).sin_cos();
                sum += ring(middle - half * cos_t, half * sin_t * dt);
            }
        } else {
            // The pieces, each smooth: cut where a ring leaves the disc's full inside (a foot over the disc) and where
            // the lamps' light starts to fade toward level (TOWN_OBSTRUCTION_SIN), inside (a0, a1).
            let cut = if rho < radius { ((radius - rho) / h).atan() } else { a0 };
            let fade = TOWN_OBSTRUCTION_SIN.acos();
            let (mut edges, mut pieces) = ([a0, a1, a1, a1], 1);
            for b in [cut.min(fade), cut.max(fade)] {
                if rings > pieces && b > edges[pieces - 1] && b < a1 {
                    edges[pieces] = b;
                    pieces += 1;
                }
            }
            edges[pieces] = a1;
            // each piece at least `least` rings (a quarter of them), the rest by its share of the angles, the remainders
            // to the largest parts
            let least = (rings / 4).max(1).min(rings / pieces);
            let free = (rings - least * pieces) as f32;
            let mut counts = [least; 3];
            let mut parts = [0.0f32; 3];
            for i in 0..pieces {
                let part = free * (edges[i + 1] - edges[i]) / (a1 - a0);
                counts[i] += part as usize;
                parts[i] = part - part.floor();
            }
            for _ in counts[..pieces].iter().sum::<usize>()..rings {
                let mut best = 0;
                for i in 1..pieces {
                    if parts[i] > parts[best] {
                        best = i;
                    }
                }
                counts[best] += 1;
                parts[best] = -1.0;
            }
            for i in 0..pieces {
                let (lo, hi) = (edges[i], edges[i + 1]);
                for &(x, w) in gauss_legendre(counts[i]).iter() {
                    sum += ring(lo + (hi - lo) * x, (hi - lo) * w);
                }
            }
        }
        sum * (1.0 / (PI * radius * radius))
    }
}

/// The town's light scattered twice, at a point toward a direction (see SECOND_HEIGHTS), per metre and per unit of the
/// town's light, in the town's own flat frame (its centre at the origin, a point's foot along +x): per unit of each
/// medium's scattering at the point (the air's, the haze's), which the caller takes at the point's own air.
#[derive(Clone, Debug)]
struct SecondLight {
    /// `grid`'s heights x columns2() x polar x azimuths, the azimuth fastest: (the air's phase, the
    /// haze's) over the light scattered once arriving there.
    table: Vec<(Vec3f, Vec3f)>,
    /// The light scattered three times and more, laid out as `table` (`SecondLight::new`; empty while it is built).
    higher: Vec<(Vec3f, Vec3f)>,
    radius: f32,
    /// The near columns' last distance (SECOND_RHO_T_MAX's) and the far columns' (`second_reach`), metres.
    edge: f32,
    far: f32,
    /// Its resolution (DOME_FULL's, or DOME_HELD's in a held bake), the dome's built on it too.
    grid: DomeGrid,
}

/// The near columns' last distance and the far columns' for a town of `radius` metres (`SecondLight::edge`, `far`).
fn second_reach(radius: f32) -> (f32, f32) {
    let edge = radius * SECOND_RHO_T_MAX / (1.0 - SECOND_RHO_T_MAX);
    (edge, SECOND_FAR_M.max(2.0 * edge))
}

/// The table's directions: the polar cosine's midpoints over the sphere and the azimuths' over the half turn from +x
/// (away from the town's centre) toward +z, as a unit vector.
fn second_dir(grid: &DomeGrid, j: usize, l: usize) -> Vec3f {
    let c = -1.0 + 2.0 * (j as f32 + 0.5) / grid.polar as f32;
    let s = (1.0 - c * c).max(0.0).sqrt();
    let (sp, cp) = (PI * (l as f32 + 0.5) / grid.azimuths as f32).sin_cos();
    vec3f(s * cp, c, s * sp)
}

/// The point of `grid`'s row `i` (height) and column `k` (distance from the centre, of `columns2`), metres.
fn second_point(grid: &DomeGrid, i: usize, k: usize, radius: f32) -> (f32, f32) {
    let t = i as f32 / (grid.heights - 1) as f32;
    let rho = if k < grid.rhos {
        let u = SECOND_RHO_T_MAX * k as f32 / (grid.rhos - 1) as f32;
        radius * u / (1.0 - u)
    } else {
        let (edge, far) = second_reach(radius);
        edge * (far / edge).powf((k + 1 - grid.rhos) as f32 / grid.far as f32)
    };
    (SECOND_TOP_M * t * t, rho)
}

impl SecondLight {
    /// The table for the town's air `air` (its disc's radius in) on `grid`, its points built over `run`; None when the
    /// runner skipped one (an overtaken job's).
    ///
    /// Each pass hands the runner its points one by one (heights x columns2(), DOME_FULL's 264), not its heights (12):
    /// a row of 22 points was a long job and the 12 of them left a larger pool's threads idle and a loaded one waiting
    /// on its slowest row (round 5's S2 of the owner's lane).
    fn new(air: &TownAir, grid: DomeGrid, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<SecondLight> {
        let (n_dirs, columns) = (grid.dirs(), grid.columns2());
        let points = grid.heights * columns;
        let dirs: Vec<Vec3f> = (0..grid.polar).flat_map(|j| (0..grid.azimuths).map(move |l| second_dir(&grid, j, l))).collect();
        // each direction stands for itself and its mirror (z to -z), of the same light by the town's symmetry
        let d_omega = 4.0 * PI / (2 * n_dirs) as f32;
        let mirror = |d: Vec3f| vec3f(d.x, d.y, -d.z);
        // Each medium's phase from every table direction and its mirror toward every way out, over its sum across the
        // table's whole sphere for that way out (normalised, so the haze's narrow lobe keeps its energy): way out o's
        // weights at o * n_dirs. Made once a table, so scattering a point's light is a product with them, where the
        // phases were taken anew at every point of both passes: the build of the light scattered twice and more 13 %
        // faster serial, 22 % on 12 threads (round 5's S2 of the owner's lane).
        let phases: Vec<(f32, f32)> = dirs
            .iter()
            .flat_map(|&out| {
                let phase = |w: Vec3f| {
                    let c = -w.dot(out);
                    (3.0 / (16.0 * PI) * (1.0 + c * c), henyey_greenstein(c, DOME_MIE_G))
                };
                let both: Vec<(f32, f32)> = dirs
                    .iter()
                    .map(|&w| {
                        let (a, b) = (phase(w), phase(mirror(w)));
                        (a.0 + b.0, a.1 + b.1)
                    })
                    .collect();
                let (nr, nm) = both.iter().fold((0.0, 0.0), |(r, m), &(a, b)| (r + a, m + b));
                both.into_iter().map(move |(a, b)| (a / nr, b / nm))
            })
            .collect();
        // the light arriving at a point from each table direction, scattered toward each way out by each medium's phase
        // (normalised): the point's entries of the table
        let scatter = |arriving: &[Vec3f]| -> Vec<(Vec3f, Vec3f)> {
            phases
                .chunks_exact(n_dirs)
                .map(|weights| {
                    arriving.iter().zip(weights).fold((Vec3f::default(), Vec3f::default()), |(sr, sm), (&a, &(pr, pm))| (sr + a * pr, sm + a * pm))
                })
                .collect()
        };
        let fluence = |arriving: &[Vec3f]| arriving.iter().fold(Vec3f::default(), |f, &a| f + a) * (2.0 * d_omega);
        // One order's table over `run`: at each point the light of the order before arriving from each table direction
        // (`along`, looking along it) scattered toward each way out, and with `fluences` its fluence there (each
        // direction and its mirror), which only the third order's pass needs; None when the runner skipped a point.
        type Point = (Vec<(Vec3f, Vec3f)>, Vec3f);
        let pass = |along: &(dyn Fn(Vec3f, Vec3f) -> Vec3f + Sync), fluences: bool| -> Option<(Vec<(Vec3f, Vec3f)>, Vec<Vec3f>)> {
            let cells: Vec<std::sync::OnceLock<Point>> = (0..points).map(|_| std::sync::OnceLock::new()).collect();
            run(points, &|n| {
                let (h, rho) = second_point(&grid, n / columns, n % columns, air.radius);
                let p = vec3f(rho, h + 1.0, 0.0);
                let arriving: Vec<Vec3f> = dirs.iter().map(|&w| along(p, w)).collect();
                let kept = if fluences { fluence(&arriving) } else { Vec3f::default() };
                let _ = cells[n].set((scatter(&arriving), kept));
            });
            let (mut table, mut kept) = (Vec::with_capacity(points * n_dirs), Vec::with_capacity(if fluences { points } else { 0 }));
            for cell in cells {
                let (entries, fluence) = cell.into_inner()?;
                table.extend(entries);
                if fluences {
                    kept.push(fluence);
                }
            }
            Some((table, kept))
        };
        // the light scattered once arriving at each point
        let (table, _) = pass(&|p, w| first_along(air, &grid, p, w), false)?;
        let (edge, far) = second_reach(air.radius);
        let mut second = SecondLight { table, higher: Vec::new(), radius: air.radius, edge, far, grid };
        // The third and later orders (`HIGHER_RATIO_MAX`): the light scattered twice arriving at each point from every
        // direction (`second_along`) scattered again is the third order's table, as the light scattered once made the
        // second's; the third order arriving there from every direction over the second's (their fluences) is the share
        // each later order keeps of the one before, so the rest of the series is the third's over 1 - r.
        let (third_table, fluence_twice) = pass(&|p, w| second_along(air, &second, p, w), true)?;
        let third = SecondLight { table: third_table, higher: Vec::new(), radius: air.radius, edge, far, grid };
        let higher_cells: Vec<std::sync::OnceLock<Vec3f>> = (0..points).map(|_| std::sync::OnceLock::new()).collect();
        run(points, &|n| {
            let (h, rho) = second_point(&grid, n / columns, n % columns, air.radius);
            let p = vec3f(rho, h + 1.0, 0.0);
            let thrice = dirs.iter().fold(Vec3f::default(), |f, &w| f + second_along(air, &third, p, w)) * (2.0 * d_omega);
            let twice = fluence_twice[n];
            let rest = |thrice: f32, twice: f32| 1.0 / (1.0 - if twice > 0.0 { (thrice / twice).clamp(0.0, HIGHER_RATIO_MAX) } else { 0.0 });
            let _ = higher_cells[n].set(vec3f(rest(thrice.x, twice.x), rest(thrice.y, twice.y), rest(thrice.z, twice.z)));
        });
        second.higher.reserve(points * n_dirs);
        for (n, cell) in higher_cells.into_iter().enumerate() {
            let series = cell.into_inner()?;
            second.higher.extend(third.table[n * n_dirs..(n + 1) * n_dirs].iter().map(|&(r, m)| (r * series, m * series)));
        }
        Some(second)
    }

    /// The table's cell round a point `h` metres over the town's plane, `rho` from its centre: (row, its weight to the
    /// next, column, its weight to the next), held at the grid's edges.
    fn cell(&self, h: f32, rho: f32) -> (usize, f32, usize, f32) {
        let grid = &self.grid;
        let (i, fi) = second_grid((h / SECOND_TOP_M).sqrt() * (grid.heights - 1) as f32, grid.heights);
        let rho = rho.max(0.0);
        let column = if rho <= self.edge {
            rho / (rho + self.radius) / SECOND_RHO_T_MAX * (grid.rhos - 1) as f32
        } else {
            (grid.rhos - 1) as f32 + (rho / self.edge).ln() / (self.far / self.edge).ln() * grid.far as f32
        };
        let (k, fk) = second_grid(column, grid.columns2());
        (i, fi, k, fk)
    }

    /// The light scattered twice and more (`higher`) at height `h` (m) over the town's plane, `rho` from the town's centre, toward unit `out`
    /// given in the town's frame at the point (x away from the centre, y up, z across), per unit of the air's and the
    /// haze's scattering there: bilinear over the height and the distance, and over the direction's polar cosine and
    /// azimuth, held at the grid's edges. Nothing below the town's plane, where the light scattered once does not reach
    /// either (a far town's, under the curve of the Earth).
    fn at(&self, h: f32, rho: f32, out: Vec3f) -> (Vec3f, Vec3f) {
        if !(h > 0.0) {
            return (Vec3f::default(), Vec3f::default());
        }
        let (i, fi, k, fk) = self.cell(h, rho);
        let grid = &self.grid;
        let (j, fj) = second_grid((out.y + 1.0) * 0.5 * grid.polar as f32 - 0.5, grid.polar);
        let (l, fl) = second_grid(out.z.abs().atan2(out.x) / PI * grid.azimuths as f32 - 0.5, grid.azimuths);
        let (n_dirs, columns, azimuths) = (grid.dirs(), grid.columns2(), grid.azimuths);
        let lerp = |a: (Vec3f, Vec3f), b: (Vec3f, Vec3f), f: f32| (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
        let read = |table: &[(Vec3f, Vec3f)]| {
            let cell = |i: usize, k: usize| {
                let base = (i * columns + k) * n_dirs;
                let t = |j: usize, l: usize| table[base + j * azimuths + l];
                lerp(lerp(t(j, l), t(j, l + 1), fl), lerp(t(j + 1, l), t(j + 1, l + 1), fl), fj)
            };
            lerp(lerp(cell(i, k), cell(i, k + 1), fk), lerp(cell(i + 1, k), cell(i + 1, k + 1), fk), fi)
        };
        let twice = read(&self.table);
        if self.higher.is_empty() {
            return twice;
        }
        let more = read(&self.higher);
        (twice.0 + more.0, twice.1 + more.1)
    }
}

/// A place `x` on a grid of `n` points: (the point below, the weight to the next), held at the grid's edges.
fn second_grid(x: f32, n: usize) -> (usize, f32) {
    let x = x.clamp(0.0, (n - 1) as f32);
    let i = (x as usize).min(n - 2);
    (i, x - i as f32)
}

/// How far a march from `p` (the town's flat frame, y up) along unit `w` runs before the ground or the top of the
/// scattering air, metres.
fn along_reach(p: Vec3f, w: Vec3f) -> f32 {
    if w.y > 1.0e-4 {
        ((DOME_TOP_M - p.y) / w.y).min(400_000.0)
    } else if w.y < -1.0e-4 {
        p.y / -w.y
    } else {
        400_000.0
    }
}

/// The town's light scattered twice arriving at `p` (the town's flat frame, metres, y up) from unit `w` (looking along
/// it), marched as `first_along` marches the light scattered once: at each step the light scattered twice there toward
/// p (`second`'s table, at the step's own air), through the air in front.
fn second_along(air: &TownAir, second: &SecondLight, p: Vec3f, w: Vec3f) -> Vec3f {
    let reach = along_reach(p, w);
    let steps = second.grid.second_steps;
    let mut tau = Vec3f::default();
    let mut sum = Vec3f::default();
    let mut s0 = 0.0;
    for k in 0..steps {
        let t = (k + 1) as f32 / steps as f32;
        let s1 = reach * t * t;
        let (s, ds) = (0.5 * (s0 + s1), s1 - s0);
        let x = p + w * s;
        let h = x.y.max(0.0);
        let rho = (x.x * x.x + x.z * x.z).sqrt();
        let ext = air.rayleigh * (-h / DOME_RAYLEIGH_H).exp() + air.mie * ((-h / DOME_MIE_H).exp() * air.urban(rho));
        let to_middle = tau + ext * (0.5 * ds);
        if h > 0.0 {
            // the way the light leaves x (toward p, along -w) in the table's frame at x: away from the centre, up, across
            let (ax, az) = if rho > 1.0e-3 { (x.x / rho, x.z / rho) } else { (1.0, 0.0) };
            let local = vec3f(-(w.x * ax + w.z * az), -w.y, -(w.z * ax - w.x * az));
            let (k_r, k_m) = air.scattering(h, rho);
            let (tr, tm) = second.at(h, rho, local);
            let through = vec3f((-to_middle.x).exp(), (-to_middle.y).exp(), (-to_middle.z).exp());
            sum += (k_r * tr + k_m * tm) * through * ds;
        }
        tau += ext * ds;
        s0 = s1;
    }
    sum
}

/// The town's light scattered once arriving at `p` (the town's flat frame, metres, y up) from unit `w` (looking along
/// it): `grid`'s steps out to the ground or the top of the scattering air, squared from p.
fn first_along(air: &TownAir, grid: &DomeGrid, p: Vec3f, w: Vec3f) -> Vec3f {
    let reach = along_reach(p, w);
    let up = vec3f(0.0, 1.0, 0.0);
    let mut tau = Vec3f::default();
    let mut sum = Vec3f::default();
    let mut s0 = 0.0;
    for k in 0..grid.second_steps {
        let t = (k + 1) as f32 / grid.second_steps as f32;
        let s1 = reach * t * t;
        let (s, ds) = (0.5 * (s0 + s1), s1 - s0);
        let x = p + w * s;
        let h = x.y.max(0.0);
        let rho = (x.x * x.x + x.z * x.z).sqrt();
        let ext = air.rayleigh * (-h / DOME_RAYLEIGH_H).exp() + air.mie * ((-h / DOME_MIE_H).exp() * air.urban(rho));
        // the air in front to the step's middle
        let to_middle = tau + ext * (0.5 * ds);
        if h > 0.0 {
            let (e1, e2) = if rho > 1.0e-3 { (vec3f(-x.x / rho, 0.0, -x.z / rho), vec3f(x.z / rho, 0.0, -x.x / rho)) } else { (vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0)) };
            let through = vec3f((-to_middle.x).exp(), (-to_middle.y).exp(), (-to_middle.z).exp());
            sum += air.first(grid.second_rings, h, h, rho, e1, e2, up, -w) * through * ds;
        }
        tau += ext * ds;
        s0 = s1;
    }
    sum
}

/// A town's light scattered toward the viewer along unit `view` (in a frame with the town `distance` metres away along
/// +x, its air `air`), per unit of its light: Garstang's (1986) model on a curved Earth, the town an even disc, its haze
/// thickened over the town, with the light scattered twice and the orders after it (`SecondLight::higher`). The view ray is marched; at each step the town's light
/// scattered once there (`TownAir::first`) and twice (`second`) comes back through the air in front.
fn town_scatter(view: Vec3f, distance: f32, air: &TownAir, second: &SecondLight) -> Vec3f {
    let earth = EARTH_RADIUS_KM * 1000.0;
    // The town's ground lies below the viewer's tangent plane by d² / 2R; its up leans away from the viewer.
    let town = vec3f(distance, -DOME_VIEWER_M - distance * distance / (2.0 * earth), 0.0);
    let town_up = vec3f(distance / earth, 1.0, 0.0).normalize();
    // Heights above the curved ground of a point in the viewer's frame (the viewer at its height).
    let height = |p: Vec3f| p.y + DOME_VIEWER_M + (p.x * p.x + p.z * p.z) / (2.0 * earth);
    // The ray leaves the scattering air (DOME_TOP_M over the curved ground) at `reach`: height(view s) = DOME_TOP_M
    // solved for s, in the form that keeps its precision straight up. It covers the town and all the air beyond it
    // that scatters, about 710 km out along a level ray.
    let flat = (view.x * view.x + view.z * view.z) / (2.0 * earth);
    let rise = DOME_TOP_M - DOME_VIEWER_M;
    let reach = 2.0 * rise / (view.y + (view.y * view.y + 4.0 * flat * rise).sqrt());
    // The town's light gathers where the ray passes it closest, `near` along the ray and `pass` from the town's centre,
    // and falls off about as the square of the distance from there: the steps are even in t for s = near + pass sinh(t),
    // short round the town and growing in proportion to the distance from it.
    let near = town.dot(view).clamp(0.0, reach);
    let pass = (town - view * near).length().max(1.0);
    let (t0, t1) = (-(near / pass).asinh(), ((reach - near) / pass).asinh());
    let grid = &second.grid;
    let step_end = |k: usize| (near + pass * (t0 + (t1 - t0) * (k as f32 / grid.steps as f32)).sinh()).clamp(0.0, reach);
    // where a point stands over the town: its height over the town's plane, its foot's distance from the centre and the
    // town's frame there (e1 toward the centre, e2 = up x e1)
    let side = vec3f(0.0, 0.0, 1.0);
    let over_town = |p: Vec3f| {
        let q = p - town;
        let h = q.dot(town_up);
        let foot = q - town_up * h;
        let rho = foot.length();
        let e1 = if rho > 1.0e-3 { foot * (-1.0 / rho) } else { Vec3f::cross(side, town_up).normalize() };
        (h, rho, e1, Vec3f::cross(town_up, e1))
    };
    // the light leaves toward the viewer
    let out = -view;
    let mut tau = Vec3f::default();
    let mut sum = Vec3f::default();
    let mut s0 = 0.0;
    let (mut h_start, mut rho_start) = (DOME_VIEWER_M, over_town(Vec3f::default()).1);
    for k in 0..grid.steps {
        let s1 = step_end(k + 1);
        let (s, ds) = (0.5 * (s0 + s1), s1 - s0);
        let p = view * s;
        let h_air = height(p);
        if h_air > DOME_TOP_M {
            break;
        }
        let (h, rho, e1, e2) = over_town(p);
        let p1 = view * s1;
        let (h_end, rho_end) = (height(p1), over_town(p1).1);
        // The air in front, to the step's middle: each half step's as the layers' exponentials averaged over its
        // heights, exact for a straight piece, so the long steps far from the town keep the air in front right; the haze
        // thickened by the town where the half step stands.
        let piece = |a: f32, b: f32, rho_a: f32, rho_b: f32| {
            let (na, nb) = ((-a / DOME_RAYLEIGH_H).exp(), (-b / DOME_RAYLEIGH_H).exp());
            let (ma, mb) = ((-a / DOME_MIE_H).exp(), (-b / DOME_MIE_H).exp());
            let haze = mean_density(ma, mb, a, b, DOME_MIE_H) * air.urban(0.5 * (rho_a + rho_b));
            (air.rayleigh * mean_density(na, nb, a, b, DOME_RAYLEIGH_H) + air.mie * haze) * (0.5 * ds)
        };
        tau += piece(h_start, h_air, rho_start, rho);
        let through = vec3f((-tau.x).exp(), (-tau.y).exp(), (-tau.z).exp());
        // the way out in the town's frame at the point: x away from the centre, y up, z across
        let local = vec3f(-out.dot(e1), out.dot(town_up), out.dot(e2));
        let once = air.first(grid.rings, h_air, h, rho, e1, e2, town_up, out);
        // the light scattered twice, tabled where the point stands over the town's plane, scattered by its own air
        let (k_r, k_m) = air.scattering(h_air, rho);
        let (twice_r, twice_m) = second.at(h, rho, local);
        sum += (once + k_r * twice_r + k_m * twice_m) * through * ds;
        tau += piece(h_air, h_end, rho, rho_end);
        (s0, h_start, rho_start) = (s1, h_end, rho_end);
    }
    sum
}

/// The mean density of an exponential layer of scale height `scale` over a straight piece from height `a` to height
/// `b`, its densities there `na` and `nb`: (na - nb) scale / (b - a), or their mean where the heights are too close
/// for the difference.
fn mean_density(na: f32, nb: f32, a: f32, b: f32, scale: f32) -> f32 {
    let dh = b - a;
    if dh.abs() < 0.01 * scale { 0.5 * (na + nb) } else { (na - nb) * scale / dh }
}

/// The Henyey-Greenstein phase function, normalised over the sphere.
fn henyey_greenstein(cos_g: f32, g: f32) -> f32 {
    let d = (1.0 + g * g - 2.0 * g * cos_g).max(1.0e-6);
    (1.0 - g * g) / (4.0 * PI * d * d.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dir_from_az_el, vec, AuroraParams, Env, HdriParams, MilkyWayParams, NebulaParams};
    use makepad_render_material::ibl;

    #[test]
    fn star_hours_reads_solar_time_or_the_manual_sun() {
        // The default sun: time mode, longitude 0, time zone 0.
        let mut sun = SunParams { hour: 22.0, ..Default::default() };
        assert!((star_hours(&sun) - 22.0).abs() < 1.0e-5);
        // 15 degrees east of the zone's meridian, the sun runs an hour ahead of the clock.
        sun.longitude = 15.0;
        assert!((star_hours(&sun) - 23.0).abs() < 1.0e-5);
        sun.hour = 23.5;
        assert!((star_hours(&sun) - 0.5).abs() < 1.0e-4, "wraps past midnight");
        // Manual: the hour is read off the sun's azimuth. East is 6 h, the noon side 12 h, west 18 h.
        sun.mode = "manual".to_string();
        sun.latitude = 45.0;
        for (az, hours) in [(90.0, 6.0), (180.0, 12.0), (270.0, 18.0)] {
            sun.azimuth_deg = az;
            assert!((star_hours(&sun) - hours).abs() < 1.0e-4, "north, az {az}");
        }
        sun.latitude = -30.0;
        for (az, hours) in [(90.0, 6.0), (0.0, 12.0), (270.0, 18.0)] {
            sun.azimuth_deg = az;
            assert!((star_hours(&sun) - hours).abs() < 1.0e-4, "south, az {az}");
        }
    }

    /// The direction at the centre of an equirect texel, in ibl's convention.
    fn uv_dir(u: f32, v: f32) -> Vec3f {
        vec(ibl::equirect_uv_to_dir([u, v]))
    }

    fn night_at(p: &NightParams, sun_elevation_deg: f32) -> NightSky {
        NightSky::new(p, 7, dir_from_az_el(200.0, sun_elevation_deg), 22.0, 45.0)
    }

    /// Every grid cell that can touch the unit sphere.
    fn all_cells() -> impl Iterator<Item = [i32; 3]> {
        let n = STAR_GRID as i32 + 1;
        (-n..=n).flat_map(move |z| (-n..=n).flat_map(move |y| (-n..=n).map(move |x| [x, y, z])))
    }

    /// The first star, in grid order, whose world direction is at least `min_y` up.
    fn first_star_above(sky: &NightSky, min_y: f32) -> Option<Vec3f> {
        all_cells().filter_map(|c| sky.star_in_cell(c)).map(|s| sky.to_world(s.dir)).find(|w| w.y > min_y)
    }

    /// The luminance of the moon's face's albedo along `dir`, as `NightSky::moon` reads it there (its finest level).
    fn face_albedo(sky: &NightSky, dir: Vec3f) -> f32 {
        let m = sky.moon.as_ref().expect("a moon");
        let p = project(&m.frame, dir).expect("on the moon");
        let a = moon_face::albedo_rgb(m.face.sample(-p.x / m.tan_radius, p.y / m.tan_radius, 0.0));
        luminance(vec3f(a[0], a[1], a[2]))
    }

    /// A direction on the moon's disc at the screen coordinates (sx to the right,
    /// sy up) of a viewer facing it, in units of the radius. ibl's basis puts the
    /// frame's `right` on the viewer's left, hence the minus.
    fn moon_point(frame: &LightFrame, radius_deg: f32, sx: f32, sy: f32) -> Vec3f {
        let t = radius_deg.to_radians().tan();
        (frame.center - frame.right * (sx * t) + frame.up * (sy * t)).normalize()
    }

    #[test]
    fn night_factor_follows_the_sun() {
        let p = NightParams::default();
        assert_eq!(night_at(&p, 10.0).night_factor(), 0.0);
        assert_eq!(night_at(&p, 0.0).night_factor(), 0.0);
        assert!((night_at(&p, -6.0).night_factor() - 0.5).abs() < 1.0e-3);
        assert_eq!(night_at(&p, -13.0).night_factor(), 1.0);
    }

    #[test]
    fn stars_and_glow_are_zero_by_day() {
        let day = night_at(&NightParams::default(), 60.0);
        for i in 0..800 {
            let dir = uv_dir(((i % 40) as f32 + 0.5) / 40.0, ((i / 40) as f32 + 0.5) / 20.0);
            assert_eq!(day.stars(dir), Vec3f::default());
            assert_eq!(day.glow(dir), Vec3f::default());
            assert_eq!(day.ground(dir, Vec3f::all(0.2)), Vec3f::default());
        }
        assert_eq!(day.ambient(), Vec3f::default());
    }

    #[test]
    fn the_default_field_holds_thousands_of_stars_evenly() {
        let night = night_at(&NightParams::default(), -30.0);
        let stars: Vec<Vec3f> = all_cells().filter_map(|c| night.star_in_cell(c)).map(|s| s.dir).collect();
        // About 4,700 at density 0.5, the Milky Way boost included (the naked-eye sky
        // holds about 9,000 to magnitude 6.5).
        assert!(stars.len() > 2500 && stars.len() < 7000, "{} stars", stars.len());
        for s in &stars {
            assert!((s.length() - 1.0).abs() < 1.0e-5, "a star is a unit direction: {s:?}");
        }
        // No pinch at the poles: the polar caps (|y| > 0.8, a fifth of the sphere) hold
        // about a fifth of the stars.
        let polar = stars.iter().filter(|s| s.y.abs() > 0.8).count() as f32 / stars.len() as f32;
        assert!(polar > 0.12 && polar < 0.28, "polar share {polar}");
    }

    #[test]
    fn more_stars_along_the_milky_way() {
        let night = night_at(&NightParams::default(), -30.0);
        // Two bands of equal solid angle: within 10 degrees of the galactic equator
        // (|sin b| < 0.17) and a band far from it (0.5 < |sin b| <= 0.67).
        let (mut band, mut away) = (0usize, 0usize);
        for s in all_cells().filter_map(|c| night.star_in_cell(c)) {
            let sin_b = night.gal_pole.dot(s.dir).abs();
            if sin_b < 0.17 {
                band += 1;
            } else if sin_b > 0.5 && sin_b <= 0.67 {
                away += 1;
            }
        }
        assert!(away > 200 && band as f32 > 1.3 * away as f32, "milky way {band}, away {away}");
    }

    #[test]
    fn stars_shine_at_night_with_finite_energy() {
        let night = night_at(&NightParams::default(), -30.0);
        // A star the field placed high in the sky is lit at its centre.
        let star = first_star_above(&night, 0.3).expect("the default density places stars");
        let at_star = night.stars(star);
        assert!(at_star.is_finite() && luminance(at_star) > 0.0, "{at_star:?}");
        // Total starlight over the upper hemisphere. It must be finite and positive, and
        // far below a full moon's (adapted) irradiance of about 0.04.
        let (w, h) = (256usize, 128usize);
        let mut total = 0.0f64;
        for y in 0..h / 2 {
            let theta = (y as f32 + 0.5) / h as f32 * PI;
            let d_omega = (TAU / w as f32) * (PI / h as f32) * theta.sin();
            for x in 0..w {
                let l = night.stars(uv_dir((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32));
                assert!(l.is_finite() && l.x >= 0.0 && l.y >= 0.0 && l.z >= 0.0);
                total += (luminance(l) * d_omega) as f64;
            }
        }
        assert!(total > 1.0e-8 && total < 1.0e-3, "starlight {total}");
    }

    #[test]
    fn the_star_profile_integrates_to_one() {
        // Riemann sum of the windowed two-Gaussian profile over its tangent plane.
        let step = STAR_SIGMA_CORE / 6.0;
        let n = (3.0 * STAR_SIGMA_HALO / step).ceil() as i32;
        let mut sum = 0.0f64;
        for i in -n..=n {
            for j in -n..=n {
                let (x, y) = (i as f32 * step, j as f32 * step);
                sum += star_kernel(x * x + y * y) as f64;
            }
        }
        let mass = sum * (step as f64) * (step as f64);
        assert!((mass - 1.0).abs() < 0.02, "{mass}");
    }

    #[test]
    fn a_star_is_never_clipped_by_its_cell() {
        // Every direction within a star's reach gathers that star: the grid, the
        // shell and the reach are chosen so the star's cell is always among the
        // 3x3x3 cells around the direction's own.
        assert!(STAR_GRID * (3.0 * STAR_SIGMA_HALO).asin() + STAR_SHELL < 1.0);
        let night = night_at(&NightParams::default(), -30.0);
        let star = all_cells().filter_map(|c| night.star_in_cell(c)).next().expect("a star");
        // Sample a ring at 0.8 of the reach around the star, in star space.
        let axis = if star.dir.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let t1 = Vec3f::cross(axis, star.dir).normalize();
        let t2 = Vec3f::cross(star.dir, t1);
        let r = 0.8 * (3.0 * STAR_SIGMA_HALO);
        let expected = star.color * (star.flux * star_kernel(r * r));
        for i in 0..24 {
            let a = i as f32 / 24.0 * TAU;
            let s = (star.dir * (1.0 - r * r).sqrt() + t1 * (r * a.cos()) + t2 * (r * a.sin())).normalize();
            let got = night.star_field(s);
            // Other stars may add to it, never take from it.
            assert!(got.x >= expected.x * 0.999 && got.y >= expected.y * 0.999 && got.z >= expected.z * 0.999, "{got:?} < {expected:?}");
        }
    }

    #[test]
    fn a_512_preview_shows_stars_above_the_glow() {
        let p = NightParams { moon: false, ..Default::default() };
        let night = night_at(&p, -30.0);
        let (w, h) = (512usize, 256usize);
        let mut visible = 0;
        for y in 0..h / 2 {
            for x in 0..w {
                let dir = uv_dir((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                if luminance(night.stars(dir)) > luminance(night.glow(dir)) {
                    visible += 1;
                }
            }
        }
        assert!(visible >= 10, "only {visible} star pixels stand out at 512x256");
    }

    #[test]
    fn the_seed_places_the_stars() {
        let p = NightParams::default();
        let a = NightSky::new(&p, 7, dir_from_az_el(200.0, -30.0), 22.0, 45.0);
        let b = NightSky::new(&p, 7, dir_from_az_el(200.0, -30.0), 22.0, 45.0);
        let c = NightSky::new(&p, 8, dir_from_az_el(200.0, -30.0), 22.0, 45.0);
        let star = first_star_above(&a, 0.3).expect("a star");
        assert_eq!(a.stars(star), b.stars(star));
        let moved = all_cells().any(|cell| a.star_in_cell(cell) != c.star_in_cell(cell));
        assert!(moved, "another seed gives another sky");
    }

    #[test]
    fn the_moons_lit_side_faces_the_sun() {
        // The default moon: az 135, el 30, 0.52 degrees across.
        let p = NightParams::default();
        let frame = light_frame(135.0, 30.0, 0.0);
        let r = 0.5 * p.moon_size_deg;
        // The sun below the horizon, 90 degrees of azimuth clockwise from the moon,
        // i.e. to the viewer's right: lit on the right.
        let right_lit = NightSky::new(&p, 1, dir_from_az_el(225.0, -10.0), 22.0, 45.0);
        let right = luminance(right_lit.moon(moon_point(&frame, r, 0.6, 0.0)));
        let left = luminance(right_lit.moon(moon_point(&frame, r, -0.6, 0.0)));
        assert!(right > 100.0 * left, "right {right}, left {left}");
        assert!(left > 0.0, "earthshine keeps the dark side faintly visible");
        // The sun on the other side: lit on the left.
        let left_lit = NightSky::new(&p, 1, dir_from_az_el(45.0, -10.0), 22.0, 45.0);
        let right = luminance(left_lit.moon(moon_point(&frame, r, 0.6, 0.0)));
        let left = luminance(left_lit.moon(moon_point(&frame, r, -0.6, 0.0)));
        assert!(left > 100.0 * right, "right {right}, left {left}");
        // The sun opposite the moon: a full moon, lit evenly (each point's light over its face's albedo there).
        let full = NightSky::new(&p, 1, dir_from_az_el(315.0, -30.0), 22.0, 45.0);
        let a = luminance(full.moon(moon_point(&frame, r, 0.6, 0.0))) / face_albedo(&full, moon_point(&frame, r, 0.6, 0.0));
        let b = luminance(full.moon(moon_point(&frame, r, -0.6, 0.0))) / face_albedo(&full, moon_point(&frame, r, -0.6, 0.0));
        assert!(a > 0.0 && (a - b).abs() < 0.01 * a, "{a} {b}");
        // Outside the disc there is no moon.
        assert_eq!(full.moon(dir_from_az_el(135.0, 31.0)), Vec3f::default());
    }

    #[test]
    fn the_moon_is_a_key_only_at_night_and_when_risen() {
        let key = |p: &NightParams, sun_el: f32| NightSky::new(p, 1, dir_from_az_el(315.0, sun_el), 22.0, 45.0).moon_key();
        let mut p = NightParams::default();
        assert!(key(&p, 20.0).is_none(), "day");
        assert!(key(&p, -3.0).is_none(), "civil twilight still outshines the moon");
        let k = key(&p, -10.0).expect("night, moon up");
        assert!(k.dir.dot(dir_from_az_el(135.0, 30.0)) > 0.99999);
        assert!(k.radiance.is_finite() && luminance(k.radiance) > 0.0);
        assert!((k.cos_radius - 0.26f32.to_radians().cos()).abs() < 1.0e-6);
        // A hard-edged disc under a degree wide: all its emission reaches a facing
        // surface, and it is its own covering cone.
        assert_eq!((k.facing, k.cos_cover), (1.0, k.cos_radius));
        assert!(k.validate().is_ok(), "{k:?}");
        p.moon_elevation_deg = -5.0;
        assert!(key(&p, -10.0).is_none(), "a set moon is no key");
        p.moon_elevation_deg = 30.0;
        p.moon = false;
        assert!(key(&p, -10.0).is_none(), "no moon, no key");
    }

    /// M6: the moon's key carries the disc's whole emission (its mean over
    /// the disc's true solid angle) through the f32 cone it stores, at the
    /// 0.1 degree minimum as at the real moon's half degree.
    #[test]
    fn the_moons_key_carries_its_emission_through_its_f32_cone() {
        for size_deg in [0.1f32, 0.53] {
            let p = NightParams { moon_size_deg: size_deg, ..Default::default() };
            let night = NightSky::new(&p, 1, dir_from_az_el(315.0, -30.0), 22.0, 45.0);
            let key = night.moon_key().expect("night, moon up");
            let m = night.moon.as_ref().unwrap();
            let r = (0.5 * size_deg).to_radians();
            let want = m.mean * (4.0 * PI * (0.5 * r).sin().powi(2));
            let got = key.irradiance();
            for (g, w) in [(got.x, want.x), (got.y, want.y), (got.z, want.z)] {
                assert!((g / w - 1.0).abs() < 1.0e-6, "{size_deg} deg: {g} for {w}");
            }
        }
    }

    /// The natural glow brightens toward the horizon (van Rhijn, less the air's extinction over the shells' own air
    /// mass: Krisciunas & Schaefer), and is greener and redder there than at the zenith (the lines' shells gain more
    /// than the even continuum); the air dims it more with more haze. Before the lines it was one colour 5.7 times
    /// the zenith at the horizon; dark-sky photographs show about 1.1 to 1.5.
    #[test]
    fn night_glow_brightens_toward_the_horizon() {
        let p = NightParams { moon: false, ..Default::default() };
        let night = night_at(&p, -30.0);
        let zenith = night.glow(vec3f(0.0, 1.0, 0.0));
        let low: Vec<Vec3f> = [1.0f32, 5.0, 10.0].iter().map(|&el| night.glow(dir_from_az_el(0.0, el))).collect();
        println!("glow over the zenith's: {:?}", low.iter().map(|c| luminance(*c) / luminance(zenith)).collect::<Vec<_>>());
        for c in &low {
            assert!(luminance(*c) > 1.1 * luminance(zenith) && luminance(*c) < 3.0 * luminance(zenith), "zenith {zenith:?}, low {c:?}");
            assert!(c.z / c.y < zenith.z / zenith.y, "bluest at the zenith: {zenith:?}, low {c:?}");
        }
        assert_eq!(night.glow(vec3f(0.0, -1.0, 0.0)), Vec3f::default());
        // Haze dims the glow near the horizon against the zenith.
        let sun = dir_from_az_el(200.0, -30.0);
        let hazy_air = AtmosphereParams { haze: 4.0, ..AtmosphereParams::default() };
        let hazy = NightSky::new_par(&p, 7, &Atmosphere::new(sun, &hazy_air, &SunDiscParams::default()), &hazy_air, 22.0, 45.0, false, &super::super::caster::serial_rows).unwrap();
        let ratio = |n: &NightSky| luminance(n.glow(dir_from_az_el(0.0, 5.0))) / luminance(n.glow(vec3f(0.0, 1.0, 0.0)));
        assert!(ratio(&hazy) < ratio(&night), "hazy {}, clear {}", ratio(&hazy), ratio(&night));
    }

    #[test]
    fn moonlight_reaches_the_ground_and_the_clouds() {
        let p = NightParams::default();
        let moonlit = NightSky::new(&p, 1, dir_from_az_el(315.0, -30.0), 22.0, 45.0);
        let mut dark = p.clone();
        dark.moon = false;
        let moonless = NightSky::new(&dark, 1, dir_from_az_el(315.0, -30.0), 22.0, 45.0);
        let grey = Vec3f::all(0.2);
        let down = vec3f(0.0, -1.0, 0.0);
        let lit = luminance(moonlit.ground(down, grey));
        let unlit = luminance(moonless.ground(down, grey));
        assert!(unlit > 0.0 && lit > 5.0 * unlit, "moonlit {lit}, moonless {unlit}");
        assert!(luminance(moonlit.ambient()) > luminance(moonless.ambient()));
        assert!(luminance(moonless.ambient()) > 0.0);
        assert_eq!(moonlit.ground(vec3f(0.0, 1.0, 0.0), grey), Vec3f::default());
    }

    #[test]
    fn a_night_env_draws_the_moon_and_makes_it_the_key() {
        let mut p = HdriParams::default();
        p.sky.sun.mode = "manual".to_string();
        p.sky.sun.elevation_deg = -30.0;
        // Opposite the default moon (az 135, el 30): a full moon.
        p.sky.sun.azimuth_deg = 315.0;
        let env = Env::new(&p);
        let moon_dir = dir_from_az_el(135.0, 30.0);
        let at_moon = luminance(env.radiance(moon_dir));
        let beside = luminance(env.radiance(dir_from_az_el(135.0, 36.0)));
        assert!(at_moon > 100.0 * beside, "moon {at_moon}, sky beside it {beside}");
        let key = env.sun().expect("with the sun 30 degrees down, the risen moon is the key");
        assert!(key.dir.dot(moon_dir) > 0.99999);
        assert!(key.radiance.is_finite() && luminance(key.radiance) > 0.0);
        // The map's yaw turns the moon and its key together, counter-clockwise seen
        // from above (ibl's sign): azimuth 135 shows at 95.
        p.rotation_deg = 40.0;
        let turned = Env::new(&p);
        let turned_dir = dir_from_az_el(95.0, 30.0);
        assert!(turned.sun().expect("still the key").dir.dot(turned_dir) > 0.99999);
        assert!(luminance(turned.radiance(turned_dir)) > 100.0 * beside);
        let map = turned.bake(32);
        assert!(map.data.iter().all(|t| t.iter().all(|v| v.is_finite() && *v >= 0.0)));
    }

    /// Plan hdri-7 §5 (physical scale): a surface brightness as engine luminance on the stars' own anchor: the default
    /// glow's zenith is 21.89 mag/arcsec² (G0, 3.0e-8), 2.5 magnitudes are 10x, and one unit is about 6300 cd/m².
    #[test]
    fn surface_brightness_is_on_the_stars_anchor() {
        let g0 = luminance(vec3f(0.02, 0.03, 0.06)) * GLOW_SCALE;
        assert!((mag_arcsec2_to_radiance(21.89) / g0 - 1.0).abs() < 0.01, "{} vs {g0}", mag_arcsec2_to_radiance(21.89));
        assert!((mag_arcsec2_to_radiance(20.0) / mag_arcsec2_to_radiance(22.5) - 10.0).abs() < 1.0e-3);
        assert!((cd_m2_per_engine_unit() / 6303.0 - 1.0).abs() < 0.005, "{}", cd_m2_per_engine_unit());
    }

    /// A moonless night (the sun 30 degrees down at azimuth 200, 22 h, 45 N) with the Milky Way as `mw` sets it.
    fn milky_night(mw: MilkyWayParams) -> NightSky {
        night_at(&NightParams { moon: false, milky_way: Some(mw), ..Default::default() }, -30.0)
    }

    /// Star space at galactic longitude `l` and latitude `b` (degrees), by the sky's own galactic axes.
    fn galactic(sky: &NightSky, l: f32, b: f32) -> Vec3f {
        let (l, b) = (l.to_radians(), b.to_radians());
        let [c, pole, l90] = sky.gal_axes;
        (c * (b.cos() * l.cos()) + l90 * (b.cos() * l.sin()) + pole * b.sin()).normalize()
    }

    /// The band's luminance at (l, b) over the dark sky's zenith glow (G0 at the same lift), extinction aside.
    fn band_in_g0(sky: &NightSky, l: f32, b: f32) -> f32 {
        // The glow's zenith above the air: the band is, too.
        let zenith = luminance(sky.glow(vec3f(0.0, 1.0, 0.0)) / sky.transmittance(1.0));
        luminance(sky.milky_way.as_ref().unwrap().at(galactic(sky, l, b), 0.0).0) / zenith
    }

    /// Plan hdri-7 §2, §5 (refs §5.2): at Strength 1 and Core 1, as the eye sees it (Realism 1; at 0 a long exposure
    /// shows it MW_PHOTO_GAIN times brighter, Task 3b), the band is the real sky's, in units of the dark sky's
    /// zenith (G0, 21.9 mag/arcsec²): the core region (|l| <= 30, |b| <= 10) 4.4 +- 1 with its dust; without dust the
    /// mid longitudes 1.5 to 2.5, the anticentre 0.7 to 1.5, 0.1 to 0.45 at 30 degrees out, at most 0.15 at the poles,
    /// never over about 9 (the star clouds are capped with the band: MW_PEAK_MU's range, 19.5 to 19.6, is 9.04 G0 at
    /// most); the Great Rift (b +1, l 10..60) lets 0.25 to 0.45 through; the core is warmer than the anticentre. With
    /// Task 3b's constants (fix round 1) it prints about: core region 3.59, mid 1.89, anticentre 1.07, 30 deg 0.20,
    /// poles 0.02, peak 8.50; rift 0.41.
    #[test]
    fn the_milky_way_is_the_real_skys() {
        let clean = milky_night_at(MilkyWayParams { dust: 0.0, ..MilkyWayParams::default() }, 1.0);
        let mean = |sky: &NightSky, ls: std::ops::RangeInclusive<i32>, bs: &[f32]| {
            let (mut sum, mut n) = (0.0f32, 0.0f32);
            for l in ls {
                for &b in bs {
                    sum += band_in_g0(sky, l as f32, b);
                    n += 1.0;
                }
            }
            sum / n
        };
        let mid = 0.5 * (mean(&clean, 80..=100, &[0.0]) + mean(&clean, 260..=280, &[0.0]));
        let anti = mean(&clean, 170..=190, &[0.0]);
        let thirty = mean(&clean, -20..=20, &[30.0, -30.0]);
        let poles = band_in_g0(&clean, 0.0, 90.0).max(band_in_g0(&clean, 0.0, -90.0));
        let peak = (-30..=30).flat_map(|l| (-10..=10).map(move |b| (l, b))).map(|(l, b)| band_in_g0(&clean, l as f32, b as f32)).fold(0.0, f32::max);
        let dusty = milky_night_at(MilkyWayParams::default(), 1.0);
        let bs: Vec<f32> = (-10..=10).map(|b| b as f32).collect();
        let core = mean(&dusty, -30..=30, &bs);
        let rift = (10..=60).map(|l| dusty.milky_way.as_ref().unwrap().at(galactic(&dusty, l as f32, 1.0), 0.0).1).sum::<f32>() / 51.0;
        println!("G0 units: core region {core:.2}, mid {mid:.2}, anticentre {anti:.2}, 30 deg {thirty:.2}, poles {poles:.3}, peak {peak:.2}; rift transmittance {rift:.2}");
        assert!((core - 4.4).abs() <= 1.0, "the core region {core}");
        assert!((1.5..=2.5).contains(&mid), "mid longitudes {mid}");
        assert!((0.7..=1.5).contains(&anti), "the anticentre {anti}");
        assert!((0.1..=0.45).contains(&thirty), "30 degrees out {thirty}");
        assert!(poles <= 0.15, "the poles {poles}");
        assert!(peak <= 9.04 * 1.001, "the brightest patch {peak}");
        assert!((0.25..=0.45).contains(&rift), "the rift lets {rift} through");
        let red_over_blue = |l: f32| {
            let c = clean.milky_way.as_ref().unwrap().at(galactic(&clean, l, 0.0), 0.0).0;
            c.x / c.z
        };
        assert!(red_over_blue(0.0) > red_over_blue(180.0), "warmer at the core");
    }

    /// The band's ridge is the galactic equator: round the whole band its light at b 0 is well over its light 6 degrees
    /// either side.
    #[test]
    fn the_band_lies_along_the_galactic_equator() {
        let sky = milky_night(MilkyWayParams { dust: 0.0, ..MilkyWayParams::default() });
        let around = |b: f32| (0..72).map(|i| band_in_g0(&sky, i as f32 * 5.0, b)).sum::<f32>();
        let (on, above, below) = (around(0.0), around(6.0), around(-6.0));
        assert!(on > 1.4 * above && on > 1.4 * below, "{on} against {above} and {below}");
    }

    /// Plan hdri-7 D3: Turn and Tilt turn the whole night sphere. The band lives in star space, so its axes there are the
    /// star sphere's whatever Turn and Tilt say; in the map's frame the galactic centre the feature reports and a star both
    /// move, by the same turn: the angle between them is the unturned one. (The stars' thickening along the band is the
    /// star field's own boost in star space, pinned by `more_stars_along_the_milky_way`; it turns with the rows.)
    #[test]
    fn turn_and_tilt_turn_the_stars_and_the_band_as_one() {
        let at = |turn: f32, tilt: f32| milky_night(MilkyWayParams { turn_deg: turn, tilt_deg: tilt, ..MilkyWayParams::default() });
        let base = at(0.0, 0.0);
        let star = all_cells().filter_map(|c| base.star_in_cell(c)).next().expect("a star").dir;
        let base_centre = base.features().galactic_centre.expect("the band draws");
        let base_star = base.to_world(star);
        for (turn, tilt) in [(116.0, 0.0), (40.0, 25.0), (300.0, -60.0)] {
            let sky = at(turn, tilt);
            assert_eq!(sky.gal_axes, base.gal_axes, "turn {turn}, tilt {tilt}: the band moved in star space");
            let (centre, seen) = (sky.features().galactic_centre.expect("the band draws"), sky.to_world(star));
            assert!((centre - sky.to_world(sky.gal_axes[0])).length() < 1.0e-6, "turn {turn}, tilt {tilt}: the feature is the turned centre");
            assert!(seen.dot(base_star) < 0.9999, "turn {turn}, tilt {tilt}: the star stayed");
            assert!(centre.dot(base_centre) < 0.9999, "turn {turn}, tilt {tilt}: the band's centre stayed");
            assert!((seen.dot(centre) - base_star.dot(base_centre)).abs() < 1.0e-5, "turn {turn}, tilt {tilt}: the star and the band part");
        }
        let plain = night_at(&NightParams { moon: false, ..Default::default() }, -30.0);
        assert_eq!(base.rows, plain.rows, "Turn 0 and Tilt 0 are the plain rows, bit for bit");
    }

    /// Plan hdri-7 §2: the band shows only in astronomical twilight and darker: none with the sun 12 degrees down (the
    /// stars already full), some at 15, all of it from 18; none by day.
    #[test]
    fn the_milky_way_waits_for_astronomical_twilight() {
        assert_eq!(ASTRO_FADE_DEG, (12.0, 18.0));
        let band = |el: f32| {
            let sky = night_at(&NightParams { moon: false, milky_way: Some(MilkyWayParams::default()), ..Default::default() }, el);
            luminance(sky.milky_way.as_ref().unwrap().at(galactic(&sky, 40.0, 3.0), 0.0).0)
        };
        assert_eq!(band(10.0), 0.0);
        assert_eq!(band(-12.0), 0.0);
        assert!(band(-15.0) > 0.0 && band(-15.0) < band(-18.0));
        assert!((band(-18.0) - band(-40.0)).abs() <= 1.0e-6 * band(-40.0), "full from -18");
    }

    /// Plan hdri-7 §2: the moon washes the band out as a real sky does, through the light it puts in the air (no factor of
    /// its own): a full moon takes the band's contrast over the sky down more than five times, and more near the moon (its
    /// contrast there keeps a smaller share of the moonless one than far from it: the two points' band differs, so each
    /// is measured against its own moonless contrast); and in proportion to the moon's brightness: the sky the moon adds
    /// (1 / contrast less the moonless one) is three times as large at Moon brightness 1.5 as at 0.5 (the moon's sky light
    /// is linear in it; the night's lift cancels in a contrast).
    #[test]
    fn the_moon_washes_the_milky_way_out() {
        let mw = MilkyWayParams { dust: 0.0, ..MilkyWayParams::default() };
        let dark = milky_night(mw.clone());
        // band points well up in this sky, the moon 8 degrees above the first
        let up: Vec<Vec3f> = (0..36).map(|i| dark.to_world(galactic(&dark, i as f32 * 10.0, 3.0))).filter(|w| w.y > 0.3).collect();
        let (near, far) = (up[0], *up.iter().min_by(|a, b| a.dot(up[0]).total_cmp(&b.dot(up[0]))).unwrap());
        let (az, el) = crate::az_el_from_dir(near);
        let p = NightParams { moon: true, moon_azimuth_deg: az, moon_elevation_deg: (el + 8.0).min(85.0), milky_way: Some(mw), ..Default::default() };
        let lit_at = |brightness: f32| NightSky::new(&NightParams { moon_brightness: brightness, ..p.clone() }, 7, dir_from_az_el(az + 180.0, -30.0), 22.0, 45.0);
        let lit = NightSky::new(&p, 7, dir_from_az_el(az + 180.0, -30.0), 22.0, 45.0);
        let contrast = |sky: &NightSky, w: Vec3f| luminance(sky.milky_way.as_ref().unwrap().at(sky.to_star(w), 0.0).0) / luminance(sky.glow(w));
        let (c_dark, c_lit) = (contrast(&dark, near), contrast(&lit, near));
        let (c_far_dark, c_far) = (contrast(&dark, far), contrast(&lit, far));
        println!("contrast near the moon: moonless {c_dark:.3}, full moon {c_lit:.4}; far from it: moonless {c_far_dark:.3}, full moon {c_far:.4}");
        assert!(c_dark > 5.0 * c_lit, "the moon takes {c_dark} only to {c_lit}");
        assert!(c_lit / c_dark < c_far / c_far_dark, "more near the moon: x{} of the moonless contrast, against x{} far from it", c_lit / c_dark, c_far / c_far_dark);
        let (c_half, c_bright) = (contrast(&lit_at(0.5), near), contrast(&lit_at(1.5), near));
        let share = (1.0 / c_bright - 1.0 / c_dark) / (1.0 / c_half - 1.0 / c_dark);
        println!("contrast near the moon at Moon brightness 0.5 {c_half:.4}, 1.5 {c_bright:.4}: the moon's sky x{share:.3}");
        assert!(c_bright < c_half && c_half < c_dark, "a brighter moon washes it out more: {c_dark}, {c_half}, {c_bright}");
        assert!((share - 3.0).abs() < 0.03, "in proportion to the moon's brightness: x{share}, not x3");
    }

    /// The Milky Way's dust dims the stars behind it, and only while the band draws; off, `deep_sky` is `stars` bit for bit.
    /// A star dims by the dust along its lookup at full detail, alike at every width.
    #[test]
    fn the_dust_dims_the_stars_behind_it() {
        let off = night_at(&NightParams { moon: false, ..Default::default() }, -30.0);
        let clear = milky_night(MilkyWayParams { turn_deg: 0.0, strength: 0.0, dust: 0.0, ..MilkyWayParams::default() });
        let dusty = milky_night(MilkyWayParams { turn_deg: 0.0, strength: 0.0, dust: 2.0, ..MilkyWayParams::default() });
        let (mut dimmed, mut seen) = (0, 0);
        for c in all_cells() {
            let Some(star) = off.star_in_cell(c) else { continue };
            let w = off.to_world(star.dir);
            if !(w.y > 0.2) {
                continue;
            }
            assert_eq!(off.deep_sky(w, 0.0), off.stars(w), "no band: deep_sky is stars");
            assert_eq!(clear.deep_sky(w, 0.0), off.stars(w), "no dust, no band light, the same rows: the same stars");
            let t = dusty.milky_way.as_ref().unwrap().at(star.dir, 0.0).1;
            // a star is a point: a held bake's texel (512 wide) dims it as an exact lookup does
            assert_eq!(dusty.deep_sky(w, std::f32::consts::TAU / 512.0), dusty.deep_sky(w, 0.0), "a star dims alike at every width");
            if t < 0.6 {
                seen += 1;
                if luminance(dusty.deep_sky(w, 0.0)) < 0.7 * luminance(off.stars(w)) {
                    dimmed += 1;
                }
            }
        }
        assert!(seen > 5 && dimmed == seen, "{dimmed} of {seen} stars behind the dust dimmed");
    }

    /// A moonless night with the Milky Way as `mw` sets it, the deep sky at `realism` (the nebulas' block, off: it sets
    /// the look and draws nothing).
    fn milky_night_at(mw: MilkyWayParams, realism: f32) -> NightSky {
        night_at(&NightParams { moon: false, milky_way: Some(mw), nebulas: Some(NebulaParams { on: false, realism, ..NebulaParams::default() }), ..Default::default() }, -30.0)
    }

    /// Two unit vectors across `w`.
    fn across(w: Vec3f) -> (Vec3f, Vec3f) {
        let up = if w.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let t1 = Vec3f::cross(up, w).normalize();
        (t1, Vec3f::cross(w, t1))
    }

    /// `n` directions `radius` (radians) round `w`.
    fn ring(w: Vec3f, radius: f32, n: usize) -> Vec<Vec3f> {
        let (t1, t2) = across(w);
        (0..n).map(|i| {
            let a = i as f32 * std::f32::consts::TAU / n as f32;
            (w * radius.cos() + (t1 * a.cos() + t2 * a.sin()) * radius.sin()).normalize()
        }).collect()
    }

    /// Task 3b: the core is the band's brightest part. At Turn 116 (the galactic centre about 16 degrees up in the south)
    /// the band as the map shows it (its extinction in, the stars off), each point read as its mean over a 3-degree disc,
    /// is brightest near the centre: the brightest point within 6 degrees of it beats every point of the band (|b| up to
    /// 10 degrees, above the horizon) 60 degrees or more from it by 15 % at least.
    #[test]
    fn the_core_is_the_bands_brightest_part() {
        let sky = night_at(&NightParams { moon: false, star_brightness: 0.0, milky_way: Some(MilkyWayParams::default()), ..Default::default() }, -30.0);
        let centre = sky.features().galactic_centre.expect("the band draws");
        assert!(centre.y > 0.15, "the premise: the centre is up ({centre:?})");
        let texel = std::f32::consts::TAU / 1024.0;
        let disc = |w: Vec3f| {
            let mut looks = vec![w];
            looks.extend(ring(w, 1.5f32.to_radians(), 8));
            looks.extend(ring(w, 3.0f32.to_radians(), 16));
            looks.iter().map(|d| luminance(sky.deep_sky(*d, texel))).sum::<f32>() / looks.len() as f32
        };
        let (mut near, mut far, mut far_at) = (0.0f32, 0.0f32, (0, 0));
        for l in -4..=4 {
            for b in -4..=4 {
                near = near.max(disc(sky.to_world(galactic(&sky, 1.5 * l as f32, 1.5 * b as f32))));
            }
        }
        for l in (0..360).step_by(2) {
            for b in (-10..=10).step_by(2) {
                let s = galactic(&sky, l as f32, b as f32);
                let w = sky.to_world(s);
                if s.dot(sky.gal_axes[0]) <= 0.5 && w.y > 0.05 {
                    let v = disc(w);
                    if v > far {
                        (far, far_at) = (v, (l, b));
                    }
                }
            }
        }
        println!("the band near the galactic centre {near:.3e}, 60 degrees or more from it at most {far:.3e} (l {}, b {}): x{:.2}", far_at.0, far_at.1, near / far);
        assert!(far > 0.0, "the premise: the band shows far from the centre");
        assert!(near > 1.15 * far, "the core {near} against {far} at l {}, b {}", far_at.0, far_at.1);
    }

    /// Task 3b: at Realism 0 (as photographed) the band runs from warm to cool: its core region (|l| and |b| up to 10
    /// and 5 degrees) is redder (R/B) than the band 90 degrees along it, either way, by a third at least; at Realism 1
    /// (as the eye sees it) the band is near grey wherever it shows (saturation at most 0.1).
    #[test]
    fn the_bands_colour_runs_from_warm_to_cool() {
        let saturation = |c: Vec3f| {
            let (hi, lo) = (c.x.max(c.y).max(c.z), c.x.min(c.y).min(c.z));
            if hi > 0.0 { (hi - lo) / hi } else { 0.0 }
        };
        let mean = |sky: &NightSky, ls: std::ops::RangeInclusive<i32>| {
            let mut sum = Vec3f::default();
            for l in ls {
                for b in -5..=5 {
                    sum += sky.milky_way.as_ref().unwrap().at(galactic(sky, l as f32, b as f32), 0.0).0;
                }
            }
            sum
        };
        let art = milky_night_at(MilkyWayParams::default(), 0.0);
        let red_over_blue = |c: Vec3f| c.x / c.z;
        let core = red_over_blue(mean(&art, -10..=10));
        for arm in [80..=100, 260..=280] {
            let along = red_over_blue(mean(&art, arm.clone()));
            println!("Realism 0: R/B in the core region {core:.3}, at l {arm:?} {along:.3}");
            assert!(core > 1.33 * along, "the core's R/B {core} against {along} at l {arm:?}");
        }
        let eye = milky_night_at(MilkyWayParams::default(), 1.0);
        let mut most = 0.0f32;
        for l in (0..360).step_by(5) {
            for b in (-10..=10).step_by(5) {
                let c = eye.milky_way.as_ref().unwrap().at(galactic(&eye, l as f32, b as f32), 0.0).0;
                most = most.max(saturation(c));
                assert!(saturation(c) <= 0.1, "Realism 1 shows {c:?} at l {l}, b {b}");
            }
        }
        println!("Realism 1: the band's saturation at most {most:.3}");
    }

    /// Task 3b: the dust has structure at many scales. Over the plane near the core (lines along l from -30 to 30 degrees
    /// at b -4 to 4, and across b from -12 to 12 at l -20 to 20), its darkness (1 - transmittance, at texel 0, Dust 1)
    /// has power at 0.5, 2 and 8 degrees: the RMS of a box of each width less a box of twice it, each over a floor.
    #[test]
    fn the_dust_has_structure_at_many_scales() {
        let sky = milky_night(MilkyWayParams::default());
        let m = sky.milky_way.as_ref().unwrap();
        let step = 0.05f32;
        let mut lines: Vec<Vec<f32>> = Vec::new();
        for b in [-4.0f32, -2.0, 0.0, 2.0, 4.0] {
            lines.push((0..=1200).map(|i| 1.0 - m.transmittance(galactic(&sky, -30.0 + step * i as f32, b), 0.0)).collect());
        }
        for l in [-20.0f32, -10.0, 0.0, 10.0, 20.0] {
            lines.push((0..=480).map(|i| 1.0 - m.transmittance(galactic(&sky, l, -12.0 + step * i as f32), 0.0)).collect());
        }
        let boxed = |v: &[f32], i: usize, half: usize| v[i - half..=i + half].iter().sum::<f32>() / (2 * half + 1) as f32;
        for (width, floor) in [(0.5f32, 0.01f32), (2.0, 0.02), (8.0, 0.03)] {
            let (half, wide) = ((0.5 * width / step).round() as usize, (width / step).round() as usize);
            let (mut sum, mut n) = (0.0f32, 0usize);
            for line in &lines {
                for i in wide..line.len() - wide {
                    let d = boxed(line, i, half) - boxed(line, i, wide);
                    sum += d * d;
                    n += 1;
                }
            }
            let rms = (sum / n as f32).sqrt();
            println!("the dust's darkness at {width} degrees: RMS {rms:.4} (floor {floor})");
            assert!(rms > floor, "no dark features {width} degrees wide: RMS {rms}");
        }
    }

    /// Task 3b: the two Magellanic Clouds sit south of the plane, at l 280.5, b -32.9 and l 302.8, b -44.3: the band's
    /// light at each is over three times its mean on a ring round it (12 and 8 degrees out). They turn with the stars:
    /// Turn and Tilt move a cloud and a star as one, and with the Large one turned up, the map shows it over the sky
    /// round it.
    #[test]
    fn the_magellanic_clouds_sit_south_of_the_plane() {
        let sky = milky_night(MilkyWayParams::default());
        let m = sky.milky_way.as_ref().unwrap();
        let band = |s: Vec3f| luminance(m.at(s, 0.0).0);
        for (l, b, out) in [(280.5f32, -32.9f32, 12.0f32), (302.8, -44.3, 8.0)] {
            let s = galactic(&sky, l, b);
            let round = ring(s, out.to_radians(), 24).iter().map(|d| band(*d)).sum::<f32>() / 24.0;
            println!("the band at l {l}, b {b}: {:.3e} against {round:.3e} {out} degrees round it", band(s));
            assert!(band(s) > 3.0 * round, "l {l}, b {b}: {} against {round}", band(s));
        }
        let at = |turn: f32, tilt: f32| milky_night(MilkyWayParams { turn_deg: turn, tilt_deg: tilt, ..MilkyWayParams::default() });
        let base = at(0.0, 0.0);
        let star = all_cells().filter_map(|c| base.star_in_cell(c)).next().expect("a star").dir;
        let lmc = galactic(&base, 280.5, -32.9);
        let mut shown = false;
        for turn in (0..360).step_by(20) {
            let sky = at(turn as f32, -60.0);
            let w = sky.to_world(lmc);
            assert!((sky.to_world(star).dot(w) - base.to_world(star).dot(base.to_world(lmc))).abs() < 1.0e-5, "turn {turn}: the cloud and the star part");
            if w.y > 0.5 && !shown {
                shown = true;
                let texel = std::f32::consts::TAU / 1024.0;
                let dark = night_at(&NightParams { moon: false, star_brightness: 0.0, milky_way: Some(MilkyWayParams { turn_deg: turn as f32, tilt_deg: -60.0, ..MilkyWayParams::default() }), ..Default::default() }, -30.0);
                let round = ring(w, 12.0f32.to_radians(), 24).iter().map(|d| luminance(dark.deep_sky(*d, texel))).sum::<f32>() / 24.0;
                let here = luminance(dark.deep_sky(w, texel));
                println!("turn {turn}, tilt -60: the Large Magellanic Cloud {:.0} degrees up, {here:.3e} against {round:.3e} round it", w.y.asin().to_degrees());
                assert!(here > 2.0 * round, "turned up, the cloud shows {here} against {round}");
            }
        }
        assert!(shown, "the premise: a turn shows the Large Magellanic Cloud well up");
    }

    /// Plan hdri-7 §3: the nebulas fade with daylight as the Milky Way does: none with the sun 12 degrees down, some at
    /// 15, all of them from 18.
    #[test]
    fn the_nebulas_wait_for_astronomical_twilight() {
        let gas = |el: f32| {
            let sky = night_at(&NightParams { moon: false, nebulas: Some(NebulaParams { amount: 1.0, ..NebulaParams::default() }), ..Default::default() }, el);
            let n = sky.nebulas.as_ref().unwrap();
            n.centres().iter().map(|(c, _)| luminance(n.at(*c, 0.0).0)).sum::<f32>()
        };
        assert_eq!(gas(-12.0), 0.0);
        assert!(gas(-15.0) > 0.0 && gas(-15.0) < gas(-18.0));
        assert!((gas(-18.0) - gas(-40.0)).abs() <= 1.0e-5 * gas(-40.0), "full from -18");
    }

    /// Plan hdri-7 §3 ("dark dust in front"): a dark cloud's dust dims what lies behind it, the band and the stars, by its
    /// own transmittance. At the centre of a dark cloud well up that no other cloud reaches, with the Milky Way on,
    /// `deep_sky` is what it is without the nebulas times the cloud's `through` (`Nebulas::at`'s second value), and less.
    #[test]
    fn the_nebulas_dust_dims_what_lies_behind() {
        let mw = MilkyWayParams::default();
        let off = night_at(&NightParams { moon: false, milky_way: Some(mw.clone()), ..Default::default() }, -30.0);
        for seed in 1..=64u32 {
            let neb = NebulaParams { amount: 1.0, seed, ..NebulaParams::default() };
            let on = night_at(&NightParams { moon: false, milky_way: Some(mw.clone()), nebulas: Some(neb), ..Default::default() }, -30.0);
            let n = on.nebulas.as_ref().unwrap();
            let clouds = n.centres();
            let alone = |i: usize| clouds.iter().enumerate().all(|(j, (c, r))| j == i || c.dot(clouds[i].0) < (1.05 * (r + clouds[i].1)).min(3.1).cos());
            let dark = (0..clouds.len()).find(|&i| {
                let (gas, through) = n.at(clouds[i].0, 0.0);
                gas == Vec3f::default() && through < 0.8 && on.to_world(clouds[i].0).y > 0.2 && alone(i)
            });
            let Some(i) = dark else { continue };
            let w = on.to_world(clouds[i].0);
            let through = n.at(on.to_star(w), 0.0).1;
            let (dimmed, clear) = (on.deep_sky(w, 0.0), off.deep_sky(w, 0.0));
            println!("seed {seed}: a dark cloud lets {through:.3} through: {} against {}", luminance(dimmed), luminance(clear));
            assert!(luminance(clear) > 0.0, "the premise: the band and the stars behind it");
            assert!((dimmed - clear * through).length() <= 1.0e-4 * clear.length(), "{dimmed:?} against {clear:?} x {through}");
            assert!(luminance(dimmed) < luminance(clear));
            assert!((on.star_transmittance(w) - off.star_transmittance(w) * through).abs() <= 1.0e-6, "the stars dim by both dusts: {} against {} x {through}", on.star_transmittance(w), off.star_transmittance(w));
            return;
        }
        panic!("the premise: a dark cloud well up, alone, among 64 seeds");
    }

    /// Plan hdri-7 §3 ("they fade with ... the moon like the Milky Way"): through the light the moon puts in the air, a
    /// full moon 8 degrees above a glowing cloud takes its contrast over the sky down more than five times, and more near
    /// the moon than far from it (the Milky Way's test, `the_moon_washes_the_milky_way_out`, on two nebulas): the far cloud
    /// stands more than 60 degrees off and at least as high, so its moonless glow is no brighter, and a moon that lit the
    /// sky evenly would wash it out at least as much as the near one.
    #[test]
    fn the_moon_washes_the_nebulas_out() {
        for seed in 1..=32u32 {
            let neb = NebulaParams { amount: 1.0, seed, ..NebulaParams::default() };
            let dark = night_at(&NightParams { moon: false, nebulas: Some(neb.clone()), ..Default::default() }, -30.0);
            let n = dark.nebulas.as_ref().unwrap();
            let glowing: Vec<Vec3f> = n.centres().into_iter().map(|(c, _)| dark.to_world(c)).filter(|w| luminance(n.at(dark.to_star(*w), 0.0).0) > 0.0 && w.y > 0.3).collect();
            let pair = glowing.iter().filter(|w| w.y < 0.8).find_map(|&near| {
                let far = glowing.iter().filter(|f| f.y >= near.y && f.dot(near) < 0.5).min_by(|a, b| a.dot(near).total_cmp(&b.dot(near)))?;
                Some((near, *far))
            });
            let Some((near, far)) = pair else { continue };
            let (az, el) = crate::az_el_from_dir(near);
            let p = NightParams { moon: true, moon_azimuth_deg: az, moon_elevation_deg: (el + 8.0).min(85.0), nebulas: Some(neb), ..Default::default() };
            let lit = NightSky::new(&p, 7, dir_from_az_el(az + 180.0, -30.0), 22.0, 45.0);
            let contrast = |sky: &NightSky, w: Vec3f| luminance(sky.nebulas.as_ref().unwrap().at(sky.to_star(w), 0.0).0) / luminance(sky.glow(w));
            let (c_dark, c_lit) = (contrast(&dark, near), contrast(&lit, near));
            let (c_far_dark, c_far) = (contrast(&dark, far), contrast(&lit, far));
            println!(
                "seed {seed}: a nebula's contrast near the moon: moonless {c_dark:.3}, full moon {c_lit:.4}; {:.0} degrees off: moonless {c_far_dark:.3}, full moon {c_far:.4}",
                far.dot(near).clamp(-1.0, 1.0).acos().to_degrees()
            );
            assert!(c_dark > 5.0 * c_lit, "the moon takes {c_dark} only to {c_lit}");
            assert!(c_lit / c_dark < c_far / c_far_dark, "more near the moon: x{} of the moonless contrast, against x{} far from it", c_lit / c_dark, c_far / c_far_dark);
            return;
        }
        panic!("the premise: a glowing cloud well up, and a second one far off and as high, among 32 seeds");
    }

    /// Plan hdri-7 §4: the aurora fades with the night as the stars do (night factor x lift): none by day or at
    /// sunset, at -6 degrees (32 x 0.5) / 1024 of its night strength.
    #[test]
    fn the_aurora_follows_the_night_factor() {
        let p = NightParams { moon: false, aurora: Some(AuroraParams::default()), ..Default::default() };
        assert!(!night_at(&p, 5.0).has_aurora() && !night_at(&p, 0.0).has_aurora());
        let d = dir_from_az_el(0.0, 18.0);
        let (dusk, night) = (luminance(night_at(&p, -6.0).aurora(d, 0.0)), luminance(night_at(&p, -20.0).aurora(d, 0.0)));
        assert!(night > 0.0, "the premise: the arc shows 18 degrees up in the north");
        assert!((dusk / night - 16.0 / 1024.0).abs() < 1.0e-4, "{dusk} / {night}");
        assert_eq!(night_at(&p, -20.0).aurora(dir_from_az_el(0.0, -5.0), 0.0), Vec3f::default(), "none below the horizon");
    }

    /// Plan hdri-7 D9: the aurora lights the scene: the night's ground and ambient gain its light, green; a great storm
    /// (IBC IV, Strength 20) over about a steradian puts 0.03 to 0.3 of a full moon's light on the ground (refs §5.1;
    /// the sheet's face-on body is 0.3 of its brightest lines of sight, EDGE_MAX).
    #[test]
    fn the_aurora_lights_the_ground_green() {
        let dark = night_at(&NightParams { moon: false, ..Default::default() }, -30.0);
        let lit = night_at(&NightParams { moon: false, aurora: Some(AuroraParams::default()), ..Default::default() }, -30.0);
        let gain = lit.ground_irradiance - dark.ground_irradiance;
        assert!(gain.y > gain.x && gain.y > gain.z && gain.y > 0.0, "{gain:?}");
        assert!(luminance(lit.ambient) > luminance(dark.ambient));
        let storm = AuroraParams { strength: 20.0, width_deg: 180.0, height_deg: 30.0, ..AuroraParams::default() };
        let great = night_at(&NightParams { moon: false, aurora: Some(storm), ..Default::default() }, -30.0);
        let moon = NightSky::new(&NightParams { moon_elevation_deg: 45.0, moon_azimuth_deg: 135.0, ..Default::default() }, 7, dir_from_az_el(315.0, -30.0), 22.0, 45.0);
        let ratio = luminance(great.ground_irradiance - dark.ground_irradiance) / luminance(moon.moon_ground);
        println!("a Strength 20 storm puts {ratio:.3} of a full moon's light on the ground");
        assert!((0.03..=0.3).contains(&ratio), "{ratio}");
    }

    /// Plan hdri-7 §4: the moon does not hide the aurora but lowers its contrast: under a full moon (the moonlit
    /// preset's 1.5) its brightest point still adds over 3 % to the sky there, and less than on a moonless night.
    #[test]
    fn the_moon_lowers_the_auroras_contrast_but_does_not_hide_it() {
        let p = |moon: bool| NightParams { moon, moon_elevation_deg: 30.0, moon_azimuth_deg: 105.0, moon_brightness: 1.5, glow_strength: 0.8, aurora: Some(AuroraParams::default()), ..Default::default() };
        let contrast = |sky: &NightSky| {
            let mut most = 0.0f32;
            for beta in -45..=45 {
                for e in 4..80 {
                    let d = dir_from_az_el(beta as f32, e as f32 * 0.5);
                    most = most.max(luminance(sky.aurora(d, 0.0)) / luminance(sky.glow(d)));
                }
            }
            most
        };
        let sun = dir_from_az_el(285.0, -30.0);
        let (lit, dark) = (contrast(&NightSky::new(&p(true), 7, sun, 19.0, 45.0)), contrast(&NightSky::new(&p(false), 7, sun, 19.0, 45.0)));
        println!("the aurora's best contrast: {dark:.2} moonless, {lit:.3} under the moon");
        assert!(lit > 0.03 && lit < dark, "{lit} under the moon, {dark} without");
    }
}
