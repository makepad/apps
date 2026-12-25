//! Strips and matrices of addressable LEDs: WS2812 and its relatives, and APA102 over SPI.
#![forbid(unsafe_code)]

use super::*;

const BOARD: Rgb = [16, 16, 18];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LedLayout {
    /// Every row runs from the left.
    #[default]
    Progressive,
    /// Every second row runs from the right.
    Serpentine,
}

/// What the slots of a colour in [`DisplayBusPacket::LedPixels`] hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LedOrder {
    /// The decoder already put them in order.
    #[default]
    Rgb,
    /// Slots as sent by a green-first LED.
    Grb,
    /// With a white LED in the fourth slot.
    Rgbw,
    Grbw,
}

impl LedOrder {
    fn has_white(self) -> bool { matches!(self, Self::Rgbw | Self::Grbw) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LedMatrixConfig {
    pub width: u16,
    /// 1 for a strip.
    pub height: u16,
    pub layout: LedLayout,
    pub order: LedOrder,
    /// Picture pixels per LED.
    pub cell: u8,
}

impl LedMatrixConfig {
    pub fn strip(count: u16) -> Self { Self::matrix(count, 1, LedLayout::Progressive) }
    pub fn matrix(width: u16, height: u16, layout: LedLayout) -> Self {
        Self { width, height, layout, order: LedOrder::default(), cell: 12 }
    }
}

/// Where an APA102 stream is.
#[derive(Clone, Copy, Default)]
struct Apa102Stream {
    /// Zero bytes seen while waiting for a start frame, which has four.
    zeros: u8,
    /// The LED the next colour is for, once started.
    led: Option<usize>,
    word: [u8; 4],
    word_len: usize,
}

#[derive(Clone)]
pub struct LedMatrix {
    config: LedMatrixConfig,
    /// Red, green, blue and white, in chain order.
    leds: Vec<[u8; 4]>,
    stream: Apa102Stream,
    /// LEDs set by the last frame.
    last_count: usize,
    packets: u64,
    dirty: Option<DisplayRect>,
}

impl LedMatrix {
    pub fn new(mut config: LedMatrixConfig) -> Self {
        config.width = config.width.max(1);
        config.height = config.height.max(1);
        config.cell = config.cell.max(1);
        let mut matrix = Self {
            leds: vec![[0; 4]; config.width as usize * config.height as usize],
            config,
            stream: Apa102Stream::default(),
            last_count: 0,
            packets: 0,
            dirty: None,
        };
        matrix.mark_all();
        matrix
    }

    fn mark_all(&mut self) {
        let (width, height) = self.dimensions();
        self.dirty = Some(DisplayRect::new(0, 0, width, height));
    }

    /// The column and row of an LED in the chain.
    fn place_of(&self, led: usize) -> (usize, usize) {
        let width = self.config.width as usize;
        let (column, row) = (led % width, led / width);
        let runs_back = self.config.layout == LedLayout::Serpentine && row % 2 == 1;
        (if runs_back { width - 1 - column } else { column }, row)
    }

    fn set(&mut self, led: usize, color: [u8; 4]) {
        let Some(old) = self.leds.get_mut(led) else { return };
        if *old == color { return }
        *old = color;
        let cell = self.config.cell as u32;
        let (column, row) = self.place_of(led);
        grow(&mut self.dirty, DisplayRect::new(column as u32 * cell, row as u32 * cell, cell, cell));
    }

    /// One byte of an APA102 stream: four zeros, then per LED `111` with five bits of brightness,
    /// blue, green and red.
    fn apa102(&mut self, byte: u8) {
        let Some(led) = self.stream.led else {
            if byte == 0 {
                self.stream.zeros = (self.stream.zeros + 1).min(4);
                return;
            }
            let is_first = self.stream.zeros == 4 && byte >= 0xE0;
            self.stream = Apa102Stream::default();
            if is_first {
                self.stream = Apa102Stream { led: Some(0), word: [byte, 0, 0, 0], word_len: 1, ..self.stream };
                self.last_count = 0;
            }
            return;
        };
        self.stream.word[self.stream.word_len] = byte;
        self.stream.word_len += 1;
        if self.stream.word_len < 4 { return }
        self.stream.word_len = 0;
        let [head, blue, green, red] = self.stream.word;
        if head < 0xE0 {
            // A start frame, or a stream out of step: wait for the next start.
            self.stream = Apa102Stream { zeros: if self.stream.word == [0; 4] { 4 } else { 0 }, ..Default::default() };
            return;
        }
        let level = ((head & 31) as u32 * 255 / 31) as u8;
        let [red, green, blue] = dim([red, green, blue], level);
        self.set(led, [red, green, blue, 0]);
        self.last_count = led + 1;
        // What follows the last LED is the end frame.
        self.stream.led = Some(led + 1).filter(|&next| next < self.leds.len());
    }
}

impl DisplayEmulator for LedMatrix {
    fn name(&self) -> &'static str { if self.config.height == 1 { "LED strip" } else { "LED matrix" } }

    fn dimensions(&self) -> (u32, u32) {
        let cell = self.config.cell as u32;
        (self.config.width as u32 * cell, self.config.height as u32 * cell)
    }

    fn reset(&mut self) { *self = Self::new(self.config) }

    fn feed_packet(&mut self, packet: DisplayBusPacket) {
        match packet {
            DisplayBusPacket::LedPixels { colors_rgbw } => {
                let order = self.config.order;
                for (led, &(a, b, c, white)) in colors_rgbw.iter().enumerate().take(self.leds.len()) {
                    let (red, green) = if matches!(order, LedOrder::Grb | LedOrder::Grbw) { (b, a) } else { (a, b) };
                    self.set(led, [red, green, c, if order.has_white() { white } else { 0 }]);
                }
                self.last_count = colors_rgbw.len();
            }
            DisplayBusPacket::SpiTransfer { bytes, .. } => bytes.iter().for_each(|&byte| self.apa102(byte)),
            // LEDs have no reset line; the pulse stands for a power cycle.
            DisplayBusPacket::ResetPulse => {
                self.leds.fill([0; 4]);
                self.stream = Apa102Stream::default();
                self.last_count = 0;
                self.mark_all();
            }
            _ => return,
        }
        self.packets += 1;
    }

    fn render_rgba(&self, out: &mut Vec<u8>) {
        let cell = self.config.cell as usize;
        let mut canvas = Canvas::new(out, self.dimensions(), BOARD);
        for (led, &[red, green, blue, white]) in self.leds.iter().enumerate() {
            let (column, row) = self.place_of(led);
            canvas.led(column * cell, row * cell, cell, [red, green, blue].map(|v| v.saturating_add(white)));
        }
    }

    fn summary(&self) -> DisplayStateSummary {
        let (width, height) = self.dimensions();
        let lit = self.leds.iter().filter(|led| **led != [0; 4]).count();
        DisplayStateSummary {
            controller: self.name(),
            width,
            height,
            is_on: lit > 0,
            is_inverted: false,
            brightness: self.leds.iter().flatten().copied().max().unwrap_or(0),
            packets: self.packets,
            ignored: 0,
            cursor: None,
            window: None,
            details: vec![
                ("LEDs", self.leds.len().to_string()),
                ("LEDs lit", lit.to_string()),
                // More than the LEDs there are: the strip is longer than it is set up here.
                ("LEDs in last frame", self.last_count.to_string()),
                ("Layout", match self.config.layout {
                    LedLayout::Progressive => "progressive",
                    LedLayout::Serpentine => "serpentine",
                }.into()),
            ],
        }
    }

    fn dirty_rect(&self) -> Option<DisplayRect> { self.dirty }
    fn clear_dirty(&mut self) { self.dirty = None }
    fn boxed_clone(&self) -> Box<dyn DisplayEmulator> { Box::new(self.clone()) }
}
