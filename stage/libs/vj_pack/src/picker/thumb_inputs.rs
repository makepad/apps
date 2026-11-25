//! Deterministic sample content, prepared once on the existing worker pool.
//! The screen card follows the original VJ thumbnail recipe. A transition's
//! A and B are two pictures anyone tells apart at tile size (a warm sunset
//! with a sun, then a cool night with a moon and a bright band), so the
//! tile shows the transition's shape going from one to the other. The
//! renderer's deck test pattern (a grid and a hatch) read as a placeholder.
use makepad_stage_vj_fx::effects::text_feed::{lyric_window, TextFeed};

pub(super) const WIDTH: usize = 192;
pub(super) const HEIGHT: usize = 120;
pub(super) const FRAME_COUNT: usize = 30;
pub(super) const FPS: f32 = 30.0;
pub(super) const START_TIME: f64 = 0.9;
/// The lyric window: lines before the current one, and after it.
const WINDOW_BEFORE: usize = 2;
const WINDOW_AFTER: usize = 5;

pub(super) struct InputPixels {
    pub screen: Vec<u32>,
    pub deck_a: Vec<u32>,
    pub deck_b: Vec<u32>,
    pub premix: Vec<u32>,
}

pub(super) fn prepare() -> Vec<InputPixels> {
    (0..FRAME_COUNT).map(|frame| {
        prepare_frame((START_TIME + frame as f64 / FPS as f64) as f32,
            frame as f32 / (FRAME_COUNT - 1) as f32)
    }).collect()
}

fn prepare_frame(time: f32, mix: f32) -> InputPixels {
    let mut result = InputPixels {
        screen: Vec::with_capacity(WIDTH * HEIGHT),
        deck_a: Vec::with_capacity(WIDTH * HEIGHT),
        deck_b: Vec::with_capacity(WIDTH * HEIGHT),
        premix: Vec::with_capacity(WIDTH * HEIGHT),
    };
    let center = (0.5 + (time * 0.7).cos() * 0.22, 0.5 + (time * 0.53).sin() * 0.18);
    let drift = ((time * 0.7).cos() * 0.25, (time * 0.53).sin() * 0.2);
    let bar = (time * 0.4).fract();
    let aspect = WIDTH as f32 / HEIGHT as f32;
    for y in 0..HEIGHT {
        let v = y as f32 / HEIGHT as f32;
        for x in 0..WIDTH {
            let u = x as f32 / WIDTH as f32;
            let (mut r, mut g, mut b) = hue_rgb((u * 0.8 + v * 0.4 + time * 0.03).fract());
            if (u * 8.0).fract() < 0.045 || (v * 4.5).fract() < 0.08 {
                r *= 0.22; g *= 0.22; b *= 0.22;
            }
            let dx = (u - center.0) * aspect;
            let dy = v - center.1;
            let distance = (dx * dx + dy * dy).sqrt();
            let ring = (1.0 - (distance - 0.16).abs() * 28.0).clamp(0.0, 1.0);
            r += (1.0 - r) * ring; g += (1.0 - g) * ring; b += (1.0 - b) * ring;
            result.screen.push(0xff00_0000 | (((r * 255.0) as u32) << 16)
                | (((g * 255.0) as u32) << 8) | ((b * 255.0) as u32));
            let (a, b) = (picture_a(u, v, aspect, drift), picture_b(u, v, aspect, drift, bar));
            result.deck_a.push(bgra(a));
            result.deck_b.push(bgra(b));
            result.premix.push(bgra(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * mix)));
        }
    }
    result
}

/// The text feed every preview view gets once, so a text document bakes
/// real words (a title, a lyric mid-sweep, the next line, a chat) instead of
/// its fallback. Nothing fills `input`: a document naming it shows its own
/// words, as it does live.
pub(super) fn thumb_feed() -> TextFeed {
    let mut feed = TextFeed::default();
    feed.set_line("title", "STAGE", 0.0);
    feed.set_line("lyrics", "sing it back to me", 0.6);
    feed.set_line("lyrics_next", "one more time", 0.0);
    let verse: Vec<String> = ["sing it back to me", "one more time"].iter().map(|s| s.to_string()).collect();
    let (window, index) = lyric_window(&verse, 0, WINDOW_BEFORE, WINDOW_AFTER);
    feed.set("lyrics_window", window, index);
    feed.set("lyrics_words", sung_words(&verse, Some(0)), 0.0);
    feed.set(
        "chat",
        vec![
            "user: make it glow".to_string(),
            "assistant: turning the lights up".to_string(),
            "user: louder".to_string(),
        ],
        0.0,
    );
    feed.bpm = 120.0;
    feed
}

/// Every word of `lines[..=upto]`, in order, one entry per occurrence, with
/// the punctuation trimmed off both ends ("don't" and "hi-fi" stay whole).
fn sung_words(lines: &[String], upto: Option<usize>) -> Vec<String> {
    let Some(upto) = upto else { return Vec::new() };
    let end = upto.saturating_add(1).min(lines.len());
    lines[..end]
        .iter()
        .flat_map(|line| line.split_whitespace())
        .map(|raw| raw.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn bgra([r, g, b]: [f32; 3]) -> u32 {
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0) as u32;
    0xff00_0000 | (byte(r) << 16) | (byte(g) << 8) | byte(b)
}

fn smooth(edge: f32, x: f32, width: f32) -> f32 {
    ((x - edge) / width + 0.5).clamp(0.0, 1.0)
}

/// A: a warm sunset, sun low on the left over dark hills.
fn picture_a(u: f32, v: f32, aspect: f32, drift: (f32, f32)) -> [f32; 3] {
    let sky = [1.0 - v * 0.25, 0.35 + v * 0.35, 0.25 + v * 0.1];
    let (dx, dy) = ((u - 0.34 - drift.0 * 0.1) * aspect, v - 0.52);
    let sun = 1.0 - smooth(0.2, (dx * dx + dy * dy).sqrt(), 0.02);
    let mut c = std::array::from_fn::<f32, 3, _>(|i| sky[i] + ([1.0, 0.95, 0.7][i] - sky[i]) * sun);
    let hill = 0.72 + (u * 7.0 + 1.3).sin() * 0.05 + (u * 17.0).sin() * 0.015;
    let ground = smooth(hill, v, 0.01);
    c = std::array::from_fn(|i| c[i] * (1.0 - ground) + [0.18, 0.06, 0.12][i] * ground);
    c
}

/// B: a cool night, a moon on the right, a bright diagonal band.
fn picture_b(u: f32, v: f32, aspect: f32, drift: (f32, f32), bar: f32) -> [f32; 3] {
    let mut c = [0.04 + u * 0.05, 0.12 + v * 0.2, 0.3 + v * 0.35];
    let band = 1.0 - smooth(0.06, ((u + v * 0.6 - 0.2 - bar * 0.3).rem_euclid(1.0) - 0.5).abs(), 0.01);
    c = std::array::from_fn(|i| c[i] + ([0.2, 0.9, 0.95][i] - c[i]) * band * 0.55);
    let (dx, dy) = ((u - 0.7 - drift.0 * 0.1) * aspect, v - 0.35 - drift.1 * 0.1);
    let moon = 1.0 - smooth(0.17, (dx * dx + dy * dy).sqrt(), 0.02);
    let (sx, sy) = (dx + 0.07, dy - 0.05);
    let shadow = 1.0 - smooth(0.15, (sx * sx + sy * sy).sqrt(), 0.02);
    let moon = moon * (1.0 - shadow);
    std::array::from_fn(|i| c[i] + ([0.95, 0.97, 1.0][i] - c[i]) * moon)
}

fn hue_rgb(h: f32) -> (f32, f32, f32) {
    let h = h.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (h.rem_euclid(2.0) - 1.0).abs();
    match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_feed_carries_every_host_channel() {
        let feed = thumb_feed();
        for name in ["title", "lyrics", "lyrics_next", "lyrics_window", "lyrics_words", "chat"] {
            assert!(feed.get(name).is_some_and(|c| !c.lines.is_empty()), "{name}");
        }
        assert!(feed.get("input").is_none(), "no host fills input");
        assert!((feed.get("lyrics").unwrap().progress - 0.6).abs() < 1e-6);
        assert_eq!(feed.get("chat").unwrap().lines.len(), 3);
    }
}
