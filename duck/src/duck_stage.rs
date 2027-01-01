//! The studio that the duck stands in: its meshes, materials and lights, drawn by the scene renderer.
//!
//! Everything slow happens once on the task pool: the sculpted meshes are made, or read back from the
//! last start's file, and the studio's lights are baked. A frame then writes one transform and one tint
//! for each part into last frame's list, and allocates nothing.
//!
//! The app's own world is Z up and the renderer's Y up. [`to_render`] and [`UP`] are where they meet;
//! meshes stay as they are and are turned with their transforms.
use crate::daemon::tof::{place, turn, HEAD_LINK};
use crate::daemon::world::{SimWorld, BALL_RADIUS_M, PADS, PAD_RADIUS_M};
use crate::duck_model::{self, rgb, Colorway, Mesh, NamedMesh, Placed, Role};
use crate::mesh_upload::{cad_parts, rounded_box};
use crate::scene::{lamp_m, model, narrow, LAMP_ALONG};
use crate::stl_override;
use crate::types::{DuckSnapshot, DuckSource};
use fab_microduck::cad::DuckDimensions;
use fab_microduck::sim::{LinkPose, LINK_POSES};
use makepad_render::env_map::GeneratedEnvMap;
use makepad_render::*;
use makepad_scene::{Background, Environment, Fog, Ibl, IblSource, KeyReflection, Light, SunConfig, TextureRef, World};
use makepad_widgets::makepad_draw::{pack_pair_f16, pack_unorm8x4};
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle, TaskPool};
use makepad_widgets::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// From the app's world to the renderer's.
pub fn to_render(v: Vec3f) -> Vec3f {
    vec3(v.x, v.z, -v.y)
}

/// The same as a transform.
const UP: Mat4f = Mat4f { v: [1., 0., 0., 0., 0., 0., -1., 0., 0., 1., 0., 0., 0., 0., 0., 1.] };
/// What is behind everything, as it is on screen.
pub const BACKDROP: Vec4f = Vec4f { x: 0.058, y: 0.066, z: 0.076, w: 1. };
const STUDIO: TextureRef = TextureRef(0x4455_434b_5354_4447);

/// Towards the studio's key light, in the app's world: high, before the duck and to its
/// right, where the camera presets see both the light and the shadow of it.
fn key() -> Vec3f {
    let ((s, c), (high, level)) = ((-1.05f32).sin_cos(), 0.86f32.sin_cos());
    vec3(c * level, s * level, high)
}

/// A mesh as the renderer takes it.
struct Packed {
    name: String,
    role: Role,
    vertices: Vec<f32>,
    indices: Vec<u32>,
}

/// A unit vector on an octahedron, unfolded, as the renderer's shaders read it.
pub fn octahedral([x, y, z]: [f32; 3]) -> (f32, f32) {
    let sum = (x.abs() + y.abs() + z.abs()).max(1e-8);
    let (x, y) = (x / sum, y / sum);
    if z >= 0. { (x, y) } else { ((1. - y.abs()).copysign(x), (1. - x.abs()).copysign(y)) }
}

impl Packed {
    /// White: the tint has the colour. The colour's fourth part is the baked occlusion.
    fn of(NamedMesh { name, role, mesh }: NamedMesh) -> Self {
        let mut vertices = Vec::with_capacity(mesh.positions.len() * MODEL_VERTEX_FLOATS);
        for ((p, &n), &open) in mesh.positions.iter().zip(&mesh.normals).zip(&mesh.open) {
            let (x, y) = octahedral(n);
            vertices.extend_from_slice(&[p[0], p[1], p[2], pack_pair_f16(x, y), pack_pair_f16(0., 0.), pack_unorm8x4(1., 1., 1., open), 0.]);
        }
        Self { name, role, vertices, indices: mesh.indices }
    }

    fn prepare(self) -> Result<PreparedStaticPreview, String> {
        let (mut min, mut max) = (vec3(f32::MAX, f32::MAX, f32::MAX), vec3(f32::MIN, f32::MIN, f32::MIN));
        for p in self.vertices.chunks_exact(MODEL_VERTEX_FLOATS) {
            (min, max) = (vec3(min.x.min(p[0]), min.y.min(p[1]), min.z.min(p[2])), vec3(max.x.max(p[0]), max.y.max(p[1]), max.z.max(p[2])));
        }
        let (roughness, metallic) = self.role.surface();
        PreparedStaticPreview::prepare(StaticModel {
            material_name: Default::default(), vertices: self.vertices, indices: self.indices, texture_uri: None, texture_png: None, min, max,
            parts: Vec::new(), ground_ao: None, draw_layers: Vec::new(), detail_png: None, detail_scale: [0.; 2], prelit: false,
            anim_parts: Vec::new(), driven_parts: Vec::new(), sky: None, liquids: Vec::new(), liquid_ranges: Vec::new(),
            pbr: PbrMaterial { surface: None, metallic, roughness, orm_png: None, ..Default::default() },
        })
    }
}

/// Stands for the sculpture's source: another one makes another file.
const fn fnv(bytes: &[u8], mut hash: u64) -> u64 {
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x100_0000_01b3);
        i += 1;
    }
    hash
}

const FNV: u64 = 0xcbf2_9ce4_8422_2325;
const MAGIC: &[u8; 8] = b"DUCKSC01";
/// Raise it when the meshes change by more than the two files that [`cache_file`] hashes: the fields' or
/// the mesher's library.
const SCULPT_ALGO_REV: u64 = 2;

fn cache_file() -> PathBuf {
    let hash = fnv(include_bytes!("duck_stage.rs"), fnv(include_bytes!("duck_model.rs"), fnv(&SCULPT_ALGO_REV.to_le_bytes(), FNV)));
    makepad_widgets::makepad_platform::home::app_state_home().join("duck").join("cache").join(format!("sculpt_v2_{hash:016x}.bin"))
}

/// A checksum over whole words: a file of some 10 MB is checked in a few ms.
fn checksum(bytes: &[u8]) -> u64 {
    let (words, rest) = bytes.as_chunks::<8>();
    fnv(rest, words.iter().fold(FNV, |hash, word| (hash.rotate_left(5) ^ u64::from_le_bytes(*word)).wrapping_mul(0x9e37_79b9_7f4a_7c15)))
}

fn encode(meshes: &[Packed]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + meshes.iter().map(|part| part.vertices.len() * 4 + part.indices.len() * 4 + 64).sum::<usize>());
    out.extend(MAGIC);
    out.extend((meshes.len() as u32).to_le_bytes());
    for part in meshes {
        for n in [part.name.len(), part.role as usize, part.vertices.len(), part.indices.len()] {
            out.extend((n as u32).to_le_bytes());
        }
        out.extend(part.name.as_bytes());
        // Bits, not numbers: the packed lanes hold patterns that are no numbers.
        part.vertices.iter().for_each(|v| out.extend(v.to_bits().to_le_bytes()));
        part.indices.iter().for_each(|i| out.extend(i.to_le_bytes()));
    }
    let sum = checksum(&out);
    out.extend(sum.to_le_bytes());
    out
}

/// `None` for anything but a whole file of [`encode`]'s.
fn decode(bytes: &[u8]) -> Option<Vec<Packed>> {
    let (body, sum) = bytes.split_last_chunk::<8>()?;
    if checksum(body) != u64::from_le_bytes(*sum) {
        return None;
    }
    let mut rest = body.strip_prefix(MAGIC)?;
    let mut take = |n: usize| { let (head, tail) = rest.split_at_checked(n)?; rest = tail; Some(head) };
    let count = u32::from_le_bytes(*take(4)?.first_chunk()?);
    let mut meshes = Vec::new();
    for _ in 0..count {
        let [name, role, vertices, indices] = { let head = take(16)?.as_chunks::<4>().0; [0, 1, 2, 3].map(|i| u32::from_le_bytes(head[i]) as usize) };
        let name = std::str::from_utf8(take(name)?).ok()?.to_owned();
        let role = *Role::ALL.get(role)?;
        let vertices: Vec<f32> = take(vertices.checked_mul(4)?)?.as_chunks::<4>().0.iter().map(|v| f32::from_bits(u32::from_le_bytes(*v))).collect();
        let indices: Vec<u32> = take(indices.checked_mul(4)?)?.as_chunks::<4>().0.iter().map(|i| u32::from_le_bytes(*i)).collect();
        let corners = (vertices.len() / MODEL_VERTEX_FLOATS) as u32;
        if vertices.len() % MODEL_VERTEX_FLOATS != 0 || indices.is_empty() || indices.len() % 3 != 0 || indices.iter().any(|&i| i >= corners) {
            return None;
        }
        meshes.push(Packed { name, role, vertices, indices });
    }
    rest.is_empty().then_some(meshes)
}

/// Where the meshes go; `None` if a part of the duck is missing.
fn places(meshes: &[Packed]) -> Option<Vec<Placed>> {
    duck_model::places(&meshes.iter().map(|part| part.name.as_str()).collect::<Vec<_>>())
}

/// The whole duck from the last start's file, or `None`: then it is sculpted again.
fn kept(file: &Path) -> Option<(Vec<Packed>, Vec<Placed>)> {
    let meshes = decode(&std::fs::read(file).ok()?)?;
    let placed = places(&meshes)?;
    Some((meshes, placed))
}

/// Writes beside it and moves it there, so that no start reads half a file; and drops older ones.
fn keep(file: &Path, meshes: &[Packed]) -> std::io::Result<()> {
    let folder = file.parent().ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(folder)?;
    let new = file.with_extension(format!("{}.new", std::process::id()));
    if let Err(e) = std::fs::write(&new, encode(meshes)).and_then(|()| std::fs::rename(&new, file)) {
        // It may not be there at all; what went wrong first is what counts.
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    for old in std::fs::read_dir(folder)?.flatten().map(|old| old.path()) {
        let is_ours = old.file_name().is_some_and(|name| { let name = name.to_string_lossy(); name.starts_with("sculpt_v") && name.ends_with(".bin") });
        if is_ours && old != file {
            // Another start may have dropped it already.
            std::fs::remove_file(old).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })?;
        }
    }
    Ok(())
}

/// A mesh with its place on a link, and what colours it.
#[derive(Clone, Copy)]
struct Part {
    /// Its place among [`Looks::models`], and then among [`Stage::ids`].
    model: usize,
    pose: usize,
    role: Role,
    at: Mat4f,
}

/// Meshes from the pool, ready for the GPU, and what is made of them. There are two: the room's, which
/// are there at once, and the duck's.
#[derive(Default)]
struct Looks {
    models: Vec<PreparedStaticPreview>,
    /// The drawn duck, and the stock robot.
    bodies: [Vec<Part>; 2],
    /// The blocks, the pads and the ball.
    things: Vec<Thing>,
    notes: Vec<String>,
}

#[derive(Clone, Copy)]
struct Thing {
    model: usize,
    kind: ThingKind,
    at: Vec3f,
}

#[derive(Clone, Copy, PartialEq)]
enum ThingKind {
    Block(u32),
    /// By its tag.
    Pad(u8),
    Ball,
}

/// How round the blocks' edges are, m.
const BEVEL_M: f32 = 0.004;

fn prepare(pool: &TaskPool, meshes: Vec<Packed>) -> Result<Vec<PreparedStaticPreview>, String> {
    let waiting: Vec<_> = meshes.into_iter().map(|part| Mutex::new((Some(part), Err(String::new())))).collect();
    pool.fan_out(waiting.len(), |i| {
        let mut slot = waiting[i].lock().unwrap();
        if let Some(part) = slot.0.take() {
            slot.1 = part.prepare();
        }
    });
    waiting.into_iter().map(|slot| slot.into_inner().unwrap().1).collect()
}

/// What stands around the simulated duck.
fn make_room(pool: &TaskPool) -> Result<Looks, String> {
    let mut meshes = Vec::new();
    let mut add = |role: Role, mesh: Mesh| {
        meshes.push(Packed::of(NamedMesh { name: String::new(), role, mesh }));
        meshes.len() - 1
    };
    let mut things: Vec<_> = SimWorld::default().blocks.iter().zip([0x5b7f97, 0x9a6f5c, 0x6d9170]).map(|(block, color)| {
        let (low, high) = (narrow(block.min), narrow(block.max));
        Thing { model: add(Role::Shell, rounded_box((high - low) * 0.5, BEVEL_M)), kind: ThingKind::Block(color), at: (low + high) * 0.5 }
    }).collect();
    let model = add(Role::Rubber, duck_model::tag_pad(PAD_RADIUS_M * 1e3));
    things.extend(PADS.iter().map(|pad| Thing { model, kind: ThingKind::Pad(pad.id), at: vec3(pad.at[0] as f32, pad.at[1] as f32, 0.) }));
    things.push(Thing { model: add(Role::Beak, duck_model::play_ball(BALL_RADIUS_M * 1e3)), kind: ThingKind::Ball, at: vec3(0., 0., 0.) });
    Ok(Looks { models: prepare(pool, meshes)?, things, ..Looks::default() })
}

/// The duck, sculpted or read back.
fn make_duck(pool: &TaskPool, cache: &Path, own_meshes: &Path) -> Result<Looks, String> {
    let started = Instant::now();
    let kept = kept(cache);
    let found = kept.is_some();
    let (mut meshes, placed) = match kept {
        Some(kept) => kept,
        None => {
            let meshes: Vec<_> = duck_model::sculpt(|count, work| pool.fan_out(count, work)).into_iter().map(Packed::of).collect();
            let placed = places(&meshes).ok_or("a sculpted mesh is missing")?;
            (meshes, placed)
        }
    };
    let made_ms = started.elapsed().as_secs_f64() * 1e3;
    let mut notes = Vec::new();
    if !found {
        if let Err(e) = keep(cache, &meshes) {
            notes.push(format!("The sculpted meshes are not kept for the next start: {e}"));
        }
    }
    if own_meshes.is_dir() {
        let mut named: Vec<_> = meshes.iter().map(|part| NamedMesh { name: part.name.clone(), role: part.role, mesh: Mesh::default() }).collect();
        notes.extend(stl_override::apply(own_meshes, &mut named));
        for (part, own) in meshes.iter_mut().zip(named).filter(|(_, own)| !own.mesh.indices.is_empty()) {
            *part = Packed::of(own);
        }
    }
    let stock = placed.iter().map(|&Placed { mesh, pose, at }| Part { model: mesh, pose, role: meshes[mesh].role, at }).collect();
    let duck = DuckDimensions::default().build().map_err(|e| format!("the drawn duck: {e:?}"))?;
    let mut add = |role: Role, mesh: Mesh| {
        meshes.push(Packed::of(NamedMesh { name: String::new(), role, mesh }));
        meshes.len() - 1
    };
    let drawn = cad_parts(&duck).into_iter().map(|(pose, role, mesh)| Part { model: add(role, mesh), pose, role, at: Mat4f::identity() }).collect();
    let triangles = meshes.iter().map(|part| part.indices.len() / 3).sum::<usize>();
    let models = prepare(pool, meshes)?;
    notes.push(format!("The duck's looks: {triangles} triangles {} in {made_ms:.0} ms, ready after {:.0} ms", if found { "read" } else { "sculpted" }, started.elapsed().as_secs_f64() * 1e3));
    Ok(Looks { models, bodies: [drawn, stock], things: Vec::new(), notes })
}

pub fn bake_studio(pool: &TaskPool) -> Result<GeneratedEnvMap, String> {
    let params = makepad_hdri_studio::presets::preset("product_table").ok_or("the studio has no product table")?;
    Ok(makepad_hdri_studio::bake_studio_env_map(&params, makepad_hdri_studio::PROCEDURAL_HDRI_WIDTH, |rows, work| pool.fan_out(rows, work)))
}

/// Which list of instances stands in the renderer.
type Layout = (u32, bool, bool);

pub struct Stage {
    pub renderer: Renderer,
    world: World,
    looks: [Option<TaskHandle<Result<Looks, String>>>; 2],
    studio: Option<TaskHandle<Result<GeneratedEnvMap, String>>>,
    /// The studio's lights wait here until a frame has drawn lit models: when those first come under an
    /// environment, Metal's compiler fails on one of their shaders.
    pending_studio: Option<GeneratedEnvMap>,
    drew_lit: bool,
    /// The renderer's names for [`Looks::models`].
    ids: Vec<String>,
    bodies: [Vec<Part>; 2],
    things: Vec<Thing>,
    /// Counts what came from the pool.
    news: u32,
    layout: Option<Layout>,
    /// How many models the list in the renderer has.
    lit: usize,
    pub colors: Colorway,
}

impl Stage {
    /// Starts the work on the pool; the view shows an empty studio until it is done.
    pub fn new(cx: &mut Cx) -> Self {
        let mut renderer = Renderer::default();
        renderer.set_pbr_materials_enabled(true);
        renderer.set_clustered_lighting(true);
        renderer.set_gpu_lightmap_mode(GpuLightmapMode::Realtime);
        renderer.set_display_transform(true);
        let mut world = World::new();
        world.environment = Environment { background: Background::Color(BACKDROP), ibl: None, fog: Fog::None, sun: None, daylight_sun: None };
        world.sky = None;
        world.sun = SunConfig { dir: Some(to_render(key())), ..SunConfig::default() };
        let pool = cx.task_pool();
        let (for_room, for_duck, for_studio) = (pool.clone(), pool.clone(), pool.clone());
        let room = pool.submit_named(Class::Visible, "duck-room", move || make_room(&for_room));
        let duck = pool.submit_named(Class::Visible, "duck-looks", move || make_duck(&for_duck, &cache_file(), &stl_override::folder()));
        let studio = pool.submit_named(Class::Visible, "duck-studio", move || bake_studio(&for_studio));
        let told = |what: &str, e| log!("The duck's {what}: {e:?}");
        Self {
            looks: [room, duck].map(|job| job.map_err(|e| told("looks", e)).ok()), studio: studio.map_err(|e| told("studio", e)).ok(),
            ..Self::empty(renderer, world)
        }
    }

    /// Nothing to show, and nothing on its way.
    fn empty(renderer: Renderer, world: World) -> Self {
        Self {
            renderer, world, looks: [None, None], studio: None, pending_studio: None, drew_lit: false, ids: Vec::new(),
            bodies: Default::default(), things: Vec::new(), news: 0, layout: None, lit: 0, colors: Colorway::default(),
        }
    }

    /// Takes what the pool has done. Returns whether the view has to be drawn again for it.
    pub fn poll(&mut self, cx: &mut Cx) -> bool {
        let mut is_new = false;
        for job in 0..self.looks.len() {
            let Some(done) = self.looks[job].as_mut().and_then(TaskHandle::try_take) else { continue };
            self.looks[job] = None;
            match done.map_err(|e| format!("{e:?}")).and_then(|done| done) {
                Ok(looks) => {
                    self.install(cx, looks);
                    is_new = true;
                }
                Err(e) => log!("The duck cannot be shown: {e}"),
            }
        }
        if let Some(done) = self.studio.as_mut().and_then(TaskHandle::try_take) {
            self.studio = None;
            match done.map_err(|e| format!("{e:?}")).and_then(|done| done) {
                Ok(baked) => self.pending_studio = Some(baked),
                Err(e) => log!("The studio stays dark: {e}"),
            }
        }
        if let Some(baked) = self.pending_studio.take_if(|_| self.drew_lit) {
            self.light(baked);
            is_new = true;
        }
        is_new
    }

    /// Whether the picture will still change by itself: lights and pipelines get ready over some frames.
    pub fn settles(&self, cx: &Cx) -> bool {
        self.expects_news() || !self.renderer.items_ready(cx)
    }

    /// Whether the pool still works on something, or the studio's lights go on after the next frame. They
    /// wait without asking for frames while there is no model to draw.
    fn expects_news(&self) -> bool {
        self.looks.iter().any(Option::is_some) || self.studio.is_some() || self.pending_studio.is_some() && self.lit > 0
    }

    fn install(&mut self, cx: &mut Cx, looks: Looks) {
        let first = self.ids.len();
        for model in looks.models {
            let id = format!("duck/{}", self.ids.len());
            self.renderer.install_static_preview(cx, &id, model, false);
            self.renderer.set_model_casts_shadow(&id, true);
            self.ids.push(id);
        }
        for (own, mut new) in self.bodies.iter_mut().zip(looks.bodies) {
            new.iter_mut().for_each(|part| part.model += first);
            own.append(&mut new);
        }
        self.things.extend(looks.things.into_iter().map(|thing| Thing { model: thing.model + first, ..thing }));
        self.news += 1;
        looks.notes.iter().for_each(|note| log!("{note}"));
    }

    fn light(&mut self, GeneratedEnvMap { map, keyless, sun, daylight, .. }: GeneratedEnvMap) {
        self.renderer.register_generated_environment(STUDIO, Arc::new(map), keyless.map(Arc::new));
        // The studio is turned until its own key hangs where the shadows come from.
        let key = to_render(key());
        let rotation_deg = sun.map_or(0., |own| (key.x.atan2(key.z) - own.dir.x.atan2(own.dir.z)).to_degrees().rem_euclid(360.));
        let environment = &mut self.world.environment;
        environment.ibl = Some(Ibl { key_reflection: KeyReflection::Map, source: IblSource::Hdri(STUDIO), intensity: 1.25, rotation_deg });
        (environment.sun, environment.daylight_sun) = (sun, daylight);
        self.world.mark_render_dirty();
    }

    /// Moves everything to where it is now.
    pub fn pose(&mut self, poses: &[LinkPose; LINK_POSES], snapshot: &DuckSnapshot) {
        let (stock, sim) = (snapshot.is_stock_body, snapshot.source == DuckSource::Sim);
        let parts = &self.bodies[usize::from(stock)];
        let things = if sim { &self.things[..] } else { &[] };
        let layout = Some((self.news, stock, sim));
        let is_new = self.layout != layout;
        (self.layout, self.lit) = (layout, parts.len() + things.len());
        let (ids, colors) = (&self.ids, self.colors);
        self.renderer.rebuild_models(|list| {
            if is_new {
                list.clear();
                list.extend(parts.iter().map(|part| part.model).chain(things.iter().map(|thing| thing.model)).map(|model| instance(&ids[model])));
            }
            move_all(list, parts, things, poses, snapshot, colors);
        });
        // The lamp in the face lights whatever is in front of it.
        self.world.lights.clear();
        if snapshot.flashlight_rgb != [0; 3] {
            let head = &poses[HEAD_LINK];
            let [r, g, b] = snapshot.flashlight_rgb.map(|c| f32::from(c) / 255.);
            self.world.lights.push(Light::Spot {
                pos: to_render(narrow(place(head, lamp_m(stock)))), dir: to_render(narrow(turn(head.quat, LAMP_ALONG))),
                color: vec3(r, g, b), intensity: 3., range: 2.5, cone: vec2(16., 34.), shadow: false,
            });
        }
    }

    /// Both cameras' pictures; the second one takes the first one's shadows.
    pub fn draw(&mut self, cx: &mut Cx3d, list: &mut DrawList, sky: &mut DrawSceneSky, models: &mut DrawSceneSkinned, state: SceneState3D, first: bool) {
        let mut draws = SceneDraws {
            cube: None, alpha: None, sky, sky_analytic: None, terrain: None, shadow: None, shadow_sdf: None, firework: None, flare: None,
            water: None, screen: None, screen_instances: &[], view_model: None,
        };
        models.draw_vars.options.cull_mode = CullMode::Back;
        if first {
            self.renderer.draw_scene_full(cx, list, &mut draws, &self.world, state, None, Some(models));
            self.drew_lit |= self.lit > 0;
        } else {
            self.renderer.draw_scene_view(cx, list, &mut draws, &self.world, state, Some(models));
        }
    }

    /// Fits the shadows around the duck, seen from `far` away.
    pub fn frame_shadows(&mut self, middle: Vec3f, far: f32) {
        let reach = vec3(1.3, 1.3, 0.);
        let (low, high) = (to_render(middle - reach), to_render(vec3(middle.x + reach.x, middle.y + reach.y, 0.45)));
        self.renderer.set_csm_scene_bounds(Some((vec3(low.x, -0.01, high.z), vec3(high.x, high.y, low.z))));
        self.renderer.set_csm_config(DEFAULT_CSM_CONFIG.tile_resolution, far + 1.5);
        self.renderer.set_csm_focus_distance(Some(far));
    }
}

/// A little brighter and more colourful than the tints: the film curve takes some of both.
const VIVID: Vec4f = Vec4f { x: 0., y: 1.06, z: 1.18, w: 0. };

fn instance(model: &str) -> ModelInstance {
    ModelInstance {
        model: model.into(), transform: Mat4f::identity(), tint: vec4(1., 1., 1., 1.), color_adjust: VIVID, dynamic: true, depth_order: 0.,
        part_poses: Vec::new(), custom_material: None, layer_materials: Vec::new(), lamps: Default::default(),
    }
}

/// O(parts), and nothing on the heap.
fn move_all(list: &mut [ModelInstance], parts: &[Part], things: &[Thing], poses: &[LinkPose; LINK_POSES], snapshot: &DuckSnapshot, colors: Colorway) {
    let mut links = [UP; LINK_POSES];
    for (link, pose) in links.iter_mut().zip(poses) {
        *link = Mat4f::mul(&UP, &model(pose));
    }
    let (body, rest) = list.split_at_mut(parts.len().min(list.len()));
    for (drawn, part) in body.iter_mut().zip(parts) {
        (drawn.transform, drawn.tint) = (Mat4f::mul(&links[part.pose], &part.at), colors.color(part.role));
    }
    for (drawn, thing) in rest.iter_mut().zip(things) {
        let (at, tint) = match thing.kind {
            ThingKind::Block(color) => (thing.at, rgb(color)),
            ThingKind::Pad(id) if id == snapshot.nfc_tag_id => (thing.at, rgb(0x4fe0b8)),
            ThingKind::Pad(_) => (thing.at, rgb(0x2b7f84)),
            ThingKind::Ball => { let [x, y, z] = snapshot.ball; (vec3(x, y, z), rgb(0x8f4fd0)) }
        };
        (drawn.transform, drawn.tint) = (Mat4f::mul(&UP, &Mat4f::translation(at)), tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed() -> Vec<Packed> {
        let part = |name: &str, role, half: f32| Packed::of(NamedMesh { name: name.into(), role, mesh: rounded_box(vec3(half, half, half), 0.001) });
        vec![part("torso", Role::Shell, 0.03), part("lens", Role::Glass, 0.004)]
    }

    #[test]
    fn packing_keeps_places_and_directions() {
        for n in [[0f32, 0., 1.], [0., 0., -1.], [0.6, 0., -0.8], [-0.48, 0.6, 0.64], [-0.36, -0.48, -0.8]] {
            let (x, y) = octahedral(n);
            let mut back = vec3(x, y, 1. - x.abs() - y.abs());
            if back.z < 0. {
                (back.x, back.y) = ((1. - y.abs()).copysign(x), (1. - x.abs()).copysign(y));
            }
            assert!((back.normalize() - duck_model::vec(n)).length() < 1e-6, "{n:?}");
        }
        let mesh = rounded_box(vec3(0.03, 0.02, 0.01), 0.001);
        let packed = Packed::of(NamedMesh { name: String::new(), role: Role::Shell, mesh: mesh.clone() });
        assert_eq!(packed.vertices.len(), mesh.positions.len() * MODEL_VERTEX_FLOATS);
        assert!(packed.vertices.chunks_exact(MODEL_VERTEX_FLOATS).zip(&mesh.positions).all(|(v, p)| v[..3] == p[..]));
        // One turn takes the app's world to the renderer's, points and transforms alike.
        let turned = UP.transform_vec4(vec4(1., 2., 3., 1.));
        assert_eq!([turned.x, turned.y, turned.z], duck_model::xyz(to_render(vec3(1., 2., 3.))));
    }

    #[test]
    fn a_kept_sculpture_comes_back_whole_or_not_at_all() {
        let bits = |parts: &[Packed]| parts.iter().map(|part| (part.name.clone(), part.role, part.vertices.iter().map(|v| v.to_bits()).collect::<Vec<_>>(), part.indices.clone())).collect::<Vec<_>>();
        let bytes = encode(&packed());
        assert_eq!(bits(&decode(&bytes).unwrap()), bits(&packed()));
        for at in [0, 9, 20, bytes.len() / 2, bytes.len() - 1] {
            let mut bad = bytes.clone();
            bad[at] ^= 4;
            assert!(decode(&bad).is_none(), "byte {at}");
        }
        assert!([0, 7, 30, bytes.len() - 1].into_iter().all(|size| decode(&bytes[..size]).is_none()));
        // A right checksum does not excuse a corner that is not there.
        let mut wrong = packed();
        wrong[1].indices[0] = u32::MAX;
        assert!(decode(&encode(&wrong)).is_none());
        wrong[1].indices.clear();
        assert!(decode(&encode(&wrong)).is_none(), "an empty part");
        // Nor bytes after the last part.
        let mut long = bytes[..bytes.len() - 8].to_vec();
        long.push(0);
        long.extend(checksum(&long).to_le_bytes());
        assert!(decode(&long).is_none());

        let folder = std::env::temp_dir().join(format!("duck-cache-{}", std::process::id()));
        let (old, new) = (folder.join("sculpt_v1_00.bin"), folder.join("sculpt_v2_01.bin"));
        keep(&old, &packed()).unwrap();
        keep(&new, &packed()).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        assert_eq!(std::fs::read(&new).unwrap(), bytes);
        // A good file without the whole duck in it is none.
        assert!(kept(&new).is_none());
        // What cannot take its place leaves nothing behind.
        let taken = folder.join("taken");
        std::fs::create_dir_all(taken.join("full")).unwrap();
        assert!(keep(&taken, &packed()).is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_studio_without_models_asks_for_no_frames() {
        let mut stage = Stage::empty(Renderer::default(), World::new());
        assert!(!stage.expects_news());
        stage.pending_studio = Some(GeneratedEnvMap { map: makepad_render_material::ibl::EnvMap::constant(2, [1.; 3]), keyless: None, sun: None, daylight: None });
        assert!(!stage.expects_news(), "the meshes failed");
        // As when the simulator's room comes into view after all.
        stage.lit = 1;
        assert!(stage.expects_news());
    }

    #[test]
    fn a_frame_moves_and_colours_every_part_without_the_heap() {
        let parts: Vec<_> = (0..90).map(|i| Part { model: 0, pose: i % LINK_POSES, role: Role::ALL[i % 8], at: Mat4f::translation(vec3(0.01, 0., 0.)) }).collect();
        let things = [Thing { model: 0, kind: ThingKind::Pad(7), at: vec3(1., 2., 0.) }, Thing { model: 0, kind: ThingKind::Ball, at: vec3(0., 0., 0.) }];
        let mut list: Vec<_> = (0..92).map(|_| instance("duck/0")).collect();
        let mut snapshot = DuckSnapshot::new(DuckSource::Sim);
        (snapshot.nfc_tag_id, snapshot.ball) = (7, [0.3, -0.1, 0.02]);
        let poses = [LinkPose { pos: [0., 0.5, 0.1], quat: [1., 0., 0., 0.] }; LINK_POSES];
        let heap = crate::test_alloc::measured(|| {
            for colors in Colorway::ALL {
                move_all(&mut list, &parts, &things, &poses, &snapshot, colors);
            }
        });
        assert_eq!(heap, 0);
        assert_eq!(list[0].tint, Colorway::Sky.color(Role::Shell));
        assert_eq!(list[0].transform.v[12..15], [0.01, 0.1, -0.5]);
        assert_eq!(list[90].tint, rgb(0x4fe0b8));
        assert_eq!(list[91].transform.v[12..15], [0.3, 0.02, 0.1]);
    }
}
