//! Matcap image decoding and GPU texture upload.
//!
//! Decodes standard spherical matcap images (PNG, JPEG, WebP, BMP, QOI, GIF) into BGRA8 pixel
//! buffers cropped to a centered square so view-space normal UVs stay isotropic, and uploads
//! mipmapped textures for crisp filtering across grazing angles.

use makepad_widgets_core::makepad_draw::{Cx, ImageBuffer, Texture};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// File extensions accepted when loading a custom matcap image.
pub const MATCAP_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "qoi", "gif"];

static NEXT_REV: AtomicU64 = AtomicU64::new(1);

/// A decoded custom matcap sphere image, ready to upload as a mipmapped 2D GPU texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatcapImage {
    pub width: usize,
    pub height: usize,
    /// Packed `0xAARRGGBB` (BGRA8 in memory) pixels matching `ImageBuffer::data`.
    pub data: Vec<u32>,
    /// Monotonic revision so viewports and preview swatches upload once per loaded image.
    pub rev: u64,
}

impl MatcapImage {
    /// Decodes a matcap image from disk.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("could not read matcap '{}': {e}", path.display()))?;
        Self::from_bytes(&bytes)
            .map_err(|e| format!("could not decode matcap '{}': {e}", path.display()))
    }

    /// Decodes a matcap image from raw file bytes (PNG, JPEG, WebP, BMP, QOI, or GIF).
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 4 {
            return Err("file is empty or too short".into());
        }
        let buf = decode_any(bytes)?;
        if buf.width == 0 || buf.height == 0 || buf.data.len() < buf.width * buf.height {
            return Err("image has zero dimensions".into());
        }
        Ok(Self::from_buffer(buf))
    }

    /// Crops `buf` to its centered square (if non-square) and stamps a fresh revision.
    fn from_buffer(buf: ImageBuffer) -> Self {
        let rev = NEXT_REV.fetch_add(1, Ordering::Relaxed);
        if buf.width == buf.height {
            return Self {
                width: buf.width,
                height: buf.height,
                data: buf.data,
                rev,
            };
        }
        let side = buf.width.min(buf.height);
        let x0 = (buf.width - side) / 2;
        let y0 = (buf.height - side) / 2;
        let mut data = Vec::with_capacity(side * side);
        for y in 0..side {
            let row = (y0 + y) * buf.width + x0;
            data.extend_from_slice(&buf.data[row..row + side]);
        }
        Self { width: side, height: side, data, rev }
    }

    /// Uploads this matcap as a clamped, mipmapped BGRA8 texture.
    pub fn to_texture(&self, cx: &mut Cx) -> Texture {
        let mut buf = ImageBuffer::default();
        buf.width = self.width;
        buf.height = self.height;
        buf.data = self.data.clone();
        buf.into_new_mip_texture(cx)
    }
}

fn decode_any(bytes: &[u8]) -> Result<ImageBuffer, String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return ImageBuffer::from_png(bytes).map_err(|e| format!("PNG: {e:?}"));
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return ImageBuffer::from_jpg(bytes).map_err(|e| format!("JPEG: {e:?}"));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return ImageBuffer::from_webp(bytes).map_err(|e| format!("WebP: {e:?}"));
    }
    if bytes.starts_with(b"BM") {
        return ImageBuffer::from_bmp(bytes).map_err(|e| format!("BMP: {e:?}"));
    }
    if bytes.starts_with(b"qoif") {
        return ImageBuffer::from_qoi(bytes).map_err(|e| format!("QOI: {e:?}"));
    }
    if bytes.starts_with(b"GIF8") {
        return ImageBuffer::from_gif(bytes).map_err(|e| format!("GIF: {e:?}"));
    }
    ImageBuffer::from_png(bytes)
        .or_else(|_| ImageBuffer::from_jpg(bytes))
        .or_else(|_| ImageBuffer::from_webp(bytes))
        .or_else(|_| ImageBuffer::from_bmp(bytes))
        .or_else(|_| ImageBuffer::from_qoi(bytes))
        .map_err(|_| "unsupported image format (expected PNG, JPG, WebP, BMP, QOI, or GIF)".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_square_matcap_crops_to_centered_square_and_bumps_rev() {
        let mut buf = ImageBuffer::default();
        buf.width = 4;
        buf.height = 2;
        buf.data = vec![
            1, 2, 3, 4,
            5, 6, 7, 8,
        ];
        let a = MatcapImage::from_buffer(buf.clone());
        let b = MatcapImage::from_buffer(buf);
        assert_eq!((a.width, a.height), (2, 2));
        assert_eq!(a.data, vec![2, 3, 6, 7], "centered 2x2 crop from 4x2 image");
        assert!(b.rev > a.rev, "each load gets a strictly newer revision");
    }

    #[test]
    fn decodes_minimal_2x2_bmp_matcap() {
        // Minimal valid 2x2 24-bit uncompressed BMP (bottom-up rows, 8 bytes/row with 2-byte pad).
        let mut bmp = Vec::new();
        let pixel_offset = 54u32;
        let row_bytes = 8u32;
        let file_size = pixel_offset + row_bytes * 2;
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&file_size.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&pixel_offset.to_le_bytes());
        // DIB BITMAPINFOHEADER (40 bytes)
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&2i32.to_le_bytes()); // width
        bmp.extend_from_slice(&2i32.to_le_bytes()); // height
        bmp.extend_from_slice(&1u16.to_le_bytes()); // planes
        bmp.extend_from_slice(&24u16.to_le_bytes()); // bpp
        bmp.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        bmp.extend_from_slice(&(row_bytes * 2).to_le_bytes());
        bmp.extend_from_slice(&[0u8; 16]);
        // Row 0 (bottom): blue, green + 2 pad bytes
        bmp.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0]);
        // Row 1 (top): red, white + 2 pad bytes
        bmp.extend_from_slice(&[0, 0, 255, 255, 255, 255, 0, 0]);

        let img = MatcapImage::from_bytes(&bmp).expect("valid BMP decodes");
        assert_eq!((img.width, img.height), (2, 2));
        assert_eq!(img.data.len(), 4);
    }
}
