//! The drawn parts of the USB audio view: the list of streams and front sound cards, and the
//! meters, waveforms and spectra of the chosen streams. Each reads its state from the panel.
#![forbid(unsafe_code)]
use crate::{
    app_actions::is_tap,
    usb_audio::{Key, Picture, Reading, LANES, SPECTRUM_ROWS, WAVE_ROWS},
    usb_audio_meter::{Level, Tone, COLUMNS, FLOOR_DB, LOWEST_HZ, WAVE_COLUMNS},
    usb_audio_panel::{stream_name, stream_way, AudioView, Graph},
    usb_decode::Kind,
    usb_gadget_panel::Panel,
    usb_passthrough_widgets::{size, skin, write, DrawUsbPlate},
    usb_strip::{mix, Skin},
    Instrument,
};
use makepad_os_dwc3_gadget::audio_monitor::AudioDevice;
use makepad_widgets::*;
use std::fmt::Write;

script_mod! {
    use mod.prelude.widgets_internal.*
    set_type_default() do #(DrawAudioWave::script_shader(vm)){
        ..mod.draw.DrawQuad
        waves: texture_2d(float)
        // Rows of lows and highs, a pair for each trace.
        low: fn(x: float) -> float {return self.waves.sample_nearest(vec2(x, (self.row * 2.0 + 0.5) / 16.0)).x}
        high: fn(x: float) -> float {return self.waves.sample_nearest(vec2(x, (self.row * 2.0 + 1.5) / 16.0)).x}
        pixel: fn(){
            // Columns can be narrower than a pixel: take both it covers.
            let next = min(self.pos.x + 0.6 / self.rect_size.x, 0.9999)
            let low = min(self.low(self.pos.x), self.low(next)) / self.scale
            let high = max(self.high(self.pos.x), self.high(next)) / self.scale
            let y = (1.0 - 2.0 * self.pos.y) * 1.04
            let away = max(low - y, y - high) * self.rect_size.y / 2.08
            let a = (1.0 - smoothstep(0.4, 1.3, away)) * step(low, high) * self.ink.w
            return vec4(self.ink.rgb * a, a)
        }
    }
    set_type_default() do #(DrawAudioSpectrum::script_shader(vm)){
        ..mod.draw.DrawQuad
        spectra: texture_2d(float)
        // 0 at -120 dBFS and 1 at full scale, with lines between the columns.
        level: fn(x: float, row: float) -> float {
            let at = clamp(x * 384.0 - 0.5, 0.0, 383.0)
            let y = (row + 0.5) / 16.0
            let a = self.spectra.sample_nearest(vec2((floor(at) + 0.5) / 384.0, y)).x
            let b = self.spectra.sample_nearest(vec2((min(floor(at) + 1.0, 383.0) + 0.5) / 384.0, y)).x
            return clamp(mix(a, b, fract(at)) / 120.0 + 1.0, 0.0, 1.0)
        }
        line: fn(row: float) -> float {
            let dx = 0.5 / self.rect_size.x
            let v = self.level(self.pos.x, row)
            let left = self.level(self.pos.x - dx, row)
            let right = self.level(self.pos.x + dx, row)
            let slope = (right - left) * self.rect_size.y
            let y = 1.0 - self.pos.y
            let away = abs(y - v) * self.rect_size.y / sqrt(1.0 + slope * slope)
            // A steep line ends at its peak.
            let over = (y - max(v, max(left, right))) * self.rect_size.y
            return (1.0 - smoothstep(0.4, 1.4, max(away, over))) * step(0.004, v)
        }
        pixel: fn(){
            let v = self.level(self.pos.x, self.row)
            let under = step(1.0 - self.pos.y, v) * self.fill * (0.3 + 0.7 * (1.0 - self.pos.y))
            let held = self.line(self.row + 2.0) * 0.4
            let a = max(max(self.line(self.row), held), under) * self.ink.w
            return vec4(self.ink.rgb * a, a)
        }
    }
    let ramp = fn(v: float, c0: vec4, c1: vec4, c2: vec4, c3: vec4, c4: vec4) -> vec4 {
        let low = mix(c0, c1, clamp(v * 4.0, 0.0, 1.0))
        let mid = mix(low, c2, clamp(v * 4.0 - 1.0, 0.0, 1.0))
        let high = mix(mid, c3, clamp(v * 4.0 - 2.0, 0.0, 1.0))
        return mix(high, c4, clamp(v * 4.0 - 3.0, 0.0, 1.0))
    }
    set_type_default() do #(DrawAudioFall::script_shader(vm)){
        ..mod.draw.DrawQuad
        history: texture_2d(float)
        pixel: fn(){
            // The newest row is at the top.
            let row = fract((self.next - 0.5 - floor(self.pos.y * 256.0)) / 256.0 + 1.0)
            let v = clamp(self.history.sample_nearest(vec2(self.pos.x, row)).x / 110.0 + 1.0, 0.0, 1.0)
            return vec4(ramp(v, self.c0, self.c1, self.c2, self.c3, self.c4).rgb, 1.0)
        }
    }
    set_type_default() do #(DrawAudioRidge::script_shader(vm)){
        ..mod.draw.DrawQuad
        history: texture_2d(float)
        level: fn(x: float) -> float {
            let at = clamp(x * 384.0 - 0.5, 0.0, 383.0)
            let a = self.history.sample_nearest(vec2((floor(at) + 0.5) / 384.0, self.row)).x
            let b = self.history.sample_nearest(vec2((min(floor(at) + 1.0, 383.0) + 0.5) / 384.0, self.row)).x
            return clamp(mix(a, b, fract(at)) / 110.0 + 1.0, 0.0, 1.0)
        }
        pixel: fn(){
            let v = self.level(self.pos.x)
            let left = self.level(self.pos.x - 0.5 / self.rect_size.x)
            let right = self.level(self.pos.x + 0.5 / self.rect_size.x)
            let slope = (right - left) * self.rect_size.y
            let away = (1.0 - self.pos.y - v) * self.rect_size.y / sqrt(1.0 + slope * slope)
            let over = (1.0 - self.pos.y - max(v, max(left, right))) * self.rect_size.y
            let line = (1.0 - smoothstep(0.4, 1.4, max(abs(away), over))) * self.ink.w
            // The page's colour under the line hides the ridges behind.
            let body = step(away, 0.0)
            let color = ramp(v * 0.8 + 0.2, self.c0, self.c1, self.c2, self.c3, self.c4).rgb
            let face = mix(self.ink.rgb, color, 0.12)
            let a = max(body, line)
            return vec4(mix(face, color, line) * a, a)
        }
    }
    mod.widgets.UsbAudioList = set_type_default() do #(UsbAudioList::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_regular{font_size: 10}}
        draw_bold +: {text_style: theme.font_bold{font_size: 11}}
    }
    mod.widgets.UsbAudioPlot = set_type_default() do #(UsbAudioPlot::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_regular{font_size: 10}}
        draw_bold +: {text_style: theme.font_bold{font_size: 11}}
        digits +: {text_style: theme.font_code{font_size: 9}}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawAudioWave {
    #[deref] draw_super: DrawQuad,
    #[live] ink: Vec4f,
    #[live] row: f32,
    #[live] scale: f32,
}
#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawAudioSpectrum {
    #[deref] draw_super: DrawQuad,
    #[live] ink: Vec4f,
    #[live] row: f32,
    #[live] fill: f32,
}
#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawAudioFall {
    #[deref] draw_super: DrawQuad,
    #[live] c0: Vec4f,
    #[live] c1: Vec4f,
    #[live] c2: Vec4f,
    #[live] c3: Vec4f,
    #[live] c4: Vec4f,
    #[live] next: f32,
}
#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawAudioRidge {
    #[deref] draw_super: DrawQuad,
    #[live] c0: Vec4f,
    #[live] c1: Vec4f,
    #[live] c2: Vec4f,
    #[live] c3: Vec4f,
    #[live] c4: Vec4f,
    /// The page, and how strong the line is.
    #[live] ink: Vec4f,
    #[live] row: f32,
}

/// The inks of a lane's left and right channel.
fn lane_inks(skin: &Skin, lane: usize) -> [Vec4f; 2] {
    const DARK: [[u32; 2]; LANES] = [[0x5be0ffff, 0x7f9dffff], [0xffc766ff, 0xff8f6aff], [0x9be58aff, 0x45cfa8ff], [0xff9ad0ff, 0xc99affff]];
    const LIGHT: [[u32; 2]; LANES] = [[0x006a86ff, 0x2a49b0ff], [0x8a5200ff, 0xa63a14ff], [0x2c7024ff, 0x006a58ff], [0xa0246aff, 0x6b35b5ff]];
    (if skin.light { LIGHT } else { DARK })[lane].map(Vec4f::from_u32)
}
fn faded(c: Vec4f, w: f32) -> Vec4f {
    vec4(c.x, c.y, c.z, w)
}
fn khz(text: &mut String, rate: u32) {
    let _ = write!(text, "{} kHz", f64::from(rate) / 1000.);
}

// ---- the streams and the sound cards ----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Stream(Key),
    Device(u32),
}
#[derive(Script, ScriptHook, Widget)]
pub struct UsbAudioList {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[area] #[rust] area: Area,
    #[redraw] #[live] draw_plate: DrawUsbPlate,
    #[live] draw_text: DrawText,
    #[live] draw_bold: DrawText,
    #[rust] offset: f64,
    #[rust] drag_from: Option<(f64, f64)>,
    #[rust] targets: Vec<(Rect, Target)>,
    #[rust] text: String,
}
impl UsbAudioList {
    const ROW: f64 = 48.;
    fn target_at(&self, at: Vec2d) -> Option<Target> {
        self.targets.iter().find(|t| t.0.contains(at)).map(|t| t.1)
    }
    /// A row's face with its two lines; the room at the right is for its button.
    fn row(&mut self, cx: &mut Cx2d, r: Rect, skin: &Skin, edge: Vec4f, name: &str, room: f64) {
        self.draw_plate.put(cx, r.pos.x, r.pos.y, r.size.x, r.size.y, 7., skin.card, edge);
        write(cx, &mut self.draw_bold, r.pos.x + 26., r.pos.y + 13., room, skin.text, name);
        write(cx, &mut self.draw_text, r.pos.x + 26., r.pos.y + 30., room, skin.dim, &self.text);
    }
    fn button(&mut self, cx: &mut Cx2d, r: Rect, skin: &Skin, on: bool, text: &str) {
        let (face, ink) = if on { (skin.accent, skin.on_ink()) } else { (mix(skin.card, skin.accent, 0.18), skin.text) };
        self.draw_plate.put(cx, r.pos.x, r.pos.y, r.size.x, r.size.y, 6., face, skin.accent);
        let w = size(cx, &self.draw_text, text).x;
        write(cx, &mut self.draw_text, r.pos.x + (r.size.x - w) * 0.5, r.pos.y + r.size.y * 0.5, r.size.x, ink, text);
    }
    fn draw_rows(&mut self, cx: &mut Cx2d, area: Rect, skin: &Skin, audio: &AudioView, picture: &Picture) {
        const BUTTON: f64 = 76.;
        let (streams, devices) = (picture.streams(), picture.devices());
        let rows = streams.len() + devices.len();
        self.offset = self.offset.clamp(0., (rows as f64 * Self::ROW - area.size.y).max(0.));
        for n in 0..rows {
            let r = Rect { pos: dvec2(area.pos.x, area.pos.y + n as f64 * Self::ROW - self.offset), size: dvec2(area.size.x, Self::ROW - 5.) };
            if r.pos.y + r.size.y < area.pos.y || r.pos.y > area.pos.y + area.size.y {
                continue;
            }
            let button = Rect { pos: dvec2(r.pos.x + r.size.x - BUTTON - 6., r.pos.y + 5.), size: dvec2(BUTTON, r.size.y - 10.) };
            let room = r.size.x - BUTTON - 40.;
            self.text.clear();
            if let Some(info) = streams.get(n) {
                let (key, f) = (Key::of(info), &info.format);
                let lane = audio.lane_of(key);
                let _ = write!(self.text, "{} · ", stream_way(info.source));
                khz(&mut self.text, f.sample_rate);
                let _ = write!(self.text, " {}-bit {} ch", f.bit_depth, f.channels);
                let focused = lane == Some(audio.setup.focus);
                self.row(cx, r, skin, if focused { skin.accent } else { skin.edge }, stream_name(info, devices), room);
                let [left, right] = lane.map_or([skin.card; 2], |lane| lane_inks(skin, lane));
                let edges = lane.map_or([skin.dim; 2], |_| [left, right]);
                self.draw_plate.put(cx, r.pos.x + 9., r.pos.y + 9., 9., 12., 2., left, edges[0]);
                self.draw_plate.put(cx, r.pos.x + 9., r.pos.y + 23., 9., 12., 2., right, edges[1]);
                self.button(cx, button, skin, focused, match lane { None => "Show", Some(_) if focused => "Hide", Some(_) => "Focus" });
                self.targets.push((r, Target::Stream(key)));
            } else if let Some(d) = devices.get(n - streams.len()) {
                self.describe(d);
                self.row(cx, r, skin, skin.edge, if d.name().is_empty() { "USB sound card" } else { d.name() }, room);
                // A plug: sound cards are things, streams are signals.
                let ink = if d.capturing { skin.accent } else { skin.dim };
                self.draw_plate.put(cx, r.pos.x + 8., r.pos.y + 14., 11., 15., 5., skin.card, ink);
                self.draw_plate.put(cx, r.pos.x + 11.5, r.pos.y + 19., 4., 4., 2., ink, ink);
                if d.capture_channels != 0 {
                    self.button(cx, button, skin, d.capturing, if d.capturing { "Stop" } else { "Capture" });
                    self.targets.push((button, Target::Device(d.dev_id)));
                } else {
                    let w = size(cx, &self.draw_text, "plays only").x;
                    write(cx, &mut self.draw_text, button.pos.x + BUTTON - w - 4., r.pos.y + r.size.y * 0.5, BUTTON, skin.dim, "plays only");
                }
            }
        }
    }
    fn describe(&mut self, d: &AudioDevice) {
        let text = &mut self.text;
        for (name, channels, bits) in [("in", d.capture_channels, d.capture_bits), ("out", d.playback_channels, d.playback_bits)] {
            if channels != 0 {
                let _ = write!(text, "{name} {channels}×{bits} · ");
            }
        }
        for (n, rate) in AudioDevice::RATES.iter().enumerate().filter(|(n, _)| d.rates >> n & 1 != 0).map(|(_, r)| f64::from(*r) / 1000.).enumerate() {
            let _ = write!(text, "{}{rate}", if n == 0 { "" } else { " " });
        }
        text.push_str(" kHz");
    }
}
impl Widget for UsbAudioList {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerDown(e) if e.is_primary_hit() => self.drag_from = Some((e.abs.y, self.offset)),
            Hit::FingerMove(e) => {
                let Some((y, offset)) = self.drag_from else { return };
                self.offset = offset + y - e.abs.y;
            }
            Hit::FingerUp(e) => {
                self.drag_from = None;
                let Some(target) = self.target_at(e.abs).filter(|_| is_tap(&e)) else { return };
                let Some(panel) = Panel::from_cx(cx).filter(|p| p.reachable) else { return };
                match target {
                    Target::Stream(key) => panel.audio.tap_stream(key),
                    Target::Device(dev_id) => panel.audio.tap_device(dev_id),
                }
            }
            Hit::FingerScroll(e) => self.offset += e.scroll.y,
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                cx.set_cursor(if self.target_at(e.abs).is_some() { MouseCursor::Hand } else { MouseCursor::Default });
                return;
            }
            _ => return,
        }
        self.area.redraw(cx);
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, _: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout { clip_x: true, clip_y: true, ..Default::default() });
        let area = cx.turtle().rect();
        self.targets.clear();
        if let Some(skin) = skin(cx) {
            // Taken out while it is drawn, so the draw calls have the context to themselves.
            let mut audio = std::mem::take(&mut cx.get_global::<Instrument>().usb_gadget.audio);
            let picture = audio.picture.take();
            match &picture {
                Some(p) if !p.streams().is_empty() || !p.devices().is_empty() => self.draw_rows(cx, area, &skin, &audio, p),
                _ => {
                    self.draw_plate.put(cx, area.pos.x, area.pos.y, area.size.x, 44f64.min(area.size.y), 7., skin.card, skin.edge);
                    write(cx, &mut self.draw_text, area.pos.x + 12., area.pos.y + 22., area.size.x - 24., skin.dim, "Play from the rear host, or plug in a sound card");
                }
            }
            audio.picture = picture;
            cx.get_global::<Instrument>().usb_gadget.audio = audio;
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

// ---- the plots --------------------------------------------------------------------------------------

/// Rows of the spectrum's history: 8.5 s.
const FALL_ROWS: usize = 256;
/// What the textures show, which a held picture keeps.
#[derive(Clone, Copy)]
struct Axes {
    span_ms: u32,
    scale: f32,
    top_hz: f32,
    triggered: bool,
    live: [[bool; 2]; LANES],
}
impl Default for Axes {
    fn default() -> Self {
        Self { span_ms: 20, scale: 1., top_hz: 24_000., triggered: false, live: [[false; 2]; LANES] }
    }
}
struct Textures {
    wave: Texture,
    spectra: Texture,
    fall: Texture,
}
#[derive(Script, ScriptHook, Widget)]
pub struct UsbAudioPlot {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[area] #[rust] area: Area,
    #[redraw] #[live] draw_plate: DrawUsbPlate,
    #[live] draw_wave: DrawAudioWave,
    #[live] draw_spectrum: DrawAudioSpectrum,
    #[live] draw_fall: DrawAudioFall,
    #[live] draw_ridge: DrawAudioRidge,
    #[live] draw_text: DrawText,
    #[live] draw_bold: DrawText,
    #[live] digits: DrawText,
    #[rust] textures: Option<Textures>,
    #[rust] axes: Axes,
    /// The row the next spectrum goes to, and the view's epoch the history is of.
    #[rust] next: usize,
    #[rust] epoch: u32,
    #[rust] text: String,
}
fn float_texture(cx: &mut Cx, width: usize, height: usize, v: f32) -> Texture {
    Texture::new_with_format(cx, TextureFormat::VecRf32 { width, height, data: Some(vec![v; width * height]), updated: TextureUpdated::Full })
}
impl UsbAudioPlot {
    /// Bring a new picture to the textures. Its buffers and theirs change places.
    fn upload(&mut self, cx: &mut Cx, audio: &mut AudioView, picture: &mut Picture) {
        let t = self.textures.get_or_insert_with(|| Textures {
            wave: float_texture(cx, WAVE_COLUMNS, WAVE_ROWS, 0.),
            spectra: float_texture(cx, COLUMNS, SPECTRUM_ROWS, FLOOR_DB),
            fall: float_texture(cx, COLUMNS, FALL_ROWS, FLOOR_DB),
        });
        if std::mem::take(&mut audio.fresh) {
            for (texture, new) in [(&t.wave, &mut picture.wave), (&t.spectra, &mut picture.spectra)] {
                let mut data = texture.take_vec_f32(cx);
                std::mem::swap(&mut data, new);
                texture.put_back_vec_f32(cx, data, None);
            }
            self.axes = Axes {
                span_ms: picture.setup.span_ms,
                scale: picture.scale,
                top_hz: picture.top_hz,
                triggered: picture.triggered,
                live: picture.lanes.map(|l| [l.live, l.live && l.info.format.channels > 1]),
            };
        }
        if self.epoch != audio.epoch {
            self.epoch = audio.epoch;
            let mut data = t.fall.take_vec_f32(cx);
            data.fill(FLOOR_DB);
            t.fall.put_back_vec_f32(cx, data, None);
        }
        let next = &mut self.next;
        audio.rows.take(|row| {
            let mut data = t.fall.take_vec_f32(cx);
            data[*next * COLUMNS..][..COLUMNS].copy_from_slice(row);
            t.fall.put_back_vec_f32(cx, data, Some(RectUsize::new(PointUsize::new(0, *next), SizeUsize::new(COLUMNS, 1))));
            *next = (*next + 1) % FALL_ROWS;
        });
    }
    fn label(&mut self, cx: &mut Cx2d, x: f64, y: f64, ink: Vec4f, text: &str) {
        write(cx, &mut self.digits, x, y, 200., ink, text);
    }
    fn bar(&mut self, cx: &mut Cx2d, r: Rect, skin: &Skin, level: &Level, ink: Vec4f) {
        let place = |db: f32| f64::from((db / 60. + 1.).clamp(0., 1.)) * r.size.x;
        let flat = |c| (c, c);
        let (face, edge) = flat(mix(skin.page, skin.dim, 0.16));
        self.draw_plate.put(cx, r.pos.x, r.pos.y, r.size.x, r.size.y, 1.5, face, edge);
        let (rms, peak, hold) = (place(level.rms), place(level.peak), place(level.hold));
        if peak > 2. {
            let c = mix(face, ink, 0.45);
            self.draw_plate.put(cx, r.pos.x, r.pos.y, peak, r.size.y, 1.5, c, c);
        }
        if rms > 2. {
            self.draw_plate.put(cx, r.pos.x, r.pos.y, rms, r.size.y, 1.5, ink, ink);
        }
        let mark = if level.clipped { skin.ink(Kind::Stall) } else { skin.text };
        if level.clipped || hold > 2. {
            self.draw_plate.put(cx, r.pos.x + (hold - 2.).max(0.), r.pos.y - 1., 2., r.size.y + 2., 0., mark, mark);
        }
    }
    fn numbers(&mut self, level: &Level, tone: &Tone) {
        let text = &mut self.text;
        text.clear();
        for (v, unit) in [(level.peak, "pk"), (level.rms, "rms")] {
            let _ = if v <= FLOOR_DB { write!(text, "    −∞ {unit} ") } else { write!(text, "{v:>6.1} {unit} ") };
        }
        let _ = match tone.hz {
            Some(hz) if hz >= 1000. => write!(text, "{:>7.3} kHz ", hz / 1000.),
            Some(hz) => write!(text, "{hz:>7.1} Hz  "),
            None => write!(text, "      — Hz  "),
        };
        let _ = match tone.thd {
            Some(thd) => write!(text, "THD {:>6.3}%", thd * 100.),
            None => write!(text, "THD      —"),
        };
    }
    /// The focused lane has its numbers, the others a line each. Answers the height.
    fn draw_meters(&mut self, cx: &mut Cx2d, area: Rect, skin: &Skin, audio: &AudioView, picture: &Picture) -> f64 {
        const LINE: f64 = 17.;
        let (x, w) = (area.pos.x + 8., area.size.x - 16.);
        let mut y = area.pos.y + 4.;
        for (n, key) in audio.setup.lanes.iter().enumerate() {
            let Some(key) = key else { continue };
            let (now, slow): (&Reading, &Reading) = (&picture.lanes[n], &audio.numbers[n]);
            let inks = lane_inks(skin, n);
            let focused = n == audio.setup.focus;
            let info = &now.info;
            let name = if now.live { stream_name(info, picture.devices()) } else { stream_way(key.source) };
            let mid = y + LINE * 0.5;
            self.draw_plate.put(cx, x, mid - 5., 5., 10., 1.5, inks[0], inks[0]);
            self.draw_plate.put(cx, x + 6., mid - 5., 5., 10., 1.5, inks[1], inks[1]);
            let named = write(cx, &mut self.draw_bold, x + 17., mid, w * 0.36, if focused { skin.text } else { skin.dim }, name);
            if !now.live {
                write(cx, &mut self.draw_text, x + 27. + named, mid, w - named - 27., skin.dim, "waits for its next playback");
                y += LINE;
                continue;
            }
            let channels = usize::from(info.format.channels).min(2);
            if !focused {
                let half = (w * 0.56 - 8.) / channels as f64;
                for ch in 0..channels {
                    let r = Rect { pos: dvec2(x + w * 0.44 + ch as f64 * (half + 8.), mid - 3.), size: dvec2(half, 6.) };
                    self.bar(cx, r, skin, &now.levels[ch], inks[ch]);
                }
                y += LINE;
                continue;
            }
            // What it carries, and what went wrong on the way.
            self.text.clear();
            khz(&mut self.text, info.format.sample_rate);
            let _ = write!(self.text, " · {}-bit · {} ch", info.format.bit_depth, info.format.channels);
            if info.format.muted {
                self.text.push_str(" · muted by host");
            }
            let left = x + 27. + named;
            let text = std::mem::take(&mut self.text);
            let formatted = write(cx, &mut self.draw_text, left, mid, x + w - left, skin.dim, &text);
            self.text = text;
            self.text.clear();
            let s = &slow.info;
            let lost = u64::from(s.dropped) + u64::from(s.underruns) + u64::from(s.missed) + u64::from(s.errors) + slow.skipped;
            let _ = write!(self.text, "drop {} · under {} · miss {} · skip {} · jitter {} µs", s.dropped, s.underruns, s.missed + s.errors, slow.skipped, s.jitter_ns / 1000);
            let text = std::mem::take(&mut self.text);
            let wide = size(cx, &self.digits, &text).x;
            // Beside the format where there is room, and otherwise on a line of its own.
            let beside = left + formatted + 14. + wide <= x + w;
            if !beside {
                y += LINE;
            }
            let ink = if lost == 0 { skin.dim } else { skin.ink(Kind::Setup) };
            write(cx, &mut self.digits, if beside { x + w - wide } else { x + 17. }, y + LINE * 0.5, w - 17., ink, &text);
            self.text = text;
            y += LINE;
            for ch in 0..channels {
                let mid = y + LINE * 0.5;
                self.numbers(&slow.levels[ch], &slow.tones[ch]);
                let text = std::mem::take(&mut self.text);
                let wide = size(cx, &self.digits, &text).x;
                write(cx, &mut self.digits, x, mid, 12., inks[ch], if channels == 1 { "M" } else { ["L", "R"][ch] });
                self.bar(cx, Rect { pos: dvec2(x + 14., mid - 4.), size: dvec2((w - 24. - wide).max(20.), 8.) }, skin, &now.levels[ch], inks[ch]);
                write(cx, &mut self.digits, x + w - wide, mid, wide + 1., skin.text, &text);
                self.text = text;
                y += LINE;
            }
        }
        (y - area.pos.y + 5.).min(area.size.y)
    }
    fn draw_waves(&mut self, cx: &mut Cx2d, r: Rect, skin: &Skin, audio: &AudioView) {
        let grid = mix(skin.page, skin.dim, 0.18);
        for i in 0..=10 {
            let x = (r.pos.x + r.size.x * f64::from(i) / 10.).round().min(r.pos.x + r.size.x - 1.);
            self.draw_plate.put(cx, x, r.pos.y, 1., r.size.y, 0., grid, grid);
        }
        for v in [-1., -0.5, 0., 0.5, 1.] {
            let y = (r.pos.y + r.size.y * (0.5 - v / 2.08)).round();
            let ink = if v == 0. { mix(skin.page, skin.dim, 0.4) } else { grid };
            self.draw_plate.put(cx, r.pos.x, y, r.size.x, 1., 0., ink, ink);
        }
        if let Some(t) = &self.textures {
            self.draw_wave.draw_vars.set_texture(0, &t.wave);
            self.draw_wave.scale = self.axes.scale;
            for lane in lanes_to_front(audio.setup.focus) {
                let ink = lane_inks(skin, lane);
                for ch in [1, 0].into_iter().filter(|ch| self.axes.live[lane][*ch]) {
                    self.draw_wave.ink = faded(ink[ch], if lane == audio.setup.focus { 1. } else { 0.6 });
                    self.draw_wave.row = (lane * 2 + ch) as f32;
                    self.draw_wave.draw_abs(cx, r);
                }
            }
        }
        let mut text = std::mem::take(&mut self.text);
        text.clear();
        let _ = if self.axes.scale == 1. { write!(text, "0 dBFS") } else { write!(text, "−{:.0} dBFS", -20. * self.axes.scale.log10()) };
        self.label(cx, r.pos.x + 5., r.pos.y + 10., skin.dim, &text);
        text.clear();
        let _ = write!(text, "{} · {} ms/div", if audio.hold { "held" } else if self.axes.triggered { "rising edge" } else { "free run" }, f64::from(self.axes.span_ms) / 10.);
        let w = size(cx, &self.digits, &text).x;
        self.label(cx, r.pos.x + r.size.x - w - 5., r.pos.y + 10., skin.dim, &text);
        self.text = text;
    }
    /// Lines at the decades and their names below the plot.
    fn frequencies(&mut self, cx: &mut Cx2d, r: Rect, skin: &Skin, lines: bool) {
        let grid = mix(skin.page, skin.dim, 0.18);
        let span = (self.axes.top_hz / LOWEST_HZ).ln();
        let mut end = f64::MIN;
        for (hz, name) in [(20., "20 Hz"), (50., "50"), (100., "100"), (200., "200"), (500., "500"), (1e3, "1k"), (2e3, "2k"), (5e3, "5k"), (1e4, "10k"), (2e4, "20k"), (5e4, "50k")] {
            let at = f64::from((hz / LOWEST_HZ).ln() / span);
            if at >= 1. {
                break;
            }
            let x = (r.pos.x + r.size.x * at).round();
            if lines {
                self.draw_plate.put(cx, x, r.pos.y, 1., r.size.y, 0., grid, grid);
            }
            let w = size(cx, &self.digits, name).x;
            let left = (x - w * 0.5).clamp(r.pos.x, r.pos.x + r.size.x - w);
            if left > end + 6. {
                self.label(cx, left, r.pos.y + r.size.y + 8., skin.dim, name);
                end = left + w;
            }
        }
    }
    fn draw_spectra(&mut self, cx: &mut Cx2d, r: Rect, skin: &Skin, audio: &AudioView) {
        self.frequencies(cx, r, skin, true);
        let grid = mix(skin.page, skin.dim, 0.18);
        let mut end = f64::MIN;
        for (db, name) in [(0., "0 dBFS"), (-20., "−20"), (-40., "−40"), (-60., "−60"), (-80., "−80"), (-100., "−100")] {
            let y = (r.pos.y - r.size.y * db / 120.).round();
            self.draw_plate.put(cx, r.pos.x, y, r.size.x, 1., 0., grid, grid);
            if y + 9. > end + 16. && y + 18. < r.pos.y + r.size.y {
                self.label(cx, r.pos.x + 5., y + 9., skin.dim, name);
                end = y + 9.;
            }
        }
        let Some(t) = &self.textures else { return };
        self.draw_spectrum.draw_vars.set_texture(0, &t.spectra);
        for lane in lanes_to_front(audio.setup.focus) {
            let (ink, focused) = (lane_inks(skin, lane), lane == audio.setup.focus);
            for ch in [1, 0].into_iter().filter(|ch| self.axes.live[lane][*ch]) {
                self.draw_spectrum.ink = faded(ink[ch], if focused { 1. } else { 0.6 });
                self.draw_spectrum.row = (lane * 4 + ch) as f32;
                self.draw_spectrum.fill = if focused { 0.22 } else { 0. };
                self.draw_spectrum.draw_abs(cx, r);
            }
        }
    }
    fn draw_history(&mut self, cx: &mut Cx2d, r: Rect, skin: &Skin, ridges: bool) {
        const RIDGES: usize = 32;
        /// Of the plot: how high a ridge can be, and how wide the farthest one is.
        const HIGH: f64 = 0.42;
        const FAR: f64 = 0.7;
        let Some(theme) = cx.get_global_ref::<Instrument>().map(|s| s.theme) else { return };
        let Some(t) = &self.textures else { return };
        let c = theme.spectrum_ramp();
        if ridges {
            let d = &mut self.draw_ridge;
            d.draw_vars.set_texture(0, &t.fall);
            (d.c0, d.c1, d.c2, d.c3, d.c4) = (c[0], c[1], c[2], c[3], c[4]);
            for n in (0..RIDGES).rev() {
                let far = n as f64 / (RIDGES - 1) as f64;
                // Rows come closer together with distance.
                let depth = far * (1.6 - 0.6 * far);
                let wide = r.size.x * (1. - (1. - FAR) * depth);
                let high = r.size.y * HIGH * (1. - 0.3 * depth);
                let base = r.pos.y + r.size.y * (1. - (1. - HIGH * 0.72) * depth);
                let row = (self.next + 2 * FALL_ROWS - 1 - n * 3) % FALL_ROWS;
                d.row = (row as f32 + 0.5) / FALL_ROWS as f32;
                d.ink = faded(skin.page, (1. - 0.6 * far) as f32);
                d.draw_abs(cx, Rect { pos: dvec2(r.pos.x + (r.size.x - wide) * 0.5, base - high), size: dvec2(wide, high) });
            }
        } else {
            let d = &mut self.draw_fall;
            d.draw_vars.set_texture(0, &t.fall);
            (d.c0, d.c1, d.c2, d.c3, d.c4) = (c[0], c[1], c[2], c[3], c[4]);
            d.next = self.next as f32;
            d.draw_abs(cx, r);
        }
        self.frequencies(cx, r, skin, false);
        self.label(cx, r.pos.x + 5., r.pos.y + 9., if ridges { skin.dim } else { skin.text }, if ridges { "3 s" } else { "now" });
        if !ridges {
            self.label(cx, r.pos.x + 5., r.pos.y + r.size.y - 9., skin.text, "8 s");
        }
    }
}
/// Every lane, the focused one last.
fn lanes_to_front(focus: usize) -> impl Iterator<Item = usize> {
    (0..LANES).filter(move |n| *n != focus).chain([focus])
}
impl Widget for UsbAudioPlot {
    fn handle_event(&mut self, _: &mut Cx, _: &Event, _: &mut Scope) {}
    fn draw_walk(&mut self, cx: &mut Cx2d, _: &mut Scope, walk: Walk) -> DrawStep {
        const NAMES: f64 = 17.;
        cx.begin_turtle(walk, Layout { clip_x: true, clip_y: true, ..Default::default() });
        let area = cx.turtle().rect();
        let Some(skin) = skin(cx) else {
            cx.end_turtle_with_area(&mut self.area);
            return DrawStep::done();
        };
        let mut audio = std::mem::take(&mut cx.get_global::<Instrument>().usb_gadget.audio);
        let mut picture = audio.picture.take();
        self.draw_plate.put(cx, area.pos.x, area.pos.y, area.size.x, area.size.y, 6., skin.page, skin.edge);
        match &mut picture {
            Some(p) if audio.setup.lanes.iter().any(Option::is_some) => {
                self.upload(cx, &mut audio, p);
                let meters = self.draw_meters(cx, area, &skin, &audio, p);
                let (x, w) = (area.pos.x + 6., area.size.x - 12.);
                let rest = area.size.y - meters - NAMES - 6.;
                if rest > 60. {
                    let wave = Rect { pos: dvec2(x, area.pos.y + meters), size: dvec2(w, (rest * 0.44).round()) };
                    self.draw_waves(cx, wave, &skin, &audio);
                    let below = Rect { pos: dvec2(x, wave.pos.y + wave.size.y + 6.), size: dvec2(w, rest - wave.size.y) };
                    match audio.graph {
                        Graph::Spectrum => self.draw_spectra(cx, below, &skin, &audio),
                        graph => self.draw_history(cx, below, &skin, graph == Graph::Ridges),
                    }
                }
            }
            _ => {
                let text = if picture.is_some() { "Choose a stream to see it" } else { "No USB audio yet" };
                let w = size(cx, &self.draw_text, text).x;
                write(cx, &mut self.draw_text, area.pos.x + (area.size.x - w) * 0.5, area.pos.y + area.size.y * 0.5, area.size.x, skin.dim, text);
            }
        }
        audio.picture = picture;
        cx.get_global::<Instrument>().usb_gadget.audio = audio;
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}
