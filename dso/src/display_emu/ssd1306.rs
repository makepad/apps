//! SSD1306 and SH1106 monochrome OLED controllers, over I2C or SPI with a D/C line.
#![forbid(unsafe_code)]

use super::*;

/// The SH1106 has 132 columns of memory, the SSD1306 uses the first 128 of these.
const COLUMNS: usize = 132;
const PAGES: usize = 8;
const ROWS: usize = PAGES * 8;
const OFF_PIXEL: Rgb = [4, 6, 10];
/// The yellow rows at the top of a two-colour glass.
const YELLOW_ROWS: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OledModel {
    #[default]
    Ssd1306,
    Sh1106,
}

/// The colour of a lit pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OledTint {
    #[default]
    Cyan,
    White,
    Amber,
    /// The top 16 rows yellow, the others blue.
    YellowBlue,
}

impl OledTint {
    fn color(self, y: usize) -> Rgb {
        match self {
            Self::Cyan => [90, 210, 255],
            Self::White => [240, 246, 255],
            Self::Amber => [255, 176, 40],
            Self::YellowBlue if y < YELLOW_ROWS => [255, 220, 50],
            Self::YellowBlue => [70, 150, 255],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OledConfig {
    pub model: OledModel,
    pub width: u8,
    pub height: u8,
    /// The first segment the glass is wired to: 2 on a 128-pixel SH1106 module.
    pub column_offset: u8,
    /// The glass is mounted with its last segment and row at the top left, as on the common
    /// modules, which their drivers turn upright with segment remap (`A1`) and COM scan (`C8`).
    pub rotated_glass: bool,
    pub i2c_addr: u8,
    pub tint: OledTint,
    pub start: StartState,
}

impl OledConfig {
    /// A 128 by 64 (or 128 by 32) module.
    pub fn ssd1306(height: u8) -> Self {
        Self {
            model: OledModel::Ssd1306,
            width: 128,
            height,
            column_offset: 0,
            rotated_glass: true,
            i2c_addr: 0x3C,
            tint: OledTint::default(),
            start: StartState::default(),
        }
    }

    /// A 128 by 64 module on the middle of the controller's 132 columns.
    pub fn sh1106() -> Self { Self { model: OledModel::Sh1106, column_offset: 2, ..Self::ssd1306(64) } }

    /// A glass that shows all 132 columns.
    pub fn sh1106_132() -> Self { Self { width: 132, column_offset: 0, ..Self::sh1106() } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Addressing { Horizontal, Vertical, Page }

/// The registers a reset sets.
#[derive(Clone)]
struct Registers {
    is_on: bool,
    is_all_lit: bool,
    is_inverted: bool,
    contrast: u8,
    is_segment_remapped: bool,
    is_scan_reversed: bool,
    start_line: u8,
    display_offset: u8,
    /// Rows driven, 16 to 64.
    multiplex: u8,
    is_scrolling: bool,
    addressing: Addressing,
    column_range: (u8, u8),
    page_range: (u8, u8),
    /// Where the page mode's column pointer returns to.
    column_start: u8,
    column: u8,
    page: u8,
    /// A command still short of its parameters.
    command: u8,
    params: [u8; 6],
    params_len: u8,
    params_due: u8,
}

impl Registers {
    fn new(config: &OledConfig, state: StartState) -> Self {
        let ready = state == StartState::Initialised;
        Self {
            is_on: ready,
            is_all_lit: false,
            is_inverted: false,
            contrast: 0x7F,
            is_segment_remapped: ready && config.rotated_glass,
            is_scan_reversed: ready && config.rotated_glass,
            start_line: 0,
            display_offset: 0,
            multiplex: if ready { config.height } else { ROWS as u8 },
            is_scrolling: false,
            addressing: if ready && config.model == OledModel::Ssd1306 { Addressing::Horizontal } else { Addressing::Page },
            column_range: (0, 127),
            page_range: (0, PAGES as u8 - 1),
            column_start: 0,
            column: 0,
            page: 0,
            command: 0,
            params: [0; 6],
            params_len: 0,
            params_due: 0,
        }
    }
}

#[derive(Clone)]
pub struct Oled {
    config: OledConfig,
    registers: Registers,
    /// By page and segment (not column: the remap acts on writes); bit 0 is the page's top row.
    memory: [[u8; COLUMNS]; PAGES],
    packets: u64,
    ignored: u64,
    dirty: Option<DisplayRect>,
}

impl Oled {
    pub fn new(mut config: OledConfig) -> Self {
        let columns = if config.model == OledModel::Ssd1306 { 128 } else { COLUMNS as u8 };
        config.width = config.width.clamp(1, columns);
        config.height = config.height.clamp(1, ROWS as u8);
        config.column_offset = config.column_offset.min(columns - config.width);
        let mut oled = Self {
            registers: Registers::new(&config, config.start),
            config,
            memory: [[0; COLUMNS]; PAGES],
            packets: 0,
            ignored: 0,
            dirty: None,
        };
        oled.mark_all();
        oled
    }

    fn mark_all(&mut self) {
        self.dirty = Some(DisplayRect::new(0, 0, self.config.width as u32, self.config.height as u32));
    }

    fn columns(&self) -> u8 { if self.config.model == OledModel::Ssd1306 { 128 } else { COLUMNS as u8 } }

    /// The segment a column is stored at, and the column a segment is stored from.
    fn remap(&self, column: u8) -> usize {
        (if self.registers.is_segment_remapped { self.columns() - 1 - column } else { column }) as usize
    }

    /// The segment at a pixel column of the glass, and back.
    fn segment_at(&self, x: usize) -> usize {
        let x = if self.config.rotated_glass { self.config.width as usize - 1 - x } else { x };
        x + self.config.column_offset as usize
    }
    fn x_of(&self, segment: usize) -> Option<usize> {
        let x = segment.checked_sub(self.config.column_offset as usize).filter(|&x| x < self.config.width as usize)?;
        Some(if self.config.rotated_glass { self.config.width as usize - 1 - x } else { x })
    }

    /// The memory row a pixel row of the glass shows, `None` when its line is not driven.
    fn memory_row(&self, y: usize) -> Option<usize> {
        let r = &self.registers;
        let com = if self.config.rotated_glass { self.config.height as usize - 1 - y } else { y };
        let multiplex = r.multiplex as usize;
        let line = if r.is_scan_reversed { (ROWS + multiplex - 1 - com) % ROWS } else { com };
        let row = (line + r.display_offset as usize) % ROWS;
        (row < multiplex).then_some((row + r.start_line as usize) % ROWS)
    }

    /// The pixel rows that show part of a memory page.
    fn rows_of_page(&self, page: usize) -> Option<(u32, u32)> {
        let mut rows = (0..self.config.height as usize).filter(|&y| self.memory_row(y).is_some_and(|row| row / 8 == page));
        let first = rows.next()?;
        Some((first as u32, rows.last().unwrap_or(first) as u32))
    }

    fn data(&mut self, bytes: &[u8]) {
        let columns = self.columns();
        let mut pages = 0u8;
        let mut changed: Option<(usize, usize)> = None;
        for &byte in bytes {
            let r = &self.registers;
            let (column, page) = (r.column, r.page);
            let segment = self.remap(column);
            if self.memory[page as usize][segment] != byte {
                self.memory[page as usize][segment] = byte;
                pages |= 1 << page;
                if let Some(x) = self.x_of(segment) {
                    changed = Some(changed.map_or((x, x), |(low, high)| (low.min(x), high.max(x))));
                }
            }
            let r = &mut self.registers;
            let next = |value: u8, (start, end): (u8, u8), count: u8| if value == end { start } else { (value + 1) % count };
            match r.addressing {
                Addressing::Horizontal => {
                    r.column = next(column, r.column_range, columns);
                    if column == r.column_range.1 { r.page = next(page, r.page_range, PAGES as u8) }
                }
                Addressing::Vertical => {
                    r.page = next(page, r.page_range, PAGES as u8);
                    if page == r.page_range.1 { r.column = next(column, r.column_range, columns) }
                }
                // The SH1106 stops at its last column.
                Addressing::Page if column + 1 < columns => r.column = column + 1,
                Addressing::Page if self.config.model == OledModel::Ssd1306 => r.column = r.column_start,
                Addressing::Page => {}
            }
        }
        let Some((left, right)) = changed else { return };
        for page in (0..PAGES).filter(|page| pages >> page & 1 != 0) {
            let Some((top, bottom)) = self.rows_of_page(page) else { continue };
            grow(&mut self.dirty, DisplayRect::spanning((left as u32, top), (right as u32, bottom)));
        }
    }

    fn command(&mut self, byte: u8) {
        let r = &mut self.registers;
        if r.params_len < r.params_due {
            r.params[r.params_len as usize] = byte;
            r.params_len += 1;
            if r.params_len == r.params_due { self.finish_command() }
            return;
        }
        let ssd1306 = self.config.model == OledModel::Ssd1306;
        r.command = byte;
        r.params_len = 0;
        r.params_due = match byte {
            0x20 if ssd1306 => 1,
            0x21 | 0x22 | 0xA3 if ssd1306 => 2,
            0x26 | 0x27 if ssd1306 => 6,
            0x29 | 0x2A if ssd1306 => 5,
            0x8D if ssd1306 => 1,
            0xAD if !ssd1306 => 1,
            0x81 | 0xA8 | 0xD3 | 0xD5 | 0xD9 | 0xDA | 0xDB => 1,
            _ => 0,
        };
        if r.params_due == 0 { self.finish_command() }
    }

    fn finish_command(&mut self) {
        let columns = self.columns();
        let ssd1306 = self.config.model == OledModel::Ssd1306;
        let r = &mut self.registers;
        let [first, second, ..] = r.params;
        match r.command {
            // The data sheet ties these and the page command to page mode, but the controller
            // takes them in every mode, and drivers count on it.
            low @ 0x00..=0x0F => {
                r.column_start = (r.column_start & 0xF0 | low).min(columns - 1);
                r.column = r.column_start;
            }
            high @ 0x10..=0x1F => {
                r.column_start = ((high & 0x0F) << 4 | r.column_start & 0x0F).min(columns - 1);
                r.column = r.column_start;
            }
            0x20 if ssd1306 => match first & 3 {
                0 => r.addressing = Addressing::Horizontal,
                1 => r.addressing = Addressing::Vertical,
                2 => r.addressing = Addressing::Page,
                _ => self.ignored += 1,
            },
            0x21 if ssd1306 => {
                r.column_range = (first & 0x7F, second & 0x7F);
                r.column = r.column_range.0;
            }
            0x22 if ssd1306 => {
                r.page_range = (first & 7, second & 7);
                r.page = r.page_range.0;
            }
            page @ 0xB0..=0xB7 => r.page = page & 7,
            // Timing, power and pin wiring change nothing in the picture.
            0x8D if ssd1306 => {}
            0xAD | 0x30..=0x33 if !ssd1306 => {}
            0xD5 | 0xD9 | 0xDA | 0xDB | 0xE3 => {}
            command => {
                match command {
                    0x2E if ssd1306 => r.is_scrolling = false,
                    0x2F if ssd1306 => r.is_scrolling = true,
                    0x40..=0x7F => r.start_line = command & 0x3F,
                    0x81 => r.contrast = first,
                    0xA0 | 0xA1 => r.is_segment_remapped = command == 0xA1,
                    0xA4 | 0xA5 => r.is_all_lit = command == 0xA5,
                    0xA6 | 0xA7 => r.is_inverted = command == 0xA7,
                    0xA8 => r.multiplex = (first & 0x3F).max(15) + 1,
                    0xAE | 0xAF => r.is_on = command == 0xAF,
                    0xC0..=0xCF => r.is_scan_reversed = command & 8 != 0,
                    0xD3 => r.display_offset = first & 0x3F,
                    _ => {
                        self.ignored += 1;
                        return;
                    }
                }
                self.mark_all();
            }
        }
    }
}

impl DisplayEmulator for Oled {
    fn name(&self) -> &'static str {
        match self.config.model {
            OledModel::Ssd1306 => "SSD1306",
            OledModel::Sh1106 => "SH1106",
        }
    }

    fn dimensions(&self) -> (u32, u32) { (self.config.width as u32, self.config.height as u32) }

    fn reset(&mut self) { *self = Self::new(self.config) }

    fn feed_packet(&mut self, packet: DisplayBusPacket) {
        match packet {
            DisplayBusPacket::I2cWrite { addr, bytes } if addr == self.config.i2c_addr => {
                // A control byte says what follows: bit 6 data or commands, bit 7 one byte and
                // then another control byte, or everything to the end.
                let mut rest = bytes;
                while let [control, payload @ ..] = rest {
                    let len = if control & 0x80 != 0 { payload.len().min(1) } else { payload.len() };
                    let (now, later) = payload.split_at(len);
                    if control & 0x40 != 0 { self.data(now) } else { now.iter().for_each(|&byte| self.command(byte)) }
                    rest = later;
                }
            }
            DisplayBusPacket::SpiTransfer { dc: Some(true), bytes, .. } => self.data(bytes),
            DisplayBusPacket::SpiTransfer { dc: Some(false), bytes, .. } => bytes.iter().for_each(|&byte| self.command(byte)),
            DisplayBusPacket::SpiTransfer { dc: None, .. } => self.ignored += 1,
            // The memory outlives a reset.
            DisplayBusPacket::ResetPulse => {
                self.registers = Registers::new(&self.config, StartState::PowerOn);
                self.mark_all();
            }
            _ => return,
        }
        self.packets += 1;
    }

    fn render_rgba(&self, out: &mut Vec<u8>) {
        let r = &self.registers;
        let mut canvas = Canvas::new(out, self.dimensions(), OFF_PIXEL);
        if !r.is_on { return }
        // The lowest contrast is still readable.
        let level = 96 + (r.contrast as u32 * 159 / 255) as u8;
        for y in 0..self.config.height as usize {
            let Some(row) = self.memory_row(y) else { continue };
            let color = dim(self.config.tint.color(y), level);
            let page = &self.memory[row / 8];
            for x in 0..self.config.width as usize {
                let bit = page[self.segment_at(x)] >> (row % 8) & 1 != 0;
                if r.is_all_lit || bit != r.is_inverted { canvas.fill(x, y, 1, 1, color) }
            }
        }
    }

    fn summary(&self) -> DisplayStateSummary {
        let r = &self.registers;
        let (width, height) = self.dimensions();
        let rows = self.rows_of_page(r.page as usize);
        let window = (r.addressing != Addressing::Page).then(|| {
            let (first, last) = r.column_range;
            let x = [first, last].map(|column| self.x_of(self.remap(column)));
            let y = [r.page_range.0, r.page_range.1].map(|page| self.rows_of_page(page as usize));
            let ([Some(left), Some(right)], [Some(top), Some(bottom)]) = (x, y) else { return None };
            let rect = |x: usize, (first, last)| DisplayRect::spanning((x as u32, first), (x as u32, last));
            Some(rect(left, top).union(rect(right, bottom)))
        }).flatten();
        DisplayStateSummary {
            controller: self.name(),
            width,
            height,
            is_on: r.is_on,
            is_inverted: r.is_inverted,
            brightness: r.contrast,
            packets: self.packets,
            ignored: self.ignored,
            cursor: self.x_of(self.remap(r.column)).zip(rows).map(|(x, (top, _))| (x as u32, top)),
            window,
            details: vec![
                ("Addressing", match r.addressing {
                    Addressing::Horizontal => "horizontal",
                    Addressing::Vertical => "vertical",
                    Addressing::Page => "page",
                }.into()),
                ("Column", r.column.to_string()),
                ("Page", r.page.to_string()),
                ("Start line", r.start_line.to_string()),
                ("Multiplex", r.multiplex.to_string()),
                ("Segment remap", if r.is_segment_remapped { "on" } else { "off" }.into()),
                ("COM scan", if r.is_scan_reversed { "reversed" } else { "normal" }.into()),
                ("All pixels lit", if r.is_all_lit { "yes" } else { "no" }.into()),
                ("Scrolling", if r.is_scrolling { "on (drawn still)" } else { "off" }.into()),
            ],
        }
    }

    fn dirty_rect(&self) -> Option<DisplayRect> { self.dirty }
    fn clear_dirty(&mut self) { self.dirty = None }
    fn boxed_clone(&self) -> Box<dyn DisplayEmulator> { Box::new(self.clone()) }
}
