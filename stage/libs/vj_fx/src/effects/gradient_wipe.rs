//! THE WIPE A GRID DRAW READS: the view's side of the gradient wipes. The
//! wipes themselves are wipe_library.rs's: it reads the lab's exports (one
//! texel a pixel, the map's 16 bits kept), names them by their files and
//! lists a folder; this file adds what a `grid` kit's draw needs on top.
//!
//! A `grid` draw always reads a wipe as `wipe_tex`, bound by name with the
//! library's `wipe_library::bind`: the image the host gave the view
//! (`VjFxView::set_wipe_image`, held by a [`WipeHost`]), else the wipe the
//! view shows by name (`VjFxView::set_wipe` or the document's `wipe:`, from
//! the library), else a built-in sweep from the left edge to the right
//! ([`WipeImage::ramp`]), so its slot is never empty. The host's image
//! reaches another draw with the slot when its document reads a wipe (a
//! `wipe:` line or `wipe_input: 1`: a time ring's `wipe_at`, 723 Time
//! Wipe), over its wipe by name, so a host shows a wipe from any folder the
//! same way on every effect that reads one; a time ring without the line
//! (720-722) never takes it.
//!
//! A wipe image is the library's decoded wipe ([`WipeMap`]) with its texel
//! layout: sampled with each channel 0..1, x is the map's high byte, y its
//! low byte, z the motion to the right and w the motion upward (128/255
//! still). The shader puts the map back as `(x * 65280 + y * 255) / 65535`.

use super::wipe_library::{decode_wipe, png_files, wipe_name, WipeMap};
pub use super::wipe_library::is_wipe_file;
use makepad_widgets::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The engine name of the kit whose draw reads a wipe image.
pub const ENGINE: &str = "grid";

/// A wipe a view holds: the library's decoded wipe.
pub type WipeImage = WipeMap;

impl WipeMap {
    /// The wipe a grid draw runs when none is chosen: a straight sweep from
    /// the left edge to the right edge, the cells pushed to the right.
    pub fn ramp() -> WipeMap {
        let (width, height) = (256, 2);
        let mut texels = Vec::with_capacity(width * height);
        for _ in 0..height {
            for x in 0..width {
                let map = (x * 65535 / (width - 1)) as u32;
                texels.push((128u32 << 24) | ((map >> 8) << 16) | ((map & 255) << 8) | 255);
            }
        }
        WipeMap { name: "built-in sweep".to_string(), width, height, texels, json: String::new() }
    }

    /// A texel as the grid shader reads it: the map 0..1 and the motion
    /// (right, down), each -1..1 around 0.5, so a still texel (128) reads
    /// 1/255 off still, inside the shader's dead zone.
    pub fn at(&self, x: usize, y: usize) -> (f32, [f32; 2]) {
        let t = self.texels[y * self.width + x];
        let map = (((t >> 16) & 255) << 8 | ((t >> 8) & 255)) as f32 / 65535.0;
        let right = ((t & 255) as f32 / 255.0 - 0.5) * 2.0;
        let down = (0.5 - (t >> 24) as f32 / 255.0) * 2.0;
        (map, [right, down])
    }
}

/// The wipe in the lab export at `path`, decoded by the library and named
/// by its file ([`wipe_name`]); Err says why it is not one.
pub fn read_file(path: &Path) -> Result<WipeImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode_wipe(&bytes, &wipe_name(path))
}

/// The gradient wipes in a folder: (file name, file) for each `*.png` the
/// library finds there ([`png_files`]) that carries the lab's chunk
/// ([`is_wipe_file`], read without decoding the picture), sorted by file
/// name ignoring case. Named by the file's stem, not the library's name for
/// it, so two files the library would take for one wipe (`wipe_polka.png`
/// and `polka.png`) both list. Other PNGs stay out; a missing folder lists
/// nothing.
pub fn wipes_in(dir: &Path) -> Vec<(String, PathBuf)> {
    let stem = |path: &Path| path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut wipes: Vec<(String, PathBuf)> = png_files(dir).into_iter().filter(|path| is_wipe_file(path)).map(|path| (stem(&path), path)).collect();
    wipes.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then_with(|| a.0.cmp(&b.0)).then_with(|| a.1.cmp(&b.1)));
    wipes
}

/// A view's wipe image: the texture a grid draw reads as `wipe_tex` when the
/// host gave the view an image, or when it gave none and the view shows no
/// wipe by name (the built-in sweep then).
pub struct WipeHost {
    /// The image the host chose; None for none.
    chosen: Option<Arc<WipeImage>>,
    ramp: Arc<WipeImage>,
    /// Whether `texture` still has to take `chosen`, or the ramp.
    stale: bool,
    /// The chosen image, or the ramp without one, and its size in texels.
    texture: Option<(Texture, (usize, usize))>,
}

impl Default for WipeHost {
    fn default() -> Self {
        WipeHost { chosen: None, ramp: Arc::new(WipeImage::ramp()), stale: true, texture: None }
    }
}

impl WipeHost {
    /// The host's choice, None for none. The same image again (the same
    /// `Arc`) costs a pointer compare, so a host may call this every tick.
    /// True when it changed. None lets go of the image's texture at once.
    pub fn set(&mut self, wipe: Option<Arc<WipeImage>>) -> bool {
        let same = match (&self.chosen, &wipe) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if !same {
            if wipe.is_none() {
                self.texture = None;
            }
            self.chosen = wipe;
            self.stale = true;
        }
        !same
    }

    /// Whether the host chose an image.
    pub fn has_image(&self) -> bool {
        self.chosen.is_some()
    }

    /// What a grid draw binds as `wipe_tex` and its size in texels: the
    /// host's image; else `named`, the wipe the view shows by name when it
    /// shows one that decodes; else the built-in sweep.
    pub fn pick(&mut self, cx: &mut Cx, named: Option<(Texture, (usize, usize))>) -> (Texture, (usize, usize)) {
        match named {
            Some(named) if self.chosen.is_none() => named,
            _ => self.texture(cx).clone(),
        }
    }

    /// The texture with the chosen image in it, or the ramp without one: one
    /// upload when the choice changed, in place for an image of the size it
    /// holds.
    pub fn texture(&mut self, cx: &mut Cx) -> &(Texture, (usize, usize)) {
        if self.stale || self.texture.is_none() {
            self.stale = false;
            let wipe = self.chosen.clone().unwrap_or_else(|| self.ramp.clone());
            let size = (wipe.width, wipe.height);
            match &self.texture {
                Some((texture, at)) if *at == size => {
                    // The whole area as a partial update: the backends update
                    // the texture in place (D3D11 makes a texture and its
                    // view anew for a full one).
                    let whole = RectUsize::new(PointUsize::new(0, 0), SizeUsize::new(size.0, size.1));
                    texture.put_back_vec_u32(cx, wipe.texels.clone(), Some(whole));
                }
                _ => {
                    let format = TextureFormat::VecBGRAu8_32 { width: size.0, height: size.1, data: Some(wipe.texels.clone()), updated: TextureUpdated::Full };
                    self.texture = Some((Texture::new_with_format(cx, format), size));
                }
            }
        }
        self.texture.as_ref().expect("made above")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 x 1 lab export: 16-bit RGB, the `gradient-wipe` iTXt chunk right
    /// after the header. Pixel 0 is right 0xFFFF, up 0x8080, map 0x1234;
    /// pixel 1 is right 0, up 0xFFFF, map 0xFFFF.
    const WIPE_PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
        0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x10, 0x02, 0x00, 0x00, 0x00, 0x2b, 0xd0, 0x34,
        0x9e, 0x00, 0x00, 0x00, 0x4d, 0x69, 0x54, 0x58, 0x74, 0x67, 0x72, 0x61, 0x64, 0x69, 0x65, 0x6e,
        0x74, 0x2d, 0x77, 0x69, 0x70, 0x65, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7b, 0x22, 0x66, 0x6f, 0x72,
        0x6d, 0x61, 0x74, 0x22, 0x3a, 0x22, 0x67, 0x72, 0x61, 0x64, 0x69, 0x65, 0x6e, 0x74, 0x2d, 0x77,
        0x69, 0x70, 0x65, 0x22, 0x2c, 0x22, 0x76, 0x65, 0x72, 0x73, 0x69, 0x6f, 0x6e, 0x22, 0x3a, 0x31,
        0x2c, 0x22, 0x77, 0x69, 0x64, 0x74, 0x68, 0x22, 0x3a, 0x32, 0x2c, 0x22, 0x68, 0x65, 0x69, 0x67,
        0x68, 0x74, 0x22, 0x3a, 0x31, 0x7d, 0xf7, 0x02, 0xb5, 0xda, 0x00, 0x00, 0x00, 0x15, 0x49, 0x44,
        0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xff, 0xbf, 0xa1, 0x41, 0xc8, 0x84, 0x81, 0xe1, 0xff, 0xff,
        0xff, 0xff, 0x01, 0x2c, 0x68, 0x07, 0x41, 0xcc, 0x53, 0x74, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    /// The same PNG without its `gradient-wipe` chunk (the 89 bytes from
    /// byte 33): a plain 16-bit picture.
    fn plain_png() -> Vec<u8> {
        [&WIPE_PNG[..33], &WIPE_PNG[33 + 89..]].concat()
    }

    /// A fresh folder of the system's temp directory for one test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("grid_wipes_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn flat(width: usize, height: usize, texel: u32) -> Arc<WipeImage> {
        Arc::new(WipeImage { name: "flat".to_string(), width, height, texels: vec![texel; width * height], json: String::new() })
    }

    /// A lab export reads through the library into one texel a pixel, named
    /// by its file, and `at` reads each texel back as the shader does.
    #[test]
    fn a_lab_export_reads_into_one_texel_a_pixel() {
        let dir = scratch("read");
        let path = dir.join("wipe_tiny.png");
        std::fs::write(&path, WIPE_PNG).unwrap();
        let wipe = read_file(&path).expect("decodes");
        assert_eq!((wipe.name.as_str(), wipe.width, wipe.height), ("tiny", 2, 1));
        // up 0x80, map high 0x12, map low 0x34, right 0xFF.
        assert_eq!(wipe.texels, [0x8012_34FF, 0xFFFF_FF00]);
        let (map, [right, down]) = wipe.at(0, 0);
        assert!((map - 0x1234 as f32 / 65535.0).abs() < 1e-6, "{map}");
        assert!((right - 1.0).abs() < 1e-6 && down.abs() < 0.01, "{right} {down}");
        let (map, [right, down]) = wipe.at(1, 0);
        assert!((map - 1.0).abs() < 1e-6 && (right + 1.0).abs() < 1e-6 && (down + 1.0).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file that is not a lab export is refused with the library's
    /// reason; a file that is not there names its path.
    #[test]
    fn a_file_that_is_not_a_wipe_is_refused_with_its_reason() {
        let dir = scratch("refuse");
        std::fs::write(dir.join("plain.png"), plain_png()).unwrap();
        std::fs::write(dir.join("junk.png"), b"not a png at all").unwrap();
        let err = read_file(&dir.join("plain.png")).unwrap_err();
        assert!(err.starts_with("not a gradient wipe"), "{err}");
        assert!(read_file(&dir.join("junk.png")).is_err());
        let missing = dir.join("missing.png");
        assert!(read_file(&missing).unwrap_err().starts_with(&missing.display().to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_built_in_ramp_sweeps_left_to_right_pushing_right() {
        let ramp = WipeImage::ramp();
        let (first, [right, down]) = ramp.at(0, 0);
        let (last, _) = ramp.at(ramp.width - 1, ramp.height - 1);
        assert_eq!(first, 0.0);
        assert!((last - 1.0).abs() < 1e-6);
        assert!((right - 1.0).abs() < 1e-6 && down.abs() < 0.01, "{right} {down}");
        let mut previous = -1.0;
        for x in 0..ramp.width {
            let (map, _) = ramp.at(x, 0);
            assert!(map > previous, "the map rises at {x}");
            assert_eq!(ramp.at(x, 1).0, map, "every row the same at {x}");
            previous = map;
        }
    }

    /// A folder lists its gradient wipes by their file names, sorted
    /// ignoring case, two the library would name alike both: a PNG without
    /// the lab's chunk, another file and a sub-folder stay out; a missing
    /// folder lists nothing.
    #[test]
    fn a_folder_lists_its_wipes_by_file_name_and_nothing_else() {
        let dir = scratch("list");
        std::fs::create_dir_all(dir.join("sub.png")).unwrap();
        std::fs::write(dir.join("wipe_b.png"), WIPE_PNG).unwrap();
        std::fs::write(dir.join("A_wipe.PNG"), WIPE_PNG).unwrap();
        // The library takes these two for one wipe, "b": both list.
        std::fs::write(dir.join("b.png"), WIPE_PNG).unwrap();
        std::fs::write(dir.join("plain.png"), plain_png()).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let listed = wipes_in(&dir);
        let names: Vec<&str> = listed.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["A_wipe", "b", "wipe_b"]);
        let files: Vec<PathBuf> = listed.iter().map(|(_, p)| p.clone()).collect();
        assert_eq!(files, [dir.join("A_wipe.PNG"), dir.join("b.png"), dir.join("wipe_b.png")]);
        assert_eq!(read_file(&listed[2].1).unwrap().texels.len(), 2);
        assert!(is_wipe_file(&dir.join("wipe_b.png")) && !is_wipe_file(&dir.join("plain.png")));
        assert!(wipes_in(&dir.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The marker is read from the chunk headers: a file cut inside the
    /// chunk is no wipe, one cut after it is (the picture is not read), and
    /// a chunk after the picture data is not looked for, although the
    /// decode, which reads every chunk, would take it.
    #[test]
    fn the_marker_is_read_from_the_head_of_the_file() {
        let dir = scratch("head");
        let at = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        assert!(is_wipe_file(&at("whole.png", WIPE_PNG)));
        // The chunk is bytes 33..122, the picture data 122..155, the end 155..167.
        assert!(!is_wipe_file(&at("cut_in_chunk.png", &WIPE_PNG[..40])));
        assert!(!is_wipe_file(&at("cut_after_header.png", &WIPE_PNG[..33])));
        assert!(!is_wipe_file(&at("signature.png", &WIPE_PNG[..8])));
        assert!(is_wipe_file(&at("cut_after_chunk.png", &WIPE_PNG[..122])), "the picture is not read");
        let after_idat = [&WIPE_PNG[..33], &WIPE_PNG[122..155], &WIPE_PNG[33..122], &WIPE_PNG[155..]].concat();
        assert!(read_file(&at("after_idat.png", &after_idat)).is_ok(), "the decode reads every chunk");
        assert!(!is_wipe_file(&dir.join("after_idat.png")), "the listing stops at the picture data");
        assert!(!is_wipe_file(&dir.join("missing.png")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Before a choice: the ramp. A choice: its own texture size. The next
    /// image of that size goes into the same texture as a whole-area partial
    /// update (the backend's in-place path); a new size makes a new texture.
    /// The Cx has no graphics device: a texture is a slot in its pool.
    #[test]
    fn the_texture_holds_the_ramp_then_the_image_and_updates_in_place() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut host = WipeHost::default();
        let (ramp, size) = host.texture(&mut cx).clone();
        assert_eq!(size, (256, 2));
        match ramp.get_format(&mut cx) {
            TextureFormat::VecBGRAu8_32 { width: 256, height: 2, data: Some(data), .. } => assert_eq!(*data, WipeImage::ramp().texels),
            _ => panic!("not the 256 x 2 ramp"),
        }
        assert!(host.set(Some(flat(4, 3, 0x1122_3344))));
        let (first, size) = host.texture(&mut cx).clone();
        assert_eq!(size, (4, 3));
        match first.get_format(&mut cx) {
            TextureFormat::VecBGRAu8_32 { width: 4, height: 3, data: Some(data), .. } => assert!(data.iter().all(|t| *t == 0x1122_3344)),
            _ => panic!("not the 4 x 3 image"),
        }
        if let TextureFormat::VecBGRAu8_32 { updated, .. } = first.get_format(&mut cx) {
            *updated = TextureUpdated::Empty; // the backend took the first upload
        }
        assert!(host.set(Some(flat(4, 3, 0x5566_7788))));
        let (again, _) = host.texture(&mut cx).clone();
        assert_eq!(again.texture_id(), first.texture_id(), "one texture, its texels replaced");
        match again.get_format(&mut cx) {
            TextureFormat::VecBGRAu8_32 { data: Some(data), updated, .. } => {
                assert!(data.iter().all(|t| *t == 0x5566_7788));
                match updated {
                    TextureUpdated::Partial(r) => assert_eq!((r.origin.x, r.origin.y, r.size.width, r.size.height), (0, 0, 4, 3)),
                    other => panic!("a whole-area partial update, not {other:?}"),
                }
            }
            _ => panic!("not a VecBGRAu8_32"),
        }
        host.set(Some(flat(8, 6, 0)));
        let (bigger, size) = host.texture(&mut cx).clone();
        assert_eq!(size, (8, 6));
        assert_ne!(bigger.texture_id(), again.texture_id(), "a new size, a new texture");
        // Back to none: the image's texture is let go of, the ramp is made.
        host.set(None);
        let (back, size) = host.texture(&mut cx).clone();
        assert_eq!(size, (256, 2));
        assert_ne!(back.texture_id(), bigger.texture_id());
    }

    #[test]
    fn the_same_image_again_changes_nothing() {
        let mut host = WipeHost::default();
        let wipe = flat(2, 2, 7);
        assert!(!host.set(None), "none is where it starts");
        assert!(host.set(Some(wipe.clone())));
        assert!(!host.set(Some(wipe.clone())), "the same Arc");
        assert!(host.set(Some(Arc::new((*wipe).clone()))), "an equal image in another Arc is a new choice");
        assert!(host.set(None), "back to none");
        assert!(!host.set(None));
    }

    /// What a grid draw binds: the host's image over the wipe by name, the
    /// wipe by name without an image, the ramp without either.
    #[test]
    fn a_grid_draw_reads_the_image_over_the_name_and_the_ramp_without_either() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let named = Texture::new_with_format(
            &mut cx,
            TextureFormat::VecBGRAu8_32 { width: 2, height: 1, data: Some(vec![0, 0xffff_ffff]), updated: TextureUpdated::Full },
        );
        let mut host = WipeHost::default();
        let (ramp, size) = host.pick(&mut cx, None);
        assert_eq!(size, (256, 2), "neither: the ramp");
        let (by_name, size) = host.pick(&mut cx, Some((named.clone(), (2, 1))));
        assert_eq!((by_name.texture_id(), size), (named.texture_id(), (2, 1)), "no image: the wipe by name");
        assert!(!host.has_image());
        host.set(Some(flat(3, 1, 9)));
        assert!(host.has_image());
        let (image, size) = host.pick(&mut cx, Some((named.clone(), (2, 1))));
        assert_eq!(size, (3, 1), "the host's image over the name");
        assert_ne!(image.texture_id(), named.texture_id());
        assert_ne!(image.texture_id(), ramp.texture_id());
    }
}
