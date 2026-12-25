//! The display a captured bus drives: its traffic as display packets, and the screen of the
//! controller chosen for it.
use crate::{
    bus_decode::{Config, Protocol},
    bus_record::Record,
    display_emu::{
        detect::{detect_display_controllers, Confidence, DisplayBus, DisplayCandidate, DisplayControllerSpec, LcdBusMode},
        hd44780::LcdConfig,
        led_matrix::{LedLayout, LedMatrixConfig},
        max7219::LedDriverConfig,
        ssd1306::OledConfig,
        tft_spi::TftConfig,
        DisplayBusPacket, DisplayEmulator, DisplayStateSummary, PacketLog,
    },
    protocols::{spi, Kind},
};

/// Collects the bytes of one transaction.
#[derive(Default)]
struct Transaction { time: f64, addr: Option<u8>, bytes: Vec<u8> }

impl Transaction {
    fn end(&mut self, log: &mut PacketLog) {
        if let Some(addr) = self.addr.take().filter(|_| !self.bytes.is_empty()) {
            log.push(self.time, DisplayBusPacket::I2cWrite { addr, bytes: &self.bytes });
        }
        self.bytes.clear();
    }
}

/// The record's traffic as a display would take it.
fn packets(r: &Record) -> Result<PacketLog, String> {
    let mut log = PacketLog::default();
    match r.config.protocol {
        Protocol::I2c => {
            let mut open = Transaction::default();
            for e in r.events() {
                match (e.kind, e.value) {
                    (Kind::Data, Some(byte)) => open.bytes.push(byte as u8),
                    (Kind::AddressWrite, Some(byte)) => {
                        open.end(&mut log);
                        // A display that does not answer does not listen.
                        open.addr = (e.bits == 8 && e.ack == Some(true)).then_some((byte >> 1) as u8);
                        open.time = r.time(e.start);
                    }
                    _ => open.end(&mut log),
                }
            }
            open.end(&mut log);
        }
        Protocol::Spi => spi_packets(r, &mut log)?,
        Protocol::Ws2812 => {
            let (mut colors, mut time) = (Vec::new(), 0.);
            let mut latch = |colors: &mut Vec<_>, time| {
                if !colors.is_empty() { log.push(time, DisplayBusPacket::LedPixels { colors_rgbw: colors.as_slice() }) }
                colors.clear();
            };
            for e in r.events() {
                match (e.kind, e.value) {
                    (Kind::Color, Some(v)) => {
                        if colors.is_empty() { time = r.time(e.start) }
                        let [red, green, blue, white] = if e.bits == 32 { v as u32 } else { (v as u32) << 8 }.to_be_bytes();
                        colors.push((red, green, blue, white));
                    }
                    (Kind::Reset, _) => latch(&mut colors, time),
                    _ => {}
                }
            }
            latch(&mut colors, time);
        }
        Protocol::Parallel => {
            let bits = r.config.param("bits");
            if !matches!(bits, 5 | 9) {
                return Err("A character LCD needs 5 or 9 bits: D4–D7 or D0–D7, then RS as the highest bit, with E as the clock".into());
            }
            for e in r.events() {
                let Some(word) = e.value.filter(|_| e.kind == Kind::Data) else { continue };
                let rs = word >> (bits - 1) & 1 != 0;
                let data = word as u8 & if bits == 5 { 0x0F } else { 0xFF };
                log.push(r.time(e.start), DisplayBusPacket::ParallelWrite { rs, data, four_bit: bits == 5 });
            }
        }
        other => return Err(format!("{} drives no display. Decode I2C, SPI, WS2812 or Parallel", other.name())),
    }
    Ok(log)
}

/// A screen takes more words than the event table lists, so these come straight from the samples.
fn spi_packets(r: &Record, log: &mut PacketLog) -> Result<(), String> {
    let (bus, params) = (&r.bus, &r.config.params);
    let width = params[spi::BITS];
    if width % 8 != 0 {
        return Err("A display takes words of 8, 16, 24 or 32 bits".into());
    }
    let (mut bytes, mut dc, mut time) = (Vec::new(), None, 0.);
    let mut send = |bytes: &mut Vec<u8>, dc, time, cs_deasserted| {
        if !bytes.is_empty() { log.push(time, DisplayBusPacket::SpiTransfer { dc, bytes: bytes.as_slice(), cs_deasserted }) }
        bytes.clear();
    };
    spi::words(bus, params, |item| match item {
        spi::Item::Word { first, last, words } => {
            let level = bus.has(spi::DC).then(|| bus.high(spi::DC, last));
            if level != dc { send(&mut bytes, dc, time, false) }
            if bytes.is_empty() { time = r.time(first) }
            dc = level;
            bytes.extend_from_slice(&words[0].to_be_bytes()[8 - width as usize / 8..]);
        }
        spi::Item::End { cut, .. } => send(&mut bytes, dc, time, cut != spi::Cut::CaptureEnded),
    });
    Ok(())
}

/// The controllers a record's traffic could be for, the likeliest first.
pub fn detect(r: &Record) -> Result<Vec<DisplayCandidate>, String> {
    let log = packets(r)?;
    if log.is_empty() {
        return Err("No writes to a display in this record".into());
    }
    Ok(detect_display_controllers(&log.packets().collect::<Vec<_>>()))
}

/// The controllers a protocol can drive, for a choice by hand.
pub fn choices(protocol: Protocol) -> Vec<DisplayControllerSpec> {
    use DisplayControllerSpec::*;
    let lcd = |config, bus_mode| CharacterLcd { config, bus_mode };
    let oleds = [Oled(OledConfig::ssd1306(64)), Oled(OledConfig::ssd1306(32)), Oled(OledConfig::sh1106())];
    let tft = |config| Tft { config, madctl: None, colmod: None };
    match protocol {
        Protocol::I2c => oleds.into_iter().chain([lcd(LcdConfig::lcd_16x2(), LcdBusMode::FourBit), lcd(LcdConfig::lcd_20x4(), LcdBusMode::FourBit)]).collect(),
        Protocol::Spi => oleds.into_iter().chain([
            tft(TftConfig::st7789()), tft(TftConfig::st7789_135x240()), tft(TftConfig::st7735()), tft(TftConfig::ili9341()),
            LedDriver(LedDriverConfig::default()), LedDriver(LedDriverConfig { chips: 4, first_chip_on_right: true, ..Default::default() }),
        ]).collect(),
        Protocol::Parallel => vec![lcd(LcdConfig::lcd_16x2(), LcdBusMode::EightBit), lcd(LcdConfig::lcd_20x4(), LcdBusMode::EightBit)],
        Protocol::Ws2812 => vec![
            Ws2812(LedMatrixConfig::strip(16)), Ws2812(LedMatrixConfig::matrix(8, 8, LedLayout::Progressive)),
            Ws2812(LedMatrixConfig::matrix(16, 16, LedLayout::Serpentine)), Ws2812(LedMatrixConfig::matrix(32, 8, LedLayout::Serpentine)),
        ],
        _ => Vec::new(),
    }
}

/// `SSD1306 128×64`.
pub fn spec_text(spec: &DisplayControllerSpec) -> String {
    let (width, height) = spec.geometry();
    format!("{} {width}×{height}", spec.name())
}

/// `SSD1306 128×64 · 0x3C · high`.
pub fn candidate_text(c: &DisplayCandidate) -> String {
    let bus = match c.bus {
        DisplayBus::I2c { addr } => format!(" · 0x{addr:02X}"),
        _ => String::new(),
    };
    let confidence = match c.confidence { Confidence::High => "high", Confidence::Medium => "medium", Confidence::Low => "low" };
    format!("{}{bus} · {confidence}", spec_text(&c.spec))
}

/// The findings that tell this controller from its relatives. The scans add those last.
pub fn evidence(c: &DisplayCandidate) -> String {
    c.reasons[c.reasons.len().saturating_sub(3)..].join(", ")
}

/// What a protocol's setup lacks to show a display.
pub fn hint(c: &Config) -> &'static str {
    match c.protocol {
        Protocol::Spi if !c.pins[spi::DC].assigned() => "Set the D/C input in Inputs & format: an OLED or TFT needs it",
        _ => "",
    }
}

/// The screen of one display, after the traffic of every acquisition it was given.
pub struct Screen {
    pub spec: DisplayControllerSpec,
    display: Box<dyn DisplayEmulator>,
    /// The acquisition it took last. Reading one twice would write it twice.
    hardware: Option<u64>,
    pub size: (usize, usize),
    /// Rows of blue, green, red and alpha bytes, as textures take them.
    pub pixels: Vec<u32>,
    pub summary: DisplayStateSummary,
}

impl Screen {
    pub fn new(spec: DisplayControllerSpec) -> Self {
        let mut screen = Self { display: spec.build(), spec, hardware: None, size: (0, 0), pixels: Vec::new(), summary: Default::default() };
        screen.render();
        screen
    }

    /// The screen once this record's traffic reached it too.
    pub fn after(&self, r: &Record) -> Result<Self, String> {
        let mut next = Self {
            spec: self.spec, display: self.display.clone(), hardware: self.hardware, size: self.size,
            pixels: Vec::new(), summary: Default::default(),
        };
        if next.hardware.replace(r.hardware) != Some(r.hardware) {
            for packet in packets(r)?.packets() { next.display.feed_packet(packet) }
        }
        next.render();
        Ok(next)
    }

    fn render(&mut self) {
        let mut rgba = Vec::new();
        self.display.render_rgba(&mut rgba);
        let (width, height) = self.display.dimensions();
        self.size = (width as usize, height as usize);
        self.pixels = rgba.chunks_exact(4).map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
        self.summary = self.display.summary();
    }

    /// The controller's state in a line.
    pub fn text(&self) -> String {
        let s = &self.summary;
        let ignored = if s.ignored == 0 { String::new() } else { format!(" · {} not understood", s.ignored) };
        let inverted = if s.is_inverted { " · inverted" } else { "" };
        format!("{}{inverted} · brightness {} % · {} packets{ignored}", if s.is_on { "On" } else { "Off" }, u32::from(s.brightness) * 100 / 255, s.packets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bus_decode::PinSource, bus_measure::tests::{i2c, record}};

    const INIT: [u8; 26] = [
        0x00, 0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x00, 0xA1, 0xC8, 0xDA, 0x12, 0x81, 0xFF, 0xD9, 0xF1,
        0xDB, 0x40, 0xA4, 0xA6, 0xAF,
    ];

    #[test]
    fn an_oled_on_i2c_is_found_and_shows_its_picture() {
        let setup = [&[0x78], &INIT[..]].concat();
        let picture = [&[0x78, 0x40], &[0x0F; 1024][..]].concat();
        let r = record(Config::default(), i2c(&[&setup, &picture], true), 2.5e-7);
        let found = detect(&r).unwrap();
        assert_eq!(candidate_text(&found[0]), "SSD1306 128×64 · 0x3C · high");
        let screen = Screen::new(found[0].spec).after(&r).unwrap();
        assert!(screen.size == (128, 64) && screen.summary.is_on);
        // Four lit rows, then four dark ones.
        let lit = |y: usize| screen.pixels[y * 128 + 5] == 0xFF5A_D2FF;
        assert!((0..64).all(|y| lit(y) == (y % 8 < 4)));
        assert_eq!(screen.text(), "On · brightness 100 % · 2 packets");
        // The same acquisition again changes nothing.
        assert_eq!(screen.after(&r).unwrap().summary.packets, 2);
    }

    #[test]
    fn spi_words_carry_the_level_of_the_data_command_line() {
        // MOSI on bit 0, CLK on 1, CS on 2 and D/C on 3.
        let mut words = vec![4u16; 4];
        for (dc, byte) in [(0, 0x2Au16), (8, 0x01), (8, 0x02), (0, 0x2C)] {
            for bit in (0..8).rev().map(|n| byte >> n & 1) {
                words.extend([dc | bit, dc | bit | 2]);
            }
        }
        words.extend([0, 4, 4]);
        let mut c = Config::new(Protocol::Spi);
        assert!(!hint(&c).is_empty());
        c.pins[spi::DC] = PinSource::Logic(3);
        assert!(hint(&c).is_empty());
        let log = packets(&record(c, words, 1e-7)).unwrap();
        let sent: Vec<_> = log.packets().collect();
        let transfer = |dc, bytes, cs_deasserted| DisplayBusPacket::SpiTransfer { dc: Some(dc), bytes, cs_deasserted };
        assert_eq!(sent, [transfer(false, &[0x2A], false), transfer(true, &[1, 2], false), transfer(false, &[0x2C], true)]);
    }

    #[test]
    fn led_colours_and_lcd_strobes_become_packets_and_other_buses_say_why_not() {
        // Two pixels in GRB order at 20 MS/s, then the latch.
        let bit = |one: bool| if one { [[1u16; 16].as_slice(), &[0; 9]].concat() } else { [[1; 7].as_slice(), &[0; 18]].concat() };
        let mut words = vec![0u16; 1200];
        for value in [0x10_20_30u32, 0x01_02_03] {
            words.extend((0..24).rev().flat_map(|n| bit(value >> n & 1 != 0)));
        }
        words.extend([0; 1200]);
        let log = packets(&record(Config::new(Protocol::Ws2812), words, 5e-8)).unwrap();
        assert_eq!(log.packets().collect::<Vec<_>>(), [DisplayBusPacket::LedPixels { colors_rgbw: &[(0x20, 0x10, 0x30, 0), (2, 1, 3, 0)] }]);
        // D4 to D7 on bits 0 to 3, RS on 4 and E on 8, read as E falls.
        let words = [0x14u16, 0x11, 0x03].into_iter().flat_map(|v| [v, v | 0x100, v | 0x100, v]).collect();
        let mut c = Config::new(Protocol::Parallel);
        c.set("bits", 5).unwrap();
        c.set("clock", 2).unwrap();
        let log = packets(&record(c, words, 1e-6)).unwrap();
        let strobe = |rs, data| DisplayBusPacket::ParallelWrite { rs, data, four_bit: true };
        assert_eq!(log.packets().collect::<Vec<_>>(), [strobe(true, 4), strobe(true, 1), strobe(false, 3)]);
        let mut c = Config::new(Protocol::Uart);
        c.pins[1] = PinSource::Unassigned;
        assert!(detect(&record(c, vec![1; 400], 1e-6)).unwrap_err().starts_with("UART drives no display"));
        // Every choice by hand draws from the start.
        for protocol in Protocol::ALL {
            for spec in choices(protocol) {
                let screen = Screen::new(spec);
                assert_eq!(screen.pixels.len(), screen.size.0 * screen.size.1, "{}", spec_text(&spec));
            }
        }
    }
}
