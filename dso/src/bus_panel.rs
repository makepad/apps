use crate::{
    bus_decode::{Config, Parity, Protocol},
    bus_record::Record,
    *,
};
use makepad_widgets::makepad_platform::thread::{Class, FrameJob, TaskPool};
use std::{fs, io::BufWriter, path::PathBuf};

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
    pub message: String,
    pub detail: bool,
    compact: bool,
    revision: u64,
    task: Option<(u64, FrameJob<Result<Completed, String>>)>,
}
pub const ROWS: usize = 4;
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
                    String::new()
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
                self.message.clear();
            }
            Ok(Completed::Found(None)) => self.message = "No matching event".into(),
            Ok(Completed::Saved(path)) => self.message = format!("Saved {}", path.display()),
            Err(e) => {
                self.message = e;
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
    /// The next or previous event, or page of events.
    fn step(&mut self, forward: bool) {
        let Some(count) = self.table.as_ref().map(|r| r.events.len()) else { return };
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
    let s = inst(cx);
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

const EVENT_ROWS: [LiveId; ROWS] = [id!(bus_row0), id!(bus_row1), id!(bus_row2), id!(bus_row3)];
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
const BAUD_RATES: [u32; 12] = [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600, 1_000_000];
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
        let inputs = |analog| if analog { 4 } else { 16 };
        let mut next_line = |i: usize| c.lines[i] = (c.lines[i] + 1) % inputs(c.analog);
        match id {
            id!(bus_data) => next_line(0),
            id!(bus_clock) => next_line(1),
            id!(bus_cs) => next_line(2),
            id!(bus_source) => {
                c.analog = !c.analog;
                c.lines = c.lines.map(|v| v % inputs(c.analog));
            }
            id!(bus_proto) => c.protocol = cycle(&Protocol::ALL, c.protocol),
            id!(bus_threshold_down) => c.threshold -= 0.1,
            id!(bus_threshold_up) => c.threshold += 0.1,
            id!(bus_spi_mode) => c.spi_mode = (c.spi_mode + 1) % 4,
            id!(bus_cs_level) => c.cs_high = !c.cs_high,
            id!(bus_baud) => c.baud = BAUD_RATES.into_iter().find(|v| *v > c.baud).unwrap_or(BAUD_RATES[0]),
            id!(bus_uart_bits) => c.bits = if c.bits == 8 { 5 } else { c.bits + 1 },
            id!(bus_uart_parity) => c.parity = cycle(&[Parity::None, Parity::Even, Parity::Odd], c.parity),
            id!(bus_uart_stop) => c.stops = 3 - c.stops,
            id!(bus_uart_invert) => c.invert = !c.invert,
            id!(bus_keyboard) => self.bus_keypad_open = true,
            id!(bus_config) => self.bus_config_open = !self.bus_config_open,
            id!(bus_prev) => b.step(false),
            id!(bus_next) => b.step(true),
            id!(bus_events) => b.detail = false,
            id!(bus_capture) => {
                self.bus_config_open = false;
                return capture(cx);
            }
            id!(bus_find) => return self.bus_find(cx),
            id!(bus_export) => {
                let pool = cx.task_pool();
                return edit(cx).bus.export(&pool);
            }
            _ => match EVENT_ROWS.iter().position(|row| *row == id) {
                Some(row) => _ = b.select(b.page + row),
                None => return Ok(()),
            },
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
        let compact = self.ui.window(cx, ids!(main_window)).get_inner_size(cx).y < 540.;
        let b = &mut inst(cx).bus;
        if compact != b.compact {
            b.compact = compact;
            b.page = b.page / b.rows() * b.rows();
        }
        let (rows, c, page, selected, detail) = (b.rows(), b.config, b.page, b.selected, b.detail);
        let (table, message) = (b.table.clone(), b.message.clone());
        let config = self.bus_config_open;
        let events = !config && table.is_some();
        let keypad = self.bus_keypad_open && events && !detail;

        let ui = &mut self.panel.ui(cx);
        let height = Size::Fixed(if compact { 96. } else { 134. });
        ui.at(id!(bus_timeline_box)).as_view().set_walk(ui.cx, Walk { height, ..Walk::fill() });
        ui.show(id!(bus_keypad), keypad);
        if keypad {
            let query = ui.at(id!(bus_query)).text();
            ui.text(id!(bus_keypad_value), format_args!("Find   {query}"));
        }
        ui.show(id!(bus_commands), (!detail || config) && !keypad)
            .show(id!(bus_controls), config)
            .show(id!(bus_threshold_row), c.analog)
            .show(id!(bus_uart_settings), c.protocol == Protocol::Uart)
            .show(id!(bus_spi_settings), c.protocol == Protocol::Spi)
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
        let names = match c.protocol {
            Protocol::I2c => ["SDA", "SCL", ""],
            Protocol::Spi => ["MOSI", "SCLK", "CS"],
            Protocol::Uart => ["RX", "", ""],
        };
        for (i, id) in [id!(bus_data), id!(bus_clock), id!(bus_cs)].into_iter().enumerate() {
            let (input, line) = if c.analog { ("CH", c.lines[i] + 1) } else { ("D", c.lines[i]) };
            ui.show(id, i < c.protocol.roles()).text(id, format_args!("{}   {input}{line}", names[i]));
        }
        ui.text(id!(bus_proto), c.protocol.name())
            .text(id!(bus_source), if c.analog { "Analog inputs" } else { "Digital pod" })
            .text(id!(bus_threshold), format_args!("Analog threshold   {}", volts(c.threshold, 3)))
            .text(id!(bus_spi_mode), format_args!("Mode {}  ·  8-bit MSB", c.spi_mode))
            .text(id!(bus_cs_level), if c.cs_high { "Select high" } else { "Select low" })
            .text(id!(bus_baud), format_args!("{} baud", c.baud))
            .text(id!(bus_uart_bits), format_args!("{} bits", c.bits))
            .text(id!(bus_uart_stop), format_args!("{} stop", c.stops))
            .text(id!(bus_uart_parity), format_args!("Parity {}", c.parity.name()))
            .text(id!(bus_uart_invert), if c.invert { "Idle low" } else { "Idle high" });
        let Some(r) = &table else { return };
        for (i, id) in EVENT_ROWS.into_iter().enumerate() {
            let event = r.events.get(page + i).filter(|_| i < rows);
            ui.text_or_hide(id, event.map(|e| format!("{}     {}", seconds(r.time(e.start), 5), e.text())));
        }
        if let Some(e) = r.events.get(selected).filter(|_| detail) {
            let (from, to) = (seconds(r.time(e.start), 5), seconds(r.time(e.end), 5));
            ui.text(id!(bus_event_name), e.text())
                .text(id!(bus_event_time), format_args!("{from} to {to}   ·   {} samples", e.end - e.start + 1));
            ui.at(id!(bus_timeline)).redraw(ui.cx);
        }
        let at = if r.events.is_empty() { 0 } else if detail { selected + 1 } else { page + 1 };
        ui.text(id!(bus_page), format_args!("{at} / {}", r.events.len()));
    }
}
