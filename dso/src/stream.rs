//! Latest-frame subscribers. The UI publishes a reference; socket and encoding work stays on workers.
use crate::capture::{Channel, Coupling, Frame, Snapshot, TriggerSettings};
use crate::capture::LogicSnapshot;
use std::sync::atomic::{AtomicUsize, Ordering};
#[path = "logic_stream.rs"]
pub(crate) mod logic_stream;
#[cfg_attr(makepad_os, allow(dead_code, unused_imports))]
use std::{
    io::{self, Read, Write},
    os::unix::{
        io::AsRawFd,
        net::UnixStream,
    },
    sync::{Arc, Condvar, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

#[cfg_attr(makepad_os, allow(unused_imports))]
use crate::endpoint;

const HEADER_SIZE: usize = 168;
#[cfg_attr(makepad_os, allow(dead_code))]
const MAX_CLIENTS: usize = 4;
// OOS caps a batched WORD reply at 64 MiB. Calibrated f32 doubles the sample bytes.
pub(crate) const MAX_CHANNEL_RECORD_BYTES: usize = 16 + 4 * HEADER_SIZE + (128 << 20);
#[cfg_attr(makepad_os, allow(dead_code))]
const FRESHNESS: Duration = Duration::from_secs(3);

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
    #[cfg_attr(makepad_os, allow(dead_code))]
    epoch: Instant,
}

impl Hub {
    fn new() -> Self {
        Self { latest: Mutex::new(Latest::default()), changed: Condvar::new(), epoch: Instant::now() }
    }

    fn publish(&self, snapshot: Option<&Snapshot>) {
        let empty = Default::default();
        let frames = snapshot.map_or(&empty, |s| &s.frames);
        let channels = snapshot.and_then(|s| s.channel_enabled);
        let trigger = snapshot.and_then(|s| s.trigger);
        let trigger_family = snapshot.map_or_else(Default::default, |s| s.setup.trigger_family);
        let generator = snapshot.and_then(|s|s.setup.generator);
        let trigger_path=snapshot.map_or_else(Default::default,|s|s.setup.trigger_path);
        let options = snapshot.map_or_else(Default::default, |s| s.setup.options);
        let active = snapshot.and_then(|s| s.active_channel);
        let ethernet_ip = snapshot.and_then(|s| s.ethernet_ip);
        let Ok(mut latest) = self.latest.try_lock() else { return };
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

pub(crate) fn latest_channel(index: usize) -> Option<Arc<Frame>> {
    let hub = HUB.get()?;
    let latest = hub.latest.lock().unwrap();
    latest.frames.get(index)?.clone()
}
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

    #[cfg_attr(makepad_os, allow(dead_code))]
    fn magic(self) -> &'static [u8; 4] {
        match self { Self::Display => b"DSO3", Self::Phase => b"DSO5", Self::Analysis => b"DSO7" }
    }
}

static LOGIC_CLIENTS: AtomicUsize = AtomicUsize::new(0);

pub fn logic_requested() -> bool { LOGIC_CLIENTS.load(Ordering::Acquire) != 0 }

pub fn publish_logic(snapshot: Arc<LogicSnapshot>) {
    let Some(hub) = HUB.get() else { return; };
    let Ok(mut state) = hub.latest.try_lock() else { return; };
    if state.logic.as_ref().is_some_and(|old| Arc::ptr_eq(old, &snapshot)) { return; }
    state.logic = Some(snapshot);
    state.logic_generation = state.logic_generation.wrapping_add(1);
    drop(state);
    hub.changed.notify_all();
}

pub fn publish(snapshot: Option<&Snapshot>) {
    let hub = HUB.get_or_init(|| {
        let hub = Arc::new(Hub::new());
        #[cfg(not(makepad_os))]
        {
            let server = hub.clone();
            if let Err(error) = thread::Builder::new().name("dso-stream-listen".into()).spawn(move || {
                if let Err(error) = listen(server) {
                    eprintln!("DSO stream: {error}");
                }
            }) {
                eprintln!("DSO stream: {error}");
            }
        }
        hub
    });
    hub.publish(snapshot);
}

#[cfg_attr(makepad_os, allow(dead_code))]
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

#[cfg_attr(makepad_os, allow(dead_code))]
fn write_frame(mut out: impl Write, f: &Frame, epoch: Instant, extended: bool) -> io::Result<()> {
    out.write_all(&header(f, epoch, extended)?)?;
    // No second frame-sized allocation even for a large acquisition.
    write_samples(out, &f.samples)
}

#[cfg_attr(makepad_os, allow(dead_code))]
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
#[cfg_attr(makepad_os, allow(dead_code))]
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
#[cfg_attr(makepad_os, allow(dead_code))]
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

#[cfg(not(makepad_os))]
fn listen(hub: Arc<Hub>) -> io::Result<()> {
    let (listener, owner) = endpoint::bind(&endpoint::directory()?, "stream")?;
    eprintln!("DSO waveform stream: {}", owner.path.display());
    let mut clients: Vec<thread::JoinHandle<()>> = Vec::new();
    for incoming in listener.incoming() {
        let stream = match incoming {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        clients.retain(|thread| !thread.is_finished());
        if clients.len() == MAX_CLIENTS {
            continue;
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
            Ok(worker) => clients.push(worker),
            Err(e) => eprintln!("DSO stream subscriber: {e}"),
        }
    }
    Ok(())
}

// POLLOUT makes Darwin report a hangup even for a subscriber which never sends
// data. A half-closed write end still receives frames.
#[cfg_attr(makepad_os, allow(dead_code))]
fn peer_events(stream: &UnixStream) -> io::Result<i16> {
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

#[cfg_attr(makepad_os, allow(dead_code))]
fn serve(mut stream: UnixStream, hub: &Hub, mut seen: u64) -> io::Result<()> {
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut negotiation = true;
    let mut token = Vec::with_capacity(4);
    let mut seen_logic = u64::MAX;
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
    let mut digital = Subscription(false, &LOGIC_CLIENTS);
    let mut phase = Subscription(false, &PHASE_CLIENTS);
    let mut path=Subscription(false,&TRIGGER_PATH_CLIENTS);
    let mut generator=Subscription(false,&GENERATOR_CLIENTS);
    let mut last_generator=None;
    let mut last_path=None;
    let mut version = 1;
    let mut settings_requested = false;
    let mut send_trigger_family = false;
    let mut last_family = None;
    let mut wide_pages = false;
    let mut last_options = None;
    loop {
        let latest = hub.latest.lock().unwrap();
        let (latest, _) =
            hub.changed.wait_timeout_while(latest, Duration::from_secs(1), |s| s.generation == seen && (!digital.0 || s.logic_generation == seen_logic)).unwrap();
        let changed = latest.generation != seen;
        let mut frames = latest.frames.clone();
        let (active, ethernet_ip) = (latest.active, latest.ethernet_ip);
        let (channels, trigger) = (latest.channels, latest.trigger);
        let options = latest.input_options;
        let family = latest.trigger_family;
        let generator_values=latest.generator;
        let path_values=latest.trigger_path;
        let (logic, logic_generation) = (latest.logic.clone(), latest.logic_generation);
        seen = latest.generation;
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
                    match token.as_slice() {
                        b"DSO2" => version = 2,
                        b"DSO3" => version = 3,
                        b"DSO4" if version >= 3 => version = 4,
                        b"DSO5" if version >= 3 => phase.set(true),
                        b"DSO6" if version >= 3 => settings_requested = true,
                        b"DSOB" if version>=3 => { generator.set(true); last_generator=None; },
                        b"NOGN" => generator.set(false),
                        b"DSOA" if version>=3 => {path.set(true); last_path=None;},
                        b"NOTR" => path.set(false),
                        b"DSO8" if version >= 3 => send_trigger_family = true,
                        b"DSO7" if version >= 3 => wide_pages = true,
                        b"NOXY" => phase.set(false),
                        _ => { negotiation = false; break; }
                    }
                    if version == 4 && !digital.0 { seen_logic = u64::MAX; }
                    digital.set(version == 4);
                    token.clear();
                } else if token.len() < 4 { token.push(b); }
                else { negotiation = false; break; }
            }
        }
        for slot in &mut frames {
            if slot.as_ref().is_some_and(|f| f.received_at.elapsed() >= FRESHNESS) { *slot = None; }
        }
        if version >= 3 {
            if generator.0 && last_generator!=Some(generator_values) {crate::generator::write(&mut stream,generator_values)?;last_generator=Some(generator_values);}
            if path.0 && last_path!=Some(path_values){path_values.write(&mut stream)?;last_path=Some(path_values);}
            if send_trigger_family && last_family != Some(family) {
                family.write(&mut stream)?;
                last_family = Some(family);
            }
            if settings_requested && last_options != Some(options) {
                crate::input_options::write(&mut stream, options)?;
                last_options = Some(options);
            }
            if changed || frames.iter().all(Option::is_none) {
                let format = match (phase.0, wide_pages) {
                    (false, _) => ChannelFormat::Display, (true, false) => ChannelFormat::Phase, (true, true) => ChannelFormat::Analysis,
                };
                write_channels(&mut stream, &frames, active, channels, trigger, ethernet_ip, hub.epoch, format)?;
            }
            if digital.0 && seen_logic != logic_generation {
                if let Some(logic) = logic { logic_stream::write(&mut stream, &logic)?; }
                seen_logic = logic_generation;
            }
        } else {
            let frame = active.and_then(|ch| frames[ch.index()].as_ref());
            match frame {
                Some(f) if changed => write_frame(&mut stream, f, hub.epoch, version == 2)?,
                None if version == 2 => write_gap(&mut stream, channels, trigger)?,
                _ => {}
            }
        }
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
