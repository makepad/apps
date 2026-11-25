//! Every two-deck transition preset on the real GPU, through the standalone
//! renderer in a hidden window: each one loads, compiles and draws, starts
//! on deck A at mix 0 and lands on deck B at mix 1. The cut it renders
//! gives every transition its own half second between two stills, with
//! its mix keyed 0 → 1 over the first 0.4 s, and the frames at mix 0, 0.25,
//! 0.5, 0.75 and 1 are dumped and compared with the plain crossfade parked
//! at each end (the same decks through the same sampling path). Needs a GPU and a window server:
//!
//! `cargo test --release -p makepad-story-edit-render --test transitions_gpu`
//!
//! Presets that declare an `engage:` profile (keys and overlays the fader
//! RIDES and that stay applied at B's end) and the premix family (not
//! `engine: "transition"`) are not held to the A → B law and are skipped.
//! `TRANSITIONS_ONLY=a,b` keeps the presets whose name contains one of the
//! fragments; `TRANSITIONS_SHEET=<dir>` also writes each tested preset's
//! frames at mix 0.25 / 0.5 / 0.75 side by side (`<preset>.jpg`) and all of
//! them in one sheet (`all.jpg`, one row a preset, in the tested order).

use makepad_asset_data::{AssetId, BlobId};
use makepad_stage_vj_fx::effects::seed;
use makepad_widgets::ImageBuffer;
use std::path::{Path, PathBuf};
use std::process::Command;

const W: usize = 320;
const H: usize = 180;
const FPS: usize = 20;
/// Frames per segment: half a second at 20 fps. The mix is keyed 0 → 1
/// over the first 0.4 s, so frames 0, 2, 4, 6 and 8 of a segment show mix
/// 0, 0.25, 0.5, 0.75 and 1.
const SEG: usize = 10;
/// Mean absolute difference (0..255, over every channel of every pixel)
/// an end frame may have from its still. The two pictures go through the
/// same JPEG encoder, so a transition that lands exactly reads 0.
const MEAN_TOLERANCE: f64 = 1.5;
/// ...and the share of pixels allowed to differ by more than 24 levels in
/// some channel, so a small wrong patch cannot hide in a low mean.
const OUTLIER_SHARE: f64 = 0.005;

fn run(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_makepad-edit-render"))
        .args(args)
        .env("MAKEPAD_HIDE_WINDOWS", "1")
        .output()
        .expect("makepad-edit-render runs");
    let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "makepad-edit-render {args:?} failed:\n{text}");
    text
}

/// Two stills that tell a flipped, shifted or mirrored picture apart from
/// the right one: nothing in either is symmetric. Every feature is soft (a
/// few pixels of ramp), so a sub-pixel difference in how a path samples
/// the same deck does not read as a wrong picture.
fn still(which: u8) -> Vec<u8> {
    let soft = |d: f32, w: f32| (0.5 - d / w).clamp(0.0, 1.0);
    let mut bgra = Vec::with_capacity(W * H * 4);
    for y in 0..H {
        for x in 0..W {
            let (fx, fy) = (x as f32 / W as f32, y as f32 / H as f32);
            let (r, g, b) = if which == 0 {
                // A: a warm gradient, a white disc up and left, a dark bar low.
                let disc = soft(((fx - 0.3).powi(2) * 3.1 + (fy - 0.3).powi(2)).sqrt() - 0.14, 0.03);
                let bar = soft((fy - 0.82).abs() - 0.04, 0.02) * soft(0.45 - fx, 0.02);
                let base = (60.0 + 190.0 * fx, 40.0 + 120.0 * fy, 90.0 - 60.0 * fx);
                let mix = |c: f32, to: f32, k: f32| c + (to - c) * k;
                let lit = (mix(base.0, 250.0, disc), mix(base.1, 250.0, disc), mix(base.2, 245.0, disc));
                (mix(lit.0, 20.0, bar), mix(lit.1, 20.0, bar), mix(lit.2, 40.0, bar))
            } else {
                // B: a cool soft checker with a bright diagonal band.
                let check = (0.5 + 0.5 * (fx * 18.0).sin() * (fy * 11.0).sin()).clamp(0.0, 1.0);
                let band = soft((fx * 0.8 - fy + 0.1).abs() - 0.05, 0.03);
                let base = (110.0 - 70.0 * check, 30.0 + (60.0 + 100.0 * fy) * check, 150.0 - 80.0 * fx + 50.0 * check);
                (base.0 + (240.0 - base.0) * band, base.1 + (230.0 - base.1) * band, base.2 + (60.0 - base.2) * band)
            };
            bgra.extend_from_slice(&[b as u8, g as u8, r as u8, 255]);
        }
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 95).encode(&bgra, W as u16, H as u16, jpeg_encoder::ColorType::Bgra).unwrap();
    jpeg
}

fn revision_of(bytes: &[u8]) -> String {
    let digest = BlobId::hash_of(bytes);
    format!("arev_{}", digest.as_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// The presets held to the A → B law, in their lane order.
fn tested() -> Vec<&'static str> {
    let only: Vec<String> = std::env::var("TRANSITIONS_ONLY")
        .map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    seed::TRANSITION_PRESETS
        .iter()
        .copied()
        .filter(|name| {
            let source = seed::bundled_presets().iter().find(|(n, _)| n == name).map(|(_, s)| *s).unwrap_or("");
            let two_deck = source.lines().any(|l| l.trim() == "engine: \"transition\"");
            let rides = source.lines().any(|l| l.trim_start().starts_with("engage:"));
            two_deck && !rides
        })
        .filter(|name| only.is_empty() || only.iter().any(|o| name.contains(o.as_str())))
        .collect()
}

fn frame(dir: &Path, n: usize) -> ImageBuffer {
    let path = dir.join(format!("frame_{n:05}.jpg"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let image = ImageBuffer::from_jpg(&bytes).unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
    assert_eq!((image.width, image.height), (W, H), "{}", path.display());
    image
}

/// (mean absolute difference, share of pixels off by more than 24).
fn difference(a: &ImageBuffer, b: &ImageBuffer) -> (f64, f64) {
    let (mut sum, mut outliers) = (0u64, 0usize);
    for (p, q) in a.data.iter().zip(&b.data) {
        let mut worst = 0u32;
        for shift in [0, 8, 16] {
            let d = ((p >> shift) & 0xff).abs_diff((q >> shift) & 0xff);
            sum += d as u64;
            worst = worst.max(d);
        }
        if worst > 24 {
            outliers += 1;
        }
    }
    let n = a.data.len() as f64;
    (sum as f64 / (n * 3.0), outliers as f64 / n)
}

fn write_jpeg(path: &Path, pixels: &[u32], w: usize, h: usize) {
    let bgra: Vec<u8> = pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 90).encode(&bgra, w as u16, h as u16, jpeg_encoder::ColorType::Bgra).unwrap();
    std::fs::write(path, jpeg).unwrap();
}

/// Transitions per rendered edit: with the two references, one Stack of
/// at most 64 layers.
const BATCH: usize = 60;

/// Renders one batch into `dump`, frames at every even index.
fn render_batch(dir: &Path, dump: &Path, names: &[&str], stills: [(&str, &str); 2]) {
    let [(a_id, a_rev), (b_id, b_rev)] = stills;
    let seg = SEG as f64 / FPS as f64;
    let mut lines = vec!["use mod.flow.*".to_string(), "use mod.cut.*".to_string()];
    let (mut ids, mut layers) = (Vec::new(), Vec::new());
    let mut segment = |lines: &mut Vec<String>, k: usize, effect: &str, mix: String| {
        let start = k as f64 * seg;
        lines.push(format!("let a{k} = Still{{src: asset(\"{a_id}\", \"{a_rev}\") span: [{start:.3}, {seg:.3}] fit: @fill}}"));
        lines.push(format!("let b{k} = Still{{src: asset(\"{b_id}\", \"{b_rev}\") span: [{start:.3}, {seg:.3}] fit: @fill}}"));
        lines.push(format!(
            "let x{k} = Transition{{a: a{k}.out(@frame) b: b{k}.out(@frame) effect: \"vjfx/{effect}\" span: [{start:.3}, {seg:.3}] mix: {mix}}}"
        ));
        ids.extend([format!("a{k}"), format!("b{k}"), format!("x{k}")]);
        layers.push(format!("x{k}.out(@frame)"));
    };
    // The references: the plain crossfade parked at each end, so they see
    // the decks through the same sampling path the transitions do.
    segment(&mut lines, 0, "101_trans_dissolve", "0.0".into());
    segment(&mut lines, 1, "101_trans_dissolve", "1.0".into());
    for (i, name) in names.iter().enumerate() {
        segment(&mut lines, i + 2, name, format!("keys([0.0, 0.0], [{:.3}, 1.0])", 8.0 / FPS as f64));
    }
    lines.push(format!("let top = Stack{{layers: [{}]}}", layers.join(", ")));
    lines.push("let out = CutOutput{frame: top.out(@frame)}".to_string());
    ids.extend(["top".to_string(), "out".to_string()]);
    let duration = (names.len() + 2) as f64 * seg;
    lines.push(format!(
        "Flow{{\n    kind: @cut\n    label: \"transitions\"\n    output: {{width: {W} height: {H} fps: {FPS}}}\n    duration: {duration:.3}\n    bpm: 120\n    {}\n}}",
        ids.join(", ")
    ));
    let edit = dump.join("cut.splash");
    std::fs::write(&edit, lines.join("\n") + "\n").unwrap();
    let s = |p: &Path| p.to_string_lossy().to_string();
    let out = run(&["render", "--edit", &s(&edit), "--media-file", &s(&dir.join("media.txt")), "--out", &s(&dump.join("out.mp4")),
        "--dump", &s(dump), "--every", "2"]);
    assert!(out.contains(&format!("done {} frames", (names.len() + 2) * SEG)), "{out}");
    // A shader that does not compile is logged, not fatal: hold every
    // batch to a clean log.
    let errors: Vec<&str> = out.lines().filter(|l| l.contains("[E]") || l.contains("failed to compile")).collect();
    assert!(errors.is_empty(), "the batch logged errors:\n{}", errors.join("\n"));
}

#[test]
fn every_transition_starts_on_a_and_lands_on_b() {
    let names = tested();
    assert!(!names.is_empty(), "no transition preset selected");
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("transitions_gpu_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (still(0), still(1));
    let (a_id, b_id) = (AssetId::from_bytes([0x5a; 16]).to_string(), AssetId::from_bytes([0x5b; 16]).to_string());
    let (a_rev, b_rev) = (revision_of(&a), revision_of(&b));
    std::fs::write(dir.join("a.jpg"), &a).unwrap();
    std::fs::write(dir.join("b.jpg"), &b).unwrap();
    std::fs::write(dir.join("media.txt"), format!("{a_id}=a.jpg\n{b_id}=b.jpg\n")).unwrap();

    // A Stack holds at most 64 layers, so the presets render in batches,
    // each its own edit: segment 0 is deck A, segment 1 deck B, segment
    // 2 + i the batch's i-th transition.
    let mut frames = Vec::new();
    for (batch, chunk) in names.chunks(BATCH).enumerate() {
        let dump = dir.join(format!("frames{batch}"));
        std::fs::create_dir_all(&dump).unwrap();
        render_batch(&dir, &dump, chunk, [(&a_id, &a_rev), (&b_id, &b_rev)]);
        let (ref_a, ref_b) = (frame(&dump, 0), frame(&dump, SEG));
        let (ab, _) = difference(&ref_a, &ref_b);
        assert!(ab > 20.0, "the two stills render alike ({ab:.1}): the harness is not testing anything");
        for i in 0..chunk.len() {
            frames.push((dump.clone(), (i + 2) * SEG, ref_a.clone(), ref_b.clone()));
        }
    }
    let sheet_dir = std::env::var("TRANSITIONS_SHEET").ok().map(PathBuf::from);
    let mut sheet: Vec<u32> = Vec::new();
    let mut failures = Vec::new();
    for (name, (dump, base, ref_a, ref_b)) in names.iter().zip(&frames) {
        let (dump, base) = (dump.as_path(), *base);
        let (start, end) = (frame(dump, base), frame(dump, base + 8));
        let (m0, o0) = difference(&start, ref_a);
        let (m1, o1) = difference(&end, ref_b);
        if m0 > MEAN_TOLERANCE || o0 > OUTLIER_SHARE {
            failures.push(format!("{name}: mix 0 is not deck A (mean {m0:.2}, off {:.2}%)", o0 * 100.0));
        }
        if m1 > MEAN_TOLERANCE || o1 > OUTLIER_SHARE {
            failures.push(format!("{name}: mix 1 is not deck B (mean {m1:.2}, off {:.2}%)", o1 * 100.0));
        }
        if let Some(sheet_dir) = &sheet_dir {
            std::fs::create_dir_all(sheet_dir).unwrap();
            let mids = [frame(dump, base + 2), frame(dump, base + 4), frame(dump, base + 6)];
            let mut strip = vec![0u32; 3 * W * H];
            for (k, mid) in mids.iter().enumerate() {
                for y in 0..H {
                    strip[y * 3 * W + k * W..y * 3 * W + (k + 1) * W].copy_from_slice(&mid.data[y * W..(y + 1) * W]);
                }
            }
            write_jpeg(&sheet_dir.join(format!("{name}.jpg")), &strip, 3 * W, H);
            // The one-sheet view, at half size.
            for y in 0..H / 2 {
                for x in 0..3 * W / 2 {
                    sheet.push(strip[(y * 2) * 3 * W + x * 2]);
                }
            }
        }
    }
    if let Some(sheet_dir) = &sheet_dir {
        write_jpeg(&sheet_dir.join("all.jpg"), &sheet, 3 * W / 2, names.len() * H / 2);
        std::fs::write(sheet_dir.join("all.txt"), names.join("\n") + "\n").unwrap();
    }
    assert!(failures.is_empty(), "{} of {} transitions break the A -> B law:\n{}", failures.len(), names.len(), failures.join("\n"));
    let _ = std::fs::remove_dir_all(&dir);
}
