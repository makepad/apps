//! The audio view of the USB pane: which streams are shown and how, and what the monitor plays
//! where. The work is the engine's; here nothing waits.
#![forbid(unsafe_code)]
use super::*;
use crate::{
    usb_audio::{Act, AudioLink, Ending, Engine, Event, Fault, Key, Picture, Reading, Setup, LANES},
    usb_audio_meter::COLUMNS,
    usb_audio_sim::{Clock, RearPort, SimHub, ENODATA, ENOENT},
    usb_gadget_link::HardwareAudio,
};
use makepad_os_dwc3_gadget::{
    audio_monitor::{AudioDevice, Mix, MonitorRequest, MonitorStatus, OutputStatus},
    audio_tap::{StreamInfo, StreamSource},
    port::{EAGAIN, EBUSY, EINVAL, ENODEV, EPERM},
};
use std::{collections::VecDeque, fmt::{self, Write}, sync::Arc};

/// How the spectrum is drawn: now, as a history from above, or as one in perspective.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Graph {
    #[default]
    Spectrum,
    Waterfall,
    Ridges,
}
pub const GRAPHS: [(LiveId, Graph); 3] = [
    (id!(usb_audio_spectrum), Graph::Spectrum),
    (id!(usb_audio_waterfall), Graph::Waterfall),
    (id!(usb_audio_ridges), Graph::Ridges),
];
/// What a narrow pane shows beside the plots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Sources,
    Monitor,
}
pub const TABS: [(LiveId, Tab); 2] = [(id!(usb_audio_tab_sources), Tab::Sources), (id!(usb_audio_tab_monitor), Tab::Monitor)];
pub const MIXES: [(LiveId, Mix); 4] = [
    (id!(usb_audio_left), Mix::Left),
    (id!(usb_audio_right), Mix::Right),
    (id!(usb_audio_sum), Mix::Sum),
    (id!(usb_audio_difference), Mix::Difference),
];
const SPANS_MS: [u32; 3] = [5, 20, 100];
/// What a full-scale signal makes at the generator's BNC, in mVpp.
const LEVELS_MV: [u32; 10] = [50, 100, 200, 500, 1000, 2000, 3000, 5000, 7000, 10_000];
const SAFE_LEVEL: usize = 4;

/// What the monitor is to play on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outputs {
    pub generator: bool,
    level: usize,
    pub mix: Mix,
    /// The front sound card, or 0.
    pub card: u32,
    /// The offset DAC and a core of its own, by the user's choice.
    pub direct: bool,
    pub pinned: bool,
}
impl Default for Outputs {
    fn default() -> Self {
        Self { generator: true, level: SAFE_LEVEL, mix: Mix::Sum, card: 0, direct: false, pinned: false }
    }
}
impl Outputs {
    pub fn level_mv(&self) -> u32 {
        LEVELS_MV[self.level]
    }
    /// `None` when there is no output. `probe` is the test tone's verdict on the wave table: where
    /// it does not play on through its updates, each sample goes to the offset DAC, which takes a
    /// core. The table is refilled so far ahead that it shares one.
    fn request(&self, stream: u32, probe: u8) -> Option<MonitorRequest> {
        let direct = self.generator && (self.direct || matches!(probe, 2 | 3));
        (self.generator || self.card != 0).then(|| MonitorRequest {
            stream,
            vpp_mv: if self.generator { self.level_mv() } else { 0 },
            mix: self.mix,
            direct,
            shared_core: !(direct || self.generator && self.pinned),
            card: self.card,
            card_stereo: true,
        })
    }
}

/// Rows of the spectrum's history on their way to its texture.
#[derive(Default)]
pub struct Rows {
    data: Vec<f32>,
}
impl Rows {
    /// A pane that is not drawn needs no more than these when it is again.
    const KEPT: usize = 8 * COLUMNS;
    fn push(&mut self, row: &[f32]) {
        if self.data.len() >= Self::KEPT {
            self.data.drain(..COLUMNS);
        }
        self.data.extend_from_slice(row);
    }
    pub fn take(&mut self, mut each: impl FnMut(&[f32])) {
        self.data.chunks_exact(COLUMNS).for_each(&mut each);
        self.data.clear();
    }
}

#[derive(Default)]
pub struct AudioView {
    engine: Option<Engine>,
    /// The workers of the last visit, while they give back what they had.
    ending: Option<Ending>,
    rear: Option<Arc<RearPort>>,
    /// The system image has no audio hub.
    missing: bool,
    pub setup: Setup,
    sent: Option<Setup>,
    /// The user chose streams; until then the first one is shown.
    chosen: bool,
    pub picture: Option<Box<Picture>>,
    /// The picture's plots are not on the screen yet.
    pub fresh: bool,
    /// Changes when the history starts anew.
    pub epoch: u32,
    pub rows: Rows,
    /// The readings as numbers, which change slowly enough to read.
    pub numbers: [Reading; LANES],
    numbers_age: u32,
    pub graph: Graph,
    pub hold: bool,
    pub tab: Tab,
    pub outputs: Outputs,
    /// The stream the monitor plays; `None` is the one in focus.
    source: Option<Key>,
    pub probe_channel: usize,
    /// The monitor was asked to play and has not refused.
    pub playing: bool,
    pub probing: bool,
    /// Calls that wait for the one under way.
    pending: VecDeque<Act>,
    busy: bool,
    /// The stream of a capture that just began, to be shown once it is listed.
    expected: Option<u32>,
    pub note: String,
    /// Changes with each picture, and with what the controls and labels say.
    pub revision: u64,
    pub words: u64,
    /// The rear port forwards a front device.
    forwards: bool,
}
impl AudioView {
    fn changed(&mut self) {
        self.revision += 1;
        self.words += 1;
    }
    /// Once a frame. `simulated` is said of the rear port: its audio is then simulated too.
    pub fn service(&mut self, on: bool, simulated: bool, plays: bool, forwards: bool) {
        if !on {
            return self.leave();
        }
        if self.engine.is_none() && !self.start(simulated) {
            return;
        }
        if let Some(rear) = &self.rear {
            rear.set(plays, forwards);
        }
        self.exchange();
    }
    /// The rear port became another device: its old streams never come back.
    pub fn port_changed(&mut self, forwards: bool) {
        if std::mem::replace(&mut self.forwards, forwards) == forwards {
            return;
        }
        for lane in &mut self.setup.lanes {
            *lane = lane.filter(|l| !of_port(l.source));
        }
        self.source = self.source.filter(|s| !of_port(s.source));
        self.chosen = false;
        self.hold = false;
        self.epoch += 1;
        let first = self.setup.lanes.iter().position(Option::is_some);
        self.focus(first.unwrap_or(0));
        self.changed();
    }
    fn start(&mut self, simulated: bool) -> bool {
        if self.ending.as_ref().is_some_and(|e| !e.over()) || self.missing {
            return false;
        }
        self.ending = None;
        let link = match HardwareAudio::find() {
            Some(link) => AudioLink::Hardware(link),
            // Sound that nobody plays has no place beside a real host.
            None if !simulated => {
                self.missing = true;
                self.say(format_args!("This system image has no USB audio monitor. Update MakepadOS to see and play the streams."));
                return false;
            }
            None => {
                let hub = SimHub::new(Clock::System);
                self.rear = Some(hub.rear.clone());
                AudioLink::Simulated(hub)
            }
        };
        self.engine = Some(Engine::new(link));
        self.sent = None;
        true
    }
    pub fn leave(&mut self) {
        let Some(engine) = self.engine.take() else { return };
        self.ending = Some(engine.end());
        self.rear = None;
        (self.playing, self.probing, self.busy, self.expected, self.fresh) = (false, false, false, None, false);
        self.picture = None;
        self.pending.clear();
        self.note.clear();
        self.changed();
    }
    /// The process stops: wait until the workers have given everything back.
    pub fn finish(&mut self) {
        self.leave();
        if let Some(ending) = self.ending.take() {
            ending.wait();
        }
    }
    pub fn simulated(&self) -> bool {
        self.rear.is_some()
    }
    /// Something plays or is recorded, so the engine has to stay while another view is up.
    pub fn at_work(&self) -> bool {
        self.playing || self.probing || self.busy || self.devices().iter().any(|d| d.capturing)
    }
    fn exchange(&mut self) {
        let Some(mut engine) = self.engine.take() else { return };
        engine.step();
        if self.sent != Some(self.setup) && engine.set(self.setup) {
            self.sent = Some(self.setup);
        }
        while let Some(event) = engine.event() {
            self.answered(event);
        }
        while let Some(picture) = engine.picture() {
            if let Some(old) = self.accept(picture) {
                engine.give_back(old);
            }
        }
        if !self.busy {
            if let Some(&act) = self.pending.front() {
                if engine.act(act) {
                    self.pending.pop_front();
                    self.busy = true;
                }
            }
        }
        self.engine = Some(engine);
    }
    /// Show a new picture; answers the one before it.
    fn accept(&mut self, picture: Box<Picture>) -> Option<Box<Picture>> {
        /// Pictures between two changes of the numbers: a fifth of a second.
        const NUMBERS: u32 = 6;
        if let Some(id) = self.expected {
            if let Some(info) = picture.streams().iter().find(|s| s.id == id) {
                self.expected = None;
                self.show(Key::of(info));
            }
        }
        if !self.chosen && !self.setup.lanes.iter().flatten().any(|l| of_port(l.source)) {
            // The rear port's sound first; a card's only while nothing else is shown.
            let empty = self.setup.lanes == [None; LANES];
            // The list can be from before the port changed; what it was then is over.
            let first = picture.streams().iter().find(|s| match s.source {
                StreamSource::GadgetPlayback => !self.forwards,
                StreamSource::PassthroughOut | StreamSource::PassthroughIn => self.forwards,
                StreamSource::FrontCapture => empty,
                StreamSource::FrontPlayback => false,
            });
            if let Some(info) = first {
                self.show(Key::of(info));
            }
        }
        let slow = self.numbers_age == 0;
        self.numbers_age = (self.numbers_age + 1) % NUMBERS;
        if !self.hold && picture.setup == self.setup {
            if picture.has_row {
                self.rows.push(&picture.row);
            }
            if slow {
                self.numbers = picture.lanes;
            }
            self.fresh = true;
        }
        self.words += u64::from(slow);
        self.revision += 1;
        self.picture.replace(picture)
    }
    fn answered(&mut self, event: Event) {
        match event {
            Event::Done(act, answer) => {
                self.busy = false;
                match act {
                    Act::Capture(..) if answer >= 0 => {
                        self.expected = u32::try_from(answer).ok();
                        self.note.clear();
                    }
                    Act::Monitor(_) if answer < 0 => {
                        // A refused change leaves what played before.
                        self.playing = self.monitor().request.stream != 0;
                        self.refuse(act, answer);
                    }
                    Act::Probe(..) if answer >= 0 => {
                        self.probing = true;
                        self.say(format_args!("Test tone on GEN OUT. Connect it to CH{}.", self.probe_channel + 1));
                    }
                    _ if answer < 0 => self.refuse(act, answer),
                    _ => {}
                }
            }
            Event::Probed(verdict) => {
                self.probing = false;
                let sim = if self.simulated() { "Simulated: " } else { "" };
                let text = match verdict {
                    Ok(1) => "the wave table plays on through its updates. Streaming uses it.",
                    Ok(2) => "the wave table ignores updates. Streaming uses the offset DAC.",
                    Ok(3) => "the wave table pauses for updates. Streaming uses the offset DAC.",
                    Ok(_) => "no test tone in the capture. Connect GEN OUT to the chosen channel and probe again.",
                    #[cfg(any(makepad_os, test))]
                    Err(Fault::ShortRecord) => "this system image ends a record before the second the probe needs. Update MakepadOS to run it.",
                    Err(Fault::NoScope) => "the scope did not deliver a record of the test tone.",
                    Err(Fault::Stopped) => "probe stopped.",
                    Err(Fault::Refused(_)) => "the test tone could not be judged.",
                };
                self.say(format_args!("{sim}{text}"));
            }
        }
        self.changed();
    }
    fn say(&mut self, text: fmt::Arguments) {
        self.note.clear();
        let _ = self.note.write_fmt(text);
        self.changed();
    }
    fn refuse(&mut self, act: Act, answer: i64) {
        let what = match act {
            Act::Capture(..) => "Capture",
            Act::StopCapture(_) => "Stop capture",
            Act::Monitor(_) => "Monitor",
            Act::StopMonitor => "Stop",
            Act::Probe(..) => "Probe",
        };
        self.say(format_args!("{what}: {}", Reason(answer)));
    }

    // ---- what there is ------------------------------------------------------------------------------

    pub fn streams(&self) -> &[StreamInfo] {
        self.picture.as_ref().map_or(&[], |p| p.streams())
    }
    pub fn devices(&self) -> &[AudioDevice] {
        self.picture.as_ref().map_or(&[], |p| p.devices())
    }
    pub fn monitor(&self) -> MonitorStatus {
        self.picture.as_ref().map_or_else(Default::default, |p| p.monitor)
    }
    pub fn lane_of(&self, key: Key) -> Option<usize> {
        self.setup.lanes.iter().position(|l| *l == Some(key))
    }
    /// What the monitor plays, or would. Not what it plays itself: that would feed back.
    fn monitored(&self) -> Option<&StreamInfo> {
        let key = self.source.or(self.setup.lanes[self.setup.focus])?;
        key.find(self.streams()).filter(|s| s.source != StreamSource::FrontPlayback)
    }

    // ---- what the user does -------------------------------------------------------------------------

    /// Give the stream a lane and the focus. With every lane taken it replaces the focused one.
    fn show(&mut self, key: Key) {
        let lane = self.lane_of(key).or_else(|| self.setup.lanes.iter().position(Option::is_none)).unwrap_or(self.setup.focus);
        self.setup.lanes[lane] = Some(key);
        self.focus(lane);
    }
    fn focus(&mut self, lane: usize) {
        if self.setup.focus != lane {
            self.setup.focus = lane;
            self.epoch += 1;
        }
    }
    /// A tap on a stream: show it, then focus it, then take it away.
    pub fn tap_stream(&mut self, key: Key) {
        self.chosen = true;
        self.hold = false;
        match self.lane_of(key) {
            Some(lane) if lane == self.setup.focus => {
                self.setup.lanes[lane] = None;
                self.epoch += 1;
                if let Some(next) = self.setup.lanes.iter().position(Option::is_some) {
                    self.focus(next);
                }
            }
            _ => self.show(key),
        }
        self.numbers_age = 0;
        self.changed();
    }
    /// Start or stop recording from a front device.
    pub fn tap_device(&mut self, dev_id: u32) {
        let Some(device) = self.devices().iter().find(|d| d.dev_id == dev_id) else { return };
        let act = if device.capturing { Act::StopCapture(dev_id) } else { Act::Capture(dev_id, 0) };
        // A second tap before the answer is the same wish.
        if !self.pending.contains(&act) {
            self.pending.push_back(act);
        }
        self.changed();
    }
    /// Only the newest wish for the monitor counts, and stopping comes first.
    fn ask_monitor(&mut self, act: Act) {
        self.pending.retain(|a| matches!(a, Act::Capture(..) | Act::StopCapture(_)));
        if act == Act::StopMonitor { self.pending.push_front(act) } else { self.pending.push_back(act) }
    }
    fn play(&mut self) {
        self.note.clear();
        let Some(stream) = self.monitored().map(|s| s.id) else {
            self.playing = false;
            return self.say(format_args!("Monitor: choose a stream that runs."));
        };
        match self.outputs.request(stream, self.monitor().probe) {
            Some(request) => {
                self.playing = true;
                self.ask_monitor(Act::Monitor(request));
            }
            None => {
                self.stop();
                self.say(format_args!("Monitor: choose GEN OUT or a USB DAC."));
            }
        }
    }
    fn stop(&mut self) {
        self.playing = false;
        self.ask_monitor(Act::StopMonitor);
    }
    fn next_source(&mut self) {
        let keys = self.streams().iter().filter(|s| s.source != StreamSource::FrontPlayback).map(Key::of);
        let after = match self.source {
            None => 0,
            Some(now) => keys.clone().position(|k| k == now).map_or(usize::MAX, |at| at + 1),
        };
        self.source = keys.skip(after).next();
    }
    fn next_card(&mut self) {
        let cards = self.devices().iter().filter(|d| d.playback_channels != 0).map(|d| d.dev_id);
        let after = match self.outputs.card {
            0 => 0,
            now => cards.clone().position(|c| c == now).map_or(usize::MAX, |at| at + 1),
        };
        self.outputs.card = cards.skip(after).next().unwrap_or(0);
    }
    /// True when the button is one of this view's.
    pub fn click(&mut self, id: LiveId) -> bool {
        let before = (self.outputs, self.source);
        if let Some(graph) = choice_of(&GRAPHS, id) {
            self.graph = graph;
        } else if let Some(tab) = choice_of(&TABS, id) {
            self.tab = tab;
        } else if let Some(mix) = choice_of(&MIXES, id) {
            self.outputs.mix = mix;
        } else {
            let o = &mut self.outputs;
            match id {
                id!(usb_audio_span) => {
                    let at = SPANS_MS.iter().position(|s| *s == self.setup.span_ms).map_or(0, |at| at + 1);
                    self.setup.span_ms = SPANS_MS[at % SPANS_MS.len()];
                    self.hold = false;
                }
                id!(usb_audio_hold) => self.hold = !self.hold,
                id!(usb_audio_generator) => o.generator = !o.generator,
                id!(usb_audio_less) => o.level = o.level.saturating_sub(1),
                id!(usb_audio_more) => o.level = (o.level + 1).min(LEVELS_MV.len() - 1),
                id!(usb_audio_direct) => o.direct = !o.direct,
                id!(usb_audio_pinned) => o.pinned = !o.pinned,
                id!(usb_audio_card) => self.next_card(),
                id!(usb_audio_from) => self.next_source(),
                id!(usb_audio_play) if self.playing => self.stop(),
                id!(usb_audio_play) => self.play(),
                id!(usb_audio_probe) if self.probing => self.ask_monitor(Act::StopMonitor),
                id!(usb_audio_probe) => {
                    self.playing = false;
                    self.ask_monitor(Act::Probe(self.outputs.level_mv(), self.probe_channel));
                }
                id!(usb_audio_probe_channel) => self.probe_channel = (self.probe_channel + 1) % 4,
                _ => return false,
            }
        }
        // What plays follows its controls.
        if self.playing && before != (self.outputs, self.source) {
            self.play();
        }
        self.changed();
        true
    }

    // ---- what the controls say ----------------------------------------------------------------------

    fn from_label(&self) -> String {
        match self.source {
            None => "From: in focus".into(),
            Some(key) => match key.find(self.streams()) {
                Some(info) => format!("From: {}", short(stream_name(info, self.devices()))),
                None => "From: ended stream".into(),
            },
        }
    }
    fn card_label(&self) -> String {
        match self.outputs.card {
            0 => "USB DAC: off".into(),
            id => format!("DAC: {}", self.devices().iter().find(|d| d.dev_id == id).map_or("unplugged", |d| short(d.name()))),
        }
    }
    fn level_label(&self) -> String {
        match self.outputs.level_mv() {
            mv @ 0..1000 => format!("{mv} mVpp"),
            mv => format!("{} Vpp", mv / 1000),
        }
    }
    /// How each output does, a line each.
    fn state(&self) -> String {
        let s = self.monitor();
        let mut out = String::new();
        if s.request.stream == 0 {
            out.push_str(match s.probe {
                _ if self.outputs.direct => "Muted · offset DAC",
                0 => "Muted · wave table, not probed yet",
                1 => "Muted · wave table",
                2 | 3 => "Muted · offset DAC, by the probe",
                _ => "Muted · wave table, no tone in the probe",
            });
            return out;
        }
        let mut line = |name: &str, how: &str, o: &OutputStatus| {
            if !out.is_empty() {
                out.push('\n');
            }
            let _ = write!(out, "{name} ");
            let _ = if o.error != 0 {
                write!(out, "{}", Reason(o.error.into()))
            } else if !o.playing {
                write!(out, "waits for a signal")
            } else {
                let ms = 1000. * f64::from(o.backlog) / f64::from(o.rate.max(1));
                write!(out, "{how}{} kHz {:+} ppm · {ms:.0} ms · {} under", f64::from(o.rate) / 1000., o.ppm, o.underruns)
            };
        };
        if s.request.vpp_mv != 0 {
            line("GEN", if s.request.direct { "offset " } else { "table " }, &s.generator);
        }
        if s.request.card != 0 {
            line("DAC", "", &s.card);
        }
        if s.late != 0 || s.pinned {
            let _ = write!(out, "\n{}{} late · {} realigned", if s.pinned { "own core · " } else { "" }, s.late, s.anchors);
        }
        out
    }
}
/// A stream of the rear port, whose host decides when it runs.
fn of_port(source: StreamSource) -> bool {
    matches!(source, StreamSource::GadgetPlayback | StreamSource::PassthroughOut | StreamSource::PassthroughIn)
}
/// Names in a button of the narrow column.
fn short(name: &str) -> &str {
    name.char_indices().nth(19).map_or(name, |(end, _)| name[..end].trim_end())
}

/// An errno of the hub, in the words of its user.
struct Reason(i64);
impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self.0 {
            EBUSY => "the sound card is in use by another app or the forwarded host",
            ENODATA => "GEN OUT has no level calibration here. Set mod.dso.afg_level_cal, or lower the level",
            EINVAL => "this device or level cannot do that",
            ENOENT => "the stream ended",
            ENODEV => "the device is gone",
            EAGAIN => "the front end still starts",
            EPERM => "another app has the device",
            code => return write!(f, "refused ({code})"),
        })
    }
}
/// Whose sound it is.
pub fn stream_name<'a>(info: &StreamInfo, devices: &'a [AudioDevice]) -> &'a str {
    if info.source == StreamSource::GadgetPlayback {
        return "Rear USB host";
    }
    devices.iter().find(|d| d.dev_id == info.device_id).map(AudioDevice::name).filter(|n| !n.is_empty()).unwrap_or("Front device")
}
/// Which way it goes.
pub fn stream_way(source: StreamSource) -> &'static str {
    match source {
        StreamSource::GadgetPlayback => "from host",
        StreamSource::PassthroughOut => "host → device",
        StreamSource::PassthroughIn => "device → host",
        StreamSource::FrontCapture => "captured",
        StreamSource::FrontPlayback => "monitor out",
    }
}

impl App {
    /// Lay the view out for the room it has: columns, or the sources over the plots with tabs.
    pub(super) fn fit_usb_audio(&mut self, cx: &mut Cx, room: Vec2d) {
        const SIDE: f64 = 330.;
        const LIST: f64 = 122.;
        let tab = inst(cx).usb_gadget.audio.tab;
        let stacked = room.x < 760.;
        let tabs = stacked || room.y < 460.;
        let (sources, monitor) = (!tabs || tab == Tab::Sources, !tabs || tab == Tab::Monitor);
        if let Some(mut view) = self.panel.view(cx, ids!(usb_audio)).borrow_mut() {
            view.layout.flow = if stacked { Flow::Down } else { Flow::right() };
        }
        let fill = Walk::fill();
        let side = if stacked { Walk { height: Size::fit(), ..fill } } else { Walk { width: Size::Fixed(SIDE), ..fill } };
        let list = if stacked { Walk { height: Size::Fixed(LIST), ..fill } } else { fill };
        self.panel.view(cx, ids!(usb_audio_side)).set_walk(cx, side);
        self.panel.view(cx, ids!(usb_audio_sources)).set_walk(cx, list);
        self.panel.ui(cx).show(id!(usb_audio_title), !tabs).show(id!(usb_audio_gap), tabs).show(id!(usb_audio_tab_sources), tabs).show(id!(usb_audio_tab_monitor), tabs)
            .show(id!(usb_audio_sources), sources).show(id!(usb_audio_monitor), monitor);
    }
    pub(super) fn show_usb_audio(&mut self, cx: &mut Cx, words: bool) {
        for id in [id!(usb_audio_list), id!(usb_audio_plot)] {
            self.panel.widget(cx, &[id]).redraw(cx);
        }
        if !words {
            return;
        }
        let usb = &inst(cx).usb_gadget;
        let forward = usb.deck.mode == usb_gadget_deck::Mode::Passthrough;
        let a = &usb.audio;
        let (o, setup) = (a.outputs, a.setup);
        let labels = (a.from_label(), a.card_label(), a.level_label(), a.state(), a.note.clone());
        let (graph, tab, hold, playing, probing, channel) = (a.graph, a.tab, a.hold, a.playing, a.probing, a.probe_channel);
        let ui = &mut self.panel.ui(cx);
        ui.choose(&GRAPHS, Some(graph)).choose(&TABS, Some(tab)).choose(&MIXES, Some(o.mix))
            .text(id!(usb_audio_span), format_args!("{} ms", setup.span_ms))
            .active(id!(usb_audio_hold), hold)
            .show(id!(usb_audio_packets), forward)
            .text(id!(usb_audio_from), &labels.0)
            .active(id!(usb_audio_generator), o.generator)
            .text(id!(usb_audio_level), &labels.2)
            .active(id!(usb_audio_direct), o.direct)
            .active(id!(usb_audio_pinned), o.pinned)
            .active(id!(usb_audio_card), o.card != 0)
            .text(id!(usb_audio_card), &labels.1)
            .text(id!(usb_audio_play), if playing { "Stop" } else { "Play" })
            .active(id!(usb_audio_play), playing)
            .text(id!(usb_audio_probe), if probing { "Stop probe" } else { "Hardware Probe" })
            .active(id!(usb_audio_probe), probing)
            .text(id!(usb_audio_probe_channel), format_args!("on CH{}", channel + 1))
            .text(id!(usb_audio_state), &labels.3)
            .text_or_hide(id!(usb_audio_note), (!labels.4.is_empty()).then_some(&labels.4));
    }
}

/// What the audio view shows and plays, for scripts.
pub(super) fn status(vm: &mut ScriptVm) -> ScriptValue {
    struct Now {
        on: bool,
        simulated: bool,
        streams: usize,
        lane: Option<Reading>,
        playing: bool,
        monitor: MonitorStatus,
        state: String,
        note: String,
    }
    let Some(now) = vm.with_cx(|cx| {
        let a = &cx.get_global_ref::<Instrument>()?.usb_gadget.audio;
        let lane = a.picture.as_ref().map(|p| p.lanes[a.setup.focus]).filter(|l| l.live);
        Some(Now {
            on: a.engine.is_some(), simulated: a.simulated(), streams: a.streams().len(), lane, playing: a.playing,
            monitor: a.monitor(), state: a.state(), note: a.note.clone(),
        })
    }) else {
        return NIL;
    };
    let obj = vm.new_object();
    for (key, v) in [(id_lut!(open), now.on), (id_lut!(simulated), now.simulated), (id_lut!(playing), now.playing)] {
        vm.set_value_def(obj, key, v);
    }
    let level = |ch: usize| now.lane.map(|l| l.levels[ch]);
    let tone = now.lane.map(|l| l.tones[0]).unwrap_or_default();
    for (key, v) in [
        (id_lut!(streams), Some(now.streams as f64)),
        (id_lut!(sample_rate), now.lane.map(|l| l.info.format.sample_rate.into())),
        (id_lut!(peak_dbfs), level(0).map(|l| l.peak.into())),
        (id_lut!(rms_dbfs), level(0).map(|l| l.rms.into())),
        (id_lut!(hz), tone.hz.map(f64::from)),
        (id_lut!(thd), tone.thd.map(f64::from)),
        (id_lut!(probe), Some(now.monitor.probe.into())),
    ] {
        vm.set_value_def(obj, key, v.map_or(NIL, ScriptValue::from));
    }
    for (key, s) in [(id_lut!(monitor), &now.state), (id_lut!(message), &now.note)] {
        let v = vm.new_string(s);
        vm.set_value_def(obj, key, v);
    }
    obj.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usb_audio_sim::{HEADSET, MIC, SPEAKERS};

    /// A view on a simulated hub, worked by its own threads until `done`.
    fn until(a: &mut AudioView, done: impl Fn(&AudioView) -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !done(a) {
            assert!(Instant::now() < end, "note {:?}, state {:?}", a.note, a.state());
            a.service(true, true, true, false);
            std::thread::yield_now();
        }
    }
    fn view() -> AudioView {
        let mut a = AudioView::default();
        until(&mut a, |a| a.devices().len() == 3 && a.picture.as_ref().is_some_and(|p| p.lanes[0].live));
        a
    }
    #[test]
    fn the_wave_table_shares_a_core_and_the_offset_dac_takes_one() {
        let mut o = Outputs::default();
        let r = o.request(7, 1).unwrap();
        assert_eq!((r.stream, r.vpp_mv, r.direct, r.shared_core, r.card), (7, 1000, false, true, 0));
        for probe in [2, 3] {
            let r = o.request(7, probe).unwrap();
            assert!(r.direct && !r.shared_core);
        }
        assert!(!o.request(7, 4).unwrap().direct);
        o.pinned = true;
        assert!(!o.request(7, 0).unwrap().shared_core);
        (o.generator, o.card) = (false, 5);
        let r = o.request(7, 2).unwrap();
        assert_eq!((r.vpp_mv, r.direct, r.shared_core, r.card, r.card_stereo), (0, false, true, 5, true));
        o.card = 0;
        assert_eq!(o.request(7, 0), None);
    }
    #[test]
    fn the_first_stream_shows_itself_and_a_capture_joins_it() {
        let mut a = view();
        assert_eq!(a.setup.lanes.map(|l| l.map(|l| l.source)), [Some(StreamSource::GadgetPlayback), None, None, None]);
        a.tap_device(HEADSET);
        a.tap_device(HEADSET);
        assert_eq!(a.pending.len(), 1);
        until(&mut a, |a| a.setup.lanes[1].is_some() && a.picture.as_ref().is_some_and(|p| p.lanes[1].live));
        assert_eq!((a.setup.focus, a.lane_of(a.setup.lanes[1].unwrap())), (1, Some(1)));
        until(&mut a, |a| a.devices()[1].capturing);
        let (rear, voice) = (a.setup.lanes[0].unwrap(), a.setup.lanes[1].unwrap());
        a.tap_stream(rear);
        assert_eq!(a.setup.focus, 0, "a shown stream takes the focus first");
        a.tap_stream(rear);
        assert_eq!((a.setup.lanes[0], a.setup.focus), (None, 1));
        a.tap_stream(voice);
        until(&mut a, |a| a.picture.as_ref().is_some_and(|p| p.setup.lanes == [None; LANES]));
        assert_eq!(a.setup.lanes, [None; LANES], "an empty view stays as the user left it");
        a.tap_device(HEADSET);
        until(&mut a, |a| !a.devices()[1].capturing);
        a.finish();
        assert!(a.engine.is_none() && a.picture.is_none());
    }
    #[test]
    fn the_monitor_follows_its_controls_and_explains_refusals() {
        let mut a = view();
        a.click(id!(usb_audio_play));
        assert!(a.playing);
        until(&mut a, |a| a.monitor().generator.playing);
        assert!(a.state().starts_with("GEN table 48 kHz +3 ppm · 3"), "{}", a.state());
        assert_eq!((a.monitor().request.mix, a.monitor().pinned), (Mix::Sum, false));
        // Changes reach what plays.
        a.click(id!(usb_audio_left));
        a.click(id!(usb_audio_direct));
        until(&mut a, |a| a.monitor().request.direct);
        assert_eq!((a.monitor().request.mix, a.monitor().pinned), (Mix::Left, true));
        assert!(a.state().contains("GEN offset 48 kHz") && a.state().contains("own core"));
        // The headset, then the speakers another app plays on.
        a.click(id!(usb_audio_card));
        until(&mut a, |a| a.monitor().request.card == HEADSET && a.monitor().card.playing);
        until(&mut a, |a| a.streams().iter().any(|s| s.source == StreamSource::FrontPlayback));
        a.click(id!(usb_audio_card));
        until(&mut a, |a| a.monitor().request.card == SPEAKERS);
        assert!(a.state().contains("DAC the sound card is in use"), "{}", a.state());
        a.click(id!(usb_audio_card));
        assert_eq!((a.outputs.card, a.card_label().as_str()), (0, "USB DAC: off"));
        // No calibration above 5 V.
        for _ in 0..4 {
            a.click(id!(usb_audio_more));
        }
        until(&mut a, |a| a.note.contains("afg_level_cal"));
        a.click(id!(usb_audio_play));
        assert!(!a.playing);
        until(&mut a, |a| a.monitor().request.stream == 0);
        assert!(a.state().starts_with("Muted"));
        // Neither output is nothing to play.
        a.click(id!(usb_audio_generator));
        a.click(id!(usb_audio_play));
        assert!(!a.playing && a.note.contains("GEN OUT or a USB DAC"));
        a.finish();
    }
    #[test]
    fn a_forwarded_device_takes_the_lane_of_the_scopes_own_sound() {
        let mut a = view();
        a.tap_device(MIC);
        until(&mut a, |a| a.setup.lanes[1].is_some());
        a.port_changed(true);
        assert_eq!((a.setup.lanes[0], a.setup.focus), (None, 1));
        let end = Instant::now() + Duration::from_secs(5);
        while a.setup.lanes[0].is_none() {
            assert!(Instant::now() < end);
            a.service(true, true, false, true);
            std::thread::yield_now();
        }
        assert_eq!(a.setup.lanes[0].map(|l| l.source), Some(StreamSource::PassthroughOut));
        a.finish();
    }
    #[test]
    fn a_stop_overtakes_what_still_waits() {
        let mut a = view();
        a.busy = true;
        a.tap_device(MIC);
        a.click(id!(usb_audio_play));
        a.click(id!(usb_audio_more));
        assert_eq!(a.pending.len(), 2, "only the newest request waits");
        a.click(id!(usb_audio_play));
        assert_eq!(a.pending, [Act::StopMonitor, Act::Capture(MIC, 0)]);
        a.finish();
    }
    #[test]
    fn a_held_picture_stands_still() {
        let mut a = view();
        a.click(id!(usb_audio_hold));
        a.fresh = false;
        a.rows.take(|_| {});
        let before = a.revision;
        until(&mut a, |a| a.revision > before + 3);
        let mut rows = 0;
        a.rows.take(|_| rows += 1);
        assert_eq!((a.fresh, rows), (false, 0));
        a.click(id!(usb_audio_span));
        assert_eq!((a.hold, a.setup.span_ms), (false, 100));
        a.finish();
    }
    #[test]
    fn a_real_port_without_a_hub_shows_no_made_up_sound() {
        let mut a = AudioView::default();
        a.service(true, false, true, false);
        a.service(true, false, true, false);
        assert!(a.engine.is_none() && a.note.contains("Update MakepadOS"));
    }
}
