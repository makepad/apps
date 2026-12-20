//! Clear-sky atmosphere for the HDRI generator.
//!
//! Scattering by air (molecular Rayleigh) and haze (Mie, two Cornette-Shanks
//! lobes; a low layer the Haze control sets and the stratosphere's thin one),
//! with ozone absorption, on a spherical Earth, in eight spectral bands taken
//! to linear Rec.709 at the end. Radiative transfer, spherical-shell geometry,
//! optical-depth integration, solar-disc limb penumbra, and isotropic multiple
//! scattering live in `crate::atmosphere_transport` and `crate::spectral_core`:
//! first-principles dry-air Rayleigh dispersion (Peck & Reeder 1972 + Bates
//! 1984 / Bodhaine et al. 1999 King depolarization factor), Planck blackbody
//! solar irradiance, analytic three-Gaussian Chappuis ozone absorption,
//! CIE 1931 2° 5 nm color-matching functions (`crate::spectrum::CMF_1931`),
//! cancellation-free spherical-shell ray geometry, composite 2-point
//! Gauss-Legendre optical depth integration, exact homogeneous
//! step-transmittance weighting `(1 - exp(-tau)) / tau`, and a Neumann-series
//! multiple-scattering solver with adaptive twilight Fibonacci quadrature and
//! Fritsch-Butland monotone cubic log-space interpolation.
//!
//! ## Calibration
//!
//! The haze (its depth, phase and colour) is fitted against real clear-sky
//! HDRIs at sun heights from 1 to 85 deg, compared at the same sun height:
//! the sky's radiance on rings from the zenith down to 3 deg and against the
//! angle from the sun, its colour, and the sky's light on level ground
//! against the sun's. A clear noon's sky puts about 0.13 of the sun's light
//! on level ground (real ones 0.10-0.15), the glow round the sun falls as
//! real ones do, a sunset's zenith stays blue, and the stratosphere's haze
//! keeps the glow over the sunrise point bright in civil twilight.
//!
//! The blue hour (the city night lane's N3, 2026-11-19), judged against linear maps (Poly Haven's
//! rosendal_park_sunset, qwantani_dusk_1 and _2) and not a processed photograph: with the sun about 6 deg down the
//! hue away from the sun matches them, and the zenith is about 20 % short of their green (its g/r 1.37 against
//! 1.67), the deficit left as it is.
//!
//! A clear sky mirrors about the sun's vertical plane, so everything that
//! depends on the view is computed once into a sky-view table indexed by the
//! view elevation and the azimuth away from the sun. The table keeps the air's,
//! the low haze's, the stratosphere's and the multiple scattering apart and
//! without the phase, which is the same all along a view ray; `sky()` reads the
//! four planes bilinearly and applies the exact phase for its own direction (the
//! low haze takes its kind's, the stratosphere's haze always the continental
//! one), so the haze's narrow peak round the sun stays sharp however coarse the
//! table.
//!
//! Units: lengths in metres, tabulated in f64 so planet-sized numbers keep
//! their precision; radiance in the scene units fixed by `SUN_IRRADIANCE`.
//! Directions are in the map's own frame (before the map rotation): y up,
//! x east, -z north, the frame `ibl::dir_to_equirect_uv` maps.
//!
//! ## Radiance scale
//!
//! Everything is linear Rec.709 radiance in the units `SUN_IRRADIANCE` sets.
//! With 20.0 per channel at the top of the atmosphere, a high sun delivers a
//! ground irradiance of about 16.5 in luminance ((17.4, 16.5, 14.4) rgb), so
//! a white wall facing it reads E / pi = 5.3 plus a few tenths from the sky,
//! level ground gets 2.2 from the sky on top of the sun's 16.5, a clear zenith
//! 30 deg from the sun sits at about half a unit and the 0.53 deg disc at
//! about 3e5.
//! Against the engine, per the spec's Conventions:
//!
//! - `ibl::EnvPreset` (render_material/src/ibl.rs:285-381) paints surfaces at
//!   0.1-1, softboxes at 2-9 and `Sunset`'s 0.6 deg disc at 300, which carries
//!   only ~0.1 of irradiance: those are looks, not a photometric scale. The
//!   generator keeps the sun-to-sky ratio real (a thousand times the preset's
//!   disc) so `ibl::prefilter` and `ibl::sh9` see a key light that agrees with
//!   `Env::sun`.
//! - The renderer's HDR lane (`SunLight::to_hdr`, sun.rs:103-117): the direct
//!   term is 0.72 x 3.0 = 2.16 and the shaders apply it as `color * N.L` with
//!   no 1/pi, so "a noon white wall sits near 2.0 before exposure"; the day
//!   fill is 0.28 x 0.8 = 0.22 per hemisphere; the analytic dome is drawn at
//!   its Preetham luminance x `HDR_SKY_GAIN` = 0.4 (renderer/frame.rs:9), and
//!   `SunLight::hdr_exposure` meters 0.75 over the rig's key, clamped to
//!   0.25..3.2.
//!
//! The generator's outdoor scale is therefore about 3x the engine's HDR lane
//! (a noon wall of 6 against 2). Nothing here rescales: `Ibl.intensity`
//! (0.35 reproduces the stock brightness) or phase 2's environment-metered
//! exposure absorbs the factor, and `tests::the_documented_scale_holds` pins
//! these numbers so this note cannot rot.

use makepad_draw::*;
use super::{dir_from_az_el, AtmosphereParams, EnvSun, SunDiscParams, SunMode, SunParams};
use crate::sky::{noaa_solar_position, SkyDate};

use crate::atmosphere_transport::{
    self, BandSpectrum, DensityModel, LimbPenumbraConfig, MultiOrderConfig, MultiOrderField,
    OpticalMedium, PhaseFreeSkyTable, ShellGeometry, SpeciesDensities, TransmittanceLut,
    TransmittanceLutConfig,
};
use crate::spectral_core::{
    self, aerosol_phase, band_ozone_cross_sections, band_rayleigh_extinction_sea_level,
    band_to_rec709_with_cmf_5nm, rayleigh_extinction_m_inv, BAND_CENTERS_NM, DOBSON_UNIT_M2,
    SPECTRAL_BANDS, STD_SEA_LEVEL_PRESSURE_PA, STD_SEA_LEVEL_TEMP_K,
};

/// The sky from a viewer at a height of its own (`AtmosphereParams::viewer_height_m`).
mod aerial;
pub use aerial::AirLight;

/// Top-of-atmosphere sun irradiance, in scene units per channel. The scale is
/// arbitrary but fixed (see the module header for how it compares with the
/// engine's presets and HDR lane): with it a clear high-sun zenith lands at a
/// luminance of about half a unit, and sun, sky, clouds and ground keep their
/// physical ratios to one another.
pub const SUN_IRRADIANCE: f32 = 20.0;

const PLANET_RADIUS: f64 = 6_360_000.0;
const TOP_RADIUS: f64 = 6_420_000.0;
/// Above the dense air (TOP_RADIUS, 60 km) the mesosphere goes on to 100 km. Its air is too thin to dim anything
/// (0.05 % of the air lies above 60 km), so the sun's light reaches it whole unless its ray dips back into the dense
/// air (`TransmittanceLut::eval_at`), but it still scatters: once the sun is about 7 degrees down, the air still
/// lit overhead and the nearest lit air toward the sun are up there, and their light, scattered once to the viewer
/// and again on its way down, keeps the sky glowing until the sun is 18 degrees down. Without it the sky went black
/// between 12 and 15 degrees down. The view march and the multiple scattering's rays cross it in MESOSPHERE_STEPS
/// steps after the dense air's.
const MESOSPHERE_RADIUS: f64 = 6_460_000.0;
const MESOSPHERE_STEPS: usize = 6;
/// The mesosphere's air is the real one (US Standard Atmosphere 1976: 2.53e-4 of the ground's density at 60 km,
/// 1.51e-5 at 80 km, 2.8e-6 at 90 km), not the dense air's exponential carried on, which the calibration holds below
/// 60 km and which is already twice the real density there and eight times it at 100 km.
const MESOSPHERE_DENSITY: f64 = 2.5e-4;
const MESOSPHERE_SCALE_HEIGHT: f64 = 7_000.0;
/// The viewer stands 200 m up, so a level view ray clears the ground.
const VIEWER_HEIGHT: f64 = 200.0;
const RAYLEIGH_SCALE_HEIGHT: f64 = 8_000.0;
const MIE_SCALE_HEIGHT: f64 = 1_200.0;
const SHELL: ShellGeometry = ShellGeometry {
    surface_radius_m: PLANET_RADIUS,
    dense_top_radius_m: TOP_RADIUS,
    outer_top_radius_m: MESOSPHERE_RADIUS,
};
/// The light is carried in BANDS spectral bands, 40 nm wide and centred on
/// BAND_NM, and taken to linear Rec.709 at the end (`Medium::rgb`). Three
/// channels at 680, 550 and 440 nm cannot hold a low sun: the red channel's
/// 680 nm crosses the air 2.6x more easily than the light a camera's red sees
/// (around 600 nm), and it misses ozone's Chappuis band, which peaks near
/// 600 nm and is what keeps a twilight zenith blue (Hulburt 1953).
pub(crate) const BANDS: usize = SPECTRAL_BANDS;
type Spectrum = BandSpectrum;
pub(crate) const BAND_NM: [f64; BANDS] = BAND_CENTERS_NM;
/// Haze 1, "a clear day": the aerosol's vertical optical depth at 550 nm.
/// Measured clear days sit at 0.05-0.15 (continental sites; a visibility of
/// 40-70 km). This one is fitted against real clear-sky HDRIs at sun heights
/// from 1 to 85 deg: the sky's light on level ground against the sun's, and
/// the glow round the sun. The scale height puts its sea-level extinction at
/// depth / MIE_SCALE_HEIGHT.
const AEROSOL_DEPTH: f64 = 0.07;
/// The aerosol's extinction falls with wavelength as lambda^-1.3 (the
/// Angstrom exponent of continental haze), so it is a little bluer than white.
const AEROSOL_ANGSTROM: f64 = 1.3;
/// Haze absorbs a little as well: it scatters 90 % of what it takes out.
const AEROSOL_ALBEDO: f64 = 0.9;
/// Haze scatters mostly forward, with a narrow peak round the sun (its
/// diffraction) over a broad lobe: the sum of two Cornette-Shanks phases,
/// the peak carrying MIE_PEAK_SHARE of the light. One lobe cannot do both:
/// a single g of 0.76 lit the sky 6-15 deg from the sun 1.4x too bright
/// against real HDRIs while it lit the first 5 deg too dim. Together their
/// mean cosine is 0.78, a continental haze's.
const MIE_G_BROAD: f64 = 0.65;
/// The stratosphere's own thin aerosol (the Junge layer, 15-25 km), there on
/// any day whatever the haze down low: a vertical optical depth of 0.008 at
/// 550 nm, a tent peaking at STRAT_PEAK_HEIGHT. Lit by a sun that has set for
/// the air below it, it scatters forward into the bright glow over the
/// sunrise or sunset point and the purple light of civil twilight. Its
/// sulphate droplets keep the continental haze's colour, absorption and phase
/// whatever the low haze's kind (`Aerosol`, which is the low haze's alone).
const STRAT_DEPTH: f64 = 0.008;
const STRAT_PEAK_HEIGHT: f64 = 20_000.0;
const STRAT_HALF_WIDTH: f64 = 7_000.0;
const MIE_G_PEAK: f64 = 0.95;
const MIE_PEAK_SHARE: f64 = 0.25;
/// The boundary layer (`AtmosphereParams::haze_top_m`): the haze mixed evenly from the ground up to the layer's
/// top (the mixing height) and, over the capping inversion, the free troposphere's thin haze: FREE_HAZE_SHARE of the
/// layer's density just over the top, falling with FREE_HAZE_SCALE_HEIGHT (lidar profiles over land: a tenth or less
/// over the inversion, a scale height of 2-3 km above it). The Haze control keeps its column (its optical depth), so a
/// low layer holds the same haze denser near the ground.
const FREE_HAZE_SHARE: f64 = 0.1;
const FREE_HAZE_SCALE_HEIGHT: f64 = 2_500.0;
/// The sun's angular radius (0.2666 deg, its mean): seen from a point of the air, the planet's limb hides its disc
/// gradually, so the Earth's shadow on the air has a penumbra (`TransmittanceLut::eval_at`). The drawn disc's size
/// is a look and leaves the shadow alone.
const SUN_ANGULAR_RADIUS: f64 = 0.004_653;
/// The disc's light across its face for the penumbra: a linear limb darkening with the visible band's mean
/// coefficient (Neckel & Labs 1994 average about 0.6 over 450-650 nm).
const PENUMBRA_LIMB: f64 = 0.6;
/// The penumbra's lookup averages the transmittance over the visible face (PENUMBRA_NODES rows) while the disc's
/// centre is within PENUMBRA_REACH radii of the limb, handing over to the centre's own from PENUMBRA_BLEND radii up: the
/// face's mean and the centre's differ there by under half a percent, and beyond it the lookup is the centre's as it
/// always was.
const PENUMBRA_NODES: usize = 8;
const PENUMBRA_BLEND: f64 = 2.0;
const PENUMBRA_REACH: f64 = 4.0;
/// Ozone only absorbs, in the Chappuis band (500-700 nm, peaking near 600 nm):
/// over the long grazing paths of twilight that is what keeps the zenith blue.
/// Its continuous analytic cross section lives in `spectral_core`; peak number
/// density in m^-3 spreads 300 Dobson units over the tent below.
const OZONE_PEAK_DENSITY: f64 = 300.0 * DOBSON_UNIT_M2 / 15_000.0;
/// Ozone density is a tent: 1 at 25 km, 0 at 10 km and at 40 km.
const OZONE_PEAK_HEIGHT: f64 = 25_000.0;
const OZONE_HALF_WIDTH: f64 = 15_000.0;

/// Sky-view table. Columns: azimuth away from the sun, 0..pi (the other half
/// of the sky is the mirror image). Rows: view elevation 0..90 deg on a
/// squared scale, so half of the rows sit in the lowest 22 deg, where the sky
/// changes fastest.
const LUT_WIDTH: usize = 128;
const LUT_HEIGHT: usize = 64;
/// Samples along each view ray, crowded toward the viewer.
const VIEW_STEPS: usize = 16;

/// Optical depth toward space, tabulated over height (squared scale) and the
/// angle above the ray that grazes the ground (squared again: the depth grows
/// steeply there). It replaces the light march at every view sample, which
/// keeps `Atmosphere::new` in the low milliseconds in release builds.
const DEPTH_HEIGHTS: usize = 64;
const DEPTH_ANGLES: usize = 64;
const DEPTH_STEPS: usize = 40;
/// Steps for the one-off exact queries (the sun's colour, `transmittance`).
const EXACT_STEPS: usize = 64;

/// Multiple scattering (`crate::atmosphere_transport::MultiOrderField`): at
/// every height and sun angle, the second order of scattering (plus what the
/// lit ground bounces up, seen in MS_DIRS directions) is summed to all orders
/// as an energy-conserving isotropic Neumann series with exact step-transmittance
/// weighting and monotone cubic log-space resampling across twilight.
const MS_HEIGHTS: usize = 12;
/// The table works out MS_ANGLES sun angles across +/- MS_ANGLE_REACH_DEG around the viewer's sun zenith angle.
/// The count is odd so that in twilight a worked-out column lies directly on the viewer's own sun angle. Below a
/// point's horizon the source falls about 3x per degree, so `MultiOrderField` resamples onto MS_READ_ANGLES columns
/// using Fritsch-Butland monotone cubic Hermite interpolation in log space, preserving exponential decay rates with
/// zero overshoot down through astronomical twilight.
const MS_ANGLES: usize = 11;
const MS_READ_ANGLES: usize = 91;
/// The source is interpolated over its logarithm with this floor (per unit of the sun's light above the air; the sky
/// 18 degrees into twilight is 1e-11 of it), so a column nothing lights reads as next to nothing.
const PSI_FLOOR: f64 = 1.0e-30;
const MS_DIRS: usize = 32;
const MS_STEPS: usize = 12;
const MS_ANGLE_REACH_DEG: f64 = 9.0;
/// A sun well below a point's horizon lights it only from a band of directions: low toward the sun, where air is still
/// lit far off, and up through the lit mesosphere. MS_DIRS directions cannot integrate that (against 2048 directions,
/// with the sun 15 degrees down they found a third of the light, at 18 none), so the table's columns whose sun is
/// MS_DEEP_FROM_DEG to MS_DEEP_TO_DEG below the point's horizon blend over to MS_DEEP_DIRS directions (on average
/// within 5 % of 2048 down to 15 degrees, 8 % at 18), and the columns above stay as they were. It costs only a sky
/// whose sun is under about 5 degrees (the table then spans a deep column).
const MS_DEEP_DIRS: usize = 256;
const MS_DEEP_FROM_DEG: f64 = 4.0;
const MS_DEEP_TO_DEG: f64 = 8.0;

/// Below the horizon the horizon haze fades into the lit ground over this band.
const GROUND_BLEND_DEG: f32 = 3.0;
/// The sun's limb darkening, Neckel & Labs 1994 (Solar Physics 153, 91), for 422-1100 nm: the radiance at mu (the
/// cosine of the angle between the sun's surface normal and the line of sight) against the centre's is
/// sum_i a_i mu^i, with a_i = A_i + B_i / lambda + C_i / lambda^5, lambda in micrometres; rows [A_i, B_i, C_i] for
/// i = 0..5. Each a_i sums to 1 at mu = 1 at every wavelength. The limb is darker and redder than the centre: at
/// r = 0.999 R it is 0.40, 0.33 and 0.22 of the centre at 650, 550 and 450 nm. The 400 nm band takes the formula
/// 22 nm past its end.
const LIMB_NL94: [[f64; 3]; DISC_LIMB_TERMS] = [
    [0.75267, -0.265577, 0.0],
    [0.93874, 0.265577, -0.004095],
    [-1.89287, 0.0, 0.012582],
    [2.42234, 0.0, -0.017117],
    [-1.71150, 0.0, 0.011977],
    [0.49062, 0.0, -0.003347],
];
/// The terms of the limb darkening's polynomial in mu (`SunDiscLook::limb`).
pub const DISC_LIMB_TERMS: usize = 6;
/// The disc's colour is kept at this many apparent elevations across it (`SunDiscLook::rows`).
pub const DISC_ROWS: usize = 8;
/// The air's refractivity n - 1 at the ground in the visible (15 C, 1013 hPa, 550 nm): with the air's scale height it
/// sets how a ray near the horizon bends (`refracted_transmittance`).
const REFRACTIVITY: f64 = 2.77e-4;

pub struct Atmosphere {
    sun_dir: Vec3f,
    /// Unit horizontal direction of the sun as (x, z); (1, 0) when the sun is
    /// at the zenith, where any reference azimuth will do.
    sun_horizontal: Vec2f,
    medium: Medium,
    /// The sky-view table without the phase (`SkyLut`).
    lut: SkyLut,
    /// The sine and cosine of the sun's elevation as it is seen (`apparent_elevation`), for the view-sun cosine a
    /// lookup applies the phase at: the glow centres on the drawn disc.
    sun_sin: f32,
    sun_cos: f32,
    /// Radiance of the lit ground (Lambertian, ground_color albedo).
    ground: Vec3f,
    /// The light on a level ground, the sky dome's and the sun's (`ground` is ground_color x this / pi).
    ground_light: Vec3f,
    ambient: Vec3f,
    /// The sky's irradiance on a level surface (the disc excluded).
    sky_irradiance: Vec3f,
    sun_irradiance: Vec3f,
    /// The disc as it is drawn: lifted and flattened by the air's refraction, each part coloured by the air its
    /// light crosses, limb-darkened per wavelength (`SunDiscLook`).
    disc: SunDiscLook,
    disc_radius: f32,
    disc_softness: f32,
    /// Chord length round the seen centre (`disc.dir`) beyond which the disc is zero: the outer radius, a little
    /// over (refraction only ever brings the disc's points nearer its seen centre).
    disc_chord: f32,
    disc_visible: bool,
    /// The viewer's height over the ground, metres: VIEWER_HEIGHT unless `AtmosphereParams::viewer_height_m` sets it.
    viewer_m: f64,
    /// What a viewer at a height of its own sees below level (`aerial::ViewerSky`): None (no height set) is the
    /// older ground, blended into the horizon's haze over GROUND_BLEND_DEG.
    below: Option<Box<aerial::ViewerSky>>,
    /// The elevation of the horizon the sky is drawn down to, radians, 0 or below: where the disc is cut and its key
    /// goes. Over the planet's ground seen from a viewer height it is the grazing ray, the dip below level; level
    /// without a height, or under a floor ([`Self::with_level_horizon`]).
    horizon: f32,
    /// What every light this sky gives is lifted by ([`Self::lifted`]): 1 unless it was lifted.
    lift: f32,
    /// The sun's light against the Sun's own, per channel ([`Self::with_star`]): 1 for the Sun.
    tint: Vec3f,
    /// A star's own disc in place of the Sun's ([`Self::with_star`]): None draws the Sun's.
    star: Option<DiscStar>,
}

/// A star's disc ([`Atmosphere::with_star`]): its limb darkening per channel (`SunDiscLook::limb`'s polynomial) and
/// what its rows are scaled by past the sun's light, per channel (its spots' mean dimming taken back, so the disc as
/// drawn with them still carries the key's light).
#[derive(Clone, Copy, Debug)]
struct DiscStar {
    limb: [Vec3f; DISC_LIMB_TERMS],
    gain: Vec3f,
}

impl Atmosphere {
    /// The sky for the sun at `sun_dir`. Both blocks are read as clamp() holds
    /// them (`clamped()`, D17), so their ranges, defaults and NaN rule are
    /// their `clamp_fields`' alone.
    pub fn new(sun_dir: Vec3f, atmo: &AtmosphereParams, disc: &SunDiscParams) -> Atmosphere {
        let (atmo, disc) = (&atmo.clamped(), &disc.clamped());
        let sun = sun_dir.normalize();
        let sun = if sun.is_finite() && sun.length() > 0.5 { sun } else { vec3f(0.0, 1.0, 0.0) };
        let horizontal = (sun.x * sun.x + sun.z * sun.z).sqrt();
        let sun_horizontal = if horizontal > 1.0e-6 {
            vec2f(sun.x / horizontal, sun.z / horizontal)
        } else {
            vec2f(1.0, 0.0)
        };
        let medium = Medium::new(atmo);
        let table = DepthTable::new(&medium);
        let sun_sin = sun.y.clamp(-1.0, 1.0);
        let multi = MultiScatter::new(&medium, &table, sun_sin as f64);
        let viewer = atmo.viewer_height_m.map(|h| h as f64);
        let viewer_m = viewer.unwrap_or(VIEWER_HEIGHT);
        let lut = build_sky_lut_from(&medium, &table, sun_sin as f64, &multi, PLANET_RADIUS + viewer_m);
        // The sun's light arrives along the bent path from where it is seen (`refracted_transmittance`): near the
        // horizon that path crosses less air than the straight one toward the true sun, and it still carries light
        // while the true sun is a little below the horizon.
        let seen = apparent_elevation(sun.y.clamp(-1.0, 1.0).asin());
        // The table's planes are the march toward the true sun (the Earth's shadow, the light's path through the air),
        // but the glow round the sun is mostly the low haze's scattering of light that reached it along that bent
        // path, so a lookup applies the phase about the sun as it is seen: the glow centres on the drawn disc (0.57
        // deg above the true sun on the horizon, under a hundredth of a degree at 57 deg).
        let (seen_sin, seen_cos) = seen.sin_cos();
        let (ambient, sky_irradiance) = hemisphere_integrals(&|phi, el| lut.at(phi, el, seen_sin, seen_cos));
        let sun_irradiance = medium.rgb(&refracted_transmittance_from(&medium, seen as f64, viewer_m));
        let ground_color = vec3f(atmo.ground_color[0], atmo.ground_color[1], atmo.ground_color[2]);
        let below = viewer.map(|h| Box::new(aerial::ViewerSky::new(&medium, &table, &multi, sun_sin as f64, PLANET_RADIUS + h, ground_color)));
        // (from a viewer height the planet's ground meets the sky at the grazing ray)
        let horizon = below.as_ref().map_or(0.0, |below| -below.dip());
        // A Lambertian ground under the sky dome and the sun (from where its light arrives): albedo x E / pi.
        let ground_light = sky_irradiance + sun_irradiance * seen.sin().max(0.0);
        let ground = ground_color * ground_light * (1.0 / std::f32::consts::PI);
        let disc_radius = (0.5 * disc.size_deg).to_radians();
        let disc_softness = disc.softness;
        let outer = disc_radius * (1.0 + 0.5 * disc_softness);
        let disc_look = sun_disc_look(&medium, sun, disc_radius, disc_softness, sun_irradiance, horizon, viewer, None);
        Atmosphere {
            sun_dir: sun,
            sun_horizontal,
            medium,
            lut,
            sun_sin: seen_sin,
            sun_cos: seen_cos,
            ground,
            ground_light,
            ambient,
            sky_irradiance,
            sun_irradiance,
            disc: disc_look,
            disc_radius,
            disc_softness,
            disc_chord: 2.0 * (0.5 * (outer * 1.01 + 1.0e-6)).min(1.5).sin(),
            disc_visible: disc.visible,
            viewer_m,
            below,
            horizon,
            lift: 1.0,
            tint: Vec3f::all(1.0),
            star: None,
        }
    }

    /// This sky lit by a star in place of the Sun (plan hdri-space, the first star in the sky's bodies): every light it
    /// gives times `light` per channel (the star's colour and level against the Sun's: the sky, the ground, the
    /// irradiances and the sun's light at every height), and its disc drawn with the star's own limb darkening
    /// `limb` (`SunDiscLook::limb`'s polynomial, 1 at the centre), its rows times `gain` past the light (a spotted
    /// disc's mean dimming taken back). Call it before [`Self::lifted`] and [`Self::with_level_horizon`], which keep it.
    pub fn with_star(mut self, limb: [Vec3f; DISC_LIMB_TERMS], light: Vec3f, gain: Vec3f) -> Atmosphere {
        self.tint = self.tint * light;
        self.lut.scale(light);
        if let Some(below) = self.below.as_mut() {
            below.scale(light);
        }
        self.ground = self.ground * light;
        self.ground_light = self.ground_light * light;
        self.ambient = self.ambient * light;
        self.sky_irradiance = self.sky_irradiance * light;
        self.sun_irradiance = self.sun_irradiance * light;
        self.star = Some(DiscStar { limb, gain });
        let viewer = self.below.as_ref().map(|_| self.viewer_m);
        self.disc = sun_disc_look(&self.medium, self.sun_dir, self.disc_radius, self.disc_softness, self.sun_irradiance * gain, self.horizon, viewer, Some(&limb));
        self
    }

    /// This sky with nothing cut at the horizon (open space with no floor, plan hdri-space): its disc is drawn, and is
    /// the key, wherever it stands, under level too.
    pub fn without_horizon(mut self) -> Atmosphere {
        self.horizon = -std::f32::consts::FRAC_PI_2;
        let viewer = self.below.as_ref().map(|_| self.viewer_m);
        let (irradiance, limb) = match &self.star {
            Some(star) => (self.sun_irradiance * star.gain, Some(star.limb)),
            None => (self.sun_irradiance, None),
        };
        self.disc = sun_disc_look(&self.medium, self.sun_dir, self.disc_radius, self.disc_softness, irradiance, self.horizon, viewer, limb.as_ref());
        self
    }

    /// The sun's light above the air, per channel: SUN_IRRADIANCE in its colour ([`Self::with_star`]) and lifted as
    /// the sky is.
    pub fn sun_above_air(&self) -> Vec3f {
        Vec3f::all(SUN_IRRADIANCE) * self.tint * self.lift
    }

    /// The factor every light of this sky is lifted by ([`Self::lifted`]; 1 by day).
    pub(crate) fn lift(&self) -> f32 {
        self.lift
    }

    /// The share of the disc's light a surface facing its centre receives: its light weighted by the cosine from the
    /// centre over its light (`EnvSun::facing`). 1 for a disc under a degree across, where the share is within 1e-4
    /// of 1; a 20 degree disc's is about 0.99.
    pub fn sun_facing(&self) -> f32 {
        const RINGS: usize = 256;
        let outer = self.disc.outer();
        if !(outer > 0.5f32.to_radians()) {
            return 1.0;
        }
        let (mut light, mut facing) = (0.0f64, 0.0f64);
        for i in 0..RINGS {
            let theta = (i as f32 + 0.5) * outer / RINGS as f32;
            let l = crate::sky::luminance(self.disc.profile(theta, 0.0)) as f64 * theta.sin() as f64;
            light += l;
            facing += l * theta.cos() as f64;
        }
        if light > 0.0 { (facing / light).clamp(0.0, 1.0) as f32 } else { 1.0 }
    }

    /// This sky under a floor, whose ground runs to level and stands in front of the sky below it: the disc is cut at
    /// level and its key goes there, as without a viewer height, not at the planet's dipped horizon. Without a height
    /// the sky is returned as it is.
    pub fn with_level_horizon(mut self) -> Atmosphere {
        if self.horizon < 0.0 {
            self.horizon = 0.0;
            let viewer = self.below.as_ref().map(|_| self.viewer_m);
            let (irradiance, limb) = match &self.star {
                Some(star) => (self.sun_irradiance * star.gain, Some(star.limb)),
                None => (self.sun_irradiance, None),
            };
            self.disc = sun_disc_look(&self.medium, self.sun_dir, self.disc_radius, self.disc_softness, irradiance, 0.0, viewer, limb.as_ref());
        }
        self
    }

    /// This sky with every light it gives lifted by `k` (the night's adaptation, `night::adaptation`: 1 with the sun up,
    /// up to 2^10 once it is 12 degrees down): the sky, the ground below the horizon and the air in front of any
    /// ground, the sun's disc and its light at every height, the ambient and the irradiances. Its transmittance stays,
    /// so a ground a caller lit by this sky is seen through the air as it was. The night layers are lifted by the same
    /// factor, so twilight keeps its real ratio to them, and whatever this sky lights (the clouds, the floors, the key,
    /// the dome's light) follows it. At 1 (by day) the sky is returned as it is, bit for bit.
    pub fn lifted(mut self, k: f32) -> Atmosphere {
        if k == 1.0 || !(k.is_finite() && k > 0.0) {
            return self;
        }
        self.lift *= k;
        self.lut.scale(Vec3f::all(k));
        if let Some(below) = self.below.as_mut() {
            below.scale(Vec3f::all(k));
        }
        self.ground *= k;
        self.ground_light *= k;
        self.ambient *= k;
        self.sky_irradiance *= k;
        self.sun_irradiance *= k;
        // (the disc is linear in its light: `sun_disc_look` scales its rows to it)
        self.disc.rows = self.disc.rows.map(|row| row * k);
        self
    }

    /// Sky radiance from `dir` without the disc: in-scattering plus the
    /// multiple-scattering term above the horizon, the lit ground below it.
    pub fn sky(&self, dir: Vec3f) -> Vec3f {
        let horizontal = (dir.x * dir.x + dir.z * dir.z).sqrt();
        // atan2 rather than asin(y): exact for non-unit input and at the zenith.
        let elevation = dir.y.atan2(horizontal);
        let phi = self.relative_azimuth(dir);
        if elevation >= 0.0 {
            return self.lut.at(phi, elevation, self.sun_sin, self.sun_cos);
        }
        if let Some(below) = &self.below {
            return below.below(phi, elevation, self.sun_sin, self.sun_cos, None);
        }
        let haze = self.lut.at(phi, 0.0, self.sun_sin, self.sun_cos);
        let t = smoothstep(0.0, GROUND_BLEND_DEG.to_radians(), -elevation);
        haze.mix(self.ground, t)
    }

    /// [`Self::sky`] over a ground of albedo `albedo` instead of ground_color (the floor's far model, plan hdri-8),
    /// lit as `sky` lights its own, its blend into the horizon haze scaled by `keep` (0..1: 1 is `sky`'s blend, less
    /// leaves more of the haze, a far valley's aerial perspective). At albedo ground_color and keep 1 it is `sky`, bit
    /// for bit. Above the horizon it is `sky`. With a viewer height set the ground is the planet's, of albedo
    /// `albedo`, seen through the air by its own distance (`keep` is the older blend's and is left out).
    pub fn sky_on_ground(&self, dir: Vec3f, albedo: Vec3f, keep: f32) -> Vec3f {
        let horizontal = (dir.x * dir.x + dir.z * dir.z).sqrt();
        let elevation = dir.y.atan2(horizontal);
        let phi = self.relative_azimuth(dir);
        if elevation >= 0.0 {
            return self.lut.at(phi, elevation, self.sun_sin, self.sun_cos);
        }
        if let Some(below) = &self.below {
            return below.below(phi, elevation, self.sun_sin, self.sun_cos, Some(albedo));
        }
        let haze = self.lut.at(phi, 0.0, self.sun_sin, self.sun_cos);
        let t = smoothstep(0.0, GROUND_BLEND_DEG.to_radians(), -elevation) * keep;
        haze.mix(self.ground_radiance(albedo), t)
    }

    /// The radiance of a level Lambertian ground of albedo `albedo` under this sky and sun (`ground` at ground_color).
    pub fn ground_radiance(&self, albedo: Vec3f) -> Vec3f {
        albedo * self.ground_light * (1.0 / std::f32::consts::PI)
    }

    /// [`Self::sky_on_ground`] over a ground of radiance `ground` (before the haze blend): the floor's planes, lit on
    /// their own (plan hdri-8 T2). `sky_on_ground(dir, a, keep)` is `sky_over(dir, ground_radiance(a), keep)`, bit for
    /// bit. With a viewer height set `ground` is where the ray meets the planet's ground, seen through the air to
    /// there (`keep` is left out); a floor, nearer, takes [`Self::sky_over_at`].
    pub fn sky_over(&self, dir: Vec3f, ground: Vec3f, keep: f32) -> Vec3f {
        let horizontal = (dir.x * dir.x + dir.z * dir.z).sqrt();
        let elevation = dir.y.atan2(horizontal);
        let phi = self.relative_azimuth(dir);
        if elevation >= 0.0 {
            return self.lut.at(phi, elevation, self.sun_sin, self.sun_cos);
        }
        if let Some(below) = &self.below {
            return below.over(phi, elevation, self.sun_sin, self.sun_cos, ground);
        }
        let haze = self.lut.at(phi, 0.0, self.sun_sin, self.sun_cos);
        let t = smoothstep(0.0, GROUND_BLEND_DEG.to_radians(), -elevation) * keep;
        haze.mix(ground, t)
    }

    /// [`Self::sky_over`] over a ground `dist_m` metres away along `dir` (a floor's texel, whose distance its floor
    /// knows). With a viewer height set (`AtmosphereParams::viewer_height_m`) the ground is seen through the air over
    /// that distance, once: what the air scatters toward the viewer on the way plus the ground times the air's
    /// transmittance, and `keep` (the older blend's stand-in for that air) is left out. Without one it is `sky_over`,
    /// bit for bit.
    pub fn sky_over_at(&self, dir: Vec3f, ground: Vec3f, keep: f32, dist_m: f32) -> Vec3f {
        let Some(below) = &self.below else {
            return self.sky_over(dir, ground, keep);
        };
        let horizontal = (dir.x * dir.x + dir.z * dir.z).sqrt();
        let elevation = dir.y.atan2(horizontal);
        let phi = self.relative_azimuth(dir);
        if elevation >= 0.0 {
            return self.lut.at(phi, elevation, self.sun_sin, self.sun_cos);
        }
        below.through(phi, elevation, dist_m, self.sun_sin, self.sun_cos, ground)
    }

    /// A ground of radiance `ground` at or over level along `dir`, `dist_m` metres away (a floor's relief standing over
    /// the horizon: ranges over the eye), seen through the air between when a viewer height is set. Over level it is
    /// read along the level look (the aerial table holds looks at and below level) over the distance at which the level
    /// look crosses as much air as the rising look does over `dist_m` (`rising_share`): a look a few degrees up passes
    /// thinner air, the haze's most of all. Below level it is [`Self::sky_over_at`]'s air. Without a viewer height the
    /// ground as it is.
    pub fn ground_over_at(&self, dir: Vec3f, ground: Vec3f, dist_m: f32) -> Vec3f {
        let Some(below) = &self.below else {
            return ground;
        };
        let horizontal = (dir.x * dir.x + dir.z * dir.z).sqrt();
        let elevation = dir.y.atan2(horizontal);
        let dist = if elevation > 0.0 { dist_m * self.rising_share(elevation, dist_m) } else { dist_m };
        below.through(self.relative_azimuth(dir), elevation.min(0.0), dist, self.sun_sin, self.sun_cos, ground)
    }

    /// The air (its extinction at 560 nm, the air's, the haze's and the ozone's) a look `elevation` radians over level
    /// crosses over `dist_m` metres from the viewer, over what the level look crosses over the same distance (0..1;
    /// RISING_STEPS midpoints along each, on the curved planet).
    fn rising_share(&self, elevation: f32, dist_m: f32) -> f32 {
        const RISING_STEPS: usize = 16;
        const BAND: usize = 4;
        let r0 = PLANET_RADIUS + self.viewer_m;
        let ds = (dist_m as f64).max(0.0) / RISING_STEPS as f64;
        let depth = |mu: f64| {
            (0..RISING_STEPS)
                .map(|i| {
                    let t = (i as f64 + 0.5) * ds;
                    let r = SHELL.radius_after(r0, mu, t);
                    let d = self.medium.densities_over(r, (r0 * mu + t) / r, ds, true);
                    self.medium.extinction(d)[BAND]
                })
                .sum::<f64>()
        };
        let level = depth(0.0);
        if !(level > 0.0) {
            return 1.0;
        }
        (depth((elevation as f64).sin()) / level).clamp(0.0, 1.0) as f32
    }

    /// [`Self::sky_over_at`] over a ground of which a share `near` (0..1) lies close by, closed in from the plain
    /// beyond (a stadium's pitch inside its stands). Without a viewer height the older blend into the horizon's haze
    /// over GROUND_BLEND_DEG stands in for the air over a plain running on to the horizon, which a ground 100 m off
    /// does not have, so that share keeps its own light (`keep` of it, as `sky_over`'s blend does). At `near` 0 it is
    /// `sky_over_at`, bit for bit; with a viewer height the ground's own distance gives it its air already.
    pub fn sky_over_near(&self, dir: Vec3f, ground: Vec3f, keep: f32, dist_m: f32, near: f32) -> Vec3f {
        if !(near > 0.0) || self.below.is_some() {
            return self.sky_over_at(dir, ground, keep, dist_m);
        }
        let horizontal = (dir.x * dir.x + dir.z * dir.z).sqrt();
        let elevation = dir.y.atan2(horizontal);
        if elevation >= 0.0 {
            return self.sky_over(dir, ground, keep);
        }
        let phi = self.relative_azimuth(dir);
        let haze = self.lut.at(phi, 0.0, self.sun_sin, self.sun_cos);
        let t = smoothstep(0.0, GROUND_BLEND_DEG.to_radians(), -elevation);
        haze.mix(ground, (t + (1.0 - t) * near.min(1.0)) * keep)
    }

    /// How far below level the horizon the sky is drawn down to lies, radians: the ray that grazes the planet's ground
    /// from the viewer's height (0.45 deg from 200 m, 1.4 deg from 2000 m). The disc is cut there and the key goes
    /// there; the night's stars, moon and glow end there. 0 without a viewer height set, whose ground meets the sky at
    /// level, and under a floor ([`Self::with_level_horizon`]).
    pub fn horizon_dip(&self) -> f32 {
        0.0 - self.horizon
    }

    /// The viewer's height over the ground in metres when `AtmosphereParams::viewer_height_m` sets one; None for the
    /// calibrated sky, whose ground below the horizon blends into its haze.
    pub fn viewer_height(&self) -> Option<f32> {
        self.below.as_ref().map(|_| self.viewer_m as f32)
    }

    /// The air's own light along `dir` below level seen from a viewer height (`AtmosphereParams::viewer_height_m`),
    /// without the ground behind it: in front of the planet's ground, what [`Self::sky`] adds to that ground's light
    /// through the air (between level and the grazing ray, where the ray meets no ground, all of `sky`), or with
    /// `dist_m`, in front of a ground that far away ([`Self::sky_over_at`]'s). Its two parts apart ([`AirLight`]: the
    /// sun's light scattered once, the multiple scattering); `AirLight::total` is the light `sky` adds. None without a
    /// viewer height (the older ground blends the horizon's haze into the ground over GROUND_BLEND_DEG instead) and at or
    /// above level.
    pub fn air_light(&self, dir: Vec3f, dist_m: Option<f32>) -> Option<AirLight> {
        let below = self.below.as_ref()?;
        let horizontal = (dir.x * dir.x + dir.z * dir.z).sqrt();
        let elevation = dir.y.atan2(horizontal);
        if !(elevation < 0.0) {
            return None;
        }
        let phi = self.relative_azimuth(dir);
        Some(match dist_m {
            Some(dist) => below.air_through(phi, elevation, dist, self.sun_sin, self.sun_cos),
            None => below.air_below(phi, elevation, self.sun_sin, self.sun_cos),
        })
    }

    /// The light on a level ground, the sky dome's and the sun's (irradiance; the ground's radiance is albedo x this / pi).
    pub fn ground_light(&self) -> Vec3f {
        self.ground_light
    }

    /// The sun disc: zero outside it, below the horizon ([`Self::horizon_dip`]), or when hidden.
    pub fn sun_disc(&self, dir: Vec3f) -> Vec3f {
        // (from a viewer height over the planet's ground the horizon lies below level)
        let cut = if self.horizon < 0.0 { self.horizon.sin() * dir.length() } else { 0.0 };
        if !self.disc_visible || dir.y < cut {
            return Vec3f::default();
        }
        let d = dir.normalize();
        // Most of the map is far from the disc: a chord round its seen centre turns it away before any refraction.
        if !((d - self.disc.dir).length() < self.disc_chord) {
            return Vec3f::default();
        }
        self.disc.at(d)
    }

    /// [`Self::sun_disc`] with its edge box-filtered over `w` more radians (a lookup's texel, `SunDiscLook::profile`):
    /// a star's sharp-edged disc wider than the bake refines (plan hdri-space), whose limb would otherwise step from
    /// texel to texel.
    pub fn sun_disc_over(&self, dir: Vec3f, w: f32) -> Vec3f {
        let cut = if self.horizon < 0.0 { self.horizon.sin() * dir.length() } else { 0.0 };
        if !self.disc_visible || dir.y < cut {
            return Vec3f::default();
        }
        let d = dir.normalize();
        if !((d - self.disc.dir).length() < self.disc_chord + w) {
            return Vec3f::default();
        }
        let theta = self.disc.theta(d);
        self.disc.row(d.y.clamp(-1.0, 1.0).asin()) * self.disc.profile(theta, w)
    }

    /// The disc's centre as seen: the sun's direction lifted by the air's refraction ([`refraction`]), 34' on the
    /// horizon. The sun's light arrives from here: the key, its glints and the clouds' lighting take it.
    /// [`Self::sun_dir`] stays the sun's own direction, which the sky's scattering and the night's twilight take.
    pub fn disc_dir(&self) -> Vec3f {
        self.disc.dir
    }

    /// The mean of `pass` over the disc as it is drawn, per channel, each point weighted by the disc's light there in
    /// that channel (its edge, limb darkening and colour row; the horizon's cut): when `pass` is what something passes
    /// along a direction, the share of the disc's light it lets through in each channel, even where an edge crosses
    /// the disc (the lower limb is redder, so a cloud over it takes more green and blue than red). A sunflower spiral
    /// of POINTS points over the disc's outer edge round its seen centre (the drawn disc lies inside it: the
    /// refraction only flattens it), as the cloud stack's cone mean (`CloudStack::disc_transmittance`) takes; 512 keep
    /// a cloud's edge across a 0.53 degree disc within half a percent of a fine grid. Hidden or not, the disc's shape is
    /// used; the centre sample when no point of it is above the horizon.
    pub fn disc_mean(&self, pass: &dyn Fn(Vec3f) -> f32) -> Vec3f {
        const POINTS: usize = 512;
        const GOLDEN_ANGLE: f32 = 2.399_963;
        let centre = self.disc.dir.normalize();
        let helper = if centre.y.abs() < 0.99 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let right = Vec3f::cross(helper, centre).normalize();
        let up = Vec3f::cross(centre, right);
        let reach = self.disc.outer().min(0.5).tan();
        let cut = self.horizon.sin();
        let (mut sum, mut weights) = (Vec3f::default(), Vec3f::default());
        for k in 0..POINTS {
            let r = ((k as f32 + 0.5) / POINTS as f32).sqrt();
            let (s, c) = (k as f32 * GOLDEN_ANGLE).sin_cos();
            let d = (centre + right * (r * c * reach) + up * (r * s * reach)).normalize();
            if d.y < cut {
                continue;
            }
            let w = self.disc.at(d);
            if w.is_finite() && w.max_elem() > 0.0 {
                sum += w * pass(d);
                weights += w;
            }
        }
        let mean = |s: f32, w: f32| if w > 0.0 { s / w } else { f32::NAN };
        let m = vec3f(mean(sum.x, weights.x), mean(sum.y, weights.y), mean(sum.z, weights.z));
        if m.is_finite() { m } else { Vec3f::all(pass(centre)) }
    }

    /// Transmittance from the viewer to space along `dir`; zero when the
    /// ground is in the way.
    pub fn transmittance(&self, dir: Vec3f) -> Vec3f {
        self.medium.rgb(&exact_transmittance(&self.medium, dir, self.viewer_m)) * (1.0 / SUN_IRRADIANCE)
    }

    /// SUN_IRRADIANCE x transmittance along the sun: what a surface facing
    /// the sun receives at the ground.
    pub fn sun_irradiance(&self) -> Vec3f {
        self.sun_irradiance
    }

    /// What a surface facing the sun receives `height_m` above the ground
    /// (the viewer's own height or more): the light a cloud deck is lit by.
    /// Up there the sun crosses less of the haze, which sits low, so a low
    /// sun's light on the clouds is far brighter than at the ground; and a
    /// sun just under the viewer's horizon still lights a deck high enough.
    /// The light arrives along the bent path from where the sun is seen, as `sun_irradiance`'s (which this is at the
    /// viewer's own height), lifted as the sky is ([`Self::lifted`]).
    pub fn sun_irradiance_at(&self, height_m: f32) -> Vec3f {
        let seen = apparent_elevation(self.sun_dir.y.clamp(-1.0, 1.0).asin()) as f64;
        self.medium.rgb(&refracted_transmittance_from(&self.medium, seen, (height_m as f64).max(self.viewer_m))) * self.lift * self.tint
    }

    /// Radiance at the centre of the disc (limb darkening makes it the peak).
    pub fn sun_radiance(&self) -> Vec3f {
        self.disc.at(self.disc.dir)
    }

    /// Mean radiance over the nominal disc cone (radius size_deg / 2):
    /// radiance x 2 pi (1 - sun_cos_radius()) is exactly `sun_irradiance()`.
    /// This is what the engine's key light wants. The cone is the one the
    /// f32 `sun_cos_radius()` names, cancellation and all, because that is
    /// the cone every consumer of the key computes (`EnvSun::cone_radiance`):
    /// a cancellation-free cone here lit a 0.1 degree sun 6 % too dark.
    pub fn sun_cone_radiance(&self) -> Vec3f {
        EnvSun::cone_radiance(self.sun_irradiance, self.sun_cos_radius())
    }

    pub fn sun_cos_radius(&self) -> f32 {
        self.disc_radius.cos()
    }

    /// Angular radius of the disc's outer edge (the radius plus half its soft edge), in radians.
    pub fn sun_outer_radius(&self) -> f32 {
        self.disc_radius * (1.0 + 0.5 * self.disc_softness)
    }

    /// The disc as [`Self::sun_disc`] draws it, for a viewer that draws it
    /// itself (`Env::sky_discs`): None when it is hidden. Its radiance along a
    /// direction is [`SunDiscLook::at`], cut at the horizon ([`Self::horizon_dip`]).
    pub fn disc_look(&self) -> Option<SunDiscLook> {
        self.disc_visible.then_some(self.disc)
    }

    /// Mean radiance of the upper hemisphere (the disc excluded).
    pub fn ambient(&self) -> Vec3f {
        self.ambient
    }

    /// Mean radiance of the upper hemisphere (the disc excluded) seen from `height_m` over the ground (the viewer's own
    /// height or more), lifted as the sky is ([`Self::lifted`]): the sky over a cloud layer, above the haze that sits
    /// low, whose in-scattered sunlight whitens the sky seen from the ground (Haze 1.5, sun 27 degrees: B/R 1.57 at the
    /// ground, 3.0 over 4 km, at about half the light). It builds the sky-view table from that height, as
    /// [`Self::new`] does for a viewer height, so a caller takes it once per map.
    pub fn ambient_at(&self, height_m: f32) -> Vec3f {
        let r0 = PLANET_RADIUS + (height_m as f64).max(self.viewer_m);
        let table = DepthTable::new(&self.medium);
        let sun_sin = self.sun_dir.y.clamp(-1.0, 1.0) as f64;
        let multi = MultiScatter::new(&self.medium, &table, sun_sin);
        let lut = build_sky_lut_from(&self.medium, &table, sun_sin, &multi, r0);
        let (ambient, _) = hemisphere_integrals(&|phi, el| lut.at(phi, el, self.sun_sin, self.sun_cos));
        ambient * self.lift
    }

    /// The irradiance the sky (the disc excluded) puts on a level surface:
    /// the ground's light from above, the sun's apart.
    pub fn sky_irradiance(&self) -> Vec3f {
        self.sky_irradiance
    }

    /// Unit direction toward the sun, in the map's own frame (before the
    /// map rotation).
    pub fn sun_dir(&self) -> Vec3f {
        self.sun_dir
    }

    /// The sun's light at the ground band by band (`SunBands`): what a light that takes a share of each band of it
    /// shows, a rainbow's (rainbow.rs).
    pub(crate) fn sun_bands(&self) -> SunBands {
        let seen = apparent_elevation(self.sun_dir.y.clamp(-1.0, 1.0).asin()) as f64;
        let through = refracted_transmittance_from(&self.medium, seen, self.viewer_m);
        let bands = std::array::from_fn(|k| {
            let mut one = [0.0; BANDS];
            one[k] = through[k];
            self.medium.rgb_raw(&one) * self.lift
        });
        SunBands { bands, blue_limit: self.medium.blue_limit }
    }

    /// Angle between the view's and the sun's horizontal directions, 0..pi.
    fn relative_azimuth(&self, dir: Vec3f) -> f32 {
        let along = dir.x * self.sun_horizontal.x + dir.z * self.sun_horizontal.y;
        let across = dir.x * self.sun_horizontal.y - dir.z * self.sun_horizontal.x;
        // |across| folds the mirror half onto the stored one; atan2(0, 0) = 0
        // at the zenith, where every column holds the same value anyway.
        across.abs().atan2(along)
    }
}

/// The sun's light at the ground split into the bands (`Atmosphere::sun_bands`): each band's light alone as linear
/// Rec.709 (`rgb_raw`, its blue below zero where the matching functions' lobes put it), so they add up to the sun's
/// light before its gamut handling.
pub(crate) struct SunBands {
    pub(crate) bands: [Vec3f; BANDS],
    blue_limit: f32,
}

impl SunBands {
    /// The light that takes the share `s[k]` of each band of the sun's: drawn inside Rec.709 as `Medium::light_rgb`
    /// draws a light, and what still lies outside it (a band's alone, the deep red's green and the violet's, below
    /// zero) held at zero.
    pub(crate) fn light(&self, s: &[f32; BANDS]) -> Vec3f {
        let raw = (0..BANDS).fold(Vec3f::default(), |sum, k| sum + self.bands[k] * s[k]);
        let c = compress_blue(raw, self.blue_limit);
        vec3f(c.x.max(0.0), c.y.max(0.0), c.z.max(0.0))
    }
}

/// The air's column at 550 nm as `Medium::new` lays it out from an `AtmosphereParams` (`air_column`), on a flat ground:
/// what weighs the sunlit air's light along a look by where it comes from (`cloud_placed::PlacedVolume::shadowed_look`).
/// A level look's light comes mostly from its first few kilometres (1 / extinction), a rising one's from higher too,
/// and away from the sun from the air's blue more than the haze's glow.
#[derive(Clone, Debug)]
pub(crate) struct AirColumn {
    /// [extinction at the ground per metre, scale height in metres] of the low haze (its depth over its column, the
    /// column as its height) and of the air (Rayleigh).
    parts: [[f32; 2]; 2],
    /// The haze's phase times its albedo over the view-sun cosine from -1 to 1 in AIR_ROWS - 1 even steps.
    haze_phase: Vec<f32>,
    /// What each part sends toward the eye (per unit of its phase) from the eye out to each of AIR_COLUMNS distances,
    /// AIR_COLUMNS to a row, over the look's rise (the sine of its elevation, its square root even in AIR_ROWS - 1 steps,
    /// so finer near level). Row i's distances run out to `far[i]`, their square roots even, so finer near the eye.
    upto: Vec<[f32; 2]>,
    /// Each row's last distance, where both parts are spent.
    far: Vec<f32>,
}

/// The rows of `AirColumn`'s tables.
const AIR_ROWS: usize = 129;
/// The distances `AirColumn`'s table holds along each look, and the even steps each stretch between two is summed over.
const AIR_COLUMNS: usize = 129;
const AIR_COLUMN_STEPS: usize = 4;

impl AirColumn {
    /// The light each part sends toward a look at view-sun cosine `nu` per unit of its extinction: [the haze's, the
    /// air's].
    fn phases(&self, nu: f32) -> [f32; 2] {
        let f = (nu.clamp(-1.0, 1.0) + 1.0) * 0.5 * (AIR_ROWS - 1) as f32;
        let i = (f as usize).min(AIR_ROWS - 2);
        let t = f - i as f32;
        let haze = self.haze_phase[i] + (self.haze_phase[i + 1] - self.haze_phase[i]) * t;
        [haze, rayleigh_phase(nu as f64) as f32]
    }

    /// The sunlit light a look rising `mu` (> 0) at view-sun cosine `nu` gets from its stretch [s0, s1] (metres), each
    /// point's share `lit(s)` of it counted, summed from s0 out to each of `out`'s points (out.len() - 1 even steps, each
    /// its ends' mean; out[0] is 0): each part's scattering at the point's height, through the air in front.
    pub(crate) fn sent_steps(&self, mu: f32, nu: f32, s0: f32, s1: f32, lit: &dyn Fn(f32) -> f32, out: &mut [f32]) {
        self.sent_by(self.phases(nu), mu, s0, s1, lit, out)
    }

    /// `sent_steps` with the parts' phases `ph`.
    fn sent_by(&self, ph: [f32; 2], mu: f32, s0: f32, s1: f32, lit: &dyn Fn(f32) -> f32, out: &mut [f32]) {
        let Some((first, rest)) = out.split_first_mut() else {
            return;
        };
        *first = 0.0;
        let ds = (s1 - s0) / rest.len().max(1) as f32;
        // each part's density at the point falls by a fixed ratio a step (a straight look rises evenly), its depth
        // from the eye beta h / mu (1 - that density): one exponential a step
        let at = |k: usize, s: f32| (-s * mu / self.parts[k][1]).exp();
        let step = [at(0, ds), at(1, ds)];
        let mut fall = [at(0, s0), at(1, s0)];
        let point = |fall: &[f32; 2], s: f32, lit: f32| {
            if !(lit > 0.0) {
                return 0.0;
            }
            let mut scatter = 0.0;
            let mut depth = 0.0;
            for k in 0..2 {
                let [beta, h] = self.parts[k];
                scatter += ph[k] * beta * fall[k];
                // (a level look: beta s)
                depth += if s * mu < 1.0e-4 * h { beta * s } else { beta * h / mu * (1.0 - fall[k]) };
            }
            scatter * (-depth).exp() * lit
        };
        let (mut sum, mut f0) = (0.0f32, point(&fall, s0, lit(s0)));
        for (i, o) in rest.iter_mut().enumerate() {
            let s = s0 + ds * (i + 1) as f32;
            fall = [fall[0] * step[0], fall[1] * step[1]];
            let f1 = point(&fall, s, lit(s));
            sum += 0.5 * (f0 + f1) * ds;
            f0 = f1;
            *o = sum;
        }
    }

    /// All the light a look rising `mu` (> 0) at view-sun cosine `nu` gets from the sunlit air from the eye out to `s`
    /// metres (INFINITY: out to where it is spent), from the table.
    pub(crate) fn sent_upto(&self, mu: f32, nu: f32, s: f32) -> f32 {
        let f = mu.clamp(0.0, 1.0).sqrt() * (AIR_ROWS - 1) as f32;
        let i = (f as usize).min(AIR_ROWS - 2);
        let t = f - i as f32;
        let ph = self.phases(nu);
        let row = |i: usize| {
            let g = (s.max(0.0) / self.far[i]).sqrt().min(1.0) * (AIR_COLUMNS - 1) as f32;
            let j = (g as usize).min(AIR_COLUMNS - 2);
            let at = |j: usize| {
                let r = &self.upto[i * AIR_COLUMNS + j];
                ph[0] * r[0] + ph[1] * r[1]
            };
            at(j) + (at(j + 1) - at(j)) * (g - j as f32)
        };
        row(i) + (row(i + 1) - row(i)) * t
    }
}

/// The air's column of `p` (`AirColumn`).
pub(crate) fn air_column(p: &AtmosphereParams) -> AirColumn {
    let column = p.haze_top_m.map_or(MIE_SCALE_HEIGHT, |top| top.max(0.0) as f64 + FREE_HAZE_SHARE * FREE_HAZE_SCALE_HEIGHT);
    let haze = p.haze.max(0.0) as f64 * AEROSOL_DEPTH / column;
    // First-principles Rayleigh extinction at 550 nm.
    let air = p.air.max(0.0) as f64 * rayleigh_extinction_m_inv(550.0, STD_SEA_LEVEL_TEMP_K, STD_SEA_LEVEL_PRESSURE_PA);
    let aerosol = Aerosol::of(p);
    let albedo = aerosol.albedo.iter().sum::<f64>() / BANDS as f64;
    let haze_phase = (0..AIR_ROWS).map(|i| (albedo * aerosol.phase(-1.0 + 2.0 * i as f64 / (AIR_ROWS - 1) as f64)) as f32).collect();
    let parts = [[haze as f32, column as f32], [air as f32, RAYLEIGH_SCALE_HEIGHT as f32]];
    let mut c = AirColumn { parts, haze_phase, upto: Vec::with_capacity(AIR_ROWS * AIR_COLUMNS), far: Vec::with_capacity(AIR_ROWS) };
    // each part alone (its phase 1, the other's 0, through both), out to eight of the air's scale heights up or, a level
    // look, 400 km (the flat ground's level look never rises; the air's light is spent long before)
    let mut stretch = [0.0f32; AIR_COLUMN_STEPS + 1];
    for i in 0..AIR_ROWS {
        let mu = ((i as f32 / (AIR_ROWS - 1) as f32).powi(2)).max(1.0e-3);
        let far = (8.0 * RAYLEIGH_SCALE_HEIGHT as f32 / mu).min(400_000.0);
        let at = |j: usize| far * (j as f32 / (AIR_COLUMNS - 1) as f32).powi(2);
        let mut sum = [0.0f32; 2];
        c.upto.push(sum);
        for j in 1..AIR_COLUMNS {
            for k in 0..2 {
                c.sent_by(if k == 0 { [1.0, 0.0] } else { [0.0, 1.0] }, mu, at(j - 1), at(j), &|_| 1.0, &mut stretch);
                sum[k] += stretch[AIR_COLUMN_STEPS];
            }
            c.upto.push(sum);
        }
        c.far.push(far);
    }
    c
}

/// Sun direction (map frame) for the sun parameters: the NOAA position in
/// time mode through `crate::sky::noaa_solar_position`, the manual angles
/// otherwise. NOAA's azimuth is clockwise from north, `dir_from_az_el`'s
/// sense, so no conversion sits between them. The sun is read as clamp()
/// holds it (`SunParams::clamped`, D17): its month is 1..=12 and its day
/// within that month, so both fit the date's bytes.
pub fn sun_direction(sun: &SunParams) -> Vec3f {
    let sun = &sun.clamped();
    match sun.mode() {
        SunMode::Time => {
            let date = SkyDate { year: sun.year, month: sun.month as u8, day: sun.day as u8 };
            let (elevation, azimuth) =
                noaa_solar_position(date, sun.hour, sun.tz_offset, sun.latitude, sun.longitude);
            dir_from_az_el(azimuth, elevation)
        }
        SunMode::Manual => dir_from_az_el(sun.azimuth_deg, sun.elevation_deg),
    }
}

/// The air's extinction at 550 nm along a look, as this atmosphere's own profiles hold it (`Medium::new`,
/// `Medium::densities_over`): the low haze (its optical depth AEROSOL_DEPTH x Haze over its column, falling with
/// MIE_SCALE_HEIGHT, or even up to Haze top and the free troposphere's thin share over it) and the air (Rayleigh x Air,
/// falling with RAYLEIGH_SCALE_HEIGHT). The cloud stack hazes a Cumulus' far heaps by it (`CloudStack::air_visibility`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Air550 {
    /// The haze's extinction per metre at the ground.
    haze: f32,
    /// The boundary layer's top, metres; None: the exponential profile.
    haze_top: Option<f32>,
    /// The air's extinction per metre at the ground.
    rayleigh: f32,
}

impl Air550 {
    pub(crate) fn new(p: &AtmosphereParams) -> Air550 {
        let haze_top = p.haze_top_m;
        let column = haze_top.map_or(MIE_SCALE_HEIGHT as f32, |top| top + (FREE_HAZE_SHARE * FREE_HAZE_SCALE_HEIGHT) as f32);
        Air550 {
            haze: p.haze.max(0.0) * AEROSOL_DEPTH as f32 / column,
            haze_top,
            rayleigh: p.air.max(0.0) * rayleigh_extinction_m_inv(550.0, STD_SEA_LEVEL_TEMP_K, STD_SEA_LEVEL_PRESSURE_PA) as f32,
        }
    }

    /// The extinction per metre `h` metres over the ground.
    pub(crate) fn at(&self, h: f32) -> f32 {
        let h = h.max(0.0);
        let haze = match self.haze_top {
            Some(top) if h > top => FREE_HAZE_SHARE as f32 * (-(h - top) / FREE_HAZE_SCALE_HEIGHT as f32).exp(),
            Some(_) => 1.0,
            None => (-h / MIE_SCALE_HEIGHT as f32).exp(),
        };
        self.haze * haze + self.rayleigh * (-h / RAYLEIGH_SCALE_HEIGHT as f32).exp()
    }
}

/// Scattering and absorption coefficients for one parameter set, per metre
/// at sea level, per band; and the bands' way back to the scene's RGB.
#[derive(Clone, Copy)]
struct Medium {
    /// The low haze's kind: its colour, absorption and phase (the stratosphere's haze keeps the continental's).
    aerosol: Aerosol,
    rayleigh: Spectrum,
    mie_scattering: Spectrum,
    mie_extinction: Spectrum,
    strat_scattering: Spectrum,
    strat_extinction: Spectrum,
    ozone: Spectrum,
    /// The ground's albedo, for the light it bounces back into the air.
    ground: Spectrum,
    to_rgb: [Spectrum; 3],
    /// The boundary layer's top in metres (`AtmosphereParams::haze_top_m`); None: the haze falls exponentially
    /// with MIE_SCALE_HEIGHT.
    haze_top: Option<f64>,
    /// The farthest any light the bands carry lies outside Rec.709 in blue, a mix of two bands (`blue_limit`):
    /// `compress_blue` draws it onto the gamut's edge and every light nearer than it inside.
    blue_limit: f32,
    /// The multiple scattering's light times this (`AtmosphereParams::multiple_scattering`; 1 the calibrated air).
    ms_gain: f64,
}

impl Medium {
    /// `p` is held by clamp() (`Atmosphere::new`).
    fn new(p: &AtmosphereParams) -> Medium {
        let (air, haze, ozone) = (p.air as f64, p.haze as f64, p.ozone as f64);
        let strat = p.stratosphere.unwrap_or(1.0) as f64;
        let aerosol = Aerosol::of(p);
        let haze_top = p.haze_top_m.map(|top| top as f64);
        // The haze's column per unit of its density at the ground, so its optical depth is the Haze control's for any
        // profile: the exponential's scale height, or the layer plus the free troposphere over it.
        let column = haze_top.map_or(MIE_SCALE_HEIGHT, |top| top + FREE_HAZE_SHARE * FREE_HAZE_SCALE_HEIGHT);
        let mie_extinction: Spectrum = std::array::from_fn(|k| {
            haze * AEROSOL_DEPTH / column * (BAND_NM[k] / 550.0).powf(-aerosol.angstrom)
        });
        let strat_extinction: Spectrum = std::array::from_fn(|k| {
            strat * STRAT_DEPTH / STRAT_HALF_WIDTH * (BAND_NM[k] / 550.0).powf(-AEROSOL_ANGSTROM)
        });
        let cross = band_ozone_cross_sections();
        // The ground's colour spread over the bands: blue at 440 nm, green at
        // 550, red at 640, linear between and held beyond.
        let [gr, gg, gb] = p.ground_color.map(|g| g as f64);
        let ground = BAND_NM.map(|nm| {
            if nm <= 440.0 {
                gb
            } else if nm <= 550.0 {
                gb + (gg - gb) * (nm - 440.0) / 110.0
            } else if nm <= 640.0 {
                gg + (gr - gg) * (nm - 550.0) / 90.0
            } else {
                gr
            }
        });
        let to_rgb = band_to_rec709_with_cmf_5nm(&crate::spectrum::CMF_1931);
        let rayleigh_base = band_rayleigh_extinction_sea_level();
        Medium {
            aerosol,
            // First-principles molecular Rayleigh (Peck & Reeder 1972 + King factor).
            rayleigh: rayleigh_base.map(|b| air * b),
            mie_scattering: std::array::from_fn(|k| mie_extinction[k] * aerosol.albedo[k]),
            mie_extinction,
            strat_scattering: strat_extinction.map(|e| e * AEROSOL_ALBEDO),
            strat_extinction,
            ozone: cross.map(|c| c * OZONE_PEAK_DENSITY * ozone),
            ground,
            to_rgb,
            ms_gain: p.multiple_scattering.unwrap_or(1.0) as f64,
            haze_top,
            blue_limit: blue_limit(&to_rgb),
        }
    }

    /// The relative densities over a straight step `ds` long centred at radius `r`, its direction at cosine `mu` to
    /// the vertical there: the air's, the ozone's and the stratosphere's haze at the centre (`densities`), and the
    /// low haze's from its profile. A boundary layer's even haze counts the share of the step under its top exactly
    /// (`share_inside`), so a march of a few long steps keeps the layer's sharp top and its column; the free
    /// troposphere's thin haze over it is read at the centre; `with_layer` false leaves the layer's even haze out (the
    /// depth table takes it along each lookup's ray instead). Without a layer it is `densities` at the centre, bit for
    /// bit.
    fn densities_over(&self, r: f64, mu: f64, ds: f64, with_layer: bool) -> Densities {
        let mut d = densities(r - PLANET_RADIUS);
        if let Some(top) = self.haze_top {
            let over = (r - PLANET_RADIUS - top).max(0.0);
            let even = if with_layer { (1.0 - FREE_HAZE_SHARE) * share_inside(r, mu, ds, PLANET_RADIUS + top) } else { 0.0 };
            d[1] = even + FREE_HAZE_SHARE * (-over / FREE_HAZE_SCALE_HEIGHT).exp();
        }
        d
    }

    /// Per-band extinction for (air, haze, ozone, stratospheric haze)
    /// densities: a coefficient per metre for point densities, an optical
    /// depth for integrated ones.
    fn extinction(&self, d: Densities) -> Spectrum {
        std::array::from_fn(|k| {
            self.rayleigh[k] * d[0] + self.mie_extinction[k] * d[1] + self.ozone[k] * d[2] + self.strat_extinction[k] * d[3]
        })
    }

    /// Builds the decoupled `OpticalMedium` consumed by `atmosphere_transport`.
    fn to_optical_medium(&self) -> OpticalMedium {
        OpticalMedium {
            rayleigh_ext: self.rayleigh,
            aerosol_ext: self.mie_extinction,
            aerosol_sca: self.mie_scattering,
            strat_ext: self.strat_extinction,
            strat_sca: self.strat_scattering,
            ozone_ext: self.ozone,
            ground_albedo: self.ground,
            multi_scatter_gain: self.ms_gain,
        }
    }

    fn rgb(&self, s: &Spectrum) -> Vec3f {
        gamut_floor(self.light_rgb(s))
    }

    /// The colour of one light, `rgb_raw` drawn inside Rec.709 where its blue falls short (`compress_blue`): what a
    /// camera records of it. A light reddened by more than about 20 air masses (a sun under 2 degrees, the haze's light
    /// round it) lies outside Rec.709 and its blue comes out negative, -0.18 of the green for a 1 degree sun; a camera
    /// records such a light inside, with a little blue (zwartkops sunset's unclipped 1 degree disc: b/g 0.13, b/r
    /// 0.032; its aureole 0.5-2 degrees out b/r 0.026-0.042). Lights are drawn in one by one before they are mixed
    /// (the sky-view table's planes, the sun): summed first, the reddened light's negative blue took the blue of the
    /// sky's other light with it, and within 4 degrees of a low sun the glow had none.
    fn light_rgb(&self, s: &Spectrum) -> Vec3f {
        compress_blue(self.rgb_raw(s), self.blue_limit)
    }

    /// `rgb` as the matching functions give it, without the gamut's handling: linear in the spectrum, so a sum of
    /// these is the sum's, and a reddened light's blue below zero.
    fn rgb_raw(&self, s: &Spectrum) -> Vec3f {
        let c: [f64; 3] = std::array::from_fn(|c| {
            let mut sum = 0.0;
            for k in 0..BANDS {
                sum += self.to_rgb[c][k] * s[k];
            }
            sum * SUN_IRRADIANCE as f64
        });
        vec3f(c[0] as f32, c[1] as f32, c[2] as f32)
    }
}

impl DensityModel for Medium {
    fn sample_segment(&self, r: f64, mu: f64, ds: f64, include_mixed_layer: bool) -> SpeciesDensities {
        self.densities_over(r, mu, ds, include_mixed_layer)
    }

    fn mixed_layer(&self) -> Option<(f64, f64)> {
        self.haze_top.map(|top| (PLANET_RADIUS + top, 1.0 - FREE_HAZE_SHARE))
    }
}

/// Relative densities: air, haze, ozone and the stratosphere's haze.
type Densities = SpeciesDensities;

/// Relative densities at `height` metres above the ground.
fn densities(height: f64) -> Densities {
    let h = height.max(0.0);
    const MESOSPHERE_FLOOR: f64 = TOP_RADIUS - PLANET_RADIUS;
    let air = if h > MESOSPHERE_FLOOR {
        MESOSPHERE_DENSITY * (-(h - MESOSPHERE_FLOOR) / MESOSPHERE_SCALE_HEIGHT).exp()
    } else {
        (-h / RAYLEIGH_SCALE_HEIGHT).exp()
    };
    [
        air,
        (-h / MIE_SCALE_HEIGHT).exp(),
        (1.0 - (h - OZONE_PEAK_HEIGHT).abs() / OZONE_HALF_WIDTH).max(0.0),
        (1.0 - (h - STRAT_PEAK_HEIGHT).abs() / STRAT_HALF_WIDTH).max(0.0),
    ]
}

/// Exact fraction of a straight segment `ds` long centred at `(r, mu)` inside sphere `rb`.
#[inline]
fn share_inside(r: f64, mu: f64, ds: f64, rb: f64) -> f64 {
    SHELL.segment_chord_inside(r, mu, ds, rb)
}

/// Cancellation-free distance from radius `r` along `mu` to the dense top.
#[inline]
fn distance_to_top(r: f64, mu: f64) -> f64 {
    SHELL.dist_to_dense_top(r, mu)
}

/// Cancellation-free distance from radius `r` along `mu` to the ground.
#[inline]
fn distance_to_ground(r: f64, mu: f64) -> f64 {
    SHELL.dist_to_surface(r, mu)
}

/// Midpoint and length of segment `i` of `n` over `length`, spaced
/// quadratically: samples crowd the start of the ray, where the air is
/// densest for every ray that starts low.
fn segment(i: usize, n: usize, length: f64) -> (f64, f64) {
    let u0 = i as f64 / n as f64;
    let u1 = (i + 1) as f64 / n as f64;
    let t0 = length * u0 * u0;
    let t1 = length * u1 * u1;
    (0.5 * (t0 + t1), t1 - t0)
}

/// Integrated densities in metres from radius `r` along `mu` to space using
/// composite 2-point Gauss-Legendre quadrature, or None when the ground blocks.
fn column_depth(medium: &Medium, r: f64, mu: f64, steps: usize) -> Option<Densities> {
    atmosphere_transport::integrate_optical_column(&SHELL, medium, r, mu, steps, true, true)
}

/// Spectral transmittance from the viewer `height` metres up to space along `dir`; zero when the ground is in the
/// way.
fn exact_transmittance(medium: &Medium, dir: Vec3f, height: f64) -> Spectrum {
    let length = dir.length();
    if length.is_nan() || length <= 0.0 {
        return [0.0; BANDS];
    }
    let mu = (dir.y / length).clamp(-1.0, 1.0) as f64;
    match column_depth(medium, PLANET_RADIUS + height, mu, EXACT_STEPS) {
        Some(column) => medium.extinction(column).map(|e| (-e).exp()),
        None => [0.0; BANDS],
    }
}

/// Spectral transmittance from the viewer to space along the ray seen at apparent elevation `e` (radians), bent on
/// its way as the air bends it (Bouguer): its curvature is the refractivity's fall with height across it, REFRACTIVITY
/// at the ground over the air's scale height, times the air's density. Near the horizon the bent ray stays lower than
/// the straight one along `e`, so it crosses more air, and the light seen there is that of the sun's lower limb, which
/// the straight ray along its true direction (below the horizon, into the ground) cannot carry: a sun on the horizon
/// crosses about 38 air masses (Kasten & Young 1989). Zero when the ray meets the ground. Away from the horizon it is
/// `exact_transmittance` along the same direction to a few parts in ten thousand.
fn refracted_transmittance(medium: &Medium, e: f64) -> Spectrum {
    refracted_transmittance_from(medium, e, VIEWER_HEIGHT)
}

/// [`refracted_transmittance`] from `height` metres above the ground (the viewer's own height or more; the far
/// ground's own, 0, for its light, `aerial::ground_light`).
fn refracted_transmittance_from(medium: &Medium, e: f64, height: f64) -> Spectrum {
    const STEPS: usize = 128;
    let r0 = PLANET_RADIUS + height.max(0.0);
    // the bent ray is a little longer than the straight one to the top
    let length = 1.1 * distance_to_top(r0, e.sin().clamp(-1.0, 1.0));
    let (mut p, mut v) = ([0.0f64, r0], [e.cos(), e.sin()]);
    let mut depth = [0.0f64; 4];
    for i in 0..STEPS {
        let (_, ds) = segment(i, STEPS, length);
        let q = [p[0] + v[0] * 0.5 * ds, p[1] + v[1] * 0.5 * ds];
        let r = (q[0] * q[0] + q[1] * q[1]).sqrt();
        if r < PLANET_RADIUS {
            return [0.0; BANDS];
        }
        if r > TOP_RADIUS {
            break;
        }
        let d = medium.densities_over(r, (q[0] * v[0] + q[1] * v[1]) / r, ds, true);
        for (acc, x) in depth.iter_mut().zip(d) {
            *acc += x * ds;
        }
        // Turn toward the denser air below: the refractive index's gradient across the ray.
        let up = [q[0] / r, q[1] / r];
        let along = up[0] * v[0] + up[1] * v[1];
        let g = REFRACTIVITY / RAYLEIGH_SCALE_HEIGHT * d[0] * ds;
        v = [v[0] - g * (up[0] - along * v[0]), v[1] - g * (up[1] - along * v[1])];
        let n = (v[0] * v[0] + v[1] * v[1]).sqrt();
        v = [v[0] / n, v[1] / n];
        p = [q[0] + v[0] * 0.5 * ds, q[1] + v[1] * 0.5 * ds];
    }
    medium.extinction(depth).map(|x| (-x).exp())
}

/// How far the air's refraction lifts what is seen at apparent elevation `e` (radians), in radians: Bennett's formula
/// (1982, Journal of Navigation 35, 255), R = cot(h + 7.31 / (h + 4.4)) arcminutes with h the apparent elevation in
/// degrees, for 1010 hPa and 10 C: 34.5' on the horizon, 9.9' at 5 deg, 1.7' at 30 deg, 0 at the zenith. Below the
/// horizon, where nothing is seen and the formula runs away, it holds the horizon's value.
pub fn refraction(e: f32) -> f32 {
    let h = e.to_degrees().clamp(0.0, 90.0);
    let arcmin = 1.0 / (h + 7.31 / (h + 4.4)).to_radians().tan();
    (arcmin.max(0.0) / 60.0).to_radians()
}

/// The apparent elevation of what is at true elevation `e` (radians): `refraction`'s inverse, a + refraction(a) = e
/// solved by fixed point (refraction's slope stays under a quarter, so eight steps leave a part in 10^5).
pub fn apparent_elevation(e: f32) -> f32 {
    let mut a = e;
    for _ in 0..8 {
        a = e + refraction(a);
    }
    a
}

/// `v` as a unit vector that `normalize` leaves bit for bit as it is, nudged by at most one unit in the last place per
/// component when it must be: the clouds' layers normalise the sun's direction they are given and a cloud stack
/// normalises it once more before its layers do, and their noise is read along it, so a direction normalising does not
/// settle would light the same layer two ways (1e-5 apart).
fn settled_unit(v: Vec3f) -> Vec3f {
    let v = v.normalize();
    if v.normalize() == v {
        return v;
    }
    let nudge = |x: f32, k: i32| if k == 0 || x == 0.0 { x } else { f32::from_bits((x.to_bits() as i32 + k) as u32) };
    for kx in -1..=1 {
        for ky in -1..=1 {
            for kz in -1..=1 {
                let c = vec3f(nudge(v.x, kx), nudge(v.y, ky), nudge(v.z, kz));
                if c.normalize() == c {
                    return c;
                }
            }
        }
    }
    v
}

/// Unit `d` (unit length) turned in its own vertical plane to elevation `e` (radians), its azimuth kept; straight
/// up or down stays as it is.
fn at_elevation(d: Vec3f, e: f32) -> Vec3f {
    let h = (d.x * d.x + d.z * d.z).sqrt();
    if !(h > 1.0e-6) {
        return d;
    }
    let (s, c) = e.sin_cos();
    vec3f(d.x / h * c, s, d.z / h * c)
}

/// Where what is seen along unit `d` truly is: `d` lowered by the refraction at its elevation.
pub fn unrefracted(d: Vec3f) -> Vec3f {
    let e = d.y.clamp(-1.0, 1.0).asin();
    at_elevation(d, e - refraction(e))
}

/// Precomputed transmittance lookup table delegating to `atmosphere_transport::TransmittanceLut`
/// (composite 2-point Gauss-Legendre optical depth, analytic mixed-layer chord, linear
/// limb-darkened solar penumbra, and mesosphere re-entry).
struct DepthTable {
    inner: TransmittanceLut,
}

impl DepthTable {
    fn new(medium: &Medium) -> DepthTable {
        let opt = medium.to_optical_medium();
        let cfg = TransmittanceLutConfig {
            height_samples: DEPTH_HEIGHTS,
            angle_samples: DEPTH_ANGLES,
            column_segments: DEPTH_STEPS,
            penumbra: LimbPenumbraConfig {
                angular_radius_rad: SUN_ANGULAR_RADIUS,
                limb_darkening: PENUMBRA_LIMB,
                strip_count: PENUMBRA_NODES,
                blend_start_radii: PENUMBRA_BLEND,
                blend_end_radii: PENUMBRA_REACH,
            },
        };
        DepthTable {
            inner: TransmittanceLut::build(&SHELL, medium, &opt, &cfg),
        }
    }
}

fn rayleigh_phase(nu: f64) -> f64 {
    spectral_core::rayleigh_phase(nu)
}

/// The low haze's kind (`AtmosphereParams::aerosol`): how its extinction falls with wavelength (the Angstrom exponent),
/// how much of what it takes out it scatters (its single-scattering albedo, per band), and its phase: a broad forward
/// lobe, a narrow peak round the sun (its diffraction) and, for all but the calibrated continental haze, a small
/// backward lobe (real particles' phase rises again toward the antisolar point, which lights the Belt of Venus).
/// The optical depth is the Haze control's for every kind. The stratosphere's thin haze is never of the kind: it
/// keeps the continental's (`STRAT_DEPTH`). The kinds' numbers are AERONET's climatology (Dubovik et
/// al. 2002, "Variability of absorption and optical properties of key aerosol types observed in worldwide
/// locations", J. Atmos. Sci. 59): urban-industrial absorbs (albedo 0.85-0.9), sea salt barely (0.98) and has a low
/// Angstrom exponent (0.3-0.8), desert dust absorbs blue (0.92 at 440 nm, 0.97 at 670 nm, its iron oxides) with an
/// exponent near 0.2-0.5, and the larger particles of salt and dust scatter further forward (g 0.72-0.75).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Aerosol {
    angstrom: f64,
    albedo: Spectrum,
    g_broad: f64,
    g_peak: f64,
    peak_share: f64,
    g_back: f64,
    back_share: f64,
    /// The isotropic share its phase gains (`AtmosphereParams::haze_multiple_scattering` over 4 pi; 0 none).
    iso: f64,
}

impl Aerosol {
    fn named(name: &str) -> Aerosol {
        let flat = |a: f64| [a; BANDS];
        match name {
            "maritime" => Aerosol { angstrom: 0.5, albedo: flat(0.985), g_broad: 0.72, g_peak: 0.96, peak_share: 0.3, g_back: -0.4, back_share: 0.04, iso: 0.0 },
            "urban" => Aerosol { angstrom: 1.6, albedo: flat(0.86), g_broad: 0.62, g_peak: 0.95, peak_share: 0.2, g_back: -0.3, back_share: 0.03, iso: 0.0 },
            // (400..680 nm in 40 nm bands: the dust's iron oxides take the blue)
            "desert" => Aerosol {
                angstrom: 0.3,
                albedo: [0.88, 0.91, 0.935, 0.95, 0.96, 0.967, 0.97, 0.972],
                g_broad: 0.73,
                g_peak: 0.96,
                peak_share: 0.3,
                g_back: -0.4,
                back_share: 0.05,
                iso: 0.0,
            },
            // continental: the haze the sky was calibrated with, unchanged
            _ => Aerosol {
                angstrom: AEROSOL_ANGSTROM,
                albedo: flat(AEROSOL_ALBEDO),
                g_broad: MIE_G_BROAD,
                g_peak: MIE_G_PEAK,
                peak_share: MIE_PEAK_SHARE,
                g_back: 0.0,
                back_share: 0.0,
                iso: 0.0,
            },
        }
    }

    /// The low haze of `p`: its kind (`AtmosphereParams::aerosol`) with its multiple scattering's isotropic share
    /// (`AtmosphereParams::haze_multiple_scattering`; None none, the kind as named, bit for bit).
    fn of(p: &AtmosphereParams) -> Aerosol {
        let kind = Aerosol::named(p.aerosol.as_deref().unwrap_or("continental"));
        match p.haze_multiple_scattering {
            Some(gain) if gain > 0.0 => Aerosol { iso: gain as f64 / (4.0 * std::f64::consts::PI), ..kind },
            _ => kind,
        }
    }

    /// The haze's phase at view-sun cosine `nu`: the broad lobe, the narrow peak, the backward lobe and the isotropic share.
    fn phase(&self, nu: f64) -> f64 {
        let lobes = aerosol_phase(nu, self.g_broad, self.g_peak, self.peak_share, self.g_back, self.back_share);
        if self.iso > 0.0 {
            lobes + self.iso
        } else {
            lobes
        }
    }
}

/// Multiple-scattering isotropic field wrapping `atmosphere_transport::MultiOrderField`
/// (energy-conserving Neumann series, adaptive twilight Fibonacci quadrature, Fritsch-Butland
/// monotone cubic log-space interpolation).
struct MultiScatter {
    inner: MultiOrderField,
}

impl MultiScatter {
    fn new(medium: &Medium, table: &DepthTable, sun_sin: f64) -> MultiScatter {
        let opt = medium.to_optical_medium();
        let cfg = MultiOrderConfig {
            height_samples: MS_HEIGHTS,
            coarse_angle_samples: MS_ANGLES,
            dense_angle_samples: MS_READ_ANGLES,
            angle_reach_rad: MS_ANGLE_REACH_DEG.to_radians(),
            dense_ray_steps: MS_STEPS,
            outer_ray_steps: MESOSPHERE_STEPS,
            base_directions: MS_DIRS,
            twilight_directions: MS_DEEP_DIRS,
            twilight_blend_start_rad: MS_DEEP_FROM_DEG.to_radians(),
            twilight_blend_end_rad: MS_DEEP_TO_DEG.to_radians(),
            log_floor: PSI_FLOOR,
        };
        MultiScatter {
            inner: MultiOrderField::build(&SHELL, medium, &opt, &table.inner, sun_sin, &cfg),
        }
    }
}

/// `compress_blue` leaves a light whose blue lies BLUE_THRESHOLD of the way or less from its largest channel down to
/// zero as it is, and draws the blue of those beyond it in along the reference gamut compression's curve (Academy,
/// ACES 1.3, 2021, "Reference Gamut Compression": its yellow threshold and power), so the farthest light the bands can
/// carry (`blue_limit`) lands on the gamut's edge and none stays outside. A camera records light outside its gamut that
/// way, inside with a little blue, not cut to none: the photos' 1 degree sun and its aureole keep 2.6-4.2 % of their
/// red (`Medium::light_rgb`), the curve gives the model's 1 degree sun 2.9 %. The calibrated sky stays as it was: from
/// 85 to 7 degrees the haze's and the air's light keep their blue over 15 % of their red (at most 0.85 of the way; the
/// sun at 7 degrees 0.79), and only the stratosphere's faint light along the horizon, reddened across the whole air, is
/// drawn in (the sky moves by under 0.01 % in luminance, 0.34 % in blue).
const BLUE_THRESHOLD: f32 = 0.88;
const BLUE_POWER: f32 = 1.2;

/// How far below zero, in parts of its largest channel, the blue of the farthest light the bands can carry falls (the
/// distance `compress_blue` measures, past 1). The distance divides by the largest channel, so it is not linear in the
/// spectrum and a mix lies farther out than any band alone: band 560 alone 1.130, bands 560 and 600 at 1 : 0.484 (red
/// and green equal) 1.145. With the largest channel held at 1 the deepest blue is a linear programme over the bands'
/// amounts (red and green each at most 1), whose optimum lies on a corner: one band with its largest channel at 1, or
/// two with red and green both at 1. The farthest corner is the limit; no light the bands carry lies beyond it.
fn blue_limit(to_rgb: &[Spectrum; 3]) -> f32 {
    let [r, g, b] = to_rgb;
    let mut limit = 1.0f64;
    for j in 0..BANDS {
        let m = r[j].max(g[j]).max(b[j]);
        if m > 0.0 {
            limit = limit.max((m - b[j]) / m);
        }
        for k in j + 1..BANDS {
            // the amounts of bands j and k that put red and green both at 1
            let det = r[j] * g[k] - r[k] * g[j];
            if det == 0.0 {
                continue;
            }
            let (sj, sk) = ((g[k] - r[k]) / det, (r[j] - g[j]) / det);
            if sj >= 0.0 && sk >= 0.0 {
                limit = limit.max(1.0 - (b[j] * sj + b[k] * sk));
            }
        }
    }
    limit as f32
}

/// A light's colour with its blue drawn inside Rec.709: its distance from the largest channel, d = (max - b) / max (1
/// on the gamut's edge, past it outside), left alone up to BLUE_THRESHOLD and compressed beyond it so `limit` lands
/// on 1 (`BLUE_THRESHOLD`). A 1 degree sun's light (d 1.03) keeps a blue of 2.9 % of its red; red and green, and any
/// light whose blue is not short, are left as they are.
fn compress_blue(c: Vec3f, limit: f32) -> Vec3f {
    let m = c.x.max(c.y).max(c.z);
    if !(m > 0.0) {
        return c;
    }
    let d = (m - c.z) / m;
    let (t, p) = (BLUE_THRESHOLD, BLUE_POWER);
    if !(d > t) || !(limit > 1.0) {
        return c;
    }
    // the curve's scale, so that `limit` lands on the edge
    let scale = (limit - t) / (((1.0 - t) / (limit - t)).powf(-p) - 1.0).powf(1.0 / p);
    let x = (d - t) / scale;
    let d = t + scale * x / (1.0 + x.powf(p)).powf(1.0 / p);
    vec3f(c.x, c.y, m * (1.0 - d))
}

/// A colour held inside Rec.709: a channel that falls below a millionth of the colour's sum (a deeply reddened
/// spectrum's blue, through the matching functions' negative lobes) is held there, never exactly 0, which a light's
/// colour is divided by.
fn gamut_floor(c: Vec3f) -> Vec3f {
    let floor = 1.0e-6 * (c.x.max(0.0) + c.y.max(0.0) + c.z.max(0.0));
    vec3f(c.x.max(floor), c.y.max(floor), c.z.max(floor))
}

/// The sky-view table wrapping `atmosphere_transport::PhaseFreeSkyTable` (LUT_HEIGHT rows of
/// LUT_WIDTH texels, row 0 at the horizon, four phase-independent planes in linear Rec.709).
/// A lookup reads the planes bilinearly and applies the exact phase for its own direction, then
/// the gamut floor, so narrow solar forward-scattering peaks stay sharp at any map width.
struct SkyLut {
    /// The low haze's kind, whose phase a lookup applies to its plane.
    aerosol: Aerosol,
    /// The kind whose phase the stratosphere's plane takes: the continental (sulphate) whatever the low haze's. None
    /// when the low haze is of that kind too, so one phase serves both planes.
    strat_aerosol: Option<Aerosol>,
    table: PhaseFreeSkyTable,
}

impl SkyLut {
    /// The sky at relative azimuth `phi` (0..pi from the sun) and elevation `elevation` (0..pi/2), the sun at
    /// elevation sine `sun_sin`, cosine `sun_cos`.
    fn at(&self, phi: f32, elevation: f32, sun_sin: f32, sun_cos: f32) -> Vec3f {
        let [air, haze, strat, multi] = self.table.sample_upper_planes(phi, elevation);
        let el = elevation.clamp(0.0, std::f32::consts::FRAC_PI_2);
        let nu = (el.cos() * sun_cos * phi.cos() + el.sin() * sun_sin).clamp(-1.0, 1.0) as f64;
        let haze_phase = self.aerosol.phase(nu) as f32;
        let strat_phase = self.strat_aerosol.as_ref().map_or(haze_phase, |kind| kind.phase(nu) as f32);
        let v = |c: [f32; 3]| vec3f(c[0], c[1], c[2]);
        gamut_floor(
            v(air) * rayleigh_phase(nu) as f32
                + v(haze) * haze_phase
                + v(strat) * strat_phase
                + v(multi),
        )
    }

    /// Every plane times `k` per channel (`Atmosphere::lifted`, `Atmosphere::with_star`): the sky `at` reads is k
    /// times as bright, the phases and the gamut floor being linear in it.
    fn scale(&mut self, k: Vec3f) {
        self.table.scale([k.x, k.y, k.z]);
    }
}

fn build_sky_lut_from(medium: &Medium, table: &DepthTable, sun_sin: f64, multi: &MultiScatter, r0: f64) -> SkyLut {
    let continental = Aerosol::named("continental");
    let opt = medium.to_optical_medium();
    let built = PhaseFreeSkyTable::build_upper_hemisphere(
        &SHELL,
        medium,
        &opt,
        &table.inner,
        &multi.inner,
        r0,
        sun_sin,
        LUT_WIDTH,
        LUT_HEIGHT,
        VIEW_STEPS,
        MESOSPHERE_STEPS,
        |s| {
            let v = medium.light_rgb(s);
            [v.x, v.y, v.z]
        },
    );
    SkyLut {
        aerosol: medium.aerosol,
        strat_aerosol: (medium.aerosol != continental).then_some(continental),
        table: built,
    }
}

/// Mean radiance of the upper hemisphere, and the irradiance it puts on a
/// level surface, both from the table (the disc is not part of the sky).
fn hemisphere_integrals(sky: &dyn Fn(f32, f32) -> Vec3f) -> (Vec3f, Vec3f) {
    const ROWS: usize = 32;
    const COLUMNS: usize = 32;
    let d_el = std::f32::consts::FRAC_PI_2 / ROWS as f32;
    let d_phi = std::f32::consts::PI / COLUMNS as f32;
    let mut radiance_sum = Vec3f::default();
    let mut irradiance = Vec3f::default();
    for j in 0..ROWS {
        let el = (j as f32 + 0.5) * d_el;
        // Solid angle of the cell, doubled for the mirrored half of the sky.
        let d_omega = 2.0 * el.cos() * d_el * d_phi;
        for i in 0..COLUMNS {
            let c = sky((i as f32 + 0.5) * d_phi, el);
            radiance_sum += c * d_omega;
            irradiance += c * (d_omega * el.sin());
        }
    }
    (radiance_sum * (1.0 / (2.0 * std::f32::consts::PI)), irradiance)
}

/// The sun's disc as `Atmosphere::sun_disc` draws it ([`Atmosphere::disc_look`]), for a viewer that draws it itself:
/// its radiance along a direction is [`Self::at`], cut at the horizon.
///
/// The disc is round where the sun truly is and is seen through the air's refraction ([`refraction`]): a direction
/// seen at apparent elevation e comes from e - refraction(e), so the disc is lifted (34' on the horizon) and
/// flattened, its lower limb lifted more than its upper one. Its light as seen stays the key's (`sun_disc_look`). Each
/// part is coloured by the air its own light crosses (`rows`), so at sunset the
/// lower limb is redder and dimmer than the upper, and the limb is darker and redder than the centre (Neckel & Labs
/// 1994, `limb`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunDiscLook {
    /// The disc's centre as seen, unit length: the sun's direction lifted by the refraction.
    pub dir: Vec3f,
    /// Its angular radius in radians, where the sun truly is: the soft edge is `softness` x radius wide, centred on it.
    pub radius: f32,
    pub softness: f32,
    /// Limb darkening per channel: sum_i limb[i] x mu^i, 1 at the centre, with mu = sqrt(1 - (theta / outer)^2) and
    /// theta the true angle from the centre ([`Self::theta`]).
    pub limb: [Vec3f; DISC_LIMB_TERMS],
    /// The radiance where the limb darkening is 1 at DISC_ROWS apparent elevations evenly from `rows_from` to
    /// `rows_to` (radians, the part of the disc above the horizon), each lit through the air its light crosses
    /// (`refracted_transmittance`); between rows the logarithm is interpolated, beyond them the end row holds.
    pub rows: [Vec3f; DISC_ROWS],
    pub rows_from: f32,
    pub rows_to: f32,
}

impl SunDiscLook {
    /// The disc's outer edge, soft edge included: radius x (1 + softness / 2).
    pub fn outer(&self) -> f32 {
        self.radius * (1.0 + 0.5 * self.softness)
    }

    /// The true angle (radians) between what is seen along unit `d` and the disc's centre: both taken back down
    /// through the refraction ([`unrefracted`]), from the chord, which stays exact for a fraction of a degree.
    pub fn theta(&self, d: Vec3f) -> f32 {
        let chord = (unrefracted(d) - unrefracted(self.dir.normalize())).length();
        2.0 * (0.5 * chord).min(1.0).asin()
    }

    /// The disc's shape at true angle `theta` from its centre, per channel: a smoothstep edge `softness` x radius wide
    /// round the radius, box-filtered over `w` more (a viewer's pixel; 0 for none), times the limb darkening.
    pub fn profile(&self, theta: f32, w: f32) -> Vec3f {
        let outer = self.outer();
        if !(outer > 0.0) || theta >= outer + w {
            return Vec3f::default();
        }
        let inner = self.radius * (1.0 - 0.5 * self.softness);
        let edge = if outer - inner + w > 1.0e-9 { 1.0 - smoothstep(inner - 0.5 * w, outer + 0.5 * w, theta) } else { 1.0 };
        let x = (theta / outer).min(1.0);
        let mu = (1.0 - x * x).max(0.0).sqrt();
        let mut limb = self.limb[DISC_LIMB_TERMS - 1];
        for i in (0..DISC_LIMB_TERMS - 1).rev() {
            limb = limb * mu + self.limb[i];
        }
        vec3f(limb.x.max(0.0), limb.y.max(0.0), limb.z.max(0.0)) * edge
    }

    /// The radiance where the limb darkening is 1 at apparent elevation `e` (radians): `rows`, their logarithm
    /// interpolated.
    pub fn row(&self, e: f32) -> Vec3f {
        let span = self.rows_to - self.rows_from;
        let u = if span > 0.0 { ((e - self.rows_from) / span).clamp(0.0, 1.0) } else { 0.0 };
        let f = u * (DISC_ROWS - 1) as f32;
        let i = (f as usize).min(DISC_ROWS - 2);
        let t = f - i as f32;
        let (a, b) = (self.rows[i], self.rows[i + 1]);
        let mix = |a: f32, b: f32| if a > 0.0 && b > 0.0 { (a.ln() + (b.ln() - a.ln()) * t).exp() } else { a + (b - a) * t };
        vec3f(mix(a.x, b.x), mix(a.y, b.y), mix(a.z, b.z))
    }

    /// The disc's radiance along unit `d`, without the horizon's cut.
    pub fn at(&self, d: Vec3f) -> Vec3f {
        let theta = self.theta(d);
        if !(theta < self.outer()) {
            return Vec3f::default();
        }
        self.row(d.y.clamp(-1.0, 1.0).asin()) * self.profile(theta, 0.0)
    }

    /// The disc's light: its radiance summed over the whole disc where the sun truly is (no horizon, the flattening
    /// left out), each part at the colour it is seen in. Over a sun high in the sky it is the sun's irradiance.
    pub fn light(&self) -> Vec3f {
        self.light_over(false)
    }

    /// The disc's radiance summed over the whole disc (no horizon), each part at the colour it is seen in: where the
    /// sun truly is, or (`seen`) as it is seen, flattened by the refraction (each part's solid angle times
    /// d(seen elevation) / d(true elevation) and the ratio of their cosines).
    fn light_over(&self, seen: bool) -> Vec3f {
        const RINGS: usize = 96;
        const ANGLES: usize = 16;
        let outer = self.outer();
        if !(outer > 0.0) {
            return Vec3f::default();
        }
        let centre = unrefracted(self.dir.normalize());
        let side = if centre.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let right = Vec3f::cross(centre, side).normalize();
        let up = Vec3f::cross(right, centre);
        let dt = outer / RINGS as f32;
        let dphi = std::f32::consts::TAU / ANGLES as f32;
        let mut sum = Vec3f::default();
        for i in 0..RINGS {
            let theta = (i as f32 + 0.5) * dt;
            let shape = self.profile(theta, 0.0) * (theta.sin() * dt * dphi);
            for j in 0..ANGLES {
                let phi = (j as f32 + 0.5) * dphi;
                let p = centre * theta.cos() + (right * phi.cos() + up * phi.sin()) * theta.sin();
                let e = p.y.clamp(-1.0, 1.0).asin();
                let a = apparent_elevation(e);
                let squeeze = if seen {
                    // a = e + refraction(a): da / de = 1 / (1 - refraction'(a))
                    const H: f32 = 1.0e-4;
                    let slope = (refraction(a + H) - refraction(a - H)) / (2.0 * H);
                    a.cos() / (e.cos().max(1.0e-6) * (1.0 - slope))
                } else {
                    1.0
                };
                sum += self.row(a) * shape * squeeze;
            }
        }
        sum
    }
}

/// The sun's disc for the sun at unit `sun`, `radius` radians wide with a soft edge `softness` x radius wide
/// ([`SunDiscLook`]), its light as it is seen `irradiance` (the key's, `Atmosphere::sun_irradiance`) at every size,
/// softness and elevation: the rows keep their colours relative to one another (the lower limb redder) and are
/// scaled together per channel. Near the horizon the key's straight path toward the true sun crosses more air than
/// the bent path the disc is seen along, so there the scale dims the disc to the key. `horizon` is the elevation the
/// disc is cut at (`Atmosphere::horizon_dip`, 0 or below) and `height` the viewer's height its light is seen from
/// (None: the calibrated VIEWER_HEIGHT), so a sun under level seen from a height has rows lit through its own air.
/// `limb`, when given, is the disc's limb darkening per channel in place of the Sun's (a star's, `Atmosphere::with_star`).
fn sun_disc_look(medium: &Medium, sun: Vec3f, radius: f32, softness: f32, irradiance: Vec3f, horizon: f32, height: Option<f64>, limb: Option<&[Vec3f; DISC_LIMB_TERMS]>) -> SunDiscLook {
    let through = |e: f64| match height {
        Some(h) => refracted_transmittance_from(medium, e, h),
        None => refracted_transmittance(medium, e),
    };
    let outer = radius * (1.0 + 0.5 * softness);
    let e = sun.y.clamp(-1.0, 1.0).asin();
    let seen = apparent_elevation(e);
    let dir = settled_unit(at_elevation(sun, seen));
    // the rows span the part of the disc above the horizon
    let top = apparent_elevation(e + outer);
    let bottom = apparent_elevation(e - outer).max(horizon).min(top);
    // Each channel's limb darkening: the bands' (Neckel & Labs 1994) weighted by what each band brings the channel
    // in the light of the disc's centre.
    let centre = through(seen.max(bottom).min(top) as f64);
    let lit = centre.iter().any(|t| *t > 0.0);
    let star = limb;
    let limb: [Vec3f; DISC_LIMB_TERMS] = std::array::from_fn(|i| {
        if let Some(star) = star {
            return star[i];
        }
        let c: [f32; 3] = std::array::from_fn(|c| {
            let (mut sum, mut weight) = (0.0f64, 0.0f64);
            for k in 0..BANDS {
                let w = medium.to_rgb[c][k].max(0.0) * if lit { centre[k] } else { 1.0 };
                let um = BAND_NM[k] / 1000.0;
                let [a, b, cc] = LIMB_NL94[i];
                sum += w * (a + b / um + cc / um.powi(5));
                weight += w;
            }
            if weight > 0.0 {
                (sum / weight) as f32
            } else if i == 0 {
                1.0
            } else {
                0.0
            }
        });
        vec3f(c[0], c[1], c[2])
    });
    let mut look = SunDiscLook { dir, radius, softness, limb, rows: [Vec3f::all(1.0); DISC_ROWS], rows_from: bottom, rows_to: top };
    look.rows = std::array::from_fn(|j| {
        let el = bottom + (top - bottom) * j as f32 / (DISC_ROWS - 1) as f32;
        let c = medium.rgb(&through(el as f64));
        // (kept above 0 so the rows' logarithm is finite; a row the ground hides is black to the eye)
        vec3f(c.x.max(1.0e-30), c.y.max(1.0e-30), c.z.max(1.0e-30))
    });
    // The disc's light as it is seen, made the key's.
    let seen = look.light_over(true);
    let scale = |want: f32, got: f32| if got > 0.0 && (want / got).is_finite() { (want / got).max(0.0) } else { 0.0 };
    let scale = vec3f(scale(irradiance.x, seen.x), scale(irradiance.y, seen.y), scale(irradiance.z, seen.z));
    look.rows = look.rows.map(|row| {
        let c = row * scale;
        vec3f(c.x.max(1.0e-30), c.y.max(1.0e-30), c.z.max(1.0e-30))
    });
    look
}

use crate::patterns::smooth as smoothstep;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dir_from_az_el;
    use crate::sky::{luminance, noaa_solar_position, SkyDate};

    fn atmo_at(elevation_deg: f32, azimuth_deg: f32) -> Atmosphere {
        Atmosphere::new(
            dir_from_az_el(azimuth_deg, elevation_deg),
            &AtmosphereParams::default(),
            &SunDiscParams::default(),
        )
    }

    fn blue_over_red(c: Vec3f) -> f32 {
        c.z / c.x.max(1.0e-12)
    }

    fn red_over_blue(c: Vec3f) -> f32 {
        c.x / c.z.max(1.0e-12)
    }

    #[test]
    fn noon_zenith_is_bluer_than_the_horizon() {
        let atmo = atmo_at(60.0, 180.0);
        let zenith = atmo.sky(vec3f(0.0, 1.0, 0.0));
        let horizon = atmo.sky(dir_from_az_el(90.0, 1.0));
        assert!(
            blue_over_red(zenith) > 1.3 * blue_over_red(horizon),
            "zenith {zenith:?} should be bluer than the horizon {horizon:?}"
        );
        // SUN_IRRADIANCE puts a clear high-sun zenith at about half a unit.
        let lum = luminance(zenith);
        assert!(lum > 0.03 && lum < 3.0, "zenith luminance {lum}");
    }

    #[test]
    fn at_sunset_the_horizon_toward_the_sun_is_redder() {
        let atmo = atmo_at(2.0, 270.0);
        let toward = atmo.sky(dir_from_az_el(280.0, 3.0));
        let away = atmo.sky(dir_from_az_el(90.0, 3.0));
        assert!(
            red_over_blue(toward) > 1.5 * red_over_blue(away),
            "toward the sun {toward:?} vs away {away:?}"
        );
    }

    #[test]
    fn the_sky_is_dark_at_astronomical_twilight() {
        let dark = atmo_at(-18.0, 270.0);
        let mut brightest = 0.0f32;
        for el in [0.0f32, 2.0, 5.0, 10.0, 20.0, 45.0, 90.0, -10.0] {
            for az in (0..360).step_by(30) {
                brightest = brightest.max(luminance(dark.sky(dir_from_az_el(az as f32, el))));
            }
        }
        assert!(brightest < 1.0e-3, "brightest direction at -18 deg: {brightest}");
        // Civil twilight still glows: the multiple-scattering term keeps the
        // zenith from going black as soon as the ground is in shadow, at the
        // measured level (Koomen et al. 1952, JOSA 42, 353: 0.06 cd/ft2 at the
        // zenith with the sun 6 deg down, 9.7e-5 in the sky's units of 6690 cd/m2).
        let civil = atmo_at(-6.0, 270.0);
        let zenith = luminance(civil.sky(vec3f(0.0, 1.0, 0.0)));
        let measured = 0.06 * 10.764 / 6690.0;
        assert!(zenith > 0.5 * measured && zenith < 2.0 * measured, "civil twilight zenith {zenith} vs {measured}");
        assert!(zenith > 10.0 * brightest, "-6 deg {zenith} vs -18 deg {brightest}");
    }

    /// Integrates `sun_disc` over a square on the tangent plane at the sun,
    /// with the gnomonic Jacobian dOmega = dx dy / (1 + x^2 + y^2)^(3/2).
    fn disc_energy(atmo: &Atmosphere, half_angle: f32) -> Vec3f {
        let c = atmo.sun_dir();
        let e1 = Vec3f::cross(c, vec3f(0.0, 1.0, 0.0)).normalize();
        let e2 = Vec3f::cross(e1, c).normalize();
        let n = 240;
        let a = half_angle.tan();
        let step = 2.0 * a / n as f32;
        let mut sum = Vec3f::default();
        for j in 0..n {
            for i in 0..n {
                let x = -a + (i as f32 + 0.5) * step;
                let y = -a + (j as f32 + 0.5) * step;
                let d = (c + e1 * x + e2 * y).normalize();
                let jacobian = 1.0 / (1.0 + x * x + y * y).powf(1.5);
                sum += atmo.sun_disc(d) * (jacobian * step * step);
            }
        }
        sum
    }

    #[test]
    fn the_disc_keeps_its_energy_when_it_grows() {
        let sun = dir_from_az_el(200.0, 45.0);
        let make = |size_deg: f32| {
            Atmosphere::new(
                sun,
                &AtmosphereParams::default(),
                &SunDiscParams { size_deg, ..SunDiscParams::default() },
            )
        };
        let small = make(0.53);
        let large = make(5.0);
        let want = luminance(small.sun_irradiance());
        // At the default softness 0.2 the soft edge reaches 1.1 x the radius;
        // integrate out to 1.3 x.
        let e_small = luminance(disc_energy(&small, (0.53f32 * 0.5 * 1.3).to_radians()));
        let e_large = luminance(disc_energy(&large, (5.0f32 * 0.5 * 1.3).to_radians()));
        assert!((e_small / want - 1.0).abs() < 0.03, "0.53 deg disc: {e_small} vs {want}");
        assert!((e_large / want - 1.0).abs() < 0.03, "5 deg disc: {e_large} vs {want}");
        assert!((e_large / e_small - 1.0).abs() < 0.03, "{e_small} vs {e_large}");
        // A larger disc is dimmer per steradian, by about the area ratio (89).
        let ratio = luminance(small.sun_radiance()) / luminance(large.sun_radiance());
        assert!(ratio > 50.0 && ratio < 150.0, "radiance ratio {ratio}");
    }

    #[test]
    fn a_hidden_disc_still_lights_the_scene() {
        let sun = dir_from_az_el(100.0, 30.0);
        let hidden = Atmosphere::new(
            sun,
            &AtmosphereParams::default(),
            &SunDiscParams { visible: false, ..SunDiscParams::default() },
        );
        assert_eq!(hidden.sun_disc(sun), Vec3f::default());
        assert!(luminance(hidden.sun_radiance()) > 0.0);
        let shown = atmo_at(30.0, 100.0);
        let disc = luminance(shown.sun_disc(shown.sun_dir()));
        let sky = luminance(shown.sky(dir_from_az_el(100.0, 60.0)));
        assert!(disc > 1000.0 * sky, "disc {disc} vs sky {sky}");
    }

    #[test]
    fn sun_direction_matches_the_noaa_conversion() {
        let mut sun = SunParams {
            mode: "time".to_string(),
            year: 2024,
            month: 6,
            day: 21,
            hour: 13.7,
            tz_offset: 2.0,
            latitude: 52.37,
            longitude: 4.9,
            ..Default::default()
        };
        let got = sun_direction(&sun);
        // libs/render/tests/one_sun.rs's NOAA-to-engine conversion, reproduced.
        let (el, az) = noaa_solar_position(SkyDate { year: 2024, month: 6, day: 21 }, 13.7, 2.0, 52.37, 4.9);
        let (el, az) = (el.to_radians(), az.to_radians());
        let want = vec3f(el.cos() * az.sin(), el.sin(), -el.cos() * az.cos()).normalize();
        assert!((got - want).length() < 1.0e-5, "{got:?} vs {want:?}");
        // Solar noon in Amsterdam at midsummer (13:42 CEST): 61 deg up, due south (+z).
        let elevation = got.y.asin().to_degrees();
        assert!((elevation - 61.07).abs() < 0.5, "elevation {elevation}");
        assert!(got.z > 0.4 && got.x.abs() < 0.05, "{got:?}");
        // Manual mode is dir_from_az_el.
        sun.mode = "manual".to_string();
        sun.elevation_deg = 12.0;
        sun.azimuth_deg = 250.0;
        assert!((sun_direction(&sun) - dir_from_az_el(250.0, 12.0)).length() < 1.0e-6);
    }

    #[test]
    fn the_sky_is_continuous_across_the_azimuth_wrap() {
        // Sun due north: its vertical plane is also where azimuth wraps 360 -> 0.
        let atmo = atmo_at(20.0, 0.0);
        for el in [1.0f32, 10.0, 40.0] {
            let mut prev = luminance(atmo.sky(dir_from_az_el(-0.5, el)));
            for step in 0..=720 {
                let az = step as f32 * 0.5;
                let now = luminance(atmo.sky(dir_from_az_el(az, el)));
                let jump = (now - prev).abs() / prev.max(1.0e-6);
                assert!(jump < 0.08, "el {el}: jump {jump} at az {az}");
                prev = now;
            }
            // The table stores one half of a mirror-symmetric sky: both halves agree.
            for az in [10.0f32, 60.0, 135.0, 179.5] {
                let a = atmo.sky(dir_from_az_el(az, el));
                let b = atmo.sky(dir_from_az_el(360.0 - az, el));
                assert!((a - b).length() <= 1.0e-4 * a.length(), "el {el} az +-{az}: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn the_ground_takes_its_colour_and_meets_the_horizon() {
        let sun = dir_from_az_el(150.0, 35.0);
        let grey = |g: f32| {
            Atmosphere::new(
                sun,
                &AtmosphereParams { ground_color: [g, g, g], ..AtmosphereParams::default() },
                &SunDiscParams::default(),
            )
        };
        let dim = grey(0.1);
        let bright = grey(0.4);
        let down = dir_from_az_el(0.0, -45.0);
        // Four times the albedo is four times the light, and a little more:
        // the brighter ground also lights the air above it, which lights it
        // back (the multiple scattering's ground bounce).
        let ratio = luminance(bright.sky(down)) / luminance(dim.sky(down));
        assert!(ratio >= 4.0 && ratio < 4.0 * 1.05, "ground is linear in its colour, with its bounce: {ratio}");
        let sky_ratio = luminance(bright.sky_irradiance()) / luminance(dim.sky_irradiance());
        assert!(sky_ratio > 1.0 && sky_ratio < 1.2, "the bright ground lights the sky a little: {sky_ratio}");
        // No seam at the horizon: just above and just below agree.
        for az in [0.0f32, 150.0, 300.0] {
            let above = luminance(dim.sky(dir_from_az_el(az, 0.01)));
            let below = luminance(dim.sky(dir_from_az_el(az, -0.01)));
            assert!((above - below).abs() < 0.02 * above, "az {az}: {above} vs {below}");
        }
        // Looking down through the planet transmits nothing; the zenith beats a low ray.
        assert_eq!(dim.transmittance(vec3f(0.0, -1.0, 0.0)), Vec3f::default());
        let up = luminance(dim.transmittance(vec3f(0.0, 1.0, 0.0)));
        let low = luminance(dim.transmittance(dir_from_az_el(0.0, 2.0)));
        assert!(up > low && low > 0.0, "zenith {up} vs 2 deg {low}");
    }

    #[test]
    fn the_sky_stays_finite_for_any_sun() {
        for el in [-90.0f32, -30.0, -6.0, 0.0, 0.3, 10.0, 89.99, 90.0] {
            let atmo = atmo_at(el, 33.0);
            for sky_el in [-60.0f32, -1.0, 0.0, 1.0, 30.0, 90.0] {
                for az in [0.0f32, 33.0, 120.0, 213.0] {
                    let d = dir_from_az_el(az, sky_el);
                    let c = atmo.sky(d) + atmo.sun_disc(d);
                    assert!(c.is_finite() && c.x >= 0.0 && c.y >= 0.0 && c.z >= 0.0, "sun {el}, view ({az}, {sky_el}): {c:?}");
                }
            }
            assert!(atmo.ambient().is_finite() && atmo.sun_radiance().is_finite());
        }
    }

    /// Pins the numbers the module header quotes against the engine's
    /// EnvPreset and HDR-lane scales, relative to SUN_IRRADIANCE where a
    /// retune of the constant should not break them.
    #[test]
    fn the_documented_scale_holds() {
        let noon = atmo_at(90.0, 0.0);
        // Zenith transmittance in luminance: Rayleigh 0.11, haze 0.07 and
        // ozone 0.03 of optical depth in the green.
        let t = luminance(noon.sun_irradiance()) / SUN_IRRADIANCE;
        assert!(t > 0.80 && t < 0.86, "zenith transmittance {t}");
        // A white wall facing the high sun: E / pi, about 5.3 at 20.0.
        let wall = luminance(noon.sun_irradiance()) / std::f32::consts::PI;
        let want = 0.825 * SUN_IRRADIANCE / std::f32::consts::PI;
        assert!((wall / want - 1.0).abs() < 0.05, "noon white wall {wall} vs {want}");
        // The sky's light on level ground against the sun's: a clear noon's
        // 0.10-0.15 (real HDRIs and measured diffuse fractions).
        let share = luminance(noon.sky_irradiance()) / luminance(noon.sun_irradiance());
        assert!(share > 0.10 && share < 0.16, "sky / sun on level ground {share}");
        // A clear high-sun zenith, 30 deg from the sun: about half a unit.
        let high = atmo_at(60.0, 0.0);
        let zenith = luminance(high.sky(vec3f(0.0, 1.0, 0.0))) / SUN_IRRADIANCE;
        assert!(zenith > 0.015 && zenith < 0.04, "zenith / SUN_IRRADIANCE {zenith}");
        // The 0.53 deg disc: about a thousand times EnvPreset::Sunset's 300.
        let disc = luminance(noon.sun_radiance()) / SUN_IRRADIANCE;
        assert!(disc > 5.0e3 && disc < 5.0e4, "disc centre / SUN_IRRADIANCE {disc}");
    }

}

#[cfg(test)]
mod env_tests {
    use super::*;
    use crate::{rotate_y, vec, Env, HdriParams};
    use crate::sky::luminance;

    fn sky_params(elevation_deg: f32, azimuth_deg: f32) -> HdriParams {
        let mut p = HdriParams { mode: "sky".to_string(), ..Default::default() };
        p.sky.sun.mode = "manual".to_string();
        p.sky.sun.elevation_deg = elevation_deg;
        p.sky.sun.azimuth_deg = azimuth_deg;
        p
    }

    #[test]
    fn sky_mode_is_the_atmosphere_and_intensity_scales_it() {
        let p = sky_params(35.0, 120.0);
        let env = Env::new(&p);
        let atmo = Atmosphere::new(dir_from_az_el(120.0, 35.0), &p.sky.atmosphere, &p.sky.sun_disc);
        for &(az, el) in &[(0.0f32, 5.0f32), (120.0, 35.0), (300.0, 70.0), (60.0, -30.0)] {
            let d = dir_from_az_el(az, el);
            let want = atmo.sky(d) + atmo.sun_disc(d);
            let got = env.radiance(d);
            assert!(
                (got - want).length() <= 1.0e-4 * want.length().max(1.0e-3),
                "({az}, {el}): {got:?} vs {want:?}"
            );
        }
        let mut brighter = p.clone();
        brighter.intensity_ev = 1.0;
        let d = dir_from_az_el(0.0, 30.0);
        let ratio = Env::new(&brighter).radiance(d).y / env.radiance(d).y;
        assert!((ratio - 2.0).abs() < 1.0e-4, "one EV up doubles the map: {ratio}");
    }

    #[test]
    fn the_sun_is_the_key_by_day_and_gone_at_night() {
        let sun_dir = dir_from_az_el(200.0, 30.0);
        let day = Env::new(&sky_params(30.0, 200.0));
        let key = day.sun().expect("the sun is up, so it is the key");
        // The key comes from where the sun is seen (the refraction lifts it 1.7' at 30 deg).
        let atmo = Atmosphere::new(sun_dir, &AtmosphereParams::default(), &SunDiscParams::default());
        assert!((key.dir - atmo.disc_dir()).length() < 1.0e-5, "{:?}", key.dir);
        // Radiance over the cone is the sun's irradiance at the ground (1 %:
        // cos_radius is an f32 this close to 1).
        let cone = 2.0 * std::f32::consts::PI * (1.0 - key.cos_radius);
        let ratio = luminance(key.radiance * cone) / luminance(atmo.sun_irradiance());
        assert!((ratio - 1.0).abs() < 0.01, "cone irradiance ratio {ratio}");
        assert!((day.sun_dir().expect("sky mode") - sun_dir).length() < 1.0e-5);

        let night = Env::new(&sky_params(-5.0, 200.0));
        assert!(night.sun().is_none(), "no key once the sun has set");
        assert!(night.sun_dir().expect("sky mode").y < 0.0);

        let studio = HdriParams { mode: "studio".to_string(), ..Default::default() };
        let studio = Env::new(&studio);
        assert!(studio.sun_dir().is_none());
        assert!(studio.sun().is_none(), "no lights, so no key in studio mode");
    }

    /// The sun's key carries its disc's reach: a surface facing a disc under a
    /// degree wide gets all of its emission, and the covering cone is the one
    /// the drawn disc ends at, soft limb included (the cone `radiance` is
    /// averaged over is the nominal disc inside it).
    #[test]
    fn the_suns_key_is_covered_by_its_outer_limb() {
        let (az, el) = (200.0, 30.0);
        let sun_dir = dir_from_az_el(az, el);
        let p = sky_params(el, az);
        let key = Env::new(&p).sun().expect("the sun is up, so it is the key");
        assert!(key.validate().is_ok(), "{key:?}");
        assert_eq!(key.facing, 1.0);
        let atmo = Atmosphere::new(sun_dir, &p.sky.atmosphere, &p.sky.sun_disc);
        assert!((key.cos_cover - atmo.sun_outer_radius().cos()).abs() < 1.0e-7, "{} vs {}", key.cos_cover, atmo.sun_outer_radius().cos());
        assert!(key.cos_cover < key.cos_radius, "a soft limb reaches past the nominal disc");
        // And that really is where the disc ends: lit inside the cone, black outside it.
        let outer_deg = atmo.sun_outer_radius().to_degrees();
        // (off the disc's centre as it is seen, the key's own direction)
        let seen = key.dir.y.asin().to_degrees();
        let inside = dir_from_az_el(az, seen + 0.9 * outer_deg);
        let outside = dir_from_az_el(az, seen + 1.1 * outer_deg);
        assert!(inside.dot(key.dir) > key.cos_cover && luminance(atmo.sun_disc(inside)) > 0.0);
        assert!(outside.dot(key.dir) < key.cos_cover && luminance(atmo.sun_disc(outside)) == 0.0);
        // A hard-edged disc is its own covering cone.
        let mut hard = p.clone();
        hard.sky.sun_disc.softness = 0.0;
        let key = Env::new(&hard).sun().expect("the sun is up");
        assert!((key.cos_cover - key.cos_radius).abs() < 1.0e-7, "{} vs {}", key.cos_cover, key.cos_radius);
        assert!(key.validate().is_ok(), "{key:?}");
    }

    #[test]
    fn rotation_turns_the_sun_and_the_sky_together() {
        let p = sky_params(25.0, 90.0);
        let mut turned = p.clone();
        turned.rotation_deg = 40.0;
        let a = Env::new(&p);
        let b = Env::new(&turned);
        let want = rotate_y(a.sun_dir().unwrap(), 40.0);
        assert!((b.sun_dir().unwrap() - want).length() < 1.0e-5);
        // (the key from where the sun is seen, turned the same way)
        assert!((b.sun().unwrap().dir - rotate_y(a.sun().unwrap().dir, 40.0)).length() < 1.0e-5);
        // The cones and the facing share are about the key's own centre: the yaw leaves them.
        let (ka, kb) = (a.sun().unwrap(), b.sun().unwrap());
        assert_eq!((kb.cos_radius, kb.facing, kb.cos_cover), (ka.cos_radius, ka.facing, ka.cos_cover));
        for &(az, el) in &[(10.0f32, 20.0f32), (200.0, 60.0), (300.0, 5.0)] {
            let d = dir_from_az_el(az, el);
            let ca = a.radiance(d);
            let cb = b.radiance(rotate_y(d, 40.0));
            assert!((ca - cb).length() <= 1.0e-4 * ca.length(), "({az}, {el}): {ca:?} vs {cb:?}");
        }
        // ibl's sign, through the bake: +90 takes a sun at -Z (north) to -X,
        // exactly as EnvMap::procedural turns its presets (ibl.rs's own test).
        // A 10 deg disc makes sure the 64 x 32 texel grid lands on it.
        let mut north = sky_params(30.0, 0.0);
        north.sky.sun_disc.size_deg = 10.0;
        let straight = vec(Env::new(&north).bake(64).brightest_direction());
        assert!(straight.z < -0.75 && straight.y > 0.35 && straight.x.abs() < 0.15, "{straight:?}");
        north.rotation_deg = 90.0;
        let west = vec(Env::new(&north).bake(64).brightest_direction());
        assert!(west.x < -0.75 && west.y > 0.35 && west.z.abs() < 0.15, "{west:?}");
    }

    #[test]
    fn the_bake_is_finite_and_non_negative_at_any_sun() {
        for el in [-90.0f32, -18.0, -6.0, 0.0, 2.0, 45.0, 90.0] {
            let map = Env::new(&sky_params(el, 135.0)).bake(32);
            assert_eq!((map.width, map.height, map.data.len()), (32, 16, 32 * 16));
            assert!(
                map.data.iter().all(|t| {
                    t[0].is_finite() && t[1].is_finite() && t[2].is_finite()
                        && t[0] >= 0.0 && t[1] >= 0.0 && t[2] >= 0.0 && t[3] == 1.0
                }),
                "sun at {el} deg"
            );
        }
    }

    #[test]
    fn the_baked_sun_keeps_its_energy_between_texel_centres() {
        let lum_sum = |map: &makepad_render_material::ibl::EnvMap| -> f64 {
            let mut sum = 0.0f64;
            for y in 0..map.height {
                let theta = (y as f32 + 0.5) / map.height as f32 * std::f32::consts::PI;
                let d_omega = (std::f32::consts::TAU / map.width as f32) * (std::f32::consts::PI / map.height as f32) * theta.sin();
                for x in 0..map.width {
                    let t = map.data[y * map.width + x];
                    sum += (luminance(vec3f(t[0], t[1], t[2])) * d_omega) as f64;
                }
            }
            sum
        };
        // A 4 degree disc in a 64 x 32 map (5.6 degree texels): at texel
        // centres alone it would carry 0 to 2.4 times its energy, depending
        // on where it falls between them. The bake's refinement (A1's
        // refine_hot_spots, fed by Env::hot_spots) averages its texels.
        for az in [100.0f32, 101.4, 102.8, 104.2] {
            let mut p = sky_params(35.0, az);
            p.sky.sun_disc.size_deg = 4.0;
            let with_disc = lum_sum(&Env::new(&p).bake(64));
            p.sky.sun_disc.visible = false;
            let without = lum_sum(&Env::new(&p).bake(64));
            let atmo = Atmosphere::new(dir_from_az_el(az, 35.0), &p.sky.atmosphere, &p.sky.sun_disc);
            let want = luminance(atmo.sun_irradiance()) as f64;
            let got = with_disc - without;
            assert!((got / want - 1.0).abs() < 0.1, "az {az}: the baked disc carries {got} of {want}");
        }
    }

    /// A1's note for this task: `bake_par` refines only when every row was
    /// baked, and until the sun fed `hot_spots` nothing could show it.
    #[test]
    fn a_bake_cut_short_gets_no_refinement() {
        let mut p = sky_params(35.0, 100.0);
        p.sky.sun_disc.size_deg = 4.0;
        let env = Env::new(&p);
        let radiance = |d: Vec3f| env.radiance(d);
        // The texel-centre bake, and the refined one: the sun must matter here.
        let plain = crate::bake_with(64, &radiance);
        let refined = env.bake(64);
        assert_ne!(plain.data, refined.data, "the refinement changes this map");
        // Every row run: the parallel bake refines like the serial one.
        let all = env.bake_par(64, |rows, row| {
            for y in 0..rows {
                row(y);
            }
        });
        assert_eq!(all.data, refined.data);
        // The zenith row skipped (a cancelled job): no refinement, so the
        // rest of the map is the plain bake and the skipped row stays black.
        let cut = env.bake_par(64, |rows, row| {
            for y in 1..rows {
                row(y);
            }
        });
        assert_eq!(&cut.data[64..], &plain.data[64..]);
        assert!(cut.data[..64].iter().all(|t| t[0] == 0.0 && t[1] == 0.0 && t[2] == 0.0 && t[3] == 1.0));
    }
}
