//! Exact bodies for the solid graph, on a thread of their own.
//!
//! The kernel recurses deeply, so one long-lived worker with a big stack runs every job: the
//! caller never does kernel work and can cancel. The worker keeps bodies by step key and modelling mode.
//! An identity placement shares its input's body and keeps its own face names.
//! A drag's preview, its commit and a slice at print detail build a body once and each cut
//! their own mesh at the requested chord. Each key caches its bounds, exact measure, centroid and entities.
//! An edit rebuilds only the steps it changed.
//!
//! A body depends on its step and its inputs alone, never on what the worker did before:
//! each new body builds on a renewed kernel (`ops::renewed`: nothing an earlier call left on
//! it, its random draws seeded from the step's key), from copies of its inputs as their steps
//! made them. A mesh or a query reads a copy of its own on a renewed kernel too: what it works
//! out on the body it reads (a tessellation keeps its trim curves there) reaches no other.
//!
//! The worker runs under the process's CPU budget at the class of the job it serves: the
//! highest class waiting first, the oldest of a class first, with checkpoints between steps
//! and inside the kernel. A Background job gives way at its next checkpoint to a job of a
//! higher class sent meanwhile: it stops at a poll, keeps the steps it finished and
//! waits again, first of its class. A caller lends its own token while it waits. The worker
//! starts at its first body: a document without B-rep parts never pays for one.

use crate::guard::{caught, guarded, stack_size, BrepError, CancelToken};
use crate::names::{self, Names};
use crate::ops::{self, Body, Modelling};
use crate::profile::Frame;
use crate::query::{self, EdgeInfo, EdgeShape};
use crate::step::{import_step, AssemblyPart, StepImport, StepMesh};
use crate::tess::{tessellate, TessOptions};
use makepad_csg_brep::geom::check_memo::CheckMemo;
use makepad_csg_brep::kernel::Kernel;
use makepad_csg_brep::makepad_fast::{hits, set_shortcuts, Shortcuts};
use makepad_csg_brep::math::{Point3, Vec3, EFF_ZERO};
use makepad_csg_brep::query::api_queries::face_internal_point;
use makepad_csg_brep::topology::{brep, FaceId};
use makepad_csg_cad::split;
use makepad_csg_graph::edges::{DurableFaceRef, EdgeFilter, EdgeKind, EdgeSel, Face, FaceName, FaceResolve, FeatureRef, RigidFaceFrame, Role, VertexSel};
use makepad_csg_graph::eval::plane_frame;
use makepad_csg_graph::{BoolMode, BrepAt, BrepEngine, BrepEntity, BrepFailure, BrepMeasure, BrepOp, BrepStep, BrepTaken, HoleKind, Key, MirrorPlane, Open, P3, SplitPiece, SplitPins, StepExportPart, StepNote, StepSchema, TriMesh};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// The budget for kept bodies, in `query::weight`'s estimated bytes. Real bytes at the
/// limit: about 70 to 200 MiB for the measured workloads, about 300 MiB for a history of
/// nothing but shelled bodies. Over it the engine evicts and rebuilds; it never refuses.
const KEEP_BODY_BYTES: usize = 128 << 20;
/// How many meshes stay on the worker, likewise: a few bodies' display and print detail.
const KEEP_MESHES: usize = 32;
/// How many steps' notes or measures stay in each map, least recently used out first.
const KEEP_READS: usize = 256;
/// Chords below this are print detail (mm): a slice's mesh, which speaks for no job (the slice
/// says its own stages).
const PRINT_DETAIL: f64 = 0.02;
/// The longest kernel work goes between two checkpoints of its CPU permit while no one waits
/// for the permit: the budget keeps account of how often its holders check in.
const CHECKPOINT_EVERY: Duration = Duration::from_millis(5);

/// The chord a point query meshes a body at when nothing meshed it yet (mm).
const AT_CHORD: f64 = 0.05;
/// The chord of the mesh a split plans its pins on (mm): their room to a tenth of a millimetre.
const SPLIT_CHORD: f64 = 0.1;

enum Want {
    Body,
    Mesh(f64),
    /// Transient drag/preview mesh: tessellates within `chord` mm without triggering full
    /// hand-out proof checks, preserving `Trust::Unchecked` so committed builds still validate.
    DraftMesh(f64),
    Bounds,
    Measure,
    Centroid,
    Entities,
    /// The mesh within this chord with each triangle's face, and the faces.
    FaceMesh(f64),
    /// Any already-cached mesh of the body (finest chord first; else `AT_CHORD`) paired with each
    /// triangle's face id, without re-tessellating what the viewport already holds.
    CachedFaceMesh,
    At([f64; 3], f64),
}

impl Want {
    fn hands_out(&self) -> bool {
        !matches!(self, Want::Bounds | Want::DraftMesh(_))
    }

    fn job(&self) -> Option<makepad_jobs::JobReporter> {
        if matches!(self, Want::DraftMesh(_)) || matches!(self, Want::Mesh(chord) if *chord < PRINT_DETAIL) {
            None
        } else {
            makepad_jobs::current()
        }
    }
}

enum Answer {
    Body(Box<Body>),
    StepBodies(Result<StepImport, BrepError>),
    StepText(Result<String, BrepError>),
    StepMesh(StepMesh),
    Mesh(Arc<TriMesh>),
    Bounds([f64; 3], [f64; 3]),
    Measure(BrepMeasure),
    Centroid(P3),
    Entities(Vec<BrepEntity>, Vec<BrepEntity>),
    FaceMesh(Arc<TriMesh>, Arc<Vec<u32>>, Vec<BrepEntity>),
    At(BrepAt),
}

enum Request {
    Recipe(Vec<BrepStep>, Want),
    Step { text: Arc<str>, tessellate: bool },
    StepOut { bodies: Vec<(String, Body)>, file_name: String },
    /// Placed recipes as one STEP assembly: each part's body is the worker's own (built, or kept
    /// from the build that showed it).
    StepAssembly { parts: Vec<StepExportPart>, file_name: String, schema: StepSchema },
    Iges(Arc<str>),
}

struct Job {
    mode: Modelling,
    request: Request,
    cancel: CancelToken,
    /// The job the caller works for: the steps report on it.
    job: Option<makepad_jobs::JobReporter>,
    /// The caller's CPU budget class: the work runs at it.
    class: u8,
    reply: Sender<Result<Answer, BrepFailure>>,
}

/// A mode-bound handle to the process's one worker. Its thread starts at the first request.
pub fn engine_for(mode: Modelling) -> Arc<dyn BrepEngine> {
    shared_engine().for_mode(mode)
}

struct Moded {
    engine: Arc<Engine>,
    mode: Modelling,
}

/// Number of proofs-on retries on the process's worker, including Fast step, prefix and hand-out retries.
pub fn fallbacks() -> u64 {
    shared_engine().shared.fallbacks.load(Ordering::Relaxed)
}

/// Number of Fast hand-outs whose proofs-on rebuild also failed the full check.
pub fn flawed() -> u64 {
    shared_engine().shared.flawed.load(Ordering::Relaxed)
}

/// Number of Fast panics that triggered a proofs-on retry on the process's worker.
pub fn fast_panics() -> u64 {
    shared_engine().shared.fast_panics.load(Ordering::Relaxed)
}

/// An independent copy of the model worker's body for native B-rep queries.
pub fn recipe_body(steps: Vec<BrepStep>, mode: Modelling) -> Result<Body, BrepFailure> {
    let request = Request::Recipe(steps, Want::Body);
    match shared_engine().request(mode, request, CancelToken::new(), None)? {
        Answer::Body(body) => Ok(*body),
        _ => Err(gone()),
    }
}

/// Check whether a B-rep recipe builds a valid closed body (`Want::Body`), reusing and warming the
/// worker's step cache without tessellation, full-plate evaluation, or hand-out checks.
pub fn probe_recipe(
    steps: Vec<BrepStep>,
    mode: Modelling,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Result<(), BrepFailure> {
    let request = Request::Recipe(steps, Want::Body);
    shared_engine().request(mode, request, CancelToken::new(), cancelled)?;
    Ok(())
}

/// Tessellate a B-rep recipe within `chord` mm for live drag/preview feedback (`Want::DraftMesh`),
/// reusing cached bodies and skipping full hand-out proof checks so interactive drags stay responsive
/// while committed builds (`Want::Mesh`) still run full validation.
pub fn draft_mesh_recipe(
    steps: Vec<BrepStep>,
    chord: f64,
    mode: Modelling,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Result<Arc<TriMesh>, BrepFailure> {
    let request = Request::Recipe(steps, Want::DraftMesh(chord));
    match shared_engine().request(mode, request, CancelToken::new(), cancelled)? {
        Answer::Mesh(m) => Ok(m),
        _ => Err(gone()),
    }
}

/// Each step's durable identity by its key, for one recipe ([`FeatureMap::of`]). A step's key
/// hashes its dimensions and so changes with every parameter edit; its [`FeatureRef`] does not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeatureMap {
    /// A step's place in its recipe, and its feature.
    by_key: HashMap<Key, (u32, FeatureRef)>,
}

impl FeatureMap {
    /// The features of a recipe's steps. A step's `id` is its path from the generator it
    /// started as, along each step's first input (`box`, `box/shell`, `box/shell/fillet`): the
    /// kinds of the steps, never their dimensions. `instance` counts the steps before it in the
    /// recipe with the same path (the second `box` is instance 1). An edit of a dimension
    /// keeps every feature; adding, removing or reordering steps of the same path renumbers
    /// the ones after. O(steps).
    pub fn of(steps: &[BrepStep]) -> FeatureMap {
        let mut by_key: HashMap<Key, (u32, FeatureRef)> = HashMap::with_capacity(steps.len());
        let mut seen: HashMap<String, u32> = HashMap::new();
        for (index, step) in steps.iter().enumerate() {
            // Equal sub-graphs share a key: one body, one feature, the first's.
            if by_key.contains_key(&step.key) {
                continue;
            }
            let name = op_name(&step.op);
            let id = match step.inputs.first().and_then(|i| by_key.get(i)) {
                Some((_, input)) => format!("{}/{name}", input.id),
                None => name.to_string(),
            };
            let count = seen.entry(id.clone()).or_default();
            by_key.insert(step.key, (index as u32, FeatureRef { id, instance: *count }));
            *count += 1;
        }
        FeatureMap { by_key }
    }

    /// The feature of the step keyed `key`.
    pub fn get(&self, key: &Key) -> Option<&FeatureRef> {
        self.by_key.get(key).map(|(_, feature)| feature)
    }

    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }
}

/// A recipe's body as its consumers read it ([`evaluated_body`]): the mesh, the face of every
/// triangle, the faces with their names, and the features those names come from.
#[derive(Clone, Debug)]
pub struct EvaluatedBody {
    pub mesh: Arc<TriMesh>,
    /// For each triangle of `mesh`, in order, the `id` of its face in `faces`; `u32::MAX` for
    /// a triangle the tessellation could not place on a face.
    pub tri_face: Arc<Vec<u32>>,
    /// The body's faces ([`BrepEngine::entities`]).
    pub faces: Vec<BrepEntity>,
    pub features: FeatureMap,
}

impl EvaluatedBody {
    fn face(&self, face_index: u32) -> Option<&BrepEntity> {
        self.faces.iter().find(|f| f.id == face_index)
    }

    /// Face `face_index`'s frame from its triangles (see [`RigidFaceFrame::from_triangle_corners`]);
    /// a face without triangles takes its exact centroid and normal. `None` for no such face.
    /// O(triangles of the mesh).
    pub fn face_frame(&self, face_index: u32, hint_u: Option<P3>) -> Option<RigidFaceFrame> {
        let face = self.face(face_index)?;
        let v = &self.mesh.vertices;
        let corners = self.mesh.triangles.iter().zip(self.tri_face.iter()).filter(|(_, f)| **f == face_index).filter_map(|(t, _)| {
            let p = |i: u32| v.get(i as usize).map(|p| [p.x, p.y, p.z]);
            Some([p(t[0])?, p(t[1])?, p(t[2])?])
        });
        Some(RigidFaceFrame::from_triangle_corners(corners, hint_u).unwrap_or_else(|| RigidFaceFrame::from_origin_normal(face.at, face.normal.unwrap_or([0.0, 1.0, 0.0]), hint_u)))
    }

    /// The faces `target` names on this body: those with a name whose step is `target`'s
    /// feature and whose role matches ([`Role::matches_durable`]). One face resolves, its frame
    /// laid along `last_frame`'s `u` so the tangents hold across the edit. Several (the face
    /// was split) are all returned as ambiguous, and none is missing: it never falls back to a
    /// nearby or opposite face. O(faces x names + triangles per matching face).
    pub fn resolve_durable_face(&self, target: &DurableFaceRef, last_frame: Option<RigidFaceFrame>) -> FaceResolve {
        let hint = last_frame.map(|f| f.u);
        let matches = |face: &&BrepEntity| face.names.iter().any(|n| self.features.get(&n.origin) == Some(&target.feature) && n.role.matches_durable(&target.role));
        let mut candidates: Vec<(u32, RigidFaceFrame)> = self.faces.iter().filter(matches).filter_map(|f| Some((f.id, self.face_frame(f.id, hint)?))).collect();
        match candidates.len() {
            0 => FaceResolve::Missing,
            1 => {
                let (face_index, frame) = candidates.remove(0);
                FaceResolve::Resolved { face_index, frame }
            }
            _ => FaceResolve::Ambiguous { candidates },
        }
    }

    /// The durable reference and frame of the face under triangle `tri_idx` of `mesh`: where a
    /// stroke that starts on that triangle anchors. Of a face's several names it takes the one
    /// from the earliest step of the recipe (the generator that made the face, before the steps
    /// that carried it along), then the lowest role. `None` for a triangle out of range or off
    /// every face, and for a face without a name from this recipe.
    pub fn durable_face_for_triangle(&self, tri_idx: usize) -> Option<(DurableFaceRef, RigidFaceFrame)> {
        let face_index = *self.tri_face.get(tri_idx)?;
        let face = self.face(face_index)?;
        let (_, feature, role) = face.names.iter().filter(|n| !matches!(n.role, Role::Operand(_))).filter_map(|n| self.features.by_key.get(&n.origin).map(|(at, feature)| (*at, feature, &n.role))).min_by(|a, b| (a.0, a.2).cmp(&(b.0, b.2)))?;
        Some((DurableFaceRef { feature: feature.clone(), role: role.clone() }, self.face_frame(face_index, None)?))
    }
}

/// See [`EvaluatedBody::resolve_durable_face`].
pub fn resolve_durable_face(body: &EvaluatedBody, target: &DurableFaceRef, last_frame: Option<RigidFaceFrame>) -> FaceResolve {
    body.resolve_durable_face(target, last_frame)
}

/// The last step's body within `chord` mm, with the face of every triangle, its named faces and
/// the recipe's features. It is the mesh [`BrepEngine::mesh`] hands out at that chord (the same
/// allocation while the worker keeps it), so asking for both tessellates once. `cancelled` is polled.
pub fn evaluated_body(steps: Vec<BrepStep>, chord: f64, mode: Modelling, cancelled: Option<&dyn Fn() -> bool>) -> Result<EvaluatedBody, BrepFailure> {
    let features = FeatureMap::of(&steps);
    match shared_engine().request(mode, Request::Recipe(steps, Want::FaceMesh(chord)), CancelToken::new(), cancelled)? {
        Answer::FaceMesh(mesh, tri_face, faces) => Ok(EvaluatedBody { mesh, tri_face, faces, features }),
        _ => Err(gone()),
    }
}

fn shared_engine() -> &'static Arc<Engine> {
    static ENGINE: OnceLock<Arc<Engine>> = OnceLock::new();
    ENGINE.get_or_init(|| Arc::new(Engine::default()))
}

pub(crate) fn on_worker() -> bool {
    PERMIT.with(|permit| permit.get().is_some())
}

pub(crate) fn step_bodies(text: &str, cancel: &CancelToken) -> Result<StepImport, BrepError> {
    exchange_bodies(Request::Step { text: Arc::from(text), tessellate: false }, cancel)
}

pub(crate) fn iges_bodies(text: &str, cancel: &CancelToken) -> Result<StepImport, BrepError> {
    exchange_bodies(Request::Iges(Arc::from(text)), cancel)
}

fn exchange_bodies(request: Request, cancel: &CancelToken) -> Result<StepImport, BrepError> {
    let result = shared_engine().request(Modelling::Exact, request, cancel.clone(), None);
    cancel.check()?;
    match result {
        Ok(Answer::StepBodies(import)) => import,
        Err(failure) => Err(BrepError::Internal(failure.message)),
        _ => Err(BrepError::Internal("unexpected exchange body reply".into())),
    }
}

pub(crate) fn step_text(bodies: Vec<(String, Body)>, file_name: &str, cancel: &CancelToken) -> Result<String, BrepError> {
    let request = Request::StepOut { bodies, file_name: file_name.into() };
    let result = shared_engine().request(Modelling::Exact, request, cancel.clone(), None);
    cancel.check()?;
    match result {
        Ok(Answer::StepText(text)) => text,
        Err(failure) => Err(BrepError::Internal(failure.message)),
        _ => Err(BrepError::Internal("unexpected STEP text reply".into())),
    }
}

/// Called from the resolver's pool job. Import and tessellation run on the exact-model worker.
pub fn step_mesh(text: Arc<str>, cancelled: &dyn Fn() -> bool) -> Result<StepMesh, BrepFailure> {
    let request = Request::Step { text, tessellate: true };
    match shared_engine().request(Modelling::Exact, request, CancelToken::new(), Some(cancelled))? {
        Answer::StepMesh(mesh) => Ok(mesh),
        _ => Err(gone()),
    }
}

/// See [`engine_for`]. Its worker ends with it.
#[derive(Default)]
pub struct Engine {
    jobs: OnceLock<Mutex<Sender<Job>>>,
    shared: Arc<Shared>,
}

type BodyKey = (Key, Modelling);

type Recent<T> = Mutex<(HashMap<BodyKey, (T, u64)>, u64)>;

#[derive(Default)]
struct Committed {
    mode: Option<Modelling>,
    keys: HashSet<BodyKey>,
}

/// What the worker and its callers both read.
#[derive(Default)]
struct Shared {
    /// The step keys of the bodies the worker keeps, with what each step's written selections
    /// took ([`BrepEngine::taken`]).
    held: Mutex<HashMap<BodyKey, Vec<BrepTaken>>>,
    /// The bed's committed step keys. The worker takes a snapshot when it needs to evict.
    committed: Mutex<Arc<Committed>>,
    /// What steps noted when built ([`BrepEngine::note`]), with when each was last built or asked
    /// for, and the clock of those: kept past the step's body, since a mesh made from it may
    /// still show.
    notes: Recent<StepNote>,
    measures: Recent<BrepMeasure>,
    /// Jobs of a class above Background sent and not started: a Background job running gives way
    /// while there are any. Counted once sent, so a job counted is in the channel or waiting; the
    /// worker may start one before it is counted (below zero meanwhile).
    ahead: AtomicIsize,
    fallbacks: AtomicU64,
    flawed: AtomicU64,
    fast_panics: AtomicU64,
}

impl Shared {
    fn committed(&self) -> MutexGuard<'_, Arc<Committed>> {
        self.committed.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The held keys: an insert or a removal leaves the set whole, whatever unwound meanwhile.
    fn held(&self) -> MutexGuard<'_, HashMap<BodyKey, Vec<BrepTaken>>> {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Step `key`'s note, as used now.
    fn note(&self, key: BodyKey, note: Option<StepNote>) -> Option<StepNote> {
        Self::recent(&self.notes, key, note)
    }

    fn forget_measure(&self, key: BodyKey) {
        self.measures.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0.remove(&key);
    }

    /// Read or publish a value. O(1) on lookup, O(KEEP_READS) when one goes out.
    fn recent<T: Copy>(cache: &Recent<T>, key: BodyKey, value: Option<T>) -> Option<T> {
        let mut guard = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (values, clock) = &mut *guard;
        *clock += 1;
        let now = *clock;
        if let Some(value) = value {
            values.insert(key, (value, now));
            if values.len() > KEEP_READS {
                if let Some(oldest) = values.iter().min_by_key(|(_, (_, used))| *used).map(|(k, _)| *k) {
                    values.remove(&oldest);
                }
            }
        }
        values.get_mut(&key).map(|(value, used)| {
            *used = now;
            *value
        })
    }
}

impl Engine {
    /// Both modes of this engine use its worker and share the body budget.
    pub fn for_mode(self: &Arc<Self>, mode: Modelling) -> Arc<dyn BrepEngine> {
        Arc::new(Moded { engine: self.clone(), mode })
    }

    fn send(&self, job: Job) -> Result<(), String> {
        let jobs = self.jobs.get_or_init(|| {
            let (tx, rx) = channel::<Job>();
            let shared = self.shared.clone();
            let spawned = std::thread::Builder::new().name("brep".into()).stack_size(stack_size()).spawn(move || serve(rx, &mut Worker::new(shared)));
            if let Err(e) = spawned {
                eprintln!("[brep] the worker thread did not start: {e}");
            }
            Mutex::new(tx)
        });
        let ahead = job.class < makepad_cpu_budget::BACKGROUND;
        jobs.lock().map_err(|_| "the B-rep worker is gone".to_string())?.send(job).map_err(|_| "the B-rep worker is gone".to_string())?;
        if ahead {
            self.shared.ahead.fetch_add(1, Ordering::Release);
        }
        Ok(())
    }

    fn request(&self, mode: Modelling, request: Request, cancel: CancelToken, cancelled: Option<&dyn Fn() -> bool>) -> Result<Answer, BrepFailure> {
        let (reply, answer) = channel();
        if cancelled.is_some_and(|c| c()) { return Err(self::cancelled(None)); }
        let class = makepad_cpu_budget::thread_class().unwrap_or(makepad_cpu_budget::VISIBLE);
        self.send(Job { mode, request, cancel: cancel.clone(), job: makepad_jobs::current(), class, reply }).map_err(|message| BrepFailure { step: None, lost: None, message })?;
        // Waiting is no work: the caller's token is the budget's until the answer is in.
        let _lent = Lent::new();
        loop {
            match answer.recv_timeout(Duration::from_millis(5)) {
                Ok(a) => return a,
                Err(RecvTimeoutError::Disconnected) => return Err(gone()),
                Err(RecvTimeoutError::Timeout) => {
                    if cancelled.is_some_and(|c| c()) {
                        cancel.cancel();
                    }
                }
            }
        }
    }
}

fn gone() -> BrepFailure {
    BrepFailure { step: None, lost: None, message: "the B-rep worker is gone".into() }
}

/// The calling thread's CPU token, lent to the budget while this lives.
struct Lent(bool);

impl Lent {
    fn new() -> Lent {
        Lent(makepad_cpu_budget::lend())
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        if self.0 {
            makepad_cpu_budget::take_back();
        }
    }
}

impl Moded {
    fn ask(&self, steps: Vec<BrepStep>, want: Want, cancelled: Option<&dyn Fn() -> bool>) -> Result<Answer, BrepFailure> {
        self.engine.request(self.mode, Request::Recipe(steps, want), CancelToken::new(), cancelled)
    }
}

impl BrepEngine for Moded {
    fn mesh(&self, steps: Vec<BrepStep>, chord: f64, cancelled: Option<&dyn Fn() -> bool>) -> Result<Arc<TriMesh>, BrepFailure> {
        match self.ask(steps, Want::Mesh(chord), cancelled)? {
            Answer::Mesh(m) => Ok(m),
            _ => Err(gone()),
        }
    }
    fn bounds(&self, steps: Vec<BrepStep>) -> Result<([f64; 3], [f64; 3]), BrepFailure> {
        match self.ask(steps, Want::Bounds, None)? {
            Answer::Bounds(min, max) => Ok((min, max)),
            _ => Err(gone()),
        }
    }
    fn measure(&self, steps: Vec<BrepStep>) -> Result<BrepMeasure, BrepFailure> {
        match self.ask(steps, Want::Measure, None)? {
            Answer::Measure(m) => Ok(m),
            _ => Err(gone()),
        }
    }
    fn measured(&self, key: Key) -> Option<BrepMeasure> {
        Shared::recent(&self.engine.shared.measures, (key, self.mode), None)
    }
    fn centroid(&self, steps: Vec<BrepStep>) -> Result<P3, BrepFailure> {
        match self.ask(steps, Want::Centroid, None)? {
            Answer::Centroid(p) => Ok(p),
            _ => Err(gone()),
        }
    }
    fn entities(&self, steps: Vec<BrepStep>) -> Result<(Vec<BrepEntity>, Vec<BrepEntity>), BrepFailure> {
        match self.ask(steps, Want::Entities, None)? {
            Answer::Entities(e, f) => Ok((e, f)),
            _ => Err(gone()),
        }
    }
    fn face_mesh(&self, steps: Vec<BrepStep>) -> Option<Result<(Arc<TriMesh>, Arc<Vec<u32>>), BrepFailure>> {
        Some(match self.ask(steps, Want::CachedFaceMesh, None) {
            Ok(Answer::FaceMesh(mesh, tri_face, _)) => Ok((mesh, tri_face)),
            Ok(_) => Err(gone()),
            Err(e) => Err(e),
        })
    }
    fn at(&self, steps: Vec<BrepStep>, p: [f64; 3], reach: f64) -> Result<BrepAt, BrepFailure> {
        match self.ask(steps, Want::At(p, reach), None)? {
            Answer::At(a) => Ok(a),
            _ => Err(gone()),
        }
    }
    fn built(&self, keys: &[Key]) -> bool {
        let held = self.engine.shared.held();
        keys.iter().all(|k| held.contains_key(&(*k, self.mode)))
    }
    fn keep(&self, keys: Vec<Key>) {
        let keys = keys.into_iter().map(|key| (key, self.mode)).collect();
        let mut next = Arc::new(Committed { mode: Some(self.mode), keys });
        std::mem::swap(&mut *self.engine.shared.committed(), &mut next);
    }
    fn taken(&self, key: Key) -> Option<Vec<BrepTaken>> {
        self.engine.shared.held().get(&(key, self.mode)).cloned()
    }
    fn note(&self, key: Key) -> Option<StepNote> {
        self.engine.shared.note((key, self.mode), None)
    }
    fn export_step(&self, parts: &[StepExportPart], file_name: &str, schema: StepSchema, cancelled: Option<&dyn Fn() -> bool>) -> Result<String, BrepFailure> {
        let request = Request::StepAssembly { parts: parts.to_vec(), file_name: file_name.into(), schema };
        match self.engine.request(self.mode, request, CancelToken::new(), cancelled)? {
            Answer::StepText(text) => text.map_err(|e| BrepFailure { step: None, lost: None, message: e.to_string() }),
            _ => Err(gone()),
        }
    }
}

/// The worker's loop: of the jobs waiting, the one of the highest class first (the budget's
/// classes count down), the oldest of it.
fn serve(jobs: Receiver<Job>, w: &mut Worker) {
    let mut waiting: Vec<Job> = Vec::new();
    loop {
        if waiting.is_empty() {
            match jobs.recv() {
                Ok(job) => waiting.push(job),
                Err(_) => return,
            }
        }
        waiting.extend(jobs.try_iter());
        let Some(next) = (0..waiting.len()).min_by_key(|&i| waiting[i].class) else { continue };
        let mut job = waiting.remove(next);
        if job.class < makepad_cpu_budget::BACKGROUND {
            w.shared.ahead.fetch_sub(1, Ordering::AcqRel);
        }
        match w.serve(&mut job) {
            Served::Answer(answer) => {
                let answer = if job.cancel.is_cancelled() { Err(cancelled(w.failing)) } else { answer };
                let _ = job.reply.send(answer);
            }
            // It goes on where it was once the jobs it gave way to are done.
            Served::GaveWay => waiting.insert(0, job),
        }
    }
}

/// What came of serving a job.
enum Served {
    Answer(Result<Answer, BrepFailure>),
    /// A Background job gave way to a job of a higher class: the steps it finished are kept.
    GaveWay,
}

fn cancelled(step: Option<Key>) -> BrepFailure {
    BrepFailure { step, lost: None, message: BrepError::Cancelled.to_string() }
}

thread_local! {
    /// The worker's CPU permit while it runs a job, and when it last checked in with it.
    static PERMIT: Cell<Option<(u32, Instant)>> = const { Cell::new(None) };
    /// A Background attempt signals only its own token when a preview is waiting.
    static GIVES_WAY: RefCell<Option<(Arc<Shared>, CancelToken)>> = const { RefCell::new(None) };
}

/// A permit of the CPU budget at a job's class, held while the worker runs the job.
struct Permit;

impl Permit {
    fn admit(class: u8, shared: &Arc<Shared>, attempt: &CancelToken) -> Permit {
        makepad_cpu_budget::set_thread_class(class);
        let permit = makepad_cpu_budget::admit(class, makepad_cpu_budget::APP, "B-rep");
        PERMIT.with(|p| p.set(Some((permit, Instant::now()))));
        GIVES_WAY.with(|g| *g.borrow_mut() = (class >= makepad_cpu_budget::BACKGROUND).then(|| (shared.clone(), attempt.clone())));
        Permit
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        GIVES_WAY.with(|g| g.borrow_mut().take());
        if let Some((permit, _)) = PERMIT.with(Cell::take) {
            makepad_cpu_budget::release(permit);
        }
    }
}

/// The worker's checkpoint, between steps and from inside the kernel: a Background job gives way
/// to a job of a higher class sent meanwhile. The observer runs before the kernel reads its
/// token, so the same poll returns the stop. Otherwise the CPU permit can yield as usual.
fn checkpoint() {
    if GIVES_WAY.with(|g| {
        if let Some((shared, attempt)) = g.borrow().as_ref() {
            if shared.ahead.load(Ordering::Acquire) > 0 {
                attempt.cancel();
                return true;
            }
        }
        false
    }) {
        return;
    }
    PERMIT.with(|p| {
        if let Some((permit, at)) = p.get() {
            if makepad_cpu_budget::should_yield(permit) || at.elapsed() >= CHECKPOINT_EVERY {
                p.set(Some((makepad_cpu_budget::checkpoint(permit, 0, ""), Instant::now())));
            }
        }
    });
}

/// The meshes the worker keeps, by body and chord: each with the face (as the body lists its
/// faces) of every triangle, and when it was last used.
type Meshes = HashMap<(BodyKey, u64), (Arc<TriMesh>, Arc<Vec<u32>>, u64)>;

/// How far a kept body is trusted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Trust {
    /// No gate fired in its whole ancestry: it is the Exact body.
    Exact,
    /// A Fast body that passed the full check.
    Checked,
    /// A Fast body not yet checked.
    Unchecked,
}

/// What the full check said of a kept body, once something asked for its geometry.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Valid,
    /// It fails, and so does the Exact build of its chain. Handed out with a note.
    Flawed,
}

enum StepBuild {
    /// An identity, an Exact step, or a single-step retry already has its trust.
    Body(Rc<Body>, Trust, Option<Verdict>),
    /// A Fast step's trust depends on these hits and its inputs.
    Fast(Rc<Body>, [u64; 4]),
    /// The Exact prefix retry has already kept this step.
    Rebuilt,
}

/// A step the worker keeps.
struct Kept {
    /// Shared with identity placements. Kernel work that changes a body takes a private copy.
    body: Rc<Body>,
    weight: usize,
    trust: Trust,
    verdict: Option<Verdict>,
    used: u64,
    bounds: Option<([f64; 3], [f64; 3])>,
    measure: Option<BrepMeasure>,
    centroid: Option<P3>,
    entities: Option<(Vec<BrepEntity>, Vec<BrepEntity>)>,
    /// Its faces' names in the body's face order, once something asked ([`Worker::names_of`]).
    names: Option<Arc<Vec<Names>>>,
}

struct Worker {
    shared: Arc<Shared>,
    fast: Shortcuts,
    /// Neighbourhoods proved clean by full hand-out checks on proofs-on kernels.
    clean: CheckMemo,
    #[cfg(test)]
    keep_bytes: usize,
    #[cfg(test)]
    keep_trim_caches: bool,
    #[cfg(test)]
    steps_built: usize,
    #[cfg(test)]
    last_fast_hits: [u64; 4],
    #[cfg(test)]
    hand_out_checks: usize,
    #[cfg(test)]
    full_checks: usize,
    #[cfg(test)]
    fail_check: Option<Key>,
    #[cfg(test)]
    fail_fast_step: Option<Key>,
    /// The step being built: a failure belongs to it.
    failing: Option<Key>,
    /// The kernel of the step or read under way, renewed for each.
    kernel: Kernel,
    /// Copies of inputs the step being built took: each its own key domain.
    serial: u64,
    bodies: HashMap<BodyKey, Kept>,
    /// Sum of the weights of distinct allocations in `bodies`. Only kept keys own references between steps.
    body_bytes: usize,
    over_alone: bool,
    meshes: Meshes,
    clock: u64,
    /// The names of the first input of the step being built, when its selection names faces.
    input_names: Option<Arc<Vec<Names>>>,
    /// Outermost boolean step key on the first input's spine, for `{seam: true}` selection.
    input_seam_origin: Option<Key>,
    /// What the written selections of the step being built took.
    taken: Vec<BrepTaken>,
    /// What the step being built noted.
    note: Option<StepNote>,
    /// Precomputed face names produced alongside a reordered replay (stored into `Kept.names`
    /// so `names_of` never has to guess names from the non-reordered graph).
    built_names: Option<Arc<Vec<Names>>>,
}

/// The body's entity for each of a copy's: `copy` and `body` list them in the same order.
fn as_listed<T: Copy + Eq + std::hash::Hash>(copy: Vec<T>, body: Vec<T>) -> Result<impl Fn(T) -> Result<T, BrepError>, BrepError> {
    if copy.len() != body.len() {
        return Err(BrepError::Kernel("a copy lists other entities than its body".into()));
    }
    let of: HashMap<T, T> = copy.into_iter().zip(body).collect();
    Ok(move |id| of.get(&id).copied().ok_or_else(|| BrepError::Kernel("an entity the copy does not list".into())))
}

/// Body `body`'s mesh within `chord`, from `copy` (a copy of it), with the face of each
/// triangle as the body lists its faces.
fn mesh_of(k: &Kernel, copy: &mut Body, body: &Body, chord: f64) -> Result<(Arc<TriMesh>, Arc<Vec<u32>>), BrepError> {
    let t = tessellate(k, copy, &TessOptions { chord, ..TessOptions::default() })?;
    let listed = brep::p1::faces(copy, None)?;
    let face = as_listed(listed.clone(), brep::p1::faces(body, None)?)?;
    let of: HashMap<u32, u32> = listed.into_iter().map(|f| Ok((f.index() as u32, face(f)?.index() as u32))).collect::<Result<_, BrepError>>()?;
    let tri_face = t.tri_face.iter().map(|f| of.get(f).copied().unwrap_or(u32::MAX)).collect();
    Ok((Arc::new(t.mesh), Arc::new(tri_face)))
}

/// Body `body`'s (edges, faces) from `copy` (a copy of it), named as the body names them (`names`:
/// its faces' names in its face order, when they could be worked out).
fn entities_of(k: &Kernel, copy: &mut Body, body: &Body, names: Option<&Vec<Names>>) -> Result<(Vec<BrepEntity>, Vec<BrepEntity>), BrepError> {
    // The copy numbers its edges and faces afresh, and lists them in the body's order.
    let edge = as_listed(brep::p1::edges(copy, None)?, brep::p1::edges(body, None)?)?;
    let face = as_listed(brep::p1::faces(copy, None)?, brep::p1::faces(body, None)?)?;
    let edges = query::edges(k, copy)?
        .into_iter()
        .map(|e| {
            let points = match e.shape {
                EdgeShape::Line => vec![e.start, e.end],
                _ => query::sampled(k, copy, e.id, query::OUTLINE)?.unwrap_or(e.points),
            };
            Ok(BrepEntity {
                id: edge(e.id)?.index(),
                kind: shape_name(e.shape),
                size: e.length,
                at: e.mid,
                normal: None,
                convex: e.convex,
                smooth: e.smooth,
                radius: e.radius,
                names: Vec::new(),
                faces: names::edge_faces(copy, e.id)?.into_iter().map(|f| face(f).map(|f| f.index())).collect::<Result<_, _>>()?,
                points,
            })
        })
        .collect::<Result<Vec<BrepEntity>, BrepError>>()?;
    let face_order = names::faces_of(copy)?;
    let named = |f: FaceId| -> Vec<FaceName> {
        match (names, face_order.iter().position(|g| *g == f)) {
            (Some(n), Some(i)) => n.get(i).map(|s| s.iter().cloned().collect()).unwrap_or_default(),
            _ => Vec::new(),
        }
    };
    let faces = query::faces_with_accuracy(k, copy, 1e-4)?
        .into_iter()
        .map(|f| Ok(BrepEntity { id: face(f.id)?.index(), kind: f.kind, size: f.area, at: f.centroid, normal: f.normal, convex: false, smooth: false, radius: None, names: named(f.id), faces: Vec::new(), points: Vec::new() }))
        .collect::<Result<Vec<BrepEntity>, BrepError>>()?;
    Ok((edges, faces))
}

/// What of body `key` is at `p`: the face of the nearest triangle of its meshes, and the sharp
/// edge within `reach` nearest it (`edges`, `faces`: its entities) with its bevel/tangent chain.
/// A smooth edge shows no line, so the face is what is there.
fn at(meshes: &Meshes, key: &BodyKey, edges: &[BrepEntity], faces: &[BrepEntity], p: [f64; 3], reach: f64) -> BrepAt {
    let found = meshes.iter().filter(|((k, _), _)| k == key).filter_map(|(_, (mesh, faces, _))| query::nearest_face(mesh, faces, p)).filter(|(f, _)| *f != u32::MAX).min_by(|a, b| a.1.total_cmp(&b.1));
    let edge = edges.iter().filter(|e| !e.smooth).map(|e| (e.id, names::polyline_distance(&e.points, p))).filter(|(_, d)| *d <= reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id);
    let chain = match edge {
        Some(e) => {
            let sampled: Vec<_> = edges
                .iter()
                .filter(|e| !e.smooth)
                .map(|e| {
                    let fnames: Vec<Vec<&makepad_csg_graph::edges::FaceName>> = e
                        .faces
                        .iter()
                        .filter_map(|fid| faces.iter().find(|f| f.id == *fid))
                        .map(|f| f.names.iter().collect())
                        .collect();
                    (e.id, &e.points[..], fnames)
                })
                .collect();
            names::bevel_chain(&sampled, &[e])
        }
        None => Vec::new(),
    };
    BrepAt { face: found.map(|f| f.0), off: found.map_or(f64::MAX, |f| f.1), edge, chain }
}

/// A step's kernel draws from its key: the same step draws the same.
fn seed(key: &Key) -> u64 {
    let mut word = [0u8; 8];
    word.copy_from_slice(&key[..8]);
    u64::from_le_bytes(word)
}

impl Worker {
    fn new(shared: Arc<Shared>) -> Worker {
        Worker {
            shared,
            fast: Shortcuts::FAST,
            clean: CheckMemo::default(),
            #[cfg(test)]
            keep_bytes: KEEP_BODY_BYTES,
            #[cfg(test)]
            keep_trim_caches: false,
            #[cfg(test)]
            steps_built: 0,
            #[cfg(test)]
            last_fast_hits: [0; 4],
            #[cfg(test)]
            hand_out_checks: 0,
            #[cfg(test)]
            full_checks: 0,
            #[cfg(test)]
            fail_check: None,
            #[cfg(test)]
            fail_fast_step: None,
            failing: None, kernel: ops::new_kernel(Modelling::Exact), serial: 0,
            bodies: HashMap::new(), body_bytes: 0, over_alone: false, meshes: HashMap::new(), clock: 0,
            input_names: None, input_seam_origin: None, taken: Vec::new(), note: None, built_names: None,
        }
    }

    #[cfg(test)]
    fn audit(&self) {
        let mut distinct = HashSet::new();
        let mut bytes = 0;
        for (key, kept) in &self.bodies {
            if distinct.insert(Rc::as_ptr(&kept.body)) {
                bytes += kept.weight;
            }
            for (id, face) in kept.body.faces().iter() {
                if let Some(surface) = &face.surface {
                    assert!(!surface.has_trim_cache() || surface.trim_cache_in_use(),
                        "I1: kept body {key:?}, face {id:?} holds a stored trim cache");
                }
            }
        }
        assert_eq!(self.body_bytes, bytes, "I2: each distinct kept body contributes its weight once");
    }

    fn serve(&mut self, job: &mut Job) -> Served {
        self.failing = None;
        if job.cancel.is_cancelled() {
            return Served::Answer(Err(cancelled(None)));
        }
        let attempt = CancelToken::new();
        let cancel = attempt.either(&job.cancel);
        let _permit = Permit::admit(job.class, &self.shared, &attempt);
        // A call that failed or unwound leaves no half-made body: a step's body is kept once
        // it is whole, and the next step or read renews the kernel it left.
        let answer = makepad_jobs::with_current(job.job.clone(), || guarded(stack_size(), &cancel, Some(checkpoint), || {
            match &mut job.request {
                Request::Recipe(steps, want) => self.run(steps, want, &cancel, job.mode),
                Request::StepOut { bodies, file_name } => Ok(Answer::StepText(crate::step::write_step(bodies, file_name, &cancel))),
                Request::StepAssembly { parts, file_name, schema } => {
                    let mut placed = Vec::with_capacity(parts.len());
                    for part in parts.iter() {
                        cancel.check()?;
                        let Answer::Body(body) = self.run(&part.steps, &Want::Body, &cancel, job.mode)? else {
                            return Err(BrepError::Internal("unexpected body reply".into()));
                        };
                        self.failing = None;
                        placed.push(AssemblyPart { name: part.name.clone(), body: *body, transform: part.transform, color: part.color, layer: part.layer.clone() });
                    }
                    Ok(Answer::StepText(crate::step::write_step_assembly(&mut placed, file_name, *schema, &cancel)))
                }
                Request::Iges(text) => Ok(Answer::StepBodies(crate::iges::import_iges(text, &cancel))),
                Request::Step { text, tessellate } => {
                    let import = import_step(text, &cancel);
                    if *tessellate { import?.mesh(&cancel).map(Answer::StepMesh) } else { Ok(Answer::StepBodies(import)) }
                }
            }
        }));
        self.kernel.cancel = None;
        if job.cancel.is_cancelled() {
            return Served::Answer(Err(cancelled(self.failing)));
        }
        if attempt.is_cancelled() {
            return Served::GaveWay;
        }
        Served::Answer(answer.map_err(|e| BrepFailure { step: self.failing, lost: match &e { BrepError::Lost { index, .. } => Some(*index), _ => None }, message: e.to_string() }))
    }

    /// Walk the inputs backwards. Each pending key needs its body, and may also need its face
    /// names. A kept body stops the body walk; kept names stop the names walk. Reaching even a
    /// named input keeps its body available for a combining step to copy.
    fn needed_steps(&self, steps: &[BrepStep], want: &Want, cancel: &CancelToken, mode: Modelling) -> Result<Vec<usize>, BrepError> {
        let Some(last) = steps.last() else { return Ok(Vec::new()) };
        let names = matches!(want, Want::Entities | Want::FaceMesh(..) | Want::At(..))
            && !self.bodies.get(&(last.key, mode)).is_some_and(|b| b.entities.is_some());
        let mut pending = HashMap::from([(last.key, names)]);
        let mut needed = Vec::new();
        for (index, step) in steps.iter().enumerate().rev() {
            cancel.check()?;
            let Some(names) = pending.remove(&step.key) else { continue };
            needed.push(index);
            let kept = self.bodies.get(&(step.key, mode));
            if names && !kept.is_some_and(|b| b.names.is_some()) {
                for input in &step.inputs {
                    pending.insert(*input, true);
                }
            } else if kept.is_none() {
                for input in &step.inputs {
                    pending.entry(*input).or_insert(false);
                }
            }
            if kept.is_none() && names_by(&step.op) {
                if let Some(first) = step.inputs.first() {
                    pending.insert(*first, true);
                }
            }
            if pending.is_empty() { break; }
        }
        Ok(needed)
    }

    /// Build in recipe order, touching the kept inputs at the boundary of the walk too.
    fn build_steps(&mut self, steps: &[BrepStep], want: &Want, cancel: &CancelToken, mode: Modelling) -> Result<(), BrepError> {
        let job = want.job();
        // A prefix retry can replace Fast bodies and their cached names. Plan the remaining
        // work against those replacements before the next step selects faces.
        'plan: loop {
            let needed = self.needed_steps(steps, want, cancel, mode)?;
            let mut total = 0usize;
            let mut kinds: HashMap<&'static str, (u32, u32)> = HashMap::new();
            if job.is_some() {
                for &index in &needed {
                    let step = &steps[index];
                    if !self.bodies.contains_key(&(step.key, mode)) {
                        if let Some(kind) = op_kind(&step.op) {
                            kinds.entry(kind).or_default().1 += 1;
                            total += 1;
                        }
                    }
                }
            }
            let mut built = 0usize;
            for index in needed.into_iter().rev() {
                let step = &steps[index];
                cancel.check()?;
                self.clock += 1;
                if let Some(b) = self.bodies.get_mut(&(step.key, mode)) {
                    b.used = self.clock;
                    continue;
                }
                if let (Some(job), Some(kind)) = (&job, op_kind(&step.op)) {
                    let count = kinds.entry(kind).or_default();
                    count.0 += 1;
                    let (i, n) = *count;
                    job.stage(kind, (n > 1).then_some((i, n)), Some(built as f32 / total.max(1) as f32));
                    built += 1;
                }
                self.failing = Some(step.key);
                self.taken.clear();
                self.note = None;
                self.built_names = None;
                let built_step = self.step_with_floor(&steps[..=index], step, cancel, mode)?;
                self.input_names = None;
                let (body, trust, verdict) = match built_step {
                    StepBuild::Body(body, trust, verdict) => (body, trust, verdict),
                    StepBuild::Fast(body, counts) => {
                        #[cfg(test)]
                        { self.last_fast_hits = counts; }
                        let exact = counts == [0; 4] && step.inputs.iter()
                            .all(|key| self.bodies.get(&(*key, mode)).is_some_and(|b| b.trust == Trust::Exact));
                        (body, if exact { Trust::Exact } else { Trust::Unchecked }, None)
                    }
                    StepBuild::Rebuilt => {
                        self.failing = None;
                        continue 'plan;
                    }
                };
                let distinct = Rc::strong_count(&body) == 1;
                cancel.check()?;
                #[cfg(test)]
                let shed = distinct && !self.keep_trim_caches;
                #[cfg(not(test))]
                let shed = distinct;
                if shed {
                    query::shed_trim_caches(&body);
                }
                let weight = if distinct {
                    let weight = query::weight(&body);
                    self.body_bytes += weight;
                    weight
                } else {
                    // An identity placement shares its input's allocation.
                    self.bodies[&(step.inputs[0], mode)].weight
                };
                // A displayed mesh can outlive its body. Keep its measure through eviction,
                // until a Fast rebuild of the key can take a different (repaired) input.
                if mode == Modelling::Fast {
                    self.shared.forget_measure((step.key, mode));
                }
                self.bodies.insert((step.key, mode), Kept { body, weight, trust, verdict, used: self.clock, bounds: None, measure: None, centroid: None, entities: None, names: self.built_names.take() });
                #[cfg(test)]
                { self.steps_built += 1; }
                let flaw = mode == Modelling::Fast && verdict == Some(Verdict::Flawed);
                if let Some(note) = self.note.take().or(flaw.then_some(StepNote::FailsFullCheck)) {
                    self.shared.note((step.key, mode), Some(note));
                }
                self.shared.held().insert((step.key, mode), std::mem::take(&mut self.taken));
                self.failing = None;
            }
            return Ok(());
        }
    }

    /// Build the recipe and validate Fast geometry before handing it out, including cached replies.
    fn run(&mut self, steps: &[BrepStep], want: &Want, cancel: &CancelToken, mode: Modelling) -> Result<Answer, BrepError> {
        let Some(last) = steps.last() else { return Err(BrepError::Input("an empty recipe".into())) };
        let last_key = (last.key, mode);
        cancel.check()?;
        let was_kept = if let Some(kept) = self.bodies.get_mut(&last_key) {
            self.clock += 1;
            kept.used = self.clock;
            true
        } else {
            self.build_steps(steps, want, cancel, mode)?;
            false
        };
        let repaired = mode == Modelling::Fast && want.hands_out() && self.hand_out(steps, last, cancel)?;
        let job = want.job();
        // Cached entities (also used by point picks) need no names walk. On a miss, a kept
        // or just-repaired answer may still need ancestors for its face names.
        let entity_names = match want {
            Want::Entities | Want::FaceMesh(..) | Want::At(..) if self.bodies[&last_key].entities.is_none() => {
                if (was_kept || repaired) && self.bodies[&last_key].names.is_none() {
                    self.build_steps(steps, want, cancel, mode)?;
                }
                match caught(|| self.names_of(steps, &last.key, cancel, mode)) {
                    Ok(names) => Some(names),
                    Err(BrepError::Cancelled) => return Err(BrepError::Cancelled),
                    Err(e) => {
                        eprintln!("[brep] the faces' names: {e}; the entities are listed without them");
                        None
                    }
                }
            }
            _ => None,
        };
        #[cfg(not(test))]
        let budget = KEEP_BODY_BYTES;
        #[cfg(test)]
        let budget = self.keep_bytes;
        if self.body_bytes > budget {
            let committed = self.shared.committed().clone();
            let mut warned = false;
            let mb = |bytes: usize| bytes as f64 / 1_000_000.0;
            while self.body_bytes > budget {
                let oldest = self.bodies.iter()
                    .filter(|(key, _)| *key != &last_key)
                    .min_by_key(|(key, kept)| (committed.keys.contains(*key), Some(key.1) == committed.mode, kept.used));
                let Some((&key, kept)) = oldest else { break };
                if !warned && committed.keys.contains(&key) {
                    eprintln!("[brep] the committed build and current answer are estimated at {} MB, over the {} MB body budget; evicting committed steps",
                        mb(self.body_bytes), mb(budget));
                    warned = true;
                }
                if Rc::strong_count(&kept.body) == 1 {
                    self.body_bytes -= kept.weight;
                }
                // Rebuilding a Fast key after eviction can now start from repaired ancestors.
                // Its cached mesh must describe the same allocation as its measures and picks.
                if key.1 == Modelling::Fast {
                    self.meshes.retain(|(body_key, _), _| *body_key != key);
                }
                self.bodies.remove(&key);
                self.shared.held().remove(&key);
            }
            let over_alone = self.body_bytes > budget;
            if over_alone && !self.over_alone {
                eprintln!("[brep] the current answer alone is estimated at {} MB, over the {} MB body budget; kept",
                    mb(self.body_bytes), mb(budget));
            }
            self.over_alone = over_alone;
        } else {
            self.over_alone = false;
        }
        let Worker { kernel, bodies, meshes, clock, .. } = self;
        let kept = bodies.get_mut(&last_key).ok_or_else(|| BrepError::Input("a recipe's body is gone".into()))?;
        let meshed = |meshes: &Meshes| meshes.keys().any(|(k, _)| *k == last_key);
        match want {
            Want::Body => {}
            Want::Mesh(chord) | Want::DraftMesh(chord) => {
                if let Some(m) = meshes.get_mut(&(last_key, chord.to_bits())) {
                    m.2 = *clock;
                    return Ok(Answer::Mesh(m.0.clone()));
                }
            }
            Want::Bounds => {
                if let Some((min, max)) = kept.bounds {
                    return Ok(Answer::Bounds(min, max));
                }
            }
            Want::Measure => {
                if let Some(m) = kept.measure {
                    Shared::recent(&self.shared.measures, last_key, Some(m));
                    return Ok(Answer::Measure(m));
                }
            }
            Want::Centroid => {
                if let Some(p) = kept.centroid {
                    return Ok(Answer::Centroid(p));
                }
            }
            Want::Entities => {
                if let Some((e, f)) = &kept.entities {
                    return Ok(Answer::Entities(e.clone(), f.clone()));
                }
            }
            Want::FaceMesh(chord) => {
                if let (Some((_, faces)), Some(m)) = (&kept.entities, meshes.get_mut(&(last_key, chord.to_bits()))) {
                    m.2 = *clock;
                    return Ok(Answer::FaceMesh(m.0.clone(), m.1.clone(), faces.clone()));
                }
            }
            Want::CachedFaceMesh => {
                if let Some((_, m)) = meshes
                    .iter_mut()
                    .filter(|((k, _), _)| *k == last_key)
                    .min_by(|((_, a), _), ((_, b), _)| f64::from_bits(*a).total_cmp(&f64::from_bits(*b)))
                {
                    m.2 = *clock;
                    return Ok(Answer::FaceMesh(m.0.clone(), m.1.clone(), Vec::new()));
                }
            }
            Want::At(p, reach) => {
                if let (Some((edges, faces)), true) = (&kept.entities, meshed(meshes)) {
                    return Ok(Answer::At(at(meshes, &last_key, edges, faces, *p, *reach)));
                }
            }
        }
        cancel.check()?;
        // A read of its own, like a step: what it works out reaches no other.
        *kernel = ops::renewed(kernel, seed(&last.key), mode);
        let mut owned = ops::copy_body(kernel, &kept.body, 1)?;
        let copy = &mut owned;
        let k = &*kernel;
        let keep = |meshes: &mut Meshes, chord: f64, mesh: (Arc<TriMesh>, Arc<Vec<u32>>)| {
            cancel.check()?;
            meshes.insert((last_key, chord.to_bits()), (mesh.0, mesh.1, *clock));
            while meshes.len() > KEEP_MESHES {
                let oldest = meshes.iter().min_by_key(|(_, (_, _, used))| *used).map(|(k, _)| *k);
                if let Some(k) = oldest {
                    meshes.remove(&k);
                }
            }
            Ok::<(), BrepError>(())
        };
        let answer = match want {
            Want::Body => Answer::Body(Box::new(owned)),
            Want::Mesh(chord) | Want::DraftMesh(chord) => {
                if let Some(job) = &job {
                    job.stage("meshing", None, None);
                }
                let mesh = mesh_of(k, copy, &kept.body, *chord)?;
                let out = mesh.0.clone();
                keep(meshes, *chord, mesh)?;
                Answer::Mesh(out)
            }
            Want::Bounds => {
                let (min, max) = query::bounds(k, copy)?;
                cancel.check()?;
                kept.bounds = Some((min, max));
                Answer::Bounds(min, max)
            }
            Want::Measure => {
                if let Some(job) = &job {
                    job.stage("measuring", None, None);
                }
                let m = query::measure(k, copy)?;
                let m = BrepMeasure { volume: m.volume, area: m.area, min: m.min, max: m.max, faces: m.faces, edges: m.edges };
                cancel.check()?;
                kept.measure = Some(m);
                Shared::recent(&self.shared.measures, last_key, Some(m));
                Answer::Measure(m)
            }
            Want::Centroid => {
                if let Some(job) = &job {
                    job.stage("measuring", None, None);
                }
                let p = query::centroid(k, copy)?;
                cancel.check()?;
                kept.centroid = Some(p);
                Answer::Centroid(p)
            }
            Want::Entities => {
                let (edges, faces) = entities_of(k, copy, &kept.body, entity_names.as_deref())?;
                cancel.check()?;
                kept.entities = Some((edges.clone(), faces.clone()));
                Answer::Entities(edges, faces)
            }
            Want::FaceMesh(chord) => {
                if kept.entities.is_none() {
                    let entities = entities_of(k, copy, &kept.body, entity_names.as_deref())?;
                    cancel.check()?;
                    kept.entities = Some(entities);
                }
                // The mesh the view shows at this chord when there is one: no second tessellation.
                let mesh = match meshes.get_mut(&(last_key, chord.to_bits())) {
                    Some(m) => {
                        m.2 = *clock;
                        (m.0.clone(), m.1.clone())
                    }
                    None => {
                        if let Some(job) = &job {
                            job.stage("meshing", None, None);
                        }
                        let mesh = mesh_of(k, copy, &kept.body, *chord)?;
                        keep(meshes, *chord, mesh.clone())?;
                        mesh
                    }
                };
                let faces = kept.entities.as_ref().map(|e| e.1.clone()).unwrap_or_default();
                Answer::FaceMesh(mesh.0, mesh.1, faces)
            }
            Want::CachedFaceMesh => {
                if let Some(job) = &job {
                    job.stage("meshing", None, None);
                }
                let mesh = mesh_of(k, copy, &kept.body, AT_CHORD)?;
                keep(meshes, AT_CHORD, mesh.clone())?;
                Answer::FaceMesh(mesh.0, mesh.1, Vec::new())
            }
            Want::At(p, reach) => {
                if kept.entities.is_none() {
                    let entities = entities_of(k, copy, &kept.body, entity_names.as_deref())?;
                    cancel.check()?;
                    kept.entities = Some(entities);
                }
                // A point is found on a mesh of the body: the one the view shows when there is one.
                if !meshed(meshes) {
                    let mesh = mesh_of(k, copy, &kept.body, AT_CHORD)?;
                    keep(meshes, AT_CHORD, mesh)?;
                }
                let (edges, faces) = kept.entities.as_ref().map(|e| (&e.0[..], &e.1[..])).unwrap_or((&[], &[]));
                Answer::At(at(meshes, &last_key, edges, faces, *p, *reach))
            }
        };
        Ok(answer)
    }

    /// Only the last body leaves the worker. Return whether a retry replaced it.
    fn hand_out(&mut self, steps: &[BrepStep], last: &BrepStep, cancel: &CancelToken) -> Result<bool, BrepError> {
        let fast = (last.key, Modelling::Fast);
        let kept = &self.bodies[&fast];
        if kept.verdict.is_some() || kept.trust != Trust::Unchecked {
            return Ok(false);
        }
        self.failing = Some(last.key);
        #[cfg(test)]
        { self.hand_out_checks += 1; }
        let op = op_name(&last.op);
        let repaired = if let Err(error) = self.full_check(fast, op) {
            let (why, panicked) = self.start_fallback(error)?;
            if let Err(error) = self.build_steps(steps, &Want::Body, cancel, Modelling::Exact) {
                eprintln!("[brep] {op}: failed in Fast and with proofs on");
                return Err(error);
            }
            self.failing = Some(last.key);
            cancel.check()?;
            let exact = (last.key, Modelling::Exact);
            let (verdict, why) = match self.bodies[&exact].verdict {
                Some(verdict) => (verdict, why),
                None => match self.full_check(exact, op) {
                    Ok(()) => (Verdict::Valid, why),
                    Err(BrepError::Kernel(why) | BrepError::Internal(why)) => (Verdict::Flawed, why),
                    Err(error) => return Err(error),
                },
            };
            // Publish the verdict and the aliases together, after the cancellable check.
            cancel.check()?;
            self.bodies.get_mut(&exact).unwrap().verdict = Some(verdict);
            self.alias_exact_chain(steps);
            if verdict == Verdict::Flawed {
                self.shared.flawed.fetch_add(1, Ordering::Relaxed);
                let why = why.strip_prefix("Fast built an invalid body: ").unwrap_or(&why);
                eprintln!("[brep] {op}: fails the full check in Fast and with proofs on: {why}; handed out as built");
            } else if panicked {
                eprintln!("[brep] {op}: Fast panicked: {why}; built its chain with proofs on");
            } else {
                eprintln!("[brep] {op}: Fast gave {why}; built its chain with proofs on");
            }
            true
        } else {
            let checked_ptr = {
                let kept = self.bodies.get_mut(&fast).unwrap();
                kept.trust = Trust::Checked;
                kept.verdict = Some(Verdict::Valid);
                Rc::as_ptr(&kept.body)
            };
            // Identity placements share the exact same `Rc<Body>` as their input; propagate
            // `Checked` back through them so downstream blends on the underlying body (such as
            // `merged_body` after `merged_done = place(merged_body, {})` passed Level 2) do not
            // re-trigger full Exact ancestor rebuilds on clean geometric refusals.
            let mut cur = last;
            while identity_place(&cur.op) {
                let Some(prev_key) = cur.inputs.first() else { break };
                let prev_fast = (*prev_key, Modelling::Fast);
                if let Some(prev) = self.bodies.get_mut(&prev_fast) {
                    if Rc::as_ptr(&prev.body) == checked_ptr && prev.trust == Trust::Unchecked {
                        prev.trust = Trust::Checked;
                        prev.verdict = Some(Verdict::Valid);
                    }
                }
                let Some(next) = steps.iter().find(|s| s.key == *prev_key) else { break };
                cur = next;
            }
            false
        };
        self.failing = None;
        Ok(repaired)
    }

    fn full_check(&mut self, key: BodyKey, op: &'static str) -> Result<(), BrepError> {
        #[cfg(test)]
        { self.full_checks += 1; }
        caught(|| {
            // Take it before renewal so an unwind anywhere in the check leaves the next check cold.
            let clean = std::mem::take(&mut self.clean);
            let mut k = ops::renewed(&self.kernel, seed(&key.0), Modelling::Exact);
            *k.check_memo.get_mut() = clean;
            let result = ops::check_valid(&mut k, &self.bodies[&key].body, op);
            self.clean = k.check_memo.take();
            result?;
            #[cfg(test)]
            if self.fail_check == Some(key.0) {
                return Err(BrepError::Kernel("test full check failed".into()));
            }
            Ok(())
        })
    }

    /// A Fast entry is replaced only by an Exact body the engine holds. The retry built every
    /// step from the last down to a kept Exact body; a step above that keeps its Fast entry
    /// until something needs it proved.
    fn alias_exact_chain(&mut self, steps: &[BrepStep]) {
        for (index, step) in steps.iter().enumerate() {
            let fast = (step.key, Modelling::Fast);
            let exact = (step.key, Modelling::Exact);
            let proved = if index + 1 == steps.len() {
                &self.bodies[&exact]
            } else if let Some(proved) = self.bodies.get(&exact) {
                proved
            } else {
                continue;
            };
            if self.bodies.get(&fast).is_some_and(|b| b.trust != Trust::Unchecked) {
                continue;
            }
            let verdict = proved.verdict;
            let alias = Kept { body: Rc::clone(&proved.body), weight: proved.weight, trust: Trust::Exact, verdict, used: proved.used,
                names: proved.names.clone(), bounds: None, measure: None, centroid: None, entities: None };
            self.shared.forget_measure(fast);
            self.meshes.retain(|(body_key, _), _| *body_key != fast);
            if let Some(old) = self.bodies.insert(fast, alias) {
                if Rc::strong_count(&old.body) == 1 {
                    self.body_bytes -= old.weight;
                }
            }
            let mut held = self.shared.held();
            let taken = held[&exact].clone();
            held.insert(fast, taken);
            drop(held);
            if let Some(note) = self.shared.note(exact, None) {
                self.shared.note(fast, Some(note));
            } else if verdict == Some(Verdict::Flawed) {
                if self.shared.note(fast, None).is_none() {
                    self.shared.note(fast, Some(StepNote::FailsFullCheck));
                }
            } else {
                self.shared.notes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0.remove(&fast);
            }
        }
    }

    /// The names of a kept step's faces, in its body's face order (`steps`: the recipe it is in).
    /// Built once and kept with the body, on a kernel of their own: never the one a step is
    /// being built in, whose input copies live there. The bodies on this walk stay until hand-out.
    fn names_of(&mut self, steps: &[BrepStep], key: &Key, cancel: &CancelToken, mode: Modelling) -> Result<Arc<Vec<Names>>, BrepError> {
        cancel.check()?;
        if let Some(n) = self.bodies.get(&(*key, mode)).and_then(|k| k.names.clone()) {
            return Ok(n);
        }
        let step = steps.iter().find(|s| s.key == *key).ok_or_else(|| BrepError::Input("names: a step outside its recipe".into()))?;
        let in_names: Vec<Arc<Vec<Names>>> = step.inputs.iter().map(|i| self.names_of(steps, i, cancel, mode)).collect::<Result<_, _>>()?;
        cancel.check()?;
        let body = |key: &Key| {
            self.bodies.get(&(*key, mode)).map(|k| k.body.as_ref()).ok_or_else(|| BrepError::Input("names: a step's body is gone".into()))
        };
        let mut k = ops::renewed(&self.kernel, seed(key), mode);
        let mut out = ops::copy_body(&mut k, body(key)?, 1)?;
        let names = match &step.op {
            BrepOp::Box { .. } | BrepOp::Sphere { .. } | BrepOp::Cylinder { .. } | BrepOp::Torus { .. } | BrepOp::Extrude { .. } | BrepOp::Revolve { .. } | BrepOp::Sweep { .. } | BrepOp::Loft { .. } | BrepOp::Text { .. } => {
                names::classify(&k, &mut out, *key, &step.op)?
            }
            _ if text_bevel_plan(steps, step).is_some() => {
                let plan = text_bevel_plan(steps, step).unwrap();
                names::classify(&k, &mut out, *key, plan.text_op)?
            }
            // The faces keep their order and names. The placement also names its input's own roles
            // and any unambiguous ancestor roles (stopping before multi-operand booleans on
            // identity placements so sharp/zero-bevel wrappers never steal operand names).
            BrepOp::Place { .. } | BrepOp::Mirror { keep: false, .. } => {
                let input = in_names.first().ok_or_else(|| BrepError::Input("names: a step without its input".into()))?;
                if names::faces_of(&out)?.len() != input.len() {
                    return Err(BrepError::Kernel("names: a moved body lists other faces than its input".into()));
                }
                promote_placed_names(steps, step, input, *key)
            }
            op => {
                let mut inputs = Vec::new();
                let mut lists: Vec<Vec<Names>> = Vec::new();
                for (n, i) in step.inputs.iter().enumerate() {
                    inputs.push(ops::copy_body(&mut k, body(i)?, 2 + n as u64)?);
                    lists.push((*in_names[n]).clone());
                }
                let picked: Vec<names::Picked>;
                let picked_verts: Vec<names::PickedVertex>;
                let mut rec = names::Step {
                    key: *key,
                    offset: 0.0,
                    shell: 0.0,
                    blend: None,
                    vertex_bevel: None,
                    boolean: matches!(op, BrepOp::Boolean { .. }) && step.inputs.len() >= 2,
                };
                match op {
                    // The image keeps the original's names: both sides answer them.
                    BrepOp::Mirror { plane, center, .. } => {
                        let mut image = ops::copy_body(&mut k, body(&step.inputs[0])?, 2 + step.inputs.len() as u64)?;
                        ops::mirrored(&mut k, &mut image, *center, mirror_normal(*plane))?;
                        inputs.push(image);
                        lists.push((*in_names[0]).clone());
                    }
                    BrepOp::Fillet { radius: size, edges, .. } | BrepOp::Chamfer { size, edges } => {
                        let seam_origin = step.inputs.first().and_then(|&k| outermost_boolean_key(steps, k));
                        let ids = select_edges(&k, &mut inputs[0], edges, Some(&lists[0]), seam_origin, &mut Vec::new())?;
                        picked = names::picked(&k, &mut inputs[0], &lists[0], &ids)?;
                        rec.blend = Some((&picked[..], *size, matches!(op, BrepOp::Fillet { .. })));
                    }
                    BrepOp::BevelVertex { vertices, .. } => {
                        let corners = select_vertices(&k, &mut inputs[0], vertices, Some(&lists[0]), None)?;
                        picked_verts = corners
                            .into_iter()
                            .map(|c| names::PickedVertex {
                                at: c.at,
                                faces: c
                                    .face_indices
                                    .iter()
                                    .filter_map(|&fi| lists[0].get(fi).cloned())
                                    .collect(),
                            })
                            .collect();
                        rec.vertex_bevel = Some(&picked_verts[..]);
                    }
                    BrepOp::Shell { thickness, .. } => rec.shell = *thickness,
                    BrepOp::Offset { distance } => rec.offset = *distance,
                    // The moved face lies on its prism's far cap: the cap carries the pulled
                    // face's names; the prism's sides are the pull's own and go unnamed (where
                    // they lie on a face beside it, that face's names hold).
                    BrepOp::Pull { face, by } => {
                        let found = names::faces_named(&lists[0], face);
                        let order = names::faces_of(&inputs[0])?;
                        let faces: Vec<FaceId> = found.iter().map(|i| order[*i]).collect();
                        let pulled: Names = found.iter().flat_map(|i| lists[0][*i].iter().cloned()).collect();
                        let prisms = ops::pull_prisms(&mut k, &mut inputs[0], &faces, *by)?;
                        for (mut prism, shape) in prisms {
                            let names = match shape {
                                ops::PullShape::Flat { normal, on } => names::pull_caps(&k, &mut prism, normal, on, *by, &pulled)?,
                                ops::PullShape::Radial { c0, axis, length, r0_target, r1_target, .. } => {
                                    names::pull_radial_caps(&k, &mut prism, c0, axis, length, r0_target, r1_target, &pulled)?
                                }
                            };
                            lists.push(names);
                            inputs.push(prism);
                        }
                    }
                    BrepOp::TransformFace { .. } => {}
                    BrepOp::Hole { diameter, depth, at, dir, on, .. } => {
                        let (points, axis) = hole_starts(&k, &mut inputs[0], Some(&lists[0]), on.as_ref(), at, *dir, None)?;
                        let shafts = ops::hole_cutters(&mut k, &inputs[0], HoleKind::Simple, *diameter, *depth, &points, axis)?;
                        for mut shaft in shafts {
                            lists.push(names::hole_faces(&k, &mut shaft, *key, axis, depth.is_some())?);
                            inputs.push(shaft);
                        }
                    }
                    // The cut's faces lie on the slab's face on the plane: the slab's names, `cut`.
                    // A pin's faces, and a hole's, are the split's own and go unnamed.
                    BrepOp::Split { center, normal, pins, .. } => {
                        let plan = split_plan(&mut k, body(&step.inputs[0])?, 2 + step.inputs.len() as u64, *center, *normal, pins)?;
                        let slab = split_slab(&mut k, &plan)?;
                        let cut = Names::from([FaceName { origin: *key, role: Role::Named(Face::Cut) }]);
                        lists.push(vec![cut; names::faces_of(&slab)?.len()]);
                        inputs.push(slab);
                    }
                    _ => {}
                }
                let mut carried = names::carry(&k, &mut out, &mut inputs, &lists, &rec)?;
                if let BrepOp::TransformFace { face, translate, origin, axis, angle, scale, u, v } = op {
                    let found = names::faces_named(&lists[0], face);
                    let order = names::faces_of(&inputs[0])?;
                    let faces: Vec<FaceId> = found.iter().map(|i| order[*i]).collect();
                    if let Ok(moved) = ops::transform_face_surfaces(&mut k, &mut inputs[0], &faces, *translate, *origin, *axis, *angle, *scale, *u, *v) {
                        let out_faces = names::faces_of(&out)?;
                        for (orig_fid, surf) in moved {
                            let Some(orig_idx) = order.iter().position(|&id| id == orig_fid) else { continue };
                            let orig_names = &lists[0][orig_idx];
                            if orig_names.is_empty() {
                                continue;
                            }
                            for (oi, &of) in out_faces.iter().enumerate() {
                                if !carried[oi].is_empty() {
                                    continue;
                                }
                                let Ok(pt) = face_internal_point(&k, &mut out, of) else { continue };
                                let Ok(cp) = makepad_csg_brep::query::api_queries::surface_closest_point(&k, &surf, pt) else { continue };
                                if cp.closest.distance < 1e-2 {
                                    carried[oi].extend(orig_names.iter().cloned());
                                }
                            }
                        }
                    }
                }
                carried
            }
        };
        let names = Arc::new(names);
        cancel.check()?;
        if let Some(kept) = self.bodies.get_mut(&(*key, mode)) {
            kept.names = Some(names.clone());
        }
        Ok(names)
    }

    /// A private copy of an input, in a key domain of its own within the step.
    fn input(&mut self, k: &mut Kernel, key: &Key, mode: Modelling) -> Result<Body, BrepError> {
        self.serial += 1;
        let kept = self.bodies.get(&(*key, mode)).ok_or_else(|| BrepError::Input("a step's input is missing".into()))?;
        ops::copy_body(k, &kept.body, self.serial)
    }

    /// Return the Fast kernel's gate hits with its body. On a Fast failure retry the step
    /// on proved inputs, or rebuild and keep its Exact prefix if any input is unchecked.
    fn step_with_floor(&mut self, prefix: &[BrepStep], step: &BrepStep, cancel: &CancelToken, mode: Modelling) -> Result<StepBuild, BrepError> {
        let name = op_name(&step.op);
        let body = if identity_place(&step.op) {
            match step.inputs.first() {
                Some(key) => self.bodies.get(&(*key, mode))
                    .map(|kept| StepBuild::Body(Rc::clone(&kept.body), kept.trust, kept.verdict))
                    .ok_or_else(|| BrepError::Input("a step's input is missing".into())),
                None => Err(BrepError::Input("needs a body".into())),
            }
        } else {
            let seed = seed(&step.key);
            let chain = mode == Modelling::Fast && step.inputs.iter()
                .any(|key| self.bodies.get(&(*key, mode)).is_some_and(|b| b.trust == Trust::Unchecked));
            // Resolve names within the attempt too: a named selection can read an unchecked input.
            let prepare = |w: &mut Self| -> Result<(), BrepError> {
                w.input_names = match (names_by(&step.op), step.inputs.first()) {
                    (true, Some(input)) => Some(w.names_of(prefix, input, cancel, mode)?),
                    _ => None,
                };
                w.input_seam_origin = step.inputs.first().and_then(|&input| outermost_boolean_key(prefix, input));
                Ok(())
            };
            self.serial = 0;
            self.fast_or_exact(mode, name, chain, |w| {
                prepare(w)?;
                let mut k = ops::renewed(&w.kernel, seed, mode);
                if mode == Modelling::Exact {
                    let body = match w.build(&mut k, prefix, step, mode) {
                        Ok(body) => body,
                        Err(err) => match w.try_replay_around_pinched_fillet(prefix, step, cancel, mode, mode, err)? {
                            (body, _) => body,
                        },
                    };
                    return Ok(StepBuild::Body(Rc::new(body), Trust::Exact, None));
                }
                #[cfg(test)]
                if w.fail_fast_step == Some(step.key) {
                    return Err(BrepError::Kernel("test step refused in Fast".into()));
                }
                if w.fast != Shortcuts::FAST {
                    set_shortcuts(&mut k, w.fast);
                }
                let (body, gate_hits) = match w.build(&mut k, prefix, step, mode) {
                    Ok(body) => (body, hits(&k)),
                    Err(err) => {
                        match w.try_replay_around_pinched_fillet(prefix, step, cancel, mode, mode, err) {
                            Ok(replayed) => replayed,
                            // A clean geometric blend refusal where zero Fast boolean/trim/line/seam
                            // shortcuts fired will execute identically in Exact (`certify_fast` only emits
                            // `NotCertified`/`NotConverged` when true pointwise error already exceeds
                            // tolerance). Clean `NoRoom` refusals (rolling ball wider than a face or
                            // neighbour) are purely geometric even on Fast-built ancestors, so skip the
                            // redundant Exact chain rebuild; keep `!chain` for merge/trim/vertex refusals.
                            Err(BrepError::Kernel(msg))
                                if matches!(step.op, BrepOp::Fillet { .. } | BrepOp::Chamfer { .. } | BrepOp::BevelVertex { .. })
                                    && hits(&k) == [0; 4]
                                    && ops::is_blend_geometric_refusal(&msg) =>
                            {
                                return Err(BrepError::Input(msg));
                            }
                            Err(e) => return Err(e),
                        }
                    }
                };
                Ok(StepBuild::Fast(Rc::new(body), gate_hits))
            }, |w| {
                if chain {
                    return w.retry_unchecked_chain_exact(prefix, cancel);
                }
                prepare(w)?;
                let mut k = ops::renewed(&w.kernel, seed, Modelling::Exact);
                let body = match w.build(&mut k, prefix, step, mode) {
                    Ok(body) => body,
                    Err(err) => w.try_replay_around_pinched_fillet(prefix, step, cancel, Modelling::Exact, mode, err)?.0,
                };
                Ok(StepBuild::Body(Rc::new(body), Trust::Unchecked, None))
            })
        };
        body.map_err(|e| match e {
            BrepError::Kernel(m) => BrepError::Kernel(format!("{name}: {m}")),
            BrepError::Input(m) => BrepError::Input(format!("{name}: {m}")),
            BrepError::Lost { index, message } => BrepError::Lost { index, message: format!("{name}: {message}") },
            other => other,
        })
    }

    /// Retry a Fast-failed step whose inputs include `Trust::Unchecked` steps on `Modelling::Exact`
    /// kernels. When the unchecked suffix rests on already Level-2-validated (`Trust::Checked`) Fast
    /// ancestors that have no cached `Exact` build, rebuild ONLY the unchecked suffix on top of
    /// those validated ancestors instead of recomputing the entire verified history from scratch.
    fn retry_unchecked_chain_exact(&mut self, prefix: &[BrepStep], cancel: &CancelToken) -> Result<StepBuild, BrepError> {
        let Some(last) = prefix.last() else {
            return Err(BrepError::Input("an empty recipe".into()));
        };
        let mut pending: HashSet<Key> = HashSet::from([last.key]);
        let mut suffix: Vec<usize> = Vec::new();
        let mut has_checked_boundary = false;
        for (index, step) in prefix.iter().enumerate().rev() {
            cancel.check()?;
            if !pending.remove(&step.key) {
                continue;
            }
            if step.key != last.key {
                if let Some(kept) = self.bodies.get(&(step.key, Modelling::Fast)) {
                    if kept.trust != Trust::Unchecked {
                        if kept.trust == Trust::Checked && !self.bodies.contains_key(&(step.key, Modelling::Exact)) {
                            has_checked_boundary = true;
                        }
                        continue;
                    }
                }
            }
            suffix.push(index);
            for &input in &step.inputs {
                pending.insert(input);
            }
            if pending.is_empty() {
                break;
            }
        }
        if !has_checked_boundary {
            self.build_steps(prefix, &Want::Body, cancel, Modelling::Exact)?;
            cancel.check()?;
            self.alias_exact_chain(prefix);
            return Ok(StepBuild::Rebuilt);
        }
        for idx in suffix.into_iter().rev() {
            cancel.check()?;
            let step = &prefix[idx];
            let is_last = idx + 1 == prefix.len();
            if identity_place(&step.op) {
                let Some(&in_key) = step.inputs.first() else {
                    return Err(BrepError::Input("needs a body".into()));
                };
                let body = self
                    .bodies
                    .get(&(in_key, Modelling::Fast))
                    .map(|k| Rc::clone(&k.body))
                    .ok_or_else(|| BrepError::Input("a step's input is missing".into()))?;
                if is_last {
                    return Ok(StepBuild::Body(body, Trust::Unchecked, None));
                }
                let weight = self.bodies[&(in_key, Modelling::Fast)].weight;
                let fast = (step.key, Modelling::Fast);
                self.shared.forget_measure(fast);
                self.meshes.retain(|(body_key, _), _| *body_key != fast);
                self.clock += 1;
                if let Some(old) = self.bodies.insert(
                    fast,
                    Kept { body, weight, trust: Trust::Unchecked, verdict: None, used: self.clock, bounds: None, measure: None, centroid: None, entities: None, names: None },
                ) {
                    if Rc::strong_count(&old.body) == 1 {
                        self.body_bytes -= old.weight;
                    }
                }
                continue;
            }
            self.input_names = match (names_by(&step.op), step.inputs.first()) {
                (true, Some(input)) => Some(self.names_of(&prefix[..=idx], input, cancel, Modelling::Fast)?),
                _ => None,
            };
            self.input_seam_origin = step.inputs.first().and_then(|&input| outermost_boolean_key(&prefix[..=idx], input));
            self.serial = 0;
            self.taken.clear();
            self.note = None;
            self.built_names = None;
            let mut k = ops::renewed(&self.kernel, seed(&step.key), Modelling::Exact);
            let res = match self.build(&mut k, &prefix[..=idx], step, Modelling::Fast) {
                Ok(body) => Ok(body),
                Err(err) => self
                    .try_replay_around_pinched_fillet(&prefix[..=idx], step, cancel, Modelling::Exact, Modelling::Fast, err)
                    .map(|(body, _)| body),
            };
            self.input_names = None;
            let body = Rc::new(res?);
            if is_last {
                return Ok(StepBuild::Body(body, Trust::Unchecked, None));
            }
            cancel.check()?;
            #[cfg(test)]
            let shed = !self.keep_trim_caches;
            #[cfg(not(test))]
            let shed = true;
            if shed {
                query::shed_trim_caches(&body);
            }
            let weight = query::weight(&body);
            let fast = (step.key, Modelling::Fast);
            self.shared.forget_measure(fast);
            self.meshes.retain(|(body_key, _), _| *body_key != fast);
            self.clock += 1;
            self.body_bytes += weight;
            if let Some(old) = self.bodies.insert(
                fast,
                Kept { body, weight, trust: Trust::Unchecked, verdict: None, used: self.clock, bounds: None, measure: None, centroid: None, entities: None, names: self.built_names.take() },
            ) {
                if Rc::strong_count(&old.body) == 1 {
                    self.body_bytes -= old.weight;
                }
            }
            self.shared.held().insert(fast, std::mem::take(&mut self.taken));
        }
        Ok(StepBuild::Rebuilt)
    }

    /// Catch a Fast panic or kernel failure and count one retry. The failed attempt's local
    /// kernel and private inputs unwind before the retry.
    /// Exact panics unwind to the request guard.
    fn fast_or_exact<T>(
        &mut self,
        mode: Modelling,
        op: &str,
        chain: bool,
        first: impl FnOnce(&mut Self) -> Result<T, BrepError>,
        proofs: impl FnOnce(&mut Self) -> Result<T, BrepError>,
    ) -> Result<T, BrepError> {
        if mode == Modelling::Exact {
            return first(self);
        }
        let error = match caught(|| first(self)) {
            Ok(result) => return Ok(result),
            Err(error) => error,
        };
        let (why, panicked) = self.start_fallback(error)?;
        let result = proofs(self);
        let retry = if chain { "built its chain with proofs on" } else { "built with proofs on" };
        match &result {
            Ok(_) if panicked => eprintln!("[brep] {op}: Fast panicked: {why}; {retry}"),
            Ok(_) => eprintln!("[brep] {op}: Fast gave {why}; {retry}"),
            Err(_) => eprintln!("[brep] {op}: failed in Fast and with proofs on"),
        }
        result
    }

    fn start_fallback(&mut self, error: BrepError) -> Result<(String, bool), BrepError> {
        let (why, panicked) = match error {
            BrepError::Kernel(why) => (why, false),
            BrepError::Internal(why) => (why, true),
            other => return Err(other),
        };
        if let Some(token) = crate::guard::current_token() {
            token.check("build")?;
        }
        self.serial = 0;
        self.taken.clear();
        self.note = None;
        self.built_names = None;
        self.shared.fallbacks.fetch_add(1, Ordering::Relaxed);
        if panicked {
            self.shared.fast_panics.fetch_add(1, Ordering::Relaxed);
        }
        Ok((why, panicked))
    }

    /// When a `Fillet` or `Chamfer` fails because one of its picked edges terminates at a
    /// degenerate swept-turn torus vertex created by an earlier `Fillet` step `S` (for example,
    /// filleting a boss's vertical corner edge after a concave base seam fillet wrapped a pinched
    /// horn torus around that corner), replay `[between..., step, S]` on `S`'s input body with
    /// full face-name propagation. Re-applying `S` last rolls the concave seam smoothly around
    /// the newly beveled corner instead of leaking across a zero-radius torus pole.
    fn try_replay_around_pinched_fillet(
        &mut self,
        prefix: &[BrepStep],
        step: &BrepStep,
        cancel: &CancelToken,
        k_mode: Modelling,
        lookup_mode: Modelling,
        orig_err: BrepError,
    ) -> Result<(Body, [u64; 4]), BrepError> {
        let edges = match &step.op {
            BrepOp::Fillet { edges, .. } | BrepOp::Chamfer { edges, .. } => edges,
            _ => return Err(orig_err),
        };
        match &orig_err {
            BrepError::Cancelled | BrepError::Input(_) | BrepError::Lost { .. } => return Err(orig_err),
            BrepError::Kernel(msg) if ops::is_blend_no_room_msg(msg) => return Err(orig_err),
            BrepError::Kernel(_) | BrepError::Internal(_) => {}
        }
        let Some(&in_key) = step.inputs.first() else {
            return Err(orig_err);
        };
        let input_names = match &self.input_names {
            Some(n) => n.clone(),
            None => match self.names_of(prefix, &in_key, cancel, lookup_mode) {
                Ok(n) => n,
                Err(BrepError::Cancelled) => return Err(BrepError::Cancelled),
                Err(_) => return Err(orig_err),
            },
        };
        let seam_origin = outermost_boolean_key(prefix, in_key);
        let blocking_origins = {
            let Some(kept) = self.bodies.get(&(in_key, lookup_mode)) else {
                return Err(orig_err);
            };
            let mut inspect_k = ops::renewed(&self.kernel, seed(&step.key), k_mode);
            let Ok(mut in_body) = ops::copy_body(&mut inspect_k, &kept.body, 1) else {
                return Err(orig_err);
            };
            let Ok(picked) = select_edges(&inspect_k, &mut in_body, edges, Some(&input_names), seam_origin, &mut Vec::new()) else {
                return Err(orig_err);
            };
            endpoint_pinched_torus_origins(&in_body, &picked, &input_names)
        };
        if blocking_origins.is_empty() {
            return Err(orig_err);
        }
        let Some((blocking_step, between)) = find_blocking_fillet_chain(prefix, in_key, &blocking_origins) else {
            return Err(orig_err);
        };
        let Some(&base_key) = blocking_step.inputs.first() else {
            return Err(orig_err);
        };
        if !self.bodies.contains_key(&(base_key, lookup_mode)) {
            return Err(orig_err);
        }
        let base_names = match self.names_of(prefix, &base_key, cancel, lookup_mode) {
            Ok(n) => n,
            Err(BrepError::Cancelled) => return Err(BrepError::Cancelled),
            Err(_) => return Err(orig_err),
        };
        let mut replay_k = ops::renewed(&self.kernel, seed(&step.key), k_mode);
        if k_mode == Modelling::Fast && self.fast != Shortcuts::FAST {
            set_shortcuts(&mut replay_k, self.fast);
        }
        let mut cur_body = {
            let kept = &self.bodies[&(base_key, lookup_mode)];
            match ops::copy_body(&mut replay_k, &kept.body, 1) {
                Ok(b) => b,
                Err(BrepError::Cancelled) => return Err(BrepError::Cancelled),
                Err(_) => return Err(orig_err),
            }
        };
        let mut cur_names: Vec<Names> = (*base_names).clone();
        let mut step_taken: Vec<BrepTaken> = Vec::new();
        let mut replay_seq: Vec<&BrepStep> = between;
        replay_seq.push(step);
        replay_seq.push(blocking_step);

        for (i, s) in replay_seq.iter().enumerate() {
            cancel.check()?;
            if identity_place(&s.op) {
                cur_names = promote_placed_names(prefix, s, &cur_names, s.key);
                continue;
            }
            let s_seam = s.inputs.first().and_then(|&inp| outermost_boolean_key(prefix, inp));
            let mut local_taken = Vec::new();
            let domain = 10 + i as u64;
            let step_res: Result<Body, BrepError> = (|mut body: Body| match &s.op {
                BrepOp::Fillet { radius, edges: s_edges, mode: fmode, tension } => {
                    let mut ids = select_edges(&replay_k, &mut body, s_edges, Some(&cur_names), s_seam, &mut local_taken)?;
                    if s.key == blocking_step.key && !s_edges.any.iter().any(|f| f.seam) {
                        ids = expand_tangent_chain(&replay_k, &mut body, &cur_names, &ids)?;
                    }
                    let mut before = ops::copy_body(&mut replay_k, &body, domain)?;
                    let picked = names::picked(&replay_k, &mut before, &cur_names, &ids)?;
                    ops::fillet_with_mode(&mut replay_k, &mut body, &ids, *radius, *fmode, *tension)?;
                    let rec = names::Step {
                        key: s.key,
                        offset: 0.0,
                        shell: 0.0,
                        blend: Some((&picked[..], *radius, true)),
                        vertex_bevel: None,
                        boolean: false,
                    };
                    cur_names = names::carry(&replay_k, &mut body, &mut [before], &[cur_names.clone()], &rec)?;
                    Ok(body)
                }
                BrepOp::Chamfer { size, edges: s_edges } => {
                    let ids = select_edges(&replay_k, &mut body, s_edges, Some(&cur_names), s_seam, &mut local_taken)?;
                    let mut before = ops::copy_body(&mut replay_k, &body, domain)?;
                    let picked = names::picked(&replay_k, &mut before, &cur_names, &ids)?;
                    ops::chamfer(&mut replay_k, &mut body, &ids, *size)?;
                    let rec = names::Step {
                        key: s.key,
                        offset: 0.0,
                        shell: 0.0,
                        blend: Some((&picked[..], *size, false)),
                        vertex_bevel: None,
                        boolean: false,
                    };
                    cur_names = names::carry(&replay_k, &mut body, &mut [before], &[cur_names.clone()], &rec)?;
                    Ok(body)
                }
                BrepOp::BevelVertex { size, round, vertices } => {
                    let corners = select_vertices(&replay_k, &mut body, vertices, Some(&cur_names), Some(&mut local_taken))?;
                    let picked_verts: Vec<names::PickedVertex> = corners
                        .iter()
                        .map(|c| names::PickedVertex {
                            at: c.at,
                            faces: c.face_indices.iter().filter_map(|&fi| cur_names.get(fi).cloned()).collect(),
                        })
                        .collect();
                    let before = ops::copy_body(&mut replay_k, &body, domain)?;
                    let mut out_body = ops::bevel_vertices(&mut replay_k, body, &corners, *size, *round)?;
                    let rec = names::Step {
                        key: s.key,
                        offset: 0.0,
                        shell: 0.0,
                        blend: None,
                        vertex_bevel: Some(&picked_verts[..]),
                        boolean: false,
                    };
                    cur_names = names::carry(&replay_k, &mut out_body, &mut [before], &[cur_names.clone()], &rec)?;
                    Ok(out_body)
                }
                _ => Err(BrepError::Kernel(String::new())),
            })(cur_body);
            match step_res {
                Ok(next_body) => {
                    cur_body = next_body;
                    if s.key == step.key {
                        step_taken = local_taken;
                    }
                }
                Err(BrepError::Cancelled) => return Err(BrepError::Cancelled),
                Err(err) => {
                    // If `step` itself produced a cleaner geometric fit refusal (e.g. "fits up to
                    // 4.9 mm" against an earlier top fillet), surface that instead of the
                    // pinched-torus trim leak error.
                    if s.key == step.key && matches!(&err, BrepError::Kernel(m) if ops::is_blend_no_room_msg(m)) {
                        return Err(err);
                    }
                    return Err(orig_err);
                }
            }
        }
        self.taken = step_taken;
        self.built_names = Some(Arc::new(cur_names));
        Ok((cur_body, hits(&replay_k)))
    }

    fn build(&mut self, k: &mut Kernel, prefix: &[BrepStep], step: &BrepStep, mode: Modelling) -> Result<Body, BrepError> {
        if let Some(plan) = text_bevel_plan(prefix, step) {
            if let BrepOp::Text { text, size, depth, spacing, line_height, align, valign, font, kerning, uppercase, plane } = plan.text_op {
                let (u, v, w) = plane_frame(*plane);
                let frame = Frame { origin: [0.0; 3], u: [u.x, u.y, u.z], v: [v.x, v.y, v.z] };
                let mut body = crate::text_bevel::beveled_text(
                    k,
                    text,
                    *size,
                    *depth,
                    *spacing,
                    *line_height,
                    *align,
                    *valign,
                    font,
                    *kerning,
                    *uppercase,
                    &frame,
                    [w.x, w.y, w.z],
                    plan.top,
                    plan.top_chamfer,
                    plan.bottom,
                    plan.bottom_chamfer,
                )?;
                for (at, rotate, scale) in plan.places.into_iter().rev() {
                    if scale != [1.0; 3] {
                        ops::scale(k, &mut body, scale)?;
                    }
                    if at != [0.0; 3] || rotate != [0.0; 3] {
                        ops::place(k, &mut body, at, rotate)?;
                    }
                }
                return Ok(body);
            }
        }
        let first = |w: &mut Worker, k: &mut Kernel| -> Result<Body, BrepError> {
            let key = step.inputs.first().ok_or_else(|| BrepError::Input("needs a body".into()))?;
            w.input(k, key, mode)
        };
        match &step.op {
            BrepOp::Box { size } => ops::make_box(k, *size),
            BrepOp::Sphere { radius } => ops::make_sphere(k, *radius),
            BrepOp::Cylinder { radius, top_radius, height } if radius == top_radius => ops::make_cylinder(k, *radius, *height),
            BrepOp::Cylinder { radius, top_radius, height } => ops::make_cone(k, *radius, *top_radius, *height),
            BrepOp::Torus { radius, tube } => ops::make_torus(k, *radius, *tube),
            BrepOp::Extrude { sketch, plane, height, both } => {
                let (u, v, w) = plane_frame(*plane);
                let start = if *both { -height * 0.5 } else { 0.0 };
                let frame = Frame { origin: [w.x * start, w.y * start, w.z * start], u: [u.x, u.y, u.z], v: [v.x, v.y, v.z] };
                let b = ops::extrude(k, sketch, &frame, [w.x, w.y, w.z], *height)?;
                ops::check_solid(&b, "extrude")?;
                Ok(b)
            }
            BrepOp::Revolve { sketch, angle } => {
                let b = ops::revolve(k, sketch, *angle)?;
                ops::check_solid(&b, "revolve")?;
                Ok(b)
            }
            BrepOp::Sweep { sketch, path, scale } => {
                let b = ops::sweep(k, sketch, path, scale)?;
                ops::check_solid(&b, "sweep")?;
                Ok(b)
            }
            BrepOp::Loft { sections, plane } => {
                let (u, v, w) = plane_frame(*plane);
                let list: Vec<_> = sections
                    .iter()
                    .map(|s| {
                        let frame = match &s.frame {
                            Some(fr) => Frame { origin: fr.origin, u: fr.u, v: fr.v },
                            None => Frame { origin: [w.x * s.at, w.y * s.at, w.z * s.at], u: [u.x, u.y, u.z], v: [v.x, v.y, v.z] },
                        };
                        (s.sketch.clone(), frame)
                    })
                    .collect();
                let b = ops::loft(k, &list, 3.min(list.len() - 1).max(1))?;
                ops::check_solid(&b, "loft")?;
                Ok(b)
            }
            BrepOp::Text { text, size, depth, spacing, line_height, align, valign, font, kerning, uppercase, plane } => {
                let sketch = crate::profile::text_sketch_for(text, *size, *spacing, *line_height, *align, *valign, font, *kerning, *uppercase)?;
                let (u, v, w) = plane_frame(*plane);
                let frame = Frame { origin: [0.0; 3], u: [u.x, u.y, u.z], v: [v.x, v.y, v.z] };
                let b = ops::extrude(k, &sketch, &frame, [w.x, w.y, w.z], *depth)?;
                ops::check_solid(&b, "text")?;
                Ok(b)
            }
            BrepOp::Boolean { mode: boolean } => {
                let boolean = match boolean {
                    BoolMode::Union => ops::BoolMode::Union,
                    BoolMode::Difference => ops::BoolMode::Difference,
                    BoolMode::Intersection => ops::BoolMode::Intersection,
                };
                let mut out = first(self, k)?;
                for key in &step.inputs[1..] {
                    let b = self.input(k, key, mode)?;
                    out = ops::boolean(k, boolean, out, b)?;
                }
                Ok(out)
            }
            BrepOp::Fillet { radius, edges, mode, tension } => {
                let mut b = first(self, k)?;
                let picked = select_edges(k, &mut b, edges, self.input_names.as_deref().map(|n| &n[..]), self.input_seam_origin, &mut self.taken)?;
                ops::fillet_with_mode(k, &mut b, &picked, *radius, *mode, *tension)?;
                Ok(b)
            }
            BrepOp::Chamfer { size, edges } => {
                let mut b = first(self, k)?;
                let picked = select_edges(k, &mut b, edges, self.input_names.as_deref().map(|n| &n[..]), self.input_seam_origin, &mut self.taken)?;
                ops::chamfer(k, &mut b, &picked, *size)?;
                Ok(b)
            }
            BrepOp::BevelVertex { size, round, vertices } => {
                let mut b = first(self, k)?;
                let corners = select_vertices(k, &mut b, vertices, self.input_names.as_deref().map(|n| &n[..]), Some(&mut self.taken))?;
                ops::bevel_vertices(k, b, &corners, *size, *round)
            }
            BrepOp::Shell { thickness, open } => {
                let mut b = first(self, k)?;
                let faces = open_faces(k, &mut b, open, self.input_names.as_deref().map(|n| &n[..]), &mut self.taken)?;
                ops::shell(k, &b, *thickness, &faces)
            }
            BrepOp::Offset { distance } => {
                let mut b = first(self, k)?;
                ops::offset(k, &mut b, *distance)
            }
            BrepOp::Pull { face, by } => {
                let mut b = first(self, k)?;
                let faces = select_faces(k, &mut b, self.input_names.as_deref().map(Vec::as_slice), face, "pull", Some(&mut self.taken))?;
                ops::pull(k, b, &faces, *by)
            }
            BrepOp::TransformFace { face, translate, origin, axis, angle, scale, u, v } => {
                let mut b = first(self, k)?;
                let faces = select_faces(k, &mut b, self.input_names.as_deref().map(Vec::as_slice), face, "transform_face", Some(&mut self.taken))?;
                ops::transform_face(k, b, &faces, *translate, *origin, *axis, *angle, *scale, *u, *v)
            }
            BrepOp::Hole { kind, diameter, depth, at, dir, on } => {
                let mut b = first(self, k)?;
                let (points, dir) = hole_starts(k, &mut b, self.input_names.as_deref().map(Vec::as_slice), on.as_ref(), at, *dir, Some(&mut self.taken))?;
                ops::hole(k, b, *kind, *diameter, *depth, &points, dir)
            }
            BrepOp::Place { at, rotate, scale } => {
                let mut b = first(self, k)?;
                if *scale != [1.0; 3] {
                    ops::scale(k, &mut b, *scale)?;
                }
                ops::place(k, &mut b, *at, *rotate)?;
                Ok(b)
            }
            BrepOp::Mirror { plane, center, keep } => {
                let mut image = first(self, k)?;
                ops::mirrored(k, &mut image, *center, mirror_normal(*plane))?;
                if !*keep {
                    return Ok(image);
                }
                let original = first(self, k)?;
                ops::boolean(k, ops::BoolMode::Union, original, image)
            }
            BrepOp::Split { center, normal, piece, pins } => {
                let key = step.inputs.first().ok_or_else(|| BrepError::Input("needs a body".into()))?;
                self.serial += 1;
                let input = &self.bodies.get(&(*key, mode)).ok_or_else(|| BrepError::Input("a step's input is missing".into()))?.body;
                let plan = split_plan(k, input, self.serial, *center, *normal, pins)?;
                if *piece == SplitPiece::Pins && plan.spots.is_empty() {
                    return Err(BrepError::Input("no place on the cut has room for a pin: a smaller 'pin' radius fits a thinner cut".into()));
                }
                self.note = plan.no_room.map(StepNote::SplitWithoutPins);
                let mut out = match piece {
                    SplitPiece::Below | SplitPiece::Above => {
                        let b = first(self, k)?;
                        let slab = split_slab(k, &plan)?;
                        let mode = if *piece == SplitPiece::Below { ops::BoolMode::Difference } else { ops::BoolMode::Intersection };
                        Some(ops::boolean(k, mode, b, slab)?)
                    }
                    SplitPiece::Pins => None,
                };
                let (gain, lose) = plan.rods(*piece);
                for rod in &gain {
                    let r = split_rod(k, rod)?;
                    out = Some(match out {
                        Some(o) => ops::boolean(k, ops::BoolMode::Union, o, r)?,
                        None => r,
                    });
                }
                let mut out = out.ok_or_else(|| BrepError::Input("a split's pins piece needs pins".into()))?;
                for rod in &lose {
                    let r = split_rod(k, rod)?;
                    out = ops::boolean(k, ops::BoolMode::Difference, out, r)?;
                }
                Ok(out)
            }
        }
    }
}

/// A split's plan, from a mesh of its input (`body`, copied into key domain `serial`): every
/// piece of the split, and the names of each, plan on the same mesh. O(the input's faces) to
/// mesh, then the plan's section and pin search.
fn split_plan(k: &mut Kernel, body: &Body, serial: u64, center: [f64; 3], normal: [f64; 3], pins: &SplitPins) -> Result<split::Plan, BrepError> {
    let mut copy = ops::copy_body(k, body, serial)?;
    let t = tessellate(k, &mut copy, &TessOptions { chord: SPLIT_CHORD, ..TessOptions::default() })?;
    split::plan(&t.mesh, center, normal, pins).map_err(BrepError::Input)
}

/// The cube on the plan's normal side, one face on its plane.
fn split_slab(k: &mut Kernel, plan: &split::Plan) -> Result<Body, BrepError> {
    let [u, n, _] = plan.turn();
    let mut b = ops::make_box(k, [plan.slab; 3])?;
    let c = plan.slab_center;
    ops::place_frame(k, &mut b, [c.x, c.y, c.z], [u.x, u.y, u.z], [n.x, n.y, n.z])?;
    Ok(b)
}

/// A pin's or a hole's rod.
fn split_rod(k: &mut Kernel, rod: &split::Rod) -> Result<Body, BrepError> {
    let n = (rod.b - rod.a).normalize();
    let u = if n.y.abs() < 0.9 { makepad_csg_math::dvec3(0.0, 1.0, 0.0).cross(n).normalize() } else { makepad_csg_math::dvec3(1.0, 0.0, 0.0).cross(n).normalize() };
    // the cylinder stands along Y: Y to the rod, X square to it
    let mut b = ops::make_cylinder(k, rod.radius, rod.length())?;
    let c = rod.middle();
    ops::place_frame(k, &mut b, [c.x, c.y, c.z], [u.x, u.y, u.z], [n.x, n.y, n.z])?;
    Ok(b)
}

/// Resolve corner vertices selected by face names (`m.vertex(a, b, c)`) or proximity (`{near}`).
fn select_vertices(
    k: &Kernel,
    b: &mut Body,
    sel: &VertexSel,
    names: Option<&[Names]>,
    mut taken: Option<&mut Vec<BrepTaken>>,
) -> Result<Vec<ops::CornerVertex>, BrepError> {
    let corners = ops::body_corners(k, b)?;
    if corners.is_empty() {
        return Err(BrepError::Input("this body has no sharp corner vertices to bevel".into()));
    }
    let dist_sq = |a: [f64; 3], c: [f64; 3]| (0..3).map(|i| (a[i] - c[i]).powi(2)).sum::<f64>();
    let mut out: Vec<ops::CornerVertex> = Vec::new();
    let mut push_unique = |corner: &ops::CornerVertex| {
        if !out.iter().any(|c| c.index == corner.index) {
            out.push(corner.clone());
        }
    };

    for (idx, vn) in sel.named.iter().enumerate() {
        let names = names.ok_or_else(|| BrepError::Input("named vertices need a named body".into()))?;
        let face_sets: Vec<Vec<usize>> = vn.faces.iter().map(|f| names::faces_named(names, f)).collect();
        let mut hits: Vec<&ops::CornerVertex> = corners
            .iter()
            .filter(|c| {
                face_sets
                    .iter()
                    .all(|fs| fs.iter().any(|fi| c.face_indices.contains(fi)))
            })
            .collect();
        if hits.is_empty() {
            let desc = vn.faces.iter().map(names::describe).collect::<Vec<_>>().join(", ");
            return Err(BrepError::Lost {
                index: idx,
                message: format!("no corner vertex where ({desc}) meet is left on this body"),
            });
        }
        if let Some(near) = vn.near {
            hits.sort_by(|a, c| dist_sq(a.at, near).total_cmp(&dist_sq(c.at, near)));
            hits.truncate(1);
        }
        if let Some(taken) = taken.as_deref_mut() {
            let desc = vn.faces.iter().map(names::describe).collect::<Vec<_>>().join(", ");
            taken.push(BrepTaken {
                named: format!("vertex({desc})"),
                kinds: vec!["vertex"; hits.len()],
            });
        }
        for c in hits {
            push_unique(c);
        }
    }

    for &near in &sel.near {
        let best = corners
            .iter()
            .min_by(|a, c| dist_sq(a.at, near).total_cmp(&dist_sq(c.at, near)))
            .ok_or_else(|| BrepError::Input("no corner vertex near that point".into()))?;
        push_unique(best);
    }

    if out.is_empty() {
        return Err(BrepError::Input("no corner vertices selected".into()));
    }
    Ok(out)
}

/// The pieces left of a named face, recording the selection when building the body.
fn select_faces(k: &Kernel, b: &mut Body, names: Option<&[Names]>, face: &FaceName, verb: &str, taken: Option<&mut Vec<BrepTaken>>) -> Result<Vec<FaceId>, BrepError> {
    let names = names.ok_or_else(|| BrepError::Input(format!("the face to {verb} has no names to be found by")))?;
    let order = names::faces_of(b)?;
    let faces: Vec<_> = names::faces_named(names, face).into_iter().map(|i| order[i]).collect();
    if faces.is_empty() {
        return Err(BrepError::Lost { index: 0, message: format!("no face named {} is left on this body to {verb}", names::describe(face)) });
    }
    if let Some(taken) = taken {
        let mut kinds = Vec::with_capacity(faces.len());
        for &f in &faces {
            kinds.push(crate::tess::face_kind(k, b, f)?.0);
        }
        kinds.sort_unstable();
        taken.push(BrepTaken { named: names::describe(face), kinds });
    }
    Ok(faces)
}

/// A named face supplies one starting plane even when the face has split into pieces.
fn hole_starts<'a>(
    k: &Kernel, b: &mut Body, names: Option<&[Names]>, on: Option<&FaceName>,
    at: &'a [[f64; 3]], dir: Option<[f64; 3]>, taken: Option<&mut Vec<BrepTaken>>,
) -> Result<(Cow<'a, [[f64; 3]]>, [f64; 3]), BrepError> {
    let Some(face) = on else { return Ok((Cow::Borrowed(at), dir.unwrap_or([0.0, -1.0, 0.0]))) };
    let faces = select_faces(k, b, names, face, "drill", taken)?;
    let mut plane = |f| {
        let (_, n) = crate::tess::face_kind(k, b, f)?;
        let n = n.ok_or_else(|| BrepError::Input("a hole starts on a flat face: the selected face is curved".into()))?;
        Ok::<_, BrepError>((face_internal_point(k, b, f)?, Vec3::from_array(n)))
    };
    let (origin, normal) = plane(faces[0])?;
    for &f in &faces[1..] {
        let (p, n) = plane(f)?;
        let coplanar = normal.cross(n).length() <= EFF_ZERO && (p - origin).dot(normal).abs() <= k.tolerances.zone_tol_3d;
        if !coplanar || (dir.is_none() && n.dot(normal) < 0.0) {
            return Err(BrepError::Input("the named faces do not give this hole one starting plane and direction".into()));
        }
    }
    let axis = ops::drill_direction(dir.unwrap_or((-normal).to_array()))?;
    let along = axis.dot(normal);
    if along.abs() <= EFF_ZERO {
        return Err(BrepError::Input("the hole direction is parallel to its starting face".into()));
    }
    let points = at.iter().map(|p| {
        let p = Point3::from_array(*p);
        (p + axis * ((origin - p).dot(normal) / along)).to_array()
    }).collect();
    Ok((Cow::Owned(points), axis.to_array()))
}

fn mirror_normal(plane: MirrorPlane) -> [f64; 3] {
    match plane {
        MirrorPlane::Yz => [1.0, 0.0, 0.0],
        MirrorPlane::Xz => [0.0, 1.0, 0.0],
        MirrorPlane::Xy => [0.0, 0.0, 1.0],
    }
}

/// The step's selection names faces: its first input's names are built before it.
fn names_by(op: &BrepOp) -> bool {
    match op {
        BrepOp::Fillet { edges, .. } | BrepOp::Chamfer { edges, .. } => !edges.named.is_empty() || edges.any.iter().any(|f| f.seam),
        BrepOp::BevelVertex { vertices, .. } => !vertices.named.is_empty(),
        BrepOp::Shell { open: Open::Faces(_), .. } => true,
        BrepOp::Pull { .. } | BrepOp::TransformFace { .. } | BrepOp::Hole { on: Some(_), .. } => true,
        _ => false,
    }
}

fn identity_place(op: &BrepOp) -> bool {
    matches!(op, BrepOp::Place { at, rotate, scale } if *at == [0.0; 3] && *rotate == [0.0; 3] && *scale == [1.0; 3])
}

/// Propagate face names through `BrepOp::Place` / `BrepOp::Mirror { keep: false }`:
/// 1. Every non-operand role owned directly by `input_key` is aliased onto `key`.
/// 2. Any base role (`Named`, `Side`, `Inner(None)`) whose origins inside the allowed ancestor set
///    all select the exact same face set (unambiguous across inner placements/fillets/splits, never
///    colliding distinct boolean operands) is also promoted onto `key`, along with compound roles
///    (`Blend`, `Corner`, `Inner(Some)`) whose inner references promoted cleanly.
///    Identity placements stop before `BrepOp::Boolean` so zero-bevel wrappers (`merged_done = place(merged_body, {})`)
///    never steal operand face names (`op1.*`, `op2.*`).
fn promote_placed_names(steps: &[BrepStep], step: &BrepStep, input: &[Names], key: Key) -> Vec<Names> {
    let input_key = step.inputs[0];
    let mut moved = input.to_vec();
    for (before, after) in input.iter().zip(&mut moved) {
        for name in before {
            if name.origin == input_key && !matches!(name.role, Role::Operand(_)) {
                after.insert(FaceName { origin: key, role: name.role.clone() });
            }
        }
    }
    // An implicit identity placement directly wrapping a single op (`let eased = m.brep.fillet(body, ...)`)
    // only owns that op's own roles; never steal ancestor roles (`body.top`) onto it.
    let input_is_place = steps
        .iter()
        .find(|s| s.key == input_key)
        .is_some_and(|s| matches!(s.op, BrepOp::Place { .. }));
    if !input_is_place && identity_place(&step.op) {
        return moved;
    }
    let allow_all_ancestors = !identity_place(&step.op);
    let mut allowed_origins: HashSet<Key> = HashSet::new();
    if !allow_all_ancestors {
        let mut cur = input_key;
        while allowed_origins.insert(cur) {
            let Some(s) = steps.iter().find(|s| s.key == cur) else { break };
            if matches!(s.op, BrepOp::Boolean { .. }) || s.inputs.len() != 1 {
                break;
            }
            cur = s.inputs[0];
        }
    }
    let origin_allowed = |origin: Key| allow_all_ancestors || allowed_origins.contains(&origin);

    // Map each base role -> (origin -> set of face indices carrying `(origin, role)`).
    let mut base_sets: BTreeMap<Role, BTreeMap<Key, BTreeSet<usize>>> = BTreeMap::new();
    for (fi, face) in input.iter().enumerate() {
        for name in face {
            if matches!(name.role, Role::Named(_) | Role::Side(_) | Role::Inner(None)) {
                base_sets
                    .entry(name.role.clone())
                    .or_default()
                    .entry(name.origin)
                    .or_default()
                    .insert(fi);
            }
        }
    }
    let unambiguous = |by_origin: &BTreeMap<Key, BTreeSet<usize>>| -> bool {
        let mut it = by_origin.values();
        let Some(first) = it.next() else { return false };
        it.all(|set| set == first)
    };

    let mut promoted: BTreeMap<FaceName, FaceName> = BTreeMap::new();
    for (before, after) in input.iter().zip(&mut moved) {
        for name in before {
            if matches!(name.role, Role::Named(_) | Role::Side(_) | Role::Inner(None))
                && origin_allowed(name.origin)
                && base_sets.get(&name.role).is_some_and(unambiguous)
            {
                let alias = FaceName { origin: key, role: name.role.clone() };
                promoted.insert(name.clone(), alias.clone());
                after.insert(alias);
            }
        }
    }
    for face in input {
        for name in face {
            if name.origin == input_key && !matches!(name.role, Role::Operand(_)) {
                promoted.entry(name.clone()).or_insert_with(|| FaceName { origin: key, role: name.role.clone() });
            }
        }
    }

    fn rewrite_role(role: &Role, promoted: &BTreeMap<FaceName, FaceName>) -> Option<Role> {
        match role {
            Role::Inner(Some(outer)) => Some(Role::Inner(Some(Box::new(promoted.get(outer.as_ref())?.clone())))),
            Role::Blend(a, b) => {
                let pa = promoted.get(a.as_ref())?.clone();
                let pb = promoted.get(b.as_ref())?.clone();
                let (pa, pb) = if pa <= pb { (pa, pb) } else { (pb, pa) };
                Some(Role::Blend(Box::new(pa), Box::new(pb)))
            }
            Role::Corner(round) => {
                let mut mapped: Vec<FaceName> = round.iter().filter_map(|x| promoted.get(x).cloned()).collect();
                if mapped.len() != round.len() || mapped.is_empty() {
                    return None;
                }
                mapped.sort();
                mapped.dedup();
                Some(Role::Corner(mapped))
            }
            _ => None,
        }
    }

    for _ in 0..3 {
        let mut compound_sets: BTreeMap<Role, BTreeMap<Key, BTreeSet<usize>>> = BTreeMap::new();
        let mut candidates: Vec<(usize, FaceName, Role)> = Vec::new();
        for (fi, face) in input.iter().enumerate() {
            for name in face {
                if !origin_allowed(name.origin) || matches!(name.role, Role::Operand(_)) {
                    continue;
                }
                if let Some(new_role) = rewrite_role(&name.role, &promoted) {
                    compound_sets
                        .entry(new_role.clone())
                        .or_default()
                        .entry(name.origin)
                        .or_default()
                        .insert(fi);
                    candidates.push((fi, name.clone(), new_role));
                }
            }
        }
        let mut added = false;
        for (fi, orig, new_role) in candidates {
            if compound_sets.get(&new_role).is_some_and(unambiguous) {
                let alias = FaceName { origin: key, role: new_role };
                if moved[fi].insert(alias.clone()) {
                    added = true;
                }
                promoted.entry(orig).or_insert(alias);
            }
        }
        if !added {
            break;
        }
    }
    moved
}

/// A step's visible job stage. An identity placement shares an existing body.
fn op_kind(op: &BrepOp) -> Option<&'static str> {
    Some(match op {
        BrepOp::Box { .. } | BrepOp::Sphere { .. } | BrepOp::Cylinder { .. } | BrepOp::Torus { .. } => "primitives",
        BrepOp::Extrude { .. } => "extrusions",
        BrepOp::Revolve { .. } => "revolves",
        BrepOp::Sweep { .. } => "sweeps",
        BrepOp::Loft { .. } => "lofts",
        BrepOp::Text { .. } => "text",
        BrepOp::Boolean { .. } => "booleans",
        BrepOp::Fillet { .. } => "fillets",
        BrepOp::Chamfer { .. } => "chamfers",
        BrepOp::BevelVertex { round: true, .. } => "fillets",
        BrepOp::BevelVertex { round: false, .. } => "chamfers",
        BrepOp::Shell { .. } => "shells",
        BrepOp::Offset { .. } => "offsets",
        BrepOp::Pull { .. } => "pulls",
        BrepOp::TransformFace { .. } => "face transforms",
        BrepOp::Hole { .. } => "drills",
        BrepOp::Place { .. } if identity_place(op) => return None,
        BrepOp::Place { .. } => "placements",
        BrepOp::Mirror { .. } => "mirrors",
        BrepOp::Split { .. } => "splits",
    })
}

fn op_name(op: &BrepOp) -> &'static str {
    match op {
        BrepOp::Box { .. } => "box",
        BrepOp::Sphere { .. } => "sphere",
        BrepOp::Cylinder { .. } => "cylinder",
        BrepOp::Torus { .. } => "torus",
        BrepOp::Extrude { .. } => "extrude",
        BrepOp::Revolve { .. } => "revolve",
        BrepOp::Sweep { .. } => "sweep",
        BrepOp::Loft { .. } => "loft",
        BrepOp::Text { .. } => "text",
        BrepOp::Boolean { .. } => "boolean",
        BrepOp::Fillet { .. } => "fillet",
        BrepOp::Chamfer { .. } => "chamfer",
        BrepOp::BevelVertex { round: true, .. } => "fillet",
        BrepOp::BevelVertex { round: false, .. } => "chamfer",
        BrepOp::Shell { .. } => "shell",
        BrepOp::Offset { .. } => "offset",
        BrepOp::Pull { .. } => "pull",
        BrepOp::TransformFace { .. } => "transform_face",
        BrepOp::Hole { .. } => "hole",
        BrepOp::Place { .. } => "placement",
        BrepOp::Mirror { .. } => "mirror",
        BrepOp::Split { .. } => "split",
    }
}

fn shape_name(s: EdgeShape) -> &'static str {
    match s {
        EdgeShape::Line => "line",
        EdgeShape::Circle => "circle",
        EdgeShape::Curve => "curve",
    }
}

/// The faces a shell leaves open: the flat ones at the body's top or bottom, or the faces named
/// (what each name took goes in `taken`).
fn open_faces(k: &Kernel, b: &mut Body, open: &Open, names: Option<&[Names]>, taken: &mut Vec<BrepTaken>) -> Result<Vec<FaceId>, BrepError> {
    let want = match open {
        Open::Closed => return Ok(Vec::new()),
        Open::Top => 1.0,
        Open::Bottom => -1.0,
        Open::Faces(list) => {
            let names = names.ok_or_else(|| BrepError::Input("the faces to leave open have no names to be found by".into()))?;
            let order = names::faces_of(b)?;
            let mut out = Vec::new();
            for (index, n) in list.iter().enumerate() {
                let found = names::faces_named(names, n);
                if found.is_empty() {
                    return Err(BrepError::Lost { index, message: format!("no face named {} is left on this body to leave open", names::describe(n)) });
                }
                let mut kinds = Vec::with_capacity(found.len());
                for i in &found {
                    kinds.push(crate::tess::face_kind(k, b, order[*i])?.0);
                }
                kinds.sort_unstable();
                taken.push(BrepTaken { named: names::describe(n), kinds });
                for i in found {
                    if !out.contains(&order[i]) {
                        out.push(order[i]);
                    }
                }
            }
            return Ok(out);
        }
    };
    let faces = query::faces(k, b)?;
    let side: Vec<_> = faces.iter().filter(|f| f.normal.is_some_and(|n| n[1] * want > 0.999)).collect();
    let extreme = side.iter().map(|f| f.centroid[1] * want).fold(f64::MIN, f64::max);
    let picked: Vec<FaceId> = side.iter().filter(|f| (f.centroid[1] * want - extreme).abs() < 1e-6).map(|f| f.id).collect();
    if picked.is_empty() {
        return Err(BrepError::Input(format!("no flat face at the {} to leave open", if want > 0.0 { "top" } else { "bottom" })));
    }
    Ok(picked)
}

fn matches_filter(e: &EdgeInfo, f: &EdgeFilter, lo_y: f64, hi_y: f64) -> bool {
    const EPS: f64 = 1e-6;
    if f.top && e.points.iter().any(|p| (p[1] - hi_y).abs() > EPS) {
        return false;
    }
    if f.bottom && e.points.iter().any(|p| (p[1] - lo_y).abs() > EPS) {
        return false;
    }
    if let Some((a, b)) = f.y {
        if e.points.iter().any(|p| p[1] < a - EPS || p[1] > b + EPS) {
            return false;
        }
    }
    if let Some((a, b)) = f.within {
        if e.points.iter().any(|p| (0..3).any(|i| p[i] < a[i] - EPS || p[i] > b[i] + EPS)) {
            return false;
        }
    }
    if let Some(d) = f.dir {
        if e.shape != EdgeShape::Line {
            return false;
        }
        let t = [e.end[0] - e.start[0], e.end[1] - e.start[1], e.end[2] - e.start[2]];
        let (lt, ld) = ((t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt(), (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt());
        let cos = (t[0] * d[0] + t[1] * d[1] + t[2] * d[2]) / (lt * ld).max(1e-30);
        if cos.abs() < 2f64.to_radians().cos() {
            return false;
        }
    }
    if let Some(kind) = f.kind {
        let same = matches!((kind, e.shape), (EdgeKind::Line, EdgeShape::Line) | (EdgeKind::Circle, EdgeShape::Circle) | (EdgeKind::Curve, EdgeShape::Curve));
        if !same {
            return false;
        }
    }
    if f.convex && !e.convex {
        return false;
    }
    if f.concave && e.convex {
        return false;
    }
    if f.min_length.is_some_and(|m| e.length < m) {
        return false;
    }
    true
}

/// The edges of `b` that `sel` picks: by its rules among the sharp edges, and by its names (a
/// Outermost multi-input boolean step key along `target`'s primary input spine, so `{seam: true}`
/// on nested merges (`merge2` built on `merge1`) always selects the latest boolean's seam.
struct TextBevelPlan<'a> {
    text_op: &'a BrepOp,
    top: f64,
    top_chamfer: bool,
    bottom: f64,
    bottom_chamfer: bool,
    /// Intermediate `BrepOp::Place` transforms walked from outer step inward (apply in reverse).
    places: Vec<([f64; 3], [f64; 3], [f64; 3])>,
}

fn is_all_top_or_bottom_edges(edges: &makepad_csg_graph::edges::EdgeSel) -> Option<bool> {
    if !edges.named.is_empty() || edges.any.len() != 1 {
        return None;
    }
    let f = &edges.any[0];
    if f.y.is_some()
        || f.within.is_some()
        || f.dir.is_some()
        || f.kind.is_some()
        || f.convex
        || f.concave
        || f.seam
        || f.min_length.is_some()
        || f.near.is_some()
        || f.chain
    {
        return None;
    }
    match (f.top, f.bottom) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// Match `BrepOp::Fillet` (`Round`) or `BrepOp::Chamfer` targeting `{edges: {top: true}}` or
/// `{edges: {bottom: true}}` on top of a `BrepOp::Text` spine (optionally through the opposite
/// side's top/bottom bevel and/or `BrepOp::Place` transforms).
fn text_bevel_plan<'a>(steps: &'a [BrepStep], step: &'a BrepStep) -> Option<TextBevelPlan<'a>> {
    let mut top = 0.0;
    let mut top_chamfer = false;
    let mut bottom = 0.0;
    let mut bottom_chamfer = false;
    let mut saw_top = false;
    let mut saw_bottom = false;
    let mut places = Vec::new();
    let mut cur = step;
    for _ in 0..6 {
        match &cur.op {
            BrepOp::Fillet { radius, edges, mode: makepad_csg_graph::FilletMode::Round, .. } => {
                let is_top = is_all_top_or_bottom_edges(edges)?;
                if is_top {
                    if saw_top { return None; }
                    saw_top = true;
                    top = *radius;
                    top_chamfer = false;
                } else {
                    if saw_bottom { return None; }
                    saw_bottom = true;
                    bottom = *radius;
                    bottom_chamfer = false;
                }
            }
            BrepOp::Chamfer { size, edges } => {
                let is_top = is_all_top_or_bottom_edges(edges)?;
                if is_top {
                    if saw_top { return None; }
                    saw_top = true;
                    top = *size;
                    top_chamfer = true;
                } else {
                    if saw_bottom { return None; }
                    saw_bottom = true;
                    bottom = *size;
                    bottom_chamfer = true;
                }
            }
            BrepOp::Place { at, rotate, scale } => {
                if !saw_top && !saw_bottom {
                    return None;
                }
                places.push((*at, *rotate, *scale));
            }
            BrepOp::Text { .. } if saw_top || saw_bottom => {
                return Some(TextBevelPlan { text_op: &cur.op, top, top_chamfer, bottom, bottom_chamfer, places });
            }
            _ => return None,
        }
        let next_key = *cur.inputs.first()?;
        cur = steps.iter().find(|s| s.key == next_key)?;
    }
    None
}

fn outermost_boolean_key(steps: &[BrepStep], target: Key) -> Option<Key> {
    let mut cur = target;
    let mut visited = Vec::new();
    while !visited.contains(&cur) {
        visited.push(cur);
        let step = steps.iter().find(|s| s.key == cur)?;
        if matches!(step.op, BrepOp::Boolean { .. }) && step.inputs.len() >= 2 {
            return Some(step.key);
        }
        cur = *step.inputs.first()?;
    }
    None
}

fn polyline_dist_sq(points: &[[f64; 3]], q: [f64; 3]) -> f64 {
    if let [only] = points {
        return (0..3).map(|i| (only[i] - q[i]).powi(2)).sum();
    }
    points
        .windows(2)
        .map(|w| {
            let ab = [w[1][0] - w[0][0], w[1][1] - w[0][1], w[1][2] - w[0][2]];
            let aq = [q[0] - w[0][0], q[1] - w[0][1], q[2] - w[0][2]];
            let ab2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
            let t = if ab2 > 1e-30 { ((aq[0] * ab[0] + aq[1] * ab[1] + aq[2] * ab[2]) / ab2).clamp(0.0, 1.0) } else { 0.0 };
            let dx = aq[0] - ab[0] * t;
            let dy = aq[1] - ab[1] * t;
            let dz = aq[2] - ab[2] * t;
            dx * dx + dy * dy + dz * dz
        })
        .fold(f64::MAX, f64::min)
}

/// body's face names, `names`, in its face order) among all. What each name took goes in `taken`.
pub fn select_edges(k: &Kernel, b: &mut Body, sel: &EdgeSel, names: Option<&[Names]>, seam_origin: Option<Key>, taken: &mut Vec<BrepTaken>) -> Result<Vec<makepad_csg_brep::EdgeId>, BrepError> {
    let all = query::edges(k, b)?;
    let mut out = Vec::new();
    for (index, n) in sel.named.iter().enumerate() {
        let names = names.ok_or_else(|| BrepError::Input("edges named by their faces need the body's names".into()))?;
        let mut pieces = names::edges_named(b, names, &n.a, &n.b)?;
        if pieces.is_empty() {
            return Err(BrepError::Lost { index, message: format!("no edge between {} and {} is left on this body (the faces no longer meet)", names::describe(&n.a), names::describe(&n.b)) });
        }
        if let Some(q) = n.near {
            let d = |id: &makepad_csg_brep::EdgeId| all.iter().find(|e| e.id == *id).map_or(f64::MAX, |e| polyline_dist_sq(&e.points, q));
            pieces.sort_by(|a, b| d(a).total_cmp(&d(b)));
            pieces.truncate(1);
        }
        if n.chain {
            let body_faces = names::faces_of(b)?;
            let face_index: HashMap<makepad_csg_brep::FaceId, usize> = body_faces.iter().enumerate().map(|(i, &f)| (f, i)).collect();
            let sampled: Vec<_> = all
                .iter()
                .filter(|e| !e.smooth)
                .map(|e| {
                    let fnames: Vec<Vec<&makepad_csg_graph::edges::FaceName>> = names::edge_faces(b, e.id)
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|f| face_index.get(&f).and_then(|&i| names.get(i)))
                        .map(|ns| ns.iter().collect())
                        .collect();
                    (e.id, &e.points[..], fnames)
                })
                .collect();
            pieces = names::bevel_chain(&sampled, &pieces);
        }
        let mut kinds: Vec<&'static str> = pieces.iter().filter_map(|id| all.iter().find(|e| e.id == *id)).map(|e| shape_name(e.shape)).collect();
        kinds.sort_unstable();
        let how = if n.chain { " chain" } else if n.near.is_some() { " near" } else { "" };
        taken.push(BrepTaken { named: format!("edge({}, {}){how}", names::describe(&n.a), names::describe(&n.b)), kinds });
        for e in pieces {
            if !out.contains(&e) {
                out.push(e);
            }
        }
    }
    let edges: Vec<EdgeInfo> = all.iter().filter(|e| !e.smooth).cloned().collect();
    if sel.is_all() {
        return Ok(edges.iter().map(|e| e.id).collect());
    }
    let ys = edges.iter().flat_map(|e| e.points.iter().map(|p| p[1]));
    let (lo, hi) = ys.fold((f64::MAX, f64::MIN), |(l, h), y| (l.min(y), h.max(y)));
    let mut seam_ids: Option<HashSet<makepad_csg_brep::EdgeId>> = None;
    for f in &sel.any {
        if f.seam && seam_ids.is_none() {
            let names = names.ok_or_else(|| BrepError::Input("seam edges need the body's operand names".into()))?;
            let raw = names::seam_edges(b, names, seam_origin)?;
            // Keep only edges the blend kernel accepts as sharp (skip near-tangent/smooth seam
            // edges where co-cylindrical/co-planar faces meet within the kernel's 0.5° crease angle).
            let blendable: HashSet<makepad_csg_brep::EdgeId> = b.with_rollback(
                |body| {
                    let mut ok = HashSet::with_capacity(raw.len());
                    for &e in &raw {
                        if makepad_csg_brep::topology::edge::blend_edgeuse_or_why(k, body, e)
                            .ok()
                            .is_some_and(|r| r.is_ok())
                        {
                            ok.insert(e);
                        }
                    }
                    Ok(ok)
                },
                |_| false,
            )?;
            seam_ids = Some(blendable);
        }
        let hits: Vec<&EdgeInfo> = edges
            .iter()
            .filter(|e| (!f.seam || seam_ids.as_ref().is_some_and(|s| s.contains(&e.id))) && matches_filter(e, f, lo, hi))
            .collect();
        let mut picked_ids: Vec<makepad_csg_brep::EdgeId> = match f.near {
            Some(q) => {
                let d = |e: &EdgeInfo| polyline_dist_sq(&e.points, q);
                hits.iter().copied().min_by(|a, b| d(a).total_cmp(&d(b))).map(|e| e.id).into_iter().collect()
            }
            None => hits.iter().map(|e| e.id).collect(),
        };
        if f.chain && !picked_ids.is_empty() {
            let body_faces = names::faces_of(b)?;
            let face_index: HashMap<makepad_csg_brep::FaceId, usize> = body_faces.iter().enumerate().map(|(i, &fid)| (fid, i)).collect();
            let sampled: Vec<_> = all
                .iter()
                .filter(|e| !e.smooth)
                .map(|e| {
                    let fnames: Vec<Vec<&makepad_csg_graph::edges::FaceName>> = names::edge_faces(b, e.id)
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|fid| face_index.get(&fid).and_then(|&i| names.and_then(|ns| ns.get(i))))
                        .map(|ns| ns.iter().collect())
                        .collect();
                    (e.id, &e.points[..], fnames)
                })
                .collect();
            picked_ids = names::bevel_chain(&sampled, &picked_ids);
        }
        for id in picked_ids {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    if out.is_empty() {
        return Err(BrepError::Input(format!("no edge matches this selection ({} sharp edges on the body)", edges.len())));
    }
    Ok(out)
}

/// Origins of earlier `Fillet` steps whose swept-turn torus / corner patch touches an endpoint
/// vertex of `picked` (excluding `picked`'s own adjacent faces).
fn endpoint_pinched_torus_origins(b: &Body, picked: &[makepad_csg_brep::EdgeId], names: &[Names]) -> HashSet<Key> {
    use makepad_csg_brep::surface::surface::SurfaceKind;
    use makepad_csg_brep::topology::{edge, face::p2 as face2};
    use makepad_csg_graph::edges::Role;

    let mut picked_verts = HashSet::new();
    let mut picked_own_faces = HashSet::new();
    for &e in picked {
        if let Ok((v0, v1)) = edge::start_end_vertices(b, e) {
            picked_verts.insert(v0);
            picked_verts.insert(v1);
        }
        if let Ok(fs) = names::edge_faces(b, e) {
            picked_own_faces.extend(fs);
        }
    }
    if picked_verts.is_empty() {
        return HashSet::new();
    }
    let Ok(body_faces) = names::faces_of(b) else { return HashSet::new() };
    let face_idx: HashMap<FaceId, usize> = body_faces.iter().enumerate().map(|(i, &f)| (f, i)).collect();
    let mut origins = HashSet::new();
    for &e in b.edge_list() {
        let Ok((v0, v1)) = edge::start_end_vertices(b, e) else { continue };
        if !picked_verts.contains(&v0) && !picked_verts.contains(&v1) {
            continue;
        }
        let Ok(fs) = names::edge_faces(b, e) else { continue };
        for f in fs {
            if picked_own_faces.contains(&f) {
                continue;
            }
            let Some(&idx) = face_idx.get(&f) else { continue };
            let Some(fnames) = names.get(idx) else { continue };
            let is_torus = face2::surface(b, f)
                .ok()
                .flatten()
                .is_some_and(|s| matches!(s.kind(), SurfaceKind::Torus(_)));
            for n in fnames {
                if matches!(n.role, Role::Corner(..)) || (is_torus && matches!(n.role, Role::Blend(..))) {
                    origins.insert(n.origin);
                }
            }
        }
    }
    origins
}

/// Walk backward along single-input local bevel/identity-place steps from `start_key` in `prefix`
/// to locate the blocking earlier `BrepOp::Fillet` step whose key is in `blocking_origins`.
/// Returns `(blocking_step, intervening_steps_in_forward_order)`.
fn find_blocking_fillet_chain<'a>(
    prefix: &'a [BrepStep],
    start_key: Key,
    blocking_origins: &HashSet<Key>,
) -> Option<(&'a BrepStep, Vec<&'a BrepStep>)> {
    let mut between: Vec<&'a BrepStep> = Vec::new();
    let mut cur = start_key;
    for _ in 0..prefix.len() {
        let s = prefix.iter().find(|p| p.key == cur)?;
        if blocking_origins.contains(&s.key) && matches!(s.op, BrepOp::Fillet { .. }) && s.inputs.len() == 1 {
            between.reverse();
            return Some((s, between));
        }
        let allow_between = s.inputs.len() == 1
            && (matches!(s.op, BrepOp::Fillet { .. } | BrepOp::Chamfer { .. } | BrepOp::BevelVertex { .. })
                || identity_place(&s.op));
        if !allow_between {
            return None;
        }
        between.push(s);
        cur = s.inputs[0];
    }
    None
}

/// Expand `picked` along tangent-continuous sharp edges on `b` (so a deferred non-seam base
/// fillet automatically includes any newly rounded corner arc bridging two of its edges).
fn expand_tangent_chain(
    k: &Kernel,
    b: &mut Body,
    names: &[Names],
    picked: &[makepad_csg_brep::EdgeId],
) -> Result<Vec<makepad_csg_brep::EdgeId>, BrepError> {
    if picked.is_empty() {
        return Ok(Vec::new());
    }
    let all = query::edges(k, b)?;
    let body_faces = names::faces_of(b)?;
    let face_index: HashMap<FaceId, usize> = body_faces.iter().enumerate().map(|(i, &f)| (f, i)).collect();
    let sampled: Vec<_> = all
        .iter()
        .filter(|e| !e.smooth)
        .map(|e| {
            let fnames: Vec<Vec<&makepad_csg_graph::edges::FaceName>> = names::edge_faces(b, e.id)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|fid| face_index.get(&fid).and_then(|&i| names.get(i)))
                .map(|ns| ns.iter().collect())
                .collect();
            (e.id, &e.points[..], fnames)
        })
        .collect();
    Ok(names::bevel_chain(&sampled, picked))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MICRO_TUBE: f64 = 1.0 / 2048.0;

    fn micro_torus_cut(k: &mut Kernel) -> Result<Body, BrepError> {
        let s = MICRO_TUBE;
        let torus = ops::make_torus(k, 3.0 * s, s)?;
        let mut tool = ops::make_box(k, [2.0 * s, s, 4.0 * s])?;
        ops::place(k, &mut tool, [2.0 * s, 0.5 * s, 0.0], [0.0; 3])?;
        ops::boolean(k, ops::BoolMode::Difference, torus, tool)
    }

    fn on_kernel_stack(f: impl FnOnce() -> Result<(), BrepError> + Send + 'static) {
        std::thread::Builder::new().stack_size(stack_size())
            .spawn(|| guarded(stack_size(), &CancelToken::new(), None, f))
            .unwrap().join().unwrap().unwrap();
    }

    fn micro_torus_steps() -> Vec<BrepStep> {
        let s = MICRO_TUBE;
        let (torus, tool, placed, cut) = ([141; 32], [142; 32], [143; 32], [144; 32]);
        vec![
            BrepStep { key: torus, op: BrepOp::Torus { radius: 3.0 * s, tube: s }, inputs: vec![] },
            BrepStep { key: tool, op: BrepOp::Box { size: [2.0 * s, s, 4.0 * s] }, inputs: vec![] },
            BrepStep { key: placed, op: BrepOp::Place { at: [2.0 * s, 0.5 * s, 0.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![tool] },
            BrepStep { key: cut, op: BrepOp::Boolean { mode: BoolMode::Difference }, inputs: vec![torus, placed] },
        ]
    }

    /// Replaces the unchecked Fast body of `key` by one with a vertex moved off its edges.
    fn spoil(w: &mut Worker, key: Key) -> Result<(), BrepError> {
        let kept = w.bodies.get_mut(&(key, Modelling::Fast)).expect("the body to spoil is kept");
        let mut bad = ops::copy_body(&mut ops::new_kernel(Modelling::Exact), &kept.body, 1)?;
        let v = bad.vertex_list()[0];
        // Far enough that the check cannot take the gap into the vertex tolerance.
        bad.vertex_mut(v)?.point.x += 0.5;
        kept.body = Rc::new(bad);
        kept.trust = Trust::Unchecked;
        let invalid = ops::check_valid(&mut ops::new_kernel(Modelling::Exact), &kept.body, "spoiled body");
        assert!(matches!(invalid, Err(BrepError::Kernel(_))), "the moved vertex must fail the full check: {invalid:?}");
        Ok(())
    }

    #[test]
    fn fast_or_exact_retries_exact_once() {
        on_kernel_stack(|| {
            let mut w = Worker::new(Arc::default());
            let builds = Cell::new(0);
            let first = |_: &mut Worker, error| {
                builds.set(builds.get() + 1);
                Err::<(), _>(error)
            };
            let kernel = || BrepError::Kernel("fast".into());
            let input = BrepError::Input("bad dimension".into());
            let ok = w.fast_or_exact(Modelling::Fast, "test", false, |w| first(w, kernel()), |_| {
                builds.set(builds.get() + 1);
                Ok(())
            });
            assert_eq!((ok, builds.replace(0)), (Ok(()), 2), "one retry succeeds");
            let refused = w.fast_or_exact(Modelling::Fast, "test", false, |w| first(w, input.clone()), |_| panic!("retried Input"));
            assert_eq!((refused, builds.replace(0)), (Err(input), 1), "input errors take one build");
            let second = BrepError::Kernel("proofs".into());
            let failed = w.fast_or_exact(Modelling::Fast, "test", false, |w| first(w, kernel()), |w| first(w, second.clone()));
            assert_eq!((failed, builds.get()), (Err(second), 2), "two failures return the proofs-on error");
            assert_eq!(w.shared.fallbacks.load(Ordering::Relaxed), 2, "count both attempted retries");

            let shared = w.shared.clone();
            let counters = || (shared.fallbacks.load(Ordering::Relaxed), shared.fast_panics.load(Ordering::Relaxed));
            assert_eq!(counters(), (2, 0), "kernel errors do not count as panics");
            builds.set(0);
            let panic_build = |why: &'static str| -> Result<u8, BrepError> {
                builds.set(builds.get() + 1);
                panic!("{why}");
            };
            let result = w.fast_or_exact(Modelling::Fast, "test", false, |_| panic_build("fast panic"), |_| {
                builds.set(builds.get() + 1);
                Ok(7)
            });
            assert_eq!((result, builds.replace(0)), (Ok(7), 2), "Fast returns the single retry's answer");
            assert_eq!(counters(), (3, 1), "one Fast panic and one extra fallback");

            let result = caught(|| w.fast_or_exact(Modelling::Exact, "test", false, |_| panic_build("exact panic"), |_| panic!("retried Exact")));
            assert_eq!((result, builds.replace(0)), (Err(BrepError::Internal("exact panic".into())), 1), "Exact unwinds to the guard");
            assert_eq!(counters(), (3, 1), "an Exact panic changes neither counter");

            let result = caught(|| w.fast_or_exact(Modelling::Fast, "test", false, |_| panic_build("first panic"), |_| panic_build("second panic")));
            assert_eq!((result, builds.replace(0)), (Err(BrepError::Internal("second panic".into())), 2), "two panics return the retry's error");
            assert_eq!(counters(), (4, 2), "only the first panic in a pair is a Fast panic");
            for error in [BrepError::Cancelled, BrepError::Lost { index: 1, message: "lost".into() }] {
                let result = w.fast_or_exact(Modelling::Fast, "test", false, |w| first(w, error.clone()), |_| panic!("unexpected retry"));
                assert_eq!((result, builds.replace(0)), (Err(error), 1), "cancellation and lost selections return immediately");
            }

            let box_step = BrepStep { key: [1; 32], op: BrepOp::Box { size: [1.0; 3] }, inputs: vec![] };
            w.run(&[box_step], &Want::Body, &CancelToken::new(), Modelling::Fast)?;
            assert_eq!(counters(), (4, 2), "the same worker builds the next box on its first attempt");
            Ok(())
        });
    }

    /// Its rim takes a Fast shortcut, so its Fast body starts unchecked.
    fn filleted_disc_steps() -> [BrepStep; 2] {
        let top = EdgeSel { any: vec![EdgeFilter { top: true, ..EdgeFilter::default() }], ..EdgeSel::default() };
        [
            BrepStep { key: [1; 32], op: BrepOp::Cylinder { radius: 10.0, top_radius: 10.0, height: 30.0 }, inputs: vec![] },
            BrepStep { key: [2; 32], op: BrepOp::Fillet { radius: 2.0, edges: top, mode: makepad_csg_graph::FilletMode::Round, tension: None }, inputs: vec![[1; 32]] },
        ]
    }

    fn through_bore_steps(input: Key) -> [BrepStep; 2] {
        let bore = [134; 32];
        [
            BrepStep { key: bore, op: BrepOp::Cylinder { radius: 2.0, top_radius: 2.0, height: 40.0 }, inputs: vec![] },
            BrepStep { key: [135; 32], op: BrepOp::Boolean { mode: BoolMode::Difference }, inputs: vec![input, bore] },
        ]
    }

    #[test]
    fn a_checked_body_is_clean_on_the_next_check() {
        on_kernel_stack(|| {
            let mut w = Worker::new(Arc::default());
            let block = BrepStep { key: [131; 32], op: BrepOp::Box { size: [24.0, 8.0, 24.0] }, inputs: vec![] };
            let [bore, cut] = through_bore_steps(block.key);
            let key = (cut.key, Modelling::Fast);
            w.build_steps(&[block, bore, cut], &Want::Body, &CancelToken::new(), key.1)?;
            w.full_check(key, "bored box")?;
            w.full_check(key, "bored box")?;
            let body = &w.bodies[&key].body;
            let total = [body.face_list().len(), body.edge_list().len(), body.vertex_list().len()];
            assert_eq!(w.clean.last_clean(), total, "the second check reuses every face, edge and vertex neighbourhood");
            Ok(())
        });
    }

    #[test]
    fn a_warm_memo_still_fails_an_invalid_body() {
        on_kernel_stack(|| {
            use Modelling::{Exact, Fast};
            let mut w = Worker::new(Arc::default());
            let steps = micro_torus_steps();
            let cut = steps.last().unwrap().key;
            let cancel = CancelToken::new();
            w.build_steps(&steps, &Want::Body, &cancel, Exact)?;
            w.full_check((cut, Exact), "proved micro torus")?;
            let proved = w.clean.len();
            assert!(proved > 0, "the valid cut must warm the memo");
            w.build_steps(&steps, &Want::Body, &cancel, Fast)?;
            spoil(&mut w, cut)?;
            let result = w.full_check((cut, Fast), "spoiled micro torus");
            assert!(matches!(result, Err(BrepError::Kernel(_))), "the spoiled cut must fail the warm check: {result:?}");
            assert_eq!(w.clean.len(), proved, "the failed check keeps only the earlier proofs");
            Ok(())
        });
    }

    #[test]
    fn a_later_body_reuses_what_an_earlier_one_proved() {
        on_kernel_stack(|| {
            let mut w = Worker::new(Arc::default());
            let mut steps = filleted_disc_steps().to_vec();
            let round = steps[1].key;
            let cancel = CancelToken::new();
            w.build_steps(&steps, &Want::Body, &cancel, Modelling::Fast)?;
            w.full_check((round, Modelling::Fast), "filleted disc")?;
            let [bore, cut] = through_bore_steps(round);
            let key = (cut.key, Modelling::Fast);
            steps.extend([bore, cut]);
            w.build_steps(&steps, &Want::Body, &cancel, key.1)?;
            w.full_check(key, "bored filleted disc")?;
            let clean = w.clean.last_clean();
            assert!(clean[0] > 0, "the bore preserves previously proved face neighbourhoods: {clean:?}");
            Ok(())
        });
    }

    #[test]
    fn bounds_read_an_unchecked_body_without_checking_it() {
        on_kernel_stack(|| {
            use Modelling::{Exact, Fast};
            let mut w = Worker::new(Arc::default());
            let cancel = CancelToken::new();
            let steps = filleted_disc_steps();
            let round = steps[1].key;
            let checks = w.hand_out_checks;
            let Answer::Bounds(min, max) = w.run(&steps, &Want::Bounds, &cancel, Fast)? else { unreachable!() };
            assert_eq!(w.hand_out_checks, checks, "reading the filleted disc's bounds must leave hand_out_checks unchanged");
            assert!(w.bodies[&(round, Fast)].trust == Trust::Unchecked, "the fillet stays unchecked after the bounds read");
            let Answer::Measure(reference) = w.run(&steps, &Want::Measure, &cancel, Exact)? else { unreachable!() };
            for axis in 0..3 {
                assert!((min[axis] - reference.min[axis]).abs() <= 1e-6, "axis {axis}: Fast min {min:?}, Exact {:?}", reference.min);
                assert!((max[axis] - reference.max[axis]).abs() <= 1e-6, "axis {axis}: Fast max {max:?}, Exact {:?}", reference.max);
            }
            w.run(&steps, &Want::Mesh(0.05), &cancel, Fast)?;
            assert_eq!(w.hand_out_checks, checks + 1, "displaying the fillet checks it once");
            assert!(w.bodies[&(round, Fast)].trust == Trust::Checked, "the fillet passed its display check");

            let cut = micro_torus_steps();
            w.build_steps(&cut, &Want::Body, &cancel, Fast)?;
            spoil(&mut w, cut.last().unwrap().key)?;
            let fallbacks = w.shared.fallbacks.load(Ordering::Relaxed);
            w.run(&cut, &Want::Bounds, &cancel, Fast)?;
            assert_eq!(w.shared.fallbacks.load(Ordering::Relaxed), fallbacks, "the invalid cut can be boxed without a rebuild");
            w.run(&cut, &Want::Mesh(0.05), &cancel, Fast)?;
            assert_eq!(w.shared.fallbacks.load(Ordering::Relaxed), fallbacks + 1, "displaying the invalid cut rebuilds it in Exact");
            Ok(())
        });
    }

    #[test]
    fn a_body_that_fails_with_proofs_on_is_handed_out_once_with_a_note() {
        on_kernel_stack(|| {
            use Modelling::{Exact, Fast};
            let steps = filleted_disc_steps();
            let (block, round) = (steps[0].key, steps[1].key);
            let cancel = CancelToken::new();
            let mesh = Want::Mesh(0.05);
            let counts = |w: &Worker| (w.full_checks, w.shared.fallbacks.load(Ordering::Relaxed), w.shared.flawed.load(Ordering::Relaxed));
            let moved = [4; 32];
            let prefix = [
                steps[0].clone(),
                BrepStep { key: moved, op: BrepOp::Place { at: [1.0, 0.0, 0.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![block] },
            ];
            let mut retry = Worker::new(Arc::default());
            retry.fail_fast_step = Some(moved);
            retry.build_steps(&prefix, &mesh, &cancel, Fast)?;
            let alias = &retry.bodies[&(moved, Fast)];
            assert!(alias.trust == Trust::Exact && alias.verdict.is_none(), "the prefix retry must leave Exact trust and no verdict");
            assert!(Rc::ptr_eq(&alias.body, &retry.bodies[&(moved, Exact)].body), "the Fast key aliases the proofs-on body");
            retry.fail_check = Some(moved);
            for mode in [Fast, Exact] {
                assert!(matches!(retry.run(&prefix, &mesh, &cancel, mode)?, Answer::Mesh(_)));
                assert_eq!(counts(&retry), (0, 1, 0), "{mode:?}: only the prefix retry ran");
                assert_eq!(retry.shared.note((moved, mode), None), None);
            }
            let mut w = Worker::new(Arc::default());
            w.fail_check = Some(round);
            let Answer::Mesh(reference) = w.run(&steps, &mesh, &cancel, Exact)? else { unreachable!() };
            assert!(matches!(w.run(&steps, &Want::Measure, &cancel, Exact)?, Answer::Measure(_)));
            assert_eq!(counts(&w), (0, 0, 0), "Exact hands the fillet out unchecked");
            assert_eq!(w.shared.note((round, Exact), None), None);

            let Answer::Mesh(actual) = w.run(&steps, &mesh, &cancel, Fast)? else { unreachable!() };
            assert_eq!(counts(&w), (2, 1, 1), "Fast checks the fillet and its proofs-on rebuild once each");
            assert!(Rc::ptr_eq(&w.bodies[&(round, Fast)].body, &w.bodies[&(round, Exact)].body), "the handed-out body is the Exact allocation");
            assert_eq!(actual.vertices, reference.vertices, "handed-out mesh positions");
            assert_eq!(actual.triangles, reference.triangles, "handed-out mesh connectivity");
            assert_eq!(w.shared.note((round, Fast), None), Some(StepNote::FailsFullCheck));
            assert_eq!(w.shared.note((round, Exact), None), None, "the Fast retry leaves Exact silent");
            assert!(matches!(w.run(&steps, &Want::Measure, &cancel, Fast)?, Answer::Measure(_)));
            let placed = [3; 32];
            let mut placed_steps = steps.to_vec();
            placed_steps.push(BrepStep { key: placed, op: BrepOp::Place { at: [0.0; 3], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![round] });
            w.run(&placed_steps, &Want::Measure, &cancel, Fast)?;
            assert_eq!(w.shared.note((placed, Fast), None), Some(StepNote::FailsFullCheck), "identity placement inherits the flaw");
            assert_eq!(counts(&w), (2, 1, 1), "later reads and identity placement reuse the verdict");

            let mut control = Worker::new(Arc::default());
            for mode in [Exact, Fast] {
                assert!(matches!(control.run(&steps, &mesh, &cancel, mode)?, Answer::Mesh(_)));
                assert_eq!(control.shared.note((round, mode), None), None);
                assert_eq!(counts(&control), (usize::from(mode == Fast), 0, 0), "{mode:?}: the unaltered fillet passes");
            }
            Ok(())
        });
    }

    #[test]
    fn a_handed_out_body_that_fails_rebuilds_its_chain_once() {
        on_kernel_stack(|| {
            use Modelling::{Exact, Fast};
            let mut w = Worker::new(Arc::default());
            let cancel = CancelToken::new();
            let mut steps = micro_torus_steps();
            let cut = steps.last().unwrap().key;
            let moved = [145; 32];
            let translation = BrepOp::Place { at: [MICRO_TUBE, 0.0, 0.0], rotate: [0.0; 3], scale: [1.0; 3] };
            steps.push(BrepStep { key: moved, op: translation.clone(), inputs: vec![cut] });
            w.build_steps(&steps[..steps.len() - 1], &Want::Body, &cancel, Fast)?;
            spoil(&mut w, cut)?;
            w.build_steps(&steps, &Want::Body, &cancel, Fast)?;
            let mut proof = ops::new_kernel(Exact);
            // A second branch holds the very same spoiled cut through an identity placement.
            // It stays unchecked when the first branch is handed out.
            let identity = BrepOp::Place { at: [0.0; 3], rotate: [0.0; 3], scale: [1.0; 3] };
            let alias = [146; 32];
            let mut branch = steps[..steps.len() - 1].to_vec();
            branch.push(BrepStep { key: alias, op: identity.clone(), inputs: vec![cut] });
            w.build_steps(&branch, &Want::Body, &cancel, Fast)?;
            assert!(Rc::ptr_eq(&w.bodies[&(alias, Fast)].body, &w.bodies[&(cut, Fast)].body), "the branch holds the spoiled cut");
            assert_eq!((w.hand_out_checks, w.shared.fallbacks.load(Ordering::Relaxed)), (0, 0), "building steps did not check the cut");
            let Answer::Body(body) = w.run(&steps, &Want::Body, &cancel, Fast)? else { unreachable!() };
            ops::check_valid(&mut proof, &body, "rebuilt answer")?;
            ops::check_valid(&mut proof, &w.bodies[&(cut, Fast)].body, "rebuilt middle cut")?;
            assert!(Rc::ptr_eq(&w.bodies[&(cut, Fast)].body, &w.bodies[&(cut, Exact)].body), "a later branch starts from the Exact cut");
            assert_eq!(w.shared.fallbacks.load(Ordering::Relaxed), 1, "one retry for the chain");
            w.run(&steps, &Want::Measure, &cancel, Fast)?;
            assert_eq!((w.hand_out_checks, w.shared.fallbacks.load(Ordering::Relaxed)), (1, 1), "another read neither checks nor rebuilds the proved body");
            w.audit();

            let boxes = [
                BrepStep { key: [21; 32], op: BrepOp::Box { size: [1.0; 3] }, inputs: vec![] },
                BrepStep { key: [22; 32], op: BrepOp::Box { size: [2.0; 3] }, inputs: vec![] },
            ];
            for step in &boxes {
                w.run(std::slice::from_ref(step), &Want::Body, &cancel, Exact)?;
            }
            assert!(boxes.iter().all(|s| w.bodies[&(s.key, Exact)].trust == Trust::Exact), "each Exact box keeps Exact trust");
            assert_eq!(w.hand_out_checks, 1, "Exact boxes add no hand-out check");

            let failed = [147; 32];
            branch.push(BrepStep { key: failed, op: translation.clone(), inputs: vec![alias] });
            w.fail_fast_step = Some(failed);
            let Answer::Measure(recovered) = w.run(&branch, &Want::Measure, &cancel, Fast)? else { unreachable!() };
            let Answer::Measure(reference) = w.run(&branch, &Want::Measure, &cancel, Exact)? else { unreachable!() };
            assert_eq!(recovered, reference, "a step refused on the unchecked cut returns the Exact measure");
            assert_eq!((w.shared.fallbacks.load(Ordering::Relaxed), w.hand_out_checks), (2, 1), "the prefix retry alone proved the second answer");
            assert!(Rc::ptr_eq(&w.bodies[&(alias, Fast)].body, &w.bodies[&(alias, Exact)].body), "the prefix retry replaced its input");
            w.audit();

            // Make a fresh cut, reusing the already-built tool and torus.
            steps.pop();
            let checked_cut = [148; 32];
            steps.last_mut().unwrap().key = checked_cut;
            w.run(&steps, &Want::Body, &cancel, Fast)?;
            assert!(w.bodies[&(checked_cut, Fast)].trust == Trust::Checked, "the fresh cut passed Level 2");
            let placed = [149; 32];
            steps.push(BrepStep { key: placed, op: identity, inputs: vec![checked_cut] });
            w.build_steps(&steps, &Want::Body, &cancel, Fast)?;
            assert!(w.bodies[&(placed, Fast)].trust == Trust::Checked, "identity placement inherits Checked before hand-out");
            w.fast = Shortcuts::EXACT;
            let next = [150; 32];
            steps.push(BrepStep { key: next, op: translation, inputs: vec![placed] });
            w.build_steps(&steps, &Want::Body, &cancel, Fast)?;
            assert!(w.last_fast_hits == [0; 4] && w.bodies[&(next, Fast)].trust == Trust::Unchecked,
                "a zero-hit move of a checked Fast input requires a new check");
            for step in &boxes {
                w.build_steps(std::slice::from_ref(step), &Want::Body, &cancel, Fast)?;
            }
            assert!(boxes.iter().all(|s| w.bodies[&(s.key, Fast)].trust == Trust::Exact), "zero-hit primitives have Exact ancestry");
            Ok(())
        });
    }

    #[test]
    fn small_tangent_cut_keeps_its_trim_proofs() {
        on_kernel_stack(|| {
            let mut k = ops::new_kernel(Modelling::Fast);
            let body = micro_torus_cut(&mut k)?;
            let counts = hits(&k);
            eprintln!("micro torus default floor Fast: {counts:?}");
            assert_eq!(counts[3], 0, "S5 must retain the trim-image proof on small trims");
            ops::check_valid(&mut ops::new_kernel(Modelling::Exact), &body, "direct tangent cut")
        });

        let s = MICRO_TUBE;
        let (torus, tool, placed, cut) = ([141; 32], [142; 32], [143; 32], [144; 32]);
        let steps = vec![
            BrepStep { key: torus, op: BrepOp::Torus { radius: 3.0 * s, tube: s }, inputs: vec![] },
            BrepStep { key: tool, op: BrepOp::Box { size: [2.0 * s, s, 4.0 * s] }, inputs: vec![] },
            BrepStep { key: placed, op: BrepOp::Place { at: [2.0 * s, 0.5 * s, 0.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![tool] },
            BrepStep { key: cut, op: BrepOp::Boolean { mode: BoolMode::Difference }, inputs: vec![torus, placed] },
        ];
        let before = fallbacks();
        engine_for(Modelling::Fast).measure(steps).expect("worker measures the tangent cut");
        assert_eq!(fallbacks(), before, "the small tangent cut succeeds on its first Fast build");
    }

    fn moved_box_steps() -> Vec<BrepStep> {
        let mut steps = vec![BrepStep { key: [0; 32], op: BrepOp::Box { size: [10.0; 3] }, inputs: vec![] }];
        for n in 1..=3 {
            let op = BrepOp::Place { at: [1.0, 0.0, 0.0], rotate: [0.0; 3], scale: [1.0; 3] };
            steps.push(BrepStep { key: [n; 32], op, inputs: vec![[n - 1; 32]] });
        }
        steps
    }

    fn kept_weight(steps: &[BrepStep], mode: Modelling) -> Result<usize, BrepError> {
        let mut scratch = Worker::new(Arc::default());
        scratch.build_steps(steps, &Want::Bounds, &CancelToken::new(), mode)?;
        Ok(scratch.bodies[&(steps.last().unwrap().key, mode)].weight)
    }

    #[test]
    fn a_kept_body_sheds_its_trim_caches_and_answers_the_same() {
        fn key(name: &str) -> Key {
            let mut key = [0; 32];
            key[..name.len()].copy_from_slice(name.as_bytes());
            key
        }

        fn cached_faces(body: &Body) -> usize {
            body.faces().iter().filter(|(_, f)| f.surface.as_ref().is_some_and(|s| s.has_trim_cache())).count()
        }

        fn assert_shed(w: &Worker, property: &str) {
            w.audit();
            for (key, kept) in &w.bodies {
                assert_eq!(cached_faces(&kept.body), 0, "{property}: kept body {key:?} has a trim cache");
            }
        }

        fn compare<T: Eq + std::fmt::Debug>(workers: &mut [Worker; 2], steps: &[BrepStep], want: Want, property: &str, bits: impl Fn(Answer) -> T) {
            let cancel = CancelToken::new();
            let [untouched, shed] = workers.each_mut().map(|w| {
                w.run(steps, &want, &cancel, Modelling::Exact).map(&bits).map_err(|e| e.to_string())
            });
            assert_eq!(untouched, shed, "P3: {property}");
        }

        fn mesh_and_measure(workers: &mut [Worker; 2], steps: &[BrepStep], part: &str) {
            compare(workers, steps, Want::Mesh(0.05), &format!("{part} mesh"), |answer| {
                let Answer::Mesh(m) = answer else { unreachable!() };
                let bits = |p: &makepad_csg_math::Vec3d| [p.x, p.y, p.z].map(f64::to_bits);
                (m.vertices.iter().map(bits).collect::<Vec<_>>(), m.triangles.clone(),
                    m.tags.clone(), m.corner_normals.iter().map(bits).collect::<Vec<_>>())
            });
            compare(workers, steps, Want::Measure, &format!("{part} measure"), |answer| {
                let Answer::Measure(m) = answer else { unreachable!() };
                (m.volume.to_bits(), m.area.to_bits(), m.min.map(f64::to_bits), m.max.map(f64::to_bits), m.faces, m.edges)
            });
        }

        on_kernel_stack(|| {
            let (block, hollow) = (key("demo block"), key("demo hollow"));
            let housing = [
                BrepStep { key: block, op: BrepOp::Box { size: [96.0, 30.0, 96.0] }, inputs: vec![] },
                BrepStep { key: hollow, op: BrepOp::Shell { thickness: 2.4, open: Open::Bottom }, inputs: vec![block] },
            ];
            let mode = Modelling::Exact;
            let cancel = CancelToken::new();
            let mut workers = [Worker::new(Arc::default()), Worker::new(Arc::default())];
            workers[0].keep_trim_caches = true;
            for w in &mut workers {
                w.build_steps(&housing, &Want::Body, &cancel, mode)?;
            }
            let original = &workers[0].bodies[&(hollow, mode)].body;
            assert_eq!(cached_faces(original), 11, "P1: all 11 faces of the untouched hollow retain a build cache");
            assert_shed(&workers[1], "P1");
            let copy = ops::copy_body(&mut ops::new_kernel(mode), original, 1)?;
            assert_eq!(cached_faces(&copy), 0, "P2: an ordinary copy of the untouched hollow starts without trim caches");
            drop(copy);

            mesh_and_measure(&mut workers, &housing, "housing");
            compare(&mut workers, &housing, Want::Centroid, "housing centroid", |answer| {
                let Answer::Centroid(p) = answer else { unreachable!() };
                p.map(f64::to_bits)
            });
            compare(&mut workers, &housing, Want::Entities, "housing edges and faces", |answer| {
                let Answer::Entities(edges, faces) = answer else { unreachable!() };
                let point = |p: P3| p.map(f64::to_bits);
                let bits = |e: BrepEntity| (e.id, e.kind, e.size.to_bits(), point(e.at), e.normal.map(point),
                    e.convex, e.smooth, e.radius.map(f64::to_bits), e.names, e.faces, e.points.into_iter().map(point).collect::<Vec<_>>());
                (edges.into_iter().map(bits).collect::<Vec<_>>(), faces.into_iter().map(bits).collect::<Vec<_>>())
            });
            compare(&mut workers, &housing, Want::At([0.0, 15.0, 0.0], 0.05), "pick at the centre of the housing's top face", |answer| {
                let Answer::At(pick) = answer else { unreachable!() };
                (pick.face, pick.off.to_bits(), pick.edge, pick.chain)
            });

            let bottom = EdgeSel { any: vec![EdgeFilter { bottom: true, ..EdgeFilter::default() }], ..EdgeSel::default() };
            for (name, op) in [
                ("bottom fillet", BrepOp::Fillet { radius: 1.0, edges: bottom, mode: makepad_csg_graph::FilletMode::Round, tension: None }),
                ("second shell", BrepOp::Shell { thickness: 0.8, open: Open::Bottom }),
            ] {
                let mut steps = housing.to_vec();
                steps.push(BrepStep { key: key(name), op, inputs: vec![hollow] });
                workers[0].build_steps(&steps, &Want::Body, &cancel, mode)
                    .unwrap_or_else(|err| panic!("P3: {name} must build on the untouched hollow: {err}"));
                let faces = workers[0].bodies[&(key(name), mode)].body.face_list().len();
                eprintln!("P3: {name} built on the untouched hollow with {faces} faces");
                mesh_and_measure(&mut workers, &steps, name);
            }

            assert_shed(&workers[1], "P4");
            let original = &workers[0].bodies[&(hollow, mode)].body;
            assert_eq!(cached_faces(original), 11, "P4: reads and modelling preserve all 11 build caches on the untouched hollow");
            let mut fast = Worker::new(Arc::default());
            fast.run(&housing, &Want::Mesh(0.05), &cancel, Modelling::Fast)?;
            assert_shed(&fast, "Fast after mesh hand-out");
            assert_eq!(query::shed_trim_caches(original), 11, "P1: shedding the untouched hollow removes all 11 build caches");
            Ok(())
        });
    }

    #[test]
    fn a_heavy_body_gives_way_before_many_light_ones() {
        on_kernel_stack(|| {
            let mode = Modelling::Exact;
            let cancel = CancelToken::new();
            let mut w = Worker::new(Arc::default());
            w.keep_bytes = usize::MAX;
            let [block, shell, hollow] = ["demo block", "demo hollow", "second shell"].map(|name| {
                let mut key = [0; 32];
                key[..name.len()].copy_from_slice(name.as_bytes());
                key
            });
            let housing = [
                BrepStep { key: block, op: BrepOp::Box { size: [96.0, 30.0, 96.0] }, inputs: vec![] },
                BrepStep { key: shell, op: BrepOp::Shell { thickness: 2.4, open: Open::Bottom }, inputs: vec![block] },
                BrepStep { key: hollow, op: BrepOp::Shell { thickness: 0.8, open: Open::Bottom }, inputs: vec![shell] },
            ];
            let bits = |m: BrepMeasure| (m.volume.to_bits(), m.area.to_bits(), m.min.map(f64::to_bits), m.max.map(f64::to_bits), m.faces, m.edges);
            let Answer::Measure(first) = w.run(&housing, &Want::Measure, &cancel, mode)? else { unreachable!() };
            w.audit();
            let weights = [block, shell, hollow].map(|key| w.bodies[&(key, mode)].weight);
            let box_weight = weights[0];
            let housing_bytes: usize = weights.iter().sum();
            assert!(housing_bytes > 3 * box_weight, "H={housing_bytes}, W={box_weight}, housing weights={weights:?}");
            w.keep_bytes = 30 * box_weight;

            let boxes: Vec<_> = (1..=30u8).map(|n| BrepStep {
                key: [n; 32], op: BrepOp::Box { size: [f64::from(n), 1.0, 1.0] }, inputs: vec![],
            }).collect();
            let mut first_eviction = None;
            for (i, step) in boxes.iter().enumerate() {
                let n = i + 1;
                let before: Vec<_> = w.bodies.iter().map(|(&key, b)| (key, b.used)).collect();
                w.run(std::slice::from_ref(step), &Want::Bounds, &cancel, mode)?;
                w.audit();
                assert_eq!(w.bodies[&(step.key, mode)].weight, box_weight, "the current box is kept at W");
                assert!(w.body_bytes <= w.keep_bytes, "the boxes fit after eviction");
                let oldest_kept = w.bodies.values().map(|b| b.used).min().unwrap();
                for &(key, used) in &before {
                    if !w.bodies.contains_key(&key) {
                        assert!(used < oldest_kept, "an evicted entry must be older than every kept one");
                        first_eviction.get_or_insert((n, before.len() + 1));
                    }
                }
                if housing_bytes + n * box_weight <= w.keep_bytes {
                    assert_eq!(w.bodies.len(), housing.len() + n, "all entries survive while their weights fit");
                }
            }
            let (n, at_insert) = first_eviction.expect("the heavy housing must give way");
            assert_eq!(n, w.keep_bytes.saturating_sub(housing_bytes) / box_weight + 1, "the first box that crosses the byte budget evicts");
            assert!(at_insert <= 30, "a count of 30 would still have kept all {at_insert} entries");
            assert!(!w.bodies.contains_key(&(hollow, mode)), "the hollow gave way");
            assert!(boxes.iter().all(|s| w.bodies.contains_key(&(s.key, mode))), "all thirty light boxes survived");

            let Answer::Measure(rebuilt) = w.run(&housing, &Want::Measure, &cancel, mode)? else { unreachable!() };
            w.audit();
            assert_eq!(bits(rebuilt), bits(first), "rebuilding the hollow gives the same measure bit for bit");
            assert!(w.bodies.contains_key(&(hollow, mode)) && w.body_bytes <= w.keep_bytes, "the rebuilt hollow fits");
            let evicted = housing_bytes.div_ceil(box_weight);
            for (i, step) in boxes.iter().enumerate() {
                assert_eq!(w.bodies.contains_key(&(step.key, mode)), i >= evicted, "the oldest {evicted} boxes make room for the housing");
            }

            w.keep_bytes = w.bodies[&(hollow, mode)].weight - 1;
            let Answer::Measure(alone) = w.run(&housing, &Want::Measure, &cancel, mode)? else { unreachable!() };
            w.audit();
            assert_eq!(bits(alone), bits(first), "the over-budget hollow still answers");
            assert!(w.bodies.len() == 1 && w.bodies.contains_key(&(hollow, mode)), "only the current answer remains");
            assert!(w.body_bytes > w.keep_bytes && w.over_alone, "the hollow exceeds the budget alone");
            w.run(&boxes[..1], &Want::Bounds, &cancel, mode)?;
            w.audit();
            assert!(!w.bodies.contains_key(&(hollow, mode)) && w.bodies.contains_key(&(boxes[0].key, mode)), "the next box replaces the hollow");
            assert!(w.body_bytes <= w.keep_bytes && !w.over_alone, "the box fits again");
            Ok(())
        });
    }

    #[test]
    fn committed_bodies_survive_drafts() {
        on_kernel_stack(|| {
            let boxes = |range: std::ops::Range<u8>| -> Vec<BrepStep> {
                range.map(|n| BrepStep { key: [n; 32], op: BrepOp::Box { size: [1.0 + f64::from(n), 1.0, 1.0] }, inputs: vec![] }).collect()
            };
            let mode = Modelling::Exact;
            let engine = Arc::new(Engine::default());
            let exact = engine.for_mode(mode);
            let mut w = Worker::new(engine.shared.clone());
            let cancel = CancelToken::new();
            let recipe = boxes(0..30);
            let weight = kept_weight(&recipe[..1], mode)?;
            w.keep_bytes = 64 * weight;
            let measure = |w: &mut Worker, step: &BrepStep| -> Result<_, BrepError> {
                let Answer::Measure(m) = w.run(std::slice::from_ref(step), &Want::Measure, &cancel, mode)? else { unreachable!() };
                assert_eq!(w.bodies[&(step.key, mode)].weight, weight, "boxes of different sizes have the same weight");
                Ok(m)
            };
            let built = |w: &Worker, keys: &[Key]| keys.iter().all(|k| w.bodies.contains_key(&(*k, mode)));
            let committed: Vec<_> = recipe.iter().map(|s| s.key).collect();
            for step in &recipe {
                measure(&mut w, step).expect("the committed boxes build");
            }
            exact.keep(committed.clone());
            for step in boxes(30..60) {
                measure(&mut w, &step).expect("the first draft builds");
            }
            for step in boxes(60..90) {
                measure(&mut w, &step).expect("the second draft builds");
            }
            w.audit();
            assert!(built(&w, &committed), "all committed boxes must survive both drafts");
            assert!(!built(&w, &[[30; 32]]), "the oldest draft box must give way first");
            let recent: Vec<_> = (56..90).map(|n| [n; 32]).collect();
            assert!(built(&w, &recent), "the newest 34 draft boxes must fill the remaining slots");

            exact.keep([committed, recent].concat());
            let answer = measure(&mut w, &boxes(90..91)[0]).expect("the draft must answer even with all 64 bodies protected");
            assert!((answer.volume - 91.0).abs() < 1e-6, "the answer must measure the new box");
            assert!(built(&w, &[[90; 32]]), "the current answer must survive eviction");
            assert!(!built(&w, &[[0; 32]]), "the oldest protected box must make room for the answer");

            exact.keep(vec![[1; 32]]);
            measure(&mut w, &boxes(91..92)[0]).expect("a draft after the committed set changes builds");
            w.audit();
            assert!(built(&w, &[[1; 32]]) && !built(&w, &[[2; 32]]), "replacing the set must release the previous build's other keys");
            Ok(())
        });
    }

    #[test]
    fn a_kept_answer_builds_nothing() {
        on_kernel_stack(|| {
            let steps = moved_box_steps();
            let cancel = CancelToken::new();
            for mode in [Modelling::Exact, Modelling::Fast] {
                let mut w = Worker::new(Arc::default());
                w.keep_bytes = 2 * kept_weight(&steps[..1], mode)?;
                let key = (steps.last().unwrap().key, mode);
                let Answer::Measure(first) = w.run(&steps, &Want::Measure, &cancel, mode)? else { unreachable!() };
                assert_eq!(w.steps_built, steps.len());
                assert!(!w.bodies.contains_key(&(steps[0].key, mode)), "the prefix was evicted");
                w.shared.forget_measure(key);
                let checks = w.hand_out_checks;
                let Answer::Measure(second) = w.run(&steps, &Want::Measure, &cancel, mode)? else { unreachable!() };
                assert_eq!(second, first);
                assert_eq!(Shared::recent(&w.shared.measures, key, None), Some(first), "the repeat republishes the measure");
                assert_eq!(w.steps_built, steps.len(), "the repeat builds nothing in {mode:?}");
                assert_eq!(w.hand_out_checks, checks, "the repeat reuses the verdict");
            }
            Ok(())
        });
    }

    #[test]
    fn an_edit_builds_only_what_its_last_step_needs() {
        on_kernel_stack(|| {
            let mode = Modelling::Exact;
            let mut w = Worker::new(Arc::default());
            let cancel = CancelToken::new();
            let mut steps = moved_box_steps();
            w.keep_bytes = 2 * kept_weight(&steps[..1], mode)?;
            w.run(&steps, &Want::Bounds, &cancel, mode)?;
            let built = w.steps_built;
            let input = (steps[2].key, mode);
            let stamp = w.bodies[&input].used;
            let edited = [4; 32];
            steps[3] = BrepStep { key: edited, op: BrepOp::Place { at: [2.0, 0.0, 0.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![input.0] };
            w.run(&steps, &Want::Bounds, &cancel, mode)?;
            assert_eq!(w.steps_built - built, 1, "only the edited placement needs building");
            assert!(w.bodies[&input].used > stamp, "its kept input was touched");

            let block = steps[0].key;
            assert!(!w.bodies.contains_key(&(block, mode)), "the second input to the intersection was evicted");
            steps.push(BrepStep { key: [5; 32], op: BrepOp::Boolean { mode: BoolMode::Intersection }, inputs: vec![edited, block] });
            let built = w.steps_built;
            w.run(&steps, &Want::Bounds, &cancel, mode)?;
            assert_eq!(w.steps_built - built, 2, "the intersection and its evicted direct input");
            Ok(())
        });
    }

    #[test]
    fn names_resolve_after_their_ancestors_were_evicted() {
        on_kernel_stack(|| {
            let mode = Modelling::Exact;
            let cancel = CancelToken::new();
            let mut steps = moved_box_steps();
            let top = FaceName { origin: steps[0].key, role: Role::Named(Face::Top) };
            let pull = [4; 32];
            let input = steps.last().unwrap().key;
            steps.push(BrepStep { key: pull, op: BrepOp::Pull { face: top.clone(), by: 1.0 }, inputs: vec![input] });
            let weight = kept_weight(&steps[..1], mode)?;
            let read = |budget| -> Result<_, BrepError> {
                let mut w = Worker::new(Arc::default());
                w.keep_bytes = usize::saturating_mul(budget, weight);
                w.run(&steps[..steps.len() - 1], &Want::Bounds, &cancel, mode)?;
                if budget == 1 {
                    assert_eq!(w.bodies.len(), 1);
                    assert!(w.bodies[&(input, mode)].names.is_none(), "the named selection must walk past its kept input");
                }
                let Answer::Measure(measure) = w.run(&steps, &Want::Measure, &cancel, mode)? else { unreachable!() };
                let taken = w.shared.held()[&(pull, mode)].clone();
                let Answer::Entities(_, faces) = w.run(&steps, &Want::Entities, &cancel, mode)? else { unreachable!() };
                assert!(faces.iter().any(|f| f.names.contains(&top)), "the pulled face still answers its original name");
                Ok((measure, taken, faces))
            };
            assert_eq!(read(1)?, read(usize::MAX)?, "the selection, resulting body and named faces match");
            Ok(())
        });
    }

    #[test]
    fn an_exact_retry_above_an_evicted_ancestor_aliases_what_it_holds() {
        on_kernel_stack(|| {
            use Modelling::{Exact, Fast};
            let mut steps = filleted_disc_steps().to_vec();
            let (a, b, c) = (steps[0].key, steps[1].key, [3; 32]);
            steps.push(BrepStep { key: c, op: BrepOp::Place { at: [1.0, 0.0, 0.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![b] });
            let cancel = CancelToken::new();
            let weight = kept_weight(&steps[..2], Exact)?;
            for fail_during_build in [false, true] {
                let engine = Arc::new(Engine::default());
                engine.for_mode(Exact).keep(vec![b]);
                let mut w = Worker::new(engine.shared.clone());
                w.keep_bytes = 2 * weight;
                for mode in [Exact, Fast] {
                    w.run(&steps[..2], &Want::Bounds, &cancel, mode)?;
                }
                assert!(!w.bodies.contains_key(&(a, Exact)) && !w.bodies.contains_key(&(a, Fast)), "both ancestor entries were evicted");
                assert!(w.bodies[&(b, Fast)].trust == Trust::Unchecked);
                w.keep_bytes = 3 * weight;
                if fail_during_build {
                    w.fail_fast_step = Some(c);
                } else {
                    w.run(&steps, &Want::Bounds, &cancel, Fast)?;
                    w.fail_check = Some(c);
                }
                let built = w.steps_built;
                let stamp = w.bodies[&(b, Exact)].used;
                w.run(&steps, &Want::Body, &cancel, Fast)?;
                assert_eq!(w.steps_built - built, 1, "only the Exact answer was built");
                assert_eq!(w.shared.fallbacks.load(Ordering::Relaxed), 1);
                for key in [b, c] {
                    assert!(Rc::ptr_eq(&w.bodies[&(key, Fast)].body, &w.bodies[&(key, Exact)].body), "the held Exact body is shared");
                }
                assert!(w.bodies[&(b, Exact)].used > stamp, "the walk touched its kept Exact input");
                assert!(!w.bodies.contains_key(&(a, Fast)), "the retry did not recreate its evicted ancestor");
            }
            Ok(())
        });
    }

    #[test]
    fn a_kept_measure_is_read_without_the_worker() {
        on_kernel_stack(|| {
            let engine = Arc::new(Engine::default());
            let exact = engine.for_mode(Modelling::Exact);
            let key = [17; 32];
            let centre = [7.0, -5.0, 11.0];
            let steps = [
                BrepStep { key: [16; 32], op: BrepOp::Box { size: [2.0, 3.0, 4.0] }, inputs: vec![] },
                BrepStep { key, op: BrepOp::Place { at: centre, rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![[16; 32]] },
            ];
            let mut worker = Worker::new(engine.shared.clone());
            let Answer::Measure(value) = worker.run(&steps, &Want::Measure, &CancelToken::new(), Modelling::Exact)? else { unreachable!() };
            assert!((value.volume - 24.0).abs() < 1e-6, "placed box volume: {}", value.volume);
            assert!((value.area - 52.0).abs() < 1e-6, "placed box area: {}", value.area);
            assert_eq!(worker.bodies[&(key, Modelling::Exact)].centroid, None, "the measure leaves the centroid pending");
            let Answer::Centroid(p) = worker.run(&steps, &Want::Centroid, &CancelToken::new(), Modelling::Exact)? else { unreachable!() };
            assert!(p.iter().zip(centre).all(|(got, want)| (got - want).abs() < 1e-6), "placed box centroid: {p:?}");
            drop(worker);
            assert_eq!(exact.measured(key), Some(value));
            assert_eq!(exact.measured([18; 32]), None, "the unbuilt key has no measure");
            assert_eq!(engine.for_mode(Modelling::Fast).measured(key), None, "each mode has its own body");
            assert!(engine.jobs.get().is_none(), "neither lookup started a worker");
            Ok(())
        });
    }

    #[test]
    fn engine_keeps_fast_and_exact_apart() {
        use makepad_csg_brep::geom::attribute::ObjectKey;
        use makepad_csg_brep::topology::brep_data_write::{write_brep_to_file, FromBrepEnv};
        use makepad_csg_brep::topology::{database_io::FileType, loopuse::notify_ref};

        let key = [11; 32];
        let size = [3.0, 4.0, 5.0];
        let steps = vec![BrepStep { key, op: BrepOp::Box { size }, inputs: vec![] }];
        let engine = Arc::new(Engine::default());
        let (tx, rx) = channel();
        assert!(engine.jobs.set(Mutex::new(tx)).is_ok());
        let shared = engine.shared.clone();
        let worker = std::thread::Builder::new().stack_size(stack_size()).spawn(move || {
            let mut w = Worker::new(shared);
            serve(rx, &mut w);
            assert_eq!(w.shared.fallbacks.load(Ordering::Relaxed), 0, "mode-isolation builds needed no fallback");
            let exact = &w.bodies[&(key, Modelling::Exact)].body;
            assert!(!Rc::ptr_eq(exact, &w.bodies[&(key, Modelling::Fast)].body), "distinct builds of the same step");
            let mut k = ops::renewed(&w.kernel, seed(&key), Modelling::Exact);
            let fresh = ops::make_box(&mut k, size).unwrap();
            let bytes = |b: &Body| {
                let env = FromBrepEnv {
                    attributes: b.attribute_store(), key_of: &notify_ref, records: &Default::default(),
                    curve_key: &|_| ObjectKey(0), uv_curve_key: &|_| ObjectKey(0), surface_key: &|_| ObjectKey(0),
                };
                write_brep_to_file(&k, b, &env, FileType::Binary).unwrap()
            };
            assert!(bytes(exact) == bytes(&fresh), "Exact body has the same binary geometry and topology as a fresh Exact build");
        }).unwrap();
        let fast = engine.for_mode(Modelling::Fast);
        let exact = engine.for_mode(Modelling::Exact);
        let f = fast.mesh(steps.clone(), 0.05, None).unwrap();
        assert!(fast.built(&[key]) && !exact.built(&[key]), "only Fast holds the step");
        assert!(fast.taken(key).is_some() && exact.taken(key).is_none(), "selection reads are per mode");
        let e = exact.mesh(steps, 0.05, None).unwrap();
        assert!(exact.built(&[key]), "Exact built its own step");
        assert!(!Arc::ptr_eq(&e, &f), "the meshes at the same chord belong to different builds");
        drop((fast, exact, engine));
        worker.join().unwrap();
    }

    #[test]
    fn draft_mesh_skips_hand_out_and_subsequent_mesh_validates_and_evicts_stale_draft() {
        on_kernel_stack(|| {
            let steps = filleted_disc_steps();
            let key = steps[1].key;
            let chord = 0.2;
            let cancel = CancelToken::new();
            let engine = Arc::new(Engine::default());
            let mut w = Worker::new(engine.shared.clone());

            // 1. DraftMesh in Fast mode skips hand_out validation and leaves Trust::Unchecked.
            let Answer::Mesh(draft) = w.run(&steps, &Want::DraftMesh(chord), &cancel, Modelling::Fast)? else {
                unreachable!()
            };
            assert!(!draft.triangles.is_empty(), "draft mesh has triangles");
            assert_eq!(w.hand_out_checks, 0, "DraftMesh must skip full_check hand_out");
            assert!(w.bodies[&(key, Modelling::Fast)].trust == Trust::Unchecked, "body remains unchecked after DraftMesh");
            assert!(w.meshes.contains_key(&((key, Modelling::Fast), chord.to_bits())));

            // 2. Subsequent committed Want::Mesh runs hand_out; if Fast fails validation, Exact
            //    repairs it and evicts the cached draft mesh so the repaired mesh is returned.
            w.fail_check = Some(key);
            let Answer::Mesh(exact_mesh) = w.run(&steps, &Want::Mesh(chord), &cancel, Modelling::Fast)? else {
                unreachable!()
            };
            assert_eq!(w.hand_out_checks, 1, "committed Want::Mesh validates via hand_out");
            assert_eq!(w.shared.fallbacks.load(Ordering::Relaxed), 1, "Exact repair ran once");
            assert!(w.bodies[&(key, Modelling::Fast)].trust == Trust::Exact, "repaired body aliases Exact");
            assert!(!Arc::ptr_eq(&draft, &exact_mesh), "stale draft mesh was evicted and remeshed from repaired Exact body");
            Ok(())
        });
    }

    #[test]
    fn identity_place_propagates_checked_and_nested_seam_blend_refuses_without_exact_retry() {
        use makepad_csg_graph::edges::{EdgeFilter, EdgeSel};
        on_kernel_stack(|| {
            let cancel = CancelToken::new();
            let engine = Arc::new(Engine::default());
            let mut w = Worker::new(engine.shared.clone());

            // Base box cut by hole 1 (filleted 2 mm), then cut by overlapping hole 2 (`merge2` pattern),
            // wrapped in an identity `Place` (`merged_done = m.brep.place(merged_body, {})`).
            let k_box = [101; 32];
            let k_c1 = [102; 32];
            let k_cut1 = [103; 32];
            let k_fil1 = [104; 32];
            let k_c2 = [105; 32];
            let k_cut2 = [106; 32];
            let k_done = [107; 32];
            let seam_sel = EdgeSel { any: vec![EdgeFilter { seam: true, ..EdgeFilter::default() }], named: Vec::new() };
            let identity = BrepOp::Place { at: [0.0; 3], rotate: [0.0; 3], scale: [1.0; 3] };

            let base_steps = vec![
                BrepStep { key: k_box, op: BrepOp::Box { size: [60.0, 20.0, 60.0] }, inputs: vec![] },
                BrepStep { key: k_c1, op: BrepOp::Cylinder { radius: 10.0, top_radius: 10.0, height: 20.0 }, inputs: vec![] },
                BrepStep { key: [108; 32], op: BrepOp::Place { at: [0.0, 10.0, 0.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![k_c1] },
                BrepStep { key: k_cut1, op: BrepOp::Boolean { mode: BoolMode::Difference }, inputs: vec![k_box, [108; 32]] },
                BrepStep { key: k_fil1, op: BrepOp::Fillet { radius: 2.0, edges: seam_sel.clone(), mode: makepad_csg_graph::FilletMode::Round, tension: None }, inputs: vec![k_cut1] },
                BrepStep { key: k_c2, op: BrepOp::Cylinder { radius: 10.0, top_radius: 10.0, height: 20.0 }, inputs: vec![] },
                BrepStep { key: [109; 32], op: BrepOp::Place { at: [12.0, 10.0, 0.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![k_c2] },
                BrepStep { key: k_cut2, op: BrepOp::Boolean { mode: BoolMode::Difference }, inputs: vec![k_fil1, [109; 32]] },
                BrepStep { key: k_done, op: identity, inputs: vec![k_cut2] },
            ];

            // 1. Committed Mesh validates `k_done` and must propagate `Checked` back to `k_cut2`.
            let _ = w.run(&base_steps, &Want::Mesh(0.2), &cancel, Modelling::Fast)?;
            assert!(
                w.bodies[&(k_cut2, Modelling::Fast)].trust != Trust::Unchecked,
                "hand_out on identity Place must propagate Checked to underlying merged_body"
            );

            // 2. Valid 1.0 mm seam fillet on nested `k_cut2` must pick `k_cut2`'s seam (not `k_cut1`'s already-filleted seam).
            let mut ok_steps = base_steps[..8].to_vec();
            ok_steps.push(BrepStep { key: [110; 32], op: BrepOp::Fillet { radius: 1.0, edges: seam_sel.clone(), mode: makepad_csg_graph::FilletMode::Round, tension: None }, inputs: vec![k_cut2] });
            let _ = w.run(&ok_steps, &Want::Body, &cancel, Modelling::Fast)?;

            // 3. Oversized 15.0 mm seam fillet on verified `k_cut2` must refuse cleanly in Fast WITHOUT triggering Exact retry!
            let fallbacks_before = w.shared.fallbacks.load(Ordering::Relaxed);
            let mut bad_steps = base_steps[..8].to_vec();
            bad_steps.push(BrepStep { key: [111; 32], op: BrepOp::Fillet { radius: 15.0, edges: seam_sel, mode: makepad_csg_graph::FilletMode::Round, tension: None }, inputs: vec![k_cut2] });
            let err = match w.run(&bad_steps, &Want::Body, &cancel, Modelling::Fast) {
                Err(e) => e,
                Ok(_) => panic!("15mm seam fillet must be refused"),
            };
            assert!(matches!(err, BrepError::Input(_)), "geometric blend refusal should short-circuit as Input, got: {err:?}");
            assert_eq!(
                w.shared.fallbacks.load(Ordering::Relaxed),
                fallbacks_before,
                "clean geometric blend refusal on verified merged_body must not trigger Exact chain retry"
            );
            Ok(())
        });
    }

    /// A recipe's evaluated body from a worker of the test's own.
    fn evaluated(w: &mut Worker, steps: &[BrepStep], mode: Modelling) -> Result<EvaluatedBody, BrepError> {
        let Answer::FaceMesh(mesh, tri_face, faces) = w.run(steps, &Want::FaceMesh(0.05), &CancelToken::new(), mode)? else { unreachable!() };
        Ok(EvaluatedBody { mesh, tri_face, faces, features: FeatureMap::of(steps) })
    }

    /// The first triangle of the face named `face` of the recipe's first step.
    fn triangle_on(body: &EvaluatedBody, origin: Key, face: Face) -> usize {
        let name = FaceName { origin, role: Role::Named(face) };
        let id = body.faces.iter().find(|f| f.names.contains(&name)).expect("the named face").id;
        body.tri_face.iter().position(|f| *f == id).expect("a triangle of the face")
    }

    #[test]
    fn tri_face_exposed_and_valid_for_every_triangle() {
        on_kernel_stack(|| {
            let cancel = CancelToken::new();
            let boxed = BrepStep { key: [1; 32], op: BrepOp::Box { size: [40.0, 30.0, 20.0] }, inputs: vec![] };
            let shelled = BrepStep { key: [3; 32], op: BrepOp::Shell { thickness: 2.0, open: Open::Top }, inputs: vec![[1; 32]] };
            let parts: [(&str, Vec<BrepStep>); 3] = [("box", vec![boxed.clone()]), ("filleted disc", filleted_disc_steps().to_vec()), ("shelled box", vec![boxed, shelled])];
            for (part, steps) in parts {
                let mut w = Worker::new(Arc::default());
                let body = evaluated(&mut w, &steps, Modelling::Exact)?;
                assert!(!body.mesh.triangles.is_empty(), "{part}: a mesh");
                assert_eq!(body.tri_face.len(), body.mesh.triangles.len(), "{part}: one face per triangle");
                let ids: HashSet<u32> = body.faces.iter().map(|f| f.id).collect();
                assert_eq!(ids.len(), body.faces.len(), "{part}: face ids are distinct");
                assert!(body.tri_face.iter().all(|f| ids.contains(f)), "{part}: every triangle lies on a face of the body");
                let meshed: HashSet<u32> = body.tri_face.iter().copied().collect();
                assert_eq!(meshed, ids, "{part}: every face has triangles");
                // The exposed mesh is the one `mesh` hands out at the chord, and a second ask rebuilds nothing.
                let Answer::Mesh(shown) = w.run(&steps, &Want::Mesh(0.05), &cancel, Modelling::Exact)? else { unreachable!() };
                assert!(Arc::ptr_eq(&shown, &body.mesh), "{part}: one tessellation serves the view and the faces");
                let again = evaluated(&mut w, &steps, Modelling::Exact)?;
                assert!(Arc::ptr_eq(&again.mesh, &body.mesh) && Arc::ptr_eq(&again.tri_face, &body.tri_face), "{part}: a kept answer is handed out again");
                // Every face anchors, and its anchor finds it again on the same body.
                for face in &body.faces {
                    let tri = body.tri_face.iter().position(|f| *f == face.id).unwrap();
                    let (anchor, frame) = body.durable_face_for_triangle(tri).unwrap_or_else(|| panic!("{part}: face {} ({:?}) has no durable name", face.id, face.names));
                    if let Some(n) = face.normal {
                        assert!((0..3).all(|k| (frame.normal[k] - n[k]).abs() < 1e-9), "{part}: flat face {} frame normal {:?}, exact {n:?}", face.id, frame.normal);
                    }
                    let found = match body.resolve_durable_face(&anchor, Some(frame)) {
                        FaceResolve::Resolved { face_index, frame: back } => face_index == face.id && (0..3).all(|k| (back.origin[k] - frame.origin[k]).abs() < 1e-9 && (back.u[k] - frame.u[k]).abs() < 1e-9 && (back.normal[k] - frame.normal[k]).abs() < 1e-9),
                        FaceResolve::Ambiguous { candidates } => candidates.iter().any(|(id, _)| *id == face.id),
                        FaceResolve::Missing => false,
                    };
                    assert!(found, "{part}: face {} is not found by its own anchor {anchor:?}", face.id);
                }
                assert_eq!(body.durable_face_for_triangle(body.tri_face.len()), None, "{part}: a triangle out of range");
            }
            Ok(())
        });
    }

    #[test]
    fn durable_face_survives_box_widen_plus_10mm() {
        on_kernel_stack(|| {
            let (narrow, wide) = ([21; 32], [22; 32]);
            let mut w = Worker::new(Arc::default());
            let before = evaluated(&mut w, &[BrepStep { key: narrow, op: BrepOp::Box { size: [40.0, 30.0, 20.0] }, inputs: vec![] }], Modelling::Exact)?;
            let (anchor, old) = before.durable_face_for_triangle(triangle_on(&before, narrow, Face::Right)).expect("the right face anchors");
            assert_eq!(anchor, DurableFaceRef { feature: FeatureRef { id: "box".into(), instance: 0 }, role: Role::Named(Face::Right) });
            let near = |a: P3, b: P3| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6);
            assert!(near(old.origin, [20.0, 0.0, 0.0]) && near(old.normal, [1.0, 0.0, 0.0]), "the anchor's frame: {old:?}");

            // Ten millimetres wider: another key, so the face's own name is another.
            let after = evaluated(&mut w, &[BrepStep { key: wide, op: BrepOp::Box { size: [50.0, 30.0, 20.0] }, inputs: vec![] }], Modelling::Exact)?;
            assert!(after.faces.iter().all(|f| f.names.iter().all(|n| n.origin == wide)), "the widened box's names carry its new key");
            let FaceResolve::Resolved { face_index, frame: new } = after.resolve_durable_face(&anchor, Some(old)) else { panic!("the right face resolves on the widened box") };
            assert_eq!(face_index, after.tri_face[triangle_on(&after, wide, Face::Right)], "it is the widened box's right face");
            assert!(near(new.origin, [25.0, 0.0, 0.0]) && near(new.normal, [1.0, 0.0, 0.0]), "the face moved 5 mm out: {new:?}");
            assert!(near(new.u, old.u) && near(new.v, old.v), "the tangents hold: {:?} {:?}", old.u, new.u);
            let delta = old.delta_to(&new);
            for p in [[20.0, 3.0, 4.0], [20.0, -15.0, 10.0], [22.5, 7.0, -1.0]] {
                let moved = [0, 1, 2].map(|i| delta[i][0] * p[0] + delta[i][1] * p[1] + delta[i][2] * p[2] + delta[i][3]);
                assert!(near(moved, [p[0] + 5.0, p[1], p[2]]), "{p:?} rides the face to {moved:?}");
            }
            // The left face moved the other way, and its anchor follows it there.
            let left = DurableFaceRef { role: Role::Named(Face::Left), ..anchor };
            let FaceResolve::Resolved { frame, .. } = after.resolve_durable_face(&left, None) else { panic!("the left face resolves") };
            assert!(near(frame.origin, [-25.0, 0.0, 0.0]), "the left face: {frame:?}");
            Ok(())
        });
    }

    #[test]
    fn durable_face_split_returns_ambiguous_never_jumps_opposite_wall() {
        on_kernel_stack(|| {
            let body_key = [31; 32];
            let block = BrepStep { key: body_key, op: BrepOp::Box { size: [40.0, 30.0, 20.0] }, inputs: vec![] };
            let mut w = Worker::new(Arc::default());
            let before = evaluated(&mut w, std::slice::from_ref(&block), Modelling::Exact)?;
            let (anchor, old) = before.durable_face_for_triangle(triangle_on(&before, body_key, Face::Right)).expect("the right face anchors");
            // A tool across the right wall, taller than the block: `depth` along Z of the wall goes.
            let notched = |depth: f64| {
                let (tool, placed, cut) = ([depth as u8; 32], [depth as u8 + 1; 32], [depth as u8 + 2; 32]);
                vec![
                    block.clone(),
                    BrepStep { key: tool, op: BrepOp::Box { size: [10.0, 40.0, depth] }, inputs: vec![] },
                    BrepStep { key: placed, op: BrepOp::Place { at: [20.0, 0.0, 0.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![tool] },
                    BrepStep { key: cut, op: BrepOp::Boolean { mode: BoolMode::Difference }, inputs: vec![body_key, placed] },
                ]
            };
            // A 4 mm slot leaves the wall in two pieces, 2 mm either side of the middle.
            let slotted = evaluated(&mut w, &notched(4.0), Modelling::Exact)?;
            let FaceResolve::Ambiguous { mut candidates } = slotted.resolve_durable_face(&anchor, Some(old)) else {
                panic!("a split face is ambiguous: {:?}", slotted.resolve_durable_face(&anchor, Some(old)))
            };
            assert_eq!(candidates.len(), 2, "the two pieces of the wall");
            candidates.sort_by(|a, b| a.1.origin[2].total_cmp(&b.1.origin[2]));
            for ((_, frame), z) in candidates.iter().zip([-6.0, 6.0]) {
                assert!((frame.origin[0] - 20.0).abs() < 1e-6 && (frame.origin[2] - z).abs() < 1e-6 && frame.normal[0] > 1.0 - 1e-9, "a piece of the right wall at z {z}: {frame:?}");
            }
            // A 40 mm one takes the whole wall: the face at x = 15 is the tool's, and the block's
            // left wall still stands at x = -20. Neither answers for the right one.
            let cleared = evaluated(&mut w, &notched(40.0), Modelling::Exact)?;
            assert!(cleared.faces.iter().any(|f| f.normal.is_some_and(|n| n[0] > 0.99) && (f.at[0] - 15.0).abs() < 1e-6), "the cut left a wall at x = 15");
            assert_eq!(cleared.resolve_durable_face(&anchor, Some(old)), FaceResolve::Missing, "a face cut away is missing");
            let left = DurableFaceRef { role: Role::Named(Face::Left), ..anchor.clone() };
            assert!(matches!(cleared.resolve_durable_face(&left, None), FaceResolve::Resolved { frame, .. } if (frame.origin[0] + 20.0).abs() < 1e-6), "the left wall is still its own");
            // A feature the recipe does not have is missing too.
            let other = DurableFaceRef { feature: FeatureRef { id: "cylinder".into(), instance: 0 }, ..anchor };
            assert_eq!(slotted.resolve_durable_face(&other, None), FaceResolve::Missing, "an unknown feature");
            Ok(())
        });
    }

    #[test]
    fn features_name_steps_by_structure_not_dimensions() {
        let steps = |w: f64, r: f64| {
            let key = |n: u8| [n.wrapping_add((w + r) as u8); 32];
            let all = EdgeSel::default();
            vec![
                BrepStep { key: key(1), op: BrepOp::Box { size: [w, 30.0, 20.0] }, inputs: vec![] },
                BrepStep { key: key(2), op: BrepOp::Box { size: [5.0, 5.0, w] }, inputs: vec![] },
                BrepStep { key: key(3), op: BrepOp::Boolean { mode: BoolMode::Difference }, inputs: vec![key(1), key(2)] },
                BrepStep { key: key(4), op: BrepOp::Fillet { radius: r, edges: all, mode: makepad_csg_graph::FilletMode::Round, tension: None }, inputs: vec![key(3)] },
            ]
        };
        let (a, b) = (steps(40.0, 2.0), steps(50.0, 3.0));
        let (fa, fb) = (FeatureMap::of(&a), FeatureMap::of(&b));
        let names: Vec<(&str, u32)> = a.iter().map(|s| fa.get(&s.key).map(|f| (f.id.as_str(), f.instance)).unwrap()).collect();
        assert_eq!(names, [("box", 0), ("box", 1), ("box/boolean", 0), ("box/boolean/fillet", 0)]);
        for (x, y) in a.iter().zip(&b) {
            assert_ne!(x.key, y.key, "the edit changed every key");
            assert_eq!(fa.get(&x.key), fb.get(&y.key), "and no feature");
        }
        assert_eq!((fa.len(), fa.get(&[0; 32])), (4, None), "a key outside the recipe has no feature");
    }

    #[test]
    fn vertex_bevel_chamfer_and_round_on_box_and_l_bracket_and_curved_corner() {
        on_kernel_stack(|| {
            use makepad_csg_cad::{Seg, Shape, Sketch};
            use makepad_csg_graph::edges::VertexName;
            let open_edges = |mesh: &TriMesh| -> usize {
                let mut directed = std::collections::HashMap::<(u32, u32), i32>::new();
                for tri in &mesh.triangles {
                    for (a, c) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                        if a < c {
                            *directed.entry((a, c)).or_default() += 1;
                        } else {
                            *directed.entry((c, a)).or_default() -= 1;
                        }
                    }
                }
                directed.values().filter(|&&n| n != 0).count()
            };

            let k_box = [61; 32];
            let block = BrepStep { key: k_box, op: BrepOp::Box { size: [20.0, 20.0, 20.0] }, inputs: vec![] };
            let corner_sel = |faces: &[Face]| VertexSel {
                named: vec![VertexName {
                    faces: faces.iter().map(|&f| FaceName { origin: k_box, role: Role::Named(f) }).collect(),
                    near: None,
                }],
                near: Vec::new(),
            };

            let mut w = Worker::new(Arc::default());

            // 1. Single box corner chamfer: exact volume = 8000 - d^3 / 6, 7 faces, watertight, Role::Corner named.
            let d = 4.0;
            let k_ch = [62; 32];
            let ch_steps = vec![
                block.clone(),
                BrepStep {
                    key: k_ch,
                    op: BrepOp::BevelVertex {
                        size: d,
                        round: false,
                        vertices: corner_sel(&[Face::Top, Face::Front, Face::Right]),
                    },
                    inputs: vec![k_box],
                },
            ];
            let ch = evaluated(&mut w, &ch_steps, Modelling::Fast)?;
            let Answer::Measure(ch_m) = w.run(&ch_steps, &Want::Measure, &CancelToken::default(), Modelling::Fast)? else {
                panic!("expected measure")
            };
            let want_ch_vol = 8000.0 - (d * d * d) / 6.0;
            assert!((ch_m.volume - want_ch_vol).abs() < 0.05, "chamfer vol {} vs {want_ch_vol}", ch_m.volume);
            assert_eq!(ch_m.faces, 7, "box with 1 chamfered corner has 7 faces");
            assert_eq!(open_edges(&ch.mesh), 0, "chamfered box must be watertight");
            let has_corner_name = ch.faces.iter().any(|f| {
                f.names.iter().any(|n| n.origin == k_ch && matches!(&n.role, Role::Corner(r) if r.len() >= 3))
            });
            assert!(has_corner_name, "new chamfer face must carry Role::Corner");

            // 2. Single box corner round: exact spherical dome face, volume strictly between chamfer & box, watertight.
            let k_rd = [63; 32];
            let rd_steps = vec![
                block.clone(),
                BrepStep {
                    key: k_rd,
                    op: BrepOp::BevelVertex {
                        size: d,
                        round: true,
                        vertices: corner_sel(&[Face::Top, Face::Front, Face::Right]),
                    },
                    inputs: vec![k_box],
                },
            ];
            let rd = evaluated(&mut w, &rd_steps, Modelling::Fast)?;
            let Answer::Measure(rd_m) = w.run(&rd_steps, &Want::Measure, &CancelToken::default(), Modelling::Fast)? else {
                panic!("expected measure")
            };
            assert!(
                rd_m.volume > want_ch_vol + 0.2 && rd_m.volume < 8000.0 - 0.2,
                "spherical round vol {} should sit strictly between chamfer {want_ch_vol} and box 8000",
                rd_m.volume
            );
            assert_eq!(rd_m.faces, 7, "box with 1 rounded corner has 7 faces");
            assert_eq!(open_edges(&rd.mesh), 0, "rounded box must be watertight");
            let has_sphere_corner = rd.faces.iter().any(|f| {
                f.kind == "sphere"
                    && f.names.iter().any(|n| n.origin == k_rd && matches!(&n.role, Role::Corner(r) if r.len() >= 3))
            });
            assert!(has_sphere_corner, "rounded corner must be an analytic sphere face with Role::Corner: {:?}", rd.faces);

            // 3. Two adjacent corners chamfered and rounded simultaneously; overlap refused when 2*size >= edge_len.
            let two_sel = VertexSel {
                named: vec![
                    VertexName {
                        faces: [Face::Top, Face::Front, Face::Right].iter().map(|&f| FaceName { origin: k_box, role: Role::Named(f) }).collect(),
                        near: None,
                    },
                    VertexName {
                        faces: [Face::Top, Face::Front, Face::Left].iter().map(|&f| FaceName { origin: k_box, role: Role::Named(f) }).collect(),
                        near: None,
                    },
                ],
                near: Vec::new(),
            };
            let k_two = [64; 32];
            let two_steps = vec![
                block.clone(),
                BrepStep { key: k_two, op: BrepOp::BevelVertex { size: 3.0, round: true, vertices: two_sel.clone() }, inputs: vec![k_box] },
            ];
            let two = evaluated(&mut w, &two_steps, Modelling::Fast)?;
            assert_eq!(open_edges(&two.mesh), 0, "2-corner rounded box must be watertight");
            assert_eq!(two.faces.len(), 8, "2 rounded corners -> 8 faces");

            let k_overlap = [65; 32];
            let overlap_steps = vec![
                block.clone(),
                BrepStep { key: k_overlap, op: BrepOp::BevelVertex { size: 11.0, round: false, vertices: two_sel }, inputs: vec![k_box] },
            ];
            let Err(err) = w.run(&overlap_steps, &Want::Body, &CancelToken::default(), Modelling::Fast) else {
                panic!("expected overlap refusal")
            };
            assert!(err.to_string().contains("meet on the shared edge"), "expected overlap refusal, got: {err}");

            // 4. L-bracket: concave inner corner refused; outer corner rounded cleanly without clipping inner arm.
            let k_l = [66; 32];
            let l_sketch = Sketch::new(vec![Shape::Polygon {
                points: vec![
                    [0.0, 0.0],
                    [20.0, 0.0],
                    [20.0, 8.0],
                    [8.0, 8.0],
                    [8.0, 20.0],
                    [0.0, 20.0],
                ],
                fillet: 0.0,
            }]);
            let l_step = BrepStep {
                key: k_l,
                op: BrepOp::Extrude { sketch: l_sketch, plane: makepad_csg_graph::Plane::Xz, height: 10.0, both: false },
                inputs: vec![],
            };
            let k_l_outer = [67; 32];
            let l_outer_steps = vec![
                l_step.clone(),
                BrepStep {
                    key: k_l_outer,
                    op: BrepOp::BevelVertex {
                        size: 2.0,
                        round: true,
                        vertices: VertexSel { named: vec![], near: vec![[0.0, 10.0, 0.0]] },
                    },
                    inputs: vec![k_l],
                },
            ];
            let l_out = evaluated(&mut w, &l_outer_steps, Modelling::Fast)?;
            assert_eq!(open_edges(&l_out.mesh), 0, "L-bracket outer rounded corner must be watertight");

            let k_l_concave = [71; 32];
            let l_concave_steps = vec![
                l_step,
                BrepStep {
                    key: k_l_concave,
                    op: BrepOp::BevelVertex {
                        size: 2.0,
                        round: false,
                        vertices: VertexSel { named: vec![], near: vec![[8.0, 10.0, -8.0]] },
                    },
                    inputs: vec![k_l],
                },
            ];
            let Err(conc_err) = w.run(&l_concave_steps, &Want::Body, &CancelToken::default(), Modelling::Fast) else {
                panic!("expected concave corner refusal")
            };
            assert!(conc_err.to_string().contains("concave"), "expected concave refusal, got: {conc_err}");

            // 5. Curved-edge convex corner (D-shape extruded): both chamfer and round succeed watertight.
            let k_d = [68; 32];
            let d_sketch = Sketch::new(vec![Shape::Path {
                start: [0.0, -10.0],
                segs: vec![
                    Seg::Line([0.0, 10.0]),
                    Seg::ArcThrough { through: [10.0, 0.0], to: [0.0, -10.0] },
                ],
            }]);
            let d_step = BrepStep {
                key: k_d,
                op: BrepOp::Extrude { sketch: d_sketch, plane: makepad_csg_graph::Plane::Xz, height: 12.0, both: false },
                inputs: vec![],
            };
            for (idx, round) in [(69u8, false), (70u8, true)] {
                let d_steps = vec![
                    d_step.clone(),
                    BrepStep {
                        key: [idx; 32],
                        op: BrepOp::BevelVertex {
                            size: 2.0,
                            round,
                            vertices: VertexSel { named: vec![], near: vec![[0.0, 12.0, 10.0]] },
                        },
                        inputs: vec![k_d],
                    },
                ];
                let d_res = evaluated(&mut w, &d_steps, Modelling::Fast)?;
                assert_eq!(open_edges(&d_res.mesh), 0, "D-shape curved corner (round={round}) must be watertight");
            }
            Ok(())
        });
    }

    #[test]
    fn boss_vertical_corner_fillet_and_chamfer_succeed_over_base_seam_fillet() {
        on_kernel_stack(|| {
            let open_edges = |mesh: &TriMesh| -> usize {
                let mut directed = std::collections::HashMap::<(u32, u32), i32>::new();
                for tri in &mesh.triangles {
                    for (a, c) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                        if a < c {
                            *directed.entry((a, c)).or_default() += 1;
                        } else {
                            *directed.entry((c, a)).or_default() -= 1;
                        }
                    }
                }
                directed.values().filter(|&&n| n != 0).count()
            };
            let mut w = Worker::new(Arc::default());
            let (k_base0, k_base, k_boss0, k_boss, k_union, k_seam, k_top) = (
                [180; 32], [181; 32], [182; 32], [183; 32], [184; 32], [185; 32], [186; 32],
            );
            let seam_sel = EdgeSel {
                any: vec![EdgeFilter { seam: true, ..Default::default() }],
                named: Vec::new(),
            };
            let top_sel = EdgeSel {
                any: vec![EdgeFilter { top: true, ..Default::default() }],
                named: Vec::new(),
            };
            let prefix_base = |seam_r: f64, seam_key: Key, top_key: Key| -> Vec<BrepStep> {
                vec![
                    BrepStep { key: k_base0, op: BrepOp::Box { size: [200.0, 30.0, 140.0] }, inputs: vec![] },
                    BrepStep { key: k_base, op: BrepOp::Place { at: [0.0, 15.0, 0.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![k_base0] },
                    BrepStep { key: k_boss0, op: BrepOp::Box { size: [80.0, 35.0, 50.0] }, inputs: vec![] },
                    BrepStep { key: k_boss, op: BrepOp::Place { at: [0.0, 47.5, 0.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![k_boss0] },
                    BrepStep { key: k_union, op: BrepOp::Boolean { mode: BoolMode::Union }, inputs: vec![k_base, k_boss] },
                    BrepStep {
                        key: seam_key,
                        op: BrepOp::Fillet { radius: seam_r, edges: seam_sel.clone(), mode: makepad_csg_graph::FilletMode::Round, tension: None },
                        inputs: vec![k_union],
                    },
                    BrepStep {
                        key: top_key,
                        op: BrepOp::Fillet { radius: 5.0, edges: top_sel.clone(), mode: makepad_csg_graph::FilletMode::Round, tension: None },
                        inputs: vec![seam_key],
                    },
                ]
            };

            // 1. Stack all 4 vertical corner chains sequentially over an 8 mm base seam fillet + 5 mm top fillet.
            let corners = [
                ([190; 32], [-40.0, 49.0, 25.0]),
                ([191; 32], [40.0, 49.0, 25.0]),
                ([192; 32], [40.0, 49.0, -25.0]),
                ([193; 32], [-40.0, 49.0, -25.0]),
            ];
            let mut steps = prefix_base(8.0, k_seam, k_top);
            let mut prev = k_top;
            for (ci, (ckey, near_pt)) in corners.into_iter().enumerate() {
                let sel = EdgeSel {
                    any: vec![EdgeFilter { near: Some(near_pt), chain: true, ..Default::default() }],
                    named: Vec::new(),
                };
                steps.push(BrepStep {
                    key: ckey,
                    op: BrepOp::Fillet { radius: 3.0, edges: sel, mode: makepad_csg_graph::FilletMode::Round, tension: None },
                    inputs: vec![prev],
                });
                let res = evaluated(&mut w, &steps, Modelling::Fast)
                    .unwrap_or_else(|e| panic!("vertical corner {ci} fillet failed: {e}"));
                assert_eq!(open_edges(&res.mesh), 0, "corner {ci} mesh must be watertight");
                let names = w.names_of(&steps, &ckey, &CancelToken::default(), Modelling::Fast)?;
                assert!(
                    names.iter().any(|ns| ns.iter().any(|n| n.origin == ckey)),
                    "corner {ci} blend faces must keep their step origin"
                );
                assert!(
                    names.iter().any(|ns| ns.iter().any(|n| n.origin == k_seam)),
                    "replayed base seam faces must keep their seam origin"
                );
                prev = ckey;
            }

            // 2. Oversized 6 mm vertical fillet (> 5 mm top fillet) surfaces the exact NoRoom fit hint.
            let mut over_steps = prefix_base(8.0, k_seam, k_top);
            over_steps.push(BrepStep {
                key: [194; 32],
                op: BrepOp::Fillet {
                    radius: 6.0,
                    edges: EdgeSel {
                        any: vec![EdgeFilter { near: Some([-40.0, 49.0, 25.0]), chain: true, ..Default::default() }],
                        named: Vec::new(),
                    },
                    mode: makepad_csg_graph::FilletMode::Round,
                    tension: None,
                },
                inputs: vec![k_top],
            });
            let Err(over_err) = w.run(&over_steps, &Want::Body, &CancelToken::default(), Modelling::Fast) else {
                panic!("6 mm vertical fillet over 5 mm top fillet should refuse")
            };
            assert!(
                over_err.to_string().contains("fits up to 4.9 mm"),
                "expected 4.9 mm fit hint, got: {over_err}"
            );

            // 3. Vertical corner chamfer also succeeds cleanly over the base seam fillet + top fillet.
            let mut ch_steps = prefix_base(8.0, k_seam, k_top);
            ch_steps.push(BrepStep {
                key: [195; 32],
                op: BrepOp::Chamfer {
                    size: 2.0,
                    edges: EdgeSel {
                        any: vec![EdgeFilter { near: Some([-40.0, 49.0, 25.0]), chain: true, ..Default::default() }],
                        named: Vec::new(),
                    },
                },
                inputs: vec![k_top],
            });
            let ch_res = evaluated(&mut w, &ch_steps, Modelling::Fast)?;
            assert_eq!(open_edges(&ch_res.mesh), 0, "vertical corner chamfer must be watertight");

            // 4. Changing the base seam radius (8 mm -> 5 mm) with downstream vertical corner fillets rebuilds cleanly.
            let mut resized = prefix_base(5.0, [196; 32], [197; 32]);
            resized.push(BrepStep {
                key: [198; 32],
                op: BrepOp::Fillet {
                    radius: 3.0,
                    edges: EdgeSel {
                        any: vec![EdgeFilter { near: Some([-40.0, 49.0, 25.0]), chain: true, ..Default::default() }],
                        named: Vec::new(),
                    },
                    mode: makepad_csg_graph::FilletMode::Round,
                    tension: None,
                },
                inputs: vec![[197; 32]],
            });
            let resized_res = evaluated(&mut w, &resized, Modelling::Fast)?;
            assert_eq!(open_edges(&resized_res.mesh), 0, "resized base seam with vertical corner must be watertight");
            Ok(())
        });
    }
}
