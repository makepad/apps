//! Procedural studio environment maps for a backdrop and angular lights.
pub mod math;
pub mod params;
pub mod presets;
pub mod scrim;

pub use makepad_render::env_map::{arr, az_el_from_dir, dir_from_az_el, rotate_y, vec, EnvSun, GeneratedEnvMap};
pub use math::*;
pub use params::*;
pub use scrim::*;
use makepad_draw::*;
use makepad_render::env_map::rows_near;
use makepad_render_material::ibl::{equirect_uv_to_dir, EnvMap};
use std::sync::{Mutex, OnceLock};

pub const PROCEDURAL_HDRI_WIDTH: usize = 1024;
pub const MAX_RADIANCE: f32 = 1.0e30;

/// Hold a baked channel to finite, nonnegative radiance. NaN becomes black.
pub fn clean_radiance(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(0.0, MAX_RADIANCE)
    }
}

/// A texel's RGB from a radiance: the array crossing plus the clean-up. Both
/// bakes go through this one function, which is what keeps them bit-identical.
pub fn clean_texel(radiance: Vec3f) -> [f32; 3] {
    [clean_radiance(radiance.x), clean_radiance(radiance.y), clean_radiance(radiance.z)]
}

/// Sample texel centres in the same frame and arithmetic as EnvMap::from_fn.
fn bake_rows(
    map: &mut EnvMap, ys: std::ops::Range<usize>, include: impl Fn(Vec3f) -> bool + Sync,
    radiance: &(dyn Fn(Vec3f) -> Vec3f + Sync), run: impl FnOnce(usize, &(dyn Fn(usize) + Sync)),
) {
    let (w, h) = (map.width, map.height);
    if w == 0 || h == 0 { return; }
    let rows: Vec<_> = map.data.chunks_exact_mut(w).skip(ys.start).take(ys.len()).map(Mutex::new).collect();
    run(rows.len(), &|i| {
        if let Some(Ok(mut row)) = rows.get(i).map(Mutex::lock) {
            let v = ((ys.start + i) as f32 + 0.5) / h as f32;
            for (x, pixel) in row.iter_mut().enumerate() {
                let d = vec(equirect_uv_to_dir([(x as f32 + 0.5) / w as f32, v]));
                if include(d) {
                    let [r, g, b] = clean_texel(radiance(d));
                    *pixel = [r, g, b, 1.0];
                }
            }
        }
    });
}

pub fn bake_equirect_par(width: usize, radiance: &(dyn Fn(Vec3f) -> Vec3f + Sync), run: impl FnOnce(usize, &(dyn Fn(usize) + Sync))) -> EnvMap {
    let width = width.max(2);
    let height = width / 2;
    let mut map = EnvMap { width, height, data: vec![[0.0, 0.0, 0.0, 1.0]; width * height] };
    bake_rows(&mut map, 0..height, |_| true, radiance, run);
    map
}

pub fn rebake_cone_par(map: &mut EnvMap, centre: Vec3f, reach: f32, radiance: &(dyn Fn(Vec3f) -> Vec3f + Sync), run: impl FnOnce(usize, &(dyn Fn(usize) + Sync))) {
    let ys = rows_near(centre, reach, map.height);
    let cos_reach = reach.cos();
    bake_rows(map, ys, |dir| dir.dot(centre) >= cos_reach, radiance, run);
}

/// The covering cone and two extra texels include the reach of disc refinement.
pub fn key_rebake_reach(key: &EnvSun, height: usize) -> f32 {
    let step = std::f32::consts::PI / height as f32;
    let cone = key.cos_cover.min(key.cos_radius).clamp(-1.0, 1.0).acos();
    (cone + 2.0 * step).min(std::f32::consts::PI)
}

struct Light {
    frame: LightFrame,
    shape: StudioLightShape,
    mask: AnalyticMask,
    scrim: Option<ScrimLight>,
    color: Vec3f,
    blend: Blend,
    key_cos: f32,
}

impl Light {
    fn new(p: &StudioLightParams) -> Self {
        let frame = light_frame(p.azimuth_deg, p.elevation_deg, p.roll_deg);
        let half = vec2f((0.5 * p.width_deg).to_radians().tan(), (0.5 * p.height_deg).to_radians().tan());
        let (mask, _) = AnalyticMask::new(p.shape, half, p.corner, p.inner, p.softness, p.hotspot);
        let scrim = (p.shape == StudioLightShape::Scrim).then(|| ScrimLight::new(frame, half, p.corner, p.softness, p.scrim.clone().unwrap_or_default()));
        Self { frame, shape: p.shape, mask, scrim, color: studio_light_color(p.rgb, p.kelvin, p.tint, p.intensity_ev),
            blend: p.blend, key_cos: (0.5 * p.width_deg.max(p.height_deg)).to_radians().cos() }
    }

    fn can_lead(&self) -> bool {
        if self.blend != Blend::Add { return false; }
        if self.shape != StudioLightShape::Ring { return true; }
        let limit = KEY_MAX_SPREAD_DEG.to_radians().cos();
        self.key_cos >= limit && ring_facing(&self.frame, &self.mask, |_| 1.0) >= even_disc_facing(limit)
    }

    fn draw(&self, dir: Vec3f, acc: Vec3f, left_out: bool) -> Vec3f {
        if let Some(scrim) = &self.scrim {
            return if left_out { scrim.hide(dir, acc, self.blend, 0.0) }
                else { scrim.compose(dir, acc, self.color, self.blend, 0.0) };
        }
        if left_out { return acc; }
        let Some(p) = project(&self.frame, dir) else { return acc };
        blend_mask(self.blend, acc, self.color, self.mask.mask(self.shape, p, 0.0))
    }
}

/// A clamped studio rig. The first request for its key measures the solid-angle integral.
pub struct StudioEnv {
    rotation_deg: f32,
    scale: f32,
    white: Vec3f,
    studio: StudioBackdropParams,
    lights: Vec<Light>,
    key_index: Option<usize>,
    measured_key: OnceLock<Option<EnvSun>>,
}

impl StudioEnv {
    pub fn new(params: &StudioSceneParams) -> Self {
        let p = params.clamped();
        let mut lights = Vec::new();
        let mut key_index = None;
        for l in p.lights.iter().filter(|l| l.enabled) {
            let light = Light::new(l);
            if l.key && light.can_lead() { key_index = Some(lights.len()); }
            lights.push(light);
        }
        Self { rotation_deg: p.rotation_deg, scale: 2.0f32.powf(p.intensity_ev),
            white: p.white_balance_k.map_or(Vec3f::all(1.0), camera_white), studio: p.studio,
            lights, key_index, measured_key: OnceLock::new() }
    }

    pub fn backdrop(&self, dir: Vec3f) -> Vec3f {
        let s = &self.studio;
        backdrop_gradient(vec(s.top), vec(s.horizon), vec(s.floor), s.horizon_softness * 90.0, dir)
    }

    fn sample(&self, dir: Vec3f, skip: Option<usize>) -> Vec3f {
        let d = rotate_y(dir, -self.rotation_deg);
        let mut c = self.backdrop(d);
        for (i, l) in self.lights.iter().enumerate() {
            c = l.draw(d, c, skip == Some(i));
        }
        tinted(c * self.scale, self.white)
    }

    pub fn radiance(&self, dir: Vec3f) -> Vec3f { self.sample(dir, None) }
    pub fn radiance_without_key(&self, dir: Vec3f) -> Vec3f { self.sample(dir, self.key_index) }

    pub fn sun(&self) -> Option<EnvSun> {
        *self.measured_key.get_or_init(|| {
            let i = self.key_index?;
            let key = &self.lights[i];
            let after: Vec<_> = self.lights[i+1..].iter().filter(|l| l.blend == Blend::Multiply || l.scrim.is_some()).collect();
            let dim = |dir, w| after.iter().fold(w, |w, l| l.draw(dir, w, l.blend == Blend::Add));
            let integral = integrate_box_key(&key.frame, key.mask.reach, key.color, key.mask.box_cover(&key.frame), KEY_GRID,
                |x, y, dir| {
                    let emit = match &key.scrim {
                        Some(s) => s.sample(dir(), 0.0).emit,
                        None => key.mask.mask(key.shape, vec2f(x, y), 0.0),
                    };
                    (emit, Vec3f::all(1.0))
                }, if after.is_empty() { None } else { Some(&dim) });
            Some(EnvSun {
                dir: rotate_y(key.frame.center, self.rotation_deg),
                radiance: tinted(EnvSun::cone_radiance(integral.emission, key.key_cos) * self.scale, self.white),
                cos_radius: key.key_cos, facing: integral.facing, cos_cover: integral.cos_cover.min(key.key_cos),
            })
        })
    }

    pub fn bake(&self, width: usize) -> EnvMap { self.bake_par(width, |n, f| (0..n).for_each(f)) }

    pub fn bake_par(&self, width: usize, run: impl FnOnce(usize, &(dyn Fn(usize) + Sync))) -> EnvMap {
        bake_equirect_par(width, &|d| self.radiance(d), run)
    }

    pub fn bake_keyless_par(&self, map: &EnvMap, run: impl FnOnce(usize, &(dyn Fn(usize) + Sync))) -> Option<EnvMap> {
        let key = self.sun()?;
        if map.width < 2 || map.height == 0 || map.width.checked_mul(map.height) != Some(map.data.len()) { return None; }
        let mut keyless = map.clone();
        rebake_cone_par(&mut keyless, key.dir.normalize(), key_rebake_reach(&key, map.height), &|d| self.radiance_without_key(d), run);
        Some(keyless)
    }
}

pub fn bake_studio_env_map(params: &StudioSceneParams, width: usize, run: impl Fn(usize, &(dyn Fn(usize) + Sync))) -> GeneratedEnvMap {
    let env = StudioEnv::new(params);
    let map = env.bake_par(width, &run);
    let keyless = env.bake_keyless_par(&map, run);
    GeneratedEnvMap { map, keyless, sun: env.sun(), daylight: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_table_is_already_clamped() {
        let p = presets::product_table();
        assert_eq!(presets::preset("PRODUCT-table"), Some(p.clone()));
        assert_eq!(p, p.clamped());
    }

    #[test]
    fn scrim_light_occludes_backdrop_and_glows_from_center() {
        let frame = light_frame(0.0, 0.0, 0.0);
        let scrim = ScrimLight::new(frame, vec2f(1.0, 1.0), 0.0, 0.0, ScrimParams { source_size: 0.5, frame: 0.15 });
        let direction = |x: f32| (frame.center + frame.right * x).normalize();
        let base = Vec3f::all(3.0);
        let color = Vec3f::all(1.0);
        let draw = |x| scrim.compose(direction(x), base, color, Blend::Add, 0.0);
        assert_eq!(draw(0.0), color, "the middle emits at the lamp level");
        let u = 0.5;
        let falloff = (1.0 + (u / (LAMP_DISTANCE * 0.5)).powi(2)).powf(-1.5);
        assert!((draw(u).x - falloff).abs() < 1e-6, "inverse-cube incident irradiance");
        assert_eq!(draw(0.94), Vec3f::default(), "opaque frame");
        assert_eq!(draw(1.2), base, "past the frame");
        assert_eq!(scrim.hide(frame.center, base, Blend::Add, 0.0), Vec3f::default(), "cloth occludes when its glow is removed");
    }

    #[test]
    fn scrim_after_key_dims_key_integral() {
        let key = StudioLightParams { key: true, ..Default::default() };
        let mut p = StudioSceneParams { lights: vec![key.clone()], ..Default::default() };
        let bare = StudioEnv::new(&p).sun().unwrap();
        let scrim = StudioLightParams { key: false, shape: StudioLightShape::Scrim, width_deg: 15.0, ..key };
        p.lights.push(scrim);
        let covered = StudioEnv::new(&p).sun().unwrap();
        assert!(covered.radiance.y > 0.0 && covered.radiance.y < bare.radiance.y, "partly covered key");
        p.lights.swap(0, 1);
        assert_eq!(StudioEnv::new(&p).sun().unwrap(), bare, "cloth behind the key leaves its light alone");
    }

    #[test]
    fn studio_env_is_send_sync_and_deterministic() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<StudioEnv>();
        let p = presets::product_table();
        let serial = bake_studio_env_map(&p, 32, |n, f| (0..n).for_each(f));
        let chunked = bake_studio_env_map(&p, 32, |n, f| {
            std::thread::scope(|s| {
                s.spawn(move || (0..n / 2).for_each(f));
                (n / 2..n).rev().for_each(f);
            });
        });
        assert_eq!(serial, chunked);
    }
}
