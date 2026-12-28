//! A stand-in for the USB audio hub, where the machine has none: three sound cards on a front
//! port that is not there, the sound of the simulated host, a monitor and its test tone. It
//! answers the same calls with the same records as the real one.
#![forbid(unsafe_code)]
use makepad_os_dwc3_gadget::{
    audio_monitor::*,
    audio_tap::*,
    port::{EBUSY, EINVAL, ENODEV},
};
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc, Mutex,
};

pub const ENOENT: i64 = -2;
pub const ENODATA: i64 = -61;
/// The simulated generator has no level calibration above this.
const CALIBRATED_MV: u32 = 5000;
const MOST_MV: u32 = 10_000;
/// A packet's time.
const MS: u64 = 1_000_000;

struct Card {
    id: u32,
    name: &'static str,
    playback: (u8, u8),
    capture: (u8, u8),
    rates: &'static [u32],
    /// Another program plays on it.
    busy: bool,
}
pub const MIC: u32 = 0x21;
pub const HEADSET: u32 = 0x22;
pub const SPEAKERS: u32 = 0x23;
const CARDS: [Card; 3] = [
    Card { id: MIC, name: "Measurement Mic", playback: (0, 0), capture: (1, 24), rates: &[44_100, 48_000, 96_000], busy: false },
    Card { id: HEADSET, name: "Stereo Headset", playback: (2, 16), capture: (2, 16), rates: &[44_100, 48_000], busy: false },
    Card { id: SPEAKERS, name: "Desk Speakers", playback: (2, 24), capture: (0, 0), rates: &[44_100, 48_000, 96_000], busy: true },
];
impl Card {
    fn device(&self, capturing: bool) -> AudioDevice {
        let mut name = [0; 32];
        name[..self.name.len()].copy_from_slice(self.name.as_bytes());
        let rates = AudioDevice::RATES.iter().enumerate().filter(|(_, r)| self.rates.contains(r)).fold(0, |bits, (n, _)| bits | 1 << n);
        AudioDevice {
            dev_id: self.id, vendor: 0x1209, product: 0x0a00 + self.id as u16, uac: 2,
            playback_channels: self.playback.0, playback_bits: self.playback.1,
            capture_channels: self.capture.0, capture_bits: self.capture.1, capturing, rates, name,
        }
    }
}

/// Tones of a stream: frequency and amplitude of up to three on each side.
type Tones = [[(f32, f32); 3]; 2];
const HOST: Tones = [[(480., 0.5), (960., 0.004), (1440., 0.002)], [(960., 0.25), (0., 0.), (0., 0.)]];
const VOICE: Tones = [[(220., 0.2), (440., 0.12), (1100., 0.05)], [(220., 0.2), (440., 0.1), (1320., 0.04)]];
const ROOM: Tones = [[(1000., 0.1), (50., 0.01), (2000., 0.0005)], [(1000., 0.1), (50., 0.01), (0., 0.)]];

struct Playing {
    tap: TapWriter,
    tones: Tones,
    /// Frames made since `began_ns`.
    frames: u64,
    began_ns: u64,
    last_ns: u64,
    noise: u32,
}
impl Playing {
    /// Make the packets that are due.
    fn run(&mut self, now_ns: u64) {
        let rate = u64::from(self.tap.stream().sample_rate());
        let channels = usize::from(self.tap.stream().channels);
        // Nobody looked for a while: go on from here, as after a gap on the bus.
        if now_ns.saturating_sub(self.last_ns) > 170 * MS {
            (self.began_ns, self.frames, self.last_ns) = (now_ns - 20 * MS, 0, now_ns - 20 * MS);
        }
        let mut packet = [0; 2 * 192];
        while self.last_ns + MS <= now_ns {
            self.last_ns += MS;
            let due = (self.last_ns - self.began_ns) * rate / 1_000_000_000;
            let n = (due - self.frames) as usize;
            for frame in packet[..n * channels].chunks_exact_mut(channels) {
                let t = self.frames as f64 / rate as f64;
                for (out, tones) in frame.iter_mut().zip(&self.tones) {
                    self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let noise = f64::from(self.noise as i32) * 1e-5;
                    let v: f64 = tones.iter().map(|&(hz, a)| f64::from(a) * (std::f64::consts::TAU * f64::from(hz) * t).sin()).sum();
                    *out = (v * f64::from(i32::MAX) + noise) as i32;
                }
                self.frames += 1;
            }
            self.tap.samples(&packet[..n * channels], self.last_ns);
        }
    }
}

struct Hub {
    playing: Vec<Playing>,
    opened: u32,
    status: MonitorStatus,
    probe_until: u64,
}
/// What the simulated host does with the rear port, set by the panel: bit 0 it plays to this
/// instrument, bit 1 it uses a forwarded headset.
#[derive(Default)]
pub struct RearPort(AtomicU32);
impl RearPort {
    pub fn set(&self, plays: bool, forwards: bool) {
        self.0.store(u32::from(plays) | u32::from(forwards) << 1, Ordering::Relaxed);
    }
}

/// Clones share the hub, as the callers of the real one do.
#[derive(Clone)]
pub struct SimHub {
    hub: Arc<Mutex<Hub>>,
    pub rear: Arc<RearPort>,
    clock: Clock,
}
#[derive(Clone)]
pub enum Clock {
    System,
    #[cfg(test)]
    Set(Arc<std::sync::atomic::AtomicU64>),
}
impl Clock {
    pub fn now_ns(&self) -> u64 {
        match self {
            Self::System => crate::usb_sync::now_ns(),
            #[cfg(test)]
            Self::Set(ns) => ns.load(Ordering::Relaxed),
        }
    }
}
impl SimHub {
    pub fn new(clock: Clock) -> Self {
        let hub = Hub { playing: Vec::new(), opened: 0, status: MonitorStatus::default(), probe_until: 0 };
        Self { hub: Arc::new(Mutex::new(hub)), rear: Arc::default(), clock }
    }
    pub fn clock_ns(&self) -> u64 {
        self.clock.now_ns()
    }
    /// What the front end would capture of the test tone, at its ADC's codes.
    pub fn record(&self, rate: u32, points: usize) -> Vec<u16> {
        let playing = self.hub.lock().is_ok_and(|hub| self.clock.now_ns() < hub.probe_until);
        let level = if playing { 9000. } else { 0. };
        (0..points).map(|i| (32768. + level * (std::f64::consts::TAU * 375. * i as f64 / f64::from(rate)).sin()) as u16).collect()
    }
}
impl Hub {
    fn open(&mut self, source: StreamSource, device_id: u32, (channels, bits): (u8, u8), rate: u32, tones: Tones, now_ns: u64) -> u32 {
        self.opened += 1;
        let endpoint = if source.dir() == StreamDir::In { 0x81 } else { 0x01 };
        let format = StreamFormat {
            uac: 2, endpoint, channels, bit_depth: bits, subslot: bits.div_ceil(8), sample_rate: rate, rate_known: true, ..Default::default()
        };
        if let Some(tap) = TapWriter::new(self.opened, device_id, source, &format, MS as u32) {
            self.playing.push(Playing { tap, tones, frames: 0, began_ns: now_ns, last_ns: now_ns, noise: self.opened });
        }
        self.opened
    }
    fn find(&self, source: StreamSource, device_id: u32) -> Option<&Playing> {
        self.playing.iter().find(|p| p.tap.stream().source == source && p.tap.stream().device_id == device_id)
    }
    fn end(&mut self, source: StreamSource, device_id: u32) {
        self.playing.retain(|p| p.tap.stream().source != source || p.tap.stream().device_id != device_id);
    }
    /// Open and end the streams of the rear port as its host does, and let each run until now.
    fn run(&mut self, rear: u32, now_ns: u64) {
        for (on, source, device, tones) in [
            (rear & 1 != 0, StreamSource::GadgetPlayback, 0, HOST),
            (rear & 2 != 0, StreamSource::PassthroughOut, HEADSET, HOST),
            (rear & 2 != 0, StreamSource::PassthroughIn, HEADSET, VOICE),
        ] {
            match (on, self.find(source, device).is_some()) {
                (true, false) => {
                    let shape = if source == StreamSource::GadgetPlayback { (2, 24) } else { (2, 16) };
                    self.open(source, device, shape, 48_000, tones, now_ns);
                }
                (false, true) => self.end(source, device),
                _ => {}
            }
        }
        for p in &mut self.playing {
            p.run(now_ns);
        }
        let s = &mut self.status;
        s.probing = now_ns < self.probe_until;
        let source = self.playing.iter().find(|p| p.tap.stream().id == s.request.stream).map(|p| p.tap.stream().sample_rate());
        for (output, on) in [(&mut s.generator, s.request.vpp_mv != 0), (&mut s.card, s.request.card != 0)] {
            output.playing = on && source.is_some() && output.error == 0;
            output.rate = if on { source.unwrap_or(0) } else { 0 };
            (output.backlog, output.ppm) = if output.playing { (1536 + (now_ns / MS % 48) as u32, 3) } else { (0, 0) };
        }
    }
    fn capture(&mut self, dev_id: u32, rate: u32, now_ns: u64) -> i64 {
        let Some(card) = CARDS.iter().find(|c| c.id == dev_id) else { return ENODEV };
        if card.capture.0 == 0 {
            return EINVAL;
        }
        let rate = if rate == 0 { 48_000 } else { rate };
        if !card.rates.contains(&rate) {
            return EINVAL;
        }
        self.end(StreamSource::FrontCapture, dev_id);
        self.open(StreamSource::FrontCapture, dev_id, card.capture, rate, if card.capture.0 == 1 { ROOM } else { VOICE }, now_ns).into()
    }
    fn stop_monitor(&mut self) {
        let card = self.status.request.card;
        self.end(StreamSource::FrontPlayback, card);
        self.status = MonitorStatus { probe: self.status.probe, ..Default::default() };
    }
    fn monitor(&mut self, request: MonitorRequest, now_ns: u64) -> i64 {
        let Some(source) = self.playing.iter().find(|p| p.tap.stream().id == request.stream) else { return ENOENT };
        let (tones, rate) = (source.tones, source.tap.stream().sample_rate());
        let card = CARDS.iter().find(|c| c.id == request.card);
        match card {
            None if request.card != 0 => return ENODEV,
            Some(card) if card.playback.0 == 0 => return EINVAL,
            None if request.vpp_mv == 0 => return EINVAL,
            _ if request.vpp_mv > MOST_MV => return EINVAL,
            _ if request.vpp_mv > CALIBRATED_MV => return ENODATA,
            _ => {}
        }
        self.stop_monitor();
        self.status.request = request;
        self.status.pinned = request.vpp_mv != 0 && !request.shared_core;
        if let Some(card) = card {
            if card.busy {
                self.status.card.error = EBUSY as i32;
            } else {
                self.open(StreamSource::FrontPlayback, card.id, card.playback, rate, tones, now_ns);
            }
        }
        0
    }
}
/// Write the records into `data`; answers their bytes.
fn put<const N: usize>(data: &mut [u8], records: impl Iterator<Item = [u8; N]>) -> i64 {
    let mut n = 0;
    for (out, record) in data.as_chunks_mut::<N>().0.iter_mut().zip(records) {
        *out = record;
        n += N;
    }
    n as i64
}
impl MonitorLink for SimHub {
    fn audio_call(&mut self, op: u32, arg: u32, data: &mut [u8]) -> i64 {
        let now = self.clock.now_ns();
        let mut hub = self.hub.lock().unwrap_or_else(|e| e.into_inner());
        hub.run(self.rear.0.load(Ordering::Relaxed), now);
        match op {
            HUB_VERSION => HUB_VERSION_1,
            HUB_STREAMS => put(data, hub.playing.iter().map(|p| p.tap.stream().info().bytes())),
            HUB_READ => {
                let Some(p) = hub.playing.iter().find(|p| p.tap.stream().id == arg) else { return ENODEV };
                let stream = p.tap.stream();
                let channels = usize::from(stream.channels);
                let Some(mut cursor) = data.first_chunk().map(|b| u64::from_le_bytes(*b)) else { return EINVAL };
                let Some((head, body)) = data.split_first_chunk_mut::<{ ReadHeader::BYTES }>() else { return EINVAL };
                let mut samples = [0; 1024];
                let room = (body.len() / 4).min(samples.len()) / channels * channels;
                let read = stream.read(&mut cursor, &mut samples[..room]);
                for (out, v) in body.as_chunks_mut().0.iter_mut().zip(&samples[..read.frames * channels]) {
                    *out = (*v as f32 / 2_147_483_648.).to_le_bytes();
                }
                *head = ReadHeader {
                    start: read.start, t_ns: stream.time_of(read.start), skipped: read.skipped, frames: read.frames as u32, channels: channels as u32,
                }.bytes();
                (ReadHeader::BYTES + read.frames * channels * 4) as i64
            }
            HUB_DEVICES => put(data, CARDS.iter().map(|c| c.device(hub.find(StreamSource::FrontCapture, c.id).is_some()).bytes())),
            HUB_CAPTURE => {
                let rate = data.first_chunk().map_or(0, |b| u32::from_le_bytes(*b));
                hub.capture(arg, rate, now)
            }
            HUB_CAPTURE_STOP => {
                hub.end(StreamSource::FrontCapture, arg);
                0
            }
            HUB_MONITOR => match data.first_chunk().and_then(MonitorRequest::parse) {
                Some(request) => hub.monitor(request, now),
                None => EINVAL,
            },
            HUB_MONITOR_STOP => {
                hub.stop_monitor();
                0
            }
            HUB_STATUS => put(data, std::iter::once(hub.status.bytes())),
            HUB_PROBE if arg > MOST_MV || arg == 0 => EINVAL,
            HUB_PROBE if arg > CALIBRATED_MV => ENODATA,
            HUB_PROBE => {
                hub.stop_monitor();
                hub.probe_until = now + 3000 * MS;
                0
            }
            HUB_PROBE_JUDGE => {
                let codes = data.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b));
                let (low, high) = codes.fold((u16::MAX, 0), |(low, high), v| (low.min(v), high.max(v)));
                hub.status.probe = if high > low.saturating_add(1000) { 1 } else { 4 };
                hub.probe_until = 0;
                hub.status.probe.into()
            }
            _ => EINVAL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    fn hub() -> (SimHub, Arc<AtomicU64>) {
        let time = Arc::new(AtomicU64::new(1000 * MS));
        (SimHub::new(Clock::Set(time.clone())), time)
    }
    #[test]
    fn every_kind_of_stream_reads_back_through_the_records() {
        let (mut hub, time) = hub();
        hub.rear.set(true, true);
        assert!(hub.capture(MIC, 96_000) > 0);
        let mut streams = [StreamInfo::default(); STREAMS];
        assert_eq!(hub.streams(&mut streams), 4);
        let rear = streams.iter().find(|s| s.source == StreamSource::GadgetPlayback).unwrap().id;
        assert_eq!(hub.monitor(MonitorRequest { stream: rear, card: HEADSET, ..Default::default() }), 0);
        time.fetch_add(50 * MS, Ordering::Relaxed);
        let n = hub.streams(&mut streams);
        let mut sources: Vec<_> = streams[..n].iter().map(|s| s.source as u8).collect();
        sources.sort_unstable();
        assert_eq!(sources, [0, 1, 2, 3, 4]);
        for s in &streams[..n] {
            assert_eq!(s.tail, 50 * u64::from(s.format.sample_rate) / 1000, "{s:?}");
            let (mut cursor, mut samples) = (0, [0.; 512]);
            let head = hub.read(s.id, &mut cursor, &mut samples).unwrap();
            assert_eq!((head.start, head.skipped, head.channels), (0, 0, s.format.channels.into()));
            assert_eq!(cursor, u64::from(head.frames));
            assert!(samples.iter().any(|v| v.abs() > 0.03) && samples.iter().all(|v| v.abs() < 1.));
        }
        // A reader that comes late is told what it missed.
        time.fetch_add(165 * MS, Ordering::Relaxed);
        let mut cursor = 0;
        assert!(hub.read(rear, &mut cursor, &mut [0.; 64]).unwrap().skipped > 0);
        hub.rear.set(false, false);
        assert!(hub.read(rear, &mut cursor, &mut [0.; 64]).is_none());
    }
    #[test]
    fn the_monitor_says_why_it_does_not_play() {
        let (mut hub, _time) = hub();
        let stream = hub.capture(HEADSET, 0) as u32;
        let ask = |hub: &mut SimHub, vpp_mv, card| hub.monitor(MonitorRequest { stream, vpp_mv, card, ..Default::default() });
        assert_eq!(ask(&mut hub, 20_000, 0), EINVAL);
        assert_eq!(ask(&mut hub, 8000, 0), ENODATA);
        assert_eq!(ask(&mut hub, 1000, MIC), EINVAL);
        assert_eq!(ask(&mut hub, 1000, 99), ENODEV);
        assert_eq!(ask(&mut hub, 1000, SPEAKERS), 0);
        let status = hub.monitor_status().unwrap();
        assert!(status.generator.playing && !status.card.playing && status.card.error == EBUSY as i32);
        assert_eq!(hub.stop_monitor(), 0);
        assert_eq!(hub.monitor_status().unwrap().request, MonitorRequest::default());
        assert_eq!(hub.capture(SPEAKERS, 0), EINVAL);
        assert_eq!(hub.capture(MIC, 44_000), EINVAL);
    }
}
