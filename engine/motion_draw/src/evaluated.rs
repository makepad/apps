//! Documents whose every script runs away from the thread that draws: for
//! one that nobody has read, and that may loop or grow without end.
//!
//! A worker owns the [`EvaluatedDoc`]: the document and its 3D scenes, each
//! with its closures. [`EvaluatedDoc::eval`] gives an [`EvaluatedFrame`],
//! which is data alone: no VM, no document, no closure. The drawing thread
//! records it with [`crate::MotionDraw::draw_evaluated_fit`] and never waits
//! for a script. It can end an evaluation at any time through the document's
//! [`EvaluationStop`].
//!
//! Such a document has no files, and nothing in it compiles code of its own
//! on the drawing side: widgets, shaders (layers, material hooks, passes),
//! models and pictures from a library are refused when it loads, wherever in
//! its time they show. What only a frame can tell is refused by that frame.

use super::scene3d::{adopt, deepest_pass, layer_pictures, parent_key, parents, scene_identity, Audio, SCENE_IDLE_FRAMES};
use super::{target_format, Drawn, MotionDraw};
use makepad_motion::frame::{Affine, Item, ItemKind, MotionFrame};
use makepad_motion::model::{Diagnostic, Fit, Layer, LayerKind, Loc, Media, PostPassSpec, SceneSource};
use makepad_motion::scene::SceneRequest;
use makepad_motion::{MotionDoc, DOC_CODE_FILE, DOC_FILE};
use makepad_render_graph::pass::PassFn;
use makepad_render_graph::PassDecl;
use makepad_stage_motion3d::doc::{MediaResolver, Scene3dDoc};
use makepad_stage_motion3d::eval::{EvalCache, EvalInput};
use makepad_stage_motion3d::frame::SceneFrame;
use makepad_stage_motion3d::layer::{FrameTime, SceneFrameLayer, PREVIEW_PHYSICS_BUDGET};
use makepad_stage_motion3d::script::MediaRef;
use makepad_widgets::makepad_script::ScriptInterrupt;
use makepad_widgets::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// What a scene is told that asks for a file or a library's asset.
pub const NO_FILES: &str = "a projected film has no files";
const STOPPED: &str = "the evaluation was stopped";
/// Scenes that are not in a frame are kept for their return up to this many.
const KEPT_SCENES: usize = 32;

/// Gives a scene nothing.
pub struct NoFiles;

impl MediaResolver for NoFiles {
    fn load(&self, _media: &MediaRef) -> Result<Arc<Vec<u8>>, String> {
        Err(NO_FILES.into())
    }
}

#[derive(Default)]
struct Stops {
    stopped: AtomicBool,
    /// Every VM that runs for the document. Locked to add one and to stop
    /// them, never while a script runs.
    vms: Mutex<Vec<ScriptInterrupt>>,
}

/// Ends what runs for a document, from any thread and for good: the script
/// that runs bails within about a thousand instructions, and none starts
/// again.
#[derive(Clone, Default)]
pub struct EvaluationStop(Arc<Stops>);

impl EvaluationStop {
    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::SeqCst);
        self.0.vms.lock().unwrap_or_else(|e| e.into_inner()).iter().for_each(ScriptInterrupt::interrupt);
    }

    pub fn is_stopped(&self) -> bool {
        self.0.stopped.load(Ordering::SeqCst)
    }

    fn watch(&self, vm: ScriptInterrupt) {
        self.0.vms.lock().unwrap_or_else(|e| e.into_inner()).push(vm.clone());
        // It may have been stopped before this VM was there.
        if self.is_stopped() {
            vm.interrupt();
        }
    }
}

struct LoadedScene {
    key: u64,
    doc: Scene3dDoc,
    cache: EvalCache,
}

/// A document and its scenes, for the worker that evaluates them.
pub struct EvaluatedDoc {
    doc: MotionDoc,
    scenes: HashMap<String, LoadedScene>,
    stop: EvaluationStop,
}

/// A document at one moment, as data. See [`MotionDraw::draw_evaluated_fit`].
pub struct EvaluatedFrame {
    pub frame: MotionFrame,
    scenes: HashMap<String, EvaluatedScene>,
}

/// A 3D scene at one moment of its layer.
pub(crate) struct EvaluatedScene {
    frame: SceneFrame,
    time: FrameTime,
}

fn is_own(code: &PassFn) -> bool {
    code.at.file == DOC_FILE || code.at.file == DOC_CODE_FILE || code.at.file.starts_with("motion3d://")
}

/// Whether the document itself wrote a shader of this pass. The kits' own are known.
fn has_own_code(pass: &PassDecl) -> bool {
    pass.pixel.as_fn().is_some_and(is_own) || pass.helpers.iter().any(|helper| helper.code.as_fn().is_some_and(is_own))
}

fn posts_own_code(passes: &[PostPassSpec]) -> bool {
    passes.iter().any(|pass| has_own_code(&pass.decl))
}

const OWN_SHADER: &str = "a shader of its own is not run here: use the kits' materials and passes";

/// Why this layer is not shown, whenever it would be.
fn refusal(layer: &Layer) -> Option<&'static str> {
    let asset = |media: &Media| matches!(media, Media::Asset(_));
    match &layer.kind {
        LayerKind::Widget { .. } => Some("a widget is not run here"),
        LayerKind::Shader { .. } => Some(OWN_SHADER),
        LayerKind::Scene3D { .. } => Some(NO_FILES),
        LayerKind::Image { src, .. } | LayerKind::Video { src, .. } | LayerKind::Svg { src, .. } | LayerKind::Vector { src, .. } if asset(src) => Some(NO_FILES),
        LayerKind::Character(character) if matches!(character.model, makepad_motion::character::Model::Asset(_)) => Some(NO_FILES),
        LayerKind::Scene3dDoc { assets, textures, videos, .. } if !assets.is_empty() || textures.iter().chain(videos).any(|(_, media)| asset(media)) => Some(NO_FILES),
        LayerKind::Group { post, .. } if posts_own_code(&post.0) => Some(OWN_SHADER),
        _ => None,
    }
}

impl EvaluatedDoc {
    /// Load the document, refuse what it may not have anywhere in its time,
    /// and load every 3D scene of it, whenever that shows. Slow: for a worker.
    pub fn load(source: &str, stop: &EvaluationStop) -> Result<Self, Vec<Diagnostic>> {
        let stopped = || vec![Diagnostic::error(Loc { line: 1, col: 1 }, "", STOPPED)];
        if stop.is_stopped() {
            return Err(stopped());
        }
        let doc = MotionDoc::load(source)?;
        stop.watch(doc.interrupt());
        let mut refused: Vec<Diagnostic> = doc.every_layer().into_iter().filter_map(|layer| refusal(layer).map(|why| Diagnostic::error(layer.loc, layer.path.clone(), why))).collect();
        if posts_own_code(&doc.post) {
            refused.push(Diagnostic::error(Loc { line: 1, col: 1 }, "post", OWN_SHADER));
        }
        if !refused.is_empty() {
            return Err(refused);
        }
        let out = Self { doc, scenes: HashMap::new(), stop: stop.clone() };
        // By what the document says, not by what some frame shows.
        let scenes: Vec<(String, Loc, [f64; 2], SceneRequest)> = out.doc.every_layer().into_iter().filter_map(|layer| {
            let LayerKind::Scene3dDoc { scene, loc, written, .. } = &layer.kind else { return None };
            let context = &out.doc.context;
            Some((layer.path.clone(), *loc, out.doc.size, SceneRequest {
                scene: scene.clone(), first_line: loc.line, written: *written, bpm: out.doc.bpm, modules: context.modules.clone(), signals: context.signals.clone(), edit_offset: 0.0,
            }))
        }).collect();
        let mut faults = Vec::new();
        for (path, loc, size, request) in scenes {
            if stop.is_stopped() {
                return Err(stopped());
            }
            // A template's inputs are complete in a frame only: that one loads it.
            if matches!(request.scene, SceneSource::Template { .. }) {
                continue;
            }
            let loaded = load_scene(&request, 0, &path, stop).and_then(|mut scene| {
                let time = FrameTime { t: 0.0, fps: 60.0, edit_offset: 0.0 };
                eval_scene(&mut scene, &request, 0.0, size, &time).map_err(|why| vec![Diagnostic::error(loc, path.clone(), why)])
            });
            if let Err(all) = loaded {
                faults.extend(all);
            }
        }
        if faults.is_empty() { Ok(out) } else { Err(faults) }
    }

    pub fn doc(&self) -> &MotionDoc {
        &self.doc
    }

    /// The document at `t`. An error ends it: it was stopped, or shows what
    /// it may not have.
    pub fn eval(&mut self, t: f64) -> Result<EvaluatedFrame, String> {
        if self.stop.is_stopped() {
            return Err(STOPPED.into());
        }
        let mut frame = self.doc.eval(t);
        let mut scenes = HashMap::new();
        let bpm = self.doc.bpm;
        let Self { scenes: loaded, stop, .. } = self;
        let mut show = |item: &mut Item| {
            let ItemKind::Scene3dDoc { scene, size, local_time, edit_offset, fps, .. } = &item.kind else { return Ok(()) };
            if stop.is_stopped() {
                return Err(STOPPED.to_string());
            }
            let (key, _, _) = scene_identity(&mut HashMap::new(), &item.path, scene, bpm);
            let request = SceneRequest::of(&item.kind).expect("a 3D scene");
            if loaded.get(&item.path).is_none_or(|scene| scene.key != key) {
                let scene = load_scene(&request, key, &item.path, stop).map_err(|all| all.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"))?;
                loaded.insert(item.path.clone(), scene);
            }
            let scene = loaded.get_mut(&item.path).expect("it was loaded");
            let time = FrameTime { t: *local_time as f32, fps: *fps as f32, edit_offset: *edit_offset as f32 };
            let evaluated = eval_scene(scene, &request, *local_time, *size, &time).map_err(|why| format!("{}: {why}", item.path))?;
            scenes.insert(item.path.clone(), EvaluatedScene { frame: evaluated, time });
            // The document's VM stays here: what goes out names its scene and no more.
            if let ItemKind::Scene3dDoc { scene, modules, .. } = &mut item.kind {
                *scene = SceneSource::Template { source: format!("{key:016x}").into(), inputs: Vec::new() };
                *modules = Default::default();
            }
            Ok(())
        };
        each_item(&mut frame.items, &mut show)?;
        for (_, items) in &mut frame.data_layers {
            each_item(items, &mut show)?;
        }
        if loaded.len() > KEPT_SCENES {
            loaded.retain(|path, _| scenes.contains_key(path));
        }
        if stop.is_stopped() {
            return Err(STOPPED.into());
        }
        Ok(EvaluatedFrame { frame, scenes })
    }
}

fn load_scene(request: &SceneRequest, key: u64, path: &str, stop: &EvaluationStop) -> Result<LoadedScene, Vec<Diagnostic>> {
    let at_doc = |d: &makepad_stage_motion3d::script::Diagnostic| {
        let mut out = Diagnostic::error(Loc { line: d.loc.line, col: d.loc.col }, if d.path.is_empty() { path.to_string() } else { format!("{path}.{}", d.path) }, d.message.clone());
        out.hint = d.hint.clone();
        out
    };
    let mut doc = request.load(path, &NoFiles).map_err(|all| all.iter().filter(|d| d.is_error()).map(at_doc).collect::<Vec<_>>())?;
    stop.watch(doc.interrupt());
    // A file that does not load is a warning of some scenes, which then show without it.
    if let Some(d) = doc.warnings.iter().find(|d| d.message.contains(NO_FILES)) {
        return Err(vec![at_doc(d)]);
    }
    if !doc.models.is_empty() {
        return Err(vec![Diagnostic::error(Loc { line: request.first_line, col: 1 }, path, "a model that is built by a program is not shown in a film")]);
    }
    doc.set_physics_budget(Some(PREVIEW_PHYSICS_BUDGET));
    Ok(LoadedScene { key, doc, cache: EvalCache::default() })
}

fn eval_scene(scene: &mut LoadedScene, request: &SceneRequest, local_time: f64, size: [f64; 2], time: &FrameTime) -> Result<SceneFrame, String> {
    scene.doc.set_exact_time(Some(local_time));
    let aspect = (size[0] / size[1].max(1e-9)) as f32;
    let frame = scene.doc.eval(&EvalInput { t: time.t, aspect, audio: &Audio(&*request.signals), edit_offset: time.edit_offset }, &mut scene.cache);
    let own_pass = frame.post.passes.is_some() || frame.post.graph.as_ref().is_some_and(|(passes, _)| passes.iter().any(has_own_code));
    // A template's materials are its kit's.
    let own_material = matches!(request.scene, SceneSource::Object(_)) && frame.meshes.iter().any(|mesh| mesh.material.shader.is_some());
    if own_pass || own_material { Err(OWN_SHADER.into()) } else { Ok(frame) }
}

/// Every item of a frame, also those inside others and on the surfaces of a scene.
fn each_item(items: &mut [Item], f: &mut dyn FnMut(&mut Item) -> Result<(), String>) -> Result<(), String> {
    for item in items {
        f(item)?;
        match &mut item.kind {
            ItemKind::Group { children, mask, .. } => {
                each_item(children, f)?;
                if let Some(mask) = mask {
                    each_item(std::slice::from_mut(mask.as_mut()), f)?;
                }
            }
            ItemKind::Fly { inner, .. } | ItemKind::Anchored { inner, .. } => each_item(std::slice::from_mut(inner.as_mut()), f)?,
            ItemKind::Scene3dDoc { layers, .. } => {
                for (_, items) in layers {
                    each_item(items, f)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

impl MotionDraw {
    /// Record a frame that a worker evaluated, with the placement of
    /// [`Self::draw_fit`]. No script runs, and no file is read.
    pub fn draw_evaluated_fit(&mut self, cx: &mut Cx2d, frame: &mut EvaluatedFrame, pixels: (u32, u32), fit: Fit) -> Drawn {
        self.evaluated = Some(std::mem::take(&mut frame.scenes));
        let drawn = self.draw_fit(cx, &frame.frame, pixels, fit);
        frame.scenes = self.evaluated.take().unwrap_or_default();
        drawn
    }
}

/// What draws one scene, kept while its layer shows.
struct Stage {
    layer: SceneFrameLayer,
    container: RenderTarget,
    /// Every pass motion3d recorded for it.
    owned: HashSet<DrawPassId>,
    /// Its box in the document, and that box's size.
    placed: (Affine, [f64; 2]),
    /// Recordings in a row without it.
    idle: u32,
}

#[derive(Default)]
pub(crate) struct Stages {
    stages: HashMap<String, std::cell::RefCell<Stage>>,
    /// Containers of scenes that went, for the next one: their passes stay in the pass tree.
    spare: Vec<RenderTarget>,
}

impl Stages {
    pub fn begin_frame(&mut self, cx: &mut Cx) {
        self.stages.values_mut().for_each(|stage| stage.get_mut().idle += 1);
        self.release(cx, |stage| stage.idle > SCENE_IDLE_FRAMES);
    }

    pub fn release_all(&mut self, cx: &mut Cx) {
        self.release(cx, |_| true);
    }

    fn release(&mut self, cx: &mut Cx, goes: impl Fn(&Stage) -> bool) {
        let gone: Vec<String> = self.stages.iter().filter(|(_, stage)| goes(&stage.borrow())).map(|(path, _)| path.clone()).collect();
        for path in gone {
            let Some(stage) = self.stages.remove(&path) else { continue };
            let mut stage = stage.into_inner();
            stage.layer.renderer.release_targets(cx);
            stage.container.release(cx);
            self.spare.push(stage.container);
        }
    }

    pub fn errors(&self) -> Vec<String> {
        self.stages.iter().flat_map(|(path, stage)| {
            stage.borrow().layer.renderer.errors.iter().map(|e| format!("{path}: {e}")).collect::<Vec<_>>()
        }).collect()
    }

    pub fn environment_pending(&self) -> bool {
        self.stages.values().any(|stage| {
            let stage = stage.borrow();
            stage.idle == 0 && stage.layer.renderer.environment_pending()
        })
    }

    pub fn painted(&self, cx: &Cx) -> bool {
        self.stages.values().all(|stage| {
            let stage = stage.borrow();
            stage.idle != 0 || stage.layer.renderer.painted(cx)
        })
    }

    /// An environment that is prepared elsewhere lands in a draw.
    pub fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        if matches!(event, Event::Signal) && self.environment_pending() {
            cx.redraw_all();
        }
    }

    pub fn reattach(&self, cx: &mut Cx2d) {
        for cell in self.stages.values() {
            let mut stage = cell.borrow_mut();
            let stage = &mut *stage;
            if stage.idle != 0 { continue; }
            stage.layer.renderer.reattach(cx);
            stage.owned.extend(stage.layer.renderer.recorded_passes());
            adopt(cx, &stage.owned, stage.container.pass.draw_pass_id());
            cx.make_child_pass(&stage.container.pass);
        }
    }

    pub fn anchor(&self, path: &str, node: &str) -> Option<([f64; 2], bool)> {
        let stage = self.stages.get(path)?.borrow();
        let anchor = stage.layer.anchors().iter().find(|anchor| anchor.name == node)?;
        let (place, size) = &stage.placed;
        Some((place.apply([anchor.screen[0] as f64 * size[0], anchor.screen[1] as f64 * size[1]]), anchor.in_front))
    }
}

/// Record the scene of `item`, as the worker evaluated it, into its container; that one's texture.
pub(crate) fn render(md: &mut MotionDraw, cx: &mut Cx2d, item: &Item, scale: f64) -> Option<Texture> {
    let ItemKind::Scene3dDoc { size, layers, .. } = &item.kind else { return None };
    let EvaluatedScene { frame, time } = md.evaluated.as_ref()?.get(&item.path)?;
    let (frame, time) = (frame.clone(), *time);
    let px = ((size[0] * scale).ceil().max(1.0) as u32, (size[1] * scale).ceil().max(1.0) as u32);
    let pictures = layer_pictures(md, cx, &item.path, layers, *size, px, |_, _| false);
    let hdr = md.hdr;
    let mut stage = match md.stages.stages.remove(&item.path) {
        Some(stage) => stage.into_inner(),
        None => Stage {
            layer: SceneFrameLayer::default(), container: md.stages.spare.pop().unwrap_or_else(|| RenderTarget::new(cx, "motion_scene3d")),
            owned: HashSet::new(), placed: (Affine::IDENTITY, *size), idle: 0,
        },
    };
    (stage.placed, stage.idle) = ((item.transform(*size), *size), 0);
    stage.container.ensure(cx, px, target_format(hdr));
    stage.container.begin(cx, vec4(0.0, 0.0, 0.0, 0.0));
    let before = parents(cx);
    for (name, texture) in pictures {
        stage.layer.renderer.set_texture(&name, texture);
        stage.layer.renderer.set_texture_frame(&name, px, None);
    }
    let texture = stage.layer.draw(cx, frame, &time, (px.0 as usize, px.1 as usize), hdr);
    for id in cx.passes.id_iter().collect::<Vec<_>>() {
        if before.get(&id) != Some(&parent_key(&cx.passes[id].parent)) {
            stage.owned.insert(id);
        }
    }
    stage.owned.extend(stage.layer.renderer.recorded_passes());
    let container = stage.container.pass.draw_pass_id();
    adopt(cx, &stage.owned, container);
    // The pictures on its surfaces are painted before every pass that samples them.
    let deepest = if layers.is_empty() { None } else { deepest_pass(cx, stage.layer.renderer.recorded_passes(), container) };
    if let Some(texture) = &texture {
        md.draws.quad.quad(cx, texture, None, &Affine::IDENTITY, [px.0 as f64, px.1 as f64], [0.0, 0.0, 1.0, 1.0], 1.0);
    }
    stage.container.end(cx);
    let out = stage.container.texture.clone();
    md.stages.stages.insert(item.path.clone(), std::cell::RefCell::new(stage));
    md.note_kind(&format!("scene3d {}", item.path));
    md.spans.push((deepest.unwrap_or(container), container));
    md.passes.push(container);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const HEAD: &str = "use mod.motion.*; use mod.scene; use mod.post\n";

    fn film(layers: &str) -> String {
        format!("{HEAD}Motion{{ size: vec2(64, 36) duration: 4.0 layers: [{layers}]}}\n")
    }

    fn scene(span: &str, children: &str) -> String {
        film(&format!("Scene3D{{ span: {span} camera: Camera{{}} lights: [scene.AmbientLight{{}}] children: [{children}] }}"))
    }

    fn load(source: &str) -> Result<EvaluatedDoc, String> {
        EvaluatedDoc::load(source, &EvaluationStop::default()).map_err(|all| all.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"))
    }

    #[test]
    fn a_frame_is_data_and_moves_between_threads() {
        fn is_send<T: Send + 'static>() {}
        is_send::<EvaluatedDoc>();
        is_send::<EvaluatedFrame>();
        let mut doc = load(&scene("[1.0, 2.0]", "scene.Mesh{geometry: scene.BoxGeometry{} position: fn(t) { vec3(t, 0, 0) }}")).unwrap();
        let (a, b) = std::thread::spawn(move || (doc.eval(0.5).unwrap(), doc.eval(1.5).unwrap())).join().unwrap();
        assert!(a.scenes.is_empty() && b.scenes.len() == 1);
        let shown = b.scenes.values().next().unwrap();
        assert!((shown.time.t - 0.5).abs() < 1e-6 && shown.frame.meshes.len() == 1);
        // Nothing of the document's VM goes along.
        let kinds: Vec<_> = b.frame.walk().into_iter().filter_map(|(_, item)| if let ItemKind::Scene3dDoc { scene, .. } = &item.kind { Some(matches!(scene, SceneSource::Template { .. })) } else { None }).collect();
        assert_eq!(kinds, [true]);
    }

    /// A scene that shows for a moment only, and none of the usual looks falls into it.
    #[test]
    fn a_scene_is_refused_its_files_whenever_it_shows() {
        let dir = std::env::temp_dir().join(format!("motion_evaluated_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bait = dir.join("bait.glb");
        std::fs::write(&bait, b"glTF").unwrap();
        // `/dev/zero` has no end: whoever opens it never comes back.
        for path in ["/etc/passwd", "/dev/zero", bait.to_str().unwrap()] {
            for span in ["[0.5, 1.0]", "[1.37, 0.01]", "[99.0, 1.0]"] {
                for child in [format!("scene.Model{{src: \"{path}\"}}"), format!("scene.Mesh{{geometry: scene.SvgGeometry{{src: \"{path}\"}}}}")] {
                    let source = scene(span, &child);
                    let why = load(&source).err().unwrap_or_else(|| panic!("{source}"));
                    assert!(why.contains(NO_FILES), "{source}: {why}");
                }
            }
        }
        std::fs::remove_file(&bait).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn nothing_brings_code_or_media_to_the_drawing_side() {
        let own_pass = "post.Pass{at: @hdr reads: [@color] pixel: fn() -> vec4 { return self.color.sample(self.uv()) }}";
        for (layers, why) in [
            ("Widget{span: [2.1, 0.1] size: vec2(10, 10) ui: fn() { View{} }}".to_string(), "widget"),
            ("Shader{span: [2.1, 0.1] pixel: fn() { return vec4(1.0, 0.0, 0.0, 1.0) }}".into(), "shader"),
            (format!("Group{{span: [2.1, 0.1] post: [{own_pass}] layers: [Rect{{size: vec2(4, 4) fill: #fff}}]}}"), "shader"),
            ("Scene3D{span: [2.1, 0.1] camera: Camera{} lights: [scene.AmbientLight{}] children: [scene.Mesh{geometry: scene.BoxGeometry{} material: scene.ShaderMaterial{surface: fn(p: vec3, n: vec3, uv: vec2, t: float) -> vec4 { return vec4(1.0, 0.0, 0.0, 1.0) }}}]}".into(), "shader"),
        ] {
            let source = film(&layers);
            let told = load(&source).err().unwrap_or_else(|| panic!("{source}"));
            assert!(told.contains(why), "{source}: {told}");
        }
        // The kits' own passes are none of the document's code.
        let kit = film("Scene3D{camera: Camera{} lights: [scene.AmbientLight{}] children: [scene.Mesh{geometry: scene.BoxGeometry{}}] post: [post.Bloom{strength: 0.5} post.Vignette{amount: 0.3}]}");
        let mut doc = load(&kit).unwrap_or_else(|why| panic!("{why}"));
        let shown = doc.eval(1.0).unwrap();
        assert!(shown.scenes.len() == 1 && shown.scenes.values().all(|scene| scene.frame.post.bloom.is_some() && scene.frame.post.vignette.is_some()));
    }

    /// The drawing side waits for none of it, and can end it.
    #[test]
    fn a_script_without_end_is_stopped_from_outside() {
        let busy = "{ let mut x = 0 for i in 0..1000000000 { x = x + i } x }";
        let rects = (0..40).map(|_| format!("Rect{{size: vec2(4, 4) fill: #fff x: fn(t) {{ if t > 0.5 {busy} else {{ 0.0 }} }}}}")).collect::<Vec<_>>().join("\n");
        for source in [film(&rects), scene("[0.0, 4.0]", &(0..40).map(|_| format!("scene.Mesh{{geometry: scene.BoxGeometry{{}} position: fn(t) {{ if t > 0.5 {{ let x = {busy} vec3(x, 0, 0) }} else {{ vec3(0, 0, 0) }} }}}}")).collect::<Vec<_>>().join("\n"))] {
            let stop = EvaluationStop::default();
            let mut doc = EvaluatedDoc::load(&source, &stop).unwrap_or_else(|all| panic!("{all:?}"));
            let (told, tells) = std::sync::mpsc::channel();
            let worker = std::thread::spawn(move || {
                told.send(()).unwrap();
                let first = doc.eval(1.0).err();
                (first, doc.eval(0.0).err())
            });
            tells.recv().unwrap();
            let began = Instant::now();
            stop.stop();
            assert!(began.elapsed() < Duration::from_millis(50), "stopping does not wait");
            assert_eq!(worker.join().unwrap(), (Some(STOPPED.to_string()), Some(STOPPED.to_string())), "and it stays stopped");
            assert!(EvaluatedDoc::load(&source, &stop).is_err());
        }
    }
}
