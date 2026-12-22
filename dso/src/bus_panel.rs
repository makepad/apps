use crate::{
    bus_decode::{Config, Event, Parity, Protocol},
    bus_record::Record,
    panel_state::Text,
    *,
};
use makepad_widgets::{makepad_platform::thread::{Class, FrameJob, TaskPool}, makepad_script::*};
use std::{fs, io::BufWriter, path::PathBuf};

type EventLine = Text<(f64, Event)>;
type Input = Text<(&'static str, bool, u8)>;

/// `mod.dso.state.bus`.
#[derive(ScriptState)]
pub struct BusState {
    /// What fills the page: "settings", "keypad", "events", "event", or nothing before a capture.
    page: &'static str,
    title: Text<Option<(&'static str, &'static str, u64)>>,
    message: Arc<str>,
    typed: Arc<str>,
    protocol: &'static str,
    analog: bool,
    /// The inputs the protocol uses.
    input1: Input,
    input2: Option<Input>,
    input3: Option<Input>,
    threshold: Text<f64>,
    spi_mode: u8,
    select_high: bool,
    baud: u32,
    bits: u8,
    stops: u8,
    parity: &'static str,
    idle_low: bool,
    row1: Option<EventLine>,
    row2: Option<EventLine>,
    row3: Option<EventLine>,
    row4: Option<EventLine>,
    event: Option<Text<Event>>,
    time: Option<Text<(f64, f64, usize)>>,
    position: Text<(usize, usize)>,
}

/// `mod.dso.send.bus`.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum BusCmd {
    #[pick] Open,
    Close,
    /// Shows or hides the inputs and format.
    Settings,
    Protocol,
    Source,
    #[live(1)] Input(u32),
    #[live(false)] Threshold(bool),
    SpiMode,
    SelectLevel,
    Baud,
    Bits,
    Stops,
    Parity,
    Invert,
    Capture,
    #[live(Default::default())] Type(String),
    #[live(false)] Keypad(bool),
    #[live(0)] Digit(u32),
    Find,
    Export,
    // The next or previous event or page of them.
    #[live(false)] Step(bool),
    #[live(1)] Row(u32),
    Events,
}

/// The settings after `cmd`.
fn configured(cmd: &BusCmd, mut c: Config) -> Config {
    let inputs = |analog| if analog { 4 } else { 16 };
    match *cmd {
        BusCmd::Protocol => c.protocol = match c.protocol {
            Protocol::I2c => Protocol::Spi,
            Protocol::Spi => Protocol::Uart,
            Protocol::Uart => Protocol::I2c,
        },
        BusCmd::Source => {
            c.analog = !c.analog;
            c.lines = c.lines.map(|line| line % inputs(c.analog));
        }
        BusCmd::Input(role) => if let Some(line) = (role as usize).checked_sub(1).and_then(|i| c.lines.get_mut(i)) {
            *line = (*line + 1) % inputs(c.analog);
        },
        BusCmd::Threshold(up) => c.threshold += if up { 0.1 } else { -0.1 },
        BusCmd::SpiMode => c.spi_mode = (c.spi_mode + 1) % 4,
        BusCmd::SelectLevel => c.cs_high = !c.cs_high,
        BusCmd::Baud => {
            const RATES: [u32; 12] = [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600, 1_000_000];
            c.baud = RATES.into_iter().find(|rate| *rate > c.baud).unwrap_or(RATES[0]);
        }
        BusCmd::Bits => c.bits = if c.bits == 8 { 5 } else { c.bits + 1 },
        BusCmd::Stops => c.stops = 3 - c.stops,
        BusCmd::Parity => c.parity = match c.parity { Parity::None => Parity::Even, Parity::Even => Parity::Odd, Parity::Odd => Parity::None },
        BusCmd::Invert => c.invert = !c.invert,
        _ => {}
    }
    c
}

/// `typed` after the keypad's hex key: a second digit completes the byte, a third starts another.
fn typed_digit(typed: &str, digit: u32) -> String {
    let first = typed.strip_prefix("0x").filter(|digits| digits.len() == 1 && digits.bytes().all(|b| b.is_ascii_hexdigit())).unwrap_or("");
    format!("0x{first}{:X}", digit & 15)
}

enum Completed {
    Decoded(Record),
    Found(Option<usize>),
    Saved(PathBuf),
}
#[derive(Default)]
pub struct Inspector {
    pub config: Config,
    pub table: Option<Arc<Record>>,
    pub selected: usize,
    pub page: usize,
    pub query: String,
    pub message: Arc<str>,
    pub detail: bool,
    /// What the user is about to search for.
    typed: Arc<str>,
    compact: bool,
    revision: u64,
    task: Option<(u64, FrameJob<Result<Completed, String>>)>,
}
pub const ROWS: usize = 4;
impl Inspector {
    /// A low window shows fewer rows.
    pub(super) fn set_compact(&mut self, compact: bool) {
        if self.compact != compact {
            self.compact = compact;
            self.page = self.page / self.rows() * self.rows();
        }
    }
    fn step(&mut self, next: bool) {
        let Some(count) = self.table.as_ref().map(|r| r.events.len()) else { return };
        let rows = self.rows();
        if self.detail {
            self.select(if next { self.selected.saturating_add(1) } else { self.selected.saturating_sub(1) });
        } else if !next {
            self.page = self.page.saturating_sub(rows);
        } else if self.page + rows < count {
            self.page += rows;
        }
    }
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
    pub fn configure(&mut self, c: Config) {
        if self.config == c {
            return;
        }
        self.config = c;
        self.revision = self.revision.wrapping_add(1);
        self.table = None;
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
        if self.task.is_some() {
            return Err("Bus analysis is busy".into());
        }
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
            Ok(Completed::Decoded(r)) => {
                self.message = if r.events.is_empty() {
                    "No complete bus traffic found".into()
                } else {
                    "".into()
                };
                self.table = Some(Arc::new(r));
                self.page = 0;
                self.selected = 0;
                self.detail = false;
            }
            Ok(Completed::Found(Some(i))) => {
                self.page = i / self.rows() * self.rows();
                self.selected = i;
                self.detail = true;
                self.message = "".into();
            }
            Ok(Completed::Found(None)) => self.message = "No matching event".into(),
            Ok(Completed::Saved(path)) => self.message = format!("Saved {}", path.display()).into(),
            Err(e) => {
                self.message = e.into();
            }
        }
        true
    }
    pub fn select(&mut self, i: usize) -> bool {
        if self.table.as_ref().is_none_or(|r| i >= r.events.len()) {
            return false;
        }
        self.selected = i;
        self.page = i / self.rows() * self.rows();
        self.detail = true;
        true
    }
    pub fn search(&mut self, pool: &TaskPool, query: String) -> Result<(), String> {
        let table = self.table.clone().ok_or("Capture a bus record first")?;
        let count = table.events.len();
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
                let e = table.events[i];
                if key == "error" {
                    !e.error.is_empty()
                } else {
                    e.text().to_ascii_lowercase().contains(&key)
                }
            });
            Ok(Completed::Found(found))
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

pub fn capture(cx: &mut Cx) -> Result<(), String> {
    let pool = cx.task_pool();
    let s = cx.get_global::<Instrument>();
    let c = s.bus.config;
    let frames = s.channel_frames();
    let logic = s.capture.as_ref().ok_or("Acquisition unavailable")?.logic();
    s.bus.start(&pool, "Decoding captured samples…", move || {
        Record::capture(c, frames, logic).map(Completed::Decoded)
    })?;
    s.bus.table = None;
    s.bus.detail = false;
    s.dirty = true;
    Ok(())
}

impl App {
    pub(super) fn bus_state(&self, s: &Instrument) -> BusState {
        let b = &s.bus;
        let c = b.config;
        let table = b.table.as_deref();
        let names = match c.protocol {
            Protocol::I2c => ["SDA", "SCL", ""],
            Protocol::Spi => ["MOSI", "SCLK", "CS"],
            Protocol::Uart => ["RX", "", ""],
        };
        let input = |role: usize| Text((names[role], c.analog, c.lines[role]),
            |(name, analog, line)| if analog { format!("{name}   CH{}", line + 1) } else { format!("{name}   D{line}") });
        let row = |i: usize| table.and_then(|r| r.events.get(b.page + i).map(|e| Text((r.time(e.start), *e), |(t, e): (f64, Event)| format!("{}     {}", seconds(t, 5), e.text()))))
            .filter(|_| i < b.rows());
        let event = table.and_then(|r| r.events.get(b.selected)).filter(|_| b.detail);
        let count = table.map_or(0, |r| r.events.len());
        BusState {
            page: if self.bus_config_open { "settings" } else if table.is_none() { "" } else if b.detail { "event" }
                else if self.bus_keypad_open { "keypad" } else { "events" },
            title: Text(table.map(|r| (r.config.protocol.name(), r.source, r.hardware)),
                |record| record.map_or_else(|| "Bus decode".into(), |(protocol, source, record)| format!("{protocol} · {source} · record {record}"))),
            message: match b.message.strip_prefix("Saved ").and_then(|path| std::path::Path::new(path).file_name()) {
                Some(file) => format!("Saved {}", file.to_string_lossy()).into(),
                None => b.message.clone(),
            },
            typed: b.typed.clone(),
            protocol: c.protocol.name(),
            analog: c.analog,
            input1: input(0),
            input2: (c.protocol.roles() > 1).then(|| input(1)),
            input3: (c.protocol.roles() > 2).then(|| input(2)),
            threshold: Text(c.threshold, |v| format!("Analog threshold   {}", volts(v, 3))),
            spi_mode: c.spi_mode,
            select_high: c.cs_high,
            baud: c.baud,
            bits: c.bits,
            stops: c.stops,
            parity: c.parity.name(),
            idle_low: c.invert,
            row1: row(0), row2: row(1), row3: row(2), row4: row(3),
            event: event.map(|e| Text(*e, Event::text)),
            time: event.zip(table).map(|(e, r)| Text((r.time(e.start), r.time(e.end), e.end - e.start + 1),
                |(from, to, samples)| format!("{} to {}   ·   {samples} samples", seconds(from, 5), seconds(to, 5)))),
            position: Text((if count == 0 { 0 } else if b.detail { b.selected + 1 } else { b.page + 1 }, count), |(at, count)| format!("{at} / {count}")),
        }
    }

    pub(super) fn bus_command(&mut self, cx: &mut Cx, cmd: &BusCmd) {
        if matches!(cmd, BusCmd::Open | BusCmd::Close) {
            self.settings_bus = *cmd == BusCmd::Open;
            self.bus_keypad_open = false;
            self.panel.view(cx, ids!(logic_settings)).set_scroll_pos(cx, dvec2(0., 0.));
        }
        let pool = cx.task_pool();
        let s = cx.get_global::<Instrument>();
        s.dirty = true;
        if *cmd == BusCmd::Open { self.bus_config_open = s.bus.table.is_none(); }
        if !self.settings_bus || !self.settings_logic { return; }
        let b = &mut s.bus;
        if b.table.is_none() || b.detail { self.bus_keypad_open = false; }
        let result = match *cmd {
            BusCmd::Open | BusCmd::Close => Ok(()),
            BusCmd::Settings => { self.bus_config_open = !self.bus_config_open; Ok(()) }
            BusCmd::Capture => { self.bus_config_open = false; capture(cx) }
            BusCmd::Type(ref text) => { b.typed = text.as_str().into(); Ok(()) }
            BusCmd::Keypad(open) => { self.bus_keypad_open = open; Ok(()) }
            BusCmd::Digit(digit) => { b.typed = typed_digit(&b.typed, digit).into(); Ok(()) }
            BusCmd::Find => { self.bus_keypad_open = false; b.search(&pool, b.typed.to_string()) }
            BusCmd::Export => b.export(&pool),
            BusCmd::Step(next) => { b.step(next); Ok(()) }
            BusCmd::Row(row) => { b.select(b.page + (row as usize).saturating_sub(1)); Ok(()) }
            BusCmd::Events => { b.detail = false; Ok(()) }
            _ => { b.configure(configured(cmd, b.config)); Ok(()) }
        };
        if let Err(error) = result { cx.get_global::<Instrument>().bus.message = error.into(); }
    }
}

#[test]
fn bus_settings_cycle_within_what_the_source_offers() {
    use BusCmd as C;
    let digital = Config { protocol: Protocol::I2c, analog: false, lines: [15, 6, 2], threshold: 1.5, spi_mode: 3, cs_high: false,
        baud: 1_000_000, bits: 8, parity: Parity::Odd, stops: 1, invert: false };
    let analog = configured(&C::Source, digital);
    assert_eq!((analog.analog, analog.lines), (true, [3, 2, 2]));
    assert_eq!([configured(&C::Input(1), digital).lines, configured(&C::Input(1), analog).lines, configured(&C::Input(4), analog).lines],
        [[0, 6, 2], [0, 2, 2], [3, 2, 2]]);
    let all = [C::Protocol, C::SpiMode, C::Baud, C::Bits, C::Stops, C::Parity, C::SelectLevel, C::Invert].iter().fold(digital, |c, cmd| configured(cmd, c));
    assert_eq!(all, Config { protocol: Protocol::Spi, spi_mode: 0, baud: 1200, bits: 5, stops: 2, parity: Parity::None, cs_high: true, invert: true, ..digital });
    assert_eq!(configured(&C::Find, digital), digital);
}

#[test]
fn the_keypad_types_whole_bytes() {
    assert_eq!([("", 4), ("0x4", 10), ("0x4A", 7), ("error", 15)].map(|(typed, digit)| typed_digit(typed, digit)), ["0x4", "0x4A", "0x7", "0xF"]);
}
