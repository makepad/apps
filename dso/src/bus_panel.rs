use crate::{
    bus_decode::{Config, PinSource, Protocol, MAX_PARAMS, MAX_PINS},
    bus_display::{self, Screen},
    bus_measure::{self, Reading, MAX_READINGS},
    bus_record::Record,
    capture::LogicSnapshot,
    display_emu::detect::{DisplayCandidate, DisplayControllerSpec},
    protocols::signal::{auto_level, pair_level, ANALOG_INPUTS, LOGIC_LINES, PAIRS, PRESETS},
    record_history::Frames,
    *,
};
use makepad_widgets::makepad_platform::thread::{Class, FrameJob, TaskPool};
use std::{fs, io::BufWriter, path::PathBuf, sync::Weak};

/// A record with what the views beside the event table show of it.
struct Decoded {
    record: Record,
    readings: Vec<Reading>,
    screen: Option<Result<Screen, String>>,
    displays: Option<Result<Vec<DisplayCandidate>, String>>,
}
enum Completed {
    Decoded(Decoded),
    Displays(Vec<DisplayCandidate>),
    Shown(Screen),
    Found(Option<usize>),
    Saved(PathBuf),
    /// The measured threshold and hysteresis of each analog pin, or none for a flat one.
    Levels(Vec<(usize, Option<(f32, f32)>)>),
}
/// What the panel shows of the captured record.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum View {
    #[default]
    Events,
    Measurements,
    Display,
}
#[derive(Default)]
pub struct Inspector {
    pub config: Config,
    /// The setups of the protocols used before this one.
    saved: Vec<Config>,
    /// The threshold and hysteresis the next analog pin starts with.
    level: Option<(f32, f32)>,
    /// The pin whose input the panel edits.
    pin: usize,
    picking: bool,
    pub table: Option<Arc<Record>>,
    pub selected: usize,
    pub page: usize,
    pub query: String,
    pub message: String,
    pub detail: bool,
    compact: bool,
    revision: u64,
    task: Option<(u64, FrameJob<Result<Completed, String>>)>,
    pub view: View,
    /// Each new acquisition is decoded while the measurements or the display are in view.
    pub live: bool,
    /// The acquisition decoded for them last, and whether the running task is such a decode.
    followed: Option<u64>,
    following: bool,
    pub readings: Vec<Reading>,
    pub displays: Vec<DisplayCandidate>,
    pub screen: Option<Arc<Screen>>,
    picture: Option<Picture>,
}
pub const ROWS: usize = 4;
/// The levels of the first single-ended analog pin. A pair's say nothing about the next pin.
fn single_level(c: &Config) -> Option<(f32, f32)> {
    c.pins.iter().filter(|p| !p.is_differential()).find_map(|p| p.level())
}
impl Inspector {
    fn rows(&self) -> usize {
        if self.compact {
            2
        } else {
            ROWS
        }
    }
    pub fn busy(&self) -> bool {
        self.task.is_some()
    }
    pub fn level(&self) -> (f32, f32) {
        single_level(&self.config).or(self.level).unwrap_or((1.4, 0.1))
    }
    /// Sets the levels of every analog pin, and of those assigned later.
    pub fn set_level(&mut self, level: (f32, f32)) {
        self.level = Some(level);
        let mut c = self.config;
        c.pins = c.pins.map(|p| p.with_level(level));
        self.configure(c);
    }
    /// A protocol's setup as it was last left.
    pub fn setup(&self, protocol: Protocol) -> Config {
        [&self.config].into_iter().chain(&self.saved).find(|c| c.protocol == protocol).copied().unwrap_or_else(|| Config::new(protocol))
    }
    /// Keeps a setup without switching to its protocol.
    pub fn store(&mut self, c: Config) {
        if c.protocol == self.config.protocol {
            return self.configure(c);
        }
        self.saved.retain(|old| old.protocol != c.protocol);
        self.saved.push(c);
    }
    pub fn configure(&mut self, c: Config) {
        if self.config == c {
            return;
        }
        let old = std::mem::replace(&mut self.config, c);
        self.level = single_level(&c).or(single_level(&old)).or(self.level);
        if old.protocol != c.protocol {
            self.store(old);
            self.pin = 0;
            self.displays.clear();
            self.screen = None;
        }
        self.revision = self.revision.wrapping_add(1);
        self.table = None;
        self.readings.clear();
        self.followed = None;
        self.selected = 0;
        self.page = 0;
        self.detail = false;
        self.message = "Capture to decode these settings".into();
    }
    fn start(
        &mut self,
        pool: &TaskPool,
        label: &str,
        job: impl FnOnce() -> Result<Completed, String> + Send + 'static,
    ) -> Result<(), String> {
        // What the user asks for comes before the next live record.
        if self.task.is_some() && !self.following {
            return Err("Bus analysis is busy".into());
        }
        self.following = false;
        self.task = Some((
            self.revision,
            pool.submit_frame_job(Class::Background, job)
                .map_err(|e| e.to_string())?,
        ));
        self.message = label.into();
        Ok(())
    }
    pub fn drain(&mut self) -> bool {
        let Some((rev, task)) = &mut self.task else {
            return false;
        };
        let Some(done) = task.try_take() else {
            return false;
        };
        let current = *rev == self.revision;
        self.task = None;
        if !current {
            return true;
        }
        match done.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(Completed::Decoded(Decoded { record: r, readings, screen, displays })) => {
                self.message = if r.events().is_empty() {
                    "No complete bus traffic found".into()
                } else if r.decoded.truncated() {
                    format!("Showing the first {} of {} events", r.events().len(), r.decoded.total_seen)
                } else {
                    String::new()
                };
                self.table = Some(Arc::new(r));
                self.readings = readings;
                self.page = 0;
                self.selected = 0;
                self.detail = false;
                if let Some(screen) = screen { self.show_screen(screen) }
                match displays {
                    Some(Ok(found)) => self.found(found),
                    Some(Err(e)) => self.message = e,
                    None => {}
                }
            }
            Ok(Completed::Displays(found)) => {
                self.message.clear();
                self.found(found);
            }
            Ok(Completed::Shown(screen)) => {
                self.message.clear();
                self.show_screen(Ok(screen));
            }
            Ok(Completed::Found(Some(i))) => {
                self.page = i / self.rows() * self.rows();
                self.selected = i;
                self.detail = true;
                self.message.clear();
            }
            Ok(Completed::Found(None)) => self.message = "No matching event".into(),
            Ok(Completed::Saved(path)) => self.message = format!("Saved {}", path.display()),
            Ok(Completed::Levels(levels)) => {
                let mut c = self.config;
                let mut flat = Vec::new();
                for (pin, level) in levels {
                    match level {
                        Some(level) => c.pins[pin] = c.pins[pin].with_level(level),
                        None => flat.push(c.pins[pin].label()),
                    }
                }
                self.configure(c);
                self.message = if flat.is_empty() { String::new() } else { format!("No swing to measure on {}", flat.join(", ")) };
            }
            Err(e) => {
                self.message = e;
            }
        }
        true
    }
    fn found(&mut self, displays: Vec<DisplayCandidate>) {
        if displays.is_empty() {
            self.message = "No display recognised. Choose the controller by hand".into();
        }
        self.displays = displays;
    }
    fn show_screen(&mut self, screen: Result<Screen, String>) {
        match screen {
            Ok(screen) => self.screen = Some(Arc::new(screen)),
            Err(e) => self.message = e,
        }
    }
    /// Starts a display from its power-on state and gives it the captured traffic.
    pub fn apply_display(&mut self, pool: &TaskPool, spec: DisplayControllerSpec) -> Result<(), String> {
        let table = self.table.clone();
        self.start(pool, "Drawing the display…", move || {
            let screen = Screen::new(spec);
            table.map_or(Ok(None), |r| screen.after(&r).map(Some)).map(|shown| Completed::Shown(shown.unwrap_or(screen)))
        })
    }
    /// The controller after the applied one, among those the protocol can drive.
    pub(crate) fn next_display(&self) -> Option<DisplayControllerSpec> {
        let choices = bus_display::choices(self.config.protocol);
        let now = self.screen.as_ref().and_then(|s| choices.iter().position(|c| *c == s.spec));
        choices.get(now.map_or(0, |i| (i + 1) % choices.len())).copied()
    }
    pub fn select(&mut self, i: usize) -> bool {
        if self.table.as_ref().is_none_or(|r| i >= r.events().len()) {
            return false;
        }
        self.selected = i;
        self.page = i / self.rows() * self.rows();
        self.detail = true;
        true
    }
    /// The next or previous event, or page of events.
    fn step(&mut self, forward: bool) {
        let Some(count) = self.table.as_ref().map(|r| r.events().len()) else { return };
        let rows = self.rows();
        if self.detail {
            self.select(if forward { self.selected + 1 } else { self.selected.saturating_sub(1) });
        } else if !forward {
            self.page = self.page.saturating_sub(rows);
        } else if self.page + rows < count {
            self.page += rows;
        }
    }
    pub fn search(&mut self, pool: &TaskPool, query: String) -> Result<(), String> {
        let table = self.table.clone().ok_or("Capture a bus record first")?;
        let count = table.events().len();
        let start = if self.query == query {
            self.selected.saturating_add(1)
        } else {
            0
        };
        self.query = query.clone();
        let key = query.trim().to_ascii_lowercase();
        if key.is_empty() {
            return Err("Enter a byte, event name or error".into());
        }
        self.start(pool, "Searching…", move || {
            let found = (0..count).map(|n| (start + n) % count).find(|&i| {
                let e = table.events()[i];
                if key == "error" {
                    !e.error.is_empty()
                } else {
                    event_text(&table, &e).to_ascii_lowercase().contains(&key)
                }
            });
            Ok(Completed::Found(found))
        })
    }
    /// Measures the threshold and hysteresis of every analog pin from its waveform.
    pub fn measure_levels(&mut self, pool: &TaskPool, frames: Frames) -> Result<(), String> {
        let pins = self.config.pins;
        if !self.config.uses_analog() {
            return Err("Choose an analog input first".into());
        }
        self.start(pool, "Measuring levels…", move || {
            let analog = pins.iter().enumerate().filter(|(_, p)| p.level().is_some());
            Ok(Completed::Levels(analog.map(|(i, p)| (i, auto_level(*p, &frames))).collect()))
        })
    }
    pub fn export(&mut self, pool: &TaskPool) -> Result<(), String> {
        let table = self.table.clone().ok_or("Capture a bus record first")?;
        self.start(pool, "Saving CSV…", move || {
            let write = || -> std::io::Result<PathBuf> {
                let dir = crate::capture_directory("Documents")?;
                fs::create_dir_all(&dir)?;
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let path = dir.join(format!(
                    "bus-{}-{}-{stamp}.csv",
                    table.hardware,
                    std::process::id()
                ));
                let tmp = path.with_extension("tmp");
                let writer = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp)?;
                let result = table
                    .write_csv(BufWriter::new(writer))
                    .and_then(|()| fs::rename(&tmp, &path));
                if result.is_err() {
                    let _ = fs::remove_file(&tmp);
                }
                result.map(|()| path)
            };
            write().map(Completed::Saved).map_err(|e| e.to_string())
        })
    }
}

/// An event with the name of its stream, on a bus that has several.
fn event_text(table: &Record, e: &bus_decode::Event) -> String {
    match table.config.protocol.spec().lane(e.lane) {
        "" => e.text(),
        lane => format!("{lane}  {}", e.text()),
    }
}

pub fn measure_levels(cx: &mut Cx) -> Result<(), String> {
    let pool = cx.task_pool();
    let s = inst(cx);
    let frames = s.acquired_frames();
    s.dirty = true;
    s.bus.measure_levels(&pool, frames)
}

/// The job that decodes a record, measures it and passes it on to the display.
fn decode(c: Config, frames: Frames, logic: Arc<LogicSnapshot>, screen: Option<Arc<Screen>>, detect: bool) -> Result<Completed, String> {
    let record = Record::capture(c, frames, logic)?;
    Ok(Completed::Decoded(Decoded {
        readings: bus_measure::readings(&record),
        screen: screen.map(|s| s.after(&record)),
        displays: detect.then(|| bus_display::detect(&record)),
        record,
    }))
}

fn capture_for(cx: &mut Cx, detect: bool) -> Result<(), String> {
    let pool = cx.task_pool();
    let s = inst(cx);
    let c = s.bus.config;
    let frames = s.acquired_frames();
    let logic = s.capture.as_ref().ok_or("Acquisition unavailable")?.logic();
    let screen = s.bus.screen.clone();
    s.bus.start(&pool, "Decoding captured samples…", move || decode(c, frames, logic, screen, detect))?;
    s.bus.table = None;
    s.bus.detail = false;
    s.dirty = true;
    Ok(())
}
pub fn capture(cx: &mut Cx) -> Result<(), String> {
    capture_for(cx, false)
}

/// Names the displays the captured record could be for, capturing one first when there is none.
pub fn detect_displays(cx: &mut Cx) -> Result<(), String> {
    let pool = cx.task_pool();
    let s = inst(cx);
    let Some(table) = s.bus.table.clone() else { return capture_for(cx, true) };
    s.dirty = true;
    s.bus.start(&pool, "Looking for a display…", move || bus_display::detect(&table).map(Completed::Displays))
}

/// Decodes the newest acquisition once, while its measurements or its display are in view or the
/// desktop bench shows the bus.
pub(crate) fn follow(cx: &mut Cx) {
    let pool = cx.task_pool();
    let s = inst(cx);
    let viewed = s.bus.live && s.bus.view != View::Events;
    if !(viewed || (s.desk.needs_bus() || s.ascii_needs_bus()) && s.desk.bus) || s.bus.busy() { return }
    let Some(logic) = s.capture.as_ref().map(|c| c.logic()) else { return };
    let c = s.bus.config;
    let newest = match c.pins.iter().find_map(|p| p.inputs()) {
        Some((ch, _)) => s.acquired().and_then(|a| a.frames[usize::from(ch)].as_ref()).map(|f| f.hardware_frames),
        None => logic.trace.as_ref().map(|t| t.hardware_frames),
    };
    if newest.is_none() || newest == s.bus.followed { return }
    let (frames, screen) = (s.acquired_frames(), s.bus.screen.clone());
    let message = std::mem::take(&mut s.bus.message);
    if s.bus.start(&pool, &message, move || decode(c, frames, logic, screen, false)).is_ok() {
        (s.bus.following, s.bus.followed) = (true, newest);
    }
}

const EVENT_ROWS: [LiveId; ROWS] = [id!(bus_row0), id!(bus_row1), id!(bus_row2), id!(bus_row3)];
const VIEW_KEYS: [(LiveId, View); 3] =
    [(id!(bus_view_events), View::Events), (id!(bus_view_measure), View::Measurements), (id!(bus_view_display), View::Display)];
/// Name and value of each measurement, two to a row.
const READING_ROWS: [LiveId; MAX_READINGS / 2] = [id!(bus_m_row0), id!(bus_m_row1), id!(bus_m_row2), id!(bus_m_row3), id!(bus_m_row4)];
const READING_IDS: [(LiveId, LiveId); MAX_READINGS] = [
    (id!(bus_m0_name), id!(bus_m0)), (id!(bus_m1_name), id!(bus_m1)), (id!(bus_m2_name), id!(bus_m2)), (id!(bus_m3_name), id!(bus_m3)),
    (id!(bus_m4_name), id!(bus_m4)), (id!(bus_m5_name), id!(bus_m5)), (id!(bus_m6_name), id!(bus_m6)), (id!(bus_m7_name), id!(bus_m7)),
    (id!(bus_m8_name), id!(bus_m8)), (id!(bus_m9_name), id!(bus_m9)),
];
/// Row, name, evidence and key of each display found.
const FOUND: [[LiveId; 4]; 3] = [
    [id!(bus_found0), id!(bus_found0_name), id!(bus_found0_why), id!(bus_apply0)],
    [id!(bus_found1), id!(bus_found1_name), id!(bus_found1_why), id!(bus_apply1)],
    [id!(bus_found2), id!(bus_found2_name), id!(bus_found2_why), id!(bus_apply2)],
];
const HEX_KEYS: [LiveId; 16] = [
    id!(bus_hex_0), id!(bus_hex_1), id!(bus_hex_2), id!(bus_hex_3), id!(bus_hex_4), id!(bus_hex_5),
    id!(bus_hex_6), id!(bus_hex_7), id!(bus_hex_8), id!(bus_hex_9), id!(bus_hex_a), id!(bus_hex_b),
    id!(bus_hex_c), id!(bus_hex_d), id!(bus_hex_e), id!(bus_hex_f),
];
const KEYPAD_WORDS: [(LiveId, &str); 5] = [
    (id!(bus_k_error), "error"),
    (id!(bus_k_nack), "NACK"),
    (id!(bus_k_address), "Address"),
    (id!(bus_k_data), "Data"),
    (id!(bus_k_clear), ""),
];
const PROTOCOL_KEYS: [LiveId; Protocol::ALL.len()] = [
    id!(bus_p0), id!(bus_p1), id!(bus_p2), id!(bus_p3), id!(bus_p4), id!(bus_p5), id!(bus_p6), id!(bus_p7), id!(bus_p8), id!(bus_p9),
    id!(bus_p10), id!(bus_p11), id!(bus_p12), id!(bus_p13), id!(bus_p14), id!(bus_p15), id!(bus_p16), id!(bus_p17),
    id!(bus_p18), id!(bus_p19), id!(bus_p20), id!(bus_p21), id!(bus_p22),
];
const PIN_KEYS: [LiveId; MAX_PINS] = [
    id!(bus_pin0), id!(bus_pin1), id!(bus_pin2), id!(bus_pin3), id!(bus_pin4), id!(bus_pin5), id!(bus_pin6), id!(bus_pin7),
    id!(bus_pin8), id!(bus_pin9), id!(bus_pin10), id!(bus_pin11), id!(bus_pin12), id!(bus_pin13), id!(bus_pin14), id!(bus_pin15),
];
/// The rows that hold them, four to a row.
const PIN_ROWS: [LiveId; MAX_PINS / 4] = [id!(bus_pins0), id!(bus_pins1), id!(bus_pins2), id!(bus_pins3)];
const PARAM_KEYS: [LiveId; MAX_PARAMS] =
    [id!(bus_param0), id!(bus_param1), id!(bus_param2), id!(bus_param3), id!(bus_param4), id!(bus_param5)];

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Input { Pod, Scope, Pair, Off }
const INPUT_KEYS: [(LiveId, Input); 4] =
    [(id!(bus_in_pod), Input::Pod), (id!(bus_in_scope), Input::Scope), (id!(bus_in_pair), Input::Pair), (id!(bus_in_off), Input::Off)];
impl Input {
    pub(crate) fn of(source: PinSource) -> Self {
        match source {
            PinSource::Logic(_) => Self::Pod,
            PinSource::Analog { .. } => Self::Scope,
            PinSource::Differential { .. } => Self::Pair,
            PinSource::Unassigned => Self::Off,
        }
    }
    fn sources(self, (threshold_v, hysteresis_v): (f32, f32)) -> Vec<PinSource> {
        match self {
            Self::Pod => (0..LOGIC_LINES).map(PinSource::Logic).collect(),
            Self::Scope => (0..ANALOG_INPUTS).map(|ch| PinSource::Analog { ch, threshold_v, hysteresis_v }).collect(),
            Self::Pair => PAIRS.map(|(pos, neg)| PinSource::Differential { pos, neg, threshold_v, hysteresis_v }).into(),
            Self::Off => vec![PinSource::Unassigned],
        }
    }
}
/// The next input of a kind, after the pin's own, that no other pin reads.
pub(crate) fn next_input(c: &Config, pin: usize, kind: Input, level: (f32, f32), forward: bool) -> Option<PinSource> {
    let now = c.pins[pin];
    let start = if kind == Input::Pair { pair_level(c.protocol) } else { level };
    let mut sources = kind.sources(now.level().filter(|_| Input::of(now) == kind).unwrap_or(start));
    if !forward {
        sources.reverse();
    }
    let from = sources.iter().position(|s| s.same_input(now)).map_or(0, |i| i + 1);
    let count = sources.len();
    let free = |s: &PinSource| !c.pins.iter().enumerate().any(|(i, p)| i != pin && p.same_input(*s));
    (0..count).map(|n| sources[(from + n) % count]).find(free)
}
/// Dead bands in volts, for a tap.
const HYSTERESIS: [f32; 7] = [0., 0.02, 0.05, 0.1, 0.2, 0.3, 0.5];

/// The picture of a screen, in the texture of the one before it when that has its size.
struct Picture { of: Weak<Screen>, size: (usize, usize), texture: Texture }

/// Uploads a screen once, when it is new.
pub(crate) fn show_screen(cx: &mut Cx, image: &WidgetRef, screen: Option<&Arc<Screen>>) {
    let picture = inst(cx).bus.picture.take();
    let Some(screen) = screen else { return image.as_image().set_texture(cx, None) };
    let of = Arc::downgrade(screen);
    let texture = match picture {
        Some(p) if p.of.ptr_eq(&of) => p.texture,
        Some(p) if p.size == screen.size => {
            let mut pixels = p.texture.take_vec_u32(cx);
            pixels.clear();
            pixels.extend_from_slice(&screen.pixels);
            p.texture.put_back_vec_u32(cx, pixels, None);
            image.redraw(cx);
            p.texture
        }
        _ => {
            let (width, height) = screen.size;
            let format = TextureFormat::VecBGRAu8_32 { width, height, data: Some(screen.pixels.clone()), updated: TextureUpdated::Full };
            image.redraw(cx);
            Texture::new_with_format(cx, format)
        }
    };
    image.as_image().set_texture(cx, Some(texture.clone()));
    inst(cx).bus.picture = Some(Picture { of, size: screen.size, texture });
}

impl App {
    pub fn handle_bus(&mut self, cx: &mut Cx, actions: &Actions) {
        let bus = &inst(cx).bus;
        if self.settings_bus && self.settings_logic && (bus.table.is_none() || bus.detail) {
            self.bus_keypad_open = false;
        }
        for id in self.panel.clicks(cx, actions) {
            if let Err(e) = self.bus_click(cx, id) {
                edit(cx).bus.message = e;
            }
        }
    }

    fn bus_click(&mut self, cx: &mut Cx, id: LiveId) -> Result<(), String> {
        if id == id!(bus_open) || id == id!(bus_back) {
            self.settings_bus = id == id!(bus_open);
            self.bus_keypad_open = false;
            self.bus_config_open = edit(cx).bus.table.is_none() && self.settings_bus;
            self.panel.view(cx, ids!(logic_settings)).set_scroll_pos(cx, dvec2(0., 0.));
        }
        if !self.settings_bus || !self.settings_logic {
            return Ok(());
        }
        if self.bus_keypad_open {
            return self.bus_keypad_click(cx, id);
        }
        let s = inst(cx);
        let b = &mut s.bus;
        let mut c = b.config;
        let (pin, level) = (b.pin, b.level());
        let input = c.pins[pin];
        let set_level = |c: &mut Config, threshold: f32, hysteresis: f32| {
            // Steps of a tenth stay tenths.
            c.pins[pin] = input.with_level(((threshold * 1000.).round() / 1000., hysteresis));
        };
        let (threshold, hysteresis) = input.level().unwrap_or(level);
        match id {
            id!(bus_proto) => b.picking = !b.picking,
            id!(bus_in_prev) | id!(bus_in_next) => {
                if let Some(next) = next_input(&c, pin, Input::of(input), level, id == id!(bus_in_next)) {
                    c.pins[pin] = next;
                }
            }
            id!(bus_threshold_down) => set_level(&mut c, threshold - 0.1, hysteresis),
            id!(bus_threshold_up) => set_level(&mut c, threshold + 0.1, hysteresis),
            id!(bus_hysteresis) => set_level(&mut c, threshold, HYSTERESIS.into_iter().find(|h| *h > hysteresis).unwrap_or(HYSTERESIS[0])),
            id!(bus_preset) => {
                let at = PRESETS.iter().position(|p| (p.threshold_v, p.hysteresis_v) == (threshold, hysteresis));
                let next = &PRESETS[at.map_or(0, |i| (i + 1) % PRESETS.len())];
                set_level(&mut c, next.threshold_v, next.hysteresis_v);
            }
            id!(bus_auto) => return measure_levels(cx),
            id!(bus_keyboard) => self.bus_keypad_open = true,
            id!(bus_config) => {
                self.bus_config_open = !self.bus_config_open || b.picking;
                b.picking = false;
            }
            id!(bus_prev) => b.step(false),
            id!(bus_next) => b.step(true),
            id!(bus_events) => b.detail = false,
            id!(bus_capture) => {
                self.bus_config_open = false;
                b.picking = false;
                return capture(cx);
            }
            id!(bus_find) => return self.bus_find(cx),
            id!(bus_live) => b.live = !b.live,
            id!(bus_detect) => return detect_displays(cx),
            id!(bus_display_next) => {
                if let Some(spec) = b.next_display() {
                    let pool = cx.task_pool();
                    return edit(cx).bus.apply_display(&pool, spec);
                }
            }
            id!(bus_export) => {
                let pool = cx.task_pool();
                return edit(cx).bus.export(&pool);
            }
            _ => {
                let key = |keys: &[LiveId]| keys.iter().position(|key| *key == id);
                if let Some(row) = key(&EVENT_ROWS) {
                    b.select(b.page + row);
                } else if let Some(view) = choice_of(&VIEW_KEYS, id) {
                    b.view = view;
                    b.picking = false;
                    self.bus_config_open = false;
                } else if let Some(found) = FOUND.iter().position(|row| row[3] == id).and_then(|i| b.displays.get(i)) {
                    let (spec, pool) = (found.spec, cx.task_pool());
                    return edit(cx).bus.apply_display(&pool, spec);
                } else if let Some(i) = key(&PROTOCOL_KEYS) {
                    c = b.setup(Protocol::ALL[i]);
                    b.picking = false;
                    self.bus_config_open = true;
                } else if let Some(i) = key(&PIN_KEYS) {
                    b.pin = i;
                } else if let Some(i) = key(&PARAM_KEYS) {
                    if let Some(param) = c.protocol.spec().params.get(i) {
                        c.params[i] = param.next(c.params[i]);
                    }
                } else if let Some(kind) = choice_of(&INPUT_KEYS, id) {
                    if kind != Input::of(input) {
                        c.pins[pin] = next_input(&c, pin, kind, level, true).ok_or("Every input of this kind is in use")?;
                    }
                } else {
                    return Ok(());
                }
            }
        }
        b.configure(c);
        s.dirty = true;
        Ok(())
    }

    fn bus_find(&self, cx: &mut Cx) -> Result<(), String> {
        let query = self.panel.text_input(cx, ids!(bus_query)).text();
        let pool = cx.task_pool();
        edit(cx).bus.search(&pool, query)
    }

    /// While the keypad is open its keys are the only ones that act.
    fn bus_keypad_click(&mut self, cx: &mut Cx, id: LiveId) -> Result<(), String> {
        let field = self.panel.text_input(cx, ids!(bus_query));
        if id == id!(bus_k_find) || id == id!(bus_k_cancel) {
            self.bus_keypad_open = false;
            edit(cx);
            return if id == id!(bus_k_find) { self.bus_find(cx) } else { Ok(()) };
        }
        let text = if let Some(i) = HEX_KEYS.iter().position(|key| *key == id) {
            let current = field.text();
            let one = current.strip_prefix("0x").filter(|d| d.len() == 1 && d.bytes().all(|b| b.is_ascii_hexdigit()));
            format!("0x{}{i:X}", one.unwrap_or(""))
        } else if let Some(word) = choice_of(&KEYPAD_WORDS, id) {
            word.to_owned()
        } else {
            return Ok(());
        };
        field.set_text(cx, &text);
        edit(cx);
        Ok(())
    }

    pub fn show_bus(&self, cx: &mut Cx) {
        follow(cx);
        let compact = self.ui.window(cx, ids!(main_window)).get_inner_size(cx).y < 540.;
        let b = &mut inst(cx).bus;
        if compact != b.compact {
            b.compact = compact;
            b.page = b.page / b.rows() * b.rows();
        }
        let (rows, c, page, selected, detail) = (b.rows(), b.config, b.page, b.selected, b.detail);
        let (table, message) = (b.table.clone(), b.message.clone());
        let (picking, pin) = (b.picking, b.pin);
        let config = self.bus_config_open && !picking;
        let (view, live, open) = (b.view, b.live, !config && !picking);
        let (readings, displays, screen) = (b.readings.clone(), b.displays.clone(), b.screen.clone());
        let events = open && view == View::Events && table.is_some();
        let keypad = self.bus_keypad_open && events && !detail;

        let ui = &mut self.panel.ui(cx);
        // Room for each pin, each stream of events and one more trace beside them.
        let spec = c.protocol.spec();
        let traces = c.pins.iter().filter(|p| p.assigned()).count() + spec.lanes.len().max(1) + 1;
        let (least, row) = if compact { (96., 16.) } else { (134., 20.) };
        let height = Size::Fixed((18. + row * traces as f64).max(least));
        ui.at(id!(bus_timeline_box)).as_view().set_walk(ui.cx, Walk { height, ..Walk::fill() });
        ui.show(id!(bus_keypad), keypad);
        if keypad {
            let query = ui.at(id!(bus_query)).text();
            ui.text(id!(bus_keypad_value), format_args!("Find   {query}"));
        }
        ui.show(id!(bus_commands), (!detail || config || picking) && !keypad)
            .show(id!(bus_picker), picking)
            .show(id!(bus_controls), config)
            .show(id!(bus_views), open && !keypad && !(events && detail))
            .show(id!(bus_measurements), open && view == View::Measurements && !readings.is_empty())
            .show(id!(bus_display), open && view == View::Display)
            .show(id!(bus_events_table), events && !detail && !keypad)
            .show(id!(bus_detail), events && detail)
            .show(id!(bus_navigation), events && !keypad)
            .show(id!(bus_status), !message.is_empty());
        match &table {
            Some(r) => ui.text(id!(bus_title), format_args!("{} · {} · record {}", r.config.protocol.name(), r.source, r.hardware)),
            None => ui.text(id!(bus_title), "Bus decode"),
        };
        match message.strip_prefix("Saved ").and_then(|p| std::path::Path::new(p).file_name()) {
            Some(file) => ui.text(id!(bus_status), format_args!("Saved {}", file.display())),
            None => ui.text(id!(bus_status), message),
        };
        ui.text(id!(bus_proto), format_args!("{}   ›", c.protocol.name())).active(id!(bus_proto), picking).active(id!(bus_config), config);
        for (id, protocol) in PROTOCOL_KEYS.into_iter().zip(Protocol::ALL) {
            ui.text(id, protocol.name()).active(id, protocol == c.protocol);
        }
        for (row, id) in PIN_ROWS.into_iter().enumerate() {
            ui.show(id, spec.pins.len() > 4 * row);
        }
        for (i, id) in PIN_KEYS.into_iter().enumerate() {
            let text = spec.pins.get(i).map(|p| format!("{}   {}", p.name, c.pins[i].label()));
            ui.text_or_hide(id, text).active(id, i == pin);
        }
        let input = c.pins[pin];
        for (id, kind) in INPUT_KEYS {
            ui.active(id, kind == Input::of(input));
        }
        ui.show(id!(bus_in_off), spec.pins.get(pin).is_some_and(|p| !p.required))
            .show(id!(bus_in_prev), input.assigned())
            .show(id!(bus_in_next), input.assigned())
            .show(id!(bus_threshold_row), input.level().is_some())
            .show(id!(bus_level_row), input.level().is_some());
        if let Some((threshold, hysteresis)) = input.level() {
            let preset = PRESETS.iter().find(|p| (p.threshold_v, p.hysteresis_v) == (threshold, hysteresis));
            ui.text(id!(bus_threshold), format_args!("{} threshold   {}", input.label(), volts(threshold.into(), 3)))
                .text(id!(bus_hysteresis), format_args!("Hysteresis {}", volts(hysteresis.into(), 2)))
                .text(id!(bus_preset), preset.map_or("Logic family", |p| p.name));
        }
        ui.show(id!(bus_params0), !spec.params.is_empty()).show(id!(bus_params1), spec.params.len() > MAX_PARAMS / 2);
        for (i, id) in PARAM_KEYS.into_iter().enumerate() {
            ui.text_or_hide(id, spec.params.get(i).map(|p| p.text(c.params[i])));
        }
        for (id, choice) in VIEW_KEYS {
            ui.active(id, open && choice == view);
        }
        ui.active(id!(bus_live), live).enable(id!(bus_live), view != View::Events);
        if view == View::Measurements {
            for (row, id) in READING_ROWS.into_iter().enumerate() {
                ui.show(id, readings.len() > 2 * row);
            }
            for (i, (name, value)) in READING_IDS.into_iter().enumerate() {
                let (label, text) = readings.get(i).map_or(("", ""), |(label, text)| (*label, text.as_str()));
                ui.text(name, label).text(value, text);
            }
        }
        if view == View::Display {
            let applied = screen.as_ref().map(|s| s.spec);
            for (i, [row, name, why, apply]) in FOUND.into_iter().enumerate() {
                let found = displays.get(i);
                ui.show(row, found.is_some());
                let Some(found) = found else { continue };
                let is_applied = applied == Some(found.spec);
                ui.text(name, bus_display::candidate_text(found)).text(why, bus_display::evidence(found))
                    .text(apply, if is_applied { "Applied" } else { "Apply" }).active(apply, is_applied);
            }
            let hint = bus_display::hint(&c);
            ui.show(id!(bus_display_hint), displays.is_empty() || !hint.is_empty())
                .text(id!(bus_display_hint), if hint.is_empty() { "Auto-Detect names the display from its traffic. Or step through the controllers by hand." } else { hint })
                .text(id!(bus_display_next), "Next controller");
            ui.text(id!(bus_screen_name), applied.map_or_else(|| "No display yet".into(), |spec| bus_display::spec_text(&spec)))
                .text(id!(bus_screen_note), screen.as_ref().map_or_else(String::new, |s| s.text()))
                .text(id!(bus_screen_load), bus_measure::summary(&readings));
            show_screen(ui.cx, &ui.at(id!(bus_screen)), screen.as_ref());
        }
        let Some(r) = &table else { return };
        for (i, id) in EVENT_ROWS.into_iter().enumerate() {
            let event = r.events().get(page + i).filter(|_| i < rows);
            ui.text_or_hide(id, event.map(|e| format!("{}     {}", seconds(r.time(e.start), 5), event_text(r, e))));
        }
        if let Some(e) = r.events().get(selected).filter(|_| detail) {
            let (from, to) = (seconds(r.time(e.start), 5), seconds(r.time(e.end), 5));
            ui.text(id!(bus_event_name), event_text(r, e))
                .text(id!(bus_event_time), format_args!("{from} to {to}   ·   {} samples", e.end - e.start + 1));
            ui.at(id!(bus_timeline)).redraw(ui.cx);
        }
        let at = if r.events().is_empty() { 0 } else if detail { selected + 1 } else { page + 1 };
        let note = if r.decoded.note.is_empty() { String::new() } else { format!("   ·   {}", r.decoded.note) };
        ui.text(id!(bus_page), format_args!("{at} / {}{note}", r.events().len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capture::{LogicSnapshot, LogicTrace},
        plot::test_waveform,
    };

    fn key(app: &mut App, cx: &mut Cx, id: LiveId) {
        app.bus_click(cx, id).unwrap();
        app.show_bus(cx);
    }
    fn wave(samples: Vec<f32>) -> Option<Arc<Frame>> {
        let mut f = test_waveform(5);
        (f.timed_samples, f.samples, f.x_increment, f.x_origin) = (Some(true), samples, 1e-7, 0.);
        Some(Arc::new(f))
    }

    #[test]
    fn taps_set_up_every_protocol_and_the_timeline_draws_its_record() {
        let (mut cx, mut app) = crate::panels::panel_app();
        (app.settings_logic, app.settings_bus) = (true, true);
        inst(&mut cx).set_focus(false);
        app.load_visible_panels(&mut cx);
        let mut frame = crate::panels::test_frame(&mut cx);
        let page = app.panel.widget(&cx, ids!(bus_panel));
        page.set_visible(&mut cx, true);
        // A square wave on one input and its opposite on the next.
        let square = |high: usize| wave((0..4000).map(|i| if (i / 20) % 2 == high { 3.3 } else { 0. }).collect());
        let frames = [square(0), square(1), square(0), None];
        // Pins beyond the first three stay on the pod.
        let trace = LogicTrace { words: (0..4000).map(|i| if (i / 40) % 2 == 0 { 0x5555 } else { 0xAAAA }).collect(), x_increment: 1e-7, x_origin: 0., hardware_frames: 5 };
        let logic = Arc::new(LogicSnapshot { enabled: Some(true), lines: u16::MAX, trace: Some(Arc::new(trace)), ..Default::default() });
        for (id, protocol) in PROTOCOL_KEYS.into_iter().zip(Protocol::ALL) {
            key(&mut app, &mut cx, id!(bus_proto));
            assert!(inst(&mut cx).bus.picking);
            key(&mut app, &mut cx, id);
            assert_eq!(inst(&mut cx).bus.config, Config::new(protocol));
            for i in 0..protocol.spec().params.len() {
                key(&mut app, &mut cx, PARAM_KEYS[i]);
                assert_ne!(inst(&mut cx).bus.config.params[i], Config::new(protocol).params[i]);
                assert!(app.panel.widget(&cx, &[PARAM_KEYS[i]]).visible());
            }
            // Go back to the defaults, and move the first pin to the scope.
            inst(&mut cx).bus.configure(Config::new(protocol));
            key(&mut app, &mut cx, id!(bus_pin0));
            key(&mut app, &mut cx, id!(bus_in_scope));
            assert_eq!(inst(&mut cx).bus.config.pins[0].label(), "CH1");
            frame(&mut cx, &page);
            let mut c = inst(&mut cx).bus.config;
            for (ch, pin) in c.pins.iter_mut().enumerate().take(protocol.spec().pins.len().min(3)) {
                *pin = PinSource::Analog { ch: ch as u8, threshold_v: 1.65, hysteresis_v: 0.3 };
            }
            let table = Record::capture(c, frames.clone(), logic.clone()).unwrap();
            let count = table.events().len();
            let bus = &mut inst(&mut cx).bus;
            bus.table = Some(Arc::new(table));
            app.bus_config_open = false;
            for selected in [0, count / 2, count.saturating_sub(1)] {
                if inst(&mut cx).bus.select(selected) {
                    app.show_bus(&mut cx);
                    frame(&mut cx, &page);
                }
            }
        }
    }

    #[test]
    fn a_tap_finds_the_display_and_another_applies_it() {
        use crate::bus_measure::tests::{i2c, record};
        let (mut cx, mut app) = crate::panels::panel_app();
        (app.settings_logic, app.settings_bus) = (true, true);
        inst(&mut cx).set_focus(false);
        app.load_visible_panels(&mut cx);
        let setup = [0x78u8, 0x00, 0xAE, 0xA8, 0x3F, 0x8D, 0x14, 0x20, 0x00, 0xDA, 0x12, 0x81, 0xCF, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF];
        let picture = [[0x78, 0x40].as_slice(), &[0xFF; 1024]].concat();
        let r = record(Config::default(), i2c(&[&setup, &picture], true), 2.5e-7);
        let settle = |cx: &mut Cx, app: &App| {
            while !inst(cx).bus.drain() {
                std::thread::yield_now();
            }
            app.show_bus(cx);
        };
        let bus = &mut inst(&mut cx).bus;
        (bus.readings, bus.table) = (bus_measure::readings(&r), Some(Arc::new(r)));
        key(&mut app, &mut cx, id!(bus_view_measure));
        let shown = |cx: &Cx, app: &App, id: LiveId| (app.panel.widget(cx, &[id]).visible(), app.panel.widget(cx, &[id]).text());
        assert_eq!(shown(&cx, &app, id!(bus_m0)), (true, "400.0 kHz".into()));
        assert!(!shown(&cx, &app, id!(bus_events_table)).0);
        key(&mut app, &mut cx, id!(bus_view_display));
        key(&mut app, &mut cx, id!(bus_detect));
        settle(&mut cx, &app);
        assert_eq!(shown(&cx, &app, id!(bus_found0_name)), (true, "SSD1306 128×64 · 0x3C · high".into()));
        assert!(inst(&mut cx).bus.screen.is_none());
        key(&mut app, &mut cx, id!(bus_apply0));
        settle(&mut cx, &app);
        assert_eq!(shown(&cx, &app, id!(bus_apply0)).1, "Applied");
        assert_eq!(shown(&cx, &app, id!(bus_screen_note)).1, "On · brightness 81 % · 2 packets");
        assert!(app.panel.widget(&cx, ids!(bus_screen)).as_image().has_texture());
        // Another protocol has other displays.
        key(&mut app, &mut cx, id!(bus_proto));
        key(&mut app, &mut cx, id!(bus_p1));
        let bus = &inst(&mut cx).bus;
        assert!(bus.screen.is_none() && bus.displays.is_empty() && bus.readings.is_empty());
    }

    #[test]
    fn protocols_keep_their_setup_and_pins_share_no_input() {
        let mut b = Inspector::default();
        b.set_level((0.5, 0.2));
        let mut uart = b.setup(Protocol::Uart);
        uart.set("baud", 9600).unwrap();
        b.store(uart);
        assert_eq!((b.config.protocol, b.level()), (Protocol::I2c, (0.5, 0.2)));
        let mut spi = b.setup(Protocol::Spi);
        // MOSI skips the lines that clock and select already read.
        spi.pins[0] = next_input(&spi, 0, Input::Pod, b.level(), true).unwrap();
        assert_eq!(spi.pins[0], PinSource::Logic(3));
        assert_eq!(next_input(&spi, 0, Input::Pod, b.level(), false), Some(PinSource::Logic(0)));
        spi.pins[3] = next_input(&spi, 3, Input::Scope, b.level(), true).unwrap();
        b.configure(spi);
        assert_eq!(b.level(), (0.5, 0.2));
        // A pair starts around zero volts and leaves the single-ended levels alone.
        let mut can = Config::new(Protocol::Can);
        can.pins[0] = next_input(&can, 0, Input::Pair, b.level(), true).unwrap();
        assert_eq!((can.pins[0].label().as_str(), can.pins[0].level()), ("CH1−CH2", Some((0.7, 0.4))));
        b.configure(can);
        assert_eq!(b.level(), (0.5, 0.2));
        b.configure(b.setup(Protocol::Uart));
        assert_eq!((b.config.param("baud"), b.setup(Protocol::Spi)), (9600, spi));
    }

    #[test]
    fn auto_levels_fit_each_input_and_name_a_flat_one() {
        let mut b = Inspector::default();
        let analog = |ch| PinSource::Analog { ch, threshold_v: 1.4, hysteresis_v: 0.1 };
        b.config.pins[..2].copy_from_slice(&[analog(0), analog(1)]);
        let (cx, _app) = crate::panels::panel_app();
        let pool = cx.task_pool();
        b.measure_levels(&pool, [wave([0., 1.8].repeat(20)), wave(vec![3.3; 40]), None, None]).unwrap();
        while !b.drain() {
            std::thread::yield_now();
        }
        let (threshold, hysteresis) = b.config.pins[0].level().unwrap();
        assert!((threshold - 0.9).abs() < 1e-6 && (hysteresis - 0.144).abs() < 1e-6);
        assert_eq!((b.config.pins[1], b.message.as_str()), (analog(1), "No swing to measure on CH2"));
    }
}
