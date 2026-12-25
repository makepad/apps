//! ST7789, ST7735 and ILI9341 colour TFT controllers over SPI with a D/C line.
#![forbid(unsafe_code)]

use super::*;

const DARK: Rgb = [6, 6, 8];

const SWRESET: u8 = 0x01;
const SLPIN: u8 = 0x10;
const SLPOUT: u8 = 0x11;
const INVOFF: u8 = 0x20;
const INVON: u8 = 0x21;
const DISPOFF: u8 = 0x28;
const DISPON: u8 = 0x29;
const CASET: u8 = 0x2A;
const RASET: u8 = 0x2B;
const RAMWR: u8 = 0x2C;
const MADCTL: u8 = 0x36;
const COLMOD: u8 = 0x3A;
const RAMWRC: u8 = 0x3C;

/// Memory access control: mirror rows, mirror columns, exchange them, blue-green-red order.
const MY: u8 = 0x80;
const MX: u8 = 0x40;
const MV: u8 = 0x20;
const BGR: u8 = 0x08;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TftModel {
    #[default]
    St7789,
    St7735,
    Ili9341,
}

impl TftModel {
    /// Columns and rows of the controller's memory, which can be more than its glass has.
    fn memory_size(self) -> (u16, u16) {
        match self {
            Self::St7789 | Self::Ili9341 => (240, 320),
            Self::St7735 => (132, 162),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TftView {
    /// As the host draws it: the picture turns with the rotation the host sets.
    #[default]
    Upright,
    /// As the bare glass shows it, its first column and row at the top left.
    Glass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TftConfig {
    pub model: TftModel,
    pub width: u16,
    pub height: u16,
    /// Where the glass begins in the controller's memory.
    pub column_offset: u16,
    pub row_offset: u16,
    /// The glass has its colour stripes in blue-green-red order.
    pub bgr_glass: bool,
    /// The glass shows true colours with inversion on, as IPS ones do.
    pub inverted_glass: bool,
    pub view: TftView,
    pub start: StartState,
}

impl TftConfig {
    /// A 240 by 320 IPS module.
    pub fn st7789() -> Self {
        Self {
            model: TftModel::St7789,
            width: 240,
            height: 320,
            column_offset: 0,
            row_offset: 0,
            bgr_glass: false,
            inverted_glass: true,
            view: TftView::default(),
            start: StartState::default(),
        }
    }
    /// The narrow 135 by 240 IPS module.
    pub fn st7789_135x240() -> Self { Self { width: 135, height: 240, column_offset: 52, row_offset: 40, ..Self::st7789() } }
    /// A 128 by 160 module.
    pub fn st7735() -> Self {
        Self { model: TftModel::St7735, width: 128, height: 160, column_offset: 2, row_offset: 1, inverted_glass: false, ..Self::st7789() }
    }
    /// A 240 by 320 module.
    pub fn ili9341() -> Self { Self { model: TftModel::Ili9341, bgr_glass: true, inverted_glass: false, ..Self::st7789() } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PixelFormat { Rgb444, Rgb565, Rgb666 }

/// The registers a reset sets.
#[derive(Clone)]
struct Registers {
    is_awake: bool,
    is_on: bool,
    is_inverted: bool,
    madctl: u8,
    format: PixelFormat,
    columns: (u16, u16),
    rows: (u16, u16),
    cursor: (u16, u16),
    command: u8,
    /// Parameters of the command, or the bytes of a pixel still coming in.
    partial: [u8; 4],
    partial_len: usize,
}

impl Registers {
    fn new(config: &TftConfig, state: StartState) -> Self {
        let ready = state == StartState::Initialised;
        let (columns, rows) = config.model.memory_size();
        Self {
            is_awake: ready,
            is_on: ready,
            is_inverted: ready && config.inverted_glass,
            madctl: if ready && config.bgr_glass { BGR } else { 0 },
            format: if ready { PixelFormat::Rgb565 } else { PixelFormat::Rgb666 },
            columns: (0, columns - 1),
            rows: (0, rows - 1),
            cursor: (0, 0),
            command: 0,
            partial: [0; 4],
            partial_len: 0,
        }
    }
}

#[derive(Clone)]
pub struct TftDisplay {
    config: TftConfig,
    registers: Registers,
    /// The controller's memory by row and column, before rotation, as the host's red, green, blue.
    memory: Vec<Rgb>,
    packets: u64,
    ignored: u64,
    /// The part of the memory written; `is_all_dirty` when the way it is shown changed.
    dirty: Option<DisplayRect>,
    is_all_dirty: bool,
}

impl TftDisplay {
    pub fn new(mut config: TftConfig) -> Self {
        let (columns, rows) = config.model.memory_size();
        config.width = config.width.clamp(1, columns);
        config.height = config.height.clamp(1, rows);
        config.column_offset = config.column_offset.min(columns - config.width);
        config.row_offset = config.row_offset.min(rows - config.height);
        Self {
            registers: Registers::new(&config, config.start),
            config,
            memory: vec![[0; 3]; columns as usize * rows as usize],
            packets: 0,
            ignored: 0,
            dirty: None,
            is_all_dirty: true,
        }
    }

    /// Where the host's column `x` of row `y` is in memory.
    fn memory_position(&self, x: u16, y: u16) -> Option<(u16, u16)> {
        let (columns, rows) = self.config.model.memory_size();
        let madctl = self.registers.madctl;
        let (column, row) = if madctl & MV != 0 { (y, x) } else { (x, y) };
        if column >= columns || row >= rows { return None }
        Some((
            if madctl & MX != 0 { columns - 1 - column } else { column },
            if madctl & MY != 0 { rows - 1 - row } else { row },
        ))
    }

    /// The part of the picture that shows a part of the memory.
    fn on_picture(&self, part: DisplayRect) -> Option<DisplayRect> {
        let clip = |start: u32, len: u32, offset: u16, size: u16| {
            let (offset, size) = (offset as u32, size as u32);
            let (first, end) = (start.max(offset), (start + len).min(offset + size));
            (first < end).then(|| (first - offset, end - 1 - offset))
        };
        let (left, right) = clip(part.x, part.width, self.config.column_offset, self.config.width)?;
        let (top, bottom) = clip(part.y, part.height, self.config.row_offset, self.config.height)?;
        Some(DisplayRect::spanning(self.glass_to_picture(left, top), self.glass_to_picture(right, bottom)))
    }

    /// The rotation bits the picture undoes.
    fn turned(&self) -> u8 {
        if self.config.view == TftView::Upright { self.registers.madctl & (MX | MY | MV) } else { 0 }
    }

    fn glass_to_picture(&self, x: u32, y: u32) -> (u32, u32) {
        let turned = self.turned();
        let x = if turned & MX != 0 { self.config.width as u32 - 1 - x } else { x };
        let y = if turned & MY != 0 { self.config.height as u32 - 1 - y } else { y };
        if turned & MV != 0 { (y, x) } else { (x, y) }
    }

    /// Writes one pixel at the cursor and moves it on through the window.
    fn write_pixel(&mut self, color: Rgb) {
        let (x, y) = self.registers.cursor;
        if let Some((column, row)) = self.memory_position(x, y) {
            let columns = self.config.model.memory_size().0 as usize;
            self.memory[row as usize * columns + column as usize] = color;
            grow(&mut self.dirty, DisplayRect::new(column as u32, row as u32, 1, 1));
        }
        let r = &mut self.registers;
        let next = |value: u16, (start, end): (u16, u16)| if value >= end { start } else { value + 1 };
        r.cursor.0 = next(x, r.columns);
        if x >= r.columns.1 { r.cursor.1 = next(y, r.rows) }
    }

    fn command(&mut self, command: u8) {
        let r = &mut self.registers;
        r.command = command;
        r.partial_len = 0;
        match command {
            SWRESET => *r = Registers::new(&self.config, StartState::PowerOn),
            SLPIN | SLPOUT => r.is_awake = command == SLPOUT,
            INVOFF | INVON => r.is_inverted = command == INVON,
            DISPOFF | DISPON => r.is_on = command == DISPON,
            RAMWR => {
                r.cursor = (r.columns.0, r.rows.0);
                return;
            }
            0x00 | CASET | RASET | MADCTL | COLMOD | RAMWRC => return,
            _ => {
                self.ignored += 1;
                return;
            }
        }
        self.is_all_dirty = true;
    }

    fn data(&mut self, byte: u8) {
        let r = &mut self.registers;
        match r.command {
            RAMWR | RAMWRC => {
                r.partial[r.partial_len] = byte;
                r.partial_len += 1;
                let ([a, b, c, _], len) = (r.partial, r.partial_len);
                // Repeats the high bits below, so full scale is 255.
                let four = |v: u8| (v & 15) * 17;
                let five = |v: u8| (v & 31) << 3 | (v & 31) >> 2;
                let six = |v: u8| v & 0xFC | v >> 6;
                let color = match (r.format, len) {
                    (PixelFormat::Rgb444, 2) => [four(a >> 4), four(a), four(b >> 4)],
                    (PixelFormat::Rgb444, 3) => [four(b), four(c >> 4), four(c)],
                    (PixelFormat::Rgb565, 2) => {
                        let green = a << 5 | (b & 0xE0) >> 3;
                        [five(a >> 3), six(green), five(b)]
                    }
                    (PixelFormat::Rgb666, 3) => [six(a), six(b), six(c)],
                    _ => return,
                };
                if len == 3 || r.format == PixelFormat::Rgb565 { r.partial_len = 0 }
                self.write_pixel(color);
            }
            CASET | RASET if r.partial_len < 4 => {
                r.partial[r.partial_len] = byte;
                r.partial_len += 1;
                let [a, b, c, d] = r.partial;
                let range = (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
                if r.partial_len == 4 && range.0 <= range.1 {
                    if r.command == CASET { r.columns = range } else { r.rows = range }
                }
            }
            MADCTL if r.partial_len == 0 => {
                r.partial_len = 1;
                self.is_all_dirty |= r.madctl != byte;
                r.madctl = byte;
            }
            COLMOD if r.partial_len == 0 => {
                r.partial_len = 1;
                match byte & 7 {
                    3 if self.config.model != TftModel::Ili9341 => r.format = PixelFormat::Rgb444,
                    5 => r.format = PixelFormat::Rgb565,
                    6 => r.format = PixelFormat::Rgb666,
                    _ => self.ignored += 1,
                }
            }
            _ => {}
        }
    }
}

impl DisplayEmulator for TftDisplay {
    fn name(&self) -> &'static str {
        match self.config.model {
            TftModel::St7789 => "ST7789",
            TftModel::St7735 => "ST7735",
            TftModel::Ili9341 => "ILI9341",
        }
    }

    fn dimensions(&self) -> (u32, u32) {
        let (width, height) = (self.config.width as u32, self.config.height as u32);
        if self.turned() & MV != 0 { (height, width) } else { (width, height) }
    }

    fn reset(&mut self) { *self = Self::new(self.config) }

    fn feed_packet(&mut self, packet: DisplayBusPacket) {
        match packet {
            DisplayBusPacket::SpiTransfer { dc: Some(true), bytes, .. } => bytes.iter().for_each(|&byte| self.data(byte)),
            DisplayBusPacket::SpiTransfer { dc: Some(false), bytes, .. } => bytes.iter().for_each(|&byte| self.command(byte)),
            DisplayBusPacket::SpiTransfer { dc: None, .. } => self.ignored += 1,
            // The memory outlives a reset.
            DisplayBusPacket::ResetPulse => {
                self.registers = Registers::new(&self.config, StartState::PowerOn);
                self.is_all_dirty = true;
            }
            _ => return,
        }
        self.packets += 1;
    }

    fn render_rgba(&self, out: &mut Vec<u8>) {
        let r = &self.registers;
        let (width, height) = self.dimensions();
        Canvas::new(out, (width, height), DARK);
        if !r.is_on || !r.is_awake { return }
        let is_swapped = (r.madctl & BGR != 0) != self.config.bgr_glass;
        let is_inverted = r.is_inverted != self.config.inverted_glass;
        let columns = self.config.model.memory_size().0 as usize;
        for y in 0..self.config.height as usize {
            let start = (y + self.config.row_offset as usize) * columns + self.config.column_offset as usize;
            for (x, &color) in self.memory[start..start + self.config.width as usize].iter().enumerate() {
                let [mut red, green, mut blue] = if is_inverted { color.map(|v| !v) } else { color };
                if is_swapped { std::mem::swap(&mut red, &mut blue) }
                let (x, y) = self.glass_to_picture(x as u32, y as u32);
                let at = (y * width + x) as usize * 4;
                out[at..at + 3].copy_from_slice(&[red, green, blue]);
            }
        }
    }

    fn summary(&self) -> DisplayStateSummary {
        let r = &self.registers;
        let (width, height) = self.dimensions();
        let pixel = |(x, y): (u16, u16)| self.memory_position(x, y).map(|(x, y)| (x as u32, y as u32));
        let (columns, rows) = self.config.model.memory_size();
        let (last_x, last_y) = if r.madctl & MV != 0 { (rows - 1, columns - 1) } else { (columns - 1, rows - 1) };
        let window = pixel((r.columns.0, r.rows.0)).zip(pixel((r.columns.1.min(last_x), r.rows.1.min(last_y))));
        let turn = match r.madctl & (MX | MY | MV) {
            0 => "none",
            flags if flags == MX | MV => "90°",
            flags if flags == MX | MY => "180°",
            flags if flags == MY | MV => "270°",
            _ => "mirrored",
        };
        DisplayStateSummary {
            controller: self.name(),
            width,
            height,
            is_on: r.is_on && r.is_awake,
            is_inverted: r.is_inverted,
            brightness: 255,
            packets: self.packets,
            ignored: self.ignored,
            cursor: pixel(r.cursor).and_then(|(x, y)| self.on_picture(DisplayRect::new(x, y, 1, 1))).map(|at| (at.x, at.y)),
            window: window.and_then(|(a, b)| self.on_picture(DisplayRect::spanning(a, b))),
            details: vec![
                ("Columns", format!("{} to {}", r.columns.0, r.columns.1)),
                ("Rows", format!("{} to {}", r.rows.0, r.rows.1)),
                ("Rotation", turn.into()),
                ("Colour order", if r.madctl & BGR != 0 { "BGR" } else { "RGB" }.into()),
                ("Pixel format", match r.format {
                    PixelFormat::Rgb444 => "RGB444",
                    PixelFormat::Rgb565 => "RGB565",
                    PixelFormat::Rgb666 => "RGB666",
                }.into()),
                ("Sleep", if r.is_awake { "out" } else { "in" }.into()),
            ],
        }
    }

    fn dirty_rect(&self) -> Option<DisplayRect> {
        let (width, height) = self.dimensions();
        if self.is_all_dirty { return Some(DisplayRect::new(0, 0, width, height)) }
        self.on_picture(self.dirty?)
    }
    fn clear_dirty(&mut self) { (self.dirty, self.is_all_dirty) = (None, false) }
    fn boxed_clone(&self) -> Box<dyn DisplayEmulator> { Box::new(self.clone()) }
}
