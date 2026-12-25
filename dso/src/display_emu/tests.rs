use super::{hd44780::*, led_matrix::*, max7219::*, ssd1306::*, tft_spi::*, *};

struct Picture { width: usize, pixels: Vec<u8> }

impl Picture {
    fn of(display: &dyn DisplayEmulator) -> Self {
        // A larger, used buffer: every pixel must be drawn anew.
        let mut pixels = vec![77; 1_000_000];
        display.render_rgba(&mut pixels);
        let (width, height) = display.dimensions();
        assert_eq!(pixels.len(), width as usize * height as usize * 4);
        assert!(pixels.iter().skip(3).step_by(4).all(|&alpha| alpha == 255));
        Self { width: width as usize, pixels }
    }
    fn at(&self, x: usize, y: usize) -> Rgb {
        let at = (y * self.width + x) * 4;
        [self.pixels[at], self.pixels[at + 1], self.pixels[at + 2]]
    }
    fn is_lit(&self, x: usize, y: usize) -> bool { self.at(x, y).iter().any(|&v| v > 60) }
}

fn i2c(display: &mut dyn DisplayEmulator, addr: u8, bytes: &[u8]) {
    display.feed_packet(DisplayBusPacket::I2cWrite { addr, bytes });
}
fn spi(display: &mut dyn DisplayEmulator, is_data: bool, bytes: &[u8]) {
    display.feed_packet(DisplayBusPacket::SpiTransfer { dc: Some(is_data), bytes, cs_deasserted: true });
}
fn detail(display: &dyn DisplayEmulator, name: &str) -> String {
    display.summary().details.into_iter().find(|(key, _)| *key == name).unwrap().1
}

/// A driver's usual set-up: horizontal addressing, upright on the common modules.
const OLED_INIT: [u8; 25] = [
    0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x00, 0xA1, 0xC8, 0xDA, 0x12, 0x81, 0xFF, 0xD9, 0xF1,
    0xDB, 0x40, 0xA4, 0xA6, 0xAF,
];

#[test]
fn ssd1306_draws_a_checkerboard_over_either_bus() {
    let mut over_i2c = Oled::new(OledConfig::ssd1306(64));
    let mut over_spi = over_i2c.clone();
    // Each command and parameter in a transaction of its own, then the whole screen in 16s.
    for byte in OLED_INIT { i2c(&mut over_i2c, 0x3C, &[0x00, byte]) }
    spi(&mut over_spi, false, &OLED_INIT);
    let screen: Vec<u8> = (0..1024).map(|i| if i % 2 == 0 { 0x55 } else { 0xAA }).collect();
    for part in screen.chunks(16) { i2c(&mut over_i2c, 0x3C, &[&[0x40], part].concat()) }
    spi(&mut over_spi, true, &screen);
    for display in [&over_i2c, &over_spi] {
        let picture = Picture::of(display);
        for y in 0..64 {
            for x in 0..128 { assert_eq!(picture.is_lit(x, y), (x + y) % 2 == 0, "{x} {y}") }
        }
        assert_eq!(picture.at(0, 0), [90, 210, 255]);
        let summary = display.summary();
        assert_eq!((summary.controller, summary.width, summary.height), ("SSD1306", 128, 64));
        assert_eq!((summary.is_on, summary.is_inverted, summary.brightness, summary.ignored), (true, false, 255, 0));
        // The pointer is back at the start.
        assert_eq!((summary.cursor, summary.window), (Some((0, 0)), Some(DisplayRect::new(0, 0, 128, 64))));
    }
    let packets = over_i2c.summary().packets;
    i2c(&mut over_i2c, 0x3D, &[0x00, 0xAE]);
    assert_eq!((over_i2c.summary().packets, over_i2c.summary().is_on), (packets, true));
}

#[test]
fn ssd1306_addressing_modes_place_bytes() {
    let mut oled = Oled::new(OledConfig { start: StartState::Initialised, ..OledConfig::ssd1306(64) });
    // Vertical, in columns 10 to 11 of pages 2 to 3: down the first column, then the second.
    i2c(&mut oled, 0x3C, &[0x00, 0x20, 0x01, 0x21, 10, 11, 0x22, 2, 3]);
    assert_eq!(oled.summary().window, Some(DisplayRect::new(10, 16, 2, 16)));
    oled.clear_dirty();
    i2c(&mut oled, 0x3C, &[0x40, 0x01, 0x80, 0xFF]);
    assert_eq!(oled.dirty_rect(), Some(DisplayRect::new(10, 16, 2, 16)));
    let picture = Picture::of(&oled);
    let lit = |x| (0..64).filter(|&y| picture.is_lit(x, y)).collect::<Vec<_>>();
    assert_eq!((lit(10), lit(11), lit(9)), (vec![16, 31], (16..24).collect(), vec![]));
    // Horizontal wraps from page to page inside the window.
    i2c(&mut oled, 0x3C, &[0x00, 0x20, 0x00, 0x21, 126, 127, 0x22, 6, 7]);
    i2c(&mut oled, 0x3C, &[0x40, 1, 2, 4, 8, 16]);
    let picture = Picture::of(&oled);
    let lit = |x| (0..64).filter(|&y| picture.is_lit(x, y)).collect::<Vec<_>>();
    assert_eq!((lit(126), lit(127)), (vec![52, 58], vec![49, 59]));
    // Page mode through single control bytes: page 1, column 0x25; the page stays.
    i2c(&mut oled, 0x3C, &[0x80, 0x20, 0x80, 0x02, 0x80, 0xB1, 0x80, 0x05, 0x80, 0x12, 0xC0, 0x01, 0x40, 0x03]);
    let picture = Picture::of(&oled);
    assert!(picture.is_lit(0x25, 8) && !picture.is_lit(0x25, 9) && picture.is_lit(0x26, 9));
    assert_eq!((detail(&oled, "Page"), detail(&oled, "Column")), ("1".into(), "39".into()));
}

#[test]
fn ssd1306_display_modes_change_the_whole_glass() {
    let mut oled = Oled::new(OledConfig { tint: OledTint::YellowBlue, ..OledConfig::ssd1306(64) });
    i2c(&mut oled, 0x3C, &[&[0x00], &OLED_INIT[..]].concat());
    i2c(&mut oled, 0x3C, &[0x40, 0x01]);
    let command = |oled: &mut Oled, bytes: &[u8]| {
        spi(oled, false, bytes);
        Picture::of(oled)
    };
    let picture = command(&mut oled, &[]);
    assert_eq!(picture.at(0, 0), [255, 220, 50]);
    let picture = command(&mut oled, &[0xA7]);
    assert!(!picture.is_lit(0, 0));
    assert_eq!((picture.at(1, 15), picture.at(1, 16)), ([255, 220, 50], [70, 150, 255]));
    assert!(oled.summary().is_inverted);
    assert!(command(&mut oled, &[0xA6, 0xA5]).is_lit(100, 50));
    let dimmed = command(&mut oled, &[0xA4, 0x81, 0x00]).at(0, 0);
    assert!(dimmed[0] < 100 && dimmed[0] > 60);
    // The start line moves row 1 to the top.
    assert!(command(&mut oled, &[0x41]).is_lit(0, 63));
    // Remapping turns the scan at once, but only the columns written from then on.
    assert!(command(&mut oled, &[0x40, 0xC0, 0xA0]).is_lit(0, 63));
    spi(&mut oled, true, &[0x01]);
    assert!(Picture::of(&oled).is_lit(126, 63));
    assert!(!command(&mut oled, &[0xAE]).is_lit(0, 63));
    // A reset turns the glass off and keeps the memory.
    oled.feed_packet(DisplayBusPacket::ResetPulse);
    assert!(!oled.summary().is_on);
    assert!(command(&mut oled, &[0xAF]).is_lit(0, 63));
    oled.reset();
    assert!(!command(&mut oled, &[0xAF]).is_lit(0, 63));
}

#[test]
fn a_32_row_glass_is_upright() {
    let mut oled = Oled::new(OledConfig::ssd1306(32));
    spi(&mut oled, false, &[0xA8, 31, 0xA1, 0xC8, 0x20, 0x00, 0xAF]);
    spi(&mut oled, true, &[0x01, 0x80]);
    let picture = Picture::of(&oled);
    assert_eq!(oled.dimensions(), (128, 32));
    assert!(picture.is_lit(0, 0) && picture.is_lit(1, 7) && !picture.is_lit(0, 1));
}

#[test]
fn sh1106_skips_its_two_hidden_columns() {
    // An "L" five columns wide on page 3 from pixel 4, as drivers write it: two columns further on.
    let glyph = [0x7F, 0x40, 0x40, 0x40, 0x40];
    let setup = [0xA1, 0xC8, 0xAD, 0x8B, 0xAF, 0xB3, 0x06, 0x10];
    let mut over_i2c = Oled::new(OledConfig::sh1106());
    let mut over_spi = over_i2c.clone();
    i2c(&mut over_i2c, 0x3C, &[&[0x00], &setup[..]].concat());
    i2c(&mut over_i2c, 0x3C, &[&[0x40], &glyph[..]].concat());
    spi(&mut over_spi, false, &setup);
    spi(&mut over_spi, true, &glyph);
    for display in [&over_i2c, &over_spi] {
        let picture = Picture::of(display);
        for y in 0..64 {
            for x in 0..128 {
                let is_ink = x == 4 && (24..31).contains(&y) || (4..9).contains(&x) && y == 30;
                assert_eq!(picture.is_lit(x, y), is_ink, "{x} {y}");
            }
        }
        assert_eq!((display.name(), display.summary().cursor, display.summary().ignored), ("SH1106", Some((9, 24)), 0));
    }
    // It has page mode only, and stops at its last column.
    spi(&mut over_spi, false, &[0x21, 0x0F, 0x18]);
    assert_eq!(over_spi.summary().ignored, 1);
    spi(&mut over_spi, true, &[0; 20]);
    assert_eq!(detail(&over_spi, "Column"), "131");
    let mut full = Oled::new(OledConfig { start: StartState::Initialised, ..OledConfig::sh1106_132() });
    spi(&mut full, true, &[0x01]);
    assert_eq!(full.dimensions(), (132, 64));
    assert!(Picture::of(&full).is_lit(0, 0));
}

const RED: [u8; 2] = [0xF8, 0x00];
const GREEN: [u8; 2] = [0x07, 0xE0];

fn tft_window(tft: &mut TftDisplay, x: (u16, u16), y: (u16, u16)) {
    for (command, (start, end)) in [(0x2A, x), (0x2B, y)] {
        spi(tft, false, &[command]);
        spi(tft, true, &[start.to_be_bytes(), end.to_be_bytes()].concat());
    }
    spi(tft, false, &[0x2C]);
}
fn tft_init(tft: &mut TftDisplay, madctl: u8) {
    spi(tft, false, &[0x01, 0x11, 0x3A]);
    spi(tft, true, &[0x55]);
    spi(tft, false, &[0x36]);
    spi(tft, true, &[madctl]);
}

#[test]
fn st7789_fills_a_window() {
    let mut tft = TftDisplay::new(TftConfig::st7789());
    tft_init(&mut tft, 0);
    spi(&mut tft, false, &[0x21]);
    tft_window(&mut tft, (10, 19), (30, 34));
    spi(&mut tft, false, &[0x29]);
    tft.clear_dirty();
    spi(&mut tft, false, &[0x2C]);
    // The pixels may be cut anywhere.
    for part in RED.repeat(50).chunks(7) { spi(&mut tft, true, part) }
    assert_eq!(tft.dirty_rect(), Some(DisplayRect::new(10, 30, 10, 5)));
    let picture = Picture::of(&tft);
    for (x, y, color) in [(10, 30, [255, 0, 0]), (19, 34, [255, 0, 0]), (9, 30, [0; 3]), (20, 34, [0; 3]), (10, 35, [0; 3])] {
        assert_eq!(picture.at(x, y), color, "{x} {y}");
    }
    let summary = tft.summary();
    assert_eq!((summary.controller, summary.is_on, summary.is_inverted), ("ST7789", true, true));
    assert_eq!((summary.window, summary.cursor), (Some(DisplayRect::new(10, 30, 10, 5)), Some((10, 30))));
    // Without inversion this glass shows the complement.
    spi(&mut tft, false, &[0x20]);
    assert_eq!(Picture::of(&tft).at(10, 30), [0, 255, 255]);
    spi(&mut tft, false, &[0x21, 0x28]);
    assert!(!Picture::of(&tft).is_lit(10, 30));
    // A continued write goes on where the last one stopped.
    spi(&mut tft, false, &[0x29, 0x2C]);
    spi(&mut tft, true, &GREEN);
    spi(&mut tft, false, &[0x3C]);
    spi(&mut tft, true, &GREEN);
    let picture = Picture::of(&tft);
    assert_eq!([10, 11, 12].map(|x| picture.at(x, 30)), [[0, 255, 0], [0, 255, 0], [255, 0, 0]]);
}

#[test]
fn ili9341_turns_with_its_rotation_bits() {
    // Per rotation, the memory place (as the bare glass shows it) of the host's pixel (5, 2).
    for (madctl, size, place) in [
        (0x00, (240, 320), (5, 2)),
        (0x60, (320, 240), (237, 5)),
        (0xC0, (240, 320), (234, 317)),
        (0xA0, (320, 240), (2, 314)),
    ] {
        for view in [TftView::Upright, TftView::Glass] {
            let mut tft = TftDisplay::new(TftConfig { view, ..TftConfig::ili9341() });
            tft_init(&mut tft, madctl | 0x08);
            spi(&mut tft, false, &[0x29]);
            tft_window(&mut tft, (5, 6), (2, 2));
            tft.clear_dirty();
            spi(&mut tft, true, &RED);
            let (dimensions, (x, y)) = if view == TftView::Upright { (size, (5, 2)) } else { ((240, 320), place) };
            assert_eq!(tft.dimensions(), dimensions);
            assert_eq!(Picture::of(&tft).at(x, y), [255, 0, 0], "{madctl:02x} {view:?}");
            assert_eq!(tft.dirty_rect(), Some(DisplayRect::new(x as u32, y as u32, 1, 1)));
            if view == TftView::Upright {
                assert_eq!((tft.summary().cursor, tft.summary().window), (Some((6, 2)), Some(DisplayRect::new(5, 2, 2, 1))));
            }
        }
    }
    // This glass has blue where the RGB order puts red.
    let mut tft = TftDisplay::new(TftConfig::ili9341());
    tft_init(&mut tft, 0);
    spi(&mut tft, false, &[0x29, 0x2C]);
    spi(&mut tft, true, &RED);
    assert_eq!(Picture::of(&tft).at(0, 0), [0, 0, 255]);
}

#[test]
fn tft_pixel_formats_and_glass_offsets() {
    let mut tft = TftDisplay::new(TftConfig { start: StartState::Initialised, ..TftConfig::st7735() });
    assert_eq!((tft.name(), tft.dimensions()), ("ST7735", (128, 160)));
    let mut write = |format: u8, bytes: &[u8]| {
        spi(&mut tft, false, &[0x3A]);
        spi(&mut tft, true, &[format]);
        // The glass begins at column 2, row 1.
        tft_window(&mut tft, (2, 129), (1, 160));
        spi(&mut tft, true, bytes);
        let picture = Picture::of(&tft);
        [picture.at(0, 0), picture.at(1, 0)]
    };
    assert_eq!(write(0x05, &[0x84, 0x10, 0xFF, 0xFF]), [[132, 130, 132], [255; 3]]);
    assert_eq!(write(0x06, &[0xFC, 0x80, 0x00, 0x04, 0x08, 0xFC]), [[255, 130, 0], [4, 8, 255]]);
    assert_eq!(write(0x03, &[0xF8, 0x01, 0x2F]), [[255, 136, 0], [17, 34, 255]]);
    // The memory beside the glass is not shown.
    let mut narrow = TftDisplay::new(TftConfig { start: StartState::Initialised, ..TftConfig::st7789_135x240() });
    tft_window(&mut narrow, (0, 239), (0, 319));
    narrow.clear_dirty();
    spi(&mut narrow, true, &RED);
    assert_eq!((narrow.dirty_rect(), narrow.summary().cursor), (None, None));
    assert_eq!(narrow.summary().window, Some(DisplayRect::new(0, 0, 135, 240)));
    tft_window(&mut narrow, (52, 60), (40, 40));
    spi(&mut narrow, true, &RED);
    assert_eq!(Picture::of(&narrow).at(0, 0), [255, 0, 0]);
}

/// Bytes as a PCF8574 driver sends them: each half with enable up, then down, the light on.
fn expander(rs: u8, bytes: &[u8]) -> Vec<u8> {
    bytes.iter().flat_map(|b| [b & 0xF0, b << 4]).flat_map(|half| [half | 0x0C | rs, half | 0x08 | rs]).collect()
}

/// Whether the dot at `across`, `down` of a character is lit on a green glass.
fn lcd_dot(picture: &Picture, column: usize, row: usize, across: usize, down: usize) -> bool {
    picture.at(8 + column * 24 + across * 4 + 1, 8 + row * 36 + down * 4 + 1)[0] < 60
}
fn lcd_rows(picture: &Picture, column: usize, row: usize) -> [u8; 8] {
    std::array::from_fn(|down| (0..5).fold(0, |bits, across| bits << 1 | lcd_dot(picture, column, row, across, down) as u8))
}

#[test]
fn hd44780_behind_an_expander_shows_text_and_custom_characters() {
    let mut lcd = Hd44780::new(LcdConfig::lcd_16x2());
    // From power-up in 8-bit mode: three single strobes of 3, one of 2, then whole bytes.
    for half in [0x30, 0x30, 0x30, 0x20] { i2c(&mut lcd, 0x27, &[half | 0x0C, half | 0x08]) }
    i2c(&mut lcd, 0x27, &expander(0, &[0x28, 0x0C, 0x06, 0x01]));
    let heart = [0x00, 0x0A, 0x1F, 0x1F, 0x0E, 0x04, 0x00, 0x11];
    i2c(&mut lcd, 0x27, &expander(0, &[0x48]));
    i2c(&mut lcd, 0x27, &expander(1, &heart));
    i2c(&mut lcd, 0x27, &expander(0, &[0x80]));
    // One transaction per strobe, as many drivers do.
    for byte in expander(1, b"MAKEPAD DSO ") { i2c(&mut lcd, 0x27, &[byte]) }
    i2c(&mut lcd, 0x27, &expander(1, &[1]));
    i2c(&mut lcd, 0x27, &expander(0, &[0xC3]));
    i2c(&mut lcd, 0x27, &expander(1, b"25\xDFC ~"));
    assert_eq!(lcd.text_lines(), ["MAKEPAD DSO ◆   ", "   25°C →       "]);
    let picture = Picture::of(&lcd);
    assert_eq!(lcd_rows(&picture, 12, 0), heart);
    assert_eq!(lcd_rows(&picture, 1, 0), [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11, 0]);
    assert_eq!(lcd_rows(&picture, 0, 1), [0; 8]);
    // Dots: dark on, light off, on the glass.
    assert_eq!((picture.at(8, 8), picture.at(12, 8), picture.at(0, 0)), ([24, 40, 12], [140, 178, 38], [150, 190, 40]));
    let summary = lcd.summary();
    assert_eq!((summary.controller, summary.is_on, summary.brightness), ("HD44780", true, 255));
    assert_eq!(summary.cursor, Some((8 + 9 * 24, 8 + 36)));
    // The light goes with its bit; other addresses do nothing.
    i2c(&mut lcd, 0x3F, &expander(0, &[0x01]));
    i2c(&mut lcd, 0x27, &[0x00]);
    assert_eq!((lcd.summary().brightness, lcd.text_lines()[0].starts_with("MAKEPAD")), (0, true));
}

#[test]
fn hd44780_on_its_own_bus_shifts_and_moves_its_cursor() {
    let mut lcd = Hd44780::new(LcdConfig::lcd_20x4());
    let send = |lcd: &mut Hd44780, rs: bool, bytes: &[u8]| {
        for &data in bytes { lcd.feed_packet(DisplayBusPacket::ParallelWrite { rs, data, four_bit: false }) }
    };
    send(&mut lcd, false, &[0x38, 0x0E, 0x06, 0x01]);
    for (address, text) in [(0x00, "one"), (0x40, "two"), (0x14, "three"), (0x54, "four")] {
        send(&mut lcd, false, &[0x80 | address]);
        send(&mut lcd, true, text.as_bytes());
    }
    assert_eq!(lcd.text_lines().iter().map(|line| line.trim_end()).collect::<Vec<_>>(), ["one", "two", "three", "four"]);
    // The cursor is the line under the next character.
    assert_eq!(lcd_rows(&Picture::of(&lcd), 4, 3), [0, 0, 0, 0, 0, 0, 0, 0x1F]);
    send(&mut lcd, false, &[0x0D]);
    assert_eq!(lcd_rows(&Picture::of(&lcd), 4, 3), [0; 8]);
    lcd.set_blink_shown(true);
    assert_eq!(lcd_rows(&Picture::of(&lcd), 4, 3), [0x1F; 8]);
    // The picture moves left; rows one and three are one line of memory.
    send(&mut lcd, false, &[0x18]);
    assert!(lcd.text_lines()[0].starts_with("ne ") && lcd.text_lines()[0].ends_with('t'));
    // Home undoes the shift and keeps the text; entry mode can go backwards.
    send(&mut lcd, false, &[0x02, 0x82, 0x04]);
    send(&mut lcd, true, b"321");
    assert_eq!(lcd.text_lines()[0].trim_end(), "123");
    // Backwards from the start of line one is the end of line two.
    assert_eq!(detail(&lcd, "Text address"), "0x67");
    // Two strobes to a byte from here on.
    send(&mut lcd, false, &[0x20]);
    for data in [2, 8, 0, 1] { lcd.feed_packet(DisplayBusPacket::ParallelWrite { rs: false, data, four_bit: true }) }
    lcd.feed_packet(DisplayBusPacket::ParallelWrite { rs: true, data: 4, four_bit: true });
    lcd.clear_dirty();
    lcd.feed_packet(DisplayBusPacket::ParallelWrite { rs: true, data: 1, four_bit: true });
    assert_eq!(lcd.text_lines()[0].trim_end(), "A");
    assert!(lcd.dirty_rect().is_some_and(|rect| rect.x == 8 && rect.height == 32));
}

fn max7219_words(chain: &mut LedDriverChain, words: &[(u8, u8)]) {
    let bytes: Vec<u8> = words.iter().flat_map(|&(register, value)| [register, value]).collect();
    chain.feed_packet(DisplayBusPacket::SpiTransfer { dc: None, bytes: &bytes, cs_deasserted: true });
}

#[test]
fn max7219_chain_shows_a_smiley_on_the_far_chip() {
    let smiley = [0x3C, 0x42, 0xA5, 0x81, 0xA5, 0x99, 0x42, 0x3C];
    let mut chain = LedDriverChain::new(LedDriverConfig { chips: 2, ..Default::default() });
    for (register, value) in [(0xF, 0), (0xC, 1), (0xB, 7), (0x9, 0), (0xA, 15)] { max7219_words(&mut chain, &[(register, value); 2]) }
    chain.clear_dirty();
    // The first word travels on to chip 1; chip 0 gets the no-operation word.
    for (row, &bits) in smiley.iter().enumerate() { max7219_words(&mut chain, &[(row as u8 + 1, bits), (0, 0xFF)]) }
    assert_eq!(chain.dirty_rect(), Some(DisplayRect::new(80, 0, 80, 80)));
    assert_eq!(chain.dimensions(), (160, 80));
    let picture = Picture::of(&chain);
    for (row, bits) in smiley.iter().enumerate() {
        for column in 0..8 {
            assert!(!picture.is_lit(column * 10 + 5, row * 10 + 5));
            let is_lit = bits >> (7 - column) & 1 != 0;
            assert_eq!(picture.at(80 + column * 10 + 5, row * 10 + 5), if is_lit { [255, 48, 32] } else { [44, 16, 16] });
        }
    }
    let summary = chain.summary();
    assert_eq!((summary.controller, summary.is_on, summary.brightness, summary.ignored), ("MAX7219", true, 255, 0));
    // Shutdown on chip 1 only; the test mode lights chip 0 whole.
    max7219_words(&mut chain, &[(0xC, 0), (0xF, 1)]);
    let picture = Picture::of(&chain);
    assert!(picture.is_lit(5, 5) && !picture.is_lit(80 + 25, 5));
    assert_eq!((detail(&chain, "Shutdown"), detail(&chain, "Display test")), ("no, yes".into(), "on, off".into()));
}

#[test]
fn max7219_latches_only_when_chip_select_ends() {
    let mut chain = LedDriverChain::new(LedDriverConfig { start: StartState::Initialised, first_chip_on_right: true, chips: 2, ..Default::default() });
    for (byte, cs_deasserted) in [(0x00, false), (0x00, false), (0x01, false), (0x80, true)] {
        assert!(!Picture::of(&chain).is_lit(80 + 5, 5));
        chain.feed_packet(DisplayBusPacket::SpiTransfer { dc: None, bytes: &[byte], cs_deasserted });
    }
    assert!(Picture::of(&chain).is_lit(80 + 5, 5));
}

#[test]
fn max7219_drives_seven_segments() {
    let config = LedDriverConfig { view: LedDriverView::SevenSegment, ..Default::default() };
    let mut chain = LedDriverChain::new(config);
    // Code B on digits 0 and 1; digit 2 raw; digit 3 past the scan limit.
    for word in [(0xC, 1), (0xB, 2), (0x9, 0x03), (0x1, 0x87), (0x2, 0x0A), (0x3, 0x08), (0x4, 0xFF)] { max7219_words(&mut chain, &[word]) }
    let picture = Picture::of(&chain);
    // The middle of segments A to G and the point.
    let lit = |digit: usize| {
        let left = (7 - digit) * 24;
        [(10, 4), (17, 10), (17, 25), (10, 32), (4, 25), (4, 10), (10, 18), (21, 32)].map(|(x, y)| picture.is_lit(left + x, y))
    };
    let on = |names: &str| std::array::from_fn(|i| names.contains(b"ABCDEFG."[i] as char));
    assert_eq!([lit(0), lit(1), lit(2), lit(3)], [on("ABC."), on("G"), on("D"), on("")]);
}

#[test]
fn ws2812_serpentine_matrix_places_its_leds() {
    let mut matrix = LedMatrix::new(LedMatrixConfig { order: LedOrder::Grb, ..LedMatrixConfig::matrix(8, 8, LedLayout::Serpentine) });
    // Green first on the wire: LED n is red n * 3 and blue 255 - n; the white slot is not wired.
    let frame: Vec<_> = (0..64).map(|n| (7, n * 3, 255 - n, 99)).collect();
    matrix.feed_packet(DisplayBusPacket::LedPixels { colors_rgbw: &frame });
    let picture = Picture::of(&matrix);
    assert_eq!(matrix.dimensions(), (96, 96));
    for led in 0..64usize {
        let (row, along) = (led / 8, led % 8);
        let column = if row % 2 == 0 { along } else { 7 - along };
        let color = [led as u8 * 3, 7, 255 - led as u8];
        assert_eq!(picture.at(column * 12 + 6, row * 12 + 6), color, "{led}");
        // The board shows between the LEDs.
        assert_eq!(picture.at(column * 12, row * 12), [16, 16, 18]);
    }
    // One changed LED, the first of the second row, is at its right end.
    matrix.clear_dirty();
    let mut next = frame.clone();
    next[8] = (0, 0, 0, 0);
    matrix.feed_packet(DisplayBusPacket::LedPixels { colors_rgbw: &next });
    assert_eq!(matrix.dirty_rect(), Some(DisplayRect::new(84, 12, 12, 12)));
    let summary = matrix.summary();
    assert_eq!((summary.controller, summary.packets, detail(&matrix, "LEDs lit")), ("LED matrix", 2, "63".into()));
}

#[test]
fn led_strips_take_white_and_apa102() {
    let mut strip = LedMatrix::new(LedMatrixConfig { order: LedOrder::Rgbw, ..LedMatrixConfig::strip(3) });
    strip.feed_packet(DisplayBusPacket::LedPixels { colors_rgbw: &[(10, 20, 250, 30); 5] });
    assert_eq!((strip.name(), Picture::of(&strip).at(6, 6)), ("LED strip", [40, 50, 255]));
    assert_eq!(detail(&strip, "LEDs in last frame"), "5");

    let mut strip = LedMatrix::new(LedMatrixConfig::strip(3));
    let frame = [0, 0, 0, 0, 0xFF, 1, 2, 3, 0xE0, 9, 9, 9, 0xFF, 255, 255, 255, 0xFF, 0xFF, 0xFF, 0xFF];
    for _ in 0..2 {
        for part in frame.chunks(3) { spi(&mut strip, true, part) }
        let picture = Picture::of(&strip);
        assert_eq!([6, 18, 30].map(|x| picture.at(x, 6)), [[3, 2, 1], [0; 3], [255; 3]]);
    }
    // A short frame starts again at the first LED.
    spi(&mut strip, true, &[0, 0, 0, 0, 0xFF, 5, 5, 5, 0, 0, 0, 0, 0xFF, 6, 6, 6]);
    assert_eq!(Picture::of(&strip).at(6, 6), [6; 3]);
}

#[test]
fn a_timeline_shows_the_screen_at_any_time() {
    let mut oled = Oled::new(OledConfig::ssd1306(64));
    let mut timeline = DisplayTimeline::new(Box::new(oled.clone()));
    assert!(timeline.is_empty() && !timeline.seek(5.0).summary().is_on);
    let mut expected = Vec::new();
    // A full screen every 10 ms, enough of them for several snapshots.
    for frame in 0..400u32 {
        let time_s = frame as f64 * 0.01;
        let bytes = match frame {
            0 => [&[0x00], &OLED_INIT[..]].concat(),
            _ => [&[0x40], &vec![frame as u8; 1024][..]].concat(),
        };
        timeline.push(time_s, DisplayBusPacket::I2cWrite { addr: 0x3C, bytes: &bytes });
        i2c(&mut oled, 0x3C, &bytes);
        expected.push(Picture::of(&oled).pixels);
    }
    assert!(timeline.snapshots.len() > 2 && timeline.snapshots.len() < 10);
    assert_eq!((timeline.len(), timeline.time_range()), (400, Some((0.0, 399.0 * 0.01))));
    // On, back, a step on, both ends, and between two packets.
    for frame in [200usize, 20, 21, 399, 0, 350, 349] {
        let shown = timeline.seek(frame as f64 * 0.01 + 0.004);
        assert_eq!(shown.summary().packets, frame as u64 + 1);
        assert!(Picture::of(shown).pixels == expected[frame], "{frame}");
    }
    assert!(!timeline.seek(-1.0).summary().is_on);
    assert!(Picture::of(timeline.live()).pixels == expected[399]);
}

#[test]
fn any_bytes_on_any_display_are_safe() {
    let displays: Vec<Box<dyn DisplayEmulator>> = vec![
        Box::new(Oled::new(OledConfig::ssd1306(64))),
        Box::new(Oled::new(OledConfig { width: 0, height: 255, column_offset: 200, ..OledConfig::sh1106() })),
        Box::new(TftDisplay::new(TftConfig::st7789_135x240())),
        Box::new(TftDisplay::new(TftConfig { width: 0, height: 9999, row_offset: 9999, ..TftConfig::st7735() })),
        Box::new(Hd44780::new(LcdConfig::lcd_20x4())),
        Box::new(Hd44780::new(LcdConfig { columns: 255, rows: 0, ..LcdConfig::lcd_16x2() })),
        Box::new(LedDriverChain::new(LedDriverConfig { chips: 255, ..Default::default() })),
        Box::new(LedMatrix::new(LedMatrixConfig { cell: 0, ..LedMatrixConfig::matrix(0, 7, LedLayout::Serpentine) })),
    ];
    let mut seed = 0x2545_F491u32;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 11) as u8
    };
    let mut pixels = Vec::new();
    for mut display in displays {
        for round in 0..1500 {
            let bytes: [u8; 9] = std::array::from_fn(|_| random());
            let bytes = &bytes[..1 + random() as usize % 9];
            let colors = [(bytes[0], 2, 3, 4); 9];
            let addr = if matches!(display.name(), "HD44780") { 0x27 } else { 0x3C };
            display.feed_packet(match random() % 32 {
                0 => DisplayBusPacket::ResetPulse,
                1..=9 => DisplayBusPacket::I2cWrite { addr, bytes },
                10..=15 => DisplayBusPacket::ParallelWrite { rs: bytes[0] & 1 != 0, data: random(), four_bit: bytes[0] & 2 != 0 },
                16..=19 => DisplayBusPacket::LedPixels { colors_rgbw: &colors },
                kind => DisplayBusPacket::SpiTransfer { dc: Some(kind % 2 == 0), bytes, cs_deasserted: kind % 3 == 0 },
            });
            let (width, height) = display.dimensions();
            if let Some(dirty) = display.dirty_rect() {
                assert!(dirty.x + dirty.width <= width && dirty.y + dirty.height <= height, "{}: {dirty:?}", display.name());
            }
            if round % 100 == 0 {
                display.render_rgba(&mut pixels);
                let summary = display.summary();
                assert_eq!((summary.width, summary.height), (width, height));
                display.clear_dirty();
            }
        }
    }
}
