//! What a `FileVideo` plays, and how the application hands it over.
//!
//! The application resolves and downloads the file (that is its own worker
//! and its own catalogue). What reaches this owner is a [`VideoSource`]: a
//! pinned local path with a [`VideoLease`] taken from the one
//! [`VideoBudget`] the renderer owns, the single source of truth for what
//! file video costs. Render units keep their
//! own ledger (a video unit is charged one unit and no render target).
//!
//! The budget and its leases are the asset stream's
//! (`makepad_stage_asset_stream::budget`): the edit renderer draws against the
//! same one.
//!
//! A source is submitted as an [`OwnerCommand`] carrying a [`VideoCommand`],
//! on the node's `source` endpoint, with a sequence the application chooses.
//! The owner keeps one [`SourceHost`] per `(node, continuity)` that answers
//! [`ResourceState`] exactly as the audio deck does: `accepted` is the last
//! sequence that succeeded, load or eject; `active` the loaded one.

use makepad_flow::live::ResourceState;
use makepad_stage_asset_stream::{AuthoritySnapshot, ConsumerLoad, MediaIdentity, ReadTag, ReaderVideoSource, TimelineSnapshot, UploadFrame, UploadInfo, VideoBudget, VideoLease};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A pinned local file with its lease. Shared by the decoder, by every
/// frame in flight or on its way back, and by the unit that shows it; the
/// lease goes with the last reference.
///
/// A source opens once. The first load the owner admits claims it; a later
/// load carrying the same source, on any node, is acknowledged as failed,
/// and so is one after the first failed: one lease pays for one decoder,
/// and the application reserves a fresh source to try again.
pub struct VideoSource {
    pub path: PathBuf,
    pub title: String,
    /// The container the bytes are in, as a file extension (`mp4`): the
    /// platform demuxer takes it from the path it opens, and a cache
    /// object's path carries none. `None` means the path's own.
    pub container: Option<&'static str>,
    /// A picture made of frames in memory (a sprite's), played like a
    /// file of them; `path` is then empty.
    pub frames: Option<Arc<FrameClip>>,
    lease: VideoLease,
    claimed: AtomicBool,
}

/// Frames held in memory and played as a clip at `fps`: each an NV12
/// picture of `width` x `height` (even both), as a decoder would hand them.
#[derive(Debug)]
pub struct FrameClip {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub nv12: Vec<Arc<[u8]>>,
}

impl VideoSource {
    /// A source opened under the path's own name. An extensionless path
    /// is taken for MP4, the one container the library hands over today;
    /// [`Self::typed`] says it outright.
    pub fn new(path: PathBuf, title: impl Into<String>, lease: VideoLease) -> Arc<Self> {
        Arc::new(Self { path, title: title.into(), container: None, frames: None, lease, claimed: AtomicBool::new(false) })
    }

    /// A source of frames in memory (a sprite played as a clip).
    pub fn frames(clip: Arc<FrameClip>, title: impl Into<String>, lease: VideoLease) -> Arc<Self> {
        Arc::new(Self { path: PathBuf::new(), title: title.into(), container: None, frames: Some(clip), lease, claimed: AtomicBool::new(false) })
    }

    /// A source whose container the application knows from its manifest.
    pub fn typed(path: PathBuf, title: impl Into<String>, container: &'static str, lease: VideoLease) -> Arc<Self> {
        Arc::new(Self { path, title: title.into(), container: Some(container), frames: None, lease, claimed: AtomicBool::new(false) })
    }

    pub fn leased_from(&self, budget: &Arc<VideoBudget>) -> bool {
        self.lease.from(budget)
    }

    /// Whether a load of this source was admitted already.
    pub fn claimed(&self) -> bool {
        self.claimed.load(Ordering::Acquire)
    }

    /// Take the one open this source pays for. `false` when it was taken.
    pub(crate) fn claim(&self) -> bool {
        self.claimed.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    pub(crate) fn lease(&self) -> &VideoLease {
        &self.lease
    }
}

impl std::fmt::Debug for VideoSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoSource").field("path", &self.path).field("title", &self.title).finish()
    }
}

/// The payload of an owner command on a `FileVideo`'s `source` endpoint.
/// Sequences are the application's and strictly increase per node identity;
/// one command is outstanding per node at a time (a second answers `Busy`,
/// with its payload, until the first is acknowledged).
///
/// `Attach` brings a reader source up beside what shows; it is
/// acknowledged only when its first frame's conversion has painted (see
/// [`VideoFrameCommand`]). A node holds at most two source lifecycles at
/// once, counting one still retiring: past that, `Busy`.
#[derive(Debug)]
pub enum VideoCommand {
    Load { sequence: u64, source: Arc<VideoSource> },
    Eject { sequence: u64 },
    Attach { sequence: u64, source: Arc<ReaderVideoSource> },
}

/// Frames and their control for a reader source, on the same `source`
/// endpoint. None of them is a source acknowledgement or advances the
/// source sequence; a refusal hands the command back whole.
pub enum VideoFrameCommand {
    /// The one frame the node wants now of the attached source `attach`:
    /// admitted at once (nothing is allocated), replacing the previous
    /// want; an identical want is a no-op. A new want means earlier frames
    /// no longer satisfy anything, and a candidate adopts only a frame of
    /// the want current when its conversion painted.
    Want { attach: u64, tag: ReadTag, request: u64, at: u64 },
    /// The reader's answer to exactly the current want.
    Frame { attach: u64, frame: UploadFrame },
    /// Give up the pending reader candidate `attach`: what shows stays; its
    /// attach is acknowledged with an error.
    Cancel { attach: u64 },
    /// The current want of `attach` failed on the reader: a candidate's
    /// attach is acknowledged with the error, an active source reports it
    /// as a playback failure. `reason` is cut to [`MAX_FAILURE_BYTES`].
    Failed { attach: u64, tag: ReadTag, request: u64, reason: String },
}

pub const MAX_FAILURE_BYTES: usize = 256;

/// A frame a reader surface holds: which attach, want and picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShownFrame {
    pub attach: u64,
    pub tag: ReadTag,
    pub request: u64,
    /// The picture's own time (actual timeline tick and container time).
    pub info: UploadInfo,
}

/// The immutable identity of a reader source a node HOLDS (as its active
/// source or its candidate): the attach sequence that admitted it and the
/// exact media and consumer load of its prepared source. Read-only
/// observation, not an acknowledgement of the source or of any paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReaderVideoSourceIdentity {
    pub attach: u64,
    pub media: MediaIdentity,
    pub load: ConsumerLoad,
}

/// What a `FileVideo` does with reader sources, for its owner.
///
/// Each reader source (the active one and a candidate beside it) has its
/// own want, request fence and one-frame inbox; neither ever invalidates
/// the other's. The owner tracks what it admitted per load from its own
/// commands' results; this is an observation, not an acknowledgement.
///
/// **Ownership at shutdown.** The renderer keeps its own `Arc` of every
/// reader source from its admitted `Attach` through active, candidate,
/// leaving and retiring (while its conversion target is still held
/// elsewhere); that ownership is what protects the GPU target and the
/// budget. An owner holding an extra `Arc<ReaderVideoSource>` (or a group
/// handle) releases it once it stops issuing commands for it and its
/// attach, cancel or handoff has settled; it need not wait for the budget
/// to reach zero (that would wait on itself), and `None` from
/// [`crate::FrameRenderer::reader_video`] is no proof that the GPU target
/// retired.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReaderVideoState {
    /// The acknowledged reader source that shows.
    pub active: Option<u64>,
    /// A reader source attached and not acknowledged yet.
    pub candidate: Option<u64>,
    /// The exact source the node holds as its active reader source, read
    /// from the held slot itself (not from any want or painted frame).
    /// Qualified by the query's exact session, generation and endpoint;
    /// held is not acknowledged: acceptance stays with the source endpoint's
    /// resource state, paint with `shown`.
    pub active_source: Option<ReaderVideoSourceIdentity>,
    /// The same for the held candidate, available as soon as its `Attach`
    /// was admitted, before any want or paint.
    pub candidate_source: Option<ReaderVideoSourceIdentity>,
    /// Source lifecycles of this node still retiring: reader sources let go
    /// (being taken apart, or waiting for their reader load, buffers and
    /// conversion target to go) and a legacy file closing after a reader
    /// source replaced it. They count toward the node's two lifecycles.
    pub retiring: usize,
    /// A convenience summary: the candidate's current want
    /// `(attach, tag, request, at)` if it has one, else the active's. Not
    /// an acknowledgement, and not the identity of the active's request
    /// while a candidate is being brought up.
    pub wanted: Option<(u64, ReadTag, u64, u64)>,
    /// The frame the ACTIVE reader source's output shows, changed only when
    /// its conversion painted (its own picture time in `info`).
    pub shown: Option<ShownFrame>,
}

/// A sample of the application's acknowledged musical clock. Beat position
/// belongs to that clock, never to a video timer; a changed epoch rebases the
/// phase correction without jumping the picture. Stale samples hold beat mode.
#[derive(Clone, Copy, Debug)]
pub struct VideoBeatClock {
    pub beats: f64,
    pub bpm: f64,
    pub playing: bool,
    pub epoch: u64,
    pub observed_at: std::time::Instant,
}

/// Atomic transport intents for one acknowledged file. The source sequence
/// prevents a delayed range, cue or clock from affecting a replacement clip.
#[derive(Clone, Copy, Debug)]
pub enum VideoTransportCommand {
    Mode { sequence: u64, looping: bool, reverse: bool, bounce: bool },
    Range { sequence: u64, start: f64, end: f64 },
    Seek { sequence: u64, seconds: f64 },
    Clock { sequence: u64, clock: VideoBeatClock },
    /// Beats per loop leg; 0 is free-running speed.
    Beats { sequence: u64, beats: f32 },
}

impl VideoTransportCommand {
    pub(crate) fn sequence(self) -> u64 {
        match self {
            Self::Mode { sequence, .. } | Self::Range { sequence, .. }
                | Self::Seek { sequence, .. } | Self::Clock { sequence, .. }
                | Self::Beats { sequence, .. } => sequence,
        }
    }
}

/// One coherent worker-owned path observation. GPU frame PTS may lag this
/// position when decoding cannot keep up; it must not become a second clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaybackSnapshot {
    pub position: f64,
    pub q: f64,
    pub leg_forward: bool,
    pub rate: f64,
    pub range: [f64; 2],
    pub done: bool,
    pub clock_stale: bool,
}

/// The accepted DJ deck load a reader source follows while linked: exact
/// media (never inferred from a name), deck, its consumer load and the
/// leader's epoch. Every `Follow` must name the same leader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReaderLeader {
    pub media: MediaIdentity,
    pub deck: u32,
    pub load: ConsumerLoad,
    pub epoch: u64,
}

/// Who moves an active reader source's picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderAuthority {
    /// The owner clock, from the node's own controls.
    Standalone,
    /// The accepted DJ leader; the owner clock does not integrate.
    Linked(ReaderLeader),
}

/// One operation on the transport of a node's ACTIVE reader source.
#[derive(Clone, Debug)]
pub enum ReaderTransportOp {
    /// The consumer's newest accepted publication of this source's timeline:
    /// an identical one is a retry, otherwise a valid successor.
    Extent { snapshot: Arc<TimelineSnapshot> },
    /// Back to the owner clock from exactly the frame painted now.
    Standalone { anchor: ShownFrame },
    Link { leader: ReaderLeader },
    /// The linked leader's accepted authority observation, validated against
    /// its own accepted `frontier`; `discontinuity` for the leader's seek,
    /// cue or reversal (a new transport epoch is one too).
    Follow { leader: ReaderLeader, authority: AuthoritySnapshot, frontier: Arc<TimelineSnapshot>, discontinuity: bool },
    Seek { seconds: f64 },
    Mode { looping: bool, reverse: bool, bounce: bool },
    Range { start: f64, end: f64 },
    Beats { beats: f32 },
    Clock { clock: VideoBeatClock },
}

/// A reader transport command on a `FileVideo`'s `transport` endpoint. It
/// applies only when `source` is exactly the node's active reader source.
#[derive(Clone, Debug)]
pub struct ReaderTransportCommand {
    pub source: ReaderVideoSourceIdentity,
    pub op: ReaderTransportOp,
}

/// The accepted playback controls of a reader source's clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderControls {
    pub play: bool,
    pub speed: f32,
    pub loop_in: f32,
    pub loop_out: f32,
    pub loop_enabled: bool,
    pub reverse: bool,
    pub bounce: bool,
    pub loop_beats: f32,
}

impl From<ControlSnapshot> for ReaderControls {
    fn from(c: ControlSnapshot) -> Self {
        Self { play: c.play, speed: c.speed, loop_in: c.loop_in, loop_out: c.loop_out, loop_enabled: c.loop_enabled, reverse: c.reverse, bounce: c.bounce, loop_beats: c.loop_beats }
    }
}

/// The owner transport of a node's active reader source, read back.
/// `target` is the DESIRED read tick, never what shows: that is
/// `ReaderVideoState::shown`. A discontinuity is complete only when `shown`
/// carries exactly `seek_serial` and the consumer's own request.
#[derive(Clone, Debug, PartialEq)]
pub struct ReaderTransportState {
    pub source: ReaderVideoSourceIdentity,
    pub authority: ReaderAuthority,
    pub controls: ReaderControls,
    /// The `ReadTag::seek_serial` every want of this source must carry.
    pub seek_serial: u64,
    pub target: Option<u64>,
    /// Seconds, of the owner clock; `None` while linked or before a tick.
    pub playback: Option<PlaybackSnapshot>,
    /// No readable target: held at a growing end, an empty timeline, not
    /// ticked yet, or linked with no readable accepted position.
    pub waiting: bool,
    /// The accepted timeline publication.
    pub timeline: Arc<TimelineSnapshot>,
    /// The accepted authority observation while linked.
    pub follow: Option<AuthoritySnapshot>,
    /// The frontier that observation was accepted with.
    pub follow_frontier: Option<Arc<TimelineSnapshot>>,
    /// Platform seconds of the tick that last advanced the clock.
    pub clock_at: Option<f64>,
    /// No more discontinuities can be numbered: the clock stopped.
    pub exhausted: bool,
}

impl VideoCommand {
    pub fn sequence(&self) -> u64 {
        match self {
            Self::Load { sequence, .. } | Self::Eject { sequence } | Self::Attach { sequence, .. } => *sequence,
        }
    }
}

/// What the owner knows of one node identity, by the sequences its
/// commands carried. At most one is pending; an acknowledgement advances
/// `active`/`error` only when it is newer than what they name.
#[derive(Default)]
pub(crate) struct SourceHost {
    /// `(sequence, loads a file)` sent and not yet acknowledged.
    pub pending: Option<(u64, bool)>,
    /// The highest sequence ever sent on this identity.
    pub highest_sent: u64,
    pub active: Option<u64>,
    /// The newest sequence that was accepted (a load or an eject).
    pub accepted: u64,
    /// The newest failure, kept only while no later sequence succeeded.
    pub error: Option<(u64, String)>,
}

impl SourceHost {
    pub fn acknowledge(&mut self, sequence: u64, outcome: Result<(), String>) {
        let Some((pending, loads)) = self.pending else { return };
        if pending != sequence {
            return;
        }
        self.pending = None;
        match outcome {
            Ok(()) if sequence > self.accepted => {
                self.accepted = sequence;
                self.active = loads.then_some(sequence);
                if self.error.as_ref().is_some_and(|(failed, _)| *failed < sequence) {
                    self.error = None;
                }
            }
            Ok(()) => {}
            Err(reason) if sequence > self.accepted && self.error.as_ref().is_none_or(|(failed, _)| sequence > *failed) => {
                self.error = Some((sequence, reason))
            }
            Err(_) => {}
        }
    }

    /// The file that plays failed mid-way: its last picture holds, `active`
    /// and `accepted` stand, and the failure is reported on that sequence.
    /// Never over a newer failure, and gone with the next success.
    pub fn playback_failed(&mut self, sequence: u64, reason: String) {
        if self.active == Some(sequence) && self.error.as_ref().is_none_or(|(failed, _)| *failed <= sequence) {
            self.error = Some((sequence, reason));
        }
    }

    /// The source is gone without an acknowledgement: the worker stopped.
    pub fn lost(&mut self, reason: &str) {
        // A first-frame ACK and worker loss can occur in one UI tick.
        // Report the lost active sequence too, so the host never waits on
        // an accepted load whose source disappeared before it observed it.
        if let Some(sequence) = self.pending.take().map(|(sequence, _)| sequence).or(self.active) {
            if self.error.as_ref().is_none_or(|(failed, _)| *failed <= sequence) {
                self.error = Some((sequence, reason.to_string()));
            }
        }
        self.active = None;
    }

    pub fn state(&self) -> ResourceState {
        ResourceState {
            active: self.active,
            pending: self.pending.map(|(sequence, _)| sequence),
            error: self.error.clone(),
            accepted: (self.accepted != 0).then_some(self.accepted),
        }
    }
}

/// The playback controls of one source, as the worker's clock uses them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ControlSnapshot {
    pub play: bool,
    pub speed: f32,
    pub loop_in: f32,
    pub loop_out: f32,
    pub loop_enabled: bool,
    pub reverse: bool,
    pub bounce: bool,
    pub loop_beats: f32,
}

impl Default for ControlSnapshot {
    fn default() -> Self {
        Self { play: false, speed: 1.0, loop_in: 0.0, loop_out: 0.0, loop_enabled: false, reverse: false, bounce: false, loop_beats: 0.0 }
    }
}

/// A source identity on the worker: the unit's continuity.
pub(crate) type SourceId = u64;

/// Drawing thread to worker. Every variant but `Open` and an eject's
/// `Close` is retried from a bounded outbox until the lane takes it; those
/// two are refused `Busy` to the application instead, so the worker never
/// accumulates opens. A retiring unit's `Close` keeps the unit's charge
/// until the worker answers `Closed`. The worker ends when the drawing
/// thread drops the lane.
pub(crate) enum WorkerCommand {
    /// Bring `source` up beside whatever plays on `id`; the first frame is
    /// sent as a candidate and the old file keeps playing until `Adopt`.
    Open { id: SourceId, sequence: u64, source: Arc<VideoSource> },
    /// The drawing thread shows the candidate now: the old file goes.
    Adopt { id: SourceId, sequence: u64 },
    /// Close what plays and any candidate. `sequence` names an eject to
    /// acknowledge; `None` is a unit going away.
    Close { id: SourceId, sequence: Option<u64> },
    Controls { id: SourceId, snapshot: ControlSnapshot },
    BeatClock { id: SourceId, sequence: u64, clock: VideoBeatClock },
    /// `controls`: the accepted tuple at the time of the cue, applied first.
    Seek { id: SourceId, sequence: u64, seconds: f64, controls: Option<ControlSnapshot> },
    /// The cue trigger fired `count` times so far; jump to `at` seconds.
    /// Several fires while the lane was full become one jump to the latest
    /// point, in order with everything sent before.
    Cue { id: SourceId, count: u32, at: f32 },
    /// A BGRA buffer the texture gave back, with the identity of the file
    /// it was decoded for: it rejoins that file's ring and no other. A
    /// buffer of a file the worker no longer plays is dropped there, and
    /// its share of the file's lease with it.
    Recycle { id: SourceId, sequence: u64, source: Arc<VideoSource>, buffer: Vec<u32> },
}

impl WorkerCommand {
    pub fn source_id(&self) -> SourceId {
        match self {
            Self::Open { id, .. }
            | Self::Adopt { id, .. }
            | Self::Close { id, .. }
            | Self::Controls { id, .. }
            | Self::BeatClock { id, .. }
            | Self::Seek { id, .. }
            | Self::Cue { id, .. }
            | Self::Recycle { id, .. } => *id,
        }
    }
}

/// Worker to drawing thread.
pub(crate) enum WorkerResult {
    /// The file is open; nothing shows yet.
    Opened { id: SourceId, sequence: u64, duration_100ns: i64 },
    Position { id: SourceId, sequence: u64, snapshot: PlaybackSnapshot },
    /// A converted frame. `candidate` is the first frame of a file being
    /// brought up: showing it is the handoff, answered with `Adopt`.
    Frame { id: SourceId, sequence: u64, pts_100ns: i64, width: u32, height: u32, buffer: Vec<u32>, source: Arc<VideoSource>, candidate: bool },
    Failed { id: SourceId, sequence: u64, reason: String },
    Closed { id: SourceId, sequence: Option<u64> },
}
