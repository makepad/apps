//! What the duck's eye sees, as a picture that a vision model takes.
use crate::scene::Picture;
use makepad_ai_hub::providers::provider::ToolImage;
use makepad_widgets::Cx;

/// The longest side of a picture for the model. The eye itself has hardly more detail, and every
/// picture stays in the conversation.
const LONGEST: usize = 512;

/// The picture as an opaque PNG, made smaller where it is too large. Slow: not for the screen's thread.
pub fn encode(picture: Picture) -> Result<ToolImage, String> {
    Ok(ToolImage { label: "duck eye".into(), png: encode_within(picture, LONGEST)?.into() })
}

/// The same with a longest side of its own, as the PNG alone.
pub fn encode_within(picture: Picture, longest: usize) -> Result<Vec<u8>, String> {
    let Picture { width, height, rgba } = picture;
    if width == 0 || height == 0 || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(rgba.len()) {
        return Err(format!("the camera's picture is broken: {width}×{height} with {} bytes", rgba.len()));
    }
    let shrink = (longest.max(1) as f64 / width.max(height) as f64).min(1.);
    let [w, h] = [width, height].map(|side| ((side as f64 * shrink).round() as usize).clamp(1, side));
    // Each pixel is the mean of those it covers.
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let rows = y * height / h..((y + 1) * height / h).max(y * height / h + 1);
        for x in 0..w {
            let columns = x * width / w..((x + 1) * width / w).max(x * width / w + 1);
            let mut sum = [0u32; 3];
            for row in rows.clone() {
                for pixel in rgba[(row * width + columns.start) * 4..(row * width + columns.end) * 4].as_chunks::<4>().0 {
                    (0..3).for_each(|c| sum[c] += u32::from(pixel[c]));
                }
            }
            let count = (rows.len() * columns.len()) as u32;
            out.extend(sum.map(|sum| ((sum + count / 2) / count) as u8));
            out.push(255);
        }
    }
    Cx::encode_rgba_as_png(w as u32, h as u32, &out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_ai_hub::providers::provider::validate_tool_images;

    #[test]
    fn any_shape_becomes_a_picture_the_model_takes() {
        for (width, height) in [(1, 1), (3, 5), (480, 270), (511, 513), (1921, 1081), (1, 4000), (4000, 1)] {
            let rgba = (0..width * height * 4).map(|i| (i * 7919 >> 3) as u8).collect();
            let image = encode(Picture { width, height, rgba }).unwrap();
            validate_tool_images(std::slice::from_ref(&image)).unwrap();
            assert!(image.png.len() <= LONGEST * LONGEST * 4 + 4096, "{width}×{height}: {} bytes", image.png.len());
            let side = |at: usize| u32::from_be_bytes(image.png[at..at + 4].try_into().unwrap()) as usize;
            assert!((1..=width.min(LONGEST)).contains(&side(16)) && (1..=height.min(LONGEST)).contains(&side(20)));
        }
        for (width, height, bytes) in [(0, 0, 0), (0, 9, 0), (2, 2, 15), (2, 2, 17), (usize::MAX, 2, 8)] {
            assert!(encode(Picture { width, height, rgba: vec![0; bytes] }).is_err());
        }
    }
}
