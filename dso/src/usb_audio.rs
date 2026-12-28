//! Listens to the USB audio streams for the panel. A reader thread follows the hub's lists and
//! copies and measures the chosen streams; an operator thread makes the calls that wait for a
//! device. The panel sends each what it wants and takes finished pictures, all through bounded
//! channels it never waits on. A picture's buffers go back to the reader and are used again.
//!
//! Where a process has no threads, `Engine::step` does the same work from the panel's frame.
#![forbid(unsafe_code)]
use crate::{
    usb_audio_meter::*,
    usb_audio_sim::{Clock, SimHub},
    usb_gadget_link::HardwareAudio,
};
use makepad_os_dwc3_gadget::{audio_monitor::*, audio_tap::*};
use makepad_widgets::{Cx, CxThreadPriority};
use std::{
    sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    thread::{self, JoinHandle},
    time::Duration,
};

/// Streams shown at a time.
pub const LANES: usize = 4;
pub const DEVICES: usize = 16;
/// Rows of `Picture::wave` a lane has: the low and the high of its left and of its right channel.
pub const WAVE_ROWS: usize = 4 * LANES;
/// Rows of `Picture::spectra` a lane has: left, right, and the held peaks of both.
pub const SPECTRUM_ROWS: usize = 4 * LANES;
const PICTURES: usize = 3;
const MS: u64 = 1_000_000;

/// A hub to call. Clones reach the same one.
#[derive(Clone)]
pub enum AudioLink {
    Hardware(HardwareAudio),
    Simulated(SimHub),
}
impl AudioLink {
    fn now_ns(&self) -> u64 {
        match self {
            Self::Hardware(_) => Clock::System.now_ns(),
            Self::Simulated(hub) => hub.clock_ns(),
        }
    }
}
impl MonitorLink for AudioLink {
    fn audio_call(&mut self, op: u32, arg: u32, data: &mut [u8]) -> i64 {
        match self {
            Self::Hardware(link) => link.audio_call(op, arg, data),
            Self::Simulated(hub) => hub.audio_call(op, arg, data),
        }
    }
}

/// Which stream a lane follows. A host opens a new stream for each playback; the lane keeps its
/// endpoint and takes up the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub source: StreamSource,
    pub device_id: u32,
    pub endpoint: u8,
}
impl Key {
    pub fn of(info: &StreamInfo) -> Self {
        Self { source: info.source, device_id: info.device_id, endpoint: info.format.endpoint }
    }
    pub fn find(self, streams: &[StreamInfo]) -> Option<&StreamInfo> {
        streams.iter().filter(|s| !s.closed && Self::of(s) == self).max_by_key(|s| s.id)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub lanes: [Option<Key>; LANES],
    /// The lane whose edges hold the waveforms still, and whose spectrum has a history.
    pub focus: usize,
    pub span_ms: u32,
}
impl Default for Setup {
    fn default() -> Self {
        Self { lanes: [None; LANES], focus: 0, span_ms: 20 }
    }
}

/// What is measured of a lane.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    /// Its stream runs now.
    pub live: bool,
    pub info: StreamInfo,
    /// Frames the reader was too late for.
    pub skipped: u64,
    pub levels: [Level; 2],
    pub tones: [Tone; 2],
}
pub struct Picture {
    streams: ([StreamInfo; STREAMS], usize),
    devices: ([AudioDevice; DEVICES], usize),
    pub monitor: MonitorStatus,
    pub setup: Setup,
    pub lanes: [Reading; LANES],
    /// `WAVE_ROWS` of `WAVE_COLUMNS`, of full scale. A low above its high is no signal.
    pub wave: Vec<f32>,
    /// The waveforms begin at a rising edge.
    pub triggered: bool,
    /// The full scale that shows them best.
    pub scale: f32,
    /// `SPECTRUM_ROWS` of `COLUMNS`, in dBFS, up to `top_hz`.
    pub spectra: Vec<f32>,
    pub top_hz: f32,
    /// The louder channel of the focused lane, for the history. False: it has none yet.
    pub row: Vec<f32>,
    pub has_row: bool,
}
impl Default for Picture {
    fn default() -> Self {
        Self {
            streams: ([StreamInfo::default(); STREAMS], 0),
            devices: ([AudioDevice::default(); DEVICES], 0),
            monitor: MonitorStatus::default(),
            setup: Setup::default(),
            lanes: [Reading::default(); LANES],
            wave: vec![0.; WAVE_ROWS * WAVE_COLUMNS],
            triggered: false,
            scale: 1.,
            spectra: vec![FLOOR_DB; SPECTRUM_ROWS * COLUMNS],
            top_hz: top_hz(0),
            row: vec![FLOOR_DB; COLUMNS],
            has_row: false,
        }
    }
}
impl Picture {
    pub fn streams(&self) -> &[StreamInfo] {
        &self.streams.0[..self.streams.1]
    }
    pub fn devices(&self) -> &[AudioDevice] {
        &self.devices.0[..self.devices.1]
    }
}

struct Lane {
    /// The stream it reads, or 0.
    id: u32,
    cursor: u64,
    history: History,
    /// Frames since the last picture.
    fresh: usize,
    /// A frame and when it was on the bus.
    anchor: (u64, u64),
    reading: Reading,
    held: [[f32; COLUMNS]; 2],
}
impl Default for Lane {
    fn default() -> Self {
        Self {
            id: 0, cursor: 0, history: History::default(), fresh: 0, anchor: (0, 0), reading: Reading::default(),
            held: [[FLOOR_DB; COLUMNS]; 2],
        }
    }
}
impl Lane {
    fn follow(&mut self, info: Option<&StreamInfo>) {
        /// Of what the tap still holds, so a new lane is not empty for long.
        const PAST: u64 = 4096;
        let Some(info) = info else {
            self.id = 0;
            self.reading.live = false;
            return;
        };
        if self.id != info.id {
            self.history.clear(info.format.channels.into());
            (self.id, self.cursor, self.fresh, self.anchor) = (info.id, info.tail.saturating_sub(PAST), 0, (info.tail, info.t_ns));
            self.reading = Reading { live: true, ..Default::default() };
            self.held = [[FLOOR_DB; COLUMNS]; 2];
        }
        self.reading.info = *info;
    }
    fn forget(&mut self) {
        self.follow(None);
        self.history.clear(1);
        self.reading = Reading::default();
        self.held = [[FLOOR_DB; COLUMNS]; 2];
    }
    fn read(&mut self, link: &mut AudioLink) {
        /// More than a whole ring of stereo; a wider stream continues at the next look.
        const READS: usize = 20;
        let mut samples = [0.; 1016];
        for _ in 0..READS {
            if self.id == 0 {
                return;
            }
            let Some(head) = link.read(self.id, &mut self.cursor, &mut samples) else { return self.follow(None) };
            let channels = head.channels.max(1) as usize;
            let frames = (head.frames as usize).min(samples.len() / channels);
            self.reading.skipped += head.skipped;
            if frames != 0 {
                self.history.push(head.start, &samples[..frames * channels], channels);
                self.anchor = (head.start, head.t_ns);
                self.fresh += frames;
            }
            if (frames + 1) * channels <= samples.len() {
                return;
            }
        }
    }
    fn rate(&self) -> f64 {
        self.reading.info.format.sample_rate.max(1).into()
    }
    /// When a frame was on the bus, against another lane's anchor, and the reverse.
    fn seconds(&self, frame: f64, zero_ns: u64) -> f64 {
        self.anchor.1.wrapping_sub(zero_ns) as i64 as f64 * 1e-9 + (frame - self.anchor.0 as f64) / self.rate()
    }
    fn frame(&self, seconds: f64, zero_ns: u64) -> f64 {
        self.anchor.0 as f64 + (seconds - self.anchor.1.wrapping_sub(zero_ns) as i64 as f64 * 1e-9) * self.rate()
    }
}

/// The reader's work, a step of it at a time.
struct Reader {
    link: AudioLink,
    setups: Receiver<Setup>,
    out: SyncSender<Box<Picture>>,
    spent: Receiver<Box<Picture>>,
    free: Vec<Box<Picture>>,
    setup: Setup,
    lanes: Box<[Lane; LANES]>,
    analyzer: Analyzer,
    scale: f32,
    streams: ([StreamInfo; STREAMS], usize),
    devices: ([AudioDevice; DEVICES], usize),
    monitor: MonitorStatus,
    /// When to list the streams, list the devices and make a picture again.
    due: [u64; 3],
    pictured_ns: u64,
}
impl Reader {
    /// Between two looks at the samples; the tap holds 42 ms of its fastest stream.
    const TICK: Duration = Duration::from_millis(10);
    const LIST: u64 = 100 * MS;
    const DEVICES: u64 = 500 * MS;
    const PICTURE: u64 = 33 * MS;

    fn new(link: AudioLink, setups: Receiver<Setup>, out: SyncSender<Box<Picture>>, spent: Receiver<Box<Picture>>) -> Self {
        Self {
            link, setups, out, spent,
            free: (0..PICTURES).map(|_| Box::default()).collect(),
            setup: Setup::default(),
            lanes: Box::new(std::array::from_fn(|_| Lane::default())),
            analyzer: Analyzer::default(),
            scale: 1.,
            streams: ([StreamInfo::default(); STREAMS], 0),
            devices: ([AudioDevice::default(); DEVICES], 0),
            monitor: MonitorStatus::default(),
            due: [0; 3],
            pictured_ns: 0,
        }
    }
    fn run(mut self) {
        Cx::set_thread_priority(CxThreadPriority::Utility);
        loop {
            self.step();
            match self.setups.recv_timeout(Self::TICK) {
                Ok(setup) => self.take(setup),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
    fn take(&mut self, setup: Setup) {
        for ((lane, old), new) in self.lanes.iter_mut().zip(self.setup.lanes).zip(setup.lanes) {
            if old != new {
                lane.forget();
            }
        }
        self.setup = setup;
        self.bind();
    }
    fn bind(&mut self) {
        let streams = &self.streams.0[..self.streams.1];
        for (lane, key) in self.lanes.iter_mut().zip(self.setup.lanes) {
            lane.follow(key.and_then(|key| key.find(streams)));
        }
    }
    fn step(&mut self) {
        while let Ok(setup) = self.setups.try_recv() {
            self.take(setup);
        }
        let now = self.link.now_ns();
        let mut due = [false; 3];
        for ((due, at), period) in due.iter_mut().zip(&mut self.due).zip([Self::LIST, Self::DEVICES, Self::PICTURE]) {
            *due = now >= *at;
            if *due {
                // The pace stays even while a step comes late, and starts over after a pause.
                *at = if now - *at < period { *at + period } else { now + period };
            }
        }
        if due[0] {
            self.streams.1 = self.link.streams(&mut self.streams.0);
            self.monitor = self.link.monitor_status().unwrap_or_default();
            self.bind();
        }
        if due[1] {
            self.devices.1 = self.link.devices(&mut self.devices.0);
        }
        for lane in self.lanes.iter_mut() {
            lane.read(&mut self.link);
        }
        if due[2] {
            self.free.extend(self.spent.try_iter().take(PICTURES));
            // Without a buffer the panel is not looking; the next picture has the missed frames.
            let Some(mut picture) = self.free.pop() else { return };
            let seconds = (now - self.pictured_ns) as f32 * 1e-9;
            self.pictured_ns = now;
            self.draw(&mut picture, seconds.min(1.));
            if let Err(e) = self.out.try_send(picture) {
                let (TrySendError::Full(p) | TrySendError::Disconnected(p)) = e;
                self.free.push(p);
            }
        }
    }
    fn draw(&mut self, p: &mut Picture, seconds: f32) {
        const HOLD_FALL_DB: f32 = 12.;
        (p.streams, p.devices, p.monitor, p.setup) = (self.streams, self.devices, self.monitor, self.setup);
        let rates = self.lanes.iter().filter(|l| l.reading.live).map(|l| l.reading.info.format.sample_rate);
        p.top_hz = top_hz(rates.max().unwrap_or(0));
        p.has_row = false;
        for (n, lane) in self.lanes.iter_mut().enumerate() {
            let rows = &mut p.spectra[n * 4 * COLUMNS..(n + 1) * 4 * COLUMNS];
            let (live, held) = rows.split_at_mut(2 * COLUMNS);
            let fresh = std::mem::take(&mut lane.fresh);
            for ch in 0..2 {
                let (live, held) = (&mut live[ch * COLUMNS..][..COLUMNS], &mut held[ch * COLUMNS..][..COLUMNS]);
                let rate = lane.reading.info.format.sample_rate;
                let on = lane.reading.live && ch < lane.history.channels;
                if on {
                    lane.reading.levels[ch].update(&lane.history, ch, fresh, seconds);
                }
                if on && self.analyzer.transform(&lane.history, ch) {
                    self.analyzer.columns(rate, p.top_hz, live);
                    lane.reading.tones[ch] = self.analyzer.tone(rate);
                } else {
                    live.fill(FLOOR_DB);
                    lane.reading.tones[ch] = Tone::default();
                }
                for (keep, v) in lane.held[ch].iter_mut().zip(&*live) {
                    *keep = (*keep - HOLD_FALL_DB * seconds).max(*v);
                }
                held.copy_from_slice(&lane.held[ch]);
                if n == self.setup.focus && on && lane.history.run >= FFT {
                    if !p.has_row {
                        p.row.copy_from_slice(live);
                    } else {
                        for (row, v) in p.row.iter_mut().zip(&*live) {
                            *row = row.max(*v);
                        }
                    }
                    p.has_row = true;
                }
            }
            p.lanes[n] = lane.reading;
        }
        self.draw_waves(p);
    }
    fn draw_waves(&mut self, p: &mut Picture) {
        /// Streams arrive in packets of their own; this far back all of them have their samples.
        const SLACK: f64 = 0.025;
        let shown = |lane: &Lane| lane.reading.live && lane.history.run > 1;
        let focus = Some(self.setup.focus).filter(|n| self.lanes.get(*n).is_some_and(shown)).or_else(|| self.lanes.iter().position(shown));
        p.triggered = false;
        let span = f64::from(self.setup.span_ms) * 1e-3;
        // Where the picture begins, on the clock of the focused lane's anchor.
        let begin = focus.map(|n| {
            let lane = &self.lanes[n];
            let slack = if self.lanes.iter().filter(|l| shown(l)).count() > 1 { SLACK } else { 0. };
            let (frames, end) = (span * lane.rate(), (lane.history.end - 1) as f64 - slack * lane.rate());
            let edge = (0..lane.history.channels).find_map(|ch| lane.history.edge(ch, frames, end));
            p.triggered = edge.is_some();
            let zero = lane.anchor.1;
            (lane.seconds(edge.unwrap_or(end - frames), zero), zero)
        });
        let mut peak = 0f32;
        for (n, lane) in self.lanes.iter().enumerate() {
            for (ch, rows) in p.wave[n * 4 * WAVE_COLUMNS..(n + 1) * 4 * WAVE_COLUMNS].chunks_exact_mut(2 * WAVE_COLUMNS).enumerate() {
                let (low, high) = rows.split_at_mut(WAVE_COLUMNS);
                match begin.filter(|_| shown(lane) && ch < lane.history.channels) {
                    Some((seconds, zero)) => {
                        let step = span * lane.rate() / WAVE_COLUMNS as f64;
                        lane.history.columns(ch, lane.frame(seconds, zero), step, low, high);
                        peak = peak.max(10f32.powf(lane.reading.levels[ch].hold / 20.));
                    }
                    None => {
                        low.fill(2.);
                        high.fill(-2.);
                    }
                }
            }
        }
        self.scale = fit_scale(self.scale, peak);
        p.scale = self.scale;
    }
}
/// The full scale of the picture for a peak. It shrinks only once the signal is well inside.
fn fit_scale(now: f32, peak: f32) -> f32 {
    const SCALES: [f32; 10] = [0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.];
    let fits = |room: f32| SCALES.into_iter().find(|s| peak <= s * room).unwrap_or(1.);
    let (tight, loose) = (fits(0.98), fits(0.88));
    if tight > now { tight } else { loose.min(now) }
}

/// A call that waits for a device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// The device and its rate; 0 lets the hub choose.
    Capture(u32, u32),
    StopCapture(u32),
    Monitor(MonitorRequest),
    StopMonitor,
    /// The test tone's level in mVpp, and the input it is looked for on: 0 is CH1.
    Probe(u32, usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The hub's errno.
    Refused(i64),
    /// The acquisition ended before the record was full.
    #[cfg(any(makepad_os, test))]
    ShortRecord,
    NoScope,
    Stopped,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The act was made; the hub answered this.
    Done(Act, i64),
    /// The probe that began ended with a `MonitorStatus::probe` number.
    Probed(Result<u8, Fault>),
}

/// What the probe asks of the thread that owns the front end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordRequest {
    pub channel: usize,
    pub rate: u32,
    pub points: usize,
    /// The peak-to-peak voltage to expect.
    pub volts: f64,
}
/// Ask the thread that owns the front end, or take the request back. Only the instrument has one.
fn ask_record(request: Option<RecordRequest>) {
    #[cfg(any(makepad_os, test))]
    crate::usb_audio_record::RECORDS.ask(request);
    #[cfg(not(any(makepad_os, test)))]
    let _ = request;
}
fn record_answer() -> Option<Result<Vec<u16>, Fault>> {
    #[cfg(any(makepad_os, test))]
    return crate::usb_audio_record::RECORDS.answer();
    #[cfg(not(any(makepad_os, test)))]
    Some(Err(Fault::NoScope))
}

#[derive(Clone, Copy)]
enum Probing {
    /// The tone settles until then.
    Settling(u64),
    /// Until then the record has to be there.
    Recording(u64),
}
/// The operator's work: an act when one comes, and between them a step of the probe.
struct Operator {
    link: AudioLink,
    acts: Receiver<Act>,
    events: SyncSender<Event>,
    probe: Option<(Probing, RecordRequest)>,
    monitoring: bool,
    captures: Vec<u32>,
}
impl Operator {
    const TICK: Duration = Duration::from_millis(20);
    const SETTLE: u64 = 500 * MS;
    /// The tone lasts three seconds.
    const RECORD: u64 = 2400 * MS;
    /// A second of the tone, whose cycles the judge compares.
    const RATE: u32 = 10_000;
    const POINTS: usize = 10_000;

    fn run(mut self) {
        loop {
            let act = if self.probe.is_some() { self.acts.recv_timeout(Self::TICK) }
                else { self.acts.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            match act {
                Ok(act) => self.act(act),
                Err(RecvTimeoutError::Timeout) => self.step_probe(),
                Err(RecvTimeoutError::Disconnected) => return self.leave(),
            }
        }
    }
    fn step(&mut self) {
        while let Ok(act) = self.acts.try_recv() {
            self.act(act);
        }
        self.step_probe();
    }
    fn act(&mut self, act: Act) {
        if self.probe.is_some() && !matches!(act, Act::Capture(..) | Act::StopCapture(_)) {
            self.end_probe(Err(Fault::Stopped));
        }
        let answer = match act {
            Act::Capture(dev_id, rate) => self.link.capture(dev_id, rate),
            Act::StopCapture(dev_id) => self.link.stop_capture(dev_id),
            Act::Monitor(request) => self.link.monitor(request),
            Act::StopMonitor => self.link.stop_monitor(),
            Act::Probe(level, _) => self.link.audio_call(HUB_PROBE, level, &mut []),
        };
        match act {
            Act::Capture(dev_id, _) if answer >= 0 && !self.captures.contains(&dev_id) => self.captures.push(dev_id),
            Act::StopCapture(dev_id) => self.captures.retain(|d| *d != dev_id),
            Act::Monitor(_) => self.monitoring |= answer >= 0,
            Act::StopMonitor => self.monitoring = answer < 0,
            Act::Probe(level, channel) if answer >= 0 => {
                // The tone took the generator from the monitor.
                self.monitoring = true;
                let request = RecordRequest { channel, rate: Self::RATE, points: Self::POINTS, volts: f64::from(level) * 1e-3 };
                self.probe = Some((Probing::Settling(self.link.now_ns() + Self::SETTLE), request));
            }
            _ => {}
        }
        // Fails only when the panel is gone.
        let _ = self.events.send(Event::Done(act, answer));
    }
    fn step_probe(&mut self) {
        let Some((stage, request)) = self.probe else { return };
        let now = self.link.now_ns();
        match stage {
            Probing::Settling(until) if now >= until => {
                if let AudioLink::Hardware(_) = self.link {
                    ask_record(Some(request));
                }
                self.probe = Some((Probing::Recording(now + Self::RECORD), request));
            }
            Probing::Settling(_) => {}
            Probing::Recording(until) => {
                let record = match &self.link {
                    AudioLink::Hardware(_) => record_answer(),
                    AudioLink::Simulated(hub) => Some(Ok(hub.record(request.rate, request.points))),
                };
                match record {
                    Some(Ok(record)) => {
                        let mut bytes: Vec<u8> = record.iter().flat_map(|v| v.to_le_bytes()).collect();
                        let verdict = self.link.audio_call(HUB_PROBE_JUDGE, request.rate, &mut bytes);
                        self.end_probe(u8::try_from(verdict).map_err(|_| Fault::Refused(verdict)));
                    }
                    Some(Err(fault)) => self.end_probe(Err(fault)),
                    None if now >= until => self.end_probe(Err(Fault::NoScope)),
                    None => {}
                }
            }
        }
    }
    fn end_probe(&mut self, verdict: Result<u8, Fault>) {
        ask_record(None);
        self.probe = None;
        self.monitoring = self.link.stop_monitor() < 0;
        let _ = self.events.send(Event::Probed(verdict));
    }
    /// The panel left: give back what was taken for it.
    fn leave(&mut self) {
        if self.probe.take().is_some() {
            ask_record(None);
        }
        if std::mem::take(&mut self.monitoring) {
            self.link.stop_monitor();
        }
        for dev_id in self.captures.drain(..) {
            self.link.stop_capture(dev_id);
        }
    }
}

enum Drive {
    Threads([JoinHandle<()>; 2]),
    Steps(Box<(Reader, Operator)>),
}
/// Both workers and the channels to them.
pub struct Engine {
    setups: SyncSender<Setup>,
    acts: SyncSender<Act>,
    pictures: Receiver<Box<Picture>>,
    spent: SyncSender<Box<Picture>>,
    events: Receiver<Event>,
    drive: Drive,
}
impl Engine {
    pub fn new(link: AudioLink) -> Self {
        let mut engine = Self::stepped(link.clone());
        if cfg!(target_arch = "wasm32") {
            return engine;
        }
        let Drive::Steps(workers) = engine.drive else { return engine };
        let (reader, operator) = *workers;
        let spawn = |name: &str, work: Box<dyn FnOnce() + Send>| thread::Builder::new().name(name.into()).spawn(work);
        // A thread that did start ends with its channel.
        match (spawn("dso-usb-audio", Box::new(|| reader.run())), spawn("dso-usb-audio-op", Box::new(|| operator.run()))) {
            (Ok(reader), Ok(operator)) => {
                engine.drive = Drive::Threads([reader, operator]);
                engine
            }
            _ => Self::stepped(link),
        }
    }
    fn stepped(link: AudioLink) -> Self {
        let (setups, to_reader) = sync_channel(4);
        let (out, pictures) = sync_channel(PICTURES);
        let (spent, back) = sync_channel(PICTURES);
        let (acts, to_operator) = sync_channel(8);
        // More than the acts under way, so a stepped operator never waits for its own panel.
        let (answers, events) = sync_channel(32);
        let reader = Reader::new(link.clone(), to_reader, out, back);
        let operator = Operator { link, acts: to_operator, events: answers, probe: None, monitoring: false, captures: Vec::new() };
        Self { setups, acts, pictures, spent, events, drive: Drive::Steps(Box::new((reader, operator))) }
    }
    /// Without threads, do their work.
    pub fn step(&mut self) {
        if let Drive::Steps(workers) = &mut self.drive {
            workers.0.step();
            workers.1.step();
        }
    }
    /// False when the reader has too many to take; ask again at the next frame.
    pub fn set(&self, setup: Setup) -> bool {
        self.setups.try_send(setup).is_ok()
    }
    pub fn act(&self, act: Act) -> bool {
        self.acts.try_send(act).is_ok()
    }
    pub fn picture(&self) -> Option<Box<Picture>> {
        self.pictures.try_recv().ok()
    }
    pub fn give_back(&self, picture: Box<Picture>) {
        // There are only `PICTURES` of them, so there is room, unless the reader is gone.
        let _ = self.spent.try_send(picture);
    }
    pub fn event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
    /// End both workers. They stop the monitor and the captures, which can take a moment.
    pub fn end(self) -> Ending {
        match self.drive {
            Drive::Threads(threads) => Ending(threads.into()),
            Drive::Steps(mut workers) => {
                workers.1.leave();
                Ending(Vec::new())
            }
        }
    }
}
/// Workers on their way out.
pub struct Ending(Vec<JoinHandle<()>>);
impl Ending {
    pub fn over(&self) -> bool {
        self.0.iter().all(JoinHandle::is_finished)
    }
    /// Waits. Only for a process that stops: the threads must not outlive it.
    pub fn wait(self) {
        for thread in self.0 {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usb_audio_sim::{HEADSET, MIC};
    use std::sync::{atomic::{AtomicU64, Ordering}, Arc};

    struct Bench {
        engine: Engine,
        hub: SimHub,
        time: Arc<AtomicU64>,
    }
    fn bench() -> Bench {
        let time = Arc::new(AtomicU64::new(1000 * MS));
        let hub = SimHub::new(Clock::Set(time.clone()));
        Bench { engine: Engine::stepped(AudioLink::Simulated(hub.clone())), hub, time }
    }
    impl Bench {
        /// Run for this long and keep the last picture.
        fn run(&mut self, ms: u64) -> Box<Picture> {
            let mut last = None;
            for _ in 0..ms / 10 {
                self.time.fetch_add(10 * MS, Ordering::Relaxed);
                self.engine.step();
                while let Some(picture) = self.engine.picture() {
                    if let Some(old) = last.replace(picture) {
                        self.engine.give_back(old);
                    }
                }
            }
            last.unwrap()
        }
        fn pass(&mut self, ms: u64) {
            let picture = self.run(ms);
            self.engine.give_back(picture);
        }
    }
    const REAR: Key = Key { source: StreamSource::GadgetPlayback, device_id: 0, endpoint: 1 };
    const VOICE: Key = Key { source: StreamSource::FrontCapture, device_id: HEADSET, endpoint: 0x81 };

    #[test]
    fn two_streams_are_measured_side_by_side() {
        let mut b = bench();
        b.hub.rear.set(true, false);
        assert!(b.engine.act(Act::Capture(HEADSET, 44_100)));
        assert!(b.engine.set(Setup { lanes: [Some(REAR), Some(VOICE), None, None], focus: 0, span_ms: 20 }));
        let p = b.run(600);
        assert!(matches!(b.engine.event(), Some(Event::Done(Act::Capture(HEADSET, 44_100), id)) if id > 0));
        assert_eq!((p.streams().len(), p.devices().len(), p.lanes.map(|l| l.live)), (2, 3, [true, true, false, false]));
        let rear = &p.lanes[0];
        assert_eq!((rear.info.format.sample_rate, rear.info.format.bit_depth, rear.skipped), (48_000, 24, 0));
        assert!((rear.levels[0].peak + 6.).abs() < 0.2 && (rear.levels[1].rms + 15.05).abs() < 0.2, "{:?}", rear.levels);
        assert!((rear.tones[0].hz.unwrap() - 480.).abs() < 0.5 && (rear.tones[1].hz.unwrap() - 960.).abs() < 0.5);
        assert!((rear.tones[0].thd.unwrap() - 0.0089).abs() < 5e-4, "{:?}", rear.tones);
        assert_eq!(p.lanes[1].info.format.sample_rate, 44_100);
        assert!(p.triggered && p.has_row && p.scale == 1. && p.top_hz == 24_000.);
        // The focused wave rises from zero at the left; every lane covers the whole width.
        assert!(p.wave[0].abs() < 0.02 && p.wave[WAVE_COLUMNS + 8] > 0.05);
        for row in p.wave[..8 * WAVE_COLUMNS].chunks_exact(2 * WAVE_COLUMNS) {
            assert!((0..WAVE_COLUMNS).all(|i| row[i] <= row[WAVE_COLUMNS + i]));
        }
        assert!(p.wave[8 * WAVE_COLUMNS] > p.wave[9 * WAVE_COLUMNS]);
        let loudest = p.spectra[..COLUMNS].iter().cloned().fold(FLOOR_DB, f32::max);
        assert!((loudest + 6.).abs() < 1.6 && p.row.iter().zip(&p.spectra).all(|(r, l)| r >= l));
    }
    #[test]
    fn a_lane_takes_up_the_next_playback_of_its_endpoint() {
        let mut b = bench();
        b.hub.rear.set(true, false);
        b.engine.set(Setup { lanes: [Some(REAR), None, None, None], ..Default::default() });
        let first = b.run(300);
        b.engine.give_back(first);
        b.hub.rear.set(false, false);
        let gone = b.run(300);
        assert!(!gone.lanes[0].live && gone.streams().is_empty());
        let id = gone.lanes[0].info.id;
        b.engine.give_back(gone);
        b.hub.rear.set(true, false);
        let back = b.run(300);
        assert!(back.lanes[0].live && back.lanes[0].info.id > id);
    }
    #[test]
    fn a_running_reader_allocates_nothing() {
        let mut b = bench();
        b.hub.rear.set(true, true);
        b.engine.set(Setup { lanes: [Some(REAR), Some(Key { source: StreamSource::PassthroughIn, device_id: HEADSET, endpoint: 0x81 }), None, None], ..Default::default() });
        let p = b.run(500);
        b.engine.give_back(p);
        let mut pictures = 0;
        let count = crate::test_alloc::measured(|| {
            for _ in 0..20 {
                b.time.fetch_add(10 * MS, Ordering::Relaxed);
                b.engine.step();
                while let Some(picture) = b.engine.picture() {
                    pictures += 1;
                    b.engine.give_back(picture);
                }
            }
        });
        assert_eq!((count, pictures >= 5), (0, true));
    }
    #[test]
    fn the_probe_plays_records_and_judges_or_is_stopped() {
        let mut b = bench();
        b.engine.act(Act::Probe(1000, 0));
        b.pass(300);
        assert_eq!(b.engine.event(), Some(Event::Done(Act::Probe(1000, 0), 0)));
        assert_eq!(b.engine.event(), None);
        b.pass(400);
        assert_eq!(b.engine.event(), Some(Event::Probed(Ok(1))));
        b.engine.act(Act::Probe(1000, 0));
        b.engine.act(Act::StopMonitor);
        b.pass(100);
        let events: Vec<_> = std::iter::from_fn(|| b.engine.event()).collect();
        assert_eq!(events[1..], [Event::Probed(Err(Fault::Stopped)), Event::Done(Act::StopMonitor, 0)]);
        b.engine.act(Act::Probe(9000, 0));
        b.pass(1000);
        assert_eq!(b.engine.event(), Some(Event::Done(Act::Probe(9000, 0), crate::usb_audio_sim::ENODATA)));
        assert_eq!(b.engine.event(), None);
    }
    #[test]
    fn threads_deliver_and_give_everything_back() {
        let hub = SimHub::new(Clock::System);
        let mut link = hub.clone();
        let engine = Engine::new(AudioLink::Simulated(hub));
        assert!(matches!(engine.drive, Drive::Threads(_)));
        engine.act(Act::Capture(MIC, 0));
        let answer = engine.events.recv_timeout(Duration::from_secs(5)).unwrap();
        let Event::Done(Act::Capture(MIC, 0), id) = answer else { panic!("{answer:?}") };
        engine.act(Act::Monitor(MonitorRequest { stream: id as u32, vpp_mv: 1000, ..Default::default() }));
        assert!(matches!(engine.events.recv_timeout(Duration::from_secs(5)), Ok(Event::Done(Act::Monitor(_), 0))));
        assert!(engine.pictures.recv_timeout(Duration::from_secs(5)).is_ok());
        engine.end().wait();
        assert_eq!(link.monitor_status().unwrap().request, MonitorRequest::default());
        assert_eq!(link.streams(&mut [StreamInfo::default(); STREAMS]), 0);
    }
    #[test]
    fn the_scale_follows_a_signal_without_flicker() {
        assert_eq!(fit_scale(1., 0.43), 0.5);
        assert_eq!(fit_scale(1., 0.12), 0.2);
        assert_eq!(fit_scale(0.5, 0.45), 0.5);
        assert_eq!(fit_scale(1., 0.485), 1., "near the edge it stays");
        assert_eq!(fit_scale(0.5, 0.485), 0.5);
        assert_eq!(fit_scale(0.5, 0.7), 1.);
        assert_eq!(fit_scale(0.001, 1.), 1.);
    }
}
