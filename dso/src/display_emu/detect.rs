//! Names the display controller behind captured bus traffic, from evidence in the traffic.
//!
//! Each family's scan reads the packets as its controller would and collects points for what only
//! such a controller is sent. Traffic that breaks the family's own grammar rules it out, however
//! many points it has. Controllers that take the same bytes come out with nearly the same score,
//! and [`detect_best`] does not choose between them.
#![forbid(unsafe_code)]

use super::{hd44780::*, led_matrix::*, max7219::*, ssd1306::*, tft_spi::*, *};
use std::{cmp::{Ordering, Reverse}, collections::BTreeMap};

const HIGH_SCORE: i32 = 70;
const MEDIUM_SCORE: i32 = 45;
/// Less than this is no evidence worth showing.
const LOW_SCORE: i32 = 20;
/// The points between two readings of one bus that make the first a clear choice.
const CLEAR_LEAD: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence { Low, Medium, High }

/// Where on the probed wires a display is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayBus { I2c { addr: u8 }, Spi, Parallel, LedLine }

/// How a character LCD takes its bytes when the capture begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LcdBusMode {
    EightBit,
    FourBit,
    /// The first strobe is the low half of a byte whose high half was before the capture.
    FourBitHalfway,
}

/// A controller with the settings its traffic gives away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayControllerSpec {
    Oled(OledConfig),
    Tft {
        config: TftConfig,
        /// Memory access control (`36`) set before the capture, when the windows show it.
        madctl: Option<u8>,
        /// Pixel format (`3A`) set before the capture, when the pixel data shows it.
        colmod: Option<u8>,
    },
    CharacterLcd { config: LcdConfig, bus_mode: LcdBusMode },
    LedDriver(LedDriverConfig),
    Apa102(LedMatrixConfig),
    Ws2812(LedMatrixConfig),
}

impl DisplayControllerSpec {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Oled(OledConfig { model: OledModel::Ssd1306, .. }) => "SSD1306",
            Self::Oled(OledConfig { model: OledModel::Sh1106, .. }) => "SH1106",
            Self::Tft { config, .. } => tft_name(config.model),
            Self::CharacterLcd { .. } => "HD44780",
            Self::LedDriver(_) => "MAX7219",
            Self::Apa102(_) => "APA102",
            Self::Ws2812(_) => "WS2812",
        }
    }

    /// Columns and rows, of characters on a character LCD and of digits on 7-segment displays.
    pub fn geometry(&self) -> (u32, u32) {
        match *self {
            Self::Oled(c) => (c.width as u32, c.height as u32),
            Self::Tft { config: c, .. } => (c.width as u32, c.height as u32),
            Self::CharacterLcd { config: c, .. } => (c.columns as u32, c.rows as u32),
            Self::LedDriver(c) => (c.chips as u32 * 8, if c.view == LedDriverView::Matrix { 8 } else { 1 }),
            Self::Apa102(c) | Self::Ws2812(c) => (c.width as u32, c.height as u32),
        }
    }

    /// `None` for addressable LEDs, which need no setting up.
    pub fn start_state(&self) -> Option<StartState> {
        match self {
            Self::Oled(c) => Some(c.start),
            Self::Tft { config, .. } => Some(config.start),
            Self::CharacterLcd { config, .. } => Some(config.start),
            Self::LedDriver(c) => Some(c.start),
            Self::Apa102(_) | Self::Ws2812(_) => None,
        }
    }

    /// The emulator, ready for the first packet of the capture.
    ///
    /// Registers set before the capture are fed to it here, so to start over build it again:
    /// [`DisplayEmulator::reset`] forgets them.
    pub fn build(&self) -> Box<dyn DisplayEmulator> {
        match *self {
            Self::Oled(config) => Box::new(Oled::new(config)),
            Self::Tft { config, madctl, colmod } => {
                let mut tft = TftDisplay::new(config);
                for (command, value) in [(0x36, madctl), (0x3A, colmod)] {
                    let Some(value) = value else { continue };
                    for (dc, byte) in [(false, command), (true, value)] {
                        tft.feed_packet(DisplayBusPacket::SpiTransfer { dc: Some(dc), bytes: &[byte], cs_deasserted: true });
                    }
                }
                Box::new(tft)
            }
            Self::CharacterLcd { config, bus_mode } => {
                let mut lcd = Hd44780::new(config);
                // An initialised LCD takes half bytes: the function set for whole ones, or a high
                // half that makes an unknown low half a harmless address or an unknown character.
                let strobes: &[u8] = match (config.start, bus_mode) {
                    (StartState::Initialised, LcdBusMode::EightBit) => &[3, 8],
                    (StartState::Initialised, LcdBusMode::FourBitHalfway) => &[8],
                    _ => &[],
                };
                for &data in strobes { lcd.feed_packet(DisplayBusPacket::ParallelWrite { rs: false, data, four_bit: true }) }
                Box::new(lcd)
            }
            Self::LedDriver(config) => Box::new(LedDriverChain::new(config)),
            Self::Apa102(config) | Self::Ws2812(config) => Box::new(LedMatrix::new(config)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DisplayCandidate {
    pub spec: DisplayControllerSpec,
    pub bus: DisplayBus,
    pub confidence: Confidence,
    pub score: u32,
    /// The evidence, in short pieces to show beside the name.
    pub reasons: Vec<String>,
}

/// The display controllers the packets could be for, the likeliest first; empty when none is.
pub fn detect_display_controllers(packets: &[DisplayBusPacket]) -> Vec<DisplayCandidate> {
    let mut oleds: [OledScan; 2] = Default::default();
    let mut expanders: [ExpanderScan; 16] = Default::default();
    let mut spi_oled = OledScan::default();
    let mut tft = TftScan::default();
    let mut led_driver = LedDriverScan::default();
    let mut parallel = LcdScan::default();
    let mut has_four_bit = false;
    let mut leds = LedLineScan::default();
    // Whether SPI came with the D/C line low, high or not captured.
    let mut dc_seen = [false; 3];
    for &packet in packets {
        match packet {
            DisplayBusPacket::I2cWrite { addr, bytes } => {
                if let 0x3C | 0x3D = addr { oleds[addr as usize - 0x3C].i2c_write(bytes) }
                if let 0x20..=0x27 | 0x38..=0x3F = addr { expanders[(addr & 7 | (addr & 0x10) >> 1) as usize].write(bytes) }
            }
            DisplayBusPacket::SpiTransfer { dc, bytes, cs_deasserted } => {
                dc_seen[dc.map_or(2, usize::from)] = true;
                led_driver.transfer(bytes, cs_deasserted);
                match dc {
                    Some(false) => for &byte in bytes {
                        spi_oled.command(byte);
                        tft.command(byte);
                    },
                    Some(true) => {
                        spi_oled.data(bytes.len());
                        tft.data(bytes);
                    }
                    None => {}
                }
            }
            DisplayBusPacket::ParallelWrite { rs, data, four_bit } => {
                has_four_bit |= four_bit;
                if four_bit { parallel.half(rs, false, data & 15) } else { parallel.byte(rs, data) }
            }
            DisplayBusPacket::LedPixels { colors_rgbw } => leds.frame(colors_rgbw),
            DisplayBusPacket::ResetPulse => {}
        }
    }

    let mut found = Vec::new();
    for (addr, scan) in (0x3C..).zip(&mut oleds) { scan.report(Some(addr), &mut found) }
    for (addr, scan) in (0x20..=0x27).chain(0x38..=0x3F).zip(&expanders) { scan.report(addr, &mut found) }
    spi_oled.report(None, &mut found);
    tft.report(&mut found);
    // These have no D/C line; one that changes belongs to another kind of display.
    if dc_seen.iter().filter(|&&seen| seen).count() == 1 {
        led_driver.report(&mut found);
        report_apa102(packets, &mut found);
    }
    let mut evidence = Evidence::default();
    evidence.add(10, "register select + data bus");
    parallel.report(evidence, LcdConfig::lcd_16x2(), DisplayBus::Parallel, has_four_bit, &mut found);
    leds.report(&mut found);
    found.sort_by_key(|candidate| Reverse(candidate.score));
    found
}

/// The likeliest controller, when the evidence for it is at least medium and no other reading of
/// the same bus comes close.
pub fn detect_best(packets: &[DisplayBusPacket]) -> Option<DisplayCandidate> {
    let found = detect_display_controllers(packets);
    let best = found.iter().enumerate().position(|(index, candidate)| {
        candidate.confidence >= Confidence::Medium && found.iter().enumerate().all(|(other, rival)| {
            other == index || rival.bus != candidate.bus || rival.score + CLEAR_LEAD <= candidate.score
        })
    })?;
    found.into_iter().nth(best)
}

#[derive(Clone, Default)]
struct Evidence { score: i32, reasons: Vec<String> }

impl Evidence {
    fn add(&mut self, points: i32, reason: impl Into<String>) {
        self.score += points;
        self.reasons.push(reason.into());
    }

    fn add_if(&mut self, holds: bool, points: i32, reason: &str) { if holds { self.add(points, reason) } }

    fn report(self, spec: DisplayControllerSpec, bus: DisplayBus, found: &mut Vec<DisplayCandidate>) {
        let confidence = match self.score {
            HIGH_SCORE.. => Confidence::High,
            MEDIUM_SCORE.. => Confidence::Medium,
            LOW_SCORE.. => Confidence::Low,
            _ => return,
        };
        found.push(DisplayCandidate { spec, bus, confidence, score: self.score as u32, reasons: self.reasons });
    }
}

/// Bytes as `0x20/0x21`.
fn hex_list(bytes: impl IntoIterator<Item = u8>) -> String {
    bytes.into_iter().map(|byte| format!("0x{byte:02X}")).collect::<Vec<_>>().join("/")
}

/// Set-up commands with a parameter that both OLED controllers take.
const OLED_SETUP: [u8; 7] = [0xA8, 0xD3, 0xD5, 0xD9, 0xDA, 0xDB, 0x81];
const OLED_COLUMNS: usize = 128;
const SH1106_COLUMNS: usize = 132;
/// Data bytes that are a part of a picture; a character is about as wide.
const BURST: usize = 8;

/// SSD1306 and SH1106 traffic.
struct OledScan {
    framed: usize,
    unframed: usize,
    commands: usize,
    /// Commands neither controller has, or with a parameter it does not take.
    bad: usize,
    /// A command still short of its parameters.
    command: u8,
    params: [u8; 6],
    params_len: usize,
    params_due: usize,
    /// By place in [`OLED_SETUP`].
    setup: u8,
    has_power: bool,
    is_turned_on: bool,
    multiplex: Option<u8>,
    com_pins: Option<u8>,
    has_mode: bool,
    has_column_window: bool,
    has_page_window: bool,
    has_charge_pump: bool,
    has_dc_dc: bool,
    has_pump_voltage: bool,
    has_page_command: bool,
    /// The window as it is now; a page end past the last page is `None`.
    column_window: (u8, u8),
    page_window: (u8, Option<u8>),
    /// The part of the columns any window had, and the last page anything was placed on.
    columns: Option<(u8, u8)>,
    last_page: Option<u8>,
    /// Page mode's column, which counts once the host has placed one.
    column: u8,
    is_column_placed: bool,
    is_paged: bool,
    data: usize,
    /// Data bytes since the last command that placed them.
    run: usize,
    longest_run: usize,
    /// Runs that filled their window exactly.
    window_fills: usize,
    fills_32_rows: bool,
    fills_page: bool,
    /// Columns written in page mode: the first, and one past the last.
    first_column: Option<usize>,
    end_column: usize,
}

impl Default for OledScan {
    fn default() -> Self {
        Self {
            framed: 0, unframed: 0, commands: 0, bad: 0, command: 0, params: [0; 6], params_len: 0, params_due: 0,
            setup: 0, has_power: false, is_turned_on: false, multiplex: None, com_pins: None,
            has_mode: false, has_column_window: false, has_page_window: false, has_charge_pump: false,
            has_dc_dc: false, has_pump_voltage: false, has_page_command: false,
            column_window: (0, 127), page_window: (0, Some(7)), columns: None, last_page: None,
            column: 0, is_column_placed: false, is_paged: false, data: 0, run: 0, longest_run: 0,
            window_fills: 0, fills_32_rows: false, fills_page: false, first_column: None, end_column: 0,
        }
    }
}

impl OledScan {
    fn i2c_write(&mut self, bytes: &[u8]) {
        // An address probe, or a control byte alone, says nothing.
        if bytes.len() < 2 { return }
        // First the frame alone: control bytes have six zero bits.
        let mut rest = bytes;
        while let [control, payload @ ..] = rest {
            if control & 0x3F != 0 || payload.is_empty() {
                self.unframed += 1;
                return;
            }
            rest = if control & 0x80 != 0 { &payload[1..] } else { &[] };
        }
        self.framed += 1;
        let mut rest = bytes;
        while let [control, payload @ ..] = rest {
            let (now, later) = payload.split_at(if control & 0x80 != 0 { 1 } else { payload.len() });
            if control & 0x40 != 0 { self.data(now.len()) } else { now.iter().for_each(|&byte| self.command(byte)) }
            rest = later;
        }
    }

    fn data(&mut self, len: usize) {
        if len == 0 { return }
        if self.params_len < self.params_due {
            self.bad += 1;
            self.params_due = 0;
        }
        self.data += len;
        self.run += len;
    }

    /// Takes stock of the data written since the last placing command.
    fn end_run(&mut self) {
        let run = std::mem::take(&mut self.run);
        if run == 0 { return }
        self.longest_run = self.longest_run.max(run);
        if self.is_paged {
            let start = self.column as usize;
            // A longer run is a whole screen, for a controller that goes on to the next page.
            if self.is_column_placed && run <= SH1106_COLUMNS {
                if start + run > SH1106_COLUMNS {
                    self.bad += 1;
                    return;
                }
                if run < BURST { return }
                self.first_column = Some(self.first_column.map_or(start, |first| first.min(start)));
                self.end_column = self.end_column.max(start + run);
                self.fills_page |= start == 0 && run == OLED_COLUMNS;
            }
            return;
        }
        let (first, last) = self.column_window;
        let width = (last - first) as usize + 1;
        let (top, bottom) = self.page_window;
        let fills_32_rows = top == 0 && bottom.is_none_or(|page| page == 3) && run == width * 4;
        self.fills_32_rows |= fills_32_rows;
        self.window_fills += usize::from(fills_32_rows || run == width * (bottom.unwrap_or(7) - top + 1) as usize);
    }

    fn command(&mut self, byte: u8) {
        if self.params_len < self.params_due {
            self.params[self.params_len] = byte;
            self.params_len += 1;
            if self.params_len == self.params_due { self.finish_command() }
            return;
        }
        self.command = byte;
        self.commands += 1;
        self.params_len = 0;
        self.params_due = match byte {
            0x20 | 0x81 | 0x8D | 0xA8 | 0xAD | 0xD3 | 0xD5 | 0xD9..=0xDB => 1,
            0x21 | 0x22 | 0xA3 => 2,
            0x26 | 0x27 => 6,
            0x29 | 0x2A => 5,
            _ => 0,
        };
        if self.params_due == 0 { self.finish_command() }
    }

    fn finish_command(&mut self) {
        let [first, second, third, ..] = self.params;
        let is_good = match self.command {
            low @ 0x00..=0x0F => {
                self.place_in_page();
                self.column = self.column & 0xF0 | low;
                self.is_column_placed = true;
                true
            }
            high @ 0x10..=0x1F => {
                self.place_in_page();
                self.column = (high & 0x0F) << 4 | self.column & 0x0F;
                self.is_column_placed = true;
                true
            }
            page @ 0xB0..=0xB7 => {
                self.place_in_page();
                self.has_page_command = true;
                self.last_page = self.last_page.max(Some(page & 7));
                true
            }
            0x20 => {
                self.has_mode |= first <= 2;
                first <= 2
            }
            0x21 => {
                let is_good = first <= second && (second as usize) < OLED_COLUMNS;
                if is_good {
                    self.end_run();
                    self.is_paged = false;
                    self.has_column_window = true;
                    self.column_window = (first, second);
                    self.columns = Some(self.columns.map_or((first, second), |(low, high)| (low.min(first), high.max(second))));
                }
                is_good
            }
            0x22 => {
                // Some drivers end at page 0xFF for "the last one".
                let is_good = first <= 7 && (first <= second && second <= 7 || second == 0xFF);
                if is_good {
                    self.end_run();
                    self.is_paged = false;
                    self.has_page_window = true;
                    self.page_window = (first, Some(second).filter(|&page| page <= 7));
                    self.last_page = self.last_page.max(self.page_window.1);
                }
                is_good
            }
            0x8D => {
                self.has_charge_pump |= first == 0x14;
                first & 0x2A == 0
            }
            0xAD => {
                self.has_dc_dc |= matches!(first, 0x8A | 0x8B);
                matches!(first, 0x8A | 0x8B | 0x10 | 0x30)
            }
            0x30..=0x33 => {
                self.has_pump_voltage = true;
                true
            }
            0xAE | 0xAF => {
                self.has_power = true;
                self.is_turned_on |= self.command == 0xAF;
                true
            }
            setup @ (0x81 | 0xA8 | 0xD3 | 0xD5 | 0xD9..=0xDB) => {
                let is_good = match setup {
                    0xA8 => (15..=63).contains(&first),
                    0xD3 => first <= 63,
                    0xDA => first & !0x30 == 2,
                    0xDB => first & 0x8F == 0,
                    _ => true,
                };
                if is_good {
                    for (index, _) in OLED_SETUP.iter().enumerate().filter(|(_, &known)| known == setup) { self.setup |= 1 << index }
                    if setup == 0xA8 { self.multiplex = Some(first + 1) }
                    if setup == 0xDA { self.com_pins = Some(first) }
                }
                is_good
            }
            0x26 | 0x27 | 0x29 | 0x2A => first == 0 && second <= 7 && third <= 7 && self.params[3] <= 7,
            0x2E | 0x2F | 0x40..=0x7F | 0xA0 | 0xA1 | 0xA3..=0xA7 | 0xC0 | 0xC8 | 0xE3 => true,
            _ => false,
        };
        self.bad += usize::from(!is_good);
    }

    fn place_in_page(&mut self) {
        self.end_run();
        self.is_paged = true;
    }

    fn report(&mut self, addr: Option<u8>, found: &mut Vec<DisplayCandidate>) {
        self.end_run();
        if self.bad * 10 > self.commands || self.unframed * 10 > self.framed || self.commands == 0 { return }
        let mut shared = Evidence::default();
        if let Some(addr) = addr { shared.add(15, format!("I2C 0x{addr:02X}, OLED control bytes")) }
        shared.add_if(self.has_power, 5, "display on/off 0xAE/0xAF");
        if self.setup != 0 {
            let seen = OLED_SETUP.into_iter().enumerate().filter(|(index, _)| self.setup >> index & 1 != 0).map(|(_, command)| command);
            shared.add((self.setup.count_ones() as i32 * 5).min(25), format!("OLED set-up {}", hex_list(seen)));
        }
        shared.add_if(self.longest_run >= BURST && (self.has_page_command || self.has_column_window || self.has_page_window || self.has_mode),
            10, "placed bursts of picture data");
        let is_set_up = self.setup.count_ones() >= 3 && (self.is_turned_on || self.data == 0);
        let start = if is_set_up { StartState::PowerOn } else { StartState::Initialised };
        let i2c_addr = addr.unwrap_or(0x3C);
        let bus = addr.map_or(DisplayBus::Spi, |addr| DisplayBus::I2c { addr });
        let has_window = self.has_column_window || self.has_page_window;
        // A row that runs past column 127, which only the SH1106 has.
        let is_wide = self.end_column > OLED_COLUMNS;

        if has_window || self.has_mode || self.has_charge_pump || self.has_page_command {
            let mut evidence = shared.clone();
            let own = [(self.has_mode, 0x20, 15), (self.has_column_window, 0x21, 10), (self.has_page_window, 0x22, 10)];
            let seen: Vec<_> = own.into_iter().filter(|&(seen, ..)| seen).collect();
            if !seen.is_empty() {
                evidence.add(seen.iter().map(|&(_, _, points)| points).sum(), format!("SSD1306 {}", hex_list(seen.iter().map(|&(_, command, _)| command))));
            }
            evidence.add_if(self.has_charge_pump, 15, "SSD1306 charge pump 0x8D 0x14");
            if self.window_fills > 0 && (has_window || self.has_mode) {
                evidence.add(if self.window_fills > 1 { 30 } else { 20 }, format!("data fills the window exactly, {} times", self.window_fills));
            }
            evidence.add_if(self.has_page_command && !has_window, 10, "page addressing 0xB0..0xB7");
            evidence.add_if(self.fills_page && !is_wide, 15, "128 columns from column 0");
            if self.has_dc_dc { evidence.score -= 30 }
            if is_wide { evidence.score -= 40 }
            let (width, height, column_offset) = self.ssd1306_glass(&mut evidence);
            let config = OledConfig { width, column_offset, i2c_addr, start, ..OledConfig::ssd1306(height) };
            evidence.report(DisplayControllerSpec::Oled(config), bus, found);
        }

        if !has_window && (self.has_page_command || self.has_dc_dc) {
            let mut evidence = shared;
            evidence.add_if(self.has_page_command, 15, "page addressing 0xB0..0xB7");
            evidence.add_if(self.has_dc_dc, 25, "SH1106 DC-DC pump 0xAD");
            evidence.add_if(self.has_pump_voltage, 10, "SH1106 pump voltage 0x30..0x33");
            if is_wide { evidence.add(25, format!("columns to {}: SH1106 memory", self.end_column - 1)) }
            if self.has_mode { evidence.score -= 10 }
            if self.has_charge_pump { evidence.score -= 10 }
            // The common glass is on columns 2 to 129.
            let shows_all = self.first_column.is_some_and(|first| first < 2) || self.end_column > 130;
            evidence.reasons.push(if shows_all { "column 0 -> 132x64" } else { "128x64 from column 2" }.into());
            let config = if shows_all { OledConfig::sh1106_132() } else { OledConfig::sh1106() };
            evidence.report(DisplayControllerSpec::Oled(OledConfig { i2c_addr, start, ..config }), bus, found);
        }
    }

    /// Width, height and first segment.
    fn ssd1306_glass(&self, evidence: &mut Evidence) -> (u8, u8, u8) {
        let (height, reason) = if let Some(rows) = self.multiplex {
            (rows, format!("MUX 0x{:02X}", rows - 1))
        } else if let Some(pins) = self.com_pins {
            (if pins & 0x10 != 0 { 64 } else { 32 }, format!("COM pins 0x{pins:02X}"))
        } else if self.last_page.is_some_and(|page| page > 3) {
            (64, "pages past 3".into())
        } else if self.fills_32_rows {
            (32, "pages 0..3 filled".into())
        } else {
            (64, "height not seen, assumed".into())
        };
        // The small glasses sit in the middle of the columns; any other window is a part of 128.
        let (width, offset) = match (height, self.columns) {
            (48, Some((32, 95))) => (64, 32),
            (40, Some((28, 99))) => (72, 28),
            (16, Some((0, 95))) => (96, 0),
            _ => (128, 0),
        };
        evidence.reasons.push(format!("{reason} -> {width}x{height}"));
        (width, height, offset)
    }
}

/// The instructions and characters of an HD44780, put together from half bytes or whole ones.
#[derive(Clone, Default)]
struct LcdDecoder {
    /// Register select, read and the high half of a byte.
    high: Option<(bool, bool, u8)>,
    good: usize,
    bad: usize,
    /// Kinds of set-up instruction seen: function, display, entry mode, clear.
    setup: [bool; 4],
    /// Function sets for eight bits in a row, before any text; the most there were.
    functions: usize,
    most_functions: usize,
    is_shifted: bool,
    /// The columns addresses were set to, by bit.
    set_columns: u64,
    /// The next character's address, once known, unless it goes to the custom characters.
    address: Option<u8>,
    is_glyph_address: bool,
    last_column: u8,
    characters: usize,
    unreadable: usize,
    distinct: u128,
    /// Readable characters since anything else, and all those in rows of [`TEXT_ROW`] or more.
    in_a_row: usize,
    text: usize,
    is_set_up_first: bool,
}

const LCD_LINE: u8 = 40;
/// Fewer readable characters than this in a row come up by chance.
const TEXT_ROW: usize = 4;

impl LcdDecoder {
    fn half(&mut self, rs: bool, is_read: bool, half: u8) {
        match self.high.take() {
            Some((old_rs, old_read, high)) if (old_rs, old_read) == (rs, is_read) => if !is_read { self.byte(rs, high << 4 | half) },
            // The two halves of a byte have the same register select, so the last one stood alone.
            Some(_) => {
                self.bad += 1;
                self.high = Some((rs, is_read, half));
            }
            None => self.high = Some((rs, is_read, half)),
        }
    }

    fn byte(&mut self, rs: bool, byte: u8) {
        if !rs { return self.instruction(byte) }
        if self.is_glyph_address {
            // Custom characters have five dots to a row; some drivers set the rest too.
            self.good += 1;
            return;
        }
        let is_good = matches!(byte, 0..=7 | 0x20..=0x7F | 0xDF | 0xFF);
        if is_good { self.good += 1 } else { self.bad += 1 }
        self.unreadable += usize::from(!is_good);
        self.in_a_row = if is_good { self.in_a_row + 1 } else { 0 };
        self.text += match self.in_a_row.cmp(&TEXT_ROW) { Ordering::Less => 0, Ordering::Equal => TEXT_ROW, Ordering::Greater => 1 };
        self.characters += 1;
        if byte < 0x80 { self.distinct |= 1 << byte }
        if let Some(address) = &mut self.address {
            let column = *address & 0x3F;
            if column < LCD_LINE { self.last_column = self.last_column.max(column) }
            *address = match *address { 0x27 => 0x40, 0x67.. => 0, address => address + 1 };
        }
    }

    fn instruction(&mut self, byte: u8) {
        let mut is_good = true;
        match byte {
            0x80.. => {
                let column = byte & 0x3F;
                is_good = column < LCD_LINE;
                if is_good { self.set_columns |= 1 << column }
                (self.address, self.is_glyph_address) = (Some(byte & 0x7F), false);
            }
            0x40.. => self.is_glyph_address = true,
            0x20.. => self.setup[0] = true,
            0x10.. => self.is_shifted |= byte & 0x08 != 0,
            0x08.. => self.setup[1] = true,
            0x04.. => self.setup[2] = true,
            0x01.. => {
                self.setup[3] |= byte == 1;
                (self.address, self.is_glyph_address) = (Some(0), false);
            }
            0 => is_good = false,
        }
        self.in_a_row = 0;
        self.functions = if byte & 0xF0 == 0x30 && self.characters == 0 { self.functions + 1 } else { 0 };
        self.most_functions = self.most_functions.max(self.functions);
        self.is_set_up_first |= self.characters == 0 && self.setup[0] && self.setup[1];
        if is_good { self.good += 1 } else { self.bad += 1 }
    }

    fn has_text(&self) -> bool { self.text > 0 && self.distinct.count_ones() >= 3 }

    /// Columns and rows, and what shows them.
    fn glass(&self) -> (u8, u8, &'static str) {
        let is_set = |column: u8| self.set_columns >> column & 1 != 0;
        if is_set(0x14) { return (20, 4, "row address 0x14/0x54 -> 20x4") }
        if is_set(0x10) && !self.is_shifted && self.last_column > 0x13 { return (16, 4, "row address 0x10/0x50 -> 16x4") }
        // A scrolled text runs on past the glass.
        if self.last_column >= 16 && !self.is_shifted || self.set_columns >> 16 != 0 { return (20, 4, "text past column 15 -> 20x4") }
        (16, 2, "text within 16 columns -> 16x2")
    }
}

/// An HD44780's strobes, read both ways a capture can begin: on a whole byte or halfway.
#[derive(Default)]
struct LcdScan {
    whole: LcdDecoder,
    halfway: LcdDecoder,
    strobes: usize,
    /// The last four half instructions.
    recent: u16,
    has_wake_up: bool,
}

impl LcdScan {
    fn half(&mut self, rs: bool, is_read: bool, half: u8) {
        self.whole.half(rs, is_read, half);
        if self.strobes > 0 { self.halfway.half(rs, is_read, half) }
        self.strobes += 1;
        self.recent = if rs || is_read { 0 } else { self.recent << 4 | half as u16 };
        // Three times 8 bits, then 4: how a host finds a controller in any state.
        self.has_wake_up |= self.recent == 0x3332 && self.whole.characters == 0;
    }

    fn byte(&mut self, rs: bool, byte: u8) {
        self.whole.byte(rs, byte);
        self.strobes += 1;
    }

    fn report(&self, mut evidence: Evidence, config: LcdConfig, bus: DisplayBus, is_four_bit: bool, found: &mut Vec<DisplayCandidate>) {
        let is_halfway = is_four_bit && !self.has_wake_up && self.halfway.bad < self.whole.bad;
        let decoder = if is_halfway { &self.halfway } else { &self.whole };
        let kinds = decoder.setup.iter().filter(|&&seen| seen).count();
        let has_wake_up = self.has_wake_up || !is_four_bit && decoder.most_functions >= 2;
        if decoder.bad * 5 > decoder.good + decoder.bad || decoder.unreadable * 5 > decoder.characters { return }
        // Most bytes are some instruction, so a few that make sense are no evidence yet.
        if !(self.has_wake_up || kinds >= 3 || decoder.has_text()) { return }
        evidence.add_if(has_wake_up, 25, if is_four_bit { "HD44780 wake-up 3/3/3/2" } else { "HD44780 wake-up, repeated function set" });
        if kinds > 1 {
            let names = ["function set", "display on", "entry mode", "clear"];
            let seen: Vec<_> = names.into_iter().zip(decoder.setup).filter(|(_, seen)| *seen).map(|(name, _)| name).collect();
            evidence.add(kinds as i32 * 5 + if kinds == 4 { 10 } else { 0 }, seen.join(", "));
        }
        evidence.add_if(decoder.set_columns != 0, 10, "text addresses 0x80 and up");
        if decoder.has_text() { evidence.add(match decoder.text { 0..=7 => 10, 8..=11 => 20, _ => 30 }, format!("{} characters of readable text", decoder.text)) }
        let (columns, rows, reason) = decoder.glass();
        evidence.reasons.push(if decoder.characters > 0 { reason } else { "size not seen, 16x2 assumed" }.into());
        let start = if self.has_wake_up || decoder.is_set_up_first { StartState::PowerOn } else { StartState::Initialised };
        let bus_mode = match (is_four_bit, is_halfway) {
            (false, _) => LcdBusMode::EightBit,
            (true, false) => LcdBusMode::FourBit,
            (true, true) => LcdBusMode::FourBitHalfway,
        };
        // Set up without the wake-up on half bytes: the controller was in that mode already.
        let start = if is_four_bit && !self.has_wake_up { StartState::Initialised } else { start };
        let config = LcdConfig { columns, rows, start, ..config };
        evidence.report(DisplayControllerSpec::CharacterLcd { config, bus_mode }, bus, found);
    }
}

/// An HD44780 behind an I2C port expander, wired the usual way.
#[derive(Default)]
struct ExpanderScan {
    lines: u8,
    /// Falls of enable with the other lines held, and with one of them changing.
    clean: usize,
    dirty: usize,
    lcd: LcdScan,
}

impl ExpanderScan {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            let old = std::mem::replace(&mut self.lines, byte);
            if old & !byte & 4 == 0 { continue }
            if old ^ byte == 4 { self.clean += 1 } else { self.dirty += 1 }
            self.lcd.half(old & 1 != 0, old & 2 != 0, old >> 4);
        }
    }

    fn report(&self, addr: u8, found: &mut Vec<DisplayCandidate>) {
        if self.clean < 4 || self.dirty * 10 > self.clean { return }
        let mut evidence = Evidence::default();
        let is_default = matches!(addr, 0x27 | 0x3F);
        evidence.add(if is_default { 15 } else { 10 }, format!("I2C 0x{addr:02X}, port expander"));
        evidence.add(if self.clean >= 8 { 20 } else { 10 }, format!("{} enable strobes with data held", self.clean));
        self.lcd.report(evidence, LcdConfig { i2c_addr: addr, ..LcdConfig::lcd_16x2() }, DisplayBus::I2c { addr }, true, found);
    }
}

const TFT_MODELS: [TftModel; 3] = [TftModel::St7789, TftModel::St7735, TftModel::Ili9341];

fn tft_name(model: TftModel) -> &'static str {
    match model {
        TftModel::St7789 => "ST7789",
        TftModel::St7735 => "ST7735",
        TftModel::Ili9341 => "ILI9341",
    }
}

/// Commands of one model only: with this many parameters, worth these points.
const TFT_SIGNATURES: [(TftModel, u8, std::ops::RangeInclusive<usize>, i32); 29] = {
    use TftModel::*;
    [
        (St7789, 0xB2, 5..=5, 15), (St7789, 0xB7, 1..=1, 5), (St7789, 0xBB, 1..=1, 10), (St7789, 0xC2, 1..=1, 5),
        (St7789, 0xC3, 1..=1, 5), (St7789, 0xC4, 1..=1, 5), (St7789, 0xC6, 1..=1, 10), (St7789, 0xD0, 2..=2, 10),
        (St7789, 0xE0, 14..=14, 5),
        (St7735, 0xB1, 3..=3, 10), (St7735, 0xB2, 3..=3, 10), (St7735, 0xB3, 6..=6, 10), (St7735, 0xC0, 3..=3, 10),
        (St7735, 0xC2, 2..=2, 5), (St7735, 0xC3, 2..=2, 5), (St7735, 0xC4, 2..=2, 5), (St7735, 0xC5, 1..=1, 5),
        (St7735, 0xE0, 16..=16, 5),
        (Ili9341, 0xCB, 5..=5, 15), (Ili9341, 0xCF, 3..=3, 15), (Ili9341, 0xE8, 3..=3, 10), (Ili9341, 0xEA, 2..=2, 10),
        (Ili9341, 0xED, 4..=4, 10), (Ili9341, 0xF7, 1..=1, 10), (Ili9341, 0xB1, 2..=2, 5), (Ili9341, 0xC5, 2..=2, 5),
        (Ili9341, 0xC7, 1..=1, 5), (Ili9341, 0xB6, 3..=4, 5), (Ili9341, 0xE0, 15..=15, 5),
    ]
};
const MAX_SIGNATURE_POINTS: i32 = 45;

/// Rotation bits of memory access control.
const MADCTL_MY: u8 = 0x80;
const MADCTL_MX: u8 = 0x40;
const MADCTL_MV: u8 = 0x20;
const MADCTL_BGR: u8 = 0x08;

/// First and last columns and rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Extent { x: (u16, u16), y: (u16, u16) }

impl Extent {
    fn union(self, other: Self) -> Self {
        let span = |a: (u16, u16), b: (u16, u16)| (a.0.min(b.0), a.1.max(b.1));
        Self { x: span(self.x, other.x), y: span(self.y, other.y) }
    }
    fn size(self) -> (u16, u16) { (self.x.1 - self.x.0 + 1, self.y.1 - self.y.0 + 1) }

    /// Where the host's window lies in a memory of this size, `None` when it goes past it.
    fn in_memory(self, madctl: u8, (columns, rows): (u16, u16)) -> Option<Self> {
        let (x, y) = if madctl & MADCTL_MV != 0 { (self.y, self.x) } else { (self.x, self.y) };
        if x.1 >= columns || y.1 >= rows { return None }
        let mirror = |(first, last): (u16, u16), size: u16| (size - 1 - last, size - 1 - first);
        Some(Self {
            x: if madctl & MADCTL_MX != 0 { mirror(x, columns) } else { x },
            y: if madctl & MADCTL_MY != 0 { mirror(y, rows) } else { y },
        })
    }
}

/// Colour TFT traffic.
#[derive(Default)]
struct TftScan {
    command: Option<u8>,
    params: [u8; 4],
    params_len: usize,
    /// Commands whose parameters have a fixed form, and those that broke it.
    checked: usize,
    bad: usize,
    /// Windows past the largest of these controllers.
    oversized: usize,
    columns: Option<(u16, u16)>,
    rows: Option<(u16, u16)>,
    madctl: Option<u8>,
    /// Everything written, by the rotation bits it was written with; the last is for bits not seen.
    written: [Option<Extent>; 9],
    has_sleep_out: bool,
    has_display_on: bool,
    first_inversion: Option<bool>,
    colmod: Option<u8>,
    writes: usize,
    /// Bytes per pixel of the writes that filled their window.
    fill_bytes: Option<usize>,
    /// By place in [`TFT_SIGNATURES`].
    signatures: u32,
}

struct TftFit { config: TftConfig, madctl: Option<u8>, is_exact: bool, reason: String }

impl TftScan {
    fn command(&mut self, command: u8) {
        self.finish_command(false);
        self.command = Some(command);
    }

    fn data(&mut self, bytes: &[u8]) {
        if self.command.is_none() { return }
        for (slot, &byte) in self.params.iter_mut().skip(self.params_len).zip(bytes) { *slot = byte }
        self.params_len += bytes.len();
    }

    /// `is_last` when the capture may have cut the command short.
    fn finish_command(&mut self, is_last: bool) {
        let Some(command) = self.command.take() else { return };
        let len = std::mem::take(&mut self.params_len);
        let [a, b, c, d] = self.params;
        for (index, (_, known, lens, _)) in TFT_SIGNATURES.iter().enumerate() {
            if *known == command && lens.contains(&len) { self.signatures |= 1 << index }
        }
        let is_good = match command {
            0x11 if len == 0 => {
                self.has_sleep_out = true;
                return;
            }
            0x29 if len == 0 => {
                self.has_display_on = true;
                return;
            }
            0x20 | 0x21 if len == 0 => {
                self.first_inversion.get_or_insert(command == 0x21);
                return;
            }
            0x2A | 0x2B => {
                let range = (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
                let is_good = len == 4 && range.0 <= range.1;
                if is_good && range.1 >= 320 {
                    self.oversized += 1;
                } else if is_good {
                    if command == 0x2A { self.columns = Some(range) } else { self.rows = Some(range) }
                }
                is_good
            }
            0x36 => {
                if len == 1 { self.madctl = Some(a) }
                len == 1
            }
            0x3A => {
                let is_good = len == 1 && matches!(a & 0x0F, 3 | 5 | 6) && matches!(a >> 4, 0 | 3 | 5 | 6);
                if is_good { self.colmod = Some(a) }
                is_good
            }
            0x2C => {
                let Some((x, y)) = self.columns.zip(self.rows).filter(|_| len > 0) else { return };
                self.writes += 1;
                let window = Extent { x, y };
                let written = &mut self.written[self.madctl.map_or(8, |madctl| (madctl >> 5) as usize)];
                *written = Some(written.map_or(window, |old| old.union(window)));
                let (width, height) = window.size();
                let area = width as usize * height as usize;
                for bytes in [2, 3] { if len == bytes * area { self.fill_bytes = Some(bytes) } }
                return;
            }
            _ => return,
        };
        if !is_good && is_last { return }
        self.checked += 1;
        self.bad += usize::from(!is_good);
    }

    fn report(&mut self, found: &mut Vec<DisplayCandidate>) {
        self.finish_command(true);
        if self.bad * 10 > self.checked || self.oversized * 10 > self.checked { return }
        let mut shared = Evidence::default();
        let has_windows = self.columns.is_some() && self.rows.is_some();
        shared.add_if(has_windows, 25, "MIPI-DCS windows 0x2A/0x2B");
        shared.add_if(self.writes > 0, 10, "pixel writes 0x2C");
        if let Some(bytes) = self.fill_bytes { shared.add(15, format!("{bytes} bytes per pixel fill the window exactly")) }
        shared.add_if(self.has_sleep_out, 5, "sleep out 0x11");
        shared.add_if(self.has_display_on, 5, "display on 0x29");
        if let Some(format) = self.colmod { shared.add(10, format!("pixel format 0x3A 0x{format:02X}")) }
        shared.add_if(self.madctl.is_some(), 5, "memory access 0x36");
        // Sleep out alone is also an OLED's column command.
        if self.checked == 0 { return }

        let points = TFT_MODELS.map(|model| {
            let seen = TFT_SIGNATURES.iter().enumerate().filter(|(index, signature)| signature.0 == model && self.signatures >> index & 1 != 0);
            seen.map(|(_, signature)| signature.3).sum::<i32>().min(MAX_SIGNATURE_POINTS)
        });
        let is_set_up = self.has_sleep_out && (self.has_display_on || self.writes == 0);
        for (index, model) in TFT_MODELS.into_iter().enumerate() {
            let own = points[index];
            let other = points.iter().enumerate().filter(|&(other, _)| other != index).map(|(_, &points)| points).max().unwrap_or(0);
            // The commands are another model's.
            if own + 15 <= other { continue }
            let Some(fit) = self.fit(model, is_set_up) else { continue };
            let mut evidence = shared.clone();
            evidence.score -= other / 2;
            if own > 0 {
                let seen = TFT_SIGNATURES.iter().enumerate().filter(|(index, signature)| signature.0 == model && self.signatures >> index & 1 != 0);
                evidence.add(own, format!("{} {}", tft_name(model), hex_list(seen.map(|(_, signature)| signature.1))));
            } else if is_set_up && model != TftModel::St7789 {
                // Drivers for these always send some; the ST7789 works without.
                evidence.score -= 15;
            }
            evidence.add_if(model == TftModel::St7789 && self.first_inversion == Some(true), 10, "inversion on 0x21, as for IPS glass");
            if self.writes > 0 {
                evidence.add(match (fit.is_exact, fit.config.width, fit.config.height) {
                    // Two controllers have this glass.
                    (true, 240, 320) => 10,
                    (true, ..) => 15,
                    (false, ..) if own > 0 => 0,
                    (false, ..) => -15,
                }, fit.reason);
            } else {
                evidence.reasons.push(fit.reason);
            }
            let colmod = (!is_set_up && self.colmod.is_none() && self.fill_bytes == Some(3)).then_some(0x66);
            evidence.report(DisplayControllerSpec::Tft { config: fit.config, madctl: fit.madctl, colmod }, DisplayBus::Spi, found);
        }
    }

    /// The glass of a model that what was written lies on, `None` when the model has no room for it.
    fn fit(&self, model: TftModel, is_set_up: bool) -> Option<TftFit> {
        let (mut config, memory, glasses): (_, _, &[(u16, u16)]) = match model {
            TftModel::St7789 => (TftConfig::st7789(), (240, 320), &[(240, 320), (240, 280), (240, 240), (172, 320), (170, 320), (135, 240)]),
            TftModel::St7735 => (TftConfig::st7735(), (132, 162), &[(128, 160), (128, 128), (80, 160)]),
            TftModel::Ili9341 => (TftConfig::ili9341(), (240, 320), &[(240, 320)]),
        };
        config.start = if is_set_up { StartState::PowerOn } else { StartState::Initialised };
        // The host is taken to know its glass: its set-up gives true colours.
        if let Some(madctl) = self.madctl { config.bgr_glass = madctl & MADCTL_BGR != 0 }
        if is_set_up { config.inverted_glass = self.first_inversion == Some(true) }

        let mut known: Option<Extent> = None;
        for (index, written) in self.written[..8].iter().enumerate() {
            let Some(written) = written else { continue };
            let part = written.in_memory((index as u8) << 5, memory)?;
            known = Some(known.map_or(part, |old| old.union(part)));
        }
        let mut madctl = None;
        let mut extent = known;
        if let Some(written) = self.written[8] {
            // Rotation bits set before the capture: upright, or the two ways round of landscape,
            // which make the same upright picture.
            let turns: &[u8] = if is_set_up { &[0] } else { &[0, MADCTL_MV | MADCTL_MX, MADCTL_MV | MADCTL_MY] };
            let fits: Vec<(u8, Extent)> = turns.iter().filter_map(|&turn| {
                let part = written.in_memory(turn, memory)?;
                Some((turn, known.map_or(part, |old| old.union(part))))
            }).collect();
            let &(turn, all) = fits.iter().find(|(_, all)| glasses.contains(&all.size())).or(fits.first())?;
            extent = Some(all);
            if turn != 0 { madctl = Some(turn | if config.bgr_glass { MADCTL_BGR } else { 0 }) }
        }
        let Some(extent) = extent else {
            let reason = format!("size not seen, {}x{} assumed", config.width, config.height);
            return Some(TftFit { config, madctl, is_exact: false, reason });
        };
        let (width, height) = extent.size();
        let is_exact = glasses.contains(&(width, height));
        if is_exact {
            (config.width, config.height) = (width, height);
            (config.column_offset, config.row_offset) = (extent.x.0, extent.y.0);
        } else if model == TftModel::St7735 {
            // Its glass is at column 2 of row 1, or at the start of the memory.
            let holds = |x: u16, y: u16| extent.x.0 >= x && extent.y.0 >= y && extent.x.1 < x + 128 && extent.y.1 < y + 160;
            (config.width, config.height, config.column_offset, config.row_offset) =
                if holds(0, 0) { (128, 160, 0, 0) } else if holds(2, 1) { (128, 160, 2, 1) } else { (132, 162, 0, 0) };
        }
        let written = format!("MIPI-DCS CASET {}..{}, RASET {}..{}", extent.x.0, extent.x.1, extent.y.0, extent.y.1);
        let turned = if madctl.is_some() { ", landscape" } else { "" };
        let assumed = if is_exact { "" } else { " assumed, only a part is written" };
        let reason = format!("{written}{turned} -> {}x{}{assumed}", config.width, config.height);
        Some(TftFit { config, madctl, is_exact, reason })
    }
}

/// MAX7219 traffic: per chip select, a register and a value for every chip.
#[derive(Default)]
struct LedDriverScan {
    frame: [u8; 16],
    frame_len: usize,
    /// Whole frames by chips, and those of another form.
    frames: [usize; 9],
    bad_frames: usize,
    words: usize,
    bad_words: usize,
    /// Registers written with a value they take, by bit.
    registers: u16,
    is_woken: bool,
    is_decoded: bool,
    last_row: Option<u8>,
    row_steps: usize,
    row_jumps: usize,
    /// Frames with one register for all chips that are not skipped.
    uniform: usize,
}

impl LedDriverScan {
    fn transfer(&mut self, bytes: &[u8], cs_deasserted: bool) {
        for (slot, &byte) in self.frame.iter_mut().skip(self.frame_len).zip(bytes) { *slot = byte }
        self.frame_len += bytes.len();
        if !cs_deasserted { return }
        let len = std::mem::take(&mut self.frame_len);
        if len == 0 { return }
        if len % 2 != 0 || len > self.frame.len() {
            self.bad_frames += 1;
            return;
        }
        self.frames[len / 2] += 1;
        let mut first = 0;
        let mut is_uniform = true;
        for word in self.frame[..len].chunks_exact(2) {
            let (register, value) = (word[0], word[1]);
            self.words += 1;
            let is_good = match register {
                0..=9 => true,
                0xA => value <= 15,
                0xB => value <= 7,
                0xC | 0xF => value <= 1,
                _ => false,
            };
            if !is_good {
                self.bad_words += 1;
                continue;
            }
            self.registers |= 1 << register;
            self.is_woken |= register == 0xC && value == 1;
            self.is_decoded |= register == 9 && value != 0;
            if register == 0 { continue }
            if first == 0 { first = register }
            is_uniform &= register == first;
        }
        self.uniform += usize::from(is_uniform && first != 0);
        if !(1..=8).contains(&first) { return }
        if let Some(last) = self.last_row.replace(first) {
            match first.abs_diff(last) {
                1 | 7 => self.row_steps += 1,
                // The same row for the next chip.
                0 if len > 2 => {}
                _ => self.row_jumps += 1,
            }
        }
    }

    fn report(&self, found: &mut Vec<DisplayCandidate>) {
        let frames: usize = self.frames.iter().sum();
        let Some((chips, &most)) = self.frames.iter().enumerate().max_by_key(|(_, &count)| count) else { return };
        // One frame may have lost its start to the capture's.
        let allowed = 1 + frames / 20;
        if frames < 2 || self.bad_frames + frames - most > allowed || self.bad_words * 20 > self.words { return }
        let controls = (9..16).filter(|register| self.registers >> register & 1 != 0).collect::<Vec<u8>>();
        let rows = (self.registers >> 1 & 0xFF).count_ones();
        let is_sweep = rows >= 4 && self.row_steps > 2 * self.row_jumps;
        if controls.len() < 2 && !is_sweep { return }
        let mut evidence = Evidence::default();
        evidence.add(10, format!("MAX7219 {chips}-chip chain ({}B frames)", 2 * chips));
        if !controls.is_empty() { evidence.add(controls.len() as i32 * 10, format!("MAX7219 set-up {}", hex_list(controls))) }
        if is_sweep { evidence.add(if rows == 8 { 35 } else { 20 }, format!("rows 0x01..0x08 in turn ({rows} seen)")) }
        evidence.add_if(chips > 1 && self.uniform * 10 >= frames * 9, 10, "one register per frame for all chips");
        let view = if self.is_decoded { LedDriverView::SevenSegment } else { LedDriverView::Matrix };
        evidence.reasons.push(match (self.is_decoded, self.registers >> 9 & 1 != 0) {
            (true, _) => "Code B decoding on -> 7-segment digits",
            (false, true) => "Code B decoding off -> 8x8 matrix",
            (false, false) => "decoding not seen, 8x8 matrix assumed",
        }.into());
        let config = LedDriverConfig {
            chips: chips as u8,
            view,
            first_chip_on_right: chips > 1,
            start: if self.is_woken { StartState::PowerOn } else { StartState::Initialised },
        };
        evidence.report(DisplayControllerSpec::LedDriver(config), DisplayBus::Spi, found);
    }
}

/// What lies between two APA102 start frames.
#[derive(Clone, Copy)]
struct Apa102Frame {
    /// Words that begin with `111`; the end frame's can be among them.
    words: usize,
    /// All-ones words that end them, and all-ones bytes after the last whole word.
    ones: usize,
    ones_left: usize,
}

impl Apa102Frame {
    /// `None` when something else than LEDs and an end frame is in it.
    fn read(body: &[u8]) -> Option<Self> {
        let words = body.chunks_exact(4).take_while(|word| word[0] >= 0xE0).count();
        let ones = body[..words * 4].chunks_exact(4).rev().take_while(|word| **word == [0xFF; 4]).count();
        let rest = &body[words * 4..];
        let ones_left = rest.iter().take_while(|&&byte| byte == 0xFF).count();
        rest[ones_left..].iter().all(|&byte| byte == 0).then_some(Self { words, ones, ones_left })
    }
}

fn report_apa102(packets: &[DisplayBusPacket], found: &mut Vec<DisplayCandidate>) {
    let mut stream = Vec::new();
    for packet in packets { if let DisplayBusPacket::SpiTransfer { bytes, .. } = packet { stream.extend_from_slice(bytes) } }
    // Four zeros and then a set byte start a frame. Inside one, every fourth byte is set.
    let mut starts = Vec::new();
    let mut zeros = 0;
    for (at, &byte) in stream.iter().enumerate() {
        if zeros >= 4 && byte >= 0xE0 { starts.push(at) }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    let Some(&first) = starts.first() else { return };
    let ends = starts.iter().skip(1).map(|start| start - 4).chain([stream.len()]);
    let bodies: Vec<&[u8]> = starts.iter().zip(ends).map(|(&start, end)| &stream[start..end]).collect();
    // Colours of two bytes, one after another, can look like LEDs that are all the same, and
    // erased flash like white ones.
    if bodies.iter().all(|body| body.chunks_exact(4).all(|word| word[..2] == word[2..])) { return }
    let frames: Vec<Apa102Frame> = bodies.iter().filter_map(|body| Apa102Frame::read(body)).collect();
    let longest = bodies.iter().map(|body| body.len()).max().unwrap_or(0);
    // The capture may cut the first frame and the last one.
    if (bodies.len() - frames.len()) * 10 > bodies.len() || first > longest + 8 { return }
    let mut counts = BTreeMap::new();
    for frame in &frames { *counts.entry(frame.words).or_insert(0usize) += 1 }
    let Some((&words, &repeats)) = counts.iter().max_by_key(|(_, &count)| count) else { return };
    let ones = frames.iter().filter(|frame| frame.words == words).map(|frame| frame.ones).min().unwrap_or(0);
    let ones_left = frames.iter().filter(|frame| frame.words == words).map(|frame| frame.ones_left).min().unwrap_or(0);
    // The end frame has a clock for every second LED: a byte per 16. The all-ones words are its
    // own when that is about its length, otherwise as few of them as it needs; the rest are LEDs.
    let end_len = |words_in_end: usize| 4 * words_in_end + ones_left;
    let needed = |words_in_end: usize| (words - words_in_end).div_ceil(16);
    let exact = (0..=ones).find(|&end| ones_left > 0 && end_len(end) == needed(end));
    let end = exact
        .or(Some(ones).filter(|&end| end_len(end) <= needed(end) + 8))
        .or((0..=ones).find(|&end| end_len(end) >= needed(end)))
        .unwrap_or(0);
    let count = words - end;
    if count == 0 || count > u16::MAX as usize { return }

    let mut evidence = Evidence::default();
    evidence.add(if count >= 8 { 50 } else if count >= 2 { 30 } else { 15 }, format!("APA102 start frame, then {count} words with 111 on top"));
    evidence.add_if(end > 0 || ones_left > 0, 10, "end frame of ones");
    if repeats >= 2 && repeats * 10 >= frames.len() * 7 { evidence.add(25, format!("{repeats} frames of the same length")) }
    let mut heads = bodies[0].chunks_exact(4).take(count.min(frames[0].words)).map(|word| word[0]);
    let head = heads.next();
    evidence.add_if(count >= 4 && heads.all(|other| Some(other) == head), 10, "one brightness for all LEDs");
    report_leds(count as u16, LedOrder::Rgb, evidence, DisplayBus::Spi, DisplayControllerSpec::Apa102, found);
}

/// Frames of a single-wire LED decoder.
#[derive(Default)]
struct LedLineScan { counts: BTreeMap<usize, usize>, frames: usize, has_white: bool }

impl LedLineScan {
    fn frame(&mut self, colors: &[(u8, u8, u8, u8)]) {
        if colors.is_empty() { return }
        self.frames += 1;
        *self.counts.entry(colors.len()).or_insert(0) += 1;
        self.has_white |= colors.iter().any(|color| color.3 != 0);
    }

    fn report(&self, found: &mut Vec<DisplayCandidate>) {
        let Some((&count, &repeats)) = self.counts.iter().max_by_key(|(_, &frames)| frames) else { return };
        let Ok(leds) = u16::try_from(count) else { return };
        let mut evidence = Evidence::default();
        evidence.add(if count >= 8 { 50 } else { 30 }, format!("WS2812 frames of {count} LEDs"));
        if repeats * 10 < self.frames * 7 {
            evidence.add(-25, format!("lengths differ, {repeats} of {} frames have this one", self.frames));
        } else if repeats >= 2 {
            evidence.add(25, format!("{repeats} frames of the same length"));
        }
        evidence.add_if(self.has_white, 0, "white in the fourth colour -> RGBW");
        let order = if self.has_white { LedOrder::Rgbw } else { LedOrder::Rgb };
        report_leds(leds, order, evidence, DisplayBus::LedLine, DisplayControllerSpec::Ws2812, found);
    }
}

/// A strip, after the matrices that usually have this many LEDs.
fn report_leds(
    count: u16, order: LedOrder, evidence: Evidence, bus: DisplayBus,
    spec: fn(LedMatrixConfig) -> DisplayControllerSpec, found: &mut Vec<DisplayCandidate>,
) {
    let mut shapes = match count {
        64 => vec![LedMatrixConfig::matrix(8, 8, LedLayout::Progressive)],
        256 => vec![LedMatrixConfig::matrix(16, 16, LedLayout::Serpentine), LedMatrixConfig::matrix(32, 8, LedLayout::Serpentine)],
        _ => vec![],
    };
    shapes.push(LedMatrixConfig::strip(count));
    for (place, config) in shapes.into_iter().enumerate() {
        let mut evidence = evidence.clone();
        evidence.score -= place as i32 * CLEAR_LEAD as i32;
        evidence.reasons.push(match config.height {
            1 => format!("strip of {count}"),
            height => format!("{count} LEDs -> {}x{height} is usual", config.width),
        });
        evidence.report(spec(LedMatrixConfig { order, ..config }), bus, found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    enum Sent { I2c(u8, Vec<u8>), Spi(Option<bool>, Vec<u8>), Parallel(bool, u8, bool), Leds(Vec<(u8, u8, u8, u8)>) }

    #[derive(Default)]
    struct Capture(Vec<Sent>);

    impl Capture {
        fn i2c(&mut self, addr: u8, bytes: &[u8]) { self.0.push(Sent::I2c(addr, bytes.to_vec())) }
        fn spi(&mut self, bytes: &[u8]) { self.0.push(Sent::Spi(None, bytes.to_vec())) }
        fn command(&mut self, command: u8, params: &[u8]) {
            self.0.push(Sent::Spi(Some(false), vec![command]));
            if !params.is_empty() { self.0.push(Sent::Spi(Some(true), params.to_vec())) }
        }
        fn window(&mut self, x: (u16, u16), y: (u16, u16), pixels: &[u8]) {
            for (command, (first, last)) in [(0x2A, x), (0x2B, y)] {
                self.command(command, &[first.to_be_bytes(), last.to_be_bytes()].concat());
            }
            self.0.push(Sent::Spi(Some(false), vec![0x2C]));
            for part in pixels.chunks(4096) { self.0.push(Sent::Spi(Some(true), part.to_vec())) }
        }
        /// Bytes for a character LCD behind an expander, a transaction per expander byte.
        fn expander(&mut self, addr: u8, rs: u8, bytes: &[u8]) {
            for half in bytes.iter().flat_map(|b| [b & 0xF0, b << 4]) {
                for enable in [4, 0] { self.i2c(addr, &[half | 8 | enable | rs]) }
            }
        }
        fn packets(&self) -> Vec<DisplayBusPacket<'_>> {
            self.0.iter().map(|sent| match sent {
                Sent::I2c(addr, bytes) => DisplayBusPacket::I2cWrite { addr: *addr, bytes },
                Sent::Spi(dc, bytes) => DisplayBusPacket::SpiTransfer { dc: *dc, bytes, cs_deasserted: true },
                &Sent::Parallel(rs, data, four_bit) => DisplayBusPacket::ParallelWrite { rs, data, four_bit },
                Sent::Leds(colors_rgbw) => DisplayBusPacket::LedPixels { colors_rgbw },
            }).collect()
        }
        fn all(&self) -> Vec<DisplayCandidate> { detect_display_controllers(&self.packets()) }
        /// The clear winner, with name, size and start checked, and its emulator after the capture.
        fn best(&self, name: &str, size: (u32, u32), start: StartState) -> (DisplayCandidate, Box<dyn DisplayEmulator>) {
            let best = detect_best(&self.packets()).unwrap_or_else(|| panic!("no {name}: {:#?}", self.all()));
            assert_eq!((best.spec.name(), best.spec.geometry(), best.spec.start_state().unwrap_or(start)), (name, size, start), "{best:#?}");
            assert_eq!(&best, &self.all()[0]);
            let mut display = best.spec.build();
            for packet in self.packets() { display.feed_packet(packet) }
            assert!(display.summary().is_on, "{best:#?}");
            assert_eq!(display.summary().ignored, 0, "{best:#?}");
            (best, display)
        }
        fn assert_nothing(&self) { assert_eq!(self.all(), []) }
    }

    fn pixel(display: &dyn DisplayEmulator, x: usize, y: usize) -> Rgb {
        let mut pixels = Vec::new();
        display.render_rgba(&mut pixels);
        let at = (y * display.dimensions().0 as usize + x) * 4;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    }
    fn text(display: &dyn DisplayEmulator) -> String {
        display.summary().details.into_iter().find(|(name, _)| *name == "Text").unwrap().1
    }
    fn has_reason(candidate: &DisplayCandidate, part: &str) {
        assert!(candidate.reasons.iter().any(|reason| reason.contains(part)), "{part}: {:?}", candidate.reasons);
    }

    fn ssd1306_init(rows: u8) -> Vec<u8> {
        let pins = if rows == 32 { 0x02 } else { 0x12 };
        vec![
            0xAE, 0xD5, 0x80, 0xA8, rows - 1, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x00, 0xA1, 0xC8, 0xDA, pins, 0x81, 0xCF,
            0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF,
        ]
    }
    /// A frame as the common libraries send it, in bursts of 16; the last page open-ended.
    fn ssd1306_frame(capture: &mut Capture, addr: u8, rows: usize) {
        capture.i2c(addr, &[0x00, 0x22, 0x00, 0xFF, 0x21, 0x00]);
        capture.i2c(addr, &[0x00, 0x7F]);
        for _ in 0..rows * 128 / 8 / 16 { capture.i2c(addr, &[&[0x40], &[0xFF; 16][..]].concat()) }
    }

    #[test]
    fn ssd1306_over_i2c_in_both_heights() {
        for (rows, addr) in [(64u8, 0x3C), (32, 0x3D)] {
            let mut capture = Capture::default();
            for byte in ssd1306_init(rows) { capture.i2c(addr, &[0x00, byte]) }
            let (best, _) = capture.best("SSD1306", (128, rows as u32), StartState::PowerOn);
            assert_eq!((best.confidence, best.bus), (Confidence::High, DisplayBus::I2c { addr }));
            has_reason(&best, &format!("MUX 0x{:02X} -> 128x{rows}", rows - 1));
            ssd1306_frame(&mut capture, addr, rows as usize);
            let (best, display) = capture.best("SSD1306", (128, rows as u32), StartState::PowerOn);
            assert_eq!((best.confidence, pixel(&*display, 127, rows as usize - 1)[2] > 200), (Confidence::High, true));

            // The same frames without the set-up.
            let mut capture = Capture::default();
            for _ in 0..3 { ssd1306_frame(&mut capture, addr, rows as usize) }
            let (best, display) = capture.best("SSD1306", (128, rows as u32), StartState::Initialised);
            assert_eq!((best.confidence, pixel(&*display, 0, rows as usize - 1)[2] > 100), (Confidence::High, true));
        }
        // A small glass in the middle of the columns.
        let mut capture = Capture::default();
        capture.i2c(0x3C, &[&[0x00], &ssd1306_init(48)[..], &[0x21, 32, 95, 0x22, 0, 5]].concat());
        capture.i2c(0x3C, &[&[0x40], &[0xFF; 384][..]].concat());
        let (_, display) = capture.best("SSD1306", (64, 48), StartState::PowerOn);
        assert!(pixel(&*display, 0, 0)[2] > 200 && pixel(&*display, 63, 47)[2] > 200);
    }

    #[test]
    fn oleds_over_spi() {
        let mut capture = Capture::default();
        for byte in ssd1306_init(64) { capture.command(byte, &[]) }
        capture.command(0x21, &[]);
        for byte in [0, 127, 0x22, 0] { capture.command(byte, &[]) }
        capture.command(7, &[0xFF; 1024]);
        let (best, _) = capture.best("SSD1306", (128, 64), StartState::PowerOn);
        assert_eq!((best.confidence, best.bus), (Confidence::High, DisplayBus::Spi));
        let mut capture = Capture::default();
        for page in 0..8 {
            for byte in [0xB0 | page, 0x02] { capture.command(byte, &[]) }
            capture.command(0x10, &[0xFF; 128]);
        }
        let (best, display) = capture.best("SH1106", (128, 64), StartState::Initialised);
        assert!(best.confidence >= Confidence::Medium && pixel(&*display, 0, 63)[2] > 100 && pixel(&*display, 127, 0)[2] > 100);
    }

    #[test]
    fn sh1106_by_its_pump_and_its_columns() {
        let init = [0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0xAD, 0x8B, 0x32, 0xA1, 0xC8, 0xDA, 0x12, 0x81, 0x80, 0xD9, 0x1F, 0xDB, 0x40, 0xA6, 0xAF];
        for (first, size) in [(0u8, 132u32), (2, 128)] {
            for is_set_up in [true, false] {
                let mut capture = Capture::default();
                if is_set_up { capture.i2c(0x3C, &[&[0x00], &init[..]].concat()) }
                for page in 0..8 {
                    capture.i2c(0x3C, &[0x00, 0xB0 | page, first, 0x10]);
                    capture.i2c(0x3C, &[&[0x40], &vec![0xFF; size as usize][..]].concat());
                }
                let start = if is_set_up { StartState::PowerOn } else { StartState::Initialised };
                let (best, display) = capture.best("SH1106", (size, 64), start);
                assert!(best.confidence >= if is_set_up { Confidence::High } else { Confidence::Medium });
                assert!(pixel(&*display, size as usize - 1, 63)[2] > 100);
            }
        }
        // Rows of 128 from column 0 are how the SSD1306 is written by page; the SH1106 stays an option.
        let mut capture = Capture::default();
        for page in 0..8 {
            capture.i2c(0x3C, &[0x00, 0xB0 | page, 0x00, 0x10]);
            capture.i2c(0x3C, &[&[0x40], &[0xAA; 128][..]].concat());
        }
        let (best, _) = capture.best("SSD1306", (128, 64), StartState::Initialised);
        assert_eq!((best.confidence, capture.all()[1].spec.name()), (Confidence::Medium, "SH1106"));
        // Without columns nothing tells them apart, and none is chosen.
        let mut capture = Capture::default();
        for page in 0..8 {
            capture.i2c(0x3C, &[0x00, 0xB0 | page]);
            capture.i2c(0x3C, &[&[0x40], &[0xAA; 16][..]].concat());
        }
        assert_eq!((capture.all().len(), detect_best(&capture.packets())), (2, None));
    }

    fn tft_init(capture: &mut Capture, vendor: &[(u8, usize)], madctl: u8, inversion: u8) {
        capture.command(0x01, &[]);
        capture.command(0x11, &[]);
        for &(command, len) in vendor { capture.command(command, &[0x2C, 0x2D, 0x2E, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D][..len]) }
        capture.command(0x36, &[madctl]);
        capture.command(0x3A, &[0x55]);
        capture.command(inversion, &[]);
        capture.command(0x29, &[]);
    }
    const ST7789: [(u8, usize); 9] = [(0xB2, 5), (0xB7, 1), (0xBB, 1), (0xC0, 1), (0xC2, 1), (0xC3, 1), (0xC4, 1), (0xC6, 1), (0xD0, 2)];
    const ST7735: [(u8, usize); 12] =
        [(0xB1, 3), (0xB2, 3), (0xB3, 6), (0xB4, 1), (0xC0, 3), (0xC1, 1), (0xC2, 2), (0xC3, 2), (0xC4, 2), (0xC5, 1), (0xE0, 16), (0xE1, 16)];
    const ILI9341: [(u8, usize); 14] = [
        (0xEF, 3), (0xCF, 3), (0xED, 4), (0xE8, 3), (0xCB, 5), (0xF7, 1), (0xEA, 2), (0xC0, 1), (0xC1, 1), (0xC5, 2), (0xC7, 1),
        (0xB1, 2), (0xB6, 3), (0xE0, 15),
    ];
    fn red(width: usize, height: usize) -> Vec<u8> { [0xF8, 0x00].repeat(width * height) }

    #[test]
    fn colour_tfts_by_their_own_commands() {
        for (name, vendor, madctl, inversion, (width, height), (left, top)) in [
            ("ST7789", &ST7789[..], 0x00, 0x21, (240u16, 240u16), (0, 0)),
            ("ST7789", &ST7789[..], 0x00, 0x21, (135, 240), (52, 40)),
            // This one's driver sends none of its own.
            ("ST7789", &[][..], 0x00, 0x21, (240, 320), (0, 0)),
            ("ST7735", &ST7735[..], 0xC8, 0x20, (128, 160), (2, 1)),
            ("ST7735", &ST7735[..], 0x00, 0x20, (128, 128), (2, 1)),
            ("ILI9341", &ILI9341[..], 0x48, 0x20, (240, 320), (0, 0)),
        ] {
            let mut capture = Capture::default();
            tft_init(&mut capture, vendor, madctl, inversion);
            capture.window((left, left + width - 1), (top, top + height - 1), &red(width as usize, height as usize));
            let packets = capture.packets();
            let best = detect_best(&packets).unwrap_or_else(|| panic!("{name}: {:#?}", capture.all()));
            assert_eq!((best.spec.name(), best.spec.geometry()), (name, (width as u32, height as u32)), "{best:#?}");
            assert_eq!((best.confidence, best.spec.start_state()), (Confidence::High, Some(StartState::PowerOn)));
            let mut display = best.spec.build();
            for packet in packets { display.feed_packet(packet) }
            for (x, y) in [(0, 0), (width as usize - 1, height as usize - 1)] { assert_eq!(pixel(&*display, x, y), [255, 0, 0], "{name}") }
        }
    }

    #[test]
    fn colour_tfts_in_mid_stream() {
        for (name, width, height) in [("ST7789", 240u16, 240u16), ("ST7735", 128, 160)] {
            let mut capture = Capture::default();
            for _ in 0..2 { capture.window((0, width - 1), (0, height - 1), &red(width as usize, height as usize)) }
            let (best, display) = capture.best(name, (width as u32, height as u32), StartState::Initialised);
            assert_eq!(best.confidence, Confidence::Medium);
            has_reason(&best, &format!("CASET 0..{}", width - 1));
            assert_eq!(pixel(&*display, width as usize - 1, height as usize - 1), [255, 0, 0]);
        }
        // Landscape, set before the capture, on the narrow glass; and with three bytes to a pixel.
        let mut capture = Capture::default();
        capture.window((40, 279), (53, 187), &[0xFC, 0x00, 0x00].repeat(240 * 135));
        let (_, display) = capture.best("ST7789", (135, 240), StartState::Initialised);
        assert_eq!(display.dimensions(), (240, 135));
        for (x, y) in [(0, 0), (239, 134)] { assert_eq!(pixel(&*display, x, y), [255, 0, 0]) }
        // Two controllers have a glass of 240 by 320, and here nothing tells them apart.
        let mut capture = Capture::default();
        capture.window((0, 319), (0, 239), &red(320, 240));
        let found = capture.all();
        assert_eq!(found.iter().map(|c| (c.spec.name(), c.spec.geometry(), c.confidence)).collect::<Vec<_>>(),
            [("ST7789", (240, 320), Confidence::Medium), ("ILI9341", (240, 320), Confidence::Medium)]);
        assert_eq!(detect_best(&capture.packets()), None);
        for candidate in found {
            let mut display = candidate.spec.build();
            for packet in capture.packets() { display.feed_packet(packet) }
            assert_eq!((display.dimensions(), pixel(&*display, 319, 239)), ((320, 240), [255, 0, 0]));
        }
        // A larger controller than any of these.
        let mut capture = Capture::default();
        capture.window((0, 319), (0, 479), &red(320, 480));
        capture.assert_nothing();
        // A small part of the picture names no glass.
        let mut capture = Capture::default();
        capture.window((10, 29), (30, 39), &red(20, 10));
        assert!(capture.all().iter().all(|candidate| candidate.confidence == Confidence::Low));
    }

    #[test]
    fn character_lcds_behind_an_expander() {
        for (addr, size, lines) in [
            (0x27, (16, 2), &[(0x80, "Temperature"), (0xC0, "21.5 C")][..]),
            (0x3F, (20, 4), &[(0x80, "line one"), (0xC0, "line two"), (0x94, "line three"), (0xD4, "line four")][..]),
        ] {
            let mut capture = Capture::default();
            for half in [0x30, 0x30, 0x30, 0x20] { for enable in [4, 0] { capture.i2c(addr, &[half | 8 | enable]) } }
            capture.expander(addr, 0, &[0x28, 0x0C, 0x01, 0x06]);
            let set_up = capture.0.len();
            for &(place, line) in lines {
                capture.expander(addr, 0, &[place]);
                capture.expander(addr, 1, line.as_bytes());
            }
            let shows = |display: &dyn DisplayEmulator| lines.iter().all(|(_, line)| text(display).contains(line));
            let (best, display) = capture.best("HD44780", size, StartState::PowerOn);
            assert_eq!((best.confidence, best.bus, shows(&*display)), (Confidence::High, DisplayBus::I2c { addr }, true));
            capture.0.drain(..set_up);
            let (best, display) = capture.best("HD44780", size, StartState::Initialised);
            assert!(best.confidence >= Confidence::Medium && shows(&*display));
            // From the second half of the first byte: the rest still reads.
            capture.0.drain(..2);
            let (best, display) = capture.best("HD44780", size, StartState::Initialised);
            assert!(matches!(best.spec, DisplayControllerSpec::CharacterLcd { bus_mode: LcdBusMode::FourBitHalfway, .. }));
            assert!(shows(&*display));
        }
    }

    #[test]
    fn character_lcds_on_their_own_bus() {
        for is_four_bit in [false, true] {
            let mut capture = Capture::default();
            let send = |capture: &mut Capture, rs: bool, bytes: &[u8]| for &byte in bytes {
                if !is_four_bit { capture.0.push(Sent::Parallel(rs, byte, false)); continue }
                for data in [byte >> 4, byte & 15] { capture.0.push(Sent::Parallel(rs, data, true)) }
            };
            send(&mut capture, false, if is_four_bit { &[0x33, 0x32, 0x28] } else { &[0x38, 0x38, 0x38] });
            send(&mut capture, false, &[0x0C, 0x01, 0x06]);
            let set_up = capture.0.len();
            send(&mut capture, false, &[0x80]);
            send(&mut capture, true, b"Hello, world");
            let (best, display) = capture.best("HD44780", (16, 2), StartState::PowerOn);
            assert_eq!((best.confidence, best.bus), (Confidence::High, DisplayBus::Parallel));
            assert!(text(&*display).starts_with("Hello, world"));
            capture.0.drain(..set_up);
            let (_, display) = capture.best("HD44780", (16, 2), StartState::Initialised);
            assert!(text(&*display).starts_with("Hello, world"));
        }
    }

    #[test]
    fn max7219_chains_by_frame_length() {
        for (chips, decode) in [(3usize, 0x00), (1, 0xFF)] {
            let mut capture = Capture::default();
            for (register, value) in [(0x0F, 0), (0x0C, 1), (0x0B, 7), (0x09, decode), (0x0A, 8)] { capture.spi(&[register, value].repeat(chips)) }
            let set_up = capture.0.len();
            for row in (1..=8).chain(1..=8) { capture.spi(&[row, row].repeat(chips)) }
            let height = if decode == 0 { 8 } else { 1 };
            let (best, _) = capture.best("MAX7219", (8 * chips as u32, height), StartState::PowerOn);
            assert_eq!(best.confidence, Confidence::High);
            has_reason(&best, &format!("{chips}-chip chain ({}B frames)", chips * 2));
            capture.0.drain(..set_up);
            let (best, _) = capture.best("MAX7219", (8 * chips as u32, 8), StartState::Initialised);
            assert_eq!(best.confidence, Confidence::Medium);
        }
    }

    #[test]
    fn apa102_strips_by_their_frames() {
        // The end frames of different drivers: four bytes of ones, as many as it takes, and zeros.
        for (count, end) in [(16usize, vec![0xFF; 4]), (16, vec![0xFF]), (60, vec![0xFF; 8]), (144, vec![0xFF; 9]), (30, vec![0; 4]), (64, vec![0xFF; 4])] {
            let leds: Vec<u8> = (0..count).flat_map(|led| [0xE8, led as u8, 90, 255 - led as u8]).collect();
            let frame = [&[0; 4], &leds[..], &end].concat();
            let mut capture = Capture::default();
            capture.spi(&frame);
            let size = if count == 64 { (8, 8) } else { (count as u32, 1) };
            assert!(capture.best("APA102", size, StartState::PowerOn).0.confidence >= Confidence::Medium);
            // Several, cut anywhere.
            let mut capture = Capture::default();
            for part in frame.repeat(4).chunks(7) { capture.spi(part) }
            assert_eq!(capture.best("APA102", size, StartState::PowerOn).0.confidence, Confidence::High);
        }
    }

    #[test]
    fn ws2812_counts_and_shapes() {
        for (count, white, shapes) in [
            (64u16, 0, &[(8, 8), (64, 1)][..]),
            (256, 0, &[(16, 16), (32, 8), (256, 1)][..]),
            (30, 9, &[(30, 1)][..]),
        ] {
            let mut capture = Capture::default();
            for _ in 0..2 { capture.0.push(Sent::Leds(vec![(1, 2, 3, white); count as usize])) }
            assert_eq!(capture.all().iter().map(|c| c.spec.geometry()).collect::<Vec<_>>(), shapes);
            let (best, _) = capture.best("WS2812", shapes[0], StartState::PowerOn);
            let DisplayControllerSpec::Ws2812(config) = best.spec else { panic!() };
            assert_eq!((best.confidence, config.order == LedOrder::Rgbw), (Confidence::High, white != 0));
        }
    }

    #[test]
    fn two_displays_on_one_bus_are_both_found() {
        let mut capture = Capture::default();
        capture.i2c(0x3C, &[&[0x00], &ssd1306_init(64)[..]].concat());
        ssd1306_frame(&mut capture, 0x3C, 64);
        capture.expander(0x27, 0, &[0x28, 0x0C, 0x01, 0x06, 0x80]);
        capture.expander(0x27, 1, b"Hello, world");
        assert_eq!(capture.all().iter().map(|c| c.spec.name()).collect::<Vec<_>>(), ["SSD1306", "HD44780"]);
        assert_eq!(detect_best(&capture.packets()).unwrap().spec.name(), "SSD1306");
    }

    fn random() -> impl FnMut() -> u8 {
        let mut seed = 0x2545_F491u32;
        move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 11) as u8
        }
    }

    #[test]
    fn other_i2c_devices_are_no_display() {
        assert_eq!((detect_display_controllers(&[]), detect_best(&[])), (vec![], None));
        let mut random = random();
        let mut capture = Capture::default();
        for round in 0..200u8 {
            // An EEPROM page, a pressure sensor and a motion sensor.
            capture.i2c(0x50, &[&[0, round], &std::array::from_fn::<u8, 16, _>(|_| random())[..]].concat());
            for bytes in [&[0xF4, 0x27][..], &[0xF7]] { capture.i2c(0x76, bytes) }
            for bytes in [&[0x6B, 0x00][..], &[0x1B, 0x08], &[0x3B]] { capture.i2c(0x68, bytes) }
            // Port expanders: a blinking output, a running light, and one with registers.
            for byte in [0x44, 0x40] { capture.i2c(0x20, &[byte]) }
            capture.i2c(0x21, &[1 << (round % 8)]);
            capture.i2c(0x22, &[0x12, random()]);
            // At the addresses of the OLEDs: a camera's 16-bit registers, and a bus scan.
            capture.i2c(0x3C, &[0x30 | round & 15, random(), random()]);
            capture.i2c(0x3D, &[]);
        }
        capture.assert_nothing();
        let mut capture = Capture::default();
        for addr in [0x20, 0x27, 0x3C, 0x3D, 0x3F] {
            for _ in 0..500 {
                let bytes: [u8; 6] = std::array::from_fn(|_| random());
                capture.i2c(addr, &bytes[..1 + random() as usize % 6]);
            }
        }
        capture.assert_nothing();
    }

    #[test]
    fn other_spi_and_parallel_devices_are_no_display() {
        let mut random = random();
        // A flash: status, reads of data, of erased memory and of zeros.
        let mut capture = Capture::default();
        for round in 0..200u8 {
            capture.spi(&[0x05, 0x00]);
            capture.spi(&[0x06]);
            let data: Vec<u8> = (0..64).map(|_| random()).collect();
            capture.spi(&[&[0x03, 0x00, round, 0x00], &data[..]].concat());
            capture.spi(&[&[0x03, 0x01, round, 0x00], &[0xFF; 64][..]].concat());
            capture.spi(&[&[0x03, 0x02, 0x00, 0x00], &[0x00; 64][..]].concat());
        }
        capture.assert_nothing();
        // Erased memory alone, as the reply line gives it.
        let mut capture = Capture::default();
        for _ in 0..20 { capture.spi(&[&[0; 4], &[0xFF; 64][..]].concat()) }
        capture.assert_nothing();
        // A converter's ramp and radio registers: two bytes to a frame, like one MAX7219.
        let mut capture = Capture::default();
        for value in (0..4096u16).step_by(16) { capture.spi(&value.to_be_bytes()) }
        capture.assert_nothing();
        let mut capture = Capture::default();
        for _ in 0..50 { for register in [0x07, 0x17, 0x07, 0x09] { capture.spi(&[register, 0xFF]) } }
        capture.assert_nothing();
        // Pixels without the line that marks commands: red on black.
        let mut capture = Capture::default();
        for _ in 0..50 { capture.spi(&[&[0; 40], &red(20, 1)[..], &[0; 40]].concat()) }
        capture.assert_nothing();
        for dc in [None, Some(true)] {
            let mut capture = Capture::default();
            for round in 0..2000 {
                let bytes: [u8; 8] = std::array::from_fn(|_| random());
                capture.0.push(Sent::Spi(dc.map(|_| round % 2 == 0), bytes[..1 + random() as usize % 8].to_vec()));
            }
            capture.assert_nothing();
        }
        // Short captures are where chance could look like a pattern.
        for _ in 0..3000 {
            let mut capture = Capture::default();
            for _ in 0..4 + random() % 28 {
                let bytes = [random(), random(), random(), random()];
                capture.i2c([0x27, 0x3C, 0x3D, 0x3F][random() as usize % 4], &bytes[..1 + random() as usize % 4]);
                capture.0.push(Sent::Spi([None, Some(false), Some(true)][random() as usize % 3], bytes[..1 + random() as usize % 4].to_vec()));
                capture.0.push(Sent::Parallel(random() & 1 != 0, random(), false));
            }
            assert!(capture.all().iter().all(|candidate| candidate.confidence == Confidence::Low), "{:#?}", capture.all());
        }
        for four_bit in [false, true] {
            let capture = Capture((0..2000).map(|_| Sent::Parallel(random() & 1 != 0, random(), four_bit)).collect());
            capture.assert_nothing();
        }
    }
}
