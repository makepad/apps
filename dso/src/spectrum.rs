//! Frequency analysis of the calibrated, uniformly spaced transferred samples.
//! Every distinct sweep is transformed, in order, at the rate it is captured. The work
//! runs on a thread of its own on the efficiency cores. A bounded history of completed
//! FFTs lets the display catch up while preserving each sweep and its receipt time.
use crate::capture::{Channel, Coupling, Frame};
use crate::host::Instant;
use crate::prefilter::{PrefilterConfig, PrefilterKind, PrefilterScratch};
use makepad_widgets::{log, Cx, CxThreadPriority};
#[cfg(target_arch = "wasm32")]
use makepad_widgets::makepad_platform::thread::{ThreadOptions, ThreadSpawner};
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

#[path = "spectrum_fft.rs"]
mod spectrum_fft;
pub(crate) use spectrum_fft::{RealFft, SHORTEST};
#[path = "spectrum_peaks.rs"]
mod spectrum_peaks;
#[path = "spectrum_compare.rs"]
mod spectrum_compare;
pub use spectrum_compare::{CompareMode, Comparison};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleSource { Raw, TimedDisplay, UnverifiedDisplay, Envelope }

impl SampleSource {
    pub fn timed(self) -> bool { matches!(self, Self::Raw | Self::TimedDisplay) }
    pub fn label(self) -> &'static str {
        match self { Self::Raw => "Timed RAW", Self::TimedDisplay => "Timed display",
            Self::UnverifiedDisplay => "Display · timing unverified", Self::Envelope => "Display envelope" }
    }
    pub fn token(self) -> &'static str {
        match self { Self::Raw => "raw", Self::TimedDisplay => "timed_display",
            Self::UnverifiedDisplay => "unverified_display", Self::Envelope => "display_envelope" }
    }
}

pub(super) fn source(frame: &Frame) -> (SampleSource, &[f32], f64, f64) {
    source_for(frame, true)
}

fn source_for(frame: &Frame, use_raw: bool) -> (SampleSource, &[f32], f64, f64) {
    if let Some(raw) = frame.phase_raw.as_ref().filter(|_| use_raw) {
        return (SampleSource::Raw, &raw.samples, raw.x_increment, raw.x_origin);
    }
    let kind = match frame.timed_samples { Some(true) => SampleSource::TimedDisplay,
        Some(false) => SampleSource::Envelope, None => SampleSource::UnverifiedDisplay };
    (kind, &frame.samples, frame.x_increment, frame.x_origin)
}

#[derive(Debug, Copy, Clone)]
pub struct SpectralPeak { pub hz: f64, pub dbv: f64 }

const MAX_POINTS: usize = crate::capture::ANALYSIS_POINTS;
const COMPLETED_HISTORY: usize = 64;
const MIN_FFT_POINTS: usize = 16_384;

#[derive(Debug)]
#[allow(dead_code)] // Public acquisition metadata is also available to display and script clients.
pub struct Spectrum {
    pub source: SampleSource,
    pub peaks: Vec<SpectralPeak>,
    pub generation: u64,
    pub result_id: u64,
    pub received_at: Instant,
    pub sequence: u64,
    pub hardware_frames: u64,
    pub channel: Channel,
    pub x_origin: f64,
    pub x_increment: f64,
    /// Number of real samples in the analyzed suffix, before zero padding.
    pub input_points: usize,
    pub fft_points: usize,
    /// The DFT record length, N * dt. Sample timestamps span (N - 1) * dt.
    pub record_duration_s: f64,
    /// Unpadded Fourier bin width. A Hann window's equivalent noise bandwidth is 1.5 bins.
    pub resolution_hz: f64,
    pub bin_hz: f64,
    pub nyquist_hz: f64,
    /// DC through Nyquist, inclusive. Values are RMS dB relative to one volt.
    /// An exactly zero amplitude is negative infinity.
    pub bins_dbv: Vec<f32>,
    pub peak_hz: Option<f64>,
    pub peak_dbv: Option<f64>,
    pub dc_volts: f64,
}

#[derive(Clone, Copy, PartialEq)]
struct Calibration {
    source: SampleSource,
    channel: Channel,
    coupling: Coupling,
    points: usize,
    increment: u64,
    origin: u64,
    scale: u64,
    offset: u64,
    timebase: u64,
    delay: u64,
}

impl Calibration {
    fn for_frame(f: &Frame, raw: bool) -> Self {
        let (source, samples, step, start) = source_for(f, raw);
        Self {
            source,
            channel: f.channel,
            coupling: f.coupling,
            points: samples.len(),
            increment: step.to_bits(),
            origin: start.to_bits(),
            scale: f.volts_per_div.to_bits(),
            offset: f.offset_volts.to_bits(),
            timebase: f.seconds_per_div.to_bits(),
            delay: f.delay_seconds.to_bits(),
        }
    }
}

// OOS can attach RAW to just one or two hardware sweeps at a time. Switching
// to its ADC frequency axis for that burst destroys a long display history.
// Count distinct sweeps, since a held acquisition may be transferred many times.
#[derive(Default)]
struct FftSourceSelection {
    raw: Option<bool>,
    last_candidate: Option<u64>,
    candidate_sweeps: u8,
}

impl FftSourceSelection {
    fn observe(&mut self, has_raw: bool, sweep: u64) -> bool {
        let raw = self.raw.get_or_insert(has_raw);
        if *raw == has_raw {
            self.candidate_sweeps = 0;
            self.last_candidate = None;
        } else if self.last_candidate != Some(sweep) {
            self.last_candidate = Some(sweep);
            self.candidate_sweeps += 1;
            if self.candidate_sweeps == 3 {
                *raw = has_raw;
                self.candidate_sweeps = 0;
                self.last_candidate = None;
            }
        }
        *raw
    }
}

/// A frame to analyze: its mailbox generation, and whether to read its RAW page.
type Pending = (u64, Arc<Frame>, bool);

#[derive(Default)]
struct Mailbox {
    generation: u64,
    next_id: u64,
    last: Option<(Calibration, u64, u64)>,
    display_calibration: Option<Calibration>,
    selection: FftSourceSelection,
    /// Sweeps to analyze, oldest first.
    pending: VecDeque<Pending>,
    completed: VecDeque<Arc<Spectrum>>,
    /// Runs over each sweep before its transform.
    prefilter: PrefilterConfig,
    compare_mode: CompareMode,
    compare_epoch: u64,
    compare_cleared: Option<(u64,u64)>,
    compare_refresh: bool,
    comparison: Option<Arc<Comparison>>,
    stopping: bool,
}

impl Mailbox {
    fn compatible(&self, frame: &Frame) -> bool {
        let Some((calibration, _, _)) = self.last else { return false; };
        if self.display_calibration != Some(Calibration::for_frame(frame, false)) { return false; }
        let raw = calibration.source == SampleSource::Raw;
        // During a brief RAW gap, retain the most recent actual RAW sweep.
        (raw && frame.phase_raw.is_none()) || calibration == Calibration::for_frame(frame, raw)
    }

    fn has_work(&self) -> bool { !self.pending.is_empty() || self.compare_refresh }

    fn take_work(&mut self) -> Option<Pending> {
        self.compare_refresh = false;
        self.pending.pop_front()
    }

    fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.last = None;
        self.pending.clear();
        self.completed.clear();
        self.comparison = None;
        self.compare_cleared = None;
    }
}

pub struct SpectrumWorker {
    shared: Arc<(Mutex<Mailbox>, Condvar)>,
    driver: Driver,
}

enum Driver {
    Thread(Option<JoinHandle<()>>),
    Steps(Mutex<Analysis>),
}

/// The transform and the running comparison one channel's analyses share.
#[derive(Default)]
struct Analysis {
    analyzer: Analyzer,
    accumulation: spectrum_compare::Accumulator,
    /// The result that last left the history. The next one takes its place unless a reader holds it.
    spare: Option<Arc<Spectrum>>,
}

impl Analysis {
    /// Publishes the spectrum of `pending`, then the comparison with the newest result.
    fn run(&mut self, mail: &Mutex<Mailbox>, pending: Option<Pending>) {
        if let Some((generation, frame, raw)) = pending {
            let mut slot = self.spare.take().filter(|s| Arc::strong_count(s) == 1);
            if let Some(old) = slot.as_mut().and_then(Arc::get_mut) {
                self.analyzer.bins_dbv = std::mem::take(&mut old.bins_dbv);
                self.analyzer.peaks = std::mem::take(&mut old.peaks);
            }
            let prefilter = mail.lock().unwrap().prefilter;
            let result = self.analyzer.analyze_from(&frame, raw, prefilter);
            let mut m = mail.lock().unwrap();
            if m.generation != generation || m.stopping { return; }
            if let Some(mut result) = result {
                m.next_id = m.next_id.wrapping_add(1);
                result.generation = generation;
                result.result_id = m.next_id;
                if m.completed.len() == COMPLETED_HISTORY { self.spare = m.completed.pop_front(); }
                let scan = match slot {
                    Some(mut slot) => { *Arc::get_mut(&mut slot).unwrap() = result; slot }
                    None => Arc::new(result),
                };
                m.completed.push_back(scan);
            } else {
                m.completed.clear();
                m.compare_epoch = m.compare_epoch.wrapping_add(1);
                m.comparison = None;
                m.compare_cleared = None;
            }
        }
        let (mode, epoch, cleared, scan) = {
            let m = mail.lock().unwrap();
            if m.compare_mode == CompareMode::Live { return; }
            let Some(scan) = m.completed.back() else { return; };
            (m.compare_mode, m.compare_epoch, m.compare_cleared, scan.clone())
        };
        let product = self.accumulation.observe(&scan, mode, epoch, cleared).map(Arc::new);
        let mut m = mail.lock().unwrap();
        if m.generation == scan.generation && m.compare_epoch == epoch && m.compare_mode == mode {
            m.comparison = product;
        }
    }
}

impl Default for SpectrumWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectrumWorker {
    /// A worker with a thread of its own, or [`Self::stepped`] where there can be none.
    pub fn new() -> Self {
        let shared = Self::mailbox();
        let state = shared.clone();
        let thread = thread::Builder::new().name("dso-spectrum".into()).spawn(move || {
            Cx::set_thread_priority(CxThreadPriority::Utility);
            Self::analyze(&state);
        });
        match thread {
            Ok(thread) => Self { shared, driver: Driver::Thread(Some(thread)) },
            Err(_) => Self::stepped(),
        }
    }

    /// A worker in a browser: a thread where the page may have them, else [`Self::stepped`].
    #[cfg(target_arch = "wasm32")]
    pub fn in_page(spawner: Option<&ThreadSpawner>) -> Self {
        let shared = Self::mailbox();
        let state = shared.clone();
        let options = ThreadOptions { name: Some("dso-spectrum".into()), priority: CxThreadPriority::Utility, ..Default::default() };
        match spawner.map(|spawner| spawner.spawn_worker(options, move || Self::analyze(&state))) {
            // A page's own thread never waits for another to end: `stop` lets this one leave.
            Some(Ok(thread)) => { thread.detach(); Self { shared, driver: Driver::Thread(None) } }
            _ => Self::stepped(),
        }
    }

    fn mailbox() -> Arc<(Mutex<Mailbox>, Condvar)> {
        Arc::new((Mutex::new(Mailbox {
            pending: VecDeque::with_capacity(COMPLETED_HISTORY),
            completed: VecDeque::with_capacity(COMPLETED_HISTORY),
            ..Default::default()
        }), Condvar::new()))
    }

    /// A worker thread's life: each sweep as it comes, until [`Self::stop`].
    fn analyze((mail, ready): &(Mutex<Mailbox>, Condvar)) {
        let mut analysis = Analysis::default();
        loop {
            let pending = {
                let guard = mail.lock().unwrap();
                let mut m = ready.wait_while(guard, |m| !m.has_work() && !m.stopping).unwrap();
                if m.stopping { break; }
                m.take_work()
            };
            analysis.run(mail, pending);
        }
    }

    /// A worker without a thread: each [`Self::step`] does one waiting analysis.
    fn stepped() -> Self {
        Self { shared: Default::default(), driver: Driver::Steps(Default::default()) }
    }

    /// Runs one waiting analysis here when this worker has no thread. False when there was none.
    pub fn step(&self) -> bool {
        let Driver::Steps(analysis) = &self.driver else { return false; };
        let mail = &self.shared.0;
        let pending = {
            let mut m = mail.lock().unwrap();
            if !m.has_work() { return false; }
            m.take_work()
        };
        analysis.lock().unwrap().run(mail, pending);
        true
    }

    /// Live also suspends computation when the channel's FFT pane is hidden.
    /// Returning to a comparison retains its measured bins and observes the
    /// current spectrum once; unseen acquisitions do not enter the average.
    pub fn request_comparison(&self, mode: CompareMode) {
        let (mail, ready) = &*self.shared;
        let mut m = mail.lock().unwrap();
        if m.compare_mode != mode {
            m.compare_mode = mode;
            if mode != CompareMode::Live {
                m.compare_refresh = true;
                ready.notify_one();
            }
        }
    }

    /// Another filter starts another history.
    pub fn set_prefilter(&self, config: PrefilterConfig) {
        let mut m = self.shared.0.lock().unwrap();
        if m.prefilter != config {
            m.prefilter = config;
            m.reset();
        }
    }

    pub fn clear_comparison(&self) {
        let mut m = self.shared.0.lock().unwrap();
        m.compare_epoch = m.compare_epoch.wrapping_add(1);
        m.compare_cleared = m.last.map(|(_,hw,_)| (m.generation,hw));
        m.comparison = None;
    }

    pub fn comparison_for(&self, scan: &Spectrum, mode: CompareMode) -> Option<Arc<Comparison>> {
        let m = self.shared.0.lock().unwrap();
        m.comparison.as_ref().filter(|c| c.mode==mode && c.generation==scan.generation
            && c.epoch==m.compare_epoch && c.result_id<=scan.result_id).cloned()
    }

    /// Called when a capture arrives. Repeated reads of held hardware data share one FFT.
    pub fn offer(&self, frame: Arc<Frame>) {
        let display = Calibration::for_frame(&frame, false);
        let (mail, ready) = &*self.shared;
        let mut m = mail.lock().unwrap();
        if m.stopping { return; }
        if m.display_calibration.is_some_and(|old| old != display)
            || m.last.is_some_and(|(_, hw, seq)| frame.hardware_frames < hw || frame.sequence < seq) {
            m.reset();
            m.selection = Default::default();
        }
        m.display_calibration = Some(display);
        let has_raw = frame.phase_raw.is_some();
        let raw = m.selection.observe(has_raw, frame.hardware_frames);
        if raw && !has_raw { return; }
        let calibration = if raw { Calibration::for_frame(&frame, true) } else { display };
        if let Some((previous, hardware, _)) = m.last {
            if previous != calibration { m.reset(); }
            else if frame.hardware_frames == hardware { return; }
        }
        m.last = Some((calibration, frame.hardware_frames, frame.sequence));
        // Steps run between a page's frames, which cannot pay for every sweep.
        if matches!(self.driver, Driver::Steps(_)) { m.pending.clear(); }
        let generation = m.generation;
        // A sweep is never skipped: the queue grows until the worker catches up.
        if m.pending.len() == m.pending.capacity() && !m.pending.is_empty() {
            log!("DSO spectrum is {} sweeps behind", m.pending.len());
        }
        m.pending.push_back((generation, frame, raw));
        ready.notify_one();
    }

    /// Call when there is no valid source frame, including disable, disconnect or reconnect.
    pub fn clear(&self) {
        let mut m = self.shared.0.lock().unwrap();
        if m.display_calibration.take().is_some() { m.reset(); m.selection = Default::default(); }
    }

    /// The spectrum of `frame` at once, outside the histories.
    pub fn analyze_here(&self, frame: &Frame) -> Option<Spectrum> {
        let prefilter = self.shared.0.lock().unwrap().prefilter;
        Analyzer::default().analyze_from(frame, frame.phase_raw.is_some(), prefilter)
    }

    pub fn latest_for(&self, frame: &Frame) -> Option<Arc<Spectrum>> {
        let m = self.shared.0.lock().unwrap();
        if !m.compatible(frame) { return None; }
        m.completed.iter().rev().find(|s| s.sequence <= frame.sequence && s.hardware_frames <= frame.hardware_frames).cloned()
    }

    pub fn history_for(&self, frame: &Frame) -> Vec<Arc<Spectrum>> {
        let m = self.shared.0.lock().unwrap();
        if !m.compatible(frame) { return Vec::new(); }
        m.completed.iter().take_while(|s| s.sequence <= frame.sequence && s.hardware_frames <= frame.hardware_frames)
            .cloned().collect()
    }

    /// Intermediate results between what was drawn and the current UI snapshot.
    pub fn intervening(&self, after: u64, current: &Spectrum, limit: usize) -> Vec<Arc<Spectrum>> {
        if current.result_id.saturating_sub(after) <= 1 { return Vec::new(); }
        let m = self.shared.0.lock().unwrap();
        if m.generation != current.generation { return Vec::new(); }
        let start = m.completed.partition_point(|s| s.result_id <= after);
        let end = m.completed.partition_point(|s| s.result_id < current.result_id);
        m.completed.range(start.max(end.saturating_sub(limit))..end).cloned().collect()
    }

    #[cfg(test)]
    fn latest(&self) -> Option<Arc<Spectrum>> {
        self.shared.0.lock().unwrap().completed.back().cloned()
    }

    /// Its thread leaves after the analysis in hand.
    pub fn stop(&self) {
        let mut m = self.shared.0.lock().unwrap();
        m.stopping = true;
        m.pending.clear();
        self.shared.1.notify_one();
    }
}

impl Drop for SpectrumWorker {
    fn drop(&mut self) {
        self.stop();
        if let Driver::Thread(thread) = &mut self.driver {
            if let Some(thread) = thread.take() { let _ = thread.join(); }
        }
    }
}

#[derive(Default)]
struct Analyzer {
    window: Vec<f64>,
    coherent_sum: f64,
    data: Vec<f32>,
    filtered: Vec<f32>,
    filter_scratch: PrefilterScratch,
    fft: spectrum_fft::RealFft,
    /// Storage for the next result.
    bins_dbv: Vec<f32>,
    peaks: Vec<SpectralPeak>,
}

impl Analyzer {
    fn prepare(&mut self, n: usize, fft_points: usize) {
        if self.window.len() != n {
            // Periodic Hann: exactly one window period occupies the original record.
            self.window = (0..n).map(|i| {
                0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos()
            }).collect();
            self.coherent_sum = self.window.iter().sum();
        }
        self.data.resize(fft_points, 0.0);
        self.data[n..].fill(0.0);
    }

    #[cfg(test)]
    fn analyze(&mut self, frame: &Frame) -> Option<Spectrum> {
        self.analyze_from(frame, true, Default::default())
    }

    fn analyze_from(&mut self, frame: &Frame, raw: bool, prefilter: PrefilterConfig) -> Option<Spectrum> {
        let (source, mut all, dt, origin) = source_for(frame, raw);
        let mut filtered = std::mem::take(&mut self.filtered);
        // Minima and maxima are no signal a filter could run over.
        if prefilter.kind != PrefilterKind::Off && source != SampleSource::Envelope {
            prefilter.apply(all, 1.0 / dt, &mut filtered, &mut self.filter_scratch);
            all = &filtered;
        }
        let start = all.len().saturating_sub(MAX_POINTS);
        let samples = &all[start..];
        let n = samples.len();
        let x_origin = origin + start as f64 * dt;
        let duration = n as f64 * dt;
        let resolution = 1.0 / duration;
        let nyquist = 0.5 / dt;
        if n < 2 || dt <= 0.0 || !x_origin.is_finite() || !duration.is_finite()
            || !resolution.is_finite() || !nyquist.is_finite() { return None; }
        let fft_points = (4 * n.next_power_of_two()).clamp(MIN_FFT_POINTS, MAX_POINTS);
        let bin_hz = 2.0 * (nyquist / fft_points as f64);

        // Separate the signed mean and the component proportional to (-1)^i.
        // These two real endpoints have no conjugate partner. Removing them
        // before windowing also prevents a zero-padded DC/Nyquist skirt from
        // exceeding the actual endpoint's RMS level in an adjacent interior bin.
        let mut parity = [0.0; 2];
        let mut max_abs = 0.0_f64;
        for (i, &sample) in samples.iter().enumerate() {
            let v = f64::from(sample);
            if !v.is_finite() { return None; }
            parity[i & 1] += v;
            max_abs = max_abs.max(v.abs());
        }
        let dc = (parity[0] + parity[1]) / n as f64;
        let even_mean = parity[0] / n.div_ceil(2) as f64;
        let odd_mean = parity[1] / (n / 2) as f64;
        let nyquist_volts = 0.5 * (even_mean - odd_mean);
        let mean_by_parity = [even_mean, odd_mean];
        let scale = if max_abs > 0.0 { max_abs } else { 1.0 };
        self.prepare(n, fft_points);
        for (i, &v) in samples.iter().enumerate() {
            let residual = (f64::from(v) - mean_by_parity[i & 1]) / scale;
            self.data[i] = (residual * self.window[i]) as f32;
        }
        // A bin-centered real sine yields |FFT| = A_peak * sum(window) / 2.
        let interior_gain = std::f64::consts::SQRT_2 * scale / self.coherent_sum;
        let gain_squared = interior_gain * interior_gain;
        let powers = std::iter::once(dc * dc)
            .chain(self.fft.interior_powers(&self.data).map(|p| p * gain_squared))
            .chain(std::iter::once(nyquist_volts * nyquist_volts));
        let mut bins_dbv = std::mem::take(&mut self.bins_dbv);
        bins_dbv.clear();
        bins_dbv.reserve_exact(fft_points / 2 + 1);
        let mut peak_power = 0.0;
        let mut peak_index = 0;
        for (i, power) in powers.enumerate() {
            if power > peak_power {
                peak_power = power;
                peak_index = i;
            }
            bins_dbv.push((10.0 * power.log10()) as f32);
        }
        let mut peaks = std::mem::take(&mut self.peaks);
        peaks.clear();
        if source.timed() { spectrum_peaks::strongest(&bins_dbv, bin_hz, resolution, &mut peaks); }
        self.filtered = filtered;
        Some(Spectrum {
            source, peaks, generation: 0, result_id: 0, received_at: frame.received_at, sequence: frame.sequence,
            hardware_frames: frame.hardware_frames, channel: frame.channel, x_origin,
            x_increment: dt, input_points: n, fft_points, record_duration_s: duration,
            resolution_hz: resolution, bin_hz, nyquist_hz: nyquist, bins_dbv,
            peak_hz: (peak_power > 0.0).then_some(peak_index as f64 * bin_hz),
            peak_dbv: (peak_power > 0.0).then(|| 10.0 * peak_power.log10()),
            dc_volts: dc,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::TriggerStatus;
    use std::time::Duration;

    fn frame(samples: Vec<f32>, hardware_frames: u64) -> Frame {
        Frame {
            timing_cache: Default::default(), unit: Default::default(), synthetic_warmup: false, phase_raw: None, timed_samples: None,
            sequence: hardware_frames, channel: Channel::Ch1, channel_enabled: [true, false, false, false],
            samples, dc_volts: 0.0, mean_volts: 0.0, rms_volts: 0.0, min_volts: 0.0, max_volts: 0.0,
            clipped: false, x_increment: 1.0 / 4096.0, adc_sample_rate_hz: 1e9, x_origin: -0.125,
            volts_per_div: 1.0, offset_volts: 0.0, seconds_per_div: 0.01, delay_seconds: 0.0,
            coupling: Coupling::DC, trigger_status: TriggerStatus::Auto, trigger: None, running: true,
            trigger_level: 0.0, source_elapsed_ns: None, trigger_clock: None, received_at: Instant::now(), transfer_fps: 0.0, hardware_frames, hardware_fps: 0.0,
        }
    }

    #[test]
    fn timed_raw_uses_its_own_clock_and_resolves_a_weak_second_tone() {
        let n = 2000;
        let fs = 200_000.0;
        let tones = [(10_350.0, 0.80), (41_720.0, 0.0050)];
        let samples: Vec<f32> = (0..n).map(|i| tones.iter().map(|&(f,a)|
            a*(std::f64::consts::TAU*f*i as f64/fs).sin()).sum::<f64>() as f32).collect();
        let mut f = frame(vec![0.7; 100], 9);
        f.timed_samples = Some(false);
        let fallback = Analyzer::default().analyze(&f).unwrap();
        assert_eq!(fallback.source, SampleSource::Envelope);
        assert!(fallback.peaks.is_empty());
        f.phase_raw = Some(Arc::new(crate::capture::PhaseSamples { samples, x_origin: -0.23, x_increment: 1.0/fs }));
        let product = Analyzer::default().analyze(&f).unwrap();
        assert_eq!(product.source, SampleSource::Raw);
        assert_eq!(product.x_origin, -0.23);
        assert_eq!(product.input_points,n);
        assert!((product.resolution_hz-100.0).abs()<1e-10);
        assert!(product.bin_hz<15.0);
        for ((hz,amp),p) in tones.into_iter().zip(&product.peaks) {
            assert!((p.hz-hz).abs()<1.0, "{p:?}");
            assert!((p.dbv-20.0*(amp/std::f64::consts::SQRT_2).log10()).abs()<0.08, "{p:?}");
        }
        assert!(product.peaks.len() >= 2);
    }

    #[test]
    fn peak_list_distinguishes_zero_dc_a_single_hann_lobe_and_unresolved_tones() {
        let mut f = frame(vec![0.0; 1024], 1);
        f.timed_samples = Some(true);
        let mut analyzer = Analyzer::default();
        assert!(analyzer.analyze(&f).unwrap().peaks.is_empty());
        f.samples.fill(0.5);
        let dc = analyzer.analyze(&f).unwrap().peaks;
        assert_eq!(dc.len(), 1);
        assert_eq!(dc[0].hz,0.0);
        assert!((dc[0].dbv + 6.0206).abs() < 0.001);
        f.samples = (0..1024).map(|i| (std::f64::consts::TAU*97.0*i as f64/1024.0).sin() as f32).collect();
        let single = analyzer.analyze(&f).unwrap();
        assert_eq!(single.peaks.len(),1,"{:?}",single.peaks);
        for (i,s) in f.samples.iter_mut().enumerate() {
            *s += 0.5*(std::f64::consts::TAU*97.3*i as f64/1024.0).sin() as f32;
        }
        let pair = analyzer.analyze(&f).unwrap();
        assert_eq!(pair.peaks.iter().filter(|p| (p.hz/pair.resolution_hz-97.0).abs()<2.0).count(),1);
        f.timed_samples=None;
        assert_eq!(analyzer.analyze(&f).unwrap().source, SampleSource::UnverifiedDisplay);
    }

    #[test]
    fn comparison_averages_linear_power_and_holds_each_frequency_independently() {
        let mut analyzer = Analyzer::default();
        let mut accumulation = spectrum_compare::Accumulator::default();
        let mut analyze = |first:f64, second:f64, id| {
            let mut f = frame((0..1024).map(|i| {
                let angle = std::f64::consts::TAU * i as f64 / 1024.;
                (first*(64.*angle).sin() + second*(131.*angle).sin()) as f32
            }).collect(),id);
            f.timed_samples = Some(true);
            let mut s = analyzer.analyze(&f).unwrap();
            s.result_id = id;
            s
        };
        let a = analyze(1.0, 0.02, 1);
        let b = analyze(0.1, 0.50, 2);
        assert!(accumulation.observe(&a,CompareMode::Live,0,None).is_none());
        accumulation.observe(&a,CompareMode::Average,0,None).unwrap();
        let avg = accumulation.observe(&b,CompareMode::Average,0,None).unwrap();
        let hold = accumulation.observe(&b,CompareMode::MaxHold,0,None).unwrap();
        assert_eq!((avg.count,hold.count),(2,2));
        for (hz, first, second) in [(256.,1_f64,0.1_f64),(524.,0.02,0.5)] {
            let bin = (hz/a.bin_hz).round() as usize;
            let mean = 10.*((first*first + second*second)/4.).log10();
            let max = 20.*(first.max(second)/std::f64::consts::SQRT_2).log10();
            assert!((f64::from(avg.bins_dbv[bin])-mean).abs()<0.01);
            assert!((f64::from(hold.bins_dbv[bin])-max).abs()<0.01);
        }
        let zero = analyze(0.,0.,3);
        let third = accumulation.observe(&zero,CompareMode::Average,0,None).unwrap();
        assert_eq!(third.count,3);
        assert!((third.peak.unwrap().1 - avg.peak.unwrap().1 - 10.*(2_f64/3.).log10()).abs()<0.01);
        assert!(accumulation.observe(&zero,CompareMode::Average,1,Some((zero.generation,3))).is_none());
        let mut fresh = analyze(0.,0.,4);
        assert!(accumulation.observe(&fresh,CompareMode::Average,1,None).unwrap().peak.is_none());
        fresh.source = SampleSource::Envelope;
        assert!(accumulation.observe(&fresh,CompareMode::Average,1,None).is_none());
    }

    #[test]
    fn comparison_pauses_hidden_sweeps_resumes_held_data_once_and_resets_on_calibration() {
        check_comparison(SpectrumWorker::new());
        check_comparison(SpectrumWorker::stepped());
    }

    fn check_comparison(worker: SpectrumWorker) {
        let read = |n, level:f32, scale:f64| {
            let mut f = frame(vec![level;256],n);
            f.volts_per_div = scale;
            f.timed_samples = Some(true);
            let frame = Arc::new(f);
            worker.offer(frame.clone());
            let deadline = Instant::now()+Duration::from_secs(4);
            loop {
                worker.step();
                if let Some(s) = worker.latest_for(&frame).filter(|s| s.hardware_frames == n) { return s; }
                assert!(Instant::now()<deadline);
                thread::yield_now();
            }
        };
        let wait = |s:&Spectrum,mode| {
            let deadline = Instant::now()+Duration::from_secs(4);
            loop {
                worker.step();
                if let Some(c) = worker.comparison_for(s,mode).filter(|c| c.result_id==s.result_id) { return c; }
                assert!(Instant::now()<deadline);
                thread::yield_now();
            }
        };
        worker.request_comparison(CompareMode::Average);
        let a = read(1,1.,1.);
        assert_eq!(wait(&a,CompareMode::Average).count,1);
        worker.request_comparison(CompareMode::Live);
        read(2,20.,1.);
        let b = read(3,0.5,1.);
        worker.request_comparison(CompareMode::MaxHold);
        let c = wait(&b,CompareMode::MaxHold);
        assert_eq!(c.count,2);
        assert!(c.peak.unwrap().1.abs()<0.01, "hidden 20 V sweep entered hold");
        worker.clear_comparison();
        assert!(worker.comparison_for(&b,CompareMode::MaxHold).is_none());
        worker.request_comparison(CompareMode::Average);
        read(3,0.5,1.);
        assert!(worker.comparison_for(&b,CompareMode::Average).is_none());
        assert_eq!(wait(&read(4,0.5,1.),CompareMode::Average).count,1);
        assert_eq!(wait(&read(5,0.5,2.),CompareMode::Average).count,1);
        worker.clear();
        let reset = wait(&read(1,0.1,2.),CompareMode::Average);
        assert_eq!(reset.count,1);
        assert!((reset.peak.unwrap().1+20.).abs()<0.01);
    }

    fn sweep(n: u64) -> Arc<Frame> {
        let samples = (0..512).map(|i| (0.3 + n as f32 * 0.01) * (i as f32 * (0.05 + n as f32 * 0.003)).sin()).collect();
        let mut f = frame(samples, n);
        f.timed_samples = Some(true);
        Arc::new(f)
    }

    fn assert_same(a: &Spectrum, b: &Spectrum) {
        assert_eq!(a.hardware_frames, b.hardware_frames);
        assert!(a.bins_dbv.iter().map(|v| v.to_bits()).eq(b.bins_dbv.iter().map(|v| v.to_bits())), "sweep {}", a.hardware_frames);
        assert!(a.peaks.iter().map(|p| (p.hz.to_bits(), p.dbv.to_bits())).eq(b.peaks.iter().map(|p| (p.hz.to_bits(), p.dbv.to_bits()))));
    }

    #[test]
    fn every_captured_sweep_is_analyzed_in_order_when_capture_outruns_the_worker() {
        const SWEEPS: u64 = COMPLETED_HISTORY as u64 + 16;
        let worker = SpectrumWorker::new();
        worker.request_comparison(CompareMode::Average);
        let last = (1..=SWEEPS).map(|n| { let f = sweep(n); worker.offer(f.clone()); f }).last().unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        // The average counts each sweep it has seen, also those that left the history.
        let count = loop {
            if let Some(c) = worker.latest_for(&last).filter(|s| s.hardware_frames == SWEEPS)
                .and_then(|s| worker.comparison_for(&s, CompareMode::Average)).filter(|c| c.result_id == SWEEPS) { break c.count; }
            assert!(Instant::now() < deadline, "sweeps are missing");
            thread::yield_now();
        };
        assert_eq!(count, SWEEPS);
        let history = worker.history_for(&last);
        assert!(history.iter().map(|s| (s.hardware_frames, s.result_id)).eq((17..=SWEEPS).map(|n| (n, n))));
        let mut direct = Analyzer::default();
        for scan in history.iter().step_by(9) { assert_same(scan, &direct.analyze(&sweep(scan.hardware_frames)).unwrap()); }
    }

    #[test]
    fn results_reuse_the_storage_of_those_no_reader_holds() {
        let mail = Mutex::new(Mailbox::default());
        let mut analysis = Analysis::default();
        let mut run = |n| {
            analysis.run(&mail, Some((0, sweep(n), false)));
            mail.lock().unwrap().completed.back().unwrap().clone()
        };
        let storage = |s: &Arc<Spectrum>| (Arc::as_ptr(s), s.bins_dbv.as_ptr(), s.peaks.as_ptr());
        let first = storage(&run(1));
        let held = run(2);
        let full = COMPLETED_HISTORY as u64 + 1;
        for n in 3..=full { run(n); }
        let reused = run(full + 1);
        assert_eq!(storage(&reused), first);
        let mut direct = Analyzer::default();
        assert_same(&reused, &direct.analyze(&sweep(full + 1)).unwrap());
        assert_ne!(storage(&run(full + 2)), storage(&held));
        assert_same(&held, &direct.analyze(&sweep(2)).unwrap());
    }

    #[test]
    fn dropping_a_busy_worker_ends_its_thread_and_frees_its_sweeps() {
        let worker = SpectrumWorker::new();
        let shared = Arc::downgrade(&worker.shared);
        let sweeps: Vec<_> = (1..=40).map(|n| { let f = sweep(n); worker.offer(f.clone()); Arc::downgrade(&f) }).collect();
        drop(worker);
        assert!(shared.upgrade().is_none(), "the thread still holds the mailbox");
        assert!(sweeps.iter().all(|s| s.upgrade().is_none()), "a sweep outlived the worker");
    }

    #[test]
    fn a_slow_display_can_recover_completed_sweeps_in_order() {
        let worker = SpectrumWorker::new();
        let mut inputs = Vec::new();
        for hardware in 1..=5 {
            let input = Arc::new(frame(vec![hardware as f32; 64], hardware));
            worker.offer(input.clone());
            let deadline = Instant::now() + Duration::from_secs(4);
            while worker.latest_for(&input).is_none_or(|s| s.hardware_frames != hardware) {
                assert!(Instant::now() < deadline, "FFT did not complete");
                thread::yield_now();
            }
            inputs.push(input);
        }
        let first = worker.latest_for(&inputs[0]).unwrap();
        let last = worker.latest_for(&inputs[4]).unwrap();
        let missed = worker.intervening(first.result_id, &last, 64);
        assert_eq!(missed.iter().map(|s| s.hardware_frames).collect::<Vec<_>>(), [2, 3, 4]);
        assert_eq!(missed[1].received_at, inputs[2].received_at);
        assert_eq!(worker.intervening(first.result_id, &last, 1)[0].hardware_frames, 4);
        worker.clear();
        assert!(worker.latest_for(&inputs[0]).is_none());
        assert!(worker.intervening(first.result_id, &last, 64).is_empty());
    }

    #[test]
    fn hann_coherent_gain_in_volts_and_sample_rate_from_exported_points() {
        let samples = (0..1024).map(|i| {
            (0.2 + std::f64::consts::SQRT_2 * (std::f64::consts::TAU * 137.0 * i as f64 / 1024.0).sin()) as f32
        }).collect();
        let spectrum = Analyzer::default().analyze(&frame(samples, 17)).unwrap();
        assert_eq!(spectrum.peak_hz, Some(548.0));
        assert!(spectrum.peak_dbv.unwrap().abs() < 0.0001);
        assert!((spectrum.dc_volts - 0.2).abs() < 0.00001);
        assert_eq!((spectrum.resolution_hz, spectrum.bin_hz, spectrum.nyquist_hz), (4.0, 0.25, 2048.0));
        assert_eq!(spectrum.record_duration_s, 0.25);
        assert_eq!(spectrum.bins_dbv.len(), spectrum.fft_points / 2 + 1);
    }

    #[test]
    fn isolated_endpoints_do_not_inherit_interior_sine_gain() {
        let mut analysis = Analyzer::default();
        for (input, expected_hz) in [(vec![-0.5; 1024], 0.0),
            ((0..1024).map(|i| if i % 2 == 0 { 0.5 } else { -0.5 }).collect(), 2048.0)] {
            let s = analysis.analyze(&frame(input, 2)).unwrap();
            assert_eq!(s.peak_hz, Some(expected_hz));
            assert!((s.peak_dbv.unwrap() + 6.0206).abs() < 0.0001);
            assert!(s.bins_dbv[1..s.fft_points / 2].iter().all(|&v| v == f32::NEG_INFINITY));
        }
        let silence = analysis.analyze(&frame(vec![0.0; 513], 1)).unwrap();
        assert!(silence.peak_hz.is_none() && silence.peak_dbv.is_none());
        assert!(silence.bins_dbv.iter().all(|&v| v == f32::NEG_INFINITY));
    }

    #[test]
    fn oversized_record_uses_latest_suffix_and_rejects_invalid_calibration_or_voltage() {
        let mut analyzer = Analyzer::default();
        let mut f = frame(vec![0.75; MAX_POINTS + 128], 1);
        f.samples[..128].fill(f32::NAN);
        let result = analyzer.analyze(&f).unwrap();
        assert_eq!(result.x_origin, f.x_origin + 128.0 * f.x_increment);
        assert_eq!((result.input_points, result.fft_points), (MAX_POINTS, MAX_POINTS));
        assert_eq!(result.dc_volts, 0.75);
        f.x_increment = 0.0;
        assert!(analyzer.analyze(&f).is_none());
        f.x_increment = 0.1;
        f.samples[MAX_POINTS] = f32::INFINITY;
        assert!(analyzer.analyze(&f).is_none());
    }

    #[test]
    fn intermittent_raw_pages_preserve_fft_history_and_clock_in_both_directions() {
        let worker = SpectrumWorker::new();
        let mut seq = 0;
        let mut offer = |hw: u64, with_raw: bool, expected: SampleSource, expected_hw: u64| {
            let mut f = frame(vec![0.25; 512], hw);
            seq += 1;
            f.sequence = seq;
            f.timed_samples = Some(false);
            if with_raw {
                f.phase_raw = Some(Arc::new(crate::capture::PhaseSamples {
                    samples: vec![0.5; 1024], x_origin: 0., x_increment: 1e-7,
                }));
            }
            let f = Arc::new(f);
            worker.offer(f.clone());
            let until = Instant::now() + Duration::from_secs(3);
            loop {
                if let Some(s) = worker.latest_for(&f) {
                    if s.hardware_frames == expected_hw && s.source == expected {
                        assert_eq!(s.x_increment, if expected == SampleSource::Raw { 1e-7 } else { f.x_increment });
                        return (s.generation, worker.history_for(&f).len());
                    }
                }
                assert!(Instant::now() < until, "missing FFT for sweep {hw}");
                thread::yield_now();
            }
        };
        use SampleSource::{Envelope, Raw};
        let (first, _) = offer(1, false, Envelope, 1);
        for hw in 2..=12 {
            let sidecar = matches!(hw, 3 | 4 | 9 | 10);
            assert_eq!(offer(hw, sidecar, Envelope, hw), (first, hw as usize));
            assert_eq!(offer(hw, sidecar, Envelope, hw), (first, hw as usize));
        }
        offer(13, true, Envelope, 13);
        offer(14, true, Envelope, 14);
        let (second, count) = offer(15, true, Raw, 15);
        assert_ne!(first, second);
        assert_eq!(count, 1);
        assert_eq!(offer(16, false, Raw, 15), (second, 1));
        assert_eq!(offer(17, false, Raw, 15), (second, 1));
        assert_eq!(offer(18, true, Raw, 18), (second, 2));
        offer(19, false, Raw, 18);
        offer(20, false, Raw, 18);
        let (third, count) = offer(21, false, Envelope, 21);
        assert_ne!(second, third);
        assert_eq!(count, 1);
    }

    #[test]
    fn duplicates_preserve_stopped_product_and_reset_rejects_inflight_generation() {
        let worker = SpectrumWorker::new();
        let await_result = || {
            let end = Instant::now() + Duration::from_secs(4);
            while Instant::now() < end {
                if let Some(result) = worker.latest() { return result; }
                thread::yield_now();
            }
            panic!("spectrum worker did not publish");
        };
        worker.offer(Arc::new(frame(vec![0.1; 512], 3)));
        let initial = await_result();
        let mut stopped = frame(vec![0.1; 512], 3);
        stopped.sequence += 1;
        stopped.running = false;
        worker.offer(Arc::new(stopped));
        assert!(Arc::ptr_eq(&initial, &worker.latest().unwrap()));

        // A calibration change with the same hardware counter must recalculate.
        let mut calibrated = frame(vec![0.2; 512], 3);
        calibrated.sequence = 5;
        calibrated.x_increment *= 2.0;
        worker.offer(Arc::new(calibrated));
        let changed = await_result();
        assert!(changed.result_id > initial.result_id && changed.generation != initial.generation);
        assert_eq!(changed.nyquist_hz, initial.nyquist_hz * 0.5);

        worker.offer(Arc::new(frame(vec![0.4; MAX_POINTS], 4)));
        worker.clear();
        assert!(worker.latest().is_none());
        let mut other = frame(vec![0.75; 256], 1);
        other.channel = Channel::Ch2;
        worker.offer(Arc::new(other));
        let latest = await_result();
        assert_eq!(latest.channel, Channel::Ch2);
        assert_eq!(latest.dc_volts, 0.75);
        assert!(latest.generation != changed.generation);
    }
}
