//! The owner clock of a node's ACTIVE reader source: the same [`Transport`]
//! math as a legacy file (once/loop/bounce, reverse, IN/OUT, beats), driven
//! by the renderer tick's platform seconds, never by frame arrival. It
//! advances on every renderer tick, whether or not a legacy decoder exists.
//!
//! The clock starts from the source's canonical timeline snapshot (the one
//! its reservation was finished with: time base, caps, state), so a
//! completed file plays with no further publication; later publications are
//! accepted only as exact retries or valid successors.
//!
//! One allocator numbers the source's read discontinuities (`ReadTag::
//! seek_serial`) once it is adopted: seeded with the adopted candidate's
//! admitted serial, advanced (checked, never reused) by every seek, cue,
//! mode/range/beat change, wrap or clamp, link, follow discontinuity and
//! unlink. Every command needing a number is refused before it mutates
//! anything when none is left; an automatic exhaustion stops the clock and
//! the caller fences.
//!
//! While linked the clock does not integrate: the leader's accepted
//! authority observation is the target, readable or waiting, never clamped
//! onto another frame. Unlinking re-anchors at exactly the painted frame.
//!
//! The clock advances on platform seconds. On native, a native `Instant` is
//! sampled with them at the start of each renderer tick only to map beat
//! samples onto this clock; that mapping is as good as the pairing skew and
//! the drift between the clocks since that tick.

use crate::source::{
    ControlSnapshot, ReaderAuthority, ReaderLeader, ReaderTransportState, ReaderVideoSourceIdentity, ShownFrame, VideoBeatClock,
};
use crate::transport::{Seconds, Transport};
use makepad_stage_asset_stream::{AuthoritySnapshot, TimelineSnapshot};
use std::sync::Arc;

/// One frame at 25 fps, in 100 ns: used only when the source's caps declare
/// no frame rate.
const FALLBACK_PERIOD_100NS: i64 = 10_000_000 / 25;

const LINKED: &str = "a standalone reader source: it follows DJ; unlink first";
const EXHAUSTED: &str = "a reader source whose seek serials are not exhausted";

pub(crate) struct ReaderClock {
    source: ReaderVideoSourceIdentity,
    authority: ReaderAuthority,
    serial: u64,
    exhausted: bool,
    /// The painted frame's own timeline tick the clock starts from.
    anchor: i64,
    /// The accepted timeline publication: the source's canonical initial
    /// snapshot, then only exact retries or valid successors of it.
    timeline: Arc<TimelineSnapshot>,
    controls: ControlSnapshot,
    /// Built at the first tick after adoption or unlinking.
    transport: Option<Transport<Seconds>>,
    now: Option<Seconds>,
    /// The platform seconds and native instant sampled together at the last
    /// tick: the only mapping of a `VideoBeatClock` onto this clock.
    #[cfg(not(target_arch = "wasm32"))]
    pair: Option<(Seconds, std::time::Instant)>,
    /// The one accepted follow record while linked.
    follow: Option<Followed>,
}

/// An accepted `Follow`, whole: a retry must repeat all of it.
#[derive(Clone, Debug, PartialEq)]
struct Followed {
    authority: AuthoritySnapshot,
    frontier: Arc<TimelineSnapshot>,
    discontinuity: bool,
}

/// Same media, time base, caps and origin (an index's store, or the file).
fn same_source(a: &TimelineSnapshot, b: &TimelineSnapshot) -> bool {
    use makepad_stage_asset_stream::Origin;
    let origin = match (&a.origin, &b.origin) {
        (Origin::Indexed { store: x, .. }, Origin::Indexed { store: y, .. }) => x == y,
        (x @ Origin::SingleFile { .. }, y @ Origin::SingleFile { .. }) => x == y,
        _ => false,
    };
    origin && a.media == b.media && a.time_base == b.time_base && a.audio == b.audio && a.video == b.video
}

/// `a` and `b` are publications of one timeline in either order: equal
/// under one publication, otherwise the later a valid successor of the other.
fn related(a: &TimelineSnapshot, b: &TimelineSnapshot) -> bool {
    match a.publication.cmp(&b.publication) {
        std::cmp::Ordering::Equal => a == b,
        std::cmp::Ordering::Less => a.check_successor(b).is_ok(),
        std::cmp::Ordering::Greater => b.check_successor(a).is_ok(),
    }
}

/// Controls that change how the path maps onto the picture: a change is a
/// discontinuity. `play` and `speed` only change its velocity.
fn remaps(old: &ControlSnapshot, new: &ControlSnapshot) -> bool {
    old.loop_in.to_bits() != new.loop_in.to_bits()
        || old.loop_out.to_bits() != new.loop_out.to_bits()
        || old.loop_enabled != new.loop_enabled
        || old.reverse != new.reverse
        || old.bounce != new.bounce
        || old.loop_beats.to_bits() != new.loop_beats.to_bits()
}

impl ReaderClock {
    /// A candidate adopted at its painted frame `shown`, with the canonical
    /// `timeline` its source was finished with; `serial` is the newest serial
    /// admitted for it, which the owner continues from.
    pub fn adopted(source: ReaderVideoSourceIdentity, timeline: Arc<TimelineSnapshot>, shown: &ShownFrame, serial: u64) -> Self {
        Self {
            source,
            authority: ReaderAuthority::Standalone,
            serial: serial.max(shown.tag.seek_serial),
            exhausted: false,
            anchor: shown.info.at,
            timeline,
            controls: ControlSnapshot::default(),
            transport: None,
            now: None,
            #[cfg(not(target_arch = "wasm32"))]
            pair: None,
            follow: None,
        }
    }

    pub fn source(&self) -> ReaderVideoSourceIdentity {
        self.source
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn exhausted(&self) -> bool {
        self.exhausted
    }

    pub fn linked(&self) -> bool {
        matches!(self.authority, ReaderAuthority::Linked(_))
    }

    pub fn controls(&self) -> ControlSnapshot {
        self.controls
    }

    /// Whether one more discontinuity can be numbered.
    fn can_number(&self) -> Result<(), &'static str> {
        if self.exhausted || self.serial == u64::MAX { Err(EXHAUSTED) } else { Ok(()) }
    }

    /// Number a discontinuity. Callers of commands checked [`Self::
    /// can_number`] first; an automatic one that cannot be numbered stops
    /// the clock. Either way the caller fences.
    fn number(&mut self) {
        match self.serial.checked_add(1) {
            Some(next) => self.serial = next,
            None => {
                self.exhausted = true;
                self.transport = None;
            }
        }
    }

    fn seconds(&self, tick: u64) -> Option<f64> {
        let base = self.timeline.time_base;
        base.is_valid().then(|| tick as f64 * base.num as f64 / base.den as f64).filter(|s| s.is_finite())
    }

    fn window(&self) -> Option<(f64, f64, bool)> {
        let timeline = &self.timeline;
        Some((self.seconds(timeline.retained_start)?, self.seconds(timeline.committed_end)?, timeline.state.is_terminal()))
    }

    /// The source's declared frame period, 100 ns.
    fn period(&self) -> i64 {
        match self.timeline.video {
            Some(caps) if caps.fps_num > 0 && caps.fps_den > 0 => ((10_000_000u64 * caps.fps_den as u64) / caps.fps_num as u64).clamp(1, i64::MAX as u64) as i64,
            _ => FALLBACK_PERIOD_100NS,
        }
    }

    /// The transport, built at the anchor once a tick time exists.
    fn build(&mut self) {
        if self.transport.is_some() || self.exhausted || self.linked() {
            return;
        }
        let tick = u64::try_from(self.anchor.max(0)).unwrap_or(0);
        let (Some(now), Some((floor, end, complete)), Some(start)) = (self.now, self.window(), self.seconds(tick)) else { return };
        let mut transport = Transport::new(0, self.period(), self.controls, now);
        transport.set_extent(now, floor, end, complete);
        transport.cue(now, start);
        // Starting where the picture already is: not a discontinuity.
        transport.take_jump();
        self.transport = Some(transport);
    }

    /// One renderer tick at platform `now`, with the node's controls (a
    /// wire may drive them) and, on native, the instant sampled with it.
    /// `true`: the caller fences the active want (a discontinuity, or an
    /// automatic exhaustion).
    pub fn tick(&mut self, now: f64, controls: ControlSnapshot, instant: Option<std::time::Instant>) -> bool {
        if !now.is_finite() {
            return false;
        }
        let now = Seconds(self.now.map_or(now, |last| last.0.max(now)));
        self.now = Some(now);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(instant) = instant {
            self.pair = Some((now, instant));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = instant;
        if self.exhausted || self.linked() {
            // Linked: no integration; controls are applied again from the
            // bank when the source is standalone.
            self.controls = controls;
            return false;
        }
        self.build();
        let old = self.controls;
        self.controls = controls;
        let Some(transport) = self.transport.as_mut() else { return false };
        if old != controls {
            transport.set_controls(now, controls);
        }
        transport.advance(now);
        let jumped = transport.take_jump();
        if jumped || remaps(&old, &controls) {
            self.number();
            return true;
        }
        false
    }

    /// Controls accepted by a command or a direct write: validated, then
    /// applied at once. `Ok(true)`: a discontinuity was numbered.
    pub fn apply_controls(&mut self, controls: ControlSnapshot) -> Result<bool, &'static str> {
        if self.linked() {
            return Err(LINKED);
        }
        let remap = remaps(&self.controls, &controls);
        if remap {
            self.can_number()?;
        } else if self.exhausted {
            return Err(EXHAUSTED);
        }
        if let (Some(now), Some(transport)) = (self.now, self.transport.as_mut()) {
            transport.set_controls(now, controls);
            transport.take_jump();
        }
        self.controls = controls;
        if remap {
            self.number();
        }
        Ok(remap)
    }

    /// A newer publication of the source's timeline. An identical one is a
    /// retry; one of the same publication with other content, an older one
    /// or an invalid successor is refused. `Ok(true)`: a discontinuity (the
    /// retained start passed the position).
    pub fn extent(&mut self, snapshot: Arc<TimelineSnapshot>) -> Result<bool, &'static str> {
        if *snapshot == *self.timeline {
            return Ok(false);
        }
        if snapshot.publication == self.timeline.publication {
            return Err("a new publication of the source's timeline, not other content under the same one");
        }
        self.timeline.check_successor(&snapshot).map_err(|_| "a valid successor of the accepted timeline publication")?;
        let (Some(floor), Some(end)) = (self.seconds(snapshot.retained_start), self.seconds(snapshot.committed_end)) else {
            return Err("a timeline whose frontier converts to finite seconds");
        };
        // A clamp could need a number: sure of one before anything changes.
        let clamp = !self.linked() && self.transport.as_ref().is_some_and(|transport| transport.position() < floor);
        if clamp {
            self.can_number()?;
        }
        let complete = snapshot.state.is_terminal();
        self.timeline = snapshot;
        let Some(now) = self.now else { return Ok(false) };
        let linked = self.linked();
        let Some(transport) = self.transport.as_mut() else { return Ok(false) };
        transport.set_extent(now, floor, end, complete);
        let jumped = transport.take_jump();
        if !linked && jumped {
            self.number();
            return Ok(true);
        }
        Ok(false)
    }

    fn standalone_transport(&mut self) -> Result<(Seconds, &mut Transport<Seconds>), &'static str> {
        if self.linked() {
            return Err(LINKED);
        }
        let now = self.now.ok_or("a reader clock that has ticked")?;
        let transport = self.transport.as_mut().ok_or("a reader clock whose timeline converts to seconds")?;
        Ok((now, transport))
    }

    /// Jump to `seconds`: always a discontinuity.
    pub fn seek(&mut self, seconds: f64) -> Result<(), &'static str> {
        if !seconds.is_finite() {
            return Err("a finite seek position");
        }
        self.can_number()?;
        let (now, transport) = self.standalone_transport()?;
        transport.cue(now, seconds);
        transport.take_jump();
        self.number();
        Ok(())
    }

    /// A beat clock sample, mapped through the platform/native pair sampled
    /// at the last tick; a sample observed after that tick is allowed. The
    /// mapping is exact up to the drift between the two clocks since that
    /// tick.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn clock(&mut self, clock: VideoBeatClock) -> Result<(), &'static str> {
        let (seconds, instant) = self.pair.ok_or("a reader clock that has ticked")?;
        let observed = if clock.observed_at >= instant {
            seconds.0 + clock.observed_at.duration_since(instant).as_secs_f64()
        } else {
            seconds.0 - instant.duration_since(clock.observed_at).as_secs_f64()
        };
        if !observed.is_finite() {
            return Err("a beat clock observation that maps onto the tick clock");
        }
        let (now, transport) = self.standalone_transport()?;
        let sample = crate::transport::BeatSample { beats: clock.beats, bpm: clock.bpm, playing: clock.playing, epoch: clock.epoch, observed_at: Seconds(observed.max(0.0)) };
        transport.set_beat(now, sample);
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    pub fn clock(&mut self, _clock: VideoBeatClock) -> Result<(), &'static str> {
        Err("a platform with a native Instant: the reader beat clock is unsupported here")
    }

    /// Follow `leader`. The same leader again is a retry. `Ok(true)`: a
    /// discontinuity was numbered.
    pub fn link(&mut self, leader: ReaderLeader) -> Result<bool, &'static str> {
        if self.authority == ReaderAuthority::Linked(leader) {
            return Ok(false);
        }
        if leader.media != self.source.media {
            return Err("a leader playing exactly this source's media");
        }
        self.can_number()?;
        self.authority = ReaderAuthority::Linked(leader);
        self.follow = None;
        self.transport = None;
        self.number();
        Ok(true)
    }

    /// The linked leader's accepted authority observation with its own
    /// accepted frontier. The frontier must be a valid publication of this
    /// source's timeline (it may lag the video's), never regress, and never
    /// change content under one publication; an identical whole record is a
    /// retry. `Ok(true)`: a discontinuity was numbered.
    pub fn follow(
        &mut self,
        leader: ReaderLeader,
        authority: AuthoritySnapshot,
        frontier: Arc<TimelineSnapshot>,
        discontinuity: bool,
    ) -> Result<bool, &'static str> {
        if self.authority != ReaderAuthority::Linked(leader) {
            return Err("the exact leader this reader source is linked to");
        }
        let record = Followed { authority, frontier, discontinuity };
        if let Some(last) = &self.follow {
            if authority.publication == last.authority.publication {
                return if record == *last { Ok(false) } else { Err("a new authority publication, not other content under the same one") };
            }
            if authority.publication < last.authority.publication {
                return Err("a newer authority publication");
            }
            if authority.accepted_serial < last.authority.accepted_serial {
                return Err("an authority whose accepted serial does not regress");
            }
            if !related(&last.frontier, &record.frontier) || record.frontier.publication < last.frontier.publication {
                return Err("an authority frontier that does not regress or change under one publication");
            }
        }
        record.frontier.validate().map_err(|_| "a valid authority frontier")?;
        if record.frontier.media != self.source.media || !same_source(&record.frontier, &self.timeline) || !related(&record.frontier, &self.timeline) {
            return Err("an authority frontier of exactly this source's timeline");
        }
        authority.validate(&record.frontier).map_err(|_| "an authority observation valid against its accepted frontier")?;
        let new_epoch = self.follow.as_ref().is_some_and(|last| last.authority.epoch != authority.epoch);
        let jump = discontinuity || new_epoch;
        if jump {
            self.can_number()?;
        }
        self.follow = Some(record);
        if jump {
            self.number();
        }
        Ok(jump)
    }

    /// Back to the owner clock from exactly `anchor`, the painted frame
    /// (checked by the caller against the slot). Always a discontinuity.
    pub fn standalone(&mut self, anchor: &ShownFrame) -> Result<(), &'static str> {
        if anchor.attach != self.source.attach || anchor.tag.media != self.source.media || anchor.tag.load != self.source.load {
            return Err("a painted frame of this exact reader source");
        }
        self.can_number()?;
        self.authority = ReaderAuthority::Standalone;
        self.follow = None;
        self.anchor = anchor.info.at;
        self.transport = None;
        self.build();
        self.number();
        Ok(())
    }

    /// The read tick of a timeline position (ticks): inside the retained,
    /// committed window; exactly the end of a terminal (or standalone,
    /// waiting) timeline reads its last frame. `None` otherwise: waiting.
    fn readable(&self, ticks: f64, end_reads_last: bool) -> Option<u64> {
        let timeline = &self.timeline;
        if timeline.committed_end <= timeline.retained_start || !ticks.is_finite() {
            return None;
        }
        let end = timeline.committed_end as f64;
        if ticks >= timeline.retained_start as f64 && ticks < end {
            return Some((ticks.floor() as u64).clamp(timeline.retained_start, timeline.committed_end - 1));
        }
        (ticks == end && end_reads_last).then(|| timeline.committed_end - 1)
    }

    fn target(&self) -> Option<u64> {
        if self.exhausted {
            return None;
        }
        let base = self.timeline.time_base;
        match self.authority {
            ReaderAuthority::Linked(_) => {
                let follow = self.follow.as_ref()?;
                // Only the exact end both the authority and the video know
                // to be final reads its last frame.
                let common_end = follow.frontier.state.is_terminal()
                    && self.timeline.state.is_terminal()
                    && follow.frontier.committed_end == self.timeline.committed_end;
                self.readable(follow.authority.position, common_end)
            }
            ReaderAuthority::Standalone => {
                let position = self.transport.as_ref()?.position();
                let end = self.seconds(self.timeline.committed_end)?;
                // The transport keeps the position inside the window; its end
                // (a finished or waiting forward travel) reads the last frame.
                if position >= end {
                    return self.readable(self.timeline.committed_end as f64, true);
                }
                self.readable(position * base.den as f64 / base.num as f64, false)
            }
        }
    }

    pub fn state(&self) -> ReaderTransportState {
        let target = self.target();
        let playback = self.transport.as_ref().filter(|_| !self.linked()).map(|transport| transport.snapshot());
        let held = self.transport.as_ref().is_some_and(|transport| transport.waiting());
        ReaderTransportState {
            source: self.source,
            authority: self.authority,
            controls: self.controls.into(),
            seek_serial: self.serial,
            target,
            playback,
            waiting: target.is_none() || (!self.linked() && held),
            timeline: self.timeline.clone(),
            follow: self.follow.as_ref().filter(|_| self.linked()).map(|follow| follow.authority),
            follow_frontier: self.follow.as_ref().filter(|_| self.linked()).map(|follow| follow.frontier.clone()),
            clock_at: self.now.map(|now| now.0),
            exhausted: self.exhausted,
        }
    }
}
