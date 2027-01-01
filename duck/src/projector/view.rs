//! The projector's screen. [`Show`] is what goes on on it, once for the whole app; a [`ProjectorView`]
//! draws it, in the main window and in one of its own.
//!
//! A film is worked out on the task pool and drawn here; a model turns in the studio that the duck
//! stands in. Whichever view is drawn first in a frame renders the picture, and all of them show it.
//! Cost: one picture a frame while something moves, and nothing else.
use super::holo::{self, corners, DrawHolo, Glow};
use super::model3d::{Model, WIRE_FLOATS};
use super::motion::{moment, Film};
use super::playback::{Playback, Speaker};
use super::synth::{music, MusicOut, Spectrum, Track, BANDS, WAVE};
use super::{faults, Bench, LoopMode, Made, Playhead, Projector, ProjectorContent, ProjectorSlide};
use crate::duck_stage::bake_studio;
use crate::mesh_upload::smoothed;
use makepad_motion::Fit;
use makepad_motion_draw::evaluated::{EvaluatedDoc, EvaluatedFrame, EvaluationStop};
use makepad_motion_draw::MotionDraw;
use makepad_render::env_map::GeneratedEnvMap;
use makepad_render::*;
use makepad_scene::{Background, Environment, Fog, Ibl, IblSource, KeyReflection, SunConfig, TextureRef, World};
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle};
use makepad_widgets::*;
use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    mod.widgets.ProjectorView = set_type_default() do #(ProjectorView::register_widget(vm)){
        width: Fill
        height: Fill
        draw_holo: mod.draw.DuckHolo{}
        draw_picture +: {
            image: texture_2d(float)
            pixel: fn(){
                return vec4(self.image.sample(self.pos).xyz, 1.0)
            }
        }
        // Rings of light that turn slowly, while there is nothing to show.
        draw_standby +: {
            time: 0.0
            pixel: fn(){
                let p = (self.pos - vec2(0.5, 0.46)) * vec2(self.rect_size.x / self.rect_size.y, 1.0)
                let r = length(p)
                let angle = atan2(p.y, p.x)
                let px = 1.5 / self.rect_size.y
                let cyan = vec3(0.22, 0.80, 0.92)
                let ring = 1.0 - smoothstep(px, px * 2.5, abs(r - 0.30))
                let dash = (1.0 - smoothstep(px * 2.0, px * 4.0, abs(r - 0.335))) * smoothstep(0.0, 0.3, sin(angle * 12.0 + self.time * 0.5))
                let arc = (1.0 - smoothstep(px * 1.5, px * 3.0, abs(r - 0.265))) * smoothstep(0.55, 0.9, sin(angle * 2.0 - self.time * 0.8))
                let glow = exp(-r * 4.2) * 0.17 + exp(-abs(r - 0.30) * 24.0) * 0.12
                let scan = 0.92 + 0.08 * sin(self.pos.y * self.rect_size.y * 1.6)
                let c = vec3(0.030, 0.046, 0.056) + cyan * ((ring * 0.42 + dash * 0.30 + arc * 0.45 + glow) * scan)
                let noise = fract(52.9829189 * fract(dot(self.pos * self.rect_size, vec2(0.06711056, 0.00583715)))) - 0.5
                return vec4(c + vec3(noise / 255.0), 1.0)
            }
        }
        draw_bar +: {
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, min(self.rect_size.x * 0.45, 3.0))
                sdf.fill(self.color)
                return sdf.result
            }
        }
        // Room that stays free under it where its height is its own.
        spare: 0.0
        // It renders the picture for others and shows none itself.
        off_screen: false
        page: WebView{width: Fill height: Fill visible: false draw_bg +: {color: #x080c0f}}
        draw_back +: {color: #x080c0f}
        draw_words +: {color: #xd7f4f6 text_style: theme.font_bold{font_size: 13}}
        draw_info +: {color: #xb9c9cc text_style: theme.font_regular{font_size: 9.5}}
    }
}

/// How long after the last touch a turned model turns by itself again, s, and how fast, rad/s.
const RESTS: f64 = 4.;
const SPIN: f32 = 0.45;
const STUDIO: TextureRef = TextureRef(0x4455_434b_5052_4f4a);
const FIELD: f32 = 30.;
const MODEL: &str = "projected";
const PLATE: &str = "plate";
/// The most pixels that a picture is rendered with, across.
const WIDEST: f64 = 2560.;
/// The size of a picture that only the beam shows.
const OFF_SCREEN: Vec2d = Vec2d { x: 960., y: 540. };

/// How long the scripts of one picture of a film may run, s. The screen goes on meanwhile.
const FRAME_S: f64 = 2.;

/// One picture of a film under way on the pool: the document comes back with it, unless it was stopped.
struct Step {
    task: TaskHandle<Option<(EvaluatedDoc, Result<EvaluatedFrame, String>)>>,
    began: Arc<AtomicBool>,
    /// When its time is over; it does not count while the pool is busy with other work.
    until: Option<f64>,
}

/// What a film needs to be drawn. Its scripts run on the pool, and a worker alone ever touches its
/// document; here there are finished pictures.
#[derive(Default)]
struct Cinema {
    draw: Option<MotionDraw>,
    /// Away while the pool works out a picture.
    doc: Option<EvaluatedDoc>,
    stop: EvaluationStop,
    seconds: f64,
    mode: LoopMode,
    step: Option<Step>,
    /// The moment that was last asked for.
    asked: Option<f64>,
    frame: Option<EvaluatedFrame>,
    is_new: bool,
}

impl Cinema {
    fn load(&mut self, cx: &mut Cx, film: &Film, mode: LoopMode, bench: &mut Bench) {
        self.end(cx, bench);
        (self.doc, self.stop, self.seconds, self.mode) = (film.doc.take(), film.stop.clone(), film.seconds, mode);
    }

    /// Lets go of the film and of all that it has on the GPU.
    fn end(&mut self, cx: &mut Cx, bench: &mut Bench) {
        self.stop.stop();
        let was = std::mem::take(self);
        if let Some(step) = was.step {
            bench.retire(step.task);
        }
        if let Some(mut draw) = was.draw {
            draw.release_gpu(cx);
        }
        if was.doc.is_some() || was.frame.is_some() {
            // They may be large.
            if let Ok(task) = cx.task_pool().submit(Class::Background, move || drop((was.doc, was.frame))) {
                task.detach();
            }
        }
    }

    /// Returns whether there is something new to draw. An error ends the film.
    fn advance(&mut self, cx: &mut Cx, at: f64, now: f64, bench: &mut Bench) -> Result<bool, String> {
        if let Some(step) = &mut self.step {
            if let Some(done) = step.task.try_take() {
                self.step = None;
                let (doc, frame) = done.ok().flatten().ok_or("the film broke off")?;
                self.doc = Some(doc);
                (self.frame, self.is_new) = (Some(frame?), true);
            } else if step.began.load(Ordering::Acquire) && now > *step.until.get_or_insert(now + FRAME_S) {
                self.stop.stop();
                bench.retire(self.step.take().expect("it is under way").task);
                return Err(format!("one picture of the film took longer than {FRAME_S:.0} s; make it simpler"));
            }
        }
        let at = moment(at, self.seconds, self.mode);
        if self.asked != Some(at) {
            if let Some(mut doc) = self.doc.take() {
                self.asked = Some(at);
                let (began, stop) = (Arc::new(AtomicBool::new(false)), self.stop.clone());
                let begins = began.clone();
                let work = move || {
                    begins.store(true, Ordering::Release);
                    let frame = doc.eval(at);
                    (!stop.is_stopped()).then_some((doc, frame))
                };
                let task = cx.task_pool().submit_named(Class::Visible, "projector-film", work).map_err(|e| format!("the film stopped: {e:?}"))?;
                self.step = Some(Step { task, began, until: None });
            }
        }
        // Glyphs, scenes and lights get ready over some frames, also while the film stands still.
        let settles = self.draw.as_ref().is_some_and(|draw| !draw.ready() || draw.environment_pending() || self.frame.is_some() && !draw.exact(cx));
        Ok(std::mem::take(&mut self.is_new) || settles)
    }

    /// `None` while its first picture is not ready.
    fn draw(&mut self, cx: &mut Cx2d, pixels: (u32, u32)) -> Option<(Texture, DrawPassId)> {
        let frame = self.frame.as_mut()?;
        let drawn = self.draw.get_or_insert_with(|| MotionDraw::new(cx.cx)).draw_evaluated_fit(cx, frame, pixels, Fit::Fit);
        Some((drawn.texture, drawn.last))
    }

    /// How the picture came out that was drawn; `None` until the GPU has it.
    fn came_out(&self, cx: &Cx) -> Option<Result<(), String>> {
        let draw = self.draw.as_ref()?;
        let errors = draw.errors();
        if !errors.is_empty() {
            return Some(Err(faults(errors)));
        }
        draw.painted(cx).then_some(Ok(()))
    }
}

/// A picture that is drawn with the shapes of the screen, for a beam to show.
struct Sheet {
    pass: DrawPass,
    list: DrawList2d,
    color: Texture,
}

impl Sheet {
    fn new(cx: &mut Cx) -> Self {
        let pass = DrawPass::new(cx);
        let color = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 { size: TextureSize::Auto, initial: true });
        pass.set_color_texture(cx, &color, DrawPassClearColor::ClearWith(vec4(0.031, 0.047, 0.059, 1.)));
        Self { pass, list: DrawList2d::new(cx), color }
    }

    fn draw(&mut self, cx: &mut Cx2d, size: Vec2d, dpi: f64, with: impl FnOnce(&mut Cx2d, Rect)) -> (Texture, DrawPassId) {
        self.pass.set_size(cx, size);
        cx.make_child_pass(&self.pass);
        cx.begin_pass(&self.pass, Some(dpi));
        self.list.begin_always(cx);
        cx.begin_root_turtle(size, Layout::default());
        with(cx, Rect { pos: dvec2(0., 0.), size });
        cx.end_pass_sized_turtle();
        self.list.end(cx);
        cx.end_pass(&self.pass);
        (self.color.clone(), self.pass.draw_pass_id())
    }
}

/// The turntable in its studio.
struct Table {
    renderer: Renderer,
    world: World,
    list: DrawList,
    glow_list: DrawList,
    pass: DrawPass,
    color: Texture,
    studio: Option<TaskHandle<Result<GeneratedEnvMap, String>>>,
    /// As for the duck: the lights wait for the first lit picture.
    pending: Option<GeneratedEnvMap>,
    drew: bool,
    wires: Option<Geometry>,
    /// From the model's own size and place to the turntable's.
    scale: f32,
    middle: Vec3f,
    height: f32,
    yaw: f32,
    pitch: f32,
    far: f32,
}

/// How high the plate's top is.
const PLATE_TOP: f32 = 0.;
const PLATE_RADIUS: f32 = 1.28;

/// A round plate, in thousandths of the turntable's unit.
fn plate() -> crate::duck_model::Mesh {
    const SIDES: u32 = 128;
    let (r, low) = (PLATE_RADIUS * 1e3, -60f32);
    let mut points = vec![[0., PLATE_TOP, 0.], [0., low, 0.]];
    let mut triangles = Vec::new();
    for i in 0..SIDES {
        let (s, c) = (std::f32::consts::TAU * i as f32 / SIDES as f32).sin_cos();
        points.extend([[c * (r - 14.), 0., s * (r - 14.)], [c * r, -14., s * r], [c * r, low, s * r]]);
        let at = |i: u32, k: u32| 2 + (i % SIDES) * 3 + k;
        let (a, b) = (i, i + 1);
        triangles.extend([[0, at(b, 0), at(a, 0)], [1, at(a, 2), at(b, 2)]]);
        for k in 0..2 {
            triangles.extend([[at(a, k), at(b, k), at(b, k + 1)], [at(a, k), at(b, k + 1), at(a, k + 1)]]);
        }
    }
    smoothed(&points, &triangles)
}

impl Table {
    fn new(cx: &mut Cx) -> Self {
        let mut renderer = Renderer::default();
        renderer.set_pbr_materials_enabled(true);
        renderer.set_clustered_lighting(true);
        renderer.set_gpu_lightmap_mode(GpuLightmapMode::Realtime);
        renderer.set_display_transform(true);
        let mut world = World::new();
        let backdrop = vec4(0.050, 0.058, 0.068, 1.);
        world.environment = Environment { background: Background::Color(backdrop), ibl: None, fog: Fog::None, sun: None, daylight_sun: None };
        world.sky = None;
        world.sun = SunConfig { dir: Some(key()), ..SunConfig::default() };
        match super::model3d::prepared(&plate(), [0.16, 0.18, 0.20], 0.35) {
            Ok(plate) => {
                renderer.install_static_preview(cx, PLATE, plate, false);
            }
            Err(e) => log!("the turntable has no plate: {e}"),
        }
        let pool = cx.task_pool();
        let for_studio = pool.clone();
        let studio = pool.submit_named(Class::Visible, "projector-studio", move || bake_studio(&for_studio)).map_err(|e| log!("the turntable's studio: {e:?}")).ok();
        let pass = DrawPass::new(cx);
        let color = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 { size: TextureSize::Auto, initial: true });
        let depth = Texture::new_with_format(cx, TextureFormat::DepthD32 { size: TextureSize::Auto, initial: true });
        pass.set_color_texture(cx, &color, DrawPassClearColor::ClearWith(backdrop));
        pass.set_depth_texture(cx, &depth, DrawPassClearDepth::ClearWith(1.));
        pass.set_keep_camera_matrix(cx, true);
        Self {
            renderer, world, list: DrawList::new(cx), glow_list: DrawList::new(cx), pass, color, studio, pending: None, drew: false, wires: None,
            scale: 1., middle: vec3(0., 0., 0.), height: 1., yaw: 0.6, pitch: 0.32, far: 1.,
        }
    }

    fn load(&mut self, cx: &mut Cx, model: &Model) {
        let Some(prepared) = model.prepared.take() else { return };
        self.renderer.unload_model(MODEL);
        self.renderer.install_static_preview(cx, MODEL, prepared, false);
        self.renderer.set_model_casts_shadow(MODEL, true);
        let wires = model.wires.take();
        self.wires = (!wires.is_empty()).then(|| { let count = (wires.len() / WIRE_FLOATS) as u32; corners(cx, wires, (0..count).collect()) });
        let size = model.high - model.low;
        // It stands on the plate and stays over it as it turns.
        let across = (size.x * size.x + size.z * size.z).sqrt() * 0.5;
        self.scale = 1. / across.max(size.y * 0.5).max(1e-9);
        self.middle = vec3((model.low.x + model.high.x) * 0.5, model.low.y, (model.low.z + model.high.z) * 0.5);
        self.height = size.y * self.scale;
        (self.yaw, self.pitch, self.far) = (0.6, if self.height < 0.5 { 0.62 } else { 0.32 }, 1.);
    }

    /// Returns whether the picture changes by itself.
    fn advance(&mut self, cx: &mut Cx) -> bool {
        if let Some(done) = self.studio.as_mut().and_then(TaskHandle::try_take) {
            self.studio = None;
            match done.map_err(|e| format!("{e:?}")).and_then(|done| done) {
                Ok(baked) => self.pending = Some(baked),
                Err(e) => log!("the turntable's studio stays dark: {e}"),
            }
        }
        if let Some(GeneratedEnvMap { map, keyless, sun, daylight, .. }) = self.pending.take_if(|_| self.drew) {
            self.renderer.register_generated_environment(STUDIO, Arc::new(map), keyless.map(Arc::new));
            let key = key();
            let rotation_deg = sun.map_or(0., |own| (key.x.atan2(key.z) - own.dir.x.atan2(own.dir.z)).to_degrees().rem_euclid(360.));
            let environment = &mut self.world.environment;
            environment.ibl = Some(Ibl { key_reflection: KeyReflection::Map, source: IblSource::Hdri(STUDIO), intensity: 1.25, rotation_deg });
            (environment.sun, environment.daylight_sun) = (sun, daylight);
            self.world.mark_render_dirty();
        }
        self.pending.is_some() || self.studio.is_some() || !self.renderer.items_ready(cx)
    }

    /// The model's place on the plate.
    fn place(&self) -> Mat4f {
        let (s, c) = self.yaw.sin_cos();
        let (s, c, k, m) = (s * self.scale, c * self.scale, self.scale, self.middle);
        Mat4f { v: [c, 0., -s, 0., 0., k, 0., 0., s, 0., c, 0., -(c * m.x + s * m.z), PLATE_TOP - k * m.y, s * m.x - c * m.z, 1.] }
    }

    fn draw(&mut self, cx: &mut Cx2d, size: Vec2d, dpi: f64, wired: bool, sky: &mut DrawSceneSky, models: &mut DrawSceneSkinned, holo: &mut DrawHolo) {
        let place = self.place();
        self.renderer.rebuild_models(|list| {
            if list.len() != 2 {
                list.clear();
                list.extend([MODEL, PLATE].map(|model| ModelInstance {
                    model: model.into(), transform: Mat4f::identity(), tint: vec4(1., 1., 1., 1.), color_adjust: vec4(0., 1.04, 1.1, 0.), dynamic: true, depth_order: 0.,
                    part_poses: Vec::new(), custom_material: None, layer_materials: Vec::new(), lamps: Default::default(),
                }));
            }
            list[0].transform = place;
        });
        // A little below its own middle, so that the plate is seen as well.
        let middle = vec3(0., self.height * 0.42 - 0.04, 0.);
        let reach = (self.height * 0.5).hypot(1.08);
        let far = reach / (FIELD.to_radians() * 0.5).sin() * 1.06 * self.far;
        let from = middle + vec3(0., self.pitch.sin(), self.pitch.cos()) * far;
        let floor = vec3(PLATE_RADIUS, 0., PLATE_RADIUS);
        self.renderer.set_csm_scene_bounds(Some((vec3(-floor.x, -0.1, -floor.z), vec3(floor.x, self.height + 0.1, floor.z))));
        self.renderer.set_csm_config(DEFAULT_CSM_CONFIG.tile_resolution, far + 3.);
        self.renderer.set_csm_focus_distance(Some(far));
        self.pass.set_size(cx, size);
        cx.make_child_pass(&self.pass);
        cx.begin_pass(&self.pass, Some(dpi));
        self.glow_list.begin_always(cx);
        let state = SceneState3D {
            time: cx.time(), camera_pos: from, view: Mat4f::look_at(from, middle, vec3(0., 1., 0.)), projection: Mat4f::perspective(FIELD, (size.x / size.y) as f32, 0.05, far + 30.),
            viewport_rect: Rect { pos: dvec2(0., 0.), size },
        };
        set_pass_camera(cx.cx, &self.pass, &state);
        let mut draws = SceneDraws {
            cube: None, alpha: None, sky, sky_analytic: None, terrain: None, shadow: None, shadow_sdf: None, firework: None, flare: None,
            water: None, screen: None, screen_instances: &[], view_model: None,
        };
        // Written by anybody, so its faces may look either way.
        models.draw_vars.options.cull_mode = CullMode::None;
        self.renderer.draw_scene_full(&mut Cx3d::new(cx.cx), &mut self.list, &mut draws, &self.world, state, None, Some(models));
        self.drew = true;
        if let Some(wires) = self.wires.as_ref().filter(|_| wired) {
            holo.color = vec4(1., 0.80, 0.45, 0.85);
            holo.draw(cx, wires, place, Glow::Wire);
        }
        self.glow_list.end(cx);
        cx.end_pass(&self.pass);
    }
}

/// Towards the studio's key light: high, to the left and before the model.
fn key() -> Vec3f {
    vec3(-0.45, 0.76, 0.47).normalize()
}

/// What goes on on the projector.
pub struct Show {
    pub projector: Projector,
    playback: Playback,
    cinema: Cinema,
    table: Option<Table>,
    sheet: Option<Sheet>,
    spectrum: Box<Spectrum>,
    /// The slide that was taken in last.
    id: Option<u64>,
    pub wired: bool,
    touched: f64,
    now: f64,
    /// The picture, whoever drew it, and in which drawing.
    picture: Option<(Texture, DrawPassId)>,
    drawn: u64,
    /// The size and the pixels per point of the largest view that drew then, and of the picture.
    seen: (Vec2d, f64),
    finest: (Vec2d, f64),
    /// The slide whose picture that is.
    pictured: Option<u64>,
    /// Said in the middle of the screen on standby.
    pub words: String,
    info: String,
}

impl Show {
    pub fn new() -> (Rc<RefCell<Self>>, MusicOut) {
        let (music, out) = music();
        let show = Self {
            projector: Projector::default(), playback: Playback::new(music), cinema: Cinema::default(), table: None, sheet: None, spectrum: Default::default(), id: None,
            wired: false, touched: 0., now: 0., picture: None, drawn: 0, seen: (dvec2(1., 1.), 1.), finest: (dvec2(1., 1.), 1.), pictured: None, words: String::new(), info: String::new(),
        };
        (Rc::new(RefCell::new(show)), out)
    }

    pub fn slide(&self) -> Option<&Arc<ProjectorSlide>> {
        self.projector.shown()
    }

    /// Whether what is shown can stand still.
    pub fn can_pause(&self) -> bool {
        self.slide().is_some_and(|slide| !matches!(slide.made, Made::Page(_)))
    }

    pub fn play_or_pause(&mut self) {
        let is_over = self.playback.track().is_some_and(|track| self.projector.head.at >= track.seconds());
        if is_over { self.replay() } else { self.projector.head.plays = !self.projector.head.plays && !self.projector.is_shown_held() }
    }

    pub fn replay(&mut self) {
        self.projector.replay();
        if !self.projector.is_building() {
            self.playback.rewind();
        }
    }

    pub fn speaker(&self) -> Speaker {
        self.playback.speaker()
    }

    /// What the robot gets has this number, see [`Playback::number`].
    pub fn playback(&self) -> u64 {
        self.playback.number()
    }

    /// The picture that a beam can show in the air, if the slide is one.
    pub fn picture(&self) -> Option<(Texture, DrawPassId)> {
        self.picture.clone().filter(|_| self.pictured.is_some() && self.pictured == self.slide().map(|slide| slide.id))
    }

    /// Takes in a slide that is new on the screen. `robot`: the session of a robot that may play it.
    fn take_in(&mut self, cx: &mut Cx, robot: Option<u32>) {
        let track = self.projector.shown().and_then(|slide| if let Made::Music(track) = &slide.made { Some(track.clone()) } else { None });
        self.playback.take_in(track, robot, self.projector.last_order());
        self.cinema.end(cx, &mut self.projector.bench);
        self.info.clear();
        self.touched = 0.;
        let Some(slide) = self.projector.shown().cloned() else {
            // On standby nothing of it stays with the GPU.
            (self.table, self.sheet, self.picture, self.pictured) = (None, None, None, None);
            *self.spectrum = Spectrum::default();
            return;
        };
        match &slide.made {
            Made::Film(film) => {
                let mode = if let ProjectorContent::Motion { loop_mode, .. } = slide.content { loop_mode } else { LoopMode::Loop };
                self.cinema.load(cx, film, mode, &mut self.projector.bench);
            }
            Made::Model(model) => {
                self.table.get_or_insert_with(|| Table::new(cx)).load(cx, model);
                let size = model.high - model.low;
                // The longest side says which unit reads best.
                let (unit, per_m) = match size.x.max(size.y).max(size.z) { most if most < 0.1 => ("mm", 1e3), most if most < 1. => ("cm", 1e2), _ => ("m", 1.) };
                let _ = write!(self.info, "{} triangles  ·  {:.1} × {:.1} × {:.1} {unit}", grouped(model.triangles), size.x * per_m, size.y * per_m, size.z * per_m);
            }
            // It is heard at once.
            Made::Music(_) => self.projector.saw(slide.id),
            Made::Page(_) => {}
        }
    }

    /// Goes on by a frame. `robot` as for [`Self::take_in`]; `send` hands it samples of the playback with
    /// that number. Returns whether the
    /// screen is to be drawn again.
    pub fn advance(&mut self, cx: &mut Cx, now: f64, robot: Option<u32>, send: impl FnOnce(u64, &[i16]) -> usize) -> bool {
        let seconds = (now - self.now).clamp(0., 0.1);
        self.now = now;
        let mut is_new = self.projector.poll(&cx.task_pool(), now);
        let id = self.projector.shown().map(|slide| slide.id);
        if id != self.id {
            self.id = id;
            self.take_in(cx, robot);
            is_new = true;
        }
        if self.projector.head.plays {
            self.projector.head.at += seconds;
        }
        let order = self.projector.last_order();
        self.playback.advance(&mut self.projector.head, order, robot, send);
        let Some(slide) = self.projector.shown().cloned() else { return true };
        let Playhead { at, plays } = self.projector.head;
        let moves = match &slide.made {
            Made::Film(_) => {
                let moves = self.cinema.advance(cx, at, now, &mut self.projector.bench);
                let waits = self.pictured == Some(slide.id) && !self.projector.is_seen();
                let came_out = if waits { self.cinema.came_out(cx) } else { None };
                match (&moves, &came_out) {
                    (Err(why), _) | (_, Some(Err(why))) => self.projector.withdraw(slide.id, why.clone()),
                    (_, Some(Ok(()))) => self.projector.saw(slide.id),
                    _ => {}
                }
                moves.unwrap_or(true)
            }
            Made::Model(_) => {
                let turns = plays && now - self.touched > RESTS;
                if self.pictured == Some(slide.id) && !self.projector.is_seen() && self.table.as_ref().is_some_and(|table| table.renderer.items_ready(cx)) {
                    self.projector.saw(slide.id);
                }
                self.table.as_mut().is_some_and(|table| {
                    if turns {
                        table.yaw = (table.yaw + SPIN * seconds as f32) % std::f32::consts::TAU;
                    }
                    table.advance(cx) || turns
                })
            }
            Made::Music(track) => {
                self.spectrum.look(track, (at * f64::from(track.rate)) as u64, plays, seconds as f32);
                plays || self.spectrum.bands.iter().any(|band| *band > 0.01)
            }
            Made::Page(_) => false,
        };
        moves || is_new
    }

    pub fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        if let Some(draw) = &mut self.cinema.draw {
            draw.handle_event(cx, event);
        }
    }
}

/// 35652 as 35 652.
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(digit);
    }
    out
}

/// The largest picture of 16 by 9 in the middle of a place.
fn wide(room: Rect) -> Rect {
    let width = room.size.x.min(room.size.y * 16. / 9.);
    let size = dvec2(width, width * 9. / 16.);
    Rect { pos: room.pos + (room.size - size) * 0.5, size }
}

#[derive(Script, ScriptHook, Widget)]
pub struct ProjectorView {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[rust] area: Area,
    #[live] draw_back: DrawColor,
    #[live] draw_picture: DrawQuad,
    #[live] draw_standby: DrawQuad,
    #[live] draw_bar: DrawColor,
    #[live] draw_words: DrawText,
    #[live] draw_info: DrawText,
    #[live] draw_holo: DrawHolo,
    #[live] draw_sky: DrawSceneSky,
    #[live] draw_models: DrawSceneSkinned,
    #[live] spare: f64,
    #[live] off_screen: bool,
    #[visible] #[live(true)] visible: bool,
    #[find] #[redraw] #[live] page: WidgetRef,
    /// This view and not another one shows the page.
    #[rust] has_page: bool,
    #[rust] show: Option<Rc<RefCell<Show>>>,
    #[rust] last_drag: Vec2d,
}

impl ProjectorView {
    pub fn set_show(&mut self, show: Rc<RefCell<Show>>) {
        self.show = Some(show);
    }

    /// Gives this view the page, or takes it away. There is one at a time.
    pub fn hold_page(&mut self, cx: &mut Cx, holds: bool) {
        if self.has_page != holds {
            self.has_page = holds;
            self.page.set_visible(cx, holds);
            self.area.redraw(cx);
        }
    }

    pub fn page(&self) -> WebViewRef {
        self.page.as_web_view()
    }

    pub fn set_spare(&mut self, cx: &mut Cx, spare: f64) {
        if self.spare != spare {
            self.spare = spare;
            self.area.redraw(cx);
        }
    }

    /// Renders the slide's picture, unless another view did so in this drawing.
    fn render(&mut self, cx: &mut Cx2d, show: &mut Show, slide: &ProjectorSlide, room: Rect) {
        let mine = (room.size, cx.current_dpi_factor());
        let is_finer = |a: (Vec2d, f64), b: (Vec2d, f64)| a.0.x * a.1 > b.0.x * b.1;
        if show.drawn == cx.redraw_id {
            // The largest of the views says how fine the next picture is.
            if is_finer(mine, show.seen) {
                show.seen = mine;
            }
            return;
        }
        show.finest = if is_finer(show.seen, mine) { show.seen } else { mine };
        show.seen = mine;
        show.drawn = cx.redraw_id;
        let (room, dpi) = show.finest;
        let new = match &slide.made {
            Made::Film(_) => {
                let width = (room.x * dpi).clamp(320., WIDEST);
                // Even, as some effects halve it.
                let pixels = ((width * 0.5) as u32 * 2, (width * 9. / 32.) as u32 * 2);
                show.cinema.draw(cx, pixels)
            }
            Made::Model(_) => show.table.as_mut().map(|table| {
                let fine = (dpi * 2.).min(WIDEST / room.x.max(1.)).max(dpi);
                table.draw(cx, room, fine, show.wired, &mut self.draw_sky, &mut self.draw_models, &mut self.draw_holo);
                (table.color.clone(), table.pass.draw_pass_id())
            }),
            Made::Music(track) => {
                let mut sheet = show.sheet.take().unwrap_or_else(|| Sheet::new(cx));
                let picture = sheet.draw(cx, room, dpi, |cx, room| self.draw_music(cx, show, track, room));
                show.sheet = Some(sheet);
                Some(picture)
            }
            Made::Page(_) => None,
        };
        if new.is_some() {
            (show.picture, show.pictured) = (new, Some(slide.id));
        }
    }

    fn write_middle(&mut self, cx: &mut Cx2d, room: Rect, words: &str) {
        let width = (room.size.x - 48.).max(1.);
        let height = f64::from(self.draw_words.layout(cx, 0., 0., Some(width as f32), true, Align { x: 0.5, y: 0. }, words).size_in_lpxs.height);
        // The middle of the rings is a little above the picture's.
        let place = Walk::fixed(width, height).with_abs_pos(room.pos + dvec2(24., room.size.y * 0.46 - height * 0.5));
        self.draw_words.draw_walk_with_wrap(cx, place, Align { x: 0.5, y: 0. }, true, words);
    }

    /// The piece as a whole with the part that has sounded, and over it the tones that sound now.
    fn draw_music(&mut self, cx: &mut Cx2d, show: &Show, track: &Track, room: Rect) {
        let color = holo::color(super::SlideKind::Synth);
        let margin = room.size.x * 0.06;
        let (left, width) = (room.pos.x + margin, room.size.x - 2. * margin);
        let floor = room.pos.y + room.size.y * 0.62;
        let step = width / BANDS as f64;
        for (i, band) in show.spectrum.bands.iter().enumerate() {
            let high = 2. + f64::from(*band) * room.size.y * 0.48;
            let part = i as f32 / BANDS as f32;
            self.draw_bar.color = vec4(color.x * (0.75 + 0.5 * part).min(1.3), color.y * (0.8 + 0.9 * part), 1., 1.);
            self.draw_bar.draw_abs(cx, Rect { pos: dvec2(left + step * i as f64 + step * 0.14, floor - high), size: dvec2(step * 0.72, high) });
        }
        let played = (show.projector.head.at / track.seconds().max(1e-6)) as f32;
        let (step, middle) = (width / WAVE as f64, room.pos.y + room.size.y * 0.78);
        for (i, loud) in track.wave.iter().enumerate() {
            let high = (f64::from(*loud) * room.size.y * 0.20).max(1.5);
            let has = (i as f32 + 0.5) / WAVE as f32 <= played;
            self.draw_bar.color = if has { color } else { vec4(0.25, 0.26, 0.34, 1.) };
            self.draw_bar.draw_abs(cx, Rect { pos: dvec2(left + step * i as f64 + step * 0.15, middle - high * 0.5), size: dvec2(step * 0.7, high) });
        }
    }
}

impl Widget for ProjectorView {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.visible {
            return DrawStep::done();
        }
        if self.off_screen {
            if let Some(show) = self.show.clone() {
                let show = &mut *show.borrow_mut();
                if let Some(slide) = show.slide().cloned() {
                    self.render(cx, show, &slide, Rect { pos: dvec2(0., 0.), size: OFF_SCREEN });
                }
            }
            return DrawStep::done();
        }
        let mut walk = walk;
        if walk.height.is_fit() {
            let width = cx.peek_walk_turtle(Walk { height: Size::Fixed(1.), ..walk }).size.x;
            let most = cx.turtle().rect().size.y - self.spare;
            walk.height = Size::Fixed((width * 9. / 16.).min(most).max(120.));
        }
        let rect = cx.walk_turtle(walk);
        if rect.size.x < 2. || rect.size.y < 2. {
            return DrawStep::done();
        }
        self.draw_back.draw_abs(cx, rect);
        self.area = self.draw_back.area();
        let Some(show) = self.show.clone() else { return DrawStep::done() };
        let show = &mut *show.borrow_mut();
        let room = wide(rect);
        let Some(slide) = show.slide().cloned() else {
            self.draw_standby.draw_vars.set_dyn_instance(cx, live_id!(time), &[(show.now % 1000.) as f32]);
            self.draw_standby.draw_abs(cx, room);
            let words = std::mem::take(&mut show.words);
            self.write_middle(cx, room, &words);
            show.words = words;
            return DrawStep::done();
        };
        match &slide.made {
            Made::Film(_) | Made::Model(_) | Made::Music(_) => {
                self.render(cx, show, &slide, room);
                if show.pictured == Some(slide.id) {
                    if let Some((picture, pass)) = &show.picture {
                        cx.read_pass_id(*pass);
                        self.draw_picture.draw_vars.set_texture(0, picture);
                        self.draw_picture.draw_abs(cx, room);
                    }
                }
                if !show.info.is_empty() {
                    self.draw_info.draw_abs(cx, rect.pos + dvec2(12., 10.), &show.info);
                }
            }
            Made::Page(_) if !self.has_page => self.write_middle(cx, room, "The page is on the other screen."),
            Made::Page(_) => {
                // A page fills whatever shape there is.
                self.page.draw_walk_all(cx, scope, Walk { abs_pos: Some(rect.pos), ..Walk::fixed(rect.size.x, rect.size.y) });
                let words = match self.page.as_web_view().state().mode {
                    WebViewMode::Pending | WebViewMode::Unsupported => "Opening the page",
                    _ => return DrawStep::done(),
                };
                self.draw_back.draw_abs(cx, rect);
                self.write_middle(cx, room, words);
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.page.handle_event(cx, event, scope);
        let Some(show) = self.show.clone() else { return };
        // Nothing else here is touched.
        if !show.borrow().slide().is_some_and(|slide| matches!(slide.made, Made::Model(_))) {
            return;
        }
        let hit = event.hits(cx, self.area);
        let show = &mut *show.borrow_mut();
        let now = show.now;
        let Some(table) = &mut show.table else { return };
        match hit {
            Hit::FingerHoverIn(_) => cx.set_cursor(MouseCursor::Grab),
            Hit::FingerDown(e) => {
                (self.last_drag, show.touched) = (e.abs, now);
                cx.set_key_focus(self.area);
                cx.set_cursor(MouseCursor::Grabbing);
            }
            Hit::FingerMove(e) => {
                let delta = e.abs - self.last_drag;
                (self.last_drag, show.touched) = (e.abs, now);
                table.yaw += delta.x as f32 * 0.009;
                table.pitch = (table.pitch + delta.y as f32 * 0.008).clamp(-0.1, 1.55);
                self.area.redraw(cx);
            }
            Hit::FingerUp(_) => {
                show.touched = now;
                cx.set_cursor(MouseCursor::Grab);
            }
            Hit::FingerScroll(e) => {
                show.touched = now;
                table.far = (table.far * (e.scroll.y as f32 * 0.003).clamp(-1., 1.).exp()).clamp(0.25, 4.);
                self.area.redraw(cx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_shape_in_any_room() {
        for (x, y) in [(1000., 300.), (300., 1000.), (1600., 900.), (3., 2.)] {
            let room = Rect { pos: dvec2(10., 20.), size: dvec2(x, y) };
            let picture = wide(room);
            assert!((picture.size.x / picture.size.y - 16. / 9.).abs() < 1e-9);
            assert!(picture.size.x <= x + 1e-9 && picture.size.y <= y + 1e-9 && ((picture.size.x - x).abs() < 1e-9 || (picture.size.y - y).abs() < 1e-9));
            assert!((picture.pos + picture.size * 0.5 - room.pos - room.size * 0.5).length() < 1e-9);
        }
        assert_eq!([7, 652, 35_652, 1_000_000].map(grouped), ["7", "652", "35 652", "1 000 000"]);
    }

    #[test]
    fn the_plate_looks_up_and_out() {
        let mesh = plate();
        for (p, n) in mesh.positions.iter().zip(&mesh.normals) {
            // Nowhere towards its own middle.
            assert!(p[0] * n[0] + (p[1] + 0.03) * n[1] + p[2] * n[2] > 0., "{n:?} at {p:?}");
        }
    }

    fn show_of(source: &str) -> (Cx, Rc<RefCell<Show>>, u64) {
        let cx = Cx::new(Box::new(|_, _| {}));
        let (show, _) = Show::new();
        let content = ProjectorContent::Motion { title: "x".into(), splash_code: source.into(), caption: String::new(), duration_s: None, loop_mode: LoopMode::Once };
        let id = show.borrow_mut().projector.show(content);
        (cx, show, id)
    }

    /// Goes on by frames until it `is_there`, and returns the longest of them in s.
    fn frames(cx: &mut Cx, show: &mut Show, now: &mut f64, is_there: impl Fn(&Show) -> bool) -> f64 {
        let (began, mut longest) = (std::time::Instant::now(), 0f64);
        while !is_there(show) {
            assert!(began.elapsed().as_secs() < 60, "{:?}", show.projector.fault());
            // Slower than the clock: how long a build may take is no matter here.
            *now += 1e-4;
            let frame = std::time::Instant::now();
            show.advance(cx, *now, None, |_, _| 0);
            longest = longest.max(frame.elapsed().as_secs_f64());
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        longest
    }

    /// Nobody draws here, so the longest frame is what the scripts cost the screen: nothing.
    #[test]
    fn a_film_that_never_ends_a_picture_does_not_hold_the_screen() {
        // Between two of the looks that a film gets before it is shown.
        let busy = "{ let mut x = 0 for i in 0..1000000000 { x = x + i } x }";
        let rects = (0..400).map(|_| format!("Rect{{size: vec2(4, 4) fill: #fff x: fn(t) {{ if t > 0.2 && t < 2.9 {busy} else {{ 0.0 }} }}}}")).collect::<Vec<_>>().join("\n");
        let (mut cx, show, id) = show_of(&format!("use mod.motion.*\nMotion{{size: vec2(320, 180) duration: 12.0 layers: [{rects}]}}"));
        let show = &mut *show.borrow_mut();
        let mut now = 0.;
        frames(&mut cx, show, &mut now, |show| show.slide().is_some());
        show.projector.head.at = 1.;
        let longest = frames(&mut cx, show, &mut now, |show| show.cinema.asked.is_some_and(|at| at > 0.2) && show.cinema.step.as_ref().is_some_and(|step| step.until.is_some()));
        assert!(longest < 0.5, "a frame took {longest} s");
        now += FRAME_S + 1.;
        let frame = std::time::Instant::now();
        show.advance(&mut cx, now, None, |_, _| 0);
        assert!(frame.elapsed().as_secs_f64() < 0.5 && show.slide().is_none());
        assert!(show.projector.outcome(id).unwrap().unwrap_err().contains("longer than"));
        // And its worker is free again.
        show.projector.show(super::super::presets::Preset::Rocket.content(false));
        frames(&mut cx, show, &mut now, |show| show.slide().is_some());
    }

    #[test]
    fn clearing_lets_go_of_all_that_a_slide_had() {
        use super::super::presets::Preset;
        let (mut cx, show, _) = show_of(super::super::presets::HINT_MOTION);
        let show = &mut *show.borrow_mut();
        let mut now = 0.;
        frames(&mut cx, show, &mut now, |show| show.cinema.frame.is_some());
        let stop = show.cinema.stop.clone();
        let picture = (Texture::new(&mut cx), DrawPass::new(&mut cx).draw_pass_id());
        (show.picture, show.pictured) = (Some(picture), show.id);
        assert!(show.picture().is_some());
        show.projector.clear();
        show.advance(&mut cx, now, None, |_, _| 0);
        assert!(stop.is_stopped() && show.cinema.doc.is_none() && show.cinema.frame.is_none() && show.cinema.step.is_none() && show.cinema.draw.is_none());
        assert!(show.picture.is_none() && show.pictured.is_none() && show.table.is_none() && show.sheet.is_none() && show.playback.track().is_none());
        // A tune is heard at once, so it came out well, and it goes as well.
        let id = show.projector.show(Preset::Chiptune.content(false));
        frames(&mut cx, show, &mut now, |show| show.id == Some(id));
        assert_eq!(show.projector.outcome(id), Some(Ok(())));
        let track = Arc::downgrade(show.playback.track().unwrap());
        show.projector.clear();
        show.advance(&mut cx, now, None, |_, _| 0);
        assert!(track.upgrade().is_none(), "and its memory with it");
    }
}
