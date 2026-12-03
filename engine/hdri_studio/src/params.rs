//! The analytic studio scene and its validated parameter ranges.
use makepad_draw::makepad_micro_serde::*;

pub const LIGHT_LIMIT: usize = 256;
pub const LIGHT_NAME_LIMIT: usize = 64;
pub const DEFAULT_LIGHT_NAME: &str = "Light";
pub const BLEND_NAMES: &[&str] = &["add", "multiply"];
pub const KELVIN_RANGE: (f32, f32) = (1000.0, 20_000.0);
pub const KELVIN_DEFAULT: f32 = 6500.0;
pub const LIGHT_SPAN_MAX_DEG: f32 = 170.0;
pub const SHAPED_SPAN_MAX_DEG: f32 = 120.0;

/// clamp()'s rule for one number: NaN is `fallback`, anything else
/// (infinities too) is held into `lo..=hi`.
pub fn hold(value: f32, (lo, hi): (f32, f32), fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(lo, hi)
    }
}
/// An azimuth folded into 0..360.
pub fn wrap_azimuth(azimuth_deg: f32) -> f32 {
    let wrapped = azimuth_deg.rem_euclid(360.0);
    // rem_euclid rounds up to exactly 360 for tiny negative inputs.
    if wrapped >= 360.0 {
        0.0
    } else {
        wrapped
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Add,
    Multiply,
}
impl Blend {
    pub fn as_str(self) -> &'static str {
        match self {
            Blend::Add => "add",
            Blend::Multiply => "multiply",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioLightShape { Rect, Disc, Ring, Scrim }

impl StudioLightShape {
    pub fn as_str(self) -> &'static str {
        match self { Self::Rect => "rect", Self::Disc => "disc", Self::Ring => "ring", Self::Scrim => "scrim" }
    }
}

/// A scrim light: a rect of diffusion cloth lit from behind.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct ScrimParams {
    /// 0.05..=1: the spread of the glow the lamp behind the cloth makes, as a
    /// fraction of the half size. The cloth glows with the lamp's irradiance,
    /// (1 + (r/d)²)^-1.5 at r half sizes from its middle, the lamp d = 1.54 x
    /// this behind it, so the glow falls to half where a Gaussian of this
    /// sigma would. 0.05 is a tight hot spot, 1 nearly even; at 0.5 the lamp is
    /// 0.77 half sizes back, as a photographed backlit scrim's is.
    pub source_size: f32,
    /// 0..=0.2: a dark frame inside the outline, as a fraction of the shorter half size.
    pub frame: f32,
}

impl Default for ScrimParams {
    fn default() -> Self {
        ScrimParams { source_size: 0.5, frame: 0.0 }
    }
}

impl ScrimParams {
    pub fn clamped(&self) -> Self {
        let d = Self::default();
        Self {
            source_size: hold(self.source_size, (0.05, 1.0), d.source_size),
            frame: hold(self.frame, (0.0, 0.2), d.frame),
        }
    }

    pub fn clamp_fields(&mut self, prefix: &str, changed: &mut Vec<String>) {
        let held = self.clamped();
        for (field, old, new) in [("source_size", self.source_size, held.source_size), ("frame", self.frame, held.frame)] {
            if old != new {
                changed.push(if prefix.is_empty() { field.to_string() } else { format!("{prefix}.{field}") });
            }
        }
        *self = held;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StudioBackdropParams {
    pub top: [f32; 3],
    pub horizon: [f32; 3],
    pub floor: [f32; 3],
    pub horizon_softness: f32,
}

impl Default for StudioBackdropParams {
    fn default() -> Self {
        Self { top: [0.05; 3], horizon: [0.2; 3], floor: [0.1; 3], horizon_softness: 0.2 }
    }
}

impl StudioBackdropParams {
    pub fn clamped(&self) -> Self {
        let d = Self::default();
        let color = |rgb: [f32; 3], default: [f32; 3]| std::array::from_fn(|i| hold(rgb[i], (0.0, 10.0), default[i]));
        Self { top: color(self.top, d.top), horizon: color(self.horizon, d.horizon), floor: color(self.floor, d.floor),
            horizon_softness: hold(self.horizon_softness, (0.01, 1.0), d.horizon_softness) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StudioLightParams {
    pub enabled: bool,
    pub name: String,
    pub shape: StudioLightShape,
    pub corner: f32,
    pub inner: f32,
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    pub width_deg: f32,
    pub height_deg: f32,
    pub roll_deg: f32,
    pub softness: f32,
    pub hotspot: f32,
    pub intensity_ev: f32,
    pub kelvin: f32,
    pub tint: f32,
    pub blend: Blend,
    pub key: bool,
    pub rgb: Option<[f32; 3]>,
    pub scrim: Option<ScrimParams>,
}
impl Default for StudioLightParams {
    fn default() -> Self {
        Self {
            enabled: true,
            name: DEFAULT_LIGHT_NAME.to_string(),
            shape: StudioLightShape::Rect,
            corner: 0.2,
            inner: 0.5,
            azimuth_deg: 0.0,
            elevation_deg: 30.0,
            width_deg: 30.0,
            height_deg: 20.0,
            roll_deg: 0.0,
            softness: 0.2,
            hotspot: 0.0,
            intensity_ev: 3.0,
            kelvin: KELVIN_DEFAULT,
            tint: 0.0,
            blend: Blend::Add,
            key: false,
            rgb: None,
            scrim: None,
        }
    }
}

fn wrap180(value: f32, fallback: f32) -> f32 {
    if (-180.0..=180.0).contains(&value) { value }
    else if value.is_finite() { (value + 180.0).rem_euclid(360.0) - 180.0 }
    else { fallback }
}

impl StudioLightParams {
    pub fn max_span_deg(&self) -> f32 {
        if self.shape == StudioLightShape::Scrim { SHAPED_SPAN_MAX_DEG } else { LIGHT_SPAN_MAX_DEG }
    }

    pub fn clamped(&self) -> Self {
        let d = Self::default();
        let span = self.max_span_deg();
        Self {
            name: self.name.chars().take(LIGHT_NAME_LIMIT).collect(),
            azimuth_deg: if (0.0..360.0).contains(&self.azimuth_deg) { self.azimuth_deg }
                else if self.azimuth_deg.is_finite() { wrap_azimuth(self.azimuth_deg) } else { d.azimuth_deg },
            roll_deg: wrap180(self.roll_deg, d.roll_deg),
            corner: hold(self.corner, (0.0, 1.0), d.corner),
            inner: hold(self.inner, (0.0, 0.95), d.inner),
            elevation_deg: hold(self.elevation_deg, (-90.0, 90.0), d.elevation_deg),
            width_deg: hold(self.width_deg, (0.1, span), d.width_deg),
            height_deg: hold(self.height_deg, (0.1, span), d.height_deg),
            softness: hold(self.softness, (0.0, 1.0), d.softness),
            hotspot: hold(self.hotspot, (0.0, 1.0), d.hotspot),
            intensity_ev: hold(self.intensity_ev, (-10.0, 20.0), d.intensity_ev),
            kelvin: hold(self.kelvin, (KELVIN_RANGE.0, KELVIN_RANGE.1), d.kelvin),
            tint: hold(self.tint, (-1.0, 1.0), d.tint),
            rgb: self.rgb.map(|rgb| rgb.map(|c| hold(c, (0.0, 1.0), 1.0))),
            scrim: self.scrim.as_ref().map(ScrimParams::clamped),
            enabled: self.enabled, shape: self.shape, blend: self.blend, key: self.key,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StudioSceneParams {
    pub seed: u32,
    pub intensity_ev: f32,
    pub rotation_deg: f32,
    pub white_balance_k: Option<f32>,
    pub studio: StudioBackdropParams,
    pub lights: Vec<StudioLightParams>,
}
impl Default for StudioSceneParams {
    fn default() -> Self {
        Self { seed: 1, intensity_ev: 0.0, rotation_deg: 0.0, white_balance_k: None, studio: Default::default(), lights: Vec::new() }
    }
}
impl StudioSceneParams {
    pub fn clamp(&mut self) {
        self.intensity_ev = hold(self.intensity_ev, (-10.0, 10.0), 0.0);
        self.rotation_deg = wrap180(self.rotation_deg, 0.0);
        self.white_balance_k = self.white_balance_k.map(|k| hold(k, KELVIN_RANGE, KELVIN_DEFAULT));
        self.studio = self.studio.clamped();
        self.lights.truncate(LIGHT_LIMIT);
        let mut have_key = false;
        for light in &mut self.lights {
            *light = light.clamped();
            light.key &= !have_key;
            have_key |= light.key;
        }
    }

    pub fn clamped(&self) -> Self {
        let mut scene = self.clone();
        scene.clamp();
        scene
    }
}
