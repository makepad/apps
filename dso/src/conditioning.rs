//! What this screen makes of the inputs after they were acquired: each channel's digital
//! prefilter and the unit of its probe. The snapshot as acquired stays at hand for the decoder,
//! the RAW inspector and the bench instruments.
use super::*;
use crate::{input_options::{ProbeKind, ProbeType}, math_channel::MathUnit,
    prefilter::{PrefilterConfig, PrefilterKind, PrefilterScratch}, record_history::Frames};
use std::cell::RefCell;

/// Frames in turn hold a channel's filtered samples: the one shown, those the histories and a
/// draw still read, and a free one.
const SPARE_FRAMES: usize = 4;

/// The keys of the prefilter card, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Filter { Off, Notch50, Notch60, LowPass, HighPass, BandPass, Boxcar, Median }

impl Filter {
    pub const ALL: [Self; 8] = [Self::Off, Self::Notch50, Self::Notch60, Self::LowPass, Self::HighPass, Self::BandPass, Self::Boxcar, Self::Median];

    pub fn of(kind: PrefilterKind) -> Self {
        match kind {
            PrefilterKind::Off => Self::Off,
            PrefilterKind::Notch60Hz => Self::Notch60,
            PrefilterKind::Notch { center_hz, .. } if center_hz == 60. => Self::Notch60,
            PrefilterKind::Notch50Hz | PrefilterKind::Notch { .. } => Self::Notch50,
            PrefilterKind::LowPass { .. } => Self::LowPass,
            PrefilterKind::HighPass { .. } => Self::HighPass,
            PrefilterKind::BandPass { .. } => Self::BandPass,
            PrefilterKind::Boxcar { .. } => Self::Boxcar,
            PrefilterKind::Median { .. } => Self::Median,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off", Self::Notch50 => "notch50", Self::Notch60 => "notch60", Self::LowPass => "lowpass",
            Self::HighPass => "highpass", Self::BandPass => "bandpass", Self::Boxcar => "boxcar", Self::Median => "median",
        }
    }

    pub fn parse(name: &str) -> Option<Self> { Self::ALL.into_iter().find(|f| f.name() == name) }

    /// The filter with corners that suit samples at `rate`.
    pub fn config(self, rate: f64) -> PrefilterConfig {
        let corner = |part: f64| if rate.is_finite() && rate > 0. { step_125(rate / part, false) } else { 1e6 / part };
        PrefilterConfig::new(match self {
            Self::Off => PrefilterKind::Off,
            Self::Notch50 => PrefilterKind::Notch50Hz,
            Self::Notch60 => PrefilterKind::Notch60Hz,
            Self::LowPass => PrefilterKind::LowPass { cutoff_hz: corner(20.), order: 2, zero_phase: true },
            Self::HighPass => PrefilterKind::HighPass { cutoff_hz: corner(400.), order: 2, zero_phase: true },
            Self::BandPass => PrefilterKind::BandPass { low_hz: corner(400.), high_hz: corner(20.), zero_phase: true },
            Self::Boxcar => PrefilterKind::Boxcar { taps: 5 },
            Self::Median => PrefilterKind::Median { taps: 3 },
        })
    }

    /// The filter with the numbers a script gives: corners in hertz, a notch's Q or a window's samples.
    pub fn with(self, first: Option<f64>, second: Option<f64>, rate: f64) -> Option<PrefilterConfig> {
        let positive = |v: f64| v.is_finite() && v > 0.;
        if !first.is_none_or(positive) || !second.is_none_or(positive) { return None; }
        let mut config = self.config(rate);
        match &mut config.kind {
            PrefilterKind::Off => {}
            PrefilterKind::LowPass { cutoff_hz, .. } | PrefilterKind::HighPass { cutoff_hz, .. } => *cutoff_hz = first.unwrap_or(*cutoff_hz),
            PrefilterKind::BandPass { low_hz, high_hz, .. } => {
                (*low_hz, *high_hz) = (first.unwrap_or(*low_hz), second.unwrap_or(*high_hz));
                if low_hz >= high_hz { return None; }
            }
            PrefilterKind::Boxcar { taps } => *taps = first.map_or(*taps, |v| odd(v as usize)),
            PrefilterKind::Median { taps } => *taps = first.map_or(*taps, |v| odd(v as usize).min(7)),
            kind => if let Some(q) = first { *kind = notch(mains(self), q); }
        }
        Some(config)
    }
}

fn odd(taps: usize) -> usize { taps.clamp(3, 1025) | 1 }

fn mains(filter: Filter) -> f64 { if filter == Filter::Notch60 { 60. } else { 50. } }

const PLAIN_Q: f64 = 5.;

fn notch(center_hz: f64, q: f64) -> PrefilterKind {
    let q = q.clamp(1., 100.);
    match center_hz as u32 {
        50 if q == PLAIN_Q => PrefilterKind::Notch50Hz,
        60 if q == PLAIN_Q => PrefilterKind::Notch60Hz,
        _ => PrefilterKind::Notch { center_hz, q },
    }
}

fn frequency(hz: f64) -> Quantity<'static> { Quantity::new(hz, 3, "Hz", &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m")]) }
pub(super) fn hertz(hz: f64) -> String { frequency(hz).to_string() }

/// A step of the numbers beside the keys. `second` is the band's upper corner.
pub(super) fn stepped(config: PrefilterConfig, second: bool, up: bool) -> PrefilterConfig {
    let corner = |hz: f64| step_125(hz, up).clamp(0.001, 1e10);
    let window = |taps: usize, most: usize| if up { (2 * taps - 1).min(most) } else { (taps / 2 + 1).max(3) };
    let kind = match config.kind {
        PrefilterKind::Off => PrefilterKind::Off,
        PrefilterKind::LowPass { cutoff_hz, order, zero_phase } => PrefilterKind::LowPass { cutoff_hz: corner(cutoff_hz), order, zero_phase },
        PrefilterKind::HighPass { cutoff_hz, order, zero_phase } => PrefilterKind::HighPass { cutoff_hz: corner(cutoff_hz), order, zero_phase },
        PrefilterKind::BandPass { low_hz, high_hz, zero_phase } => {
            let (low, high) = if second { (low_hz, corner(high_hz)) } else { (corner(low_hz), high_hz) };
            if low >= high { config.kind } else { PrefilterKind::BandPass { low_hz: low, high_hz: high, zero_phase } }
        }
        PrefilterKind::Boxcar { taps } => PrefilterKind::Boxcar { taps: window(taps, 1025) },
        PrefilterKind::Median { taps } => PrefilterKind::Median { taps: if up { (taps + 2).min(7) } else { taps.saturating_sub(2).max(3) } },
        PrefilterKind::Notch50Hz => notch(50., step_125(PLAIN_Q, up)),
        PrefilterKind::Notch60Hz => notch(60., step_125(PLAIN_Q, up)),
        PrefilterKind::Notch { center_hz, q } => notch(center_hz, step_125(q, up)),
    };
    PrefilterConfig { kind, ..config }
}

/// The names and values of the numbers a filter has.
pub(super) fn numbers(config: PrefilterConfig) -> [Option<(&'static str, String)>; 2] {
    match config.kind {
        PrefilterKind::Off => [None, None],
        PrefilterKind::LowPass { cutoff_hz, .. } | PrefilterKind::HighPass { cutoff_hz, .. } => [Some(("Cutoff", hertz(cutoff_hz))), None],
        PrefilterKind::BandPass { low_hz, high_hz, .. } => [Some(("From", hertz(low_hz))), Some(("To", hertz(high_hz)))],
        PrefilterKind::Boxcar { taps } | PrefilterKind::Median { taps } => [Some(("Window", format!("{taps} pts"))), None],
        PrefilterKind::Notch50Hz | PrefilterKind::Notch60Hz => [Some(("Q", format!("{PLAIN_Q:.0}"))), None],
        PrefilterKind::Notch { q, .. } => [Some(("Q", format!("{q:.0}"))), None],
    }
}

/// The filter in the few words a trace label has room for. None while it is off.
/// The filter of a channel as its trace is labelled.
#[derive(Clone, Copy)]
pub(super) struct Badge { config: PrefilterConfig, idle: bool }

pub(super) fn badge(config: PrefilterConfig) -> Option<Badge> {
    (config.kind != PrefilterKind::Off).then_some(Badge { config, idle: false })
}

impl Display for Badge {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.config.kind {
            PrefilterKind::LowPass { cutoff_hz, .. } => write!(f, "LP {}", frequency(cutoff_hz)),
            PrefilterKind::HighPass { cutoff_hz, .. } => write!(f, "HP {}", frequency(cutoff_hz)),
            PrefilterKind::BandPass { low_hz, high_hz, .. } => write!(f, "BP {}–{}", frequency(low_hz), frequency(high_hz)),
            PrefilterKind::Boxcar { taps } => write!(f, "Boxcar {taps}"),
            PrefilterKind::Median { taps } => write!(f, "Median {taps}"),
            kind => write!(f, "{:.0} Hz notch{}", mains(Filter::of(kind)), if self.config.harmonics { " ×3" } else { "" }),
        }?;
        if self.idle { f.write_str(" off") } else { Ok(()) }
    }
}

impl Frame {
    /// The samples with a time of their own: the screen's when it shows each one, else the RAW page.
    pub fn timed_record(&self) -> Option<(&[f32], f64, f64)> {
        if self.timed_samples == Some(true) { return Some((&self.samples, self.x_increment, self.x_origin)); }
        self.phase_raw.as_ref().map(|raw| (raw.samples.as_slice(), raw.x_increment, raw.x_origin))
    }

    /// The samples a filter can run over. Minima and maxima of a dense record are no signal.
    fn filter_source(&self) -> Option<(&[f32], f64, f64)> {
        self.timed_record().or_else(|| self.timed_samples.is_none().then_some((&self.samples[..], self.x_increment, self.x_origin)))
            .filter(|(samples, dt, _)| !self.synthetic_warmup && !samples.is_empty() && dt.is_finite() && *dt > 0.)
    }

    /// This frame through `config` and in `unit`, with `buffer` for its samples.
    fn conditioned(&self, config: PrefilterConfig, unit: MathUnit, mut buffer: Vec<f32>, scratch: &mut PrefilterScratch) -> Frame {
        buffer.clear();
        let source = self.filter_source().filter(|_| config.kind != PrefilterKind::Off);
        let mut frame = Frame {
            timing_cache: Default::default(), phase_raw: self.phase_raw.clone(), timed_samples: self.timed_samples, unit,
            synthetic_warmup: self.synthetic_warmup, sequence: self.sequence, channel: self.channel, channel_enabled: self.channel_enabled,
            samples: buffer, dc_volts: self.dc_volts, mean_volts: self.mean_volts, rms_volts: self.rms_volts,
            min_volts: self.min_volts, max_volts: self.max_volts, clipped: self.clipped, x_increment: self.x_increment,
            adc_sample_rate_hz: self.adc_sample_rate_hz, x_origin: self.x_origin, volts_per_div: self.volts_per_div,
            offset_volts: self.offset_volts, seconds_per_div: self.seconds_per_div, delay_seconds: self.delay_seconds,
            coupling: self.coupling, trigger_status: self.trigger_status, trigger: self.trigger, running: self.running,
            trigger_level: self.trigger_level, source_elapsed_ns: self.source_elapsed_ns, trigger_clock: self.trigger_clock, received_at: self.received_at,
            transfer_fps: self.transfer_fps, hardware_frames: self.hardware_frames, hardware_fps: self.hardware_fps,
        };
        let Some((samples, dt, origin)) = source else {
            frame.samples.extend_from_slice(&self.samples);
            return frame;
        };
        config.apply(samples, 1. / dt, &mut frame.samples, scratch);
        let n = samples.len() as f64;
        let before = samples.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
        let (mut sum, mut squares, mut low, mut high) = (0., 0., f64::INFINITY, f64::NEG_INFINITY);
        for v in frame.samples.iter().map(|&v| f64::from(v)) {
            sum += v;
            squares += v * v;
            low = low.min(v);
            high = high.max(v);
        }
        // The instrument's own average covers more than this window: it moves as the window's does.
        frame.dc_volts += sum / n - before;
        (frame.mean_volts, frame.rms_volts, frame.min_volts, frame.max_volts) = (sum / n, (squares / n).sqrt(), low, high);
        if self.phase_raw.is_some() && self.timed_samples != Some(true) { frame.timed_samples = Some(true); }
        (frame.x_increment, frame.x_origin, frame.phase_raw) = (dt, origin, None);
        frame
    }
}

/// A record of the history as it is shown, for the frames and settings it was made from.
struct ShownRecord { source: Frames, stamp: [(PrefilterConfig, MathUnit); 4], frames: Frames }

#[derive(Default)]
struct Workspace {
    spare: [Vec<Arc<Frame>>; 4],
    scratch: PrefilterScratch,
    record: Option<ShownRecord>,
}

impl Workspace {
    fn frame(&mut self, frame: &Arc<Frame>, config: PrefilterConfig, unit: MathUnit) -> Arc<Frame> {
        if config.kind == PrefilterKind::Off && unit == frame.unit { return frame.clone(); }
        let spare = &mut self.spare[frame.channel.index()];
        let free = spare.iter_mut().position(|f| Arc::get_mut(f).is_some());
        let mut slot = free.map(|i| spare.swap_remove(i));
        let buffer = slot.as_mut().and_then(Arc::get_mut).map_or_else(Vec::new, |f| std::mem::take(&mut f.samples));
        let made = frame.conditioned(config, unit, buffer, &mut self.scratch);
        let made = match slot {
            Some(mut slot) => { *Arc::get_mut(&mut slot).expect("a free frame") = made; slot }
            None => Arc::new(made),
        };
        if spare.len() == SPARE_FRAMES { spare.remove(0); }
        spare.push(made.clone());
        made
    }
}

#[derive(Default)]
pub(super) struct Conditioning {
    filters: [PrefilterConfig; 4],
    /// The probes' kinds, which the instrument does not know.
    probes: [Option<ProbeType>; 4],
    /// The snapshot as acquired, while the one shown differs from it.
    acquired: Option<Arc<Snapshot>>,
    workspace: RefCell<Workspace>,
}

impl Conditioning {
    /// The kind set here counts as long as the instrument confirms its ratio.
    fn probe(&self, options: &input_options::All, ch: Channel) -> Option<ProbeType> {
        let ratio = options[ch.index()].probe_ratio?;
        self.probes[ch.index()].filter(|p| (p.ratio() - ratio).abs() <= ratio * 1e-6)
            .or_else(|| ProbeType::new(ProbeKind::Voltage, ratio))
    }

    fn unit(&self, options: &input_options::All, ch: Channel) -> MathUnit {
        match self.probe(options, ch).map(ProbeType::kind) { Some(ProbeKind::Current) => MathUnit::Amps, _ => MathUnit::Volts }
    }

    fn apply(&mut self, next: Arc<Snapshot>) -> Arc<Snapshot> {
        let units = CHANNELS.map(|ch| self.unit(&next.setup.options, ch));
        if self.filters.iter().zip(units).all(|(f, unit)| f.kind == PrefilterKind::Off && unit == MathUnit::Volts) {
            self.acquired = None;
            return next;
        }
        let workspace = self.workspace.get_mut();
        let frames: Frames = std::array::from_fn(|i| next.frames[i].as_ref().map(|f| workspace.frame(f, self.filters[i], units[i])));
        let frame = next.frame.as_ref().and_then(|f| frames[f.channel.index()].clone());
        let shown = Arc::new(Snapshot { setup: next.setup, ethernet_ip: next.ethernet_ip, trigger: next.trigger, status: next.status.clone(),
            frame, frames, active_channel: next.active_channel, channel_enabled: next.channel_enabled });
        self.acquired = Some(next);
        shown
    }
}

impl Instrument {
    /// The newest snapshot as it came from the instrument.
    pub(super) fn acquired(&self) -> Option<&Arc<Snapshot>> { self.conditioning.acquired.as_ref().or(self.snapshot.as_ref()) }

    /// `next` as the panes show it.
    pub(super) fn condition(&mut self, next: Arc<Snapshot>) -> Arc<Snapshot> { self.conditioning.apply(next) }

    fn options(&self) -> input_options::All { self.snapshot.as_ref().map_or_else(Default::default, |s| s.setup.options) }

    /// The selected record of the history through the present filters.
    pub(super) fn shown_record(&self, source: &Frames) -> Frames {
        let options = self.options();
        let c = &self.conditioning;
        let stamp = CHANNELS.map(|ch| (c.filters[ch.index()], c.unit(&options, ch)));
        let workspace = &mut *c.workspace.borrow_mut();
        let same = |a: &Option<Arc<Frame>>, b: &Option<Arc<Frame>>| match (a, b) { (Some(a), Some(b)) => Arc::ptr_eq(a, b), (None, None) => true, _ => false };
        if let Some(shown) = workspace.record.as_ref().filter(|r| r.stamp == stamp && r.source.iter().zip(source).all(|(a, b)| same(a, b))) {
            return shown.frames.clone();
        }
        let frames: Frames = std::array::from_fn(|i| source[i].as_ref().map(|f| workspace.frame(f, stamp[i].0, stamp[i].1)));
        workspace.record = Some(ShownRecord { source: source.clone(), stamp, frames: frames.clone() });
        frames
    }

    pub(super) fn prefilter(&self, ch: Channel) -> PrefilterConfig { self.conditioning.filters[ch.index()] }

    pub(super) fn set_prefilter(&mut self, ch: Channel, config: PrefilterConfig) {
        if self.prefilter(ch) == config { return; }
        self.conditioning.filters[ch.index()] = config;
        if let Some(capture) = &self.capture {
            let worker = capture.spectrum_for(ch);
            worker.set_prefilter(config);
            // A stopped instrument sends its last sweep only once.
            if let Some(f) = self.acquired().and_then(|s| s.acquired_frames()[ch.index()].clone()) { worker.offer(f); }
        }
        self.recondition(ch);
    }

    pub(super) fn prefilter_badge(&self, ch: Channel) -> Option<Badge> {
        let badge = badge(self.prefilter(ch))?;
        let idle = self.acquired().and_then(|s| s.frames[ch.index()].as_ref()).is_some_and(|f| f.filter_source().is_none());
        Some(Badge { idle, ..badge })
    }

    /// Samples per second of what the filter of `ch` runs over.
    pub(super) fn filter_rate(&self, ch: Channel) -> f64 {
        self.acquired().and_then(|s| s.frames[ch.index()].as_ref()?.filter_source().map(|(_, dt, _)| 1. / dt)).unwrap_or(f64::NAN)
    }

    /// Why the filter of `ch` cannot do its work on the present record.
    pub(super) fn prefilter_problem(&self, ch: Channel) -> Option<String> {
        let config = self.prefilter(ch);
        let frame = self.acquired()?.frames[ch.index()].as_ref().filter(|f| config.kind != PrefilterKind::Off && !f.synthetic_warmup)?;
        let Some((samples, dt, _)) = frame.filter_source() else { return Some("No timed samples: the trace is unfiltered".into()); };
        let cycle = config.min_window_s().filter(|cycle| samples.len() as f64 * dt < 0.99 * cycle)?;
        Some(format!("Needs one mains cycle: {}/div or slower", seconds(step_125(cycle / 10., false).max(cycle / 10.), 2)))
    }

    pub(super) fn probe(&self, ch: Channel) -> Option<ProbeType> { self.conditioning.probe(&self.options(), ch) }

    pub(super) fn unit(&self, ch: Channel) -> MathUnit { self.conditioning.unit(&self.options(), ch) }

    pub(super) fn load_probes(&mut self, saved: &str) {
        for (slot, word) in self.conditioning.probes.iter_mut().zip(saved.split_whitespace()) {
            *slot = word.split_once(':').and_then(|(kind, value)| ProbeType::new(ProbeKind::parse(kind)?, value.parse().ok()?));
        }
    }

    pub(super) fn set_probe(&mut self, ch: Channel, probe: ProbeType) -> Result<(), String> {
        self.set(Control::ProbeRatio(ch, probe.ratio()))?;
        self.conditioning.probes[ch.index()] = Some(probe);
        self.recondition(ch);
        let words = self.conditioning.probes.map(|p| p.map_or_else(|| "-".to_owned(), |p| format!("{}:{}", p.kind().name(), p.value())));
        display_appearance::save_probes(&words.join(" ")).map_err(|e| format!("Probe was not saved: {e}"))
    }

    /// Shows the present record under new settings. What was measured under the old ones goes.
    fn recondition(&mut self, ch: Channel) {
        if let Some(acquired) = self.acquired().cloned() { self.snapshot = Some(self.conditioning.apply(acquired)); }
        self.meter_history[ch.index()] = Default::default();
        self.statistics[ch.index()].invalidate();
        self.gizmos.invalidate_peer();
        if self.statistics[ch.index()].watching { self.refresh_statistics(ch); }
        self.needs_display_clear = true;
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(id: u64, hum: f32) -> Arc<Snapshot> {
        let frames = std::array::from_fn(|i| (i < 2).then(|| {
            let mut f = plot::test_waveform(id);
            f.channel = CHANNELS[i];
            f.timed_samples = Some(true);
            f.samples = (0..4000).map(|n| 1. + hum * (std::f32::consts::TAU * 50. * n as f32 * 1e-4).sin()).collect();
            (f.x_increment, f.mean_volts, f.dc_volts) = (1e-4, 1., 1.);
            Arc::new(f)
        }));
        let mut setup = capture::InputSetup::default();
        for option in &mut setup.options { option.probe_ratio = Some(10.); }
        Arc::new(Snapshot { setup, ethernet_ip: None, trigger: None, status: String::new(), frame: None, frames,
            active_channel: Some(Channel::Ch1), channel_enabled: Some([true, true, false, false]) })
    }

    #[test]
    fn a_filter_changes_its_own_channel_once_per_record_and_keeps_the_acquired_samples() {
        let mut s = Instrument::default();
        let first = snapshot(1, 0.5);
        s.accept_snapshot(first.clone());
        assert!(Arc::ptr_eq(s.snapshot.as_ref().unwrap(), &first), "without a filter nothing is copied");
        s.start_statistics(Channel::Ch1);
        assert!(s.statistics[0].anchors.unwrap().max_pt.unwrap().1 > 1.49);
        s.set_prefilter(Channel::Ch1, Filter::Notch50.config(1e4));
        let shown = s.channel_frames();
        assert_eq!(s.statistics[0].anchors.unwrap().max_pt.unwrap().1, shown[0].as_ref().unwrap().max_volts);
        let ripple = |f: &Frame| f.max_volts - f.min_volts;
        assert!(ripple(shown[0].as_ref().unwrap()) < 0.02, "{}", ripple(shown[0].as_ref().unwrap()));
        assert!((shown[0].as_ref().unwrap().dc_volts - 1.).abs() < 1e-3);
        assert!(Arc::ptr_eq(shown[1].as_ref().unwrap(), first.frames[1].as_ref().unwrap()));
        assert!(Arc::ptr_eq(s.acquired_frames()[0].as_ref().unwrap(), first.frames[0].as_ref().unwrap()));
        s.accept_snapshot(first);
        assert!(Arc::ptr_eq(s.channel_frames()[0].as_ref().unwrap(), shown[0].as_ref().unwrap()), "one record is filtered once");
        // Records in a row share a few buffers.
        drop(shown);
        let mut buffers = std::collections::HashSet::new();
        for id in 2..40 {
            s.accept_snapshot(snapshot(id, 0.5));
            buffers.insert(s.channel_frames()[0].as_ref().unwrap().samples.as_ptr());
        }
        assert!(buffers.len() <= SPARE_FRAMES, "{}", buffers.len());
        s.set_prefilter(Channel::Ch1, Default::default());
        assert!(s.conditioning.acquired.is_none());
        assert_eq!(s.channel_frames()[0].as_ref().unwrap().samples.len(), 4000);
    }

    #[test]
    fn a_dense_record_filters_its_raw_page_and_never_its_envelope() {
        let mut f = plot::test_waveform(3);
        f.timed_samples = Some(false);
        let filter = Filter::Boxcar.config(1e4);
        let plain = f.conditioned(filter, MathUnit::Volts, Vec::new(), &mut Default::default());
        assert_eq!((plain.samples.as_slice(), plain.timed_samples), (f.samples.as_slice(), Some(false)));
        let raw = capture::PhaseSamples { samples: vec![0., 0., 5., 0., 0.], x_increment: 1e-9, x_origin: -2e-9 };
        f.phase_raw = Some(Arc::new(raw));
        let filtered = f.conditioned(filter, MathUnit::Volts, Vec::new(), &mut Default::default());
        assert_eq!((filtered.samples.len(), filtered.x_increment, filtered.x_origin, filtered.timed_samples), (5, 1e-9, -2e-9, Some(true)));
        assert!((filtered.samples[2] - 1.).abs() < 1e-6, "{:?}", filtered.samples);
    }

    #[test]
    fn filter_keys_step_their_own_numbers_and_name_themselves() {
        for filter in Filter::ALL {
            let config = filter.config(1e6);
            assert_eq!((Filter::of(config.kind), Filter::parse(filter.name())), (filter, Some(filter)));
            assert_eq!(badge(config).is_none(), filter == Filter::Off);
            assert_eq!(numbers(config)[0].is_none(), filter == Filter::Off);
            if filter == Filter::Off { continue; }
            let up = stepped(config, false, true);
            assert_ne!(up, config);
            assert_eq!(stepped(up, false, false), config, "{filter:?}");
        }
        assert_eq!(badge(Filter::LowPass.config(1e6)).unwrap().to_string(), "LP 20.0 kHz");
        assert_eq!(badge(Filter::BandPass.with(Some(1e3), Some(2e4), 1e6).unwrap()).unwrap().to_string(), "BP 1.00 kHz–20.0 kHz");
        assert!(Filter::BandPass.with(Some(2e4), Some(1e3), 1e6).is_none());
    }

    #[test]
    fn a_current_probe_reads_in_amperes_while_its_ratio_is_confirmed() {
        let mut s = Instrument::default();
        s.accept_snapshot(snapshot(1, 0.));
        assert_eq!((s.unit(Channel::Ch1), s.probe(Channel::Ch1).unwrap().kind()), (MathUnit::Volts, ProbeKind::Voltage));
        s.conditioning.probes[0] = ProbeType::new(ProbeKind::Current, 0.1);
        s.recondition(Channel::Ch1);
        let frame = s.channel_frames()[0].clone();
        assert_eq!(dc_readout(frame.as_deref()).0.unwrap().to_string(), "1.000 A");
        assert_eq!(dc_readout(s.channel_frames()[1].as_deref()).0.unwrap().to_string(), "1.000 V");
        let mut other = Arc::try_unwrap(snapshot(2, 0.)).unwrap();
        other.setup.options[0].probe_ratio = Some(1.);
        s.accept_snapshot(Arc::new(other));
        assert_eq!(dc_readout(s.channel_frames()[0].as_deref()).0.unwrap().to_string(), "1.000 V", "the ratio was changed at the instrument");
    }
}
