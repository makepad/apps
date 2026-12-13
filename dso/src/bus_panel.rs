use crate::{
    bus_decode::{Config, Parity, Protocol},
    bus_record::Record,
    *,
};
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle, TaskPool};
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
    task: Option<(u64, TaskHandle<Result<Completed, String>>)>,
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
            pool.submit(Class::Background, job)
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
            let dir =
                if cfg!(target_os = "linux") && std::env::var_os("MAKEPAD_DSO_PANEL").is_some() {
                    std::env::temp_dir().join("makepad-dso-captures")
                } else {
                    std::env::var_os("HOME")
                        .map(PathBuf::from)
                        .unwrap_or_else(std::env::temp_dir)
                        .join("Documents/Makepad DSO")
                };
            let write = || -> std::io::Result<PathBuf> {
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

const EVENT_ROWS: [&[LiveId]; ROWS] = [
    ids!(bus_row0),
    ids!(bus_row1),
    ids!(bus_row2),
    ids!(bus_row3),
];
const HEX_KEYS: [&[LiveId]; 16] = [
    ids!(bus_hex_0),
    ids!(bus_hex_1),
    ids!(bus_hex_2),
    ids!(bus_hex_3),
    ids!(bus_hex_4),
    ids!(bus_hex_5),
    ids!(bus_hex_6),
    ids!(bus_hex_7),
    ids!(bus_hex_8),
    ids!(bus_hex_9),
    ids!(bus_hex_a),
    ids!(bus_hex_b),
    ids!(bus_hex_c),
    ids!(bus_hex_d),
    ids!(bus_hex_e),
    ids!(bus_hex_f),
];
impl App {
    pub fn handle_bus(&mut self, cx: &mut Cx, actions: &Actions) {
        let panel = self.panel.clone();
        let press = |cx: &mut Cx, id: &[LiveId]| panel.button(cx, id).clicked(actions);
        if press(cx, ids!(bus_open)) || press(cx, ids!(bus_back)) {
            self.settings_bus = press(cx, ids!(bus_open));
            self.bus_keypad_open = false;
            self.bus_config_open =
                self.settings_bus && cx.get_global::<Instrument>().bus.table.is_none();
            panel
                .view(cx, ids!(logic_settings))
                .set_scroll_pos(cx, dvec2(0., 0.));
            cx.get_global::<Instrument>().dirty = true;
        }
        if !self.settings_bus || !self.settings_logic {
            return;
        }
        let state = &cx.get_global::<Instrument>().bus;
        if state.table.is_none() || state.detail {
            self.bus_keypad_open = false;
        }
        let field = panel.text_input(cx, ids!(bus_query));
        if press(cx, ids!(bus_keyboard)) {
            self.bus_keypad_open = true;
            cx.get_global::<Instrument>().dirty = true;
            return;
        }
        let keypad_find = self.bus_keypad_open && press(cx, ids!(bus_k_find));
        if self.bus_keypad_open {
            let current = field.text();
            let mut edit = None;
            if let Some(i) = HEX_KEYS.iter().position(|id| press(cx, id)) {
                let one = current
                    .strip_prefix("0x")
                    .filter(|digits| {
                        digits.len() == 1 && digits.bytes().all(|b| b.is_ascii_hexdigit())
                    })
                    .unwrap_or("");
                edit = Some(format!("0x{one}{i:X}"));
            }
            for (id, name) in [
                (ids!(bus_k_error), "error"),
                (ids!(bus_k_nack), "NACK"),
                (ids!(bus_k_address), "Address"),
                (ids!(bus_k_data), "Data"),
                (ids!(bus_k_clear), ""),
            ] {
                if press(cx, id) {
                    edit = Some(name.to_owned());
                }
            }
            if let Some(e) = edit {
                field.set_text(cx, &e);
                cx.get_global::<Instrument>().dirty = true;
            }
            if keypad_find || press(cx, ids!(bus_k_cancel)) {
                self.bus_keypad_open = false;
                cx.get_global::<Instrument>().dirty = true;
            }
            if !keypad_find {
                return;
            }
        }
        let mut c = cx.get_global::<Instrument>().bus.config;
        let toggled = press(cx, ids!(bus_config));
        if toggled {
            self.bus_config_open = !self.bus_config_open;
        }
        if press(cx, ids!(bus_proto)) {
            c.protocol = match c.protocol {
                Protocol::I2c => Protocol::Spi,
                Protocol::Spi => Protocol::Uart,
                Protocol::Uart => Protocol::I2c,
            };
        }
        if press(cx, ids!(bus_source)) {
            c.analog = !c.analog;
            let n = if c.analog { 4 } else { 16 };
            c.lines = c.lines.map(|v| v % n);
        }
        for (i, id) in [ids!(bus_data), ids!(bus_clock), ids!(bus_cs)]
            .into_iter()
            .enumerate()
        {
            if press(cx, id) {
                c.lines[i] = (c.lines[i] + 1) % if c.analog { 4 } else { 16 };
            }
        }
        if press(cx, ids!(bus_threshold_down)) {
            c.threshold -= 0.1;
        }
        if press(cx, ids!(bus_threshold_up)) {
            c.threshold += 0.1;
        }
        if press(cx, ids!(bus_spi_mode)) {
            c.spi_mode = (c.spi_mode + 1) % 4;
        }
        if press(cx, ids!(bus_cs_level)) {
            c.cs_high = !c.cs_high;
        }
        if press(cx, ids!(bus_baud)) {
            let rates = [
                1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600,
                1_000_000,
            ];
            c.baud = rates
                .iter()
                .copied()
                .find(|v| *v > c.baud)
                .unwrap_or(rates[0]);
        }
        if press(cx, ids!(bus_uart_bits)) {
            c.bits = if c.bits == 8 { 5 } else { c.bits + 1 };
        }
        if press(cx, ids!(bus_uart_parity)) {
            c.parity = match c.parity {
                Parity::None => Parity::Even,
                Parity::Even => Parity::Odd,
                Parity::Odd => Parity::None,
            };
        }
        if press(cx, ids!(bus_uart_stop)) {
            c.stops = 3 - c.stops;
        }
        if press(cx, ids!(bus_uart_invert)) {
            c.invert = !c.invert;
        }
        let changed = c != cx.get_global::<Instrument>().bus.config;
        cx.get_global::<Instrument>().bus.configure(c);
        let result = if press(cx, ids!(bus_capture)) {
            self.bus_config_open = false;
            Some(capture(cx))
        } else if keypad_find || press(cx, ids!(bus_find)) {
            let q = panel.text_input(cx, ids!(bus_query)).text();
            let pool = cx.task_pool();
            Some(cx.get_global::<Instrument>().bus.search(&pool, q))
        } else if press(cx, ids!(bus_export)) {
            let pool = cx.task_pool();
            Some(cx.get_global::<Instrument>().bus.export(&pool))
        } else {
            None
        };
        let started = result.is_some();
        if let Some(Err(e)) = result {
            cx.get_global::<Instrument>().bus.message = e;
        }
        let prev = press(cx, ids!(bus_prev));
        let next = press(cx, ids!(bus_next));
        let back = press(cx, ids!(bus_events));
        let row = EVENT_ROWS.iter().position(|id| press(cx, id));
        let s = cx.get_global::<Instrument>();
        let b = &mut s.bus;
        let rows = b.rows();
        if back {
            b.detail = false;
        }
        if let Some(i) = row {
            b.select(b.page + i);
        }
        if let Some(r) = &b.table {
            if prev || next {
                if b.detail {
                    let i = if prev {
                        b.selected.saturating_sub(1)
                    } else {
                        b.selected.saturating_add(1)
                    };
                    b.select(i);
                } else if prev {
                    b.page = b.page.saturating_sub(rows);
                } else if b.page + rows < r.events.len() {
                    b.page += rows;
                }
            }
        }
        s.dirty |= changed || toggled || started || prev || next || back || row.is_some();
    }
    pub fn show_bus(&self, cx: &mut Cx) {
        let size = self.ui.window(cx, ids!(main_window)).get_inner_size(cx);
        let s = cx.get_global::<Instrument>();
        let b = &mut s.bus;
        let compact = size.y < 540.;
        if compact != b.compact {
            b.compact = compact;
            b.page = b.page / b.rows() * b.rows();
        }
        let rows = b.rows();
        let c = b.config;
        let table = b.table.clone();
        let page = b.page;
        let selected = b.selected;
        let detail = b.detail;
        let message = b.message.clone();
        let config = self.bus_config_open;
        let keypad = self.bus_keypad_open && table.is_some() && !detail && !config;
        let visible =
            |cx: &mut Cx, id: &[LiveId], on| self.panel.widget(cx, id).set_visible(cx, on);
        let label = |cx: &mut Cx, id: &[LiveId], s: &str| self.panel.widget(cx, id).set_text(cx, s);
        self.panel.view(cx, ids!(bus_timeline_box)).set_walk(
            cx,
            Walk {
                height: Size::Fixed(if compact { 96. } else { 134. }),
                ..Walk::fill()
            },
        );
        visible(cx, ids!(bus_keypad), keypad);
        if keypad {
            let text = self.panel.text_input(cx, ids!(bus_query)).text();
            label(cx, ids!(bus_keypad_value), &format!("Find   {text}"));
        }
        visible(cx, ids!(bus_commands), (!detail || config) && !keypad);
        visible(cx, ids!(bus_status), !message.is_empty());
        visible(cx, ids!(bus_controls), config);
        visible(cx, ids!(bus_threshold_row), c.analog);
        visible(cx, ids!(bus_uart_settings), c.protocol == Protocol::Uart);
        visible(cx, ids!(bus_spi_settings), c.protocol == Protocol::Spi);
        visible(
            cx,
            ids!(bus_events_table),
            !config && table.is_some() && !detail && !keypad,
        );
        visible(cx, ids!(bus_detail), !config && table.is_some() && detail);
        visible(
            cx,
            ids!(bus_navigation),
            !keypad && !config && table.is_some(),
        );
        let pin = table
            .as_ref()
            .map(|r| {
                format!(
                    "{} · {} · record {}",
                    r.config.protocol.name(),
                    r.source,
                    r.hardware
                )
            })
            .unwrap_or_else(|| "Bus decode".into());
        label(cx, ids!(bus_title), &pin);
        let short = message
            .strip_prefix("Saved ")
            .and_then(|p| std::path::Path::new(p).file_name())
            .map(|f| format!("Saved {}", f.to_string_lossy()));
        label(cx, ids!(bus_status), short.as_deref().unwrap_or(&message));
        label(cx, ids!(bus_proto), c.protocol.name());
        label(
            cx,
            ids!(bus_source),
            if c.analog {
                "Analog inputs"
            } else {
                "Digital pod"
            },
        );
        let names = match c.protocol {
            Protocol::I2c => ["SDA", "SCL", ""],
            Protocol::Spi => ["MOSI", "SCLK", "CS"],
            Protocol::Uart => ["RX", "", ""],
        };
        for (i, id) in [ids!(bus_data), ids!(bus_clock), ids!(bus_cs)]
            .into_iter()
            .enumerate()
        {
            visible(cx, id, i < c.protocol.roles());
            let input = if c.analog {
                format!("CH{}", c.lines[i] + 1)
            } else {
                format!("D{}", c.lines[i])
            };
            label(cx, id, &format!("{}   {input}", names[i]));
        }
        label(
            cx,
            ids!(bus_threshold),
            &format!("Analog threshold   {}", volts(c.threshold, 3)),
        );
        label(
            cx,
            ids!(bus_spi_mode),
            &format!("Mode {}  ·  8-bit MSB", c.spi_mode),
        );
        label(
            cx,
            ids!(bus_cs_level),
            if c.cs_high {
                "Select high"
            } else {
                "Select low"
            },
        );
        label(cx, ids!(bus_baud), &format!("{} baud", c.baud));
        label(cx, ids!(bus_uart_bits), &format!("{} bits", c.bits));
        label(cx, ids!(bus_uart_stop), &format!("{} stop", c.stops));
        label(
            cx,
            ids!(bus_uart_parity),
            &format!("Parity {}", c.parity.name()),
        );
        label(
            cx,
            ids!(bus_uart_invert),
            if c.invert { "Idle low" } else { "Idle high" },
        );
        if let Some(r) = &table {
            for (i, id) in EVENT_ROWS.iter().enumerate() {
                let e = r.events.get(page + i).filter(|_| i < rows);
                visible(cx, id, e.is_some());
                if let Some(e) = e {
                    label(
                        cx,
                        id,
                        &format!("{}     {}", seconds(r.time(e.start), 5), e.text()),
                    );
                }
            }
            if let Some(e) = r.events.get(selected).filter(|_| detail) {
                label(cx, ids!(bus_event_name), &e.text());
                label(
                    cx,
                    ids!(bus_event_time),
                    &format!(
                        "{} to {}   ·   {} samples",
                        seconds(r.time(e.start), 5),
                        seconds(r.time(e.end), 5),
                        e.end - e.start + 1
                    ),
                );
                self.panel.widget(cx, ids!(bus_timeline)).redraw(cx);
            }
            label(
                cx,
                ids!(bus_page),
                &format!(
                    "{} / {}",
                    if r.events.is_empty() {
                        0
                    } else if detail {
                        selected + 1
                    } else {
                        page + 1
                    },
                    r.events.len()
                ),
            );
        }
    }
}
