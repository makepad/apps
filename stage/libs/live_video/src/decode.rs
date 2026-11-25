//! The one long-lived video decode worker.
//!
//! It owns every open `VideoFileDecoder` and the fixed ring of BGRA buffers
//! of every source, and it is the only thread that calls the platform's
//! decoder. The drawing thread talks to it over two bounded lanes and never
//! waits on either; this thread may wait on both.
//!
//! **Clock.** Each playing source's one clock is its [`Transport`]: an
//! unwrapped phase advanced by real elapsed time (free speed or the
//! acknowledged beat clock), mapped to a position by the Once/Loop/Bounce
//! shape. A stall of this thread moves it on by the real time it took. The
//! decoder only follows: a decoder seek never moves the transport, and a
//! transport discontinuity (cue, wrap, range) repositions the decoder once.
//! End of stream holds the last picture; only the transport wraps or stops.
//! Reverse travel is one platform seek per frame of travel at most (the
//! public seek lands on the first frame at-or-after the target after walking
//! the GOP from a keyframe, so its cost is not constant): honestly choppy on
//! long GOPs, bounded to one of our seeks per source per pass. A decoded frame
//! is held (at most one per source) until its time comes; it is never shown
//! early. Catching up is bounded and separate from the clock: a frame
//! behind by more than a period is skipped for the next one, a few times per
//! pass, and a picture behind by more than [`CATCH_UP_SEEK`] is reached by
//! one seek instead of decoding through. When no buffer of the ring is free
//! the frame simply waits: nothing is allocated to catch up. A paused or
//! ended source is not decoded.
//!
//! **Replacement.** An `Open` on a source that plays brings the new file up
//! *beside* it: the old decoder keeps running and its frames keep flowing
//! until the drawing thread has shown the new file's first frame and says
//! `Adopt`. Until then a failure of the new file costs nothing the old one
//! had. Nothing here has a hard timeout on the platform decoder: a call
//! that blocks blocks this thread, and the drawing thread notices only the
//! thread's exit or a lane that closed.

use crate::source::{ControlSnapshot, SourceId, VideoBeatClock, VideoSource, WorkerCommand, WorkerResult};
use makepad_stage_asset_stream::{video_size_allowed, FRAME_RING, MAX_VIDEO_LONG_SIDE, MAX_VIDEO_SHORT_SIDE};
use crate::transport::Transport;
use makepad_widgets::makepad_platform::video_file::nv12::nv12_to_bgra_u32;
use makepad_widgets::makepad_platform::video_file::{DecodedVideoFrame, VideoColor, VideoFileDecoder};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Commands taken per pass, so a flood of control writes cannot starve the
/// clocks; what is left waits for the next pass, in order.
const COMMANDS_PER_PASS: usize = 64;
/// Decodes one source may do in one pass: the frame due plus late ones
/// skipped on the way to it.
const DECODES_PER_SOURCE: usize = 4;
/// The longest a pass waits for a command while something plays.
const PLAYING_PARK: Duration = Duration::from_millis(20);
/// While nothing plays.
const IDLE_PARK: Duration = Duration::from_millis(250);
const TICKS_PER_SECOND: i64 = 10_000_000;
/// A picture behind the clock by more than this is reached by a seek.
const CATCH_UP_SEEK: i64 = TICKS_PER_SECOND;
/// When the container does not say: 25 frames per second.
const DEFAULT_PERIOD: i64 = TICKS_PER_SECOND / 25;

static TYPED_INPUT_ID: AtomicU64 = AtomicU64::new(0);

/// The path the platform demuxer opens, typed by extension. The demuxer
/// takes the container from the path's extension, and an asset-cache
/// object is named by its digest: an otherwise valid clip is reported as
/// having no video track. Such a source, and only such a source, is opened
/// through a hard link that carries the extension, beside (outside) the
/// cache's content-addressed `objects/` tree; a link does not duplicate a
/// clip, and no copy is ever made. The same pattern as the audio decoder's
/// input. The link is owned here, with the decoder, and removed with it,
/// after every reopen and seek has stopped.
struct TypedInput {
    path: String,
    link: Option<PathBuf>,
}

impl TypedInput {
    fn prepare(source: &Path, container: Option<&str>) -> Result<Self, String> {
        if !source.is_file() {
            return Err(format!("the file is not there: {}", source.display()));
        }
        let named = source.extension().and_then(|value| value.to_str()).is_some_and(|value| !value.is_empty());
        if named {
            if let Some(path) = source.to_str() {
                return Ok(Self { path: path.to_string(), link: None });
            }
        }
        let extension = container.unwrap_or("mp4");
        if extension.is_empty() || extension.len() > 12 || !extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err("the video container extension is invalid".into());
        }
        // Cache paths are `<root>/objects/<prefix>/<digest>`: the link goes
        // under `<root>/decoder-input/`, on the cache's own volume where
        // linking works. Any other nameless file gets a private sibling
        // directory.
        let parent = source.parent().ok_or_else(|| "the file's path has no parent".to_string())?;
        let link_dir = match parent.parent() {
            Some(objects) if objects.file_name().is_some_and(|name| name == "objects") => objects.parent().unwrap_or(parent).join("decoder-input"),
            _ => parent.join(".makepad-decoder-input"),
        };
        std::fs::create_dir_all(&link_dir).map_err(|error| format!("create the decoder input directory: {error}"))?;
        let ticket = TYPED_INPUT_ID.fetch_add(1, Ordering::Relaxed);
        let link = link_dir.join(format!("video-{}-{ticket}.{extension}", std::process::id()));
        std::fs::hard_link(source, &link).map_err(|error| format!("create the typed decoder link: {error}"))?;
        let Some(path) = link.to_str().map(str::to_string) else {
            let _ = std::fs::remove_file(&link);
            return Err(format!("the decoder path is not text: {}", link.display()));
        };
        Ok(Self { path, link: Some(link) })
    }
}

impl Drop for TypedInput {
    fn drop(&mut self) {
        if let Some(link) = self.link.take() {
            let _ = std::fs::remove_file(link);
        }
    }
}

/// What a source's pictures come from: the platform's decoder over a
/// file, or frames held in memory (a sprite's), played the same way.
enum Decoder {
    File(VideoFileDecoder),
    Frames { clip: Arc<crate::source::FrameClip>, next: usize, period_100ns: i64 },
}

impl Decoder {
    fn next_frame(&mut self) -> Result<Option<DecodedVideoFrame>, String> {
        match self {
            Decoder::File(decoder) => decoder.next_frame().map_err(|error| error.to_string()),
            Decoder::Frames { clip, next, period_100ns } => {
                let Some(nv12) = clip.nv12.get(*next) else { return Ok(None) };
                let frame = DecodedVideoFrame { pts_100ns: *next as i64 * *period_100ns, width: clip.width, height: clip.height, nv12: nv12.to_vec(), color: VideoColor::BT709 };
                *next += 1;
                Ok(Some(frame))
            }
        }
    }

    fn seek(&mut self, to_100ns: i64) -> Result<(), String> {
        match self {
            Decoder::File(decoder) => decoder.seek(to_100ns).map_err(|error| error.to_string()),
            Decoder::Frames { clip, next, period_100ns } => {
                *next = ((to_100ns.max(0) / (*period_100ns).max(1)) as usize).min(clip.nv12.len());
                Ok(())
            }
        }
    }
}

/// An open file with its ring.
struct Open {
    source: Arc<VideoSource>,
    sequence: u64,
    decoder: Decoder,
    /// The typed path the decoder was opened on, and reopens on at every
    /// seek (none for frames in memory). Held for its removal only:
    /// declared after the decoder, so it is dropped after it.
    _input: Option<TypedInput>,
    width: u32,
    height: u32,
    period_100ns: i64,
    duration_100ns: i64,
    /// Free BGRA buffers of the ring.
    free: Vec<Vec<u32>>,
    /// Buffers of the ring that are out (on the lane or in the texture).
    out: usize,
}

impl Open {
    fn open(sequence: u64, source: Arc<VideoSource>) -> Result<Self, String> {
        if let Some(clip) = source.frames.clone() {
            let (width, height) = (clip.width, clip.height);
            if !video_size_allowed(width, height) {
                return Err(format!("the frames are {width}x{height}; even sizes up to {MAX_VIDEO_LONG_SIDE}x{MAX_VIDEO_SHORT_SIDE} (either way round) can be played"));
            }
            if clip.nv12.is_empty() {
                return Err("the clip has no frames".into());
            }
            source.lease().shrink_to(width, height);
            let period_100ns = if clip.fps > 0.0 { ((TICKS_PER_SECOND as f64 / clip.fps) as i64).max(1) } else { DEFAULT_PERIOD };
            let duration_100ns = period_100ns * clip.nv12.len() as i64;
            let pixels = width as usize * height as usize;
            let free = (0..FRAME_RING).map(|_| vec![0u32; pixels]).collect();
            let decoder = Decoder::Frames { clip, next: 0, period_100ns };
            return Ok(Self { source, sequence, decoder, _input: None, width, height, period_100ns, duration_100ns, free, out: 0 });
        }
        let input = TypedInput::prepare(&source.path, source.container)?;
        let file = VideoFileDecoder::open(&input.path).map_err(|error| error.to_string())?;
        let info = file.info().clone();
        let decoder = Decoder::File(file);
        let (width, height) = (info.width, info.height);
        if width == 0 || height == 0 || width.max(height) > MAX_VIDEO_LONG_SIDE || width.min(height) > MAX_VIDEO_SHORT_SIDE {
            return Err(format!("the picture is {width}x{height}; up to {MAX_VIDEO_LONG_SIDE}x{MAX_VIDEO_SHORT_SIDE} (either way round) can be played"));
        }
        if width % 2 != 0 || height % 2 != 0 {
            return Err(format!("the picture is {width}x{height}; an odd dimension cannot be converted"));
        }
        source.lease().shrink_to(width, height);
        let period_100ns = if info.fps_num > 0 && info.fps_den > 0 {
            (info.fps_den as i64 * TICKS_PER_SECOND / info.fps_num as i64).max(1)
        } else {
            DEFAULT_PERIOD
        };
        let pixels = width as usize * height as usize;
        let free = (0..FRAME_RING).map(|_| vec![0u32; pixels]).collect();
        Ok(Self { source, sequence, decoder, _input: Some(input), width, height, period_100ns, duration_100ns: info.duration_100ns.max(0), free, out: 0 })
    }

    fn pixels(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Convert `frame` into a free buffer and send it. `Ok(Err(frame))`
    /// when no buffer is free: the caller holds the frame.
    fn present(&mut self, id: SourceId, frame: DecodedVideoFrame, candidate: bool, results: &SyncSender<WorkerResult>) -> Result<Result<(), DecodedVideoFrame>, String> {
        if frame.width != self.width || frame.height != self.height {
            return Err(format!("a frame is {}x{} in a {}x{} file", frame.width, frame.height, self.width, self.height));
        }
        let Some(mut buffer) = self.free.pop() else { return Ok(Err(frame)) };
        // Matrix and range only: this legacy path converts on the CPU, so
        // other primaries and HDR transfers show untransformed (the reader
        // path draws them on the GPU in full).
        nv12_to_bgra_u32(&frame.nv12, frame.width, frame.height, frame.color, &mut buffer);
        self.out += 1;
        let result = WorkerResult::Frame {
            id,
            sequence: self.sequence,
            pts_100ns: frame.pts_100ns,
            width: self.width,
            height: self.height,
            buffer,
            source: self.source.clone(),
            candidate,
        };
        results.send(result).map_err(|_| "the drawing thread is gone".to_string())?;
        Ok(Ok(()))
    }

    /// Whether a buffer back from the drawing thread was decoded for this
    /// file: the same open (sequence) of the same source.
    fn owns(&self, sequence: u64, source: &Arc<VideoSource>) -> bool {
        self.sequence == sequence && Arc::ptr_eq(&self.source, source)
    }

    /// A buffer of this file back from the drawing thread rejoins the ring,
    /// which never holds more than `FRAME_RING`.
    fn recycle(&mut self, buffer: Vec<u32>) {
        if buffer.len() == self.pixels() && self.out > 0 && self.free.len() + self.out <= FRAME_RING {
            self.out -= 1;
            self.free.push(buffer);
        }
    }
}

struct Playing {
    open: Open,
    transport: Transport,
    /// One decoded frame waiting for its time.
    ahead: Option<DecodedVideoFrame>,
    /// Show the next decoded frame whatever the clock says: after a
    /// reposition, so a paused clip shows where it was cued to.
    show_next: bool,
    /// The decoder reached its end since the last reposition: the last
    /// picture holds; the transport alone wraps or stops.
    eos: bool,
    /// PTS of the last picture sent.
    shown: Option<i64>,
    failed: bool,
}

#[derive(Default)]
struct Slot {
    playing: Option<Playing>,
    candidate: Option<Open>,
    controls: ControlSnapshot,
    cue_count: u32,
    /// The newest accepted clock of the playing or candidate sequence.
    clock: Option<(u64, VideoBeatClock)>,
    /// A seek for the candidate sequence, applied at its `Adopt`.
    pending_seek: Option<(u64, f64)>,
}

/// Move the decoder only; the transport is untouched.
fn reposition(playing: &mut Playing, to_100ns: i64) -> Result<(), String> {
    let duration = playing.open.duration_100ns;
    let to = if duration > 0 { to_100ns.clamp(0, duration) } else { to_100ns.max(0) };
    playing.open.decoder.seek(to).map_err(|error| error.to_string())?;
    playing.ahead = None;
    playing.eos = false;
    playing.show_next = true;
    Ok(())
}

/// `true` to stop.
fn handle(command: WorkerCommand, slots: &mut BTreeMap<SourceId, Slot>, results: &SyncSender<WorkerResult>) -> bool {
    match command {
        WorkerCommand::Open { id, sequence, source } => {
            let slot = slots.entry(id).or_default();
            if let Some(old) = slot.candidate.take() {
                // Cannot happen while the owner keeps one command pending
                // per identity; settled all the same.
                let _ = results.send(WorkerResult::Failed { id, sequence: old.sequence, reason: "superseded".into() });
            }
            let failed = |reason: String| WorkerResult::Failed { id, sequence, reason };
            let result = match Open::open(sequence, source) {
                Ok(mut open) => {
                    let opened = WorkerResult::Opened { id, sequence, duration_100ns: open.duration_100ns };
                    if results.send(opened).is_err() {
                        return true;
                    }
                    // The first frame is the candidate: shown by the drawing
                    // thread, answered with `Adopt`.
                    match open.decoder.next_frame() {
                        Ok(Some(frame)) => match open.present(id, frame, true, results) {
                            Ok(Ok(())) => {
                                slot.candidate = Some(open);
                                None
                            }
                            // A fresh ring always has a free buffer.
                            Ok(Err(_)) => Some(failed("no frame buffer was free".into())),
                            Err(reason) => Some(failed(reason)),
                        },
                        Ok(None) => Some(failed("the file has no picture".into())),
                        Err(error) => Some(failed(error.to_string())),
                    }
                }
                Err(reason) => Some(failed(reason)),
            };
            if let Some(result) = result {
                if results.send(result).is_err() {
                    return true;
                }
            }
        }
        WorkerCommand::Adopt { id, sequence } => {
            if let Some(slot) = slots.get_mut(&id) {
                if slot.candidate.as_ref().is_some_and(|candidate| candidate.sequence == sequence) {
                    let open = slot.candidate.take().expect("checked above");
                    // The old file, its decoder and its free buffers go here;
                    // its frames still out come back and are dropped by
                    // `recycle`. Only this sequence's clock and seek carry
                    // over; an earlier cue is never replayed on it.
                    let now = Instant::now();
                    let mut transport = Transport::new(open.duration_100ns, open.period_100ns, slot.controls, now);
                    match slot.clock.take() {
                        Some((clock_sequence, clock)) if clock_sequence == sequence => {
                            transport.set_clock(now, clock);
                            slot.clock = Some((clock_sequence, clock));
                        }
                        _ => {}
                    }
                    if let Some((seek_sequence, seconds)) = slot.pending_seek.take() {
                        if seek_sequence == sequence {
                            transport.cue(now, seconds);
                        }
                    }
                    slot.playing = Some(Playing { open, transport, ahead: None, show_next: false, eos: false, shown: None, failed: false });
                }
            }
        }
        WorkerCommand::Close { id, sequence } => {
            slots.remove(&id);
            if results.send(WorkerResult::Closed { id, sequence }).is_err() {
                return true;
            }
        }
        WorkerCommand::Controls { id, snapshot } => {
            // Applied at arrival: the time before it ran at the old controls.
            let slot = slots.entry(id).or_default();
            slot.controls = snapshot;
            if let Some(playing) = slot.playing.as_mut() {
                playing.transport.set_controls(Instant::now(), snapshot);
            }
        }
        WorkerCommand::BeatClock { id, sequence, clock } => {
            let slot = slots.entry(id).or_default();
            let live = slot.playing.as_ref().is_some_and(|playing| playing.open.sequence == sequence);
            if live || slot.candidate.as_ref().is_some_and(|candidate| candidate.sequence == sequence) {
                slot.clock = Some((sequence, clock));
                if let Some(playing) = slot.playing.as_mut().filter(|_| live) {
                    playing.transport.set_clock(Instant::now(), clock);
                }
            }
        }
        WorkerCommand::Seek { id, sequence, seconds, controls } => {
            let slot = slots.entry(id).or_default();
            if let Some(playing) = slot.playing.as_mut().filter(|playing| playing.open.sequence == sequence) {
                let now = Instant::now();
                // The range and mode accepted before the cue apply first; the
                // renderer's later identical `Controls` is then a no-op.
                if let Some(controls) = controls.filter(|controls| *controls != slot.controls) {
                    slot.controls = controls;
                    playing.transport.set_controls(now, controls);
                }
                playing.transport.cue(now, seconds);
            } else if slot.candidate.as_ref().is_some_and(|candidate| candidate.sequence == sequence) {
                slot.pending_seek = Some((sequence, seconds));
            }
        }
        WorkerCommand::Cue { id, count, at } => {
            let slot = slots.entry(id).or_default();
            if count > slot.cue_count {
                slot.cue_count = count;
                if let Some(playing) = slot.playing.as_mut() {
                    playing.transport.cue(Instant::now(), at as f64);
                }
            }
        }
        WorkerCommand::Recycle { id, sequence, source, buffer } => {
            // Only the file it was decoded for takes it back; a buffer of
            // one this identity played before, or of a source this worker
            // never opened, is dropped here with its share of the lease.
            if let Some(slot) = slots.get_mut(&id) {
                if let Some(playing) = slot.playing.as_mut().filter(|playing| playing.open.owns(sequence, &source)) {
                    playing.open.recycle(buffer);
                } else if let Some(candidate) = slot.candidate.as_mut().filter(|candidate| candidate.owns(sequence, &source)) {
                    candidate.recycle(buffer);
                }
            }
        }
    }
    false
}

/// One source's clock and picture for this pass. Returns how long until
/// its held frame is due, if one is held.
fn step(id: SourceId, slot: &mut Slot, now: Instant, results: &SyncSender<WorkerResult>) -> Result<Option<Duration>, ()> {
    let Some(playing) = slot.playing.as_mut() else { return Ok(None) };
    if playing.failed {
        return Ok(None);
    }
    playing.transport.advance(now);
    if let Some(snapshot) = playing.transport.publish(now) {
        let position = WorkerResult::Position { id, sequence: playing.open.sequence, snapshot };
        match results.try_send(position) {
            Ok(()) => playing.transport.mark_published(snapshot, now),
            // Dropped: the next pass publishes again; the transport stays
            // authoritative and nothing queues.
            Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Disconnected(_)) => return Err(()),
        }
    }
    let period = playing.open.period_100ns;
    // The transport may rest exactly at OUT or the clip's end; the decoder
    // is aimed no later than the last displayable frame, so a Once end or a
    // Bounce apex never seeks past the stream into no picture.
    let duration = playing.open.duration_100ns;
    let last = if duration > 0 { (duration - period).max(0) } else { i64::MAX };
    let target = ((playing.transport.position() * TICKS_PER_SECOND as f64) as i64).min(last);
    let rate = playing.transport.position_rate();
    let mut failure: Option<String> = None;
    let mut seeks = 0;
    if playing.transport.take_jump() {
        // A cue, wrap or range change: reposition the decoder once there.
        seeks += 1;
        if let Err(reason) = reposition(playing, target) {
            failure = Some(reason);
        }
    } else if rate < 0.0 && playing.shown.map_or(true, |pts| target < pts - period || target > pts + period) {
        // Reverse: one seek per frame of travel, at most one per pass.
        seeks += 1;
        if let Err(reason) = reposition(playing, target) {
            failure = Some(reason);
        }
    }
    let mut due_in = None;
    let mut decodes = 0;
    while failure.is_none() {
        if playing.eos || (rate <= 0.0 && !playing.show_next) {
            break;
        }
        if playing.ahead.is_none() {
            if decodes >= DECODES_PER_SOURCE {
                break;
            }
            decodes += 1;
            match playing.open.decoder.next_frame() {
                Ok(Some(frame)) => playing.ahead = Some(frame),
                Ok(None) => {
                    // End of stream: the last picture holds. The transport
                    // learns an unknown end here and wraps or stops itself.
                    playing.eos = true;
                    playing.show_next = false;
                    let end = playing.shown.unwrap_or(target) + period;
                    playing.transport.learn_end(now, end as f64 / TICKS_PER_SECOND as f64);
                    break;
                }
                Err(error) => {
                    failure = Some(error.to_string());
                    break;
                }
            }
        }
        let pts = playing.ahead.as_ref().expect("filled above").pts_100ns;
        if pts > target && !playing.show_next {
            // A future picture: held, never shown early.
            let wait = (pts - target) as f64 / TICKS_PER_SECOND as f64 / rate.max(1e-3);
            due_in = Some(Duration::from_secs_f64(wait.clamp(0.0, 0.25)));
            break;
        }
        let behind = target - pts;
        if behind > CATCH_UP_SEEK && !playing.show_next {
            // Far behind (this thread stalled): one seek reaches the clock.
            if seeks > 0 {
                break;
            }
            seeks += 1;
            match reposition(playing, target) {
                Ok(()) => continue,
                Err(reason) => {
                    failure = Some(reason);
                    break;
                }
            }
        }
        if behind > period && !playing.show_next && decodes < DECODES_PER_SOURCE {
            // Behind by more than a frame: skip it for the next one.
            playing.ahead = None;
            continue;
        }
        let frame = playing.ahead.take().expect("checked above");
        match playing.open.present(id, frame, false, results) {
            Ok(Ok(())) => {
                playing.shown = Some(pts);
                playing.show_next = false;
                break;
            }
            Ok(Err(frame)) => {
                // No buffer free: hold this frame; nothing grows.
                playing.ahead = Some(frame);
                due_in = Some(PLAYING_PARK);
                break;
            }
            Err(reason) => failure = Some(reason),
        }
    }
    if let Some(reason) = failure {
        let sequence = playing.open.sequence;
        playing.failed = true;
        playing.ahead = None;
        if results.send(WorkerResult::Failed { id, sequence, reason }).is_err() {
            return Err(());
        }
    }
    Ok(due_in)
}

pub(crate) fn worker_loop(commands: Receiver<WorkerCommand>, results: SyncSender<WorkerResult>) {
    let mut slots: BTreeMap<SourceId, Slot> = BTreeMap::new();
    let mut park = IDLE_PARK;
    loop {
        // 1. Commands: wait for the first, take a bounded number more.
        match commands.recv_timeout(park) {
            Ok(command) => {
                if handle(command, &mut slots, &results) {
                    return;
                }
                for _ in 1..COMMANDS_PER_PASS {
                    match commands.try_recv() {
                        Ok(command) => {
                            if handle(command, &mut slots, &results) {
                                return;
                            }
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }

        // 2. Clocks and pictures, every source once, bounded each.
        let now = Instant::now();
        let mut next_due: Option<Duration> = None;
        let mut anything_plays = false;
        for (id, slot) in slots.iter_mut() {
            if slot.controls.play && slot.playing.as_ref().is_some_and(|playing| !playing.failed && !playing.transport.done()) {
                anything_plays = true;
            }
            match step(*id, slot, now, &results) {
                Ok(Some(due)) => next_due = Some(next_due.map_or(due, |sooner| sooner.min(due))),
                Ok(None) => {}
                Err(()) => return,
            }
        }
        park = match next_due {
            Some(due) => due.max(Duration::from_millis(1)).min(PLAYING_PARK),
            None if anything_plays => PLAYING_PARK,
            None => IDLE_PARK,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::FrameClip;

    #[test]
    fn frames_in_memory_play_in_order_and_seek_to_their_time() {
        let clip = Arc::new(FrameClip { width: 2, height: 2, fps: 4.0, nv12: (0..3u8).map(|n| Arc::from(vec![n; 6].into_boxed_slice())).collect() });
        let mut decoder = Decoder::Frames { clip, next: 0, period_100ns: TICKS_PER_SECOND / 4 };
        let first = decoder.next_frame().unwrap().unwrap();
        assert_eq!((first.pts_100ns, first.nv12[0]), (0, 0));
        assert_eq!(decoder.next_frame().unwrap().unwrap().nv12[0], 1);
        decoder.seek(TICKS_PER_SECOND / 2).unwrap();
        let third = decoder.next_frame().unwrap().unwrap();
        assert_eq!((third.pts_100ns, third.nv12[0]), (TICKS_PER_SECOND / 2, 2));
        assert!(decoder.next_frame().unwrap().is_none(), "the end of the clip");
    }
}
