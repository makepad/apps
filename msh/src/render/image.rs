//! `img`: pictures decoded on one bounded worker, textures that live only
//! while their band is on screen, zoom and pan, and a pixel loupe.

use super::{Act, Face, MshBand, Target};
use crate::scrollback::{Entry, Shared};
use makepad_msh_core::ArtifactDesc;
use makepad_widgets::{
    *,
    makepad_platform::thread::{SignalToUI, ThreadOptions},
};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::{
        mpsc::{sync_channel, Receiver, SyncSender},
        Arc,
    },
};

pub const IMAGE_HEIGHT: f64 = 360.0;
/// Longest texture edge; larger pictures are sampled down for display.
const MAX_EDGE: usize = 4096;

/// Values that stay only while something on screen keeps touching them.
pub struct Residency<T> {
    slots: HashMap<u64, (T, bool)>,
}

impl<T> Default for Residency<T> {
    fn default() -> Self {
        Self { slots: HashMap::new() }
    }
}

impl<T> Residency<T> {
    pub fn touch(&mut self, key: u64) -> Option<&T> {
        let slot = self.slots.get_mut(&key)?;
        slot.1 = true;
        Some(&slot.0)
    }

    pub fn insert(&mut self, key: u64, value: T) {
        self.slots.insert(key, (value, true));
    }

    /// Drop everything not touched since the previous call.
    pub fn end_frame(&mut self) {
        self.slots.retain(|_, slot| std::mem::replace(&mut slot.1, false));
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn clear(&mut self) {
        self.slots.clear();
    }
}

/// Decoded pixels in the GPU's BGRA words.
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub source: (usize, usize),
    pub pixels: Vec<u32>,
}

pub fn decode(bytes: &[u8]) -> Result<Bitmap, String> {
    let decoded = makepad_image_decode::decode(std::path::Path::new(""), bytes).map_err(|e| e.to_string())?;
    let (w, h) = (decoded.width, decoded.height);
    let rgba = decoded.into_first_frame();
    let long = w.max(h).max(1);
    let fit = |n: usize| if long <= MAX_EDGE { n } else { (n * MAX_EDGE / long).max(1) };
    let (width, height) = (fit(w), fit(h));
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let at = ((y * h / height) * w + x * w / width) * 4;
            let p = rgba.get(at..at + 4).ok_or("short image data")?;
            pixels.push(u32::from_le_bytes([p[2], p[1], p[0], p[3]]));
        }
    }
    Ok(Bitmap { width, height, source: (w, h), pixels })
}

#[derive(Clone)]
pub struct Picture {
    pub texture: Option<Texture>,
    pub size: DVec2,
    pub source: (usize, usize),
    pub pixels: Arc<Vec<u32>>,
    pub error: Option<Arc<str>>,
}

impl Picture {
    /// `[r, g, b, a]` of the source pixel `(x, y)`.
    pub fn rgba(&self, x: usize, y: usize) -> Option<[u8; 4]> {
        let (w, h) = (self.size.x as usize, self.size.y as usize);
        if x >= self.source.0 || y >= self.source.1 {
            return None;
        }
        let at = (y * h / self.source.1) * w + x * w / self.source.0;
        let [b, g, r, a] = self.pixels.get(at)?.to_le_bytes();
        Some([r, g, b, a])
    }
}

type Decoded = (u64, Result<Bitmap, String>);

struct Decoder {
    jobs: SyncSender<(u64, Arc<[u8]>)>,
    done: Receiver<Decoded>,
}

#[derive(Default)]
pub struct Images {
    pub resident: Residency<Picture>,
    pending: HashSet<u64>,
    decoder: Option<Decoder>,
}

impl Images {
    fn decoder(&mut self, cx: &mut Cx) -> Option<&Decoder> {
        if self.decoder.is_none() {
            let (jobs, inbox) = sync_channel::<(u64, Arc<[u8]>)>(2);
            let (outbox, done) = sync_channel(2);
            let options = ThreadOptions { name: Some("msh-images".into()), ..Default::default() };
            match cx.thread_spawner().spawn_worker(options, move || {
                while let Ok((key, bytes)) = inbox.recv() {
                    if outbox.send((key, decode(&bytes))).is_err() {
                        break;
                    }
                    SignalToUI::set_ui_signal();
                }
            }) {
                Ok(worker) => worker.detach(),
                Err(error) => {
                    log!("msh: image worker unavailable: {error:?}");
                    return None;
                }
            }
            self.decoder = Some(Decoder { jobs, done });
        }
        self.decoder.as_ref()
    }

    /// The resident picture for `key`, asking the worker for it when absent.
    /// A full queue is retried by the redraw that follows the next result.
    pub fn request(&mut self, cx: &mut Cx, key: u64, bytes: &Arc<[u8]>) -> Option<Picture> {
        if let Some(picture) = self.resident.touch(key) {
            return Some(picture.clone());
        }
        if !self.pending.contains(&key) {
            let decoder = self.decoder(cx)?;
            if decoder.jobs.try_send((key, bytes.clone())).is_ok() {
                self.pending.insert(key);
            }
        }
        None
    }

    pub fn drain(&mut self, cx: &mut Cx) -> bool {
        let mut changed = false;
        while let Some((key, result)) = self.decoder.as_ref().and_then(|d| d.done.try_recv().ok()) {
            self.pending.remove(&key);
            let picture = match result {
                Ok(bitmap) => {
                    let pixels = Arc::new(bitmap.pixels);
                    let texture = Texture::new_with_format(cx, TextureFormat::VecBGRAu8_32 {
                        width: bitmap.width,
                        height: bitmap.height,
                        data: Some(pixels.to_vec()),
                        updated: TextureUpdated::Full,
                    });
                    Picture {
                        texture: Some(texture),
                        size: dvec2(bitmap.width as f64, bitmap.height as f64),
                        source: bitmap.source,
                        pixels,
                        error: None,
                    }
                }
                Err(error) => Picture {
                    texture: None,
                    size: DVec2::default(),
                    source: (0, 0),
                    pixels: Arc::default(),
                    error: Some(error.into()),
                },
            };
            self.resident.insert(key, picture);
            changed = true;
        }
        changed
    }
}

/// Where a picture lands in `pane`: fitted when `zoom` is zero, otherwise
/// `zoom` screen points per source pixel, centred and then panned.
pub fn placement(pane: Rect, source: (usize, usize), zoom: f64, pan: DVec2) -> Rect {
    let size = dvec2(source.0.max(1) as f64, source.1.max(1) as f64);
    let scale = if zoom > 0.0 { zoom } else { (pane.size.x / size.x).min(pane.size.y / size.y).min(1.0) };
    let shown = size * scale;
    Rect { pos: pane.pos + (pane.size - shown) * 0.5 + pan, size: shown }
}

impl MshBand {
    /// Draw the part of the picture inside `pane`, returning the whole
    /// picture's rectangle.
    pub(crate) fn picture_fitted(&mut self, cx: &mut Cx2d, pane: Rect, picture: &Picture, zoom: f64, pan: DVec2) -> Rect {
        let palette = self.palette();
        let Some(texture) = &picture.texture else {
            let error = picture.error.as_deref().unwrap_or("cannot decode");
            self.text(cx, Face::Ui, pane.pos + dvec2(10.0, 0.0), 24.0, palette.error, error);
            return Rect::default();
        };
        let full = placement(pane, picture.source, zoom, pan);
        let low = dvec2(full.pos.x.max(pane.pos.x), full.pos.y.max(pane.pos.y));
        let end = full.pos + full.size;
        let high = dvec2(end.x.min(pane.pos.x + pane.size.x), end.y.min(pane.pos.y + pane.size.y));
        if high.x <= low.x || high.y <= low.y {
            return full;
        }
        let seen = Rect { pos: low, size: high - low };
        self.draw_image.draw_vars.set_texture(0, texture);
        self.draw_image.image_scale = vec2((seen.size.x / full.size.x) as f32, (seen.size.y / full.size.y) as f32);
        self.draw_image.image_pan = vec2(
            ((seen.pos.x - full.pos.x) / full.size.x) as f32,
            ((seen.pos.y - full.pos.y) / full.size.y) as f32,
        );
        // Whole texels once zoomed far enough to inspect them.
        self.draw_image.sample_mode = if zoom > 4.0 { -1.0 } else { 0.0 };
        self.draw_image.draw_abs(cx, seen);
        self.draw_image.image_scale = vec2(1.0, 1.0);
        self.draw_image.image_pan = vec2(0.0, 0.0);
        self.draw_image.sample_mode = 0.0;
        full
    }

    pub(crate) fn draw_picture(&mut self, cx: &mut Cx2d, rect: Rect, entry: Rc<Entry>, shared: &mut Shared) {
        let Some(ArtifactDesc::Image { width, height, format, bytes, path }) = entry.image() else { return };
        let palette = self.palette();
        let bar = Rect { pos: rect.pos + dvec2(22.0, 2.0), size: dvec2(rect.size.x - 32.0, 26.0) };
        let pane = Rect { pos: rect.pos + dvec2(22.0, 32.0), size: dvec2(rect.size.x - 32.0, rect.size.y - 38.0) };
        let info = format!("{format} · {width} × {height}");
        self.text(cx, Face::Ui, bar.pos + dvec2(4.0, 0.0), bar.size.y, palette.dim, &info);
        let mut right = bar.pos.x + bar.size.x;
        right = self.pill(cx, right, bar, Act::Actual, entry.view.zoom == 1.0);
        right = self.pill(cx, right, bar, Act::Fit, entry.view.zoom == 0.0);
        if path.is_some() {
            let grip = Rect { pos: dvec2(right - 64.0, bar.pos.y + 3.0), size: dvec2(58.0, 20.0) };
            self.fill(cx, grip, palette.hover, 6.0);
            self.text(cx, Face::Ui, grip.pos + dvec2(8.0, 0.0), grip.size.y, palette.text, "⠿ Drag");
            self.hits.push((grip, Target::Export));
        }
        self.fill(cx, pane, palette.panel, 8.0);
        let Some(bytes) = bytes else { return };
        let Some(picture) = shared.images.request(cx.cx, entry.key * 2, bytes) else {
            self.text(cx, Face::Ui, pane.pos + dvec2(10.0, 0.0), 24.0, palette.dim, "decoding…");
            return;
        };
        let full = self.picture_fitted(cx, pane, &picture, entry.view.zoom, entry.view.pan);
        self.hits.push((pane, Target::Image));
        let Some(mouse) = self.hover.filter(|at| pane.contains(*at) && full.contains(*at)) else { return };
        let x = ((mouse.x - full.pos.x) / full.size.x * picture.source.0 as f64) as usize;
        let y = ((mouse.y - full.pos.y) / full.size.y * picture.source.1 as f64) as usize;
        let Some([r, g, b, a]) = picture.rgba(x, y) else { return };
        self.layer(cx);
        let text = format!("{x}, {y}  #{r:02x}{g:02x}{b:02x}{a:02x}");
        let width = text.len() as f64 * self.cell + 36.0;
        let tag = Rect { pos: pane.pos + dvec2(8.0, pane.size.y - 30.0), size: dvec2(width, 22.0) };
        self.fill(cx, tag, palette.bg, 6.0);
        let swatch = vec4(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0);
        self.fill(cx, Rect { pos: tag.pos + dvec2(6.0, 5.0), size: dvec2(12.0, 12.0) }, swatch, 3.0);
        self.text(cx, Face::Mono, tag.pos + dvec2(26.0, 0.0), tag.size.y, palette.strong, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIXEL: &[u8] = b"qoif\0\0\0\x01\0\0\0\x01\x03\0\xfe\xff\0\0\0\0\0\0\0\0\0\x01";

    #[test]
    fn decode_keeps_colours_and_reports_bad_data() {
        let bitmap = decode(PIXEL).unwrap();
        assert_eq!((bitmap.width, bitmap.height, bitmap.source), (1, 1, (1, 1)));
        assert_eq!(bitmap.pixels, [0xffff0000]);
        assert!(decode(b"nothing").is_err());
    }

    #[test]
    fn fit_never_enlarges_and_one_to_one_is_source_sized() {
        let pane = Rect { pos: dvec2(0.0, 0.0), size: dvec2(400.0, 200.0) };
        let fit = placement(pane, (800, 800), 0.0, DVec2::default());
        assert_eq!((fit.size.x, fit.size.y, fit.pos.x), (200.0, 200.0, 100.0));
        assert_eq!(placement(pane, (10, 10), 0.0, DVec2::default()).size, dvec2(10.0, 10.0));
        assert_eq!(placement(pane, (800, 800), 1.0, dvec2(5.0, 0.0)).pos.x, -195.0);
    }
}
