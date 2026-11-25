//! Text feed — the named text CHANNELS a host fills and the PICK policy
//! that turns one channel plus a document's request into the string(s) an
//! effect shows this frame.
//!
//! The split is deliberate: the HOST knows things (what the console field
//! says, which lyric is being sung, the live deck's tags, the chat
//! transcript, what an RSS fetch returned), the DOCUMENT asks for things
//! (`text_source`, `pick`, `pick_beats`, `pick_count`, `case`), and the
//! engines only ever see the result — a [`TextPick`]: lines, a progress
//! figure and a revision. Nothing in here touches a window, a texture or a
//! socket; the whole module is a pure function of its inputs and a beat
//! position, which is what makes it testable and what keeps a text engine
//! from ever having to know where its words came from.
//!
//! # Channels and revisions
//!
//! [`TextFeed::set`] is the only producer entry point. It replaces a
//! channel's lines and bumps that channel's revision ONLY when the lines
//! actually differ, so a host that re-sets the same title every frame
//! keeps its revision, and nothing downstream rebuilds. `progress` (the
//! sung fraction, the window index) is updated unconditionally: it is a
//! per-frame figure, not content.
//!
//! # Sources
//!
//! A request's `source` names where the lines come from (design section 3):
//! the document's own `literal`; the host channels `input` (left empty
//! by the console, so it falls back to the literal), `lyrics`,
//! `lyrics_next`, `lyrics_window`, `lyrics_words`, `title`, `artist`,
//! `chat`; the view-side `clock`, `date` and `bpm` (resolved here from the
//! wall clock and `feed.bpm`); and `rss` / `file`, which read a channel
//! named after the request itself (`rss:<url>`, `file:<path>` — see
//! [`channel_key`]) that the VIEW fills from its fetcher. An unknown source
//! resolves to the literal; the view warns ([`known_source`]), resolve
//! stays quiet. An EMPTY source falls back to the literal, and an empty
//! literal yields an empty pick — the engine then shows its own fallback,
//! never a blank frame (the idle law for text).
//!
//! # The pick
//!
//! The slot is `floor(beat_pos / pick_beats)`: a pure function of the song
//! clock, so cueing an hour into a set lands mid-pattern with nothing
//! accumulated (the bounded-look law of CONTRACT.md). `pick_beats <= 0`
//! means one slot forever. The random modes hash `(slot, seed)` — no RNG
//! state, the same slot always shows the same text — and pick DISTINCT
//! positions. `shuffle` is one seeded permutation of the lines walked
//! sequentially. `case` is applied last, after the pick.
//!
//! # The revision
//!
//! `TextPick::revision` is a stable hash of the picked lines (0 for an
//! empty pick). It changes exactly when the shown text changes and not
//! otherwise: a channel that grows every sung word (`lyrics_words`) does
//! not make a random pick that happens to land on the same word rebuild
//! its mesh. Consumers compare revisions, never content.
//!
//! # Scramble (`scramble_beats`, `scramble_chars`)
//!
//! A document with `scramble_beats > 0` makes every CHANGED pick arrive as
//! junk and decode. The [`PickCache`] remembers the beat a pick revision
//! first appeared on (the first pick after a load counts as a change); for
//! the next `scramble_beats` beats its resolve returns a per-frame decode
//! ([`scramble_lines`]) instead of the pick: character i starts decoding
//! at its share of the first half of the window and settles a third of the
//! window later (a hashed jitter on both, [`scramble_span`]); before its
//! start it is a junk character from `scramble_chars` (default symbols and
//! digits) redrawn [`SCRAMBLE_TICKS_PER_BEAT`] times a beat, between start
//! and end it flickers between junk and itself, after its end it is itself;
//! white space stays white space. The decode's revision is the hash of the
//! SHOWN lines, so it moves on every tick that changes a character and
//! lands on the pick's own revision when the last character settles —
//! downstream sees an ordinary text change per tick. The decode is keyed on
//! the beat, not on frames, so it is a pure function of (pick, beat, seed).
//!
//! The price differs by path. The text TEXTURE (`input0: "text"`) redraws
//! one small offscreen pass per changed tick — cheap. The text ENGINE
//! rebuilds its glyph mesh on every changed revision, so during the window
//! it relays out and rebuilds several times a beat; a line of letters costs
//! a few milliseconds a rebuild, fine for a lyric line and not something to
//! run over a page of text. Outside the window nothing extra runs. The
//! uncached [`resolve`] / [`resolve_at`] have no memory and never scramble.
//!
//! # Cost
//!
//! A channel's lines are SHARED (`Arc`): handing a feed to a view
//! ([`TextFeed::adopt`]) or re-setting a fetched channel every frame
//! ([`TextFeed::set_shared`]) copies a pointer, never the lines. A view
//! resolves through a [`PickCache`], which redoes the pick only when its
//! inputs move (the channel, the slot, the seed, the request, the clock
//! second) and otherwise hands back the last pick with this frame's
//! progress. So a 20k-line book costs its split into words once per
//! channel change, not once per frame.

use std::collections::HashMap;
use std::sync::Arc;


/// One channel's current content.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextChannel {
    /// Shared: cloning a channel (or a whole feed) copies a pointer.
    pub lines: Arc<Vec<String>>,
    /// Lyrics: the sung fraction of the current line; lyrics_window: the
    /// current line's index over the window length. 0 elsewhere.
    pub progress: f32,
    /// Bumped by the producer whenever `lines` change.
    pub revision: u64,
}

/// Everything a host knows this frame, keyed by source name
/// ("lyrics", "lyrics_next", "lyrics_window", "lyrics_words", "title",
/// "artist", "chat"; `input` is a known source no console fills, so it
/// shows the document's own text). Clock/date/bpm/rss/file are resolved inside
/// the view from the wall clock and the request itself.
#[derive(Clone, Debug, Default)]
pub struct TextFeed {
    pub channels: HashMap<String, TextChannel>,
    /// Beats per minute for the `bpm` source.
    pub bpm: f32,
}

/// The pick policy of a document.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TextPickMode {
    All,
    Sequential,
    RandomLine,
    RandomWord,
    Shuffle,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TextCase {
    AsIs,
    Upper,
    Lower,
}

/// What a document asked for (its text keys, parsed by doc.rs).
#[derive(Clone, PartialEq, Debug)]
pub struct TextRequest {
    pub source: String,
    pub literal: String,
    pub rss_url: Option<String>,
    pub file_path: Option<String>,
    pub pick: Option<TextPickMode>,
    pub pick_beats: f32,
    pub pick_count: usize,
    pub case: TextCase,
    /// `scramble_beats`: beats a CHANGED pick decodes over, letter by
    /// letter out of junk (module docs, "Scramble"); 0 = off.
    pub scramble_beats: f32,
    /// `scramble_chars`: the junk alphabet (white space in it is ignored).
    pub scramble_chars: String,
}

/// The resolved text for one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextPick {
    pub lines: Vec<String>,
    pub progress: f32,
    /// Changes exactly when `lines` change.
    pub revision: u64,
}

/// The source names resolve understands, in the order of the design table.
pub const SOURCES: [&str; 14] = [
    "literal",
    "input",
    "lyrics",
    "lyrics_next",
    "lyrics_window",
    "lyrics_words",
    "title",
    "artist",
    "clock",
    "date",
    "bpm",
    "chat",
    "rss",
    "file",
];

/// The host channels that also come PER DECK: `<base>_a` carries deck A's
/// own, `<base>_b` deck B's, and the bare name stays the LIVE deck's (the
/// one the room hears). A document may name either; a console override
/// ([`TextOverride`]) picks one for it.
pub const DECK_BASES: [&str; 6] = ["lyrics", "lyrics_next", "lyrics_window", "lyrics_words", "title", "artist"];

/// A source name split into its base and its deck suffix (`"_a"`, `"_b"`,
/// or `""` for the live deck and for every source that has no deck form):
/// `lyrics_window_b` is (`lyrics_window`, `_b`).
pub fn split_deck(name: &str) -> (&str, &str) {
    for suffix in ["_a", "_b"] {
        if let Some(base) = name.strip_suffix(suffix) {
            if DECK_BASES.contains(&base) {
                return (base, &name[base.len()..]);
            }
        }
    }
    (name, "")
}

/// The document defaults for the text keys (design section 3).
pub const DEFAULT_PICK_BEATS: f32 = 4.0;
pub const DEFAULT_PICK_COUNT: usize = 1;
/// The most lines (or words) one pick takes: a glyph sheet laid on a grid
/// wants a few hundred single glyphs.
pub const MAX_PICK_COUNT: usize = 512;
/// The scramble's junk alphabet when the document names none: symbols and
/// digits every theme font carries.
pub const DEFAULT_SCRAMBLE_CHARS: &str = "#%&*+=?!<>/[]{}$@0123456789";
/// Junk ticks per beat: a junk letter is redrawn eight times a beat (every
/// three or four frames at 120 BPM).
pub const SCRAMBLE_TICKS_PER_BEAT: f64 = 8.0;
/// The longest decode a document may ask for, in beats.
pub const MAX_SCRAMBLE_BEATS: f32 = 64.0;

/// The sources whose `progress` is a SUNG FRACTION (the karaoke sources).
/// Only these lift and sweep the text by their progress; every other
/// source's figure (the clock's second, the lyric window's index) is data
/// a document may read, never a sweep.
pub fn is_lyric_source(source: &str) -> bool {
    matches!(split_deck(source.trim()).0, "lyrics" | "lyrics_next")
}

/// The channels a VIEW fills itself (`rss:<url>`, `file:<path>`); a host's
/// feed never carries them, and [`TextFeed::adopt`] keeps them.
pub fn is_view_channel(key: &str) -> bool {
    key.starts_with("rss:") || key.starts_with("file:")
}

impl TextPickMode {
    /// The document's `pick:` word; `None` for a word this module does not
    /// know (the caller warns and falls back to the source default).
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "all" => Self::All,
            "sequential" | "seq" | "next" => Self::Sequential,
            "random_line" | "random" | "line" => Self::RandomLine,
            "random_word" | "word" | "words" => Self::RandomWord,
            "shuffle" | "shuffled" => Self::Shuffle,
            _ => return None,
        })
    }
}

impl TextCase {
    /// The document's `case:` word; `None` for an unknown one.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "as_is" | "asis" | "as-is" | "none" => Self::AsIs,
            "upper" | "uppercase" | "caps" => Self::Upper,
            "lower" | "lowercase" => Self::Lower,
            _ => return None,
        })
    }

    pub fn apply(self, s: &str) -> String {
        match self {
            Self::AsIs => s.to_string(),
            Self::Upper => s.to_uppercase(),
            Self::Lower => s.to_lowercase(),
        }
    }
}

impl Default for TextRequest {
    fn default() -> Self {
        Self {
            source: "literal".to_string(),
            literal: String::new(),
            rss_url: None,
            file_path: None,
            pick: None,
            pick_beats: DEFAULT_PICK_BEATS,
            pick_count: DEFAULT_PICK_COUNT,
            case: TextCase::AsIs,
            scramble_beats: 0.0,
            scramble_chars: DEFAULT_SCRAMBLE_CHARS.to_string(),
        }
    }
}

impl TextRequest {
    /// A request for the document's own text, everything else default.
    pub fn literal(text: &str) -> Self {
        Self { literal: text.to_string(), ..Default::default() }
    }

    /// A request on a named source with the document's `text:` as fallback.
    pub fn source(source: &str, fallback: &str) -> Self {
        Self { source: source.to_string(), literal: fallback.to_string(), ..Default::default() }
    }
}

impl TextFeed {
    /// Replace a channel's lines and progress. The revision moves only when
    /// the lines differ from what the channel held, so an unchanged frame
    /// keeps its revision; a channel set for the first time gets revision 1
    /// (0 is "never set").
    pub fn set(&mut self, name: &str, lines: Vec<String>, progress: f32) {
        let progress = if progress.is_finite() { progress } else { 0.0 };
        match self.channels.get_mut(name) {
            Some(ch) => {
                if *ch.lines != lines {
                    ch.lines = Arc::new(lines);
                    ch.revision = ch.revision.wrapping_add(1).max(1);
                }
                ch.progress = progress;
            }
            None => {
                self.channels.insert(
                    name.to_string(),
                    TextChannel { lines: Arc::new(lines), progress, revision: 1 },
                );
            }
        }
    }

    /// [`Self::set`] with lines the caller already shares: the same `Arc`
    /// as last time is a pointer compare, so a fetcher that re-sets its
    /// lines every frame pays nothing. Equal lines in a new `Arc` keep the
    /// revision (and adopt the new pointer, so the next frame is cheap).
    pub fn set_shared(&mut self, name: &str, lines: Arc<Vec<String>>, progress: f32) {
        let progress = if progress.is_finite() { progress } else { 0.0 };
        match self.channels.get_mut(name) {
            Some(ch) => {
                if !Arc::ptr_eq(&ch.lines, &lines) {
                    if *ch.lines != *lines {
                        ch.revision = ch.revision.wrapping_add(1).max(1);
                    }
                    ch.lines = lines;
                }
                ch.progress = progress;
            }
            None => {
                self.channels.insert(name.to_string(), TextChannel { lines, progress, revision: 1 });
            }
        }
    }

    /// Take a host's channels for this frame. The lines are shared, so a
    /// channel costs a pointer; the channels this feed fills itself
    /// ([`is_view_channel`]) are kept, every other channel the host no
    /// longer has is dropped.
    pub fn adopt(&mut self, host: &TextFeed) {
        self.bpm = host.bpm;
        self.channels.retain(|k, _| is_view_channel(k) || host.channels.contains_key(k));
        for (k, ch) in &host.channels {
            if is_view_channel(k) {
                continue;
            }
            match self.channels.get_mut(k) {
                Some(mine) => {
                    if !Arc::ptr_eq(&mine.lines, &ch.lines) || mine.revision != ch.revision {
                        mine.lines = ch.lines.clone();
                        mine.revision = ch.revision;
                    }
                    mine.progress = ch.progress;
                }
                None => {
                    self.channels.insert(k.clone(), ch.clone());
                }
            }
        }
    }

    /// Convenience for the one-line sources: `set` with a single line, or
    /// with no lines at all when the text is blank.
    pub fn set_line(&mut self, name: &str, line: &str, progress: f32) {
        let lines = if line.trim().is_empty() { Vec::new() } else { vec![line.to_string()] };
        self.set(name, lines, progress);
    }

    /// Update a channel's per-frame figure without touching its lines.
    pub fn set_progress(&mut self, name: &str, progress: f32) {
        if let Some(ch) = self.channels.get_mut(name) {
            ch.progress = if progress.is_finite() { progress } else { 0.0 };
        }
    }

    /// Drop a channel entirely (a deck that stopped, a fetch that failed).
    pub fn clear(&mut self, name: &str) {
        self.channels.remove(name);
    }

    pub fn get(&self, name: &str) -> Option<&TextChannel> {
        self.channels.get(name)
    }

    /// The channel's revision, 0 when it was never set.
    pub fn revision(&self, name: &str) -> u64 {
        self.channels.get(name).map(|c| c.revision).unwrap_or(0)
    }
}

/// True for a source name resolve understands; the view warns on the rest.
pub fn known_source(name: &str) -> bool {
    SOURCES.contains(&name) || !split_deck(name).1.is_empty()
}

/// The feed channel a request reads: the source name itself for the host
/// channels, `rss:<url>` / `file:<path>` for the two view-fetched ones,
/// `None` for the sources resolve makes up on its own (literal, clock,
/// date, bpm) and for an rss/file request that names no url/path.
pub fn channel_key(req: &TextRequest) -> Option<String> {
    match req.source.as_str() {
        "rss" => req.rss_url.as_deref().map(|u| u.trim()).filter(|u| !u.is_empty()).map(|u| format!("rss:{u}")),
        "file" => req.file_path.as_deref().map(|p| p.trim()).filter(|p| !p.is_empty()).map(|p| format!("file:{p}")),
        "literal" | "clock" | "date" | "bpm" => None,
        other if known_source(other) => Some(other.to_string()),
        _ => None,
    }
}

/// The pick mode a source gets when the document names none: every line
/// for the one-line-ish sources, one line at a time for the multi-line ones.
pub fn default_pick(source: &str) -> TextPickMode {
    match split_deck(source).0 {
        "lyrics_window" | "lyrics_words" | "chat" | "rss" | "file" => TextPickMode::Sequential,
        _ => TextPickMode::All,
    }
}

/// A console OVERRIDE of a document's text source: the deck's source
/// picker. `source` is a source name (`literal`, `lyrics_a`, `clock`,
/// `title_b`, `rss`, `chat`, `file`...); `text` is the typed line the
/// `literal` source shows; `rss_url` / `file_path` are the deck's own feed
/// url and text file, which the `rss` / `file` sources read in place of the
/// document's (`None` or blank keeps the document's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextOverride {
    pub source: String,
    pub text: String,
    pub rss_url: Option<String>,
    pub file_path: Option<String>,
}

/// The two families a picker entry names as a whole: a lyric pick keeps
/// the document's own lyric channel (a teleprompter stays a window, a
/// cloud stays the sung words) and only moves it to the chosen deck; a
/// title pick keeps `artist` where the document asked for the artist.
fn source_family(base: &str) -> u8 {
    match base {
        "lyrics" | "lyrics_next" | "lyrics_window" | "lyrics_words" => 1,
        "title" | "artist" => 2,
        _ => 0,
    }
}

/// A source of the lyric family, on any deck: the sung line, the next one,
/// the window or the words (`lyrics`, `lyrics_window_b`, ...).
pub fn is_lyric_family(name: &str) -> bool {
    source_family(split_deck(name.trim()).0) == 1
}

/// The request a document's text request becomes under an override. The
/// SOURCE is substituted (within its family, see [`source_family`]); the
/// `literal` source shows the typed text, or the document's own text while
/// nothing is typed. The `rss` / `file` sources read the override's url or
/// path when it names one (so the view's fetcher follows the deck's), else
/// the document's own. Everything else is the document's: the pick policy,
/// its beats and count, the case.
pub fn apply_override(req: &TextRequest, over: &TextOverride) -> TextRequest {
    let mut out = req.clone();
    let (want, suffix) = split_deck(over.source.trim());
    let (own, _) = split_deck(source_of(req));
    let family = source_family(want);
    let base = if family != 0 && family == source_family(own) { own } else { want };
    out.source = if base.is_empty() { "literal".to_string() } else { format!("{base}{suffix}") };
    if out.source == "literal" && !over.text.trim().is_empty() {
        out.literal = over.text.clone();
    }
    let named = |v: &Option<String>| v.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    if out.source == "rss" {
        if let Some(url) = named(&over.rss_url) {
            out.rss_url = Some(url);
        }
    }
    if out.source == "file" {
        if let Some(path) = named(&over.file_path) {
            out.file_path = Some(path);
        }
    }
    out
}

/// The document's `text:` split into lines: `\n` (a stray `\r` dropped),
/// whitespace-only lines removed, the rest kept verbatim.
pub fn literal_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.to_string())
        .collect()
}

/// Resolve a request against the feed at this beat position.
pub fn resolve(feed: &TextFeed, req: &TextRequest, beat_pos: f64, seed: u64) -> TextPick {
    let (secs, frac) = wall_clock();
    resolve_at(feed, req, beat_pos, seed, secs, frac)
}

/// [`resolve`] with the wall clock passed in (`clock` and `date` read it):
/// epoch seconds and the fraction of the current second.
pub fn resolve_at(
    feed: &TextFeed,
    req: &TextRequest,
    beat_pos: f64,
    seed: u64,
    epoch_secs: i64,
    second_frac: f32,
) -> TextPick {
    resolve_with(feed, req, beat_pos, seed, epoch_secs, second_frac, &mut None).0
}

/// The source name a request reads: its own, or `literal` when blank.
fn source_of(req: &TextRequest) -> &str {
    let source = req.source.trim();
    if source.is_empty() {
        "literal"
    } else {
        source
    }
}

/// A channel's lines and the words they split into, kept while the
/// channel's lines (the same `Arc`) stay.
type WordsCache = Option<(Arc<Vec<String>>, Arc<Vec<String>>)>;

/// The whole resolve. Returns the pick and whether its lines came from the
/// SOURCE (false = the idle-law literal, whose progress is 0).
fn resolve_with(
    feed: &TextFeed,
    req: &TextRequest,
    beat_pos: f64,
    seed: u64,
    epoch_secs: i64,
    second_frac: f32,
    words_cache: &mut WordsCache,
) -> (TextPick, bool) {
    let source = source_of(req);

    // 1. The source's lines and progress.
    let (lines, mut progress): (Arc<Vec<String>>, f32) = match source {
        "literal" => (Arc::default(), 0.0),
        "clock" => {
            let t = makepad_civil_time::local_or_utc(epoch_secs);
            (Arc::new(vec![t.hms()]), second_frac.clamp(0.0, 1.0))
        }
        "date" => (Arc::new(vec![makepad_civil_time::local_or_utc(epoch_secs).date_text_long()]), 0.0),
        "bpm" => {
            if feed.bpm.is_finite() && feed.bpm > 0.0 {
                (Arc::new(vec![format!("{} BPM", feed.bpm.round() as i64)]), 0.0)
            } else {
                (Arc::default(), 0.0)
            }
        }
        _ => match channel_key(req).and_then(|key| feed.channels.get(&key)) {
            Some(ch) => (ch.lines.clone(), ch.progress),
            // rss/file without a url/path, a channel never set, or a
            // source we do not know.
            None => (Arc::default(), 0.0),
        },
    };

    // 2. The idle law: an empty source shows the document's own text.
    let from_source = !lines.is_empty();
    let lines = if from_source {
        lines
    } else {
        progress = 0.0;
        Arc::new(literal_lines(&req.literal))
    };
    if lines.is_empty() {
        return (TextPick::default(), false);
    }

    // 3. The pick.
    let mode = req.pick.unwrap_or_else(|| default_pick(source));
    let slot = beat_slot(beat_pos, req.pick_beats);
    let count = req.pick_count.clamp(1, MAX_PICK_COUNT);
    let n = lines.len();
    let picked: Vec<String> = match mode {
        TextPickMode::All => (*lines).clone(),
        TextPickMode::Sequential => wrap_indices(n, slot, count).map(|i| lines[i].clone()).collect(),
        TextPickMode::RandomLine => {
            let picks = distinct_picks(n, count, mix(slot as u64, seed));
            picks.into_iter().map(|i| lines[i].clone()).collect()
        }
        TextPickMode::RandomWord => {
            let words = match words_cache {
                Some((of, words)) if Arc::ptr_eq(of, &lines) => words.clone(),
                _ => {
                    let words = Arc::new(words_of(&lines));
                    *words_cache = Some((lines.clone(), words.clone()));
                    words
                }
            };
            if words.is_empty() {
                wrap_indices(n, slot, count).map(|i| lines[i].clone()).collect()
            } else {
                let picks = distinct_picks(words.len(), count, mix(slot as u64, seed ^ 0x77));
                picks.into_iter().map(|i| words[i].clone()).collect()
            }
        }
        TextPickMode::Shuffle => {
            // One seeded permutation walked in slots: the lines at the
            // slot's positions of the permutation, nothing else copied.
            let order = permutation(n, mix(n as u64, seed));
            wrap_indices(n, slot, count).map(|k| lines[order[k]].clone()).collect()
        }
    };

    // 4. Case, last.
    let lines: Vec<String> = match req.case {
        TextCase::AsIs => picked,
        c => picked.iter().map(|l| c.apply(l)).collect(),
    };

    let revision = lines_hash(&lines);
    (TextPick { lines, progress, revision }, from_source)
}

/// What decided a cached pick; the pick is redone when any of it moves.
struct PickKey {
    req: TextRequest,
    /// The source channel's lines and revision. The lines are HELD, not
    /// just their address, so a freed and reused allocation can never pass
    /// for the lines this pick was made from.
    channel: Option<(Arc<Vec<String>>, u64)>,
    slot: i64,
    seed: u64,
    /// The wall-clock second (clock and date only).
    clock: i64,
    /// The tempo's bits (bpm only).
    bpm: u32,
}

/// A view's memo of one request's pick (module docs, "Cost"): the pick is
/// redone only when what decides it moves; between those frames only the
/// progress is refreshed from the source. The shown lines, the revision and
/// the progress are exactly what [`resolve`] would return.
#[derive(Default)]
pub struct PickCache {
    key: Option<PickKey>,
    pick: TextPick,
    /// The cached lines came from the source, so its progress applies.
    from_source: bool,
    words: WordsCache,
    /// The running decode (`scramble_beats`), if any.
    scramble: Option<ScrambleState>,
    /// On a host-locked clock, the beat the FIRST pick counts as arriving
    /// on (the document's start, 0), so a seek's decode never depends on
    /// the frame rendering began at. `None`: the beat it is first seen on.
    pub first_beat: Option<f64>,
    seen_first: bool,
}

/// The decode of one pick: which pick (its revision), the beat it arrived
/// on, and what is shown this frame.
struct ScrambleState {
    revision: u64,
    start_beat: f64,
    shown: TextPick,
}

impl PickCache {
    /// [`resolve`], memoised.
    pub fn resolve(&mut self, feed: &TextFeed, req: &TextRequest, beat_pos: f64, seed: u64) -> &TextPick {
        let (secs, frac) = wall_clock();
        self.resolve_at(feed, req, beat_pos, seed, secs, frac)
    }

    /// [`resolve_at`], memoised.
    pub fn resolve_at(
        &mut self,
        feed: &TextFeed,
        req: &TextRequest,
        beat_pos: f64,
        seed: u64,
        epoch_secs: i64,
        second_frac: f32,
    ) -> &TextPick {
        let source = source_of(req);
        let chan = channel_key(req).and_then(|key| feed.channels.get(&key));
        let mode = req.pick.unwrap_or_else(|| default_pick(source));
        // `all` shows every line whatever the slot.
        let slot = if mode == TextPickMode::All { 0 } else { beat_slot(beat_pos, req.pick_beats) };
        let same_channel = |k: &PickKey| match (&k.channel, chan) {
            (Some((lines, rev)), Some(c)) => Arc::ptr_eq(lines, &c.lines) && *rev == c.revision,
            (None, None) => true,
            _ => false,
        };
        let clock = if matches!(source, "clock" | "date") { epoch_secs } else { 0 };
        let bpm = if source == "bpm" { feed.bpm.to_bits() } else { 0 };
        let hit = matches!(&self.key, Some(k) if same_channel(k)
            && k.slot == slot
            && k.seed == seed
            && k.clock == clock
            && k.bpm == bpm
            && k.req == *req);
        if !hit {
            let (pick, from_source) =
                resolve_with(feed, req, beat_pos, seed, epoch_secs, second_frac, &mut self.words);
            self.pick = pick;
            self.from_source = from_source;
            let channel = chan.map(|c| (c.lines.clone(), c.revision));
            self.key = Some(PickKey { req: req.clone(), channel, slot, seed, clock, bpm });
        }
        self.pick.progress = if !self.from_source || self.pick.lines.is_empty() {
            0.0
        } else if source == "clock" {
            second_frac.clamp(0.0, 1.0)
        } else {
            chan.map(|c| c.progress).unwrap_or(0.0)
        };
        // THE SCRAMBLE: a changed pick decodes over `scramble_beats` from
        // the beat it arrived on; outside that window the pick shows as is.
        let beats = req.scramble_beats;
        if !(beats > 0.0) || !beats.is_finite() || self.pick.revision == 0 || !beat_pos.is_finite() {
            self.scramble = None;
            return &self.pick;
        }
        let revision = self.pick.revision;
        if self.scramble.as_ref().map(|s| s.revision) != Some(revision) {
            let start_beat = match self.first_beat {
                Some(first) if !self.seen_first => first,
                _ => beat_pos,
            };
            self.seen_first = true;
            self.scramble = Some(ScrambleState { revision, start_beat, shown: TextPick::default() });
        }
        let Some(state) = self.scramble.as_mut() else { return &self.pick };
        // A cue backwards restarts the decode rather than freezing it.
        if beat_pos < state.start_beat {
            state.start_beat = beat_pos;
        }
        let elapsed = beat_pos - state.start_beat;
        let window = beats.min(MAX_SCRAMBLE_BEATS) as f64;
        if elapsed >= window {
            return &self.pick;
        }
        let f = (elapsed / window) as f32;
        let tick = (elapsed * SCRAMBLE_TICKS_PER_BEAT).floor() as i64;
        let junk: Vec<char> = req.scramble_chars.chars().filter(|c| !c.is_whitespace()).collect();
        let junk = if junk.is_empty() { DEFAULT_SCRAMBLE_CHARS.chars().collect() } else { junk };
        let lines = scramble_lines(&self.pick.lines, f, tick, mix(revision, seed), &junk);
        state.shown.revision = lines_hash(&lines);
        state.shown.lines = lines;
        state.shown.progress = self.pick.progress;
        &state.shown
    }
}

/// When character `i` of `n` starts and ends its decode, as fractions of
/// the scramble window: starts spread over the first half in reading order
/// (a little hashed jitter so a line does not lock like a typewriter),
/// each decode a third of the window long, every character done by 0.95.
pub fn scramble_span(i: usize, n: usize, key: u64) -> (f32, f32) {
    let n = n.max(1) as f32;
    let j1 = unit(mix(i as u64, key ^ 0x5CA1));
    let j2 = unit(mix(i as u64, key ^ 0xB0B5));
    let start = (0.5 * i as f32 / n + (j1 - 0.5) * 0.08).clamp(0.0, 0.5);
    let end = (start + 1.0 / 3.0 + j2 * 0.06).min(0.95);
    (start, end)
}

/// The decode of `lines` at fraction `f` of the window on junk tick
/// `tick`: character i (counted across the lines in reading order, white
/// space included) shows a junk character from `junk` before its start —
/// a new one every tick —, between its start and end flickers between
/// junk and itself (itself more often the nearer the end), and after its
/// end is itself. White space stays white space, so the words keep their
/// shape. A pure function: the same inputs give the same string.
pub fn scramble_lines(lines: &[String], f: f32, tick: i64, key: u64, junk: &[char]) -> Vec<String> {
    let n: usize = lines.iter().map(|l| l.chars().count()).sum();
    if junk.is_empty() {
        return lines.to_vec();
    }
    let mut i = 0usize;
    lines
        .iter()
        .map(|line| {
            line.chars()
                .map(|c| {
                    let k = i;
                    i += 1;
                    if c.is_whitespace() {
                        return c;
                    }
                    let (start, end) = scramble_span(k, n, key);
                    let roll = mix(mix(k as u64, tick as u64), key);
                    let pick_junk = || junk[(splitmix(roll ^ 0x1F) % junk.len() as u64) as usize];
                    if f >= end {
                        c
                    } else if f < start {
                        pick_junk()
                    } else {
                        let settled = (f - start) / (end - start).max(1e-4);
                        if unit(roll) < settled {
                            c
                        } else {
                            pick_junk()
                        }
                    }
                })
                .collect()
        })
        .collect()
}

/// A key's top bits as a fraction 0..1.
fn unit(key: u64) -> f32 {
    (splitmix(key) >> 40) as f32 / (1u64 << 24) as f32
}

// ---------------------------------------------------------------------------
// The pick machinery.
// ---------------------------------------------------------------------------

/// `floor(beat_pos / pick_beats)`; one slot forever when `pick_beats <= 0`
/// or either figure is not a number.
pub fn beat_slot(beat_pos: f64, pick_beats: f32) -> i64 {
    if !(pick_beats > 0.0) || !pick_beats.is_finite() || !beat_pos.is_finite() {
        return 0;
    }
    let s = (beat_pos / pick_beats as f64).floor();
    // Clamp far inside i64 so the slot arithmetic below cannot overflow.
    s.clamp(-1.0e15, 1.0e15) as i64
}

/// The positions of `count` consecutive items starting at `slot * count`,
/// wrapping over a list of `n`; never more than the list holds.
fn wrap_indices(n: usize, slot: i64, count: usize) -> impl Iterator<Item = usize> {
    let count = count.min(n);
    let start = if n == 0 { 0 } else { (slot.wrapping_mul(count as i64)).rem_euclid(n as i64) as usize };
    (0..count).map(move |k| (start + k) % n.max(1))
}

/// `count` distinct indices out of `n`, drawn by a partial Fisher-Yates
/// off one 64-bit key; the order is the draw order.
fn distinct_picks(n: usize, count: usize, key: u64) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    let count = count.min(n);
    let mut idx: Vec<usize> = (0..n).collect();
    let mut rng = Xor64::new(key);
    for k in 0..count {
        let j = k + (rng.next() as usize % (n - k));
        idx.swap(k, j);
    }
    idx.truncate(count);
    idx
}

/// A full seeded permutation of `0..n`.
fn permutation(n: usize, key: u64) -> Vec<usize> {
    distinct_picks(n, n, key)
}

/// The words of every line in reading order, punctuation trimmed off both
/// ends, empties dropped; the case is kept (the request's `case` applies
/// afterwards). A token that is ONE symbol (`#`, `+`, a box glyph) is a
/// word of its own, so a glyph sheet — single glyphs separated by spaces —
/// picks glyph by glyph whatever the glyphs are.
fn words_of(lines: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines {
        for raw in line.split_whitespace() {
            let w = trim_punct(raw);
            if !w.is_empty() {
                out.push(w.to_string());
            } else if raw.chars().count() == 1 {
                out.push(raw.to_string());
            }
        }
    }
    out
}

fn trim_punct(w: &str) -> &str {
    w.trim_matches(|c: char| !c.is_alphanumeric())
}

/// A small xorshift so the picks depend on nothing but their key.
struct Xor64(u64);

impl Xor64 {
    fn new(key: u64) -> Self {
        // Scramble the key first: consecutive slots must not give
        // consecutive-looking draws.
        Self(splitmix(key) | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// One key out of two figures (slot and seed; length and seed).
fn mix(a: u64, b: u64) -> u64 {
    splitmix(a ^ splitmix(b).rotate_left(17))
}

/// A stable 64-bit hash of a list of lines (FNV-1a over bytes with a
/// separator per line, so `["ab","c"]` and `["a","bc"]` differ); 0 for an
/// empty list, never 0 otherwise.
pub fn lines_hash(lines: &[String]) -> u64 {
    if lines.is_empty() {
        return 0;
    }
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for line in lines {
        for b in line.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01B3);
        }
        h ^= 0xFF;
        h = h.wrapping_mul(0x0100_0000_01B3);
    }
    h ^= lines.len() as u64;
    h = splitmix(h);
    h.max(1)
}

/// Epoch seconds and the fraction of the current second, from the platform
/// clock (`Cx::time_now`: the system clock natively, the browser's `Date.now`
/// on the web, where std has no clock; the app's virtual clock when on).
fn wall_clock() -> (i64, f32) {
    let now = makepad_widgets::makepad_platform::Cx::time_now();
    if now.is_finite() && now >= 0.0 {
        let secs = now.floor();
        (secs as i64, (now - secs) as f32)
    } else {
        (0, 0.0)
    }
}

// ---------------------------------------------------------------------------
// Helpers the host and the view use to fill channels.
// ---------------------------------------------------------------------------

/// The word bag of a text: every word counted case-insensitively with the
/// punctuation trimmed off its ends, spelled the way it first appeared,
/// sorted by count (most frequent first) and then by first appearance.
pub fn words_bag(lines: &[String]) -> Vec<(String, u32)> {
    let mut order: Vec<(String, String, u32)> = Vec::new(); // (key, spelling, count)
    let mut index: HashMap<String, usize> = HashMap::new();
    for line in lines {
        for raw in line.split_whitespace() {
            let w = trim_punct(raw);
            if w.is_empty() {
                continue;
            }
            let key = w.to_lowercase();
            match index.get(&key) {
                Some(&i) => order[i].2 += 1,
                None => {
                    index.insert(key.clone(), order.len());
                    order.push((key, w.to_string(), 1));
                }
            }
        }
    }
    let mut ranked: Vec<(usize, String, u32)> =
        order.into_iter().enumerate().map(|(i, (_, w, c))| (i, w, c)).collect();
    ranked.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    ranked.into_iter().map(|(_, w, c)| (w, c)).collect()
}

/// The item titles of an RSS 2.0 or Atom document, in document order: the
/// first `<title>` inside each `<item>` / `<entry>`, CDATA unwrapped, entities
/// decoded, tags stripped, whitespace collapsed, empties dropped. The feed's
/// own `<title>` outside any item is never returned, an item ends at its
/// closing tag or the next item, and an Atom `type="html"` title's escaped
/// markup is stripped after decoding (elsewhere an escaped `&lt;tag&gt;` is
/// literal text and stays).
///
/// The document is read by `makepad_html`'s tokenizer (entities and tags
/// included), one linear pass: this runs on the UI thread.
pub fn rss_titles(xml: &str) -> Vec<String> {
    use makepad_html::{parse_html, HtmlNode};
    use makepad_live_id::*;
    // CDATA is XML, not HTML (the tokenizer drops it as a bogus comment):
    // its sections become their own text.
    let xml = xml.replace("<![CDATA[", "").replace("]]>", "");
    let doc = parse_html(&xml, &mut None, InternLiveId::No);
    let (item, entry, title, kind) = (live_id!(item), live_id!(entry), live_id!(title), live_id!(type));
    let mut out = Vec::new();
    let mut in_item = false;
    let mut taken = false;
    // The title being read: its text so far, and whether it is `type="html"`.
    let mut reading: Option<(String, bool)> = None;
    let mut finish = |reading: &mut Option<(String, bool)>| {
        if let Some((text, escaped_html)) = reading.take() {
            let text = if escaped_html { strip_tags(&text) } else { text };
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.is_empty() {
                out.push(text);
            }
        }
    };
    for node in &doc.nodes {
        match node {
            HtmlNode::OpenTag { lc, .. } if *lc == item || *lc == entry => {
                finish(&mut reading);
                in_item = true;
                taken = false;
            }
            HtmlNode::OpenTag { lc, .. } if *lc == title && in_item && !taken => {
                taken = true;
                reading = Some((String::new(), false));
            }
            HtmlNode::Attribute { lc, start, end, .. } if *lc == kind => {
                if let Some((_, escaped_html)) = &mut reading {
                    *escaped_html = doc.decoded[*start..*end].eq_ignore_ascii_case("html");
                }
            }
            HtmlNode::Text { start, end, .. } => {
                if let Some((text, _)) = &mut reading {
                    text.push_str(&doc.decoded[*start..*end]);
                }
            }
            HtmlNode::CloseTag { lc, .. } if *lc == title => finish(&mut reading),
            HtmlNode::CloseTag { lc, .. } if *lc == item || *lc == entry => {
                finish(&mut reading);
                in_item = false;
            }
            _ => {}
        }
    }
    finish(&mut reading);
    out
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0u32;
    for c in s.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// The most items one feed reply yields ([`feed_lines`]).
pub const MAX_FEED_ITEMS: usize = 500;

/// THE FEED READER: the items of whatever a feed url answered, one line
/// each, at most [`MAX_FEED_ITEMS`]:
/// - RSS 2.0 and Atom: the item / entry titles ([`rss_titles`]);
/// - JSON: a top-level array of strings, or of objects carrying a `title`,
///   `text`, `name`, `headline` or `content` string (the first one found,
///   in that order), or an object whose `items`, `entries`, `data` or
///   `results` is such an array;
/// - anything else is plain text: one item per non-blank line, trimmed.
///
/// Markup (a body opening with `<`) yields its titles only, never its tags
/// as text; JSON of no known shape yields nothing. Every path is one pass
/// over the body (the JSON reader is a single-pass descent with a depth
/// cap): this runs on the UI thread.
pub fn feed_lines(body: &str) -> Vec<String> {
    let t = body.trim_start_matches('\u{feff}').trim_start();
    let mut lines = if t.starts_with('<') {
        rss_titles(t)
    } else if t.starts_with('[') || t.starts_with('{') {
        match json::parse(t) {
            Some(value) => json_items(&value),
            None => file_lines(t),
        }
    } else {
        file_lines(t)
    };
    lines.truncate(MAX_FEED_ITEMS);
    lines
}

/// The item lines of a parsed JSON feed (see [`feed_lines`]).
fn json_items(value: &json::Value) -> Vec<String> {
    const FIELDS: [&str; 5] = ["title", "text", "name", "headline", "content"];
    const LISTS: [&str; 4] = ["items", "entries", "data", "results"];
    let list = match value {
        json::Value::Array(items) => items,
        json::Value::Object(fields) => {
            let found = LISTS.iter().find_map(|k| {
                fields.iter().find_map(|(name, v)| match v {
                    json::Value::Array(items) if name == k => Some(items),
                    _ => None,
                })
            });
            match found {
                Some(items) => items,
                None => return Vec::new(),
            }
        }
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for item in list {
        let text = match item {
            json::Value::String(s) => Some(s.as_str()),
            json::Value::Object(fields) => FIELDS.iter().find_map(|k| {
                fields.iter().find_map(|(name, v)| match v {
                    json::Value::String(s) if name == k && !s.trim().is_empty() => Some(s.as_str()),
                    _ => None,
                })
            }),
            _ => None,
        };
        if let Some(text) = text {
            let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !line.is_empty() {
                out.push(line);
                if out.len() >= MAX_FEED_ITEMS {
                    break;
                }
            }
        }
    }
    out
}

/// A small JSON reader for [`feed_lines`]: one forward pass over the bytes,
/// nesting capped at [`json::MAX_DEPTH`] so a hostile body cannot blow the
/// stack. Anything malformed is `None` (the body then reads as plain text).
pub mod json {
    /// Deeper nesting than this is refused.
    pub const MAX_DEPTH: usize = 64;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Value {
        Null,
        Bool(bool),
        Number(f64),
        String(String),
        Array(Vec<Value>),
        /// Fields in document order (a feed's keys are few; a lookup walks them).
        Object(Vec<(String, Value)>),
    }

    /// The whole body as one value (trailing white space allowed, nothing else).
    pub fn parse(s: &str) -> Option<Value> {
        let mut p = Parser { b: s.as_bytes(), i: 0 };
        let v = p.value(0)?;
        p.ws();
        (p.i == p.b.len()).then_some(v)
    }

    struct Parser<'a> {
        b: &'a [u8],
        i: usize,
    }

    impl Parser<'_> {
        fn ws(&mut self) {
            while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.b.get(self.i) {
                self.i += 1;
            }
        }

        fn eat(&mut self, lit: &[u8]) -> Option<()> {
            if self.b[self.i..].starts_with(lit) {
                self.i += lit.len();
                Some(())
            } else {
                None
            }
        }

        fn value(&mut self, depth: usize) -> Option<Value> {
            if depth > MAX_DEPTH {
                return None;
            }
            self.ws();
            match *self.b.get(self.i)? {
                b'{' => {
                    self.i += 1;
                    let mut fields = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b'}') {
                        self.i += 1;
                        return Some(Value::Object(fields));
                    }
                    loop {
                        self.ws();
                        let key = self.string()?;
                        self.ws();
                        self.eat(b":")?;
                        let v = self.value(depth + 1)?;
                        fields.push((key, v));
                        self.ws();
                        match *self.b.get(self.i)? {
                            b',' => self.i += 1,
                            b'}' => {
                                self.i += 1;
                                return Some(Value::Object(fields));
                            }
                            _ => return None,
                        }
                    }
                }
                b'[' => {
                    self.i += 1;
                    let mut items = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b']') {
                        self.i += 1;
                        return Some(Value::Array(items));
                    }
                    loop {
                        items.push(self.value(depth + 1)?);
                        self.ws();
                        match *self.b.get(self.i)? {
                            b',' => self.i += 1,
                            b']' => {
                                self.i += 1;
                                return Some(Value::Array(items));
                            }
                            _ => return None,
                        }
                    }
                }
                b'"' => self.string().map(Value::String),
                b't' => self.eat(b"true").map(|_| Value::Bool(true)),
                b'f' => self.eat(b"false").map(|_| Value::Bool(false)),
                b'n' => self.eat(b"null").map(|_| Value::Null),
                b'-' | b'0'..=b'9' => {
                    let start = self.i;
                    while let Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') = self.b.get(self.i) {
                        self.i += 1;
                    }
                    std::str::from_utf8(&self.b[start..self.i]).ok()?.parse().ok().map(Value::Number)
                }
                _ => None,
            }
        }

        /// A quoted string at the cursor, escapes decoded (a lone surrogate
        /// becomes U+FFFD).
        fn string(&mut self) -> Option<String> {
            self.eat(b"\"")?;
            let mut out = Vec::new();
            loop {
                let c = *self.b.get(self.i)?;
                self.i += 1;
                match c {
                    b'"' => return String::from_utf8(out).ok(),
                    b'\\' => {
                        let e = *self.b.get(self.i)?;
                        self.i += 1;
                        let ch = match e {
                            b'"' => '"',
                            b'\\' => '\\',
                            b'/' => '/',
                            b'b' => '\u{8}',
                            b'f' => '\u{c}',
                            b'n' => '\n',
                            b'r' => '\r',
                            b't' => '\t',
                            b'u' => {
                                let hi = self.hex4()?;
                                if (0xD800..0xDC00).contains(&hi) && self.b[self.i..].starts_with(b"\\u") {
                                    let save = self.i;
                                    self.i += 2;
                                    let lo = self.hex4()?;
                                    if (0xDC00..0xE000).contains(&lo) {
                                        char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)).unwrap_or('\u{fffd}')
                                    } else {
                                        self.i = save;
                                        '\u{fffd}'
                                    }
                                } else {
                                    char::from_u32(hi).unwrap_or('\u{fffd}')
                                }
                            }
                            _ => return None,
                        };
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                    _ => out.push(c),
                }
            }
        }

        fn hex4(&mut self) -> Option<u32> {
            let h = self.b.get(self.i..self.i + 4)?;
            let v = u32::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()?;
            self.i += 4;
            Some(v)
        }
    }
}

/// The lines of a text file: trimmed, blank lines dropped.
pub fn file_lines(text: &str) -> Vec<String> {
    text.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).map(|l| l.to_string()).collect()
}

/// The lyric window around line `current`: up to `before` lines ahead of
/// it and `after` lines past it, clipped to the song, plus the current
/// line's index over the window length (0 when the window is empty).
pub fn lyric_window(lines: &[String], current: usize, before: usize, after: usize) -> (Vec<String>, f32) {
    if lines.is_empty() {
        return (Vec::new(), 0.0);
    }
    let current = current.min(lines.len() - 1);
    let start = current.saturating_sub(before);
    let end = current.saturating_add(after).saturating_add(1).min(lines.len());
    let window: Vec<String> = lines[start..end].to_vec();
    let progress = (current - start) as f32 / window.len().max(1) as f32;
    (window, progress)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_with(name: &str, lines: &[&str]) -> TextFeed {
        let mut f = TextFeed::default();
        f.set(name, lines.iter().map(|s| s.to_string()).collect(), 0.0);
        f
    }

    fn req(source: &str, pick: Option<TextPickMode>) -> TextRequest {
        TextRequest { source: source.into(), pick, pick_beats: 4.0, ..Default::default() }
    }

    const FIVE: [&str; 5] = ["alpha one", "bravo two", "charlie three", "delta four", "echo five"];

    fn at(feed: &TextFeed, r: &TextRequest, beat: f64, seed: u64) -> TextPick {
        resolve_at(feed, r, beat, seed, 1_790_000_000, 0.25)
    }

    // -- channels ---------------------------------------------------------

    #[test]
    fn set_bumps_revision_only_when_lines_change() {
        let mut f = TextFeed::default();
        assert_eq!(f.revision("title"), 0);
        f.set("title", vec!["A".into()], 0.0);
        assert_eq!(f.revision("title"), 1);
        f.set("title", vec!["A".into()], 0.5);
        assert_eq!(f.revision("title"), 1, "same lines keep the revision");
        assert_eq!(f.get("title").unwrap().progress, 0.5, "progress still moves");
        f.set("title", vec!["B".into()], 0.0);
        assert_eq!(f.revision("title"), 2);
        f.set("title", vec![], 0.0);
        assert_eq!(f.revision("title"), 3);
        f.set_line("artist", "  ", 0.0);
        assert!(f.get("artist").unwrap().lines.is_empty());
        f.clear("artist");
        assert!(f.get("artist").is_none());
    }

    // -- sources ----------------------------------------------------------

    #[test]
    fn literal_splits_on_newlines_and_all_is_the_default() {
        let f = TextFeed::default();
        let r = TextRequest::literal("one\r\ntwo\n\n  \nthree");
        let p = at(&f, &r, 0.0, 1);
        assert_eq!(p.lines, vec!["one", "two", "three"]);
        assert_eq!(p.progress, 0.0);
        assert_ne!(p.revision, 0);
    }

    #[test]
    fn empty_source_falls_back_to_the_literal_then_to_nothing() {
        let f = TextFeed::default();
        let r = TextRequest::source("lyrics", "fallback");
        assert_eq!(at(&f, &r, 0.0, 1).lines, vec!["fallback"]);
        let r = TextRequest::source("lyrics", "");
        assert_eq!(at(&f, &r, 0.0, 1), TextPick::default());
        // An unknown source behaves as the literal; the view warns.
        assert!(!known_source("weather"));
        let r = TextRequest::source("weather", "sunny");
        assert_eq!(at(&f, &r, 0.0, 1).lines, vec!["sunny"]);
        // `input` stays a known source that no console fills: an FX slot's
        // document naming it shows its own text.
        assert!(known_source("input"));
        let r = TextRequest::source("input", "own words");
        assert_eq!(at(&f, &r, 0.0, 1).lines, vec!["own words"]);
    }

    #[test]
    fn host_channels_pass_progress_through() {
        let mut f = TextFeed::default();
        f.set("lyrics", vec!["la la".into()], 0.4);
        let p = at(&f, &req("lyrics", None), 0.0, 1);
        assert_eq!(p.lines, vec!["la la"]);
        assert!((p.progress - 0.4).abs() < 1e-6);
        f.set("title", vec!["Song".into()], 0.0);
        f.set("artist", vec!["Band".into()], 0.0);
        f.set("input", vec!["typed".into()], 0.0);
        assert_eq!(at(&f, &req("title", None), 0.0, 1).lines, vec!["Song"]);
        assert_eq!(at(&f, &req("artist", None), 0.0, 1).lines, vec!["Band"]);
        assert_eq!(at(&f, &req("input", None), 0.0, 1).lines, vec!["typed"]);
    }

    #[test]
    fn clock_date_and_bpm_are_made_up_here() {
        let mut f = TextFeed::default();
        f.bpm = 123.6;
        let p = at(&f, &req("clock", None), 0.0, 1);
        assert_eq!(p.lines.len(), 1);
        let s = &p.lines[0];
        assert_eq!(s.len(), 8, "{s}");
        assert!(s.as_bytes()[2] == b':' && s.as_bytes()[5] == b':', "{s}");
        assert!((p.progress - 0.25).abs() < 1e-6);
        let p = at(&f, &req("date", None), 0.0, 1);
        assert_eq!(p.lines.len(), 1);
        let d = &p.lines[0];
        assert!(d.contains("2026"), "{d}");
        assert!(d.split(' ').count() >= 4, "{d}");
        let p = at(&f, &req("bpm", None), 0.0, 1);
        assert_eq!(p.lines, vec!["124 BPM"]);
        f.bpm = 0.0;
        let p = at(&f, &TextRequest::source("bpm", "no clock"), 0.0, 1);
        assert_eq!(p.lines, vec!["no clock"]);
    }

    #[test]
    fn rss_and_file_read_channels_named_after_the_request() {
        let mut f = TextFeed::default();
        f.set("rss:https://example.org/feed", vec!["Headline".into()], 0.0);
        f.set("file:notes.txt", vec!["line a".into(), "line b".into()], 0.0);
        let mut r = req("rss", None);
        r.rss_url = Some("https://example.org/feed".into());
        assert_eq!(channel_key(&r).as_deref(), Some("rss:https://example.org/feed"));
        assert_eq!(at(&f, &r, 0.0, 1).lines, vec!["Headline"]);
        let mut r = req("file", None);
        r.file_path = Some("notes.txt".into());
        assert_eq!(channel_key(&r).as_deref(), Some("file:notes.txt"));
        // Sequential by default: one line per slot.
        assert_eq!(at(&f, &r, 0.0, 1).lines, vec!["line a"]);
        assert_eq!(at(&f, &r, 4.0, 1).lines, vec!["line b"]);
        // No url: nothing to read, the literal shows.
        let r = TextRequest::source("rss", "no feed");
        assert_eq!(channel_key(&r), None);
        assert_eq!(at(&f, &r, 0.0, 1).lines, vec!["no feed"]);
    }

    #[test]
    fn default_pick_per_source() {
        for s in ["literal", "input", "lyrics", "lyrics_next", "title", "artist", "clock", "date", "bpm"] {
            assert_eq!(default_pick(s), TextPickMode::All, "{s}");
        }
        for s in ["lyrics_window", "lyrics_words", "chat", "rss", "file"] {
            assert_eq!(default_pick(s), TextPickMode::Sequential, "{s}");
        }
    }

    // -- pick modes -------------------------------------------------------

    #[test]
    fn slot_is_floor_of_beats_over_pick_beats() {
        assert_eq!(beat_slot(0.0, 4.0), 0);
        assert_eq!(beat_slot(3.99, 4.0), 0);
        assert_eq!(beat_slot(4.0, 4.0), 1);
        assert_eq!(beat_slot(-0.5, 4.0), -1);
        assert_eq!(beat_slot(6000.0, 0.0), 0, "pick_beats <= 0 is one slot forever");
        assert_eq!(beat_slot(6000.0, -2.0), 0);
        assert_eq!(beat_slot(f64::NAN, 4.0), 0);
    }

    #[test]
    fn sequential_walks_and_wraps() {
        let f = feed_with("chat", &FIVE);
        let r = req("chat", Some(TextPickMode::Sequential));
        let seq: Vec<String> = (0..7).map(|s| at(&f, &r, s as f64 * 4.0, 1).lines[0].clone()).collect();
        assert_eq!(seq, ["alpha one", "bravo two", "charlie three", "delta four", "echo five", "alpha one", "bravo two"]);
        // Within a slot the pick holds.
        assert_eq!(at(&f, &r, 4.5, 1).lines, at(&f, &r, 7.9, 1).lines);
        // pick_count 2 walks by two and wraps mid-list.
        let mut r2 = r.clone();
        r2.pick_count = 2;
        assert_eq!(at(&f, &r2, 0.0, 1).lines, vec!["alpha one", "bravo two"]);
        assert_eq!(at(&f, &r2, 8.0, 1).lines, vec!["echo five", "alpha one"]);
        // A negative beat still lands somewhere sane.
        assert_eq!(at(&f, &r, -4.0, 1).lines, vec!["echo five"]);
        // More than the list: the whole list once, no duplicates.
        let mut r9 = r.clone();
        r9.pick_count = 9;
        assert_eq!(at(&f, &r9, 0.0, 1).lines.len(), 5);
    }

    #[test]
    fn random_line_is_deterministic_per_slot_and_seed_and_moves() {
        let f = feed_with("chat", &FIVE);
        let r = req("chat", Some(TextPickMode::RandomLine));
        let a = at(&f, &r, 12.0, 7);
        let b = at(&f, &r, 13.5, 7);
        assert_eq!(a, b, "same slot, same seed, same pick");
        let picks: std::collections::BTreeSet<String> =
            (0..40).map(|s| at(&f, &r, s as f64 * 4.0, 7).lines[0].clone()).collect();
        assert!(picks.len() >= 4, "40 slots over 5 lines should visit most of them: {picks:?}");
        let other_seed: Vec<String> = (0..40).map(|s| at(&f, &r, s as f64 * 4.0, 8).lines[0].clone()).collect();
        let same_seed: Vec<String> = (0..40).map(|s| at(&f, &r, s as f64 * 4.0, 7).lines[0].clone()).collect();
        assert_ne!(other_seed, same_seed, "the seed changes the sequence");
        // pick_count 3: three distinct lines.
        let mut r3 = r.clone();
        r3.pick_count = 3;
        let p = at(&f, &r3, 0.0, 7);
        assert_eq!(p.lines.len(), 3);
        let set: std::collections::BTreeSet<&String> = p.lines.iter().collect();
        assert_eq!(set.len(), 3, "distinct: {:?}", p.lines);
    }

    #[test]
    fn random_word_picks_words_of_all_lines() {
        let f = feed_with("file:x", &["Hello, world!", "Second line here."]);
        let mut r = req("file", Some(TextPickMode::RandomWord));
        r.file_path = Some("x".into());
        let vocab = ["Hello", "world", "Second", "line", "here"];
        for s in 0..20 {
            let p = at(&f, &r, s as f64 * 4.0, 3);
            assert_eq!(p.lines.len(), 1);
            assert!(vocab.contains(&p.lines[0].as_str()), "{:?}", p.lines);
            assert_eq!(p, at(&f, &r, s as f64 * 4.0 + 3.0, 3));
        }
        let picks: std::collections::BTreeSet<String> =
            (0..30).map(|s| at(&f, &r, s as f64 * 4.0, 3).lines[0].clone()).collect();
        assert!(picks.len() >= 3, "{picks:?}");
        r.pick_count = 2;
        let p = at(&f, &r, 0.0, 3);
        assert_eq!(p.lines.len(), 2);
        assert_ne!(p.lines[0], p.lines[1]);
    }

    #[test]
    fn shuffle_is_a_seeded_permutation_walked_in_order() {
        let f = feed_with("chat", &FIVE);
        let r = req("chat", Some(TextPickMode::Shuffle));
        let walk = |seed: u64| -> Vec<String> {
            (0..5).map(|s| at(&f, &r, s as f64 * 4.0, seed).lines[0].clone()).collect()
        };
        let a = walk(5);
        let mut sorted = a.clone();
        sorted.sort();
        let mut all: Vec<String> = FIVE.iter().map(|s| s.to_string()).collect();
        all.sort();
        assert_eq!(sorted, all, "one pass visits every line once: {a:?}");
        assert_eq!(a, walk(5), "deterministic per seed");
        assert_eq!(at(&f, &r, 20.0, 5).lines, at(&f, &r, 0.0, 5).lines, "wraps after a full pass");
        let mut differs = false;
        for seed in 6..30u64 {
            if walk(seed) != a {
                differs = true;
                break;
            }
        }
        assert!(differs, "some other seed orders it differently");
    }

    #[test]
    fn all_ignores_the_slot() {
        let f = feed_with("chat", &FIVE);
        let r = req("chat", Some(TextPickMode::All));
        assert_eq!(at(&f, &r, 0.0, 1).lines.len(), 5);
        assert_eq!(at(&f, &r, 400.0, 1), at(&f, &r, 0.0, 1));
    }

    // -- revision ---------------------------------------------------------

    #[test]
    fn revision_is_stable_until_the_picked_text_changes() {
        let mut f = feed_with("chat", &FIVE);
        let r = req("chat", Some(TextPickMode::Sequential));
        let a = at(&f, &r, 0.0, 1);
        let b = at(&f, &r, 1.0, 1);
        assert_eq!(a.revision, b.revision, "unchanged input, unchanged pick");
        assert_ne!(a.revision, 0);
        let c = at(&f, &r, 4.0, 1);
        assert_ne!(a.revision, c.revision, "the next slot shows another line");
        // The channel changes but the picked line does not: no rebuild.
        let mut more: Vec<String> = FIVE.iter().map(|s| s.to_string()).collect();
        more.push("foxtrot six".into());
        f.set("chat", more, 0.0);
        assert_eq!(at(&f, &r, 0.0, 1).revision, a.revision);
        // The picked line changes: rebuild.
        f.set("chat", vec!["zulu".into(), "bravo two".into()], 0.0);
        assert_ne!(at(&f, &r, 0.0, 1).revision, a.revision);
        // Case is part of what is shown.
        let mut up = r.clone();
        up.case = TextCase::Upper;
        assert_ne!(at(&f, &up, 0.0, 1).revision, at(&f, &r, 0.0, 1).revision);
        assert_eq!(lines_hash(&[]), 0);
        assert_ne!(lines_hash(&["ab".into(), "c".into()]), lines_hash(&["a".into(), "bc".into()]));
    }

    // -- case -------------------------------------------------------------

    #[test]
    fn case_applies_last() {
        let f = TextFeed::default();
        let mut r = TextRequest::literal("Mixed Case\nsecond");
        r.case = TextCase::Upper;
        assert_eq!(at(&f, &r, 0.0, 1).lines, vec!["MIXED CASE", "SECOND"]);
        r.case = TextCase::Lower;
        assert_eq!(at(&f, &r, 0.0, 1).lines, vec!["mixed case", "second"]);
        r.case = TextCase::AsIs;
        assert_eq!(at(&f, &r, 0.0, 1).lines, vec!["Mixed Case", "second"]);
        assert_eq!(TextCase::parse("UPPER"), Some(TextCase::Upper));
        assert_eq!(TextCase::parse("as_is"), Some(TextCase::AsIs));
        assert_eq!(TextCase::parse("shout"), None);
        assert_eq!(TextPickMode::parse("random_word"), Some(TextPickMode::RandomWord));
        assert_eq!(TextPickMode::parse("nope"), None);
    }

    // -- helpers ----------------------------------------------------------

    #[test]
    fn words_bag_counts_and_orders() {
        let lines: Vec<String> = ["The rain, the RAIN!", "and the sun", "Rain again; sun."]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let bag = words_bag(&lines);
        assert_eq!(bag[0], ("The".to_string(), 3), "{bag:?}");
        assert_eq!(bag[1], ("rain".to_string(), 3), "ties keep first appearance: {bag:?}");
        assert_eq!(bag[2], ("sun".to_string(), 2));
        let rest: Vec<&str> = bag[3..].iter().map(|(w, _)| w.as_str()).collect();
        assert_eq!(rest, ["and", "again"]);
        assert!(bag[3..].iter().all(|(_, c)| *c == 1));
        assert!(words_bag(&[]).is_empty());
        assert!(words_bag(&["... --- !!!".to_string()]).is_empty());
    }

    #[test]
    fn rss_titles_on_rss2_and_atom() {
        let rss = r#"<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>Feed Title Must Not Appear</title>
  <item><title>First &amp; foremost</title><link>x</link></item>
  <item>
    <title><![CDATA[Second <b>bold</b> "quoted"]]></title>
  </item>
  <item><description>no title here</description></item>
  <item><title>  Third &lt;tag&gt; &#8212; dash &apos;q&apos; </title></item>
</channel></rss>"#;
        assert_eq!(
            rss_titles(rss),
            vec!["First & foremost", "Second bold \"quoted\"", "Third <tag> \u{2014} dash 'q'"]
        );
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Atom Feed Title</title>
  <entry><title type="html">Entry &lt;em&gt;&quot;one&quot;&lt;/em&gt;</title><id>1</id></entry>
  <entry>
    <id>2</id>
    <title>Entry
      two</title>
  </entry>
  <ENTRY><TITLE>Upper case tags</TITLE></ENTRY>
</feed>"#;
        assert_eq!(rss_titles(atom), vec!["Entry \"one\"", "Entry two", "Upper case tags"]);
        assert!(rss_titles("not xml at all").is_empty());
        assert!(rss_titles("<rss><channel><title>only the feed</title></channel></rss>").is_empty());
        // An unterminated item still yields its title.
        assert_eq!(rss_titles("<item><title>open"), vec!["open"]);
    }

    #[test]
    fn file_lines_trims_and_drops_blanks() {
        assert_eq!(file_lines("  a  \r\n\n\t\nb\n   \nc"), vec!["a", "b", "c"]);
        assert!(file_lines("").is_empty());
        assert!(file_lines("\n\n  \n").is_empty());
    }

    #[test]
    fn lyric_window_at_start_middle_and_end() {
        let song: Vec<String> = (0..10).map(|i| format!("L{i}")).collect();
        let (w, p) = lyric_window(&song, 0, 2, 5);
        assert_eq!(w, ["L0", "L1", "L2", "L3", "L4", "L5"]);
        assert_eq!(p, 0.0);
        let (w, p) = lyric_window(&song, 4, 2, 5);
        assert_eq!(w, ["L2", "L3", "L4", "L5", "L6", "L7", "L8", "L9"]);
        assert!((p - 2.0 / 8.0).abs() < 1e-6);
        let (w, p) = lyric_window(&song, 9, 2, 5);
        assert_eq!(w, ["L7", "L8", "L9"]);
        assert!((p - 2.0 / 3.0).abs() < 1e-6);
        // Past the end clamps to the last line.
        assert_eq!(lyric_window(&song, 50, 2, 5), lyric_window(&song, 9, 2, 5));
        assert_eq!(lyric_window(&[], 3, 2, 5), (Vec::new(), 0.0));
    }

    #[test]
    fn lyrics_window_channel_keeps_its_progress_through_all() {
        let mut f = TextFeed::default();
        let song: Vec<String> = (0..10).map(|i| format!("L{i}")).collect();
        let (w, p) = lyric_window(&song, 4, 2, 5);
        f.set("lyrics_window", w.clone(), p);
        let pick = at(&f, &req("lyrics_window", Some(TextPickMode::All)), 0.0, 1);
        assert_eq!(pick.lines, w);
        assert!((pick.progress - p).abs() < 1e-6);
    }

    // -- cost -------------------------------------------------------------

    #[test]
    fn set_shared_is_a_pointer_compare_and_keeps_the_revision_on_equal_lines() {
        let mut f = TextFeed::default();
        let a = Arc::new(vec!["x".to_string(), "y".to_string()]);
        f.set_shared("file:a", a.clone(), 0.0);
        assert_eq!(f.revision("file:a"), 1);
        f.set_shared("file:a", a.clone(), 0.0);
        assert_eq!(f.revision("file:a"), 1);
        // Equal lines in a new Arc: same revision, the pointer is adopted.
        let b = Arc::new(vec!["x".to_string(), "y".to_string()]);
        f.set_shared("file:a", b.clone(), 0.0);
        assert_eq!(f.revision("file:a"), 1);
        assert!(Arc::ptr_eq(&f.get("file:a").unwrap().lines, &b));
        f.set_shared("file:a", Arc::new(vec!["z".to_string()]), 0.0);
        assert_eq!(f.revision("file:a"), 2);
    }

    #[test]
    fn adopt_shares_the_hosts_lines_and_keeps_the_views_own_channels() {
        let mut host = TextFeed::default();
        host.set("lyrics", vec!["la".into()], 0.3);
        host.set("title", vec!["T".into()], 0.0);
        host.bpm = 128.0;
        let mut view = TextFeed::default();
        view.set("rss:https://x/feed", vec!["Headline".into()], 0.0);
        view.set("chat", vec!["gone".into()], 0.0);
        view.adopt(&host);
        assert!(Arc::ptr_eq(&view.get("lyrics").unwrap().lines, &host.get("lyrics").unwrap().lines));
        assert_eq!(view.get("lyrics").unwrap().progress, 0.3);
        assert_eq!(view.bpm, 128.0);
        assert!(view.get("rss:https://x/feed").is_some(), "the view's fetch survives");
        assert!(view.get("chat").is_none(), "a channel the host dropped goes");
        // A frame later: only the progress moved.
        host.set_progress("lyrics", 0.6);
        let rev = view.revision("lyrics");
        view.adopt(&host);
        assert_eq!(view.revision("lyrics"), rev);
        assert_eq!(view.get("lyrics").unwrap().progress, 0.6);
    }

    #[test]
    fn the_pick_cache_returns_exactly_what_resolve_does() {
        let mut f = feed_with("chat", &FIVE);
        f.set("lyrics", vec!["sing it".into()], 0.25);
        f.set("file:g", vec!["A B C D".into(), "E F # G".into()], 0.0);
        f.bpm = 120.0;
        let mut reqs = vec![
            req("chat", Some(TextPickMode::Sequential)),
            req("chat", Some(TextPickMode::RandomLine)),
            req("chat", Some(TextPickMode::Shuffle)),
            req("chat", Some(TextPickMode::All)),
            req("lyrics", None),
            req("clock", None),
            req("bpm", None),
            TextRequest::source("title", "fallback"),
        ];
        let mut g = req("file", Some(TextPickMode::RandomWord));
        g.file_path = Some("g".into());
        g.pick_count = 3;
        reqs.push(g);
        for r in &reqs {
            let mut cache = PickCache::default();
            for step in 0..40 {
                let beat = step as f64 * 0.7;
                let secs = 1_790_000_000 + step / 9;
                let frac = (step % 9) as f32 / 9.0;
                if step == 20 {
                    f.set_progress("lyrics", 0.8);
                    f.bpm = 90.0;
                }
                let want = resolve_at(&f, r, beat, 7, secs, frac);
                let got = cache.resolve_at(&f, r, beat, 7, secs, frac).clone();
                assert_eq!(got, want, "{:?} at step {step}", r.source);
            }
        }
        // A channel change is seen at once.
        let r = req("chat", Some(TextPickMode::Sequential));
        let mut cache = PickCache::default();
        let a = cache.resolve_at(&f, &r, 0.0, 1, 0, 0.0).clone();
        f.set("chat", vec!["new".into()], 0.0);
        let b = cache.resolve_at(&f, &r, 0.0, 1, 0, 0.0).clone();
        assert_ne!(a.revision, b.revision);
        assert_eq!(b.lines, vec!["new"]);
    }

    #[test]
    fn random_word_picks_hundreds_of_single_glyphs_from_a_sheet() {
        // 40 rows of 12 glyphs, the way a glyph sheet is written.
        let sheet: Vec<String> = (0..40)
            .map(|r| (0..12).map(|c| char::from(b'A' + ((r * 12 + c) % 26) as u8).to_string()).collect::<Vec<_>>().join(" "))
            .collect();
        let mut f = TextFeed::default();
        f.set("file:glyphs", sheet, 0.0);
        let mut r = req("file", Some(TextPickMode::RandomWord));
        r.file_path = Some("glyphs".into());
        r.pick_count = 336;
        let p = at(&f, &r, 0.0, 3);
        assert_eq!(p.lines.len(), 336);
        assert!(p.lines.iter().all(|g| g.chars().count() == 1), "{:?}", &p.lines[..8]);
        // Beyond the cap, the cap.
        r.pick_count = 100_000;
        assert_eq!(at(&f, &r, 0.0, 3).lines.len(), 480);
        // A lone symbol is a word of its own; punctuation on a word is not.
        let f = feed_with("file:s", &["# + wow!"]);
        let mut r = req("file", Some(TextPickMode::RandomWord));
        r.file_path = Some("s".into());
        r.pick_count = 3;
        let mut got = at(&f, &r, 0.0, 1).lines;
        got.sort();
        assert_eq!(got, vec!["#", "+", "wow"]);
    }

    #[test]
    fn rss_scanning_is_linear_in_the_body() {
        // A long feed: every title, in order.
        let mut big = String::from("<rss><channel><title>Feed</title>");
        for i in 0..5000 {
            big.push_str(&format!("<item><title>Item {i}</title><description>{}</description></item>", "x".repeat(200)));
        }
        big.push_str("</channel></rss>");
        let titles = rss_titles(&big);
        assert_eq!(titles.len(), 5000);
        assert_eq!(titles[4999], "Item 4999");
        // A hostile body of bare openers: quadratic scanning would take
        // minutes here; one pass takes milliseconds.
        let hostile = "<entry>".repeat(200_000);
        assert!(rss_titles(&hostile).is_empty());
        let mixed = "<item><entry>".repeat(100_000);
        assert!(rss_titles(&mixed).is_empty());
        // A run of bare ampersands is text, in one pass.
        let amps = format!("<item><title>{}</title></item>", "&".repeat(200_000));
        assert_eq!(rss_titles(&amps)[0].len(), 200_000);
        // Many CDATA sections in one title.
        let cdata = format!("<item><title>{}</title></item>", "<![CDATA[a]]>".repeat(50_000));
        assert_eq!(rss_titles(&cdata)[0].len(), 50_000);
    }

    // -- scramble -----------------------------------------------------------

    fn junk() -> Vec<char> {
        DEFAULT_SCRAMBLE_CHARS.chars().collect()
    }

    #[test]
    fn scramble_spans_spread_over_the_first_half_and_last_a_third() {
        let n = 20;
        let mut last_start = -1.0f32;
        for i in 0..n {
            let (s, e) = scramble_span(i, n, 42);
            assert!((0.0..=0.5).contains(&s), "start {s}");
            assert!(e > s && e <= 0.95, "end {e}");
            assert!(e - s >= 0.3, "a decode lasts about a third: {}", e - s);
            // Reading order, give or take the jitter.
            assert!(s > last_start - 0.09);
            last_start = s;
        }
        assert!(scramble_span(0, n, 42).0 < 0.05);
        assert!(scramble_span(n - 1, n, 42).0 > 0.4);
    }

    #[test]
    fn scramble_starts_as_junk_and_ends_as_the_text() {
        let lines = vec!["HELLO WORLD".to_string(), "AGAIN".to_string()];
        let j = junk();
        // At the start: every letter is junk, the spaces stay.
        let s0 = scramble_lines(&lines, 0.0, 0, 7, &j);
        assert_eq!(s0.len(), 2);
        assert_eq!(s0[0].chars().nth(5), Some(' '));
        for (a, b) in s0.iter().zip(&lines) {
            assert_eq!(a.chars().count(), b.chars().count());
            for (x, y) in a.chars().zip(b.chars()) {
                if !y.is_whitespace() {
                    assert!(j.contains(&x), "{x} is not junk");
                }
            }
        }
        // At the end: the text itself.
        assert_eq!(scramble_lines(&lines, 0.96, 99, 7, &j), lines);
        // Pure: the same inputs, the same string; another tick, other junk.
        assert_eq!(scramble_lines(&lines, 0.1, 3, 7, &j), scramble_lines(&lines, 0.1, 3, 7, &j));
        assert_ne!(scramble_lines(&lines, 0.0, 3, 7, &j), scramble_lines(&lines, 0.0, 4, 7, &j));
        // Halfway: the first letters have settled, the last ones not yet.
        // (The first letter settles by 0.44 at the latest, the last one
        // starts at 0.42 at the earliest.)
        assert_eq!(scramble_lines(&lines, 0.45, 5, 7, &j)[0].chars().next(), Some('H'));
        assert!(j.contains(&scramble_lines(&lines, 0.42, 5, 7, &j)[1].chars().last().unwrap()));
        // The resolved count grows with f.
        let resolved = |f: f32| -> usize {
            scramble_lines(&lines, f, 11, 7, &j)
                .iter()
                .zip(&lines)
                .map(|(a, b)| a.chars().zip(b.chars()).filter(|(x, y)| x == y && !y.is_whitespace()).count())
                .sum()
        };
        assert!(resolved(0.1) < resolved(0.5) && resolved(0.5) < resolved(0.9));
        assert_eq!(resolved(0.95), 15);
    }

    #[test]
    fn the_pick_cache_decodes_a_changed_pick_for_its_beats() {
        let mut f = feed_with("lyrics_next", &["FIRST LINE"]);
        let mut r = req("lyrics_next", None);
        r.scramble_beats = 2.0;
        let mut cache = PickCache::default();
        // The first pick arrives at beat 10 and decodes until beat 12.
        let a = cache.resolve_at(&f, &r, 10.0, 1, 0, 0.0).clone();
        assert_ne!(a.lines, vec!["FIRST LINE"]);
        assert_eq!(a.lines[0].chars().nth(5), Some(' '));
        let truth = lines_hash(&["FIRST LINE".to_string()]);
        assert_ne!(a.revision, truth, "the shown junk has its own revision");
        assert_eq!(a.revision, lines_hash(&a.lines));
        // A frame on the same tick shows the same string (no rebuild).
        let a2 = cache.resolve_at(&f, &r, 10.01, 1, 0, 0.0).clone();
        assert_eq!(a2.revision, a.revision);
        // A tick later the junk moved.
        let b = cache.resolve_at(&f, &r, 10.0 + 1.0 / SCRAMBLE_TICKS_PER_BEAT, 1, 0, 0.0).clone();
        assert_ne!(b.revision, a.revision);
        // Past the window: the pick itself.
        let done = cache.resolve_at(&f, &r, 12.0, 1, 0, 0.0).clone();
        assert_eq!(done.lines, vec!["FIRST LINE"]);
        assert_eq!(done.revision, truth);
        assert_eq!(done, resolve_at(&f, &r, 12.0, 1, 0, 0.0));
        // A new line scrambles again from the beat it arrives on.
        f.set("lyrics_next", vec!["SECOND".into()], 0.0);
        let c = cache.resolve_at(&f, &r, 20.0, 1, 0, 0.0).clone();
        assert_ne!(c.lines, vec!["SECOND"]);
        assert_eq!(cache.resolve_at(&f, &r, 21.99, 1, 0, 0.0).lines[0].chars().count(), 6);
        assert_eq!(cache.resolve_at(&f, &r, 22.0, 1, 0, 0.0).lines, vec!["SECOND"]);
        // Off: the cache is exactly resolve.
        r.scramble_beats = 0.0;
        let mut cache = PickCache::default();
        assert_eq!(cache.resolve_at(&f, &r, 20.0, 1, 0, 0.0).clone(), resolve_at(&f, &r, 20.0, 1, 0, 0.0));
        // An empty pick never scrambles, a silly window never either.
        r.scramble_beats = f32::NAN;
        assert_eq!(cache.resolve_at(&f, &r, 20.0, 1, 0, 0.0).lines, vec!["SECOND"]);
        // Junk from the document's own alphabet (white space ignored).
        r.scramble_beats = 4.0;
        r.scramble_chars = " x ".into();
        let mut cache = PickCache::default();
        let p = cache.resolve_at(&f, &r, 0.0, 1, 0, 0.0).clone();
        assert_eq!(p.lines, vec!["xxxxxx"]);
    }

    /// The decode counts song beats, whatever run time does, and two
    /// caches fed the same beats show the same thing.
    #[test]
    fn a_decode_follows_the_song_beat() {
        let f = feed_with("lyrics_next", &["FIRST LINE"]);
        let mut r = req("lyrics_next", Some(TextPickMode::Sequential));
        r.scramble_beats = 2.0;
        let truth = lines_hash(&["FIRST LINE".to_string()]);
        let mut a = PickCache::default();
        let mut b = PickCache::default();
        assert_ne!(a.resolve_at(&f, &r, 9.0, 1, 0, 0.0).revision, truth, "the decode starts on arrival");
        b.resolve_at(&f, &r, 9.0, 1, 0, 0.0);
        assert_eq!(a.resolve_at(&f, &r, 10.0, 1, 0, 0.0).clone(), b.resolve_at(&f, &r, 10.0, 1, 0, 0.0).clone());
        assert_eq!(a.resolve_at(&f, &r, 11.5, 1, 0, 0.0).revision, truth, "over two song beats later");
    }

    #[test]
    fn deck_channels_are_known_sources_of_their_base_kind() {
        assert_eq!(split_deck("lyrics_window_b"), ("lyrics_window", "_b"));
        assert_eq!(split_deck("title_a"), ("title", "_a"));
        assert_eq!(split_deck("lyrics"), ("lyrics", ""));
        assert_eq!(split_deck("chat_a"), ("chat_a", ""), "chat has no deck form");
        for name in ["lyrics_a", "lyrics_next_b", "lyrics_window_a", "lyrics_words_b", "title_b", "artist_a"] {
            assert!(known_source(name), "{name}");
        }
        assert!(!known_source("clock_a"));
        assert!(is_lyric_source("lyrics_a") && is_lyric_source("lyrics_next_b"));
        assert!(!is_lyric_source("lyrics_window_a") && !is_lyric_source("title_a"));
        assert_eq!(default_pick("lyrics_words_a"), TextPickMode::Sequential);
        assert_eq!(default_pick("title_b"), TextPickMode::All);
        // A deck channel resolves like any host channel.
        let mut f = TextFeed::default();
        f.set("lyrics_b", vec!["deck b sings".into()], 0.7);
        let p = at(&f, &req("lyrics_b", None), 0.0, 1);
        assert_eq!(p.lines, vec!["deck b sings"]);
        assert!((p.progress - 0.7).abs() < 1e-6);
    }

    #[test]
    fn an_override_substitutes_the_source_and_keeps_the_pick_policy() {
        let over = |source: &str, text: &str| TextOverride { source: source.into(), text: text.into(), ..Default::default() };
        let doc = TextRequest {
            source: "chat".into(),
            literal: "the doc's own".into(),
            pick: Some(TextPickMode::RandomWord),
            pick_beats: 2.0,
            pick_count: 3,
            case: TextCase::Upper,
            ..Default::default()
        };
        // The text field: the literal source with the typed line.
        let r = apply_override(&doc, &over("literal", "HELLO WORLD"));
        assert_eq!((r.source.as_str(), r.literal.as_str()), ("literal", "HELLO WORLD"));
        assert_eq!((r.pick, r.pick_beats, r.pick_count, r.case), (doc.pick, 2.0, 3, TextCase::Upper));
        // Nothing typed yet: the document's own words stand in.
        let r = apply_override(&doc, &over("literal", "  "));
        assert_eq!(r.literal, "the doc's own");
        // A deck's karaoke, the clock, a deck's title.
        assert_eq!(apply_override(&doc, &over("lyrics_a", "x")).source, "lyrics_a");
        assert_eq!(apply_override(&doc, &over("lyrics_a", "x")).literal, "the doc's own");
        assert_eq!(apply_override(&doc, &over("clock", "")).source, "clock");
        assert_eq!(apply_override(&doc, &over("title_b", "")).source, "title_b");
        // Within a family the document's own channel is kept and only the
        // deck moves: a window stays a window, the artist stays the artist.
        let window = TextRequest::source("lyrics_window", "");
        assert_eq!(apply_override(&window, &over("lyrics_b", "")).source, "lyrics_window_b");
        assert_eq!(apply_override(&window, &over("lyrics", "")).source, "lyrics_window");
        let words_a = TextRequest::source("lyrics_words_a", "");
        assert_eq!(apply_override(&words_a, &over("lyrics", "")).source, "lyrics_words");
        let artist = TextRequest::source("artist", "");
        assert_eq!(apply_override(&artist, &over("title_a", "")).source, "artist_a");
        assert_eq!(apply_override(&artist, &over("lyrics_a", "")).source, "lyrics_a");
        // The resolve then reads the substituted channel with the kept pick.
        let mut f = TextFeed::default();
        f.set("lyrics_window_b", vec!["one".into(), "two".into(), "three".into()], 0.0);
        let r = apply_override(&TextRequest { pick: Some(TextPickMode::All), ..window }, &over("lyrics_b", ""));
        assert_eq!(at(&f, &r, 0.0, 1).lines, vec!["one", "two", "three"]);
        let typed = apply_override(&TextRequest::source("lyrics", "fallback"), &over("literal", "typed"));
        assert_eq!(at(&f, &typed, 0.0, 1).lines, vec!["typed"]);
    }

    #[test]
    fn an_override_carries_the_decks_feed_url_and_file_path() {
        let doc = TextRequest {
            source: "rss".into(),
            rss_url: Some("https://doc.example/feed".into()),
            file_path: Some("doc.txt".into()),
            pick: Some(TextPickMode::Shuffle),
            ..Default::default()
        };
        let over = |source: &str, url: Option<&str>, path: Option<&str>| TextOverride {
            source: source.into(),
            text: String::new(),
            rss_url: url.map(str::to_string),
            file_path: path.map(str::to_string),
        };
        // The deck's url replaces the document's, and the channel follows.
        let r = apply_override(&doc, &over("rss", Some(" https://deck.example/rss "), None));
        assert_eq!(r.source, "rss");
        assert_eq!(r.rss_url.as_deref(), Some("https://deck.example/rss"));
        assert_eq!(r.pick, Some(TextPickMode::Shuffle), "the document's pick stays");
        assert_eq!(channel_key(&r).as_deref(), Some("rss:https://deck.example/rss"));
        // A blank url keeps the document's.
        let r = apply_override(&doc, &over("rss", Some("  "), None));
        assert_eq!(r.rss_url.as_deref(), Some("https://doc.example/feed"));
        // A literal document switched to the deck's feed reads the deck's url.
        let plain = TextRequest::literal("hello");
        let r = apply_override(&plain, &over("rss", Some("https://deck.example/rss"), None));
        assert_eq!(channel_key(&r).as_deref(), Some("rss:https://deck.example/rss"));
        // The text file, the same way.
        let r = apply_override(&plain, &over("file", None, Some("C:/words/set.txt")));
        assert_eq!((r.source.as_str(), r.file_path.as_deref()), ("file", Some("C:/words/set.txt")));
        assert_eq!(channel_key(&r).as_deref(), Some("file:C:/words/set.txt"));
        // The url and path only ride their own source.
        let r = apply_override(&doc, &over("clock", Some("https://deck.example/rss"), Some("x.txt")));
        assert_eq!(r.rss_url.as_deref(), Some("https://doc.example/feed"));
        assert_eq!(r.file_path.as_deref(), Some("doc.txt"));
        // The chat source needs neither.
        assert_eq!(apply_override(&plain, &over("chat", None, None)).source, "chat");
    }

    #[test]
    fn feed_lines_reads_rss_and_atom_titles() {
        let rss = "<?xml version=\"1.0\"?><rss><channel><title>Feed</title>\
            <item><title>One &amp; two</title></item><item><title>Three</title></item></channel></rss>";
        assert_eq!(feed_lines(rss), vec!["One & two", "Three"]);
        let atom = "\u{feff}\n <feed><title>F</title><entry><title>Alpha</title></entry><entry><title>Beta</title></entry></feed>";
        assert_eq!(feed_lines(atom), vec!["Alpha", "Beta"]);
        // Markup without items is not read as text.
        assert!(feed_lines("<html><body>Not a feed</body></html>").is_empty());
    }

    #[test]
    fn feed_lines_reads_a_json_array_of_strings() {
        assert_eq!(feed_lines(r#"["first", "  second  line ", "", 3, null, "caf\u00e9 \ud83d\ude00"]"#), vec![
            "first",
            "second line",
            "caf\u{e9} \u{1f600}",
        ]);
        assert!(feed_lines("[]").is_empty());
    }

    #[test]
    fn feed_lines_reads_a_json_array_of_objects() {
        let body = r#"[
            {"id": 1, "title": "By title", "text": "not this"},
            {"id": 2, "text": "By text"},
            {"id": 3, "name": "By name"},
            {"id": 4, "headline": "By headline"},
            {"id": 5, "content": "By content"},
            {"id": 6, "title": "", "name": "Empty title falls through"},
            {"id": 7, "url": "nothing to show"},
            {"id": 8, "title": {"nested": true}, "text": "Object title skipped"}
        ]"#;
        assert_eq!(feed_lines(body), vec![
            "By title",
            "By text",
            "By name",
            "By headline",
            "By content",
            "Empty title falls through",
            "Object title skipped",
        ]);
    }

    #[test]
    fn feed_lines_reads_a_json_object_holding_the_list() {
        for key in ["items", "entries", "data", "results"] {
            let body = format!(r#"{{"version": "1", "{key}": [{{"title": "A"}}, "B"], "count": 2}}"#);
            assert_eq!(feed_lines(&body), vec!["A", "B"], "{key}");
        }
        // A list key holding no array is skipped for the next one.
        assert_eq!(feed_lines(r#"{"data": 3, "results": ["R"]}"#), vec!["R"]);
        // JSON of no known shape yields nothing, not its source text.
        assert!(feed_lines(r#"{"status": "ok"}"#).is_empty());
    }

    #[test]
    fn feed_lines_reads_plain_text_one_item_a_line() {
        assert_eq!(feed_lines("  one \r\n\n two\n\t\nthree  "), vec!["one", "two", "three"]);
        // Broken JSON is plain text.
        assert_eq!(feed_lines("[intro] hello\nworld"), vec!["[intro] hello", "world"]);
        assert_eq!(feed_lines("{ not json"), vec!["{ not json"]);
        // At most MAX_FEED_ITEMS items, from any shape.
        let many: String = (0..2000).map(|i| format!("line {i}\n")).collect();
        let lines = feed_lines(&many);
        assert_eq!(lines.len(), MAX_FEED_ITEMS);
        assert_eq!(lines[MAX_FEED_ITEMS - 1], format!("line {}", MAX_FEED_ITEMS - 1));
        let arr = format!("[{}]", (0..2000).map(|i| format!("\"s{i}\"")).collect::<Vec<_>>().join(","));
        assert_eq!(feed_lines(&arr).len(), MAX_FEED_ITEMS);
        assert!(feed_lines("").is_empty() && feed_lines(" \n \n").is_empty());
    }

    #[test]
    fn feed_lines_is_linear_and_refuses_deep_nesting() {
        // A deep nest is refused (and read as one plain line), never a
        // stack overflow.
        let deep = "[".repeat(100_000);
        assert_eq!(feed_lines(&deep).len(), 1);
        let nest = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
        assert!(json::parse(&nest(json::MAX_DEPTH)).is_some());
        assert!(json::parse(&nest(json::MAX_DEPTH + 2)).is_none());
        // A big JSON feed reads in one pass.
        let big = format!(
            "{{\"items\": [{}]}}",
            (0..100_000).map(|i| format!("{{\"title\": \"T{i}\"}}")).collect::<Vec<_>>().join(",")
        );
        let lines = feed_lines(&big);
        assert_eq!(lines.len(), MAX_FEED_ITEMS);
        assert_eq!(lines[0], "T0");
        // A long unterminated string of escapes stays linear too.
        let junk = format!("[\"{}", "\\n".repeat(200_000));
        assert_eq!(feed_lines(&junk).len(), 1);
    }

    #[test]
    fn only_the_karaoke_sources_carry_a_sung_fraction() {
        assert!(is_lyric_source("lyrics") && is_lyric_source(" lyrics_next "));
        for s in ["lyrics_window", "lyrics_words", "clock", "literal", "title", "chat"] {
            assert!(!is_lyric_source(s), "{s}");
        }
        assert!(is_view_channel("rss:https://x") && is_view_channel("file:a.txt"));
        assert!(!is_view_channel("lyrics"));
    }
}
