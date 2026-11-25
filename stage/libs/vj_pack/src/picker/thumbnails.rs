//! Main-thread GPU lanes shared by every effect picker. Finished previews
//! are frozen animation frames, not running effects; no readback or decoder
//! is needed. The grid's existing 30 fps timer handles playback.
//!
//! A preview is 30 captures (60 with a history preroll), and a capture waits
//! for the paint that drew the one before it, so one lane finishes about
//! three previews a second at 120 Hz (two with a preroll): a page of 40
//! transitions took 11 s. [`LANES`] previews render side by side, each one
//! step per paint, as the donor VJ's lanes did; the same page takes 1.9 s.

use super::{preview_cache, thumb_inputs};
use makepad_asset_data::BlobId;
use makepad_stage_vj_fx::effects::{admit, doc::EffectDoc, expr::USER_SLOTS, prepare::{prebuild, Prebuilt}, shaders::DrawVjFxPresent, text_feed::TextFeed, VjFxView};
use makepad_widgets::*;
use std::{cell::RefCell, collections::{HashMap, HashSet, VecDeque}, path::PathBuf, rc::Rc};

pub(super) const WIDTH: usize = 192;
pub(super) const HEIGHT: usize = 120;
// The text feed is part of the recipe: a preview saved before text
// documents had words is never served again.
const RECIPE: &str = "stage-effect-preview-7:ab-pictures:192x120:preroll0.9:history-steps:donor-inputs:30frames:30fps:text-feed";
// At most 45 MiB of posters and 126.6 MiB of resident animation pixels.
// Each in-flight loop adds at most 2.64 MiB (15.8 MiB for all lanes), shared
// input frames 10.55 MiB; the effect's geometry and intermediate target
// budgets are per lane, below.
const LANES: usize = 6;
const MAX_ENTRIES: usize = 512;
const MAX_ANIMATIONS: usize = 48;
const MAX_SOURCE_BYTES: usize = 256 * 1024;
const MAX_GEOMETRY_BYTES: usize = 32 * 1024 * 1024;
const MAX_TARGET_FRAMES: f32 = 24.0;
/// A simulation's fixed-size GPU state (fluid at its largest grid is 52 MiB)
/// per lane; the lane frees it when its preview is done.
const MAX_FIXED_BYTES: u64 = 64 * 1024 * 1024;
pub(super) const FPS: f32 = thumb_inputs::FPS;
const FRAME_COUNT: usize = thumb_inputs::FRAME_COUNT;
const PREROLL_STEPS: usize = (thumb_inputs::START_TIME * FPS as f64) as usize;
const WARMUP_DRAWS: usize = 3;
/// Paints a lane waits for one capture's passes before it gives that try up.
const STALL_WAITS: u32 = 600;
/// Tries a preview gets when its passes never paint (a window nobody sees
/// does not paint, whatever draws it) before it is an error with a Retry.
pub(super) const MAX_TRIES: u8 = 3;

/// What a lane that waited [`STALL_WAITS`] paints in vain does: a stall is
/// the window not painting, not the effect failing, so the preview goes back
/// in the queue; only [`MAX_TRIES`] stalls in a row make it a failure.
#[derive(Debug, PartialEq, Eq)]
enum Stall {
    Requeue,
    Fail,
}

fn on_stall(tries: u8) -> Stall {
    if tries < MAX_TRIES { Stall::Requeue } else { Stall::Fail }
}

#[derive(Debug)]
struct Changed;

#[derive(Clone)]
pub(super) struct Spec {
    pub key: BlobId,
    pub name: std::sync::Arc<str>,
    pub source: std::sync::Arc<str>,
    pub transition: bool,
}

impl Spec {
    pub fn new(name: &str, source: &str, transition: bool) -> Self {
        let key = BlobId::hash_of(format!("{RECIPE}\0{name}\0{source}").as_bytes());
        Self { key, name: name.into(), source: source.into(), transition }
    }
}

#[derive(Clone)]
pub(super) enum Preview {
    Ready { poster: Texture, frames: Vec<Texture> },
    Failed(String),
}

struct Request {
    spec: Spec,
    seen: u64,
    priority: usize,
}

struct Inputs {
    screen: Texture,
    deck_a: Texture,
    deck_b: Texture,
    premix: Texture,
}

struct RenderJob {
    spec: Spec,
    epoch: u64,
    view: Box<VjFxView>,
    pass: DrawPass,
    list: DrawList2d,
    blit: DrawVjFxPresent,
    texture: Texture,
    recorded: Option<u64>,
    waits: u32,
    frames: Vec<Texture>,
    animate: bool,
    warmup_left: usize,
    preroll_left: usize,
}

impl RenderJob {
    fn input_frame(&self) -> usize {
        let poster_skip = if self.animate { 0 } else { FRAME_COUNT / 2 };
        if self.warmup_left > 0 || self.preroll_left > poster_skip {
            // The donor binds capture input zero during shader warmup and
            // the 0.9s preroll. A midpoint poster then walks captures 0..14.
            0
        } else if self.preroll_left > 0 {
            poster_skip - self.preroll_left
        } else if self.animate {
            self.frames.len()
        } else {
            poster_skip
        }
    }

    fn painted(&self, cx: &Cx, recorded: u64) -> bool {
        // A submitted pass is not necessarily finished drawing: Metal can
        // clear it while its pipeline compiles asynchronously, then leave it
        // dirty for another paint. Retain the effect until every producer and
        // the final blit have painted without requesting that retry.
        let final_id = self.pass.draw_pass_id();
        let final_pass = &cx.passes[final_id];
        if final_pass.painted_serial <= recorded
            || final_pass.paint_dirty
            || cx.draw_shaders_pending()
        {
            return false;
        }
        let Some((mut producer, _)) = self.view.live_passes() else {
            return true;
        };
        // VjFxView links scene and post passes in producer order. Following
        // those parents includes the entire chain, even a bloom pyramid.
        for _ in cx.passes.id_iter() {
            if producer == final_id {
                return true;
            }
            let pass = &cx.passes[producer];
            if pass.paint_dirty
                || pass.painted_serial <= recorded
                || pass.painted_serial > final_pass.painted_serial
            {
                return false;
            }
            match pass.parent {
                CxDrawPassParent::DrawPass(parent) => producer = parent,
                _ => return false,
            }
        }
        false
    }
}

/// One rendered animation on its way to disk: a readback per capture.
struct Reading {
    key: BlobId,
    frames: Vec<Texture>,
    tickets: Vec<Option<ReadbackTicket>>,
    captures: Vec<Option<preview_cache::Capture>>,
    wait_logged: bool,
}

enum Active {
    /// A saved preview being read and decoded on the worker pool.
    Loading { spec: Spec, epoch: u64, task: TaskHandle<Option<Vec<Vec<u32>>>> },
    Building { spec: Spec, epoch: u64, doc: EffectDoc, task: TaskHandle<Prebuilt>, animate: bool },
    Rendering(RenderJob),
}

impl Active {
    fn spec(&self) -> &Spec {
        match self {
            Active::Loading { spec, .. } => spec,
            Active::Building { spec, .. } => spec,
            Active::Rendering(job) => &job.spec,
        }
    }

    fn animate(&self) -> bool {
        match self {
            Active::Loading { .. } => true,
            Active::Building { animate, .. } => *animate,
            Active::Rendering(job) => job.animate,
        }
    }
}

#[derive(Default)]
pub(super) struct Thumbnails {
    requests: HashMap<BlobId, Request>,
    finished: HashMap<BlobId, Preview>,
    used: HashMap<BlobId, u64>,
    subscribers: HashMap<WidgetUid, u64>,
    retiring: Option<u64>,
    active: Vec<Active>,
    inputs_task: Option<TaskHandle<Vec<thumb_inputs::InputPixels>>>,
    input_pixels: Vec<Option<thumb_inputs::InputPixels>>,
    inputs: Vec<Option<Inputs>>,
    input_error: Option<String>,
    last_paint: Option<u64>,
    /// This build's preview folder once opened (`Some(None)`: no disk cache).
    disk: Option<Option<PathBuf>>,
    /// Previews known to have no usable saved copy this session.
    missing: HashSet<BlobId>,
    /// Rendered animations waiting to be read back and saved, one at a time.
    saves: VecDeque<(BlobId, Vec<Texture>)>,
    reading: Option<Reading>,
    writes: Vec<TaskHandle<Result<(), String>>>,
    save_serial: u64,
    palette: Option<u64>,
    /// The stand-in text feed ([`thumb_inputs::thumb_feed`]), built once.
    text_feed: Option<TextFeed>,
    epoch: u64,
    /// Stalled tries per preview, until it finishes.
    tries: HashMap<BlobId, u8>,
    pub version: u64,
}

pub(super) type Shared = Rc<RefCell<Thumbnails>>;

pub(super) fn shared(cx: &mut Cx) -> Shared {
    if !cx.has_global::<Shared>() { cx.set_global::<Shared>(Rc::new(RefCell::new(Thumbnails::default()))); }
    cx.get_global::<Shared>().clone()
}

impl Thumbnails {
    pub fn subscribe(&mut self, uid: WidgetUid) {
        self.subscribers.entry(uid).or_insert(0);
    }

    pub fn acknowledge(&mut self, uid: WidgetUid, version: u64) {
        self.subscribers.insert(uid, version);
    }

    pub fn unsubscribe(&mut self, uid: WidgetUid) {
        self.subscribers.remove(&uid);
    }

    fn changed(&mut self, cx: &mut Cx) {
        self.version = self.version.wrapping_add(1);
        // Actions reach hidden Views. A host that suppresses those events
        // cannot cause unbounded retained frames: retirement below waits for
        // each subscribed picker to release its entry/grid frame vectors.
        cx.action(Changed);
    }

    pub fn request(&mut self, spec: &Spec, paint: u64, priority: usize) {
        self.used.insert(spec.key, paint);
        if matches!(self.finished.get(&spec.key), Some(Preview::Failed(_)))
            || matches!(self.finished.get(&spec.key), Some(Preview::Ready { frames, .. }) if !frames.is_empty())
        { return; }
        if self.requests.len() + self.finished.len() >= MAX_ENTRIES && !self.requests.contains_key(&spec.key) { return; }
        self.requests.entry(spec.key).and_modify(|request| {
            request.seen = paint;
            request.priority = request.priority.min(priority);
        }).or_insert_with(|| Request { spec: spec.clone(), seen: paint, priority });
    }

    pub fn preview(&self, key: BlobId) -> Option<&Preview> { self.finished.get(&key) }

    /// How many previews ended in an error.
    #[cfg(test)]
    pub fn failed_count(&self) -> usize {
        self.finished.values().filter(|preview| matches!(preview, Preview::Failed(_))).count()
    }

    /// Forget every error so those previews are asked for again: the
    /// picker's Retry. Returns how many went back in the queue.
    pub fn retry_failed(&mut self, cx: &mut Cx) -> usize {
        let failed: Vec<BlobId> = self.finished.iter()
            .filter_map(|(key, preview)| matches!(preview, Preview::Failed(_)).then_some(*key)).collect();
        for key in &failed {
            self.finished.remove(key);
            self.tries.remove(key);
            self.missing.remove(key);
        }
        if !failed.is_empty() { self.changed(cx); }
        failed.len()
    }

    /// A try that never painted: back in the queue, or the error once the
    /// tries are used up. The request stays, so the next free lane takes it.
    fn stalled(&mut self, cx: &mut Cx, spec: &Spec, why: &str) {
        let tries = self.tries.entry(spec.key).or_insert(0);
        *tries += 1;
        let tries = *tries;
        match on_stall(tries) {
            Stall::Requeue => log!("effect preview {}: {why}; try {tries} of {MAX_TRIES}, queued again", spec.name),
            Stall::Fail => self.finish(cx, spec, Preview::Failed(format!("{why} ({MAX_TRIES} tries)"))),
        }
    }

    fn finish(&mut self, cx: &mut Cx, spec: &Spec, result: Preview) {
        if let Preview::Failed(reason) = &result { log!("effect preview {}: {reason}", spec.name); }
        self.tries.remove(&spec.key);
        self.requests.remove(&spec.key);
        self.finished.insert(spec.key, result);
        self.changed(cx);
    }

    fn animation_count(&self) -> usize {
        self.finished.values().filter(|preview| {
            matches!(preview, Preview::Ready { frames, .. } if !frames.is_empty())
        }).count()
    }

    fn evictable(&self, paint: u64) -> Option<BlobId> {
        self.finished.iter().filter_map(|(key, preview)| {
            let last = self.used.get(key).copied().unwrap_or(0);
            matches!(preview, Preview::Ready { frames, .. } if !frames.is_empty())
                .then_some((*key, last))
        }).filter(|(_, last)| last.saturating_add(2) < paint)
            .min_by_key(|(_, last)| *last).map(|(key, _)| key)
    }

    pub fn busy(&self, paint: u64) -> bool {
        if !self.active.is_empty() || self.inputs_task.is_some()
            || self.reading.is_some() || !self.saves.is_empty() || !self.writes.is_empty() { return true; }
        let can_animate = self.retiring.is_none()
            && (self.animation_count() < MAX_ANIMATIONS || self.evictable(paint).is_some());
        self.requests.values().any(|request| request.seen.saturating_add(2) >= paint
            && (can_animate || !self.finished.contains_key(&request.spec.key)))
    }

    /// Called from a picker's draw, inside its window pass. Multiple pickers
    /// share the repaint guard: at most one step per lane per paint.
    pub fn render(&mut self, cx: &mut Cx2d) {
        let paint = cx.repaint_id();
        if self.last_paint == Some(paint) { return; }
        self.last_paint = Some(paint);
        let palette = makepad_look::palette::generation(cx);
        if self.palette != Some(palette) {
            self.palette = Some(palette);
            self.epoch = self.epoch.wrapping_add(1);
            self.finished.clear();
            self.used.clear();
            self.changed(cx);
            self.retiring = Some(self.version);
            // Old workers are polled to completion before a replacement.
        }
        if self.disk.is_none() { self.disk = Some(preview_cache::open(cx)); }
        self.pump_saves(cx);
        self.requests.retain(|_, request| request.seen.saturating_add(2) >= paint);
        if self.active.is_empty() && self.requests.is_empty() { return; }
        if let Some(version) = self.retiring {
            if self.subscribers.values().all(|ack| *ack >= version) {
                self.retiring = None;
            }
        }
        // A detached subscriber can retain an evicted loop indefinitely.
        // That blocks new animation allocation, never the poster lane or
        // completion/retirement of a worker already in flight.
        if !self.busy(paint) { return; }

        if self.input_pixels.is_empty() && self.input_error.is_none() {
            if self.inputs_task.is_none() {
                match cx.task_pool().submit(Class::Background, thumb_inputs::prepare) {
                    Ok(task) => self.inputs_task = Some(task),
                    Err(SubmitError::Closed) => self.input_error = Some("Thumbnail preparation pool is closed".into()),
                }
            }
            if let Some(result) = self.inputs_task.as_mut().and_then(TaskHandle::try_take) {
                self.inputs_task = None;
                match result {
                    Ok(pixels) => {
                        self.input_pixels = pixels.into_iter().map(Some).collect();
                        self.inputs = (0..FRAME_COUNT).map(|_| None).collect();
                    }
                    Err(error) => self.input_error = Some(format!("Thumbnail inputs: {error}")),
                }
            }
            if self.input_pixels.is_empty() && self.input_error.is_none() { return; }
        }

        // Every lane in flight takes one step per paint; free lanes then
        // take the next requests. A lane that finished or failed this paint
        // is refilled on the next one.
        for active in std::mem::take(&mut self.active) {
            if let Some(active) = self.step(cx, active, paint) {
                self.active.push(active);
            }
        }
        while self.active.len() < LANES && self.start(cx, paint) {}
    }

    /// Move rendered animations to disk: read the head save's captures back
    /// (as many as the platform admits per paint), then hand them to a
    /// worker that packs, encodes and writes the atlas.
    fn pump_saves(&mut self, cx: &mut Cx) {
        self.writes.retain_mut(|task| match task.try_take() {
            None => true,
            Some(Ok(Ok(()))) => false,
            Some(Ok(Err(error))) => { log!("effect preview cache: {error}"); false }
            Some(Err(error)) => { log!("effect preview cache: {error:?}"); false }
        });
        let Some(Some(dir)) = &self.disk else { return };
        if self.reading.is_none() {
            let Some((key, frames)) = self.saves.pop_front() else { return };
            self.reading = Some(Reading {
                key, wait_logged: false, tickets: vec![None; frames.len()], captures: frames.iter().map(|_| None).collect(), frames,
            });
        }
        let reading = self.reading.as_mut().expect("reading");
        if reading.tickets.iter().any(Option::is_some) {
            // Only this save's tickets: other readback users in the process
            // (an in-process edit render) take their own.
            let tickets: Vec<ReadbackTicket> = reading.tickets.iter().flatten().copied().collect();
            for result in cx.try_take_texture_readbacks_for(&tickets) {
                let Some(index) = reading.tickets.iter().position(|ticket| *ticket == Some(result.ticket)) else { continue };
                reading.tickets[index] = None;
                match result.data {
                    Ok(bytes) => reading.captures[index] = Some(preview_cache::Capture { stride: result.width * 4, bytes }),
                    Err(error) => {
                        log!("effect preview cache: {error}");
                        for ticket in reading.tickets.iter().flatten() { cx.cancel_texture_readback(*ticket); }
                        self.reading = None;
                        return;
                    }
                }
            }
        }
        for index in 0..reading.frames.len() {
            if reading.tickets[index].is_some() || reading.captures[index].is_some() { continue; }
            match reading.frames[index].read_back(cx, ReadbackRequest::default()) {
                Ok(ticket) => {
                    reading.wait_logged = false;
                    reading.tickets[index] = Some(ticket);
                }
                // busy() keeps the picker's NextFrame redraw loop running.
                Err(ReadbackError::Backpressure) => {
                    if !reading.wait_logged {
                        log!("effect preview cache: context readback request limit reached; animation frame {index} waits");
                        reading.wait_logged = true;
                    }
                    break;
                }
                Err(error) => {
                    log!("effect preview cache: {error}");
                    for ticket in reading.tickets.iter().flatten() { cx.cancel_texture_readback(*ticket); }
                    self.reading = None;
                    return;
                }
            }
        }
        if reading.captures.iter().any(Option::is_none) { return; }
        let Some(reading) = self.reading.take() else { return };
        let path = preview_cache::path(dir, reading.key);
        let captures: Vec<_> = reading.captures.into_iter().flatten().collect();
        self.save_serial += 1;
        let serial = self.save_serial;
        match cx.task_pool().submit(Class::Background, move || preview_cache::save(&path, serial, captures)) {
            Ok(task) => self.writes.push(task),
            Err(error) => log!("effect preview cache: {error:?}"),
        }
    }

    fn in_flight(&self, key: BlobId) -> bool {
        self.active.iter().any(|active| active.spec().key == key)
    }

    fn animations_in_flight(&self) -> usize {
        self.active.iter().filter(|active| active.animate()).count()
    }

    /// One step of one lane: returns the lane when it is still working.
    fn step(&mut self, cx: &mut Cx2d, active: Active, paint: u64) -> Option<Active> {
        match active {
            Active::Loading { spec, epoch, mut task } => match task.try_take() {
                None => Some(Active::Loading { spec, epoch, task }),
                Some(_) if epoch != self.epoch => None,
                Some(Ok(Some(pixels))) => {
                    let frames: Vec<Texture> = pixels.into_iter().map(|data| Texture::new_with_format(cx, TextureFormat::VecBGRAu8_32 {
                        width: WIDTH, height: HEIGHT, data: Some(data), updated: TextureUpdated::Full,
                    }).label(cx, "library/effect-thumb-frames")).collect();
                    let poster = frames[FRAME_COUNT / 2].clone();
                    self.finish(cx, &spec, Preview::Ready { poster, frames });
                    None
                }
                // Absent, unreadable, or its worker failed: render it instead.
                Some(_) => {
                    self.missing.insert(spec.key);
                    None
                }
            },
            Active::Building { spec, epoch, doc, mut task, animate } => match task.try_take() {
                None => Some(Active::Building { spec, epoch, doc, task, animate }),
                Some(_) if epoch != self.epoch => None,
                Some(Err(error)) => {
                    self.finish(cx, &spec, Preview::Failed(format!("Thumbnail geometry: {error}")));
                    None
                }
                Some(Ok(prebuilt)) => {
                    let bytes = prebuilt.mesh.verts.len().saturating_mul(std::mem::size_of::<f32>())
                        .saturating_add(prebuilt.mesh.idx.len().saturating_mul(std::mem::size_of::<u32>()));
                    if bytes > MAX_GEOMETRY_BYTES {
                        self.finish(cx, &spec, Preview::Failed("Thumbnail geometry exceeds 32 MiB".into()));
                        return None;
                    }
                    let mut view = Box::new(cx.with_vm(|vm| VjFxView::script_new_with_default(vm)));
                    view.set_composite(false);
                    view.set_manual_clock(true);
                    view.set_ring_cap(Some(makepad_stage_vj_fx::effects::time_ring::RING_THUMB_FRAMES));
                    view.install_prebuilt(cx, doc, prebuilt);
                    // A mesh rebuilt every frame is held to the lane's budget.
                    view.set_mesh_cap(view.mesh_high_water().map(|_| MAX_GEOMETRY_BYTES));
                    // Match the donor's silent 120 BPM clock: preroll
                    // first, then advance exactly one frame per capture.
                    // A poster jumps to the midpoint before that step.
                    view.set_bpm(120.0);
                    // Kinetic text: the stand-in feed, built once for every
                    // preview, so a text document shows words.
                    view.set_text_feed(self.text_feed.get_or_insert_with(thumb_inputs::thumb_feed));
                    let history = view.needs_stepped_time();
                    let poster_skip = if animate { 0 } else { FRAME_COUNT / 2 };
                    if !history {
                        view.tick_manual(cx, thumb_inputs::START_TIME + poster_skip as f64 / FPS as f64);
                    }
                    let texture = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 {
                        size: TextureSize::Fixed { width: WIDTH, height: HEIGHT }, initial: true,
                    }).label(cx, "library/effect-thumb-target");
                    Some(Active::Rendering(RenderJob {
                        spec, epoch, view, texture,
                        pass: DrawPass::new_with_name(cx, "effect_thumbnail"),
                        list: DrawList2d::new(cx),
                        blit: cx.with_vm(|vm| DrawVjFxPresent::script_new_with_default(vm)),
                        recorded: None, waits: 0, frames: Vec::with_capacity(FRAME_COUNT), animate,
                        warmup_left: if history { WARMUP_DRAWS } else { 0 },
                        preroll_left: if history { PREROLL_STEPS + poster_skip } else { 0 },
                    }))
                }
            },
            Active::Rendering(mut job) => {
                if job.epoch != self.epoch { return None; }
                if let Some(recorded) = job.recorded {
                    if job.painted(cx, recorded) {
                        if job.warmup_left > 0 {
                            job.warmup_left -= 1;
                        } else if job.preroll_left > 0 {
                            job.preroll_left -= 1;
                        } else {
                            job.frames.push(job.texture.clone());
                            if !job.animate {
                                job.view.release_gpu(cx.cx);
                                self.finish(cx, &job.spec, Preview::Ready { poster: job.texture, frames: Vec::new() });
                                return None;
                            }
                            if job.frames.len() == 1 && !self.finished.contains_key(&job.spec.key) {
                                self.finished.insert(job.spec.key, Preview::Ready {
                                    poster: job.texture.clone(), frames: Vec::new(),
                                });
                                self.changed(cx);
                            }
                            if job.frames.len() == FRAME_COUNT {
                                if self.disk.as_ref().is_some_and(Option::is_some) {
                                    self.missing.remove(&job.spec.key);
                                    self.saves.push_back((job.spec.key, job.frames.clone()));
                                }
                                let poster = job.frames[FRAME_COUNT / 2].clone();
                                // A simulation's state and the scene's targets
                                // are only needed to draw; the frames are kept.
                                job.view.release_gpu(cx.cx);
                                self.finish(cx, &job.spec, Preview::Ready { poster, frames: job.frames });
                                return None;
                            }
                            // Freeze the completed target; only the new target is written.
                            job.texture = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 {
                                size: TextureSize::Fixed { width: WIDTH, height: HEIGHT }, initial: true,
                            }).label(cx, "library/effect-thumb-target");
                        }
                        // Warmup/preroll reuse the discarded snapshot target.
                        // Neither history nor the clock advances until all
                        // producers of that step have painted cleanly.
                        job.recorded = None;
                        job.waits = 0;
                    } else if job.waits >= STALL_WAITS {
                        self.stalled(cx, &job.spec, "Thumbnail render passes did not finish");
                        return None;
                    } else {
                        cx.make_child_pass(&job.pass);
                        job.waits += 1;
                        return Some(Active::Rendering(job));
                    }
                }
                let frame = job.input_frame();
                if self.inputs[frame].is_none() {
                    let pixels = self.input_pixels[frame].take().expect("prepared input frame");
                    let mut upload = |data| Texture::new_with_format(cx, TextureFormat::VecBGRAu8_32 {
                        width: WIDTH, height: HEIGHT, data: Some(data), updated: TextureUpdated::Full,
                    });
                    self.inputs[frame] = Some(Inputs {
                        screen: upload(pixels.screen), deck_a: upload(pixels.deck_a),
                        deck_b: upload(pixels.deck_b), premix: upload(pixels.premix),
                    });
                }
                let inputs = self.inputs[frame].as_ref().expect("uploaded input frame");
                if job.spec.transition {
                    let mix = frame as f32 / (FRAME_COUNT - 1) as f32;
                    // The transition's lever is p3; every other slot keeps
                    // the document's binding.
                    let mut over = [None; USER_SLOTS];
                    if job.view.wants_deck_inputs() {
                        job.view.set_input_texture(0, Some(inputs.deck_a.clone()));
                        job.view.set_input_texture(1, Some(inputs.deck_b.clone()));
                        over[3] = Some(mix);
                    } else {
                        job.view.set_input_texture(0, Some(inputs.premix.clone()));
                        over[3] = Some(1.0 - (2.0 * mix - 1.0).abs());
                    }
                    job.view.set_user_override(over);
                } else if job.view.is_screen_engine() {
                    // Only screen remaps used this vivid card in the donor.
                    // Other families keep the renderer's animated fallback
                    // unbound, so their has_content gate remains false.
                    job.view.set_input_texture(0, Some(inputs.screen.clone()));
                }
                job.view.tick_manual(cx, if job.warmup_left > 0 { 0.0 } else { 1.0 / FPS as f64 });
                let size = dvec2(WIDTH as f64, HEIGHT as f64);
                job.pass.set_size(cx, size);
                job.pass.set_color_texture(cx, &job.texture, DrawPassClearColor::ClearWith(vec4(0.0, 0.0, 0.0, 1.0)));
                cx.make_child_pass(&job.pass);
                cx.begin_pass(&job.pass, Some(1.0));
                job.pass.set_size(cx, size);
                job.list.begin_always(cx);
                cx.begin_root_turtle(size, Layout::flow_overlay());
                let output = job.view.render_live(cx, size);
                if let Some(texture) = &output {
                    job.blit.draw_vars.set_texture(0, texture);
                    job.blit.draw_abs(cx, Rect { pos: dvec2(0.0, 0.0), size });
                }
                cx.end_pass_sized_turtle();
                job.list.end(cx);
                cx.end_pass(&job.pass);
                if output.is_none() {
                    job.view.release_gpu(cx.cx);
                    self.finish(cx, &job.spec, Preview::Failed("Effect produced no thumbnail output".into()));
                    return None;
                }
                job.recorded = Some(paint);
                Some(Active::Rendering(job))
            }
        }
    }

    /// Put the most urgent waiting request on a free lane. False when there
    /// is nothing to take or the worker pool has no room this paint; true
    /// when a lane started or a request was settled without one.
    fn start(&mut self, cx: &mut Cx2d, paint: u64) -> bool {
        let in_flight = self.animations_in_flight();
        if self.retiring.is_none() && self.animation_count() + in_flight >= MAX_ANIMATIONS {
            if let Some(key) = self.evictable(paint) {
                if let Some(Preview::Ready { frames, .. }) = self.finished.get_mut(&key) {
                    frames.clear();
                }
                self.changed(cx);
                self.retiring = Some(self.version);
            }
        }
        let animate = self.retiring.is_none() && self.animation_count() + in_flight < MAX_ANIMATIONS;
        let Some(spec) = self.requests.values()
            .filter(|request| !self.in_flight(request.spec.key))
            .filter(|request| animate || !self.finished.contains_key(&request.spec.key))
            .min_by_key(|request| (request.priority, request.spec.name.clone()))
            .map(|request| request.spec.clone()) else { return false };
        if let Some(error) = &self.input_error {
            self.finish(cx, &spec, Preview::Failed(error.clone()));
            return true;
        }
        if spec.source.len() > MAX_SOURCE_BYTES {
            self.finish(cx, &spec, Preview::Failed("Thumbnail document exceeds 256 KiB".into()));
            return true;
        }
        if animate && !self.missing.contains(&spec.key) {
            if let Some(Some(dir)) = &self.disk {
                let path = preview_cache::path(dir, spec.key);
                match cx.task_pool().submit(Class::Background, move || preview_cache::load(&path)) {
                    Ok(task) => {
                        self.active.push(Active::Loading { spec, epoch: self.epoch, task });
                        return true;
                    }
                    Err(SubmitError::Closed) => { self.missing.insert(spec.key); }
                }
            }
        }
        match VjFxView::parse_for_live(cx, &format!("effect-preview/{}", spec.name), &spec.source) {
            Ok(mut doc) => {
                if admit::doc_target_frames(&doc, (WIDTH as u32, HEIGHT as u32), Some(makepad_stage_vj_fx::effects::time_ring::RING_THUMB_FRAMES)) > MAX_TARGET_FRAMES {
                    self.finish(cx, &spec, Preview::Failed("Thumbnail intermediate targets exceed the preview budget".into()));
                    return true;
                }
                if admit::doc_fixed_bytes(&doc) > MAX_FIXED_BYTES {
                    self.finish(cx, &spec, Preview::Failed("Thumbnail simulation state exceeds the preview budget".into()));
                    return true;
                }
                let engine = VjFxView::take_engine(&mut doc);
                let task = match cx.task_pool().submit(Class::Background, move || prebuild(engine)) {
                    Ok(task) => task,
                    Err(error) => { self.finish(cx, &spec, Preview::Failed(error.to_string())); return true; }
                };
                self.active.push(Active::Building { spec, epoch: self.epoch, doc, task, animate });
            }
            Err(error) => self.finish(cx, &spec, Preview::Failed(error)),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cx() -> Cx { Cx::new(Box::new(|_, _| {})) }

    #[test]
    fn a_stalled_preview_is_queued_again_and_fails_only_after_its_tries() {
        assert_eq!(on_stall(1), Stall::Requeue);
        assert_eq!(on_stall(MAX_TRIES - 1), Stall::Requeue);
        assert_eq!(on_stall(MAX_TRIES), Stall::Fail);
        let mut cx = cx();
        let mut cache = Thumbnails::default();
        let spec = Spec::new("probe", "{ engine: \"tunnel\" }", false);
        cache.request(&spec, 1, 1);
        for _ in 1..MAX_TRIES {
            cache.stalled(&mut cx, &spec, "stuck");
            assert!(cache.requests.contains_key(&spec.key), "still waiting for a lane");
            assert!(cache.preview(spec.key).is_none(), "no error yet");
        }
        cache.stalled(&mut cx, &spec, "stuck");
        assert!(!cache.requests.contains_key(&spec.key));
        assert!(matches!(cache.preview(spec.key), Some(Preview::Failed(why)) if why.contains("stuck")));
        assert_eq!(cache.failed_count(), 1);
    }

    #[test]
    fn retry_puts_every_error_back_in_the_queue_and_keeps_the_good_ones() {
        let mut cx = cx();
        let mut cache = Thumbnails::default();
        let bad = Spec::new("bad", "{ engine: \"tunnel\" }", false);
        let good = Spec::new("good", "{ engine: \"screen\" }", false);
        cache.finish(&mut cx, &bad, Preview::Failed("no output".into()));
        let poster = Texture::new(&mut cx);
        cache.finish(&mut cx, &good, Preview::Ready { poster, frames: Vec::new() });
        cache.request(&bad, 5, 1);
        assert!(!cache.requests.contains_key(&bad.key), "an error is not asked for again by itself");
        let before = cache.version;
        assert_eq!(cache.retry_failed(&mut cx), 1);
        assert!(cache.version != before, "pickers are told");
        assert!(cache.preview(bad.key).is_none());
        assert!(matches!(cache.preview(good.key), Some(Preview::Ready { .. })));
        cache.request(&bad, 6, 1);
        assert!(cache.requests.contains_key(&bad.key), "queued again");
        assert_eq!(cache.retry_failed(&mut cx), 0);
    }

    #[test]
    fn a_finished_preview_forgets_its_stalls() {
        let mut cx = cx();
        let mut cache = Thumbnails::default();
        let spec = Spec::new("probe", "{ engine: \"tunnel\" }", false);
        cache.stalled(&mut cx, &spec, "stuck");
        assert_eq!(cache.tries.get(&spec.key), Some(&1));
        let poster = Texture::new(&mut cx);
        cache.finish(&mut cx, &spec, Preview::Ready { poster, frames: Vec::new() });
        assert!(cache.tries.is_empty());
    }
}
