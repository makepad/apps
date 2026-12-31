//! Slicing in Fab: the Print editor's job from the user's installed slicer
//! profiles (or Fab's own defaults), sliced on a background thread with its
//! stages reported, its errors said, and the moves turned into the viewport's
//! print preview on that same thread.
//!
//! - The profile catalogue (names, kinds, compatibility) is read once at
//!   startup on its own thread.
//! - A Slice resolves the presets, applies the panel's values, places the
//!   prime tower clear of the parts, runs the slicer and builds the preview:
//!   one instance publication of every move (arcs as chords), the layer
//!   index, the legend, the summary and the timeline that places the
//!   nozzles at any time.
//! - Export writes the last slice's printer package to `~/Documents/Fab`. The package is made
//!   only then, or when the slice is sent to the printer: on a pool worker, its progress on the
//!   job board ([`Printing::package`]); a settle makes the G-code and its safety check only.
//!
//! Main-loop cost: a Slice hands the job to the slicing engine
//! (`live_slice`, newest request wins, a superseded slice stops at its next
//! layer); geometry, analysis and instance construction run on its pool
//! jobs.

use fab::print::*;
use fab_model::eval::Evaluated;
use fab_plate::machine::{nozzle_name, Clearance, Machine, Nozzle, Rect};
use fab_plate::Plate;
use fab::print::colours::{self, Mapping, TrayView};
use fab::print::jobs::{self, same_printer, CommittedJob, JobMeta, JobState, SavedState};
use fab_model::eval::Mapped;
use fab_printer_link::model::TrayId;
use makepad_fab_gcode::process::Timeline as TimeModel;
use makepad_fab_gcode::record::{flags, MoveKind, MoveRecord, Role};
use makepad_fab_settings::machine::PLATES;
use makepad_fab_settings::virtual_printer::{self, Kind as VirtualKind, Saved, Source as VirtualSource, VirtualPrinter};
use makepad_fab_settings::config::{parse_num, Config};
use makepad_fab_settings::profiles::{installed_selection, JobSetup, Preset, ProfileStore, Selection};
use makepad_widgets::makepad_platform::retained_instances::{InstanceSegment, RetainedInstances};
use makepad_widgets::*;
use std::sync::atomic::{AtomicU64, Ordering};
use makepad_fab_slice::piece;
use std::sync::Arc;
use std::path::{Path, PathBuf};
use fab_calibrate::apply::SlicerCalibration;
use fab_calibrate::results::EffectiveResults;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Machine,
    Process,
    Filament,
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    kind: Kind,
    /// The user's own preset (under the profile folder's `user/`).
    user: bool,
    /// Printer names it is made for (empty: any; user presets: as their parent).
    compat: Vec<String>,
    material: Option<String>,
    /// A filament preset's material id (what a printer tray reports it holds).
    filament_id: Option<String>,
    /// Plates this filament preset gives a positive bed temperature.
    plates: Vec<String>,
}

struct TwinProfile {
    printer: VirtualPrinter,
    machine: Arc<BoundMachine>,
    binding: Arc<MachineBinding>,
}

/// The installed profiles: where they are and what they offer.
pub struct Catalog {
    store: Arc<ProfileStore>,
    entries: Vec<Entry>,
    /// Filament layouts resolved on the catalogue worker for the twin picker and restoration.
    twins: HashMap<String, TwinProfile>,
    /// The installed selection when compatible, else the first preset in picker order, by reported model.
    automatic: HashMap<String, Arc<MachineBinding>>,
    resin: std::collections::HashSet<String>,
    selection: Option<Selection>,
    /// Slicer profiles are installed: the presets aren't only the ones Fab carries itself.
    installed: bool,
    /// Ignore a catalogue still in flight for a layout the person has since changed.
    layout_revision: u64,
}

impl std::fmt::Debug for Catalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Catalog").field("entries", &self.entries.len()).finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintOutcome { Unchanged, Target, RestoredTarget, JobRows, JobPreview, Calibration { setup_changed: bool, slice_changed: bool } }

impl PrintOutcome {
    fn completion(state: &mut PrintState, printer: &PrinterChoice) -> Self {
        // The completing printer's history changed: recheck its stored report (it projects only when shown).
        fab::print::follow::recheck_report(state, printer, Cx::time_now());
        if printer == &state.links.picked {
            Self::Target
        } else {
            Self::JobRows
        }
    }
}

/// What the slicing threads post.
#[cfg_attr(test, derive(Clone))]
#[derive(Debug)]
pub enum PrintEvent {
    CalibrationResolved { seq: u64, effective: Arc<EffectiveCalibration> },
    CalibrationWritten { outcome: CalWriteOutcome },
    Checked { id: u64, report: Arc<fab_printability::Report>, error: Option<String> },
    /// Configurations and original layouts for the printer and reset menus.
    PrinterConfigs { names: Vec<String>, presets: Vec<VirtualPrinter>, loadouts: LoadoutFiles },
    /// Saved layouts arrive with the catalogue needed to construct their twins.
    VirtualPrinters { saved: Saved, catalog: Option<Arc<Catalog>>, kept_as: Option<String> },
    PrinterModesUnreadable(String),
    ReleaseTestPackages,
    #[cfg(test)]
    JobFilesRemoved(String),
    Catalog(Option<Arc<Catalog>>),
    /// A first or changed model report can identify the target after the person picked it.
    TargetModelChanged,
    Progress { gen: u64, progress: f32, stage: String },
    /// How far the engine's input `revision` is, 0..1 over all its stages, and its stage's words
    /// (see [`makepad_fab_slice::live::LiveEvent::Running`]).
    Running { revision: u64, progress: f32, stage: String },
    /// Slice `gen`'s live layer tiles as they arrive.
    Streamed { gen: u64, preview: Arc<PrintPreview> },
    /// The trees of the plate's supports as the live slice has them now.
    Trees(Arc<[fab::print::PlateTree]>),
    Sliced { gen: u64, result: Result<Arc<Sliced>, String>, seconds: f64 },
    /// The printability of slice `gen` so far (it streams after the slice: `done` of `total`
    /// layers checked).
    Issues { gen: u64, report: Arc<fab_printability::Report>, done: u32, total: u32 },
    /// Profiles imported into Fab's profile folder: the report's summary, the
    /// imported (printer, process, filaments) to select, and the catalogue
    /// read again.
    ProfilesImported { summary: String, select: Option<(String, String, Vec<String>)>, catalog: Option<Arc<Catalog>> },
    /// Live revision `revision` whole with the planner's times (no G-code): its preview plays,
    /// and its filament changes (`changes`) weigh other heads for its colours.
    Estimated { revision: u64, preview: Arc<PrintPreview>, changes: Option<Arc<makepad_fab_gcode::heads::Changes>> },
    /// Live revision `revision`'s playing preview as far as it has grown, ahead of the whole one
    /// (`Estimated`): `taken` tells its builder the view has it, so the next may come.
    Growing { revision: u64, preview: Arc<PrintPreview>, taken: Arc<std::sync::atomic::AtomicBool> },
    /// Live revision `revision`'s kept print time, ahead of its playing preview (a step back or
    /// forth: the planner runs again for the preview's times).
    Totals { revision: u64, totals: fab::print::EstimateTotals },
    /// The heads live revision `revision`'s tools (`tools`, the mapping they were weighed on)
    /// print on fastest ([`take_heads`]).
    HeadsChosen { revision: u64, tools: Vec<colours::Position>, choice: makepad_fab_gcode::heads::Choice },
    /// Printer package `id` ([`Printing::package`]) is made, or why not.
    Packaged { id: u64, result: Packaged },
    /// The saved jobs, read when Fab starts.
    JobsRead(Vec<(JobMeta, SavedState)>),
    /// A job's preview, made from its package.
    JobPreview { id: String, result: Result<Arc<PrintPreview>, String> },
    /// A queued job's package, read back and checked against the installed profile for its start.
    JobChecked { id: String, attempt: u64, ticket: PrintTicket, options: fab_printer_link::PrintOptions, result: Result<fab_printer_link::safety::ValidatedJob, String> },
}

/// How a printer package made for a send or an export ended.
#[derive(Clone, Debug)]
pub enum Packaged {
    /// For the printer: the package as the print safety check passed it.
    Checked(fab_printer_link::safety::ValidatedJob),
    /// Exported to this file.
    Written(std::path::PathBuf),
    /// The person cancelled it, or the slice it was for is no longer the shown one.
    Stopped,
    Failed(String),
}

/// A printer package's job: what Print commits.
#[derive(Clone, Debug, PartialEq)]
struct ToPrinter {
    /// The link the person confirmed before the package worker started.
    ticket: PrintTicket,
    /// The options confirmed when Start print was pressed.
    options: fab_printer_link::PrintOptions,
    meta: Arc<JobMeta>,
    /// The plate's scripts as they were.
    scripts: Arc<std::collections::BTreeMap<String, String>>,
    /// The printer was busy: it waits in the queue for a person's press.
    queue: bool,
}

/// Where a printer package goes once made.
#[derive(Clone, Debug, PartialEq)]
enum PackageFor {
    Printer(ToPrinter),
    File(std::path::PathBuf),
}

/// A printer package being made on a pool worker.
struct Packaging {
    id: u64,
    sliced: Arc<Sliced>,
    to: PackageFor,
    /// Raised when the person cancels it.
    stop: Arc<std::sync::atomic::AtomicBool>,
}

/// The refusal while the shown slice is not the current, settled one.
const SLICE_NOT_READY: &str = "Slice the plate first: the shown slice is out of date.";

/// The printer's report in the log as it changes: connection, job, command answer, stage and
/// error (never the access code or the serial: none of these carry them). A lost or refused
/// connection and what the printer reports wrong are always said, the rest is diagnostic.
fn log_printer_change(old: Option<&fab_printer_link::Snapshot>, new: &fab_printer_link::Snapshot) {
    if old.is_none_or(|o| o.status != new.status) {
        use fab_printer_link::ConnectionStatus as Link;
        match new.status {
            Link::Connecting | Link::Connected => fab::diag!("fab printer: {}", new.status.label()),
            Link::WrongAccessCode | Link::WrongApiKey | Link::PinMismatch | Link::Offline(_) => log!("fab printer: {}", new.status.label()),
        }
    }
    let stage = |s: &fab_printer_link::Snapshot| s.job.as_ref().map(|j| j.stage.label());
    if let Some(stage) = stage(new).filter(|l| old.is_none_or(|o| stage(o).as_ref() != Some(l))) {
        log!("fab printer: job: {stage}");
    }
    if let Some((command, answer)) = new.command.as_ref().filter(|c| old.is_none_or(|o| o.command.as_ref() != Some(*c))) {
        log!("fab printer: {command}: {answer:?}");
    }
    let state = |s: &fab_printer_link::Snapshot| (s.state.gcode_state.clone(), s.state.stage_name(), s.state.print_error);
    let now = state(new);
    if (now.2.is_some_and(|e| e != 0) || fab::diag::on()) && old.is_none_or(|o| state(o) != now) {
        log!("fab printer: state {} stage {} error {:08X}", now.0.as_deref().unwrap_or("-"), now.1.as_deref().unwrap_or("-"), now.2.unwrap_or(0));
    }
    let errors = |s: &fab_printer_link::Snapshot| (s.state.hms.clone(), s.state.errors.clone());
    let wrong = errors(new);
    if (!wrong.0.is_empty() || !wrong.1.is_empty() || fab::diag::on()) && old.is_none_or(|o| errors(o) != wrong) {
        let codes: Vec<String> = wrong.0.iter().map(|h| h.code()).collect();
        log!("fab printer: errors: hms [{}] others {:?}", codes.join(", "), wrong.1);
    }
    if !fab::diag::on() {
        return;
    }
    // What Monitor's stats show, every tenth of a print, to hold against the printer's screen.
    let tenth = |s: &fab_printer_link::Snapshot| s.state.progress.map(|p| (p / 10.0) as u32);
    if old.is_none_or(|o| o.state.details.is_empty() || tenth(o) != tenth(new)) && !new.state.details.is_empty() {
        log!("fab printer: stats: {}", fab::print::job_stats::printer_lines(new, None).replace('\n', " | "));
    }
    // The fields Fab has no name for: their names only, when they first come.
    let fields = |s: &fab_printer_link::Snapshot| s.state.details.len();
    if fields(new) >= old.map_or(0, fields) + 20 {
        let names: std::collections::BTreeSet<String> = new.state.details.iter().map(|(path, _)| path.split('.').map(|p| if p.bytes().all(|b| b.is_ascii_digit()) { "*" } else { p }).collect::<Vec<_>>().join(".")).collect();
        log!("fab printer: other fields: {}", names.into_iter().collect::<Vec<_>>().join(" "));
    }
}

/// A slice's G-code that passed the print safety check, and the installed profile it passed:
/// its package is checked against the same profile when it is sent (only that check makes a
/// job the printer takes).
#[derive(Clone, Debug)]
pub struct Checked {
    pub facts: fab_printer_link::safety::JobFacts,
    profile: fab_printer_link::safety::MachineProfile,
}

pub struct Sliced {
    /// The settled slice: its G-code and records, what its printer package is made from when
    /// it is sent or exported.
    pub settled: Arc<makepad_fab_slice::live::Settled>,
    pub name: String,
    /// The resolved machine preset's model when this slice was made.
    pub printer_model: String,
    pub preview: Arc<PrintPreview>,
    /// The toolhead it was sliced for, and whether it has two nozzles.
    head: Toolhead,
    dual: bool,
    /// The tray each job tool feeds from.
    pub trays: Vec<Option<TrayId>>,
    /// Colours supplied to the print settings, in settled tool order.
    print_colours: Vec<[f32; 4]>,
    /// The filaments the plate prints with (0-based).
    pub used: Vec<usize>,
    /// The print safety check of the G-code against the installed machine profile.
    pub checked: Result<Checked, String>,
}

impl std::fmt::Debug for Sliced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sliced").field("gcode_bytes", &self.settled.gcode.len()).finish()
    }
}

const DEFAULT_MACHINE: &str = "Fab dual nozzle 0.4";
const DEFAULT_PROCESS: &str = "Fab 0.20 mm standard";
const DEFAULT_FILAMENT: &str = "Fab PLA";
/// Fab's own flexible filament, for a colour that asks for TPU with no installed profiles: generic
/// soft-TPU values (slow, hot, short retraction), not any vendor's profile. An installed TPU
/// profile replaces it wherever one exists.
const DEFAULT_FLEX_FILAMENT: &str = "Fab TPU";

/// Fab's own filament for a material type (no installed profiles).
fn default_filament(material: Option<&str>) -> &'static str {
    if material.is_some_and(fab_plate::flexible) { DEFAULT_FLEX_FILAMENT } else { DEFAULT_FILAMENT }
}

use makepad_widgets::jobs::{JobHandle, JobId, JobSpec};
use std::collections::HashMap;

const STALE_TICKET: &str = "The printer confirmation changed. Reopen Print before starting.";
const STALE_PREVIEW: &str = "The slice changed since this Start button was shown. Review the new slice before starting.";
const STALE_DISPATCH: &str = "The printer changed since you confirmed: nothing was sent.";
const WRONG_DESTINATION: &str = "Link the printer and mode this job was prepared for before starting it.";
const SIMULATED_PRINTER: &str = "Simulated printer";

struct Linked {
    id: PrinterChoice,
    link: fab_printer_link::PrinterLink,
    virtual_mode: bool,
    epoch: u64,
    watched: Option<(String, usize)>,
}

impl Linked {
    fn refresh_binding(&self, state: &mut PrintState, catalog: Option<&Catalog>, saved: Option<&Saved>) {
        let binding = match catalog {
            Some(cat) => {
                let fixed = self.virtual_mode.then(|| Printing::virtual_record(saved?, &self.id)).flatten();
                let explicit = saved.filter(|_| !self.virtual_mode).and_then(|s| s.bindings.get(&self.id.id()?));
                let model = state.printer_of(&self.id).map_or("", |s| s.model.as_str());
                cat.binding(model, fixed, explicit)
            }
            None => Arc::new(MachineBinding::NoCatalogue),
        };
        state.printers.set_binding(&self.id, binding);
    }

    fn bind_heads(&mut self, state: &PrintState, model: &str) {
        let heads = state.printers.binding(&self.id).and_then(|b| b.machine()).map_or(0, |p| p.geometry.nozzles.len());
        self.watch_heads(model, heads);
    }

    fn keep_background_loadout(&self, state: &PrintState, report: &fab_printer_link::Snapshot, files: &mut LoadoutFiles, worker: Option<&ProfilesWorker>) {
        if report.virtual_printer { return; }
        let Some(profile) = state.printers.binding(&self.id).and_then(|b| b.machine()) else { return };
        // The optional local preset name is only for the picker. Retained trays use the reported material.
        let mut layout = colours::layout(Some((&report.name, &report.state)), None, &profile.layout, &|_| None);
        if layout.live && !colours::drop_missing_heads(&mut layout) {
            remember_loadout(files, worker, &self.id, &loadout_text(&layout, &report.model));
        }
    }

    fn watch_heads(&mut self, model: &str, heads: usize) {
        if self.watched.as_ref().is_some_and(|(previous, count)| previous == model && *count == heads) { return; }
        self.link.set_heads(model, heads);
        self.watched = Some((model.to_owned(), heads));
    }
}

#[derive(Default)]
pub struct Polled {
    pub target: bool,
    pub shown: bool,
    pub others: bool,
}

const LOADING_CALIBRATION: &str = "Loading calibration";
const UPDATING_CALIBRATION_PLATE: &str = "Updating the plate for calibration";

#[derive(Clone, Debug, PartialEq)]
pub enum RebuildFailureKind {
    Joint { parts: Vec<String>, kind: Option<&'static str>, id: String, reason: String },
    Solid { parts: Vec<String>, id: String, op: String, reason: String },
    Program { file: Option<String>, line: u32, col: u32, reason: String },
}

#[derive(Clone, Debug, PartialEq)]
struct ProfileRebuildFailure {
    measured: makepad_csg_mech::Measured,
    layer: f64,
    source: fab_model::eval::Failure,
    kind: RebuildFailureKind,
    message: String,
    redacted_message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PlateGate {
    Wait(&'static str),
    MachineInvalid(MachineError),
    CalibrationFailed(String),
}

struct PendingSend {
    ticket: PrintTicket,
    preview: u64,
}

pub struct Printing {
    pub dirs: Arc<crate::dirs::FabDirs>,
    profile_rebuild_error: Option<ProfileRebuildFailure>,
    pending_send: Option<PendingSend>,
    print_setup_seq: u64,
    setup_deferred: bool,
    /// With the test prints chosen, the ticked ones: what slices in place of the whole plate.
    tests: Option<Arc<[piece::TestPrint]>>,
    /// The slice the person switched away from, whole plate or test prints: it shows again without
    /// slicing when they switch back. It goes when the plate changes, or at the next switch.
    kept: Option<KeptSlice>,
    fleet: Vec<Linked>,
    /// Twin workers to restore if their required preset returns.
    pending_twins: Vec<PrinterChoice>,
    #[cfg(test)]
    real_constructor: Option<Box<dyn Fn(&str) -> fab_printer_link::PrinterLink>>,
    installed_epoch: u64,
    polled_epoch: u64,
    published: usize,
    simulator: Option<std::path::PathBuf>,
    /// The profiles worker serializes saves, imports and catalogue rebuilds.
    profiles_worker: Option<ProfilesWorker>,
    job_writer: Option<JobWriter>,
    /// The saved choices and the original layouts for resetting a printer.
    virtuals: Option<Arc<Saved>>,
    factory: Vec<VirtualPrinter>,
    layout_revision: u64,
    catalog: Option<Arc<Catalog>>,
    calibration_key: CalibrationKey,
    // Compare a report against the last inputs without rebuilding the unique-filament list
    // or following the same twin provenance again.
    calibration_target: Option<(PrinterChoice, Option<Arc<Saved>>)>,
    calibration_slots: Vec<String>,
    calibration_seq: u64,
    calibration_resolved: u64,
    calibration: Arc<EffectiveCalibration>,
    machine: Result<Arc<Machine>, MachineError>,
    /// The colour mapping used to resolve the Print editor's current materials.
    pub(super) mapping: Option<Arc<Mapped>>,
    gen: u64,
    /// Only a requested settle can answer; an edit withdraws it without a new generation.
    slice_gen: Option<u64>,
    /// The settled slice generation whose preview owns incoming `PrintEvent::Issues`.
    issues_gen: Option<u64>,
    /// The live input kept verbatim until Print, Export or Slice asks for a settle.
    live: Option<LiveJob>,
    live_key: Option<(u64, u64)>,
    /// The whole plate's identity its figures in [`PrintState::whole_figures`] are of.
    figures_of: Option<(u64, u64)>,
    last: Option<Arc<Sliced>>,
    /// Export the requested slice when it arrives.
    export_waits: bool,
    /// The active file packaging attempt whose result still applies to the plate.
    export_attempt: Option<u64>,
    /// A slice that Slice, Export or Print was waiting for went with its plate or settings (and
    /// whether an Export waited on it): [`Self::resume_asked`] asks for it again on what stands now.
    reask: Option<bool>,
    started: Option<std::time::Instant>,
    /// The project's global settings as last evaluated.
    pub project_settings: Vec<(String, String)>,
    /// The settled slice (Print, Export, Slice) in flight on the jobs board, beside the Job
    /// panel's status row; a newer revision keeps the same job.
    slice_job: Option<JobHandle>,
    /// The live slice on the jobs board while no chip over the view shows it (the Monitor
    /// workspace with the Slice view closed), so a slice never runs silently. In the Slice view
    /// the chip shows it and there is no job; a slice quicker than the strip's delay never shows.
    live_job: Option<JobHandle>,
    /// How far the live slice is as the engine tells it: its input revision, the share of all its
    /// stages done (its supports a stage of it) and the stage's words.
    running: Option<(u64, f32, String)>,
    /// What the job strip's Retry runs again, by job.
    retries: HashMap<JobId, Retry>,
    /// The trays as the printer last reported them, or as set by hand since: the mapping's
    /// trays while it is not reporting. Read from `loadout_text` with the picked printer's
    /// toolheads.
    loadout: Option<colours::Layout>,
    /// Contents by loadout file, including edits the worker has yet to save.
    loadouts: LoadoutFiles,
    /// The target's retained text. It is read again when a printer profile with
    /// other toolheads is picked, so a loadout kept by a printer with other toolheads is not offered.
    loadout_text: Option<String>,
    /// The bed plate was picked (by hand, or the installed selection names it): no default
    /// replaces it.
    plate_picked: bool,
    /// The plate the selected printer's model records as its default ("" when none).
    printer_plate: String,
    /// The selected printer profile's model ("" for Fab's defaults).
    machine_model: String,
    /// Packages in flight and the last attempt issued for packaging or a queued recheck.
    packaging: Vec<Packaging>,
    last_attempt: u64,
    /// Completions held by the simulator UI test until its mode-switch press has been handled.
    test_packages: Option<Vec<(u64, Packaged)>>,
    /// The plate's scripts by file, as the app has them: what Print commits with a job.
    pub plate_scripts: Arc<std::collections::BTreeMap<String, String>>,
    /// The queued job whose start is being checked.
    starting: Vec<(String, u64)>,
    /// Per job tool the heads it may print on, and per head the tools it has room for
    /// ([`colours::head_choices`]), from the last mapping.
    head_choices: (Vec<Vec<usize>>, Vec<usize>),
    /// The plate the reach below is of (held weakly: its address is never another plate's) and
    /// the nozzles that reach each colour's parts ([`colours::reaching`]), so a printer report
    /// maps again without measuring the parts again.
    reach: Option<(std::sync::Weak<Evaluated>, Arc<Vec<(String, Vec<usize>)>>)>,
}

/// A slice as it stood when the person switched away from it.
struct KeptSlice {
    /// The plate it comes from: its slice goes with it.
    plate: u64,
    /// Its input's identity, settings with it: only an input of this very identity shows it again.
    key: (u64, u64),
    shown: fab::print::ShownSlice,
    toolpaths: crate::live_slice::Sliced,
    last: Option<Arc<Sliced>>,
}

/// Hand a control to the selected worker only while its rendered destination still matches.
pub(super) fn send_filament_control(
    state: &PrintState, dest: &ControlDestination, control: PrinterControl, send: impl FnOnce(fab_printer_link::Command),
) {
    use fab_printer_link::Command;
    if !matches!(dest, ControlDestination::Filament { .. }) || !dest.matches(state) {
        log!("fab: ignored a printer control whose destination changed");
        return;
    }
    send(match control {
        PrinterControl::Pause => Command::Pause,
        PrinterControl::Resume => Command::Resume,
        PrinterControl::Stop => Command::Stop,
        PrinterControl::ClearError => Command::ClearError,
        PrinterControl::CheckStorage => Command::CheckStorage,
    });
}

impl Default for Printing {
    fn default() -> Self {
        Self {
            dirs: Arc::default(),
            fleet: Vec::new(),
            pending_twins: Vec::new(),
            #[cfg(test)]
            real_constructor: None,
            installed_epoch: 0,
            polled_epoch: 0,
            published: 0,
            simulator: None,
            profiles_worker: None,
            profile_rebuild_error: None,
            pending_send: None,
            print_setup_seq: 0,
            setup_deferred: false,
            job_writer: None,
            virtuals: None,
            factory: Vec::new(),
            layout_revision: 0,
            catalog: None,
            calibration_key: CalibrationKey::default(),
            calibration_target: None,
            calibration_slots: Vec::new(),
            calibration_seq: 0,
            calibration_resolved: 0,
            calibration: Arc::default(),
            machine: CheckSetup::fab_defaults().machine_typed().map(Arc::new),
            mapping: None,
            gen: 0,
            slice_gen: None,
            issues_gen: None,
            live: None,
            tests: None,
            kept: None,
            live_key: None,
            figures_of: None,
            last: None,
            export_waits: false,
            export_attempt: None,
            reask: None,
            started: None,
            project_settings: Vec::new(),
            slice_job: None,
            live_job: None,
            running: None,
            retries: HashMap::new(),
            loadouts: LoadoutFiles::new(),
            loadout: None,
            loadout_text: None,
            plate_picked: false,
            printer_plate: String::new(),
            machine_model: String::new(),
            packaging: Vec::new(),
            last_attempt: 0,
            test_packages: None,
            plate_scripts: Arc::default(),
            starting: Vec::new(),
            head_choices: (Vec::new(), Vec::new()),
            reach: None,
        }
    }
}

/// The least time a choice of heads must save before the colours move (s): a smaller gain is not
/// worth slicing the plate again for.
pub const HEADS_SAVE: f64 = 60.0;

/// The heads a plate's tools may print on, weighed over its filament changes (off the UI): the
/// tools' choices padded to the job's filaments (one past the mapping stays where it is).
pub(crate) fn choose_heads(changes: &makepad_fab_gcode::heads::Changes, choices: &[Vec<usize>], room: &[usize]) -> makepad_fab_gcode::heads::Choice {
    let heads = changes.model.nozzles();
    let filaments = changes.sets.iter().flatten().copied().max().map_or(0, |f| f + 1).max(choices.len());
    let mut all: Vec<Vec<usize>> = (0..filaments).map(|f| choices.get(f).cloned().unwrap_or_default()).collect();
    for c in &mut all {
        c.retain(|&h| h < heads);
    }
    makepad_fab_gcode::heads::cheapest_heads(&changes.sets, &changes.model, &all, room)
}

/// Put the automatically picked colours of `tools` (the mapping the choice was weighed on) on
/// the heads `choice` gives, when that saves at least [`HEADS_SAVE`]: those it moves, and those
/// it keeps (held there, or the moves would push them elsewhere). True when a colour moved.
pub(crate) fn take_heads(state: &mut PrintState, tools: &[colours::Position], choice: &makepad_fab_gcode::heads::Choice) -> bool {
    let (seconds, grams) = choice.saves();
    if state.colors.tools != tools || seconds < HEADS_SAVE || tools.iter().zip(&choice.heads).all(|(t, &h)| t.head == h) {
        return false;
    }
    for (tool, &head) in tools.iter().zip(&choice.heads) {
        for r in state.colors.rows.iter().filter(|r| r.used && r.how == colours::How::Auto && r.pos == Some(*tool)) {
            // a colour moved before and kept now stays moved
            let stays = tool.head == head && state.head_moves.iter().find(|m| m.name == r.name).is_none_or(|m| m.stays);
            state.head_moves.retain(|m| m.name != r.name);
            state.head_moves.push(colours::Moved { name: r.name.clone(), head, stays, seconds, grams });
        }
    }
    true
}

impl Catalog {
    /// Select among the machines already resolved by the catalogue worker.
    fn binding(&self, model: &str, fixed: Option<&VirtualPrinter>, explicit: Option<&String>) -> Arc<MachineBinding> {
        if let Some(printer) = fixed {
            let name = printer.machine_preset_name();
            if let Some(profile) = self.twins.get(&name) { return profile.binding.clone(); }
            if self.resin.contains(&name) { return Arc::new(MachineBinding::Resin); }
            return Arc::new(MachineBinding::MissingPreset(name));
        }
        let model = model.trim().to_ascii_lowercase();
        let Some(automatic) = self.automatic.get(&model) else {
            if !model.is_empty() {
                if let Some(pick) = explicit.filter(|n| !self.twins.contains_key(*n) && !self.resin.contains(*n)) {
                    return Arc::new(MachineBinding::MissingPreset(pick.clone()));
                }
                if self.resin.contains(&model) { return Arc::new(MachineBinding::Resin); }
            }
            return Arc::new(MachineBinding::UnknownModel);
        };
        let (Some(pick), MachineBinding::Available { machine: first, choices, .. }) = (explicit, automatic.as_ref()) else { return automatic.clone() };
        let machine = self.twins.get(pick).filter(|p| profile_heads(&model, &p.machine.model, &p.machine.geometry).is_some()).map_or(first, |p| &p.machine);
        Arc::new(MachineBinding::Available { machine: machine.clone(), automatic: first.clone(), choices: choices.clone(), explicit: Some(pick.clone()) })
    }
}

#[derive(Clone, Debug)]
struct CalResolveRequest {
    seq: u64,
    key: CalibrationKey,
}

#[derive(Clone, Debug)]
pub enum CalWrite {
    Save {
        owner: Option<CalibrationOwner>,
        preset: String,
        filament: String,
        coupon: Arc<fab_calibrate::Coupon>,
        answer: fab_calibrate::Answer,
        today: String,
    },
    Clear {
        owner: Option<CalibrationOwner>,
        preset: String,
        filament: String,
        step: fab_calibrate::Step,
    },
}

#[cfg_attr(test, derive(Clone))]
#[derive(Debug)]
pub enum CalWriteOutcome {
    Saved {
        owner: Option<CalibrationOwner>,
        preset: String,
        filament: String,
        step: fab_calibrate::Step,
        values: Vec<(&'static str, f64)>,
    },
    Cleared {
        owner: Option<CalibrationOwner>,
        preset: String,
        step: fab_calibrate::Step,
        has_preset_fallback: bool,
    },
    Failed(String),
}

/// Apply all writes in arrival order before publishing the most recent requested snapshot.
fn run_calibration_work(dir: &Path, writes: Vec<CalWrite>, resolve: Option<CalResolveRequest>, mut post: impl FnMut(PrintEvent)) {
    use fab_calibrate::Results;
    for write in writes {
        let (owner, preset, filament) = write.destination();
        let mut r = match owner {
            Some(owner) => Results::load_owner_in(dir, &owner.id, filament),
            None => Results::load_in(dir, preset, filament),
        };
        let save = |r: &Results| if owner.is_some() { r.save_owner_in(dir) } else { r.save_in(dir) };
        let result = match &write {
            CalWrite::Save { coupon, answer, today, .. } => r.record(coupon, answer, today).and_then(|values| {
                save(&r)?;
                Ok(CalWriteOutcome::Saved { owner: owner.clone(), preset: preset.into(), filament: filament.into(), step: coupon.step, values })
            }),
            CalWrite::Clear { step, .. } => {
                r.clear_step(*step);
                save(&r).map(|_| {
                    let has_preset_fallback = owner.is_some() && {
                        let fallback = Results::load_in(dir, preset, filament);
                        fab_calibrate::results::step_names(*step).iter().any(|name| fallback.get(name).is_some())
                    };
                    CalWriteOutcome::Cleared { owner: owner.clone(), preset: preset.into(), step: *step, has_preset_fallback }
                })
            }
        };
        post(PrintEvent::CalibrationWritten { outcome: result.unwrap_or_else(CalWriteOutcome::Failed) });
    }
    if let Some(request) = resolve {
        let effective = Arc::new(EffectiveCalibration::resolve_in(dir, &request.key));
        post(PrintEvent::CalibrationResolved { seq: request.seq, effective });
    }
}

impl CalWrite {
    fn destination(&self) -> (&Option<CalibrationOwner>, &str, &str) {
        match self {
            Self::Save { owner, preset, filament, .. } | Self::Clear { owner, preset, filament, .. } => (owner, preset, filament),
        }
    }
}

fn write_affects_key(write: &CalWrite, key: &CalibrationKey) -> bool {
    let (owner, preset, filament) = write.destination();
    key.filaments.iter().any(|f| f == filament) && match owner {
        Some(owner) => key.owner.as_ref() == Some(owner),
        None => key.preset == preset,
    }
}

/// Settings snapshots replace earlier pending writes. Imports each need an answer.
#[derive(Default)]
struct ProfileWork {
    cal_writes: Vec<CalWrite>,
    cal_resolve: Option<CalResolveRequest>,
    saved: Option<Arc<Saved>>,
    rebuild: Option<u64>,
    loadouts: LoadoutFiles,
    imports: Vec<(std::path::PathBuf, bool)>,
}

/// A single wake-up covers every pending change. The worker takes the work before doing I/O.
struct ProfilesWorker {
    pending: Arc<std::sync::Mutex<ProfileWork>>,
    wake: std::sync::mpsc::SyncSender<()>,
}

impl ProfilesWorker {
    /// Publish a change without waiting for disk or a busy catalogue reader.
    fn update<T>(&self, edit: impl FnOnce(&mut ProfileWork) -> T) -> T {
        let replaced = edit(&mut self.pending.lock().unwrap_or_else(|e| e.into_inner()));
        match self.wake.try_send(()) {
            Ok(()) | Err(std::sync::mpsc::TrySendError::Full(())) => {}
            Err(std::sync::mpsc::TrySendError::Disconnected(())) => log!("fab: the profiles worker stopped"),
        }
        replaced
    }
}

/// One writer owns the state-file renames. Each job keeps its newest pending state.
struct JobWriter {
    pending: Arc<std::sync::Mutex<HashMap<String, SavedState>>>,
    wake: std::sync::mpsc::SyncSender<()>,
}

impl JobWriter {
    fn channel() -> (Self, std::sync::mpsc::Receiver<()>) {
        let (wake, wakes) = std::sync::mpsc::sync_channel(1);
        (Self { pending: Default::default(), wake }, wakes)
    }

    fn save(&self, saves: Vec<(String, SavedState)>) {
        if saves.is_empty() { return; }
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).extend(saves);
        if let Err(std::sync::mpsc::TrySendError::Disconnected(())) = self.wake.try_send(()) {
            log!("fab jobs: the job writer stopped");
        }
    }

    fn spawn(&self, dir: PathBuf, wakes: std::sync::mpsc::Receiver<()>, on_error: fn(&str, std::io::Error))
        -> std::io::Result<std::thread::JoinHandle<()>>
    {
        let pending = self.pending.clone();
        std::thread::Builder::new().name("fab-jobs".into()).spawn(move || {
            while wakes.recv().is_ok() {
                let batch = std::mem::take(&mut *pending.lock().unwrap_or_else(|e| e.into_inner()));
                for (id, saved) in batch {
                    if let Err(e) = jobs::save_state(&dir, &id, &saved) { on_error(&id, e); }
                }
            }
        })
    }
}

/// A test may supply its own home. A lane or a unit test without one keeps edits in memory.
fn virtual_path() -> Option<std::path::PathBuf> {
    let test_home = std::env::var_os("MAKEPAD_TEST_HOME").filter(|p| !p.is_empty());
    if test_home.is_none() && std::env::var_os("MAKEPAD_TEST_LANE").is_some() { return None; }
    if cfg!(test) {
        return test_home
            .map(|home| std::path::PathBuf::from(home).join("virtual_printers.test.txt"));
    }
    Some(virtual_printer::path())
}

/// Without a readable profile for a configured printer, give it a twin of the first
/// built-in layout. Its configuration is never opened to guess a model.
fn fresh_printer_modes(names: &[String]) -> Saved {
    let mut saved = Saved {
        picked: Some("printer:No printer".into()),
        disconnected: names.iter().cloned().collect(),
        ..Saved::default()
    };
    let template = saved.printers[0].clone();
    let preset = template.machine_preset_name();
    let model = template.model();
    for (index, config) in names.iter().enumerate() {
        saved.printers.push(VirtualPrinter {
            name: format!("twin-{}", index + 1), configured_for: Some(config.clone()),
            source: VirtualSource::Twin { preset: preset.clone(), model: model.clone(), source: PrinterChoice::Real(config.clone()).id() },
            ..template.clone()
        });
    }
    saved
}

fn load_printer_modes(path: Option<&std::path::Path>, names: &[String]) -> Result<(Saved, Option<String>), String> {
    let Some(path) = path else { return Ok((Saved::default(), None)); };
    if let Ok(saved) = virtual_printer::load_from(path) { return Ok((saved, None)); }

    let not_kept = |e: std::io::Error| {
        let kind = e.kind();
        log!("fab: could not keep unreadable printer settings aside ({kind})");
        format!("Fab could not read the saved printer modes. No printer was linked. The file could not be kept aside ({kind}).")
    };
    let fresh = fresh_printer_modes(names);
    let pending = virtual_printer::recovery_path(path);
    virtual_printer::save_to(&pending, &fresh).map_err(not_kept)?;
    let kept = virtual_printer::set_aside(path).map_err(|e| {
        // Another recovery may have just removed the original and need the staged file.
        if e.kind() != std::io::ErrorKind::NotFound { let _ = std::fs::remove_file(&pending); }
        not_kept(e)
    })?;
    let name = kept.file_name().unwrap().to_string_lossy().into_owned();
    if let Err(e) = std::fs::rename(&pending, path) {
        // A concurrent reader can already have installed the staged replacement.
        if e.kind() != std::io::ErrorKind::NotFound || !path.is_file() {
            let kind = e.kind();
            log!("fab: kept unreadable printer settings as {name}, could not install fresh settings ({kind})");
            return Err(format!("Fab kept its unreadable printer settings as {name}. Fresh settings could not be installed ({kind}). No printer was linked."));
        }
    }
    log!("fab: kept unreadable printer settings as {name}");
    Ok((fresh, Some(name)))
}

/// Read and publish modes on the profiles worker. Twins wait for the catalogue.
fn read_printer_profiles(
    path: Option<&std::path::Path>, names: &[String],
    load_catalog: impl FnOnce(&[VirtualPrinter]) -> Option<Arc<Catalog>>, mut post: impl FnMut(PrintEvent),
) -> Arc<Saved> {
    let (mut saved, mut kept_as, modes_known) = match load_printer_modes(path, names) {
        Ok((saved, kept_as)) => (saved, kept_as, true),
        Err(note) => {
            post(PrintEvent::PrinterModesUnreadable(note));
            (Saved::default(), None, false)
        }
    };
    let has_twins = saved.printers.iter().any(|p| p.source != VirtualSource::Generated);
    if modes_known && !has_twins {
        post(PrintEvent::VirtualPrinters { saved: saved.clone(), catalog: None, kept_as: kept_as.take() });
    }
    let catalog = load_catalog(&saved.printers);
    if has_twins && restore_twins(&mut saved, catalog.as_deref()) {
        log!("fab: skipped a virtual twin without a supported filament machine preset");
    }
    if modes_known && has_twins {
        post(PrintEvent::VirtualPrinters { saved: saved.clone(), catalog: catalog.clone(), kept_as });
    }
    post(PrintEvent::Catalog(catalog));
    Arc::new(saved)
}

/// Count ordinary trays on a nozzle separately from external spools.
fn virtual_controls(vp: &VirtualPrinter) -> VirtualControls {
    VirtualControls {
        kind: vp.kind, heads: vp.heads,
        trays: vp.slots.iter().filter(|s| s.head == 0 && s.path == virtual_printer::SlotPath::Shared).count(),
        tpu: vp.slots.iter().any(|s| s.path == virtual_printer::SlotPath::Dedicated),
    }
}

/// Machine head names in the order used by the profile and the link.
fn virtual_heads(vp: &VirtualPrinter) -> Vec<String> {
    (0..vp.heads).map(|i| nozzle_name(vp.heads, i)).collect()
}

/// Translate the validated slot labels into the tray ids a real link would report.
fn setup_of(vp: &VirtualPrinter, catalog: Option<&Catalog>) -> Option<fab_printer_link::VirtualSetup> {
    let nozzle_diameters = match &vp.source {
        VirtualSource::Generated => vec![0.4; vp.heads],
        VirtualSource::Twin { preset, .. } => catalog?.twins.get(preset)?.machine.diameters.clone(),
    };
    let heads = virtual_heads(vp);
    let trays = vp.slots.iter().map(|slot| {
        let pos = colours::Position::parse(&heads, &colours::head_word(&heads, slot.head), &slot.tray)
            .expect("saved layouts have valid head and tray labels");
        fab_printer_link::VirtualTray { head: pos.head, id: pos.tray, material: slot.material.clone(), colour: slot.colour }
    }).collect();
    Some(fab_printer_link::VirtualSetup { name: vp.configured_for.as_ref().unwrap_or(&vp.title).clone(), model: vp.model(), numbered_heads: vp.kind == VirtualKind::Toolchanger, nozzle_diameters, trays })
}

/// Restore the geometry of available twins. Keep missing profiles' records and stock for
/// their return, and disconnect a missing selection. True if any twin is unavailable.
fn restore_twins(saved: &mut Saved, catalog: Option<&Catalog>) -> bool {
    let mut missing = false;
    for p in &mut saved.printers {
        let VirtualSource::Twin { preset, source, .. } = &p.source else { continue };
        let Some(template) = catalog.and_then(|c| c.twins.get(preset)) else {
            missing = true;
            if saved.picked.as_deref().and_then(|id| id.strip_prefix("virtual:")) == Some(p.name.as_str()) {
                saved.picked = Some("printer:No printer".into());
            }
            continue;
        };
        let mut twin = template.printer.clone();
        twin.name.clone_from(&p.name);
        twin.title.clone_from(&p.title);
        if let VirtualSource::Twin { source: origin, .. } = &mut twin.source { origin.clone_from(source); }
        twin.configured_for.clone_from(&p.configured_for);
        seed_twin(&mut twin, &p.slots);
        *p = twin;
    }
    missing
}

fn available_virtual(p: &VirtualPrinter, catalog: Option<&Catalog>) -> bool {
    match &p.source {
        VirtualSource::Generated => true,
        VirtualSource::Twin { preset, .. } => catalog.is_some_and(|c| c.twins.contains_key(preset)),
    }
}

fn twin_name(saved: &Saved) -> String {
    let taken: std::collections::HashSet<_> = saved.printers.iter().map(|p| p.name.as_str()).collect();
    (1usize..).map(|n| format!("twin-{n}")).find(|name| !taken.contains(name.as_str())).unwrap()
}

fn seed_twin(twin: &mut VirtualPrinter, stock: &[virtual_printer::Slot]) {
    let stock: HashMap<_, _> = stock.iter().map(|s| ((s.head, s.tray.as_str()), s)).collect();
    for slot in &mut twin.slots {
        if let Some(s) = stock.get(&(slot.head, slot.tray.as_str())) {
            slot.material.clone_from(&s.material);
            slot.colour = s.colour;
        }
    }
}

fn seed_retained(twin: &mut VirtualPrinter, text: &str) {
    let (model, text) = loadout_model(text);
    let Some(layout) = colours::parse_loadout(text, &virtual_heads(twin)) else { return };
    let to = twin.model();
    if !makepad_fab_settings::family::of_model(&to).is_some_and(|f| f.same_model(model.unwrap_or(&layout.printer), &to)) { return; }
    seed_layout(twin, &layout);
}

fn seed_layout(twin: &mut VirtualPrinter, layout: &colours::Layout) {
    let stock: HashMap<_, _> = layout.trays.iter().filter(|t| t.state != colours::TrayState::Unknown)
        .map(|t| ((t.pos.head, t.pos.tray_text()), t)).collect();
    for slot in &mut twin.slots {
        if let Some(tray) = stock.get(&(slot.head, slot.tray.clone())) {
            slot.material.clone_from(&tray.material);
            slot.colour = tray.colour.map(srgb);
        }
    }
}

fn loadout_text(layout: &colours::Layout, model: &str) -> String {
    let text = colours::loadout_text(layout);
    if model.is_empty() || model.contains(['\r', '\n', '\t']) { text } else { format!("model\t{model}\n{text}") }
}

/// Older files only identify the loadout by its display name.
fn loadout_model(text: &str) -> (Option<&str>, &str) {
    text.strip_prefix("model\t").and_then(|s| s.split_once('\n')).map_or((None, text), |(m, rest)| (Some(m), rest))
}

/// Keys are relative to Fab's data directory. Only the no-printer choice uses the legacy file.
type LoadoutFiles = HashMap<PathBuf, String>;

fn loadout_file(id: &PrinterChoice) -> PathBuf {
    use std::fmt::Write;
    let (prefix, name) = match id {
        PrinterChoice::Real(name) => ("printer-", name),
        PrinterChoice::Virtual(name) => ("virtual-", name),
        PrinterChoice::None => return PathBuf::from("trays.txt"),
    };
    let mut file = String::from(prefix);
    for b in name.bytes() {
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' { file.push(b as char); }
        else { write!(file, "_{b:02x}").unwrap(); }
    }
    file.push_str(".txt");
    Path::new("trays").join(file)
}

fn read_loadouts(dir: &Path) -> LoadoutFiles {
    let legacy = loadout_file(&PrinterChoice::None);
    let mut files = LoadoutFiles::new();
    if let Ok(text) = std::fs::read_to_string(dir.join(&legacy)) { files.insert(legacy, text); }
    if let Ok(entries) = std::fs::read_dir(dir.join("trays")) {
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) { continue; }
            let file = Path::new("trays").join(entry.file_name());
            if file.extension().is_some_and(|ext| ext == "txt") {
                // An unreadable private file has no usable trays, but still rules out legacy adoption.
                let text = std::fs::read_to_string(entry.path()).unwrap_or_else(|e| {
                    log!("fab: could not read tray loadout {}: {e}", file.display());
                    String::new()
                });
                files.insert(file, text);
            }
        }
    }
    files
}

fn write_loadouts(dir: &Path, files: LoadoutFiles) {
    if files.is_empty() { return; }
    for (file, text) in files {
        if let Err(e) = fab_model::project::write_atomic(&dir.join(file), text.as_bytes()) {
            log!("fab: could not keep the tray loadout: {e}");
        }
    }
}

fn remember_loadout(files: &mut LoadoutFiles, worker: Option<&ProfilesWorker>, id: &PrinterChoice, text: &str) {
    let file = loadout_file(id);
    if files.get(&file).is_some_and(|was| was == text) { return; }
    files.insert(file.clone(), text.to_owned());
    if let Some(worker) = worker {
        let text = text.to_owned();
        worker.update(|w| w.loadouts.insert(file, text));
    }
}

/// What a failed print job's Retry runs again.
#[derive(Clone)]
pub enum Retry {
    Slice,
}

struct SliceJob {
    tray_colours: Vec<[f32; 4]>,
    gen: u64,
    check: Option<u64>,
    setup: CheckSetup,
    source: SliceSource,
    name: String,
}

struct LiveJob {
    job: crate::live_slice::PrintJob,
    input: crate::live_slice::SliceInput,
    revision: u64,
    /// When this input went to the engine.
    sent: std::time::Instant,
    /// This revision's live slice is whole (its print time can be estimated).
    whole: bool,
    /// The planner's preview of this revision is shown (its newer tiles only add issues).
    timed: bool,
    /// How long this revision took to be whole, once it was (seconds since `sent`).
    took: Option<f64>,
}

#[derive(Clone)]
enum SliceSource {
    /// The model's plate, with the distance fields of parts being dragged in place of theirs
    /// (none: the plate as committed).
    Model(Arc<Evaluated>, Arc<[crate::live_slice::FieldSwap]>, Option<(usize, crate::live_slice::PartTransform)>),
    /// The plate's ticked test prints, cut from it.
    Tests(Arc<Evaluated>, Arc<[piece::TestPrint]>, Arc<piece::TestPlan>),
}

impl SliceSource {
    /// The plate it comes from.
    fn plate(&self) -> &Arc<Evaluated> {
        match self {
            SliceSource::Model(ev, ..) | SliceSource::Tests(ev, ..) => ev,
        }
    }
}

impl SliceJob {
    /// Live edits and settles have the same identity and the same worker-side input builder.
    fn prepare(self) -> (crate::live_slice::PrintJob, crate::live_slice::SliceInput) {
        let ev = self.source.plate();
        let machine = ev.machine.clone();
        let palettes = tool_colours(ev, Some(&self.tray_colours));
        let setup = self.setup.clone();
        // The plate is copied on the slicer link's thread, not here (the UI's).
        let source = self.source.clone();
        let (plate_id, parts) = match &self.source {
            SliceSource::Model(ev, swaps, moved) => {
                let mut id = crate::live_slice::edited_plate_id(ev, swaps);
                if let Some((part, xf)) = moved {
                    for v in std::iter::once(*part as u64).chain(xf.iter().flatten().map(|v| v.to_bits())) {
                        id = (id ^ v).wrapping_mul(0x100_0000_01b3);
                    }
                }
                (id, ev.plate.parts.len())
            }
            SliceSource::Tests(ev, tests, plan) => (piece::test_plate_id(crate::live_slice::plate_id(ev), tests, plan), plan.parts()),
        };
        let settings_id = setup.id_for(&self.source.plate().plate);
        let built = std::sync::OnceLock::new();
        let make: makepad_fab_slice::live::MakeInput = Arc::new(move || built.get_or_init(|| match &source {
            SliceSource::Model(ev, swaps, moved) => {
                let fields = crate::live_slice::edited_fields(ev, swaps);
                let input = crate::live_slice::input_for(plate_id, &setup, Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames[..]), Some(&fields[..]));
                let mut input = crate::live_slice::with_overlaps_of(input, ev);
                if let Some((part, xf)) = moved {
                    input.place(*part, *xf);
                    let (resolve, plate, machine) = (setup.clone(), input.plate.clone(), input.machine.clone());
                    input.setup = Arc::new(move |kept| resolve.job_setup_of(&plate, &machine, kept));
                }
                input
            }
            SliceSource::Tests(ev, tests, plan) => {
                let whole = crate::live_slice::input_for(crate::live_slice::plate_id(ev), &setup, Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames[..]), Some(&ev.fields[..]));
                piece::planned_input(&whole, tests, plan)
            }
        }).clone());
        let fallback: Option<Arc<dyn Fn() -> Arc<fab_printability::Report> + Send + Sync>> = if self.check.is_some() {
            let me = Arc::new(self.clone_for_report());
            Some(Arc::new(move || me.mesh_report()))
        } else {
            None
        };
        let head_envelope = self.setup.head_envelope().to_path_buf();
        let catalog = self.setup.catalog;
        let objects: Arc<[String]> = match &self.source {
            SliceSource::Model(ev, ..) => ev.plate.parts.iter().map(|p| p.object.clone()).collect(),
            SliceSource::Tests(ev, _, plan) => plan.objects(&ev.plate.parts.iter().map(|p| p.object.as_str()).collect::<Vec<_>>()).into(),
        };
        let tests = matches!(self.source, SliceSource::Tests(..)).then(|| make.clone());
        let melts = match &self.source {
            SliceSource::Model(ev, ..) => melt_steps(&ev.plate),
            SliceSource::Tests(..) => Vec::new(),
        };
        let job = crate::live_slice::PrintJob { gen: self.gen, head_envelope, settings: self.setup.settings, colours: palettes.material, model_colours: palettes.model, shared_tools: palettes.shared_tools, machine, name: self.name, objects, check: self.check, fallback, catalog, tests, melts };
        (job, crate::live_slice::SliceInput { plate_id, settings_id, parts, make })
    }

    /// Hand the job to the slicing engine: answered as `Sliced` or `Checked`.
    fn send(self) {
        let (job, input) = self.prepare();
        crate::live_slice::settle(job, input);
    }

    fn clone_for_report(&self) -> SliceJob {
        let source = self.source.clone();
        SliceJob { tray_colours: self.tray_colours.clone(), gen: self.gen, check: self.check, setup: self.setup.clone(), source, name: self.name.clone() }
    }

    fn mesh_report(&self) -> Arc<fab_printability::Report> {
        let ev = self.source.plate();
        let (plate, machine) = (&ev.plate, &ev.machine);
        match resolve_tools(&self.setup.settings, self.setup.catalog.as_deref(), &self.setup.calibration, plate, machine, None) {
            Ok(setup) => {
                let materials = fab_printability::Materials::from_job(&makepad_fab_settings::machine::Job::new(setup.build_config()));
                Arc::new(ev.analyse(&materials))
            }
            Err(_) => ev.printability.clone(),
        }
    }
}

/// Maximum characters of a raw `fab_material_slots` entry shown on the person's local UI.
const MAX_LOCAL_SLOT_CHARS: usize = 64;

/// Structured failure from resolving or validating a printer machine preset
/// (`CheckSetup::machine_typed` / `machine_of`), built by construction — never parsed from text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MachineError {
    /// `self.catalog` is `None` while `use_installed` is true.
    CatalogUnavailable,
    /// Virtual printer layout is rebuilding on `ProfilesWorker`.
    UpdatingVirtualLayout,
    /// `Store::resolve(&preset)` failed: missing preset, deleted/unreadable
    /// file, malformed JSON, missing include, or deep inheritance. `detail` may contain a full
    /// local file path and OS error (local UI only).
    ResolvePreset {
        preset: String,
        detail: String,
    },
    /// `fab_sla::printer::resin_machine` rejected a resin preset.
    ResinSpec {
        preset: String,
        detail: String,
    },
    /// Required filament machine geometry key is missing or invalid:
    /// `printable_area`, `printable_height`, `nozzle_diameter`, `extruder_printable_area`,
    /// `extruder_printable_height`, `bed_exclude_area`, or `wrapping_exclude_area`.
    InvalidKey {
        preset: String,
        key: &'static str,
    },
    /// `family::of(values)` did not recognize the preset's printer family.
    UnsupportedFamily {
        preset: String,
    },
    /// One-spool-per-head printer has more toolheads than `fab_plate::machine::UNITS`.
    TooManyHeads {
        preset: String,
    },
    /// `Machine::parse_slots(&named, count)` rejected an entry in `fab_material_slots`.
    /// `raw_entry` and `detail` carry raw preset text (local UI only; never cross boundaries).
    InvalidMaterialSlots {
        preset: String,
        /// 1-based index of the first failing entry in `fab_material_slots`, when located.
        slot_index: Option<usize>,
        /// Trimmed offending raw entry (local display only).
        raw_entry: Option<String>,
        /// Full parser error from `Machine::parse_slots` (local display only).
        detail: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetRole {
    Printer,
    Process,
    Filament,
}

impl PresetRole {
    fn label(self) -> &'static str {
        match self {
            PresetRole::Printer => "printer",
            PresetRole::Process => "process",
            PresetRole::Filament => "filament",
        }
    }
}

/// Structured failure from `CheckSetup::job_setup_of_typed` / `resolve_tools_with`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupError {
    Machine(MachineError),
    /// `Catalog::store.resolve(preset)` failed for a filament, printer, or process preset.
    ResolvePreset {
        role: PresetRole,
        preset: String,
        detail: String,
    },
    /// Non-path validation error (bed plate, nozzle count, unsupported family, etc.).
    Validation(String),
}

fn first_line_or(text: &str, empty: &str) -> String {
    text.lines().next().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(empty).to_owned()
}

fn trim_chars(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let mut head: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() { head.push('…'); }
    head
}

impl MachineError {
    pub fn local_message(&self) -> String {
        match self {
            Self::CatalogUnavailable => "The installed printer profiles are unavailable".into(),
            Self::ResolvePreset { preset, detail } => format!("{}: {}", preset_label(preset), first_line_or(detail, "preset could not be loaded")),
            Self::ResinSpec { detail, .. } => first_line_or(detail, "invalid resin printer preset"),
            Self::InvalidMaterialSlots { preset, slot_index, raw_entry, detail } => {
                let mut shown = first_line_or(detail, "invalid fab_material_slots");
                if let Some(raw) = raw_entry.as_ref().filter(|s| s.chars().count() > MAX_LOCAL_SLOT_CHARS) {
                    shown = if shown.contains(raw) {
                        shown.replacen(raw, &trim_chars(raw, MAX_LOCAL_SLOT_CHARS), 1)
                    } else {
                        trim_chars(&shown, 2 * MAX_LOCAL_SLOT_CHARS)
                    };
                }
                let preset = preset_label(preset);
                match slot_index {
                    Some(n) => format!("{preset}: fab_material_slots entry {n} — {shown}"),
                    None => format!("{preset}: {shown}"),
                }
            }
            _ => self.redacted_message(),
        }
    }
}

fn joint_kind_label(proto: &str) -> Option<&'static str> {
    match proto {
        "Hinge" => Some("hinge"),
        "Slider" => Some("slider"),
        "Bearing" => Some("bearing"),
        "Ball" | "BallJoint" => Some("ball joint"),
        "Bond" => Some("bond"),
        "Anchor" => Some("anchor"),
        "String" => Some("string"),
        _ => None,
    }
}


fn script_basename(file: &str) -> String {
    Path::new(file).file_name().and_then(|n| n.to_str()).unwrap_or(file).to_owned()
}

fn format_measured_summary(m: &makepad_csg_mech::Measured, layer: f64) -> String {
    let mut values = Vec::new();
    if let Some(n) = m.c_z_layers { values.push(format!("Z gap {n} layers ({:.2} mm)", n as f64 * layer)); }
    if let Some(c) = m.c_xy { values.push(format!("Clearance {c:.2} mm")); }
    if let Some(u) = m.mu { values.push(format!("Friction {u:.2}")); }
    if values.is_empty() { "default calibration".into() } else { values.join(", ") }
}

fn classify_rebuild_failure(
    f: &fab_model::eval::Failure, ev: Option<&Evaluated>, program: Option<&fab_model::program::Compiled>,
) -> RebuildFailureKind {
    let reason = first_line_or(&f.message, "model failed to build");
    if f.id.is_empty() {
        return RebuildFailureKind::Program { file: (!f.file.is_empty()).then(|| script_basename(&f.file)), line: f.line, col: f.col, reason };
    }
    let instances = || program.into_iter().flat_map(|p| p.instances.iter()).filter(|i| i.script.file == f.file);
    let name_of = |object: &str| {
        let ev = ev?;
        ev.plate.parts.iter().find(|p| p.object == object).map(|p| &p.name)
            .or_else(|| ev.plate.excluded.iter().find(|p| p.part.object == object).map(|p| &p.part.name))
    };
    let mut parts = Vec::<String>::new();
    let mut solids = Vec::new();
    let mut joint = None;
    let mut solid_op = None;
    for inst in instances() {
        let p = &inst.script.program;
        let call = p.joints.iter().filter(|c| c.id == f.id).max_by_key(|c| c.loc == Some((f.line, f.col)));
        let mut add = |index: usize| {
            let id = &p.solids[index].id;
            let object = fab_model::program::part_id(&inst.name, id);
            if let Some(name) = name_of(&object) {
                if !parts.contains(name) { parts.push(name.clone()); }
            }
            if !solids.contains(id) { solids.push(id.clone()); }
        };
        if let Some(c) = call.filter(|_| f.op == "joint") {
            joint = Some(joint_kind_label(c.proto));
            for index in [Some(c.a), c.b, c.shoe].into_iter().flatten() { add(index); }
        } else if let Some(index) = p.solids.iter().position(|solid| solid.id == f.id) {
            solid_op = Some(p.solids[index].proto);
            add(index);
        }
    }
    if parts.is_empty() && f.op == "joint" && joint.is_none() && solid_op.is_none() {
        for m in ev.into_iter().flat_map(|e| e.mech.iter()).filter(|m| m.file == f.file && m.joint_ids.contains(&f.id)) {
            for object in &m.names {
                if let Some(name) = name_of(object) { if !parts.contains(name) { parts.push(name.clone()); } }
            }
        }
    }
    if parts.is_empty() {
        for inst in instances() {
            for placed in &inst.placed {
                let object = fab_model::program::part_id(&inst.name, &inst.script.program.solids[placed.solid].id);
                if let Some(name) = name_of(&object) { if !parts.contains(name) { parts.push(name.clone()); } }
            }
        }
        if parts.is_empty() { parts = solids; }
    }
    if f.op == "joint" && (joint.is_some() || solid_op.is_none()) {
        RebuildFailureKind::Joint { parts, kind: joint.flatten(), id: f.id.clone(), reason }
    } else {
        let op = if f.op == "joint" { solid_op.unwrap_or(&f.op) } else { &f.op };
        RebuildFailureKind::Solid { parts, id: f.id.clone(), op: op.into(), reason }
    }
}

fn format_rebuild_failure(
    kind: &RebuildFailureKind,
    measured: &makepad_csg_mech::Measured,
    layer: f64,
) -> String {
    let cal = format_measured_summary(measured, layer);
    match kind {
        RebuildFailureKind::Joint { parts, kind, id, reason } => {
            let joint = match kind {
                Some(k) => format!("{k} `{id}`"),
                None => format!("joint `{id}`"),
            };
            let head = if parts.is_empty() { joint } else { format!("{} · {joint}", parts.join(", ")) };
            format!("{head} ({cal}): {reason} — edit the model or adjust/clear calibration.")
        }
        RebuildFailureKind::Solid { parts, id, op, reason } => {
            let subject = if op.is_empty() { format!("solid `{id}`") } else { format!("`{id}` ({op})") };
            let head = if parts.is_empty() { subject } else { format!("{} · {subject}", parts.join(", ")) };
            format!("{head} ({cal}): {reason} — edit the model or adjust/clear calibration.")
        }
        RebuildFailureKind::Program { file, line, col, reason } => {
            let head = match file {
                Some(file) if *line > 0 => format!("script `{file}`:{line}:{col}"),
                Some(file) => format!("script `{file}`"),
                None if *line > 1 || *col > 1 => format!("project:{line}:{col}"),
                None => "project build".to_string(),
            };
            format!("{head} ({cal}): {reason} — edit the model or adjust/clear calibration.")
        }
    }
}

fn scrub_known_paths(text: &str, failure: &fab_model::eval::Failure, program: Option<&fab_model::program::Compiled>) -> String {
    let mut out = text.to_string();
    let files = std::iter::once(failure.file.as_str())
        .chain(program.into_iter().flat_map(|p| p.instances.iter().map(|i| i.script.file.as_str())));
    for full in files {
        if full.is_empty() { continue; }
        let base = script_basename(full);
        if base != full && out.contains(full) {
            out = out.replace(full, &base);
        }
    }
    out
}

pub(crate) fn redacted_eval_failure(f: &fab_model::eval::Failure) -> String {
    let file = if f.file.is_empty() { String::new() } else { format!("{}:", script_basename(&f.file)) };
    let msg = scrub_known_paths(&first_line_or(&f.message, "model failed to build"), f, None);
    if f.id.is_empty() {
        format!("{file}{}:{}: {msg}", f.line, f.col)
    } else {
        format!("{file}{}:{}: {} ({}): {msg}", f.line, f.col, f.id, f.op)
    }
}

fn redact_rebuild_kind(kind: &RebuildFailureKind, failure: &fab_model::eval::Failure, program: Option<&fab_model::program::Compiled>) -> RebuildFailureKind {
    let mut redacted = kind.clone();
    let reason = match &mut redacted {
        RebuildFailureKind::Joint { reason, .. } | RebuildFailureKind::Solid { reason, .. } | RebuildFailureKind::Program { reason, .. } => reason,
    };
    *reason = scrub_known_paths(reason, failure, program);
    redacted
}

fn preset_label(preset: &str) -> String {
    let name = first_line_or(preset, "");
    if name.is_empty() {
        "the selected printer preset".to_string()
    } else {
        format!("the printer preset `{name}`")
    }
}

impl MachineError {
    /// Safe for any outbound boundary (cloud AI, MCP agents, `Done::text`, `PrintEvent::Checked`):
    /// names only the failing step and preset name — never a local path, OS error, or raw value.
    pub fn redacted_message(&self) -> String {
        match self {
            MachineError::CatalogUnavailable => "the installed printer profiles are unavailable".into(),
            MachineError::UpdatingVirtualLayout => "Updating the virtual printer layout".into(),
            MachineError::ResolvePreset { preset, .. } => {
                format!("could not read {}", preset_label(preset))
            }
            MachineError::ResinSpec { preset, .. } => {
                format!("{} has invalid resin printer settings", preset_label(preset))
            }
            MachineError::InvalidKey { preset, key } => {
                format!("{}: missing or invalid {key}", preset_label(preset))
            }
            MachineError::UnsupportedFamily { preset } => {
                format!("{}: {}", preset_label(preset), makepad_fab_settings::family::UNSUPPORTED)
            }
            MachineError::TooManyHeads { preset } => {
                format!("{}: this printer has more heads than its trays can be numbered", preset_label(preset))
            }
            MachineError::InvalidMaterialSlots { preset, .. } => {
                format!("{} has an invalid `fab_material_slots` entry", preset_label(preset))
            }
        }
    }
}

impl SetupError {
    pub fn redacted_message(&self) -> String {
        match self {
            SetupError::Machine(m) => m.redacted_message(),
            SetupError::ResolvePreset { role, preset, .. } => {
                let name = first_line_or(preset, "");
                if name.is_empty() {
                    format!("could not read the selected {} preset", role.label())
                } else {
                    format!("could not read the {} preset `{name}`", role.label())
                }
            }
            SetupError::Validation(msg) => msg.clone(),
        }
    }
}

/// The configured printer that owns measurements, including those used by its twins.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CalibrationOwner {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CalibrationKey {
    pub owner: Option<CalibrationOwner>,
    pub preset: String,
    pub filaments: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectiveCalibration {
    pub owner: Option<CalibrationOwner>,
    pub preset: String,
    pub by_filament: std::collections::BTreeMap<String, EffectiveResults>,
}

impl EffectiveCalibration {
    pub fn resolve_in(dir: &Path, key: &CalibrationKey) -> Self {
        let owner_id = key.owner.as_ref().map(|owner| owner.id.as_str());
        let by_filament = key.filaments.iter().map(|filament| {
            let results = fab_calibrate::Results::load_effective_in(dir, owner_id, &key.preset, filament);
            (filament.clone(), results)
        }).collect();
        Self { owner: key.owner.clone(), preset: key.preset.clone(), by_filament }
    }

    pub fn for_filament(&self, filament: &str) -> Option<&EffectiveResults> {
        self.by_filament.get(filament)
    }

    pub fn first_for(&self, settings: &PrintSettings) -> Option<&EffectiveResults> {
        self.for_filament(settings.materials.first().map_or("", |f| f.preset.as_str()))
    }

    fn mech_measured(&self, settings: &PrintSettings) -> makepad_csg_mech::Measured {
        let fit = self.first_for(settings).map(fab_calibrate::MechFit::from_effective).unwrap_or_default();
        makepad_csg_mech::Measured { c_xy: fit.c_xy, c_z_layers: fit.c_z_layers, mu: fit.mu }
    }

    pub fn slicer_for(&self, filament: &str) -> SlicerCalibration {
        self.for_filament(filament).map(SlicerCalibration::from_effective).unwrap_or_default()
    }

    pub fn hash_slicer_values(&self, settings: &PrintSettings, seed: u64) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        seed.hash(&mut hash);
        if settings.materials.is_empty() {
            self.slicer_for("").hash(&mut hash);
        }
        for filament in &settings.materials {
            self.slicer_for(&filament.preset).hash(&mut hash);
        }
        hash.finish()
    }
}

/// Immutable settings snapshot for the model worker; preset resolution is I/O.
#[derive(Clone)]
pub struct CheckSetup {
    dirs: Arc<crate::dirs::FabDirs>,
    calibration: Arc<EffectiveCalibration>,
    mapping: Option<Arc<Mapped>>,
    settings: PrintSettings,
    catalog: Option<Arc<Catalog>>,
}

fn waits_mapping(mapping: Option<&Arc<Mapped>>, ev: &Evaluated) -> Option<&'static str> {
    let mapping = mapping?;
    (!Arc::ptr_eq(mapping, &ev.mapped) && mapping != &ev.mapped)
        .then_some("Updating the plate for the printer's colours")
}

impl CheckSetup {
    pub fn head_envelope(&self) -> &Path {
        &self.dirs.head_envelope
    }

    /// Fab's own defaults (no installed profiles read yet).
    pub fn fab_defaults() -> Self {
        CheckSetup { dirs: Arc::default(), calibration: Arc::default(), settings: defaults_settings(), catalog: None, mapping: None }
    }

    /// A rebuilt plate must carry the mapping that assigned these materials to nozzles.
    pub fn plate_waits_mapping(&self, ev: &Evaluated) -> Option<&'static str> {
        waits_mapping(self.mapping.as_ref(), ev)
    }

    /// Authoritative profile-mismatch predicate: true when `ev` has printable parts built
    /// with different calibrated mechanism fits (`c_xy`, `c_z_layers`, `mu`) than this setup.
    /// Pure in-memory O(log F) lookup, zero disk I/O.
    pub fn plate_profile_mismatch(&self, ev: &Evaluated) -> bool {
        !ev.plate.parts.is_empty() && ev.profile.measured != self.mech_measured()
    }

    /// Worker-side guard (`model_job`, `live_slice::send_live_plate`): never slice an `ev`
    /// whose colour mapping or calibrated mechanics profile lags behind this setup.
    pub fn plate_waits(&self, ev: &Evaluated) -> Option<&'static str> {
        self.plate_waits_mapping(ev).or_else(|| {
            self.plate_profile_mismatch(ev).then_some(UPDATING_CALIBRATION_PLATE)
        })
    }

    pub fn mech_measured(&self) -> makepad_csg_mech::Measured {
        self.calibration.mech_measured(&self.settings)
    }

    pub fn calibration_owner(&self) -> Option<&CalibrationOwner> {
        self.calibration.owner.as_ref()
    }

    /// The selected print profile's name.
    pub fn process(&self) -> &str {
        &self.settings.process
    }

    /// The selected printer's geometry (reads the inherited preset files).
    pub fn machine(&self) -> Result<Machine, String> {
        self.machine_typed().map_err(|e| e.local_message())
    }

    pub fn machine_typed(&self) -> Result<Machine, MachineError> {
        if !self.settings.use_installed {
            return Ok(Machine::dual_nozzle_350());
        }
        let catalog = self.catalog.as_ref().ok_or(MachineError::CatalogUnavailable)?;
        let preset = catalog.store.resolve(&self.settings.machine).map_err(|detail| MachineError::ResolvePreset {
            preset: self.settings.machine.clone(), detail,
        })?;
        machine_of(&preset.name, &preset.values)
    }

    /// Equal ids slice to the same toolpaths (settings and profile catalogue).
    pub fn id_for(&self, plate: &Plate) -> u64 {
        // The project's global settings slice differently, whatever the setup.
        plate.settings.iter().flat_map(|(k, v)| k.bytes().chain([0u8]).chain(v.bytes()).chain([1u8])).fold(self.id(), |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
    }

    pub fn id(&self) -> u64 {
        let text = format!("{:?}|{:?}", self.settings, self.catalog.as_ref().map(|c| Arc::as_ptr(c) as usize));
        let base = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        self.calibration.hash_slicer_values(&self.settings, base)
    }

    /// What a calibration test part is made for (reads preset files: call off the UI thread).
    pub fn coupon_setup(&self) -> fab_calibrate::CouponSetup {
        coupon_setup(&self.settings, self.catalog.as_deref(), self.calibration.first_for(&self.settings))
    }

    /// The mechanisms' print profile: nozzle, layer and filament type of the job, with the clearances and
    /// friction measured on this printer and filament. Preset files are resolved on the worker;
    /// the measurements come from its immutable calibration snapshot.
    pub fn mech_profile(&self) -> makepad_csg_mech::Profile {
        let cs = self.coupon_setup();
        makepad_csg_mech::Profile {
            nozzle: cs.nozzle,
            layer: cs.layer,
            material: makepad_csg_mech::Material::named(&cs.material),
            measured: self.mech_measured(),
            ..Default::default()
        }
    }

    /// The printer and first filament the calibration results are stored under.
    pub fn calibration_names(&self) -> (String, String) {
        (self.settings.machine.clone(), self.settings.materials.first().map(|f| f.preset.clone()).unwrap_or_default())
    }

    /// The job's setup for `plate` (reads preset files: call off the UI thread).
    pub fn job_setup(&self, plate: &Plate, machine: &Machine) -> Result<JobSetup, String> {
        self.job_setup_of(plate, machine, None)
    }

    /// [`Self::job_setup`], with `kept` of only those of its tools (0-based, ascending): the ones
    /// a slice of it printed in.
    pub fn job_setup_of(&self, plate: &Plate, machine: &Machine, kept: Option<&[usize]>) -> Result<JobSetup, String> {
        self.job_setup_of_typed(plate, machine, kept).map_err(|e| e.redacted_message())
    }

    fn job_setup_of_typed(&self, plate: &Plate, machine: &Machine, kept: Option<&[usize]>) -> Result<JobSetup, SetupError> {
        if !self.machine_typed().map_err(SetupError::Machine)?.same_volume(machine) {
            return Err(SetupError::Validation("Updating the plate for the selected printer".into()));
        }
        resolve_tools(&self.settings, self.catalog.as_deref(), &self.calibration, plate, machine, kept)
    }

    /// The job the app would slice a model with: setup, its paint streams (none: a model's
    /// paint is on its parts) and a name for it.
    pub fn model_job(&self, ev: &Evaluated) -> Result<(JobSetup, Vec<Vec<String>>, String), String> {
        if let Some(why) = self.plate_waits(ev) { return Err(why.into()); }
        let paint = Vec::new();
        let job = self.job_setup(&ev.plate, &ev.machine)?;
        Ok((job, paint, format!("the app's print setup: {} / {}", self.settings.machine, self.settings.process)))
    }

    pub fn materials(&self, plate: &Plate, machine: &Machine) -> Result<fab_printability::Materials, String> {
        let setup = self.job_setup(plate, machine)?;
        Ok(fab_printability::Materials::from_job(&makepad_fab_settings::machine::Job::new(setup.build_config())))
    }

    /// The tolerance (mm) the job's slice keeps to an exact part's surface: its `resolution`,
    /// the one its G-code paths keep (one the job leaves unset is the option's default).
    pub fn print_chord(&self, plate: &Plate, machine: &Machine) -> Result<f64, String> {
        let setup = self.job_setup(plate, machine)?;
        let r = makepad_fab_settings::machine::Job::new(setup.build_config()).f("resolution");
        Ok(if r > 0.0 { r } else { fab_model::eval::default_print_chord() })
    }

    /// What the job prints round the parts on the first layer ([`fab_model::eval::Rim`]): its
    /// skirt and each part's brim, which the layout keeps where the parts' nozzles reach (reads
    /// preset files: call off the UI thread).
    pub fn print_rim(&self, plate: &Plate, machine: &Machine) -> Result<fab_model::eval::Rim, String> {
        let setup = self.job_setup(plate, machine)?;
        Ok(rim_of(&makepad_fab_settings::machine::Job::new(setup.build_config()), plate.parts.len()))
    }
}

/// [`CheckSetup::print_rim`] of a resolved job of `objects` objects. The skirt's loops are those
/// the G-code writer plans: round the whole plate, or round each object when it prints object by
/// object, the outer one `skirt_distance` plus its loops' first-layer lines out. The brim is the
/// one its `brim_type` gives (none under a raft): its width and gap, or the automatic one.
fn rim_of(job: &makepad_fab_settings::machine::Job, objects: usize) -> fab_model::eval::Rim {
    use fab_model::eval::{Brim, Rim};
    use makepad_fab_toolpath::brim::BrimKind;
    let loops = job.cfg.i64_at("skirt_loops", 0).max(0) as f64;
    let shield = job.s("draft_shield");
    let loops = if job.s("print_sequence") == "by object" && objects > 1 {
        if job.b("skirt_per_object") && (loops > 0.0 || !matches!(shield, "" | "disabled")) { loops.max(1.0) } else { 0.0 }
    } else if job.cfg.i64_at("skirt_height", 0) <= 0 && shield == "disabled" {
        0.0
    } else {
        loops
    };
    // A skirt line is the first layer's width (of the nozzle, or absolute), else the nozzle's.
    let width = (0..job.filaments().max(1)).map(|f| {
        let nozzle = job.nozzle_diameter(job.ext_of(f)).max(0.1);
        ["initial_layer_line_width", "line_width"].iter().map(|k| job.cfg.abs_or_pct(k, 0, nozzle)).find(|&w| w > 0.0).unwrap_or(nozzle)
    }).fold(0.0, f64::max);
    let skirt = if loops > 0.0 { job.f("skirt_distance").max(0.0) + loops * width } else { 0.0 };
    let p = makepad_fab_toolpath::Params::from_job(job, 0);
    let brim = match p.brim_kind {
        BrimKind::OuterOnly | BrimKind::OuterAndInner if p.brim_width > 0.0 => Brim::Outer(p.brim_width + p.brim_gap),
        BrimKind::AutoBrim => Brim::Auto(p.brim_gap),
        BrimKind::OuterOnly | BrimKind::OuterAndInner | BrimKind::NoBrim | BrimKind::InnerOnly => Brim::None,
    };
    Rim { skirt, brim }
}

impl Printing {
    pub fn machine(&self) -> Result<&Machine, String> {
        self.machine.as_deref().map_err(MachineError::local_message)
    }

    pub fn machine_error(&self) -> Option<&MachineError> {
        self.machine.as_ref().err()
    }

    /// Keep `l` as the loadout, and on disk for the next run (a few hundred bytes, written only
    /// when it changes).
    fn keep_loadout(&mut self, id: &PrinterChoice, l: colours::Layout, reported_model: Option<&str>) {
        let text = loadout_text(&l, reported_model.unwrap_or(&self.machine_model));
        remember_loadout(&mut self.loadouts, self.profiles_worker.as_ref(), id, &text);
        self.loadout_text = Some(text);
        self.loadout = Some(l);
    }

    fn select_loadout(&mut self, state: &PrintState) {
        self.loadout_text = self.loadouts.get(&loadout_file(&state.links.picked)).cloned();
        self.loadout = self.loadout_text.as_deref().and_then(|t| colours::parse_loadout(loadout_model(t).1, &self.offline().heads));
        self.adopt_legacy_loadout(state);
    }

    /// Only the named real configuration can claim the legacy file. When it records a model,
    /// wait for that printer to identify itself: the plate's selected profile can be any machine.
    fn adopt_legacy_loadout(&mut self, state: &PrintState) {
        if self.loadout_text.is_some() { return; }
        let PrinterChoice::Real(name) = &state.links.picked else { return };
        let Some(legacy) = self.loadouts.get(Path::new("trays.txt")) else { return };
        let (model, text) = loadout_model(legacy);
        if text.lines().next().and_then(|line| line.strip_prefix("printer\t")) != Some(name.as_str()) { return; }
        let reported = state.target_printer().filter(|s| !s.virtual_printer);
        if reported.is_some_and(|s| &s.name != name) { return; }
        if let Some(model) = model {
            let Some(report) = reported else { return };
            if report.model.is_empty() || (report.model != model && !same_printer(&report.model, model)) { return; }
        }
        let Some(layout) = colours::parse_loadout(text, &self.offline().heads) else { return };
        let text = legacy.clone();
        remember_loadout(&mut self.loadouts, self.profiles_worker.as_ref(), &state.links.picked, &text);
        self.loadout_text = Some(text);
        self.loadout = Some(layout);
    }

    /// The printer the colours map onto with no reports: the selected printer's slots (none
    /// while its profile does not resolve).
    fn offline(&self) -> colours::Offline {
        match &self.machine {
            Ok(m) => colours::Offline::of(m),
            Err(_) => colours::Offline { printer: colours::OFFLINE_PRINTER.into(), heads: Vec::new(), slots: Vec::new() },
        }
    }

    /// True when `ev` has printable parts whose `ev.profile.measured` differs from the active
    /// target's resolved calibration. O(log F) in-memory lookup, zero disk I/O.
    pub fn plate_profile_mismatch(&self, state: &PrintState, ev: &Evaluated) -> bool {
        !ev.plate.parts.is_empty() && ev.profile.measured != self.calibration.mech_measured(&state.settings)
    }

    /// Active failure message if the current target's calibrated `Measured` already failed to
    /// rebuild on `ModelHost`.
    fn active_calibration_failure(&self, state: &PrintState) -> Option<&ProfileRebuildFailure> {
        self.profile_rebuild_error.as_ref().filter(|f| f.measured == self.calibration.mech_measured(&state.settings))
    }

    /// Non-calibration geometry waits (colour mapping or printer bed volume). Never marks a
    /// settled fixed box stale during Stage 2.
    pub(super) fn plate_waits_geometry(&self, _state: &PrintState, ev: &Evaluated) -> Option<&'static str> {
        waits_mapping(self.mapping.as_ref(), ev).or_else(|| {
            let machine = self.machine.as_ref().ok()?;
            (!machine.same_volume(&ev.machine)).then_some("Updating the plate for the selected printer")
        })
    }

    /// Single authoritative readiness gate for any non-empty `Evaluated`.
    /// Checks the profile mismatch directly — never solely the `calibration_plate_pending` flag.
    pub(super) fn plate_gate(&self, state: &PrintState, ev: &Evaluated) -> Option<PlateGate> {
        if self.calibration_pending() {
            return Some(PlateGate::Wait(LOADING_CALIBRATION));
        }
        if let Err(error) = &self.machine { return Some(PlateGate::MachineInvalid(error.clone())); }
        if self.plate_profile_mismatch(state, ev) {
            if let Some(msg) = self.active_calibration_failure(state).map(|f| f.message.as_str()) {
                return Some(PlateGate::CalibrationFailed(msg.to_owned()));
            }
            if state.calibration_plate_pending {
                return Some(PlateGate::Wait(UPDATING_CALIBRATION_PLATE));
            }
            // Defensive invariant: ev.profile.measured != expected with no rebuild in flight.
            // Never fall through to slicing or packaging old geometry.
            return Some(PlateGate::CalibrationFailed(self.default_mismatch_error(state, Some(ev))));
        }
        self.plate_waits_geometry(state, ev).map(PlateGate::Wait)
    }

    /// Non-empty when `plate` cannot be sliced or packaged due to a calibration profile mismatch
    /// failure (never true during Stage 1 `ProfilesWorker` resolve).
    pub(super) fn calibration_failure(&self, state: &PrintState, plate: Option<&Arc<Evaluated>>) -> Option<String> {
        if self.calibration_pending() {
            return None;
        }
        if let Some(ev) = plate {
            return match self.plate_gate(state, ev) {
                Some(PlateGate::CalibrationFailed(err)) => Some(err),
                _ => None,
            };
        }
        state.calibration_error.clone()
    }

    /// Keep `plate_waits` strictly for `Wait` states (callers that need wait-vs-fail use `plate_gate`).
    pub(super) fn plate_waits(&self, state: &PrintState, ev: &Evaluated) -> Option<&'static str> {
        match self.plate_gate(state, ev) {
            Some(PlateGate::Wait(why)) => Some(why),
            _ => None,
        }
    }
    /// Put the editor into the calibration-rebuild failure state without setting `reask` or
    /// starting any slice or package.
    pub(super) fn fail_for_calibration(&mut self, state: &mut PrintState, message: String, for_export: bool) {
        let for_export = for_export || matches!(&state.export, ExportStatus::Failed(reason) if reason == &message);
        self.stop_slice(state);
        state.calibration_plate_pending = false;
        state.calibration_error = Some(message.clone());
        state.status = SliceStatus::Failed(message.clone());
        if for_export {
            state.export = ExportStatus::Failed(message);
        }
        state.bump();
    }

    /// Clear any active calibration rebuild failure (e.g. calibration corrected/cleared, model
    /// rebuilt with matching `Measured`, printer retargeted, or plate emptied). Only clears
    /// `status` / `export` / `print_blocked` entries that came from this calibration failure.
    pub(super) fn clear_calibration_error(&mut self, state: &mut PrintState) -> bool {
        let old = self.profile_rebuild_error.take().map(|f| f.message)
            .or_else(|| state.calibration_error.clone());
        let had_ui = state.calibration_error.take().is_some();
        let Some(old) = old else { return had_ui };
        if matches!(&state.status, SliceStatus::Failed(m) if *m == old) {
            state.status = SliceStatus::Idle;
        }
        if matches!(&state.export, ExportStatus::Failed(m) if *m == old) {
            state.export = ExportStatus::Idle;
        }
        if state.print_blocked.get(&state.links.picked).is_some_and(|m| m == old.as_str()) {
            state.print_blocked.set(&state.links.picked, None);
        }
        state.bump();
        true
    }
    pub fn sync_calibration_plate(&mut self, state: &mut PrintState, plate: Option<&Evaluated>, has_host: bool) -> bool {
        let mismatch = plate.is_some_and(|ev| self.plate_profile_mismatch(state, ev));
        let mut changed = false;
        if !mismatch {
            // Plate now matches the active target's calibration (or is empty): release any failure.
            changed |= self.clear_calibration_error(state);
        }
        let failed_msg = if mismatch && !self.calibration_pending() {
            self.active_calibration_failure(state).map(|f| f.message.as_str()).map(str::to_owned)
        } else {
            None
        };
        let pending = has_host && self.machine.is_ok() && !self.calibration_pending() && mismatch && failed_msg.is_none();
        if state.calibration_plate_pending != pending {
            state.calibration_plate_pending = pending;
            changed = true;
        }
        if state.calibration_error != failed_msg {
            state.calibration_error = failed_msg;
            changed = true;
        }
        if !pending
            && matches!(&state.status, SliceStatus::Running { stage, .. } if stage == UPDATING_CALIBRATION_PLATE)
        {
            state.status = SliceStatus::Idle;
            changed = true;
        }
        if changed {
            state.bump();
        }
        changed
    }

    pub fn calibration_waiting(&self, state: &PrintState) -> bool {
        self.calibration_pending() || state.calibration_plate_pending
    }

    fn default_mismatch_error(&self, state: &PrintState, plate: Option<&Evaluated>) -> String {
        let layer = if state.settings.layer_height > 0.0 { state.settings.layer_height } else { plate.map_or(0.2, |ev| ev.profile.layer) };
        format!("plate does not match active calibration ({}) — edit the model or adjust/clear calibration.",
            format_measured_summary(&self.check_setup(state).mech_measured(), layer))
    }

    pub fn external_slice_error(&self, state: &PrintState) -> Option<String> {
        if let Err(e) = &self.machine { return Some(e.redacted_message()); }
        if let Some(f) = self.active_calibration_failure(state) { return Some(f.redacted_message.clone()); }
        match &state.status {
            SliceStatus::Failed(error) => Some(first_line_or(error, "internal slicer error")),
            _ => None,
        }
    }

    pub fn profile_rebuild_failed(&mut self, state: &mut PrintState, plate: Option<&Evaluated>, program: Option<&fab_model::program::Compiled>, failure: &fab_model::eval::Failure) {
        let measured = self.check_setup(state).mech_measured();
        let layer = if state.settings.layer_height > 0.0 { state.settings.layer_height } else { plate.map_or(0.2, |e| e.profile.layer) };
        let kind = classify_rebuild_failure(failure, plate, program);
        let message = format_rebuild_failure(&kind, &measured, layer);
        let redacted_message = format_rebuild_failure(&redact_rebuild_kind(&kind, failure, program), &measured, layer);
        self.profile_rebuild_error = Some(ProfileRebuildFailure { measured, layer, source: failure.clone(), kind, message: message.clone(), redacted_message });
        state.calibration_error = Some(message.clone());
        self.reject_held_plate(state, message);
    }

    pub fn machine_preset_failed(&mut self, state: &mut PrintState, err: &MachineError) {
        self.machine = Err(err.clone());
        self.clear_calibration_error(state);
        self.reject_held_plate(state, err.local_message());
    }

    fn reject_held_plate(&mut self, state: &mut PrintState, message: String) {
        state.calibration_plate_pending = false;
        let held = self.pending_send.take().is_some();
        let exporting = self.reask.take() == Some(true) || self.export_waits;
        self.stop_slice(state);
        if held {
            state.print_blocked.set(&state.links.picked, Some(message.clone()));
            state.follow.closed = false;
        }
        if exporting { state.export = ExportStatus::Failed(message.clone()); }
        state.status = SliceStatus::Failed(message);
        state.bump();
    }

    pub fn print_setup_seq(&self) -> u64 { self.print_setup_seq }

    pub fn next_print_setup(&mut self) -> Option<u64> {
        self.setup_deferred = self.calibration_pending();
        if self.setup_deferred { return None; }
        self.print_setup_seq += 1;
        Some(self.print_setup_seq)
    }

    pub fn setup_deferred(&self) -> bool { self.setup_deferred }


    /// Keep the previous slice visible while the plate rebuilds. Print must wait for its replacement.
    pub(super) fn mark_shown_slice_stale(state: &mut PrintState) {
        if state.preview.is_some() {
            state.stale = true;
        }
    }

    pub fn calibration_owner(&self, state: &PrintState) -> Option<CalibrationOwner> {
        let configured = |name: &str| (!name.is_empty() && name != "No printer").then(|| CalibrationOwner { id: format!("printer:{name}"), title: name.into() });
        let mut current = match &state.links.picked {
            PrinterChoice::None => return None,
            PrinterChoice::Real(name) => return configured(name),
            PrinterChoice::Virtual(name) => name.as_str(),
        };
        let saved = self.virtuals.as_deref()?;
        let mut visited = std::collections::HashSet::new();
        while visited.insert(current) {
            let printer = saved.printers.iter().find(|p| p.configured_for.is_none() && p.name == current)?;
            let VirtualSource::Twin { source: Some(source), .. } = &printer.source else { return None };
            if let Some(config) = source.strip_prefix("printer:") { return configured(config); }
            current = source.strip_prefix("virtual:")?;
        }
        None
    }

    pub(super) fn requested_calibration_owner(&self) -> Option<&CalibrationOwner> { self.calibration_key.owner.as_ref() }

    pub fn effective_calibration(&self) -> &Arc<EffectiveCalibration> { &self.calibration }

    pub fn calibration_pending(&self) -> bool {
        self.profiles_worker.is_some() && self.calibration_resolved < self.calibration_seq
    }

    fn sync_calibration_pending(&self, state: &mut PrintState) {
        let pending = self.calibration_pending();
        if state.calibration_pending != pending {
            state.calibration_pending = pending;
            state.bump();
        }
    }

    pub fn sync_calibration(&mut self, state: &mut PrintState) -> bool {
        let picked = &state.links.picked;
        let records = match picked {
            PrinterChoice::Virtual(_) => self.virtuals.as_ref(),
            _ => None,
        };
        let same_target = self.calibration_target.as_ref().is_some_and(|(target, saved)| {
            target == picked && saved.as_ref().map(Arc::as_ptr) == records.map(Arc::as_ptr)
        });
        let key = &self.calibration_key;
        let materials = &state.settings.materials;
        let already_requested = self.calibration_seq > 0 || self.profiles_worker.is_none();
        if same_target && key.preset == state.settings.machine && already_requested
            && self.calibration_slots.iter().eq(materials.iter().map(|m| &m.preset)) {
            return false;
        }
        let owner = self.calibration_owner(state);
        self.calibration_target = Some((picked.clone(), records.cloned()));
        self.calibration_slots = materials.iter().map(|m| m.preset.clone()).collect();
        let mut filaments = self.calibration_slots.clone();
        if filaments.is_empty() { filaments.push(String::new()); }
        filaments.sort();
        filaments.dedup();
        if already_requested && key.owner == owner && key.preset == state.settings.machine && key.filaments == filaments {
            return false;
        }
        self.clear_calibration_error(state);
        self.calibration_key = CalibrationKey { owner, preset: state.settings.machine.clone(), filaments };
        let Some(worker) = &self.profiles_worker else { return false };
        self.calibration_seq += 1;
        worker.update(|work| work.cal_resolve = Some(CalResolveRequest { key: self.calibration_key.clone(), seq: self.calibration_seq }));
        self.sync_calibration_pending(state);
        true
    }

    fn queue_calibration_write(&mut self, state: &mut PrintState, write: CalWrite) {
        let affects = write_affects_key(&write, &self.calibration_key);
        if let Some(worker) = &self.profiles_worker {
            if affects { self.calibration_seq += 1; }
            worker.update(|work| {
                work.cal_writes.push(write);
                if affects {
                    work.cal_resolve = Some(CalResolveRequest { key: self.calibration_key.clone(), seq: self.calibration_seq });
                }
            });
            self.sync_calibration_pending(state);
        }
    }

    pub fn save_calibration(&mut self, state: &mut PrintState, owner: Option<CalibrationOwner>, preset: String, filament: String,
        coupon: Arc<fab_calibrate::Coupon>, answer: fab_calibrate::Answer, today: String) {
        self.sync_calibration(state);
        self.queue_calibration_write(state, CalWrite::Save { owner, preset, filament, coupon, answer, today })
    }

    pub fn clear_calibration(&mut self, state: &mut PrintState, step: fab_calibrate::Step) {
        self.sync_calibration(state);
        let (preset, filament) = self.check_setup(state).calibration_names();
        self.queue_calibration_write(state, CalWrite::Clear { owner: self.calibration_key.owner.clone(), preset, filament, step })
    }

    pub fn check_setup(&self, state: &PrintState) -> CheckSetup {
        CheckSetup { dirs: self.dirs.clone(), calibration: self.calibration.clone(), settings: state.settings.clone(), catalog: if state.settings.use_installed { self.catalog.clone() } else { None }, mapping: self.mapping.clone() }
    }

    pub fn check_slice(&mut self, id: u64, state: &PrintState, ev: &Arc<Evaluated>) {
        if let Some(gate) = self.plate_gate(state, ev) {
            let error = match gate {
                PlateGate::Wait(why) => why.into(),
                PlateGate::MachineInvalid(err) => err.redacted_message(),
                PlateGate::CalibrationFailed(_) => self.active_calibration_failure(state)
                    .map(|f| f.redacted_message.clone()).unwrap_or_else(|| self.default_mismatch_error(state, Some(ev))),
            };
            Cx::post_action(PrintEvent::Checked { id, report: ev.printability.clone(), error: Some(error) });
            return;
        }
        let source = match self.tests.as_ref().map(|tests| piece::test_plan(&ev.plate, &ev.machine, tests).map(|plan| (tests.clone(), plan))) {
            None => SliceSource::Model(ev.clone(), Arc::from([]), None),
            Some(Ok((tests, plan))) => SliceSource::Tests(ev.clone(), tests, Arc::new(plan)),
            Some(Err(e)) => {
                Cx::post_action(PrintEvent::Checked { id, report: ev.printability.clone(), error: Some(e) });
                return;
            }
        };
        SliceJob { tray_colours: reported_tool_colours(state), gen: 0, check: Some(id), setup: self.check_setup(state), source, name: "check".into() }.send();
    }

    /// The app shuts down: the printer link closes, so a relaunch under `makepad run` does not
    /// wait for it (slice jobs run on the shared worker, which ends with the process).
    pub fn stop(&mut self) {
        self.fleet.clear();
        self.pending_twins.clear();
        self.profiles_worker = None;
        self.job_writer = None;
    }

    /// Start the catalogue and job-state workers.
    pub fn start(&mut self, state: &mut PrintState) {
        // The issue markers wait to be asked for.
        state.hide_markers = true;
        state.settled = true;
        state.settings = defaults_settings();
        self.load_base_values(state);
        state.profiles.note = "Reading the installed slicer profiles…".into();
        // A simulated printer (a file of status reports) stands in for the configured one.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = fab_printer_link::sim::sim_path() {
            // The UI harness drives a separate process. Read its counters on request in a
            // simulator test home, where each comparison spans the actual link workers.
            if std::env::var_os("MAKEPAD_TEST_HOME").is_some() {
                if std::env::var_os("FAB_TEST_HOLD_PACKAGE").is_some() {
                    self.test_packages = Some(Vec::new());
                    makepad_widgets::makepad_platform::remote::register_app_command(
                        "printer-release-packages", "", "release the simulator test's package completion", |_| "",
                        |cx, _, _| { cx.action(PrintEvent::ReleaseTestPackages); vec!["released".into()] },
                    );
                }
                makepad_widgets::makepad_platform::remote::register_app_query(
                    "printer-entry-counts", "", "printer boundary counts for the simulator test", |_| "",
                    |_, _, _| {
                        let counts = fab_printer_link::entry_counts();
                        vec![format!(r#"{{"counts":"{counts:?}","start":{},"mqtt":{}}}"#, counts.start, counts.mqtt_connect)]
                    },
                );
            }
            self.simulator = Some(path);
        }
        if self.job_writer.is_none() {
            let (writer, wakes) = JobWriter::channel();
            let started = writer.spawn(self.dirs.jobs.clone(), wakes, |id, e| log!("fab jobs: {id} could not be saved: {e}"));
            if let Err(e) = started { log!("fab jobs: could not start the job writer: {e}"); }
            self.job_writer = Some(writer);
        }
        let (wake, rx) = std::sync::mpsc::sync_channel(1);
        let pending = Arc::new(std::sync::Mutex::new(ProfileWork::default()));
        self.profiles_worker = Some(ProfilesWorker { wake, pending: pending.clone() });
        let path = virtual_path();
        let dirs = self.dirs.clone();
        let started = std::thread::Builder::new().name("fab-profiles".into()).spawn(move || {
            let names = fab_printer_link::secrets::config_names();
            Cx::post_action(PrintEvent::PrinterConfigs {
                names: names.clone(), presets: virtual_printer::presets(),
                loadouts: read_loadouts(&dirs.app_data),
            });
            let data_dirs = ProfileStore::default_data_dirs();
            let mut saved = read_printer_profiles(path.as_deref(), &names, |printers| {
                Cx::post_action(PrintEvent::JobsRead(jobs::read_all(&dirs.jobs)));
                catalog_in(&data_dirs, &dirs.profiles, printers).map(Arc::new)
            }, Cx::post_action);
            let mut layout_revision = 0;
            while rx.recv().is_ok() {
                let work = std::mem::take(&mut *pending.lock().unwrap_or_else(|e| e.into_inner()));
                if let Some(latest) = work.saved {
                    saved = latest;
                    if let Some(path) = &path {
                        if let Err(e) = virtual_printer::save_to(path, &saved) { log!("fab: could not save virtual printers: {e}"); }
                    }
                }
                write_loadouts(&dirs.app_data, work.loadouts);
                if let Some(revision) = work.rebuild {
                    layout_revision = revision;
                    let catalog = catalog_in(&data_dirs, &dirs.profiles, &saved.printers).map(|mut cat| {
                        cat.layout_revision = revision;
                        Arc::new(cat)
                    });
                    Cx::post_action(PrintEvent::Catalog(catalog));
                }
                for (path, select) in work.imports {
                    import_profiles(&path, select, &data_dirs, &dirs.profiles, &saved.printers, layout_revision);
                }
                run_calibration_work(&dirs.calibration, work.cal_writes, work.cal_resolve, Cx::post_action);
            }
        });
        if let Err(e) = started {
            self.profiles_worker = None;
            self.sync_calibration_pending(state);
            log!("fab: could not start the profiles worker: {e}");
        }
    }

    /// The plate changed: the slice (if any) is now stale (its colours map again in
    /// `refresh_printer`).
    pub fn plate_changed(&mut self, state: &mut PrintState, ev: &Evaluated) {
        // The slice shown (or in flight) was made from this very plate and these settings: an
        // evaluation that lands after it, as a setting's second commit does, changes nothing it
        // depends on, and it does not go stale (in Normal nothing would slice it again).
        let plate = crate::live_slice::plate_id(ev);
        let settings = self.check_setup(state).id_for(&ev.plate);
        let whole = (plate, settings);
        if self.figures_of != Some(whole) {
            state.whole_figures = None;
        }
        if self.kept.as_ref().is_some_and(|k| k.plate != plate) {
            self.kept = None;
        }
        // (a test plate's identity follows its cubes as they stand on this plate)
        let key = match self.tests.as_deref() {
            Some(tests) => piece::test_plan(&ev.plate, &ev.machine, tests).map(|plan| (piece::test_plate_id(plate, tests, &plan), settings)).ok(),
            None => Some(whole),
        };
        let same = key.is_some() && self.live_key == key;
        if !same {
            let waiting_card = state.calibration_plate_pending && state.confirm_print.is_some();
            self.invalidate(state);
            if waiting_card { self.reask.get_or_insert(false); }
        }
        state.printability = ev.printability.clone();
        if self.project_settings != ev.plate.settings {
            self.project_settings = ev.plate.settings.clone();
            self.resolve_layer_height(state);
        }
        if ev.plate.parts.is_empty() {
            // The last printable placement was switched off: no old beads or printable job remain.
            self.stop_slice(state);
            self.last = None;
            state.preview = None;
            state.last_settled = None;
            state.unprinted.clear();
            state.compare = None;
            state.showing_b = false;
            state.live_contours = None;
            state.stale = false;
            state.streaming = false;
            state.settled = false;
            state.print_check = None;
            state.status = SliceStatus::Idle;
            state.revision += 1;
        } else if state.preview.is_some() && !same {
            state.stale = true;
        }
        if let Err(e) = &self.machine {
            state.status = SliceStatus::Failed(e.local_message());
        }
    }

    /// A finished background step. Return which part of the app should handle the change.
    pub fn event(&mut self, state: &mut PrintState, ev: &PrintEvent) -> PrintOutcome {
        let changed = match ev {
            PrintEvent::CalibrationWritten { .. } => return PrintOutcome::Unchanged,
            PrintEvent::CalibrationResolved { seq, effective } => {
                if *seq != self.calibration_seq { return PrintOutcome::Unchanged; }
                let old = self.check_setup(state);
                self.calibration = effective.clone();
                self.calibration_resolved = *seq;
                self.sync_calibration_pending(state);
                let new = self.check_setup(state);
                let slice_changed = old.id() != new.id();
                let measured = new.mech_measured();
                let setup_changed = slice_changed || old.mech_measured() != measured;
                if self.profile_rebuild_error.as_ref().is_some_and(|f| f.measured != measured) {
                    self.clear_calibration_error(state);
                }
                if slice_changed {
                    if self.slice_gen.is_some() || self.live.is_some() { crate::live_slice::cancel(); }
                    self.invalidate(state);
                } else if matches!(&state.status, SliceStatus::Running { stage, .. } if stage == LOADING_CALIBRATION) {
                    state.status = SliceStatus::Idle;
                }
                return PrintOutcome::Calibration { setup_changed, slice_changed };
            }
            PrintEvent::Checked { .. } => false,
            PrintEvent::PrinterModesUnreadable(note) => {
                state.links.note.clone_from(note);
                true
            }
            PrintEvent::PrinterConfigs { names, presets, loadouts } => {
                let mut names = names.clone();
                if self.simulator.is_some() && !names.iter().any(|n| n == SIMULATED_PRINTER) {
                    names.insert(0, SIMULATED_PRINTER.into());
                }
                state.set_configured_printers(&names);
                self.rebuild_virtual_choices(state);
                state.links.presets = presets.iter().map(|p| (p.name.clone(), p.title.clone())).collect();
                self.factory = presets.clone();
                for (file, text) in loadouts {
                    self.loadouts.entry(file.clone()).or_insert_with(|| text.clone());
                }
                self.select_loadout(state);
                true
            }
            PrintEvent::VirtualPrinters { saved, catalog, kept_as } => {
                self.virtuals = Some(Arc::new(saved.clone()));
                if catalog.is_some() { self.set_catalog(state, catalog.clone()); }
                self.rebuild_virtual_choices(state);
                let restore_pick = self.linked(&state.links.picked).is_none();
                if kept_as.is_none() {
                    let configured: Vec<_> = state.links.choices.iter().filter(|(id, _)| matches!(id, PrinterChoice::Real(_)))
                        .map(|(id, _)| id.clone()).collect();
                    for id in configured { let _ = self.ensure_link(state, &id); }
                }
                // Installing a worker never selects it or applies its machine to the plate.
                let mut target_changed = false;
                if restore_pick {
                    let pick = if kept_as.is_some() {
                        PrinterChoice::None
                    } else if let Ok(name) = std::env::var("FAB_PRINTER_VIRTUAL") {
                        PrinterChoice::Virtual(name)
                    } else if let Some(value) = &saved.picked {
                        if let Some(name) = value.strip_prefix("virtual:") { PrinterChoice::Virtual(name.into()) }
                        else if let Some(name) = value.strip_prefix("printer:").filter(|n| *n != "No printer") { PrinterChoice::Real(name.into()) }
                        else { PrinterChoice::None }
                    } else {
                        state.links.choices.iter().find(|(p, _)| matches!(p, PrinterChoice::Real(_))).map(|(p, _)| p.clone()).unwrap_or_default()
                    };
                    let previous = (state.links.picked.clone(), state.links.disconnected);
                    self.link_printer(state, &pick);
                    target_changed = previous.0 != state.links.picked || previous.1 != state.links.disconnected;
                    if target_changed { self.invalidate(state); }
                }
                if let Some(name) = kept_as {
                    state.links.note = format!("Fab could not read its saved printer settings, so it kept them as {name} and started fresh. No printer is linked, and your printers start in Virtual mode until you switch them to Connected.");
                }
                if target_changed { return PrintOutcome::RestoredTarget; }
                true
            }
            PrintEvent::TargetModelChanged => {
                // A pick can precede this notification. Apply only the current target's setup.
                if !Self::target_needs_bound(state) { return PrintOutcome::Unchanged; }
                self.select_bound(state);
                self.load_base_values(state);
                self.invalidate(state);
                return PrintOutcome::RestoredTarget;
            }
            PrintEvent::Catalog(c) => {
                if c.as_ref().is_some_and(|c| c.layout_revision != self.layout_revision) { return PrintOutcome::Unchanged; }
                self.invalidate(state);
                self.set_catalog(state, c.clone());
                self.twin_choices(state);
                match c {
                    Some(cat) => {
                        state.profiles.available = true;
                        state.profiles.note = String::new();
                        let virtual_selected = self.select_virtual(state);
                        if let Some(sel) = cat.selection.as_ref().filter(|_| !virtual_selected) {
                            state.settings.use_installed = true;
                            state.settings.machine = sel.machine.clone();
                            state.settings.plate = sel.plate.clone();
                            self.plate_picked = !sel.plate.is_empty();
                            state.settings.process = sel.process.clone();
                        } else if !virtual_selected && cat.installed {
                            state.profiles.note = "The installed profiles select no printer: pick one, or slice with Fab defaults.".into();
                        } else if !virtual_selected {
                            state.profiles.note = "No installed slicer profiles found: Fab defaults. Fab's built-in printers are under Installed profiles.".into();
                        }
                        if !virtual_selected { self.select_bound(state); }
                        // with only Fab's own presets, Fab defaults keep their lists
                        if cat.installed || state.settings.use_installed {
                            self.refresh_lists(state);
                        }
                    }
                    None => {
                        state.profiles.available = false;
                        state.profiles.note = "No installed slicer profiles found: Fab defaults.".into();
                    }
                }
                self.load_base_values(state);
                true
            }
            PrintEvent::ProfilesImported { summary, select, catalog } => {
                self.invalidate(state);
                if catalog.as_ref().is_some_and(|c| c.layout_revision == self.layout_revision) {
                    self.set_catalog(state, catalog.clone());
                    self.twin_choices(state);
                    state.profiles.available = true;
                }
                if let Some((machine, process, _)) = select.as_ref().filter(|_| self.linked_virtual(state).is_none()) {
                    state.settings.use_installed = true;
                    if !machine.is_empty() {
                        state.settings.machine = machine.clone();
                    }
                    if !process.is_empty() {
                        state.settings.process = process.clone();
                    }
                }
                self.select_bound(state);
                self.load_base_values(state);
                self.refresh_lists(state);
                state.profiles.note = summary.clone();
                true
            }
            PrintEvent::Progress { gen, progress, stage } => {
                if self.slice_gen != Some(*gen) || !matches!(state.status, SliceStatus::Running { .. }) {
                    return PrintOutcome::Unchanged;
                }
                // The board's job says what the print panel says.
                if let Some(job) = &self.slice_job {
                    job.stage(stage.clone(), None, Some(*progress as f32));
                }
                state.status = SliceStatus::Running { progress: *progress, stage: stage.clone() };
                true
            }
            PrintEvent::Running { revision, progress, stage } => {
                // the live slice's own, while no settle runs
                let live = self.slice_gen.is_none() && self.live.as_ref().and_then(|l| crate::live_slice::input_revision(&l.input)) == Some(*revision);
                live && self.running_at(state, *revision, *progress, stage)
            }
            PrintEvent::Trees(trees) => {
                state.trees = trees.clone();
                state.trees_given += 1;
                state.bump();
                true
            }
            PrintEvent::Streamed { gen, preview } => {
                if self.slice_gen != Some(*gen) || !matches!(state.status, SliceStatus::Running { .. }) {
                    return PrintOutcome::Unchanged;
                }
                state.stream_preview(preview.clone());
                true
            }
            PrintEvent::Sliced { gen, result, seconds } => {
                if self.slice_gen != Some(*gen) {
                    log!("fab slice: the answer for gen {gen} is not awaited (awaiting {:?}, status {:?})", self.slice_gen, state.status);
                    return PrintOutcome::Unchanged;
                }
                log!("fab slice: gen {gen} answered ({})", if result.is_ok() { "sliced" } else { "failed" });
                self.started = None;
                self.slice_gen = None;
                self.issues_gen = None;
                let job = self.slice_job.take();
                self.clear_export(state);
                match result {
                    Ok(s) => {
                        if let Some(job) = job {
                            job.done();
                        }
                        state.status = SliceStatus::Done { seconds: *seconds };
                        // The colours on job tools the slice prints nothing in (paint covers them all).
                        let printed = |name: &str| state.colors.tool_of(name).is_none_or(|(t, _)| s.settled.tools.contains(&(t as usize - 1)));
                        state.unprinted = state.colors.rows.iter().filter(|r| r.used && !printed(&r.name)).map(|r| r.name.clone()).collect();
                        state.set_preview(s.preview.clone());
                        state.print_check = Some(s.checked.as_ref().map(|c| format!("passed: first layer {:.2} mm, {} moves checked", c.facts.first_layer_z, c.facts.moves)).map_err(Clone::clone));
                        self.last = Some(s.clone());
                        self.issues_gen = Some(*gen);
                        if std::mem::take(&mut self.export_waits) {
                            self.export(state, None);
                        }
                    }
                    Err(e) => {
                        self.export_waits = false;
                        state.streamed = None;
                        state.settled = false;
                        state.stale = state.preview.is_some();
                        match job {
                            // The person stopped it: nothing failed.
                            Some(job) if job.is_cancelled() => {
                                job.cancelled();
                                state.status = SliceStatus::Idle;
                            }
                            job => {
                                if let Some(job) = job {
                                    self.retries.insert(job.id(), Retry::Slice);
                                    job.fail(e.clone(), true);
                                }
                                state.status = SliceStatus::Failed(e.clone());
                            }
                        }
                    }
                }
                true
            }
            PrintEvent::Issues { gen, report, done, total } => {
                if self.issues_gen != Some(*gen) || state.preview.is_none() || state.stale {
                    return PrintOutcome::Unchanged;
                }
                state.streamed = Some(fab::print::StreamedIssues::new(report.clone(), *done, *total));
                true
            }
            PrintEvent::Estimated { revision, preview, changes } => {
                let Some(live) = self.live.as_mut().filter(|l| l.revision == *revision && l.whole) else { return PrintOutcome::Unchanged };
                live.timed = true;
                state.time_preview(preview.clone());
                // Other heads for the colours, weighed in the background when any could move.
                let (choices, room) = self.head_choices.clone();
                if let Some(changes) = changes.clone().filter(|_| choices.iter().any(|c| c.len() > 1)) {
                    let (revision, tools) = (*revision, state.colors.tools.clone());
                    crate::live_slice::run_background("fab heads", move || {
                        let choice = choose_heads(&changes, &choices, &room);
                        Cx::post_action(PrintEvent::HeadsChosen { revision, tools, choice });
                    });
                }
                true
            }
            PrintEvent::Growing { revision, preview, taken } => {
                taken.store(true, Ordering::Release);
                // Only while the plate's whole preview has not come.
                if !self.live.as_ref().is_some_and(|l| l.revision == *revision && l.whole && !l.timed) {
                    return PrintOutcome::Unchanged;
                }
                state.grow_preview(preview.clone());
                true
            }
            PrintEvent::Totals { revision, totals } => {
                // Only while the plate's playing preview has not come: it brings its own.
                if !self.live.as_ref().is_some_and(|l| l.revision == *revision && l.whole && !l.timed) {
                    return PrintOutcome::Unchanged;
                }
                state.estimate = Some(*totals);
                state.bump();
                true
            }
            PrintEvent::HeadsChosen { revision, tools, choice } => {
                // Only for the plate still shown, as it was mapped then.
                self.live.as_ref().is_some_and(|l| l.revision == *revision) && take_heads(state, tools, choice)
            }
            #[cfg(test)]
            PrintEvent::JobFilesRemoved(_) => false,
            PrintEvent::ReleaseTestPackages => {
                for (id, result) in self.test_packages.take().into_iter().flatten() {
                    Cx::post_action(PrintEvent::Packaged { id, result });
                }
                false
            }
            PrintEvent::Packaged { id, result } => {
                let Some(at) = self.packaging.iter().position(|p| p.id == *id) else { return PrintOutcome::Unchanged };
                if let Some(held) = self.test_packages.as_mut().filter(|_| matches!(self.packaging[at].to, PackageFor::Printer(_))) {
                    held.push((*id, result.clone()));
                    return PrintOutcome::Unchanged;
                }
                let p = self.packaging.remove(at);
                if matches!(p.to, PackageFor::File(_)) {
                    if self.export_attempt != Some(*id) { return PrintOutcome::Unchanged; }
                    self.export_attempt = None;
                }
                // Cancelled by the person: said when it was pressed.
                if let PackageFor::Printer(send) = &p.to {
                    if p.stop.load(Ordering::Relaxed) || state.take_sending(&send.meta.id).is_none() {
                        if matches!(result, Packaged::Checked(_)) { remove_job_files(self.dirs.jobs.clone(), send.meta.id.clone()); }
                        return PrintOutcome::Unchanged;
                    }
                    if self.dispatch_entry(state, &send.ticket).is_err() {
                        state.print_blocked.set(&send.ticket.printer, Some(STALE_DISPATCH.into()));
                        if matches!(result, Packaged::Checked(_)) {
                            if let Some(i) = state.follow.jobs.position(&send.meta.id) {
                                state.follow.jobs.at_mut(i).state = JobState::Queued;
                                state.follow.changed(&send.meta.id);
                            }
                        } else {
                            state.follow.jobs.remove(&send.meta.id);
                        }
                        return PrintOutcome::completion(state, &send.ticket.printer);
                    }
                }
                match (result, &p.to) {
                    (Packaged::Written(path), PackageFor::File(_)) => state.export = ExportStatus::Written(path.clone()),
                    (Packaged::Failed(why), PackageFor::File(_)) => state.export = ExportStatus::Failed(why.clone()),
                    (Packaged::Stopped, PackageFor::File(_)) => state.export = ExportStatus::Idle,
                    (Packaged::Checked(_), PackageFor::Printer(send)) if send.queue => {
                        log!("fab print: {} queued", p.sliced.name);
                        if let Some(mut queued) = state.follow.job_of_mut(&send.meta.id) { queued.state = JobState::Queued; }
                        state.print_blocked.set(&send.ticket.printer, None);
                    }
                    (Packaged::Checked(job), PackageFor::Printer(send)) => match self.send_job(state, &send.ticket, job.clone(), &send.meta, send.options) {
                        Ok(()) => {
                            log!("fab print: {} handed to the printer link", p.sliced.name);
                            state.print_blocked.set(&send.ticket.printer, None);
                        }
                        Err(why) => {
                            log!("fab print: the package is made, the print is refused: {why}");
                            state.print_blocked.set(&send.ticket.printer, Some(why));
                            state.follow.jobs.remove(&send.meta.id);
                            remove_job_files(self.dirs.jobs.clone(), send.meta.id.clone());
                        }
                    },
                    (Packaged::Failed(why), PackageFor::Printer(send)) => {
                        log!("fab print: packaging failed: {why}");
                        state.print_blocked.set(&send.ticket.printer, Some(why.clone()));
                        state.follow.jobs.remove(&send.meta.id);
                    }
                    (Packaged::Stopped, PackageFor::Printer(send)) => {
                        log!("fab print: packaging stopped");
                        state.print_blocked.set(&send.ticket.printer, Some("Stopped while it was being prepared: nothing went to the printer.".into()));
                        state.follow.jobs.remove(&send.meta.id);
                    }
                    _ => {}
                }
                if let PackageFor::Printer(send) = &p.to {
                    return PrintOutcome::completion(state, &send.ticket.printer);
                }
                fab::print::follow::printer_changed(state, Cx::time_now());
                true
            }
            PrintEvent::JobsRead(saved) => {
                let (now, wall) = (Cx::time_now(), jobs::wall_now());
                state.follow.jobs_read = true;
                let read = saved.iter().filter(|(meta, _)| state.follow.jobs.position(&meta.id).is_none())
                    .map(|(meta, saved)| CommittedJob::restored(meta.clone(), saved.clone(), now, wall)).collect();
                state.follow.jobs.merge(read);
                if fab::diag::on() {
                    let read: Vec<String> = saved.iter().map(|(meta, s)| format!("{} {}{}", meta.id, s.state.label(), s.started.map_or(String::new(), |t| format!(" {:.0} s ago", wall - t)))).collect();
                    log!("fab jobs: {} read: {}", saved.len(), read.join(", "));
                }
                for entry in &self.fleet {
                    if &entry.id != state.shown_choice() {
                        fab::print::follow::recheck_report(state, &entry.id, now);
                    }
                }
                fab::print::follow::printer_changed(state, now);
                true
            }
            PrintEvent::JobPreview { id, result } => {
                let Some(mut job) = state.follow.job_of_mut(id) else { return PrintOutcome::Unchanged };
                job.loading = false;
                match result {
                    Ok(preview) => job.preview = Some(preview.clone()),
                    Err(why) => {
                        log!("fab jobs: {id} has no preview: {why}");
                        job.unreadable = Some(format!("Fab's copy of this job can't be read: {why}."));
                    }
                }
                drop(job);
                fab::print::follow::printer_changed(state, Cx::time_now());
                return PrintOutcome::JobPreview;
            }
            PrintEvent::JobChecked { id, attempt, ticket, options, result } => {
                let Some(at) = self.starting.iter().position(|(waiting, admitted)| waiting == id && admitted == attempt) else {
                    return PrintOutcome::Unchanged;
                };
                self.starting.remove(at);
                state.take_sending(id);
                let Some(meta) = state.follow.job_of(id).map(|j| j.meta.clone()) else { return PrintOutcome::Unchanged };
                let sent = match result {
                    Ok(job) => self.send_job(state, ticket, job.clone(), &meta, *options),
                    Err(why) => Err(self.dispatch_entry(state, ticket).err().unwrap_or(why).to_owned()),
                };
                match sent {
                    Ok(()) => log!("fab print: queued job {} handed to the printer link", meta.name),
                    Err(why) => {
                        log!("fab print: queued job {} refused: {why}", meta.name);
                        state.print_blocked.set(&ticket.printer, Some(why));
                        if let Some(mut job) = state.follow.job_of_mut(id) { job.state = JobState::Queued; }
                    }
                }
                return PrintOutcome::completion(state, &ticket.printer);
            }
        };
        if changed { PrintOutcome::Target } else { PrintOutcome::Unchanged }
    }

    /// Queue dirty job states and keep previews for the jobs being printed or shown.
    pub fn sync_jobs(&mut self, state: &mut PrintState) {
        if let Some(writer) = self.job_writer.as_ref().filter(|_| !state.follow.unsaved.is_empty()) {
            let (now, wall) = (Cx::time_now(), jobs::wall_now());
            let unsaved = std::mem::take(&mut state.follow.unsaved);
            let saves = unsaved.into_iter().filter_map(|id| state.follow.job_of(&id).filter(|j| j.state != JobState::Preparing).map(|j| (id, j.saved(now, wall)))).collect();
            writer.save(saves);
        }
        let f = &mut state.follow;
        let printing = f.job.as_ref().and_then(|j| j.id.as_deref()).and_then(|id| f.jobs.position(id));
        // The shown job keeps its preview in every workspace; only Monitor asks for one to be made.
        let shown = f.shown().and_then(|j| f.jobs.position(&j.meta.id));
        let make_shown = shown.filter(|i| f.monitor && Some(*i) != printing);
        // Clearing a preview may swap the last previewed id into its slot. Visit that last id first.
        for slot in (0..f.jobs.previewed().len()).rev() {
            let i = f.jobs.position(&f.jobs.previewed()[slot]).unwrap();
            if Some(i) != printing && Some(i) != shown && f.jobs[i].preview.is_some() {
                f.jobs.at_mut(i).preview = None;
            }
        }
        for i in printing.into_iter().chain(make_shown) {
            let mut job = f.jobs.at_mut(i);
            if job.preview.is_none() && !job.loading && job.unreadable.is_none() && job.state != JobState::Preparing {
                job.loading = true;
                let (id, meta, dir) = (job.meta.id.clone(), job.meta.clone(), self.dirs.jobs.clone());
                crate::live_slice::run_shown("fab job preview", move || {
                    let began = std::time::Instant::now();
                    let result = jobs::read_package(&dir, &id).map_err(|e| e.to_string()).and_then(|package| preview_of_package(&package, &meta));
                    if let Ok(pv) = &result {
                        fab::diag!("fab jobs: {id} preview from its package in {:.0} ms: {} layers (the job says {}), {} beads, {:.0} s (planned {:.0} s)", began.elapsed().as_secs_f64() * 1000.0, pv.max_layer() + 1, meta.layers, pv.beads.count(), pv.total, meta.planned);
                    }
                    Cx::post_action(PrintEvent::JobPreview { id, result });
                });
            }
        }
    }

    fn dispatch_entry(&self, state: &PrintState, ticket: &PrintTicket) -> Result<&Linked, &'static str> {
        self.linked(&ticket.printer).filter(|entry| entry.virtual_mode == ticket.virtual_printer
            && entry.epoch == ticket.epoch && state.printers.epoch_of(&ticket.printer) == Some(ticket.epoch))
            .ok_or(STALE_DISPATCH)
    }

    /// Hand the admitted job to the incarnation whose report the person confirmed.
    fn send_job(&self, state: &mut PrintState, ticket: &PrintTicket, job: fab_printer_link::safety::ValidatedJob, meta: &JobMeta, options: fab_printer_link::PrintOptions) -> Result<(), String> {
        let entry = self.dispatch_entry(state, ticket)?;
        let snapshot = state.printer_of(&ticket.printer).ok_or(STALE_DISPATCH)?;
        if !state.job_destination_matches_for(&ticket.printer, meta, snapshot) { return Err(WRONG_DESTINATION.into()); }
        if state.printers.handed(&ticket.printer).is_some() { return Err("A job is already on its way to the printer.".into()); }
        printer_can_start(snapshot, &options)?;
        trays_fit(snapshot, job.facts(), &meta.trays, &meta.used, &options)?;
        let link_send = snapshot.job_sends + 1;
        log!("fab print: {} goes to the printer link as its send {link_send}", meta.id);
        entry.link.send(fab_printer_link::Command::Print(fab_printer_link::PrintJob { job, trays: meta.trays.clone(), used: meta.used.clone(), options }));
        state.printers.hand_to(&ticket.printer, meta.id.clone(), link_send);
        if let Some(i) = state.follow.jobs.position(&meta.id) {
            let mut sent = state.follow.jobs.at_mut(i);
            sent.state = JobState::Sent;
            sent.restored = false;
            sent.link_send = link_send;
            drop(sent);
            state.follow.changed(&meta.id);
        }
        Ok(())
    }

    /// A person pressed Start on a queued job: its package is read back and checked against the
    /// installed profile on a worker, then it goes.
    fn start_job(&mut self, state: &mut PrintState, id: &str, ticket: &PrintTicket) -> Result<(), String> {
        if !fab_printer_link::printing_supported() { return Err(fab_printer_link::UNSUPPORTED_PRINTING.into()); }
        self.dispatch_entry(state, ticket)?;
        if state.sending_for(&ticket.printer).is_some() { return Err("A job is being prepared for the printer.".into()); }
        let meta = state.follow.job_of(id).filter(|j| j.state == JobState::Queued).map(|j| j.meta.clone()).ok_or("This job isn't queued any more.")?;
        let options = fab_printer_link::PrintOptions { flow_calibration: meta.flow_calibration, timelapse: meta.timelapse, plate_clear: true };
        let snapshot = state.printer_of(&ticket.printer).ok_or("The printer has not reported yet.")?;
        if !state.job_destination_matches_for(&ticket.printer, &meta, snapshot) { return Err(WRONG_DESTINATION.into()); }
        if state.printers.handed(&ticket.printer).is_some() { return Err("A job is already on its way to the printer.".into()); }
        printer_can_start(snapshot, &options)?;
        if !same_printer(&snapshot.model, &meta.printer_model) {
            return Err(format!("This job is for a {}, the linked printer is a {}.", meta.printer_model, snapshot.model.trim()));
        }
        let catalog = self.catalog.clone().ok_or("Fab is still reading the installed profiles: press Start again in a moment.")?;
        log!("fab print: queued job {} started", meta.name);
        state.sending.push(Sending { job: id.to_owned(), printer: ticket.printer.clone() });
        let ticket = ticket.clone();
        let attempt = self.next_attempt();
        self.starting.push((id.to_string(), attempt));
        let now = Cx::time_now();
        if let Some(mut job) = state.follow.job_of_mut(id) {
            job.state = JobState::Preparing;
            job.sent_at = now;
        }
        if ticket.printer == state.links.picked {
            state.follow.picked = None;
            state.follow.closed = false;
            state.follow.on = true;
        }
        state.print_blocked.set(&ticket.printer, None);
        let id = id.to_string();
        let dirs = self.dirs.clone();
        crate::live_slice::run_shown("fab job check", move || {
            let result = job_check(&catalog, &dirs.jobs, &id, &meta, &dirs.head_envelope);
            Cx::post_action(PrintEvent::JobChecked { id, attempt, ticket, options, result });
        });
        Ok(())
    }

    fn configured_title(saved: &Saved, config: &str) -> String {
        if saved.disconnected.contains(config) { format!("{config} (Virtual)") } else { config.to_string() }
    }

    fn rebuild_virtual_choices(&self, state: &mut PrintState) {
        let Some(saved) = &self.virtuals else { return };
        let choices = &mut state.links.choices;
        choices.retain(|(choice, _)| matches!(choice, PrinterChoice::Real(_)));
        for (choice, title) in choices.iter_mut() {
            if let PrinterChoice::Real(config) = choice {
                *title = Self::configured_title(saved, config);
            }
        }
        choices.extend(saved.printers.iter().filter(|p| p.configured_for.is_none() && available_virtual(p, self.catalog.as_deref()))
            .map(|p| (PrinterChoice::Virtual(p.name.clone()), p.picker_title())));
        choices.push((PrinterChoice::None, "No printer".into()));
    }

    fn twin_choices(&mut self, state: &mut PrintState) {
        state.links.twin_presets = self.catalog.iter().flat_map(|c| {
            c.entries.iter().filter(|e| e.kind == Kind::Machine && c.twins.contains_key(&e.name)).map(|e| e.name.clone())
        }).collect();
        // An import can replace a machine under its existing name.
        if let Some(saved) = self.virtuals.as_mut().filter(|s| s.printers.iter().any(|p| p.source != VirtualSource::Generated)) {
            if restore_twins(Arc::make_mut(saved), self.catalog.as_deref()) {
                log!("fab: skipped a virtual twin without a supported filament machine preset");
            }
        }
        // Previously picked twins keep running in the background while their preset exists.
        let mut missing = Vec::new();
        for entry in self.fleet.iter().filter(|e| e.virtual_mode) {
            let record = self.virtuals.as_ref().and_then(|s| Self::virtual_record(s, &entry.id));
            if let Some(twin) = record.filter(|p| available_virtual(p, self.catalog.as_deref())) {
                if twin.source != VirtualSource::Generated {
                    #[cfg(not(target_arch = "wasm32"))]
                    if let Some(setup) = setup_of(twin, self.catalog.as_deref()) { entry.link.set_virtual(setup); }
                }
            } else { missing.push(entry.id.clone()); }
        }
        for id in missing {
            self.retire_link(state, &id, false);
            if id != state.links.picked { self.pending_twins.push(id); }
        }
        for id in std::mem::take(&mut self.pending_twins) {
            // The picked twin is restored below with its settings. A catalogue arrival can
            // restore only a virtual worker, even if the user switched modes in the meantime.
            if id == state.links.picked || !self.virtual_mode(&id) || self.linked(&id).is_some() { continue; }
            if let Ok(link) = self.construct_link(&id) { self.install(state, &id, link, true); }
            else { self.pending_twins.push(id); }
        }
        self.rebuild_virtual_choices(state);
        if let PrinterChoice::Real(_) = &state.links.picked {
            if !self.virtual_mode(&state.links.picked) { return; }
            if !self.linked(&state.links.picked).is_some_and(|entry| entry.virtual_mode) || self.linked_virtual(state).is_none() {
                self.link_printer(state, &state.links.picked.clone());
                return;
            }
        } else if state.links.picked == PrinterChoice::None { return; }
        if self.linked_virtual(state).is_none() { self.link_printer(state, &PrinterChoice::None); }
    }

    fn make_twin(&mut self, state: &mut PrintState, source: &PrinterChoice, preset: &str) -> Option<PrinterChoice> {
        let template = self.catalog.as_ref()?.twins.get(preset)?;
        let saved = self.virtuals.as_mut()?;
        let mut twin = template.printer.clone();
        if let VirtualSource::Twin { source: origin, .. } = &mut twin.source { *origin = source.id(); }
        if let Some(existing) = saved.printers.iter().find(|p| p.configured_for.is_none() && p.source == twin.source) {
            return Some(PrinterChoice::Virtual(existing.name.clone()));
        }
        twin.name = twin_name(saved);
        let source_title = match source {
            PrinterChoice::Real(config) => Some(Self::configured_title(saved, config)),
            PrinterChoice::Virtual(_) => Self::virtual_record(saved, source).map(VirtualPrinter::picker_title),
            PrinterChoice::None => None,
        };
        if let Some(title) = source_title { twin.title = format!("{preset} (virtual of {title})"); }
        while saved.printers.iter().any(|p| p.configured_for.is_none() && p.title == twin.title) {
            twin.title = format!("{} ({})", twin.title, twin.name);
        }
        if *source != PrinterChoice::None {
            if let Some(text) = self.loadouts.get(&loadout_file(source)) { seed_retained(&mut twin, text); }
        }
        let pick = PrinterChoice::Virtual(twin.name.clone());
        Arc::make_mut(saved).printers.push(twin);
        self.rebuild_virtual_choices(state);
        Some(pick)
    }

    /// The saved printer the card controls.
    fn linked_virtual(&self, state: &PrintState) -> Option<&VirtualPrinter> {
        self.virtual_for(&state.links.picked)
    }

    fn virtual_for(&self, choice: &PrinterChoice) -> Option<&VirtualPrinter> {
        let saved = self.virtuals.as_ref()?;
        if !self.linked(choice).is_some_and(|entry| entry.virtual_mode) { return None; }
        Self::virtual_record(saved, choice).filter(|p| available_virtual(p, self.catalog.as_deref()))
    }

    fn virtual_record<'a>(saved: &'a Saved, id: &PrinterChoice) -> Option<&'a VirtualPrinter> {
        match id {
            PrinterChoice::Virtual(name) => saved.printers.iter().find(|p| p.configured_for.is_none() && &p.name == name),
            PrinterChoice::Real(config) => saved.twin_for(config),
            PrinterChoice::None => None,
        }
    }

    /// Use the machine and process that describe the linked layout. Leave a picked plate alone.
    fn select_virtual(&self, state: &mut PrintState) -> bool {
        let Some(vp) = self.linked_virtual(state) else { return false };
        state.settings.machine = vp.machine_preset_name();
        state.settings.use_installed = true;
        if vp.source == VirtualSource::Generated {
            state.settings.process = virtual_printer::PROCESS.into();
        } else {
            self.select_process(state);
        }
        true
    }

    fn target_needs_bound(state: &PrintState) -> bool {
        state.settings.use_installed && matches!(state.links.picked, PrinterChoice::Real(_)) && !state.links.disconnected
            && state.printers.binding(&state.links.picked).and_then(|b| b.machine()).is_some_and(|p| p.geometry.name != state.settings.machine)
    }

    fn select_bound(&self, state: &mut PrintState) -> bool {
        if !state.settings.use_installed { return false; }
        let Some(machine) = state.printers.binding(&state.links.picked).and_then(|b| b.machine()) else { return false };
        state.settings.machine.clone_from(&machine.geometry.name);
        self.select_process(state);
        true
    }

    fn select_process(&self, state: &mut PrintState) {
        self.refresh_lists(state);
        let fits = &state.profiles.processes;
        if !fits.contains(&state.settings.process) {
            state.settings.process = self.catalog.as_ref().and_then(|c| c.selection.as_ref())
                .map(|s| &s.process).filter(|p| fits.contains(*p))
                .or_else(|| fits.iter().find(|p| p.contains("0.20"))).or(fits.first()).cloned().unwrap_or_default();
        }
    }

    fn switch_mode(&mut self, state: &mut PrintState, config: &str, disconnected: bool) -> Result<bool, &'static str> {
        let pick = PrinterChoice::Real(config.into());
        if state.links.picked != pick { return Err("The selected printer changed."); }
        let saved = self.virtuals.as_deref().ok_or("Fab has not read the saved printer modes yet.")?;
        if saved.disconnected.contains(config) == disconnected { return Ok(false); }
        // Sending covers active packages and queued rechecks. A cancelled package may still be unwinding.
        if state.sending_for(&pick).is_some() || self.packaging.iter().any(|p| matches!(&p.to, PackageFor::Printer(s) if s.ticket.printer == pick)) {
            return Err("A job is being prepared for this printer. Wait before switching modes.");
        }
        if !virtual_printer::valid_config(config) { return Err("Invalid printer choice."); }
        if disconnected {
            if let Some(twin) = saved.twin_for(config) {
                if !available_virtual(twin, self.catalog.as_deref()) { return Err("The saved twin's machine preset is unavailable."); }
            } else {
                let preset = state.printers.binding(&pick).and_then(|b| b.machine()).map_or(&state.settings.machine, |p| &p.geometry.name);
                let template = self.catalog.as_ref().and_then(|c| c.twins.get(preset))
                    .ok_or("Select a filament machine preset before switching to Virtual.")?;
                let mut twin = template.printer.clone();
                twin.configured_for = Some(config.into());
                if let VirtualSource::Twin { source, .. } = &mut twin.source { *source = pick.id(); }
                twin.name = twin_name(saved);
                let layout = colours::layout(state.printer_of(&pick).map(|p| (p.name.as_str(), &*p.state)), None, &self.offline(), &|_| None);
                if layout.live { seed_layout(&mut twin, &layout); }
                else if let Some(text) = self.loadouts.get(&loadout_file(&pick)) { seed_retained(&mut twin, text); }
                Arc::make_mut(self.virtuals.as_mut().unwrap()).printers.push(twin);
            }
        }
        let saved = Arc::make_mut(self.virtuals.as_mut().unwrap());
        if disconnected { saved.disconnected.insert(config.into()); } else { saved.disconnected.remove(config); }
        saved.picked = pick.id();
        self.rebuild_virtual_choices(state);
        let linked = self.link_printer(state, &pick);
        self.save_virtual(false);
        Ok(linked)
    }

    fn virtual_mode(&self, choice: &PrinterChoice) -> bool {
        match choice {
            PrinterChoice::Virtual(_) => true,
            PrinterChoice::Real(name) => self.virtuals.as_ref().is_some_and(|s| s.disconnected.contains(name)),
            PrinterChoice::None => false,
        }
    }

    fn construct_link(&self, choice: &PrinterChoice) -> Result<fab_printer_link::PrinterLink, &'static str> {
        let saved = self.virtuals.as_ref().ok_or("Fab has not read the saved printer modes yet.")?;
        if let PrinterChoice::Real(name) = choice {
            if !virtual_printer::valid_config(name) { return Err("Invalid printer choice."); }
            if !saved.disconnected.contains(name) { return Ok(self.real_link(name)); }
        }
        let record = Self::virtual_record(saved, choice).ok_or("The virtual printer has no saved layout.")?;
        let setup = setup_of(record, self.catalog.as_deref()).ok_or("The virtual printer's filament machine preset is unavailable.")?;
        #[cfg(not(target_arch = "wasm32"))]
        { Ok(fab_printer_link::PrinterLink::virtual_printer(setup)) }
        #[cfg(target_arch = "wasm32")]
        { let _ = setup; Err("Virtual printing is unavailable on this platform.") }
    }

    fn real_link(&self, name: &str) -> fab_printer_link::PrinterLink {
        #[cfg(test)]
        if let Some(start) = &self.real_constructor { return start(name); }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = self.simulator.as_ref().filter(|_| name == SIMULATED_PRINTER) {
            return fab_printer_link::PrinterLink::simulate(path.clone());
        }
        fab_printer_link::PrinterLink::start(name)
    }

    fn linked(&self, id: &PrinterChoice) -> Option<&Linked> {
        self.fleet.iter().find(|entry| &entry.id == id)
    }

    fn control_entry(&self, dest: &ControlDestination) -> Option<&Linked> {
        let ControlDestination::Filament { choice, virtual_printer, epoch, .. } = dest else { return None };
        self.linked(choice).filter(|entry| entry.virtual_mode == *virtual_printer && entry.epoch == *epoch)
    }

    fn install(&mut self, state: &mut PrintState, id: &PrinterChoice, link: fab_printer_link::PrinterLink, virtual_mode: bool) {
        self.fleet.retain(|entry| &entry.id != id);
        self.installed_epoch += 1;
        state.printers.install(id, self.installed_epoch, virtual_mode);
        let entry = Linked { id: id.clone(), link, virtual_mode, epoch: self.installed_epoch, watched: None };
        entry.refresh_binding(state, self.catalog.as_deref(), self.virtuals.as_deref());
        self.fleet.push(entry);
    }

    fn retire_link(&mut self, state: &mut PrintState, id: &PrinterChoice, to_connected: bool) {
        let Some(i) = self.fleet.iter().position(|entry| &entry.id == id) else { return };
        let stopped = self.fleet.remove(i).virtual_mode.then_some(if to_connected {
            "The virtual print stopped when the printer switched back to Connected."
        } else {
            "The virtual print stopped when its printer was unlinked."
        });
        fab::print::follow::unlink_printer(state, id, stopped, Cx::time_now());
        if id == state.shown_choice() { self.update_camera(state); }
    }

    /// Install only this printer, in its saved mode, without changing the target.
    fn ensure_link(&mut self, state: &mut PrintState, id: &PrinterChoice) -> Result<(), &'static str> {
        let virtual_mode = self.virtual_mode(id);
        if *id == PrinterChoice::None || self.linked(id).is_some_and(|e| e.virtual_mode == virtual_mode) { return Ok(()); }
        match self.construct_link(id) {
            Ok(link) => {
                self.retire_link(state, id, !virtual_mode);
                self.install(state, id, link, virtual_mode);
                self.pending_twins.retain(|pending| pending != id);
                Ok(())
            }
            Err(why) => {
                if virtual_mode && matches!(id, PrinterChoice::Real(_)) {
                    self.retire_link(state, id, false);
                    if !self.pending_twins.contains(id) { self.pending_twins.push(id.clone()); }
                }
                Err(why)
            }
        }
    }

    fn update_camera(&self, state: &mut PrintState) {
        let shown = state.shown_choice().clone();
        let held_real = self.linked(&shown).is_some_and(|e| !e.virtual_mode);
        state.camera.update_source(&shown, held_real, state.printers.get(&shown).map(Arc::as_ref));
    }

    /// Select a target. Its worker and the old target's worker can both survive the pick.
    fn link_printer(&mut self, state: &mut PrintState, choice: &PrinterChoice) -> bool {
        let previous = state.links.picked.clone();
        let was_virtual = matches!(previous, PrinterChoice::Virtual(_));
        let virtual_mode = self.virtual_mode(choice);
        let unavailable = self.ensure_link(state, choice).err();
        if let Some(why) = unavailable {
            if !(virtual_mode && matches!(choice, PrinterChoice::Real(_))) {
                state.links.note = why.into();
                state.bump();
                return false;
            }
        }
        state.print_options.plate_clear = false;
        state.confirm_print = None;
        state.confirm_stop = None;
        state.follow.confirm_start = None;
        state.head_moves.clear();
        self.pending_send = None;
        state.links.picked = choice.clone();
        if &previous != choice {
            state.shown = None;
            if let Some(snapshot) = state.printer_of(&previous) {
                if let Some(entry) = self.fleet.iter_mut().find(|e| e.id == previous) {
                    entry.bind_heads(state, &snapshot.model);
                    entry.keep_background_loadout(state, snapshot, &mut self.loadouts, self.profiles_worker.as_ref());
                }
            }
        }
        self.select_loadout(state);
        state.links.title = state.links.choices.iter().find(|(p, _)| p == choice).map(|(_, title)| title.clone()).unwrap_or_default();
        state.links.disconnected = virtual_mode && matches!(choice, PrinterChoice::Real(_));
        state.links.note = unavailable.unwrap_or_default().into();
        state.links.layout = self.linked_virtual(state).filter(|p| p.source == VirtualSource::Generated).map(virtual_controls);
        self.update_camera(state);
        fab::print::follow::printer_changed(state, Cx::time_now());
        if unavailable.is_some() { state.bump(); return false; }
        if self.select_virtual(state) {
            // A job without mapped parts still needs a filament for its base values.
            let preset = if self.linked_virtual(state).is_some_and(|p| p.source == VirtualSource::Generated) {
                virtual_printer::filament_preset("PLA")
            } else {
                state.profiles.filaments.first().cloned().unwrap_or_default()
            };
            state.settings.materials = vec![JobMaterial { preset, color: [1.0; 4], nozzle: 0, tray: None, dedicated: false }];
            self.refresh_lists(state);
            self.load_base_values(state);
        } else if was_virtual {
            state.settings = defaults_settings();
            self.plate_picked = false;
            if let Some(catalog) = self.catalog.clone() {
                self.event(state, &PrintEvent::Catalog(Some(catalog)));
            } else { self.load_base_values(state); }
        } else if self.select_bound(state) {
            self.load_base_values(state);
        }
        self.tell_printer_heads(state);
        true
    }

    /// Keep writes in edit order, including a catalogue rebuild after changing feed paths.
    fn save_virtual(&self, rebuild: bool) {
        if let (Some(worker), Some(saved)) = (&self.profiles_worker, &self.virtuals) {
            worker.update(|w| {
                if rebuild { w.rebuild = Some(self.layout_revision); }
                w.saved.replace(saved.clone())
            });
        }
    }

    /// Publish a slot or layout edit to the same report path as a physical printer.
    fn update_virtual(&mut self, state: &mut PrintState, choice: &PrinterChoice, vp: VirtualPrinter, rebuild: bool) {
        let Some(saved) = self.virtuals.as_mut() else { return };
        let Some(stored) = Arc::make_mut(saved).printers.iter_mut().find(|p| match choice {
            PrinterChoice::Virtual(name) => p.configured_for.is_none() && &p.name == name,
            PrinterChoice::Real(name) => p.configured_for.as_ref() == Some(name),
            PrinterChoice::None => false,
        }) else { return };
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(link), Some(setup)) = (self.fleet.iter().find(|entry| &entry.id == choice).map(|entry| &entry.link), setup_of(&vp, self.catalog.as_deref())) { link.set_virtual(setup); }
        if &state.links.picked == choice {
            state.links.layout = (vp.source == VirtualSource::Generated).then(|| virtual_controls(&vp));
            state.links.note.clear();
        }
        *stored = vp;
        if rebuild {
            self.layout_revision += 1;
            self.set_catalog(state, None);
            self.select_virtual(state);
            self.machine = Err(MachineError::UpdatingVirtualLayout);
        }
        self.save_virtual(rebuild);
    }

    /// The settings half of the Print editor's actions (playback is
    /// `fab::print::apply`). Returns true when the view changed.
    pub fn action(&mut self, state: &mut PrintState, action: &PrintAction, plate: Option<&Arc<Evaluated>>) -> bool {
        if matches!(action, PrintAction::AskPrint(false)) || matches!(action, PrintAction::AskStop(dest, true) if dest.matches(state)) {
            self.pending_send = None;
            if self.reask == Some(false) {
                self.reask = None;
            }
        }
        match action {
            PrintAction::ShowPrinter(choice) => {
                state.shown = choice.as_ref().filter(|p| *p != &state.links.picked).cloned();
                self.update_camera(state);
                fab::print::follow::printer_changed(state, Cx::time_now());
                return false;
            }
            PrintAction::Slice => return self.slice(state, plate),
            PrintAction::Export => return self.export(state, plate),
            // A press while the asked slice runs waits for it; anything else slices now.
            PrintAction::AskPrint(true) if self.calibration_waiting(state) => {
                self.reask.get_or_insert(false);
                return true;
            }
            PrintAction::AskPrint(true) if !state.can_send() => {
                if self.slice_gen.is_some() && matches!(state.status, SliceStatus::Running { .. }) {
                    log!("fab print: Print pressed, the slice is on its way");
                    return false;
                }
                log!("fab print: Print pressed, slicing first");
                return self.slice(state, plate);
            }
            PrintAction::AskPrint(true) => {
                log!("fab print: Print pressed, the slice is ready");
                return false;
            }
            PrintAction::StartJob { id, ticket } => {
                let result = if state.follow.confirm_start.as_ref() == Some(id) { self.start_job(state, id, ticket) } else { Err(STALE_DISPATCH.into()) };
                if let Err(why) = result {
                    log!("fab print: queued job refused: {why}");
                    state.print_blocked.set(&ticket.printer, Some(why));
                }
                return false;
            }
            PrintAction::RemoveJob(id) => {
                if state.follow.job_of(id).is_some_and(|j| j.state == JobState::Queued) {
                    state.follow.jobs.remove(id);
                    if state.follow.picked.as_ref() == Some(id) { state.follow.picked = None; }
                    remove_job_files(self.dirs.jobs.clone(), id.clone());
                }
                return false;
            }
            PrintAction::CancelSend(id) => {
                let Some(send) = state.take_sending(id) else { return false };
                for package in &self.packaging {
                    if matches!(&package.to, PackageFor::Printer(s) if s.meta.id == *id) {
                        package.stop.store(true, Ordering::Relaxed);
                    }
                }
                if let Some(at) = self.starting.iter().position(|(job, _)| job == id) {
                    self.starting.remove(at);
                    if let Some(mut job) = state.follow.job_of_mut(id) { job.state = JobState::Queued; }
                } else if state.follow.jobs.get(id).is_some_and(|job| job.state == JobState::Preparing) {
                    state.follow.jobs.remove(id);
                }
                state.print_blocked.set(&send.printer, Some("Cancelled: nothing went to the printer.".into()));
                return false;
            }
            PrintAction::UseInstalled(_) if self.linked_virtual(state).is_some_and(|p| p.source != VirtualSource::Generated) => return false,
            PrintAction::UseInstalled(on) => {
                let on = *on && self.catalog.is_some();
                if on == state.settings.use_installed {
                    return false;
                }
                if on {
                    let sel = self.catalog.as_ref().and_then(|c| c.selection.clone()).unwrap_or_default();
                    state.settings.use_installed = true;
                    state.settings.machine = sel.machine.clone();
                    state.settings.plate = sel.plate.clone();
                    self.plate_picked = !sel.plate.is_empty();
                    state.settings.process = sel.process.clone();
                    self.select_bound(state);
                    self.load_base_values(state);
                    self.refresh_lists(state);
                } else {
                    let materials = std::mem::take(&mut state.settings.materials);
                    state.settings = defaults_settings();
                    state.settings.materials = materials;
                    self.plate_picked = false;
                    self.load_base_values(state);
                    state.profiles.machines = vec![DEFAULT_MACHINE.into()];
                    state.profiles.processes = vec![DEFAULT_PROCESS.into()];
                    state.profiles.filaments = vec![DEFAULT_FILAMENT.into()];
                }
            }
            PrintAction::SetProcess(n) => {
                state.settings.process = n.clone();
                self.load_base_values(state);
            }
            PrintAction::SetPlate(n) => {
                state.settings.plate = n.clone();
                self.plate_picked = true;
                self.load_base_values(state);
            }
            PrintAction::SendToPrinter { ticket, preview } => {
                if !matches!(&state.confirm_print, Some(PrintConfirm::Filament(card)) if card == ticket) || !self.ticket_current(state, ticket) {
                    state.print_blocked.set(&state.links.picked, Some(STALE_TICKET.into()));
                    return false;
                }
                if self.calibration_waiting(state) {
                    if !self.settled_slice_reusable(state) || !state.preview.as_ref().is_some_and(|p| p.id == *preview) {
                        self.pending_send = None;
                        state.confirm_print = None;
                        state.print_options.plate_clear = false;
                        let why = if self.settled_slice_reusable(state) { STALE_PREVIEW } else { SLICE_NOT_READY };
                        state.print_blocked.set(&state.links.picked, Some(why.into()));
                        state.follow.closed = false;
                    } else {
                        self.pending_send = Some(PendingSend { ticket: ticket.clone(), preview: *preview });
                        state.print_blocked.set(&state.links.picked, None);
                    }
                    return false;
                }
                self.pending_send = None;
                if let Some(err) = self.calibration_failure(state, plate) {
                    state.print_blocked.set(&state.links.picked, Some(err));
                    state.follow.closed = false;
                    return false;
                }
                self.admit_send_to_printer(state, ticket, *preview, state.print_options, plate);
                return false;
            }
            PrintAction::SetMachine(owner, _) | PrintAction::EditTray(owner, ..) | PrintAction::VirtualLayout { owner, .. } |
            PrintAction::ResetVirtual(owner, _) | PrintAction::MakeTwin(owner, _) |
            PrintAction::LinkPrinter(owner, _) | PrintAction::PrinterMode(owner, _) if !owner.matches(state) => {
                let why = "The printer changed since this edit was opened. Nothing was changed.";
                if owner.scope == PrinterScope::Target || owner.choice == state.links.picked { state.links.note = why.into(); }
                else { log!("fab: {why}"); }
                state.bump();
                return false;
            }
            PrintAction::SetMachine(owner, preset) => {
                if self.virtual_mode(&owner.choice) && self.virtual_for(&owner.choice).is_none_or(|p| p.source != VirtualSource::Generated) {
                    return false;
                }
                if let PrinterChoice::Real(_) = &owner.choice {
                    let Some(saved) = self.virtuals.as_mut() else { return false };
                    let id = owner.choice.id().unwrap();
                    if preset.as_deref().is_some_and(|n| !virtual_printer::valid_config(n)) { return false; }
                    if saved.bindings.get(&id) == preset.as_ref() { return false; }
                    let saved = Arc::make_mut(saved);
                    match preset {
                        Some(name) => { saved.bindings.insert(id, name.clone()); }
                        None => { saved.bindings.remove(&id); }
                    }
                    self.save_virtual(false);
                    if let Some(entry) = self.fleet.iter_mut().find(|e| e.id == owner.choice) {
                        entry.refresh_binding(state, self.catalog.as_deref(), self.virtuals.as_deref());
                        if let Some(snapshot) = state.printer_of(&owner.choice) {
                            entry.bind_heads(state, &snapshot.model);
                            if owner.choice != state.links.picked {
                                entry.keep_background_loadout(state, snapshot, &mut self.loadouts, self.profiles_worker.as_ref());
                            }
                        }
                    }
                    if owner.choice != state.links.picked || !self.select_bound(state) { return false; }
                } else {
                    if owner.choice != state.links.picked { return false; }
                    let Some(name) = preset else { return false };
                    state.settings.machine.clone_from(name);
                    self.select_process(state);
                }
                self.load_base_values(state);
            }
            PrintAction::PrinterMode(owner, disconnected) => {
                let PrinterChoice::Real(config) = &owner.choice else { return false };
                match self.switch_mode(state, config, *disconnected) {
                    Ok(true) => {}
                    Ok(false) => return false,
                    Err(why) => { state.links.note = why.into(); state.bump(); return false; }
                }
            }
            PrintAction::MakeTwin(owner, preset) => {
                let Some(pick) = self.make_twin(state, &owner.choice, preset) else { return false };
                return self.action(state, &PrintAction::LinkPrinter(owner.clone(), pick), plate);
            }
            PrintAction::LinkPrinter(_, pick) => {
                let wants_link = *pick != PrinterChoice::None;
                let switching = state.links.picked != *pick;
                let was_disconnected = state.links.disconnected;
                let changed = switching || self.linked(&state.links.picked).is_some_and(|entry| entry.virtual_mode) != self.virtual_mode(pick) || self.linked(&state.links.picked).is_some() != wants_link;
                if changed && !self.link_printer(state, pick) {
                    // A configured Virtual printer stays picked even when its preset is missing.
                    if state.links.picked == *pick && (switching || was_disconnected != state.links.disconnected) {
                        self.invalidate(state);
                        return true;
                    }
                    return false;
                }
                // A space is outside the real configuration filename alphabet.
                let picked = pick.id().unwrap_or_else(|| "printer:No printer".into());
                if let Some(saved) = self.virtuals.as_mut().filter(|s| s.picked.as_ref() != Some(&picked)) {
                    Arc::make_mut(saved).picked = Some(picked);
                    self.save_virtual(false);
                }
                if !changed { return false; }
            }
            PrintAction::VirtualLayout { owner, kind, heads, trays, tpu } => {
                let Some(vp) = self.virtual_for(&owner.choice) else { return false };
                match vp.layout(*kind, *heads, *trays, *tpu) {
                    Ok(layout) => self.update_virtual(state, &owner.choice, layout, true),
                    Err(why) => { state.links.note = why; state.bump(); return false; }
                }
            }
            PrintAction::ResetVirtual(owner, name) => {
                let Some(vp) = self.virtual_for(&owner.choice) else { return false };
                if vp.source != VirtualSource::Generated { return false; }
                let Some(preset) = self.factory.iter().find(|p| &p.name == name) else { return false };
                let layout = VirtualPrinter { name: vp.name.clone(), title: vp.title.clone(), ..preset.clone() };
                self.update_virtual(state, &owner.choice, layout, true);
            }
            PrintAction::EditTray(owner, pos, edit) if self.virtual_for(&owner.choice).is_some() => {
                let mut vp = self.virtual_for(&owner.choice).unwrap().clone();
                let label = pos.tray_text();
                let Some(slot) = vp.slots.iter_mut().find(|s| s.head == pos.head && s.tray == label) else { return false };
                match edit {
                    colours::TrayEdit::Material(m) => slot.material = Some(m.clone()),
                    colours::TrayEdit::Colour(c) => {
                        slot.colour = Some(srgb(*c));
                        slot.material.get_or_insert_with(|| "PLA".into());
                    }
                    colours::TrayEdit::Empty => { slot.material = None; slot.colour = None; }
                }
                self.update_virtual(state, &owner.choice, vp, false);
                return false;
            }
            PrintAction::EditTray(owner, pos, edit) => {
                // A reporting printer's trays are its reports.
                if owner.scope != PrinterScope::Target || state.colors.layout.live {
                    return false;
                }
                let mut l = self.loadout.clone().unwrap_or_else(|| colours::layout(None, None, &self.offline(), &|_| None));
                if !colours::edit_tray(&mut l, *pos, edit) {
                    return false;
                }
                self.keep_loadout(&owner.choice, l, None);
            }
            PrintAction::SetVirtualSpeed(dest, speed) => {
                if let Some(entry) = self.control_entry(dest).filter(|entry| entry.virtual_mode && dest.matches(state)) {
                    entry.link.set_virtual_speed(*speed);
                } else {
                    log!("fab: ignored a printer speed whose destination changed");
                }
                return false;
            }
            PrintAction::PrinterControl(dest, control) => {
                if let Some(entry) = self.control_entry(dest) {
                    send_filament_control(state, dest, *control, |command| entry.link.send(command));
                } else {
                    log!("fab: ignored a printer control whose destination changed");
                }
                return false;
            }
            _ => return false,
        }
        self.invalidate(state);
        true
    }

    fn invalidate(&mut self, state: &mut PrintState) {
        if let Some(held) = self.pending_send.take() {
            if held.ticket.printer == state.links.picked && state.confirm_print.is_some() {
                state.print_blocked.set(&state.links.picked, Some(STALE_PREVIEW.into()));
                state.follow.closed = false;
                self.reask.get_or_insert(false);
            }
        }
        // a settled slice still awaited (`started` is set from its start to its answer)
        if self.slice_gen.is_some() && self.started.is_some() {
            self.reask = Some(self.export_waits || self.reask == Some(true));
        }
        self.clear_export(state);
        if self.reask == Some(true) { state.export = ExportStatus::Exporting; }
        self.slice_gen = None;
        self.issues_gen = None;
        self.export_waits = false;
        self.live = None;
        self.live_key = None;
        self.started = None;
        state.settled = false;
        // No answer is awaited any more: the slice's job is over.
        if let Some(job) = self.slice_job.take() {
            job.cancelled();
        }
        if let Some(job) = self.live_job.take() {
            job.cancelled();
        }
        self.running = None;
        state.estimate = None;
        state.growing = None;
        state.stale = state.preview.is_some();
        state.stale_parts = None;
        if matches!(state.status, SliceStatus::Running { .. }) { state.status = SliceStatus::Idle; }
    }

    fn refresh_lists(&self, state: &mut PrintState) {
        self.refresh_plates(state);
        let Some(cat) = &self.catalog else { return };
        let machine = state.settings.machine.clone();
        let names = |kind: Kind, compat: bool| -> Vec<String> {
            cat
                .entries
                .iter()
                .filter(|e| e.kind == kind && (!compat || e.user || e.compat.is_empty() || e.compat.iter().any(|c| *c == machine)))
                .map(|e| e.name.clone())
                .collect()
        };
        state.profiles.machines = names(Kind::Machine, false);
        state.profiles.processes = names(Kind::Process, true);
        let mut fil = names(Kind::Filament, true);
        // The filaments selected in the installed app lead the list.
        if let Some(sel) = &cat.selection {
            for f in sel.filaments.iter().rev() {
                if let Some(i) = fil.iter().position(|x| x == f) {
                    let n = fil.remove(i);
                    fil.insert(0, n);
                }
            }
        }
        state.profiles.filaments = fil;
    }

    /// The plates every job material has a bed temperature for; a plate nobody picked
    /// follows them and the printer ([`default_plate`]).
    fn refresh_plates(&self, state: &mut PrintState) {
        state.profiles.plates = if state.settings.use_installed {
            match &self.catalog {
                Some(cat) => {
                    let filaments: Option<Vec<&Entry>> = state.settings.materials.iter()
                        .map(|m| cat.entries.iter().find(|e| e.kind == Kind::Filament && e.name == m.preset)).collect();
                    PLATES.iter().filter(|(name, _)| filaments.as_ref().is_some_and(|fs| fs.iter().all(|f| f.plates.iter().any(|p| p.as_str() == *name))))
                        .map(|(name, _)| name.to_string()).collect()
                }
                None => Vec::new(),
            }
        } else {
            PLATES.iter().map(|(name, _)| name.to_string()).collect()
        };
        if !self.plate_picked {
            state.settings.plate = default_plate(&state.profiles.plates, &self.printer_plate);
        }
    }

    /// Check the current plate for admission. Dispatch later checks this job's own report and trays.
    fn settled_slice_reusable(&self, state: &PrintState) -> bool {
        state.preview.is_some() && !state.stale && state.settled && !matches!(state.status, SliceStatus::Running { .. })
            && self.last.as_ref().is_some_and(|s| state.preview.as_ref().is_some_and(|p| p.id == s.preview.id))
    }

    fn admit_send_to_printer(&mut self, state: &mut PrintState, ticket: &PrintTicket, preview: u64, options: fab_printer_link::PrintOptions, plate: Option<&Arc<Evaluated>>) {
        // Its package is made now; it goes to the printer when made and checked. A bond
        // whose bends are known not to measure refuses it at once.
        let mechs = plate.map_or(&[][..], |ev| &ev.mech[..]);
        match self.send_checks(state, &options).and_then(|s| {
            if s.preview.id != preview { return Err(STALE_PREVIEW.into()); }
            bends_refusal(mechs, false).map_or_else(|| Ok(s.clone()), Err)
        }) {
            Ok(sliced) => {
                let queue = state.printer_busy();
                log!("fab print: Start print pressed, {} {}", if queue { "queueing" } else { "packaging" }, sliced.name);
                // Monitor shows this very slice from now on, and follows it.
                let meta = Arc::new(job_meta(&sliced, &ticket.printer, state.target_printer().map(Arc::as_ref), &options, state.accepted_errors()));
                state.sending.push(Sending { job: meta.id.clone(), printer: ticket.printer.clone() });
                if !meta.accepted.is_empty() {
                    log!("fab print: printed anyway: {}", jobs::accepted_line(&meta.accepted));
                }
                state.follow.jobs.insert_newest(CommittedJob { meta: meta.clone(), preview: Some(sliced.preview.clone()), sent_at: Cx::time_now(), ..Default::default() });
                state.follow.picked = None;
                state.follow.closed = false;
                state.follow.on = true;
                self.package(sliced, PackageFor::Printer(ToPrinter { ticket: ticket.clone(), options, meta, scripts: self.plate_scripts.clone(), queue }), mechs.to_vec());
                state.print_blocked.set(&state.links.picked, None);
            }
            Err(why) => {
                log!("fab print: Start print refused: {why}");
                state.print_blocked.set(&state.links.picked, Some(why));
                state.follow.closed = false;
            }
        }
    }

    fn send_checks(&self, state: &PrintState, options: &fab_printer_link::PrintOptions) -> Result<&Arc<Sliced>, String> {
        if !fab_printer_link::printing_supported() { return Err(fab_printer_link::UNSUPPORTED_PRINTING.into()); }
        if self.linked(&state.links.picked).is_none() { return Err("No printer is linked.".into()); }
        if self.calibration_waiting(state) { return Err(SLICE_NOT_READY.into()); }
        if let Some(err) = &state.calibration_error { return Err(err.clone()); }
        if let Some(why) = state.print_blocker() { return Err(why); }
        if state.sending_for(&state.links.picked).is_some() { return Err("A job is being prepared for the printer.".into()); }
        let snapshot = state.target_printer().ok_or("The printer has not reported yet.")?;
        // A busy printer takes the job into the queue; what its start asks of the printer waits.
        let busy = state.printer_busy();
        if busy {
            connected(snapshot)?;
        } else {
            printer_can_start(snapshot, options)?;
        }
        let last = self.last.as_ref()
            .filter(|s| state.can_send() && state.preview.as_ref().is_some_and(|p| p.id == s.preview.id))
            .ok_or(SLICE_NOT_READY)?;
        if snapshot.model.trim().is_empty() {
            return Err("The printer's model is not configured".into());
        }
        if !state.settings.use_installed {
            return Err(format!("Slice with your installed {} printer profile: Fab defaults have no start sequence for this printer.", snapshot.model));
        }
        if !same_printer(&snapshot.model, &last.printer_model) {
            return Err(format!("The slice is for a {}, the linked printer is a {}: pick its printer profile and slice again.", last.printer_model, snapshot.model.trim()));
        }
        let checked = last.checked.as_ref().map_err(Clone::clone)?;
        for &i in &last.used {
            if last.trays.get(i).copied().flatten().is_none() {
                return Err(format!("Material {} has no tray: pick one in the Colours list.", i + 1));
            }
        }
        if !busy {
            trays_fit(snapshot, &checked.facts, &last.trays, &last.used, options)?;
        }
        Ok(last)
    }

    /// The plate changed under the open confirm card and only a live slice follows it: the card
    /// needs a settled one. A failed slice waits for the next press or change. True when asked.
    pub fn confirm_slice(&mut self, state: &mut PrintState, plate: Option<&Arc<Evaluated>>) -> bool {
        let coming = self.slice_gen.is_some() && matches!(state.status, SliceStatus::Running { .. });
        if self.calibration_waiting(state) || state.calibration_error.is_some() || state.can_send() || coming || matches!(state.status, SliceStatus::Failed(_)) || plate.is_none_or(|ev| ev.plate.parts.is_empty()) {
            return false;
        }
        log!("fab print: the plate changed under the confirm card, slicing it");
        self.slice(state, plate)
    }

    fn ticket_current(&self, state: &PrintState, ticket: &PrintTicket) -> bool {
        state.resin.is_none() && state.links.picked == ticket.printer && self.linked(&ticket.printer).is_some_and(|entry|
            entry.epoch == ticket.epoch && entry.virtual_mode == ticket.virtual_printer)
    }

    /// What stops Start print now, for the confirm card; the slice still coming is its question,
    /// not a refusal.
    pub fn send_blocked(&self, state: &PrintState) -> Option<String> {
        if matches!(&state.confirm_print, Some(PrintConfirm::Filament(ticket)) if !self.ticket_current(state, ticket)) {
            return Some(STALE_TICKET.into());
        }
        self.send_checks(state, &state.print_options).err().filter(|why| state.can_send() || why != SLICE_NOT_READY)
    }

    fn next_attempt(&mut self) -> u64 {
        self.last_attempt += 1;
        self.last_attempt
    }

    /// Make the printer package of `sliced` on a pool worker, its progress on the job board, for
    /// `to`: checked for the printer (then sent, [`PrintEvent::Packaged`]) or written to a file.
    /// One at a time per destination and slice. For the printer it first waits for the bends of
    /// the plate's flexing pieces (`bends`) and refuses one that can't be measured.
    fn package(&mut self, sliced: Arc<Sliced>, to: PackageFor, bends: Vec<Arc<fab_model::mech::Mech>>) -> u64 {
        if let Some(p) = self.packaging.iter().find(|p| p.to == to && Arc::ptr_eq(&p.sliced, &sliced)
            && !(matches!(to, PackageFor::File(_)) && p.stop.load(Ordering::Relaxed))) {
            return p.id;
        }
        let id = self.next_attempt();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let title = match &to {
            PackageFor::Printer(_) => format!("Packaging {} for the printer", sliced.name),
            PackageFor::File(path) => format!("Exporting {}", path.file_name().map_or(sliced.name.clone(), |n| n.to_string_lossy().to_string())),
        };
        let job = JobSpec::new(title).stage("the printer package").start();
        self.packaging.push(Packaging { id, sliced: sliced.clone(), to: to.clone(), stop: stop.clone() });
        let jobs_dir = self.dirs.jobs.clone();
        crate::live_slice::run_shown("fab package", move || {
            let reporter = job.reporter();
            let stopped = || stop.load(Ordering::Relaxed) || reporter.is_cancelled();
            if !bends.is_empty() {
                reporter.stage("the bonds' bends", None, None);
            }
            let refused = bends_refusal(&bends, true);
            let result = match refused.map_or_else(|| sliced.settled.package_with(&|f| reporter.fraction(Some(0.9 * f as f32)), &stopped), Err) {
                Err(_) if stopped() => Packaged::Stopped,
                Err(e) => Packaged::Failed(e),
                Ok(package) => match to {
                    PackageFor::Printer(send) => {
                        reporter.stage("the print safety check", None, Some(0.9));
                        match &sliced.checked {
                            Ok(c) => match fab_printer_link::safety::validate_job(package, &c.profile, &sliced.name) {
                                // Cancelled while it was checked: it does not go.
                                Ok(_) if stopped() => Packaged::Stopped,
                                // Committed before anything goes to the printer.
                                Ok(job) => {
                                    let saved = SavedState { state: if send.queue { JobState::Queued } else { JobState::Sent }, started: (!send.queue).then_some(send.meta.created), ..Default::default() };
                                    match jobs::commit(&jobs_dir, &send.meta, &saved, job.bytes(), &send.scripts) {
                                        Ok(()) => {
                                            log!("fab jobs: {} committed: {} bytes, {} layers, planned {:.0} s, {}", send.meta.id, job.bytes().len(), send.meta.layers, send.meta.planned, if send.queue { "queued" } else { "goes to the printer now" });
                                            Packaged::Checked(job)
                                        }
                                        Err(e) => Packaged::Failed(format!("The job could not be saved: {e}. Nothing went to the printer.")),
                                    }
                                }
                                Err(e) => Packaged::Failed(e.message()),
                            },
                            Err(e) => Packaged::Failed(e.clone()),
                        }
                    }
                    PackageFor::File(_) if stopped() => Packaged::Stopped,
                    PackageFor::File(path) => match std::fs::write(&path, &package) {
                        Ok(()) => Packaged::Written(path),
                        Err(e) => Packaged::Failed(format!("{}: {e}", path.display())),
                    },
                },
            };
            match &result {
                Packaged::Stopped => job.cancelled(),
                Packaged::Failed(why) => job.fail(why.clone(), false),
                _ => job.done(),
            }
            Cx::post_action(PrintEvent::Packaged { id, result });
        });
        id
    }

    /// On a quiet event only the global publication counter is read. A new entry also has an unread slot.
    pub fn poll_printer(&mut self, state: &mut PrintState) -> Polled {
        let published = fab_printer_link::published();
        let changed = published != self.published;
        let mut polled = Polled::default();
        if !changed && self.polled_epoch == self.installed_epoch { return polled; }
        self.published = published;
        let previous_epoch = std::mem::replace(&mut self.polled_epoch, self.installed_epoch);
        for entry in &mut self.fleet {
            if !changed && entry.epoch <= previous_epoch { continue; }
            let Some(snapshot) = entry.link.poll() else { continue };
            let id = &entry.id;
            let now = Cx::time_now();
            log_printer_change(state.printer_of(id).map(Arc::as_ref), &snapshot);
            if let Some(line) = fab::print::follow::layer_line(state, id, &snapshot, now) {
                fab::diag!("fab printer: {line}");
            }
            let target = *id == state.links.picked;
            state.printers.set(id, entry.epoch, snapshot.clone());
            if entry.watched.as_ref().is_none_or(|(model, _)| model != &snapshot.model) {
                entry.refresh_binding(state, self.catalog.as_deref(), self.virtuals.as_deref());
                entry.bind_heads(state, &snapshot.model);
                if target && Self::target_needs_bound(state) { Cx::post_action(PrintEvent::TargetModelChanged); }
            }
            let id = &entry.id;
            fab::print::follow::reported(state, id, now);
            if id == state.shown_choice() {
                state.camera.update_source(id, !entry.virtual_mode, Some(&snapshot));
                polled.shown = true;
            }
            if target {
                polled.target = true;
            } else {
                entry.keep_background_loadout(state, &snapshot, &mut self.loadouts, self.profiles_worker.as_ref());
                polled.others = true;
            }
        }
        polled
    }

    /// A change of the plate's profile can change only its target's subscription.
    fn tell_printer_heads(&mut self, state: &PrintState) {
        let Some(snapshot) = state.target_printer() else { return };
        if let Some(entry) = self.fleet.iter_mut().find(|entry| entry.id == state.links.picked) {
            entry.bind_heads(state, &snapshot.model);
        }
    }

    fn set_catalog(&mut self, state: &mut PrintState, catalog: Option<Arc<Catalog>>) {
        self.catalog = catalog;
        for entry in &mut self.fleet {
            entry.refresh_binding(state, self.catalog.as_deref(), self.virtuals.as_deref());
            if entry.id == state.links.picked { continue; }
            if let Some(snapshot) = state.printer_of(&entry.id) {
                entry.bind_heads(state, &snapshot.model);
                entry.keep_background_loadout(state, snapshot, &mut self.loadouts, self.profiles_worker.as_ref());
            }
        }
    }

    /// Map the print colours onto the printer's trays (the linked printer's reports, else the
    /// last loadout it reported or one set by hand, else the printer profile's slots) and derive the job's
    /// materials, one per position the used colours map to. A reported loadout that differs
    /// from the kept one is kept. Returns the mapping the plate should print and show with, when
    /// it differs from the one it was built with (the model worker applies it).
    /// O(colours * trays).
    pub fn refresh_printer(&mut self, state: &mut PrintState, evaluated: Option<&Arc<Evaluated>>) -> Option<Arc<Mapped>> {
        self.adopt_legacy_loadout(state);
        let installed = state.settings.use_installed.then_some(()).and(self.catalog.as_deref());
        let name_of = |idx: &str| installed.and_then(|c| preset_of_id(c, &state.settings.machine, idx));
        let snapshot = state.target_printer();
        let printer = snapshot.map(|p| (p.name.as_str(), &*p.state));
        let mut layout = colours::layout(printer, self.loadout.as_ref(), &self.offline(), &name_of);
        // A report with a toolhead the picked profile lacks is another printer's: not kept.
        let foreign = colours::drop_missing_heads(&mut layout);
        if layout.live && !foreign && !snapshot.is_some_and(|p| p.virtual_printer) && self.loadout.as_ref().is_none_or(|k| !colours::same_loadout(k, &layout)) {
            self.keep_loadout(&state.links.picked, layout.clone(), snapshot.map(|p| p.model.as_str()));
        }
        let want = self.wanted_material(state);
        let Some(ev) = evaluated else {
            self.mapping = None;
            state.colors = colours::resolve(&[], &[], layout, &want, &[], &[]);
            self.refresh_plates(state);
            return None;
        };
        // The colours printed parts and their paint print in.
        let n = ev.plate.parts.len();
        let mut used: Vec<String> = ev.part_colors.iter().take(n).cloned().collect();
        for p in &ev.plate.parts {
            for c in p.paint.iter().flat_map(|sp| sp.colors.iter()).filter_map(|c| c.color.clone()) {
                if !used.contains(&c) {
                    used.push(c);
                }
            }
        }
        // The nozzles that reach each colour's parts, so a colour on both nozzles prints on one
        // that reaches them: measured once a plate (O(its parts' vertices)), not per report.
        let reach = match &self.reach {
            Some((of, reach)) if std::sync::Weak::ptr_eq(of, &Arc::downgrade(ev)) => reach.clone(),
            _ => {
                let parts: Vec<(fab_plate::Bounds, Vec<String>)> = ev.plate.parts.iter().zip(&ev.part_colors).map(|(p, own)| {
                    let paint = p.paint.iter().flat_map(|sp| sp.colors.iter()).filter_map(|c| c.color.clone());
                    (p.bounds(), std::iter::once(own.clone()).chain(paint).collect())
                }).collect();
                let reach = Arc::new(colours::reaching(&ev.machine, &parts));
                self.reach = Some((Arc::downgrade(ev), reach.clone()));
                reach
            }
        };
        let mapping = colours::resolve(&ev.colors, &used, layout, &want, &state.head_moves, &reach);
        // A move that no longer applies (the colour saved to a tray, its head or tray gone) goes.
        state.head_moves.retain(|m| mapping.row(&m.name).is_some_and(|r| r.moved.is_some()));
        self.head_choices = colours::head_choices(&mapping, &ev.colors);
        let map_of = |m: &[JobMaterial]| m.iter().map(|m| m.nozzle as u32).collect::<Vec<_>>();
        let had_swaps = swaps_on_a_nozzle(&map_of(&state.settings.materials));
        state.settings.materials = mapping.tools.iter().enumerate().map(|(i, pos)| {
            let tray = mapping.layout.tray(*pos);
            let row = mapping.rows.iter().find(|r| r.pos == Some(*pos));
            let colour = tray.and_then(|t| t.colour).unwrap_or_else(|| {
                let [r, g, b] = fab_model::eval::shown_color(&ev.colors, &HashMap::new(), row.map_or("", |r| &r.name));
                [r, g, b, 1.0]
            });
            let material = row.and_then(|r| r.material.as_deref());
            JobMaterial { preset: self.preset_for(state, tray, i, material), color: colour, nozzle: pos.head, tray: Some(pos.tray), dedicated: tray.is_some_and(|t| t.dedicated()) }
        }).collect();
        if swaps_on_a_nozzle(&map_of(&state.settings.materials)) != had_swaps {
            // Only the tower row changed. A tray report uses the already loaded machine.
            self.refresh_panel_values(state);
        }
        self.refresh_plates(state);
        let mapped = mapped_of(&mapping);
        state.colors = mapping;
        if *ev.mapped == mapped {
            self.mapping = Some(ev.mapped.clone());
            None
        } else {
            let mapped = Arc::new(mapped);
            self.mapping = Some(mapped.clone());
            Some(mapped)
        }
    }

    /// The material type a colour asks for: the installed selection's first filament's, else PLA.
    fn wanted_material(&self, state: &PrintState) -> String {
        if self.linked_virtual(state).is_some_and(|p| p.source == VirtualSource::Generated) { return "PLA".into(); }
        let cat = self.catalog.as_deref().filter(|_| state.settings.use_installed);
        cat.and_then(|c| c.selection.as_ref()?.filaments.first().and_then(|n| c.entries.iter().find(|e| e.kind == Kind::Filament && e.name == *n)).and_then(|e| e.material.clone()))
            .unwrap_or_else(|| "PLA".into())
    }

    /// The filament preset of a tray's material: the preset of the material id it reports, else
    /// one of its type (the installed selection's first), else the selection's `i`th or first.
    /// A tray that reports no type takes the type its colour asks for (`material`), and with no
    /// installed profiles that type is Fab's own filament of it.
    fn preset_for(&self, state: &PrintState, tray: Option<&TrayView>, i: usize, material: Option<&str>) -> String {
        let Some(cat) = self.catalog.as_deref().filter(|_| state.settings.use_installed) else { return default_filament(material).into() };
        let machine = &state.settings.machine;
        if self.linked_virtual(state).is_some_and(|vp| vp.source == VirtualSource::Generated && *machine == vp.machine_preset_name()) {
            return virtual_printer::filament_preset(tray.and_then(|t| t.material.as_deref()).or(material).unwrap_or("PLA"));
        }
        let fits = |e: &&Entry| e.kind == Kind::Filament && (e.user || e.compat.is_empty() || e.compat.iter().any(|c| c == machine));
        let selected: Vec<&String> = cat.selection.iter().flat_map(|s| s.filaments.iter()).collect();
        if let Some(name) = tray.and_then(|t| t.name.clone()) {
            return name;
        }
        if let Some(kind) = tray.and_then(|t| t.material.as_deref()).or(material) {
            let of_kind = |e: &&Entry| e.material.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(kind));
            if let Some(n) = selected.iter().find(|n| cat.entries.iter().any(|e| e.name == ***n && of_kind(&e))) {
                return (*n).clone();
            }
            if let Some(e) = cat.entries.iter().filter(fits).find(of_kind) {
                return e.name.clone();
            }
        }
        selected.get(i).or(selected.first()).map(|n| (*n).clone()).unwrap_or_default()
    }

    /// The slicer settings as the chosen profiles give them (what the panel shows where the
    /// project sets nothing), and the global layer height they resolve to.
    fn load_base_values(&mut self, state: &mut PrintState) {
        let was_invalid = self.machine.is_err();
        let profile = state.settings.use_installed.then(|| {
            state.printers.binding(&state.links.picked).and_then(|b| b.machine())
                .filter(|p| p.geometry.name == state.settings.machine).cloned()
                .or_else(|| self.catalog.as_ref()?.twins.get(&state.settings.machine).map(|p| p.machine.clone()))
        }).flatten();
        self.machine = match &profile {
            Some(p) => Ok(p.geometry.clone()),
            None => self.check_setup(state).machine_typed().map(Arc::new),
        };
        self.adopt_legacy_loadout(state);
        // Read again only for other toolheads: the kept text rounds a reported colour.
        let heads = self.offline().heads;
        if self.loadout.as_ref().is_none_or(|l| l.heads != heads) {
            self.loadout = self.loadout_text.as_deref().and_then(|t| colours::parse_loadout(loadout_model(t).1, &heads));
        }
        // An unpicked plate starts as the printer's own (a settings change, not per frame).
        if let Some(p) = profile {
            self.printer_plate.clone_from(&p.default_plate);
            self.machine_model.clone_from(&p.model);
        } else {
            self.printer_plate = self.catalog.as_deref().filter(|_| state.settings.use_installed).and_then(|c| c.printer_plate(&state.settings.machine)).unwrap_or_default();
            self.machine_model = self.catalog.as_deref().filter(|_| state.settings.use_installed).and_then(|c| c.store.resolve(&state.settings.machine).ok()).map(|p| p.values.str("printer_model").to_string()).unwrap_or_default();
        }
        self.tell_printer_heads(state);
        if was_invalid && self.machine.is_ok() { state.status = SliceStatus::Idle; }
        self.refresh_panel_values(state);
    }

    fn refresh_panel_values(&self, state: &mut PrintState) {
        let machine = match self.machine() {
            Ok(machine) => machine,
            Err(e) => {
                state.status = SliceStatus::Failed(e);
                return;
            }
        };
        self.refresh_plates(state);
        let catalog = if state.settings.use_installed { self.catalog.as_deref() } else { None };
        // A resin printer has no bed plate or filament to resolve: its process is the values,
        // with the resin keys of the printer and the process (the job's exposures and peels, what
        // its supports are sized against), the process's over the printer's.
        if machine.resin_screen().is_some() {
            if let Some(process) = catalog.and_then(|c| c.store.resolve(&state.settings.process).ok()) {
                let mut values: std::collections::HashMap<String, String> = fab_plate::PRINT_SETTINGS.iter().map(|s| s.key).map(|k| (k.to_string(), process.values.raw(k, 0).to_string())).collect();
                let printer = catalog.and_then(|c| c.store.resolve(&state.settings.machine).ok());
                for cfg in printer.iter().map(|p| &p.values).chain([&process.values]) {
                    for k in cfg.map.keys().filter(|k| k.starts_with("fab_sla_")) {
                        let v = cfg.raw(k, 0).trim();
                        if !v.is_empty() && v != "nil" {
                            values.insert(k.clone(), v.to_string());
                        }
                    }
                }
                state.base_values = values;
                state.base_revision += 1;
            }
        } else if let Ok(setup) = resolve_tools_with(&state.settings, catalog, None, &Plate::default(), machine, None) {
            let cfg = setup.build_config();
            state.base_values = fab_plate::PRINT_SETTINGS.iter().map(|s| s.key).chain(["nozzle_diameter"]).map(|k| (k.to_string(), cfg.raw(k, 0).to_string())).collect();
            state.base_revision += 1;
        }
        self.resolve_layer_height(state);
    }

    /// The global layer height: the project's, else the profile's.
    fn resolve_layer_height(&self, state: &mut PrintState) {
        let own = self.project_settings.iter().find(|(k, _)| k == "layer_height").map(|(_, v)| v.as_str());
        let v = own.or_else(|| state.base_values.get("layer_height").map(String::as_str)).and_then(fab_plate::setting_number);
        state.settings.layer_height = v.filter(|h| *h > 0.0).unwrap_or(0.2);
    }

    /// What the job strip's Retry of a failed print job runs again.
    pub fn retry(&mut self, job: JobId) -> Option<Retry> {
        self.retries.remove(&job)
    }

    /// Import the printer, filament and process profiles a file holds (a
    /// preset file, a preset bundle, a project) into Fab's profile folder in
    /// the background; with `select`, the job switches to them.
    pub fn import_profiles(&mut self, path: std::path::PathBuf, select: bool) {
        if let Some(worker) = &self.profiles_worker {
            worker.update(|w| w.imports.push((path, select)));
        }
    }

    /// What slices from now on: the ticked test prints, or none: the whole plate. True when it
    /// changed: the slice shown is not of it, unless the person switched back to the one they left.
    pub fn set_tests(&mut self, state: &mut PrintState, plate: Option<&Arc<Evaluated>>, tests: Option<Vec<piece::TestPrint>>) -> bool {
        if self.tests.as_deref() == tests.as_deref() {
            return false;
        }
        if self.tests.is_some() == tests.is_some() {
            self.tests = tests.map(Arc::from);
            self.invalidate(state);
            return true;
        }
        let left = self.standing_slice(state, plate);
        let last = self.last.take();
        self.tests = tests.map(Arc::from);
        self.stop_slice(state);
        let back = std::mem::replace(&mut self.kept, left.map(|left| KeptSlice { last, ..left }));
        // Only the input that would slice now, settings and all, may show what is kept.
        if let (Some(back), Some((job, input))) = (back, self.next_input(state, plate)) {
            if back.key == (input.plate_id, input.settings_id) {
                self.bring_back(state, job, input, back);
            }
        }
        true
    }

    /// What would slice now, as it would.
    fn next_input(&self, state: &PrintState, plate: Option<&Arc<Evaluated>>) -> Option<(crate::live_slice::PrintJob, crate::live_slice::SliceInput)> {
        if self.plate_gate(state, plate?).is_some() { return None; }
        let (source, name) = self.source(plate, Arc::from([]), None).ok()?;
        Some(self.job(state, source, name).prepare())
    }

    /// The slice standing now: one a person can look at and keep working from.
    fn standing_slice(&self, state: &PrintState, plate: Option<&Arc<Evaluated>>) -> Option<KeptSlice> {
        if !state.settled && !self.live.as_ref().is_some_and(|l| l.timed) {
            return None;
        }
        let (_, input) = self.next_input(state, plate)?;
        let key = (input.plate_id, input.settings_id);
        Some(KeptSlice { plate: crate::live_slice::plate_id(plate?), key, shown: state.shown_slice()?, toolpaths: crate::live_slice::toolpaths_of(key)?, last: None })
    }

    /// A slice left earlier shows again, and the engine holds its input without slicing it.
    fn bring_back(&mut self, state: &mut PrintState, job: crate::live_slice::PrintJob, input: crate::live_slice::SliceInput, kept: KeptSlice) {
        let revision = crate::live_slice::hold_input(&input, &job, kept.toolpaths);
        log!("fab test print: {} shows again with no slice", job.name);
        self.live_key = Some(kept.key);
        self.last = kept.last;
        if !kept.shown.settled {
            self.live = Some(LiveJob { job, input, revision, sent: std::time::Instant::now(), whole: true, timed: true, took: None });
        }
        state.show_slice(kept.shown, revision);
    }

    /// The plate and settings of a live edit, kept until Print, Export or Slice asks to settle.
    pub fn live_input(&mut self, state: &mut PrintState, plate: Option<&Arc<Evaluated>>, swaps: Arc<[crate::live_slice::FieldSwap]>, moved: Option<(usize, crate::live_slice::PartTransform)>) {
        if self.calibration_waiting(state) { return; }
        if let Some(reason) = self.calibration_failure(state, plate) {
            self.fail_for_calibration(state, reason, false);
            return;
        }
        if self.machine.is_err() { return; }
        if self.wait_for_plate(state, plate) {
            return;
        }
        state.fit_warning = self.fit_warning(plate);
        let (source, name) = match self.source(plate, swaps, moved) {
            Ok(s) => s,
            Err(e) => {
                self.stop_slice(state);
                state.status = e.map_or(SliceStatus::Idle, SliceStatus::Failed);
                return;
            }
        };
        let (job, input) = self.job(state, source, name).prepare();
        let key = (input.plate_id, input.settings_id);
        if self.live_key == Some(key) { return; }
        if self.tests.is_none() {
            self.figures_of = Some(key);
        }
        mark_test_slice("fab.test_print.slice.start", &job, key.0);
        // A newer input keeps the slice's job on the board.
        let live_job = self.live_job.take();
        self.invalidate(state);
        self.live_job = live_job;
        self.live_key = Some(key);
        state.streamed = None;
        state.status = SliceStatus::Running { progress: 0.0, stage: "Slicing the view".into() };
        let sent = std::time::Instant::now();
        let revision = crate::live_slice::set_input(&input, &job, sent);
        self.live = Some(LiveJob { job, input, revision, sent, whole: false, timed: false, took: None });
        self.live_progress(state, 0.0, false);
    }

    /// How far the live slice at the engine's input `revision` is (`progress` of all its stages,
    /// `stage` its words): its status while it runs, its supports a stage of the same bar. The
    /// chip shows it by the whole percent, the jobs board's entry with the words. True when the
    /// status moved.
    fn running_at(&mut self, state: &mut PrintState, revision: u64, progress: f32, stage: &str) -> bool {
        self.running = Some((revision, progress, stage.to_string()));
        if let Some(job) = &self.live_job {
            job.stage(stage.to_string(), None, Some(progress));
        }
        if !matches!(state.status, SliceStatus::Running { .. }) {
            return false;
        }
        let status = Self::live_running(self.running.as_ref(), revision, progress);
        let moved = state.status != status;
        state.status = status;
        moved
    }

    /// The live slice's status while it runs at the engine's input `revision`, `layers` of its
    /// layers cut: as far as the engine tells it is (`running`), by the whole percent, its stage
    /// the supports' while they plan.
    fn live_running(running: Option<&(u64, f32, String)>, revision: u64, layers: f32) -> SliceStatus {
        match running {
            Some((r, f, stage)) if *r == revision => {
                let stage = if stage.starts_with("Supports") { PLANNING_SUPPORTS } else { "Slicing the view" };
                SliceStatus::Running { progress: (f * 100.0).round() / 100.0, stage: stage.into() }
            }
            _ => SliceStatus::Running { progress: layers, stage: "Slicing the view".into() },
        }
    }

    /// The live slice's progress on the jobs board while no chip shows it. In the Slice view the
    /// chip does, and a settled slice's own job (Print, Export, Slice) does: one place at a time.
    fn live_progress(&mut self, state: &PrintState, progress: f32, complete: bool) {
        if complete || state.play.active || self.slice_job.is_some() {
            if let Some(job) = self.live_job.take() {
                job.done();
            }
            return;
        }
        // As far as the engine tells this revision is, with its stage's words; its layers' share
        // until it tells.
        let revision = self.live.as_ref().and_then(|l| crate::live_slice::input_revision(&l.input));
        let (progress, words) = match &self.running {
            Some((r, f, words)) if Some(*r) == revision => (*f, words.clone()),
            _ => (progress, "Slicing the view".to_string()),
        };
        if let Some(job) = &self.live_job {
            job.stage(words, None, Some(progress));
            return;
        }
        let Some(name) = self.live.as_ref().map(|l| l.job.name.as_str()) else { return };
        let job = JobSpec::new(format!("Slicing {name}")).stage("Slicing the view").not_cancellable().start();
        job.fraction(Some(progress));
        self.live_job = Some(job);
    }

    /// Take newer tiles and progress of this input without requesting a settle. True when this
    /// revision just became whole: its print time is estimated once edits rest ([`Self::live_whole`]).
    pub fn live_updated(&mut self, state: &mut PrintState, result: &crate::live_slice::LiveResult) -> bool {
        let Some(live) = self.live.as_mut() else { return false };
        let Some(revision) = crate::live_slice::input_revision(&live.input) else { return false };
        if result.revision != revision {
            // A running drag snapshot owns its viewed layer through publication.
            // Newer pending input must not hide that completed layer.
            if crate::live_slice::drag_live() && result.revision < revision {
                if let Some(preview) = result.preview.as_ref().filter(|p| state.preview.as_ref().is_none_or(|shown| shown.id < p.id)) {
                    state.stream_preview(preview.clone());
                }
            }
            return false;
        }
        if live.revision != revision {
            live.revision = revision;
            live.whole = false;
            live.timed = false;
            live.took = None;
            state.estimate = None;
            state.growing = None;
        }
        // The planner's preview stays shown once it came: newer tiles bring only the checks' issues.
        if let Some(preview) = result.preview.as_ref().filter(|p| !live.timed && state.preview.as_ref().is_none_or(|shown| shown.id < p.id)) {
            state.stream_preview(preview.clone());
        }
        if let (Some(report), Some(markers)) = (&result.report, &result.markers) {
            state.live_issues(report, markers);
        }
        let progress = if result.layers_total == 0 { 0.0 } else { result.layers_done as f32 / result.layers_total as f32 };
        // A whole live slice is done (once): shown as sliced; Print and Export settle it when asked.
        if !result.complete {
            state.status = Self::live_running(self.running.as_ref(), revision, progress);
        } else if !live.whole {
            state.status = SliceStatus::Done { seconds: *live.took.get_or_insert_with(|| live.sent.elapsed().as_secs_f64()) };
        }
        let whole = result.complete && !live.whole;
        if whole {
            mark_test_slice("fab.test_print.slice.end", &live.job, revision);
        }
        live.whole |= result.complete;
        self.live_progress(state, progress, result.complete);
        whole
    }

    /// The newest live input's toolpaths are whole where no view takes its tiles (the Mechanics
    /// check waits for them): it shows as sliced and its job leaves the board. Its print time is
    /// estimated once a view shows it ([`Self::live_updated`]). True when the status changed.
    pub fn live_toolpaths(&mut self, state: &mut PrintState, revision: u64) -> bool {
        let Some(live) = self.live.as_mut() else { return false };
        if crate::live_slice::input_revision(&live.input) != Some(revision) {
            return false;
        }
        if live.revision != revision {
            live.revision = revision;
            live.whole = false;
            live.timed = false;
            live.took = None;
            state.estimate = None;
            state.growing = None;
        }
        if live.took.is_some() {
            return false;
        }
        state.status = SliceStatus::Done { seconds: *live.took.insert(live.sent.elapsed().as_secs_f64()) };
        self.live_progress(state, 1.0, true);
        true
    }

    /// The newest live input's slice is whole and still the engine's newest revision.
    pub fn live_whole(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.whole && crate::live_slice::input_revision(&l.input) == Some(l.revision))
    }

    /// A slice the engine answered but whose answer this editor has not taken (an action lost
    /// on the way): taken now. True when the view changed.
    pub fn reconcile(&mut self, state: &mut PrintState) -> bool {
        if !matches!(state.status, SliceStatus::Running { .. }) {
            return false;
        }
        match crate::live_slice::latest_sliced() {
            Some((gen, result, seconds)) if self.slice_gen == Some(gen) => {
                log!("fab slice: gen {gen}'s answer never reached the editor: taken from the engine");
                self.event(state, &PrintEvent::Sliced { gen, result, seconds }) == PrintOutcome::Target
            }
            _ => false,
        }
    }

    pub fn live_failed(&mut self, state: &mut PrintState, revision: u64, error: &str) {
        if let Some(live) = self.live.as_ref().filter(|l| l.revision == revision) {
            mark_test_slice("fab.test_print.slice.failed", &live.job, revision);
            let job = self.live_job.take();
            // (invalidate stops the supports job: the slice's failure says why, not its card)
            self.invalidate(state);
            if let Some(job) = job {
                job.fail(error, false);
            }
            state.status = SliceStatus::Failed(error.into());
        }
    }

    /// What to slice, or why not: `Err(None)` when there is nothing to slice and that is no
    /// failure (the last part deleted, every part excluded), `Err(Some(why))` otherwise.
    fn source(&self, plate: Option<&Arc<Evaluated>>, swaps: Arc<[crate::live_slice::FieldSwap]>, moved: Option<(usize, crate::live_slice::PartTransform)>) -> Result<(SliceSource, String), Option<String>> {
        self.machine().map_err(Some)?;
        let ev = plate.cloned().ok_or_else(|| Some("there is no model on the plate yet".to_string()))?;
        if ev.plate.parts.is_empty() {
            return Err(ev.plate.excluded.is_empty().then(|| "there is nothing on the plate to slice".to_string()));
        }
        if let Some(tests) = &self.tests {
            if tests.is_empty() {
                return Err(Some("no test print is ticked: tick one, or choose Whole plate".to_string()));
            }
            let plan = piece::test_plan(&ev.plate, &ev.machine, tests).map_err(Some)?;
            let names: Vec<&str> = tests.iter().map(|t| t.name.as_str()).collect();
            return Ok((SliceSource::Tests(ev, tests.clone(), Arc::new(plan)), format!("test prints {}", names.join(", "))));
        }
        // A part off the bed or out of a nozzle's reach slices all the same: the bed check is a
        // warning (`fit_warning`), and Print's safety check of the G-code is what refuses it.
        // The job (its file) is named after the first part's instance: `vase` for `vase/vase`
        // (a file name has no `/`).
        let name = ev.plate.parts.first().map(|p| p.object.split('/').next().unwrap_or(&p.object).to_string()).unwrap_or_else(|| "plate".into());
        Ok((SliceSource::Model(ev, swaps, moved), name))
    }

    /// The bed check of the whole plate, said in the model's terms: each part off the selected
    /// printer's bed or out of a nozzle's reach, sliced anyway (none while test prints slice:
    /// they are cut to fit).
    fn fit_warning(&self, plate: Option<&Arc<Evaluated>>) -> Option<String> {
        let ev = plate.filter(|_| self.tests.is_none())?;
        let parts: Vec<String> = ev.reports.iter().filter(|r| r.blocking()).filter_map(|r| {
            let part = ev.plate.parts.get(r.part)?;
            let issues: Vec<String> = r.issues.iter().filter(|i| i.is_blocking()).map(|i| i.describe(&ev.machine)).collect();
            Some(format!("{}: {} — sliced anyway; it won't fit {}'s bed", part.name, issues.join(", "), ev.machine.name))
        }).collect();
        (!parts.is_empty()).then(|| parts.join("; "))
    }

    fn job(&self, state: &PrintState, source: SliceSource, name: String) -> SliceJob {
        SliceJob { tray_colours: reported_tool_colours(state), gen: self.gen, check: None, setup: self.check_setup(state), source, name }
    }

    fn slice(&mut self, state: &mut PrintState, plate: Option<&Arc<Evaluated>>) -> bool {
        if self.calibration_waiting(state) {
            self.reask.get_or_insert(false);
            return true;
        }
        if let Some(reason) = self.calibration_failure(state, plate) {
            self.fail_for_calibration(state, reason, false);
            return true;
        }
        self.reask = None;
        if self.wait_for_plate(state, plate) {
            // The rebuilt or fully grown plate resumes this request.
            self.reask = Some(self.reask.unwrap_or(false));
            return true;
        }
        if let Err(e) = self.machine() {
            self.stop_slice(state);
            state.status = SliceStatus::Failed(e);
            return true;
        }
        state.fit_warning = self.fit_warning(plate);
        let (job, input) = match self.live.take() {
            Some(live) => (live.job, live.input),
            None => match self.source(plate, Arc::from([]), None) {
                Ok((source, name)) => self.job(state, source, name).prepare(),
                Err(e) => {
                    self.stop_slice(state);
                    state.status = e.map_or(SliceStatus::Idle, SliceStatus::Failed);
                    return true;
                }
            },
        };
        self.start_slice(state, job, input)
    }

    fn resume_pending_send(&mut self, state: &mut PrintState, plate: Option<&Arc<Evaluated>>) -> bool {
        let Some(held) = self.pending_send.take() else { return false };
        if matches!(&state.confirm_print, Some(PrintConfirm::Filament(card)) if card == &held.ticket) && self.ticket_current(state, &held.ticket) {
            let options = state.print_options;
            state.confirm_print = None;
            state.print_options.plate_clear = false;
            self.admit_send_to_printer(state, &held.ticket, held.preview, options, plate);
            return true;
        }
        if state.confirm_print.take().is_some() {
            state.print_options.plate_clear = false;
            state.print_blocked.set(&state.links.picked, Some(STALE_TICKET.into()));
            return true;
        }
        false
    }

    /// A slice Print, Export or Slice was waiting for went with an edit (the plate or the settings
    /// changed under it): it goes on with what stands now, and an Export waiting on it writes the
    /// newer slice. True when the view changed.
    pub fn resume_asked(&mut self, state: &mut PrintState, plate: Option<&Arc<Evaluated>>) -> bool {
        if self.calibration_waiting(state) || self.slice_gen.is_some() { return false; }
        if let Some(reason) = self.calibration_failure(state, plate) {
            self.fail_for_calibration(state, reason, self.reask == Some(true));
            return true;
        }
        let resumed = self.resume_pending_send(state, plate);
        let Some(export) = self.reask.take() else { return resumed };
        if state.can_send() { return (export && self.export(state, plate)) || resumed; }
        let changed = self.slice(state, plate);
        if export { self.await_export(state); }
        changed
    }

    /// Print, Export or Slice awaits the slice in progress: it finishes whatever the view does.
    pub fn slice_asked(&self) -> bool {
        self.slice_gen.is_some() || self.reask.is_some() || self.pending_send.is_some()
    }

    /// Hold the editor's slice until the model worker has applied the printer settings and
    /// its patterns have finished growing. Other views may still own the engine.
    fn wait_for_plate(&mut self, state: &mut PrintState, plate: Option<&Arc<Evaluated>>) -> bool {
        let Some(ev) = plate else { return false };
        let status = match self.plate_waits(state, ev) {
            Some(why) => SliceStatus::Running { progress: 0.0, stage: why.into() },
            None if ev.patterns_pending() => growing_status(ev),
            None => return false,
        };
        let own = self.slice_gen.is_some() || self.live.is_some();
        self.invalidate(state);
        state.streamed = None;
        if own {
            crate::live_slice::cancel();
        }
        state.status = status;
        true
    }

    /// The status of a plate whose patterns still grow, as they grow (a step counter); `false`
    /// when it shows no growth (none grows, or the slice is on to something else).
    pub fn growth_moved(&self, state: &mut PrintState, plate: Option<&Arc<Evaluated>>) -> bool {
        let Some(ev) = plate.filter(|ev| ev.patterns_pending()) else { return false };
        if self.slice_gen.is_some() || self.live.is_some() || !matches!(&state.status, SliceStatus::Running { stage, .. } if stage.starts_with(GROWING)) {
            return false;
        }
        let status = growing_status(ev);
        if status == state.status {
            return false;
        }
        state.status = status;
        true
    }

    /// No slice is wanted now: the one in progress (of an older plate) stops, and its answer
    /// is no longer awaited.
    pub fn stop_slice(&mut self, state: &mut PrintState) {
        // Only this editor's own slice stops: a headset's live slice (or nothing) runs on.
        let own = self.slice_gen.is_some() || self.live.is_some();
        self.invalidate(state);
        if self.reask.take() == Some(true) { state.export = ExportStatus::Idle; }
        state.streamed = None;
        if own {
            crate::live_slice::cancel();
        }
    }

    fn start_slice(&mut self, state: &mut PrintState, mut job: crate::live_slice::PrintJob, input: crate::live_slice::SliceInput) -> bool {
        mark_test_slice("fab.test_print.slice.start", &job, input.plate_id);
        self.live_key = Some((input.plate_id, input.settings_id));
        if self.tests.is_none() {
            self.figures_of = Some((input.plate_id, input.settings_id));
        }
        self.export_waits = false;
        self.gen += 1;
        self.slice_gen = Some(self.gen);
        self.issues_gen = None;
        job.gen = self.gen;
        // The settled slice has its own job (with a cancel) on the board.
        if let Some(job) = self.live_job.take() {
            job.done();
        }
        // A newer requested slice continues the same job; the person's cancel stops it.
        match &self.slice_job {
            Some(board) => board.set_title(format!("Slicing {}", job.name)),
            None => self.slice_job = Some(JobSpec::new(format!("Slicing {}", job.name)).stage("preparing the job").on_cancel(crate::live_slice::cancel).start()),
        }
        self.started = Some(std::time::Instant::now());
        state.settled = false;
        state.status = SliceStatus::Running { progress: 0.0, stage: "Preparing the job".into() };
        crate::live_slice::settle(job, input);
        true
    }

    fn clear_export(&mut self, state: &mut PrintState) {
        for p in &self.packaging {
            if matches!(p.to, PackageFor::File(_)) { p.stop.store(true, Ordering::Relaxed); }
        }
        self.export_attempt = None;
        state.export = ExportStatus::Idle;
    }

    fn await_export(&mut self, state: &mut PrintState) {
        self.export_waits = self.slice_gen.is_some();
        if let Some(waiting) = &mut self.reask { *waiting = true; }
        state.export = if self.export_waits || self.reask.is_some() {
            ExportStatus::Exporting
        } else if matches!(state.status, SliceStatus::Failed(_)) {
            ExportStatus::Idle
        } else {
            ExportStatus::Failed("no printable parts on the plate".into())
        };
    }

    fn export(&mut self, state: &mut PrintState, plate: Option<&Arc<Evaluated>>) -> bool {
        if self.calibration_waiting(state) {
            self.reask = Some(true);
            state.export = ExportStatus::Exporting;
            return true;
        }
        if let Some(reason) = self.calibration_failure(state, plate) {
            self.fail_for_calibration(state, reason, true);
            return true;
        }
        if let Err(err) = &self.machine {
            state.export = ExportStatus::Failed(err.local_message());
            return true;
        }
        if !state.can_send() {
            self.clear_export(state);
            let changed = self.slice(state, plate);
            self.await_export(state);
            return changed;
        }
        let Some(last) = self.last.clone() else {
            self.clear_export(state);
            state.export = ExportStatus::Failed("slice the plate first: Export writes the sliced plate".into());
            return true;
        };
        let to = PackageFor::File(export_path_in(&self.dirs.documents, &last.name, "gcode.3mf"));
        for p in &self.packaging {
            if matches!(p.to, PackageFor::File(_)) && (p.to != to || !Arc::ptr_eq(&p.sliced, &last)) {
                p.stop.store(true, Ordering::Relaxed);
            }
        }
        self.export_attempt = Some(self.package(last, to, Vec::new()));
        state.export = ExportStatus::Exporting;
        true
    }
}

/// Where Export writes the plate `name`'s `ext` (in `~/Documents/Fab`, made if need be): the name
/// with anything but letters, digits, `-` and `_` turned into `-`.
pub(crate) fn export_path(name: &str, ext: &str) -> std::path::PathBuf {
    export_path_in(&crate::model_host::documents_dir(), name, ext)
}

fn export_path_in(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let _ = std::fs::create_dir_all(dir);
    let stem: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    dir.join(format!("{}.{ext}", if stem.trim_matches('-').is_empty() { "plate" } else { stem.trim_matches('-') }))
}

fn defaults_settings() -> PrintSettings {
    PrintSettings {
        use_installed: false,
        machine: DEFAULT_MACHINE.into(),
        plate: "Textured PEI Plate".into(),
        process: DEFAULT_PROCESS.into(),
        ..Default::default()
    }
}

/// The heads the linked printer (configured as `configured`) is watched for: those of the
/// selected profile (of model `printer_model`), when that profile is the printer's.
fn profile_heads(configured: &str, printer_model: &str, machine: &Machine) -> Option<usize> {
    same_printer(configured, printer_model).then_some(machine.nozzles.len())
}

/// The installed filament preset whose material id a tray reports (compatible with `machine`).
fn preset_of_id(cat: &Catalog, machine: &str, id: &str) -> Option<String> {
    let of = |e: &&Entry| e.kind == Kind::Filament && e.filament_id.as_deref() == Some(id);
    let fits = |e: &&Entry| e.user || e.compat.is_empty() || e.compat.iter().any(|c| c == machine);
    cat.entries.iter().filter(of).find(fits).or_else(|| cat.entries.iter().find(of)).map(|e| e.name.clone())
}

/// What the plate prints and shows with under a colour mapping: each colour's material colour
/// and job tool.
pub fn mapped_of(m: &Mapping) -> Mapped {
    Mapped {
        inks: m.inks(),
        tools: m.rows.iter().filter_map(|r| Some((r.name.clone(), m.tool_of(&r.name)?))).collect(),
    }
}

/// The `#RRGGBB` (sRGB) of a linear colour: what the job's `filament_colour` says.
fn colour_hex(c: [f32; 4]) -> String {
    format!("#{:06X}", srgb(c))
}

/// Pack a linear spool colour for the settings file or G-code header.
fn srgb(c: [f32; 4]) -> u32 {
    let b = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        ((if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
    };
    u32::from_be_bytes([0, b(c[0]), b(c[1]), b(c[2])])
}

/// Import on the profiles worker so the result always includes the latest virtual layouts.
fn import_profiles(path: &std::path::Path, select: bool, dirs: &[std::path::PathBuf], imports: &std::path::Path, printers: &[VirtualPrinter], layout_revision: u64) {
    use makepad_fab_settings::import::import_into;
    let store = ProfileStore::open_with_imports(dirs);
    let batch = import_into(path, &store, imports);
    let pick = |kind: &str| batch.presets.iter().filter(|p| p.preset.kind == kind).map(|p| p.preset.name.clone()).collect::<Vec<_>>();
    let machines = pick("machine");
    let processes = pick("process");
    let filaments = pick("filament");
    let chosen = (select && !batch.presets.is_empty()).then(|| (machines.first().cloned().unwrap_or_default(), processes.first().cloned().unwrap_or_default(), filaments));
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut summary = format!("{name}: {}", batch.summary());
    if let Some(e) = batch.errors.first() {
        summary.push_str(&format!(" ({e})"));
    }
    Cx::post_action(PrintEvent::ProfilesImported { summary, select: chosen, catalog: catalog_in(dirs, imports, printers).map(|mut cat| { cat.layout_revision = layout_revision; Arc::new(cat) }) });
}

/// Build the virtual stock from the same offline positions the colour picker offers.
fn twin_profile(preset: &Preset, store: &ProfileStore) -> Option<TwinProfile> {
    use makepad_fab_settings::family::{of_profile, Package};
    if fab_sla::printer::is_resin(&preset.values) { return None; }
    match of_profile(&preset.values).ok()?.package { Package::GcodeThreeMf { .. } | Package::PlainGcode => {} }
    let machine = machine_of(&preset.name, &preset.values).ok()?;
    let offline = colours::Offline::of(&machine);
    let slots = colours::layout(None, None, &offline, &|_| None).trays.into_iter().map(|tray| {
        let path = match tray.path {
            fab_plate::machine::SlotPath::Shared => virtual_printer::SlotPath::Shared,
            fab_plate::machine::SlotPath::Own => virtual_printer::SlotPath::Own,
            fab_plate::machine::SlotPath::Dedicated => virtual_printer::SlotPath::Dedicated,
        };
        (tray.pos.head, tray.pos.tray_text(), path)
    }).collect();
    let diameters = (0..offline.heads.len()).map(|i| parse_num(preset.values.raw("nozzle_diameter", i))
        .filter(|d| d.is_finite() && *d > 0.0)).collect::<Option<Vec<_>>>()?;
    let printer = VirtualPrinter::twin(String::new(), &preset.name, preset.values.str("printer_model"), offline.heads.len(), slots, Vec::new()).ok()?;
    let model = printer.model();
    let default_plate = store.resolve(&model).ok().map(|p| p.values.str("default_bed_type").to_owned()).unwrap_or_default();
    let machine = Arc::new(BoundMachine { geometry: Arc::new(machine), layout: offline, model, diameters, default_plate });
    let binding = Arc::new(MachineBinding::Available { machine: machine.clone(), automatic: machine.clone(), choices: Arc::default(), explicit: None });
    Some(TwinProfile { printer, machine, binding })
}

/// The catalogue of installed and imported files and Fab's built-in machines.
fn catalog_in(dirs: &[std::path::PathBuf], imports: &std::path::Path, printers: &[VirtualPrinter]) -> Option<Catalog> {
    let files = ProfileStore::open(dirs, &[imports.to_path_buf()]);
    let installed = !files.is_empty();
    let store = files.with_builtin(fab_sla::printer::builtin_presets());
    let store = if printers.is_empty() { store } else { store.with_builtin(virtual_printer::builtin_presets(printers)) };
    let mut entries = Vec::new();
    let mut twins = HashMap::new();
    let mut resin = std::collections::HashSet::new();
    let mut names: Vec<&String> = store.names().collect();
    names.sort();
    for name in names {
        let Ok(raw) = store.raw(name) else { continue };
        let (folder, user) = match store.path_of(name) {
            Some(path) => {
                let p = path.to_string_lossy().replace('\\', "/");
                let folder = ["machine", "process", "filament"].into_iter().find(|k| p.contains(&format!("/{k}/")));
                (folder, p.contains("/user/") || path.starts_with(imports))
            }
            None => (Some(raw.kind.as_str()), false),
        };
        let kind = match folder {
            Some("machine") => Kind::Machine,
            Some("process") => Kind::Process,
            Some("filament") => Kind::Filament,
            _ => continue,
        };
        if !user && !raw.instantiation {
            continue;
        }
        if kind == Kind::Machine {
            if let Ok(preset) = store.resolve(name) {
                if fab_sla::printer::is_resin(&preset.values) {
                    resin.insert(name.clone());
                    resin.insert(preset.values.str("printer_model").trim().to_ascii_lowercase());
                } else if let Some(twin) = twin_profile(&preset, &store) {
                    twins.insert(name.clone(), twin);
                }
            }
        }
        let compat = match raw.values.get("compatible_printers") {
            Some(v) => v.as_vec().into_iter().filter(|s| !s.is_empty()).collect(),
            None => Vec::new(),
        };
        // Resolve inherited material once on the catalogue worker, never on the UI.
        let resolved = (kind == Kind::Filament).then(|| store.resolve(name).ok()).flatten();
        let filament = resolved.as_ref();
        let material = filament.map(|p| p.values.raw("filament_type", 0).to_string()).filter(|s| !s.is_empty());
        let plates = PLATES.iter().filter(|(_, key)| filament.is_some_and(|p| makepad_fab_settings::machine::filament_suits_plate(p.values.bool("fab_bed_unheated"), p.values.f64(key)))).map(|(name, _)| name.to_string()).collect();
        let filament_id = filament.map(|p| p.filament_id.clone()).filter(|s| !s.is_empty());
        entries.push(Entry { name: name.clone(), kind, user, compat, material, filament_id, plates });
    }
    // Keep picker order here so a printer pick only filters the list on the UI thread.
    entries.sort_by_cached_key(|e| (!e.user, e.name.to_lowercase()));
    let mut models = HashMap::<String, Vec<String>>::new();
    for profile in entries.iter().filter_map(|e| twins.get(&e.name)) {
        let model = &profile.machine.model;
        let family = makepad_fab_settings::family::of_model(model).expect("validated filament model");
        for alias in std::iter::once(model.as_str()).chain(model.strip_prefix(family.maker)) {
            models.entry(alias.to_ascii_lowercase()).or_default().push(profile.machine.geometry.name.clone());
        }
    }
    let selection = dirs.iter().find_map(|dir| installed_selection(dir));
    let automatic = models.into_iter().map(|(model, names)| {
        let name = selection.as_ref().map(|s| &s.machine).filter(|name| names.contains(name)).unwrap_or(&names[0]);
        let machine = twins[name].machine.clone();
        let binding = MachineBinding::Available { machine: machine.clone(), automatic: machine, choices: names.into(), explicit: None };
        (model, Arc::new(binding))
    }).collect();
    Some(Catalog { layout_revision: 0, selection, store: Arc::new(store), entries, twins, automatic, resin, installed })
}

impl Catalog {
    /// The default plate the model of printer preset `machine` records (reads preset files).
    fn printer_plate(&self, machine: &str) -> Option<String> {
        let model = self.store.resolve(machine).ok()?.values.str("printer_model").to_string();
        let plate = self.store.resolve(&model).ok()?.values.str("default_bed_type").to_string();
        (!plate.is_empty()).then_some(plate)
    }
}

/// A plate nobody picked, among `fits` (the plates every job material suits, in `PLATES`
/// order): the printer's own default, else Textured PEI, else the first; "" when none fits.
fn default_plate(fits: &[String], printer_default: &str) -> String {
    [printer_default, "Textured PEI Plate"].into_iter().find(|p| fits.iter().any(|f| f == p)).or(fits.first().map(String::as_str)).unwrap_or_default().to_string()
}

/// The build volume and nozzle reaches described by a printer preset; a resin printer's
/// screen and height.
fn machine_of(name: &str, values: &Config) -> Result<Machine, MachineError> {
    if fab_sla::printer::is_resin(values) {
        return fab_sla::printer::resin_machine(name, values).map_err(|detail| MachineError::ResinSpec { preset: name.into(), detail });
    }
    let invalid = |key| MachineError::InvalidKey { preset: name.into(), key };
    let bounds = |points: &[(f64, f64)], key: &'static str| -> Result<Rect, MachineError> {
        if points.len() < 3 || points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
            return Err(invalid(key));
        }
        let mut rect = Rect::new(f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &(x, y) in points {
            rect.min[0] = rect.min[0].min(x);
            rect.min[1] = rect.min[1].min(y);
            rect.max[0] = rect.max[0].max(x);
            rect.max[1] = rect.max[1].max(y);
        }
        if rect.width() <= 0.0 || rect.depth() <= 0.0 {
            return Err(invalid(key));
        }
        Ok(rect)
    };
    let points = values.points("printable_area");
    let count: usize = values.get("printable_area").map(|v| v.as_vec().iter().map(|s| s.split(',').count()).sum()).unwrap_or(0);
    if points.len() != count {
        return Err(invalid("printable_area"));
    }
    let bed = bounds(&points, "printable_area")?;
    let max_height = parse_num(values.str("printable_height")).filter(|h| *h > 0.0).ok_or_else(|| invalid("printable_height"))?;
    let count = values.vec_len("nozzle_diameter");
    if count == 0 {
        return Err(invalid("nozzle_diameter"));
    }
    // Without per-extruder limits (the key missing or empty) every nozzle reaches the whole volume.
    let areas = values.point_groups("extruder_printable_area");
    let areas = (!areas.iter().all(|g| g.is_empty())).then_some(areas);
    let heights = values.get("extruder_printable_height").map(|v| v.as_vec()).unwrap_or_default();
    let heights = (!heights.iter().all(|h| h.trim().is_empty())).then_some(heights);
    let mut nozzles = Vec::with_capacity(count);
    for e in 0..count {
        let reach = match &areas {
            Some(areas) => bounds(areas.get(e).ok_or_else(|| invalid("extruder_printable_area"))?, "extruder_printable_area")?,
            None => bed,
        };
        let height = match &heights {
            Some(heights) => heights.get(e).and_then(|h| parse_num(h)).filter(|h| *h > 0.0).ok_or_else(|| invalid("extruder_printable_height"))?,
            None => max_height,
        };
        nozzles.push(Nozzle { name: nozzle_name(count, e), reach, max_height: height });
    }
    // Areas no part may cover: the bed's excluded area and the nozzle-wrap detection area,
    // one polygon each (none when the key is empty).
    let mut keep_out = Vec::new();
    for key in ["bed_exclude_area", "wrapping_exclude_area"] {
        let points = values.points(key);
        if !points.is_empty() {
            keep_out.push(bounds(&points, key)?);
        }
    }
    // The toolhead's clearance for printing by object (0 when the preset leaves it out:
    // the by-object check then refuses).
    let num = |key: &str| parse_num(values.str(key)).filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(0.0);
    let clearance = Clearance {
        max_radius: num("extruder_clearance_max_radius"),
        height_to_rod: num("extruder_clearance_height_to_rod"),
        height_to_lid: num("extruder_clearance_height_to_lid"),
        dist_to_rod: num("extruder_clearance_dist_to_rod"),
    };
    // The places filaments feed the nozzles from: the profile's, else the family's layout.
    use makepad_fab_settings::family::{self, Spools};
    let spools = family::of(values).ok_or_else(|| MachineError::UnsupportedFamily { preset: name.into() })?.spools;
    // A head's own spool is labelled by its unit's letters (A1, B1, … Z1, AA1): the trays'
    // numbering has letters for `UNITS` units.
    if spools == Spools::OnePerHead && count > fab_plate::machine::UNITS {
        return Err(MachineError::TooManyHeads { preset: name.into() });
    }
    let named = values.get("fab_material_slots").map(|v| v.as_vec()).unwrap_or_default();
    let slots = if named.iter().all(|s| s.trim().is_empty() || s.trim() == "nil") {
        use fab_plate::machine::{Slot, SlotPath};
        match spools {
            Spools::Units => Machine::dual_nozzle_slots(),
            Spools::OnePerHead => {
                (0..count).map(|head| Slot {
                    nozzle: head,
                    tray: colours::tray_text(TrayId { ams: head as u8, slot: 0 }),
                    path: SlotPath::Own,
                }).collect()
            }
        }
    } else {
        Machine::parse_slots(&named, count).map_err(|detail| {
            // A prefix fails from the first bad entry onward, including a duplicate tray.
            let (mut lo, mut hi) = (1, named.len());
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if Machine::parse_slots(&named[..mid], count).is_ok() { lo = mid + 1; } else { hi = mid; }
            }
            MachineError::InvalidMaterialSlots { preset: name.into(), slot_index: Some(lo), raw_entry: Some(named[lo - 1].trim().into()), detail }
        })?
    };
    Ok(Machine { name: name.into(), technology: fab_plate::machine::Technology::Filament, bed, max_height, nozzles, keep_out, clearance, slots })
}

/// Fab's own job: the machine facts of the plate's printer (bed, both
/// nozzles' reach and heights), option defaults for the rest.
fn defaults_setup(s: &PrintSettings, machine: &Machine, nf: usize) -> JobSetup {
    let mut m = Preset { name: DEFAULT_MACHINE.into(), kind: "machine".into(), ..Default::default() };
    let n = machine.nozzles.len().max(1);
    let v = &mut m.values;
    v.set_vec("printable_area", machine.bed.corners());
    // Fab's default printer's one keep-out zone is its nozzle-wrap detection area.
    v.set_vec("wrapping_exclude_area", machine.keep_out.first().map(Rect::corners).unwrap_or_default());
    v.set_str("printable_height", format!("{}", machine.max_height));
    for (key, value) in [
        ("extruder_clearance_max_radius", machine.clearance.max_radius),
        ("extruder_clearance_height_to_rod", machine.clearance.height_to_rod),
        ("extruder_clearance_height_to_lid", machine.clearance.height_to_lid),
        ("extruder_clearance_dist_to_rod", machine.clearance.dist_to_rod),
    ] { v.set_str(key, value.to_string()); }
    v.set_vec("extruder_printable_area", machine.nozzles.iter().map(|z| z.reach.corners().join(",")).collect());
    v.set_vec("extruder_printable_height", machine.nozzles.iter().map(|z| format!("{}", z.max_height)).collect());
    v.set_vec("nozzle_diameter", vec!["0.4".into(); n]);
    v.set_vec("extruder_type", vec!["Direct Drive".into(); n]);
    // Firmware tool numbers per extruder: the right nozzle is tool 0.
    v.set_vec("physical_extruder_map", (0..n).map(|i| format!("{}", n - 1 - i)).collect());
    // Motion limits of a fast CoreXY toolhead (normal and silent mode).
    for (k, val) in [
        ("machine_max_speed_x", "1000"),
        ("machine_max_speed_y", "1000"),
        ("machine_max_speed_z", "30"),
        ("machine_max_speed_e", "120"),
        ("machine_max_acceleration_x", "20000"),
        ("machine_max_acceleration_y", "20000"),
        ("machine_max_acceleration_z", "1500"),
        ("machine_max_acceleration_e", "5000"),
        ("machine_max_acceleration_extruding", "20000"),
        ("machine_max_acceleration_retracting", "5000"),
        ("machine_max_acceleration_travel", "9000"),
        ("machine_max_jerk_x", "9"),
        ("machine_max_jerk_y", "9"),
        ("machine_max_jerk_z", "3"),
        ("machine_max_jerk_e", "2.5"),
    ] {
        v.set_vec(k, vec![val.into(), val.into()]);
    }
    let mut process = Preset { name: DEFAULT_PROCESS.into(), kind: "process".into(), ..Default::default() };
    for (k, val) in [
        // The wall generator every vendor process for this machine uses.
        ("wall_generator", "classic"),
        ("outer_wall_speed", "150"),
        ("inner_wall_speed", "250"),
        ("sparse_infill_speed", "250"),
        ("internal_solid_infill_speed", "220"),
        ("top_surface_speed", "150"),
        ("gap_infill_speed", "150"),
        ("initial_layer_speed", "50"),
        ("initial_layer_infill_speed", "80"),
        ("travel_speed", "400"),
        ("default_acceleration", "8000"),
        ("outer_wall_acceleration", "4000"),
        ("travel_acceleration", "9000"),
    ] {
        process.values.set_vec(k, vec![val.into()]);
    }
    for (k, val) in [("layer_height", "0.2"), ("sparse_infill_density", "15%"), ("sparse_infill_pattern", "gyroid"), ("wall_loops", "2"), ("support_type", "tree(auto)")] {
        process.values.set_str(k, val);
    }
    let mut filament = Preset { name: DEFAULT_FILAMENT.into(), kind: "filament".into(), ..Default::default() };
    for (k, val) in [("filament_max_volumetric_speed", "18"), ("filament_density", "1.24"), ("nozzle_temperature", "220"), ("nozzle_temperature_initial_layer", "220"), ("filament_type", "PLA")] {
        filament.values.set_vec(k, vec![val.into()]);
    }
    for (_, key) in PLATES {
        filament.values.set_vec(key, vec!["55".into()]);
        filament.values.set_vec(&format!("{key}_initial_layer"), vec!["55".into()]);
    }
    let mut flex = Preset { name: DEFAULT_FLEX_FILAMENT.into(), kind: "filament".into(), ..Default::default() };
    for (k, val) in [
        ("filament_type", "TPU"),
        ("filament_density", "1.21"),
        ("nozzle_temperature", "225"),
        ("nozzle_temperature_initial_layer", "225"),
        // Soft filament buckles when pushed fast or pulled back far.
        ("filament_max_volumetric_speed", "3"),
        ("filament_retraction_length", "0.4"),
        ("filament_retraction_speed", "20"),
        ("fan_min_speed", "60"),
        ("fan_max_speed", "100"),
    ] {
        flex.values.set_vec(k, vec![val.into()]);
    }
    for (_, key) in PLATES {
        flex.values.set_vec(key, vec!["40".into()]);
        flex.values.set_vec(&format!("{key}_initial_layer"), vec!["40".into()]);
    }
    JobSetup {
        machine: m,
        process,
        filaments: (0..nf).map(|i| if s.materials.get(i).is_some_and(|m| m.preset == DEFAULT_FLEX_FILAMENT) { flex.clone() } else { filament.clone() }).collect(),
        filament_map: vec![1; nf],
        nozzle_volume_type: vec!["Standard".into(); n],
        bed_type: s.plate.clone(),
        filament_map_mode: "Manual".into(),
        filament_colours: vec![None; nf],
    }
}

/// Where the prime tower goes: the free spot nearest the back middle that
/// all nozzles reach, clear of every part and keep-out zone.
fn tower_spot(plate: &Plate, machine: &Machine, size: f64) -> [f64; 2] {
    let pad = 6.0;
    let boxes: Vec<[f64; 4]> = plate
        .parts
        .iter()
        .map(|p| {
            let b = p.bounds();
            [b.min[0] - pad, b.min[1] - pad, b.max[0] + pad, b.max[1] + pad]
        })
        .chain(machine.keep_out.iter().map(|r| [r.min[0], r.min[1], r.max[0], r.max[1]]))
        .collect();
    let lo_x = machine.nozzles.iter().map(|n| n.reach.min[0]).fold(machine.bed.min[0], f64::max) + 5.0;
    let hi_x = machine.nozzles.iter().map(|n| n.reach.max[0]).fold(machine.bed.max[0], f64::min) - size - 5.0;
    let lo_y = machine.nozzles.iter().map(|n| n.reach.min[1]).fold(machine.bed.min[1], f64::max) + 5.0;
    let hi_y = machine.nozzles.iter().map(|n| n.reach.max[1]).fold(machine.bed.max[1], f64::min) - size - 15.0;
    let want = [(machine.bed.min[0] + machine.bed.max[0]) * 0.5 - size * 0.5, hi_y];
    let mut best: Option<([f64; 2], f64)> = None;
    let mut y = lo_y;
    while y <= hi_y {
        let mut x = lo_x;
        while x <= hi_x {
            let r = [x, y, x + size, y + size];
            let clear = boxes.iter().all(|b| r[2] <= b[0] || r[0] >= b[2] || r[3] <= b[1] || r[1] >= b[3]);
            if clear {
                let d = (x - want[0]).powi(2) + (y - want[1]).powi(2);
                if best.map_or(true, |(_, bd)| d < bd) {
                    best = Some(([x, y], d));
                }
            }
            x += 5.0;
        }
        y += 5.0;
    }
    best.map(|b| b.0).unwrap_or(want)
}

/// What a calibration test part is made for: the job's nozzle and layer height, and the first
/// filament as it prints now (its preset with any stored calibration). Reads preset files:
/// call off the UI thread.
pub fn coupon_setup(s: &PrintSettings, catalog: Option<&Catalog>, effective: Option<&EffectiveResults>) -> fab_calibrate::CouponSetup {
    let mut cs = fab_calibrate::CouponSetup { layer: s.layer_height.max(0.05), ..Default::default() };
    let filament = s.materials.first().map(|f| f.preset.clone()).unwrap_or_default();
    if let Some(cat) = catalog {
        if let Some(n) = cat.store.resolve(&s.machine).ok().and_then(|m| parse_num(m.values.raw("nozzle_diameter", 0))) {
            cs.nozzle = n;
        }
        if let Ok(p) = cat.store.resolve(&filament) {
            let v = &p.values;
            if !v.raw("filament_type", 0).is_empty() {
                cs.material = v.raw("filament_type", 0).to_string();
            }
            cs.flow_ratio = parse_num(v.raw("filament_flow_ratio", 0)).filter(|f| *f > 0.0).unwrap_or(cs.flow_ratio);
            cs.nozzle_temp = parse_num(v.raw("nozzle_temperature", 0)).filter(|t| *t > 0.0).unwrap_or(cs.nozzle_temp);
        }
    }
    let measured = |name| effective.and_then(|r| r.get(name));
    use fab_calibrate::results::names;
    cs.flow_ratio = measured(names::FLOW_RATIO).unwrap_or(cs.flow_ratio);
    cs.nozzle_temp = measured(names::NOZZLE_TEMP).unwrap_or(cs.nozzle_temp);
    cs.c_xy = measured(names::C_XY).unwrap_or((0.875 * cs.nozzle).max(0.2));
    cs
}

/// The plate's heat-set inserts (`insert(.., melt: ..)`) as steps after the print: one per size
/// and part, with the job tool (0-based) the part prints in. Cost: O(inserts × parts), once per
/// slice job.
pub(crate) fn melt_steps(plate: &fab_plate::Plate) -> Vec<(fab::print::PreviewMelt, usize)> {
    let mut out: Vec<(fab::print::PreviewMelt, usize)> = Vec::new();
    for e in &plate.excluded {
        let Some((insert, melt)) = e.insert.as_ref().and_then(|i| Some((i, i.melt.as_ref()?))) else { continue };
        let Some(host) = plate.parts.iter().find(|p| p.object == insert.into) else { continue };
        let tool = (host.filament as usize).max(1) - 1;
        match out.iter_mut().find(|(m, t)| m.size == melt.size && m.into == host.name && *t == tool) {
            Some((m, _)) => m.count += 1,
            None => out.push((fab::print::PreviewMelt { size: melt.size.clone(), count: 1, into: host.name.clone(), iron: 0 }, tool)),
        }
    }
    out
}

/// A preview's steps after the print ([`melt_steps`]), each with its iron at `iron(tool)` (the
/// print temperature of the job tool's filament; 0 when not known), and the summary row that
/// lists them. The settled slice and the live estimate both say them.
pub(crate) fn add_melts(pv: &mut fab::print::PrintPreview, melts: &[(fab::print::PreviewMelt, usize)], iron: impl Fn(usize) -> Option<f64>) {
    pv.melts = melts.iter().map(|(m, tool)| {
        let iron = iron(*tool).filter(|t| *t > 0.0);
        fab::print::PreviewMelt { iron: iron.map_or(0, |t| t.round() as u32), ..m.clone() }
    }).collect();
    if !pv.melts.is_empty() {
        let what: Vec<String> = pv.melts.iter().map(|m| format!("{} × {} into {}", m.count, m.size, m.into)).collect();
        pv.summary.push(("Melt in after".to_string(), what.join(" · ")));
    }
}

fn unmapped_colour() -> [f32; 4] {
    let [r, g, b] = fab_plate::UNMAPPED_RGB;
    [r, g, b, 1.0]
}

/// Only a linked printer can report the spool colour shown by a preview.
fn reported_tool_colours(state: &PrintState) -> Vec<[f32; 4]> {
    state.settings.materials.iter().map(|m| {
        state.target_printer().and_then(|_| state.colors.layout.tray(colours::Position { head: m.nozzle, tray: m.tray? }))
            .and_then(|t| t.colour).unwrap_or_else(unmapped_colour)
    }).collect()
}

/// The same job tool has two appearances. Only used print colours compete for its
/// model swatch, in project order. An offline loadout never supplies a material RGB.
pub(crate) fn tool_colours(ev: &Evaluated, trays: Option<&[[f32; 4]]>) -> ToolColours {
    let mut names = HashMap::new();
    let mut count = trays.map_or(1, |t| t.len().max(1));
    for (i, part) in ev.plate.parts.iter().enumerate() {
        let tool = part.filament.max(1) as usize;
        count = count.max(tool);
        if let Some(name) = ev.part_color(i) {
            names.insert(name, tool - 1);
        }
        for paint in part.paint.iter().flat_map(|p| &p.colors) {
            let slot = paint.filament.unwrap_or(part.filament).max(1) as usize;
            count = count.max(slot);
            if let Some(name) = paint.color.as_deref() {
                names.insert(name, slot - 1);
            }
        }
    }
    let mut model = vec![None; count];
    let mut material = vec![unmapped_colour(); count];
    let mut shared = vec![false; count];
    for c in &ev.colors {
        let Some(&i) = names.get(c.name.as_str()) else { continue };
        if model[i].is_some() {
            shared[i] = true;
        } else {
            let [r, g, b] = fab_model::eval::design_color(std::slice::from_ref(c), &c.name);
            model[i] = Some([r, g, b, 1.0]);
        }
        if ev.printer_linked && trays.is_none() {
            if let Some(&[r, g, b]) = ev.mapped.inks.get(&c.name) {
                material[i] = [r, g, b, 1.0];
            }
        }
    }
    if let Some(trays) = trays {
        material[..trays.len()].copy_from_slice(trays);
    }
    for (i, part) in ev.plate.parts.iter().enumerate() {
        model[part.filament.max(1) as usize - 1].get_or_insert_with(|| {
            let Some(name) = ev.part_color(i) else { return part.color };
            if ev.colour_mode == fab_plate::ColourMode::Model { return part.color; }
            let [r, g, b] = fab_model::eval::design_color(&ev.colors, name);
            [r, g, b, 1.0]
        });
    }
    ToolColours {
        model: model.into_iter().map(|c| c.unwrap_or([0.8, 0.8, 0.78, 1.0])).collect(),
        material,
        shared_tools: shared.iter().enumerate().filter_map(|(i, &many)| many.then_some(i)).collect(),
    }
}

/// Does a nozzle print two materials of this tool → nozzle map?
fn swaps_on_a_nozzle(map: &[u32]) -> bool {
    map.iter().enumerate().any(|(i, n)| map[..i].contains(n))
}

#[cfg(test)]
fn resolve_setup(s: &PrintSettings, catalog: Option<&Catalog>, plate: &Plate, machine: &Machine) -> Result<JobSetup, String> {
    resolve_tools_with(s, catalog, None, plate, machine, None).map_err(|e| e.redacted_message())
}

/// [`resolve_setup`], with `kept` of only those of the job's tools (0-based, ascending), each on
/// its own nozzle: the ones a slice printed in.
fn resolve_tools(s: &PrintSettings, catalog: Option<&Catalog>, calibration: &EffectiveCalibration, plate: &Plate, machine: &Machine, kept: Option<&[usize]>) -> Result<JobSetup, SetupError> {
    resolve_tools_with(s, catalog, Some(calibration), plate, machine, kept)
}

/// A job takes the latest calibration measurements. The settings panel uses the preset values.
fn resolve_tools_with(s: &PrintSettings, catalog: Option<&Catalog>, calibration: Option<&EffectiveCalibration>, plate: &Plate, machine: &Machine, kept: Option<&[usize]>) -> Result<JobSetup, SetupError> {
    if s.use_installed && catalog.is_none() {
        return Err(SetupError::Machine(MachineError::CatalogUnavailable));
    }
    if s.plate.is_empty() {
        return Err(SetupError::Validation(NO_PLATE_FITS.into()));
    }
    let (_, bed_temp_key) = PLATES.iter().find(|(name, _)| *name == s.plate).ok_or_else(|| SetupError::Validation(format!("Unknown bed plate {}", s.plate)))?;
    // The job's tools: its materials, and any a plate part or its paint asks for beyond them.
    let painted = plate.parts.iter().flat_map(|p| p.paint.iter().flat_map(|sp| sp.colors.iter().filter_map(|c| c.filament))).max().unwrap_or(0) as usize;
    let nf = plate.parts.iter().map(|p| p.filament as usize).max().unwrap_or(1).max(painted).max(s.materials.len()).max(1);
    let mut setup = match catalog {
        Some(cat) => {
            let resolve = |n: &str, role| cat.store.resolve(n).map_err(|detail| SetupError::ResolvePreset { role, preset: n.into(), detail });
            let mut filaments = Vec::new();
            for i in 0..nf {
                let f = s.materials.get(i).map(|f| f.preset.clone()).unwrap_or_default();
                if f.is_empty() {
                    return Err(SetupError::Validation(format!("material {} has no filament preset: its tray reports none, and the installed profiles select none", i + 1)));
                }
                filaments.push(resolve(&f, PresetRole::Filament)?);
            }
            let machine = resolve(&s.machine, PresetRole::Printer)?;
            makepad_fab_settings::family::of_profile(&machine.values).map_err(|msg| SetupError::Validation(msg.into()))?;
            let nozzle_volume_type = makepad_fab_settings::profiles::nozzle_flow_types(&machine, cat.selection.as_ref());
            JobSetup {
                machine,
                process: resolve(&s.process, PresetRole::Process)?,
                filaments,
                filament_map: vec![1; nf],
                nozzle_volume_type,
                bed_type: s.plate.clone(),
                filament_map_mode: "Manual".into(),
                filament_colours: vec![None; nf],
            }
        }
        None => defaults_setup(s, machine, nf),
    };
    let nozzles = setup.extruder_count();
    // Tool → nozzle: its material's position (the tray's nozzle), never chosen apart from it.
    // A tool past the materials (none mapped yet) prints on its part's nozzle.
    for i in 0..nf {
        let nozzle = s.materials.get(i).map(|m| m.nozzle)
            .or_else(|| plate.parts.iter().find(|p| p.filament as usize == i + 1).and_then(|p| p.nozzle))
            .unwrap_or(0);
        if nozzle >= nozzles {
            return Err(SetupError::Validation(format!("material {} prints on the {} nozzle, but the printer has {nozzles}", i + 1, if nozzle == 1 { "right" } else { "left" })));
        }
        setup.filament_map[i] = nozzle as u32 + 1;
        setup.filament_colours[i] = s.materials.get(i).map(|f| colour_hex(f.color));
        // A material on a dedicated path shares none with the others: its changes purge nothing.
        if s.materials.get(i).is_some_and(|m| m.dedicated) {
            setup.filaments[i].values.set_str("fab_dedicated_path", "1");
        }
    }
    // The panel takes only PRINT_SETTINGS and nozzle_diameter. The measured temperature,
    // flow and pressure advance belong to the slice, which still reads its current results.
    if let Some(calibration) = calibration {
        for (i, f) in setup.filaments.iter_mut().enumerate() {
            let preset = s.materials.get(i).map(|f| f.preset.as_str()).unwrap_or("");
            if let Some(results) = calibration.for_filament(preset) {
                fab_calibrate::apply::apply_filament_effective(results, &mut f.values);
            }
        }
    }
    // The project's global settings on top of the process. A filament's own value is
    // per slot, so it goes on the slot's preset.
    for (k, v) in &plate.settings {
        if makepad_fab_settings::options::options().defs.get(k.as_str()).is_some_and(|d| d.preset == makepad_fab_settings::options::PresetKind::Filament) {
            for f in &mut setup.filaments {
                f.values.set_str(k, v);
            }
        } else {
            setup.process.values.set_str(k, v);
        }
    }
    // Every material suits the plate: it sets a bed temperature for it (0: it does not).
    for (i, f) in setup.filaments.iter().enumerate() {
        if !makepad_fab_settings::machine::filament_suits_plate(f.values.bool("fab_bed_unheated"), f.values.f64(bed_temp_key)) {
            return Err(SetupError::Validation(format!("Material {} ({}) has no bed temperature for the {}: pick another plate", i + 1, f.name, s.plate)));
        }
    }
    let p = &mut setup.process.values;
    if nf > 1 {
        let width = if p.has("prime_tower_width") { p.f64("prime_tower_width").max(20.0) } else { 60.0 };
        let at = tower_spot(plate, machine, width);
        p.set_vec("wipe_tower_x", vec![format!("{:.1}", at[0])]);
        p.set_vec("wipe_tower_y", vec![format!("{:.1}", at[1])]);
    }
    let mut setup = match kept {
        Some(kept) => setup.keep(kept),
        None => setup,
    };
    // A tower is for a nozzle changing material: head changes alone need none, whatever the
    // profile says. The project's own setting still decides.
    if !swaps_on_a_nozzle(&setup.filament_map) && !plate.settings.iter().any(|(k, _)| k == "enable_prime_tower") {
        setup.process.values.set_str("enable_prime_tower", "0");
    }
    Ok(setup)
}

/// A settled slice as the Print editor's result: the plate's printability on the sliced
/// layers and moves, and the preview of every move (on the engine's job, never the UI); a live
/// slice's with its parts' beads in their frames (`part_offsets`, [`build_preview_of_layers`]).
pub fn finish_sliced(job: &crate::live_slice::PrintJob, r: &Arc<makepad_fab_slice::live::Settled>, part_offsets: Arc<[[f32; 2]]>) -> Sliced {
    mark_test_slice("fab.test_print.slice.end", job, job.gen);
    let (s, machine, gen) = (&job.settings, &job.machine, job.gen);
    let setup = &r.setup;
    if gen != 0 {
        Cx::post_action(PrintEvent::Progress { gen, progress: 0.95, stage: "Building the preview".to_string() });
    }
    let mut preview = build_preview_of_layers(&r.layers, &r.timeline, job.palettes().for_tools(&r.tools), machine, &r.stats, part_offsets);
    let pv = Arc::get_mut(&mut preview).expect("unpublished preview");
    pv.part_objects = job.objects.clone();
    pv.tools = r.tools.clone();
    piece_figures(pv, piece_reads(job.tests.as_ref(), r.layers.records(), &r.stats));
    pv.gcode_key = Some(r.gcode.hash());
    let report = r.report.clone();
    pv.markers = issue_markers(&report);
    for f in report.plate.iter().flat_map(|p| &p.filaments) {
        pv.summary.push((format!("Filament {} cost", f.filament), format!("{:.2} · peak {:.2} mm³/s", f.cost, f.peak_flow_mm3_s)));
    }
    pv.printability = Arc::new(report);
    // The inserts to melt in after the print, the iron at the print temperature of the filament
    // their part prints in: the slice's tool that is that job tool.
    add_melts(pv, &job.melts, |tool| r.tools.iter().position(|&t| t == tool).map(|k| r.job.fil("nozzle_temperature", k)));
    // The slice's tools are the job's that print.
    let trays = r.tools.iter().map(|&t| s.materials.get(t).and_then(|m| m.tray)).collect();
    let checked = match &job.catalog {
        Some(cat) => gate_profile(cat, setup, &job.head_envelope).and_then(|profile| match fab_printer_link::safety::check_gcode(&r.gcode.text()?, &profile) {
            Ok(facts) => Ok(Checked { facts, profile }),
            Err(e) => Err(e.message()),
        }),
        None => Err("Fab defaults have no printer start sequence: slice with your installed printer profile to print".into()),
    };
    if let Some(pv) = Arc::get_mut(&mut preview) {
        nonplanar_preview(pv, &r.nonplanar, &checked);
    }
    let print_colours = r.tools.iter().enumerate().map(|(slot, &tool)| {
        s.materials.get(tool).map(|m| m.color).unwrap_or_else(|| {
            let hex = r.job.cfg.raw("filament_colour", slot).trim_start_matches('#');
            u32::from_str_radix(hex, 16).map(colours::linear_of).unwrap_or([0.8, 0.8, 0.78, 1.0])
        })
    }).collect();
    Sliced { print_colours, settled: r.clone(), name: job.name.clone(), printer_model: setup.machine.values.str("printer_model").to_string(), preview, head: Toolhead::of(machine), dual: machine.nozzles.len() > 1, trays, used: r.stats.used.clone(), checked }
}

/// The safety check's printer: the fixed limits of the printer model, from the system
/// preset the job's machine preset descends from (never a user preset's edits or the
/// project's overrides). Keys the machine does not have (filament_diameter, volumetric
/// speeds, temperatures) come one per job filament, in filament order, from its presets.
fn gate_profile(cat: &Catalog, setup: &JobSetup, head_envelope: &Path) -> Result<fab_printer_link::safety::MachineProfile, String> {
    gate_profile_of(cat, system_machine(setup), &setup.filaments, head_envelope)
}

/// The system preset a job's machine preset descends from.
fn system_machine(setup: &JobSetup) -> &str {
    if setup.machine.system_parent.is_empty() { &setup.machine.name } else { &setup.machine.system_parent }
}

fn gate_profile_of(cat: &Catalog, name: &str, filaments: &[Preset], head_envelope: &Path) -> Result<fab_printer_link::safety::MachineProfile, String> {
    let system = cat.store.resolve(name).map_err(|e| format!("the printer's system profile {name}: {e}"))?;
    let get = |k: &str| {
        let m = system.values.get(k).map(|v| v.as_vec()).unwrap_or_default();
        if !m.is_empty() { return m; }
        filaments.iter().filter_map(|f| f.values.get(k).map(|v| v.as_vec()).and_then(|v| v.into_iter().next())).collect()
    };
    let templates = filaments.iter().flat_map(|f| ["filament_start_gcode", "filament_end_gcode"].into_iter().map(move |k| (k.to_string(), f.values.raw(k, 0).to_string()))).collect();
    let mut profile = fab_printer_link::safety::MachineProfile::from_settings(&get, templates).map_err(|e| e.message())?;
    // The user's measured head, if installed (the check decides whether it may allow non-planar moves).
    profile.head = crate::head::installed_from(head_envelope);
    Ok(profile)
}

/// The whole live slice's preview with the planner's times (no G-code), built as the time model
/// makes its records ([`makepad_fab_slice::live::RecordTaker`]): each part goes in as it
/// comes, its walls stacked a layer behind, so little is left once the estimate is done. A test
/// plate keeps its records for its pieces' figures, which read the estimate's totals.
pub struct TimedPreview {
    b: PreviewBuilder,
    kept: Option<Vec<Vec<MoveRecord>>>,
    /// The nozzles' targets the records' `temps` name, as they came.
    temps: Vec<Vec<i16>>,
    /// The runs the growing preview holds ([`Self::grown`]).
    grown: usize,
}

impl TimedPreview {
    /// `part_offsets`: where each part's frame sits on the plate, the beads in their frames
    /// ([`build_preview_of_layers`]).
    pub fn new(machine: &Machine, pieces: bool, part_offsets: Arc<[[f32; 2]]>) -> Self {
        let mut b = PreviewBuilder::new(machine);
        b.part_offsets = part_offsets;
        TimedPreview { b, kept: pieces.then(Vec::new), temps: Vec::new(), grown: 0 }
    }

    /// The time model's next records, in print order, and the entries of the nozzles' targets
    /// made since the last; their buffer back to be filled again, but a test plate's.
    pub fn feed(&mut self, part: Vec<MoveRecord>, temps: Vec<Vec<i16>>) -> Option<Vec<MoveRecord>> {
        self.temps.extend(temps);
        self.b.feed(&part);
        match &mut self.kept {
            Some(kept) => {
                kept.push(part);
                None
            }
            None => Some(part),
        }
    }

    /// The preview as far as it has grown, its length and summary those of the estimate `e`
    /// its records make again, once the layers stacked since the last ([`PreviewBuilder::stack_closed`])
    /// are as many as it held: each holds twice the last's, so all of them copy as much as the
    /// whole preview at most. None till then.
    pub fn grown(&mut self, e: &makepad_fab_slice::live::Estimate, colours: &ToolColours, part_objects: &Arc<[String]>) -> Option<Arc<PrintPreview>> {
        let runs = self.b.stacked;
        if runs == 0 || runs < self.grown {
            return None;
        }
        self.b.publish_runs(runs);
        self.grown += runs;
        self.b.temps = Arc::new(self.temps.clone());
        let mut preview = self.b.grown_preview(Some(&e.timeline), colours.for_tools(&e.tools), &e.stats);
        let pv = Arc::get_mut(&mut preview).expect("unpublished preview");
        pv.part_objects = part_objects.clone();
        pv.tools = e.tools.clone();
        Some(preview)
    }

    /// The preview, once the estimate `e` is done: it plays and has the print's summary; its
    /// issues stay the live slice's.
    pub fn preview(mut self, e: &makepad_fab_slice::live::Estimate, colours: ToolColours, part_objects: Arc<[String]>, tests: Option<&makepad_fab_slice::live::MakeInput>) -> Arc<PrintPreview> {
        let reads = self.kept.take().and_then(|kept| piece_reads(tests, kept.into_iter().flatten(), &e.stats));
        self.b.temps = Arc::new(self.temps);
        let mut preview = self.b.preview(Some(&e.timeline), colours.for_tools(&e.tools), &e.stats);
        let pv = Arc::get_mut(&mut preview).expect("unpublished preview");
        pv.part_objects = part_objects;
        pv.tools = e.tools.clone();
        piece_figures(pv, reads);
        preview
    }
}

/// A test plate's pieces and each one's share of its slice, read from the slice's records.
fn piece_reads(tests: Option<&makepad_fab_slice::live::MakeInput>, records: impl Iterator<Item = MoveRecord>, stats: &makepad_fab_gcode::writer::Stats) -> Option<(Arc<piece::Pieces>, piece::PieceReads)> {
    let pieces = tests.and_then(|make| make().pieces)?;
    let read = piece::read_pieces(records, stats, &pieces);
    Some((pieces, read))
}

/// A test plate's slice: each piece's share of it ([`piece_reads`]).
fn piece_figures(pv: &mut PrintPreview, reads: Option<(Arc<piece::Pieces>, piece::PieceReads)>) {
    let Some((pieces, read)) = reads else { return };
    pv.shared = (read.shared_seconds, read.shared_grams);
    pv.pieces = read.pieces.into_iter().map(|p| fab::print::PieceFigures {
        objects: pieces.parts.iter().filter(|q| q.test == p.test).map(|q| q.part.object.clone()).collect(),
        name: p.name,
        seconds: p.seconds,
        grams: p.grams,
        support_grams: p.support_grams,
        brim_grams: p.brim_grams,
        bed: [p.bed_min, p.bed_max],
        layers: p.layers,
        footprint: p.footprint,
        height_over_footprint: p.height_over_footprint,
    }).collect();
}

/// The flight recorder's line for a test plate's slice.
fn mark_test_slice(what: &str, job: &crate::live_slice::PrintJob, at: u64) {
    if job.tests.is_some() {
        makepad_error_log::flight::mark_ab(what, &job.name, at, job.gen);
    }
}

/// The whole Print path in one call (tests): resolve, slice, check, finish.
#[cfg(test)]
fn run_slice(gen: u64, s: &PrintSettings, catalog: Option<&Arc<Catalog>>, plate: &Plate, machine: &Machine, name: &str) -> Result<Sliced, String> {
    let setup = resolve_setup(s, catalog.map(|c| &**c), plate, machine)?;
    let res = makepad_fab_slice::plate::slice_plate_painted_with(&setup, plate, &[], &|_, _| {})?;
    let job = crate::live_slice::PrintJob { gen, head_envelope: crate::dirs::FabDirs::system().head_envelope, settings: s.clone(), colours: s.materials.iter().map(|m| m.color).collect(), model_colours: Vec::new(), shared_tools: Vec::new(), machine: machine.clone(), name: name.to_string(), objects: plate.parts.iter().map(|p| p.object.clone()).collect(), check: None, fallback: None, catalog: catalog.filter(|_| s.use_installed).cloned(), tests: None, melts: melt_steps(plate) };
    Ok(finish_test_slice(job, setup, res, plate))
}

#[cfg(test)]
fn finish_test_slice(job: crate::live_slice::PrintJob, setup: JobSetup, res: makepad_fab_slice::SliceResult, plate: &Plate) -> Sliced {
    let materials = fab_printability::Materials::from_job(&res.job);
    let mut report = fab_printability::analyse_plate(&job.machine, plate, &materials);
    fab_printability::analyse_slice(&job.machine, plate, &materials, res.layers(), &res.timeline, &mut report);
    let mut timeline = res.timeline;
    let layers = makepad_fab_gcode::layers::LayerTimeline::from_timeline(&mut timeline, None);
    let settled = makepad_fab_slice::live::Settled { gcode: makepad_fab_slice::gcode_text::GcodeText::new(res.gcode), timeline, layers, stats: res.stats, report, tools: (0..setup.filaments.len()).collect(), setup: Arc::new(setup), transformed: false, sliced: Vec::new(), nonplanar: Vec::new(), job: res.job, objects: res.objects, layer_filaments: res.layer_filaments };
    finish_sliced(&job, &Arc::new(settled), Arc::from([]))
}

/// The print colours on the trays, for the printer inspection (chat and agents).
pub fn colours_json(m: &Mapping) -> makepad_strict_json::Value {
    use makepad_strict_json::{obj, s, Value};
    Value::Arr(m.rows.iter().map(|r| obj(vec![
        ("name", s(&r.name)),
        ("used", Value::Bool(r.used)),
        ("nozzle", r.pos.map_or(Value::Null, |p| s(colours::head_word(&m.layout.heads, p.head)))),
        ("tray", r.pos.map_or(Value::Null, |p| s(p.tray_text()))),
        ("material", r.tray.as_ref().and_then(|t| t.material.as_deref()).map_or(Value::Null, s)),
        ("saved", Value::Bool(r.how == colours::How::Saved)),
        ("moved", r.moved.as_ref().filter(|m| !m.stays).map_or(Value::Null, |m| s(m.why()))),
        ("warnings", Value::Arr(r.warnings.iter().map(|w| s(w.text())).collect())),
    ])).collect())
}

/// Fab's colour per extrusion role (the Feature legend).
pub fn role_colour(r: Role) -> [f32; 4] {
    let c = match r {
        Role::None => [0.55, 0.55, 0.55],
        Role::OuterWall => [0.96, 0.45, 0.32],
        Role::InnerWall => [0.72, 0.86, 0.30],
        Role::OverhangWall => [0.22, 0.42, 0.96],
        Role::SparseInfill => [0.82, 0.30, 0.66],
        Role::InternalSolidInfill => [0.55, 0.38, 0.88],
        Role::TopSurface => [0.92, 0.20, 0.24],
        Role::BottomSurface => [0.20, 0.64, 0.88],
        Role::Bridge => [0.20, 0.84, 0.82],
        Role::InternalBridge => [0.56, 0.88, 0.94],
        Role::GapFill => [0.94, 0.94, 0.94],
        Role::Ironing => [0.95, 0.58, 0.72],
        Role::Skirt => [0.12, 0.66, 0.56],
        Role::Brim => [0.18, 0.76, 0.62],
        Role::Support => [0.32, 0.80, 0.32],
        Role::SupportInterface => [0.20, 0.56, 0.26],
        Role::SupportTransition => [0.48, 0.72, 0.36],
        Role::PrimeTower => [0.78, 0.72, 0.56],
        Role::FloatingVerticalShell => [0.56, 0.56, 0.78],
        Role::Flush => [0.86, 0.74, 0.48],
        Role::Custom => [0.50, 0.80, 0.80],
    };
    [c[0], c[1], c[2], 1.0]
}

static PREVIEW_IDS: AtomicU64 = AtomicU64::new(1);

/// Where the idle nozzle waits next to the printing one: the toolhead's
/// nominal geometry (the printer calibrates the real offset; the slicer
/// writes both in the same coordinates). The idle nozzle stands above the
/// printing one by the nozzles' difference in printable height.
#[derive(Clone, Copy)]
struct Toolhead {
    /// X of the right nozzle minus X of the left one (mm).
    offset_x: f32,
    lift: f32,
}

impl Toolhead {
    fn of(machine: &Machine) -> Toolhead {
        let off = match machine.nozzles.as_slice() {
            [l, r, ..] => (r.reach.min[0] - l.reach.min[0]) as f32,
            _ => 0.0,
        };
        let lift = match machine.nozzles.as_slice() {
            [l, r, ..] => (r.max_height - l.max_height).abs() as f32,
            _ => 0.0,
        };
        Toolhead { offset_x: off, lift }
    }
}

/// A stretch of the print no bead draws: a record that lays nothing or leaves the head where a
/// bead has it (a retract or unretract, a wait, a seam mark, a printer routine, a pause, a
/// filament change, an extrusion that lays nothing), with the time model's times.
#[derive(Clone, Copy, Debug, PartialEq)]
struct GapRow {
    t0: f64,
    t1: f64,
    p0: [f32; 3],
    p1: [f32; 3],
    kind: MoveKind,
    role: Role,
    flags: u16,
    /// The commanded speed of an extrusion that lays nothing (mm/s), else none.
    speed: f32,
}

impl GapRow {
    fn of(m: &MoveRecord) -> GapRow {
        GapRow { t0: m.t_start, t1: m.t_end, p0: m.p0, p1: m.p1, kind: m.kind, role: m.role, flags: m.flags, speed: if m.kind == MoveKind::Extrude { m.f_cmd } else { 0.0 } }
    }
}

/// What the head holds from `t` on, as the records say: the nozzles' targets (an entry of the
/// temperature table), the bed's, the part fan, the filament and the nozzle printing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct HeadState {
    t: f64,
    temps: u32,
    bed: i16,
    fan: u8,
    filament: u8,
    nozzle: u8,
}

impl HeadState {
    fn of(m: &MoveRecord) -> HeadState {
        HeadState { t: m.t_start, temps: m.temps, bed: m.t_bed, fan: m.fan_part, filament: m.filament, nozzle: m.nozzle }
    }

    /// Whether it holds what `other` holds, whenever each starts.
    fn holds(&self, other: &HeadState) -> bool {
        (self.temps, self.bed, self.fan, self.filament, self.nozzle) == (other.temps, other.bed, other.fan, other.filament, other.nozzle)
    }
}

/// The preview's playback: where the head is and what it does at a time. Along a bead it moves
/// at one pace from the bead's start to its end; the stretches no bead draws are [`GapRow`]s,
/// and what it holds (temperatures, fan, filament, nozzle) [`HeadState`]s.
struct BeadTimeline {
    beads: BeadStreams,
    travel: RetainedInstances,
    rows: Vec<GapRow>,
    states: Vec<HeadState>,
    /// Where each part's frame sits, for a framed preview's beads ([`PreviewBuilder::part_offsets`]).
    part_offsets: Arc<[[f32; 2]]>,
    head: Toolhead,
    dual: bool,
    /// The machine's nozzles.
    heads: usize,
    /// The nozzles' targets the states' `temps` name.
    temps: Arc<Vec<Vec<i16>>>,
}

/// What plays at a time: a bead's instance or a row.
enum Playing {
    Bead([f32; PREVIEW_SLOTS]),
    Row(GapRow),
}

impl Playing {
    /// When it starts and ends (s): a bead as the shader takes it.
    fn span(&self) -> (f64, f64) {
        match self {
            Playing::Bead(s) => (fab::print::bead::t0(s) as f64, fab::print::bead::t1(s) as f64),
            Playing::Row(r) => (r.t0, r.t1),
        }
    }
}

fn doing(kind: MoveKind, role: Role, flags: u16) -> String {
    match kind {
        MoveKind::Extrude => role.name().to_string(),
        MoveKind::Travel => "Travel".into(),
        MoveKind::Retract => "Retract".into(),
        MoveKind::Unretract => "Unretract".into(),
        MoveKind::Wipe => "Wipe".into(),
        MoveKind::ZHop => "Z hop".into(),
        MoveKind::Dwell => "Wait".into(),
        MoveKind::FirmwareMacro if flags & flags::NOZZLE_CHANGE != 0 => "Nozzle change".into(),
        MoveKind::FirmwareMacro => "Printer routine".into(),
        MoveKind::Seam => "Seam".into(),
        MoveKind::Pause => "Pause".into(),
        MoveKind::ColorChange => "Filament change".into(),
    }
}

/// What a bead's move does: its role, or the move that prints nothing.
fn bead_doing(s: &[f32]) -> String {
    let k = fab::print::bead::kind(s) % kind::MODE_STRIDE;
    let id = stack::role(fab::print::bead::role(s)) as u8;
    match k {
        k if k == kind::EXTRUDE => Role::ALL.iter().find(|r| **r as u8 == id).map_or(Role::None, |r| *r).name().to_string(),
        k if k == kind::WIPE => "Wipe".into(),
        k if k == kind::ZHOP => "Z hop".into(),
        _ => "Travel".into(),
    }
}

/// `p0` to `p1` at `f` (0..1) of the way, `p1` itself at the end.
fn along(p0: [f32; 3], p1: [f32; 3], f: f32) -> [f32; 3] {
    if f >= 1.0 { p1 } else { std::array::from_fn(|i| p0[i] + (p1[i] - p0[i]) * f) }
}

/// How far (0..1) `t` is into `t0..t1`: at its end when it takes no time.
fn fraction(t: f64, t0: f64, t1: f64) -> f32 {
    if t1 > t0 { ((t - t0) / (t1 - t0)).clamp(0.0, 1.0) as f32 } else { 1.0 }
}

impl BeadTimeline {
    /// What plays at `t`. The beads and travel moves go one after another: of them, the latest
    /// to start by then (a bead ends where the next starts but for its times' rounding, so an
    /// earlier one never plays again). Of it and the latest row to start by then, the later to
    /// start plays while it runs, else the other while that runs (a row may sit inside a bead's
    /// stretch: a wait, a seam mark the bead goes over; the bead plays on after it), else the
    /// later to end holds at its end. A bead goes before a row that starts with it.
    fn playing(&self, t: f64) -> Option<Playing> {
        let started = [
            self.beads.last_started(t),
            fab::print::started_by(&self.travel, t).checked_sub(1).and_then(|i| fab::print::instance(&self.travel, i)),
        ];
        let bead = started.into_iter().flatten()
            .max_by(|a, b| (fab::print::bead::t0(a), fab::print::bead::t1(a)).partial_cmp(&(fab::print::bead::t0(b), fab::print::bead::t1(b))).expect("bead times are numbers"));
        let row = self.rows.partition_point(|r| r.t0 <= t).checked_sub(1).map(|i| self.rows[i]);
        Some(match (bead, row) {
            (Some(b), Some(r)) => {
                let (start, end) = (fab::print::bead::t0(&b) as f64, fab::print::bead::t1(&b) as f64);
                match (t < end, t < r.t1) {
                    (true, true) if r.t0 > start => Playing::Row(r),
                    (true, _) => Playing::Bead(b),
                    (false, true) => Playing::Row(r),
                    (false, false) if r.t1 >= end => Playing::Row(r),
                    (false, false) => Playing::Bead(b),
                }
            }
            (Some(b), None) => Playing::Bead(b),
            (None, r) => Playing::Row(r?),
        })
    }
}

impl PrintTimeline for BeadTimeline {
    fn now(&self, t: f64) -> PrintNow {
        let Some(playing) = self.playing(t) else { return PrintNow::default() };
        let state = self.states.get(self.states.partition_point(|s| s.t <= t).saturating_sub(1)).copied().unwrap_or_default();
        let (t0, t1) = playing.span();
        let (pos, doing, speed) = match &playing {
            Playing::Bead(s) => {
                let mut p = along([s[0], s[1], s[2]], [s[4], s[5], s[6]], fraction(t, t0, t1));
                if let Some(o) = fab::print::bead_part(s).and_then(|part| self.part_offsets.get(part)) {
                    p[0] += o[0];
                    p[1] += o[1];
                }
                (p, bead_doing(s), fab::print::bead::value(s))
            }
            Playing::Row(r) => (along(r.p0, r.p1, fraction(t, t0, t1)), doing(r.kind, r.role, r.flags), r.speed),
        };
        let active = (state.nozzle as usize).min(1);
        let mut nozzles = [pos, pos];
        if self.dual {
            let other = 1 - active;
            let dx = if active == 0 { self.head.offset_x } else { -self.head.offset_x };
            nozzles[other] = [pos[0] + dx, pos[1], pos[2] + self.head.lift];
        }
        PrintNow {
            nozzles,
            active,
            head: state.nozzle as usize,
            doing,
            filament: state.filament,
            // Two at least, as a two-nozzle head's line reads them.
            nozzle_temps: {
                let targets = self.temps.get(state.temps as usize).map_or(&[][..], Vec::as_slice);
                (0..self.heads.max(2)).map(|n| targets.get(n).copied().unwrap_or(0)).collect()
            },
            bed_temp: state.bed,
            fan: state.fan,
            speed,
        }
    }
}

/// The moves as preview instances (arcs as chords, [`CHORD_SAGITTA`]),
/// with the layer index, legend and summary.
#[cfg(test)]
pub fn build_preview(
    moves: &[MoveRecord],
    timeline: &TimeModel,
    filament_colors: Vec<[f32; 4]>,
    machine: &Machine,
    stats: &makepad_fab_gcode::writer::Stats,
) -> Arc<PrintPreview> {
    let mut b = PreviewBuilder::new(machine);
    b.feed(moves);
    b.preview(Some(timeline), ToolColours { model: filament_colors.clone(), material: filament_colors, ..Default::default() }, stats)
}

/// The preview of a settled or timed slice: its records stay the layer timeline's. A live
/// slice's (`part_offsets` not empty: where each part's frame sits) has its parts' beads in their
/// frames, each part's layer its own segments, for the live view's tiles to share.
fn build_preview_of_layers(
    layers: &makepad_fab_gcode::layers::LayerTimeline,
    timeline: &TimeModel,
    colours: ToolColours,
    machine: &Machine,
    stats: &makepad_fab_gcode::writer::Stats,
    part_offsets: Arc<[[f32; 2]]>,
) -> Arc<PrintPreview> {
    let mut b = PreviewBuilder::new(machine);
    b.temps = layers.nozzle_temps.clone();
    b.part_offsets = part_offsets;
    for (chunk, &t0) in layers.chunks.iter().zip(&layers.start) {
        b.place(t0, [0.0; 2], None, chunk.moves.iter());
    }
    b.preview(Some(timeline), colours, stats)
}

/// What Print commits about a slice, besides its package; `accepted`: the printability errors the
/// person printed it anyway with.
fn job_meta(sliced: &Sliced, destination: &PrinterChoice, snapshot: Option<&fab_printer_link::Snapshot>, options: &fab_printer_link::PrintOptions, accepted: Vec<jobs::Accepted>) -> JobMeta {
    let (r, created) = (&sliced.settled, jobs::wall_now());
    JobMeta {
        id: JobMeta::new_id(&sliced.name, created),
        printer: destination.id(),
        virtual_printer: matches!(destination, PrinterChoice::Virtual(_)) || snapshot.is_some_and(|p| p.virtual_printer),
        serial_suffix: snapshot.and_then(|p| p.serial_suffix.clone()),
        name: sliced.name.clone(),
        created,
        planned: sliced.preview.total,
        prepare: r.stats.prepare_time,
        layers: sliced.preview.max_layer() + 1,
        max_z: r.stats.max_z,
        tool_changes: r.timeline.tool_changes,
        filament_mm: r.stats.filament_mm.clone(),
        filament_g: r.stats.filament_g.clone(),
        used: sliced.used.clone(),
        trays: sliced.trays.clone(),
        colours: sliced.print_colours.clone(),
        unknown_spool_tools: sliced.preview.colours.material.iter().zip(&sliced.print_colours).enumerate()
            .filter_map(|(i, (shown, printed))| (*shown == unmapped_colour() && shown != printed).then_some(i)).collect(),
        model_colours: sliced.preview.colours.model.clone(),
        shared_colour_tools: sliced.preview.colours.shared_tools.clone(),
        labels: r.stats.label_ids.clone(),
        flow_calibration: options.flow_calibration,
        timelapse: options.timelapse,
        head_offset_x: sliced.head.offset_x,
        head_lift: sliced.head.lift,
        dual: sliced.dual,
        printer_model: sliced.printer_model.clone(),
        machine_preset: system_machine(&r.setup).to_string(),
        filament_presets: r.setup.filaments.iter().map(|f| f.name.clone()).collect(),
        accepted,
        pauses: sliced.preview.pauses.clone(),
        melts: sliced.preview.melts.clone(),
    }
}

/// A job's preview, from its package: the G-code through the time model the writer feeds every
/// line through, then the same preview build as any slice. So it is what the printer has.
fn preview_of_package(package: &[u8], meta: &JobMeta) -> Result<Arc<PrintPreview>, String> {
    let gcode = fab_printer_link::package_gcode(&meta.printer_model, package)?;
    let text = std::str::from_utf8(&gcode).map_err(|_| "the G-code is not text".to_string())?;
    let mut cfg = Config::new();
    for (key, value) in fab_printer_link::safety::header_config(text) {
        let value = makepad_fab_settings::config::parse_text(&key, &value);
        cfg.set(&key, value);
    }
    let heads = cfg.vec_len("nozzle_diameter");
    let mut model = makepad_fab_gcode::process::Processor::new(&makepad_fab_settings::machine::Job::new(cfg));
    model.set_object_labels(&meta.labels);
    for line in text.lines() {
        model.line(line);
    }
    let mut timeline = model.finish();
    let stats = makepad_fab_gcode::writer::Stats {
        total_time: meta.planned,
        prepare_time: meta.prepare,
        model_time: meta.planned - meta.prepare,
        layers: meta.layers as usize,
        max_z: meta.max_z,
        filament_mm: meta.filament_mm.clone(),
        filament_mm3: Vec::new(),
        filament_g: meta.filament_g.clone(),
        used: meta.used.clone(),
        label_ids: meta.labels.clone(),
        first_layer_time: 0.0,
    };
    let mut b = PreviewBuilder::with_head(Toolhead { offset_x: meta.head_offset_x, lift: meta.head_lift }, meta.dual, heads);
    b.temps = Arc::new(std::mem::take(&mut timeline.nozzle_temps));
    for part in std::mem::take(&mut timeline.parts) {
        b.feed(&part);
    }
    let mut material = meta.colours.clone();
    for &slot in &meta.unknown_spool_tools {
        if let Some(c) = material.get_mut(slot) { *c = unmapped_colour(); }
    }
    Ok(b.preview(Some(&timeline), ToolColours { material, model: meta.model_colours.clone(), shared_tools: meta.shared_colour_tools.clone() }, &stats))
}

/// A queued job's package from the disk, checked against the printer's installed profile.
fn job_check(catalog: &Catalog, dir: &Path, id: &str, meta: &JobMeta, head_envelope: &Path) -> Result<fab_printer_link::safety::ValidatedJob, String> {
    let package = jobs::read_package(dir, id).map_err(|e| format!("Fab's copy of this job can't be read: {e}"))?;
    let filaments = meta.filament_presets.iter().map(|name| catalog.store.resolve(name)).collect::<Result<Vec<_>, _>>()?;
    let profile = gate_profile_of(catalog, &meta.machine_preset, &filaments, head_envelope)?;
    fab_printer_link::safety::validate_job(package, &profile, &meta.name).map_err(|e| e.message())
}

fn remove_job_files(dir: PathBuf, id: String) {
    crate::live_slice::run_shown("fab job remove", move || {
        if let Err(e) = jobs::remove(&dir, &id) { log!("fab jobs: {id} could not be removed: {e}"); }
        #[cfg(test)]
        Cx::post_action(PrintEvent::JobFilesRemoved(id));
    });
}

fn connected(snapshot: &fab_printer_link::Snapshot) -> Result<(), String> {
    if snapshot.status == fab_printer_link::ConnectionStatus::Connected {
        return Ok(());
    }
    Err(format!("The printer is not connected: {}.", snapshot.status.label()))
}

/// Why the printer can't start a job now, whichever one.
fn printer_can_start(snapshot: &fab_printer_link::Snapshot, options: &fab_printer_link::PrintOptions) -> Result<(), String> {
    connected(snapshot)?;
    if snapshot.job.as_ref().is_some_and(|j| j.stage.active()) {
        return Err("A job is already on its way to the printer.".into());
    }
    if let Some(why) = fab_printer_link::job::printer_ready(&snapshot.state) { return Err(why); }
    if let Some(last @ ("FINISH" | "FAILED")) = snapshot.state.gcode_state.as_deref() {
        if !options.plate_clear {
            return Err(format!("Confirm the plate is clear first: the printer shows its last print as {}.", if last == "FINISH" { "finished" } else { "failed" }));
        }
    }
    Ok(())
}

/// Why this printer's trays and report don't fit the checked file: every used tool needs a loaded
/// tray, and nozzles, materials and spool ratings must agree.
fn trays_fit(snapshot: &fab_printer_link::Snapshot, facts: &fab_printer_link::safety::JobFacts, trays: &[Option<TrayId>], used: &[usize], options: &fab_printer_link::PrintOptions) -> Result<(), String> {
    for &i in used {
        let tray = trays.get(i).copied().flatten().ok_or_else(|| format!("Material {} has no tray: pick one in the Colours list.", i + 1))?;
        if !snapshot.state.trays().any(|(_, t)| t.id == Some(tray) && t.present != Some(false)) {
            return Err(format!("Tray {} is empty or not on {}: load it, or pick another tray in the Colours list.", colours::tray_text(tray), snapshot.name));
        }
    }
    fab_printer_link::job::job_fits(&snapshot.state, facts, trays, used, options).map_or(Ok(()), Err)
}

/// What a preview sums over its moves.
struct PreviewSums {
    bounds: [[f32; 3]; 2],
    speed: (f32, f32),
    role_mm: std::collections::HashMap<u8, f64>,
    role_s: std::collections::BTreeMap<u8, f64>,
    modes: Vec<fab::print::ModeStats>,
    max_z_rate: f32,
}

impl Default for PreviewSums {
    fn default() -> Self {
        PreviewSums { bounds: [[f32::MAX; 3], [f32::MIN; 3]], speed: (f32::MAX, 0.0), role_mm: Default::default(), role_s: Default::default(), modes: Vec::new(), max_z_rate: 0.0 }
    }
}

/// The newest instance grows over `m` when `m` continues it (the same look, joined end to end)
/// and every point it passes stays within [`CHORD_SAGITTA`] of the longer chord: a curved wall
/// sliced into tiny moves is drawn with the beads the eye can tell apart. `mid` is the middle of
/// an arc `m` drawn as one chord.
fn extend_bead(data: &mut [f32], run: &mut Vec<[f32; 3]>, m: &MoveRecord, mid: Option<[f32; 3]>, look: &[f32; PREVIEW_SLOTS]) -> bool {
    /// Bounds the check per move.
    const MAX_RUN: usize = 64;
    let Some(start) = data.len().checked_sub(PREVIEW_SLOTS) else { return false };
    if run.is_empty() || run.len() >= MAX_RUN || run.last() != Some(&m.p0) {
        return false;
    }
    let bead = &mut data[start..];
    if !fab::print::bead::same_look(bead, look) {
        return false;
    }
    let a = [bead[0], bead[1], bead[2]];
    let d = [m.p1[0] - a[0], m.p1[1] - a[1], m.p1[2] - a[2]];
    let dd = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let off_chord = |p: &[f32; 3]| {
        let v = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
        let f = if dd > 0.0 { ((v[0] * d[0] + v[1] * d[1] + v[2] * d[2]) / dd).clamp(0.0, 1.0) } else { 0.0 };
        let e = [v[0] - d[0] * f, v[1] - d[1] * f, v[2] - d[2] * f];
        e[0] * e[0] + e[1] * e[1] + e[2] * e[2] > CHORD_SAGITTA * CHORD_SAGITTA
    };
    if run.iter().chain(&mid).any(off_chord) {
        return false;
    }
    bead[4..7].copy_from_slice(&m.p1);
    run.extend(mid);
    run.push(m.p1);
    true
}

/// The newest instance's duration, to `t_end` where moves extended it ([`extend_bead`]): packed
/// once it takes no more.
fn close_bead(data: &mut [f32], extended: &mut Option<f64>) {
    if let Some(t_end) = extended.take() {
        let start = data.len() - PREVIEW_SLOTS;
        let bead = &mut data[start..];
        let dur = t_end as f32 - bead[3];
        fab::print::bead::set_dur(bead, dur);
    }
}

/// How far (mm) a preview chord may leave its arc or the moves it stands for.
const CHORD_SAGITTA: f32 = 0.02;

/// The chords an arc move draws with and its point at a fraction of the sweep. Chords within a
/// twentieth of a bead of the arc: small radii stay round, big ones take long chords, and an
/// arc that short takes one.
fn arc_chords(m: &MoveRecord) -> (usize, impl Fn(f32) -> [f32; 3] + '_) {
    let r = ((m.p0[0] - m.center[0]).powi(2) + (m.p0[1] - m.center[1]).powi(2)).sqrt();
    let chord = (8.0 * r * CHORD_SAGITTA).sqrt().max(0.1);
    let n = ((m.sweep.abs() * r / chord).ceil() as usize).clamp(1, 128);
    let a0 = (m.p0[1] - m.center[1]).atan2(m.p0[0] - m.center[0]);
    (n, move |f: f32| [m.center[0] + r * (a0 + m.sweep * f).cos(), m.center[1] + r * (a0 + m.sweep * f).sin(), m.p0[2] + (m.p1[2] - m.p0[2]) * f])
}

/// One part's layer records, made for its tile.
pub struct StreamRecords {
    pub moves: Vec<MoveRecord>,
    pub shift: [f32; 2],
    pub object: u16,
}

/// One layer's beads at each part's placement, independent of the playback clock, the
/// surface's, the lining's, then the core's, and how many of them are in each.
pub fn layer_beads(machine: &Machine, parts: Vec<StreamRecords>) -> (Vec<f32>, [u32; 3]) {
    let mut builder = PreviewBuilder::new(machine);
    for part in parts {
        builder.place(0.0, part.shift, Some(part.object), part.moves.into_iter());
        builder.close_run();
    }
    builder.flush();
    let (beads, _) = builder.published.as_mut().expect("flushed").publish();
    let counts = beads.0.each_ref().map(|s| s.count() as u32);
    let mut data: Vec<f32> = beads.each().flatten().copied().collect();
    for bead in data.chunks_exact_mut(PREVIEW_SLOTS) {
        bead[3] = 0.0;
        fab::print::bead::set_dur(bead, 0.0);
    }
    (data, counts)
}

/// The side of a wall a role prints: the outside (outer and overhang walls) or inside it.
fn wall_side(role: u8) -> Option<bool> {
    match role {
        r if r == Role::OuterWall as u8 || r == Role::OverhangWall as u8 => Some(true),
        r if r == Role::InnerWall as u8 => Some(false),
        _ => None,
    }
}

/// A wall bead: its side, where `bead` is a printed wall's.
fn wall_bead(bead: &[f32]) -> Option<bool> {
    (fab::print::bead::kind(bead) % kind::MODE_STRIDE == kind::EXTRUDE).then(|| wall_side(stack::role(fab::print::bead::role(bead)) as u8)).flatten()
}

/// Whether an instance draws as a move that prints nothing (travel, a wipe): the preview's
/// travel stream, not its beads.
fn travel_bead(bead: &[f32]) -> bool {
    let k = fab::print::bead::kind(bead) % kind::MODE_STRIDE;
    k == kind::TRAVEL || k == kind::WIPE || k == kind::ZHOP
}

/// What feeding records carries from one call to the next ([`PreviewBuilder::feed`]): the run of
/// instances being made, until its layer ends ([`PreviewBuilder::close_run`]).
struct OpenRun {
    /// Its layer: a record of another closes it.
    layer: Option<u32>,
    beads: Vec<f32>,
    /// The points the newest instance has swallowed so far (see `extend_bead`).
    run: Vec<[f32; 3]>,
    /// The newest extrusion's instance while extrusions go on from it: only adjacent extrusions
    /// join at their shared end.
    previous_extrude: Option<usize>,
    /// The last move's look and its packed lanes: the moves after it that look the same reuse them.
    looks: (Bead, [f32; PREVIEW_SLOTS]),
    /// The end time of the newest instance while moves extend it ([`close_bead`]).
    extended: Option<f64>,
    /// Each bead's end time as its records have it (s): its packed duration rounds, and the beads
    /// of its tips ([`fab::print::split_tips`]) take their shares of the time before that.
    ends: Vec<f64>,
    /// Its beads inside parts closed in on every side (`flags::CORE`) as stretches of bead
    /// indices, each the lining's or the core's: the publication puts them in their streams
    /// ([`PreviewBuilder::flush`]).
    inside: Vec<(std::ops::Range<u32>, BeadStream)>,
}

impl Default for OpenRun {
    fn default() -> Self {
        OpenRun { layer: None, beads: Vec::new(), run: Vec::new(), previous_extrude: None, looks: (Bead::default(), Bead::default().pack()), extended: None, ends: Vec::new(), inside: Vec::new() }
    }
}

impl OpenRun {
    /// The stream its newest bead goes in.
    fn newest_stream(&self) -> BeadStream {
        match self.inside.last() {
            Some((r, stream)) if r.end as usize * PREVIEW_SLOTS == self.beads.len() => *stream,
            _ => BeadStream::Surface,
        }
    }
}

/// The instances one run of records made (a layer's, or a part's on a layer), whatever their
/// kind, in the records' order: joining a bead to the one before reads this order.
struct PendingRun {
    beads: Vec<f32>,
    /// Its lining's and core's stretches ([`OpenRun::inside`]).
    inside: Vec<(std::ops::Range<u32>, BeadStream)>,
}

/// The floats of a published segment of preview instances (16 MB). A publication of a whole
/// print is many of them, each made once its share of the runs is in, so a big print's instances
/// are held once and this much more, not copied whole into one buffer.
const SEGMENT_FLOATS: usize = 1 << 22;

/// Instances gathered into segments of [`SEGMENT_FLOATS`] at most; `by_part_layer`: a segment
/// also holds only one part's run of beads on one layer, so a part's layer is whole segments
/// that another publication (a live tile) can hold by reference.
#[derive(Default)]
struct SegmentsBuilder {
    done: Vec<InstanceSegment>,
    open: Vec<f32>,
    by_part_layer: bool,
    /// The open segment's part and layer (its slot's bits).
    key: Option<(Option<usize>, u32)>,
}

impl SegmentsBuilder {
    fn by_part_layer() -> Self {
        SegmentsBuilder { by_part_layer: true, ..Default::default() }
    }

    fn push(&mut self, bead: &[f32]) {
        if self.by_part_layer {
            let key = Some((fab::print::bead_part(bead), fab::print::bead::layer(bead).to_bits()));
            if self.key != key {
                self.close();
                self.key = key;
            }
        }
        if self.open.len() + bead.len() > SEGMENT_FLOATS {
            self.close();
        }
        // A whole print's stream fills segments of the size; a part's layer takes its own.
        if self.open.capacity() == 0 && !self.by_part_layer {
            self.open.reserve_exact(SEGMENT_FLOATS);
        }
        self.open.extend_from_slice(bead);
    }

    fn close(&mut self) {
        if !self.open.is_empty() {
            self.done.push(InstanceSegment::new(std::mem::take(&mut self.open).into()));
        }
    }

    /// The instances so far, the open segment closed: the next go on in a segment of their own.
    fn publish(&mut self) -> RetainedInstances {
        self.close();
        RetainedInstances::from_segments(PREVIEW_SLOTS, self.done.clone()).expect("whole instances")
    }
}

/// A preview's layers, its length and how far it has grown ([`PrintPreview::grown`]), and its
/// playback's rows and holds ([`BeadTimeline`]).
struct Played {
    layers: Vec<PreviewLayer>,
    total: f64,
    grown: Option<f64>,
    rows: Vec<GapRow>,
    states: Vec<HeadState>,
}

/// What a builder has published of its runs ([`PreviewBuilder::flush`]): each stream's segments
/// and beads so far, the travel's, the layer entry of the newest bead and the runs of the beads.
struct Publication {
    streams: [SegmentsBuilder; 3],
    travel: SegmentsBuilder,
    counts: [u32; 3],
    /// The layer entry being published, and its layer as its beads hold it.
    at: Option<(usize, f32)>,
    blocks: fab::print::BlocksMaker,
}

impl Publication {
    /// `framed`: the beads in their parts' frames, a segment per part's run on a layer.
    fn new(framed: bool) -> Self {
        let segments = || if framed { SegmentsBuilder::by_part_layer() } else { SegmentsBuilder::default() };
        Publication { streams: std::array::from_fn(|_| segments()), travel: SegmentsBuilder::default(), counts: [0; 3], at: None, blocks: Default::default() }
    }

    /// The beads and travel so far.
    fn publish(&mut self) -> (BeadStreams, RetainedInstances) {
        (BeadStreams(self.streams.each_mut().map(SegmentsBuilder::publish)), self.travel.publish())
    }
}

/// The bounds (mm) of a [`WallLines`] grid's cell, which is twice the farthest its layer's walls
/// reach ([`STACK_REACH`] of their widest bead): small enough that a bead looks through a few
/// beads' worth of lines, and a fine nozzle's plate still has a small grid.
const WALL_CELL: (f32, f32) = (0.6, 2.4);
/// How far (in bead widths, at most half a cell) a wall in the next layer may stand beside a bead
/// and still be the layer above or below it in the wall: the inside's walls are a width or more
/// from the outside's, and the side is kept apart anyway.
const STACK_REACH: f32 = 1.0;
/// How far (in bead widths, at most half a cell) a bead of its own layer may lie beside a skin's
/// or a solid fill's and still hide part of its front: further, their sections stand apart.
const SIDE_REACH: f32 = 2.0;

/// One layer's walls as lines, gridded, so a bead of the layer below or above finds the wall
/// beside it ([`stack_walls`]).
pub struct WallLines {
    /// Start, unit direction, length, outside.
    lines: Vec<([f32; 2], [f32; 2], f32, bool)>,
    /// The cells' size (mm).
    cell: f32,
    origin: [i32; 2],
    size: [i32; 2],
    /// Per cell (row by row), its lines: `of[at[c]..at[c + 1]]`.
    at: Vec<u32>,
    of: Vec<u32>,
}

impl WallLines {
    /// The walls among one layer's moves, arcs by their preview chords.
    pub fn of_moves<'a>(moves: impl Iterator<Item = &'a MoveRecord>) -> Self {
        let (mut lines, mut width) = (Vec::new(), 0.0f32);
        for m in moves.filter(|m| m.kind == MoveKind::Extrude && m.e > 0.0 && m.width > 0.0) {
            let Some(outside) = wall_side(m.role as u8) else { continue };
            width = width.max(m.width);
            if m.flags & flags::ARC != 0 && m.sweep.abs() > 1e-6 {
                let (n, at) = arc_chords(m);
                for i in 0..n {
                    let (a, b) = (if i == 0 { m.p0 } else { at(i as f32 / n as f32) }, if i + 1 == n { m.p1 } else { at((i + 1) as f32 / n as f32) });
                    lines.push(([a[0], a[1]], [b[0], b[1]], outside));
                }
            } else {
                lines.push(([m.p0[0], m.p0[1]], [m.p1[0], m.p1[1]], outside));
            }
        }
        Self::grid(lines, width, STACK_REACH)
    }

    /// The walls among beads.
    fn of_beads<'a>(beads: impl Iterator<Item = &'a [f32]>) -> Self {
        let mut width = 0.0f32;
        let ends = beads.filter_map(|b| {
            let outside = wall_bead(b)?;
            width = width.max(fab::print::bead::section(b).0.abs());
            Some(([b[0], b[1]], [b[4], b[5]], outside))
        }).collect();
        Self::grid(ends, width, STACK_REACH)
    }

    /// Every printed bead among one layer's beads, for its skins' side neighbours ([`stack_sides`]).
    fn of_prints<'a>(beads: impl Iterator<Item = &'a [f32]>) -> Self {
        let mut width = 0.0f32;
        let ends = beads.filter(|b| fab::print::bead::kind(b) % kind::MODE_STRIDE == kind::EXTRUDE).map(|b| {
            width = width.max(fab::print::bead::section(b).0.abs());
            ([b[0], b[1]], [b[4], b[5]], false)
        }).collect();
        Self::grid(ends, width, SIDE_REACH)
    }

    /// `ends`' lines in cells of twice `reach` (in widths) of their widest bead, `width`.
    fn grid(ends: Vec<([f32; 2], [f32; 2], bool)>, width: f32, reach: f32) -> Self {
        let cell_mm = (2.0 * width * reach).clamp(WALL_CELL.0, WALL_CELL.1);
        let cell = |p: [f32; 2]| [(p[0] / cell_mm).floor() as i32, (p[1] / cell_mm).floor() as i32];
        let (mut lo, mut hi) = ([i32::MAX; 2], [i32::MIN; 2]);
        for (a, b, _) in &ends {
            for c in [cell(*a), cell(*b)] {
                lo = [lo[0].min(c[0]), lo[1].min(c[1])];
                hi = [hi[0].max(c[0]), hi[1].max(c[1])];
            }
        }
        if ends.is_empty() {
            return WallLines { lines: Vec::new(), cell: cell_mm, origin: [0; 2], size: [0; 2], at: vec![0], of: Vec::new() };
        }
        let size = [hi[0] - lo[0] + 1, hi[1] - lo[1] + 1];
        // Each line in the cells of its points half a cell apart: a point within `reach` of the
        // line is within `reach` and a quarter cell of one of them.
        let mut lines = Vec::with_capacity(ends.len());
        let mut pairs: Vec<(u32, u32)> = Vec::with_capacity(ends.len() * 2);
        for (i, (a, b, outside)) in ends.into_iter().enumerate() {
            let d = [b[0] - a[0], b[1] - a[1]];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
            let dir = if len > 1e-6 { [d[0] / len, d[1] / len] } else { [1.0, 0.0] };
            lines.push((a, dir, len, outside));
            let n = (len / (cell_mm * 0.5)).ceil() as usize;
            let mut last = u32::MAX;
            for k in 0..=n {
                let f = if n == 0 { 0.0 } else { k as f32 / n as f32 };
                let c = cell([a[0] + d[0] * f, a[1] + d[1] * f]);
                let c = ((c[1] - lo[1]) * size[0] + (c[0] - lo[0])) as u32;
                if c != last {
                    pairs.push((c, i as u32));
                    last = c;
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        let mut at = vec![0u32; (size[0] * size[1]) as usize + 1];
        for &(c, _) in &pairs {
            at[c as usize + 1] += 1;
        }
        for c in 1..at.len() {
            at[c] += at[c - 1];
        }
        WallLines { lines, cell: cell_mm, origin: lo, size, at, of: pairs.into_iter().map(|p| p.1).collect() }
    }

    /// How far (mm) the nearest wall of this layer on the same side as a bead from `a` to `b`, and
    /// running with it, stands to its right; `None` if no wall stands within reach.
    fn beside(&self, a: [f32; 2], b: [f32; 2], width: f32, outside: bool) -> Option<f32> {
        let d = [b[0] - a[0], b[1] - a[1]];
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if len < 1e-6 || self.lines.is_empty() {
            return None;
        }
        let dir = [d[0] / len, d[1] / len];
        let mid = [a[0] + d[0] * 0.5, a[1] + d[1] * 0.5];
        let reach = (width * STACK_REACH).min(self.cell * 0.5);
        // the cells a line's point within reach and a quarter cell of the bead's middle may be in
        let span = |k: usize| {
            let at = |v: f32| (v / self.cell).floor() as i32 - self.origin[k];
            let bound = reach + self.cell * 0.25;
            at(mid[k] - bound).max(0)..(at(mid[k] + bound) + 1).min(self.size[k])
        };
        let mut best: Option<(f32, f32)> = None;
        for y in span(1) {
            for x in span(0) {
                let k = (y * self.size[0] + x) as usize;
                for &i in &self.of[self.at[k] as usize..self.at[k + 1] as usize] {
                    let (p, ldir, llen, side) = self.lines[i as usize];
                    // within 30 degrees of the bead's run, either way round
                    if side != outside || (dir[0] * ldir[1] - dir[1] * ldir[0]).abs() > 0.5 {
                        continue;
                    }
                    let t = ((mid[0] - p[0]) * ldir[0] + (mid[1] - p[1]) * ldir[1]).clamp(0.0, llen);
                    let q = [p[0] + ldir[0] * t - mid[0], p[1] + ldir[1] * t - mid[1]];
                    let dist = (q[0] * q[0] + q[1] * q[1]).sqrt();
                    if dist <= reach && best.is_none_or(|(bd, _)| dist < bd) {
                        best = Some((dist, q[0] * dir[1] - q[1] * dir[0]));
                    }
                }
            }
        }
        best.map(|(_, right)| right)
    }

    /// How far (mm, across) the nearest line running with a bead from `a` to `b` lies to its right
    /// and to its left within [`SIDE_REACH`] of its width; a line in line with it (itself, the
    /// rest of its move) is none.
    fn sides(&self, a: [f32; 2], b: [f32; 2], width: f32) -> (Option<f32>, Option<f32>) {
        let d = [b[0] - a[0], b[1] - a[1]];
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if len < 1e-6 || self.lines.is_empty() {
            return (None, None);
        }
        let dir = [d[0] / len, d[1] / len];
        let mid = [a[0] + d[0] * 0.5, a[1] + d[1] * 0.5];
        let reach = (width * SIDE_REACH).min(self.cell * 0.5);
        let span = |k: usize| {
            let at = |v: f32| (v / self.cell).floor() as i32 - self.origin[k];
            let bound = reach + self.cell * 0.25;
            at(mid[k] - bound).max(0)..(at(mid[k] + bound) + 1).min(self.size[k])
        };
        let (mut right, mut left): (Option<f32>, Option<f32>) = (None, None);
        for y in span(1) {
            for x in span(0) {
                let k = (y * self.size[0] + x) as usize;
                for &i in &self.of[self.at[k] as usize..self.at[k + 1] as usize] {
                    let (p, ldir, llen, _) = self.lines[i as usize];
                    // within 30 degrees of the bead's run, either way round
                    if (dir[0] * ldir[1] - dir[1] * ldir[0]).abs() > 0.5 {
                        continue;
                    }
                    let t = ((mid[0] - p[0]) * ldir[0] + (mid[1] - p[1]) * ldir[1]).clamp(0.0, llen);
                    let q = [p[0] + ldir[0] * t - mid[0], p[1] + ldir[1] * t - mid[1]];
                    let across = q[0] * dir[1] - q[1] * dir[0];
                    if (q[0] * q[0] + q[1] * q[1]).sqrt() > reach || across.abs() < width * 0.25 {
                        continue;
                    }
                    let side = if across > 0.0 { &mut right } else { &mut left };
                    if side.is_none_or(|s| across.abs() < s) {
                        *side = Some(across.abs());
                    }
                }
            }
        }
        (right, left)
    }
}

/// Each wall bead's steps to the walls of the layers below and above it (`fab::print::stack`):
/// where the beads beside it in the wall stand, from the lines of those layers' walls.
pub fn stack_walls<'a>(beads: impl Iterator<Item = &'a mut [f32]>, below: Option<&WallLines>, above: Option<&WallLines>) {
    for bead in beads {
        stack_wall(bead, below, above);
    }
}

/// Each skin's and solid fill's bead's side neighbours (`fab::print::stack`): where the beads of its
/// own layer (`beads`, one run's) lie beside it, right and left, from their lines. Once a run, on
/// the worker that builds it.
pub fn stack_sides(beads: &mut [f32]) {
    let skin = |b: &[f32]| fab::print::bead::kind(b) % kind::MODE_STRIDE == kind::EXTRUDE && stack::sides(stack::role(fab::print::bead::role(b)));
    if !beads.chunks_exact(PREVIEW_SLOTS).any(skin) {
        return;
    }
    let lines = WallLines::of_prints(beads.chunks_exact(PREVIEW_SLOTS));
    for bead in beads.chunks_exact_mut(PREVIEW_SLOTS).filter(|b| skin(b)) {
        let width = fab::print::bead::section(bead).0.abs();
        let (right, left) = lines.sides([bead[0], bead[1]], [bead[4], bead[5]], width);
        let side = |d: Option<f32>| d.map_or(stack::NONE, |d| stack::side(d, width));
        let role = stack::role(fab::print::bead::role(bead));
        fab::print::bead::set_role(bead, stack::pack(role, side(right), side(left)));
    }
}

fn stack_wall(bead: &mut [f32], below: Option<&WallLines>, above: Option<&WallLines>) {
    let Some(outside) = wall_bead(bead) else { return };
    let (a, b, width) = ([bead[0], bead[1]], [bead[4], bead[5]], fab::print::bead::section(bead).0.abs());
    let step = |lines: Option<&WallLines>| lines.and_then(|l| l.beside(a, b, width, outside)).map_or(stack::NONE, |o| stack::step(o, width));
    let (below, above) = (step(below), step(above));
    let role = stack::role(fab::print::bead::role(bead));
    fab::print::bead::set_role(bead, stack::pack(role, below, above));
}

/// Live tiles share their bead chunks (each built in its part's frame, `part_offsets` placing
/// it), each part's lowest and highest layer where it is whole (`PrintPreview::part_layers`);
/// the playback timeline stays empty.
pub fn live_preview(machine: &Machine, colours: ToolColours, layers: Vec<PreviewLayer>, chunks: Vec<fab::print::LiveChunk>, part_layers: Vec<[f32; 2]>, part_offsets: Arc<[[f32; 2]]>, part_objects: Arc<[String]>) -> Arc<PrintPreview> {
    let mut preview = PreviewBuilder::new(machine).preview(None, colours, &Default::default());
    let p = Arc::get_mut(&mut preview).expect("new preview");
    p.layers = layers;
    p.chunks = chunks;
    p.part_layers = part_layers;
    p.part_offsets = part_offsets;
    p.part_objects = part_objects;
    p.roles = Role::ALL.iter().map(|r| PreviewRole { id: *r as u8, name: r.name().to_string(), color: role_colour(*r), seconds: 0.0, length_mm: 0.0 }).collect();
    preview
}

/// Beads and playback metadata built from placed record chunks.
struct PreviewBuilder {
    head: Toolhead,
    dual: bool,
    heads: usize,
    /// The nozzles' targets the records' `temps` name (their timeline's table).
    temps: Arc<Vec<Vec<i16>>>,
    /// What is published of the runs: the printed beads, the travel and wipe moves.
    published: Option<Publication>,
    /// The runs made since, each a layer's or a part's ([`PendingRun`]), and the one being made.
    pending: Vec<PendingRun>,
    open: OpenRun,
    /// The runs of `pending` whose walls step to their neighbours ([`Self::stack_closed`]), and
    /// the wall lines of the last of them (its layer) and of the run after it, made before their
    /// beads were stacked.
    stacked: usize,
    stacked_lines: Option<(u32, Option<WallLines>)>,
    next_lines: Option<Option<WallLines>>,
    layers: Vec<PreviewLayer>,
    /// The stretches no bead draws and what the head holds, in time order ([`BeadTimeline`]).
    rows: Vec<GapRow>,
    states: Vec<HeadState>,
    t: f64,
    sums: PreviewSums,
    /// Per plate part, where its frame sits on the plate (mm): the published beads of a part go
    /// in its frame, a segment per run of its beads on a layer (the live view's tiles of a settled
    /// slice share them). Empty: every bead on the plate, as the records are.
    part_offsets: Arc<[[f32; 2]]>,
}

impl PreviewBuilder {
    pub fn new(machine: &Machine) -> Self {
        Self::with_head(Toolhead::of(machine), machine.nozzles.len() > 1, machine.nozzles.len())
    }

    fn with_head(head: Toolhead, dual: bool, heads: usize) -> Self {
        PreviewBuilder { head, dual, heads, temps: Arc::default(), published: None, pending: Vec::new(), open: OpenRun::default(), stacked: 0, stacked_lines: None, next_lines: None, layers: Vec::new(), rows: Vec::new(), states: Vec::new(), t: 0.0, sums: PreviewSums::default(), part_offsets: Arc::from([]) }
    }

    /// Records after everything before (`t0` on the preview's clock, `shift` along the plate),
    /// placed, then fed ([`Self::feed`]).
    fn place(&mut self, t0: f64, shift: [f32; 2], object: Option<u16>, moves: impl Iterator<Item = MoveRecord>) {
        // The summing and the instances read them placed.
        let placed: Vec<MoveRecord> = moves.map(|mut m| {
            m.t_start += t0;
            m.t_end += t0;
            m.p0[0] += shift[0];
            m.p0[1] += shift[1];
            m.p1[0] += shift[0];
            m.p1[1] += shift[1];
            m.center[0] += shift[0];
            m.center[1] += shift[1];
            if let Some(object) = object {
                m.object = object;
            }
            m
        }).collect();
        self.feed(&placed);
    }

    /// Sums, instances, rows and holds of records on the preview's clock, at their place, after
    /// everything before. A run of instances goes on from one call to the next and closes where
    /// its layer ends ([`Self::close_run`]), the walls of the one before it then stacked
    /// ([`Self::stack_closed`]): the instances are the same however the records come.
    fn feed(&mut self, moves: &[MoveRecord]) {
        for (i, m) in moves.iter().enumerate() {
            if self.open.layer != Some(m.layer) {
                self.close_run();
                self.stack_closed(false);
                self.open.layer = Some(m.layer);
                // At most an instance a move but for an arc's chords: reserved, not touched.
                self.open.beads.reserve(moves[i..].iter().take_while(|r| r.layer == m.layer).count() * PREVIEW_SLOTS);
            }
            let held = HeadState::of(m);
            if self.states.last().is_none_or(|h| !h.holds(&held)) {
                self.states.push(held);
            }
            let s = &mut self.sums;
            let o = &mut self.open;
            if m.kind == MoveKind::Extrude && m.e > 0.0 {
                *s.role_s.entry(m.role as u8).or_default() += m.t_end - m.t_start;
                let zr = if m.flags & flags::SLOPED != 0 {
                    let d = [m.p1[0] - m.p0[0], m.p1[1] - m.p0[1], m.p1[2] - m.p0[2]];
                    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    if l > 1e-6 { m.f_cmd * d[2].abs() / l } else { 0.0 }
                } else { 0.0 };
                s.max_z_rate = s.max_z_rate.max(zr);
                let st = match s.modes.iter_mut().position(|x| x.mode == m.mode) {
                    Some(k) => &mut s.modes[k],
                    None => {
                        s.modes.push(fab::print::ModeStats { mode: m.mode, ..Default::default() });
                        s.modes.last_mut().unwrap()
                    }
                };
                st.time_s += m.t_end - m.t_start;
                st.filament_mm += m.e as f64;
                st.max_z_rate = st.max_z_rate.max(zr);
            }
            // A record that neither moves the head nor takes the filament back leaves the bead's
            // path whole: an unretract of what the G-code's resolution leaves of a segment (a
            // zigzag's turn on a curved edge), a dwell, a seam mark. A macro, pause or colour
            // change takes the head away.
            if matches!(m.kind, MoveKind::Unretract | MoveKind::Dwell | MoveKind::Seam) {
                self.rows.push(GapRow::of(m));
                continue;
            }
            let extrude = m.kind == MoveKind::Extrude && m.e > 0.0 && m.width > 0.0;
            // Inside a part closed in on every side: an inner wall its lining, a fill its core.
            let stream = match extrude && m.flags & flags::CORE != 0 && m.object != u16::MAX {
                false => BeadStream::Surface,
                true if m.role == Role::InnerWall => BeadStream::Lining,
                true => BeadStream::Core,
            };
            let mut continuing = o.previous_extrude.map_or(false, |start| {
                let bead = &o.beads[start..start + PREVIEW_SLOTS];
                extrude && start + PREVIEW_SLOTS == o.beads.len() && bead[4..7] == m.p0
                    && fab::print::bead::layer(bead) == m.layer as f32 && fab::print::bead::filament(bead) == m.filament as f32
            });
            if !continuing {
                if let Some(start) = o.previous_extrude.take() {
                    fab::print::bead::free_end(&mut o.beads[start..start + PREVIEW_SLOTS]);
                }
            }
            let k = match m.kind {
                MoveKind::Extrude if extrude => kind::EXTRUDE,
                MoveKind::Travel => kind::TRAVEL,
                MoveKind::ZHop => kind::ZHOP,
                MoveKind::Wipe => kind::WIPE,
                _ => {
                    // A retract, or an extrusion that lays nothing, breaks the extrusion run.
                    self.rows.push(GapRow::of(m));
                    o.run.clear();
                    continue;
                }
            };
            if self.layers.last().map_or(true, |l| l.layer != m.layer) {
                if let Some(l) = self.layers.last_mut() {
                    l.t_end = m.t_start;
                }
                self.layers.push(PreviewLayer { layer: m.layer, z: m.z_layer, t_start: m.t_start, t_end: f64::MAX, starts: [0; 3] });
            } else if let Some(l) = self.layers.last_mut() {
                // The first layer's first records are the printer's start sequence, on the plate.
                l.z = l.z.max(m.z_layer);
            }
            let (w, h) = if k == kind::EXTRUDE { (m.width, m.height.max(0.02)) } else { (0.12, 0.12) };
            if k == kind::EXTRUDE {
                for p in [m.p0, m.p1] {
                    for i in 0..3 {
                        s.bounds[0][i] = s.bounds[0][i].min(p[i]);
                        s.bounds[1][i] = s.bounds[1][i].max(p[i]);
                    }
                }
                let d = [m.p1[0] - m.p0[0], m.p1[1] - m.p0[1], m.p1[2] - m.p0[2]];
                let len = if m.flags & flags::ARC != 0 && m.sweep.abs() > 1e-6 {
                    (((m.p0[0] - m.center[0]).powi(2) + (m.p0[1] - m.center[1]).powi(2)).sqrt() * m.sweep.abs()) as f64
                } else {
                    ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) as f64).sqrt()
                };
                *s.role_mm.entry(m.role as u8).or_default() += len;
                if m.f_cmd > 0.0 {
                    s.speed.0 = s.speed.0.min(m.f_cmd);
                    s.speed.1 = s.speed.1.max(m.f_cmd);
                }
            }
            let arc = (m.flags & flags::ARC != 0 && m.sweep.abs() > 1e-6).then(|| arc_chords(m));
            let one_chord = arc.as_ref().is_none_or(|(n, _)| *n == 1);
            let mid = arc.as_ref().filter(|_| one_chord).map(|(_, at)| at(0.5));
            // What the move's beads look like, their ends and times aside.
            let look = Bead {
                width: w,
                height: h,
                value: m.f_cmd,
                layer: m.layer as f32,
                role: m.role as u8 as f32,
                tag: fab::print::bead_object(m.nozzle, m.object),
                filament: m.filament as f32,
                kind: k + fab::print::kind::MODE_STRIDE * m.mode.min(8) as f32,
                ..Bead::default()
            };
            if o.looks.0 != look {
                o.looks = (look, look.pack());
            }
            let look = &o.looks.1;
            if one_chord && o.newest_stream() == stream && extend_bead(&mut o.beads, &mut o.run, m, mid, look) {
                o.extended = Some(m.t_end);
                *o.ends.last_mut().expect("the bead it extends") = m.t_end;
                continue;
            }
            close_bead(&mut o.beads, &mut o.extended);
            let data = &mut o.beads;
            let previous_extrude = &mut o.previous_extrude;
            let inside = &mut o.inside;
            let ends = &mut o.ends;
            let mut push = |a: [f32; 3], b: [f32; 3], ta: f64, tb: f64| {
                // Negative width/height mark free starts/ends; magnitudes stay physical.
                let free_start = extrude && !continuing;
                if extrude {
                    *previous_extrude = Some(data.len());
                    continuing = true;
                }
                if stream != BeadStream::Surface {
                    let i = (data.len() / PREVIEW_SLOTS) as u32;
                    match inside.last_mut() {
                        Some((r, s)) if r.end == i && *s == stream => r.end = i + 1,
                        _ => inside.push((i..i + 1, stream)),
                    }
                }
                data.extend_from_slice(&fab::print::bead::placed(look, a, b, ta as f32, (tb - ta) as f32, free_start));
                ends.push(tb);
            };
            if let Some((n, at)) = &arc {
                let n = *n;
                let dt = m.t_end - m.t_start;
                for i in 0..n {
                    let (fa, fb) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
                    push(if i == 0 { m.p0 } else { at(fa) }, if i + 1 == n { m.p1 } else { at(fb) }, m.t_start + dt * fa as f64, m.t_start + dt * fb as f64);
                }
            } else {
                push(m.p0, m.p1, m.t_start, m.t_end);
            }
            o.run.clear();
            if one_chord {
                o.run.extend(mid);
                o.run.push(m.p1);
            }
        }
        self.t = self.t.max(moves.last().map_or(0.0, |m| m.t_end));
    }

    /// Closes the open run ([`OpenRun`]): its newest instance's duration, its last extrusion's
    /// free end, its tips' own beads ([`fab::print::split_tips`]), its joints, its skins' side
    /// neighbours ([`stack_sides`]). It waits for the publish with the runs before it.
    fn close_run(&mut self) {
        let o = &mut self.open;
        close_bead(&mut o.beads, &mut o.extended);
        if let Some(start) = o.previous_extrude.take() {
            fab::print::bead::free_end(&mut o.beads[start..start + PREVIEW_SLOTS]);
        }
        fab::print::split_tips(&mut o.beads, &o.ends, &mut o.inside);
        fab::print::join_beads(&mut o.beads);
        stack_sides(&mut o.beads);
        o.ends.clear();
        o.run.clear();
        o.layer = None;
        if !o.beads.is_empty() {
            self.pending.push(PendingRun { beads: std::mem::take(&mut o.beads), inside: std::mem::take(&mut o.inside) });
        }
    }

    /// The steps between the layers of the walls closed so far ([`stack_walls`]): a run's walls
    /// step to the layers below and above it, so each waits for the run after it, but the newest
    /// at the end (`all`). The feed's runs are its layers in order, so each is stacked as it would
    /// be with the whole print's walls at hand, one layer behind the feed.
    fn stack_closed(&mut self, all: bool) {
        let lines = |run: &PendingRun| run.beads.chunks_exact(PREVIEW_SLOTS).any(|b| wall_bead(b).is_some()).then(|| WallLines::of_beads(run.beads.chunks_exact(PREVIEW_SLOTS)));
        let layer = |run: &PendingRun| fab::print::bead::layer(&run.beads) as u32;
        let end = if all { self.pending.len() } else { self.pending.len().saturating_sub(1) };
        while self.stacked < end {
            let k = self.stacked;
            let here = self.next_lines.take().unwrap_or_else(|| lines(&self.pending[k]));
            let n = layer(&self.pending[k]);
            let next = self.pending.get(k + 1).map(|run| (layer(run), lines(run)));
            debug_assert!(next.as_ref().is_none_or(|(l, _)| *l > n), "the feed's runs are its layers, in order");
            let below = self.stacked_lines.as_ref().filter(|(l, _)| l + 1 == n).and_then(|(_, w)| w.as_ref());
            let above = next.as_ref().filter(|(l, _)| *l == n + 1).and_then(|(_, w)| w.as_ref());
            stack_walls(self.pending[k].beads.chunks_exact_mut(PREVIEW_SLOTS), below, above);
            self.stacked_lines = Some((n, here));
            self.next_lines = next.map(|(_, w)| w);
            self.stacked += 1;
        }
    }

    /// The runs made since the last publish, split by what draws them and appended to the
    /// published ones ([`Self::publish_runs`]).
    fn flush(&mut self) {
        self.publish_runs(self.pending.len());
    }

    /// The first `runs` of the runs made since the last publish, split by what draws them and
    /// appended to the published ones. Each push's run goes into segments as it is read
    /// ([`SegmentsBuilder`]): the instances are never held twice, whatever the print's size. The
    /// beads go in three streams, each in print order: the surface, the lining, the core
    /// ([`OpenRun::inside`]); each layer's entry in `layers` says where its beads start in each.
    fn publish_runs(&mut self, runs: usize) {
        let part_offsets = &self.part_offsets;
        let p = self.published.get_or_insert_with(|| Publication::new(!part_offsets.is_empty()));
        let mut in_frame = [0.0f32; PREVIEW_SLOTS];
        for run in self.pending.drain(..runs) {
            let mut inside = run.inside.iter().peekable();
            for (i, bead) in run.beads.chunks_exact(PREVIEW_SLOTS).enumerate() {
                // A layer entry starts where the beads' layer changes, as `feed` made them.
                let layer = fab::print::bead::layer(bead);
                if p.at.is_none_or(|(_, at)| layer != at) {
                    let a = p.at.map_or(0, |(a, _)| a + 1);
                    debug_assert!(self.layers.get(a).is_some_and(|l| l.layer as f32 == layer), "the beads' layers follow the layer entries");
                    self.layers[a].starts = p.counts;
                    p.at = Some((a, layer));
                }
                let i = i as u32;
                while inside.peek().is_some_and(|(r, _)| r.end <= i) {
                    inside.next();
                }
                let stream = inside.peek().filter(|(r, _)| r.start <= i).map_or(BeadStream::Surface, |(_, s)| *s);
                // A part's bead into its frame, where the shader's part offset places it back.
                let bead = match fab::print::bead_part(bead).and_then(|p| part_offsets.get(p)) {
                    Some(o) => {
                        in_frame.copy_from_slice(bead);
                        for k in [0, 4] {
                            in_frame[k] -= o[0];
                            in_frame[k + 1] -= o[1];
                        }
                        &in_frame[..]
                    }
                    None => bead,
                };
                if travel_bead(bead) {
                    p.travel.push(bead);
                } else {
                    p.streams[stream as usize].push(bead);
                    p.counts[stream as usize] += 1;
                    p.blocks.push(stream, bead, part_offsets);
                }
            }
        }
        // The layers after the newest bead start past every bead so far.
        for l in &mut self.layers[p.at.map_or(0, |(a, _)| a + 1)..] {
            l.starts = p.counts;
        }
        // The runs published unstacked (a tile's) are never stacked.
        self.stacked = self.stacked.saturating_sub(runs);
    }

    /// The playback of `beads` and `travel` ([`BeadTimeline`]) with the rows and holds `rows`
    /// and `states`.
    fn playback(&self, beads: BeadStreams, travel: RetainedInstances, rows: Vec<GapRow>, states: Vec<HeadState>) -> BeadTimeline {
        BeadTimeline {
            beads,
            travel,
            rows,
            states,
            part_offsets: self.part_offsets.clone(),
            head: self.head,
            dual: self.dual,
            heads: self.heads,
            temps: self.temps.clone(),
        }
    }

    /// The preview of everything pushed so far, its walls' beads with their steps to the layers
    /// above and below (`stack_closed`). `timeline`: the time model's (a finished slice) for the
    /// feature times and tool changes, else the records' own times.
    pub fn preview(mut self, timeline: Option<&TimeModel>, colours: ToolColours, stats: &makepad_fab_gcode::writer::Stats) -> Arc<PrintPreview> {
        self.close_run();
        self.stack_closed(true);
        self.flush();
        let total = self.t;
        let mut layers = std::mem::take(&mut self.layers);
        if let Some(l) = layers.last_mut() {
            l.t_end = total;
        }
        let played = Played { layers, total, grown: None, rows: std::mem::take(&mut self.rows), states: std::mem::take(&mut self.states) };
        self.made(timeline, colours, stats, played)
    }

    /// The preview of what is published so far ([`Self::publish_runs`]), playing to the end of
    /// its layers, of the print `stats` tells ([`PrintPreview::grown`]).
    fn grown_preview(&mut self, timeline: Option<&TimeModel>, colours: ToolColours, stats: &makepad_fab_gcode::writer::Stats) -> Arc<PrintPreview> {
        // The published layers: the newest of them is whole, its runs a layer's.
        let shown = self.published.as_ref().and_then(|p| p.at).map_or(0, |(a, _)| a + 1);
        let layers = self.layers[..shown].to_vec();
        let grown = Some(layers.last().map_or(0.0, |l| l.t_end));
        let played = Played { layers, total: stats.total_time, grown, rows: self.rows.clone(), states: self.states.clone() };
        self.made(timeline, colours, stats, played)
    }

    /// The preview of what is published, as `played` lays it out.
    fn made(&mut self, timeline: Option<&TimeModel>, colours: ToolColours, stats: &makepad_fab_gcode::writer::Stats, played: Played) -> Arc<PrintPreview> {
        let Played { layers, total, grown, rows, states } = played;
        let published = self.published.as_mut().expect("flushed");
        let (beads, travel) = published.publish();
        let (blocks, part_layers) = published.blocks.blocks();
        let playback = Arc::new(self.playback(beads.clone(), travel.clone(), rows, states));
        let s = &self.sums;
        let (smin, smax) = if s.speed.0 > s.speed.1 { (0.0, 1.0) } else { s.speed };
        let own: std::collections::BTreeMap<String, f64>;
        let role_times = match timeline {
            Some(tl) => &tl.role_times,
            None => {
                own = s.role_s.iter().filter_map(|(id, secs)| Role::ALL.iter().find(|r| **r as u8 == *id).map(|r| (r.name().to_string(), *secs))).collect();
                &own
            }
        };
        let roles: Vec<PreviewRole> = Role::ALL
            .iter()
            .filter_map(|r| role_times.get(r.name()).filter(|s| **s > 0.0).map(|secs| PreviewRole { id: *r as u8, name: r.name().to_string(), color: role_colour(*r), seconds: *secs, length_mm: s.role_mm.get(&(*r as u8)).copied().unwrap_or(0.0) }))
            .collect();
        let changes = timeline.map(TimeModel::change_rows).unwrap_or_default();
        let changes = changes.into_iter().map(|c| PreviewChange { name: c.name.to_string(), seconds: c.seconds, detail: c.detail }).collect();
        let (head_changes, filament_swaps) = timeline.map_or((0, 0), |tl| (tl.head_changes, tl.filament_swaps));
        let mut summary = vec![
            ("Print time".to_string(), format_time(stats.total_time)),
            ("Printer routines".to_string(), format_time(stats.prepare_time)),
            ("Layers".to_string(), format!("{} · {:.2} mm tall", stats.layers, stats.max_z)),
        ];
        for (i, g) in stats.filament_g.iter().enumerate() {
            if *g > 0.0 {
                summary.push((format!("Filament {}", i + 1), format!("{:.1} g · {:.2} m", g, stats.filament_mm.get(i).copied().unwrap_or(0.0) / 1000.0)));
            }
        }
        if head_changes + filament_swaps > 0 {
            summary.push(("Head changes".to_string(), format!("{head_changes}")));
            summary.push(("Filament swaps".to_string(), format!("{filament_swaps}")));
        }
        // What each slot feeds, the part of it its changes purge, and the time its moves take.
        let per = |v: Option<&Vec<f64>>, i: usize| v.and_then(|v| v.get(i)).copied().unwrap_or(0.0);
        let filament_use: Vec<FilamentUse> = stats.filament_g.iter().enumerate().filter(|(_, g)| **g > 0.0)
            .map(|(i, g)| {
                let mm = stats.filament_mm.get(i).copied().unwrap_or(0.0);
                let purge_grams = if mm > 0.0 { g * per(timeline.map(|tl| &tl.purge_mm), i).min(mm) / mm } else { 0.0 };
                FilamentUse { slot: i, grams: *g, metres: mm / 1000.0, purge_grams, seconds: per(timeline.map(|tl| &tl.filament_s), i) }
            })
            .collect();
        let purges = timeline.map_or(0, |tl| tl.purges);
        let purge_seconds = timeline.and_then(|tl| tl.role_times.get(makepad_fab_gcode::process::PURGE)).copied().unwrap_or(0.0);
        if purges > 0 {
            let grams: f64 = filament_use.iter().map(|f| f.purge_grams).sum();
            summary.push(("Purge".to_string(), format!("{grams:.1} g, {}", format_time(purge_seconds))));
        }
        let pauses: Vec<PreviewPause> = timeline.map(|tl| tl.pauses.iter().map(|p| PreviewPause { layer: p.layer, z: p.z as f32, items: p.items.clone() }).collect()).unwrap_or_default();
        if !pauses.is_empty() {
            let what: Vec<String> = pauses.iter().map(|p| format!("{} before layer {}", p.items.join(", "), p.layer + 1)).collect();
            summary.push(("Pauses to place".to_string(), what.join(" · ")));
        }
        let mut modes = s.modes.clone();
        modes.sort_by_key(|x| x.mode);
        Arc::new(PrintPreview {
            pieces: Vec::new(),
            shared: (0.0, 0.0),
            gcode_key: None,
            filament_use,
            prepare_seconds: stats.prepare_time,
            purges,
            purge_seconds,
            printability: Arc::new(fab_printability::Report::default()),
            markers: issue_markers(&fab_printability::Report::default()),
            blocks,
            part_layers,
            beads,
            travel,
            chunks: Vec::new(),
            layers,
            total,
            grown,
            bounds: if s.bounds[0][0] <= s.bounds[1][0] { s.bounds } else { [[0.0; 3]; 2] },
            speed_range: [smin, smax],
            colours,
            roles,
            changes,
            timeline: playback,
            summary,
            pauses,
            melts: Vec::new(),
            modes,
            max_z_rate: s.max_z_rate,
            nonplanar: None,
            ghosts: RetainedInstances::new(PREVIEW_SLOTS, Vec::<f32>::new().into()).expect("no ghosts"),
            id: PREVIEW_IDS.fetch_add(1, Ordering::Relaxed),
            part_offsets: self.part_offsets.clone(),
            part_objects: Arc::from([]),
            tools: Vec::new(),
        })
    }
}

/// The plate's non-planar tops in the preview: the panel's summary (the stats of every part's
/// plan, area-weighted; printable when the print check passed) and the planar terraces they
/// replace, as ghost bead instances in plate coordinates.
pub fn nonplanar_preview(pv: &mut PrintPreview, plans: &[(usize, Arc<makepad_fab_slicer::nonplanar::NpPlan>, [f64; 2])], checked: &Result<Checked, String>) {
    if plans.is_empty() { return; }
    let (mut top, mut np, mut slope, mut least) = (0.0, 0.0, 0f64, None::<f64>);
    let (mut p95p, mut p95n, mut meanp, mut meann) = (0f64, 0f64, 0.0, 0.0);
    let mut ghosts: Vec<f32> = Vec::new();
    let h = plans[0].1.settings.layer_h as f32;
    for (_, plan, off) in plans {
        let st = &plan.stats;
        top += st.top_area;
        np += st.np_area;
        slope = slope.max(st.max_slope_deg);
        least = match (least, st.min_clearance) { (Some(a), Some(b)) => Some(a.min(b)), (a, b) => a.or(b) };
        p95p = p95p.max(st.terrace_p95_planar);
        p95n = p95n.max(st.terrace_p95_np);
        meanp += st.terrace_mean_planar * st.top_area;
        meann += st.terrace_mean_np * st.top_area;
        let w = makepad_fab_slicer::nonplanar::GHOST_STEP as f32;
        for g in &plan.ghost {
            let (ox, oy) = (off[0] as f32, off[1] as f32);
            let z = g[3] - 0.5 * h;
            ghosts.extend_from_slice(&Bead { a: [g[0] + ox, g[2] + oy, z], b: [g[1] + ox, g[2] + oy, z], width: w, height: h, layer: -1.0, kind: fab::print::kind::GHOST, ..Bead::default() }.pack());
        }
    }
    let note = match checked {
        Ok(_) => String::new(),
        Err(e) if e.contains("non-planar extrusion") => "Preview only: needs head measurements to print".into(),
        Err(e) => format!("Not printable: {e}"),
    };
    let summary = fab::print::NpSummary {
        coverage: if top > 0.0 { np / top } else { 0.0 },
        max_slope_deg: slope,
        min_clearance: least,
        terrace_p95_planar: p95p,
        terrace_p95_np: p95n,
        terrace_mean_planar: if top > 0.0 { meanp / top } else { 0.0 },
        terrace_mean_np: if top > 0.0 { meann / top } else { 0.0 },
        printable: checked.is_ok(),
        note,
    };
    pv.summary.extend(summary.rows());
    pv.nonplanar = Some(summary);
    pv.ghosts = RetainedInstances::new(PREVIEW_SLOTS, ghosts.into()).expect("whole ghost instances");
}

#[cfg(test)]
#[path = "../tests/common/second_family_profiles.rs"]
mod second_family_profiles;

#[cfg(test)]
#[path = "print_tests.rs"]
mod tests;

/// Why Print refuses a plate for its bonds: one whose bends can't be measured (the failure's
/// text, as the plate's report has it). `wait`: wait for the bends still being measured (on a
/// worker, when a job is committed), else only those measured so far.
fn bends_refusal(mechs: &[Arc<fab_model::mech::Mech>], wait: bool) -> Option<String> {
    mechs.iter().find_map(|m| match if wait { Some(m.measure_flexes()) } else { m.flexes() } {
        Some(Err(f)) => Some(format!("A bond's bends can't be measured: {f}. Nothing went to the printer.")),
        _ => None,
    })
}

/// Print editor slice integration tests using the app's live engine.
#[cfg(test)]
#[path = "print_slice_bench_tests.rs"]
pub(crate) mod slice_bench;

/// The status of a plate whose patterns still grow: how many of their steps they have.
fn growing_status(ev: &Evaluated) -> SliceStatus {
    let (step, of) = ev.patterns_progress();
    SliceStatus::Running { progress: (step as f64 / of.max(1) as f64) as f32, stage: format!("{GROWING}: step {step} of {of}") }
}

/// The desktop Sliced view's far tier (View › Sliced Detail: Fast) against its beads drawn whole,
/// on the native GPU. A patch of top skin sliced to beads ([`build_preview`]), seen across its
/// lines in a parallel projection at 2 pixels a mm, its beads under a pixel across, is drawn into
/// the aux G-buffer as the viewport draws it ([`fab::viewport::print::draw_print`]): once in its
/// tiers (the far tier's quads) and once whole at nine times the pixels across and down (the same
/// rays). The far pixels inside the patch are held against the mean of their 81 whole ones in
/// linear light, the picture a display nine times as fine would show.
#[cfg(test)]
#[path = "print_far_tier_shading_tests.rs"]
mod far_tier_shading;
