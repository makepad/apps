//! MAX7219 LED drivers in a chain, on 8x8 matrices or 7-segment digits.
#![forbid(unsafe_code)]

use super::*;

const MAX_CHIPS: usize = 8;
const GLASS: Rgb = [14, 8, 8];
const UNLIT: Rgb = [44, 16, 16];
const LIT: Rgb = [255, 48, 32];
/// Picture pixels per matrix LED.
const LED_CELL: usize = 10;
/// Picture pixels per 7-segment digit.
const DIGIT_WIDTH: usize = 24;
const DIGIT_HEIGHT: usize = 36;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LedDriverView {
    /// An 8x8 matrix per chip: digit 0 is the top row, bit 7 the left column.
    #[default]
    Matrix,
    /// Eight digits per chip, digit 0 on the right.
    SevenSegment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LedDriverConfig {
    /// Chips in the chain, 1 to 8. Chip 0 is the one the host's data line enters.
    pub chips: u8,
    pub view: LedDriverView,
    /// The data enters on the right, so chip 0 is the rightmost, as on the common matrix modules.
    pub first_chip_on_right: bool,
    pub start: StartState,
}

impl Default for LedDriverConfig {
    fn default() -> Self { Self { chips: 1, view: LedDriverView::Matrix, first_chip_on_right: false, start: StartState::PowerOn } }
}

#[derive(Clone, Copy)]
struct Chip {
    digits: [u8; 8],
    /// The digits that show a Code B character, by bit.
    decode: u8,
    intensity: u8,
    /// The last digit driven.
    scan_limit: u8,
    is_awake: bool,
    is_test: bool,
}

impl Chip {
    fn new(state: StartState) -> Self {
        let ready = state == StartState::Initialised;
        Self { digits: [0; 8], decode: 0, intensity: if ready { 7 } else { 0 }, scan_limit: if ready { 7 } else { 0 }, is_awake: ready, is_test: false }
    }

    /// The segments a digit lights: bit 7 the point, bits 6 to 0 segments A to G.
    fn segments(&self, digit: usize) -> u8 {
        if self.is_test { return 0xFF }
        if !self.is_awake || digit > self.scan_limit as usize { return 0 }
        let value = self.digits[digit];
        if self.decode >> digit & 1 == 0 { return value }
        // 0 to 9, then -, E, H, L, P and blank.
        const CODE_B: [u8; 16] = [
            0x7E, 0x30, 0x6D, 0x79, 0x33, 0x5B, 0x5F, 0x70, 0x7F, 0x7B, 0x01, 0x4F, 0x37, 0x0E, 0x67, 0x00,
        ];
        CODE_B[(value & 15) as usize] | value & 0x80
    }

    /// The lowest intensity is still readable.
    fn level(&self) -> u8 { if self.is_test { 255 } else { 90 + self.intensity * 11 } }
}

#[derive(Clone)]
pub struct LedDriverChain {
    config: LedDriverConfig,
    chips: [Chip; MAX_CHIPS],
    /// The chain's shift register; the last byte shifted in is the first, in chip 0.
    shifted: [u8; 2 * MAX_CHIPS],
    packets: u64,
    ignored: u64,
    dirty: Option<DisplayRect>,
}

impl LedDriverChain {
    pub fn new(mut config: LedDriverConfig) -> Self {
        config.chips = config.chips.clamp(1, MAX_CHIPS as u8);
        let mut chain = Self {
            config,
            chips: [Chip::new(config.start); MAX_CHIPS],
            shifted: [0; 2 * MAX_CHIPS],
            packets: 0,
            ignored: 0,
            dirty: None,
        };
        chain.mark_all();
        chain
    }

    fn mark_all(&mut self) {
        let (width, height) = self.dimensions();
        self.dirty = Some(DisplayRect::new(0, 0, width, height));
    }

    fn chip_size(&self) -> (usize, usize) {
        match self.config.view {
            LedDriverView::Matrix => (8 * LED_CELL, 8 * LED_CELL),
            LedDriverView::SevenSegment => (8 * DIGIT_WIDTH, DIGIT_HEIGHT),
        }
    }

    /// The left edge of a chip's part of the picture.
    fn chip_x(&self, chip: usize) -> usize {
        let place = if self.config.first_chip_on_right { self.config.chips as usize - 1 - chip } else { chip };
        place * self.chip_size().0
    }

    /// Chip select rises: every chip takes the 16 bits it holds.
    fn latch(&mut self) {
        for index in 0..self.config.chips as usize {
            let (value, register) = (self.shifted[2 * index], self.shifted[2 * index + 1] & 15);
            let chip = &mut self.chips[index];
            match register {
                // No operation: how a host skips a chip.
                0 => continue,
                1..=8 => chip.digits[register as usize - 1] = value,
                0x9 => chip.decode = value,
                0xA => chip.intensity = value & 15,
                0xB => chip.scan_limit = value & 7,
                0xC => chip.is_awake = value & 1 != 0,
                0xF => chip.is_test = value & 1 != 0,
                _ => {
                    self.ignored += 1;
                    continue;
                }
            }
            let (width, height) = self.chip_size();
            let part = DisplayRect::new(self.chip_x(index) as u32, 0, width as u32, height as u32);
            grow(&mut self.dirty, part);
        }
    }
}

/// Segments A to G: left, top, width and height within a digit.
const SEGMENTS: [(usize, usize, usize, usize); 7] = [
    (6, 3, 10, 3),
    (16, 6, 3, 11),
    (16, 20, 3, 11),
    (6, 31, 10, 3),
    (3, 20, 3, 11),
    (3, 6, 3, 11),
    (6, 17, 10, 3),
];
const POINT: (usize, usize, usize, usize) = (20, 31, 3, 3);

impl DisplayEmulator for LedDriverChain {
    fn name(&self) -> &'static str { "MAX7219" }

    fn dimensions(&self) -> (u32, u32) {
        let (width, height) = self.chip_size();
        ((width * self.config.chips as usize) as u32, height as u32)
    }

    fn reset(&mut self) { *self = Self::new(self.config) }

    fn feed_packet(&mut self, packet: DisplayBusPacket) {
        match packet {
            DisplayBusPacket::SpiTransfer { bytes, cs_deasserted, .. } => {
                for &byte in bytes {
                    self.shifted.rotate_right(1);
                    self.shifted[0] = byte;
                }
                if cs_deasserted { self.latch() }
            }
            // The chip has no reset pin; its module may have one that cuts the power.
            DisplayBusPacket::ResetPulse => {
                self.chips = [Chip::new(StartState::PowerOn); MAX_CHIPS];
                self.shifted = [0; 2 * MAX_CHIPS];
                self.mark_all();
            }
            _ => return,
        }
        self.packets += 1;
    }

    fn render_rgba(&self, out: &mut Vec<u8>) {
        let mut canvas = Canvas::new(out, self.dimensions(), GLASS);
        for (index, chip) in self.chips.iter().enumerate().take(self.config.chips as usize) {
            let left = self.chip_x(index);
            let lit = dim(LIT, chip.level());
            for digit in 0..8 {
                let segments = chip.segments(digit);
                let color = |bit: usize| if segments >> bit & 1 != 0 { lit } else { UNLIT };
                match self.config.view {
                    LedDriverView::Matrix => for column in 0..8 {
                        canvas.led(left + column * LED_CELL, digit * LED_CELL, LED_CELL, color(7 - column));
                    },
                    LedDriverView::SevenSegment => {
                        let left = left + (7 - digit) * DIGIT_WIDTH;
                        for (segment, &(x, y, width, height)) in SEGMENTS.iter().chain([&POINT]).enumerate() {
                            // The point is bit 7, segment A bit 6.
                            canvas.fill(left + x, y, width, height, color(if segment == 7 { 7 } else { 6 - segment }));
                        }
                    }
                }
            }
        }
    }

    fn summary(&self) -> DisplayStateSummary {
        let (width, height) = self.dimensions();
        let chips = &self.chips[..self.config.chips as usize];
        let list = |value: fn(&Chip) -> String| chips.iter().map(value).collect::<Vec<_>>().join(", ");
        DisplayStateSummary {
            controller: self.name(),
            width,
            height,
            is_on: chips.iter().any(|chip| chip.is_awake || chip.is_test),
            is_inverted: false,
            brightness: chips.iter().map(|chip| chip.intensity * 17).max().unwrap_or(0),
            packets: self.packets,
            ignored: self.ignored,
            cursor: None,
            window: None,
            details: vec![
                ("Chips", chips.len().to_string()),
                ("Intensity", list(|chip| chip.intensity.to_string())),
                ("Digits driven", list(|chip| (chip.scan_limit + 1).to_string())),
                ("Code B digits", list(|chip| format!("0x{:02X}", chip.decode))),
                ("Shutdown", list(|chip| if chip.is_awake { "no" } else { "yes" }.into())),
                ("Display test", list(|chip| if chip.is_test { "on" } else { "off" }.into())),
            ],
        }
    }

    fn dirty_rect(&self) -> Option<DisplayRect> { self.dirty }
    fn clear_dirty(&mut self) { self.dirty = None }
    fn boxed_clone(&self) -> Box<dyn DisplayEmulator> { Box::new(self.clone()) }
}
