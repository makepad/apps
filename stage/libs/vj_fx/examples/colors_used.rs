//! COLOURS USED — which of its four colours each effect document draws
//! with, found by rendering it, never by reading it.
//!
//!   MAKEPAD_HIDE_WINDOWS=1 cargo run --release -p makepad-stage-vj-fx --example colors_used
//!
//! renders every document in the workspace's `resources/effects/` offscreen
//! and writes `resources/effects/colors_used.txt`, the table this library
//! compiles in (`effects/colors_used.rs`) so a palette panel can dim the
//! colours an effect does not use. Run it again whenever the documents
//! change; the library's `colors_used` tests fail while a document has no
//! line.
//!
//! THE MEASUREMENT. A document is loaded into twelve hidden effect views
//! that step in lockstep on the host-driven clock the console's thumbnail
//! baker uses (donors/vj/src/fx_thumbs.rs), at the thumbnail's offscreen
//! size, 768x480 physical pixels. Six of them run with no picture bound
//! under the effect (the runtime's own animated stand-in, as a deck plays
//! an effect), six with a picture under it (the baker's vivid test card, as
//! an effect slot plays over a deck). In each six, two draw with the
//! document's own four colours, and four with one colour replaced by the
//! corner of the colour cube farthest from it; everything else is equal:
//! the same document, the same seed, the same steps, the same music. The
//! two alike are the noise floor: what rendering the same thing twice
//! changes.
//!
//! Twenty moments are captured, from 0.53 s to 19.77 s of document time
//! (`colors_used::schedule`, where a test holds them to the clock the
//! documents read): a step after a beat (the pulse high) or in the middle
//! of one (the pulse low), on every beat of the bar both ways, on the first
//! beat of a four-bar phrase both ways, in both halves of an eight-bar
//! cycle and past a 32-beat growth sweep. The music bed
//! (effects/audio_bed.rs) plays throughout, and for the three frames
//! leading into each capture the signals a document reads are held at
//! fixed levels: every onset, level and form signal high before an
//! on-beat capture, low before a mid-beat one, so a colour that shows only
//! on a hit, and one that a hit hides, are both seen.
//!
//! The words change twice, as a show's do: after beat 8 every text channel
//! the tool feeds gets longer lines (letters are born), after beat 24
//! shorter ones (letters are dropped), and captures land on the frame each
//! new text arrives and through the one and a half beats after it, so a
//! colour drawn only while text is in flight is seen. Documents whose
//! picture carries state from frame to frame draw every step of 1/30 s;
//! documents that show text draw on the first step of every beat, where a
//! new pick is laid out and stamped; the rest are advanced on the CPU and
//! drawn only at the moments.
//!
//! A pixel CHANGED when replacing a colour moves one of its channels at
//! least [`LEVEL`] of 255 further than the noise floor moves that same
//! pixel. A colour is USED when, at some moment, in either state, more
//! than [`AREA`] pixels changed, plus twice the pixels the noise floor
//! itself moved by that much. A document whose own picture was one flat
//! colour at every moment (a shader that did not compile) is unmeasured.
//!
//! Each line of the table ends in the digest of the text it measured
//! (`colors_used::text_digest`): the library answers a document by the
//! digest of its own text, and its tests fail while a document on disk has
//! no line for the text it has now.
//!
//! Environment:
//! * `COLORS_USED_STALE=1` — only the documents with no line for the text
//!   they have now; the others keep their lines.
//! * `COLORS_USED_ONLY=a,b` — only the documents whose name contains one
//!   of the fragments; no table is written unless `COLORS_USED_OUT` is set.
//! * `COLORS_USED_OUT=<file>` — where the table goes. A document this run
//!   does not measure keeps the line that file already has for it.
//! * `COLORS_USED_RAW=<file>` — the raw counts, one line a document, text
//!   digest, state and moment, kept on disk. Read first: an interrupted run
//!   resumes, a document the file already holds for the text it has now is
//!   not measured again, and the table is decided from every document it
//!   holds. Unset, the counts live for the one run. Delete the file when
//!   the tool's moments or thresholds change.
//! * `COLORS_USED_DECIDE=1` — decide from `COLORS_USED_RAW` alone.
//! * `COLORS_USED_SHOTS=<dir>` — each view's twenty captures as a JPEG.
//!
//! The parity gate (an engine change that must not change a picture): the
//! same 20 moments x 12 views, kept losslessly and compared.
//! * `COLORS_USED_PIXELS=<dir>` — each document's twelve sheets, compressed,
//!   as `<dir>/<stem>.px` (LZ4: about the size of the pictures' detail).
//! * `COLORS_USED_COMPARE=<dir>` — compare each document with the sheets a
//!   run of another binary kept there: a line per document in
//!   `COLORS_USED_VERDICT` (default `<dir>/verdict.txt`), `PASS` when no
//!   channel of any pixel moved more than [`PARITY_LSB`], else `FAIL` with
//!   the largest move, the pixels over, and the worst view and moment (a
//!   cell either side captured as nothing, a missed capture, is counted
//!   apart and not compared); with
//!   `COLORS_USED_SHOTS` also that cell before and after as JPEG.
//!   `NOREF` when nothing was kept, or the kept sheets are unreadable or
//!   of an older layout (the reason follows; keep them again).
//! Either mode writes no table unless `COLORS_USED_OUT` names one.
//!
//! Run it hidden, muted and on scratch data, like any tool that starts the
//! effect runtime: `MAKEPAD_HIDE_WINDOWS=1 MAKEPAD_MUTE=1 VJ_ARTNET_DISABLE=1`
//! and `VJ_FX_ORIGIN` / `VJ_ASSET_ROOT` pointed at a scratch directory.
//! Use a native HAL GPU; MAKEPAD_HAL_BACKEND=headless cannot measure colours.

// Native tool rig uses std clocks and files outside the web application.
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]
use makepad_widgets::*;

// The effects library itself, and in it the table's form, the text digest
// and the moments the tool shares with the lookup.
use makepad_stage_vj_fx::effects;
use makepad_stage_vj_fx::effects::colors_used;

app_main!(App);

script_mod! {
    use mod.prelude.widgets.*

    load_all_resources() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.inner_size: vec2(320, 200)
                body +: {
                    app_view := SolidView{
                        width: Fill
                        height: Fill
                        draw_bg +: {color: #x05060a}
                        probe := mod.widgets.ColorProbe{}
                    }
                }
            }
        }
    }
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
    #[rust]
    started: bool,
    #[rust]
    frame: NextFrame,
}

impl MatchEvent for App {}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        makepad_widgets::script_mod(vm);
        makepad_stage_vj_fx::script_mod(vm);
        crate::probe::script_mod(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
        if !self.started {
            self.started = true;
            // Run hidden (`MAKEPAD_HIDE_WINDOWS=1`), it keeps out of the Dock too.
            if std::env::var_os("MAKEPAD_HIDE_WINDOWS").is_some() {
                cx.show_in_dock(false);
            }
            let config = probe::Config::from_env();
            if config.decide_only {
                probe::decide_and_write(&config);
                cx.quit();
                return;
            }
            assert_ne!(cx.gpu_backend(), GpuBackend::Headless,
                "colour measurement requires a real HAL GPU with MAKEPAD_HIDE_WINDOWS=1");
            let docs = probe::load_docs(&config);
            log!("colors_used: {} documents to measure", docs.len());
            let widget = self.ui.widget(cx, ids!(probe));
            if let Some(mut probe) = widget.borrow_mut::<probe::ColorProbe>() {
                probe.start(cx, docs, config);
            }
            self.frame = cx.new_next_frame();
        }
        if self.frame.is_event(event).is_some() {
            self.frame = cx.new_next_frame();
            let widget = self.ui.widget(cx, ids!(probe));
            let finished = widget.borrow::<probe::ColorProbe>().is_some_and(|p| p.finished());
            if finished {
                log!("colors_used: done");
                cx.quit();
            }
        }
    }
}

mod probe {
    use super::effects;
    use makepad_audio_reactive::bed::BedPlayer;
    use makepad_audio_reactive::AudioFrame;
    use super::effects::shaders::DrawVjFxPresent;
    use super::effects::text_feed::{TextFeed, TextOverride};
    use super::effects::VjFxView;
    use super::colors_used::schedule::{self, HOLD_STEPS, MOMENT_STEPS, TEXT_CHANGE_STEPS};
    use super::colors_used::{parse_table, text_digest};
    use makepad_widgets::*;
    use std::collections::{BTreeMap, HashSet};
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Instant;
    use makepad_widgets::makepad_platform::ReadbackError;

    script_mod! {
        use mod.prelude.widgets_internal.*
        use mod.widgets.*

        mod.widgets.ColorProbeBase = #(ColorProbe::register_widget(vm))
        mod.widgets.ColorProbe = set_type_default() do mod.widgets.ColorProbeBase{
            width: 4
            height: 4
            fx0: mod.widgets.VjFxView{ composite: false }
            fx1: mod.widgets.VjFxView{ composite: false }
            fx2: mod.widgets.VjFxView{ composite: false }
            fx3: mod.widgets.VjFxView{ composite: false }
            fx4: mod.widgets.VjFxView{ composite: false }
            fx5: mod.widgets.VjFxView{ composite: false }
            fx6: mod.widgets.VjFxView{ composite: false }
            fx7: mod.widgets.VjFxView{ composite: false }
            fx8: mod.widgets.VjFxView{ composite: false }
            fx9: mod.widgets.VjFxView{ composite: false }
            fx10: mod.widgets.VjFxView{ composite: false }
            fx11: mod.widgets.VjFxView{ composite: false }
        }
    }

    /// Views per document: two states (no picture under it, a picture under
    /// it) of six (the own colours twice, then each colour replaced).
    pub const VIEWS: usize = 12;
    const PER_STATE: usize = 6;
    const STATES: [&str; 2] = ["bare", "over"];
    /// The thumbnail's offscreen render, in physical pixels (the console's
    /// fx_thumbs.rs SLOT_W x SLOT_H), copied 1:1 into a cell of the view's
    /// sheet.
    const CELL_W: usize = 768;
    const CELL_H: usize = 480;
    /// The captured moments (`colors_used::schedule::MOMENT_STEPS`).
    const MOMENTS: usize = MOMENT_STEPS.len();
    const SHEET_COLS: usize = 4;
    const SHEET_W: usize = CELL_W * SHEET_COLS;
    const SHEET_H: usize = CELL_H * MOMENTS.div_ceil(SHEET_COLS);
    /// The document time one step moves, the thumbnail's frame step: at
    /// 120 BPM a fifteenth of a beat (`schedule::STEPS_PER_BEAT`).
    const FRAME_STEP: f64 = 1.0 / 30.0;
    /// The crossfader a transition sees over each moment's run: the middle
    /// of the fade often, both ends of it now and then.
    const MIX: [f32; MOMENTS] = [
        0.25, 0.4, 0.5, 0.6, 0.75, 0.35, 0.5, 0.65, 0.15, 0.45, 0.55, 0.5, 0.85, 0.3, 0.5, 0.7, 0.4, 0.6, 0.5, 0.2,
    ];
    /// Draws before the clock starts (fx_thumbs.rs WARMUP_DRAWS). The warmup
    /// then goes on until every shader the document drew with has compiled:
    /// this platform compiles shaders in the background and skips a draw
    /// whose shader is not ready, so a capture taken sooner shows the
    /// cleared ground and nothing else.
    const WARMUP_DRAWS: u32 = 3;
    /// Paints the warmup waits for the compiles; a shader still not ready
    /// then is taken for one that failed and waited for no more.
    const COMPILE_WAIT_PAINTS: u32 = 1200;
    /// A document still drawing after this many paints is given up on.
    const MAX_PAINTS: u32 = 4000;

    /// A channel changed by at least this many of 255 levels beyond the
    /// noise floor counts: over the one-level rounding two renders may
    /// differ by, and near the smallest step an eye finds on a dark ground.
    pub const LEVEL: u32 = 3;
    /// The changed pixels (beyond twice the noise floor's own) that make a
    /// colour used: a 4x4 patch of the 768x480 frame, about the size of one
    /// spark, so a colour that shows faintly or small is still used.
    pub const AREA: u32 = 16;
    /// The difference thresholds counted, in 255ths; [`LEVEL`] is one.
    const LEVELS: [u32; 4] = [1, 3, 8, 24];

    #[derive(Default)]
    pub struct Config {
        pub only: Vec<String>,
        pub stale: bool,
        pub out: Option<PathBuf>,
        pub raw: Option<PathBuf>,
        pub shots: Option<PathBuf>,
        pub decide_only: bool,
        pub pixels: Option<PathBuf>,
        pub compare: Option<PathBuf>,
        pub verdict: Option<PathBuf>,
    }

    impl Config {
        pub fn from_env() -> Config {
            let path = |key: &str| std::env::var(key).ok().filter(|v| !v.trim().is_empty()).map(PathBuf::from);
            let only: Vec<String> = std::env::var("COLORS_USED_ONLY")
                .ok()
                .map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                .unwrap_or_default();
            let pixels = path("COLORS_USED_PIXELS");
            let compare = path("COLORS_USED_COMPARE");
            let parity = pixels.is_some() || compare.is_some();
            let out = path("COLORS_USED_OUT").or_else(|| (only.is_empty() && !parity).then(table_path));
            let verdict = path("COLORS_USED_VERDICT").or_else(|| compare.as_ref().map(|d| d.join("verdict.txt")));
            Config {
                only,
                stale: std::env::var("COLORS_USED_STALE").is_ok_and(|v| v == "1"),
                out,
                raw: path("COLORS_USED_RAW"),
                shots: path("COLORS_USED_SHOTS"),
                decide_only: std::env::var("COLORS_USED_DECIDE").is_ok_and(|v| v == "1"),
                pixels,
                compare,
                verdict,
            }
        }
    }

    /// The workspace's documents, where the library compiles them in from.
    fn effects_dir() -> PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/effects")
    }

    fn table_path() -> PathBuf {
        effects_dir().join("colors_used.txt")
    }

    /// The lines the table file `path` holds now: stem to row and digest.
    fn table_lines(path: Option<&PathBuf>) -> BTreeMap<String, (Option<[bool; 4]>, u64)> {
        let text = path.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        parse_table(&text).into_iter().map(|(stem, used, digest)| (stem.to_string(), (used, digest))).collect()
    }

    fn table_line(name: &str, used: Option<[bool; 4]>, digest: u64) -> String {
        let flags = match used {
            Some(used) => used.iter().map(|u| if *u { "1" } else { "0" }).collect::<Vec<_>>().join(" "),
            None => "- - - -".to_string(),
        };
        format!("{name} {flags} {digest:016x}")
    }

    /// Every document on disk, sorted by stem, narrowed by `only`, and by
    /// `stale` to those with no line in the table for the text they have.
    pub fn load_docs(config: &Config) -> Vec<(String, String)> {
        let mut docs = Vec::new();
        if let Ok(entries) = std::fs::read_dir(effects_dir()) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("splash") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
                if let Ok(source) = std::fs::read_to_string(&path) {
                    docs.push((stem, source));
                }
            }
        }
        docs.sort_by(|a, b| a.0.cmp(&b.0));
        if !config.only.is_empty() {
            docs.retain(|(n, _)| config.only.iter().any(|w| n.contains(w.as_str())));
        }
        if config.stale {
            let lines = table_lines(config.out.as_ref());
            docs.retain(|(n, source)| lines.get(n).map(|(_, digest)| *digest) != Some(text_digest(source)));
        }
        docs
    }

    // -- the signals held before a capture ---------------------------------

    /// Every onset, level and form signal high: what a document shows on a
    /// hit.
    fn hit_levels(b: &mut AudioFrame) {
        b.levels = [0.9, 1.0, 0.8, 0.8];
        b.hit = vec4(1.0, 1.0, 1.0, 1.0);
        b.env = vec4(1.0, 0.8, 0.8, 0.9);
        b.norm = vec4(1.0, 0.85, 0.85, 0.95);
        b.lift = 1.0;
        b.form = vec4(1.0, 1.0, 0.0, 0.0);
    }

    /// Every onset quiet and the levels low: what a hit would hide.
    fn lull_levels(b: &mut AudioFrame) {
        b.levels = [0.3, 0.3, 0.35, 0.25];
        b.hit = vec4(0.0, 0.0, 0.0, 0.2);
        b.env = vec4(0.3, 0.35, 0.25, 0.3);
        b.norm = vec4(0.25, 0.3, 0.3, 0.25);
        b.lift = 0.45;
        b.form = vec4(0.0, 0.2, 0.0, 0.0);
    }

    /// The binding the views hear at `step`: the bed's, held at the fixed
    /// levels over the [`HOLD_STEPS`] leading into a capture.
    fn heard(binding: &Option<AudioFrame>, step: usize) -> Option<AudioFrame> {
        let mut b = binding.clone()?;
        let Some(&moment) = MOMENT_STEPS.iter().find(|&&m| m >= step) else { return Some(b) };
        if moment - step < HOLD_STEPS {
            if schedule::on_beat(moment) {
                hit_levels(&mut b);
            } else {
                lull_levels(&mut b);
            }
        }
        Some(b)
    }

    /// The words a text document is given, every channel a document may
    /// read filled: at load (`variant` 0), then after each of
    /// [`TEXT_CHANGE_STEPS`] (1 and 2). The first change lengthens every
    /// line and the second shortens it, so letters are born into a line
    /// and dropped from one. Set on the feed a view already holds, so each
    /// channel's revision moves as a live host's does.
    fn fill_feed(feed: &mut TextFeed, variant: usize) {
        use super::effects::text_feed::lyric_window;
        let lines = |words: &[&str]| words.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        let (input, title, artist, lyric, next, verse, words, chat) = match variant {
            0 => (
                "KINETIC TEXT",
                "STAGE",
                "LIVE SET",
                "sing it back to me",
                "one more time",
                lines(&["sing it back to me", "one more time", "hold the line"]),
                lines(&["sing", "it", "back"]),
                lines(&["user: make it glow", "assistant: turning the lights up", "user: louder"]),
            ),
            1 => (
                "KINETIC TEXT ON STAGE",
                "STAGE LIGHTS",
                "THE LIVE SET",
                "sing it back to me one more time",
                "hold the line tonight",
                lines(&["sing it back to me one more time", "one more time for the crowd", "hold the line until the light"]),
                lines(&["sing", "it", "back", "to", "me", "tonight"]),
                lines(&[
                    "user: make it glow",
                    "assistant: turning the lights up",
                    "user: louder",
                    "assistant: here comes the drop",
                ]),
            ),
            // Shorter than the first change, but no shorter than the words
            // at load: a block of one short word can roll out of view for
            // the rest of the run and blind the captures after it.
            _ => (
                "KINETIC LIGHT",
                "STAGE ON",
                "SET TWO",
                "hold it back to me",
                "one more",
                lines(&["hold it back to me", "one more hour", "hold the light"]),
                lines(&["hold", "it", "back"]),
                lines(&["user: louder", "assistant: here it comes"]),
            ),
        };
        feed.set_line("input", input, 0.0);
        feed.set_line("title", title, 0.0);
        feed.set_line("artist", artist, 0.0);
        feed.set_line("lyrics", lyric, 0.6);
        feed.set_line("lyrics_next", next, 0.0);
        let (window, index) = lyric_window(&verse, 0, 2, 5);
        feed.set("lyrics_window", window, index);
        feed.set("lyrics_words", words, 0.0);
        feed.set("chat", chat, 0.0);
        feed.bpm = 120.0;
    }

    // -- the pictures under an effect ------------------------------------

    const PAT_W: usize = effects::deck_pattern::W;
    const PAT_H: usize = effects::deck_pattern::H;

    /// The baker's vivid test card (fx_thumbs.rs `screen_input`) at one
    /// still moment: a saturated hue field, a dark rule grid, a white ring.
    fn card_texel(u: f32, v: f32) -> (f32, f32, f32) {
        let time = 1.3f32;
        let center = (0.5 + (time * 0.7).cos() * 0.22, 0.5 + (time * 0.53).sin() * 0.18);
        let aspect = PAT_W as f32 / PAT_H as f32;
        let hue = (u * 0.8 + v * 0.4 + time * 0.03).fract();
        let (mut r, mut g, mut b) = hue_rgb(hue);
        if (u * 8.0).fract() < 0.045 || (v * 4.5).fract() < 0.08 {
            r *= 0.22;
            g *= 0.22;
            b *= 0.22;
        }
        let dx = (u - center.0) * aspect;
        let dy = v - center.1;
        let d = (dx * dx + dy * dy).sqrt();
        let ring = (1.0 - (d - 0.16).abs() * 28.0).clamp(0.0, 1.0);
        (r + (1.0 - r) * ring, g + (1.0 - g) * ring, b + (1.0 - b) * ring)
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

    fn pack(r: f32, g: f32, b: f32) -> u32 {
        let byte = |v: f32| ((v.clamp(0.0, 1.0) * 255.0) as u32) & 0xff;
        0xff00_0000 | (byte(r) << 16) | (byte(g) << 8) | byte(b)
    }

    fn unpack(p: u32) -> (f32, f32, f32) {
        let f = |shift: u32| ((p >> shift) & 0xff) as f32 / 255.0;
        (f(16), f(8), f(0))
    }

    /// One of the two deck stand-ins (deck_pattern.rs), frozen.
    fn deck_texel(u: f32, v: f32, m: f32) -> u32 {
        effects::deck_pattern::texel_bgra(u, v, m, (0.12, -0.10), 0.30)
    }

    fn picture(f: impl Fn(f32, f32) -> u32) -> Vec<u32> {
        let mut data = vec![0u32; PAT_W * PAT_H];
        for y in 0..PAT_H {
            let v = y as f32 / PAT_H as f32;
            for x in 0..PAT_W {
                data[y * PAT_W + x] = f(x as f32 / PAT_W as f32, v);
            }
        }
        data
    }

    fn texture(cx: &mut Cx, data: Vec<u32>) -> Texture {
        Texture::new_with_format(
            cx,
            TextureFormat::VecBGRAu8_32 { width: PAT_W, height: PAT_H, data: Some(data), updated: TextureUpdated::Full },
        )
    }

    /// The fixed pictures, and the two premixes a transition shapes (one
    /// per state), rewritten when the crossfader moves.
    struct Pictures {
        card: Texture,
        deck_a: Texture,
        deck_b: Texture,
        premix: [Texture; 2],
        premix_mix: Option<f32>,
    }

    impl Pictures {
        fn new(cx: &mut Cx) -> Pictures {
            let card = texture(cx, picture(|u, v| {
                let (r, g, b) = card_texel(u, v);
                pack(r, g, b)
            }));
            Pictures {
                card,
                deck_a: texture(cx, picture(|u, v| deck_texel(u, v, 0.0))),
                deck_b: texture(cx, picture(|u, v| deck_texel(u, v, 1.0))),
                premix: [texture(cx, picture(|_, _| 0xff00_0000)), texture(cx, picture(|_, _| 0xff00_0000))],
                premix_mix: None,
            }
        }

        /// The premixes at crossfader `m`: the two decks dissolved, and in
        /// the second state the test card dissolved into deck B.
        fn set_premix(&mut self, cx: &mut Cx, m: f32) {
            if self.premix_mix == Some(m) {
                return;
            }
            self.premix_mix = Some(m);
            self.premix[0].set_data_u32(cx, PAT_W, PAT_H, picture(|u, v| deck_texel(u, v, m)));
            self.premix[1].set_data_u32(
                cx,
                PAT_W,
                PAT_H,
                picture(|u, v| {
                    let (r0, g0, b0) = card_texel(u, v);
                    let (r1, g1, b1) = unpack(deck_texel(u, v, 1.0));
                    pack(r0 + (r1 - r0) * m, g0 + (g1 - g0) * m, b0 + (b1 - b0) * m)
                }),
            );
        }
    }

    /// How a document takes its pictures.
    #[derive(Clone, Copy, PartialEq)]
    enum Feed {
        /// A picture under it only in the second state.
        Plain,
        /// A two-deck transition: deck A and deck B, p3 the crossfader.
        Decks,
        /// A premix transition: the two decks dissolved on input 0, p3 the
        /// fade triangle.
        Premix,
    }

    /// The colour cube corner farthest from `c`: each channel to the far
    /// end of its range, alpha kept.
    pub fn far_color(c: Vec4f) -> Vec4f {
        let far = |v: f32| if v < 0.5 { 1.0 } else { 0.0 };
        vec4(far(c.x), far(c.y), far(c.z), c.w)
    }

    struct Sheet {
        pass: DrawPass,
        draw_list: DrawList2d,
        texture: Texture,
    }

    impl Sheet {
        fn new(cx: &mut Cx) -> Sheet {
            Sheet {
                pass: DrawPass::new_with_name(cx, "colors_used_sheet"),
                draw_list: DrawList2d::new(cx),
                texture: Texture::new_with_format(
                    cx,
                    TextureFormat::RenderBGRAu8 {
                        size: TextureSize::Fixed { width: SHEET_W, height: SHEET_H },
                        initial: true,
                    },
                ),
            }
        }
    }

    fn cell_rect(k: usize) -> Rect {
        Rect {
            pos: dvec2(((k % SHEET_COLS) * CELL_W) as f64, ((k / SHEET_COLS) * CELL_H) as f64),
            size: dvec2(CELL_W as f64, CELL_H as f64),
        }
    }

    type SheetReadback = mpsc::Receiver<Result<(usize, usize, HostBuf), ReadbackError>>;

    /// One document's run through the twelve views.
    struct Run {
        name: String,
        /// The digest of the text measured (`colors_used::text_digest`).
        digest: u64,
        feed: Feed,
        stepped: bool,
        /// It shows text: drawn on the first step of every beat.
        text: bool,
        /// The words every view is given, changed at [`TEXT_CHANGE_STEPS`].
        words: TextFeed,
        chain: bool,
        pipeline: bool,
        warmup_left: u32,
        /// Warmup paints spent waiting for shader compiles.
        compile_wait: u32,
        /// Steps taken since the document's start.
        step: usize,
        /// The next moment to capture.
        next_moment: usize,
        /// A drawn step whose chain runs next paint: `Some(capture)`.
        pending: Option<Option<usize>>,
        cleared: bool,
        readback_due: bool,
        readback: Option<SheetReadback>,
        readback_pixels: Vec<Vec<u8>>,
        bed: BedPlayer,
        binding: Option<AudioFrame>,
        started: Instant,
        paints: u32,
    }

    /// A drawn step this paint: the step it lands on, and the moment it
    /// captures.
    struct Scene {
        target: usize,
        warmup: bool,
        capture: Option<usize>,
    }

    #[derive(Script, ScriptHook, WidgetRef, WidgetRegister)]
    pub struct ColorProbe {
        #[uid]
        uid: WidgetUid,
        #[source]
        source: ScriptObjectRef,
        #[walk]
        walk: Walk,
        #[layout]
        layout: Layout,
        #[live]
        fx0: VjFxView,
        #[live]
        fx1: VjFxView,
        #[live]
        fx2: VjFxView,
        #[live]
        fx3: VjFxView,
        #[live]
        fx4: VjFxView,
        #[live]
        fx5: VjFxView,
        #[live]
        fx6: VjFxView,
        #[live]
        fx7: VjFxView,
        #[live]
        fx8: VjFxView,
        #[live]
        fx9: VjFxView,
        #[live]
        fx10: VjFxView,
        #[live]
        fx11: VjFxView,
        /// A view's finished frame into its cell of the sheet, 1:1.
        #[live]
        draw_cell: DrawVjFxPresent,
        /// Each sheet sampled into this widget's rect, so the sheets are a
        /// dependency of the frame.
        #[live]
        draw_present: DrawVjFxPresent,
        #[rust]
        area: Area,
        #[rust]
        next_frame: NextFrame,
        #[rust]
        sheets: Vec<Sheet>,
        #[rust]
        pictures: Option<Pictures>,
        #[rust]
        docs: Vec<(String, String)>,
        #[rust]
        next_doc: usize,
        #[rust]
        run: Option<Run>,
        #[rust]
        config: Option<Config>,
        /// Documents the raw file already holds.
        #[rust]
        done: HashSet<String>,
        #[rust]
        finished: bool,
        /// This run's raw lines, for a run with no raw file.
        #[rust]
        raw_kept: String,
        /// Shaders that never finished compiling, not waited for again.
        #[rust]
        failed_shaders: HashSet<usize>,
        #[rust]
        measured: usize,
    }

    impl ColorProbe {
        pub fn start(&mut self, cx: &mut Cx, docs: Vec<(String, String)>, config: Config) {
            if let Some(raw) = &config.raw {
                if let Ok(text) = std::fs::read_to_string(raw) {
                    self.done = finished_docs(&text, &docs);
                    log!("colors_used: {} documents already in {}", self.done.len(), raw.display());
                }
            }
            if let Some(dir) = &config.shots {
                let _ = std::fs::create_dir_all(dir);
            }
            self.docs = docs;
            self.config = Some(config);
            self.next_frame = cx.new_next_frame();
            self.area.redraw(cx);
        }

        pub fn finished(&self) -> bool {
            self.finished
        }

        fn view(&mut self, i: usize) -> &mut VjFxView {
            match i {
                0 => &mut self.fx0,
                1 => &mut self.fx1,
                2 => &mut self.fx2,
                3 => &mut self.fx3,
                4 => &mut self.fx4,
                5 => &mut self.fx5,
                6 => &mut self.fx6,
                7 => &mut self.fx7,
                8 => &mut self.fx8,
                9 => &mut self.fx9,
                10 => &mut self.fx10,
                _ => &mut self.fx11,
            }
        }

        fn raw_line(&mut self, line: &str) {
            self.raw_kept.push_str(line);
            self.raw_kept.push('\n');
            let Some(raw) = self.config.as_ref().and_then(|c| c.raw.clone()) else { return };
            if let Some(dir) = raw.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match std::fs::OpenOptions::new().create(true).append(true).open(&raw) {
                Ok(mut file) => {
                    let _ = writeln!(file, "{line}");
                }
                Err(e) => log!("colors_used: raw file {}: {e}", raw.display()),
            }
        }

        /// Load the next document into every view, or finish.
        fn start_next(&mut self, cx: &mut Cx) {
            while self.next_doc < self.docs.len() && self.done.contains(&self.docs[self.next_doc].0) {
                self.next_doc += 1;
            }
            if self.next_doc >= self.docs.len() {
                if let Some(config) = &self.config {
                    if config.raw.is_some() {
                        decide_and_write(config);
                    } else {
                        write_table(config, &self.raw_kept);
                    }
                }
                self.finished = true;
                return;
            }
            let (name, source) = self.docs[self.next_doc].clone();
            self.next_doc += 1;
            let digest = text_digest(&source);
            if self.pictures.is_none() {
                self.pictures = Some(Pictures::new(cx));
            }
            let mut words = TextFeed::default();
            fill_feed(&mut words, 0);
            let mut loaded: Result<(), String> = Ok(());
            for i in 0..VIEWS {
                let view = self.view(i);
                view.set_manual_clock(true);
                // A capture set makes a load restart the beat with the
                // document; the manual clock keeps the capture itself idle.
                view.set_capture(Some((FRAME_STEP, 0)));
                view.set_bpm(120.0);
                view.set_text_feed(&words);
                view.set_live(cx, true);
                view.set_input_texture(0, None);
                view.set_input_texture(1, None);
                view.set_user_override([None; effects::expr::USER_SLOTS]);
                view.set_color_override(None);
                view.set_text_override(None);
                if let Err(e) = view.set_effect_source(cx, &format!("colors_used_{i}"), &source) {
                    loaded = Err(e);
                    break;
                }
                // No network: a feed document reads a line of its own.
                if view.own_text_source() == Some("rss") {
                    view.set_text_override(Some(TextOverride {
                        source: "literal".to_string(),
                        text: "HEADLINES ROLL ACROSS THE SCREEN".to_string(),
                        rss_url: None,
                        file_path: None,
                    }));
                }
            }
            if let Err(e) = loaded {
                log!("colors_used: {name} did not load — {e}");
                self.raw_line(&format!("U\t{name}\t{digest:016x}\tload: {}", e.replace(['\t', '\n'], " ")));
                for i in 0..VIEWS {
                    self.view(i).clear_effect(cx);
                }
                return;
            }
            let Some(own) = self.view(0).document_palette() else { return };
            for i in 0..VIEWS {
                let mut colors = own;
                match i % PER_STATE {
                    0 | 1 => {}
                    v => colors[v - 2] = far_color(own[v - 2]),
                }
                self.view(i).set_color_override(Some(colors));
            }
            let view = self.view(0);
            let feed = if view.wants_deck_inputs() {
                Feed::Decks
            } else if effects::seed::is_transition_preset(&name) {
                Feed::Premix
            } else {
                Feed::Plain
            };
            let stepped = view.needs_stepped_time();
            let text = view.shows_text();
            let chain = view.bake_needs_chain_beat();
            let pipeline = view.bake_seq_pipeline();
            let mut bed = BedPlayer::new();
            // The bed runs eight beats ahead of the document, so its first
            // pump plays the prelude and the analysis is warm at the start;
            // eight beats keep the kick on the view's own beat.
            let binding = bed.pump(cx, BedPlayer::beat_secs(0.0) + bed_offset() - 0.001);
            for i in 0..VIEWS {
                self.view(i).set_audio(binding.clone());
            }
            self.run = Some(Run {
                name,
                digest,
                feed,
                stepped,
                text,
                words,
                chain,
                pipeline,
                warmup_left: WARMUP_DRAWS,
                compile_wait: 0,
                step: 0,
                next_moment: 0,
                pending: None,
                cleared: false,
                readback_due: false,
                readback: None,
                readback_pixels: Vec::with_capacity(VIEWS),
                bed,
                binding,
                started: Instant::now(),
                paints: 0,
            });
        }

        /// One paint's worth of the run: the chain half of the last drawn
        /// step, then the next drawn step's scene (the CPU advance up to it
        /// first), each view inside its own sheet pass so the capture blits
        /// run after the frames they copy.
        fn step_run(&mut self, cx: &mut Cx2d, slot: DVec2) {
            let ColorProbe {
                fx0, fx1, fx2, fx3, fx4, fx5, fx6, fx7, fx8, fx9, fx10, fx11,
                sheets, draw_cell, run, pictures, failed_shaders, ..
            } = self;
            let (Some(run), Some(pictures)) = (run.as_mut(), pictures.as_mut()) else { return };
            let mut views: [&mut VjFxView; VIEWS] = [fx0, fx1, fx2, fx3, fx4, fx5, fx6, fx7, fx8, fx9, fx10, fx11];
            while sheets.len() < VIEWS {
                sheets.push(Sheet::new(cx.cx));
            }
            run.paints += 1;

            let chain_half = run.pending.take();
            let scene = if chain_half.is_some() && !run.pipeline {
                None
            } else if run.warmup_left > 0 || !shaders_ready(cx.cx, failed_shaders) {
                if run.warmup_left > 0 {
                    run.warmup_left -= 1;
                } else {
                    run.compile_wait += 1;
                    if run.compile_wait > COMPILE_WAIT_PAINTS {
                        give_up_compiles(cx.cx, failed_shaders);
                    }
                }
                Some(Scene { target: run.step, warmup: true, capture: None })
            } else if run.next_moment < MOMENTS {
                let moment = MOMENT_STEPS[run.next_moment];
                let target = if run.stepped {
                    run.step + 1
                } else if run.text {
                    schedule::next_beat_step(run.step).min(moment)
                } else {
                    moment
                };
                Some(Scene { target, warmup: false, capture: (target == moment).then_some(run.next_moment) })
            } else {
                None
            };

            if let Some(scene) = &scene {
                // The CPU advance up to the drawn step, the way the baker
                // runs a preroll: the same steps, nothing drawn.
                for step in run.step + 1..scene.target {
                    advance(cx.cx, &mut views, run, step, false);
                }
                if scene.warmup {
                    for view in views.iter_mut() {
                        view.tick_manual(cx.cx, 0.0);
                    }
                } else {
                    advance(cx.cx, &mut views, run, scene.target, true);
                    run.step = scene.target;
                }
                let mix = MIX[run.next_moment.min(MOMENTS - 1)];
                if run.feed == Feed::Premix {
                    pictures.set_premix(cx.cx, mix);
                }
                for (i, view) in views.iter_mut().enumerate() {
                    let over = i / PER_STATE == 1;
                    match run.feed {
                        Feed::Plain => {
                            view.set_input_texture(0, over.then(|| pictures.card.clone()));
                        }
                        Feed::Decks => {
                            let a = if over { pictures.card.clone() } else { pictures.deck_a.clone() };
                            view.set_input_texture(0, Some(a));
                            view.set_input_texture(1, Some(pictures.deck_b.clone()));
                            let mut lever = [None; effects::expr::USER_SLOTS];
                            lever[3] = Some(mix);
                            view.set_user_override(lever);
                        }
                        Feed::Premix => {
                            view.set_input_texture(0, Some(pictures.premix[usize::from(over)].clone()));
                            let tri = 1.0 - (2.0 * mix - 1.0).abs();
                            let mut lever = [None; effects::expr::USER_SLOTS];
                            lever[3] = Some(tri);
                            view.set_user_override(lever);
                        }
                    }
                }
            }

            let cleared = run.cleared;
            for (i, view) in views.iter_mut().enumerate() {
                view.set_slot_size(slot);
                let sheet = &mut sheets[i];
                let size = dvec2(SHEET_W as f64, SHEET_H as f64);
                sheet.pass.set_size(cx, size);
                sheet.pass.set_color_texture(
                    cx.cx,
                    &sheet.texture,
                    if cleared {
                        DrawPassClearColor::InitWith(vec4(0.0, 0.0, 0.0, 1.0))
                    } else {
                        DrawPassClearColor::ClearWith(vec4(0.0, 0.0, 0.0, 1.0))
                    },
                );
                cx.make_child_pass(&sheet.pass);
                cx.begin_pass(&sheet.pass, Some(1.0));
                sheet.pass.set_size(cx, size);
                sheet.draw_list.begin_always(cx);
                let pass_size = cx.current_pass_size();
                cx.begin_root_turtle(pass_size, Layout::flow_overlay());
                if let Some(capture) = chain_half {
                    let texture = view.seq_chain_step(cx);
                    if let (Some(k), Some(texture)) = (capture, texture) {
                        draw_cell.draw_vars.set_texture(0, &texture);
                        draw_cell.draw_abs(cx, cell_rect(k));
                    }
                }
                if let Some(scene) = &scene {
                    view.seq_scene_step(cx);
                    if !run.chain {
                        let texture = view.seq_chain_step(cx);
                        if let (Some(k), Some(texture)) = (scene.capture, texture) {
                            draw_cell.draw_vars.set_texture(0, &texture);
                            draw_cell.draw_abs(cx, cell_rect(k));
                        }
                    }
                }
                cx.end_pass_sized_turtle();
                sheet.draw_list.end(cx);
                cx.end_pass(&sheet.pass);
            }
            run.cleared = true;
            if let Some(scene) = scene {
                if scene.capture.is_some() {
                    run.next_moment += 1;
                }
                if run.chain {
                    run.pending = Some(scene.capture);
                }
            }
            if run.next_moment >= MOMENTS && run.pending.is_none() {
                run.readback_due = true;
            }
        }

        /// A paint with no step (a document loading): every sheet pass is
        /// still begun, empty and kept, so its list is recorded again and
        /// the passes the last document attached under it are orphaned as
        /// that document drops them. Without it, the paint in which a fluid
        /// document gave way to the next one stopped on a pass with no draw
        /// list.
        fn idle_sheets(&mut self, cx: &mut Cx2d) {
            for sheet in &mut self.sheets {
                let size = dvec2(SHEET_W as f64, SHEET_H as f64);
                sheet.pass.set_size(cx, size);
                sheet.pass.set_color_texture(cx.cx, &sheet.texture, DrawPassClearColor::InitWith(vec4(0.0, 0.0, 0.0, 1.0)));
                cx.make_child_pass(&sheet.pass);
                cx.begin_pass(&sheet.pass, Some(1.0));
                sheet.pass.set_size(cx, size);
                sheet.draw_list.begin_always(cx);
                let pass_size = cx.current_pass_size();
                cx.begin_root_turtle(pass_size, Layout::flow_overlay());
                cx.end_pass_sized_turtle();
                sheet.draw_list.end(cx);
                cx.end_pass(&sheet.pass);
            }
        }

        /// Read one sheet at a time through HAL without blocking the UI. Keep
        /// the document and its sheets unchanged until every callback arrives.
        fn finish_run(&mut self, cx: &mut Cx) {
            let Some(run) = self.run.as_mut() else { return };
            let failed = if let Some(readback) = &run.readback {
                match readback.try_recv() {
                    Ok(Ok((w, h, bytes))) if w == SHEET_W && h == SHEET_H && bytes.len() == SHEET_W * SHEET_H * 4 => {
                        run.readback_pixels.push(bytes.to_vec());
                        run.readback = None;
                        if run.readback_pixels.len() < VIEWS { return; }
                        None
                    }
                    Ok(Ok((w, h, bytes))) => Some(format!("readback {w}x{h}, {} bytes, expected {SHEET_W}x{SHEET_H} RGBA", bytes.len())),
                    Ok(Err(error)) => Some(format!("readback failed: {error:?}")),
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => Some("readback worker ended".to_string()),
                }
            } else {
                let (send, recv) = mpsc::sync_channel(1);
                let texture = &self.sheets[run.readback_pixels.len()].texture;
                match cx.read_render_texture(texture, move |result| { let _ = send.send(result); }) {
                    Ok(()) => { run.readback = Some(recv); return; }
                    Err(error) => Some(format!("readback rejected: {error:?}")),
                }
            };
            let mut run = self.run.take().unwrap();
            let sheets = std::mem::take(&mut run.readback_pixels);
            for i in 0..VIEWS {
                self.view(i).clear_effect(cx);
            }
            let secs = run.started.elapsed().as_secs_f32();
            if let Some(reason) = failed {
                log!("colors_used: {} unmeasured — {reason}", run.name);
                self.raw_line(&format!("U\t{}\t{:016x}\t{reason}", run.name, run.digest));
                return;
            }
            if let Some(config) = &self.config {
                parity(config, &run.name, &sheets);
            }
            if let Some(dir) = self.config.as_ref().and_then(|c| c.shots.clone()).filter(|_| self.config.as_ref().is_some_and(|c| c.compare.is_none())) {
                for (i, bytes) in sheets.iter().enumerate() {
                    let tag = ["own", "own2", "bg", "a", "b", "c"][i % PER_STATE];
                    let path = dir.join(format!("{}_{}_{tag}.jpg", run.name, STATES[i / PER_STATE]));
                    write_jpeg(&path, bytes, SHEET_W, SHEET_H);
                }
            }
            let mut lines = Vec::new();
            let mut stats = Vec::new();
            for state in 0..STATES.len() {
                let base = state * PER_STATE;
                for k in 0..MOMENTS {
                    let cell = measure_cell(
                        &sheets[base],
                        &sheets[base + 1],
                        [&sheets[base + 2], &sheets[base + 3], &sheets[base + 4], &sheets[base + 5]],
                        k,
                    );
                    lines.push(cell.raw_line(&run.name, run.digest, state, k));
                    stats.push(cell);
                }
            }
            for line in &lines {
                self.raw_line(line);
            }
            let verdict = decide(&stats);
            self.measured += 1;
            log!(
                "colors_used: [{}/{}] {} -> {} ({} paints, {} waiting for shaders, {:.1}s{}{})",
                self.next_doc,
                self.docs.len(),
                run.name,
                verdict.flags(),
                run.paints,
                run.compile_wait,
                secs,
                if run.stepped { ", stepped" } else if run.text { ", text" } else { "" },
                if run.chain { ", chain" } else { "" },
            );
        }
    }

    // -- the parity gate ------------------------------------------------

    /// The most a channel may move between two binaries for a document to
    /// keep its picture (one level of 255: the rounding two renders of the
    /// same float maths may differ by).
    pub const PARITY_LSB: u32 = 1;

    /// What kept sheets start with: their layout's version. Sheets kept
    /// before it (no mark) hold B, G, R and are never compared.
    const KEPT_MARK: &[u8] = b"colors_used sheets RGB 1\n";

    /// The sheets as kept on disk: the mark, then R, G, B of every pixel of
    /// the twelve sheets in order (alpha is always opaque here), as one LZ4
    /// frame.
    fn pack_sheets(sheets: &[Vec<u8>]) -> Vec<u8> {
        let mut raw = Vec::with_capacity(VIEWS * SHEET_W * SHEET_H * 3);
        for sheet in sheets {
            for px in sheet.chunks_exact(4).take(SHEET_W * SHEET_H) {
                raw.extend_from_slice(&px[..3]);
            }
        }
        let mut kept = KEPT_MARK.to_vec();
        kept.extend(makepad_lz4::frame_compress(&raw));
        kept
    }

    fn unpack_sheets(bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
        let frame = bytes.strip_prefix(KEPT_MARK).ok_or("kept by an older binary (B, G, R): keep it again")?;
        let out = makepad_lz4::frame_decompress(frame).map_err(|_| "unreadable")?;
        if out.len() == VIEWS * SHEET_W * SHEET_H * 3 { Ok(out) } else { Err("the wrong size") }
    }

    /// Keep this run's sheets and/or compare them with the kept ones.
    fn parity(config: &Config, name: &str, sheets: &[Vec<u8>]) {
        if let Some(dir) = &config.pixels {
            let _ = std::fs::create_dir_all(dir);
            if let Err(e) = std::fs::write(dir.join(format!("{name}.px")), pack_sheets(sheets)) {
                log!("colors_used: pixels {name}: {e}");
            }
        }
        let Some(dir) = &config.compare else { return };
        let line = match std::fs::read(dir.join(format!("{name}.px"))).ok().map(|b| unpack_sheets(&b)) {
            None => format!("{name}\tNOREF"),
            Some(Err(why)) => format!("{name}\tNOREF\t{why}"),
            Some(Ok(kept)) => {
                // Per view and moment: the largest move and the pixels over.
                let mut max = 0u32;
                let mut over = 0u64;
                let mut worst = (0usize, 0usize, 0u32);
                // Cells one side captured as nothing (all black): a missed
                // capture, the tool's run-to-run noise, counted apart.
                let (mut blank_now, mut blank_kept) = (0usize, 0usize);
                for (v, sheet) in sheets.iter().enumerate() {
                    for k in 0..MOMENTS {
                        let x0 = (k % SHEET_COLS) * CELL_W;
                        let y0 = (k / SHEET_COLS) * CELL_H;
                        let mut cell_max = 0u32;
                        let mut cell_over = 0u64;
                        let (mut lit_now, mut lit_kept) = (false, false);
                        for y in y0..y0 + CELL_H {
                            for x in x0..x0 + CELL_W {
                                let i = (y * SHEET_W + x) * 4;
                                let j = ((v * SHEET_H + y) * SHEET_W + x) * 3;
                                lit_now |= sheet[i] | sheet[i + 1] | sheet[i + 2] != 0;
                                lit_kept |= kept[j] | kept[j + 1] | kept[j + 2] != 0;
                                let d = (0..3).map(|c| (sheet[i + c] as i32 - kept[j + c] as i32).unsigned_abs()).max().unwrap_or(0);
                                if d > PARITY_LSB {
                                    cell_over += 1;
                                }
                                cell_max = cell_max.max(d);
                            }
                        }
                        blank_now += usize::from(!lit_now);
                        if !lit_now && std::env::var("COLORS_USED_BLANKS").is_ok() {
                            log!("colors_used: blank {name} view {v} moment {k}");
                        }
                        blank_kept += usize::from(!lit_kept);
                        // A missed capture is noise, not a difference.
                        if !lit_now || !lit_kept {
                            continue;
                        }
                        over += cell_over;
                        if cell_max > worst.2 {
                            worst = (v, k, cell_max);
                        }
                        max = max.max(cell_max);
                    }
                }
                if max > PARITY_LSB {
                    if let Some(shots) = &config.shots {
                        let _ = std::fs::create_dir_all(shots);
                        let (v, k, _) = worst;
                        let x0 = (k % SHEET_COLS) * CELL_W;
                        let y0 = (k / SHEET_COLS) * CELL_H;
                        let mut now = Vec::with_capacity(CELL_W * CELL_H * 4);
                        let mut then = Vec::with_capacity(CELL_W * CELL_H * 4);
                        for y in y0..y0 + CELL_H {
                            for x in x0..x0 + CELL_W {
                                let i = (y * SHEET_W + x) * 4;
                                let j = ((v * SHEET_H + y) * SHEET_W + x) * 3;
                                now.extend_from_slice(&sheets[v][i..i + 3]);
                                now.push(255);
                                then.extend_from_slice(&kept[j..j + 3]);
                                then.push(255);
                            }
                        }
                        write_jpeg(&shots.join(format!("{name}_v{v}_m{k}_now.jpg")), &now, CELL_W, CELL_H);
                        write_jpeg(&shots.join(format!("{name}_v{v}_m{k}_kept.jpg")), &then, CELL_W, CELL_H);
                    }
                    format!("{name}\tFAIL\tmax {max}\tover {over}\tworst view {} moment {} ({})\tblank cells now {blank_now} kept {blank_kept}", worst.0, worst.1, worst.2)
                } else {
                    format!("{name}\tPASS\tmax {max}\tblank cells now {blank_now} kept {blank_kept}")
                }
            }
        };
        log!("colors_used: parity {line}");
        if let Some(path) = &config.verdict {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(f, "{line}");
            }
        }
    }

    /// Every shader drawn with so far has compiled (or was given up on).
    /// The frame is half float, so a shader counts as ready only once its
    /// RGBA16Float pipeline exists too (the backend builds that on first
    /// use and leaves the draw out until then; asking starts it).
    fn shaders_ready(cx: &Cx, failed: &HashSet<usize>) -> bool {
        cx.draw_shaders.compile_set.is_empty()
            && cx.draw_shaders.shaders.iter().enumerate().all(|(i, s)| {
                failed.contains(&i) || (s.pipeline_id.is_some() && cx.draw_shader_ready(DrawShaderId { index: i }, true))
            })
    }

    fn give_up_compiles(cx: &Cx, failed: &mut HashSet<usize>) {
        for (i, shader) in cx.draw_shaders.shaders.iter().enumerate() {
            if shader.pipeline_id.is_none() && failed.insert(i) {
                log!("colors_used: shader {i} never compiled; not waiting for it again");
            }
        }
    }

    /// One step for every view: its clock, then the bed up to the new beat
    /// and the signals it hears. `drawn` steps are followed by a scene; the
    /// rest run the engine's regen on the CPU as a drawn frame would.
    fn advance(cx: &mut Cx, views: &mut [&mut VjFxView; VIEWS], run: &mut Run, step: usize, drawn: bool) {
        // New words on their step; a text document is drawn there, and its
        // draw lays the new pick out and stamps the change.
        if let Some(change) = TEXT_CHANGE_STEPS.iter().position(|&s| s == step) {
            fill_feed(&mut run.words, change + 1);
            for view in views.iter_mut() {
                view.set_text_feed(&run.words);
            }
        }
        // The held levels reach the frame tick and the beat latch too.
        let before = heard(&run.binding, step);
        for view in views.iter_mut() {
            view.set_audio(before.clone());
            view.tick_manual(cx, FRAME_STEP);
        }
        let beat = views[0].beat_position();
        run.binding = run.bed.pump(cx, BedPlayer::beat_secs(beat) + bed_offset());
        let now = heard(&run.binding, step);
        for view in views.iter_mut() {
            view.set_audio(now.clone());
            if !drawn {
                view.bake_advance_only();
            }
        }
    }

    /// Eight beats of bed ahead of the document (see `start_next`).
    fn bed_offset() -> f64 {
        BedPlayer::beat_secs(8.0)
    }

    fn write_jpeg(path: &std::path::Path, rgba: &[u8], w: usize, h: usize) {
        let mut out = Vec::new();
        let encoder = jpeg_encoder::Encoder::new(&mut out, 85);
        if encoder.encode(rgba, w as u16, h as u16, jpeg_encoder::ColorType::Rgba).is_ok() {
            let _ = std::fs::write(path, out);
        }
    }

    // -- the counts ------------------------------------------------------

    /// One moment of one state: how far each replaced colour moved the
    /// picture beyond the noise floor.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct CellStats {
        pub state: usize,
        pub moment: usize,
        /// Pixels the second own-colour render moved by at least each of
        /// [`LEVELS`].
        pub noise: [u32; 4],
        /// Per colour (bg, a, b, c): pixels moved beyond the noise by at
        /// least each of [`LEVELS`].
        pub diff: [[u32; 4]; 4],
        /// Per colour: the largest move, in 255ths.
        pub max: [u32; 4],
        /// The own picture is one colour all over.
        pub flat: bool,
    }

    fn measure_cell(own: &[u8], again: &[u8], replaced: [&Vec<u8>; 4], k: usize) -> CellStats {
        let mut s = CellStats { moment: k, ..CellStats::default() };
        let x0 = (k % SHEET_COLS) * CELL_W;
        let y0 = (k / SHEET_COLS) * CELL_H;
        let first = (y0 * SHEET_W + x0) * 4;
        let mut flat = true;
        let diff = |p: &[u8], q: &[u8], i: usize| -> u32 {
            let d = |c: usize| (p[i + c] as i32 - q[i + c] as i32).unsigned_abs();
            d(0).max(d(1)).max(d(2))
        };
        for y in y0..y0 + CELL_H {
            for x in x0..x0 + CELL_W {
                let i = (y * SHEET_W + x) * 4;
                if flat && own[i..i + 3] != own[first..first + 3] {
                    flat = false;
                }
                let dn = diff(own, again, i);
                for (t, level) in LEVELS.iter().enumerate() {
                    if dn >= *level {
                        s.noise[t] += 1;
                    }
                }
                for (c, other) in replaced.iter().enumerate() {
                    let dv = diff(own, other.as_slice(), i);
                    s.max[c] = s.max[c].max(dv);
                    let beyond = dv.saturating_sub(dn);
                    for (t, level) in LEVELS.iter().enumerate() {
                        if beyond >= *level {
                            s.diff[c][t] += 1;
                        }
                    }
                }
            }
        }
        s.flat = flat;
        s
    }

    impl CellStats {
        /// `M`, the document, the digest of its text, the state, the
        /// moment, the noise counts, each colour's counts and largest move,
        /// and whether the own picture was flat.
        fn raw_line(&self, name: &str, digest: u64, state: usize, k: usize) -> String {
            let list = |v: &[u32]| v.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",");
            let mut line = format!("M\t{name}\t{digest:016x}\t{}\t{k}\t{}", STATES[state], list(&self.noise));
            for c in 0..4 {
                line.push_str(&format!("\t{},{}", list(&self.diff[c]), self.max[c]));
            }
            line.push_str(&format!("\t{}", u8::from(self.flat)));
            line
        }

        /// A raw `M` line: the document, the digest and the cell. A line
        /// of another form (an older tool's) does not read.
        fn parse(line: &str) -> Option<(String, u64, CellStats)> {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() != 11 || f[0] != "M" || f[2].len() != 16 {
                return None;
            }
            let digest = u64::from_str_radix(f[2], 16).ok()?;
            let nums = |s: &str| -> Option<Vec<u32>> { s.split(',').map(|n| n.parse().ok()).collect() };
            let state = STATES.iter().position(|s| *s == f[3])?;
            let moment: usize = f[4].parse().ok()?;
            if moment >= MOMENTS {
                return None;
            }
            let noise = nums(f[5])?;
            let mut s = CellStats { state, moment, flat: f[10] == "1", ..CellStats::default() };
            s.noise.copy_from_slice(noise.get(..4)?);
            for c in 0..4 {
                let v = nums(f[6 + c])?;
                s.diff[c].copy_from_slice(v.get(..4)?);
                s.max[c] = *v.get(4)?;
            }
            Some((f[1].to_string(), digest, s))
        }
    }

    /// A raw `U` line: the document, the digest and why it is unmeasured.
    fn parse_failure(line: &str) -> Option<(String, u64, String)> {
        let mut f = line.strip_prefix("U\t")?.splitn(3, '\t');
        let name = f.next()?.to_string();
        let digest = f.next().filter(|d| d.len() == 16).and_then(|d| u64::from_str_radix(d, 16).ok())?;
        Some((name, digest, f.next().unwrap_or("").to_string()))
    }

    /// What the raw lines `text` hold for each document's CURRENT text
    /// (`docs`, stem and text): its cells, the last of each state and
    /// moment, and why it failed when it did. Lines for another text of a
    /// document (it was edited since) are passed over.
    fn raw_for(
        text: &str,
        docs: &[(String, String)],
    ) -> (BTreeMap<String, Vec<CellStats>>, BTreeMap<String, String>) {
        let current: BTreeMap<&str, u64> = docs.iter().map(|(n, s)| (n.as_str(), text_digest(s))).collect();
        let is_current = |name: &str, digest: u64| current.get(name) == Some(&digest);
        let mut cells: BTreeMap<String, Vec<CellStats>> = BTreeMap::new();
        let mut failed: BTreeMap<String, String> = BTreeMap::new();
        for line in text.lines() {
            if let Some((name, digest, why)) = parse_failure(line) {
                if is_current(&name, digest) {
                    cells.remove(&name);
                    failed.insert(name, why);
                }
            } else if let Some((name, digest, cell)) = CellStats::parse(line) {
                if is_current(&name, digest) {
                    failed.remove(&name);
                    let list = cells.entry(name).or_default();
                    // A document measured twice (a resumed run) keeps its last.
                    list.retain(|c| (c.state, c.moment) != (cell.state, cell.moment));
                    list.push(cell);
                }
            }
        }
        (cells, failed)
    }

    // -- the decision ----------------------------------------------------

    pub enum Verdict {
        Used([bool; 4]),
        Unmeasured(String),
    }

    impl Verdict {
        fn flags(&self) -> String {
            match self {
                Verdict::Used(used) => used.iter().map(|u| if *u { "1" } else { "0" }).collect::<Vec<_>>().join(" "),
                Verdict::Unmeasured(_) => "- - - -".to_string(),
            }
        }
    }

    /// A colour is used when some moment of some state moved more than
    /// [`AREA`] pixels by [`LEVEL`] beyond the noise floor, over and above
    /// twice the pixels the floor itself moved that far.
    pub fn decide(cells: &[CellStats]) -> Verdict {
        if cells.len() != STATES.len() * MOMENTS {
            return Verdict::Unmeasured(format!("{} of {} captures", cells.len(), STATES.len() * MOMENTS));
        }
        if cells.iter().all(|c| c.flat) {
            return Verdict::Unmeasured("its own picture is one flat colour at every moment".to_string());
        }
        let t = LEVELS.iter().position(|l| *l == LEVEL).unwrap_or(1);
        let mut used = [false; 4];
        for cell in cells {
            for (c, used) in used.iter_mut().enumerate() {
                if cell.diff[c][t] > AREA + 2 * cell.noise[t] {
                    *used = true;
                }
            }
        }
        Verdict::Used(used)
    }

    /// The documents of `docs` a raw file already answers for, as their
    /// text is now.
    fn finished_docs(text: &str, docs: &[(String, String)]) -> HashSet<String> {
        let (cells, failed) = raw_for(text, docs);
        let mut done: HashSet<String> = failed.into_keys().collect();
        done.extend(cells.into_iter().filter(|(_, list)| list.len() >= STATES.len() * MOMENTS).map(|(name, _)| name));
        done
    }

    /// Decide every document the raw file holds and write the table.
    pub fn decide_and_write(config: &Config) {
        let Some(raw) = &config.raw else {
            log!("colors_used: no table written: COLORS_USED_RAW holds the measurements");
            return;
        };
        write_table(config, &std::fs::read_to_string(raw).unwrap_or_default());
    }

    /// Decide every document the raw lines `text` hold for its current text
    /// and write the table: one line a document on disk, sorted by stem. A
    /// document they do not hold keeps the line the table file already has
    /// for it, and one with neither gets no line (the library's tests say
    /// so).
    fn write_table(config: &Config, text: &str) {
        let Some(out) = &config.out else {
            log!("colors_used: no table written (COLORS_USED_OUT unset for a partial run)");
            return;
        };
        let docs = load_docs(&Config::default());
        let (cells, failed) = raw_for(text, &docs);
        let before = table_lines(Some(out));
        let mut body = String::from(TABLE_HEADER);
        let (mut measured, mut unmeasured, mut kept, mut stale, mut missing) = (0usize, 0usize, 0usize, 0usize, 0usize);
        for (name, source) in &docs {
            let digest = text_digest(source);
            let complete = cells.get(name).filter(|list| list.len() == STATES.len() * MOMENTS);
            let line = if let Some(list) = complete {
                match decide(list) {
                    Verdict::Used(used) => {
                        measured += 1;
                        Some(table_line(name, Some(used), digest))
                    }
                    Verdict::Unmeasured(why) => {
                        unmeasured += 1;
                        log!("colors_used: {name} unmeasured — {why}");
                        Some(table_line(name, None, digest))
                    }
                }
            } else if let Some(why) = failed.get(name) {
                unmeasured += 1;
                log!("colors_used: {name} unmeasured — {why}");
                Some(table_line(name, None, digest))
            } else if let Some((used, old)) = before.get(name) {
                if *old == digest {
                    kept += 1;
                } else {
                    stale += 1;
                    log!("colors_used: {name} keeps a line measured from another text: measure it again");
                }
                Some(table_line(name, *used, *old))
            } else {
                missing += 1;
                log!("colors_used: {name} gets no line: it was not measured");
                None
            };
            if let Some(line) = line {
                body.push_str(&line);
                body.push('\n');
            }
        }
        match std::fs::write(out, body) {
            Ok(()) => log!(
                "colors_used: wrote {} ({measured} measured, {unmeasured} unmeasured, {kept} kept, \
                 {stale} kept from another text, {missing} with no line)",
                out.display()
            ),
            Err(e) => log!("colors_used: {}: {e}", out.display()),
        }
    }

    const TABLE_HEADER: &str = "\
# Which of its four colours each effect document draws with, measured by
# rendering it (libs/vj_fx/examples/colors_used.rs): one line a document,
# its file stem, then ground, primary, secondary and tertiary (color_bg,
# color_a, color_b, color_c), 1 draws with it, 0 does not, - could not be
# measured, then the digest of the text measured (FNV-1a over its bytes,
# carriage returns left out). Written by the tool, not by hand:
#   MAKEPAD_HIDE_WINDOWS=1 cargo run --release -p makepad-stage-vj-fx --example colors_used
# and after a document is added or edited:
#   MAKEPAD_HIDE_WINDOWS=1 COLORS_USED_STALE=1 cargo run --release -p makepad-stage-vj-fx --example colors_used
";

    impl WidgetNode for ColorProbe {
        fn widget_uid(&self) -> WidgetUid {
            self.uid
        }
        fn walk(&mut self, _cx: &mut Cx) -> Walk {
            self.walk
        }
        fn area(&self) -> Area {
            self.area
        }
        fn redraw(&mut self, cx: &mut Cx) {
            self.area.redraw(cx);
        }
    }

    impl Widget for ColorProbe {
        fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
            for i in 0..VIEWS {
                self.view(i).handle_event(cx, event, scope);
            }
            if self.next_frame.is_event(event).is_some() && !self.finished {
                self.area.redraw(cx);
                self.next_frame = cx.new_next_frame();
            }
        }

        fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
            cx.begin_turtle(walk, self.layout);
            let rect = cx.turtle().rect();
            if self.config.is_some() && !self.finished {
                // The slot's LOGICAL size, chosen so its PHYSICAL size is
                // the thumbnail's render on any screen (fx_thumbs.rs).
                let dpi = cx.current_dpi_factor().max(0.5);
                let slot = dvec2(CELL_W as f64 / dpi, CELL_H as f64 / dpi);
                if self.run.as_ref().is_some_and(|r| r.readback_due) {
                    self.finish_run(cx.cx);
                }
                if self.run.as_ref().is_some_and(|r| r.paints > MAX_PAINTS) {
                    if let Some(run) = self.run.take() {
                        log!("colors_used: {} unmeasured — still drawing after {MAX_PAINTS} paints", run.name);
                        self.raw_line(&format!(
                            "U\t{}\t{:016x}\tstill drawing after {MAX_PAINTS} paints",
                            run.name, run.digest
                        ));
                        for i in 0..VIEWS {
                            self.view(i).clear_effect(cx.cx);
                        }
                    }
                }
                if self.run.is_none() {
                    self.start_next(cx.cx);
                    self.idle_sheets(cx);
                } else if self.run.as_ref().is_some_and(|r| r.readback_due) {
                    self.idle_sheets(cx);
                } else {
                    self.step_run(cx, slot);
                }
            }
            for sheet in &self.sheets {
                self.draw_present.draw_vars.set_texture(0, &sheet.texture);
                self.draw_present.draw_abs(cx, Rect { pos: rect.pos, size: dvec2(1.0, 1.0) });
            }
            cx.end_turtle_with_area(&mut self.area);
            if !self.finished {
                self.area.redraw(cx.cx);
                self.next_frame = cx.cx.new_next_frame();
            }
            DrawStep::done()
        }
    }
}
