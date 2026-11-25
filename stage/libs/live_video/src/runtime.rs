//! The frame owner as the live host sees it, and the ledger both halves of
//! the owner keep.
//!
//! **The ledger.** Every render unit that exists or is promised is charged
//! against [`FrameLimits`] for as long as something holds it: a reservation
//! made at `stage` for each unit a candidate does not share with what runs,
//! then the installed unit, then the same unit while it waits to be dropped.
//! A geometry build in flight keeps its charge even when the candidate it was
//! for is gone, until its result comes back and is dropped. A unit two
//! generations share is charged once. Nothing is released before the thing
//! it paid for is actually gone.
//!
//! **Activation.** [`FrameRuntime::stage`] checks that the slice is the one
//! this session and generation asked for, admits it against the ledger and
//! reserves; `commit` hands it to the renderer as the *pending* generation;
//! the renderer installs it over the following ticks and only then is it
//! `active`. If it cannot be installed it is `rejected`, and the running
//! generation never stopped drawing.
//!
//! **Geometry.** `max_geometry_bytes` is a quota on *charged* geometry: what
//! is installed, leaving or retiring, plus a reservation for every unit
//! being brought up (its known build size once any build of that document
//! has returned, a provisional amount before). It is not a bound on the
//! process's memory: a build in progress and the results in the bounded
//! result lane exist before their real size is known, covered only by their
//! reservations and by the effect engines' own clamps; a result larger than
//! `max_unit_geometry_bytes` is refused and that document never built again.
//! The platform may keep its own copy of an uploaded geometry; that is not
//! counted either.
//!
//! **Convergence.** The live host prepares a rejected revision again by
//! itself, so every rejection must end. A failure that belongs to the
//! document (it does not parse, is not admitted, its build panics or is too
//! large) poisons that *document*, and any plan holding it is refused at
//! `stage`. A failure of capacity records the build's size, so the next
//! `stage` reserves it and answers `Busy` while room is coming and `Refused`
//! when it is not; nothing is poisoned, and a later apply is judged against
//! the budget as it is then. A failure of the machinery (the worker) marks
//! that one revision: its automatic retry is refused once, and only a new
//! apply tries again.
//!
//! **Stop.** A stopped session is removed at once: `stopped` means the
//! session's identity is gone. Its units are then in the charged retirement
//! path ([`Shared::leaving`], then the bounded [`Shared::retiring`] queue the
//! renderer drops a few from per tick), and its builds in flight are charged
//! orphans. Stopping therefore needs no capacity of its own.

use crate::nodes::OWNER;
use crate::plan::{compile, ControlSpec, FramePlan, Stat, UnitKind};
use crate::renderer::FrameRenderer;
use crate::nv12_pass::{Surface, WantKey};
use crate::reader_transport::ReaderClock;
use crate::source::{ControlSnapshot, PlaybackSnapshot, ReaderTransportCommand, ReaderTransportOp, ReaderVideoSourceIdentity, SourceHost, SourceId, VideoCommand, VideoFrameCommand, VideoSource, VideoTransportCommand, WorkerCommand, WorkerResult, MAX_FAILURE_BYTES};
use makepad_stage_asset_stream::{ReaderVideoSource, VideoBudget, MAX_VIDEO_SOURCES};
use makepad_stage_asset_stream::{ReadTag, UploadFrame, UploadReturn, UploadStub, VIDEO_UPLOAD_PERMITS};
use makepad_flow::document::ident::Generation;
use makepad_flow::live::{
    BaseInfo, Endpoint, EndpointValue, LiveOwner, NotReady, OwnerCommand, OwnerRuntime, PlanError, PrepareRequest, PreparedSlice,
    ProbeValue, ResourceState, SessionKey, StageRefusal, WriteRefusal,
};
use makepad_widgets::{TaskHandle, Texture, Vec4f};
use makepad_stage_vj_fx::effects::doc::EffectDoc;
use makepad_stage_vj_fx::effects::engines::Engine;
use makepad_stage_vj_fx::effects::gradient_wipe::WipeImage;
use makepad_stage_vj_fx::effects::karaoke_tempo::Splice;
use makepad_stage_vj_fx::effects::text_feed::{TextFeed, TextOverride};
use makepad_stage_vj_fx::effects::view::VjFxView;
use makepad_stage_vj_fx::effects::view_gizmo::ViewOverride;
use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::sync::Arc;

/// Aggregate limits, across every session and everything charged.
#[derive(Clone, Copy, Debug)]
pub struct FrameLimits {
    pub max_units: usize,
    /// Bytes of offscreen render target: colour, depth and every stage
    /// target of every unit, in physical pixels.
    pub max_target_bytes: u64,
    /// Bytes of charged effect geometry: resident units plus reservations.
    /// A quota, not a bound on process memory (see the module docs).
    pub max_geometry_bytes: u64,
    /// The largest geometry one unit may build. A larger result is dropped
    /// and its document is not built again.
    pub max_unit_geometry_bytes: u64,
    /// Geometry builds queued for the worker, and results waiting for the
    /// drawing thread.
    pub prepare_lane: usize,
    /// Documents parsed plus built units installed per tick: the drawing
    /// thread's work quota for bringing a generation up.
    pub installs_per_tick: usize,
    /// Units the retirement queue holds. More wait, still charged.
    pub max_retiring: usize,
    /// Units dropped per tick: the work quota, not the capacity.
    pub retires_per_tick: usize,
    /// File videos open at once, across every session.
    pub max_video_sources: usize,
    /// Frame memory of every open file video: for a legacy file the fixed
    /// ring of BGRA frames and the decoder's frame in flight
    /// (`makepad_stage_asset_stream::source_bytes`); for a reader source its decoded frames,
    /// upload buffers, NV12 texture and BGRA conversion target
    /// (`makepad_stage_asset_stream::reader_source_bytes`). Video units reserve no render
    /// target in the plan (`target_bytes` 0) because this budget pays for
    /// their targets, once. What the platform codec holds is not counted.
    pub max_video_frame_bytes: usize,
    /// Video frames swapped into textures per tick: the drawing thread's
    /// upload quota. Frames beyond it are dropped, their buffers returned.
    pub video_uploads_per_tick: usize,
}

impl Default for FrameLimits {
    fn default() -> Self {
        Self {
            max_units: 48,
            max_target_bytes: 768 << 20,
            max_geometry_bytes: 512 << 20,
            max_unit_geometry_bytes: 64 << 20,
            prepare_lane: 4,
            installs_per_tick: 2,
            max_retiring: 16,
            retires_per_tick: 2,
            max_video_sources: MAX_VIDEO_SOURCES,
            max_video_frame_bytes: MAX_VIDEO_SOURCES * makepad_stage_asset_stream::worst_case_source_bytes(),
            video_uploads_per_tick: 4,
        }
    }
}

/// What one unit costs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Charge {
    pub units: usize,
    pub target_bytes: u64,
    pub geometry_bytes: u64,
}

/// An installed unit with what it is charged.
pub(crate) struct Unit {
    pub view: UnitView,
    pub charge: Charge,
    /// Last effect submission, or the input stamp for a pass-through effect.
    pub rendered_frame: Option<u64>,
    /// A selected transition stays on its premix until its own passes have
    /// painted cleanly. This is independent of whether it is being drawn.
    pub transition_first_paint: Option<u64>,
    pub transition_ready: bool,
    /// Its cached input bindings are released once on entering bypass.
    pub transition_bypassed: bool,
}

impl Unit {
    pub fn frame_stamp(&self) -> Option<u64> {
        match &self.view {
            UnitView::Effect(_) | UnitView::Datamosh(_) => self.rendered_frame,
            UnitView::Video(video) => video.texture.as_ref().map(|_| video.upload_stamp),
        }
    }
}

pub(crate) enum UnitView {
    Effect(Box<VjFxView>),
    Video(VideoUnit),
    /// The crossfader's datamosh engine.
    Datamosh(Box<crate::mosh::MoshUnit>),
}

impl UnitView {
    pub fn output_texture(&self) -> Option<Texture> {
        match self {
            Self::Effect(view) => view.output_texture(),
            // An acknowledged reader source shows its painted target; else
            // the legacy file's texture.
            Self::Video(video) => video.reader.output().or_else(|| video.texture.clone()),
            Self::Datamosh(mosh) => mosh.output_texture(),
        }
    }

    pub fn video(&self) -> Option<&VideoUnit> {
        match self {
            Self::Video(video) => Some(video),
            Self::Effect(_) | Self::Datamosh(_) => None,
        }
    }

    pub fn video_mut(&mut self) -> Option<&mut VideoUnit> {
        match self {
            Self::Video(video) => Some(video),
            Self::Effect(_) | Self::Datamosh(_) => None,
        }
    }
}

/// A `FileVideo` unit: the texture the decode worker's frames fill and
/// what is known of the file it shows. Its identity on the worker is its
/// continuity, decided at `stage` and kept through every compatible
/// generation; a node removed and added again gets a new one.
pub(crate) struct VideoUnit {
    pub continuity: SourceId,
    pub texture: Option<Texture>,
    pub size: (u32, u32),
    /// The file the texture shows; the lease goes with it.
    pub source: Option<Arc<VideoSource>>,
    pub sequence: Option<u64>,
    /// Changes only when a decoded frame is installed in the texture.
    pub upload_stamp: u64,
    /// Time of the frame shown, in 100 ns: the displayed picture's time,
    /// not the worker's clock.
    pub last_pts_100ns: i64,
    pub duration_100ns: i64,
    /// The worker's newest observation of this exact sequence; `None`
    /// until one arrives (never a picture PTS or a UI intent).
    pub playback: Option<PlaybackSnapshot>,
    /// The first frame of a file being brought up, waiting for the upload
    /// quota: at most one. Showing it is the handoff.
    pub candidate: Option<HeldCandidate>,
    /// What the worker was last told; compared by value each tick.
    pub sent_controls: Option<ControlSnapshot>,
    /// Cue pulses so far, and how many the worker was told of.
    pub cue_count: u32,
    pub sent_cue: u32,
    /// `(sequence, duration)` of a file open on the worker whose first
    /// frame has not arrived yet.
    pub opened: Option<(u64, i64)>,
    /// Reader sources of this node.
    pub reader: ReaderState,
    /// The picture's dominant colours, for a palette's TEXTURE source.
    pub picture: crate::picture_colors::PictureColors,
}

/// One reader source on a node: its attach sequence, the source, its
/// surface once a frame arrived, and its OWN want, fence and inbox. The
/// active source and a candidate beside it never touch each other's.
pub(crate) struct ReaderSlot {
    pub attach: u64,
    pub source: Arc<ReaderVideoSource>,
    pub surface: Option<Surface>,
    /// `(seek serial, request, at)` of the newest want admitted for it:
    /// wants only move forward.
    pub last_want: Option<(u64, u64, u64)>,
    /// The frame it wants now: `(attach, tag, request, at)`.
    pub want: Option<WantKey>,
    /// At most one admitted frame of it, waiting for the drawing thread.
    pub inbox: Option<UploadFrame>,
}

impl ReaderSlot {
    pub fn new(attach: u64, source: Arc<ReaderVideoSource>) -> Self {
        Self { attach, source, surface: None, last_want: None, want: None, inbox: None }
    }

    /// A new want of this slot: its loaded frame, unless it answers the want
    /// exactly (all four fields), is not converted, and a recorded
    /// conversion of an older want is marked for withdrawal on the drawing
    /// thread's next tick. Nothing of another slot changes.
    fn retarget(&mut self, want: WantKey) {
        self.want = Some(want);
        if let Some(surface) = self.surface.as_mut() {
            surface.supersede(want);
        }
    }
}

/// A node's reader sources: the acknowledged one that shows and a
/// candidate being brought up beside it.
#[derive(Default)]
pub(crate) struct ReaderState {
    pub active: Option<ReaderSlot>,
    pub candidate: Option<ReaderSlot>,
    /// The owner clock of the active source, seeded when it was adopted.
    /// It belongs to exactly that source (see [`Self::clock`]).
    pub clock: Option<ReaderClock>,
}

impl ReaderState {
    pub fn output(&self) -> Option<Texture> {
        self.active.as_ref()?.surface.as_ref().map(|surface| surface.target().clone())
    }

    pub fn slot_mut(&mut self, attach: u64) -> Option<&mut ReaderSlot> {
        if self.candidate.as_ref().is_some_and(|slot| slot.attach == attach) {
            return self.candidate.as_mut();
        }
        self.active.as_mut().filter(|slot| slot.attach == attach)
    }

    /// The owner clock of exactly the active source.
    pub fn clock(&self) -> Option<&ReaderClock> {
        let attach = self.active.as_ref()?.attach;
        self.clock.as_ref().filter(|clock| clock.source().attach == attach)
    }

    pub fn clock_mut(&mut self) -> Option<&mut ReaderClock> {
        let attach = self.active.as_ref()?.attach;
        self.clock.as_mut().filter(|clock| clock.source().attach == attach)
    }

    /// A discontinuity of the active source's clock: its want is gone at
    /// once, so its inbox frame no longer answers anything (given back on
    /// the drawing thread) and a recorded, unpainted conversion of it is
    /// withdrawn. Work already submitted keeps its old tag and can never
    /// satisfy the new serial.
    pub fn fence_active(&mut self) {
        let Some(serial) = self.clock().map(|clock| clock.serial()) else { return };
        let Some(slot) = self.active.as_mut() else { return };
        slot.want = None;
        let tag = ReadTag { media: *slot.source.media(), load: slot.source.load(), seek_serial: serial };
        if let Some(surface) = slot.surface.as_mut() {
            surface.supersede((slot.attach, tag, u64::MAX, u64::MAX));
        }
    }

    /// A summary for the owner: the candidate's want, else the active's.
    pub fn wanted(&self) -> Option<WantKey> {
        self.candidate.as_ref().and_then(|slot| slot.want).or_else(|| self.active.as_ref().and_then(|slot| slot.want))
    }
}

/// A candidate frame the drawing thread holds until it may upload it.
pub(crate) struct HeldCandidate {
    pub sequence: u64,
    pub pts_100ns: i64,
    pub width: u32,
    pub height: u32,
    pub buffer: Vec<u32>,
    pub source: Arc<VideoSource>,
}

impl VideoUnit {
    pub fn new(continuity: SourceId) -> Self {
        Self {
            continuity,
            texture: None,
            size: (0, 0),
            source: None,
            sequence: None,
            upload_stamp: 0,
            last_pts_100ns: 0,
            duration_100ns: 0,
            playback: None,
            candidate: None,
            sent_controls: None,
            cue_count: 0,
            sent_cue: 0,
            opened: None,
            reader: ReaderState::default(),
            picture: Default::default(),
        }
    }
}

/// One unit of a generation that is being installed. Every variant but
/// `Reuse` holds the charge reserved for it at `stage`.
pub(crate) enum Slot {
    New { reserved: Charge },
    /// The running generation has this very unit; it moves over at the swap
    /// and is charged once.
    Reuse(usize),
    /// Parsed; its engine waits for room on the worker's lane.
    Parsed { doc: EffectDoc, engine: Engine, reserved: Charge },
    /// Its engine is on the worker, under this job id.
    Building { doc: EffectDoc, reserved: Charge, job: u64 },
    Ready(Unit),
}

pub(crate) struct Pending {
    pub plan: Arc<FramePlan>,
    /// The definition and revision the plan was prepared from.
    pub revision: (String, u64),
    pub slots: Vec<Slot>,
    /// `(unit, continuity)` of every video unit, decided at `stage`.
    pub videos: Vec<(usize, SourceId)>,
}

pub(crate) struct Active {
    pub plan: Arc<FramePlan>,
    /// One per plan unit. `None` only while a swap moves it.
    pub units: Vec<Option<Unit>>,
    pub videos: Vec<(usize, SourceId)>,
}

struct Staged {
    plan: Arc<FramePlan>,
    revision: (String, u64),
    /// Per unit: the index of the running unit it shares, or its reservation.
    slots: Vec<Result<usize, Charge>>,
    videos: Vec<(usize, SourceId)>,
}

#[derive(Default)]
pub(crate) struct Session {
    staged: Option<Staged>,
    pub pending: Option<Pending>,
    pub active: Option<Active>,
    pub rejected: Option<(Generation, String)>,
    /// A revision whose installation failed for a reason that is neither the
    /// document's nor capacity's (the worker): its automatic retry is
    /// refused at `stage`, once. A new apply tries again.
    pub terminal: Option<((String, u64), String)>,
    /// The renderer's frame count when a view last asked for a texture.
    pub last_demand: u64,
    /// Sinks that hold demand without being drawn.
    pub holds: u32,
    /// When a view last asked for a texture (platform seconds), and whether
    /// its effects' GPU storage was given back since (`renderer::RELEASE_AFTER`).
    pub last_demand_at: f64,
    pub released: bool,
    pub fps: f32,
    pub ms: f32,
    /// When the frames counted in `fps_frames` began (0 before the first).
    pub fps_since: f64,
    pub fps_frames: u32,
    pub error: Option<String>,
    /// What the source commands of each video identity did, by continuity.
    pub sources: BTreeMap<SourceId, SourceHost>,
}

impl Session {
    /// Whether any plan of the session (staged, pending, active) still has
    /// the video identity `continuity`.
    pub fn holds_video(&self, continuity: SourceId) -> bool {
        self.staged.iter().flat_map(|staged| staged.videos.iter())
            .chain(self.pending.iter().flat_map(|pending| pending.videos.iter()))
            .chain(self.active.iter().flat_map(|active| active.videos.iter()))
            .any(|(_, held)| *held == continuity)
    }

    /// The continuity of `node` in the plan of `generation`, if that
    /// generation has a `FileVideo` of that name.
    pub(crate) fn video_of(&self, generation: Generation, node: &str) -> Option<SourceId> {
        let (plan, videos) = if self.active.as_ref().is_some_and(|active| active.plan.generation == generation.0) {
            let active = self.active.as_ref().expect("checked");
            (&active.plan, &active.videos)
        } else if self.pending.as_ref().is_some_and(|pending| pending.plan.generation == generation.0) {
            let pending = self.pending.as_ref().expect("checked");
            (&pending.plan, &pending.videos)
        } else if self.staged.as_ref().is_some_and(|staged| staged.plan.generation == generation.0) {
            let staged = self.staged.as_ref().expect("checked");
            (&staged.plan, &staged.videos)
        } else {
            return None;
        };
        videos.iter().find(|(unit, _)| plan.units[*unit].node == node).map(|(_, continuity)| *continuity)
    }
}

/// The decode worker's lanes and handle, once it has been started.
pub(crate) struct VideoWorker {
    pub commands: SyncSender<WorkerCommand>,
    pub results: Receiver<WorkerResult>,
    pub handle: TaskHandle<()>,
}

pub(crate) struct Shared {
    pub limits: FrameLimits,
    /// Everything charged: reservations, resident units, units leaving or
    /// retiring, and orphaned builds.
    pub used: Charge,
    pub sessions: BTreeMap<SessionKey, Session>,
    /// Units nothing draws any more, waiting for room in `retiring`.
    pub leaving: Vec<Unit>,
    /// At most `max_retiring`; the renderer drops a few per tick.
    pub retiring: VecDeque<Unit>,
    /// Builds in flight whose candidate is gone, by job id.
    pub orphans: HashMap<u64, Charge>,
    pub next_job: u64,
    /// Documents that cannot be brought up, by content key, with why. A
    /// plan that holds one is refused at `stage`.
    pub poisoned: HashMap<String, String>,
    /// The geometry a document builds, by content key, once any build of it
    /// has returned: what `stage` reserves for it from then on.
    pub known_geometry: HashMap<String, u64>,
    /// The one budget of file video: decoder slots and frame memory.
    pub budget: Arc<VideoBudget>,
    pub video: Option<VideoWorker>,
    /// Whether the worker was lost and its lanes dropped; a new one is
    /// started by the renderer when a video unit needs it.
    pub video_lost: bool,
    /// Commands the lane had no room for, retried every tick, never
    /// dropped. Bounded by construction: at most one `Controls`, one
    /// `Cue`, one `Close` and one `Adopt` per identity, and at most a
    /// ring of `Recycle`s per file (each carries a share of its lease).
    pub outbox: VecDeque<WorkerCommand>,
    pub next_continuity: SourceId,
    /// The charge of every retired video unit whose file the worker still
    /// owns: given back when its `Closed` arrives, or when a lost worker's
    /// thread has finished. Until then the unit counts against
    /// `max_units`, so a blocked worker is felt as `Busy` at `stage`
    /// rather than as identities piling up behind it.
    pub retired: BTreeMap<SourceId, Charge>,
    /// A lost worker whose thread has not finished; none is started
    /// beside it.
    pub video_dying: Option<(TaskHandle<()>, f64)>,
    /// Reader sources let go whose surfaces the drawing thread still has to
    /// take apart (their buffers go to `returns`), by node identity.
    pub reader_leaving: Vec<(SourceId, ReaderSlot)>,
    /// Reader sources taken apart whose reader load or buffers still exist:
    /// they keep counting against their node and the budget until settled.
    /// Each keeps its conversion target: it goes (and the charge with it)
    /// only once nothing else holds the target and the source is settled.
    pub reader_retiring: Vec<(SourceId, Arc<ReaderVideoSource>, Option<Texture>)>,
    /// Nodes whose legacy file was let go for a reader source and whose
    /// worker `Closed` has not arrived.
    pub legacy_retiring: BTreeSet<SourceId>,
    /// Upload buffers for the application to give back to its reader, at
    /// most `return_capacity` (every one holds one of the upload permits of
    /// an admitted source).
    pub returns: VecDeque<UploadReturn>,
    pub return_capacity: usize,
    /// Buffers whose texture handed back another allocation than the one
    /// put in: never released (their permits stay charged). Only a platform
    /// fault puts anything here.
    pub stranded: Vec<(UploadStub, Vec<u8>)>,
    /// A console's text source override per effect node, by instance and
    /// node id (`FrameRenderer::set_text_override`): handed every tick to
    /// the effect view that node runs, whatever generation it is in.
    pub text_overrides: HashMap<(String, String), TextOverride>,
    /// A console's font file per effect node, by instance and node id
    /// (`FrameRenderer::set_font_override`): handed every tick to the
    /// effect view that node runs, whose kinetic letters take it.
    pub font_overrides: HashMap<(String, String), std::path::PathBuf>,
    /// A console's view of a camera effect per effect node, by instance and
    /// node id (`FrameRenderer::set_view_override`): the turn and pan and
    /// the host zoom, handed every tick to the effect view that node runs.
    /// A node without an entry runs the stock view at zoom 1.
    pub view_overrides: HashMap<(String, String), (ViewOverride, f32)>,
    /// The hover over a VJ deck's monitor, per (instance, node id), in the
    /// picture's uv (`FrameRenderer::set_pointer`): the effect the node runs
    /// reads it as `@pointer`.
    pub pointers: HashMap<(String, String), [f32; 2]>,
    /// The gradient wipe the effect a node runs reads, per (instance, node id)
    /// (`FrameRenderer::set_wipe`); no entry is the built-in sweep.
    pub wipes: HashMap<(String, String), Arc<WipeImage>>,
    /// A console's colours per effect node, by instance and node id
    /// (`FrameRenderer::set_color_override`): the effect palette resolved
    /// for that node, handed every tick to the view it runs.
    pub color_overrides: HashMap<(String, String), [Vec4f; 4]>,
    /// Video nodes whose picture a palette reads (TEXTURE), by instance
    /// and node id (`FrameRenderer::want_picture_colors`).
    pub picture_wants: HashSet<(String, String)>,
    /// The console's text channels (lyrics, titles of the music decks),
    /// handed every tick to each effect that shows text
    /// (`FrameRenderer::set_text_feed`).
    pub text_feed: TextFeed,
    /// A music deck's beat per text effect node (karaoke tempo): `(beat,
    /// bpm, at)`, the beat read at app time `at` (`FrameRenderer::set_beat_override`).
    pub beat_overrides: HashMap<(String, String), (f64, f64, f64)>,
    /// Each such node's splice (`karaoke_tempo::Splice`).
    pub beat_splices: HashMap<(String, String), Splice>,
}

impl Shared {
    pub(crate) fn charge(&mut self, charge: Charge) {
        self.used.units += charge.units;
        self.used.target_bytes += charge.target_bytes;
        self.used.geometry_bytes += charge.geometry_bytes;
    }

    pub(crate) fn release(&mut self, charge: Charge) {
        self.used.units = self.used.units.saturating_sub(charge.units);
        self.used.target_bytes = self.used.target_bytes.saturating_sub(charge.target_bytes);
        self.used.geometry_bytes = self.used.geometry_bytes.saturating_sub(charge.geometry_bytes);
    }

    /// Whether `extra` fits on top of everything charged.
    pub(crate) fn fits(&self, extra: Charge) -> Result<(), String> {
        let (units, targets, geometry) = (
            self.used.units + extra.units,
            self.used.target_bytes + extra.target_bytes,
            self.used.geometry_bytes + extra.geometry_bytes,
        );
        if units > self.limits.max_units {
            return Err(format!("{units} render units would exist; the limit is {}", self.limits.max_units));
        }
        if targets > self.limits.max_target_bytes {
            return Err(format!("{} MiB of render targets would exist; the limit is {} MiB", targets >> 20, self.limits.max_target_bytes >> 20));
        }
        if geometry > self.limits.max_geometry_bytes {
            return Err(format!("{} MiB of effect geometry would exist; the limit is {} MiB", geometry >> 20, self.limits.max_geometry_bytes >> 20));
        }
        Ok(())
    }

    /// A pending generation that will not be installed: reservations go
    /// back, a build in flight becomes a charged orphan, a built unit leaves
    /// through the retirement path with its charge.
    pub(crate) fn discard_pending(&mut self, pending: Pending) {
        for slot in pending.slots {
            match slot {
                Slot::New { reserved } | Slot::Parsed { reserved, .. } => self.release(reserved),
                Slot::Building { reserved, job, .. } => {
                    self.orphans.insert(job, reserved);
                }
                Slot::Ready(unit) => self.leaving.push(unit),
                Slot::Reuse(_) => {}
            }
        }
    }

    pub(crate) fn discard_active(&mut self, active: Active) {
        self.leaving.extend(active.units.into_iter().flatten());
    }

    fn discard_staged(&mut self, staged: Staged) {
        for slot in staged.slots {
            if let Err(reserved) = slot {
                self.release(reserved);
            }
        }
    }

    /// Move waiting units into the bounded retirement queue.
    pub(crate) fn settle_leaving(&mut self) {
        while self.retiring.len() < self.limits.max_retiring {
            let Some(unit) = self.leaving.pop() else { break };
            self.retiring.push_back(unit);
        }
    }
}

pub struct FrameOwner;

struct PreparedFrame {
    session: SessionKey,
    revision: (String, u64),
    plan: FramePlan,
}

impl PreparedSlice for PreparedFrame {
    /// A frame plan does not depend on what runs: shared units are found
    /// when it is staged, against whatever is active then.
    fn base(&self) -> Option<Generation> {
        None
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any + Send> {
        self
    }
}

impl LiveOwner for FrameOwner {
    fn key(&self) -> &str {
        OWNER
    }

    fn prepare(&self, request: PrepareRequest<'_>) -> Result<Box<dyn PreparedSlice>, PlanError> {
        if request.slice.owner != OWNER {
            return Err(PlanError::general(format!("the frame owner was given the slice of `{}`", request.slice.owner)));
        }
        let plan = compile(request.slice, request.generation.0)?;
        let revision = (request.plan.definition.clone(), request.plan.revision);
        Ok(Box::new(PreparedFrame { session: request.session.clone(), revision, plan }))
    }
}

pub struct FrameRuntime {
    shared: Rc<RefCell<Shared>>,
}

/// The frame owner for `LiveHost::new`, with the renderer the host's drawing
/// thread drives. The renderer is `Clone` and must stay on this thread.
pub fn frame_owner(limits: FrameLimits) -> (Arc<dyn LiveOwner>, Box<dyn OwnerRuntime>, FrameRenderer) {
    let shared = Rc::new(RefCell::new(Shared {
        limits,
        used: Charge::default(),
        sessions: BTreeMap::new(),
        leaving: Vec::new(),
        retiring: VecDeque::new(),
        orphans: HashMap::new(),
        next_job: 1,
        poisoned: HashMap::new(),
        known_geometry: HashMap::new(),
        budget: VideoBudget::new(limits.max_video_sources, limits.max_video_frame_bytes),
        video: None,
        video_lost: false,
        outbox: VecDeque::new(),
        next_continuity: 1,
        retired: BTreeMap::new(),
        video_dying: None,
        reader_leaving: Vec::new(),
        reader_retiring: Vec::new(),
        legacy_retiring: BTreeSet::new(),
        returns: VecDeque::with_capacity(VIDEO_UPLOAD_PERMITS as usize * limits.max_video_sources.max(1)),
        return_capacity: VIDEO_UPLOAD_PERMITS as usize * limits.max_video_sources.max(1),
        stranded: Vec::new(),
        text_overrides: HashMap::new(),
        font_overrides: HashMap::new(),
        view_overrides: HashMap::new(),
        pointers: HashMap::new(),
        wipes: HashMap::new(),
        color_overrides: HashMap::new(),
        picture_wants: HashSet::new(),
        text_feed: TextFeed::default(),
        beat_overrides: HashMap::new(),
        beat_splices: HashMap::new(),
    }));
    (Arc::new(FrameOwner), Box::new(FrameRuntime { shared: shared.clone() }), FrameRenderer::new(shared))
}

/// Every plan of the session: staged, pending, active.
fn plans(session: &Session) -> impl Iterator<Item = &Arc<FramePlan>> {
    session
        .staged
        .iter()
        .map(|staged| &staged.plan)
        .chain(session.pending.iter().map(|pending| &pending.plan))
        .chain(session.active.iter().map(|active| &active.plan))
}

/// What stat `stat` of `node` reads now in `active`; the value a probe
/// shows and a wired control follows.
pub(crate) fn stat_value(session: &Session, active: &Active, node: &str, stat: Stat) -> Option<f64> {
    let video = || {
        active
            .videos
            .iter()
            .find(|(unit, _)| active.plan.units[*unit].node == node)
            .and_then(|(unit, _)| active.units[*unit].as_ref())
            .and_then(|unit| unit.view.video())
    };
    Some(match stat {
        Stat::Fps => session.fps as f64,
        Stat::Ms => session.ms as f64,
        Stat::Position => video()?.playback?.position,
        Stat::Duration => video()?.duration_100ns as f64 / 1e7,
        Stat::RangeStart => video()?.playback?.range[0],
        Stat::RangeEnd => video()?.playback?.range[1],
        // Held is 0: `0.0f64.signum()` would read as forward.
        Stat::Direction => { let rate = video()?.playback?.rate; if rate == 0.0 { 0.0 } else { rate.signum() } }
        Stat::ClockStale => if video()?.playback?.clock_stale { 1.0 } else { 0.0 },
    })
}

/// The session's plan of exactly `generation`.
fn plan_of(session: &Session, generation: Generation) -> Option<&Arc<FramePlan>> {
    plans(session).find(|plan| plan.generation == generation.0)
}

/// The endpoint as `plan` has it, if it is this owner's and the plan admits it.
/// The `FileVideo` parameters that are its transport's controls.
const VIDEO_TRANSPORT_CONTROLS: [&str; 8] = ["play", "speed", "loop_in", "loop_out", "loop_enabled", "reverse", "bounce", "loop_beats"];

fn set_video_control(controls: &mut ControlSnapshot, param: &str, value: f32) {
    match param {
        "play" => controls.play = value >= 0.5,
        "speed" => controls.speed = value,
        "loop_in" => controls.loop_in = value,
        "loop_out" => controls.loop_out = value,
        "loop_enabled" => controls.loop_enabled = value >= 0.5,
        "reverse" => controls.reverse = value >= 0.5,
        "bounce" => controls.bounce = value >= 0.5,
        "loop_beats" => controls.loop_beats = value,
        _ => {}
    }
}

/// The node's reader state in the running generation `generation`, when it
/// has an active reader source with an owner clock.
fn active_reader<'a>(entry: &'a mut Session, generation: Generation, endpoint: &Endpoint) -> Option<&'a mut ReaderState> {
    let node = makepad_flow::live::plan::qualified(&endpoint.addr.node);
    let id = entry.video_of(generation, &node)?;
    let active = entry.active.as_mut().filter(|active| active.plan.generation == generation.0)?;
    let index = active.videos.iter().find(|(_, held)| *held == id)?.0;
    let reader = &mut active.units[index].as_mut()?.view.video_mut()?.reader;
    reader.clock().is_some().then_some(reader)
}

fn control_of<'a>(plan: &'a FramePlan, endpoint: &Endpoint) -> Option<&'a ControlSpec> {
    if endpoint.owner != OWNER {
        return None;
    }
    plan.controls.get(&endpoint.qualified())
}

impl OwnerRuntime for FrameRuntime {
    fn key(&self) -> &str {
        OWNER
    }

    fn context(&mut self) -> Result<Arc<dyn Any + Send + Sync>, NotReady> {
        Ok(Arc::new(()))
    }

    fn base(&self, _session: &SessionKey) -> Option<BaseInfo> {
        None
    }

    fn stage(
        &mut self,
        session: &SessionKey,
        generation: Generation,
        prepared: Box<dyn PreparedSlice>,
    ) -> Result<(), (StageRefusal, Box<dyn PreparedSlice>)> {
        let prepared = match prepared.into_any().downcast::<PreparedFrame>() {
            Ok(prepared) => prepared,
            Err(_) => {
                struct Nothing;
                impl PreparedSlice for Nothing {
                    fn base(&self) -> Option<Generation> { None }
                    fn into_any(self: Box<Self>) -> Box<dyn Any + Send> { self }
                }
                return Err((StageRefusal::Refused("the slice was not prepared by the frame owner".into()), Box::new(Nothing)));
            }
        };
        let refuse = |reason: StageRefusal, prepared: Box<PreparedFrame>| Err((reason, prepared as Box<dyn PreparedSlice>));
        // The slice is the one this life of the instance asked for, as the
        // generation the host is staging: nothing prepared for another
        // session or generation is ever installed here.
        if prepared.session != *session || prepared.plan.generation != generation.0 {
            return refuse(StageRefusal::Refused("the slice was prepared for another session or generation".into()), prepared);
        }
        let mut shared = self.shared.borrow_mut();
        // A generation still being installed is waited out, not overtaken.
        if shared.sessions.get(session).is_some_and(|entry| entry.pending.is_some()) {
            return refuse(StageRefusal::Busy, prepared);
        }
        // A document that cannot be brought up is refused here, for good,
        // rather than committed, parsed and rejected again.
        if let Some(reason) = prepared.plan.units.iter().find_map(|unit| shared.poisoned.get(&unit.content_key())) {
            return refuse(StageRefusal::Refused(reason.clone()), prepared);
        }
        // The automatic retry of a revision the machinery failed on is
        // refused once; the mark goes with it, so a new apply tries again.
        if let Some(entry) = shared.sessions.get_mut(session) {
            if entry.terminal.as_ref().is_some_and(|(revision, _)| *revision == prepared.revision) {
                let (_, reason) = entry.terminal.take().expect("checked above");
                return refuse(StageRefusal::Refused(reason), prepared);
            }
            entry.terminal = None;
        }
        // What this session staged before is replaced; its reservations go back first.
        if let Some(staged) = shared.sessions.get_mut(session).and_then(|entry| entry.staged.take()) {
            shared.discard_staged(staged);
        }
        let plan = &prepared.plan;
        // A unit the running generation already has, at the same size, is
        // shared and charged once; everything else is reserved now.
        let (slots, inherited): (Vec<Result<usize, Charge>>, Vec<Option<SourceId>>) = {
            let running = shared.sessions.get(session).and_then(|entry| entry.active.as_ref());
            let slots: Vec<Result<usize, Charge>> = plan
                .units
                .iter()
                .map(|unit| {
                    let video = matches!(unit.kind, UnitKind::Video);
                    running
                        // A video unit is the file's size, not the mixer's: it
                        // is shared whatever the plan size.
                        .filter(|active| video || active.plan.size == plan.size)
                        .and_then(|active| active.plan.units.iter().position(|old| old.key == unit.key).filter(|at| active.units[*at].is_some()))
                        .ok_or_else(|| Charge {
                            units: 1,
                            target_bytes: if video { 0 } else { plan.unit_bytes(unit) },
                            // What the document is known to build, or a
                            // provisional amount until a build has returned.
                            geometry_bytes: if video {
                                0
                            } else {
                                shared.known_geometry.get(&unit.content_key()).copied().unwrap_or_else(|| unit.provisional_geometry_bytes())
                            },
                        })
                })
                .collect();
            // A shared video unit keeps its identity on the worker; a new one
            // gets a fresh continuity below, so a node removed and added
            // back cannot inherit what the old one played.
            let inherited = plan
                .videos
                .iter()
                .map(|index| match slots[*index as usize] {
                    Ok(at) => running.and_then(|active| active.videos.iter().find(|(unit, _)| *unit == at)).map(|(_, continuity)| *continuity),
                    Err(_) => None,
                })
                .collect();
            (slots, inherited)
        };
        let videos: Vec<(usize, SourceId)> = plan
            .videos
            .iter()
            .zip(inherited)
            .map(|(index, continuity)| {
                let continuity = continuity.unwrap_or_else(|| {
                    let next = shared.next_continuity;
                    shared.next_continuity += 1;
                    next
                });
                (*index as usize, continuity)
            })
            .collect();
        let need = slots.iter().filter_map(|slot| slot.as_ref().err()).fold(Charge::default(), |sum, charge| Charge {
            units: sum.units + charge.units,
            target_bytes: sum.target_bytes + charge.target_bytes,
            geometry_bytes: sum.geometry_bytes + charge.geometry_bytes,
        });
        if let Err(message) = shared.fits(need) {
            // Units on their way out still count. When they are what is in
            // the way, room comes by itself: try again. Otherwise the graph
            // does not fit and says so.
            let draining = !shared.leaving.is_empty() || !shared.retiring.is_empty() || !shared.orphans.is_empty() || !shared.retired.is_empty();
            let reason = if draining { StageRefusal::Busy } else { StageRefusal::Refused(format!("the picture graph does not fit: {message}")) };
            return refuse(reason, prepared);
        }
        shared.charge(need);
        let PreparedFrame { revision, plan, .. } = *prepared;
        let plan = Arc::new(plan);
        let entry = shared.sessions.entry(session.clone()).or_default();
        // Manual values survive a wire taking over while the base meaning
        // and authored value are unchanged. The effective value survives
        // only with the same driver; disconnect restores the manual slot.
        if let Some(running) = entry.active.as_ref().map(|active| &active.plan) {
            for (name, control) in &plan.controls {
                if let Some(old) = running.controls.get(name) {
                    if old.signature == control.signature && old.authored.to_bits() == control.authored.to_bits() {
                        plan.bank.set_manual(control.index, running.bank.manual(old.index).clamp(control.min, control.max));
                        if old.driver == control.driver {
                            plan.bank.set_effective(control.index, running.bank.get(old.index).clamp(control.min, control.max));
                        }
                    }
                }
            }
        }
        entry.staged = Some(Staged { plan, revision, slots, videos });
        Ok(())
    }

    fn commit(&mut self, session: &SessionKey, generation: Generation) {
        let mut shared = self.shared.borrow_mut();
        let Some(entry) = shared.sessions.get_mut(session) else { return };
        if entry.staged.as_ref().map(|staged| staged.plan.generation) != Some(generation.0) {
            return;
        }
        let Staged { plan, revision, slots, videos } = entry.staged.take().expect("checked above");
        let slots = slots
            .into_iter()
            .map(|slot| match slot {
                Ok(at) => Slot::Reuse(at),
                Err(reserved) => Slot::New { reserved },
            })
            .collect();
        entry.pending = Some(Pending { plan, revision, slots, videos });
        entry.error = None;
    }

    fn abort(&mut self, session: &SessionKey, generation: Generation) {
        let mut shared = self.shared.borrow_mut();
        let Some(entry) = shared.sessions.get_mut(session) else { return };
        if entry.staged.as_ref().map(|staged| staged.plan.generation) != Some(generation.0) {
            return;
        }
        let staged = entry.staged.take().expect("checked above");
        let empty = entry.pending.is_none() && entry.active.is_none() && entry.terminal.is_none();
        shared.discard_staged(staged);
        if empty {
            shared.sessions.remove(session);
        }
    }

    fn active(&self, session: &SessionKey) -> Option<Generation> {
        let shared = self.shared.borrow();
        shared.sessions.get(session)?.active.as_ref().map(|active| Generation(active.plan.generation))
    }

    fn rejected(&mut self, session: &SessionKey) -> Option<(Generation, String)> {
        self.shared.borrow_mut().sessions.get_mut(session)?.rejected.take()
    }

    /// Stopping reserves nothing: a stopped session's units stay charged
    /// until they are dropped, so removing the owner from a revision cannot
    /// run out of room.
    fn stage_stop(&mut self, _session: &SessionKey, _generation: Generation) -> Result<(), StageRefusal> {
        Ok(())
    }

    fn write(
        &mut self,
        session: &SessionKey,
        generation: Generation,
        endpoint: &Endpoint,
        value: EndpointValue,
    ) -> Result<Option<f64>, WriteRefusal> {
        let mut shared = self.shared.borrow_mut();
        let entry = shared.sessions.get_mut(session).ok_or(WriteRefusal::NotRunning)?;
        // The endpoint is resolved in exactly the generation it was read
        // from, and must be one this owner admitted there.
        let origin = plan_of(entry, generation).ok_or(WriteRefusal::NotRunning)?;
        if endpoint.owner != OWNER {
            return Err(WriteRefusal::UnknownEndpoint);
        }
        let name = endpoint.qualified();
        if matches!(value, EndpointValue::Pulse) {
            // A `FileVideo`'s cue: counted on the running unit of that node;
            // the renderer tells the worker, in order, coalesced to the
            // latest point when the lane is full.
            origin.cues.get(&name).ok_or(WriteRefusal::UnknownEndpoint)?;
            // An active reader source cues its owner clock at once: refused
            // while it follows DJ.
            let node = makepad_flow::live::plan::qualified(&endpoint.addr.node);
            let cue_at = entry.active.as_ref().filter(|active| active.plan.generation == generation.0)
                .and_then(|active| active.plan.controls.get(&format!("{node}.cue_at")).map(|control| active.plan.bank.get(control.index)));
            if let Some(reader) = active_reader(entry, generation, endpoint) {
                let clock = reader.clock_mut().expect("checked by active_reader");
                clock.seek(cue_at.ok_or(WriteRefusal::UnknownEndpoint)? as f64).map_err(|expected| WriteRefusal::WrongKind { expected })?;
                reader.fence_active();
            }
            let active = entry.active.as_mut().ok_or(WriteRefusal::Busy)?;
            let index = *active.plan.cues.get(&name).ok_or(WriteRefusal::Busy)? as usize;
            let video = active.units.get_mut(index).and_then(Option::as_mut).and_then(|unit| unit.view.video_mut()).ok_or(WriteRefusal::Busy)?;
            video.cue_count = video.cue_count.wrapping_add(1);
            return Ok(None);
        }
        let control = control_of(origin, endpoint).ok_or(WriteRefusal::UnknownEndpoint)?.clone();
        if let Some(by) = &control.driver {
            return Err(WriteRefusal::Driven { by: by.clone() });
        }
        let number = match value {
            EndpointValue::Number(number) => number,
            EndpointValue::Toggle(on) if control.toggle => {
                if on {
                    1.0
                } else {
                    0.0
                }
            }
            EndpointValue::Toggle(_) => return Err(WriteRefusal::WrongKind { expected: "number" }),
            // No frame control plays a note; only a video's cue is a pulse.
            EndpointValue::Note { .. } | EndpointValue::Pulse => return Err(WriteRefusal::WrongKind { expected: if control.toggle { "toggle" } else { "number" } }),
        };
        if !number.is_finite() {
            return Err(WriteRefusal::NotFinite);
        }
        if control.toggle && number != 0.0 && number != 1.0 {
            return Err(WriteRefusal::WrongKind { expected: "0/1 toggle" });
        }
        let number = (number as f32).clamp(control.min, control.max);
        // A transport control of an active reader source is its owner
        // clock's: refused while it follows DJ, applied at once (with an
        // immediate fence when it remaps the picture) while standalone.
        if VIDEO_TRANSPORT_CONTROLS.contains(&endpoint.addr.param.as_str()) {
            if let Some(reader) = active_reader(entry, generation, endpoint) {
                let clock = reader.clock_mut().expect("checked by active_reader");
                let mut controls = clock.controls();
                set_video_control(&mut controls, &endpoint.addr.param, number);
                if clock.apply_controls(controls).map_err(|expected| WriteRefusal::WrongKind { expected })? {
                    reader.fence_active();
                }
            }
        }
        // It reaches another generation of the session only where the
        // control still means the same thing: the same node type and
        // parameter, and for an effect's dials the same effect.
        for plan in plans(entry) {
            if let Some(other) = plan.controls.get(&name).filter(|other| other.signature == control.signature
                && other.driver == control.driver && other.authored.to_bits() == control.authored.to_bits()) {
                plan.bank.set_manual(other.index, number.clamp(other.min, other.max));
            }
        }
        Ok(Some(number as f64))
    }

    fn probe(&self, session: &SessionKey, generation: Generation, endpoint: &Endpoint) -> Option<ProbeValue> {
        if endpoint.owner != OWNER {
            return None;
        }
        let shared = self.shared.borrow();
        let entry = shared.sessions.get(session)?;
        // A probe describes what runs: the requested generation must be it.
        let active = entry.active.as_ref().filter(|active| active.plan.generation == generation.0)?;
        let node = makepad_flow::live::plan::qualified(&endpoint.addr.node);
        Some(ProbeValue::Number(stat_value(entry, active, &node, *active.plan.stats.get(&endpoint.qualified())?)?))
    }

    fn control(&self, session: &SessionKey, generation: Generation, endpoint: &Endpoint) -> Option<f64> {
        let shared = self.shared.borrow();
        let plan = plan_of(shared.sessions.get(session)?, generation)?;
        let control = control_of(plan, endpoint)?;
        Some(plan.bank.get(control.index) as f64)
    }

    fn command(
        &mut self,
        session: &SessionKey,
        generation: Generation,
        endpoint: &Endpoint,
        command: OwnerCommand,
    ) -> Result<(), (WriteRefusal, OwnerCommand)> {
        if let Some(payload) = command.payload.downcast_ref::<VideoTransportCommand>().copied() {
            return self.transport_command(session, generation, endpoint, payload).map_err(|refusal| (refusal, command));
        }
        if let Some(payload) = command.payload.downcast_ref::<ReaderTransportCommand>().cloned() {
            return self.reader_transport_command(session, generation, endpoint, payload).map_err(|refusal| (refusal, command));
        }
        if command.is::<VideoFrameCommand>() {
            return self.frame_command(session, generation, endpoint, command);
        }
        // Every check that can refuse runs before the payload is taken, so
        // a refusal hands back the command exactly as it came.
        let continuity = match self.refuse_command(session, generation, endpoint, &command) {
            Ok(continuity) => continuity,
            Err(refusal) => return Err((refusal, command)),
        };
        let payload = match command.take::<VideoCommand>() {
            Ok(payload) => *payload,
            Err(command) => return Err((WriteRefusal::WrongKind { expected: "video source command" }, command)),
        };
        let sequence = payload.sequence();
        let mut shared = self.shared.borrow_mut();
        let shared = &mut *shared;
        let host = shared.sessions.get_mut(session).expect("checked above").sources.entry(continuity).or_default();
        if sequence <= host.highest_sent {
            return Err((WriteRefusal::WrongKind { expected: "a sequence newer than every sent one" }, OwnerCommand::new(OWNER, payload)));
        }
        // A node holds at most two source lifecycles, counting what still
        // retires: a third load or attach waits.
        if matches!(payload, VideoCommand::Load { .. } | VideoCommand::Attach { .. }) && shared.lifecycles(session, continuity) >= 2 {
            return Err((WriteRefusal::Busy, OwnerCommand::new(OWNER, payload)));
        }
        let host = shared.sessions.get_mut(session).expect("checked above").sources.entry(continuity).or_default();
        if let VideoCommand::Attach { sequence, source } = payload {
            // Like a load: a source attached before is acknowledged failed.
            host.highest_sent = sequence;
            host.pending = Some((sequence, true));
            if !source.claim() {
                host.acknowledge(sequence, Err("this reader source was attached before; prepare a fresh one".into()));
                return Ok(());
            }
            let entry = shared.sessions.get_mut(session).expect("checked above");
            let video = entry
                .active
                .as_mut()
                .and_then(|active| {
                    let index = active.videos.iter().find(|(_, held)| *held == continuity)?.0;
                    active.units[index].as_mut()?.view.video_mut()
                })
                .expect("the running generation has this node");
            // Brought up beside what shows; acknowledged when its first
            // frame's conversion painted.
            video.reader.candidate = Some(ReaderSlot::new(sequence, source));
            return Ok(());
        }
        let loads = matches!(payload, VideoCommand::Load { .. });
        // One lease pays for one decoder: a source loaded before, here or
        // on another node, and whether or not that open succeeded, is not
        // opened again. The failure is acknowledged, not refused, so the
        // application sees it where it looks for the load's outcome.
        if let VideoCommand::Load { source, .. } = &payload {
            if source.claimed() {
                host.highest_sent = sequence;
                host.pending = Some((sequence, true));
                host.acknowledge(sequence, Err("this source was loaded before; reserve a fresh one".into()));
                return Ok(());
            }
        }
        let worker_command = match payload {
            VideoCommand::Load { sequence, source } => WorkerCommand::Open { id: continuity, sequence, source },
            VideoCommand::Eject { sequence } => WorkerCommand::Close { id: continuity, sequence: Some(sequence) },
            VideoCommand::Attach { .. } => unreachable!("handled above"),
        };
        let worker = shared.video.as_ref().expect("checked above");
        let claim = match &worker_command {
            WorkerCommand::Open { source, .. } => Some(source.clone()),
            _ => None,
        };
        match worker.commands.try_send(worker_command) {
            Ok(()) => {
                // Admitted: the source is claimed now and not before, so a
                // `Busy` refusal leaves it good for the retry.
                if let Some(source) = claim {
                    source.claim();
                }
                host.highest_sent = sequence;
                host.pending = Some((sequence, loads));
                Ok(())
            }
            // No room, or the worker is gone: the payload goes back whole.
            Err(TrySendError::Full(back)) | Err(TrySendError::Disconnected(back)) => {
                let payload = match back {
                    WorkerCommand::Open { sequence, source, .. } => VideoCommand::Load { sequence, source },
                    WorkerCommand::Close { sequence: Some(sequence), .. } => VideoCommand::Eject { sequence },
                    _ => unreachable!("only a load or an eject was sent"),
                };
                Err((WriteRefusal::Busy, OwnerCommand::new(OWNER, payload)))
            }
        }
    }

    fn resource(&self, session: &SessionKey, generation: Generation, endpoint: &Endpoint) -> Option<ResourceState> {
        if endpoint.owner != OWNER || endpoint.addr.param != "source" {
            return None;
        }
        let shared = self.shared.borrow();
        let entry = shared.sessions.get(session)?;
        let node = makepad_flow::live::plan::qualified(&endpoint.addr.node);
        let continuity = entry.video_of(generation, &node)?;
        Some(entry.sources.get(&continuity).map(SourceHost::state).unwrap_or_default())
    }

    fn stop(&mut self, session: &SessionKey) {
        let mut shared = self.shared.borrow_mut();
        let Some(mut entry) = shared.sessions.remove(session) else { return };
        if let Some(staged) = entry.staged.take() {
            shared.discard_staged(staged);
        }
        if let Some(pending) = entry.pending.take() {
            shared.discard_pending(pending);
        }
        if let Some(active) = entry.active.take() {
            shared.discard_active(active);
        }
        shared.settle_leaving();
    }

    /// The session's identity is gone. What it held is in the charged
    /// retirement path, not necessarily dropped yet.
    fn stopped(&self, session: &SessionKey) -> bool {
        !self.shared.borrow().sessions.contains_key(session)
    }

    fn pump(&mut self) -> bool {
        false
    }
}

impl Shared {
    /// Queue a command for the worker, replacing one of the same kind for
    /// the same identity, so the outbox holds at most one `Controls`, `Cue`,
    /// `Close`, `Adopt`, `BeatClock` and `Seek` per identity and never grows with retries.
    /// `Recycle`s are bounded by the rings they return to.
    pub(crate) fn queue(&mut self, command: WorkerCommand) {
        use WorkerCommand::*;
        let same = |queued: &WorkerCommand| {
            matches!(
                (queued, &command),
                (Controls { id: a, .. }, Controls { id: b, .. })
                    | (Cue { id: a, .. }, Cue { id: b, .. })
                    | (Close { id: a, .. }, Close { id: b, .. })
                    | (Adopt { id: a, .. }, Adopt { id: b, .. })
                    | (BeatClock { id: a, .. }, BeatClock { id: b, .. })
                    | (Seek { id: a, .. }, Seek { id: b, .. })
                    if a == b
            )
        };
        match self.outbox.iter().position(same) {
            Some(at) => self.outbox[at] = command,
            None => self.outbox.push_back(command),
        }
    }

    /// Send what is queued while the lane has room. `true` when the lane
    /// is closed: the worker is gone.
    pub(crate) fn flush_outbox(&mut self) -> bool {
        let Some(worker) = &self.video else { return false };
        while let Some(command) = self.outbox.pop_front() {
            match worker.commands.try_send(command) {
                Ok(()) => {}
                Err(TrySendError::Full(command)) => {
                    self.outbox.push_front(command);
                    return false;
                }
                Err(TrySendError::Disconnected(_)) => return true,
            }
        }
        false
    }

    /// Source lifecycles node `id` of `session` holds: its reader active and
    /// candidate, its legacy file, a legacy file still closing, and reader
    /// sources still leaving or retiring.
    pub(crate) fn lifecycles(&self, session: &SessionKey, id: SourceId) -> usize {
        let video = self.sessions.get(session).and_then(|entry| {
            let active = entry.active.as_ref()?;
            let index = active.videos.iter().find(|(_, held)| *held == id)?.0;
            active.units[index].as_ref()?.view.video()
        });
        let own = video.map_or(0, |video| {
            video.reader.active.is_some() as usize + video.reader.candidate.is_some() as usize + video.source.is_some() as usize
        });
        own + self.legacy_retiring.contains(&id) as usize
            + self.reader_leaving.iter().filter(|(held, _)| *held == id).count()
            + self.reader_retiring.iter().filter(|(held, ..)| *held == id).count()
    }

    /// The video unit of identity `id` among the running generations, with
    /// its session.
    pub(crate) fn video_unit(&mut self, id: SourceId) -> Option<(&mut Session, usize)> {
        self.sessions.values_mut().find_map(|session| {
            let index = session.active.as_ref()?.videos.iter().find(|(_, held)| *held == id).map(|(unit, _)| *unit)?;
            Some((session, index))
        })
    }
}

impl FrameRuntime {
    /// Transport mutations address exactly the adopted source and running plan.
    /// A mode/range is validated as a whole before any bank slot changes.
    fn transport_command(&mut self, session: &SessionKey, generation: Generation, endpoint: &Endpoint, command: VideoTransportCommand) -> Result<(), WriteRefusal> {
        if endpoint.owner != OWNER || endpoint.addr.param != "transport" {
            return Err(WriteRefusal::UnknownEndpoint);
        }
        let mut shared = self.shared.borrow_mut();
        let entry = shared.sessions.get(session).ok_or(WriteRefusal::NotRunning)?;
        let Some(active) = entry.active.as_ref().filter(|active| active.plan.generation == generation.0) else {
            // A target captured from the committed generation that has not
            // swapped in yet waits; an older generation's is refused.
            let coming = entry.pending.as_ref().is_some_and(|pending| pending.plan.generation == generation.0)
                || entry.staged.as_ref().is_some_and(|staged| staged.plan.generation == generation.0);
            return Err(if coming { WriteRefusal::Busy } else { WriteRefusal::NotRunning });
        };
        let node = makepad_flow::live::plan::qualified(&endpoint.addr.node);
        let id = entry.video_of(generation, &node).ok_or(WriteRefusal::UnknownEndpoint)?;
        let host = entry.sources.get(&id).ok_or(WriteRefusal::NotRunning)?;
        let video = active
            .videos
            .iter()
            .find(|(_, held)| *held == id)
            .and_then(|(index, _)| active.units[*index].as_ref())
            .and_then(|unit| unit.view.video());
        // Only the legacy file that shows (or plays beside a reader
        // candidate) has this transport; a reader source has none.
        let legacy = video.and_then(|video| video.sequence.filter(|_| video.source.is_some()));
        let reader_attach = |sequence: u64| {
            video.is_some_and(|video| {
                video.reader.active.as_ref().is_some_and(|slot| slot.attach == sequence)
                    || video.reader.candidate.as_ref().is_some_and(|slot| slot.attach == sequence)
            })
        };
        if legacy != Some(command.sequence()) {
            if reader_attach(command.sequence()) {
                return Err(WriteRefusal::WrongKind { expected: "a legacy file source: a reader source has no legacy transport" });
            }
            return Err(WriteRefusal::NotRunning);
        }
        // A legacy load or eject outstanding waits; a reader attach being
        // brought up beside the legacy file does not stop its transport.
        let candidate = video.and_then(|video| video.reader.candidate.as_ref().map(|slot| slot.attach));
        if host.pending.is_some_and(|(pending, _)| Some(pending) != candidate) { return Err(WriteRefusal::Busy); }
        if host.state().active != Some(command.sequence()) { return Err(WriteRefusal::NotRunning); }
        if shared.video.is_none() || shared.video_lost { return Err(WriteRefusal::Busy); }
        let changes: &[(&str, f32)] = match &command {
            VideoTransportCommand::Mode { looping, reverse, bounce, .. } => &[
                ("loop_enabled", if *looping { 1.0 } else { 0.0 }),
                ("reverse", if *reverse { 1.0 } else { 0.0 }),
                ("bounce", if *bounce { 1.0 } else { 0.0 }),
            ],
            VideoTransportCommand::Range { start, end, .. } => {
                if !start.is_finite() || !end.is_finite() { return Err(WriteRefusal::NotFinite); }
                if *start < 0.0 || *start > 36000.0 || *end < 0.0 || *end > 36000.0 || (*end != 0.0 && *end <= *start) {
                    return Err(WriteRefusal::WrongKind { expected: "0 <= IN < OUT <= 36000 seconds, or OUT=0 for clip end" });
                }
                &[("loop_in", *start as f32), ("loop_out", *end as f32)]
            }
            VideoTransportCommand::Seek { seconds, .. } => {
                if !seconds.is_finite() { return Err(WriteRefusal::NotFinite); }
                &[]
            }
            VideoTransportCommand::Beats { beats, .. } => {
                if !beats.is_finite() { return Err(WriteRefusal::NotFinite); }
                if !(0.0..=64.0).contains(beats) { return Err(WriteRefusal::WrongKind { expected: "0 (free) to 64 beats per leg" }); }
                &[("loop_beats", *beats)]
            }
            VideoTransportCommand::Clock { clock, .. } => {
                if !clock.beats.is_finite() || !clock.bpm.is_finite() || clock.bpm <= 0.0 || clock.bpm > 1000.0 {
                    return Err(WriteRefusal::NotFinite);
                }
                &[]
            }
        };
        for (param, _) in changes {
            let control = active.plan.controls.get(&format!("{node}.{param}")).ok_or(WriteRefusal::UnknownEndpoint)?;
            if let Some(by) = &control.driver { return Err(WriteRefusal::Driven { by: by.clone() }); }
        }
        for (param, value) in changes {
            let name = format!("{node}.{param}");
            let control = &active.plan.controls[&name];
            for plan in plans(entry) {
                if let Some(other) = plan.controls.get(&name).filter(|other| other.signature == control.signature
                    && other.driver == control.driver && other.authored.to_bits() == control.authored.to_bits()) {
                    plan.bank.set_manual(other.index, value.clamp(other.min, other.max));
                }
            }
        }
        match command {
            VideoTransportCommand::Seek { sequence, seconds } => {
                // The accepted control tuple travels with the cue, so a range
                // or mode accepted before it applies first even when its
                // `Controls` would reach the worker later.
                let controls = active.plan.units.iter().find(|unit| unit.node == node).and_then(|unit| active.plan.video_controls(unit));
                shared.queue(WorkerCommand::Seek { id, sequence, seconds, controls })
            }
            VideoTransportCommand::Clock { sequence, clock } => shared.queue(WorkerCommand::BeatClock { id, sequence, clock }),
            _ => {},
        }
        Ok(())
    }

    /// The owner transport of a node's ACTIVE reader source. Refused unless
    /// `source` is exactly that source (attach, media, load). Everything a
    /// command needs is validated (values, drivers, authority, a free seek
    /// serial) before anything changes; then the clock takes it at once,
    /// with an immediate fence of the active want on a discontinuity, and
    /// last the node's real controls are written exactly as the legacy
    /// transport writes them.
    fn reader_transport_command(&mut self, session: &SessionKey, generation: Generation, endpoint: &Endpoint, command: ReaderTransportCommand) -> Result<(), WriteRefusal> {
        if endpoint.owner != OWNER || endpoint.addr.param != "transport" {
            return Err(WriteRefusal::UnknownEndpoint);
        }
        let wrong = |expected: &'static str| WriteRefusal::WrongKind { expected };
        let mut shared = self.shared.borrow_mut();
        let entry = shared.sessions.get_mut(session).ok_or(WriteRefusal::NotRunning)?;
        if entry.active.as_ref().map(|active| active.plan.generation) != Some(generation.0) {
            let coming = entry.pending.as_ref().is_some_and(|pending| pending.plan.generation == generation.0)
                || entry.staged.as_ref().is_some_and(|staged| staged.plan.generation == generation.0);
            return Err(if coming { WriteRefusal::Busy } else { WriteRefusal::NotRunning });
        }
        let node = makepad_flow::live::plan::qualified(&endpoint.addr.node);
        let id = entry.video_of(generation, &node).ok_or(WriteRefusal::UnknownEndpoint)?;
        // The controls a mode/range/beats command writes, validated first.
        let changes: Vec<(&'static str, f32)> = match &command.op {
            ReaderTransportOp::Mode { looping, reverse, bounce } => vec![
                ("loop_enabled", if *looping { 1.0 } else { 0.0 }),
                ("reverse", if *reverse { 1.0 } else { 0.0 }),
                ("bounce", if *bounce { 1.0 } else { 0.0 }),
            ],
            ReaderTransportOp::Range { start, end } => {
                if !start.is_finite() || !end.is_finite() { return Err(WriteRefusal::NotFinite); }
                if *start < 0.0 || *start > 36000.0 || *end < 0.0 || *end > 36000.0 || (*end != 0.0 && *end <= *start) {
                    return Err(wrong("0 <= IN < OUT <= 36000 seconds, or OUT=0 for clip end"));
                }
                vec![("loop_in", *start as f32), ("loop_out", *end as f32)]
            }
            ReaderTransportOp::Beats { beats } => {
                if !beats.is_finite() { return Err(WriteRefusal::NotFinite); }
                if !(0.0..=64.0).contains(beats) { return Err(wrong("0 (free) to 64 beats per leg")); }
                vec![("loop_beats", *beats)]
            }
            ReaderTransportOp::Seek { seconds } if !seconds.is_finite() => return Err(WriteRefusal::NotFinite),
            ReaderTransportOp::Clock { clock } if !clock.beats.is_finite() || !clock.bpm.is_finite() || clock.bpm <= 0.0 || clock.bpm > 1000.0 => {
                return Err(WriteRefusal::NotFinite);
            }
            _ => Vec::new(),
        };
        let mut clamped = Vec::with_capacity(changes.len());
        {
            let active = entry.active.as_ref().expect("checked above");
            for (param, value) in &changes {
                let control = active.plan.controls.get(&format!("{node}.{param}")).ok_or(WriteRefusal::UnknownEndpoint)?;
                if let Some(by) = &control.driver { return Err(WriteRefusal::Driven { by: by.clone() }); }
                clamped.push((*param, value.clamp(control.min, control.max)));
            }
        }
        {
            let active = entry.active.as_mut().expect("checked above");
            let index = active.videos.iter().find(|(_, held)| *held == id).map(|(index, _)| *index).ok_or(WriteRefusal::NotRunning)?;
            let video = active.units[index].as_mut().and_then(|unit| unit.view.video_mut()).ok_or(WriteRefusal::Busy)?;
            let reader = &mut video.reader;
            let held = reader.active.as_ref().map(|slot| ReaderVideoSourceIdentity { attach: slot.attach, media: *slot.source.media(), load: slot.source.load() });
            if held != Some(command.source) {
                return Err(wrong("exactly the node's active reader source"));
            }
            let painted = reader.active.as_ref().and_then(|slot| slot.surface.as_ref()).and_then(Surface::painted);
            let clock = reader.clock_mut().ok_or(WriteRefusal::Busy)?;
            let fence = match command.op {
                ReaderTransportOp::Extent { snapshot } => clock.extent(snapshot).map_err(wrong)?,
                ReaderTransportOp::Standalone { anchor } => {
                    if painted != Some(anchor) {
                        return Err(wrong("exactly the frame the active reader source paints now"));
                    }
                    clock.standalone(&anchor).map_err(wrong)?;
                    true
                }
                ReaderTransportOp::Link { leader } => clock.link(leader).map_err(wrong)?,
                ReaderTransportOp::Follow { leader, authority, frontier, discontinuity } => {
                    clock.follow(leader, authority, frontier, discontinuity).map_err(wrong)?
                }
                ReaderTransportOp::Seek { seconds } => {
                    clock.seek(seconds).map_err(wrong)?;
                    true
                }
                ReaderTransportOp::Clock { clock: beat } => {
                    clock.clock(beat).map_err(wrong)?;
                    false
                }
                ReaderTransportOp::Mode { .. } | ReaderTransportOp::Range { .. } | ReaderTransportOp::Beats { .. } => {
                    let mut controls = clock.controls();
                    for (param, value) in &clamped {
                        set_video_control(&mut controls, param, *value);
                    }
                    clock.apply_controls(controls).map_err(wrong)?
                }
            };
            if fence {
                reader.fence_active();
            }
        }
        // The node's real controls, as the legacy transport writes them.
        let active = entry.active.as_ref().expect("checked above");
        for (param, value) in &clamped {
            let name = format!("{node}.{param}");
            let control = &active.plan.controls[&name];
            for plan in plans(entry) {
                if let Some(other) = plan.controls.get(&name).filter(|other| other.signature == control.signature
                    && other.driver == control.driver && other.authored.to_bits() == control.authored.to_bits()) {
                    plan.bank.set_manual(other.index, value.clamp(other.min, other.max));
                }
            }
        }
        Ok(())
    }

    /// The reader frame lane of a node: wants, frames, cancels, failures.
    /// Every refusal hands the command back whole.
    fn frame_command(
        &mut self,
        session: &SessionKey,
        generation: Generation,
        endpoint: &Endpoint,
        command: OwnerCommand,
    ) -> Result<(), (WriteRefusal, OwnerCommand)> {
        if endpoint.owner != OWNER || endpoint.addr.param != "source" {
            return Err((WriteRefusal::WrongKind { expected: "the `source` endpoint of a FileVideo" }, command));
        }
        let mut shared = self.shared.borrow_mut();
        let shared = &mut *shared;
        let Some(entry) = shared.sessions.get_mut(session) else { return Err((WriteRefusal::NotRunning, command)) };
        if entry.active.as_ref().map(|active| active.plan.generation) != Some(generation.0) {
            let coming = entry.pending.as_ref().is_some_and(|pending| pending.plan.generation == generation.0)
                || entry.staged.as_ref().is_some_and(|staged| staged.plan.generation == generation.0);
            return Err((if coming { WriteRefusal::Busy } else { WriteRefusal::NotRunning }, command));
        }
        let node = makepad_flow::live::plan::qualified(&endpoint.addr.node);
        let Some(continuity) = entry.video_of(generation, &node) else { return Err((WriteRefusal::UnknownEndpoint, command)) };
        let payload = match command.take::<VideoFrameCommand>() {
            Ok(payload) => *payload,
            Err(command) => return Err((WriteRefusal::WrongKind { expected: "a video frame command" }, command)),
        };
        let refuse = |expected: &'static str, payload: VideoFrameCommand| Err((WriteRefusal::WrongKind { expected }, OwnerCommand::new(OWNER, payload)));
        let Session { active, sources, .. } = entry;
        let active = active.as_mut().expect("checked above");
        let Some(video) = active
            .videos
            .iter()
            .find(|(_, held)| *held == continuity)
            .and_then(|(index, _)| active.units[*index].as_mut())
            .and_then(|unit| unit.view.video_mut())
        else {
            return Err((WriteRefusal::Busy, OwnerCommand::new(OWNER, payload)));
        };
        let reader = &mut video.reader;
        match payload {
            VideoFrameCommand::Want { attach, tag, request, at } => {
                // After adoption the owner numbers the active source's
                // discontinuities: its wants carry exactly that serial.
                let owner = reader.clock().filter(|clock| clock.source().attach == attach);
                if owner.is_some_and(|clock| clock.exhausted()) {
                    return refuse("a want of an active source whose owner seek serials are not exhausted", VideoFrameCommand::Want { attach, tag, request, at });
                }
                if owner.is_some_and(|clock| clock.serial() != tag.seek_serial) {
                    return refuse("a want of the active source's current owner seek serial", VideoFrameCommand::Want { attach, tag, request, at });
                }
                let Some(slot) = reader.slot_mut(attach) else {
                    return refuse("the attach of the node's reader candidate or active source", VideoFrameCommand::Want { attach, tag, request, at });
                };
                if tag.load != slot.source.load() || tag.media != *slot.source.media() {
                    return refuse("a read of the attached source's own load", VideoFrameCommand::Want { attach, tag, request, at });
                }
                // The same want again is a retry. Otherwise a want only
                // moves forward: a newer seek serial, or a newer request in
                // the same serial; one request never changes its target.
                match slot.last_want {
                    Some(last) if last == (tag.seek_serial, request, at) => {}
                    Some((serial, last_request, _))
                        if tag.seek_serial < serial || (tag.seek_serial == serial && request <= last_request) =>
                    {
                        return refuse("a newer want than the last one admitted for this attach", VideoFrameCommand::Want { attach, tag, request, at });
                    }
                    _ => slot.last_want = Some((tag.seek_serial, request, at)),
                }
                if slot.want != Some((attach, tag, request, at)) {
                    slot.retarget((attach, tag, request, at));
                }
                Ok(())
            }
            VideoFrameCommand::Frame { attach, frame } => {
                let key = (attach, frame.tag(), frame.request(), frame.requested_at());
                let Some(slot) = reader.slot_mut(attach).filter(|slot| slot.want == Some(key) && slot.source.owns(&frame)) else {
                    return refuse("the frame answering its source's current want", VideoFrameCommand::Frame { attach, frame });
                };
                if slot.inbox.is_some() {
                    return Err((WriteRefusal::Busy, OwnerCommand::new(OWNER, VideoFrameCommand::Frame { attach, frame })));
                }
                slot.inbox = Some(frame);
                Ok(())
            }
            VideoFrameCommand::Cancel { attach } => {
                let host = sources.entry(continuity).or_default();
                let pending = reader.candidate.as_ref().is_some_and(|slot| slot.attach == attach) && host.pending.is_some_and(|(sent, _)| sent == attach);
                if !pending {
                    return refuse("the node's pending reader candidate", VideoFrameCommand::Cancel { attach });
                }
                // The whole slot leaves (its surface and inbox are taken
                // apart by the drawing thread); the active source is untouched.
                let slot = reader.candidate.take().expect("checked above");
                host.acknowledge(attach, Err("the reader source was cancelled before it showed".into()));
                shared.reader_leaving.push((continuity, slot));
                Ok(())
            }
            VideoFrameCommand::Failed { attach, tag, request, mut reason } => {
                let current = reader.slot_mut(attach).is_some_and(|slot| slot.want.is_some_and(|want| (want.1, want.2) == (tag, request)));
                if !current {
                    return refuse("a failure of its source's current want", VideoFrameCommand::Failed { attach, tag, request, reason });
                }
                if reason.len() > MAX_FAILURE_BYTES {
                    let mut cut = MAX_FAILURE_BYTES;
                    while !reason.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    reason.truncate(cut);
                }
                let host = sources.entry(continuity).or_default();
                if reader.candidate.as_ref().is_some_and(|slot| slot.attach == attach) {
                    let slot = reader.candidate.take().expect("checked above");
                    host.acknowledge(attach, Err(reason));
                    shared.reader_leaving.push((continuity, slot));
                } else {
                    if let Some(slot) = reader.slot_mut(attach) {
                        slot.want = None;
                    }
                    host.playback_failed(attach, reason);
                }
                Ok(())
            }
        }
    }

    fn refuse_command(&self, session: &SessionKey, generation: Generation, endpoint: &Endpoint, command: &OwnerCommand) -> Result<SourceId, WriteRefusal> {
        if endpoint.owner != OWNER || !command.is::<VideoCommand>() {
            return Err(WriteRefusal::WrongKind { expected: "video source command" });
        }
        if endpoint.addr.param != "source" {
            return Err(WriteRefusal::WrongKind { expected: "the `source` endpoint of a FileVideo" });
        }
        let shared = self.shared.borrow();
        let payload = command.payload.downcast_ref::<VideoCommand>();
        match payload {
            Some(VideoCommand::Load { source, .. }) if !source.leased_from(&shared.budget) => {
                return Err(WriteRefusal::WrongKind { expected: "a source leased from this renderer's video budget" });
            }
            Some(VideoCommand::Attach { source, .. }) if !source.leased_from(&shared.budget) => {
                return Err(WriteRefusal::WrongKind { expected: "a reader source reserved from this renderer's video budget" });
            }
            _ => {}
        }
        // An attach does not use the decode worker.
        let legacy = !matches!(payload, Some(VideoCommand::Attach { .. }));
        let entry = shared.sessions.get(session).ok_or(WriteRefusal::NotRunning)?;
        // The command addresses the running generation. One on its way is
        // not there yet; one that is neither running nor coming never will
        // be, and says so rather than `Busy` forever.
        if entry.active.as_ref().map(|active| active.plan.generation) != Some(generation.0) {
            let coming = entry.pending.as_ref().is_some_and(|pending| pending.plan.generation == generation.0)
                || entry.staged.as_ref().is_some_and(|staged| staged.plan.generation == generation.0);
            return Err(if coming { WriteRefusal::Busy } else { WriteRefusal::NotRunning });
        }
        let node = makepad_flow::live::plan::qualified(&endpoint.addr.node);
        let continuity = entry.video_of(generation, &node).ok_or(WriteRefusal::UnknownEndpoint)?;
        // The worker is started by the renderer once a video unit runs; a
        // command before that, or after a loss, waits.
        if legacy && (shared.video.is_none() || shared.video_lost) {
            return Err(WriteRefusal::Busy);
        }
        // Everything queued for this identity goes first, in order.
        if legacy && shared.outbox.iter().any(|queued| queued.source_id() == continuity) {
            return Err(WriteRefusal::Busy);
        }
        // One command outstanding per identity: the application keeps its
        // newest intent and asks again once this one is acknowledged.
        if entry.sources.get(&continuity).is_some_and(|host| host.pending.is_some()) {
            return Err(WriteRefusal::Busy);
        }
        Ok(continuity)
    }
}
