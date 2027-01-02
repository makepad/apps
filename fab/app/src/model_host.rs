//! The model worker: a strand owning the [`Session`] (the model
//! document, its evaluator, its file). The UI, the chat and external agents
//! send it tool calls; it answers each with the reply text and, when the
//! head moved, the rebuilt viewport scene, so the view follows every batch
//! live without the UI thread ever evaluating anything.
//!
//! Main-loop cost: posting a job is a strand submit; a finished job arrives as
//! one action carrying an `Arc<Scene>` the shell swaps in.

use crate::elec_host::{merge_files, DocsWrite};
use crate::plate_scene;
use crate::review::{self, PreparedReview};
use fab::api::{FitGap, FitPick, PlateFit, PlateView};
use fab::fab_sdf_engine::makepad_csg_sdf::clay::ClayIsland;
use fab::model::Scene;
use fab_ai::{Author, RenderRequest, Session};
use fab_model::eval::Evaluated;
use fab_printability::SurfaceOverlay;
use fab_model::params::PValue;
use fab_model::program::ScriptEnv;
use fab_model::Head;
use fab::params::PartParamsView;
#[cfg(test)]
use fab_plate::machine::Machine;
use makepad_model::json::Value;
use makepad_widgets::makepad_platform::retained_instances::RetainedInstances;
use makepad_widgets::*;
use std::path::PathBuf;
use makepad_widgets::makepad_platform::thread::{Class, Strand, TaskPool, Ticket, Version};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use makepad_widgets::jobs::{self, JobHandle, JobId, JobSpec};

/// Where the model worker's jobs run, as the jobs list says it.
pub const HERE: &str = "this computer";

pub enum Job {
    PrintSetup { seq: u64, setup: crate::print::CheckSetup },
    /// A plate's or a demo's picture ended ([`crate::plate_paint`]): the list shows it, and the
    /// next one without a picture is painted.
    Painted(crate::plate_paint::Painted),
    /// The print colours mapped anew (material colours, job tools): the plate takes them
    /// without a rebuild.
    Mapped(Arc<fab_model::eval::Mapped>),
    ColourMode(fab_plate::ColourMode, bool),
    /// The plate's grown patterns reached the steps they print at (`fab_paint_field::pattern::live`).
    PatternsGrown,
    /// A part's transferred clay was replayed off this strand ([`HostState::ask_clay_tier3`]):
    /// the plate takes the refined island when it still holds the field keyed
    /// `tier2_shape_key` for the part.
    ClayTier3Ready { part_object: String, tier2_shape_key: [u8; 32], refined: Arc<ClayIsland> },
    /// A part's clay is switched to another pitch, and the views' GPU may replay its log: plan
    /// that replay off this strand ([`HostState::plan_clay_pitch`]). The plan, or word that
    /// the model bakes the log itself, comes back as a [`HostAction`].
    ClayPitchPlan { bed: u64, object: String, pitch_mm: f32 },
    /// The pitch switch of [`Job::ClayPitchPlan`], with the part's log replayed at the new
    /// pitch on the GPU: one undo step, like `PartAction::SetClayPitch`, whose build takes
    /// that island in place of baking the log ([`commit_clay_pitch`]).
    ClayPitchReady { id: u64, bed: u64, ready: fab::viewport::clay::ClayPitchReady },
    /// The bends of the plate (by content) were measured after its build: a bond that could not
    /// be is an error on its report.
    BendsMeasured([u8; 32]),
    Overlay(SurfaceOverlay),
    /// The Slicer's choice: the ticked test prints (true) or the whole plate.
    TestMode(bool),
    OverhangList { key: (u64, u64) },
    /// Mesh the field parts too (Mesh shading) or not: the plate built again.
    MeshFields(bool),
    Modelling(fab_model::Modelling),
    /// Enable (Print mode) or freeze (Design mode) dynamic auto-arrangement of unplaced objects.
    AutoArrange(bool),
    ExactDetail(f64),
    /// A `fab.*` tool call (`tool` is the short name).
    Call { id: u64, tool: String, args: Value },
    /// Open a project (`.fab.splash`), or an object script (`.cad.splash`) as a new project.
    Open { id: u64, path: PathBuf, name: Option<String> },
    SnapshotGet(crate::snapshot_service::Reply),
    SnapshotOpen { id: u64, reply: crate::snapshot_service::Reply, bytes: Arc<[u8]> },
    ImportFile { id: u64, path: PathBuf, new_plate: bool },
    MakeCalibration { step: fab_calibrate::Step, setup: crate::print::CheckSetup, colour: [f32; 4] },
    Calibration { id: u64, coupon: Arc<fab_calibrate::Coupon>, colour: [f32; 4] },
    /// Save the newest settled viewport frame in the slot as the project's picture (see
    /// `ModelHost::thumbnail`).
    Thumbnail(ThumbnailSlot),
    /// Show a demo plate as it ships.
    Demo { id: u64, demo: &'static crate::demo_part::Demo },
    /// Read the plate's file again (it has no edits the file lacks).
    Reload { id: u64 },
    /// How the plate was left on a switch or quit. The bed may already hold another plate.
    SaveView { plate: String, view: PlateView },
    /// Move a plate's files and working copy to the trash (the person confirmed it).
    DeletePlate { id: u64, plate: String },
    /// Place object script files on the plate (dropped `.cad.splash` files), arranged, as one
    /// undo step.
    AddScripts { id: u64, paths: Vec<PathBuf> },
    /// Put a mesh made from a picture on the plate as one undo step. AI calls get a render.
    ImportMesh { id: u64, made: Box<crate::img2mesh::Made>, render: bool },
    /// Repair an imported mesh on this worker, with one undo step and a status job.
    MakePrintable { id: u64, object: String, opts: Value, render: bool },
    /// Pack the review renderer's frames into PNG sheets.
    EncodeSheets { id: u64, frames: review::Frames, made: bool },
    /// A headset is served now: prepare the current plate for it (and every one after).
    ServeXr,
    /// Move parts as one undo step (a headset grab, a desktop move).
    Place { id: u64, moves: Vec<fab_ai::PartMove> },
    /// Set a parameter as one undo step (the part panel, a shape handle, the headset).
    Param { id: u64, key: String, value: PValue, fallback: Option<(PValue, usize)>, step: Option<String>, asked: std::time::Instant },
    Link { id: u64, key: String, code: String },
    /// Evaluate a live parameter or source preview, committing nothing. `since` is the count
    /// of `stops` when it was asked: a stop after it ends the build.
    Preview { gen: u64, req: PreviewReq, asked: std::time::Instant, stops: Arc<PreviewStops>, since: u64 },
    /// Prepare static + moving split meshes and a transient viewport scene for GPU-nudged
    /// dragging of an additive subobject inside a unioned / composed part.
    SubobjectSplit { gen: u64, object: String, feature: String },
    /// Commit a project, script or paint file as one undo step, with one parameter's value
    /// when the text was written for it (a selector picked again on a parameter's draft).
    Source { id: u64, file: String, text: String, param: Option<(String, PValue)> },
    /// Commit structured changes of the project and its scripts as one undo step (a direct
    /// plate edit). Optional `bevel_cap` auto-clamps failing sketch bevel/chamfer edits to the
    /// largest size that actually fits instead of silently dropping the edit and resetting to 0.
    Edit { id: u64, edits: Vec<fab_model::Change>, bevel_cap: Option<Box<SketchBevelCap>> },
    /// Amend the top undo step (`seq`) in place by restoring its pre-edit snapshot, running `inner`
    /// (with optional pre-operation picks restored for FaceTransform), and coalescing back into the
    /// same undo step so post-operation Tab adjustments never stack transforms or extra undo steps.
    Amend { seq: u64, inner: Box<Job>, pre_picks: Option<Vec<fab_ai::picks::Pick>> },
    /// Direct-manipulation Loc / Rot / Scale / Extrude committed from the Face Gizmo on picked
    /// face(s) of `object`, as one undo step.
    FaceTransform {
        id: u64,
        object: String,
        picks: Vec<String>,
        label: String,
        origin: [f64; 3],
        frame: [[f64; 3]; 3],
        op: fab::api::FaceTransformOp,
    },
    /// A command's value committed as the changes its template writes. Refused, the nearest value
    /// toward `good` (one the drag saw build, or `from`, where the model is) that builds is searched
    /// and committed, as a part's value is: the kernel's own stop. Nothing commits at `from`.
    Command { id: u64, template: fab_model::params::Template, value: f64, from: f64, good: f64, decimals: usize },
    /// Commit a merged solid's intersection seam bevel/chamfer as one undo step, automatically
    /// clamping via lightweight single-instance B-rep probing to the largest fitting size (0.1 mm)
    /// when the requested size overflows adjacent geometry. Newer seam bevels supersede older ones.
    SeamBevel { id: u64, instance: String, value: f64, chamfer: bool, good: f64, gen: u64 },
    /// Pointer input and marker changes from the installed viewport.
    ViewPick { id: u64, request: fab_ai::picks::ViewPick },
    /// What a command at the picks (`picks`, none: all) would write, and its handle
    /// ([`fab_ai::round::Plan`]); answered as [`HostAction::RoundPlan`].
    RoundPlan { id: u64, picks: Vec<String>, op: fab_ai::round::Op },
    /// Bidirectional edge bevel plan (`round` + optional `chamfer`) for selected edges;
    /// answered as [`HostAction::EdgeBevelPlan`].
    EdgeBevelPlan { id: u64, picks: Vec<String> },
    /// Measure the two clicked seating planes against the current evaluated parts.
    Fit { id: u64, a: FitPick, b: FitPick, turn: f64 },
    /// Resolve a complete deletion selection against the worker's current head.
    DeleteParts { id: u64, objects: Vec<String>, scripts: bool },
    /// Edits of the test prints, against the plate as it stands: the list's, the fields', the
    /// gizmo's, on the path of `fab.test_print`.
    TestPrints { id: u64, edits: Vec<fab_model::project::TestEdit> },
    /// A click with Lay flat on a test print's piece: the face the plate ray `from + t dir` (mm)
    /// meets goes face down, on `name`'s piece in place or, with none, the ticked ones on the bed.
    LayTest { id: u64, name: Option<String>, from: [f64; 3], dir: [f64; 3] },
    /// Merge colours/strokes against the worker's current source, including queued edits.
    PaintEdit { id: u64, bed: u64, action: fab::api::PartAction, frame: Option<[[f64; 4]; 3]> },
    /// Undo (or redo) one step of the document's history at its head now.
    History { id: u64, undo: bool },
    /// A field a part asked the host for, solved (a graded part's stress,
    /// [`HostState::ask_stress`]; a veined part's tubes, [`HostState::ask_veins`]): set it and
    /// build again.
    Solved(Box<Solved>),
    /// The language's host inputs and libraries (the electronics boards, `board("x")`): set
    /// them and build again; only the scripts reading a moved input recompile.
    SetEnv { bed: u64, generation: u64, env: ScriptEnv },
    /// The electronics host's documents for the bed it loaded (`bed` is that
    /// `Session::switched`, `plate` that bed's plate id when it had one), and the electronics
    /// versions they may replace (`bases`). Other bed files stay the model's own.
    Docs {
        bed: u64, plate: Option<String>, seq: u64, docs: Arc<fab_model::Docs>,
        assets: Arc<BTreeMap<String, Option<Arc<[u8]>>>>, bases: Vec<crate::elec_host::Version>, asked: std::time::Instant,
    },
    /// The co-simulated chips' EEPROMs as the bed `bed`'s runs left them: kept with the plate,
    /// no edit (no undo step, no content).
    Memory { bed: u64, memory: Arc<fab_model::ElecMemory> },
    /// A grown part's newest shape ([`HostState::ask_grow`]): set it and build again.
    Grown(Box<crate::grow_live::Shown>),
    /// The shape a grown part settled at: keep it, and with a file, beside the script.
    GrownSettled(Box<crate::grow_live::Settled>),
    /// The last job before the app quits ([`ModelHost::quit`]): every edit queued ahead of it has
    /// run, so its save holds what the person sees. A failed save is logged and the copy on disk
    /// stays as it was (nothing is pruned); the answer ([`HostAction::Quit`]) comes either way.
    /// `asked`: when the quit was asked, for the log line that says how long it waited.
    Quit { reply: Arc<QuitReply>, asked: std::time::Instant },
}

/// Owned by the quit job, including while the electronics barrier holds it.
/// The submitting thread keeps a reference until the pool fast path or the
/// strand fallback has taken ownership. Only the last drop answers the UI.
pub struct QuitReply {
    id: u64,
    answered: AtomicBool,
}

impl Drop for QuitReply {
    fn drop(&mut self) {
        Cx::post_action(if self.answered.load(Ordering::Acquire) {
            HostAction::Quit { id: self.id }
        } else {
            HostAction::QuitHostGone { id: self.id }
        });
    }
}

/// Each veins request of a placed part with the printer's up in its source's frame (where the
/// part stands on the plate, `field`) and the steepest way down out of a surface the plate's
/// settings print without support. A part under a deform or instanced has no one frame, and no
/// tubes.
pub(crate) fn veins_asks(requests: &[makepad_model_script::lang::VeinsRequest], field: &fab_model::eval::PartField, settings: &[(String, String)]) -> Vec<(makepad_model_script::lang::VeinsRequest, [f64; 3], f64)> {
    use makepad_model_script::lang::csg_sdf::part_id;
    let lowest = fab_model::veins::lowest(settings);
    requests
        .iter()
        .filter_map(|r| {
            let places = match fab_optimise::grade::part_places(&field.shape.root, part_id(&r.part)) {
                Ok(p) => p,
                Err(e) => {
                    log!("fab: {}'s veins: {e}", r.part);
                    return None;
                }
            };
            let m = field.to_printer;
            let to = |p: [f64; 3]| -> [f64; 3] {
                let q = places.iter().fold(p, |q, place| place.out_of(q));
                std::array::from_fn(|r| m[r][0] * q[0] + m[r][1] * q[1] + m[r][2] * q[2] + m[r][3])
            };
            // the printer's up is the third row of the turn from the source's frame
            let o = to([0.0; 3]);
            let up: [f64; 3] = std::array::from_fn(|a| {
                let mut e = [0.0; 3];
                e[a] = 1.0;
                let d = to(e);
                (d[2] - o[2]) / ((d[0] - o[0]).powi(2) + (d[1] - o[1]).powi(2) + (d[2] - o[2]).powi(2)).sqrt()
            });
            let l = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt();
            Some((r.clone(), up.map(|x| x / l), lowest))
        })
        .collect()
}

/// What solves a graded part's stress, and a veined part's tubes.
const STRESS_STUDY: &str = "the stress study";
const VEINS_STUDY: &str = "a slime mould's veins";

/// A field a part asked for, solved (a graded part's stress, a veined part's tubes), or none when
/// its solve failed or nothing poses it any more.
pub struct Solved {
    pub file: String,
    pub part: String,
    /// What solved it ("the stress study"), and the build it starts ("Grading x by its stress").
    pub study: &'static str,
    pub doing: String,
    /// What it was solved for ([`FabModel::ask_solved`]): an edit may have outrun it.
    pub asked: Option<u64>,
    pub grid: Option<Arc<makepad_model_script::lang::csg_sdf::SdfGrid>>,
}

/// A settled viewport frame waiting to be saved as the project's picture (`demo`: and as
/// the card of the demo on the plate).
pub struct ThumbnailFrame {
    width: u32,
    height: u32,
    rgba: makepad_widgets::HostBuf,
    demo: Option<&'static str>,
}

/// The newest frame not yet taken by the queued `Job::Thumbnail` (none: no job waits).
pub type ThumbnailSlot = Arc<Mutex<Option<ThumbnailFrame>>>;

/// What a live preview evaluates: a parameter at a dragged value (its instance rebuilt in
/// draft), the code panel's edited text of one script, or object script files dragged over
/// the window, placed as their drop would place them.
#[derive(Clone, Debug)]
pub enum PreviewReq {
    Param { key: String, value: PValue },
    /// A command's batch at a dragged value (a round on a pick), as its commit would make it:
    /// `key` names the command for the answer.
    Changes { key: String, value: PValue, changes: Vec<fab_model::Change>, at_step: bool },
    /// Post-operation Tab preview evaluated against the pre-edit snapshot of undo step `seq`.
    ChangesOnBase { seq: u64, key: String, value: PValue, changes: Vec<fab_model::Change> },
    /// Post-operation Tab preview of a Face Gizmo transform against the pre-edit snapshot `seq`.
    FaceTransformOnBase {
        seq: u64,
        key: String,
        object: String,
        picks: Vec<String>,
        pre_picks: Vec<fab_ai::picks::Pick>,
        label: String,
        origin: [f64; 3],
        frame: [[f64; 3]; 3],
        op: fab::api::FaceTransformOp,
    },
    Source { file: String, text: String },
    Drop { paths: Vec<PathBuf> },
}

/// [`PreviewDone::key`] of a drop's preview.
pub const DROP_PREVIEW: &str = "drop";

/// What stops a preview's build: a commit or a cancel; a newer value only when it builds no exact
/// body (a drag back to a shape built before: it shows at once). Any other newer value lets the
/// build go on and show; the values asked meanwhile come down to the newest, which starts after it.
#[derive(Default)]
pub struct PreviewStops {
    count: std::sync::atomic::AtomicU64,
    /// The last stop's commit, a parameter and its value: a build of that value goes on.
    spares: Mutex<Option<(String, PValue)>>,
    /// The newest preview asked, by generation, when it is a parameter's.
    newest: Mutex<Option<(u64, String, PValue)>>,
}

impl PreviewStops {
    /// Whether a stop came after `since` for a build of `building` (a parameter's preview; a
    /// source preview is never spared).
    fn stopped(&self, since: u64, building: Option<(&str, &PValue)>) -> bool {
        if self.count.load(Ordering::Acquire) == since {
            return false;
        }
        let spares = self.spares.lock().unwrap();
        !matches!((spares.as_ref(), building), (Some((k, v)), Some((key, value))) if k == key && v == value)
    }

    /// A parameter's value asked after the preview of generation `gen`, at another value than
    /// `building`: the newest asked, with its generation.
    fn newer(&self, gen: u64, building: (&str, &PValue)) -> Option<(u64, String, PValue)> {
        self.newest.lock().unwrap().clone().filter(|(g, key, value)| *g > gen && (key.as_str(), value) != building)
    }
}

/// A previewed plate (not committed): its scene, markers and parameters.
pub struct PreviewDone {
    pub gen: u64,
    /// The parameter's key, or "source" for the code panel's text.
    pub key: String,
    /// The parameter's value it built (none for a text).
    pub value: Option<PValue>,
    pub result: Result<PlateUpdate, String>,
    /// For a program text that does not build: the 1-based line and column it names.
    pub line: Option<(u32, u32)>,
}

/// A plate the view swaps in: the evaluation, its scene, issue markers, parameter views, and
/// the program with its parameter model (tool ghosts build from them off this thread).
pub type PlateUpdate = (Arc<Evaluated>, Arc<Scene>, RetainedInstances, Vec<Arc<PartParamsView>>, Program, Vec<fab::api::Measurement>, Vec<fab::api::TestPrintView>, u64);

/// A program and its parameter model.
pub type Program = Option<(Arc<fab_model::program::Compiled>, Arc<Vec<fab_model::params::PartParams>>)>;

#[derive(Clone, Debug, PartialEq)]
pub enum PrintSetupFailure {
    Machine(crate::print::MachineError),
    Eval(fab_model::eval::Failure),
}

/// A finished job, posted to the UI.
pub struct Done {
    pub print_setup_seq: Option<u64>,
    pub print_setup_failure: Option<PrintSetupFailure>,
    pub(crate) person: Option<Arc<crate::journal::PersonReply>>,
    pub id: u64,
    pub ok: bool,
    pub text: String,
    /// Pictures that go with the answer (a section): (label, PNG).
    pub images: Vec<(String, Vec<u8>)>,
    /// For a render request: the plate prepared for the review renderer
    /// (taken once by the UI: actions are delivered by reference).
    pub review: Mutex<Option<Result<Review, String>>>,
    /// The rebuilt plate and its scene, when the head moved.
    pub update: Option<PlateUpdate>,
    /// Lightweight measurement-only update when no geometry or scene rebuild was needed.
    pub measures: Option<(Vec<fab::api::Measurement>, u64)>,
    pub status: Status,
    pub model_changed: bool,
    pub check_slice: Option<Arc<Evaluated>>,
    /// The project's files and tab order, refreshed on the worker when the plate changes.
    pub source_files: Option<Arc<fab_ai::SourceFiles>>,
    /// A code panel commit that was not taken: where and why.
    pub source_problem: Option<fab_ai::SourceProblem>,
    /// A parameter commit that did not build as asked: the value committed instead and
    /// why the asked value was refused (the raw failure text).
    pub capped: Option<(PValue, String)>,
    /// Face triangle mesh for a `ViewPick` hover on an exact face (zero-copy, not JSON-encoded).
    pub hover_surface: Option<Arc<fab_ai::picks::FaceSurface>>,
}

/// A render request, prepared for the review renderer: what it draws and what reads the frames.
pub enum Review {
    /// One capture, answered with its sheets (fab.render, a look).
    Sheets(PreparedReview),
    /// One capture, read against a reference picture ([`compare`]).
    Compare(PreparedReview, Arc<fab_ai::compare::CompareJob>),
    /// A capture of each variant, or first the survey to fit the reference's view
    /// ([`crate::variant_sheet`]).
    Variants(Vec<PreparedReview>, Arc<fab_ai::variants::VariantJob>),
}

/// What the window shows about the document after a job.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub(crate) journal: Option<crate::journal::Plate>,
    /// Identity of the frozen board inputs on this bed. Later CAD edits can rebuild
    /// under the same inputs even after a newer design has reached the UI.
    pub board_inputs: std::sync::Weak<makepad_model_script::lang::Inputs>,
    pub case_generation: Option<u64>,
    pub name: String,
    pub head: Option<Head>,
    /// The newest undo step number, for the shared undo order.
    pub undo: Option<u64>,
    /// The next redo step number, for the shared undo order.
    pub redo: Option<u64>,
    /// The program's solids that build what it prints ([`fab_model::program::printed_solids`]).
    pub solids: usize,
    /// Its marked areas: print settings volumes (`m.settings`), no-trees areas (`m.no_trees`).
    pub volumes: usize,
    pub no_trees: usize,
    /// On the bed: a plate's id, or a demo's key (true).
    pub bed: Option<(String, bool)>,
    /// Where the bed document is saved (None: not yet).
    pub path: Option<std::path::PathBuf>,
    /// Whether the bed document has unsaved edits (excludes unedited built-in demos).
    pub modified: bool,
    /// Moves when a document goes on the bed ([`fab_ai::Session::switched`]).
    pub switched: u64,
    /// The view from the plate's folder, carried only by the status that puts it on the bed.
    pub saved_view: Option<PlateView>,
    /// The bed document's electronics documents and the files beside them, such as part meshes
    /// (the electronics host loads from them).
    pub docs: Arc<fab_model::Docs>,
    pub elec_assets: Arc<fab_model::ElecAssets>,
    /// Its co-simulated chips' kept EEPROMs ([`fab_model::FabModel::elec_memory`]).
    pub elec_memory: Arc<fab_model::ElecMemory>,
    /// What is picked in the view ([`fab_ai::picks`]), and its revision: the view and the chat's
    /// chips follow it, whoever picked (the person, the AI, an outside agent).
    pub picks: (u64, Arc<Vec<fab_ai::picks::Pick>>),
    /// The model history's undo steps, oldest first, by number with their labels: what the
    /// person changed since the AI's last turn is read from them ([`crate::since`]).
    pub steps: crate::since::Steps,
}

#[derive(Debug)]
pub enum Shown {
    View(Arc<Evaluated>, Arc<Scene>),
    Rebuilt(Box<Done>),
}

#[derive(Debug)]
pub enum HostAction {
    CaseFailed { generation: u64, inputs: std::sync::Weak<makepad_model_script::lang::Inputs>, reason: String },
    Ready,
    /// The quit's save ran ([`Job::Quit`] `id`): the app quits now.
    Quit { id: u64 },
    /// The save request lost its last owner without an answer.
    QuitHostGone { id: u64 },
    OverhangList(Box<((u64, u64), fab_printability::OverhangList)>),
    /// What a part's panel says of a grown feature.
    GrowLine(fab::params::GrowLine),
    /// A grown part's new shape is on the plate: a drag's live fields read it.
    GrownBuilt,
    /// The plate list changed (a plate made, saved, renamed, edited, switched to, its picture):
    /// the list as it is now, taken once.
    Plates(Mutex<Option<fab::api::PlateList>>),
    /// A picture painter ended ([`crate::plate_paint::start`]).
    Painted(crate::plate_paint::Painted),
    /// The bends of the plate (by content) are measured ([`crate::mech_flex::measure_bends`]).
    BendsMeasured([u8; 32]),
    /// The exact measure of this object is ready. The panel reads its current build.
    ExactMeasured(usize),
    Done(Box<Done>),
    /// An electronics write left the model worker (landed, or kept aside over an outside change),
    /// after every status of an earlier job: the writes before it can no longer be on the bed.
    DocsLanded { bed: u64, docs: Arc<fab_model::Docs>, all: Arc<fab_model::Docs> },
    /// The plate with its display meshes as the view shows them (exact parts' detail, the Mesh
    /// look), and its scene: what shows changes, nothing else.
    Shown(Shown),
    Colours(Box<(Arc<Evaluated>, Arc<Scene>)>),
    /// A job that changed the shape is over ([`SliceHold`]): when none is left the live slice
    /// goes on, on the plate it made (its `Done` or `Preview` came first), else on the plate as
    /// it was. `built`: it was a job that builds the plate ([`ModelHost::building`]).
    ShapeJobOver { built: bool },
    /// The review sheets of call `id`: (label, PNG) pairs.
    Sheets { id: u64, result: Result<review::Sheets, String>, made: Option<PathBuf> },
    /// A call's answer, come after its job left the model worker.
    Answered { id: u64, ok: bool, text: String, person: Option<Arc<crate::journal::PersonReply>> },
    /// A call answered from what the review drew, off the model worker ([`compare`],
    /// [`crate::variant_sheet::read`]): its text and pictures (label, PNG).
    Pictured { id: u64, result: Result<(String, Vec<(String, Vec<u8>)>), String> },
    /// `fab.variants` found the reference's view: the fit and the variants to draw from it
    /// (taken once).
    VariantsFitted { id: u64, round: Mutex<Option<(fab_ai::compare::Fit, Vec<PreparedReview>)>> },
    /// The plate prepared for the headset's view (taken once).
    XrPlate(Mutex<Option<crate::xr::PreparedPlate>>),
    /// A live preview of the code panel's text.
    Preview(Box<PreviewDone>),
    /// Transient split scene + metadata ready for GPU-nudged dragging of an additive subobject.
    SubobjectSplit(Box<SubobjectSplitDone>),
    /// The plan of a round asked with [`ModelHost::round_plan`] (`id`), or why there is none.
    RoundPlan { id: u64, plan: Box<Result<fab_ai::round::Plan, String>> },
    /// The bidirectional edge bevel plan asked with [`ModelHost::edge_bevel_plan`] (`id`).
    EdgeBevelPlan { id: u64, plan: Box<Result<fab_ai::round::EdgeBevelPlan, String>> },
    Fit { id: u64, result: Result<Arc<PlateFit>, String> },
    /// A field a part asked for was solved: queue it for the model ([`ModelHost::solved`]).
    Solved(Mutex<Option<Box<Solved>>>),
    /// A grown part has a new shape: queue it for the model ([`ModelHost::grown`]).
    Grown(Box<crate::grow_live::Shown>),
    /// A grown part settled: queue what to keep for the model ([`ModelHost::grown_settled`]).
    GrownSettled(Box<crate::grow_live::Settled>),
    /// A part's transferred clay was replayed: queue it for the model
    /// ([`ModelHost::clay_tier3_ready`]).
    ClayTier3Ready(ClayTier3),
    /// A pitch switch's replay is planned ([`Job::ClayPitchPlan`]): the views' GPU runs it
    /// (`fab::viewport::clay::enqueue_pitch_replay`).
    ClayPitchPlanned { bed: u64, replay: Mutex<Option<Box<fab::viewport::clay::ClayPitchReplay>>> },
    /// That pitch switch has no GPU replay (a short log, clay that waits for its anchor, a
    /// part that moved on): the model bakes the log itself (`PartAction::SetClayPitch`).
    ClayPitchCpu { bed: u64, object: String, pitch_mm: f32 },
}

/// A part's clay as its partial replay left it, for the field (`tier2_shape_key`) it refines.
#[derive(Clone)]
pub struct ClayTier3 {
    pub part_object: String,
    pub tier2_shape_key: [u8; 32],
    pub refined: Arc<ClayIsland>,
}

impl std::fmt::Debug for ClayTier3 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClayTier3").field("part", &self.part_object).field("bricks", &self.refined.bricks.len()).finish()
    }
}

pub struct SubobjectSplitDone {
    pub gen: u64,
    pub head: Head,
    pub object: String,
    pub feature: String,
    pub sub_name: String,
    pub split: Option<(Arc<fab_model::eval::SubobjectSplit>, Arc<Scene>)>,
}

impl std::fmt::Debug for SubobjectSplitDone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubobjectSplitDone")
            .field("gen", &self.gen)
            .field("object", &self.object)
            .field("feature", &self.feature)
            .field("ready", &self.split.is_some())
            .finish()
    }
}

impl std::fmt::Debug for PreviewDone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewDone").field("gen", &self.gen).field("key", &self.key).field("ok", &self.result.is_ok()).finish()
    }
}

impl std::fmt::Debug for Solved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Solved").field("file", &self.file).field("part", &self.part).finish()
    }
}

impl std::fmt::Debug for Done {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Done").field("id", &self.id).field("ok", &self.ok).field("capped", &self.capped).finish()
    }
}

/// A job on its way to the worker, with the job strip's job for it (made when it was
/// queued, so the wait for the worker shows too and a cancel before it starts is instant).
/// The author travels with the work even when a tool needs a dedicated job.
type Queued = (Job, Option<JobHandle>, Author);

pub struct ModelHost {
    app_data: PathBuf,
    documents: PathBuf,
    /// Numbers come from this shared counter; a reservation takes one early.
    steps: Arc<AtomicU64>,
    /// The newest entry logged by either history.
    logged: Arc<AtomicU64>,
    /// The grown parts' runs, for what a drag asks of them between builds.
    pub grow_runs: Arc<crate::grow_live::Runs>,
    strand: Strand<HostState>,
    words: Arc<Mutex<WorkerWords>>,
    setup_version: Version,
    overhang_list_version: Version,
    fit_version: Version,
    /// Jobs a failure can be retried for: what to queue again.
    retry: HashMap<JobId, (Job, Author)>,
    /// Tool calls' jobs, by call id (the chat's progress reads them).
    call_jobs: HashMap<u64, JobId>,
    /// The jobs that build the model (open, edit, rebuild, refine), oldest first: the
    /// viewport shows the running one's stage over the part ("Rebuilding… fillets 3/7").
    build_jobs: Vec<JobId>,
    next_id: u64,
    plate_journal: Option<crate::journal::Plate>,
    // Background reads can outlive Quit. The job and reply own the token, so a
    // discarded job also closes immediately while the window is still open.
    person_calls: Vec<std::sync::Weak<crate::journal::PersonReply>>,
    xr: bool,
    /// Previews queued with an older ticket never start: the newest asked is the one that runs.
    preview_version: Version,
    preview_stops: Arc<PreviewStops>,
    preview_gen: u64,
    /// Subobject split preparations queued with an older ticket never start.
    subobject_version: Version,
    subobject_gen: u64,
    /// Monotonic counter so a newer seam-bevel commit cancels older queued/probing ones immediately.
    seam_bevel_gen: Arc<AtomicU64>,
    thumbnail: ThumbnailSlot,
    /// The jobs queued or running that change the shape ([`SliceHold`]).
    shape_held: Arc<AtomicUsize>,
    /// The jobs that build the plate, queued or running or whose end the app has not taken yet
    /// ([`Self::building`]).
    building: usize,
    /// The newest load asked for ([`Load`]); a newer one cancels it.
    load: Option<Load>,
    /// The build of what an earlier run left on the bed, while it may still run: the first load
    /// asked for stops it, as it stops an older load (the plate listed before it was built,
    /// [`HostState::init`], is opened in its place).
    recovery: Option<JobId>,
    /// A quit is on its way ([`Self::quit`]): the queued work nobody waits on is left
    /// ([`left_at_quit`]), and no picture starts.
    quitting: Arc<AtomicBool>,
    /// The jobs queued or running that keep something the person made or asked for: all but
    /// those a quit leaves ([`left_at_quit`], [`stale_at_quit`]). A quit with none waits for no
    /// job once the plate is saved ([`Self::saved`]).
    keeping: Arc<AtomicUsize>,
    /// The plate's working copy holds every edit the worker has taken, as of the end of its last
    /// job ([`HostState::note_saved`]): false until then, and while a failed save waits to retry.
    saved: Arc<AtomicBool>,
    persist: bool,
    /// Where a quit that waits for no job writes the plate's view.
    pool: TaskPool,
    /// The newest queued electronics documents, by the bed they were edited for.
    docs_newest: Arc<Mutex<HashMap<u64, u64>>>,
    docs_seq: u64,
    /// Document replacements waiting for the electronics host's last documents.
    held: Vec<(Job, Option<String>, Author, Option<crate::journal::Work>)>,
    barrier: bool,
    replacing: Arc<AtomicUsize>,
    switched_now: Arc<AtomicU64>,
}

fn post_xr_plate(ev: &Arc<Evaluated>, job: u64) {
    // Publish empty plates too: clearing or undoing the last part must clear
    // the headset's model, while its bed stays at the same room anchor.
    let mut parts = Vec::with_capacity(ev.plate.parts.len());
    for (i, (part, rm)) in ev.plate.parts.iter().zip(&ev.render).enumerate() {
        let prepared = |model, links| crate::xr::PreparedPart { model, links, object: part.object.clone(), bounds: part.bounds() };
        // Keep a separate link mesh only for the mechanics sim; the plate draws its field.
        if let Some(w) = ev.weaves.iter().find(|w| w.part == i) {
            let slots: Vec<[f32; 4]> = ev.paint.get(i).and_then(|p| p.as_ref()).map_or(Vec::new(), |p| p.colors.iter().map(|c| [c.rgb[0], c.rgb[1], c.rgb[2], 1.0]).collect());
            match review::prepare_links(part, w, &slots) {
                Ok(links) => parts.push(prepared(None, Some(links))),
                Err(e) => {
                    log!("fab xr: the links of '{}' could not be prepared: {e}", part.object);
                    parts.push(prepared(None, None));
                }
            }
            continue;
        }
        // A field part has no mesh: the headset draws its tiles.
        if rm.indices.is_empty() {
            parts.push(prepared(None, None));
            continue;
        }
        match review::prepare_part(ev, i, part, rm) {
            Ok(model) => parts.push(prepared(Some(model), None)),
            Err(e) => {
                log!("fab xr: part '{}' could not be prepared: {e}", part.object);
                parts.push(prepared(None, None));
            }
        }
    }
    for (k, excluded) in ev.plate.excluded.iter().enumerate() {
        // A field part has no mesh, its eye on or off.
        let model = if excluded.render.indices.is_empty() { None } else {
            review::prepare_part(ev, ev.plate.parts.len() + k, &excluded.part, &excluded.render)
                .map_err(|e| log!("fab xr: excluded part '{}' could not be prepared: {e}", excluded.part.object)).ok()
        };
        parts.push(crate::xr::PreparedPart { model, links: None, object: excluded.part.object.clone(), bounds: excluded.part.bounds() });
    }
    let ball = review::prepare_ball().map_err(|e| log!("fab xr: the drape ball could not be prepared: {e}")).ok();
    Cx::post_action(HostAction::XrPlate(Mutex::new(Some(crate::xr::PreparedPlate { parts, bed: ev.machine.bed, ev: ev.clone(), ball, job }))));
}

/// Where new projects and exports go: `~/Documents/Fab`.
pub fn documents_dir() -> PathBuf {
    let home = makepad_fab_settings::home::user_home();
    home.join("Documents").join("Fab")
}

/// The worker's state as the app follows it. The picks follow the build first (each described
/// again on it): once per build, one description per pick.
fn status(s: &mut Session) -> Status {
    status_after_job(s.switched, s)
}

fn status_after_job(previous_switch: u64, s: &mut Session) -> Status {
    let journal = crate::journal::Plate::opened(s);
    s.picks_follow_build();
    let count = |f: &dyn Fn(&makepad_model_script::lang::Program) -> usize| -> usize {
        s.compiled.as_ref().map_or(0, |c| c.instances.iter().map(|i| f(&i.script.program)).sum())
    };
    Status {
        journal, board_inputs: Arc::downgrade(&s.model.env().inputs), case_generation: None,
        name: s.model.name.clone(),
        head: Some(s.model.head()),
        undo: s.model.undo_top(),
        redo: s.model.redo_top(),
        solids: count(&fab_model::program::printed_solids),
        volumes: count(&|p| fab_model::program::marked_areas(p, "settings")),
        no_trees: count(&|p| fab_model::program::marked_areas(p, "no_trees")),
        bed: s.bed(),
        path: s.path.clone(),
        modified: s.has_unsaved_changes(),
        switched: s.switched,
        saved_view: match (&s.store, &s.plate) {
            (Some(store), Some(id)) if s.switched != previous_switch => {
                std::fs::read_to_string(store.view_file(id)).ok().and_then(|text| PlateView::from_file_text(&text))
            }
            _ => None,
        },
        docs: s.model.docs().clone(),
        elec_assets: s.model.elec_assets().clone(),
        elec_memory: s.model.elec_memory().clone(),
        picks: (s.picks.rev, Arc::new(s.picks.list.clone())),
        steps: undo_steps(&s.model),
    }
}

thread_local! {
    /// The steps the last status carried, by the history's length and newest step.
    static STEPS: std::cell::RefCell<(usize, Option<u64>, crate::since::Steps)> = Default::default();
}

/// The model's undo steps for a status: built again only when the history moved (O(its steps),
/// a label is shared, not copied), else the last ones.
fn undo_steps(model: &fab_model::FabModel) -> crate::since::Steps {
    let key = (model.undo_steps().len(), model.undo_steps().next_back().map(|(seq, _)| seq));
    STEPS.with(|cell| {
        let mut cell = cell.borrow_mut();
        if (cell.0, cell.1) != key {
            *cell = (key.0, key.1, Arc::new(model.undo_steps().map(|(seq, label)| (seq, label.clone())).collect()));
        }
        cell.2.clone()
    })
}

/// A grown part's shape, or none: built, and the plate told. Only a level done (`settled`) asks for
/// a slice, though it brought no new shape.
fn show_grown(session: &mut Session, scenes: &mut Scenes, overlay: SurfaceOverlay, file: &str, part: &str, grid: Option<Arc<makepad_model_script::lang::csg_sdf::SdfGrid>>, settled: bool, faded: bool) {
    let changed = session.model.set_grown(file, part, grid);
    if (!changed && !settled) || session.last.is_none() {
        return;
    }
    let started = std::time::Instant::now();
    if changed {
        if let Err(e) = session.rebuild() {
            log!("fab: growing {part}: {e}");
            return;
        }
    }
    if let Some(ev) = session.last.clone() {
        let scene = scenes.of(session, &ev, overlay);
        // said before the view can have it: what the view says next is of this shape
        if faded {
            fab::diag!("fab: {part} faded in");
        }
        Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status: status(session), model_changed: settled, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
        Cx::post_action(HostAction::GrownBuilt);
    }
    fab::diag!("fab: {part} shape built in {:.1} ms", started.elapsed().as_secs_f64() * 1e3);
}

/// What the analysis scene reads of a build, in order: display meshes and overhang and wall
/// thickness colours are
/// in it, as the evaluated content stamp alone does not identify a view mesh. Its bytes, floats
/// as their bits, make the content key ([`scene_content`]).
enum SceneInput<'a> {
    Bytes(std::borrow::Cow<'a, [u8]>),
    Floats(&'a [f32]),
    Words(&'a [u32]),
}

fn scene_inputs(ev: &Evaluated) -> Vec<SceneInput<'_>> {
    use std::borrow::Cow;
    use SceneInput::*;
    let text = |t: String| Bytes(Cow::Owned(t.into_bytes()));
    let count = |n: usize| Bytes(Cow::Owned((n as u64).to_le_bytes().to_vec()));
    let mut inputs = vec![text(format!("{:?}", ev.machine)), count(ev.plate.parts.len())];
    for (i, (part, mesh)) in ev.plate.parts.iter().zip(&ev.render).enumerate() {
        inputs.push(text(format!("{:?}", (&part.name, &part.object, part.color, part.field_bounds, ev.part_color(i), ev.reports.get(i).is_some_and(|r| r.blocking())))));
        mesh_inputs(&mut inputs, mesh);
        let report = &ev.printability;
        if ev.is_viewed(i) {
            // The display mesh above and these limits determine all overlays.
            inputs.extend([Bytes(Cow::Borrowed(&[2])), Bytes(Cow::Owned(report.overhang_limit.to_bits().to_le_bytes().to_vec()))]);
            let cfg = report.thickness_config;
            let limits = [cfg.critical_mm, cfg.warn_mm, cfg.search_max_mm, cfg.opposing_cos, report.line_width, report.first_layer_height];
            inputs.extend([Bytes(Cow::Borrowed(&[2])), Bytes(Cow::Owned(limits.into_iter().flat_map(|x| x.to_bits().to_le_bytes()).collect()))]);
            inputs.push(Bytes(Cow::Borrowed(report.filament_kind.as_bytes())));
        } else {
            for degrees in [report.overhang.get(i), report.thickness.get(i), report.flimsy.get(i), report.clearance.get(i), report.all_risk.get(i)] {
                match degrees {
                    Some(d) => inputs.extend([Bytes(Cow::Borrowed(&[1])), count(d.len()), Bytes(Cow::Borrowed(d))]),
                    None => inputs.push(Bytes(Cow::Borrowed(&[0]))),
                }
            }
        }
    }
    inputs.push(count(ev.plate.excluded.len()));
    for excluded in &ev.plate.excluded {
        let part = &excluded.part;
        inputs.push(text(format!("{:?}", (&part.name, &part.object, part.color, part.field_bounds))));
        mesh_inputs(&mut inputs, &excluded.render);
    }
    inputs
}

/// A mesh's arrays, each after its length.
fn mesh_inputs<'a>(inputs: &mut Vec<SceneInput<'a>>, mesh: &'a fab_plate::RenderMesh) {
    let count = |n: usize| SceneInput::Bytes(std::borrow::Cow::Owned((n as u64).to_le_bytes().to_vec()));
    for values in [&mesh.positions, &mesh.normals] {
        inputs.extend([count(values.len()), SceneInput::Floats(values.as_flattened())]);
    }
    inputs.extend([count(mesh.indices.len()), SceneInput::Words(&mesh.indices)]);
}

/// The content key of a build's scene inputs. Only the digest survives a build; no geometry is
/// copied into a second cache.
fn scene_content(ev: &Evaluated) -> [u8; 32] {
    hash_inputs(scene_inputs(ev))
}

fn hash_inputs(inputs: Vec<SceneInput>) -> [u8; 32] {
    let mut h = makepad_core_util::sha256::Sha256::new();
    for input in inputs {
        match input {
            SceneInput::Bytes(bytes) => h.update(&bytes),
            SceneInput::Floats(values) => hash_le(&mut h, values, |v: f32| v.to_bits().to_le_bytes()),
            SceneInput::Words(values) => hash_le(&mut h, values, u32::to_le_bytes),
        }
    }
    h.finish()
}

/// Values' little-endian bytes to a hash a block at a time: the bytes and so the digest are
/// those of one `update` per value.
fn hash_le<T: Copy>(h: &mut makepad_core_util::sha256::Sha256, values: &[T], le: impl Fn(T) -> [u8; 4]) {
    let mut block = [0u8; 4096];
    for chunk in values.chunks(block.len() / 4) {
        for (bytes, &v) in block.chunks_exact_mut(4).zip(chunk) {
            bytes.copy_from_slice(&le(v));
        }
        h.update(&block[..chunk.len() * 4]);
    }
}

/// Whether two builds' scene inputs are the same bytes, so their content keys are the same.
fn same_inputs(a: &[SceneInput], b: &[SceneInput]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| match (a, b) {
        (SceneInput::Bytes(a), SceneInput::Bytes(b)) => a == b,
        (SceneInput::Floats(a), SceneInput::Floats(b)) => a.len() == b.len() && a.iter().zip(*b).all(|(a, b)| a.to_bits() == b.to_bits()),
        (SceneInput::Words(a), SceneInput::Words(b)) => a == b,
        _ => false,
    })
}

struct KeptScene {
    build: std::sync::Weak<Evaluated>,
    /// The content key of `build` ([`scene_content`]).
    content: [u8; 32],
    name: String,
    overlay: SurfaceOverlay,
    zones: bool,
    blocked: bool,
    scene: Arc<Scene>,
}

/// Scenes live with the session's retained builds. A new allocation with identical scene
/// inputs adopts the existing scene; every shading's variant stays with that build.
#[derive(Default)]
struct Scenes {
    kept: Vec<KeptScene>,
    /// The pool a scene's build spreads over, its content key made beside it; none: all on the
    /// worker, one after the other.
    pool: Option<TaskPool>,
}

impl Scenes {
    fn on(pool: TaskPool) -> Self {
        Self { kept: Vec::new(), pool: Some(pool) }
    }

    fn of(&mut self, session: &Session, ev: &Arc<Evaluated>, overlay: SurfaceOverlay) -> Arc<Scene> {
        self.of_with(session, ev, overlay, &mut |_, _| {})
    }

    fn last_scene(&self, name: &str, overlay: SurfaceOverlay) -> Option<&Scene> {
        let zones = plate_scene::SHOW_ZONES.load(Ordering::Relaxed);
        let blocked = plate_scene::SHOW_BLOCKED.load(Ordering::Relaxed);
        self.kept.iter().rev().find(|k| k.name == name && k.overlay == overlay && k.zones == zones && k.blocked == blocked).map(|k| k.scene.as_ref())
    }

    /// Fast transient drag-preview scene: skips SHA-256 content hashing and coplanar overlap analysis.
    fn preview(&self, session: &Session, ev: &Evaluated, overlay: SurfaceOverlay) -> Arc<Scene> {
        let previous = self.last_scene(&session.model.name, overlay);
        plate_scene::build_preview_on(ev, &session.model.name, overlay, previous, self.pool.as_ref())
    }

    /// Transient scene splitting one additive subobject into its own scene object for GPU nudging.
    fn subobject_preview(&self, session: &Session, ev: &Evaluated, split: &fab_model::eval::SubobjectSplit, sub_name: &str) -> Arc<Scene> {
        let previous = self.last_scene(&session.model.name, SurfaceOverlay::None);
        plate_scene::build_subobject_preview(ev, &session.model.name, split.part, &split.static_mesh, sub_name, &split.moving_mesh, previous, self.pool.as_ref())
    }

    /// [`Self::of`], saying how a scene it builds goes ([`plate_scene::build_analysis_reusing`]).
    fn of_with(&mut self, session: &Session, ev: &Arc<Evaluated>, overlay: SurfaceOverlay, progress: &mut dyn FnMut(&'static str, f32)) -> Arc<Scene> {
        let name = &session.model.name;
        let zones = plate_scene::SHOW_ZONES.load(Ordering::Relaxed);
        let blocked = plate_scene::SHOW_BLOCKED.load(Ordering::Relaxed);
        let is = |w: &std::sync::Weak<Evaluated>, ev: &Arc<Evaluated>| std::ptr::eq(w.as_ptr(), Arc::as_ptr(ev));
        // The usual switch/repaint needs neither geometry hashing nor geometry copying, nor does
        // a new allocation of the inputs of a kept build still held (print settings, a colour
        // mapping). A key only a later build can match is made beside this one.
        let mut content = self.kept.iter().find(|k| is(&k.build, ev)).map(|k| k.content).or_else(|| self.held_content(name, ev));
        if content.is_none() && self.kept.iter().any(|k| k.name == *name) {
            content = Some(scene_content(ev));
        }
        let kept = content.and_then(|content| self.kept.iter().find(|k| k.content == content && k.name == *name && k.overlay == overlay && k.zones == zones && k.blocked == blocked)).map(|k| k.scene.clone());
        let previous = self.kept.iter().rev().find(|k| k.name == *name && k.overlay == overlay && k.zones == zones && k.blocked == blocked).map(|k| k.scene.as_ref());
        let pool = self.pool.as_ref();
        let build = |progress: &mut dyn FnMut(&'static str, f32)| plate_scene::build_analysis_reusing(ev, name, overlay, previous, pool, progress);
        let (scene, content) = match (kept, content) {
            (Some(scene), Some(content)) => (scene, content),
            (None, Some(content)) => (build(progress), content),
            (_, None) => match pool {
                Some(pool) => pool.scope(|s| {
                    let key = s.spawn(|| scene_content(ev));
                    let scene = build(progress);
                    (scene, key.join().unwrap_or_else(|_| scene_content(ev)))
                }),
                None => (build(progress), scene_content(ev)),
            },
        };
        let held = session.builds().any(|b| Arc::ptr_eq(b, ev));
        if held {
            for k in &mut self.kept {
                // Migrate an allocation replaced in place, but keep aliases still owned by
                // another retained plate. Editing one must not evict the other's scene.
                if k.content == content && k.name == *name && !session.builds().any(|b| is(&k.build, b)) {
                    k.build = Arc::downgrade(ev);
                }
            }
        }
        self.kept.retain(|k| (!is(&k.build, ev) || k.name == *name) && session.builds().any(|b| is(&k.build, b)));
        if held && !self.kept.iter().any(|k| is(&k.build, ev) && k.name == *name && k.overlay == overlay && k.zones == zones && k.blocked == blocked) {
            self.kept.push(KeptScene { build: Arc::downgrade(ev), content, name: name.clone(), overlay, zones, blocked, scene: scene.clone() });
        }
        scene
    }

    /// The content key of a kept build of this plate, still held somewhere, whose scene inputs
    /// are `ev`'s, value for value.
    fn held_content(&self, name: &str, ev: &Evaluated) -> Option<[u8; 32]> {
        let mut inputs = None;
        let mut tried: Vec<*const Evaluated> = Vec::new();
        self.kept.iter().filter(|k| k.name == name).find_map(|k| {
            let old = k.build.upgrade()?;
            if tried.contains(&Arc::as_ptr(&old)) {
                return None;
            }
            tried.push(Arc::as_ptr(&old));
            let inputs = inputs.get_or_insert_with(|| scene_inputs(ev));
            same_inputs(&scene_inputs(&old), inputs).then_some(k.content)
        })
    }
}

fn plate_update(session: &mut Session, ev: Arc<Evaluated>, scene: Arc<Scene>) -> PlateUpdate {
    let markers = fab::print::issue_markers(&ev.printability);
    let (params, program) = match session.params() {
        Ok(model) => (crate::param_view::views(&model, &ev), session.compiled.clone().map(|c| (c, model))),
        Err(_) => (Vec::new(), None),
    };
    let measurements = project_measurements(session);
    let test_prints = project_test_prints(session, &ev);
    (ev, scene, markers, params, program, measurements, test_prints, session.model.measures_structure())
}

/// The project's test prints where they stand on the plate `ev`, as the views show them.
fn project_test_prints(session: &Session, ev: &Evaluated) -> Vec<fab::api::TestPrintView> {
    session.model.project().test_prints.iter().filter_map(|t| {
        let placed = ev.test_print_box(t)?;
        Some(fab::api::TestPrintView { name: t.name.clone(), object: t.part(), center: placed.center, size: placed.size, turn: placed.turn, pose: t.pose, lay: ev.test_print_lay(t), on: t.on, brim: t.brim })
    }).collect()
}

fn measure_fit(session: &mut Session, a: FitPick, b: FitPick, turn: f64) -> Result<PlateFit, String> {
    use fab_ai::fit::{measure_planes, PickPlane};
    use fab_model::eval::affine_mul;
    use fab_model::params::{xf_dir, xf_point};
    use makepad_csg_mech::geom::{cross, dot, len, norm, p3, sub, v3};

    if a.part == b.part { return Err(fab::api::FIT_DIFFERENT_PARTS.into()); }
    let ev = session.last.as_ref().ok_or("No plate is ready to measure")?;
    let plane = |pick: &FitPick| -> Result<_, String> {
        let (i, part) = ev.plate.placed_parts().enumerate().find(|(_, p)| p.object == pick.part)
            .ok_or_else(|| format!("{} is no longer on the plate", pick.part))?;
        let frame = ev.placed_frame(i).ok_or_else(|| format!("The placement of {} is unavailable", part.name))?;
        let inverse = crate::paint_edit::inverse(frame).ok_or_else(|| format!("The placement of {} cannot be inverted", part.name))?;
        let at = v3(xf_point(&inverse, pick.point));
        // A plate plane pulls back by the transpose of the model-to-plate linear map.
        let normal = v3(std::array::from_fn(|k| (0..3).map(|r| frame[r][k] * pick.normal[r]).sum()));
        if !at.is_finite() || !normal.is_finite() || normal.length_sq() == 0.0 {
            return Err(format!("Pick a face on {} again", part.name));
        }
        Ok((PickPlane { part: part.name.as_str(), at, normal }, frame, inverse))
    };
    let (a_plane, frame, _) = plane(&a)?;
    let (b_plane, b_frame, b_inverse) = plane(&b)?;
    let mesh_b = session.eval.object_mesh(&b.part)?;
    let fit = measure_planes(&session.eval.object_mesh(&a.part)?, &mesh_b, a_plane, b_plane, turn)?;
    let rotation = makepad_csg_math::Mat4d::rotation(fit.axis, fit.degrees.to_radians());
    let pose = std::array::from_fn(|r| [rotation.v[r], rotation.v[4 + r], rotation.v[8 + r], fit.translation.component(r)]);
    let ghost = affine_mul(&affine_mul(frame, &pose), &b_inverse);
    let on_plate = |p| xf_point(frame, p3(p));
    let gaps: [Option<FitGap>; 4] = std::array::from_fn(|i| fit.gaps[i].map(|gap| {
        let (from, to) = (on_plate(gap.a), on_plate(gap.b));
        FitGap { from, to, distance_mm: len(sub(to, from)), direction: norm(xf_dir(frame, p3(fit.directions[i]))) }
    }));
    let smallest = gaps.iter().enumerate().filter_map(|(i, g)| Some((i, g.as_ref()?.distance_mm)))
        .min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
    let overlap_bounds = fit.overlap_bounds.map(|bounds| std::array::from_fn(|corner| {
        xf_point(frame, std::array::from_fn(|k| if corner & (1 << k) == 0 { bounds.min.component(k) } else { bounds.max.component(k) }))
    }));
    let [x, y, z] = frame.map(|[x, y, z, _]| [x, y, z]);
    // A field-drawn part may have no display triangles. Its evaluated mesh always describes
    // the same solid we measured. Pack it once here, including its fitted pose, for the aux pass.
    let to_plate = affine_mul(&ghost, b_frame);
    let points: Vec<_> = mesh_b.vertices.iter().map(|&p| v3(xf_point(&to_plate, p3(p)))).collect();
    let mut batch = fab::model::RenderBatch::default();
    batch.indices.reserve(mesh_b.triangles.len() * 3);
    batch.vertices.reserve(mesh_b.triangles.len() * 3 * fab::model::VERTEX_STRIDE);
    for triangle in &mesh_b.triangles {
        let [p, q, r] = triangle.map(|i| points[i as usize]);
        let normal = p3((q - p).cross(r - p).normalize()).map(|v| v as f32);
        for point in [p, q, r] {
            batch.indices.push(batch.indices.len() as u32);
            batch.push_vertex(&fab::model::Vertex { position: p3(point).map(|v| (v * 0.001) as f32),
                normal, element: b.element.0 as f32, ..Default::default() });
        }
    }
    Ok(PlateFit { part_b: b.part, ghost, ghost_mesh: Mutex::new(Some(batch)), gaps, smallest, seat: fit.seat,
        overlap_mm3: fit.overlap_mm3 * dot(x, cross(y, z)).abs(), overlap_bounds, turn })
}

/// The plate scene is Z-up metres, exactly the project's plate axes scaled by 1/1000.
/// Face rulers keep two extra points: the tips of unit-mm normals at their two anchors.
/// This retains both a parallel gap and a non-parallel angle using the model's point schema.
pub fn measurement_to_model(m: &fab::api::Measurement) -> fab_model::project::Measure {
    let mut points: Vec<[f64; 3]> = m.points.iter().map(|p| [p.x as f64 * 1000.0, p.y as f64 * 1000.0, p.z as f64 * 1000.0]).collect();
    if m.kind == fab::api::MeasureKind::FaceDistance && points.len() == 2 && m.normals.len() >= 2 {
        for i in 0..2 {
            let normal = m.normals[i].normalize();
            let p = points[i];
            points.push([p[0] + normal.x as f64, p[1] + normal.y as f64, p[2] + normal.z as f64]);
        }
    }
    fab_model::project::Measure { name: m.name.clone(), kind: fab::tools::measure::kind_name(m.kind).into(), points }
}

pub fn measurement_from_model(m: &fab_model::project::Measure) -> fab::api::Measurement {
    use fab::tools::measure;
    let kind = measure::parse_kind(&m.kind);
    let mut points: Vec<_> = m.points.iter().map(|p| measure::world(p.map(|v| v * 0.001))).collect();
    let mut normals = Vec::new();
    if kind == Some(fab::api::MeasureKind::FaceDistance) && points.len() >= 2 {
        if m.points.len() == 4 {
            for i in 0..2 {
                normals.push(measure::world(std::array::from_fn(|j| m.points[i + 2][j] - m.points[i][j])).normalize());
            }
            points.truncate(2);
        } else {
            // Two-point rulers from fab.measure describe the gap along their connecting line.
            let direction = points[1] - points[0];
            let normal = if direction.length() > 1e-9 { direction.normalize() } else { vec3(0.0, 0.0, 1.0) };
            normals = vec![normal; 2];
        }
    }
    let units = fab::api::Units::millimeters();
    let mut result = kind.and_then(|kind| measure::commit_with_normals(kind, points.clone(), normals.clone(), &units))
        // Keep a row for every model index, including unknown kinds and incomplete AI rulers.
        .unwrap_or_else(|| fab::api::Measurement {
            name: None, kind: kind.unwrap_or_default(), points, normals,
            value: f64::NAN, label: format!("{}: invalid or incomplete measurement", m.kind), circle: None, gap: None,
        });
    result.name = m.name.clone();
    result
}

fn project_measurements(session: &Session) -> Vec<fab::api::Measurement> {
    session.model.project().measures.iter().map(measurement_from_model).collect()
}

/// Tree and viewport edits use the same single-change transaction as fab.measure.
pub fn measurement_action(action: &fab::api::MeasureAction) -> Option<fab_model::Change> {
    use fab::api::MeasureAction;
    Some(match action {
        MeasureAction::Select(_) => return None,
        MeasureAction::Delete(index) => fab_model::Change::MeasureRemove { index: *index },
        MeasureAction::Rename(index, name) => fab_model::Change::MeasureSet {
            index: *index, points: None, name: Some((!name.is_empty()).then(|| name.clone())),
        },
    })
}

/// What the model worker is on, in words, and the job strip's jobs queued behind it, which say
/// what they wait for.
#[derive(Default)]
struct WorkerWords {
    doing: Option<String>,
    queued: Vec<jobs::JobReporter>,
}

impl WorkerWords {
    fn waiting(&self) -> String {
        match &self.doing {
            Some(what) => format!("waiting for {what}"),
            // Nothing runs on the worker: its next turn waits for a thread of the pool.
            None => "waiting for a free worker thread".to_string(),
        }
    }

    /// The worker went on to `doing`; `started` is the job that left the queue for it.
    fn set(&mut self, doing: Option<String>, started: Option<JobId>) {
        self.doing = doing;
        if let Some(id) = started {
            self.queued.retain(|r| r.id() != id);
        }
        let words = self.waiting();
        for r in &self.queued {
            r.stage(words.clone(), None, None);
        }
    }
}

/// What the worker is on in words, whether the job strip shows that job or not.
fn job_words(job: &Job) -> String {
    match job {
        Job::MakeCalibration { .. } => "the test part".to_string(),
        Job::Modelling(mode) => format!("rebuilding in {mode:?} mode"),
        Job::AutoArrange(on) => if *on { "updating plate arrangement" } else { "freezing design positions" }.to_string(),
        Job::MeshFields(false) => "meshing the field parts".to_string(),
        Job::Thumbnail(_) => "a thumbnail".to_string(),
        Job::Painted(_) => "the plates' pictures".to_string(),
        Job::PrintSetup { .. } => "the print setup".to_string(),
        Job::Mapped(_) => "the colour mapping".to_string(),
        Job::ColourMode(mode, _) => mode.label().to_string(),
        Job::PatternsGrown => "the grown patterns".to_string(),
        Job::BendsMeasured(_) => "the bonds' bends".to_string(),
        Job::Overlay(_) => "the surface shading".to_string(),
        Job::TestMode(_) => "the test prints' choice".to_string(),
        Job::OverhangList { .. } => "the overhang list".to_string(),
        Job::EncodeSheets { .. } => "the review sheets".to_string(),
        Job::ServeXr => "the headset link".to_string(),
        Job::Preview { .. } => "the live preview".to_string(),
        Job::SubobjectSplit { .. } => "the subobject preview".to_string(),
        Job::Solved(s) => s.study.to_string(),
        Job::SetEnv { .. } => "the electronics boards".to_string(),
        Job::Docs { .. } => "the electronics documents".to_string(),
        Job::Memory { .. } => "the chips' EEPROMs".to_string(),
        Job::Grown(_) | Job::GrownSettled(_) => "a grown part".to_string(),
        Job::ClayTier3Ready { .. } | Job::ClayPitchPlan { .. } => "a part's sculpted clay".to_string(),
        job => {
            let title = job_title(job).unwrap_or_default();
            let mut c = title.chars();
            c.next().map_or(String::new(), |first| first.to_lowercase().chain(c).collect())
        }
    }
}

/// What the job strip calls a worker job; none for work that never takes long enough
/// to show (or shows its own progress elsewhere).
fn model_author(by: fab_elec_design::By) -> Author {
    use fab_elec_design::By;
    match by {
        By::Agent { .. } => Author::Agent,
        By::Ai { .. } => Author::Ai,
        By::Person | By::Disk => Author::Person,
    }
}

fn authored_title(title: String, author: Author) -> String {
    match author {
        Author::Ai => format!("AI: {title}"),
        Author::Agent => format!("Agent: {title}"),
        Author::Person => title,
    }
}

fn job_title(job: &Job) -> Option<String> {
    let file = |p: &std::path::Path| p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().to_string());
    Some(match job {
        Job::ImportFile { path, .. } => format!("Importing {}", file(path)),
        Job::Calibration { coupon, .. } => format!("Placing {}", coupon.name),
        Job::Open { path, .. } => format!("Opening {}", file(path)),
        Job::SnapshotOpen { .. } => "Opening a plate snapshot".to_string(),
        Job::SnapshotGet(_) => return None,
        Job::Demo { demo, .. } => format!("Opening {}", demo.title),
        Job::Reload { .. } => "Reading the plate's file".to_string(),
        Job::DeletePlate { .. } => "Moving the plate to the trash".to_string(),
        Job::AddScripts { paths, .. } => match paths.as_slice() {
            [path] => format!("Placing {}", file(path)),
            more => format!("Placing {} files", more.len()),
        },
        Job::Call { tool, .. } => tool_title(tool),
        Job::ImportMesh { made, .. } => format!("Placing {}", made.name),
        Job::MakePrintable { .. } => "Making it printable".to_string(),
        Job::Amend { inner, .. } => return job_title(inner),
        Job::Param { .. } | Job::Link { .. } | Job::Source { .. } | Job::Edit { .. } | Job::FaceTransform { .. } | Job::Command { .. } | Job::SeamBevel { .. } | Job::DeleteParts { .. } | Job::PaintEdit { .. } | Job::ClayPitchReady { .. } | Job::Place { .. } => "Rebuilding the plate".to_string(),
        Job::TestPrints { .. } | Job::LayTest { .. } => "Updating the test prints".to_string(),
        Job::History { undo, .. } => if *undo { "Undoing" } else { "Redoing" }.to_string(),
        Job::Quit { .. } => "Saving the plate before quitting".to_string(),
        Job::SaveView { .. } | Job::Fit { .. } | Job::ViewPick { .. } => return None,
        Job::Modelling(mode) => format!("Rebuilding in {mode:?} mode"),
        Job::MeshFields(true) => "Meshing the field parts".to_string(),
        Job::ExactDetail(_) => "Refining the exact parts".to_string(),
        Job::MakeCalibration { .. } | Job::MeshFields(false) | Job::AutoArrange(_) | Job::Thumbnail(_) | Job::Painted(_) | Job::PrintSetup { .. } | Job::ColourMode(..) | Job::Mapped(_) | Job::PatternsGrown | Job::BendsMeasured(_) | Job::Overlay(_) | Job::TestMode(_) | Job::OverhangList { .. } | Job::EncodeSheets { .. } | Job::ServeXr | Job::Preview { .. } | Job::SubobjectSplit { .. } | Job::Solved(_) | Job::SetEnv { .. } | Job::Docs { .. } | Job::Memory { .. } | Job::Grown(_) | Job::GrownSettled(_) | Job::ClayTier3Ready { .. } | Job::ClayPitchPlan { .. } | Job::RoundPlan { .. } | Job::EdgeBevelPlan { .. } => return None,
    })
}

/// How much of a load's job its build is (the rest: the view made of it), for its bar.
const LOAD_BUILT: f32 = 0.5;

/// A scene build's stage in a person's words.
fn scene_words(stage: &str) -> &'static str {
    match stage {
        "materials" | "elements" | "batches" => "its parts",
        "geometry" => "their surfaces",
        "overlap" => "where they touch",
        "bvh" => "what the pointer is over",
        _ => "",
    }
}

/// What a load puts on the bed, for the view's progress card to name.
#[derive(Clone)]
pub enum LoadOf {
    /// A plate on the list, by id.
    Plate(String),
    /// A demo, as it ships.
    Demo(&'static crate::demo_part::Demo),
    /// A file opened.
    File(PathBuf),
}

/// Another document on its way to the bed: the call that asked for it and its job, whose steps
/// and cancel the view's progress card shows (the job strip's line leaves it out).
#[derive(Clone)]
pub struct Load {
    pub call: u64,
    pub job: JobId,
    pub of: LoadOf,
}

/// The document a job puts on the bed in place of the one there, if it is one that does.
fn loads(job: &Job) -> Option<LoadOf> {
    match job {
        Job::Open { path, .. } => Some(LoadOf::File(path.clone())),
        Job::Demo { demo, .. } => Some(LoadOf::Demo(demo)),
        Job::Call { tool, args, .. } if tool == "plates" && args.get("action").and_then(Value::as_str) == Some("open") => {
            match (args.get("demo").and_then(Value::as_str), args.get("id").and_then(Value::as_str)) {
                (Some(key), _) => crate::demo_part::demo(key).map(LoadOf::Demo),
                (None, Some(id)) => Some(LoadOf::Plate(id.to_string())),
                (None, None) => None,
            }
        }
        _ => None,
    }
}

/// Whether a job can put another document on the bed, or finish saving it at quit.
fn replaces_document(job: &Job) -> bool {
    match job {
        Job::SnapshotOpen { .. } | Job::Open { .. } | Job::Demo { .. } | Job::Reload { .. } | Job::DeletePlate { .. }
        | Job::Calibration { .. } | Job::Quit { .. } | Job::ImportFile { new_plate: true, .. } => true,
        Job::Call { tool, args, .. } => crate::switches_bed(tool, args),
        _ => false,
    }
}

/// A hold on plate loads, for a test or an agent that acts on a load still on its way, whatever
/// the plate: with `hold-loads on` (the app's remote command) each load's build stops on its
/// worker once it has made its first step, its bar past 0 at the next one's start, until
/// `hold-loads off`, its cancel (a newer load, Cancel on its card) or a quit lets it go. The hold
/// is each load's own: the load hands its build a gate for its job alone
/// ([`fab_model::eval::BuildGate`]), so no other build (another job's, a preview's) stops at it.
/// Each answer says whether it is on and which loads wait at it, with their bars' fractions and
/// steps, and the loads it held since it went on: the step each held at, the step it is in now and
/// how it ended (a load its cancel lets go of ends in the step it held at). The worker waits on a
/// condition the command and the cancel signal; the UI thread only sets the flag and wakes it.
mod load_hold {
    use makepad_strict_json::{obj, s, Value};
    use makepad_widgets::jobs::{self, JobId, JobReporter};
    use makepad_widgets::Cx;
    use std::sync::{Condvar, Mutex};

    pub struct LoadHold {
        state: Mutex<State>,
        let_go: Condvar,
    }

    struct State {
        on: bool,
        /// The loads stopped at it now, by their jobs.
        waiting: Vec<JobId>,
        /// The loads it held since it went on, each with its step's words at the hold.
        held: Vec<(JobId, String)>,
    }

    /// The app's, which `hold-loads` sets.
    pub static HOLD: LoadHold = LoadHold::new();

    impl LoadHold {
        pub const fn new() -> LoadHold {
            LoadHold { state: Mutex::new(State { on: false, waiting: Vec::new(), held: Vec::new() }), let_go: Condvar::new() }
        }

        /// Puts the hold on (its loads held so far forgotten), or takes it off and lets every
        /// waiting load go.
        pub fn set(&self, on: bool) {
            let mut state = self.state.lock().unwrap();
            if on && !state.on {
                state.held.clear();
            }
            state.on = on;
            drop(state);
            self.let_go.notify_all();
        }

        /// A load's cancel hook: the loads at the hold look again. (The lock first: a worker
        /// between its look and its wait has the lock, so it waits before this wakes it.)
        pub fn wake(&self) {
            drop(self.state.lock().unwrap());
            self.let_go.notify_all();
        }

        /// Whether it is on, the loads waiting at it, and the loads it held since it went on.
        pub fn waiting(&self) -> (bool, Vec<JobId>, Vec<(JobId, String)>) {
            let state = self.state.lock().unwrap();
            (state.on, state.waiting.clone(), state.held.clone())
        }

        /// The load `job`'s build, at its gate: it waits here while the hold is on and the load
        /// is not cancelled.
        pub fn wait(&self, job: &JobReporter) {
            // (the board's lock before the hold's, never inside it)
            let step = jobs::board().get(job.id()).map(|j| j.stage_words()).unwrap_or_default();
            let mut state = self.state.lock().unwrap();
            if !state.on || job.is_cancelled() {
                return;
            }
            state.held.push((job.id(), step));
            state.waiting.push(job.id());
            while state.on && !job.is_cancelled() {
                state = self.let_go.wait(state).unwrap();
            }
            state.waiting.retain(|id| *id != job.id());
        }
    }

    /// Registers `hold-loads`, for the process.
    pub fn register() {
        makepad_widgets::makepad_platform::remote::register_app_command(
            "hold-loads",
            "[on|off]",
            "with on, each plate load's build stops once it has made its first step (its bar past 0) until off or its cancel; answers {hold, waiting: [{job, at: its bar's fraction, stage}] for the loads stopped at it, held: [{job, title, held_in: its step at the hold, now_in: its step now, end: running|done|failed|cancelled}] for those it held since it went on}",
            |_| "",
            command,
        );
    }

    fn command(_cx: &mut Cx, words: &[String], _kv: &[(String, String)]) -> Vec<String> {
        match words.get(1).map(String::as_str) {
            Some("on") => HOLD.set(true),
            Some("off") => HOLD.set(false),
            None => {}
            Some(other) => return vec![format!("{{\"err\":\"hold-loads takes on or off, not {other}\"}}")],
        }
        let (on, waiting, held) = HOLD.waiting();
        let waiting = waiting.into_iter().map(|id| {
            let snap = jobs::board().get(id);
            obj(vec![
                ("job", Value::Int(id.0 as i64)),
                ("at", snap.as_ref().and_then(|j| j.fraction).map_or(Value::Null, |f| Value::F64(f as f64))),
                ("stage", s(snap.map(|j| j.stage_words()).unwrap_or_default())),
            ])
        });
        let held = held.into_iter().map(|(id, held_in)| {
            let snap = jobs::board().get(id);
            let end = match snap.as_ref().map(|j| &j.end) {
                None => "gone",
                Some(jobs::JobEnd::Running) => "running",
                Some(jobs::JobEnd::Done { .. }) => "done",
                Some(jobs::JobEnd::Failed { .. }) => "failed",
                Some(jobs::JobEnd::Cancelled) => "cancelled",
            };
            obj(vec![
                ("job", Value::Int(id.0 as i64)),
                ("title", s(snap.as_ref().map(|j| j.title.clone()).unwrap_or_default())),
                ("held_in", s(held_in)),
                ("now_in", s(snap.map(|j| j.stage_words()).unwrap_or_default())),
                ("end", s(end.to_string())),
            ])
        });
        vec![obj(vec![("hold", Value::Bool(on)), ("waiting", Value::Arr(waiting.collect())), ("held", Value::Arr(held.collect()))]).to_json()]
    }
}

/// Whether a job builds (or rebuilds) the model on the plate, for the viewport's progress.
fn builds_model(job: &Job) -> bool {
    match job {
        Job::Modelling(_) | Job::SetEnv { .. } | Job::SnapshotOpen { .. } => true,
        Job::Amend { inner, .. } => builds_model(inner),
        Job::ImportFile { .. } | Job::Calibration { .. } | Job::Open { .. } | Job::Demo { .. } | Job::Reload { .. } | Job::DeletePlate { .. } | Job::AddScripts { .. } | Job::ImportMesh { .. } | Job::MakePrintable { .. } | Job::Param { .. } | Job::Link { .. } | Job::Source { .. } | Job::Edit { .. } | Job::FaceTransform { .. } | Job::Command { .. } | Job::SeamBevel { .. } | Job::DeleteParts { .. } | Job::PaintEdit { .. } | Job::ClayPitchReady { .. } | Job::Place { .. } | Job::History { .. } => true,
        Job::Call { tool, .. } => matches!(tool.as_str(), "apply" | "script" | "exact" | "edges" | "weave" | "place" | "lay_flat" | "new" | "plates"),
        _ => false,
    }
}

/// Whether a job changes what the plate slices from: one that builds the model, a live value's
/// preview, or the colour mapping (the tools the parts print with: its plate's input goes out
/// with its `Done`, and until then the old mapping's slice is not resumed).
fn shapes_model(job: &Job) -> bool {
    builds_model(job) || matches!(job, Job::Preview { .. } | Job::Mapped(_))
}

/// The field of `object` on `ev`'s plate, when it is placed there.
fn placed_field_of<'a>(ev: &'a Evaluated, object: &str) -> Option<&'a fab_model::eval::PartField> {
    ev.plate.placed_parts().position(|p| p.object == object).and_then(|i| ev.placed_field(i))
}

/// What a pitch switch of `object` to `pitch_mm` would replay on the GPU: the part's field
/// (its key and shape) and the log its clay is made of. `None` when there is nothing for the
/// GPU in it: no plate, a part without clay bound to its anchor or at that pitch already, or
/// a log that is not the one the pitch is set on. Lookups only.
pub(crate) fn clay_pitch_source(session: &fab_ai::Session, object: &str, pitch_mm: f32) -> Option<([u8; 32], Arc<fab::fab_sdf_engine::makepad_csg_sdf::SdfShape>, Arc<fab::fab_sdf_engine::makepad_csg_sdf::strokes::Strokes>)> {
    use fab::fab_sdf_engine::makepad_csg_sdf::clay::AnchorStatus;
    use fab::fab_sdf_engine::makepad_csg_sdf::SdfNode;
    let (c, ev) = (session.compiled.as_ref()?, session.last.as_ref()?);
    let field = placed_field_of(ev, object)?;
    matches!(field.shape.sculpt_root(), SdfNode::Clay { island, .. } if island.anchor_status == AnchorStatus::Bound && island.pitch != pitch_mm).then_some(())?;
    // The log the part's clay is made of, as its build finds it; the pitch is set on the
    // script's sculpt log, and only that one is planned.
    let (inst, _) = c.part(object)?;
    let file = fab_model::program::strokes_files(inst.script.source()).into_iter().find(|f| c.strokes.get(f).is_some_and(|l| l.has_clay()))?;
    (file == crate::paint_edit::strokes_file_of(&inst.script.file, fab::api::PaintTarget::Color)).then_some(())?;
    Some((field.key, field.shape.clone(), c.strokes.get(&file)?.clone()))
}

/// The GPU's replay of `strokes` at `pitch_mm` over the clay base of `shape` (the part's
/// field, keyed `field_key`), in the frame of the anchor its island has. `None` for a log
/// under the replay's thresholds (too few dabs, or too few bricks made), which the model
/// bakes sooner than a GPU item starts.
///
/// Cost: each dab's brick boxes, and a sample of the base per brick a spray reaches unmade
/// (milliseconds to seconds for a long log at a fine pitch over a mesh): never on the UI
/// thread ([`plan_clay_pitch`] runs it on the pool).
pub(crate) fn clay_pitch_replay(object: String, pitch_mm: f32, field_key: [u8; 32], shape: &Arc<fab::fab_sdf_engine::makepad_csg_sdf::SdfShape>, strokes: &fab::fab_sdf_engine::makepad_csg_sdf::strokes::Strokes) -> Option<fab::viewport::clay::ClayPitchReplay> {
    use fab::fab_sdf_engine::clay_gpu::{ClayReplayPlan, GPU_MATERIALIZE_THRESHOLD, GPU_REPLAY_DAB_THRESHOLD};
    use fab::fab_sdf_engine::makepad_csg_sdf::SdfNode;
    let started = std::time::Instant::now();
    let SdfNode::Clay { island, of } = shape.sculpt_root() else { return None };
    let dabs: usize = strokes.applied().map(|(i, _)| strokes.stroke_points(i).len().saturating_sub(1).max(1)).sum();
    if dabs < GPU_REPLAY_DAB_THRESHOLD {
        return None;
    }
    // The base in the part's frame: the plan asks it where the island's canonical frame lies.
    let base = |p: [f64; 3]| fab::fab_sdf_engine::makepad_csg_sdf::distance(of, makepad_csg_math::Vec3d::new(p[0], p[1], p[2]));
    let (plan, from_canonical) = ClayReplayPlan::from_anchored(pitch_mm, strokes, &island.anchor, &island.anchor_status, &base);
    let bricks = plan.born_dab.iter().filter(|b| **b != u32::MAX).count();
    if plan.dabs() < GPU_REPLAY_DAB_THRESHOLD || bricks < GPU_MATERIALIZE_THRESHOLD {
        return None;
    }
    let strokes_key = fab_model::clay_regen::pitch_log_key(strokes, pitch_mm);
    log!("fab: the clay of {object} planned at {pitch_mm} mm for the GPU in {:.1} ms ({} dabs, {bricks} bricks made, {} in all)", started.elapsed().as_secs_f64() * 1e3, plan.dabs(), plan.coords.len());
    Some(fab::viewport::clay::ClayPitchReplay { object, pitch_mm, field_key, shape: shape.clone(), strokes_key, plan, from_canonical })
}

/// Plan the GPU's replay of `object`'s log at `pitch_mm` ([`Job::ClayPitchPlan`]). On the
/// model's strand: [`clay_pitch_source`]'s lookups. The plan ([`clay_pitch_replay`]) is built
/// on the pool, off this strand and the UI thread, and posted as
/// `HostAction::ClayPitchPlanned`; `HostAction::ClayPitchCpu` is posted instead when there is
/// nothing for the GPU in it.
fn plan_clay_pitch(session: &fab_ai::Session, pool: &TaskPool, bed: u64, object: String, pitch_mm: f32) {
    let Some((field_key, shape, strokes)) = clay_pitch_source(session, &object, pitch_mm) else {
        Cx::post_action(HostAction::ClayPitchCpu { bed, object, pitch_mm });
        return;
    };
    let named = object.clone();
    let plan = move || match clay_pitch_replay(object.clone(), pitch_mm, field_key, &shape, &strokes) {
        Some(replay) => Cx::post_action(HostAction::ClayPitchPlanned { bed, replay: Mutex::new(Some(Box::new(replay))) }),
        None => Cx::post_action(HostAction::ClayPitchCpu { bed, object, pitch_mm }),
    };
    match pool.submit_named(Class::Interactive, "fab clay pitch plan", plan) {
        Ok(h) => h.detach(),
        Err(e) => {
            log!("fab: a clay pitch plan could not start: {e:?}");
            Cx::post_action(HostAction::ClayPitchCpu { bed, object: named, pitch_mm });
        }
    }
}

/// Switch a part's clay to the pitch `ready` was replayed at ([`Job::ClayPitchReady`]): the
/// edit `PartAction::SetClayPitch` makes, as one undo step, whose build takes `ready.island`
/// for the part in place of baking its log (`Evaluator::seed_clay_pitch`), so the slicer, the
/// views, the mechanics and an export read the GPU's island from the plate. The island is
/// offered only while the part still holds the field it was planned of; a part that moved on
/// (or a build that bakes it for another log or anchor pose) bakes the log as ever. No
/// geometry is built here but the commit's own build.
pub(crate) fn commit_clay_pitch(session: &mut fab_ai::Session, ready: fab::viewport::clay::ClayPitchReady) -> fab_ai::Reply {
    let action = fab::api::PartAction::SetClayPitch { object: ready.object.clone(), pitch_mm: ready.pitch_mm };
    let edits = match (&session.compiled, &session.last) {
        (Some(c), Some(ev)) => crate::paint_edit::edits(c, ev, &action, None),
        _ => Err("No plate is ready to paint".into()),
    };
    let edits = match edits {
        Ok(edits) => edits,
        Err(error) => return fab_ai::Reply { ok: false, text: format!("{{error: {}}}", fab_ai::out::quote(&error)), images: Vec::new(), update: None, render: None },
    };
    let current = session.last.as_ref().and_then(|ev| placed_field_of(ev, &ready.object)).is_some_and(|field| field.key == ready.field_key);
    if current {
        session.eval.seed_clay_pitch(&ready.object, ready.strokes_key, ready.island);
    } else {
        log!("fab: {} moved on since its clay was replayed at {} mm: the model bakes it", ready.object, ready.pitch_mm);
    }
    let reply = session.commit("paint", edits);
    // An island no build took (the build failed or was stopped before the part) is never
    // taken by a later one.
    session.eval.clear_clay_pitch_seeds();
    reply
}

/// What the pool runs a job at. A job that is not one of the background's is what a person (or
/// their AI) asked for, or what comes straight of it: it ranks above the tile tracer and the live
/// slice, which leave at their next item. At their class it got a worker only when they were over
/// their share: a resize sat at "waiting for a free worker" for minutes. What a study, a grow or a
/// pattern sends back when it is ready has nobody waiting on it: it goes behind all of that.
fn class_of(job: &Job) -> Class {
    match job {
        Job::Solved(_) | Job::SetEnv { .. } | Job::Docs { .. } | Job::Memory { .. } | Job::Grown(_) | Job::GrownSettled(_) | Job::PatternsGrown | Job::ClayTier3Ready { .. } => Class::Visible,
        Job::MeshFields(false) | Job::ExactDetail(_) | Job::Thumbnail(_) | Job::Painted(_)
        | Job::EncodeSheets { .. } | Job::MakeCalibration { .. } | Job::PrintSetup { .. }
        | Job::Mapped(_) | Job::BendsMeasured(_) | Job::Overlay(_) | Job::TestMode(_) | Job::OverhangList { .. } => Class::Background,
        _ => Class::Interactive,
    }
}

/// Work a quit leaves when it is still queued ([`ModelHost::quit`]): pictures and what the view
/// derives from the plate, nothing the person made or asked to keep. Each comes again from the
/// plate at the next start.
fn left_at_quit(job: &Job) -> bool {
    matches!(job, Job::Thumbnail(_) | Job::Painted(_) | Job::MeshFields(false) | Job::ExactDetail(_)
        | Job::ColourMode(..) | Job::Mapped(_) | Job::BendsMeasured(_) | Job::Overlay(_) | Job::TestMode(_) | Job::ClayTier3Ready { .. })
}

/// Work a quit makes stale by its ticket ([`ModelHost::quit`]): queued, it never starts; it reads
/// what the view shows and keeps nothing.
fn stale_at_quit(job: &Job) -> bool {
    matches!(job, Job::Preview { .. } | Job::SubobjectSplit { .. } | Job::PrintSetup { .. } | Job::OverhangList { .. } | Job::Fit { .. })
}

/// One job a quit waits for ([`ModelHost::keeping`]), counted from its queueing until it ends or is
/// dropped unrun.
struct Keeping(Arc<AtomicUsize>);

impl Drop for Keeping {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

/// The plate's view in its folder. Deleting the plate on the bed also switched it: its trashed
/// folder stays gone.
fn write_view(store: &fab_ai::plates::PlateStore, plate: &str, view: &PlateView) {
    if store.dir(plate).is_dir() {
        if let Err(e) = fab_model::project::write_atomic(&store.view_file(plate), view.to_file_text().as_bytes()) {
            log!("fab: the plate's view could not be saved: {e}");
        }
    }
}

/// A job that changes the shape holds the live slice from when it is queued (the old shape's
/// slice stops: [`crate::live_slice::shape_changed`]) until it is over, however it ends: a new
/// plate, the same plate, nothing to build, a failure, superseded or cancelled before it
/// started. Each end comes as [`HostAction::ShapeJobOver`], after the `Done` or `Preview` that
/// carries its plate; the slice goes on once no such job is left ([`ModelHost::shaping`]).
struct SliceHold {
    held: Arc<AtomicUsize>,
    built: bool,
}

impl SliceHold {
    fn take(held: &Arc<AtomicUsize>, built: bool) -> Self {
        held.fetch_add(1, Ordering::AcqRel);
        crate::live_slice::shape_changed();
        SliceHold { held: held.clone(), built }
    }
}

impl Drop for SliceHold {
    fn drop(&mut self) {
        self.held.fetch_sub(1, Ordering::AcqRel);
        Cx::post_action(HostAction::ShapeJobOver { built: self.built });
    }
}

/// Route repairs through the same model-worker job as the Parts and Issues actions.
fn tool_job(id: u64, tool: &str, args: Value) -> Job {
    if tool == "import" {
        if let Some(path) = args.get("path").and_then(Value::as_str) {
            return Job::ImportFile { id, path: PathBuf::from(path), new_plate: args.get("new_plate").and_then(Value::as_bool).unwrap_or(false) };
        }
    }
    if tool == "make_printable" {
        if let Some(object) = args.get("object").and_then(Value::as_str).map(str::to_string) {
            return Job::MakePrintable { id, object, opts: args, render: true };
        }
    }
    Job::Call { id, tool: tool.into(), args }
}

/// `fab.supports {verdicts: true}`: each piece's way out, a search too slow for the model worker. It
/// runs at low priority, one task a piece, the person sees how far it got and can cancel it, and the
/// call's answer waits for it.
fn check_verdicts(pool: &TaskPool, id: u64, person: Option<Arc<crate::journal::PersonReply>>, check: Arc<fab_ai::supports::VerdictJob>, running: Option<JobHandle>) {
    let reporter = running.as_ref().map(JobHandle::reporter);
    let cancelled = move || reporter.as_ref().is_some_and(jobs::JobReporter::is_cancelled);
    let end = move |running: Option<JobHandle>, ok: bool, text: String| {
        if let Some(j) = running {
            if ok {
                j.done();
            } else if j.is_cancelled() {
                j.cancelled();
            } else {
                j.fail(job_reason(&text), false);
            }
        }
        Cx::post_action(HostAction::Answered { id, ok, text, person: person.clone() });
    };
    let tasks = pool.clone();
    let started = std::time::Instant::now();
    let submitted = pool.submit_internal(Class::Background, move || {
        if let Some(j) = &running {
            j.stage("reading the part's shape", None, None);
        }
        let checking = match check.prepare(&|| cancelled()) {
            Ok(checking) => Arc::new(checking),
            Err(e) => return end(running, false, format!("{{error: {}}}", fab_ai::out::quote(&e))),
        };
        let count = checking.len();
        let run = Arc::new(VerdictRun { results: Mutex::new(vec![None; count]), left: std::sync::atomic::AtomicUsize::new(count), running: Mutex::new(running) });
        let finish = {
            let (check, checking, run, cancelled) = (check.clone(), checking.clone(), run.clone(), cancelled.clone());
            move || {
                let results = std::mem::take(&mut *run.results.lock().unwrap());
                let running = run.running.lock().unwrap().take();
                if cancelled() {
                    return end(running, false, "{error: \"cancelled\"}".to_string());
                }
                let answer = check.answer(&checking, &results, started.elapsed().as_secs_f64() * 1e3);
                end(running, true, fab_ai::out::text(&answer));
            }
        };
        if count == 0 {
            return finish();
        }
        let finish = Arc::new(finish);
        for i in 0..count {
            let (checking, run, finish, cancelled) = (checking.clone(), run.clone(), finish.clone(), cancelled.clone());
            let task = tasks.submit_internal(Class::Background, move || {
                let verdict = if cancelled() { None } else { checking.check(i, &|| cancelled()) };
                run.results.lock().unwrap()[i] = verdict;
                let left = run.left.fetch_sub(1, std::sync::atomic::Ordering::AcqRel) - 1;
                if left == 0 {
                    finish();
                } else if let Some(j) = run.running.lock().unwrap().as_ref() {
                    j.stage(format!("{} of {count} pieces checked", count - left), None, Some((count - left) as f32 / count as f32));
                }
            });
            // A closed pool (the app ends) drops the rest; so is the call.
            if let Ok(task) = task {
                task.detach();
            }
        }
    });
    if let Ok(task) = submitted {
        task.detach();
    }
}

/// A read of the slice (`fab.weak_spots`, `fab.tubes`), off the model worker at low priority; a new
/// slice or a shape edit ends it, Cancel too, and the call's answer waits for it.
fn off_worker(pool: &TaskPool, id: u64, person: Option<Arc<crate::journal::PersonReply>>, running: Option<JobHandle>, find: impl FnOnce(&(dyn Fn() -> bool + Sync)) -> Result<fab_ai::out::S, String> + Send + 'static) {
    let key = crate::live_slice::latest_toolpaths_key();
    let submitted = pool.submit_internal(Class::Background, move || {
        let reporter = running.as_ref().map(JobHandle::reporter);
        let stop = || reporter.as_ref().is_some_and(jobs::JobReporter::is_cancelled) || crate::live_slice::latest_toolpaths_key() != key;
        let answer = find(&stop);
        if let Some(j) = running {
            match &answer {
                Ok(_) => j.done(),
                Err(_) if j.is_cancelled() => j.cancelled(),
                Err(e) => j.fail(job_reason(e), false),
            }
        }
        let (ok, text) = match answer {
            Ok(answer) => (true, fab_ai::out::text(&answer)),
            Err(e) => (false, format!("{{error: {}}}", fab_ai::out::quote(&e))),
        };
        Cx::post_action(HostAction::Answered { id, ok, text, person: person.clone() });
    });
    if let Ok(task) = submitted {
        task.detach();
    }
}

/// The plate store's writes a first start left on the disk's cache
/// ([`fab_ai::plates::Unflushed`]), flushed at low priority off the model worker. A flush that
/// does not finish leaves the fold undone, and the next start folds the plates in again.
fn flush_plates(pool: &TaskPool, unflushed: fab_ai::plates::Unflushed) {
    let flush = move || {
        if let Err(e) = unflushed.finish() {
            log!("fab: the plates of earlier versions are not flushed to the disk, so the next start folds them in again: {e}");
        }
    };
    if let Err(e) = pool.submit_named(Class::Background, "fab plates flush", flush).map(|task| task.detach()) {
        log!("fab: the plates of earlier versions are not flushed to the disk, so the next start folds them in again: {e}");
    }
}

/// `fab.compare`, once the review drew its views: the reference read against them (meshes and
/// the field parts' traced tiles), off the model worker at low priority, as a fit draws a few
/// hundred silhouettes; the answer comes as [`HostAction::Pictured`].
pub fn compare(pool: &TaskPool, id: u64, frames: review::Frames, job: Arc<fab_ai::compare::CompareJob>) {
    let read = move || Cx::post_action(HostAction::Pictured { id, result: fab_ai::compare::answer(&job, &captured_views(&frames), makepad_ai_hub::providers::provider::MAX_TOOL_IMAGE_SIDE) });
    if let Err(e) = pool.submit_named(Class::Background, "fab compare", read).map(|task| task.detach()) {
        Cx::post_action(HostAction::Pictured { id, result: Err(format!("the compare could not start: {e}")) });
    }
}

/// What a capture drew, as the reading tools take it: each view's camera and its field parts'
/// tiles (shared, not copied).
pub fn captured_views(frames: &review::Frames) -> Vec<fab_ai::compare::CapturedView<'_>> {
    use fab_ai::compare::{CapturedView, FieldTiles};
    frames.cameras.iter().zip(&frames.tiles).map(|((_, camera), fields)| CapturedView {
        camera: *camera,
        fields: fields.iter().map(|t| FieldTiles {
            to_printer: t.to_printer,
            quads: t.chunks.iter().flatten().flat_map(|c| c.segments().iter().map(|g| g.data())).collect(),
            stride: fab::fab_sdf_tiles::trace::TILE_SLOTS,
        }).collect(),
    }).collect()
}

/// What a running [`check_verdicts`]' tasks share.
struct VerdictRun {
    results: Mutex<Vec<Option<fab_loose::verdict::PieceVerdict>>>,
    left: std::sync::atomic::AtomicUsize,
    running: Mutex<Option<JobHandle>>,
}

/// A tool call's job, in words.
pub fn tool_title(tool: &str) -> String {
    match tool {
        "export" => "Exporting the plate".to_string(),
        "save" => "Saving the plate".to_string(),
        "render" => "Rendering the review sheets".to_string(),
        fab_ai::variants::TOOL => "Building the variants".to_string(),
        fab_ai::compare::TOOL => "Comparing with the picture".to_string(),
        "simulate" => "Simulating the mechanism".to_string(),
        "joints" => "Sizing the joints".to_string(),
        fab_ai::interference::TOOL => "Looking for parts that collide".to_string(),
        "check" | "check_mesh" => "Checking the plate".to_string(),
        "make_printable" => "Making it printable".to_string(),
        "overhangs" => "Finding the overhangs".to_string(),
        "overhang_view" => "Looking at an overhang".to_string(),
        "supports" => "Planning the supports".to_string(),
        "apply" | "script" | "exact" | "edges" | "weave" | "place" | "lay_flat" | "settings_volume" => "Rebuilding the plate".to_string(),
        "new" => "Starting a new plate".to_string(),
        "plates" => "Opening the plate".to_string(),
        tool => format!("Running fab.{tool}"),
    }
}

/// The call id a job answers, when it answers one.
fn job_call_id(job: &Job) -> Option<u64> {
    match job {
        Job::Amend { inner, .. } => job_call_id(inner),
        Job::SnapshotOpen { id, .. } => Some(*id),
        Job::ImportFile { id, .. } | Job::Calibration { id, .. } | Job::Call { id, .. } | Job::Open { id, .. } | Job::Demo { id, .. } | Job::Reload { id } | Job::DeletePlate { id, .. } | Job::AddScripts { id, .. } | Job::Place { id, .. } | Job::Param { id, .. } | Job::Link { id, .. } | Job::Source { id, .. } | Job::Edit { id, .. } | Job::FaceTransform { id, .. } | Job::Command { id, .. } | Job::SeamBevel { id, .. } | Job::DeleteParts { id, .. } | Job::TestPrints { id, .. } | Job::LayTest { id, .. } | Job::PaintEdit { id, .. } | Job::ClayPitchReady { id, .. } | Job::History { id, .. } | Job::ImportMesh { id, .. } | Job::MakePrintable { id, .. } | Job::ViewPick { id, .. } => Some(*id),
        _ => None,
    }
}

/// The answer a job owes whoever waits on it, for when it panics before it sends one
/// ([`HostState::crashed`]). A quit's answer needs none: its [`QuitReply`] answers as it drops.
#[derive(Clone, Copy, Debug)]
enum Owed {
    Nothing,
    /// A call's answer: the app service's caller waits for it however long it takes.
    Call(u64),
    Fit(u64),
    Sheets(u64),
    Round(u64),
    EdgeBevel(u64),
}

impl Owed {
    fn of(job: &Job) -> Self {
        match job {
            Job::Fit { id, .. } => Owed::Fit(*id),
            Job::EncodeSheets { id, .. } => Owed::Sheets(*id),
            Job::RoundPlan { id, .. } => Owed::Round(*id),
            Job::EdgeBevelPlan { id, .. } => Owed::EdgeBevel(*id),
            _ => job_call_id(job).map_or(Owed::Nothing, Owed::Call),
        }
    }
}

/// Runs a job on the model worker. One that panics answers its waiter with an error
/// ([`HostState::crashed`]) instead of leaving it waiting; the host goes on with the next job.
fn run_answering(state: &mut HostState, owed: Owed, run: impl FnOnce(&mut HostState)) {
    if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(state))) {
        let why = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "a panic".into());
        state.crashed(owed, &why);
    }
}

/// A job a failure can sensibly be retried for, to queue again: a file that could not be
/// read or written may be there now. A failed edit or build is not retried: the same
/// input fails the same way.
fn retry_copy(job: &Job) -> Option<Job> {
    match job {
        Job::Call { tool, args, .. } if tool == "export" || tool == "save" => Some(Job::Call { id: 0, tool: tool.clone(), args: args.clone() }),
        Job::Open { path, name, .. } => Some(Job::Open { id: 0, path: path.clone(), name: name.clone() }),
        Job::ImportFile { path, new_plate, .. } => Some(Job::ImportFile { id: 0, path: path.clone(), new_plate: *new_plate }),
        Job::AddScripts { paths, .. } => Some(Job::AddScripts { id: 0, paths: paths.clone() }),
        _ => None,
    }
}

/// Whether a failure is one that trying again can help: a file or the disk, not the model.
fn retryable_text(text: &str) -> bool {
    let t = reason(text).to_lowercase();
    ["no such file", "not found", "permission", "denied", "disk", "space", "busy", "temporarily", "i/o", "os error"].iter().any(|w| t.contains(w))
}

/// A failed reply's reason in words (its `error` field), else the reply itself.
pub fn reason(text: &str) -> String {
    makepad_script::syntax::parse_value(text)
        .ok()
        .and_then(|v| v.field("error").and_then(|f| f.value.string().map(str::to_string)))
        .unwrap_or_else(|| text.to_string())
}

/// A failed job's reason for the job strip and its list, the why first. A build failure reads
/// "the project would not build, nothing committed: broken.cad.splash:4:10: <why>"; the strip's
/// slot cut that inside the wrapper, so it showed no why at all. The job says
/// "<why> (broken.cad.splash:4:10)": the strip shows the why's start, the list all of it.
pub fn job_reason(text: &str) -> String {
    const BUILD: &str = "the project would not build, nothing committed: ";
    let full = reason(text);
    let Some(failure) = full.trim().strip_prefix(BUILD) else { return full };
    let why = fab::params::failure_reason(failure);
    match failure.split_once(": ") {
        Some((place, _)) if place.rsplitn(3, ':').nth(1).is_some_and(|line| !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit())) => format!("{why} ({place})"),
        _ => why,
    }
}

/// Runs on the model strand. Only the first Trash call commits the retirement:
/// a failed removed flag or successor must leave the current opening recording.
pub(crate) fn delete_saved_plate(session: &mut Session, id: &str, own_pid: u32,
    trash: &dyn Fn(&std::path::Path) -> Result<(), String>) -> Result<Option<Arc<Evaluated>>, String> {
    use crate::journal;
    use std::cell::Cell;
    use std::io::ErrorKind;

    const OPEN: &str = "This plate is open in another Fab window. Close it there first.";
    let store = session.store.as_ref().ok_or("this session keeps no plates")?;
    if !journal::reader::literal(id) { return Err("Invalid plate id.".into()) }
    let plate = store.dir(id);
    if !std::fs::symlink_metadata(&plate).is_ok_and(|m| m.is_dir()) { return Err(format!("no plate {id}")) }
    let others = journal::other_presence_holders(&plate, own_pid)
        .map_err(|_| "Fab couldn't check whether this plate is open in another window. It is kept.")?;
    if others != 0 { return Err(OPEN.into()) }

    // (busy only while another Delete of this plate holds it)
    let pause = journal::pause_plate(&plate).map_err(|_| "Fab couldn't prepare this plate's journal for the Trash. It is kept.")?;
    let lock = match journal::delete_lock(&plate) {
        Ok(lock) => Some(lock),
        Err(e) if e.kind() == ErrorKind::WouldBlock => { pause.resume(); return Err(OPEN.into()) }
        Err(e) => {
            log!("journal: {}: {:?}", plate.display(), e.kind());
            None
        }
    };
    let prepared = Cell::new(Some(pause.prepare().map_err(|e| e.to_string())?));
    let retired = Cell::new(None);
    #[cfg(windows)]
    let (lock, moving) = (Cell::new(lock), Cell::new(None));
    let moved = Cell::new(false);
    let result = session.delete_plate(id, &|path| {
        if path != plate { return trash(path) }
        if let Some(ready) = prepared.take() {
            retired.set(Some(ready.commit().map_err(|e| e.to_string())?));
            journal::release_presence(path);
            #[cfg(windows)]
            {
                drop(lock.take());
                moving.set(Some(journal::reader::MovingPlate::begin(path).map_err(|e| e.to_string())?));
            }
        }
        trash(path)?;
        moved.set(true);
        Ok(())
    });
    #[cfg(windows)]
    drop(moving.take());
    drop(lock);
    drop(prepared);
    if moved.get() {
        if let Err(e) = journal::finish_delete_notes(&plate, trash) {
            log!("journal: could not move fallback for {}: {:?}", plate.display(), e.kind());
        }
    }
    // Discovery can acquire a new gate for this directory only after cleanup.
    drop(retired);
    result
}

/// A document put on the bed: built, or the bed as it was when it does not build (or the build
/// was cancelled).
fn on_bed(session: &mut Session, what: &str, put: Result<Arc<Evaluated>, String>) -> fab_ai::Reply {
    match put {
        Ok(ev) => fab_ai::Reply { images: Vec::new(), ok: true, text: format!("{{opened: {}}}", fab_ai::out::quote(what)), update: session.compiled.clone().map(|c| (c, ev)), render: None },
        Err(e) => failed(e),
    }
}

fn failed(e: String) -> fab_ai::Reply {
    fab_ai::Reply { images: Vec::new(), ok: false, text: format!("{{error: {}}}", fab_ai::out::quote(&e)), update: None, render: None }
}

/// The plate list for the app: the records as they are, the demos, each with its picture.
/// The plates (none without a store: a driven or test instance keeps none) and every demo.
/// A plate whose file this Fab could not read when it was listed (one of an earlier format),
/// with no working copy to show instead: its row says why, and it has nothing to paint.
fn unread<'a>(store: Option<&fab_ai::plates::PlateStore>, p: &'a fab_ai::plates::Plate) -> Option<&'a PathBuf> {
    p.file.as_ref().filter(|_| p.saved.is_empty() && !store.is_some_and(|s| s.has_working_copy(&p.id)))
}

/// Why an unread plate's `file` does not read: what it meets in it. Read once for each version
/// of the file, not each time the list is sent (after every job): every read evaluates it again.
/// The read is no run: what it meets is the row's why and is reported nowhere else, not filed
/// as a run's script errors.
fn unread_reason(file: &PathBuf, reasons: &mut HashMap<PathBuf, (std::time::SystemTime, String)>, env: &ScriptEnv) -> String {
    let at = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    if let (Some(at), Some((seen, why))) = (at, reasons.get(file)) {
        if *seen == at {
            return why.clone();
        }
    }
    let why = match makepad_script::inspect_registry::unreported(|| fab_model::project::load(file, env)) {
        Ok(_) => format!("{} reads now: open it to take it in", file.display()),
        // the reason names the file where it met something (the line and column)
        Err(e) if e.contains(&file.display().to_string()) => e,
        Err(e) => format!("{}: {e}", file.display()),
    };
    if let Some(at) = at {
        reasons.insert(file.clone(), (at, why.clone()));
    }
    why
}

/// The files the plate list reads: its pictures, and the reasons unread files do not read.
#[derive(Default)]
struct ListReads {
    pictures: HashMap<PathBuf, (std::time::SystemTime, Arc<[u8]>)>,
    reasons: HashMap<PathBuf, (std::time::SystemTime, String)>,
}

fn read_picture(
    pictures: &mut HashMap<PathBuf, (std::time::SystemTime, Arc<[u8]>)>,
    path: PathBuf,
) -> Option<Arc<[u8]>> {
    let Ok(at) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
        pictures.remove(&path);
        return None;
    };
    if let Some((_, png)) = pictures.get(&path).filter(|(seen, _)| *seen == at) {
        return Some(png.clone());
    }
    let Some(png) = std::fs::read(&path).ok().filter(|png| !png.is_empty()).map(Arc::<[u8]>::from) else {
        pictures.remove(&path);
        return None;
    };
    pictures.insert(path, (at, png.clone()));
    Some(png)
}

fn plate_list(session: &Session, reads: &mut ListReads, painting: &std::collections::HashSet<String>) -> fab::api::PlateList {
    let ListReads { pictures, reasons } = reads;
    let store = session.store.as_ref();
    let today = makepad_civil_time::local_or_utc(makepad_civil_time::now_secs()).day_number();
    let title = |key: &str| crate::demo_part::demo(key).map_or_else(|| key.to_string(), |d| d.title.to_string());
    let plates = session.plates().into_iter().map(|p| {
        let unread = unread(store, &p);
        // what its folder keeps aside (a working copy that did not read back), and the files it
        // took in as they read though Fab did not write them so: its row says so, and why
        let kept = store.map_or_else(Vec::new, |s| s.kept_aside(&p.id));
        let outside = session.outside_edits.get(&p.id);
        let why: Vec<String> = kept.iter().map(|(folder, why)| format!("{why} (kept in {})", folder.display()))
            .chain(outside.into_iter().flatten().cloned())
            .chain(unread.map(|file| unread_reason(file, reasons, session.model.env())))
            .collect();
        fab::api::PlateCard {
        picture: store.and_then(|s| {
            let working = s.picture(&p.id);
            if painting.contains(&p.id) {
                return pictures.get(&working)
                    .or_else(|| p.file.as_ref().and_then(|f| pictures.get(&fab_model::project::thumbnail_path(f))))
                    .map(|(_, png)| png.clone());
            }
            let chosen = s.picture_of(&p);
            if chosen.as_ref() != Some(&working) {
                pictures.remove(&working);
            }
            if chosen.is_none() {
                if let Some(file) = &p.file {
                    pictures.remove(&fab_model::project::thumbnail_path(file));
                }
            }
            chosen.and_then(|path| read_picture(pictures, path))
        }),
        group: String::new(),
        note: match &p.origin {
            _ if !kept.is_empty() => "files kept aside".to_string(),
            _ if outside.is_some() => "changed outside Fab".to_string(),
            _ if unread.is_some() => "this Fab cannot read its file".to_string(),
            fab_ai::plates::Origin::Plate => String::new(),
            fab_ai::plates::Origin::Made => "made from a picture".to_string(),
            fab_ai::plates::Origin::Demo(key) => format!("copy of {}", title(key)),
        },
        why: why.join("\n"),
        when: fab_ai::plates::short_when(p.edited, today),
        id: p.id,
        demo: false,
        name: p.name,
        modified: p.modified,
        printer: p.printer,
        file: p.file,
        }
    }).collect();
    let demos = crate::demo_part::listed().iter().map(|d| fab::api::PlateCard {
        id: d.key.to_string(),
        demo: true,
        group: d.group.to_string(),
        name: d.title.to_string(),
        modified: false,
        printer: String::new(),
        when: String::new(),
        file: None,
        note: String::new(),
        why: String::new(),
        picture: store.and_then(|s| {
            let path = s.demo_picture(d.key);
            if painting.contains(&format!("demo:{}", d.key)) {
                pictures.get(&path).map(|(_, png)| png.clone())
            } else {
                read_picture(pictures, path)
            }
        }),
    }).collect();
    let (on_bed, on_demo) = match (&session.plate, session.demo_key()) {
        (Some(id), _) => (Some(id.clone()), false),
        (None, Some(key)) => (Some(key.to_string()), true),
        (None, None) => (None, false),
    };
    fab::api::PlateList { plates, demos, on_bed, on_demo }
}

struct HostState {
    app_data: PathBuf,
    documents: PathBuf,
    setup_failed: bool,
    journal: crate::journal::ModelJournal,
    spawner: makepad_widgets::makepad_platform::thread::ThreadSpawner,
    /// Numbers come from this shared counter; a reservation takes one early.
    steps: Arc<AtomicU64>,
    /// The newest entry logged by either history.
    logged: Arc<AtomicU64>,
    words: Arc<Mutex<WorkerWords>>,
    docs_newest: Arc<Mutex<HashMap<u64, u64>>>,
    replacing: Arc<AtomicUsize>,
    switched_now: Arc<AtomicU64>,
    session: Option<Session>,
    xr: bool,
    overlay: SurfaceOverlay,
    scenes: Scenes,
    /// The plate list as last sent ([`Session::plates_rev`]) and the files read for it.
    plates_seen: Option<u64>,
    list_reads: ListReads,
    /// The pictures being painted ([`crate::plate_paint`]), of a run of them; the plates and demos
    /// looked at for one this session (a plate's id, a demo's key after `demo:`).
    painting: std::collections::HashSet<String>,
    /// Seen keys whose picture changed on disk (e.g. viewport thumbnail) while a painter was in flight.
    paint_dirty: std::collections::HashSet<String>,
    painting_run: Option<crate::live_slice::Painting>,
    paint_seen: std::collections::HashSet<String>,
    /// Pictures whose build stopped at the memory budget beside others: each is painted again
    /// alone, once the others ended ([`crate::plate_paint::Painted::Again`]); `painting_alone`
    /// while one is.
    paint_again: std::collections::VecDeque<String>,
    painting_alone: bool,
    /// A quit is on its way ([`ModelHost::quit`]): no picture starts.
    quitting: Arc<AtomicBool>,
    seam_bevel_gen: Arc<AtomicU64>,
    /// [`ModelHost::saved`].
    saved: Arc<AtomicBool>,
    persist: bool,
    retry_after: std::time::Instant,
    /// Where graded parts' stress is solved, the build it last looked at and what it asked.
    pool: TaskPool,
    stress_seen: usize,
    /// The build whose field volumes and exact measures were last asked for.
    volumes_seen: std::sync::Weak<Evaluated>,
    volume_version: Version,
    /// The build the veined parts last looked at, and what each part's tubes were last asked for
    /// (a raise asked for something else stops).
    veins_seen: usize,
    veins_asked: Arc<Mutex<HashMap<(String, String), u64>>>,
    /// The grown parts' runs, the build they last looked at and the hub they share.
    grows: Arc<crate::grow_live::Runs>,
    grow_seen: usize,
    grow_next: u64,
    hub: crate::grow_live::SharedHub,
    /// The partial replays of the plate's transferred clay ([`HostState::ask_clay_tier3`]):
    /// counts each time what the plate asks for changes (a replay started under an earlier
    /// count stops), and the (part, field key) pairs the running ones were started for.
    clay_tier3_gen: Arc<AtomicU64>,
    clay_tier3_asked: Vec<(String, [u8; 32])>,
    /// Initial `Evaluator::auto_arrange` flag (false in Design mode, true in Print mode & tests).
    initial_auto_arrange: bool,
    /// The job [`HostState::init`] builds what an earlier run left on the bed under (no strip or
    /// card of its own): a plate opened from the list meanwhile cancels it ([`ModelHost::recovery`]).
    recovery: Option<JobHandle>,
}

/// Disjoint worker fields borrowed for one job under the session's author guard.
struct ProcessCtx<'a> {
    session: &'a mut Session,
    journal: &'a crate::journal::ModelJournal,
    running: &'a mut Option<JobHandle>,
    setup_failed: &'a mut bool,
    xr: &'a mut bool,
    overlay: &'a mut SurfaceOverlay,
    scenes: &'a mut Scenes,
    pool: &'a TaskPool,
    grows: &'a crate::grow_live::Runs,
    docs_newest: &'a Mutex<HashMap<u64, u64>>,
    clay_tier3_asked: &'a mut Vec<(String, [u8; 32])>,
    plates_seen: &'a mut Option<u64>,
    list_reads: &'a mut ListReads,
    painting: &'a std::collections::HashSet<String>,
    paint_dirty: &'a mut std::collections::HashSet<String>,
    quitting: &'a AtomicBool,
    seam_bevel_gen: &'a AtomicU64,
}

/// Metadata for auto-capping overflowing sketch bevel/chamfer commits (`PartAction::SketchRemake`).
#[derive(Clone, Debug)]
pub struct SketchBevelCap {
    pub instance: String,
    pub name: String,
    pub param_key: String,
    pub is_top: bool,
    pub make: fab::api::SketchMake,
    pub asked: f64,
    pub good: f64,
    pub decimals: u8,
}

/// Job facts captured before dispatch and additional results for the final reply.
struct JobCompletion {
    previous_name: String,
    previous_switch: u64,
    load: bool,
    can_retry: bool,
    is_param: bool,
    measurement_only: bool,
    source_problem: Option<fab_ai::SourceProblem>,
    capped: Option<(PValue, String)>,
    snapshot_answer: Option<(crate::snapshot_service::Reply, Result<String, String>)>,
}

impl HostState {
    fn init(&mut self) {
        let machine = crate::print::CheckSetup::fab_defaults().machine().expect("Fab defaults have a valid machine");
        let mut session = Session::new(machine, self.documents.clone(), crate::modelling_of(fab::view_prefs::load_modelling()));
        session.eval.set_auto_arrange(self.initial_auto_arrange);
        session.holds_bodies = true;
        session.model.set_steps(self.steps.clone(), self.logged.clone());
        // The scripts' standard env: a case script reads its board whether or not the
        // Electronics workspace has started (that host replaces the env with its own boards),
        // and a plate with electronics documents reads its own.
        session.model.set_env(crate::elec_host::shared_env());
        session.env_for = Some(Arc::new(crate::elec_host::doc_env));
        session.eval.memory_guard = Some(crate::live_slice::model_memory_guard());
        // a grown pattern shows as it grows: the plate is built with its latest state, and the
        // slice waits for the one that prints (`crate::pattern_live`)
        session.eval.patterns_wait = false;
        session.demos = fab_ai::Demos {
            list: crate::demo_part::listed().iter().map(|d| (d.key.to_string(), d.title.to_string())).collect(),
            build: |key| crate::demo_part::demo(key).and_then(|d| d.model().ok()),
        };
        let persist = self.persist;
        if persist {
            let store = fab_ai::plates::PlateStore::under(&self.app_data, &self.documents);
            crate::journal::recover_loss_notes(store.clone(), self.spawner.clone(), &self.pool);
            session.store = Some(store);
            self.journal.install(&mut session, Some(self.spawner.clone()));
        }
        // What the last run had on the bed (a crash, a quit, a live-patch relaunch) comes back
        // as it was left; else the empty model. The plate list goes first, read from the disk:
        // that plate's build can take long (a big field), and the list shows meanwhile; a plate
        // opened from it stops the build ([`ModelHost::recovery`]) and goes on the bed next.
        let (left, unflushed) = if persist { session.left_on_bed() } else { (None, None) };
        Cx::post_action(HostAction::Plates(Mutex::new(Some(plate_list(&session, &mut self.list_reads, &self.painting)))));
        // What a first start's fold of earlier versions' plates wrote reads back from the disk's
        // cache; its flush to the disk runs off this worker, so neither the list nor the plate
        // opened from it waits on a slow disk.
        if let Some(unflushed) = unflushed {
            flush_plates(&self.pool, unflushed);
        }
        let recovery = self.recovery.take();
        let previous_switch = session.switched;
        let reopened = {
            let _job = jobs::enter(recovery.as_ref().map(|j| j.reporter()));
            left.and_then(|left| session.reopen(left))
        };
        let gave_way = recovery.as_ref().is_some_and(|j| j.is_cancelled());
        if let Some(job) = recovery {
            if gave_way { job.cancelled() } else { job.done() }
        }
        let recovered = match reopened {
            Some(Ok(ev)) => {
                fab::diag!("fab: opened '{}' ({} solids) as it was left", session.model.name, session.compiled.as_ref().map_or(0, |c| c.instances.iter().map(|i| i.script.program.solids.len()).sum::<usize>()));
                Ok(ev)
            }
            Some(Err(_)) if gave_way => {
                log!("fab: the plate left on the bed gave way to the one opened");
                session.rebuild()
            }
            Some(Err(e)) => {
                log!("fab: {e}");
                session.rebuild()
            }
            None => session.rebuild(),
        };
        // The plate list again before the first plate, the one on the bed marked: the app knows
        // whether anything came back.
        self.plates_seen = Some(session.plates_rev);
        Cx::post_action(HostAction::Plates(Mutex::new(Some(plate_list(&session, &mut self.list_reads, &self.painting)))));
        // The empty model: the bed alone, so the view has something from the start.
        if let Ok(ev) = recovered {
            let scene = self.scenes.of(&session, &ev, self.overlay);
            let done = Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(&mut session, ev, scene)), measures: None, status: status_after_job(previous_switch, &mut session), model_changed: true, check_slice: None, source_files: Some(Arc::new(session.source_files())), source_problem: None, capped: None, hover_surface: None };
            Cx::post_action(HostAction::Done(Box::new(done)));
        }
        self.session = Some(session);
        self.ask_volumes();
        // The list's missing pictures from the start, the demos' too.
        self.paint_next();
    }

    /// Send the app the plate list when it changed.
    fn post_plates(&mut self) {
        let Some(session) = self.session.as_ref() else { return };
        send_plates(session, &mut self.plates_seen, &mut self.list_reads, &self.painting);
    }

    /// Paint the next pictures the list lacks, several at once: the plates first, then the
    /// demos; what is on the bed takes the view's own. Each is shown as it ends, and the next
    /// starts then: a slow one (a plate of many printed-in-place joints builds for tens of
    /// seconds) holds back none of the others. They hold at most half the pool's workers: each
    /// build fans its own big passes out besides, and the rest of the app's work finds workers
    /// free beside them. On four cores that is one: the CPU budget runs one background job there
    /// anyway, so a slow picture then holds back the next. A painted picture is looked at again once a session (its content may
    /// have changed since). O(plates + demos) per picture started.
    fn paint_next(&mut self) {
        if self.quitting.load(Ordering::Acquire) {
            return;
        }
        // The run goes on while any is painted: its end, here when none is, is a heavy job's.
        let run = self.painting_run.take();
        let at_once = (self.pool.worker_count() / 2).max(1);
        while !self.painting_alone && self.painting.len() < at_once {
            // one that stopped at the memory budget beside others goes alone, once they ended
            let again = match self.paint_again.front() {
                Some(_) if !self.painting.is_empty() => break,
                Some(_) => self.paint_again.pop_front(),
                None => None,
            };
            if let Some(key) = &again {
                self.paint_seen.remove(key);
            }
            let Some(mut order) = self.next_picture(again.as_deref()) else {
                if again.is_some() {
                    continue;
                }
                break;
            };
            let seen = order.seen();
            order.alone = again.is_some();
            if !crate::plate_paint::start(&self.pool, order) {
                break;
            }
            self.painting.insert(seen);
            self.painting_alone = again.is_some();
        }
        if !self.painting.is_empty() {
            self.painting_run = Some(run.unwrap_or_else(crate::live_slice::Painting::begin));
        }
    }

    /// The next picture the list lacks (only `only`, a key among those looked at, when given),
    /// marked as looked at; none when every row has one.
    fn next_picture(&mut self, only: Option<&str>) -> Option<crate::plate_paint::Order> {
        let session = self.session.as_ref()?;
        let store = session.store.clone()?;
        let painted = |picture: &std::path::Path| fab_ai::plates::painted_content(picture).is_file();
        let seen = &mut self.paint_seen;
        let wanted_key = |key: &str| only.is_none_or(|only| only == key);
        // An unread plate's file builds nothing: its row says why.
        let plate = session.plates().into_iter().filter(|p| session.plate.as_ref() != Some(&p.id) && wanted_key(&p.id) && unread(Some(&store), p).is_none()).find_map(|p| {
            let picture = store.picture(&p.id);
            let wanted = store.picture_of(&p).is_none() || painted(&picture);
            (wanted && seen.insert(p.id.clone())).then(|| crate::plate_paint::Order { key: p.id.clone(), out: picture, subject: crate::plate_paint::Subject::Plate { store: store.clone(), id: p.id, file: p.file }, machine: session.eval.machine.clone(), modelling: session.eval.modelling(), alone: false })
        });
        plate.or_else(|| {
            crate::demo_part::listed().iter().filter(|d| session.demo_key() != Some(d.key)).find_map(|d| {
                let key = format!("demo:{}", d.key);
                if !wanted_key(&key) {
                    return None;
                }
                let picture = store.demo_picture(d.key);
                let wanted = !fab_ai::plates::has_picture(&picture) || painted(&picture);
                (wanted && seen.insert(key)).then(|| crate::plate_paint::Order { key: d.key.to_string(), out: picture, subject: crate::plate_paint::Subject::Demo(d), machine: session.eval.machine.clone(), modelling: session.eval.modelling(), alone: false })
            })
        })
    }

    /// A job panicked (the panic itself is in the log): whoever waits on it gets an error now,
    /// and the worker no longer says it is busy with it. Its job card ended failed as the panic
    /// dropped its handle. The plate stays as the job left it, and the next job runs on it.
    fn crashed(&mut self, owed: Owed, why: &str) {
        let what = format!("the model worker crashed on this job: {why}");
        log!("fab: {what}");
        self.words.lock().unwrap_or_else(|e| e.into_inner()).set(None, None);
        let text = format!("{{error: {}}}", fab_ai::out::quote(&what));
        Cx::post_action(match owed {
            Owed::Nothing => return,
            Owed::Call(id) => {
                let person = self.journal.person();
                // A failed Done, so the window's waiters on the call end as on any failed job;
                // its status is the plate's now. A status that cannot be read either still
                // answers the call, without one.
                let shown = self.session.as_mut().and_then(|s| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| status(s))).ok());
                match shown {
                    Some(status) => HostAction::Done(Box::new(Done { print_setup_seq: None, print_setup_failure: None, person, images: Vec::new(), id, ok: false, text, review: Mutex::new(None), update: None, measures: None, status, model_changed: false, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })),
                    None => HostAction::Answered { id, ok: false, text, person },
                }
            }
            Owed::Fit(id) => HostAction::Fit { id, result: Err(what) },
            Owed::Sheets(id) => HostAction::Sheets { id, result: Err(what), made: None },
            Owed::Round(id) => HostAction::RoundPlan { id, plan: Box::new(Err(what)) },
            Owed::EdgeBevel(id) => HostAction::EdgeBevelPlan { id, plan: Box::new(Err(what)) },
        });
    }

    fn run(&mut self, queued: Queued, ticket: Ticket) {
        if let Job::SnapshotGet(reply) = queued.0 {
            reply.get(self.session.as_ref(), &self.pool);
            return;
        }
        if let Job::ColourMode(mode, linked) = queued.0 {
            let Some(session) = &mut self.session else { return };
            let started = std::time::Instant::now();
            if let Some(ev) = session.set_colour_view(mode, linked) {
                let scene = self.scenes.of(session, &ev, self.overlay);
                if self.xr {
                    post_xr_plate(&ev, 0);
                }
                fab::diag!("fab colours: {} for {} parts in {:.2} ms on model worker", mode.label(), ev.part_colors.len(), started.elapsed().as_secs_f64() * 1000.0);
                Cx::post_action(HostAction::Colours(Box::new((ev, scene))));
            }
            return;
        }
        if let Job::SubobjectSplit { gen, object, feature } = queued.0 {
            if ticket.is_stale() {
                return;
            }
            let Some(session) = self.session.as_mut() else { return };
            let head = session.model.head();
            let sub_name = format!("{object}~sub");
            let cancelled = || ticket.is_stale();
            let split = session.subobject_split(&object, &feature, Some(&cancelled)).and_then(|split| {
                if ticket.is_stale() {
                    return None;
                }
                let ev = session.last.as_ref()?;
                let scene = self.scenes.subobject_preview(session, ev, &split, &sub_name);
                Some((Arc::new(split), scene))
            });
            if ticket.is_stale() {
                return;
            }
            Cx::post_action(HostAction::SubobjectSplit(Box::new(SubobjectSplitDone {
                gen,
                head,
                object,
                feature,
                sub_name,
                split,
            })));
            return;
        }
        if let Job::Fit { id, a, b, turn } = queued.0 {
            let result = self.session.as_mut().ok_or_else(|| "No plate is ready to measure".to_string())
                .and_then(|session| measure_fit(session, a, b, turn)).map(Arc::new);
            Cx::post_action(HostAction::Fit { id, result });
            return;
        }
        if let Job::SaveView { plate, view } = queued.0 {
            if let Some(store) = self.session.as_ref().and_then(|s| s.store.as_ref()) {
                write_view(store, &plate, &view);
            }
            return;
        }
        if let Job::Quit { reply, asked } = queued.0 {
            // Saved now even when an earlier save failed and its retry waits: this is the last one.
            let persist = self.persist;
            let saved = match self.session.as_mut() {
                Some(session) if persist && session.needs_autosave() => session.autosave(),
                _ => Ok(()),
            };
            match &saved {
                Ok(()) => fab::diag!("fab: quitting {:.0} ms after it was asked, the plate's last edits saved", asked.elapsed().as_secs_f64() * 1e3),
                Err(e) => log!("fab: the plate's working copy could not be saved before quitting ({e}); the copy on disk stays as it was"),
            }
            if let Some(j) = queued.1 {
                j.done();
            }
            reply.answered.store(true, Ordering::Release);
            return;
        }
        if let Job::Painted(painted) = queued.0 {
            let seen = match &painted {
                crate::plate_paint::Painted::Done { seen, .. } | crate::plate_paint::Painted::Again(seen) => seen.clone(),
            };
            self.painting.remove(&seen);
            if self.painting.is_empty() {
                self.painting_alone = false;
            }
            let dirty = self.paint_dirty.remove(&seen);
            match painted {
                crate::plate_paint::Painted::Done { written, .. } if written || dirty => {
                    if let Some(session) = self.session.as_mut() {
                        session.plates_rev += 1;
                    }
                }
                crate::plate_paint::Painted::Done { .. } => {}
                crate::plate_paint::Painted::Again(key) => {
                    if dirty {
                        if let Some(session) = self.session.as_mut() {
                            session.plates_rev += 1;
                        }
                    }
                    self.paint_again.push_back(key);
                }
            }
            self.post_plates();
            self.paint_next();
            return;
        }
        let listed = self.plates_seen;
        let commit = matches!(queued.0, Job::Param { .. } | Job::Link { .. });
        self.words.lock().unwrap().set(Some(job_words(&queued.0)), queued.1.as_ref().map(|j| j.id()));
        self.process(queued, ticket);
        self.words.lock().unwrap().set(Some("the stress and growth studies".to_string()), None);
        self.ask_stress();
        self.ask_grow(commit);
        self.ask_veins();
        self.ask_clay_tier3();
        self.ask_volumes();
        // Working-copy I/O belongs to the owner job, never a sleeping worker.
        if self.persist && std::time::Instant::now() >= self.retry_after {
            self.words.lock().unwrap().set(Some("the plate's working copy".to_string()), None);
            if let Some(session) = self.session.as_mut().filter(|s| s.needs_autosave()) {
                let rev_before = session.plates_rev;
                match session.autosave() {
                    Ok(()) => {
                        if session.plates_rev != rev_before {
                            if let Some(id) = session.plate.as_ref().filter(|id| self.painting.contains(*id)) {
                                self.paint_dirty.insert(id.clone());
                            }
                        }
                    }
                    Err(e) => {
                        log!("fab: autosave failed: {e}");
                        self.retry_after = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    }
                }
            }
        }
        self.note_saved();
        self.post_plates();
        if self.plates_seen != listed {
            self.paint_next();
        }
        self.words.lock().unwrap().set(None, None);
    }

    /// Whether the plate's working copy holds every edit taken, for a quit to read
    /// ([`ModelHost::quit`]). Cost: O(1) (a few pointer compares).
    fn note_saved(&self) {
        self.saved.store(self.session.as_ref().is_none_or(|s| !s.needs_autosave()), Ordering::Release);
    }

    /// Read the latest build's pending properties on the pool's background class. History and
    /// the UI can both hold an old build alive, so its ticket decides whether to keep reading.
    fn ask_volumes(&mut self) {
        let Self { session, pool, volumes_seen, volume_version, .. } = self;
        let Some(ev) = session.as_ref().and_then(|s| s.last.as_ref()) else {
            volume_version.bump();
            *volumes_seen = Default::default();
            return;
        };
        // held weakly, so no later build takes its address
        if std::ptr::eq(volumes_seen.as_ptr(), Arc::as_ptr(ev)) {
            return;
        }
        *volumes_seen = Arc::downgrade(ev);
        let ticket = volume_version.next();
        let exact: Vec<_> = ev.objects.iter().enumerate().filter_map(|(i, object)| {
            let m = object.exact.as_ref().filter(|m| m.known().is_none())?;
            Some((i, object.name.clone(), m.clone()))
        }).collect();
        let fields: Vec<_> = ev.fields.iter().flatten().filter_map(|f| f.volume.as_ref())
            .filter(|v| v.known().is_none()).cloned().collect();
        if exact.is_empty() && fields.is_empty() {
            return;
        }
        let ev = volumes_seen.clone();
        let work = ticket.clone();
        let read = move || {
            let stale = || work.is_stale() || ev.strong_count() == 0;
            for (i, name, measure) in exact {
                if stale() { return }
                if let Err(why) = measure.read() {
                    log!("fab: {name}: no exact measure: {why}");
                }
                // A replacement may share this read (a different display chord, or undo).
                // Send only a wakeup. The UI takes any value from its own current body.
                Cx::post_action(HostAction::ExactMeasured(i));
            }
            for v in fields {
                if stale() { return }
                v.read();
            }
        };
        if let Err(e) = pool.submit_at(Class::Background, "fab part measures", ticket, read).map(|task| task.detach()) {
            *volumes_seen = Default::default();
            log!("fab: the background measures could not start: {e}");
        }
    }

    /// The graded parts of the latest build (`adapt: @stress`): a placed field part whose script
    /// asks is solved off this strand when what the answer depends on changed, its first
    /// placement standing for all of them; the answer comes back as [`Job::Solved`], and until
    /// then the part keeps grading by its last. With its study no longer posed, it has none.
    fn ask_stress(&mut self) {
        let Self { session, pool, stress_seen, .. } = self;
        let Some(session) = session.as_mut() else { return };
        let (Some(c), Some(ev)) = (session.compiled.clone(), session.last.clone()) else { return };
        if Arc::as_ptr(&c) as usize == *stress_seen {
            return;
        }
        *stress_seen = Arc::as_ptr(&c) as usize;
        let mut placed = std::collections::HashSet::new();
        for (i, part) in ev.plate.parts.iter().enumerate() {
            let Some((inst, obj)) = c.object(&part.object) else { continue };
            let script = inst.script.clone();
            if script.program.stress_requests.is_empty() || !placed.insert(script.file.clone()) {
                continue;
            }
            let (Some(field), Some(to_plate)) = (ev.fields.get(i).and_then(|f| f.clone()), ev.model_to_plate.get(i)) else { continue };
            let posed = script.study.get(&obj.name).filter(|s| s.posed()).zip(crate::study_edit::Frame::new(to_plate));
            let Some((study, frame)) = posed else {
                for r in &script.program.stress_requests {
                    if session.model.ask_solved(&script.file, &r.part, None) {
                        let stress = Solved { file: script.file.clone(), part: r.part.clone(), study: STRESS_STUDY, doing: format!("Grading {} by its stress", r.part), asked: None, grid: None };
                        Cx::post_action(HostAction::Solved(Mutex::new(Some(Box::new(stress)))));
                    }
                }
                continue;
            };
            let loads: Vec<_> = crate::study_edit::loads(study, &frame).into_iter().map(|(l, _)| l).collect();
            // What an answer depends on: the object with its graded parts solid (not their
            // grids, nor a comment), the study, and the part's turn on the plate (not a move).
            use makepad_model_script::lang::csg_sdf::part_id;
            let solid = script.program.stress_requests.iter().fold(field.shape.root.clone(), |root, r| fab_optimise::grade::with_source(&root, part_id(&r.part), &r.source));
            let shape = makepad_model_script::lang::csg_sdf::SdfShape { root: solid.clone(), ..(*field.shape).clone() };
            let turn: [[u64; 3]; 3] = field.to_printer.map(|row| [row[0].to_bits(), row[1].to_bits(), row[2].to_bits()]);
            let posed: Vec<String> = study.loads.iter().map(|l| format!("{:?}|{:?}|{}", l.kind, l.at, l.rigid)).collect();
            for r in &script.program.stress_requests {
                if fab_optimise::grade::part_places(&solid, part_id(&r.part)).is_err() {
                    continue;
                }
                let asked = format!("{:?}|{turn:?}|{posed:?}|{}|{:?}|{:?}|{}", shape.key(), r.part, r.lo, r.hi, r.spacing).bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
                if !session.model.ask_solved(&script.file, &r.part, Some(asked)) {
                    continue;
                }
                let (request, root, to_printer, loads, file) = (r.clone(), solid.clone(), field.to_printer, loads.clone(), script.file.clone());
                let solve = move || {
                    let grid = match fab_optimise::grade::stress_grid(&root, to_printer, &request, &loads, fab_force::study::FIRST_CELLS) {
                        Ok(g) => {
                            log!("fab: {} graded by its stress (reference {:.2} MPa at {:.2} mm cells)", request.part, g.reference, g.h);
                            Some(Arc::new(g.grid))
                        }
                        Err(e) => {
                            log!("fab: {} could not be graded by its stress: {e}", request.part);
                            None
                        }
                    };
                    let stress = Solved { file, doing: format!("Grading {} by its stress", request.part), part: request.part, study: STRESS_STUDY, asked: Some(asked), grid };
                    Cx::post_action(HostAction::Solved(Mutex::new(Some(Box::new(stress)))));
                };
                match pool.submit_named(Class::Background, "fab grade by stress", solve) {
                    Ok(h) => h.detach(),
                    Err(e) => log!("fab: grading by stress could not start: {e:?}"),
                }
            }
        }
    }

    /// The clay of the latest build that was transferred across an edit of its body
    /// (`Evaluated::pending_clay_tier3`): each such part's strokes are replayed on the new body
    /// off this strand, in the bricks the edit reached, and the refined island comes back as
    /// [`Job::ClayTier3Ready`]. The transfer is on the plate already (its `Done` went first);
    /// the slicer, the views, the mechanics and an export then all take the replay from the
    /// model, whether a view has the part's clay live or not.
    ///
    /// Asked once for a (part, field) pair. When what the plate asks for changes any other
    /// way than by a replay being taken, the replays still running stop at their next stroke
    /// and the ones still wanted start again. With nothing pending and nothing running this is
    /// one comparison of two empty lists.
    fn ask_clay_tier3(&mut self) {
        use fab::fab_sdf_engine::makepad_csg_sdf::clay::BAND_HALF_CELLS;
        use fab::fab_sdf_engine::makepad_csg_sdf::clay_regen::{execute_tier3_partial_replay, LocalBaseField};
        use fab::fab_sdf_engine::makepad_csg_sdf::SdfNode;
        let Self { session, pool, clay_tier3_gen, clay_tier3_asked, .. } = self;
        let Some(ev) = session.as_ref().and_then(|s| s.last.clone()) else { return };
        let wanted: Vec<(String, [u8; 32])> = ev.pending_clay_tier3.iter().map(|p| (p.part_object.clone(), p.tier2_shape_key)).collect();
        if wanted == *clay_tier3_asked {
            return;
        }
        let gen = clay_tier3_gen.fetch_add(1, Ordering::AcqRel) + 1;
        *clay_tier3_asked = wanted;
        for job in &ev.pending_clay_tier3 {
            // The transferred island: the clay of the part's field, as the plate holds it.
            let island = ev.plate.placed_parts().position(|p| p.object == job.part_object).and_then(|i| ev.placed_field(i)).filter(|f| f.key == job.tier2_shape_key).and_then(|f| match f.shape.sculpt_root() {
                SdfNode::Clay { island, .. } => Some(island.clone()),
                _ => None,
            });
            let Some(island) = island else { continue };
            let (job, gens) = (job.clone(), clay_tier3_gen.clone());
            let replay = move || {
                let started = std::time::Instant::now();
                let cancelled = || gens.load(Ordering::Acquire) != gen;
                // The body round the replayed bricks: a brick, the band and two cells past them.
                let h = f64::from(island.pitch);
                let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
                for b in &job.plan.replay_bricks {
                    for k in 0..3 {
                        lo[k] = lo[k].min(f64::from(b[k] * 8) * h);
                        hi[k] = hi[k].max(f64::from(b[k] * 8 + 8) * h);
                    }
                }
                let margin = (10.0 + f64::from(BAND_HALF_CELLS)) * h;
                let local = LocalBaseField::build(&job.mesh, &island.to_canonical, (lo.map(|v| v - margin), hi.map(|v| v + margin)));
                let Some((refined, sdf, color)) = execute_tier3_partial_replay(&island, &local, &job.strokes, &job.plan, &cancelled) else { return };
                log!("fab: the clay of {} replayed on its new body in {:.1} ms ({} bricks, {} strokes; {} changed, {} recoloured)", job.part_object, started.elapsed().as_secs_f64() * 1e3, job.plan.replay_bricks.len(), job.plan.stroke_indices.len(), sdf.len(), color.len());
                Cx::post_action(HostAction::ClayTier3Ready(ClayTier3 { part_object: job.part_object, tier2_shape_key: job.tier2_shape_key, refined: Arc::new(refined) }));
            };
            match pool.submit_named(Class::Visible, "fab clay replay", replay) {
                Ok(h) => h.detach(),
                Err(e) => log!("fab: a clay replay could not start: {e:?}"),
            }
        }
    }

    /// The veined parts of the latest build (`m.veins`): a placed field part whose script asks has
    /// its mould grown and its tubes raised off this strand when what they depend on changed (its
    /// source, its mould, the printer's up where it stands, the overhang angle), its first
    /// placement standing for all of them; the answer comes back as [`Job::Solved`], and until
    /// then the part keeps its last tubes. A raise whose part has since asked for something else
    /// stops.
    fn ask_veins(&mut self) {
        let Self { session, pool, veins_seen, veins_asked, .. } = self;
        let Some(session) = session.as_mut() else { return };
        let (Some(c), Some(ev)) = (session.compiled.clone(), session.last.clone()) else { return };
        if Arc::as_ptr(&c) as usize == *veins_seen {
            return;
        }
        *veins_seen = Arc::as_ptr(&c) as usize;
        let mut placed = std::collections::HashSet::new();
        for (i, part) in ev.plate.parts.iter().enumerate() {
            let Some((inst, _)) = c.object(&part.object) else { continue };
            let script = inst.script.clone();
            if script.program.veins_requests.is_empty() || !placed.insert(script.file.clone()) {
                continue;
            }
            let Some(field) = ev.fields.get(i).and_then(|f| f.clone()) else { continue };
            for (request, up, lowest) in veins_asks(&script.program.veins_requests, &field, &ev.plate.settings) {
                let asked = fab_model::veins::asked(&request, up, lowest);
                if !session.model.ask_solved(&script.file, &request.part, Some(asked)) {
                    continue;
                }
                let key = (script.file.clone(), request.part.clone());
                veins_asked.lock().unwrap().insert(key.clone(), asked);
                let latest = veins_asked.clone();
                let raise = move || {
                    let stop = || latest.lock().unwrap().get(&key) != Some(&asked);
                    let grid = match fab_model::veins::answer(&request, up, lowest, &stop) {
                        Ok(g) => g,
                        Err(e) => {
                            log!("fab: {}'s veins could not rise: {e}", request.part);
                            None
                        }
                    };
                    if stop() {
                        return;
                    }
                    let solved = Solved { file: key.0, doing: format!("Raising {}'s veins", request.part), part: request.part, study: VEINS_STUDY, asked: Some(asked), grid };
                    Cx::post_action(HostAction::Solved(Mutex::new(Some(Box::new(solved)))));
                };
                match pool.submit_named(Class::Background, "fab raise veins", raise) {
                    Ok(h) => h.detach(),
                    Err(e) => log!("fab: raising veins could not start: {e:?}"),
                }
            }
        }
    }

    /// The grown parts of the latest build (`m.grow`): a placed field part whose script asks and
    /// whose study holds and loads it has a run ([`crate::grow_live`]), its first placement standing
    /// for all of them. The run's shapes come back as [`Job::Grown`]; a change to its loads or mass
    /// goes to the run, a change to what it grows in starts another (the part keeps its last shape
    /// meanwhile). A part with no such study has no run and no shape.
    /// `commit`: the job just done set a parameter, the build a release waits for.
    fn ask_grow(&mut self, commit: bool) {
        use makepad_model_script::lang::csg_sdf::part_id;
        let Self { session, grows, grow_seen, grow_next, hub, overlay, scenes, .. } = self;
        // A release asks the runs again when its commit's build is in (the value let go, or the one
        // kept when the commit is refused). Taken by an earlier job, the ask used a build from before
        // the commit, the value the drag began at, and sent the part back there before the commit's
        // build sent it on again.
        let look_again = commit && grows.take_look_again();
        let mut runs = grows.runs.lock().unwrap();
        let grows = &mut *runs;
        let Some(session) = session.as_mut() else { return };
        let (Some(c), Some(ev)) = (session.compiled.clone(), session.last.clone()) else { return };
        if Arc::as_ptr(&c) as usize == *grow_seen && !look_again {
            return;
        }
        *grow_seen = Arc::as_ptr(&c) as usize;
        let mut asked = std::collections::HashSet::new();
        // parts this pass has told what they lack: their line stays
        let mut told = std::collections::HashSet::new();
        let mut placed = std::collections::HashSet::new();
        for (i, part) in ev.plate.parts.iter().enumerate() {
            let Some((inst, obj)) = c.object(&part.object) else { continue };
            let script = inst.script.clone();
            if script.program.grow_requests.is_empty() || !placed.insert(script.file.clone()) {
                continue;
            }
            let Some(field) = ev.fields.get(i).and_then(|f| f.clone()) else { continue };
            let Some(study) = script.study.get(&obj.name).filter(|s| s.posed()) else {
                for r in &script.program.grow_requests {
                    let missing = crate::grow_live::study_missing(script.study.get(&obj.name).map(|s| &**s));
                    told.insert((script.file.clone(), r.part.clone()));
                    Cx::post_action(HostAction::GrowLine(fab::params::GrowLine { object: part.object.clone(), part: r.part.clone(), text: format!("{}: {missing}", r.part) }));
                }
                continue;
            };
            let Some(to_plate) = ev.model_to_plate.get(i) else { continue };
            // What it grows in: the object with its grown parts solid (not their shapes).
            let solid = script.program.grow_requests.iter().fold(field.shape.root.clone(), |root, r| fab_optimise::grade::with_source(&root, part_id(&r.part), &r.source));
            let shape = makepad_model_script::lang::csg_sdf::SdfShape { root: solid, ..(*field.shape).clone() };
            for r in &script.program.grow_requests {
                let Some(loads) = crate::grow_live::loads_of(&field, to_plate, &r.part, study) else {
                    Cx::post_action(HostAction::GrowLine(fab::params::GrowLine { object: part.object.clone(), part: r.part.clone(), text: format!("{} cannot grow: it has no one frame", r.part) }));
                    continue;
                };
                let key = (script.file.clone(), r.part.clone());
                asked.insert(key.clone());
                let space = format!("{:?}|{:?}|{:?}|{}", shape.key(), r.lo, r.hi, r.member).bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
                match grows.get_mut(&key).filter(|run| run.space == space && !run.ended()) {
                    Some(run) => run.ask(loads, r.mass),
                    None => {
                        *grow_next += 1;
                        grows.insert(key, crate::grow_live::Run::start(*grow_next, hub.clone(), script.file.clone(), part.object.clone(), r.clone(), field.shape.root.clone(), space, loads, session.model.stored(&script.file, &r.part)));
                    }
                }
            }
        }
        let gone: Vec<_> = grows.keys().filter(|k| !asked.contains(*k)).cloned().collect();
        for key in gone {
            if let Some(run) = grows.remove(&key).filter(|_| !told.contains(&key)) {
                Cx::post_action(HostAction::GrowLine(fab::params::GrowLine { object: run.object.clone(), part: key.1.clone(), text: String::new() }));
            }
            show_grown(session, scenes, *overlay, &key.0, &key.1, None, true, false);
        }
    }

/// Commit a parameter edit while preserving painted brush strokes and smooth flood seeds on
/// single-solid non-sketch parts (e.g. Box/Cylinder resized via Parameters or 3D handles): when
/// the solid's model-frame bounding box changes, remap its strokes & `Flood{seed: ...}` seeds
/// linearly from the old box to the new box in the same atomic undoable transaction.
fn commit_param_preserving_paint(
    session: &mut fab_ai::Session,
    key: &str,
    value: &fab_model::params::PValue,
    step: Option<&str>,
) -> fab_ai::Reply {
    let target_inst = key.split('/').next().unwrap_or("");
    let remap_info = (|| {
        let c = session.compiled.as_ref()?;
        let ev = session.last.as_ref()?;
        let inst = c.instance(target_inst)?;
        let src = inst.script.source();
        if fab_model::sketch::Sketch::is_sketch(src) || inst.script.objects.len() != 1 {
            return None;
        }
        let stroke_files: Vec<String> = fab_model::program::strokes_files(src)
            .into_iter()
            .filter(|f| session.model.state().strokes.get(f).is_some_and(|s| !s.is_empty()))
            .collect();
        let has_flood = src.contains("Flood{seed: [");
        if stroke_files.is_empty() && !has_flood {
            return None;
        }
        let obj_name = format!("{}/{}", inst.name, inst.script.objects[0].name);
        let (old_min, old_max) = ev.objects.iter().find(|o| o.name == obj_name)?.bounds?;
        Some((inst.name.clone(), inst.script.file.clone(), obj_name, old_min, old_max, stroke_files, has_flood))
    })();

    let Some((inst_name, file, obj_name, old_min, old_max, stroke_files, has_flood)) = remap_info else {
        return session.set_param_at_step(key, value, step);
    };

    let change = match session.param_edit(key, value) {
        Ok(ch) => ch,
        Err(_) => return session.set_param_at_step(key, value, step),
    };
    let Ok((pv_c, pv_ev, _)) = session.preview_param(key, value, None) else {
        return session.set_param_at_step(key, value, step);
    };
    let Some((new_min, new_max)) = pv_ev.objects.iter().find(|o| o.name == obj_name).and_then(|o| o.bounds) else {
        return session.set_param_at_step(key, value, step);
    };
    let moved = (0..3).any(|k| (old_min[k] - new_min[k]).abs() > 1e-3 || (old_max[k] - new_max[k]).abs() > 1e-3);
    if !moved {
        return session.set_param_at_step(key, value, step);
    }

    let mut edits = vec![change];
    for sf in stroke_files {
        if let Some(log) = session.model.state().strokes.get(&sf) {
            let mapped = log.mapped(|p| fab_model::sketch::remap_aabb_point(p, old_min, old_max, new_min, new_max));
            edits.push(fab_model::Change::StrokesSet { file: sf, strokes: std::sync::Arc::new(mapped) });
        }
    }
    if has_flood {
        if let Some(pv_inst) = pv_c.instance(&inst_name) {
            if let Some(remapped) = fab_model::sketch::remap_flood_seeds(pv_inst.script.source(), |p| {
                fab_model::sketch::remap_aabb_point(p, old_min, old_max, new_min, new_max)
            }) {
                edits.push(fab_model::Change::Script { file, edit: fab_model::Edit::Program { source: remapped } });
            }
        }
    }
    session.commit("param", edits)
}

    fn process(&mut self, (job, mut running, author): Queued, ticket: Ticket) {
        let Self { session, journal, setup_failed, xr, overlay, scenes, grows, pool, plates_seen, list_reads, painting, paint_dirty, docs_newest, clay_tier3_asked, quitting, seam_bevel_gen, .. } = self;
        let mut authored = session.as_mut().expect("model initialized before jobs").as_author(author);
        let session = &mut *authored;
        Cx::post_action(HostAction::Ready);
        // A job cancelled while it waited never starts.
        if running.as_ref().is_some_and(|j| j.is_cancelled()) {
            if let Some(j) = running.take() {
                j.cancelled();
            }
            if let Some(id) = job_call_id(&job) {
                let text = "{error: \"cancelled\"}".to_string();
                Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: None, print_setup_failure: None, person: journal.person(), images: Vec::new(), id, ok: false, text, review: Mutex::new(None), update: None, measures: None, status: status(session), model_changed: false, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
            }
            return;
        }
        let load = loads(&job).is_some();
        // A load's build is the first share of its job ([`LOAD_BUILT`]), the view made of it the rest.
        let reporter = running.as_ref().map(|j| if load { j.reporter().part(0.0, LOAD_BUILT, "") } else { j.reporter() });
        // its build, its own: the hold on loads stops it (no other build)
        session.eval.gate = running.as_ref().filter(|_| load).map(|j| {
            let job = j.reporter();
            fab_model::eval::BuildGate { job: job.id(), at_second_step: Box::new(move || load_hold::HOLD.wait(&job)) }
        });
        if let Some(r) = &reporter {
            r.stage(if load { "reading the plate" } else { "" }, None, None);
        }
        // Deep code (the evaluator, the B-rep worker) reports on and stops for it.
        let _current = jobs::enter(reporter);
        let can_retry = retry_copy(&job).is_some();
        // A refused parameter commit is reported by its cap line, not by the job strip.
        let eff_job = match &job {
            Job::Amend { inner, .. } => inner.as_ref(),
            other => other,
        };
        let is_param = matches!(eff_job, Job::Param { .. } | Job::Link { .. });
        // Rulers and test prints alter the document, but never invalidate its printable geometry.
        let measurement_only = match eff_job {
            Job::Edit { edits, .. } => !edits.is_empty() && edits.iter().all(|e| matches!(e,
                fab_model::Change::MeasureAdd { .. } | fab_model::Change::MeasureSet { .. } | fab_model::Change::MeasureRemove { .. } | fab_model::Change::TestPrint { .. })),
            Job::Call { tool, .. } => tool == "measure" || tool == "test_print",
            Job::TestPrints { .. } | Job::LayTest { .. } => true,
            _ => false,
        };

        let mut completion = JobCompletion {
            previous_name: session.model.name.clone(),
            previous_switch: session.switched,
            load, can_retry, is_param, measurement_only,
            source_problem: None, capped: None, snapshot_answer: None,
        };
        let mut ctx = ProcessCtx {
            session, journal, running: &mut running, setup_failed, xr, overlay, scenes, pool,
            grows, docs_newest, clay_tier3_asked, plates_seen, list_reads, painting, paint_dirty,
            quitting, seam_bevel_gen,
        };
        let result = match job {
            Job::PrintSetup { .. } | Job::Solved(_) | Job::Memory { .. } | Job::Docs { .. }
            | Job::SetEnv { .. } | Job::Grown(_) | Job::ClayPitchPlan { .. }
            | Job::ClayTier3Ready { .. } | Job::GrownSettled(_) => {
                Self::handle_setup_and_env(&mut ctx, job);
                return;
            }
            Job::Mapped(_) | Job::PatternsGrown | Job::BendsMeasured(_) | Job::OverhangList { .. }
            | Job::TestMode(_) | Job::Overlay(_) | Job::Modelling(_) | Job::AutoArrange(_) | Job::MeshFields(_)
            | Job::ExactDetail(_) | Job::Call { .. } | Job::ViewPick { .. } | Job::ServeXr
            | Job::Preview { .. } => Self::handle_preview_and_call(&mut ctx, job, &ticket),
            Job::Amend { seq, inner, pre_picks } => {
                let inner = *inner;
                let id = job_call_id(&inner).unwrap_or(0);
                if let Some(guard) = ctx.session.model.begin_amend(seq) {
                    let saved_compiled = ctx.session.compiled.clone();
                    let saved_last = ctx.session.last.clone();
                    let saved_picks_list = ctx.session.picks.list.clone();
                    if matches!(
                        inner,
                        Job::Place { .. }
                            | Job::TestPrints { .. }
                            | Job::FaceTransform { .. }
                            | Job::PaintEdit { .. }
                            | Job::Param { .. }
                            | Job::SeamBevel { .. }
                    ) {
                        let _ = ctx.session.rebuild();
                    }
                    if let Some(picks) = pre_picks {
                        ctx.session.picks.list = picks;
                    }
                    let mut res = Self::handle_edits_and_params(&mut ctx, inner, &mut completion);
                    let ok = res.as_ref().is_some_and(|(_, r)| r.ok);
                    ctx.session.model.finish_amend(guard, ok);
                    if !ok {
                        ctx.session.compiled = saved_compiled;
                        ctx.session.last = saved_last;
                        ctx.session.picks.list = saved_picks_list;
                    } else if let Some((_, ref mut reply)) = res {
                        if reply.update.is_none() {
                            if let Ok(ev) = ctx.session.rebuild() {
                                if let Some(c) = ctx.session.compiled.clone() {
                                    reply.update = Some((c, ev));
                                }
                            }
                        }
                    }
                    res
                } else {
                    Some((id, fab_ai::Reply::err("last operation can no longer be adjusted")))
                }
            }
            Job::History { .. } | Job::Source { .. } | Job::Param { .. } | Job::Link { .. }
            | Job::RoundPlan { .. } | Job::EdgeBevelPlan { .. } | Job::Edit { .. } | Job::FaceTransform { .. } | Job::Command { .. } | Job::SeamBevel { .. }
            | Job::DeleteParts { .. } | Job::TestPrints { .. } | Job::LayTest { .. } | Job::PaintEdit { .. }
            | Job::ClayPitchReady { .. } | Job::ImportMesh { .. } | Job::MakePrintable { .. }
            | Job::Place { .. } => Self::handle_edits_and_params(&mut ctx, job, &mut completion),
            Job::EncodeSheets { .. } | Job::Thumbnail(_) | Job::Demo { .. } | Job::Reload { .. }
            | Job::DeletePlate { .. } | Job::AddScripts { .. } | Job::ImportFile { .. }
            | Job::MakeCalibration { .. } | Job::Calibration { .. } | Job::SnapshotOpen { .. }
            | Job::Open { .. } => Self::handle_plate_io(&mut ctx, job, &mut completion),
            // taken by `run`
            Job::ColourMode(..) | Job::Painted(_) | Job::SaveView { .. } | Job::Quit { .. }
            | Job::Fit { .. } | Job::SubobjectSplit { .. } | Job::SnapshotGet(_) => return,
        };
        if let Some((id, reply)) = result {
            Self::publish_done(&mut ctx, id, reply, completion);
        }
    }

    fn handle_setup_and_env(ctx: &mut ProcessCtx<'_>, job: Job) {
        let session = &mut *ctx.session;
        match job {
            Job::PrintSetup { seq, setup } => {
                // the printer's mechanisms profile (calibrated fits) sizes joints and links
                // as-printed checks (fab.weave) slice with the app's own setup and paint
                let own = setup.clone();
                session.print_setup = Some(Arc::new(move |ev: &Evaluated| own.model_job(ev)));
                session.slices = Some(Arc::new(crate::live_slice::AiSlices::new(setup.clone())));
                let machine = match setup.machine_typed() {
                    Ok(machine) => machine,
                    Err(e) => {
                        let text = format!("{{error: {}}}", fab_ai::out::quote(&e.redacted_message()));
                        Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: Some(seq), print_setup_failure: Some(PrintSetupFailure::Machine(e)), person: None, images: Vec::new(), id: 0, ok: false, text, review: Mutex::new(None), update: None, measures: None, status: status(session), model_changed: false, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
                        return;
                    }
                };
                // A new volume builds the plate again; a new name alone only relabels it.
                let machine_changed = !machine.same_volume(&session.eval.machine);
                session.eval.machine = machine;
                let profile = setup.mech_profile();
                if profile != session.eval.profile {
                    log!("fab mech: printer profile now nozzle {} layer {} {} measured {:?}", profile.nozzle, profile.layer, profile.material.name, profile.measured);
                }
                // The job's slice tolerance: exact parts' print meshes are made at it.
                let empty = fab_plate::Plate::default();
                let asked = setup.print_chord(session.last.as_ref().map_or(&empty, |ev| &ev.plate), &session.eval.machine);
                let chord = match asked {
                    Ok(chord) => session.set_print_chord(chord),
                    Err(e) => {
                        log!("fab: the job's slice tolerance: {e}");
                        false
                    }
                };
                // What the job prints round the parts: the layout keeps it in reach.
                let asked = setup.print_rim(session.last.as_ref().map_or(&empty, |ev| &ev.plate), &session.eval.machine);
                let rim = match asked {
                    Ok(rim) => session.set_rim(rim),
                    Err(e) => {
                        log!("fab: the job's skirt and brim: {e}");
                        false
                    }
                };
                let changed = session.set_profile(profile) | machine_changed | chord | rim;
                let stale_last = *ctx.setup_failed || session.last.as_ref().is_some_and(|ev| {
                    ev.profile != session.eval.profile || !ev.machine.same_volume(&session.eval.machine)
                });
                let rebuild = changed || stale_last;
                if rebuild && session.last.is_some() {
                    let job = JobSpec::new(format!("Rebuilding {} for the printer", session.model.name)).machine(HERE).start();
                    let built = job.enter(|| session.rebuild_eval());
                    if let Err(e) = &built {
                        log!("fab: rebuild for the printer profile: {e}");
                    }
                    job.finish(&built, false);
                    if let Err(e) = built {
                        *ctx.setup_failed = true;
                        let text = format!("{{error: {}}}", fab_ai::out::quote(&crate::print::redacted_eval_failure(&e)));
                        Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: Some(seq), print_setup_failure: Some(PrintSetupFailure::Eval(e)), person: None, images: Vec::new(), id: 0, ok: false, text, review: Mutex::new(None), update: None, measures: None, status: status(session), model_changed: false, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
                        return;
                    }
                }
                *ctx.setup_failed = false;
                if let Some(ev) = session.last.clone() {
                    let mut ev = (*ev).clone();
                    // The plate keeps the volume it was built for; it shows the printer's name.
                    ev.machine.name.clone_from(&session.eval.machine.name);
                    let error = match setup.materials(&ev.plate, &ev.machine) {
                        Ok(materials) => {
                            session.eval.materials = materials;
                            ev.printability = Arc::new(ev.analyse(&session.eval.materials));
                            ev.add_bend_issues();
                            None
                        }
                        Err(e) => Some(e),
                    };
                    let ev = Arc::new(ev);
                    session.last = Some(ev.clone());
                    let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                    if *ctx.xr && rebuild {
                        post_xr_plate(&ev, 0);
                    }
                    Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: Some(seq), print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: error.is_none(), text: error.map(|e| format!("{{error: {}}}", fab_ai::out::quote(&e))).unwrap_or_default(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status: status(session), model_changed: rebuild, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
                }
            }
            Job::Solved(solved) => {
                let Solved { file, part, doing, asked, grid, .. } = *solved;
                if !session.model.set_solved(&file, &part, asked, grid) || session.last.is_none() {
                    return;
                }
                let job = JobSpec::new(doing.clone()).machine(HERE).start();
                let built = job.enter(|| session.rebuild());
                job.finish(&built, false);
                if let Err(e) = built {
                    log!("fab: {doing}: {e}");
                    return;
                }
                if let Some(ev) = session.last.clone() {
                    let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                    Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status: status(session), model_changed: true, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
                }
            }
            Job::Memory { bed, memory } => {
                // a bed switched since: the plate its chips ran on is no longer here
                if bed == session.switched {
                    session.model.set_elec_memory(memory);
                }
            }
            Job::Docs { bed, plate, seq, docs, assets, bases, asked } => {
                {
                    let mut newest = ctx.docs_newest.lock().unwrap();
                    if newest.get(&bed) != Some(&seq) {
                        return;
                    }
                    newest.remove(&bed);
                }
                let waited = asked.elapsed();
                if waited > std::time::Duration::from_secs(1) {
                    log!("fab: the electronics documents waited {} ms for the plate's worker", waited.as_millis());
                }
                if bed == session.switched {
                    let landed = docs.clone();
                    match merge_files(session.model.docs(), session.model.elec_assets(), &bases, &docs, &assets) {
                        Some((all, assets)) => {
                            session.model.set_docs(Arc::new(all));
                            if let Some(assets) = assets {
                                session.model.set_elec_assets(Arc::new(assets));
                            }
                        }
                        None => {
                            let why = "the plate's electronics documents changed after the electronics engine read them";
                            match session.keep_docs_aside(plate.as_deref(), &docs, why) {
                                Ok(path) => log!("fab: the electronics documents for bed {bed} were written over a version the plate no longer has; kept aside at {}", path.display()),
                                Err(e) => log!("fab: the electronics documents for bed {bed} were written over a version the plate no longer has and could not be kept aside: {e}"),
                            }
                        }
                    }
                    Cx::post_action(HostAction::DocsLanded { bed, docs: landed, all: session.model.docs().clone() });
                } else {
                    let switched = session.switched;
                    let why = format!("electronics documents for another plate (bed {bed}, now {switched}) reached the model");
                    match session.keep_docs_aside(plate.as_deref(), &docs, &why) {
                        Ok(path) => log!("fab: electronics documents for bed {bed} arrived after the bed changed (now {switched}); kept aside at {}", path.display()),
                        Err(e) => log!("fab: electronics documents for bed {bed} arrived after the bed changed and could not be kept aside: {e}"),
                    }
                }
            }
            Job::SetEnv { bed, generation, env } => {
                let inputs = Arc::downgrade(&env.inputs);
                let built = if bed != session.switched {
                    Err("the plate changed".into())
                } else {
                    session.model.set_env(env);
                    if session.last.is_none() {
                        Err("nothing has been evaluated yet".into())
                    } else {
                        let job = JobSpec::new("Updating the electronics boards").machine(HERE).start();
                        let built = job.enter(|| session.rebuild());
                        job.finish(&built, false);
                        built
                    }
                };
                match built {
                    Ok(ev) => {
                        let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                        let status = Status { case_generation: Some(generation), ..status(session) };
                        Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status, model_changed: true, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
                    }
                    Err(reason) => {
                        log!("fab: updating the electronics boards: {reason}");
                        Cx::post_action(HostAction::CaseFailed { generation, inputs, reason });
                    }
                }
            }
            Job::Grown(shown) => {
                let newest = shown.slot.lock().unwrap().take();
                // a run that has been stopped speaks for nothing
                let current = ctx.grows.runs.lock().unwrap().get(&(shown.file.clone(), shown.part.clone())).is_some_and(|run| run.id == shown.run);
                if let (Some(newest), true) = (newest, current) {
                    show_grown(session, ctx.scenes, *ctx.overlay, &shown.file, &shown.part, Some(newest.grid), newest.settled, newest.faded);
                }
            }
            Job::ClayPitchPlan { bed, object, pitch_mm } => {
                if bed == session.switched {
                    plan_clay_pitch(session, ctx.pool, bed, object, pitch_mm);
                }
            }
            Job::ClayTier3Ready { part_object, tier2_shape_key, refined } => {
                // Taken or refused, this replay is no longer awaited.
                ctx.clay_tier3_asked.retain(|(part, key)| !(*part == part_object && *key == tier2_shape_key));
                let Some(prev) = session.last.clone() else { return };
                if let Some(ev) = session.eval.install_tier3_clay(&prev, &part_object, tier2_shape_key, refined) {
                    let ev = Arc::new(ev);
                    session.last = Some(ev.clone());
                    let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                    if *ctx.xr {
                        post_xr_plate(&ev, 0);
                    }
                    log!("fab: {part_object} takes its replayed clay");
                    // The part's shape is the replay's now: the slice of the transfer is out of date.
                    Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status: status(session), model_changed: true, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
                }
            }
            Job::GrownSettled(settled) => {
                let current = ctx.grows.runs.lock().unwrap().get(&(settled.file.clone(), settled.part.clone())).is_some_and(|run| run.id == settled.run);
                if current {
                    if let Some(dir) = session.path.as_ref().and_then(|p| p.parent()) {
                        let path = dir.join(fab_model::grown::file_name(&settled.file, &settled.part));
                        if let Err(e) = fab_model::project::write_atomic(&path, &settled.stored.bytes) {
                            log!("fab: keeping {}'s shape: {e}", settled.part);
                        }
                    }
                    session.model.set_stored(&settled.file, &settled.part, Some(settled.stored));
                }
            }
            _ => unreachable!("unexpected job in setup and environment handler"),
        }
    }

    fn handle_preview_and_call(ctx: &mut ProcessCtx<'_>, job: Job, ticket: &Ticket) -> Option<(u64, fab_ai::Reply)> {
        let session = &mut *ctx.session;
        Some(match job {
            Job::Mapped(mapped) => {
                if let Some(ev) = session.map_colours(mapped) {
                    let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                    if *ctx.xr {
                        post_xr_plate(&ev, 0);
                    }
                    // The parts print with other tools: the slice is out of date.
                    Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status: status(session), model_changed: true, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
                }
                return None;
            }
            Job::PatternsGrown => {
                for g in session.last.iter().flat_map(|ev| ev.paint.iter().flatten()).flat_map(|p| p.program.patterns()) {
                    if let Some(sim) = &g.sim {
                        log!("fab: a {} pattern grew {} steps on {} cells in {:.2} s ({:.0} steps a second at the end), its first state shown {:.0} ms after it was asked for", g.spec.preset.name, g.spec.steps, sim.cells(), sim.made.elapsed().as_secs_f64(), sim.rate(), sim.first_shown() * 1e3);
                    }
                }
                if let Some(ev) = session.patterns_grown() {
                    let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                    if *ctx.xr {
                        post_xr_plate(&ev, 0);
                    }
                    // the paint now prints as it shows: the slice that waited for it goes
                    Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status: status(session), model_changed: true, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
                }
                return None;
            }
            Job::BendsMeasured(content) => {
                if let Some(ev) = session.bends_measured(content) {
                    let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                    Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status: status(session), model_changed: false, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
                }
                return None;
            }
            Job::OverhangList { key } => {
                const LINES: usize = 8;
                let current = session.last.as_ref().zip(session.slices.as_ref()).and_then(|(ev, slices)| {
                    slices.input(ev).ok().map(|(input, _)| (input.plate_id, input.settings_id))
                });
                if current != Some(key) { return None; }
                let cancelled = || ticket.is_stale() || crate::live_slice::toolpaths_of(key).is_none() || crate::live_slice::latest_toolpaths_key() != Some(key);
                if cancelled() { return None; }
                match session.overhang_list(LINES, Some(&cancelled)) {
                    Ok(list) if !cancelled() => Cx::post_action(HostAction::OverhangList(Box::new((key, list)))),
                    Ok(_) => {},
                    Err(error) if error == "cancelled" => {},
                    Err(error) => log!("fab: overhang list: {error}"),
                }
                return None;
            }
            Job::TestMode(on) => {
                session.test_mode = on;
                return None;
            }
            Job::Overlay(shown) => {
                *ctx.overlay = shown;
                if let Some(ev) = session.last.clone() {
                    let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                    Cx::post_action(HostAction::Done(Box::new(Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status: status(session), model_changed: false, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None })));
                }
                return None;
            }
            Job::Modelling(mode) => {
                let built = session.set_modelling(mode);
                if let Some(j) = ctx.running.take() {
                    match &built {
                        Some(result) => j.finish(result, false),
                        None => j.done(),
                    }
                }
                match built {
                    Some(Ok(ev)) => {
                        if *ctx.xr {
                            post_xr_plate(&ev, 0);
                        }
                        let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                        let done = Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status: status(session), model_changed: true, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None };
                        log!("fab: rebuilt the plate in {mode:?} modelling mode");
                        Cx::post_action(HostAction::Shown(Shown::Rebuilt(Box::new(done))));
                    }
                    Some(Err(e)) => log!("fab: rebuilding in {mode:?} modelling mode: {e}"),
                    None => {}
                }
                return None;
            }
            Job::AutoArrange(on) => {
                let built = session.set_auto_arrange(on);
                if let Some(j) = ctx.running.take() {
                    match &built {
                        Some(result) => j.finish(result, false),
                        None => j.done(),
                    }
                }
                match built {
                    Some(Ok(ev)) => {
                        if *ctx.xr {
                            post_xr_plate(&ev, 0);
                        }
                        let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                        let done = Done { print_setup_seq: None, print_setup_failure: None, person: None, images: Vec::new(), id: 0, ok: true, text: String::new(), review: Mutex::new(None), update: Some(plate_update(session, ev, scene)), measures: None, status: status(session), model_changed: true, check_slice: None, source_files: None, source_problem: None, capped: None, hover_surface: None };
                        Cx::post_action(HostAction::Shown(Shown::Rebuilt(Box::new(done))));
                    }
                    Some(Err(e)) => log!("fab: toggling auto-arrange ({on}): {e}"),
                    None => {}
                }
                return None;
            }
            Job::MeshFields(on) => {
                let built = session.set_mesh_fields(on);
                if let Some(j) = ctx.running.take() {
                    match &built {
                        Some(result) => j.finish(result, false),
                        None => j.done(),
                    }
                }
                match built {
                    Some(Ok(ev)) => {
                        if *ctx.xr {
                            post_xr_plate(&ev, 0);
                        }
                        let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                        Cx::post_action(HostAction::Shown(Shown::View(ev, scene)));
                    }
                    Some(Err(e)) => log!("fab: meshing the field parts: {e}"),
                    None => {}
                }
                return None;
            }
            Job::ExactDetail(chord) => {
                let built = session.set_exact_detail(chord);
                if let Some(j) = ctx.running.take() {
                    match &built {
                        Some(result) => j.finish(result, false),
                        None => j.done(),
                    }
                }
                match built {
                    Some(Ok(ev)) => {
                        if *ctx.xr {
                            post_xr_plate(&ev, 0);
                        }
                        let scene = ctx.scenes.of(session, &ev, *ctx.overlay);
                        Cx::post_action(HostAction::Shown(Shown::View(ev, scene)));
                    }
                    Some(Err(e)) => log!("fab: refining the exact parts: {e}"),
                    None => {}
                }
                return None;
            }
            Job::Call { id, tool, args, .. } if tool == "board" => {
                let docs = session.model.docs().clone();
                let assets = session.model.elec_assets().clone();
                let running = ctx.running.take();
                let person = ctx.journal.person();
                let read = move || {
                    let answer = crate::elec_host::board_answer(&docs, &assets,
                        args.get("board").and_then(Value::as_str), args.get("only").and_then(Value::as_str));
                    if let Some(j) = running {
                        match &answer {
                            Ok(_) => j.done(),
                            Err(_) if j.is_cancelled() => j.cancelled(),
                            Err(e) => j.fail(job_reason(e), false),
                        }
                    }
                    let (ok, text) = match answer {
                        Ok(text) => (true, text),
                        Err(e) => (false, format!("{{error: {}}}", fab_ai::out::quote(&e))),
                    };
                    Cx::post_action(HostAction::Answered { id, ok, text, person: person.clone() });
                };
                if let Err(e) = ctx.pool.submit_named(Class::Background, "fab board read", read).map(|task| task.detach()) {
                    let text = format!("{{error: {}}}", fab_ai::out::quote(&format!("the board read could not start: {e}")));
                    Cx::post_action(HostAction::Answered { id, ok: false, text, person: ctx.journal.person() });
                }
                return None;
            }
            Job::Call { id, tool, args, .. } if tool == "align" => {
                // Read only, off this thread: the boss search and the fit run on the pool with the
                // plate as built and the scripts as they stand.
                let docs = session.model.docs().clone();
                let assets = session.model.elec_assets().clone();
                let Some(ev) = session.last.clone() else {
                    let text = format!("{{error: {}}}", fab_ai::out::quote("the plate has not built yet"));
                    Cx::post_action(HostAction::Answered { id, ok: false, text, person: ctx.journal.person() });
                    return None;
                };
                let scripts: Vec<(String, String, String)> = session.model.project().scripts.iter()
                    .filter_map(|s| Some((s.name.clone(), s.file.clone(), session.model.source(&s.file)?.to_string())))
                    .collect();
                let running = ctx.running.take();
                let person = ctx.journal.person();
                let read = move || {
                    let script_of = |instance: &str| scripts.iter().find(|s| s.0 == instance).map(|s| (s.1.clone(), s.2.clone()));
                    let answer = crate::elec_host::align_answer(&docs, &assets, &ev, &script_of,
                        args.get("board").and_then(Value::as_str), args.get("part").and_then(Value::as_str));
                    if let Some(j) = running {
                        match &answer {
                            Ok(_) => j.done(),
                            Err(_) if j.is_cancelled() => j.cancelled(),
                            Err(e) => j.fail(job_reason(e), false),
                        }
                    }
                    let (ok, text) = match answer {
                        Ok(text) => (true, text),
                        Err(e) => (false, format!("{{error: {}}}", fab_ai::out::quote(&e))),
                    };
                    Cx::post_action(HostAction::Answered { id, ok, text, person: person.clone() });
                };
                if let Err(e) = ctx.pool.submit_named(Class::Background, "fab align", read).map(|task| task.detach()) {
                    let text = format!("{{error: {}}}", fab_ai::out::quote(&format!("the align could not start: {e}")));
                    Cx::post_action(HostAction::Answered { id, ok: false, text, person: ctx.journal.person() });
                }
                return None;
            }
            Job::ViewPick { id, request } => (id, session.view_pick(request)),
            Job::Call { id, tool, args } => (id, session.call(&tool, &args, None)),
            Job::ServeXr => {
                *ctx.xr = true;
                if let Some(ev) = &session.last {
                    post_xr_plate(ev, 0);
                }
                return None;
            }
            Job::Preview { gen, req, asked, stops, since } => {
                let started = std::time::Instant::now();
                let (key, mut line) = match &req {
                    PreviewReq::Param { key, .. }
                    | PreviewReq::Changes { key, .. }
                    | PreviewReq::ChangesOnBase { key, .. }
                    | PreviewReq::FaceTransformOnBase { key, .. } => (key.clone(), None),
                    PreviewReq::Source { .. } => ("source".to_string(), None),
                    PreviewReq::Drop { .. } => (DROP_PREVIEW.to_string(), None),
                };
                // A commit or a cancel stops the build at its next check (what it built so far
                // stays for the next), and so does a newer value of a parameter that builds no
                // exact body: each newer value is compiled once to know, on this thread as it waits.
                let building = match &req {
                    PreviewReq::Param { key, value } => Some((key.as_str(), value)),
                    PreviewReq::Source { .. }
                    | PreviewReq::Drop { .. }
                    | PreviewReq::Changes { .. }
                    | PreviewReq::ChangesOnBase { .. }
                    | PreviewReq::FaceTransformOnBase { .. } => None,
                };
                let built_value = match &req {
                    PreviewReq::Changes { value, .. } | PreviewReq::ChangesOnBase { value, .. } => Some(value.clone()),
                    _ => building.map(|(_, v)| v.clone()),
                };
                let logged = std::env::var_os("FAB_PARAM_LOG").is_some();
                if let (Some((key, value)), true) = (building, logged) {
                    log!("fab param building {key} = {value:?} gen {gen}");
                }
                let stopped = std::cell::Cell::new(false);
                let timed_out = std::cell::Cell::new(false);
                let checked = std::cell::Cell::new(gen);
                let interactive_deadline = matches!(
                    req,
                    PreviewReq::Param { .. }
                        | PreviewReq::Changes { .. }
                        | PreviewReq::ChangesOnBase { .. }
                        | PreviewReq::FaceTransformOnBase { .. }
                        | PreviewReq::Source { .. }
                )
                    .then(|| started + std::time::Duration::from_millis(4000));
                let stop = || {
                    if !stopped.get() && stops.stopped(since, building) {
                        stopped.set(true);
                    }
                    if stopped.get() {
                        return true;
                    }
                    if interactive_deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                        timed_out.set(true);
                        return true;
                    }
                    false
                };
                let stop_param = |known: &dyn Fn(&str, &PValue) -> bool| {
                    if !stop() {
                        if let Some((newer, key, value)) = building.and_then(|b| stops.newer(checked.get(), b)) {
                            checked.set(newer);
                            stopped.set(known(&key, &value));
                        }
                    }
                    stopped.get() || timed_out.get()
                };
                // The step worker receives the draft program. The Session keeps resolving
                // names on the committed build, including after a cancelled drag.
                let inspection = matches!(req, PreviewReq::Changes { at_step: true, .. }).then(|| (session.eval.inspected(), session.draft.clone()));
                session.eval.draft_printability = *ctx.overlay != SurfaceOverlay::None;
                let mut built = match &req {
                    PreviewReq::Param { key, value } => session.preview_param(key, value, Some(&stop_param)),
                    PreviewReq::Source { file, text } => match session.preview_source(file, text, Some(&stop)) {
                        Ok(Some(b)) => Ok(b),
                        // The text is the program: nothing to show but the plate as it is.
                        Ok(None) => Err(String::new()),
                        Err(p) => {
                            line = p.line;
                            Err(p.message)
                        }
                    },
                    PreviewReq::Drop { paths } => session.preview_script_files(paths, Some(&stop)),
                    PreviewReq::Changes { changes, .. } => session.preview_changes(changes, Some(&stop)),
                    PreviewReq::ChangesOnBase { seq, changes, .. } => session.preview_changes_on_base(*seq, changes, Some(&stop)),
                    PreviewReq::FaceTransformOnBase { seq, object, picks, pre_picks, label, origin, frame, op, .. } => {
                        if let Some(guard) = session.model.begin_amend(*seq) {
                            let saved_compiled = session.compiled.clone();
                            let saved_last = session.last.clone();
                            let saved_picks = session.picks.list.clone();
                            let _ = session.rebuild();
                            session.picks.list = pre_picks.clone();
                            let reply = execute_face_transform(session, object, picks, label, *origin, *frame, op.clone());
                            let out = if reply.ok {
                                if let Some((c, ev)) = reply.update {
                                    let model = Arc::new(fab_model::params::model(&c, &ev));
                                    Ok((c, ev, model))
                                } else if let (Some(c), Some(ev)) = (session.compiled.clone(), session.last.clone()) {
                                    let model = Arc::new(fab_model::params::model(&c, &ev));
                                    Ok((c, ev, model))
                                } else {
                                    Err("preview unavailable".into())
                                }
                            } else {
                                Err(reason(&reply.text))
                            };
                            session.model.finish_amend(guard, false);
                            session.compiled = saved_compiled;
                            session.last = saved_last;
                            session.picks.list = saved_picks;
                            out
                        } else {
                            Err("last operation can no longer be previewed".into())
                        }
                    }
                };
                session.eval.draft_printability = false;
                if let Some((inspected, draft)) = inspection {
                    session.eval.put_back(inspected);
                    session.draft = draft;
                }
                // One that failed once stopped says nothing of its value: the stop may be why, and
                // what stopped it answers for itself. A preview that timed out on its own reports
                // a clear cap/refusal so the drag stops pushing past a stalling complex size.
                if built.is_err() && stopped.get() {
                    if logged {
                        log!("fab param stopped {key} gen {gen}");
                    }
                    return None;
                }
                if built.is_err() && timed_out.get() {
                    built = Err("could not compute this size in time: try a smaller value".into());
                }
                let mut stages = [0.0f64; 4];
                let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
                let result = built.map(|(c, ev, model)| {
                    stages[0] = ms(started);
                    let t = std::time::Instant::now();
                    if *ctx.xr {
                        post_xr_plate(&ev, 0);
                    }
                    stages[1] = ms(t);
                    let t = std::time::Instant::now();
                    let scene = ctx.scenes.preview(session, &ev, *ctx.overlay);
                    stages[2] = ms(t);
                    let t = std::time::Instant::now();
                    let markers = fab::print::issue_markers(&ev.printability);
                    let params = crate::param_view::views(&model, &ev);
                    stages[3] = ms(t);
                    let test_prints = project_test_prints(session, &ev);
                    (ev, scene, markers, params, Some((c, model)), project_measurements(session), test_prints, session.model.measures_structure())
                });
                if logged {
                    let eval = result.as_ref().map(|r| r.0.millis).unwrap_or(0.0);
                    log!("fab param preview {key} gen {gen}: {:.1} ms (eval {eval:.0} + params {:.0}, xr {:.0}, scene {:.0}, views {:.0}){}", ms(started), stages[0] - eval, stages[1], stages[2], stages[3], result.as_ref().err().map(|e| format!(" ({e})")).unwrap_or_default());
                }
                if let Ok(update) = &result {
                    crate::live_slice::model_built(crate::live_slice::plate_id(&update.0), asked, ms(started));
                }
                Cx::post_action(HostAction::Preview(Box::new(PreviewDone { gen, key, value: built_value, result, line })));
                return None;
            }
            _ => unreachable!("unexpected job in preview and call handler"),
        })
    }

    fn handle_edits_and_params(ctx: &mut ProcessCtx<'_>, job: Job, completion: &mut JobCompletion) -> Option<(u64, fab_ai::Reply)> {
        let session = &mut *ctx.session;
        let quitting = ctx.quitting;
        Some(match job {
            Job::History { id, undo } => {
                let action = if undo { fab_model::HistoryAction::Undo } else { fab_model::HistoryAction::Redo };
                // An empty history is not a failure: nothing happens, nothing is said.
                let available = if undo { session.model.can_undo() } else { session.model.can_redo() };
                let reply = if available {
                    session.undo_redo(action)
                } else {
                    fab_ai::Reply { images: Vec::new(), ok: true, text: "{}".into(), update: None, render: None }
                };
                log!("fab: {}: {}", if undo { "undo" } else { "redo" }, if reply.ok { "done" } else { reply.text.as_str() });
                (id, reply)
            }
            Job::Source { id, file, text, param } => {
                let (reply, problem) = session.set_source_with(&file, &text, param.as_ref().map(|(k, v)| (k.as_str(), v)));
                completion.source_problem = problem;
                (id, reply)
            }
            Job::Param { id, key, value, fallback, step, asked } => {
                let started = std::time::Instant::now();
                let mut reply = Self::commit_param_preserving_paint(session, &key, &value, step.as_deref());
                // a lost selector is no cap: its draft shows and a pick names the selector again
                if !reply.ok && !crate::picks::lost_failure(&reply.text) {
                    if let Some((good, decimals)) = fallback {
                        let mut why = reason(&reply.text);
                        let best = if let (PValue::Num(lo), PValue::Num(hi)) = (&good, &value) {
                            let (mut lo, mut hi) = (*lo, *hi);
                            let scale = 10.0_f64.powi(decimals as i32);
                            let search_deadline = std::time::Instant::now() + std::time::Duration::from_millis(5500);
                            let probe_param = |session: &mut fab_ai::Session, v: f64| -> Result<(), String> {
                                let probe_deadline = std::time::Instant::now() + std::time::Duration::from_millis(2500);
                                let timed_out = std::cell::Cell::new(false);
                                let cancel = |_known: &dyn Fn(&str, &PValue) -> bool| -> bool {
                                    if quitting.load(Ordering::Acquire) {
                                        return true;
                                    }
                                    if std::time::Instant::now() >= probe_deadline {
                                        timed_out.set(true);
                                        return true;
                                    }
                                    false
                                };
                                match session.preview_param(&key, &PValue::Num(v), Some(&cancel)) {
                                    Ok(_) => Ok(()),
                                    Err(_) if timed_out.get() => Err("could not compute this size in time: try a smaller value".into()),
                                    Err(e) => Err(e),
                                }
                            };
                            // Jump straight to the kernel's `fit_size()` hint when available.
                            if let Some(hint) = crate::merge::parse_fit_hint_mm(&why) {
                                let signed_hint = if hi < lo { -hint } else { hint };
                                let probe = ((signed_hint * scale).trunc()) / scale;
                                if (lo < probe && probe < hi) || (hi < probe && probe < lo) {
                                    match probe_param(session, probe) {
                                        Ok(()) => {
                                            lo = probe;
                                            let step_past = (((probe + if hi > lo { 1.0 } else { -1.0 } / scale) * scale).round()) / scale;
                                            if std::time::Instant::now() < search_deadline && ((lo < step_past && step_past < hi) || (hi < step_past && step_past < lo)) {
                                                match probe_param(session, step_past) {
                                                    Ok(()) => lo = step_past,
                                                    Err(e) => { hi = step_past; why = e; }
                                                }
                                            }
                                        }
                                        Err(e) => { hi = probe; why = e; }
                                    }
                                }
                            }
                            for _ in 0..24 {
                                if quitting.load(Ordering::Acquire) || std::time::Instant::now() >= search_deadline {
                                    break;
                                }
                                let mid = (((lo + hi) / 2.0) * scale).round() / scale;
                                if !((lo < mid && mid < hi) || (hi < mid && mid < lo)) { break; }
                                match probe_param(session, mid) {
                                    Ok(()) => lo = mid,
                                    Err(e) => { hi = mid; why = e; }
                                }
                            }
                            PValue::Num(lo)
                        } else {
                            good
                        };
                        let again = Self::commit_param_preserving_paint(session, &key, &best, step.as_deref());
                        if again.ok {
                            completion.capped = Some((best, why));
                            reply = again;
                        }
                    }
                }
                if let Some((_, ev)) = &reply.update {
                    crate::live_slice::model_built(crate::live_slice::plate_id(ev), asked, started.elapsed().as_secs_f64() * 1000.0);
                }
                let eval = reply.update.as_ref().map_or(0.0, |e| e.1.millis);
                log!("fab: parameter {key}: {} in {:.0} ms (evaluation {eval:.0} ms){}", if reply.ok { "committed" } else { reply.text.as_str() }, started.elapsed().as_secs_f64() * 1000.0, completion.capped.as_ref().map(|(value, _)| format!(" (capped at {value:?})")).unwrap_or_default());
                (id, reply)
            }
            Job::Link { id, key, code } => {
                let started = std::time::Instant::now();
                let reply = session.link_param(&key, &code);
                let status = if reply.ok { format!("linked to {code}") } else { reply.text.clone() };
                let eval = reply.update.as_ref().map_or(0.0, |e| e.1.millis);
                log!("fab: parameter {key}: {status} in {:.0} ms (evaluation {eval:.0} ms)", started.elapsed().as_secs_f64() * 1000.0);
                (id, reply)
            }
            Job::RoundPlan { id, picks, op } => {
                let plan = session.command_plan(&picks, op);
                Cx::post_action(HostAction::RoundPlan { id, plan: Box::new(plan) });
                return None;
            }
            Job::EdgeBevelPlan { id, picks } => {
                let plan = session.edge_bevel_plan(&picks);
                Cx::post_action(HostAction::EdgeBevelPlan { id, plan: Box::new(plan) });
                return None;
            }
            Job::Edit { id, edits, bevel_cap } => {
                let mut reply = session.commit("edit", edits);
                if !reply.ok && !crate::picks::lost_failure(&reply.text) && reason(&reply.text) != "cancelled" {
                    if let Some(cap) = bevel_cap {
                        let mut why = reason(&reply.text);
                        let (lo0, hi0) = (cap.good, cap.asked);
                        let scale = 10.0_f64.powi(cap.decimals as i32);
                        let search_deadline = std::time::Instant::now() + std::time::Duration::from_millis(4500);
                        let probe_param = |session: &mut fab_ai::Session, v: f64| -> Result<(), String> {
                            let probe_deadline = std::time::Instant::now() + std::time::Duration::from_millis(2500);
                            let timed_out = std::cell::Cell::new(false);
                            let cancel = |_known: &dyn Fn(&str, &PValue) -> bool| -> bool {
                                if quitting.load(Ordering::Acquire) {
                                    return true;
                                }
                                if std::time::Instant::now() >= probe_deadline {
                                    timed_out.set(true);
                                    return true;
                                }
                                false
                            };
                            match session.preview_param(&cap.param_key, &PValue::Num(v), Some(&cancel)) {
                                Ok(_) => Ok(()),
                                Err(_) if timed_out.get() => Err("could not compute this size in time: try a smaller value".into()),
                                Err(e) => Err(e),
                            }
                        };
                        let (mut lo, mut hi) = (lo0, hi0);
                        if let Some(hint) = crate::merge::parse_fit_hint_mm(&why) {
                            let signed_hint = if hi < lo { -hint } else { hint };
                            let probe = (signed_hint * scale).trunc() / scale;
                            if (lo < probe && probe < hi) || (hi < probe && probe < lo) {
                                match probe_param(session, probe) {
                                    Ok(()) => {
                                        lo = probe;
                                        let dir = if hi > lo { 1.0 } else { -1.0 };
                                        let step_past = ((probe + dir / scale) * scale).round() / scale;
                                        if std::time::Instant::now() < search_deadline
                                            && ((lo < step_past && step_past < hi) || (hi < step_past && step_past < lo))
                                        {
                                            match probe_param(session, step_past) {
                                                Ok(()) => lo = step_past,
                                                Err(e) => { hi = step_past; why = e; }
                                            }
                                        }
                                    }
                                    Err(e) => { hi = probe; why = e; }
                                }
                            }
                        }
                        for _ in 0..8 {
                            if quitting.load(Ordering::Acquire) || std::time::Instant::now() >= search_deadline {
                                break;
                            }
                            let mid = (((lo + hi) * 0.5) * scale).round() / scale;
                            if !((lo < mid && mid < hi) || (hi < mid && mid < lo)) {
                                break;
                            }
                            match probe_param(session, mid) {
                                Ok(()) => lo = mid,
                                Err(e) => { hi = mid; why = e; }
                            }
                        }
                        if (lo - lo0).abs() > 1e-4 && lo.abs() > 1e-4 {
                            let mut capped_make = cap.make.clone();
                            match &mut capped_make {
                                fab::api::SketchMake::Extrude { top, bottom, top_chamfer, bottom_chamfer, .. }
                                | fab::api::SketchMake::ExtrudeRegion { top, bottom, top_chamfer, bottom_chamfer, .. }
                                | fab::api::SketchMake::Loft { top, bottom, top_chamfer, bottom_chamfer, .. } => {
                                    if cap.is_top {
                                        *top = lo.abs();
                                        *top_chamfer = lo < 0.0;
                                    } else {
                                        *bottom = lo.abs();
                                        *bottom_chamfer = lo < 0.0;
                                    }
                                }
                                _ => {}
                            }
                            let action = fab::api::PartAction::SketchRemake {
                                instance: cap.instance.clone(),
                                name: cap.name.clone(),
                                make: capped_make,
                            };
                            if let (Some(c), Some(ev)) = (session.compiled.as_ref(), session.last.as_ref()) {
                                if let Ok(capped_edits) = crate::plate_edit::edits(c, ev, &action) {
                                    if !capped_edits.is_empty() {
                                        let again = session.commit("edit", capped_edits);
                                        if again.ok {
                                            completion.capped = Some((PValue::Num(lo), why));
                                            reply = again;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                log!("fab: edit: {}{}", if reply.ok { "committed" } else { reply.text.as_str() }, completion.capped.as_ref().map(|(v, _)| format!(" (capped at {v:?})")).unwrap_or_default());
                (id, reply)
            }
            Job::FaceTransform { id, object, picks, label, origin, frame, op } => {
                let reply = execute_face_transform(session, &object, &picks, &label, origin, frame, op);
                log!("fab: face transform: {}", if reply.ok { "committed" } else { reply.text.as_str() });
                (id, reply)
            }
            Job::Command { id, template, value, from, good, decimals } => {
                // When the command edits one unshared exact B-rep instance, probe with lightweight
                // `probe_instance_brep` (Want::Body on that single instance, warming the cache for
                // commit) instead of running full-plate `preview_changes` during binary search.
                let mode = session.eval.modelling();
                let probe_inst = session.compiled.as_ref().zip(session.last.as_ref()).and_then(|(c, ev)| {
                    let mut matches = c.instances.iter().filter(|i| i.script.file == template.file);
                    let inst = matches.next()?;
                    if matches.next().is_some() {
                        return None;
                    }
                    let has_brep = ev.objects.iter().any(|o| {
                        o.exact.is_some()
                            && fab_model::program::split_id(&o.name).is_some_and(|(i, _)| i == inst.name)
                    });
                    has_brep.then(|| inst.name.clone())
                });
                let probe_cmd = |session: &mut fab_ai::Session, v: f64| -> Result<(), String> {
                    let probe_deadline = std::time::Instant::now() + std::time::Duration::from_millis(2500);
                    let timed_out = std::cell::Cell::new(false);
                    let cancel = || {
                        if quitting.load(Ordering::Acquire) {
                            return true;
                        }
                        if std::time::Instant::now() >= probe_deadline {
                            timed_out.set(true);
                            return true;
                        }
                        false
                    };
                    let res = if let Some(inst) = probe_inst.as_deref() {
                        session.model.probe_instance_brep(&template.changes(v), inst, mode, Some(&cancel))
                    } else {
                        session.preview_changes(&template.changes(v), Some(&cancel)).map(|_| ())
                    };
                    match res {
                        Ok(()) => Ok(()),
                        Err(_) if timed_out.get() => Err("could not compute this size in time: try a smaller value".into()),
                        Err(e) => Err(e),
                    }
                };
                // On an unshared B-rep instance, probe the asked value first: a valid value warms
                // the B-rep step cache for commit, while an overflowing value fails in < 1 ms
                // without running full-plate commit/tessellation/printability.
                let pre_err = if probe_inst.is_some() {
                    match probe_cmd(session, value) {
                        Ok(()) => None,
                        Err(e) if crate::picks::lost_failure(&e) => None,
                        Err(e) => Some(e),
                    }
                } else {
                    None
                };
                let (mut reply, initial_why) = match pre_err {
                    None => {
                        let r = session.commit("edit", template.changes(value));
                        let why = (!r.ok && !crate::picks::lost_failure(&r.text)).then(|| reason(&r.text));
                        (r, why)
                    }
                    Some(why) => (failed(why.clone()), Some(why)),
                };
                if let Some(mut why) = initial_why {
                    let inspected = session.eval.inspected();
                    let draft = session.draft.clone();
                    let (mut lo, mut hi) = (good, value);
                    let scale = 10.0_f64.powi(decimals as i32);
                    let step = 1.0 / scale;
                    let search_deadline = std::time::Instant::now() + std::time::Duration::from_millis(5500);
                    if let Some(hint) = crate::merge::parse_fit_hint_mm(&why) {
                        let signed_hint = if hi < lo { -hint } else { hint };
                        let p = ((signed_hint * scale).trunc()) / scale;
                        if (lo < p && p < hi) || (hi < p && p < lo) {
                            match probe_cmd(session, p) {
                                Ok(()) => {
                                    lo = p;
                                    let dir = if hi > lo { 1.0 } else { -1.0 };
                                    let step_past = (((p + dir * step) * scale).round()) / scale;
                                    if std::time::Instant::now() < search_deadline
                                        && ((lo < step_past && step_past < hi) || (hi < step_past && step_past < lo))
                                    {
                                        match probe_cmd(session, step_past) {
                                            Ok(()) => lo = step_past,
                                            Err(e) => { hi = step_past; why = e; }
                                        }
                                    }
                                }
                                Err(e) => { hi = p; why = e; }
                            }
                        }
                    }
                    // When starting from `from` (no known-good bevel yet) and asking for a large value,
                    // test a small anchor first so complex edges quickly establish a valid lower bound
                    // or bail early instead of bisecting empty space from large radii.
                    if (lo - from).abs() < 1e-9 && (hi - from).abs() > 1.0 && std::time::Instant::now() < search_deadline {
                        let dir = if hi > from { 1.0 } else { -1.0 };
                        let anchor = from + dir * (((hi - from).abs() * 0.25).min(1.0) * scale).round() / scale;
                        if (lo < anchor && anchor < hi) || (hi < anchor && anchor < lo) {
                            match probe_cmd(session, anchor) {
                                Ok(()) => lo = anchor,
                                Err(e) => {
                                    hi = anchor;
                                    why = e;
                                    let tiny = from + dir * (0.2_f64 * scale).round().max(1.0) / scale;
                                    if std::time::Instant::now() < search_deadline && ((lo < tiny && tiny < hi) || (hi < tiny && tiny < lo)) {
                                        match probe_cmd(session, tiny) {
                                            Ok(()) => lo = tiny,
                                            Err(e2) => { hi = tiny; why = e2; }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    for _ in 0..16 {
                        if quitting.load(Ordering::Acquire) || std::time::Instant::now() >= search_deadline {
                            break;
                        }
                        let mid = (((lo + hi) / 2.0) * scale).round() / scale;
                        if !((lo < mid && mid < hi) || (hi < mid && mid < lo)) {
                            break;
                        }
                        match probe_cmd(session, mid) {
                            Ok(()) => lo = mid,
                            Err(e) => {
                                hi = mid;
                                why = e;
                            }
                        }
                    }
                    session.eval.put_back(inspected);
                    session.draft = draft;
                    if (lo - from).abs() > 1e-9 {
                        let again = session.commit("edit", template.changes(lo));
                        if again.ok {
                            completion.capped = Some((PValue::Num(lo), why));
                            reply = again;
                        }
                    }
                }
                log!("fab: command: {}{}", if reply.ok { "committed" } else { reply.text.as_str() }, completion.capped.as_ref().map(|(v, _)| format!(" (held at {v:?})")).unwrap_or_default());
                (id, reply)
            }
            Job::SeamBevel { id, instance, value, chamfer, good, gen } => {
                let started = std::time::Instant::now();
                let stale = || {
                    ctx.quitting.load(Ordering::Acquire)
                        || ctx.seam_bevel_gen.load(Ordering::Acquire) != gen
                };
                if stale() {
                    let reply = failed("cancelled".into());
                    (id, reply)
                } else {
                    let sign = if chamfer { -1.0 } else { 1.0 };
                    let mode = session.eval.modelling();
                    let seam_max = session.last.as_ref().and_then(|ev| {
                        ev.seams
                            .iter()
                            .find(|s| {
                                fab_model::program::split_id(&s.object)
                                    .is_some_and(|(i, _)| i == instance)
                            })
                            .map(|s| s.max)
                    });
                    let probe = |session: &fab_ai::Session, v: f64, limit: std::time::Duration| -> Result<(), String> {
                        if stale() {
                            return Err("cancelled".into());
                        }
                        let c = session.compiled.as_ref().ok_or_else(|| "No plate is ready to edit".to_string())?;
                        let edits = crate::merge::seam_bevel_edits_with_max(c, &instance, v, chamfer, seam_max)?;
                        let deadline = std::time::Instant::now() + limit;
                        let timed_out = std::cell::Cell::new(false);
                        let cancel = || {
                            if stale() {
                                return true;
                            }
                            if std::time::Instant::now() >= deadline {
                                timed_out.set(true);
                                return true;
                            }
                            false
                        };
                        match session.model.probe_instance_brep(&edits, &instance, mode, Some(&cancel)) {
                            Ok(()) => Ok(()),
                            Err(_) if stale() => Err("cancelled".into()),
                            Err(_) if timed_out.get() => Err(format!(
                                "the {v:.1} mm {} took too long on this complex edge: try a smaller size",
                                if chamfer { "chamfer" } else { "fillet" }
                            )),
                            Err(e) => Err(e),
                        }
                    };
                    let mut target = value;
                    let mut cap_why: Option<String> = None;
                    let mut early_err: Option<String> = None;
                    let probe_limit = std::time::Duration::from_millis(2500);
                    let search_budget = std::time::Duration::from_millis(5500);
                    if value > 0.0 {
                        match probe(&session, value, probe_limit) {
                            Ok(()) => {}
                            Err(_) if stale() => {
                                early_err = Some("cancelled".into());
                            }
                            Err(mut why) => {
                                let search_start = std::time::Instant::now();
                                let mut lo = if good > 0.0 && good < value && probe(&session, good, probe_limit).is_ok() {
                                    good
                                } else {
                                    0.0
                                };
                                let mut hi = value;
                                // Jump straight to the kernel's `fit_size()` hint when present.
                                if !stale() && search_start.elapsed() < search_budget {
                                    if let Some(hint) = crate::merge::parse_fit_hint_mm(&why) {
                                        let p = ((hint * 10.0).floor() / 10.0).clamp(0.0, hi - 0.1);
                                        if p > lo + 1e-6 && p < hi - 1e-6 {
                                            match probe(&session, p, probe_limit) {
                                                Ok(()) => {
                                                    lo = p;
                                                    let step_past = (((p + 0.1) * 10.0).round()) / 10.0;
                                                    if !stale() && search_start.elapsed() < search_budget && step_past < hi - 1e-6 {
                                                        match probe(&session, step_past, probe_limit) {
                                                            Ok(()) => lo = step_past,
                                                            Err(e) => { hi = step_past; why = e; }
                                                        }
                                                    }
                                                }
                                                Err(e) => { hi = p; why = e; }
                                            }
                                        }
                                    }
                                }
                                // When no valid bevel size is known yet, probe a small anchor first
                                // so complex edges quickly discover their working range — and jump
                                // straight to the 0.1 mm floor if the anchor (or a small <= 1 mm
                                // request) fails instead of wasting extra probes on 0.2 mm / midpoints.
                                if lo < 0.1 - 1e-6 && !stale() && search_start.elapsed() < search_budget {
                                    if hi > 1.0 {
                                        let anchor = (((hi * 0.25).min(1.0)) * 10.0).round() / 10.0;
                                        if anchor > lo + 1e-6 && anchor < hi - 1e-6 {
                                            match probe(&session, anchor, probe_limit) {
                                                Ok(()) => lo = anchor,
                                                Err(e) => {
                                                    hi = anchor;
                                                    why = e;
                                                    if !stale() && search_start.elapsed() < search_budget {
                                                        match probe(&session, 0.1, probe_limit) {
                                                            Ok(()) => lo = 0.1,
                                                            Err(e2) => { hi = 0.1; why = e2; }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    } else if hi > 0.15 {
                                        match probe(&session, 0.1, probe_limit) {
                                            Ok(()) => lo = 0.1,
                                            Err(e) => { hi = 0.1; why = e; }
                                        }
                                    }
                                }
                                for _ in 0..12 {
                                    if stale() || search_start.elapsed() >= search_budget {
                                        break;
                                    }
                                    let mid = (((lo + hi) * 0.5) * 10.0).round() / 10.0;
                                    if !(mid > lo + 1e-6 && mid < hi - 1e-6) {
                                        break;
                                    }
                                    match probe(&session, mid, probe_limit) {
                                        Ok(()) => lo = mid,
                                        Err(e) => {
                                            hi = mid;
                                            why = e;
                                        }
                                    }
                                }
                                if stale() {
                                    early_err = Some("cancelled".into());
                                } else if lo >= 0.1 - 1e-6 {
                                    target = lo;
                                    cap_why = Some(why);
                                } else {
                                    early_err = Some(why);
                                }
                            }
                        }
                    }
                    let reply = if let Some(err) = early_err {
                        failed(err)
                    } else if stale() {
                        failed("cancelled".into())
                    } else {
                        let edits = session
                            .compiled
                            .as_ref()
                            .ok_or_else(|| "No plate is ready to edit".to_string())
                            .and_then(|c| crate::merge::seam_bevel_edits_with_max(c, &instance, target, chamfer, seam_max));
                        match edits {
                            Ok(edits) => {
                                let r = session.commit("edit", edits);
                                if r.ok {
                                    if let Some(why) = cap_why {
                                        completion.capped = Some((PValue::Num(sign * target), why));
                                    }
                                }
                                r
                            }
                            Err(error) => failed(error),
                        }
                    };
                    log!(
                        "fab: seam bevel {instance}: {} in {:.0} ms{}",
                        if reply.ok { "committed" } else { reply.text.as_str() },
                        started.elapsed().as_secs_f64() * 1000.0,
                        completion.capped.as_ref().map(|(v, _)| format!(" (held at {v:?})")).unwrap_or_default()
                    );
                    (id, reply)
                }
            }
            Job::DeleteParts { id, objects, scripts } => {
                let edits = session.compiled.as_ref().ok_or_else(|| "No plate is ready to edit".to_string())
                    .and_then(|c| crate::plate_edit::delete_edits(c, &objects, scripts));
                let reply = match edits {
                    Ok(edits) => session.commit("delete parts", edits),
                    Err(error) => fab_ai::Reply { ok: false, text: format!("{{error: {}}}", fab_ai::out::quote(&error)), images: Vec::new(), update: None, render: None },
                };
                (id, reply)
            }
            Job::TestPrints { id, edits } => {
                let changes = session.last.as_ref().ok_or_else(|| "No plate is ready to edit".to_string())
                    .and_then(|ev| ev.test_print_changes(session.model.project(), &edits));
                let reply = match changes {
                    Ok(changes) => session.commit("test print", changes),
                    Err(error) => fab_ai::Reply { ok: false, text: format!("{{error: {}}}", fab_ai::out::quote(&error)), images: Vec::new(), update: None, render: None },
                };
                (id, reply)
            }
            Job::LayTest { id, name, from, dir } => {
                let changes = session.lay_by_ray(name.as_deref(), from, dir)
                    .and_then(|edit| session.last.as_ref().ok_or_else(|| "No plate is ready to edit".to_string()).and_then(|ev| ev.test_print_changes(session.model.project(), &[edit])));
                let reply = match changes {
                    Ok(changes) => session.commit("test print", changes),
                    Err(error) => fab_ai::Reply { ok: false, text: format!("{{error: {}}}", fab_ai::out::quote(&error)), images: Vec::new(), update: None, render: None },
                };
                (id, reply)
            }
            Job::PaintEdit { id, bed, action: fab::api::PartAction::SetClayPitch { .. }, .. } if bed != session.switched => {
                (id, failed("The plate changed before the clay pitch edit".into()))
            }
            Job::PaintEdit { id, action, frame, .. } => {
                let edits = match (&session.compiled, &session.last) {
                    (Some(c), Some(ev)) => crate::paint_edit::edits(c, ev, &action, frame.as_ref()),
                    _ => Err("No plate is ready to paint".into()),
                };
                let reply = match edits {
                    Ok(edits) => session.commit("paint", edits),
                    Err(error) => fab_ai::Reply { ok: false, text: format!("{{error: {}}}", fab_ai::out::quote(&error)), images: Vec::new(), update: None, render: None },
                };
                (id, reply)
            }
            Job::ClayPitchReady { id, bed, ready } => (id, if bed == session.switched {
                commit_clay_pitch(session, ready)
            } else {
                failed("The plate changed before the clay pitch edit".into())
            }),
            Job::ImportMesh { id, made, render } => {
                let made = *made;
                let stages = fab_ai::out::arr(made.stages.iter().map(|(stage, s)| fab_ai::out::obj(vec![("stage", fab_ai::out::s(stage)), ("seconds", fab_ai::out::n(*s))])));
                let about = vec![("made_on", fab_ai::out::s(&made.node)), ("model", fab_ai::out::s(&made.from.model)), ("stages", stages)];
                let mut reply = session.import_mesh(&made.name, &made.fitted, &made.from, made.printable.as_ref(), about);
                if !render {
                    reply.render = None;
                }
                (id, reply)
            }
            Job::MakePrintable { id, object, opts, render } => {
                let mut reply = session.make_printable(&object, opts);
                if !render { reply.render = None; }
                (id, reply)
            }
            Job::Place { id, moves } => {
                let reply = session.place_parts(&moves);
                log!("fab: placed {} part(s): {}", moves.len(), if reply.ok { "committed" } else { reply.text.as_str() });
                (id, reply)
            }
            _ => unreachable!("unexpected job in edit handler"),
        })
    }

    fn handle_plate_io(ctx: &mut ProcessCtx<'_>, job: Job, completion: &mut JobCompletion) -> Option<(u64, fab_ai::Reply)> {
        let session = &mut *ctx.session;
        Some(match job {
            Job::EncodeSheets { id, frames, made } => {
                let result = review::encode_sheets(&frames);
                let made = if made && session.made_last.is_some() && result.is_ok() {
                    let mut rgba = frames.frames[0].clone();
                    if !cfg!(target_arch = "wasm32") {
                        for pixel in rgba.chunks_exact_mut(4) {
                            pixel.swap(0, 2);
                        }
                    }
                    match fab_ai::plates::thumbnail_png(frames.side as u32, frames.side as u32, &rgba) {
                        Ok(png) => session.set_made_thumbnail(&png),
                        Err(e) => {
                            log!("fab: the made part's picture could not be made: {e}");
                            None
                        }
                    }
                } else { None };
                Cx::post_action(HostAction::Sheets { id, result, made });
                return None;
            }
            Job::Thumbnail(slot) => {
                let Some(ThumbnailFrame { width, height, rgba, demo }) = slot.lock().unwrap().take() else { return None };
                match fab_ai::plates::thumbnail_png(width, height, &rgba) {
                    Ok(png) => {
                        // a demo as it ships: its card's picture
                        if let (Some(key), Some(store)) = (demo.filter(|k| session.demo_key() == Some(*k)), session.store.as_ref()) {
                            let picture = store.demo_picture(key);
                            // the view's own picture: no painted one's content goes with it
                            let _ = std::fs::remove_file(fab_ai::plates::painted_content(&picture));
                            // a cache: never waits on the disk ([`fab_ai::plates::has_picture`])
                            match fab_model::project::write_unflushed(&picture, &png) {
                                Ok(()) => {
                                    let seen = format!("demo:{key}");
                                    if ctx.painting.contains(&seen) {
                                        ctx.paint_dirty.insert(seen);
                                    }
                                    session.plates_rev += 1;
                                }
                                Err(e) => log!("fab: the demo's picture could not be saved: {e}"),
                            }
                        }
                        if let Some(id) = session.plate.as_ref().filter(|id| ctx.painting.contains(*id)) {
                            ctx.paint_dirty.insert(id.clone());
                        }
                        session.set_thumbnail(Arc::from(png));
                    }
                    Err(e) => log!("fab: the viewport's picture could not be made: {e}"),
                }
                return None;
            }
            Job::Demo { id, demo } => (id, match demo.model() {
                Ok(model) => {
                    let put = session.open_demo(model, demo.key);
                    on_bed(session, demo.key, put)
                }
                Err(e) => failed(e),
            }),
            Job::Reload { id } => {
                let put = session.reload();
                let what = session.model.name.clone();
                (id, on_bed(session, &what, put))
            }
            Job::DeletePlate { id, plate } => {
                let trash_home = makepad_fab_settings::home::user_home();
                let trash = |path: &std::path::Path| fab_ai::plates::move_to_trash(&trash_home, path);
                (id, match delete_saved_plate(session, &plate, std::process::id(), &trash) {
                    Ok(Some(ev)) => {
                        let what = session.model.name.clone();
                        on_bed(session, &what, Ok(ev))
                    }
                    Ok(None) => fab_ai::Reply { images: Vec::new(), ok: true, text: "{deleted: true}".into(), update: None, render: None },
                    Err(e) => failed(e),
                })
            }
            Job::AddScripts { id, paths } => {
                let reply = session.add_script_files(&paths);
                let names: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
                log!("fab: placed {}: {}", names.join(", "), if reply.ok { "committed" } else { reply.text.as_str() });
                (id, reply)
            }
            Job::ImportFile { id, path, new_plate } => (id, session.import_file(&path, new_plate)),
            Job::MakeCalibration { step, setup, colour } => {
                Cx::post_action(crate::calibrate::CalEvent::make(step, &setup, colour));
                return None;
            }
            Job::Calibration { id, coupon, colour } => (id, session.calibration(&coupon, colour)),
            Job::SnapshotOpen { id, reply, bytes } => {
                let started = std::time::Instant::now();
                let opened = if reply.pending() { session.open_snapshot(&bytes) } else { Err("snapshot request closed".into()) };
                let result = match &opened {
                    Ok(plate) => {
                        fab::diag!("fab: open_snapshot on the model strand took {:.2} ms", started.elapsed().as_secs_f64() * 1000.0);
                        let ev = session.last.clone().expect("switch built the new plate");
                        on_bed(session, &plate.name, Ok(ev))
                    }
                    Err(e) => failed(e.clone()),
                };
                completion.snapshot_answer = Some((reply, opened.map(|p| p.name)));
                (id, result)
            }
            Job::Open { id, path, name } => {
                let put = session.open(&path);
                if let (Ok(_), Some(name)) = (&put, name) {
                    // The normal post-job autosave persists the display name, including
                    // punctuation the store omits from its folder name.
                    session.model.name = name;
                }
                (id, on_bed(session, &path.display().to_string(), put))
            }
            _ => unreachable!("unexpected job in plate I/O handler"),
        })
    }

    fn publish_done(ctx: &mut ProcessCtx<'_>, id: u64, reply: fab_ai::Reply, completion: JobCompletion) {
        let session = &mut *ctx.session;
        let JobCompletion { previous_name, previous_switch, load, can_retry, is_param, measurement_only, source_problem, capped, snapshot_answer } = completion;
        if *ctx.xr {
            if let Some((_, ev)) = &reply.update {
                post_xr_plate(ev, id);
            }
        }
        if let Some(RenderRequest::Verdicts(check)) = &reply.render {
            check_verdicts(ctx.pool, id, ctx.journal.person(), check.clone(), ctx.running.take());
            return;
        }
        if let Some(RenderRequest::WeakSpots(find)) = &reply.render {
            let find = find.clone();
            off_worker(ctx.pool, id, ctx.journal.person(), ctx.running.take(), move |stop| find.answer(stop));
            return;
        }
        if let Some(RenderRequest::Tubes(find)) = &reply.render {
            let find = find.clone();
            off_worker(ctx.pool, id, ctx.journal.person(), ctx.running.take(), move |stop| find.answer(stop));
            return;
        }
        if let Some(RenderRequest::StrengthPlan(find)) = &reply.render {
            let find = find.clone();
            off_worker(ctx.pool, id, ctx.journal.person(), ctx.running.take(), move |stop| find.answer(stop));
            return;
        }
        let t = std::time::Instant::now();
        let view = ctx.running.as_ref().filter(|_| load && reply.update.is_some()).map(|j| j.reporter().part(LOAD_BUILT, 1.0, "preparing the view"));
        let update = reply.update.map(|(_, ev)| {
            // the scene, most of it, in the scene build's own words
            let scene_part = view.as_ref().map(|v| v.part(0.0, 0.9, "the plate's scene"));
            let scene = ctx.scenes.of_with(session, &ev, *ctx.overlay, &mut |stage, f| {
                if let Some(p) = &scene_part {
                    p.stage(scene_words(stage), None, Some(f));
                }
            });
            if let Some(v) = &view {
                v.stage("its parameters", None, Some(0.9));
            }
            plate_update(session, ev, scene)
        });
        if let Some(v) = &view {
            v.stage("its files", None, Some(0.97));
        }
        if update.is_some() && std::env::var_os("FAB_PARAM_LOG").is_some() {
            log!("fab: plate scene + parameters for job {id}: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
        let review = match &reply.render {
            Some(RenderRequest::Sheets { views, objects, extra, camera, marks }) => Some(session.review_plate().and_then(|ev| review::prepare(&ev, views, objects, extra.as_deref(), camera, marks)).map(Review::Sheets)),
            Some(RenderRequest::Look(look)) => Some(review::prepare_look(look).map(Review::Sheets)),
            Some(RenderRequest::Pieces(job)) => Some(review::prepare(&job.ev, &job.views, &[], job.extra.as_deref(), &job.camera, &[]).map(Review::Sheets)),
            Some(RenderRequest::Compare(job)) => Some(review::prepare(&job.ev, &job.views, &job.objects, None, &job.camera, &[]).map(|prepared| Review::Compare(prepared, job.clone()))),
            Some(RenderRequest::Variants(job)) => Some(crate::variant_sheet::first(job).map(|prepared| Review::Variants(prepared, job.clone()))),
            _ => None,
        };
        let check_slice = if matches!(reply.render, Some(RenderRequest::CheckSlice)) { session.last.clone() } else { None };
        let source_files = (update.is_some() || session.model.name != previous_name).then(|| Arc::new(session.source_files()));
        if let Some(j) = ctx.running.take() {
            if reply.ok {
                j.done();
            } else if j.is_cancelled() {
                j.cancelled();
            } else if let Some((kind, what)) = crate::picks::lost_reply(&reply.text) {
                // a statement lost its selector: nothing failed, its draft shows and waits for a
                // pick (the strip says so; a drag's line goes)
                let job_id = j.reporter().id();
                j.reporter().set_title(format!("Not committed, a draft: {what}"));
                j.done_with_next(format!("Pick the {kind}"));
                if is_param {
                    jobs::board().dismiss(job_id);
                }
            } else {
                let retry = can_retry && retryable_text(&reply.text);
                let job_id = j.reporter().id();
                j.fail(job_reason(&reply.text), retry);
                if is_param {
                    jobs::board().dismiss(job_id);
                }
            }
        }
        if *ctx.setup_failed && update.is_some() && session.last.as_ref().is_some_and(|ev| {
            ev.profile == session.eval.profile && ev.machine.same_volume(&session.eval.machine)
        }) {
            *ctx.setup_failed = false;
        }
        let measures = (measurement_only && update.is_none() && reply.ok)
            .then(|| (project_measurements(session), session.model.measures_structure()));
        let hover_surface = session.picks.last_hover_surface.take();
        let done = Done { print_setup_seq: None, print_setup_failure: None, person: ctx.journal.person(), images: reply.images, id, ok: reply.ok, text: reply.text, review: Mutex::new(review), update, measures, status: status_after_job(previous_switch, session), model_changed: !measurement_only, check_slice, source_files, source_problem, capped, hover_surface };
        // The list before the answer: what is on the bed now (a switch's plate) is the app's
        // before whoever asked acts on the answer. A click on the plate the switch left found
        // the list still naming it on the bed, and was dropped as a click on that plate.
        send_plates(session, ctx.plates_seen, ctx.list_reads, ctx.painting);
        Cx::post_action(HostAction::Done(Box::new(done)));
        if let Some((reply, opened)) = snapshot_answer {
            reply.opened(opened.as_deref().map_err(String::as_str));
        }
    }
}

/// Sends the app the plate list if it changed since the one sent last.
fn send_plates(session: &Session, plates_seen: &mut Option<u64>, list_reads: &mut ListReads, painting: &std::collections::HashSet<String>) {
    if *plates_seen == Some(session.plates_rev) {
        return;
    }
    *plates_seen = Some(session.plates_rev);
    Cx::post_action(HostAction::Plates(Mutex::new(Some(plate_list(session, list_reads, painting)))));
}

/// The plate builds every host has queued, running or not yet taken ([`ModelHost::building`]),
/// for the remote's `settled`: a build is work whose result changes the frame, so `settled` stays
/// false (`"loads":{"build":n}`) until the app has taken the plate it makes. The platform counts
/// an app pool's queued jobs only, not its running ones, so a plate building for 30 s read as
/// settled, and an agent that waits for `settled` took a look of the plate before (11-16).
static BUILDS: AtomicUsize = AtomicUsize::new(0);

/// The `build` kind of the app's asynchronous loads ([`Cx::register_async_load_probe`]).
pub fn builds_in_flight(_: &Cx) -> usize {
    BUILDS.load(Ordering::Acquire)
}

impl Drop for ModelHost {
    /// A host dropped with builds still counted (a new host replaced it) takes them out.
    fn drop(&mut self) {
        self.cancel_unanswered();
        BUILDS.fetch_sub(self.building, Ordering::AcqRel);
    }
}

impl ModelHost {
    /// Start a test host with the print-mode default.
    #[cfg(test)]
    pub fn start_in(cx: &Cx, persist: bool, dirs: &crate::dirs::FabDirs) -> ModelHost {
        Self::start_in_mode(cx, persist, dirs, true)
    }

    /// Start the model host with an explicit initial `auto_arrange` setting (`false` for Design
    /// mode, `true` for Print mode).
    pub fn start_in_mode(cx: &Cx, persist: bool, dirs: &crate::dirs::FabDirs, initial_auto_arrange: bool) -> ModelHost {
        load_hold::register();
        let steps = Arc::new(AtomicU64::new(0));
        let logged = Arc::new(AtomicU64::new(0));
        let grow_runs = Arc::<crate::grow_live::Runs>::default();
        let words = Arc::new(Mutex::new(WorkerWords { doing: Some("the model to start".to_string()), queued: Vec::new() }));
        // (a run that keeps no plates brings nothing back)
        let recovery = persist.then(|| JobSpec::new("the plate left on the bed").machine(HERE).shown_elsewhere().start());
        let recovery_job = recovery.as_ref().map(|j| j.id());
        let quitting = Arc::new(AtomicBool::new(false));
        let seam_bevel_gen = Arc::new(AtomicU64::new(0));
        let saved = Arc::new(AtomicBool::new(false));
        let docs_newest = Arc::new(Mutex::new(HashMap::new()));
        let replacing = Arc::new(AtomicUsize::new(0));
        let switched_now = Arc::new(AtomicU64::new(0));
        let state = HostState { app_data: dirs.app_data.clone(), documents: dirs.documents.clone(),
            setup_failed: false, journal: Default::default(), spawner: cx.thread_spawner(), steps: steps.clone(), logged: logged.clone(), words: words.clone(), docs_newest: docs_newest.clone(), replacing: replacing.clone(), switched_now: switched_now.clone(), session: None, xr: false, overlay: SurfaceOverlay::None, scenes: Scenes::on(cx.task_pool()), plates_seen: None, list_reads: ListReads::default(),
            painting: Default::default(), paint_dirty: Default::default(), painting_run: None, paint_seen: Default::default(), paint_again: Default::default(), painting_alone: false, quitting: quitting.clone(), seam_bevel_gen: seam_bevel_gen.clone(), saved: saved.clone(), persist, retry_after: std::time::Instant::now(),
            pool: cx.task_pool(), stress_seen: 0, volumes_seen: std::sync::Weak::new(), volume_version: Version::new(), veins_seen: 0, veins_asked: Default::default(), grows: grow_runs.clone(), grow_seen: 0, grow_next: 0, hub: Default::default(), clay_tier3_gen: Default::default(), clay_tier3_asked: Vec::new(), initial_auto_arrange, recovery };
        let strand = Strand::with_state(&cx.task_pool(), "fab model", state);
        strand.submit(Class::Visible, Ticket::none(), |state| {
            state.init();
            state.note_saved();
            state.words.lock().unwrap().set(None, None);
            state.switched_now.store(state.session.as_ref().map_or(0, |s| s.switched), Ordering::Release);
        }).detach();
        ModelHost { app_data: dirs.app_data.clone(), documents: dirs.documents.clone(),
            steps, logged, words, grow_runs, strand, setup_version: Version::new(), overhang_list_version: Version::new(), fit_version: Version::new(), retry: HashMap::new(), call_jobs: HashMap::new(), build_jobs: Vec::new(), next_id: 1, plate_journal: None, person_calls: Vec::new(), xr: false, preview_version: Version::new(), preview_stops: Arc::default(), preview_gen: 0, subobject_version: Version::new(), subobject_gen: 0, seam_bevel_gen, thumbnail: ThumbnailSlot::default(), shape_held: Arc::new(AtomicUsize::new(0)), building: 0, load: None, recovery: recovery_job, quitting,
            keeping: Arc::new(AtomicUsize::new(0)), saved, persist, pool: cx.task_pool(), docs_newest, docs_seq: 0, held: Vec::new(), barrier: false, replacing, switched_now }
    }

    /// Numbers come from this shared counter; a reservation takes one early.
    pub fn steps(&self) -> Arc<AtomicU64> {
        self.steps.clone()
    }

    /// The newest entry logged by either history.
    pub fn logged(&self) -> Arc<AtomicU64> {
        self.logged.clone()
    }

    /// A parameter's live value (a handle or a control dragged): only the newest is evaluated.
    pub fn preview_param(&mut self, key: String, value: PValue) -> u64 {
        self.preview_gen += 1;
        *self.preview_stops.newest.lock().unwrap() = Some((self.preview_gen, key.clone(), value.clone()));
        self.queue(Job::Preview { gen: self.preview_gen, req: PreviewReq::Param { key, value }, asked: std::time::Instant::now(), stops: self.preview_stops.clone(), since: self.preview_stops.count.load(Ordering::Acquire) });
        self.preview_gen
    }

    /// Pre-warm static + moving split meshes and transient scene for GPU-accelerated live dragging
    /// of an additive subobject inside a unioned / composed part.
    pub fn prepare_subobject_split(&mut self, object: String, feature: String) -> u64 {
        self.subobject_gen += 1;
        let gen = self.subobject_gen;
        self.queue(Job::SubobjectSplit { gen, object, feature });
        gen
    }

    /// Supersede any queued or running subobject split preparation.
    pub fn cancel_subobject_split(&mut self) -> u64 {
        self.subobject_version.bump();
        self.subobject_gen += 1;
        self.subobject_gen
    }

    /// A command's batch at a dragged value, evaluated, not committed: only the newest is.
    pub fn preview_changes(&mut self, key: String, value: PValue, changes: Vec<fab_model::Change>, at_step: bool) -> u64 {
        self.preview_gen += 1;
        *self.preview_stops.newest.lock().unwrap() = None;
        self.queue(Job::Preview { gen: self.preview_gen, req: PreviewReq::Changes { key, value, changes, at_step }, asked: std::time::Instant::now(), stops: self.preview_stops.clone(), since: self.preview_stops.count.load(Ordering::Acquire) });
        self.preview_gen
    }

    /// Preview `changes` against the pre-edit snapshot of undo step `seq` (for live post-op Tab previews).
    pub fn preview_changes_on_base(&mut self, seq: u64, key: String, value: PValue, changes: Vec<fab_model::Change>) -> u64 {
        self.preview_gen += 1;
        *self.preview_stops.newest.lock().unwrap() = None;
        self.queue(Job::Preview {
            gen: self.preview_gen,
            req: PreviewReq::ChangesOnBase { seq, key, value, changes },
            asked: std::time::Instant::now(),
            stops: self.preview_stops.clone(),
            since: self.preview_stops.count.load(Ordering::Acquire),
        });
        self.preview_gen
    }

    /// Preview a Face Gizmo transform against the pre-edit snapshot of undo step `seq`.
    #[allow(clippy::too_many_arguments)]
    pub fn preview_face_transform_on_base(
        &mut self,
        seq: u64,
        key: String,
        object: String,
        picks: Vec<String>,
        pre_picks: Vec<fab_ai::picks::Pick>,
        label: String,
        origin: [f64; 3],
        frame: [[f64; 3]; 3],
        op: fab::api::FaceTransformOp,
    ) -> u64 {
        self.preview_gen += 1;
        *self.preview_stops.newest.lock().unwrap() = None;
        self.queue(Job::Preview {
            gen: self.preview_gen,
            req: PreviewReq::FaceTransformOnBase { seq, key, object, picks, pre_picks, label, origin, frame, op },
            asked: std::time::Instant::now(),
            stops: self.preview_stops.clone(),
            since: self.preview_stops.count.load(Ordering::Acquire),
        });
        self.preview_gen
    }

    pub fn view_pick(&mut self, request: fab_ai::picks::ViewPick) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::ViewPick { id, request });
        id
    }

    /// What command `op` at the picks would write and where its handle sits; the answer comes
    /// back as [`HostAction::RoundPlan`].
    pub fn round_plan(&mut self, picks: Vec<String>, op: fab_ai::round::Op) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::RoundPlan { id, picks, op });
        id
    }

    /// Bidirectional edge bevel plan (`round` + optional `chamfer`) for the selected edges;
    /// the answer comes back as [`HostAction::EdgeBevelPlan`].
    pub fn edge_bevel_plan(&mut self, picks: Vec<String>) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::EdgeBevelPlan { id, picks });
        id
    }

    pub fn fit(&mut self, a: FitPick, b: FitPick, turn: f64) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Fit { id, a, b, turn });
        id
    }

    /// Live project, script or paint text: only the newest is evaluated.
    pub fn preview_source(&mut self, file: String, text: String) -> u64 {
        self.preview_gen += 1;
        *self.preview_stops.newest.lock().unwrap() = None;
        self.queue(Job::Preview { gen: self.preview_gen, req: PreviewReq::Source { file, text }, asked: std::time::Instant::now(), stops: self.preview_stops.clone(), since: self.preview_stops.count.load(Ordering::Acquire) });
        self.preview_gen
    }

    /// Object script files dragged over the window: the plate as their drop would leave it. Only
    /// the newest is evaluated.
    pub fn preview_drop(&mut self, paths: Vec<PathBuf>) -> u64 {
        self.preview_gen += 1;
        *self.preview_stops.newest.lock().unwrap() = None;
        self.queue(Job::Preview { gen: self.preview_gen, req: PreviewReq::Drop { paths }, asked: std::time::Instant::now(), stops: self.preview_stops.clone(), since: self.preview_stops.count.load(Ordering::Acquire) });
        self.preview_gen
    }

    /// Undo or redo one step at the document's head when the worker gets to it (no stale head);
    /// a live preview is dropped first.
    pub fn history(&mut self, undo: bool) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::History { id, undo });
        id
    }

    /// Commit the code panel's text of `file` as one undo step; the answer comes back
    /// as `HostAction::Done`.
    pub fn set_source(&mut self, file: String, text: String) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::Source { id, file, text, param: None });
        id
    }

    /// A script's text and one parameter's value as one undo step: a selector picked again on
    /// the draft that value built.
    pub fn set_source_param(&mut self, file: String, text: String, key: String, value: PValue) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::Source { id, file, text, param: Some((key, value)) });
        id
    }

    /// Whether a job that changes the shape is queued or running ([`SliceHold`]).
    pub fn shaping(&self) -> bool {
        self.shape_held.load(Ordering::Acquire) > 0
    }

    /// Whether the plate is being built again: a job that builds it is queued or running, or the
    /// app has not taken its end (its plate, if it made one, comes first). Counted on the UI
    /// thread, from the queue to the app's taking of its [`HostAction::ShapeJobOver`].
    pub fn building(&self) -> bool {
        self.building > 0
    }

    /// The app took the end of a job that builds the plate.
    pub fn build_over(&mut self) {
        self.building -= 1;
        BUILDS.fetch_sub(1, Ordering::AcqRel);
    }

    /// Drop any preview not yet evaluated and stop the one building; returns the generation a
    /// later result must beat.
    pub fn cancel_preview(&mut self) -> u64 {
        self.stop_previews(None)
    }

    pub fn save_view(&mut self, plate: String, view: PlateView) {
        self.queue(Job::SaveView { plate, view });
    }

    /// Quit once the plate's edits are saved, never after work nobody waits on: queued, that work
    /// never starts (previews and the print setup and overhang list reads by their tickets, the
    /// pictures and the view's refinements by [`left_at_quit`]), and no picture starts. With no
    /// job queued or running that keeps something the person made or asked for (an edit, a load,
    /// the electronics' documents, a view: [`Self::keeping`]), none held for the electronics
    /// host, and the working copy holding every edit taken ([`Self::saved`]), the plate's `view`
    /// is written on the pool and [`HostAction::Quit`] answers with the id returned, whatever the
    /// worker runs: what it runs keeps nothing. Else the view and a last save of the working copy
    /// go behind the jobs that keep something, and that save answers. Nothing waits on the UI
    /// thread. Cost: a few atomic loads, and one pool job or two queued.
    pub fn quit(&mut self, view: Option<(String, PlateView)>) -> u64 {
        let asked = std::time::Instant::now();
        self.quitting.store(true, Ordering::Release);
        // a quit never waits on a hold on loads
        load_hold::HOLD.set(false);
        self.cancel_preview();
        self.subobject_version.bump();
        self.setup_version.bump();
        self.overhang_list_version.bump();
        self.fit_version.bump();
        let id = self.reserve_call_id();
        let reply = Arc::new(QuitReply { id, answered: false.into() });
        let doing = self.words.lock().ok().and_then(|words| words.doing.clone());
        let keeping = self.keeping.load(Ordering::Acquire);
        if keeping == 0 && self.held.is_empty() && !self.barrier && self.saved.load(Ordering::Acquire) {
            let store = self.persist.then(|| fab_ai::plates::PlateStore::under(&self.app_data, &self.documents));
            let written = view.clone();
            let fast_reply = reply.clone();
            let leave = move || {
                if let (Some(store), Some((plate, view))) = (&store, &written) {
                    write_view(store, plate, view);
                }
                if fab::diag::on() {
                    let left = doing.map_or(String::new(), |doing| format!("; the worker's job ({doing}) keeps nothing and is left"));
                    log!("fab: quitting {:.0} ms after it was asked, the plate's edits saved before it{left}", asked.elapsed().as_secs_f64() * 1e3);
                }
                fast_reply.answered.store(true, Ordering::Release);
            };
            match self.pool.submit_named(Class::Interactive, "fab quit", leave) {
                Ok(task) => {
                    task.detach();
                    return id;
                }
                Err(e) => log!("fab: the quit's view could not go to the pool ({e:?}); it goes behind the worker's jobs"),
            }
        } else {
            let doing = doing.map_or_else(|| "is idle".to_string(), |doing| format!("runs {doing}"));
            log!("fab: quit asked while the worker {doing}: it goes behind {keeping} job(s) that keep the person's work{}", if self.held.is_empty() && !self.barrier { String::new() } else { format!(" and the electronics host's last documents ({} job(s) held)", self.held.len()) });
        }
        if let Some((plate, view)) = view {
            self.queue(Job::SaveView { plate, view });
        }
        self.queue(Job::Quit { reply, asked });
        id
    }

    /// A commit of parameter `key` at `value`: as [`Self::cancel_preview`], but a preview already
    /// building that value goes on (the commit reads its bodies; its result is older than the
    /// commit's).
    pub fn commit_preview(&mut self, key: &str, value: &PValue) -> u64 {
        self.stop_previews(Some((key.to_string(), value.clone())))
    }

    fn stop_previews(&mut self, spares: Option<(String, PValue)>) -> u64 {
        self.preview_version.bump();
        *self.preview_stops.newest.lock().unwrap() = None;
        *self.preview_stops.spares.lock().unwrap() = spares;
        self.preview_stops.count.fetch_add(1, Ordering::AcqRel);
        self.preview_gen += 1;
        self.preview_gen
    }

    /// Commit structured changes as one undo step; the answer comes back as `HostAction::Done`.
    pub fn edit(&mut self, edits: Vec<fab_model::Change>) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Edit { id, edits, bevel_cap: None });
        id
    }

    /// Commit a sketch bevel/chamfer edit, automatically capping to the largest fitting size if
    /// the B-rep fillet/chamfer fails on tight glyph or curve radii.
    pub fn edit_sketch_bevel(&mut self, edits: Vec<fab_model::Change>, cap: SketchBevelCap) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Edit { id, edits, bevel_cap: Some(Box::new(cap)) });
        id
    }

    /// Amend the top undo step (`seq`) in place with `edits`.
    pub fn amend_edit(&mut self, seq: u64, edits: Vec<fab_model::Change>) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::Amend { seq, inner: Box::new(Job::Edit { id, edits, bevel_cap: None }), pre_picks: None });
        id
    }

    /// Amend the top undo step (`seq`) in place with whole-part placement moves.
    pub fn amend_place(&mut self, seq: u64, moves: Vec<fab_ai::PartMove>) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::Amend { seq, inner: Box::new(Job::Place { id, moves }), pre_picks: None });
        id
    }

    /// Amend the top undo step (`seq`) in place with a parameter commit (preserving fallback cap).
    pub fn amend_param(&mut self, seq: u64, key: &str, value: PValue, fallback: Option<(PValue, usize)>, step: Option<String>) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::Amend {
            seq,
            inner: Box::new(Job::Param { id, key: key.to_string(), value, fallback, step, asked: std::time::Instant::now() }),
            pre_picks: None,
        });
        id
    }

    /// Amend the top undo step (`seq`) in place with a pick command commit (preserving capping).
    pub fn amend_command(&mut self, seq: u64, template: fab_model::params::Template, value: f64, from: f64, good: f64, decimals: usize) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::Amend {
            seq,
            inner: Box::new(Job::Command { id, template, value, from, good, decimals }),
            pre_picks: None,
        });
        id
    }

    /// Amend the top undo step (`seq`) in place with a merged intersection seam bevel commit.
    pub fn amend_seam_bevel(&mut self, seq: u64, instance: String, value: f64, chamfer: bool, good: f64) -> u64 {
        self.cancel_preview();
        let gen = self.seam_bevel_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let id = self.reserve_call_id();
        self.queue(Job::Amend {
            seq,
            inner: Box::new(Job::SeamBevel { id, instance, value, chamfer, good, gen }),
            pre_picks: None,
        });
        id
    }

    /// Amend the top undo step (`seq`) in place with a Face Gizmo transform.
    #[allow(clippy::too_many_arguments)]
    pub fn amend_face_transform(
        &mut self,
        seq: u64,
        object: String,
        picks: Vec<String>,
        pre_picks: Vec<fab_ai::picks::Pick>,
        label: String,
        origin: [f64; 3],
        frame: [[f64; 3]; 3],
        op: fab::api::FaceTransformOp,
    ) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::Amend {
            seq,
            inner: Box::new(Job::FaceTransform { id, object, picks, label, origin, frame, op }),
            pre_picks: Some(pre_picks),
        });
        id
    }

    /// Amend the top undo step (`seq`) in place with test print edits.
    pub fn amend_test_prints(&mut self, seq: u64, edits: Vec<fab_model::project::TestEdit>) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::Amend {
            seq,
            inner: Box::new(Job::TestPrints { id, edits }),
            pre_picks: None,
        });
        id
    }

    /// Amend the top undo step (`seq`) in place with a paint/study edit (e.g. Force load adjustment).
    pub fn amend_paint_edit(&mut self, seq: u64, bed: u64, action: fab::api::PartAction, frame: Option<[[f64; 4]; 3]>) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::Amend {
            seq,
            inner: Box::new(Job::PaintEdit { id, bed, action, frame }),
            pre_picks: None,
        });
        id
    }

    /// Commit a direct-manipulation Face Gizmo transform (`Move`, `Rotate`, `Scale`, or `Extrude`)
    /// on picked face(s) of `object` as one undo step.
    pub fn face_transform(
        &mut self,
        object: String,
        picks: Vec<String>,
        label: String,
        origin: [f64; 3],
        frame: [[f64; 3]; 3],
        op: fab::api::FaceTransformOp,
    ) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::FaceTransform { id, object, picks, label, origin, frame, op });
        id
    }

    /// A command's `value` committed, or where the kernel stops short of it ([`Job::Command`]).
    pub fn command(&mut self, template: fab_model::params::Template, value: f64, from: f64, good: f64, decimals: usize) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Command { id, template, value, from, good, decimals });
        id
    }

    /// Commit a merged object's intersection seam bevel/chamfer, auto-clamping to the largest
    /// fitting size (0.1 mm) when the requested value overflows adjacent faces. Newer calls
    /// immediately cancel older queued or probing seam-bevel jobs.
    pub fn seam_bevel(&mut self, instance: String, value: f64, chamfer: bool, good: f64) -> u64 {
        let gen = self.seam_bevel_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let id = self.reserve_call_id();
        self.queue(Job::SeamBevel { id, instance, value, chamfer, good, gen });
        id
    }

    pub fn delete_parts(&mut self, objects: Vec<String>, scripts: bool) -> u64 {
        self.cancel_preview();
        let id = self.reserve_call_id();
        self.queue(Job::DeleteParts { id, objects, scripts });
        id
    }

    pub fn test_prints(&mut self, edits: Vec<fab_model::project::TestEdit>) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::TestPrints { id, edits });
        id
    }

    pub fn lay_test(&mut self, name: Option<String>, from: [f64; 3], dir: [f64; 3]) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::LayTest { id, name, from, dir });
        id
    }

    pub fn paint_edit(&mut self, bed: u64, action: fab::api::PartAction, frame: Option<[[f64; 4]; 3]>) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::PaintEdit { id, bed, action, frame });
        id
    }

    /// Set a parameter as one undo step; the answer comes back as `HostAction::Done`.
    pub fn set_param(&mut self, key: &str, value: PValue, fallback: Option<(PValue, usize)>, step: Option<String>) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Param { id, key: key.to_string(), value, fallback, step, asked: std::time::Instant::now() });
        id
    }

    pub fn link_param(&mut self, key: &str, code: String) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Link { id, key: key.to_string(), code });
        id
    }

    pub fn overhang_list(&mut self, key: (u64, u64)) {
        self.queue(Job::OverhangList { key });
    }

    fn queue(&mut self, job: Job) {
        self.queue_as(job, Author::Person);
    }

    fn queue_as(&mut self, job: Job, author: Author) {
        let title = job_title(&job).map(|title| authored_title(title, author));
        self.queue_inner(job, title, author, false, None);
    }

    fn queue_inner(&mut self, job: Job, title: Option<String>, author: Author, counted: bool, work: Option<crate::journal::Work>) {
        // Capture after the electronics host's pending writes and any plate switch they hold.
        if self.barrier && matches!(job, Job::SnapshotGet(_)) {
            self.held.push((job, title, author, work));
            return;
        }
        if replaces_document(&job) {
            if !counted {
                self.replacing.fetch_add(1, Ordering::AcqRel);
            }
            if self.barrier {
                self.held.push((job, title, author, work));
                return;
            }
        }
        let load = loads(&job);
        let loading = load.is_some();
        // a load's steps and cancel are the view's progress card's, not the job strip line's
        let handle = title.map(|title| {
            let spec = JobSpec::new(title).machine(HERE);
            // (a load held for a test or an agent looks again at its cancel)
            (if loading { spec.shown_elsewhere().on_cancel(|| load_hold::HOLD.wake()) } else { spec }).start()
        });
        if let (Some(of), Some(h), Some(call)) = (load, &handle, job_call_id(&job)) {
            // a load still on its way gives way to this one: the bed gets the newest ask (and so
            // does the build of what the last run left on the bed)
            if let Some(old) = self.load.take() {
                jobs::board().cancel(old.job);
            }
            if let Some(recovery) = self.recovery.take() {
                jobs::board().cancel(recovery);
            }
            self.load = Some(Load { call, job: h.id(), of });
            crate::live_slice::loading(call);
        }
        if let Some(h) = &handle {
            if let Some(copy) = retry_copy(&job) {
                self.retry.insert(h.id(), (copy, author));
            }
            if let Some(id) = job_call_id(&job) {
                self.call_jobs.insert(id, h.id());
            }
            // (a load is not the plate on the bed rebuilding: its card says how it goes)
            if builds_model(&job) && !loading {
                self.build_jobs.push(h.id());
            }
        }
        // Jobs the board no longer holds (out of its history) take their retries with them.
        let held: Vec<JobId> = jobs::snapshot().iter().map(|j| j.id).collect();
        self.retry.retain(|id, _| held.contains(id));
        self.call_jobs.retain(|_, id| held.contains(id));
        self.build_jobs.retain(|id| held.contains(id));
        self.queue_with(job, handle, author, work);
    }

    fn queue_with(&mut self, job: Job, handle: Option<JobHandle>, author: Author, work: Option<crate::journal::Work>) {
        if let Some(h) = &handle {
            let mut words = self.words.lock().unwrap();
            h.stage(words.waiting(), None, None);
            words.queued.push(h.reporter());
        }
        let built = builds_model(&job);
        self.building += usize::from(built);
        BUILDS.fetch_add(usize::from(built), Ordering::AcqRel);
        let hold = shapes_model(&job).then(|| SliceHold::take(&self.shape_held, built));
        let class = class_of(&job);
        let ticket = match &job {
            Job::Preview { .. } => self.preview_version.next(),
            Job::SubobjectSplit { .. } => self.subobject_version.next(),
            Job::PrintSetup { .. } => self.setup_version.next(),
            Job::OverhangList { .. } => self.overhang_list_version.next(),
            Job::Fit { .. } => self.fit_version.next(),
            _ => Ticket::none(),
        };
        let quitting = left_at_quit(&job).then(|| self.quitting.clone());
        let keeping = (!left_at_quit(&job) && !stale_at_quit(&job)).then(|| {
            self.keeping.fetch_add(1, Ordering::AcqRel);
            Keeping(self.keeping.clone())
        });
        let replacing = replaces_document(&job);
        self.strand.submit(class, ticket.clone(), move |state| {
            let _hold = hold;
            // (ends after the job's save: a quit that reads none kept reads the plate saved)
            let _keeping = keeping;
            if quitting.is_some_and(|q| q.load(Ordering::Acquire)) {
                if let Some(h) = handle {
                    h.cancelled();
                }
            } else {
                let owed = Owed::of(&job);
                state.journal.clone().during(work, || run_answering(state, owed, |state| state.run((job, handle, author), ticket)));
            }
            state.switched_now.store(state.session.as_ref().map_or(0, |s| s.switched), Ordering::Release);
            if replacing {
                state.replacing.fetch_sub(1, Ordering::AcqRel);
            }
        }).detach();
    }

    /// The electronics host is busy (a command waiting or a step running), so a job that can
    /// replace the bed document waits behind its last documents; normally one frame.
    pub fn hold_document_changes(&mut self, held: bool) {
        self.barrier = held;
        if !held {
            for (job, title, author, work) in std::mem::take(&mut self.held) {
                self.queue_inner(job, title, author, true, work);
            }
        }
    }

    /// A job that can replace the bed document is held (`hold_document_changes`).
    pub fn document_waits(&self) -> bool {
        !self.held.is_empty()
    }

    /// No job that can replace the bed document is held, queued or running, and the worker's
    /// bed is `bed`: the electronics host may take edits.
    pub fn document_settled(&self, bed: u64) -> bool {
        self.replacing.load(Ordering::Acquire) == 0 && self.switched_now.load(Ordering::Acquire) == bed
    }

    /// Queue a failed job again (the job strip's Retry). False when it cannot be retried.
    pub fn retry(&mut self, job: JobId) -> bool {
        let Some((copy, author)) = self.retry.remove(&job) else { return false };
        let id = self.reserve_call_id();
        let copy = match copy {
            Job::Call { tool, args, .. } => Job::Call { id, tool, args },
            Job::Open { path, name, .. } => Job::Open { id, path, name },
            Job::ImportFile { path, new_plate, .. } => Job::ImportFile { id, path, new_plate },
            Job::AddScripts { paths, .. } => Job::AddScripts { id, paths },
            other => other,
        };
        self.queue_as(copy, author);
        true
    }

    /// The jobs that build the model, oldest first (see `build_jobs`).
    pub fn build_jobs(&self) -> &[JobId] {
        &self.build_jobs
    }

    /// The job strip's job for call `id`, while the board holds it.
    pub fn call_job(&self, id: u64) -> Option<JobId> {
        self.call_jobs.get(&id).copied()
    }

    /// The newest load asked for (it may have ended): the view's progress card follows it.
    pub fn load(&self) -> Option<&Load> {
        self.load.as_ref()
    }

    /// The headset view is up: plates go to it from now on.
    pub fn set_xr(&mut self, active: bool) {
        if active && !self.xr {
            self.xr = true;
            self.queue(Job::ServeXr);
        }
    }

    /// Queue a chat or remote job with its original caller, including after a held gesture.
    pub fn chat_call_as(&mut self, id: u64, tool: &str, args: Value, work: crate::journal::Work) {
        let author = model_author(work.by);
        let title = authored_title(tool_title(tool), author);
        self.queue_inner(tool_job(id, tool, args), Some(title), author, false, Some(work));
    }

    /// Queue a tool call from the app. Its answer comes back as `HostAction::Done` with this id.
    pub fn call(&mut self, tool: &str, args: Value) -> u64 {
        let id = self.reserve_call_id();
        self.queue(tool_job(id, tool, args));
        id
    }

    /// A tool invoked from Fab's own panels, such as a fix the person ticked.
    pub fn call_as_person(&mut self, tool: &str, args: Value) -> u64 {
        let id = self.reserve_call_id();
        let work = self.plate_journal.as_ref().map(|plate| crate::journal::PersonReply::begin(plate, tool, args.clone()));
        if let Some(reply) = work.as_ref().and_then(|work| work.person.as_ref()) {
            self.person_calls.retain(|pending| pending.strong_count() != 0);
            self.person_calls.push(Arc::downgrade(reply));
        }
        let job = tool_job(id, tool, args);
        let title = job_title(&job);
        self.queue_inner(job, title, Author::Person, false, work);
        id
    }

    /// The last save has answered. Reads whose results will never be delivered
    /// close before the app asks its writers whether they can exit.
    pub(crate) fn cancel_unanswered(&mut self) {
        for pending in self.person_calls.drain(..).filter_map(|weak| weak.upgrade()) {
            pending.receive(false, "cancelled");
        }
    }

    pub fn receive_done(&mut self, done: &Done) {
        self.plate_journal.clone_from(&done.status.journal);
        if let Some(person) = &done.person { person.receive(done.ok, &done.text); }
    }

    /// App-owned read tools use the same id space without queuing model work.
    pub fn reserve_call_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn encode_sheets(&mut self, id: u64, frames: review::Frames, made: bool) {
        self.queue(Job::EncodeSheets { id, frames, made });
    }

    pub fn print_setup(&mut self, seq: u64, setup: crate::print::CheckSetup) {
        self.queue(Job::PrintSetup { seq, setup });
    }

    /// A picture painter ended ([`HostAction::Painted`]): the list takes the picture, the next is painted.
    pub fn painted(&mut self, painted: crate::plate_paint::Painted) {
        self.queue(Job::Painted(painted));
    }

    /// The bends of the plate are measured ([`HostAction::BendsMeasured`]): one that failed goes
    /// on its report.
    pub fn bends_measured(&mut self, content: [u8; 32]) {
        self.queue(Job::BendsMeasured(content));
    }

    /// A field a part asked for, solved (from `HostAction::Solved`).
    pub fn solved(&mut self, solved: Box<Solved>) {
        self.queue(Job::Solved(solved));
    }

    /// Set the language's host inputs and libraries and rebuild the scripts that read them.
    pub fn set_env(&mut self, bed: u64, generation: u64, env: ScriptEnv) {
        self.queue(Job::SetEnv { bed, generation, env });
    }

    /// One queue push, no wait; queued documents for one bed collapse to the newest.
    pub fn set_docs(&mut self, bed: u64, plate: Option<String>, write: DocsWrite) {
        let DocsWrite { docs, assets, bases } = write;
        self.docs_seq += 1;
        let seq = self.docs_seq;
        self.docs_newest.lock().unwrap().insert(bed, seq);
        self.queue(Job::Docs { bed, plate, seq, docs, assets, bases, asked: std::time::Instant::now() });
    }

    /// The co-simulated chips' EEPROMs of bed `bed`'s runs; one queue push, no wait.
    pub fn set_memory(&mut self, bed: u64, memory: Arc<fab_model::ElecMemory>) {
        self.queue(Job::Memory { bed, memory });
    }

    /// A grown part's newest shape (from `HostAction::Grown`).
    pub fn grown(&mut self, shown: Box<crate::grow_live::Shown>) {
        self.queue(Job::Grown(shown));
    }

    /// What a grown part settled at (from `HostAction::GrownSettled`).
    pub fn grown_settled(&mut self, settled: Box<crate::grow_live::Settled>) {
        self.queue(Job::GrownSettled(settled));
    }

    /// A part's transferred clay, replayed (from `HostAction::ClayTier3Ready`).
    pub fn clay_tier3_ready(&mut self, ready: ClayTier3) {
        let ClayTier3 { part_object, tier2_shape_key, refined } = ready;
        self.queue(Job::ClayTier3Ready { part_object, tier2_shape_key, refined });
    }

    /// Switch `object`'s clay to `pitch_mm` with its log replayed on the views' GPU: the replay
    /// is planned off the UI thread and comes back as `HostAction::ClayPitchPlanned`, or
    /// `HostAction::ClayPitchCpu` when the model is to bake the log itself.
    pub fn clay_pitch_plan(&mut self, bed: u64, object: String, pitch_mm: f32) {
        self.queue(Job::ClayPitchPlan { bed, object, pitch_mm });
    }

    /// The pitch switch whose replay the GPU finished (`fab::viewport::clay::ClayPitchAction::Ready`),
    /// as one undo step; the answer comes back as `HostAction::Done`.
    pub fn clay_pitch_ready(&mut self, bed: u64, ready: fab::viewport::clay::ClayPitchReady) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::ClayPitchReady { id, bed, ready });
        id
    }

    /// The plate's grown patterns reached the steps they print at.
    pub fn patterns_grown(&mut self) {
        self.queue(Job::PatternsGrown);
    }

    /// The print colours' material colours and job tools (the colour mapping changed).
    pub fn mapped(&mut self, mapped: Arc<fab_model::eval::Mapped>) {
        self.queue(Job::Mapped(mapped));
    }

    pub fn colour_mode(&mut self, mode: fab_plate::ColourMode, linked: bool) {
        self.queue(Job::ColourMode(mode, linked));
    }

    pub fn test_mode(&mut self, on: bool) {
        self.queue(Job::TestMode(on));
    }

    pub fn overlay(&mut self, overlay: SurfaceOverlay) {
        self.queue(Job::Overlay(overlay));
    }

    /// The chord exact parts are shown at (mm): their display meshes, no build.
    pub fn exact_detail(&mut self, chord: f64) {
        self.queue(Job::ExactDetail(chord));
    }

    /// Mesh the field parts too (Mesh shading) or not.
    pub fn modelling(&mut self, mode: fab_model::Modelling) {
        self.queue(Job::Modelling(mode));
    }

    /// Enable (Print mode) or freeze (Design mode) dynamic auto-arrangement of unplaced parts.
    pub fn auto_arrange(&mut self, on: bool) {
        self.queue(Job::AutoArrange(on));
    }

    pub fn mesh_fields(&mut self, on: bool) {
        self.queue(Job::MeshFields(on));
    }

    /// Move parts on the plate as one undo step; the answer comes back as `HostAction::Done`.
    pub fn place(&mut self, moves: Vec<fab_ai::PartMove>) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Place { id, moves });
        id
    }

    pub fn import_file(&mut self, path: PathBuf, new_plate: bool) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::ImportFile { id, path, new_plate });
        id
    }

    pub fn make_calibration(&mut self, step: fab_calibrate::Step, setup: crate::print::CheckSetup, colour: [f32; 4]) {
        self.queue(Job::MakeCalibration { step, setup, colour });
    }

    pub fn calibration(&mut self, coupon: Arc<fab_calibrate::Coupon>, colour: [f32; 4]) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Calibration { id, coupon, colour });
        id
    }

    pub fn open(&mut self, path: PathBuf, name: Option<String>) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Open { id, path, name });
        id
    }

    /// The viewport's settled frame: saved as the project's picture. It replaces a frame
    /// still waiting, so one job and one frame wait however many frames settle while the
    /// worker is busy (a slice redraws and settles the view hundreds of times, and a job
    /// per frame held every frame's pixels until the worker came to it).
    pub fn thumbnail(&mut self, frame: &fab::api::ViewportFrame, demo: Option<&'static str>) {
        let mut slot = self.thumbnail.lock().unwrap();
        let waiting = slot.take();
        let queued = waiting.is_some();
        let demo = demo.or(waiting.and_then(|w| w.demo));
        *slot = Some(ThumbnailFrame { width: frame.width, height: frame.height, rgba: frame.rgba.clone(), demo });
        drop(slot);
        if !queued {
            self.queue(Job::Thumbnail(self.thumbnail.clone()));
        }
    }

    /// Put plate `id` on the bed as it was left (the plate on the bed keeps its edits).
    pub fn open_plate(&mut self, id: String) -> u64 {
        self.plate_call("open", &id, None)
    }

    pub(super) fn snapshot_request(&mut self, request: crate::snapshot_service::Request) {
        use crate::snapshot_service::Request;
        match request {
            Request::Get(reply) => self.queue(Job::SnapshotGet(reply)),
            Request::Open(reply, bytes) => {
                let id = self.reserve_call_id();
                self.queue(Job::SnapshotOpen { id, reply, bytes });
            }
        }
    }

    /// `fab.plates` `action` on plate `id` (`name`: rename's new name).
    pub fn plate_call(&mut self, action: &str, id: &str, name: Option<&str>) -> u64 {
        let mut args = vec![("action".to_string(), Value::Str(action.to_string())), ("id".to_string(), Value::Str(id.to_string()))];
        if let Some(name) = name {
            args.push(("name".to_string(), Value::Str(name.to_string())));
        }
        self.call_as_person("plates", Value::Obj(args.into_iter().collect()))
    }

    /// Move plate `plate`'s files and working copy to the trash.
    pub fn delete_plate(&mut self, plate: String) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::DeletePlate { id, plate });
        id
    }

    /// Read the plate's file again.
    pub fn reload(&mut self) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Reload { id });
        id
    }

    /// Show a demo plate as it ships.
    pub fn demo(&mut self, demo: &'static crate::demo_part::Demo) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::Demo { id, demo });
        id
    }

    /// The completed image request has a chat call id for an agent and none for the Parts panel.
    pub fn import_mesh(&mut self, id: u64, made: crate::img2mesh::Made, work: Option<crate::journal::Work>) {
        let author = work.as_ref().map_or(Author::Person, |w| model_author(w.by));
        let job = Job::ImportMesh { id, made: Box::new(made), render: work.is_some() };
        let title = job_title(&job).map(|title| authored_title(title, author));
        self.queue_inner(job, title, author, false, work);
    }

    pub fn make_printable(&mut self, object: &str) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::MakePrintable { id, object: object.into(), opts: Value::Obj(Vec::new()), render: false });
        id
    }

    /// Place object script files on the plate, arranged, as one undo step.
    pub fn add_scripts(&mut self, paths: Vec<PathBuf>) -> u64 {
        let id = self.reserve_call_id();
        self.queue(Job::AddScripts { id, paths });
        id
    }
}

/// Execute a direct-manipulation Face Gizmo edit (`Extrude`, `Move`, `Rotate`, or `Scale`) on
/// picked face(s) of `object` as one undoable `Session::commit`.
fn execute_face_transform(
    session: &mut Session,
    object: &str,
    picks: &[String],
    label: &str,
    origin_plate: [f64; 3],
    frame_plate: [[f64; 3]; 3],
    op: fab::api::FaceTransformOp,
) -> fab_ai::Reply {
    use fab::api::FaceTransformOp;
    use fab_model::params::{xf_dir, xf_point};
    use fab_model::sketch::SketchFaceOp;

    if let FaceTransformOp::Extrude { by } = op {
        if by.abs() <= 1e-4 {
            return failed("extrude distance is zero".into());
        }
        // On a face created by a boolean subtract (`op2.right`), grow/shrink the subtracted
        // operand directly before subtraction so no coplanar seam edge or floating outline remains.
        if let Ok(Some(changes)) = session.extrude_subtracted_face_changes(picks, by) {
            let reply = session.commit("extrude face", changes);
            if reply.ok {
                return reply;
            }
        }
        let plan = match session.extrude_face_plan(picks) {
            Ok(p) => p,
            Err(e) => return failed(e),
        };
        let clamped = by.clamp(plan.min, plan.max);
        return session.commit("extrude face", plan.template.changes(clamped));
    }

    // Look up the part's exact plate-to-model matrix (`model_from_printer`) and link state.
    let (mfp, part_is_linked) = {
        let Some(ev) = session.last.as_ref() else {
            return failed("plate is not built yet".into());
        };
        let Some(idx) = ev.plate.placed_parts().position(|p| p.object == object) else {
            return failed(format!("part `{object}` is no longer on the plate"));
        };
        let linked = ev.plate.placed_part(idx).is_some_and(|p| p.link.is_some());
        let mfp = ev
            .placed_frame(idx)
            .and_then(crate::paint_edit::inverse)
            .unwrap_or([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);
        (mfp, linked)
    };

    let det3 = |m: &[[f64; 4]; 3]| -> f64 {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let unit3 = |v: [f64; 3]| -> [f64; 3] {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if l > 1e-12 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 1.0, 0.0] }
    };
    let dot3 = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let det_sign = if det3(&mfp) < 0.0 { -1.0 } else { 1.0 };

    // Convert plate coordinates -> sketch-local plate coordinates via model_from_printer
    // followed by canonical model (x, y, z) -> plate (x, -z, y).
    let to_sketch_pt = |p: [f64; 3]| -> [f64; 3] {
        let m = xf_point(&mfp, p);
        [m[0], -m[2], m[1]]
    };
    let to_sketch_dir = |d: [f64; 3]| -> [f64; 3] {
        let m = xf_dir(&mfp, d);
        [m[0], -m[2], m[1]]
    };

    let try_brep = |session: &mut Session| -> fab_ai::Reply {
        let origin_m = xf_point(&mfp, origin_plate);
        let u_m = unit3(xf_dir(&mfp, frame_plate[0]));
        let v_m = unit3(xf_dir(&mfp, frame_plate[1]));
        let (translate, axis, angle_deg, scale) = match op {
            FaceTransformOp::Move { delta } => (xf_dir(&mfp, delta), [0.0, 1.0, 0.0], 0.0, [1.0, 1.0]),
            FaceTransformOp::Rotate { axis, deg } => ([0.0; 3], unit3(xf_dir(&mfp, axis)), deg * det_sign, [1.0, 1.0]),
            FaceTransformOp::Scale { factors } => ([0.0; 3], [0.0, 1.0, 0.0], 0.0, factors),
            FaceTransformOp::Extrude { .. } => unreachable!(),
        };
        match session.transform_face_changes(picks, translate, origin_m, axis, angle_deg, scale, u_m, v_m) {
            Ok(changes) => session.commit("transform face", changes),
            Err(e) => failed(e),
        }
    };

    let sketch_info = if !part_is_linked {
        let cap_label = label.ends_with(".top")
            || label.ends_with(".bottom")
            || label.ends_with(".start")
            || label.ends_with(".end");
        if cap_label {
            fab_model::program::split_id(object)
                .and_then(|(inst, solid)| {
                    let c = session.compiled.as_ref()?;
                    let (solid_name, has_post) = crate::plate_edit::sketch_solid_info(c, inst, solid)?;
                    Some((inst.to_string(), solid_name, has_post))
                })
        } else {
            None
        }
    } else {
        None
    };

    let try_sketch_cap = |session: &mut Session, inst: &str, solid_name: &str| -> fab_ai::Reply {
        let Some(c) = session.compiled.as_ref() else {
            return failed("program is not compiled".into());
        };
        let origin_s = to_sketch_pt(origin_plate);
        let frame_s = [
            unit3(to_sketch_dir(frame_plate[0])),
            unit3(to_sketch_dir(frame_plate[1])),
            unit3(to_sketch_dir(frame_plate[2])),
        ];
        let sk_op = match op {
            FaceTransformOp::Move { delta } => SketchFaceOp::Move { delta: to_sketch_dir(delta) },
            FaceTransformOp::Rotate { axis, deg } => SketchFaceOp::Rotate {
                axis: unit3(to_sketch_dir(axis)),
                deg: deg * det_sign,
            },
            FaceTransformOp::Scale { factors } => SketchFaceOp::Scale { factors },
            FaceTransformOp::Extrude { .. } => unreachable!(),
        };
        match crate::plate_edit::face_cap_edits(c, inst, solid_name, origin_s, frame_s, sk_op) {
            Ok(changes) => session.commit("transform face", changes),
            Err(e) => failed(e),
        }
    };

    // Route between parametric sketch cap transform and direct B-rep face transform:
    // - Plain sketch cap (no post-ops): sketch cap transform keeps splines & loft fully editable.
    // - Sketch cap with post-ops (e.g. per-edge fillets): normal move & 3D tilt prefer direct
    //   B-rep `transform_face` first so tangent blends follow automatically; twist / scale /
    //   sideways shear try sketch loft conversion (rewriting cap names) first, then B-rep.
    // - General exact B-rep faces (boxes, cylinders, booleans, pulled bosses, side walls):
    //   direct B-rep `transform_face`, falling back to `pull_plan` for normal moves on curved faces.
    if let Some((inst, solid_name, has_post)) = sketch_info {
        let prefer_brep = has_post
            && match op {
                FaceTransformOp::Move { delta } => {
                    let n = frame_plate[2];
                    let dn = dot3(delta, n);
                    let side = [delta[0] - n[0] * dn, delta[1] - n[1] * dn, delta[2] - n[2] * dn];
                    dn.abs() > 1e-4 && dot3(side, side).sqrt() < 1e-3
                }
                FaceTransformOp::Rotate { axis, .. } => dot3(axis, frame_plate[2]).abs() < 0.99,
                FaceTransformOp::Scale { .. } | FaceTransformOp::Extrude { .. } => false,
            };
        if prefer_brep {
            let r = try_brep(session);
            if r.ok {
                return r;
            }
            let fallback = try_sketch_cap(session, &inst, &solid_name);
            return if fallback.ok { fallback } else { r };
        }
        let r = try_sketch_cap(session, &inst, &solid_name);
        if r.ok {
            return r;
        }
        let fallback = try_brep(session);
        return if fallback.ok { fallback } else { r };
    }

    let r = try_brep(session);
    if r.ok {
        return r;
    }
    if let FaceTransformOp::Move { delta } = op {
        let by = dot3(delta, frame_plate[2]);
        if by.abs() > 1e-4 {
            if let Ok(plan) = session.pull_plan(picks) {
                let clamped = by.clamp(plan.min, plan.max);
                let pr = session.commit("move face", plan.template.changes(clamped));
                if pr.ok {
                    return pr;
                }
            }
        }
    }
    r
}


#[cfg(test)]
#[path = "model_host_measurement_tests.rs"]
mod measurement_tests;

#[cfg(test)]
#[path = "model_host_worker_words_tests.rs"]
mod worker_words_tests;

#[cfg(test)]
#[path = "model_host_scene_tests.rs"]
mod scene_tests;

/// The script errors a test files, as the error log hears them: the error hook is the process's
/// and tests run side by side, so each hears only what its own thread files (a plate's scripts
/// run on the thread that opens it). Every test that listens sets the same hook.
#[cfg(test)]
#[path = "model_host_filed_tests.rs"]
pub(crate) mod filed;

#[cfg(test)]
#[path = "model_host_plate_list_tests.rs"]
mod plate_list_tests;

#[cfg(test)]
#[path = "model_host_tests.rs"]
mod person_first;

#[cfg(test)]
#[path = "model_host_load_hold_tests.rs"]
mod load_hold_tests;

#[cfg(test)]
#[path = "journal/model_session_test.rs"]
mod journal_session;
