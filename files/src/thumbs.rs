//! One shared preview cache for every view. Only the closed demo and native
//! first-frame video decoding need sources outside the picture service.

use makepad_widgets::*;
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle};
use makepad_file_preview::{
    thumbs::{ThumbKey, Thumbnail, Thumbs as Pictures, THUMB_CACHE_CAP, THUMB_PX},
    PreviewCanvasWidgetExt,
};
pub use makepad_file_preview::picture::Pixels as ThumbPixels;
use std::{collections::HashMap, path::Path, sync::Arc};
use crate::model::{FileEntry, FileKind};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.MpfThumbBase = #(MpfThumb::register_widget(vm))
    mod.widgets.MpfThumb = set_type_default() do mod.widgets.MpfThumbBase{
        width: Fit
        height: Fit
        align: Align{x: 0.5 y: 0.5}
        flow: Overlay
        photo := View{
            visible: false
            width: Fill height: Fill
            picture := PreviewThumb{width: Fill height: Fill}
        }
        img := Image{
            width: 72
            height: 56
            fit: ImageFit.Smallest
        }
    }
}

struct Slot {
    image: Option<Thumbnail>,
    tick: u64,
}

#[derive(Default)]
pub struct Thumbs {
    pictures: Option<Pictures>,
    stills: HashMap<ThumbKey, Slot>,
    video: Option<(ThumbKey, TaskHandle<Option<ThumbPixels>>)>,
    retry: NextFrame,
    queue_full: bool,
    tick: u64,
}

impl Thumbs {
    pub fn cancel(&mut self) {
        if let Some(cache) = &mut self.pictures { cache.cancel(); }
    }

    pub fn resident(&self) -> usize {
        self.stills.len() + self.pictures.as_ref().map_or(0, Pictures::resident)
    }

    pub fn drain(&mut self, cx: &mut Cx) -> bool {
        self.pictures.as_mut().is_some_and(|cache| cache.drain(cx))
    }

    pub fn video_ready(&mut self, cx: &mut Cx, event: &Event) -> bool {
        if self.retry.is_event(event).is_none() { return false; }
        let Some((_, job)) = self.video.as_mut() else { return self.queue_full };
        let Some(result) = job.try_take() else {
            self.retry = cx.new_next_frame();
            return false;
        };
        let (key, _) = self.video.take().unwrap();
        self.insert(cx, key, result.unwrap_or_default());
        true
    }

    fn insert(&mut self, cx: &mut Cx, key: ThumbKey, pixels: Option<ThumbPixels>) -> Option<Thumbnail> {
        let image = pixels.map(|p| Thumbnail::Raster {
            size: dvec2(p.width as f64, p.height as f64),
            texture: p.into_texture(cx),
        });
        if self.stills.len() == THUMB_CACHE_CAP {
            if let Some((oldest, _)) = self.stills.iter().min_by_key(|(_, slot)| slot.tick) {
                self.stills.remove(&oldest.clone());
            }
        }
        self.stills.insert(key, Slot { image: image.clone(), tick: self.tick });
        image
    }

    fn get(&mut self, cx: &mut Cx, key: &ThumbKey) -> Option<Thumbnail> {
        let demo = crate::vfs::is_demo();
        if !demo && !crate::model::is_playable_video(&key.path) {
            return self.pictures.get_or_insert_with(|| Pictures::new(cx)).get_or_request(key);
        }
        self.tick += 1;
        if let Some(slot) = self.stills.get_mut(key) {
            slot.tick = self.tick;
            return slot.image.clone();
        }
        if demo {
            let pixels = decode_thumb_from(crate::vfs::vfs().as_ref(), &key.path);
            return self.insert(cx, key.clone(), pixels);
        }
        // Keep only one hardware decoder open. Each completion redraws the
        // visible rows, so scrolling never leaves a backlog of old frames.
        if self.video.is_none() {
            let path = key.path.clone();
            match cx.task_pool().submit(Class::Visible, move || {
                decode_thumb_from(crate::vfs::vfs().as_ref(), &path)
            }) {
                Ok(job) => {
                    self.video = Some((key.clone(), job));
                    self.queue_full = false;
                }
                Err(error) if !self.queue_full => {
                    log!("files: video thumbnail queue full, retrying: {error}");
                    self.queue_full = true;
                }
                Err(_) => {}
            }
            self.retry = cx.new_next_frame();
        }
        None
    }
}

struct DemoThumbSource;

impl DemoThumbSource {
    fn images() -> [&'static [u8]; 8] {
        let [aurora, canyon, lagoon, meadow, twilight] = crate::vignettes::vignettes();
        [
            include_bytes!("../demos/rubber-duck-illustration.png"),
            include_bytes!("../demos/amusement-ride.jpg"),
            include_bytes!("../demos/royal-esplanade-panorama.jpg"),
            aurora,
            canyon,
            lagoon,
            meadow,
            twilight,
        ]
    }

    fn video_still() -> &'static [u8] {
        crate::vignettes::video_still()
    }

    fn bytes(path: &Path) -> &'static [u8] {
        if crate::model::is_playable_video(path) {
            return Self::video_still();
        }
        let hash = path
            .as_os_str()
            .to_string_lossy()
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
                (hash ^ byte as u64).wrapping_mul(0x1000_0000_01b3)
            });
        let images = Self::images();
        images[hash as usize % images.len()]
    }
}

impl DemoThumbSource {
    fn decode(&self, path: &Path) -> Option<ThumbPixels> {
        let image = decode_image_from_data(Self::bytes(path)).ok()?;
        Some(downscale(image.width, image.height, &image.data))
    }
}

pub(crate) fn decode_thumb_from(fs: &dyn crate::vfs::Vfs, path: &Path) -> Option<ThumbPixels> {
    if fs.is_demo() { return DemoThumbSource.decode(path); }
    #[cfg(not(target_arch = "wasm32"))]
    return decode_video_thumb(&fs.native_path(path).ok()?);
    #[cfg(target_arch = "wasm32")]
    None
}

/// The first frame of a video, through the platform's hardware file decoder —
/// the same seam the importer's video probe uses, minus its crate.
#[cfg(not(target_arch = "wasm32"))]
fn decode_video_thumb(path: &Path) -> Option<ThumbPixels> {
    use makepad_widgets::makepad_platform::video_file::VideoFileDecoder;
    let mut decoder = VideoFileDecoder::open(path.to_str()?).ok()?;
    let frame = decoder.next_frame().ok()??;
    let rgb = frame.to_rgb8();
    let (width, height) = (frame.width as usize, frame.height as usize);
    if width == 0 || height == 0 || rgb.len() < width * height * 3 {
        return None;
    }
    let bgra: Vec<u32> = rgb
        .chunks_exact(3)
        .map(|p| 0xff00_0000 | ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32)
        .collect();
    Some(downscale(width, height, &bgra))
}

/// Box-filter `src` (BGRA `0xAARRGGBB`) down so its long edge is at most
/// [`THUMB_PX`]. Images already that small are copied through.
fn downscale(width: usize, height: usize, src: &[u32]) -> ThumbPixels {
    let long = width.max(height);
    if width == 0 || height == 0 || long <= THUMB_PX {
        return ThumbPixels {
            width,
            height,
            data: src.to_vec(),
        };
    }
    let scale = THUMB_PX as f64 / long as f64;
    let dst_w = ((width as f64 * scale).round() as usize).max(1);
    let dst_h = ((height as f64 * scale).round() as usize).max(1);
    let mut data = Vec::with_capacity(dst_w * dst_h);
    for y in 0..dst_h {
        let y0 = y * height / dst_h;
        let y1 = (((y + 1) * height).div_ceil(dst_h)).min(height).max(y0 + 1);
        for x in 0..dst_w {
            let x0 = x * width / dst_w;
            let x1 = (((x + 1) * width).div_ceil(dst_w)).min(width).max(x0 + 1);
            // Alpha-weighted so transparent texels don't bleed their
            // undefined color into the average.
            let (mut b, mut g, mut r, mut a, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for sy in y0..y1 {
                let row = sy * width;
                for sx in x0..x1 {
                    let p = src[row + sx];
                    let pa = ((p >> 24) & 0xff) as u64;
                    b += (p & 0xff) as u64 * pa;
                    g += ((p >> 8) & 0xff) as u64 * pa;
                    r += ((p >> 16) & 0xff) as u64 * pa;
                    a += pa;
                    n += 1;
                }
            }
            data.push(if a == 0 {
                0
            } else {
                let out_a = (a / n.max(1)) as u32;
                (out_a << 24) | (((r / a) as u32) << 16) | (((g / a) as u32) << 8) | (b / a) as u32
            });
        }
    }
    ThumbPixels {
        width: dst_w,
        height: dst_h,
        data,
    }
}


/// What an [`MpfThumb`] currently shows.
#[derive(Clone, Debug, Default, PartialEq)]
enum Shown {
    #[default]
    Nothing,
    Kind(FileKind),
    Thumb(ThumbKey),
}

/// One icon slot: a picture's thumbnail when it has one, its kind's SVG
/// otherwise, told apart so repopulating a list item costs a comparison.
#[derive(Script, ScriptHook, Widget)]
pub struct MpfThumb {
    #[deref]
    view: View,
    #[rust]
    shown: Shown,
    #[rust] kind_source: Option<Arc<str>>,
}

impl MpfThumb {
    pub fn show_kind(&mut self, cx: &mut Cx, kind: FileKind) {
        if self.shown == Shown::Kind(kind) {
            return;
        }
        self.hide_photo(cx);
        self.shown = Shown::Kind(kind);
        self.kind_source=None;
        self.refresh_kind(cx,kind);
    }

    fn refresh_kind(&mut self,cx:&mut Cx,kind:FileKind) {
        let style=cx.with_vm(makepad_widgets::desktop_style::current_style);
        let name=match kind {FileKind::Folder=>"file-folder",FileKind::Image=>"file-image",FileKind::Text=>"file-text",FileKind::Code=>"file-code",FileKind::Audio=>"file-audio",FileKind::Video=>"file-video",FileKind::Archive=>"file-archive",FileKind::Pdf=>"file-pdf",_=>"file-generic"};
        let source = if kind == FileKind::Folder {
            // Use the bundled blue folder even in monochrome icon sets.
            static FOLDER: std::sync::OnceLock<Arc<str>> = std::sync::OnceLock::new();
            FOLDER.get_or_init(|| Arc::from(include_str!("../../../../widgets/themes/macos/icons/file-folder.svg"))).clone()
        } else {
            makepad_widgets::app_icon::source(cx, style, name)
        };
        if self.kind_source.as_ref().is_some_and(|old|Arc::ptr_eq(old,&source)) {return;}
        let slot=self.view.image(cx,ids!(img));
        if let Some(mut image)=slot.borrow_mut() {
            let _=image.load_svg_from_shared_data(cx,Arc::from(source.as_bytes()));
        }
        self.kind_source=Some(source);
    }

    /// Show nothing: an icon slot in a grid cell the folder does not fill.
    pub fn show_nothing(&mut self, cx: &mut Cx) {
        if self.shown == Shown::Nothing {
            return;
        }
        self.hide_photo(cx);
        self.shown = Shown::Nothing;
        self.view.image(cx, ids!(img)).set_texture(cx, None);
    }

    fn hide_photo(&mut self, cx: &mut Cx) {
        if matches!(self.shown, Shown::Thumb(_)) {
            self.view.view(cx, ids!(photo)).set_visible(cx, false);
            self.view.widget(cx, ids!(img)).set_visible(cx, true);
            if let Some(mut slot) = self.view.preview_canvas(cx, ids!(picture)).borrow_mut() {
                slot.clear(cx);
            }
        }
    }

    fn show_thumb(&mut self, cx: &mut Cx, key: ThumbKey, thumbnail: &Thumbnail) {
        if matches!(&self.shown, Shown::Thumb(old) if old == &key) { return; }
        self.view.widget(cx, ids!(img)).set_visible(cx, false);
        self.view.view(cx, ids!(photo)).set_visible(cx, true);
        if let Some(mut slot) = self.view.preview_canvas(cx, ids!(picture)).borrow_mut() {
            slot.show_thumbnail(cx, &key, thumbnail);
        }
        self.shown = Shown::Thumb(key);
    }
}

impl Widget for MpfThumb {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if let Shown::Kind(kind)=self.shown {self.refresh_kind(cx,kind);}
        self.view.draw_walk(cx, scope, walk)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }
}

/// Blank an icon slot.
pub fn clear_thumb(cx: &mut Cx, slot: &WidgetRef) {
    if let Some(mut thumb) = slot.borrow_mut::<MpfThumb>() {
        thumb.show_nothing(cx);
    };
}

/// Set a thumb slot from an entry: real thumbnail when the picture is
/// decoded, its kind's icon until then (and forever, for non-pictures).
pub fn fill_thumb(cx: &mut Cx, slot: &WidgetRef, entry: &FileEntry, thumbs: &mut Thumbs) {
    let Some(mut thumb) = slot.borrow_mut::<MpfThumb>() else {
        return;
    };
    let svg = entry.path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("svg"));
    if !entry.is_dir && (svg || crate::model::is_thumbnailable(&entry.path)) {
        let key = ThumbKey {
            path: entry.path.clone(),
            len: entry.size,
            mtime_ns: entry.modified_ns,
        };
        if let Some(image) = thumbs.get(cx, &key) {
            thumb.show_thumb(cx, key, &image);
            return;
        }
    }
    thumb.show_kind(cx, entry.kind);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_keeps_aspect_and_caps_long_edge() {
        let src = vec![0xff112233u32; 400 * 200];
        let out = downscale(400, 200, &src);
        assert_eq!(out.width, THUMB_PX);
        assert_eq!(out.height, THUMB_PX / 2);
        assert_eq!(out.data.len(), out.width * out.height);
        // A flat image survives the box filter exactly.
        assert_eq!(out.data[0], 0xff112233);
    }

    #[test]
    fn downscale_passes_small_images_through() {
        let src = vec![0xff445566u32; 8 * 4];
        let out = downscale(8, 4, &src);
        assert_eq!((out.width, out.height), (8, 4));
        assert_eq!(out.data.len(), 32);
    }


    #[test]
    fn demo_source_pool_is_distinct_decodable_and_uses_one_video_still() {
        let mut seen = std::collections::HashSet::new();
        let mut decoded = std::collections::HashSet::new();
        assert_eq!(DemoThumbSource::images().len() + 1, 9);
        for (slot, bytes) in DemoThumbSource::images().iter().copied().enumerate() {
            assert!(seen.insert(bytes), "demo picture slots contain duplicate bytes at slot {slot}");
            let image = decode_image_from_data(bytes).unwrap_or_else(|_| panic!("demo picture slot {slot} did not decode"));
            assert!(decoded.insert(image.data), "demo picture slots decode to duplicate pixels at slot {slot}");
        }
        assert!(seen.insert(DemoThumbSource::video_still()), "the designated video still duplicates a picture slot");
        let video = decode_image_from_data(DemoThumbSource::video_still()).expect("the designated video still did not decode");
        assert!(decoded.insert(video.data), "the designated video still decodes to duplicate picture pixels");

        for path in [Path::new("/Demo/Videos/clip-0001.mp4"), Path::new("/Demo/Videos/camera-0003.mkv")] {
            assert_eq!(DemoThumbSource::bytes(path), DemoThumbSource::video_still());
            assert!(DemoThumbSource.decode(path).is_some());
        }
        let total_bytes = DemoThumbSource::images().iter().map(|bytes| bytes.len()).sum::<usize>()
            + DemoThumbSource::video_still().len();
        assert!(total_bytes < 1_500_000, "embedded demo picture pool is {total_bytes} bytes");
    }
}
