//! Text3D layers on the real GPU, through `makepad-motion` in a hidden
//! window: every preset draws (not the empty background), moves, gives
//! byte-identical frames on a second run, and is seekable (frame n drawn
//! alone equals frame n drawn after an earlier one). Needs a GPU and a window server:
//!
//! `cargo test --release -p makepad-motion-draw --features packs,scene3d --test text3d_pixels`

use std::path::PathBuf;
use std::process::Command;

fn run(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_makepad-motion"))
        .args(args)
        .env("MAKEPAD_HIDE_WINDOWS", "1")
        .output()
        .expect("makepad-motion runs");
    let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "makepad-motion {args:?} failed:\n{text}");
    text
}

fn hashes(out: &str) -> Vec<String> {
    out.lines().filter(|l| l.starts_with("frame ")).map(|l| l.split_whitespace().nth(2).unwrap().to_string()).collect()
}

#[test]
fn text3d_presets_draw_move_repeat_and_seek() {
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("motion_text3d_{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    let frames = |doc: &PathBuf, at: &str, tag: &str| hashes(&run(&["frames", &doc.to_string_lossy(), "--at", at, "--width", "320", "--out", &out.join(tag).to_string_lossy()]));
    use makepad_motion::text3d::{presets, Family};
    for p in presets() {
        let preset = p.name.as_str();
        // Figures for the number faces (a reel only turns for digits).
        let words = if p.family == Family::Number { "57.9" } else { "MOVE TYPE" };
        let doc = out.join(format!("{preset}.splash"));
        std::fs::write(&doc, format!("use mod.motion.*; Motion{{size: vec2(640, 360) duration: 4.0 layers: [Text3D{{preset: @{preset} text: \"{words}\" background: #101418}}]}}")).unwrap();
        let blank = out.join(format!("{preset}_blank.splash"));
        // The same scene without its words: the background, floor and props.
        std::fs::write(&blank, format!("use mod.motion.*; Motion{{size: vec2(640, 360) duration: 4.0 layers: [Text3D{{preset: @{preset} text: \".\" background: #101418}}]}}")).unwrap();
        let a = frames(&doc, "0.1,2.5", &format!("{preset}_a"));
        let b = frames(&doc, "0.1,2.5", &format!("{preset}_b"));
        let alone = frames(&doc, "2.5", &format!("{preset}_c"));
        let empty = frames(&blank, "2.5", &format!("{preset}_d"));
        assert_eq!(a, b, "{preset}: two runs differ");
        assert_eq!(alone[0], a[1], "{preset}: not seekable");
        assert_ne!(a[0], a[1], "{preset}: does not move");
        assert_ne!(a[1], empty[0], "{preset}: draws no words");
    }
}
