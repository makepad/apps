//! Reader for the DSO1 wire format specified in STREAM.md. The forwarded Unix
//! socket, SSH's standard output, a MakepadOS scope's LAN stream and the page that
//! hosts a web build carry the identical sequence of records.
use crate::stream::ChannelFormat;
use super::{
    invalid, raw_page, Buffers, Channel, Control, Coupling, Frame, Shared, Snapshot, TriggerSettings, TriggerStatus,
    RESPONSE_LIMIT,
};
#[cfg(not(target_arch = "wasm32"))]
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
#[cfg(not(target_arch = "wasm32"))]
use std::os::fd::{AsFd, AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::{atomic::Ordering, mpsc::Receiver, Arc, Mutex};
use std::thread;
use crate::host::{Instant, UnixStream};
use std::time::Duration;

const HEADER: usize = 168;
/// Opens every subscription: envelopes of all inputs.
const SUBSCRIBE: &[u8] = b"DSO2\nDSO3\n";
const STALE: Duration = Duration::from_secs(3);
/// The longest wait for input before the reader checks for a stop request.
const POLL: Duration = Duration::from_millis(250);

pub(super) enum Input {
    Socket(PathBuf),
    /// A MakepadOS scope's LAN stream; the link carries this viewer's controls.
    Tcp(String, TcpLink),
    Stdin,
}

impl Input {
    pub(super) fn waiting(&self) -> String {
        match self {
            Self::Socket(path) => format!("Connecting to {}", path.display()),
            Self::Tcp(address, _) => format!("Connecting to {address}"),
            Self::Stdin => "Waiting for waveform stream on standard input".into(),
        }
    }
}

/// The write half of the current LAN stream connection, shared by the reader's
/// negotiation and the control worker. Each write goes out whole under the lock,
/// so negotiation and `CTL` lines never interleave on the wire.
#[derive(Clone, Default)]
pub(super) struct TcpLink(Arc<Mutex<Option<TcpStream>>>);

impl TcpLink {
    fn attach(&self, socket: Option<TcpStream>) {
        *self.0.lock().unwrap() = socket;
    }
}

impl Write for TcpLink {
    fn write(&mut self, lines: &[u8]) -> io::Result<usize> {
        let mut socket = self.0.lock().unwrap();
        let socket = socket.as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "The LAN stream is not connected"))?;
        socket.write_all(lines)?;
        Ok(lines.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Where a viewer's controls go: a Splash control socket, or `CTL` lines on its LAN stream.
pub(super) enum ControlRoute {
    Socket(PathBuf),
    Tcp(TcpLink),
}

impl ControlRoute {
    /// The control socket, which also takes fixture scripts.
    pub(super) fn socket(&self) -> Option<PathBuf> {
        match self {
            Self::Socket(path) => Some(path.clone()),
            Self::Tcp(_) => None,
        }
    }

    fn send(&mut self, control: Control) -> io::Result<()> {
        match self {
            Self::Socket(path) => send(path, control),
            Self::Tcp(link) => link.write_all(control_line(control)?.as_bytes()),
        }
    }
}

/// The `CTL` line that carries `control` on the stream's own connection.
fn control_line(control: Control) -> io::Result<String> {
    crate::stream::encode_control_line(control)
        .ok_or_else(|| invalid(format!("{control:?} is not available over a LAN stream")))
}

struct Channels {
    #[cfg(test)]
    format: ChannelFormat,
    frames: [Option<Frame>; 4],
    active: Option<Channel>,
    enabled: Option<[bool; 4]>,
    trigger: Option<TriggerSettings>,
    ethernet_ip: Option<std::net::Ipv4Addr>,
}

enum Record {
    Generator(Option<crate::generator::Settings>),
    TriggerPath(crate::trigger_path::Settings),
    TriggerFamily(crate::trigger_family::Settings),
    InputOptions(crate::input_options::All),
    Logic(super::LogicSnapshot),
    Channels(Channels),
    Frame(Frame),
    Gap(Option<[bool; 4]>, Option<TriggerSettings>),
}

/// Waits for the next record and reads its tag, or `None` at the end of the stream.
fn next_tag(reader: &mut impl Read) -> io::Result<Option<[u8; 4]>> {
    let mut tag = [0u8; 4];
    // EOF between frames is conclusive for stdin. An incomplete frame is an error.
    loop {
        match reader.read(&mut tag[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    reader.read_exact(&mut tag[1..])?;
    Ok(Some(tag))
}

/// Reads the rest of the record that `tag` begins.
fn decode(reader: &mut impl Read, tag: [u8; 4], buffers: &mut Buffers) -> io::Result<Record> {
    let format = match &tag {
        b"DSOB" => return crate::generator::read(reader).map(Record::Generator),
        b"DSOA" => return crate::trigger_path::Settings::read(reader).map(Record::TriggerPath),
        b"DSO8" => return crate::trigger_family::Settings::read(reader).map(Record::TriggerFamily),
        b"DSO6" => return crate::input_options::read(reader).map(Record::InputOptions),
        b"DSO4" => return crate::stream::logic_stream::read(reader).map(Record::Logic),
        b"DSO3" => ChannelFormat::Display,
        b"DSO5" => ChannelFormat::Phase,
        b"DSO7" => ChannelFormat::Analysis,
        _ => {
            let mut h = [0; HEADER];
            h[..4].copy_from_slice(&tag);
            return decode_single(reader, h, buffers);
        }
    };
    decode_channels(reader, format, buffers).map(Record::Channels)
}

fn decode_channels(reader: &mut impl Read, format: ChannelFormat, buffers: &mut Buffers) -> io::Result<Channels> {
    let mut meta = [0u8; 12];
    reader.read_exact(&mut meta)?;
    let bytes = u32::from_le_bytes(meta[..4].try_into().unwrap()) as usize;
    let ethernet_ip = std::net::Ipv4Addr::from(<[u8; 4]>::try_from(&meta[4..8]).unwrap());
    let active = match meta[8] {
        0 => None, 1 => Some(Channel::Ch1), 2 => Some(Channel::Ch2),
        3 => Some(Channel::Ch3), 4 => Some(Channel::Ch4),
        _ => return Err(invalid("Invalid DSO3 active input")),
    };
    let count = usize::from(meta[9]);
    let maximum = crate::stream::MAX_CHANNEL_RECORD_BYTES + if format == ChannelFormat::Display { 0 } else { 4 * (24 + 4 * format.max_points()) };
    if count > 4 || meta[10..] != [0, 0] || bytes < 16 + HEADER * count.max(1)
        || bytes > maximum {
        return Err(invalid("Invalid DSO3 acquisition dimensions"));
    }
    let mut body = reader.take((bytes - 16) as u64);
    let mut result = Channels {
        #[cfg(test)]
        format,
        frames: Default::default(), active, enabled: None, trigger: None,
        ethernet_ip: (!ethernet_ip.is_unspecified()).then_some(ethernet_ip),
    };
    let mut capture_id = None;
    for _ in 0..count.max(1) {
        let mut h = [0; HEADER];
        body.read_exact(&mut h[..4])?;
        if &h[..4] != b"DSO2" { return Err(invalid("Expected DSO2 input in DSO3 acquisition")); }
        match decode_single(&mut body, h, buffers)? {
            Record::Frame(mut frame) if count > 0 => {
                if format != ChannelFormat::Display { read_phase(&mut body, &mut frame, format.max_points(), &mut buffers.phase)?; }
                let index = frame.channel.index();
                let id = (frame.sequence, frame.hardware_frames);
                if result.frames[index].is_some() || capture_id.is_some_and(|prev| prev != id)
                    || (capture_id.is_some() && (result.enabled != Some(frame.channel_enabled) || result.trigger != frame.trigger)) {
                    return Err(invalid("Inconsistent inputs in DSO3 acquisition"));
                }
                capture_id = Some(id);
                result.enabled = Some(frame.channel_enabled);
                result.trigger = frame.trigger;
                result.frames[index] = Some(frame);
            }
            Record::Gap(enabled, trigger) if count == 0 => {
                result.enabled = enabled;
                result.trigger = trigger;
            }
            _ => return Err(invalid("Unexpected DSO3 acquisition contents")),
        }
    }
    if body.limit() != 0 { return Err(invalid("Unexpected trailing DSO3 acquisition data")); }
    if active.is_some_and(|ch| !result.enabled.is_some_and(|mask| mask[ch.index()])) {
        return Err(invalid("Disabled DSO3 active input"));
    }
    Ok(result)
}

/// Reads `count` volts into the storage of `samples`, which grows from received data only: a
/// truncated stream cannot allocate the entire length advertised by a damaged header.
fn read_samples(reader: &mut impl Read, count: usize, samples: &mut Vec<f32>, fault: &str) -> io::Result<()> {
    samples.clear();
    samples.reserve(count.min(4096));
    let mut buffer = [0u8; 16 * 1024];
    while samples.len() < count {
        let n = (count - samples.len()).min(buffer.len() / 4);
        let bytes = &mut buffer[..4 * n];
        reader.read_exact(bytes)?;
        for word in bytes.chunks_exact(4) {
            let v = f32::from_le_bytes(word.try_into().unwrap());
            if !v.is_finite() { return Err(invalid(fault)); }
            samples.push(v);
        }
    }
    Ok(())
}

fn read_phase(reader: &mut impl Read, frame: &mut Frame, max_points: usize, spare: &mut Vec<Arc<super::PhaseSamples>>) -> io::Result<()> {
    let mut meta = [0u8; 24];
    reader.read_exact(&mut meta)?;
    if meta[1..4] != [0; 3] { return Err(invalid("Invalid X–Y record flags")); }
    frame.timed_samples = match meta[0] { 0 => None, 1 => Some(false), 2 => Some(true), _ => return Err(invalid("Unknown X–Y sample kind")) };
    let n = u32::from_le_bytes(meta[4..8].try_into().unwrap()) as usize;
    if n == 0 {
        if meta[8..] != [0; 16] { return Err(invalid("Invalid empty X–Y page")); }
        return Ok(());
    }
    let x_origin = f64::from_le_bytes(meta[8..16].try_into().unwrap());
    let x_increment = f64::from_le_bytes(meta[16..24].try_into().unwrap());
    if !(2..=max_points).contains(&n) || !x_origin.is_finite() || !x_increment.is_finite() || x_increment <= 0.0 {
        return Err(invalid("Invalid X–Y page dimensions"));
    }
    frame.phase_raw = Some(raw_page(spare, x_origin, x_increment, |samples| read_samples(reader, n, samples, "Invalid X–Y voltage"))?);
    Ok(())
}

fn decode_single(reader: &mut impl Read, mut h: [u8; HEADER], buffers: &mut Buffers) -> io::Result<Record> {
    reader.read_exact(&mut h[4..])?;
    let extended = match &h[..4] {
        b"DSO1" => false,
        b"DSO2" => true,
        _ => return Err(invalid("Expected a DSO waveform stream")),
    };
    let u32_at = |offset| u32::from_le_bytes(h[offset..offset + 4].try_into().unwrap());
    let u64_at = |offset| u64::from_le_bytes(h[offset..offset + 8].try_into().unwrap());
    let float = |offset| f64::from_bits(u64_at(offset));
    let count = u32_at(32) as usize;
    // The instrument can publish at most 32 Mi WORDs per SCPI response.
    if count > RESPONSE_LIMIT / 2 || u32_at(4) as usize != HEADER + count * 4 {
        return Err(invalid("Invalid DSO1 record length or sample count"));
    }
    let trigger_status = TriggerStatus::from_wire(h[39])?;
    let trigger = if u32_at(44) == 0 {
        None
    } else if extended {
        Some(TriggerSettings::from_wire(
            &h[44..48],
            float(136),
            trigger_status,
        )?)
    } else {
        return Err(invalid("Invalid reserved DSO1 metadata"));
    };
    let channel_enabled = std::array::from_fn(|i| h[37] & (1 << i) != 0);
    if count == 0 {
        if !extended || h[36] != 0 || (h[37] > 15 && h[37] != 255) || h[38] != 0 || u32_at(40) != 0
        {
            return Err(invalid("Invalid stream status record"));
        }
        return Ok(Record::Gap(
            (h[37] != 255).then_some(channel_enabled),
            trigger,
        ));
    }
    let channel = match h[36] {
        1 => Channel::Ch1,
        2 => Channel::Ch2,
        3 => Channel::Ch3,
        4 => Channel::Ch4,
        _ => return Err(invalid("Invalid DSO1 channel")),
    };
    let coupling = match h[38] {
        0 => Coupling::DC,
        1 => Coupling::AC,
        2 => Coupling::Ground,
        3 => Coupling::DC50,
        _ => return Err(invalid("Invalid DSO1 coupling")),
    };
    if h[37] & 0xf0 != 0 || !channel_enabled[(h[36] - 1) as usize] || u32_at(40) & !3 != 0 {
        return Err(invalid("Invalid DSO1 channel or flags"));
    }
    let (x_increment, volts_per_div, seconds_per_div, adc_sample_rate_hz) =
        (float(56), float(104), float(120), float(160));
    if (48..HEADER)
        .step_by(8)
        .any(|p| !float(p).is_finite() && !(p == 64 && float(p).is_nan()))
        || x_increment <= 0.
        || volts_per_div <= 0.
        || seconds_per_div <= 0.
        || adc_sample_rate_hz <= 0.
        || float(80) < 0.
        || float(88) > float(96)
        || float(144) < 0.
        || float(152) < 0.
    {
        return Err(invalid("Invalid DSO1 waveform calibration or telemetry"));
    }

    let mut samples = buffers.samples.pop().unwrap_or_default();
    read_samples(reader, count, &mut samples, "Invalid DSO1 voltage")?;
    Ok(Record::Frame(Frame {
        timing_cache: Default::default(), unit: Default::default(), synthetic_warmup: false, phase_raw: None, timed_samples: None,
        sequence: u64_at(8),
        hardware_frames: u64_at(16),
        // The publisher and the viewer have different monotonic clock epochs.
        // The UI uses local receipt for freshness, and preamble times for the trace.
        source_elapsed_ns: Some(u64_at(24)),
        trigger_clock: None,
        received_at: Instant::now(),
        channel,
        channel_enabled,
        samples,
        coupling,
        trigger_status,
        trigger,
        running: u32_at(40) & 1 != 0,
        clipped: u32_at(40) & 2 != 0,
        x_origin: float(48),
        x_increment,
        dc_volts: float(64),
        mean_volts: float(72),
        rms_volts: float(80),
        min_volts: float(88),
        max_volts: float(96),
        volts_per_div,
        offset_volts: float(112),
        seconds_per_div,
        delay_seconds: float(128),
        trigger_level: float(136),
        transfer_fps: float(144),
        hardware_fps: float(152),
        adc_sample_rate_hz,
    }))
}

/// A stream input that waits at most POLL for data, so a quiet stream never
/// hides a stop request.
trait Readable: Read {
    fn readable(&self) -> io::Result<bool>;
}

#[cfg(not(target_arch = "wasm32"))]
impl Readable for File {
    fn readable(&self) -> io::Result<bool> { poll_input(self.as_raw_fd()) }
}

impl Readable for UnixStream {
    #[cfg(not(target_arch = "wasm32"))]
    fn readable(&self) -> io::Result<bool> { poll_input(self.as_raw_fd()) }
    #[cfg(target_arch = "wasm32")]
    fn readable(&self) -> io::Result<bool> { Err(crate::host::unsupported()) }
}

/// A LAN stream's read timeout bounds each read instead of `poll`.
impl Readable for TcpStream {
    fn readable(&self) -> io::Result<bool> { Ok(true) }
}

// POLLIN, HUP and ERR all warrant a read: a closing pipe can still hold complete records.
#[cfg(not(target_arch = "wasm32"))]
fn poll_input(fd: RawFd) -> io::Result<bool> {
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
        fn poll(fds: *mut PollFd, n: Nfds, timeout_ms: i32) -> i32;
    }
    let mut fd = PollFd { fd, events: 1, revents: 0 };
    // SAFETY: `fd` is one valid pollfd for the duration of the call.
    match unsafe { poll(&mut fd, 1, POLL.as_millis() as i32) } {
        0 => Ok(false),
        n if n > 0 => Ok(true),
        _ => {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted { Ok(false) } else { Err(e) }
        }
    }
}

/// One connection to a publisher, whatever carries its records: what this viewer has
/// asked for, and the settings reported between acquisitions.
struct Session {
    can_control: bool,
    /// Request lines reach the publisher. A plain pipe carries what it was started with.
    negotiates: bool,
    last_complete: Instant,
    waiting: bool,
    digital_requested: bool,
    phase_requested: bool,
    supports_instrument_settings: bool,
    generator_requested: bool,
    generator_supported: bool,
    generator_current: bool,
    path_requested: bool,
    path_supported: bool,
    negotiated: bool,
    family: crate::trigger_family::Settings,
    generator: Option<crate::generator::Settings>,
    path: crate::trigger_path::Settings,
    options: crate::input_options::All,
}

impl Session {
    fn open(shared: &Shared, can_control: bool, negotiates: bool) -> Self {
        *shared.session_started.lock().unwrap() = Some(Instant::now());
        shared.logic.publish_remote(super::LogicSnapshot { status: "Waiting for DSO4 digital data (dso-stream --logic)".into(), ..Default::default() });
        Self {
            can_control, negotiates, last_complete: Instant::now(), waiting: false,
            digital_requested: false, phase_requested: false, supports_instrument_settings: false,
            generator_requested: false, generator_supported: false, generator_current: false,
            path_requested: false, path_supported: false, negotiated: false,
            family: Default::default(), generator: None, path: Default::default(), options: Default::default(),
        }
    }

    /// Older publishers stop parsing after an unknown version. Their supported features
    /// must be negotiated first on a new connection when the wanted set changes.
    fn needs_new_connection(&self, shared: &Shared) -> bool {
        let sampling_changed = shared.logic.watched() != self.digital_requested || shared.phase_wanted() != self.phase_requested;
        let optional_changed = shared.trigger_path_wanted.load(Ordering::Acquire) != self.path_requested
            || shared.generator_wanted.load(Ordering::Acquire) != self.generator_requested;
        let unknown_extension = self.path_requested && !self.path_supported || self.generator_requested && !self.generator_supported;
        self.negotiated && (sampling_changed && !self.supports_instrument_settings
            || unknown_extension && (sampling_changed || optional_changed))
    }

    /// The request lines for whatever this viewer newly wants, or no longer does.
    fn requests(&mut self, shared: &Shared) -> Vec<u8> {
        let mut lines = Vec::new();
        let digital = shared.logic.watched();
        if digital != self.digital_requested {
            lines.extend(if digital { b"DSO4\n" } else { b"DSO3\n" });
            self.digital_requested = digital;
        }
        let phase = shared.phase_wanted();
        if phase != self.phase_requested {
            lines.extend(if phase { b"DSO5\n" } else { b"NOXY\n" });
            self.phase_requested = phase;
        }
        if !self.negotiated {
            lines.extend(b"DSO6\nDSO7\nDSO8\n");
            self.negotiated = true;
        }
        let path = shared.trigger_path_wanted.load(Ordering::Acquire);
        if path != self.path_requested {
            lines.extend(if path { b"DSOA\n" } else { b"NOTR\n" });
            self.path_requested = path;
        }
        let generator = shared.generator_wanted.load(Ordering::Acquire);
        if generator != self.generator_requested {
            lines.extend(if generator { b"DSOB\n" } else { b"NOGN\n" });
            self.generator_requested = generator;
            self.generator_current = false;
        }
        lines
    }

    /// Clears the picture once when complete records stop arriving.
    fn check_stale(&mut self, shared: &Shared) {
        if !self.waiting && self.last_complete.elapsed() >= STALE {
            shared.publish("Waiting for a complete stream frame", None, None, None, None);
            self.waiting = true;
        }
    }

    fn settle(&self, setup: &mut super::InputSetup) {
        setup.options = self.options;
        setup.trigger_family = self.family;
        if !self.negotiates || self.generator_requested && self.generator_current { setup.generator = self.generator; }
        if !self.negotiates || self.path_requested { setup.trigger_path = self.path; }
    }

    fn apply(&mut self, record: Record, shared: &Shared) {
        self.last_complete = Instant::now();
        self.waiting = false;
        let live = if self.can_control { "Remote stream" } else { "Read-only stream" };
        match record {
            Record::Generator(next) => {
                self.generator = next;
                self.generator_supported = true;
                self.generator_current = true;
            }
            Record::TriggerPath(next) => {
                self.path = next;
                self.path_supported = true;
            }
            Record::TriggerFamily(next) => {
                self.family = next;
                self.supports_instrument_settings = true;
            }
            Record::InputOptions(confirmed) => self.options = confirmed,
            Record::Logic(s) => return shared.logic.publish_remote(s),
            Record::Channels(batch) => {
                let status = if batch.frames.iter().any(Option::is_some) { live }
                    else if batch.enabled.is_some() { "Waiting for remote waveform" } else { "Remote instrument is disconnected" };
                let mut setup = super::InputSetup::from_frames(&batch.frames);
                self.settle(&mut setup);
                return shared.publish_channels(status, batch.frames, batch.active, batch.enabled, batch.trigger, batch.ethernet_ip, Some(setup));
            }
            Record::Frame(frame) => {
                let channels = frame.channel_enabled;
                let trigger = frame.trigger;
                return shared.publish(live, Some(frame), Some(channels), trigger, None);
            }
            Record::Gap(channels, trigger) => {
                let status = if channels.is_some() { "Waiting for remote waveform" } else { "Remote instrument is disconnected" };
                return shared.publish(status, None, channels, trigger, None);
            }
        }
        // A setting shows at once: an instrument that is stopped sends no further waveform.
        shared.revise_setup(|setup| self.settle(setup));
    }
}

// Wait before reading an unbuffered fd so stdin can stay open across a long
// acquisition gap and a dropped viewer always releases its capture worker.
struct Reader<'a, R, W> {
    source: R,
    shared: &'a Shared,
    session: Session,
    last_input: Instant,
    negotiation: Option<W>,
}

impl<R: Readable, W: Write> Read for Reader<'_, R, W> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        loop {
            if let Some(tx) = &mut self.negotiation {
                if self.session.needs_new_connection(self.shared) {
                    return Err(io::Error::new(io::ErrorKind::ConnectionReset, "Updating legacy stream subscriptions"));
                }
                let lines = self.session.requests(self.shared);
                if !lines.is_empty() { tx.write_all(&lines)?; }
            }
            if self.shared.stopping.load(Ordering::Acquire) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            if self.session.negotiates && self.last_input.elapsed() >= STALE {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Waveform stream is idle",
                ));
            }
            self.session.check_stale(self.shared);
            if self.source.readable()? {
                match self.source.read(bytes) {
                    // A LAN stream's read timeout elapsed without data.
                    Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
                    result => {
                        let n = result?;
                        if n != 0 {
                            self.last_input = Instant::now();
                        }
                        return Ok(n);
                    }
                }
            }
        }
    }
}

fn receive<R: Readable, W: Write>(
    source: R,
    shared: &Shared,
    can_control: bool,
    negotiation: Option<W>,
) -> io::Result<()> {
    let session = Session::open(shared, can_control, negotiation.is_some());
    let mut reader = Reader { source, shared, session, last_input: Instant::now(), negotiation };
    let mut buffers = Buffers::default();
    while let Some(tag) = next_tag(&mut reader)? {
        // The UI let go of pictures during the wait.
        shared.mailbox.lock().unwrap().retired.refill(&mut buffers);
        let record = decode(&mut reader, tag, &mut buffers)?;
        reader.session.apply(record, shared);
    }
    Ok(())
}

/// The stream as the web page that hosts this viewer delivers it: the page owns the
/// connection, hands over whole publications, and takes the viewer's lines back.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
pub(super) struct HostLink {
    /// Present while the page's connection is up.
    session: Option<Session>,
    /// Lines waiting for the page, in order.
    outbox: Vec<u8>,
    buffers: Buffers,
}

#[cfg(any(target_arch = "wasm32", test))]
impl HostLink {
    /// The page's connection came up, or was lost and is being made again.
    pub(super) fn connected(&mut self, up: bool, shared: &Shared) {
        self.outbox.clear();
        if up {
            self.outbox.extend(SUBSCRIBE);
            self.session = Some(Session::open(shared, true, true));
        } else if self.session.take().is_some() {
            lost(HOST_PAGE, "connection lost", shared);
        }
    }

    /// Shows the records of one message, in order.
    pub(super) fn publication(&mut self, mut bytes: &[u8], shared: &Shared) {
        let Some(session) = &mut self.session else { return };
        loop {
            shared.mailbox.lock().unwrap().retired.refill(&mut self.buffers);
            match next_tag(&mut bytes).and_then(|tag| tag.map(|tag| decode(&mut bytes, tag, &mut self.buffers)).transpose()) {
                Ok(Some(record)) => session.apply(record, shared),
                Ok(None) => return,
                Err(e) => return shared.publish(format_args!("{HOST_PAGE} · {e}"), None, None, None, None),
            }
        }
    }

    pub(super) fn send(&mut self, control: Control) -> Result<(), String> {
        if self.session.is_none() {
            return Err("The instrument is disconnected.".into());
        }
        self.outbox.extend(control_line(control).map_err(|e| e.to_string())?.as_bytes());
        Ok(())
    }

    /// The lines the page should send now, if any. Called every frame, so it also
    /// notices a stream that has gone quiet.
    pub(super) fn lines(&mut self, shared: &Shared) -> Option<Vec<u8>> {
        let session = self.session.as_mut()?;
        session.check_stale(shared);
        let mut lines = std::mem::take(&mut self.outbox);
        lines.extend(session.requests(shared));
        (!lines.is_empty()).then_some(lines)
    }
}

#[cfg(any(target_arch = "wasm32", test))]
pub(super) const HOST_PAGE: &str = "Scope stream";

pub(super) fn run(input: Input, can_control: bool, shared: Arc<Shared>) {
    match input {
        Input::Stdin => {
            #[cfg(target_arch = "wasm32")]
            let result: io::Result<()> = Err(crate::host::unsupported());
            #[cfg(not(target_arch = "wasm32"))]
            let result = io::stdin()
                .as_fd()
                .try_clone_to_owned()
                .and_then(|fd| receive(File::from(fd), &shared, can_control, None::<UnixStream>));
            let status = match result {
                Ok(()) => "End of waveform stream".to_owned(),
                Err(e) => format!("Waveform stream ended: {e}"),
            };
            shared.logic.reset();
            shared.publish(status, None, None, None, None);
        }
        Input::Socket(path) => reconnect(&path.display().to_string(), &shared, || {
            UnixStream::connect(&path).and_then(|mut socket| {
                socket.set_write_timeout(Some(Duration::from_secs(2)))?;
                socket.write_all(SUBSCRIBE)?;
                let negotiation = socket.try_clone()?;
                receive(socket, &shared, can_control, Some(negotiation))
            })
        }),
        Input::Tcp(address, link) => reconnect(&address, &shared, || {
            let session = connect(&address).and_then(|mut socket| {
                socket.write_all(SUBSCRIBE)?;
                link.attach(Some(socket.try_clone()?));
                receive(socket, &shared, can_control, Some(link.clone()))
            });
            link.attach(None);
            session
        }),
    }
}

/// Shows that a connection ended and that its carrier is making the next one.
fn lost(label: &str, reason: &str, shared: &Shared) {
    shared.logic.reset();
    shared.publish(format_args!("{label} · {reason} · reconnecting"), None, None, None, None);
}

/// Runs `session` until the capture stops, reporting each loss and retrying after a pause.
fn reconnect(label: &str, shared: &Shared, mut session: impl FnMut() -> io::Result<()>) {
    while !shared.stopping.load(Ordering::Acquire) {
        let reason = session()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "stream closed".into());
        lost(label, &reason, shared);
        if !shared.stopping.load(Ordering::Acquire) {
            thread::park_timeout(Duration::from_millis(600));
        }
    }
}

/// Connects to a LAN stream, trying each resolved address in turn.
fn connect(address: &str) -> io::Result<TcpStream> {
    let mut failure = io::Error::new(io::ErrorKind::NotFound, "The address did not resolve");
    for endpoint in address.to_socket_addrs()? {
        match TcpStream::connect_timeout(&endpoint, Duration::from_secs(3)) {
            Ok(socket) => {
                socket.set_nodelay(true)?;
                socket.set_write_timeout(Some(Duration::from_secs(2)))?;
                socket.set_read_timeout(Some(POLL))?;
                return Ok(socket);
            }
            Err(error) => failure = error,
        }
    }
    Err(failure)
}

// Only the finite values and closed enum variants accepted by Capture::set
// reach this encoder. No user-supplied text is interpolated as executable Splash.
fn command(c: Control) -> String {
    match c {
        Control::ToggleChannel(ch) => format!("mod.dso.toggle_channel({})", ch.number()),
        Control::EnablePair(a, b) => format!("mod.dso.enable_pair({}, {})", a.number(), b.number()),
        Control::SelectChannel(ch) => format!("mod.dso.channel({})", ch.number()),
        Control::FocusChannel(ch) => format!("mod.dso.focus_channel({})", ch.number()),
        Control::ChannelEnabled(ch, on) => {
            format!("mod.dso.channel_enabled({}, {on})", ch.number())
        }
        Control::ChannelVoltsPerDiv(ch, v) => format!("mod.dso.channel_volts_div({}, {v})", ch.number()),
        Control::ChannelInputScaleStep(ch, v) => format!("mod.dso.channel_input_scale_step({}, {v:e})", ch.number()),
        Control::ChannelOffset(ch, v) => format!("mod.dso.channel_offset({}, {v})", ch.number()),
        Control::ProbeRatio(ch,ratio) => format!("mod.dso.channel_probe({}, {ratio:e})", ch.number()),
        Control::Bandwidth(ch,band) => format!("mod.dso.channel_bandwidth({}, \"{}\")", ch.number(), band.token()),
        Control::ChannelCoupling(ch, c) => format!("mod.dso.channel_coupling({}, \"{}\")", ch.number(), c.token()),
        Control::VoltsPerDiv(v) => format!("mod.dso.volts_div({v})"),
        Control::OffsetVolts(v) => format!("mod.dso.offset({v})"),
        Control::SecondsPerDiv(v) => format!("mod.dso.time_div({v})"),
        Control::DelaySeconds(v) => format!("mod.dso.delay({v})"),
        Control::Coupling(c) => format!("mod.dso.coupling(\"{}\")", c.token()),
        Control::Running(on) => format!("mod.dso.running({on})"),
        Control::EdgeCriteria(ch,slope,v) => format!("mod.dso.edge_criteria({}, \"{}\", {v:e})", ch.number(),slope.as_str()),
        Control::TriggerLevel(v) => format!("mod.dso.trigger_level({v})"),
        Control::Generator(s,expected) => {
            let (key,_,value)=s.field();
            format!("mod.dso.generator_set({key:?},{value:?},{expected})")
        }
        Control::TriggerSetting(s) => {
            let (key,val)=s.pair();
            format!("mod.dso.trigger_setting({key:?},{val:?})")
        }
        Control::TriggerSweep(s) => format!("mod.dso.trigger_sweep(\"{}\")", s.as_str()),
        Control::TriggerSlope(s) => format!("mod.dso.trigger_slope(\"{}\")", s.as_str()),
        Control::TriggerSource(c) => format!("mod.dso.trigger_source({})", c.number()),
        Control::Single => "mod.dso.single()".into(),
        Control::ForceTrigger => "mod.dso.force()".into(),
        Control::Autoset => "mod.dso.autoset()".into(),
        Control::ClearDisplay => "mod.dso.clear_display()".into(),
        Control::DefaultSetup => "mod.dso.reset_setup()".into(),
        Control::LogicEnabled(on) => format!("mod.dso.logic_enabled({on})"),
        Control::LogicLine(n, on) => format!("mod.dso.logic_line({n}, {on})"),
        Control::LogicThreshold(pod, volts) => format!("mod.dso.logic_threshold({pod}, {volts})"),
    }
}

fn send(path: &Path, control: Control) -> io::Result<()> {
    let mut socket = UnixStream::connect(path)?;
    socket.set_write_timeout(Some(Duration::from_secs(3)))?;
    socket.set_read_timeout(Some(crate::endpoint::CONTROL_REPLY_TIMEOUT))?;
    socket.write_all(command(control).as_bytes())?;
    socket.shutdown(Shutdown::Write)?;
    let mut reply = String::new();
    let limit = 64 * 1024;
    socket.take(limit + 1).read_to_string(&mut reply)?;
    if reply.len() as u64 > limit {
        return Err(invalid("Oversized control response"));
    }
    if reply.starts_with("OK\n") {
        return Ok(());
    }
    Err(invalid(
        reply
            .strip_prefix("ERR\n")
            .unwrap_or("Invalid control response")
            .trim(),
    ))
}

pub(super) fn controls(mut route: ControlRoute, commands: Receiver<Control>, shared: Arc<Shared>) {
    while let Ok(command) = commands.recv() {
        if shared.stopping.load(Ordering::Acquire) {
            return;
        }
        let error = route.send(command)
            .err()
            .map(|e| format!("Remote control: {e}"));
        let mut mailbox = shared.mailbox.lock().unwrap();
        mailbox.viewer_control_error.clone_from(&error);
        if let Some(status) = error {
            mailbox.latest = Arc::new(Snapshot {
                setup: mailbox.latest.setup,
                frames: mailbox.latest.frames.clone(),
                active_channel: mailbox.latest.active_channel,
                ethernet_ip: mailbox.latest.ethernet_ip,
                trigger: mailbox.latest.trigger,
                status,
                frame: mailbox.latest.frame.clone(),
                channel_enabled: mailbox.latest.channel_enabled,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(reader: &mut impl Read) -> io::Result<Option<Record>> {
        next_tag(reader)?.map(|tag| super::decode(reader, tag, &mut Buffers::default())).transpose()
    }

    #[test]
    fn phase_envelope_round_trips_raw_timestamps_and_volts_without_changing_legacy_bytes() {
        let Record::Channels(batch) = decode(&mut two_channel_packet().as_slice()).unwrap().unwrap() else { panic!() };
        let mut frames: [Option<Arc<Frame>>; 4] = batch.frames.map(|f| f.map(Arc::new));
        let first = Arc::get_mut(frames[0].as_mut().unwrap()).unwrap();
        first.timed_samples = Some(false);
        first.phase_raw = Some(Arc::new(super::super::PhaseSamples {
            samples: vec![-0.34, 0.85], x_origin: -0.19, x_increment: 2.5e-9,
        }));
        Arc::get_mut(frames[1].as_mut().unwrap()).unwrap().timed_samples = Some(true);
        let packet = |phase| {
            let mut bytes = Vec::new();
            crate::stream::write_channels(&mut bytes, &frames, batch.active, batch.enabled, batch.trigger, batch.ethernet_ip, Instant::now(), if phase { ChannelFormat::Phase } else { ChannelFormat::Display }).unwrap();
            bytes
        };
        let bytes = packet(true);
        let Record::Channels(batch) = decode(&mut bytes.as_slice()).unwrap().unwrap() else { panic!() };
        let f = batch.frames[0].as_ref().unwrap();
        assert_eq!(f.timed_samples, Some(false));
        let raw = f.phase_raw.as_ref().unwrap();
        assert_eq!((&raw.samples[..], raw.x_origin, raw.x_increment), (&[-0.34, 0.85][..], -0.19, 2.5e-9));
        assert_eq!(batch.frames[1].as_ref().unwrap().timed_samples, Some(true));
        assert!(decode(&mut &bytes[..bytes.len() - 1]).is_err());
        let mut corrupt = bytes;
        let raw_meta = 16 + HEADER + 4;
        corrupt[raw_meta + 4..raw_meta + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&mut corrupt.as_slice()).is_err());
        assert_eq!(packet(false), two_channel_packet());
    }

    #[test]
    fn long_timed_window_is_negotiated_and_legacy_clients_keep_their_aperture() {
        let Record::Channels(batch) = decode(&mut two_channel_packet().as_slice()).unwrap().unwrap() else { panic!() };
        let mut frames = batch.frames.map(|f| f.map(Arc::new));
        let samples: Vec<_> = (0..crate::capture::ANALYSIS_POINTS).map(|i| i as f32 / 256.0).collect();
        Arc::get_mut(frames[0].as_mut().unwrap()).unwrap().phase_raw = Some(Arc::new(super::super::PhaseSamples {
            samples, x_origin: -0.045, x_increment: 2e-6,
        }));
        for format in [ChannelFormat::Analysis, ChannelFormat::Phase] {
            let mut wire = Vec::new();
            crate::stream::write_channels(&mut wire, &frames, batch.active, batch.enabled, batch.trigger,
                batch.ethernet_ip, Instant::now(), format).unwrap();
            let Record::Channels(decoded) = decode(&mut wire.as_slice()).unwrap().unwrap() else { panic!() };
            let page = decoded.frames[0].as_ref().unwrap().phase_raw.as_ref().unwrap();
            let count = format.max_points();
            assert_eq!(decoded.format, format);
            assert_eq!(page.samples.len(), count);
            assert_eq!(page.samples[count - 1], (count - 1) as f32 / 256.);
            assert_eq!((page.x_origin, page.x_increment), (-0.045, 2e-6));
        }
    }

    fn two_channel_packet() -> Vec<u8> {
        let mut bytes = vec![0; 16];
        bytes[..4].copy_from_slice(b"DSO3");
        bytes[8..12].copy_from_slice(&[192, 0, 2, 1]);
        bytes[12] = 2;
        bytes[13] = 2;
        for ch in 1..=2 {
            let mut h = [0; HEADER];
            h[..4].copy_from_slice(b"DSO2");
            h[4..8].copy_from_slice(&((HEADER + 4) as u32).to_le_bytes());
            h[32..36].copy_from_slice(&1u32.to_le_bytes());
            h[36] = ch;
            h[37] = 3;
            for i in [56, 104, 120, 160] { h[i..i+8].copy_from_slice(&1f64.to_le_bytes()); }
            bytes.extend_from_slice(&h);
            bytes.extend_from_slice(&(f32::from(ch) / 10.0).to_le_bytes());
        }
        let size = bytes.len() as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        bytes
    }

    /// Pictures with their raw pages, as a viewer takes them one after the other.
    #[test]
    fn a_viewer_reuses_the_storage_of_the_pictures_it_showed() {
        let Record::Channels(batch) = decode(&mut two_channel_packet().as_slice()).unwrap().unwrap() else { panic!() };
        let mut frames = batch.frames.map(|f| f.map(Arc::new));
        for frame in frames.iter_mut().flatten() {
            Arc::get_mut(frame).unwrap().phase_raw = Some(Arc::new(super::super::PhaseSamples { samples: vec![0.25; 5000], x_origin: 0., x_increment: 1. }));
        }
        let mut picture = Vec::new();
        crate::stream::write_channels(&mut picture, &frames, batch.active, batch.enabled, batch.trigger, batch.ethernet_ip, Instant::now(), ChannelFormat::Analysis).unwrap();
        let shared = Shared::new(String::new(), false);
        let mut page = HostLink::default();
        page.connected(true, &shared);
        let mut show = || crate::test_alloc::measured(|| page.publication(&picture, &shared));
        assert!((0..4).map(|_| show()).max() > Some(1), "premise: the first pictures make the storage");
        for _ in 0..4 { assert_eq!(show(), 0); }
        let shown = shared.mailbox.lock().unwrap().latest.clone();
        assert_eq!(shown.frames[1].as_ref().unwrap().phase_raw.as_ref().unwrap().samples, [0.25; 5000]);
    }

    /// A stream whose viewer shows the latest picture, and lets go of the one before, while the
    /// reader waits for the next record.
    struct Watched<'a> { bytes: &'a [u8], record: usize, shared: &'a Shared, held: Arc<Snapshot>, shown: Vec<Vec<*const f32>> }

    impl Read for Watched<'_> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if self.bytes.len() % self.record == 0 {
                self.held = self.shared.mailbox.lock().unwrap().latest.clone();
                let mut storage: Vec<_> = self.held.frames.iter().flatten().map(|f| f.samples.as_ptr()).collect();
                storage.sort();
                self.shown.push(storage);
            }
            self.bytes.read(out)
        }
    }

    impl Readable for &mut Watched<'_> {
        fn readable(&self) -> io::Result<bool> { Ok(true) }
    }

    #[test]
    fn a_picture_let_go_during_the_wait_carries_the_next_one() {
        let packet = two_channel_packet();
        let shared = Shared::new(String::new(), false);
        let bytes = packet.repeat(5);
        let held = shared.mailbox.lock().unwrap().latest.clone();
        let mut stream = Watched { bytes: &bytes, record: packet.len(), shared: &shared, held, shown: Vec::new() };
        receive(&mut stream, &shared, false, None::<Vec<u8>>).unwrap();
        let shown = &stream.shown;
        assert_eq!((shown.len(), shown[1].len()), (6, 2));
        assert_ne!(shown[1], shown[2], "a picture that is shown is never written");
        assert_eq!((&shown[3], &shown[4], &shown[5]), (&shown[1], &shown[2], &shown[1]));
    }

    #[test]
    fn grouped_stream_preserves_inputs_and_rejects_partial_or_duplicate_channels() {
        let bytes = two_channel_packet();
        let Some(Record::Channels(batch)) = decode(&mut bytes.as_slice()).unwrap() else { panic!("expected inputs") };
        assert_eq!(batch.active, Some(Channel::Ch2));
        assert_eq!(batch.enabled, Some([true, true, false, false]));
        assert_eq!(batch.ethernet_ip.unwrap().octets(), [192, 0, 2, 1]);
        for (i, expected) in [0.1, 0.2].into_iter().enumerate() {
            assert_eq!(batch.frames[i].as_ref().unwrap().samples, [expected]);
        }
        assert!(decode(&mut &bytes[..bytes.len()-1]).is_err());
        let mut duplicate = bytes;
        duplicate[16 + HEADER + 4 + 36] = 1;
        assert!(decode(&mut duplicate.as_slice()).is_err());
    }

    #[test]
    fn host_page_shows_a_setting_with_the_waveform_it_has_and_takes_a_picture_twice() {
        let shared = Shared::new(String::new(), false);
        let mut page = HostLink::default();
        page.connected(true, &shared);
        let latest = || shared.mailbox.lock().unwrap().latest.clone();
        for _ in 0..2 { page.publication(&two_channel_packet(), &shared); }
        let shown = latest();
        assert_eq!((shown.status.as_str(), shown.setup.options[0].probe_ratio), ("Remote stream", None));

        let mut options = crate::input_options::All::default();
        options[0].probe_ratio = Some(10.0);
        let mut states = Vec::new();
        crate::input_options::write(&mut states, options).unwrap();
        page.publication(&states, &shared);
        let revised = latest();
        assert!(!Arc::ptr_eq(&shown, &revised), "the panel sees a new snapshot");
        assert_eq!(revised.setup.options, options);
        assert!(Arc::ptr_eq(shown.frames[0].as_ref().unwrap(), revised.frames[0].as_ref().unwrap()));
        page.publication(&two_channel_packet(), &shared);
        assert_eq!(latest().setup.options, options);
    }

    #[test]
    fn grouped_stream_can_report_all_inputs_off() {
        let mut bytes = vec![0; 16 + HEADER];
        bytes[..4].copy_from_slice(b"DSO3");
        bytes[4..8].copy_from_slice(&((16 + HEADER) as u32).to_le_bytes());
        bytes[16..20].copy_from_slice(b"DSO2");
        bytes[20..24].copy_from_slice(&(HEADER as u32).to_le_bytes());
        let Some(Record::Channels(batch)) = decode(&mut bytes.as_slice()).unwrap() else { panic!("expected inputs") };
        assert_eq!(batch.active, None);
        assert_eq!(batch.enabled, Some([false; 4]));
        assert!(batch.frames.iter().all(Option::is_none));
    }
}

#[cfg(test)]
mod panel_control_tests {
    use super::*;
    #[test]
    fn front_panel_and_logic_actions_match_the_native_and_forwarded_setters() {
        let mut inputs = super::super::Inputs { focus: Channel::Ch3, enabled: [true,false,true,false] };
        for (op, scpi, native) in [
            (Control::ProbeRatio(Channel::Ch4,10.), ":CHAN4:PROB 1e1;", "mod.dso.channel_probe(4, 1e1)"),
            (Control::Bandwidth(Channel::Ch1,crate::input_options::Bandwidth::Full), ":CHAN1:BWL OFF;", "mod.dso.channel_bandwidth(1, \"OFF\")"),
            (Control::Autoset, ":AUToscale;", "mod.dso.autoset()"),
            (Control::ClearDisplay, ":CLEar;", "mod.dso.clear_display()"),
            (Control::DefaultSetup, "*RST;", "mod.dso.reset_setup()"),
            (Control::LogicEnabled(true), ":LA:STAT 1;", "mod.dso.logic_enabled(true)"),
            (Control::LogicLine(15,false), ":LA:DIG15:DISP 0;", "mod.dso.logic_line(15, false)"),
            (Control::LogicThreshold(2,-1.25), ":LA:POD2:THR -1.25e0;", "mod.dso.logic_threshold(2, -1.25)"),
        ] {
            op.validate().unwrap(); assert_eq!(command(op),native);
            let mut message=String::new(); op.append(&mut message,&mut inputs); assert_eq!(message,scpi);
            assert_eq!(inputs.enabled,[true,false,true,false]); assert_eq!(inputs.focus,Channel::Ch3);
        }
        for op in [Control::LogicLine(16,true),Control::LogicThreshold(0,0.0),
            Control::LogicThreshold(3,1.0),Control::LogicThreshold(2,15.01),Control::LogicThreshold(1,f64::NAN)] {
            assert!(op.validate().is_err());
        }
    }
}
