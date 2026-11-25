//! The drawing-thread half of the frame owner.
//!
//! Two calls drive it, and neither is a widget's visibility:
//!
//! - [`FrameRenderer::tick`], once per UI frame or timer tick, outside
//!   drawing. It never blocks. Under one per-tick work quota it takes
//!   finished geometry from the worker's bounded result lane and installs
//!   it, and parses documents (the one part that needs the UI's VM); it
//!   swaps a generation in when *all* of its units are ready, advances the
//!   effect clocks, and drops a few retired units, each giving its charge
//!   back only then. It works through pending
//!   installs whether or not anything is shown, so the live host's
//!   acknowledgements never wait on a view.
//! - [`FrameRenderer::render`], while a pass is being drawn, before the
//!   widgets that show the pictures. It encodes the units of every session
//!   something is asking for, producers first, at the plan's size in
//!   physical pixels, and chains the pass spans of all encoded units into
//!   one total order with pass parents (children execute first), the way
//!   the effect library's own stage chain does. A producer read by several
//!   consumers is therefore ahead of all of them, and execution order never
//!   depends on pass ids.
//!
//! A picture reaches a widget through the shared `FrameSource` trait of
//! `makepad_live_frame`, which this renderer implements: `bind`
//! validates a declared frame output, `read` hands out the current texture
//! and is the demand that keeps the session drawing, `hold` keeps it
//! drawing for a sink that is not a view. Numbers (opacity, frames per
//! second) stay with the live host's endpoints and probes.

use crate::decode::worker_loop;
use crate::mosh::{MoshDials, MoshUnit};
use crate::plan::{FramePlan, TexRef, UnitControls, UnitKind};
use crate::nodes::OWNER;
use crate::nv12_pass::Surface;
use crate::reader_transport::ReaderClock;
use crate::runtime::{stat_value, Active, Charge, HeldCandidate, Pending, ReaderSlot, Session, Shared, Slot, Unit, UnitView, VideoUnit, VideoWorker};
use crate::source::{ControlSnapshot, ReaderTransportState, ReaderVideoSourceIdentity, ReaderVideoState, SourceId, VideoSource, WorkerCommand, WorkerResult};
use makepad_stage_asset_stream::{VideoBudget, FRAME_RING, MAX_VIDEO_SOURCES};
use makepad_datamosh::Datamosh;
use makepad_flow::live::Endpoint;
use makepad_stage_asset_stream::UploadReturn;
use makepad_flow::document::ident::Generation;
use makepad_flow::live::SessionKey;
use makepad_live_frame::{FrameBindError, FrameBinding, FrameDemand, FrameProviderId, FrameRead, FrameSource};
use makepad_stage_vj_fx::effects::engines::Engine;
use makepad_stage_vj_fx::effects::expr::USER_SLOTS;
use makepad_stage_vj_fx::effects::gradient_wipe::WipeImage;
use makepad_stage_vj_fx::effects::prepare::{prebuild, Prebuilt};
use makepad_stage_vj_fx::effects::text_feed::{TextFeed, TextOverride};
use makepad_stage_vj_fx::effects::view::VjFxView;
use makepad_stage_vj_fx::effects::view_gizmo::{GizmoKind, ViewOverride};
use makepad_stage_vj_fx::effects::{admit, seed};
use makepad_widgets::makepad_platform::thread::{TaskHandle, ThreadOptions};
use makepad_widgets::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::Arc;

/// Frames a session keeps drawing after the last view asked for a texture.
const DEMAND_FRAMES: u64 = 2;
/// Seconds a session goes without demand (its page hidden, no output
/// holding it) before its effects give their GPU storage back.
const RELEASE_AFTER: f64 = 1.0;
/// Slack when a parsed document's targets are compared with what the text
/// promised, for float rounding only.
const FRAMES_EPSILON: f32 = 0.01;
/// Commands the decode worker's lane holds: opens, closes, controls and
/// returned buffers of every source.
const VIDEO_COMMAND_LANE: usize = MAX_VIDEO_SOURCES * (FRAME_RING + 4);
/// Results waiting for the drawing thread: at most a ring of frames per
/// source plus its lifecycle answers.
const VIDEO_RESULT_LANE: usize = MAX_VIDEO_SOURCES * (FRAME_RING + 4);
/// Results taken per tick, whatever they are, so lifecycle answers never
/// wait behind frames; uploads have their own quota inside this.
const VIDEO_RESULTS_PER_TICK: usize = VIDEO_RESULT_LANE;

struct Job {
    id: u64,
    session: SessionKey,
    generation: u64,
    unit: usize,
    engine: Engine,
}

struct Done {
    id: u64,
    session: SessionKey,
    generation: u64,
    unit: usize,
    /// `Err` when the engine's build panicked.
    prebuilt: Result<Prebuilt, String>,
}

/// The one long-lived geometry worker: made by the app's thread spawner the
/// first time a unit needs building, fed over a bounded lane, answering over
/// a bounded lane. The worker may wait on either; this thread never does.
struct Worker {
    jobs: SyncSender<Job>,
    done: Receiver<Done>,
    handle: TaskHandle<()>,
}

/// What a binding of this renderer names: one declared frame output of one
/// life of one instance.
struct BoundOutput {
    instance: String,
    incarnation: u64,
    /// `node.port`, qualified.
    output: String,
}

/// Demand held by a sink that is not drawn; released when it is dropped.
struct Lease {
    shared: Rc<RefCell<Shared>>,
    instance: String,
    incarnation: u64,
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(mut shared) = self.shared.try_borrow_mut() {
            for (key, session) in shared.sessions.iter_mut() {
                if key.instance.0 == self.instance && key.incarnation == self.incarnation {
                    session.holds = session.holds.saturating_sub(1);
                }
            }
        }
    }
}

/// Why a pending generation is rejected, which decides how the live host's
/// automatic retry of the same revision ends (see `runtime.rs`).
enum Reject {
    /// The document's own fault, by content key: it is never brought up
    /// again, in any session.
    Document(String),
    /// Capacity. The size that did not fit is known now; the next `stage`
    /// reserves it and answers `Busy` or `Refused` as the budget is then.
    Capacity,
    /// The machinery's fault: this revision's automatic retry is refused
    /// once, and a new apply tries again.
    Machinery,
}

struct Local {
    provider: FrameProviderId,
    worker: Option<Worker>,
    /// A worker that was lost and whose thread has not finished yet. No
    /// replacement is started while it is there: whatever it still holds
    /// is gone before anything new is built.
    dying: Option<TaskHandle<()>>,
    black: Option<Texture>,
    frame: u64,
    last_tick: Option<f64>,
}

#[derive(Clone)]
pub struct FrameRenderer {
    shared: Rc<RefCell<Shared>>,
    local: Rc<RefCell<Local>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTick {
    /// Something shown is animating: ask for another frame.
    pub wants_frame: bool,
    /// A generation is being installed, or units are waiting to be dropped:
    /// keep ticking even if nothing shows.
    pub busy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderRefusal {
    /// `render` encodes child passes; it needs a pass being drawn.
    NotInsidePass,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameStatus {
    pub generation: Option<u64>,
    /// Units of the running generation.
    pub units: usize,
    /// `(ready, total)` of a generation being installed.
    pub pending: Option<(usize, usize)>,
    /// Physical pixels.
    pub size: Option<(u32, u32)>,
    pub fps: f32,
    pub ms: f32,
    /// Why the last generation was not installed, until one is.
    pub error: Option<String>,
    /// Charged across every session: units, render-target bytes, geometry
    /// bytes; and how many units wait to be dropped.
    pub charged_units: usize,
    pub charged_target_bytes: u64,
    pub charged_geometry_bytes: u64,
    pub retiring: usize,
    /// `FileVideo` units of the running generation.
    pub videos: usize,
    /// Open file videos and their frame memory, across every session.
    pub video_sources: usize,
    pub video_frame_bytes: usize,
}

/// A bundled preset as a source grid lists it. Plain data, made without a VM:
/// build the list on any thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveEffect {
    pub name: String,
    pub title: String,
    pub engine: String,
    /// Whether the live frame path takes it: every rule applied to a
    /// source (engine, simulation fields, a per-frame script, stage kinds
    /// and count), read from its text.
    pub admitted: bool,
    /// Why not, to show beside a disabled entry.
    pub reason: Option<String>,
}

/// The newest life of the instance, with its incarnation.
fn session_of<'a>(shared: &'a mut Shared, instance: &str) -> Option<(u64, &'a mut Session)> {
    shared
        .sessions
        .iter_mut()
        .filter(|(key, _)| key.instance.0 == instance)
        .max_by_key(|(key, _)| key.incarnation)
        .map(|(key, session)| (key.incarnation, session))
}

/// The session a binding was made for; `None` once that life is over.
fn bound_session<'a>(shared: &'a mut Shared, bound: &BoundOutput) -> Option<&'a mut Session> {
    shared
        .sessions
        .iter_mut()
        .find(|(key, _)| key.instance.0 == bound.instance && key.incarnation == bound.incarnation)
        .map(|(_, session)| session)
}

/// Follow transition bypasses for both graph consumers and external views.
/// Each alias points to an earlier producer, so even nested transitions
/// take at most the bounded plan's unit count. Endpoint pictures bypass
/// the preset entirely, including any post stages it declares.
fn resolved_output(plan: &FramePlan, mut output: TexRef) -> TexRef {
    for _ in 0..plan.units.len() {
        let TexRef::Unit(index) = output else { break };
        let unit = &plan.units[index as usize];
        let UnitControls::Transition { mix, enabled, premix, .. } = &unit.controls else { break };
        let amount = plan.bank.get(*mix);
        // The datamosh follows the fader at its own pace and lands by
        // itself: at the ends it still runs (passing the deck through once
        // landed), so a cut is never cut short.
        if matches!(unit.kind, UnitKind::Datamosh) && plan.bank.get(*enabled) >= 0.5 {
            break;
        }
        output = if amount <= 0.0 {
            unit.inputs[0]
        } else if amount >= 1.0 {
            unit.inputs[1]
        } else if plan.bank.get(*enabled) < 0.5 {
            *premix
        } else {
            break;
        };
    }
    output
}

/// A cold transition still renders offscreen, but its consumers see the
/// already-running dissolve until the GPU has painted the effect whole.
fn available_output(active: &Active, mut output: TexRef) -> TexRef {
    for _ in 0..active.plan.units.len() {
        output = resolved_output(&active.plan, output);
        let TexRef::Unit(index) = output else { break };
        let UnitControls::Transition { premix, .. } = &active.plan.units[index as usize].controls else { break };
        if active.units[index as usize].as_ref().is_some_and(|unit| unit.transition_ready) {
            break;
        }
        output = *premix;
    }
    output
}

/// Whether an empty result lane means the worker is gone: its lane is
/// disconnected, or its thread finished before the lane was read, so no
/// result can still arrive. A build that is merely slow is neither.
fn lane_lost(error: &TryRecvError, thread_finished: bool) -> bool {
    matches!(error, TryRecvError::Disconnected) || thread_finished
}

impl FrameRenderer {
    pub(crate) fn new(shared: Rc<RefCell<Shared>>) -> Self {
        let local = Local { provider: FrameProviderId::default(), worker: None, dying: None, black: None, frame: 0, last_tick: None };
        Self { shared, local: Rc::new(RefCell::new(local)) }
    }

    /// A console's text source override for the effect `node` of
    /// `instance` runs (a VJ deck's TEXT row): every generation's view of
    /// that node takes it from the next tick, and a document that shows no
    /// text ignores it. `None` lets the document speak.
    pub fn set_text_override(&self, instance: &str, node: &str, over: Option<TextOverride>) {
        let mut shared = self.shared.borrow_mut();
        let key = (instance.to_string(), node.to_string());
        match over {
            Some(over) => { shared.text_overrides.insert(key, over); }
            None => { shared.text_overrides.remove(&key); }
        }
    }

    /// A console's font for the kinetic letters of the effect `node` of
    /// `instance` runs (a VJ deck's font picker): a font file every
    /// generation's view of that node takes from the next tick; an effect
    /// without kinetic letters ignores it. `None` returns the kit's own.
    pub fn set_font_override(&self, instance: &str, node: &str, font: Option<std::path::PathBuf>) {
        let mut shared = self.shared.borrow_mut();
        let key = (instance.to_string(), node.to_string());
        match font {
            Some(font) => { shared.font_overrides.insert(key, font); }
            None => { shared.font_overrides.remove(&key); }
        }
    }

    /// A console's view of the effect `node` of `instance` runs (a VJ
    /// deck's gizmo): the scene turned and panned (`over`) and the host
    /// zoom (`zoom`, 0.5..2, 1 = stock). Every generation's view of that
    /// node takes it from the next tick; a document without a camera reads
    /// the roll and the pan in its plane (`VjFxView::is_2d`). The identity
    /// view at zoom 1 drops the entry.
    pub fn set_view_override(&self, instance: &str, node: &str, over: ViewOverride, zoom: f32) {
        let mut shared = self.shared.borrow_mut();
        let key = (instance.to_string(), node.to_string());
        if over.is_identity() && (zoom - 1.0).abs() <= 1e-6 {
            shared.view_overrides.remove(&key);
        } else {
            shared.view_overrides.insert(key, (over, zoom));
        }
    }

    /// The hover over a VJ deck's monitor as the effect node `node` of
    /// `instance` sees it: a place on the picture in uv (0..1, top left), or
    /// `None` when the pointer is elsewhere. Kept by the renderer for the
    /// instance, so a new generation of the node runs with it too; the view
    /// takes it once a frame ([`VjFxView::set_pointer`]).
    pub fn set_pointer(&self, instance: &str, node: &str, at: Option<[f32; 2]>) {
        let mut shared = self.shared.borrow_mut();
        let key = (instance.to_string(), node.to_string());
        match at {
            Some(at) => { shared.pointers.insert(key, at); }
            None => { shared.pointers.remove(&key); }
        }
    }

    /// The gradient wipe the effect node `node` of `instance` reads (Grid
    /// Shift's GRADIENT drive, a transition with a `wipe:` line), or `None`
    /// for the built-in sweep. Kept by the
    /// renderer for the instance; the same `Arc` every tick costs a pointer
    /// compare in the view.
    pub fn set_wipe(&self, instance: &str, node: &str, wipe: Option<Arc<WipeImage>>) {
        let mut shared = self.shared.borrow_mut();
        let key = (instance.to_string(), node.to_string());
        match wipe {
            Some(wipe) => { shared.wipes.insert(key, wipe); }
            None => { shared.wipes.remove(&key); }
        }
    }

    /// The console's text channels (the lyrics and titles of the music
    /// decks): every effect that shows text reads them from the next tick.
    /// A channel whose lines did not change keeps its revision, so handing
    /// the same feed again costs nothing downstream.
    pub fn set_text_feed(&self, feed: &TextFeed) {
        self.shared.borrow_mut().text_feed.adopt(feed);
    }

    /// The beat the text effect `node` of `instance` runs on (karaoke
    /// tempo): `Some((beat, bpm, at))`, a music deck's grid beat read at app
    /// time `at`, carried forward at `bpm`; spliced in by whole bars so the
    /// effect's beat never runs backwards. `None` gives it its own clock.
    pub fn set_beat_override(&self, instance: &str, node: &str, beat: Option<(f64, f64, f64)>) {
        let mut shared = self.shared.borrow_mut();
        let key = (instance.to_string(), node.to_string());
        match beat {
            Some(beat) => {
                shared.beat_overrides.insert(key, beat);
            }
            None => {
                shared.beat_overrides.remove(&key);
            }
        }
    }

    /// The colours the effect `node` of `instance` draws with, in the
    /// document's order bg, a, b, c (a channel's effect palette, resolved):
    /// every generation's view of that node takes them from the next tick.
    /// `None` lets the document's own palette speak.
    pub fn set_color_override(&self, instance: &str, node: &str, colors: Option<[Vec4f; 4]>) {
        let mut shared = self.shared.borrow_mut();
        let key = (instance.to_string(), node.to_string());
        match colors {
            Some(colors) => {
                shared.color_overrides.insert(key, colors);
            }
            None => {
                shared.color_overrides.remove(&key);
            }
        }
    }

    /// The effect `node` of `instance` runs now, by preset name, and its
    /// document's own four colours (bg, a, b, c). `None` while the node
    /// runs nothing built.
    pub fn effect_colors(&self, instance: &str, node: &str) -> Option<(String, [Vec4f; 4])> {
        let shared = self.shared.borrow();
        shared.sessions.iter().filter(|(key, _)| key.instance.0 == instance).find_map(|(_, session)| {
            let active = session.active.as_ref()?;
            active.plan.units.iter().zip(active.units.iter()).find_map(|(spec, unit)| {
                if spec.node != node {
                    return None;
                }
                let (UnitKind::Fx { effect }, Some(UnitView::Effect(view))) = (&spec.kind, unit.as_ref().map(|unit| &unit.view)) else { return None };
                Some((effect.clone(), view.document_palette()?))
            })
        })
    }

    /// The effect `node` of `instance` runs now, by preset name, and the
    /// names of its dials in its list's order (`VjFxView::dials`): what the
    /// card's knobs drive, the kit's for a kinetic document. `None` while
    /// the node runs no loaded effect (nothing chosen, the unit still
    /// building, the datamosh engine).
    pub fn effect_dials(&self, instance: &str, node: &str) -> Option<(String, Vec<String>)> {
        let shared = self.shared.borrow();
        shared.sessions.iter().filter(|(key, _)| key.instance.0 == instance).find_map(|(_, session)| {
            let active = session.active.as_ref()?;
            active.plan.units.iter().zip(active.units.iter()).find_map(|(spec, unit)| match (&spec.kind, unit.as_ref().map(|unit| &unit.view)) {
                (UnitKind::Fx { effect }, Some(UnitView::Effect(view))) if spec.node == node && view.has_effect() => {
                    Some((effect.clone(), view.dials().iter().map(|dial| dial.label.clone()).collect()))
                }
                _ => None,
            })
        })
    }

    /// What the effect `node` of `instance` runs now says about itself
    /// beyond its picture (`VjFxView::host_note`: the depth cloud's missing
    /// model, say). `None` while the node runs nothing built, or an effect
    /// with nothing to say.
    pub fn effect_note(&self, instance: &str, node: &str) -> Option<String> {
        let shared = self.shared.borrow();
        shared.sessions.iter().filter(|(key, _)| key.instance.0 == instance).find_map(|(_, session)| {
            let active = session.active.as_ref()?;
            active.plan.units.iter().zip(active.units.iter()).find_map(|(spec, unit)| match (&spec.kind, unit.as_ref().map(|unit| &unit.view)) {
                (UnitKind::Fx { .. }, Some(UnitView::Effect(view))) if spec.node == node => view.host_note().map(str::to_string),
                _ => None,
            })
        })
    }

    /// Whether a palette reads the picture of the video `node` of
    /// `instance` (TEXTURE). Only a wanted picture is read.
    pub fn want_picture_colors(&self, instance: &str, node: &str, wanted: bool) {
        let mut shared = self.shared.borrow_mut();
        let key = (instance.to_string(), node.to_string());
        if wanted {
            shared.picture_wants.insert(key);
        } else {
            shared.picture_wants.remove(&key);
        }
    }

    /// The four dominant colours of the picture the video `node` of
    /// `instance` shows (bg, a, b, c), as read last; `None` while it shows
    /// nothing lit, or nobody wanted it read.
    pub fn picture_colors(&self, instance: &str, node: &str) -> Option<[Vec4f; 4]> {
        let shared = self.shared.borrow();
        shared.sessions.iter().filter(|(key, _)| key.instance.0 == instance).find_map(|(_, session)| {
            let active = session.active.as_ref()?;
            active.plan.units.iter().zip(active.units.iter()).find_map(|(spec, unit)| match unit.as_ref().map(|unit| &unit.view) {
                Some(UnitView::Video(video)) if spec.node == node => video.picture.palette().map(|palette| palette.0),
                _ => None,
            })
        })
    }

    /// The effect `node` of `instance` runs now and the gizmo a deck shows
    /// over it (`VjFxView::gizmo`): the camera's when it renders through a
    /// camera, the flat one when the flat view moves its frame, so a view
    /// override moves its picture. `None` while the node runs nothing
    /// built, or a document neither reaches.
    pub fn view_effect(&self, instance: &str, node: &str) -> Option<(String, GizmoKind)> {
        let shared = self.shared.borrow();
        shared.sessions.iter().filter(|(key, _)| key.instance.0 == instance).find_map(|(_, session)| {
            let active = session.active.as_ref()?;
            active.plan.units.iter().zip(active.units.iter()).find_map(|(spec, unit)| match (&spec.kind, unit.as_ref().map(|unit| &unit.view)) {
                (UnitKind::Fx { effect }, Some(UnitView::Effect(view))) if spec.node == node => view.gizmo().map(|kind| (effect.clone(), kind)),
                _ => None,
            })
        })
    }

    /// Every bundled preset, with whether the live path takes it and why
    /// not. Transition presets are left out: they are what a `LayerMix` is
    /// made of, not a source. No `Cx`, no VM, nothing of the renderer: call
    /// it on a worker.
    pub fn effects() -> Vec<LiveEffect> {
        // The livecoded documents first (newest work on top), then the
        // bundled ones a livecoded document of the same name does not
        // stand in for.
        let live = seed::live_documents();
        let entry = |name: &str, source: &str, live: bool| {
            let facts = admit::scan(source);
            let reason = facts.refusal();
            let title = seed::preset_title(name, source);
            LiveEffect {
                name: name.to_string(),
                title: if live { format!("{title} · live") } else { title },
                engine: facts.engine.unwrap_or_default(),
                admitted: reason.is_none(),
                reason,
            }
        };
        let mut out: Vec<LiveEffect> = live.iter().map(|(name, source)| entry(name, source, true)).collect();
        out.extend(
            seed::bundled_presets()
                .iter()
                .filter(|(name, _)| !seed::is_transition_preset(name) && !live.iter().any(|(held, _)| held == name))
                .map(|(name, source)| entry(name, source, false)),
        );
        out
    }

    /// Bundled crossfade presets in their library order, with the same
    /// admission checks the plan applies before replacing a running graph.
    /// Like `effects`, this needs no renderer or VM and may run on a worker.
    pub fn transitions() -> Vec<LiveEffect> {
        let mut presets: Vec<_> = seed::bundled_presets()
            .iter()
            .filter(|(name, _)| seed::is_transition_preset(name))
            .map(|(name, source)| {
                let facts = admit::scan(source);
                let reason = facts.refusal();
                LiveEffect {
                    name: name.to_string(),
                    title: seed::preset_title(name, source),
                    engine: facts.engine.unwrap_or_default(),
                    admitted: reason.is_none(),
                    reason,
                }
            })
            .collect();
        presets.sort_by_key(|preset| seed::transition_rank(&preset.name));
        presets
    }

    pub fn status(&self, instance: &str) -> Option<FrameStatus> {
        let mut shared = self.shared.borrow_mut();
        let (used, retiring) = (shared.used, shared.leaving.len() + shared.retiring.len());
        let (video_sources, video_frame_bytes) = (shared.budget.used_sources(), shared.budget.used_bytes());
        let (_, session) = session_of(&mut shared, instance)?;
        Some(FrameStatus {
            generation: session.active.as_ref().map(|active| active.plan.generation),
            units: session.active.as_ref().map_or(0, |active| active.units.len()),
            pending: session.pending.as_ref().map(|pending| {
                (pending.slots.iter().filter(|slot| matches!(slot, Slot::Ready(_) | Slot::Reuse(_))).count(), pending.slots.len())
            }),
            size: session.active.as_ref().map(|active| active.plan.size),
            fps: session.fps,
            ms: session.ms,
            error: session.error.clone(),
            charged_units: used.units,
            charged_target_bytes: used.target_bytes,
            charged_geometry_bytes: used.geometry_bytes,
            retiring,
            videos: session.active.as_ref().map_or(0, |active| active.videos.len()),
            video_sources,
            video_frame_bytes,
        })
    }

    /// The budget a file video source is leased from before it is handed
    /// to a `FileVideo`'s `source` endpoint.
    pub fn video_budget(&self) -> Arc<VideoBudget> {
        self.shared.borrow().budget.clone()
    }

    /// The reader sources of the `FileVideo` whose `source` endpoint this
    /// is, in the running generation `generation` of `session`.
    pub fn reader_video(&self, session: &SessionKey, generation: Generation, endpoint: &Endpoint) -> Option<ReaderVideoState> {
        if endpoint.owner != OWNER || endpoint.addr.param != "source" {
            return None;
        }
        let shared = self.shared.borrow();
        let entry = shared.sessions.get(session)?;
        let active = entry.active.as_ref().filter(|active| active.plan.generation == generation.0)?;
        let node = makepad_flow::live::plan::qualified(&endpoint.addr.node);
        let id = entry.video_of(generation, &node)?;
        let index = active.videos.iter().find(|(_, held)| *held == id)?.0;
        let video = active.units[index].as_ref()?.view.video()?;
        let reader = &video.reader;
        Some(ReaderVideoState {
            active: reader.active.as_ref().map(|slot| slot.attach),
            candidate: reader.candidate.as_ref().map(|slot| slot.attach),
            active_source: reader.active.as_ref().map(held_identity),
            candidate_source: reader.candidate.as_ref().map(held_identity),
            retiring: shared.reader_leaving.iter().filter(|(held, _)| *held == id).count()
                + shared.reader_retiring.iter().filter(|(held, ..)| *held == id).count()
                + shared.legacy_retiring.contains(&id) as usize,
            wanted: reader.wanted(),
            shown: reader.active.as_ref().and_then(|slot| slot.surface.as_ref()).and_then(Surface::painted),
        })
    }

    /// The owner transport of the `FileVideo` whose `transport` endpoint
    /// this is: its ACTIVE reader source's clock, seeded when that source
    /// was adopted. `None` without an active reader source. Qualified by the
    /// exact session, running generation and endpoint, as commands are.
    pub fn reader_transport(&self, session: &SessionKey, generation: Generation, endpoint: &Endpoint) -> Option<ReaderTransportState> {
        if endpoint.owner != OWNER || endpoint.addr.param != "transport" {
            return None;
        }
        let shared = self.shared.borrow();
        let entry = shared.sessions.get(session)?;
        let active = entry.active.as_ref().filter(|active| active.plan.generation == generation.0)?;
        let node = makepad_flow::live::plan::qualified(&endpoint.addr.node);
        let id = entry.video_of(generation, &node)?;
        let index = active.videos.iter().find(|(_, held)| *held == id)?.0;
        let video = active.units[index].as_ref()?.view.video()?;
        let held = video.reader.active.as_ref().map(held_identity)?;
        video.reader.clock().filter(|clock| clock.source() == held).map(ReaderClock::state)
    }

    /// An upload buffer to give back to the reader that made it
    /// (`AvReader::return_upload`). Take them every pump, also after the
    /// source closed: each holds an upload permit of its source.
    pub fn take_upload_return(&self) -> Option<UploadReturn> {
        self.shared.borrow_mut().returns.pop_front()
    }

    /// Whether nothing of this owner remains that a quit would lose:
    /// no session, nothing charged (no unit installed, reserved, leaving,
    /// retiring, orphaned or retired on the worker), nothing queued for the
    /// worker, and no video source leased (a lease is held by the decoder,
    /// by every frame on a lane or held as a candidate, and by every unit
    /// texture; it is released with the last of them, so zero leased means
    /// every file and frame is gone). Never blocks or joins: the decode
    /// worker's thread may still be up, idle, and the answer becomes true
    /// on the tick after it has let go. The application keeps ticking until
    /// this says so, after it has stopped every session.
    pub fn is_drained(&self) -> bool {
        let shared = self.shared.borrow();
        shared.sessions.is_empty()
            && shared.used == Charge::default()
            && shared.leaving.is_empty()
            && shared.retiring.is_empty()
            && shared.orphans.is_empty()
            && shared.retired.is_empty()
            && shared.outbox.is_empty()
            && shared.reader_leaving.is_empty()
            && shared.reader_retiring.is_empty()
            && shared.legacy_retiring.is_empty()
            && shared.returns.is_empty()
            && shared.stranded.is_empty()
            && shared.budget.used_sources() == 0
            && shared.budget.used_bytes() == 0
    }

    /// Whether anything shown is animating. For a widget that schedules its
    /// own next frame.
    pub fn wants_frame(&self) -> bool {
        let frame = self.local.borrow().frame;
        self.shared.borrow().sessions.values().any(|session| demanded(session, frame))
    }

    /// The worker, started through the app's thread spawner on first need.
    /// `Ok(None)` while a lost worker's thread is still finishing: the unit
    /// waits, parsed, and asks again next tick.
    fn worker<'a>(local: &'a mut Local, cx: &mut Cx, lane: usize) -> Result<Option<&'a Worker>, String> {
        if let Some(handle) = &local.dying {
            if !handle.is_finished() {
                return Ok(None);
            }
        }
        local.dying = None;
        if local.worker.is_none() {
            let lane = lane.max(1);
            let (jobs, queue) = sync_channel::<Job>(lane);
            let (results, done) = sync_channel::<Done>(lane);
            let options = ThreadOptions { name: Some("stage-vj-prepare".into()), ..Default::default() };
            let handle = cx
                .thread_spawner()
                .spawn_worker(options, move || {
                    while let Ok(Job { id, session, generation, unit, engine }) = queue.recv() {
                        // A build that panics costs that one unit, not the lane.
                        let prebuilt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| prebuild(engine)))
                            .map_err(|_| "the effect's geometry build panicked".to_string());
                        // Waiting for room in the result lane is this
                        // thread's to do; the drawing thread only polls.
                        if results.send(Done { id, session, generation, unit, prebuilt }).is_err() {
                            return;
                        }
                    }
                })
                .map_err(|error| format!("the geometry worker could not be started: {error:?}"))?;
            local.worker = Some(Worker { jobs, done, handle });
        }
        Ok(local.worker.as_ref())
    }

    /// The worker is gone, however that was noticed (its thread finished,
    /// either lane disconnected): one path for all of it. Its lanes are
    /// dropped, so nothing it still sends can be read; its handle is kept
    /// until the thread has finished; and every build that was in flight,
    /// of every session and every orphan, is resolved now, because no result
    /// will ever come for it.
    fn lose_worker(local: &mut Local, shared: &mut Shared) {
        if let Some(Worker { handle, .. }) = local.worker.take() {
            local.dying = Some(handle);
        }
        lose_builds(shared);
    }

    pub fn tick(&self, cx: &mut Cx, now: f64) -> FrameTick {
        // The platform time of this tick, paired at its start with a native
        // instant (none on wasm) for mapping beat samples.
        let instant = native_instant();
        let mut local = self.local.borrow_mut();
        let mut shared = self.shared.borrow_mut();
        let limits = shared.limits;
        let dt = local.last_tick.replace(now).map_or(0.0, |last| (now - last).clamp(0.0, 0.1));
        if local.black.is_none() {
            local.black = Some(Texture::new_with_format(cx, TextureFormat::VecBGRAu8_32 {
                width: 2, height: 2, data: Some(vec![0xff00_0000; 4]), updated: TextureUpdated::Full,
            }));
        }
        // Parses and installs share one quota: the work this thread does per
        // tick to bring a generation up.
        let mut work = limits.installs_per_tick.max(1);

        // 1. Geometry the worker finished, a few per tick.
        // Drain completed builds before handling an exited worker. Each
        // unfinished build stays pending while its worker is alive.
        let mut worker_lost = false;
        while work > 0 {
            let Some(worker) = local.worker.as_ref() else { break };
            let finished = worker.handle.is_finished();
            let result = match worker.done.try_recv() {
                Ok(done) => done,
                Err(error) => {
                    worker_lost = lane_lost(&error, finished);
                    break;
                }
            };
            work -= 1;
            install_result(&mut shared, cx, result);
        }
        if worker_lost {
            Self::lose_worker(&mut local, &mut shared);
        }

        // 2. Move every pending generation forward.
        let keys: Vec<SessionKey> = shared.sessions.keys().cloned().collect();
        for key in keys {
            let mut failure: Option<(String, Reject)> = None;
            let mut send_lost = false;
            // Job ids come from the shared counter; it is read before the
            // session is borrowed and written back after.
            let mut next_job = shared.next_job;
            {
                let Some(session) = shared.sessions.get_mut(&key) else { continue };
                let Session { pending: Some(pending), active, .. } = session else { continue };
                let plan = pending.plan.clone();
                for index in 0..pending.slots.len() {
                    let spec = &plan.units[index];
                    if let Slot::Reuse(at) = pending.slots[index] {
                        // What it shares must still be there, and still be it.
                        let same = active.as_ref().is_some_and(|active| {
                            active.plan.size == plan.size
                                && active.plan.units.get(at).is_some_and(|old| old.key == spec.key)
                                && active.units.get(at).is_some_and(Option::is_some)
                        });
                        if !same {
                            failure = Some((format!("`{}`: the running unit it shares is gone", spec.node), Reject::Machinery));
                            break;
                        }
                        continue;
                    }
                    if matches!(spec.kind, UnitKind::Datamosh) {
                        // Nothing to parse or build: the engine allocates its
                        // own targets at its first render.
                        if let Slot::New { reserved } = pending.slots[index] {
                            let mosh = cx.with_vm(|vm| Datamosh::script_new_with_default(vm));
                            pending.slots[index] = Slot::Ready(Unit {
                                view: UnitView::Datamosh(Box::new(MoshUnit::new(mosh))), charge: reserved, rendered_frame: None,
                                transition_first_paint: None, transition_ready: false, transition_bypassed: false,
                            });
                        }
                        continue;
                    }
                    if matches!(spec.kind, UnitKind::Video) {
                        // Nothing to parse or build: the unit is its texture,
                        // filled by the decode worker once a file is loaded.
                        if let Slot::New { reserved } = pending.slots[index] {
                            let continuity = pending.videos.iter().find(|(unit, _)| *unit == index).map_or(0, |(_, continuity)| *continuity);
                            pending.slots[index] = Slot::Ready(Unit {
                                view: UnitView::Video(VideoUnit::new(continuity)), charge: reserved, rendered_frame: None,
                                transition_first_paint: None, transition_ready: false, transition_bypassed: false,
                            });
                        }
                        continue;
                    }
                    if let Slot::New { reserved } = pending.slots[index] {
                        if work == 0 {
                            continue;
                        }
                        work -= 1;
                        let Some(source) = spec.source() else {
                            failure = Some((format!("`{}`: its effect is not bundled", spec.node), Reject::Document(spec.content_key())));
                            break;
                        };
                        let name = format!("live/{}/{}", key.instance.0, spec.key);
                        match VjFxView::parse_for_live(cx, &name, &source) {
                            Ok(mut doc) => {
                                // The parsed document is the authority on
                                // what it allocates: it must fit what was
                                // reserved from the text, before anything is.
                                let needed = admit::doc_target_frames(&doc, plan.size, None);
                                if needed > spec.target_frames + FRAMES_EPSILON {
                                    let message = format!(
                                        "`{}`: its document needs {needed:.2} frames of render target and {:.2} were reserved from its text",
                                        spec.node, spec.target_frames
                                    );
                                    failure = Some((message, Reject::Document(spec.content_key())));
                                    break;
                                }
                                let fixed = admit::doc_fixed_bytes(&doc);
                                if fixed > spec.fixed_bytes {
                                    let message = format!(
                                        "`{}`: its document keeps {fixed} bytes of simulation state and {} were reserved from its text",
                                        spec.node, spec.fixed_bytes
                                    );
                                    failure = Some((message, Reject::Document(spec.content_key())));
                                    break;
                                }
                                let engine = VjFxView::take_engine(&mut doc);
                                pending.slots[index] = Slot::Parsed { doc, engine, reserved };
                            }
                            Err(message) => {
                                failure = Some((format!("`{}`: {message}", spec.node), Reject::Document(spec.content_key())));
                                break;
                            }
                        }
                    }
                    if matches!(pending.slots[index], Slot::Parsed { .. }) {
                        let worker = match Self::worker(&mut local, cx, limits.prepare_lane) {
                            Ok(Some(worker)) => worker,
                            // A lost worker is still finishing: wait, parsed.
                            Ok(None) => continue,
                            Err(message) => {
                                failure = Some((message, Reject::Machinery));
                                break;
                            }
                        };
                        let placeholder = Slot::Reuse(usize::MAX);
                        let Slot::Parsed { doc, engine, reserved } = std::mem::replace(&mut pending.slots[index], placeholder) else { unreachable!() };
                        let job_id = next_job;
                        next_job += 1;
                        let job = Job { id: job_id, session: key.clone(), generation: plan.generation, unit: index, engine };
                        pending.slots[index] = match worker.jobs.try_send(job) {
                            Ok(()) => Slot::Building { doc, reserved, job: job_id },
                            // The lane is full: the engine comes back and
                            // waits for the next tick. Nothing is dropped.
                            Err(TrySendError::Full(job)) => Slot::Parsed { doc, engine: job.engine, reserved },
                            // The worker is gone. This unit keeps its engine
                            // and can be built by the next worker; what was
                            // in flight, here and everywhere, cannot.
                            Err(TrySendError::Disconnected(job)) => {
                                send_lost = true;
                                Slot::Parsed { doc, engine: job.engine, reserved }
                            }
                        };
                        if send_lost {
                            break;
                        }
                    }
                }
            }
            shared.next_job = next_job;
            if send_lost {
                // Let the result lane drain on subsequent ticks before
                // declaring the worker lost: completed builds may still
                // be queued behind this tick's install quota.
                continue;
            }
            if let Some((message, kind)) = failure {
                reject(&mut shared, &key, message, kind);
                continue;
            }
            swap_when_whole(&mut shared, &key);
        }

        // 3. Clocks and controls of what runs. Wired controls first take
        // their producer's stat, so every read below sees the driven value.
        let Shared { sessions, text_overrides, font_overrides, view_overrides, color_overrides, picture_wants, text_feed, beat_overrides, beat_splices, pointers, wipes, .. } = &mut *shared;
        let now = Cx::time_now();
        for (key, session) in sessions.iter_mut() {
            if let Some(active) = session.active.as_ref() {
                for route in &active.plan.routes {
                    if let Some(value) = stat_value(session, active, &route.node, route.stat) {
                        route.apply(value, &active.plan.bank);
                    }
                }
            }
            let Some(active) = session.active.as_mut() else { continue };
            let plan = active.plan.clone();
            for (spec, unit) in plan.units.iter().zip(active.units.iter_mut()) {
                let Some(unit) = unit.as_mut() else { continue };
                if let (UnitView::Datamosh(mosh), UnitControls::Transition { dials, speed, mix, .. }) = (&mut unit.view, &spec.controls) {
                    // A dial left unset (below 0) takes the document's value.
                    let dial = |index: u16, default: f32| Some(plan.bank.get(index)).filter(|value| *value >= 0.0).unwrap_or(default);
                    mosh.set_dials(MoshDials {
                        drift: dial(dials[0], MoshDials::DRIFT),
                        amount: dial(dials[1], MoshDials::AMOUNT),
                        dirty: dial(dials[2], MoshDials::DIRTY),
                        speed: plan.bank.get(*speed),
                        mix: plan.bank.get(*mix),
                    });
                    continue;
                }
                // A video unit's controls go to the decode worker below; its
                // picture is read for a palette that asks.
                if let UnitView::Video(video) = &mut unit.view {
                    video.picture.want(picture_wants.contains(&(key.instance.0.clone(), spec.node.clone())));
                    continue;
                }
                let UnitView::Effect(view) = &mut unit.view else { continue };
                // The channel's palette for this node, resolved by the console.
                let colors = match spec.kind {
                    UnitKind::Fx { .. } => color_overrides.get(&(key.instance.0.clone(), spec.node.clone())).copied(),
                    _ => None,
                };
                if view.color_override() != colors {
                    view.set_color_override(colors);
                }
                match &spec.controls {
                    UnitControls::Fx { dials, speed, bpm, beat } => {
                        // The card's three knobs drive the first three dials
                        // of the effect's list, in its order; the fourth
                        // control is the host's lever, p3.
                        let dial = |index: u16| Some(plan.bank.get(index)).filter(|value| *value >= 0.0);
                        view.set_card_dials(&[dial(dials[0]), dial(dials[1]), dial(dials[2])], dial(dials[3]));
                        // Its BEAT control, on a kinetic kit's BEAT dial.
                        view.set_console_beat(dial(*beat));
                        view.set_speed_scale(plan.bank.get(*speed));
                        view.set_bpm(plan.bank.get(*bpm) as f64);
                        // Where a text document's words come from, as the
                        // console picked it for this node.
                        let over = text_overrides.get(&(key.instance.0.clone(), spec.node.clone()));
                        if view.text_override() != over {
                            view.set_text_override(over.cloned());
                        }
                        // The font its kinetic letters are set in, as the
                        // console picked it for this node.
                        let font = font_overrides.get(&(key.instance.0.clone(), spec.node.clone()));
                        if view.font_override() != font {
                            view.set_font_override(font.cloned());
                        }
                        // The console's channels, for an effect that shows text,
                        // and the music deck's beat for one that sings.
                        if view.shows_text() {
                            view.set_text_feed(text_feed);
                        }
                        let key_now = (key.instance.0.clone(), spec.node.clone());
                        let reading = beat_overrides.get(&key_now).map(|(beat, bpm, at)| (beat + (now - at).max(0.0) * bpm / 60.0, *bpm));
                        let last = view.beat_position();
                        if let Some((beat, bpm)) = beat_splices.entry(key_now).or_default().beat(reading, last) {
                            view.set_beat(beat, bpm);
                        }
                        // The deck gizmo's turn, pan and zoom of this node.
                        let (over, zoom) = view_overrides.get(&(key.instance.0.clone(), spec.node.clone())).copied().unwrap_or((ViewOverride::IDENTITY, 1.0));
                        view.set_view_override(Some(over));
                        view.set_zoom(zoom);
                        // The hover over the deck's monitor and the chosen
                        // gradient wipe, for the effects that read them (an
                        // effect that reads neither ignores both). The view
                        // takes the pointer's move between two calls, so this
                        // is its one call a frame step.
                        let node_key = (key.instance.0.clone(), spec.node.clone());
                        view.set_pointer(pointers.get(&node_key).copied());
                        view.set_wipe_image(wipes.get(&node_key).cloned());
                    }
                    UnitControls::Transition { dials, speed, bpm, mix, .. } => {
                        let dial = |index: u16| Some(plan.bank.get(index)).filter(|value| *value >= 0.0);
                        let amount = plan.bank.get(*mix).clamp(0.0, 1.0);
                        let lever = if view.wants_deck_inputs() { amount } else { 1.0 - (2.0 * amount - 1.0).abs() };
                        view.set_card_dials(&[dial(dials[0]), dial(dials[1]), dial(dials[2])], Some(lever));
                        view.set_speed_scale(plan.bank.get(*speed));
                        view.set_bpm(plan.bank.get(*bpm) as f64);
                        // The chosen gradient wipe, for a transition that
                        // crosses along one (a `wipe:` line); one that reads
                        // none ignores it.
                        view.set_wipe_image(wipes.get(&(key.instance.0.clone(), spec.node.clone())).cloned());
                    }
                    // A frame effect's document is generated (plan.rs,
                    // `effect_source`): it declares no dials and reads its
                    // amount from p0, so the amount goes there by slot.
                    UnitControls::Effect { amount } => {
                        let mut over = [None; USER_SLOTS];
                        over[0] = Some(plan.bank.get(*amount));
                        view.set_user_override(over);
                    }
                    UnitControls::Blend { opacity, key } => {
                        let opacity = opacity.map_or(1.0, |index| plan.bank.get(index));
                        // The key colour rides p0..p2 (`user.xyz`); an unstyled picture keys black.
                        let key = key.map(|key| key.map(|index| plan.bank.get(index).clamp(0.0, 1.0))).unwrap_or([0.0; 3]);
                        let mut over = [None; USER_SLOTS];
                        over[0] = Some(key[0]);
                        over[1] = Some(key[1]);
                        over[2] = Some(key[2]);
                        over[3] = Some(opacity.clamp(0.0, 1.0));
                        view.set_user_override(over);
                    }
                    UnitControls::Video { .. } => {}
                }
                view.tick_manual(cx, dt);
            }
        }

        // 3b. A mesh rebuilt every frame is charged as it grows.
        reconcile_geometry(&mut shared);

        // 4. Retirement: units waiting move into the bounded queue, and a
        //    few are dropped here, each giving its charge back as it goes.
        shared.settle_leaving();
        for _ in 0..limits.retires_per_tick.max(1) {
            let Some(mut unit) = shared.retiring.pop_front() else { break };
            let charge = unit.charge;
            // Its reader sources leave, whole (surface and inbox), through
            // the reader path.
            if let Some(video) = unit.view.video_mut() {
                let id = video.continuity;
                for slot in [video.reader.active.take(), video.reader.candidate.take()].into_iter().flatten() {
                    shared.reader_leaving.push((id, slot));
                }
            }
            // A video unit going away closes its file on the worker; its
            // charge stays until the worker has answered, so what the
            // worker still owns still counts. Its texture's buffer goes
            // back to the ring first.
            if let Some(video) = unit.view.video_mut() {
                let id = video.continuity;
                if let Some(HeldCandidate { sequence, source, buffer, .. }) = video.candidate.take() {
                    shared.queue(WorkerCommand::Recycle { id, sequence, source, buffer });
                }
                if let Some((sequence, source, buffer)) = clear_video(cx, video) {
                    shared.queue(WorkerCommand::Recycle { id, sequence, source, buffer });
                }
                if shared.video.is_some() {
                    shared.retired.insert(id, charge);
                    shared.queue(WorkerCommand::Close { id, sequence: None });
                    continue;
                }
            }
            drop(unit);
            shared.release(charge);
        }
        shared.settle_leaving();

        // 5. File video: the decode worker's results, the controls of every
        //    video unit, and the outbox.
        let frame = local.frame;
        release_undemanded(&mut shared, cx, now);
        let uploaded = tick_video(&mut shared, cx, now, frame);
        // 6. Reader sources: surfaces let go, settling, frames, paints.
        let (painted, converting) = tick_reader(&mut shared, cx, frame);
        // Reader owner clocks advance on every tick, legacy decoder or not;
        // one adopted in `tick_reader` just now ticks this tick.
        tick_reader_clocks(&mut shared, now, instant);
        FrameTick {
            // A new picture is a reason to draw even when every effect is
            // paused; so is a conversion waiting to be drawn.
            wants_frame: uploaded || painted || converting || shared.sessions.values().any(|session| demanded(session, frame)),
            busy: shared.sessions.values().any(|session| session.pending.is_some())
                || !shared.leaving.is_empty()
                || !shared.retiring.is_empty()
                || !shared.orphans.is_empty()
                || !shared.retired.is_empty()
                || !shared.outbox.is_empty()
                || converting
                || !shared.reader_leaving.is_empty()
                || !shared.reader_retiring.is_empty()
                || !shared.legacy_retiring.is_empty()
                || !shared.returns.is_empty(),
        }
    }

    pub fn render(&self, cx: &mut Cx2d) -> Result<(), RenderRefusal> {
        if !cx.inside_pass() {
            return Err(RenderRefusal::NotInsidePass);
        }
        let mut local = self.local.borrow_mut();
        local.frame += 1;
        let frame = local.frame;
        let Some(black) = local.black.clone() else { return Ok(()) };
        let mut shared = self.shared.borrow_mut();
        for session in shared.sessions.values_mut() {
            if !demanded(session, frame) {
                // Nothing reads it, but a reader candidate is adopted only
                // once its conversion painted: those are encoded anyway.
                if let Some(active) = session.active.as_mut() {
                    for unit in active.units.iter_mut().flatten() {
                        if let UnitView::Video(video) = &mut unit.view {
                            for slot in video.reader.active.iter_mut().chain(video.reader.candidate.iter_mut()) {
                                if let Some(surface) = slot.surface.as_mut() {
                                    surface.encode(cx);
                                }
                            }
                        }
                    }
                }
                continue;
            }
            let Some(active) = session.active.as_mut() else { continue };
            let started = Cx::monotonic_now();
            let plan = active.plan.clone();
            // Poll the previous submission before recording anything that
            // marks these passes dirty again. Readiness stays with a reused
            // unit, and resets only when its bindings are suspended.
            for (spec, unit) in plan.units.iter().zip(active.units.iter_mut()) {
                if !matches!(spec.controls, UnitControls::Transition { .. }) {
                    continue;
                }
                let Some(unit) = unit.as_mut().filter(|unit| !unit.transition_ready) else { continue };
                if let (Some(after), UnitView::Effect(view)) = (unit.transition_first_paint, &unit.view) {
                    unit.transition_ready = view.live_output_painted(cx, after);
                }
            }
            // Physical pixels: `render_live` divides by the pass's DPI factor.
            let pixels = dvec2(plan.size.0 as f64, plan.size.1 as f64);
            // Producers come first in the plan, so every input was drawn
            // (this frame) before the unit that reads it.
            let mut spans: Vec<(DrawPassId, DrawPassId)> = Vec::with_capacity(plan.units.len());
            for index in 0..plan.units.len() {
                // A bypassed transition's output is its input or plain
                // dissolve everywhere it is read, not a stale FX target.
                if resolved_output(&plan, TexRef::Unit(index as u16)) != TexRef::Unit(index as u16) {
                    if let Some(unit) = active.units[index].as_mut().filter(|unit| !unit.transition_bypassed) {
                        if let UnitView::Effect(view) = &mut unit.view {
                            view.clear_live_inputs(cx);
                        }
                        unit.transition_bypassed = true;
                        unit.transition_ready = false;
                        unit.transition_first_paint = None;
                        unit.rendered_frame = None;
                    }
                    continue;
                }
                let mut inputs = plan.units[index].inputs;
                if let UnitControls::Transition { premix, .. } = &plan.units[index].controls {
                    if active.units[index].as_ref().is_some_and(|unit| match &unit.view {
                        UnitView::Effect(view) => !view.wants_deck_inputs(),
                        UnitView::Video(_) | UnitView::Datamosh(_) => false,
                    }) {
                        inputs = [*premix, TexRef::Black];
                    }
                }
                let inputs = inputs.map(|input| available_output(active, input));
                let stamps = inputs.map(|input| match input {
                    TexRef::Black => None,
                    TexRef::Unit(at) => active.units[at as usize].as_ref().and_then(Unit::frame_stamp),
                });
                let input_stamp = stamps[0];
                let inputs = inputs.map(|input| match input {
                    TexRef::Black => Some(black.clone()),
                    TexRef::Unit(at) => active.units[at as usize].as_ref().and_then(|unit| unit.view.output_texture()).or(Some(black.clone())),
                });
                // A legacy video unit is its texture: nothing to encode. A
                // reader source's conversion is, ahead of every consumer.
                let Some(unit) = active.units[index].as_mut() else { continue };
                let view = match &mut unit.view {
                    UnitView::Effect(view) => view,
                    UnitView::Datamosh(mosh) => {
                        // Both decks, as they are this frame; the engine's
                        // output is valid as soon as its passes run.
                        let (Some(a), Some(b)) = (&inputs[0], &inputs[1]) else { continue };
                        unit.transition_bypassed = false;
                        mosh.render(cx, [a, b], stamps, (plan.size.0 as u32, plan.size.1 as u32));
                        unit.transition_ready = true;
                        unit.rendered_frame = Some(frame);
                        spans.extend(mosh.pass_span());
                        continue;
                    }
                    UnitView::Video(video) => {
                        for slot in video.reader.active.iter_mut().chain(video.reader.candidate.iter_mut()) {
                            if let Some(pass) = slot.surface.as_mut().and_then(|surface| surface.encode(cx)) {
                                spans.push((pass, pass));
                            }
                        }
                        continue;
                    }
                };
                unit.transition_bypassed = false;
                view.set_input_texture(0, inputs[0].clone());
                view.set_input_texture(1, inputs[1].clone());
                let rendered = view.render_live(cx, pixels).is_some();
                if rendered && matches!(plan.units[index].controls, UnitControls::Transition { .. }) {
                    unit.transition_first_paint.get_or_insert(cx.repaint_id());
                }
                let passes = view.live_passes();
                unit.rendered_frame = if !rendered { None }
                    else if passes.is_some() { view.live_submission_serial() }
                    else { input_stamp };
                spans.extend(passes);
            }
            // One total order over everything encoded: each unit's last pass
            // becomes a child of the next unit's first pass, and children
            // execute before their parent. The plan is topological, so every
            // consumer follows every producer it reads, however many
            // consumers a producer has, and no producer's parent is fought
            // over. Inside a unit the scene pass is already under its
            // chain's first pass. The last span keeps the parent
            // `make_child_pass` gave it: the pass being drawn.
            for pair in spans.windows(2) {
                let ((_, last), (first, _)) = (pair[0], pair[1]);
                cx.set_pass_parent(last, first);
            }
            let now = Cx::monotonic_now();
            let ms = ((now - started).max(0.0) * 1000.0) as f32;
            session.ms += (ms - session.ms) * 0.2;
            // Whole frames counted over a second: a readout that moved with
            // every frame would redraw the page around it every frame.
            session.fps_frames += 1;
            if now - session.fps_since >= 1.0 {
                if session.fps_since > 0.0 {
                    session.fps = (session.fps_frames as f64 / (now - session.fps_since)).round() as f32;
                }
                session.fps_since = now;
                session.fps_frames = 0;
            }
        }
        Ok(())
    }
}

impl FrameSource for FrameRenderer {
    /// Validate and name a declared frame output of the instance's running
    /// generation, or of the one being installed.
    fn bind(&self, instance: &str, node: &str, port: &str) -> Result<FrameBinding, FrameBindError> {
        let provider = self.local.borrow().provider.clone();
        let mut shared = self.shared.borrow_mut();
        let (incarnation, session) = session_of(&mut shared, instance).ok_or(FrameBindError::NoSession)?;
        let plan: &FramePlan = session
            .active
            .as_ref()
            .map(|active| &*active.plan)
            .or(session.pending.as_ref().map(|pending| &*pending.plan))
            .ok_or(FrameBindError::NoSession)?;
        let output = format!("{node}.{port}");
        if plan.outputs.contains_key(&output) {
            return Ok(FrameBinding::new(&provider, BoundOutput { instance: instance.to_string(), incarnation, output }));
        }
        let prefix = format!("{node}.");
        let known = plan.outputs.keys().any(|key| key.starts_with(&prefix))
            || plan.controls.keys().any(|key| key.starts_with(&prefix))
            || plan.stats.keys().any(|key| key.starts_with(&prefix));
        Err(if known { FrameBindError::NotAFrameOutput } else { FrameBindError::NoSuchNode })
    }

    /// The picture to draw now. Read it on every draw: reading is the demand
    /// that keeps the session rendering, and a stage chain may hand out a
    /// different texture every frame.
    fn read(&self, binding: &FrameBinding) -> FrameRead {
        let (provider, frame, black) = {
            let local = self.local.borrow();
            (local.provider.clone(), local.frame, local.black.clone())
        };
        let Some(bound) = binding.data::<BoundOutput>(&provider) else {
            return FrameRead::Invalid(FrameBindError::StaleBinding);
        };
        let mut shared = self.shared.borrow_mut();
        let Some(session) = bound_session(&mut shared, bound) else {
            return FrameRead::Invalid(FrameBindError::StaleBinding);
        };
        // Never zero: zero means nobody ever asked.
        session.last_demand = frame.max(1);
        session.last_demand_at = Cx::time_now();
        session.released = false;
        let Some(active) = session.active.as_ref() else { return FrameRead::Pending };
        let output = match active.plan.outputs.get(&bound.output) {
            // The node or the port left the graph with an edit.
            None => return FrameRead::Invalid(FrameBindError::NoSuchNode),
            Some(output) => available_output(active, *output),
        };
        let texture = match output {
            TexRef::Black => black,
            TexRef::Unit(index) => active.units.get(index as usize).and_then(Option::as_ref).and_then(|unit| unit.view.output_texture()),
        };
        texture.map_or(FrameRead::Pending, FrameRead::Ready)
    }

    fn frame_stamp(&self, binding: &FrameBinding) -> Option<u64> {
        let local = self.local.borrow();
        let bound = binding.data::<BoundOutput>(&local.provider)?;
        let shared = self.shared.borrow();
        let session = shared.sessions.iter().find_map(|(key, session)| {
            (key.instance.0 == bound.instance && key.incarnation == bound.incarnation).then_some(session)
        })?;
        let active = session.active.as_ref()?;
        match available_output(active, *active.plan.outputs.get(&bound.output)?) {
            TexRef::Black => None,
            TexRef::Unit(index) => active.units.get(index as usize)?.as_ref()?.frame_stamp(),
        }
    }

    fn hold(&self, binding: &FrameBinding) -> Result<FrameDemand, FrameBindError> {
        let provider = self.local.borrow().provider.clone();
        let bound = binding.data::<BoundOutput>(&provider).ok_or(FrameBindError::StaleBinding)?;
        let mut shared = self.shared.borrow_mut();
        let session = bound_session(&mut shared, bound).ok_or(FrameBindError::StaleBinding)?;
        session.holds += 1;
        Ok(FrameDemand::new(Lease { shared: self.shared.clone(), instance: bound.instance.clone(), incarnation: bound.incarnation }))
    }
}

/// The owner clock of every active reader source: the node's real controls
/// (a wire may drive them) and this tick's platform time. A numbered
/// discontinuity fences the active want at once. Independent of the legacy
/// decode worker, which a reader-only node never starts.
fn tick_reader_clocks(shared: &mut Shared, now: f64, instant: Option<std::time::Instant>) {
    for session in shared.sessions.values_mut() {
        let Some(active) = session.active.as_mut() else { continue };
        let plan = active.plan.clone();
        for (index, _) in &active.videos {
            let UnitControls::Video { play, speed, loop_in, loop_out, loop_enabled, reverse, bounce, loop_beats, .. } = &plan.units[*index].controls else { continue };
            let Some(video) = active.units[*index].as_mut().and_then(|unit| unit.view.video_mut()) else { continue };
            let Some(clock) = video.reader.clock_mut() else { continue };
            let snapshot = ControlSnapshot {
                play: plan.bank.get(*play) >= 0.5,
                speed: plan.bank.get(*speed),
                loop_in: plan.bank.get(*loop_in),
                loop_out: plan.bank.get(*loop_out),
                loop_enabled: plan.bank.get(*loop_enabled) >= 0.5,
                reverse: plan.bank.get(*reverse) >= 0.5,
                bounce: plan.bank.get(*bounce) >= 0.5,
                loop_beats: plan.bank.get(*loop_beats),
            };
            if clock.tick(now, snapshot, instant) {
                video.reader.fence_active();
            }
        }
    }
}

/// The native instant sampled with this tick's platform time, pairing the
/// two clocks for beat samples; none on wasm, which has no `Instant`.
#[cfg(not(target_arch = "wasm32"))]
fn native_instant() -> Option<std::time::Instant> {
    Some(std::time::Instant::now())
}

#[cfg(target_arch = "wasm32")]
fn native_instant() -> Option<std::time::Instant> {
    None
}

/// The immutable identity of a held reader slot's source.
fn held_identity(slot: &ReaderSlot) -> ReaderVideoSourceIdentity {
    ReaderVideoSourceIdentity { attach: slot.attach, media: *slot.source.media(), load: slot.source.load() }
}

/// 7. What nothing has shown for [`RELEASE_AFTER`] (a hidden VJ page)
/// gives its effects' render targets back: the scene, the graph, its
/// history. The next demand records them again, allocating as it goes.
fn release_undemanded(shared: &mut Shared, cx: &mut Cx, now: f64) {
    for session in shared.sessions.values_mut() {
        if session.released || session.holds > 0 || now - session.last_demand_at < RELEASE_AFTER {
            continue;
        }
        session.released = true;
        let Some(active) = session.active.as_mut() else { continue };
        for unit in active.units.iter_mut().flatten() {
            if let UnitView::Effect(view) = &mut unit.view {
                view.release_gpu(cx);
                unit.rendered_frame = None;
                unit.transition_first_paint = None;
                unit.transition_ready = false;
            }
        }
    }
}

fn demanded(session: &Session, frame: u64) -> bool {
    session.active.is_some() && (session.holds > 0 || (session.last_demand > 0 && frame.saturating_sub(session.last_demand) <= DEMAND_FRAMES))
}

/// A finished build: installed into the slot that waits for it, or dropped
/// here with its charge when nothing does.
fn install_result(shared: &mut Shared, cx: &mut Cx, done: Done) {
    let Done { id, session: key, generation, unit, prebuilt } = done;
    // An orphan: its candidate was stopped or rejected while it was built.
    // The result is dropped at the end of this function; only then does its
    // charge go back.
    if let Some(charge) = shared.orphans.remove(&id) {
        drop(prebuilt);
        shared.release(charge);
        return;
    }
    let waiting = shared
        .sessions
        .get_mut(&key)
        .and_then(|session| session.pending.as_mut())
        .filter(|pending| pending.plan.generation == generation)
        .and_then(|pending| pending.slots.get_mut(unit))
        .filter(|slot| matches!(slot, Slot::Building { job, .. } if *job == id));
    let Some(slot) = waiting else { return };
    let Slot::Building { doc, reserved, .. } = std::mem::replace(slot, Slot::Reuse(usize::MAX)) else { unreachable!() };
    // Until the unit exists the slot holds its reservation again, so every
    // way out of here leaves the ledger right.
    *slot = Slot::New { reserved };
    let content = shared
        .sessions
        .get(&key)
        .and_then(|session| session.pending.as_ref())
        .and_then(|pending| pending.plan.units.get(unit))
        .map(|spec| spec.content_key())
        .unwrap_or_default();
    let prebuilt = match prebuilt {
        Ok(prebuilt) => prebuilt,
        // A build that panics does so for what it was given: the document's
        // fault, the same every time.
        Err(message) => return reject(shared, &key, format!("unit {unit}: {message}"), Reject::Document(content)),
    };
    // A mesh rebuilt every frame is charged what it built first and grows
    // as it does (`reconcile_geometry`), up to the unit limit.
    let geometry = prebuilt.built_bytes();
    // What this document builds is known from now on: `stage` reserves it.
    if shared.known_geometry.len() >= 1024 {
        shared.known_geometry.clear();
    }
    shared.known_geometry.insert(content.clone(), geometry);
    if geometry > shared.limits.max_unit_geometry_bytes {
        let message = format!(
            "unit {unit}: its effect builds {} MiB of geometry; one unit may build {} MiB",
            geometry >> 20, shared.limits.max_unit_geometry_bytes >> 20
        );
        return reject(shared, &key, message, Reject::Document(content));
    }
    // The reservation covered a known or a provisional size. Only what the
    // real size adds must still fit; what it saves goes back.
    let extra = Charge { units: 0, target_bytes: 0, geometry_bytes: geometry.saturating_sub(reserved.geometry_bytes) };
    if let Err(message) = shared.fits(extra) {
        // Capacity, not the document: nothing is poisoned. The size is
        // recorded above, so the host's retry meets it at `stage`, which
        // answers Busy while room is coming and Refused when it is not.
        return reject(shared, &key, format!("unit {unit}: its geometry does not fit: {message}"), Reject::Capacity);
    }
    shared.charge(extra);
    shared.release(Charge { units: 0, target_bytes: 0, geometry_bytes: reserved.geometry_bytes.saturating_sub(geometry) });
    let charge = Charge { geometry_bytes: geometry, ..reserved };
    let mut view = Box::new(cx.with_vm(|vm| VjFxView::script_new_with_default(vm)));
    view.set_composite(false);
    view.set_manual_clock(true);
    view.set_static_fallback(true);
    view.install_prebuilt(cx, doc, prebuilt);
    view.set_mesh_cap(view.mesh_high_water().map(|_| shared.limits.max_unit_geometry_bytes as usize));
    match shared.sessions.get_mut(&key).and_then(|session| session.pending.as_mut()).and_then(|pending| pending.slots.get_mut(unit)) {
        Some(slot) => *slot = Slot::Ready(Unit {
            view: UnitView::Effect(view), charge, rendered_frame: None,
            transition_first_paint: None, transition_ready: false, transition_bypassed: false,
        }),
        // Cannot happen (nothing ran in between). If it did, the slot's
        // reservation is what `discard_pending` released, and the unit is
        // dropped here: the geometry adjustment is undone both ways.
        None => {
            shared.release(extra);
            shared.charge(Charge { units: 0, target_bytes: 0, geometry_bytes: reserved.geometry_bytes.saturating_sub(geometry) });
        }
    }
}

/// Geometry a mesh rebuilt every frame has grown to since it was charged
/// is charged now, once per tick, outside drawing. A view builds up to its
/// bound (the unit limit) and the frame it grew in is the last that is
/// uncharged; when the ledger has no room the view is held to what it is
/// charged, and says so in its status.
fn reconcile_geometry(shared: &mut Shared) {
    let mut grown = Vec::new();
    for (key, session) in shared.sessions.iter() {
        let Some(active) = session.active.as_ref() else { continue };
        for (index, unit) in active.units.iter().enumerate() {
            let Some(Unit { view: UnitView::Effect(view), charge, .. }) = unit else { continue };
            if let Some(high) = view.mesh_high_water().filter(|high| *high > charge.geometry_bytes) {
                grown.push((key.clone(), index, high));
            }
        }
    }
    for (key, index, high) in grown {
        let Some(charged) = shared.sessions.get(&key).and_then(|session| session.active.as_ref()).and_then(|active| active.units.get(index)).and_then(Option::as_ref).map(|unit| unit.charge.geometry_bytes) else { continue };
        let extra = Charge { units: 0, target_bytes: 0, geometry_bytes: high - charged };
        let fits = shared.fits(extra);
        if fits.is_ok() {
            shared.charge(extra);
        }
        let unit = shared.sessions.get_mut(&key).and_then(|session| session.active.as_mut()).and_then(|active| active.units.get_mut(index)).and_then(Option::as_mut);
        if let Some(Unit { view: UnitView::Effect(view), charge, .. }) = unit {
            match fits {
                Ok(()) => charge.geometry_bytes = high,
                Err(message) => {
                    log!("live unit {index}: its geometry grew past what it is charged and the ledger has no room: {message}");
                    view.set_mesh_cap(Some(charged as usize));
                }
            }
        }
    }
}

/// The worker is gone: every build in flight is lost with it.
fn lose_builds(shared: &mut Shared) {
    let orphans: Vec<Charge> = shared.orphans.drain().map(|(_, charge)| charge).collect();
    for charge in orphans {
        shared.release(charge);
    }
    let waiting: Vec<SessionKey> = shared
        .sessions
        .iter()
        .filter(|(_, session)| session.pending.as_ref().is_some_and(|pending| pending.slots.iter().any(|slot| matches!(slot, Slot::Building { .. }))))
        .map(|(key, _)| key.clone())
        .collect();
    for key in waiting {
        // Their builds will never come back: the reservations are returned
        // now rather than orphaned.
        if let Some(pending) = shared.sessions.get_mut(&key).and_then(|session| session.pending.as_mut()) {
            for slot in pending.slots.iter_mut() {
                if let Slot::Building { reserved, .. } = slot {
                    let reserved = *reserved;
                    *slot = Slot::New { reserved };
                }
            }
        }
        reject(shared, &key, "the geometry worker stopped while it was building this picture graph".to_string(), Reject::Machinery);
    }
}

/// The pending generation cannot be installed: it goes, what runs stays.
/// `kind` decides how the live host's automatic retry of the revision ends.
fn reject(shared: &mut Shared, key: &SessionKey, message: String, kind: Reject) {
    let Some(session) = shared.sessions.get_mut(key) else { return };
    let Some(pending) = session.pending.take() else { return };
    session.rejected = Some((Generation(pending.plan.generation), message.clone()));
    session.error = Some(message.clone());
    match kind {
        Reject::Document(content) => {
            // Bounded by the bundled documents; cleared rather than grown
            // if something ever filled it.
            if shared.poisoned.len() >= 1024 {
                shared.poisoned.clear();
            }
            if !content.is_empty() {
                shared.poisoned.insert(content, message);
            }
        }
        Reject::Capacity => {}
        Reject::Machinery => {
            if let Some(session) = shared.sessions.get_mut(key) {
                session.terminal = Some((pending.revision.clone(), message));
            }
        }
    }
    shared.discard_pending(pending);
}

/// Swap the pending generation in once every unit of it is ready: never a
/// frame of a half-installed graph. A shared unit moves over with its
/// charge; what the new generation does not use leaves, still charged.
fn swap_when_whole(shared: &mut Shared, key: &SessionKey) {
    let Some(session) = shared.sessions.get_mut(key) else { return };
    let whole = session.pending.as_ref().is_some_and(|pending| pending.slots.iter().all(|slot| matches!(slot, Slot::Ready(_) | Slot::Reuse(_))));
    if !whole {
        return;
    }
    let Pending { plan, slots, videos, .. } = session.pending.take().expect("checked above");
    let mut old = session.active.take();
    let units = slots
        .into_iter()
        .map(|slot| match slot {
            Slot::Ready(unit) => Some(unit),
            Slot::Reuse(at) => old.as_mut().and_then(|old| old.units.get_mut(at)).and_then(Option::take),
            _ => None,
        })
        .collect();
    session.active = Some(Active { plan, units, videos });
    session.error = None;
    // Hosts of identities no plan of the session holds any more answer
    // nothing: they go with the units that were retired.
    let kept: Vec<u64> = session.sources.keys().copied().filter(|continuity| session.holds_video(*continuity)).collect();
    session.sources.retain(|continuity, _| kept.contains(continuity));
    if let Some(old) = old {
        shared.discard_active(old);
    }
}

/// The video unit at `index` of the session's running generation.
fn video_at(session: &mut Session, index: usize) -> Option<&mut VideoUnit> {
    session.active.as_mut()?.units.get_mut(index)?.as_mut()?.view.video_mut()
}

/// Put `buffer` into the unit's texture, and take out what it showed:
/// the previous buffer, with the identity of the file it was decoded for,
/// to go back to that file's ring. The unit keeps one texture through
/// every size and every file; only the first frame ever makes one.
fn swap_in(cx: &mut Cx, video: &mut VideoUnit, width: u32, height: u32, mut buffer: Vec<u32>) -> Option<(u64, Arc<VideoSource>, Vec<u32>)> {
    let shown = video.sequence.zip(video.source.clone());
    let previous = match &video.texture {
        Some(texture) if video.size == (width, height) => {
            texture.swap_vec_u32(cx, &mut buffer);
            Some(buffer)
        }
        Some(texture) => {
            let previous = texture.take_vec_u32(cx);
            texture.set_data_u32(cx, width as usize, height as usize, buffer);
            Some(previous)
        }
        None => {
            let format = TextureFormat::VecBGRAu8_32 { width: width as usize, height: height as usize, data: Some(buffer), updated: TextureUpdated::Full };
            video.texture = Some(Texture::new_with_format(cx, format).label(cx, "video/frame"));
            None
        }
    };
    video.size = (width, height);
    video.upload_stamp = video.upload_stamp.wrapping_add(1);
    let (sequence, source) = shown?;
    previous.map(|buffer| (sequence, source, buffer))
}

/// Clear what a unit shows: after an eject, when its file is lost, or as
/// it retires. The texture's buffer comes out with its identity. The caller
/// also returns any held candidate before retiring the unit.
fn clear_video(cx: &mut Cx, video: &mut VideoUnit) -> Option<(u64, Arc<VideoSource>, Vec<u32>)> {
    let returned = match (video.texture.take(), video.sequence.take(), video.source.take()) {
        (Some(texture), Some(sequence), Some(source)) => Some((sequence, source, texture.take_vec_u32(cx))),
        _ => None,
    };
    video.size = (0, 0);
    video.picture.clear();
    video.last_pts_100ns = 0;
    video.duration_100ns = 0;
    video.playback = None;
    video.opened = None;
    returned
}

/// The handoff: the candidate's first frame shows from now on, the load is
/// acknowledged, and the worker is told to let the old file go.
fn adopt(
    cx: &mut Cx,
    session: &mut Session,
    index: usize,
    id: u64,
    held: HeldCandidate,
    queued: &mut Vec<WorkerCommand>,
    leaving: &mut Vec<(SourceId, ReaderSlot)>,
) {
    let Some(video) = video_at(session, index) else { return };
    // A legacy file shown now replaces a reader source: it leaves, whole.
    leaving.extend([video.reader.active.take(), video.reader.candidate.take()].into_iter().flatten().map(|slot| (id, slot)));
    let HeldCandidate { sequence, pts_100ns, width, height, buffer, source } = held;
    // A new file: its first frame is read at once by whoever wants it.
    video.picture.clear();
    video.picture.offer_bgra(&buffer, width as usize, height as usize);
    let returned = swap_in(cx, video, width, height, buffer);
    video.source = Some(source);
    video.sequence = Some(sequence);
    video.last_pts_100ns = pts_100ns;
    // No position until the worker observes this sequence.
    video.playback = None;
    video.duration_100ns = video.opened.take().filter(|(opened, _)| *opened == sequence).map_or(0, |(_, duration)| duration);
    session.sources.entry(id).or_default().acknowledge(sequence, Ok(()));
    queued.push(WorkerCommand::Adopt { id, sequence });
    if let Some((sequence, source, buffer)) = returned {
        queued.push(WorkerCommand::Recycle { id, sequence, source, buffer });
    }
}

/// File video, once per tick: start the decode worker when a video unit
/// runs; take its results (a bounded number, whatever they are, so
/// lifecycle answers never wait behind frames), swapping frames into
/// textures under the upload quota and returning the rest unshown; forward
/// the controls of every video unit that changed; flush the outbox. Returns
/// whether a picture changed.
fn tick_video(shared: &mut Shared, cx: &mut Cx, now: f64, frame: u64) -> bool {
    if shared.video_dying.as_ref().is_some_and(|(handle, _)| handle.is_finished()) {
        // The lost worker's thread is gone, and every file it owned with
        // it: what its retired units were charged comes back now.
        shared.video_dying = None;
        for (_, charge) in std::mem::take(&mut shared.retired) {
            shared.release(charge);
        }
    }
    let needed = shared.sessions.values().any(|session| {
        session.active.as_ref().is_some_and(|active| !active.videos.is_empty())
            || session.pending.as_ref().is_some_and(|pending| !pending.videos.is_empty())
    });
    if needed && shared.video.is_none() && shared.video_dying.is_none() {
        let (commands, queue) = sync_channel::<WorkerCommand>(VIDEO_COMMAND_LANE);
        let (results_tx, results) = sync_channel::<WorkerResult>(VIDEO_RESULT_LANE);
        let options = ThreadOptions { name: Some("stage-video-decode".into()), ..Default::default() };
        match cx.thread_spawner().spawn_worker(options, move || worker_loop(queue, results_tx)) {
            Ok(handle) => {
                shared.video = Some(VideoWorker { commands, results, handle });
                shared.video_lost = false;
            }
            Err(error) => {
                // Said on every session that wants video; tried again next
                // tick.
                let message = format!("the video decode worker could not be started: {error:?}");
                for session in shared.sessions.values_mut() {
                    if session.active.as_ref().is_some_and(|active| !active.videos.is_empty()) && session.error.is_none() {
                        session.error = Some(message.clone());
                    }
                }
                return false;
            }
        }
    }
    let Some(worker) = shared.video.as_ref() else { return false };
    let mut lost = worker.handle.is_finished();

    // 1. Results.
    let mut batch = Vec::new();
    for _ in 0..VIDEO_RESULTS_PER_TICK {
        match worker.results.try_recv() {
            Ok(result) => batch.push(result),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                lost = true;
                break;
            }
        }
    }
    let mut uploads = shared.limits.video_uploads_per_tick.max(1);
    let mut uploaded = false;
    // Bounded by the batch and the held candidates: at most two commands
    // per result.
    let mut queued: Vec<WorkerCommand> = Vec::new();
    // Reader sources a legacy adopt or an eject let go.
    let mut leaving: Vec<(SourceId, ReaderSlot)> = Vec::new();
    // Candidates held from earlier ticks go first, under this tick's quota,
    // so a handoff never waits behind newer frames or for ever.
    let waiting: Vec<(u64, SessionKey, usize)> = shared
        .sessions
        .iter()
        .flat_map(|(key, session)| {
            session.active.iter().flat_map(move |active| {
                active.videos.iter().filter_map(move |(index, id)| {
                    active.units[*index].as_ref().and_then(|unit| unit.view.video()).filter(|video| video.candidate.is_some()).map(|_| (*id, key.clone(), *index))
                })
            })
        })
        .collect();
    for (id, key, index) in waiting {
        if uploads == 0 {
            break;
        }
        let Some(session) = shared.sessions.get_mut(&key) else { continue };
        let Some(held) = video_at(session, index).and_then(|video| video.candidate.take()) else { continue };
        uploads -= 1;
        uploaded = true;
        adopt(cx, session, index, id, held, &mut queued, &mut leaving);
    }
    for result in batch {
        match result {
            WorkerResult::Position { id, sequence, snapshot } => {
                if let Some((session, index)) = shared.video_unit(id) {
                    if let Some(video) = video_at(session, index).filter(|video| video.sequence == Some(sequence)) {
                        video.playback = Some(snapshot);
                    }
                }
            }
            WorkerResult::Opened { id, sequence, duration_100ns, .. } => {
                // Metadata only: nothing shown changes until the first frame.
                if let Some((session, index)) = shared.video_unit(id) {
                    if let Some(video) = video_at(session, index) {
                        video.opened = Some((sequence, duration_100ns));
                    }
                }
            }
            WorkerResult::Frame { id, sequence, pts_100ns, width, height, buffer, source, candidate } => {
                // A frame of an identity nothing runs any more goes back
                // to the worker, which drops it with its share of the lease.
                let Some((session, index)) = shared.video_unit(id) else {
                    queued.push(WorkerCommand::Recycle { id, sequence, source, buffer });
                    continue;
                };
                let wanted = demanded(session, frame);
                let Some(video) = video_at(session, index) else {
                    queued.push(WorkerCommand::Recycle { id, sequence, source, buffer });
                    continue;
                };
                if candidate {
                    let held = HeldCandidate { sequence, pts_100ns, width, height, buffer, source };
                    if uploads == 0 {
                        // Over this tick's quota: held, shown next tick.
                        // The worker sends one candidate per open and the
                        // owner admits one command at a time, so at most
                        // one is ever held.
                        if let Some(stale) = video.candidate.replace(held) {
                            queued.push(WorkerCommand::Recycle { id, sequence: stale.sequence, source: stale.source, buffer: stale.buffer });
                        }
                        continue;
                    }
                    uploads -= 1;
                    uploaded = true;
                    adopt(cx, session, index, id, held, &mut queued, &mut leaving);
                    continue;
                }
                // A frame of a file no longer shown, past this tick's upload
                // quota, or of a picture nobody asks for: unshown, its
                // buffer returned to the ring.
                if video.sequence != Some(sequence) || uploads == 0 || !wanted {
                    queued.push(WorkerCommand::Recycle { id, sequence, source, buffer });
                    continue;
                }
                uploads -= 1;
                video.picture.offer_bgra(&buffer, width as usize, height as usize);
                let returned = swap_in(cx, video, width, height, buffer);
                video.last_pts_100ns = pts_100ns;
                uploaded = true;
                if let Some((sequence, source, buffer)) = returned {
                    queued.push(WorkerCommand::Recycle { id, sequence, source, buffer });
                }
                drop(source);
            }
            WorkerResult::Failed { id, sequence, reason } => {
                let Some((session, index)) = shared.video_unit(id) else { continue };
                let host = session.sources.entry(id).or_default();
                if host.pending.is_some_and(|(pending, _)| pending == sequence) {
                    // The replacement failed: what played goes on playing.
                    host.acknowledge(sequence, Err(reason));
                    if let Some(video) = video_at(session, index) {
                        if video.opened.is_some_and(|(opened, _)| opened == sequence) {
                            video.opened = None;
                        }
                    }
                } else {
                    // The file that plays failed mid-way: its last picture
                    // holds, and the failure is reported on its sequence.
                    host.playback_failed(sequence, reason);
                }
            }
            WorkerResult::Closed { id, sequence } => {
                let Some(sequence) = sequence else {
                    // A retired unit's file, or a legacy file a reader source
                    // replaced, is gone from the worker: its charge comes
                    // back, and it no longer counts against its node.
                    shared.legacy_retiring.remove(&id);
                    if let Some(charge) = shared.retired.remove(&id) {
                        shared.release(charge);
                    }
                    continue;
                };
                let Some((session, index)) = shared.video_unit(id) else { continue };
                session.sources.entry(id).or_default().acknowledge(sequence, Ok(()));
                if let Some(video) = video_at(session, index) {
                    if let Some((sequence, source, buffer)) = clear_video(cx, video) {
                        queued.push(WorkerCommand::Recycle { id, sequence, source, buffer });
                    }
                    // An eject lets the reader sources go too, whole.
                    leaving.extend([video.reader.active.take(), video.reader.candidate.take()].into_iter().flatten().map(|slot| (id, slot)));
                    // The worker's slot went with the file: its controls
                    // are sent again for the next file, and cues counted
                    // for the ejected one are not replayed on it.
                    video.sent_controls = None;
                    video.sent_cue = video.cue_count;
                    uploaded = true;
                }
            }
        }
    }
    for command in queued {
        shared.queue(command);
    }
    shared.reader_leaving.extend(leaving);

    // 2. Controls of every running video unit, when they changed.
    let mut queued: Vec<WorkerCommand> = Vec::new();
    for session in shared.sessions.values_mut() {
        let Some(active) = session.active.as_mut() else { continue };
        let plan = active.plan.clone();
        for (index, continuity) in &active.videos {
            let UnitControls::Video { play, speed, loop_in, loop_out, loop_enabled, reverse, bounce, loop_beats, cue_at } = &plan.units[*index].controls else { continue };
            let Some(video) = active.units[*index].as_mut().and_then(|unit| unit.view.video_mut()) else { continue };
            // A node a reader source runs, with no legacy file open, being
            // opened or being loaded, gets no legacy controls or cues: they
            // would reach a file that is closed or closing. They are sent
            // afresh if a legacy file comes back.
            let candidate = video.reader.candidate.as_ref().map(|slot| slot.attach);
            let legacy_load = session.sources.get(continuity).and_then(|host| host.pending).is_some_and(|(pending, _)| Some(pending) != candidate);
            let reader_runs = video.reader.active.is_some() || candidate.is_some();
            if reader_runs && video.source.is_none() && video.opened.is_none() && !legacy_load {
                video.sent_controls = None;
                video.sent_cue = video.cue_count;
                continue;
            }
            let snapshot = ControlSnapshot {
                play: plan.bank.get(*play) >= 0.5,
                speed: plan.bank.get(*speed),
                loop_in: plan.bank.get(*loop_in),
                loop_out: plan.bank.get(*loop_out),
                loop_enabled: plan.bank.get(*loop_enabled) >= 0.5,
                reverse: plan.bank.get(*reverse) >= 0.5,
                bounce: plan.bank.get(*bounce) >= 0.5,
                loop_beats: plan.bank.get(*loop_beats),
            };
            if video.sent_controls != Some(snapshot) {
                video.sent_controls = Some(snapshot);
                queued.push(WorkerCommand::Controls { id: *continuity, snapshot });
            }
            if video.cue_count != video.sent_cue {
                video.sent_cue = video.cue_count;
                queued.push(WorkerCommand::Cue { id: *continuity, count: video.cue_count, at: plan.bank.get(*cue_at) });
            }
        }
    }
    for command in queued {
        shared.queue(command);
    }

    // 3. The outbox, as far as the lane takes it.
    if shared.flush_outbox() {
        lost = true;
    }
    if lost {
        lose_video_worker(shared, cx, now);
    }
    uploaded
}

/// The decode worker is gone (its thread finished or a lane closed): every
/// open file is lost with it. Each pending command is settled with an
/// error, every video unit shows nothing (its host says why), the outbox is
/// dropped (nothing it held can reach anyone), and no new worker is
/// started until the old thread has finished. The application reloads
/// what it wants shown.
fn lose_video_worker(shared: &mut Shared, cx: &mut Cx, now: f64) {
    if let Some(VideoWorker { handle, .. }) = shared.video.take() {
        shared.video_dying = Some((handle, now));
    }
    shared.video_lost = true;
    shared.outbox.clear();
    shared.legacy_retiring.clear();
    let reason = "the video decode worker stopped";
    for session in shared.sessions.values_mut() {
        let Session { sources, active, .. } = session;
        // A node with a reader source loses only its legacy part: the
        // reader source does not use this worker.
        let reader_of = |id: SourceId| -> Option<(Option<u64>, Option<u64>)> {
            let active = active.as_ref()?;
            let index = active.videos.iter().find(|(_, held)| *held == id)?.0;
            let video = active.units[index].as_ref()?.view.video()?;
            let reader = &video.reader;
            (reader.active.is_some() || reader.candidate.is_some())
                .then(|| (reader.candidate.as_ref().map(|slot| slot.attach), video.sequence.filter(|_| video.source.is_some())))
        };
        for (id, host) in sources.iter_mut() {
            match reader_of(*id) {
                None => host.lost(reason),
                Some((candidate, legacy)) => {
                    if let Some((pending, _)) = host.pending.filter(|(pending, _)| Some(*pending) != candidate) {
                        host.acknowledge(pending, Err(reason.to_string()));
                    }
                    if let Some(sequence) = legacy {
                        host.playback_failed(sequence, reason.to_string());
                    }
                }
            }
        }
        let Some(active) = active.as_mut() else { continue };
        for (index, _) in &active.videos {
            if let Some(video) = active.units[*index].as_mut().and_then(|unit| unit.view.video_mut()) {
                // Nothing can take a buffer back: dropped here, with the
                // held candidate, and the lease with the last of them.
                drop(clear_video(cx, video));
                video.candidate = None;
                video.sent_controls = None;
                video.sent_cue = video.cue_count;
            }
        }
    }
}

/// Reader sources, once per tick, on the drawing thread.
///
/// Sources let go are taken apart one payload at a time, each only while
/// the return queue has room: first the frame waiting in the slot's inbox,
/// then the surface (its buffer reunited with its permit; its conversion
/// target kept with the source). A slot waits, whole, for what is left.
/// Sources whose reader loads and buffers are gone, and whose targets
/// nothing else holds, stop counting.
///
/// Then for each slot of each node, independently: a superseded recorded
/// conversion is withdrawn, its admitted frame is loaded into its surface (or given back when it no longer answers the
/// slot's want), its conversion polled, and a candidate whose conversion of
/// exactly its own current want painted is adopted, if it is exactly the
/// attach still pending: the output switches, the attach is acknowledged,
/// and what showed before (a reader source or a legacy file) leaves.
/// Returns (a shown picture changed, a conversion or frame is waiting).
fn tick_reader(shared: &mut Shared, cx: &mut Cx, frame: u64) -> (bool, bool) {
    {
        let Shared { reader_leaving, reader_retiring, returns, return_capacity, stranded, .. } = &mut *shared;
        let mut at = 0;
        while at < reader_leaving.len() {
            let slot = &mut reader_leaving[at].1;
            if let Some(upload) = slot.inbox.take() {
                if returns.len() >= *return_capacity {
                    slot.inbox = Some(upload);
                    at += 1;
                    continue;
                }
                returns.push_back(upload.into_return());
            }
            if slot.surface.is_some() && returns.len() >= *return_capacity {
                at += 1;
                continue;
            }
            let (id, ReaderSlot { source, surface, .. }) = reader_leaving.remove(at);
            let target = surface.map(|surface| {
                let (upload, target) = surface.extract(cx);
                match upload {
                    Ok(upload) => returns.push_back(upload),
                    Err(pair) => stranded.push(pair),
                }
                target
            });
            reader_retiring.push((id, source, target));
        }
        // A retired source goes, with its charge, once its reader load and
        // buffers are gone AND nothing but this record holds its conversion
        // target (a view or effect still bound to it lets go when it binds
        // again; a hidden recorded draw may keep it until it is redrawn).
        reader_retiring.retain(|(_, source, target)| !(source.settled() && target.as_ref().map_or(true, |target| target.readers() == 1)));
    }

    let legacy_worker = shared.video.is_some();
    let mut changed = false;
    let mut converting = false;
    let mut legacy: Vec<WorkerCommand> = Vec::new();
    let mut legacy_closing: Vec<SourceId> = Vec::new();
    let Shared { sessions, returns, return_capacity, reader_leaving, stranded, .. } = shared;
    for session in sessions.values_mut() {
        let Session { active, sources, last_demand, .. } = session;
        let Some(active) = active.as_mut() else { continue };
        for (index, id) in active.videos.clone() {
            let Some(video) = active.units[index].as_mut().and_then(|unit| unit.view.video_mut()) else { continue };
            // The active source's admitted frame, sampled for a palette.
            if let Some(upload) = video.reader.active.as_ref().and_then(|slot| slot.inbox.as_ref()) {
                let info = upload.info();
                video.picture.offer_nv12(upload.nv12(), info.width as usize, info.height as usize);
            }
            for slot in video.reader.active.iter_mut().chain(video.reader.candidate.iter_mut()) {
                // First a superseded recorded conversion is withdrawn:
                // before its buffer can be replaced and before a poll could
                // see it.
                if let Some(surface) = slot.surface.as_mut() {
                    surface.withdraw_superseded(cx);
                }
                // The slot's admitted frame: into its surface, or back.
                if let Some(upload) = slot.inbox.take() {
                    let key = (slot.attach, upload.tag(), upload.request(), upload.requested_at());
                    let room = returns.len() < *return_capacity;
                    match (&mut slot.surface, slot.want == Some(key)) {
                        (surface @ None, true) => *surface = Some(Surface::new(cx, slot.attach, upload)),
                        (Some(surface), true) if room => match surface.load(cx, slot.attach, upload) {
                            Ok(upload) => returns.push_back(upload),
                            Err(pair) => stranded.push(pair),
                        },
                        (_, false) if room => returns.push_back(upload.into_return()),
                        // No room for what it would give back: it waits.
                        _ => slot.inbox = Some(upload),
                    }
                }
                converting |= slot.inbox.is_some();
            }
            if let Some(surface) = video.reader.active.as_mut().and_then(|slot| slot.surface.as_mut()) {
                if surface.poll(cx).is_some() {
                    video.upload_stamp = video.upload_stamp.wrapping_add(1);
                    changed = true;
                }
                converting |= surface.busy();
            }
            let Some(candidate) = video.reader.candidate.as_mut() else { continue };
            let painted = candidate.surface.as_mut().and_then(|surface| {
                surface.poll(cx);
                converting |= surface.busy();
                surface.painted_want()
            });
            let Some(painted) = painted else { continue };
            // Adopted only when exactly the candidate's own current want
            // (attach, tag, request AND requested time) painted, and the
            // candidate is exactly the attach still pending acknowledgement.
            let pending = sources.get(&id).and_then(|host| host.pending).map(|(sequence, _)| sequence);
            if candidate.want != Some(painted) || candidate.attach != painted.0 || pending != Some(painted.0) {
                continue;
            }
            let candidate = video.reader.candidate.take().expect("checked above");
            // The adopted source's owner clock starts at exactly the frame
            // that painted, continuing from the serial admitted for it; the
            // old source's clock stays until this moment.
            let shown = candidate.surface.as_ref().and_then(Surface::painted);
            let floor = candidate.last_want.map_or(painted.1.seek_serial, |(serial, _, _)| serial);
            let identity = held_identity(&candidate);
            let timeline = candidate.source.timeline().clone();
            if let Some(old) = video.reader.active.replace(candidate) {
                reader_leaving.push((id, old));
            }
            video.reader.clock = shown.map(|shown| ReaderClock::adopted(identity, timeline, &shown, floor));
            sources.entry(id).or_default().acknowledge(painted.0, Ok(()));
            video.upload_stamp = video.upload_stamp.wrapping_add(1);
            changed = true;
            // Every consumer binds the new target on its next render, also
            // in a session nothing is watching, so none keeps the old
            // target only because it stopped rendering.
            *last_demand = frame.max(1);
            // A legacy file that showed goes: its buffer back first, then
            // its close, in the worker's order.
            if let Some((sequence, source, buffer)) = clear_video(cx, video) {
                if legacy_worker {
                    legacy.push(WorkerCommand::Recycle { id, sequence, source, buffer });
                    legacy.push(WorkerCommand::Close { id, sequence: None });
                    legacy_closing.push(id);
                }
            }
        }
    }
    for command in legacy {
        shared.queue(command);
    }
    shared.legacy_retiring.extend(legacy_closing);
    (changed, converting)
}

#[cfg(test)]
mod worker_liveness_tests {
    use super::lane_lost;
    use std::sync::mpsc::{sync_channel, TryRecvError};

    #[test]
    fn a_slow_build_on_a_live_worker_is_not_a_lost_worker() {
        assert!(!lane_lost(&TryRecvError::Empty, false));
    }

    #[test]
    fn a_finished_thread_or_a_dropped_lane_is_a_lost_worker() {
        assert!(lane_lost(&TryRecvError::Empty, true));
        assert!(lane_lost(&TryRecvError::Disconnected, false));
    }

    #[test]
    fn a_worker_thread_that_exits_disconnects_its_lane() {
        let (results, done) = sync_channel::<u8>(1);
        let handle = std::thread::spawn(move || drop(results));
        handle.join().unwrap();
        let error = done.try_recv().unwrap_err();
        assert!(lane_lost(&error, true));
    }
}
