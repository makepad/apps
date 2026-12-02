//! The cathedral as a studio's base (`StudioParams::cathedral`, `BackdropKind::Cathedral`): the nave built and lit once
//! for its parameters (the bays, the eye, the sun), then looked up per texel from the eye as the room's base is
//! (studio.rs `cathedral_radiance` beside `room_radiance`, called from `Env`'s studio branch where the room is).
//!
//! Building is the nave's light (light.rs `Lighting::new`: the windows' glass dealt, the far windows' grid, the probes'
//! bounces, the air's beams): seconds on the caller's workers, so the last build is kept for its parameters (a
//! preview, an export and a re-apply of the same cathedral share it); the lock round that slot is held only to clone
//! or swap an `Arc`, never across a build.
//!
//! Units: the nave's light is the engine's own clear sun and sky scaled so the morning sun at 25 degrees has a
//! luminance of 4.44 (light.rs `Light::morning`); the lookup gives it back in the engine's units (`UNIT`), the sky
//! mode's, so the cathedral's map stands beside the sky presets without a gain of its own.
use super::light::{texel, Light, Lighting};
use super::nave::{Nave, Rolls, Settings, HAZE, MOTES};
use super::glass::Palette;
use crate::params::CathedralParams;
use makepad_draw::*;
use std::sync::{Arc, Mutex};

/// The engine's clear sky over the nave's (light.rs `Light::morning`'s `SCALE` undone: its sun at 25 degrees has a
/// luminance of 12.870 in the engine's units, 4.44 in the nave's).
const UNIT: f32 = 12.870 / 4.44;

/// The angle a lookup's texel spans when the caller gives none (a point read): a 2048 panorama's.
const POINT_TEXEL: f32 = std::f32::consts::TAU / 2048.0;

/// A built cathedral, ready to look up from its eye.
pub struct Scene {
    params: CathedralParams,
    nave: Nave,
    lit: Lighting,
    eye: Vec3f,
}

impl std::fmt::Debug for Scene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scene").field("params", &self.params).finish_non_exhaustive()
    }
}

/// The last cathedral built, kept for its parameters.
static LAST: Mutex<Option<Arc<Scene>>> = Mutex::new(None);

impl Scene {
    /// The cathedral of `p` (clamped), the last one built when its parameters are the same; None when `cancelled`
    /// stopped its build (polled between the light's steps). `run(n, f)` must call f(i) for every i in 0..n; it
    /// spreads the light's build over the caller's workers.
    pub fn build(p: &CathedralParams, cancelled: &dyn Fn() -> bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Arc<Scene>> {
        let p = p.clamped();
        if let Some(last) = LAST.lock().ok().and_then(|slot| slot.clone()).filter(|s| s.params == p) {
            return Some(last);
        }
        let mut s = Settings::english(p.bays, Rolls::Field);
        // the nave's own glazing: designed windows, grisaille and bordered quarries by its scheme (nave.rs `scheme`)
        s.clerestory = Palette::Mixed;
        s.aisles = Palette::Mixed;
        // the Haze knob, one factor on the dust and the sunlit motes (one air); None keeps the constants exactly
        if let Some(k) = p.haze {
            s.haze = HAZE * k;
            s.motes = MOTES * k;
        }
        let nave = Nave::new(&s);
        let lit = Lighting::new_until(&nave, Light::morning(p.sun_azimuth_deg, p.sun_elevation_deg), run, cancelled)?;
        let eye = vec3f(p.eye_m[0], p.eye_m[1], p.eye_m[2]);
        let scene = Arc::new(Scene { params: p, nave, lit, eye });
        if let Ok(mut slot) = LAST.lock() {
            *slot = Some(scene.clone());
        }
        Some(scene)
    }

    /// The radiance seen from the eye along `d` (the map's frame, unit), for a texel `texel` radians across (0 for a
    /// point): the nave's texel (light.rs `texel`, its edges sampled again inside the texel), in the engine's units.
    pub fn radiance(&self, d: Vec3f, texel_rad: f32) -> Vec3f {
        let pix = if texel_rad > 0.0 { texel_rad } else { POINT_TEXEL };
        // the texel's own axes round `d`, so an edge's extra rays fall inside it
        let up = if d.y.abs() < 0.99 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let u = Vec3f::cross(up, d).normalize();
        let v = Vec3f::cross(d, u);
        let dir = |dx: f32, dy: f32| (d + u * (dx * pix) - v * (dy * pix)).normalize();
        texel(&self.nave, &self.lit, self.eye, dir, pix).rgb * UNIT
    }
}
