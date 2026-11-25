//! Which of its four colours an effect draws with, so a palette panel can
//! dim the ones changing would not change.
//!
//! Every effect keeps four colours (its document's `color_bg`, `color_a`,
//! `color_b` and `color_c`, or the ones a host hands in through
//! `VjFxView::set_color_override`), but not every effect draws with all
//! four: a tunnel that fogs to its ground may never show its secondary, a
//! classic `screen` document draws only its picture. Reading a
//! document's text does not settle it, because the engine's own drawing
//! takes colours the document never names and the document's hooks replace
//! ones the engine would have used. So the library's answer is MEASURED:
//! this library's `examples/colors_used.rs` renders every bundled document
//! with its own colours and with each one replaced, and writes the
//! workspace's `resources/effects/colors_used.txt`, which is compiled in
//! here.
//!
//! A row answers for the TEXT it was measured from, not for a name: each
//! line carries the digest of the document it measured ([`text_digest`]),
//! and a document is looked up by the digest of its own text. So an edited
//! bundled document is no longer answered by the row of the text it had,
//! and the tests fail until the tool measures it again.
//!
//! A document the table cannot answer for (a livecoded or imported text it
//! does not hold, a bundled one edited, one the tool could not measure) is
//! judged by [`text_rule`] from its text and its engine's base shader, and
//! that rule errs toward USED: a colour dimmed that the effect draws with
//! is worse than one left lit that it does not.
//!
//! Pure: no `Cx`, and nothing the `catalog` feature gates, so a host that
//! only plays effects has it too. The order is the model's,
//! `[ground, a, b, c]`.

use std::collections::HashMap;
use std::sync::OnceLock;

/// The measured table (see the module comment).
const TABLE: &str = include_str!("../../../../resources/effects/colors_used.txt");

/// Which of its four colours, `[ground, a, b, c]`, the effect document
/// `source` draws with: the measured row when the table holds one for
/// exactly this text, whatever the document is called, the text rule
/// otherwise.
pub fn colors_used(source: &str) -> [bool; 4] {
    by_digest().get(&text_digest(source)).copied().unwrap_or_else(|| text_rule(source))
}

/// The digest a row carries of the text it measured: FNV-1a over the
/// document's bytes with every carriage return left out, so the line
/// endings a checkout gives the file do not change it and every other
/// byte does.
pub fn text_digest(source: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in source.as_bytes() {
        if byte == b'\r' {
            continue;
        }
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The measured rows by the digest of the text measured. Two documents of
/// one text answer together, each colour used when either uses it.
fn by_digest() -> &'static HashMap<u64, [bool; 4]> {
    static ROWS: OnceLock<HashMap<u64, [bool; 4]>> = OnceLock::new();
    ROWS.get_or_init(|| {
        let mut rows: HashMap<u64, [bool; 4]> = HashMap::new();
        for (_, used, digest) in parse_table(TABLE) {
            if let Some(used) = used {
                let row = rows.entry(digest).or_insert([false; 4]);
                for (slot, used) in row.iter_mut().zip(used) {
                    *slot |= used;
                }
            }
        }
        rows
    })
}

/// The table's lines in order: the stem, the row (`None` for "could not be
/// measured") and the digest of the text measured. A line that does not
/// read (a stem, four of `1`, `0` or `-`, and sixteen hex digits) is left
/// out, and the tests say so.
pub fn parse_table(text: &str) -> Vec<(&str, Option<[bool; 4]>, u64)> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let [stem, flags @ .., digest] = words.as_slice() else { continue };
        if flags.len() != 4 || digest.len() != 16 {
            continue;
        }
        let Ok(digest) = u64::from_str_radix(digest, 16) else { continue };
        if flags.iter().all(|f| *f == "-") {
            rows.push((*stem, None, digest));
            continue;
        }
        let mut used = [false; 4];
        let mut good = true;
        for (slot, flag) in used.iter_mut().zip(flags) {
            match *flag {
                "1" => *slot = true,
                "0" => {}
                _ => good = false,
            }
        }
        if good {
            rows.push((*stem, Some(used), digest));
        }
    }
    rows
}

/// THE MOMENTS the measuring tool captures (examples/colors_used.rs), kept
/// here so a test holds them to the clock the documents read. The tool
/// steps a document 1/30 s at a time at 120 BPM, so a beat is fifteen
/// steps and the beat at step `s` is `s / 15`.
pub mod schedule {
    /// Steps a beat.
    pub const STEPS_PER_BEAT: usize = 15;
    /// The captures, in steps from the document's start: one step after a
    /// beat (the pulse high) or eight steps into one (the pulse low). They
    /// land on every beat of the bar both ways, on the first beat of a
    /// four-bar phrase both ways, in both halves of an eight-bar cycle, at
    /// the frame a new text arrives and at three points of the one and a
    /// half beats after it, and past a 32-beat growth sweep.
    pub const MOMENT_STEPS: [usize; 20] = [
        16, 38, 61, 83, 106, // beats 1, 2.5, 4, 5.5, 7
        121, 128, 136, 143, // the first text change: + 0, 0.47, 1, 1.47 beats
        173, 211, // beats 11.5, 14
        241, 248, // the second phrase's first beat, on and off the pulse
        361, 368, 376, 383, // the second text change: + 0, 0.47, 1, 1.47 beats
        466, 488, 593, // beats 31, 32.5 (the third phrase's first beat), 39.5
    ];
    /// Steps leading into a capture, the capture's own included, whose
    /// signals are held at the fixed levels: enough for a beat latch and a
    /// spawn.
    pub const HOLD_STEPS: usize = 3;
    /// The steps at which every text channel the tool feeds changes: the
    /// first step after beats 8 and 24. The first change lengthens every
    /// line (new letters are born), the second shortens them (letters are
    /// dropped).
    pub const TEXT_CHANGE_STEPS: [usize; 2] = [121, 361];

    /// The capture at `step` is on the pulse (a hit is held before it)
    /// rather than between two beats (a lull is).
    pub fn on_beat(step: usize) -> bool {
        step % STEPS_PER_BEAT == 1
    }

    /// The next step after `step` that opens a beat: a document showing
    /// text is drawn there, as the live view resolves its words every
    /// frame, so a new pick is laid out and stamped on the beat it arrives
    /// and not at the next capture.
    pub fn next_beat_step(step: usize) -> usize {
        let mut next = step + 1;
        while next % STEPS_PER_BEAT != 1 {
            next += 1;
        }
        next
    }
}

// -- THE TEXT RULE ------------------------------------------------------------

const BG: u8 = 1;
const A: u8 = 2;
const B: u8 = 4;
const C: u8 = 8;
const ALL: u8 = BG | A | B | C;

/// A base shader's functions that name palette colours, and which. A
/// document's `shader:` block subclasses one of these; a function it
/// writes replaces the base's, and every function it leaves keeps drawing
/// with what it names. Checked against the shader sources by
/// `the_base_shader_table_matches_the_shader_sources`.
const BASES: &[(&str, &[(&str, u8)])] = &[
    ("DrawVjFxCharts", &[("fx_color", A | B | C)]),
    ("DrawVjFxCity", &[("fx_color", A | B), ("sky_col", BG | A | B), ("pixel", ALL)]),
    ("DrawVjFxCopper", &[("fx_color", A | B | C), ("pixel", BG | A | C)]),
    ("DrawVjFxDomino", &[("fx_color", A | B), ("lamp", C), ("pixel", BG | A | C)]),
    ("DrawVjFxDuo", &[]),
    ("DrawVjFxFirefly", &[("fx_color", A | B | C), ("vertex", BG)]),
    ("DrawVjFxFlock", &[("fx_color", A | B), ("vertex", BG | C)]),
    ("DrawVjFxForge", &[("fx_color", A | B | C), ("vertex", ALL), ("pixel", A)]),
    ("DrawVjFxHarmono", &[("fx_color", A | B), ("vertex", C)]),
    ("DrawVjFxJet", &[("fx_jet_color", A | B | C), ("fx_color", A | B | C), ("pixel", BG | B | C)]),
    ("DrawVjFxLasers", &[("fx_color", A | B | C), ("pixel", C)]),
    ("DrawVjFxPipes", &[("fx_color", A | B), ("pixel", BG | C)]),
    ("DrawVjFxRaymarch", &[("fx_palette", A | B), ("sky", BG | C), ("pixel", C)]),
    ("DrawVjFxScope", &[("fx_color", A | B | C), ("pixel", A | C)]),
    ("DrawVjFxSpectrogram", &[("fx_color", A | B | C), ("pixel", BG | C)]),
    ("DrawVjFxSpectrum", &[("fx_color", A | B | C), ("plate", A | B | C), ("pixel", BG | C)]),
    ("DrawVjFxTiles", &[("fx_color", C), ("pixel", C)]),
    ("DrawVjFxVideomesh", &[("fx_backdrop", BG), ("fx_color", C), ("pixel", BG | C)]),
    ("DrawVjFxMesh", &[("fx_color", A | B | C), ("vertex", C), ("pixel", BG | C)]),
    ("DrawVjFxTerrain", &[("fx_color", A | B | C), ("haze", BG | B | C), ("pixel", BG | A | C)]),
    ("DrawVjFxRibbon", &[("fx_color", A | B | C)]),
    ("DrawVjFxTunnel", &[("fx_color", A | B), ("pixel", BG | C)]),
    ("DrawVjFxParticles", &[("fx_color", A | B)]),
    ("DrawVjFxDepthCloud", &[("fx_color", A | B), ("pixel", BG)]),
    ("DrawVjFxEmitter", &[]),
    ("DrawVjFxScreen", &[]),
    ("DrawVjFxGrid", &[]),
    ("DrawVjFxSimSwarmDraw", &[("fx_color", A | B | C)]),
    ("DrawVjFxFluidView", &[("vertex", BG)]),
    ("DrawVjFxStage", &[("fx_color", A | B | C), ("pixel", ALL)]),
    ("DrawVjFxVista", &[("sky", ALL), ("scene_pixel", ALL)]),
    ("DrawVjFxDemo", &[("env", ALL), ("pal", A | B | C), ("disco_floor", BG), ("scene_pixel", ALL)]),
    ("DrawVjFxMandala", &[("vertex", A | B | C), ("scene_pixel", BG | A | B)]),
];

/// The base shader an engine draws with when its document writes no
/// `shader:` block (doc.rs names, engines.rs `draw_shader`).
fn engine_base(engine: &str) -> Option<&'static str> {
    Some(match engine {
        "screen" => "DrawVjFxScreen",
        // A family written as a kit names its base in the kit.
        _ => return super::engine_kit::bundled_shader(engine),
    })
}

/// `name` as a base the rule knows, and the colours a kit's subclass adds
/// on top of it. A name in `BASES` is itself. A draw shader a bundled kit
/// declares as a subclass of one of them, `mod.draw.<Name> =
/// mod.draw.<Base>{` (the screen kit's `DrawVjFxScreenRing` over
/// `DrawVjFxScreen`, the time ring's), belongs to that kit's family: it is
/// judged as its base, plus every colour its own block names, read from
/// the kit text, so a family's new subclass needs no row of its own. One
/// level only: a subclass of a subclass is unknown and counts every colour.
fn known_base(name: &str) -> Option<(String, u8)> {
    if BASES.iter().any(|(base, _)| *base == name) {
        return Some((name.to_string(), 0));
    }
    let head = format!("mod.draw.{name} = mod.draw.");
    super::engine_kit::BUNDLED.iter().find_map(|(_, source)| {
        let text = strip_comments(source);
        let at = text.find(&head)? + head.len();
        let base: String = text[at..].bytes().take_while(|b| is_ident(*b)).map(char::from).collect();
        let open = at + base.len();
        if text.as_bytes().get(open) != Some(&b'{') || !BASES.iter().any(|(known, _)| *known == base) {
            return None;
        }
        let close = matching_brace(&text, open)?;
        Some((base, mentions(&text[open..close])))
    })
}

/// Which colours a document draws with, judged from its text: every colour
/// its own code names (`col_bg`, `col_a`, `col_b`, `col_c`), every colour
/// a base shader function it does not replace names, and the colours the
/// view hands the engine outside the shader: the ground the scene pass
/// clears to (all but the families that paint every pixel with one
/// full-frame quad: `screen`, `grid`, the two-deck transition, the marcher
/// and the fluid view), the ground and the three accents a fluid field dyes with,
/// and the grounds of a text picture (`input0: "text"`) the document left
/// at their defaults. What it cannot tell (an engine it does not know) it
/// counts as used. A classic `screen` document, with no `shader:` block,
/// draws only its picture, and uses none of the four but the grounds of a
/// text picture. A `kinetic` document counts all four (its kit's stock looks
/// name colours its text does not).
pub fn text_rule(source: &str) -> [bool; 4] {
    let text = strip_comments(source);
    let engine = field(&text, "engine").unwrap_or_default();
    // A kinetic document draws its kit, whose stock looks (finishes, fog,
    // floor) name colours the kit's own text does not: all four count.
    if engine == "kinetic" {
        return [true; 4];
    }
    let hooks = shader_block(&text);
    let named = match &hooks {
        Some((base, _)) => Some(base.as_str()),
        None => engine_base(&engine),
    };
    let Some((base, subclass_colors)) = named.and_then(known_base) else {
        return [true; 4];
    };
    let base_fns = BASES.iter().find(|(name, _)| *name == base).map(|(_, fns)| *fns).unwrap_or_default();
    let base = base.as_str();
    let own_fns: Vec<String> = hooks.as_ref().map(|(_, block)| fn_names(block)).unwrap_or_default();
    let mut used = 0;
    // A classic `screen` document has no scene pass: its picture goes
    // straight to the stage chain, and only a text picture's grounds below
    // can carry a palette colour into it.
    let classic_screen = base == "DrawVjFxScreen" && hooks.is_none();
    if !classic_screen {
        used |= mentions(&text) | subclass_colors;
        for (name, colors) in base_fns {
            if !own_fns.iter().any(|own| own == name) {
                used |= colors;
            }
        }
        let full_frame = matches!(base, "DrawVjFxScreen" | "DrawVjFxGrid" | "DrawVjFxDuo" | "DrawVjFxRaymarch" | "DrawVjFxFluidView");
        if !full_frame {
            used |= BG;
        }
    }
    if engine == "fluid" {
        used |= ALL;
    }
    if text.contains("kind: \"fluid\"") {
        used |= A | B | C;
    }
    if field(&text, "input0").as_deref() == Some("text") {
        if field(&text, "text_bg").is_none() {
            used |= BG;
        }
        if field(&text, "text_layout").as_deref() == Some("stripes") && field(&text, "text_bg2").is_none() {
            used |= B;
        }
    }
    [used & BG != 0, used & A != 0, used & B != 0, used & C != 0]
}

/// The source with every `//` comment cut: a colour named in prose is not
/// drawn with.
fn strip_comments(source: &str) -> String {
    source.lines().map(|line| line.split("//").next().unwrap_or_default()).collect::<Vec<_>>().join("\n")
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The palette colours `code` names, as the four bits.
fn mentions(code: &str) -> u8 {
    let bytes = code.as_bytes();
    let mut out = 0;
    for (word, bit) in [("col_bg", BG), ("col_a", A), ("col_b", B), ("col_c", C)] {
        let mut from = 0;
        while let Some(at) = code[from..].find(word).map(|i| i + from) {
            let end = at + word.len();
            let before = at == 0 || !is_ident(bytes[at - 1]);
            let after = end >= bytes.len() || !is_ident(bytes[end]);
            if before && after {
                out |= bit;
                break;
            }
            from = end;
        }
    }
    out
}

/// A top-level `key:` value as written, quotes dropped: the key opens its
/// line or follows a `{` or `,` (the seeding module's scanner rule).
fn field(text: &str, key: &str) -> Option<String> {
    let needle = format!("{key}:");
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(at) = text[from..].find(&needle).map(|i| i + from) {
        from = at + needle.len();
        if at > 0 && is_ident(bytes[at - 1]) {
            continue;
        }
        let line_start = bytes[..at].iter().rposition(|b| *b == b'\n').map(|i| i + 1).unwrap_or(0);
        let opens_line = bytes[line_start..at].iter().all(u8::is_ascii_whitespace);
        let prev = bytes[..at].iter().rev().find(|b| !b.is_ascii_whitespace()).copied();
        if !opens_line && !matches!(prev, None | Some(b'{') | Some(b',')) {
            continue;
        }
        let rest = text[from..].lines().next().unwrap_or_default().trim();
        let value = rest.split(&[',', '}'][..]).next().unwrap_or_default().trim().trim_matches('"');
        let word = value.split(|c: char| c == '"' || c.is_whitespace()).next().unwrap_or_default();
        return Some(word.to_string());
    }
    None
}

/// The document's `shader: draw.<Base> { ... }`: the base's name and the
/// block.
fn shader_block(text: &str) -> Option<(String, String)> {
    let at = text.find("shader: draw.")?;
    let rest = &text[at + "shader: draw.".len()..];
    let name: String = rest.bytes().take_while(|b| is_ident(*b)).map(char::from).collect();
    let open = at + "shader: draw.".len() + rest.find('{')?;
    let close = matching_brace(text, open)?;
    Some((name, text[open..close].to_string()))
}

/// The index just past the `}` that closes the `{` at `open`.
fn matching_brace(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, b) in text.bytes().enumerate().skip(open) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The functions a block defines at its own top level (`name: fn(...)`),
/// in order, with their bodies.
fn fn_bodies(block: &str) -> Vec<(String, String)> {
    let bytes = block.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b':' if depth == 1 => {
                let after = block[i + 1..].trim_start();
                if after.starts_with("fn") && after[2..].trim_start().starts_with('(') {
                    let name_end = block[..i].trim_end().len();
                    let name_start = block[..name_end].bytes().rposition(|b| !is_ident(b)).map(|p| p + 1).unwrap_or(0);
                    let name = &block[name_start..name_end];
                    let body_open = block[i..].find('{').map(|p| p + i);
                    if let (false, Some(open)) = (name.is_empty(), body_open) {
                        let close = matching_brace(block, open).unwrap_or(block.len());
                        out.push((name.to_string(), block[open..close].to_string()));
                        i = close;
                        continue;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn fn_names(block: &str) -> Vec<String> {
    fn_bodies(block).into_iter().map(|(name, _)| name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every document in the workspace's resources/effects: its stem and
    /// its text.
    fn docs_on_disk() -> Vec<(String, String)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/effects");
        let mut docs: Vec<(String, String)> = std::fs::read_dir(&dir)
            .expect("the effects directory")
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let stem = e.file_name().to_string_lossy().strip_suffix(".splash").map(str::to_string)?;
                Some((stem, std::fs::read_to_string(e.path()).expect("a document")))
            })
            .collect();
        docs.sort();
        docs
    }

    /// The table's row for the document stem `stem`, whatever text it was
    /// measured from: `None` when the table has no line for it or could
    /// not measure it.
    fn measured(stem: &str) -> Option<[bool; 4]> {
        parse_table(TABLE).into_iter().find(|(s, _, _)| *s == stem).and_then(|(_, used, _)| used)
    }

    /// What is wrong with `table` against the documents `docs` (stem and
    /// text): a line that does not read, a document with two lines, a
    /// document with no line, a line with no document, and a line measured
    /// from another text than the document has now.
    fn table_problems(table: &str, docs: &[(String, String)]) -> Vec<String> {
        let mut problems = Vec::new();
        let rows = parse_table(table);
        let lines = table.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).count();
        if rows.len() != lines {
            problems.push(format!(
                "{} line(s) do not read: a stem, four of 1, 0 or -, and a sixteen-digit digest",
                lines - rows.len()
            ));
        }
        let mut digests: HashMap<&str, u64> = HashMap::new();
        for (stem, _, digest) in &rows {
            if digests.insert(stem, *digest).is_some() {
                problems.push(format!("{stem} has two lines"));
            }
        }
        for (stem, text) in docs {
            match digests.get(stem.as_str()) {
                None => problems.push(format!("no line for {stem}")),
                Some(digest) if *digest != text_digest(text) => {
                    problems.push(format!("{stem} was measured from another text than it has now"))
                }
                Some(_) => {}
            }
        }
        for stem in digests.keys() {
            if !docs.iter().any(|(s, _)| s == stem) {
                problems.push(format!("a line but no document for {stem}"));
            }
        }
        problems.sort();
        problems
    }

    /// THE TABLE CANNOT GO STALE SILENTLY: every document on disk has a
    /// line, measured from the text it has now; every line names a
    /// document on disk, once, and reads. A new document or an edited one
    /// fails this until the tool measures it.
    #[test]
    fn every_document_has_a_line_and_every_line_a_document() {
        let problems = table_problems(TABLE, &docs_on_disk());
        assert!(
            problems.is_empty(),
            "resources/effects/colors_used.txt is out of date — run \
             `COLORS_USED_STALE=1 cargo run --release -p makepad-stage-vj-fx --example colors_used` \
             to measure the documents it names: {problems:#?}"
        );
    }

    /// The check itself, on a table and documents of its own: an edit is
    /// caught as surely as an addition or a removal, and line endings are
    /// not an edit.
    #[test]
    fn the_table_check_catches_an_edited_document() {
        let docs = vec![
            ("x_tunnel".to_string(), "{\n    engine: \"tunnel\"\n}\n".to_string()),
            ("x_screen".to_string(), "{\n    engine: \"screen\"\n}\n".to_string()),
        ];
        let line = |stem: &str, text: &str| format!("{stem} 1 0 1 0 {:016x}\n", text_digest(text));
        let table = format!("# the head\n{}{}", line("x_tunnel", &docs[0].1), line("x_screen", &docs[1].1));
        assert!(table_problems(&table, &docs).is_empty());

        let mut edited = docs.clone();
        edited[1].1 = edited[1].1.replace("engine: \"screen\"", "engine: \"screen\"\n    seed: 2");
        assert_eq!(table_problems(&table, &edited), ["x_screen was measured from another text than it has now"]);

        let mut crlf = docs.clone();
        crlf[0].1 = crlf[0].1.replace('\n', "\r\n");
        assert!(table_problems(&table, &crlf).is_empty());

        let mut added = docs.clone();
        added.push(("x_new".to_string(), "{ engine: \"fluid\" }".to_string()));
        assert_eq!(table_problems(&table, &added), ["no line for x_new"]);
        assert_eq!(table_problems(&table, &docs[..1]), ["a line but no document for x_screen"]);
        let twice = format!("{table}{}", line("x_tunnel", &docs[0].1));
        assert_eq!(table_problems(&twice, &docs), ["x_tunnel has two lines"]);
        let old_form = format!("{table}x_old 1 1 1 1\n");
        assert!(table_problems(&old_form, &docs)[0].contains("do not read"));
    }

    #[test]
    fn a_bundled_document_answers_its_measured_row_and_an_edited_one_the_rule() {
        let presets = crate::effects::seed::bundled_presets();
        let rows: HashMap<&str, (Option<[bool; 4]>, u64)> =
            parse_table(TABLE).into_iter().map(|(stem, used, digest)| (stem, (used, digest))).collect();
        let mut answered = 0;
        for (stem, source) in presets {
            match rows.get(stem) {
                Some((Some(row), digest)) if *digest == text_digest(source) => {
                    assert_eq!(colors_used(source), *row, "{stem}");
                    answered += 1;
                }
                _ => assert_eq!(colors_used(source), text_rule(source), "{stem}"),
            }
        }
        assert!(answered > 0 || presets.is_empty(), "the table measured nothing");
        // One character changed is no longer the document the tool measured;
        // the same text with other line endings still is.
        let (stem, source) = presets.iter().find(|(stem, _)| *stem == "331_star_crawl").expect("the star crawl");
        let edited = format!("{source}\n");
        assert_eq!(colors_used(&edited), text_rule(&edited), "{stem} edited");
        if let Some((Some(row), _)) = rows.get(stem) {
            assert_eq!(colors_used(&source.replace("\r\n", "\n").replace('\n', "\r\n")), *row, "{stem} with CRLF");
        }
        assert_eq!(measured("no_such_document"), None);
    }

    #[test]
    fn the_table_reads_ones_zeros_and_unmeasured() {
        let rows = parse_table(
            "# a comment\n\nx_one 1 0 1 0 00000000000000ff\nx_two - - - - 0123456789abcdef\n\
             x_bad 1 0 1 00000000000000ff\nx_worse 1 0 2 0 00000000000000ff\nx_bare 1 0 1 0\nx_short 1 0 1 0 ff\n",
        );
        assert_eq!(
            rows,
            vec![("x_one", Some([true, false, true, false]), 0xff), ("x_two", None, 0x0123_4567_89ab_cdef)]
        );
    }

    /// The digest is FNV-1a over every byte but the carriage returns.
    #[test]
    fn the_digest_reads_every_byte_but_a_carriage_return() {
        assert_eq!(text_digest(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(text_digest("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(text_digest("a\r\nb\r\n"), text_digest("a\nb\n"));
        assert_ne!(text_digest("a\nb\n"), text_digest("a\nb\n\n"));
        assert_ne!(text_digest("col_a"), text_digest("col_b"));
    }

    /// THE MOMENTS REACH WHAT THE DOCUMENTS KEY ON: the first beat of a
    /// bar and of a phrase, on the pulse and off it (a phrase flash that
    /// lights one beat in sixteen), and the beats after a new text (cubes
    /// in flight between two texts, letters born into a longer line).
    #[test]
    fn the_moments_cover_what_the_documents_key_on() {
        use schedule::*;
        let beats = |step: usize| step as f64 / STEPS_PER_BEAT as f64;
        let beat = |step: usize| step / STEPS_PER_BEAT;
        assert!(MOMENT_STEPS[0] >= HOLD_STEPS);
        for pair in MOMENT_STEPS.windows(2) {
            assert!(pair[1] >= pair[0] + HOLD_STEPS, "the holds before {} and {} overlap", pair[0], pair[1]);
        }
        for step in MOMENT_STEPS {
            let into = step % STEPS_PER_BEAT;
            assert!(into == 1 || into == 8, "step {step} is neither on the pulse nor between two beats");
        }
        for of_bar in 0..4 {
            for on in [true, false] {
                assert!(
                    MOMENT_STEPS.iter().any(|&s| beat(s) % 4 == of_bar && on_beat(s) == on),
                    "no capture on beat {of_bar} of the bar with the pulse {}",
                    if on { "high" } else { "low" }
                );
            }
        }
        for on in [true, false] {
            assert!(
                MOMENT_STEPS.iter().any(|&s| beat(s) >= 16 && beat(s) % 16 == 0 && on_beat(s) == on),
                "no capture on the first beat of a later phrase with the pulse {}",
                if on { "high" } else { "low" }
            );
        }
        for half in 0..2 {
            let n = MOMENT_STEPS.iter().filter(|&&s| (beat(s) / 16) % 2 == half).count();
            assert!(n >= 4, "{n} captures in half {half} of the eight-bar cycle");
        }
        assert!(beats(MOMENT_STEPS[0]) < 2.0, "the first capture misses the text built at load morphing in");
        assert!(beats(MOMENT_STEPS[MOMENT_STEPS.len() - 1]) > 33.0, "the captures end inside a 32-beat sweep");
        for change in TEXT_CHANGE_STEPS {
            assert!(change > 0 && on_beat(change), "the text change at step {change} is not where text is drawn");
            for (from, to) in [(0.0, 0.0), (0.4, 0.6), (0.9, 1.1), (1.4, 1.6)] {
                assert!(
                    MOMENT_STEPS.iter().any(|&s| {
                        let after = beats(s) - beats(change);
                        s >= change && after >= from - 1e-9 && after <= to + 1e-9
                    }),
                    "no capture {from}..{to} beats after the text change at step {change}"
                );
            }
        }
        assert_eq!([next_beat_step(0), next_beat_step(1), next_beat_step(15), next_beat_step(16)], [1, 16, 16, 31]);
    }

    #[test]
    fn the_text_rule_reads_the_engine_the_hooks_and_the_view() {
        // A classic screen document draws its picture and nothing else.
        assert_eq!(text_rule("{\n    engine: \"screen\"\n    post: [Blur{levels: 2}]\n}"), [false; 4]);
        // With a shader of its own, what the shader names; the quad covers
        // the ground the pass clears to.
        let screen = "{\n    engine: \"screen\"\n    shader: draw.DrawVjFxScreen {\n        fx_color: fn(uv: vec2, content: vec4) -> vec4 {\n            // self.col_bg is not read here\n            return content.mix(self.col_a, 0.5)\n        }\n    }\n}";
        assert_eq!(text_rule(screen), [false, true, false, false]);
        // The screen kit's own subclass (the time ring's) is judged as the
        // screen base it derives from: the past of the picture is no colour.
        let ring = "{\n    engine: \"screen\"\n    shader: draw.DrawVjFxScreenRing {\n        fx_color: fn(uv: vec2, content: vec4, cmix: float) -> vec4 {\n            return self.ring_back(uv, 1.0)\n        }\n    }\n}";
        assert_eq!(text_rule(ring), [false; 4]);
        // A tunnel that replaces its colour hook keeps the rails (col_c)
        // and the fog (col_bg) of the base pixel function.
        let tunnel = "{\n    engine: \"tunnel\"\n    shader: draw.DrawVjFxTunnel {\n        fx_color: fn(t: float, attr: vec4) -> vec4 {\n            return self.col_a\n        }\n    }\n}";
        assert_eq!(text_rule(tunnel), [true, true, false, true]);
        // The stock tunnel, no block at all: the base's own.
        assert_eq!(text_rule("{ engine: \"tunnel\" }"), [true; 4]);
        // Particles over the cleared ground, their hook replaced by one
        // that names only b.
        let particles = "{\n    engine: \"particles\"\n    shader: draw.DrawVjFxParticles {\n        fx_color: fn(attr: vec4) -> vec4 { return self.col_b }\n    }\n}";
        assert_eq!(text_rule(particles), [true, false, true, false]);
        // Emitters draw their sparks in the colours their spawns carry.
        assert_eq!(text_rule("{ engine: \"emitters\" }"), [true, false, false, false]);
        // A fluid dyes with the three accents over its ground.
        assert_eq!(text_rule("{ engine: \"fluid\" }"), [true; 4]);
        // A two-deck transition that names no colour draws none.
        assert_eq!(text_rule("{ engine: \"transition\" }"), [false; 4]);
        // A text picture's stripes take b where the document left them.
        let stripes = "{\n    engine: \"screen\"\n    input0: \"text\"\n    text_layout: \"stripes\"\n    shader: draw.DrawVjFxScreen {\n        fx_color: fn(uv: vec2, content: vec4) -> vec4 { return content }\n    }\n}";
        assert_eq!(text_rule(stripes), [true, false, true, false]);
        let written = stripes.replace("text_layout: \"stripes\"", "text_layout: \"stripes\"\n    text_bg: #x000000\n    text_bg2: #x101010");
        assert_eq!(text_rule(&written), [false; 4]);
        // An engine it does not know: every colour.
        assert_eq!(text_rule("{ engine: \"hologram\" }"), [true; 4]);
    }

    #[test]
    fn the_scanners_read_code_not_prose() {
        assert_eq!(mentions("self.col_a + self.col_bg"), A | BG);
        assert_eq!(mentions("self.col_ab + xcol_c + col_b2"), 0);
        assert_eq!(mentions(&strip_comments("return x // self.col_c\n")), 0);
        assert_eq!(field("{\n    engine: \"tunnel\"\n}", "engine").as_deref(), Some("tunnel"));
        assert_eq!(field("{ engine: \"tunnel\", seed: 3 }", "engine").as_deref(), Some("tunnel"));
        assert_eq!(field("{\n    xengine: \"tunnel\"\n}", "engine"), None);
        let block = "{\n    fx_color: fn(t: float) -> vec4 { if t > 0.5 { return self.col_a } return self.col_b }\n    helper: fn() -> float { return 1.0 }\n}";
        let fns = fn_bodies(block);
        assert_eq!(fns.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["fx_color", "helper"]);
        assert_eq!(mentions(&fns[0].1), A | B);
    }

    /// The base shaders as their sources define them, scanned the way the
    /// rule scans a document: every `mod.draw.DrawVjFx... = set_type_default()`
    /// block in the effects sources, and the colours each function names.
    fn scanned_bases() -> Vec<(String, Vec<(String, u8)>)> {
        let kits = crate::effects::engine_kit::BUNDLED.iter().map(|(_, text)| *text);
        let sources = [
            include_str!("shaders.rs"),
        ];
        let mut out = Vec::new();
        for source in sources.into_iter().chain(kits) {
            let text = strip_comments(source);
            let mut from = 0;
            while let Some(at) = text[from..].find("mod.draw.DrawVjFx").map(|i| i + from) {
                from = at + 1;
                let name: String =
                    text[at + "mod.draw.".len()..].bytes().take_while(|b| is_ident(*b)).map(char::from).collect();
                let head = &text[at..];
                // A kit's base: `mod.draw.DrawVjFxX = mod.draw.DrawVjFxBase{`.
                let kit_head = format!("mod.draw.{name} = mod.draw.DrawVjFxBase{{");
                let open = if head.starts_with(&kit_head) {
                    at + kit_head.len() - 1
                } else {
                    let Some(marker) = head.find("::script_shader(vm)){") else { continue };
                    if !head[..marker].contains(" = set_type_default() do #(") || head[..marker].contains('\n') {
                        continue;
                    }
                    at + marker + "::script_shader(vm)){".len() - 1
                };
                let Some(close) = matching_brace(&text, open) else { continue };
                let fns = fn_bodies(&text[open..close])
                    .into_iter()
                    .map(|(name, body)| (name, mentions(&body)))
                    .filter(|(_, colors)| *colors != 0)
                    .collect();
                out.push((name, fns));
            }
        }
        out
    }

    /// The rule's table of base shaders is the shaders as written: a base
    /// function that starts or stops naming a colour fails this until
    /// `BASES` says so too.
    #[test]
    fn the_base_shader_table_matches_the_shader_sources() {
        let scanned = scanned_bases();
        assert!(scanned.len() >= 25, "found only {} base shaders", scanned.len());
        for (name, fns) in &scanned {
            if name == "DrawVjFxBackdrop" {
                // The content backdrop is the view's, not a document's base:
                // it draws the ground the rule already counts.
                continue;
            }
            let Some((_, table)) = BASES.iter().find(|(base, _)| base == name) else {
                if fns.is_empty() {
                    continue; // an update shader that names no colour
                }
                panic!("{name} names colours {fns:?} and is not in BASES");
            };
            let table: Vec<(String, u8)> = table.iter().map(|(f, c)| (f.to_string(), *c)).collect();
            assert_eq!(&table, fns, "{name}: BASES and the shader source disagree");
        }
        for (base, _) in BASES {
            assert!(scanned.iter().any(|(name, _)| name == base), "{base} is in BASES but no source defines it");
        }
    }

    /// The measured rows beside the text rule: `(stem, measured, rule)`,
    /// for the bundled documents measured as they are now.
    fn rule_against_measurement() -> Vec<(&'static str, [bool; 4], [bool; 4])> {
        let rows = parse_table(TABLE);
        crate::effects::seed::bundled_presets()
            .iter()
            .filter_map(|(stem, source)| {
                let (_, used, _) = rows.iter().find(|(s, _, digest)| s == stem && *digest == text_digest(source))?;
                used.map(|row| (*stem, row, text_rule(source)))
            })
            .collect()
    }

    /// THE RULE ERRS TOWARD USED: over the whole measured library it never
    /// calls a colour unused that the measurement found drawn with, so a
    /// livecoded fork of any of these is never dimmed where the original
    /// would not be.
    #[test]
    fn the_text_rule_never_dims_a_colour_the_measurement_found() {
        let rows = rule_against_measurement();
        assert!(!rows.is_empty(), "the table measured nothing");
        let dimmed: Vec<String> = rows
            .iter()
            .filter(|(_, row, rule)| (0..4).any(|c| row[c] && !rule[c]))
            .map(|(stem, row, rule)| format!("{stem}: measured {}, rule {}", flags(row), flags(rule)))
            .collect();
        assert!(dimmed.is_empty(), "the text rule dims colours these documents draw with: {dimmed:#?}");
    }

    fn flags(used: &[bool; 4]) -> String {
        used.iter().map(|u| if *u { '1' } else { '0' }).collect()
    }

    #[test]
    fn every_bundled_engine_has_a_base() {
        for (stem, source) in crate::effects::seed::bundled_presets() {
            let text = strip_comments(source);
            let engine = field(&text, "engine").unwrap_or_default();
            if engine == "kinetic" {
                assert!(field(&text, "kit").and_then(|kit| makepad_kinetic_kits::kit(&kit)).is_some(), "{stem}: names no kinetic kit");
                continue;
            }
            let base = shader_block(&text).map(|(base, _)| base).or_else(|| engine_base(&engine).map(str::to_string));
            let known = base.as_deref().and_then(known_base).is_some();
            assert!(known, "{stem}: engine {engine:?} has no base in the text rule");
        }
    }
}
