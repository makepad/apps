//! A single writer on the UI thread, a single reader on the audio thread.
//! The audio thread owns all voice, filter and envelope state.
#![forbid(unsafe_code)]

use crate::math_ir::{BytecodeProgram, Dsp, Effect, Vars};
use std::f64::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::Arc;

#[derive(Clone, Copy, Default)]
struct AudioProgram {
    code: BytecodeProgram,
    // Zero selects continuous time. Bytebeat uses integer ticks at this rate.
    tick_hz: u32,
}

struct Slot {
    ops: [AtomicU32; 512],
    constants: [AtomicU64; 128],
    len: AtomicUsize,
    channels: AtomicUsize,
    tick_hz: AtomicU32,
}

impl Slot {
    fn new() -> Self {
        Self {
            ops: std::array::from_fn(|_| AtomicU32::new(0)),
            constants: std::array::from_fn(|_| AtomicU64::new(0)),
            len: AtomicUsize::new(0),
            channels: AtomicUsize::new(0),
            tick_hz: AtomicU32::new(0),
        }
    }

    fn write(&self, code: &BytecodeProgram, tick_hz: u32) {
        for (word, &op) in self.ops.iter().zip(&code.ops[..code.len]) {
            word.store(op, Relaxed);
        }
        for (word, &value) in self.constants.iter().zip(&code.consts) {
            word.store(value.to_bits(), Relaxed);
        }
        self.len.store(code.len, Relaxed);
        self.channels.store(code.channels, Relaxed);
        self.tick_hz.store(tick_hz, Relaxed);
    }

    fn read(&self) -> AudioProgram {
        let mut code = BytecodeProgram::default();
        code.len = self.len.load(Relaxed);
        code.channels = self.channels.load(Relaxed);
        for (op, word) in code.ops[..code.len].iter_mut().zip(&self.ops) {
            *op = word.load(Relaxed);
        }
        for (constant, word) in code.consts.iter_mut().zip(&self.constants) {
            *constant = f64::from_bits(word.load(Relaxed));
        }
        AudioProgram { code, tick_hz: self.tick_hz.load(Relaxed) }
    }
}

/// Publisher owns the back slot, renderer the front. Either can exchange
/// its slot for the middle one. The fresh flag travels with the slot index
/// in a single RMW, so publishing again during a read cannot tear a program.
struct TripleProgramBuffer {
    slots: [Slot; 3],
    middle: AtomicUsize,
}

const FRESH: usize = 4;

impl TripleProgramBuffer {
    fn new() -> Self {
        Self { slots: std::array::from_fn(|_| Slot::new()), middle: AtomicUsize::new(1) }
    }

    fn publish(&self, back: &mut usize, program: &BytecodeProgram, tick_hz: u32) {
        self.slots[*back].write(program, tick_hz);
        *back = self.middle.swap(*back | FRESH, AcqRel) & !FRESH;
    }

    fn latest(&self, front: &mut usize) -> Option<AudioProgram> {
        if self.middle.load(Acquire) & FRESH == 0 {
            return None;
        }
        *front = self.middle.swap(*front, AcqRel) & !FRESH;
        Some(self.slots[*front].read())
    }
}

pub const SCOPE_FRAMES: usize = 2048;

struct ScopeRing {
    samples: [AtomicU32; SCOPE_FRAMES * 2],
    read: AtomicUsize,
    write: AtomicUsize,
}

impl ScopeRing {
    fn new() -> Self {
        Self {
            samples: std::array::from_fn(|_| AtomicU32::new(0)),
            read: AtomicUsize::new(0),
            write: AtomicUsize::new(0),
        }
    }

    // Visual telemetry may skip frames if the UI is late. Audio never waits.
    fn push(&self, frame: [f32; 2]) {
        let write = self.write.load(Relaxed);
        if write.wrapping_sub(self.read.load(Acquire)) >= SCOPE_FRAMES {
            return;
        }
        let offset = (write % SCOPE_FRAMES) * 2;
        self.samples[offset].store(frame[0].to_bits(), Relaxed);
        self.samples[offset + 1].store(frame[1].to_bits(), Relaxed);
        self.write.store(write.wrapping_add(1), Release);
    }

    fn drain(&self, history: &mut [[f32; SCOPE_FRAMES]; 2]) -> usize {
        let read = self.read.load(Relaxed);
        let write = self.write.load(Acquire);
        let count = write.wrapping_sub(read);
        if count != 0 {
            for (ch, trace) in history.iter_mut().enumerate() {
                trace.copy_within(count.., 0);
                for (i, dst) in trace[SCOPE_FRAMES - count..].iter_mut().enumerate() {
                    let offset = (read.wrapping_add(i) % SCOPE_FRAMES) * 2;
                    *dst = f32::from_bits(self.samples[offset + ch].load(Relaxed));
                }
            }
            self.read.store(write, Release);
        }
        count
    }
}

// Gain, f, a, b, c, d. The same defaults appear on the six controls.
pub const DEFAULTS: [f32; 6] = [0.2, 440.0, 1.0, 2.0, 0.5, 0.25];

struct SharedAudioParams {
    playing: AtomicBool,
    muted: AtomicBool,
    targets: [AtomicU32; 6],
    peak: [AtomicU32; 2],
    clipped: AtomicU32,
    sample_rate: AtomicU32,
    silent: AtomicBool,
    programs: TripleProgramBuffer,
    scope: ScopeRing,
}

/// Only the UI owns this end. A new pair is allocated before installing
/// the callback. Neither Arc is ever cloned or replaced by the renderer.
pub struct SoundControl {
    shared: Arc<SharedAudioParams>,
    back: usize,
}

impl SoundControl {
    pub fn pair(targets: [f32; 6]) -> (Self, Synth) {
        let shared = Arc::new(SharedAudioParams {
            playing: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            targets: targets.map(|v| AtomicU32::new(v.to_bits())),
            peak: [AtomicU32::new(0), AtomicU32::new(0)],
            clipped: AtomicU32::new(0),
            sample_rate: AtomicU32::new(48_000),
            silent: AtomicBool::new(true),
            programs: TripleProgramBuffer::new(),
            scope: ScopeRing::new(),
        });
        let synth = Synth {
            shared: shared.clone(),
            front: 0,
            current: AudioProgram::default(),
            swapping: None,
            targets: targets.map(f64::from),
            gain_ramp: 0.0,
            chain: [SafetyChain::default(); 2],
            voice: Voice::new(),
            seconds: 0.0,
            phase: 0.0,
            beat: Beat::default(),
        };
        (Self { shared, back: 2 }, synth)
    }

    pub fn publish(&mut self, code: &BytecodeProgram, tick_hz: u32) {
        self.shared.programs.publish(&mut self.back, code, tick_hz);
    }

    pub fn target(&self, index: usize, value: f32) {
        if value.is_finite() {
            self.shared.targets[index].store(value.to_bits(), Relaxed);
        }
    }

    pub fn play(&self, on: bool) {
        self.shared.playing.store(on, Release);
    }

    pub fn mute(&self, muted: bool) {
        self.shared.muted.store(muted, Release);
    }

    pub fn silent(&self) -> bool {
        self.shared.silent.load(Acquire)
    }

    // A replacement output callback in a shared host drops the renderer.
    pub fn connected(&self) -> bool {
        Arc::strong_count(&self.shared) > 1
    }

    pub fn read_scope(&mut self, history: &mut [[f32; SCOPE_FRAMES]; 2]) -> usize {
        self.shared.scope.drain(history)
    }

    pub fn meters(&self) -> (f32, [f32; 2], bool) {
        let rate = self.shared.sample_rate.load(Relaxed) as f32;
        let peaks = std::array::from_fn(|i| f32::from_bits(self.shared.peak[i].swap(0, Relaxed)));
        (rate, peaks, self.shared.clipped.swap(0, Relaxed) > 0)
    }
}

impl Drop for SoundControl {
    fn drop(&mut self) {
        self.play(false);
    }
}

#[derive(Default, Copy, Clone)]
struct SafetyChain {
    prev: f64,
    dc: f64,
}

impl SafetyChain {
    fn process(&mut self, input: f64, pole: f64, gain: f64) -> f32 {
        if !input.is_finite() {
            *self = Self::default();
            return 0.0;
        }
        let x = input.clamp(-1e30, 1e30);
        self.dc = x - self.prev + pole * self.dc;
        self.prev = x;
        (self.dc.tanh() * gain.clamp(0.0, 1.0)) as f32
    }
}

#[derive(Default, Copy, Clone)]
struct Filter {
    band: f64,
    low: f64,
}

// Two integrators form a two-pole state-variable filter. Band, high and
// low outputs use the same states, including during cutoff modulation.
impl Filter {
    fn run(&mut self, effect: Effect, signal: f64, frequency: f64, q: f64) -> f64 {
        let g = (PI * frequency.clamp(0.00001, 0.49)).tan();
        let k = 1.0 / q.clamp(0.05, 100.0);
        let high = (signal - (g + k) * self.band - self.low) / (1.0 + g * (g + k));
        let band = self.band + g * high;
        let low = self.low + g * band;
        self.band = 2.0 * band - self.band;
        self.low = 2.0 * low - self.low;
        match effect {
            Effect::Lp => low,
            Effect::Hp => high,
            _ => band,
        }
    }
}

struct Voice {
    sample_rate: f64,
    filters: [Filter; 4],
    noise: u32,
    delay: Box<[f32]>,
    cursor: usize,
    valid: usize,
}

impl Voice {
    fn new() -> Self {
        Self {
            sample_rate: 48_000.0,
            filters: [Filter::default(); 4],
            noise: 0x417c_e83b,
            delay: vec![0.0; 48_000].into_boxed_slice(),
            cursor: 0,
            valid: 0,
        }
    }

    fn reset(&mut self) {
        self.filters = [Filter::default(); 4];
        // Invalidate the history in O(1) rather than clearing it on a swap.
        self.cursor = 0;
        self.valid = 0;
    }

    fn random(&mut self) -> f64 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        (self.noise as i32) as f64 / 2147483648.0
    }

    fn write_delay(&mut self, value: f64) {
        self.delay[self.cursor] = value as f32;
        self.cursor = (self.cursor + 1) % self.delay.len();
        self.valid = (self.valid + 1).min(self.delay.len());
    }

    fn read_delay(&self, age: usize) -> f64 {
        if age > self.valid {
            return 0.0;
        }
        self.delay[(self.cursor + self.delay.len() - age) % self.delay.len()] as f64
    }
}

impl Dsp for Voice {
    fn process(&mut self, effect: Effect, slot: usize, args: [f64; 3]) -> f64 {
        let [x, y, z] = args.map(|v| if v.is_finite() { v.clamp(-1e20, 1e20) } else { 0.0 });
        match effect {
            Effect::Noise => self.random(),
            Effect::Saw => x.rem_euclid(1.0) * 2.0 - 1.0,
            Effect::Tri => 1.0 - 4.0 * (x.rem_euclid(1.0) - 0.5).abs(),
            Effect::Square => if x.rem_euclid(1.0) < y.clamp(0.0, 1.0) { 1.0 } else { -1.0 },
            Effect::Lp | Effect::Hp | Effect::Bp => {
                let q = if matches!(effect, Effect::Bp) { z } else { std::f64::consts::FRAC_1_SQRT_2 };
                self.filters[slot].run(effect, x, y / self.sample_rate, q)
            }
            Effect::Delay => {
                let age = ((y * self.sample_rate * 0.001).round() as usize).clamp(1, self.delay.len());
                let sample = x + self.read_delay(age) * z.clamp(-0.999, 0.999);
                self.write_delay(sample);
                sample
            }
            Effect::Pluck => {
                let period = ((self.sample_rate / x.max(1.0) + 0.5).round() as usize).clamp(2, self.delay.len());
                let sample = if self.valid < period {
                    self.random()
                } else {
                    0.5 * (self.read_delay(period) + self.read_delay(period - 1)) * y.clamp(0.0, 1.0)
                };
                self.write_delay(sample);
                sample
            }
        }
    }
}

#[derive(Default)]
struct Beat {
    tick: Option<u64>,
    a: [f64; 2],
    b: [f64; 2],
}

impl Beat {
    fn sample(&mut self, program: &AudioProgram, vars: &mut Vars, voice: &mut Voice) -> [f64; 2] {
        let pos = vars.t * f64::from(program.tick_hz);
        let tick = pos.floor() as u64;
        if self.tick != Some(tick) {
            let mut at = |t: u64| {
                vars.t = t as f64;
                let values = program.code.render(vars, voice);
                std::array::from_fn(|i| {
                    let value = values[if program.code.channels == 1 { 0 } else { i }];
                    if !value.is_finite() { return 0.0 }
                    ((value as i64 & 255) as f64 - 127.5) / 127.5
                })
            };
            self.a = if self.tick == tick.checked_sub(1) && tick != 0 { self.b } else { at(tick) };
            self.b = at(tick + 1);
            self.tick = Some(tick);
        }
        std::array::from_fn(|i| self.a[i] + pos.fract() * (self.b[i] - self.a[i]))
    }
}

pub struct Synth {
    shared: Arc<SharedAudioParams>,
    front: usize,
    current: AudioProgram,
    swapping: Option<AudioProgram>,
    targets: [f64; 6],
    gain_ramp: f64,
    chain: [SafetyChain; 2],
    voice: Voice,
    seconds: f64,
    phase: f64,
    beat: Beat,
}

impl Synth {
    fn restart(&mut self) {
        self.seconds = 0.0;
        self.phase = 0.0;
        self.chain = [SafetyChain::default(); 2];
        self.voice.reset();
        self.beat = Beat::default();
    }

    fn sample(&mut self, rate: f64) -> [f64; 2] {
        let [_, f, a, b, c, d] = self.targets;
        let mut vars = Vars {
            t: self.seconds, phase: self.phase, sr: rate, f, a, b, c, d, ..Vars::default()
        };
        self.seconds += 1.0 / rate;
        self.phase = (self.phase + f / rate).fract();
        if self.current.tick_hz > 0 {
            return self.beat.sample(&self.current, &mut vars, &mut self.voice);
        }
        let out = self.current.code.render(&vars, &mut self.voice);
        [out[0], out[if self.current.code.channels == 1 { 0 } else { 1 }]]
    }

    // The device provides planar samples. Everything reached from here uses
    // fixed storage, including during a program change or a mute transition.
    pub fn render(&mut self, rate: f64, output: &mut [f32], frames: usize) {
        if frames == 0 || !rate.is_finite() || rate <= 0.0 {
            output.fill(0.0);
            return;
        }
        if let Some(program) = self.shared.programs.latest(&mut self.front) {
            self.swapping = Some(program);
        }
        let playing = self.shared.playing.load(Acquire);
        let audible = playing && !self.shared.muted.load(Acquire);
        if !playing && self.gain_ramp == 0.0 {
            output.fill(0.0);
            self.shared.silent.store(true, Release);
            return;
        }
        self.shared.silent.store(false, Release);
        self.voice.sample_rate = rate;
        self.shared.sample_rate.store(rate.round() as u32, Relaxed);
        let target: [f64; 6] = std::array::from_fn(|i| f64::from(f32::from_bits(self.shared.targets[i].load(Relaxed))));
        let pole = (-2.0 * PI * 10.0 / rate).exp();
        let smoothing = 1.0 - (-1.0 / (0.008 * rate)).exp();
        let step = 1.0 / (0.005 * rate);
        let mut peak = [0.0f32; 2];
        let mut clipped = 0;
        for i in 0..frames {
            if self.gain_ramp == 0.0 && self.swapping.is_some() {
                if let Some(program) = self.swapping.take() {
                    self.current = program;
                    self.restart();
                    self.targets = target;
                }
            }
            for (value, wanted) in self.targets.iter_mut().zip(target) {
                *value += (wanted - *value) * smoothing;
            }
            self.gain_ramp = if audible && self.swapping.is_none() {
                (self.gain_ramp + step).min(1.0)
            } else if self.gain_ramp <= step + 1e-12 {
                0.0
            } else {
                self.gain_ramp - step
            };
            let mut frame = [0.0; 2];
            if self.current.code.len > 0 && (playing || self.gain_ramp > 0.0) {
                let raw = self.sample(rate);
                for ch in 0..2 {
                    clipped += u32::from(!raw[ch].is_finite() || raw[ch].abs() > 1.0);
                    frame[ch] = self.chain[ch].process(raw[ch], pole, self.targets[0] * self.gain_ramp);
                    peak[ch] = peak[ch].max(frame[ch].abs());
                }
            }
            for (ch, channel) in output.chunks_exact_mut(frames).enumerate() {
                channel[i] = frame[ch % 2];
            }
            self.shared.scope.push(frame);
        }
        for (meter, value) in self.shared.peak.iter().zip(peak) {
            meter.fetch_max(value.to_bits(), Relaxed);
        }
        self.shared.clipped.fetch_add(clipped, Relaxed);
        if !playing && self.gain_ramp == 0.0 {
            self.restart();
            self.shared.silent.store(true, Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math_ir::compile_audio;

    #[test]
    fn latest_publication_preserves_instructions_and_stereo_constants() {
        let bank = TripleProgramBuffer::new();
        let (mut front, mut back) = (0, 2);
        let a = compile_audio("sin(tau*f*t)", false).unwrap();
        let b = compile_audio("(t>>4, t*3+0x54)", true).unwrap();
        for _ in 0..16 {
            bank.publish(&mut back, &a, 0);
            bank.publish(&mut back, &b, 8000);
            let latest = bank.latest(&mut front).unwrap();
            assert_eq!(latest.tick_hz, 8000);
            assert_eq!(latest.code.channels, 2);
            let values = latest.code.eval(&Vars { t: 32.0, ..Default::default() });
            assert_eq!(&values[..2], &[2.0, 180.0]);
            assert_ne!(front, back);
            assert!(bank.latest(&mut front).is_none());
        }
    }

    #[test]
    fn scope_wraps_without_overwriting_unread_frames() {
        let ring = ScopeRing::new();
        let mut history = [[0.0; SCOPE_FRAMES]; 2];
        ring.push([1.0, 2.0]);
        assert_eq!(ring.drain(&mut history), 1);
        assert_eq!(history[1][SCOPE_FRAMES - 1], 2.0);
        for i in 0..=SCOPE_FRAMES {
            ring.push([i as f32, -(i as f32)]);
        }
        assert_eq!(ring.drain(&mut history), SCOPE_FRAMES);
        assert_eq!(history[0][0], 0.0);
        assert_eq!(history[1][SCOPE_FRAMES - 1], -2047.0);
        assert_eq!(ring.drain(&mut history), 0);
    }

    #[test]
    fn bytebeat_interpolates_between_integer_ticks_at_the_selected_rate() {
        let mut voice = Voice::new();
        let program = AudioProgram {
            code: compile_audio("(t,255-t)", true).unwrap(),
            tick_hz: 8_000,
        };
        let mut beat = Beat::default();
        for i in 0..18 {
            let mut vars = Vars { t: i as f64 / 48_000.0, ..Default::default() };
            let [l, r] = beat.sample(&program, &mut vars, &mut voice);
            assert!((l + r).abs() < 1e-10);
            assert!((l + 1.0 - i as f64 / 6.0 / 127.5).abs() < 1e-10);
        }
    }

    #[test]
    fn non_finite_dc_and_overload_are_contained() {
        let mut guard = SafetyChain::default();
        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(guard.process(v, 0.95, 1.0), 0.0);
            assert_eq!(guard.process(0.0, 0.95, 1.0), 0.0);
        }
        assert!((guard.process(1.0, 0.95, 0.5) - 0.5 * 1.0f32.tanh()).abs() < 1e-6);
        for _ in 0..500 { guard.process(1.0, 0.95, 1.0); }
        assert!(guard.process(1.0, 0.95, 1.0).abs() < 1e-8);
        for v in [1e300, -1e300, 1e300] {
            assert!(guard.process(v, 0.999, 1.0).abs() <= 1.0);
        }
    }

    #[test]
    fn stereo_programs_release_before_swap_and_mute_in_five_ms() {
        let (mut ui, mut synth) = SoundControl::pair(DEFAULTS);
        let mut out = [1.0; 480];
        ui.publish(&compile_audio("(1,-1)", false).unwrap(), 0);
        synth.render(48_000.0, &mut out, 240);
        assert_eq!(out, [0.0; 480]);
        ui.play(true);
        synth.render(48_000.0, &mut out, 240);
        assert!(out[0] > 0.0 && out[0] < 0.001);
        assert!(out[239] > 0.1 && out[479] < -0.1);
        ui.publish(&compile_audio("(-1,1)", false).unwrap(), 0);
        synth.render(48_000.0, &mut out, 240);
        assert!(out[0] > 0.1 && out[239] == 0.0);
        synth.render(48_000.0, &mut out, 240);
        assert!(out[239] < -0.1 && out[479] > 0.1);
        ui.mute(true);
        synth.render(48_000.0, &mut out, 240);
        assert_eq!(out[239], 0.0);
        synth.render(48_000.0, &mut out, 240);
        assert_eq!(out, [0.0; 480]);
        ui.mute(false);
        synth.render(48_000.0, &mut out, 240);
        assert!(out[239] < 0.0);
        ui.play(false);
        synth.render(48_000.0, &mut out, 240);
        assert_eq!(out[239], 0.0);
        assert!(ui.silent());
    }

    #[test]
    fn callback_reuses_voice_storage_and_never_owns_heap_programs() {
        assert!(!std::mem::needs_drop::<AudioProgram>());
        let (mut control, mut synth) = SoundControl::pair(DEFAULTS);
        let delay = synth.voice.delay.as_ptr();
        control.play(true);
        for source in ["lp(hp(noise(),50),800)", "delay(square(phase,d),5,0.2)", "pluck(f,0.99)", "sqrt(-1)"] {
            control.publish(&compile_audio(source, false).unwrap(), 0);
            let mut out = [0.0; 512];
            synth.render(44_100.0, &mut out, 512);
            assert_eq!(delay, synth.voice.delay.as_ptr());
            assert_eq!(Arc::strong_count(&control.shared), 2);
            assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
            if source == "sqrt(-1)" { assert_eq!(out[511], 0.0); }
        }
        // A global allocator hook would require unsafe code. Guard the
        // real-time functions against regressions alongside storage checks.
        let dsp = include_str!("sound_dsp.rs").split("#[cfg(test)]").next().unwrap();
        let voice = dsp.split_once("fn reset(").unwrap().1;
        let vm = include_str!("math_ir.rs").split_once("pub fn render(").unwrap().1;
        let vm = vm.split_once("impl BytecodeProgram").unwrap().0;
        for forbidden in ["Vec::", "vec![", "Box::", "String::", ".clone()", "format!(", ".lock(", "channel("] {
            assert!(!voice.contains(forbidden) && !vm.contains(forbidden), "{forbidden}");
        }
    }
}
