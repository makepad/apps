//! A video node's picture as its four dominant colours, for the effect
//! palettes' TEXTURE source (`effects::palette::dominant4`): an effect that
//! takes its colours from the picture it plays over or beside.
//!
//! Every eighth frame a video node shows is point-sampled into a small copy
//! (the decoded BGRA of a file, or the NV12 a reader hands over), so a want
//! that begins while the picture stands still (a paused clip presents no
//! frames) still has a frame to read. The copy is read only while a palette
//! wants it, at most every eighth frame: a picture's colours do not move
//! faster than that can follow.

use makepad_stage_vj_fx::effects::palette::{dominant4, FxPalette};

/// The copy's size: enough to find a picture's main colours.
pub const COPY_WIDTH: usize = 160;
pub const COPY_HEIGHT: usize = 90;
/// Frames between two copies (and two readings).
const EVERY: u8 = 8;

#[derive(Default)]
pub(crate) struct PictureColors {
    /// A palette reads this picture now.
    pub wanted: bool,
    countdown: u8,
    /// The last copy, `COPY_WIDTH` x `COPY_HEIGHT`, empty with none.
    last: Vec<u32>,
    /// The colours read last. A black frame keeps the last good ones.
    palette: Option<FxPalette>,
    /// A want began: the next frame (or the copy) is read at once.
    stale: bool,
}

impl PictureColors {
    pub fn want(&mut self, wanted: bool) {
        if wanted && !self.wanted {
            self.stale = true;
            self.read();
        }
        self.wanted = wanted;
    }

    /// The colours read last: what a TEXTURE channel draws with.
    pub fn palette(&self) -> Option<FxPalette> {
        self.palette
    }

    /// The node's picture went (an eject, a close).
    pub fn clear(&mut self) {
        self.last.clear();
        self.palette = None;
        self.countdown = 0;
    }

    fn due(&mut self) -> bool {
        if self.stale || self.countdown == 0 {
            self.countdown = EVERY - 1;
            return true;
        }
        self.countdown -= 1;
        false
    }

    fn read(&mut self) {
        if self.last.is_empty() {
            return;
        }
        if let Some(palette) = dominant4(&self.last, COPY_WIDTH, COPY_HEIGHT) {
            self.palette = Some(palette);
            self.stale = false;
        }
    }

    /// A decoded BGRA frame the node shows.
    pub fn offer_bgra(&mut self, bgra: &[u32], width: usize, height: usize) {
        if !self.due() || width == 0 || height == 0 || bgra.len() < width * height {
            return;
        }
        self.last.clear();
        for y in 0..COPY_HEIGHT {
            let row = &bgra[(y * height / COPY_HEIGHT) * width..][..width];
            self.last.extend((0..COPY_WIDTH).map(|x| row[x * width / COPY_WIDTH]));
        }
        if self.wanted {
            self.read();
        }
    }

    /// An NV12 frame (`width * height` luma, then interleaved chroma at
    /// half size) the node shows.
    pub fn offer_nv12(&mut self, nv12: &[u8], width: usize, height: usize) {
        if !self.due() || width < 2 || height < 2 || nv12.len() < width * height + (width / 2) * (height / 2) * 2 {
            return;
        }
        self.last.clear();
        let chroma = &nv12[width * height..];
        for y in 0..COPY_HEIGHT {
            let sy = y * height / COPY_HEIGHT;
            for x in 0..COPY_WIDTH {
                let sx = x * width / COPY_WIDTH;
                let luma = nv12[sy * width + sx] as f32;
                let at = (sy / 2) * (width / 2) * 2 + (sx / 2) * 2;
                let (u, v) = (chroma[at] as f32 - 128.0, chroma[at + 1] as f32 - 128.0);
                // BT.709, video range.
                let l = (luma - 16.0) * 1.164;
                let channel = |value: f32| value.round().clamp(0.0, 255.0) as u32;
                let (r, g, b) = (channel(l + 1.793 * v), channel(l - 0.213 * u - 0.533 * v), channel(l + 2.112 * u));
                self.last.push(0xff00_0000 | r << 16 | g << 8 | b);
            }
        }
        if self.wanted {
            self.read();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_want_reads_the_last_copy_at_once_and_frames_every_eighth() {
        let mut picture = PictureColors::default();
        let red = vec![0xffe0_3020u32; 320 * 180];
        picture.offer_bgra(&red, 320, 180);
        assert_eq!(picture.palette(), None, "nobody reads it yet");
        picture.want(true);
        let first = picture.palette().expect("the copy is read as the want begins");
        assert!(first.0[1].x > first.0[1].z);
        // Seven frames later nothing is copied; the eighth is.
        let blue = vec![0xff20_20e0u32; 320 * 180];
        for _ in 0..7 {
            picture.offer_bgra(&blue, 320, 180);
            assert_eq!(picture.palette(), Some(first));
        }
        picture.offer_bgra(&blue, 320, 180);
        let now = picture.palette().unwrap();
        assert!(now.0[1].z > now.0[1].x, "the blue frame is read");
        picture.clear();
        assert_eq!(picture.palette(), None);
    }

    #[test]
    fn an_nv12_frame_reads_as_its_colour() {
        // A flat saturated red in video range: Y 81, U 90, V 240.
        let (w, h) = (64usize, 36usize);
        let mut nv12 = vec![81u8; w * h];
        for _ in 0..(w / 2) * (h / 2) {
            nv12.extend([90u8, 240u8]);
        }
        let mut picture = PictureColors::default();
        picture.want(true);
        picture.offer_nv12(&nv12, w, h);
        let palette = picture.palette().expect("a lit picture");
        let a = palette.0[1];
        assert!(a.x > 0.8 && a.y < 0.2 && a.z < 0.2, "{a:?}");
    }
}
