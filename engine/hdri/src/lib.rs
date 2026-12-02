//! Procedural HDRI generator: outdoor skies (sun, atmosphere, clouds, moon,
//! stars) and studio lighting (a backdrop plus shaped lights) as linear
//! Rec.709 HDR equirect maps, in the engine's own [`EnvMap`].
//!
//! [`Env::new`] does all the work that depends only on the parameters, and
//! [`Env::radiance`] then answers "what arrives from this direction" for
//! any direction. The app preview, file export and the engine's dome all
//! sample that one function, so they cannot disagree.
//!
//! Conventions (pinned by the tests at the bottom of this file):
//! - Y is up, +X is east and -Z is north.
//! - Azimuths are degrees clockwise from north (0 = -Z, 90 = +X), as in NOAA
//!   and `ibl::dir_deg`.
//! - Equirect: `ibl`'s, and only `ibl`'s: `u = 0.5 + atan2(x, -z) / 2pi`,
//!   `v = acos(y) / pi`. -Z (north) sits at the image centre, +X at
//!   u = 0.75, row 0 is the zenith and texels are evaluated at their
//!   centres. `EnvMap::from_fn`, `prefilter`, `sh9`, `DrawEnvBackground`
//!   and the `mat_ibl_*` shader functions all assume this, so a baked map
//!   plugs into every one of them unchanged. Files keep the DCC convention
//!   (+X at the centre); `image::roll_quarter` converts at the file
//!   boundary and nowhere else.
//! - `rotation_deg` turns the content about +Y, positive counter-clockwise
//!   seen from above, exactly as `EnvMap::procedural` and `Ibl.rotation_deg`
//!   do: +90 moves a light at -Z to -X ([`rotate_y`]).
//! - `ibl` works in `[f32; 3]`; this module works in `Vec3f` and converts at
//!   the boundary with [`arr`] and [`vec`].

// `!(x > 0.0)` and its kin are written negated on purpose throughout this module and its
// children: a NaN fails the comparison, so it takes the guard's branch. Clippy would have
// them as `partial_cmp`, which says the same in more words.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use makepad_draw::*;
use makepad_render_material::ibl::{self, EnvMap};

pub mod params;
pub mod presets;
pub mod noise;
pub mod studio;
pub mod room;
pub mod arch;
pub mod office;
pub mod buildings;
pub mod cathedral;
mod patterns;
mod room_material;
mod room_marks;
mod room_plant;
mod room_window;
pub mod modifier;
pub mod space;
pub mod pattern;
pub mod open_box;
pub mod reflector;
pub mod silver_deep;
pub mod atmosphere;
pub mod clouds;
pub mod night;
pub mod moon_face;
mod world_face;
mod bodies;
mod black_hole;
pub mod image;
pub mod export;
pub mod shape;
pub mod shaped;
pub mod envmap;
pub use makepad_render::env_map::prepare;
#[cfg(test)]
mod prepare_tests;
pub mod gels;
pub mod spectrum;
pub mod cri;
pub mod image_light;
pub mod gobo;
pub mod light_fx;
pub mod caster;
pub mod foliage;
pub mod aim;
pub mod imperfections;
pub mod composite;
pub mod volumetric;
pub mod cloud_cover;
pub mod cloud_classic;
pub mod cloud_stack;
pub mod cloud_sheets;
pub mod cloud_slabs;
pub mod weather;
mod rain_water;
mod rainbow;
pub mod cloud_lift;
pub mod cloud_species;
pub mod skyline;
pub mod floor;
pub mod tri_bvh;
mod pitch;
pub mod stadium;
mod stadium_building;
mod stadium_goal;
mod stadium_light;
mod stadium_near;
mod stadium_mist;
mod stadium_roof;
mod stadium_seats;
mod stadium_text;
mod stadium_vault;
pub mod light_model;
pub mod guardrail;
pub mod runway;
pub mod mesh_build;
pub mod mesh_scene;
pub mod mesh_light;
pub mod mesh_pass;
pub mod trace_count;
pub mod props;
pub mod power;
pub mod palm;
pub mod bush;
pub mod summit;
pub mod beach_litter;
pub mod beach_scene;
pub mod yacht_scene;
pub mod cathedral_scene;
pub mod city_scene;
pub mod ground_scenes;
pub mod road_scenes;
pub mod room_scenes;
pub mod scene_params;
pub mod sky_scenes;
pub mod stadium_scene;
pub mod yacht;
pub mod paint;
pub mod paint_raster;
mod milky_way;
mod lazy_grid;
mod nebulas;
mod space_nebula;
mod aurora;
pub mod cloud_light;
pub mod cloud_facts;
pub mod cloud_volume;
pub mod cloud_volume_light;
pub mod cloud_volume_sun;
pub mod cloud_volume_cumulus;
pub mod cloud_volume_altocumulus;
pub mod cloud_volume_nimbostratus;
pub mod cloud_volume_gpu;
pub mod cloud_placed;
#[cfg(test)]
mod cloud_baseline;

pub use params::*;
pub use cloud_lift::*;
pub use cloud_species::*;
pub use image_light::ImageSet;
// hdri::bake_env_map, load_env_map, detect_sun, remove_sun, as the spec names them.
pub use envmap::*;

use std::cell::Cell;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Past a room standing on the ground, the room's light that makes up the sky it hides takes the ground's colour per
/// unit of its light, at most this many times the road's mean albedo (`Env::street_lamps_over`): a grass verge or a
/// pale patch is lit as itself, a sheen or the haze over an almost unlit night ground is not multiplied up.
const SHELL_FILL_ALBEDO: f32 = 4.0;
/// The faces one lookup meets of the street lamps and the rail take the air worked out at the first of them while
/// they lie within this share of its distance (`Env::street_lamps_over`): the horizon haze's blend changes by about
/// twice the share there (at 100 m its share of a rail's own light by 0.2 % of it), the air over a distance by less.
const AIR_KEPT: f32 = 0.01;

/// The strongest radiance a bake writes: far above any real sun, but finite,
/// so a layer bug cannot put infinity into an export or the SH projection.
const MAX_RADIANCE: f32 = 1.0e30;

/// The width a shadow caster's bloom raster is tied to when an `Env` is not told
/// the width it is baked at ([`Env::new_for_width`]): the released preview's and
/// the engine's bake width, and the end-to-end key test's.
pub const CASTER_REFERENCE_WIDTH: usize = 1024;

/// The slot a room standing on the ground (an open floor side) reads the ground's near relief from
/// (`Env::ground_slot`): empty until the app hands the planes in (`Env::with_floor_par`).
type GroundSlot = std::sync::Arc<std::sync::RwLock<Option<std::sync::Arc<floor::FloorPlanes>>>>;

/// The grid a roof's near buildings read their sky from as they are built (`NearCity::round_roof`): elevations over the
/// upper half (5.6 degrees apart) by azimuths (5.6 degrees apart).
const NEAR_SKY_ROWS: usize = 16;
const NEAR_SKY_COLUMNS: usize = 64;
/// The farthest a roof's near buildings reach round a building standing alone (`NearCity::reach`), m: about where a
/// three-storey district's roofs are under a texel of an 8192 map from a 40 m roof (8 m of height 6 km off).
const NEAR_CITY_FAR_M: f32 = 6000.0;
/// Where the skyline's ranges stand over a Mountain's valley, metres (`Env::strip_look`): beyond the valley's own ranges,
/// which settle to its flat floor by 0.7 of the coarse reach (floor kinds/mountain.rs: 21 km).
const STRIP_OVER_VALLEY_M: f32 = 21000.0;

/// The near buildings round a roof (plan hdri-integration-3 wiring 2): the kit (buildings/mod.rs) built round the
/// roof's own building and seen from its eye, in the kit's frame (x east, y up from the street, z south).
struct NearCity {
    kit: buildings::Buildings,
    /// The roof's eye in the kit's frame: the room's camera.
    eye: Vec3f,
}

impl NearCity {
    /// The kit of `kit` round the roof `room` (clamped) whose eye stands `eye` metres over the street, lit by the
    /// outside `outside` (a hybrid studio's, drawn from that eye): its sky without its key's disc, as the room's
    /// daylight reads it, and its key (the sun or the moon through the cover the map dims it by). The roof's building
    /// is the room's footprint at the north edge of the kit's middle block (the lattice keeps that block's lines), its
    /// top the roof's parapet; the kit's neighbours stand against its walls at about its height. The kit is lit in its
    /// own unit and handed back in the map's (`Buildings::in_map_unit`: its lamps under the night's adaptation). Its
    /// street trees are not set down (`Buildings::with_trees`): they are the mesh carrier's, and things standing on the
    /// ground as meshes are not drawn through a room yet, as the outside's props are not; from the presets' roofs (40 m)
    /// they stand under the deck's edge.
    fn round_roof(outside: &Env, room: &RoomParams, kit: &BuildingsParams, eye: f32, run: caster::RowRunner) -> NearCity {
        let (min, max) = room::Room::bounds(room);
        let (ox, oz) = (-0.5 * (min.x + max.x), -min.z);
        let parapet = room.parapet_m.unwrap_or(0.0);
        let roof = eye - room.camera_height_m;
        let viewer = buildings::Viewer { lo: (min.x + ox, 0.0), hi: (max.x + ox, max.z + oz), top: roof + parapet, facing: (0.0, 0.0), parapet, eye, eye_on_roof: true };
        let key = outside.measure_key();
        let without = key.map(|(term, _)| term);
        let sun = key.filter(|(term, _)| matches!(term, KeyTerm::Sun | KeyTerm::Moon(_))).map(|(_, s)| buildings::KitSun { dir: s.dir.normalize(), radiance: s.radiance, cos_radius: s.cos_radius });
        // (the kit reads its sky some four thousand times as it is built: the upper half's light on its faces and the
        // haze's colour round the horizon. An exact look marches a cloud volume on the CPU, some 3 ms a look under
        // Rooftop's Cumulus and Stratus, 12 s in all; so the outside is read once on a coarse grid, its rows spread by
        // `run`, and the kit reads that grid bilinearly: 0.6 s there)
        let started = std::time::Instant::now();
        let at = Sampling::bake(studio::ROOM_SKY_WIDTH, None);
        let rows: Vec<Mutex<Vec<Vec3f>>> = (0..NEAR_SKY_ROWS).map(|_| Mutex::new(Vec::new())).collect();
        run(NEAR_SKY_ROWS, &|j| {
            let e = (j as f32 + 0.5) / NEAR_SKY_ROWS as f32 * std::f32::consts::FRAC_PI_2;
            let row = (0..NEAR_SKY_COLUMNS)
                .map(|i| {
                    let phi = std::f32::consts::TAU * (i as f32 + 0.5) / NEAR_SKY_COLUMNS as f32;
                    outside.radiance_with(vec3f(e.cos() * phi.sin(), e.sin(), -e.cos() * phi.cos()), without, at)
                })
                .collect();
            *rows[j].lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = row;
        });
        let grid: Vec<Vec3f> = rows.into_iter().flat_map(|row| row.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner())).collect();
        let sky = |d: Vec3f| {
            let (w, h) = (NEAR_SKY_COLUMNS, NEAR_SKY_ROWS);
            if grid.len() != w * h {
                return Vec3f::default();
            }
            let u = (d.x.atan2(-d.z) / std::f32::consts::TAU).rem_euclid(1.0) * w as f32 - 0.5;
            let v = (d.y.clamp(0.0, 1.0).asin() / std::f32::consts::FRAC_PI_2 * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
            let (i0, j0) = (u.floor(), v.floor());
            let (fu, fv) = (u - i0, v - j0);
            let at = |i: i32, j: usize| grid[j.min(h - 1) * w + i.rem_euclid(w as i32) as usize];
            let (i, j) = (i0 as i32, j0 as usize);
            (at(i, j) * (1.0 - fu) + at(i + 1, j) * fu) * (1.0 - fv) + (at(i, j + 1) * (1.0 - fu) + at(i + 1, j + 1) * fu) * fv
        };
        let elevation = outside.atmo.as_ref().map_or(90.0, |atmo| atmo.sun_dir().y.clamp(-1.0, 1.0).asin().to_degrees());
        // (the outside's ground below the horizon is the skyline strip's, drawn from the strip's own eye: a look the kit
        // lets through is seated for it, `Buildings::seat`, the storey rule; a strip handed in later sets it then,
        // `Env::with_skyline_par`)
        let ground_eye = outside.skyline.as_ref().map_or(eye, |(band, _)| if band.eye_m > 0.0 { band.eye_m } else { eye });
        let kit = buildings::Buildings::in_map_unit(kit, Some(viewer), sun, ground_eye, NearCity::reach(room, kit, eye), &sky, elevation);
        log!("hdri near city: {} parts, {} buildings round the roof, in {:.1} ms", kit.city.parts.len(), kit.city.styles.len(), started.elapsed().as_secs_f64() * 1.0e3);
        NearCity { kit, eye: vec3f(ox, eye, oz) }
    }

    /// How far the kit reaches round the roof `room` (clamped) whose eye stands `eye` metres over the street: the
    /// kit's own reach (`buildings::REACH_M`), and round a building that stands alone over its district
    /// (`BuildingsParams::stands_alone`) as far as the eye sees the district's ground over the parapet: from the eye
    /// `over` metres above the coping, the coping `far` metres off at the roof's farthest corner, the ground shows past
    /// eye x far / over, so the district runs to there, and every look over the parapet meets its streets and roofs
    /// before the strip's far ground (the owner's storey rule: the town seen from above). Past NEAR_CITY_FAR_M (a very
    /// high roof, or an eye just over its coping) the strip's ground takes over, and that is logged.
    fn reach(room: &RoomParams, kit: &BuildingsParams, eye: f32) -> f32 {
        let over = room.camera_height_m - room.parapet_m.unwrap_or(0.0);
        if kit.stands_alone != Some(true) || !(over > 0.0) {
            return buildings::REACH_M;
        }
        let (min, max) = room::Room::bounds(room);
        let far = min.x.abs().max(max.x.abs()).hypot(min.z.abs().max(max.z.abs()));
        let reach = (eye * far / over).max(buildings::REACH_M);
        if reach > NEAR_CITY_FAR_M {
            log!("hdri near city: the ground over the parapet shows from {reach:.0} m; the kit reaches {NEAR_CITY_FAR_M:.0} m and the strip's ground stands past it");
        }
        reach.min(NEAR_CITY_FAR_M)
    }

    /// How far along `d` from the eye the kit meets a building or its street (m); None where it meets neither.
    fn distance(&self, d: Vec3f) -> Option<f32> {
        let ground_t = if d.y < 0.0 { -self.eye.y / d.y } else { f32::INFINITY };
        let reach = self.kit.city.reach;
        match self.kit.city.trace(self.eye, d, ground_t.min(4.0 * reach)) {
            Some(hit) => Some(hit.t),
            None if ground_t.is_finite() => {
                let p = self.eye + d * ground_t;
                (p.x * p.x + p.z * p.z < reach * reach).then_some(ground_t)
            }
            None => None,
        }
    }
}

/// A studio's room built (`Studio::build_room`) under its outside as the lookups `at` read it: the daylight through its
/// windows and open sides, the discs out there (the sun, the moon) shining in on their own, its floor's mirror of the
/// outside; standing, where the outside has a floor, on that ground, its near relief read from `slot` (the hybrid's
/// `ground_slot`). The ground past the room's mouths makes up the sky its roof hides with the room's own light. False
/// when `run` skipped a row.
fn build_room_under(studio: &mut studio::Studio, room: &RoomParams, mut outside: Option<&mut Env>, at: Sampling, slot: Option<&GroundSlot>, cancelled: &dyn Fn() -> bool, run: caster::RowRunner) -> bool {
    let seen = outside.as_deref();
    // (the room's daylight is a few hundred looks round each opening: a beacon one meets is spread over its cell)
    let lights_at = Sampling { points: room::daylight_cell(), ..at };
    let sky = |w: Vec3f| seen.map_or(Vec3f::default(), |sky| sky.radiance_with(w, None, lights_at));
    let hot: Vec<(Vec3f, f32)> = seen.map_or(Vec::new(), |sky| sky.hot_spots().iter().map(|spot| (spot.dir, spot.radius)).collect());
    let ground = seen.and_then(|o| o.floor.clone()).zip(slot).map(|(model, slot)| room_ground(model, slot.clone()));
    // (a roof's helipad lights come on as a runway's do: switched over civil dusk, laid in the night's frame and
    // standing that much dimmer against a twilight sky, their glow the street lamps' in the outside's air)
    if let Some(outside) = seen {
        let sun = atmosphere::sun_direction(&outside.params.sky.sun);
        let elevation = sun.y.clamp(-1.0, 1.0).asin().to_degrees();
        let lit = 1.0 - smoothstep(-6.0, 0.0, elevation);
        let frame = night::adaptation(sun) / night::adaptation(vec3f(0.0, -1.0, 0.0));
        let haze = outside.floor.as_ref().map_or(1.0, |floor| floor.haze());
        studio.set_room_night(lit, frame, floor::LAMP_HALO * haze, floor::NIGHT_VISIBILITY_M / haze.max(1.0e-3));
    }
    if !studio.build_room(room, &sky, &hot, ground, cancelled, run) {
        return false;
    }
    if let (Some(shell), Some(bounce)) = (outside.as_mut().and_then(|outside| outside.room_shell.as_mut()), studio.room_bounce()) {
        shell.fill = bounce;
    }
    true
}

/// The ground a room with an open floor stands on (room.rs `Ground`), read along the direction from the camera to a
/// floor point, as the outside sees it from the room's camera height (its floor's `eye_m`): the far model, under the
/// near relief where the planes in `slot` reach (their albedo under the distant map's shade, blended by their share,
/// as `floor_ground` composes them); water and ice mirror. Its mean is the far model's 30 degrees down (the
/// bounce's, as `cloud_floor` reads it).
fn room_ground(model: floor::FloorModel, slot: GroundSlot) -> room::Ground {
    let mean = vec(model.mean_albedo(30f32.to_radians()));
    let rough = model.kinds_recipe().roughness;
    let model = std::sync::Arc::new(model);
    // A road's guardrail runs on through the room: the room draws it there by its own light, and the soft dark it
    // leaves on the ground under its beam.
    let rail = model.has_rail().then(|| {
        let (seen, hidden) = (model.clone(), model.clone());
        std::sync::Arc::new(room::GroundRail {
            seen: Box::new(move |d, texel, reach, irradiance| rail_in_room(&seen, d, texel, reach, irradiance)),
            hidden: Box::new(move |d, texel| hidden.rail_contact(d, texel)),
        })
    });
    let lamps = None;
    // a 2048 wide map's texel: the room's own floor detail (its LINE_FOOT)
    let texel = std::f32::consts::TAU / 2048.0;
    let at = move |pos: Vec3f| {
        let len = pos.length();
        let d = if len > 1.0e-6 { pos / len } else { Vec3f { x: 0.0, y: -1.0, z: 0.0 } };
        let far = model.sample(d, texel);
        let near = slot.read().ok().and_then(|planes| planes.as_ref().and_then(|planes| planes.sample(d)));
        let albedo = match near {
            Some((t, w)) => far.albedo.mix(far.near_albedo(vec(t.albedo)), w.min(1.0)),
            None => far.albedo,
        };
        let water = (far.water + far.ice).min(1.0);
        room::GroundAt { albedo, gloss: 0.04 + 0.9 * water, roughness: rough + (0.04 - rough) * water }
    };
    room::Ground { at: std::sync::Arc::new(at), mean, rail, lamps }
}

/// A studio's room (room.rs) built into `studio` against the outside `window_sky` (a hybrid studio's scene, or the
/// lightless copy a window filled with sky looks out at): its sky through the windows and open walls, the discs out
/// there shining in on their own, and the outside's ground read through `slot` (made here when there is none yet, kept
/// when the room is built again); then the room's bounce makes up the sky its roof hides from the ground past its
/// mouths. False when it stopped.
/// The room is always built against its outside's far ground: the near planes the app may already have handed in
/// (`with_floor_par`) are the ground seen from the camera, in the room's own shadow, and the room's light through its
/// mouths looks at the ground they see (room.rs `Opening::daylight_and_halves`); so the room's light is the same
/// whichever of the strip and the planes arrives first. The same holds for the room's own ground (an open floor's,
/// `room_ground`): its slot is emptied while the room is built and filled again after, so it reads the planes when
/// it is drawn, never while it is built.
/// The outside is read as the lookups `at` read it: the bake's sky width when the map is made, the width the outside's
/// cloud records were attached at once a room has been lit again by them (`Env::room_width`, `relight_room`).
fn build_studio_room(studio: &mut studio::Studio, room: &RoomParams, window_sky: &mut Option<Box<Env>>, slot: &mut Option<GroundSlot>, at: Sampling, cancelled: &dyn Fn() -> bool, run: caster::RowRunner) -> bool {
    let near = window_sky.as_mut().map(|outside| (outside.floor_planes.take(), outside.floor_match.take()));
    let held = slot.as_ref().and_then(|slot| slot.write().unwrap_or_else(|poisoned| poisoned.into_inner()).take());
    let built = build_studio_room_far(studio, room, window_sky, slot, at, cancelled, run);
    if let (Some(slot), Some(planes)) = (slot.as_ref(), held) {
        *slot.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(planes);
    }
    if let (Some(outside), Some((planes, matched))) = (window_sky.as_mut(), near) {
        (outside.floor_planes, outside.floor_match) = (planes, matched);
    }
    built
}

/// A studio's office (`RoomParams::office`, office/app.rs) built into `studio` as its base, under the outside
/// `window_sky` (the hybrid's outdoor scene, drawn from the storey's eye): that outside baked without its key, its key,
/// and the office's lamps in the scene's unit under the night's adaptation of `params`' sky. The outside's own
/// measurements and the office are kept for the same scene (office/app.rs `build`). False when cancelled.
fn build_studio_office(studio: &mut studio::Studio, room: &RoomParams, window_sky: Option<&Env>, params: &HdriParams, cancelled: &dyn Fn() -> bool, run: caster::RowRunner) -> bool {
    let (Some(office), Some(outside)) = (room.office.as_ref(), window_sky) else { return true };
    let room = room.clamped();
    let office = office.clone();
    let unit = night::adaptation(atmosphere::sun_direction(&weather::weathered_sky(&params.sky).sun));
    // (the key: what the outside draws, the skyline's strip it holds and the office's own settings; not the camera)
    let mut drawn = outside.params.clone();
    drawn.studio = StudioParams::default();
    let strip = outside.skyline.as_ref().map(|(band, turn)| (std::sync::Arc::as_ptr(band) as usize, *turn));
    let key = format!("{}|{strip:?}|{}|{:?}", drawn.to_json(), makepad_draw::makepad_micro_serde::SerJson::serialize_json(&office), room.roof_m);
    let built = office::app::build(key, &office, room.roof_m.is_none(), unit, || {
        let map = outside.bake_par(office::app::OUTSIDE_WIDTH, |n, f| run(n, f));
        if cancelled() {
            return None;
        }
        let sun = outside.sun();
        let keyless = match sun {
            Some(_) => outside.bake_keyless_par(&map, |n, f| run(n, f)).unwrap_or(map),
            None => map,
        };
        (!cancelled()).then_some((keyless, sun))
    }, run);
    let Some(built) = built else { return false };
    let eye = office::app::InStudio::eye_of(&room, office.size());
    studio.set_office(built, eye);
    !cancelled()
}

/// `build_studio_room`'s build itself: `build_room_under` at `at`, against `window_sky`, with the ground's slot made
/// when the outside has a floor and there is none yet.
fn build_studio_room_far(studio: &mut studio::Studio, room: &RoomParams, window_sky: &mut Option<Box<Env>>, slot: &mut Option<GroundSlot>, at: Sampling, cancelled: &dyn Fn() -> bool, run: caster::RowRunner) -> bool {
    if window_sky.as_ref().is_some_and(|outside| outside.floor.is_some()) {
        slot.get_or_insert_with(|| std::sync::Arc::new(std::sync::RwLock::new(None)));
    }
    build_room_under(studio, room, window_sky.as_deref_mut(), at, slot.as_ref(), cancelled, run)
}

/// A road's guardrail where it runs through a room standing on the road (`room::GroundRail`): the faces the look along
/// `d` meets nearer than `reach` metres, shaded as `Env::street_lamps_over` shades them (the zinc and its dirt, the
/// grass round the posts) but lit by the room, `irradiance(point, normal)` (its lights, its bounce, the day through
/// its openings), never by a sky and a key it cannot see. The steel mirrors the room: what a face turned along the
/// mirrored look takes of the room's light, over pi; where that look meets the rail again, its own shaded steel.
fn rail_in_room(floor: &floor::FloorModel, d: Vec3f, texel: f32, reach: f32, irradiance: &dyn Fn(Vec3f, Vec3f) -> Vec3f) -> (f32, Vec3f) {
    let pi = std::f32::consts::PI;
    // The room's light on the faces one lookup meets, taken once at the first of them as the light on six faces turned
    // along the axes and blended by the normal's squares (an ambient cube): those faces lie millimetres apart and the
    // room lights them without hard shadows, so six sums of the room's lights stand in for two at every ray the
    // lookup casts at the rail.
    let cube: std::cell::OnceCell<[Vec3f; 6]> = std::cell::OnceCell::new();
    let irradiance = |p: Vec3f, n: Vec3f| -> Vec3f {
        let c = cube.get_or_init(|| {
            let axis = |x: f32, y: f32, z: f32| irradiance(p, vec3f(x, y, z));
            [axis(1.0, 0.0, 0.0), axis(-1.0, 0.0, 0.0), axis(0.0, 1.0, 0.0), axis(0.0, -1.0, 0.0), axis(0.0, 0.0, 1.0), axis(0.0, 0.0, -1.0)]
        });
        let pick = |v: f32, plus: Vec3f, minus: Vec3f| (if v >= 0.0 { plus } else { minus }) * (v * v);
        pick(n.x, c[0], c[1]) + pick(n.y, c[2], c[3]) + pick(n.z, c[4], c[5])
    };
    let shade = |p: Vec3f, face: Vec3f, material: tri_bvh::TriMaterial| -> Vec3f {
        match material {
            tri_bvh::TriMaterial::Rail => {
                let zinc = guardrail::zinc(p, p.length() * texel);
                let n = if zinc.tilt == Vec3f::default() { face } else { (face + zinc.tilt).normalize() };
                let dirt = guardrail::dirt(p, p.y + floor.eye_m(), p.length() * texel);
                let steel = dirt.stain * (zinc.tone * (1.0 - dirt.cover));
                let matt = (steel * LAMP_ALBEDO[material as usize] + dirt.albedo) * irradiance(p, n) * (1.0 / pi);
                let v = -p.normalize();
                let m = (n * (2.0 * n.dot(v)) - v).normalize();
                let off = p + face * 0.004;
                let around = if floor.blocked(off, m) { matt * RAIL_SELF } else { irradiance(off, m) * (1.0 / pi) };
                let fresnel = RAIL_F0 + (1.0 - RAIL_F0) * (1.0 - n.dot(v).clamp(0.0, 1.0)).powi(5);
                matt + steel * around * fresnel
            }
            tri_bvh::TriMaterial::Grass => {
                // (a blade's foot stands in its tuft's shade)
                let open = ((p.y + floor.eye_m()).max(0.0) / BLADE_OPEN_M).clamp(0.0, 1.0);
                let e = irradiance(p, vec3f(0.0, 1.0, 0.0)) * (BLADE_ROOT + (1.0 - BLADE_ROOT) * open.sqrt());
                blade_colour(floor, p) * e * (1.0 / pi)
            }
            _ => Vec3f::all(LAMP_ALBEDO[material as usize]) * irradiance(p, face) * (1.0 / pi),
        }
    };
    let seen = floor.rail_seen_within(d, texel, 0.0, reach, &shade);
    (seen.housing, seen.colour)
}

/// A grass blade's own colour at `p` (the map's frame) round a guardrail's posts: the field's green in the blade's
/// own shade (blades a centimetre apart differ), yellowing to its tip.
fn blade_colour(floor: &floor::FloorModel, p: Vec3f) -> Vec3f {
    let height = (p.y + floor.eye_m()).max(0.0);
    let own = noise::value3(p.x / 0.012, 0.0, p.z / 0.012, 0x6ee5);
    let field = floor.field_albedo();
    let green = vec3f(field[0], field[1], field[2]) * (BLADE_GAIN * (0.75 + 0.5 * own));
    let tip = ((height - 0.6 * BLADE_OPEN_M) / BLADE_OPEN_M).clamp(0.0, 1.0) * (0.3 + 0.7 * own);
    green * vec3f(1.0 + 0.5 * tip, 1.0 + 0.25 * tip, 1.0 - 0.2 * tip)
}

/// Sub-samples per axis for a texel that touches a hot spot.
const HOT_SAMPLES: usize = 8;

/// How far before a foot of what stands on a stadium's turf its uncut blades are seen from (`Env::stadium_over`): the
/// turf their colour is taken from, clear of the foot's own shadow behind it.
const STADIUM_FOOT_BEFORE_M: f32 = 0.08;
/// The uncut row's blades before a board stand about this tall at most (stadium.rs `ROW_LONGER` over the cut), and the
/// row is this deep (pitch.rs `UNCUT_M`): where a look meets them, at most that far before the foot.
const STADIUM_ROW_TOP_M: f32 = 0.2;
const STADIUM_ROW_DEEP_M: f32 = 1.0;

/// A feature is refined while its radius is under this many texels; a wider one is resolved by the grid itself, unless
/// it is crossed ([`HotSpot::crossed`]) and takes a lattice ([`crossed_lattice`]).
const HOT_MAX_TEXELS: f32 = 6.0;
/// A crossed disc ([`HotSpot::crossed`]) is sampled by at least this many distinct rows (and columns) across its
/// diameter, whatever the map's width: by a lattice over the texels it touches ([`crossed_lattice`]), or over its own
/// square where it is too small in a texel for that ([`DiscSquare`]). A cloud deck seen near the horizon is
/// foreshortened into bands a hundredth of a degree thin: over the Sunset preset's disc an 8 x 8 grid's 14 rows (1024
/// wide) held 0.97 of the light a fine grid passes and its 28 (2048 wide) 1.05; from about 150 rows on every lattice
/// measured over the texels from 1024 wide up held it to 0.2 % (Sunset, Stratocumulus low sun).
const CROSSED_ROWS: f32 = 256.0;
/// The fewest lattice points a crossed disc's texel takes where the 8 x 8 grid would refine it anyway (a disc under
/// HOT_MAX_TEXELS texels wide): about the grid's 64 points, in 55 rows and 55 columns against the grid's 8.
const CROSSED_LEAST: usize = 55;
/// How far past a crossed disc's outer edge its lattice reaches, in texels: half a texel's diagonal (0.71) and a
/// little, every texel whose footprint the disc can touch. The rest of the hot spot's reach keeps the 8 x 8 grid.
const CROSSED_REACH_TEXELS: f32 = 0.75;
/// A cloud whose pass varies over the sun's disc by at most this share of its mean leaves the disc plain: any sampling
/// of the disc's light through it is a weighted mean of that pass, within that spread of the true one, so the 8 x 8
/// grid's map stays as it was, bit for bit.
const CROSSED_SPREAD: f32 = 0.005;


/// The direction helpers, the key light's type and the IBL preparation are
/// makepad free's (`makepad_render::env_map`); the sky and sun maths too.
pub use makepad_render::env_map::{arr, az_el_from_dir, dir_from_az_el, rotate_y, vec, EnvSun};
use makepad_render::{sky, sun};

/// The prefix Scene3D's `@names` give the presets (`@hdri_golden_hour`):
/// `hdri_` and the preset's name, lowercase with `_` for spaces and dashes.
pub const HDRI_PREFIX: &str = "hdri_";
/// A preset named in a Scene3D document is baked at this width.
pub const PROCEDURAL_HDRI_WIDTH: usize = 1024;
/// The presets as Scene3D names them, in `presets::PRESET_NAMES` order:
/// [`HDRI_PREFIX`] and the preset's name, lowercase with `_` for spaces and
/// dashes (`presets::preset` ignores case and treats '-', '_' and ' ' alike,
/// so the suffix resolves). Written out so the names read at a glance; a test
/// holds the two together.
pub const PRESET_ENVIRONMENTS: &[&str] = &[
    "hdri_clear_noon", "hdri_golden_hour", "hdri_sunset", "hdri_overcast", "hdri_blue_hour", "hdri_moonlit_night", "hdri_starry_night", "hdri_stratocumulus_low_sun", "hdri_stratocumulus_high_sun", "hdri_altocumulus", "hdri_cumulus", "hdri_stratus", "hdri_cirrus", "hdri_cirrostratus",
    "hdri_after_rain", "hdri_overcast_and_wet", "hdri_heavy_rain", "hdri_misty_winter_morning", "hdri_snowy_sunny_day", "hdri_after_the_shower", "hdri_thunderstorm",
    "hdri_three_point", "hdri_top_softbox", "hdri_rim_pair", "hdri_overcast_dome", "hdri_ring_light", "hdri_product_table", "hdri_white_cyc",
    "hdri_small_dark_studio", "hdri_wooden_daylight", "hdri_neon_studio", "hdri_umbrella_cyc", "hdri_car_studio",
    "hdri_car_showroom", "hdri_hexagon_studio", "hdri_road_tunnel", "hdri_bridge", "hdri_bridge_at_night", "hdri_led_portal", "hdri_open_boxes", "hdri_umbrellas", "hdri_open_loft", "hdri_factory_hall", "hdri_parking_garage", "hdri_hangar", "hdri_hangar_at_night", "hdri_rooftop_at_dusk", "hdri_rooftop", "hdri_rooftop_in_the_clouds", "hdri_rooftop_car_park_at_dusk", "hdri_country_road", "hdri_runway", "hdri_runway_at_night", "hdri_runway_approach_at_night", "hdri_runway_at_dusk", "hdri_bounce_cards", "hdri_fluorescent_banks", "hdri_led_kit", "hdri_backlit_scrim", "hdri_lighting_kit",
    "hdri_evening_lake", "hdri_desert_dunes", "hdri_city_at_dusk", "hdri_city_at_night", "hdri_northern_lights", "hdri_milky_way", "hdri_ringed_giant_over_a_moon", "hdri_inside_a_nebula", "hdri_red_dwarf", "hdri_black_hole", "hdri_tropical_beach", "hdri_stadium_at_night",
    "hdri_cathedral",
    "hdri_yacht_aft_deck", "hdri_yacht_aft_deck_at_blue_hour", "hdri_yacht_aft_deck_at_night", "hdri_yacht_foredeck", "hdri_yacht_foredeck_at_blue_hour", "hdri_yacht_foredeck_at_night",
    "hdri_cubicle_office", "hdri_server_room", "hdri_server_room_at_night",
    "hdri_desert_oasis",
    "hdri_summit_with_ruin",
    "hdri_mountain_ranges",
    "hdri_round_tunnel",
    "hdri_arch_bridge",
    "hdri_arch_bridge_at_night",
    "hdri_above_the_clouds",
];

/// Material albedos by `tri_bvh::TriMaterial` (pole, light, housing, guardrail's galvanised steel matt share, grass).
const LAMP_ALBEDO: [f32; 5] = [0.16, 0.7, 0.45, 0.06, 0.0];
/// A guardrail's steel is a metal: it mirrors its surroundings by RAIL_F0 head-on (Schlick's Fresnel from there),
/// blurred over RAIL_SPREAD radians (weathered zinc is a rough mirror): the sky as a lake mirrors it (`lobe_sky`,
/// `mirrored_sky`), RAIL_SKY_MEAN of it the whole sky's mean (the wide foot of a rough mirror's lobe, as ice blurs
/// its mirror), and under the horizon the verge and the asphalt, of albedo RAIL_GROUND, lit as level ground
/// (`FloorLit::bounce`); the key light shows as a GGX lobe of alpha RAIL_ALPHA along the beam's crests. Each zinc
/// crystal turns the normal and takes its own roughness and tone (`guardrail::zinc`), so each mirrors another part
/// of the sky; road grime and rust lie over the zinc (`guardrail::dirt`), matt, hiding the steel under them.
const RAIL_GROUND: f32 = 0.14;
/// The blades of grass round a guardrail's posts (`TriMaterial::Grass`): each reflects BLADE_GAIN times the field's
/// albedo (the field's is a canopy's, its own shade in it), darker at its root, where the blades round it hide the
/// sky (BLADE_ROOT of its light there, all of it from BLADE_OPEN_M up), paler and yellower at its tip; a leaf passes
/// BLADE_PASS of the key's light through, so its far side is lit too.
const BLADE_GAIN: f32 = 1.7;
const BLADE_ROOT: f32 = 0.3;
const BLADE_OPEN_M: f32 = 0.16;
const BLADE_PASS: f32 = 0.7;
/// Where the rail stands in its own way (`FloorModel::blocked`): a face the key light cannot reach takes none of
/// it, and a mirrored look that meets the rail again sees shaded steel, this share of the ground's light.
const RAIL_SELF: f32 = 0.45;
const RAIL_F0: f32 = 0.55;
const RAIL_SPREAD: f32 = 0.22;
const RAIL_SKY_MEAN: f32 = 0.3;
const RAIL_ALPHA: f32 = 0.26;
/// How far off a room's axis the ground's road may bow at the room's mouth before its bend is moved past the mouth
/// (metres; the road's lanes are 3.5 m wide).
pub const ROOM_BEND_SAGITTA_M: f32 = 0.5;

/// What a camera balanced at `kelvin` makes of the display's white (the generator's sky and sun, D65): the inverse of
/// that colour temperature's white (`studio::kelvin_to_rgb`, on the Planckian locus), at luminance 1, so a light at
/// `kelvin` reads white, as a camera's kelvin setting makes it, and the rest of the map keeps its brightness. 6500 K
/// is therefore not the display's white: the locus there lies a little under D65 (Duv about -0.003), so a camera
/// balanced at 6500 K turns the map about 5 % greener (r/g 0.94, b/g 0.95); only None keeps the display's white.
fn camera_white(kelvin: f32) -> Vec3f {
    let k = studio::kelvin_to_rgb(kelvin);
    let t = vec3f(1.0 / k.x.max(1.0e-3), 1.0 / k.y.max(1.0e-3), 1.0 / k.z.max(1.0e-3));
    t / crate::sky::luminance(t)
}

/// `c` through the camera's white (`Env::white`), channel by channel.
fn tinted(c: Vec3f, white: Vec3f) -> Vec3f {
    vec3f(c.x * white.x, c.y * white.y, c.z * white.z)
}

/// What a bake asks of its marched cloud volumes ([`Env::new_for_bake_par`]; cloud volumes design §12.1). The default
/// is a released bake whose clouds the CPU may march: every grid filled, as `Env::new_for_width_par`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BakeIntent {
    /// A held bake's (a drag's, design §5.7): a volume's sun-depth grid fills only the coarse level that no released
    /// bake left, and reads the fine one where one did.
    pub held: bool,
    /// Its cloud volumes go to the GPU in the export mode (the app's preview at its GPU widths, an export at
    /// GPU_FROM_WIDTH and wider): a volume whose type's export shader marches its own sun (a Stratocumulus, an
    /// Altocumulus, a Cumulus) leaves its sun-depth grid unfilled where nothing on the CPU reads it, and a CPU march
    /// fills it first ([`Env::with_clouds_on_cpu_par`]).
    pub clouds_on_gpu: bool,
}

/// One environment, ready to sample: every layer is built once in `new`, so
/// `radiance` is cheap enough to call per texel from many threads (the struct
/// stays `Send + Sync`; A1's test pins that).
pub struct Env {
    /// Clamped copy of the parameters the layers were built from.
    params: HdriParams,
    /// 2^intensity_ev, applied last so every layer keeps its own units.
    scale: f32,
    /// The camera's white balance (`HdriParams::white_balance_k`), applied last with `scale`: what the camera balanced
    /// there makes of the display's white, at luminance 1; (1, 1, 1) when the map keeps the display's white, so such a
    /// map is as it was, bit for bit.
    white: Vec3f,
    /// The studio backdrop (Studio mode) and the light overlay (both modes).
    studio: studio::Studio,
    /// The clear sky; Some exactly in Sky mode. The three Sky layers (atmosphere,
    /// clouds, night) are all built in the map's own, unrotated frame.
    atmo: Option<atmosphere::Atmosphere>,
    /// Cloud deck and cirrus; Some in Sky mode when there is any cover.
    clouds: Option<clouds::CloudLayer>,
    /// Stars, moon and glow; Some exactly in Sky mode.
    night: Option<night::NightSky>,
    /// The bodies in the sky (plan hdri-space); Some in Sky mode when the sky lists any but its sun.
    bodies: Option<bodies::SkyBodies>,
    /// The first star in the sky's bodies, the scene's sun (plan hdri-space): the sun's disc draws its limb and colour
    /// (`Atmosphere::with_star`), and its spots, bloom and corona are laid over it here.
    key_star: Option<KeyStar>,
    /// Light on the clouds, gathered once per map: the direct sun at the 2D
    /// layer's height and at the volume's, and the ambient of the day sky plus
    /// the night (glow and moonlit air).
    cloud_sun: Vec3f,
    volume_sun: Vec3f,
    cloud_ambient: Vec3f,
    /// A town's lamps' light on the 2D layer's base and on the volume's, by where each view meets it
    /// (`NightSky::town_below`): None without a town's glow, so every other map is lit as it was.
    cloud_town: Option<night::TownBelow>,
    volume_town: Option<night::TownBelow>,
    /// The sky a window filled with sky (GoboParams::fill_sky) looks out at
    /// in Studio mode: a Sky-mode Env of the same parameters with no lights,
    /// no rotation and no intensity. None in Sky mode (the base layer is the
    /// sky there) and when no light asks for it, so every other map costs
    /// what it did before.
    window_sky: Option<Box<Env>>,
    /// The room this Env is a hybrid studio's outside of, as a box round the camera (`room::Room::bounds`): what of
    /// the road's guardrail stands inside it the room draws by its own light, so this Env draws only what lies past
    /// it. None for every other Env.
    room_box: Option<(Vec3f, Vec3f)>,
    /// That room's shell where it stands on the ground (a tunnel, a bridge): the ground past its mouths lies in the
    /// shadow of its roof or deck and under the sky it hides (`room::Shell`). None for every other Env.
    room_shell: Option<room::Shell>,
    /// The near buildings round a roof this Env is the outside of (`NearCity`, buildings/mod.rs): drawn over the
    /// skyline and the sky from the roof's eye (`base_at`). None for every other Env.
    near_city: Option<std::sync::Arc<NearCity>>,
    /// The shadow a light's gobo throws onto the studio backdrop (Studio
    /// mode only: a sky has no floor for it to fall on).
    backdrop_gobo: Option<gobo::BackdropGobo>,
    /// A loaded image as the base, or as its part below the horizon (1b).
    /// None when the params name none or the caller's ImageSet lacks it.
    base_image: Option<composite::BaseImage>,
    /// The marched cloud volume (1b); Some in Sky mode when `sky.volumetric`
    /// is set and there is coverage and density, and no image is the whole
    /// base. With the tick on `clouds` is the cirrus veil alone (D8), so a
    /// volume of no density draws no clouds.
    volumetric: Option<volumetric::VolumetricClouds>,
    /// The cloud layers (cloud_stack.rs, design §2.1); Some in Sky mode when the sky has a stack with anything to draw
    /// and no image is the whole base. `clouds` and `volumetric` are None on a stack.
    cloud_stack: Option<cloud_stack::CloudStack>,
    /// The weather drawn over the dry sky (1b); None in fair weather and
    /// under an image that is the whole base (D6).
    weather: Option<weather::Weather>,
    /// The lightning layers' bolts on a map that has no weather (the weather draws them when it has one, under its rain
    /// and fog); None without such layers.
    lone_bolts: Option<weather::Bolts>,
    /// The sun's light under the clouds, for the fog and the ground's gain:
    /// its irradiance at the ground times the cover along the sun.
    weather_sun: Vec3f,
    /// What a built cloud stack passes toward the sun's and the moon's discs, the key's cone mean (design §2.4),
    /// measured once as the map is built. None without a built stack, whose maps keep the centre sample.
    disc_covers: Option<DiscCovers>,
    /// A held bake's clouds ([`Self::with_held_clouds`], design §5.7): 2 self-shadow steps and 2-octave shadows
    /// between layers. False for released bakes and exports.
    held_clouds: bool,
    /// Its build left a cloud volume's sun-depth grid to the GPU (`BakeIntent::clouds_on_gpu`) and with it the light
    /// under the clouds measured on the CPU's march: the GPU's records measure it (`attach_cloud_records_in`), or a CPU
    /// march first fills and measures both ([`Self::with_clouds_on_cpu_par`]).
    clouds_deferred: bool,
    /// The dome's light under the clouds, for the rain haze and the fog: the
    /// dry sky's mean radiance as this map draws it (`dome_light`; again on the
    /// GPU's records of its cloud volumes once they are attached,
    /// `attach_cloud_records_in`). Measured with `ground_gain`; zero where that
    /// is not measured.
    dome: Vec3f,
    /// What the sky's cover does to the light on the ground, per channel: the
    /// light this map's sky puts on it (the dome as drawn, the sun and the
    /// moon through the cover) over the light the clear sky lit it with
    /// (D7). Measured wherever clouds, a volume or a weather stand over the
    /// generated ground, whether or not a weather is built (the Overcast
    /// preset closes its deck with the Clouds alone); exactly 1 when nothing
    /// covers the sky, and 1 where it is not measured (Studio mode, a fair sky
    /// with no clouds, an image that is the whole base).
    ground_gain: Vec3f,
    /// How the cover relights the air between a viewer at a height of its own and the ground, per part of its light
    /// (`weather::AirRelight`): measured with `ground_gain`; None without a viewer height, where the gain is not
    /// measured, and where nothing covers the sky outside a modern cloud stack (`measure_air_relight`), whose ground
    /// side takes the gain alone, as before.
    air_relight: Option<weather::AirRelight>,
    /// The width of the GPU's records of the cloud volumes the light under the clouds was measured on
    /// (`measure_drawn_light`), whose texel's lookups read them: the skyline's light reads the sky the same way
    /// (`skyline_light`). None where that light is `Env::new`'s, along exact directions (no records, or records of the CPU
    /// mode).
    drawn_light_width: Option<usize>,
    /// The skyline's strip and its turn (degrees), laid over the base in
    /// `base_at`: Some exactly in Sky mode with `params.skyline` on and a band
    /// in the images ([`Self::has_skyline`]).
    skyline: Option<(std::sync::Arc<skyline::SkylineBand>, f32)>,
    /// The skyline's lights by region (`skyline::BandPeaks`), for a caster's
    /// bloom (`base_peak`): built once, with the band.
    city_peaks: Option<skyline::BandPeaks>,
    /// The ground the strip runs on into below it (`skyline::BandSkirt`),
    /// built once, with the band; Some exactly with `skyline`.
    city_skirt: Option<skyline::BandSkirt>,
    /// The low deck the strip's towers stand into (`CloudStackParams::city_into_deck`), None where they stand in front.
    city_deck: Option<skyline::CityDeck>,
    /// The width the casters' bloom was rastered for (`new_for_width`), so
    /// [`Self::with_skyline`] rasters it again as the build did.
    bloom_width: usize,
    /// The key ([`Self::key`]), measured on the engine's first ask and kept
    /// (D15, M5): the app's preview bakes never ask, and a held drag paid the
    /// key's integrals on every bake.
    measured_key: OnceLock<Option<(KeyTerm, EnvSun)>>,
    /// The floor's far model (plan hdri-8, `floor.rs`): Some exactly in Sky
    /// mode with `params.floor` on and no image that is the whole base. It
    /// gives the ground below the horizon its albedo, its water and its ice;
    /// None draws the atmosphere's flat ground of `ground_color`, as before.
    floor: Option<floor::FloorModel>,
    /// The floor's planes (plan hdri-8 T2), the near relief the app renders on the graphics card and attaches
    /// ([`Self::with_floor_par`]); None until then, and the far model is then the whole floor.
    floor_planes: Option<std::sync::Arc<floor::FloorPlanes>>,
    /// A room standing on the ground (an open floor side): the slot its ground reads the near relief from, filled when
    /// the planes are handed in (`with_floor_par`); None otherwise.
    ground_slot: Option<GroundSlot>,
    /// The width a studio's room was last lit at: the bake's sky width (`studio::ROOM_SKY_WIDTH`) from `Env::new`, the
    /// width its outside's cloud records were attached at after `relight_room`. A room built again (the strip's
    /// arrival, `with_skyline_par`) reads its outside at this width, so it keeps the records' light.
    room_width: usize,
    /// The map's light as the planes are composed with it, measured once with the floor (default without one).
    floor_lit: floor::FloorLighting,
    /// How the far ground carries on the planes' lit mean and texture where they hand over (`floor::FloorMatch`),
    /// measured when they are attached; None without planes.
    floor_match: Option<floor::FloorMatch>,
    /// The lights a rippled lake glitters with (`floor::glitter`): direction (map frame), irradiance at normal
    /// incidence through the cover, angular radius. Empty unless the floor's water has ripples.
    glints: Vec<(Vec3f, Vec3f, f32)>,
    /// A held bake's lake mirror (`with_held_floor_par`, plan hdri-8 T2's held lever): the sky its water mirrors,
    /// read from a coarse table instead of looked up along every texel's mirror, the discs' reflections drawn as
    /// glitter. None for a released bake, and again once a strip or planes are attached.
    held_mirror: Option<MirrorSky>,
    /// A released bake's table of the sky its lake mirrors (`mirrored_sky`), MIRROR_LOBE_W wide: the facets of
    /// rippled water spread its mirror round the one exact lookup it takes (`floor_waters`). Its rows are made as the
    /// water first reads them, and made again once a strip or planes are attached.
    lobe_sky: MirrorSky,
    /// A wet runway's lights in its damp film, at every texel's centre of the preview bakes of one width
    /// (`RunwayMirror`, `Env::runway_mirror_for`): made as a bake first reads a row, read by the antialiasing bakes'
    /// jittered lookups. None but on a wet floor with a runway's lights; dropped once a strip or planes are attached.
    runway_mirror: Mutex<Option<std::sync::Arc<RunwayMirror>>>,
    /// The football stadium round the viewer (plan hdri-stadium stage 3, `stadium.rs`): Some in Sky mode with its block
    /// on, made once the floor's light is measured (its light takes the map's sky and sun through it). None draws every
    /// map as before, bit for bit.
    stadium: Option<std::sync::Arc<stadium::Stadium>>,
}

/// The scene's sun as a star (`Env::key_star`): its look, the share of its disc the bodies in front of it leave (its
/// bloom goes with it), and whether a body stands in front of any of it (the bodies' outlines over the texels the bake
/// refines are then ramped over a sub-sample, `Env::body_edge`, so a covered disc leaks no bright edge).
struct KeyStar {
    look: bodies::StarLook,
    /// Its disc's centre radiance above the air (its bloom's peak), worked out once per map.
    peak: Vec3f,
    shown: f32,
    crossed: bool,
}

/// The first star in the sky's bodies (plan hdri-space) is the scene's sun: the sun stands where the star stands, by
/// hand, and its disc is the star's size (the sun disc's own range, to 20 degrees), sharp-edged (the sun disc's switch
/// still hides it; its light and its halo stay). Its limb, colour, light, spots and halo are the star's
/// (`Env::new_for_bake_par`). Without a star the params are left as they
/// are. (The sky draws its disc lifted by the air's refraction, `Atmosphere::disc_dir`: the sun is put that much
/// lower, so the disc is seen where the star stands and a body placed over it covers it.)
fn follow_key_star(params: &mut HdriParams) {
    let Some(star) = params.sky.bodies_drawn().iter().find(|b| b.is_star()).cloned() else { return };
    let seen = star.elevation_deg.to_radians();
    let elevation_deg = (seen - atmosphere::refraction(seen)).to_degrees().max(-90.0);
    params.sky.sun = SunParams { mode: "manual".to_string(), elevation_deg, azimuth_deg: star.azimuth_deg, ..params.sky.sun.clone() };
    params.sky.sun_disc = SunDiscParams { size_deg: star.size_deg.clamp(0.1, STAR_SIZE_RANGE.1), softness: 0.0, visible: params.sky.sun_disc.visible };
}

/// The air of a sky in open space (plan hdri-space): `air` with no haze, air, ozone or stratosphere, and with no
/// `floor` a black ground (nothing of the atmosphere's ground under the horizon).
fn space_air(air: &AtmosphereParams, floor: bool) -> AtmosphereParams {
    AtmosphereParams {
        haze: 0.0,
        air: 0.0,
        ozone: 0.0,
        stratosphere: Some(0.0),
        ground_color: if floor { air.ground_color } else { [0.0; 3] },
        ..air.clone()
    }
}

/// What one bake hands each of its lookups: the cloud march it reads, when it
/// has one, and the angular size of its texels (radians; 0 for a lookup along
/// one exact direction), over which a line thinner than a texel is averaged
/// (the lightning's channel, D7). `bare` leaves out the sky's points, the
/// sun's and the moon's discs and the stars, which a few looks round the
/// horizon cannot sample (`Env::skyline_light`'s ring, as `dome_light`).
/// `unveiled` leaves out the weather's veil (its rain haze, virga and fog)
/// and the bolt it stands in front of: the base behind them, which the
/// skyline's strip is lit and grounded by and the map then veils once
/// (`base_at`, `skyline::over_veiled`). Without a weather it changes nothing.
/// `even_ground` reads a wet ground with its puddles at their mean share
/// (`weather::Puddles::Even`): the strip's ground ring and the skirt's hold, a
/// few looks that would otherwise land on a puddle or between them. The map's
/// own ground keeps its puddles. A dry ground is unchanged.
/// `damp_ground` reads a wet ground without its puddles (`weather::Puddles::Dry`):
/// the strip's own ground, the ground between the puddles. It takes precedence
/// over `even_ground`.
/// `water_ground` reads a wet ground all under water (`weather::Puddles::Full`):
/// the floor's puddles where they lie over the strip's floor (`Env::under_band`).
/// `no_aurora` leaves the aurora out (plan hdri-7 D12: the strip's aurora rings are the sea's rings less the same
/// rings without it).
/// `floor_bed` reads a floor's water and ice as their bed (plan hdri-8 T7): the strip's ground ring over a floor, which
/// its sea takes as the bottom it shows through its water as the floor's water does (`SkyLight::host_floor`, D2), so
/// what the water mirrors is not taken twice.
#[derive(Clone, Copy, Default)]
struct Sampling<'a> {
    cache: Option<&'a volumetric::CloudCache>,
    /// The GPU records the cloud volumes read (`cloud_volume_gpu::VolumeRecords`): the attached ones but in an
    /// antialiasing bake, which reads its own (design §12.1 item 10).
    gpu: cloud_volume_gpu::VolumeRecords<'a>,
    texel: f32,
    bare: bool,
    unveiled: bool,
    even_ground: bool,
    damp_ground: bool,
    water_ground: bool,
    no_aurora: bool,
    floor_bed: bool,
    /// The ground side's horizon ring a bake made once (`Env::horizon_ring`), which its texels read; None, a lookup
    /// works out the ratios it needs the same way.
    horizon: Option<&'a [Vec3f]>,
    /// A wet runway's lights in its damp film at the bake's texel centres (`RunwayMirror`), which its lookups read at
    /// the texel they fall in; None, a lookup works them out along its own direction.
    runway_mirror: Option<&'a RunwayMirror>,
    /// How wide (radians) the cell is that a lookup stands for where wider than its texel: a room's daylight looks
    /// round its openings (`room::daylight_cell`). Point lights (the near city's beacons) spread their light over it,
    /// so a look that meets one takes its share of the cell, not a texel's worth over the whole cell. 0: the texel.
    points: f32,
}

impl<'a> Sampling<'a> {
    /// The lookups of a bake `width` wide (2:1, so a texel is as tall as it
    /// is wide at the equator).
    fn bake(width: usize, cache: Option<&'a volumetric::CloudCache>) -> Sampling<'a> {
        Sampling { cache, gpu: cloud_volume_gpu::VolumeRecords::Attached, texel: std::f32::consts::TAU / width.max(2) as f32, bare: false, unveiled: false, even_ground: false, damp_ground: false, water_ground: false, no_aurora: false, floor_bed: false, horizon: None, runway_mirror: None, points: 0.0 }
    }
}

/// The ground side under a modern cloud stack is continuous with the sky at the horizon (design §12.14 item 2): per
/// azimuth its haze takes the stack's light just above the horizon in its own colour, over the clear sky's luminance
/// there, read at HORIZON_RING azimuths HORIZON_SIN (sine, about 0.11 degrees: a map's first rows up to 8K) above it.
const HORIZON_RING: usize = 256;
/// How far over the flat ground (-eye) a floor's relief and plants reach at most, metres (a grass field's longest blades
/// are 0.6 m; the kinds whose relief rises higher stand under their eye): only a point of a thing lower than that can
/// be hidden by them.
const RELIEF_OVER_EYE_M: f32 = 1.0;
/// How much of a look's light the plants pass along each metre it runs through them (1/e over a third of a metre: a
/// meadow's blades, side on).
const CANOPY_DENSITY: f32 = 3.0;
/// The looks at the sky that measure the share of its light round the key (`Env::aureole_share`).
const AUREOLE_LOOKS: usize = 48;
const HORIZON_SIN: f32 = 0.002;
/// A clear sky darker than this takes no ratio (its own colour); a ratio is held under HORIZON_RATIO_MOST.
const HORIZON_CLEAR_LEAST: f32 = 1.0e-6;
const HORIZON_RATIO_MOST: f32 = 4.0;

impl Env {
    /// An environment that uses no pictures: `new_with` over an empty set.
    pub fn new(params: &HdriParams) -> Env {
        Env::new_with(params, &ImageSet::default())
    }

    /// Clamps a copy of `params` and builds every layer once. `images` holds
    /// the pictures the params name by key (image lights); a key that is not
    /// in it draws the plain light. Still pure: no file is opened here.
    pub fn new_with(params: &HdriParams, images: &ImageSet) -> Env {
        // Nothing cancels it, so it is always built.
        Env::new_cancellable(params, images, &|| false).expect("an Env nothing cancels is built")
    }

    /// [`Self::new_with`] for a job a newer request can overtake (the app's
    /// preview and export; a host's generated bake through
    /// `envmap::bake_generated_env_map_cancellable`: the sandbox's map job,
    /// the renderer's preset bake): the slow part of building a map, the
    /// first build of a seed's cloud volume noise (about 2.2 s in release,
    /// L:229), polls `cancelled` and stops when it says so, and the map is
    /// then None (D15).
    /// The noise is not kept, so the next build of that seed starts it again.
    /// A map that was not stopped is `new_with`'s, bit for bit; a map with
    /// nothing slow to build (no volume, or a seed already built) is built
    /// whatever `cancelled` says, and the caller checks its token after.
    /// A shadow caster's bloom is rastered at [`CASTER_REFERENCE_WIDTH`] ([`Self::new_for_width`]).
    pub fn new_cancellable(params: &HdriParams, images: &ImageSet, cancelled: &dyn Fn() -> bool) -> Option<Env> {
        Env::new_for_width(params, images, CASTER_REFERENCE_WIDTH, cancelled)
    }

    /// [`Self::new_cancellable`] for a map baked `width` wide. A shadow caster's
    /// bloom (redesign §5) is rastered at that width's texel, coarsened to a
    /// sixth of its bloom length (a finer share at a wider map) and to at most
    /// width / 12 cells a side (and `caster::CASTER_RASTER_MAX_SIDE`), the width
    /// held to at least [`CASTER_REFERENCE_WIDTH`] (D6): the held 512 preview
    /// reads the released 1024 one's raster, and an export gets a finer one; a
    /// bright disc behind it (the sun, the moon) is sampled alike at every width. A soft caster's
    /// raster has cells no finer than that width's texel (M5). `new`,
    /// `new_with` and `new_cancellable` are this at [`CASTER_REFERENCE_WIDTH`].
    /// Every lookup of the Env (both bakes at any width, the keyless copy, the
    /// key, `disc_share`) reads those rasters, so the key carries the light the
    /// map draws and the copy lacks exactly it (D1, N3). The pre-pass polls
    /// `cancelled` too. Without a caster that is soft or whose bloom is on,
    /// and without a pattern light or a room's glossy floor at a width past
    /// the reference (a pattern's raster and the floor's mirror of the lights
    /// are held to that width as a caster's is, `pattern`, `room`), and without
    /// a key star with spots (the mean dimming its disc's rows carry back is
    /// taken at the width's texel, which fades the spots narrower than it),
    /// `width` changes nothing: the Env is `new_cancellable`'s, bit for bit.
    /// The casters' rasters are built on this thread; [`Self::new_for_width_par`]
    /// spreads their rows.
    pub fn new_for_width(params: &HdriParams, images: &ImageSet, width: usize, cancelled: &dyn Fn() -> bool) -> Option<Env> {
        Env::new_for_width_par(params, images, width, cancelled, &caster::serial_rows)
    }

    /// [`Self::new_for_width`] with the shadow casters' rasters (softness and
    /// bloom) spread by `run` as [`Self::bake_par`]'s rows are: `run(n, row)`
    /// calls `row(0..n)`, each once (`pool.fan_out` inside a Heavy job, never
    /// on the UI thread). The Env is `new_for_width`'s, bit for bit. A runner
    /// that skips rows (its job overtaken) leaves the map None, or a caster's
    /// softness raster empty: the caller drops a map its token has cancelled.
    pub fn new_for_width_par(params: &HdriParams, images: &ImageSet, width: usize, cancelled: &dyn Fn() -> bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Env> {
        Env::new_for_bake_par(params, images, width, BakeIntent::default(), cancelled, run)
    }

    /// A studio of these params looks out at a sky (`window_sky`): it is hybrid (an open wall or floor, a real
    /// window), or a light is a window filled with sky.
    fn looks_out(params: &HdriParams) -> bool {
        params.is_hybrid() || params.lights.iter().any(|l| l.enabled && !l.is_caster() && l.blend() == Blend::Add && l.gobo.as_ref().is_some_and(|g| g.fill_sky))
    }

    /// [`Self::new_for_width_par`] for a bake that asks `intent` of its marched cloud volumes ([`BakeIntent`]).
    /// - Held (a drag's, design §5.7; its caller marks the Env `with_held_clouds`): they fill only the coarse level of a
    ///   sun-depth grid that no released bake left for their sun, shape and Cover, and read the fine one where one did
    ///   (cloud volumes design §12.1, held shows the same clouds: a light-only drag keeps the released shadows, a sun
    ///   drag shows the coarse level's softer ones until its release, where the CPU marches them).
    /// - Clouds on the GPU: a volume whose type's export shader marches its own sun leaves its grid unfilled where
    ///   nothing on the CPU reads it: no flat entry under it (`CloudStack::build_for`), no floor, no wet ground, no
    ///   candle lights outdoors, no base image replacing the sky and no caster's bloom over the sky, each of which keeps
    ///   light this build measures on the CPU's march. That measurement of the light under the clouds is then left to the records the GPU draws
    ///   (`attach_cloud_records_in`), and a map whose clouds go to the CPU after all fills and measures both first
    ///   ([`Self::with_clouds_on_cpu_par`]): its map is this one's without the intent, bit for bit.
    ///
    /// With the default intent it is `new_for_width_par`'s Env, bit for bit.
    pub fn new_for_bake_par(params: &HdriParams, images: &ImageSet, width: usize, intent: BakeIntent, cancelled: &dyn Fn() -> bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Env> {
        let held = intent.held;
        let mut params = params.clone();
        params.clamp();
        follow_key_star(&mut params);
        let scale = 2.0f32.powf(params.intensity_ev);
        // One unit for the night (`night::adaptation`): a studio that looks out at a sky (a hybrid room, a window
        // filled with sky; `window_sky` below) sees it adapted at twilight and night, so its lamps (every light that
        // adds its own light; not a caster, a flag, or a window showing that sky) are lifted by the same factor and
        // keep their physical ratio to it. With the sun up the factor is 1 and the lights are the params' own.
        // The lift is a gain on each lamp's level after clamp() holds its EV (`Studio::new_with`), so a lamp near the top
        // of its range keeps its ratio to the sky too. (Sky mode's lights, hung against the sky itself, are not lifted
        // yet: `night::adaptation`'s callers.)
        let lamp_gain = if params.mode() == Mode::Studio && Env::looks_out(&params) {
            night::adaptation(atmosphere::sun_direction(&weather::weathered_sky(&params.sky).sun))
        } else {
            1.0
        };
        let white = params.white_balance_k.map_or(Vec3f::all(1.0), camera_white);
        // In Sky mode the lights hang against the sky itself (D12: a window
        // filled with sky draws its frame and bars there).
        let mut studio = studio::Studio::new_with(&params.studio, &params.lights, images, params.mode() == Mode::Sky, lamp_gain, width, run);
        // An image that is the whole base hides the generated sky: its weather
        // and its cloud volume are not drawn, so they are not built (D6).
        let whole_base = composite::whole_base(&params, images);
        // The floor (plan hdri-8): Sky mode's lower hemisphere, unless an image is the whole base. The weather's snow
        // covers it and freezes a lake.
        let floor = match params.mode() {
            Mode::Sky if !whole_base => params.floor.as_ref().filter(|floor| floor.on).map(|floor| {
                let snow = params.sky.weather.as_ref().is_some_and(|w| weather::effects(&w.clamped()).snow);
                // under the skyline (its block on, from the params alone, so both phases agree) the floor carries the
                // strip's sea on and a Lake's water runs to the horizon (plan hdri-8 §3.10)
                let under_skyline = params.skyline.as_ref().is_some_and(|block| block.on);
                // Night floor lights (yacht deck/hull lights) come on over civil dusk: off with the sun on the horizon,
                // lit 6 degrees under, in the night's unit (`night::adaptation_at`).
                let sun = atmosphere::sun_direction(&params.sky.sun);
                let elevation = sun.y.clamp(-1.0, 1.0).asin().to_degrees();
                let switched = 1.0 - smoothstep(-6.0, 0.0, elevation);
                let lamps_lit = switched * night::adaptation_at(elevation) / night::adaptation_at(-90.0);
                // a runway's lights are laid in the night's frame: at dusk, under a sky lifted less, they stand that
                // much dimmer against it (`RunwayLights::set_frame`); so they take the switching on alone
                // (`with_runway_lit`)
                let frame = night::adaptation(sun) / night::adaptation(vec3f(0.0, -1.0, 0.0));
                let haze = weather::weathered_sky(&params.sky).atmosphere.haze;
                // the rain on its water: rings by the feet, a sheen beyond (the weather lane, rain_water.rs)
                let rain = params.sky.weather.as_ref().and_then(weather::rain_on_water);
                // (the things standing on its ground as meshes: their scene is built here, once per change, and kept)
                let meshes = props::scene_for(floor, atmosphere::sun_direction(&params.sky.sun), held, run, cancelled);
                floor::FloorModel::new_par(floor, snow, run).with_skyline(under_skyline, images.skyline_sea.clone()).with_lamps_lit(lamps_lit).with_runway_lit(switched).with_night_frame(frame).with_haze(haze).with_rain(rain).with_sun(atmosphere::sun_direction(&params.sky.sun)).with_meshes(meshes)
            }),
            _ => None,
        };
        let mut volumetric = None;
        let mut cloud_stack = None;
        let mut weather = None;
        let mut lone_bolts = None;
        let mut weather_sun = Vec3f::default();
        let mut disc_covers = None;
        let mut bodies = None;
        let mut key_star = None;
        // A town's lamps on the older deck's and the volume's bases (`NightSky::town_below`); None without a town.
        let (mut cloud_town, mut volume_town) = (None, None);
        let (atmo, clouds, night, cloud_sun, volume_sun, cloud_ambient) = match params.mode() {
            Mode::Sky => {
                // Weather kinds are presets over the sky's own fields (1b): the
                // layers are built from the weathered copy, the stored params
                // stay the user's.
                let weathered = weather::weathered_sky(&params.sky);
                // Open space (plan hdri-space) has no air: no haze, air, ozone or stratosphere, and with no floor no
                // ground under the horizon either.
                let space = params.sky.is_open_space().then_some(night::OpenSpace { floor: floor.is_some() });
                let weathered = match space {
                    Some(space) => SkyParams { atmosphere: space_air(&weathered.atmosphere, space.floor), ..weathered },
                    None => weathered,
                };
                let sky = &weathered;
                let sun_dir = atmosphere::sun_direction(&sky.sun);
                // The light the ground bounces back into the air is the floor's when there is one (its mean albedo
                // 30 degrees down, as the clouds' bases see it): a lake darkens the low sky over it, snow brightens it.
                let air = match &floor {
                    Some(floor) => AtmosphereParams { ground_color: floor.mean_albedo(30f32.to_radians()), ..sky.atmosphere.clone() },
                    None => sky.atmosphere.clone(),
                };
                let atmo = atmosphere::Atmosphere::new(sun_dir, &air, &sky.sun_disc);
                // The scene's sun as a star (plan hdri-space): its colour and light, and its disc's limb, the disc's
                // rows carrying back its spots' mean dimming at this bake's texel so it lights as the key does.
                let texel = std::f32::consts::TAU / width.max(2) as f32;
                let star = sky.bodies_drawn().iter().find(|b| b.is_star()).map(|b| bodies::StarLook::new(b, Some(texel)));
                let atmo = match &star {
                    Some(star) => {
                        let mean = star.spots_kept;
                        let gain = vec3f(1.0 / mean.x.max(1.0e-3), 1.0 / mean.y.max(1.0e-3), 1.0 / mean.z.max(1.0e-3));
                        atmo.with_star(star.limb, star.light * (1.0 / atmosphere::SUN_IRRADIANCE), gain)
                    }
                    None => atmo,
                };
                // Twilight is lifted as the night is (the owner's option B, 2026-11-08): the sky and the sun's light,
                // and through them everything they light (the clouds, the floors, the key, the dome), by the night's own
                // adaptation, so the night layers keep their real ratio to it. 1 by day: a day's map is as it was.
                // (open space has no night to adapt to: its sun is a star at its own level whatever its height)
                let lift = if space.is_some() { 1.0 } else { night::adaptation(atmo.sun_dir()) };
                let atmo = atmo.lifted(lift);
                // A floor's ground runs to level: the sun and the night end there, not at the planet's horizon, which a
                // viewer height dips below level.
                // (open space with no floor cuts nothing: its sun is drawn and keys wherever it stands)
                let atmo = match (&floor, space) {
                    (Some(_), _) => atmo.with_level_horizon(),
                    (None, Some(_)) => atmo.without_horizon(),
                    (None, None) => atmo,
                };
                // The cloud layers: a sky with a stack draws it instead of the
                // older deck, cirrus and volume, which stay None; it is built
                // after the night, below.
                let stacked = sky.cloud_stack.is_some();
                // Volumetric mode (1b): the marched volume replaces the 2D deck
                // and stands on its footprint; the cirrus veil above it stays
                // the 2D one. The tick chooses the mode (D8): a volume of no
                // density draws no clouds, and the flat deck does not come back.
                if !whole_base && !stacked {
                    volumetric = match sky.volumetric.as_ref() {
                        Some(vol) => volumetric::VolumetricClouds::build(&sky.clouds, vol, params.seed, atmo.disc_dir(), cancelled, run).ok()?,
                        None => None,
                    };
                }
                let clouds = if stacked {
                    None
                } else if sky.volumetric.is_some() {
                    clouds::CloudLayer::new(&CloudParams { coverage: 0.0, ..sky.clouds.clone() }, params.seed, atmo.disc_dir())
                } else {
                    clouds::CloudLayer::new(&sky.clouds, params.seed, atmo.disc_dir())
                };
                let night = night::NightSky::new_space_par(&sky.night, params.seed, &atmo, &air, night::star_hours(&sky.sun), sky.sun.latitude, held, space, run)?;
                // The bodies stand far past the planet and its air: they are lit by the sun above any air (lifted as the
                // sky is, so a night's giant keeps its ratio to the stars), whatever its height here; the air in front
                // of them is taken along the look.
                if !whole_base {
                    bodies = bodies::SkyBodies::new(sky.bodies_drawn(), atmo.disc_dir(), atmo.sun_above_air(), atmo.sun_outer_radius(), width, run);
                }
                // The clouds are lit by the sun at their own height, above most
                // of the haze: a low sun is far brighter on the deck than on the
                // ground, which is what lights a sunset's clouds. The 2D layer
                // (the deck and the cirrus over either kind) at the deck's
                // altitude, the volume at its middle.
                let cloud_sun = atmo.sun_irradiance_at(sky.clouds.altitude_m);
                let volume_sun = sky
                    .volumetric
                    .as_ref()
                    .map_or(cloud_sun, |vol| atmo.sun_irradiance_at(0.5 * (vol.base_m + vol.top_m)));
                let cloud_ambient = atmo.ambient() + night.ambient();
                // (each table only for a layer that is drawn)
                cloud_town = clouds.as_ref().and_then(|_| night.town_below(sky.clouds.altitude_m));
                volume_town = volumetric.as_ref().and(sky.volumetric.as_ref()).and_then(|vol| night.town_below(vol.base_m));
                if stacked && !whole_base {
                    // The ground under the clouds that lights their bases, as sky_layers_on takes it: the weather's
                    // snow white, else the sky's own ground colour (the weather's ground_color() is exactly this),
                    // through the floor's mean albedo where there is a floor (cloud_floor).
                    let snow = params.sky.weather.as_ref().is_some_and(|w| weather::effects(&w.clamped()).snow);
                    let g = if snow { weather::SNOW_ALBEDO } else { params.sky.atmosphere.ground_color };
                    let ground_albedo = match &floor {
                        Some(floor) => vec(floor.mean_albedo(30f32.to_radians())),
                        None => vec3f(g[0], g[1], g[2]),
                    };
                    let sun_at = |height_m: f32| atmo.sun_irradiance_at(height_m);
                    let sky_at = |d: Vec3f| atmo.sky(d);
                    let town_at = |height_m: f32| night.town_below(height_m);
                    let town_below: Option<&dyn Fn(f32) -> Option<night::TownBelow>> = if night.has_town() { Some(&town_at) } else { None };
                    let sky_over = |height_m: f32| atmo.ambient_at(height_m) + night.ambient();
                    let inputs = cloud_light::LightInputs { sun_dir: atmo.disc_dir(), a_top: cloud_ambient, ground_albedo, sun_at: &sun_at, sky_at: Some(&sky_at), town_below, sky_over: Some(&sky_over) };
                    // (with its showers' rainbows under this sky's sun, rainbow.rs, their rain's light tabled at this map's
                    // texels, which radiance_with turns by its Rotation; a studio's window sky lays them out again at the
                    // studio's Rotation once its room is built, `CloudStack::turn_bows`)
                    cloud_stack = cloud_stack::CloudStack::build_for(sky, params.seed, &inputs, intent, cancelled, run).ok()?.map(|stack| stack.with_bows(&atmo, params.rotation_deg));
                }
                // What the clouds pass toward the discs, measured once (design §2.4: the key is a cone mean over
                // each disc). The sun's is the mean over its disc as the map draws it (`Atmosphere::disc_mean`), so
                // the key carries what of the drawn disc shows even where a cloud's edge crosses it: through a modern
                // stack, a classic-only one (with the older map's arithmetic, as its compositor's Tu) or the older
                // deck and volume. The moon's is the modern stack's cone mean, else its centre sample, as before.
                // Where the pass varies over the sun's disc, the bake samples its texels on a lattice
                // (`HotSpot::crossed`).
                let classic = |stack: &cloud_stack::CloudStack, d: Vec3f| if stack.all_classic() { stack.classic_transmittance_toward(d) } else { stack.transmittance_toward(d) };
                let older = |d: Vec3f| {
                    clouds.as_ref().map_or(1.0, |layer| 1.0 - layer.cover_toward(d)) * volumetric.as_ref().map_or(1.0, |volume: &volumetric::VolumetricClouds| volume.transmittance_toward(d))
                };
                disc_covers = match cloud_stack.as_ref() {
                    Some(stack) => {
                        let (sun, sun_crossed) = sun_disc_cover(&atmo, &|d| classic(stack, d));
                        let moon = night.moon_disc().map_or(1.0, |(dir, radius)| {
                            if stack.all_classic() { stack.classic_transmittance_toward(dir) } else { stack.disc_transmittance(dir, radius, 0.0) }
                        });
                        Some(DiscCovers { sun, sun_crossed, moon })
                    }
                    None if clouds.is_some() || volumetric.is_some() => {
                        let (sun, sun_crossed) = sun_disc_cover(&atmo, &older);
                        let moon = night.moon_disc().map_or(1.0, |(dir, _)| older(dir));
                        Some(DiscCovers { sun, sun_crossed, moon })
                    }
                    None => None,
                };
                // The bodies in front of the sun's disc (plan hdri-space) hide it as a cloud does: the key carries what
                // of the disc they leave, and where an outline crosses the disc the bake samples it on a lattice. A
                // sky whose bodies stand clear of both discs keeps its covers as they were.
                let mut star_shown = 1.0f32;
                let mut star_crossed = false;
                if let Some(bodies) = &bodies {
                    let (sun, crossed) = sun_disc_cover(&atmo, &|d| bodies.through(d));
                    // (a disc a body covers whole is not crossed, but the body's outline runs just past its limb: its
                    // texels are sampled on the lattice too, or a ramp a texel wide lets the limb through the outline)
                    let crossed = crossed || sun.min_elem() < 1.0;
                    let moon = night.moon_disc().map_or(1.0, |(dir, _)| bodies.through(dir));
                    if crossed || moon < 1.0 {
                        let old = disc_covers.unwrap_or(DiscCovers { sun: Vec3f::all(older(atmo.disc_dir())), sun_crossed: false, moon: night.moon_disc().map_or(1.0, |(dir, _)| older(dir)) });
                        disc_covers = Some(DiscCovers { sun: old.sun * sun, sun_crossed: old.sun_crossed || crossed, moon: old.moon * moon });
                    }
                    star_shown = crate::sky::luminance(sun).clamp(0.0, 1.0);
                    star_crossed = crossed;
                }
                // (its bloom's peak is the disc's centre above the air, lifted as the sky is: the bloom is seen through the
                // air along its own look, as the bodies are)
                key_star = star.map(|look| KeyStar { peak: look.peak * atmo.lift(), look, shown: star_shown, crossed: star_crossed });
                // The weather itself works its floors out from the user's block. Over a cloud stack, its layers
                // give the weather the rain's height, the fog's grey and the virga's share (design §2.5).
                if !whole_base {
                    weather = match &params.sky.cloud_stack {
                        Some(layers) => {
                            let facts = cloud_facts::CloudFacts::of(layers, cloud_stack.as_ref());
                            weather::Weather::new_on_stack(&params.sky, atmo.disc_dir(), &params.lights, &facts)
                        }
                        None => weather::Weather::new_with(&params.sky, atmo.disc_dir(), &params.lights),
                    };
                    // (a floor's eye higher than the slabs' own ground, a roof's over its street or a high one's, lays
                    // that ground under it: the fog fades into the ground there, not on a ground EYE_M down)
                    if let Some(eye) = params.floor.as_ref().map(|floor| floor.clamped().eye_m).filter(|&eye| eye > weather::EYE_M) {
                        weather = weather.map(|w| w.with_ground_eye(eye));
                    }
                    if weather.is_none() {
                        lone_bolts = weather::Bolts::of_layers(&params.lights);
                    }
                    // Over a cloud stack with a modern layer a bolt's flash is the cloud round its channel's top, lit
                    // from inside: as much of it as there is (design §2.6), none at Cover 0. Lifted layers alone keep
                    // the older map's whole flash, as its discs and key keep the older arithmetic (design §8): the
                    // built stack says which (`all_classic`), and with nothing built, the layers.
                    let modern = match (&params.sky.cloud_stack, &cloud_stack) {
                        (Some(_), Some(stack)) => !stack.all_classic(),
                        (Some(layers), None) => layers.layers.iter().any(|layer| layer.classic.is_none()),
                        (None, _) => false,
                    };
                    if modern {
                        let cover = |d: Vec3f| cloud_stack.as_ref().map_or(0.0, |stack| 1.0 - stack.transmittance_toward(d));
                        weather = weather.map(|w| w.with_flash_cover(&cover));
                        lone_bolts = lone_bolts.map(|bolts| bolts.with_flash_cover(&cover));
                    }
                    // The fog's bow under this sky's sun (rainbow.rs).
                    weather = weather.map(|w| w.with_bows(&atmo));
                }
                // The sun under the clouds, as the key is dimmed in `sun`: the 2D
                // layer's UNFADED cover (1a's fix round; a 2 degree sun behind a
                // full overcast is hidden, not 80 % through) and the volume, or a
                // built stack's cone mean over the disc.
                let sun_cover = match &disc_covers {
                    Some(covers) => covers.sun,
                    None => Vec3f::all(older(atmo.disc_dir())),
                };
                weather_sun = atmo.sun_irradiance() * sun_cover;
                (Some(atmo), clouds, Some(night), cloud_sun, volume_sun, cloud_ambient)
            }
            Mode::Studio => (None, None, None, Vec3f::default(), Vec3f::default(), Vec3f::default()),
        };
        // A window filled with sky looks out at this map's own sky settings.
        // In Studio mode that sky is a second, lightless Sky-mode Env, built
        // only when a light asks for it (a shadow caster never does) or the
        // room has an open wall (plan P3: a tunnel's mouth looks out at it
        // too). Its lights are cleared, so it never nests further, and it is
        // made from the parameters alone: new_with stays pure.
        // A hybrid studio (an open wall or floor, a real window) looks out at
        // the scene's outdoor one; so does a fake window's glass filled with sky.
        let hybrid = params.is_hybrid();
        let mut window_sky = if params.mode() == Mode::Studio && Env::looks_out(&params) {
            let mut outside = params.clone();
            outside.mode = "sky".to_string();
            outside.lights.clear();
            // (the stadium stands round a Sky map's viewer on its pitch: not out of a room's window)
            outside.stadium = None;
            outside.intensity_ev = 0.0;
            outside.white_balance_k = None;
            outside.rotation_deg = 0.0;
            // The window looks out at the generated sky, not at a base image.
            outside.base_image = None;
            // A hybrid's outside is the whole outdoor scene: its skyline and its
            // ground stand out there too, the ground seen from the room's
            // camera height (a roof's: the street that far under its camera,
            // `RoomParams::roof_eye`; the skyline keeps its own eye). A fake
            // window's sky keeps neither (as before).
            let roof_eye = params.studio.room.as_ref().filter(|_| hybrid).and_then(|room| room.clamped().roof_eye());
            if hybrid {
                // (a roof's sky is seen from its eye too, where the sky names no height of its own: the whole sky then
                // comes from the viewer-height model at that height instead of the one calibrated at 200 m, with the
                // horizon's dip and the air over the ground below it; City at dusk's sky from a 40 m roof is 3 to 5 %
                // darker under 20 degrees and about 1 % above)
                if let Some(eye) = roof_eye {
                    outside.sky.atmosphere.viewer_height_m.get_or_insert(eye);
                }
                if let (Some(floor), Some(room)) = (outside.floor.as_mut(), params.studio.room.as_ref()) {
                    let room = room.clamped();
                    floor.eye_m = roof_eye.unwrap_or(room.camera_height_m);
                    // A room standing on the ground's road (a tunnel, a bridge) runs it between its open walls, so the
                    // road runs on out of both mouths (a bridge is often wider than long); with neither pair open, or
                    // both, along its long side. Beside it the room's own floor where the road asks for the room's.
                    if room.open_floor() && floor.kind() == FloorKind::Road {
                        let [north, south, east, west] = room.open();
                        let (along_z, along_x) = (north || south, east || west);
                        let north_south = if along_z != along_x { along_z } else { room.depth_m >= room.width_m };
                        floor.heading_deg = if north_south { 0.0 } else { 90.0 };
                        // ...and between its walls: the camera off the room's middle across the road (east of it on a
                        // road heading north, north of it on one heading east: the road's left is west, north) stands
                        // that far off the road's centre line, so the road stays in the room
                        let across = if north_south { -room.offset_x * room.width_m } else { room.offset_z * room.depth_m };
                        floor.road_across_m = (across != 0.0).then_some(across);
                        if floor.beside() == RoadBeside::Room {
                            floor.beside_color = Some(room.floor);
                        }
                        // The room is a box, so the road runs straight between its mouths: a bend that would
                        // leave the road's centre line more than ROOM_BEND_SAGITTA_M off the box's axis at a
                        // mouth (a bend of radius r over a room 2 m long bows m^2 / 2 r) starts past the farther
                        // mouth (the camera may stand off the room's middle); a gentler one, or a short room (a
                        // bridge over a sweeping bend), keeps the bend where it was asked, the viewer on it too.
                        // The room's own lights light the road under its deck.
                        let mouth = if north_south { 0.5 * room.depth_m + (room.offset_z * room.depth_m).abs() } else { 0.5 * room.width_m + (room.offset_x * room.width_m).abs() };
                        if floor.curve() != RoadCurve::Straight && mouth * mouth / (2.0 * floor.curve_radius()) > ROOM_BEND_SAGITTA_M {
                            floor.curve_start_m = Some(floor.curve_start().max(mouth + 1.0));
                        }
                    }
                }
            } else {
                outside.skyline = None;
                outside.floor = None;
            }
            // Things standing on the ground as meshes are not drawn through a room yet (its walls would have to stop
            // their looks), so the outside carries neither them nor their shadows.
            if let Some(floor) = outside.floor.as_mut() {
                floor.props = None;
            }
            let mut outside_env = Env::new_cancellable(&outside, images, cancelled)?;
            // (a roof's fog and rain end on the street under it, not on a ground an eye below)
            if let Some(eye) = roof_eye {
                outside_env.weather = outside_env.weather.take().map(|weather| weather.with_ground_eye(eye));
            }
            // (an office's outside is baked for its windows alone: its room's box stands nowhere out there)
            if hybrid && params.studio.room.as_ref().is_none_or(|room| room.office.is_none()) {
                outside_env.room_box = params.studio.room.as_ref().map(|room| room::Room::bounds(&room.clamped()));
                outside_env.room_shell = params.studio.room.as_ref().and_then(room::Shell::new);
                // A roof's near buildings (plan hdri-integration-3 wiring 2): the kit round its building, seen from its
                // eye, between the room's outside and the skyline, which stays the far city past the kit's reach.
                // Built here, after the outside's own measurements and before the room is lit by it.
                if let (Some(eye), Some(room), Some(kit)) = (roof_eye, params.studio.room.as_ref(), params.buildings.as_ref().filter(|kit| kit.on)) {
                    outside_env.near_city = Some(std::sync::Arc::new(NearCity::round_roof(&outside_env, &room.clamped(), kit, eye, run)));
                }
            }
            Some(Box::new(outside_env))
        } else {
            None
        };
        // A studio's room (room.rs) stands the lights in it, the windows and
        // its open walls letting in the lightless copy's sky; it patterns each
        // light's own pool with its gobo, so no gobo is cast onto it as onto
        // the gradient.
        let room = if params.mode() == Mode::Studio { params.studio.room.clone() } else { None };
        // A hybrid room's ground: the outside's far model now, and the near relief once the app hands it in
        // (`with_floor_par` fills the slot it reads). The floor where its floor side is open; past its openings what
        // its lights fall on out there.
        let mut ground_slot = None;
        if let Some(room) = &room {
            // (an office is its own room: office/app.rs)
            let built = if room.office.is_some() {
                build_studio_office(&mut studio, room, window_sky.as_deref(), &params, cancelled, run)
            } else {
                build_studio_room(&mut studio, room, &mut window_sky, &mut ground_slot, Sampling::bake(studio::ROOM_SKY_WIDTH, None), cancelled, run)
            };
            if !built {
                return None;
            }
        }
        // The window's sky is looked at along this map's looks turned back by this map's Rotation (`window_sky_at`), its
        // own being 0: a storm out there lays its rain's tables out at this map's texels, as a Sky-mode map's storm does
        // at its own (`with_bows`), so a look reads its own texel's march at any Rotation. Turned before any bake, once
        // the room has the daylight it lets in; the cells its build marched (the dome's looks, the room's) are let go.
        if let Some(stack) = window_sky.as_mut().and_then(|outside| outside.cloud_stack.as_mut()) {
            stack.turn_bows(params.rotation_deg);
        }
        // A studio's cathedral (cathedral/scene.rs) is its base in place of the room and the gradient: built here on
        // the bake's workers, or the last one built for the same parameters.
        let cathedral = if params.mode() == Mode::Studio { params.studio.cathedral.clone() } else { None };
        if let Some(cathedral) = &cathedral {
            if !studio.build_cathedral(cathedral, cancelled, run) {
                return None;
            }
        }
        let backdrop_gobo = if params.mode() == Mode::Studio && room.is_none() && cathedral.is_none() { gobo::BackdropGobo::new(&params.lights, images) } else { None };
        // The skyline is a layer of the sky: drawn in Sky mode, when its block
        // is on and the app has handed its strip over.
        let skyline = images.skyline.as_ref().and_then(|band| Env::skyline_of(&params, band));
        let city_deck = params.sky.cloud_stack.as_ref().and_then(|stack| skyline::CityDeck::of(stack, weather::EYE_M, params.seed));
        let mut env = Env {
            params,
            scale,
            white,
            studio,
            atmo,
            clouds,
            night,
            bodies,
            key_star,
            cloud_sun,
            volume_sun,
            cloud_ambient,
            cloud_town,
            volume_town,
            window_sky,
            room_box: None,
            room_shell: None,
            near_city: None,
            backdrop_gobo,
            volumetric,
            cloud_stack,
            weather,
            lone_bolts,
            weather_sun,
            disc_covers,
            held_clouds: false,
            clouds_deferred: false,
            dome: Vec3f::default(),
            ground_gain: Vec3f::all(1.0),
            air_relight: None,
            drawn_light_width: None,
            base_image: None,
            city_peaks: skyline.as_ref().map(|(band, _)| band.peaks()),
            // built once the ground it is held to is (`skirt_for`, below)
            city_skirt: None,
            city_deck,
            skyline,
            bloom_width: width,
            measured_key: OnceLock::new(),
            floor,
            floor_planes: None,
            ground_slot,
            room_width: studio::ROOM_SKY_WIDTH,
            floor_lit: floor::FloorLighting::default(),
            floor_match: None,
            glints: Vec::new(),
            held_mirror: None,
            lobe_sky: MirrorSky::lazy(MIRROR_LOBE_W),
            runway_mirror: Mutex::new(None),
            stadium: None,
        };
        // A Beach's water and its reef's white water are lit by the floor's key as the GPU's planes are (the sun's disc
        // by day, the moon after dusk, none between): the sun's way alone had shaded its reef by day and by night alike.
        if let Some(light) = env.floor_light() {
            if let Some(floor) = env.floor.as_mut() {
                floor.set_key(light.key_dir.map(vec));
            }
        }
        // The weather's veil and the ground are lit by the dome as this map
        // draws it, so the dome is measured once its layers are in place (and
        // before a base image meters the base, the veil included): wherever
        // anything covers the sky over the generated ground, a weather or not
        // (D7). That is a weather, the older clouds or volume, or a built cloud
        // stack (design §2.7). Under an image that is the whole base no ground
        // is drawn.
        // (A map whose cloud volumes the GPU draws in the export mode measures this again on their records,
        // `attach_cloud_records_in`.)
        // A sun-depth grid the stack left to the GPU (`BakeIntent::clouds_on_gpu`) is filled now where light measured
        // here on the CPU's march stays past those records: the floor's (and its lake's and road's mirrors of the sky),
        // a wet ground's, the candle lights' outdoors (the floor's light lights their models), a base image's meter of
        // the sky it replaces, a caster's bloom over the sky. Else that measurement waits for the records, or for a CPU
        // march (`with_clouds_on_cpu_par`). (A stadium reads the floor's light only with a floor; the foliage's light
        // stands on a floor.)
        if let Some(stack) = env.cloud_stack.as_ref().filter(|stack| stack.sun_deferred()) {
            let keeps = env.floor.is_some()
                || env.weather.as_ref().is_some_and(|weather| weather.mirrors())
                || (env.atmo.is_some() && env.studio.has_candles())
                || env.params.base_image.as_ref().is_some_and(|base| base.replace_sky)
                || !env.studio.bloom_casters().is_empty();
            if keeps {
                stack.fill_sun_levels(cancelled, run).ok()?;
            }
        }
        env.clouds_deferred = env.cloud_stack.as_ref().is_some_and(|stack| stack.sun_deferred());
        let covered = env.weather.is_some() || env.clouds.is_some() || env.volumetric.is_some() || env.cloud_stack.is_some();
        let mut moments = None;
        if covered && !whole_base && !env.clouds_deferred {
            moments = Some(env.measure_cover_light(Sampling { bare: true, ..Sampling::default() }));
        }
        // The floor's light (plan hdri-8 T2): the sky as drawn as L1 moments, the dome's when it was measured. (Also
        // without a floor on a wet ground: the sun and the moon glare on its damp ground, `damp_sheen`, and glitter on
        // the puddles where rain roughens them, `rain_puddle`.)
        // (and the candle lights' models outdoors: the floor's light lights them too)
        if env.floor.is_some() || env.weather.as_ref().is_some_and(|weather| weather.mirrors()) || (env.atmo.is_some() && env.studio.has_candles()) {
            let moments = moments.unwrap_or_else(|| env.dome_light().moments);
            env.measure_floor_light(moments);
        }
        // The stadium (plan hdri-stadium stage 3): Sky mode with its block on, unless an image is the whole base; an
        // overtaken map stops in it as in its clouds. A map whose stadium was turned off lets go of the ones kept.
        if let Some(sp) = env.params.stadium.clone().filter(|_| env.params.mode() == Mode::Sky) {
            if sp.on && !whole_base {
                env.stadium = Some(env.build_stadium(&sp, cancelled, run)?);
            } else if !sp.on {
                stadium::Stadium::forget();
            }
        }
        if let Some(base) = env.params.base_image.clone() {
            // Sky replacement matches the image's exposure to the base it is
            // composited over, so the base is metered first (base_image is
            // still None here, so it meters the mode's own base).
            let sky_irradiance = if base.replace_sky { Some(env.base_irradiance()) } else { None };
            env.base_image = composite::BaseImage::new(&base, images, sky_irradiance);
        }
        if let Some((band, turn)) = env.skyline.clone() {
            env.city_skirt = Some(env.skirt_for(&band, turn));
            // the mirror table's rows the measurements above made, the strip's skirt not built yet, lack the city
            // (a rained puddle and the damp ground read them, `rain_puddle`, `damp_sheen`; the skirt's own even looks
            // make none on a damp ground): on a wet ground they are made again as the ground first reads them
            if env.weather.as_ref().is_some_and(|weather| weather.mirrors()) {
                env.lobe_sky = MirrorSky::lazy(MIRROR_LOBE_W);
                env.drop_runway_mirror();
            }
        }
        // A caster's bloom reads the finished layers behind it, so it comes
        // last; a newer request stops it as it stops the cloud noise (R5).
        if !env.build_caster_bloom(width, cancelled, run) {
            return None;
        }
        // The ground under foliage standing on the floor is lit by the sky its crowns leave open, and shaded through
        // them as the key sees them: both need the finished sky.
        if !env.light_foliage(held, run, cancelled) {
            return None;
        }
        // The key is not measured here: the engine's first `sun` does that,
        // once (D15).
        Some(env)
    }

    pub fn params(&self) -> &HdriParams {
        &self.params
    }

    /// True when this map draws the skyline: Sky mode, `params.skyline` on,
    /// and a band in the images it was built with.
    pub fn has_skyline(&self) -> bool {
        self.skyline.is_some()
    }

    /// Where the night's features are (`night::NightFeatures`), in the map's own frame (the display shows azimuth a at
    /// a - rotation_deg); None in Studio mode. Plan hdri-7.
    pub fn night_features(&self) -> Option<night::NightFeatures> {
        self.night.as_ref().map(|night| night.features())
    }

    /// What the skyline draws at `d` (premultiplied; its skirt below it), or
    /// None without a skyline.
    fn city_at(&self, d: Vec3f) -> Option<[f32; 4]> {
        let ((band, turn), skirt) = (self.skyline.as_ref()?, self.city_skirt.as_ref()?);
        Some(band.sample_skirted(skirt, d, *turn))
    }

    /// `city_at` with the distance (m) of what the texel shows and the light in it (`SkylineBand::sample_skirted_lit`).
    /// The distance is None where the texel has no coverage (the glow, a prop's light over the sky) or the band no
    /// distance plane, and where the plane reads 0 (a distance the handoff made safe), which no surface the strip draws
    /// stands at. The light is None where there is none or the band has no light plane. The colour is `city_at`'s.
    /// Where the strip gives way to this map's floor (`gives_way`) it is read on either side of the horizon apart
    /// (`SkylineBand::sample_skirted_lit_parted`): it leaves its flat ground clear from the horizon down, so a look just
    /// over the horizon, and the puddle that mirrors it, sees the near rise standing there, not the clear under it and
    /// the sky behind (plan hdri-6 fix wave 1, round 3).
    fn city_far_at(&self, d: Vec3f) -> Option<([f32; 4], Option<f32>, Option<skyline::TexelLight>)> {
        let ((band, turn), skirt) = (self.skyline.as_ref()?, self.city_skirt.as_ref()?);
        let (s, far, light) = if self.gives_way() { band.sample_skirted_lit_parted(skirt, d, *turn) } else { band.sample_skirted_lit(skirt, d, *turn) };
        Some((s, far.filter(|&far| far > 0.0), light))
    }

    /// Whether the skyline's strip gives way to this map's floor: under standing water (the puddles' share above 0,
    /// with a sky: what `skyline_light` hands as `wet`) the app's strip leaves the puddles' mean share of its flat
    /// ground clear below the horizon, at every depression (makepad_skyline's `SkyLight::floor_share` and
    /// `under_floor`, plan hdri-6 fix wave 1, the owner's D1), and the map lays its puddles there (`under_band`). False
    /// without a skyline, a weather, a sky or a wet ground.
    /// Over a floor (plan hdri-8 §3.10, `SkyLight::host_floor`) the strip leaves all of its flat ground clear, wet or dry.
    fn gives_way(&self) -> bool {
        self.skyline.is_some()
            && (self.floor.is_some() || (self.atmo.is_some() && self.weather.as_ref().is_some_and(|weather| weather.puddle_share() > 0.0)))
    }

    /// Whether the floor takes everything below the horizon from the strip, its sea and its lakes too (a Mountain's
    /// valley, plan hdri-8 Q4): the strip keeps only what stands above the horizon.
    fn floor_takes_all(&self) -> bool {
        self.skyline.is_some() && self.floor.as_ref().is_some_and(|floor| floor.kind() == FloorKind::Mountain)
    }

    /// Where the strip is read along `d` and whether it stands on a Mountain's valley: under the summit with the ruin
    /// (`FloorModel::valley_depth_m`) the strip, drawn from an eye over its own ground, is seen from the valley's height
    /// instead, as one lowering of the whole strip by
    /// the depression of the valley floor where the strip's ranges stand (`STRIP_OVER_VALLEY_M`, past the valley's own
    /// ranges): its foot on the valley's floor there. So the look `d` reads the strip at its elevation raised by that
    /// depression. `d` itself and false for every other map.
    fn strip_look(&self, d: Vec3f) -> (Vec3f, bool) {
        let depth = match &self.floor {
            Some(floor) if self.skyline.is_some() => floor.valley_depth_m(),
            _ => None,
        };
        let Some(depth) = depth.filter(|depth| *depth > 0.0) else { return (d, false) };
        let lower = (depth / STRIP_OVER_VALLEY_M).atan();
        let h = (d.x * d.x + d.z * d.z).sqrt();
        let el = d.y.clamp(-1.0, 1.0).asin() + lower;
        if !(h > 1.0e-6) || el >= std::f32::consts::FRAC_PI_2 {
            return (Vec3f { x: 0.0, y: 1.0, z: 0.0 }, true);
        }
        let k = el.cos() / h;
        (Vec3f { x: d.x * k, y: el.sin(), z: d.z * k }, true)
    }

    /// How the map lays strip texel `s` along `d` over what is behind it: the scale of the texel (its colour, its
    /// coverage and its light) and that base behind it. Where the strip gives way to the floor (`gives_way`, below the
    /// horizon) it has left the puddles' mean share m of its floor clear (`SkyLight::floor_share`): the share of the
    /// texel left clear past what the band leaves below it (its skirt's fade), m of the texel's floor. The strip cannot
    /// see the puddles; the map can: there the floor keeps its puddles as its own field lays them along `d` (p,
    /// `Weather::puddle_cover`), the strip its own ground between them. So the texel's floor is the strip's ground by 1 -
    /// p (the texel scaled as one colour from its kept 1 - m) and the floor's water by p (`Sampling::water_ground`: a
    /// puddle's bottom and what it mirrors), and below the band's share the floor as it is: the puddles keep their shapes
    /// over the band and run on into the floor's below it, and between them the strip's ground, never the floor's dry
    /// ground, which by the horizon is its haze (fix wave 1, the owner's D1). A clear share the strip's floor does not
    /// explain (more than m, or more than the ground it kept would leave) shows the floor as it is. Elsewhere (1,
    /// `base_under_skyline`), the base not looked up behind an opaque texel.
    fn under_band(&self, d: Vec3f, s: [f32; 4], without: Option<KeyTerm>, at: Sampling) -> (f32, Vec3f) {
        let a = s[3];
        let base = |at: Sampling| if a < 1.0 { self.base_under_skyline(d, without, at) } else { Vec3f::default() };
        // Over a floor the strip has left all of its flat ground clear (plan hdri-8 §3.10): the floor shows there as it
        // is, its own puddles in it.
        if self.floor.is_some() {
            return (1.0, base(at));
        }
        let (Some((band, _)), Some(weather)) = (&self.skyline, &self.weather) else { return (1.0, base(at)) };
        if !(d.y < 0.0 && a > 0.0 && self.gives_way()) {
            return (1.0, base(at));
        }
        let (share, m) = (band.share_at(d), weather.puddle_share().min(1.0));
        let left = share - a;
        if !(left > 0.0) {
            return (1.0, base(at));
        }
        // the texel's floor: what the strip left over m, at most all of it and no more than the ground it kept
        let kept = if m < 1.0 { a / ((1.0 - m) * share) } else { f32::INFINITY };
        let floor = (left / (m * share)).min(1.0).min(kept);
        let p = weather.puddle_cover(d, weather::Puddles::Field);
        // the strip's ground over the texel's floor by 1 - p, the floor's water by p, the floor as it is the rest
        let k = (a + (m - p) * floor * share) / a;
        let (water, rest) = (p * floor * share, 1.0 - a * k - p * floor * share);
        let behind = 1.0 - a * k;
        if !(behind > 0.0) {
            return (k, Vec3f::default());
        }
        let mut c = Vec3f::default();
        if water > 0.0 {
            c += self.base_under_skyline(d, without, Sampling { water_ground: true, ..at }) * water;
        }
        if rest > 1e-6 {
            c += self.base_under_skyline(d, without, at) * rest;
        }
        (k, c * (1.0 / behind))
    }

    /// The skirt this map draws under `band` (turned by `turn` degrees): its bottom row blurred
    /// (`SkylineBand::skirt`), held at every azimuth to the darkest of this map's own base (the
    /// generated ground, a photograph's) at the band's bottom, half way down the skirt and at its
    /// end, so the strip never runs on brighter than the ground it fades into (the owner's ruling:
    /// no bright patch under the sea by day). The base is the skyline's own lookup without it, before
    /// the weather's veil: the skirt is veiled with the band (`base_at`), and the veil is affine and
    /// grey (one transmittance for all channels), so a skirt no brighter than the unveiled ground is,
    /// veiled, no brighter than the ground the map draws. A wet ground is held to its mean
    /// (`weather::Puddles::Even`), which is smooth where the puddles change finer than these looks.
    /// Over a floor (plan hdri-8 T7) there is no skirt: the strip leaves its flat ground to the floor, and its sea runs
    /// into the floor's water below it (D2), so the band's lowest FADE_DEG fade into the floor itself.
    fn skirt_for(&self, band: &skyline::SkylineBand, turn: f32) -> skyline::BandSkirt {
        if self.floor.is_some() {
            return skyline::BandSkirt::empty();
        }
        let at = Sampling { bare: true, unveiled: true, even_ground: true, ..Sampling::default() };
        let ground = |u: f32, el: f32| {
            let d = vec(ibl::equirect_uv_to_dir([(u + turn / 360.0).rem_euclid(1.0), 0.5 - el / 180.0]));
            let c = self.base_under_skyline(d, None, at);
            0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
        };
        let bottom = band.bottom_deg;
        // The ground is smooth round the turn: looked up at SKIRT_HOLD_SAMPLES azimuths and read between them, not
        // at each of the band's columns (three lookups a column cost a held bake about 4 ms, plan hdri-5 Task 8).
        let n = skyline::SKIRT_HOLD_SAMPLES;
        let bound: Vec<f32> = (0..n)
            .map(|i| {
                let u = i as f32 / n as f32;
                [bottom, bottom - 0.5 * skyline::SKIRT_DEG, bottom - skyline::SKIRT_DEG].into_iter().map(|el| ground(u, el)).fold(f32::INFINITY, f32::min)
            })
            .collect();
        band.skirt().held_to(|u| {
            let x = u.rem_euclid(1.0) * n as f32;
            let i = x.floor() as usize % n;
            // the darker of the two samples either side, so the hold never lets a column past its ground
            bound[i].min(bound[(i + 1) % n])
        })
    }

    /// The band and its turn, by the rule the ImageSet path keeps: Sky mode
    /// and `params.skyline` on (`params` clamped).
    fn skyline_of(params: &HdriParams, band: &std::sync::Arc<skyline::SkylineBand>) -> Option<(std::sync::Arc<skyline::SkylineBand>, f32)> {
        match (params.mode(), params.skyline.as_ref()) {
            (Mode::Sky, Some(block)) if block.on => Some((band.clone(), block.turn_deg)),
            _ => None,
        }
    }

    /// This map with the skyline's strip laid over its base, as if `band`
    /// had been in the ImageSet it was built with: the map, its key and its
    /// casters' bloom are that Env's, bit for bit. The app's two phases: build
    /// the map without the strip, hand the strip [`Self::skyline_light`],
    /// render it, attach it here. Only what reads the band is done again: its
    /// lights by region, the casters' bloom (at the width the map was built
    /// for) and the key, which is measured again on the next ask. The turn is
    /// the params' (Sky mode with the block on; otherwise the map is returned
    /// unchanged, as the ImageSet path draws no skyline then). The casters'
    /// rows are rastered on this thread; [`Self::with_skyline_par`] spreads them.
    pub fn with_skyline(self, band: std::sync::Arc<skyline::SkylineBand>) -> Env {
        self.with_skyline_par(band, &|| false, &caster::serial_rows).expect("a bloom nothing cancels is built")
    }

    /// [`Self::with_skyline`] with the casters' bloom rows spread by `run`
    /// (as [`Self::new_for_width_par`]), polling `cancelled`: None when it
    /// stopped (or the runner skipped a row), and the map is then dropped.
    pub fn with_skyline_par(mut self, band: std::sync::Arc<skyline::SkylineBand>, cancelled: &dyn Fn() -> bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Env> {
        // a hybrid studio's skyline stands in its outside, and its room's light through its openings is that
        // outside's: the room is built again against it (as a map built with the strip from the start has it)
        if self.params.is_hybrid() {
            if let Some(outside) = self.window_sky.take() {
                let had = outside.skyline.is_some();
                let outside = (*outside).with_skyline_par(band.clone(), cancelled, run)?;
                let now = outside.skyline.is_some();
                self.window_sky = Some(Box::new(outside));
                if now != had && self.params.mode() == Mode::Studio {
                    if let Some(room) = self.params.studio.room.clone() {
                        let built = if room.office.is_some() {
                            build_studio_office(&mut self.studio, &room, self.window_sky.as_deref(), &self.params, cancelled, run)
                        } else {
                            build_studio_room(&mut self.studio, &room, &mut self.window_sky, &mut self.ground_slot, Sampling::bake(self.room_width, None), cancelled, run)
                        };
                        if !built {
                            return None;
                        }
                    }
                }
            }
        }
        let Some(skyline) = Env::skyline_of(&self.params, &band) else {
            return Some(self);
        };
        self.city_peaks = Some(skyline.0.peaks());
        self.city_skirt = Some(self.skirt_for(&skyline.0, skyline.1));
        // a roof's near buildings let looks through to the strip's ground seated for the strip's own eye (`round_roof`)
        if let (Some(near), true) = (self.near_city.as_mut(), skyline.0.eye_m > 0.0) {
            match std::sync::Arc::get_mut(near) {
                Some(near) => near.kit.set_env_eye(skyline.0.eye_m),
                None => log!("hdri near city: shared as the strip came in; its ground is seen from the roof's eye"),
            }
        }
        self.skyline = Some(skyline);
        // a held lake's mirror table was made without the city, and so were a released one's rows
        self.held_mirror = None;
        self.lobe_sky = MirrorSky::lazy(MIRROR_LOBE_W);
        self.drop_runway_mirror();
        // The bloom read the base without the city: it is rastered again from
        // nothing, in list order, as the build rastered it.
        self.studio.clear_caster_blooms();
        if !self.build_caster_bloom(self.bloom_width, cancelled, run) {
            return None;
        }
        self.measured_key = OnceLock::new();
        Some(self)
    }

    /// The sky's light as the skyline needs it (`makepad_skyline::SkyLight`,
    /// field by field, the app adding `lights_by_day` and `design_gain`), taken
    /// from this map itself, so the city follows the sky the map draws: in the
    /// strip's frame (turned by the skyline block's turn_deg; 0 without a
    /// block), map units before intensity.
    /// - The rings: the base as the map draws it under the skyline (clouds,
    ///   volume, the weathered sky and its wet ground, a base image) at
    ///   u = (i + 0.5) / RING, at 1 and 15 degrees, and the ground ring below
    ///   the horizon, without its points (the discs and the stars, whose light
    ///   the ring's few looks cannot sample; the sun's reaches the strip as
    ///   `sun_rgb`), and before the weather's veil and its bolt: the map veils
    ///   the strip in front of it (`base_at`), so a texel the strip hazes to
    ///   the ring is, veiled once, the map's own horizon (`sea_low`,
    ///   `sea_high`: the sky the strip's sea mirrors, as the map shows it,
    ///   through its weather; without one the rings). A wet ground is read
    ///   with its puddles at their mean share (`weather::Puddles::Even`, the
    ///   owner's ruling): the ground ring's 64 looks would otherwise land on a
    ///   puddle or between them, and the strip's near ground would be striped.
    /// - `wet` and `ground_damp`: the puddles' mean share of the map's ground
    ///   (`Weather::puddle_share`, 0 on a dry ground or without a sky) and the
    ///   ground ring read with no puddles (`weather::Puddles::Dry`; the ground
    ///   ring itself when `wet` is 0): under a wet ground the strip keeps its
    ///   own ground, the damp ring (its near rise, its land, its lakes'
    ///   bottoms), and below the horizon, its flat ground at every depression,
    ///   leaves the puddles' share clear (`SkyLight::floor_share` over a
    ///   host's ground; plan hdri-6 §5, fix wave 1), where this map lays its
    ///   puddles, their water and what they mirror (`under_band`), so nothing
    ///   is mirrored twice.
    /// - `aurora`: the aurora's share of `sea_low` and `sea_high` (the same rings read without it, subtracted), only
    ///   while it draws: what the strip's water mirrors of it at night (plan hdri-7 D12).
    /// - `sun_rgb`: the sun's irradiance through the cover the key is dimmed
    ///   by (`cover_toward_disc`), times the key's own fade over the horizon, / pi:
    ///   so under a closed deck the strip is as unlit by the sun as the key.
    /// - `ambient_rgb`: the rest of the map's own white ground's light (its
    ///   ground gain included), so `sun_rgb * sin(el) + ambient_rgb` is the
    ///   white ground straight down, before the veil as the rings are. Never
    ///   under 0.
    /// In Studio mode the rings are the backdrop and the sun and the ambient
    /// are 0; under an image that is the whole base the rings are the image
    /// and the sun and the ambient the generated sky's (the image is not metered).
    /// Each look is along its exact direction; once the light under the clouds
    /// was measured on the GPU's records of the cloud volumes
    /// (`attach_cloud_records_in`) the looks over the horizon are a bake's of
    /// their width, so the rings read the clouds the map draws, as the ground's
    /// gain and the dome do: along an exact direction a volume is marched on the
    /// CPU, another look (under a closed Nimbostratus, sun 30 degrees up, its
    /// ring at 1 degree was the clear sky's, 19 times the drawn horizon). So a
    /// host asks for the strip after the records are attached.
    pub fn skyline_light(&self) -> skyline::SkylineLight {
        // a hybrid studio's skyline stands under its outside's sky
        if self.params.is_hybrid() {
            if let Some(outside) = &self.window_sky {
                return outside.skyline_light();
            }
        }
        use skyline::RING;
        let turn = self.params.skyline.as_ref().map_or(0.0, |block| block.turn_deg);
        // The sky's looks read the clouds as the map draws them: as a bake of the width of the GPU's records the light
        // under them was measured on looks (`drawn_light_width`: its texel's lookups read them); else, as the ground's
        // looks always are, along exact directions.
        let sky_texel = self.drawn_light_width.map_or(0.0, |width| std::f32::consts::TAU / width.max(2) as f32);
        // (over a floor its water is read as its bed: the strip's sea shows that bottom through its own water, D2)
        let at = Sampling { bare: true, unveiled: true, even_ground: true, floor_bed: self.floor.is_some(), ..Sampling::default() };
        let sky_at = Sampling { texel: sky_texel, ..at };
        let ring_seen = |el_deg: f32, at: Sampling| -> [[f32; 3]; RING] {
            let mut ring = [[0.0; 3]; RING];
            for (i, entry) in ring.iter_mut().enumerate() {
                let u = ((i as f32 + 0.5) / RING as f32 + turn / 360.0).rem_euclid(1.0);
                let d = vec(ibl::equirect_uv_to_dir([u, 0.5 - el_deg / 180.0]));
                *entry = arr(self.base_under_skyline(d, None, at));
            }
            ring
        };
        let (ring_low, ring_high, ground_ring) = (ring_seen(skyline::RING_LOW_DEG, sky_at), ring_seen(skyline::RING_HIGH_DEG, sky_at), ring_seen(-skyline::GROUND_RING_DEG, at));
        // The sky the strip's sea mirrors: as the map shows it, through its weather (the light a far sea mirrors has
        // come through the rain and fog to the water); without a weather the rings themselves.
        let (sea_low, sea_high) = match self.weather {
            Some(_) => {
                let seen = Sampling { bare: true, texel: sky_texel, ..Sampling::default() };
                (ring_seen(skyline::RING_LOW_DEG, seen), ring_seen(skyline::RING_HIGH_DEG, seen))
            }
            None => (ring_low, ring_high),
        };
        // The strip's wet ground (plan hdri-6 §5): the puddles' share and the ground between them; the map's floor holds the water.
        let wet = match &self.weather { Some(weather) if self.atmo.is_some() => weather.puddle_share(), _ => 0.0 };
        let ground_damp = if wet > 0.0 { ring_seen(-skyline::GROUND_RING_DEG, Sampling { damp_ground: true, ..at }) } else { ground_ring };
        // The aurora as the map shows it at the sea's two rings, for the strip's water to mirror at night (plan
        // hdri-7 D12): the sea's rings less the same rings without it, so the cover and the veil in front are the map's.
        let sea_at = match self.weather {
            Some(_) => Sampling { bare: true, texel: sky_texel, ..Sampling::default() },
            None => sky_at,
        };
        let aurora = self.night.as_ref().filter(|night| night.has_aurora()).map(|_| {
            let without = Sampling { no_aurora: true, ..sea_at };
            let less = |with: &[[f32; 3]; RING], el_deg: f32| -> [[f32; 3]; RING] {
                let bare = ring_seen(el_deg, without);
                std::array::from_fn(|i| std::array::from_fn(|c| (with[i][c] - bare[i][c]).max(0.0)))
            };
            (less(&sea_low, skyline::RING_LOW_DEG), less(&sea_high, skyline::RING_HIGH_DEG))
        });
        let Some(atmo) = &self.atmo else {
            return skyline::SkylineLight { sun_u: 0.0, sun_el_deg: -90.0, sun_rgb: [0.0; 3], ambient_rgb: [0.0; 3], ring_low, ring_high, ground_ring, sea_low, sea_high, wet, ground_damp, aurora, floor: false, adaptation: 1.0 };
        };
        let pi = std::f32::consts::PI;
        // (the sun where its light arrives from, the drawn disc's centre, and up while that disc is over the drawn
        // horizon: as the key)
        let sun = atmo.disc_dir();
        let elevation = sun.y.clamp(-1.0, 1.0).asin();
        let outer = atmo.sun_outer_radius();
        let visible = smoothstep(-outer, outer, elevation + atmo.horizon_dip());
        let sun_rgb = if visible > 0.0 { atmo.sun_irradiance() * (self.cover_toward_disc(sun, Disc::Sun) * visible / pi) } else { Vec3f::default() };
        // The white ground as the map lights it: the atmosphere's (the sky and
        // the sun over a level surface) and the night's, times the ground gain.
        let rise = sun.y.max(0.0);
        let night = self.night.as_ref().map_or(Vec3f::default(), |night| night.ground(vec3f(0.0, -1.0, 0.0), Vec3f::all(1.0)));
        let white = ((atmo.sky_irradiance() + atmo.sun_irradiance() * rise) * (1.0 / pi) + night) * self.ground_gain;
        let ambient = white - sun_rgb * rise;
        let ambient = vec3f(ambient.x.max(0.0), ambient.y.max(0.0), ambient.z.max(0.0));
        skyline::SkylineLight {
            sun_u: (ibl::dir_to_equirect_uv(arr(sun))[0] - turn / 360.0).rem_euclid(1.0),
            sun_el_deg: elevation.to_degrees(),
            sun_rgb: arr(sun_rgb),
            ambient_rgb: arr(ambient),
            ring_low,
            ring_high,
            ground_ring,
            sea_low,
            sea_high,
            wet,
            ground_damp,
            aurora,
            floor: self.floor.is_some(),
            adaptation: night::adaptation(atmo.sun_dir()),
        }
    }

    /// 2^intensity_ev, the factor every lookup ends with (for the tests; the
    /// layers read the field).
    #[cfg(test)]
    pub(crate) fn scale(&self) -> f32 {
        self.scale
    }

    /// Linear radiance arriving from `dir` (unit, world space, as displayed:
    /// rotation already applied). Order: undo the rotation, base layer (Sky:
    /// atmosphere + disc + stars + moon + glow + night ground, then the clouds
    /// over it, then the weather; Studio: backdrop, under any gobo shadow cast
    /// onto it; or a base image, the whole base or below its mask, the
    /// weather's veil over it there too), the skyline over the base (Sky mode,
    /// the veil in front of it too), lights overlay, x 2^intensity_ev.
    pub fn radiance(&self, dir: Vec3f) -> Vec3f {
        self.radiance_with(dir, None, Sampling::default())
    }

    /// [`Self::radiance`] with the key's own term left out (`Some`): the key
    /// light skipped, the sun's disc not drawn, or the share of the moon's disc
    /// the key carries taken off it. Everything else (the sky around a disc,
    /// the light it puts on the clouds, every other light) is drawn as before,
    /// so this is the map without exactly its key's light (N3). `None` is
    /// `radiance`, bit for bit. The base is the mode's own, a base image, or
    /// both through the image's mask. `at` is what a bake hands its lookups:
    /// its cloud march, when it has one, and its texel size.
    fn radiance_with(&self, dir: Vec3f, without: Option<KeyTerm>, at: Sampling) -> Vec3f {
        // The layers live in the map's own frame; turning the map by
        // rotation_deg (ibl's sign) is turning the lookup the other way.
        let d = rotate_y(dir, -self.params.rotation_deg);
        let base = self.base_at(d, without, at);
        // The map without its key (N3) leaves the key light out here.
        tinted(self.lights_over(d, base, without == Some(KeyTerm::Light), at) * self.scale, self.white)
    }

    /// The base under the lights along `d`, in the map's own frame: the
    /// mode's own base layer, a base image, or both through the image's mask;
    /// then the skyline over all of it, the weather's veil in front of the
    /// city as it is in front of the sky, over the distance to what the strip
    /// shows there and without the rain's shafts, which hang behind it
    /// (`city_veil`, `skyline::over_veiled`): the strip's coverage veiled over
    /// its own distance, the base behind it as the map veils it; its lights
    /// shine through (`city_lit`, plan hdri-6 R4). The city hides what stands
    /// behind it, a storm's bolt included. Where the strip gives way to a wet
    /// floor (`under_band`), the floor's puddles lie over the strip's floor as
    /// the map's own field lays them, the strip's ground between them. Without
    /// a skyline the base is drawn exactly as before.
    fn base_at(&self, d: Vec3f, without: Option<KeyTerm>, at: Sampling) -> Vec3f {
        let c = self.base_under_lamps(d, without, at);
        let c = self.near_city_over(d, c, without, at);
        let c = self.islet_over(d, c, at);
        let c = self.stadium_over(d, c, without, at);
        // (a runway's lights stand low: a guardrail stands in front of them)
        self.street_lamps_over(d, c, at, &|c| self.runway_lights_over(d, c, at))
    }

    /// A roof's near buildings over the base `c` along `d` (`NearCity`): what the kit meets from the roof's eye, the
    /// base where it meets nothing (the skyline, the sky and the ground past its reach), the base along a look its
    /// glass mirrors or its silhouettes' rays take; under a weather that veils, what it meets veiled over its distance
    /// as the skyline's strip is (`city_veil`). Nothing without a kit, and nothing over its tallest roof.
    fn near_city_over(&self, d: Vec3f, c: Vec3f, without: Option<KeyTerm>, at: Sampling) -> Vec3f {
        let Some(near) = &self.near_city else { return c };
        if d.y > 0.0 && near.eye.y > near.kit.city.top + 1.0 {
            return c;
        }
        let seen = near.kit.view_spread(near.eye, d, at.texel, at.texel.max(at.points), &|v| if v == d { c } else { self.base_under_lamps(v, without, at) });
        match &self.weather {
            Some(weather) if weather.veils() && !at.unveiled => match near.distance(d) {
                Some(far) => self.city_veil(weather, d, Some(far), seen, at.texel),
                None => seen,
            },
            _ => seen,
        }
    }

    /// A runway's lights over the base along `d` (`floor::FloorModel::runway_lights_seen`, runway.rs): their lenses
    /// after dusk at their share of the texel or, where a row's lights stand closer than the texel, as the row's line,
    /// with a faint glow round the near ones; their stalks and lenses, where near enough to show, hide what lies behind
    /// and are lit under `floor_lit` (the sky by the face's normal, the key by its cosine). Nothing without a runway's
    /// lights.
    fn runway_lights_over(&self, d: Vec3f, c: Vec3f, at: Sampling) -> Vec3f {
        let Some(floor) = &self.floor else { return c };
        if !floor.has_runway_lights() || self.atmo.is_none() {
            return c;
        }
        let seen = floor.runway_lights_seen(d, at.texel, &self.runway_fitting(), &self.far_light_kept(d));
        if seen == runway::LightsSeen::default() {
            return c;
        }
        c * (1.0 - seen.cover) + seen.colour + seen.light
    }

    /// The light on a runway light's fitting or a panel round the runway of face normal n per unit of its albedo
    /// (`floor_lit`: the sky by the face's normal, the key by its cosine).
    fn runway_fitting(&self) -> impl Fn(Vec3f) -> Vec3f + '_ {
        let light = &self.floor_lit;
        move |n: Vec3f| -> Vec3f {
            let key = self.floor_light().and_then(|light| light.key_dir).map_or(0.0, |k| n.dot(vec(k)).max(0.0));
            (light.day(arr(n), key) + light.night(arr(n), key)) * (1.0 / std::f32::consts::PI)
        }
    }

    /// What a far light (the town round a runway, its terminal) `far` metres off along `d` keeps of its light: what the
    /// skyline's strip there does not cover where it stands nearer than the light (its coverage; a covered texel
    /// without a distance stands in front), and what the weather's rain and fog leave over its path
    /// (`Weather::light_through`, as the strip's own lights keep: `city_lit`). The strip is read once, at the first
    /// light that asks.
    fn far_light_kept(&self, d: Vec3f) -> impl Fn(f32) -> f32 + '_ {
        let strip: Cell<Option<Option<(f32, Option<f32>)>>> = Cell::new(None);
        move |far: f32| {
            let s = match strip.get() {
                Some(s) => s,
                None => {
                    let s = self.city_far_at(d).map(|(s, at, _)| (s[3], at));
                    strip.set(Some(s));
                    s
                }
            };
            let hidden = match s {
                Some((_, Some(at))) if at >= far => 0.0,
                Some((a, _)) => a.clamp(0.0, 1.0),
                None => 0.0,
            };
            let through = match &self.weather {
                Some(weather) if weather.veils() => weather.light_through(d, far),
                _ => 1.0,
            };
            (1.0 - hidden) * through
        }
    }

    /// A Beach's islet out at sea (`floor::FloorModel::islet_seen`) over the base `c` along `d`: in front of the sky,
    /// its clouds and the far sea, lit as the floor's ground is (`floor_lit`: the sky by its faces' tilt toward the eye
    /// and up, the key by its cosine on them) and seen through the air over its distance as the floor's far ground is
    /// (`Atmosphere::sky_over_at`, the look held a hair under level so the air's own path is the level one). The floor
    /// draws only under the horizon, so the islet stands here, in the sky's lookup. `c` itself for every other kind.
    fn islet_over(&self, d: Vec3f, c: Vec3f, at: Sampling) -> Vec3f {
        let (Some(floor), Some(atmo)) = (&self.floor, &self.atmo) else { return c };
        let Some(hit) = floor.islet_seen(d, at.texel) else { return c };
        let level = vec3f(d.x, 0.0, d.z).normalize();
        let n = (vec3f(0.0, 0.8, 0.0) - level * 0.6).normalize();
        let key_dir = self.floor_light().and_then(|light| light.key_dir).map(vec);
        let key = key_dir.map_or(0.0, |k| n.dot(k).max(0.0));
        let light = &self.floor_lit;
        let e = light.day(arr(n), key) + light.night(arr(n), key);
        let ground = vec3f(hit.albedo[0], hit.albedo[1], hit.albedo[2]) * e * (1.0 / std::f32::consts::PI);
        let look = vec3f(d.x, d.y.min(-1.0e-5), d.z).normalize();
        let seen = atmo.sky_over_at(look, ground, 1.0, hit.dist);
        // (a weather's rain haze and fog lie between the eye and the islet over its distance, as over the skyline's
        // strip, `city_veil`; the base `c` behind it is veiled already)
        let seen = match &self.weather {
            Some(weather) if !at.unveiled => self.city_veil(weather, d, Some(hit.dist), seen, at.texel),
            _ => seen,
        };
        c + (seen - c) * hit.cover
    }

    /// The light a level ground along `d` takes under this map's sky and the part of it that is the sky's, for a shadow
    /// laid over it (`street_lamps_over`), from the clear sky's (`sky`) and all of it with the key (`all`, the floor's
    /// light, `floor::FloorLighting`): the ground there already carries the cover's gain (`ground_gain`, through
    /// `weather::relit_ground`), whose light is the dome as drawn and the key through the clouds over the clear sky's.
    /// So all of it is `all` times that gain, the key's part is the clear key's dimmed by the cover along the sun
    /// (`weather_sun` over the sun's light), and the rest is the sky's: the light of sunlit cumulus fills a shade, it is
    /// not taken away with the key. Where nothing covers the sky it is `sky` and `all` as they were. Every shadow laid
    /// there takes this split: the guardrail's, a room's and a mesh scene's.
    fn under_cover(&self, d: Vec3f, sky: Vec3f, all: Vec3f) -> (Vec3f, Vec3f) {
        let gain = weather::relit_ground(d, Vec3f::all(1.0), self.ground_gain);
        let cover = self.key_through_cover();
        if gain == Vec3f::all(1.0) && cover == Vec3f::all(1.0) {
            return (sky, all);
        }
        let lit_all = vec3f(all.x * gain.x, all.y * gain.y, all.z * gain.z);
        let key = all - sky;
        let key = vec3f(key.x.max(0.0) * cover.x, key.y.max(0.0) * cover.y, key.z.max(0.0) * cover.z);
        let sky = lit_all - key;
        (vec3f(sky.x.max(0.0), sky.y.max(0.0), sky.z.max(0.0)), lit_all)
    }

    /// The share of the clear key's light (per channel) the clouds let through along it: the sun's light under them
    /// (`weather_sun`) over its clear light, as the ground's key takes it (`under_cover`) and a mesh scene's things are
    /// lit by (`mesh_layer`, `mesh_glow`). All of it for the moon's key and where nothing covers the sun.
    fn key_through_cover(&self) -> Vec3f {
        let lit = &self.floor_lit;
        let through = |w: f32, s: f32| if s > 0.0 { (w / s).clamp(0.0, 1.0) } else { 1.0 };
        if lit.sun_key { vec3f(through(self.weather_sun.x, lit.sun.x), through(self.weather_sun.y, lit.sun.y), through(self.weather_sun.z, lit.sun.z)) } else { Vec3f::all(1.0) }
    }

    /// The stadium over the base along `d` (`stadium::Stadium::seen`): in front of the grass where the look meets it
    /// (the floor's eye over it), of the sky above. Without a stadium the base is returned as it is.
    fn stadium_over(&self, d: Vec3f, c: Vec3f, without: Option<KeyTerm>, at: Sampling) -> Vec3f {
        let Some(stadium) = &self.stadium else { return c };
        let eye = self.floor.as_ref().map_or(1.7, |floor| floor.eye_m());
        let tmax = if d.y < 0.0 { eye / -d.y } else { f32::INFINITY };
        let (seen, behind, front) = stadium.seen(d, tmax, at.texel).unwrap_or((Vec3f::default(), 1.0, tmax));
        // the damp night air between (`stadium_mist`): what lies behind the stadium at its own depth, the stadium at
        // its front's, each dimmed by the air to it and with the light the air adds on the way
        let (mist_b, mist_f) = (stadium.mist_at(d, tmax), stadium.mist_at(d, front));
        let out = match (mist_b, mist_f) {
            (Some((add_b, tr_b)), Some((add_f, tr_f))) => seen * tr_f + add_f * (1.0 - behind) + (c * tr_b + add_b) * behind,
            _ => seen + c * behind,
        };
        // the blades the planes draw before a foot of what stands on the turf (a board's, a post's, a flag pole's: the
        // planes' front cover, `stadium::TurfFeet`) hide that share of what the look meets there: they are the turf
        // just before that foot (the ground behind it lies in its shadow), as seen there, in the air to it
        let cover = match &self.floor_planes {
            Some(planes) if !at.bare && d.y < 0.0 && front < tmax => planes.sample(d).map_or(0.0, |(t, share)| t.front * share),
            _ => 0.0,
        };
        if cover > 0.0 {
            // (where the look enters the blades it meets there: the taller they stand over the point it meets on the
            // foot, the farther before it, within the row; so each texel up the foot sees its own turf, not one
            // ground point per column)
            let flat = (d.x * d.x + d.z * d.z).sqrt().max(1.0e-6);
            let y = (eye + d.y * front).max(0.0);
            let before = (STADIUM_FOOT_BEFORE_M + (STADIUM_ROW_TOP_M - y).max(0.0) * flat / (-d.y).max(1.0e-4)).min(STADIUM_ROW_DEEP_M);
            let r = (front * flat - before).max(0.3);
            let n = (eye * eye + r * r).sqrt();
            let dg = vec3f(d.x / flat * r / n, -eye / n, d.z / flat * r / n);
            let ground = self.base_under_lamps(dg, without, at);
            let turf = match stadium.mist_at(dg, n) {
                Some((add, tr)) => ground * tr + add,
                None => ground,
            };
            return out + (turf - out) * cover;
        }
        out
    }

    /// The stadium of `sp` for this map: placed by the floor's pitch, its light lifted as the night is and taking the
    /// floor's light (the map's sky and sun) where there is a floor. None when a newer request overtook it (`cancelled`,
    /// or the runner skipped its rows).
    fn build_stadium(&self, sp: &params::StadiumParams, cancelled: &dyn Fn() -> bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<std::sync::Arc<stadium::Stadium>> {
        let floor_params = self.params.floor.as_ref().filter(|floor| floor.on);
        let eye = self.floor.as_ref().map_or(1.7, |floor| floor.eye_m());
        let albedo = self.floor.as_ref().map_or([0.10, 0.12, 0.05], |floor| floor.mean_albedo(60f32.to_radians()));
        let lift = self.atmo.as_ref().map_or(1.0, |atmo| night::adaptation(atmo.sun_dir()));
        let lux = atmosphere::SUN_IRRADIANCE / 1.0e5 * lift;
        // (how far after dusk: the mist the floods light is the night's; by day the atmosphere's haze is the air)
        let night = self.atmo.as_ref().map_or(1.0, |atmo| 1.0 - stadium::smooth(-6.0, 0.0, atmo.sun_dir().y.clamp(-1.0, 1.0).asin().to_degrees()));
        let key = self.floor_light().and_then(|light| light.key_dir);
        let env = self.floor.as_ref().map(|floor| {
            let g = floor.mean_albedo(30f32.to_radians());
            (self.floor_lit, key, vec3f(g[0], g[1], g[2]))
        });
        stadium::Stadium::shared(sp, floor_params, eye, albedo, env, lux, night, cancelled, run)
    }

    /// A road's guardrail (guardrail.rs) and the ground shadows of the guardrail, a room standing on the ground
    /// (`room_shell`) and any mesh scene standing on the ground (`Self::mesh_layer` draws the meshes themselves over
    /// the bake). `behind` draws what stands behind them over the ground (a runway's lights), after their shadow and a
    /// room's on the ground. Nothing but `behind` without a floor with a guardrail, meshes or such a room.
    fn street_lamps_over(&self, d: Vec3f, c: Vec3f, at: Sampling, behind: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        let Some(floor) = &self.floor else { return behind(c) };
        let casters = floor.has_rail();
        // (a mesh scene's shadows on the ground are laid here; the meshes themselves are drawn over the bake,
        // `Self::meshes_over`)
        let meshes = floor.meshes().is_some() && floor.takes_mesh_shadows();
        if (!casters && !meshes && self.room_shell.is_none()) || self.atmo.is_none() {
            return behind(c);
        }
        let Some(atmo) = &self.atmo else { return behind(c) };
        let key_dir = self.floor_light().and_then(|light| light.key_dir).map(vec);
        let light = &self.floor_lit;
        // the sky a guardrail's steel mirrors: the lake's table of it
        let table_at = Sampling { texel: at.texel, cache: at.cache, gpu: at.gpu, horizon: at.horizon, ..Sampling::default() };
        let table_sky = |v: Vec3f| self.mirrored_sky(v, table_at);
        let table = self.held_mirror.as_ref().unwrap_or(&self.lobe_sky);
        // the ground under them: in the rail's shadow it loses the key's light, and under the rail the sky's that the
        // beam hides (a hybrid studio's outside too: the ground it shows lies past the room)
        let c = {
            // (a mesh scene's shadow falls on the planes' relief where they hold the look, at the ground the texel shows
            // (`FloorPlanes::ground_dist`: a brow's texel is no point in the air past it); the texel's footprint is laid
            // level there: the planes' normal carries the ripples and the blades' lean, no slope to spread the looks over)
            let relief = || {
                let (dist, share) = self.floor_planes.as_deref()?.ground_dist(d).filter(|(_, share)| *share > 0.0 && d.y < -1.0e-3)?;
                let flat = floor.eye_m() / -d.y;
                Some((flat + (dist - flat) * share, vec3f(0.0, 1.0, 0.0)))
            };
            let ground = if meshes { relief() } else { None };
            let (mut shadow, mut hidden, glow) = floor.cast_on_ground_lit(d, at.texel, key_dir, ground);
            let mut fill = Vec3f::default();
            // (and a room standing on the ground, past its mouths: its roof's or deck's shadow and the sky it hides)
            if let Some(shell) = self.room_shell.as_ref().filter(|_| d.y < -1.0e-3) {
                let to_ground = floor.eye_m() / -d.y;
                let level = vec3f(d.x, 0.0, d.z).normalize();
                let side = vec3f(-level.z, 0.0, level.x);
                let g = d * to_ground;
                let s = match key_dir {
                    Some(k) => shell.shadow(g, k, floor::KEY_DISC, level, to_ground * at.texel / -d.y, side, to_ground * at.texel),
                    _ => 0.0,
                };
                let h = shell.hidden(g);
                (shadow, hidden) = (1.0 - (1.0 - shadow) * (1.0 - s), 1.0 - (1.0 - hidden) * (1.0 - h));
                fill = shell.fill * h;
            }
            if shadow > 0.0 || hidden > 0.0 {
                let up = [0.0, 1.0, 0.0];
                let k = key_dir.map_or(0.0, |k| k.y.max(0.0));
                let sky = light.day(up, 0.0) + light.night(up, 0.0);
                let all = light.day(up, k) + light.night(up, k);
                let lamps = if floor.has_runway_lights() { floor.runway_pools(d, vec3f(0.0, 1.0, 0.0), at.texel) } else { Vec3f::default() };
                let (sky, all) = self.under_cover(d, sky, all);
                let kept = |sky: f32, all: f32, lamps: f32, glow: f32| if all + lamps > 0.0 { (sky * (1.0 - hidden) + sky * glow + (all - sky).max(0.0) * (1.0 - shadow) + lamps) / (all + lamps) } else { 1.0 };
                let albedo = floor.mean_albedo((-d.y).clamp(0.0, 1.0).asin());
                let made = |c: f32, all: f32, lamps: f32, fill: f32, albedo: f32| {
                    let most = SHELL_FILL_ALBEDO * albedo * std::f32::consts::FRAC_1_PI;
                    fill * if all + lamps > 0.0 { (c / (all + lamps)).min(most) } else { albedo * std::f32::consts::FRAC_1_PI }
                };
                let air = if d.y < 0.0 { self.thing_air_in(atmo, floor, d * (floor.eye_m() / -d.y), Vec3f::all(1.0), at, false).1 } else { Vec3f::default() };
                let ground = c - air;
                vec3f(
                    air.x + ground.x * kept(sky.x, all.x, lamps.x, glow.x) + made(ground.x.max(0.0), all.x, lamps.x, fill.x, albedo[0]),
                    air.y + ground.y * kept(sky.y, all.y, lamps.y, glow.y) + made(ground.y.max(0.0), all.y, lamps.y, fill.y, albedo[1]),
                    air.z + ground.z * kept(sky.z, all.z, lamps.z, glow.z) + made(ground.z.max(0.0), all.z, lamps.z, fill.z, albedo[2]),
                )
            } else {
                c
            }
        };
        let c = behind(c);
        if !casters {
            return c;
        }
        let shade = |p: Vec3f, face: Vec3f, material: tri_bvh::TriMaterial| -> Vec3f {
            let n = face;
            let zinc = if material == tri_bvh::TriMaterial::Rail { guardrail::zinc(p, p.length() * at.texel) } else { guardrail::Zinc::PLAIN };
            let n = if zinc.tilt == Vec3f::default() { n } else { (n + zinc.tilt).normalize() };
            let albedo = Vec3f::all(LAMP_ALBEDO[material as usize] * zinc.tone);
            let key = key_dir.map_or(0.0, |k| n.dot(k).max(0.0));
            // (the rail stands in its own light: the beam shades its valley, its underside and its posts)
            let off = p + face * 0.004;
            let key = match key_dir {
                Some(k) if material == tri_bvh::TriMaterial::Rail && key > 0.0 && (floor.blocked(off, k) || self.room_shell.is_some_and(|shell| shell.blocks(off, k))) => 0.0,
                _ => key,
            };
            let e = light.day(arr(n), key) + light.night(arr(n), key) + floor.lamp_irradiance(p, n);
            let c = albedo * e * (1.0 / std::f32::consts::PI);
            match material {
                tri_bvh::TriMaterial::Grass => {
                    let height = (p.y + floor.eye_m()).max(0.0);
                    let open = (height / BLADE_OPEN_M).clamp(0.0, 1.0);
                    let colour = blade_colour(floor, p);
                    // the sky's light by how open the blade stands there; the key's on either face (a leaf passes
                    // light on), where neither the rail nor another blade stands in its way
                    let up = [0.0, 1.0, 0.0];
                    let sky = (light.day(up, 0.0) + light.night(up, 0.0)) * (BLADE_ROOT + (1.0 - BLADE_ROOT) * open.sqrt());
                    let mut e = sky + floor.lamp_irradiance(p, vec3f(0.0, 1.0, 0.0));
                    if let Some(k) = key_dir.filter(|k| k.y > 0.0) {
                        let facing = face.dot(k);
                        let lit = 0.35 + 0.65 * facing.max(BLADE_PASS * (0.0 - facing));
                        if !floor.blocked(p + k * 0.006, k) && !self.room_shell.is_some_and(|shell| shell.blocks(p, k)) {
                            e += (light.day(up, 1.0) - light.day(up, 0.0) + light.night(up, 1.0) - light.night(up, 0.0)) * lit.min(1.0);
                        }
                    }
                    colour * e * (1.0 / std::f32::consts::PI)
                }
                tri_bvh::TriMaterial::Rail => {
                    let pi = std::f32::consts::PI;
                    let dirt = guardrail::dirt(p, p.y + floor.eye_m(), p.length() * at.texel);
                    // the steel that shows between its dirt, and the matt light off both (the ground's too, on the
                    // faces turned down to it)
                    let steel = dirt.stain * (zinc.tone * (1.0 - dirt.cover));
                    let (day, night) = light.bounce(arr(n), Vec3f::all(RAIL_GROUND));
                    let matt = (steel * LAMP_ALBEDO[material as usize] + dirt.albedo) * (e + day + night) * (1.0 / pi);
                    // the metal: its surroundings along the mirrored look, spread by its roughness (five looks: the
                    // sky's table over the horizon, the lit ground under it)
                    let v = -p.normalize();
                    let m = (n * (2.0 * n.dot(v)) - v).normalize();
                    let rough = zinc.rough * dirt.rough;
                    let spread = (RAIL_SPREAD * rough).min(0.6);
                    let (day, night) = light.bounce([0.0, -1.0, 0.0], Vec3f::all(RAIL_GROUND));
                    let ground = (day + night) * (1.0 / pi);
                    let sky_mean = (light.day([0.0, 1.0, 0.0], 0.0) + light.night([0.0, 1.0, 0.0], 0.0)) * (1.0 / pi);
                    // (a look that meets the rail again sees shaded steel)
                    let look = |v: Vec3f| {
                        if floor.blocked(off, v) {
                            return ground * RAIL_SELF;
                        }
                        let sky = (0.5 + 0.5 * v.y / spread).clamp(0.0, 1.0);
                        if sky > 0.0 { ground * (1.0 - sky) + table.sample(v, &table_sky).mix(sky_mean, RAIL_SKY_MEAN) * sky } else { ground }
                    };
                    let side = vec3f(m.z, 0.0, -m.x);
                    let side = if side.length() > 1.0e-3 { side.normalize() } else { vec3f(1.0, 0.0, 0.0) };
                    let up = Vec3f::cross(side, m);
                    let turned = |a: Vec3f| look((m + a * spread).normalize());
                    let around = look(m) * 0.36 + (turned(up) + turned(-up) + turned(side) + turned(-side)) * 0.16;
                    // how much of the sky over the face the rail hides (two looks up the face's own side)
                    let shut = |a: Vec3f| if floor.blocked(off, a) { 0.5 } else { 0.0 };
                    let shut = shut((face + vec3f(0.0, 0.7, 0.0)).normalize()) + shut((face + vec3f(0.0, 2.0, 0.0)).normalize());
                    let fresnel = |cosine: f32| RAIL_F0 + (1.0 - RAIL_F0) * (1.0 - cosine.clamp(0.0, 1.0)).powi(5);
                    let nv = n.dot(v).max(0.0);
                    let mut c = matt * (1.0 - 0.5 * shut) + steel * (around + floor.lamp_irradiance(p, m) * ((1.0 - shut) / pi)) * fresnel(nv);
                    if let Some(k) = key_dir.filter(|_| key > 0.0) {
                        let h = (k + v).normalize();
                        let alpha = (RAIL_ALPHA * rough).min(1.0);
                        let a2 = alpha * alpha;
                        let nh = n.dot(h).max(0.0);
                        let lobe = a2 / (pi * (nh * nh * (a2 - 1.0) + 1.0).powi(2));
                        // the key's own light on a face turned to it: what the key term adds
                        let lit = light.day(arr(n), 1.0) - light.day(arr(n), 0.0) + light.night(arr(n), 1.0) - light.night(arr(n), 0.0);
                        c += steel * lit * (fresnel(v.dot(h)) * lobe / (4.0 * nv.max(0.25)));
                    }
                    c
                }
                _ => c,
            }
        };
        // Each face is seen through the air between it and the eye, as the ground beside it at its distance is
        // (`thing_air`): its day light by the share of the day's light on level ground, the rest the night's. The air
        // is worked out at the first face a lookup meets and kept for the faces within AIR_KEPT of its distance.
        let day = {
            let up = [0.0, 1.0, 0.0];
            let k = key_dir.map_or(0.0, |k| k.y.max(0.0));
            let (e_day, e_night) = (light.day(up, k), light.night(up, k));
            let share = |day: f32, night: f32| if day + night > 0.0 { day / (day + night) } else { 1.0 };
            vec3f(share(e_day.x, e_night.x), share(e_day.y, e_night.y), share(e_day.z, e_night.z))
        };
        let air: Cell<Option<(f32, Vec3f, Vec3f)>> = Cell::new(None);
        let seen_through = |p: Vec3f, face: Vec3f, material: tri_bvh::TriMaterial| -> Vec3f {
            let c = shade(p, face, material);
            let r = p.length();
            let (k, s) = match air.get() {
                Some((at_r, k, s)) if (r - at_r).abs() <= AIR_KEPT * at_r => (k, s),
                _ => {
                    let (k, s) = self.thing_air(atmo, floor, p, day, at);
                    air.set(Some((r, k, s)));
                    (k, s)
                }
            };
            c * k + s
        };
        // (a hybrid studio's outside draws the rail past the room's box: the room draws it inside)
        // (a texel past a room's mouths that the beam covers whole is drawn from its corners, as the room draws its own)
        let seen = match self.room_box {
            Some(_) => floor.rail_seen_within(d, at.texel, self.room_exit(d), f32::INFINITY, &seen_through),
            None => floor.lamps_seen_within(d, at.texel, 0.0, f32::INFINITY, &seen_through),
        };
        if !(seen.housing > 0.0) {
            return c;
        }
        c * (1.0 - seen.housing).max(0.0) + seen.colour
    }

    /// The air between the eye and a thing standing on the floor at `p` (metres from the eye, the map's frame: a rail's
    /// face, a post), as (k, s): what it leaves of the thing's light `c` is c k + s, per channel. One air
    /// for every drawing: the thing is seen through the air the floor's ground at its distance along its azimuth is
    /// seen through (the ground point under it). Its day light (the share `day` of it, per channel) as the ground's
    /// day light: the atmosphere's (`Atmosphere::sky_over_at`, the horizon haze's blend by the ground point's
    /// depression, or from a viewer height the air over its distance), then the clouds' relighting of the ground side
    /// (`ground_side_relit`, `weather::relit_ground`); the ground side is affine in the ground's light, so two of its
    /// colours give k and s. Its night light as the ground's night light: through the night air over that distance
    /// (`FloorModel::night_keep`), the night's glow at the horizon in front (`floor_ground`). Then the weather's rain
    /// haze and fog over the thing's own path (`Weather::veil_parts_within_at`, as the strip's city is veiled over its
    /// distance). The blend the ground keeps is the ground point's (`FloorFar::keep`: a Mountain's valley its own air,
    /// every other kind all of it). In open space no air lies between: (1, 0).
    fn thing_air(&self, atmo: &atmosphere::Atmosphere, floor: &floor::FloorModel, p: Vec3f, day: Vec3f, at: Sampling) -> (Vec3f, Vec3f) {
        self.thing_air_in(atmo, floor, p, day, at, true)
    }

    /// [`Self::thing_air`], its k worked out only where `slope` asks for it (else left at the night's share): the
    /// shadow on the ground takes the air's own light alone, and the ground side's second evaluation is half its cost.
    fn thing_air_in(&self, atmo: &atmosphere::Atmosphere, floor: &floor::FloorModel, p: Vec3f, day: Vec3f, at: Sampling, slope: bool) -> (Vec3f, Vec3f) {
        let (one, zero) = (Vec3f::all(1.0), Vec3f::default());
        if self.params.sky.is_open_space() {
            return (one, zero);
        }
        let ground = vec3f(p.x, -floor.eye_m(), p.z);
        let dist = ground.length();
        if !(dist > 0.0) || !dist.is_finite() {
            return (one, zero);
        }
        let g = ground * (1.0 / dist);
        let keep = if floor.kind() == FloorKind::Mountain { floor.sample_with(g, at.texel, false).keep } else { 1.0 };
        let side = |c: Vec3f| weather::relit_ground(g, self.ground_side_relit(g, atmo.sky_over_at(g, c, keep, dist), atmo, at, Some(dist), &|| Vec3f::default(), self.ground_gain), self.ground_gain);
        let a = side(zero);
        let b = if slope { side(one) - a } else { zero };
        let (pass, glow) = match &self.night {
            Some(night) => {
                let pass = floor.night_keep(g);
                (pass, night.glow_at_horizon(g) * (1.0 - pass))
            }
            None => (1.0, zero),
        };
        let k = b * day + (one - day) * pass;
        let s = a + glow;
        match &self.weather {
            Some(weather) if weather.veils() && !at.unveiled => {
                let r = p.length();
                let (kw, sw) = weather.veil_parts_within_at(p * (1.0 / r.max(1.0e-6)), self.weather_sun, self.dome, r, at.texel);
                (k * kw, s * kw + sw)
            }
            _ => (k, s),
        }
    }

    /// How far the look along `d` (unit, the map's frame, from the camera) runs inside the room this Env is the
    /// outside of (`room_box`) before it leaves the room's box: 0 for every other Env.
    fn room_exit(&self, d: Vec3f) -> f32 {
        let Some((lo, hi)) = self.room_box else { return 0.0 };
        let axis = |d: f32, lo: f32, hi: f32| if d > 0.0 { hi / d } else if d < 0.0 { lo / d } else { f32::INFINITY };
        axis(d.x, lo.x, hi.x).min(axis(d.y, lo.y, hi.y)).min(axis(d.z, lo.z, hi.z)).max(0.0)
    }

    fn base_under_lamps(&self, d: Vec3f, without: Option<KeyTerm>, at: Sampling) -> Vec3f {
        // A Mountain's valley takes everything below the horizon (plan hdri-8 Q4): the strip only what stands above it.
        // Under the summit with the ruin the strip's ranges are seen from the valley's height (`strip_look`), so they stand
        // on the valley's far floor, below the horizon too, past the valley's own ranges.
        let (sd, valley) = self.strip_look(d);
        if d.y < 0.0 && self.floor_takes_all() && !valley {
            return self.base_under_skyline(d, without, at);
        }
        // The distance and the light are read only where a weather veils the strip by them, or a deck takes its towers.
        let read = match &self.weather {
            _ if self.city_deck.is_some() => self.city_far_at(sd),
            Some(_) => self.city_far_at(sd),
            // (over a floor read on either side of the horizon apart, as `city_far_at` reads it)
            None if self.gives_way() => self.city_far_at(sd).map(|(s, _, _)| (s, None, None)),
            None => self.city_at(sd).map(|s| (s, None, None)),
        };
        let Some((s, far, light)) = read else {
            return self.base_under_skyline(d, without, at);
        };
        if s == [0.0; 4] {
            return self.base_under_skyline(d, without, at);
        }
        // (below the horizon the valley's own ground and ranges stand in front of the strip's where they are nearer than
        // where the strip stands)
        if valley && d.y < 0.0 && self.floor_at(d, at).map_or(true, |here| here.dist() < STRIP_OVER_VALLEY_M) {
            return self.base_under_skyline(d, without, at);
        }
        // An opaque texel hides the base outright (`over_veiled`), so the base
        // is not looked up behind it: a held bake's ranges, city and ground.
        // Where the strip gives way to a wet floor the texel is scaled to the
        // floor's puddles there (`under_band`).
        // (a tower standing into the deck fades into it, `skyline::CityDeck`, the base behind it showing)
        let (s, light) = self.into_deck(d, s, far, light);
        let (k, c) = self.under_band(d, s, without, at);
        let (s, light) = if k == 1.0 { (s, light) } else { (s.map(|c| c * k), light.map(|l| skyline::TexelLight { lum: l.lum * k, ..l })) };
        match &self.weather {
            Some(weather) => {
                // (what the strip's water mirrors is veiled up the mirror, `mirrored`)
                let m = self.mirrored(d, far);
                // (under wisps each veil is a march: the texel's surface and its coverage share one, `city_veil_once`)
                let once = self.city_veil_once(weather, d, far, m, at.texel);
                let veil = |x: Vec3f| match once {
                    Some((k, v)) => x * k + v,
                    None => self.strip_veil(weather, d, far, m, x, at.texel),
                };
                match self.city_lit(weather, d, m, s, light) {
                    None => skyline::over_veiled(s, c, &veil),
                    Some((surface, lit)) => skyline::over_veiled(surface, c, &veil) + lit,
                }
            }
            None => skyline::over_veiled(s, c, &|x| x),
        }
    }

    /// Strip texel `s` along `d` (above the horizon), `far` metres off where it has a distance, with its light `light`, as
    /// the low deck the towers stand into leaves it (`skyline::CityDeck`): its colour, coverage and light scaled by what
    /// the deck lets through. A texel without a distance (the glow, a tower's light over the sky) fades by its light's
    /// own distance. Unchanged without a deck, or where it leaves all.
    fn into_deck(&self, d: Vec3f, s: [f32; 4], far: Option<f32>, light: Option<skyline::TexelLight>) -> ([f32; 4], Option<skyline::TexelLight>) {
        let (Some(deck), Some(far)) = (&self.city_deck, far.or(light.map(|l| l.far))) else { return (s, light) };
        let k = deck.through(d, far);
        if k < 1.0 { (s.map(|c| c * k), light.map(|l| skyline::TexelLight { lum: l.lum * k, ..l })) } else { (s, light) }
    }

    /// How much of the strip texel along `d`, `far` m off, shows what the strip's water mirrors (`SkylineBand::mirrored`,
    /// plan hdri-6 fix wave 2): the light of what stands above the horizon, run down to the water and on to the eye over
    /// `far`. Its veil and its lights' run up the mirror, (d.x, -d.y, d.z), as a puddle's (`over_city`), not along `d`,
    /// whose path the weather ends on its floor short of `far` (`strip_veil`, `city_lit`). 0 without a distance, above
    /// the horizon, and for a band handed without the strip's eye.
    fn mirrored(&self, d: Vec3f, far: Option<f32>) -> f32 {
        match (&self.skyline, far) {
            (Some((band, _)), Some(far)) => band.mirrored(d, far),
            _ => 0.0,
        }
    }

    /// `city_veil` for a strip texel along `d`, `m` of it what the strip's water mirrors (`mirrored`): that share veiled
    /// up the mirror, (d.x, -d.y, d.z), over `far`, the rest along `d`. Both are affine in `x`, and so is the blend. At
    /// m 0, `city_veil` along `d` itself.
    fn strip_veil(&self, weather: &weather::Weather, d: Vec3f, far: Option<f32>, m: f32, x: Vec3f, texel: f32) -> Vec3f {
        if !(m > 0.0) {
            return self.city_veil(weather, d, far, x, texel);
        }
        let up = self.city_veil(weather, vec3f(d.x, -d.y, d.z), far, x, texel);
        if m >= 1.0 {
            return up;
        }
        let down = self.city_veil(weather, d, far, x, texel);
        down + (up - down) * m
    }

    /// `seen`, the map's sky along `v` above the horizon (veiled, its bolt in), with the skyline's strip laid over it where
    /// the strip covers `v`, veiled as `base_at` veils it, over the strip's distance there: what a wet ground mirrors (the
    /// light runs from the city to the puddle and on to the eye, about the city's distance). Without a skyline, `seen`
    /// itself.
    /// Where the texel has a distance, `own` gets the strip's own light in it, `veil_D(s) - (1 - a) veil_D(0)` (its
    /// coverage veiled over its distance), and the coverage `a`: the floor does not veil that light again (`base_layer`).
    /// Its lights are seen as the weather shows them (`city_lit`, plan hdri-6 R4) and go into `own` too, a light without
    /// coverage (the glow, a lamp over the sky) with a = 0, so it is veiled once, over the distance it burns at.
    /// The strip is seen only through `city_at`, which is None until the skirt is built, so the dome, the ground gain and
    /// the skirt's hold never see the mirrored city, and a map built with the band and one it is attached to agree.
    /// Without a weather (`weather` None: a floor's lake or sea under a clear sky, plan hdri-8 T7) nothing veils it. The
    /// veil's bows are averaged over the bake's texel `texel` (`city_veil`).
    fn over_city(&self, v: Vec3f, seen: Vec3f, weather: Option<&weather::Weather>, own: &Cell<Option<(Vec3f, f32)>>, texel: f32) -> Vec3f {
        match self.city_far_at(v) {
            Some((s, far, light)) if s != [0.0; 4] => {
                // (the towers stand into the low deck in the mirror as they do over it, `into_deck`)
                let (s, light) = self.into_deck(v, s, far, light);
                let once = weather.and_then(|weather| self.city_veil_once(weather, v, far, 0.0, texel));
                let veil = |x: Vec3f| match (weather, once) {
                    (_, Some((k, w))) => x * k + w,
                    (Some(weather), None) => self.city_veil(weather, v, far, x, texel),
                    (None, None) => x,
                };
                // the texel's surface, and its light as the weather shows it on top (none: the texel all surface, + 0 exactly)
                let split = weather.and_then(|weather| self.city_lit(weather, v, 0.0, s, light));
                let (surface, lit) = split.unwrap_or((s, Vec3f::default()));
                let behind = 1.0 - s[3];
                let covered = far.map(|_| {
                    let c = veil(vec3f(surface[0], surface[1], surface[2]));
                    (if behind > 0.0 { c - veil(Vec3f::default()) * behind } else { c }, s[3])
                });
                match (covered, split.is_some()) {
                    (Some((c, a)), _) => own.set(Some((c + lit, a))),
                    (None, true) => own.set(Some((lit, 0.0))),
                    (None, false) => {}
                }
                skyline::over_veiled(surface, seen, &veil) + lit
            }
            _ => seen,
        }
    }

    /// Texel `s` along `d` split into its surface and its light as the weather shows the light (plan hdri-6 R4: the
    /// city's lights shine through rain and fog): the surface (`TexelLight::split`) for `city_veil` to veil, and the
    /// light by `Weather::light_through` over the distance it burns at, the forward-scattered share kept; `m` of it, the
    /// share the strip's water mirrors (`mirrored`), up the mirror. None where the texel has no light, the band no light
    /// plane, or the weather veils nothing (a weather with rain and fog at 0 draws as before, bit for bit).
    fn city_lit(&self, weather: &weather::Weather, d: Vec3f, m: f32, s: [f32; 4], light: Option<skyline::TexelLight>) -> Option<([f32; 4], Vec3f)> {
        let light = light.filter(|_| weather.veils())?;
        let (surface, lit) = light.split(s);
        let (down, up) = (|| weather.light_through(d, light.far), || weather.light_through(vec3f(d.x, -d.y, d.z), light.far));
        let through = if !(m > 0.0) { down() } else if m >= 1.0 { up() } else { let a = down(); a + (up() - a) * m };
        Some((surface, lit * through))
    }

    /// `city_veil` along `d` as its parts (k, s) (`Weather::veil_parts_within_at`), worked out once for a texel whose
    /// surface and coverage it veils both (`skyline::over_veiled`): where the fog has wisps (`Weather::marches`) and the
    /// texel is not what the strip's water mirrors (`m` 0). None elsewhere: `city_veil` itself, as before.
    fn city_veil_once(&self, weather: &weather::Weather, d: Vec3f, far: Option<f32>, m: f32, texel: f32) -> Option<(f32, Vec3f)> {
        (weather.marches() && !(m > 0.0)).then(|| weather.veil_parts_within_at(d, self.weather_sun, self.dome, far.unwrap_or(f32::INFINITY), texel))
    }

    /// The veil the skyline's strip gets along `d` (`base_at`, `over_city`): the rain haze and the fog over the distance
    /// `far` (m) to what the strip shows there (plan hdri-6 R1: the city 1-3 km off stays visible under rain, the far
    /// ranges veiled more; never more than the whole path, `Weather::veil_within`), and not the rain's shafts, which hang
    /// far off behind the city (§5b). A texel without a distance (None: no coverage, the glow; a band without the
    /// plane) is veiled over the whole path, as before. The base behind the strip keeps the whole veil and its shafts
    /// (`over_veiled` lays the strip over the base as the map veils it), and so does the key's cover. The bows in it are
    /// averaged over the bake's texel `texel` (radians), as the sky beside the strip has them (`Weather::veil_within_at`).
    fn city_veil(&self, weather: &weather::Weather, d: Vec3f, far: Option<f32>, x: Vec3f, texel: f32) -> Vec3f {
        // (no distance: the whole path, `veil_without_virga`)
        weather.veil_within_at(d, x, self.weather_sun, self.dome, far.unwrap_or(f32::INFINITY), texel)
    }

    /// [`Self::base_at`] without the skyline.
    fn base_under_skyline(&self, d: Vec3f, without: Option<KeyTerm>, at: Sampling) -> Vec3f {
        match &self.base_image {
            // An image that is the whole base: the sky under it is never seen, so it is not drawn.
            Some(image) if !image.replaces_sky() => image.radiance(d),
            // Sky replacement: the image below its mask, the mode's own base
            // above. The weather's rain haze and fog lie between the eye and
            // the photograph too, so its ground meets the veiled sky without a
            // seam (D6); the bolt stands behind the photograph's line.
            Some(image) => {
                let sky = self.base_layer(d, without, at);
                match &self.weather {
                    // (unveiled, the sky is too: the veil is affine, so veiling the mix later is mixing the veiled two)
                    Some(weather) if !at.unveiled => image.compose_veiled(d, sky, &|photo| weather.veil_at(d, photo, self.weather_sun, self.dome, at.texel)),
                    _ => image.compose(d, sky),
                }
            }
            None => self.base_layer(d, without, at),
        }
    }

    /// The lights drawn over `base` along `d`, in the map's own frame. A light
    /// filled with sky (GoboParams::fill_sky) is a window: it shows the sky
    /// along the same direction ([`Self::window_sky_at`]), sampled as `at`
    /// samples this map. `without_key` leaves the key light out (N3).
    fn lights_over(&self, d: Vec3f, base: Vec3f, without_key: bool, at: Sampling) -> Vec3f {
        let sky = |w: Vec3f| self.window_sky_at(w, base, at);
        self.studio.apply_lights_sky(d, base, &sky, without_key, at.texel)
    }

    /// What the map draws at `d` (map frame, the rotation already taken out)
    /// from everything before studio entry `entry`, times 2^intensity_ev: what
    /// a caster at `entry` stands in front of (its bloom's pre-pass). That is
    /// the base (a base image, the sky with its discs, clouds and weather, or
    /// the backdrop under its gobo shadow) and the lights and casters listed
    /// before it, their bloom included. `at` samples it as a bake of the
    /// pre-pass's width would, without a cloud cache.
    fn content_before(&self, d: Vec3f, entry: usize, at: Sampling) -> Vec3f {
        let base = self.base_at(d, None, at);
        let sky = |w: Vec3f| self.window_sky_at(w, base, at);
        tinted(self.studio.apply_lights_until(d, base, &sky, entry, at.texel) * self.scale, self.white)
    }

    /// The casters' bloom (redesign §5, decision 11). It is built once per map,
    /// after every layer the casters stand in front of, for each caster with
    /// bloom on, in list order, so a caster sees the bloom of the casters
    /// before it. What the map draws behind the caster (`content_before`) and
    /// its own coverage are rastered in its frame for a map `width` wide, the
    /// sun's and the moon's discs sampled on grids of their own (D6), what the
    /// lights before it may reach as finely as those lights ask
    /// (`Studio::bright_boxes`), and the base's fine detail where it has any
    /// (`base_peak`), the rows spread by `run` and the samples held to one
    /// budget for all of them (M5). A caster that
    /// nothing bright stands behind keeps no raster: it stays exactly the flag
    /// it draws as. False when `cancelled` stopped it (or the runner skipped a
    /// row).
    fn build_caster_bloom(&mut self, width: usize, cancelled: &dyn Fn() -> bool, run: caster::RowRunner) -> bool {
        let entries = self.studio.bloom_casters();
        if entries.is_empty() {
            return true;
        }
        // The discs, turned into the map's own frame, as `studio_key` turns them.
        let hot: Vec<(Vec3f, f32)> = self
            .hot_spots()
            .into_iter()
            .map(|spot| (rotate_y(spot.dir, -self.params.rotation_deg), spot.radius))
            .collect();
        let at = Sampling::bake(width, None);
        // M5: the casters share one budget of samples (`caster::BLOOM_CELL_BUDGET`), so many
        // blooming casters cost no more than one may.
        let casters = entries.len();
        let fine_base = self.base_image.is_some() || (self.atmo.is_some() && self.weather.is_some()) || self.has_skyline();
        for entry in entries {
            let built = {
                let env: &Env = self;
                let Some(caster) = env.studio.caster(entry) else { continue };
                let behind = |d: Vec3f| env.content_before(d, entry, at);
                let sharp = |d: Vec3f| env.studio.caster_sharp(entry, d);
                let bright = env.studio.bright_boxes(entry);
                let peak = |d: Vec3f, radius: f32| env.base_peak(d, radius);
                let peak: Option<&(dyn Fn(Vec3f, f32) -> Option<(f32, f32)> + Sync)> = if fine_base { Some(&peak) } else { None };
                caster::CasterBloom::build(caster, width, casters, &hot, &bright, peak, &behind, &sharp, cancelled, run)
            };
            let Some(bloom) = built else { return false };
            if bloom.thins_anything() {
                self.studio.set_caster_bloom(entry, bloom);
            }
        }
        true
    }

    /// What a caster's bloom must look for in the base within `radius`
    /// (radians) of `d` (map frame), detail a look at a raster cell's corners
    /// may miss (fix round 3 of S3's review): the most luminance it may draw
    /// there, times 2^intensity_ev, and the spacing that detail asks for
    /// (radians). A base image's (`BaseImage::peak`, under or beside the sky it
    /// replaces), a storm's bolt (`Weather::fine_step_near`, no bound) and
    /// the skyline's lights there (the band's `BandPeaks`, built with the
    /// band; under a wet ground also those over the mirrored direction, which
    /// the puddles show): a city light is far finer than a cell. None where the base
    /// has no such detail: the sky's discs are sampled apart (`hot_spots`),
    /// and the rest of a generated sky and the backdrop are smooth at a
    /// cell's scale. Through the camera's white (`Env::white`) a bound stays a
    /// bound times the white's largest channel (both peaks are sums of the
    /// channels with positive weights, or the largest of them): 1 when the map
    /// keeps the display's white.
    fn base_peak(&self, d: Vec3f, radius: f32) -> Option<(f32, f32)> {
        let white = self.white.x.max(self.white.y).max(self.white.z);
        let image = self.base_image.as_ref().map(|image| image.peak(d, radius)).map(|(lum, step)| (lum * self.scale * white, step));
        let bolt = self
            .weather
            .as_ref()
            .filter(|_| self.atmo.is_some())
            .and_then(|weather| weather.fine_step_near(d, radius))
            .or_else(|| self.lone_bolts_step_near(d, radius))
            .map(|step| (f32::INFINITY, step));
        let city = match (&self.skyline, &self.city_peaks) {
            (Some((_, turn)), Some(peaks)) => {
                let direct = peaks.near(d, *turn, radius);
                // a wet ground mirrors the city: its lights show below the horizon at the mirrored elevation
                let mirrors = self.weather.as_ref().is_some_and(|w| w.mirrors()) || self.floor.as_ref().is_some_and(|f| f.mirrors());
                let mirrored = (mirrors && d.y < 0.0).then(|| peaks.near(vec3f(d.x, -d.y, d.z), *turn, radius)).flatten();
                [direct, mirrored].into_iter().flatten().reduce(|a, b| (a.0.max(b.0), a.1.min(b.1))).map(|(most, step)| (most * self.scale * white, step))
            }
            _ => None,
        };
        [image, bolt, city].into_iter().flatten().reduce(|a, b| (a.0.max(b.0), a.1.min(b.1)))
    }

    /// The sky a window shows along `d` (map frame) over `base`, the base
    /// there: in Sky mode the base itself; in Studio mode the lightless
    /// Sky-mode copy works it out, and only for the directions such a window
    /// covers. A window shows the sky along its texel's own directions, so the
    /// copy is read with this lookup's texel (a bake's bolt is averaged over
    /// it there too, D7); the cloud march in `at` is the outside's own (a
    /// studio has no clouds of its own: `cloud_cache` takes the outside's).
    fn window_sky_at(&self, d: Vec3f, base: Vec3f, at: Sampling) -> Vec3f {
        match &self.window_sky {
            Some(outside) => outside.radiance_with(d, None, at),
            None => base,
        }
    }

    /// The spacing the key's integral over a window filled with sky must
    /// sample the sky it lets in at within `radius` (radians) of `d` (map
    /// frame), where that sky draws a line thinner than the integral's own
    /// samples: a storm's bolt (`Weather::fine_step_near`). None where it is
    /// smooth at their spacing. The sky behind a studio is the lightless copy's.
    fn window_sky_step_near(&self, d: Vec3f, radius: f32) -> Option<f32> {
        match &self.window_sky {
            Some(outside) => outside.window_sky_step_near(d, radius),
            None => self.weather.as_ref().and_then(|weather| weather.fine_step_near(d, radius)).or_else(|| self.lone_bolts_step_near(d, radius)),
        }
    }

    /// `Weather::fine_step_near` for the lightning layers' bolts on a map without weather (and their mirror in the
    /// floor's water).
    fn lone_bolts_step_near(&self, d: Vec3f, radius: f32) -> Option<f32> {
        let bolts = self.lone_bolts.as_ref().filter(|_| self.atmo.is_some())?;
        bolts.fine_step_near(d, radius, self.floor.as_ref().is_some_and(|f| f.mirrors()))
    }

    /// The lightning layers' bolts along `d` on a map without weather (none with one: the weather draws them).
    fn lone_bolts_light(&self, d: Vec3f, texel: f32) -> Vec3f {
        self.lone_bolts.as_ref().map_or(Vec3f::default(), |bolts| bolts.light(d, texel))
    }

    /// The mode's own base layer under the lights, in the map's own frame: the sky
    /// (the dry sky, its ground lit by this map's own sky, then the weather over it)
    /// or the studio backdrop, under any gobo shadow cast onto it. `without` leaves
    /// the key's disc out (plan 2's N3); `at` is what the bake hands its lookups (its
    /// cloud march, its texels).
    fn base_layer(&self, d: Vec3f, without: Option<KeyTerm>, at: Sampling) -> Vec3f {
        match &self.atmo {
            Some(atmo) => match &self.weather {
                // Below the horizon the ground lit by this map's own sky (D7): a
                // deck the Clouds or the volume close lights it with no weather too.
                None => {
                    let here = self.floor_at(d, at);
                    // (the lightning layers' bolts in the sky: their foot stands just over the horizon, the ground
                    // in front of it)
                    let c = weather::relit_ground(d, self.under_clouds(d, self.sky_layers_on(d, atmo, without, at, here.as_ref()), atmo, at, here.as_ref(), self.ground_gain), self.ground_gain)
                        + self.lone_bolts_light(d, at.texel);
                    match here {
                        // the floor's lake mirrors the sky as a puddle does, through no veil
                        Some(here) if here.water() > 0.0 || here.ice() > 0.0 => {
                            // and the skyline standing over it, unveiled (plan hdri-8 T7: the city in the lake, the sea's
                            // mirror run on under the strip), and the bolts
                            let seen = |v: Vec3f, discs: bool| {
                                let sky = self.sky_layers(v, atmo, if discs { None } else { Some(KeyTerm::Discs) }, at) + self.lone_bolts_light(v, at.texel);
                                self.over_city(v, sky, None, &Cell::new(None), at.texel)
                            };
                            self.floor_waters(d, c, c, &here, at, &seen)
                        }
                        _ => c,
                    }
                }
                Some(weather) => {
                    let here = self.floor_at(d, at);
                    let dry_d = self.under_clouds(d, self.sky_layers_on(d, atmo, without, at, here.as_ref()), atmo, at, here.as_ref(), self.ground_gain);
                    // Below the horizon: the ground lit by this map's own sky (D7),
                    // and the wet ground's mirror of the sky above it.
                    // The mirror shows the sky as the weather shows it: through the
                    // rain and fog, the bolt included (D7). It reflects the whole sky,
                    // the key's disc included, also in the map without its key: the
                    // reflection is light from below, which the engine's directional
                    // light does not carry (plan 2's N3 takes out exactly what the key
                    // carries, no more).
                    // The strip's own light in the mirror and its coverage, where it has a distance (`over_city`).
                    let city = Cell::new(None);
                    let seen_with = |v: Vec3f, discs: bool| {
                        let sky = weather.veil_at(v, self.sky_layers(v, atmo, if discs { None } else { Some(KeyTerm::Discs) }, at), self.weather_sun, self.dome, at.texel)
                            + weather.lightning(v, at.texel);
                        // The skyline stands over the sky it mirrors: a puddle shows the city where it stands above the
                        // horizon, veiled as the map veils it there (plan hdri-6 §5).
                        self.over_city(v, sky, Some(weather), &city, at.texel)
                    };
                    let seen = |v: Vec3f| seen_with(v, true);
                    let puddles = if at.damp_ground {
                        weather::Puddles::Dry
                    } else if at.even_ground {
                        weather::Puddles::Even
                    } else if at.water_ground {
                        weather::Puddles::Full
                    } else {
                        weather::Puddles::Field
                    };
                    // The floor's lake (plan hdri-8): its water or ice over the wet ground there, mirroring the sky as
                    // the weather shows it (the puddles' mirror), its bed lit as the dry ground is. Where it covers
                    // the whole texel the wet ground under it is not worked out (its mirror is a second sky lookup).
                    let wets = here.filter(|here| here.water() > 0.0 || here.ice() > 0.0);
                    let covered = wets.is_some_and(|here| here.water() >= 1.0 || here.ice() >= 1.0);
                    // Over a floor the puddles lie by its kind, in its own hollows (plan hdri-8 T2).
                    let cover = here.as_ref().map(|here| self.floor_puddles(weather, d, here, puddles));
                    // (the puddles' share as the floor lays them, else as the field or the strip's lookups read it)
                    let cover = cover.unwrap_or_else(|| weather.puddle_cover(d, puddles));
                    // Under rain the puddles mirror through the rain's slopes (the weather lane): its young rings by
                    // the feet, a sheen beyond (`rain_puddle`); their share as the field or the floor lays them.
                    let rained = match weather.rain_water() {
                        Some(rain) if weather.rains_on_puddles() && !covered => Some(rain),
                        _ => None,
                    };
                    // Between the puddles the damp ground's film mirrors the sky through its rough facets, a blurred
                    // sheen (`damp_sheen`); only their standing water mirrors it sharply.
                    let sheen = || self.damp_sheen(d, at);
                    let c = if covered {
                        Vec3f::default()
                    } else if let Some(rain) = rained {
                        let eye = self.floor.as_ref().map_or(weather::EYE_M, |floor| floor.eye_m());
                        // (the strip's even lookups read the rain's mean slopes, not the rings where they land)
                        let rings = puddles != weather::Puddles::Even;
                        weather.ground_sheened(d, dry_d, self.ground_gain, &seen, cover, Some(&|bed| self.rain_puddle(rain, d, bed, eye, rings, at)), &sheen)
                    } else if let Some(floor) = self.floor.as_ref().filter(|floor| floor.has_runway_lights() && cover > 0.0) {
                        // a runway's lights mirrored in the puddles' still water, sharp (their own light's Fresnel
                        // left to the water's, which the puddle's mirror takes), and the panels and the hill round it
                        // over the sky they mirror
                        let kept = self.far_light_kept(vec3f(d.x, -d.y, d.z));
                        let panels = floor.runway_panels_mirrored(d, at.texel, &self.runway_fitting(), &kept);
                        let lit = |v: Vec3f| seen(v) * (1.0 - panels.cover) + panels.colour + panels.light + floor.runway_mirrored(d, 0.0, at.texel, 1.0, &kept);
                        weather.ground_sheened(d, dry_d, self.ground_gain, &lit, cover, None, &sheen)
                    } else {
                        weather.ground_sheened(d, dry_d, self.ground_gain, &seen, cover, None, &sheen)
                    };
                    let c = match &wets {
                        Some(here) => self.floor_waters(d, c, weather::relit_ground(d, dry_d, self.ground_gain), here, at, &seen_with),
                        None => c,
                    };
                    // The base behind the veil, for the skyline's strip, which the map veils once (`base_at`).
                    if at.unveiled {
                        return c;
                    }
                    // Rain haze, its virga and fog between the eye and all of it, lit
                    // by the dome above them; then the bolt and its flash, which stand
                    // inside the rain.
                    let veiled = match city.get().filter(|_| weather.veils()) {
                        // (a weather that veils nothing passes `c` itself, bit for bit)
                        None => weather.veil_at(d, c, self.weather_sun, self.dome, at.texel),
                        // The mirror shows the strip, veiled over its distance (plan hdri-6 R1: the light runs city ->
                        // puddle -> eye, about the city's distance, and is veiled once). The share of the view the mirror
                        // takes there (`mirror_share_sheened`, k, of it the strip's coverage a) runs to the strip, not along the
                        // floor: its light `own` is not veiled again, and the floor's in-scatter is left off that share.
                        // The rest of the texel (the puddle's bottom, the damp ground, the sky beside the strip's
                        // coverage) keeps the floor's veil. Where the floor's veil is thin this is the old sum.
                        Some((own, a)) => {
                            let k = weather.mirror_share_sheened(d, cover, rained.is_some());
                            let k = match &wets {
                                Some(here) => k * (1.0 - here.water() - here.ice()) + floor_mirror_share(d, here.far.normal, self.mirror_kept(d, &here.far), here.water(), here.ice()),
                                None => k,
                            };
                            weather.veil_at(d, c - own * k, self.weather_sun, self.dome, at.texel) + own * k
                                - weather.veil_at(d, Vec3f::default(), self.weather_sun, self.dome, at.texel) * (a * k)
                        }
                    };
                    veiled + weather.lightning(d, at.texel)
                }
            },
            None => {
                // The cathedral round the camera, seen from its eye.
                if let Some(cathedral) = self.studio.cathedral_radiance(d, at.texel) {
                    return cathedral;
                }
                // An office round the camera, seen from its eye (office/app.rs).
                if let Some(office) = self.studio.office_radiance(d, at.texel) {
                    return office;
                }
                // The key's light on the room stays without the key (N3, `Studio::room`).
                // Through an open wall the room shows the sky a window filled with sky shows.
                // (a hybrid whose outside's fog the eye stands in, `Weather::veils_near`: the room's surfaces are seen
                // through it over their own distance, as the outside's sky and city are over theirs; the outside draws
                // at its own scale, 1: intensity 0)
                let outside = self.window_sky.as_deref().and_then(|outside| outside.weather.as_ref().filter(|w| w.veils_near()).map(|w| (outside, w)));
                let veil = |w: Vec3f, t: f32| match outside {
                    Some((outside, weather)) => weather.veil_parts_within_at(w, outside.weather_sun, outside.dome, t, at.texel),
                    None => (1.0, Vec3f::default()),
                };
                let veil: Option<&room::Veil<'_>> = if outside.is_some() { Some(&veil) } else { None };
                if let Some(room) = self.studio.room_radiance(d, at.texel, &|w| self.window_sky_at(w, Vec3f::default(), at), veil) {
                    return room;
                }
                let backdrop = self.studio.backdrop(d);
                // A gobo cast from its light darkens the floor and the walls under it.
                match &self.backdrop_gobo {
                    Some(cast) => backdrop * cast.shade(d),
                    None => backdrop,
                }
            }
        }
    }

    /// The dry sky: atmosphere + disc + stars + moon + glow + night ground, then the
    /// clouds over it (the discs under the unfaded cover), then the marched volume.
    /// Under weather the clouds keep only the light the kind's deck passes, and the
    /// night ground and the volume's bases have the weathered ground colour.
    /// `without` leaves the key's disc out (plan 2's N3: no sun disc under
    /// `KeyTerm::Sun`, the moon's key share off under `KeyTerm::Moon`).
    /// `at` is what the lookup samples with: `points` is `!at.bare` (no discs,
    /// no stars: a mean over a few hundred directions cannot sample them,
    /// `dome_light`), the cloud march is `at.cache`, and the night's layers
    /// band-limit to `at.texel` (plan hdri-7 D10).
    fn sky_layers(&self, d: Vec3f, atmo: &atmosphere::Atmosphere, without: Option<KeyTerm>, at: Sampling) -> Vec3f {
        self.sky_layers_on(d, atmo, without, at, self.floor_at(d, at).as_ref())
    }

    /// The floor's ground along `d` (plan hdri-8): the day's radiance before the haze blend, how much of that blend
    /// it keeps, and the night's radiance. The far model is lit as the flat ground was (by the night's irradiance on
    /// level ground, `NightSky::ground_irradiance`); the planes, where they reach, by the key's
    /// term and the sky's light on their tilted faces (`floor::FloorLighting`), their albedo under the distant map's
    /// shade, blended in by their share. By night both run on to the horizon through the night air
    /// (`floor::FloorModel::night_keep`), where they meet the night's glow (`NightSky::glow_at_horizon`): the glow's
    /// own fade into a flat ground would turn a lit road black a few degrees down, so under a floor `sky_layers_on`
    /// leaves the glow below the horizon to this.
    fn floor_ground(&self, d: Vec3f, atmo: &atmosphere::Atmosphere, here: &floor::FloorHere, at: Sampling) -> (Vec3f, f32, Vec3f) {
        let kind = self.floor.as_ref().map_or(FloorKind::Grass, |floor| floor.kind());
        let far = &here.far;
        let keep = here.keep(kind);
        // A runway's edge lights' pools and a stadium's floodlights on the grass (by the texel's tilt:
        // `stadium::Stadium::ground_irradiance`).
        let street = |n: Vec3f| match &self.floor {
            Some(floor) if floor.runway_lights_lit() > 0.0 && d.y < 0.0 => floor.runway_pools(d, n, at.texel),
            _ => Vec3f::default(),
        };
        let floods = |n: Vec3f| match (&self.stadium, &self.floor) {
            (Some(stadium), Some(floor)) if d.y < 0.0 => {
                let p = d * (floor.eye_m() / -d.y);
                Some(stadium.ground_irradiance(p.x, p.z) * n.y.max(0.0))
            }
            _ => None,
        };
        let lamps = |n: Vec3f| match floods(n) {
            Some(e) => street(n) + e,
            None => street(n),
        };
        let up = vec3f(0.0, 1.0, 0.0);
        // (under a roof over a stadium's bowl, the share of the open sky's light its skylights pass to the ground here,
        // spread by their milky glass: no sun falls on it, `stadium::Stadium::daylight_under`)
        let under = match (&self.stadium, &self.floor) {
            (Some(stadium), Some(floor)) if d.y < 0.0 => {
                let p = d * (floor.eye_m() / -d.y);
                stadium.daylight_under(p.x, p.z)
            }
            _ => None,
        };
        // the night: a ground whose albedo times irradiance is `lit`, seen through the night air
        let night_over = |lit: Vec3f| -> Vec3f {
            let (Some(night), Some(floor)) = (&self.night, &self.floor) else { return Vec3f::default() };
            if !(d.y < 0.0) {
                return Vec3f::default();
            }
            let keep = floor.night_keep(d);
            lit * (keep / std::f32::consts::PI) + night.glow_at_horizon(d) * (1.0 - keep)
        };
        let night_irradiance = self.night.as_ref().map_or(Vec3f::default(), |night| night.ground_irradiance());
        // (and the open sea round a yacht lit from under its hull by its own lamps, where the eye sees it:
        // `floor::FloorModel::hull_glow`)
        let glow = match under {
            None => self.floor.as_ref().and_then(|floor| floor.hull_glow(d, far.water, far.glint).map(|glow| glow * floor.night_keep(d))),
            Some(_) => None,
        };
        let with_glow = |(day, keep, night): (Vec3f, f32, Vec3f)| match glow {
            Some(glow) => (day, keep, night + glow),
            None => (day, keep, night),
        };
        let far_ground = || match under {
            Some(k) => (atmo.ground_radiance(far.albedo) * k, night_over(far.albedo * (night_irradiance * k + lamps(up)))),
            None => (atmo.ground_radiance(far.albedo), night_over(far.albedo * (night_irradiance + lamps(up)))),
        };
        let carry = |c: Vec3f| match under {
            Some(k) => c * k,
            None => c,
        };
        // (and a runway's lights mirrored by its dry paint at the grazing look, the night air on their way in it; the
        // even looks and a bare lookup leave it out, as the damp sheen leaves out the runway's streaks there; under
        // a wet film the film mirrors them (`damp_sheen`), not the paint)
        let sheen = || match &self.floor {
            Some(floor) if floor.runway_lights_lit() > 0.0 && d.y < 0.0 && !at.bare && !at.even_ground => {
                let wet = self.weather.as_ref().map_or(0.0, |weather| weather.effects().wet_ground);
                if wet < 1.0 { floor.runway_sheen(d, at.texel, &self.far_light_kept(vec3f(d.x, -d.y, d.z))) * (1.0 - wet) } else { Vec3f::default() }
            }
            _ => Vec3f::default(),
        };
        let Some((t, w)) = &here.near else {
            let (day, night) = far_ground();
            return with_glow((day + carry(self.floor_carry(d, at, far)), keep, night + sheen()));
        };
        let lit = &self.floor_lit;
        // (planes whose hollow lane is the sky's share, a Mountain drawn as baked ranges: their albedo the ground's own,
        // the key's light all in their key term, the sky's taken by that share; the far model's ground only where
        // they hand over at their top)
        if self.floor_planes.as_ref().is_some_and(|planes| planes.sky_share()) {
            let near_day = vec(t.albedo) * lit.day_shared(t.normal, t.key, t.hollow) * (1.0 / std::f32::consts::PI);
            let near_night = night_over(vec(t.albedo) * lit.night(t.normal, t.key));
            let (day, night) = far_ground();
            return with_glow((day.mix(near_day, *w), keep, night.mix(near_night, *w)));
        }
        let albedo = far.near_albedo(vec(t.albedo));
        // (and the light the ground round a tilted face bounces onto it: the far model's ground there, its water none)
        let (bounce_day, bounce_night) = lit.bounce(t.normal, far.albedo * (1.0 - far.water));
        let near_day = match under {
            // (the sky's light by the texel's tilt and the sun's as on level ground, both through the roof's glazing)
            Some(k) => albedo * (lit.day(t.normal, lit.sun_level) + bounce_day) * k * (1.0 / std::f32::consts::PI),
            None => albedo * (lit.day(t.normal, t.key) + bounce_day) * (1.0 / std::f32::consts::PI),
        };
        let (lit_night, bounce_night) = match under {
            Some(k) => (lit.night(t.normal, 0.0) * k, bounce_night * k),
            None => (lit.night(t.normal, t.key), bounce_night),
        };
        // (a stadium's floods on the planes' drawn sward: its blades take the sward's own shade, which the far model's
        // turf has in its albedo and the planes' key term carries for the key, `stadium::PLANES_FLOOD_SHADE`; the paint
        // and the wear the far model lays over them take the floods whole)
        let n = vec(t.normal);
        let near_night = match floods(n) {
            Some(e) => night_over(albedo * (lit_night + bounce_night + street(n)) + (albedo - far.near_blades(vec(t.albedo)) * (1.0 - stadium::PLANES_FLOOD_SHADE)) * e),
            None => night_over(albedo * (lit_night + bounce_night + street(n))),
        };
        if *w >= 1.0 {
            with_glow((near_day + carry(self.floor_carry(d, at, far)), keep, near_night + sheen()))
        } else {
            let (day, night) = far_ground();
            with_glow((day.mix(near_day, *w) + carry(self.floor_carry(d, at, far)), keep, night.mix(near_night, *w) + sheen()))
        }
    }

    /// What the far ground along `d` gains where the planes hand over to it (`floor::FloorMatch`): the far ground's
    /// day light times the gain less 1, by the share the far model holds there (none within R, all from 2R; the planes'
    /// texels between are the GPU's own blend of both). Nothing without planes or for a bare lookup.
    fn floor_carry(&self, d: Vec3f, at: Sampling, far: &floor::FloorFar) -> Vec3f {
        let (Some(fm), Some(atmo), Some(floor)) = (&self.floor_match, &self.atmo, &self.floor) else { return Vec3f::default() };
        if at.bare {
            return Vec3f::default();
        }
        let s = (-d.y).min(1.0);
        if !(s > 0.0) {
            return Vec3f::default();
        }
        let h = (d.x * d.x + d.z * d.z).sqrt();
        let r = h * floor.eye_m() / s;
        // the kind's own texture at the ground point, at the lookup's footprint along the look; the speckle carries the
        // rest of the contrast measured at the hand-over
        let foot = if at.texel > 0.0 { floor.eye_m() * at.texel / (s * s).max(1.0e-30) } else { 0.0 };
        let (x, z) = (d.x * floor.eye_m() / s, d.z * floor.eye_m() / s);
        let (tex, sd) = floor.fine_texture(x, z, foot);
        let c = fm.contrast_at(d);
        let residual = if c > 0.0 { ((c * c - sd * sd).max(0.0)).sqrt() / c } else { 0.0 };
        // (a runway's apron at night is paved but not the asphalt measured: it keeps its own albedo, gain 1)
        let (road, apron) = floor.road_shares(d, at.texel);
        let (gain, share) = fm.at(d, r, at.texel, residual, if apron > 0.0 { road / (1.0 - apron).max(1.0e-6) } else { road });
        if !(share > 0.0) {
            return Vec3f::default();
        }
        let gain = if apron > 0.0 { gain * (1.0 - apron) + Vec3f::all(apron) } else { gain };
        atmo.ground_radiance(far.albedo) * (gain * tex - Vec3f::all(1.0)) * share
    }

    /// The ground side along `d` (`c`, before `relit_ground`) under a cloud stack with a modern entry (design §12.14
    /// item 2): the clear ground side's haze takes the stack's light just above the horizon along `d`'s azimuth
    /// (`horizon_ratio` over the clear sky's luminance there), so it is continuous with the sky there, under a closed
    /// deck as under a gap, and its ground the light under the clouds (`ground_gain`), as `relit_ground` blends
    /// (`weather::haze_relit`). From a viewer height, under any cover (a classic stack, the older deck, the volume and
    /// the weather's deck too), the clear ground side is the air's light in front of the ground and the ground's light
    /// through it at every depression, and each of those parts takes its own light (`weather::aerial_relit`, by
    /// `air_relight`): the air's sunlit part the sun's cover, its diffuse part the light round it, the ground the gain.
    /// Without a viewer height classic stacks and maps without a stack keep it as it was, bit for bit. From a height a
    /// sky nothing covers is left as it is, bit for bit, unless a modern stack is drawn: its band still takes the
    /// stack's horizon light (`measure_air_relight` gives it factors of 1), and past the band it is `c` to within
    /// rounding. `gain` is the light on what stands behind the air under the clouds: the ground's `ground_gain`; a thing
    /// lit by the clouds' own light already (`air_seen`) takes 1.
    fn under_clouds(&self, d: Vec3f, c: Vec3f, atmo: &atmosphere::Atmosphere, at: Sampling, here: Option<&floor::FloorHere>, gain: Vec3f) -> Vec3f {
        self.ground_side_relit(d, c, atmo, at, here.map(|here| here.dist()), &|| self.night_ground_side(d, atmo, at, here), gain)
    }

    /// [`Self::under_clouds`] with the ground `dist` metres off along `d` (None: the planet's, where the ray meets it)
    /// and the night's part of the ground side `night` (which passes through unrelit), so a thing standing on the floor
    /// can take the ground side's relighting for its own air (`thing_air`, with no night part); `gain` as for
    /// `under_clouds`.
    fn ground_side_relit(&self, d: Vec3f, c: Vec3f, atmo: &atmosphere::Atmosphere, at: Sampling, dist: Option<f32>, night: &dyn Fn() -> Vec3f, gain: Vec3f) -> Vec3f {
        if !(d.y < 0.0) {
            return c;
        }
        // The modern stack's horizon light, which the ground side's band takes at level.
        let modern = self.cloud_stack.as_ref().filter(|stack| !stack.all_classic());
        match &self.air_relight {
            // From a viewer height, under any cover (`weather::aerial_relit`). (A ground stands behind the air under the
            // drawn horizon: a floor's anywhere below level, the planet's under the grazing ray; the air is in front of
            // the ground `c` shows, a floor's at its texel's distance as `sky_layers_on` sees it, else the planet's.)
            Some(relight) => {
                let grounded = d.y < -atmo.horizon_dip().sin() * d.length();
                let air = || atmo.air_light(d, dist).unwrap_or_default();
                let horizon = modern.map(|stack| {
                    move || weather::AirFrame {
                        ring: self.horizon_ratio(d, stack, atmo, at),
                        haze: atmo.sky(vec3f(d.x, 0.0, d.z)),
                        night: night(),
                    }
                });
                weather::aerial_relit(d, c, gain, relight, grounded, &air, horizon.as_ref().map(|f| f as &dyn Fn() -> weather::AirFrame))
            }
            // (without a viewer height: from one a modern stack always has a relight)
            None => match modern {
                Some(stack) => weather::haze_relit(d, c, gain, &|| weather::HazeFrame {
                    ring: self.horizon_ratio(d, stack, atmo, at),
                    haze: atmo.sky(vec3f(d.x, 0.0, d.z)),
                    ground: atmo.sky(vec3f(0.0, -1.0, 0.0)),
                    clear: atmo.sky(d),
                    night: night(),
                }),
                None => c,
            },
        }
    }

    /// The night's part of the ground side along `d` (below the horizon), as `sky_layers_on` adds it: the floor's
    /// night ground (`floor_ground`, the night sky's light through the night air) or, without a floor,
    /// the night sky's ground and its glow's fade into it. Nothing above the horizon or without a night sky. What a
    /// cloud stack's relighting of the ground side leaves alone (`weather::haze_relit`).
    fn night_ground_side(&self, d: Vec3f, atmo: &atmosphere::Atmosphere, at: Sampling, here: Option<&floor::FloorHere>) -> Vec3f {
        let Some(night) = &self.night else { return Vec3f::default() };
        if !(d.y < 0.0) {
            return Vec3f::default();
        }
        match here {
            Some(here) => self.floor_ground(d, atmo, here, at).2,
            None => {
                let g = self.weather.as_ref().map_or(self.params.sky.atmosphere.ground_color, |weather| weather.ground_color());
                night.glow(d) + night.ground(d, vec3f(g[0], g[1], g[2]))
            }
        }
    }

    /// The ground side's horizon ring of a bake that reads `at`: HORIZON_RING ratios (`horizon_sample`), or None where
    /// the ground side takes none (no modern cloud stack, no atmosphere). Once a bake: HORIZON_RING lookups of the
    /// stack just above the horizon.
    fn horizon_ring(&self, at: Sampling) -> Option<Vec<Vec3f>> {
        // (a studio's lookups of its outside read the outside's ring, its sky being the outside's)
        if self.cloud_stack.is_none() {
            if let Some(outside) = &self.window_sky {
                return outside.horizon_ring(at);
            }
        }
        let (Some(stack), Some(atmo)) = (&self.cloud_stack, &self.atmo) else {
            return None;
        };
        if stack.all_classic() {
            return None;
        }
        Some((0..HORIZON_RING).map(|k| self.horizon_sample(k, stack, atmo, at)).collect())
    }

    /// The ring's azimuth `k`: the stack's light HORIZON_SIN above the horizon over the clear sky's luminance there, each
    /// channel held to 0..HORIZON_RATIO_MOST (the clear sky's own colour where it is dark). The map's own frame.
    fn horizon_sample(&self, k: usize, stack: &cloud_stack::CloudStack, atmo: &atmosphere::Atmosphere, at: Sampling) -> Vec3f {
        let a = ((k as f32 + 0.5) / HORIZON_RING as f32 - 0.5) * std::f32::consts::TAU;
        let r = (1.0 - HORIZON_SIN * HORIZON_SIN).sqrt();
        let d = vec3f(a.cos() * r, HORIZON_SIN, a.sin() * r);
        let clear = atmo.sky(d) + self.night.as_ref().map_or(Vec3f::default(), |night| night.glow(d));
        let lit = stack.composite_at(d, clear, Vec3f::default(), &cloud_stack::StackLook { held: self.held_clouds, cache: at.cache, gpu: at.gpu }, at.texel);
        let lum = crate::sky::luminance(clear);
        let ratio = |l: f32, c: f32| if lum > HORIZON_CLEAR_LEAST && l.is_finite() { (l / lum).clamp(0.0, HORIZON_RATIO_MOST) } else { c / lum.max(HORIZON_CLEAR_LEAST) };
        vec3f(ratio(lit.x, clear.x), ratio(lit.y, clear.y), ratio(lit.z, clear.z))
    }

    /// The ground side's horizon ratio along `d`'s azimuth: the two ring azimuths round it, blended linearly; from `at`'s
    /// ring where its bake made one, else worked out here the same way, so a lookup and a bake agree bit for bit.
    fn horizon_ratio(&self, d: Vec3f, stack: &cloud_stack::CloudStack, atmo: &atmosphere::Atmosphere, at: Sampling) -> Vec3f {
        let n = HORIZON_RING;
        let u = (d.z.atan2(d.x) / std::f32::consts::TAU + 0.5) * n as f32 - 0.5;
        let u = if u.is_finite() { u } else { 0.0 };
        let f = u.floor();
        let t = u - f;
        let k0 = (f as i64).rem_euclid(n as i64) as usize;
        let k1 = (k0 + 1) % n;
        let sample = |k: usize| at.horizon.and_then(|ring| ring.get(k).copied()).unwrap_or_else(|| self.horizon_sample(k, stack, atmo, at));
        let (a, b) = (sample(k0), sample(k1));
        a + (b - a) * t
    }

    /// [`Self::sky_layers_behind`] with the floor's ground standing over the horizon in front where its planes rise over
    /// it (the Moon's hills, `hills_at`): the sky behind by what of the lookup they leave, their light over it. Every
    /// other floor's planes stop under the horizon: the sky as before, bit for bit.
    fn sky_layers_on(&self, d: Vec3f, atmo: &atmosphere::Atmosphere, without: Option<KeyTerm>, at: Sampling, here: Option<&floor::FloorHere>) -> Vec3f {
        // (planes with a sky's share, a Mountain drawn as baked ranges: their ground over and under the horizon alike,
        // the sky behind where a texel's looks passed over every range)
        if let Some((ground, cover)) = self.ranges_at(d, atmo, at) {
            return if cover >= 1.0 { ground } else { self.sky_layers_behind(self.ranges_behind(d, at), atmo, without, at, None) * (1.0 - cover) + ground };
        }
        let behind = self.ranges_behind(d, at);
        if behind != d {
            return self.sky_layers_behind(behind, atmo, without, at, None);
        }
        let c = self.sky_layers_behind(d, atmo, without, at, here);
        match self.hills_at(d, atmo, at) {
            Some((ground, cover)) => c * (1.0 - cover) + ground,
            None => c,
        }
    }

    /// Where the sky behind the baked ranges' planes (`FloorPlanes::sky_share`) is read along `d`: under level, where a
    /// texel's looks passed over every range, the sky at level along `d`'s azimuth, as their proof draws it (render21
    /// sky3, the look's rise held at 0; past the grids its planes carry their own far ground). `d` itself for any other
    /// floor, over level, outside the planes or for a bare lookup.
    fn ranges_behind(&self, d: Vec3f, at: Sampling) -> Vec3f {
        let ranges = self.floor_planes.as_ref().is_some_and(|planes| planes.sky_share() && planes.sample(d).is_some());
        if !ranges || at.bare || !(d.y < 0.0) {
            return d;
        }
        let horizontal = (d.x * d.x + d.z * d.z).sqrt();
        if !(horizontal > 0.0) {
            return d;
        }
        vec3f(d.x / horizontal, 0.0, d.z / horizontal)
    }

    /// The floor's ground over the horizon along `d`, where its planes rise over it (a kind whose relief stands over
    /// its own horizon: the Moon's hills): its light, premultiplied by the share of the lookup it covers (the texel's
    /// samples that met the ground, `pack.rs`, by the planes' share there), lit as the planes' texels under the horizon
    /// are (the key by their term, the sky on their tilted faces, the light the level ground round them bounces onto
    /// them; no air between: an airless world's hills), and that share. None at or under the horizon (`floor_at` has the
    /// ground there), without such planes or for a bare lookup.
    ///
    /// Planes whose hollow lane is the sky's share (`FloorPlanes::sky_share`) take `ranges_at`.
    fn hills_at(&self, d: Vec3f, atmo: &atmosphere::Atmosphere, at: Sampling) -> Option<(Vec3f, f32)> {
        if !(d.y >= 0.0) || at.bare {
            return None;
        }
        let planes = self.floor_planes.as_ref().filter(|planes| planes.top_deg() > 0.0)?;
        let floor = self.floor.as_ref()?;
        let (t, share) = planes.sample(d)?;
        let cover = (t.sparkle * share).clamp(0.0, 1.0);
        if !(cover > 0.0) {
            return None;
        }
        let lit = &self.floor_lit;
        if planes.sky_share() {
            return self.ranges_at(d, atmo, at);
        }
        let (bounce, _) = lit.bounce(t.normal, vec(floor.mean_albedo(0.0)));
        Some((vec(t.albedo) * share * (lit.day(t.normal, t.key) + bounce) * (1.0 / std::f32::consts::PI), cover))
    }

    /// The ground of planes whose hollow lane is the sky's share (`FloorPlanes::sky_share`: a Mountain drawn as baked
    /// ranges, whose peaks stand over the eye's horizon) along `d`, over and under the horizon: lit as
    /// `FloorLighting::day_shared` lights a texel, seen through the air over its own distance
    /// (`Atmosphere::ground_over_at`), premultiplied by the share of the lookup it covers (the texel's samples that met
    /// the ground, by the planes' share there), and that share. None without such planes, above their top or for a
    /// bare lookup. (By day: the night's light is not in it.)
    fn ranges_at(&self, d: Vec3f, atmo: &atmosphere::Atmosphere, at: Sampling) -> Option<(Vec3f, f32)> {
        let planes = self.floor_planes.as_ref().filter(|planes| planes.sky_share())?;
        if at.bare {
            return None;
        }
        let (t, share) = planes.sample(d)?;
        let cover = (t.sparkle * share).clamp(0.0, 1.0);
        if !(cover > 0.0) {
            return None;
        }
        // (the albedo is the mean over all of the texel's samples, the sky's 0: over the share that met the ground it
        // is the ground's own)
        let albedo = vec(t.albedo) * (1.0 / t.sparkle.max(1.0e-4));
        let lit = &self.floor_lit;
        let mut ground = albedo * lit.day_shared(t.normal, t.key, t.hollow) * (1.0 / std::f32::consts::PI);
        if t.water > 0.0 && d.y < 0.0 {
            ground = ground.mix(self.ranges_water(planes, d, &t, albedo, atmo), t.water.min(1.0));
        }
        Some((atmo.ground_over_at(d, ground, t.dist) * cover, cover))
    }

    /// The water of the baked ranges seen along `d` (render21's water, round 3 stage 2), on the planes' texel `t` of
    /// ground albedo `albedo`: the mirrored look by water's Fresnel, the body lit by the sky and the sun, and the sun's
    /// glitter (Cox-Munk). The planes carry what the proof tells the water by (`kinds::ranges`, P2): in the ice lane
    /// its class and milkiness (0 a deep lake; 0.5 + 0.5 x the milk a river or a lake under 2 m: shallow at the
    /// river's depth, its body the milky river's over its bed, its mirror RANGES_RIVER_MIRROR of the lake's, its glint
    /// wider), in the roughness lane the distance at which the mirrored look met the ranges (0: the sky). A mirror that
    /// met them shows the planes' ground there as lit, through the air over that distance; one that did not, the sky
    /// along it. Both lanes are read at the nearest texel (codes, not values to blend).
    fn ranges_water(&self, planes: &floor::FloorPlanes, d: Vec3f, t: &floor::FloorTexel, albedo: Vec3f, atmo: &atmosphere::Atmosphere) -> Vec3f {
        let lit = &self.floor_lit;
        let code = {
            let el = d.y.clamp(-1.0, 1.0).asin().to_degrees();
            let row = 360.0 / planes.width() as f32;
            let y = ((planes.top_deg() - el) / row - 0.5).round().max(0.0) as usize;
            let u = 0.5 + d.x.atan2(-d.z) * (1.0 / std::f32::consts::TAU);
            let x = ((u * planes.width() as f32 - 0.5).round() as i64).rem_euclid(planes.width() as i64) as usize;
            planes.texel(x, y)
        };
        let river = (2.0 * code.ice).min(1.0);
        let milk = (2.0 * code.ice - 1.0).max(0.0);
        let vdn = (-d.y).clamp(0.0, 1.0);
        let fresnel = 0.02 + 0.98 * (1.0 - vdn).powi(5);
        let m = vec3f(d.x, vdn.max(0.004), d.z).normalize();
        let mirrored = if code.roughness > 0.5 / 255.0 {
            // (the code's inverse: 4 m at 1 / 255 to 60 km at 1, logarithmic; where the mirrored look met the ranges,
            // seen from the eye)
            let tm = 4.0 * ((code.roughness * 255.0 - 1.0) / 254.0 * RANGES_MIRROR_LOG_SPAN).exp();
            let at = (d * t.dist + m * tm).normalize();
            match planes.sample(at) {
                Some((h, _)) if h.sparkle > 0.0 => {
                    let ground = vec(h.albedo) * (1.0 / h.sparkle.max(1.0e-4)) * lit.day_shared(h.normal, h.key, h.hollow) * (1.0 / std::f32::consts::PI);
                    atmo.ground_over_at(m, ground, tm)
                }
                _ => atmo.sky(m),
            }
        } else {
            atmo.sky(m)
        };
        let s = atmo.disc_dir();
        let vis = if s.y > 0.0 { (t.key / s.y).clamp(0.0, 1.0) } else { 0.0 };
        let light = (lit.sky * 0.5 + lit.sun * (s.y.max(0.0) * vis.max(0.3))) * (1.0 / std::f32::consts::PI);
        let hv = (s - d).normalize();
        let cb = hv.y.max(0.05);
        let fs = 0.02 + 0.98 * (1.0 - s.dot(hv).max(0.0)).powi(5);
        let glint = |s2: f32| {
            let t2 = (1.0 - cb * cb) / (cb * cb);
            let pg = (-t2 / s2).exp() / (std::f32::consts::PI * s2 * cb.powi(4));
            lit.sun * (vis * fs * pg / (4.0 * vdn.max(0.05)))
        };
        // a deep lake: its dark teal body, its mirror whole, its glint narrow
        let lake = mirrored * fresnel + vec3f(0.010, 0.024, 0.030) * light * (1.0 - fresnel) + glint(0.02);
        if !(river > 0.0) {
            return lake;
        }
        // a river (or a lake under 2 m): shallow, its bed showing through, its body the milky river's
        let fr = fresnel * RANGES_RIVER_MIRROR;
        let base = vec3f(0.040 + 0.05 * milk, 0.060 + 0.06 * milk, 0.062 + 0.05 * milk) * RANGES_RIVER_BODY;
        let shallow = (1.0 - RANGES_RIVER_DEPTH_M / 3.0) * 0.55;
        let body = base + (albedo * (0.75 * RANGES_RIVER_BED) - base) * shallow;
        let flowing = mirrored * fr + body * light * (1.0 - fr) + glint(0.07);
        lake.mix(flowing, river)
    }

    /// [`Self::sky_layers`] over the floor's far model `far` along `d` (`floor_at`): below the horizon its albedo is
    /// the ground's, lit by the atmosphere and the night as they lit `ground_color` (plan hdri-8). None is the flat
    /// ground of `ground_color` (or the weather's snow), as before, bit for bit.
    fn sky_layers_behind(&self, d: Vec3f, atmo: &atmosphere::Atmosphere, without: Option<KeyTerm>, at: Sampling, here: Option<&floor::FloorHere>) -> Vec3f {
        let points = !at.bare;
        // The ground under the sky, as the weather leaves it (snow is white).
        let g = self
            .weather
            .as_ref()
            .map_or(self.params.sky.atmosphere.ground_color, |weather| weather.ground_color());
        let ground_color = vec3f(g[0], g[1], g[2]);
        let floor = here.map(|here| self.floor_ground(d, atmo, here, at));
        let mut c = match (&floor, here) {
            // (with a viewer height the ground is seen through the air over its own distance, `sky_over_at`)
            // (in open space no air lies between: the ground runs to the horizon as it is lit)
            (Some((day, _, _)), Some(_)) if self.params.sky.is_open_space() => *day,
            // (a stadium's bowl closes its ground in, which is then not blended into a plain's horizon haze:
            // `stadium::Stadium::bowl_share`)
            (Some((day, keep, _)), Some(here)) => match (&self.stadium, &self.floor) {
                (Some(stadium), Some(floor)) if d.y < 0.0 => {
                    let p = d * (floor.eye_m() / -d.y);
                    atmo.sky_over_near(d, *day, *keep, here.dist(), stadium.bowl_share(p.x, p.z))
                }
                _ => atmo.sky_over_at(d, *day, *keep, here.dist()),
            },
            _ => atmo.sky(d),
        };
        // The sun's and the moon's discs are blocked by the unfaded
        // cover, like their keys in `sun`; the rest of the sky by the
        // visible deck, which thins into the haze at the horizon.
        let mut discs = match without {
            _ if !points => Vec3f::default(),
            Some(KeyTerm::Sun | KeyTerm::Discs) => Vec3f::default(),
            Some(KeyTerm::DiscProbe) => Vec3f::all(1.0),
            // a star's disc (plan hdri-space): its sharp limb filtered over the texel where the bake does not refine it,
            // and its spots over it
            _ => match &self.key_star {
                Some(star) => {
                    let disc = atmo.sun_disc_over(d, self.star_edge(star, atmo, at.texel));
                    if disc.max_elem() > 0.0 { disc * star.look.surface(d, at.texel) } else { disc }
                }
                None => atmo.sun_disc(d),
            },
        };
        // what of the discs shows past the bodies in front of them
        let mut past_bodies = 1.0f32;
        if let Some(night) = &self.night {
            // The bodies (plan hdri-space) over the deep sky behind them, seen through the air as it is; under a
            // ground (a floor, or the atmosphere's below its horizon) none.
            let open = floor.is_none() && night.over_ground(d);
            // (a bare lookup, the dome's or the strip's few looks, reads them over its looks' spacing, as the aurora: a
            // giant's face at its coarse levels, not its finest rows)
            let body_texel = if at.bare { at.texel.max(aurora::AURORA_BARE_TEXEL) } else { at.texel };
            // Within a black hole's reach (black_hole.rs) the deep sky, the discs and the bodies behind it are read along
            // the look it bends, its disk and shadow over them, the nearer bodies over all (`through_hole`).
            let hole = if open { self.bodies.as_ref().and_then(|bodies| bodies.lens(d, body_texel).map(|(at, lens)| (bodies, at, lens))) } else { None };
            if let Some((bodies, behind, lens)) = hole {
                let moon = match without {
                    _ if !points => Vec3f::default(),
                    Some(KeyTerm::Moon(share)) => night.moon_at(d, at.texel) * (1.0 - share),
                    Some(KeyTerm::Discs | KeyTerm::DiscProbe) => Vec3f::default(),
                    _ => night.moon_at(d, at.texel),
                };
                let (stars, through_discs) = self.through_hole(d, atmo, night, bodies, behind, &lens, body_texel, points, discs + moon);
                c += stars + night.glow(d) + night.ground(d, ground_color);
                if night.has_aurora() && !at.no_aurora {
                    c += night.aurora(d, if at.bare { aurora::AURORA_BARE_TEXEL } else { at.texel });
                }
                return self.composite_clouds(d, c, through_discs, at, ground_color);
            }
            let mut stars = if points { night.deep_sky(d, at.texel) } else { Vec3f::default() };
            // The scene's sun as a star: its bloom and corona behind the bodies, the bloom going with what of its disc
            // they hide.
            if let (Some(star), true) = (&self.key_star, points && open) {
                stars += star.look.halo(d, at.texel, star.peak, star.shown) * night.transmittance_toward(d);
            }
            if let Some(bodies) = &self.bodies {
                if open {
                    let texel = body_texel;
                    let (light, through) = bodies.at(d, texel, self.body_edge(d, atmo, texel));
                    if through < 1.0 {
                        stars = stars * through + light * night.transmittance_toward(d);
                        past_bodies = through;
                    } else {
                        stars += light * night.transmittance_toward(d);
                    }
                }
            }
            // under a floor its ground carries the night air below the horizon (`floor_ground`)
            c += stars + floor.map_or_else(|| night.glow(d) + night.ground(d, ground_color), |(_, _, ground)| if d.y < 0.0 { ground } else { night.glow(d) });
            // The aurora (plan hdri-7 §4): diffuse light behind the clouds, outside the points, so it lights the dome
            // and the strip's rings; band-limited to the lookup's texel, or to the rings' spacing for a bare lookup.
            if night.has_aurora() && !at.no_aurora {
                c += night.aurora(d, if at.bare { aurora::AURORA_BARE_TEXEL } else { at.texel });
            }
            if points {
                discs += match without {
                    Some(KeyTerm::Moon(share)) => night.moon_at(d, at.texel) * (1.0 - share),
                    Some(KeyTerm::Discs | KeyTerm::DiscProbe) => Vec3f::default(),
                    _ => night.moon_at(d, at.texel),
                };
            }
        }
        if past_bodies < 1.0 {
            discs *= past_bodies;
        }
        self.composite_clouds(d, c, discs, at, ground_color)
    }

    /// The deep sky and the bodies along `d` where a black hole bends it (`SkyBodies::lens`): the deep sky and the bodies
    /// farther than the hole (the first `behind` of the far-to-near list) read along the bent look over its footprint
    /// (`Lens::taps`), under what the hole lets through and its disk's light, the nearer bodies over all; and `discs` (the
    /// sun's and the moon's along `d`) by what of them all these leave. The discs and the key star's bloom stay where the
    /// key reckons them, unbent: the key, its refinement and the keyless copy all read them there. (The key itself does
    /// not reckon with the hole: a sun behind its shadow still lights the scene.)
    #[allow(clippy::too_many_arguments)]
    fn through_hole(&self, d: Vec3f, atmo: &atmosphere::Atmosphere, night: &night::NightSky, bodies: &bodies::SkyBodies, behind: usize, lens: &black_hole::Lens, texel: f32, points: bool, discs: Vec3f) -> (Vec3f, Vec3f) {
        // (the bodies behind the hole hide the discs where they are drawn, along the bent taps: the share they leave)
        let (mut sky, mut past) = (Vec3f::default(), lens.through);
        if lens.through > 0.0 {
            let (n, width) = lens.taps();
            let mut left = 0.0f32;
            for i in 0..n {
                let s = lens.tap(i, n);
                let c = if points { night.deep_sky(s, width) } else { Vec3f::default() };
                let (light, through) = bodies.at_range(s, width, self.body_edge(s, atmo, width), 0..behind);
                sky += c * through + light * night.transmittance_toward(s);
                left += through;
            }
            sky = sky * (lens.through / n as f32);
            past *= left / n as f32;
        }
        let halo = match (&self.key_star, points) {
            (Some(star), true) => star.look.halo(d, texel, star.peak, star.shown) * night.transmittance_toward(d),
            _ => Vec3f::default(),
        };
        sky += halo * past + lens.light * night.transmittance_toward(d);
        let (light, through) = bodies.at_range(d, texel, self.body_edge(d, atmo, texel), behind..bodies.count());
        (sky * through + light * night.transmittance_toward(d), discs * (past * through))
    }

    /// The cloud layers and the discs over `c`, the sky behind them along `d` (the last part of `sky_layers_behind`).
    fn composite_clouds(&self, d: Vec3f, mut c: Vec3f, mut discs: Vec3f, at: Sampling, ground_color: Vec3f) -> Vec3f {
        // The cloud layers (design §2.2): every entry, and the discs behind them, by distance (cloud_stack.rs). Their
        // darkness is each layer's Brightness, never the weather's cloud_gain.
        if let Some(stack) = &self.cloud_stack {
            return stack.composite_at(d, c, discs, &cloud_stack::StackLook { held: self.held_clouds, cache: at.cache, gpu: at.gpu }, at.texel);
        }
        // 1 in fair weather, so nothing changes there bit for bit.
        let gain = self.weather.as_ref().map_or(1.0, |weather| weather.cloud_gain());
        // Clouds are in front of everything in the sky: the stars, the
        // moon and the sun's disc. In volumetric mode this layer is the
        // cirrus veil alone.
        if let Some(layer) = &self.clouds {
            let s = layer.sample(d);
            if s.alpha > 0.0 {
                let lit = match &self.cloud_town {
                    // a town's lamps light the deck from below where this view meets it, sent back by the one law for
                    // light from below (`below_reflectance`, the layer a sheet of this cover)
                    Some(town) => {
                        let back = cloud_light::below_reflectance(cloud_light::LightFamily::Classic, s.alpha, 0.0);
                        layer.shade(&s, self.cloud_sun, self.cloud_ambient) + town.along(d) * back
                    }
                    None => layer.shade(&s, self.cloud_sun, self.cloud_ambient),
                };
                c = c * (1.0 - s.alpha) + lit * (s.alpha * gain);
            }
            // Only a texel on a disc pays for the second cloud lookup.
            if discs.max_elem() > 0.0 {
                discs *= 1.0 - layer.cover_toward(d);
            }
        }
        // The discs, under the 2D layer's unfaded cover, join the sky behind
        // the volume: the marched volume is the lower layer, so it goes over
        // the veil and the discs.
        c += discs;
        if let Some(volume) = &self.volumetric {
            if d.y > 0.0 {
                let m = match at.cache {
                    Some(cache) => cache.sample(volume, d),
                    None => volume.march(d),
                };
                if m.alpha > 0.0 {
                    // The ground under the layer, lit by the same dome (as the
                    // clouds see it, greyed by their cover), lights the bases.
                    let ground = self.cloud_floor(ground_color) * volume.sky_light(self.cloud_ambient);
                    // and a town's lamps light them from below, where this view meets the base, sent back by the one law
                    // for light from below at the march's opacity (`below_reflectance`)
                    let town = match &self.volume_town {
                        Some(town) => town.along(d) * (cloud_light::below_reflectance(cloud_light::LightFamily::Classic, m.alpha, 0.0) * m.alpha),
                        None => Vec3f::default(),
                    };
                    c = c * (1.0 - m.alpha) + (volume.shade(&m, self.volume_sun, self.cloud_ambient, ground) + town) * gain;
                }
            }
        }
        c
    }

    /// How wide the key star's limb is filtered for a lookup `texel` wide: over the sub-samples' spacing where the bake
    /// refines its texels (`refined_spacing`), else over the texel.
    fn star_edge(&self, _star: &KeyStar, atmo: &atmosphere::Atmosphere, texel: f32) -> f32 {
        let crossed = self.disc_covers.is_some_and(|covers| covers.sun_crossed);
        refined_spacing(atmo.sun_outer_radius(), crossed, texel).map_or(texel, |n| texel / n as f32)
    }

    /// How wide the bodies' outlines are ramped along `d` for a lookup `texel` wide: the texel, but over a star's disc a
    /// body's outline crosses (the scene's sun, or a star drawn as a body), where the bake samples the texels on a
    /// lattice (`hot_reaches`), the lattice's spacing (each sub-sample has a row and a column of its own), so each
    /// sub-sample finds the disc behind the outline or not: a ramp a texel wide multiplied into the disc's light let the
    /// disc's limb through an outline just past it (a body 3 % wider than the star, centred on it, showed a bright arc),
    /// and a covered disc must leak none.
    fn body_edge(&self, d: Vec3f, atmo: &atmosphere::Atmosphere, texel: f32) -> f32 {
        let mut edge = texel;
        if self.key_star.as_ref().is_some_and(|star| star.crossed) {
            let crossed = self.disc_covers.is_some_and(|covers| covers.sun_crossed);
            edge = edge.min(edge_over_disc(d, atmo.disc_dir(), atmo.sun_outer_radius(), crossed, texel));
        }
        if let Some(bodies) = &self.bodies {
            for (centre, radius, crossed) in bodies.star_discs() {
                if crossed {
                    edge = edge.min(edge_over_disc(d, centre, radius, true, texel));
                }
            }
        }
        edge
    }

    /// The floor's far model along `d` (map frame) for the lookup `at` (plan hdri-8): None above the horizon and
    /// without a floor.
    /// Where the planes are attached and the lookup is not a bare one (the dome, the ground gain, the strip's rings,
    /// its ground ring and its skirt's hold never read them, plan hdri-8 §4.3), their texel there too.
    fn floor_at(&self, d: Vec3f, at: Sampling) -> Option<floor::FloorHere> {
        match &self.floor {
            Some(floor) if d.y < 0.0 => {
                let near = match &self.floor_planes {
                    // (planes with the sky's share, a Mountain drawn as baked ranges, draw their water with their ground
                    // and its air (`ranges_at`): it is not the floor's lake, which `floor_waters` would lay over that once
                    // more; and their ice lane holds the water's class, `ranges_water`)
                    Some(planes) if !at.bare && planes.sky_share() => planes.sample(d).map(|(t, w)| (floor::FloorTexel { water: 0.0, ice: 0.0, ..t }, w)),
                    Some(planes) if !at.bare => planes.sample(d),
                    _ => None,
                };
                // a held bake leaves the lake's ripples to its glitter (`with_held_floor_par`)
                let mut far = floor.sample_with(d, at.texel, self.held_mirror.is_none());
                if at.floor_bed {
                    (far.water, far.ice) = (0.0, 0.0);
                }
                Some(floor::FloorHere { far, near })
            }
            _ => None,
        }
    }

    /// The puddles' share over the floor along `d` (plan hdri-8 T2): by the floor's kind (`floor::wet_cover`), in
    /// the planes' hollows where they reach and in the weather's field over the floor's own eye beyond them; their mean
    /// share for the strip's even lookups, none or all as `puddles` asks.
    fn floor_puddles(&self, weather: &weather::Weather, d: Vec3f, here: &floor::FloorHere, puddles: weather::Puddles) -> f32 {
        let wet = weather.effects().wet_ground;
        let Some(floor) = &self.floor else { return 0.0 };
        if !(wet > 0.0) || !(d.y < 0.0) {
            return 0.0;
        }
        // (a runway: one film over the pavement, water standing only in its worn wheel paths)
        if matches!(puddles, weather::Puddles::Even | weather::Puddles::Field) {
            if let Some(cover) = floor.runway_standing(d, wet) {
                return cover;
            }
        }
        match puddles {
            weather::Puddles::Dry => 0.0,
            weather::Puddles::Full => 1.0,
            weather::Puddles::Even => floor::wet_cover(floor.kind(), wet, weather.puddle_share()),
            weather::Puddles::Field => {
                // (the weather's field only where it shows: not on a kind that holds no puddles there, nor where the
                // planes hold the whole look)
                if floor::wet_cover(floor.kind(), wet, 1.0) == floor::wet_cover(floor.kind(), wet, 0.0) {
                    return floor::wet_cover(floor.kind(), wet, 0.0);
                }
                let field = || weather.puddle_cover_at(d, weather::Puddles::Field, floor.eye_m());
                let cover = match &here.near {
                    Some((t, w)) if *w >= 1.0 => floor::hollow_cover(t.hollow, wet),
                    Some((t, w)) => {
                        let field = field();
                        field + (floor::hollow_cover(t.hollow, wet) - field) * *w
                    }
                    None => field(),
                };
                floor::wet_cover(floor.kind(), wet, cover)
            }
        }
    }

    /// The ground under the clouds that lights their bases (`sky_layers_on`): the floor's mean albedo looked at 30
    /// degrees down when there is a floor, else `ground_color`.
    fn cloud_floor(&self, ground_color: Vec3f) -> Vec3f {
        match &self.floor {
            Some(floor) => vec(floor.mean_albedo(30f32.to_radians())),
            None => ground_color,
        }
    }

    /// The floor's lake along `d` (plan hdri-8 §3.8) over `field`, the ground there as drawn: its open water (`far.water`
    /// of the texel) a puddle's water over its bed `bed` (the ground lit as the dry ground is), mirroring `seen` about
    /// the ripples' normal by water's Fresnel (`weather::water_surface`, the puddles' own model); its ice (`far.ice`) a
    /// glossier mirror by ice's Fresnel, blurred toward the sky's mean, over the ice and its snow, the snow's share
    /// diffuse. A flat lake's mirror is the puddles' (d.x, -d.y, d.z), bit for bit.
    /// Rippled water (`FloorModel::rippled`) mirrors the sky without its discs, and the sun and the moon glitter on
    /// it instead (`floor::glitter`, analytic, band-limited to the lookup's texel `at.texel`). `seen(v, discs)` is the
    /// sky along `v`, its discs in or out.
    /// Where the texel leaves ripples unresolved (`far.rough`) its water mirrors the sky through all the facets it sees
    /// (`floor::mirror_lobe`), from the horizon to some 20 degrees up on the far water at the default Ripples: each
    /// facet's sky read from a table of it (MirrorSky) by its own Fresnel. A held bake's mirror is that alone (its own
    /// table); a released one reads its own (`lobe_sky`) and adds the exact lookup's detail along the facets' mean
    /// (`far.normal`: a cloud's edge, the strip's, finer than the table's rows) as far as the facets' spread leaves it
    /// (`mirror_kept`): all of it on near and glassy water, none where they spread the mirror over several rows. So the
    /// low sky the far water's facets see in part (a skyline's city, the horizon's haze, a sunset's glow) stays in it,
    /// and the far lake's light is the same held and released.
    fn floor_waters(&self, d: Vec3f, field: Vec3f, bed: Vec3f, here: &floor::FloorHere, at: Sampling, seen: &dyn Fn(Vec3f, bool) -> Vec3f) -> Vec3f {
        let down = (-d.y).min(1.0);
        let far = &here.far;
        let (water_share, ice_share) = (here.water(), here.ice());
        let n = far.normal;
        // (a ripple that would mirror the ground mirrors the horizon's sky instead)
        let m = floor::mirror_of(d, n);
        let held = self.held_mirror.as_ref().filter(|_| water_share > 0.0 || ice_share > 0.0);
        let rippled = (self.floor.as_ref().is_some_and(|floor| floor.rippled()) || held.is_some()) && water_share > 0.0;
        // (a released table's row not made yet is made from the sky the lake mirrors, its clouds read as this lookup's
        // texel reads them: from the bake's cache or records, at no more than its own cost)
        let table_at = Sampling { texel: at.texel, cache: at.cache, gpu: at.gpu, horizon: at.horizon, ..Sampling::default() };
        let table_sky = |v: Vec3f| self.mirrored_sky(v, table_at);
        // the facets' spread, and how much of the exact lookup along their mean the texel keeps (none of it needs the
        // lookup at all: the ice, which mirrors one direction, always does)
        let lobe = water_share > 0.0 && far.rough > 0.0;
        let spread = floor::mirror_spread(d, far.rough);
        let kept = self.mirror_kept(d, far);
        let mirror = if lobe && !(kept > 0.0) && !(ice_share > 0.0) {
            Vec3f::default()
        } else {
            match held {
                Some(table) => table.sample(m, &table_sky),
                None => seen(m, !rippled),
            }
        };
        let mut out = field;
        if water_share > 0.0 {
            // (water's Fresnel at the facet it mirrors by: the ripples' normal, turned toward the eye by the slopes the
            // texel leaves unresolved, `floor::visible_tilt`; a flat lake's, bit for bit, at the look's own angle)
            let fresnel = weather::water_fresnel((-d.dot(n)).clamp(0.0, 1.0));
            let mut water = if lobe {
                let table = held.unwrap_or(&self.lobe_sky);
                let (mut facets, mut through) = (Vec3f::default(), 0.0f32);
                floor::mirror_lobe(d, n, far.rough, MirrorSky::lobe_step(m, spread), &mut |v, c, w| {
                    let f = weather::water_fresnel(c) * w;
                    facets += table.sample(v, &table_sky) * f;
                    through += f;
                });
                // the exact lookup's detail the table cannot hold, as far as the facets' spread leaves it
                let mirrored = if kept > 0.0 {
                    let c = facets + (mirror - table.sample(m, &table_sky)) * (kept * fresnel);
                    vec3f(c.x.max(0.0), c.y.max(0.0), c.z.max(0.0))
                } else {
                    facets
                };
                weather::water_surface(bed, Vec3f::default(), through) + mirrored
            } else {
                weather::water_surface(bed, mirror, fresnel)
            };
            if rippled {
                let v = vec3f(-d.x, -d.y, -d.z);
                for &(l, irradiance, radius) in &self.glints {
                    // (about the wavelets the texel resolves, the rest in its lobe; masked by all the ripples)
                    water += floor::glitter(v, l, far.glint, irradiance, radius, far.slopes, far.slopes_all, at.texel, weather::WATER_F0);
                }
            }
            out = if water_share >= 1.0 { water } else { out.mix(water, water_share) };
        }
        if ice_share > 0.0 {
            let fresnel = ice_fresnel(down) * (1.0 - floor::ICE_SNOW_SHARE);
            let sky = if self.dome.max_elem() > 0.0 { self.dome } else { self.cloud_ambient };
            let ice = bed * (1.0 - fresnel) + mirror.mix(sky, floor::ICE_ROUGHNESS) * fresnel;
            out = if ice_share >= 1.0 { ice } else { out.mix(ice, ice_share) };
        }
        out
    }

    /// How much of the light the floor's water and ice mirror along their one exact lookup (`far.normal`) a texel along
    /// `d` keeps (`floor_waters`): none in a held bake (its mirror is its table), all of it where the water mirrors one
    /// direction, and where the facets spread the mirror (`far.rough`) the detail finer than the table's rows that their
    /// spread leaves (`MirrorSky::detail_kept`).
    fn mirror_kept(&self, d: Vec3f, far: &floor::FloorFar) -> f32 {
        if self.held_mirror.is_some() {
            0.0
        } else if far.rough > 0.0 {
            MirrorSky::detail_kept(floor::mirror_of(d, far.normal), floor::mirror_spread(d, far.rough))
        } else {
            1.0
        }
    }

    /// A puddle's water along `d` under rain (the weather lane, 2026-11-09), over its bed `bed` (the ground as lit): the
    /// rain's slopes at its ground point, `eye` metres under the eye (`RainOnWater::at`), turn its mirror by the young
    /// rings the texel resolves and spread it by the rest, as the Lake's facets spread its own (`floor::mirror_lobe`:
    /// each facet's sky read from the table they read, by its own Fresnel, with the exact lookup's detail as far as the
    /// spread leaves it, as `floor_waters` does); its bottom shows through what the facets do not mirror
    /// (`weather::water_surface`), and the sun and the moon glitter on it (`floor::glitter`). Without `rings` all the
    /// rain's slopes are its mean sheen (`RainOnWater::all`), the same at every ground point.
    fn rain_puddle(&self, rain: &rain_water::RainOnWater, d: Vec3f, bed: Vec3f, eye: f32, rings: bool, at: Sampling) -> Vec3f {
        let s = (-d.y).min(1.0);
        let h = (d.x * d.x + d.z * d.z).sqrt();
        if !(s > 0.0 && h > 0.0) {
            return weather::water_surface(bed, self.mirrored_sky(vec3f(d.x, -d.y, d.z), at), weather::water_fresnel(s));
        }
        // the ground point, and a texel's footprint there along the look and across it
        let to_ground = eye / s;
        let (x, z) = (d.x * to_ground, d.z * to_ground);
        let foot = if at.texel > 0.0 { eye * at.texel / (s * s).max(1.0e-30) } else { 0.0 };
        let side = h * to_ground * at.texel;
        let (gx, gz, rough) = if rings { rain.at(x, z, foot, side) } else { (0.0, 0.0, rain.all()) };
        let rings = vec3f(-gx, 1.0, -gz).normalize();
        let n = floor::visible_tilt(rings, rough, x, z, s);
        let (mirrored, through) = self.facets_mirror(d, n, rough, at);
        let mut water = weather::water_surface(bed, Vec3f::default(), through) + mirrored;
        let v = vec3f(-d.x, -d.y, -d.z);
        for &(l, irradiance, radius) in &self.glints {
            water += floor::glitter(v, l, rings, irradiance, radius, rough, rough.max(rain.all()), at.texel, weather::WATER_F0);
        }
        // and a runway's lights, drawn out toward the eye by the rain's slopes as the damp ground's (`damp_sheen`)
        if let Some(floor) = self.floor.as_ref().filter(|floor| floor.has_runway_lights()) {
            water += floor.runway_mirrored(d, rough, at.texel, weather::WATER_F0, &self.far_light_kept(vec3f(d.x, -d.y, d.z)));
        }
        water
    }

    /// What water seen along `d` mirrors through the facets of its slopes left unresolved, `rough` per axis round their
    /// visible mean normal `n` (`floor::mirror_lobe`): each facet's sky read from the table (MirrorSky, the held one in
    /// a held bake) by its own Fresnel, with the exact lookup's detail along `n`'s mirror as far as the facets' spread
    /// leaves it, where that is worth a whole sky lookup (over RAIN_DETAIL_LEAST, `MirrorSky::detail_kept`); and their
    /// Fresnel's mean, the share of the light mirrored (what shows of the bottom or the ground is the rest). The rained
    /// puddles' (`rain_puddle`) and the damp ground's (`damp_sheen`).
    fn facets_mirror(&self, d: Vec3f, n: Vec3f, rough: f32, at: Sampling) -> (Vec3f, f32) {
        let m = floor::mirror_of(d, n);
        let spread = floor::mirror_spread(d, rough);
        // (the exact lookup only where its detail is worth a whole sky lookup: the share kept over RAIN_DETAIL_LEAST,
        // taken continuously from there)
        let kept = if self.held_mirror.is_some() { 0.0 } else { ((MirrorSky::detail_kept(m, spread) - RAIN_DETAIL_LEAST) / (1.0 - RAIN_DETAIL_LEAST)).max(0.0) };
        let table_at = Sampling { texel: at.texel, cache: at.cache, gpu: at.gpu, horizon: at.horizon, ..Sampling::default() };
        let table_sky = |v: Vec3f| self.mirrored_sky(v, table_at);
        let table = self.held_mirror.as_ref().unwrap_or(&self.lobe_sky);
        let (mut facets, mut through) = (Vec3f::default(), 0.0f32);
        floor::mirror_lobe(d, n, rough, MirrorSky::lobe_step(m, spread), &mut |v, c, w| {
            let f = weather::water_fresnel(c) * w;
            facets += table.sample(v, &table_sky) * f;
            through += f;
        });
        let mirrored = if kept > 0.0 {
            let fresnel = weather::water_fresnel((-d.dot(n)).clamp(0.0, 1.0));
            let c = facets + (self.mirrored_sky(m, at) - table.sample(m, &table_sky)) * (kept * fresnel);
            vec3f(c.x.max(0.0), c.y.max(0.0), c.z.max(0.0))
        } else {
            facets
        };
        (mirrored, through)
    }

    /// The sheen of the damp ground between the puddles along `d` (below the horizon), before the wetness's share of
    /// it (`Weather::ground_sheened`): its film of water mirrors the sky through rough facets (`floor::damp_slopes`, by
    /// what the ground there is, `FloorModel::damp_slopes_at`: paved, granular, stony or grass), round their visible
    /// mean (`floor::visible_tilt`), a blurred sheen drawn out toward the eye (`facets_mirror`),
    /// and the sun and the moon make a broad glare on it (`floor::glitter`, the same facets; not in a bare lookup,
    /// which leaves out their discs). Standing water alone mirrors the sky sharply.
    /// The few even looks (`Sampling::even_ground`: the strip's ground rings, the skirt's hold) read the sky once, along
    /// the facets' mean mirror, by their Fresnel's mean: the mirror table's rows they would make are made before the
    /// strip's city stands in them and are made again (`Env::new`, `with_skyline_par`), some 14 rows of 256 sky lookups
    /// for the skirt's 384 looks.
    fn damp_sheen(&self, d: Vec3f, at: Sampling) -> Vec3f {
        let s = (-d.y).min(1.0);
        let up = vec3f(0.0, 1.0, 0.0);
        let rough = self.floor.as_ref().map_or(floor::damp_slopes(None), |floor| floor.damp_slopes_at(d, at.texel));
        let n = floor::visible_tilt(up, rough, d.x, d.z, s);
        if at.even_ground {
            let m = floor::mirror_of(d, n);
            let mut through = 0.0f32;
            floor::mirror_lobe(d, n, rough, MirrorSky::lobe_step(m, floor::mirror_spread(d, rough)), &mut |_, c, w| through += weather::water_fresnel(c) * w);
            return self.mirrored_sky(m, at) * through;
        }
        let (mut sheen, _) = self.facets_mirror(d, n, rough, at);
        // (a bare lookup leaves out the discs, and so their glare: the flat sheen's mirror read them from the sky)
        if at.bare {
            return sheen;
        }
        let v = vec3f(-d.x, -d.y, -d.z);
        for &(l, irradiance, radius) in &self.glints {
            sheen += floor::glitter(v, l, up, irradiance, radius, rough, rough, at.texel, weather::WATER_F0);
        }
        // and a runway's lights, each drawn out toward the eye into a long streak by the same facets
        if let Some(floor) = self.floor.as_ref().filter(|floor| floor.has_runway_lights()) {
            sheen += match at.runway_mirror.filter(|table| table.texel == at.texel) {
                Some(table) => table.at(d, self.params.rotation_deg, &|y| self.runway_mirror_row(floor, table, y)),
                None => floor.runway_mirrored(d, rough, at.texel, weather::WATER_F0, &self.far_light_kept(vec3f(d.x, -d.y, d.z))),
            };
        }
        sheen
    }

    /// Row `y` of `table`: the runway's lights in the damp film along each texel's centre, as `damp_sheen` takes them
    /// there (the same directions, slopes and footprint, so an unjittered bake reading it draws its own bits).
    fn runway_mirror_row(&self, floor: &floor::FloorModel, table: &RunwayMirror, y: usize) -> Vec<Vec3f> {
        let (width, height) = (table.width, table.rows.len());
        let v = (y as f32 + 0.5) / height as f32;
        (0..width)
            .map(|x| {
                let d = rotate_y(vec(ibl::equirect_uv_to_dir([(x as f32 + 0.5) / width as f32, v])), -self.params.rotation_deg);
                if !(d.y < 0.0) {
                    return Vec3f::default();
                }
                let rough = floor.damp_slopes_at(d, table.texel);
                floor.runway_mirrored(d, rough, table.texel, weather::WATER_F0, &self.far_light_kept(vec3f(d.x, -d.y, d.z)))
            })
            .collect()
    }

    /// The table of a wet runway's mirrored lights for the bakes `width` wide (`RunwayMirror`): the one held when it is
    /// that wide, else a new empty one, held from now on. None but on a wet floor with a runway's lights (or should the
    /// lock be poisoned: the lookups then work them out themselves).
    fn runway_mirror_for(&self, width: usize) -> Option<std::sync::Arc<RunwayMirror>> {
        let wet = self.weather.as_ref().is_some_and(|weather| weather.mirrors());
        if !wet || !self.floor.as_ref().is_some_and(|floor| floor.has_runway_lights()) {
            return None;
        }
        let width = width.max(2);
        let mut held = self.runway_mirror.lock().ok()?;
        match held.as_ref() {
            Some(table) if table.width == width => Some(table.clone()),
            _ => {
                let table = std::sync::Arc::new(RunwayMirror::new(width));
                *held = Some(table.clone());
                Some(table)
            }
        }
    }

    /// Forgets the mirrored lights' table (what they are mirrored over changed).
    fn drop_runway_mirror(&mut self) {
        if let Ok(held) = self.runway_mirror.get_mut() {
            *held = None;
        }
    }

    /// Lets go of a wet runway's mirrored lights' table (`RunwayMirror`, 12 bytes a texel of every row a bake read:
    /// about 3 MB at 1024 wide, 12 MB at 2048 and 50 MB at 4096 for the ground's half), dropped on the calling thread:
    /// the refinement's last antialiasing pass is done with it. A later bake of this Env makes its rows again.
    pub fn forget_runway_mirror(&self) {
        let table = self.runway_mirror.lock().ok().and_then(|mut held| held.take());
        drop(table);
    }

    /// The floor's light, measured once in the first phase (plan hdri-8 T2): `floor_lit` from the sky's L1 moments
    /// as drawn (`moments`, the dome's) and the key by `floor_light`'s rule, and the lights a rippled lake glitters
    /// with.
    fn measure_floor_light(&mut self, moments: [Vec3f; 4]) {
        let Some(atmo) = &self.atmo else { return };
        let key = self.floor_light().and_then(|light| light.key_dir);
        // (the sun where its light arrives from, as the key)
        let sun = atmo.disc_dir();
        let sun_key = key.is_some_and(|k| vec(k) == sun);
        let moon = self.night.as_ref().and_then(|night| night.moon_key()).filter(|moon| !sun_key && key.is_some_and(|k| vec(k) == moon.dir));
        let (night_light, moon_light) = self.night.as_ref().map_or((Vec3f::default(), Vec3f::default()), |night| (night.ground_irradiance(), night.moon_ground_irradiance()));
        self.floor_lit = floor::FloorLighting {
            sky: atmo.sky_irradiance(),
            sun: atmo.sun_irradiance(),
            sun_level: sun.y.max(0.0),
            sun_key,
            night: night_light,
            moon: moon_light,
            moon_key: moon.filter(|moon| moon.dir.y > 0.0).map(|moon| moon_light * (1.0 / moon.dir.y)),
            sh: moments,
        };
        // a candle light's model outdoors takes this light too (its key's direction, the ground's albedo round it)
        if self.studio.has_candles() {
            let ground = self.params.floor.as_ref().filter(|f| f.on).map_or(Vec3f::all(0.2), |_| Vec3f::all(0.2));
            // (a floor candle's pool but where its foot stands on a mesh scene's face: on a yacht's table the mesh
            // pass lights the faces with the flames, `candle_irradiance`)
            let scene = self.floor.as_ref().and_then(|floor| floor.meshes()).cloned();
            self.studio.light_candles_outdoors(self.floor_lit, key.map(vec), ground, &|foot| stands_on_mesh(scene.as_deref(), foot));
        }
        // (and on a wet ground: its damp ground's glare, `damp_sheen`, and the puddles a rain roughens, `rain_puddle`)
        let wet = self.weather.as_ref().is_some_and(|weather| weather.mirrors());
        if self.floor.as_ref().is_some_and(|floor| floor.mirrors() && !floor.frozen()) || wet {
            let mut glints = Vec::new();
            let elevation = sun.y.clamp(-1.0, 1.0).asin();
            let outer = atmo.sun_outer_radius();
            let visible = smoothstep(-outer, outer, elevation);
            if visible > 0.0 && self.params.sky.sun_disc.visible {
                glints.push((sun, atmo.sun_irradiance() * (self.cover_toward_disc(sun, Disc::Sun) * visible), outer));
            }
            if let Some(moon) = self.night.as_ref().and_then(|night| night.moon_key()) {
                let solid = std::f32::consts::TAU * (1.0 - moon.cos_radius);
                glints.push((moon.dir, moon.radiance * (self.cover_toward_disc(moon.dir, Disc::Moon) * solid), moon.cos_radius.clamp(-1.0, 1.0).acos()));
            }
            self.glints = glints;
        }
    }

    /// What the floor's planes are rendered for (plan hdri-8 §4.3; the app's `FloorKey` and `FloorAsk`): the key
    /// light's direction in the map's own frame by the key's rule (the sun while any of its disc is up, else the risen
    /// moon once the sun is 6 degrees down; a studio light is never the floor's key), the weather's snow and a frozen
    /// lake. None without a floor. It reads no planes and no strip, so it is the same in either phase and is asked for
    /// with the strip's light before either is rendered.
    pub fn floor_light(&self) -> Option<floor::FloorLight> {
        // a hybrid studio's ground stands outside: the planes are rendered for its outside
        let Some(floor) = self.floor.as_ref() else {
            return self.window_sky.as_ref().filter(|_| self.params.is_hybrid()).and_then(|outside| outside.floor_light());
        };
        let snow = self.params.sky.weather.as_ref().is_some_and(|w| weather::effects(w).snow);
        let key_dir = self.atmo.as_ref().and_then(|atmo| {
            // (the sun where its light arrives from, as the key; the moon's turn by the sun's true depth)
            let sun = atmo.disc_dir();
            let outer = atmo.sun_outer_radius();
            if smoothstep(-outer, outer, sun.y.clamp(-1.0, 1.0).asin()) > 0.0 {
                return Some(arr(sun));
            }
            let night = self.night.as_ref()?;
            let moon = night.moon_key()?;
            let arrived = smoothstep(6.0, 8.0, -atmo.sun_dir().y.clamp(-1.0, 1.0).asin().to_degrees());
            (arrived > 0.0).then(|| arr(moon.dir))
        });
        Some(floor::FloorLight { key_dir, snow, frozen: floor.frozen() })
    }

    /// This map for a held bake (plan hdri-8 §4.4, the held lever): a floor's lake mirrors a coarse table of the sky
    /// (MirrorSky, MIRROR_SKY_W x MIRROR_SKY_H looks, their rows spread by `run`) instead of looking the sky up along
    /// every water texel's mirror (a whole sky lookup, its clouds included), and the sun's and the moon's reflections
    /// are drawn as glitter. Made from the map as it stands, so it is the last step before a held bake: attaching a
    /// strip or planes afterwards drops it (the mirror is then exact again). A map without an open or frozen lake is
    /// returned unchanged. Released bakes and exports never call it.
    pub fn with_held_floor_par(mut self, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Env {
        if self.floor.as_ref().is_some_and(|floor| floor.mirrors()) {
            self.held_mirror = self.mirror_sky(run);
        }
        self
    }

    /// [`Self::with_held_floor_par`] on this thread.
    pub fn with_held_floor(self) -> Env {
        self.with_held_floor_par(&caster::serial_rows)
    }

    /// This map for a held bake's clouds (design §5.7): a heap's self-shadow takes 2 steps and the shadows between
    /// layers 2 octaves. It is set after the build, as [`Self::with_held_floor_par`] is, so the dome, the ground gain,
    /// the disc covers and the key were measured with the released march. Where a held build
    /// ([`Self::new_for_bake_par`]) found no fine sun-depth level a released bake left, they read a marched volume's
    /// coarse level alone (cloud volumes design §12.1). Released bakes and exports never call it. A map without a built
    /// cloud stack draws the same with it.
    pub fn with_held_clouds(mut self) -> Env {
        self.held_clouds = true;
        self
    }

    /// A held bake's table of the sky a lake mirrors (`mirrored_sky`), MIRROR_SKY_W wide. None when the runner skipped a
    /// row.
    fn mirror_sky(&self, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<MirrorSky> {
        self.atmo.as_ref()?;
        let at = Sampling { texel: std::f32::consts::TAU / MIRROR_SKY_W as f32, ..Sampling::default() };
        MirrorSky::new(MIRROR_SKY_W, run, &|v| self.mirrored_sky(v, at))
    }

    /// The sky a lake mirrors along `v` (MirrorSky's texels), looked up as `at` asks: the dry sky without its discs, and
    /// under a weather as the weather shows it (its veil, its bolt), the strip over it, as `base_layer`'s mirror sees
    /// it. Nothing without an atmosphere.
    fn mirrored_sky(&self, v: Vec3f, at: Sampling) -> Vec3f {
        let Some(atmo) = &self.atmo else { return Vec3f::default() };
        let sky = self.sky_layers(v, atmo, Some(KeyTerm::Discs), at);
        match &self.weather {
            Some(weather) => {
                let seen = weather.veil_at(v, sky, self.weather_sun, self.dome, at.texel) + weather.lightning(v, at.texel);
                self.over_city(v, seen, Some(weather), &Cell::new(None), at.texel)
            }
            None => self.over_city(v, sky, None, &Cell::new(None), at.texel),
        }
    }

    /// What an export `width` texels wide asks of the GPU for its cloud volumes (design §12.3, §12.11 item 4), in
    /// EXPORT_MODE, the parts `resident` says the GPU holds going as their keys alone: None under GPU_FROM_WIDTH,
    /// without a volume, or where a volume cannot go to the GPU (`CloudStack::gpu_asks`). Built on the caller's thread
    /// (the export's job): the uploads are some 100 MB a volume where the GPU holds none. Its records are made apart
    /// (`CloudAsk::make_records`).
    pub fn cloud_ask(&self, width: usize, resident: &dyn Fn(u64) -> bool) -> Option<cloud_volume_gpu::CloudAsk> {
        if width < cloud_volume_gpu::GPU_FROM_WIDTH {
            return None;
        }
        self.cloud_ask_by(width, cloud_volume_gpu::AskFor::Export, cloud_volume_gpu::EXPORT_MODE, &[[0.0; 2]], resident)
    }

    /// What the preview's map `width` texels wide asks of the GPU for its cloud volumes in `mode` (design §12.11 item
    /// 4.6: at the widths and in the mode the app picks): as [`Self::cloud_ask`] at any width.
    pub fn cloud_ask_in(&self, width: usize, mode: cloud_volume_gpu::GpuMode, resident: &dyn Fn(u64) -> bool) -> Option<cloud_volume_gpu::CloudAsk> {
        self.cloud_ask_by(width, cloud_volume_gpu::AskFor::Preview, mode, &[[0.0; 2]], resident)
    }

    /// What an antialiasing pass of the preview's map `width` wide asks of the GPU (design §12.1 item 10: each jittered
    /// direction is marched): every cloud volume's march at each of `jitters` (texels off the centres), the volumes of
    /// the first jitter first; its records come back in that order (`Self::cloud_records_for` picks one jitter's).
    pub fn cloud_ask_jittered(&self, width: usize, mode: cloud_volume_gpu::GpuMode, jitters: &[[f32; 2]], resident: &dyn Fn(u64) -> bool) -> Option<cloud_volume_gpu::CloudAsk> {
        self.cloud_ask_by(width, cloud_volume_gpu::AskFor::Preview, mode, jitters, resident)
    }

    /// The ask `asker` makes at `width` in `mode`, of every volume at each of `jitters`: None without a volume, or where
    /// one cannot go to the GPU. A part the jitters share (all but the near bits) is built once, with the first jitter's
    /// volumes, and goes as its key with the others' (the renderer holds it from the first).
    fn cloud_ask_by(&self, width: usize, asker: cloud_volume_gpu::AskFor, mode: cloud_volume_gpu::GpuMode, jitters: &[[f32; 2]], resident: &dyn Fn(u64) -> bool) -> Option<cloud_volume_gpu::CloudAsk> {
        let stack = self.clouds_env().cloud_stack.as_ref()?;
        let mut volumes: Vec<cloud_volume_gpu::VolumeUpload> = Vec::new();
        for &jitter in jitters {
            let built: Vec<u64> = volumes.iter().flat_map(|v| v.parts.iter()).filter(|p| p.data.is_some()).map(|p| p.key).collect();
            let uploads = stack.gpu_asks(width, mode, jitter, &|key| resident(key) || built.contains(&key));
            if uploads.is_empty() {
                return None;
            }
            volumes.extend(uploads);
        }
        (!volumes.is_empty()).then(|| cloud_volume_gpu::CloudAsk::new(width, asker, mode, volumes))
    }

    /// The key [`Self::cloud_ask_in`]'s ask would have, without building it: a host that kept the records of an ask
    /// attaches them again under it (a drag of a light row other than Silver lining marches nothing).
    pub fn cloud_ask_key(&self, width: usize, mode: cloud_volume_gpu::GpuMode) -> Option<u64> {
        self.clouds_env().cloud_stack.as_ref()?.gpu_ask_key(width, mode, cloud_volume_gpu::AskFor::Preview)
    }

    /// The records among `records` this map's cloud volumes read at `width` in `mode` with their texels' directions moved
    /// by `jitter` texels, one a volume in its order (an antialiasing bake's, `Self::bake_rows_jittered_with`): all or
    /// nothing (design §12.11 item 4.5), Err naming a volume that has none.
    pub fn cloud_records_for(&self, width: usize, mode: cloud_volume_gpu::GpuMode, jitter: [f32; 2], records: &[std::sync::Arc<cloud_volume_gpu::GpuRecord>]) -> Result<Vec<std::sync::Arc<cloud_volume_gpu::GpuRecord>>, String> {
        match self.clouds_env().cloud_stack.as_ref() {
            Some(stack) => stack.gpu_records_for(width, mode, jitter, records),
            None => Err("the map has no cloud stack".to_string()),
        }
    }

    /// [`Self::cloud_ask_in`] with nothing resident, its records made (test support: the GPU crate's tests ask at 1024).
    #[doc(hidden)]
    pub fn cloud_ask_at(&self, width: usize, mode: cloud_volume_gpu::GpuMode) -> Option<cloud_volume_gpu::CloudAsk> {
        let mut ask = self.cloud_ask_in(width, mode, &|_| false)?;
        ask.make_records().ok()?;
        Some(ask)
    }

    /// Attaches the GPU's records of [`Self::cloud_ask`]'s volumes at `width` (design §12.3): a bake `width` wide then
    /// reads each volume's march from them. All or nothing (design §12.11 item 4.5): Err where one is missing, and the
    /// map then marches every volume on the CPU.
    pub fn attach_cloud_records(&mut self, width: usize, records: &[std::sync::Arc<cloud_volume_gpu::GpuRecord>]) -> Result<(), String> {
        self.attach_cloud_records_in(width, cloud_volume_gpu::EXPORT_MODE, records)
    }

    /// [`Self::attach_cloud_records`] of records marched in `mode` (the preview's, `Env::cloud_ask_in`). Records of the
    /// export mode's march draw the GPU's own look (design §12.12 item 2), which the CPU's march, on which `Env::new`
    /// measured the light the clouds let down, is not: the same cloud (the dome's looks' mean opacity by band of
    /// elevation within 0.08, what the sun's disc passes within 0.03) lit by another law (the export shaders' sun, dome,
    /// open side and bounce), so that light is measured again on them (`measure_drawn_light`).
    /// Under a closed Nimbostratus, sun 30 degrees up, the CPU's deck lit by its open side and its far haze put 1.6 times
    /// the drawn irradiance on the ground, b/r 1.30 against 0.99. Records of the CPU mode are the CPU's own march, which
    /// `Env::new` measured: nothing is measured again.
    pub fn attach_cloud_records_in(&mut self, width: usize, mode: cloud_volume_gpu::GpuMode, records: &[std::sync::Arc<cloud_volume_gpu::GpuRecord>]) -> Result<(), String> {
        self.attach_cloud_records_par(width, mode, records, &|| false, &caster::serial_rows)
    }

    /// [`Self::attach_cloud_records_in`] with a studio's room (and its casters' bloom) built again by `run`'s rows,
    /// polling `cancelled`, as [`Self::with_floor_par`] spreads its own: when it stopped (or the runner skipped a row)
    /// the room is left half built and the map must be dropped, so a caller checks its token after it.
    pub fn attach_cloud_records_par(
        &mut self,
        width: usize,
        mode: cloud_volume_gpu::GpuMode,
        records: &[std::sync::Arc<cloud_volume_gpu::GpuRecord>],
        cancelled: &dyn Fn() -> bool,
        run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)),
    ) -> Result<(), String> {
        // A studio's clouds are its outside's: they take the records, and the room's daylight is read again from the
        // outside as the map now draws it (`relight_room`). Records of the CPU mode are the CPU's own march, which the
        // room was lit by when the map was made: nothing is built again.
        if self.cloud_stack.is_none() {
            if let Some(outside) = self.window_sky.as_mut() {
                outside.attach_cloud_records_in(width, mode, records)?;
                if mode != cloud_volume_gpu::GpuMode::Cpu {
                    self.relight_room(width, cancelled, run);
                }
                return Ok(());
            }
        }
        match self.cloud_stack.as_mut() {
            Some(stack) => stack.attach_gpu_records(width, mode, records)?,
            None => return Err("the map has no cloud stack".to_string()),
        }
        if mode != cloud_volume_gpu::GpuMode::Cpu {
            self.measure_drawn_light(width);
        }
        Ok(())
    }

    /// The light under the clouds measured again as a bake `width` wide draws the sky (its texel's lookups read the
    /// records attached at that width), and what was built on it: the floor's light and, with planes attached, their
    /// hand-over (`measure_floor_match`); with a skyline, the skirt held to the ground the gain lights. The sun's and
    /// the moon's covers stay the drawn discs' (`disc_covers`: the map draws a disc through the volume's own opacity,
    /// as the key takes it). 256 lookups that read the records, and the skirt's 384 of the ground with a skyline.
    /// The skyline's light is read from then on as the map draws the sky too (`skyline_light`, `drawn_light_width`).
    fn measure_drawn_light(&mut self, width: usize) {
        if self.atmo.is_none() {
            return;
        }
        self.drawn_light_width = Some(width);
        let moments = self.measure_cover_light(Sampling { bare: true, texel: std::f32::consts::TAU / width.max(2) as f32, ..Sampling::default() });
        if self.floor.is_some() {
            self.measure_floor_light(moments);
            if let Some(planes) = self.floor_planes.clone() {
                self.floor_match = self.measure_floor_match(&planes);
            }
        }
        if let Some((band, turn)) = self.skyline.clone() {
            self.city_skirt = Some(self.skirt_for(&band, turn));
        }
        self.relight_foliage();
    }

    /// What `light_foliage` made of this map's sky for the ground under its mesh scene, made again on the sky as a bake
    /// draws it once the GPU's records are attached (`measure_drawn_light`): the aureole's share and the things' own
    /// light (`mesh_glow`) were read from `Env::new`'s march of the clouds, while the mesh pass lights the things under
    /// the drawn one. The sun maps and the sky grid stay (they hold the scene, not the sky); while it reads the sky the
    /// floor is as `light_foliage` found it, without them. 176 lookups that read the records; nothing without a scene.
    fn relight_foliage(&mut self) {
        let lit = self.floor.as_ref().filter(|floor| floor.takes_mesh_shadows()).and_then(|floor| floor.meshes()).is_some_and(|scene| !scene.instances().is_empty());
        if !lit {
            return;
        }
        let none = [Vec3f::default(); mesh_light::GLOW_BANDS];
        let (sun, sky) = self.floor.as_ref().map_or((None, None), |floor| floor.mesh_light());
        self.floor = self.floor.take().map(|floor| floor.with_aureole(0.0).with_mesh_light(None, None, none));
        let aureole = self.aureole_share();
        let glow = sun.as_deref().map_or(none, |sun| self.mesh_glow(sun));
        self.floor = self.floor.take().map(|floor| floor.with_aureole(aureole).with_mesh_light(sun, sky, glow));
    }

    /// This map for clouds the CPU marches after all, where its build left them to the GPU (`BakeIntent::clouds_on_gpu`)
    /// and no records came (the GPU failed, stalled, or compiles their shader under a held bake; they did not fit; the
    /// ask was never made): the sun-depth grids its build left unfilled are filled, the rows spread by `run`, polling
    /// `cancelled`, and what `new_for_bake_par` measured on the CPU's march and left (the light under the clouds, and the
    /// skyline's skirt held to the ground it lights) is measured as it would have been, so it bakes the map of a build
    /// without the intent, bit for bit. Called before anything else reads its clouds on the CPU (the strip's light, the
    /// bake). A map that left nothing, or whose clouds march from the GPU's records, is returned unchanged. None when
    /// `cancelled` stopped the fill.
    pub fn with_clouds_on_cpu_par(mut self, cancelled: &dyn Fn() -> bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Env> {
        if !self.clouds_deferred || self.has_cloud_records() {
            return Some(self);
        }
        if let Some(stack) = &self.cloud_stack {
            stack.fill_sun_levels(cancelled, run).ok()?;
        }
        self.clouds_deferred = false;
        // (a covered map, its stack built, so no image is its whole base; no floor and no wet ground, which fill at the
        // build: `new_for_bake_par`'s measurement alone, then the skirt it was built after)
        self.measure_cover_light(Sampling { bare: true, ..Sampling::default() });
        if let Some((band, turn)) = self.skyline.clone() {
            self.city_skirt = Some(self.skirt_for(&band, turn));
        }
        Some(self)
    }

    /// Its cloud stack, when it has one (test support: the GPU crate's tests march its volumes on the CPU).
    #[doc(hidden)]
    pub fn cloud_stack(&self) -> Option<&cloud_stack::CloudStack> {
        self.clouds_env().cloud_stack.as_ref()
    }

    /// Whether every cloud volume of this map marches from the GPU's records.
    pub fn has_cloud_records(&self) -> bool {
        self.clouds_env().cloud_stack.as_ref().is_some_and(|stack| stack.has_gpu_records())
    }

    /// The width of the GPU's records the light under the clouds was measured on (`attach_cloud_records_in`), which
    /// `skyline_light` then reads the sky at: that light is that width's alone. None where the light is `Env::new`'s.
    pub fn drawn_light_width(&self) -> Option<usize> {
        self.clouds_env().drawn_light_width
    }

    /// The Env whose clouds this map draws: its own, or in Studio mode its outside's (`window_sky`: a hybrid's outdoor
    /// scene, the sky a window shows), whose cloud volumes the GPU marches as a sky's are (`cloud_ask_in`,
    /// `attach_cloud_records_in`). Without the records a studio's outside marched them on the CPU, another law (under
    /// a Stratocumulus, sun 40 degrees up, the deck three times as bright as the map of the same sky, its gaps ragged),
    /// which lit the room through its open sides as brightly.
    fn clouds_env(&self) -> &Env {
        match &self.window_sky {
            Some(outside) if self.cloud_stack.is_none() => outside,
            _ => self,
        }
    }

    /// A studio's room built again under its outside as a bake `width` wide draws it, once the outside's cloud volumes
    /// read the GPU's records of that width (`attach_cloud_records_in`): the daylight through its open sides and
    /// windows, its bounce and its floor's mirror of the outside were read from the CPU's march when the map was made.
    /// What was read from the room or the outside before is read again, as [`Self::with_floor_par`] does: the casters'
    /// bloom (what stands behind a caster is the outside and the room's light) is rastered again, and the key is
    /// measured again on the next ask. One build of the room, its rows spread by `run`, polling `cancelled`; only for
    /// a studio whose outside has cloud volumes. Stopped, it leaves the room half built: the caller drops the map.
    fn relight_room(&mut self, width: usize, cancelled: &dyn Fn() -> bool, run: caster::RowRunner) {
        let Some(room) = self.params.studio.room.clone().filter(|_| self.params.mode() == Mode::Studio) else {
            return;
        };
        let at = Sampling::bake(width, None);
        self.room_width = width;
        if !build_room_under(&mut self.studio, &room, self.window_sky.as_deref_mut(), at, self.ground_slot.as_ref(), cancelled, run) {
            return;
        }
        if !self.studio.bloom_casters().is_empty() {
            self.studio.clear_caster_blooms();
            if !self.build_caster_bloom(self.bloom_width, cancelled, run) {
                return;
            }
        }
        self.measured_key = OnceLock::new();
    }

    /// This map with `scene` standing on its floor (mesh_scene.rs): its shadows and the sky it hides fall on the
    /// floor's ground in every bake (`floor::FloorModel::cast_on_ground`), the guardrail and its grass take its shadow,
    /// and [`Self::meshes_over`] draws it over a bake. A map without a floor has nothing for it to stand on and is
    /// returned unchanged.
    pub fn with_meshes(mut self, scene: std::sync::Arc<mesh_scene::MeshScene>) -> Env {
        self.floor = self.floor.take().map(|floor| floor.with_meshes(Some(scene)));
        let _ = self.light_foliage(false, &|n, f| (0..n).for_each(f), &|| false);
        self
    }

    /// What the floor needs to shade the ground under its mesh scene, once this map's sky and key are made (the bake's
    /// Env builds it last, `new_for_bake_par`; `with_meshes` when a scene is set on a built one): the share of the sky
    /// round the key a thing hides with it (`aureole_share`), the scene seen from the key (`MeshScene::sun_maps`, made
    /// again only when the key moves) and the sky it hides (`MeshScene::ground_sky`, made once a scene), over `run`'s
    /// workers; a `held` bake's sun maps and sky coarse (a drag of the sun makes them again at each step). Nothing
    /// without a scene or on a ground that takes no shadow from one (`FloorModel::takes_mesh_shadows`: nothing would
    /// read them); false once `cancelled` while it worked.
    fn light_foliage(&mut self, held: bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> bool {
        let Some(scene) = self.floor.as_ref().filter(|floor| floor.takes_mesh_shadows()).and_then(|floor| floor.meshes()).cloned() else { return true };
        if scene.instances().is_empty() {
            return true;
        }
        let aureole = self.aureole_share();
        let key = self.floor_light().and_then(|light| light.key_dir).map(vec);
        let sun = key.filter(|k| k.y > floor::KEY_LOWEST).and_then(|k| scene.sun_maps(k, held, run, cancelled));
        let sky = scene.ground_sky(held, run, cancelled);
        let glow = sun.as_deref().map_or([Vec3f::default(); mesh_light::GLOW_BANDS], |sun| self.mesh_glow(sun));
        self.floor = self.floor.take().map(|floor| floor.with_aureole(aureole).with_mesh_light(sun, sky, glow));
        !cancelled()
    }

    /// The light a mesh scene's things send down to the ground where they hide its sky, as a share of the sky they hide
    /// per band of the sky the ground hides (`mesh_light::SunMaps::glow`), under this map's light as the mesh pass takes it (`Self::mesh_layer`): the key at
    /// normal incidence, and the sky and the ground the map draws, on a face turned up and one turned down (AUREOLE_LOOKS
    /// cosine-spread looks at each half, the key's disc and glow left out, as the pass's table of them leaves them out).
    fn mesh_glow(&self, sun: &mesh_light::SunMaps) -> [Vec3f; mesh_light::GLOW_BANDS] {
        let lit = &self.floor_lit;
        let k = sun.key();
        // (the key as the clouds let it through, as the pass lights the things by it)
        let cover = self.key_through_cover();
        let key_light = if lit.sun_key { Some(lit.sun) } else { lit.moon_key }.map_or(Vec3f::default(), |e| e * self.scale);
        let key_light = vec3f(key_light.x * cover.x, key_light.y * cover.y, key_light.z * cover.z);
        let discs = self.sky_discs();
        let reach = if lit.sun_key { discs.sun.map(|sun| sun.radius * (1.0 + 0.5 * sun.softness)) } else { discs.moon.map(|moon| moon.tan_radius.atan()) };
        let off = reach.unwrap_or(0.0).max(3.0 * floor::KEY_DISC).cos();
        let seen = |d: Vec3f| (d.dot(k) <= off).then(|| self.radiance(rotate_y(d, self.params.rotation_deg)));
        let half = |down: bool| {
            let mut e = Vec3f::default();
            for i in 0..AUREOLE_LOOKS {
                let q = i as f32 + 0.5;
                let r = (q / AUREOLE_LOOKS as f32).sqrt();
                let a = q * 2.399_963;
                let y = (1.0 - r * r).max(0.0).sqrt();
                if let Some(l) = seen(vec3f(r * a.cos(), if down { -y } else { y }, r * a.sin())) {
                    e += l;
                }
            }
            e * (std::f32::consts::PI / AUREOLE_LOOKS as f32)
        };
        sun.glow(key_light, half(false), half(true), &seen)
    }

    /// The share of the sky's light on level ground (by luminance) that comes from within `floor::AUREOLE_DEG` of the
    /// key, its drawn disc and glow left out: AUREOLE_LOOKS cosine-spread looks at the map's sky. None of it without a
    /// key over the horizon.
    fn aureole_share(&self) -> f32 {
        let Some(k) = self.floor_light().and_then(|light| light.key_dir).map(vec).filter(|k| k.y > 0.0) else { return 0.0 };
        let discs = self.sky_discs();
        let reach = discs.sun.map_or(0.0, |sun| sun.radius * (1.0 + 0.5 * sun.softness)).max(3.0 * floor::KEY_DISC);
        let (off, near) = (reach.cos(), floor::AUREOLE_DEG.to_radians().cos());
        let (mut all, mut round) = (0.0f32, 0.0f32);
        for i in 0..AUREOLE_LOOKS {
            let q = i as f32 + 0.5;
            let r = (q / AUREOLE_LOOKS as f32).sqrt();
            let a = q * 2.399_963;
            let d = vec3f(r * a.cos(), (1.0 - r * r).max(0.0).sqrt(), r * a.sin());
            let c = d.dot(k);
            if c > off {
                continue;
            }
            let l = self.radiance(rotate_y(d, self.params.rotation_deg));
            let y = 0.2126 * l.x + 0.7152 * l.y + 0.0722 * l.z;
            all += y;
            if c > near {
                round += y;
            }
        }
        if all > 0.0 { round / all } else { 0.0 }
    }

    /// Whether a mesh scene stands on this map's floor ([`Self::with_meshes`]).
    pub fn has_meshes(&self) -> bool {
        self.floor.as_ref().is_some_and(|floor| floor.meshes().is_some_and(|scene| !scene.is_empty()))
    }

    /// What the mesh scene standing on the floor ([`Self::with_meshes`]) lays over `map`, this Env's bake at its width
    /// ([`Self::bake_par`], or an antialiasing pass's mean), lit by this map's own key and sky (mesh_pass.rs): only the
    /// texels its instances and lines cover are traced, their rows spread by `run` as a bake's are, and stopped where
    /// the guardrail, a street lamp or the skyline's strip stands nearer. The map is only read; the layer is laid by
    /// the caller (`MeshLayer::lay`, and `MeshLayer::lay_shown` over the map split for the viewer). None without a
    /// scene and once `cancelled`.
    pub fn mesh_layer(&self, map: &EnvMap, quality: mesh_pass::MeshQuality, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(mesh_pass::MeshLayer, mesh_pass::MeshPassStats)> {
        let (stats, layer) = self.with_mesh_light(map, |scene, light| mesh_pass::draw(scene, light, map, quality, run, cancelled))?;
        layer.map(|layer| (self.candles_over_meshes(layer), stats))
    }

    /// [`Self::mesh_layer`] at a quality that takes one in `every` of its shaded looks (`MeshQuality::QUICK`), with what
    /// it looked at and shaded (`mesh_pass::draw_keeping`), for [`Self::mesh_layer_rest`] over the same map.
    pub fn mesh_layer_keeping(&self, map: &EnvMap, quality: mesh_pass::MeshQuality, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(mesh_pass::MeshLayer, mesh_pass::MeshLooks, mesh_pass::MeshPassStats)> {
        let (stats, drawn) = self.with_mesh_light(map, |scene, light| mesh_pass::draw_keeping(scene, light, map, quality, run, cancelled))?;
        drawn.map(|(layer, looks)| (self.candles_over_meshes(layer), looks, stats))
    }

    /// The layer [`Self::mesh_layer`] draws over `map` with every shaded look of the quality `looks` was kept at, from
    /// those looks ([`Self::mesh_layer_keeping`] over the same map: `mesh_pass::draw_rest`), the same layer without
    /// looking at the scene again.
    pub fn mesh_layer_rest(&self, map: &EnvMap, looks: &mesh_pass::MeshLooks, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(mesh_pass::MeshLayer, mesh_pass::MeshPassStats)> {
        let (stats, layer) = self.with_mesh_light(map, |scene, light| mesh_pass::draw_rest(scene, light, map, looks, run, cancelled))?;
        layer.map(|layer| (self.candles_over_meshes(layer), stats))
    }

    /// The candle lights standing on a mesh scene's faces (a yacht's table, `Studio::candles_over`) drawn over the layer
    /// again: the bake drew them over the map's own ground, and the layer laid the faces over them. Each covered texel
    /// takes `lit (1 - cover) + own (1 - keep)`: laid over a map that already holds the candles over its ground, that is
    /// the candles over the layer's faces and the map's share alike; but where a face stands nearer along the look than
    /// the candles (`Studio::candles_nearest`), which hides them. The layer as it was without candle lights.
    fn candles_over_meshes(&self, mut layer: mesh_pass::MeshLayer) -> mesh_pass::MeshLayer {
        if !self.studio.has_candles() {
            return layer;
        }
        let w = layer.width();
        let h = (w / 2).max(1);
        let texel = std::f32::consts::PI / h as f32;
        let studio = &self.studio;
        let scene = self.floor.as_ref().and_then(|floor| floor.meshes());
        let turn = self.params.rotation_deg;
        layer.redraw(&|i, lit, keep| {
            let (x, y) = (i as usize % w, i as usize / w);
            // (the map's texel turned back into the map's own frame, where the candles and the meshes stand)
            let d = rotate_y(vec(ibl::equirect_uv_to_dir([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32])), -turn);
            if let Some((own, cover)) = studio.candles_over(d, texel) {
                if let (Some(scene), Some(near)) = (scene, studio.candles_nearest(d)) {
                    if scene.hit(Vec3f::default(), d, near).is_some() {
                        return;
                    }
                }
                let own = [own.x, own.y, own.z];
                for k in 0..3 {
                    lit[k] = lit[k] * (1.0 - cover) + own[k] * (1.0 - *keep);
                }
            }
        });
        layer
    }

    /// `draw` handed the mesh scene standing on the floor and the light it is drawn under over `map` (this map's own key
    /// and sky, the floor's casters, relief, air and lamps: [`Self::mesh_layer`]); None without a scene.
    fn with_mesh_light<R>(&self, map: &EnvMap, draw: impl FnOnce(&mesh_scene::MeshScene, &mesh_pass::MeshLight) -> R) -> Option<R> {
        let floor = self.floor.as_ref()?;
        let scene = floor.meshes()?;
        let lit = &self.floor_lit;
        // the key the floor's planes are lit by, and its light at normal incidence (the map's exposure in), as the
        // clouds let it through, as the ground round the things takes it (`under_cover`): a cloud over the sun dims both
        let cover = self.key_through_cover();
        let key = self.floor_light().and_then(|light| light.key_dir).map(vec).and_then(|k| {
            let e = if lit.sun_key { Some(lit.sun) } else { lit.moon_key };
            e.map(|e| (k, vec3f(e.x * cover.x, e.y * cover.y, e.z * cover.z) * self.scale))
        });
        // how far round the key the map draws its disc and its glow (as the viewer's split takes it)
        let discs = self.sky_discs();
        let key_reach = if lit.sun_key { discs.sun.map(|sun| sun.radius * (1.0 + 0.5 * sun.softness)) } else { discs.moon.map(|moon| moon.tan_radius.atan()) };
        let key_reach = key_reach.unwrap_or(0.0).max(3.0 * floor::KEY_DISC);
        let scale = self.scale;
        let shell = self.room_shell.as_ref();
        let blocked = |p: Vec3f, to: Vec3f| floor.casters_block(p, to) || shell.is_some_and(|shell| shell.blocks(p, to));
        let nearer = |d: Vec3f, t: f32| floor.caster_before(d, t);
        // the ground's own relief and plants in front of a point low enough for them to reach (no kind's relief stands
        // RELIEF_OVER_EYE_M over the flat ground): what the planes' surface (their distance, where they hold the look)
        // hides of it (`FloorPlanes::ground_hides`: all or none, but blended through the texels along a brow's line),
        // and of the rest the share the plants there hide, through the tufts' height over the point
        // (`FloorModel::canopy_at`) along the look's run in them, at CANOPY_DENSITY
        let eye = floor.eye_m();
        let planes = self.floor_planes.as_deref();
        // (a Beach's foredune may rise to the eye: `FloorModel::relief_over_m`)
        let over_most = floor.relief_over_m(RELIEF_OVER_EYE_M);
        let hides = |d: Vec3f, t: f32| -> f32 {
            let over = d.y * t + eye;
            if !(d.y < 0.0) || over > over_most {
                return 0.0;
            }
            let ground = planes.and_then(|planes| planes.ground_hides(d, t, eye / -d.y)).unwrap_or(0.0);
            if ground >= 1.0 {
                return 1.0;
            }
            let tall = floor.canopy_at(d.x * t, d.z * t);
            let plants = if tall > 0.0 && over < tall { 1.0 - (-CANOPY_DENSITY * (tall - over.max(0.0)) / -d.y).exp() } else { 0.0 };
            1.0 - (1.0 - ground) * (1.0 - plants)
        };
        // the air in front of a thing as in front of the ground at its distance, the bake's own lookups
        let at = Sampling::bake(map.width, None);
        let ring = self.horizon_ring(at);
        let at = Sampling { horizon: ring.as_deref(), ..at };
        let air = |d: Vec3f, dist: f32| self.air_seen(d, dist, at);
        // (the strip's surfaces stand where its distance plane says, where it covers at least half the look)
        let behind = |d: Vec3f| match self.city_far_at(d) {
            Some((s, Some(far), _)) if s[3] >= 0.5 => far,
            _ => f32::INFINITY,
        };
        // (and the candle lights' flames, where some stand among the meshes: a yacht's tea lights on its table)
        let flames = self.studio.candle_flames();
        // (and a yacht's roof lamps, each through the scene to its lens: `FloorModel::roof_irradiance`)
        let roof = floor.roof_lamps_lit();
        let lamps = |p: Vec3f, n: Vec3f| {
            let e = if roof { (floor.lamp_irradiance(p, n) + floor.roof_irradiance(p, n, &|from, to, reach| scene.blocks(from, to, reach))) * scale } else { floor.lamp_irradiance(p, n) * scale };
            if flames.is_empty() { e } else { e + candle_irradiance(&flames, p, n) }
        };
        let emit = |at: &mesh_scene::SurfacePoint| floor.deck_glow(at) * scale;
        let light = mesh_pass::MeshLight {
            key,
            disc: floor::KEY_DISC,
            key_reach,
            // (the deepest the ground's relief lies: a look runs on past the flat ground to a dune's hollow, and the
            // planes' relief stops it where it stands, `hides`)
            eye: floor.eye_m() + floor.relief_below_m(),
            ground: true,
            rotation_deg: self.params.rotation_deg,
            blocked: &blocked,
            nearer: &nearer,
            behind: &behind,
            lamps: &lamps,
            emit: &emit,
            // (a yacht's deck: its roofs and glass doors mirror the deck, not the sky behind them)
            mirror_faces: floor.has_deck(),
            air: &air,
            hides: &hides,
            // (the ground's sun maps, when made for this key)
            sun: floor.sun_maps().filter(|sun| key.is_some_and(|(k, _)| sun.key().dot(k) > 1.0 - 1.0e-6)),
            looks_key: Some(self.mesh_looks_key()),
        };
        Some(draw(scene, &light))
    }

    /// What the mesh pass's looks from the camera read of this map besides its mesh scene, the map's size and turn and
    /// the quality (`mesh_pass::MeshLight::looks_key`): the floor's settings (its casters, relief, plants, eye and the
    /// ground the things stand on), the floor's planes as attached (their size, top, eye and reach: they are rendered
    /// from those settings), and the skyline's settings, its strip's distance plane as attached and whether it gives way
    /// to the floor (where `city_far_at` stands the strip's far surfaces), and whether the weather snows on the floor
    /// (not in its settings, but the planes are rendered under it). A change that leaves all of it (the haze, the
    /// clouds, the sky, the exposure) keeps the key, so the pass shades the looks the last one cast. A few hashes a pass:
    /// the strip's distance plane is read once.
    fn mesh_looks_key(&self) -> u64 {
        use makepad_draw::makepad_micro_serde::SerJson;
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.params.floor.as_ref().map(|floor| floor.serialize_json()).hash(&mut h);
        // (the weather's snow is not in the floor's settings, but the planes are rendered under it: a frozen lake,
        // blades and relief under the snow)
        self.floor.as_ref().map(|floor| (floor.eye_m().to_bits(), floor.snowed())).hash(&mut h);
        self.floor_planes.as_deref().map(|planes| planes.looks_key()).hash(&mut h);
        self.params.skyline.as_ref().map(|skyline| skyline.serialize_json()).hash(&mut h);
        if let Some((band, turn)) = self.skyline.as_ref() {
            (band.w, band.h, turn.to_bits(), band.dist.len()).hash(&mut h);
            for d in &band.dist {
                d.to_bits().hash(&mut h);
            }
        }
        (self.city_skirt.is_some(), self.gives_way()).hash(&mut h);
        h.finish()
    }

    /// What the air between the eye and a thing `dist` metres off along `d` (the map's own frame) makes of its light, as
    /// it makes of the ground's that far off in `d`'s azimuth, so a thing fades into the haze as the ground round its
    /// foot does: the share of its light kept (per channel) and the light the air adds (the map's exposure in). The
    /// ground side's chain (the ground seen through the air, `Atmosphere::sky_over_at`; the clouds' relighting of it,
    /// `under_clouds` and `weather::relit_ground`; the weather's veil) is affine in the ground's light, so it is worked
    /// out for a black and a white ground. Without a viewer height the ground's haze is the older blend by how far
    /// below level it is seen, not by its distance: a thing then takes the lighter of the blend at its distance's
    /// ground and the blend at its own look's angle (above level as far below), so its foot fades as the ground round
    /// it while its top, seen high over the horizon, keeps its own colour. All kept and none added without an
    /// atmosphere or a floor. Only the air's part of that chain is the thing's: the ground behind the air takes the light
    /// on the ground under the clouds (`ground_gain`), but a thing is lit by the light the clouds let through already
    /// (the key through the cover, the drawn sky), so its light takes the chain with a gain of 1. (Taken with the
    /// ground's gain, a palm under a cloud over the sun kept a third of its light at any distance: the covered sun's
    /// dimming came twice.)
    fn air_seen(&self, d: Vec3f, dist: f32, at: Sampling) -> (Vec3f, Vec3f) {
        let none = (Vec3f::all(1.0), Vec3f::default());
        let (Some(atmo), Some(floor)) = (&self.atmo, &self.floor) else { return none };
        if !(dist > 0.0 && dist.is_finite()) {
            return none;
        }
        // the ground point that far off in d's azimuth
        let level = (d.x * d.x + d.z * d.z).sqrt();
        let (ax, az) = if level > 1.0e-6 { (d.x / level, d.z / level) } else { (1.0, 0.0) };
        let s = (floor.eye_m() / dist).min(1.0);
        // the older blend thins as the ground is seen steeper: the steeper of the two angles is the lighter haze
        let s = if atmo.viewer_height().is_some() { s } else { (d.y.abs() / (level * level + d.y * d.y).sqrt().max(1.0e-6)).clamp(s, 1.0) };
        let c = (1.0 - s * s).sqrt();
        let g = vec3f(ax * c, -s, az * c);
        let here = self.floor_at(g, at);
        let keep = here.as_ref().map_or(1.0, |here| here.keep(floor.kind()));
        let one = Vec3f::all(1.0);
        let relit = |c: Vec3f| weather::relit_ground(g, self.under_clouds(g, c, atmo, at, here.as_ref(), one), one);
        let veiled = |c: Vec3f| match &self.weather {
            Some(weather) => weather.veil_at(g, c, self.weather_sun, self.dome, at.texel),
            None => c,
        };
        let (black, white) = match atmo.viewer_height() {
            // From a viewer height the clouds relight the air's parts and pass the ground's through by the gain, 1 here
            // (`weather::aerial_relit`), so the chain is taken whole.
            Some(_) => (veiled(relit(atmo.sky_over_at(g, Vec3f::default(), keep, dist))), veiled(relit(atmo.sky_over_at(g, one, keep, dist)))),
            // Without one a modern stack relights the whole ground side by the stack's horizon light over the clear
            // sky's (`weather::haze_relit`), the ground behind the haze too: only the air's light takes it, the thing's
            // own light passes through the air as the clear air passes it. (Taken whole, a thing seen within three
            // degrees of level took the stack's horizon light on its own light, the cover's dimming twice.)
            None => {
                let air = atmo.sky_over_at(g, Vec3f::default(), keep, dist);
                let through = atmo.sky_over_at(g, one, keep, dist) - air;
                let air = relit(air);
                (veiled(air), veiled(air + through))
            }
        };
        (white - black, black * self.scale)
    }

    /// [`Self::mesh_layer`] laid over `map` (its colour; `cancelled`, it is left as it was). Nothing without a scene.
    pub fn meshes_over(&self, map: &mut EnvMap, quality: mesh_pass::MeshQuality, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> mesh_pass::MeshPassStats {
        match self.mesh_layer(map, quality, run, cancelled) {
            Some((layer, stats)) => {
                layer.lay(&mut map.data);
                stats
            }
            None => mesh_pass::MeshPassStats::default(),
        }
    }

    /// The floor's far model (None without a floor): its kind's recipe and its mean material for the GPU's ask
    /// (`FloorModel::recipe`, `FloorModel::mean_albedo`), its eye and its reach.
    pub fn floor_model(&self) -> Option<&floor::FloorModel> {
        // a hybrid studio's ground is its outside's (seen from the room's camera height)
        self.floor.as_ref().or_else(|| self.window_sky.as_ref().filter(|_| self.params.is_hybrid()).and_then(|outside| outside.floor.as_ref()))
    }

    /// True when this map draws a floor (Sky mode, its block on, no image the whole base; or a hybrid studio's
    /// outside, its ground).
    pub fn has_floor(&self) -> bool {
        self.floor_model().is_some()
    }

    /// This map with the floor's planes attached (plan hdri-8 §4.3), as the app hands them over after rendering
    /// what [`Self::floor_light`] asked for: the floor within their reach is composed from them, its far model beyond.
    /// Nothing slow is built: the planes are set and, when casters bloom, their bloom is rastered again (at the width
    /// the map was built for) and the key is measured again on the next ask, as [`Self::with_skyline_par`] does. A
    /// map without a floor is returned unchanged. The order of this and `with_skyline_par` does not matter. The
    /// casters' rows are spread by `run`, polling `cancelled`: None when it stopped.
    pub fn with_floor_par(mut self, planes: std::sync::Arc<floor::FloorPlanes>, cancelled: &dyn Fn() -> bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Env> {
        // A hybrid studio's ground is its outside's: the outside composes them, and a room standing on the ground
        // reads them through its slot.
        if let Some(slot) = &self.ground_slot {
            *slot.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(planes.clone());
        }
        if let Some(outside) = self.window_sky.take() {
            self.window_sky = Some(Box::new((*outside).with_floor_par(planes.clone(), cancelled, run)?));
        }
        if self.floor.is_none() {
            return Some(self);
        }
        // (a pitch's far ground leaves the wear the planes' mown turf draws to them, by the reach they were drawn with)
        self.floor = self.floor.take().map(|floor| floor.with_planes_reach(planes.reach()));
        self.floor_match = self.measure_floor_match(&planes);
        self.floor_planes = Some(planes);
        self.held_mirror = None;
        self.lobe_sky = MirrorSky::lazy(MIRROR_LOBE_W);
        self.drop_runway_mirror();
        if !self.studio.bloom_casters().is_empty() {
            self.studio.clear_caster_blooms();
            if !self.build_caster_bloom(self.bloom_width, cancelled, run) {
                return None;
            }
            self.measured_key = OnceLock::new();
        }
        Some(self)
    }

    /// The far ground's hand-over from `planes` (`floor::FloorMatch`): the planes' lit ground (day, as `floor_ground`
    /// composes it) against the far model's just inside their reach (theirs, else the floor's). None for a floor whose
    /// planes meet its far model elsewhere (a Mountain's and Sand's at the coarse reach) or whose ground there is not
    /// its far ground (a Lake's beach): `FloorModel::hands_over_at_reach`.
    fn measure_floor_match(&self, planes: &floor::FloorPlanes) -> Option<floor::FloorMatch> {
        let (floor, atmo) = (self.floor.as_ref()?, self.atmo.as_ref()?);
        if !floor.hands_over_at_reach() {
            return None;
        }
        let reach = if planes.reach() > 0.0 { planes.reach() } else { floor.reach_m() };
        let texel = std::f32::consts::TAU / planes.width() as f32;
        let lit = &self.floor_lit;
        let near = |d: Vec3f, t: &floor::FloorTexel| {
            let ground = floor.sample(d, texel);
            let (bounce, _) = lit.bounce(t.normal, ground.albedo * (1.0 - ground.water));
            ground.pitched_near(vec(t.albedo)) * (lit.day(t.normal, t.key) + bounce) * (1.0 / std::f32::consts::PI)
        };
        let far = |d: Vec3f| atmo.ground_radiance(floor.sample(d, texel).albedo);
        // a road's asphalt takes its own ratio over the whole turn (the road bends away from its azimuths at R)
        let road = |d: Vec3f| floor.road_share(d, texel);
        let material: Option<&dyn Fn(Vec3f) -> f32> = if floor.kind() == FloorKind::Road { Some(&road) } else { None };
        floor::FloorMatch::measure(planes, reach, floor.seed(), &near, &far, material).map(|m| m.standing(floor.standing_m(), planes.eye_m()))
    }

    /// [`Self::with_floor_par`] on this thread.
    pub fn with_floor(self, planes: std::sync::Arc<floor::FloorPlanes>) -> Env {
        self.with_floor_par(planes, &|| false, &caster::serial_rows).expect("a bloom nothing cancels is built")
    }

    /// The light the weather's veil gets from the sky above it (B17's fix
    /// round): the solid-angle mean of the dry sky over the upper hemisphere,
    /// as this map draws it, without the discs and the stars (the sun reaches
    /// the veil on its own, through the cover, as `weather_sun`). On a fair
    /// sky this is the open dome's mean (`cloud_ambient`) to within the
    /// sampling; under a deck it is the light the deck passes down, its sunlit
    /// undersides and the kind's cloud light included, so the fog and the rain
    /// haze are lit as the clouds above them are. Eight rows equally spaced in
    /// the sine of the elevation (equal solid angles) of 32 directions each,
    /// every other row turned by half a column; a volume is marched along each.
    /// The same directions give the light the dome puts on the ground (D7),
    /// and the light the open sky put there (its clouds left out), so the two
    /// differ by the cover alone.
    fn dome_light(&self) -> Dome {
        self.dome_light_at(Sampling { bare: true, ..Sampling::default() })
    }

    /// The light the cover lets down, measured on the dome as the lookups `at` draw it (`dome_light_at`): the weather's
    /// veil's (`dome`), the ground's gain (`measure_ground_gain`) and, from a viewer height, how the air below is relit
    /// (`measure_air_relight`). Returns the dome's moments, which light the floor (`measure_floor_light`).
    fn measure_cover_light(&mut self, at: Sampling) -> [Vec3f; 4] {
        let dome = self.dome_light_at(at);
        self.dome = dome.mean;
        self.ground_gain = self.measure_ground_gain(&dome);
        self.air_relight = self.measure_air_relight(&dome);
        dome.moments
    }

    /// [`Self::dome_light`] with the lookups `at` (`bare`): `Env::new`'s look along each exact direction (a cloud volume
    /// marched on the CPU), or a bake's texel, whose lookups read the GPU's records attached at its width.
    fn dome_light_at(&self, at: Sampling) -> Dome {
        const ROWS: usize = DOME_ROWS;
        const COLUMNS: usize = DOME_COLUMNS;
        let Some(atmo) = &self.atmo else {
            return Dome::default();
        };
        let mut dome = Dome::default();
        // Each direction stands for an equal share of the hemisphere's 2 pi.
        let share = std::f32::consts::TAU / (ROWS * COLUMNS) as f32;
        // A slab's droplets put a peak some 2 degrees wide round the sun (cloud_light::droplet_phase), where the looks
        // stand 11 degrees apart: one look near the sun read the peak as the light of its whole share of the dome (Rooftop
        // in the clouds' dome 1.35 times its light, its look 2.5 degrees off the sun 12 times its neighbours). A share
        // the peak reaches into (`dome_cell_near`: DOME_SUN_REACH_DEG round the sun, however high it stands) is the
        // mean over its own share of looks no further apart than DOME_SUN_STEP_DEG (`dome_cell`), the open sky's as well
        // as the drawn, each weighted by its own solid angle and sine.
        let sun_near = self.cloud_stack.as_ref().filter(|stack| stack.has_droplet_peak()).map(|_| atmo.disc_dir()).filter(|sun| sun.y > -DOME_SUN_REACH_DEG.to_radians().sin());
        // What sky_layers draws with no clouds, and without the points.
        let open_at = |d: Vec3f| {
            let open = atmo.sky(d) + self.night.as_ref().map_or(Vec3f::default(), |night| night.glow(d));
            // The aurora is in what the open sky puts on the ground too, so the cover's gain stays a cover ratio
            // (plan hdri-7 D9; the ground takes the aurora's light through `NightSky::ground_irradiance`).
            match &self.night {
                Some(night) if night.has_aurora() => open + night.aurora(d, aurora::AURORA_BARE_TEXEL),
                _ => open,
            }
        };
        for j in 0..ROWS {
            for i in 0..COLUMNS {
                let (d, sine) = dome_look(j, i);
                if let Some(cell) = sun_near.filter(|&sun| dome_cell_near(j, i, sun)).map(|_| dome_cell(j, i, |d| [self.sky_layers(d, atmo, None, at), open_at(d)])) {
                    let [drawn, open] = cell.mean;
                    dome.mean += drawn;
                    dome.open_mean += open;
                    dome.irradiance += cell.up[0] * share;
                    dome.open += cell.up[1] * share;
                    dome.moments[0] += drawn * share;
                    for k in 0..3 {
                        dome.moments[k + 1] += cell.toward[k] * share;
                    }
                    continue;
                }
                let drawn = self.sky_layers(d, atmo, None, at);
                let open = open_at(d);
                dome.mean += drawn;
                dome.open_mean += open;
                dome.irradiance += drawn * (sine * share);
                dome.open += open * (sine * share);
                dome.moments[0] += drawn * share;
                dome.moments[1] += drawn * (d.x * share);
                dome.moments[2] += drawn * (d.y * share);
                dome.moments[3] += drawn * (d.z * share);
            }
        }
        dome.mean *= 1.0 / (ROWS * COLUMNS) as f32;
        dome.open_mean *= 1.0 / (ROWS * COLUMNS) as f32;
        dome
    }

    /// The cover's gain on the ground's light (D7): what this map's sky puts
    /// on a level surface (the dome as drawn, `dome_light`, and the sun and
    /// the moon through the clouds) over what the clear sky put there, which
    /// the atmosphere and the night lit their ground with. So the ground under
    /// a closed deck is lit by the deck's light, not by the clear sky's sun,
    /// and a sky nothing covers leaves it exactly as it was. Per channel; 1
    /// where the clear sky put no light.
    fn measure_ground_gain(&self, dome: &Dome) -> Vec3f {
        let Some((lit, open)) = self.ground_light_under(dome) else {
            return Vec3f::all(1.0);
        };
        let gain = |lit: f32, open: f32| if open > 0.0 && lit.is_finite() { lit / open } else { 1.0 };
        vec3f(gain(lit.x, open.x), gain(lit.y, open.y), gain(lit.z, open.z))
    }

    /// The light on a level ground under this map's sky and under the clear sky (D7), whose ratio is the ground's gain
    /// (`measure_ground_gain`): the dome as drawn and the open one (`dome_light`), and the sun and the moon through the
    /// clouds and without them. None without an atmosphere.
    fn ground_light_under(&self, dome: &Dome) -> Option<(Vec3f, Vec3f)> {
        let atmo = self.atmo.as_ref()?;
        // (the sun's light arrives from where it is seen, as `Atmosphere::ground_light` takes it)
        let rise = atmo.disc_dir().y.max(0.0);
        let (moon, moon_through) = match &self.night {
            Some(night) => {
                // (over a built cloud stack, its cone mean over the moon's disc, measured at build)
                let through = night.moon_disc().map_or(1.0, |(dir, _)| match &self.disc_covers {
                    Some(covers) => covers.moon,
                    None => {
                        self.clouds.as_ref().map_or(1.0, |layer| 1.0 - layer.cover_toward(dir))
                            * self.volumetric.as_ref().map_or(1.0, |volume| volume.transmittance_toward(dir))
                    }
                });
                (night.moon_ground_irradiance(), through)
            }
            None => (Vec3f::default(), 1.0),
        };
        let open = dome.open + atmo.sun_irradiance() * rise + moon;
        let lit = dome.irradiance + self.weather_sun * rise + moon * moon_through;
        Some((lit, open))
    }

    /// How the cover relights the air a viewer at a height of its own sees below the horizon, per part of its light
    /// (`weather::AirRelight`). The sun's light that reaches it is the clouds' cover along the sun's disc, as the key
    /// and `weather_sun` take it. The multiple scattering is a scattering of the light round the air, the sky's from
    /// above and the lit ground's from below (Hillaire's isotropic source holds both: the sunlit ground's bounce is a
    /// third of it from 2000 m with the sun 30 degrees up), so it takes that light under the clouds over the clear
    /// sky's: the dome's mean radiance as drawn and the ground's radiance under the clouds (its albedo, the
    /// atmosphere's ground, times `ground_light_under`'s light over pi), over the open dome's mean on the same looks
    /// and the clear ground's. The dome's irradiance ratio alone (the deck's light on a level surface over the clear
    /// sky's, without the sun) relit it as if the clear air were lit by the blue sky only: 0.73 of the clear multiple
    /// scattering under a closed Nimbostratus from 2000 m where this is 0.34, reddened to half the blue. None without a
    /// viewer height, and where nothing covers the sky (every ratio exactly 1) and no cloud stack with a modern entry
    /// is drawn: that ground side stays as it was, bit for bit (`under_clouds` returns it). Under such a stack the
    /// ground side's band still takes the stack's light just above the horizon, which a cloud no look of the dome and
    /// no sample of the sun's disc meets can hold (a storm 100 km out, between the looks), so its ratios of exactly 1
    /// stay a relight: None sent it to `weather::haze_relit`, the ground side without a height, whose blend ran down
    /// toward the ground straight below and handed over to `c` 3 degrees down (from 2000 m, 0.58 of the clear ground
    /// side 2.9 degrees down across the sun, 0.21 toward it, then 1).
    fn measure_air_relight(&self, dome: &Dome) -> Option<weather::AirRelight> {
        let atmo = self.atmo.as_ref()?;
        atmo.viewer_height()?;
        let (lit, open) = self.ground_light_under(dome)?;
        let sunlit = self.disc_covers.as_ref().map_or(Vec3f::all(1.0), |covers| covers.sun);
        // the atmosphere's ground: the floor's mean albedo, else the ground colour the weather leaves (`Env::new`)
        let albedo = match &self.floor {
            Some(floor) => vec(floor.mean_albedo(30f32.to_radians())),
            None => vec(self.weather.as_ref().map_or(self.params.sky.atmosphere.ground_color, |weather| weather.ground_color())),
        };
        let round = |sky: Vec3f, ground: Vec3f| sky + albedo * ground * (1.0 / std::f32::consts::PI);
        let (under, clear) = (round(dome.mean, lit), round(dome.open_mean, open));
        let ratio = |a: f32, b: f32| if b > 0.0 && a.is_finite() { a / b } else { 1.0 };
        let diffuse = vec3f(ratio(under.x, clear.x), ratio(under.y, clear.y), ratio(under.z, clear.z));
        let one = Vec3f::all(1.0);
        let modern = self.cloud_stack.as_ref().is_some_and(|stack| !stack.all_classic());
        if sunlit == one && diffuse == one && self.ground_gain == one && !modern {
            return None;
        }
        Some(weather::AirRelight { sunlit, diffuse })
    }

    /// The luminance a level surface receives from the mode's own base (its
    /// upper hemisphere), metered the way a base image is: a 64 x 32 bake of
    /// the base layer, the sun's and moon's texels area-averaged as in any
    /// bake, read by `composite::irradiance_above`.
    fn base_irradiance(&self) -> f32 {
        let at = Sampling::bake(composite::SKY_METER_WIDTH, None);
        let layer = |d: Vec3f| if d.y > 0.0 { self.base_layer(d, None, at) } else { Vec3f::default() };
        let mut map = bake_with(composite::SKY_METER_WIDTH, &layer);
        // hot_spots() are in world space; the base layer lives in the map's own frame.
        let hot: Vec<HotSpot> = self
            .hot_spots()
            .into_iter()
            .map(|spot| HotSpot { dir: rotate_y(spot.dir, -self.params.rotation_deg), ..spot })
            .collect();
        refine_hot_spots(&mut map, &layer, &hot);
        composite::irradiance_above(&map, 0.0)
    }

    /// Key light for the engine, in world space, already x 2^intensity_ev
    /// (every layer's key goes through `key_to_world`, which turns it with the
    /// map and applies the intensity). In order: the key light (both modes);
    /// the sun of an image that is the whole base; Sky mode only: the sun while
    /// any of its disc is above the horizon, else the moon once the sun is 6
    /// degrees down and it is risen, else None. Every key carries exactly the
    /// light the map draws of it (the plan owner's D1): the sun and the moon
    /// are dimmed by the cloud cover along them (unfaded: a full overcast
    /// hides a 2 degree sun too), by the weather's rain, its shafts and fog,
    /// and by what stands in front of their discs in the map (the lights over
    /// the sky, a base image's line: `disc_share`), as an image's own sun is.
    ///
    /// The sun and the moon fade instead of switching: the key is a continuous
    /// function of the hour, so a host that samples it finely (a slider, a day
    /// cycle read every frame) passes sunset without a jump. The sun's key is its
    /// radiance x the part of its disc that shows, `smoothstep(-outer, +outer,
    /// elevation)` (outer: the disc's outer limb, soft edge included), so it is
    /// half on the horizon and `Some` until the whole disc is down; the moon's
    /// arrives over a sun elevation of -6 to -8 degrees, `smoothstep(6, 8, -sun
    /// elevation)`, so between the two there is a stretch of twilight with no key
    /// at all.
    ///
    /// The fade is narrow, though: the sun crosses it in about two minutes of
    /// sun time. A host that takes the key from a coarser grid steps by the grid,
    /// not by the fade: the sandbox's day cycle re-bakes a map on the quarter
    /// hour, at the world's latitude on its fixed game date, and every 7.5
    /// minutes while the sun is low, and the step of its key is bounded at 20 %
    /// of the 16:00 key per bake (the plan owner's K8). Under the default clear
    /// sky the quarter hour alone would step up to 25.5 % at the equator and
    /// 30 % at 35 S; on the halved grid the largest step is 8.2 % at 52 N and
    /// at most 15.9 % from 70 N to 45 S, and the sandbox's env_map tests pin it.
    ///
    /// The key is measured from the map's drawing on the first call (a key with
    /// a grid, a picture or a window takes tens of milliseconds), and later calls
    /// and [`Self::bake_keyless_par`] read that one key (D15, M5): a host that
    /// never asks, as the app's preview bakes do not, never pays for it.
    pub fn sun(&self) -> Option<EnvSun> {
        self.key().map(|(_, key)| key)
    }

    /// [`Self::sun`] with the term of the map it is: the choice is made once,
    /// on the first call (`measure_key`), so the key the engine lights with and
    /// the light a lookup without it leaves out are always the same one.
    fn key(&self) -> Option<(KeyTerm, EnvSun)> {
        *self.measured_key.get_or_init(|| self.measure_key())
    }

    /// The choice and the measurement behind [`Self::key`].
    fn measure_key(&self) -> Option<(KeyTerm, EnvSun)> {
        if let Some(key) = self.studio_key() {
            return Some((KeyTerm::Light, self.key_to_world(key)));
        }
        // An image that is the whole base brings its own sun, or none: the
        // generated sky is not drawn under it. (With sky replacement the image
        // sits below the horizon and the generated sun stays the key.) The
        // lights in front of the photographed sun dim it as they dim it in
        // the map, weighed by the photograph itself.
        if let Some(image) = &self.base_image {
            if !image.replaces_sky() {
                return image.sun().map(|sun| {
                    let radiance = sun.radiance * self.disc_share(&sun, &|d| image.radiance(d));
                    (KeyTerm::Image, self.key_to_world(EnvSun { radiance, ..sun }))
                });
            }
        }
        // Studio mode has no sky and no sun.
        let atmo = self.atmo.as_ref()?;
        // The same cover that hides the discs in the map dims the key: the 2D
        // layer's unfaded cover (in volumetric mode the cirrus veil's) and the
        // marched volume, or a built cloud stack's cone mean over the disc
        // (design §2.4), and the weather's rain, its shafts and fog. What
        // stands in front of the disc after that, the lights and a base
        // image's mask, is `disc_share`.
        let cover = |dir: Vec3f, disc: Disc| self.cover_toward_disc(dir, disc);
        // The key comes from where the sun's light arrives: the drawn disc's centre, lifted by the refraction
        // (`Atmosphere::disc_dir`), and it goes when that disc goes under the horizon (from a viewer height over the
        // planet's ground, below level: `Atmosphere::horizon_dip`).
        let sun = atmo.disc_dir();
        let elevation = sun.y.clamp(-1.0, 1.0).asin();
        let outer = atmo.sun_outer_radius();
        let visible = smoothstep(-outer, outer, elevation + atmo.horizon_dip());
        if visible > 0.0 {
            // The cone's mean radiance, so radiance x cone solid angle is the
            // sun's irradiance at the ground whatever the disc's size and limb.
            // A surface facing it gets its emission's cosine-weighted share
            // (`Atmosphere::sun_facing`: all of it under a degree wide), and
            // its outer limb, soft edge included, is the cone that holds it.
            let key = EnvSun {
                dir: sun,
                radiance: atmo.sun_cone_radiance() * (cover(sun, Disc::Sun) * visible),
                cos_radius: atmo.sun_cos_radius(),
                // the share of the disc's light a surface facing its centre receives: a star's from its drawn disc (1
                // under a degree, about 0.99 for a 20 degree star's); the sky's own sun keeps 1 at every size, as it
                // always has
                facing: if self.key_star.is_some() { atmo.sun_facing() } else { 1.0 },
                // The two cosines are separately rounded: the min keeps a tiny soft
                // edge from putting the covering cone's above the cone's own.
                cos_cover: outer.cos().min(atmo.sun_cos_radius()),
            };
            let radiance = key.radiance * self.disc_share(&key, &|d| atmo.sun_disc(d));
            return Some((KeyTerm::Sun, self.key_to_world(EnvSun { radiance, ..key })));
        }
        // After dark the risen moon takes over, once the sun is 6 degrees down (truly: refraction is not seen there).
        let night = self.night.as_ref()?;
        let moon = night.moon_key()?;
        let arrived = smoothstep(6.0, 8.0, -atmo.sun_dir().y.clamp(-1.0, 1.0).asin().to_degrees());
        if !(arrived > 0.0) {
            return None;
        }
        // The map draws the whole disc while the key carries `arrived` of it:
        // that share is the key's own light.
        let radiance = moon.radiance * (cover(moon.dir, Disc::Moon) * arrived) * self.disc_share(&moon, &|d| night.moon(d));
        Some((KeyTerm::Moon(arrived), self.key_to_world(EnvSun { radiance, ..moon })))
    }

    /// What the sky's cover passes along `dir` (map frame), its centre sample:
    /// the 2D layer's unfaded cover (in volumetric mode the cirrus veil's) and
    /// the marched volume, or a built cloud stack's one cover function (design
    /// §2.4, `CloudStack::transmittance_toward`; a classic-only stack's with the
    /// older map's arithmetic, `CloudStack::classic_transmittance_toward`),
    /// times the weather's rain, its shafts and fog. The clouds baseline reads
    /// it. The key and the lights it dims read [`Self::cover_toward_disc`].
    fn cover_toward(&self, dir: Vec3f) -> f32 {
        self.clouds_toward(dir) * self.weather.as_ref().map_or(1.0, |weather| weather.transmittance_toward(dir))
    }

    /// [`Self::cover_toward`]'s clouds alone, without the weather.
    fn clouds_toward(&self, dir: Vec3f) -> f32 {
        match &self.cloud_stack {
            Some(stack) if stack.all_classic() => stack.classic_transmittance_toward(dir),
            Some(stack) => stack.transmittance_toward(dir),
            None => {
                self.clouds.as_ref().map_or(1.0, |layer| 1.0 - layer.cover_toward(dir))
                    * self.volumetric.as_ref().map_or(1.0, |volume| volume.transmittance_toward(dir))
            }
        }
    }

    /// [`Self::cover_toward`] for the sun's disc or the moon's at `dir`, as the key, weather_sun, the glints and the
    /// strip's sun are dimmed: the clouds' mean over the disc, measured once at build (`disc_covers`: the sun's over its
    /// drawn disc, the moon's over a modern stack's cone, else its centre), times the weather's centre transmittance.
    /// With no clouds at all it is the centre sample.
    ///
    /// Under a weather that veils (rain, fog) the sun's is the weather's mean over the drawn disc too: the map veils
    /// the disc point by point (`Weather::veil`), and low down the fog's and the rain's depth fall steeply up the
    /// disc, so its upper limb shows through more than its centre (a 3 degree sun in the Misty winter morning's fog:
    /// 6.7-8.0 % more of the disc than the centre passes). The key so carries the disc as drawn and no more; the
    /// fog's glow round it, which the veil adds whether or not the disc is drawn, stays the map's own light (the
    /// owner's ruling, 2026-11-09). A weather that veils nothing, and the moon, keep the centre sample.
    fn cover_toward_disc(&self, dir: Vec3f, disc: Disc) -> Vec3f {
        if let (Disc::Sun, Some(atmo), Some(weather)) = (disc, &self.atmo, self.weather.as_ref().filter(|weather| weather.veils())) {
            let clouds = match &self.disc_covers {
                Some(covers) => covers.sun,
                None => Vec3f::all(self.clouds_toward(dir)),
            };
            return clouds * atmo.disc_mean(&|d| weather.transmittance_toward(d));
        }
        match &self.disc_covers {
            Some(covers) => {
                let clouds = match disc {
                    Disc::Sun => covers.sun,
                    Disc::Moon => Vec3f::all(covers.moon),
                };
                clouds * self.weather.as_ref().map_or(1.0, |weather| weather.transmittance_toward(dir))
            }
            None => Vec3f::all(self.cover_toward(dir)),
        }
    }

    /// The studio's key light in the map's own frame, as the map draws it
    /// (D1, `Studio::key`). A window filled with sky as the key carries the
    /// sky it lets in, so it is measured here, against that sky: the base in
    /// Sky mode, the lightless copy behind a studio, with its discs (map
    /// frame) and the lines thinner than its samples (a storm's bolt), which
    /// it samples finely where they run, reading the bolt as a bake of fine
    /// texels draws it (the bake's own channel, `weather::CHANNEL_FOOTPRINT`).
    fn studio_key(&self) -> Option<EnvSun> {
        if !self.studio.key_is_window() {
            return self.studio.key();
        }
        let hot: Vec<(Vec3f, f32)> = self
            .hot_spots()
            .into_iter()
            .map(|spot| (rotate_y(spot.dir, -self.params.rotation_deg), spot.radius))
            .collect();
        let fine_texels = Sampling { texel: weather::CHANNEL_FOOTPRINT, ..Sampling::default() };
        let sky = |d: Vec3f| self.window_sky_at(d, self.base_at(d, None, fine_texels), fine_texels);
        let fine = |d: Vec3f, radius: f32| self.window_sky_step_near(d, radius);
        self.studio.measured_window_key(&sky, &hot, &fine)
    }

    /// What stands in front of a disc in the map leaves of it, per channel
    /// (D1): the lights drawn over the sky (flags and gels, a scrim's cloth, a
    /// window's glass at its own exposure and, in Sky mode, its frame and
    /// bars, which hide what is behind them: `LightFx::against_sky`, D12)
    /// and, under sky replacement, the base image below its line. `key` is
    /// the disc's key in the map's own frame, and `disc(d)` the disc as the
    /// map draws it along `d`, which weighs each direction: the soft limb,
    /// and a hard edge across the disc, count as they show. Each is affine in
    /// the base it is drawn over, so what the map makes of a white base less
    /// what it makes of a black one is the share that reaches the eye, the
    /// lights' own light cancelling. 1, exactly, when nothing stands in front
    /// of any disc.
    ///
    /// A midpoint grid of DISC_GRID x DISC_GRID points over the tangent plane
    /// round the disc's covering cone, as `studio::key_emission` takes a key.
    fn disc_share(&self, key: &EnvSun, disc: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        const DISC_GRID: usize = 64;
        let replaced = self.base_image.as_ref().filter(|image| image.replaces_sky());
        if !self.studio.has_lights() && replaced.is_none() && !self.has_skyline() {
            return Vec3f::all(1.0);
        }
        #[cfg(test)]
        probe::count(probe::Work::Key);
        let through = |d: Vec3f, v: Vec3f| {
            let mut base = match replaced {
                Some(image) => image.compose(d, v),
                None => v,
            };
            // The skyline hides what of the disc its alpha covers; its own
            // light is the city's, never the sun's.
            if let Some(s) = self.city_at(d) {
                base *= 1.0 - s[3];
            }
            self.lights_over(d, base, false, Sampling::default())
        };
        let (azimuth_deg, elevation_deg) = az_el_from_dir(key.dir);
        let frame = studio::light_frame(azimuth_deg, elevation_deg, 0.0);
        let c = key.cos_cover.min(key.cos_radius).clamp(0.05, 1.0);
        let reach = (1.0 - c * c).sqrt() / c;
        let cell = 2.0 * reach / DISC_GRID as f32;
        let (mut drawn, mut passed) = (Vec3f::default(), Vec3f::default());
        for j in 0..DISC_GRID {
            let y = -reach + (j as f32 + 0.5) * cell;
            for i in 0..DISC_GRID {
                let x = -reach + (i as f32 + 0.5) * cell;
                let d = (frame.center + frame.right * x + frame.up * y).normalize();
                let w = disc(d) * (1.0 + x * x + y * y).powf(-1.5);
                if !(w.max_elem() > 0.0) {
                    continue;
                }
                drawn += w;
                passed += w * (through(d, Vec3f::all(1.0)) - through(d, Vec3f::default()));
            }
        }
        let share = |p: f32, w: f32| if w > 0.0 { (p / w).max(0.0) } else { 1.0 };
        vec3f(share(passed.x, drawn.x), share(passed.y, drawn.y), share(passed.z, drawn.z))
    }

    /// World-space sun direction in Sky mode (also below the horizon), None
    /// in Studio mode. This is the environment's own sun the engine's "is it
    /// day?" switches read (`Environment.daylight_sun`), whatever the key in
    /// [`Self::sun`] is: the sun itself, the moon, or none at twilight. None
    /// too under an image that is the whole base (1b): the generated sky is not
    /// shown, and a photograph reports no sun of its own, as a loaded file does.
    pub fn sun_dir(&self) -> Option<Vec3f> {
        if self.base_image.as_ref().is_some_and(|image| !image.replaces_sky()) {
            return None;
        }
        self.atmo
            .as_ref()
            .map(|atmo| rotate_y(atmo.sun_dir(), self.params.rotation_deg))
    }

    /// Map frame to world frame, with the map's intensity applied. The cones
    /// and the facing share are angles about the key's own centre, so only the
    /// direction turns.
    fn key_to_world(&self, key: EnvSun) -> EnvSun {
        EnvSun {
            dir: rotate_y(key.dir, self.params.rotation_deg),
            radiance: tinted(key.radiance * self.scale, self.white),
            ..key
        }
    }

    /// The sun's and the moon's discs, in world space, for the bake's
    /// refinement: below 4K both are smaller than or comparable to a texel, so
    /// their texels are area-averaged (A1's `refine_hot_spots`).
    /// In Studio mode the discs of the sky behind the windows count too, and
    /// the open boxes' bare tubes, and over wet ground the discs' reflections.
    /// A base image's own sun, where the map draws it, is as small (D6);
    /// under an image that is the whole base the generated discs are not
    /// drawn, so they are not refined.
    /// The sun's disc is crossed ([`HotSpot::crossed`]) where the clouds' pass
    /// varies over it (`DiscCovers::sun_crossed`), and so is its reflection.
    /// The moon's always is: its limb is crisp (`night::MOON_LIMB`, under a
    /// twentieth of a texel at 1024 wide) and its terminator crosses its face,
    /// which the 8 x 8 grid cannot follow either. At 1024 wide the grid drew
    /// Moonlit night's moon 1.1 % short of a 64 x 64 grid a texel, and 1.9 %
    /// short behind a soft leaves caster whose edge crosses it (the case "4:
    /// moon behind a caster" of `a_generated_keys_light_reaches_the_engine_once`),
    /// which weighs its limb; the lattice holds both to 0.2 %. Always, not only
    /// where something stands in front of it: a light's pattern over the disc
    /// must not change how the disc is sampled, or a caster could add light
    /// to a texel (`studio`'s `a_caster_never_adds_light`).
    fn hot_spots(&self) -> Vec<HotSpot> {
        let mut hot = Vec::new();
        let whole = self.base_image.as_ref().is_some_and(|image| !image.replaces_sky());
        if let Some(atmo) = self.atmo.as_ref().filter(|_| !whole) {
            // (open space with no floor draws its sun under level too)
            if self.params.sky.sun_disc.visible && (atmo.disc_dir().y > -0.1 || atmo.horizon_dip() > 1.0) {
                // (where the disc is seen: lifted by the refraction, `Atmosphere::disc_dir`)
                let crossed = self.disc_covers.is_some_and(|covers| covers.sun_crossed);
                let dir = rotate_y(atmo.disc_dir(), self.params.rotation_deg);
                hot.push(HotSpot { dir, radius: atmo.sun_outer_radius(), crossed });
            }
        }
        // (open space with no floor draws its moon under level too)
        let unlevelled = self.atmo.as_ref().is_some_and(|atmo| atmo.horizon_dip() > 1.0);
        if let Some((dir, radius)) = self.night.as_ref().filter(|_| !whole).and_then(|night| night.moon_disc()) {
            if dir.y > -0.1 || unlevelled {
                hot.push(HotSpot { dir: rotate_y(dir, self.params.rotation_deg), radius, crossed: true });
            }
        }
        // the stars drawn as bodies (plan hdri-space) are discs as bright as the sun's; one a nearer body's outline
        // crosses takes the lattice, as the sun's does (`Env::body_edge`)
        if let Some(bodies) = self.bodies.as_ref().filter(|_| !whole) {
            for (dir, radius, crossed) in bodies.star_discs() {
                hot.push(HotSpot { dir: rotate_y(dir, self.params.rotation_deg), radius, crossed });
            }
        }
        if let Some(outside) = &self.window_sky {
            // The copy has no rotation, so its world frame is this map's own frame.
            for spot in outside.hot_spots() {
                hot.push(HotSpot { dir: rotate_y(spot.dir, self.params.rotation_deg), ..spot });
            }
        }
        // An open box's bare tube is a crisp disc a few texels across too
        // (`Studio::hot_cores`, in the map's own frame).
        for (dir, radius) in self.studio.hot_cores() {
            hot.push(HotSpot::plain(rotate_y(dir, self.params.rotation_deg), radius));
        }
        // Wet ground mirrors the discs: their reflections are as small as they
        // are, so their texels are area-averaged too. (Mirroring in the ground
        // plane commutes with the map's rotation about +Y.)
        // (a floor's lake mirrors the discs as they are only when its water is flat and the bake released: a rippled
        // or held lake draws them as glitter, smooth over a texel, `floor_waters`)
        let lake_mirrors_discs = self.floor.as_ref().is_some_and(|floor| floor.mirrors() && !floor.rippled()) && self.held_mirror.is_none();
        if self.weather.as_ref().is_some_and(|weather| weather.mirrors()) || lake_mirrors_discs {
            let mirrored: Vec<HotSpot> =
                hot.iter().map(|spot| HotSpot { dir: vec3f(spot.dir.x, -spot.dir.y, spot.dir.z), ..*spot }).collect();
            hot.extend(mirrored);
        }
        if let Some((dir, radius)) = self.base_image.as_ref().and_then(|image| image.drawn_sun()) {
            hot.push(HotSpot::plain(rotate_y(dir, self.params.rotation_deg), radius));
        }
        hot
    }

    /// Serial bake of the whole map (tests, small previews): `EnvMap::from_fn`
    /// over `radiance`, so the map is in ibl's convention by construction;
    /// then the texels on the hot spots (the sun's and moon's discs) are
    /// replaced by their area average. A volumetric sky wider than
    /// `volumetric::MARCH_MAX_WIDTH` marches its clouds at that width and
    /// reads them bilinearly.
    pub fn bake(&self, width: usize) -> EnvMap {
        self.bake_marched(width, volumetric::MARCH_MAX_WIDTH)
    }

    /// Row-parallel bake. `run(n, f)` must call f(i) for every i in 0..n
    /// (`pool.fan_out(n, f)` inside a submitted Heavy job; on the
    /// UI thread run it serially, as `render_kernels::task_pool_executor` does).
    /// A skipped row (cancelled) stays black. Equals `bake` bit for bit.
    pub fn bake_par(&self, width: usize, run: impl FnOnce(usize, &(dyn Fn(usize) + Sync))) -> EnvMap {
        self.bake_par_marched(width, volumetric::MARCH_MAX_WIDTH, run)
    }

    /// [`Self::bake_par`] for a bake whose Env the antialiasing passes bake again jittered at this width
    /// ([`Self::bake_rows_jittered_with`]: a preview's released bake or a refinement's size pass at its chosen width;
    /// never an export): a wet runway's mirrored lights it works out at every ground texel's centre go into the table
    /// those bakes read (`RunwayMirror`), so the refinement works them out once a texel, not again in its first
    /// jittered bake. The texels are bake_par's bits, but for those on a hot spot (a disc's mirror in the wet ground),
    /// which read the mirrored lights at their texel's centre as the jittered bakes do. Without a wet runway it is
    /// bake_par.
    pub fn bake_par_kept(&self, width: usize, run: impl FnOnce(usize, &(dyn Fn(usize) + Sync))) -> EnvMap {
        let Some(mirror) = self.runway_mirror_for(width) else {
            return self.bake_par(width, run);
        };
        let cache = self.cloud_cache(width, volumetric::MARCH_MAX_WIDTH);
        let at = Sampling::bake(width, cache.as_ref());
        let ring = self.horizon_ring(at);
        let at = Sampling { horizon: ring.as_deref(), runway_mirror: Some(&*mirror), ..at };
        let radiance = |d: Vec3f| self.radiance_with(d, None, at);
        bake_par_hot(width, &radiance, &self.hot_spots(), run)
    }

    /// A row-parallel bake whose texels are each sampled `jitter` texels off
    /// their centre ([x along a row, y down the map], a sub-texel offset, each
    /// within +-0.5), handed to `sink(y, row)` row by row instead of kept: for
    /// a caller that sums jittered bakes into one image (antialiasing: the hard
    /// edges of a skyline, a beacon, an aurora's fold) without holding a
    /// second map. The texel footprint the lookups take ([`Sampling`]) is the
    /// bake's own at `width`. The texels on the hot spots (the sun's and the
    /// moon's discs) are their texel's area average, as a bake makes them,
    /// which no jitter moves. `run(n, f)` spreads the rows as for
    /// [`Self::bake_par`]; a row it skips is never handed over. With jitter
    /// [0, 0] each row is that row of [`Self::bake_par`]'s map bit for bit.
    pub fn bake_rows_jittered_par(
        &self,
        width: usize,
        jitter: [f32; 2],
        run: impl FnOnce(usize, &(dyn Fn(usize) + Sync)),
        sink: &(dyn Fn(usize, &[[f32; 4]]) + Sync),
    ) {
        self.bake_rows_jittered_with(width, jitter, cloud_volume_gpu::VolumeRecords::Attached, run, sink)
    }

    /// [`Self::bake_rows_jittered_par`] with its cloud volumes read from `gpu`: an antialiasing bake's own records,
    /// marched at its jittered directions (design §12.1 item 10: each jittered direction is marched;
    /// `Self::cloud_records_for` picks them), or none (every volume marched on the CPU).
    pub fn bake_rows_jittered_with(
        &self,
        width: usize,
        jitter: [f32; 2],
        gpu: cloud_volume_gpu::VolumeRecords,
        run: impl FnOnce(usize, &(dyn Fn(usize) + Sync)),
        sink: &(dyn Fn(usize, &[[f32; 4]]) + Sync),
    ) {
        let cache = self.cloud_cache(width, volumetric::MARCH_MAX_WIDTH);
        let at = Sampling { gpu, ..Sampling::bake(width, cache.as_ref()) };
        let ring = self.horizon_ring(at);
        // (a wet runway's mirrored lights once per texel, at its centre, for every bake of this width: the
        // antialiasing bakes' jitters would each work them out again, most of the wet pass, where the mirror is the
        // mean over the texel's footprint already)
        let mirror = self.runway_mirror_for(width);
        let at = Sampling { horizon: ring.as_deref(), runway_mirror: mirror.as_deref(), ..at };
        let radiance = |d: Vec3f| self.radiance_with(d, None, at);
        // bake_par_hot's size rounding.
        let width = width.max(2);
        let height = (width / 2).max(1);
        let hot = hot_reaches(&self.hot_spots(), width, height);
        let [jx, jy] = jitter.map(|j| if j.is_finite() { j.clamp(-0.5, 0.5) } else { 0.0 });
        let bake_row = |y: usize| {
            if y >= height {
                return;
            }
            // bake_par_hot's texel-centre arithmetic plus the jitter (x + 0.5 + 0 is x + 0.5 exactly), through the
            // same functions, so an unjittered row matches the bake's bits.
            let v = (y as f32 + 0.5 + jy) / height as f32;
            let row: Vec<[f32; 4]> = (0..width)
                .map(|x| {
                    if let Some(pattern) = hot_pattern(&hot, x, y, width, height) {
                        return hot_texel(&radiance, x, y, width, height, pattern);
                    }
                    let d = ibl::equirect_uv_to_dir([(x as f32 + 0.5 + jx) / width as f32, v]);
                    let c = texel(radiance(vec(d)));
                    [c[0], c[1], c[2], 1.0]
                })
                .collect();
            sink(y, &row);
        };
        run(height, &bake_row);
    }

    /// The cloud march a bake of `width` reads: None when it marches every
    /// texel itself (no volume, or a map no wider than `march_max`). On a
    /// stack it is the marched entry's segments (cloud_stack.rs `cache_for`).
    fn cloud_cache(&self, width: usize, march_max: usize) -> Option<volumetric::CloudCache> {
        if width.max(2) <= march_max {
            return None;
        }
        // (a studio's clouds are its outside's, which reads the cache in its lookups' `at`: `window_sky_at`)
        let clouds = self.clouds_env();
        if clouds.volumetric.is_some() {
            return Some(volumetric::CloudCache::new(march_max));
        }
        clouds.cloud_stack.as_ref().and_then(|stack| stack.cache_for(march_max))
    }

    /// `bake` with the march's width cap as a parameter, so a test can
    /// exercise the upsampling at a tiny size.
    fn bake_marched(&self, width: usize, march_max: usize) -> EnvMap {
        let cache = self.cloud_cache(width, march_max);
        let at = Sampling::bake(width, cache.as_ref());
        let ring = self.horizon_ring(at);
        let at = Sampling { horizon: ring.as_deref(), ..at };
        let radiance = |d: Vec3f| self.radiance_with(d, None, at);
        let mut map = bake_with(width, &radiance);
        refine_hot_spots(&mut map, &radiance, &self.hot_spots());
        map
    }

    /// `bake_par` with the march's width cap as a parameter. The cache's rows
    /// are marched by whichever baking thread first needs them, each exactly
    /// once and by the same function, so the result still equals the serial
    /// bake bit for bit. The discs' texels are refined in their own rows'
    /// calls (`bake_par_hot`), spread over the rows as the rest: a marched
    /// cloud's disc samples each march the disc's own pass (2 to 5 ms a sample
    /// from 2048 wide), which the serial pass after the bake paid on one thread.
    /// A cancelled bake keeps its skipped rows black and gets no refinement.
    fn bake_par_marched(
        &self,
        width: usize,
        march_max: usize,
        run: impl FnOnce(usize, &(dyn Fn(usize) + Sync)),
    ) -> EnvMap {
        let cache = self.cloud_cache(width, march_max);
        let at = Sampling::bake(width, cache.as_ref());
        let ring = self.horizon_ring(at);
        let at = Sampling { horizon: ring.as_deref(), ..at };
        let radiance = |d: Vec3f| self.radiance_with(d, None, at);
        bake_par_hot(width, &radiance, &self.hot_spots(), run)
    }

    /// The map without exactly its key's own light (N3), from `map`, this
    /// env's bake ([`Self::bake`] / [`Self::bake_par`] at any width): the key
    /// light skipped, the sun's disc hidden, or the share of the moon's disc
    /// the key carries taken off. The engine's directional light carries that
    /// light, so the lighting it takes from the map (the SH, the specular
    /// atlas, the meter, the fog band) is made from this copy, while the dome
    /// shows `map`. Every other light stays as the map draws it: a wide studio
    /// key's neighbours, the moon beside a sun, the sky's own glow around the
    /// disc. `None` when the map has no key, the key is a base image's sun (a
    /// file's sun: the renderer fills its cone), or `map` is not a whole map.
    ///
    /// Sampled as the map is, so the two differ by the key's light and nothing
    /// else: a bake through the lookup without the key whose texels on and
    /// around the discs (the key's own included) are area-averaged as the
    /// map's are. Only the texels the key can reach are evaluated again (its
    /// covering cone, plus the refinement's reach around a disc), and the
    /// discs' texels are refined again, the rows spread by `run` as for
    /// [`Self::bake_par`]; outside the cone the key draws nothing, so the map's
    /// texels are the answer there. A cancelled `run` skips rows, as a
    /// cancelled bake does; the caller drops the copy with the bake. A
    /// volumetric sky reads the same cloud march as the map's bake
    /// ([`Self::bake_keyless_marched`]).
    pub fn bake_keyless_par(&self, map: &EnvMap, run: impl FnOnce(usize, &(dyn Fn(usize) + Sync))) -> Option<EnvMap> {
        self.bake_keyless_marched(map, volumetric::MARCH_MAX_WIDTH, run)
    }

    /// The sun's and the moon's discs as this map draws them, in world space (the map's rotation applied) and times
    /// 2^intensity_ev, for a viewer that draws them itself over [`Self::split_sky_discs`]' map: the app's preview draws
    /// them per screen pixel, so a disc stays round at any exposure and any map width. None for a disc the map does not
    /// draw (hidden, no moon, Studio mode, an image that is the whole base).
    pub fn sky_discs(&self) -> SkyDiscs {
        let whole = self.base_image.as_ref().is_some_and(|image| !image.replaces_sky());
        if whole {
            return SkyDiscs::default();
        }
        let turn = |v: Vec3f| rotate_y(v, self.params.rotation_deg);
        // (a spotted star's disc rows carry back its spots' mean dimming for the key; the viewer draws no spots, so its
        // disc takes that dimming as the map's disc shows it on the mean)
        let kept = self.key_star.as_ref().map_or(Vec3f::all(1.0), |star| star.look.spots_kept);
        let sun = self.atmo.as_ref().and_then(|atmo| atmo.disc_look()).map(|look| atmosphere::SunDiscLook {
            dir: turn(look.dir),
            rows: look.rows.map(|row| tinted(row * self.scale * kept, self.white)),
            ..look
        });
        let moon = self.night.as_ref().and_then(|night| night.moon_look()).map(|look| night::MoonDiscLook {
            dir: turn(look.dir),
            right: turn(look.right),
            up: turn(look.up),
            sun_dir: turn(look.sun_dir),
            lit: tinted(look.lit * self.scale, self.white),
            earthshine: tinted(look.earthshine * self.scale, self.white),
            ..look
        });
        SkyDiscs { sun, moon, horizon_dip: self.atmo.as_ref().map_or(0.0, |atmo| atmo.horizon_dip()) }
    }

    /// Splits this env's bake `width` wide (`texels`, a whole map: [`Self::bake_par`]'s data, or an antialiased mean
    /// of [`Self::bake_rows_jittered_par`]'s) for a viewer that draws the discs itself ([`Self::sky_discs`]).
    ///
    /// - Each texel a disc can touch (its outer edge plus a texel's diagonal, the bake's hot-spot reach) gets the map
    ///   without the discs: the mean of HOT_SAMPLES x HOT_SAMPLES sub-samples through the lookup without them, as the
    ///   bake refines a disc's texels.
    /// - Each texel a viewer's reconstruction of a disc's pixels can read (its outer edge plus three texels) gets in
    ///   its alpha what of a disc there reaches the eye, the disc's visibility: the mean over the same sub-samples of
    ///   the light a white unit light behind the sky there leaves, its luminance, without 2^intensity_ev. The clouds,
    ///   the weather, the skyline and the lights stand in front of it as they stand in front of a disc.
    /// - Below the horizon a sub-sample reads the visibility just above the horizon: the horizon cuts a disc of its
    ///   own (the viewer draws that cut), so the visibility runs on unbroken across it.
    /// - Every other texel is left as it is (alpha 1).
    ///
    /// So the map shows as `rgb + alpha x disc`, a disc nowhere twice. The rows the discs touch are spread by `run` as
    /// for [`Self::bake_par`]; a row it skips keeps the bake's texels and its disc.
    pub fn split_sky_discs(&self, texels: &mut [[f32; 4]], width: usize, run: impl FnOnce(usize, &(dyn Fn(usize) + Sync))) {
        let height = (width / 2).max(1);
        if width < 2 || texels.len() != width * height {
            return;
        }
        let looks = self.sky_discs();
        let mut spots: Vec<(Vec3f, f32)> = Vec::new();
        // (as `hot_spots`: open space with no floor draws its discs under level too)
        let unlevelled = looks.horizon_dip > 1.0;
        if let Some(sun) = looks.sun.filter(|sun| sun.dir.y > -0.1 || unlevelled) {
            spots.push((sun.dir.normalize(), sun.radius * (1.0 + 0.5 * sun.softness)));
        }
        if let Some(moon) = looks.moon.filter(|moon| moon.dir.y > -0.1 || unlevelled) {
            spots.push((moon.dir.normalize(), moon.tan_radius.atan()));
        }
        if spots.is_empty() {
            return;
        }
        let step = std::f32::consts::PI / height as f32;
        // (centre, cos of the drawn reach, cos of the seen reach, the seen reach's rows)
        let reaches: Vec<(Vec3f, f32, f32, std::ops::Range<usize>)> = spots
            .iter()
            .map(|&(centre, outer)| {
                let drawn = (outer + 1.5 * step).min(std::f32::consts::PI);
                let seen = (outer + 3.0 * step).min(std::f32::consts::PI);
                (centre, drawn.cos(), seen.cos(), envmap::rows_near(centre, seen, height))
            })
            .collect();
        let mut rows: Vec<usize> = reaches.iter().flat_map(|r| r.3.clone()).collect();
        rows.sort_unstable();
        rows.dedup();
        let cache = self.cloud_cache(width, volumetric::MARCH_MAX_WIDTH);
        let at = Sampling::bake(width, cache.as_ref());
        let without = |d: Vec3f| self.radiance_with(d, Some(KeyTerm::Discs), at);
        let probe = |d: Vec3f| self.radiance_with(d, Some(KeyTerm::DiscProbe), at);
        let unscale = if self.scale > 0.0 { 1.0 / self.scale } else { 0.0 };
        // Just above the horizon: the atmosphere's ground begins below it.
        let above = |d: Vec3f| if d.y >= 1.0e-4 { d } else { vec3f(d.x, 1.0e-4, d.z).normalize() };
        let locked: Vec<Mutex<&mut [[f32; 4]]>> = texels.chunks_exact_mut(width).map(Mutex::new).collect();
        let split_row = |i: usize| {
            let Some(&y) = rows.get(i) else { return };
            let Some(Ok(mut row)) = locked.get(y).map(|row| row.lock()) else { return };
            let v = (y as f32 + 0.5) / height as f32;
            for (x, out) in row.iter_mut().enumerate() {
                let d = vec(ibl::equirect_uv_to_dir([(x as f32 + 0.5) / width as f32, v]));
                let (mut drawn, mut seen) = (false, false);
                for (centre, cos_drawn, cos_seen, _) in &reaches {
                    let c = d.dot(*centre);
                    // (written so a NaN counts as within, as the bake's reach does)
                    drawn |= !(c < *cos_drawn);
                    seen |= !(c < *cos_seen);
                }
                if !seen {
                    continue;
                }
                let (mut sky, mut lit) = (Vec3f::default(), 0.0f32);
                for j in 0..HOT_SAMPLES {
                    let sv = v + ((j as f32 + 0.5) / HOT_SAMPLES as f32 - 0.5) / height as f32;
                    for i in 0..HOT_SAMPLES {
                        let su = (x as f32 + 0.5) / width as f32 + ((i as f32 + 0.5) / HOT_SAMPLES as f32 - 0.5) / width as f32;
                        let s = vec(ibl::equirect_uv_to_dir([su, sv]));
                        let a = above(s);
                        let bare = without(a);
                        if drawn {
                            let b = if a == s { bare } else { without(s) };
                            if b.is_finite() {
                                sky += b;
                            }
                        }
                        let l = crate::sky::luminance(probe(a) - bare);
                        if l.is_finite() {
                            lit += l;
                        }
                    }
                }
                let n = (HOT_SAMPLES * HOT_SAMPLES) as f32;
                if drawn {
                    let c = texel(sky * (1.0 / n));
                    out[0] = c[0];
                    out[1] = c[1];
                    out[2] = c[2];
                }
                out[3] = (lit / n * unscale).max(0.0);
            }
        };
        run(rows.len(), &split_row);
    }

    /// `bake_keyless_par` with the march's width cap as a parameter: the
    /// texels the key can reach are evaluated again through the lookup without
    /// it, reading a cloud cache built as the map's bake built it (the same
    /// rows, marched by the same function), and the discs' texels are refined
    /// as the map's are, in the same pass (`rebake_cone`); outside the key's
    /// reach the map's texels are the answer.
    fn bake_keyless_marched(&self, map: &EnvMap, march_max: usize, run: impl FnOnce(usize, &(dyn Fn(usize) + Sync))) -> Option<EnvMap> {
        let (term, key) = self.key()?;
        // A base image's sun is a file's sun: what lies behind it in the
        // photograph is unknown, so there is no map without it to bake; the
        // renderer fills its covering cone with the sky around it (N3's rule
        // for a sun found in a file).
        if term == KeyTerm::Image {
            return None;
        }
        let (w, h) = (map.width, map.height);
        if w < 2 || h < 1 || map.data.len() != w * h {
            return None;
        }
        let without = Some(term);
        let cache = self.cloud_cache(w, march_max);
        let at = Sampling::bake(w, cache.as_ref());
        let radiance = |d: Vec3f| self.radiance_with(d, without, at);
        // The key's reach: its covering cone (a disc's outer limb, a light's
        // reach box) and two texels past it, which holds the refinement's 1.5
        // around a disc.
        let step = std::f32::consts::PI / h as f32;
        let cone = key.cos_cover.min(key.cos_radius).clamp(-1.0, 1.0).acos();
        let reach = (cone + 2.0 * step).min(std::f32::consts::PI);
        let mut keyless = map.clone();
        rebake_cone(&mut keyless, key.dir.normalize(), reach, &self.hot_spots(), &radiance, run);
        Some(keyless)
    }
}

#[cfg(test)]
impl Env {
    /// A whole bake through the lookup without the key, made the way `bake`
    /// makes the map (every texel, then the discs' texels refined): what
    /// `bake_keyless_par`, which evaluates only the key's reach again, must
    /// equal.
    fn bake_without_key(&self, width: usize) -> Option<EnvMap> {
        let (term, _) = self.key()?;
        if term == KeyTerm::Image {
            return None;
        }
        let cache = self.cloud_cache(width, volumetric::MARCH_MAX_WIDTH);
        let at = Sampling::bake(width, cache.as_ref());
        let radiance = |d: Vec3f| self.radiance_with(d, Some(term), at);
        let mut map = bake_with(width, &radiance);
        refine_hot_spots(&mut map, &radiance, &self.hot_spots());
        Some(map)
    }
}

/// A rained puddle (`Env::rain_puddle`) takes the exact lookup along its facets' mean only where the table's rows lose
/// more than this share of its detail (`MirrorSky::detail_kept`), the share past it scaled back to 0..1: under a
/// moderate rain the facets spread the mirror over the rows almost everywhere, and the lookup (a whole sky's) is skipped.
const RAIN_DETAIL_LEAST: f32 = 0.02;

/// A wet runway's lights mirrored in its damp film (`floor::FloorModel::runway_mirrored`) at the centre of every texel
/// of the preview's bakes `width` wide, made a row at a time as a bake first reads it (`Env::runway_mirror_row`): the
/// mirror sums every row's lights through the film's facets over the texel's footprint, the dearest lookup of a wet
/// runway, and the antialiasing pass's jittered bakes read it at the texel their look falls in instead of working it
/// out again at each jitter (it is the footprint's mean already: the jitter only moves it within the texel).
struct RunwayMirror {
    width: usize,
    texel: f32,
    rows: Vec<OnceLock<Vec<Vec3f>>>,
}

impl RunwayMirror {
    fn new(width: usize) -> RunwayMirror {
        let height = (width / 2).max(1);
        RunwayMirror { width, texel: std::f32::consts::TAU / width as f32, rows: (0..height).map(|_| OnceLock::new()).collect() }
    }

    /// The mirrored lights at the texel `d` (in the map's own frame, the map turned by `rotation_deg`) falls in; a row
    /// not made yet is made by `row`.
    fn at(&self, d: Vec3f, rotation_deg: f32, row: &dyn Fn(usize) -> Vec<Vec3f>) -> Vec3f {
        let r = rotate_y(d, rotation_deg);
        let [u, v] = ibl::dir_to_equirect_uv([r.x, r.y, r.z]);
        let x = ((u * self.width as f32).floor() as i64).rem_euclid(self.width as i64) as usize;
        let y = ((v * self.rows.len() as f32).floor().max(0.0) as usize).min(self.rows.len() - 1);
        self.rows[y].get_or_init(|| row(y)).get(x).copied().unwrap_or_default()
    }
}

/// MirrorSky's size: columns round the turn, evenly spaced in a pseudo-angle (`turn_of`, no trigonometry to read), and
/// rows from the horizon to the zenith, their sines growing as the square of their index ((j / (h - 1))^2: fine by
/// the horizon, which a lake mirrors most of).
const MIRROR_SKY_W: usize = 96;
const MIRROR_SKY_H: usize = 24;
/// The released bakes' table of the sky the lake's facets mirror (`Env::lobe_sky`): MIRROR_SKY_H rows as the held
/// one, MIRROR_LOBE_W columns (1.4 degrees), each row made the first time the water reads it.
const MIRROR_LOBE_W: usize = 256;

/// A coarse table of the sky a lake mirrors, read bilinearly: a held bake's whole mirror (`Env::with_held_floor_par`),
/// and the spread of the facets of rippled water round the one exact lookup a released bake takes (`Env::lobe_sky`,
/// `floor::mirror_lobe`).
struct MirrorSky {
    width: usize,
    rows: Vec<OnceLock<Vec<Vec3f>>>,
}

impl MirrorSky {
    /// A table `width` wide whose rows are made from the sky as they are first read (`sample`).
    fn lazy(width: usize) -> MirrorSky {
        MirrorSky { width: width.max(1), rows: (0..MIRROR_SKY_H).map(|_| OnceLock::new()).collect() }
    }

    /// The table of `sky` `width` wide, its rows spread by `run`; None when the runner skipped one.
    fn new(width: usize, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), sky: &(dyn Fn(Vec3f) -> Vec3f + Sync)) -> Option<MirrorSky> {
        let table = MirrorSky::lazy(width);
        run(MIRROR_SKY_H, &|j| {
            let _ = table.rows[j].set(table.make_row(j, sky));
        });
        table.rows.iter().all(|row| row.get().is_some()).then_some(table)
    }

    /// Row `j` of the sky `sky`.
    fn make_row(&self, j: usize, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec<Vec3f> {
        let t = j as f32 / (MIRROR_SKY_H - 1) as f32;
        let y = t * t;
        let across = (1.0 - y * y).max(0.0).sqrt();
        (0..self.width)
            .map(|i| {
                let (x, z) = turn_at(i as f32 * 4.0 / self.width as f32);
                sky(vec3f(x * across, y, z * across))
            })
            .collect()
    }

    /// The sky along `v` (above the horizon; below it, the horizon's); a row not made yet is made from `sky`.
    fn sample(&self, v: Vec3f, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        let fy = (v.y.clamp(0.0, 1.0).sqrt() * (MIRROR_SKY_H - 1) as f32).min((MIRROR_SKY_H - 1) as f32);
        let fx = turn_of(v.x, v.z) * (self.width as f32 / 4.0);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let x0 = (x0 as i64).rem_euclid(self.width as i64) as usize;
        let x1 = (x0 + 1) % self.width;
        let y0 = (y0 as usize).min(MIRROR_SKY_H - 1);
        let y1 = (y0 + 1).min(MIRROR_SKY_H - 1);
        let row = |y: usize| self.rows[y].get_or_init(|| self.make_row(y, sky));
        let (r0, r1) = (row(y0), row(y1));
        let a = r0[x0].mix(r0[x1], tx);
        let b = r1[x0].mix(r1[x1], tx);
        a.mix(b, ty)
    }

    /// How much of the detail along `m` that a table's rows cannot hold (finer than their spacing there) survives a
    /// mirror whose facets spread its elevation by `spread` (radians, standard deviation, `floor::mirror_spread`): their
    /// blur's response at the rows' Nyquist frequency there, exp(-(pi spread / row)^2 / 2). 1 for a mirror of one
    /// direction. (Across, the facets hardly spread the mirror; the table's columns are as fine as MIRROR_LOBE_W.)
    fn detail_kept(m: Vec3f, spread: f32) -> f32 {
        if !(spread > 0.0) {
            return 1.0;
        }
        let x = std::f32::consts::PI * spread / MirrorSky::row_at(m.y);
        (-0.5 * x * x).exp()
    }

    /// The elevation a table's row spans at the elevation of sine `y` (radians): their sines are (j / (h - 1))^2, so a
    /// row spans 2 sqrt(y) / ((h - 1) cos) there, the first row's own at least.
    fn row_at(y: f32) -> f32 {
        let rows = (MIRROR_SKY_H - 1) as f32;
        let y = y.clamp(0.0, 1.0);
        (2.0 * y.sqrt() / (rows * (1.0 - y * y).max(1.0e-6).sqrt())).max(1.0 / (rows * rows))
    }

    /// The step the facets' grid takes when read from a table (`floor::mirror_lobe`'s `step`): the rows' spacing a
    /// deviation of the facets' spread `spread` (radians) below their mean mirror `m`, where most of their light comes
    /// from the finer rows nearer the horizon.
    fn lobe_step(m: Vec3f, spread: f32) -> f32 {
        let low = (m.y.clamp(0.0, 1.0).asin() - spread).max(0.0);
        MirrorSky::row_at(low.sin())
    }
}

/// A pseudo-angle of the horizontal direction (x, z), 0..4 round the turn and monotone in its azimuth (the "diamond
/// angle"): MirrorSky's columns, read without trigonometry. `turn_at` is its inverse, a unit (x, z).
fn turn_of(x: f32, z: f32) -> f32 {
    let sum = x.abs() + z.abs();
    if !(sum > 0.0) {
        return 0.0;
    }
    let p = x / sum;
    if z <= 0.0 { 1.0 + p } else { 3.0 - p }.rem_euclid(4.0)
}

fn turn_at(t: f32) -> (f32, f32) {
    let t = t.rem_euclid(4.0);
    let (p, z_sign) = if t < 2.0 { (t - 1.0, -1.0) } else { (3.0 - t, 1.0) };
    let (x, z) = (p, z_sign * (1.0 - p.abs()));
    let l = (x * x + z * z).sqrt();
    (x / l, z / l)
}

/// What a built cloud stack passes toward the sun's and the moon's discs, the key's cone mean (design §2.4). It is
/// measured once per Env as it is built (`CloudStack::disc_transmittance`, without the weather). The key,
/// weather_sun, the glints, the strip's sun and the ground gain's moon read it. 1 for a disc that is not there.
#[derive(Clone, Copy, Debug)]
struct DiscCovers {
    /// Per channel: the drawn disc is redder at the bottom, so where a cloud's edge crosses it each channel passes
    /// its own share (`Atmosphere::disc_mean`).
    sun: Vec3f,
    /// The clouds' pass varies over the sun's disc by more than CROSSED_SPREAD of its mean (`sun_disc_cover`): the bake
    /// samples the disc's texels on a lattice (`HotSpot::crossed`).
    sun_crossed: bool,
    moon: f32,
}

/// What the clouds pass toward the sun's disc, `pass` along a direction, as the key takes it: its mean over the drawn
/// disc ([`atmosphere::Atmosphere::disc_mean`]), and whether the disc is crossed, `pass` varying over the mean's points
/// by more than CROSSED_SPREAD of the mean (a cloud's edge over the disc, or a cloud thicker on one side of it).
fn sun_disc_cover(atmo: &atmosphere::Atmosphere, pass: &dyn Fn(Vec3f) -> f32) -> (Vec3f, bool) {
    let (least, most) = (Cell::new(f32::INFINITY), Cell::new(f32::NEG_INFINITY));
    let mean = atmo.disc_mean(&|d| {
        let p = pass(d);
        least.set(least.get().min(p));
        most.set(most.get().max(p));
        p
    });
    // (written so a NaN spread counts as plain)
    let crossed = most.get() - least.get() > CROSSED_SPREAD * mean.max_elem();
    (mean, crossed)
}

/// The disc a cover is asked for ([`Env::cover_toward_disc`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Disc {
    Sun,
    Moon,
}

/// The dome as `Env::dome_light` measures it (zero in Studio mode).
#[derive(Clone, Copy, Default)]
struct Dome {
    /// The dry sky's mean radiance over the upper hemisphere: what lights the
    /// weather's veil.
    mean: Vec3f,
    /// The open sky's (its clouds left out) on the same looks: what lit the clear air from above
    /// (`Env::measure_air_relight`).
    open_mean: Vec3f,
    /// The light it puts on a level surface.
    irradiance: Vec3f,
    /// The light the open sky (its clouds left out) put there.
    open: Vec3f,
    /// The dry sky as drawn as L1 moments over the upper hemisphere: its integral and its first moment along x, y, z
    /// (the floor's tilted faces, `floor::FloorLighting::tilt`).
    moments: [Vec3f; 4],
}

/// The term of the map that is its key ([`Env::sun`]), for a lookup without
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum KeyTerm {
    /// The studio key light (in either mode).
    Light,
    /// The sun's disc.
    Sun,
    /// The moon's disc, of which the key carries this share (its fade-in
    /// after dusk): that share is the key's light, the rest stays the sky's.
    Moon(f32),
    /// The sun found in an image that is the whole base (1b, B15): a file's
    /// sun, whose covering cone the renderer fills; no keyless bake.
    Image,
    /// Not a key ([`Env::split_sky_discs`]): the sun's and the moon's discs
    /// both left out, for a viewer that draws them itself.
    Discs,
    /// Not a key ([`Env::split_sky_discs`]): the discs left out and a white
    /// light of radiance 1 drawn where they are drawn, at every direction, so
    /// the map less the map with `Discs` is what of a disc there reaches the eye.
    DiscProbe,
}

/// The sun's and the moon's discs as a map draws them ([`Env::sky_discs`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkyDiscs {
    pub sun: Option<atmosphere::SunDiscLook>,
    pub moon: Option<night::MoonDiscLook>,
    /// How far below level both discs are cut, radians (`Atmosphere::horizon_dip`): 0 but from a viewer height over the
    /// planet's own ground, whose horizon dips below level.
    pub horizon_dip: f32,
}

/// The dome's looks (`Env::dome_light`): DOME_ROWS rows equally spaced in the
/// sine of the elevation (equal solid angles) of DOME_COLUMNS directions each,
/// every other row turned by half a column. The night sums the aurora's light
/// over the same looks (`NightSky::integrate_aurora`, Task 4c), so the ground
/// under a deck gains just what the deck's light gains (plan hdri-7 D9).
pub(crate) const DOME_ROWS: usize = 8;
pub(crate) const DOME_COLUMNS: usize = 32;

/// Look `i` of the dome's row `j`, and the row's sine of the elevation.
pub(crate) fn dome_look(j: usize, i: usize) -> (Vec3f, f32) {
    dome_point(j, i, 0.5, 0.5)
}

/// The direction at (`u`, `v`) (0..1 across the azimuth and up the sine) of the share of the dome look `i` of row `j`
/// stands for, and its sine of the elevation: (0.5, 0.5) is the look.
fn dome_point(j: usize, i: usize, u: f32, v: f32) -> (Vec3f, f32) {
    let sine = (j as f32 + v) / DOME_ROWS as f32;
    let elevation = sine.asin().to_degrees();
    let turn = if j % 2 == 0 { 0.5 } else { 0.0 };
    let azimuth = (i as f32 + turn + u - 0.5) * 360.0 / DOME_COLUMNS as f32;
    (dir_from_az_el(azimuth, elevation), sine)
}

/// How far round the sun (degrees) the droplets' peak reaches into the dome's shares (`Env::dome_light_at`): HG 0.97
/// (`cloud_light::droplet_phase`) is 2.7 degrees across at half its height and falls under the broad lobe some 8
/// degrees out.
const DOME_SUN_REACH_DEG: f32 = 8.0;
/// The most a share's looks stand apart (degrees, up and across) where the peak reaches it: under half its width.
const DOME_SUN_STEP_DEG: f32 = 1.0;

/// The elevations (radians) and the azimuths (degrees) the share of the dome look `i` of row `j` spans.
fn dome_cell_bounds(j: usize, i: usize) -> ((f32, f32), (f32, f32)) {
    let elevation = |k: usize| (k as f32 / DOME_ROWS as f32).min(1.0).asin();
    let turn = if j % 2 == 0 { 0.5 } else { 0.0 };
    let azimuth = |u: f32| (i as f32 + turn + u - 0.5) * 360.0 / DOME_COLUMNS as f32;
    ((elevation(j), elevation(j + 1)), (azimuth(0.0), azimuth(1.0)))
}

/// The droplets' peak round the sun along `sun` reaches into the share of the dome look `i` of row `j`: its nearest
/// point (the sun's elevation and azimuth each held inside the share's) lies within DOME_SUN_REACH_DEG of the sun.
fn dome_cell_near(j: usize, i: usize, sun: Vec3f) -> bool {
    let ((lo, hi), (a0, a1)) = dome_cell_bounds(j, i);
    let elevation = sun.y.clamp(-1.0, 1.0).asin();
    let mid = 0.5 * (a0 + a1);
    // (the sun's azimuth wrapped round the share's middle)
    let azimuth = mid + (az_el_from_dir(sun).0 - mid + 540.0).rem_euclid(360.0) - 180.0;
    let held = mid + (azimuth - mid).clamp(a0 - mid, a1 - mid);
    let near = dir_from_az_el(held, elevation.clamp(lo, hi).to_degrees());
    near.dot(sun) > DOME_SUN_REACH_DEG.to_radians().cos()
}

/// A dome share's means of two looks (`look` gives both along a direction): over its solid angle (`mean`), weighted by
/// the sine of the elevation as well (`up`, a level surface's light per share), and the first look's toward each axis
/// (`toward`, the floor's moments).
struct DomeCell {
    mean: [Vec3f; 2],
    up: [Vec3f; 2],
    toward: [Vec3f; 3],
}

/// The means of `look` over the share of the dome look `i` of row `j` stands for, from looks at the middles of equal
/// steps of the elevation and the azimuth no wider than DOME_SUN_STEP_DEG, each weighted by its own solid angle (the
/// cosine of its elevation), so no step near the zenith is wider than one near the horizon.
fn dome_cell(j: usize, i: usize, look: impl Fn(Vec3f) -> [Vec3f; 2]) -> DomeCell {
    let ((lo, hi), (a0, a1)) = dome_cell_bounds(j, i);
    let rows = (((hi - lo).to_degrees() / DOME_SUN_STEP_DEG).ceil() as usize).max(1);
    let columns = (((a1 - a0) * lo.cos() / DOME_SUN_STEP_DEG).ceil() as usize).max(1);
    let mut cell = DomeCell { mean: [Vec3f::default(); 2], up: [Vec3f::default(); 2], toward: [Vec3f::default(); 3] };
    let mut solid = 0.0;
    for b in 0..rows {
        let elevation = lo + (hi - lo) * (b as f32 + 0.5) / rows as f32;
        let w = elevation.cos();
        for a in 0..columns {
            let d = dir_from_az_el(a0 + (a1 - a0) * (a as f32 + 0.5) / columns as f32, elevation.to_degrees());
            let seen = look(d);
            for k in 0..2 {
                cell.mean[k] += seen[k] * w;
                cell.up[k] += seen[k] * (w * d.y);
            }
            cell.toward[0] += seen[0] * (w * d.x);
            cell.toward[1] += seen[0] * (w * d.y);
            cell.toward[2] += seen[0] * (w * d.z);
            solid += w;
        }
    }
    let scale = 1.0 / solid;
    for v in cell.mean.iter_mut().chain(cell.up.iter_mut()).chain(cell.toward.iter_mut()) {
        *v = *v * scale;
    }
    cell
}


/// Schlick's Fresnel for ice seen `down` (the sine of the depression) over a level surface (plan hdri-8 §3.8).
fn ice_fresnel(down: f32) -> f32 {
    floor::ICE_F0 + (1.0 - floor::ICE_F0) * (1.0 - down).powi(5)
}

/// How much of what the floor's lake mirrors along its mirror's one exact lookup `Env::floor_waters` lets through along
/// `d`: water's Fresnel at the facet `normal` it looks up by (`FloorFar::normal`) over its open water, ice's (its snow's
/// share left out, its blur's share too) over its ice, of which the texel keeps `kept` (`Env::mirror_kept`). What the
/// veil leaves to the strip's own veil where the lake mirrors it (`Env::base_layer`, as `Weather::mirror_share_sheened`): the
/// strip's light that lookup finds.
fn floor_mirror_share(d: Vec3f, normal: Vec3f, kept: f32, water: f32, ice: f32) -> f32 {
    let down = (-d.y).min(1.0);
    let frozen = ice_fresnel(down) * (1.0 - floor::ICE_SNOW_SHARE) * (1.0 - floor::ICE_ROUGHNESS);
    kept * (weather::water_fresnel((-d.dot(normal)).clamp(0.0, 1.0)) * water + frozen * ice)
}

/// One baked channel made safe for every consumer: NaN becomes 0, a negative
/// becomes 0 (radiance is never negative) and the rest stays finite. Layer
/// tests that need the raw values call `Env::radiance` directly.
fn clean_radiance(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(0.0, MAX_RADIANCE)
    }
}

/// A texel's RGB from a radiance: the array crossing plus the clean-up. Both
/// bakes go through this one function, which is what keeps them bit-identical.
fn texel(radiance: Vec3f) -> [f32; 3] {
    [clean_radiance(radiance.x), clean_radiance(radiance.y), clean_radiance(radiance.z)]
}

/// The serial bake behind `Env::bake`, over any radiance function.
fn bake_with(width: usize, radiance: &dyn Fn(Vec3f) -> Vec3f) -> EnvMap {
    EnvMap::from_fn(width, |d| texel(radiance(vec(d))))
}

/// The parallel bake behind `Env::bake_par` ([`bake_par_hot`]) without hot spots, over any radiance function.
#[cfg(test)]
fn bake_par_with(
    width: usize,
    radiance: &(dyn Fn(Vec3f) -> Vec3f + Sync),
    run: impl FnOnce(usize, &(dyn Fn(usize) + Sync)),
) -> EnvMap {
    bake_par_hot(width, radiance, &[], run)
}

/// The parallel bake behind `Env::bake_par`, over any radiance function, whose texels on the hot spots `hot` are
/// refined as `refine_hot_spots` refines them after a serial bake (`hot_texel`, by `hot_pattern`), each in its own
/// row's call: the serial bake and refinement, bit for bit, spread over the rows. A row keeps its refined texels aside
/// until every row has run: a bake cut short (a cancelled job) gets no refinement, as before, only the texel-centre
/// bake of the rows it ran.
fn bake_par_hot(
    width: usize,
    radiance: &(dyn Fn(Vec3f) -> Vec3f + Sync),
    hot: &[HotSpot],
    run: impl FnOnce(usize, &(dyn Fn(usize) + Sync)),
) -> EnvMap {
    // from_fn's size rounding, so the two bakes agree on every request.
    let width = width.max(2);
    let height = (width / 2).max(1);
    let spots = hot_reaches(hot, width, height);
    // Rows a cancelled run never reaches stay black, with the alpha every
    // texel carries.
    let mut data = vec![[0.0, 0.0, 0.0, 1.0]; width * height];
    // Each row's refined texels (column, texel), and how many rows ran.
    let refined: Vec<Mutex<Vec<(usize, [f32; 4])>>> = (0..height).map(|_| Mutex::new(Vec::new())).collect();
    let baked = AtomicUsize::new(0);
    {
        // One lock per row. Each row is written by one call, so the locks
        // never contend; they only let disjoint rows cross threads safely.
        let rows: Vec<Mutex<&mut [[f32; 4]]>> = data.chunks_exact_mut(width).map(Mutex::new).collect();
        let bake_row = |y: usize| {
            let (row, aside) = (rows.get(y).map(|row| row.lock()), refined.get(y).map(|aside| aside.lock()));
            if let (Some(Ok(mut row)), Some(Ok(mut aside))) = (row, aside) {
                // The same texel-centre arithmetic as EnvMap::from_fn, through
                // the same function, so the bits match.
                let v = (y as f32 + 0.5) / height as f32;
                for (x, out) in row.iter_mut().enumerate() {
                    let d = ibl::equirect_uv_to_dir([(x as f32 + 0.5) / width as f32, v]);
                    let c = texel(radiance(vec(d)));
                    *out = [c[0], c[1], c[2], 1.0];
                    if let Some(pattern) = hot_pattern(&spots, x, y, width, height) {
                        aside.push((x, hot_texel(radiance, x, y, width, height, pattern)));
                    }
                }
                baked.fetch_add(1, Ordering::Relaxed);
            }
        };
        run(height, &bake_row);
    }
    if baked.load(Ordering::Relaxed) >= height {
        for (y, aside) in refined.into_iter().enumerate() {
            for (x, t) in aside.into_inner().unwrap_or_default() {
                data[y * width + x] = t;
            }
        }
    }
    EnvMap { width, height, data }
}

/// Evaluates again, through `radiance`, every texel of `map` whose centre lies
/// within `reach` (radians) of `centre`, and every texel on the hot spots `hot`
/// as `refine_hot_spots` refines it, with the arithmetic of the bakes (texel
/// centres, `texel`'s clean-up), so a texel comes out as a bake through
/// `radiance` and its refinement would make it. The rows the cone and the spots
/// touch are spread by `run` as for [`bake_par_hot`]; a row it skips keeps the
/// map's texels.
fn rebake_cone(
    map: &mut EnvMap,
    centre: Vec3f,
    reach: f32,
    hot: &[HotSpot],
    radiance: &(dyn Fn(Vec3f) -> Vec3f + Sync),
    run: impl FnOnce(usize, &(dyn Fn(usize) + Sync)),
) {
    let (width, height) = (map.width, map.height);
    let cos_reach = reach.cos();
    let spots = hot_reaches(hot, width, height);
    let mut ys: Vec<usize> = envmap::rows_near(centre, reach, height).collect();
    ys.extend(spots.iter().flat_map(|spot| spot.rows.clone()));
    ys.retain(|&y| y < height);
    ys.sort_unstable();
    ys.dedup();
    let rows: Vec<Mutex<&mut [[f32; 4]]>> = map
        .data
        .chunks_exact_mut(width)
        .enumerate()
        .filter(|(y, _)| ys.binary_search(y).is_ok())
        .map(|(_, row)| Mutex::new(row))
        .collect();
    let bake_row = |i: usize| {
        if let (Some(&y), Some(Ok(mut row))) = (ys.get(i), rows.get(i).map(|row| row.lock())) {
            // bake_par_hot's texel-centre arithmetic, through the same
            // functions, so the bits match a bake's.
            let v = (y as f32 + 0.5) / height as f32;
            for (x, out) in row.iter_mut().enumerate() {
                if let Some(pattern) = hot_pattern(&spots, x, y, width, height) {
                    *out = hot_texel(radiance, x, y, width, height, pattern);
                    continue;
                }
                let d = ibl::equirect_uv_to_dir([(x as f32 + 0.5) / width as f32, v]);
                if vec(d).dot(centre) >= cos_reach {
                    let c = texel(radiance(vec(d)));
                    *out = [c[0], c[1], c[2], 1.0];
                }
            }
        }
    };
    run(rows.len(), &bake_row);
}

/// Re-evaluates the texels on and around each hot spot as the mean of
/// HOT_SAMPLES x HOT_SAMPLES sub-samples spread over the texel. A 0.5 degree
/// sun is smaller than a texel below 1K: at texel centres alone it lands on
/// one texel or none, and the map's sun energy swings from 0 to 2.5 times.
/// The texels a crossed disc can touch take its lattice instead
/// ([`hot_pattern`]), at every width until its texel centres alone give it
/// CROSSED_ROWS rows. Both bakes run this same serial pass, so they still
/// agree bit for bit.
fn refine_hot_spots(map: &mut EnvMap, radiance: &dyn Fn(Vec3f) -> Vec3f, hot: &[HotSpot]) {
    let (w, h) = (map.width, map.height);
    if w == 0 || h == 0 || map.data.len() != w * h {
        return;
    }
    let reaches = hot_reaches(hot, w, h);
    for spot in &reaches {
        for y in spot.rows.clone() {
            for x in 0..w {
                if spot.covers(x, y, w, h) {
                    // (a texel two spots reach takes the same pattern from either: `hot_pattern` reads them all)
                    let pattern = hot_pattern(&reaches, x, y, w, h).unwrap_or(HotPattern::Grid);
                    map.data[y * w + x] = hot_texel(radiance, x, y, w, h, pattern);
                }
            }
        }
    }
}

/// A small bright feature the bake refines ([`refine_hot_spots`]): its centre, in the frame of the map it is refined
/// in, and its angular radius (radians). It is crossed when what stands in front of it varies over it more finely
/// than the 8 x 8 grid can follow (a cloud's edge over the sun's disc, `DiscCovers::sun_crossed`): the texels it can
/// touch then take a lattice with CROSSED_ROWS rows across it ([`crossed_lattice`], [`DiscSquare`]), at every width
/// until its texel centres alone give it those rows. The moon's disc always is ([`Env::hot_spots`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct HotSpot {
    dir: Vec3f,
    radius: f32,
    crossed: bool,
}

impl HotSpot {
    /// A spot whose texels take the 8 x 8 grid.
    fn plain(dir: Vec3f, radius: f32) -> HotSpot {
        HotSpot { dir, radius, crossed: false }
    }
}

/// How a hot spot's texel is sampled ([`hot_texel`]).
#[derive(Clone, Copy, Debug, PartialEq)]
enum HotPattern {
    /// HOT_SAMPLES x HOT_SAMPLES sub-samples on a grid.
    Grid,
    /// A Fibonacci lattice of `points` sub-samples, the k-th in column k and in row k x `stride` (mod `points`),
    /// `stride` the Fibonacci number before `points`: every sub-sample has a row and a column of its own, and they
    /// spread evenly over the texel, so a band across it, however thin, is met as often as its share of the texel.
    Lattice { points: usize, stride: usize },
    /// Where the squares of crossed discs too small for the texel's lattice touch it ([`DiscSquare`]): that lattice
    /// over `piece`, the part of the texel their squares cover (as fractions of the texel, u from `piece[0]` to
    /// `piece[1]` and v from `piece[2]` to `piece[3]`), and the grid's sub-samples outside it for the rest of the
    /// texel, each part weighted by its share.
    Piece { points: usize, stride: usize, piece: [f32; 4] },
}

/// The fewest Fibonacci points, at least `want` (one for a NaN), and the Fibonacci number before it: a lattice's
/// `points` and `stride` ([`HotPattern::Lattice`]).
fn fibonacci_points(want: f32) -> (usize, usize) {
    let (mut stride, mut points) = (1usize, 1usize);
    while (points as f32) < want {
        let Some(next) = stride.checked_add(points) else { break };
        (stride, points) = (points, next);
    }
    (points, stride)
}

/// The lattice a crossed disc of angular radius `radius` takes over a whole texel `step` radians high: the fewest
/// Fibonacci points with CROSSED_ROWS rows across the disc's diameter, and at least CROSSED_LEAST where the 8 x 8 grid
/// would refine the disc anyway (it is under HOT_MAX_TEXELS texels wide). A disc under a texel tall takes CROSSED_ROWS
/// rows over the texel (377 points); where those put fewer than CROSSED_ROWS rows across it (under about 0.68 of a
/// texel tall) it is sampled over its own square instead ([`DiscSquare`]): spread over the whole texel, the points
/// that put CROSSED_ROWS rows across such a disc land nearly all beside it, the more the smaller it is in the texel
/// (64 wide, the sky meter's width, a 0.6 degree sun took 2584 points in each of its two texels, 24 of them on the
/// disc). None where the texel centres alone put CROSSED_ROWS rows across the disc (128 texels or more in radius):
/// one point would be the texel's centre, evaluated again. A 0.6 degree sun takes 377 points at 512 wide, 233 at
/// 1024, 89 at 2048, 55 at 4096, 21 at 8192 and 13 at 16384, and its square below 512.
fn crossed_lattice(radius: f32, step: f32) -> Option<HotPattern> {
    let across = 2.0 * radius;
    // (written so a NaN radius wants one point: no lattice)
    let rows = if across < step { CROSSED_ROWS } else { CROSSED_ROWS * step / across };
    let least = if radius < HOT_MAX_TEXELS * step { CROSSED_LEAST as f32 } else { 1.0 };
    let (points, stride) = fibonacci_points(rows.max(least));
    (points > 1).then_some(HotPattern::Lattice { points, stride })
}

/// How many sub-samples a row of a texel `step` radians wide takes where the bake refines a disc of angular radius
/// `radius` (`hot_reaches`): a crossed disc's lattice its points, a disc under HOT_MAX_TEXELS texels the grid's
/// HOT_SAMPLES; None where the texel is taken whole.
fn refined_spacing(radius: f32, crossed: bool, step: f32) -> Option<usize> {
    match (crossed, crossed_lattice(radius, step)) {
        (true, Some(HotPattern::Lattice { points, .. })) => Some(points),
        _ if radius < HOT_MAX_TEXELS * step => Some(HOT_SAMPLES),
        _ => None,
    }
}

/// How wide an outline in front of the disc at `centre` (`radius`, crossed or not) is ramped along `d` for a lookup
/// `texel` wide: the refinement's sub-sample spacing on the texels the disc can touch, else the texel.
fn edge_over_disc(d: Vec3f, centre: Vec3f, radius: f32, crossed: bool, texel: f32) -> f32 {
    if !(d.dot(centre) > (radius + 1.5 * texel).min(std::f32::consts::PI).cos()) {
        return texel;
    }
    refined_spacing(radius, crossed, texel).map_or(texel, |n| texel / n as f32)
}

/// A crossed disc too small in its texels for their lattice to put CROSSED_ROWS rows across it ([`crossed_lattice`]),
/// sampled where it is ([`HotPattern::Piece`]): the bounds of its outer edge in the map's u (round its centre's, so
/// they may pass 0 or 1; None where the disc holds a pole: the whole turn) and v, and the lattice rows a texel's height
/// of it takes, CROSSED_ROWS over the disc's diameter in texels. Each texel the square touches takes a lattice over
/// its part of the square, so the CROSSED_ROWS rows across the disc land on the disc, and the grid's sub-samples
/// outside the square stand for the rest of the texel. A lattice over the whole texel puts nearly all its points
/// beside such a disc, the more the narrower the map: 64 wide (the sky meter's width) Sunset's sun took 5552 samples
/// over its texels, 24 of them on the disc, and takes 888, 298 on the disc. From 64 to 384 wide (to 2048 for a 0.1
/// degree sun) the disc's light holds to about 0.5 % of a dense lattice's on Sunset's low suns, 1.2 % where Sunset's
/// own disc falls in two texels at 256 wide (the whole texel's lattice: 2.6 %).
#[derive(Clone, Copy, Debug)]
struct DiscSquare {
    u: Option<[f32; 2]>,
    v: [f32; 2],
    rows: f32,
}

impl DiscSquare {
    /// The square of the disc of angular radius `radius` round the unit `centre`, in a map whose texels are `step`
    /// radians high.
    fn new(centre: Vec3f, radius: f32, step: f32) -> DiscSquare {
        let [cu, cv] = ibl::dir_to_equirect_uv(arr(centre));
        // The disc reaches sin(dλ) = sin(radius) / cos(elevation) round its centre's azimuth, all the way round where
        // it holds a pole.
        let ring = (1.0 - centre.y * centre.y).max(0.0).sqrt();
        let reach = radius.sin();
        let u = (reach < ring).then(|| {
            let half = (reach / ring).asin() / std::f32::consts::TAU;
            [cu - half, cu + half]
        });
        let half = radius / std::f32::consts::PI;
        DiscSquare { u, v: [cv - half, cv + half], rows: CROSSED_ROWS * step / (2.0 * radius) }
    }

    /// The square's part of the texel (x, y) of a `w` x `h` map, as fractions of the texel `[u0, u1, v0, v1]` (the
    /// copy of the square within half a turn of the texel); None where it does not touch the texel.
    fn piece(&self, x: usize, y: usize, w: usize, h: usize) -> Option<[f32; 4]> {
        let (a0, a1) = match self.u {
            Some([u0, u1]) => {
                let turns = (0.5 * (u0 + u1) - (x as f32 + 0.5) / w as f32 + 0.5).floor();
                let at = |u: f32| ((u - turns) * w as f32 - x as f32).clamp(0.0, 1.0);
                (at(u0), at(u1))
            }
            None => (0.0, 1.0),
        };
        let at = |v: f32| (v * h as f32 - y as f32).clamp(0.0, 1.0);
        let (b0, b1) = (at(self.v[0]), at(self.v[1]));
        (a1 > a0 && b1 > b0).then_some([a0, a1, b0, b1])
    }
}

/// Grid sub-sample (i, j) of a texel lies in `piece` ([`HotPattern::Piece`]).
fn piece_holds(piece: [f32; 4], i: usize, j: usize) -> bool {
    let (fu, fv) = ((i as f32 + 0.5) / HOT_SAMPLES as f32, (j as f32 + 0.5) / HOT_SAMPLES as f32);
    fu >= piece[0] && fu < piece[1] && fv >= piece[2] && fv < piece[3]
}

/// A hot spot as the refinement reaches it in a `w` x `h` map (`hot_reaches`): the feature plus a texel's diagonal,
/// every texel it can touch. A crossed disc's lattice holds within its outer edge plus CROSSED_REACH_TEXELS
/// (`lattice`: the whole texel's pattern and that reach's cosine), over its square there where it is too small for
/// that pattern (`square`); the rest of the reach keeps the grid. A crossed disc the grid resolves (HOT_MAX_TEXELS
/// texels or wider) reaches only as far as its lattice.
struct HotReach {
    centre: Vec3f,
    cos_reach: f32,
    rows: std::ops::Range<usize>,
    lattice: Option<(HotPattern, f32)>,
    square: Option<DiscSquare>,
}

impl HotReach {
    /// The texel (x, y)'s centre lies within the reach.
    fn covers(&self, x: usize, y: usize, w: usize, h: usize) -> bool {
        self.rows.contains(&y) && Self::within(texel_dir(x, y, w, h), self.centre, self.cos_reach)
    }

    /// `d` lies within the cone of cosine `cos` round `centre` (spelled as the refinement always tested it, so a NaN
    /// counts as within).
    fn within(d: Vec3f, centre: Vec3f, cos: f32) -> bool {
        !(d.dot(centre) < cos)
    }
}

/// The direction of the texel (x, y)'s centre in a `w` x `h` map, as the bakes evaluate it.
fn texel_dir(x: usize, y: usize, w: usize, h: usize) -> Vec3f {
    let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
    vec(ibl::equirect_uv_to_dir([u, v]))
}

/// How the texel (x, y) of a `w` x `h` map is refined among the hot spots' `reaches`: None when none reaches it; the
/// whole texel's lattice with the most points among the crossed discs whose lattice reaches it; else, where squares
/// of crossed discs touch it ([`DiscSquare`]), the lattice over their part of it (the box round their pieces, at the
/// most rows a texel's height any of them takes), or the whole texel's lattice where that part holds every grid
/// sub-sample; else the grid.
fn hot_pattern(reaches: &[HotReach], x: usize, y: usize, w: usize, h: usize) -> Option<HotPattern> {
    let (mut reached, mut whole) = (false, None);
    // The squares' part of the texel and the most rows a texel's height any of them takes; the whole texel's lattice
    // with the most points among their discs, where the part holds every grid sub-sample.
    let mut pieces: Option<([f32; 4], f32)> = None;
    let mut whole_of_pieces = None;
    let most = |a: Option<HotPattern>, b: HotPattern| match (a, b) {
        (Some(HotPattern::Lattice { points, .. }), HotPattern::Lattice { points: more, .. }) if more <= points => a,
        _ => Some(b),
    };
    let mut d = None;
    for spot in reaches.iter().filter(|spot| spot.rows.contains(&y)) {
        let d = *d.get_or_insert_with(|| texel_dir(x, y, w, h));
        if !HotReach::within(d, spot.centre, spot.cos_reach) {
            continue;
        }
        reached = true;
        let Some((lattice, _)) = spot.lattice.filter(|&(_, cos)| HotReach::within(d, spot.centre, cos)) else {
            continue;
        };
        let Some(square) = spot.square else {
            whole = most(whole, lattice);
            continue;
        };
        // (a square that does not touch the texel leaves it to the grid: its disc lies inside it)
        if let Some(piece) = square.piece(x, y, w, h) {
            pieces = Some(match pieces {
                Some(([a0, a1, b0, b1], rows)) => {
                    ([piece[0].min(a0), piece[1].max(a1), piece[2].min(b0), piece[3].max(b1)], square.rows.max(rows))
                }
                None => (piece, square.rows),
            });
            whole_of_pieces = most(whole_of_pieces, lattice);
        }
    }
    if whole.is_some() {
        return whole;
    }
    if let Some((piece, rows)) = pieces {
        let outside = |k: &usize| !piece_holds(piece, k % HOT_SAMPLES, k / HOT_SAMPLES);
        if !(0..HOT_SAMPLES * HOT_SAMPLES).any(|k| outside(&k)) {
            return whole_of_pieces;
        }
        let (points, stride) = fibonacci_points(rows * (piece[3] - piece[2]));
        return Some(HotPattern::Piece { points, stride, piece });
    }
    reached.then_some(HotPattern::Grid)
}

/// The hot spots `refine_hot_spots` refines in a `w` x `h` map, with their reach; a feature as wide as
/// HOT_MAX_TEXELS texels or wider is resolved by the grid itself and left out, unless it is crossed and takes a
/// lattice ([`crossed_lattice`]).
fn hot_reaches(hot: &[HotSpot], w: usize, h: usize) -> Vec<HotReach> {
    if w == 0 || h == 0 {
        return Vec::new();
    }
    // One texel of latitude, in radians.
    let step = std::f32::consts::PI / h as f32;
    let mut reaches = Vec::new();
    for spot in hot {
        let (centre, radius) = (spot.dir, spot.radius);
        // The negated comparison also skips a NaN radius.
        if !centre.is_finite() || !(radius > 0.0) {
            continue;
        }
        let lattice = if spot.crossed { crossed_lattice(radius, step) } else { None };
        let wide = radius >= HOT_MAX_TEXELS * step;
        if wide && lattice.is_none() {
            continue;
        }
        let centre = centre.normalize();
        let lattice_reach = (radius + CROSSED_REACH_TEXELS * step).min(std::f32::consts::PI);
        let lattice = lattice.map(|pattern| (pattern, lattice_reach.cos()));
        // A disc the whole texel's lattice cannot put CROSSED_ROWS rows across (under about 0.68 of a texel tall) is
        // sampled over its own square.
        let square = match lattice {
            Some((HotPattern::Lattice { points, .. }, _)) if points as f32 * 2.0 * radius < CROSSED_ROWS * step => {
                Some(DiscSquare::new(centre, radius, step))
            }
            _ => None,
        };
        // The feature plus a texel's diagonal: every texel it can touch.
        let reach = if wide { lattice_reach } else { radius + 1.5 * step };
        let cos_reach = reach.min(std::f32::consts::PI).cos();
        let row = ibl::dir_to_equirect_uv(arr(centre))[1] * h as f32;
        let rows = reach / step;
        let y0 = (row - rows).floor().max(0.0) as usize;
        let y1 = ((row + rows).ceil().max(0.0) as usize).min(h);
        reaches.push(HotReach { centre, cos_reach, rows: y0..y1, lattice, square });
    }
    reaches
}

/// The texel (x, y) of a `w` x `h` map on a hot spot: the mean of the sub-samples `pattern` spreads over it (a sample
/// that is not finite counts as black), through `texel`'s clean-up.
fn hot_texel(
    radiance: &dyn Fn(Vec3f) -> Vec3f,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    pattern: HotPattern,
) -> [f32; 4] {
    let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
    let mut sum = Vec3f::default();
    let add = |into: &mut Vec3f, su: f32, sv: f32| {
        let s = radiance(vec(ibl::equirect_uv_to_dir([su, sv])));
        if s.is_finite() {
            *into += s;
        }
    };
    let grid = |i: usize, j: usize| {
        let at = |k: usize, n: usize| ((k as f32 + 0.5) / HOT_SAMPLES as f32 - 0.5) / n as f32;
        (u + at(i, w), v + at(j, h))
    };
    let mean = match pattern {
        HotPattern::Grid => {
            for j in 0..HOT_SAMPLES {
                for i in 0..HOT_SAMPLES {
                    let (su, sv) = grid(i, j);
                    add(&mut sum, su, sv);
                }
            }
            sum * (1.0 / (HOT_SAMPLES * HOT_SAMPLES) as f32)
        }
        HotPattern::Lattice { points, stride } => {
            for k in 0..points {
                let row = (k * stride) % points;
                let su = u + ((k as f32 + 0.5) / points as f32 - 0.5) / w as f32;
                add(&mut sum, su, v + ((row as f32 + 0.5) / points as f32 - 0.5) / h as f32);
            }
            sum * (1.0 / points as f32)
        }
        HotPattern::Piece { points, stride, piece: [a0, a1, b0, b1] } => {
            for k in 0..points {
                let row = (k * stride) % points;
                let fu = a0 + (a1 - a0) * ((k as f32 + 0.5) / points as f32);
                let fv = b0 + (b1 - b0) * ((row as f32 + 0.5) / points as f32);
                add(&mut sum, u + (fu - 0.5) / w as f32, v + (fv - 0.5) / h as f32);
            }
            let (mut rest, mut outside) = (Vec3f::default(), 0usize);
            for j in 0..HOT_SAMPLES {
                for i in (0..HOT_SAMPLES).filter(|&i| !piece_holds([a0, a1, b0, b1], i, j)) {
                    let (su, sv) = grid(i, j);
                    add(&mut rest, su, sv);
                    outside += 1;
                }
            }
            let share = (a1 - a0) * (b1 - b0);
            sum * (share / points as f32) + rest * ((1.0 - share) / outside.max(1) as f32)
        }
    };
    let c = texel(mean);
    [c[0], c[1], c[2], 1.0]
}

/// Test probes (the plan owner's D15): how often this thread did each piece
/// of the slow work a held drag must not repeat, so a test can say a piece
/// ran once, or not at all. Per thread, so tests running side by side do not
/// see each other's work; an `Env` is built and a serial bake runs on the
/// calling thread.
#[cfg(test)]
pub(crate) mod probe {
    use std::cell::Cell;

    /// The pieces counted.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum Work {
        /// A key measured from the map's drawing: `Studio::measured_key`,
        /// `Studio::measured_window_key`, `Env::disc_share`.
        Key,
        /// A gobo picture's summed-area table built (`gobo::shared_pass_table`).
        PassTable,
        /// A light picture's texels walked for its mean (`image_light::PictureMeans`).
        PictureMean,
        /// A worn face's normaliser sampled (`Imperfections::mean_raw`).
        WearNorm,
        /// A light picture's softened-mask table built (`image_light::SoftTable`, P1, P2).
        SoftMask,
        /// A soft shadow caster's coverage rastered (`caster::SoftCoverage::build`, R4).
        CasterSoft,
        /// A caster's bloom raster built (`caster::CasterBloom::build`, R5).
        CasterBloom,
        /// A nebula seed's sprites made (`nebulas::sprites_for`, plan hdri-7): once per seed, never per held tick.
        NebulaSprites,
    }

    thread_local! {
        static COUNTS: [Cell<usize>; 8] = const { [const { Cell::new(0) }; 8] };
    }

    /// One more of `work` on this thread.
    pub(crate) fn count(work: Work) {
        COUNTS.with(|counts| counts[work as usize].set(counts[work as usize].get() + 1));
    }

    /// How many of `work` this thread has done.
    pub(crate) fn counted(work: Work) -> usize {
        COUNTS.with(|counts| counts[work as usize].get())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preset_environments_are_the_presets_by_their_scene_names() {
        assert_eq!(PRESET_ENVIRONMENTS.len(), presets::PRESET_NAMES.len());
        for (name, preset) in PRESET_ENVIRONMENTS.iter().zip(presets::PRESET_NAMES) {
            let mut want = String::from(HDRI_PREFIX);
            want.extend(preset.chars().map(|c| if c == ' ' || c == '-' { '_' } else { c.to_ascii_lowercase() }));
            assert_eq!(*name, want);
            assert!(presets::preset(name.strip_prefix(HDRI_PREFIX).unwrap()).is_some(), "{name}");
        }
    }

    fn close(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    fn close3(a: Vec3f, b: Vec3f, eps: f32) -> bool {
        (a - b).length() <= eps
    }

    /// Direction-coded radiance: every channel in 0..1, so the bake's
    /// clean-up leaves it exactly as it is and a texel decodes back to the
    /// direction it was evaluated at.
    fn coded(d: Vec3f) -> Vec3f {
        (d + Vec3f::all(1.0)) * 0.5
    }

    /// The direction a `coded` texel was evaluated at.
    fn decoded(texel: [f32; 4]) -> Vec3f {
        vec3f(texel[0], texel[1], texel[2]) * 2.0 - Vec3f::all(1.0)
    }

    /// A deterministic spread of unit vectors (LCG, rejection-sampled from the unit ball).
    fn pseudo_random_dir(state: &mut u32) -> Vec3f {
        loop {
            let mut next = || {
                *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (*state >> 8) as f32 / 16_777_216.0 * 2.0 - 1.0
            };
            let d = vec3f(next(), next(), next());
            let length = d.length();
            if length > 0.1 && length <= 1.0 {
                return d / length;
            }
        }
    }

    /// Runs every index on four scoped threads, interleaved, as fan_out would.
    fn four_threads(n: usize, f: &(dyn Fn(usize) + Sync)) {
        std::thread::scope(|scope| {
            for t in 0..4 {
                scope.spawn(move || {
                    let mut i = t;
                    while i < n {
                        f(i);
                        i += 4;
                    }
                });
            }
        });
    }

    #[test]
    fn arr_and_vec_cross_the_boundary_losslessly() {
        let v = vec3f(0.25, -3.0, 1.0e-7);
        assert_eq!(arr(v), [0.25, -3.0, 1.0e-7]);
        assert_eq!(vec(arr(v)), v);
        assert_eq!(vec([1.0, 2.0, 3.0]), vec3f(1.0, 2.0, 3.0));
        // ibl's helpers take and return arrays; a round trip through them is
        // the whole boundary this module crosses.
        let d = vec(ibl::equirect_uv_to_dir(ibl::dir_to_equirect_uv(arr(vec3f(0.6, 0.0, -0.8)))));
        assert!(close3(d, vec3f(0.6, 0.0, -0.8), 1e-5), "{d:?}");
    }

    #[test]
    fn azimuth_and_elevation_follow_the_compass() {
        assert!(close3(dir_from_az_el(0.0, 0.0), vec3f(0.0, 0.0, -1.0), 1e-6), "azimuth 0 is north (-Z)");
        assert!(close3(dir_from_az_el(90.0, 0.0), vec3f(1.0, 0.0, 0.0), 1e-6), "azimuth 90 is east (+X)");
        assert!(close3(dir_from_az_el(180.0, 0.0), vec3f(0.0, 0.0, 1.0), 1e-6), "azimuth 180 is south (+Z)");
        assert!(close3(dir_from_az_el(270.0, 0.0), vec3f(-1.0, 0.0, 0.0), 1e-6), "azimuth 270 is west (-X)");
        assert!(dir_from_az_el(123.0, 90.0).y > 0.999_999);
        for az in (0..24).map(|i| i as f32 * 15.0) {
            for el in [-80.0f32, -45.0, -10.0, 0.0, 10.0, 45.0, 80.0] {
                let (a, e) = az_el_from_dir(dir_from_az_el(az, el));
                let da = ((a - az + 540.0).rem_euclid(360.0) - 180.0).abs();
                assert!(da < 1e-3 && close(e, el, 1e-3), "({az}, {el}) came back as ({a}, {e})");
                assert!((0.0..360.0).contains(&a));
            }
            // On the horizon, azimuth maps linearly onto ibl's u, from north
            // at the centre: u = 0.5 + az / 360 (mod 1). This is the one
            // place the compass meets the equirect convention.
            let u = ibl::dir_to_equirect_uv(arr(dir_from_az_el(az, 0.0)))[0];
            let want = (0.5 + az / 360.0).rem_euclid(1.0);
            let du = (u - want).abs().min(1.0 - (u - want).abs());
            assert!(du < 1e-5, "az {az}: u {u}, want {want}");
        }
        // The anchors of ibl's convention, through this module's helpers.
        assert!(close(ibl::dir_to_equirect_uv(arr(dir_from_az_el(0.0, 0.0)))[0], 0.5, 1e-6), "north at the centre");
        assert!(close(ibl::dir_to_equirect_uv(arr(dir_from_az_el(90.0, 0.0)))[0], 0.75, 1e-6), "+X at u = 0.75");
        assert!(close(ibl::dir_to_equirect_uv(arr(dir_from_az_el(270.0, 0.0)))[0], 0.25, 1e-6), "-X at u = 0.25");
        assert!(close(ibl::dir_to_equirect_uv(arr(dir_from_az_el(45.0, 60.0)))[1], 30.0 / 180.0, 1e-6), "v is the angle from the zenith");
        assert_eq!(az_el_from_dir(vec3f(0.0, 1.0, 0.0)), (0.0, 90.0));
        assert_eq!(az_el_from_dir(vec3f(0.0, -2.0, 0.0)), (0.0, -90.0));
        assert_eq!(az_el_from_dir(Vec3f::default()), (0.0, 0.0));
    }

    #[test]
    fn rotate_y_turns_counter_clockwise_seen_from_above() {
        let north = vec3f(0.0, 0.0, -1.0);
        let west = vec3f(-1.0, 0.0, 0.0);
        // ibl's sign (EnvMap::procedural, mat_ibl_dir): +90 takes -Z to -X.
        assert!(close3(rotate_y(north, 90.0), west, 1e-6), "north + 90 = west: {:?}", rotate_y(north, 90.0));
        assert!(close3(rotate_y(west, 90.0), vec3f(0.0, 0.0, 1.0), 1e-6), "west + 90 = south");
        assert!(close3(rotate_y(north, -90.0), vec3f(1.0, 0.0, 0.0), 1e-6), "north - 90 = east");
        assert_eq!(rotate_y(north, 0.0), north, "no turn is exact");
        let mut state = 7u32;
        for _ in 0..50 {
            let d = pseudo_random_dir(&mut state);
            let r = rotate_y(d, 37.0);
            assert!(close(r.y, d.y, 1e-6) && close(r.length(), 1.0, 1e-5), "elevation and length are kept");
            assert!(close3(rotate_y(r, -37.0), d, 1e-5), "the opposite turn undoes it");
            if d.y.abs() < 0.99 {
                // Counter-clockwise from above is a falling compass azimuth.
                let (a0, e0) = az_el_from_dir(d);
                let (a1, e1) = az_el_from_dir(r);
                let da = ((a1 - a0 + 37.0 + 540.0).rem_euclid(360.0) - 180.0).abs();
                assert!(da < 1e-2 && close(e0, e1, 1e-3), "{a0} - 37 came out as {a1}");
            }
        }
        // The same turn EnvMap::procedural applies: the preset is evaluated at
        // rotate_y(d, -rotation), so a feature at -Z lands at -X for +90.
        let sunset = EnvMap::procedural(&ibl::EnvPreset::Sunset, 64, 1.0, 90.0);
        let brightest = vec(sunset.brightest_direction());
        assert!(brightest.x < -0.9, "the sunset's sun moved from -Z to -X: {brightest:?}");
    }

    #[test]
    fn env_keeps_a_clamped_copy_and_bakes_a_clean_map() {
        let mut params = HdriParams { intensity_ev: 50.0, ..Default::default() };
        params.sky.clouds.coverage = f32::NAN;
        let env = Env::new(&params);
        assert_eq!(env.params().intensity_ev, 10.0);
        assert_eq!(env.params().sky.clouds.coverage, CloudParams::default().coverage);
        assert_eq!(params.intensity_ev, 50.0, "the caller's params are untouched");
        let map = env.bake(32);
        assert_eq!((map.width, map.height, map.data.len()), (32, 16, 32 * 16));
        assert!(map.data.iter().all(|t| t[3] == 1.0), "alpha is 1 everywhere");
        assert!(map.data.iter().all(|t| t[..3].iter().all(|v| v.is_finite() && *v >= 0.0)));
        // from_fn's size rounding is kept, so tiny requests still make a map.
        let tiny = env.bake(0);
        assert_eq!((tiny.width, tiny.height), (2, 1));
    }

    #[test]
    fn a_bake_cleans_every_channel() {
        // The one layer-free test of the clean-up: every other bake here is
        // already inside 0..1, so only this one fails if clean_radiance or
        // texel stops mapping NaN to 0, a negative to 0 and +inf to
        // MAX_RADIANCE (each channel on its own branch).
        let dirty = |_: Vec3f| vec3f(f32::NAN, -1.0, f32::INFINITY);
        let want = [0.0, 0.0, MAX_RADIANCE, 1.0];
        let serial = bake_with(16, &dirty);
        assert_eq!((serial.width, serial.height), (16, 8));
        assert!(serial.data.iter().all(|t| *t == want), "serial bake: {:?}", serial.data[0]);
        let parallel = bake_par_with(16, &dirty, four_threads);
        assert!(parallel.data.iter().all(|t| *t == want), "parallel bake: {:?}", parallel.data[0]);
        // And the minus-infinity and large-negative ends of the same branches.
        let low = |_: Vec3f| vec3f(f32::NEG_INFINITY, f32::MIN, f32::MAX);
        assert!(bake_with(8, &low).data.iter().all(|t| *t == [0.0, 0.0, MAX_RADIANCE, 1.0]));
    }

    #[test]
    fn env_can_be_shared_across_threads() {
        // bake_par hands &Env to worker threads; later layers must keep it Send + Sync.
        fn shareable<T: Send + Sync>() {}
        shareable::<Env>();
        shareable::<EnvSun>();
    }

    /// A caster's pattern only darkens (decision 8). Its light fields may
    /// still say otherwise: an add blend, a key, or a gobo asking to fill
    /// with sky and to be cast onto the backdrop. It still opens no window
    /// onto a second sky and throws no shadow onto the studio backdrop. The
    /// same entry as a light does both.
    #[test]
    fn a_caster_never_casts_on_the_backdrop_nor_opens_a_sky_window() {
        let entry = LightParams {
            blend: "add".to_string(),
            key: true,
            intensity_ev: 3.0,
            gobo: Some(GoboParams { fill_sky: true, project_on_backdrop: true, ..GoboParams::default() }),
            ..LightParams::new_caster()
        };
        let studio = |light: LightParams| HdriParams { mode: "studio".to_string(), lights: vec![light], ..HdriParams::default() };
        let as_light = Env::new(&studio(LightParams { kind: None, caster: None, ..entry.clone() }));
        assert!(as_light.window_sky.is_some() && as_light.backdrop_gobo.is_some(), "as a light it opens a window and casts");
        let as_caster = Env::new(&studio(entry.clone()));
        assert!(as_caster.window_sky.is_none(), "a caster opens no window onto the sky");
        assert!(as_caster.backdrop_gobo.is_none(), "a caster throws no shadow onto the backdrop");
        assert!(gobo::BackdropGobo::new(&[entry], &ImageSet::default()).is_none(), "nor when handed lights clamp() has not held");
    }

    /// D15 (M5): the key is measured only when the engine asks for it. The
    /// app's preview bakes never call `sun`, and a held drag of a gridded key
    /// paid 50 ms and more per bake for a key nobody read (the review: 85 to
    /// 90 ms held bakes of a key with fern, grid, doors and wear, against 9 to
    /// 10 ms with the key off). Each kind of key that takes a measurement: a
    /// studio key with everything hanging in front of it, a window filled
    /// with sky as the key, and a sun with a gel in front of its disc. A bake
    /// of either kind measures nothing; the first `sun` measures the key, and
    /// later calls and the keyless copy read that same key.
    #[test]
    fn the_key_is_measured_only_when_the_engine_asks_for_it() {
        use probe::{counted, Work};
        let serial = |n: usize, f: &(dyn Fn(usize) + Sync)| (0..n).for_each(f);
        let studio = |light: LightParams| HdriParams { mode: "studio".to_string(), lights: vec![light], ..HdriParams::default() };
        let gridded = LightParams {
            key: true,
            azimuth_deg: 30.0,
            elevation_deg: 35.0,
            width_deg: 40.0,
            height_deg: 30.0,
            aim: Some(AimParams { yaw_deg: 20.0, pitch_deg: 0.0, grid: 0.6, barn_doors: [30.0, 0.0, 20.0, 0.0] }),
            gobo: Some(GoboParams { kind: "fern".to_string(), distance: 0.3, ..GoboParams::default() }),
            imperfections: Some(ImperfectionParams { wrinkle: 0.5, dust: 0.5, weave: 0.5, seed: 7 }),
            ..LightParams::default()
        };
        let window = LightParams {
            key: true,
            azimuth_deg: 0.0,
            elevation_deg: 20.0,
            width_deg: 40.0,
            height_deg: 30.0,
            gobo: Some(GoboParams { fill_sky: true, ..GoboParams::default() }),
            ..LightParams::default()
        };
        let mut gelled_sun = sun_at(30.0);
        gelled_sun.lights.push(LightParams {
            azimuth_deg: 200.0,
            elevation_deg: 30.0,
            width_deg: 10.0,
            height_deg: 10.0,
            blend: "multiply".to_string(),
            rgb: Some([0.3, 0.5, 1.0]),
            ..LightParams::default()
        });
        for (name, params) in [("a gridded key", studio(gridded)), ("a window as the key", studio(window)), ("a gelled sun", gelled_sun)] {
            let before = counted(Work::Key);
            let env = Env::new(&params);
            let map = env.bake(32);
            assert_eq!(env.bake_par(32, serial), map);
            assert_eq!(counted(Work::Key), before, "{name}: a bake that never asks for the key measured it");
            let key = env.sun().expect("a key");
            let measured = counted(Work::Key);
            assert!(measured > before, "{name}: the first sun() measures the key");
            assert_eq!(env.sun(), Some(key), "{name}");
            assert!(env.bake_keyless_par(&map, serial).is_some(), "{name}");
            assert_eq!(counted(Work::Key), measured, "{name}: the key is measured once");
        }
    }

    /// D15 (L:229): a map whose build a newer request cancels stops in the
    /// first build of its seed's cloud noise and is None, in Sky mode and
    /// behind a studio's window filled with sky alike (its sky is a nested
    /// map of the same seed); one that is not cancelled is `new_with`'s, to
    /// the bit. A map with nothing slow to stop is built whatever the poll
    /// says. (Seeds no other test uses: the kept noise is shared.)
    #[test]
    fn a_cancelled_map_stops_in_its_first_cloud_noise() {
        let images = ImageSet::default();
        let volumetric = |seed: u32| {
            let mut p = HdriParams { seed, ..HdriParams::default() };
            p.sky.clouds.coverage = 0.6;
            p.sky.volumetric = Some(VolumetricParams { steps: 16, ..VolumetricParams::default() });
            p
        };
        let sky = volumetric(0x4837_0230);
        assert!(Env::new_cancellable(&sky, &images, &|| true).is_none(), "cancelled in the noise");
        let built = Env::new_cancellable(&sky, &images, &|| false).expect("not cancelled");
        assert_eq!(built.bake(16), Env::new(&sky).bake(16));
        let mut studio = volumetric(0x4837_0231);
        studio.mode = "studio".to_string();
        studio.lights.push(LightParams { gobo: Some(GoboParams { fill_sky: true, ..GoboParams::default() }), ..LightParams::default() });
        assert!(Env::new_cancellable(&studio, &images, &|| true).is_none(), "cancelled in the window's sky");
        assert!(Env::new_cancellable(&HdriParams::default(), &images, &|| true).is_some(), "nothing slow to stop");
    }

    #[test]
    fn bake_evaluates_texel_centres_with_row_zero_at_the_zenith() {
        let map = bake_with(64, &coded);
        let (w, h) = (map.width, map.height);
        assert_eq!((w, h), (64, 32));
        for y in 0..h {
            for x in 0..w {
                // The very arithmetic EnvMap::from_fn uses, so this is exact.
                let d = vec(ibl::equirect_uv_to_dir([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32]));
                let want = coded(d);
                assert_eq!(map.data[y * w + x], [want.x, want.y, want.z, 1.0], "texel ({x}, {y})");
            }
        }
        let at = |x: usize, y: usize| decoded(map.data[y * w + x]);
        assert!(at(20, 0).y > 0.99, "row 0 looks up");
        assert!(at(20, h - 1).y < -0.99, "the last row looks down");
        assert!(at(w / 2, h / 2).z < -0.99, "-Z (north) at the centre column");
        assert!(at(3 * w / 4, h / 2).x > 0.99, "+X at three quarters of the width");
        assert!(at(w / 4, h / 2).x < -0.99, "-X at a quarter of the width");
        assert!(at(0, h / 2).z > 0.99, "+Z at the seam");
    }

    #[test]
    fn the_centre_column_looks_north() {
        // The task's pin: bake(64) puts azimuth 0 (north) in the centre column.
        let uv = ibl::dir_to_equirect_uv(arr(dir_from_az_el(0.0, 0.0)));
        assert!(close(uv[0], 0.5, 1e-6) && close(uv[1], 0.5, 1e-6), "{uv:?}");
        let map = Env::new(&HdriParams::default()).bake(64);
        assert_eq!((map.width, map.height), (64, 32));
        let (x, y) = ((uv[0] * map.width as f32).floor() as usize, (uv[1] * map.height as f32).floor() as usize);
        assert_eq!((x, y), (32, 16), "the centre column of a 64-wide map");
        // With a direction-coded map the texel there faces north, and a
        // bilinear lookup at exactly u = 0.5 splits the two centre columns
        // symmetrically about -Z.
        let coded_map = bake_with(64, &coded);
        let texel = decoded(coded_map.data[y * 64 + x]);
        assert!(texel.z < -0.99 && texel.x.abs() < 0.06 && texel.y.abs() < 0.06, "{texel:?}");
        let north = decoded(coded_map.sample(arr(dir_from_az_el(0.0, 0.0))));
        assert!(close3(north, vec3f(0.0, 0.0, -1.0), 0.01), "{north:?}");
        let east = decoded(coded_map.sample(arr(dir_from_az_el(90.0, 0.0))));
        assert!(close3(east, vec3f(1.0, 0.0, 0.0), 0.01), "{east:?}");
        assert_eq!((uv[0] * 64.0).floor() as usize, 32);
        assert_eq!((ibl::dir_to_equirect_uv(arr(dir_from_az_el(90.0, 0.0)))[0] * 64.0).floor() as usize, 48);
    }

    #[test]
    fn parallel_bake_matches_the_serial_bake() {
        assert_eq!(bake_par_with(48, &coded, four_threads), bake_with(48, &coded));
        let env = Env::new(&HdriParams::default());
        assert_eq!(env.bake_par(32, four_threads), env.bake(32));
        assert_eq!(env.bake_par(0, four_threads), env.bake(0), "the same size rounding");
        // A serial runner (what the UI thread does) gives the same bits too.
        assert_eq!(bake_par_with(16, &coded, |n, f| (0..n).for_each(f)), bake_with(16, &coded));
    }

    /// The rows `Env::bake_rows_jittered_par` hands over at `jitter`, gathered into one map's texels.
    fn jittered_rows(env: &Env, width: usize, jitter: [f32; 2]) -> Vec<[f32; 4]> {
        let (w, h) = (width.max(2), (width.max(2) / 2).max(1));
        let texels = Mutex::new(vec![[-1.0f32; 4]; w * h]);
        env.bake_rows_jittered_par(width, jitter, four_threads, &|y, row| {
            assert_eq!(row.len(), w);
            texels.lock().unwrap()[y * w..(y + 1) * w].copy_from_slice(row);
        });
        texels.into_inner().unwrap()
    }

    /// Task 10 (the preview's antialiasing): without a jitter the row bake hands over the bake's rows bit for bit,
    /// the sun's disc refined as the bake refines it; a jitter moves the samples off the texel centres, and the texels
    /// on the disc stay their area average.
    #[test]
    fn an_unjittered_row_bake_is_the_bake() {
        let mut p = HdriParams { mode: "sky".to_string(), ..HdriParams::default() };
        p.sky.sun.mode = "manual".to_string();
        p.sky.sun.elevation_deg = 30.0;
        p.lights.push(LightParams::default());
        let env = Env::new(&p);
        for width in [64, 34] {
            let map = env.bake_par(width, four_threads);
            assert!(jittered_rows(&env, width, [0.0, 0.0]) == map.data, "width {width}: the unjittered rows are the bake's");
            let hot = hot_reaches(&env.hot_spots(), map.width, map.height);
            assert!(!hot.is_empty(), "width {width}: the sun's disc is refined");
            let jittered = jittered_rows(&env, width, [0.375, -0.125]);
            assert!(jittered != map.data, "width {width}: the jitter moved nothing");
            let (w, h) = (map.width, map.height);
            let mut on_disc = 0;
            for y in 0..h {
                for x in 0..w {
                    if hot.iter().any(|spot| spot.covers(x, y, w, h)) {
                        on_disc += 1;
                        assert_eq!(jittered[y * w + x], map.data[y * w + x], "width {width}: the disc's texel ({x}, {y})");
                    }
                }
            }
            assert!(on_disc > 0);
        }
        // A runner that skips rows hands over only the rows it ran.
        let handed = Mutex::new(Vec::new());
        env.bake_rows_jittered_par(16, [0.1, 0.1], |_, f| (0..8).filter(|y| y % 3 == 0).for_each(f), &|y, _| handed.lock().unwrap().push(y));
        assert_eq!(handed.into_inner().unwrap(), vec![0, 3, 6]);
    }

    #[test]
    fn rows_a_cancelled_run_skipped_stay_black() {
        let full = bake_par_with(16, &coded, |n, f| (0..n).for_each(f));
        let half = bake_par_with(16, &coded, |n, f| (0..n).filter(|i| i % 2 == 0).for_each(f));
        let w = full.width;
        for y in 0..full.height {
            let row = y * w..(y + 1) * w;
            if y % 2 == 0 {
                assert_eq!(half.data[row.clone()], full.data[row]);
            } else {
                assert!(half.data[row].iter().all(|t| *t == [0.0, 0.0, 0.0, 1.0]), "row {y} was skipped");
            }
        }
        // A runner that calls out of range is ignored, not a panic.
        let wild = bake_par_with(8, &coded, |n, f| (0..n + 5).for_each(f));
        assert_eq!(wild, bake_with(8, &coded));
    }

    #[test]
    fn hot_spots_keep_the_energy_of_a_disc_smaller_than_a_texel() {
        // A 4 degree disc of radiance 1 in a 64 x 32 map (5.6 degree texels):
        // sampled at texel centres alone it holds 0 to 2 times its energy.
        let radius = 2.0f32.to_radians();
        for az in [100.0f32, 101.4, 102.8, 104.2] {
            let centre = dir_from_az_el(az, 35.0);
            let disc = move |d: Vec3f| if d.dot(centre) >= radius.cos() { Vec3f::all(1.0) } else { Vec3f::default() };
            let mut map = bake_with(64, &disc);
            refine_hot_spots(&mut map, &disc, &[HotSpot::plain(centre, radius)]);
            let energy: f32 = map.data.iter().enumerate().map(|(i, t)| {
                let theta = ((i / map.width) as f32 + 0.5) / map.height as f32 * std::f32::consts::PI;
                t[0] * (std::f32::consts::TAU / map.width as f32) * (std::f32::consts::PI / map.height as f32) * theta.sin()
            }).sum();
            let want = std::f32::consts::TAU * (1.0 - radius.cos());
            assert!((energy / want - 1.0).abs() < 0.1, "az {az}: {energy} vs {want}");
        }
        // No hot spot, or a feature the grid resolves, leaves the map as it is.
        let plain = bake_with(64, &coded);
        let mut same = plain.clone();
        refine_hot_spots(&mut same, &coded, &[]);
        refine_hot_spots(&mut same, &coded, &[HotSpot::plain(vec3f(0.0, 1.0, 0.0), 1.0)]);
        assert_eq!(same, plain);
    }

    /// f(0..n) on every core, the results in index order: the sweeps below build
    /// an Env (and an atmosphere) per sample.
    fn sweep<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
        let next = AtomicUsize::new(0);
        let found = Mutex::new(Vec::with_capacity(n));
        let cores = std::thread::available_parallelism().map_or(4, |c| c.get()).min(16);
        std::thread::scope(|scope| {
            for _ in 0..cores {
                scope.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    let v = f(i);
                    found.lock().unwrap().push((i, v));
                });
            }
        });
        let mut found = found.into_inner().unwrap();
        found.sort_by_key(|(i, _)| *i);
        found.into_iter().map(|(_, v)| v).collect()
    }

    fn lum(v: Vec3f) -> f32 {
        crate::sky::luminance(v)
    }

    /// The default clear sky with the sun held at `elevation_deg` (manual mode).
    fn sun_at(elevation_deg: f32) -> HdriParams {
        let mut p = HdriParams::default();
        p.sky.sun.mode = "manual".to_string();
        p.sky.sun.elevation_deg = elevation_deg;
        p.sky.sun.azimuth_deg = 200.0;
        p
    }

    /// The sun of `sun_at(30.0)` (azimuth 200, 30 degrees up) 2 degrees under the bottom edge
    /// of a 40 x 30 degree leaves caster: its centre is 17 degrees above the sun on the sun's
    /// meridian, so its edge runs 15 degrees down from the centre, at 32. The sun shows in
    /// full beside it whatever the pattern, and its bloom, `strength` over `length_deg` above
    /// `threshold_ev`, eats into the leaves over it.
    fn sun_under_leaves(strength: f32, length_deg: f32, threshold_ev: f32) -> HdriParams {
        let mut p = sun_at(30.0);
        p.lights.push(LightParams {
            azimuth_deg: 200.0,
            elevation_deg: 47.0,
            width_deg: 40.0,
            height_deg: 30.0,
            gobo: Some(GoboParams { kind: "leaves".to_string(), density: 0.6, distance: 0.0, seed: 3, ..GoboParams::default() }),
            caster: Some(CasterParams { bloom_strength: strength, bloom_length_deg: length_deg, bloom_threshold_ev: threshold_ev, ..CasterParams::default() }),
            ..LightParams::new_caster()
        });
        p
    }

    /// The light the map draws over the leaves the sun's bloom reaches: luminance summed over
    /// a grid from 1 degree under the caster's edge to 11 degrees into it, 20 degrees either
    /// side of the sun.
    fn light_through_leaves(env: &Env) -> f64 {
        let mut sum = 0.0f64;
        for i in 0..81 {
            for j in 0..49 {
                sum += lum(env.radiance(dir_from_az_el(180.0 + 0.5 * i as f32, 31.0 + 0.25 * j as f32))) as f64;
            }
        }
        sum
    }

    /// What the sun's key would be with nothing fading it (a clear sky): the
    /// atmosphere's cone radiance, lifted as the Env lifts its sky once the true
    /// sun is under the horizon (`night::adaptation`), and the disc's outer limb in
    /// radians.
    fn unfaded_sun(p: &HdriParams) -> (Vec3f, f32) {
        let atmo = atmosphere::Atmosphere::new(atmosphere::sun_direction(&p.sky.sun), &p.sky.atmosphere, &p.sky.sun_disc);
        let lift = night::adaptation(atmo.sun_dir());
        let atmo = atmo.lifted(lift);
        (atmo.sun_cone_radiance(), atmo.sun_outer_radius())
    }

    /// The moon's key with nothing fading it: Some only once the sun is under -6 degrees.
    fn unfaded_moon(p: &HdriParams) -> Option<EnvSun> {
        let sun = atmosphere::sun_direction(&p.sky.sun);
        night::NightSky::new(&p.sky.night, p.seed, sun, night::star_hours(&p.sky.sun), p.sky.sun.latitude).moon_key()
    }

    #[test]
    fn the_suns_key_fades_out_with_the_visible_part_of_its_disc() {
        // The default disc is 0.53 degrees across with a 0.2 soft limb: its outer limb
        // is 0.29 degrees from its centre, so the key is full 0.29 degrees up, half
        // on the horizon and gone 0.29 degrees down, along a smoothstep. `e` is where
        // the disc is seen (the key's own elevation): the true sun is lower by the
        // refraction there.
        let reference = lum(unfaded_sun(&sun_at(0.0)).0);
        let samples = sweep(91, |i| {
            let e = 0.45 - 0.01 * i as f32;
            let p = sun_at(e - atmosphere::refraction(e.to_radians()).to_degrees());
            let (full, outer) = unfaded_sun(&p);
            (e, outer.to_degrees(), lum(full), Env::new(&p).sun())
        });
        let mut last: Option<(f32, f32)> = None;
        let mut half = None;
        for &(e, outer_deg, full, key) in &samples {
            let want = smoothstep(-outer_deg, outer_deg, e);
            match key {
                None => assert!(want <= 1.0e-3 && e < 0.0, "no key at {e} deg, where {want} of the disc shows"),
                Some(key) => {
                    assert!(key.validate().is_ok(), "{e} deg: {key:?}");
                    let got = lum(key.radiance);
                    assert!((got - full * want).abs() <= 2.0e-3 * full + 1.0e-3 * reference, "{e} deg: radiance {got} vs {full} x {want}");
                    // A fade, not a switch: no step over 0.01 degrees of elevation
                    // reaches a tenth of the key (the key before the step, or the
                    // key on the horizon where the fade has taken it below that:
                    // the haze dims a low sun by 3 % per 0.01 degree by itself),
                    // and the key only falls as the sun sinks.
                    if let Some((prev_e, prev)) = last {
                        assert!((got - prev).abs() < 0.1 * prev.max(reference), "{prev_e} -> {e} deg: {prev} -> {got}");
                        assert!(got <= prev * 1.0001, "{prev_e} -> {e} deg: the key rose from {prev} to {got}");
                    }
                    last = Some((e, got));
                    if e.abs() < 0.005 {
                        half = Some(got / full);
                    }
                }
            }
        }
        // Full above the limb, nothing below it, half on the horizon.
        let top = &samples[0];
        assert!((lum(top.3.expect("the sun is up").radiance) - top.2).abs() < 1.0e-3 * top.2, "full at {} deg", top.0);
        assert!(samples.last().unwrap().3.is_none(), "gone at {} deg", samples.last().unwrap().0);
        assert!((half.expect("a sample on the horizon") - 0.5).abs() < 0.01, "{half:?}");
    }

    #[test]
    fn the_moon_key_fades_in_as_the_sun_sinks_from_6_to_8_degrees() {
        // The sun is under -6 degrees and the moon is up; the moon's key waits for
        // -6 and takes -6 to -8 to arrive, so the key goes from nothing to the moon
        // by degrees instead of switching on.
        let reference = lum(unfaded_moon(&sun_at(-8.0)).expect("night, moon up").radiance);
        let samples = sweep(111, |i| {
            let e = -5.81 - 0.02 * i as f32;
            let p = sun_at(e);
            (e, unfaded_moon(&p), Env::new(&p).sun())
        });
        let mut last: Option<(f32, f32)> = None;
        for &(e, moon, key) in &samples {
            let want = smoothstep(6.0, 8.0, -e);
            if e > -6.0 {
                assert!(key.is_none() && moon.is_none(), "{e} deg: the twilight sky still outshines the moon, {key:?}");
                continue;
            }
            let moon = moon.expect("the moon is a key under -6 degrees");
            match key {
                None => assert!(want <= 1.0e-3, "no key at {e} deg, where the moon has {want} of its way in"),
                Some(key) => {
                    assert!(key.validate().is_ok(), "{e} deg: {key:?}");
                    assert!(key.dir.dot(moon.dir) > 0.99999, "{e} deg: the key points at the moon");
                    let got = lum(key.radiance);
                    let full = lum(moon.radiance);
                    assert!((got - full * want).abs() <= 2.0e-3 * full, "{e} deg: radiance {got} vs {full} x {want}");
                    if let Some((prev_e, prev)) = last {
                        assert!((got - prev).abs() < 0.1 * reference, "{prev_e} -> {e} deg: {prev} -> {got}");
                        assert!(got >= prev * 0.9999, "{prev_e} -> {e} deg: the key fell from {prev} to {got}");
                    }
                    last = Some((e, got));
                }
            }
        }
        // Gone at -6, the moon itself from -8 down.
        assert!(samples.iter().filter(|s| s.0 > -6.0).all(|s| s.2.is_none()));
        let (e, moon, key) = samples.last().unwrap();
        assert!((lum(key.expect("full moon").radiance) - lum(moon.unwrap().radiance)).abs() < 1.0e-3 * reference, "{e} deg");
    }

    #[test]
    fn the_key_has_no_jump_over_an_evening() {
        // 21 June at 45 N, every two minutes from 16:00 to 23:00: the sun sets about
        // 19:45, the moon (up, 30 degrees) takes over from 20:28 and has all of its
        // light by 20:44. Two minutes is as long as the sun takes to cross its own
        // limb, so a sample can step from nearly full to nearly nothing there: what
        // the sweep pins is that every sample is the sun's unfaded key times its
        // visible part, or the moon's times its fade, and that the key goes through
        // the middle of its fade at a sample, where a switch would not.
        let hours = |i: usize| 16.0 + i as f32 / 30.0;
        let samples = sweep(211, |i| {
            let mut p = HdriParams::default();
            p.sky.sun.hour = hours(i);
            let (full, outer) = unfaded_sun(&p);
            let sun = atmosphere::sun_direction(&p.sky.sun);
            let e = sun.y.asin();
            // (the sun's key goes with the disc as it is seen, lifted by the refraction; the moon's by the true depth)
            let seen = atmosphere::apparent_elevation(e);
            (p.sky.sun.hour, e.to_degrees(), lum(full), smoothstep(-outer, outer, seen), unfaded_moon(&p), Env::new(&p).sun())
        });
        let peak = samples.iter().map(|s| lum(s.5.map_or(Vec3f::default(), |k| k.radiance))).fold(0.0, f32::max);
        let mut state = 0; // 0 sun, 1 dark, 2 moon
        let mut mid_fade = false;
        let mut last: Option<f32> = None;
        for &(hour, e, full, weight, moon, key) in &samples {
            let got = key.map_or(0.0, |k| lum(k.radiance));
            assert!(got.is_finite(), "{hour} h");
            if weight > 0.0 {
                assert_eq!(state, 0, "{hour} h: the sun is back after dusk");
                assert!(key.is_some(), "{hour} h: the sun shows");
                assert!((got - full * weight).abs() <= 2.0e-3 * full, "{hour} h ({e} deg): {got} vs {full} x {weight}");
                mid_fade |= weight > 0.05 && weight < 0.95;
            } else if let Some(moon) = moon.filter(|_| e < -6.0) {
                let fade = smoothstep(6.0, 8.0, -e);
                state = 2;
                assert_eq!(key.is_some(), fade > 0.0, "{hour} h ({e} deg)");
                assert!((got - lum(moon.radiance) * fade).abs() <= 2.0e-3 * lum(moon.radiance), "{hour} h ({e} deg): {got} vs the moon's {} x {fade}", lum(moon.radiance));
                mid_fade |= fade > 0.05 && fade < 0.95;
            } else {
                state = state.max(1);
                assert!(key.is_none(), "{hour} h ({e} deg): a key in the dark");
            }
            // No gross jump from one sample to the next, at the coarse step.
            if let Some(prev) = last {
                assert!((got - prev).abs() < 0.05 * peak, "{hour} h: {prev} -> {got}");
            }
            last = Some(got);
        }
        assert_eq!(state, 2, "the evening ends in moonlight");
        assert!(mid_fade, "a sample falls inside a fade");
        assert!(samples.iter().filter(|s| s.5.is_none()).count() > 10, "the key is out for a while between sunset and the moon");
    }

    /// M6: the sun's key carries the whole irradiance the atmosphere lets
    /// through, through the f32 cone it stores: `EnvSun::irradiance` (and the
    /// renderer's light, the same product) gives it back to the float's
    /// rounding at the 0.1 degree minimum as at the 0.53 degree default. A
    /// cancellation-free cone in the producer lit the 0.1 degree sun 6 % too
    /// dark, because every consumer takes 1 - cos from the f32 cosine.
    #[test]
    fn the_suns_key_carries_its_irradiance_through_its_f32_cone() {
        for size_deg in [0.1f32, 0.53] {
            let mut p = sun_at(60.0);
            p.sky.sun_disc.size_deg = size_deg;
            p.sky.clouds.coverage = 0.0;
            p.sky.clouds.cirrus = 0.0;
            let env = Env::new(&p);
            let key = env.sun().expect("the sun is up");
            let want = env.atmo.as_ref().expect("sky mode").sun_irradiance();
            let got = key.irradiance();
            for (g, w) in [(got.x, want.x), (got.y, want.y), (got.z, want.z)] {
                assert!((g / w - 1.0).abs() < 1.0e-6, "{size_deg} deg: {g} for {w}");
            }
        }
    }

    /// N3: while the moon fades in after dusk its key carries `arrived` of the
    /// disc's light, so the map without its key keeps the rest of the disc:
    /// the lookup takes exactly that share off the disc and nothing beside
    /// it, and the keyless bake, which evaluates only the disc's reach again,
    /// is a whole bake through that lookup.
    #[test]
    fn a_moon_on_its_way_in_leaves_the_share_its_key_carries() {
        // A moon opposite the sun, nearly full, so its disc outshines the twilight behind it: the twilight is lifted as
        // the night is, and a crescent's middle (the default moon's from this sun) is its earthshine, under the
        // twilight at -7 degrees as in a real sky.
        let mut p = sun_at(-7.0);
        p.sky.night.moon_azimuth_deg = 20.0;
        let env = Env::new(&p);
        let (term, key) = env.key().expect("the moon is arriving");
        let KeyTerm::Moon(share) = term else { panic!("the moon is the key: {term:?}") };
        assert!((share - smoothstep(6.0, 8.0, 7.0)).abs() < 1.0e-3, "half way in: {share}");
        let d = key.dir.normalize();
        let all = env.radiance(d);
        let without = env.radiance_with(d, Some(KeyTerm::Moon(1.0)), Sampling::default());
        let kept = env.radiance_with(d, Some(term), Sampling::default());
        let disc = all - without;
        assert!(disc.y > without.y, "premise: the disc outshines the twilight behind it: {all:?} {without:?}");
        assert!(((all - kept) - disc * share).length() <= 1.0e-4 * disc.length(), "{all:?} - {kept:?} vs {share} x {disc:?}");
        let beside = rotate_y(d, 5.0);
        assert_eq!(env.radiance_with(beside, Some(term), Sampling::default()), env.radiance(beside), "nothing beside the disc changes");
        // The keyless bake against a whole bake through the same lookup.
        let map = env.bake(64);
        assert_eq!(env.bake_keyless_par(&map, |n, f| (0..n).for_each(f)), env.bake_without_key(64));
    }

    /// N1: the environment's own sun for the daylight switches is the sky's
    /// sun wherever it is: below the horizon under the moonlit preset, whose
    /// key is the moon; a studio has none.
    #[test]
    fn a_sky_reports_its_sun_below_the_horizon_and_a_studio_none() {
        let moonlit = Env::new(&presets::preset("Moonlit night").unwrap());
        let key = moonlit.sun().expect("the risen moon is the key");
        let daylight = moonlit.sun_dir().expect("a sky has its sun");
        assert!(key.dir.y > 0.4, "the moon is 30 degrees up: {key:?}");
        assert!(daylight.y < -0.4, "the sun is 30 degrees down: {daylight:?}");
        assert!(Env::new(&presets::preset("Three-point").unwrap()).sun_dir().is_none());
    }

    /// Redesign §5 (R5): bloom only thins a caster. Every texel with bloom is at most the map
    /// without the caster and at least the map with bloom off, for a short bloom, a long one,
    /// and one whose threshold the whole sky passes; and the bloom does thin somewhere.
    #[test]
    fn bloom_never_adds_light() {
        let open = Env::new(&sun_at(30.0)).bake(128);
        for (length_deg, threshold_ev) in [(8.0f32, 10.0f32), (20.0, 10.0), (20.0, -2.0)] {
            let on = Env::new(&sun_under_leaves(1.0, length_deg, threshold_ev)).bake(128);
            let off = Env::new(&sun_under_leaves(0.0, length_deg, threshold_ev)).bake(128);
            let mut thinner = 0;
            for ((a, b), c) in on.data.iter().zip(&off.data).zip(&open.data) {
                for k in 0..3 {
                    assert!(a[k] <= c[k] * (1.0 + 1.0e-5) + 1.0e-12, "bloom over {length_deg} deg above {threshold_ev} EV: {} is above the map without the caster, {}", a[k], c[k]);
                    assert!(a[k] >= b[k] * (1.0 - 1.0e-5) - 1.0e-12, "bloom over {length_deg} deg above {threshold_ev} EV: {} is under the map with bloom off, {}", a[k], b[k]);
                }
                if a[1] > b[1] * 1.001 + 1.0e-9 {
                    thinner += 1;
                }
            }
            assert!(thinner > 0, "bloom over {length_deg} deg above {threshold_ev} EV thins nothing");
        }
    }

    /// Redesign §5 (R5): more bloom strength or more bloom length thins more. Strength scales
    /// one raster, so the light only grows (to the paths' rounding); a longer length widens the
    /// kernel, so the light grows at every step.
    #[test]
    fn more_bloom_strength_or_length_thins_more() {
        let by_strength: Vec<f64> = [0.0f32, 0.25, 0.5, 1.0].iter().map(|&s| light_through_leaves(&Env::new(&sun_under_leaves(s, 8.0, 10.0)))).collect();
        assert!(by_strength.windows(2).all(|w| w[1] >= w[0] * (1.0 - 1.0e-6)), "by strength: {by_strength:?}");
        assert!(by_strength[3] > 1.01 * by_strength[0], "bloom 1 shows: {by_strength:?}");
        let by_length: Vec<f64> = [2.0f32, 5.0, 10.0, 20.0].iter().map(|&l| light_through_leaves(&Env::new(&sun_under_leaves(1.0, l, 10.0)))).collect();
        assert!(by_length.windows(2).all(|w| w[1] > w[0]), "by length: {by_length:?}");
    }

    /// Redesign §5 (R5): a threshold above everything behind the caster changes nothing, bit
    /// for bit: the pre-pass looks, keeps no raster, and the caster stays exactly its flag.
    /// The map is dimmed by 5 EV so nothing in it, the sun's disc included, comes near 2^20.
    #[test]
    fn a_bloom_threshold_above_everything_changes_nothing() {
        use probe::{counted, Work};
        let dim = |mut p: HdriParams| {
            p.intensity_ev = -5.0;
            p
        };
        let on = dim(sun_under_leaves(1.0, 20.0, 20.0));
        let off = dim(sun_under_leaves(0.0, 20.0, 20.0));
        let before = counted(Work::CasterBloom);
        let env = Env::new(&on);
        assert_eq!(counted(Work::CasterBloom), before + 1, "the pre-pass looked behind the caster");
        let sun = env.sun_dir().expect("a manual sun");
        assert!(lum(env.radiance(sun)) < 2.0f32.powf(20.0), "nothing in this map reaches 2^20: the sun is {}", lum(env.radiance(sun)));
        assert!(env.studio.caster(0).is_some_and(|c| c.bloom().is_none()), "nothing behind the caster is that bright, so no raster is kept");
        assert!(env.bake(64) == Env::new(&off).bake(64), "bit for bit the map with bloom off");
    }

    /// Redesign §5 (R5): bloom strength 0, or a bloom length of 0, builds nothing and changes
    /// nothing, even with a threshold the whole sky passes.
    #[test]
    fn bloom_strength_zero_changes_nothing() {
        use probe::{counted, Work};
        let plain = Env::new(&sun_under_leaves(0.0, 5.0, 10.0)).bake(64);
        for (name, p) in [("strength 0 over 45 degrees above -10 EV", sun_under_leaves(0.0, 45.0, -10.0)), ("length 0 at strength 1 above -10 EV", sun_under_leaves(1.0, 0.0, -10.0))] {
            let before = counted(Work::CasterBloom);
            let map = Env::new(&p).bake(64);
            assert_eq!(counted(Work::CasterBloom), before, "{name}: no pre-pass");
            assert!(map == plain, "{name}: bit for bit the caster without bloom");
        }
    }

    /// Redesign §5, decision 11 (R5): one raster per bloom caster per Env, built with the Env;
    /// the bakes (serial and parallel), the key and the keyless copy read it and build no
    /// other. None for bloom off, a disabled caster or one whose picture is missing.
    #[test]
    fn bloom_is_built_once_per_env_and_not_when_off() {
        use probe::{counted, Work};
        let serial = |n: usize, f: &(dyn Fn(usize) + Sync)| (0..n).for_each(f);
        let on = sun_under_leaves(1.0, 10.0, 10.0);
        let before = counted(Work::CasterBloom);
        let env = Env::new(&on);
        assert_eq!(counted(Work::CasterBloom), before + 1, "one bloom caster, one raster");
        let map = env.bake(32);
        assert!(env.bake_par(32, serial) == map);
        let _ = env.sun().expect("the sun is the key");
        assert!(env.bake_keyless_par(&map, serial).is_some());
        assert_eq!(counted(Work::CasterBloom), before + 1, "the bakes, the key and the keyless copy read that raster");
        let mut two = on.clone();
        two.lights.push(LightParams { azimuth_deg: 160.0, ..on.lights[0].clone() });
        let before = counted(Work::CasterBloom);
        let _ = Env::new(&two);
        assert_eq!(counted(Work::CasterBloom), before + 2, "two bloom casters, two rasters");
        let mut disabled = on.clone();
        disabled.lights[0].enabled = false;
        let mut missing = on.clone();
        missing.lights[0].gobo = Some(GoboParams { kind: "image".to_string(), image: "nowhere.png".to_string(), distance: 0.0, ..GoboParams::default() });
        for (name, p) in [("bloom strength 0", sun_under_leaves(0.0, 10.0, 10.0)), ("bloom length 0", sun_under_leaves(1.0, 0.0, 10.0)), ("a disabled caster", disabled), ("a caster whose picture is missing", missing)] {
            let before = counted(Work::CasterBloom);
            let _ = Env::new(&p);
            assert_eq!(counted(Work::CasterBloom), before, "{name}: no bloom raster");
        }
    }

    /// R5: the bloom is fixed per Env, so a row-parallel bake is the serial bake, bit for bit,
    /// at the reference width and at the widths the app bakes.
    #[test]
    fn a_bake_and_a_parallel_bake_agree_with_bloom() {
        for width in [CASTER_REFERENCE_WIDTH, 512, 64] {
            let env = Env::new_for_width(&sun_under_leaves(1.0, 10.0, 10.0), &ImageSet::default(), width, &|| false).expect("nothing cancels it");
            assert!(env.studio.caster(0).is_some_and(|c| c.bloom().is_some()), "width {width}: the sun blooms");
            assert!(env.bake_par(48, four_threads) == env.bake(48), "width {width}: the parallel bake is the serial one");
        }
    }

    /// M5: an Env whose casters' rasters (softness and bloom) are spread over four threads is
    /// the one built on this thread, bit for bit, at the held and released widths; a runner
    /// that skips rows, as an overtaken job's does, builds no map.
    #[test]
    fn an_env_whose_caster_rasters_are_spread_is_the_serial_one() {
        let images = ImageSet::default();
        let mut p = sun_under_leaves(1.0, 10.0, 10.0);
        p.lights[0].caster = Some(CasterParams { softness: 0.4, ..p.lights[0].caster_params() });
        p.lights.push(LightParams { azimuth_deg: 180.0, elevation_deg: 25.0, ..p.lights[0].clone() });
        for width in [512, CASTER_REFERENCE_WIDTH] {
            let serial = Env::new_for_width(&p, &images, width, &|| false).expect("nothing cancels it");
            let spread = Env::new_for_width_par(&p, &images, width, &|| false, &four_threads).expect("nothing cancels it");
            assert!((0..2).all(|i| spread.studio.caster(i).is_some_and(|c| c.bloom().is_some())), "width {width}: both casters bloom");
            assert!(spread.bake(48) == serial.bake(48), "width {width}: the rasters spread over four threads are the serial ones");
        }
        let skipping = |n: usize, row: &(dyn Fn(usize) + Sync)| (0..n).filter(|i| i % 2 == 0).for_each(row);
        assert!(Env::new_for_width_par(&p, &images, 512, &|| false, &skipping).is_none(), "a runner that skipped rows built a map");
    }

    /// R5 (N3): the keyless copy reads the raster the map was built with, its key included.
    /// It is the whole bake without the key, and the leaves the sun's bloom thins (outside
    /// its disc) are as thin in it as in the map. Had the copy built its bloom without the
    /// sun, they would be as dark as with bloom off.
    #[test]
    fn the_keyless_copy_reads_the_same_bloom() {
        let serial = |n: usize, f: &(dyn Fn(usize) + Sync)| (0..n).for_each(f);
        let env = Env::new(&sun_under_leaves(1.0, 10.0, 10.0));
        assert!(matches!(env.key(), Some((KeyTerm::Sun, _))), "the sun is the key");
        let map = env.bake(64);
        assert!(env.bake_keyless_par(&map, serial) == env.bake_without_key(64), "the copy is the whole bake without the key");
        let off = Env::new(&sun_under_leaves(0.0, 10.0, 10.0));
        let mut thinned = 0;
        for i in 0..40 {
            for j in 0..24 {
                let d = dir_from_az_el(194.0 + 0.3 * i as f32, 32.0 + 0.25 * j as f32);
                let with_key = env.radiance(d);
                let without = env.radiance_with(d, Some(KeyTerm::Sun), Sampling::default());
                assert!((with_key - without).length() <= 1.0e-6 * with_key.length().max(1.0e-12), "{:?}: {with_key:?} in the map, {without:?} in the copy", az_el_from_dir(d));
                if lum(with_key) > 1.01 * lum(off.radiance(d)) {
                    thinned += 1;
                }
            }
        }
        assert!(thinned > 20, "the sun's bloom thins the leaves over it ({thinned} of 960 directions)");
    }

    /// R5, the bloom's property 4: the sun's disc (0.53 degrees) is smaller than a cell of
    /// the raster at the reference width, and it is area-averaged into it. As it moves along
    /// the caster's edge in tenths of a degree, the bright light the raster holds stays within
    /// 5 % of its mean. Sampled at the cell centres alone, it swings from none to about twice.
    #[test]
    fn a_small_sun_behind_leaves_blooms_smoothly_as_it_moves() {
        let mut energies = Vec::new();
        for i in 0..=10 {
            let mut p = sun_under_leaves(1.0, 5.0, 10.0);
            p.sky.sun.azimuth_deg = 200.0 + 0.1 * i as f32;
            let env = Env::new(&p);
            let bloom = env.studio.caster(0).and_then(|c| c.bloom()).expect("the sun blooms");
            assert!(bloom.cell() > 2.0 * 0.265f32.to_radians().tan(), "the disc is smaller than a cell: {}", bloom.cell());
            energies.push(bloom.energy());
        }
        let mean = energies.iter().sum::<f64>() / energies.len() as f64;
        assert!(mean > 0.0, "{energies:?}");
        assert!(energies.iter().all(|e| (e / mean - 1.0).abs() < 0.05), "the bright light behind the caster as the sun moves: {energies:?}");
    }

    /// R5 review round 1: a disc far from the caster's centre is found where the caster's
    /// tangent plane puts it. The sun is 39 degrees out from the centre of a 70 x 40 degree
    /// leaves caster, past its side edge, where the plane stretches the disc by about 1.6
    /// outward; only the cells its projection reaches take the fine grid. As it climbs in
    /// tenths of a degree, the bright light the raster holds stays within 5 % of its mean.
    #[test]
    fn a_small_sun_far_off_the_casters_centre_blooms_smoothly_as_it_moves() {
        let mut energies = Vec::new();
        for i in 0..=10 {
            let mut p = sun_at(30.0 + 0.1 * i as f32);
            p.lights.push(LightParams {
                azimuth_deg: 245.0,
                elevation_deg: 30.0,
                width_deg: 70.0,
                height_deg: 40.0,
                gobo: Some(GoboParams { kind: "leaves".to_string(), density: 0.6, distance: 0.0, seed: 3, ..GoboParams::default() }),
                caster: Some(CasterParams { bloom_strength: 1.0, bloom_length_deg: 10.0, ..CasterParams::default() }),
                ..LightParams::new_caster()
            });
            let env = Env::new(&p);
            let bloom = env.studio.caster(0).and_then(|c| c.bloom()).expect("the sun blooms");
            energies.push(bloom.energy());
        }
        let mean = energies.iter().sum::<f64>() / energies.len() as f64;
        assert!(mean > 0.0, "{energies:?}");
        assert!(energies.iter().all(|e| (e / mean - 1.0).abs() < 0.05), "the bright light behind the caster as the sun climbs: {energies:?}");
    }

    /// R5: the pre-pass polls `cancelled`, so a map with a bloom caster stops in it and is
    /// None; one that is not cancelled is built; a map with no bloom to build is built
    /// whatever the poll says.
    #[test]
    fn a_cancelled_bloom_pre_pass_builds_no_map() {
        let images = ImageSet::default();
        assert!(Env::new_cancellable(&sun_under_leaves(1.0, 10.0, 10.0), &images, &|| true).is_none(), "cancelled in the pre-pass");
        assert!(Env::new_cancellable(&sun_under_leaves(1.0, 10.0, 10.0), &images, &|| false).is_some());
        assert!(Env::new_cancellable(&sun_under_leaves(0.0, 10.0, 10.0), &images, &|| true).is_some(), "no bloom: nothing slow to stop");
    }

    // ---- plan hdri-7: the night's bit-identity across commits ------------------------------------------------------

    /// Plan hdri-7: for a night block set by `set(p, on)`: absent, present but off, and on while the sun is up, every
    /// bake (serial, parallel, an export width), the key, the keyless copy and the strip's light are the base's.
    fn night_block_changes_nothing(set: &dyn Fn(&mut HdriParams, bool)) {
        use super::presets::preset;
        let same = |a: &HdriParams, b: &HdriParams, what: &str| {
            let (ea, eb) = (Env::new(a), Env::new(b));
            let (ma, mb) = (ea.bake(128), eb.bake(128));
            assert!(ma == mb, "{what}: the 128 bake");
            assert!(eb.bake_par(128, four_threads) == mb, "{what}: the parallel bake");
            assert_eq!(ea.sun(), eb.sun(), "{what}: the key");
            assert!(ea.bake_keyless_par(&ma, four_threads) == eb.bake_keyless_par(&mb, four_threads), "{what}: the keyless copy");
            assert!(ea.skyline_light() == eb.skyline_light(), "{what}: the strip's light");
            assert!(ea.bake(512) == eb.bake(512), "{what}: an export width");
        };
        for name in ["Moonlit night", "Starry night"] {
            let base = preset(name).unwrap();
            let mut off = base.clone();
            set(&mut off, false);
            same(&base, &off, &format!("{name}, the block off"));
            let mut day = base.clone();
            day.sky.sun.elevation_deg = 10.0;
            let mut day_on = day.clone();
            set(&mut day_on, true);
            same(&day, &day_on, &format!("{name}, the block on by day"));
        }
    }

    /// Plan hdri-7 §5: two bake widths show a layer alike. Two things are compared, each by `blocks_agree`: the light the
    /// layer draws (what it adds with the stars off on both sides) and, when its dust takes any, the share of the stars'
    /// light it takes (1 less `NightSky::star_transmittance` at each width's texel centres). The stars themselves stay
    /// out: they are points read at texel centres, so the star field alone differs by up to 82 % a block between 1024
    /// and 2048, and the light a dust takes off them carries that (the Milky Way's: a 10.5 % block), which is the stars'
    /// sampling, not the layer's. Held against released is 512 against 1024 (`held_and_released_agree`); an export
    /// width, 1024 against 2048 (each layer's `*_at_export_widths` test).
    ///
    /// The two make the whole layer only if everything that dims the stars goes through `star_transmittance`, so that is
    /// checked first, at every starlit texel centre of the `width` bake: `deep_sky` with the stars on is `deep_sky` with
    /// them off plus `stars` times `star_transmittance` (plus the stars a layer holds, which Star brightness scales too
    /// and no dust dims: the nebulas' embedded stars, `NightSky::embedded_stars`). A layer that dims the stars some other
    /// way fails there, instead of passing with its dimming unmeasured.
    fn widths_agree(base: &HdriParams, set: &dyn Fn(&mut HdriParams), width: usize, block_share: f32, total_share: f32, what: &str) {
        let lum = |t: &[f32; 4]| 0.2126 * t[0] + 0.7152 * t[1] + 0.0722 * t[2];
        let starless = |p: &HdriParams| {
            let mut p = p.clone();
            p.sky.night.star_brightness = 0.0;
            p
        };
        let mut on = base.clone();
        set(&mut on);
        let (on_dark, base_dark) = (starless(&on), starless(base));
        let added = |w: usize| {
            let (a, b) = (Env::new(&on_dark).bake_par(w, four_threads), Env::new(&base_dark).bake_par(w, four_threads));
            a.data.iter().zip(&b.data).map(|(x, y)| lum(x) - lum(y)).collect::<Vec<f32>>()
        };
        blocks_agree(&added(width), &added(2 * width), width, block_share, total_share, &format!("{what}, its light"));
        let (env, dark_env) = (Env::new(&on), Env::new(&on_dark));
        if let (Some(lit), Some(dark)) = (env.night.as_ref(), dark_env.night.as_ref()) {
            let (h, texel) = (width / 2, std::f32::consts::TAU / width as f32);
            let (mut starlit, mut dimmed) = (0usize, 0usize);
            for i in 0..width * h {
                let uv = [((i % width) as f32 + 0.5) / width as f32, ((i / width) as f32 + 0.5) / h as f32];
                let d = vec(ibl::equirect_uv_to_dir(uv));
                let stars = lit.stars(d);
                if stars.max_elem() <= 0.0 {
                    continue;
                }
                let t = lit.star_transmittance(d);
                let embedded = lit.embedded_stars(d) - dark.embedded_stars(d);
                let (got, want) = (lit.deep_sky(d, texel), dark.deep_sky(d, texel) + stars * t + embedded);
                assert!((got - want).length() <= 1.0e-5 * got.length().max(want.length()), "{what}: along {d:?} the stars are dimmed outside star_transmittance ({t}): {got:?} against {want:?}");
                starlit += 1;
                dimmed += (t < 1.0) as usize;
            }
            assert!(starlit > 0, "{what}: the premise: stars at the texel centres");
            println!("{what}: every dimming of the stars goes through star_transmittance ({dimmed} of {starlit} starlit texels dimmed)");
        }
        let taken = |w: usize| {
            let take = |d: Vec3f| vec3f(1.0 - env.night.as_ref().map_or(1.0, |n| n.star_transmittance(d)), 0.0, 0.0);
            bake_par_with(w, &take, four_threads).data.iter().map(|t| t[0]).collect::<Vec<f32>>()
        };
        let (held, released) = (taken(width), taken(2 * width));
        if held.iter().chain(&released).any(|t| *t > 0.0) {
            blocks_agree(&held, &released, width, block_share, total_share, &format!("{what}, the stars' light its dust takes"));
        } else {
            println!("{what}: it dims no star");
        }
    }

    /// `held` (`w` x `w / 2`) and `released` (twice as wide), box-averaged to `w`, agree in every 16 x 16 block holding at
    /// least a tenth of the largest block's, within `block_share`, and in total within `total_share`.
    fn blocks_agree(held: &[f32], released: &[f32], w: usize, block_share: f32, total_share: f32, what: &str) {
        let h = w / 2;
        let down: Vec<f32> = (0..h * w)
            .map(|i| {
                let (y, x) = (i / w, i % w);
                let at = |dy: usize, dx: usize| released[(2 * y + dy) * 2 * w + 2 * x + dx];
                0.25 * (at(0, 0) + at(0, 1) + at(1, 0) + at(1, 1))
            })
            .collect();
        let block = |m: &[f32], by: usize, bx: usize| (0..16).flat_map(|y| (0..16).map(move |x| (y, x))).map(|(y, x)| m[(by * 16 + y) * w + bx * 16 + x]).sum::<f32>() / 256.0;
        let blocks: Vec<(f32, f32)> = (0..h / 16).flat_map(|by| (0..w / 16).map(move |bx| (by, bx))).map(|(by, bx)| (block(held, by, bx), block(&down, by, bx))).collect();
        let most = blocks.iter().map(|(h, r)| h.abs().max(r.abs())).fold(0.0f32, f32::max);
        assert!(most > 0.0, "{what}: the premise: the layer adds something");
        let mut worst = 0.0f32;
        for (h, r) in blocks.iter().filter(|(h, r)| h.abs().max(r.abs()) >= 0.1 * most) {
            worst = worst.max((h - r).abs() / h.abs().max(r.abs()));
        }
        let (th, tr) = (held.iter().sum::<f32>(), down.iter().sum::<f32>());
        println!("{what}: {w} against {}, worst block {:.1} %, total {:.2} %", 2 * w, 100.0 * worst, 100.0 * (th - tr).abs() / tr.abs());
        assert!(worst <= block_share, "{what}: a block differs by {:.1} %", 100.0 * worst);
        assert!((th - tr).abs() <= total_share * tr.abs(), "{what}: the totals {th} and {tr}");
    }

    /// Plan hdri-7 §5: held (512) and released (1024) show a layer alike (`widths_agree` at 512).
    fn held_and_released_agree(base: &HdriParams, set: &dyn Fn(&mut HdriParams), block_share: f32, total_share: f32, what: &str) {
        widths_agree(base, set, 512, block_share, total_share, what);
    }

    /// Plan hdri-7 §5: a night layer `set` switches on sits where the stars do: what it adds along `d` (map frame) on an
    /// open sky goes through a closed deck only as the deck's coverage lets it, thick fog leaves under 1 % of it, and an
    /// opaque skyline texel hides it. A layer that `lights` the scene (the aurora) also lights the deck's underside and the
    /// fog a little: 10 % of what it adds is allowed there.
    fn a_layer_sits_behind_the_deck_the_fog_and_the_skyline(base: &HdriParams, set: &dyn Fn(&mut HdriParams), d: Vec3f, lights: bool) {
        let lum = crate::sky::luminance;
        let added = |p: &HdriParams| {
            let mut on = p.clone();
            set(&mut on);
            lum(Env::new(&on).radiance(d)) - lum(Env::new(p).radiance(d))
        };
        let open = added(base);
        assert!(open.abs() > 0.0, "the premise: the layer shows along {d:?}");
        let mut deck = base.clone();
        deck.sky.clouds.coverage = 1.0;
        deck.sky.clouds.sharpness = 1.0;
        let alpha = Env::new(&deck).clouds.as_ref().map_or(0.0, |layer| layer.sample(d).alpha);
        let through = added(&deck);
        let slack = if lights { 0.1 * open.abs() } else { 1.0e-3 * open.abs() };
        assert!(alpha > 0.9 && (through - open * (1.0 - alpha)).abs() <= slack + 1.0e-12, "a deck of coverage {alpha} passes {through} of {open}");
        let mut fog = base.clone();
        fog.sky.weather = Some(WeatherParams { kind: "fog".to_string(), fog: 1.0, ..WeatherParams::default() });
        // thick fog leaves under 1 % of a point layer; one that lights the scene also lights the fog a little
        let fog_slack = if lights { 0.1 } else { 0.01 };
        assert!(added(&fog).abs() < fog_slack * open.abs(), "thick fog lets {} of {open} through", added(&fog));
        let (w, h) = (64usize, 16usize);
        let mut images = ImageSet::default();
        images.skyline = Some(std::sync::Arc::new(skyline::SkylineBand { w, h, texels: vec![[0.5, 0.5, 0.5, 1.0]; w * h], dist: Vec::new(), light: Vec::new(), top_deg: 80.0, bottom_deg: -5.0, eye_m: 0.0 }));
        let mut city = base.clone();
        city.skyline = Some(SkylineParams { on: true, seed: 7, turn_deg: 0.0, lights_by_day: 0.0, settings: Default::default() });
        let mut city_on = city.clone();
        set(&mut city_on);
        assert_eq!(Env::new_with(&city_on, &images).radiance(d), Env::new_with(&city, &images).radiance(d), "an opaque skyline texel hides the layer");
    }

    /// Plan hdri-7 D9: a layer that rides with the stars lights nothing: the clouds' ambient, the dome, the ground's gain,
    /// the night's ground and the strip's light are what they were.
    fn a_point_layer_lights_nothing(set: &dyn Fn(&mut HdriParams)) {
        let mut p = super::presets::preset("Starry night").unwrap();
        p.sky.clouds.coverage = 0.5;
        let mut on = p.clone();
        set(&mut on);
        let (a, b) = (Env::new(&p), Env::new(&on));
        assert_eq!((a.cloud_ambient, a.dome, a.ground_gain), (b.cloud_ambient, b.dome, b.ground_gain));
        assert!(a.skyline_light() == b.skyline_light());
        let down = vec3f(0.0, -1.0, 0.0);
        assert_eq!(a.night.as_ref().unwrap().ground(down, Vec3f::all(1.0)), b.night.as_ref().unwrap().ground(down, Vec3f::all(1.0)));
    }

    /// The galactic centre of "Starry night" with the Milky Way at its defaults, in the map's frame (about 16 degrees
    /// up in the south at 22 h, 45 N).
    fn starry_centre() -> (HdriParams, Vec3f) {
        let base = super::presets::preset("Starry night").unwrap();
        assert_eq!(base.rotation_deg, 0.0, "the map frame is the world frame");
        let mut on = base.clone();
        on.sky.night.milky_way = Some(MilkyWayParams::default());
        let centre = Env::new(&on).night_features().expect("sky mode").galactic_centre.expect("the band draws");
        (base, centre)
    }

    #[test]
    fn the_milky_way_off_or_by_day_changes_nothing() {
        night_block_changes_nothing(&|p, on| p.sky.night.milky_way = Some(MilkyWayParams { on, ..MilkyWayParams::default() }));
    }

    #[test]
    fn the_milky_way_held_and_released_agree() {
        let base = super::presets::preset("Starry night").unwrap();
        // Turn 0: the stars stay where they are, so what the layer adds is the band and its dust
        held_and_released_agree(&base, &|p| p.sky.night.milky_way = Some(MilkyWayParams { turn_deg: 0.0, ..MilkyWayParams::default() }), 0.10, 0.03, "the Milky Way");
    }

    /// Plan hdri-7 §5 ("in exports at every width", design §7): 1024 against 2048, by the held rule.
    #[test]
    fn the_milky_way_agrees_at_export_widths() {
        let base = super::presets::preset("Starry night").unwrap();
        widths_agree(&base, &|p| p.sky.night.milky_way = Some(MilkyWayParams { turn_deg: 0.0, ..MilkyWayParams::default() }), 1024, 0.10, 0.03, "the Milky Way");
    }

    #[test]
    fn the_milky_way_sits_behind_the_weather_and_the_skyline() {
        let (base, centre) = starry_centre();
        assert!(centre.y > 0.1, "the premise: the centre is up ({centre:?})");
        let d = (centre + vec3f(0.0, 0.05, 0.0)).normalize();
        a_layer_sits_behind_the_deck_the_fog_and_the_skyline(&base, &|p| p.sky.night.milky_way = Some(MilkyWayParams::default()), d, false);
    }

    #[test]
    fn the_milky_way_lights_nothing() {
        a_point_layer_lights_nothing(&|p| p.sky.night.milky_way = Some(MilkyWayParams::default()));
    }

    /// The feature is the map's: None in Studio mode; with the band, the turned centre; without, none.
    #[test]
    fn the_night_features_are_in_the_maps_frame() {
        let (base, centre) = starry_centre();
        assert_eq!(Env::new(&base).night_features(), Some(night::NightFeatures::default()));
        assert!((centre.length() - 1.0).abs() < 1.0e-5);
        assert_eq!(Env::new(&HdriParams { mode: "studio".to_string(), ..base }).night_features(), None);
    }

    #[test]
    fn the_nebulas_off_or_by_day_change_nothing() {
        night_block_changes_nothing(&|p, on| p.sky.night.nebulas = Some(NebulaParams { on, ..NebulaParams::default() }));
    }

    /// The gas's filaments and the Realism clamp are thresholded, so a coarse level's mean moves a little: the nebulas'
    /// held-vs-released rule is 20 % a block and 10 % in total (the Milky Way's and the aurora's: 10 % and 3 %). Over the
    /// band (Task 3b), at their defaults, they hold its knots too, by the same rule.
    #[test]
    fn the_nebulas_held_and_released_agree() {
        let base = super::presets::preset("Starry night").unwrap();
        held_and_released_agree(&base, &|p| p.sky.night.nebulas = Some(NebulaParams { amount: 1.0, size: 2.0, ..NebulaParams::default() }), 0.20, 0.10, "the nebulas");
        let mut band = base.clone();
        band.sky.night.milky_way = Some(MilkyWayParams { turn_deg: 0.0, ..MilkyWayParams::default() });
        held_and_released_agree(&band, &|p| p.sky.night.nebulas = Some(NebulaParams::default()), 0.20, 0.10, "the nebulas and their knots over the band");
    }

    /// Plan hdri-7 §5 ("in exports at every width"): 1024 against 2048, by the nebulas' held rule.
    #[test]
    fn the_nebulas_agree_at_export_widths() {
        let base = super::presets::preset("Starry night").unwrap();
        widths_agree(&base, &|p| p.sky.night.nebulas = Some(NebulaParams { amount: 1.0, size: 2.0, ..NebulaParams::default() }), 1024, 0.20, 0.10, "the nebulas");
        let mut band = base.clone();
        band.sky.night.milky_way = Some(MilkyWayParams { turn_deg: 0.0, ..MilkyWayParams::default() });
        widths_agree(&band, &|p| p.sky.night.nebulas = Some(NebulaParams::default()), 1024, 0.20, 0.10, "the nebulas and their knots over the band");
    }

    #[test]
    fn the_nebulas_sit_behind_the_weather_and_the_skyline() {
        let base = super::presets::preset("Starry night").unwrap();
        let set = |p: &mut HdriParams| p.sky.night.nebulas = Some(NebulaParams { amount: 1.0, size: 2.0, ..NebulaParams::default() });
        let mut on = base.clone();
        set(&mut on);
        let clouds = Env::new(&on).night_features().unwrap().nebulas;
        // the centre, well up, where the clouds add the most (a dark cloud adds only where a star stands behind it)
        let lum = |p: &HdriParams, d: Vec3f| crate::sky::luminance(Env::new(p).radiance(d));
        let (d, _) = clouds
            .iter()
            .filter(|(c, _)| c.y > 0.25 && c.y < 0.9)
            .map(|(c, _)| (*c, (lum(&on, *c) - lum(&base, *c)).abs()))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .expect("the premise: a cloud well up");
        a_layer_sits_behind_the_deck_the_fog_and_the_skyline(&base, &set, d, false);
    }

    #[test]
    fn the_nebulas_light_nothing() {
        a_point_layer_lights_nothing(&|p| p.sky.night.nebulas = Some(NebulaParams { amount: 1.0, ..NebulaParams::default() }));
    }

    /// A map with nebulas bakes the same on one thread and on four (the sprites' rows fill on whichever thread reads
    /// them first: a seed no other test uses, so this bake fills them).
    #[test]
    fn a_bake_with_nebulas_is_its_parallel_bake() {
        let mut p = super::presets::preset("Starry night").unwrap();
        p.sky.night.nebulas = Some(NebulaParams { amount: 1.0, size: 3.0, seed: 0x51ab_0004, ..NebulaParams::default() });
        let env = Env::new(&p);
        let parallel = env.bake_par(64, four_threads);
        assert!(env.bake(64) == parallel);
        p.sky.night.milky_way = Some(MilkyWayParams::default());
        p.sky.night.nebulas = Some(NebulaParams { amount: 1.0, size: 3.0, seed: 0x51ab_0005, ..NebulaParams::default() });
        p.sky.night.aurora = Some(AuroraParams { folds: 0.8, rays: 0.8, ..AuroraParams::default() });
        let env = Env::new(&p);
        let parallel = env.bake_par(64, four_threads);
        assert!(env.bake(64) == parallel, "the three layers together");
    }

    #[test]
    fn the_aurora_off_or_by_day_changes_nothing() {
        night_block_changes_nothing(&|p, on| p.sky.night.aurora = Some(AuroraParams { on, ..AuroraParams::default() }));
    }

    /// The three blocks together, absent against off, and on by day: the base's maps (D13).
    #[test]
    fn the_three_off_together_change_nothing() {
        night_block_changes_nothing(&|p, on| {
            p.sky.night.milky_way = Some(MilkyWayParams { on, ..MilkyWayParams::default() });
            p.sky.night.nebulas = Some(NebulaParams { on, ..NebulaParams::default() });
            p.sky.night.aurora = Some(AuroraParams { on, ..AuroraParams::default() });
        });
    }

    #[test]
    fn the_aurora_held_and_released_agree() {
        let base = super::presets::preset("Starry night").unwrap();
        held_and_released_agree(&base, &|p| p.sky.night.aurora = Some(AuroraParams { folds: 0.8, rays: 0.8, ..AuroraParams::default() }), 0.10, 0.03, "the aurora");
    }

    /// Plan hdri-7 §5 ("in exports at every width"): 1024 against 2048, by the held rule.
    #[test]
    fn the_aurora_agrees_at_export_widths() {
        let base = super::presets::preset("Starry night").unwrap();
        widths_agree(&base, &|p| p.sky.night.aurora = Some(AuroraParams { folds: 0.8, rays: 0.8, ..AuroraParams::default() }), 1024, 0.10, 0.03, "the aurora");
    }

    #[test]
    fn the_aurora_sits_behind_the_weather_and_the_skyline() {
        let base = super::presets::preset("Starry night").unwrap();
        let set = |p: &mut HdriParams| p.sky.night.aurora = Some(AuroraParams::default());
        let mut on = base.clone();
        set(&mut on);
        let middle = Env::new(&on).night_features().unwrap().aurora_middle.expect("the arc draws");
        let (az, el) = az_el_from_dir(middle);
        a_layer_sits_behind_the_deck_the_fog_and_the_skyline(&base, &set, dir_from_az_el(az, el + 3.0), true);
    }

    /// Plan 1b D1: a diffuse sky source is never a key. With the aurora on and no moon there is no key; with the moon
    /// up the key, the hot spots and what the keyless copy takes off are what they were without it.
    #[test]
    fn the_aurora_is_never_a_key() {
        use super::presets::preset;
        let with = |mut p: HdriParams| {
            p.sky.night.aurora = Some(AuroraParams::default());
            p
        };
        let starry = preset("Starry night").unwrap();
        assert!(Env::new(&starry).sun().is_none() && Env::new(&with(starry)).sun().is_none(), "no key from the aurora");
        let moonlit = preset("Moonlit night").unwrap();
        let (off, on) = (Env::new(&moonlit), Env::new(&with(moonlit.clone())));
        assert!(off.sun().is_some());
        assert_eq!(off.sun(), on.sun(), "the moon's key, bit for bit");
        assert_eq!(off.hot_spots(), on.hot_spots());
        let (map_off, map_on) = (off.bake(128), on.bake(128));
        let (cut_off, cut_on) = (off.bake_keyless_par(&map_off, four_threads).unwrap(), on.bake_keyless_par(&map_on, four_threads).unwrap());
        for i in 0..map_on.data.len() {
            for c in 0..3 {
                let (taken_off, taken_on) = (map_off.data[i][c] - cut_off.data[i][c], map_on.data[i][c] - cut_on.data[i][c]);
                assert!((taken_on - taken_off).abs() <= 1.0e-5 * map_on.data[i][c].abs().max(1.0e-12), "texel {i}: the keyless copy takes {taken_on}, without the aurora {taken_off}");
            }
        }
    }

    /// Plan hdri-7 D9: the aurora's light is in the open dome too, so the ground's gain stays a cover ratio: under a sky
    /// all but clear it is what it was without the aurora, and under a closed deck the ground gains only what the deck's
    /// own light gains (the night ground's light times the gain is the deck's light: their ratios, with the aurora and
    /// without, agree). The deck's gain is not held to 1 (the plan's absolute form, gain <= 1, fails at the base without
    /// the aurora; this ratio form is the controller's ruling, 2026-10-24): since plan 6's `cloud_ambient` a closed
    /// night deck, lit by the sky's mean, already puts more on the ground than the open sky does (Starry night:
    /// (2.17, 1.46, 0.74) without the aurora).
    #[test]
    fn the_auroras_light_keeps_the_ground_gain_a_cover_ratio() {
        let mut thin = super::presets::preset("Starry night").unwrap();
        // X2 (design §1.2) thins a deck under 0.1 to nothing, so 0.001 draws no hair any more. 0.08 draws one in about
        // eight of the dome's 256 looks (summed alpha about 2.2), as 0.001 did in nine (2.5) before X2. 0.06 would
        // leave one look, at density 0.002.
        thin.sky.clouds.coverage = 0.08;
        let hair = Env::new(&thin);
        let looks = (0..DOME_ROWS)
            .flat_map(|j| (0..DOME_COLUMNS).map(move |i| dome_look(j, i).0))
            .filter(|&d| hair.clouds.as_ref().is_some_and(|layer| layer.sample(d).alpha > 0.0))
            .count();
        assert!(looks >= 4, "the premise: the hair of cloud draws in {looks} of the dome's looks");
        let with = |p: &HdriParams| {
            let mut q = p.clone();
            q.sky.night.aurora = Some(AuroraParams { strength: 5.0, ..AuroraParams::default() });
            q
        };
        let (a, b) = (hair.ground_gain, Env::new(&with(&thin)).ground_gain);
        // within 0.5 %: the hair of cloud (about eight of the dome's looks) is lit by the night's mean, the aurora in it,
        // and covers a little of it, two small terms of either sign that the aurora's shape moves (Task 4c, 2026-10-24,
        // with nine looks at coverage 0.001 before X2: 0.08 % at the default before the ribbons folded but 0.10 to 0.16 %
        // at its other Folds, 0.16 to 0.28 % after, 0.14 to 0.22 % after its fix round); without the aurora in the open
        // dome the gain would grow by its share of the sky's light, 35 to 52 % here
        println!("the ground's gain under a hair of cloud ({looks} looks): {a:?}, with the aurora {b:?}");
        assert!((a - b).length() < 5.0e-3, "{a:?} against {b:?} with the aurora");
        let mut deck = thin.clone();
        deck.sky.clouds.coverage = 1.0;
        let (off, on) = (Env::new(&deck), Env::new(&with(&deck)));
        assert!(on.night.as_ref().unwrap().has_aurora() && off.night.as_ref().unwrap().moon_disc().is_none(), "the premise: the aurora draws, no moon");
        let down = vec3f(0.0, -1.0, 0.0);
        let ground = |e: &Env| e.night.as_ref().unwrap().ground(down, Vec3f::all(1.0)) * e.ground_gain;
        let (ground_off, ground_on) = (ground(&off), ground(&on));
        let (lit_off, lit_on) = (off.dome_light().irradiance, on.dome_light().irradiance);
        // the night sums the aurora over the dome's own looks (Task 4c), so to within the glow's two quadratures (0.07 % at
        // most); without the aurora in the open dome the ground would grow by its own share of the aurora's light more
        let channels = |v: Vec3f| [v.x, v.y, v.z];
        let (ground_off, ground_on, lit_off, lit_on) = (channels(ground_off), channels(ground_on), channels(lit_off), channels(lit_on));
        for c in 0..3 {
            let (grew, deck_grew) = (ground_on[c] / ground_off[c], lit_on[c] / lit_off[c]);
            assert!(deck_grew > 1.0 && (grew / deck_grew - 1.0).abs() < 1.0e-2, "channel {c}: the ground under the deck grows x{grew}, the deck's light x{deck_grew}");
        }
    }

    /// The aurora is in the strip's light (D9): its rings turn green toward it, and away from it they are what they were.
    #[test]
    fn the_aurora_reaches_the_strips_rings() {
        let base = super::presets::preset("Starry night").unwrap();
        let mut on = base.clone();
        on.sky.night.aurora = Some(AuroraParams { height_deg: 8.0, ..AuroraParams::default() });
        let (a, b) = (Env::new(&base).skyline_light(), Env::new(&on).skyline_light());
        let north = skyline::RING / 2;
        assert!(b.ring_high[north][1] > a.ring_high[north][1], "north: {:?} against {:?}", b.ring_high[north], a.ring_high[north]);
        assert_eq!(b.ring_high[0], a.ring_high[0], "south");
        assert!(b.ambient_rgb[1] > a.ambient_rgb[1], "the city's ambient gains its light");
    }

    /// Plan hdri-7 §4 ("it shows ... in the wet ground automatically, because those mirror the sky"): the engine's wet
    /// ground mirrors `sky_layers` at (x, -y, z) (plan 6 Task 4's `seen`), so under Wet ground 1.00 (all water) the mirror
    /// of a look 3 degrees into the curtain gains the aurora's light, green: at least the Fresnel term at that depression
    /// (about 0.17 at 18 degrees) times what the aurora adds above.
    #[test]
    fn the_aurora_shows_in_the_wet_ground() {
        let mut base = super::presets::preset("Starry night").unwrap();
        base.sky.weather = Some(WeatherParams { kind: "clear".to_string(), wet_ground: 1.0, ..WeatherParams::default() });
        let mut on = base.clone();
        on.sky.night.aurora = Some(AuroraParams::default());
        let (with, without) = (Env::new(&on), Env::new(&base));
        let middle = with.night_features().unwrap().aurora_middle.expect("the arc draws");
        let (az, el) = az_el_from_dir(middle);
        let up = dir_from_az_el(az, el + 3.0);
        let mirror = vec3f(up.x, -up.y, up.z);
        let (above, below) = (with.radiance(up) - without.radiance(up), with.radiance(mirror) - without.radiance(mirror));
        println!("the aurora 3 degrees into the curtain: {above:?} above, {below:?} in the wet ground");
        assert!(below.y > 0.0 && below.y > below.x && below.y > below.z, "the wet ground gains green: {below:?}");
        let lum = crate::sky::luminance;
        assert!(lum(below) >= 0.15 * lum(above), "a mirror by Fresnel: {} against {} above", lum(below), lum(above));
    }

}
/// Hybrid studios (2026-11-05): a room standing on the ground sees it from its camera, its road between its mouths.
#[cfg(test)]
mod hybrid_ground_tests {
    use super::*;
    use crate::params::RoomSides;

    #[test]
    fn a_tunnel_stands_on_the_ground_its_outside_sees() {
        let p = presets::preset("Road tunnel").unwrap();
        let env = Env::new_cancellable(&p, &ImageSet::default(), &|| false).unwrap();
        assert!(env.floor.is_none(), "the studio itself draws no floor");
        let model = env.floor_model().expect("the outside's ground");
        assert_eq!(model.eye_m(), 1.2, "seen from the room's camera height");
        let numbers = model.ask_numbers();
        // lanes, heading (the room's long side: north to south), wear, lane width, beside (Room)
        assert_eq!((numbers[0], numbers[1], numbers[3], numbers[4]), (2.0, 0.0, 3.75, RoadBeside::Room as usize as f32));
        assert_eq!(model.field_albedo(), p.studio.room.as_ref().unwrap().floor, "beside the road: the tunnel's floor");
        assert!(env.ground_slot.is_some(), "the room reads the ground's near relief once it is handed in");
        assert!(env.floor_light().is_some(), "the app is asked for the ground's planes");
        // a bridge: grass beside, its verge
        let bridge = Env::new_cancellable(&presets::preset("Bridge").unwrap(), &ImageSet::default(), &|| false).unwrap();
        let numbers = bridge.floor_model().unwrap().ask_numbers();
        assert_eq!((numbers[1], numbers[4]), (0.0, RoadBeside::Grass as usize as f32), "16 m wide, 12 deep, open north and south: the road runs between its mouths");
        // a room open east and west runs it east to west, however long
        let mut p = presets::preset("Road tunnel").unwrap();
        p.studio.room.as_mut().unwrap().sides = Some(RoomSides { east: true, west: true, floor: true, ..RoomSides::default() });
        let numbers = Env::new_cancellable(&p, &ImageSet::default(), &|| false).unwrap().floor_model().unwrap().ask_numbers();
        assert_eq!(numbers[1], 90.0, "the road runs between the open walls");
    }

    #[test]
    fn a_bridges_lamps_light_the_road_out_of_its_mouths() {
        // the Bridge at night: 12 m deep, the camera 1.2 m up in its middle, the north mouth 6 m ahead; the ground's
        // points straight ahead at `r` metres along the road
        let mut p = presets::preset("Bridge").unwrap();
        p.sky.sun.mode = "manual".to_string();
        p.sky.sun.elevation_deg = -25.0;
        let ahead = |p: &HdriParams, r: f32| {
            let env = Env::new_cancellable(p, &ImageSet::default(), &|| false).unwrap();
            let e = env.radiance(dir_from_az_el(0.0, -(1.2f32 / r).atan().to_degrees()));
            e.x + e.y + e.z
        };
        let (inside, outside, far) = (ahead(&p, 5.5), ahead(&p, 6.5), ahead(&p, 40.0));
        let mut dark = p.clone();
        dark.lights.clear();
        let unlit = ahead(&dark, 6.5);
        assert!(outside > 4.0 * unlit, "the lamps light the road past the mouth: {outside} against {unlit} unlit");
        assert!(outside > 0.4 * inside, "no step at the mouth: {inside} inside, {outside} outside");
        assert!(far < 0.2 * outside, "and fade with the distance: {far} at 40 m");
    }

    #[test]
    fn a_road_runs_on_to_the_horizon_by_night() {
        // a moonless night over a straight road (the Bridge at night's road, no bend, no bridge): by starlight the
        // road 300 m ahead is as lit as 30 m ahead (the night air is clear: `floor::FloorModel::night_keep`), where
        // the glow's fade into a flat ground used to black it out from a few degrees under the horizon; 5 km ahead it
        // is mostly still the road, the rest the night's glow it meets at the horizon
        let mut p = presets::preset("Starry night").unwrap();
        let mut floor = presets::preset("Bridge at night").unwrap().floor.unwrap();
        floor.curve = Some("straight".to_string());
        p.floor = Some(floor);
        let env = Env::new_cancellable(&p, &ImageSet::default(), &|| false).unwrap();
        let eye = env.floor_model().unwrap().eye_m();
        let road = |r: f32| env.radiance(vec3f(1.0, -eye, -r).normalize()).y;
        let (near, far, farther) = (road(30.0), road(300.0), road(5000.0));
        assert!(near > 0.0 && far > 0.6 * near && far < 1.5 * near, "the road by starlight, near {near} and 300 m on {far}");
        assert!(farther > 0.5 * far, "5 km on it is still mostly the road: {farther} against {far}");
        // the ground just under the horizon is the night's glow, as the sky just over it
        let under = env.radiance(vec3f(0.3, -1.0e-5, -1.0).normalize());
        let over = env.radiance(vec3f(0.3, 1.0e-5, -1.0).normalize());
        assert!(under.y > 0.0 && (under.y - over.y).abs() < 0.35 * over.y.max(under.y), "the horizon meets: {under:?} under, {over:?} over");
    }

    #[test]
    fn the_far_road_bends_on_past_the_planes() {
        // by day, a road bending right from 40 m with planes attached (a flat stand-in of the planes' own texels):
        // the far ground beyond them is darkest where the bent road runs (6 degrees right at 86 m) and grass-bright
        // straight ahead, where the hand-over's ratio used to paint the asphalt's azimuths out to the horizon
        let mut p = presets::preset("Clear noon").unwrap();
        let mut floor = presets::preset("Bridge at night").unwrap().floor.unwrap();
        (floor.curve, floor.curve_radius_m, floor.curve_start_m) = (Some("right".to_string()), Some(120.0), Some(40.0));
        p.floor = Some(floor);
        let env = Env::new_for_width_par(&p, &ImageSet::default(), 2048, &|| false, &caster::serial_rows).unwrap();
        let fl = env.floor.as_ref().unwrap();
        let far_deg = (fl.eye_m() / (2.0 * fl.reach_m())).atan().to_degrees();
        let (h, top) = floor::FloorPlanes::rows_for(2048, far_deg);
        let eye = fl.eye_m();
        let texel = |d: Vec3f| {
            // the planes' texel: the far model's own albedo there, lit level (as the GPU would draw a flat ground), its
            // asphalt darker than the far model's as the relief's rough, self-shadowed asphalt is
            let albedo = fl.sample(d, 0.0).albedo * if fl.road_share(d, 0.0) > 0.5 { 0.6 } else { 1.0 };
            floor::FloorTexel { albedo: [albedo.x, albedo.y, albedo.z], key: 1.0, normal: [0.0, 1.0, 0.0], dist: eye / (-d.y).max(1.0e-3), ..floor::FloorTexel::default() }
        };
        let planes = std::sync::Arc::new(floor::FloorPlanes::from_fn(2048, h, top, eye, texel));
        // (1 degree down, about 100 m on: the road's centre where the path puts it, some 8 degrees right, the grass
        // 12 degrees either side of it; the haze takes two thirds of the ground there, so the asphalt reads a few per
        // cent darker than the grass)
        let r = eye / 1.0f32.to_radians().tan();
        let road = env.floor_model().unwrap().road();
        let u = (0..600).map(|k| k as f32 * 0.5).min_by(|&a, &b| { let d = |u: f32| { let (p, _) = road.point(u); (p[0] * p[0] + p[1] * p[1]).sqrt() - r }; d(a).abs().partial_cmp(&d(b).abs()).unwrap() }).unwrap();
        let (centre, _) = road.point(u);
        let az = centre[0].atan2(-centre[1]).to_degrees();
        assert!(az > 5.0 && az < 12.0, "the road's centre {u} m along, {r} m off, lies {az} degrees right");
        let plain_left = env.radiance(dir_from_az_el(az - 12.0, -1.0)).y;
        let env = env.with_floor(planes);
        let look = |az: f32| env.radiance(dir_from_az_el(az, -1.0)).y;
        let (left, on_bend, right) = (look(az - 12.0), look(az), look(az + 12.0));
        assert!(on_bend < 0.96 * left && on_bend < 0.96 * right, "100 m on: the road at {az} degrees {on_bend}, grass left {left} and right {right}");
        assert!((left - right).abs() < 0.05 * left, "the grass left {left} is the grass right {right}");
        // straight ahead, where the road ran at the hand-over, the grass keeps its own light (the asphalt's darker
        // ratio no longer paints it): as without the planes, to the speckle
        assert!(left > 0.96 * plain_left && left < 1.04 * plain_left, "the grass ahead with the planes {left}, without {plain_left}");
    }

    #[test]
    fn a_cloud_deck_leaves_the_night_road_its_light() {
        // Under a Stratocumulus layer the stack relights the ground with daylight over the lowest three degrees
        // (`weather::haze_relit`). The moonless road ahead keeps its starlight.
        let mut p = presets::preset("Starry night").unwrap();
        let mut floor = presets::preset("Bridge at night").unwrap().floor.unwrap();
        floor.curve = Some("straight".to_string());
        p.floor = Some(floor);
        let clear = Env::new_cancellable(&p, &ImageSet::default(), &|| false).unwrap();
        let mut under = p.clone();
        under.sky.cloud_stack = Some(CloudStackParams { layers: vec![CloudLayerParams::new(CloudGenus::Stratocumulus, &[], p.seed)], ..CloudStackParams::default() });
        let decked = Env::new_cancellable(&under, &ImageSet::default(), &|| false).unwrap();
        assert!(decked.cloud_stack.is_some());
        let eye = clear.floor_model().unwrap().eye_m();
        let road = |env: &Env, r: f32| env.radiance(vec3f(0.0, -eye, -r).normalize()).y;
        for r in [45.0f32, 105.0, 165.0] {
            let (a, b) = (road(&clear, r), road(&decked, r));
            assert!(b > 0.5 * a && b < 2.0 * a, "under the deck the starlit road {r} m on is {b}, in the clear {a}");
        }
    }

    #[test]
    fn the_parking_garage_hides_its_battens_behind_its_columns_and_mirrors_them_in_its_floor() {
        let p = presets::preset("Parking garage").unwrap();
        let env = Env::new_cancellable(&p, &ImageSet::default(), &|| false).unwrap();
        // the rows' faces, from the camera: the second row north 14 m off, the first 6 m, both 1.55 m up
        let face = |i: usize| p.lights[i].space.as_ref().unwrap().position_m;
        let ([_, y, far], [_, _, near]) = (face(0), face(1));
        assert_eq!((far, near), (-14.0, -6.0));
        // a look at the far row 5.6 m east passes through the column 4 m east and 10 m north, and shows the column;
        // looks at it over the aisle show its tubes
        let behind = env.radiance(vec3f(5.6, y, far).normalize());
        let tubes = (0..40).map(|k| env.radiance(vec3f(0.3 + 0.05 * k as f32, y, far).normalize()).y).fold(0.0f32, f32::max);
        assert!(tubes > 2.0, "a lit tube: {tubes}");
        assert!(behind.y < 0.05 * tubes, "the column, not the tube behind it: {behind:?} against {tubes}");
        // the near row mirrors in the wet floor: its image lies under it, as far under the floor as it hangs over it
        let floor_y = -p.studio.room.as_ref().unwrap().camera_height_m;
        let image_y = floor_y - (y - floor_y);
        let image = (0..240).map(|k| env.radiance(vec3f(-12.0 + 0.1 * k as f32, image_y, near).normalize()).y).fold(0.0f32, f32::max);
        let floor = env.radiance(vec3f(0.3, image_y, near + 1.5).normalize()).y;
        assert!(image > 4.0 * floor && image > 0.3, "the tube's image in the floor {image}, the floor beside it {floor}");
        // the ceiling over a row is lit by it (the tubes shine up too)
        let ceiling = env.radiance(vec3f(1.0, 2.1, near).normalize()).y;
        assert!(ceiling > 0.05, "the ceiling over the first row: {ceiling}");
    }

    #[test]
    fn a_guardrail_stands_in_the_map_along_the_road() {
        // by day, a straight road north with a guardrail on both sides: toward the east beam's upper crest the map
        // shows grey steel where the map without it shows the grass verge; straight up nothing changes
        let mut p = presets::preset("Clear noon").unwrap();
        let floor = FloorParams { on: true, kind: "road".to_string(), eye_m: 1.5, ..FloorParams::default() };
        p.floor = Some(floor.clone());
        let bare = Env::new_cancellable(&p, &ImageSet::default(), &|| false).unwrap();
        p.floor.as_mut().unwrap().guardrail = Some("both".to_string());
        let railed = Env::new_cancellable(&p, &ImageSet::default(), &|| false).unwrap();
        assert!(railed.floor_model().unwrap().has_rail() && !bare.floor_model().unwrap().has_rail());
        let half = 0.5 * floor.lanes as f32 * floor.lane_width();
        let crest = guardrail::RAIL_TOP_M - 0.24 * guardrail::RAIL_SECTION_M - 1.5;
        let d = vec3f(half + guardrail::RAIL_OFF_EDGE, crest, -1.0).normalize();
        let (grass, steel) = (bare.radiance(d), railed.radiance(d));
        assert!(grass.y > 1.1 * grass.x.max(grass.z), "the verge's grass: {grass:?}");
        assert!((steel.y - steel.x).abs() < 0.12 * steel.y && (steel - grass).abs().max_elem() > 0.05 * grass.y, "the beam's steel {steel:?} over the grass {grass:?}");
        let up = vec3f(0.2, 0.9, 0.1).normalize();
        assert_eq!(bare.radiance(up), railed.radiance(up));
    }

    #[test]
    fn a_guardrail_shades_the_ground_under_it_and_its_shadows_edge_is_soft() {
        let mut p = presets::preset("Clear noon").unwrap();
        let floor = FloorParams { on: true, kind: "road".to_string(), eye_m: 1.5, ..FloorParams::default() };
        p.floor = Some(floor.clone());
        let bare = Env::new_cancellable(&p, &ImageSet::default(), &|| false).unwrap();
        p.floor.as_mut().unwrap().guardrail = Some("both".to_string());
        let railed = Env::new_cancellable(&p, &ImageSet::default(), &|| false).unwrap();
        let (model, texel) = (railed.floor_model().unwrap(), 0.0005);
        let k = railed.floor_light().and_then(|light| light.key_dir).expect("the sun is the key");
        let k = vec3f(k[0], k[1], k[2]);
        let line = 0.5 * floor.lanes as f32 * floor.lane_width() + guardrail::RAIL_OFF_EDGE + 0.5 * guardrail::RAIL_WAVE_M;
        let toward = |x: f32, z: f32| vec3f(x, -1.5, z).normalize();
        // (4.13 m ahead: between two posts, and off the seams of the beam's strips)
        // the middle of the road, far from any shadow at noon: nothing; without a rail: nothing anywhere
        assert_eq!(model.cast_on_ground(toward(0.0, -4.13), texel, Some(k)), (0.0, 0.0));
        assert_eq!(bare.floor_model().unwrap().cast_on_ground(toward(line, -4.13), texel, Some(k)), (0.0, 0.0));
        // under the beam, between two posts: the beam hides a good part of the sky
        let (_, hidden) = model.cast_on_ground(toward(line, -4.13), texel, Some(k));
        assert!(hidden > 0.15 && hidden < 0.9, "the sky hidden under the beam: {hidden}");
        // where the sun's ray through the beam's middle lands: in its shadow, and the map is darker and bluer there
        let run = (guardrail::RAIL_TOP_M - 0.5 * guardrail::RAIL_SECTION_M) / k.y;
        let d = toward(line - k.x * run, -4.13 - k.z * run);
        let (shadow, _) = model.cast_on_ground(d, texel, Some(k));
        assert!(shadow > 0.9, "in the beam's shadow: {shadow}");
        let (lit, shaded) = (bare.radiance(d), railed.radiance(d));
        assert!(shaded.y < 0.5 * lit.y && shaded.y > 0.03 * lit.y, "the sky still lights the shadow: {shaded:?} against {lit:?}");
        assert!(shaded.z / lit.z > 1.3 * shaded.x / lit.x, "the shadow takes the sky's blue: {shaded:?} against {lit:?}");
        // a low sun from the west: the edge of the east beam's shadow, 7.6 m off it, fades over many steps
        let low = vec3f(-1.0, 0.1, 0.0).normalize();
        let across: Vec<f32> = (0..60).map(|i| model.cast_on_ground(toward(line + 6.6 + 0.03 * i as f32, -4.13), texel, Some(low)).0).collect();
        let between = across.iter().filter(|&&s| s > 0.02 && s < 0.98).count();
        assert!(across[0] > 0.98 && *across.last().unwrap() == 0.0 && between >= 8, "a soft edge: {across:?}");
        assert!(across.windows(2).all(|w| w[1] <= w[0] + 0.15), "fading outward: {across:?}");
    }

    #[test]
    fn a_sharp_road_bend_starts_past_the_bridge_or_tunnel_mouth() {
        let p = presets::preset("Bridge at night").unwrap();
        let env = Env::new_cancellable(&p, &ImageSet::default(), &|| false).unwrap();
        let model = env.floor_model().expect("the outside's ground");
        let numbers = model.ask_numbers();
        assert_eq!((numbers[5], numbers[6]), (120.0, 40.0), "bending right from 40 m");
        // the viewer on the bend: the 12 m bridge bows 0.15 m off a 120 m bend at its mouth, so the bend stays where it
        // was asked; a sharp one (40 m: 0.45 m... 30 m: 0.6 m) starts a metre past the north mouth (6 m), and so does any
        // under the 60 m tunnel (3.75 m off at 120 m)
        let mut near = p.clone();
        near.floor.as_mut().unwrap().curve_start_m = Some(-100.0);
        let near_env = Env::new_cancellable(&near, &ImageSet::default(), &|| false).unwrap();
        assert_eq!(near_env.floor_model().unwrap().ask_numbers()[6], -100.0, "a gentle bend runs under the bridge");
        near.floor.as_mut().unwrap().curve_radius_m = Some(30.0);
        let near_env = Env::new_cancellable(&near, &ImageSet::default(), &|| false).unwrap();
        assert_eq!(near_env.floor_model().unwrap().ask_numbers()[6], 7.0, "a sharp bend starts a metre past the north mouth (6 m)");
        let mut tunnel = presets::preset("Road tunnel").unwrap();
        let ground = tunnel.floor.as_mut().unwrap();
        (ground.curve, ground.curve_radius_m, ground.curve_start_m) = (Some("left".to_string()), Some(120.0), Some(10.0));
        let tunnel_env = Env::new_cancellable(&tunnel, &ImageSet::default(), &|| false).unwrap();
        assert_eq!(tunnel_env.floor_model().unwrap().ask_numbers()[5..7], [-120.0, 31.0], "the tunnel's bend starts past its 30 m mouth");
    }
}

/// Whether something whose foot is at `foot` (the map's frame, metres) stands on a face of `scene`: a face within
/// STAND_ON_M under it.
fn stands_on_mesh(scene: Option<&mesh_scene::MeshScene>, foot: Vec3f) -> bool {
    const STAND_ON_M: f32 = 0.05;
    scene.is_some_and(|scene| !scene.is_empty() && scene.hit(foot + vec3f(0.0, STAND_ON_M, 0.0), vec3f(0.0, -1.0, 0.0), 2.0 * STAND_ON_M).is_some())
}

/// The light of candle flames (`Studio::candle_flames`: each its middle and its intensity every way) on a face at `p`
/// facing `n` (the map's frame), by the inverse square over the face's cosine. A tea light's flame burns in its cup:
/// the cup's rim, some 2 cm across the flame's foot, shades what lies under it steeper than about 55 degrees off the
/// vertical (the table round its glass: the shadow of the cup), the votive's glass passing the rest.
fn candle_irradiance(flames: &[(Vec3f, Vec3f)], p: Vec3f, n: Vec3f) -> Vec3f {
    let mut e = Vec3f::default();
    for &(at, intensity) in flames {
        let v = at - p;
        let r2 = v.dot(v);
        let r = r2.sqrt().max(1.0e-6);
        let facing = n.dot(v) / r;
        if !(facing > 0.0) {
            continue;
        }
        let across = (v.x * v.x + v.z * v.z).sqrt();
        let cup = if v.y > 0.0 { smoothstep(1.2, 1.8, across / v.y) } else { 1.0 };
        e += intensity * (facing * cup / (r2 + 1.0e-4));
    }
    e
}

/// The baked ranges' rivers (render21 under PR s16): their mirror's share of a lake's (rivF, by the mean of its 60 m
/// noise, which the planes do not carry), their body's brightness (wbody), the share of the bed's albedo under them
/// (rbed) and their depth (rdep, m).
const RANGES_RIVER_MIRROR: f32 = 0.8;
const RANGES_RIVER_BODY: f32 = 0.6;
const RANGES_RIVER_BED: f32 = 0.35;
const RANGES_RIVER_DEPTH_M: f32 = 1.8;

/// The span of the baked ranges' mirror distance code, ln(60 km / 4 m) (`kinds::ranges`, P2's z).
const RANGES_MIRROR_LOG_SPAN: f32 = 9.6158;
