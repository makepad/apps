//! The office in the app (plan hdri-integration-3 wiring 3): a studio's room of an office kind (`RoomParams::office`)
//! is this office in place of the room's box, built under the scene's outdoor one (a hybrid room's outside, lib.rs
//! `window_sky`, drawn from the storey's eye over the street: `RoomParams::roof_m` / `roof_eye`) and seen from the
//! room's camera.
//!
//! - The outside is baked once without its key at `OUTSIDE_WIDTH` (the sky, its clouds, the skyline's city and its
//!   ground, as the map draws them from that eye) and handed to the office with its key (`Outside::new`), as the
//!   office's harness hands it a map the app exported. On the street (no storey) the street's trees and the building
//!   across stand in front of it; from a storey up the windows look over them.
//! - The office's lamps are absolute (cd/m²), in the scene's unit (`NITS_PER_UNIT`) under the night's adaptation, the
//!   factor a hybrid room's lamps are lifted by (lib.rs `new_for_bake_par`'s `lamp_gain`), so they keep their real
//!   ratio to the sky at twilight and at night (plan 3.1).
//! - The last office built is kept with what it was built from: a camera that moves rebuilds nothing.

use makepad_draw::*;
use makepad_render_material::ibl::EnvMap;
use std::sync::{Arc, Mutex};

use super::{Fitting, Kind, Office, Outside, Settings};
use crate::params::{RoomOffice, RoomParams, OFFICE_FITTING_NAMES};
use crate::EnvSun;

/// The width the outside is baked at for the office's windows: their view out and their light.
pub const OUTSIDE_WIDTH: usize = 1024;
/// The scene's radiance unit in cd/m² (atmosphere.rs: a sky of 1 is 6690 cd/m²).
pub const NITS_PER_UNIT: f32 = 6690.0;
/// The footprint (radians) of a lookup along a single direction.
const POINT_TEXEL: f32 = 1.0e-4;
/// The seed of the street in front of an office on the street's level (the harness's).
const STREET_SEED: u32 = 7;

/// The office as a studio's base: the office built and its camera's eye in its room's frame.
#[derive(Clone)]
pub struct InStudio {
    pub office: Arc<Office>,
    pub eye: Vec3f,
}

impl std::fmt::Debug for InStudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InStudio").field("size", &self.office.scene.size).field("eye", &self.eye).finish()
    }
}

impl InStudio {
    /// The camera's eye in the office's frame (floor at y 0, x east from the west wall, z south from the north wall)
    /// where the room's camera stands: `offset_x` toward the east and `offset_z` toward the north from the middle,
    /// `camera_height_m` over the floor.
    pub fn eye_of(room: &RoomParams, size: Vec3f) -> Vec3f {
        vec3f(size.x * (0.5 + room.offset_x), room.camera_height_m, size.z * (0.5 - room.offset_z))
    }

    /// The office along `d` (the map's frame, unit) seen from the eye, for a texel `texel` radians across (0 for a
    /// point): its texel with four looks on a rotated grid inside it, which it reads where the centre falls on an
    /// edge, in the scene's unit.
    pub fn radiance(&self, d: Vec3f, texel: f32) -> Vec3f {
        let pix = if texel > 0.0 { texel } else { POINT_TEXEL };
        let up = if d.y.abs() < 0.99 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let u = Vec3f::cross(up, d).normalize();
        let v = Vec3f::cross(d, u);
        let at = |dx: f32, dy: f32| (d + u * (dx * pix) - v * (dy * pix)).normalize();
        let sub = [at(0.125, 0.375), at(-0.375, 0.125), at(-0.125, -0.375), at(0.375, -0.125)];
        self.office.texel(self.eye, d, &sub, pix).rgb
    }
}

/// The office's settings: its kind's (`Settings::new`) under the app's (`RoomOffice`, clamped), in `per_nit` (the
/// outside's unit per cd/m²).
pub fn settings(o: &RoomOffice, per_nit: f32) -> Settings {
    let mut s = Settings::new(o.kind(), o.seed, per_nit);
    if let Some(blinds) = o.blinds {
        s.blinds = Some(blinds);
    }
    let l = &mut s.lights;
    if let Some(i) = o.fitting.as_deref().and_then(|f| OFFICE_FITTING_NAMES.iter().position(|n| *n == f)) {
        l.fitting = [Fitting::Panels, Fitting::Troffers, Fitting::Battens][i];
    }
    l.dim = o.lamps.unwrap_or(l.dim);
    l.off = o.lamps_off.unwrap_or(l.off);
    l.kelvin = o.kelvin.unwrap_or(l.kelvin);
    l.strip = o.strip.unwrap_or(l.strip);
    s
}

/// The last office built and what it was built from.
static LAST: Mutex<Option<(String, Arc<Office>)>> = Mutex::new(None);

/// The office of `o` (clamped) under its outside: the last one built when `key` (what the outside and the office are
/// made from) is the same; else the outside from `outside()` (its map without its key and that key; None when the
/// bake was cancelled), in the unit `unit` (the night's adaptation), on the street when `street`, its office built on
/// `run`'s workers. None when cancelled.
pub fn build(key: String, o: &RoomOffice, street: bool, unit: f32, outside: impl FnOnce() -> Option<(EnvMap, Option<EnvSun>)>, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Arc<Office>> {
    if let Some(last) = LAST.lock().ok().and_then(|slot| slot.as_ref().filter(|(k, _)| *k == key).map(|(_, office)| office.clone())) {
        return Some(last);
    }
    let started = std::time::Instant::now();
    let (map, sun) = outside()?;
    let baked = started.elapsed().as_secs_f64();
    let kind: Kind = o.kind();
    let size = kind.size();
    // (lux 1 here, so `per_nit` is the sky's illuminance in its own unit: the lux it stands for is read from it)
    let mut out = Outside::new(&map, sun, 1.0, street.then_some(STREET_SEED), size.x, vec3f(0.5 * size.x, 1.6, 0.0));
    let lux = out.per_nit * NITS_PER_UNIT / unit;
    out.per_nit = unit / NITS_PER_UNIT;
    let s = settings(o, out.per_nit);
    let office = Arc::new(Office::build(&s, out, run));
    log!(
        "hdri office: {kind:?} (seed {}), the outside baked in {:.0} ms ({lux:.1} lux from its sky, unit x{unit:.1}), built and lit in {:.0} ms; daylight {:.1} % of its light, white at {:.0} K",
        o.seed,
        baked * 1.0e3,
        (started.elapsed().as_secs_f64() - baked) * 1.0e3,
        office.daylight * 100.0,
        office.balance
    );
    if let Ok(mut slot) = LAST.lock() {
        *slot = Some((key, office.clone()));
    }
    Some(office)
}
