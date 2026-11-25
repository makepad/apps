//! GRADIENT WIPES: greyscale maps that say where a picture changes first,
//! made in the gradient wipe lab and kept in a folder by name.
//!
//! The lab exports a wipe as a 16-bit RGB PNG: blue is the map (black turns
//! first, white last) at the full 16 bits, so a slow wipe over a big screen
//! moves in steps no eye can see; red is the motion to the right and green
//! the motion upward (0.5 is still), 8-bit values stored times 257. An iTXt
//! chunk with the keyword `gradient-wipe` holds the lab's JSON (its size,
//! aspect, knobs and settings); a PNG without it is not taken for a wipe.
//!
//! A decoded wipe is one `VecBGRAu8_32` texture. The map is split over two
//! bytes (red the high byte, green the low) because no 8-bit channel holds
//! 16 bits; a shader puts it back as `r * 65280 + g * 255` over 65535.
//! Blue and alpha carry the two motion channels at their own 8 bits. The
//! map is linear in its two bytes, so a blend of two maps is a blend of
//! their bytes, but a hardware filter blends the bytes at a precision of
//! its own and the high byte weighs 256 times the low one: the shader
//! reads the texels unfiltered, puts each map back and blends by hand.
//!
//! The library lists the folder's `*.png` files by name without decoding
//! them, decodes a wipe the first time a texture asks for it and keeps the
//! texture, and imports a file by copying it into the folder. One library
//! a process ([`with_library`]) over [`default_dir`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use makepad_widgets::makepad_zune_png::makepad_zune_core::bit_depth::BitDepth;
use makepad_widgets::makepad_zune_png::makepad_zune_core::bytestream::ZCursor;
use makepad_widgets::makepad_zune_png::makepad_zune_core::options::DecoderOptions;
use makepad_widgets::makepad_zune_png::makepad_zune_core::result::DecodingResult;
use makepad_widgets::makepad_zune_png::PngDecoder;
use makepad_widgets::*;

/// The iTXt keyword the lab's exports carry.
pub const WIPE_KEYWORD: &str = "gradient-wipe";

/// The longest side a wipe may have. The lab exports 1920 on the long
/// side; a file that claims more is refused from its header, before the
/// pixels are decoded, so a hostile or broken file cannot make the decoder
/// allocate gigabytes (8192 x 8192 is already 400 MB of 16-bit samples).
pub const MAX_WIPE_SIDE: usize = 8192;

/// The folder a host's wipes live in, when `VJFX_WIPES` does not name one.
const WIPES_SUBDIR: [&str; 2] = ["stage-product", "wipes"];

/// One decoded wipe, ready for a texture.
#[derive(Clone, Debug)]
pub struct WipeMap {
    pub name: String,
    pub width: usize,
    pub height: usize,
    /// Row by row from the top, packed for `TextureFormat::VecBGRAu8_32`
    /// (a u32 is `A<<24 | R<<16 | G<<8 | B`): R the map's high byte, G its
    /// low byte, B the motion to the right, A the motion upward. A still
    /// texel's motion bytes are 128 (the lab writes its 0.5 as 128 x 257),
    /// so a shader reads still as 128/255, a hair over 0.5, and must take
    /// that off, not 0.5, or a still wipe drifts.
    pub texels: Vec<u32>,
    /// The lab's JSON from the `gradient-wipe` chunk.
    pub json: String,
}

/// One texel from a pixel's three 16-bit channels. The motion channels are
/// 8-bit values times 257, so their high byte is the value exactly.
fn texel(right: u16, up: u16, map: u16) -> u32 {
    ((up as u32 >> 8) << 24) | ((map as u32 >> 8) << 16) | ((map as u32 & 0xff) << 8) | (right as u32 >> 8)
}

/// A decoder past the headers of a lab export, with the channels a pixel
/// and the JSON it carries; Err says why the bytes are not one. Strip to
/// 8 bits stays off (the default), or the map would lose its low byte.
fn read_headers(bytes: &[u8]) -> Result<(PngDecoder<ZCursor<&[u8]>>, usize, String), String> {
    let mut decoder = PngDecoder::new_with_options(ZCursor::new(bytes), DecoderOptions::default());
    decoder.decode_headers().map_err(|e| format!("not a PNG that reads: {e}"))?;
    // The chunk first: a file from anywhere else should say so, not that
    // its size, depth or channels are wrong. The vendored reader takes an
    // iTXt chunk to be uncompressed and untagged (it skips one byte for
    // each of the language tag and the translated keyword), so a
    // compressed or tagged chunk reaches here as deflate bytes or the
    // tag's letters. The lab writes plain JSON: a text that does not open
    // with `{` is no export of its.
    let json = decoder
        .info()
        .and_then(|info| info.itxt_chunk.iter().find(|c| c.keyword == WIPE_KEYWORD.as_bytes()))
        .filter(|c| c.text.trim_ascii_start().starts_with(b"{"))
        .map(|c| String::from_utf8_lossy(&c.text).into_owned())
        .ok_or_else(|| "not a gradient wipe from the lab".to_string())?;
    let (width, height) = decoder.dimensions().ok_or_else(|| "a PNG without a size".to_string())?;
    if width.max(height) > MAX_WIPE_SIDE {
        return Err(format!("a picture {width}x{height}: a gradient wipe is at most {MAX_WIPE_SIDE} on a side"));
    }
    if decoder.depth() != Some(BitDepth::Sixteen) {
        return Err("an 8-bit PNG: a gradient wipe is 16 bits a channel".to_string());
    }
    let channels = decoder.colorspace().map(|c| c.num_components()).unwrap_or(0);
    if channels != 3 && channels != 4 {
        return Err(format!("a PNG with {channels} channels a pixel: a gradient wipe is RGB"));
    }
    Ok((decoder, channels, json))
}

const PNG_SIGNATURE: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

/// Whether the file at `path` carries the lab's chunk as [`decode_wipe`]
/// takes it, told without decoding the picture: from the signature the
/// chunk headers are walked (each one's length read, its body skipped) up
/// to the first IDAT, and the first `gradient-wipe` iTXt chunk decides. It
/// must be plain (compression flag 0, no language tag, no translated
/// keyword), as the vendored reader takes every iTXt chunk to be, with a
/// text that opens with `{`, so a file this accepts never fails the
/// decode's chunk check. The lab writes its chunk right after the header,
/// so a look reads about a kilobyte; a chunk after the picture data is not
/// looked for, and a file cut short, or no PNG, is no wipe.
pub fn is_wipe_file(path: &Path) -> bool {
    use std::io::{BufReader, Read};
    let Ok(file) = std::fs::File::open(path) else { return false };
    let mut file = BufReader::new(file);
    let mut signature = [0u8; 8];
    if file.read_exact(&mut signature).is_err() || signature != PNG_SIGNATURE {
        return false;
    }
    let mut header = [0u8; 8];
    while file.read_exact(&mut header).is_ok() {
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as u64;
        match &header[4..] {
            b"IDAT" | b"IEND" => return false,
            b"iTXt" => {
                // The keyword as the reader finds it: up to the first zero
                // in the body's first 79 bytes (none: the chunk is skipped).
                let mut head = Vec::new();
                if (&mut file).take(len.min(79)).read_to_end(&mut head).is_err() || head.len() as u64 != len.min(79) {
                    return false;
                }
                if let Some(end) = head.iter().position(|&b| b == 0) {
                    if &head[..end] == WIPE_KEYWORD.as_bytes() {
                        let rest = len - head.len() as u64;
                        let mut body = (&head[end + 1..]).chain((&mut file).take(rest)).bytes();
                        let mut next = || body.next().and_then(|b| b.ok());
                        let (flag, _method, language, translated) = (next(), next(), next(), next());
                        if (flag, language, translated) != (Some(0), Some(0), Some(0)) {
                            return false;
                        }
                        loop {
                            match next() {
                                Some(b) if b.is_ascii_whitespace() => continue,
                                first => return first == Some(b'{'),
                            }
                        }
                    }
                }
                if file.seek_relative((len - head.len() as u64) as i64 + 4).is_err() {
                    return false;
                }
            }
            _ => {
                if file.seek_relative(len as i64 + 4).is_err() {
                    return false;
                }
            }
        }
    }
    false
}

/// The wipe in `bytes` (a lab export), named `name`, at its full 16 bits;
/// an alpha channel is ignored.
pub fn decode_wipe(bytes: &[u8], name: &str) -> Result<WipeMap, String> {
    let (mut decoder, channels, json) = read_headers(bytes)?;
    let (width, height) = decoder.dimensions().ok_or_else(|| "a PNG without a size".to_string())?;
    // U16 samples come native-endian, interleaved, `channels` a pixel.
    let samples = match decoder.decode().map_err(|e| format!("the pixels do not read: {e}"))? {
        DecodingResult::U16(samples) => samples,
        _ => return Err("the pixels did not come out at 16 bits".to_string()),
    };
    if samples.len() < width * height * channels {
        return Err(format!("{} samples for {width}x{height}", samples.len()));
    }
    let texels = samples.chunks_exact(channels).take(width * height).map(|p| texel(p[0], p[1], p[2])).collect();
    Ok(WipeMap { name: name.to_string(), width, height, texels, json })
}

/// A wipe's name from its file: the stem with a leading `wipe_` dropped and
/// `_` and `-` as spaces (`wipe_polka.png` is `polka`).
pub fn wipe_name(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let rest = match stem.get(..5) {
        Some(head) if head.eq_ignore_ascii_case("wipe_") && stem.len() > 5 => &stem[5..],
        _ => stem.as_str(),
    };
    let name = rest.replace(['_', '-'], " ").trim().to_string();
    if name.is_empty() { "wipe".to_string() } else { name }
}

/// The folder the process's library lists: `VJFX_WIPES` when set, else
/// `stage-product/wipes` in the Makepad home.
pub fn default_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("VJFX_WIPES").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let mut dir = makepad_widgets::makepad_platform::home::makepad_home();
    dir.extend(WIPES_SUBDIR);
    dir
}

fn is_png(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"))
}

/// The `*.png` files in `dir`, in the order the folder gives them, without
/// reading them; a missing folder has none. What [`WipeLibrary::scan`]
/// lists by name, and what a host listing the wipes by file starts from.
pub fn png_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(items) = std::fs::read_dir(dir) else { return Vec::new() };
    items.flatten().map(|item| item.path()).filter(|path| is_png(path) && path.is_file()).collect()
}

/// What a file was when it was read, so a rescan can tell a replaced file
/// (decoded again) from the same one (its texture kept).
type Stamp = (Option<SystemTime>, u64);

fn stamp_of(path: &Path) -> Stamp {
    match std::fs::metadata(path) {
        Ok(meta) => (meta.modified().ok(), meta.len()),
        Err(_) => (None, 0),
    }
}

struct WipeEntry {
    name: String,
    path: PathBuf,
    stamp: Stamp,
}

/// The wipes in one folder, by name.
pub struct WipeLibrary {
    dir: PathBuf,
    /// The folder's wipes as the last scan found them, sorted by name.
    entries: Vec<WipeEntry>,
    /// What each file decoded to, by path, with the stamp it was read at:
    /// the texture and its size, or None for a file that did not decode
    /// (logged once, not tried again until the file changes).
    loaded: HashMap<PathBuf, (Stamp, Option<(Texture, (usize, usize))>)>,
}

impl WipeLibrary {
    /// A library over `dir`, empty until [`scan`](Self::scan).
    pub fn new(dir: PathBuf) -> Self {
        WipeLibrary { dir, entries: Vec::new(), loaded: HashMap::new() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Lists the folder's `*.png` files by name, sorted ignoring case,
    /// without decoding them; a missing folder lists nothing. Two files
    /// with one name (ignoring case) list the first. A texture already made
    /// from a file that has not changed is kept.
    pub fn scan(&mut self) {
        let mut entries: Vec<WipeEntry> = png_files(&self.dir)
            .into_iter()
            .map(|path| {
                let stamp = stamp_of(&path);
                WipeEntry { name: wipe_name(&path), path, stamp }
            })
            .collect();
        entries.sort_by(|a, b| {
            a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)).then_with(|| a.path.cmp(&b.path))
        });
        entries.dedup_by(|later, first| later.name.to_lowercase() == first.name.to_lowercase());
        self.loaded.retain(|path, (stamp, _)| entries.iter().any(|e| &e.path == path && e.stamp == *stamp));
        self.entries = entries;
    }

    /// The wipes' names as the last scan found them, in order.
    pub fn names(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.name.clone()).collect()
    }

    /// The texture of the wipe `name` (ignoring case, as the scan does
    /// when it drops a duplicate) and its size in texels, decoded on
    /// first use and kept. None for a name the last scan did not list or a
    /// file that does not decode (logged the first time).
    pub fn texture(&mut self, cx: &mut Cx, name: &str) -> Option<(Texture, (usize, usize))> {
        let wanted = name.to_lowercase();
        let entry = self.entries.iter().find(|e| e.name.to_lowercase() == wanted)?;
        if let Some((stamp, held)) = self.loaded.get(&entry.path) {
            if *stamp == entry.stamp {
                return held.clone();
            }
        }
        let decoded = std::fs::read(&entry.path).map_err(|e| e.to_string()).and_then(|bytes| decode_wipe(&bytes, name));
        let held = match decoded {
            Ok(map) => {
                let size = (map.width, map.height);
                let texture = Texture::new_with_format(
                    cx,
                    TextureFormat::VecBGRAu8_32 {
                        width: map.width,
                        height: map.height,
                        data: Some(map.texels),
                        updated: TextureUpdated::Full,
                    },
                );
                Some((texture, size))
            }
            Err(err) => {
                log!("vjfx wipes: {}: {err}", entry.path.display());
                None
            }
        };
        self.loaded.insert(entry.path.clone(), (entry.stamp, held.clone()));
        held
    }

    /// Copies the lab export at `src` into the folder (made if missing)
    /// and returns its name. The file keeps its name, with ` 2`, ` 3`, ..
    /// before the extension when the folder has that file or that wipe
    /// name already, so an import never replaces a wipe. The file is
    /// checked first (headers and the lab's chunk, not the pixels): a
    /// file that is not a wipe is not copied.
    pub fn import(&mut self, src: &Path) -> Result<String, String> {
        let file = src.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let bytes = std::fs::read(src).map_err(|e| format!("{file}: {e}"))?;
        read_headers(&bytes).map_err(|e| format!("{file}: {e}"))?;
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.is_empty()).unwrap_or_else(|| "wipe".to_string());
        // The scan lists `*.png` only, so a copy must end in it.
        let ext = src.extension().filter(|e| e.eq_ignore_ascii_case("png")).map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "png".to_string());
        // The clash check reads the folder as it is now, not as it was.
        self.scan();
        let taken = |path: &Path| {
            let name = wipe_name(path).to_lowercase();
            path.exists() || self.entries.iter().any(|e| e.name.to_lowercase() == name)
        };
        let mut n = 1;
        let dest = loop {
            let dest = match n {
                1 => self.dir.join(format!("{stem}.{ext}")),
                _ => self.dir.join(format!("{stem} {n}.{ext}")),
            };
            n += 1;
            if taken(&dest) {
                continue;
            }
            // Made new or not at all: a file that appeared since the scan
            // (another window importing the same drop) is never written
            // over; the next number is tried instead.
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&dest) {
                Ok(mut file) => {
                    if let Err(e) = file.write_all(&bytes) {
                        drop(file);
                        let _ = std::fs::remove_file(&dest);
                        return Err(format!("{}: {e}", dest.display()));
                    }
                    break dest;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{}: {e}", dest.display())),
            }
        };
        self.scan();
        Ok(wipe_name(&dest))
    }
}

thread_local! {
    /// The process's library: the UI thread is the one that makes textures,
    /// so it is the one that holds them. Scanned on first use.
    static LIBRARY: RefCell<WipeLibrary> = RefCell::new({
        let mut library = WipeLibrary::new(default_dir());
        library.scan();
        library
    });
}

/// Runs `f` on the process's library (over [`default_dir`]). Not
/// re-entrant: `f` holds the library, so calling `with_library` again from
/// inside it panics (the library is borrowed already).
pub fn with_library<R>(f: impl FnOnce(&mut WipeLibrary) -> R) -> R {
    LIBRARY.with(|library| f(&mut library.borrow_mut()))
}

/// The `wipe_tex` slot of the shader `vars` has now, found by name as the
/// ring's is (time_ring.rs); None for a shader without one.
pub fn wipe_slot(cx: &Cx, vars: &DrawVars) -> Option<usize> {
    let sid = vars.draw_shader_id?;
    cx.draw_shaders[sid.index].mapping.textures.iter().position(|t| t.id == live_id!(wipe_tex))
}

/// Bind `wipe` (a texture and its size in texels, from
/// [`WipeLibrary::texture`]) to the shader's `wipe_tex` slot and set
/// `wipe_info` to (1, width, height, 0). None empties the slot and sets
/// `wipe_info` to (0, 1, 1, 0), so `wipe_at` runs top to bottom and the
/// draw call keeps no texture of a wipe no longer shown. A shader without
/// the slot (any but the time ring's, the grid kit's and the two-deck
/// wipe class's, `DrawVjFxDuoWipe`) is left as it was.
pub fn bind(cx: &Cx, vars: &mut DrawVars, wipe: Option<&(Texture, (usize, usize))>) {
    let Some(slot) = wipe_slot(cx, vars) else { return };
    match wipe {
        Some((texture, (width, height))) => {
            vars.set_texture(slot, texture);
            vars.set_uniform(cx, live_id!(wipe_info), &[1.0, *width as f32, *height as f32, 0.0]);
        }
        None => {
            vars.empty_texture(slot);
            vars.set_uniform(cx, live_id!(wipe_info), &[0.0, 1.0, 1.0, 0.0]);
        }
    }
}

/// Empty the `wipe_tex` slot [`bind`] filled, on the shader `vars` has
/// now: called before the shader changes, as the ring's slot is, so the
/// draw call lets go of the wipe's texture with the document.
pub fn unbind(cx: &Cx, vars: &mut DrawVars) {
    if let Some(slot) = wipe_slot(cx, vars) {
        vars.empty_texture(slot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in bytes {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }

    fn adler32(bytes: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &x in bytes {
            a = (a + x as u32) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }

    fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = png.len();
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        let crc = crc32(&png[start..]);
        png.extend_from_slice(&crc.to_be_bytes());
    }

    /// A PNG of `samples` (`channels` a pixel: 3 RGB, 4 RGBA) at `depth` 8
    /// or 16, with an iTXt chunk (keyword, text) when given, as the lab
    /// writes it (no compression, no language tag). The pixels go in
    /// stored deflate blocks, every row unfiltered.
    fn encode_png(width: usize, depth: u8, channels: usize, samples: &[u16], itxt: Option<(&str, &str)>) -> Vec<u8> {
        let itxt = itxt.map(|(keyword, text)| itxt_data(keyword, [0, 0], "", text.as_bytes()));
        encode_png_with(width, depth, channels, samples, itxt)
    }

    /// An iTXt chunk's data: the keyword, the compression flag and method,
    /// the language tag and an empty translated keyword, then the text.
    fn itxt_data(keyword: &str, compression: [u8; 2], language: &str, text: &[u8]) -> Vec<u8> {
        let mut data = keyword.as_bytes().to_vec();
        data.push(0);
        data.extend_from_slice(&compression);
        data.extend_from_slice(language.as_bytes());
        data.extend_from_slice(&[0, 0]);
        data.extend_from_slice(text);
        data
    }

    /// [`encode_png`] with the iTXt chunk's data as given.
    fn encode_png_with(width: usize, depth: u8, channels: usize, samples: &[u16], itxt: Option<Vec<u8>>) -> Vec<u8> {
        let height = samples.len() / (width * channels);
        let mut raw = Vec::new();
        for row in samples.chunks(width * channels) {
            raw.push(0);
            for &s in row {
                if depth == 16 { raw.extend_from_slice(&s.to_be_bytes()) } else { raw.push(s as u8) }
            }
        }
        let mut zlib = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
        for (i, block) in blocks.iter().enumerate() {
            zlib.push((i + 1 == blocks.len()) as u8);
            let len = block.len() as u16;
            zlib.extend_from_slice(&len.to_le_bytes());
            zlib.extend_from_slice(&(!len).to_le_bytes());
            zlib.extend_from_slice(block);
        }
        zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&(width as u32).to_be_bytes());
        ihdr.extend_from_slice(&(height as u32).to_be_bytes());
        ihdr.extend_from_slice(&[depth, if channels == 4 { 6 } else { 2 }, 0, 0, 0]);
        chunk(&mut png, b"IHDR", &ihdr);
        if let Some(data) = itxt {
            chunk(&mut png, b"iTXt", &data);
        }
        chunk(&mut png, b"IDAT", &zlib);
        chunk(&mut png, b"IEND", &[]);
        png
    }

    const JSON: &str = r#"{"format":"gradient-wipe","version":1,"width":2,"height":2}"#;

    /// Four pixels (red = motion right, green = motion up, blue = the map)
    /// and the texels they pack to: A up, R map high, G map low, B right.
    const PIXELS: [([u16; 3], u32); 4] = [
        ([128 * 257, 128 * 257, 0x0000], 0x8000_0080),
        ([0xffff, 0x0000, 0x1234], 0x0012_34ff),
        ([0x0000, 0xffff, 0xabcd], 0xffab_cd00),
        ([64 * 257, 192 * 257, 0xffff], 0xc0ff_ff40),
    ];

    /// A 2x2 lab export, RGB or RGBA.
    fn tiny_wipe(channels: usize) -> Vec<u8> {
        let mut samples = Vec::new();
        for (rgb, _) in PIXELS {
            samples.extend_from_slice(&rgb);
            if channels == 4 {
                samples.push(0x5555);
            }
        }
        encode_png(2, 16, channels, &samples, Some((WIPE_KEYWORD, JSON)))
    }

    /// A fresh folder of the system's temp directory for one test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vjfx_wipes_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Every 16-bit map value lands whole in the red and green bytes, and
    /// each motion channel's 8-bit value in blue and alpha, row by row from
    /// the top; an alpha channel in the file changes nothing.
    #[test]
    fn a_wipe_decodes_at_full_depth() {
        for channels in [3, 4] {
            let map = decode_wipe(&tiny_wipe(channels), "tiny").unwrap();
            assert_eq!((map.name.as_str(), map.width, map.height), ("tiny", 2, 2));
            assert_eq!(map.json, JSON);
            let want: Vec<u32> = PIXELS.iter().map(|(_, t)| *t).collect();
            assert_eq!(map.texels, want, "{channels} channels: {:08x?}", map.texels);
            for (texel, (rgb, _)) in map.texels.iter().zip(PIXELS) {
                assert_eq!((texel >> 8) & 0xffff, rgb[2] as u32, "the map reads back whole");
            }
        }
    }

    /// A 16-bit PNG without the lab's chunk (or with another keyword) is
    /// not a wipe.
    #[test]
    fn a_png_without_the_lab_chunk_is_refused() {
        let samples: Vec<u16> = PIXELS.iter().flat_map(|(rgb, _)| rgb.iter().copied()).collect();
        for itxt in [None, Some(("comment", JSON))] {
            let err = decode_wipe(&encode_png(2, 16, 3, &samples, itxt), "x").unwrap_err();
            assert_eq!(err, "not a gradient wipe from the lab");
        }
        assert!(decode_wipe(b"not a png at all", "x").is_err());
    }

    /// The lab writes its chunk plain. A compressed one, or one with a
    /// language tag, reaches the vendored reader's text as deflate bytes
    /// or the tag's letters, which it cannot tell from the JSON: both are
    /// refused, never handed on as the lab's settings.
    #[test]
    fn a_compressed_or_tagged_chunk_is_refused() {
        let samples: Vec<u16> = PIXELS.iter().flat_map(|(rgb, _)| rgb.iter().copied()).collect();
        let deflated = [0x78, 0x9c, 0xab, 0x56, 0x4a, 0xcb, 0x2f, 0xca];
        for data in [itxt_data(WIPE_KEYWORD, [1, 0], "", &deflated), itxt_data(WIPE_KEYWORD, [0, 0], "en", JSON.as_bytes())] {
            let err = decode_wipe(&encode_png_with(2, 16, 3, &samples, Some(data)), "x").unwrap_err();
            assert_eq!(err, "not a gradient wipe from the lab");
        }
        // The plain chunk built the same way reads.
        let plain = itxt_data(WIPE_KEYWORD, [0, 0], "", JSON.as_bytes());
        assert_eq!(decode_wipe(&encode_png_with(2, 16, 3, &samples, Some(plain)), "x").unwrap().json, JSON);
    }

    /// The marker check without decoding agrees with the decode's chunk
    /// check: a lab export (RGB or RGBA) passes both; no chunk, another
    /// keyword, a compressed or a tagged chunk, and a refused chunk before a
    /// good one (the decode takes the first) fail both.
    #[test]
    fn the_marker_check_agrees_with_the_decode() {
        let dir = scratch("marker");
        let samples: Vec<u16> = PIXELS.iter().flat_map(|(rgb, _)| rgb.iter().copied()).collect();
        let deflated = [0x78, 0x9c, 0xab, 0x56, 0x4a, 0xcb, 0x2f, 0xca];
        // iTXt chunks with these data spliced in after the header of
        // `png`, in order.
        let spliced = |png: Vec<u8>, chunks: &[Vec<u8>]| {
            let mut out = png[..33].to_vec();
            for data in chunks {
                chunk(&mut out, b"iTXt", data);
            }
            out.extend_from_slice(&png[33..]);
            out
        };
        let plain = itxt_data(WIPE_KEYWORD, [0, 0], "", JSON.as_bytes());
        let cases: [(&str, Vec<u8>, bool); 8] = [
            ("rgb", tiny_wipe(3), true),
            ("rgba", tiny_wipe(4), true),
            ("spaced", encode_png_with(2, 16, 3, &samples, Some(itxt_data(WIPE_KEYWORD, [0, 0], "", b" \r\n{}"))), true),
            ("none", encode_png(2, 16, 3, &samples, None), false),
            ("other", encode_png(2, 16, 3, &samples, Some(("comment", JSON))), false),
            ("compressed", encode_png_with(2, 16, 3, &samples, Some(itxt_data(WIPE_KEYWORD, [1, 0], "", &deflated))), false),
            ("tagged", encode_png_with(2, 16, 3, &samples, Some(itxt_data(WIPE_KEYWORD, [0, 0], "en", JSON.as_bytes()))), false),
            ("refused_first", spliced(encode_png(2, 16, 3, &samples, None), &[itxt_data(WIPE_KEYWORD, [0, 0], "", b"[]"), plain]), false),
        ];
        for (name, bytes, wipe) in cases {
            let path = dir.join(format!("{name}.png"));
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(is_wipe_file(&path), wipe, "{name}");
            assert_eq!(decode_wipe(&bytes, name).is_ok(), wipe, "{name}: the decode agrees");
        }
        std::fs::write(dir.join("junk.png"), b"not a png at all").unwrap();
        assert!(!is_wipe_file(&dir.join("junk.png")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A width or a height over the limit is refused from the header,
    /// before the pixels are decoded; the limit itself decodes.
    #[test]
    fn a_wipe_over_the_side_limit_is_refused() {
        let wide = |width: usize| encode_png(width, 16, 3, &vec![0u16; width * 3], Some((WIPE_KEYWORD, JSON)));
        let err = decode_wipe(&wide(MAX_WIPE_SIDE + 1), "x").unwrap_err();
        assert_eq!(err, format!("a picture {}x1: a gradient wipe is at most {MAX_WIPE_SIDE} on a side", MAX_WIPE_SIDE + 1));
        assert_eq!(decode_wipe(&wide(MAX_WIPE_SIDE), "x").unwrap().width, MAX_WIPE_SIDE);
        let tall = |height: usize| encode_png(1, 16, 3, &vec![0u16; height * 3], Some((WIPE_KEYWORD, JSON)));
        let err = decode_wipe(&tall(MAX_WIPE_SIDE + 1), "x").unwrap_err();
        assert_eq!(err, format!("a picture 1x{}: a gradient wipe is at most {MAX_WIPE_SIDE} on a side", MAX_WIPE_SIDE + 1));
        assert_eq!(decode_wipe(&tall(MAX_WIPE_SIDE), "x").unwrap().height, MAX_WIPE_SIDE);
        // An import checks the same header, so an oversized file is not copied.
        let root = scratch("oversized");
        let src = root.join("wipe_wide.png");
        std::fs::write(&src, wide(MAX_WIPE_SIDE + 1)).unwrap();
        let mut library = WipeLibrary::new(root.join("library"));
        assert!(library.import(&src).unwrap_err().contains("at most"));
        assert!(!root.join("library").join("wipe_wide.png").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A wipe's texture is made on its first use and the same one handed
    /// out after; a file that does not decode is None every time (logged
    /// once); a file written again (a new stamp) is decoded again into a
    /// fresh texture once a scan has seen it. The Cx has no graphics
    /// device: a texture is a slot in its pool until a frame uploads it.
    #[test]
    fn the_texture_is_made_once_and_again_when_the_file_changes() {
        let dir = scratch("texture");
        std::fs::write(dir.join("wipe_tiny.png"), tiny_wipe(3)).unwrap();
        std::fs::write(dir.join("wipe_bad.png"), b"not a png at all").unwrap();
        let mut library = WipeLibrary::new(dir.clone());
        library.scan();
        assert_eq!(library.names(), ["bad", "tiny"]);
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let (first, size) = library.texture(&mut cx, "tiny").expect("the wipe decodes");
        assert_eq!(size, (2, 2));
        let (again, size) = library.texture(&mut cx, "tiny").unwrap();
        assert_eq!((again.texture_id(), size), (first.texture_id(), (2, 2)), "made once");
        for spelling in ["Tiny", "TINY"] {
            let (same, _) = library.texture(&mut cx, spelling).expect("a name finds its wipe ignoring case");
            assert_eq!(same.texture_id(), first.texture_id(), "{spelling}");
        }
        assert!(library.texture(&mut cx, "bad").is_none());
        assert!(library.texture(&mut cx, "bad").is_none(), "a bad file stays None");
        assert!(library.texture(&mut cx, "missing").is_none(), "a name the scan did not list");

        // The same four pixels in one row: another length, so another stamp.
        let samples: Vec<u16> = PIXELS.iter().flat_map(|(rgb, _)| rgb.iter().copied()).collect();
        std::fs::write(dir.join("wipe_tiny.png"), encode_png(4, 16, 3, &samples, Some((WIPE_KEYWORD, JSON)))).unwrap();
        let (held, size) = library.texture(&mut cx, "tiny").unwrap();
        assert_eq!((held.texture_id(), size), (first.texture_id(), (2, 2)), "kept until a scan sees the change");
        library.scan();
        let (fresh, size) = library.texture(&mut cx, "tiny").unwrap();
        assert_eq!(size, (4, 1));
        assert_ne!(fresh.texture_id(), first.texture_id(), "decoded again");
        let (again, _) = library.texture(&mut cx, "tiny").unwrap();
        assert_eq!(again.texture_id(), fresh.texture_id(), "and kept again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An 8-bit PNG, even one with the chunk, has no low byte to give.
    #[test]
    fn an_8_bit_png_is_refused() {
        let samples = [0u16, 128, 255, 255, 128, 0, 10, 20, 30, 40, 50, 60];
        let err = decode_wipe(&encode_png(2, 8, 3, &samples, Some((WIPE_KEYWORD, JSON))), "x").unwrap_err();
        assert!(err.contains("8-bit"), "{err}");
    }

    #[test]
    fn a_wipe_is_named_by_its_file() {
        let cases = [
            ("wipe_polka.png", "polka"),
            ("F:/wipes/wipe_clock_work.png", "clock work"),
            ("wipe_noise-soft.PNG", "noise soft"),
            ("Wipe_Linear.png", "Linear"),
            ("polka 2.png", "polka 2"),
            ("wipe_polka 2.png", "polka 2"),
            ("wipeout.png", "wipeout"),
            ("my_wipe.png", "my wipe"),
            ("wipe_.png", "wipe"),
        ];
        for (file, name) in cases {
            assert_eq!(wipe_name(Path::new(file)), name, "{file}");
        }
    }

    /// An import copies the file into the folder (made on the way) under its
    /// own name, and a second import of a name the folder has gets ` 2`;
    /// the list is every PNG by name ignoring case, and a file that is not
    /// a wipe is refused and not copied.
    #[test]
    fn import_copies_and_renames_on_a_clash() {
        let root = scratch("import");
        let lib_dir = root.join("library");
        let mut library = WipeLibrary::new(lib_dir.clone());
        library.scan();
        assert!(library.names().is_empty(), "a missing folder lists nothing");
        assert_eq!(library.dir(), lib_dir.as_path());

        let src = root.join("wipe_polka.png");
        std::fs::write(&src, tiny_wipe(3)).unwrap();
        assert_eq!(library.import(&src).unwrap(), "polka");
        assert_eq!(std::fs::read(lib_dir.join("wipe_polka.png")).unwrap(), tiny_wipe(3));
        assert_eq!(library.import(&src).unwrap(), "polka 2");
        assert!(lib_dir.join("wipe_polka 2.png").is_file());
        // Another file with a name the library has is renamed as well.
        let same_name = root.join("polka.png");
        std::fs::write(&same_name, tiny_wipe(3)).unwrap();
        assert_eq!(library.import(&same_name).unwrap(), "polka 3");
        assert!(lib_dir.join("polka 3.png").is_file());

        let plain = root.join("photo.png");
        let samples: Vec<u16> = PIXELS.iter().flat_map(|(rgb, _)| rgb.iter().copied()).collect();
        std::fs::write(&plain, encode_png(2, 16, 3, &samples, None)).unwrap();
        let err = library.import(&plain).unwrap_err();
        assert!(err.starts_with("photo.png: ") && err.contains("not a gradient wipe from the lab"), "{err}");
        assert!(!lib_dir.join("photo.png").exists());

        // Listed without decoding: any PNG by name, sorted ignoring case.
        std::fs::write(lib_dir.join("Beta.png"), b"not decoded by a scan").unwrap();
        std::fs::write(lib_dir.join("wipe_alpha.png"), tiny_wipe(3)).unwrap();
        std::fs::write(lib_dir.join("notes.txt"), b"not a png").unwrap();
        library.scan();
        assert_eq!(library.names(), ["alpha", "Beta", "polka", "polka 2", "polka 3"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The lab's real exports, when this machine has them: full HD, and
    /// the linear map runs over the whole 16-bit range in more steps than
    /// 8 bits hold (so the low byte was not stripped on the way).
    #[test]
    fn the_lab_exports_decode() {
        let dir = Path::new("F:/tmp/distortion-transition/wipes");
        for stem in ["wipe_linear", "wipe_polka", "wipe_clockwork", "wipe_noise"] {
            let path = dir.join(format!("{stem}.png"));
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let map = decode_wipe(&bytes, &wipe_name(&path)).unwrap();
            assert_eq!((map.width, map.height, map.texels.len()), (1920, 1080, 1920 * 1080), "{stem}");
            assert!(map.json.contains("\"format\":\"gradient-wipe\""), "{stem}");
            let values = map.texels.iter().map(|t| (t >> 8) & 0xffff);
            let (lo, hi) = (values.clone().min().unwrap(), values.clone().max().unwrap());
            let steps = values.collect::<std::collections::HashSet<_>>().len();
            println!("{stem}: map {lo}..{hi} in {steps} steps");
            if stem == "wipe_linear" {
                assert!(lo <= 256 && hi >= 65279, "{stem}: map {lo}..{hi}");
                assert!(steps > 256, "{stem}: {steps} steps");
            }
        }
    }
}
