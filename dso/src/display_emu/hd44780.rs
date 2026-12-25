//! HD44780 character LCD controller, on its own parallel bus or behind a PCF8574 I2C expander.
#![forbid(unsafe_code)]

use super::*;

/// Picture pixels per dot, with the gap to the next one, and per character with its gap.
const DOT: usize = 3;
const DOT_PITCH: usize = 4;
const CELL_WIDTH: usize = 6 * DOT_PITCH;
const CELL_HEIGHT: usize = 9 * DOT_PITCH;
const MARGIN: usize = 8;

/// Characters in a memory line when there are two; with one line it holds both parts.
const LINE_LEN: usize = 40;

/// The usual expander wiring; D7 to D4 are its high four bits.
const EXPANDER_RS: u8 = 1;
const EXPANDER_READ: u8 = 2;
const EXPANDER_ENABLE: u8 = 4;
const EXPANDER_BACKLIGHT: u8 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LcdColor {
    /// Dark dots on yellow-green.
    #[default]
    Green,
    /// White dots on blue.
    Blue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LcdConfig {
    pub columns: u8,
    pub rows: u8,
    /// The expander's address: 0x27 for a PCF8574, 0x3F for a PCF8574A.
    pub i2c_addr: u8,
    pub color: LcdColor,
    pub start: StartState,
}

impl LcdConfig {
    pub fn lcd_16x2() -> Self {
        Self { columns: 16, rows: 2, i2c_addr: 0x27, color: LcdColor::default(), start: StartState::default() }
    }
    pub fn lcd_20x4() -> Self { Self { columns: 20, rows: 4, ..Self::lcd_16x2() } }
}

#[derive(Clone)]
pub struct Hd44780 {
    config: LcdConfig,
    /// By display address: line one from 0, line two from 0x40.
    text: [u8; 128],
    /// Eight custom characters of eight rows; bit 4 is the left dot.
    glyphs: [u8; 64],
    address: u8,
    is_glyph_address: bool,
    is_incrementing: bool,
    shifts_on_write: bool,
    is_on: bool,
    has_cursor: bool,
    has_blink: bool,
    is_eight_bit: bool,
    has_two_lines: bool,
    /// Characters the picture is moved to the left.
    shift: u8,
    /// The high half of a byte that comes in two strobes.
    high_nibble: Option<u8>,
    /// The expander's outputs.
    expander: u8,
    is_backlit: bool,
    is_blink_shown: bool,
    packets: u64,
    dirty: Option<DisplayRect>,
}

impl Hd44780 {
    pub fn new(mut config: LcdConfig) -> Self {
        config.columns = config.columns.clamp(1, LINE_LEN as u8);
        config.rows = config.rows.clamp(1, 4);
        let ready = config.start == StartState::Initialised;
        let mut lcd = Self {
            config,
            text: [b' '; 128],
            glyphs: [0; 64],
            address: 0,
            is_glyph_address: false,
            is_incrementing: true,
            shifts_on_write: false,
            is_on: ready,
            has_cursor: false,
            has_blink: false,
            is_eight_bit: !ready,
            has_two_lines: ready,
            shift: 0,
            high_nibble: None,
            expander: 0,
            is_backlit: true,
            is_blink_shown: false,
            packets: 0,
            dirty: None,
        };
        lcd.mark_all();
        lcd
    }

    /// Shows or hides the blinking block; the caller times it.
    pub fn set_blink_shown(&mut self, shown: bool) {
        if self.is_blink_shown != shown {
            self.is_blink_shown = shown;
            if self.has_blink { self.mark_address(self.address) }
        }
    }

    /// The rows of text on the glass, at full width.
    ///
    /// A custom character reads as `◆` and one outside the built-in face as `▯`.
    pub fn text_lines(&self) -> Vec<String> {
        (0..self.config.rows).map(|row| {
            (0..self.config.columns).map(|column| match self.character(column, row) {
                code @ 0x20..=0x7D if code != 0x5C => code as char,
                0..=15 => '◆',
                0x5C => '¥',
                0x7E => '→',
                0x7F => '←',
                0xDF => '°',
                0xFF => '█',
                _ => '▯',
            }).collect()
        }).collect()
    }

    fn mark_all(&mut self) {
        let (width, height) = self.dimensions();
        self.dirty = Some(DisplayRect::new(0, 0, width, height));
    }

    /// The display address shown at a place on the glass, `None` on a row that is not driven.
    fn address_at(&self, column: u8, row: u8) -> Option<u8> {
        // The third and fourth row go on where the first and second end.
        let place = row as usize / 2 * self.config.columns as usize + column as usize + self.shift as usize;
        match (self.has_two_lines, row & 1) {
            (true, line) => Some(line << 6 | (place % LINE_LEN) as u8),
            (false, 0) => Some((place % (2 * LINE_LEN)) as u8),
            _ => None,
        }
    }

    fn character(&self, column: u8, row: u8) -> u8 {
        self.address_at(column, row).map_or(b' ', |address| self.text[address as usize])
    }

    /// The first place on the glass that shows an address.
    fn place_of(&self, address: u8) -> Option<(u8, u8)> {
        (0..self.config.rows).flat_map(|row| (0..self.config.columns).map(move |column| (column, row)))
            .find(|&(column, row)| self.address_at(column, row) == Some(address))
    }

    fn cell(column: u8, row: u8) -> (usize, usize) {
        (MARGIN + column as usize * CELL_WIDTH, MARGIN + row as usize * CELL_HEIGHT)
    }

    fn mark_address(&mut self, address: u8) {
        for row in 0..self.config.rows {
            for column in 0..self.config.columns {
                if self.address_at(column, row) != Some(address) { continue }
                let (x, y) = Self::cell(column, row);
                grow(&mut self.dirty, DisplayRect::new(x as u32, y as u32, (5 * DOT_PITCH) as u32, (8 * DOT_PITCH) as u32));
            }
        }
    }

    /// One enable strobe with `lines` on D7 to D0.
    fn strobe(&mut self, rs: bool, is_read: bool, lines: u8) {
        let byte = if self.is_eight_bit {
            lines
        } else if let Some(high) = self.high_nibble.take() {
            high | lines >> 4
        } else {
            self.high_nibble = Some(lines & 0xF0);
            return;
        };
        match (rs, is_read) {
            (false, false) => self.instruction(byte),
            (true, false) => self.write(byte),
            (true, true) => self.advance(),
            // Reading the busy flag.
            (false, true) => {}
        }
    }

    fn instruction(&mut self, byte: u8) {
        let had_cursor = self.has_cursor || self.has_blink;
        let old_address = self.address;
        match byte {
            0x80.. => (self.address, self.is_glyph_address) = (byte & 0x7F, false),
            0x40.. => (self.address, self.is_glyph_address) = (byte & 0x3F, true),
            0x20.. => {
                self.is_eight_bit = byte & 0x10 != 0;
                self.has_two_lines = byte & 0x08 != 0;
                self.mark_all();
            }
            0x10.. => {
                let is_right = byte & 0x04 != 0;
                if byte & 0x08 != 0 { self.move_picture(!is_right) } else { self.step_address(is_right) }
            }
            0x08.. => {
                self.is_on = byte & 4 != 0;
                self.has_cursor = byte & 2 != 0;
                self.has_blink = byte & 1 != 0;
                self.mark_all();
            }
            0x04.. => {
                self.is_incrementing = byte & 2 != 0;
                self.shifts_on_write = byte & 1 != 0;
            }
            0x01.. => {
                if byte == 1 {
                    self.text = [b' '; 128];
                    self.is_incrementing = true;
                }
                (self.address, self.is_glyph_address, self.shift) = (0, false, 0);
                self.mark_all();
            }
            0 => {}
        }
        if had_cursor && self.address != old_address {
            self.mark_address(old_address);
            self.mark_address(self.address);
        }
    }

    fn write(&mut self, byte: u8) {
        if self.is_glyph_address {
            let row = &mut self.glyphs[(self.address & 0x3F) as usize];
            if *row != byte & 0x1F {
                *row = byte & 0x1F;
                self.mark_all();
            }
            self.advance();
            return;
        }
        self.text[self.address as usize] = byte;
        self.mark_address(self.address);
        self.advance();
        if self.has_cursor || self.has_blink { self.mark_address(self.address) }
        if self.shifts_on_write { self.move_picture(self.is_incrementing) }
    }

    fn advance(&mut self) { self.step_address(self.is_incrementing) }

    fn step_address(&mut self, is_up: bool) {
        let address = self.address;
        self.address = if self.is_glyph_address {
            (if is_up { address + 1 } else { address.wrapping_sub(1) }) & 0x3F
        } else {
            // Line one ends at 0x27 and goes on in line two; a single line ends at 0x4F.
            match (self.has_two_lines, is_up, address) {
                (true, true, 0x27) => 0x40,
                (true, true, 0x67..) | (false, true, 0x4F..) => 0,
                (true, false, 0x40) => 0x27,
                (true, false, 0) => 0x67,
                (false, false, 0) => 0x4F,
                (_, true, _) => address + 1,
                (_, false, _) => address - 1,
            }
        };
    }

    fn move_picture(&mut self, to_left: bool) {
        let len = if self.has_two_lines { LINE_LEN } else { 2 * LINE_LEN } as u8;
        self.shift = if to_left { (self.shift + 1) % len } else { (self.shift + len - 1) % len };
        self.mark_all();
    }

    /// The dot rows of a character; bit 4 is the left dot.
    fn dots(&self, code: u8) -> [u8; 8] {
        let packed = match code {
            0..=15 => {
                let start = (code & 7) as usize * 8;
                return std::array::from_fn(|row| self.glyphs[start + row]);
            }
            0x5C => YEN,
            0x7E => RIGHT_ARROW,
            0x7F => LEFT_ARROW,
            0x20..=0x7D => FACE[code as usize - 0x20],
            0xDF => DEGREE,
            0xFF => return [0x1F; 8],
            _ => UNKNOWN,
        };
        std::array::from_fn(|row| if row < 7 { (packed >> (30 - 5 * row)) as u8 & 0x1F } else { 0 })
    }
}

impl DisplayEmulator for Hd44780 {
    fn name(&self) -> &'static str { "HD44780" }

    fn dimensions(&self) -> (u32, u32) {
        let size = |count: u8, pitch: usize| (2 * MARGIN + count as usize * pitch - DOT_PITCH) as u32;
        (size(self.config.columns, CELL_WIDTH), size(self.config.rows, CELL_HEIGHT))
    }

    fn reset(&mut self) { *self = Self::new(self.config) }

    fn feed_packet(&mut self, packet: DisplayBusPacket) {
        match packet {
            DisplayBusPacket::I2cWrite { addr, bytes } if addr == self.config.i2c_addr => {
                for &byte in bytes {
                    let old = std::mem::replace(&mut self.expander, byte);
                    // The controller takes what the lines held as enable falls.
                    if old & !byte & EXPANDER_ENABLE != 0 {
                        self.strobe(old & EXPANDER_RS != 0, old & EXPANDER_READ != 0, old & 0xF0);
                    }
                    let is_backlit = byte & EXPANDER_BACKLIGHT != 0;
                    if self.is_backlit != is_backlit {
                        self.is_backlit = is_backlit;
                        self.mark_all();
                    }
                }
            }
            DisplayBusPacket::ParallelWrite { rs, data, four_bit } => self.strobe(rs, false, if four_bit { data << 4 } else { data }),
            // The chip has no reset pin; its module may have one that cuts the power.
            DisplayBusPacket::ResetPulse => {
                let packets = self.packets;
                *self = Self { config: self.config, packets, ..Self::new(LcdConfig { start: StartState::PowerOn, ..self.config }) };
            }
            _ => return,
        }
        self.packets += 1;
    }

    fn render_rgba(&self, out: &mut Vec<u8>) {
        let [glass, lit, unlit] = match self.config.color {
            LcdColor::Green => [[150, 190, 40], [24, 40, 12], [140, 178, 38]],
            LcdColor::Blue => [[20, 50, 200], [235, 242, 255], [28, 60, 212]],
        }.map(|color| if self.is_backlit { color } else { dim(color, 90) });
        let mut canvas = Canvas::new(out, self.dimensions(), glass);
        let cursor = if self.is_glyph_address { None } else { Some(self.address) };
        for row in 0..self.config.rows {
            for column in 0..self.config.columns {
                let address = self.address_at(column, row);
                let mut dots = address.map_or([0; 8], |address| self.dots(self.text[address as usize]));
                if address.is_some() && address == cursor {
                    if self.has_cursor { dots[7] = 0x1F }
                    if self.has_blink && self.is_blink_shown { dots = [0x1F; 8] }
                }
                let (x, y) = Self::cell(column, row);
                for (down, dots) in dots.into_iter().enumerate() {
                    for across in 0..5 {
                        let is_lit = self.is_on && dots >> (4 - across) & 1 != 0;
                        canvas.fill(x + across * DOT_PITCH, y + down * DOT_PITCH, DOT, DOT, if is_lit { lit } else { unlit });
                    }
                }
            }
        }
    }

    fn summary(&self) -> DisplayStateSummary {
        let (width, height) = self.dimensions();
        let place = if self.is_glyph_address { None } else { self.place_of(self.address) };
        let yes_no = |yes| String::from(if yes { "yes" } else { "no" });
        DisplayStateSummary {
            controller: self.name(),
            width,
            height,
            is_on: self.is_on,
            is_inverted: false,
            brightness: if self.is_backlit { 255 } else { 0 },
            packets: self.packets,
            ignored: 0,
            cursor: place.map(|(column, row)| Self::cell(column, row)).map(|(x, y)| (x as u32, y as u32)),
            window: None,
            details: vec![
                ("Text", self.text_lines().join("\n")),
                (if self.is_glyph_address { "Glyph address" } else { "Text address" }, format!("0x{:02X}", self.address)),
                ("Bus", if self.is_eight_bit { "8 bits" } else { "4 bits" }.into()),
                ("Lines", if self.has_two_lines { "2" } else { "1" }.into()),
                ("Cursor", yes_no(self.has_cursor)),
                ("Blink", yes_no(self.has_blink)),
                ("Shift", self.shift.to_string()),
            ],
        }
    }

    fn dirty_rect(&self) -> Option<DisplayRect> { self.dirty }
    fn clear_dirty(&mut self) { self.dirty = None }
    fn boxed_clone(&self) -> Box<dyn DisplayEmulator> { Box::new(self.clone()) }
}

// Where the controller's characters differ from ASCII.
const YEN: u64 = 0b10001_01010_11111_00100_11111_00100_00100;
const RIGHT_ARROW: u64 = 0b00000_00100_00010_11111_00010_00100_00000;
const LEFT_ARROW: u64 = 0b00000_00100_01000_11111_01000_00100_00000;
const DEGREE: u64 = 0b01110_01010_01110_00000_00000_00000_00000;
const UNKNOWN: u64 = 0b11111_10001_10001_10001_10001_10001_11111;

/// Makepad's 5x7 dot face for U+0020 to U+007D: seven rows of five bits, the top row first.
const FACE: [u64; 94] = [
    0x000000000, 0x108421004, 0x294000000, 0x2bea52bea, 0x11f4717c4, 0x632222263, 0x32544564d, 0x108000000,
    0x088842082, 0x208210888, 0x009575480, 0x0084f9080, 0x000003088, 0x0000f8000, 0x00000018c, 0x002222200,
    0x3a33ae62e, 0x11842108e, 0x3a211111f, 0x7c441062e, 0x08ca97c42, 0x7e1e0862e, 0x1910f462e, 0x7c2222108,
    0x3a317462e, 0x3a317844c, 0x018c03180, 0x018c03088, 0x088882082, 0x001f07c00, 0x208208888, 0x3a2111004,
    0x3a216d6ae, 0x3a31fc631, 0x7a31f463e, 0x3a308422e, 0x72518c65c, 0x7e10f421f, 0x7e10f4210, 0x3a30bc62f,
    0x4631fc631, 0x38842108e, 0x1c4210a4c, 0x4654c5251, 0x42108421f, 0x4775ac631, 0x4639ace31, 0x3a318c62e,
    0x7a31f4210, 0x3a318d64d, 0x7a31f5251, 0x3e107043e, 0x7c8421084, 0x46318c62e, 0x46318c544, 0x4631ad6aa,
    0x462a22a31, 0x462a21084, 0x7c222221f, 0x39084210e, 0x020820820, 0x38421084e, 0x115100000, 0x00000001f,
    0x208000000, 0x000e0be2f, 0x4216cc63e, 0x000e8422e, 0x042d9c62f, 0x000e8fe0e, 0x1928e2108, 0x01f18bc2e,
    0x4216cc631, 0x100c2108e, 0x080610a4c, 0x4212a6292, 0x30842108e, 0x001aad631, 0x0016cc631, 0x000e8c62e,
    0x001e8fa10, 0x000d9bc21, 0x0016cc210, 0x000e8383e, 0x211c42126, 0x00118c66d, 0x00118c544, 0x00118d6aa,
    0x001151151, 0x00118bc2e, 0x001f1111f, 0x088441082, 0x108421084, 0x208411088,
];
