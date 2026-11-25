//! PARKED (not in the build): web grabs record through a browser root (the
//! Browsers graph, its tabs and recorders: Stage's `ProductRuntime`), which
//! Makepad Story does not have yet. Their consumers in the CUT page, the
//! storyboard, the chat and the tool host are `cfg(any())` until it does.
//!
//! Web grabs and streams (the CUT page's Web source and the AI's
//! `web_grab_*` tools): a pasted address becomes a clip in the library.
//!
//! A grab records through exactly the path the WEB tab records with: a
//! `BrowserTab` and its `AVRecorder` added to the Browsers graph (node ids
//! `grab_<n>` / `grab_<n>_rec`, left out of the WEB tab strip), recording
//! mode and the recorder worker, into the local web-recordings library the
//! VJ's WEB lane reads. What is added here is the driving and the ending:
//!
//! 1. The tab opens the address (YouTube: the watch page at the in point).
//!    Page scripts (`browser_media::grab`) answer a cookie page, skip a
//!    skippable ad, unmute, seek once and play; a refused autoplay gets one
//!    real click. Protected (DRM) video is refused with the reason.
//! 2. When the main video plays at the in point, `record` goes on. YouTube
//!    plays in real time, so a grab takes as long as its range; the job's
//!    progress is the committed seconds over the range.
//! 3. An ad or a stall that ends the recording (another source) makes the
//!    grab wait for the video again and record the rest as another piece.
//! 4. At the out point (or the video's end) `record` goes off, the tab is
//!    closed through `BrowserTabs::close` (its ordered close), and a worker
//!    flattens the pieces into one MP4 and publishes it as a `Video` asset
//!    with its provenance (address, title, range, capture date), so it
//!    drags onto the timeline like any video.
//!
//! A **stream** is a grab with no out point: it records until frozen. While
//! it runs it is a growing recording (the VJ's WEB lane plays it live); a
//! snapshot publishes what is recorded so far as a revision marked live, for
//! the EDIT preview; an export refuses while a live snapshot is on the
//! timeline and offers to grab it (freeze: stop, publish the final revision
//! under the same asset id, repoint the clips).
//!
//! Profiles: the page runs in Stage's browser profile. Chromium allows one
//! process per profile: the first Stage takes `~/.makepad-cef/makepad-stage`
//! (the user's logged-in session); a second instance falls back to a
//! throwaway per-process profile unless `MAKEPAD_CEF_PROFILE_DIR` names its
//! own. Grabs inside a running Stage use that Stage's session.
//!
//! Main-loop cost: per job one status poll every half second (two small
//! page scripts), a few comparisons, and nothing else; flattening, frames
//! and publishing run on one worker thread.

use makepad_asset_connection as asset_connection;
use super::edits::{EditRequest, NewNode, NewWire};
use super::runtime::Root;
use makepad_asset_connection::redact;
use super::cut::{WebJobRow, WebRequest};
use super::StoryApp;
use makepad_asset_client::{AssetClient, PublishBundle, PublishBundleFile, PublishRights, PublishThumbnail};
use makepad_asset_data::{AssetId, AssetKind, AssetRevisionRef, DerivativePolicy, FileRole, MediaType, Redistribution, ThumbnailMedia};
use makepad_flow::Literal;
use makepad_stage_asset_stream::TimelineSnapshot;
use makepad_stage_browser_media::flatten::{self, Piece, Sample};
pub use makepad_stage_browser_media::grab::{clock, parse_web_url, GrabRange, Provenance, WebSource};
use makepad_stage_browser_media::grab::{self, PageStatus};
use makepad_stage_browser_media::{BrowserCommand, MouseButton, RecorderState, TabHandle};
use makepad_story_edit_render::MediaResolver;
use makepad_story_cut::{AssetRef, MediaRef};
use makepad_strict_json::{self as json, Value as Json};
use makepad_widgets::makepad_platform::thread::SignalToUI;
use makepad_widgets::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

const NAMESPACE: &str = "stage";
/// Grab tab nodes are named `grab_<n>`, their recorders `grab_<n>_rec`.
const TAB_PREFIX: &str = grab::GRAB_NODE_PREFIX;
/// How often a job polls its page.
const POLL: f64 = 0.5;
/// A script not answered within this is given up.
const SCRIPT_DEADLINE: f64 = 5.0;
/// How long a page may take to start playing the video.
const ARM_TIMEOUT: f64 = 120.0;
/// Pieces one grab may be made of (each an interruption survived).
const MAX_PIECES: usize = 12;
/// Grab jobs kept (finished ones beyond this are forgotten, oldest first).
const MAX_JOBS: usize = 64;
/// Picture width of sampled frames, by default and at most.
const FRAME_WIDTH: u32 = 640;
const MAX_FRAME_WIDTH: u32 = 1920;
/// Frames one `web_grab_frames` call may write.
const MAX_FRAMES: usize = 2000;

/// Where a grab stands.
#[derive(Clone, Debug, PartialEq)]
pub enum GrabState {
    /// The tab is being added or its page loads.
    Opening,
    /// Waiting for the video to play (an ad, a cookie page, buffering): why.
    Waiting(String),
    Recording,
    /// Recording ended; the pieces are being flattened and published.
    Finishing,
    Done,
    Failed(String),
    Cancelled,
}

impl GrabState {
    pub fn label(&self) -> String {
        match self {
            GrabState::Opening => "opening".into(),
            GrabState::Waiting(why) => format!("waiting: {why}"),
            GrabState::Recording => "recording".into(),
            GrabState::Finishing => "finishing".into(),
            GrabState::Done => "done".into(),
            GrabState::Failed(why) => format!("failed: {why}"),
            GrabState::Cancelled => "cancelled".into(),
        }
    }

    pub fn ended(&self) -> bool {
        matches!(self, GrabState::Done | GrabState::Failed(_) | GrabState::Cancelled)
    }

    fn id(&self) -> &'static str {
        match self {
            GrabState::Opening => "opening",
            GrabState::Waiting(_) => "waiting",
            GrabState::Recording => "recording",
            GrabState::Finishing => "finishing",
            GrabState::Done => "done",
            GrabState::Failed(_) => "failed",
            GrabState::Cancelled => "cancelled",
        }
    }
}

/// A grab job as the UI, the storyboard and the AI see it.
#[derive(Clone, Debug)]
pub struct GrabView {
    pub job: u64,
    pub url: String,
    pub title: String,
    pub author: String,
    pub range: GrabRange,
    pub stream: bool,
    pub state: GrabState,
    /// Seconds of the source recorded so far (all pieces).
    pub recorded_s: f64,
    /// Seconds the grab is to hold, when known (not for a stream).
    pub target_s: Option<f64>,
    /// The finished clip (a stream: its newest snapshot or its frozen one).
    pub asset: Option<AssetRevisionRef>,
    /// A stream's snapshot is still live (must be grabbed before export).
    pub live: bool,
    pub captured_unix_ms: i64,
    /// Where the grab's files are (the MP4, frames, transcript).
    pub dir: PathBuf,
    pub pieces: usize,
}

impl GrabView {
    pub fn progress(&self) -> Option<f64> {
        match self.state {
            GrabState::Done => Some(1.0),
            _ => self.target_s.filter(|t| *t > 0.0).map(|target| (self.recorded_s / target).clamp(0.0, 1.0)),
        }
    }

    pub fn display_title(&self) -> String {
        if self.title.trim().is_empty() { self.url.clone() } else { self.title.clone() }
    }

    /// "recording 0:42 / 3:10 · youtube.com · 1:30–4:40".
    pub fn detail(&self) -> String {
        let mut parts = vec![self.state.label()];
        if self.recorded_s > 0.0 || matches!(self.state, GrabState::Recording) {
            parts.push(match self.target_s {
                Some(target) => format!("{} / {}", clock(self.recorded_s), clock(target)),
                None => clock(self.recorded_s),
            });
        }
        if self.stream {
            parts.push(if self.live { "LIVE stream".into() } else { "stream (frozen)".into() });
        }
        parts.push(self.range.label());
        parts.join(" · ")
    }
}

/// Captions or transcript read from the page, and its description.
#[derive(Clone, Debug, Default)]
pub struct Transcript {
    /// `loading`, `panel`, `done`, `none` or `error`.
    pub state: String,
    pub source: String,
    pub lang: String,
    /// `(source seconds, length, text)`.
    pub lines: Vec<(f64, f64, String)>,
    pub why: String,
    pub description: String,
    pub keywords: Vec<String>,
    /// What the player showed as captions while it played: `(source
    /// seconds, text)`.
    pub captions: Vec<(f64, String)>,
}

impl Transcript {
    /// The page's full transcript when it could be read, else the captions
    /// the player showed during the grab.
    pub fn lines(&self) -> (Vec<(f64, String)>, &'static str) {
        if !self.lines.is_empty() {
            (self.lines.iter().map(|(t, _, text)| (*t, text.clone())).collect(), "transcript")
        } else if !self.captions.is_empty() {
            (grab::collapse_captions(&self.captions, 14), "player captions")
        } else {
            (Vec::new(), "none")
        }
    }
}

enum Ask {
    Drive,
    Status,
    TranscriptStart,
    TranscriptRead,
    FileFind,
    FileStatus,
    FileChunk { part: usize, offset: u64 },
}

/// A grab of the media file behind a page whose video cannot play here (it
/// is H.264; this Chromium has no H.264 decoder): the page finds and fetches
/// the file with its own network, and hands it out in base64 chunks.
struct FileGrab {
    stage: FileStage,
    candidates: Vec<String>,
    /// The candidate being fetched.
    tried: usize,
    fetch_sent: bool,
    /// A file script is waiting for its answer.
    pending: bool,
    next_poll: f64,
    got: u64,
    /// Each fetched part: kind (`video`/`audio`), size, where it is written,
    /// bytes written so far.
    parts: Vec<(String, u64, PathBuf, u64)>,
    errors: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum FileStage {
    Find,
    Fetch,
    Pull,
}

/// One recording a grab is made of: its id, where in the source it began,
/// and its newest snapshot.
/// One recording a grab is made of. Recording mode plays the video for
/// seconds while it prepares, so a piece starts before its target: once the
/// recording runs the page is put back to the target, and the first picture
/// after that (its timeline frame and media time) is where the piece starts.
struct PieceRef {
    recording: u64,
    /// Where in the source this piece is to begin (the in point, or where
    /// the pieces before it stopped).
    source_s: f64,
    snapshot: Option<Arc<TimelineSnapshot>>,
    ended: bool,
    /// The newest picture's timeline frame when the page was put back.
    seek_tick: Option<u64>,
    /// The first picture at or before `source_s` after that.
    start: Option<grab::Anchor>,
    /// The newest picture, only ever forward in the source (a Short loops;
    /// its end is before the loop).
    last: Option<grab::Anchor>,
}

impl PieceRef {
    /// Take the recording's newest anchor.
    fn observe(&mut self, anchor: Option<(grab::Anchor, grab::Anchor)>) {
        let Some((_, newest)) = anchor else { return };
        if self.last.is_none_or(|last| newest.1 >= last.1 && newest.0 >= last.0) {
            self.last = Some(newest);
        }
        if self.start.is_none() {
            if let Some(seek) = self.seek_tick {
                let media = newest.1 as f64 / 1e6;
                if newest.0 > seek && media <= self.source_s + 0.1 && media >= self.source_s - grab::SEEK_LEAD_S - 2.0 {
                    self.start = Some(newest);
                    // What came before the seek is not the source's order.
                    self.last = Some(newest);
                }
            }
        }
    }

    /// The source seconds this piece has reached, once it started.
    fn reached(&self) -> Option<f64> {
        let snapshot = self.snapshot.as_ref()?;
        self.start?;
        let base = snapshot.time_base;
        let rate = base.den as f64 / base.num.max(1) as f64;
        Some(grab::reached(rate, snapshot.committed_end, self.last?))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Adding,
    Arming,
    Recording,
    /// `record` goes off; waiting for the recording to end.
    Stopping,
    /// The tab is closed and the worker flattens and publishes.
    Finishing,
    Ended,
}

struct Job {
    view: GrabView,
    source: WebSource,
    tab: String,
    recorder: String,
    phase: Phase,
    added_at: f64,
    handle: Option<TabHandle>,
    pieces: Vec<PieceRef>,
    /// The newest recording id when `record` went on: a higher one is ours.
    newest_before: u64,
    record_on: bool,
    receipt: Option<u64>,
    asks: Vec<(u64, Ask, f64)>,
    next_poll: f64,
    status: Option<PageStatus>,
    arm_since: f64,
    clicks: u8,
    clicked_at: f64,
    skipped_at: f64,
    transcript: Transcript,
    transcript_until: f64,
    transcript_poll: f64,
    close_sent: bool,
    cancel: Arc<AtomicBool>,
    /// Stop at the next poll (cancel, freeze, or the range is complete).
    stop: Option<StopReason>,
    /// Shared with the worker while finishing.
    finish_progress: Arc<Mutex<f64>>,
    /// A stream's asset id, minted by its first snapshot, kept after.
    stream_asset: Option<AssetId>,
    /// Taking the page's media file instead of recording its video.
    file: Option<FileGrab>,
    /// The grab's own MP4 once a file grab is finished (its frames come from it).
    file_out: Option<PathBuf>,
    /// Timeline position to land the finished clip at (a paste).
    land_at: Option<f64>,
    note: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum StopReason {
    Complete,
    Freeze,
    Cancel,
}

enum Work {
    /// A fetched media file: transcode the range, publish it.
    File { job: u64, video: PathBuf, audio: Option<PathBuf>, from_s: f64, to_s: Option<f64>, dir: PathBuf, provenance: Provenance, progress: Arc<Mutex<f64>>, cancel: Arc<AtomicBool> },
    Finish { job: u64, pieces: Vec<Piece>, dir: PathBuf, provenance: Provenance, transcript: Option<String>, asset_id: Option<AssetId>, snapshot: bool, progress: Arc<Mutex<f64>>, cancel: Arc<AtomicBool> },
    Frames { request: u64, source: FrameSource, every_s: f64, scenes: bool, max_width: u32, dir: PathBuf, from_s: f64, to_s: Option<f64>, source_offset: f64, sheet: bool, cancel: Arc<AtomicBool> },
}

enum FrameSource {
    Pieces(Vec<Piece>),
    File(PathBuf),
    Asset(AssetRevisionRef),
}

enum Done {
    Finished { job: u64, snapshot: bool, result: Result<(AssetRevisionRef, f64), String> },
    Frames { request: u64, result: Result<FramesOut, String> },
}

#[derive(Clone, Debug, Default)]
pub struct FramesOut {
    /// `(grab seconds, source seconds, file, is a scene change)`.
    pub frames: Vec<(f64, f64, PathBuf, bool)>,
    pub sheet: Option<PathBuf>,
    pub sheet_png: Option<Vec<u8>>,
    pub seconds: f64,
}

/// Every grab job of this Stage, and the worker that finishes them.
#[derive(Default)]
pub(super) struct WebGrabs {
    jobs: Vec<Job>,
    next: u64,
    next_request: u64,
    worker: Option<(SyncSender<Work>, Receiver<Done>)>,
    held: std::collections::VecDeque<Work>,
    worker_error: Option<String>,
    /// Answers of frame requests, until taken.
    frames: std::collections::HashMap<u64, Result<FramesOut, String>>,
    /// Anything shown changed since the page last looked.
    pub serial: u64,
    /// Finished clips to land on the EDIT timeline: (asset, at seconds).
    pub landings: Vec<(AssetRevisionRef, f64, String)>,
    /// Streams frozen: their clips move to this final revision.
    pub frozen: Vec<AssetRevisionRef>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn grabs_dir() -> PathBuf {
    makepad_ai_hub::home::makepad_home().join("stage-product").join("web-grabs")
}

impl WebGrabs {
    fn job(&self, id: u64) -> Option<&Job> {
        self.jobs.iter().find(|job| job.view.job == id)
    }

    fn job_mut(&mut self, id: u64) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|job| job.view.job == id)
    }

    pub fn views(&self) -> Vec<GrabView> {
        self.jobs.iter().rev().map(|job| job.view.clone()).collect()
    }

    fn send(&mut self, cx: &mut Cx, work: Work) {
        if self.worker.is_none() && self.worker_error.is_none() {
            let (job_tx, job_rx) = sync_channel::<Work>(4);
            let (done_tx, done_rx) = sync_channel::<Done>(8);
            let options = ThreadOptions { name: Some(Arc::from("stage-web-grabs")), stack_size: Some(8 * 1024 * 1024), priority: CxThreadPriority::Utility };
            match cx.thread_spawner().spawn_worker(options, move || run(job_rx, done_tx)) {
                Ok(handle) => {
                    handle.detach();
                    self.worker = Some((job_tx, done_rx));
                }
                Err(error) => self.worker_error = Some(format!("web grab worker: {error:?}")),
            }
        }
        self.held.push_back(work);
        self.flush();
    }

    fn flush(&mut self) {
        let Some((jobs, _)) = &self.worker else { return };
        while let Some(work) = self.held.pop_front() {
            match jobs.try_send(work) {
                Ok(()) => {}
                Err(TrySendError::Full(work)) | Err(TrySendError::Disconnected(work)) => {
                    self.held.push_front(work);
                    break;
                }
            }
        }
    }
}

// ------------------------------------------------------------------ worker

fn run(jobs: Receiver<Work>, done: SyncSender<Done>) {
    let mut client: Option<AssetClient> = None;
    while let Ok(work) = jobs.recv() {
        let reply = match work {
            Work::File { job, video, audio, from_s, to_s, dir, provenance, progress, cancel } => {
                let result = finish_file(&mut client, &video, audio.as_deref(), from_s, to_s, &dir, provenance, &progress, &cancel);
                Done::Finished { job, snapshot: false, result }
            }
            Work::Finish { job, pieces, dir, provenance, transcript, asset_id, snapshot, progress, cancel } => {
                let result = finish(&mut client, &pieces, &dir, &provenance, transcript.as_deref(), asset_id, snapshot, &progress, &cancel);
                Done::Finished { job, snapshot, result }
            }
            Work::Frames { request, source, every_s, scenes, max_width, dir, from_s, to_s, source_offset, sheet, cancel } => {
                let result = frames(&mut client, source, every_s, scenes, max_width, &dir, from_s, to_s, source_offset, sheet, &cancel);
                Done::Frames { request, result }
            }
        };
        if done.send(reply).is_err() {
            break;
        }
        SignalToUI::set_ui_signal();
    }
}

fn connected(client: &mut Option<AssetClient>) -> Result<&mut AssetClient, String> {
    asset_connection::connected(client, &asset_connection::origin())
}

fn thumbnail(rgb: &[u8], size: (u32, u32)) -> Result<PublishThumbnail, String> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let scale = (256.0 / w.min(h).max(1) as f64).max(1.0).min(4096.0 / w.max(h).max(1) as f64);
    let (tw, th) = (((w as f64 * scale).round() as usize).max(256), ((h as f64 * scale).round() as usize).max(256));
    let mut out = Vec::with_capacity(tw * th * 3);
    for y in 0..th {
        let sy = ((y * h) / th).min(h - 1);
        for x in 0..tw {
            let sx = ((x * w) / tw).min(w - 1);
            out.extend_from_slice(&rgb[(sy * w + sx) * 3..(sy * w + sx) * 3 + 3]);
        }
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 85).encode(&out, tw as u16, th as u16, jpeg_encoder::ColorType::Rgb).map_err(|error| format!("thumbnail: {error}"))?;
    Ok(PublishThumbnail::plain(jpeg, ThumbnailMedia::Jpeg, tw as u32, th as u32))
}

/// Web grabs are kept for reference and local use on this LAN; their
/// source's terms stay the source's.
fn rights(url: &str) -> PublishRights {
    PublishRights::declared("LicenseRef-Web-Grab", "Grabbed from the web for reference; the source's terms apply", url, Redistribution::LanLocal, DerivativePolicy::LocalPreview)
}

#[allow(clippy::too_many_arguments)]
fn finish(
    client: &mut Option<AssetClient>,
    pieces: &[Piece],
    dir: &std::path::Path,
    provenance: &Provenance,
    transcript: Option<&str>,
    asset_id: Option<AssetId>,
    snapshot: bool,
    progress: &Mutex<f64>,
    cancel: &AtomicBool,
) -> Result<(AssetRevisionRef, f64), String> {
    std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    // A fresh name per publish: an upload never reads a file being rewritten.
    let out = dir.join(if snapshot { format!("snapshot-{}.mp4", now_ms()) } else { "grab.mp4".to_string() });
    let made = flatten::flatten(pieces, &out, cancel, &mut |share| {
        if let Ok(mut slot) = progress.lock() {
            *slot = share;
        }
    })?;
    let _ = std::fs::write(dir.join("provenance.txt"), provenance.encode());
    if let Some(text) = transcript {
        let _ = std::fs::write(dir.join("transcript.txt"), text);
    }
    publish(client, &out, &made, provenance, asset_id)
}

/// A file grab: the fetched file's range as the grab's MP4, published.
#[allow(clippy::too_many_arguments)]
fn finish_file(
    client: &mut Option<AssetClient>,
    video: &std::path::Path,
    audio: Option<&std::path::Path>,
    from_s: f64,
    to_s: Option<f64>,
    dir: &std::path::Path,
    mut provenance: Provenance,
    progress: &Mutex<f64>,
    cancel: &AtomicBool,
) -> Result<(AssetRevisionRef, f64), String> {
    let out = dir.join("grab.mp4");
    let made = flatten::transcode_file(video, audio, from_s, to_s, &out, cancel, &mut |share| {
        if let Ok(mut slot) = progress.lock() {
            *slot = share;
        }
    })?;
    provenance.range = GrabRange::new(from_s, Some(from_s + made.seconds))?;
    let _ = std::fs::write(dir.join("provenance.txt"), provenance.encode());
    publish(client, &out, &made, &provenance, None)
}

fn publish(client: &mut Option<AssetClient>, out: &std::path::Path, made: &flatten::Flattened, provenance: &Provenance, asset_id: Option<AssetId>) -> Result<(AssetRevisionRef, f64), String> {
    let (pw, ph, rgb) = made.poster.clone().unwrap_or((made.width, made.height, vec![0; (made.width * made.height * 3) as usize]));
    let client = connected(client)?;
    let title = if provenance.title.trim().is_empty() { provenance.url.clone() } else { provenance.title.clone() };
    let files = vec![PublishBundleFile::file(FileRole::Video, MediaType::Mp4, out.to_path_buf(), None)];
    let mut bundle = PublishBundle::new(NAMESPACE, AssetKind::Video, title, files, thumbnail(&rgb, (pw, ph))?, rights(&provenance.url));
    bundle.asset_id = asset_id;
    bundle.media_millis = (made.seconds * 1000.0).round() as u32;
    bundle.description = provenance.summary();
    bundle.source_url = provenance.url.clone();
    bundle.provenance = provenance.encode();
    bundle.creator = provenance.author.clone();
    bundle.generator = "stage-web-grab".into();
    bundle.tags = vec!["web-grab".into()];
    if provenance.youtube.is_some() {
        bundle.tags.push("youtube".into());
    }
    if provenance.live {
        bundle.tags.push("web-stream".into());
    }
    let published = client.publish_bundle(&bundle).map_err(redact)?;
    Ok((AssetRevisionRef { asset_id: published.asset_id, revision: published.revision }, made.seconds))
}

/// The times sampled: every `every_s` from `from_s`, plus (for scene
/// detection) every half second, merged and ascending.
fn sample_times(from_s: f64, to_s: f64, every_s: f64, scenes: bool) -> (Vec<f64>, Vec<bool>) {
    let mut times: Vec<(f64, bool)> = Vec::new();
    let mut t = from_s;
    while t < to_s && times.len() < MAX_FRAMES {
        times.push((t, true));
        t += every_s;
    }
    if scenes {
        let step = 0.5f64.min(every_s);
        let mut t = from_s;
        while t < to_s && times.len() < MAX_FRAMES * 4 {
            if !times.iter().any(|(at, _)| (at - t).abs() < step * 0.25) {
                times.push((t, false));
            }
            t += step;
        }
    }
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    times.into_iter().unzip()
}

#[allow(clippy::too_many_arguments)]
fn frames(
    client: &mut Option<AssetClient>,
    source: FrameSource,
    every_s: f64,
    scenes: bool,
    max_width: u32,
    dir: &std::path::Path,
    from_s: f64,
    to_s: Option<f64>,
    source_offset: f64,
    sheet: bool,
    cancel: &AtomicBool,
) -> Result<FramesOut, String> {
    std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let (samples, seconds): (Vec<Sample>, f64) = match source {
        FrameSource::File(path) => {
            let info = makepad_widgets::makepad_platform::video_file::VideoFileDecoder::open(&path.to_string_lossy()).map_err(|error| error.to_string())?.info().clone();
            let seconds = info.duration_100ns as f64 / 1e7;
            let end = to_s.unwrap_or(seconds).min(if seconds > 0.0 { seconds } else { f64::MAX });
            let (times, _) = sample_times(from_s, end, every_s, scenes);
            (flatten::sample_file(&path, &times, max_width, cancel)?, seconds)
        }
        FrameSource::Pieces(pieces) => {
            let seconds = flatten::pieces_seconds(&pieces);
            let (times, _) = sample_times(from_s, to_s.unwrap_or(seconds).min(seconds), every_s, scenes);
            (flatten::sample(&pieces, &times, max_width, cancel)?, seconds)
        }
        FrameSource::Asset(reference) => {
            let client = connected(client)?;
            let mut store = makepad_story_edit_render::StoreMedia::new(client.lane_clone());
            let media = MediaRef::Asset(AssetRef { id: reference.asset_id.to_string(), rev: reference.revision.to_string() });
            let resolved = store.resolve(&media)?;
            // The platform decoder names its container by extension.
            let path = if resolved.path.extension().is_some() {
                resolved.path.clone()
            } else {
                let named = dir.join("source.mp4");
                let _ = std::fs::remove_file(&named);
                std::fs::hard_link(&resolved.path, &named).or_else(|_| std::fs::copy(&resolved.path, &named).map(|_| ())).map_err(|error| format!("{}: {error}", named.display()))?;
                named
            };
            let info = makepad_widgets::makepad_platform::video_file::VideoFileDecoder::open(&path.to_string_lossy()).map_err(|error| error.to_string())?.info().clone();
            let seconds = info.duration_100ns as f64 / 1e7;
            let end = to_s.unwrap_or(seconds).min(if seconds > 0.0 { seconds } else { f64::MAX });
            let (times, _) = sample_times(from_s, end, every_s, scenes);
            (flatten::sample_file(&path, &times, max_width, cancel)?, seconds)
        }
    };
    let (grid, _) = sample_times(from_s, f64::MAX, every_s, false);
    let signatures: Vec<_> = samples.iter().map(|sample| sample.signature).collect();
    let cuts: std::collections::HashSet<usize> = if scenes { flatten::scene_changes(&signatures, 10.0).into_iter().collect() } else { Default::default() };
    let mut out = FramesOut { seconds, ..Default::default() };
    let mut kept: Vec<&Sample> = Vec::new();
    for (index, sample) in samples.iter().enumerate() {
        let on_grid = grid.iter().any(|at| (at - sample.at).abs() < 1e-6);
        let cut = cuts.contains(&index);
        if !on_grid && !cut {
            continue;
        }
        let path = dir.join(format!("t{:08.2}.png", sample.at + source_offset));
        let png = makepad_ai_hub::testpattern::encode_png_rgb8(&sample.rgb, sample.width as usize, sample.height as usize).map_err(|error| error.to_string())?;
        std::fs::write(&path, png).map_err(|error| format!("{}: {error}", path.display()))?;
        out.frames.push((sample.at, sample.at + source_offset, path, cut));
        kept.push(sample);
    }
    if sheet && !kept.is_empty() {
        let (w, h, rgb) = contact_sheet(&kept, &out.frames.iter().map(|f| (f.1, f.3)).collect::<Vec<_>>());
        let png = makepad_ai_hub::testpattern::encode_png_rgb8(&rgb, w, h).map_err(|error| error.to_string())?;
        let path = dir.join("contact-sheet.png");
        std::fs::write(&path, &png).map_err(|error| format!("{}: {error}", path.display()))?;
        out.sheet = Some(path);
        out.sheet_png = Some(png);
    }
    Ok(out)
}

// ------------------------------------------------------------ contact sheet

/// 3×5 digits and `:` `.` for time labels.
const GLYPHS: [(char, [u8; 5]); 12] = [
    ('0', [7, 5, 5, 5, 7]), ('1', [2, 6, 2, 2, 7]), ('2', [7, 1, 7, 4, 7]), ('3', [7, 1, 7, 1, 7]), ('4', [5, 5, 7, 1, 1]),
    ('5', [7, 4, 7, 1, 7]), ('6', [7, 4, 7, 5, 7]), ('7', [7, 1, 2, 2, 2]), ('8', [7, 5, 7, 5, 7]), ('9', [7, 5, 7, 1, 7]),
    (':', [0, 2, 0, 2, 0]), ('.', [0, 0, 0, 0, 2]),
];

fn draw_text(rgb: &mut [u8], width: usize, x: usize, y: usize, text: &str, scale: usize, color: [u8; 3]) {
    let mut cx = x;
    for c in text.chars() {
        if let Some((_, rows)) = GLYPHS.iter().find(|(g, _)| *g == c) {
            for (ry, bits) in rows.iter().enumerate() {
                for rx in 0..3 {
                    if bits & (4 >> rx) != 0 {
                        for sy in 0..scale {
                            for sx in 0..scale {
                                let (px, py) = (cx + rx * scale + sx, y + ry * scale + sy);
                                let p = (py * width + px) * 3;
                                if p + 2 < rgb.len() && px < width {
                                    rgb[p..p + 3].copy_from_slice(&color);
                                }
                            }
                        }
                    }
                }
            }
        }
        cx += 4 * scale;
    }
}

/// A grid of the pictures, each labelled with its source time; scene
/// changes are framed in orange.
fn contact_sheet(samples: &[&Sample], labels: &[(f64, bool)]) -> (usize, usize, Vec<u8>) {
    let columns = 6usize;
    let cell_w = 320usize;
    let cell_h = samples.first().map_or(180, |s| (cell_w * s.height as usize / s.width.max(1) as usize).max(1));
    let label_h = 16usize;
    let rows = samples.len().div_ceil(columns);
    let (width, height) = (columns * cell_w, rows * (cell_h + label_h));
    let mut rgb = vec![16u8; width * height * 3];
    for (index, sample) in samples.iter().enumerate() {
        let (x0, y0) = ((index % columns) * cell_w, (index / columns) * (cell_h + label_h));
        let (sw, sh) = (sample.width as usize, sample.height as usize);
        for y in 0..cell_h {
            let sy = (y * sh / cell_h).min(sh.saturating_sub(1));
            for x in 0..cell_w {
                let sx = (x * sw / cell_w).min(sw.saturating_sub(1));
                let (s, d) = ((sy * sw + sx) * 3, ((y0 + y) * width + x0 + x) * 3);
                rgb[d..d + 3].copy_from_slice(&sample.rgb[s..s + 3]);
            }
        }
        let (at, cut) = labels[index];
        if cut {
            for x in 0..cell_w {
                for t in 0..3 {
                    for y in [y0 + t, y0 + cell_h - 1 - t] {
                        let d = (y * width + x0 + x) * 3;
                        rgb[d..d + 3].copy_from_slice(&[255, 140, 0]);
                    }
                }
            }
        }
        let text = format!("{}.{}", clock(at), ((at.fract()) * 10.0).floor() as u32);
        draw_text(&mut rgb, width, x0 + 4, y0 + cell_h + 3, &text, 2, if cut { [255, 160, 40] } else { [230, 230, 230] });
    }
    (width, height, rgb)
}

// ------------------------------------------------------------ the jobs

/// What a finished transcript says, as text: one `[m:ss] line` per caption.
fn transcript_text(transcript: &Transcript, title: &str, url: &str) -> String {
    let mut out = format!("{title}\n{url}\n");
    if !transcript.description.is_empty() {
        out.push_str("\n--- description ---\n");
        out.push_str(&transcript.description);
        out.push('\n');
    }
    let (lines, kind) = transcript.lines();
    out.push_str(&format!("\n--- {kind} ({} {}) ---\n", transcript.source, transcript.lang));
    for (at, text) in &lines {
        out.push_str(&format!("[{}] {text}\n", clock(*at)));
    }
    out
}

fn number(value: &Json) -> Option<f64> {
    match value {
        Json::Int(i) => Some(*i as f64),
        Json::F64(f) => Some(*f),
        _ => None,
    }
}

fn read_transcript(answer: &str, into: &mut Transcript) {
    let Ok(value) = json::parse(answer.as_bytes()) else { return };
    if let Some(info) = value.get("info").filter(|info| !info.is_null()) {
        into.description = info.get("description").and_then(Json::as_str).unwrap_or("").to_string();
        into.keywords = info.get("keywords").and_then(Json::as_arr).map(|list| list.iter().filter_map(Json::as_str).map(str::to_string).collect()).unwrap_or_default();
    }
    if let Some(cap) = value.get("cap").and_then(Json::as_arr) {
        into.captions = cap.iter().filter_map(|line| {
            let line = line.as_arr()?;
            Some((number(line.first()?)?, line.get(1)?.as_str()?.to_string()))
        }).collect();
    }
    let Some(tx) = value.get("tx").filter(|tx| !tx.is_null()) else { return };
    into.state = tx.get("state").and_then(Json::as_str).unwrap_or("").to_string();
    into.source = tx.get("source").and_then(Json::as_str).unwrap_or("").to_string();
    into.lang = tx.get("lang").and_then(Json::as_str).unwrap_or("").to_string();
    into.why = tx.get("why").or_else(|| tx.get("error")).and_then(Json::as_str).unwrap_or("").to_string();
    if let Some(lines) = tx.get("lines").and_then(Json::as_arr) {
        into.lines = lines.iter().filter_map(|line| {
            let line = line.as_arr()?;
            Some((number(line.first()?)?, number(line.get(1)?).unwrap_or(0.0), line.get(2)?.as_str()?.to_string()))
        }).collect();
    }
}

impl StoryApp {
    /// Start grabbing `url` (a page address; YouTube's forms are
    /// recognised) over `range`. Returns the job id.
    pub fn start_web_grab(&mut self, url: &str, range: GrabRange) -> Result<u64, String> {
        self.start_web_job(url, range, false)
    }

    fn start_web_job(&mut self, url: &str, range: GrabRange, stream: bool) -> Result<u64, String> {
        let source = parse_web_url(url).ok_or_else(|| format!("`{}` is not a web address", url.trim()))?;
        // A `t=` in the address is the in point unless one was given.
        let range = match source.start_s {
            Some(start) if range.start_s == 0.0 => GrabRange::new(start, range.end_s)?,
            _ => range,
        };
        let range = if stream { GrabRange { start_s: range.start_s, end_s: None } } else { range };
        self.runtime.browser_graph().ok_or_else(|| self.runtime.browser_unavailable())?;
        let grabs = &mut self.web_grabs;
        grabs.next += 1;
        let id = grabs.next;
        let stamp = now_ms();
        let (tab, recorder) = (format!("{TAB_PREFIX}{stamp}_{id}"), format!("{TAB_PREFIX}{stamp}_{id}_rec"));
        let dir = grabs_dir().join(format!("grab-{stamp}-{id}"));
        let view = GrabView {
            job: id, url: source.url.clone(), title: String::new(), author: String::new(), range, stream,
            state: GrabState::Opening, recorded_s: 0.0, target_s: range.length(), asset: None, live: stream,
            captured_unix_ms: stamp, dir, pieces: 0,
        };
        grabs.jobs.push(Job {
            view, source, tab, recorder, phase: Phase::Adding, added_at: 0.0, handle: None, pieces: Vec::new(), newest_before: 0,
            record_on: false, receipt: None, asks: Vec::new(), next_poll: 0.0, status: None, arm_since: 0.0, clicks: 0, clicked_at: 0.0, skipped_at: 0.0,
            transcript: Transcript::default(), transcript_until: 0.0, transcript_poll: 0.0, close_sent: false, cancel: Arc::new(AtomicBool::new(false)),
            stop: None, finish_progress: Arc::new(Mutex::new(0.0)), stream_asset: None, file: None, file_out: None, land_at: None, note: String::new(),
        });
        // Forget the oldest ended jobs past the bound.
        while grabs.jobs.len() > MAX_JOBS {
            match grabs.jobs.iter().position(|job| job.phase == Phase::Ended) {
                Some(index) => {
                    grabs.jobs.remove(index);
                }
                None => break,
            }
        }
        grabs.serial += 1;
        Ok(id)
    }

    /// A grab job as it stands.
    pub fn web_grab_job(&self, job: u64) -> Option<GrabView> {
        self.web_grabs.job(job).map(|job| job.view.clone())
    }

    /// Every grab job, newest first.
    pub fn web_grab_jobs(&self) -> Vec<GrabView> {
        self.web_grabs.views()
    }

    /// Land the finished clip of `job` on the EDIT timeline at `at`.
    pub fn land_web_grab(&mut self, job: u64, at: f64) {
        if let Some(job) = self.web_grabs.job_mut(job) {
            job.land_at = Some(at);
        }
    }

    /// Stop a grab: recorded pieces are thrown away (nothing is published).
    pub fn cancel_web_grab(&mut self, job: u64) -> Result<(), String> {
        let job = self.web_grabs.job_mut(job).ok_or("no such grab")?;
        if job.view.state.ended() {
            return Err("that grab has ended".into());
        }
        job.cancel.store(true, Ordering::Relaxed);
        job.stop = Some(StopReason::Cancel);
        Ok(())
    }

    /// Freeze a stream: stop recording and publish its final revision
    /// (the same asset its live snapshots are revisions of).
    pub fn freeze_web_stream(&mut self, job: u64) -> Result<(), String> {
        let job = self.web_grabs.job_mut(job).ok_or("no such stream")?;
        if !job.view.stream {
            return Err("that grab is not a stream".into());
        }
        if !matches!(job.phase, Phase::Recording | Phase::Arming) {
            return Err("that stream is not recording".into());
        }
        job.stop = Some(StopReason::Freeze);
        Ok(())
    }

    /// Publish what a stream has recorded so far as a live snapshot
    /// revision (for the EDIT preview).
    pub fn snapshot_web_stream(&mut self, cx: &mut Cx, job: u64) -> Result<(), String> {
        let grabs = &mut self.web_grabs;
        let job = grabs.jobs.iter_mut().find(|j| j.view.job == job).ok_or("no such stream")?;
        if !job.view.stream || job.phase != Phase::Recording {
            return Err("that stream is not recording".into());
        }
        let pieces = pieces_of(job);
        if pieces.is_empty() {
            return Err("nothing is recorded yet".into());
        }
        let work = finish_work(job, pieces, true);
        grabs.send(cx, work);
        Ok(())
    }

    /// Streams on `doc`'s timeline whose clips still show a live snapshot:
    /// `(clip node, job)`. An export refuses while any remain.
    pub fn streams_to_grab(&self, doc: &makepad_story_cut::CutDoc) -> Vec<(String, u64)> {
        let live: Vec<(String, u64)> = self.web_grabs.jobs.iter().filter(|job| job.view.stream && job.view.live)
            .filter_map(|job| job.stream_asset.map(|id| (id.to_string(), job.view.job))).collect();
        let asset_of = |node: &makepad_story_cut::CutNode| match &node.kind {
            makepad_story_cut::CutNodeKind::Clip { src: MediaRef::Asset(asset), .. } => Some(asset.id.clone()),
            _ => None,
        };
        let clips: Vec<(String, String)> = doc.nodes.iter().filter_map(|node| asset_of(node).map(|asset| (node.id.clone(), asset))).collect();
        grab::streams_to_grab(clips.iter().map(|(node, asset)| (node.as_str(), asset.as_str())), |asset| live.iter().any(|(id, _)| id == asset)).into_iter()
            .filter_map(|node| {
                let asset = &clips.iter().find(|(n, _)| *n == node)?.1;
                live.iter().find(|(id, _)| id == asset).map(|(_, job)| (node, *job))
            })
            .collect()
    }

    /// The CUT page's Web lane: its requests in, the jobs out.
    fn sync_web_lane(&mut self) {
        for request in self.video_cut.take_web_requests() {
            let result = match request {
                WebRequest::Grab { url, range, land_at } => GrabRange::parse(&range).and_then(|range| self.start_web_grab(&url, range)).map(|job| {
                    if let Some(at) = land_at {
                        self.land_web_grab(job, at);
                    }
                }),
                WebRequest::Stop(job) => match self.web_grabs.job(job).map(|job| job.view.stream) {
                    Some(true) => self.freeze_web_stream(job),
                    _ => self.cancel_web_grab(job),
                },
            };
            if let Err(error) = result {
                self.video_cut.web_note(format!("Not started: {error}"));
            }
        }
        let jobs: Vec<WebJobRow> = self.web_grabs.jobs.iter().rev().map(|job| {
            let view = &job.view;
            WebJobRow {
                job: view.job,
                title: view.display_title(),
                detail: view.detail(),
                progress: view.progress(),
                recording: matches!(view.state, GrabState::Recording),
                stream: view.stream,
                ended: view.state.ended(),
                failed: match &view.state { GrabState::Failed(why) => Some(why.clone()), _ => None },
                asset: view.asset.map(|asset| (asset.asset_id.to_string(), asset.revision.to_string())),
                seconds: (view.recorded_s > 0.0).then_some(view.recorded_s),
            }
        }).collect();
        let live = self.web_grabs.jobs.iter().filter(|job| job.view.stream && job.view.live).filter_map(|job| job.stream_asset.map(|id| (id.to_string(), job.view.job))).collect();
        self.video_cut.set_web_jobs(self.web_grabs.serial, jobs, live);
        for (asset, at, title) in std::mem::take(&mut self.web_grabs.landings) {
            let seconds = self.web_grabs.jobs.iter().find(|job| job.view.asset == Some(asset)).map(|job| job.view.recorded_s);
            self.video_cut.land_web_clip((asset.asset_id.to_string(), asset.revision.to_string()), seconds, at, &title);
        }
        for asset in std::mem::take(&mut self.web_grabs.frozen) {
            self.video_cut.repoint_stream(&asset.asset_id.to_string(), &asset.revision.to_string());
        }
    }

    /// One round of every grab job. Called from the browser pump.
    pub(super) fn pump_web_grabs(&mut self, cx: &mut Cx) {
        self.sync_web_lane();
        if self.web_grabs.jobs.is_empty() {
            return;
        }
        let now = Cx::time_now();
        let device = self.runtime.browser_device();
        let session = self.runtime.browser_session();
        let tabs = match (&device, &session) {
            (Some(device), Some(session)) => device.tabs(session),
            _ => Vec::new(),
        };
        let mut changed = false;
        let mut works = Vec::new();
        let mut closes: Vec<TabHandle> = Vec::new();
        for index in 0..self.web_grabs.jobs.len() {
            let before = (self.web_grabs.jobs[index].view.state.clone(), self.web_grabs.jobs[index].view.recorded_s, self.web_grabs.jobs[index].view.title.clone());
            let job = &mut self.web_grabs.jobs[index];
            // Script answers.
            if let Some(device) = &device {
                let mut answered = Vec::new();
                for (at, (ticket, _, asked)) in job.asks.iter().enumerate() {
                    match device.take_script_answer(*ticket) {
                        Some(answer) => answered.push((at, Some(answer))),
                        None if now - asked > SCRIPT_DEADLINE => {
                            device.forget_script(*ticket);
                            answered.push((at, None));
                        }
                        None => {}
                    }
                }
                for (at, answer) in answered.into_iter().rev() {
                    let (_, ask, _) = job.asks.remove(at);
                    if matches!(ask, Ask::FileFind | Ask::FileStatus | Ask::FileChunk { .. }) {
                        if let Some(file) = job.file.as_mut() {
                            file.pending = false;
                            file_answer(file, ask, answer, &mut job.note);
                        }
                        continue;
                    }
                    let Some(Ok(answer)) = answer else { continue };
                    match ask {
                        Ask::Status => {
                            if let Ok(status) = PageStatus::parse(&answer) {
                                // Only the grabbed video names the grab (not an ad or
                                // the video autoplay moved on to).
                                let ours = !status.ad && job.source.youtube.as_deref().is_none_or(|id| status.video_id.is_empty() || status.video_id == id);
                                if ours && !status.title.is_empty() {
                                    job.view.title = status.title.trim_end_matches(" - YouTube").to_string();
                                }
                                if ours && !status.author.is_empty() {
                                    job.view.author = status.author.clone();
                                }
                                job.status = Some(status);
                            }
                        }
                        Ask::TranscriptRead => read_transcript(&answer, &mut job.transcript),
                        Ask::Drive | Ask::TranscriptStart | Ask::FileFind | Ask::FileStatus | Ask::FileChunk { .. } => {}
                    }
                }
            }
            // The tab, once the graph runs it.
            job.handle = tabs.iter().find(|tab| tab.handle.node == job.tab).map(|tab| tab.handle.clone());
            let loaded = tabs.iter().find(|tab| tab.handle.node == job.tab).is_some_and(|tab| !tab.loading && tab.error.is_none());
            let tab_error = tabs.iter().find(|tab| tab.handle.node == job.tab).and_then(|tab| tab.error.clone());
            let recording = match (&device, &session) {
                (Some(device), Some(session)) => device.recording(session, &job.recorder),
                _ => None,
            };
            let ask = |job: &mut Job, script: &str, kind: Ask| {
                let (Some(device), Some(handle)) = (&device, &job.handle) else { return };
                if job.asks.len() >= 6 {
                    return;
                }
                if let Ok(ticket) = device.evaluate(handle, script) {
                    job.asks.push((ticket, kind, now));
                }
            };
            match job.phase {
                Phase::Adding => {
                    if job.added_at == 0.0 {
                        let wire = |port: &str| NewWire { from_node: job.tab.clone(), from_port: port.into(), to_node: job.recorder.clone(), to_port: port.into() };
                        let request = EditRequest::AddNodes {
                            nodes: vec![
                                NewNode {
                                    id: job.tab.clone(),
                                    type_name: "BrowserTab".into(),
                                    at: (40.0, -400.0 - 280.0 * (job.view.job % 8) as f64),
                                    params: vec![
                                        ("url".into(), Literal::Str(job.source.url_at(job.view.range.start_s))),
                                        ("width".into(), Literal::Num(1280.0)),
                                        ("height".into(), Literal::Num(720.0)),
                                    ],
                                },
                                NewNode { id: job.recorder.clone(), type_name: "AVRecorder".into(), at: (400.0, -400.0 - 280.0 * (job.view.job % 8) as f64), params: Vec::new() },
                            ],
                            wires: vec![wire("audio"), wire("video")],
                        };
                        match self.runtime.browser_edit(request) {
                            Ok(()) => job.added_at = now,
                            Err(error) => job.view.state = GrabState::Failed(format!("the grab's tab could not be added: {error}")),
                        }
                    } else if job.handle.is_some() {
                        job.phase = Phase::Arming;
                        job.arm_since = now;
                    } else if now - job.added_at > 5.0 && !self.runtime.edits_pending(Root::Browser) {
                        let error = self.runtime.edit_error(Root::Browser).unwrap_or("the browser graph did not take it").to_string();
                        job.view.state = GrabState::Failed(format!("the grab's tab could not be added: {error}"));
                    }
                    if job.view.state.ended() {
                        job.phase = Phase::Ended;
                    }
                }
                Phase::Arming if job.file.is_some() => {
                    // Fetched parts are written into the grab's folder, which the
                    // user's own files never are (a scratch or Stage home dir).
                    let dir = job.view.dir.clone();
                    for part in job.file.as_mut().unwrap().parts.iter_mut().filter(|part| part.2.as_os_str().is_empty()) {
                        let _ = std::fs::create_dir_all(&dir);
                        part.2 = dir.join(format!("source-{}.mp4", part.0));
                    }
                    if job.stop == Some(StopReason::Cancel) {
                        job.file = None;
                        job.phase = Phase::Stopping;
                    } else if !job.file.as_ref().unwrap().pending && now >= job.file.as_ref().unwrap().next_poll {
                        let file = job.file.as_mut().unwrap();
                        let (script, kind) = match file.stage {
                            FileStage::Find => (grab::FILE_FIND_SCRIPT.to_string(), Ask::FileFind),
                            FileStage::Fetch if !file.fetch_sent => {
                                file.fetch_sent = true;
                                (grab::file_fetch_script(&file.candidates[file.tried]), Ask::FileStatus)
                            }
                            FileStage::Fetch => {
                                file.next_poll = now + POLL;
                                (grab::FILE_STATUS_SCRIPT.to_string(), Ask::FileStatus)
                            }
                            FileStage::Pull => match file.parts.iter().position(|part| part.3 < part.1) {
                                Some(part) => {
                                    let offset = file.parts[part].3;
                                    (grab::file_chunk_script(part, offset, grab::FILE_CHUNK_BYTES), Ask::FileChunk { part, offset })
                                }
                                None => (String::new(), Ask::Drive),
                            },
                        };
                        let fetching = matches!(file.stage, FileStage::Fetch);
                        let got = file.got;
                        if !script.is_empty() {
                            file.pending = true;
                            let before = job.asks.len();
                            ask(job, &script, kind);
                            if job.asks.len() == before {
                                job.file.as_mut().unwrap().pending = false;
                            }
                        }
                        let file = job.file.as_ref().unwrap();
                        let pulled: u64 = file.parts.iter().map(|part| part.3).sum();
                        let total: u64 = file.parts.iter().map(|part| part.1).sum();
                        job.view.state = GrabState::Waiting(match file.stage {
                            FileStage::Find => "finding the page's media file".into(),
                            _ if fetching => format!("the page fetches its media file ({:.1} MB)", got as f64 / 1e6),
                            _ => format!("taking the media file out of the page ({:.1} / {:.1} MB)", pulled as f64 / 1e6, total as f64 / 1e6),
                        });
                        if file.stage == FileStage::Pull && pulled == total && total > 0 {
                            // All out: the page may drop it; the tab closes; the
                            // worker makes the grab.
                            ask(job, grab::FILE_FREE_SCRIPT, Ask::Drive);
                            if let Some(handle) = job.handle.clone().filter(|_| !job.close_sent) {
                                closes.push(handle);
                                job.close_sent = true;
                            }
                            let file = job.file.take().unwrap();
                            let video = file.parts.iter().find(|part| part.0 == "video").map(|part| part.2.clone());
                            let audio = file.parts.iter().find(|part| part.0 == "audio").map(|part| part.2.clone());
                            match video {
                                Some(video) => {
                                    job.file_out = Some(job.view.dir.join("grab.mp4"));
                                    let provenance = Provenance {
                                        url: job.source.url.clone(), title: job.view.title.clone(), author: job.view.author.clone(), youtube: job.source.youtube.clone(),
                                        range: job.view.range, captured_unix_ms: job.view.captured_unix_ms, live: false,
                                    };
                                    works.push(Work::File {
                                        job: job.view.job, video, audio, from_s: job.view.range.start_s, to_s: job.view.range.end_s, dir: job.view.dir.clone(),
                                        provenance, progress: job.finish_progress.clone(), cancel: job.cancel.clone(),
                                    });
                                    job.phase = Phase::Finishing;
                                    job.view.state = GrabState::Finishing;
                                }
                                None => {
                                    job.view.state = GrabState::Failed("the page's media file has no picture part".into());
                                    job.phase = Phase::Ended;
                                }
                            }
                        }
                    }
                    let failed = job.file.as_ref().is_some_and(|file| match file.stage {
                        FileStage::Fetch => file.tried >= file.candidates.len(),
                        FileStage::Find | FileStage::Pull => !file.errors.is_empty(),
                    });
                    if failed {
                        let file = job.file.take().unwrap();
                        job.view.state = GrabState::Failed(format!("the page's media file could not be taken: {}", file.errors.join("; ")));
                        if let Some(handle) = job.handle.clone().filter(|_| !job.close_sent) {
                            closes.push(handle);
                            job.close_sent = true;
                        }
                        job.phase = Phase::Ended;
                    }
                }
                Phase::Arming => {
                    if let Some(error) = tab_error {
                        job.stop = Some(StopReason::Cancel);
                        job.note = error;
                    }
                    if job.stop.is_some() {
                        job.phase = Phase::Stopping;
                    } else if loaded && now >= job.next_poll {
                        job.next_poll = now + POLL;
                        let seek = job.pieces.is_empty();
                        ask(job, &grab::drive_script(job.view.range.start_s, seek), Ask::Drive);
                        ask(job, grab::STATUS_SCRIPT, Ask::Status);
                        if job.source.is_youtube() && job.transcript.state.is_empty() {
                            ask(job, grab::TRANSCRIPT_START_SCRIPT, Ask::TranscriptStart);
                            job.transcript.state = "loading".into();
                            job.transcript_until = now + 45.0;
                        }
                        let status = job.status.clone().unwrap_or_default();
                        let why = if status.protected {
                            None
                        } else if status.consent {
                            Some("answering the cookie page")
                        } else if status.ad {
                            Some("an ad is playing")
                        } else if !status.has_video {
                            Some("the page has no video yet")
                        } else if status.blocked || status.paused {
                            Some("starting playback")
                        } else if status.ready < 3 {
                            Some("buffering")
                        } else {
                            None
                        };
                        if status.protected {
                            job.note = "the video is DRM-protected; Stage does not record protected video".into();
                            job.stop = Some(StopReason::Cancel);
                        } else if status.has_video && !status.h264 && status.ready == 0 && job.clicks >= 3 && now - job.added_at > 15.0 {
                            // The page's video never loads and this Chromium has no
                            // H.264 decoder: the page serves only H.264 (X does).
                            // Take the media file behind the page instead.
                            job.file = Some(FileGrab { stage: FileStage::Find, candidates: Vec::new(), tried: 0, fetch_sent: false, pending: false, next_poll: 0.0, got: 0, parts: Vec::new(), errors: Vec::new() });
                            job.view.state = GrabState::Waiting("the page's video is H.264, which cannot play here: fetching its media file".into());
                        } else if let (Some((x, y)), true) = (status.skip_at.filter(|_| status.ad), now - job.skipped_at > 2.0) {
                            // A skippable ad: YouTube takes only a real click.
                            if let Some(handle) = job.handle.clone() {
                                for up in [false, true] {
                                    let _ = self.runtime.browser_command(&handle, BrowserCommand::MouseClick { x, y, modifiers: 0, button: MouseButton::Left, up, clicks: 1 });
                                }
                                self.web_grabs.jobs[index].skipped_at = now;
                            }
                        } else if (status.blocked || status.paused) && now - job.clicked_at > 4.0 && job.clicks < 8 {
                            // A refused autoplay (the video's or an ad's) needs a
                            // real gesture: a click on the player's play button.
                            if let (Some(handle), Some((x, y))) = (job.handle.clone(), status.play_at) {
                                for up in [false, true] {
                                    let _ = self.runtime.browser_command(&handle, BrowserCommand::MouseClick { x, y, modifiers: 0, button: MouseButton::Left, up, clicks: 1 });
                                }
                                let job = &mut self.web_grabs.jobs[index];
                                job.clicks += 1;
                                job.clicked_at = now;
                            }
                        }
                        let job = &mut self.web_grabs.jobs[index];
                        let ready = status.playing() && (!job.source.is_youtube() || status.video_id.is_empty() || job.source.youtube.as_deref() == Some(status.video_id.as_str()));
                        // Recording goes on as soon as the video plays: its
                        // preparation plays on, and the page is put back to the
                        // target once the recording runs.
                        let at_start = true;
                        if job.view.target_s.is_none() && !job.view.stream {
                            if let Some(duration) = status.duration_s.filter(|_| !status.live && !status.ad) {
                                job.view.range = job.view.range.within(Some(duration));
                                job.view.target_s = job.view.range.length();
                            }
                        }
                        if ready && at_start && job.stop.is_none() {
                            if let Some(handle) = job.handle.clone() {
                                job.newest_before = device.as_ref().map_or(0, |device| device.recordings().iter().map(|r| r.recording_id).max().unwrap_or(0));
                                match self.runtime.browser_record(&handle, &self.web_grabs.jobs[index].recorder.clone(), true) {
                                    Ok(receipt) => {
                                        let job = &mut self.web_grabs.jobs[index];
                                        job.receipt = receipt;
                                        job.record_on = true;
                                        let target = job.pieces.iter().rev().find_map(PieceRef::reached).unwrap_or(job.view.range.start_s).max(job.view.range.start_s);
                                        job.pieces.push(PieceRef { recording: 0, source_s: target, snapshot: None, ended: false, seek_tick: None, start: None, last: None });
                                        job.phase = Phase::Recording;
                                        job.view.state = GrabState::Recording;
                                    }
                                    Err(error) => self.web_grabs.jobs[index].note = error,
                                }
                            }
                        } else {
                            let job = &mut self.web_grabs.jobs[index];
                            job.view.state = GrabState::Waiting(why.unwrap_or(if ready { "seeking to the in point" } else { "loading" }).to_string());
                            if now - job.arm_since > ARM_TIMEOUT {
                                job.note = format!("the video did not start ({})", why.unwrap_or("no reason given"));
                                job.stop = Some(StopReason::Cancel);
                            }
                        }
                    } else if !loaded {
                        job.view.state = if job.pieces.is_empty() { GrabState::Opening } else { GrabState::Waiting("the page reloads".into()) };
                        if now - job.arm_since > ARM_TIMEOUT {
                            job.note = "the page did not load".into();
                            job.stop = Some(StopReason::Cancel);
                        }
                    }
                }
                Phase::Recording => {
                    // Follow the recording this `record` started.
                    let piece = job.pieces.last_mut().unwrap();
                    if let Some(view) = recording.as_ref().filter(|view| view.recording_id > job.newest_before) {
                        piece.recording = view.recording_id;
                        if view.snapshot.is_some() {
                            piece.snapshot = view.snapshot.clone();
                        }
                        // Once pictures arrive, put the page back to the target
                        // (the drive script seeks only when it is not there).
                        if piece.seek_tick.is_none() {
                            if let Some((_, newest)) = view.media_anchor {
                                piece.seek_tick = Some(newest.0);
                                job.next_poll = now;
                            }
                        }
                        piece.observe(view.media_anchor);
                        let ended = matches!(view.state, RecorderState::Finished | RecorderState::Failed(_));
                        if ended {
                            piece.ended = true;
                            if let RecorderState::Failed(why) = &view.state {
                                job.note = why.clone();
                            }
                        }
                    }
                    let recorded = recorded_seconds(job);
                    job.view.recorded_s = recorded;
                    job.view.pieces = job.pieces.len();
                    if now >= job.next_poll {
                        job.next_poll = now + POLL;
                        // Until the piece has its start, keep the page at its
                        // target (seeking at most every 3 s); then only play.
                        let piece = job.pieces.last().unwrap();
                        let seeking = piece.seek_tick.is_some() && piece.start.is_none();
                        ask(job, &grab::drive_script(piece.source_s, seeking), Ask::Drive);
                        ask(job, grab::STATUS_SCRIPT, Ask::Status);
                    }
                    // Read the transcript (and the captions the player shows)
                    // every few seconds while the page plays.
                    if job.source.is_youtube() && now >= job.transcript_poll {
                        job.transcript_poll = now + 3.0;
                        if (job.transcript.state == "loading" || job.transcript.state == "panel") && now >= job.transcript_until {
                            job.transcript.state = "none".into();
                            job.transcript.why = "no answer from the page".into();
                        }
                        ask(job, grab::TRANSCRIPT_READ_SCRIPT, Ask::TranscriptRead);
                    }
                    // A start the owner holds back or refuses says why.
                    if job.pieces.last().is_some_and(|piece| piece.recording == 0) {
                        let status = match (&device, &session) {
                            (Some(device), Some(session)) => device.recorder_status(session, &job.recorder),
                            _ => None,
                        };
                        match status {
                            Some(makepad_stage_browser_media::RecorderStatus::Blocked(why)) => {
                                job.note = why;
                                job.stop = Some(StopReason::Cancel);
                            }
                            Some(makepad_stage_browser_media::RecorderStatus::Capacity(why)) => job.view.state = GrabState::Waiting(why),
                            _ => {}
                        }
                    }
                    let status = job.status.clone().unwrap_or_default();
                    let piece = job.pieces.last().unwrap();
                    let covered = piece.reached().unwrap_or(piece.source_s);
                    let end = job.view.range.end_s;
                    if job.stop.is_none() {
                        // The range is covered, the video ended (or sits at its
                        // end), or the page moved on to another video (autoplay).
                        let at_end = status.duration_s.is_some_and(|d| !status.live && status.time_s >= d - 0.25);
                        let moved_on = job.source.youtube.as_deref().is_some_and(|id| !status.video_id.is_empty() && !status.ad && status.video_id != id);
                        if end.is_some_and(|end| covered >= end) || ((status.ended || at_end || moved_on) && piece.snapshot.is_some()) {
                            job.stop = Some(StopReason::Complete);
                        }
                    }
                    if job.note.contains("protected") {
                        job.stop = Some(StopReason::Cancel);
                    }
                    if job.stop.is_some() {
                        job.phase = Phase::Stopping;
                        ask(job, grab::PAUSE_SCRIPT, Ask::Drive);
                    } else if job.pieces.last().unwrap().ended {
                        // The owner ended the recording (an ad, another source,
                        // a stall): wait for the video again, record the rest.
                        if job.pieces.len() >= MAX_PIECES {
                            job.stop = Some(StopReason::Complete);
                            job.phase = Phase::Stopping;
                        } else {
                            job.phase = Phase::Stopping;
                            job.view.state = GrabState::Waiting(format!("interrupted ({}); resuming", if job.note.is_empty() { "the video changed" } else { job.note.as_str() }));
                        }
                    }
                }
                Phase::Stopping => {
                    if job.record_on {
                        if let Some(handle) = job.handle.clone() {
                            let recorder = job.recorder.clone();
                            match self.runtime.browser_record(&handle, &recorder, false) {
                                Ok(_) => self.web_grabs.jobs[index].record_on = false,
                                Err(error) => {
                                    let job = &mut self.web_grabs.jobs[index];
                                    job.record_on = false;
                                    job.note = error;
                                }
                            }
                        } else {
                            job.record_on = false;
                        }
                    }
                    let job = &mut self.web_grabs.jobs[index];
                    // The last piece ends (or never started).
                    let settled = match job.pieces.last_mut() {
                        None => true,
                        Some(piece) if piece.recording == 0 => true,
                        Some(piece) => match &device {
                            Some(device) => match device.recording_by_id(piece.recording) {
                                Some(view) => {
                                    if view.snapshot.is_some() {
                                        piece.snapshot = view.snapshot.clone();
                                    }
                                    piece.observe(view.media_anchor);
                                    let ended = matches!(view.state, RecorderState::Finished | RecorderState::Failed(_));
                                    piece.ended |= ended;
                                    ended
                                }
                                None => true,
                            },
                            None => true,
                        },
                    };
                    if settled {
                        // A piece that never reached its start holds nothing
                        // of the range.
                        job.pieces.retain(|piece| piece.snapshot.is_some() && piece.start.is_some());
                        job.view.recorded_s = recorded_seconds(job);
                        match job.stop {
                            None => {
                                // An interruption: arm again for the rest.
                                job.phase = Phase::Arming;
                                job.arm_since = now;
                                job.clicks = 0;
                            }
                            Some(reason) => {
                                if let Some(handle) = job.handle.clone().filter(|_| !job.close_sent) {
                                    closes.push(handle);
                                    job.close_sent = true;
                                }
                                if reason == StopReason::Cancel || job.pieces.is_empty() {
                                    if !job.view.state.ended() {
                                        job.view.state = if !job.note.is_empty() && reason == StopReason::Cancel && !job.cancel.load(Ordering::Relaxed) {
                                            GrabState::Failed(job.note.clone())
                                        } else if reason == StopReason::Cancel {
                                            GrabState::Cancelled
                                        } else {
                                            GrabState::Failed(if job.note.is_empty() { "nothing was recorded".into() } else { job.note.clone() })
                                        };
                                    }
                                    job.phase = Phase::Ended;
                                } else {
                                    let pieces = pieces_of(job);
                                    job.view.live = false;
                                    works.push(finish_work(job, pieces, false));
                                    job.phase = Phase::Finishing;
                                    job.view.state = GrabState::Finishing;
                                }
                            }
                        }
                    }
                }
                Phase::Finishing | Phase::Ended => {}
            }
            let job = &self.web_grabs.jobs[index];
            if before != (job.view.state.clone(), job.view.recorded_s, job.view.title.clone()) {
                changed = true;
            }
        }
        for work in works {
            self.web_grabs.send(cx, work);
        }
        // Closing goes through the tabs' own ordered close.
        if let (Some(device), false) = (&device, closes.is_empty()) {
            let library = &self.web_recordings;
            let settles = |view: &makepad_stage_browser_media::RecordingView| library.reflects(view);
            for handle in closes {
                if let Err(error) = self.browser_tabs.close(&handle, &self.runtime, device, &settles) {
                    log!("web grab: closing its tab: {error}");
                }
            }
        }
        // Worker replies.
        self.web_grabs.flush();
        loop {
            let Some(done) = self.web_grabs.worker.as_ref().and_then(|(_, done)| done.try_recv().ok()) else { break };
            changed = true;
            match done {
                Done::Finished { job, snapshot, result } => {
                    let grabs = &mut self.web_grabs;
                    let Some(job) = grabs.jobs.iter_mut().find(|j| j.view.job == job) else { continue };
                    match result {
                        Ok((asset, seconds)) => {
                            job.view.asset = Some(asset);
                            if job.view.stream {
                                job.stream_asset = Some(asset.asset_id);
                            }
                            if !snapshot {
                                job.view.state = GrabState::Done;
                                job.view.recorded_s = seconds;
                                job.view.live = false;
                                job.phase = Phase::Ended;
                                if let Some(at) = job.land_at.take() {
                                    grabs.landings.push((asset, at, job.view.display_title()));
                                }
                                if job.view.stream {
                                    grabs.frozen.push(asset);
                                }
                            }
                            log!("web grab: {} → {} ({:.1} s{})", job.view.url, asset.asset_id, seconds, if snapshot { ", live snapshot" } else { "" });
                        }
                        Err(error) if snapshot => job.note = format!("snapshot: {error}"),
                        Err(error) => {
                            job.view.state = GrabState::Failed(error);
                            job.phase = Phase::Ended;
                        }
                    }
                }
                Done::Frames { request, result } => {
                    self.web_grabs.frames.insert(request, result);
                }
            }
        }
        if changed {
            self.web_grabs.serial += 1;
        }
    }
}

/// One answer to a file-grab script.
fn file_answer(file: &mut FileGrab, ask: Ask, answer: Option<Result<String, String>>, note: &mut String) {
    let answer = match answer {
        Some(Ok(answer)) => answer,
        Some(Err(error)) => {
            // A chunk is asked again; anything else is a failure of this step.
            if !matches!(ask, Ask::FileChunk { .. }) {
                file.errors.push(error.clone());
                *note = error;
            }
            return;
        }
        None => return,
    };
    match ask {
        Ask::FileFind => {
            let Ok(value) = json::parse(answer.as_bytes()) else {
                file.errors.push("the page's answer was unreadable".into());
                return;
            };
            file.candidates = value.get("candidates").and_then(Json::as_arr).map(|list| list.iter().filter_map(|c| c.get("u").and_then(Json::as_str)).map(str::to_string).collect()).unwrap_or_default();
            log!("web grab: media files in the page: {:?}", file.candidates.iter().take(8).collect::<Vec<_>>());
            if file.candidates.is_empty() {
                file.errors.push("no media file was found in the page".into());
            } else {
                file.stage = FileStage::Fetch;
            }
        }
        Ask::FileStatus => {
            let Ok(value) = json::parse(answer.as_bytes()) else { return };
            if value.as_str().is_some() {
                // The fetch script's own answer (`started`/`busy`).
                return;
            }
            file.got = value.get("got").and_then(Json::as_u64).unwrap_or(0);
            match value.get("state").and_then(Json::as_str).unwrap_or("") {
                "done" => {
                    let parts = value.get("parts").and_then(Json::as_arr).map(|list| list.to_vec()).unwrap_or_default();
                    file.parts = parts.iter().filter_map(|part| {
                        let kind = part.get("kind").and_then(Json::as_str)?.to_string();
                        let size = part.get("size").and_then(Json::as_u64)?;
                        Some((kind, size))
                    }).filter(|(_, size)| *size > 0).map(|(kind, size)| (kind.clone(), size, PathBuf::new(), 0)).collect();
                    file.stage = FileStage::Pull;
                }
                "error" => {
                    file.errors.push(format!("{}: {}", file.candidates[file.tried], value.get("error").and_then(Json::as_str).unwrap_or("failed")));
                    file.tried += 1;
                    file.fetch_sent = false;
                }
                _ => {}
            }
        }
        Ask::FileChunk { part, offset } => {
            let text = answer.trim().trim_matches('"');
            let Some(entry) = file.parts.get_mut(part) else { return };
            if entry.3 != offset {
                return;
            }
            match grab::base64_decode(text) {
                Ok(bytes) if !bytes.is_empty() => {
                    use std::io::Write;
                    let opened = if offset == 0 {
                        std::fs::File::create(&entry.2)
                    } else {
                        std::fs::OpenOptions::new().append(true).open(&entry.2)
                    };
                    match opened.and_then(|mut out| out.write_all(&bytes)) {
                        Ok(()) => entry.3 += bytes.len() as u64,
                        Err(error) => {
                            file.errors.push(format!("{}: {error}", entry.2.display()));
                            *note = format!("writing the media file: {error}");
                        }
                    }
                }
                Ok(_) => file.errors.push("the page handed out an empty chunk".into()),
                Err(error) => file.errors.push(error),
            }
        }
        _ => {}
    }
}

/// Seconds of the source a job's pieces hold (overlaps counted once).
fn recorded_seconds(job: &Job) -> f64 {
    let pieces = pieces_of(job);
    flatten::pieces_seconds(&pieces)
}

/// The pieces a job's recordings make, fitted to its range by the media
/// time of their pictures: each starts at the in point or where the one
/// before ended (an overlap is cut), and the last stops at the out point.
fn pieces_of(job: &Job) -> Vec<Piece> {
    let (start, end) = (job.view.range.start_s, job.view.range.end_s);
    let mut covered = start;
    let mut out = Vec::new();
    for piece in &job.pieces {
        let (Some(snapshot), Some(first), Some(last)) = (piece.snapshot.clone(), piece.start, piece.last) else { continue };
        let base = snapshot.time_base;
        let rate = base.den as f64 / base.num.max(1) as f64;
        let Some((from, to)) = grab::piece_span(rate, snapshot.retained_start, snapshot.committed_end, first, last, covered, end) else { continue };
        let source = covered.max(first.1 as f64 / 1e6);
        covered = source + (to - from);
        out.push(Piece { snapshot, from_s: from, to_s: to, source_s: source });
    }
    out
}

fn finish_work(job: &mut Job, pieces: Vec<Piece>, snapshot: bool) -> Work {
    let provenance = Provenance {
        url: job.source.url_at(job.view.range.start_s),
        title: job.view.title.clone(),
        author: job.view.author.clone(),
        youtube: job.source.youtube.clone(),
        range: GrabRange { start_s: pieces.first().map_or(job.view.range.start_s, |p| p.source_s), end_s: pieces.last().map(|p| p.source_s + (p.to_s - p.from_s)) },
        captured_unix_ms: job.view.captured_unix_ms,
        live: job.view.stream && snapshot,
    };
    let transcript = (!job.transcript.lines.is_empty() || !job.transcript.captions.is_empty() || !job.transcript.description.is_empty()).then(|| transcript_text(&job.transcript, &job.view.title, &job.view.url));
    Work::Finish {
        job: job.view.job, pieces, dir: job.view.dir.clone(), provenance, transcript,
        asset_id: job.stream_asset, snapshot, progress: job.finish_progress.clone(), cancel: job.cancel.clone(),
    }
}

/// What a web tool answers: at once, or later under a request id.
pub enum WebCall {
    Done(Json),
    Pending(u64),
}

fn arg_time(args: &Json, key: &str) -> Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Str(text)) => grab::parse_time(text).map(Some).ok_or_else(|| format!("`{key}` is not a time: {text}")),
        Some(value) => number(value).map(Some).ok_or_else(|| format!("`{key}` is not a time")),
    }
}

fn arg_num(args: &Json, key: &str) -> Option<f64> {
    args.get(key).and_then(number)
}

fn num(value: f64) -> Json {
    Json::F64((value * 1000.0).round() / 1000.0)
}

fn view_json(view: &GrabView, transcript: Option<&Transcript>, note: &str) -> Json {
    let mut fields = vec![
        ("job", Json::Int(view.job as i64)),
        ("state", json::s(view.state.id())),
        ("url", json::s(view.url.clone())),
        ("title", json::s(view.title.clone())),
        ("author", json::s(view.author.clone())),
        ("stream", Json::Bool(view.stream)),
        ("in", num(view.range.start_s)),
        ("recorded_s", num(view.recorded_s.max(0.0))),
        ("pieces", Json::Int(view.pieces as i64)),
        ("dir", json::s(view.dir.to_string_lossy().to_string())),
    ];
    if let Some(out) = view.range.end_s {
        fields.push(("out", num(out)));
    }
    if let Some(target) = view.target_s {
        fields.push(("target_s", num(target)));
    }
    if let Some(progress) = view.progress() {
        fields.push(("progress", num(progress)));
    }
    match &view.state {
        GrabState::Waiting(why) | GrabState::Failed(why) => fields.push(("note", json::s(why.clone()))),
        _ if !note.is_empty() => fields.push(("note", json::s(note.to_string()))),
        _ => {}
    }
    if let Some(asset) = &view.asset {
        fields.push(("asset", json::obj(vec![("asset_id", json::s(asset.asset_id.to_string())), ("revision", json::s(asset.revision.to_string()))])));
        fields.push(("live", Json::Bool(view.live)));
    }
    if let Some(transcript) = transcript {
        let why = if transcript.why.is_empty() { String::new() } else { format!(": {}", transcript.why) };
        fields.push(("transcript", json::s(if transcript.state.is_empty() { "not read".to_string() } else { format!("{} ({} lines, {} caption lines){why}", transcript.state, transcript.lines.len(), transcript.captions.len()) })));
    }
    json::obj(fields)
}

fn transcript_json(transcript: &Transcript, from_source: f64, to_source: Option<f64>) -> Json {
    let (all, kind) = transcript.lines();
    let lines: Vec<Json> = all.iter()
        .filter(|(at, _)| *at + 0.5 >= from_source && to_source.is_none_or(|end| *at <= end))
        .map(|(at, text)| json::obj(vec![("t", num(*at)), ("text", json::s(text.clone()))]))
        .collect();
    json::obj(vec![
        ("kind", json::s(kind)),
        ("state", json::s(transcript.state.clone())),
        ("source", json::s(transcript.source.clone())),
        ("lang", json::s(transcript.lang.clone())),
        ("why", json::s(transcript.why.clone())),
        ("lines", Json::Arr(lines)),
    ])
}

impl StoryApp {
    /// Handle one of [`TOOLS`].
    pub fn web_tool_call(&mut self, cx: &mut Cx, name: &str, args: &Json) -> Result<WebCall, String> {
        match name {
            "web_grab_start" => {
                let url = args.get("url").and_then(Json::as_str).ok_or("`url` is required")?;
                let range = GrabRange::new(arg_time(args, "in")?.unwrap_or(0.0), arg_time(args, "out")?)?;
                let stream = args.get("stream").and_then(Json::as_bool).unwrap_or(false);
                let job = self.start_web_job(url, range, stream)?;
                let view = self.web_grab_job(job).ok_or("the grab vanished")?;
                Ok(WebCall::Done(view_json(&view, None, "")))
            }
            "web_grab_status" => match args.get("job").and_then(Json::as_u64) {
                Some(job) => {
                    let job = self.web_grabs.job(job).ok_or("no such grab (web_grab_status without `job` lists them)")?;
                    let mut value = view_json(&job.view, Some(&job.transcript), &job.note);
                    // What the page's video is doing, as last polled.
                    if let (Json::Obj(fields), Some(status)) = (&mut value, &job.status) {
                        fields.push(("page_video".into(), json::obj(vec![
                            ("has_video", Json::Bool(status.has_video)), ("time_s", num(status.time_s)),
                            ("duration_s", status.duration_s.map_or(Json::Null, num)), ("paused", Json::Bool(status.paused)),
                            ("ready_state", Json::Int(status.ready as i64)), ("ad", Json::Bool(status.ad)),
                            ("autoplay_refused", Json::Bool(status.blocked)), ("protected", Json::Bool(status.protected)),
                            ("clicks", Json::Int(job.clicks as i64)),
                            ("h264", Json::Bool(status.h264)), ("error", json::s(status.error.clone())),
                            ("play_at", status.play_at.map_or(Json::Null, |(x, y)| Json::Arr(vec![Json::Int(x as i64), Json::Int(y as i64)]))),
                        ])));
                    }
                    Ok(WebCall::Done(value))
                }
                None => Ok(WebCall::Done(json::obj(vec![("grabs", Json::Arr(self.web_grabs.jobs.iter().rev().map(|job| view_json(&job.view, Some(&job.transcript), &job.note)).collect()))]))),
            },
            "web_grab_cancel" => {
                let job = args.get("job").and_then(Json::as_u64).ok_or("`job` is required")?;
                if args.get("freeze").and_then(Json::as_bool).unwrap_or(false) {
                    self.freeze_web_stream(job)?;
                } else {
                    self.cancel_web_grab(job)?;
                }
                let job = self.web_grabs.job(job).ok_or("no such grab")?;
                Ok(WebCall::Done(view_json(&job.view, None, &job.note)))
            }
            "web_stream_snapshot" => {
                let job = args.get("job").and_then(Json::as_u64).ok_or("`job` is required")?;
                self.snapshot_web_stream(cx, job)?;
                let job = self.web_grabs.job(job).ok_or("no such stream")?;
                Ok(WebCall::Done(view_json(&job.view, None, "publishing a live snapshot")))
            }
            "web_grab_frames" | "web_frames" => {
                let every_s = arg_num(args, "every_s").unwrap_or(2.0).max(0.25);
                let scenes = args.get("scenes").and_then(Json::as_bool).unwrap_or(true);
                let max_width = arg_num(args, "width").map_or(FRAME_WIDTH, |w| (w as u32).clamp(64, MAX_FRAME_WIDTH));
                let from_s = arg_num(args, "from_s").unwrap_or(0.0).max(0.0);
                let to_s = arg_num(args, "to_s");
                let sheet = true;
                self.web_grabs.next_request += 1;
                let request = self.web_grabs.next_request;
                let (source, dir, offset) = if name == "web_grab_frames" {
                    let id = args.get("job").and_then(Json::as_u64).ok_or("`job` is required")?;
                    let job = self.web_grabs.job(id).ok_or("no such grab")?;
                    if let Some(out) = &job.file_out {
                        (FrameSource::File(out.clone()), job.view.dir.join(format!("frames-{request}")), job.view.range.start_s)
                    } else {
                        if job.file.is_some() {
                            return Err(format!("the page's media file is still being fetched ({})", job.view.state.label()));
                        }
                        let pieces = pieces_of(job);
                        if pieces.is_empty() {
                            return Err(format!("nothing is recorded yet ({})", job.view.state.label()));
                        }
                        let offset = pieces[0].source_s;
                        (FrameSource::Pieces(pieces), job.view.dir.join(format!("frames-{request}")), offset)
                    }
                } else {
                    let asset = args.get("asset").ok_or("`asset` is required")?;
                    let id = asset.get("asset_id").and_then(Json::as_str).ok_or("`asset.asset_id` is required")?;
                    let rev = asset.get("revision").and_then(Json::as_str).ok_or("`asset.revision` is required")?;
                    let reference = AssetRevisionRef { asset_id: id.parse().map_err(|_| "not an asset id")?, revision: rev.parse().map_err(|_| "not a revision")? };
                    (FrameSource::Asset(reference), grabs_dir().join("frames").join(format!("{id}-{request}")), 0.0)
                };
                let cancel = Arc::new(AtomicBool::new(false));
                self.web_grabs.send(cx, Work::Frames { request, source, every_s, scenes, max_width, dir, from_s, to_s, source_offset: offset, sheet, cancel });
                Ok(WebCall::Pending(request))
            }
            _ => Err(format!("`{name}` is not a web tool")),
        }
    }

    /// What a grab's tab shows now, as PNG (half size), while it is open.
    pub fn web_grab_page_png(&self, job: u64) -> Option<Vec<u8>> {
        let handle = self.web_grabs.job(job)?.handle.clone()?;
        let frame = self.runtime.browser_device()?.frame(&handle)?;
        // One read of the frame's GPU texture, for this one picture.
        let pixels = frame.image.read_bgra()?;
        let (w, h) = (frame.width as usize / 2, frame.height as usize / 2);
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let p = pixels[(y * 2) * frame.width as usize + x * 2];
                rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
        }
        makepad_ai_hub::testpattern::encode_png_rgb8(&rgb, w, h).ok()
    }

    /// The answer to a pending web tool call, once the worker has it:
    /// its JSON and, when asked, the contact sheet PNG.
    pub fn web_tool_reply(&mut self, name: &str, request: u64, args: &Json) -> Option<Result<(Json, Option<Vec<u8>>), String>> {
        let result = self.web_grabs.frames.remove(&request)?;
        Some(result.map(|out| {
            // File-copying clients need the folder and count. Avoid putting
            // the full frame list and transcript into a bounded tool reply.
            if args.get("summary").and_then(Json::as_bool).unwrap_or(false) {
                let mut fields = vec![("seconds", num(out.seconds)), ("frame_count", Json::Int(out.frames.len() as i64))];
                if let Some(sheet) = &out.sheet {
                    fields.push(("sheet", json::s(sheet.to_string_lossy().to_string())));
                }
                return (json::obj(fields), None);
            }
            let frames: Vec<Json> = out.frames.iter().map(|(t, source, path, scene)| json::obj(vec![
                ("t", num(*t)), ("source_s", num(*source)), ("path", json::s(path.to_string_lossy().to_string())), ("scene", Json::Bool(*scene)),
            ])).collect();
            let cuts: Vec<Json> = out.frames.iter().filter(|f| f.3).map(|f| num(f.1)).collect();
            let mut fields = vec![
                ("seconds", num(out.seconds)),
                ("frames", Json::Arr(frames)),
                ("scene_changes", Json::Arr(cuts)),
            ];
            if let Some(sheet) = &out.sheet {
                fields.push(("sheet", json::s(sheet.to_string_lossy().to_string())));
            }
            // A grab of this session (by job, or by its clip's asset id)
            // brings its transcript and description.
            let asset_id = args.get("asset").and_then(|asset| asset.get("asset_id")).and_then(Json::as_str);
            let job = match name {
                "web_grab_frames" => args.get("job").and_then(Json::as_u64).and_then(|id| self.web_grabs.job(id)),
                _ => self.web_grabs.jobs.iter().find(|job| asset_id.is_some_and(|id| job.view.asset.is_some_and(|asset| asset.asset_id.to_string() == id))),
            };
            if let Some(job) = job {
                let offset = out.frames.first().map_or(0.0, |f| f.1 - f.0);
                let from = offset + arg_num(args, "from_s").unwrap_or(0.0);
                let to = arg_num(args, "to_s").map(|to| offset + to);
                fields.push(("title", json::s(job.view.title.clone())));
                fields.push(("author", json::s(job.view.author.clone())));
                fields.push(("recording", Json::Bool(!job.view.state.ended())));
                fields.push(("transcript", transcript_json(&job.transcript, from, to)));
                fields.push(("description", json::s(job.transcript.description.clone())));
                fields.push(("keywords", Json::Arr(job.transcript.keywords.iter().map(|k| json::s(k.clone())).collect())));
            }
            let png = args.get("sheet").and_then(Json::as_bool).unwrap_or(false).then_some(out.sheet_png).flatten();
            (json::obj(fields), png)
        }))
    }
}
