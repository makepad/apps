//! THE DEPTH-MAP ENGINE (`engine: "depthcloud"`, kits/depthcloud.splash):
//! the deck's picture through the depth model, drawn as a cloud of points.
//!
//! The family is a kit like the others: its draw shader, its dials and its
//! camera (the frame kernel swings it round the cloud) are Splash. What a
//! kit cannot do is look at its own input, so the view keeps a
//! [`DepthHost`] beside a depthcloud document, as it keeps a kinetic host
//! beside a kinetic one. Each frame the host
//!
//! 1. before the scene pass ([`DepthHost::grab`]): every EVERY frames draws
//!    input 0 into a small BGRA target (the depth model's size, the
//!    picture's aspect) and asks for it back by ticket, so it shares the
//!    platform's readback with every other reader; a picture that came back
//!    goes to the host's depth worker ([`DepthWorker`], named once with
//!    [`set_depth_worker`]; Stage's is the depth-cloud crate's pipeline),
//!    which runs the model, normalizes the map and smooths its range on its
//!    own thread; the newest map the worker finished is taken;
//! 2. in the regen ([`DepthHost::regen`]): after the kit's frame kernel,
//!    whose `ext` output carries the host's levers (density, range
//!    smoothing, EVERY, STYLE), builds the grid when the density, the
//!    style or the picture's aspect moved, and only then ([`point_grid`],
//!    [`points`], [`lines`]);
//! 3. in the scene draw ([`DepthHost::bind`]): uploads the newest map into
//!    the one-channel `depth_tex` (one small upload a map, about 240 KB at
//!    308 x 196) and binds it on the kit's draw, whose vertex shader reads
//!    each point's depth there.
//!
//! THE MESH is static, per quad (the CubeVertex layout): pos = the point's
//! place on the picture plane, `((u - 0.5) * aspect, 0.5 - v, 0)`; id = the
//! point's index; normal = (u, v, 0); aux = 0; uv = the sprite's corner
//! (0..1, y up); r0 = a random 0..1; r1 = the point spacing on the plane in
//! picture heights. The depth (0 on the plane, the nearest .. 1 the
//! farthest) is `depth_tex` at (u, v), read in the vertex stage; the kit's
//! vertex shader pushes the point back by depth x DEPTH along the front
//! camera's ray, so DEPTH moves without a rebuild and the front view is the
//! picture. In the line styles ([`Style`]) a quad is a ribbon between two
//! neighbouring points of the same grid ([`lines`]): each end's vertices
//! carry that end's pos and (u, v), normal.z and aux the other end's (u, v),
//! uv = (along 0..1, side 0..1); the vertex shader stands both ends on the
//! map and lays the ribbon across the line as it falls on the screen.
//!
//! The depth model is the file `VJ_DEPTH_MODEL` names, else
//! [`MODEL_IN_FOLDER`] in the host's model folder ([`set_model_root`]; Stage:
//! its AI weights folder): Depth-Anything-V2, one map a picture, or
//! Video-Depth-Anything (told apart by its weights), whose maps follow the
//! pictures before them and do not flicker.
//!
//! This crate names no depth crate: the worker is the host's, so a host
//! that plays effects without a model links none. Without a worker (no
//! model built in), without a model file ([`model_path`]), with nothing on
//! input 0, or before the first map, `depth_tex` is one texel of depth 0:
//! the cloud is the flat picture and the status says why (for a missing
//! file, where the host offers the model: [`set_model_offer`]; the host
//! looks for the file again, so a model installed meanwhile is taken up).
//! A model that will not load (no CUDA, a wrong file) leaves Stage's worker
//! on the depth crate's rough guess (lower in the frame is nearer), and the
//! status says that too.

use super::engine_kit::KitEngine;
use makepad_geom3d::fx_mesh::{FxMesh, FxRng};
use makepad_widgets::*;

/// The kit's engine name: a document on it gets a host in its view.
pub const ENGINE: &str = "depthcloud";

/// Where a host's model folder keeps the depth model ([`set_model_root`]),
/// beside the folder's other `depth/` weights.
pub const MODEL_IN_FOLDER: &str = "depth/depth_anything_v2_vits.pth";

/// The host's model folder (Stage: its AI weights folder, where its
/// installer puts every model's weights), set once at startup; without it
/// only `VJ_DEPTH_MODEL` names a model.
static MODEL_ROOT: std::sync::OnceLock<fn() -> std::path::PathBuf> = std::sync::OnceLock::new();

/// Name the host's model folder (see [`MODEL_ROOT`]). The first call wins.
pub fn set_model_root(root: fn() -> std::path::PathBuf) {
    let _ = MODEL_ROOT.set(root);
}

/// Where the host offers the depth model when it is missing (Stage: its
/// Resources, which download it), set once at startup; the status of a
/// cloud without its model says so. Without it the status names the path.
static MODEL_OFFER: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Name where the host offers the depth model (see [`MODEL_OFFER`]). The
/// first call wins.
pub fn set_model_offer(words: &'static str) {
    let _ = MODEL_OFFER.set(words);
}

/// The depth model a new host loads: the file `VJ_DEPTH_MODEL` names, else
/// [`MODEL_IN_FOLDER`] in the host's model folder, else none.
pub fn model_path() -> Option<String> {
    pick_model(std::env::var("VJ_DEPTH_MODEL").ok(), MODEL_ROOT.get().map(|root| root()))
}

/// [`MODEL_IN_FOLDER`] in the model folder `root`: where a host that
/// installs the model puts it.
pub fn model_in_folder(root: std::path::PathBuf) -> std::path::PathBuf {
    MODEL_IN_FOLDER.split('/').fold(root, |path, part| path.join(part))
}

/// [`model_path`] from its two sources: the variable when it names a file,
/// else the model folder's.
fn pick_model(env: Option<String>, root: Option<std::path::PathBuf>) -> Option<String> {
    env.filter(|path| !path.trim().is_empty())
        .or_else(|| root.map(|root| model_in_folder(root).to_string_lossy().into_owned()))
}

/// While its model file is missing, a host looks for it again this often
/// (one stat), so a model installed while the cloud runs is taken up
/// without loading the effect again.
const MODEL_PROBE_SECS: f64 = 1.0;

/// A picture for the depth worker: packed RGB rows (3 bytes a pixel), the
/// top row first, about [`DEPTH_RES`] on its long side.
pub struct DepthPicture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    /// The host's clock, in seconds.
    pub time: f64,
}

/// A map the worker finished: disparity per sample (the nearer, the
/// higher; any scale), row-major, the top row first, and what it cost.
pub struct DisparityMap {
    pub width: usize,
    pub height: usize,
    pub values: Vec<f32>,
    /// The model's time on it, in milliseconds.
    pub cost_ms: f32,
}

/// THE DEPTH WORKER a host provides: the depth model on a thread of its
/// own. Stage's (its `localai` feature) is the depth-cloud crate's
/// pipeline; a host that names none shows the flat picture.
pub trait DepthWorker {
    /// Hand it a picture; a worker still busy with the last one drops it.
    fn send(&mut self, picture: DepthPicture);
    /// The weight of the previous maps' range (0..1), from now on.
    fn set_range_smoothing(&mut self, smoothing: f32);
    /// Its newest words since the last call (`depth: <model> ...` once the
    /// model loaded, "... rough guess ..." when it fell back).
    fn take_status(&mut self) -> Option<String>;
    /// The newest map it finished since the last call.
    fn take_map(&mut self) -> Option<DisparityMap>;
    /// It stopped (its last words say why).
    fn failed(&self) -> bool;
}

/// How a host starts its depth worker: on the model file at `model`, on
/// `cx`'s task pool, at `depth_res` samples on the long side; `Err` says
/// why it cannot.
pub type StartDepthWorker = fn(cx: &mut Cx, model: &str, depth_res: usize) -> Result<Box<dyn DepthWorker>, String>;

/// The host's depth worker ([`set_depth_worker`]).
static WORKER: std::sync::OnceLock<StartDepthWorker> = std::sync::OnceLock::new();

/// Name the host's depth worker, once at startup (the first call wins);
/// every depth host made after starts it on its model.
pub fn set_depth_worker(start: StartDepthWorker) {
    let _ = WORKER.set(start);
}

/// Long side, in samples, of the depth model's picture (the depth crate's
/// default `depth_res`), of the grab, and of the point grid at density 1.
pub const DEPTH_RES: usize = 308;

/// A grab still unanswered after this long is given up (its pass was
/// never painted) and the next one asked for.
const GRAB_PATIENCE: f64 = 2.0;

/// A depth map the points stand on: row-major, the top row first, 0 = on
/// the picture plane (the nearest) .. 1 = the farthest.
#[derive(Clone, Debug, PartialEq)]
pub struct Depth {
    pub width: usize,
    pub height: usize,
    pub values: Vec<f32>,
}

impl Depth {
    /// From the depth crate's normalized disparity (1 = near, 0 = far, below
    /// 0 = no depth, which stands at the back).
    pub fn from_disparity(width: usize, height: usize, disparity: &[f32]) -> Depth {
        let values = disparity.iter().take(width * height).map(|d| if *d < 0.0 || !d.is_finite() { 1.0 } else { 1.0 - d.min(1.0) }).collect();
        Depth { width, height, values }
    }
}

/// `long` samples along the long side of a picture of `aspect`, both sides
/// even (and at least 2).
pub fn grid_of(long: usize, aspect: f32) -> (usize, usize) {
    let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 16.0 / 9.0 };
    let short = |s: f32| (((long as f32 * s) / 2.0).round() as usize * 2).max(2);
    if aspect >= 1.0 {
        (long, short(1.0 / aspect))
    } else {
        (short(aspect), long)
    }
}

/// The point grid, (columns, rows), over a picture of `aspect` at `density`
/// (a fraction of the depth model's samples, 1/4..1): THE one formula, for
/// the mesh and for the host's note of what the mesh holds.
pub fn point_grid(aspect: f32, density: f32) -> (usize, usize) {
    let (w, h) = grid_of(DEPTH_RES, aspect);
    let step = 1.0 / density.clamp(0.25, 1.0).sqrt();
    (((w as f32 / step).floor() as usize).max(1), ((h as f32 / step).floor() as usize).max(1))
}

/// The static mesh of a `cols x rows` grid over a picture of `aspect`: one
/// quad a point (see the module docs).
pub fn points(mesh: &mut FxMesh, cols: usize, rows: usize, aspect: f32) {
    mesh.clear();
    let cell = 1.0 / rows.max(1) as f32;
    let mut rng = FxRng::new(0x5eed_d0e7);
    mesh.verts.reserve(cols * rows * 4 * makepad_geom3d::fx_mesh::VERT_FLOATS);
    mesh.idx.reserve(cols * rows * 6);
    for r in 0..rows {
        for c in 0..cols {
            let (u, v) = ((c as f32 + 0.5) / cols as f32, (r as f32 + 0.5) / rows as f32);
            let id = (r * cols + c) as f32;
            let pos = vec3f((u - 0.5) * aspect, 0.5 - v, 0.0);
            let normal = vec3f(u, v, 0.0);
            let rnd = rng.next_f32();
            let first = mesh.push_vert(pos, id, normal, 0.0, vec2f(0.0, 0.0), rnd, cell);
            mesh.push_vert(pos, id, normal, 0.0, vec2f(1.0, 0.0), rnd, cell);
            mesh.push_vert(pos, id, normal, 0.0, vec2f(1.0, 1.0), rnd, cell);
            mesh.push_vert(pos, id, normal, 0.0, vec2f(0.0, 1.0), rnd, cell);
            mesh.push_quad(first, first + 1, first + 2, first + 3);
        }
    }
}

/// How the grid is drawn (STYLE, the kit's `ext.w`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// One sprite a point.
    #[default]
    Points,
    /// Each row's points joined into a line (scanlines).
    Rows,
    /// Each column's points joined into a line.
    Columns,
    /// Both: a wireframe grid.
    Grid,
}

impl Style {
    /// From the kit's lever (0 points, 1 rows, 2 columns, 3 grid).
    pub fn from_lever(v: f32) -> Style {
        match v.round() as i32 {
            1 => Style::Rows,
            2 => Style::Columns,
            3 => Style::Grid,
            _ => Style::Points,
        }
    }
}

/// The static mesh of the lines joining a `cols x rows` grid's neighbours
/// over a picture of `aspect`: one quad a segment, the rows' segments
/// first, then the columns' (see the module docs).
pub fn lines(mesh: &mut FxMesh, cols: usize, rows: usize, aspect: f32, along_rows: bool, along_cols: bool) {
    mesh.clear();
    let cell = 1.0 / rows.max(1) as f32;
    let mut rng = FxRng::new(0x5eed_d0e7);
    let segments = along_rows as usize * cols.saturating_sub(1) * rows + along_cols as usize * cols * rows.saturating_sub(1);
    mesh.verts.reserve(segments * 4 * makepad_geom3d::fx_mesh::VERT_FLOATS);
    mesh.idx.reserve(segments * 6);
    let at = |c: usize, r: usize| ((c as f32 + 0.5) / cols as f32, (r as f32 + 0.5) / rows as f32);
    let mut segment = |mesh: &mut FxMesh, (c0, r0): (usize, usize), (c1, r1): (usize, usize)| {
        let (a, b) = (at(c0, r0), at(c1, r1));
        let id = (r0 * cols + c0) as f32;
        let rnd = rng.next_f32();
        // One end's vertex: its own place and (u, v), the other end's (u, v).
        let end = |mesh: &mut FxMesh, own: (f32, f32), other: (f32, f32), along: f32, side: f32| {
            let pos = vec3f((own.0 - 0.5) * aspect, 0.5 - own.1, 0.0);
            mesh.push_vert(pos, id, vec3f(own.0, own.1, other.0), other.1, vec2f(along, side), rnd, cell)
        };
        let first = end(mesh, a, b, 0.0, 0.0);
        end(mesh, b, a, 1.0, 0.0);
        end(mesh, b, a, 1.0, 1.0);
        end(mesh, a, b, 0.0, 1.0);
        mesh.push_quad(first, first + 1, first + 2, first + 3);
    };
    if along_rows {
        for r in 0..rows {
            for c in 0..cols.saturating_sub(1) {
                segment(mesh, (c, r), (c + 1, r));
            }
        }
    }
    if along_cols {
        for r in 0..rows.saturating_sub(1) {
            for c in 0..cols {
                segment(mesh, (c, r), (c, r + 1));
            }
        }
    }
}

/// The cost of a map as the status shows it: the first map (the model's
/// cold load, about half a second) is not counted, the rest are averaged
/// (0.9 old, 0.1 new) and shown to 5 ms, so the figure does not churn.
#[derive(Clone, Copy, Debug, Default)]
pub struct MapCost {
    maps: u64,
    ms: f32,
}

impl MapCost {
    pub fn add(&mut self, ms: f32) {
        self.maps += 1;
        match self.maps {
            1 => {}
            2 => self.ms = ms,
            _ => self.ms = self.ms * 0.9 + ms * 0.1,
        }
    }

    /// The figure to show, `None` before the second map.
    pub fn shown(&self) -> Option<u32> {
        (self.maps >= 2).then(|| ((self.ms / 5.0).round().max(1.0) * 5.0) as u32)
    }
}

/// The host's levers, from the kit's frame kernel (`ext`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Levers {
    density: f32,
    smoothing: f32,
    every: u32,
    style: Style,
}

impl Levers {
    fn from_ext(ext: Vec4f) -> Levers {
        // Before the frame kernel's first run everything reads 0.
        if ext.x <= 0.0 {
            return Levers { density: 0.7, smoothing: 0.8, every: 2, style: Style::Points };
        }
        Levers {
            density: ext.x.clamp(0.25, 1.0),
            smoothing: ext.y.clamp(0.0, 0.99),
            every: (ext.z.round() as u32).clamp(1, 60),
            style: Style::from_lever(ext.w),
        }
    }
}

/// The depth cloud's side of a view (module docs).
pub struct DepthHost {
    /// A map not yet in `depth_tex`.
    pending: Option<Depth>,
    /// `depth_tex` and its size (1 x 1, depth 0, before any map).
    texture: Option<(Texture, (usize, usize))>,
    /// The picture's width over its height, from input 0.
    aspect: f32,
    /// What the mesh holds: (columns, rows, aspect bits, style).
    built: Option<(usize, usize, u32, Style)>,
    points: usize,
    levers: Levers,
    /// Why the cloud is what it is, for the status line.
    note: String,
    /// The points and words last handed out ([`Self::take_status`]).
    shown: Option<(usize, String)>,
    live: Option<live::Live>,
    /// A model file that is not there yet, its worker, and when to look
    /// for it again ([`MODEL_PROBE_SECS`]).
    absent: Option<(String, StartDepthWorker, f64)>,
}

impl DepthHost {
    /// A host whose depth model is the file at `model` (`None`: no model),
    /// run by `worker` (`None`: no model built in); without either, the
    /// flat picture.
    pub fn new(model: Option<String>, worker: Option<StartDepthWorker>) -> DepthHost {
        DepthHost::with_offer(model, worker, None)
    }

    /// [`Self::new`], with where the host offers a missing model
    /// ([`set_model_offer`]): a model file that is not there is "not
    /// installed", and the status says where to get it. The host looks for
    /// the file again while it is missing.
    pub fn with_offer(model: Option<String>, worker: Option<StartDepthWorker>, offer: Option<&str>) -> DepthHost {
        let mut absent = None;
        let (live, note) = match (worker, model) {
            (None, _) => (None, "depth model not built in: the flat picture".to_string()),
            (Some(start), Some(model)) if std::path::Path::new(&model).is_file() => (Some(live::Live::new(model, start)), "waiting for a picture on input 0: the flat picture".to_string()),
            (Some(start), Some(model)) => {
                let note = match offer {
                    Some(offer) => format!("the depth model is not installed: the flat picture; {offer}"),
                    None => format!("no depth model at {model}: the flat picture"),
                };
                absent = Some((model, start, 0.0));
                (None, note)
            }
            (Some(_), None) => (None, "no depth model named (VJ_DEPTH_MODEL): the flat picture".to_string()),
        };
        DepthHost {
            pending: None,
            texture: None,
            aspect: 16.0 / 9.0,
            built: None,
            points: 0,
            levers: Levers::from_ext(vec4(0.0, 0.0, 0.0, 0.0)),
            note,
            shown: None,
            live,
            absent,
        }
    }

    /// A host on the model [`model_path`] names (`VJ_DEPTH_MODEL`, else the
    /// host's model folder's), run by the host's worker
    /// ([`set_depth_worker`]), offering a missing model where the host does
    /// ([`set_model_offer`]).
    pub fn from_env() -> DepthHost {
        DepthHost::with_offer(model_path(), WORKER.get().copied(), MODEL_OFFER.get().copied())
    }

    /// Why the cloud is what it is (the status without the points).
    pub fn note(&self) -> &str {
        &self.note
    }

    /// A missing model that is there now (installed while the cloud runs):
    /// the worker starts on it with the next picture. Looked for at most
    /// once every [`MODEL_PROBE_SECS`] of `now`.
    fn probe_model(&mut self, now: f64) {
        let Some((model, start, next)) = self.absent.as_mut() else { return };
        if now < *next {
            return;
        }
        *next = now + MODEL_PROBE_SECS;
        if std::path::Path::new(model.as_str()).is_file() {
            self.live = Some(live::Live::new(model.clone(), *start));
            self.note = "waiting for a picture on input 0: the flat picture".to_string();
            self.absent = None;
        }
    }

    /// Before the scene pass: the picture's aspect, and (with the depth
    /// model) the grab, the readback and the worker's newest map. `input0`
    /// is the host's picture (never the stand-in pattern).
    pub fn grab(&mut self, cx: &mut Cx2d, input0: Option<&Texture>) {
        if let Some(size) = input0.and_then(|t| picture_size(cx, t)) {
            let aspect = size.0 as f32 / size.1 as f32;
            if (aspect - self.aspect).abs() > 1.0e-3 {
                self.aspect = aspect;
            }
        }
        self.probe_model(Cx::monotonic_now());
        if let Some(live) = self.live.as_mut() {
            if let Some(depth) = live.frame(cx, input0, self.aspect, self.levers.every, self.levers.smoothing) {
                self.pending = Some(depth);
            }
            if let Some(note) = live.note(input0.is_some(), self.levers.every) {
                self.note = note;
            }
        }
    }

    /// After the kit's regen: hand the kit the picture's aspect, read the
    /// levers its frame kernel wrote, and build the grid when the density,
    /// the style or the aspect moved (a new map does not touch it). `true`
    /// when `mesh` was refilled.
    pub fn regen(&mut self, kit: &mut KitEngine, mesh: &mut FxMesh) -> bool {
        self.levers = Levers::from_ext(kit.out.ext);
        kit.set_param("aspect", self.aspect);
        let (cols, rows) = point_grid(self.aspect, self.levers.density);
        let style = self.levers.style;
        let want = (cols, rows, self.aspect.to_bits(), style);
        if self.built == Some(want) {
            return false;
        }
        match style {
            Style::Points => points(mesh, cols, rows, self.aspect),
            Style::Rows => lines(mesh, cols, rows, self.aspect, true, false),
            Style::Columns => lines(mesh, cols, rows, self.aspect, false, true),
            Style::Grid => lines(mesh, cols, rows, self.aspect, true, true),
        }
        self.points = cols * rows;
        self.built = Some(want);
        true
    }

    /// In the scene draw: the newest map into `depth_tex` (when one came)
    /// and `depth_tex` bound by name on the kit's draw.
    pub fn bind(&mut self, cx: &mut Cx, draw: &mut DrawVars) {
        let texture = self.texture(cx).clone();
        let Some(shader) = draw.draw_shader_id else { return };
        let slot = cx.draw_shaders[shader.index].mapping.textures.iter().position(|t| t.id == live_id!(depth_tex));
        if let Some(slot) = slot {
            draw.set_texture(slot, &texture);
        }
    }

    /// `depth_tex` with the newest map in it: one upload of the map's
    /// values when one is pending, in place for a map of the size it holds
    /// (a new texture only when the size changes), one texel of depth 0
    /// before any map.
    pub fn texture(&mut self, cx: &mut Cx) -> &Texture {
        if let Some(depth) = self.pending.take() {
            let size = (depth.width, depth.height);
            match &self.texture {
                Some((texture, at)) if *at == size => {
                    // The whole area as a partial update: the backends
                    // update the texture in place (D3D11 makes a texture
                    // and its view anew for a full one).
                    let _ = texture.take_vec_f32(cx);
                    let whole = RectUsize::new(PointUsize::new(0, 0), SizeUsize::new(size.0, size.1));
                    texture.put_back_vec_f32(cx, depth.values, Some(whole));
                }
                _ => {
                    let format = TextureFormat::VecRf32 { width: size.0, height: size.1, data: Some(depth.values), updated: TextureUpdated::Full };
                    self.texture = Some((Texture::new_with_format(cx, format), size));
                }
            }
        }
        if self.texture.is_none() {
            let format = TextureFormat::VecRf32 { width: 1, height: 1, data: Some(vec![0.0]), updated: TextureUpdated::Full };
            self.texture = Some((Texture::new_with_format(cx, format), (1, 1)));
        }
        &self.texture.as_ref().expect("made above").0
    }

    /// The status words: how many points (once there are any), and why the
    /// cloud is what it is.
    pub fn status(&self) -> String {
        match self.points {
            0 => self.note.clone(),
            n => format!("{n} points — {}", self.note),
        }
    }

    /// The status words when they changed since the last call (compared
    /// without building them: the view asks every frame).
    pub fn take_status(&mut self) -> Option<String> {
        if self.shown.as_ref().is_some_and(|(points, note)| *points == self.points && *note == self.note) {
            return None;
        }
        self.shown = Some((self.points, self.note.clone()));
        Some(self.status())
    }

    /// A map for `depth_tex` from the next bind (what a map from the worker
    /// does; tests and tools hand one in directly).
    pub fn set_depth(&mut self, depth: Depth) {
        self.pending = Some(depth);
    }

    /// How many points the mesh holds.
    pub fn point_count(&self) -> usize {
        self.points
    }
}

/// The pixel size of a texture: what its allocation says, else what its
/// CPU data says.
fn picture_size(cx: &mut Cx, texture: &Texture) -> Option<(usize, usize)> {
    texture
        .allocated_size(cx)
        .or_else(|| texture.get_format(cx).vec_width_height())
        .filter(|(w, h)| *w > 1 && *h > 1)
}

mod live {
    use super::*;
    use super::super::shaders::DrawVjFxPresent;
    use std::sync::Mutex;

    /// Readbacks a host gave up on (dropped with one in flight, or a stale
    /// one cancelled): each holds a share of the platform's readback budget
    /// until it is taken, so the next host's frame takes them.
    static ORPHANS: Mutex<Vec<ReadbackTicket>> = Mutex::new(Vec::new());

    fn orphan(ticket: ReadbackTicket) {
        ORPHANS.lock().unwrap_or_else(|e| e.into_inner()).push(ticket);
    }

    /// Take the orphaned readbacks that finished (their results are
    /// dropped); the rest wait for a later frame.
    fn take_orphans(cx: &mut Cx) {
        let orphans = std::mem::take(&mut *ORPHANS.lock().unwrap_or_else(|e| e.into_inner()));
        if orphans.is_empty() {
            return;
        }
        let taken: Vec<ReadbackTicket> = cx.try_take_texture_readbacks_for(&orphans).into_iter().map(|r| r.ticket).collect();
        ORPHANS.lock().unwrap_or_else(|e| e.into_inner()).extend(orphans.into_iter().filter(|t| !taken.contains(t)));
    }

    /// Readback failures in a row before the status says so.
    const READ_FAILURES_SHOWN: u32 = 3;

    /// The small target input 0 is drawn into for the depth model.
    struct Grab {
        target: Texture,
        pass: DrawPass,
        draw_list: DrawList2d,
        draw: DrawVjFxPresent,
    }

    impl Grab {
        fn new(cx: &mut Cx) -> Grab {
            let target = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 { size: TextureSize::Auto, initial: true });
            let pass = DrawPass::new_with_name(cx, "vjfx-depth-grab");
            pass.set_color_texture(cx, &target, DrawPassClearColor::ClearWith(vec4(0.0, 0.0, 0.0, 1.0)));
            let draw_list = DrawList2d::new(cx);
            let draw = cx.with_vm(|vm| DrawVjFxPresent::script_new_with_default(vm));
            Grab { target, pass, draw_list, draw }
        }

        /// `input` drawn whole into `size` physical pixels, as a child of
        /// the pass being drawn (so it paints before that pass).
        fn encode(&mut self, cx: &mut Cx2d, input: &Texture, size: (usize, usize)) {
            self.pass.set_size(cx, dvec2(size.0 as f64, size.1 as f64));
            cx.make_child_pass(&self.pass);
            cx.begin_pass(&self.pass, Some(1.0));
            self.draw_list.begin_always(cx);
            let rect_size = cx.current_pass_size();
            cx.begin_root_turtle(rect_size, Layout::flow_overlay());
            self.draw.draw_vars.set_texture(0, input);
            self.draw.draw_abs(cx, Rect { pos: dvec2(0.0, 0.0), size: rect_size });
            cx.end_pass_sized_turtle();
            self.draw_list.end(cx);
            cx.end_pass(&self.pass);
        }
    }

    /// What the note was last built from: (refused, waiting for a picture,
    /// the worker failed, the worker's words revision, maps came, the shown
    /// ms, EVERY, readbacks failing).
    type NoteKey = (bool, bool, bool, u64, bool, u32, u32, bool);

    /// The picture's trip to the depth model.
    pub(super) struct Live {
        /// The host's worker, once a picture asked for it.
        worker: Option<Box<dyn DepthWorker>>,
        start: StartDepthWorker,
        model: String,
        /// Why the worker could not start (it is not tried again).
        refused: Option<String>,
        grab: Option<Grab>,
        /// The readback in flight and when it was asked for.
        ticket: Option<(ReadbackTicket, f64)>,
        readback_wait_logged: bool,
        /// Frames since the last grab.
        since: u32,
        /// The range smoothing the worker was last given.
        smoothing: Option<f32>,
        /// The worker's last word and how many times it spoke.
        said: Option<String>,
        said_rev: u64,
        /// The worker loaded Video-Depth-Anything (it said so).
        temporal: bool,
        /// Readbacks failed in a row, and the last failure.
        read_failures: u32,
        read_error: String,
        /// The maps that came and their cost.
        maps: u64,
        cost: MapCost,
        note_key: Option<NoteKey>,
    }

    impl Drop for Live {
        /// A readback still in flight is the next host's to take (the
        /// fields, the worker among them, drop after this).
        fn drop(&mut self) {
            if let Some((ticket, _)) = self.ticket.take() {
                orphan(ticket);
            }
        }
    }

    impl Live {
        pub(super) fn new(model: String, start: StartDepthWorker) -> Live {
            Live {
                worker: None,
                start,
                model,
                refused: None,
                grab: None,
                ticket: None,
                readback_wait_logged: false,
                since: u32::MAX,
                smoothing: None,
                said: None,
                said_rev: 0,
                temporal: false,
                read_failures: 0,
                read_error: String::new(),
                maps: 0,
                cost: MapCost::default(),
                note_key: None,
            }
        }

        /// The host's worker on the model (tried once).
        pub(super) fn start(&mut self, cx: &mut Cx) {
            match (self.start)(cx, &self.model, DEPTH_RES) {
                Ok(worker) => self.worker = Some(worker),
                Err(e) => self.refused = Some(e),
            }
        }

        fn read_failed(&mut self, error: ReadbackError) {
            self.read_failures = self.read_failures.saturating_add(1);
            self.read_error = error.to_string();
        }

        fn failed(&self) -> bool {
            self.worker.as_ref().is_some_and(|w| w.failed())
        }

        /// One frame: the readback that landed goes to the worker, a new
        /// grab every `every` frames (one in flight, none once the worker
        /// failed), the worker's newest map comes back.
        pub(super) fn frame(&mut self, cx: &mut Cx2d, input0: Option<&Texture>, aspect: f32, every: u32, smoothing: f32) -> Option<Depth> {
            if let Some((ticket, asked)) = self.ticket {
                if let Some(result) = cx.try_take_texture_readbacks_for(&[ticket]).into_iter().next() {
                    self.ticket = None;
                    match result.data {
                        Ok(rgba) => {
                            self.read_failures = 0;
                            self.send(&rgba, result.width, result.height);
                        }
                        Err(e) => self.read_failed(e),
                    }
                } else if Cx::monotonic_now() - asked > GRAB_PATIENCE {
                    // A cancelled ticket still yields its result, to be
                    // taken; one the platform no longer knows has none.
                    if cx.cancel_texture_readback(ticket) {
                        orphan(ticket);
                    }
                    self.ticket = None;
                }
            }
            take_orphans(cx);
            if self.readback_wait_logged {
                // The original grab stays intact while it waits for admission.
                self.ask_readback(cx);
                return self.collect(smoothing);
            }
            if let Some(input) = input0 {
                if self.worker.is_none() && self.refused.is_none() {
                    self.start(cx);
                }
                self.since = self.since.saturating_add(1);
                if self.worker.is_some() && !self.failed() && self.ticket.is_none() && self.since >= every.max(1) {
                    self.since = 0;
                    let size = grid_of(DEPTH_RES, aspect);
                    let grab = self.grab.get_or_insert_with(|| Grab::new(cx));
                    grab.encode(cx, input, size);
                    self.ask_readback(cx);
                }
            }
            self.collect(smoothing)
        }

        fn ask_readback(&mut self, cx: &mut Cx) {
            let Some(grab) = &self.grab else { return };
            match grab.target.read_back(cx, ReadbackRequest::default()) {
                Ok(ticket) => {
                    self.readback_wait_logged = false;
                    self.ticket = Some((ticket, Cx::monotonic_now()));
                }
                Err(ReadbackError::Backpressure) => {
                    if !self.readback_wait_logged {
                        log!("depth: context readback request limit reached; input picture waits");
                        self.readback_wait_logged = true;
                    }
                    cx.redraw_all();
                }
                Err(e) => {
                    self.readback_wait_logged = false;
                    self.read_failed(e);
                }
            }
        }

        /// The worker's side of a frame: the range smoothing when it moved,
        /// its words, and its newest map as depth.
        pub(super) fn collect(&mut self, smoothing: f32) -> Option<Depth> {
            let worker = self.worker.as_mut()?;
            if self.smoothing.is_none_or(|s| (s - smoothing).abs() > 1.0e-3) {
                self.smoothing = Some(smoothing);
                worker.set_range_smoothing(smoothing);
            }
            if let Some(words) = worker.take_status() {
                if self.said.as_deref() != Some(words.as_str()) {
                    // "depth: Video-Depth-Anything ..." once the model loaded.
                    if words.starts_with("depth: ") {
                        self.temporal = words.contains("Video-Depth-Anything");
                    }
                    self.said = Some(words);
                    self.said_rev += 1;
                }
            }
            let map = worker.take_map()?;
            self.maps += 1;
            self.cost.add(map.cost_ms);
            Some(Depth::from_disparity(map.width, map.height, &map.values))
        }

        /// RGBA rows (the readback) as packed RGB for the worker; a worker
        /// still busy with the last one skips this one.
        pub(super) fn send(&mut self, rgba: &[u8], width: usize, height: usize) {
            let Some(worker) = self.worker.as_mut() else { return };
            if width < 2 || height < 2 || rgba.len() < width * height * 4 {
                return;
            }
            let mut rgb = Vec::with_capacity(width * height * 3);
            for px in rgba[..width * height * 4].chunks_exact(4) {
                rgb.extend_from_slice(&px[..3]);
            }
            worker.send(DepthPicture { width, height, rgb, time: Cx::monotonic_now() });
        }

        /// Why the cloud is what it is: new words only when a map, the
        /// worker's words, a readback failure or EVERY changed what they
        /// say (the cost is shown smoothed, to 5 ms).
        pub(super) fn note(&mut self, has_picture: bool, every: u32) -> Option<String> {
            let ms = self.cost.shown().unwrap_or(0);
            let reading = self.read_failures >= READ_FAILURES_SHOWN;
            let key = (self.refused.is_some(), !has_picture && self.maps == 0, self.failed(), self.said_rev, self.maps > 0, ms, every, reading);
            if self.note_key == Some(key) {
                return None;
            }
            self.note_key = Some(key);
            let lacking = if self.maps == 0 { "the flat picture" } else { "the last map" };
            Some(if let Some(why) = &self.refused {
                format!("the depth model could not start ({why}): the flat picture")
            } else if reading {
                format!("the picture cannot be read back ({}): {lacking}", self.read_error)
            } else if !has_picture && self.maps == 0 {
                "waiting for a picture on input 0: the flat picture".to_string()
            } else {
                match &self.said {
                    Some(words) if self.failed() => format!("the depth model stopped ({words}): {lacking}"),
                    Some(words) if words.contains("rough guess") => format!("a rough guess, lower is nearer ({words})"),
                    _ if self.maps == 0 => "waiting for the depth model: the flat picture".to_string(),
                    _ => {
                        let nth = match every {
                            1 => "every frame".to_string(),
                            2 => "every 2nd frame".to_string(),
                            3 => "every 3rd frame".to_string(),
                            n => format!("every {n}th frame"),
                        };
                        let model = if self.temporal { "temporal depth model" } else { "depth model" };
                        match self.cost.shown() {
                            Some(ms) => format!("{model}, about {ms} ms a map, {nth}"),
                            None => format!("{model}, {nth}"),
                        }
                    }
                }
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::doc;

    /// A synthetic map: a near square (depth 0) in a far field (depth 1).
    fn square(width: usize, height: usize) -> Depth {
        let mut values = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let (u, v) = ((x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32);
                values.push(if (u - 0.5).abs() < 0.25 && (v - 0.5).abs() < 0.25 { 0.0 } else { 1.0 });
            }
        }
        Depth { width, height, values }
    }

    /// THE GRID: one formula for its size (the depth model's samples at
    /// density 1, a quarter of them at 1/4), one quad a point on the
    /// picture plane at its (u, v), the depth left to `depth_tex`.
    #[test]
    fn the_point_grid_is_one_formula_and_one_quad_a_point() {
        assert_eq!(point_grid(16.0 / 9.0, 1.0), (308, 174));
        assert_eq!(point_grid(16.0 / 9.0, 0.25), (154, 87));
        assert_eq!(point_grid(0.5, 1.0), (154, 308));
        let mut mesh = FxMesh::default();
        points(&mut mesh, 40, 20, 2.0);
        assert_eq!((mesh.vertex_count(), mesh.triangle_count()), (800 * 4, 800 * 2));
        let f = makepad_geom3d::fx_mesh::VERT_FLOATS;
        let vertex = |i: usize| &mesh.verts[i * f..(i + 1) * f];
        // Point 0, the top left, on the plane at the frame's corner.
        let v0 = vertex(0);
        assert_eq!(v0[3], 0.0, "id");
        assert!((v0[0] - (0.0125 - 0.5) * 2.0).abs() < 1e-5 && (v0[1] - (0.5 - 0.025)).abs() < 1e-5 && v0[2] == 0.0, "{v0:?}");
        assert!((v0[4] - 0.0125).abs() < 1e-6 && (v0[5] - 0.025).abs() < 1e-6, "normal.xy = (u, v)");
        assert!((v0[11] - 0.05).abs() < 1e-6, "the spacing: a twentieth of the picture's height");
        let mid = 10 * 40 + 20;
        assert_eq!(&vertex(mid * 4)[8..10], &[0.0, 0.0]);
        assert_eq!(&vertex(mid * 4 + 2)[8..10], &[1.0, 1.0]);
        assert!(mesh.verts.chunks(f).all(|v| v[6] == 0.0 && v[7] == 0.0), "no depth in the mesh");
    }

    /// THE COST FIGURE: the first map (the model's cold load) is not in it;
    /// the second seeds it, later ones move it a tenth of the way, and it is
    /// shown to 5 ms.
    #[test]
    fn the_cost_figure_skips_the_cold_load() {
        let mut cost = MapCost::default();
        assert_eq!(cost.shown(), None);
        cost.add(470.0);
        assert_eq!(cost.shown(), None, "the cold load is not a map's cost");
        cost.add(10.4);
        assert_eq!(cost.shown(), Some(10));
        cost.add(12.0);
        assert_eq!(cost.shown(), Some(10), "10.56 rounds to 10");
        for _ in 0..40 {
            cost.add(20.0);
        }
        assert_eq!(cost.shown(), Some(20));
    }

    /// THE MODEL'S FILE: `VJ_DEPTH_MODEL` when it names one, else the
    /// host's model folder's `depth/` file, else none, and no model is the
    /// flat picture with its reason (no path on any desk).
    #[test]
    fn the_model_is_the_variable_s_else_the_model_folder_s() {
        let root = std::path::PathBuf::from("weights");
        let in_folder = root.join("depth").join("depth_anything_v2_vits.pth").to_string_lossy().into_owned();
        assert_eq!(pick_model(Some("x/model.pth".into()), Some(root.clone())), Some("x/model.pth".to_string()));
        assert_eq!(pick_model(Some("  ".into()), Some(root.clone())), Some(in_folder.clone()), "an empty variable names nothing");
        assert_eq!(pick_model(None, Some(root)), Some(in_folder));
        assert_eq!(pick_model(None, None), None);
        let host = DepthHost::new(None, Some(fake_worker));
        assert_eq!(host.note, "no depth model named (VJ_DEPTH_MODEL): the flat picture");
        assert!(host.live.is_none());
    }

    thread_local! {
        /// What the test worker was handed, in order.
        static HANDED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn handed() -> Vec<String> {
        HANDED.with(|h| std::mem::take(&mut *h.borrow_mut()))
    }

    /// A host's worker for the tests: it writes down what it is handed,
    /// says it loaded a model, and has one map ready.
    struct TestWorker {
        words: Option<String>,
        map: Option<DisparityMap>,
    }

    impl DepthWorker for TestWorker {
        fn send(&mut self, picture: DepthPicture) {
            HANDED.with(|h| h.borrow_mut().push(format!("picture {}x{} {:?}", picture.width, picture.height, picture.rgb)));
        }
        fn set_range_smoothing(&mut self, smoothing: f32) {
            HANDED.with(|h| h.borrow_mut().push(format!("smoothing {smoothing}")));
        }
        fn take_status(&mut self) -> Option<String> {
            self.words.take()
        }
        fn take_map(&mut self) -> Option<DisparityMap> {
            self.map.take()
        }
        fn failed(&self) -> bool {
            false
        }
    }

    fn fake_worker(_cx: &mut Cx, model: &str, depth_res: usize) -> Result<Box<dyn DepthWorker>, String> {
        HANDED.with(|h| h.borrow_mut().push(format!("start {model} {depth_res}")));
        let map = DisparityMap { width: 2, height: 1, values: vec![1.0, 0.0], cost_ms: 9.0 };
        Ok(Box::new(TestWorker { words: Some("depth: Depth-Anything-V2 small".into()), map: Some(map) }))
    }

    fn refusing_worker(_cx: &mut Cx, _model: &str, _depth_res: usize) -> Result<Box<dyn DepthWorker>, String> {
        Err("no CUDA".into())
    }

    /// THE HOST'S WORKER: no worker is "not built in"; a named worker on a
    /// model file starts on that file at the model's size when a picture
    /// asks for it, takes the readback's pixels as packed RGB, hears the
    /// range smoothing only when it moves, and its map comes back as depth
    /// (the nearer, the lower) with its words in the note; a worker that
    /// cannot start says why, and the picture stays flat.
    #[test]
    fn a_host_s_worker_takes_the_pictures_and_gives_the_maps() {
        let host = DepthHost::new(Some("no/such/model.pth".to_string()), None);
        assert_eq!(host.note, "depth model not built in: the flat picture");
        assert!(host.live.is_none());
        let model = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml").to_string();
        let host = DepthHost::new(Some(model.clone()), Some(fake_worker));
        assert_eq!(host.note, "waiting for a picture on input 0: the flat picture");
        assert!(host.live.is_some());
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut live = live::Live::new(model.clone(), fake_worker);
        let _ = handed();
        live.start(&mut cx);
        assert_eq!(handed(), [format!("start {model} {DEPTH_RES}")]);
        live.send(&[10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 1, 2, 3, 255], 2, 2);
        assert_eq!(handed(), ["picture 2x2 [10, 20, 30, 40, 50, 60, 70, 80, 90, 1, 2, 3]"]);
        let depth = live.collect(0.5).expect("the worker's map");
        assert_eq!((depth.width, depth.height, depth.values), (2, 1, vec![0.0, 1.0]));
        assert_eq!(handed(), ["smoothing 0.5"]);
        assert_eq!(live.note(true, 2).as_deref(), Some("depth model, every 2nd frame"));
        assert!(live.collect(0.5).is_none(), "no new map");
        assert!(handed().is_empty(), "the same smoothing is not sent again");
        live.collect(0.7);
        assert_eq!(handed(), ["smoothing 0.7"]);
        let mut refused = live::Live::new(model, refusing_worker);
        refused.start(&mut cx);
        assert!(refused.collect(0.5).is_none());
        assert_eq!(refused.note(true, 1).as_deref(), Some("the depth model could not start (no CUDA): the flat picture"));
    }

    /// A MISSING MODEL: where the host offers it, the status says it is not
    /// installed and where to get it (without an offer, the path); the host
    /// looks for the file again, at most once a second, and a file that
    /// came meanwhile starts the worker without loading the effect again.
    #[test]
    fn a_missing_model_is_offered_and_taken_up_once_installed() {
        let dir = std::env::temp_dir().join(format!("vjfx_depth_offer_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = model_in_folder(dir.clone());
        let model = file.to_string_lossy().into_owned();
        let mut host = DepthHost::with_offer(Some(model.clone()), Some(fake_worker), Some("download it in Resources"));
        assert_eq!(host.note(), "the depth model is not installed: the flat picture; download it in Resources");
        assert_eq!(DepthHost::new(Some(model.clone()), Some(fake_worker)).note(), format!("no depth model at {model}: the flat picture"));
        assert_eq!(DepthHost::with_offer(Some(model.clone()), None, Some("download it in Resources")).note(), "depth model not built in: the flat picture");
        host.probe_model(10.0);
        assert!(host.live.is_none(), "still missing");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"weights").unwrap();
        host.probe_model(10.5);
        assert!(host.live.is_none(), "not looked for again within the second");
        host.probe_model(11.0);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(host.live.is_some(), "the installed model is taken up");
        assert_eq!(host.take_status().as_deref(), Some("waiting for a picture on input 0: the flat picture"));
    }

    #[test]
    fn the_disparity_map_turns_into_depth_with_no_depth_at_the_back() {
        let d = Depth::from_disparity(2, 2, &[1.0, 0.0, -1.0, 0.25]);
        assert_eq!(d.values, vec![0.0, 1.0, 1.0, 0.75]);
        assert_eq!(grid_of(308, 16.0 / 9.0), (308, 174));
        assert_eq!(grid_of(308, 0.5), (154, 308));
    }

    /// THE HOST: a document on the kit loads, its kit flies the camera and
    /// writes the host's levers; the host lays its grid once at the
    /// document's density and says why the cloud is flat; a map moves only
    /// `depth_tex` (its values, one texel each), never the mesh; POINTS
    /// rebuilds the grid; TINT moves no camera (the view gizmo turns it).
    #[test]
    fn the_grid_is_built_once_and_a_map_moves_only_its_texture() {
        let (_, source) = super::super::seed::resolve_preset("244_depth_cloud").expect("244_depth_cloud is bundled");
        let mut cx = doc::test_cx();
        let parsed = doc::test_doc(&mut cx, source);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let labels: Vec<&str> = parsed.dials.iter().map(|d| d.label.as_str()).collect();
        assert_eq!(labels, ["POINTS", "DEPTH", "SIZE", "ORBIT", "TINT", "FOG", "SMOOTH", "EVERY", "STYLE"]);
        let super::super::engines::Engine::Kit(mut kit) = parsed.engine else { panic!("a kit engine") };
        assert_eq!(kit.def.engine, ENGINE);
        // The document's dial defaults, as the view hands them in.
        let mut sig = super::super::expr::Signals([0.0; super::super::expr::SIG_COUNT]);
        for d in &parsed.dials {
            sig.0[super::super::expr::Signals::P0 + d.index] = d.default;
        }
        let mut mesh = FxMesh::default();
        let mut host = DepthHost::new(Some("no/such/model.pth".to_string()), Some(fake_worker));
        assert!(!kit.regen(0.016, &sig, &mut mesh), "the kit builds no mesh of its own");
        assert!(kit.error.is_none(), "{:?}", kit.error);
        assert!(kit.camera().is_some(), "the kit flies the camera");
        // POINTS 0.6 -> density 0.7; EVERY 0.2 -> every 2nd frame; STYLE
        // at rest -> the points.
        assert!((kit.out.ext.x - 0.7).abs() < 1e-4 && kit.out.ext.z == 2.0 && kit.out.ext.w == 0.0, "{:?}", kit.out.ext);
        assert!(host.regen(&mut kit, &mut mesh));
        let (cols, rows) = point_grid(16.0 / 9.0, 0.7);
        assert_eq!((host.point_count(), mesh.vertex_count()), (cols * rows, cols * rows * 4));
        let status = host.take_status().expect("a first status");
        assert!(status.starts_with(&format!("{} points — ", cols * rows)), "{status}");
        assert!(status.contains("no depth model at no/such/model.pth"), "{status}");
        assert!(!host.regen(&mut kit, &mut mesh), "nothing moved");
        assert_eq!(host.take_status(), None, "the same words");
        // Before any map: one texel of depth 0, the flat picture.
        let texture = host.texture(&mut cx).clone();
        match texture.get_format(&mut cx) {
            TextureFormat::VecRf32 { width: 1, height: 1, data: Some(data), .. } => assert_eq!(*data, vec![0.0]),
            _ => panic!("not one texel of VecRf32"),
        }
        // A map: no rebuild, its values in depth_tex.
        host.set_depth(square(100, 50));
        assert!(!host.regen(&mut kit, &mut mesh), "a map does not touch the grid");
        let texture = host.texture(&mut cx).clone();
        match texture.get_format(&mut cx) {
            TextureFormat::VecRf32 { width: 100, height: 50, data: Some(data), .. } => {
                assert_eq!(data.iter().filter(|d| **d == 0.0).count(), 50 * 24, "the near square, about a quarter of the map");
            }
            _ => panic!("not the 100x50 map"),
        }
        // The next map of that size goes into the same texture, as an
        // update of its whole area: the backend's in-place path (D3D11
        // reuses a vec texture only for a partial update; a full one makes
        // the texture and its view anew). The backend took the first map.
        if let TextureFormat::VecRf32 { updated, .. } = texture.get_format(&mut cx) {
            *updated = TextureUpdated::Empty;
        }
        let mut far = square(100, 50);
        far.values.iter_mut().for_each(|v| *v = 1.0);
        host.set_depth(far);
        let again = host.texture(&mut cx).clone();
        assert_eq!(again.texture_id(), texture.texture_id(), "one texture, its values replaced");
        match again.get_format(&mut cx) {
            TextureFormat::VecRf32 { data: Some(data), updated, .. } => {
                assert!(data.iter().all(|d| *d == 1.0));
                match updated {
                    TextureUpdated::Partial(r) => assert_eq!((r.origin.x, r.origin.y, r.size.width, r.size.height), (0, 0, 100, 50)),
                    other => panic!("a whole-area partial update, not {other:?}"),
                }
            }
            _ => panic!("not a VecRf32"),
        }
        // POINTS to 1: every sample, the grid rebuilt.
        sig.0[super::super::expr::Signals::P0] = 1.0;
        kit.regen(0.016, &sig, &mut mesh);
        assert!(host.regen(&mut kit, &mut mesh));
        let (cols, rows) = point_grid(16.0 / 9.0, 1.0);
        assert_eq!(host.point_count(), cols * rows);
        // TINT (p5) at either end: with ORBIT at 0 the camera holds still,
        // and it stands in the same place.
        let p5 = super::super::expr::Signals::P5;
        sig.0[super::super::expr::Signals::P4] = 0.0;
        let at = |kit: &mut KitEngine, sig: &super::super::expr::Signals| {
            kit.regen(0.016, sig, &mut FxMesh::default());
            let cam = kit.camera().expect("the kit flies the camera");
            (cam.eye, cam.target, cam.fov)
        };
        sig.0[p5] = 0.0;
        let rest = at(&mut kit, &sig);
        sig.0[p5] = 1.0;
        assert_eq!(at(&mut kit, &sig), rest, "TINT is a colour, not a view");
    }

    /// THE LINE STYLES: one quad a segment between neighbouring points of
    /// the grid, the rows' segments first, then the columns'; each end's
    /// vertices stand at that end, name the other end's (u, v) in normal.z
    /// and aux, and carry (along, side) in uv. STYLE's four steps build
    /// the points, the rows, the columns and both, and STYLE at rest is the
    /// points' grid again.
    #[test]
    fn the_line_styles_join_neighbouring_points() {
        let mut mesh = FxMesh::default();
        lines(&mut mesh, 4, 3, 2.0, true, false);
        assert_eq!((mesh.vertex_count(), mesh.triangle_count()), (3 * 3 * 4, 3 * 3 * 2), "3 segments a row, 3 rows");
        lines(&mut mesh, 4, 3, 2.0, false, true);
        assert_eq!(mesh.vertex_count(), 4 * 2 * 4, "4 columns of 2 segments");
        lines(&mut mesh, 4, 3, 2.0, true, true);
        assert_eq!(mesh.vertex_count(), (9 + 8) * 4);
        let f = makepad_geom3d::fx_mesh::VERT_FLOATS;
        let vertex = |i: usize| mesh.verts[i * f..(i + 1) * f].to_vec();
        let near = |a: &[f32], b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        let (u0, u1, v0, v1) = (0.125, 0.375, 1.0 / 6.0, 0.5);
        // Segment 0: the top row's first two points, (u0, v0) to (u1, v0).
        // [pos 3, id, normal 3, aux, uv 2, r0, r1]
        let start = vertex(0);
        assert!(near(&start[0..10], &[(u0 - 0.5) * 2.0, 0.5 - v0, 0.0, 0.0, u0, v0, u1, v0, 0.0, 0.0]), "{start:?}");
        let end = vertex(2);
        assert!(near(&end[0..10], &[(u1 - 0.5) * 2.0, 0.5 - v0, 0.0, 0.0, u1, v0, u0, v0, 1.0, 1.0]), "{end:?}");
        assert!((start[11] - 1.0 / 3.0).abs() < 1e-6 && start[10] == end[10], "the spacing, one random a segment");
        // Segment 9, the first column's: (u0, v0) down to (u0, v1).
        let down = vertex(9 * 4 + 1);
        assert!(near(&down[0..10], &[(u0 - 0.5) * 2.0, 0.5 - v1, 0.0, 0.0, u0, v1, u0, v0, 1.0, 0.0]), "{down:?}");
        // Through the document: STYLE's steps rebuild the grid.
        let (_, source) = super::super::seed::resolve_preset("244_depth_cloud").expect("bundled");
        let mut cx = doc::test_cx();
        let parsed = doc::test_doc(&mut cx, source);
        let style = parsed.dials.iter().find(|d| d.label == "STYLE").expect("a STYLE dial");
        assert_eq!(style.default, 0.0, "the points at rest");
        let style = style.index;
        let super::super::engines::Engine::Kit(mut kit) = parsed.engine else { panic!("a kit engine") };
        let mut sig = super::super::expr::Signals([0.0; super::super::expr::SIG_COUNT]);
        for d in &parsed.dials {
            sig.0[super::super::expr::Signals::P0 + d.index] = d.default;
        }
        let mut host = DepthHost::new(Some("no/such/model.pth".to_string()), None);
        let (cols, rows) = point_grid(16.0 / 9.0, 0.7);
        let at_style = |kit: &mut KitEngine, host: &mut DepthHost, sig: &mut super::super::expr::Signals, mesh: &mut FxMesh, v: f32| {
            sig.0[super::super::expr::Signals::P0 + style] = v;
            kit.regen(0.016, sig, mesh);
            let rebuilt = host.regen(kit, mesh);
            (kit.out.ext.w, rebuilt, mesh.vertex_count())
        };
        assert_eq!(at_style(&mut kit, &mut host, &mut sig, &mut mesh, 0.0), (0.0, true, cols * rows * 4));
        assert_eq!(at_style(&mut kit, &mut host, &mut sig, &mut mesh, 0.3), (1.0, true, (cols - 1) * rows * 4));
        assert_eq!(at_style(&mut kit, &mut host, &mut sig, &mut mesh, 0.6), (2.0, true, cols * (rows - 1) * 4));
        assert_eq!(at_style(&mut kit, &mut host, &mut sig, &mut mesh, 1.0), (3.0, true, ((cols - 1) * rows + cols * (rows - 1)) * 4));
        assert_eq!(at_style(&mut kit, &mut host, &mut sig, &mut mesh, 0.9), (3.0, false, ((cols - 1) * rows + cols * (rows - 1)) * 4), "the same step: no rebuild");
        assert_eq!(at_style(&mut kit, &mut host, &mut sig, &mut mesh, 0.0), (0.0, true, cols * rows * 4));
        assert_eq!(host.point_count(), cols * rows);
    }

    /// THE VIEW: a depthcloud document gets a host, and the regen the view
    /// runs (here its CPU-only advance) reports the points in its status.
    #[test]
    fn a_depth_cloud_view_reports_its_points() {
        let (_, source) = super::super::seed::resolve_preset("244_depth_cloud").expect("bundled");
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut view = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::super::script_mod(vm);
            let value = script_eval!(vm, { use mod.widgets.* VjFxView{} });
            super::super::view::VjFxView::script_from_value(vm, value)
        });
        view.set_effect_source(&mut cx, "244_depth_cloud", source).expect("the document loads");
        assert!(view.status.starts_with("Depth Cloud [depthcloud]"), "{}", view.status);
        view.bake_advance_only();
        assert!(view.status.contains(" points — "), "{}", view.status);
        assert!(!view.status.contains(" — 0 points"), "{}", view.status);
    }

    /// THE REGISTRATION, through the view: once a host names its worker and
    /// its model folder (as Stage does at startup), a depthcloud document's
    /// view runs on that worker with the folder's model, so 244 waits for
    /// its first picture instead of saying the model is not built in.
    /// A configured model override is removed only in an isolated test process.
    #[test]
    fn a_depth_cloud_view_runs_on_the_named_worker_and_the_folder_s_model() {
        if std::env::var("VJ_DEPTH_MODEL").is_ok_and(|v| !v.trim().is_empty()) {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "effects::depth_host::tests::a_depth_cloud_view_runs_on_the_named_worker_and_the_folder_s_model"])
                .env_remove("VJ_DEPTH_MODEL")
                .output()
                .expect("run the registration test without a model override");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"), "{}", String::from_utf8_lossy(&output.stdout));
            return;
        }
        fn root() -> std::path::PathBuf {
            std::env::temp_dir().join(format!("vjfx_depth_root_{}", std::process::id()))
        }
        let file = MODEL_IN_FOLDER.split('/').fold(root(), |path, part| path.join(part));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"weights").unwrap();
        set_model_root(root);
        set_depth_worker(fake_worker);
        assert_eq!(model_path().as_deref(), Some(file.to_string_lossy().as_ref()));
        let (_, source) = super::super::seed::resolve_preset("244_depth_cloud").expect("bundled");
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut view = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::super::script_mod(vm);
            let value = script_eval!(vm, { use mod.widgets.* VjFxView{} });
            super::super::view::VjFxView::script_from_value(vm, value)
        });
        view.set_effect_source(&mut cx, "244_depth_cloud", source).expect("the document loads");
        view.bake_advance_only();
        let _ = std::fs::remove_dir_all(root());
        assert!(view.status.contains(" points — waiting for a picture on input 0"), "{}", view.status);
    }
}
