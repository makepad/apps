//! Monitor shows the jobs Print committed ([`Follow::jobs`], [`super::jobs`]), a view of its own:
//! a job's own slice, cut at the layer the printer reports (`layer_num` / `total_layer_num`) with
//! that layer lit, what is still to print dimmed, and the nozzle placed along it by Fab's time model.
//!
//! - The printer's job is found among its committed jobs by name and layer count, never in the
//!   plate's slice. Without a copy, Monitor says what the printer runs and shows what it reports
//!   (name, layer N / M, progress, time left). After a restart the same search finds the running
//!   job again, and its slice is made from its package on a worker.
//! - Monitor has its own playback and camera ([`Follow::hidden_play`], [`crate::api::PaneState::hidden_view`]):
//!   nothing the plate or Design's slice does reaches a job it holds, and nothing done in it
//!   reaches the other workspaces.
//! - A virtual printer reports its job's clock (`print_seconds`) and the rate it runs at
//!   (`print_rate`): the playhead is exactly there, and runs at that rate until the next report.
//! - The printer reports no position. Every status report re-anchors the playhead: a new layer
//!   starts at its first move, the first report of a job places it from the time left, and in
//!   between the clock runs at print speed and waits at the end of the layer for the next
//!   report. The nozzle shown is therefore Fab's estimate.
//! - Following is on by default; it applies in the Monitor workspace while it holds a job. Any
//!   manual playback (slider, scrub, play) turns it off to look ahead or back: the head stays at
//!   the printer's layer, and "Back to live" follows again.
//!
//! Main-loop cost: a report rebuilds one small [`PrinterJob`] (no geometry); while following,
//! each frame is one span lookup and a clamp, and frames stop while the nozzle waits.

use super::jobs::{CommittedJob, History, JobMut, JobState};
use super::*;
use fab_printer_link::JobStage;
use std::cell::RefCell;

#[derive(Clone, Copy, Debug)]
enum LayerStart {
    Begin,
    Remaining(Option<f64>),
}

/// The printer's own layer anchor. It survives loading or releasing a job's preview.
pub(super) struct JobClock {
    job: Option<String>,
    name: Option<String>,
    layer: u32,
    start: LayerStart,
    ran: f64,
    running: bool,
    rate: Option<f64>,
    print_seconds: Option<f64>,
    synced_at: f64,
}

impl JobClock {
    fn update(previous: Option<&Self>, job: Option<&String>, s: &fab_printer_link::model::PrinterState, now: f64) -> Self {
        let layer = s.layer.unwrap_or(0);
        let previous = previous.filter(|p| p.job.as_ref() == job && p.name == s.job_name);
        let (start, ran) = match previous {
            Some(p) if p.layer == layer => (p.start, p.ran + if p.running { (now - p.synced_at).max(0.0) } else { 0.0 }),
            Some(p) if p.layer.checked_add(1) == Some(layer) => (LayerStart::Begin, 0.0),
            _ if layer == 0 => (LayerStart::Begin, 0.0),
            _ => (LayerStart::Remaining(s.remaining_minutes), 0.0),
        };
        let printing_stage = s.stage.is_none_or(|st| st <= 0 || st == 255);
        Self {
            job: job.cloned(), name: s.job_name.clone(), layer, start, ran, synced_at: now,
            running: s.gcode_state.as_deref() == Some("RUNNING") && layer > 0 && s.print_rate.map_or(printing_stage, |rate| rate > 0.0),
            rate: s.print_seconds.and(s.print_rate), print_seconds: s.print_seconds,
        }
    }

    fn project(&self, s: &fab_printer_link::model::PrinterState, f: &Follow) -> PrinterJob {
        let gcode = s.gcode_state.clone().unwrap_or_default();
        let printing_stage = s.stage.is_none_or(|st| st <= 0 || st == 255);
        let mut job = PrinterJob {
            id: self.job.clone(), name: self.name.clone(),
            stage: s.stage_name().filter(|_| !printing_stage || gcode != "RUNNING"), state: gcode,
            layer: self.layer, total_layers: s.total_layers.filter(|t| *t > 0),
            progress: s.progress, remaining_minutes: s.remaining_minutes,
            synced_at: self.synced_at, running: self.running, rate: self.rate,
            ..Default::default()
        };
        let copy = self.job.as_deref().and_then(|id| f.job_of(id));
        if let Some(pv) = copy.and_then(|c| c.preview.as_ref()) {
            let (t0, t1) = timeline::layer_span(pv, job.layer_index(pv));
            job.limit = (t1 - 1e-3).max(t0);
            job.time = if self.layer == 0 {
                0.0
            } else if let Some(exact) = self.print_seconds {
                job.limit = job.limit.max(exact);
                exact
            } else {
                let base = match self.start {
                    LayerStart::Remaining(Some(m)) => pv.total - m * 60.0,
                    _ => t0,
                };
                (base.clamp(t0, job.limit) + self.ran).min(job.limit)
            };
            job.preview = Some(pv.clone());
        } else {
            job.unmatched = Some(match copy {
                Some(c) => c.unreadable.clone().unwrap_or_else(|| "Reading Fab's copy of this job…".into()),
                None if !f.jobs_read => "Looking for Fab's copy of this job…".into(),
                None if self.name.is_none() => "The printer does not say which file it prints.".into(),
                None => "Fab has no copy of this job, so there is no slice to show.".into(),
            });
        }
        job
    }
}

/// The printer's job as Monitor shows it (rebuilt on every status report).
#[derive(Clone, Debug, Default)]
pub struct PrinterJob {
    /// Fab's committed copy of this job ([`super::jobs::JobMeta::id`]).
    pub id: Option<String>,
    pub name: Option<String>,
    /// The printer's `gcode_state` (PREPARE, RUNNING, PAUSE ...).
    pub state: String,
    /// What the printer is doing (its stage).
    pub stage: Option<String>,
    /// The printer's layer, 1-based (0 before the first).
    pub layer: u32,
    pub total_layers: Option<u32>,
    pub progress: Option<f64>,
    pub remaining_minutes: Option<f64>,
    /// The slice of Fab's copy of this job, once it is there.
    pub preview: Option<Arc<PrintPreview>>,
    /// Why there is no slice to follow.
    pub unmatched: Option<String>,
    /// The playhead (preview seconds) at `synced_at`, and the latest it may run to before
    /// the next report (the end of the reported layer).
    pub time: f64,
    pub limit: f64,
    /// Wall-clock seconds of the last report.
    pub synced_at: f64,
    /// A printer that reports its job's clock exactly (a virtual one) also says how many job
    /// seconds the clock runs per second until its next report. None: the printer reports no
    /// clock, and the playhead is Fab's estimate.
    pub rate: Option<f64>,
    /// The nozzle moves (printing, not paused or in a printer routine).
    pub running: bool,
}

impl PrinterJob {
    /// The estimated playhead at `now`.
    pub fn time_at(&self, now: f64) -> f64 {
        if !self.running { return self.time; }
        (self.time + (now - self.synced_at).max(0.0) * self.rate.unwrap_or(1.0)).min(self.limit.max(self.time))
    }

    /// The preview's layer index of the printer's layer.
    pub fn layer_index(&self, pv: &PrintPreview) -> u32 {
        self.layer.saturating_sub(1).min(pv.max_layer())
    }

    /// "12 / 80", "12", or "–".
    pub fn layer_text(&self) -> String {
        match (self.layer, self.total_layers) {
            (0, Some(t)) => format!("0 / {t}"),
            (l, Some(t)) => format!("{l} / {t}"),
            (0, None) => "–".into(),
            (l, None) => l.to_string(),
        }
    }

    /// What the printer does: its stage, or Printing / Paused / Preparing.
    pub fn doing(&self) -> String {
        self.stage.clone().unwrap_or_else(|| match self.state.as_str() {
            "PAUSE" => "Paused".into(),
            "PREPARE" => "Preparing".into(),
            _ => "Printing".into(),
        })
    }

    /// "37 % · 1:23:00 left"
    pub fn progress_text(&self) -> String {
        let mut out = Vec::new();
        if let Some(p) = self.progress { out.push(format!("{p:.0} %")); }
        if let Some(m) = self.remaining_minutes.filter(|m| *m > 0.0) { out.push(format!("{} left", format_time(m * 60.0))); }
        out.join("  ·  ")
    }

    /// "Printing · 37 % · 1:23:00 left"
    pub fn status_text(&self) -> String {
        let mut out = vec![self.doing()];
        if let Some(p) = self.progress { out.push(format!("{p:.0} %")); }
        if let Some(m) = self.remaining_minutes.filter(|m| *m > 0.0) { out.push(format!("{} left", format_time(m * 60.0))); }
        out.join("  ·  ")
    }
}

/// Monitor's following state (`PrintState::follow`).
#[derive(Clone, Debug)]
pub struct Follow {
    /// The user's toggle (on by default).
    pub on: bool,
    /// The estimated head is moving: Monitor's view is drawn again at its pace.
    pub head_moves: bool,
    /// The Monitor workspace shows.
    pub monitor: bool,
    /// What Print committed, newest first.
    pub jobs: History,
    /// The saved jobs are read: a job that isn't among them has no copy.
    pub jobs_read: bool,
    /// The job picked in Monitor's list (None: the printer's, or Fab's last).
    pub picked: Option<String>,
    /// The queued job whose start is being confirmed.
    pub confirm_start: Option<String>,
    /// Jobs whose `state.txt` is behind.
    pub unsaved: Vec<String>,
    /// The ended job's card was closed (a new job opens it again).
    pub closed: bool,
    /// The printer's running job (None: idle, finished or no printer).
    pub job: Option<PrinterJob>,
    /// Whose last saved job Monitor shows when the reporting printer is idle.
    pub reporting_printer: Option<PrinterChoice>,
    reporting_snapshot: Option<Arc<fab_printer_link::Snapshot>>,
    /// A report from this printer alone can settle a legacy job by absence.
    sole_real: Option<PrinterChoice>,
    /// The saved job identified by the printer's terminal report.
    terminal_job: Option<String>,
    fallback: RefCell<Option<ShownFallback>>,
    /// Where the head is by Fab's slice timing (preview seconds): what is later is still to print.
    pub live: f64,
    /// The playback that is not on screen: the other workspaces' while Monitor shows, Monitor's
    /// while they do.
    pub hidden_play: Playback,
    /// The printer's last report: which it was, and when.
    pub heard: Option<(usize, f64)>,
    /// The numbers of the job Monitor holds, and its slice.
    pub stats: Option<(Arc<PrintPreview>, Arc<super::job_stats::JobStats>)>,
}

#[derive(Clone, Debug)]
struct ShownFallback {
    rev: u64,
    printer: Option<PrinterChoice>,
    virtual_printer: Option<bool>,
    serial_suffix: Option<String>,
    position: Option<usize>,
}

impl Default for Follow {
    fn default() -> Self {
        Follow { on: true, head_moves: false, monitor: false, jobs: History::default(), jobs_read: false, picked: None, confirm_start: None, unsaved: Vec::new(), closed: false, job: None, reporting_printer: None, reporting_snapshot: None, sole_real: None, terminal_job: None, fallback: RefCell::default(), live: 0.0, hidden_play: Playback::default(), heard: None, stats: None }
    }
}

/// Whether the printer's name for a job is Fab's job `fab`. A printer that numbers its heads
/// (`numbered`, the second family) names it by the file it was uploaded as.
fn same_name(fab: &str, printer: &str, numbered: bool) -> bool {
    if numbered {
        return printer == fab_printer_link::job::plain_file_name(fab);
    }
    fn strip(s: &str) -> &str { s.trim().trim_end_matches(".gcode.3mf").trim_end_matches(".3mf") }
    strip(fab) == strip(printer)
}

/// A saved model may already use the short name that the printer reports.
fn legacy_model_matches(saved: &str, reported: &str) -> bool {
    let saved = saved.trim();
    !saved.is_empty() && (saved.eq_ignore_ascii_case(reported.trim()) || jobs::same_printer(reported, saved))
}

/// Before destinations were saved, all three reported facts are needed to identify a copy.
fn matches_legacy_job(meta: &jobs::JobMeta, p: &fab_printer_link::Snapshot) -> bool {
    let s = &p.state;
    s.total_layers.is_some_and(|layers| layers > 0 && layers == meta.layers)
        && s.job_name.as_deref().is_some_and(|name| !name.trim().is_empty() && same_name(&meta.name, name, s.numbered_heads))
        && legacy_model_matches(&meta.printer_model, &p.model)
}

/// Fab's copy of a job the printer reports: the one it sent, by name and layer count, or an ended
/// one of the same name and count printed again. A printer that doesn't say what it prints runs
/// what Fab has just sent it. Queued jobs aren't on the printer, whatever their name.
fn job_of_report(f: &Follow, printer: &PrinterChoice, p: &fab_printer_link::Snapshot) -> Option<usize> {
    let s = &p.state;
    let fits = |j: &CommittedJob| s.total_layers.filter(|t| *t > 0).is_none_or(|t| t == j.meta.layers)
        && s.job_name.as_deref().is_none_or(|n| same_name(&j.meta.name, n, s.numbered_heads));
    let find = |sent: bool| {
        let mut legacy = None;
        for (i, j) in f.jobs.iter().enumerate() {
            let eligible = if sent { j.state == JobState::Sent } else { j.state.ended() };
            if !eligible || !j.meta.for_report(printer, p) { continue; }
            if j.meta.printer.is_some() {
                if fits(j) { return Some(i); }
            } else if legacy.is_none() && matches_legacy_job(&j.meta, p) {
                legacy = Some(i);
            }
        }
        legacy
    };
    find(true).or_else(|| s.job_name.as_ref().and_then(|_| find(false)))
}

impl Follow {
    fn reporting_link(&self) -> Option<(&PrinterChoice, &fab_printer_link::Snapshot)> {
        self.reporting_printer.as_ref().zip(self.reporting_snapshot.as_deref())
    }

    pub fn job_of(&self, id: &str) -> Option<&CommittedJob> {
        self.jobs.get(id)
    }

    pub fn job_of_mut(&mut self, id: &str) -> Option<JobMut<'_>> {
        self.jobs.get_mut(id)
    }

    fn shown_fallback(&self) -> Option<&CommittedJob> {
        let report = self.reporting_snapshot.as_deref();
        let virtual_printer = report.map(|p| p.virtual_printer);
        let serial_suffix = report.and_then(|p| p.serial_suffix.as_deref());
        let rev = self.jobs.rev();
        let mut cache = self.fallback.borrow_mut();
        if let Some(hit) = cache.as_ref().filter(|c| c.rev == rev && c.printer == self.reporting_printer
            && c.virtual_printer == virtual_printer && c.serial_suffix.as_deref() == serial_suffix) {
            return hit.position.map(|i| &self.jobs[i]);
        }
        let reporting = self.reporting_link();
        let position = self.jobs.iter().position(|j| j.state != JobState::Queued
            && reporting.is_none_or(|(printer, p)| j.meta.printer.is_some() && j.meta.for_report(printer, p)));
        *cache = Some(ShownFallback { rev, printer: self.reporting_printer.clone(), virtual_printer, serial_suffix: serial_suffix.map(str::to_owned), position });
        position.map(|i| &self.jobs[i])
    }

    /// The job Monitor shows: the one picked in its list, the printer's when it has a copy, or
    /// the last one until its card is closed.
    pub fn shown(&self) -> Option<&CommittedJob> {
        if let Some(job) = self.picked.as_deref().and_then(|id| self.job_of(id)) {
            return Some(job);
        }
        match &self.job {
            Some(job) => job.id.as_deref().and_then(|id| self.job_of(id)),
            None if self.closed => None,
            None => self.terminal_job.as_deref().and_then(|id| self.job_of(id)).or_else(|| self.shown_fallback()),
        }
    }

    /// The printer's job, when it is what Monitor shows: it has a live head and layer then.
    pub fn shown_printing(&self) -> Option<&PrinterJob> {
        self.job.as_ref().filter(|j| self.picked.is_none() || self.picked == j.id)
    }

    /// A job's `state.txt` is behind.
    pub fn changed(&mut self, id: &str) {
        if !self.unsaved.iter().any(|u| u == id) {
            self.unsaved.push(id.to_string());
        }
    }
}

impl PrintState {
    /// Refresh the config choices and the sole-printer exception when the config list arrives.
    pub fn set_configured_printers(&mut self, names: &[String]) {
        self.links.choices = names.iter().map(|n| (PrinterChoice::Real(n.clone()), n.clone())).collect();
        self.follow.sole_real = match names {
            [name] => Some(PrinterChoice::Real(name.clone())),
            _ => None,
        };
    }

    pub fn unwatched_while_virtual(&self, job: &CommittedJob) -> bool {
        job.state == JobState::Sent && !job.meta.virtual_printer && self.printers.0.iter().any(|entry|
            entry.virtual_printer && job.meta.for_printer(&entry.id)
                && (job.meta.printer.is_some() || self.follow.sole_real.as_ref() == Some(&entry.id)))
    }

    /// The current link for this saved row. Older rows require a single configured real printer.
    pub fn queued_ticket(&self, meta: &jobs::JobMeta) -> Option<PrintTicket> {
        match meta.printer.as_deref() {
            Some(id) => {
                let (kind, name) = id.split_once(':')?;
                let printer = match kind {
                    "printer" => PrinterChoice::Real(name.into()),
                    "virtual" => PrinterChoice::Virtual(name.into()),
                    _ => return None,
                };
                self.ticket_for(&printer)
            }
            None => self.ticket_for(self.follow.sole_real.as_ref()?),
        }
    }

    /// Legacy queued jobs can start only on the sole configured real printer.
    pub fn job_destination_matches(&self, meta: &jobs::JobMeta, report: &fab_printer_link::Snapshot) -> bool {
        self.job_destination_matches_for(&self.links.picked, meta, report)
    }

    pub fn job_destination_matches_for(&self, printer: &PrinterChoice, meta: &jobs::JobMeta, report: &fab_printer_link::Snapshot) -> bool {
        meta.for_report(printer, report)
            && (meta.printer.is_some() || self.follow.sole_real.as_ref() == Some(printer))
    }

    /// The printer has a job, or one is on its way to it: a new one waits in the queue.
    pub fn printer_busy(&self) -> bool {
        self.printer_busy_for(&self.links.picked)
    }

    pub fn printer_busy_for(&self, printer: &PrinterChoice) -> bool {
        self.printers.entry(printer).is_some_and(|entry| entry.handed.is_some()
            || entry.snapshot.state.busy() || entry.snapshot.job.as_ref().is_some_and(|j| j.stage.active()))
    }

    /// Monitor shows a job: the one the printer runs, or a committed one until its card is
    /// closed. The view is then the job's alone.
    pub fn monitor_holds(&self) -> bool {
        self.follow.monitor && (self.follow.job.is_some() || self.follow.shown().is_some())
    }

    /// The slice of the job Monitor shows. None: no job, one Fab has no copy of, or one whose
    /// slice isn't there yet.
    pub fn monitor_preview(&self) -> Option<&Arc<PrintPreview>> {
        if !self.follow.monitor { return None; }
        self.follow.shown().and_then(|j| j.preview.as_ref())
    }

    /// The job's slice while Monitor follows the printer.
    pub fn following(&self) -> Option<&Arc<PrintPreview>> {
        if !self.follow.on { return None; }
        self.monitor_preview()
    }

    /// The job Monitor holds and its numbers.
    pub fn job_stats(&self) -> Option<(&Arc<PrintPreview>, &super::job_stats::JobStats)> {
        let pv = self.monitor_preview()?;
        self.follow.stats.as_ref().filter(|(of, _)| Arc::ptr_eq(of, pv)).map(|(_, stats)| (pv, &**stats))
    }

    /// Monitor lets go of a job: its view shows what the other workspaces show.
    pub(super) fn release_monitor(&mut self) {
        self.play = self.follow.hidden_play.clone();
    }
}

/// What Monitor's view of the job shows, in words.
pub fn view_text(p: &PrintState, pv: &PrintPreview) -> String {
    let job = p.follow.shown_printing();
    let sent = p.follow.shown();
    // A printer that numbers its heads names a job by the file it was uploaded as: once Fab
    // knows the job, it goes by Fab's name.
    let numbered = p.shown_printer().is_some_and(|printer| printer.state.numbered_heads);
    let known = job.filter(|_| numbered).and_then(|j| j.id.as_deref()).and_then(|id| p.follow.job_of(id)).map(|c| c.meta.name.as_str());
    let name = known.or(job.and_then(|j| j.name.as_deref())).or(sent.map(|s| s.meta.name.as_str())).unwrap_or("");
    if p.following().is_some() {
        return match (job, sent) {
            (Some(j), _) if j.layer > 0 => {
                // A printer that reports its job's clock (a virtual one) places the head exactly.
                let head = if j.rate.is_some() { "head position from the printer's clock" } else { "head position estimated from Fab's slice timing" };
                format!("{name}  ·  {}  ·  {head}", j.doing())
            }
            (Some(j), _) => format!("{name}  ·  {}  ·  nothing printed yet", j.doing()),
            (None, Some(s)) if s.state == JobState::Queued => format!("{name}  ·  queued, as it will go to the printer"),
            (None, Some(s)) if s.state == JobState::EndedUnseen => format!("{name}  ·  as it went to the printer: it ended while Fab was closed"),
            (None, Some(s)) if s.state == JobState::Finished || s.reached >= pv.total => format!("{name}  ·  printed, as it went to the printer"),
            (None, Some(s)) if s.reached > 0.0 => {
                let layer = pv.layers.get(pv.layer_at(s.reached)).map_or(0, |l| l.layer) + 1;
                format!("{name}  ·  printed up to layer {layer} of {}", pv.max_layer() + 1)
            }
            (None, Some(s)) if !s.state.ended() => format!("{name}  ·  on its way to the printer"),
            _ => format!("{name}  ·  nothing printed, as it went to the printer"),
        };
    }
    let top = timeline::shown_top_layer(p, pv) + 1;
    match job {
        Some(j) if j.layer > 0 => {
            let looking = match top.cmp(&j.layer) {
                std::cmp::Ordering::Greater => "Looking ahead at",
                std::cmp::Ordering::Less => "Looking back at",
                std::cmp::Ordering::Equal => "Looking at",
            };
            format!("{looking} layer {top}: the printer is on layer {}, the head shows where it is", j.layer_text())
        }
        Some(j) => format!("Looking at layer {top}: nothing printed yet, the printer is {}", j.doing().to_lowercase()),
        None => format!("Looking at layer {top} of {name}"),
    }
}

/// The log line of a layer the printer reports for the first time: the real time against the
/// time Fab's slice planned for it, from the reports Fab already has. `now`: as
/// `CommittedJob::sent_at`. `state` still holds the previous report; only the copy of the job this
/// report is about gives the times.
pub fn layer_line(state: &PrintState, printer: &PrinterChoice, new: &fab_printer_link::Snapshot, now: f64) -> Option<String> {
    let s = &new.state;
    let layer = s.layer.filter(|l| *l > 0 && s.busy())?;
    if state.printer_of(printer).is_some_and(|old| old.state.layer == Some(layer)) {
        return None;
    }
    let copy = job_of_report(&state.follow, printer, new).map(|i| &state.follow.jobs[i]);
    let total = s.total_layers.map_or("?".to_string(), |t| t.to_string());
    let elapsed = copy.filter(|j| !j.state.ended()).map_or("no Start print here".to_string(), |j| format!("{:.1} s since Start print", now - j.sent_at));
    let planned = copy.and_then(|j| j.preview.as_ref()).map_or("no slice".to_string(), |pv| format!("planned start {:.1} s", timeline::layer_span(pv, (layer - 1).min(pv.max_layer())).0));
    let percent = s.progress.map_or("?".to_string(), |p| format!("{p:.0}"));
    let left = s.remaining_minutes.map_or("?".to_string(), |m| format!("{m:.0}"));
    Some(format!("layer {layer} / {total}: {elapsed}, {planned}, printer {percent} %, {left} min left"))
}

/// How the jobs on the printer ended, from this report: the link's tracker for what it sent in
/// this run of the app (a tracker from before the send says nothing about it), the printer's
/// state for what a restart found.
fn end_jobs(state: &mut PrintState, printer: &PrinterChoice, p: &fab_printer_link::Snapshot, matched: Option<usize>, now: f64) -> Option<usize> {
    let tracker = p.job.as_ref().filter(|t| p.job_sends != 0 && !t.stage.active());
    let mut terminal_job = None;
    if let Some(tracked) = tracker {
        // The link's tracker carries Fab's own name for the job, in every family.
        terminal_job = state.follow.jobs.iter().position(|j| j.link_send == p.job_sends
            && j.meta.for_report(printer, p) && same_name(&j.meta.name, &tracked.name, false)
            && (j.meta.printer.is_some() || matches_legacy_job(&j.meta, p)));
        if let Some(i) = terminal_job.filter(|&i| state.follow.jobs[i].state == JobState::Sent) {
            let ended = match &tracked.stage {
                JobStage::Finished => JobState::Finished,
                JobStage::Failed(why) => JobState::Failed(why.clone()),
                _ => JobState::Stopped,
            };
            end_job(&mut state.follow, i, ended, now);
        }
    }
    let s = &p.state;
    let Some(gcode) = s.gcode_state.as_deref() else { return terminal_job };
    let terminal = matches!(gcode, "FINISH" | "FAILED") && s.job_name.is_some();
    let tracked_report = tracker.filter(|t| terminal && s.job_name.as_deref().is_some_and(|n| same_name(&t.name, n, s.numbered_heads)));
    let running = matched.filter(|_| s.busy());
    for i in 0..state.follow.jobs.len() {
        let job = &state.follow.jobs[i];
        if job.state != JobState::Sent || !job.restored || running == Some(i) || !job.meta.for_report(printer, p) {
            continue;
        }
        // A terminal tracker from this link can identify a newer send of the very same file.
        if tracked_report.is_some_and(|t| same_name(&job.meta.name, &t.name, false)) {
            continue;
        }
        let ended = if terminal && matched == Some(i) {
            if gcode == "FINISH" { JobState::Finished } else { JobState::Failed("the printer reports the print failed or was stopped".into()) }
        } else {
            if job.meta.printer.is_none() && (state.follow.sole_real.as_ref() != Some(printer)
                || !legacy_model_matches(&job.meta.printer_model, &p.model)) {
                continue;
            }
            JobState::EndedUnseen
        };
        end_job(&mut state.follow, i, ended, now);
    }
    terminal_job.or_else(|| matched.filter(|&i| terminal && state.follow.jobs[i].state.ended()))
}

fn end_job(f: &mut Follow, i: usize, ended: JobState, now: f64) {
    let mut job = f.jobs.at_mut(i);
    log!("fab jobs: {} ended: {} after {:.0} s, planned {:.0} s, as the {} says", job.meta.id, ended.label(), now - job.sent_at, job.meta.planned, if job.restored { "printer's report" } else { "printer link" });
    job.ended_at = Some(now);
    if ended == JobState::Finished {
        job.reached = job.meta.planned;
    }
    job.state = ended;
    let id = job.meta.id.clone();
    drop(job);
    f.changed(&id);
}

/// Which job a report of the printer's was matched to, when that changes: what only a real
/// printer's reports can show is a wrong match, or none.
fn match_line(prev: Option<&PrinterJob>, f: &Follow) -> Option<String> {
    let same = |a: &PrinterJob, b: &PrinterJob| a.name == b.name && a.total_layers == b.total_layers && a.id == b.id && a.preview.is_some() == b.preview.is_some() && a.unmatched == b.unmatched;
    let job = match (prev, f.job.as_ref()) {
        (None, None) => return None,
        (Some(_), None) => return Some("the printer is on no job".into()),
        (Some(a), Some(b)) if same(a, b) => return None,
        (_, Some(job)) => job,
    };
    let name = job.name.as_deref().unwrap_or("-");
    let on = format!("the printer is on {name}, layer {}", job.layer_text());
    Some(match (job.id.as_deref().and_then(|id| f.job_of(id)), &job.unmatched) {
        (Some(copy), None) => format!("{on}: job {}, {}, {} layers, planned {:.0} s, head at {:.0} s of it", copy.meta.id, copy.state.label(), copy.meta.layers, copy.meta.planned, job.time),
        (_, why) => {
            let named: Vec<String> = f.jobs.iter().filter(|j| {
                (j.meta.printer.is_some() || job.id.as_ref() == Some(&j.meta.id))
                    && f.reporting_link().is_some_and(|(printer, p)| j.meta.for_report(printer, p))
                    && job.name.as_deref().is_some_and(|n| same_name(&j.meta.name, n, false) || same_name(&j.meta.name, n, true))
            }).map(|j| format!("{} layers {}", j.meta.layers, j.state.label())).collect();
            format!("{on}: no slice: {}; saved under that name: [{}]", why.as_deref().unwrap_or("-"), named.join(", "))
        }
    })
}

/// A replacement link has its own send counter and tracker, even when returning to the same printer.
/// A link that never reported lets go of its jobs too: without a report, every job for the
/// retired printer is reset, since clearing a send number, leaving a job's end to the printer's
/// reports and stopping a twin's virtual print are right for any of them.
pub fn unlink_printer(state: &mut PrintState, printer: &PrinterChoice, stopped: Option<&str>, now: f64) {
    let previous = state.printers.remove(printer);
    for i in 0..state.follow.jobs.len() {
        let mut job = state.follow.jobs.at_mut(i);
        let ours = match &previous {
            Some(report) => job.meta.for_report(printer, report),
            None => job.meta.for_printer(printer),
        };
        if !ours { continue; }
        job.link_send = 0;
        if job.state == JobState::Sent {
            job.restored = true;
            if let Some(why) = stopped.filter(|_| job.meta.virtual_printer) {
                job.stopped_reason = Some(why.into());
                drop(job);
                end_job(&mut state.follow, i, JobState::Stopped, now);
            }
        }
    }
    if printer == state.shown_choice() {
        project(state, now);
    }
}

/// Match this report and record job endings. Return the matching and terminal history rows.
pub fn reconcile_jobs(state: &mut PrintState, printer: &PrinterChoice, report: &fab_printer_link::Snapshot, now: f64) -> (Option<usize>, Option<usize>) {
    let matched = if report.state.busy() || matches!(report.state.gcode_state.as_deref(), Some("FINISH" | "FAILED")) {
        job_of_report(&state.follow, printer, report)
    } else { None };
    let terminal = end_jobs(state, printer, report, matched, now);
    (matched, terminal)
}

/// Match a stored snapshot again after a history or navigation change. Reusing it
/// preserves the time of its clock sample, including an exact virtual clock.
pub fn printer_changed(state: &mut PrintState, now: f64) -> bool {
    let shown = state.shown_choice().clone();
    recheck_report(state, &shown, now)
}

/// Reconcile a stored report after history changes, without dating its clock sample anew.
pub fn recheck_report(state: &mut PrintState, printer: &PrinterChoice, now: f64) -> bool {
    let Some((entry, snapshot)) = state.printers.installed(printer).and_then(|e| Some((e, e.report.as_ref()?.snapshot.clone()))) else {
        return printer == state.shown_choice() && project(state, now);
    };
    let sampled_at = entry.heard.filter(|(id, _)| *id == Arc::as_ptr(&snapshot.state) as usize)
        .map_or(now, |(_, at)| entry.clock.as_ref().map_or(at, |c| c.synced_at));
    record_report(state, printer, &snapshot, sampled_at, now)
}

/// Record this incarnation's report even when another printer is on screen.
pub fn reported(state: &mut PrintState, printer: &PrinterChoice, now: f64) -> bool {
    let Some(snapshot) = state.printer_of(printer).cloned() else { return false };
    record_report(state, printer, &snapshot, now, now)
}

fn record_report(state: &mut PrintState, printer: &PrinterChoice, snapshot: &fab_printer_link::Snapshot, sampled_at: f64, now: f64) -> bool {
    let (matched, terminal) = reconcile_jobs(state, printer, snapshot, now);
    let entry = state.printers.0.iter_mut().find(|e| &e.id == printer).unwrap();
    let identity = Arc::as_ptr(&snapshot.state) as usize;
    if entry.heard.is_none_or(|(last, _)| last != identity) {
        entry.heard = Some((identity, sampled_at));
    }
    let id = matched.map(|i| &state.follow.jobs[i].meta.id);
    entry.clock = snapshot.state.busy().then(|| JobClock::update(entry.clock.as_ref(), id, &snapshot.state, sampled_at));
    let terminal = terminal.map(|i| &state.follow.jobs[i].meta.id);
    if entry.terminal.as_ref() != terminal { entry.terminal = terminal.cloned(); }
    printer == state.shown_choice() && project(state, now)
}

/// Place the single Monitor follower from the shown link, using geometry only here.
pub fn project(state: &mut PrintState, now: f64) -> bool {
    let held = state.monitor_holds();
    let entry = state.printers.installed(state.shown_choice());
    let report = entry.and_then(|e| e.report.as_ref());
    let reporting = entry.filter(|_| report.is_some()).map(|e| &e.id);
    if state.follow.reporting_printer.as_ref() != reporting {
        state.follow.reporting_printer = reporting.cloned();
    }
    state.follow.reporting_snapshot = report.map(|r| r.snapshot.clone());
    state.follow.heard = entry.and_then(|e| e.heard);
    let terminal = entry.and_then(|e| e.terminal.as_ref());
    if state.follow.terminal_job.as_ref() != terminal {
        state.follow.terminal_job = terminal.cloned();
    }
    let job = entry.and_then(|e| e.clock.as_ref()).zip(report)
        .map(|(clock, report)| clock.project(&report.snapshot.state, &state.follow));
    if job.is_some() { state.follow.closed = false; }
    let prev = std::mem::replace(&mut state.follow.job, job);
    if let Some(line) = match_line(prev.as_ref(), &state.follow) {
        log!("fab printer: {line}");
    }
    if let Some((id, time)) = state.follow.job.as_ref().filter(|j| j.preview.is_some()).and_then(|j| Some((j.id.clone()?, j.time))) {
        if let Some(mut copy) = state.follow.job_of_mut(&id).filter(|c| !c.state.ended()) {
            copy.reached = time;
        }
    }
    if held && !state.monitor_holds() {
        state.release_monitor();
    }
    state.bump();
    place(state, now)
}

/// Where the head of Monitor's job is at `now`, and the playback there while following: the
/// layer it prints, what is on the plate of a job that stopped, or the whole job when none of it
/// is known to be printed. Returns true while the nozzle keeps moving, also while the view looks
/// elsewhere (the head moves on).
pub fn place(state: &mut PrintState, now: f64) -> bool {
    let moving = place_on_job(state, now);
    state.follow.head_moves = moving;
    moving
}

fn place_on_job(state: &mut PrintState, now: f64) -> bool {
    let Some(pv) = state.monitor_preview().cloned() else { return false };
    if state.follow.stats.as_ref().is_none_or(|(of, _)| !Arc::ptr_eq(of, &pv)) {
        state.follow.stats = Some((pv.clone(), Arc::new(super::job_stats::JobStats::of(&pv))));
        state.bump();
    }
    let (live, printing, moving) = match state.follow.shown_printing() {
        Some(job) if job.layer > 0 => {
            let t = job.time_at(now);
            (t, Some(job.layer_index(&pv)), job.running && t < job.limit)
        }
        Some(_) => (0.0, None, false),
        None => (state.follow.shown().map_or(0.0, |s| if s.state == JobState::Finished { pv.total } else { s.reached }), None, false),
    };
    state.follow.live = live;
    if !state.follow.on {
        if !state.play.active {
            state.play.active = true;
            state.bump();
        }
        return moving;
    }
    let unseen = state.follow.shown().is_some_and(|s| s.state == JobState::EndedUnseen);
    let (time, hi) = match printing {
        Some(layer) => (live, layer),
        None if live > 0.0 && live < pv.total && !unseen => (live, pv.layers.get(pv.layer_at(live)).map_or(pv.max_layer(), |l| l.layer)),
        None => (pv.total, pv.max_layer()),
    };
    let p = &mut state.play;
    if p.active && !p.playing && p.layer_lo == 0 && p.layer_hi == hi && p.time == time && state.focus_layer == Some(hi) {
        return moving;
    }
    let changed = !p.active || p.playing || p.layer_lo != 0 || p.layer_hi != hi || state.focus_layer != Some(hi);
    p.active = true;
    p.playing = false;
    p.layer_lo = 0;
    p.layer_hi = hi;
    p.follow_top = hi >= pv.max_layer();
    p.time = time;
    if let Some(frac) = super::layer_fraction(&pv, hi, time) {
        p.layer_frac = frac;
    }
    state.focus_layer = Some(hi);
    // In-layer clock motion only affects the nozzle and playback readouts.
    if changed { state.bump(); }
    moving
}

/// A playback action the user makes by hand ends following.
pub(super) fn manual(action: &PrintAction) -> bool {
    matches!(action, PrintAction::Play(true) | PrintAction::Seek(_) | PrintAction::Scrub(_) | PrintAction::SetTopLayer(_) | PrintAction::SetBottomLayer(_))
}

#[cfg(test)]
#[path = "follow_tests.rs"]
pub(crate) mod tests;
