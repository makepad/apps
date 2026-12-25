//! Virtual screens for the display controllers a capture talks to.
//!
//! A bus decoder turns its frames into [`DisplayBusPacket`]s; an emulator keeps the controller's
//! registers and memory from them and draws what its glass shows. [`DisplayTimeline`] keeps the
//! packets, so the screen can be had at any time in the capture.
#![forbid(unsafe_code)]

pub mod detect;
pub mod hd44780;
pub mod led_matrix;
pub mod max7219;
pub mod ssd1306;
pub mod tft_spi;
#[cfg(test)]
mod tests;

/// One bus transaction, or a part of one, as a decoder saw it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DisplayBusPacket<'a> {
    /// The bytes after the address byte; `addr` has seven bits.
    I2cWrite { addr: u8, bytes: &'a [u8] },
    /// `dc` is the data/command line, `None` when it is not captured. `cs_deasserted` is true when
    /// chip select ends after these bytes.
    SpiTransfer { dc: Option<bool>, bytes: &'a [u8], cs_deasserted: bool },
    /// One enable strobe of a write. With `four_bit`, the low four bits of `data` are D7 to D4.
    ParallelWrite { rs: bool, data: u8, four_bit: bool },
    /// One latched chain of LEDs, the first LED first.
    LedPixels { colors_rgbw: &'a [(u8, u8, u8, u8)] },
    /// The controller's reset line.
    ResetPulse,
}

/// What a controller is taken to be doing before its first packet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartState {
    /// Just powered: the screen stays dark until the host sets it up.
    #[default]
    PowerOn,
    /// Set up the way its usual drivers do it, for a capture that begins after that.
    Initialised,
}

/// Pixels from `x`, `y` (the top left corner).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayRect { pub x: u32, pub y: u32, pub width: u32, pub height: u32 }

impl DisplayRect {
    pub fn new(x: u32, y: u32, width: u32, height: u32) -> Self { Self { x, y, width, height } }

    /// The rectangle with these corners, both inside it, in any order.
    fn spanning(a: (u32, u32), b: (u32, u32)) -> Self {
        Self::new(a.0.min(b.0), a.1.min(b.1), a.0.abs_diff(b.0) + 1, a.1.abs_diff(b.1) + 1)
    }

    fn union(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let right = (self.x + self.width).max(other.x + other.width);
        let bottom = (self.y + self.height).max(other.y + other.height);
        Self::new(x, y, right - x, bottom - y)
    }
}

/// A controller's state in short, for a panel beside its screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayStateSummary {
    pub controller: &'static str,
    pub width: u32,
    pub height: u32,
    /// True when the glass shows the controller's memory.
    pub is_on: bool,
    pub is_inverted: bool,
    /// Contrast, backlight or intensity, 0 to 255.
    pub brightness: u8,
    /// Packets that were for this display.
    pub packets: u64,
    /// Commands the emulator does not model, and packets it could not read.
    pub ignored: u64,
    /// The pixel the next write lands on, when it is on the glass.
    pub cursor: Option<(u32, u32)>,
    /// The part of the glass being written.
    pub window: Option<DisplayRect>,
    /// Further registers, by name.
    pub details: Vec<(&'static str, String)>,
}

pub trait DisplayEmulator: Send + Sync {
    fn name(&self) -> &'static str;
    /// Width and height of the rendered picture.
    fn dimensions(&self) -> (u32, u32);
    /// Back to the start state it was made with.
    fn reset(&mut self);
    /// Packets for another address or bus are left alone.
    fn feed_packet(&mut self, packet: DisplayBusPacket);
    /// Draws the screen as rows of red, green, blue and alpha bytes, reusing `out`.
    fn render_rgba(&self, out: &mut Vec<u8>);
    fn summary(&self) -> DisplayStateSummary;
    /// The part of the picture that may have changed since [`Self::clear_dirty`].
    fn dirty_rect(&self) -> Option<DisplayRect>;
    fn clear_dirty(&mut self);
    fn boxed_clone(&self) -> Box<dyn DisplayEmulator>;
}

impl Clone for Box<dyn DisplayEmulator> {
    fn clone(&self) -> Self { self.as_ref().boxed_clone() }
}

fn grow(dirty: &mut Option<DisplayRect>, rect: DisplayRect) {
    *dirty = Some(dirty.map_or(rect, |old| old.union(rect)));
}

type Rgb = [u8; 3];

/// `color` at `level` out of 255.
fn dim([r, g, b]: Rgb, level: u8) -> Rgb {
    [r, g, b].map(|v| ((v as u32 * level as u32 + 127) / 255) as u8)
}

/// Draws into an RGBA buffer, clipped to it.
struct Canvas<'a> { width: usize, height: usize, pixels: &'a mut [u8] }

impl<'a> Canvas<'a> {
    fn new(out: &'a mut Vec<u8>, (width, height): (u32, u32), [r, g, b]: Rgb) -> Self {
        let (width, height) = (width as usize, height as usize);
        out.clear();
        out.resize(width * height * 4, 255);
        for pixel in out.chunks_exact_mut(4) { pixel[..3].copy_from_slice(&[r, g, b]) }
        Self { width, height, pixels: out }
    }

    fn fill(&mut self, x: usize, y: usize, width: usize, height: usize, color: Rgb) {
        let (left, right) = (x.min(self.width), (x + width).min(self.width));
        for y in y..(y + height).min(self.height) {
            let row = &mut self.pixels[(y * self.width + left) * 4..(y * self.width + right) * 4];
            for pixel in row.chunks_exact_mut(4) { pixel[..3].copy_from_slice(&color) }
        }
    }

    /// An LED in a `cell`-sized square, a pixel clear of its neighbours, its corners cut.
    fn led(&mut self, x: usize, y: usize, cell: usize, color: Rgb) {
        if cell < 5 { return self.fill(x, y, cell, cell, color) }
        let cut = cell / 6;
        self.fill(x + 1 + cut, y + 1, cell - 2 - 2 * cut, cell - 2, color);
        self.fill(x + 1, y + 1 + cut, cell - 2, cell - 2 - 2 * cut, color);
    }
}

#[derive(Clone, Copy)]
enum StoredKind {
    I2c { addr: u8 },
    Spi { dc: Option<bool>, cs_deasserted: bool },
    Parallel { rs: bool, data: u8, four_bit: bool },
    Led,
    Reset,
}

/// A packet's payload is `start..end` in the byte store, or in the colour store for LEDs.
#[derive(Clone, Copy)]
struct StoredPacket { time_s: f64, start: usize, end: usize, kind: StoredKind }

/// Packets in time order, their payloads side by side.
#[derive(Default)]
pub struct PacketLog {
    packets: Vec<StoredPacket>,
    bytes: Vec<u8>,
    colors: Vec<(u8, u8, u8, u8)>,
}

impl PacketLog {
    pub fn len(&self) -> usize { self.packets.len() }
    pub fn is_empty(&self) -> bool { self.packets.is_empty() }

    /// Adds the next packet. Packets come in time order; an earlier time counts as the last one.
    pub fn push(&mut self, time_s: f64, packet: DisplayBusPacket) {
        let time_s = time_s.max(self.packets.last().map_or(f64::NEG_INFINITY, |p| p.time_s));
        let mut store = |bytes: &[u8]| {
            let start = self.bytes.len();
            self.bytes.extend_from_slice(bytes);
            (start, self.bytes.len())
        };
        let ((start, end), kind) = match packet {
            DisplayBusPacket::I2cWrite { addr, bytes } => (store(bytes), StoredKind::I2c { addr }),
            DisplayBusPacket::SpiTransfer { dc, bytes, cs_deasserted } => (store(bytes), StoredKind::Spi { dc, cs_deasserted }),
            DisplayBusPacket::ParallelWrite { rs, data, four_bit } => ((0, 0), StoredKind::Parallel { rs, data, four_bit }),
            DisplayBusPacket::LedPixels { colors_rgbw } => {
                let start = self.colors.len();
                self.colors.extend_from_slice(colors_rgbw);
                ((start, self.colors.len()), StoredKind::Led)
            }
            DisplayBusPacket::ResetPulse => ((0, 0), StoredKind::Reset),
        };
        self.packets.push(StoredPacket { time_s, start, end, kind });
    }

    pub fn packets(&self) -> impl Iterator<Item = DisplayBusPacket<'_>> { self.range(0..self.len()) }

    fn range(&self, range: std::ops::Range<usize>) -> impl Iterator<Item = DisplayBusPacket<'_>> {
        self.packets[range].iter().map(|stored| {
            let bytes = || &self.bytes[stored.start..stored.end];
            match stored.kind {
                StoredKind::I2c { addr } => DisplayBusPacket::I2cWrite { addr, bytes: bytes() },
                StoredKind::Spi { dc, cs_deasserted } => DisplayBusPacket::SpiTransfer { dc, bytes: bytes(), cs_deasserted },
                StoredKind::Parallel { rs, data, four_bit } => DisplayBusPacket::ParallelWrite { rs, data, four_bit },
                StoredKind::Led => DisplayBusPacket::LedPixels { colors_rgbw: &self.colors[stored.start..stored.end] },
                StoredKind::Reset => DisplayBusPacket::ResetPulse,
            }
        })
    }
}

/// The packets of a capture, with the screen at any time in it.
///
/// Snapshots of the controller are spaced by the bytes between them, a few screens' worth, so a
/// seek replays little and the snapshots take less memory than the packets.
pub struct DisplayTimeline {
    log: PacketLog,
    /// The controller before packet `.0`; the first is before packet 0.
    snapshots: Vec<(usize, Box<dyn DisplayEmulator>)>,
    since_snapshot: usize,
    /// The controller after every packet.
    live: Box<dyn DisplayEmulator>,
    /// The controller before packet `.0`, where the last seek left it.
    view: (usize, Box<dyn DisplayEmulator>),
}

impl DisplayTimeline {
    pub fn new(display: Box<dyn DisplayEmulator>) -> Self {
        Self {
            log: PacketLog::default(),
            snapshots: vec![(0, display.clone())],
            since_snapshot: 0,
            view: (0, display.clone()),
            live: display,
        }
    }

    pub fn len(&self) -> usize { self.log.len() }
    pub fn is_empty(&self) -> bool { self.log.is_empty() }
    /// The times of the first and last packet.
    pub fn time_range(&self) -> Option<(f64, f64)> { Some((self.log.packets.first()?.time_s, self.log.packets.last()?.time_s)) }
    /// The controller after every packet.
    pub fn live(&self) -> &dyn DisplayEmulator { self.live.as_ref() }

    /// Adds the next packet. Packets come in time order; an earlier time counts as the last one.
    pub fn push(&mut self, time_s: f64, packet: DisplayBusPacket) {
        let (width, height) = self.live.dimensions();
        if self.since_snapshot > (width as usize * height as usize * 16).max(16_384) {
            self.snapshots.push((self.log.len(), self.live.clone()));
            self.since_snapshot = 0;
        }
        self.log.push(time_s, packet);
        self.since_snapshot += self.log.packets.last().map_or(0, |p| p.end - p.start) + std::mem::size_of::<StoredPacket>();
        self.live.feed_packet(packet);
    }

    /// The controller after every packet up to and including `time_s`.
    ///
    /// Its dirty part means nothing after a seek: draw all of it.
    pub fn seek(&mut self, time_s: f64) -> &dyn DisplayEmulator {
        let target = self.log.packets.partition_point(|p| p.time_s <= time_s);
        let nearest = self.snapshots.partition_point(|(at, _)| *at <= target) - 1;
        let (at, snapshot) = &self.snapshots[nearest];
        // Going on from the last seek is best when it lies between the snapshot and the target.
        if self.view.0 < *at || self.view.0 > target { self.view = (*at, snapshot.clone()) }
        let (at, view) = &mut self.view;
        for packet in self.log.range(*at..target) { view.feed_packet(packet) }
        *at = target;
        &**view
    }
}
