//! Fab's electronics host: mechanics, the plate, the bed, item states and the live bench.
//! The shared engine loop is [`Driver`].
//! The mechanics bridge runs on the pool per committed design change (never the preview):
//! O(parts + drills + keepouts + port vertices), latest wins. The UI makes O(boards) hash compares
//! and one new script env when a board input moved, including additions and removals.
//! Item states: nothing per frame when nothing changed; per change O(texels lit before + after
//! + the items the findings and selection name), plus O(board items) while a net is emphasised.
//! One partial texture upload on the next draw.
//! Schematic states cost the same, with net scans over circuit items, plus O(units) pointer
//! compares per snapshot and O(circuit items) per committed circuit change on the strand.
//! Case checks: on the pool per plate rebuild, O(case triangles + bodies + port rays) per board;
//! on the UI, one message and one mailbox push per board.
//! Each shown snapshot hands every live board and its fills to the shared board drawing
//! (`BoardDraws`), which the board panes, the plate's board faces and the 3D view read: O(units)
//! `Arc` compares per change; an unchanged board costs nothing more.
//! Before this host starts, the model's scripts read the same boards through [`script_env`]:
//! registered when the model starts (the kinds' names), each board built at a script's first read.
//! The engine is the bed's: it loads the bed plate's electronics documents (an empty design, no
//! board, for a plate without any), a step that changed their text hands the plate the electronics
//! documents and the versions they may replace (Arc clones, then one queue push). The plate
//! keeps its other files. A bed status compares O(files x versions), bytes only when the Arcs
//! differ; electronics changed outside the engine restart it once its strand is idle. Another
//! document on the bed also drops the engine and loads that one's (O(units) releases on the UI,
//! the load on the strand). While the bed is changing, edits are not taken.
//! The live bench (SimHost) runs only while something wants a run (the transport or a shown scope; later a Bench
//! tab, the Traces dock, a check that needs a run or an AI ask). Before that the host has no
//! bench: no lowering, no solver thread, nothing per frame beyond one scan of each action batch
//! for wants (O(actions)). While wanted: one `frame` per draw (its rows' upload; solving runs on
//! its own thread, lowering on the pool, so the first frames show no values yet, never a wait).
//! When the last want goes, the bench pauses and the views' live rows clear.
//! A made run follows the chosen bench. A change of bench or its evaluation gives the host
//! its new scope, recording length and stimulus for the next lowering.

use fab::api::NoticeView;
use fab_elec_board::{Board, BoardOp, CarriedKeepout, Item, ItemKind, PortRoom, ZoneFill};
use fab_elec_core::{BoardId, CompRef, FeatureRef, ItemId, Sel, Xform3, P};
use fab_elec_design::{By, Design, DesignOp, FocusKind};
use fab_elec_route::GestureKind;
use fab_elec_host::{CircuitChange, Cmd, Docs, DocSet, Drained, Driver, Engine, Inbox, Outcome};
use fab_elec_host::{step_actions, ProposalAuthor, ProposalChecks, ProposalDoc, ProposalState, ProposalView};
use fab_elec_lang::BenchView;
use fab_elec_mech::bridge::{board_inputs, CaseInputs, LazyBoards};
use fab_elec_mech::scene::{moved_poses, scene_of, ElecScene};
use fab_elec_mech::Pose;
use fab_elec_mech::{board_mech_with, case_checks, case_pipes, case_solids, CheckOpts};
use fab_elec_mech::derived::case_keepout;
use fab_elec_circuit::Violation;
use fab_elec_bench::SimCmd;
use fab_elec_simhost::SimHost;
use fab_elec_view::live::sim::SimAction;
use fab_elec_view::instruments::bench_setup::{BenchCheck, CheckBench};
use fab_elec_view::live::views::{changed_lines, EditOrigin, ElecEditor, ElecOutsideEdit};
use fab_elec_view::{board_rows, board_texels, part_rows, sheet_rows, sheet_texels, with_flash, DesignSnapshot, ElecLive, ItemStates, SheetIndex, StatesOf, ViewAction, ViewState};
use fab_elec_view::board::BoardDraws;
use fab_elec_view::board::tools::Tidying;
use fab_elec_view::board::view::{BoardEditDone, BoardEditPress, FillWaitNotice, StitchPress};
use fab_elec_view::req_list::{AddRefused, ReqAction, ReqDraft, ReqForm};
use crate::req_draft::{Draft, StageSpec, ARCH_STAGE, PARTS_STAGE, REQ_STAGE, SCHEMATIC_STAGE};
use fab_elec_view::snapshot::ReqSummary;
use fab_elec_view::flow::{initial_outline_mm, next_step, FlowStage, NextStep};
use fab::ui::review_strip::{ReviewAction, ReviewNext};
use fab_model::eval::Evaluated;
use fab_model::program::ScriptEnv;
use makepad_widgets::makepad_platform::thread::{to_ui_oneshot, Class, Strand, Ticket as TaskTicket, TaskHandle, ToUIOneshotReceiver, ToUIReceiver};
use std::sync::mpsc::TryRecvError;
use makepad_widgets::{log, Actions, Cx, Event, WidgetActionCast};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

/// Scope ids start at one; zero belongs only to the workspace transport.
const TRANSPORT_WANT: u64 = 0;

#[path = "elec_scope.rs"]
mod scope;
pub use scope::SCOPE_ACTIONS;

/// The demo design whose boards a script reads before the project's electronics documents load
/// (ELANG, [`script_env`]). The host never loads it: a plate without documents has no board.
pub fn design() -> Design {
    fab_elec_lang::stock::ledctl()
}

/// The model's script env from its start: the enclosure library and the boards of [`design`],
/// each built when a script first reads it (on the model's worker). The host replaces it with
/// the boards of the design it edits once it has built them.
pub fn script_env() -> ScriptEnv {
    LazyBoards::env(Arc::new(LazyBoards::new(design)))
}

/// Each plate's script env, from its electronics documents (`fab_ai::Session::env_for`): the
/// boards its case scripts read are its own. One env per documents and assets (the same two
/// `Arc`s give the same env, so a plate switched back to shows its build again); a plate without documents
/// takes the shared one, [`script_env`]'s stock boards. While the electronics host edits the bed
/// plate, the model reads that plate's boards through the env the host hands over instead
/// (`ModelHost::set_env`). Making an env evaluates nothing: a script's first board read
/// evaluates the documents, on the model's worker.
type DocEnv = (Weak<fab_model::Docs>, Weak<fab_model::ElecAssets>, ScriptEnv);

fn doc_envs() -> &'static (ScriptEnv, std::sync::Mutex<Vec<DocEnv>>) {
    static ENVS: std::sync::OnceLock<(ScriptEnv, std::sync::Mutex<Vec<DocEnv>>)> = std::sync::OnceLock::new();
    ENVS.get_or_init(|| (script_env(), Default::default()))
}

/// The env of a plate without electronics documents ([`doc_env`]): one env for the process.
pub fn shared_env() -> ScriptEnv {
    doc_envs().0.clone()
}

/// The env a plate with `docs` and `assets` builds with: O(plates kept) for the pointer lookup,
/// plus O(documents + assets) map copies for a new env (text and bytes stay shared). The boards
/// build when a script first reads them. Documents that do not evaluate serve no board, none of
/// the stock catalogue's either: each read is refused, naming the document and why.
pub fn doc_env(docs: &Arc<fab_model::Docs>, assets: &Arc<fab_model::ElecAssets>) -> ScriptEnv {
    if docs.is_empty() {
        return shared_env();
    }
    let mut made = doc_envs().1.lock().unwrap_or_else(|e| e.into_inner());
    made.retain(|(of, data, _)| of.strong_count() > 0 && data.strong_count() > 0);
    if let Some((_, _, env)) = made.iter().find(|(of, data, _)| {
        std::ptr::eq(of.as_ptr(), Arc::as_ptr(docs)) && std::ptr::eq(data.as_ptr(), Arc::as_ptr(assets))
    }) {
        return env.clone();
    }
    let texts: fab_model::Docs = (**docs).clone();
    let bytes: fab_model::ElecAssets = (**assets).clone();
    let env = LazyBoards::env(Arc::new(LazyBoards::fallible(move || docs_design(&texts, &bytes, crate::part_models::library().as_deref()))));
    made.push((Arc::downgrade(docs), Arc::downgrade(assets), env.clone()));
    env
}

/// A plate's documents as a project, with the one system document the language's
/// `Sources::ensure_system` keeps: an empty one is reused (or renamed to `SYSTEM_DOC`), else one
/// is added; while it is empty it is no file (`Docs::texts`). The names that are no electronics
/// document's are the error, with why.
fn plate_sources(texts: &fab_model::Docs) -> (fab_elec_lang::Sources, Vec<(String, String)>) {
    let mut sources = fab_elec_lang::Sources::new();
    let mut refused = Vec::new();
    for (name, text) in texts {
        if let Err(diag) = sources.add(name.clone(), text.clone()) {
            refused.push((name.clone(), diag.message));
        }
    }
    sources.ensure_system().expect("a project without a system document takes SYSTEM_DOC");
    (sources, refused)
}

/// Registers the plate's asset names with `sources`, so a part whose body mesh names one
/// evaluates. O(assets) name clones; no bytes are read.
fn add_asset_names(sources: &mut fab_elec_lang::Sources, assets: &fab_model::ElecAssets) {
    for name in assets.keys() {
        sources.add_asset(name.clone());
    }
}

/// The process mesh cache's key of each of the plate's assets, by name ([`Design::resolve_meshes`]):
/// every asset hashed (O(bytes), about 2 ms per 0.7 MB) and put into the cache, where each
/// distinct asset parses once. Invalid meshes log once per key and keep the plan box.
fn asset_keys(assets: &fab_model::ElecAssets) -> BTreeMap<String, String> {
    let mut keys = BTreeMap::new();
    for (name, bytes) in assets {
        let hash = makepad_core_util::sha256::sha256_hex(bytes);
        let key = format!("asset:{hash}/{name}");
        // A failed put keeps its key too: the cache holds the failure, so the readers fall back
        // to the plan box and a project-relative name never reaches the working directory.
        keys.insert(name.clone(), key.clone());
        if let Err(issue) = fab_elec_import::cache::MeshCache::shared().put(&key, bytes) {
            static WARNED: std::sync::OnceLock<std::sync::Mutex<HashSet<String>>> = std::sync::OnceLock::new();
            let first = WARNED.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).insert(key);
            if first {
                log!("fab: the plate's electronics asset {name} is not a body mesh: {issue}; using its plan box");
            }
        }
    }
    keys
}

/// The models the person's part library holds that a plate's documents may name without the
/// plate holding them: each by its project path (`parts/lcsc/C2040.glb`) with the key its bodies
/// resolve to, the library file's path, which the process mesh cache reads when a body is first
/// drawn or checked. The plate's own files come first, so their names are left out.
/// Cost: [`fab_elec_import::library::Library::meshes`], one directory read and a stat per entry, on
/// the caller's worker; no model is read here.
fn library_meshes(part_library: Option<&std::path::Path>, assets: &fab_model::ElecAssets) -> BTreeMap<String, String> {
    use fab_elec_import::library::Source;
    let Some(root) = part_library else { return BTreeMap::new() };
    // EasyEDA off: its models are not used, though the library keeps them (3D model sources).
    if !crate::part_models::source_on(fab::model_sources::ModelSource::EasyEda) {
        return BTreeMap::new();
    }
    let source = fab_elec_import::easyeda::Lcsc;
    let meshes: BTreeMap<String, String> = fab_elec_import::library::Library::new(root).meshes(&source).into_iter().filter_map(|(number, mesh)| {
        let name = format!("parts/{}/{number}.glb", source.folder());
        if assets.contains_key(&name) {
            return None;
        }
        Some((name, mesh.to_str()?.to_string()))
    }).collect();
    // Where each came from, for the part cards (one lock; notes already kept change nothing).
    fab_elec_parts::model_board::note_all(meshes.iter()
        .map(|(name, key)| (crate::part_models::easyeda_note(name), Some(key.clone()))).collect());
    meshes
}

/// The design a plate's electronics documents and assets hold, or the first document problem. A
/// body's mesh is the plate's file, else the part library's model ([`library_meshes`]), else
/// the placeholder. All assets are registered and hashed on this worker, once per env evaluation
/// ([`asset_keys`]).
pub(crate) fn docs_design(texts: &fab_model::Docs, assets: &fab_model::ElecAssets, part_library: Option<&std::path::Path>) -> Result<Design, String> {
    let (mut sources, refused) = plate_sources(texts);
    if let Some((name, message)) = refused.first() {
        let why = format!("the plate's electronics document {name} is not one: {message}");
        log!("fab: {why}");
        return Err(why);
    }
    add_asset_names(&mut sources, assets);
    let library = library_meshes(part_library, assets);
    sources.set_library(library.keys().cloned().collect());
    fab_elec_lang::evaluate(&sources, &fab_elec_lang::std_libs()).map(|mut evaluated| {
        if !assets.is_empty() {
            evaluated.design.resolve_meshes(&asset_keys(assets));
        }
        evaluated.design.resolve_meshes(&library);
        evaluated.design
    }).map_err(|diags| {
        let first = diags.first();
        let at = first.and_then(|d| d.sel.iter().find_map(|s| match s {
            fab_elec_core::Sel::Source { doc, start, .. } => {
                let name = &sources.doc(*doc)?.name;
                Some(match sources.line_col(*doc, *start) {
                    Some((line, col)) => format!("{name}:{line}:{col}"),
                    None => name.clone(),
                })
            }
            _ => None,
        }));
        let message = first.map_or("no design", |d| d.message.as_str());
        let more = if diags.len() > 1 { format!(" ({} problems)", diags.len()) } else { String::new() };
        let why = match at {
            Some(at) => format!("the plate's electronics document {at} does not evaluate: {message}{more}"),
            None => format!("the plate's electronics documents do not evaluate: {message}{more}"),
        };
        log!("fab: {why}");
        why
    })
}

/// Answer the AI from the same plate documents and assets its case scripts read.
/// Each call builds the design from the documents, then costs O(parts + ports + holes + outline
/// points) for the board summary. The app runs this on the pool; there is no work per frame.
pub fn board_answer(docs: &fab_model::Docs, assets: &fab_model::ElecAssets, board: Option<&str>, only: Option<&str>) -> Result<String, String> {
    if docs.is_empty() {
        return Err("This plate has no board: it has no electronics documents.".into());
    }
    let design = docs_design(docs, assets, crate::part_models::library().as_deref())?;
    fab_elec_mech::read::board_read(&design, board, only)
}

/// `fab.align`: the plate's board fitted onto a printed part's bosses, hole by hole, with the
/// edits that write its mount ([`fab_elec_mech::align_answer`]). Read only.
pub fn align_answer(docs: &fab_model::Docs, assets: &fab_model::ElecAssets, ev: &fab_model::eval::Evaluated,
    script_of: &dyn Fn(&str) -> Option<(String, String)>, board: Option<&str>, part: Option<&str>) -> Result<String, String> {
    if docs.is_empty() {
        return Err("This plate has no board: it has no electronics documents.".into());
    }
    let design = docs_design(docs, assets, crate::part_models::library().as_deref())?;
    fab_elec_mech::align_answer::align_answer(&design, ev, script_of, board, part)
}

/// The bed's electronics documents (names `DocKind::of_name` knows), the part the engine owns.
/// Cost: O(files), Arc clones.
pub(crate) fn electronics(docs: &fab_model::Docs) -> fab_model::Docs {
    docs.iter().filter(|(name, _)| fab_elec_lang::DocKind::of_name(name).is_some())
        .map(|(name, text)| (name.clone(), text.clone())).collect()
}

/// The editors whose documents differ between `before` and `now` (a name in either), each once.
/// Cost: O(files) compares; equal `Arc`s compare by pointer.
fn edited_editors(before: &fab_model::Docs, now: &fab_model::Docs) -> Vec<ElecEditor> {
    let mut editors = Vec::new();
    for name in now.keys().chain(before.keys()) {
        if now.get(name) != before.get(name) {
            if let Some(editor) = ElecEditor::of_doc(name).filter(|e| !editors.contains(e)) {
                editors.push(editor);
            }
        }
    }
    editors
}

/// An edit's label when its design shows no change (text no view draws, a comment): the editors.
fn edited_words(editors: &[ElecEditor]) -> String {
    let names: Vec<&str> = editors.iter().map(|e| match e {
        ElecEditor::Schematic => "the schematic's text",
        ElecEditor::Board => "the board's text",
        ElecEditor::Firmware => "the firmware",
        ElecEditor::Bench => "the bench",
    }).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Each firmware document of `now` whose text differs from `before`'s, with its changed lines.
/// Cost: O(lines) of the changed firmware documents.
fn firmware_lines(before: &fab_model::Docs, now: &fab_model::Docs) -> Vec<(String, std::ops::Range<usize>)> {
    now.iter().filter(|(name, _)| fab_elec_lang::DocKind::of_name(name) == Some(fab_elec_lang::DocKind::Firmware))
        .filter(|(name, text)| before.get(*name) != Some(*text))
        .filter_map(|(name, text)| Some((name.clone(), changed_lines(before.get(name).map_or("", |t| t), text)?)))
        .collect()
}

/// The same files with the same text: equal names, and per name the same `Arc` or equal bytes.
/// Cost: O(files) pointer compares; bytes only where the pointers differ.
pub(crate) fn same_files(a: &fab_model::Docs, b: &fab_model::Docs) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|((a_name, a_text), (b_name, b_text))| {
        a_name == b_name && (Arc::ptr_eq(a_text, b_text) || a_text == b_text)
    })
}

/// The bed's files after the engine's write. Documents: the bed's own non-electronics files kept,
/// its electronics documents replaced by `docs`. Assets, three ways against the version the write
/// lands over: each asset the write lists (the bed's bytes, else the write's), each asset another
/// writer added since that version (the engine registers it later), and not one the version
/// listed and the write does not (an undone import's mesh). None when the bed holds none of
/// `bases` (its electronics documents changed, or an asset a version listed went, after the engine
/// last saw them): the write must not land. The assets are None when their names do not change.
/// Cost: O(files x bases + assets x bases), a handful of each; byte Arcs are shared, never copied.
pub(crate) fn merge_files(
    current: &fab_model::Docs, assets: &fab_model::ElecAssets, bases: &[Version], docs: &fab_model::Docs,
    written: &BTreeMap<String, Option<Arc<[u8]>>>,
) -> Option<(fab_model::Docs, Option<fab_model::ElecAssets>)> {
    let now = electronics(current);
    let base = bases.iter().find(|base| same_files(&now, &base.docs) && base.assets.iter().all(|name| assets.contains_key(name)))?;
    let mut all: fab_model::Docs = current.iter().filter(|(name, _)| fab_elec_lang::DocKind::of_name(name).is_none())
        .map(|(name, text)| (name.clone(), text.clone())).collect();
    all.extend(docs.iter().map(|(name, text)| (name.clone(), text.clone())));
    let mut next = fab_model::ElecAssets::new();
    for (name, bytes) in written {
        match assets.get(name).or(bytes.as_ref()) {
            Some(bytes) => {
                next.insert(name.clone(), bytes.clone());
            }
            None => log!("electronics: the engine lists {name}, but neither the plate nor the engine holds its bytes"),
        }
    }
    for (name, bytes) in assets {
        if !written.contains_key(name) && base.assets.binary_search(name).is_err() {
            next.insert(name.clone(), bytes.clone());
        }
    }
    let changed = !next.keys().eq(assets.keys());
    Some((all, changed.then_some(next)))
}

/// A version of the bed's electronics files as the engine loaded or wrote them: its documents and
/// its asset names, in name order.
#[derive(Clone, Debug)]
pub struct Version {
    pub docs: Arc<fab_model::Docs>,
    pub assets: Arc<[String]>,
}

/// The electronics write and the versions it may land over; cloned Arcs, no text or byte copies.
pub struct DocsWrite {
    pub docs: Arc<fab_model::Docs>,
    /// Every asset the engine lists, with the bytes of those its history added (an import, its
    /// redo): the history's own allocations.
    pub assets: Arc<BTreeMap<String, Option<Arc<[u8]>>>>,
    pub bases: Vec<Version>,
}

/// The engine's design and editable documents for a bed. A plate without electronics starts
/// with zero units and no files, ready for its first document. Documents that do not
/// evaluate load as an empty design with their notes, never as the stock ones, so a first edit
/// cannot write stock text over the person's board. A file whose name is no electronics document is not
/// loaded; the bed keeps its other files because the model host's write replaces only electronics
/// documents.
/// The plate's `assets` are registered with the documents, and the design's body meshes read
/// them from the process mesh cache, as the plate's env does ([`docs_design`]); a mesh the plate
/// has no file of is the part library's model when `part_library` holds it ([`library_meshes`]),
/// on the first design, with no step to undo. The returned keys (the plate's, then the library's)
/// let the engine resolve re-evaluated units without hashing the assets again.
/// Cost: one evaluation of the documents, one hash of each asset ([`asset_keys`]) and one listing
/// of the part library, on the strand.
pub(super) fn plate_project(docs: &fab_model::Docs, assets: &fab_model::ElecAssets, part_library: Option<&std::path::Path>)
    -> (Design, Option<Docs>, BTreeMap<String, String>, BTreeMap<String, String>)
{
    let (mut sources, refused) = plate_sources(docs);
    for (name, message) in refused {
        log!("electronics: the plate's file {name} is kept as it is and not loaded: {message}");
    }
    add_asset_names(&mut sources, assets);
    let library = library_meshes(part_library, assets);
    sources.set_library(library.keys().cloned().collect());
    let (mut design, docs) = Docs::load(sources, fab_elec_lang::std_libs());
    let keys = asset_keys(assets);
    design.resolve_meshes(&keys);
    design.resolve_meshes(&library);
    (design, Some(docs), keys, library)
}

/// Fab's own messages on the Driver's channel, ordered with the engine's.
enum FromEngine {
    /// The loaded design's boards, sent before the engines run, so the board pane draws them
    /// at once (without fills); the first snapshot follows with the engines' results.
    Loaded { boards: Vec<Arc<Board>>, doc_load_rev: u64 },
    Case(CaseUpdate),
    FillWait(FillWaitNotice),
    Accepted(String, String),
    /// The plate scene of the live design asked for as `seq` (the loaded design's is 0).
    /// `committed`: built from a design with no preview in it.
    Scene { seq: u64, scene: Arc<ElecScene>, committed: bool },
}

/// The engine calls decision only for an accepted candidate. Forward the ordinary journal
/// unchanged and publish the stage only when the very same ticket commits.
struct StageJournal {
    journal: Option<crate::journal::Electronics>,
    tx: fab_elec_host::HostTx<FromEngine>,
}

type DecisionReply = Box<dyn FnOnce(Result<u64, String>) + Send + Sync>;

impl fab_elec_host::JournalSink for StageJournal {
    fn receive(&self, event: fab_elec_host::JournalEvent<'_>) {
        if let Some(journal) = &self.journal { journal.receive(event); }
    }

    fn gesture(&self, ticket: fab_elec_host::Ticket, name: &str, args: &[(String, String)]) -> Option<DecisionReply> {
        self.journal.as_ref()?.gesture(ticket, name, args)
    }

    fn decision(&self, ticket: fab_elec_host::Ticket, name: &str, args: &[(String, String)]) -> Option<DecisionReply> {
        let journal = self.journal.as_ref().and_then(|j| j.decision(ticket, name, args));
        if name != "elec.step.accept" { return journal; }
        let value = |key| args.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        let (Some(slot), Some(label)) = (value("slot"), value("label")) else { return journal };
        if !matches!(slot.as_str(), "requirements" | "architecture" | "parts" | "schematic") && !slot.starts_with("schematic:") {
            return journal;
        }
        let tx = self.tx.clone();
        Some(Box::new(move |result| {
            if result.is_ok() { tx.send(FromEngine::Accepted(slot, label)); }
            if let Some(reply) = journal { reply(result); }
        }))
    }
}

/// Per board unit of `design`: whether the board has case parts in `ev` (the requirements'
/// `case(u).fits` says "no case" from it, not "fits"), and the case checks of that board against
/// them as Checks rows. A unit with no case gets an empty list, which clears its old findings.
fn case_results(ev: &Evaluated, design: &Design) -> Vec<(BoardId, u64, bool, Vec<Violation>)> {
    design.units.iter().filter_map(|unit| {
        let board = unit.board.as_deref()?;
        let solids = case_solids(ev, &unit.name);
        let findings = if solids.is_empty() {
            Vec::new()
        } else {
            let opts = CheckOpts { pipes: case_pipes(ev, &unit.name), ..CheckOpts::default() };
            case_checks(&board_mech_with(board, &unit.circuit, &board.drills()), &solids, &opts)
                .iter().map(|finding| finding.violation(board)).collect()
        };
        Some((unit.id, board.generation, !solids.is_empty(), findings))
    }).collect()
}

struct CaseKeepouts {
    unit: BoardId,
    generation: u64,
    sets: Vec<(String, Vec<Item>)>,
    rooms: Vec<PortRoom>,
}

/// Fixed records share a set by name. A resolved port key has no slash. Escape leading
/// @ in fixed names so even a fixed name spelling a port's whole key remains distinct.
fn case_set(name: &str, port: Option<&str>) -> String {
    match port {
        Some(key) => format!("@{key}/{name}"),
        None if name.starts_with('@') => format!("@{name}"),
        None => name.into(),
    }
}

/// Build a complete publication per board across printed and excluded parts.
fn case_keepouts(ev: &Evaluated, design: &Design) -> Vec<CaseKeepouts> {
    let records: Vec<&fab_plate::Keepout> = ev.plate.parts.iter().chain(ev.plate.excluded.iter().map(|x| &x.part))
        .flat_map(|part| &part.keepouts).collect();
    design.units.iter().filter_map(|unit| {
        let board = unit.board.as_ref()?;
        Some(board_keepouts(&unit.name, board, records.iter().copied()))
    }).collect()
}

fn board_keepouts<'a>(name: &str, board: &Board, records: impl IntoIterator<Item = &'a fab_plate::Keepout>) -> CaseKeepouts {
    let placed: HashMap<_, _> = board.placed.iter().map(|p| (p.comp, p)).collect();
    let mut sets: BTreeMap<String, Vec<Item>> = BTreeMap::new();
    let mut ports = BTreeMap::new();
    let mut missing = HashSet::new();
    for record in records.into_iter().filter(|record| record.board == name) {
        if record.room && record.feature.is_none() { continue }
        let side = match record.side {
            fab_plate::KeepoutSide::Top => fab_elec_core::Side::Top,
            fab_plate::KeepoutSide::Bottom => fab_elec_core::Side::Bottom,
        };
        let item = case_keepout(&record.name, &record.area, side, record.z);
        let port = record.feature.as_deref().and_then(|key| {
            let port = match fab_elec_mech::keys::feature_of_key(key) {
                Some(FeatureRef::Port(c, index)) if c.board == board.unit => placed.get(&c.comp).map(|&part| (part, index, key)),
                _ => None,
            };
            if port.is_none() && missing.insert((&record.name, key)) {
                // The case was built round a part the board no longer places there: no room
                // to carry, but the solid it printed still stands in the board's space.
                log!("electronics: case record '{}' on '{}' names no placed port '{}': no room is carried for it", record.name, name, key);
            }
            port
        });
        let key = port.map(|(_, _, key)| key);
        let port = port.map(|(part, index, _)| &mut ports.entry((part.comp, index))
            .or_insert_with(|| (part, PortRoom { comp: part.comp, room: None, keepout: None })).1);
        let Item::Keepout(k) = &item else { unreachable!() };
        if record.room {
            if let Some(port) = port { port.room = Some(k.area.clone()); }
            continue;
        }
        let name = case_set(&record.name, key);
        if let Some(port) = port {
            let from = FeatureRef::Panel(format!("{}{name}", fab_elec_host::CASE_KEEPOUT));
            port.keepout = k.z.map(|band| CarriedKeepout { from, area: k.area.clone(), band, side });
        }
        let set = sets.entry(name).or_default();
        if !set.contains(&item) { set.push(item); }
    }
    let rooms = ports.into_values().map(|(p, port)| port.relative_to(p.at)).collect();
    CaseKeepouts { unit: board.unit, generation: board.generation, sets: sets.into_iter().collect(), rooms }
}

/// A case library's own rule, asked about a finished arrangement of a board: the library
/// function a case left as a [`fab_model::eval::LibraryCall`] (the generator's light-pipe plan),
/// loaded into a [`ModuleIsolate`] and called with the arguments the case called it with and the
/// ports of the arrangement. Built on the thread that asks (never the UI thread), once for a job,
/// and dropped with it. Nothing in the route crates knows of it: they get rooms in and give poses out.
pub(crate) struct CasePlan {
    isolate: makepad_model_script::lang::ModuleIsolate,
    call: fab_model::eval::LibraryCall,
}

/// What the rule says of an arrangement: the case's own records for it, in the plate's form, and
/// the groups it would refuse, in the generator's words.
pub(crate) struct PlanAnswer {
    /// Every room and block record, as the case would publish them (kernel units, the board's frame).
    pub keepouts: Vec<fab_plate::Keepout>,
    pub refused: Vec<String>,
    refused_pipes: u32,
    made_pipes: u32,
}

impl CasePlan {
    /// Load the libraries `call` was made from. O(library size), once per job.
    pub(crate) fn open(libraries: &[makepad_model_script::lang::Library], call: &fab_model::eval::LibraryCall) -> Result<Self, Vec<makepad_model_script::lang::Diag>> {
        Ok(CasePlan { isolate: makepad_model_script::lang::ModuleIsolate::load(libraries)?, call: call.clone() })
    }

    /// The ports of a board as the case reads them, from the text `board("name")` gives it
    /// ([`fab_elec_mech::BoardMech::splash`]), the one place ports turn into script values.
    pub(crate) fn ports_of(&mut self, board_text: &str) -> Result<makepad_model_script::lang::V, Vec<makepad_model_script::lang::Diag>> {
        use makepad_model_script::lang::{Diag, V};
        match self.isolate.value("board", board_text)? {
            V::Obj(o) => o.get("ports").cloned().ok_or_else(|| vec![Diag { line: 1, col: 1, message: "the board has no ports".into() }]),
            _ => Err(vec![Diag { line: 1, col: 1, message: "the board is a record".into() }]),
        }
    }

    /// The rule's answer for `ports`. O(ports^2) in the script's merge loop, no solids.
    pub(crate) fn plan(&mut self, ports: makepad_model_script::lang::V) -> Result<PlanAnswer, Vec<makepad_model_script::lang::Diag>> {
        use makepad_model_script::lang::{read_keepouts, Diag, V};
        let mut args = self.call.args.clone();
        args.retain(|(k, _)| k != "ports");
        args.push(("ports".into(), ports));
        let record = V::Obj(Arc::new(makepad_model_script::lang::Obj { ident: 0, part: None, proto: None, fields: args, items: Vec::new(), children: Vec::new(), loc: None }));
        let V::Obj(plan) = self.isolate.call_named(&self.call.function, &record)? else {
            return Err(vec![Diag { line: 1, col: 1, message: format!("{} gave no record", self.call.function) }]);
        };
        let keepouts = match plan.get("keepouts") {
            Some(list) => read_keepouts(list, fab_model::program::UNIT).map_err(|d| vec![d])?,
            None => return Err(vec![Diag { line: 1, col: 1, message: format!("{} returned no keepouts", self.call.function) }]),
        };
        let bad = |field: &str| {
            let (line, col) = plan.loc.unwrap_or((1, 1));
            vec![Diag { line, col, message: format!("{} returned invalid {field}", self.call.function) }]
        };
        let Some(V::Arr(reasons)) = plan.get("refused") else { return Err(bad("refused")) };
        let refused = reasons.iter().map(|v| match v { V::Str(s) => Ok(s.clone()), _ => Err(bad("refused")) }).collect::<Result<_, _>>()?;
        let Some(V::Arr(groups)) = plan.get("groups") else { return Err(bad("groups")) };
        let (mut made_pipes, mut refused_pipes) = (0, 0);
        for g in groups {
            let g = g.obj().ok_or_else(|| bad("group"))?;
            let (Some(V::Arr(chans)), Some(V::Bool(refused))) = (g.get("chans"), g.get("refused")) else { return Err(bad("group")) };
            let count = if *refused { &mut refused_pipes } else { &mut made_pipes };
            *count += chans.len() as u32;
        }
        Ok(PlanAnswer { keepouts: fab_model::eval::plate_keepouts(&keepouts), refused, refused_pipes, made_pipes })
    }
}

struct PublishedPlan {
    libraries: Arc<Vec<makepad_model_script::lang::Library>>,
    call: fab_model::eval::LibraryCall,
}

/// Host calls carry plain values. Named fields compare by name and list items
/// by position, independently of the VM allocations and source locations.
fn same_args(a: &[(String, makepad_model_script::lang::V)], b: &[(String, makepad_model_script::lang::V)]) -> bool {
    use makepad_model_script::lang::V;
    fn same(a: &V, b: &V) -> bool {
        match (a, b) {
            (V::Nil, V::Nil) => true,
            (V::Bool(a), V::Bool(b)) => a == b,
            (V::Num(a), V::Num(b)) => a == b,
            (V::Str(a), V::Str(b)) | (V::Id(a), V::Id(b)) => a == b,
            (V::Color(a), V::Color(b)) => a == b,
            (V::Arr(a), V::Arr(b)) => list(a, b),
            (V::Obj(a), V::Obj(b)) => a.proto == b.proto && same_args(&a.fields, &b.fields) && list(&a.items, &b.items),
            _ => false,
        }
    }
    fn list(a: &[V], b: &[V]) -> bool { a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)) }
    a.len() == b.len() && a.iter().all(|(k, v)| b.iter().find(|(key, _)| key == k).is_some_and(|(_, w)| same(v, w)))
}

impl PublishedPlan {
    fn for_board(name: &str, calls: &[fab_model::eval::LibraryCall], libraries: &Arc<Vec<makepad_model_script::lang::Library>>)
        -> Result<Option<Arc<dyn fab_elec_route::PlacePlan>>, String>
    {
        let mut calls = calls.iter().filter(|c| c.board == name);
        let Some(first) = calls.next() else { return Ok(None) };
        if !calls.all(|c| c.function == first.function && same_args(&c.args, &first.args)) {
            return Err(format!("{name}: the case published different placement plans for this board"));
        }
        Ok(Some(Arc::new(Self { call: first.clone(), libraries: libraries.clone() })))
    }
}

fn plan_error(diags: Vec<makepad_model_script::lang::Diag>) -> String {
    diags.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")
}

impl fab_elec_route::PlacePlan for PublishedPlan {
    fn open(&self) -> Result<Box<dyn fab_elec_route::PlacePlanner>, String> {
        Ok(Box::new(CasePlan::open(&self.libraries, &self.call).map_err(plan_error)?))
    }
}

impl fab_elec_route::PlacePlanner for CasePlan {
    fn plan(&mut self, board: &Board, circuit: &fab_elec_circuit::Circuit) -> Result<fab_elec_route::PlanVerdict, String> {
        let text = board_mech_with(board, circuit, &board.drills()).splash();
        let ports = self.ports_of(&text).map_err(plan_error)?;
        let answer = self.plan(ports).map_err(plan_error)?;
        let rooms = board_keepouts(&self.call.board, board, &answer.keepouts).rooms;
        Ok(fab_elec_route::PlanVerdict { rooms, refused: answer.refused, refused_pipes: answer.refused_pipes, made_pipes: answer.made_pipes })
    }
}

/// One frozen model environment can cover several design generations. The strand
/// owns both the evaluated plate and the latest design with those board inputs.
#[derive(Default)]
pub(super) struct CaseBridge {
    inputs: CaseInputs,
    names: HashSet<String>,
    read: Option<CaseRead>,
    run: u64,
}

type CaseReply = Result<Arc<Evaluated>, String>;
type InputId = Weak<makepad_model_script::lang::Inputs>;

struct CaseRead {
    libraries: Arc<Vec<makepad_model_script::lang::Library>>,
    sent: u64,
    inputs: InputId,
    design: Arc<Design>,
    reply: Option<CaseReply>,
}

pub(super) enum CaseUpdate {
    Set { generation: u64, env: ScriptEnv },
    /// `failed`: the evaluator's reason when this publication is of a failed evaluation.
    Checked { run: u64, commands: Vec<Cmd>, failed: Option<String> },
}

impl CaseBridge {
    pub(super) fn cover(&mut self, design: Arc<Design>) -> Option<CaseUpdate> {
        let mut changed = false;
        let mut names = HashSet::new();
        for unit in &design.units {
            if let Some(board) = &unit.board {
                names.insert(unit.name.clone());
                changed |= self.inputs.update(board_inputs(&unit.name, board, &unit.circuit, &board.drills()));
            }
        }
        for gone in self.names.difference(&names) {
            changed |= self.inputs.remove(gone);
        }
        self.names = names;
        if let Some(read) = self.read.as_mut().filter(|_| !changed) {
            read.design = design;
            return self.publish();
        }
        let env = self.inputs.env();
        let generation = design.generation;
        self.read = Some(CaseRead { libraries: env.libraries.clone(), sent: generation, inputs: Arc::downgrade(&env.inputs), design, reply: None });
        Some(CaseUpdate::Set { generation, env })
    }

    pub(super) fn reply(&mut self, inputs: &InputId, sent: Option<u64>, reply: CaseReply) -> Option<CaseUpdate> {
        let read = self.read.as_mut()?;
        if !inputs.ptr_eq(&read.inputs) || sent.is_some_and(|stamp| stamp != read.sent) { return None }
        read.reply = Some(reply);
        self.publish()
    }

    fn publish(&mut self) -> Option<CaseUpdate> {
        let read = self.read.as_ref()?;
        let reply = read.reply.as_ref()?;
        let design = &read.design;
        let stamp = design.generation;
        self.run += 1;
        let run = self.run;
        let mut commands = Vec::new();
        let failed = reply.as_ref().err().cloned();
        match reply {
            Ok(ev) => {
                for CaseKeepouts { unit, generation, sets, rooms } in case_keepouts(ev, design) {
                    let name = &design.unit(unit).expect("a case publication names a board").name;
                    let plan = PublishedPlan::for_board(name, &ev.calls, &read.libraries);
                    commands.push(Cmd::CaseKeepouts { unit, generation, sets, rooms, plan });
                }
                for (unit, generation, cased, findings) in case_results(ev, design) {
                    commands.push(Cmd::CaseFindings { unit, generation, run, cased, findings });
                    commands.push(Cmd::CaseOutcome { unit, stamp, reason: (!cased).then(|| "the plate has no case solids for this board".into()) });
                }
            }
            Err(reason) => {
                for unit in design.units.iter().filter(|unit| unit.board.is_some()) {
                    commands.push(Cmd::CaseOutcome { unit: unit.id, stamp, reason: Some(reason.clone()) });
                }
            }
        }
        Some(CaseUpdate::Checked { run, commands, failed })
    }
}

/// The size (mm) of the footprint in the plate's XY of the boards `loose` keeps (those no case
/// part on the plate holds): the union of their outlines under their poses, at the view's
/// meshing tolerance, so it matches the drawn boards. O(outline vertices). None without such a
/// board.
pub fn scene_footprint(scene: &ElecScene, loose: impl Fn(&str) -> bool) -> Option<[f64; 2]> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for board in scene.boards.iter().filter(|board| loose(&board.name)) {
        for p in board.outline.iter().flat_map(|c| c.to_ring(2_000)) {
            let q = board.pose.apply_f([p.x as f64, p.y as f64, 0.0]);
            for k in 0..2 {
                lo[k] = lo[k].min(q[k] * 1e-6);
                hi[k] = hi[k].max(q[k] * 1e-6);
            }
        }
    }
    (lo[0] <= hi[0]).then(|| [hi[0] - lo[0], hi[1] - lo[1]])
}

use fab_elec_bom::{import::Draft as PriceCsv, prices::Library as PriceBook};
use fab_elec_host::bom_actions::{self as price_actions, PriceProposal, PriceRequest, PriceWrite};

enum LibraryJob {
    Load,
    Save(PriceWrite),
    Preview(String),
    Import(Arc<PriceCsv>, Vec<String>),
    Settings(fab_elec_bom::prices::Settings),
}
enum LibraryOutput {
    Snapshot(Arc<PriceBook>),
    Preview(Arc<PriceCsv>),
}

fn price_date() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    fab_elec_import::kicad3d::date(now.as_secs())
}

pub struct ElecHost {
    pub(super) draft: Option<Draft>,
    draft_say: Option<&'static StageSpec>,
    draft_revealed: bool,
    next: Option<NextStep>,
    flow_design: Weak<Design>,
    flow_snapshot: Weak<DesignSnapshot>,
    placed_step: Option<u64>,
    place_offer: bool,
    outline_for_place: Option<(BoardId, std::sync::mpsc::Receiver<Outcome>)>,
    place_after: Option<(BoardId, u64)>,
    journal: Option<crate::journal::Electronics>,
    journal_calls: HashMap<u64, Arc<crate::journal::Binding>>,
    next_journal_call: u64,
    driver: Driver<FromEngine>,
    /// When the host started (`Cx::monotonic_now`), for the first snapshot's and scene's timing.
    started: f64,
    /// The first scene for the plate was logged.
    scene_timed: bool,
    /// The live bench of the committed design (its threads, lowering and row textures), made
    /// when something first wants a run.
    sim: Option<SimHost>,
    /// Compiles committed firmware on the pool and swaps only the newest good image.
    firmware: crate::elec_fw::FwRunner,
    /// The last bench list and choice handed to the run.
    sim_benches: Option<(Arc<Vec<BenchView>>, Option<Arc<str>>)>,
    /// While the chosen bench has failed, whether to play when it builds or another is picked.
    resume_after_failure: Option<bool>,
    /// A design without a usable bench is reported once until the host restarts.
    sim_no_bench_logged: bool,
    /// What wants a run now, by id (shown scopes, heard nets and TRANSPORT_WANT). Empty: stopped
    /// or not made.
    sim_wants: HashSet<u64>,
    /// The probes each view asked (`SimAction::Probes`), by id: a bench made later gets them too.
    sim_probes: HashMap<u64, Vec<usize>>,
    /// Whether the first want plays the bench: a new bench or another plate's, not one Stop ended.
    sim_resume: bool,
    view: ViewState,
    /// The last selection in this action batch was a full view state. Earlier single-focus
    /// actions reach `act` later in the same event, after `event` has published the group.
    group_selected_in_batch: bool,
    states: HashMap<BoardId, ItemStates>,
    states_from: HashMap<BoardId, (Arc<Board>, Arc<Vec<Violation>>)>,
    sheet_states: HashMap<BoardId, ItemStates>,
    sheet_states_from: HashMap<BoardId, (Arc<SheetIndex>, Arc<Vec<Violation>>)>,
    view_moved: bool,
    case: Strand<CaseBridge>,
    case_seen: u64,
    case_task: Option<TaskHandle<()>>,
    bom_task: Option<TaskHandle<()>>,
    bom_rx: ToUIReceiver<Arc<fab_elec_view::bom::Shown>>,
    bom_design: Option<Arc<Design>>,
    bom_group: bool,
    bom_quantity: i64,
    price_book: Option<Result<Arc<PriceBook>, String>>,
    library_pinned: Vec<(String, String)>,
    imported_catalog: Arc<Vec<fab_elec_lang::CatalogEntry>>,
    import_scan: Option<TaskHandle<Arc<Vec<fab_elec_lang::CatalogEntry>>>>,
    imports_dirty: bool,
    price_jobs: VecDeque<(Delivery, LibraryJob)>,
    price_running: Option<(Delivery, TaskHandle<()>)>,
    price_rx: ToUIReceiver<Result<LibraryOutput, String>>,
    price_proposals: VecDeque<(Recipient, PriceProposal)>,
    price_review_changed: bool,
    rates: Option<Result<Arc<fab_elec_bom::Rates>, String>>,
    rates_task: Option<TaskHandle<()>>,
    rates_rx: ToUIReceiver<Result<Arc<fab_elec_bom::Rates>, String>>,
    /// The requirements' judging on the pool (`judge_requirements`): latest wins.
    req_task: Option<TaskHandle<()>>,
    /// Every document starts at the load's initial revision. Adding its presence advances it
    /// once, even if an undo has already taken it back out by the time the caller reads its reply.
    doc_load_rev: u64,
    /// Replaced with each judging, so an older report never lands after a newer one.
    req_rx: ToUIReceiver<ReqJudged>,
    /// The newest judging that came back: what the editor and the chip show, and what an AI
    /// edit's answer compares its commit against (`req_before`, `finish_reqs`).
    req_judged: Option<ReqJudged>,
    /// What only the app knows for the requirements: the newest case run asked for and the
    /// whole plate's slice figures (`set_print`); the benches come from `req_benches`.
    req_app: fab_elec_host::req_actions::AppFacts,
    /// Per bench by name, its last counted check as facts, with the lowering generation it ran on
    /// (current while the running lowering is still of that one).
    req_benches: Vec<(String, u64, fab_elec_req::BenchRun)>,
    /// The lowering generation the requirements were last judged at, to judge again when it moves.
    req_lowering: Option<u64>,
    /// New asset names not yet handed to the engine; replacement tasks include all of them.
    pending_assets: fab_model::ElecAssets,
    asset_task: Option<TaskHandle<()>>,
    /// Replaced with each hashing task, so only the newest result can register assets.
    asset_rx: ToUIReceiver<Vec<DocSet>>,
    env: Option<(u64, ScriptEnv)>,
    /// The one scene job on the pool and the seq it builds.
    scene_task: Option<(u64, TaskHandle<()>)>,
    /// The newest plate scene asked for: 0 is the loaded design's (`start`), each live design
    /// after it the next.
    scene_seq: u64,
    /// The newest scene handed to the view. A result older than it never reaches the view; one
    /// newer does even when a later one was asked for since, so a drag faster than `scene_of`
    /// still shows its samples' scenes as they finish, not only the last at the drop.
    scene_shown: Option<u64>,
    /// The live design (the preview while one is live) that scene was asked for. Weak keeps no
    /// design alive on the UI thread, and holding it keeps another design from that address, so
    /// the identity test is exact.
    scene_input: Option<Weak<Design>>,
    scene_out: Option<Arc<ElecScene>>,
    /// `scene_out` (or the scene taken last) has no preview in it.
    scene_committed: bool,
    /// The seq of the newest scene job started (0: the loaded design's, `load`).
    scene_started: u64,
    /// The newest drag poses (its moved bodies'; empty: none any more), until the app takes them
    /// (`take_poses`).
    poses_out: Option<Arc<[(Sel, Xform3)]>>,
    /// The placements the live drag moves (`act`), until a snapshot without a preview.
    gesture: Vec<(BoardId, ItemId)>,
    /// The board units handed to `BoardDraws`.
    drawn: HashSet<BoardId>,
    /// The fills of a board that has none yet: one `Arc`, so handing it in again is a no-op.
    no_fills: Arc<Vec<ZoneFill>>,
    /// The bed the engine's documents are of (`fab_ai::Session::switched` when it loaded), and
    /// that bed's plate id when it had one.
    bed: u64,
    plate: Option<String>,
    /// The bed whose device memories the firmware runner holds (`set_memory`).
    memory_bed: Option<u64>,
    /// The electronics files the bed can hold as far as the engine knows: the front is the
    /// version confirmed (loaded, or last seen back in a status), then each write handed out and
    /// not yet seen back. A bed holding none of them was changed by another writer.
    versions: VecDeque<Version>,
    /// Asset names the engine's own writes took off the bed (an undone import's mesh): a reload
    /// that finds one gone confirms the write instead of restarting. A write listing it again
    /// takes it back out of here.
    written_away: BTreeSet<String>,
    /// The bed's documents after another writer changed its electronics documents, until the
    /// engine restarts from them (once its strand is idle).
    outside: Option<Arc<fab_model::Docs>>,
    /// What an outside edit changed, sent once the engine restarted from it shows its first
    /// snapshot: the views then show the edit's text, so its flashes start with it. With the
    /// design shown before the edit, which that snapshot's design is compared against.
    edit_pending: Option<(ElecOutsideEdit, Option<Arc<fab_elec_design::Design>>)>,
    /// Outside edits' sites flashing on the sheet and board, and when each flash began: each
    /// fades over [`fab_elec_view::firmware::FLASH_SECONDS`] (V9.3).
    flashes: Vec<(fab_elec_core::Sel, f64)>,
    /// The bed's newest assets, compared by name and byte Arc before each same-bed reload.
    assets: Arc<fab_model::ElecAssets>,
    /// The model host's bed is this host's and no job that can change it waits: edits are taken.
    settled: bool,
    /// An edit was not taken while the bed was changing (logged once per change).
    edit_dropped: bool,
    /// Typing that came while edits were not taken, for the engine once they are.
    typing: Vec<ViewAction>,
    /// Catalog action calls (`run_action`) not started yet, in arrival order: an edit waits while
    /// edits are not taken or a person's gesture is live, and everything waits for a snapshot.
    held_calls: VecDeque<ActionCall>,
    /// Edits in the engine, each with the caller to answer and the receiver of its one outcome.
    engine_calls: Vec<EngineCall>,
    /// A text change on its check before it goes to the engine (`release_calls`): the calls
    /// behind it wait for it.
    /// Steps the AI committed for a turn of the chat, as (turn, step), until the app takes them.
    turn_steps: Vec<(u64, u64)>,
    text_check: Option<TextCheck>,
    /// Reads on the pool, each with the call to answer.
    read_calls: Vec<(Recipient, ToUIOneshotReceiver<Result<String, String>>)>,
    /// The AI edits that wait for the checks to run on them (`finish_checks`).
    check_waits: Vec<CheckWait>,
    /// The counted check, running or the last one done.
    check: Option<CheckRun>,
    /// Finished calls (`take_answers`): the call, whether it did what it was asked, its text.
    answers: Vec<(u64, bool, String)>,
    /// Each design generation the engine published and the newest commit in it
    /// (`last_commit.seq`, 0 before any), oldest first: the run reflects a step once its source
    /// generation reaches the first one holding it. Generations the run has passed go; the
    /// newest of them stays.
    gens: VecDeque<(u64, u64)>,
    /// The newest step a call committed (an answer can come before its snapshot).
    done_seq: u64,
    /// Transport calls sent as the transport's own action (`SimAction::Cmd`), answered once the
    /// host has handled that action batch.
    run_calls: Vec<(Recipient, &'static str)>,
    /// `elec.sim.status` calls with `wait: seq` (`check_waits`).
    status_waits: Vec<StatusWait>,
    /// Step calls waiting for the run to stand again (`check_steps`).
    step_waits: Vec<StepWait>,
    /// The saved project's file, whose folder exports go beside (None: never saved, or a demo).
    project: Option<std::path::PathBuf>,
    /// Exports and their checks on the pool, each with the call to answer (None: a person's).
    export_calls: Vec<(Delivery, ToUIOneshotReceiver<Result<crate::elec_export::Exported, String>>)>,
    /// The newest export, for `elec.export.validate` without a folder.
    last_export: Option<crate::elec_export::LastExport>,
    /// Pending changes to view notices, in the order they were made.
    notices: Vec<(NoticeView, Option<String>)>,
    /// The Scope's tools for the AI and their calls (`elec_scope.rs`).
    scope: scope::ScopeDesk,
}

/// An `elec.sim.status` call waiting for the run to have a step: once the run reflects it, the
/// commands sent to the run by then (`sent`), until a publication the run stepped with them
/// (`SimHost::stepped_past`): never a count of publications, which a loaded box makes before the
/// run takes the commands or steps with them.
struct StatusWait {
    call: Recipient,
    seq: u64,
    sent: Option<fab_elec_simhost::host::SentMark>,
}

/// The bench actions the app runs on the live bench (`ElecHost::run_action`), as the transport,
/// its status row, the firmware's step buttons, the controls' knobs and the views' voltage tags
/// do, and the counted check beside it as EXPECTATIONS' Check bench does;
/// `chat::register_elec_actions` puts these in the catalog.
pub static SIM_ACTIONS: &[fab_elec_design::action::ActionDef] = &[
    fab_elec_simhost::actions::STATUS,
    fab_elec_simhost::actions::LEDS,
    fab_elec_simhost::actions::MIC,
    fab_elec_simhost::actions::NET,
    fab_elec_simhost::actions::PROBE,
    fab_elec_simhost::actions::PLAY,
    fab_elec_simhost::actions::PAUSE,
    fab_elec_simhost::actions::RATE,
    fab_elec_simhost::actions::STEP,
    fab_elec_simhost::actions::STEP_FW,
    fab_elec_simhost::actions::SET,
    fab_elec_simhost::actions::BENCH_RUN,
];

/// The member number a counted check's firmware process is made as: no ensemble member's, so it
/// plays the network's fakes and reports no events or screens, as a member does.
const CHECK_MEMBER: u32 = u32::MAX;

/// The bench's counted check (`elec.bench.run`, EXPECTATIONS' Check bench): a run of its own on
/// the pool from the running lowering's operating point to the check's stop, every point judged
/// (`fab_elec_bench::bench_run`), and the calls waiting for its report. One at a time: a new one
/// stops the one before. Kept once done, so the shelf can say when the design moved on.
struct CheckRun {
    calls: Vec<Recipient>,
    /// What the shelf shows of it (`ElecLive::check`).
    shown: Arc<BenchCheck>,
    stop: Arc<AtomicBool>,
    /// The source generation of the lowering it runs (`SimHost::generation`), once it started
    /// (it waits while the bench's lowering is in flight).
    generation: Option<u64>,
    /// Its report, while it runs.
    rx: Option<ToUIOneshotReceiver<fab_elec_bench::BenchReport>>,
}

impl Drop for CheckRun {
    /// A check let go of (its host gone, a newer one in its place) stops its run.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// An `elec.sim.step` or `elec.sim.step_fw` call, answered once the run stands again after it
/// (`ElecHost::check_steps`).
struct StepWait {
    call: Recipient,
    /// The simulated time a timed step reaches; None for a firmware step, which stops where the
    /// code does.
    to: Option<f64>,
    /// The values when the step was sent: the answer needs a newer publication.
    sent: Option<Arc<fab_elec_sim::live::LiveValues>>,
}

/// The counted check's answer: the bench, its stop and how far the run got (its points, a
/// failure, a stop, the steps only the gmin ladder got through), and per expectation its outcome
/// (`pass`, `fail`, `not judged`), value and when judged, first failure and worst excursion.
/// O(expectations).
fn check_text(check: &BenchCheck, report: &fab_elec_bench::BenchReport) -> String {
    use fab_ai::out;
    use fab_elec_bench::expect::Outcome;
    use fab_elec_circuit::{QtyUnit, Quantity};
    // a quantity as the bench writes one (`"312.5uA"`, `"8ms"`), a count or percentage as a
    // plain number, unrounded
    let qty = |si: f64, unit: &str| {
        let unit = match unit { "V" => QtyUnit::Volt, "A" => QtyUnit::Ampere, "W" => QtyUnit::Watt, "Hz" => QtyUnit::Hertz, "s" => QtyUnit::Second, _ => QtyUnit::Count };
        match si.is_finite() {
            false => out::S::Nil,
            true if unit == QtyUnit::Count => out::S::Num(si),
            true => out::s(fab_elec_lang::units::literal_text(&Quantity { si, unit })),
        }
    };
    let state = if report.stopped { "stopped" } else if report.error.is_some() { "failed" } else { "done" };
    let items = check.expects.iter().zip(&report.states).map(|(expect, s)| {
        let unit = expect.unit();
        let mut fields = vec![
            ("name", out::s(&expect.name)),
            ("outcome", out::s(match s.outcome() { Outcome::Pass => "pass", Outcome::Fail => "fail", Outcome::NotJudged => "not judged" })),
        ];
        if s.value.is_finite() {
            fields.extend([("value", qty(s.value, unit)), ("at", qty(s.at, "s"))]);
        }
        if let Some((t, value)) = s.failed {
            fields.push(("first_failure", out::obj(vec![("t", qty(t, "s")), ("value", qty(value, unit))])));
        }
        fields.push(("worst", qty(s.worst, unit)));
        out::obj(fields)
    });
    let mut fields = vec![
        ("bench", out::s(&check.bench)),
        ("state", out::s(state)),
        ("tstop", qty(check.tstop, "s")),
        ("t", qty(report.t, "s")),
        ("points", out::int(report.points)),
    ];
    if let Some(error) = &report.error {
        fields.push(("error", out::s(error)));
    }
    if !report.rescues.is_empty() {
        fields.push(("rescued_steps", out::int(report.rescues.len())));
    }
    if !report.diags.is_empty() {
        fields.push(("unresolved", out::arr(report.diags.iter().map(|d| out::s(&d.message)))));
    }
    fields.push(("items", out::arr(items)));
    out::text(&out::obj(fields))
}

/// A rate field's text: simulated seconds per real second, or `inf` for as fast as it goes.
fn parse_rate(text: &str) -> Result<f64, String> {
    let text = text.trim();
    let rate = if text == "inf" { f64::INFINITY } else { text.parse::<f64>().unwrap_or(f64::NAN) };
    if rate > 0.0 { Ok(rate) } else { Err(format!("rate: expected a positive rate or inf, got {text}")) }
}

/// A rate in an answer: `inf` as a name, any other as a number.
fn rate_out(rate: f64) -> fab_ai::out::S {
    if rate.is_infinite() { fab_ai::out::name("inf") } else { fab_ai::out::n(rate) }
}

fn mic_file(file: &str) -> Result<std::path::PathBuf, String> {
    let path = std::path::Path::new(file);
    if file.is_empty() { return Err("file: expected a WAV path relative to the project".into()); }
    let drive_root = matches!(file.as_bytes(), [b'A'..=b'Z' | b'a'..=b'z', b':', b'/' | b'\\', ..]);
    if path.has_root() || matches!(path.components().next(), Some(std::path::Component::Prefix(_))) || file.starts_with('\\') || drive_root {
        return Err("file: use a path relative to the project, without an absolute path or drive prefix".into());
    }
    if file.split(['/', '\\']).any(|part| part == "..") {
        return Err("file: a project WAV path cannot contain ..".into());
    }
    Ok(path.to_owned())
}

fn net_arrival(ms: f64, arrival: &fab_elec_mcu_cosim::net::Arrival) -> fab_ai::out::S {
    use fab_ai::out;
    use fab_elec_mcu_cosim::net::{Arrival, code_text};
    let (c, gen) = arrival.attempt();
    let mut fields = vec![("ms", out::S::Num(ms)), ("c", out::int(c)), ("gen", out::int(gen))];
    match arrival {
        Arrival::Opened { .. } => fields.push(("kind", out::name("opened"))),
        Arrival::Ended { code, detail, .. } => fields.extend([
            ("kind", out::name("ended")), ("code", out::s(code_text(*code))), ("detail", out::int(*detail)),
        ]),
        Arrival::Taken { bytes, .. } => fields.extend([("kind", out::name("taken")), ("bytes", out::int(*bytes))]),
        Arrival::Message { binary, bytes, .. } => {
            fields.push(("kind", out::name("message")));
            if *binary {
                fields.push(("length", out::int(bytes.len())));
                fields.push(("hex", out::s(bytes.iter().take(8).map(|b| format!("{b:02x}")).collect::<String>())));
            } else {
                // Four UTF-8 bytes per character at most. The Splash writer escapes CR and LF.
                let prefix = String::from_utf8_lossy(&bytes[..bytes.len().min(120 * 4)]);
                fields.push(("text", out::s(prefix.chars().take(120).collect::<String>())));
            }
        }
    }
    out::obj(fields)
}

fn net_page(status: &fab_elec_mcu_cosim::NetStatus, log: &fab_elec_mcu_cosim::SharedLog, from: usize) -> Result<String, String> {
    use fab_ai::out;
    use fab_elec_mcu_cosim::net;
    use makepad_script::syntax::write::write;
    let connections = out::arr(status.conns.iter().map(|conn| {
        let state = match conn.state { net::READY => "ready", net::CONNECTING => "connecting", _ => "offline" };
        out::obj(vec![("c", out::int(conn.c)), ("state", out::name(state)), ("code", out::int(conn.code)), ("detail", out::int(conn.detail))])
    }));
    let page = |next, cuts, arrivals| write(&out::obj(vec![
        ("next", out::int(next)), ("cuts", out::int(cuts)), ("connections", connections.clone()),
        ("up", out::int(status.up)), ("down", out::int(status.down)),
        ("bytes_up", out::int(status.bytes_up)), ("bytes_down", out::int(status.bytes_down)),
        ("arrivals", out::arr(arrivals)),
    ]));
    // Leave room for both cursor fields at their widest. Only whole rows enter a tool reply.
    let header = page(usize::MAX, u64::MAX, Vec::new())?;
    let mut room = makepad_ai_services::wire::MAX_RESULT_BYTES.saturating_sub(header.len());
    let mut rows = Vec::new();
    let log = log.lock().unwrap_or_else(|e| e.into_inner());
    let cuts = log.cuts;
    let arrivals = log.arrivals().get(from..).ok_or_else(|| format!("from: the log has {} arrivals; read from 0 after a reset or cut", log.arrivals().len()))?;
    for (ns, arrival) in arrivals {
        let row = write(&net_arrival(*ns as f64 / 1_000_000.0, arrival))?;
        let Some(rest) = room.checked_sub(row.len() + 2) else { break; };
        rows.push(out::S::Verbatim(row));
        room = rest;
    }
    drop(log);
    page(from + rows.len(), cuts, rows)
}

/// One catalog action called through `ElecHost::run_action`: its arguments as Splash text, its
/// author, the chat call that waits for it, and the bed it was made for.
struct ActionCall {
    name: &'static str,
    args: Vec<(String, String)>,
    by: By,
    call: Delivery,
    bed: u64,
    /// Where to deliver the engine's outcome once the call leaves the queue.
    caller: Option<EngineCaller>,
    /// A `fab.elec_text` call's change (its name is [`ELEC_TEXT`]); None for a catalog action.
    text: Option<TextAsk>,
}

const EDITS_SHAPE: &str = r#"edits must be a JSON array of {"doc", "op", "text"} objects (op "create", "replace", or "remove" without "text"), not a quoted string or Splash text"#;

/// Decode `elec.step.propose`'s `edits` JSON array into document edits.
fn step_set(args: &[(String, String)], docs: Option<&fab_elec_view::DocsView>) -> Result<(String, String, Vec<DocSet>), String> {
    use makepad_strict_json::Value;
    let arg = |name: &str| args.iter().find(|(k, _)| k == name).map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty()).ok_or_else(|| format!("{name} must not be empty"));
    let (slot, label, edits) = (arg("slot")?, arg("label")?, arg("edits")?);
    let rows = match makepad_strict_json::parse(edits.as_bytes()) {
        Ok(Value::Arr(rows)) if !rows.is_empty() => rows,
        Ok(Value::Arr(_)) => return Err(format!("{EDITS_SHAPE}: array is empty")),
        Ok(_) => return Err(EDITS_SHAPE.into()),
        Err(e) => return Err(format!("{EDITS_SHAPE} ({e})")),
    };
    let mut set = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let Value::Obj(fields) = row else { return Err(format!("edit {}: {EDITS_SHAPE}", i + 1)) };
        if let Some((key, _)) = fields.iter().find(|(k, _)| !matches!(k.as_str(), "doc" | "op" | "text")) {
            return Err(format!("edit {}: unknown field {key}", i + 1));
        }
        let string = |key: &str| row.get(key).and_then(Value::as_str).ok_or_else(|| format!("edit {} needs a string {key}", i + 1));
        let name = string("doc")?;
        let existing = || fab_elec_host::doc_actions::find_doc(docs.ok_or("the plate's electronics documents are not loaded")?, name);
        set.push(match string("op")? {
            "create" => {
                fab_model::project::doc_file_name(name)?;
                DocSet::Add { name: name.into(), text: string("text")?.into() }
            }
            "replace" => {
                let doc = existing()?;
                DocSet::Replace { name: doc.name.clone(), base_rev: doc.rev, text: string("text")?.into() }
            }
            "remove" => {
                if row.get("text").is_some() { return Err(format!("remove {name} takes no text")); }
                let doc = existing()?;
                DocSet::Remove { name: doc.name.clone(), base_rev: doc.rev }
            }
            op => return Err(format!("edit {}: unknown op {op}; use create, replace or remove", i + 1)),
        });
    }
    Ok((slot.into(), label.into(), set))
}

/// The Review strip's bounded line diff, counted per document on the read pool.
fn proposal_fields(id: u64, shown: u64, state: &str, docs: &[ProposalDoc], checks: Option<&ProposalChecks>, requirements: Option<&ReqSummary>, findings_from: usize)
    -> Vec<(&'static str, fab_ai::out::S)> {
    use fab_ai::out;
    use makepad_git::diff::{diff_lines_bounded, DiffOp};
    let docs = out::arr(docs.iter().map(|doc| {
        let (mut added, mut removed) = (0, 0);
        match (doc.before.as_deref(), doc.after.as_deref()) {
            (Some(before), Some(after)) => {
                for op in diff_lines_bounded(before, after, &Default::default(), &|| false).ops {
                    match op {
                        DiffOp::Insert { len, .. } => added += len,
                        DiffOp::Delete { len, .. } => removed += len,
                        DiffOp::Equal { .. } => {}
                    }
                }
            }
            (None, Some(after)) => added = after.lines().count(),
            (Some(before), None) => removed = before.lines().count(),
            (None, None) => {}
        }
        out::obj(vec![("doc", out::s(&doc.name)), ("added", out::int(added)), ("removed", out::int(removed))])
    }));
    let checks = out::opt(checks.map(|checks| {
        let severity = |level| match level {
            fab_elec_core::Severity::Error => "error",
            fab_elec_core::Severity::Warning => "warning",
            fab_elec_core::Severity::Info => "info",
        };
        let kind_name = |kind: &fab_elec_circuit::CheckKind| match kind {
            fab_elec_circuit::CheckKind::Custom(name) => name.clone(), k => format!("{k:?}"),
        };
        let counts = out::arr(checks.counts.iter().map(|((kind, level), count)| {
            out::obj(vec![("kind", out::s(kind_name(kind))), ("severity", out::s(severity(*level))), ("count", out::int(*count))])
        }));
        let total = checks.findings.len();
        let start = findings_from.min(total);
        let end = start.saturating_add(EDIT_FINDINGS).min(total);
        let findings = out::arr(checks.findings[start..end].iter().map(|f| {
            let mut fields = vec![("unit", out::s(&f.unit)), ("family", out::s(f.family)), ("severity", out::s(severity(f.severity))),
                ("kind", out::s(kind_name(&f.kind))), ("message", out::s(&f.message)), ("items", out::s(&f.items))];
            if let Some(fix) = &f.fix { fields.push(("fix", out::s(fix))); }
            out::line(out::obj(fields))
        }));
        let mut fields = vec![("counts", counts), ("pending", out::flag(checks.pending)), ("findings", findings), ("total", out::int(total))];
        if end < total { fields.push(("next", out::int(end))); }
        if !checks.pending_labels.is_empty() { fields.push(("pending_labels", out::arr(checks.pending_labels.iter().map(out::s)))); }
        out::obj(fields)
    }));
    let mut fields = vec![("id", out::int(id)), ("shown", out::int(shown)), ("state", out::s(state)), ("docs", docs), ("checks", checks)];
    if let Some(req) = requirements {
        let details = |rows: &[(String, String)]| out::arr(rows.iter().map(|(name, why)|
            out::obj(vec![("name", out::s(name)), ("why", out::s(why))])));
        fields.push(("requirements", out::obj(vec![
            ("pass", out::int(req.pass)), ("fail", out::int(req.fail)), ("unknown", out::int(req.unknown)), ("waived", out::int(req.waived)),
            ("failures", details(&req.failures)), ("unjudged", details(&req.unjudged)),
        ])));
    }
    fields
}

fn listed_proposal(p: &ProposalView, findings_from: usize) -> fab_ai::out::S {
    use fab_ai::out;
    let state = match &p.state {
        ProposalState::Unchecked => "unchecked".into(),
        ProposalState::Checking if p.run.started().is_none() => "waiting".into(),
        ProposalState::Checking => "checking".into(),
        ProposalState::Ready => "ready".into(),
        ProposalState::Stale(why) => format!("out of date: {why}"),
        ProposalState::Refused(why) => format!("not usable: {why}"),
    };
    let author = match &p.by {
        ProposalAuthor::Local(By::Person) => out::obj(vec![("kind", out::s("person"))]),
        ProposalAuthor::Local(By::Ai { turn, call }) => out::obj(vec![("kind", out::s("ai")), ("turn", out::int(*turn)), ("call", out::int(*call))]),
        ProposalAuthor::Local(By::Agent { call }) => out::obj(vec![("kind", out::s("agent")), ("call", out::int(*call))]),
        ProposalAuthor::Local(By::Disk) => out::obj(vec![("kind", out::s("disk"))]),
        ProposalAuthor::Peer { label } => out::obj(vec![("kind", out::s("peer")), ("label", out::s(label.as_ref()))]),
    };
    let mut fields = proposal_fields(p.id.0, p.shown, &state, &p.docs, p.checks.as_deref(), p.requirements.as_deref(), findings_from);
    fields.extend([("slot", out::s(p.slot.as_ref())), ("label", out::s(p.label.as_ref())), ("author", author)]);
    out::obj(fields)
}

/// Match a refusal to the form and words that the person submitted.
fn add_form(action: &str, by: By, args: &[(String, String)]) -> Option<ReqForm> {
    if by != By::Person { return None; }
    let key = match action { "elec.req.add" => "name", "elec.req.wish" | "elec.req.brief" => "words", _ => return None };
    let (_, words) = args.iter().find(|(k, _)| k == key)?;
    Some(if action == "elec.req.brief" { ReqForm::Brief(words.clone()) } else { ReqForm::Add(words.trim().into()) })
}

/// `fab.elec_text`: a change of a document's text, held in order with the catalog calls
/// (`ElecHost::run_text`).
pub const ELEC_TEXT: &str = "fab.elec_text";

/// The new findings an AI edit's answer lists at most, a check list page's worth; the rest are
/// counted, and `elec.check.list` lists them.
const EDIT_FINDINGS: usize = 40;

/// What a `fab.elec_text` call asks: the document by name, the revision whose text it read, and
/// the change of that text.
pub struct TextAsk {
    pub doc: String,
    pub rev: u64,
    pub change: fab_elec_host::doc_actions::TextChange,
}

/// Independent destinations: only a real chat reply changes person-facing behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Recipient {
    reply: Option<u64>,
    journal: Option<u64>,
    outer: bool,
}
type Delivery = Option<Recipient>;
fn reply(call: Delivery) -> Option<u64> { call.and_then(|r| r.reply) }

enum EngineCaller {
    Chat(u64),
    /// Keep the planned documents until the ticket answers, even if another press or
    /// same-slot replacement removes the row in the same strand step as verification.
    Proposal { slot: String, docs: BTreeMap<u64, Arc<Vec<ProposalDoc>>> },
    BoardEdit(u64),
    Tidy { bed: u64, unit: BoardId },
}

/// An edit in the engine: the caller to answer (None: nobody waits), its action's name, the
/// receiver of its one outcome, and for a text change what its answer says beside the commit.
struct EngineCall {
    dest: Delivery,
    binding: Option<(crate::journal::Electronics, fab_elec_host::Ticket)>,
    call: Option<EngineCaller>,
    name: &'static str,
    rx: std::sync::mpsc::Receiver<Outcome>,
    text: Option<TextDone>,
    /// A Scope tool's probe edit, which hears where its statement is (`elec_scope.rs`).
    scope: Option<scope::ScopeEdit>,
    /// An AI edit of what the checks read: the findings shown when it was sent, by stable id, sorted. Its answer
    /// waits for the checks to run on it and says what it changed for them (`CheckWait`).
    before: Option<Vec<u64>>,
    /// An AI edit of a project with requirements, or one that writes them: the rows shown when it
    /// was sent (`req_before`). Its answer waits for the requirements judged on its commit.
    reqs: Option<Vec<fab_elec_host::req_actions::ReqMark>>,
}

/// An AI edit's answer, held until every check has run on its commit `seq` (with the findings
/// that are new since `before` and how many the edit cleared) and its requirements are judged on
/// it (with what it changed for them, against `reqs`).
struct CheckWait {
    call: Delivery,
    seq: u64,
    fields: Vec<(String, fab_ai::out::S)>,
    /// The findings shown when it was sent; None once its `checks` are in, or when it has none.
    before: Option<Vec<u64>>,
    /// The requirement rows shown when it was sent; None once its `requirements` are in, or when
    /// the project has none.
    reqs: Option<Vec<fab_elec_host::req_actions::ReqMark>>,
    /// It answers with `checks`: its requirements are judged on a snapshot its checks ran on.
    checks: bool,
}

/// One judging of the requirements: the commit and whether every check had run on the snapshot
/// it judged, and what it found (None: the project has no requirements).
#[derive(Clone)]
struct ReqJudged {
    snapshot: Weak<DesignSnapshot>,
    seq: u64,
    checks: bool,
    shown: Option<Arc<fab_elec_view::ReqShown>>,
}

/// The commit a snapshot shows; 0 before the first.
fn commit_seq(snap: &DesignSnapshot) -> u64 {
    snap.last_commit.as_ref().map_or(0, |commit| commit.seq)
}

/// Whether the project has a requirements document. O(documents).
fn has_requirements(snap: &DesignSnapshot) -> bool {
    use fab_elec_lang::DocKind;
    snap.docs.as_ref().is_some_and(|docs| docs.texts.iter().any(|text| DocKind::of_name(&text.name) == Some(DocKind::Requirements)))
}

/// The factory document's reader errors, shown with the same source lines as requirement errors.
pub(super) fn profile_mistakes(snap: &DesignSnapshot) -> impl Iterator<Item = String> + '_ {
    snap.profile_diags.iter().filter_map(|diag| {
        let (name, line) = fab_elec_host::req_actions::located(snap.docs.as_ref()?, &diag.sel);
        Some(format!("{name}:{line}: {}", diag.message))
    })
}

/// The findings the Checks pane shows (not those waiting for a pour's refill), by stable id,
/// sorted. O(findings log findings).
fn shown_findings(snap: &fab_elec_view::DesignSnapshot) -> Vec<u64> {
    let mut ids: Vec<u64> = snap.violations.value.iter().map(|v| v.id).filter(|id| snap.awaiting.binary_search(id).is_err()).collect();
    ids.sort_unstable();
    ids
}

/// A text change the engine commits: its document, the revision it was made for, each edit's
/// lines in the new text (0-based) and whether it compiled (Err: why it was not compiled).
struct TextDone {
    form: Option<ReqForm>,
    doc: String,
    rev: u64,
    lines: Vec<std::ops::Range<usize>>,
    compiled: Result<(), String>,
    /// The existing document's id, where a refusal's mistake may be. A new document has no prior id.
    id: Option<fab_elec_core::DocId>,
    /// A circuit, blocks, bench or part document's change, committed only once it evaluates
    /// (`Driver::checked_text`): the text it makes, where its mistake is when it is refused.
    /// None for firmware, checked by its build.
    evaluated: Option<Arc<str>>,
    /// What an AI's requirements text does to the person's requirements, one line each, for it
    /// to say (`requirements_changed` in its answer).
    said: Vec<String>,
}

/// A text change on its check: what goes to the engine once it passes, and the check's result
/// (Err: the call's whole answer, nothing committed).
struct TextCheck {
    form: Option<ReqForm>,
    call: Delivery,
    by: By,
    /// Whether the AI's answer waits for the findings on this edit's commit.
    checks: bool,
    bed: u64,
    doc: fab_elec_core::DocId,
    name: String,
    rev: u64,
    rx: ToUIOneshotReceiver<Result<TextChecked, String>>,
    result: Option<Result<TextChecked, String>>,
}

/// A text change that may be committed: the engine's replacement, each edit's lines in the new
/// text, and whether a build of it compiled (Err: why it was not compiled).
struct TextChecked {
    edit: fab_elec_design::TextEdit,
    lines: Vec<std::ops::Range<usize>>,
    compiled: Result<(), String>,
    /// The new text of a change the engine evaluates before committing it (`TextDone::evaluated`).
    evaluated: Option<Arc<str>>,
    /// `TextDone::said`.
    said: Vec<String>,
}

/// `elec.flash.ask`: the Firmware pane's Flash to row brought forward for the person, and what
/// it shows. The person chooses the board and presses Flash; the call writes nothing to a board.
pub const FLASH_ASK: fab_elec_design::action::ActionDef = fab_elec_design::action::ActionDef {
    name: "elec.flash.ask",
    label: "Ask to flash",
    group: "Firmware",
    help: "Ask the person to flash the running firmware to a board: the Firmware pane comes forward with its Flash to row, and the answer says what the row shows. The person chooses the board and presses Flash; this call writes nothing to a board.",
    returns: "doc: text  the firmware the running image was built from
part: text  the part that runs it
rev: int  the document revision of the running image
boards: [{..}]  the boards Flash to lists
  port: text
  name: text
  may: bool  false: its row is greyed
  why: text  why it may not be flashed
chosen: text  the board chosen now, by its port
hint: text  why the list is empty
state: text  how a flash, read or back-up under way stands",
    fields: &[],
    inputs: &[], risk: fab_elec_design::action::Risk::Run, keys: "",
};

/// The firmware actions the app runs; `chat::register_elec_actions` puts them in the catalog.
pub static FW_ACTIONS: &[fab_elec_design::action::ActionDef] = &[FLASH_ASK];

/// A firmware build's diagnostics as a text call's answer: nothing was committed, and where each
/// one is in the changed text (line and column from 1). O(text x diagnostics).
fn compile_refusal(doc: &str, rev: u64, text: &str, diags: &[fab_elec_mcu::Diagnostic]) -> String {
    use fab_ai::out;
    let rows = diags.iter().map(|diag| {
        let mut fields = Vec::new();
        if let Some(span) = &diag.span {
            let (line, col) = line_col(text, span.start);
            fields.push(("line", out::int(line)));
            fields.push(("col", out::int(col)));
        }
        if let Some(param) = &diag.param {
            fields.push(("param", out::s(param.clone())));
        }
        fields.push(("message", out::s(diag.message.clone())));
        out::line(out::obj(fields))
    });
    out::text(&out::obj(vec![
        ("error", out::s(format!("{doc} does not compile with the change, so nothing was committed; it stays at rev {rev}"))),
        ("diagnostics", out::arr(rows)),
    ]))
}

/// Byte `at` of `text` as a line and column, both from 1 (a column counts characters). O(at).
fn line_col(text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let at = (0..=at).rev().find(|&at| text.is_char_boundary(at)).unwrap_or(0);
    let head = &text[..at];
    (head.matches('\n').count() + 1, head.rsplit('\n').next().map_or(0, |last| last.chars().count()) + 1)
}

/// The board's fabrication files and their check (`ElecHost::export_call`).
const EXPORT: &str = "elec.export";
const EXPORT_VALIDATE: &str = "elec.export.validate";

/// The editors that show `sites`, each once, in the order the sites name them.
fn site_editors(sites: &[Sel]) -> Vec<ElecEditor> {
    let mut editors = Vec::new();
    for sel in sites {
        let editor = match sel {
            Sel::Comp(_) | Sel::Pin(_) | Sel::Net(_) | Sel::Block(..) => ElecEditor::Schematic,
            Sel::Item(..) => ElecEditor::Board,
            _ => continue,
        };
        if !editors.contains(&editor) {
            editors.push(editor);
        }
    }
    editors
}

impl ElecHost {
    /// Start the host on the bed's electronics documents (`docs` of bed `bed`, plate `plate`, with
    /// the files beside them in `assets`; an empty design when there are none): the strand's first job loads them, hands the
    /// plate's scene of the design to a pool job beside the engines (the boards reach the plate
    /// without waiting for the first snapshot), builds the engine (full results, the one inline
    /// fill) and publishes its first snapshot. Nothing of it runs on the UI thread.
    /// The loaded boards are drawn first, without fills.
    /// `steps` supplies numbers, including early reservations; `logged` tracks logged entries.
    #[cfg(test)]
    pub fn start(cx: &mut Cx, bed: u64, plate: Option<String>, docs: Arc<fab_model::Docs>, assets: Arc<fab_model::ElecAssets>, steps: Arc<AtomicU64>, logged: Arc<AtomicU64>) -> ElecHost {
        Self::open(cx, None, bed, plate, docs, assets, steps, logged)
    }

    pub(crate) fn open(cx: &mut Cx, journal: Option<crate::journal::Plate>, bed: u64, plate: Option<String>, docs: Arc<fab_model::Docs>, assets: Arc<fab_model::ElecAssets>, steps: Arc<AtomicU64>, logged: Arc<AtomicU64>) -> Self {
        // A demo can get its journal through plate_open after this host has started.
        cx.global::<fab_elec_view::snapshot::CapturePlannerGestures>();
        if let Some(plate) = &journal { plate.attach(&cx.thread_spawner()); }
        cx.global::<Tidying>().boards.clear();
        let mut host = ElecHost {
            draft: None, draft_say: None, draft_revealed: false,
            next: None, flow_design: Weak::new(), flow_snapshot: Weak::new(), placed_step: None, place_offer: false, outline_for_place: None, place_after: None,
            journal: journal.map(crate::journal::Electronics::new), journal_calls: HashMap::new(), next_journal_call: 0,
            started: Cx::monotonic_now(),
            scene_timed: false,
            driver: Driver::new(cx, steps, logged),
            sim: None,
            firmware: crate::elec_fw::FwRunner::default(),
            sim_benches: None,
            resume_after_failure: None,
            sim_no_bench_logged: false,
            sim_wants: HashSet::new(),
            sim_probes: HashMap::new(),
            sim_resume: true,
            view: ViewState::default(),
            group_selected_in_batch: false,
            states: HashMap::new(),
            states_from: HashMap::new(),
            sheet_states: HashMap::new(),
            sheet_states_from: HashMap::new(),
            view_moved: false,
            case: Strand::with_state(&cx.task_pool(), "electronics case publications", CaseBridge::default()),
            case_seen: 0,
            case_task: None,
            bom_task: None, bom_rx: Default::default(), bom_design: None, bom_group: true, bom_quantity: 10,
            library_pinned: fab::view_prefs::load_library().0,
            imported_catalog: Arc::default(), import_scan: None, imports_dirty: true,
            price_book: None, price_jobs: [(None, LibraryJob::Load)].into(), price_running: None,
            price_rx: Default::default(), price_proposals: Default::default(), price_review_changed: false,
            rates: None, rates_task: None, rates_rx: Default::default(),
            req_task: None,
            doc_load_rev: 0,
            req_rx: ToUIReceiver::default(),
            req_judged: None,
            req_app: Default::default(),
            req_benches: Vec::new(),
            req_lowering: None,
            pending_assets: fab_model::ElecAssets::new(),
            asset_task: None,
            asset_rx: ToUIReceiver::default(),
            env: None,
            scene_task: None,
            scene_seq: 0,
            scene_shown: None,
            scene_input: None,
            scene_out: None,
            scene_committed: true,
            scene_started: 0,
            poses_out: None,
            gesture: Vec::new(),
            drawn: HashSet::new(),
            no_fills: Arc::new(Vec::new()),
            bed,
            memory_bed: None,
            plate,
            versions: VecDeque::new(),
            written_away: BTreeSet::new(),
            outside: None,
            edit_pending: None,
            flashes: Vec::new(),
            assets: assets.clone(),
            settled: true,
            edit_dropped: false,
            typing: Vec::new(),
            held_calls: VecDeque::new(),
            engine_calls: Vec::new(),
            turn_steps: Vec::new(),
            text_check: None,
            read_calls: Vec::new(),
            check_waits: Vec::new(),
            check: None,
            answers: Vec::new(),
            gens: VecDeque::new(),
            done_seq: 0,
            run_calls: Vec::new(),
            status_waits: Vec::new(),
            step_waits: Vec::new(),
            project: None,
            export_calls: Vec::new(),
            last_export: None,
            notices: Vec::new(),
            scope: Default::default(),
        };
        host.read_rates(cx);
        host.load(cx, docs, assets, None);
        host
    }

    /// The strand job that (re)loads the engine from `docs`; the engine it replaces, with its log
    /// and preview, and `old` (the commands the old engine did not take and the snapshots retired
    /// for it) are dropped there, off the UI thread.
    fn load(&mut self, cx: &mut Cx, docs: Arc<fab_model::Docs>, assets: Arc<fab_model::ElecAssets>, old: Option<Inbox>) {
        self.imports_dirty = true;
        self.pump_imports(cx);
        self.versions = VecDeque::from([Version { docs: Arc::new(electronics(&docs)), assets: assets.keys().cloned().collect() }]);
        self.written_away.clear();
        self.outside = None;
        let steps = self.driver.steps().clone();
        let logged = self.driver.logged().clone();
        let scene_tx = self.driver.sender();
        let pool = cx.task_pool();
        let journal = self.journal.clone();
        self.driver.load(cx, old, move |tx| {
            if let Some(journal) = &journal { journal.loaded(&docs, &assets); }
            let (design, docs, keys, library) = plate_project(&docs, &assets, crate::part_models::library().as_deref());
            let boards = design.units.iter().filter_map(|u| u.board.clone()).collect();
            // The load's revision also names new files when the initial snapshot has no documents.
            let docs = docs.expect("every plate loads an editable document set");
            let doc_load_rev = docs.view().texts.first().expect("plate_sources ensures a system document").rev;
            tx.send(FromEngine::Loaded { boards, doc_load_rev });
            let scene_design = design.clone();
            let pool_tx = scene_tx.clone();
            match pool.submit_named(Class::Visible, "elec scene for the plate", move || {
                let scene = Arc::new(scene_of(&scene_design, &Pose::default()));
                pool_tx.send(FromEngine::Scene { seq: 0, scene, committed: true });
            }) {
                Ok(task) => task.detach(),
                Err(error) => {
                    // The pool refuses work: the strand builds the plate's scene before the engines.
                    log!("electronics scene for the plate: {error}; built before the engines");
                    let scene = Arc::new(scene_of(&design, &Pose::default()));
                    scene_tx.send(FromEngine::Scene { seq: 0, scene, committed: true });
                }
            }
            let fill_tx = tx.clone();
            let engine = Engine::new_held(design, Arc::default(), steps, logged, "demo".into())
                .with_app_tools()
                .with_fill_wait_notice(move |notice| fill_tx.send(FromEngine::FillWait(notice)))
                .with_mesh_keys(keys)
                .with_library_keys(library)
                .with_docs(docs);
            engine.with_journal(Some(Arc::new(StageJournal { journal, tx: tx.clone() })))
        });
    }

    pub(crate) fn plate_open(&mut self, cx: &mut Cx, journal: Option<crate::journal::Plate>, bed: u64, plate: Option<String>, docs: Arc<fab_model::Docs>, assets: Arc<fab_model::ElecAssets>) {
        if bed != self.bed || self.journal.is_none() {
            if bed != self.bed && plate.is_some() && plate == self.plate {
                if let Some(old) = self.journal.clone() {
                    let (docs, assets) = (docs.clone(), assets.clone());
                    let next = journal.clone();
                    self.driver.on_strand(move || {
                        if old.loaded(&docs, &assets) {
                            if let Some(plate) = next { plate.checkpoint(); }
                        }
                    });
                }
            }
            if let Some(journal) = &journal { journal.attach(&cx.thread_spawner()); }
            self.journal = journal.map(crate::journal::Electronics::new);
            if bed == self.bed {
                if self.journal.is_some() { self.driver.attach_journal(Arc::new(StageJournal { journal: self.journal.clone(), tx: self.driver.sender() })); }
            }
        }
        self.reload(cx, bed, plate, docs, assets);
    }

    /// The bed's documents and their `assets`: confirm a known electronics version, or restart from
    /// another writer's text or changed/removed assets once the strand is idle. New asset names
    /// are registered on the pool without restarting. A different bed restarts at once. Cost:
    /// O(files x versions) text compares and O(assets) name/Arc compares, no asset hashing on the
    /// UI; a restart releases O(units) on the UI and loads on the strand.
    pub fn reload(&mut self, cx: &mut Cx, bed: u64, plate: Option<String>, docs: Arc<fab_model::Docs>, assets: Arc<fab_model::ElecAssets>) {
        if bed == self.bed {
            // A demo saved is a plate from then on, on the same bed.
            self.plate = plate;
            // Both maps are sorted: one merge pass, comparing byte identities without reading
            // the bytes. A replacement Arc reloads even when its contents happen to be equal.
            let mut previous = self.assets.iter().peekable();
            let mut added = Vec::new();
            let mut removed = Vec::new();
            let mut changed_assets = Vec::new();
            for (name, bytes) in assets.iter() {
                while previous.peek().is_some_and(|(old, _)| *old < name) {
                    removed.push(previous.next().expect("the old name precedes this one").0.clone());
                }
                if previous.peek().is_some_and(|(old, _)| *old == name) {
                    let (_, old) = previous.next().expect("the asset name was present");
                    if !Arc::ptr_eq(old, bytes) {
                        changed_assets.push(name.clone());
                    }
                } else {
                    added.push((name.clone(), bytes.clone()));
                }
            }
            removed.extend(previous.map(|(name, _)| name.clone()));
            self.assets = assets;
            let now = electronics(&docs);
            // A version holds when its documents are the bed's and every asset it lists is still
            // there. An asset gone from the bed is the engine's own removal (an undone import's
            // mesh) only when one of its writes took it off.
            let known = self.versions.iter().position(|version| same_files(&version.docs, &now)
                && version.assets.iter().all(|name| self.assets.contains_key(name)));
            let ours = removed.iter().all(|name| self.written_away.contains(name));
            if let Some(i) = known.filter(|_| changed_assets.is_empty() && ours && self.outside.is_none()) {
                drop(self.versions.drain(..i));
                // Assets the engine listed itself (an import's mesh, its redo) have their keys there.
                let listed = self.versions[0].assets.clone();
                added.retain(|(name, _)| listed.binary_search(name).is_err());
                if !added.is_empty() {
                    self.pending_assets.extend(added);
                    self.start_assets(cx);
                }
                return;
            }
            // The editors this outside edit changed, against the documents the engine has or is
            // about to load (writes in quick succession each name only their own): Follow AI's cue.
            self.outside_edit(cx, EditOrigin::Elsewhere, &now);
            if self.outside.is_none() {
                let newest = &self.versions.back().expect("the engine has loaded documents").docs;
                let mut names: Vec<_> = now.keys().chain(newest.keys())
                    .filter(|name| now.get(*name) != newest.get(*name)).cloned().collect();
                names.extend(changed_assets);
                names.extend(removed);
                names.sort_unstable();
                names.dedup();
                log!("electronics: {} changed outside the electronics engine; it loads the bed's documents again and its undo history starts over", names.join(", "));
            }
            // The forthcoming load owns all bytes; no older asset result reaches this engine.
            if let Some(task) = self.asset_task.take() {
                task.cancel();
            }
            self.asset_rx = ToUIReceiver::default();
            self.pending_assets.clear();
            self.outside = Some(docs);
            if self.driver.idle() {
                let docs = self.outside.take().expect("the bed's outside documents");
                self.restart(cx, docs, true);
            }
            return;
        }
        // The plate on the bed read again (reloaded, reopened): what its files bring that the engine
        // does not have was changed on disk, outside the app. Another plate's load shows no edit.
        self.edit_pending = None;
        self.flashes.clear();
        let same_plate = plate.is_some() && plate == self.plate;
        if same_plate {
            self.outside_edit(cx, EditOrigin::Disk, &electronics(&docs));
        }
        self.assets = assets;
        log!("electronics: another document is on the bed; the engine loads its {} electronics documents{}", docs.len(), if docs.is_empty() { " (none: no board)" } else { "" });
        self.bed = bed;
        cx.global::<Tidying>().boards.clear();
        self.plate = plate;
        // Another plate's bench is a run of its own: a Stop of the one before does not hold it,
        // so the first want (a shown scope, Play) plays it.
        self.sim_resume = true;
        self.restart(cx, docs, same_plate);
    }

    /// Send what `now` changes against the documents the engine has or is about to load, once the
    /// engine shows it: the editors of the changed documents, and those the design diff finds
    /// (a block's definition changed shows in the parts it builds). O(documents) compares, O(lines)
    /// of changed firmware.
    fn outside_edit(&mut self, cx: &mut Cx, origin: EditOrigin, now: &fab_model::Docs) {
        let Some(before) = self.outside.as_deref().or(self.versions.back().map(|version| &*version.docs)) else { return };
        if same_files(before, now) {
            return;
        }
        let editors = edited_editors(before, now);
        let lines = firmware_lines(before, now);
        // writes in quick succession are one edit: each names its own change against the last
        match &mut self.edit_pending {
            Some((pending, _)) => {
                for editor in editors {
                    if !pending.editors.contains(&editor) {
                        pending.editors.push(editor);
                    }
                }
                for (doc, range) in lines {
                    match pending.lines.iter_mut().find(|(d, _)| *d == doc) {
                        Some((_, was)) => *was = was.start.min(range.start)..was.end.max(range.end),
                        None => pending.lines.push((doc, range)),
                    }
                }
            }
            None => {
                let shown = self.driver.snap().map(|snap| snap.design.clone());
                self.edit_pending = Some((ElecOutsideEdit { origin, label: String::new(), sites: Vec::new(), editors, lines }, shown));
            }
        }
        let _ = cx;
    }

    /// Hash pending additions and register their bytes on the pool. A newer task includes all
    /// names not yet sent, so replacing its receiver cannot lose an earlier import. A refused
    /// submission keeps the pending names for a later event. Cost on the UI: O(pending assets)
    /// name/Arc clones; the worker hashes O(asset bytes) and parses each distinct mesh once.
    fn start_assets(&mut self, cx: &mut Cx) {
        let assets = self.pending_assets.clone();
        let rx = ToUIReceiver::default();
        let tx = rx.sender();
        match cx.task_pool().submit_named(Class::Background, "elec assets added", move || {
            let set = asset_keys(&assets).into_iter().map(|(name, key)| DocSet::Asset { name, key }).collect();
            if makepad_widgets::makepad_platform::thread::checkpoint().is_ok() {
                let _ = tx.send(set);
            }
        }) {
            Ok(task) => {
                self.asset_rx = rx;
                if let Some(old) = self.asset_task.replace(task) {
                    old.cancel();
                }
            }
            Err(error) => log!("electronics assets added: {error}; the pending assets will retry"),
        }
    }

    /// Drop the engine's history, preview, commands, fills, case inputs, scene, bench, selection
    /// and drawn boards, then load `docs`. Old results reach receivers that are gone. Cost:
    /// O(units) releases and a copy of the ended proposal labels on the UI. The strand drops the old engine and inbox.
    fn restart(&mut self, cx: &mut Cx, docs: Arc<fab_model::Docs>, same_plate: bool) {
        self.next = None;
        self.flow_design = Weak::new();
        self.flow_snapshot = Weak::new();
        self.placed_step = None;
        self.place_offer = false;
        self.outline_for_place = None;
        self.place_after = None;
        cx.global::<ReviewNext>().0 = None;
        self.draft = None;
        self.draft_say = None;
        self.draft_revealed = false;
        ReqDraft::disarm_saves(cx);
        let admit = cx.global::<ReqDraft>().admit;
        self.publish_draft(cx, admit);
        // a bench call waiting on the old documents' run is answered once, as an engine call is
        let waits = std::mem::take(&mut self.status_waits).into_iter().map(|wait| wait.call)
            .chain(std::mem::take(&mut self.step_waits).into_iter().map(|wait| wait.call));
        for call in std::mem::take(&mut self.run_calls).into_iter().map(|(call, _)| call).chain(waits) {
            self.answer(Some(call), Err("the plate's electronics loaded again: the run started over".into()));
        }
        // a placement committed before the reload is answered without its checks
        for CheckWait { call, mut fields, before, reqs, .. } in std::mem::take(&mut self.check_waits) {
            use fab_ai::out;
            if before.is_some() {
                fields.push(("checks".into(), out::obj(vec![("current", out::flag(false)), ("why", out::s("the plate's electronics loaded again before the checks ran"))])));
            }
            if reqs.is_some() {
                fields.push(("requirements".into(), out::obj(vec![("current", out::flag(false)), ("why", out::s("the plate's electronics loaded again before the requirements were judged"))])));
            }
            self.answer(call, Ok(out::text(&out::S::Object(None, fields))));
        }
        self.gens.clear();
        self.done_seq = 0;
        for (_, mut states) in self.states.drain().chain(self.sheet_states.drain()) {
            states.release(cx);
        }
        self.states_from.clear();
        self.sheet_states_from.clear();
        for unit in self.drawn.drain() {
            BoardDraws::remove(cx, unit);
        }
        for task in self.case_task.take().into_iter().chain(self.req_task.take()).chain(self.bom_task.take()).chain(self.scene_task.take().map(|(_, task)| task)).chain(self.asset_task.take()) {
            task.cancel();
        }
        if let Some(mut sim) = self.sim.take() {
            sim.command(&SimCmd::Pause);
            if cx.has_global::<ElecLive>() {
                let live = &mut cx.get_global::<ElecLive>().sim;
                (live.nets, live.segs, live.parts) = (None, None, None);
            }
        }
        self.sim_benches = None;
        self.resume_after_failure = None;
        self.firmware.restart();
        if cx.has_global::<ElecLive>() {
            let live = &mut cx.get_global::<ElecLive>().sim;
            live.firmware = None;
            if !live.screens.is_empty() {
                live.screens = Arc::default();
                live.screens_key += 1;
            }
        }
        self.sim_no_bench_logged = false;
        let ended = self.driver.snap().filter(|s| same_plate && !s.proposals.is_empty()).map(|s| {
            let labels = s.proposals.iter().map(|p| p.label.as_ref()).collect::<Vec<_>>().join(", ");
            Arc::from(format!("The documents were reloaded: {labels} ended."))
        });
        let old = self.driver.reset();
        if cx.has_global::<ElecLive>() {
            let live = cx.get_global::<ElecLive>();
            if !same_plate || ended.is_some() { live.ended_proposals = ended; }
            live.proposals_reloading = true;
        }
        let retiring: Vec<_> = self.engine_calls.iter_mut().filter_map(|call| call.binding.take()).collect();
        if !retiring.is_empty() {
            self.driver.on_strand(move || {
                for (journal, ticket) in retiring { journal.unbind(ticket); }
            });
        }
        self.req_rx = ToUIReceiver::default();
        self.req_judged = None;
        self.bom_rx = Default::default();
        self.bom_design = None;
        self.req_benches.clear();
        if cx.get_global_ref::<ElecLive>().is_some() {
            cx.get_global::<ElecLive>().bom = None;
            cx.get_global::<ElecLive>().requirements = None;
        }
        self.asset_rx = ToUIReceiver::default();
        self.pending_assets.clear();
        self.case.submit(Class::Background, TaskTicket::none(), |state| *state = CaseBridge::default()).detach();
        self.case_seen = 0;
        self.env = None;
        // The new engine's first scene is seq 0 again (`load`); the old receiver is gone.
        self.scene_seq = 0;
        self.scene_started = 0;
        self.scene_shown = None;
        self.scene_input = None;
        self.scene_out = None;
        self.scene_timed = false;
        self.started = Cx::monotonic_now();
        self.gesture.clear();
        self.view = ViewState::default();
        self.view_moved = true;
        let assets = self.assets.clone();
        self.load(cx, docs, assets, Some(old));
    }

    pub fn take_draft_say(&mut self) -> Option<&'static StageSpec> { self.draft_say.take() }

    pub fn start_draft(&mut self, spec: &'static StageSpec, receipt: u64) {
        log!("fab.elec: {} draft sent to chat (receipt {receipt})", spec.label);
        self.draft = Some(Draft::new(spec, receipt));
        self.draft_revealed = false;
    }

    fn request_draft(&mut self, spec: &'static StageSpec) {
        if self.draft_say.is_none() && self.draft.as_ref().and_then(Draft::view).is_none_or(|v| v.done) {
            self.draft_say = Some(spec);
        }
    }

    pub fn sync_draft(&mut self, cx: &mut Cx, admit: Result<(), &'static str>, state: Option<(&makepad_ai_services::Status, u64)>) {
        if let (Some(draft), Some((status, seconds))) = (&mut self.draft, state) {
            draft.status(status, seconds);
        }
        self.publish_draft(cx, admit);
    }

    fn publish_draft(&mut self, cx: &mut Cx, admit: Result<(), &'static str>) {
        let view = self.draft.as_ref().and_then(Draft::view);
        let slot = self.draft.as_ref().map(|d| d.spec().slot);
        if slot != Some(REQ_STAGE.slot) && !self.draft_revealed {
            if let Some(id) = view.and_then(|v| v.review) {
                self.draft_revealed = true;
                cx.action(fab::ui::shell::RevealProposal(id));
            }
        }
        let published = cx.global::<ReqDraft>();
        if published.slot != slot || published.admit != admit || published.view.as_ref() != view {
            *published = ReqDraft { admit, slot, view: view.cloned() };
            cx.redraw_all();
        }
    }

    /// The bed the engine's documents are of.
    pub fn bed(&self) -> u64 {
        self.bed
    }

    /// The live engine can see a document edit before the model worker acknowledges the write.
    pub fn has_docs(&self) -> Option<bool> {
        self.driver.snap().map(|snap| snap.docs.is_some())
    }

    /// The bed's co-simulated chips' kept EEPROMs, as its status says them: taken once per bed
    /// (the runner's own writes come back in later statuses, and an older one must not undo a
    /// newer write).
    pub fn set_memory(&mut self, bed: u64, memory: Arc<fab_model::ElecMemory>) {
        if self.memory_bed != Some(bed) {
            self.memory_bed = Some(bed);
            self.firmware.set_memory(memory);
        }
    }

    /// The device memories the bed's runs changed, for the model host, with the bed they are of.
    pub fn take_memory(&mut self) -> Option<(u64, Arc<fab_model::ElecMemory>)> {
        self.firmware.take_memory().map(|memory| (self.bed, memory))
    }

    /// The runs' changed device memories go now, unsent ones included (the app quits, or a plate
    /// switch waits for them).
    pub fn flush_memory(&mut self) {
        self.firmware.flush_memory();
    }

    /// The runs' device memories have writes waiting to go to the model host.
    pub fn memory_pending(&self) -> bool {
        self.firmware.memory_pending()
    }

    /// This host's newest documents and its chips' memories go to the bed plate, then the model
    /// host holds a job that can replace the bed document while this host is busy or its chips'
    /// writes wait (the once-a-second send), and this host takes edits only while the bed is
    /// settled. In that order: such a job queues behind the documents and the memories (a held
    /// one makes the waiting writes go at once), so no edit or write for one plate reaches another
    /// or is lost to a switch. Called around every electronics input and once per event. Cost:
    /// two atomic loads and one short lock; a write also clones O(unconfirmed versions) Arcs.
    pub fn sync_model(&mut self, host: &mut crate::model_host::ModelHost) {
        let bed = self.bed();
        if let Some(write) = self.take_docs() {
            host.set_docs(bed, self.plate(), write);
        }
        if host.document_waits() {
            self.flush_memory();
        }
        if let Some((bed, memory)) = self.take_memory() {
            host.set_memory(bed, memory);
        }
        host.hold_document_changes(self.busy() || self.memory_pending());
        self.set_settled(host.document_settled(bed));
    }

    /// The running chip's EEPROM as the nominal run last published it.
    #[cfg(test)]
    pub(crate) fn published_eeprom(&self) -> Option<Arc<[u8]>> {
        let values = self.sim.as_ref()?.values()?;
        values.co.as_ref()?.get::<fab_elec_mcu_cosim::FwState>()?.eeprom.clone()
    }

    /// That bed's plate id, when it had one.
    pub fn plate(&self) -> Option<String> {
        self.plate.clone()
    }

    /// A command waits or a strand job runs: a job that can replace the bed document waits.
    pub fn busy(&self) -> bool {
        self.driver.busy()
    }

    /// The views are owed a scene of the bed's electronics: the bed is changing (or documents
    /// wait to replace the engine's), a command is in flight (its design may be a new one), the
    /// scene of the loaded design or of a newer one has not come, or a case change is on its way
    /// to the plate's scripts. O(1).
    pub fn scene_coming(&self) -> bool {
        !self.settled || self.outside.is_some() || self.busy()
            || self.scene_shown.is_none_or(|shown| shown < self.scene_seq)
            || self.case_task.as_ref().is_some_and(|task| !task.is_finished()) || self.env.is_some()
    }

    /// Whether edits are taken: false while the model's bed is changing (a job that can replace
    /// the bed document waits or runs, or the worker's bed is not yet this host's), so no edit
    /// meant for one plate's board reaches another.
    pub fn set_settled(&mut self, settled: bool) {
        if settled && !self.settled {
            self.edit_dropped = false;
        }
        self.settled = settled;
    }

    /// The newest changed documents and every version they may replace, once: O(versions) Arc
    /// clones. An outside change discards the pending write; restarting replaces that state.
    pub fn take_docs(&mut self) -> Option<DocsWrite> {
        let written = self.driver.take_docs()?;
        if self.outside.is_some() {
            return None;
        }
        let bases = self.versions.iter().cloned().collect();
        let newest = self.versions.back().expect("the engine has loaded documents");
        for name in newest.assets.iter().filter(|name| !written.assets.contains_key(*name)) {
            self.written_away.insert(name.clone());
        }
        self.written_away.retain(|name| !written.assets.contains_key(name));
        self.versions.push_back(Version { docs: written.docs.clone(), assets: written.assets.keys().cloned().collect() });
        Some(DocsWrite { docs: written.docs, assets: written.assets, bases })
    }

    /// The model worker took write `docs` (`HostAction::DocsLanded`, ordered after the statuses of
    /// earlier jobs): the versions written before it can no longer be on the bed, so they go. This
    /// keeps `versions` to the writes still in flight. Cost: O(versions) pointer compares.
    pub fn docs_landed(&mut self, bed: u64, docs: &Arc<fab_model::Docs>) {
        if bed != self.bed {
            return;
        }
        if let Some(i) = self.versions.iter().position(|version| Arc::ptr_eq(&version.docs, docs)) {
            drop(self.versions.drain(..i));
        }
    }

    /// Log once per bed change that an edit was not taken.
    fn drop_edit(&mut self, what: &str) {
        if !self.edit_dropped {
            self.edit_dropped = true;
            log!("electronics: {what} while another document goes on the bed is not taken");
        }
    }

    /// Scope and stimulus invalidate one lowering for the next frame, as for a bench edit.
    fn sync_bench(&mut self, cx: &mut Cx) {
        let (Some(sim), Some(snap)) = (self.sim.as_mut(), self.driver.snap()) else { return };
        let choice = cx.get_global_ref::<ElecLive>().and_then(|live| live.chosen_bench.as_ref());
        if self.sim_benches.as_ref().is_some_and(|(seen, name)| Arc::ptr_eq(seen, &snap.benches) && name.as_ref() == choice) {
            return;
        }
        self.sim_benches = Some((snap.benches.clone(), choice.cloned()));
        let name = choice.map(|s| s.as_ref());
        if let Some(bench) = fab_elec_view::snapshot::run_bench(&snap.benches, name) {
            sim.set_scope(Some(bench.out.scope.clone()));
            sim.set_take_len(bench.out.stop);
            sim.set_take_live(bench.out.live);
            sim.set_bench(bench.out.spec.clone());
            // the bench's expectations, judged on its runs (the Bench editor and elec.expect.*)
            sim.set_expects(bench.out.expects.clone());
            // Firmware follows the completed lowering after sim.frame below.
        } else {
            let failed = name.is_some_and(|name| snap.benches.iter().any(|b| b.out.name == name));
            if failed && self.resume_after_failure.is_none() {
                self.resume_after_failure = Some(sim.playing());
                sim.command(&SimCmd::Stop);
            }
            sim.set_scope(None);
            sim.set_take_len(None);
            sim.set_take_live(false);
            sim.set_bench(Default::default());
            sim.set_expects(Vec::new());
            if failed {
                cx.get_global::<ElecLive>().sim.stop(sim.status().into());
                return;
            }
            if !self.sim_no_bench_logged {
                log!("electronics: the design has no bench to run; using the default scope and stimulus");
                self.sim_no_bench_logged = true;
            }
        }
        if self.resume_after_failure.take() == Some(true) {
            sim.command(&SimCmd::Play);
        }
    }

    fn ensure_sim(&mut self) {
        if self.sim.is_none() {
            let mut sim = SimHost::new();
            // the firmware glue reads every lowering this host takes in: the host knows it from the
            // start, so a first lowering taken in by the step that asked for it (before the glue's
            // first frame) still waits for its firmware's first build
            sim.cosim_building(None, false);
            for (&id, rows) in &self.sim_probes {
                sim.act(&SimAction::Probes { id, rows: rows.clone() });
            }
            self.sim = Some(sim);
        }
    }

    /// An action batch's wants of the bench (the transport and shown scopes), then every SimAction and
    /// the shared time cursor (ViewAction::Cursor) to the bench, if it is made. The first want
    /// makes it (it lowers on the pool and plays), and the run it plays is the transport's from then
    /// on: a scope going off screen (another layout, another workspace) never pauses it, and the
    /// device in a 3D view plays on. Only Pause and Stop end it. A Stop ends the run and takes its
    /// state off every view (`SimLive::stop`); no later want plays it again until Play.
    fn bench_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let was = !self.sim_wants.is_empty();
        let mut stopped = false;
        for action in actions {
            match action.downcast_ref::<SimAction>() {
                Some(SimAction::ShowScope { id, .. }) => {
                    self.sim_wants.insert(*id);
                }
                Some(SimAction::HideScope { id }) => {
                    self.sim_wants.remove(id);
                }
                // a net being heard keeps the bench running, as a visible scope does
                Some(SimAction::Listen { id, .. }) => {
                    self.sim_wants.insert(*id);
                }
                Some(SimAction::Unlisten { id }) => {
                    self.sim_wants.remove(id);
                }
                Some(SimAction::Cmd(SimCmd::Play | SimCmd::Step(_) | SimCmd::StepFw(_) | SimCmd::SetRate(_))) => {
                    self.sim_wants.insert(TRANSPORT_WANT);
                }
                Some(SimAction::Cmd(SimCmd::Stop)) => {
                    self.sim_wants.remove(&TRANSPORT_WANT);
                    stopped = true;
                }
                Some(SimAction::Probes { id, rows }) => {
                    if rows.is_empty() {
                        self.sim_probes.remove(id);
                    } else {
                        self.sim_probes.insert(*id, rows.clone());
                    }
                }
                _ => {}
            }
        }
        let wanted = !self.sim_wants.is_empty();
        if wanted { self.ensure_sim(); }
        self.sync_bench(cx);
        let Some(sim) = self.sim.as_mut() else { return };
        if let Some(resume) = &mut self.resume_after_failure {
            // Keep scope sinks and their subscriptions across the failure, ready for the next bench.
            if !was && wanted && self.sim_resume {
                *resume = true;
                self.sim_wants.insert(TRANSPORT_WANT);
            }
            for action in actions.iter().filter_map(|a| a.downcast_ref::<SimAction>()) {
                match action {
                    SimAction::Cmd(SimCmd::Play) => *resume = true,
                    SimAction::Cmd(SimCmd::Stop | SimCmd::Pause | SimCmd::Hold) => *resume = false,
                    SimAction::Cmd(_) => {}
                    _ => sim.act(action),
                }
            }
            if stopped { self.sim_resume = false; }
            return;
        }
        let mut forwarded = actions.iter().any(|action| action.downcast_ref::<SimAction>().is_some()
            || matches!(action.downcast_ref::<ViewAction>(), Some(ViewAction::Cursor(_))));
        // Play first, so an explicit Pause or Step in this batch remains the last command.
        if !was && wanted && self.sim_resume {
            sim.command(&SimCmd::Play);
            self.sim_wants.insert(TRANSPORT_WANT);
            forwarded = true;
        }
        sim.handle_actions(actions);
        if stopped {
            self.sim_resume = false;
            if cx.has_global::<ElecLive>() {
                cx.get_global::<ElecLive>().sim.stop(sim.status().into());
            }
            forwarded = true;
        }
        if forwarded {
            cx.new_next_frame();
        }
    }

    #[cfg(test)]
    pub fn event(&mut self, cx: &mut Cx, event: &Event) -> bool {
        self.event_with_flow(cx, event, &mut None)
    }

    /// Once per event, before widgets. True when the shown snapshot or item states changed.
    pub fn event_with_flow(&mut self, cx: &mut Cx, event: &Event, accepted: &mut Option<(String, String)>) -> bool {
        let mut flow_changed = false;
        if let Event::Actions(actions) = event {
            if actions.iter().any(|a| a.downcast_ref::<ReviewAction>() == Some(&ReviewAction::DismissNext)) {
                *accepted = None;
                self.place_offer = false;
                flow_changed = true;
            }
        }
        if let Some(journal) = &self.journal { journal.plate().retry_worker(); }
        self.firmware.flash_event(cx, event);
        self.firmware.radio_event(cx, event);
        self.group_selected_in_batch = false;
        if let Event::Actions(actions) = event {
            for answer in actions.iter().filter_map(|action| action.downcast_ref::<crate::elec_mic::MicAnswer>()) {
                self.answer(Some(answer.call), answer.result.clone().map(|()| {
                    use fab_ai::out;
                    out::text(&out::obj(vec![("playing", out::flag(true))]))
                }));
            }
            for request in actions.iter().filter_map(|a| a.downcast_ref::<fab_elec_view::bom::Request>()) {
                use fab_elec_view::bom::Request;
                match request {
                    Request::Run(name, args) => self.run_action(cx, name, args.clone(), By::Person, None),
                    Request::Reload => {
                        self.read_rates(cx);
                        self.price_jobs.push_back((None, LibraryJob::Load));
                    }
                    Request::PreviewCsv(path) => {
                        cx.global::<fab_elec_view::bom::PricePanels>().draft = None;
                        self.price_jobs.push_back((None, LibraryJob::Preview(path.clone())));
                        cx.redraw_all();
                    }
                    Request::Import(draft, columns) => {
                        if cx.global::<fab_elec_view::bom::PricePanels>().draft.as_ref().is_some_and(|d| Arc::ptr_eq(d, draft)) {
                            cx.global::<fab_elec_view::bom::PricePanels>().draft = None;
                            self.price_jobs.push_back((None, LibraryJob::Import(draft.clone(), columns.clone())));
                        }
                    }
                    Request::Settings(settings) => self.price_jobs.push_back((None, LibraryJob::Settings(settings.clone()))),
                    Request::Review(id, approved) => {
                        if self.price_proposals.front().is_some_and(|(call, _)| call.reply == Some(*id)) {
                            let (call, proposal) = self.price_proposals.pop_front().unwrap();
                            if *approved { self.price_jobs.push_back((Some(call), LibraryJob::Save(proposal.accept()))); }
                            else { self.answer(Some(call), Err("Price declined".into())); }
                            self.show_price_review(cx);
                        }
                    }
                    Request::Group(group) => { self.bom_group = *group; self.bom_design = None; }
                    Request::Quantity(q) => { self.bom_quantity = *q; self.bom_design = None; }
                }
            }
            for press in actions.iter().filter_map(|a| a.downcast_ref::<StitchPress>()) {
                self.queue_action(cx, StitchPress::ACTION, press.args.clone(), By::Person, Some(EngineCaller::BoardEdit(press.tag)));
            }
            for press in actions.iter().filter_map(|a| a.downcast_ref::<BoardEditPress>()) {
                self.queue_action(cx, press.action, press.args.clone(), By::Person, Some(EngineCaller::BoardEdit(press.tag)));
            }
            // Board strip commands run as the person on the pane's board.
            for action in actions.iter().filter_map(|action| action.downcast_ref::<fab_elec_view::board::tools::BoardStripAction>()) {
                use fab_elec_view::board::tools::BoardStripAction;
                match action {
                    BoardStripAction::Tidy { unit, parts } => {
                        let Some(unit) = self.driver.snap().and_then(|snap| snap.design.unit(*unit)) else { continue };
                        let mut args = vec![("unit".into(), unit.name.clone())];
                        if !parts.is_empty() {
                            let Some(names) = parts.iter().map(|id| unit.circuit.comps.get(id.ix()).map(|c| c.refdes.as_str()))
                                .collect::<Option<Vec<_>>>() else { continue };
                            args.push(("parts".into(), names.join(",")));
                        }
                        self.queue_action(cx, "elec.place", args, By::Person, Some(EngineCaller::Tidy { bed: self.bed, unit: unit.id }));
                    }
                    BoardStripAction::Export(unit) => {
                        let name = self.driver.snap().and_then(|snap| snap.design.unit(*unit)).map(|unit| unit.name.clone());
                        self.run_action(cx, "elec.export", name.map(|name| ("board".to_string(), name)).into_iter().collect(), By::Person, None);
                    }
                    _ => {}
                }
            }
            use fab_elec_view::explorer::tools::StripAction;
            for action in actions.iter().filter_map(|a| a.downcast_ref::<StripAction>()) {
                match action {
                    StripAction::DraftArchitecture => self.request_draft(&ARCH_STAGE),
                    StripAction::DraftSchematic => self.request_draft(&SCHEMATIC_STAGE),
                    _ => {}
                }
            }
            use fab_elec_view::library::LibraryAction;
            for action in actions.iter().filter_map(|a| a.downcast_ref::<LibraryAction>()) {
                match action {
                    LibraryAction::ChooseParts => self.request_draft(&PARTS_STAGE),
                    LibraryAction::Remember { pinned, .. } => {
                        self.library_pinned = pinned.iter().map(|key| (key.lib.clone(), key.name.clone())).collect();
                    }
                    LibraryAction::Arm(_) | LibraryAction::Place { .. } => {}
                }
            }
            for action in actions.iter().filter_map(|a| a.as_widget_action()?.action.downcast_ref::<ReqAction>()) {
                match action {
                    ReqAction::Slicer => cx.action(fab::ui::shell::ShowPanel(fab::ui::editors::Editor::Slicer)),
                    ReqAction::Draft => self.request_draft(&REQ_STAGE),
                    ReqAction::Review(id) => cx.action(fab::ui::shell::RevealProposal(*id)),
                    ReqAction::Run { action, args, bench } => {
                        if let Some(name) = bench {
                            let Some(live) = cx.get_global_ref::<ElecLive>() else { continue };
                            if !fab_elec_view::snapshot::run_bench(&live.snap.benches, Some(name)).is_some_and(|b| b.out.name == *name) { continue; }
                            let name: Arc<str> = Arc::from(name.as_str());
                            let project = live.title.clone();
                            cx.get_global::<ElecLive>().chosen_bench = Some(name.clone());
                            cx.action(fab_elec_view::live::transport::BenchChosen { project, name });
                            self.ensure_sim();
                            self.sync_bench(cx);
                            // Mark the chosen lowering wanted before the counted check can read the old one.
                            if let (Some(sim), Some(design)) = (self.sim.as_mut(), self.driver.sim_design()) {
                                sim.commit(design);
                            }
                            cx.new_next_frame();
                        }
                        self.run_action(cx, action, args.clone(), By::Person, None);
                    }
                }
            }
            // EXPECTATIONS' Check bench: the person's `elec.bench.run`; Stop check stops it
            for trace in actions.iter().filter_map(|action| action.downcast_ref::<fab_elec_view::live::transport::TraceAction>()) {
                use fab_elec_view::live::transport::TraceAction;
                match trace {
                    TraceAction::Save => self.run_action(cx, "elec.capture.save", Vec::new(), By::Person, None),
                    TraceAction::Open(path) => self.run_action(cx, "elec.capture.open", vec![("path".into(), path.clone())], By::Person, None),
                    TraceAction::Close => self.run_action(cx, "elec.capture.close", Vec::new(), By::Person, None),
                    TraceAction::List => self.list_traces(cx),
                }
            }
            for press in actions.iter().filter_map(|action| action.downcast_ref::<CheckBench>()) {
                match press {
                    CheckBench::Start => self.run_action(cx, fab_elec_simhost::actions::BENCH_RUN.name, Vec::new(), By::Person, None),
                    CheckBench::Stop => self.stop_check(cx),
                }
            }
            // an outside edit's sites flash, whoever sent it (a reload's diff, an AI commit)
            for edit in actions.iter().filter_map(|action| action.downcast_ref::<ElecOutsideEdit>()) {
                let now = Cx::monotonic_now();
                self.flashes.extend(edit.sites.iter().map(|site| (site.clone(), now)));
                self.view_moved |= !edit.sites.is_empty();
            }
            for action in actions.iter().rev() {
                let widget = action.as_widget_action();
                if let Some(group) = widget.and_then(|w| w.action.downcast_ref::<ViewState>()) {
                    self.view.clone_from(group);
                    self.view_moved = true;
                    self.group_selected_in_batch = true;
                    break;
                }
                let focus = widget.and_then(|w| w.action.downcast_ref::<ViewAction>()).or_else(|| action.downcast_ref::<ViewAction>());
                if matches!(focus, Some(ViewAction::Focus(_) | ViewAction::Unfocus)) { break; }
            }
            self.bench_actions(cx, actions);
            for erase in actions.iter().filter_map(|action| action.downcast_ref::<fab_elec_view::firmware::FirmwareErase>()) {
                if let Some(sim) = self.sim.as_mut() {
                    self.firmware.erase(cx, sim, &erase.0);
                }
            }
            for choose in actions.iter().filter_map(|action| action.downcast_ref::<fab_elec_view::firmware::FirmwareFlashChoose>()) {
                self.firmware.flash_choose(cx, &choose.0);
            }
            if actions.iter().any(|action| action.downcast_ref::<fab_elec_view::firmware::FirmwareFlash>().is_some()) {
                self.firmware.flash(cx);
            }
            if actions.iter().any(|action| action.downcast_ref::<fab_elec_view::firmware::FirmwareFlashRead>().is_some()) {
                self.firmware.flash_read(cx);
            }
            if actions.iter().any(|action| action.downcast_ref::<fab_elec_view::firmware::FirmwareBackup>().is_some()) {
                self.firmware.backup(cx);
            }
            if actions.iter().any(|action| action.downcast_ref::<fab_elec_view::firmware::FirmwareMonitor>().is_some()) {
                self.firmware.monitor(cx);
            }
            if actions.iter().any(|action| action.downcast_ref::<fab_elec_view::firmware::FirmwareRadioGet>().is_some()) {
                self.firmware.radio_get(cx);
            }
            if actions.iter().any(|action| action.downcast_ref::<fab_elec_view::firmware::FirmwareRadioCancel>().is_some()) {
                self.firmware.radio_cancel();
            }
        }
        self.pump_imports(cx);
        if !self.typing.is_empty() && self.settled && self.outside.is_none() {
            for text in std::mem::take(&mut self.typing) {
                let _ = self.driver.act(text);
            }
        }
        if !self.held_calls.is_empty() || self.text_check.is_some() {
            self.release_calls(cx);
        }
        let mut publications = Vec::new();
        let mut changed = self.driver.drain(cx, &mut |cx, tx, message| {
            match message {
                Drained::Snapshot { snap, first } => {
                    if let Some(draft) = &mut self.draft { draft.snapshot(&snap.proposals); }
                    if cx.has_global::<ElecLive>() && cx.get_global::<ElecLive>().end_invalid_preview(snap) {
                        BoardDraws::keep_preview(cx, None, snap);
                        cx.redraw_all();
                    }
                    for call in &mut self.engine_calls {
                        if let Some(EngineCaller::Proposal { slot, docs }) = &mut call.call {
                            if let Some(view) = snap.proposals.iter().find(|p| p.slot.as_ref() == slot.as_str()) {
                                docs.entry(view.id.0).or_insert_with(|| view.docs.clone());
                            }
                        }
                    }
                    if first {
                        log!("electronics: the engine's first snapshot {:.0} ms after the host started", (Cx::monotonic_now() - self.started) * 1e3);
                        if let Some((mut edit, before)) = self.edit_pending.take() {
                            let changes = before.map(|before| fab_elec_view::live::edit_diff::design_changes(&before, &snap.design, &edit.lines)).unwrap_or_default();
                            for editor in changes.editors {
                                if !edit.editors.contains(&editor) {
                                    edit.editors.push(editor);
                                }
                            }
                            edit.label = if changes.label.is_empty() { edited_words(&edit.editors) } else { changes.label };
                            edit.sites = changes.sites;
                            // a change nothing shows (a comment in a block's definition) is no edit
                            if !edit.label.is_empty() {
                                log!("electronics: an outside edit ({:?}): {}, {} sites", edit.origin, edit.label, edit.sites.len());
                                cx.action(edit);
                            }
                        }
                    }
                    // The first committed generation can be zero too.
                    if first || snap.design.generation != self.case_seen {
                        let design = snap.design.clone();
                        let generation = design.generation;
                        self.case_seen = generation;
                        let tx = tx.clone();
                        let task = self.case.submit(Class::Background, TaskTicket::none(), move |bridge| {
                            if let Some(update) = bridge.cover(design) { tx.send(FromEngine::Case(update)); }
                        });
                        self.case_task = Some(task);
                    }
                    // The plate scene is the live design's, as the board drawing is
                    // (`publish_boards`): a dragged part's body moves with the preview, not at the
                    // drop. A drag's moved bodies are posed straight from its gesture (`act`); the
                    // scene with meshes, outline and holes comes from one scene_of on the pool
                    // at a time. A running one is never cancelled for a newer sample: it finishes
                    // and shows, and the newest live design asked for since starts the next
                    // after the drain (`start_scene`), so a drag faster than scene_of still lands
                    // a scene every scene_of.
                    let live = snap.live();
                    if self.scene_input.is_none() {
                        // The first snapshot's design is the loaded one: `start` builds its scene.
                        // No earlier plate's drag poses outlive it (an empty set clears them).
                        self.scene_input = Some(Arc::downgrade(live));
                        self.poses_out = Some(Arc::from([]));
                    } else if !self.scene_input.as_ref().is_some_and(|input| std::ptr::eq(input.as_ptr(), Arc::as_ptr(live))) {
                        self.scene_input = Some(Arc::downgrade(live));
                        self.scene_seq += 1;
                    }
                    // Release changed input mirrors while the old snapshot still owns them,
                    // so retiring it cannot leave the last board reference on the UI.
                    self.states_from.retain(|unit, (board, violations)| {
                        Arc::ptr_eq(violations, &snap.violations.value) && snap.live().units.iter().any(|u| {
                            u.id == *unit && u.board.as_ref().is_some_and(|b| Arc::ptr_eq(board, b))
                        })
                    });
                    self.sheet_states_from.retain(|unit, (index, violations)| {
                        Arc::ptr_eq(violations, &snap.violations.value) && snap.sheets.iter().any(|s| {
                            s.unit == Some(*unit) && Arc::ptr_eq(index, &s.value)
                        })
                    });
                }
                Drained::Host { msg, shown } => match msg {
                    FromEngine::Accepted(slot, label) => {
                        self.place_offer = false;
                        *accepted = Some((slot, label));
                        flow_changed = true;
                    }
                    FromEngine::FillWait(wait) => cx.action(wait),
                    FromEngine::Loaded { boards, doc_load_rev } => {
                        self.doc_load_rev = doc_load_rev;
                        if !shown {
                            for board in boards {
                                self.drawn.insert(board.unit);
                                BoardDraws::set_board(cx, board, self.no_fills.clone());
                            }
                            log!("electronics: the loaded boards handed to the drawing {:.0} ms after the host started", (Cx::monotonic_now() - self.started) * 1e3);
                            return true;
                        }
                    }
                    FromEngine::Case(CaseUpdate::Set { generation, env }) => self.env = Some((generation, env)),
                    FromEngine::Case(CaseUpdate::Checked { run, commands, failed }) => publications.push((run, commands, failed)),
                    FromEngine::Scene { seq, scene, committed } => {
                        // One scene job at a time: when this was it, a newer live design asked for
                        // while it ran starts the next after the drain. (The loaded design's
                        // scene, seq 0, is no job of this host's.)
                        if self.scene_task.as_ref().is_some_and(|(running, _)| *running == seq) {
                            self.scene_task = None;
                        }
                        if self.scene_shown.is_some_and(|shown| seq <= shown) {
                            return false;
                        }
                        self.scene_shown = Some(seq);
                        if !self.scene_timed {
                            self.scene_timed = true;
                            log!("electronics: the plate's first scene {:.0} ms after the host started", (Cx::monotonic_now() - self.started) * 1e3);
                        }
                        self.scene_out = Some(scene);
                        self.scene_committed = committed;
                    }
                },
            }
            false
        });
        // A call's answer comes with the step that committed it; a first snapshot or a gesture's
        // end lets held calls go. O(calls waiting), nothing when none waits.
        self.note_generation();
        if !self.engine_calls.is_empty() || !self.read_calls.is_empty() || !self.export_calls.is_empty() {
            self.finish_calls(cx);
        }
        if !self.check_waits.is_empty() {
            self.finish_checks();
        }
        if self.check.is_some() {
            self.pump_check(cx);
        }
        if self.scope.started() {
            self.scope_pump(cx);
        }
        if !self.held_calls.is_empty() || self.text_check.is_some() {
            self.release_calls(cx);
        }
        while let Ok(set) = self.asset_rx.try_recv() {
            let mut added = fab_model::ElecAssets::new();
            if let Some(task) = self.asset_task.take() {
                task.detach();
            }
            for change in &set {
                if let DocSet::Asset { name, .. } = change {
                    if let Some(bytes) = self.pending_assets.remove(name) {
                        if self.journal.is_some() { added.insert(name.clone(), bytes); }
                    }
                }
            }
            if let Some(journal) = self.journal.clone().filter(|_| !added.is_empty()) {
                self.driver.on_strand(move || journal.assets_added(added));
            }
            self.driver.push(Cmd::Docs { set, label: "assets added".into(), by: By::default(), ticket: None });
        }
        if self.asset_task.is_none() && !self.pending_assets.is_empty() && self.outside.is_none() {
            self.start_assets(cx);
        }
        // The one scene job, for the newest live design asked for since the last one started.
        if self.scene_task.is_none() && self.scene_started < self.scene_seq {
            if let Some(snap) = self.driver.snap().cloned() {
                self.start_scene(cx, snap.live().clone(), snap.preview.is_none());
            }
        }
        // The drag is over once the engine's design has its edit (or is back without it): its
        // moved bodies take that design's poses at once (a refused commit puts them back too),
        // until that design's scene replaces them.
        if !self.gesture.is_empty() && !self.driver.previewing() {
            if let Some(snap) = self.driver.snap() {
                let still: Vec<_> = self.gesture.drain(..).map(|(unit, item)| (unit, item, P::new(0, 0))).collect();
                self.poses_out = Some(moved_poses(snap.live(), &still).into());
            }
        }
        if std::mem::take(&mut self.price_review_changed) { self.show_price_review(cx); }
        self.pump_prices(cx);
        if let Ok(rates) = self.rates_rx.try_recv() {
            self.rates = Some(rates);
            self.rates_task = None;
            self.bom_design = None;
        }
        let mut judged = false;
        while let Ok(newer) = self.req_rx.try_recv() {
            if cx.get_global_ref::<ElecLive>().is_some() {
                cx.get_global::<ElecLive>().requirements = newer.shown.clone();
                makepad_widgets::SignalToUI::set_ui_signal();
            }
            self.req_judged = Some(newer);
            judged = true;
        }
        if judged {
            self.finish_reqs();
        }
        for (run, commands, failed) in publications {
            self.req_app.case_run = Some(run);
            // A failed evaluation leaves the case rows stale, saying why, until one succeeds.
            self.req_app.case_failed = failed;
            for cmd in commands { self.driver.push(cmd); }
            self.rejudge(cx);
        }
        if let Some(words) = self.driver.take_place_notice() {
            self.notices.push((NoticeView::Board, Some(words)));
        }
        // A counted check is current while the lowering it ran on runs: judge again when it moves.
        let lowering = self.sim.as_ref().map(SimHost::generation);
        if lowering != self.req_lowering {
            self.req_lowering = lowering;
            if !self.req_benches.is_empty() {
                self.rejudge(cx);
            }
        }
        if self.outside.is_some() && self.driver.idle() {
            let docs = self.outside.take().expect("the bed's outside documents");
            self.restart(cx, docs, true);
            changed = true;
        }
        self.driver.kick();
        changed |= self.driver.mark_backlog();
        if changed {
            if let Some(snap) = self.driver.show(cx) {
                if let Some(draft) = &mut self.draft { draft.snapshot(&snap.proposals); }
                cx.get_global::<ElecLive>().proposals_reloading = false;
                self.publish_boards(cx, &snap);
                self.judge_requirements(cx, &snap);
                #[cfg(debug_assertions)]
                self.check_row_owners(cx);
            }
        }
        if changed || judged || flow_changed {
            if let Some(snap) = self.driver.snap() {
                if let (Some(job), Some(commit)) = (&snap.job, &snap.last_commit) {
                    if job.end == Some(fab_elec_view::snapshot::JobEnd::Finished)
                        && commit.tag == Some(job.status.job.tag()) && self.placed_step != Some(commit.seq)
                        && self.driver.job_metrics().is_some_and(|m| m.place.is_some()) {
                        self.placed_step = Some(commit.seq);
                        self.place_offer = true;
                    }
                }
            }
            self.sync_flow(cx, accepted.as_ref(), judged || flow_changed);
            if !self.held_calls.is_empty() { self.release_calls(cx); }
        }
        self.finish_outline(cx);
        if cx.has_global::<ElecLive>() {
            let live = cx.get_global::<ElecLive>();
            let book = self.price_book.as_ref().and_then(|result| result.as_ref().ok());
            if !Arc::ptr_eq(&live.imported_catalog, &self.imported_catalog)
                || live.price_book.as_ref().map(Arc::as_ptr) != book.map(Arc::as_ptr)
            {
                live.imported_catalog = self.imported_catalog.clone();
                live.price_book = book.cloned();
                cx.redraw_all();
            }
        }
        // The committed design, as elec.bom.read reads: a drag's previews would rebuild the sheet
        // and the board facts on every step.
        if let Some(design) = self.driver.snap().map(|s| s.design.clone()) {
            if self.rates.is_some() && self.price_book.is_some() && self.bom_design.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &design)) {
                self.build_bom(cx, design);
            }
        }
        if let Ok(shown) = self.bom_rx.try_recv() {
            if cx.has_global::<ElecLive>() {
                cx.get_global::<ElecLive>().bom = Some(shown);
                cx.redraw_all();
            }
        }
        // a flash fades a step each frame: every unit's states are written again until it ends
        let now = Cx::monotonic_now();
        self.flashes.retain(|(_, at)| now - at < fab_elec_view::firmware::FLASH_SECONDS);
        if !self.flashes.is_empty() {
            self.view_moved |= matches!(event, Event::NextFrame(_));
            cx.new_next_frame();
        }
        let flash_level = |at: f64| (1.0 - (now - at) / fab_elec_view::firmware::FLASH_SECONDS).clamp(0.0, 1.0) as f32;
        if changed || self.view_moved {
            if let Some(snap) = self.driver.snap() {
                let mut owners = HashSet::new();
                for unit in &snap.live().units {
                    let Some(board) = &unit.board else { continue };
                    owners.insert(unit.id);
                    let moved = self.states_from.get(&unit.id).is_none_or(|(was_board, was_violations)| {
                        !Arc::ptr_eq(was_board, board) || !Arc::ptr_eq(was_violations, &snap.violations.value)
                    });
                    if self.view_moved || moved {
                        let states = self.states.entry(unit.id).or_insert_with(ItemStates::new);
                        let mut flashed = Vec::new();
                        if !self.flashes.is_empty() {
                            let parts = part_rows(board);
                            let mut rows = Vec::new();
                            for (site, at) in &self.flashes {
                                board_rows(unit.id, board, &parts, site, &mut rows);
                                flashed.extend(rows.drain(..).map(|row| (row, flash_level(*at))));
                            }
                        }
                        states.write(board.next_item as usize, with_flash(board_texels(unit.id, board, &snap.violations.value, &self.view), &flashed));
                        changed |= states.is_dirty();
                        self.states_from.insert(unit.id, (board.clone(), snap.violations.value.clone()));
                    }
                }
                // A departed unit's row texture is released here: Drop has no Cx.
                self.states.retain(|unit, states| owners.contains(unit) || { states.release(cx); false });
                self.states_from.retain(|unit, _| owners.contains(unit));
                // Each unit once, with the rows of the state it shows: a circuit preview's own index
                // and circuit together (Fable H1), else the committed pair.
                let mut sheet_owners = HashSet::new();
                for unit in &snap.live().units {
                    let Some(sheet) = snap.of(&snap.sheets, unit.id) else { continue };
                    sheet_owners.insert(unit.id);
                    let index = &sheet.value;
                    let moved = self.sheet_states_from.get(&unit.id).is_none_or(|(was_index, was_violations)| {
                        !Arc::ptr_eq(was_index, index) || !Arc::ptr_eq(was_violations, &snap.violations.value)
                    });
                    if self.view_moved || moved {
                        let states = self.sheet_states.entry(unit.id).or_insert_with(ItemStates::new);
                        let mut flashed = Vec::new();
                        let mut rows = Vec::new();
                        for (site, at) in &self.flashes {
                            sheet_rows(unit.id, &unit.circuit, unit.board.as_deref(), &index.rows, site, &mut rows);
                            flashed.extend(rows.drain(..).map(|row| (row, flash_level(*at))));
                        }
                        states.write(index.count as usize, with_flash(sheet_texels(unit.id, &unit.circuit, unit.board.as_deref(), &index.rows, &snap.violations.value, &self.view), &flashed));
                        changed |= states.is_dirty();
                        self.sheet_states_from.insert(unit.id, (index.clone(), snap.violations.value.clone()));
                    }
                }
                self.sheet_states.retain(|unit, states| sheet_owners.contains(unit) || { states.release(cx); false });
                self.sheet_states_from.retain(|unit, _| sheet_owners.contains(unit));
                if cx.has_global::<ElecLive>() {
                    cx.get_global::<ElecLive>().states.retain(|(of, _)| match of {
                        StatesOf::Board(unit) => owners.contains(unit),
                        StatesOf::Schematic(unit) => sheet_owners.contains(unit),
                    });
                }
            }
            self.view_moved = false;
        }
        if matches!(event, Event::Draw(_) | Event::Signal | Event::NextFrame(_)) {
            self.sync_bench(cx);
            if let (Some(snap), Some(design), Some(sim)) = (self.driver.snap(), self.driver.sim_design(), self.sim.as_mut()) {
                // On signals and frames while a run is wanted, after ElecLive.snap is set: the bench notes a new
                // committed generation (or a value-only preview's: a value dragged is heard while it
                // moves), steps and uploads its rows into ElecLive.sim.
                let can_run = self.resume_after_failure.is_none();
                let waiting_for_bench = self.check.as_ref().is_some_and(|c| c.generation.is_none());
                if can_run && (!self.sim_wants.is_empty() || waiting_for_bench) && sim.frame(cx, design, matches!(event, Event::NextFrame(_))) {
                    cx.new_next_frame();
                }
                changed |= self.firmware.frame(cx, sim, snap, &self.assets, can_run);
                if !can_run {
                    // With no simulation frame, the output still needs to hush the stopped take.
                    fab_elec_view::live::listen::frame(cx);
                }
            }
        }
        // a transport call's batch went through `bench_actions` above; a wait is checked as the
        // run's status moves. Nothing when no call waits.
        if !self.run_calls.is_empty() && matches!(event, Event::Actions(actions)
            if actions.iter().any(|action| matches!(action.downcast_ref::<SimAction>(), Some(SimAction::Cmd(_)))))
        {
            self.finish_run_calls();
        }
        if !self.status_waits.is_empty() {
            self.note_generation();
            self.check_waits();
        }
        if !self.step_waits.is_empty() {
            self.check_steps();
        }
        if matches!(event, Event::Draw(_)) && cx.has_global::<ElecLive>() {
            let owners = self.states.iter_mut().map(|(&unit, states)| (StatesOf::Board(unit), states))
                .chain(self.sheet_states.iter_mut().map(|(&unit, states)| (StatesOf::Schematic(unit), states)));
            for (of, states) in owners {
                let missing = cx.get_global::<ElecLive>().item_states(of).is_none();
                if states.take_dirty() || missing {
                    let texture = states.texture(cx);
                    let live = cx.get_global::<ElecLive>();
                    if let Some((_, old)) = live.states.iter_mut().find(|(owner, _)| *owner == of) {
                        *old = texture;
                    } else {
                        live.states.push((of, texture));
                    }
                }
            }
        }
        changed
    }

    /// Hands every board of the live design (the preview while one is live) and its newest fills
    /// to the shared drawing; units gone from the design leave it. Views only read
    /// `BoardDraws::current`. The loaded boards are drawn first, without fills.
    fn publish_boards(&mut self, cx: &mut Cx, snap: &DesignSnapshot) {
        let mut shown = HashSet::with_capacity(self.drawn.len());
        for unit in &snap.live().units {
            let Some(board) = &unit.board else { continue };
            let fills = snap.of(&snap.fills, unit.id).map_or_else(|| self.no_fills.clone(), |t| t.value.clone());
            BoardDraws::set_board(cx, board.clone(), fills);
            shown.insert(unit.id);
        }
        for gone in self.drawn.difference(&shown) {
            BoardDraws::remove(cx, *gone);
        }
        self.drawn = shown;
    }

    /// Debug builds: every owner of live rows must be a pane or drawing this host holds. A board's
    /// copper (`Copper(unit)`) belongs to the shared drawing while the unit is drawn, a sheet's
    /// (`Sheet(unit, _)`, the Circuit tab's explorer) while the shown snapshot has the unit; any
    /// other is a stray: a pane dropped without its
    /// `release(cx)` (Drop has no Cx). A pane that registers rows adds its owners here when it
    /// comes to Fab. Cost O(owners) per shown snapshot in debug builds; nothing in release builds.
    #[cfg(debug_assertions)]
    fn check_row_owners(&self, cx: &mut Cx) {
        if !cx.has_global::<ElecLive>() {
            return;
        }
        let sim = &cx.get_global::<ElecLive>().sim;
        let strays: Vec<_> = sim.trees.owners().filter(|owner| match owner {
            fab_elec_view::live::segs::TreeOwner::Copper(unit) => !self.drawn.contains(unit),
            fab_elec_view::live::segs::TreeOwner::Sheet(unit, _) => !self.driver.snap().is_some_and(|snap| snap.design.unit(*unit).is_some()),
        }).collect();
        for owner in &strays {
            log!("electronics: live rows owned by {owner:?}, which this host no longer holds");
        }
        debug_assert!(strays.is_empty(), "live rows owned by {strays:?}, which this host no longer holds: a pane dropped without release(cx)?");
    }

    /// The model's new host inputs, once per moved board input.
    pub fn take_env(&mut self) -> Option<(u64, ScriptEnv)> {
        self.env.take()
    }

    /// True from a view's preview action until the engine's snapshot shows no preview after its
    /// commit or cancel: an edit is moving what the views draw.
    pub fn previewing(&self) -> bool {
        self.driver.previewing()
    }

    /// The live design's new plate scene (the preview's while one is live), once per completed
    /// scene task.
    pub fn take_scene(&mut self) -> Option<Arc<ElecScene>> {
        self.scene_out.take()
    }

    /// The parts the views have selected (`ViewState::selected`): a part, one of its pins, pads,
    /// body or ports, or its placement on a board. What the 3D views ring. O(selection).
    pub fn selected_parts(&self) -> Vec<CompRef> {
        let board = |unit: BoardId| self.driver.snap()
            .and_then(|snap| snap.live().units.iter().find(|u| u.id == unit))
            .and_then(|u| u.board.as_deref());
        self.view.selected.iter().filter_map(|sel| match sel {
            Sel::Comp(c) | Sel::Feature(FeatureRef::Part(c) | FeatureRef::Pad(c, _) | FeatureRef::Body(c) | FeatureRef::Port(c, _)) => Some(*c),
            Sel::Pin(p) => Some(CompRef { board: p.board, comp: p.comp }),
            Sel::Item(unit, item) => {
                let board = board(*unit)?;
                match board.locate(*item)? {
                    (ItemKind::Placed, i) => board.placed.get(i).map(|p| CompRef { board: *unit, comp: p.comp }),
                    _ => None,
                }
            }
            _ => None,
        }).collect()
    }

    /// The scene `take_scene` gave last was built from the committed design (no preview in it):
    /// once the 3D views have it prepared, it replaces a finished drag's poses.
    pub fn scene_committed(&self) -> bool {
        self.scene_committed
    }

    /// A drag's newest body poses (its moved parts', from the gesture; at its end, the engine's),
    /// once: what the 3D views move the bodies by before the design's scene lands. Empty: a load,
    /// no drag poses any more.
    pub fn take_poses(&mut self) -> Option<Arc<[(Sel, Xform3)]>> {
        self.poses_out.take()
    }

    /// The plate scene of `design`, the newest live design (`committed`: it has no preview in
    /// it), on the pool: the one scene job.
    fn start_scene(&mut self, cx: &mut Cx, design: Arc<Design>, committed: bool) {
        let seq = self.scene_seq;
        self.scene_started = seq;
        let tx = self.driver.sender();
        match cx.task_pool().submit_named(Class::Background, "elec scene for the plate", move || {
            let scene = Arc::new(scene_of(&design, &Pose::default()));
            drop(design);
            tx.send(FromEngine::Scene { seq, scene, committed });
        }) {
            Ok(task) => self.scene_task = Some((seq, task)),
            Err(error) => log!("electronics scene for the plate: {error}"),
        }
    }

    fn show_price_review(&self, cx: &mut Cx) {
        // Only proposals with a chat reply are queued (`release_calls`); one without is never shown.
        cx.global::<fab_elec_view::bom::PricePanels>().review = self.price_proposals.front().and_then(|(id, p)| {
            let entry = p.entry();
            Some((id.reply?, Arc::new(format!("Save {} for {}? {} · {} · {} · minimum {}, multiple {} · {}",
                entry.source.name, entry.key.label(), entry.break_label(), entry.currency, entry.source.date, entry.moq, entry.multiple,
                entry.source.url.as_deref().unwrap_or_default()))))
        });
        cx.redraw_all();
    }

    fn price_result(&mut self, cx: &mut Cx, call: Delivery, result: Result<LibraryOutput,String>) {
        match result {
            Ok(LibraryOutput::Snapshot(book)) => {
                self.price_book = Some(Ok(book));
                self.bom_design = None;
                self.answer(call, Ok("{ok: true}".into()));
            }
            Ok(LibraryOutput::Preview(draft)) => {
                cx.global::<fab_elec_view::bom::PricePanels>().draft = Some(draft);
                cx.redraw_all();
            }
            Err(why) => {
                if self.price_book.is_none() { self.price_book = Some(Err(why.clone())); self.bom_design = None; }
                cx.action(fab_elec_view::bom::EditResult(Err(why.clone())));
                self.answer(call, Err(why));
            }
        }
    }

    fn pump_prices(&mut self, cx: &mut Cx) {
        if let Ok(result) = self.price_rx.try_recv() {
            if let Some((call, _)) = self.price_running.take() { self.price_result(cx, call, result); }
        }
        if self.price_running.is_some() { return; }
        let Some((call, job)) = self.price_jobs.pop_front() else { return };
        let tx = self.price_rx.sender();
        if matches!(job, LibraryJob::Load) { self.price_book = None; }
        let current = self.price_book.clone();
        match cx.task_pool().submit_named(Class::Interactive, "BOM price library", move || {
            let dir = makepad_fab_settings::home::user_home().join(".makepad/fab/prices");
            let run = || {
                let snapshot = match job {
                    LibraryJob::Load => price_actions::read_library(&dir)?,
                    LibraryJob::Save(write) => price_actions::write_price(&dir, write)?,
                    LibraryJob::Settings(settings) => price_actions::write_settings(&dir, settings, &price_date())?,
                    LibraryJob::Preview(path) => {
                        let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
                        let book = current.ok_or("price library is loading")??;
                        let draft = PriceCsv::from_text(&text, &path, &price_date(), &book)?;
                        return Ok(LibraryOutput::Preview(Arc::new(draft)));
                    }
                    LibraryJob::Import(draft, columns) => {
                        let mut import = draft.confirm(&columns)?;
                        let date = price_date();
                        for entry in &mut import.entries { entry.source.date.clone_from(&date); }
                        price_actions::write_import(&dir, import)?
                    }
                };
                Ok(LibraryOutput::Snapshot(Arc::new(snapshot)))
            };
            let _ = tx.send(run());
        }) {
            Ok(task) => self.price_running = Some((call, task)),
            Err(e) => self.price_result(cx, call, Err(e.to_string())),
        }
    }

    fn read_rates(&mut self, cx: &mut Cx) {
        let rx = ToUIReceiver::default();
        let tx = rx.sender();
        self.rates = None;
        self.rates_rx = rx;
        if let Some(task) = self.rates_task.take() { task.cancel(); }
        match cx.task_pool().submit_named(Class::Interactive, "BOM rates", move || {
            use fab_elec_bom::Rates;
            let path = makepad_fab_settings::home::user_home().join(".makepad/fab/rates.json");
            let rates = match std::fs::read_to_string(path) {
                Ok(text) => Rates::from_json(&text).map_err(|e| format!("rates.json: {e}")),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Rates::example()),
                Err(e) => Err(format!("rates.json: {e}")),
            };
            let _ = tx.send(rates.map(Arc::new));
        }) {
            Ok(task) => self.rates_task = Some(task),
            Err(e) => { self.rates = Some(Err(e.to_string())); self.bom_design = None; }
        }
    }

    /// Reuse sheets and measured geometry when just the quantity or the profile changed.
    /// Replacing the receiver prevents a superseded worker from publishing an older result.
    fn build_bom(&mut self, cx: &mut Cx, design: Arc<Design>) {
        use fab_elec_view::bom::{cost_text, Shown, UnitShown};
        let (Some(rates), Some(book)) = (self.rates.clone(), self.price_book.clone()) else { return };
        let previous = cx.get_global_ref::<ElecLive>().and_then(|live| live.bom.clone()).filter(|s| Arc::ptr_eq(&s.design, &design));
        let (grouped, quantity) = (self.bom_group, self.bom_quantity);
        let rx = ToUIReceiver::default();
        let tx = rx.sender();
        let requested = design.clone();
        let source_map = self.driver.snap().and_then(|snap| snap.source_map.clone());
        match cx.task_pool().submit_named(Class::Interactive, "board bill of materials", move || {
            let mut view = fab_elec_bom::SheetView::default();
            view.cam.group_symbols = grouped;
            let calls = std::cell::OnceCell::new();
            let mut units = Vec::new();
            for unit in &design.units {
                let Some(board) = &unit.board else { continue };
                if makepad_widgets::makepad_platform::thread::checkpoint().is_err() { return; }
                let cached = previous.as_ref().and_then(|s| s.units.iter().find(|u| u.unit == unit.id));
                let facts = cached.map(|u| u.facts.clone()).unwrap_or_else(|| Arc::new(fab_elec_bom::BoardFacts::from_board(board)));
                let shared = || source_map.as_ref().map(|map| calls.get_or_init(|| fab_elec_lang::splice::SharedCalls::new(&design, map)));
                let grouped_sheet = cached.map(|u| u.grouped_sheet.clone()).unwrap_or_else(|| {
                    let mut sheet = fab_elec_bom::sheet(&design, unit.id, &Default::default()).expect("the board unit being visited");
                    if let Some(shared) = shared() {
                        let lines = fab_elec_host::bom_actions::GroupedLines::new(shared, unit.id, &sheet);
                        lines.annotate(&design, unit.id, shared, &mut sheet, true);
                    }
                    Arc::new(sheet)
                });
                let sheet = if grouped {
                    grouped_sheet.clone()
                } else if let Some(u) = cached.filter(|_| previous.as_ref().is_some_and(|s| !s.grouped)) {
                    u.sheet.clone()
                } else {
                    let mut sheet = fab_elec_bom::sheet(&design, unit.id, &view).expect("the board unit being visited");
                    if let Some(shared) = shared() {
                        let lines = fab_elec_host::bom_actions::GroupedLines::new(shared, unit.id, &grouped_sheet);
                        lines.annotate(&design, unit.id, shared, &mut sheet, false);
                    }
                    Arc::new(sheet)
                };
                let placements = cached.map(|u| u.placements.clone()).unwrap_or_else(|| Arc::new(price_actions::assembly_placements(board,&unit.circuit)));
                let mut settings = Default::default();
                let mut prepared = None;
                let estimate = (|| {
                    let rates = rates.as_ref().map_err(String::clone)?;
                    let book = book.as_ref().map_err(String::clone)?;
                    settings = book.settings.clone();
                    let options = settings.options()?;
                    let previous = cached.filter(|u| u.book.as_ref().is_some_and(|b| Arc::ptr_eq(b,book))
                        && u.rates.as_ref().is_some_and(|r| Arc::ptr_eq(r,rates))).and_then(|u| u.prepared.clone());
                    let plan = previous.unwrap_or_else(|| Arc::new(fab_elec_bom::cost::Prepared::new(&grouped_sheet, &placements, &book.prices, rates, &options)));
                    let estimate = plan.estimate(&facts,rates,quantity,&options);
                    prepared = Some(plan);
                    Ok(estimate)
                })();
                let (cost, details, prices) = cost_text(estimate, &grouped_sheet, &sheet, &price_date());
                units.push(UnitShown { unit: unit.id, name: unit.name.clone(), sheet, grouped_sheet, facts, placements,
                    cost, details, prepared, rates: rates.as_ref().ok().cloned(), prices: Arc::new(prices), book: book.as_ref().ok().cloned(), settings });
            }
            let _ = tx.send(Arc::new(Shown { design, units, grouped, quantity }));
        }) {
            Ok(task) => {
                if let Some(old) = self.bom_task.replace(task) { old.cancel(); }
                self.bom_design = Some(requested);
                self.bom_rx = rx;
            }
            Err(e) => log!("electronics BOM: {e}"),
        }
    }

    /// Judge the project's requirements against a newly shown snapshot on the pool, latest wins
    /// (`ElecLive::requirements`); a project without a requirements document clears them at once.
    /// At most one job per shown snapshot. O(documents) here; the facts and the judging,
    /// O(requirements text + units x parts + findings), on the pool.
    fn judge_requirements(&mut self, cx: &mut Cx, snap: &Arc<DesignSnapshot>) {
        let (seq, checks) = (commit_seq(snap), fab_elec_host::edit_actions::checks_current(snap));
        if !has_requirements(snap) && snap.profile_diags.is_empty() {
            if let Some(task) = self.req_task.take() {
                task.cancel();
            }
            self.req_rx = ToUIReceiver::default();
            if cx.get_global_ref::<ElecLive>().is_some_and(|live| live.requirements.is_some()) {
                cx.get_global::<ElecLive>().requirements = None;
                makepad_widgets::SignalToUI::set_ui_signal();
            }
            self.req_judged = Some(ReqJudged { snapshot: Arc::downgrade(snap), seq, checks, shown: None });
            self.finish_reqs();
            return;
        }
        let snap = snap.clone();
        let app = self.req_facts();
        let rx = ToUIReceiver::default();
        let tx = rx.sender();
        match cx.task_pool().submit_named(Class::Interactive, "elec requirements", move || {
            use fab_elec_host::req_actions::{app_facts, shown};
            let docs = snap.docs.clone().unwrap_or_default();
            let mut judged = shown(&docs, &app_facts(&snap, &app));
            if !snap.profile_diags.is_empty() {
                judged.get_or_insert_with(Default::default).mistakes.extend(profile_mistakes(&snap));
            }
            if makepad_widgets::makepad_platform::thread::checkpoint().is_ok() {
                let _ = tx.send(ReqJudged { snapshot: Arc::downgrade(&snap), seq, checks, shown: judged.map(Arc::new) });
            }
        }) {
            Ok(task) => {
                self.req_rx = rx;
                if let Some(old) = self.req_task.replace(task) {
                    old.cancel();
                }
            }
            Err(error) => log!("electronics requirements: {error}"),
        }
    }

    /// Judge the requirements again against the shown snapshot, after one of the app's own facts
    /// moved (a case run asked for, a counted check, the lowering, the slice figures).
    fn rejudge(&mut self, cx: &mut Cx) {
        if let Some(snap) = self.driver.snap().cloned() {
            self.judge_requirements(cx, &snap);
        }
    }

    /// The app's facts for the requirements as of now: a counted check is current while its
    /// lowering runs. O(benches).
    fn req_facts(&self) -> fab_elec_host::req_actions::AppFacts {
        let lowering = self.sim.as_ref().map(SimHost::generation);
        let benches = self.req_benches.iter().map(|(name, ran_on, run)| {
            (name.clone(), fab_elec_req::BenchRun { current: run.current && lowering == Some(*ran_on), ..run.clone() })
        }).collect();
        fab_elec_host::req_actions::AppFacts { benches, ..self.req_app.clone() }
    }

    /// The whole plate's slice figures (seconds, grams) as the print state holds them, None while
    /// the plate has none of its own: on every event, judging again only when they change (the
    /// last figures stay, stale, once the plate moves on). O(1).
    pub fn set_print(&mut self, cx: &mut Cx, figures: Option<(f64, f64)>) {
        let print = match (figures, &self.req_app.print) {
            (Some((seconds, grams)), Some(held)) if held.current && held.seconds == seconds && held.grams == grams => return,
            (Some((seconds, grams)), _) => fab_elec_req::PrintFacts { current: true, at: Cx::time_now(), seconds, grams },
            (None, Some(held)) if held.current => fab_elec_req::PrintFacts { current: false, ..held.clone() },
            (None, _) => return,
        };
        self.req_app.print = Some(print);
        self.rejudge(cx);
    }

    /// A model reply, including a CAD edit under the same frozen board inputs. The
    /// strand matches it to the design those inputs cover, including across reloads.
    pub fn case_reply(&mut self, inputs: &InputId, stamp: Option<u64>, reply: CaseReply) {
        let tx = self.driver.sender();
        let inputs = inputs.clone();
        self.case_task = Some(self.case.submit(Class::Background, TaskTicket::none(), move |bridge| {
            if let Some(update) = bridge.reply(&inputs, stamp, reply) { tx.send(FromEngine::Case(update)); }
        }));
    }

    /// A drag's moved bodies at the committed design's poses again: O(moved parts).
    fn pose_back(&mut self) {
        if let Some(snap) = self.driver.snap().filter(|_| !self.gesture.is_empty()) {
            let still: Vec<_> = self.gesture.iter().map(|(unit, item)| (*unit, *item, P::new(0, 0))).collect();
            self.poses_out = Some(moved_poses(&snap.design, &still).into());
        }
    }

    /// A drag's moved bodies at their dragged poses now: O(moved parts).
    fn pose_moves(&mut self, moves: &[(BoardId, ItemId, P)]) {
        let Some(snap) = self.driver.snap().filter(|_| !moves.is_empty()) else { return };
        self.poses_out = Some(moved_poses(&snap.design, moves).into());
        for (unit, item, _) in moves {
            if !self.gesture.contains(&(*unit, *item)) {
                self.gesture.push((*unit, *item));
            }
        }
    }

    /// A view's action: one mailbox push (or UI-only state).
    pub fn act(&mut self, cx: &mut Cx, action: ViewAction) {
        let taken = self.settled && self.outside.is_none();
        match &action {
            ViewAction::Planned { call, action: inner } => {
                let why = match inner.as_ref() {
                    ViewAction::PlanRefused(why) => Some(why.as_str()),
                    _ if !taken => Some("another document is going on the bed: the edit was not applied"),
                    _ => None,
                };
                if let Some(why) = why {
                    let dest = self.begin_call(None, By::Person, call.name, || crate::journal::arguments(&call.args));
                    self.answer(dest, Err(why.to_owned()));
                    if !taken {
                        if let ViewAction::Land(tag) = inner.as_ref() { self.driver.refuse_landing(*tag, why); }
                        self.drop_edit("an edit");
                    }
                    return
                }
            }
            ViewAction::Route { unit, nets, method, reroute } => {
                let job = fab_elec_host::route_action(self.design().map(Arc::as_ref), *unit, nets, *method, *reroute);
                return self.queue_board_job(cx, job);
            }
            ViewAction::Place { unit, parts, all, free_panel } => {
                let job = fab_elec_host::place_action(self.design().map(Arc::as_ref), *unit, parts, *all, *free_panel);
                return self.queue_board_job(cx, job);
            }
            ViewAction::Ops { .. } | ViewAction::Preview { .. } if !taken => {
                self.drop_edit("an edit");
                return;
            }
            // Typing waits until edits are taken again, then goes to the engine, which answers it:
            // it applies, or it is refused (a later load refuses an earlier one's revisions).
            ViewAction::Text { .. } if !taken => {
                self.typing.push(action);
                return;
            }
            // A preview started before the bed began changing is refused under its tag, so the
            // view gets its one answer; its dragged bodies go back at once.
            ViewAction::CommitPreview if !taken => {
                self.drop_edit("an edit");
                self.pose_back();
                self.driver.refuse_preview("another document is going on the bed: the edit was not applied");
                return;
            }
            // A drag (moves only, over the committed design) poses its moved bodies now, from
            // the gesture: the 3D bodies follow every step, ahead of the engine's sample.
            // O(moves), through the board's item index.
            ViewAction::Preview { ops, .. } => {
                let moves: Vec<_> = ops.iter().filter_map(|op| match op {
                    DesignOp::Board { unit, op: BoardOp::Move { item, by } } => Some((*unit, *item, *by)),
                    _ => None,
                }).collect();
                if moves.len() == ops.len() {
                    self.pose_moves(&moves);
                }
            }
            // A part or via drag the route worker stretches poses its moved bodies from each
            // sample, as a plain move's preview does. O(moved).
            ViewAction::Gesture(sample) if matches!(sample.gesture.kind, GestureKind::DragParts | GestureKind::DragVia(_)) => {
                let unit = sample.gesture.unit;
                let moves: Vec<_> = sample.gesture.moved.iter().map(|(item, x)| (unit, *item, x.by)).collect();
                self.pose_moves(&moves);
            }
            // A cancelled drag's bodies go back at once.
            ViewAction::CancelPreview => self.pose_back(),
            _ => {}
        }
        match self.driver.act(action) {
            Some(ViewAction::Focus(f)) if !self.group_selected_in_batch => {
                self.view = if f.kind == FocusKind::Net {
                    ViewState { selected: vec![], emphasis: vec![(f.sel, 1.0)] }
                } else {
                    ViewState { selected: vec![f.sel], emphasis: vec![] }
                };
                self.view_moved = true;
            }
            Some(ViewAction::Unfocus) if !self.group_selected_in_batch => {
                self.view = ViewState::default();
                self.view_moved = true;
            }
            _ => {}
        }
        // Hover stays in pane uniforms; the time cursor reaches the bench through `event`
        // (SimHost::handle_actions), which sees every action.
    }

    fn sync_flow(&mut self, cx: &mut Cx, accepted: Option<&(String, String)>, refreshed: bool) {
        let Some(snap) = self.driver.snap() else { return };
        if snap.preview.is_none() && (refreshed || self.flow_snapshot.as_ptr() != Arc::as_ptr(snap)) {
            let judged = self.req_judged.as_ref().filter(|j| j.snapshot.as_ptr() == Arc::as_ptr(snap));
            self.flow_snapshot = if judged.is_some() { Arc::downgrade(snap) } else { Weak::new() };
            self.flow_design = Arc::downgrade(&snap.design);
            self.next = judged
                .and_then(|j| next_step(snap, j.shown.as_ref().map(|r| &r.report), accepted.map(|a| a.0.as_str())));
        } else if self.flow_design.as_ptr() != Arc::as_ptr(&snap.design) {
            self.next = None;
        }
        let bar = cx.global::<ReviewNext>();
        let placed = self.place_offer && self.next.as_ref().is_some_and(|step| matches!(step.stage, FlowStage::Route | FlowStage::Done));
        let next = self.next.as_ref().filter(|_| placed || accepted.is_some());
        let label = accepted.map_or("", |(_, label)| label.as_str());
        if let (Some((caption, shown)), Some(step)) = (bar.0.as_deref(), next) {
            let same_label = if placed { caption == "Placement completed" } else { caption.strip_prefix("Accepted: ") == Some(label) };
            if same_label && shown == step { return; }
        } else if next.is_none() && bar.0.is_none() { return; }
        bar.0 = next.map(|step| {
            let caption = if placed { "Placement completed".into() } else { format!("Accepted: {label}") };
            Arc::new((caption, step.clone()))
        });
        cx.redraw_all();
    }

    pub fn awaiting_flow(&self) -> bool {
        self.driver.snap().is_some_and(|snap| snap.preview.is_none() && self.flow_snapshot.as_ptr() != Arc::as_ptr(snap))
    }

    pub fn offered(&self, stage: FlowStage) -> bool {
        self.settled && self.outside.is_none() && self.next.as_ref().is_some_and(|s| s.stage == stage)
            && self.driver.snap().is_some_and(|s| s.proposals.is_empty() && s.preview.is_none()
                && self.flow_design.as_ptr() == Arc::as_ptr(&s.design))
    }

    pub fn start_next(&mut self, cx: &mut Cx, stage: FlowStage) {
        if !self.offered(stage) { return; }
        let draft = match stage {
            FlowStage::Requirements => &REQ_STAGE,
            FlowStage::Architecture => &ARCH_STAGE,
            FlowStage::Parts => &PARTS_STAGE,
            FlowStage::Schematic | FlowStage::FixErc => &SCHEMATIC_STAGE,
            FlowStage::Place => return self.place_from_brief(cx),
            FlowStage::Route | FlowStage::Done => return,
        };
        if cx.global::<ReqDraft>().admit.is_ok() { self.request_draft(draft); }
    }

    pub fn flow_unit(&self) -> Option<BoardId> {
        let name = self.next.as_ref()?.unit.as_deref()?;
        self.design()?.units.iter().find(|u| u.name == name).map(|u| u.id)
    }

    fn place_from_brief(&mut self, cx: &mut Cx) {
        if self.outline_for_place.is_some() || self.place_after.is_some() { return; }
        let Some(id) = self.flow_unit() else { return };
        let snap = self.driver.snap().unwrap();
        let unit = snap.design.unit(id).unwrap();
        let (Some(board), Some(docs)) = (&unit.board, &snap.docs) else { return };
        let name = format!("{}.pcb.splash", unit.name);
        let has_board_doc = docs.texts.iter().any(|d| d.name == name);
        if has_board_doc && !board.outline.is_empty() { return self.place_all(cx, id); }

        let requirements = docs.texts.iter().filter(|d| fab_elec_lang::DocKind::of_name(&d.name) == Some(fab_elec_lang::DocKind::Requirements))
            .map(|d| fab_elec_req::read(d.doc, &d.text).0).collect::<Vec<_>>();
        let single = snap.design.units.iter().filter(|u| u.board.is_some()).count() == 1;
        let (w, h) = initial_outline_mm(unit, &requirements, single);
        let (tx, rx) = std::sync::mpsc::channel();
        if has_board_doc {
            self.driver.invoke("elec.board.outline".into(), vec![("unit".into(), unit.name.clone()), ("rect".into(), format!("0 0 {w} {h}"))], false, By::Person, tx);
        } else {
            let outline = fab_elec_core::Contour::rect(P::ZERO, P::mm(w, h), 0);
            let mut layout = unit.clone();
            if let Err(error) = Arc::make_mut(layout.board.as_mut().unwrap()).apply(&BoardOp::SetOutline(vec![outline])) {
                self.notices.push((NoticeView::Board, Some(format!("Could not set the initial outline: {error:?}"))));
                return;
            }
            let text = fab_elec_lang::board_doc::write_unit(&layout).into();
            self.driver.docs(vec![DocSet::Add { name: name.clone(), text }], format!("Add {name}"), By::Person, tx);
        }
        self.outline_for_place = Some((id, rx));
    }

    fn finish_outline(&mut self, cx: &mut Cx) {
        if let Some((id, rx)) = &self.outline_for_place {
            match rx.try_recv() {
                Ok(Outcome::Done { seq, .. }) => self.place_after = Some((*id, seq)),
                Ok(Outcome::Refused(r)) => self.notices.push((NoticeView::Board, Some(r.text.clone()))),
                Err(TryRecvError::Empty) => return,
                _ => self.notices.push((NoticeView::Board, Some("The board closed before its outline was committed".into()))),
            }
            self.outline_for_place = None;
        }
        let Some((id, seq)) = self.place_after else { return };
        let Some(snap) = self.driver.snap() else { return };
        if commit_seq(snap) < seq || snap.stale.has(fab_elec_view::StageFlags::EVAL) { return; }
        if snap.design.unit(id).and_then(|u| u.board.as_ref()).is_some_and(|board| !board.outline.is_empty()) {
            self.place_after = None;
            if self.settled && self.outside.is_none() { self.place_all(cx, id); }
        } else if self.driver.idle() {
            self.place_after = None;
            self.notices.push((NoticeView::Board, Some("The committed board has no outline for placement".into())));
        }
    }

    fn place_all(&mut self, cx: &mut Cx, unit: BoardId) {
        self.act(cx, ViewAction::Place { unit, parts: Vec::new(), all: false, free_panel: false });
    }

    fn queue_board_job(&mut self, cx: &mut Cx, job: Option<(&str, Vec<(String, String)>)>) {
        if let Some((name, args)) = job {
            // Keep the previous job's partial now, even when the queue is waiting on its preview.
            self.driver.keep_job();
            self.queue_action(cx, name, args, By::Person, None);
        }
    }

    /// Run a catalog action (`fab_elec_design::action`) as `by`: the one path the AI's tools and
    /// a person's command share, not an AI adapter. A read is answered from the committed design
    /// on the pool; an edit goes to the engine (`Driver::invoke`), which plans it with the
    /// action's plan function and commits it as one undo step, exactly as the matching pane edit.
    /// An edit waits while edits are not taken (the bed changing, an outside change waiting) and
    /// while a person's gesture is live, so it never ends their drag; a call made for another
    /// bed is refused when it would go. `call` is the chat call to answer (None: nobody waits);
    /// every call is answered once (`take_answers`). A tool commit sends its caller's cue.
    /// Cost on the UI: O(args) for the check and one mailbox push or pool submit; nothing per
    /// frame.
    pub fn run_action(&mut self, cx: &mut Cx, name: &str, args: Vec<(String, String)>, by: By, call: Option<u64>) {
        self.queue_action(cx, name, args, by, call.map(EngineCaller::Chat));
    }

    fn queue_action(&mut self, cx: &mut Cx, name: &str, args: Vec<(String, String)>, by: By, caller: Option<EngineCaller>) {
        let reply = match caller { Some(EngineCaller::Chat(id)) => Some(id), _ => None };
        let call = self.begin_call(reply, by, name, || crate::journal::arguments(&args));
        self.dispatch_action(cx, name, args, by, caller, call);
    }

    pub(crate) fn tool_action(&mut self, cx: &mut Cx, name: &str, args: Vec<(String, String)>, id: u64, work: &crate::journal::Work) {
        let call = self.tool_delivery(id, work);
        self.dispatch_action(cx, name, args, work.by, Some(EngineCaller::Chat(id)), call);
    }

    fn dispatch_action(&mut self, cx: &mut Cx, name: &str, args: Vec<(String, String)>, by: By, caller: Option<EngineCaller>, call: Delivery) {
        let Some(def) = fab_elec_design::action::find(name) else {
            let why = format!("no electronics action {name}");
            if let Some(EngineCaller::BoardEdit(tag)) = caller { cx.action(BoardEditDone { tag, refusal: Some(why.clone()) }); }
            return self.answer(call, Err(why));
        };
        if let Err(diag) = def.check_args(&args) {
            if let Some(EngineCaller::BoardEdit(tag)) = caller { cx.action(BoardEditDone { tag, refusal: Some(diag.message.clone()) }); }
            return self.refuse_form(cx, call, add_form(name, by, &args), diag.message);
        }
        if let Some(EngineCaller::Tidy { unit, .. }) = caller {
            if !cx.global::<Tidying>().boards.insert(unit) { return self.answer(call, Err("this board is already being tidied".into())); }
            cx.redraw_all();
        }
        self.held_calls.push_back(ActionCall { name: def.name, args, by, call, bed: self.bed, caller, text: None });
        self.release_calls(cx);
    }

    /// Change a document's text as `by` (`fab.elec_text`), as typing in its code pane does: the
    /// change is found in the text of the revision it names, a firmware document's changed text
    /// is compiled with the running bench's inputs first, and one engine text step commits it,
    /// one undo step. It waits behind the calls before it, and the calls after it wait for it.
    /// Cost on the UI: O(1) to hold; the search and the compile run on the pool.
    #[cfg(test)]
    pub fn run_text(&mut self, cx: &mut Cx, ask: TextAsk, by: By, call: Option<u64>) {
        let caller = call.map(EngineCaller::Chat);
        let call = self.begin_call(call, by, ELEC_TEXT, || crate::journal::text_args(&ask));
        self.queue_text(cx, ask, by, caller, call);
    }

    pub(crate) fn tool_text(&mut self, cx: &mut Cx, ask: TextAsk, id: u64, work: &crate::journal::Work) {
        let call = self.tool_delivery(id, work);
        self.queue_text(cx, ask, work.by, Some(EngineCaller::Chat(id)), call);
    }

    fn queue_text(&mut self, cx: &mut Cx, ask: TextAsk, by: By, caller: Option<EngineCaller>, call: Delivery) {
        self.held_calls.push_back(ActionCall { name: ELEC_TEXT, args: Vec::new(), by, call, bed: self.bed, caller, text: Some(ask) });
        self.release_calls(cx);
    }

    /// A held call cancelled by its caller is answered so and dropped; one already in the engine
    /// answers with what happened. True when it was held.
    pub fn cancel_call(&mut self, call: u64) -> bool {
        if let Some(at) = self.price_proposals.iter().position(|(id, _)| id.reply == Some(call)) {
            let (dest, _) = self.price_proposals.remove(at).unwrap();
            self.cancelled(Some(dest), "Price proposal cancelled");
            self.price_review_changed = true;
            return true;
        }
        let Some(at) = self.held_calls.iter().position(|held| reply(held.call) == Some(call)) else { return false };
        let dest = self.held_calls.remove(at).unwrap().call;
        self.cancelled(dest, "cancelled before it was applied");
        true
    }

    /// The steps the AI's calls committed since the last take, with the chat turn each belongs to.
    pub fn take_turn_steps(&mut self) -> Vec<(u64, u64)> {
        std::mem::take(&mut self.turn_steps)
    }

    /// The calls finished since the last take: the call, whether it did what it was asked, and
    /// its answer's text.
    pub fn take_answers(&mut self) -> Vec<(u64, bool, String)> {
        std::mem::take(&mut self.answers)
    }

    fn refuse_form(&mut self, cx: &mut Cx, call: Delivery, form: Option<ReqForm>, why: String) {
        if let Some(form) = form {
            AddRefused { form, why: why.clone() }.post(cx);
        }
        self.answer(call, Err(why));
    }

    fn begin_call(&mut self, reply: Option<u64>, by: By, name: &str, args: impl FnOnce() -> makepad_strict_json::Value) -> Delivery {
        let call = self.journal.as_ref().map(|journal| crate::journal::Call::begin(journal.plate(), by, name, args()));
        self.delivery(reply, call.map(crate::journal::Binding::new), false)
    }

    fn tool_delivery(&mut self, id: u64, work: &crate::journal::Work) -> Delivery {
        self.delivery(Some(id), work.journal.clone(), true)
    }

    fn delivery(&mut self, reply: Option<u64>, call: Option<Arc<crate::journal::Binding>>, outer: bool) -> Delivery {
        let journal = call.map(|call| {
            self.next_journal_call += 1;
            self.journal_calls.insert(self.next_journal_call, call);
            self.next_journal_call
        });
        (reply.is_some() || journal.is_some()).then_some(Recipient { reply, journal, outer })
    }

    fn bind_call(&self, call: Delivery) -> Option<(crate::journal::Electronics, fab_elec_host::Ticket)> {
        let journal = self.journal.as_ref()?;
        let call = self.journal_calls.get(&call?.journal?)?;
        let ticket = self.driver.next_ticket();
        journal.bind(ticket, &call.0);
        Some((journal.clone(), ticket))
    }

    fn finish_answer(&mut self, dest: Recipient, outcome: &'static str, text: String) {
        if let Some(call) = dest.journal.and_then(|id| self.journal_calls.remove(&id)) {
            if !dest.outer { call.0.done(outcome, text.clone()); }
        }
        if let Some(id) = dest.reply { self.answers.push((id, outcome == "ok", text)); }
    }

    fn answer(&mut self, call: Delivery, result: Result<String, String>) {
        if let Some(dest) = call {
            if let (Some(draft), Some(id)) = (&mut self.draft, dest.reply) {
                draft.answered(id, result.is_ok(), result.as_ref().err().map_or("", String::as_str));
            }
            match result {
                Ok(text) => self.finish_answer(dest, "ok", text),
                Err(error) => self.finish_answer(dest, "refused", format!("{{error: {}}}", fab_ai::out::quote(&error))),
            }
        }
    }

    fn cancelled(&mut self, call: Delivery, reason: &str) {
        if let Some(dest) = call { self.finish_answer(dest, "cancelled", format!("{{error: {}}}", fab_ai::out::quote(reason))); }
    }

    /// Whether an AI edit that answers with `checks` may go to the engine now: every check has run on
    /// the latest commit and no other such edit waits for its checks, so the findings it diffs
    /// against are the checks' own and its diff is its own (`answer_edit`). O(engine calls).
    fn checks_quiet(&self, snap: &DesignSnapshot) -> bool {
        fab_elec_host::edit_actions::checks_current(snap) && self.check_waits.is_empty()
            && !self.engine_calls.iter().any(|call| call.before.is_some())
    }

    /// Whether an AI edit may go to the engine as far as the requirements go: the project has
    /// none, or those shown were judged on the latest commit and no other edit waits for its own,
    /// so the rows its answer compares against are the ones its commit starts from
    /// (`req_before`). O(engine calls + waits).
    fn reqs_quiet(&self, snap: &DesignSnapshot) -> bool {
        !has_requirements(snap) || (self.req_judged.as_ref().is_some_and(|judged| judged.seq == commit_seq(snap))
            && self.check_waits.iter().all(|wait| wait.reqs.is_none()) && !self.engine_calls.iter().any(|call| call.reqs.is_some()))
    }

    /// The requirement rows an AI edit's answer compares its commit against: those shown now.
    /// None when nobody hears the answer, or when the project has no requirements and the edit
    /// writes none. O(requirements).
    fn req_before(&self, heard: bool, writes: bool) -> Option<Vec<fab_elec_host::req_actions::ReqMark>> {
        if !heard {
            return None;
        }
        match self.req_judged.as_ref().and_then(|judged| judged.shown.as_ref()) {
            Some(shown) => Some(fab_elec_host::req_actions::marks(&shown.report)),
            None => writes.then(Vec::new),
        }
    }

    /// An edit's answer, catalog action or text change alike: sent now, or held. With `before` (an
    /// AI edit of what the checks read, sent when they were quiet) until every check has run on its
    /// commit `seq`, when `finish_checks` adds `checks`; with `reqs` (an AI edit of a project with
    /// requirements, sent when they were quiet) until they are judged on it, when `finish_reqs`
    /// adds `requirements`. O(answer fields).
    fn answer_edit(&mut self, call: Delivery, seq: u64, fields: Vec<(&str, fab_ai::out::S)>, notes: Vec<(String, String)>, before: Option<Vec<u64>>,
        reqs: Option<Vec<fab_elec_host::req_actions::ReqMark>>) {
        use fab_ai::out;
        let mut fields: Vec<_> = fields.into_iter().map(|(key, value)| (key.to_owned(), value)).collect();
        fields.extend(notes.into_iter().map(|(key, value)| {
            let field = if matches!(key.as_str(), "case" | "undo" | "case_plan") { out::s(value) } else { out::S::Verbatim(value) };
            (key, field)
        }));
        if before.is_none() && reqs.is_none() {
            self.answer(call, Ok(out::text(&out::S::Object(None, fields))));
            return;
        }
        let checks = before.is_some();
        self.check_waits.push(CheckWait { call, seq, fields, before, reqs, checks });
        // the requirements judged on this commit may be in already
        self.finish_reqs();
    }

    /// Start the held calls that can go now, in arrival order: one that must wait keeps the ones
    /// behind it waiting, so a read after an edit reads what the edit left.
    fn release_calls(&mut self, cx: &mut Cx) {
        loop {
            // A text change on its check goes to the engine before anything behind it.
            if self.text_check.is_some() && !self.send_text(cx) {
                return;
            }
            // A Scope tool's call on its worker: what comes after it waits for its answer.
            if self.scope.busy() {
                return;
            }
            let Some(next) = self.held_calls.front() else { return };
            // A call queued behind the first Add must see the newly committed document.
            if self.engine_calls.iter().any(|c| matches!(c.name, "elec.req.add" | "elec.req.wish" | "elec.req.brief")) { return; }
            if next.bed != self.bed {
                let held = self.held_calls.pop_front().expect("a front call");
                if let Some(EngineCaller::BoardEdit(tag)) = held.caller { cx.action(BoardEditDone { tag, refusal: Some("the plate changed before the board edit".into()) }); }
                self.refuse_form(cx, held.call, add_form(held.name, held.by, &held.args), "another plate went on the bed while the call waited: nothing was applied".into());
                continue;
            }
            // The take's save (`elec.capture.save` without a capture) is the host's: the record
            // and the lanes are here, the writer the tools' own.
            if next.name == "elec.capture.save" && !next.args.iter().any(|(key, _)| key == "capture") {
                let held = self.held_calls.pop_front().expect("a front call");
                self.save_take(cx, held);
                continue;
            }
            // and so is the way back from a saved trace (its opening is the tools worker's)
            if next.name == "elec.capture.close" {
                let held = self.held_calls.pop_front().expect("a front call");
                self.close_trace(cx, held);
                continue;
            }
            if scope::is_tool(next.name) {
                let held = self.held_calls.pop_front().expect("a front call");
                self.scope_call(cx, held);
                continue;
            }
            let Some(snap) = self.driver.snap() else { return };
            if SIM_ACTIONS.iter().any(|def| def.name == next.name) {
                let held = self.held_calls.pop_front().expect("a front call");
                self.sim_call(cx, held);
                continue;
            }
            // A part's model as its card reads it (with where its part's e.body is written), and
            // this computer's choice for it as the card sets it: one part's lookups, answered at
            // once; the app keeps a choice and asks for the model again.
            use fab_elec_host::model_actions::{model_from, model_read, MODEL_FROM, MODEL_READ};
            if next.name == MODEL_FROM.name || next.name == MODEL_READ.name {
                let held = self.held_calls.pop_front().expect("a front call");
                let answer = if held.name == MODEL_READ.name {
                    model_read(&snap.design, snap.source_map.as_deref(), &held.args)
                } else {
                    model_from(&snap.design, &held.args)
                };
                self.answer(held.call, answer.map_err(|diag| diag.message));
                continue;
            }
            if next.name == "elec.design.read" {
                if self.awaiting_flow() { return; }
                let held = self.held_calls.pop_front().unwrap();
                let design = snap.design.clone();
                let stage = self.next.as_ref().filter(|_| self.flow_design.as_ptr() == Arc::as_ptr(&design)).map(|s| s.stage);
                self.pool_read(cx, held.call, move || fab_elec_host::edit_actions::design_read_with_stage(&design, &held.args, stage).map_err(|diag| diag.message));
                continue;
            }
            if next.name == "elec.bom.read" {
                let held = self.held_calls.pop_front().expect("a front call");
                let design = snap.design.clone();
                self.pool_read(cx, held.call, move || fab_elec_host::bom_actions::bom_read(&design, &held.args).map_err(|diag| diag.message));
                continue;
            }
            // The board's files, from the committed board once its fills are exact; and their check.
            if next.name == EXPORT || next.name == EXPORT_VALIDATE {
                if snap.stale.has(fab_elec_view::StageFlags::EVAL) || snap.stale.has(fab_elec_view::StageFlags::ENGINE)
                    || snap.stale.has(fab_elec_view::StageFlags::FILLS) {
                    return;
                }
                let held = self.held_calls.pop_front().expect("a front call");
                let snap = snap.clone();
                self.export_call(cx, held, snap);
                continue;
            }
            // What the Checks pane shows: the snapshot's findings.
            if next.name == fab_elec_host::edit_actions::CHECK_LIST.name || next.name == "elec.net.length" {
                let held = self.held_calls.pop_front().expect("a front call");
                let snap = snap.clone();
                let read = if held.name == "elec.net.length" { fab_elec_host::Engine::net_length } else { fab_elec_host::edit_actions::check_list };
                self.pool_read(cx, held.call, move || read(&snap, &held.args).map_err(|diag| diag.message));
                continue;
            }
            if next.name == price_actions::PRICE_SET.name {
                let held = self.held_calls.pop_front().unwrap();
                match price_actions::price_request(&held.args, held.by, &price_date()) {
                    Ok(PriceRequest::Person(write)) => self.price_jobs.push_back((held.call, LibraryJob::Save(write))),
                    Ok(PriceRequest::Review(proposal)) => {
                        if let Some(id) = held.call.filter(|id| id.reply.is_some()) {
                            self.price_proposals.push_back((id, proposal));
                            self.show_price_review(cx);
                        } else {
                            // Only a chat call can be approved in the review; any other shape is
                            // refused where the person sees it, never assumed away.
                            let why = "a price proposal came without a chat call to answer, so it was not saved".to_string();
                            log!("elec: {why}");
                            cx.action(fab_elec_view::bom::EditResult(Err(why.clone())));
                            self.answer(held.call, Err(why));
                        }
                    }
                    Err(why) => self.price_result(cx, held.call, Err(why)),
                }
                continue;
            }
            if next.name == fab_elec_host::bom_actions::COST_READ.name {
                if self.price_running.is_some() || !self.price_jobs.is_empty() { return; }
                let Some(book) = self.price_book.clone() else { return };
                let Some(rates) = self.rates.clone() else { return };
                let held = self.held_calls.pop_front().expect("a front call");
                let design = snap.design.clone();
                self.pool_read(cx, held.call, move || {
                    let book = book?;
                    price_actions::cost_read(&design, rates?.as_ref(), &book, &book.settings.options()?, &held.args).map_err(|d| d.message)
                });
                continue;
            }
            // The requirements, held against what the design and its checks measure.
            if next.name == fab_elec_host::req_actions::REQ_LIST.name {
                let held = self.held_calls.pop_front().expect("a front call");
                let (snap, app) = (snap.clone(), self.req_facts());
                self.pool_read(cx, held.call, move || {
                    use fab_elec_host::req_actions::{app_facts, req_list};
                    let docs = snap.docs.clone().unwrap_or_default();
                    req_list(&docs, &app_facts(&snap, &app), &held.args).map_err(|diag| diag.message)
                });
                continue;
            }
            if next.name == fab_elec_host::sheet_actions::PARTS_SHORTLIST.name {
                if self.imports_dirty || self.import_scan.is_some() || self.price_book.is_none() { return; }
                let held = self.held_calls.pop_front().expect("a front call");
                let design = snap.design.clone();
                let catalog = snap.catalog.clone();
                let imported = self.imported_catalog.clone();
                let pinned = self.library_pinned.clone();
                let book = self.price_book.as_ref().and_then(|result| result.as_ref().ok()).cloned();
                self.pool_read(cx, held.call, move || {
                    let used_parts = design.units.iter().flat_map(|u| &u.circuit.comps).map(|c| c.part.name.clone()).collect();
                    let imported_ids = imported.iter().map(|entry| entry.name.clone()).collect();
                    let ctx = fab_elec_bom::shortlist::ShortlistContext { pinned: &pinned, used_parts: &used_parts, imported_ids: &imported_ids };
                    let empty_prices = Default::default();
                    let prices = book.as_ref().map_or(&empty_prices, |book| &book.prices);
                    let empty_catalog = fab_elec_lang::Catalog { entries: Vec::new() };
                    fab_elec_host::sheet_actions::parts_shortlist(&design, catalog.as_deref().unwrap_or(&empty_catalog),
                        &imported, &ctx, prices, &held.args).map_err(|diag| diag.message)
                });
                continue;
            }
            // The Library panel's entries.
            if next.name == fab_elec_host::sheet_actions::LIBRARY_LIST.name {
                let held = self.held_calls.pop_front().expect("a front call");
                let catalog = snap.catalog.clone();
                self.pool_read(cx, held.call, move || fab_elec_host::sheet_actions::library_list(catalog.as_deref(), &held.args).map_err(|diag| diag.message));
                continue;
            }
            // The documents as the code panes hold them.
            use fab_elec_host::doc_actions::{doc_list, doc_read, DOC_LIST, DOC_READ};
            if next.name == DOC_LIST.name || next.name == DOC_READ.name {
                let held = self.held_calls.pop_front().expect("a front call");
                let docs = snap.docs.clone().unwrap_or_default();
                let read = if held.name == DOC_LIST.name { doc_list } else { doc_read };
                self.pool_read(cx, held.call, move || read(&docs, &held.args).map_err(|diag| diag.message));
                continue;
            }
            if next.name == step_actions::LIST.name {
                let held = self.held_calls.pop_front().expect("a front call");
                let proposals = snap.proposals.clone();
                self.pool_read(cx, held.call, move || {
                    use fab_ai::out;
                    let from = held.args.iter().find(|(k, _)| k == "findings_from").map_or(0, |(_, v)|
                        v.trim().replace('_', "").parse::<usize>().unwrap_or(usize::MAX));
                    Ok(out::text(&out::obj(vec![("proposals", out::arr(proposals.iter().map(|p| listed_proposal(p, from))))])))
                });
                continue;
            }
            if next.name == FLASH_ASK.name {
                let held = self.held_calls.pop_front().expect("a front call");
                let answer = self.flash_ask(cx, held.by);
                self.answer(held.call, answer);
                continue;
            }
            if !self.settled || self.outside.is_some() || self.driver.previewing() {
                return;
            }
            if next.name == step_actions::PROPOSE.name {
                let held = self.held_calls.pop_front().expect("a front call");
                match step_set(&held.args, snap.docs.as_deref()) {
                    Ok((slot, label, set)) => {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let binding = self.bind_call(held.call);
                        self.driver.propose(slot.clone(), label, set, held.by, tx);
                        let call = Some(EngineCaller::Proposal { slot, docs: BTreeMap::new() });
                        self.engine_calls.push(EngineCall { dest: held.call, binding, call, name: held.name, rx,
                            text: None, scope: None, before: None, reqs: None });
                    }
                    Err(why) => self.answer(held.call, Err(why)),
                }
                continue;
            }
            // A tool edit's answer says what it did to the requirements: it starts from rows judged
            // on the latest commit, and from no other edit's.
            if reply(next.call).is_some() && next.by.is_tool() && !self.reqs_quiet(snap) {
                return;
            }
            if next.name == ELEC_TEXT {
                let held = self.held_calls.pop_front().expect("a front call");
                let snap = snap.clone();
                self.text_call(cx, held, &snap);
                continue;
            }
            // A requirement's add, remove, waive or unwaive: its document's new text, sent on as
            // that document's text step (one undo step; refused when it adds a mistake).
            // O(requirements text) here.
            if fab_elec_host::req_actions::is_req_edit(next.name) {
                let mut held = self.held_calls.pop_front().expect("a front call");
                let docs = snap.docs.clone().unwrap_or_default();
                let person = if held.name == "elec.req.brief" { held.by == By::Person } else { !held.by.is_tool() };
                match fab_elec_host::req_actions::req_edit(&docs, held.name, &held.args, person) {
                    Ok(fab_elec_host::req_actions::ReqEdit::Text { doc, rev, text }) => {
                        held.text = Some(TextAsk { doc, rev, change: fab_elec_host::doc_actions::TextChange::Whole(text) });
                        let snap = snap.clone();
                        self.text_call(cx, held, &snap);
                    }
                    Ok(fab_elec_host::req_actions::ReqEdit::New { doc, text }) => {
                        let lines = vec![0..text.lines().count()];
                        let said = if person { Vec::new() } else { fab_elec_host::req_actions::requirements_changed("", &text) };
                        let reqs = self.req_before(reply(held.call).is_some() && !person, true);
                        let (tx, rx) = std::sync::mpsc::channel();
                        let binding = self.bind_call(held.call);
                        self.driver.docs(vec![DocSet::Add { name: doc.clone(), text: text.into() }], format!("Add {doc}"), held.by, tx);
                        let text = TextDone { form: add_form(held.name, held.by, &held.args),
                            doc, rev: self.doc_load_rev, lines, compiled: Ok(()), id: None, evaluated: None, said };
                        self.engine_calls.push(EngineCall { dest: held.call, binding, call: held.caller, name: held.name, rx, text: Some(text), scope: None, before: None, reqs });
                    }
                    Err(why) => self.refuse_form(cx, held.call, add_form(held.name, held.by, &held.args), why),
                }
                continue;
            }
            let checks = reply(next.call).is_some() && next.by.is_tool()
                && fab_elec_design::action::find(next.name).is_some_and(|def| def.answers_checks());
            if checks && !self.checks_quiet(snap) {
                return;
            }
            let held = self.held_calls.pop_front().expect("a front call");
            let before = checks.then(|| shown_findings(snap));
            let reqs = self.req_before(reply(held.call).is_some() && held.by.is_tool(), false);
            let (tx, rx) = std::sync::mpsc::channel();
            let binding = self.bind_call(held.call);
            self.driver.invoke(held.name.to_string(), held.args, false, held.by, tx);
            let call = held.caller;
            self.engine_calls.push(EngineCall { dest: held.call, binding, call, name: held.name, rx, text: None, scope: None, before, reqs });
        }
    }

    /// Start a text call's check on the pool (`fab.elec_text`): its document by name, at the
    /// revision it read: firmware, circuit, blocks, bench, part or requirements. The change is found
    /// in that revision's text. A firmware document's new text is compiled as the running bench
    /// builds it; with nothing here to build it, it is committed unchecked and the answer says so.
    /// A requirements document's is read, refused when it adds a mistake, and never evaluated. Any
    /// other goes to the engine to be evaluated first, and only text that adds no mistake is committed.
    /// `release_calls` sends it on. O(documents) on the UI thread.
    fn text_call(&mut self, cx: &mut Cx, held: ActionCall, snap: &DesignSnapshot) {
        use fab_elec_host::doc_actions::{find_doc, find_edits, kind_word};
        let form = add_form(held.name, held.by, &held.args);
        let refused = |host: &mut Self, cx: &mut Cx, why| host.refuse_form(cx, held.call, form.clone(), why);
        let ask = held.text.expect("a text call holds its change");
        let Some(docs) = snap.docs.as_deref() else {
            return refused(self, cx, "the plate's electronics documents are not loaded".into());
        };
        let doc = match find_doc(docs, &ask.doc) {
            Ok(doc) => doc.clone(),
            Err(why) => return refused(self, cx, why),
        };
        use fab_elec_lang::DocKind;
        let kind = DocKind::of_name(&doc.name);
        let evaluate = match kind {
            Some(DocKind::Firmware | DocKind::Requirements) => false,
            Some(DocKind::Circuit | DocKind::Blocks | DocKind::Bench | DocKind::Part) => true,
            _ => return refused(self, cx, format!("{} is a {} document: fab.elec_text changes firmware, circuit, blocks, bench, part and requirements documents; fab.elec_edit's actions change the rest",
                doc.name, kind_word(&doc.name))),
        };
        if doc.rev != ask.rev {
            return refused(self, cx, format!("{} changed since rev {}: it is at rev {} now; read it again with elec.doc.read", doc.name, ask.rev, doc.rev));
        }
        let checks = reply(held.call).is_some() && held.by.is_tool()
            && matches!(kind, Some(DocKind::Circuit | DocKind::Blocks | DocKind::Part));
        let check = (kind == Some(DocKind::Firmware)).then(|| self.firmware.check_input(&doc.name));
        let requirements = kind == Some(DocKind::Requirements);
        // The person approves a waiver. Tools can propose one.
        let tool = held.by.is_tool();
        let (name, rev, base) = (doc.name.clone(), doc.rev, doc.text.clone());
        let for_form = form.is_some();
        let job = move || -> Result<TextChecked, String> {
            let refuse = |why: String| if for_form { why } else { format!("{{error: {}}}", fab_ai::out::quote(&why)) };
            let found = find_edits(&base, &ask.change).map_err(refuse)?;
            if requirements {
                fab_elec_host::req_actions::check_text(doc.doc, &name, &base, &found.text, tool).map_err(refuse)?;
            }
            let said = if requirements && tool { fab_elec_host::req_actions::requirements_changed(&base, &found.text) } else { Vec::new() };
            let compiled = match check {
                None => Ok(()),
                Some(Ok(mut input)) => {
                    input.text = Arc::from(found.text.as_str());
                    input.rev = rev + 1;
                    let started = std::time::Instant::now();
                    let built = fab_elec_fw::compile(&input);
                    log!("electronics text: the check's build of {name} took {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
                    if let Err(diags) = built {
                        return Err(compile_refusal(&name, rev, &found.text, &diags));
                    }
                    Ok(())
                }
                Some(Err(why)) => Err(why),
            };
            // One replacement, as the pane's typing sends: one revision on, one undo step.
            let edit = fab_elec_design::TextEdit::trimmed(doc.doc, &base, &found.text);
            let evaluated = evaluate.then(|| Arc::from(found.text.as_str()));
            Ok(TextChecked { edit, lines: found.lines, compiled, evaluated, said })
        };
        let (tx, rx) = to_ui_oneshot();
        match cx.task_pool().submit_named(Class::Interactive, "elec text check", move || { let _ = tx.send(job()); }) {
            Ok(task) => {
                task.detach();
                self.text_check = Some(TextCheck { form, call: held.call, by: held.by, checks, bed: held.bed, doc: doc.doc, name: doc.name, rev, rx, result: None });
            }
            Err(error) => refused(self, cx, format!("the check could not start: {error}; nothing was committed")),
        }
    }

    /// The text change on its check, once its result is here: refused (its answer), or sent to
    /// the engine as one text step when edits are taken. True when it is done with and the calls
    /// behind it may go. O(edits).
    fn send_text(&mut self, cx: &mut Cx) -> bool {
        let taken = self.settled && self.outside.is_none() && !self.driver.previewing();
        let snap = self.driver.snap();
        let quiet = snap.is_some_and(|snap| self.checks_quiet(snap));
        let bed = self.bed;
        let Some(check) = self.text_check.as_mut() else { return true };
        if check.result.is_none() {
            check.result = Some(match check.rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) if check.form.is_some() => Err("The check stopped before it answered.".into()),
                Err(TryRecvError::Disconnected) => Err("{error: \"the check stopped before it answered: nothing was committed\"}".into()),
            });
        }
        if check.bed == bed && (!taken || (check.checks && !quiet)) && matches!(check.result, Some(Ok(_))) {
            return false;
        }
        let check = self.text_check.take().expect("a text check");
        if check.bed != bed {
            self.refuse_form(cx, check.call, check.form, "another plate went on the bed while the call waited: nothing was applied".into());
            return true;
        }
        match check.result.expect("a checked text change") {
            Err(why) if check.form.is_some() => self.refuse_form(cx, check.call, check.form, why),
            Err(text) => {
                if let Some(call) = check.call {
                    self.finish_answer(call, "refused", text);
                }
            }
            Ok(checked) => {
                let before = check.checks.then(|| shown_findings(snap.expect("quiet checks have a snapshot")));
                let writes = fab_elec_lang::DocKind::of_name(&check.name) == Some(fab_elec_lang::DocKind::Requirements);
                let reqs = self.req_before(reply(check.call).is_some() && check.by.is_tool(), writes);
                let (tx, rx) = std::sync::mpsc::channel();
                let label = format!("Edit {}", check.name);
                let binding = self.bind_call(check.call);
                if checked.evaluated.is_some() {
                    self.driver.checked_text(check.doc, check.rev, vec![checked.edit], label, check.by, tx);
                } else {
                    self.driver.text(check.doc, check.rev, vec![checked.edit], label, check.by, tx);
                }
                let text = TextDone {
                    form: check.form, doc: check.name, rev: check.rev, lines: checked.lines, compiled: checked.compiled, id: Some(check.doc), evaluated: checked.evaluated,
                    said: checked.said,
                };
                self.engine_calls.push(EngineCall { dest: check.call, binding, call: reply(check.call).map(EngineCaller::Chat), name: ELEC_TEXT, rx, text: Some(text), scope: None, before, reqs });
            }
        }
        true
    }

    /// `elec.flash.ask`: what the Flash to row shows, with the Firmware pane brought forward for
    /// the person (Follow AI and the area's outline, as an AI edit's cue). Refused when the
    /// running image cannot go to a board. O(boards).
    fn flash_ask(&mut self, cx: &mut Cx, by: By) -> Result<String, String> {
        use fab_ai::out;
        use fab_elec_view::live::sim::FlashState;
        let fw = cx.get_global_ref::<ElecLive>().and_then(|live| live.sim.firmware.clone());
        let Some(fw) = fw else {
            return Err("no firmware runs on the bench: Flash to sends the running image, so play a bench that runs firmware first".into());
        };
        let Some(flash) = fw.flash.as_ref() else {
            return Err(match fw.running_rev {
                None => format!("{} has no running image yet: Flash to sends it once it is built", fw.doc),
                Some(_) => format!("{}'s image cannot be flashed from Fab: Flash to sends an ESP32-S3's image", fw.doc),
            });
        };
        let boards = flash.devices.iter().map(|device| {
            let mut fields = vec![("port", out::s(device.path.clone())), ("name", out::s(device.label.clone())), ("may", out::flag(device.off.is_none()))];
            if let Some(why) = &device.off {
                fields.push(("why", out::s(why.clone())));
            }
            out::line(out::obj(fields))
        });
        let state = match &flash.state {
            FlashState::Idle => "idle".to_string(),
            FlashState::Flashing(step) => format!("flashing: {step}"),
            FlashState::Done(text) => text.clone(),
            FlashState::Failed(why) => format!("flash failed: {why}"),
            FlashState::Reading(step) => format!("reading the board: {step}"),
            FlashState::ReadFailed(why) => format!("read failed: {why}"),
            FlashState::BackingUp(step) => format!("backing up the board: {step}"),
            FlashState::BackupFailed(why) => format!("back-up failed: {why}"),
        };
        cx.action(ElecOutsideEdit {
            origin: EditOrigin::tool(by).unwrap_or(EditOrigin::Elsewhere),
            label: "asks you to flash: choose the board under Flash to".into(),
            sites: vec![], editors: vec![ElecEditor::Firmware], lines: vec![],
        });
        Ok(out::text(&out::obj(vec![
            ("doc", out::s(fw.doc.clone())),
            ("part", out::s(fw.part.clone())),
            ("rev", out::opt(fw.running_rev.map(out::int))),
            ("boards", out::arr(boards)),
            ("chosen", out::opt(flash.chosen.clone().map(out::s))),
            ("hint", out::opt(flash.hint.clone().map(out::s))),
            ("state", out::s(state)),
            ("asked", out::s("The Firmware pane shows Flash to: the person chooses the board and presses Flash.")),
        ])))
    }

    /// The saved project's file (None: never saved, or a demo), whose folder exports go beside.
    /// O(path) when it changes, a compare otherwise.
    pub fn set_project(&mut self, file: Option<&std::path::Path>) {
        if self.project.as_deref() != file {
            self.project = file.map(std::path::Path::to_path_buf);
            // the traces' writer reads it when it writes
            *self.scope.project.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = self.project.clone();
            self.scope.left_project = true;
        }
    }

    /// Drain the views' notices. A missing message clears the notice in its view.
    pub fn take_notices(&mut self) -> Vec<(NoticeView, Option<String>)> {
        std::mem::take(&mut self.notices)
    }

    /// `elec.export` or `elec.export.validate`, on the pool from the committed snapshot: the
    /// board, its profile (the call's, the board's own, else the standard one) and its fills.
    fn export_call(&mut self, cx: &mut Cx, held: ActionCall, snap: Arc<DesignSnapshot>) {
        use crate::elec_export;
        let arg = |name: &str| held.args.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
        let root = elec_export::root(self.project.as_deref());
        let design = snap.design.clone();
        let job: Box<dyn FnOnce() -> Result<elec_export::Exported, String> + Send> = if held.name == EXPORT {
            let unit = match fab_elec_host::edit_actions::board_unit(&design, "board", arg("board")) {
                Ok(unit) => unit,
                Err(diag) => return self.export_failed(held.call, diag.message),
            };
            let folder = elec_export::Folder::Project(elec_export::folder_of(&root, &unit.name));
            let job = elec_export::ExportJob::from_snapshot(&snap, unit, arg("profile"), folder);
            Box::new(move || elec_export::export(job))
        } else {
            let last = match arg("folder") {
                Some(folder) => {
                    let folder = match elec_export::relative_folder(&root, folder) {
                        Ok(folder) => folder,
                        Err(why) => return self.export_failed(held.call, why),
                    };
                    let unit = match fab_elec_host::edit_actions::board_unit(&design, "board", None) {
                        Ok(unit) => unit,
                        Err(diag) => return self.export_failed(held.call, diag.message),
                    };
                    let profile = unit.factory.clone().unwrap_or_else(|| fab_elec_cam::PROFILES[0].to_string());
                    elec_export::LastExport { unit: unit.id, profile, folder }
                }
                None => match &self.last_export {
                    Some(last) => last.clone(),
                    None => return self.export_failed(held.call, "folder: nothing was exported since the plate opened; name the folder".into()),
                },
            };
            Box::new(move || elec_export::validate(&snap, &last))
        };
        let (tx, rx) = to_ui_oneshot();
        match cx.task_pool().submit_named(Class::Interactive, "elec export", move || { let _ = tx.send(job()); }) {
            Ok(task) => {
                task.detach();
                self.export_calls.push((held.call, rx));
            }
            Err(error) => self.export_failed(held.call, format!("the export could not start: {error}")),
        }
    }

    /// An export that did not happen: its caller's answer, and the board notice.
    fn export_failed(&mut self, call: Delivery, why: String) {
        self.notices.push((NoticeView::Board, Some(format!("Board files not written: {why}"))));
        self.answer(call, Err(why));
    }

    /// Run a read on the pool and answer `call` with it once it comes back (`finish_calls`).
    fn pool_read(&mut self, cx: &mut Cx, call: Delivery, read: impl FnOnce() -> Result<String, String> + Send + 'static) {
        let (tx, rx) = to_ui_oneshot();
        match cx.task_pool().submit_named(Class::Interactive, "elec action read", move || { let _ = tx.send(read()); }) {
            Ok(task) => {
                task.detach();
                if let Some(call) = call {
                    self.read_calls.push((call, rx));
                }
            }
            Err(error) => self.answer(call, Err(format!("the read could not start: {error}"))),
        }
    }

    /// Answer the calls whose outcome or read came back, and send the cue of each AI commit:
    /// its label and what it changed, from the commit itself (`Outcome::Done`), never a diff.
    fn finish_calls(&mut self, cx: &mut Cx) {
        let mut at = 0;
        while at < self.engine_calls.len() {
            let outcome = match self.engine_calls[at].rx.try_recv() {
                Ok(outcome) => Ok(outcome),
                Err(TryRecvError::Empty) => {
                    at += 1;
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err(()),
            };
            let EngineCall { dest, binding, call, name, text, scope, before, reqs, .. } = self.engine_calls.remove(at);
            if let Some((journal, ticket)) = binding { journal.unbind(ticket); }
            let mut proposed_docs = None;
            let call = match call {
                Some(EngineCaller::Proposal { mut docs, .. }) => {
                    if let Ok(Outcome::Proposed { id, .. }) = &outcome { proposed_docs = docs.remove(&id.0); }
                    dest
                }
                Some(EngineCaller::Chat(_)) => dest,
                Some(EngineCaller::BoardEdit(tag)) => {
                    let refusal = match &outcome {
                        Ok(Outcome::Done { seq, .. }) => {
                            self.done_seq = self.done_seq.max(*seq);
                            None
                        }
                        Ok(Outcome::Refused(r)) => Some(r.text.clone()),
                        Ok(Outcome::Proposed { .. }) => Some("the board edit is proposed for review".into()),
                        Ok(Outcome::Declined { .. }) => Some("the board edit was declined".into()),
                        _ => Some("the board closed before the edit finished".into()),
                    };
                    self.answer(dest, refusal.clone().map_or_else(|| Ok("{ok: true}".into()), Err));
                    cx.action(BoardEditDone { tag, refusal });
                    continue;
                }
                Some(EngineCaller::Tidy { bed, unit }) => {
                    if bed == self.bed && cx.global::<Tidying>().boards.remove(&unit) { cx.redraw_all(); }
                    dest
                }
                None => dest,
            };
            if name.starts_with("elec.bom.") && reply(call).is_none() {
                let result = match &outcome {
                    Ok(Outcome::Done { label, .. }) => Ok(label.clone()),
                    Ok(Outcome::Refused(refusal)) => Err(refusal.text.clone()),
                    Ok(Outcome::Proposed { .. }) => Err("BOM edit proposed for review".into()),
                    Ok(Outcome::Declined { .. }) => Err("BOM edit declined".into()),
                    _ => Err("BOM edit did not complete".into()),
                };
                cx.action(fab_elec_view::bom::EditResult(result));
            }
            if let Some(form) = text.as_ref().and_then(|t| t.form.as_ref()) {
                let why = match &outcome {
                    Ok(Outcome::Refused(r)) => Some(r.text.as_str()),
                    Ok(Outcome::Previewed { .. }) => Some("The edit became a preview."),
                    Ok(Outcome::Proposed { .. }) => Some("The edit is proposed for review."),
                    Ok(Outcome::Declined { .. }) => Some("The edit was declined."),
                    Err(()) => Some("The plate changed before the edit finished."),
                    Ok(Outcome::Done { .. }) => None,
                };
                if let Some(why) = why { AddRefused { form: form.clone(), why: why.into() }.post(cx); }
            }
            if let Some(edit) = scope {
                match &outcome {
                    Ok(Outcome::Done { seq, sites, .. }) => self.scope_done(*seq, sites.clone(), edit),
                    Ok(Outcome::Refused(refusal)) => edit.refuse(refusal.text.clone()),
                    Ok(Outcome::Previewed { .. }) => edit.refuse("the edit became a preview".into()),
                    Ok(Outcome::Proposed { .. }) => edit.refuse("the edit is proposed for review".into()),
                    Ok(Outcome::Declined { .. }) => edit.refuse("the edit was declined".into()),
                    Err(()) => edit.refuse("the plate's electronics loaded again: nothing was applied".into()),
                }
            }
            match outcome {
                Ok(Outcome::Done { seq, label, sites, created, by, circuit, notes, .. }) if text.is_some() => {
                    self.done_seq = self.done_seq.max(seq);
                    if let By::Ai { turn, .. } = by {
                        self.turn_steps.push((turn, seq));
                    }
                    let text = text.expect("a text change");
                    let made = self.made(seq, &created);
                    if let Some(origin) = EditOrigin::tool(by) {
                        // The pane washes one range: from the first edit's lines to the last's.
                        let lines = text.lines.first().zip(text.lines.last()).map(|(first, last)| (text.doc.clone(), first.start..last.end));
                        let mut sites = sites;
                        sites.extend(created.into_iter().filter(|sel| !matches!(sel, Sel::Source { .. })));
                        cx.action(ElecOutsideEdit {
                            origin, label: fab_elec_host::edit_actions::cue_words(&label), sites,
                            editors: ElecEditor::of_doc(&text.doc).into_iter().collect(), lines: lines.into_iter().collect(),
                        });
                    }
                    use fab_ai::out;
                    let lines = text.lines.iter().map(|lines| out::line(out::arr([out::int(lines.start + 1), out::int(lines.end)])));
                    let mut fields = vec![
                        ("seq", out::int(seq)), ("label", out::s(label)), ("doc", out::s(text.doc)), ("rev", out::int(text.rev + 1)),
                        ("lines", out::arr(lines)),
                    ];
                    if !text.said.is_empty() {
                        fields.push(("requirements_changed", out::arr(text.said.into_iter().map(out::s))));
                    }
                    if text.id.is_none() {
                        self.answer_edit(call, seq, fields, notes, before, reqs);
                        continue;
                    }
                    // A build of the new text replaces the running image, which starts the run over;
                    // an evaluated document's change moves the run as typing it does.
                    let firmware_built = text.evaluated.is_none() && text.compiled.is_ok();
                    let (state, effect) = self.take_effect(if firmware_built { CircuitChange::Structure } else { circuit });
                    let take = out::obj(vec![("state", out::name(state)), ("effect", out::name(effect))]);
                    if text.evaluated.is_some() {
                        fields.push(("evaluated", out::flag(true)));
                        if !made.is_empty() {
                            fields.push(("made", out::arr(made.into_iter().map(out::s))));
                        }
                    } else {
                        fields.push(("compiled", out::flag(text.compiled.is_ok())));
                        if let Err(why) = text.compiled {
                            fields.push(("why", out::s(format!("not compiled, not checked: {why}"))));
                        }
                    }
                    fields.push(("take", take));
                    self.answer_edit(call, seq, fields, notes, before, reqs);
                }
                Ok(Outcome::Done { seq, label, created, by, targets, circuit, notes, .. }) => {
                    self.done_seq = self.done_seq.max(seq);
                    if let By::Ai { turn, .. } = by {
                        self.turn_steps.push((turn, seq));
                    }
                    let made = self.made(seq, &created);
                    if let Some(origin) = EditOrigin::tool(by) {
                        let mut sites = targets;
                        for sel in created {
                            if !sites.contains(&sel) {
                                sites.push(sel);
                            }
                        }
                        let editors = site_editors(&sites);
                        cx.action(ElecOutsideEdit { origin, label: fab_elec_host::edit_actions::cue_words(&label), sites, editors, lines: vec![] });
                    }
                    use fab_ai::out;
                    let (state, effect) = self.take_effect(circuit);
                    let take = out::obj(vec![("state", out::name(state)), ("effect", out::name(effect))]);
                    let mut fields = vec![("seq", out::int(seq)), ("label", out::s(label)), ("take", take)];
                    if !made.is_empty() {
                        fields.push(("made", out::arr(made.into_iter().map(out::s))));
                    }
                    if name == fab_elec_host::edit_actions::ROUTE.name {
                        fields.push(("route", self.route_summary()));
                    }
                    self.answer_edit(call, seq, fields, notes, before, reqs);
                }
                // A text change the engine refused (the document moved on, another load) says
                // what to do next in the AI's words.
                Ok(Outcome::Refused(refusal)) => match &text {
                    Some(text) if text.evaluated.is_some() && refusal.text.starts_with(fab_elec_host::MISTAKE) => {
                        let answer = self.mistake_refusal(text, &refusal);
                        if let Some(call) = call {
                            self.finish_answer(call, "refused", answer);
                        }
                    }
                    Some(text) => self.answer(call, Err(format!("{}: nothing was committed; read {} again with elec.doc.read", refusal.text, text.doc))),
                    None => self.answer(call, Err(refusal.text.clone())),
                },
                Ok(Outcome::Previewed { .. }) => self.answer(call, Err("the edit became a preview, which this path never asks for".into())),
                Ok(Outcome::Proposed { id, shown, checks, requirements }) => {
                    self.pool_read(cx, call, move || {
                        let docs = proposed_docs.ok_or("the proposal's documents were not published")?;
                        Ok(fab_ai::out::text(&fab_ai::out::obj(proposal_fields(id.0, shown, "ready", &docs, checks.as_deref(), requirements.as_deref(), 0))))
                    });
                }
                Ok(Outcome::Declined { id }) => self.answer(call, Ok(format!("{{state: @declined id: {}}}", id.0))),
                Err(()) => self.answer(call, Err("the plate's electronics loaded again: nothing was applied".into())),
            }
        }
        let mut at = 0;
        while at < self.export_calls.len() {
            let result = match self.export_calls[at].1.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => {
                    at += 1;
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err("the export stopped before it answered".into()),
            };
            let (call, _) = self.export_calls.remove(at);
            match result {
                Ok(done) => {
                    if done.last.is_some() {
                        self.last_export = done.last;
                    }
                    if let Some(notice) = done.notice {
                        self.notices.push((NoticeView::Board, Some(notice)));
                    }
                    self.answer(call, Ok(done.answer));
                }
                Err(why) => self.export_failed(call, why),
            }
        }
        let mut at = 0;
        while at < self.read_calls.len() {
            match self.read_calls[at].1.try_recv() {
                Ok(result) => {
                    let (call, _) = self.read_calls.remove(at);
                    self.answer(Some(call), result);
                }
                Err(TryRecvError::Empty) => at += 1,
                Err(TryRecvError::Disconnected) => {
                    let (call, _) = self.read_calls.remove(at);
                    self.answer(Some(call), Err("the read stopped before it answered".into()));
                }
            }
        }
    }

    /// A checked text change the engine refused for a mistake it adds: nothing was committed, and
    /// where the first mistake is (line and column from 1, in the changed text when it is in the
    /// changed document), with the others' words. O(text).
    fn mistake_refusal(&self, text: &TextDone, refusal: &fab_elec_view::Refusal) -> String {
        use fab_ai::out;
        let message = refusal.text.strip_prefix(fab_elec_host::MISTAKE).unwrap_or(&refusal.text);
        let mut row = Vec::new();
        if let Some(&Sel::Source { doc, start, .. }) = refusal.site.as_ref() {
            let other = (Some(doc) != text.id).then(|| self.driver.snap().and_then(|snap| snap.docs.as_ref()
                .and_then(|docs| docs.texts.iter().find(|held| held.doc == doc).map(|held| (held.name.clone(), held.text.clone()))))).flatten();
            let located = match other {
                Some((name, held)) => Some((name, line_col(&held, start as usize))),
                None if Some(doc) == text.id => text.evaluated.as_ref().map(|new| (text.doc.clone(), line_col(new, start as usize))),
                None => None,
            };
            if let Some((name, (line, col))) = located {
                row = vec![("doc", out::s(name)), ("line", out::int(line)), ("col", out::int(col))];
            }
        }
        row.push(("message", out::s(message.to_string())));
        out::text(&out::obj(vec![
            ("error", out::s(format!("{} does not evaluate with the change, so nothing was committed; it stays at rev {}", text.doc, text.rev))),
            ("diagnostics", out::arr([out::line(out::obj(row))])),
        ]))
    }

    /// Answer the AI edits whose commit every check has run on: the answer gains `checks`,
    /// what the edit changed for them, in `elec.check.list`'s words. A wait ends at the first
    /// snapshot at or after its commit with no check pending. O(findings) per answer; nothing
    /// while the checks run.
    fn finish_checks(&mut self) {
        use fab_ai::out;
        let Some(snap) = self.driver.snap().cloned() else { return };
        let at = snap.last_commit.as_ref().map_or(0, |commit| commit.seq);
        if !fab_elec_host::edit_actions::checks_current(&snap) || !self.check_waits.iter().any(|wait| wait.before.is_some() && wait.seq <= at) {
            return;
        }
        let shown = shown_findings(&snap);
        let (ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.check_waits).into_iter().partition(|wait| wait.before.is_some() && wait.seq <= at);
        self.check_waits = waiting;
        for mut wait in ready {
            let before = wait.before.take().expect("a wait for its checks");
            let mut new: Vec<&fab_elec_circuit::Violation> = snap.violations.value.iter()
                .filter(|v| shown.binary_search(&v.id).is_ok() && before.binary_search(&v.id).is_err()).collect();
            new.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.id.cmp(&b.id)));
            let gone = before.iter().filter(|id| shown.binary_search(id).is_err()).count();
            let listed = new.len().min(EDIT_FINDINGS);
            let mut checks = vec![
                ("new", out::arr(new[..listed].iter().map(|v| out::S::Verbatim(fab_elec_host::edit_actions::finding_text(&snap.design, v))))),
                ("gone", out::int(gone)),
            ];
            if new.len() > listed {
                checks.push(("more", out::s(format!("{} more new findings: elec.check.list lists them", new.len() - listed))));
            }
            wait.fields.push(("checks".into(), out::obj(checks)));
            if wait.reqs.is_some() {
                self.check_waits.push(wait);
            } else {
                self.answer(wait.call, Ok(out::text(&out::S::Object(None, wait.fields))));
            }
        }
        self.finish_reqs();
    }

    /// Answer the AI edits whose checks are in and whose requirements are judged on their commit
    /// (on a snapshot their checks ran on, for one that answers `checks`): the answer gains
    /// `requirements`, what the edit changed for them against the rows shown when it was sent
    /// (`req_actions::req_delta`). O(requirements) per answer; nothing while none is ready.
    fn finish_reqs(&mut self) {
        use fab_ai::out;
        let Some(ReqJudged { seq, checks, shown, .. }) = self.req_judged.clone() else { return };
        let ready = |wait: &CheckWait| wait.before.is_none() && wait.reqs.is_some() && wait.seq <= seq && (checks || !wait.checks);
        if !self.check_waits.iter().any(ready) {
            return;
        }
        let (ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.check_waits).into_iter().partition(ready);
        self.check_waits = waiting;
        for CheckWait { call, mut fields, reqs, .. } in ready {
            let reqs = reqs.expect("a wait for its requirements");
            if let Some(delta) = fab_elec_host::req_actions::req_delta(&reqs, shown.as_ref().map(|shown| &shown.report)) {
                fields.push(("requirements".into(), out::S::Verbatim(delta)));
            }
            self.answer(call, Ok(out::text(&out::S::Object(None, fields))));
        }
    }

    /// What commit `seq` made, in the reads' words: each new part by its reference, each new net
    /// by its name, each new link as link N. Names come from that commit's snapshot; none while
    /// the shown snapshot is another commit's. O(created).
    fn made(&self, seq: u64, created: &[Sel]) -> Vec<String> {
        let Some(snap) = self.driver.snap().filter(|snap| snap.last_commit.as_ref().is_some_and(|commit| commit.seq == seq)) else {
            return Vec::new();
        };
        let mut made: Vec<String> = Vec::new();
        for sel in created {
            let name = match sel {
                Sel::Comp(at) => snap.design.unit(at.board).and_then(|unit| unit.circuit.comps.get(at.comp.ix())).map(|comp| comp.refdes.clone()),
                Sel::Net(at) => snap.design.unit(at.board).and_then(|unit| unit.circuit.nets.get(at.net.ix())).map(|net| net.name.clone()),
                Sel::Link(id) => Some(format!("link {}", id.0)),
                _ => None,
            };
            if let Some(name) = name.filter(|name| !made.contains(name)) {
                made.push(name);
            }
        }
        made
    }

    /// The ended route job as `elec.route` answers it: its counts and each net it left open with
    /// why, in the words the board's route line uses. O(open nets).
    fn route_summary(&self) -> fab_ai::out::S {
        use fab_ai::out;
        let Some(snap) = self.driver.snap() else { return out::opt(None) };
        let Some(job) = snap.job.as_deref() else { return out::opt(None) };
        let board = snap.design.unit(job.status.unit).and_then(|unit| unit.board.as_ref());
        let open = job.open.iter().map(|(net, reason)| {
            let name = board.and_then(|board| board.nets.get(net.ix())).map_or_else(|| format!("net {}", net.0), |net| net.name.clone());
            let why = board.map_or_else(String::new, |board| fab_elec_view::board::routeline::why_open(board, reason));
            out::obj(vec![("net", out::s(name)), ("why", out::s(why))])
        });
        // A finished job's counts are its last proposal's; a stopped one's, its last status.
        let (end, routed, failed) = match (job.end, self.driver.job_metrics()) {
            (Some(fab_elec_view::JobEnd::Finished), Some(metrics)) => ("finished", metrics.nets_routed, metrics.nets_open),
            _ => ("stopped", job.status.routed, job.status.failed),
        };
        out::obj(vec![
            ("end", out::name(end)),
            ("routed", out::int(routed)),
            ("failed", out::int(failed)),
            ("open", out::arr(open)),
        ])
    }

    /// What a commit does to the take, as the edit's answer says it: the run's state (playing,
    /// held, or none: no run, a stopped bench, nothing wanting it) and what the circuit change
    /// does to it (a value is retuned where it is heard, a structural change starts the run
    /// over, a board edit leaves it). `elec.sim.status` says when the run has it.
    fn take_effect(&self, circuit: CircuitChange) -> (&'static str, &'static str) {
        let state = match &self.sim {
            Some(sim) if !self.sim_wants.is_empty() && !sim.stopped() => if sim.status().playing { "playing" } else { "held" },
            _ => return ("none", "none"),
        };
        (state, match circuit {
            CircuitChange::None => "none",
            CircuitChange::Values => "retune",
            CircuitChange::Structure => "restart",
        })
    }

    /// The newest committed step the run was made from (0 with no run, or before any).
    fn reflects(&self) -> u64 {
        let Some(sim) = &self.sim else { return 0 };
        let source = sim.generation();
        self.gens.iter().rev().find(|&&(generation, _)| generation <= source).map_or(0, |&(_, seq)| seq)
    }

    /// Note the committed generation the engine published, with the newest commit in it, and drop
    /// the generations the run has passed but the newest of them. O(1) amortised per event.
    fn note_generation(&mut self) {
        let Some(snap) = self.driver.snap() else { return };
        let generation = snap.design.generation;
        if self.gens.back().is_none_or(|&(g, _)| g != generation) {
            self.gens.push_back((generation, snap.last_commit.as_ref().map_or(0, |c| c.seq)));
        }
        let passed = self.sim.as_ref().map_or(u64::MAX, |sim| sim.generation());
        while self.gens.len() > 1 && self.gens[1].0 <= passed {
            self.gens.pop_front();
        }
    }

    /// Start the counted check of the bench the run plays (`board`, when given, must be its board)
    /// to `tstop` (else the bench's stop, else 20 ms), answering `call` with its report: a run
    /// of its own on the pool, from the running lowering with the run's firmware, judged at every
    /// point; the live run and its verdicts go on untouched. A check already running stops and
    /// answers what it got. It starts once the bench's lowering is in (`pump_check`). O(1) on
    /// the UI thread here.
    fn check_bench(&mut self, cx: &mut Cx, call: Delivery, board: Option<String>, tstop: Option<f64>) {
        let Some(snap) = self.driver.snap().cloned() else { return self.answer(call, Err("the design is still loading".into())) };
        let choice = cx.get_global_ref::<ElecLive>().and_then(|live| live.chosen_bench.clone());
        let Some(bench) = fab_elec_view::snapshot::run_bench(&snap.benches, choice.as_deref()) else {
            return self.answer(call, Err("the design has no bench to check: a bench document states one with bench(..)".into()));
        };
        if let Some(name) = board {
            let unit = match fab_elec_host::edit_actions::board_unit(&snap.design, "board", Some(&name)) {
                Ok(unit) => unit,
                Err(diag) => return self.answer(call, Err(diag.message)),
            };
            if !matches!(bench.out.scope, fab_elec_lang::BenchScope::Design(id) if id == unit.id) {
                return self.answer(call, Err(format!("board: the bench that runs, {}, is not {}'s: choose one of its benches in the recording bar first", bench.out.name, unit.name)));
            }
        }
        if self.sim.is_none() {
            return self.answer(call, Err("no bench runs here".into()));
        }
        if let Some(mut old) = self.check.take().filter(|old| old.rx.is_some() || old.generation.is_none()) {
            old.stop.store(true, Ordering::Relaxed);
            for call in std::mem::take(&mut old.calls) {
                self.answer(Some(call), Err("stopped: a newer check of the bench took its place".into()));
            }
        }
        let shown = Arc::new(BenchCheck { bench: bench.out.name.clone(), expects: bench.out.expects.clone(), tstop: tstop.or(bench.out.stop).unwrap_or(20e-3), report: None, earlier: false, reached: Default::default() });
        self.check = Some(CheckRun { calls: call.into_iter().collect(), shown: shown.clone(), stop: Arc::default(), generation: None, rx: None });
        Self::show_check(cx, Some(shown));
        self.pump_check(cx);
    }

    /// Stop check: the running check ends within a slice of wall time and answers what it got;
    /// one still waiting for its lowering goes, its calls answered so.
    fn stop_check(&mut self, cx: &mut Cx) {
        let Some(check) = self.check.as_mut() else { return };
        if check.rx.is_some() {
            check.stop.store(true, Ordering::Relaxed);
        } else if check.generation.is_none() {
            let calls = std::mem::take(&mut check.calls);
            self.check = None;
            for call in calls {
                self.answer(Some(call), Err("stopped before its run started".into()));
            }
            Self::show_check(cx, None);
        }
    }

    /// The counted check's next step, on every event while there is one: start it once the
    /// bench's lowering is in (no lowering in flight, its numbering the run's, its firmware's
    /// maker made), take its report, or mark the shown one as of an earlier design once the run's
    /// source moves on. O(1) unless it starts or ends; the run is on the pool (`Class::Visible`).
    fn pump_check(&mut self, cx: &mut Cx) {
        let (Some(check), Some(sim)) = (self.check.as_mut(), self.sim.as_ref()) else { return };
        match (check.generation, &check.rx) {
            (None, _) => {
                let Some(lowered) = sim.lowered().cloned() else {
                    if sim.lowering() {
                        return;
                    }
                    let calls = std::mem::take(&mut check.calls);
                    self.check = None;
                    for call in calls {
                        self.answer(Some(call), Err("the bench does not run yet: play it (or open a view of it) first".into()));
                    }
                    return;
                };
                let index = sim.index().clone();
                let maker = sim.cosim_maker().cloned();
                if sim.lowering() || index.generation != lowered.index.generation || (!lowered.firmware.is_empty() && maker.is_none()) {
                    return;
                }
                let (tx, rx) = to_ui_oneshot();
                let (expects, tstop, stop, reached) = (check.shown.expects.clone(), check.shown.tstop, check.stop.clone(), check.shown.reached.clone());
                let job = move || {
                    let mut lowered = fab_elec_bench::Lowered::clone(&lowered);
                    lowered.index = fab_elec_bench::ValueIndex::clone(&index);
                    let co = maker.as_ref().and_then(|make| make(&lowered, CHECK_MEMBER));
                    // how far it got, for the shelf: a store and a UI signal a slice (50 ms)
                    let progress = |t: f64| {
                        reached.set(t);
                        makepad_widgets::SignalToUI::set_ui_signal();
                    };
                    let _ = tx.send(fab_elec_bench::bench_run(lowered, expects, tstop, co, &stop, &progress));
                };
                match cx.task_pool().submit_named(Class::Visible, "elec bench check", job) {
                    Ok(task) => {
                        task.detach();
                        check.generation = Some(sim.generation());
                        check.rx = Some(rx);
                    }
                    Err(why) => {
                        let calls = std::mem::take(&mut check.calls);
                        self.check = None;
                        for call in calls {
                            self.answer(Some(call), Err(format!("the check could not start: {why}")));
                        }
                    }
                }
            }
            (Some(_), Some(rx)) => {
                let report = match rx.try_recv() {
                    Ok(report) => report,
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => fab_elec_bench::BenchReport {
                        states: Vec::new(), diags: Vec::new(), points: 0, t: 0.0, error: Some("the check's run ended without a report".into()), rescues: Vec::new(), stopped: false,
                    },
                };
                check.rx = None;
                let calls = std::mem::take(&mut check.calls);
                let text = check_text(&check.shown, &report);
                let shown = Arc::new(BenchCheck { report: Some(report), ..BenchCheck::clone(&check.shown) });
                check.shown = shown.clone();
                let ran_on = check.generation;
                for call in calls {
                    self.answer(Some(call), Ok(text.clone()));
                }
                // The bench's last counted check, for its requirements.
                if let (Some(ran_on), Some(run)) = (ran_on, fab_elec_host::req_actions::bench_run(&shown, true, Cx::time_now())) {
                    self.req_benches.retain(|(name, ..)| *name != shown.bench);
                    self.req_benches.push((shown.bench.clone(), ran_on, run));
                    self.rejudge(cx);
                }
                Self::show_check(cx, Some(shown));
            }
            (Some(generation), None) => {
                if !check.shown.earlier && sim.generation() != generation {
                    let shown = Arc::new(BenchCheck { earlier: true, ..BenchCheck::clone(&check.shown) });
                    check.shown = shown.clone();
                    Self::show_check(cx, Some(shown));
                }
            }
        }
    }

    /// Put the check up for the EXPECTATIONS shelf (`ElecLive::check`), which follows on the next
    /// signal.
    fn show_check(cx: &mut Cx, shown: Option<Arc<BenchCheck>>) {
        if cx.get_global_ref::<ElecLive>().is_some() {
            cx.get_global::<ElecLive>().check = shown;
        }
        makepad_widgets::SignalToUI::set_ui_signal();
    }

    /// A bench action. Status can wait for the run to reflect a step. Play, pause and rate go
    /// through the transport, and a microphone pick goes through the Firmware pane's player.
    /// The network read copies the published connection status and formats one log page on the pool.
    fn sim_call(&mut self, cx: &mut Cx, held: ActionCall) {
        let arg = |name: &str| held.args.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone());
        let cmds = match held.name {
            "elec.sim.status" => {
                let Some(wait) = arg("wait") else {
                    let text = self.status_text();
                    return self.answer(held.call, Ok(text));
                };
                let Ok(seq) = wait.replace('_', "").parse::<u64>() else {
                    return self.answer(held.call, Err(format!("wait: expected a step, got {wait}")));
                };
                let newest = self.gens.back().map_or(0, |&(_, seq)| seq).max(self.done_seq).max(self.driver.undo_step().unwrap_or(0));
                if seq > newest {
                    return self.answer(held.call, Err(format!("wait: no step {seq} yet; the newest is {newest}")));
                }
                if let Some(call) = held.call {
                    self.status_waits.push(StatusWait { call, seq, sent: None });
                    self.check_waits();
                }
                return;
            }
            "elec.sim.leds" => {
                let text = self.leds_text();
                return self.answer(held.call, Ok(text));
            }
            "elec.sim.mic" => {
                let file = match mic_file(&arg("file").expect("a required field, checked")) {
                    Ok(file) => file,
                    Err(why) => return self.answer(held.call, Err(why)),
                };
                cx.action(crate::elec_mic::PlayFile { bed: held.bed, file, call: held.call });
                return;
            }
            "elec.sim.net" => {
                let from = arg("from").unwrap_or_else(|| "0".into());
                let Ok(from) = from.trim().replace('_', "").parse::<usize>() else {
                    return self.answer(held.call, Err("from: expected an arrival index".into()));
                };
                let board = self.sim_mut().filter(|s| s.live_run().is_some()).and_then(|s| s.values())
                    .and_then(|v| v.co.as_ref()).and_then(|co| co.get::<fab_elec_mcu_cosim::FwState>());
                let Some(board) = board else { return self.answer(held.call, Err("No firmware board is running.".into())); };
                let Some((status, log)) = board.net.clone().zip(board.net_log.clone()) else {
                    return self.answer(held.call, Err("The running board has no network connections.".into()));
                };
                let (tx, rx) = to_ui_oneshot();
                match cx.task_pool().submit_named(Class::Interactive, "read board network", move || {
                    let _ = tx.send(net_page(&status, &log, from));
                }) {
                    Ok(task) => {
                        task.detach();
                        if let Some(call) = held.call { self.read_calls.push((call, rx)); }
                    }
                    Err(why) => self.answer(held.call, Err(format!("the network read could not start: {why}"))),
                }
                return;
            }
            "elec.sim.play" => match arg("rate").map(|rate| parse_rate(&rate)).transpose() {
                Ok(rate) => rate.map(SimCmd::SetRate).into_iter().chain([SimCmd::Play]).collect::<Vec<_>>(),
                Err(error) => return self.answer(held.call, Err(error)),
            },
            "elec.sim.pause" => vec![SimCmd::Pause],
            "elec.sim.step" => {
                let dt = match fab_elec_view::instruments::tools::call::parse_field(&fab_elec_simhost::actions::STEP.fields[0], &arg("dt").expect("a required field, checked")) {
                    Ok(fab_elec_view::instruments::tools::call::Value::Num(dt)) if dt > 0.0 => dt,
                    Ok(_) => return self.answer(held.call, Err("dt: expected a positive time, such as 1ms".into())),
                    Err(why) => return self.answer(held.call, Err(why)),
                };
                // A stopped run starts again from 0, as the transport's step does.
                let from = self.sim.as_ref().filter(|sim| !sim.stopped()).and_then(|sim| sim.values()).map_or(0.0, |values| values.t);
                return self.step_call(cx, held.call, SimCmd::Step(dt), Some(from + dt));
            }
            "elec.sim.step_fw" => {
                use fab_elec_sim::cosim::StepTo;
                let to = match arg("to").as_deref().map(|to| to.trim().trim_start_matches('@')) {
                    Some("handler_entry") => StepTo::HandlerEntry,
                    Some("handler_exit") => StepTo::HandlerExit,
                    _ => StepTo::Statement,
                };
                // The firmware's step buttons' own rule: a bound firmware, and a step the device takes.
                let offered = cx.get_global_ref::<ElecLive>()
                    .map(|live| fab_elec_view::live::fw_steps::steps(live.sim.firmware.is_some(), live.sim.co.as_ref()));
                let why = match offered {
                    None => Some("No firmware board is running."),
                    Some(steps) if !steps.shown => Some("No firmware board is running."),
                    Some(steps) if to == StepTo::HandlerExit && !steps.out => Some("to: no handler runs to step out of; step to a statement or a handler entry"),
                    Some(steps) if !steps.step => Some("The firmware cannot step from here: it has halted, or its build has no step map yet."),
                    Some(_) => None,
                };
                if let Some(why) = why {
                    return self.answer(held.call, Err(why.into()));
                }
                return self.step_call(cx, held.call, SimCmd::StepFw(to), None);
            }
            "elec.sim.set" => {
                let Some(snap) = self.driver.snap().cloned() else { return self.answer(held.call, Err("the design is still loading".into())) };
                let (comp, part) = match fab_elec_host::edit_actions::find_comp(&snap.design, "comp", &arg("comp").expect("a required field, checked")) {
                    Ok(found) => found,
                    Err(diag) => return self.answer(held.call, Err(diag.message)),
                };
                let text = arg("value").expect("a required field, checked");
                // A plain number is the value itself (a knob's place, 0 to 1); a quantity reads in the part's unit.
                let value = match text.trim().replace('_', "").parse::<f64>() {
                    Ok(value) if value.is_finite() => value,
                    _ => match part.value.as_ref().map(|current| fab_elec_lang::units::parse_value(&text, current, &part.part.kind)) {
                        Some(Ok(value)) => match value.qty {
                            Some(qty) => qty.si,
                            None => return self.answer(held.call, Err(format!("value: {} takes a number", part.refdes))),
                        },
                        Some(Err(why)) => return self.answer(held.call, Err(format!("value: {why}"))),
                        None => return self.answer(held.call, Err(format!("value: not a number: {text}"))),
                    },
                };
                let Some(sim) = self.sim.as_ref() else {
                    return self.answer(held.call, Err("The bench is not running: elec.sim.play or elec.sim.step starts it.".into()));
                };
                let cmd = SimCmd::SetParam { comp, value };
                let effect = !sim.index().command(&cmd).is_empty();
                cx.action(SimAction::Cmd(cmd));
                use fab_ai::out;
                return self.answer(held.call, Ok(out::text(&out::obj(vec![("effect", out::flag(effect))]))));
            }
            "elec.sim.probe" => {
                let Some(snap) = self.driver.snap().cloned() else { return self.answer(held.call, Err("the design is still loading".into())) };
                let target = match fab_elec_host::edit_actions::find_target(&snap.design, "target", &arg("target").expect("a required field, checked")) {
                    Ok(target) => target,
                    Err(diag) => return self.answer(held.call, Err(diag.message)),
                };
                let measure = arg("measure").map_or_else(|| "now".to_string(), |m| m.trim().trim_start_matches('@').to_string());
                let text = self.probe_text(&target, &measure);
                return self.answer(held.call, text);
            }
            "elec.bench.run" => {
                use fab_elec_view::instruments::tools::call::{parse_field, Value};
                let def = &fab_elec_simhost::actions::BENCH_RUN;
                let tstop = match arg("tstop").map(|text| parse_field(&def.fields[1], &text)) {
                    None => None,
                    Some(Ok(Value::Num(t))) if t > 0.0 && t.is_finite() => Some(t),
                    Some(Ok(_)) => return self.answer(held.call, Err("tstop: expected a positive time, such as 20ms".into())),
                    Some(Err(why)) => return self.answer(held.call, Err(why)),
                };
                return self.check_bench(cx, held.call, arg("board"), tstop);
            }
            "elec.sim.rate" => match parse_rate(&arg("rate").expect("a required field, checked")) {
                Ok(rate) => vec![SimCmd::SetRate(rate)],
                Err(error) => return self.answer(held.call, Err(error)),
            },
            other => return self.answer(held.call, Err(format!("{other} has no executor in this app"))),
        };
        for cmd in cmds {
            cx.action(SimAction::Cmd(cmd));
        }
        if let Some(call) = held.call {
            self.run_calls.push((call, held.name));
        }
    }

    /// Send a step as the transport's own action and answer `call` once the run stands after it.
    fn step_call(&mut self, cx: &mut Cx, call: Delivery, cmd: SimCmd, to: Option<f64>) {
        let sent = self.sim.as_ref().and_then(|sim| sim.values()).cloned();
        cx.action(SimAction::Cmd(cmd));
        if let Some(call) = call {
            self.step_waits.push(StepWait { call, to, sent });
        }
    }

    /// Answer the step calls the run has finished: a newer publication that stands (not
    /// running, no firmware step armed), at or past a timed step's end. A run that ended answers
    /// with its error. O(waits), only while one waits.
    fn check_steps(&mut self) {
        use fab_ai::out;
        let values = self.sim.as_ref().and_then(|sim| sim.values()).cloned();
        let error = self.sim.as_ref().and_then(|sim| sim.error()).map(str::to_string);
        let mut at = 0;
        while at < self.step_waits.len() {
            let wait = &self.step_waits[at];
            let stands = values.as_ref()
                .filter(|values| wait.sent.as_ref().is_none_or(|sent| !Arc::ptr_eq(sent, values)))
                .filter(|values| !values.running && !values.stepping && wait.to.is_none_or(|to| values.t >= to - 1e-9));
            let answer = match (stands, &error) {
                (Some(values), _) => Ok(out::text(&out::obj(vec![("time", out::n(values.t))]))),
                (None, Some(error)) => Err(format!("the run ended: {error}")),
                (None, None) => {
                    at += 1;
                    continue;
                }
            };
            let call = wait.call;
            self.step_waits.remove(at);
            self.answer(Some(call), answer);
        }
    }

    /// `elec.sim.probe`: a net's voltage, a pin's current or a part's dissipation from the newest
    /// values of the running lowering; a net's interval mean, min or max. O(1).
    fn probe_text(&self, target: &Sel, measure: &str) -> Result<String, String> {
        use fab_ai::out;
        let sim = self.sim.as_ref().ok_or("The bench is not running: elec.sim.play or elec.sim.step starts it.")?;
        let index = sim.index();
        let values = sim.values().filter(|values| values.generation == index.generation)
            .ok_or("The bench has no values of the current circuit yet: step or play it first.")?;
        let missing = || "target: not in the running circuit".to_string();
        let now_only = |what: &str| if measure == "now" { Ok(()) } else { Err(format!("measure: a {what} reads now only; mean, min and max are a net's")) };
        let (value, unit) = match *target {
            Sel::Net(net) => {
                let row = index.net(net).ok_or_else(missing)?;
                let list = match measure {
                    "mean" => &values.net_mean,
                    "min" => &values.net_min,
                    "max" => &values.net_max,
                    _ => &values.net_v,
                };
                (list.get(row).copied(), "V")
            }
            Sel::Pin(pin) => {
                now_only("pin")?;
                (index.pin(pin).and_then(|row| values.branch_i.get(row).copied()), "A")
            }
            Sel::Comp(comp) => {
                now_only("part")?;
                (index.comp(comp).and_then(|row| values.part_p.get(row).copied()), "W")
            }
            _ => return Err("target: a net, a pin or a part".into()),
        };
        let value = value.ok_or_else(missing)?;
        let mut fields = vec![("value", out::n(f64::from(value))), ("unit", out::s(unit)), ("t", out::n(values.t))];
        if measure != "now" {
            fields.push(("since", out::n(values.since)));
        }
        Ok(out::text(&out::obj(fields)))
    }

    /// Answer the status waits the run now satisfies. A playing run has the step once it
    /// reflects it, has published values stepped with the commands sent by then, past the time
    /// the newest heard edit goes in at (`SimHost::heard_edit`: the run went back there and
    /// renders on, the old circuit's values until it passes it), and renders no re-render of the
    /// take; a held (paused) run once it reflects the step, as its values move only when it
    /// plays; a bench nothing runs (no run, stopped, nothing wanting it) at once. O(waits), only
    /// while one waits.
    fn check_waits(&mut self) {
        let reflects = self.reflects();
        let idle = self.sim_wants.is_empty() || self.sim.as_ref().is_none_or(|sim| sim.stopped());
        let status = self.sim.as_ref().map(|sim| sim.status());
        let playing = status.as_ref().is_some_and(|status| status.playing);
        let rerendering = status.as_ref().is_some_and(|status| status.rerender.is_some());
        let past_heard = status.as_ref().is_some_and(|status| self.sim.as_ref().and_then(|sim| sim.heard_edit()).is_none_or(|(_, from)| status.t >= from));
        let mut at = 0;
        while at < self.status_waits.len() {
            let wait = &mut self.status_waits[at];
            if reflects >= wait.seq && wait.sent.is_none() {
                wait.sent = self.sim.as_ref().map(|sim| sim.sent_mark());
            }
            let stepped = wait.sent.is_some_and(|mark| self.sim.as_ref().is_some_and(|sim| sim.stepped_past(mark)));
            let has = reflects >= wait.seq && (!playing || (stepped && past_heard && !rerendering));
            if idle || has {
                let call = wait.call;
                self.status_waits.remove(at);
                let text = self.status_text();
                self.answer(Some(call), Ok(text));
            } else {
                at += 1;
            }
        }
    }

    /// The transport calls whose action batch the host has handled, answered with what the
    /// bench shows now.
    fn finish_run_calls(&mut self) {
        use fab_ai::out;
        for (call, name) in std::mem::take(&mut self.run_calls) {
            let status = self.sim.as_ref().map(|sim| sim.status());
            let row = match name {
                "elec.sim.rate" => out::obj(vec![
                    ("rate_asked", status.as_ref().map_or(out::opt(None), |st| rate_out(st.rate_asked))),
                    ("rate_achieved", out::opt(status.as_ref().and_then(|st| st.rate_achieved).map(rate_out))),
                ]),
                _ => out::obj(vec![("time", out::n(status.as_ref().map_or(0.0, |st| st.t)))]),
            };
            self.answer(Some(call), Ok(out::text(&row)));
        }
    }

    /// `elec.sim.status`: what the transport row shows, the step the run reflects and where the
    /// take renders again from.
    fn status_text(&self) -> String {
        use fab_ai::out;
        let status = self.sim.as_ref().map(|sim| sim.status());
        let st = status.as_ref();
        out::text(&out::obj(vec![
            ("t", out::n(st.map_or(0.0, |st| st.t))),
            ("playing", out::flag(st.is_some_and(|st| st.playing))),
            ("stepping", out::flag(st.is_some_and(|st| st.stepping))),
            ("rate_asked", st.map_or(out::opt(None), |st| rate_out(st.rate_asked))),
            ("rate_achieved", out::opt(st.and_then(|st| st.rate_achieved).map(rate_out))),
            ("limited_by", out::s(st.and_then(|st| st.limited_by).map_or(String::new(), |limit| format!("{limit:?}").to_lowercase()))),
            ("steady", out::flag(st.is_some_and(|st| st.steady))),
            ("reflects", out::int(self.reflects())),
            ("rerender", out::opt(st.and_then(|st| st.rerender).map(out::n))),
        ]))
    }

    /// `elec.sim.leds`: each LED of the live bench, by its component path.
    fn leds_text(&self) -> String {
        use fab_ai::out;
        let (Some(sim), Some(snap)) = (&self.sim, self.driver.snap()) else { return out::text(&out::obj(vec![("leds", out::arr([]))])) };
        let design = &snap.design;
        let leds = sim.leds(design).into_iter().map(|led| {
            let path = design.unit(led.part.board).and_then(|unit| unit.circuit.comps.get(led.part.comp.ix())).map_or(String::new(), |comp| comp.path.clone());
            out::obj(vec![
                ("part", out::s(path)),
                ("i", out::n(led.i as f64)),
                ("i_mean", out::n(led.i_mean as f64)),
                ("brightness", out::n(led.brightness as f64)),
                ("rgb", out::arr(led.rgb.into_iter().flatten().map(|c| out::n(c as f64)))),
            ])
        });
        out::text(&out::obj(vec![("leds", out::arr(leds))]))
    }

    pub fn undo(&mut self, _cx: &mut Cx) {
        if !self.settled || self.outside.is_some() {
            return self.drop_edit("an undo");
        }
        self.driver.undo();
    }

    pub fn redo(&mut self, _cx: &mut Cx) {
        if !self.settled || self.outside.is_some() {
            return self.drop_edit("a redo");
        }
        self.driver.redo();
    }

    /// The newest undoable electronics step (for the shared undo order).
    pub fn undo_step(&self) -> Option<u64> {
        self.driver.undo_step()
    }

    /// The newest redoable electronics step (for the shared undo order).
    pub fn redo_step(&self) -> Option<u64> {
        self.driver.redo_step()
    }

    /// The committed design, None before the engine's first snapshot.
    pub fn design(&self) -> Option<&Arc<Design>> {
        self.driver.snap().map(|snap| &snap.design)
    }

    /// The live bench, while something wants a run (None before and after).
    /// This computer's firmware network choice for the project on the bed (`elec_net`).
    pub fn set_network(&mut self, cx: &mut Cx, ctx: crate::elec_net::NetContext) {
        self.firmware.set_network(cx, self.sim.as_mut(), ctx);
    }

    /// When the twin last opened a real connection, once per new time.
    pub fn take_net_used(&mut self) -> Option<i64> {
        self.firmware.take_net_used()
    }

    pub(crate) fn sim_mut(&mut self) -> Option<&mut SimHost> {
        self.sim.as_mut().filter(|_| self.resume_after_failure.is_none())
    }

    /// Keep one scan in flight. An import that lands during the scan requests another pass.
    fn pump_imports(&mut self, cx: &mut Cx) {
        if let Some(result) = self.import_scan.as_mut().and_then(TaskHandle::try_take) {
            self.import_scan = None;
            match result {
                Ok(entries) => self.imported_catalog = entries,
                Err(e) => log!("electronics: could not scan the local parts library: {e:?}"),
            }
        }
        if !self.imports_dirty || self.import_scan.is_some() { return; }
        self.imports_dirty = false;
        let Some(root) = crate::part_models::library() else { return };
        match cx.task_pool().submit_named(Class::Background, "local parts catalog", move || {
            let paths = fab_elec_import::library::Library::new(root).parts(&fab_elec_import::easyeda::Lcsc);
            let mut docs = Vec::with_capacity(paths.len());
            for (number, path) in paths {
                match std::fs::read_to_string(path) {
                    Ok(text) => docs.push((format!("{number}.part.splash"), Arc::from(text))),
                    Err(e) => log!("electronics: could not read cached part {number}: {e}"),
                }
            }
            Arc::new(fab_elec_lang::from_part_docs("imported", &docs))
        }) {
            Ok(task) => self.import_scan = Some(task),
            Err(e) => {
                self.imports_dirty = true;
                log!("electronics: could not start local parts scan: {e}");
            }
        }
    }

    /// Make newly available library models visible to the open design.
    pub fn library_models(&mut self, models: Vec<(String, String)>) {
        self.imports_dirty = true;
        if !models.is_empty() {
            self.driver.push(Cmd::LibraryModels(models));
            self.driver.kick();
        }
    }

    /// Stop using the library models under `prefix` (`parts/lcsc/`): their source was turned off,
    /// and the parts naming them keep their own bodies again. One re-evaluation when any was used.
    pub fn drop_library_models(&mut self, prefix: &str) {
        self.driver.push(Cmd::LibraryDrop(prefix.to_string()));
        self.driver.kick();
    }
}

/// For a test's wait on a playing run: panics at once when the run can no longer get there, because
/// it ended with an error or stands (its take ended, or it paused) at the time it says. A wait that
/// calls it each turn it is not done never spins on a run that stopped, which would hold the tests'
/// shared Cx lock and stall every test that takes it. O(1).
#[cfg(test)]
impl ElecHost {
    pub(crate) fn assert_plays_on(&self, what: &str) {
        let Some(sim) = self.sim.as_ref() else { return };
        if let Some(error) = sim.error() {
            panic!("{what}: the run ended: {error}");
        }
        if let Some(values) = sim.values().filter(|values| !values.running && values.t > 0.0) {
            panic!("{what}: the run stands at {} s (its take ended, or it paused) while the wait needs it playing", values.t);
        }
    }
}

#[cfg(test)]
#[path = "elec_host_tests.rs"]
mod tests;
