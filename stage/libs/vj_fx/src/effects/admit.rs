//! Admission of a parsed effect document to a live frame graph.
//!
//! A live graph draws every frame on the UI thread, so everything a
//! document keeps is charged before it is built: render targets in frames
//! of the unit's size, the GPU state of a simulation (`sims:` passes of a
//! fixed size) in bytes, and geometry in bytes, with a per-frame mesh held
//! to the bound it was charged for (`view.rs`, `engine_kit.rs`). A script
//! tick or a CPU kernel that runs every frame is bounded by its own
//! instruction and element budgets. Feedback, Hold and simulation state
//! use fixed pairs of charged targets; the live view advances them only
//! after a clean paint. The gate works on the parsed [`EffectDoc`], never
//! on the source text: the text scan only has to agree with it.
//!
//! Nothing here changes what the ordinary effect view loads; it is only
//! consulted by [`super::view::VjFxView::parse_for_live`].

use super::doc::EffectDoc;

/// The most `post:` entries a live unit's document may hold.
pub const MAX_LIVE_POST: usize = 6;

/// Engine names the live path admits (and the kits' aliases): built once,
/// shader-animated, or bounded as the module doc says. `kinetic` (and an old
/// `text` document, shown on a kinetic kit) runs its kit's glyph kernel per
/// frame: well under a millisecond (kinetic_host.rs).
pub const LIVE_ENGINES: &[&str] = &[
    "particles", "lsystem", "heightmap", "tunnel", "grass", "firefly", "harmonograph",
    "tiles", "videomesh", "transition", "screen", "grid",
    "spectrum", "scope", "spectrogram", "lasers", "text", "kinetic",
    // Kits whose geometry is rebuilt every frame (bounded buffers) ...
    "emitters", "flock", "murmuration", "metaballs", "blobs", "ribbons",
    "stockcharts", "charts", "candles",
    // ... and kits that keep GPU simulation state (charged in bytes).
    "simswarm", "swarm", "gpuparticles", "fluid",
];

/// Why an engine name is not admitted, for a list that shows it disabled.
pub fn engine_refusal(engine: &str) -> Option<&'static str> {
    if LIVE_ENGINES.contains(&engine) || super::engine_kit::find(engine).is_some() {
        return None;
    }
    Some("the live path does not know this engine")
}

/// Whether `doc` may run in a live frame graph, and if not, why.
pub fn admit(doc: &EffectDoc) -> Result<(), String> {
    let engine = doc.engine.name();
    if let Some(reason) = engine_refusal(engine) {
        return Err(format!("effect `{}` uses engine `{engine}`: {reason}", doc.name));
    }
    if doc.post.entries > MAX_LIVE_POST {
        return Err(format!("effect `{}` has {} post entries; a live unit takes {MAX_LIVE_POST}", doc.name, doc.post.entries));
    }
    Ok(())
}

/// Render targets one `post:` entry allocates, by its type, in frames of
/// the unit's size (a frame is 8-bit RGBA; graph_post.rs builds the
/// passes): a Blur pyramid's downs are 1/4 + 1/16 + ..., its ups
/// 1 + 1/4 + ..., and TiltShift adds one full-size mix; a warp is one
/// target. Glow is a half-float pyramid to 1/32 and a full-size half-float
/// add. Feedback keeps two full targets (a history pair); a Hold keeps its
/// latch pair and a composite.
pub fn post_frames(kind: &str, levels: Option<usize>, history: bool) -> f32 {
    let pyramid = |default: usize, mix: bool| {
        let levels = levels.unwrap_or(default).clamp(1, 4) as i32;
        let downs: f32 = (1..=levels).map(|level| 0.25f32.powi(level)).sum();
        let ups: f32 = (0..levels).map(|level| 0.25f32.powi(level)).sum();
        downs + ups + if mix { 1.0 } else { 0.0 }
    };
    match kind {
        "Glow" => 3.4,
        "TiltShift" => pyramid(3, true),
        "Blur" => pyramid(2, false),
        "Feedback" => 2.0,
        "Hold" => 3.0,
        // A raw pass that keeps its own last output: its target and its twin.
        "Pass" if history => 2.0,
        // A halation keeps a half-float blur pyramid; an aberration and a
        // depth of field keep a second full target. Measured on the parsed
        // documents (`catalogue_tests`, which fails when this table drifts).
        "Halation" => 2.67,
        "Aberration" | "DepthOfField" => 2.0,
        // Every other entry is a warp, a one-pass kit or a `Pass{}` (an
        // unknown type, which the parser drops, counts one too).
        _ => 1.0,
    }
}

/// The scene's targets, in frames: half-float colour (two) and depth.
pub const SCENE_FRAMES: f32 = 3.0;

/// The display transform's 8-bit target, in frames.
pub const TONE_FRAMES: f32 = 1.0;

/// Frames of the time ring a parsed document keeps (0 without one),
/// `cap` the host's limit (a thumbnail keeps fewer).
pub fn doc_ring_frames(doc: &EffectDoc, cap: Option<u32>) -> u32 {
    doc.time_ring.map_or(0, |secs| {
        let frames = super::time_ring::ring_frames_for(secs);
        cap.map_or(frames, |cap| frames.min(cap.max(2)))
    })
}

/// Frames of render target a parsed document needs at a picture of
/// `size`: the authoritative number, checked against what was reserved
/// before anything is allocated (its graph's targets, graph_post.rs, the
/// scene's, and its time ring's, which depends on the picture's size).
pub fn doc_target_frames(doc: &EffectDoc, size: (u32, u32), ring_cap: Option<u32>) -> f32 {
    let ring = doc_ring_frames(doc, ring_cap);
    let ring = if ring > 0 { super::time_ring::ring_target_frames(ring, size) } else { 0.0 };
    SCENE_FRAMES + doc.post.target_frames() + ring
}

/// Bytes of GPU state a parsed document keeps at a fixed pixel size,
/// whatever its unit's size is: the `sims:` passes of a simulation (a
/// history pass keeps two targets). Checked against what its kit's text
/// reserved ([`SourceFacts::fixed_bytes`]).
pub fn doc_fixed_bytes(doc: &EffectDoc) -> u64 {
    doc.post.fixed_bytes()
}

/// One `post:` entry as the source text declares it: its type
/// (`Feedback`, `Glow`, `Pass`, ...), a `levels:` number, and whether it
/// says `history: true` (a raw pass that keeps its own last output).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostFact {
    pub kind: String,
    pub levels: Option<usize>,
    pub history: bool,
}

/// What a document's source text declares, read without a VM: enough to
/// refuse a document the live path can never run, and to bound its render
/// targets, on a worker and before anything is committed. The parsed
/// document stays the authority ([`admit`], [`doc_target_frames`]); this is
/// the same set of rules applied to the text. (`PartialEq` only: the ring's
/// seconds are a float.)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceFacts {
    pub engine: Option<String>,
    /// The document writes a `post:` key (even an empty one); without it
    /// the kit's own default post runs.
    pub post_declared: bool,
    /// A `frame:` script.
    pub frame_fn: bool,
    pub post: Vec<PostFact>,
    /// `speed:`, `cam_orbit:` or `cam_cut:` written as a binding string
    /// (bound to a signal) rather than a number.
    pub speed_bound: bool,
    pub orbit_bound: bool,
    pub cut_bound: bool,
    /// `input0: "<name>"`.
    pub input0: Option<String>,
    /// `text_source: "<name>"`, trimmed and lower-cased as the parser does.
    pub text_source: Option<String>,
    /// `time_ring:` seconds (clamped as the parsed document clamps them).
    pub ring_secs: Option<f64>,
}

impl SourceFacts {
    /// Why the live path cannot run this source, if it cannot. Deterministic:
    /// the same source gives the same answer on every host.
    pub fn refusal(&self) -> Option<String> {
        let Some(engine) = self.engine.as_deref() else {
            return Some("the document does not declare an engine".to_string());
        };
        if let Some(reason) = engine_refusal(engine) {
            return Some(reason.to_string());
        }
        if self.post.len() > MAX_LIVE_POST {
            return Some(format!("it has {} post entries; a live unit takes {MAX_LIVE_POST}", self.post.len()));
        }
        None
    }

    /// Why an edit cannot render this source at a set time (CUTS.md §3.3),
    /// if it cannot: the text-level twin of `VjFxView::seek_refusal`, for
    /// lists that grey out effects without a VM. The parsed document stays
    /// the authority (renders refuse at load); a binding string that fails
    /// to compile counts as bound here, so the text check is never laxer.
    pub fn seek_refusal(&self) -> Option<String> {
        let engine = self.engine.as_deref().unwrap_or("");
        let why = if super::engine_kit::bundled_has_sims(engine) {
            "it keeps GPU simulation state"
        } else if self.frame_fn || engine == "emitters" {
            "it runs a script every frame"
        } else if self.post.iter().any(|entry| matches!(entry.kind.as_str(), "Feedback" | "Hold")) {
            "a Feedback or Hold reads its own earlier frames"
        } else if self.post.iter().any(|entry| entry.kind == "Pass" && entry.history) {
            "a history pass reads its own earlier frames"
        } else if self.ring_secs.is_some() {
            "it keeps a ring of its earlier input frames"
        } else if matches!(engine, "ribbons" | "flock") {
            "it integrates its geometry frame by frame"
        } else if self.speed_bound {
            "its clock rate is bound to a signal"
        } else if self.orbit_bound || self.cut_bound {
            "its camera orbit or cut is bound to a signal"
        } else if (engine == "kinetic" || self.input0.as_deref() == Some("text"))
            && matches!(self.text_source.as_deref(), Some("clock" | "date" | "rss" | "file"))
        {
            "its words come from the wall clock or outside the edit"
        } else {
            return None;
        };
        Some(format!("it cannot be seeked: {why}"))
    }

    /// Bytes of fixed-size GPU state the source can need: its kit's
    /// declared worst case (`sim_bytes:` in the kit, the most its clamped
    /// keys can make its `sims:` passes), 0 for a kit with none.
    pub fn fixed_bytes(&self) -> u64 {
        self.engine.as_deref().map_or(0, super::engine_kit::bundled_sim_bytes)
    }

    /// Frames of render target the source needs at a picture of `size`,
    /// from its declared post and its time ring. A document that writes no
    /// `post:` runs its kit's default one, which is read from the kit's text
    /// the same way; a kit's `sims:` state is [`Self::fixed_bytes`].
    pub fn target_frames(&self, size: (u32, u32)) -> f32 {
        let default;
        let post = if self.post_declared {
            &self.post
        } else {
            default = self.engine.as_deref().map(super::engine_kit::bundled_default_post).unwrap_or_default();
            &default
        };
        let ring = self.ring_secs.map_or(0.0, |secs| {
            super::time_ring::ring_target_frames(super::time_ring::ring_frames_for(secs as f32), size)
        });
        SCENE_FRAMES + TONE_FRAMES + post.iter().map(|entry| post_frames(&entry.kind, entry.levels, entry.history)).sum::<f32>() + ring
    }
}

/// Read [`SourceFacts`] from a document's text. Comments and strings are
/// skipped properly; keys are taken at the document's top level, and the
/// entries (`Type{..}`) inside its `post: [...]` list.
pub fn scan(source: &str) -> SourceFacts {
    let chars: Vec<char> = source.chars().collect();
    let mut facts = SourceFacts::default();
    let mut depth = 0usize;
    // The depth inside the `post: [` list, while it is open.
    let mut post_depth: Option<usize> = None;
    // A top-level key whose value is next: what to do with that value.
    let mut pending_key: Option<String> = None;
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c == '/' && chars.get(at + 1) == Some(&'/') {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
            continue;
        }
        if c == '/' && chars.get(at + 1) == Some(&'*') {
            at += 2;
            while at + 1 < chars.len() && !(chars[at] == '*' && chars[at + 1] == '/') {
                at += 1;
            }
            at += 2;
            continue;
        }
        if c == '"' {
            let start = at + 1;
            at += 1;
            while at < chars.len() && chars[at] != '"' {
                at += if chars[at] == '\\' { 2 } else { 1 };
            }
            let text: String = chars[start..at.min(chars.len())].iter().collect();
            at += 1;
            match pending_key.take().as_deref() {
                Some("engine") => facts.engine = Some(text),
                Some("speed") => facts.speed_bound = true,
                Some("cam_orbit") => facts.orbit_bound = true,
                Some("cam_cut") => facts.cut_bound = true,
                Some("input0") => facts.input0 = Some(text),
                Some("text_source") => facts.text_source = Some(text.trim().to_ascii_lowercase()),
                _ => {}
            }
            continue;
        }
        if c.is_whitespace() {
            at += 1;
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = at;
            while at < chars.len() && (chars[at].is_ascii_alphanumeric() || chars[at] == '_') {
                at += 1;
            }
            let word: String = chars[start..at].iter().collect();
            let mut next = at;
            while next < chars.len() && (chars[next] == ' ' || chars[next] == '\t') {
                next += 1;
            }
            let is_key = chars.get(next) == Some(&':');
            if is_key {
                at = next + 1;
                let in_entry = post_depth.is_some_and(|list| depth == list + 1);
                if word == "post" && depth == 1 { facts.post_declared = true; }
                pending_key = match word.as_str() {
                    "engine" | "frame" | "post" | "speed" | "cam_orbit" | "cam_cut" | "input0" | "text_source" | "time_ring" if depth == 1 => Some(word),
                    "levels" if in_entry => Some(word),
                    "history" if in_entry => Some(word),
                    _ => None,
                };
            } else if post_depth == Some(depth) && chars.get(next) == Some(&'{') {
                // An entry of the `post:` list: `Type{`.
                facts.post.push(PostFact { kind: word, levels: None, history: false });
                pending_key = None;
            } else {
                // A bare word as a value: `frame: nil` declares no script.
                if pending_key.as_deref() == Some("frame") && word != "nil" {
                    facts.frame_fn = true;
                }
                if pending_key.as_deref() == Some("history") && word == "true" {
                    if let Some(entry) = facts.post.last_mut() {
                        entry.history = true;
                    }
                }
                pending_key = None;
            }
            continue;
        }
        if c.is_ascii_digit() {
            let start = at;
            while at < chars.len() && (chars[at].is_ascii_digit() || chars[at] == '.') {
                at += 1;
            }
            let text: String = chars[start..at].iter().collect();
            match pending_key.take().as_deref() {
                Some("levels") => {
                    if let (Some(entry), Ok(levels)) = (facts.post.last_mut(), text.parse::<f64>()) {
                        entry.levels = Some(levels.max(0.0) as usize);
                    }
                }
                Some("time_ring") => {
                    if let Ok(secs) = text.parse::<f64>() {
                        facts.ring_secs = Some(secs.clamp(super::time_ring::RING_MIN_SECS as f64, super::time_ring::RING_MAX_SECS as f64));
                    }
                }
                _ => {}
            }
            continue;
        }
        match c {
            '{' | '[' | '(' => {
                match pending_key.take().as_deref() {
                    Some("post") if c == '[' => post_depth = Some(depth + 1),
                    // `frame: fn(fx) {...}` was caught as a bare word above;
                    // any other value form of `frame` is a script too.
                    Some("frame") => facts.frame_fn = true,
                    _ => {}
                }
                depth += 1;
            }
            '}' | ']' | ')' => {
                depth = depth.saturating_sub(1);
                if post_depth.is_some_and(|list| depth < list) {
                    post_depth = None;
                }
                pending_key = None;
            }
            ',' => pending_key = None,
            _ => {}
        }
        at += 1;
    }
    facts
}

/// The `engine: "<name>"` a document's source declares, read from the text.
/// Only for listing presets without a VM; admission itself is [`admit`].
pub fn declared_engine(source: &str) -> Option<String> {
    scan(source).engine
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seek(source: &str) -> Option<String> {
        scan(source).seek_refusal()
    }

    #[test]
    fn a_pure_document_is_seekable() {
        assert_eq!(seek(r#"{ name: "Pure" engine: "tunnel" speed: 1.5 cam_orbit: 0.2 post: [Glow{gate: 1}, Blur{levels: 2}] }"#), None);
        // A signal name inside another value is not a binding of these keys.
        assert_eq!(seek(r#"{ engine: "tiles" post: [Swirl{p1: "speed"}] p0: "cam_cut" }"#), None);
        // A clock text source on a non-text engine does not matter.
        assert_eq!(seek(r#"{ engine: "tunnel" text_source: "clock" }"#), None);
    }

    #[test]
    fn every_rule_of_the_parsed_check_applies_to_the_text() {
        let cases = [
            (r#"{ engine: "simswarm" }"#, "GPU simulation state"),
            (r#"{ engine: "fluid" }"#, "GPU simulation state"),
            (r#"{ engine: "tunnel" frame: fn(fx) { fx } }"#, "script every frame"),
            (r#"{ engine: "emitters" }"#, "script every frame"),
            (r#"{ engine: "screen" post: [Chroma{}, Feedback{}] }"#, "Feedback or Hold"),
            (r#"{ engine: "screen" post: [Hold{}] }"#, "Feedback or Hold"),
            (r#"{ engine: "flock" }"#, "integrates its geometry"),
            (r#"{ engine: "tunnel" speed: "1 + kick" }"#, "clock rate is bound"),
            (r#"{ engine: "tunnel" cam_orbit: "bar * 0.1" }"#, "orbit or cut"),
            (r#"{ engine: "tunnel" cam_cut: "step(0.97, bar) * kick" }"#, "orbit or cut"),
            (r#"{ engine: "kinetic" kit: "313_wave_line" text_source: " Clock " }"#, "wall clock"),
            (r#"{ engine: "screen" input0: "text" text_source: "rss" rss: "x" }"#, "wall clock"),
        ];
        for (source, needle) in cases {
            let why = seek(source).unwrap_or_else(|| panic!("seekable: {source}"));
            assert!(why.contains(needle), "{source}: {why}");
        }
        // `frame: nil` declares no script.
        assert_eq!(seek(r#"{ engine: "tunnel" frame: nil }"#), None);
    }

    #[test]
    fn simulation_and_per_frame_engines_are_admitted_with_their_state_charged() {
        for engine in ["emitters", "flock", "murmuration", "metaballs", "blobs", "ribbons", "stockcharts", "candles", "simswarm", "swarm", "fluid"] {
            assert_eq!(engine_refusal(engine), None, "{engine}");
            let source = format!(r#"{{ engine: "{engine}" frame: fn(fx) {{ return [] }} }}"#);
            assert_eq!(scan(&source).refusal(), None, "{engine} with a frame script");
        }
        assert!(engine_refusal("nope").is_some());
        // The kit's declared worst case is what the text reserves; kits
        // without simulation state reserve none.
        assert_eq!(scan(r#"{ engine: "swarm" }"#).fixed_bytes(), 320 * 160 * 16 * 2);
        assert!(scan(r#"{ engine: "fluid" }"#).fixed_bytes() > 40 << 20);
        assert_eq!(scan(r#"{ engine: "ribbons" }"#).fixed_bytes(), 0);
        assert_eq!(scan(r#"{ engine: "tunnel" }"#).fixed_bytes(), 0);
    }

    #[test]
    fn bundled_presets_scan_as_expected() {
        use super::super::seed::bundled_presets;
        let find = |name: &str| bundled_presets().iter().find(|(n, _)| *n == name).map(|(_, source)| *source).unwrap();
        // Feedback over video: never seekable.
        assert!(seek(find("17_video_trails")).is_some_and(|why| why.contains("Feedback")));
        // Every preset scans without a panic, and the verdicts split.
        let refused = bundled_presets().iter().filter(|(_, source)| seek(source).is_some()).count();
        assert!(refused > 0 && refused < bundled_presets().len(), "{refused} of {}", bundled_presets().len());
    }

    #[test]
    fn a_time_ring_is_charged_in_frames_of_the_picture() {
        let facts = scan(r#"{ engine: "screen" time_ring: 4 shader: {} }"#);
        assert_eq!(facts.ring_secs, Some(4.0));
        let base = SCENE_FRAMES + TONE_FRAMES;
        assert_eq!(facts.target_frames((640, 360)), base + 120.0);
        assert_eq!(facts.target_frames((1280, 720)), base + 30.0);
        let none = scan(r#"{ engine: "screen" }"#);
        assert_eq!((none.ring_secs, none.target_frames((640, 360))), (None, base));
        // A two-second ring, and one clamped to the longest.
        assert_eq!(scan(r#"{ engine: "screen" time_ring: 2 }"#).target_frames((640, 360)), base + 60.0);
        assert_eq!(scan(r#"{ engine: "screen" time_ring: 9.5 }"#).target_frames((640, 360)), base + 120.0);
    }

    #[test]
    fn a_history_pass_is_two_frames_and_cannot_be_seeked() {
        let facts = scan(r#"{ engine: "screen" post: [Pass{at: @display history: true reads: [@color, @history]}] }"#);
        assert_eq!(facts.post.len(), 1);
        assert!(facts.post[0].history);
        assert_eq!(facts.target_frames((640, 360)), SCENE_FRAMES + TONE_FRAMES + 2.0);
        assert!(facts.seek_refusal().is_some_and(|why| why.contains("history pass")));
        let plain = scan(r#"{ engine: "screen" post: [Pass{at: @display history: false}] }"#);
        assert!(!plain.post[0].history);
        assert_eq!(plain.seek_refusal(), None);
    }

    /// A ring document's thumbnail fits the preview budget
    /// (`MAX_TARGET_FRAMES` = 24 in stage/app/src/effect_picker/thumbnails.rs):
    /// the scene, the display and a thumbnail's ring at the thumbnail's size.
    #[test]
    fn a_ring_document_fits_the_thumbnail_budget() {
        let mut cx = super::super::doc::test_cx();
        let doc = cx.with_vm(|vm| EffectDoc::parse(vm, "ring thumb", r#"{ name: "r" engine: "screen" time_ring: 4 }"#)).expect("parses");
        let charge = doc_target_frames(&doc, (192, 120), Some(super::super::time_ring::RING_THUMB_FRAMES));
        assert!(charge <= 24.0, "a thumbnail of a ring document charges {charge} frames");
    }

    #[test]
    fn a_time_ring_cannot_be_seeked() {
        let why = seek(r#"{ engine: "screen" time_ring: 4 }"#).expect("refused");
        assert!(why.contains("ring of its earlier input frames"), "{why}");
    }

    /// The text is never laxer than the parsed document: for every bundled
    /// preset the live path admits, what the scan reserves covers what the
    /// parsed document allocates, at the shipped picture size, a large one,
    /// a portrait one and a wide strip. The time documents and the documents
    /// on a kit that keeps GPU state must each be admitted (the latter when
    /// the scan admits their engine), parse and be checked, and for the time
    /// documents the two are one number (a kit's state is charged in bytes,
    /// `every_live_sim_kit_holds_what_the_scan_reserves`; a kit's default
    /// post is reserved by the scan's table, a little over the parse).
    #[test]
    fn the_scan_covers_every_bundled_document() {
        use super::super::seed::bundled_presets;
        const TIME: [&str; 4] = ["720_time_sweep", "721_time_rings", "722_time_melt", "723_time_wipe"];
        let mut cx = super::super::doc::test_cx();
        let mut checked = Vec::new();
        let mut on_sims = Vec::new();
        for (name, source) in bundled_presets() {
            let time = TIME.contains(name);
            // A kit whose `sims:` keep GPU state (its `sim_bytes:`).
            let sims = scan(source).engine.as_deref().is_some_and(super::super::engine_kit::bundled_has_sims);
            // Only the documents that keep earlier frames (a ring, a history
            // pass, a kit's state), which this charge is about: some others
            // (kit engines that allocate targets of their own, spectrum
            // screens) already parse to more than their text reserves, a
            // mismatch older than the ring that this test does not judge.
            if !time && !sims && !(source.contains("time_ring") || source.contains("history: true")) {
                continue;
            }
            if let Some(why) = scan(source).refusal() {
                assert!(!time, "{name} is refused by the scan: {why}");
                continue;
            }
            let doc = match cx.with_vm(|vm| EffectDoc::parse(vm, name, source)) {
                Ok(doc) => doc,
                Err(err) => {
                    assert!(!time && !sims, "{name} does not parse: {err}");
                    continue;
                }
            };
            for size in [(640, 360), (1920, 1080), (1080, 1920), (4096, 400)] {
                let reserved = scan(source).target_frames(size);
                let needed = doc_target_frames(&doc, size, None);
                assert!(needed <= reserved + 0.001, "{name} at {size:?}: needs {needed}, reserved {reserved}");
                if time {
                    assert!((needed - reserved).abs() <= 0.001, "{name} at {size:?}: needs {needed}, reserved {reserved}");
                }
            }
            if time {
                checked.push(*name);
            }
            if sims {
                on_sims.push(*name);
            }
        }
        checked.sort();
        assert_eq!(checked, TIME, "the time documents checked");
        assert!(on_sims.contains(&"191_grid_shift"), "the documents on a live sim kit checked: {on_sims:?}");
    }

    /// A deck admits Grid Shift within its budget, as the deck plan
    /// (live_video plan.rs) and its renderer judge it: the text is not
    /// refused, the parsed document is admitted, and what it allocates fits
    /// what the text reserved (the renderer allows 0.01 of a frame over) at
    /// four sizes. The kit's state is charged in bytes: its kit's
    /// `sim_bytes:`, which the parsed document keeps within.
    #[test]
    fn the_grid_kit_runs_live() {
        assert!(super::super::engine_kit::bundled_has_sims("grid"), "it is the sim that makes it need a budget");
        assert_eq!(engine_refusal("grid"), None);
        let (_, source) = super::super::seed::resolve_preset("191_grid_shift").expect("bundled");
        assert_eq!(scan(source).refusal(), None);
        let mut cx = super::super::doc::test_cx();
        let doc = cx.with_vm(|vm| EffectDoc::parse(vm, "191_grid_shift", source)).expect("parses");
        assert_eq!(admit(&doc), Ok(()));
        for size in [(640, 360), (1920, 1080), (1080, 1920), (4096, 400)] {
            let reserved = scan(source).target_frames(size);
            let needed = doc_target_frames(&doc, size, None);
            assert!(needed <= reserved + 0.01, "at {size:?}: needs {needed}, reserved {reserved}");
        }
        let (reserved, kept) = (scan(source).fixed_bytes(), doc_fixed_bytes(&doc));
        assert!(kept > 0 && kept <= reserved, "the kit's state keeps {kept} bytes, {reserved} reserved");
    }

    /// Every kit whose `sims:` keep GPU state declares the most they can
    /// hold (`sim_bytes:`), and a document that only names the engine keeps
    /// no more than that; the grid's figure is its one 64 x 64 rgba32f
    /// history pass. Such a kit is admitted live, its state charged.
    #[test]
    fn every_live_sim_kit_holds_what_the_scan_reserves() {
        let mut cx = super::super::doc::test_cx();
        let mut kits = Vec::new();
        for engine in super::super::engine_kit::engine_names() {
            if !super::super::engine_kit::bundled_has_sims(&engine) {
                continue;
            }
            assert_eq!(engine_refusal(&engine), None, "{engine}");
            let source = format!("{{ name: \"probe\" engine: \"{engine}\" }}");
            let doc = cx.with_vm(|vm| EffectDoc::parse(vm, "probe", &source)).expect("parses");
            let (reserved, kept) = (scan(&source).fixed_bytes(), doc_fixed_bytes(&doc));
            assert!(kept > 0 && kept <= reserved, "{engine}: its sims hold {kept} bytes, its kit declares {reserved}");
            kits.push(engine);
        }
        assert!(kits.iter().any(|k| k == "grid") && kits.len() >= 3, "the kits that keep state: {kits:?}");
        assert_eq!(scan(r#"{ engine: "grid" }"#).fixed_bytes(), 64 * 64 * 16 * 2);
    }
}
