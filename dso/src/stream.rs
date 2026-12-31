//! Latest-frame subscribers. The acquiring thread publishes a reference; socket and encoding work stays on workers.
//! On MakepadOS the same records reach LAN subscribers on TCP port 5558, whose
//! `CTL` request lines carry typed instrument controls, never Splash source. A server in
//! this process serves the same records and lines through a [`Viewer`].
use crate::capture::{Channel, Control, Coupling, Frame, Snapshot, TriggerSettings};
use crate::capture::LogicSnapshot;
use crate::host::{Instant, UnixStream};
use std::sync::atomic::{AtomicUsize, Ordering};
#[path = "logic_stream.rs"]
pub(crate) mod logic_stream;
#[cfg(not(target_arch = "wasm32"))]
#[path = "stream_viewer.rs"]
mod viewer;
#[cfg(not(target_arch = "wasm32"))]
pub use viewer::{attach, Record, Viewer, ViewerInput};
use std::{
    io::{self, Read, Write},
    sync::{Arc, Condvar, Mutex, OnceLock},
    thread,
    time::Duration,
};

#[cfg_attr(makepad_os, allow(unused_imports))]
use crate::endpoint;

const HEADER_SIZE: usize = 168;
const MAX_CLIENTS: usize = 4;
// OOS caps a batched WORD reply at 64 MiB. Calibrated f32 doubles the sample bytes.
pub(crate) const MAX_CHANNEL_RECORD_BYTES: usize = 16 + 4 * HEADER_SIZE + (128 << 20);
const FRESHNESS: Duration = Duration::from_secs(3);
/// A subscriber with no new acquisition hears from the stream at least this often.
const HEARTBEAT: Duration = Duration::from_secs(1);
/// LAN subscribers connect here on MakepadOS; `--stream-tcp host` defaults to it.
pub(crate) const TCP_STREAM_PORT: u16 = 5558;

/// Takes typed controls from LAN subscribers on behalf of the acquiring instrument.
pub(crate) type ControlSink = Arc<dyn Fn(Control) -> Result<(), String> + Send + Sync>;

#[derive(Default)]
struct Latest {
    generator: Option<crate::generator::Settings>,
    trigger_family: crate::trigger_family::Settings,
    trigger_path: crate::trigger_path::Settings,
    input_options: crate::input_options::All,
    logic: Option<Arc<LogicSnapshot>>,
    logic_generation: u64,
    generation: u64,
    frames: [Option<Arc<Frame>>; 4],
    active: Option<Channel>,
    ethernet_ip: Option<std::net::Ipv4Addr>,
    channels: Option<[bool; 4]>,
    trigger: Option<TriggerSettings>,
}

struct Hub {
    latest: Mutex<Latest>,
    changed: Condvar,
    epoch: Instant,
    control: Mutex<Option<ControlSink>>,
    /// The app shuts down.
    #[cfg(not(target_arch = "wasm32"))]
    ended: std::sync::atomic::AtomicBool,
}

impl Hub {
    fn new() -> Self {
        Self {
            latest: Mutex::new(Latest::default()), changed: Condvar::new(), epoch: Instant::now(), control: Mutex::new(None),
            #[cfg(not(target_arch = "wasm32"))]
            ended: Default::default(),
        }
    }

    fn publish(&self, snapshot: Option<&Snapshot>) {
        let empty = Default::default();
        let frames = snapshot.map_or(&empty, Snapshot::acquired_frames);
        let channels = snapshot.and_then(|s| s.channel_enabled);
        let trigger = snapshot.and_then(|s| s.trigger);
        let trigger_family = snapshot.map_or_else(Default::default, |s| s.setup.trigger_family);
        let generator = snapshot.and_then(|s|s.setup.generator);
        let trigger_path=snapshot.map_or_else(Default::default,|s|s.setup.trigger_path);
        let options = snapshot.map_or_else(Default::default, |s| s.setup.options);
        let active = snapshot.and_then(|s| s.active_channel);
        let ethernet_ip = snapshot.and_then(|s| s.ethernet_ip);
        // Held only to compare and swap references, here and in every subscriber.
        let mut latest = self.latest.lock().unwrap();
        if latest.generator==generator && latest.trigger_path==trigger_path && latest.trigger_family == trigger_family && latest.input_options == options && (latest.channels, latest.trigger, latest.active, latest.ethernet_ip) == (channels, trigger, active, ethernet_ip)
            && latest.frames.iter().zip(frames).all(|(previous, next)| match (previous, next) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            })
        {
            return;
        }
        let previous = std::mem::replace(&mut latest.frames, frames.clone());
        latest.generation = latest.generation.wrapping_add(1);
        latest.input_options = options;
        latest.trigger_family = trigger_family;
        latest.generator=generator;
        latest.trigger_path=trigger_path;
        latest.channels = channels;
        latest.trigger = trigger;
        latest.active = active;
        latest.ethernet_ip = ethernet_ip;
        drop(latest);
        drop(previous);
        self.changed.notify_all();
    }
}

static HUB: OnceLock<Arc<Hub>> = OnceLock::new();

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn latest_channel(index: usize) -> Option<Arc<Frame>> {
    let hub = HUB.get()?;
    let latest = hub.latest.lock().unwrap();
    latest.frames.get(index)?.clone()
}
#[cfg(test)]
pub(crate) fn latest_options() -> crate::input_options::All { hub().latest.lock().unwrap().input_options }
#[cfg(test)]
pub(crate) fn latest_logic() -> Option<Arc<LogicSnapshot>> { hub().latest.lock().unwrap().logic.clone() }
static GENERATOR_CLIENTS: AtomicUsize=AtomicUsize::new(0);
pub fn generator_requested()->bool{GENERATOR_CLIENTS.load(Ordering::Acquire)!=0}
static TRIGGER_PATH_CLIENTS: AtomicUsize=AtomicUsize::new(0);
pub fn trigger_path_requested()->bool{TRIGGER_PATH_CLIENTS.load(Ordering::Acquire)!=0}
static PHASE_CLIENTS: AtomicUsize = AtomicUsize::new(0);
pub fn phase_requested() -> bool { PHASE_CLIENTS.load(Ordering::Acquire) != 0 }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChannelFormat { Display, Phase, Analysis }

impl ChannelFormat {
    pub(crate) fn max_points(self) -> usize {
        match self { Self::Display => 0, Self::Phase => 4096, Self::Analysis => crate::capture::ANALYSIS_POINTS }
    }

    fn magic(self) -> &'static [u8; 4] {
        match self { Self::Display => b"DSO3", Self::Phase => b"DSO5", Self::Analysis => b"DSO7" }
    }
}

static LOGIC_CLIENTS: AtomicUsize = AtomicUsize::new(0);

pub fn logic_requested() -> bool { LOGIC_CLIENTS.load(Ordering::Acquire) != 0 }

pub fn publish_logic(snapshot: Arc<LogicSnapshot>) {
    let hub = hub();
    let mut state = hub.latest.lock().unwrap();
    if state.logic.as_ref().is_some_and(|old| Arc::ptr_eq(old, &snapshot)) { return; }
    let previous = state.logic.replace(snapshot);
    state.logic_generation = state.logic_generation.wrapping_add(1);
    drop(state);
    drop(previous);
    hub.changed.notify_all();
}

/// The process hub. Its first use starts the subscriber listener.
fn hub() -> &'static Arc<Hub> {
    HUB.get_or_init(|| {
        let hub = Arc::new(Hub::new());
        let server = hub.clone();
        #[cfg(not(makepad_os))]
        let listener = thread::Builder::new().name("dso-stream-listen".into()).spawn(move || {
            if let Err(error) = listen(server) {
                eprintln!("DSO stream: {error}");
            }
        });
        #[cfg(makepad_os)]
        let listener = thread::Builder::new().name("dso-stream-tcp-listen".into()).spawn(move || lan::listen(server));
        if let Err(error) = listener {
            eprintln!("DSO stream: {error}");
        }
        hub
    })
}

/// The app shuts down: the LAN listener leaves once its host has closed the socket.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn end() {
    if let Some(hub) = HUB.get() { hub.ended.store(true, Ordering::Release); }
}

pub fn publish(snapshot: Option<&Snapshot>) {
    hub().publish(snapshot);
}

/// Keeps one control sink registered. Dropping it unregisters that sink.
pub(crate) struct ControlSinkGuard(ControlSink);

/// Routes LAN subscribers' `CTL` lines to `sink` until the guard drops.
pub(crate) fn register_control_sink(sink: ControlSink) -> ControlSinkGuard {
    *hub().control.lock().unwrap() = Some(sink.clone());
    ControlSinkGuard(sink)
}

impl Drop for ControlSinkGuard {
    fn drop(&mut self) {
        let Some(hub) = HUB.get() else { return };
        let mut current = hub.control.lock().unwrap();
        if current.as_ref().is_some_and(|sink| Arc::ptr_eq(sink, &self.0)) {
            *current = None;
        }
    }
}

/// The `CTL` request line, newline included, for a control a LAN subscriber may send.
/// None for a control the LAN stream does not carry. Verbs follow `mod.dso`.
pub(crate) fn encode_control_line(control: Control) -> Option<String> {
    let line = match control {
        Control::ToggleChannel(ch) => format!("toggle_channel {}", ch.number()),
        Control::EnablePair(a, b) => format!("enable_pair {} {}", a.number(), b.number()),
        Control::SelectChannel(ch) => format!("channel {}", ch.number()),
        Control::FocusChannel(ch) => format!("focus_channel {}", ch.number()),
        Control::ChannelEnabled(ch, on) => format!("channel_enabled {} {on}", ch.number()),
        Control::ChannelVoltsPerDiv(ch, v) => format!("channel_volts_div {} {v:e}", ch.number()),
        Control::ChannelInputScaleStep(ch, v) => format!("channel_input_scale_step {} {v:e}", ch.number()),
        Control::ChannelOffset(ch, v) => format!("channel_offset {} {v:e}", ch.number()),
        Control::ChannelCoupling(ch, c) => format!("channel_coupling {} {}", ch.number(), c.token()),
        Control::VoltsPerDiv(v) => format!("volts_div {v:e}"),
        Control::OffsetVolts(v) => format!("offset {v:e}"),
        Control::SecondsPerDiv(v) => format!("time_div {v:e}"),
        Control::DelaySeconds(v) => format!("delay {v:e}"),
        Control::Coupling(c) => format!("coupling {}", c.token()),
        Control::Running(on) => format!("running {on}"),
        Control::TriggerLevel(v) => format!("trigger_level {v:e}"),
        Control::TriggerSweep(s) => format!("trigger_sweep {}", s.as_str()),
        Control::TriggerSlope(s) => format!("trigger_slope {}", s.as_str()),
        Control::TriggerSource(ch) => format!("trigger_source {}", ch.number()),
        Control::EdgeCriteria(ch, slope, v) => format!("edge_criteria {} {} {v:e}", ch.number(), slope.as_str()),
        Control::Single => "single".into(),
        Control::ForceTrigger => "force".into(),
        Control::Autoset => "autoset".into(),
        Control::ClearDisplay => "clear_display".into(),
        Control::DefaultSetup => "reset_setup".into(),
        Control::ProbeRatio(..) | Control::Bandwidth(..) | Control::Generator(..) | Control::TriggerSetting(_)
        | Control::LogicEnabled(_) | Control::LogicLine(..) | Control::LogicThreshold(..) => return None,
    };
    Some(format!("CTL {line}\n"))
}

fn header(f: &Frame, epoch: Instant, extended: bool) -> io::Result<[u8; HEADER_SIZE]> {
    let sample_count = u32::try_from(f.samples.len()).ok();
    let size = sample_count
        .and_then(|n| n.checked_mul(4))
        .and_then(|n| n.checked_add(HEADER_SIZE as u32))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "waveform exceeds DSO1 record size"))?;
    let mut h = [0u8; HEADER_SIZE];
    h[0..4].copy_from_slice(if extended { b"DSO2" } else { b"DSO1" });
    if let Some(trigger) = f.trigger.filter(|_| extended) { h[44..48].copy_from_slice(&trigger.wire()); }
    h[4..8].copy_from_slice(&size.to_le_bytes());
    h[8..16].copy_from_slice(&f.sequence.to_le_bytes());
    h[16..24].copy_from_slice(&f.hardware_frames.to_le_bytes());
    let ns = f.source_elapsed_ns.unwrap_or_else(||
        u64::try_from(f.received_at.saturating_duration_since(epoch).as_nanos()).unwrap_or(u64::MAX));
    h[24..32].copy_from_slice(&ns.to_le_bytes());
    h[32..36].copy_from_slice(&(f.samples.len() as u32).to_le_bytes());
    h[36] = f.channel.number();
    h[37] = f.channel_enabled.iter().enumerate().fold(0, |mask, (i, &on)| mask | ((on as u8) << i));
    h[38] = match f.coupling {
        Coupling::DC => 0,
        Coupling::AC => 1,
        Coupling::Ground => 2,
        Coupling::DC50 => 3,
    };
    h[39] = f.trigger_status.wire();
    let flags = u32::from(f.running) | (u32::from(f.clipped) << 1);
    h[40..44].copy_from_slice(&flags.to_le_bytes());
    let values = [
        f.x_origin,
        f.x_increment,
        f.dc_volts,
        f.mean_volts,
        f.rms_volts,
        f.min_volts,
        f.max_volts,
        f.volts_per_div,
        f.offset_volts,
        f.seconds_per_div,
        f.delay_seconds,
        f.trigger_level,
        f.transfer_fps,
        f.hardware_fps,
        f.adc_sample_rate_hz,
    ];
    for (field, value) in h[48..].chunks_exact_mut(8).zip(values) {
        field.copy_from_slice(&value.to_le_bytes());
    }
    Ok(h)
}

fn write_frame(mut out: impl Write, f: &Frame, epoch: Instant, extended: bool) -> io::Result<()> {
    out.write_all(&header(f, epoch, extended)?)?;
    // No second frame-sized allocation even for a large acquisition.
    write_samples(out, &f.samples)
}

fn write_samples(mut out: impl Write, samples: &[f32]) -> io::Result<()> {
    let mut packed = [0u8; 16 * 1024];
    for samples in samples.chunks(packed.len() / 4) {
        let bytes = &mut packed[..4 * samples.len()];
        for (dst, sample) in bytes.chunks_exact_mut(4).zip(samples) {
            dst.copy_from_slice(&sample.to_le_bytes());
        }
        out.write_all(bytes)?;
    }
    Ok(())
}

// Extended subscribers also receive a bounded heartbeat while the instrument
// is disconnected, the selected channel is off, or a trigger has no record.
fn write_gap(mut out: impl Write, channels: Option<[bool; 4]>, trigger: Option<TriggerSettings>) -> io::Result<()> {
    let mut h = [0u8; HEADER_SIZE];
    h[..4].copy_from_slice(b"DSO2");
    h[4..8].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
    h[37] = channels.map_or(255, |mask| mask.iter().enumerate().fold(0, |v, (i, on)| v | ((*on as u8) << i)));
    if let Some(t) = trigger {
        h[39] = t.status.wire();
        h[44..48].copy_from_slice(&t.wire());
        h[136..144].copy_from_slice(&t.level_volts.to_le_bytes());
    }
    out.write_all(&h)
}

// DSO3 envelopes carry one acquisition across all inputs. Nested DSO2 records
// retain each input's own calibration and sample count. Legacy readers keep
// receiving the selected input unless they explicitly request an envelope.
pub(crate) fn write_channels(out: &mut impl Write, frames: &[Option<Arc<Frame>>; 4], active: Option<Channel>,
                  channels: Option<[bool; 4]>, trigger: Option<TriggerSettings>,
                  ethernet_ip: Option<std::net::Ipv4Addr>, epoch: Instant, format: ChannelFormat) -> io::Result<()> {
    let count = frames.iter().flatten().count();
    let size = 16 + HEADER_SIZE * count.max(1)
        + frames.iter().flatten().map(|f| 4 * f.samples.len()).sum::<usize>();
    if size > MAX_CHANNEL_RECORD_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "DSO3 acquisition is too large"));
    }
    let mut size = size;
    if format != ChannelFormat::Display {
        for f in frames.iter().flatten() {
            let n = f.phase_raw.as_ref().map_or(0, |r| r.samples.len());
            size += 24 + n.min(format.max_points()) * 4;
        }
    }
    let size = size as u32;
    let mut prefix = [0u8; 16];
    prefix[..4].copy_from_slice(format.magic());
    prefix[4..8].copy_from_slice(&size.to_le_bytes());
    if let Some(ip) = ethernet_ip { prefix[8..12].copy_from_slice(&ip.octets()); }
    prefix[12] = active.map_or(0, Channel::number);
    prefix[13] = count as u8;
    out.write_all(&prefix)?;
    if count == 0 { return write_gap(out, channels, trigger); }
    for frame in frames.iter().flatten() {
        write_frame(&mut *out, frame, epoch, true)?;
        if format != ChannelFormat::Display {
            let mut meta = [0u8; 24];
            meta[0] = match frame.timed_samples { None => 0, Some(false) => 1, Some(true) => 2 };
            let raw = frame.phase_raw.as_deref();
            if let Some(raw) = raw {
                meta[4..8].copy_from_slice(&(raw.samples.len().min(format.max_points()) as u32).to_le_bytes());
                meta[8..16].copy_from_slice(&raw.x_origin.to_le_bytes());
                meta[16..24].copy_from_slice(&raw.x_increment.to_le_bytes());
            }
            out.write_all(&meta)?;
            if let Some(raw) = raw { write_samples(&mut *out, &raw.samples[..raw.samples.len().min(format.max_points())])?; }
        }
    }
    Ok(())
}

/// Subscriber threads, at most MAX_CLIENTS at once. A further connection is closed.
#[derive(Default)]
struct Clients(Vec<thread::JoinHandle<()>>);

impl Clients {
    fn spawn<S: Send + 'static>(&mut self, hub: &Arc<Hub>, stream: S, serve: fn(S, &Arc<Hub>, u64) -> io::Result<()>) {
        self.0.retain(|client| !client.is_finished());
        if self.0.len() == MAX_CLIENTS {
            return;
        }
        let server = hub.clone();
        let seen = server.latest.lock().unwrap().generation;
        let worker = thread::Builder::new().name("dso-stream-client".into()).spawn(move || {
            if let Err(e) = serve(stream, &server, seen) {
                if !matches!(e.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset) {
                    eprintln!("DSO stream subscriber: {e}");
                }
            }
        });
        match worker {
            Ok(worker) => self.0.push(worker),
            Err(e) => eprintln!("DSO stream subscriber: {e}"),
        }
    }
}

#[cfg(not(makepad_os))]
fn listen(hub: Arc<Hub>) -> io::Result<()> {
    let (listener, owner) = endpoint::bind(&endpoint::directory()?, "stream")?;
    eprintln!("DSO waveform stream: {}", owner.path.display());
    let mut clients = Clients::default();
    for incoming in listener.incoming() {
        let stream = match incoming {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        clients.spawn(&hub, stream, serve);
    }
    Ok(())
}

/// What one subscriber asked for in its request lines.
#[derive(Clone, Copy)]
struct Requests {
    /// 1 or 2: single DSO1 or DSO2 records; 3: DSO3 envelopes; 4: also DSO4 logic.
    version: u8,
    phase: bool,
    wide_pages: bool,
    settings: bool,
    family: bool,
    path: bool,
    generator: bool,
    /// Each (re)subscription asks for the current record once more.
    logic_epoch: u32,
    path_epoch: u32,
    generator_epoch: u32,
}

impl Requests {
    const NONE: Self = Self {
        version: 1, phase: false, wide_pages: false, settings: false, family: false, path: false, generator: false,
        logic_epoch: 0, path_epoch: 0, generator_epoch: 0,
    };

    /// Applies one request line. False for a line that is not a stream request.
    fn apply(&mut self, line: &[u8]) -> bool {
        let digital = self.version == 4;
        match line {
            b"DSO2" => self.version = 2,
            b"DSO3" => self.version = 3,
            b"DSO4" if self.version >= 3 => self.version = 4,
            b"DSO5" if self.version >= 3 => self.phase = true,
            b"DSO6" if self.version >= 3 => self.settings = true,
            b"DSOB" if self.version >= 3 => {
                self.generator = true;
                self.generator_epoch = self.generator_epoch.wrapping_add(1);
            }
            b"NOGN" => self.generator = false,
            b"DSOA" if self.version >= 3 => {
                self.path = true;
                self.path_epoch = self.path_epoch.wrapping_add(1);
            }
            b"NOTR" => self.path = false,
            b"DSO8" if self.version >= 3 => self.family = true,
            b"DSO7" if self.version >= 3 => self.wide_pages = true,
            b"NOXY" => self.phase = false,
            _ => return false,
        }
        if self.version == 4 && !digital {
            self.logic_epoch = self.logic_epoch.wrapping_add(1);
        }
        true
    }
}

/// Counts one subscriber in a feature's subscriber total while it is on.
struct Subscription(bool, &'static AtomicUsize);

impl Subscription {
    fn set(&mut self, on: bool) {
        if self.0 == on { return; }
        if on { self.1.fetch_add(1, Ordering::AcqRel); }
        else { self.1.fetch_sub(1, Ordering::AcqRel); }
        self.0 = on;
    }
}

impl Drop for Subscription { fn drop(&mut self) { self.set(false); } }

/// The hub state one subscriber pass writes from, copied under the hub lock.
struct Published {
    changed: bool,
    frames: [Option<Arc<Frame>>; 4],
    active: Option<Channel>,
    ethernet_ip: Option<std::net::Ipv4Addr>,
    channels: Option<[bool; 4]>,
    trigger: Option<TriggerSettings>,
    options: crate::input_options::All,
    family: crate::trigger_family::Settings,
    generator: Option<crate::generator::Settings>,
    path: crate::trigger_path::Settings,
    logic: Option<Arc<LogicSnapshot>>,
    logic_generation: u64,
}

/// One subscriber's negotiated and delivered records, shared by the Unix and LAN servers.
struct Subscriber {
    requests: Requests,
    digital: Subscription,
    phase: Subscription,
    path: Subscription,
    generator: Subscription,
    seen: u64,
    seen_logic: u64,
    last_generator: Option<Option<crate::generator::Settings>>,
    last_path: Option<crate::trigger_path::Settings>,
    last_family: Option<crate::trigger_family::Settings>,
    last_options: Option<crate::input_options::All>,
}

impl Subscriber {
    fn new(seen: u64) -> Self {
        Self {
            requests: Requests::NONE,
            digital: Subscription(false, &LOGIC_CLIENTS),
            phase: Subscription(false, &PHASE_CLIENTS),
            path: Subscription(false, &TRIGGER_PATH_CLIENTS),
            generator: Subscription(false, &GENERATOR_CLIENTS),
            seen,
            seen_logic: u64::MAX,
            last_generator: None,
            last_path: None,
            last_family: None,
            last_options: None,
        }
    }

    fn request(&mut self, next: Requests) {
        if next.logic_epoch != self.requests.logic_epoch { self.seen_logic = u64::MAX; }
        if next.path_epoch != self.requests.path_epoch { self.last_path = None; }
        if next.generator_epoch != self.requests.generator_epoch { self.last_generator = None; }
        self.digital.set(next.version == 4);
        self.phase.set(next.phase);
        self.path.set(next.path);
        self.generator.set(next.generator);
        self.requests = next;
    }

    /// Nothing new for this subscriber since its previous pass.
    fn idle(&self, latest: &Latest) -> bool {
        latest.generation == self.seen && (!self.digital.0 || latest.logic_generation == self.seen_logic)
    }

    fn take(&mut self, latest: &Latest) -> Published {
        let changed = latest.generation != self.seen;
        self.seen = latest.generation;
        Published {
            changed,
            frames: latest.frames.clone(),
            active: latest.active,
            ethernet_ip: latest.ethernet_ip,
            channels: latest.channels,
            trigger: latest.trigger,
            options: latest.input_options,
            family: latest.trigger_family,
            generator: latest.generator,
            path: latest.trigger_path,
            logic: latest.logic.clone(),
            logic_generation: latest.logic_generation,
        }
    }

    fn write(&mut self, out: &mut impl Write, published: Published, epoch: Instant) -> io::Result<()> {
        self.write_states(out, &published)?;
        self.write_picture(out, &published, epoch)?;
        self.write_logic(out, &published)
    }

    /// The settings that changed since they were last written, each once.
    fn write_states(&mut self, out: &mut impl Write, published: &Published) -> io::Result<()> {
        let &Published { options, family, generator, path, .. } = published;
        if self.requests.version < 3 { return Ok(()); }
        if self.generator.0 && self.last_generator != Some(generator) {
            crate::generator::write(out, generator)?;
            self.last_generator = Some(generator);
        }
        if self.path.0 && self.last_path != Some(path) {
            path.write(out)?;
            self.last_path = Some(path);
        }
        if self.requests.family && self.last_family != Some(family) {
            family.write(out)?;
            self.last_family = Some(family);
        }
        if self.requests.settings && self.last_options != Some(options) {
            crate::input_options::write(out, options)?;
            self.last_options = Some(options);
        }
        Ok(())
    }

    /// The analog channels as they are now.
    fn write_picture(&self, out: &mut impl Write, published: &Published, epoch: Instant) -> io::Result<()> {
        let &Published { changed, ref frames, active, ethernet_ip, channels, trigger, .. } = published;
        let mut frames = frames.clone();
        for slot in &mut frames {
            if slot.as_ref().is_some_and(|f| f.received_at.elapsed() >= FRESHNESS) { *slot = None; }
        }
        let version = self.requests.version;
        if version < 3 {
            let frame = active.and_then(|ch| frames[ch.index()].as_ref());
            return match frame {
                Some(f) if changed => write_frame(out, f, epoch, version == 2),
                None if version == 2 => write_gap(out, channels, trigger),
                _ => Ok(()),
            };
        }
        if changed || frames.iter().all(Option::is_none) {
            let format = match (self.phase.0, self.requests.wide_pages) {
                (false, _) => ChannelFormat::Display, (true, false) => ChannelFormat::Phase, (true, true) => ChannelFormat::Analysis,
            };
            write_channels(out, &frames, active, channels, trigger, ethernet_ip, epoch, format)?;
        }
        Ok(())
    }

    /// The digital channels, once each time they are acquired.
    fn write_logic(&mut self, out: &mut impl Write, published: &Published) -> io::Result<()> {
        if self.requests.version >= 3 && self.digital.0 && self.seen_logic != published.logic_generation {
            if let Some(logic) = &published.logic { logic_stream::write(out, logic)?; }
            self.seen_logic = published.logic_generation;
        }
        Ok(())
    }
}

// POLLOUT makes Darwin report a hangup even for a subscriber which never sends
// data. A half-closed write end still receives frames.
#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(makepad_os, allow(dead_code))]
fn peer_events(stream: &UnixStream) -> io::Result<i16> {
    use std::os::fd::AsRawFd;
    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    #[cfg(target_os = "macos")]
    type Nfds = u32;
    #[cfg(not(target_os = "macos"))]
    type Nfds = usize;
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, count: Nfds, timeout_ms: i32) -> i32;
    }
    let mut p = PollFd { fd: stream.as_raw_fd(), events: 1 | 4, revents: 0 };
    let ret = unsafe { poll(&mut p, 1, 0) };
    if ret < 0 { return Err(io::Error::last_os_error()); }
    Ok(p.revents)
}

#[cfg(target_arch = "wasm32")]
fn peer_events(_stream: &UnixStream) -> io::Result<i16> { Err(crate::host::unsupported()) }

#[cfg_attr(makepad_os, allow(dead_code))]
fn serve(mut stream: UnixStream, hub: &Arc<Hub>, seen: u64) -> io::Result<()> {
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut negotiation = true;
    let mut token = Vec::with_capacity(4);
    let mut requests = Requests::NONE;
    let mut subscriber = Subscriber::new(seen);
    loop {
        let latest = hub.latest.lock().unwrap();
        let (latest, _) = hub.changed.wait_timeout_while(latest, HEARTBEAT, |s| subscriber.idle(s)).unwrap();
        let published = subscriber.take(&latest);
        drop(latest);
        let events = match peer_events(&stream) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        if events & (8 | 16 | 32) != 0 { return Ok(()); }
        if negotiation && events & 1 != 0 {
            let mut bytes = [0u8; 32];
            let n = stream.read(&mut bytes)?;
            if n == 0 { negotiation = false; }
            for &b in &bytes[..n] {
                if b == b'\n' {
                    if !requests.apply(&token) { negotiation = false; break; }
                    token.clear();
                } else if token.len() < 4 { token.push(b); }
                else { negotiation = false; break; }
            }
            subscriber.request(requests);
        }
        subscriber.write(&mut stream, published, hub.epoch)?;
    }
}

/// LAN subscribers: the Unix socket's records over TCP. Their request lines may also
/// carry typed `CTL` controls, so a separate thread reads them while records stream.
#[cfg(any(makepad_os, test))]
mod lan {
    use super::{*, viewer::*};
    use std::net::{Shutdown, TcpStream};

    /// Accepts LAN subscribers for the life of the app. Early in boot the network
    /// stack can refuse the bind, so it is retried until it succeeds.
    #[cfg(makepad_os)]
    pub(super) fn listen(hub: Arc<Hub>) {
        let mut clients = Clients::default();
        let mut reported = None;
        while !hub.ended.load(Ordering::Acquire) {
            match std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, TCP_STREAM_PORT)) {
                Ok(listener) => {
                    eprintln!("DSO TCP waveform stream: 0.0.0.0:{TCP_STREAM_PORT}");
                    reported = None;
                    let error = loop {
                        match listener.accept() {
                            Ok((stream, _)) => clients.spawn(&hub, stream, serve_tcp_stream),
                            Err(e) if !hub.ended.load(Ordering::Acquire) && matches!(e.kind(), io::ErrorKind::Interrupted
                                | io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset) => {}
                            Err(e) => break e,
                        }
                    };
                    eprintln!("DSO TCP waveform stream: {error}; listening again");
                }
                Err(error) if reported != Some(error.kind()) => {
                    eprintln!("DSO TCP waveform stream: {error}; retrying");
                    reported = Some(error.kind());
                }
                Err(_) => {}
            }
            thread::sleep(Duration::from_millis(500));
        }
    }

    /// Serves one LAN subscriber until either side closes. Request lines are read on a
    /// second thread, so a subscriber that never writes still receives records.
    pub(super) fn serve_tcp_stream(mut stream: TcpStream, hub: &Arc<Hub>, seen: u64) -> io::Result<()> {
        stream.set_nodelay(true)?;
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let socket = stream.try_clone()?;
        let mut viewer = Viewer::new(hub, seen, Subscription(false, &ATTACHED), false);
        let input = viewer.input();
        thread::scope(|scope| {
            thread::Builder::new().name("dso-stream-tcp-rx".into()).spawn_scoped(scope, || read(socket, input))?;
            let result = loop {
                match viewer.write_next(&mut stream, None) {
                    Ok(true) => {}
                    Ok(false) => break Ok(()),
                    Err(error) => break Err(error),
                }
            };
            // Ends the reader's blocking read; the scope then joins it.
            let _ = stream.shutdown(Shutdown::Both);
            result
        })
    }

    fn read(mut socket: TcpStream, viewer: ViewerInput) {
        let mut line = Vec::with_capacity(MAX_REQUEST_LINE);
        let mut overlong = false;
        let mut bytes = [0u8; 1024];
        loop {
            let n = match socket.read(&mut bytes) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            for &byte in &bytes[..n] {
                if byte != b'\n' {
                    if line.len() < MAX_REQUEST_LINE { line.push(byte); } else { overlong = true; }
                    continue;
                }
                if !std::mem::take(&mut overlong) {
                    viewer.0.lines(std::iter::once(line.strip_suffix(b"\r").unwrap_or(&line)));
                }
                line.clear();
            }
        }
        viewer.close();
    }
}

#[cfg(test)]
mod logic_tests {
    use super::*;

    #[test]
    fn socket_negotiation_delivers_analog_and_digital_then_unsubscribes() {
        let hub = Arc::new(Hub::new());
        {
            let mut latest = hub.latest.lock().unwrap();
            latest.generation = 1;
            latest.channels = Some([false;4]);
            latest.logic = Some(Arc::new(LogicSnapshot { enabled: Some(false), status: "Disabled".into(), ..Default::default() }));
            latest.logic_generation = 1;
        }
        let (mut client, server) = UnixStream::pair().unwrap();
        client.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        client.write_all(b"DSO2\nDSO3\nDSO").unwrap();
        let task = { let hub=hub.clone(); thread::spawn(move || serve(server, &hub, 0)) };
        let read_magic = |client: &mut UnixStream| {
            let mut magic = [0;4]; client.read_exact(&mut magic).unwrap(); magic
        };
        let read_gap = |client: &mut UnixStream| {
            assert_eq!(&read_magic(client),b"DSO3");
            let mut prefix=[0;12]; client.read_exact(&mut prefix).unwrap();
            let len = u32::from_le_bytes(prefix[..4].try_into().unwrap()) as usize;
            let mut body=vec![0;len-16]; client.read_exact(&mut body).unwrap();
            assert_eq!(&body[..4],b"DSO2");
        };
        read_gap(&mut client);
        client.write_all(b"4\n").unwrap();
        { hub.latest.lock().unwrap().generation+=1; hub.changed.notify_all(); }
        read_gap(&mut client);
        assert_eq!(&read_magic(&mut client), b"DSO4");
        let digital=logic_stream::read(&mut client).unwrap();
        assert_eq!(digital.status,"Disabled"); assert!(logic_requested());
        client.write_all(b"DSO3\n").unwrap();
        { hub.latest.lock().unwrap().generation+=1; hub.changed.notify_all(); }
        read_gap(&mut client);
        assert!(!logic_requested());
        drop(client);
        { hub.latest.lock().unwrap().generation+=1; hub.changed.notify_all(); }
        let _ = task.join().unwrap();
    }
}

#[cfg(test)]
pub(crate) mod lan_tests {
    use super::{*, viewer::*};
    use crate::capture::{Capture, TriggerSlope, TriggerSource, TriggerStatus, TriggerSweep};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::sync::mpsc;

    const TRIGGER: TriggerSettings = TriggerSettings {
        sweep: TriggerSweep::Auto, source: TriggerSource::Channel(Channel::Ch1), slope: TriggerSlope::Rising,
        level_volts: 0.25, status: TriggerStatus::Triggered,
    };

    pub(crate) fn frame(channel: Channel, samples: Vec<f32>, volts_per_div: f64, sequence: u64) -> Arc<Frame> {
        Arc::new(Frame {
            timing_cache: Default::default(), unit: Default::default(), synthetic_warmup: false, phase_raw: None, timed_samples: Some(true),
            sequence, channel, channel_enabled: [true, true, false, false], samples,
            dc_volts: f64::NAN, mean_volts: 0.0, rms_volts: 0.5, min_volts: -1.0, max_volts: 1.0, clipped: false,
            x_increment: 1e-6, adc_sample_rate_hz: 1e9, x_origin: -5e-4, volts_per_div, offset_volts: 0.0,
            seconds_per_div: 1e-4, delay_seconds: 0.0, coupling: Coupling::DC, trigger_status: TriggerStatus::Triggered,
            trigger: Some(TRIGGER), running: true, trigger_level: TRIGGER.level_volts, source_elapsed_ns: None, trigger_clock: None,
            received_at: Instant::now(), transfer_fps: 60.0, hardware_fps: 60.0, hardware_frames: sequence,
        })
    }

    /// A process has one capture session, so the tests that open one take turns.
    pub(crate) static SESSION: Mutex<()> = Mutex::new(());

    fn recording_sink(hub: &Hub) -> mpsc::Receiver<Control> {
        let (tx, rx) = mpsc::channel();
        *hub.control.lock().unwrap() = Some(Arc::new(move |control| tx.send(control).map_err(|e| e.to_string())));
        rx
    }

    fn ended(server: thread::JoinHandle<io::Result<()>>) {
        if let Err(e) = server.join().unwrap() {
            assert!(matches!(e.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset), "{e}");
        }
    }

    #[test]
    fn control_lines_round_trip_typed_controls_and_reject_everything_else() {
        use Channel::*;
        let carried = [
            Control::ToggleChannel(Ch1), Control::EnablePair(Ch4, Ch2), Control::SelectChannel(Ch3),
            Control::FocusChannel(Ch2), Control::ChannelEnabled(Ch3, false), Control::ChannelVoltsPerDiv(Ch2, 0.05),
            Control::ChannelInputScaleStep(Ch1, 0.02), Control::ChannelOffset(Ch4, -1.25),
            Control::ChannelCoupling(Ch2, Coupling::AC), Control::VoltsPerDiv(2.0), Control::OffsetVolts(0.1),
            Control::SecondsPerDiv(1e-6), Control::DelaySeconds(-2.5e-4), Control::Coupling(Coupling::Ground),
            Control::Running(true), Control::TriggerLevel(-0.3), Control::TriggerSweep(TriggerSweep::Normal),
            Control::TriggerSlope(TriggerSlope::Either), Control::TriggerSource(Ch4),
            Control::EdgeCriteria(Ch3, TriggerSlope::Falling, 0.125), Control::Single, Control::ForceTrigger,
            Control::Autoset, Control::ClearDisplay, Control::DefaultSetup,
        ];
        for control in carried {
            let line = encode_control_line(control).unwrap();
            let body = line.strip_suffix('\n').unwrap();
            assert!(body.starts_with("CTL ") && body.len() <= MAX_REQUEST_LINE && !body.contains('\n'), "{line:?}");
            assert_eq!(decode_control_line(body), Some(control), "{line:?}");
        }
        assert_eq!(encode_control_line(Control::EdgeCriteria(Ch3, TriggerSlope::Falling, 0.125)).unwrap(),
            "CTL edge_criteria 3 falling 1.25e-1\n");
        assert_eq!(encode_control_line(Control::LogicEnabled(true)), None);
        for line in [
            "", "CTL", "CTL ", "ctl single", "CTL single now", "CTL  single", "CTL single ", "CTL volts_div",
            "CTL volts_div NaN", "CTL volts_div inf", "CTL volts_div -1e0", "CTL volts_div 1e400", "CTL time_div 1e9",
            "CTL channel_volts_div 5 1e0", "CTL channel_volts_div 0 1e0", "CTL channel_coupling 1 DC50",
            "CTL channel_enabled 1 yes", "CTL enable_pair 2 2", "CTL trigger_sweep sideways",
            "CTL channel_input_scale_step 1 3e-3", "CTL mod.dso.autoset()", "mod.dso.single()",
            "CTL running true; mod.dso.reset_setup()", "CTL single\nCTL autoset", "DSO3",
        ] {
            assert_eq!(decode_control_line(line), None, "{line:?}");
        }
    }

    #[test]
    fn lan_requests_skip_malformed_lines_and_keep_negotiating() {
        let hub = Arc::new(Hub::new());
        let controls = recording_sink(&hub);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let socket = listener.accept().unwrap().0;
        let server = { let hub = hub.clone(); thread::spawn(move || lan::serve_tcp_stream(socket, &hub, 0)) };
        client.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        let mut lines = b"DSO2\nCTL mod.dso.reset_setup()\nCTL volts_div NaN\nNOPE\n".to_vec();
        // An overlong line is dropped whole, even when it ends like a valid control.
        lines.extend([b'x'; MAX_REQUEST_LINE]);
        lines.extend(b"CTL single\nDSO3\r\nCTL time_div 1e-3\n");
        client.write_all(&lines).unwrap();
        assert_eq!(controls.recv_timeout(Duration::from_secs(2)).unwrap(), Control::SecondsPerDiv(1e-3));
        assert!(controls.try_recv().is_err());
        loop {
            let mut magic = [0; 4];
            client.read_exact(&mut magic).unwrap();
            let mut rest = vec![0; if &magic == b"DSO2" { HEADER_SIZE - 4 } else { 12 }];
            client.read_exact(&mut rest).unwrap();
            if &magic == b"DSO2" { continue; }
            assert_eq!(&magic, b"DSO3");
            let mut body = vec![0; u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize - 16];
            client.read_exact(&mut body).unwrap();
            assert_eq!(&body[..4], b"DSO2");
            break;
        }
        drop(client);
        ended(server);
    }

    /// One publication of two inputs that share an acquisition.
    fn publish_inputs(hub: &Hub, sequence: u64) {
        hub.publish(Some(&Snapshot {
            setup: Default::default(), ethernet_ip: Some(Ipv4Addr::new(192, 0, 2, 7)), trigger: Some(TRIGGER),
            status: String::new(), frame: None, active_channel: Some(Channel::Ch1),
            channel_enabled: Some([true, true, false, false]),
            frames: [Some(frame(Channel::Ch1, vec![-0.5, 0.25, 0.75], 0.5, sequence)),
                Some(frame(Channel::Ch2, vec![1.0, -1.0], 2.0, sequence)), None, None],
        }));
    }

    /// Brings a record to the page as a browser's link does.
    fn show(page: &Capture, record: Record) {
        page.host_bytes(3, &record.states);
        page.host_bytes(1, &record.picture);
    }

    #[test]
    fn an_attached_viewer_feeds_the_host_page_link_and_carries_its_controls() {
        const WAIT: Duration = Duration::from_secs(2);
        let _session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        let hub = Arc::new(Hub::new());
        let controls = recording_sink(&hub);
        // Published before anyone attached, as by an instrument that has stopped.
        publish_inputs(&hub, 1);
        let mut viewer = attach_to(&hub).unwrap();
        let input = viewer.input();
        assert_eq!(viewer.next_record(Duration::from_millis(1)), None);

        let page = Capture::start_host_page().unwrap();
        assert!(page.can_control() && page.host_lines().is_none());
        assert!(page.set(Control::Single).is_err(), "no link yet");
        page.host_bytes(0, &[1]);
        let lines = String::from_utf8(page.host_lines().unwrap()).unwrap();
        assert!(lines.starts_with("DSO2\nDSO3\n") && lines.contains("DSO6\nDSO7\nDSO8\n"), "{lines:?}");
        assert!(page.host_lines().is_none(), "requests are sent once");
        thread::scope(|scope| { scope.spawn(|| input.line(&lines)); });

        show(&page, viewer.next_record(WAIT).unwrap());
        let snapshot = page.latest();
        let (a, b) = (snapshot.frames[0].as_ref().unwrap(), snapshot.frames[1].as_ref().unwrap());
        assert_eq!((a.samples.as_slice(), b.samples.as_slice()), (&[-0.5, 0.25, 0.75][..], &[1.0, -1.0][..]));
        assert_eq!((a.sequence, b.volts_per_div, snapshot.status.as_str()), (1, 2.0, "Remote stream"));
        assert_eq!(snapshot.ethernet_ip, Some(Ipv4Addr::new(192, 0, 2, 7)));

        // Only the newest of several publications reaches a slow viewer.
        for sequence in 2..=4 { publish_inputs(&hub, sequence); }
        show(&page, viewer.next_record(WAIT).unwrap());
        assert_eq!(page.latest().frames[0].as_ref().unwrap().sequence, 4);
        assert_eq!(viewer.next_record(Duration::from_millis(1)), None);

        let sent = [Control::VoltsPerDiv(0.5), Control::Running(false)];
        for control in sent { page.set(control).unwrap(); }
        assert!(page.set(Control::LogicEnabled(true)).unwrap_err().contains("not available"));
        input.line(std::str::from_utf8(&page.host_lines().unwrap()).unwrap());
        assert_eq!([controls.recv_timeout(WAIT).unwrap(), controls.recv_timeout(WAIT).unwrap()], sent);

        // A damaged record is reported and the next complete one is shown.
        page.host_bytes(1, b"DSO3");
        assert!(page.latest().frame.is_none());
        publish_inputs(&hub, 5);
        show(&page, viewer.next_record(WAIT).unwrap());
        assert!(page.latest().frame.is_some());

        page.host_bytes(0, &[0]);
        assert!(page.latest().frame.is_none() && page.latest().status.ends_with("reconnecting"));
        assert!(page.set(Control::Single).is_err() && page.host_lines().is_none());
        page.host_bytes(0, &[1]);
        assert!(page.host_lines().unwrap().starts_with(b"DSO2\nDSO3\n"), "a new link asks again");

        let others: Vec<_> = (1..MAX_CLIENTS).map(|_| attach_to(&hub).unwrap()).collect();
        assert!(attach_to(&hub).is_none());
        drop(others);
        assert!(attach_to(&hub).is_some());
        let closing = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| input.close());
            assert_eq!(viewer.next_record(Duration::from_secs(9)), None);
        });
        assert!(viewer.input().is_closed() && closing.elapsed() < WAIT);
        input.line("CTL single");
        assert!(controls.try_recv().is_err());
    }

    #[test]
    fn a_browser_gets_no_legacy_record_and_then_the_latest_negotiated_one() {
        const WAIT: Duration = Duration::from_secs(2);
        let _session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        let hub = Arc::new(Hub::new());
        publish_inputs(&hub, 1);
        let mut viewer = attach_to(&hub).unwrap();
        // Neither what is published nor a heartbeat that is due brings a record.
        viewer.heartbeat = Instant::now();
        for sequence in 2..=9 {
            publish_inputs(&hub, sequence);
            assert_eq!(viewer.next_record(Duration::from_millis(2)), None);
        }
        // Half a negotiation asks for nothing yet.
        viewer.input().line("DSO2\n");
        let asked = Instant::now();
        assert_eq!(viewer.next_record(Duration::from_millis(20)), None);
        assert!(asked.elapsed() >= Duration::from_millis(20), "it waits instead of spinning");
        viewer.input().line("DSO3\nDSO5\nDSO6\nDSO7\nDSO8\n");
        let first = viewer.next_record(WAIT).unwrap();
        assert_eq!((&first.states[..4], &first.picture[..4]), (&b"DSO8"[..], &b"DSO7"[..]));
        assert_eq!(first.picture[24..32], 9u64.to_le_bytes(), "the newest acquisition");
        assert_eq!(viewer.next_record(Duration::from_millis(1)), None, "sent once");
        drop(viewer);

        // The same over a page's WebSocket, whose first message is already a negotiated one.
        let server = { let hub = hub.clone(); crate::web_remote::tests::serve_viewers(move || attach_to(&hub)) };
        let mut socket = crate::web_remote::tests::Page::open(server.port());
        for sequence in 10..=20 { publish_inputs(&hub, sequence); thread::sleep(Duration::from_millis(2)); }
        socket.lines(b"DSO2\nDSO3\nDSO6\nDSO7\nDSO8\n");
        let (states, picture) = (socket.message(), socket.message());
        assert_eq!((states.0, &states.1[..4]), (3, &b"DSO8"[..]));
        assert_eq!((picture.0, &picture.1[..4], &picture.1[24..32]), (1, &b"DSO3"[..], &20u64.to_le_bytes()[..]));
    }

    #[test]
    fn a_browser_shows_live_records_over_http_and_controls_the_instrument() {
        const WAIT: Duration = Duration::from_secs(5);
        let _session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        let hub = Arc::new(Hub::new());
        let controls = recording_sink(&hub);
        let server = { let hub = hub.clone(); crate::web_remote::tests::serve_viewers(move || attach_to(&hub)) };
        let mut socket = crate::web_remote::tests::Page::open(server.port());
        let page = Capture::start_host_page().unwrap();
        page.host_bytes(0, &[1]);
        socket.lines(&page.host_lines().unwrap());
        let shown = |socket: &mut crate::web_remote::tests::Page, sequence: u64| {
            let deadline = Instant::now() + WAIT;
            while page.latest().frames[0].as_ref().is_none_or(|f| f.sequence != sequence) {
                assert!(Instant::now() < deadline, "{}", page.latest().status);
                let (channel, bytes) = socket.message();
                page.host_bytes(channel, &bytes);
            }
        };
        for sequence in 1..=3 {
            publish_inputs(&hub, sequence);
            shown(&mut socket, sequence);
        }
        assert_eq!(page.latest().frames[1].as_ref().unwrap().samples, [1.0, -1.0]);
        // A stopped instrument: the last picture comes once more, in case it was lost.
        assert_eq!(socket.message().0, 1);

        for control in [Control::VoltsPerDiv(0.5), Control::Running(false)] {
            page.set(control).unwrap();
            socket.lines(&page.host_lines().unwrap());
            assert_eq!(controls.recv_timeout(WAIT).unwrap(), control);
        }
        // A browser that leaves makes room for another.
        drop(socket);
        let deadline = Instant::now() + WAIT;
        while ATTACHED.load(Ordering::Acquire) != 0 {
            assert!(Instant::now() < deadline, "the viewer outlived its browser");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn lan_viewer_receives_calibrated_inputs_and_sends_ordered_controls() {
        let _session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        let hub = Arc::new(Hub::new());
        let controls = recording_sink(&hub);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = {
            let hub = hub.clone();
            thread::spawn(move || lan::serve_tcp_stream(listener.accept()?.0, &hub, 0))
        };
        let capture = Capture::start_tcp_stream(address).unwrap();
        assert!(capture.can_control());
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut sequence = 0;
        let snapshot = loop {
            sequence += 1;
            publish_inputs(&hub, sequence);
            let snapshot = capture.latest();
            if snapshot.frames[0].is_some() && snapshot.frames[1].is_some() { break snapshot; }
            assert!(Instant::now() < deadline, "no LAN frames: {}", snapshot.status);
            thread::sleep(Duration::from_millis(5));
        };
        let (a, b) = (snapshot.frames[0].as_ref().unwrap(), snapshot.frames[1].as_ref().unwrap());
        assert_eq!((a.samples.as_slice(), b.samples.as_slice()), (&[-0.5, 0.25, 0.75][..], &[1.0, -1.0][..]));
        assert_eq!((a.volts_per_div, b.volts_per_div, a.x_increment, a.trigger), (0.5, 2.0, 1e-6, Some(TRIGGER)));
        assert_eq!((snapshot.active_channel, snapshot.channel_enabled), (Some(Channel::Ch1), Some([true, true, false, false])));
        assert_eq!((snapshot.ethernet_ip, snapshot.status.as_str()), (Some(Ipv4Addr::new(192, 0, 2, 7)), "Remote stream"));
        let sent = [
            Control::VoltsPerDiv(0.5), Control::SecondsPerDiv(1e-3), Control::ChannelEnabled(Channel::Ch2, false),
            Control::TriggerLevel(0.25), Control::Single, Control::ForceTrigger, Control::Running(false),
        ];
        for control in sent { capture.set(control).unwrap(); }
        let received: Vec<_> = sent.iter().map(|_| controls.recv_timeout(Duration::from_secs(2)).unwrap()).collect();
        assert_eq!(received, sent);
        drop(capture);
        ended(server);
        let deadline = Instant::now() + Duration::from_secs(3);
        while crate::capture::session_active() {
            assert!(Instant::now() < deadline, "LAN viewer threads outlived their capture");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_picture_reaches_the_subscribers_without_an_allocation() {
        let hub = Hub::new();
        let shown = [1, 2].map(|sequence| Snapshot {
            active_channel: Some(Channel::Ch1), channel_enabled: Some([true, false, false, false]), trigger: Some(TRIGGER),
            frames: [Some(frame(Channel::Ch1, vec![0.25; 1_000], 0.5, sequence)), None, None, None], ..Default::default()
        });
        let mut viewer = Subscriber::new(0);
        viewer.request(Requests { version: 3, ..Requests::NONE });
        let mut out = Vec::with_capacity(1 << 16);
        for (i, snapshot) in shown.iter().cycle().take(4).enumerate() {
            out.clear();
            let count = crate::test_alloc::measured(|| {
                hub.publish(Some(snapshot));
                let published = viewer.take(&hub.latest.lock().unwrap());
                viewer.write(&mut out, published, hub.epoch).unwrap();
            });
            assert!(out.len() > 4_000, "the samples are in the record");
            assert!(i == 0 || count == 0, "picture {i} took {count} allocations");
        }
    }
}
