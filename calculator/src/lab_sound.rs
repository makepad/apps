//! Math to sound. Only an explicit Start or a piano key opens an output.
#![forbid(unsafe_code)]

use crate::math_ir::{compile_audio, BytecodeProgram};
use crate::sound_dsp::{SoundControl, DEFAULTS, SCOPE_FRAMES};
use makepad_audio_picture::{log_bands, Fft};
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.draw.CalcScope = set_type_default() do #(DrawScope2d::script_shader(vm)){
        ..mod.draw.DrawQuad
        samples: texture_2d(float)
        ground: theme.color_inset
        ink: theme.color_text
        left_color: theme.color_success
        right_color: theme.color_info
        point: fn(index: float, row: float, mid: float) -> vec2 {
            let i = clamp(index, 0.0, 511.0)
            let sample_y = self.samples.sample_nearest(vec2((i + 0.5) / 512.0, row)).x
            return vec2(i / 511.0, mid - sample_y * 0.22 * self.trace_scale) * self.rect_size
        }
        stroke: fn(p: vec2, a: vec2, b: vec2) -> float {
            let delta = b - a
            let d = p - a
            return length(d - delta * clamp(dot(delta, d) / max(dot(delta, delta), 0.0001), 0.0, 1.0))
        }
        pixel: fn() {
            let p = self.pos * self.rect_size
            let grid = vec2(10.0, 8.0)
            let lines = abs(fract(self.pos * grid + vec2(0.5, 0.5)) - vec2(0.5, 0.5)) * self.rect_size / grid
            let rule = 1.0 - smoothstep(0.0, 1.0, min(lines.x, lines.y))
            let row = step(0.5, self.pos.y)
            let center = 0.25 + 0.5 * row
            let axis = 1.0 - smoothstep(0.0, 1.2, abs(self.pos.y - center) * self.rect_size.y)
            let y = 0.125 + row * 0.25
            let i = floor(self.pos.x * 511.0)
            let a = self.point(i - 1.0, y, center)
            let b = self.point(i, y, center)
            let c = self.point(i + 1.0, y, center)
            let d = self.point(i + 2.0, y, center)
            let dist = min(self.stroke(p, b, c), min(self.stroke(p, a, b), self.stroke(p, c, d)))
            let phosphor = mix(self.left_color.xyz, self.right_color.xyz, row)
            let paper = mix(self.ground.xyz, self.ink.xyz, 0.09 * rule + 0.1 * axis)
            let alpha = max(0.35 * exp(-0.3 * dist), 1.0 - smoothstep(0.6, 1.8, dist))
            return vec4(mix(paper, phosphor, alpha), 1.0)
        }
    }

    mod.draw.CalcSpectrum = set_type_default() do #(DrawSpectrum::script_shader(vm)){
        ..mod.draw.DrawQuad
        samples: texture_2d(float)
        ground: theme.color_inset
        ink: theme.color_text
        low: theme.color_info
        high: theme.color_success
        peak: theme.color_makepad
        pixel: fn() {
            let x = self.pos.x * 96.0
            let u = (floor(x) + 0.5) / 512.0
            let level = self.samples.sample_nearest(vec2(u, 0.625)).x
            let held = self.samples.sample_nearest(vec2(u, 0.875)).x
            let y = 1.0 - self.pos.y
            let grid = abs(fract(y * 4.0 + 0.5) - 0.5) * self.rect_size.y * 0.25
            let paper = mix(self.ground.xyz, self.ink.xyz, 0.12 * (1.0 - smoothstep(0.0, 1.0, grid)))
            let fill = mix(self.low.xyz, self.high.xyz, y)
            let bar = step(y, level) * step(0.1, fract(x))
            let cap = step(0.001, held) * (1.0 - smoothstep(0.5, 1.5, abs(y - held) * self.rect_size.y))
            return vec4(mix(mix(paper, fill, bar), self.peak.xyz, cap), 1.0)
        }
    }

    mod.widgets.CalcMonitorBase = #(CalcMonitor::register_widget(vm))
    mod.widgets.CalcMonitor = set_type_default() do mod.widgets.CalcMonitorBase{
        width: Fill height: Fill{min: 250.0}
        draw_text +: {text_style: theme.font_regular{font_size: 10.0} color: theme.color_text}
        good: theme.color_success
        clip: theme.color_error
        well: theme.color_inset
    }

    let Note = CalcLabButton{
        width: Fill height: 40 padding: 0
        draw_bg +: {color: theme.color_outset}
    }
    let Sharp = Note{draw_bg +: {color: theme.color_inset_1}}
    let Controls = View{width: Fill height: 36 flow: Right align: Align{y: 0.5} spacing: 10}
    let Param = Slider{width: Fill height: 34 margin: 0 min: -4.0 max: 4.0 precision: 2}

    mod.widgets.CalcSoundBase = #(CalcSound::register_widget(vm))
    mod.widgets.CalcSound = set_type_default() do mod.widgets.CalcSoundBase{
        width: Fill height: Fill flow: Down
        ScrollYView{
            width: Fill height: Fill flow: Down spacing: 6
            View{
                width: Fill height: Fit flow: Right{wrap: true} spacing: 6 align: Align{y: 0.5}
                play_sound := CalcLabButton{text: "Start" width: 76}
                mute_sound := CalcLabButton{text: "Mute" width: 82}
                midi_sound := CalcLabButton{text: "MIDI off" width: 88}
                sound_preset := DropDown{
                    width: 160 height: 34
                    labels: ["Sine" "FM bell" "AM tremolo" "Harmonic series" "Stereo beats" "Bytebeat" "Plucked string" "Filtered saw" "Echo" "Resonant noise"]
                }
                sound_rate := DropDown{
                    width: 162 height: 34
                    labels: ["Continuous" "Bytebeat 8 kHz" "Bytebeat 11.025 kHz" "Bytebeat 22.05 kHz" "Bytebeat 44.1 kHz"]
                }
            }
            sound_input := CalcLabInput{width: Fill text: "sin(tau*f*t)"}
            sound_hint := CalcLabLabel{width: Fill height: 22 max_lines: 1 text_overflow: Ellipsis}
            Controls{
                gain := Slider{width: Fill height: 34 margin: 0 text: "Volume" min: 0.0 max: 1.0 default: 0.2}
                pitch := Slider{width: Fill height: 34 margin: 0 text: "f · Hz" min: 8.0 max: 13000.0 default: 440.0 taper: Log precision: 2}
            }
            sound_params := View{
                width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 10
                Controls{
                    sound_a := Param{text: "a" default: 1.0}
                    sound_b := Param{text: "b" default: 2.0}
                }
                Controls{
                    sound_c := Param{text: "c" default: 0.5}
                    sound_d := Param{text: "d" default: 0.25}
                }
            }
            CalcLabRow{
                height: 44
                sound_keys := View{
                    width: 608 height: 40 flow: Right align: Align{y: 0.5} spacing: 3
                    key_c := Note{text: "C4"}
                    key_cs := Sharp{text: "C♯"}
                    key_d := Note{text: "D"}
                    key_ds := Sharp{text: "D♯"}
                    key_e := Note{text: "E"}
                    key_f := Note{text: "F"}
                    key_fs := Sharp{text: "F♯"}
                    key_g := Note{text: "G"}
                    key_gs := Sharp{text: "G♯"}
                    key_a := Note{text: "A"}
                    key_as := Sharp{text: "A♯"}
                    key_b := Note{text: "B"}
                    key_c5 := Note{text: "C5"}
                }
            }
            sound_display := mod.widgets.CalcMonitor{}
        }
    }
}

const PRESETS: [(&str, usize); 10] = [
    ("sin(tau*f*t)", 0),
    ("sin(tau*f*t + a*sin(tau*b*f*t))*exp(-c*t)", 0),
    ("sin(tau*phase)*(1+c*sin(tau*b*t))/(1+abs(c))", 0),
    ("sum(k,1,12,sin(tau*k*f*t)/k)", 0),
    ("(sin(tau*f*t),sin(tau*(f+a)*t))", 0),
    ("(t*(t>>5|t>>8))>>(t>>16)", 1),
    ("pluck(f,0.995)", 0),
    ("lp(saw(phase),f*(1+abs(b)))", 0),
    ("delay(tri(phase)*exp(-12*fract(t)),220,c)", 0),
    ("bp(noise(),f,1+abs(a))", 0),
];

const RATES: [u32; 5] = [0, 8000, 11025, 22050, 44100];
const FFT_SIZE: usize = 1024;
const BANDS: usize = 96;
const TRACE: usize = 512;

#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawScope2d {
    #[deref] draw_super: DrawQuad,
    #[live] ground: Vec4f,
    #[live] ink: Vec4f,
    #[live] left_color: Vec4f,
    #[live] right_color: Vec4f,
    #[live(1.0)] trace_scale: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawSpectrum {
    #[deref] draw_super: DrawQuad,
    #[live] ground: Vec4f,
    #[live] ink: Vec4f,
    #[live] low: Vec4f,
    #[live] high: Vec4f,
    #[live] peak: Vec4f,
}

struct Analysis {
    fft: Fft,
    history: [[f32; SCOPE_FRAMES]; 2],
    level: [f32; BANDS],
    peak: [f32; BANDS],
    hold: [f64; BANDS],
    at: f64,
    pending: usize,
    meters: [f32; 2],
    clipped_until: f64,
    rate: f32,
    peak_hz: f32,
    preview: bool,
}

impl Analysis {
    fn new() -> Self {
        Self {
            fft: Fft::new(FFT_SIZE),
            history: [[0.0; SCOPE_FRAMES]; 2],
            level: [0.0; BANDS],
            peak: [0.0; BANDS],
            hold: [0.0; BANDS],
            at: 0.0,
            pending: 0,
            meters: [0.0; 2],
            clipped_until: 0.0,
            rate: 48_000.0,
            peak_hz: 0.0,
            preview: true,
        }
    }

    fn frequency_range(&self) -> (f32, f32) {
        ((self.rate / FFT_SIZE as f32 * 0.5).max(20.0), (self.rate * 0.5).min(20_000.0))
    }

    fn spectrum(&mut self, now: f64) {
        // Max across channels keeps a stereo pair in antiphase visible.
        let mut bins = [-120.0f32; FFT_SIZE / 2];
        let mut channel = [0.0; FFT_SIZE / 2];
        for samples in &self.history {
            self.fft.magnitudes_db(samples, &mut channel);
            for (dst, &src) in bins.iter_mut().zip(&channel) {
                *dst = dst.max(src);
            }
        }
        let mut strongest = 1;
        for i in 2..bins.len() {
            if bins[i] > bins[strongest] {
                strongest = i;
            }
        }
        self.peak_hz = if bins[strongest] > -80.0 {
            // The adjacent Hann lobes reveal the fraction of a bin. Use
            // linear amplitude ratios so a tone between bins reads in Hz.
            let mut offset = 0.0;
            if strongest + 1 < bins.len() {
                let ratio = |i: usize| 10.0f32.powf((bins[i] - bins[strongest]) * 0.05);
                let (left,right) = (ratio(strongest-1), ratio(strongest+1));
                offset = (2.0*(right-left)/(2.0+left+right)).clamp(-0.5,0.5);
                if offset.abs() < 0.0001 { offset = 0.0; }
            }
            self.rate * (strongest as f32 + offset) / FFT_SIZE as f32
        } else {
            0.0
        };
        let (low, high) = self.frequency_range();
        log_bands(&bins, self.rate, low, high, &mut self.level);
        for i in 0..BANDS {
            let level = (1.0 + self.level[i] / 80.0).clamp(0.0, 1.0);
            self.level[i] = level;
            if self.preview || level >= self.peak[i] {
                self.peak[i] = level;
                self.hold[i] = now + 0.4;
            }
        }
        self.at = now;
    }

    fn refresh(&mut self, control: &mut SoundControl, now: f64, preview: bool) -> bool {
        // Audio can arrive in blocks longer than a display frame. Advance
        // the trigger window on the display clock and transform each block once.
        let count = control.read_scope(&mut self.history);
        let dt = (now - self.at).max(0.0);
        let advance = (dt * self.rate as f64).round() as usize;
        self.pending = if preview || self.preview {
            0
        } else {
            (self.pending + count).saturating_sub(advance).min(TRACE)
        };
        if count == 0 {
            if self.preview || preview { return false; }
            self.release(now, dt as f32);
            return true;
        }
        let (rate, peaks, clipped) = control.meters();
        self.rate = rate;
        if self.preview || preview {
            self.meters = peaks;
        } else {
            self.release(now, dt as f32);
            for (meter, peak) in self.meters.iter_mut().zip(peaks) { *meter = meter.max(peak); }
        }
        self.preview = preview;
        if clipped {
            self.clipped_until = now + 0.5;
        } else if preview {
            self.clipped_until = 0.0;
        }
        self.spectrum(now);
        true
    }

    fn release(&mut self, now: f64, dt: f32) {
        let decay = (-dt / 0.3).exp();
        for meter in &mut self.meters { *meter *= decay; }
        for i in 0..BANDS {
            if now > self.hold[i] {
                self.peak[i] = (self.peak[i] - dt * 0.6).max(self.level[i]);
            }
        }
        self.at = now;
    }

    fn trace(&self, dst: &mut [f32]) {
        let left = &self.history[0];
        let latest = SCOPE_FRAMES - TRACE - self.pending;
        let start = (1..=latest).rev()
            .find(|&i| left[i - 1] <= 0.0 && left[i] > 0.0)
            .unwrap_or(latest);
        for ch in 0..2 {
            dst[ch * TRACE..(ch + 1) * TRACE].copy_from_slice(&self.history[ch][start..start + TRACE]);
        }
        dst[TRACE * 2..TRACE * 2 + BANDS].copy_from_slice(&self.level);
        dst[TRACE * 3..TRACE * 3 + BANDS].copy_from_slice(&self.peak);
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct CalcMonitor {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[visible] #[live(true)] visible: bool,
    #[rust] area: Area,
    #[redraw] #[live] draw_scope: DrawScope2d,
    #[live] draw_spectrum: DrawSpectrum,
    #[live] draw_text: DrawText,
    #[live] draw_bar: DrawColor,
    #[live] good: Vec4f,
    #[live] clip: Vec4f,
    #[live] well: Vec4f,
    #[rust] samples: Option<Texture>,
    #[rust] analysis: Option<Box<Analysis>>,
}

impl Widget for CalcMonitor {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle_with_area(&mut self.area, walk);
        if rect.size.x < 140.0 || rect.size.y < 130.0 {
            return DrawStep::done();
        }
        let state = self.analysis.get_or_insert_with(|| Box::new(Analysis::new()));
        let texture = self.samples.get_or_insert_with(|| Texture::new_with_format(cx.cx, TextureFormat::VecRf32 {
            width: TRACE, height: 4, data: Some(vec![0.0; TRACE * 4]), updated: TextureUpdated::Full,
        }));
        let mut data = texture.take_vec_f32(cx.cx);
        data.resize(TRACE * 4, 0.0);
        state.trace(&mut data);
        texture.put_back_vec_f32(cx.cx, data, None);
        let h = (rect.size.y - 72.0) * 0.5;
        let width = rect.size.x - 42.0;
        let scope = Rect { pos: rect.pos + dvec2(32.0, 24.0), size: dvec2(width, h) };
        let spectrum = Rect { pos: scope.pos + dvec2(0.0, h + 26.0), size: scope.size };
        // Both traces share a vertical range. The VU meters and spectrum
        // always measure the signal at its actual output level.
        let amplitude = state.history.iter().flatten().fold(0.02f32, |max, sample| max.max(sample.abs()));
        self.draw_scope.trace_scale = amplitude.recip();
        self.draw_scope.draw_vars.set_texture(0, texture);
        self.draw_scope.draw_abs(cx, scope);
        self.draw_spectrum.draw_vars.set_texture(0, texture);
        self.draw_spectrum.draw_abs(cx, spectrum);

        let title = if state.preview { "Silent preview" } else { "Oscilloscope" };
        self.draw_text.draw_abs(cx, rect.pos, title);
        if rect.size.x > 480.0 {
            let ms = TRACE as f32 * 1000.0 / state.rate;
            self.draw_text.draw_abs(cx, rect.pos + dvec2(116.0, 0.0), &format!("{ms:.2} ms · ±{amplitude:.2}"));
        }
        let meter_width = (rect.size.x - 184.0).clamp(0.0, 150.0);
        if meter_width > 8.0 {
            let pos = rect.pos + dvec2(rect.size.x - meter_width - 58.0, 2.0);
            for (i, peak) in state.meters.iter().enumerate() {
                let origin = pos + dvec2(0.0, i as f64 * 8.0);
                self.draw_bar.color = self.well;
                self.draw_bar.draw_abs(cx, Rect { pos: origin, size: dvec2(meter_width, 5.0) });
                self.draw_bar.color = self.good;
                self.draw_bar.draw_abs(cx, Rect { pos: origin, size: dvec2(meter_width * *peak as f64, 5.0) });
            }
            if state.clipped_until > state.at {
                let normal = self.draw_text.color;
                self.draw_text.color = self.clip;
                self.draw_text.draw_abs(cx, pos + dvec2(meter_width + 9.0, -2.0), "LIMIT");
                self.draw_text.color = normal;
            }
        }
        for (i, label) in ["L", "R"].iter().enumerate() {
            self.draw_text.draw_abs(cx, scope.pos + dvec2(-24.0, h * (0.25 + 0.5 * i as f64) - 7.0), label);
        }
        self.draw_text.draw_abs(cx, spectrum.pos + dvec2(-32.0, -21.0), "Spectrum · dB");
        if rect.size.x > 260.0 && state.peak_hz > 0.0 {
            self.draw_text.draw_abs(cx, spectrum.pos + dvec2(84.0, -21.0), &format!("Peak {:.1} Hz", state.peak_hz));
        }
        for (i, label) in ["0", "−20", "−40", "−60", "−80"].iter().enumerate() {
            let offset = (h - 12.0) * i as f64 / 4.0;
            self.draw_text.draw_abs(cx, spectrum.pos + dvec2(-31.0, offset), label);
        }
        let (low, high) = state.frequency_range();
        for (hz, label) in [(50.0, "50"), (100.0, "100"), (200.0, "200"), (500.0, "500"), (1000.0, "1k"), (2000.0, "2k"), (5000.0, "5k"), (10000.0, "10k")] {
            if width < 380.0 && !matches!(label, "50" | "200" | "1k" | "5k") { continue; }
            if hz < low || hz >= high { continue; }
            let x = width * ((hz / low).ln() / (high / low).ln()) as f64;
            self.draw_text.draw_abs(cx, spectrum.pos + dvec2(x - 7.0, h + 4.0), label);
        }
        DrawStep::done()
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct CalcSound {
    #[deref] view: View,
    #[rust] initialized: bool,
    #[rust] last_width: f64,
    #[rust] program: Option<BytecodeProgram>,
    #[rust] tick_hz: u32,
    #[rust(DEFAULTS)] targets: [f32; 6],
    #[rust] control: Option<SoundControl>,
    #[rust] next_frame: NextFrame,
    #[rust] preview_timer: Timer,
    #[rust] close_timer: Timer,
    #[rust] outputs: Vec<AudioDeviceId>,
    #[rust] midi: Option<MidiInput>,
    #[rust] playing: bool,
    #[rust] muted: bool,
}

impl CalcSound {
    fn hint(&self, cx: &mut Cx) {
        let Some(program) = &self.program else { return };
        let text = if self.playing && self.outputs.is_empty() {
            "Waiting for an audio output"
        } else if self.tick_hz != 0 {
            "Bytebeat   ·   t is the tick number   ·   8-bit output"
        } else if program.channels == 2 {
            "Stereo   ·   (left, right)   ·   t in seconds   ·   f in Hz"
        } else {
            "Mono   ·   t in seconds   ·   f in Hz   ·   phase in cycles"
        };
        self.view.label(cx, ids!(sound_hint)).set_text(cx, text);
    }

    pub(crate) fn load_silent(&mut self, cx: &mut Cx, source: &str, bytebeat: bool) {
        self.stop(cx);
        self.view.drop_down(cx, ids!(sound_rate)).set_selected_item(cx, usize::from(bytebeat));
        self.view.text_input(cx, ids!(sound_input)).set_text(cx, source);
        self.compile(cx);
    }

    fn compile(&mut self, cx: &mut Cx) {
        let input = self.view.text_input(cx, ids!(sound_input)).text();
        self.tick_hz = RATES[self.view.drop_down(cx, ids!(sound_rate)).selected_item()];
        match compile_audio(&input, self.tick_hz != 0) {
            Ok(code) => {
                self.program = Some(code);
                if self.playing {
                    if let Some(control) = &mut self.control {
                        control.publish(&code, self.tick_hz);
                    }
                } else {
                    self.schedule_preview(cx);
                }
                self.hint(cx);
            }
            Err(error) => {
                self.program = None;
                self.view.label(cx, ids!(sound_hint)).set_text(cx, &error.to_string());
            }
        }
    }

    fn schedule_preview(&mut self, cx: &mut Cx) {
        if self.playing { return; }
        cx.stop_timer(self.preview_timer);
        self.preview_timer = cx.start_timeout(0.12);
    }

    // One finite offline window after the controls settle. No playback
    // device, MIDI port or callback is opened while editing a stopped patch.
    fn preview(&mut self, cx: &mut Cx) {
        let Some(code) = &self.program else { return };
        let (mut control, mut voice) = SoundControl::pair(self.targets);
        control.publish(code, self.tick_hz);
        control.play(true);
        let mut samples = [0.0; SCOPE_FRAMES * 2];
        voice.render(48_000.0, &mut samples, SCOPE_FRAMES);
        self.refresh_display(cx, &mut control, true);
    }

    fn refresh_display(&self, cx: &mut Cx, control: &mut SoundControl, preview: bool) {
        let display = self.view.widget(cx, ids!(sound_display));
        let Some(mut monitor) = display.borrow_mut::<CalcMonitor>() else { return };
        let analysis = monitor.analysis.get_or_insert_with(|| Box::new(Analysis::new()));
        if analysis.refresh(control, cx.seconds_since_app_start(), preview) {
            monitor.area.redraw(cx);
        }
    }

    fn start(&mut self, cx: &mut Cx) {
        let Some(code) = self.program.as_ref() else { return };
        if self.control.as_ref().is_none_or(|control| !control.connected()) {
            let (control, mut synth) = SoundControl::pair(self.targets);
            self.control = Some(control);
            cx.audio_output(0, move |info, output| {
                let frames = output.frame_count();
                synth.render(info.sample_rate, &mut output.data, frames);
            });
        }
        let Some(control) = &mut self.control else { return };
        control.publish(code, self.tick_hz);
        control.mute(self.muted);
        control.play(true);
        if !self.playing {
            self.playing = true;
            if !self.outputs.is_empty() { cx.use_audio_outputs(&self.outputs); }
            self.next_frame = cx.new_next_frame();
            self.view.button(cx, ids!(play_sound)).set_text(cx, "Stop");
            self.hint(cx);
        }
    }

    fn stop_playback(&mut self, cx: &mut Cx) {
        if !self.playing { return; }
        self.playing = false;
        if let Some(control) = &self.control {
            control.play(false);
            // Give the callback time to finish the 5 ms release envelope.
            cx.stop_timer(self.close_timer);
            self.close_timer = cx.start_timeout(0.05);
        }
        self.view.button(cx, ids!(play_sound)).set_text(cx, "Start");
        self.hint(cx);
        self.schedule_preview(cx);
    }

    pub fn stop(&mut self, cx: &mut Cx) {
        self.stop_playback(cx);
        self.initialized = false;
        cx.stop_timer(self.preview_timer);
        self.preview_timer = Timer::empty();
        if self.midi.take().is_some() {
            cx.use_midi_inputs(&[]);
            self.view.button(cx, ids!(midi_sound)).set_text(cx, "MIDI off");
        }
    }

    fn note(&mut self, cx: &mut Cx, number: u8, play: bool) {
        let frequency = 440.0 * 2.0f64.powf((f64::from(number) - 69.0) / 12.0);
        self.view.slider(cx, ids!(pitch)).set_value(cx, frequency);
        self.targets[1] = frequency as f32;
        if let Some(control) = &self.control {
            control.target(1, self.targets[1]);
        }
        if play || self.playing { self.start(cx); } else { self.schedule_preview(cx); }
    }

    fn actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let rate = self.view.drop_down(cx, ids!(sound_rate));
        let input = self.view.text_input(cx, ids!(sound_input));
        if let Some(index) = self.view.drop_down(cx, ids!(sound_preset)).selected(actions) {
            let (source, mode) = PRESETS[index];
            rate.set_selected_item(cx, mode);
            input.set_text(cx, source);
            self.compile(cx);
        } else if input.changed(actions).is_some() || rate.selected(actions).is_some() {
            self.compile(cx);
        }
        if self.view.button(cx, ids!(play_sound)).clicked(actions) {
            if self.playing { self.stop_playback(cx); } else { self.start(cx); }
        }
        let mute = self.view.button(cx, ids!(mute_sound));
        if mute.clicked(actions) {
            self.muted = !self.muted;
            if let Some(control) = &self.control { control.mute(self.muted); }
            mute.set_text(cx, if self.muted { "Unmute" } else { "Mute" });
        }
        let midi = self.view.button(cx, ids!(midi_sound));
        if midi.clicked(actions) {
            if self.midi.take().is_some() {
                cx.use_midi_inputs(&[]);
                midi.set_text(cx, "MIDI off");
            } else {
                self.midi = Some(cx.midi_input());
                midi.set_text(cx, "MIDI on");
            }
        }
        for (index, id) in [ids!(gain), ids!(pitch), ids!(sound_a), ids!(sound_b), ids!(sound_c), ids!(sound_d)].into_iter().enumerate() {
            if let Some(value) = self.view.slider(cx, id).slided(actions).filter(|v| v.is_finite()) {
                self.targets[index] = value as f32;
                if let Some(control) = &self.control { control.target(index, value as f32); }
                self.schedule_preview(cx);
            }
        }
        for (offset, id) in [
            ids!(key_c), ids!(key_cs), ids!(key_d), ids!(key_ds), ids!(key_e), ids!(key_f), ids!(key_fs),
            ids!(key_g), ids!(key_gs), ids!(key_a), ids!(key_as), ids!(key_b), ids!(key_c5),
        ].into_iter().enumerate() {
            if self.view.button(cx, id).clicked(actions) {
                self.note(cx, 60 + offset as u8, true);
            }
        }
    }
}

impl Widget for CalcSound {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if let Event::AudioDevices(devices) = event {
            self.outputs = devices.default_output();
            if self.playing && self.control.as_ref().is_some_and(SoundControl::connected) {
                cx.use_audio_outputs(&self.outputs);
                self.hint(cx);
            }
        }
        if self.close_timer.is_event(event).is_some() {
            self.close_timer = Timer::empty();
            if !self.playing && self.control.as_ref().is_some_and(|c| c.connected() && c.silent()) {
                cx.use_audio_outputs(&[]);
            }
        }
        if !self.view.visible { return; }
        self.view.handle_event(cx, event, scope);
        if self.next_frame.is_event(event).is_some() && self.playing {
            if let Some(mut control) = self.control.take() {
                let connected = control.connected();
                self.refresh_display(cx, &mut control, false);
                self.control = Some(control);
                if !connected {
                    self.stop_playback(cx);
                    return;
                }
            }
            self.next_frame = cx.new_next_frame();
        }
        if self.preview_timer.is_event(event).is_some() {
            self.preview_timer = Timer::empty();
            if !self.playing { self.preview(cx); }
        }
        if let Some(midi) = &mut self.midi {
            if let Event::MidiPorts(ports) = event {
                cx.use_midi_inputs(&ports.all_inputs());
            }
            let mut pitch = None;
            while let Some((_, data)) = midi.receive() {
                if let Some(note) = data.decode().on_note().filter(|n| n.is_on) {
                    pitch = Some(note.note_number);
                }
            }
            if let Some(number) = pitch { self.note(cx, number, false); }
        }
        if let Event::Actions(actions) = event { self.actions(cx, actions); }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.view.visible { return DrawStep::done(); }
        let width = cx.turtle().inner_rect().size.x;
        if self.last_width != width {
            self.last_width = width;
            if let Some(mut params) = self.view.view(cx, ids!(sound_params)).borrow_mut() {
                params.layout.flow = if width < 580.0 { Flow::Down } else { Flow::right() };
            }
            if let Some(mut keys) = self.view.view(cx, ids!(sound_keys)).borrow_mut() {
                keys.walk.width = Size::Fixed(width.max(608.0));
            }
        }
        if !self.initialized {
            self.initialized = true;
            self.compile(cx);
        }
        self.view.draw_walk(cx, scope, walk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_analyzer_shaders_compile_and_editing_stays_silent() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let mut lab = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::script_mod(vm);
            for shader in ["mod.draw.CalcScope{}", "mod.draw.CalcSpectrum{}"] {
                crate::lab_shader::check_shader(vm, shader).unwrap();
            }
            let lab = CalcSound::script_new_with_default(vm);
            assert!(vm.take_errors().is_empty());
            lab
        });
        lab.compile(&mut cx);
        assert!(lab.program.is_some());
        lab.preview(&mut cx);
        assert!(lab.control.is_none() && !lab.playing);
        lab.view.text_input(&cx, ids!(sound_input)).set_text(&mut cx, "sin(");
        lab.compile(&mut cx);
        assert!(lab.program.is_none());
        assert!(lab.control.is_none() && !lab.playing);
    }

    #[test]
    fn every_preset_compiles_and_produces_a_finite_signal() {
        for (src, rate) in PRESETS {
            let code = compile_audio(src, rate != 0).unwrap();
            let (mut ui, mut voice) = SoundControl::pair(DEFAULTS);
            ui.publish(&code, RATES[rate]);
            ui.play(true);
            let mut out = [0.0; 1024];
            voice.render(48_000.0, &mut out, 1024);
            assert!(out.iter().all(|value| value.is_finite() && value.abs() <= 1.0), "{src}");
            assert!(out.iter().any(|value| value.abs() > 0.001), "{src}");
        }
    }

    #[test]
    fn monitor_advances_between_audio_blocks_without_recomputing_the_fft() {
        let (mut ui, mut voice) = SoundControl::pair(DEFAULTS);
        ui.publish(&compile_audio("sin(tau*f*t)", false).unwrap(), 0);
        ui.play(true);
        let mut block = [0.0; 512];
        let mut state = Analysis::new();
        for now in [0.0, 0.006] {
            voice.render(48_000., &mut block, 512);
            assert!(state.refresh(&mut ui, now, false));
        }
        assert_eq!(state.pending, 224);
        let peak = state.meters[0];
        let spectrum = state.level;
        assert!(state.refresh(&mut ui, 0.010, false));
        assert_eq!(state.pending, 32);
        assert_eq!(state.level, spectrum);
        assert!(state.meters[0] < peak && state.meters[0] > 0.);
    }

    #[test]
    fn spectrum_interpolates_the_pitch_between_bins() {
        let mut state = Analysis::new();
        for frequency in [220.0,440.0,880.0] {
            for (i,s) in state.history[0].iter_mut().enumerate() {
                *s = (std::f32::consts::TAU * frequency * i as f32 / state.rate).sin();
            }
            state.spectrum(0.1);
            assert!((state.peak_hz-frequency).abs() < 0.1, "{}",state.peak_hz);
        }
    }

    #[test]
    fn triggered_trace_and_fft_find_the_rendered_tone_even_in_antiphase() {
        let mut targets = DEFAULTS;
        targets[1] = 750.0;
        let (mut ui, mut voice) = SoundControl::pair(targets);
        ui.publish(&compile_audio("(sin(tau*f*t),-sin(tau*f*t))", false).unwrap(), 0);
        ui.play(true);
        let mut samples = [0.0; SCOPE_FRAMES * 2];
        voice.render(48_000.0, &mut samples, SCOPE_FRAMES);
        let mut state = Analysis::new();
        assert!(state.refresh(&mut ui, 0.05, false));
        assert_eq!(state.peak_hz, 750.0);
        assert!(state.level.iter().any(|level| *level > 0.7));
        let mut texels = [0.0; TRACE * 4];
        state.trace(&mut texels);
        assert!(texels[0] > 0.0 && texels[0] < 0.025 && texels[1] > texels[0]);
        assert!((texels[TRACE] + texels[0]).abs() < 1e-6);
    }
}
