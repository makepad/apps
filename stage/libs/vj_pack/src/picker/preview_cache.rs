//! Finished effect previews on disk, so a relaunch decodes them instead of
//! rendering them again (the donor VJ's fx-thumb cache, ported).
//!
//! One preview is one JPEG atlas of its 30 captures, [`COLUMNS`] across, in
//! `<makepad home>/storage/stage-effect-previews/<build>/<preview>.jpg`.
//! `<preview>` is the preview's own key (recipe, effect name and source), so
//! an edited effect is a new file; `<build>` identifies the running binary,
//! so a new engine or shader never shows a picture the old one made. Older
//! builds' folders are removed when the cache opens. Every read, decode,
//! encode and write runs on the worker pool.

use makepad_asset_data::BlobId;
use makepad_widgets::*;
use std::path::{Path, PathBuf};

use super::thumbnails::{HEIGHT, WIDTH};

const FRAMES: usize = super::thumb_inputs::FRAME_COUNT;
const COLUMNS: usize = 5;
const ROWS: usize = FRAMES.div_ceil(COLUMNS);
const ATLAS_WIDTH: usize = COLUMNS * WIDTH;
const ATLAS_HEIGHT: usize = ROWS * HEIGHT;
const QUALITY: u8 = 84;

/// Where this build's previews live; `None` when the binary cannot be
/// identified (no executable to stat, as on the web), which disables the
/// cache rather than risk a stale picture.
pub(super) fn open(cx: &Cx) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let meta = std::fs::metadata(&exe).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    let build = BlobId::hash_of(format!("{}\0{}\0{}", exe.display(), meta.len(), modified.as_nanos()).as_bytes());
    let root = makepad_widgets::makepad_platform::home::storage_dir().join("stage-effect-previews");
    let dir = root.join(name(build));
    let keep = dir.clone();
    // Nothing waits for the sweep: a failure only leaves old files behind.
    if let Ok(task) = cx.task_pool().submit(Class::Background, move || sweep(&root, &keep)) {
        task.detach();
    }
    Some(dir)
}

pub(super) fn path(dir: &Path, key: BlobId) -> PathBuf {
    dir.join(format!("{}.jpg", name(key)))
}

fn name(id: BlobId) -> String {
    id.to_string().trim_start_matches(BlobId::PREFIX).to_string()
}

fn sweep(root: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path != keep && path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// A saved preview's captures as `VecBGRAu8_32` pixels, or `None` when there
/// is no usable file (absent, unreadable, or not this recipe's atlas).
pub(super) fn load(path: &Path) -> Option<Vec<Vec<u32>>> {
    let bytes = std::fs::read(path).ok()?;
    let atlas = ImageBuffer::from_jpg(&bytes).ok()?;
    if atlas.width != ATLAS_WIDTH || atlas.height != ATLAS_HEIGHT {
        return None;
    }
    Some((0..FRAMES).map(|frame| {
        let (x0, y0) = ((frame % COLUMNS) * WIDTH, (frame / COLUMNS) * HEIGHT);
        (0..HEIGHT).flat_map(|y| {
            let row = (y0 + y) * ATLAS_WIDTH + x0;
            atlas.data[row..row + WIDTH].iter().copied()
        }).collect()
    }).collect())
}

/// One capture read back from the GPU: RGBA rows `stride` bytes apart.
pub(super) struct Capture {
    pub stride: usize,
    pub bytes: HostBuf,
}

/// Pack the captures into the atlas and write it, replacing the file whole.
pub(super) fn save(path: &Path, serial: u64, captures: Vec<Capture>) -> Result<(), String> {
    if captures.len() != FRAMES {
        return Err(format!("{} captures, expected {FRAMES}", captures.len()));
    }
    let mut atlas = vec![0u8; ATLAS_WIDTH * ATLAS_HEIGHT * 4];
    for (frame, capture) in captures.iter().enumerate() {
        if capture.stride < WIDTH * 4 || capture.bytes.len() < capture.stride * (HEIGHT - 1) + WIDTH * 4 {
            return Err("capture is smaller than a preview".into());
        }
        let (x0, y0) = ((frame % COLUMNS) * WIDTH, (frame / COLUMNS) * HEIGHT);
        for y in 0..HEIGHT {
            let src = &capture.bytes[y * capture.stride..y * capture.stride + WIDTH * 4];
            let dst = ((y0 + y) * ATLAS_WIDTH + x0) * 4;
            atlas[dst..dst + WIDTH * 4].copy_from_slice(src);
        }
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, QUALITY)
        .encode(&atlas, ATLAS_WIDTH as u16, ATLAS_HEIGHT as u16, jpeg_encoder::ColorType::Rgba)
        .map_err(|error| format!("preview jpeg: {error}"))?;
    let dir = path.parent().ok_or("preview path has no folder")?;
    std::fs::create_dir_all(dir).map_err(|error| format!("preview folder: {error}"))?;
    // Its own partial name: two saves of one preview, in this Stage or
    // another, never share a file.
    let partial = path.with_extension(format!("{}-{serial}.partial", std::process::id()));
    std::fs::write(&partial, &jpeg).map_err(|error| format!("preview write: {error}"))?;
    std::fs::rename(&partial, path).map_err(|error| format!("preview write: {error}"))
}
