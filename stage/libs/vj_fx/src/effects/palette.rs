//! THE EFFECT PALETTES: which four colours an effect draws with, per
//! channel and for the whole show, and the rules the palette panels share.
//!
//! Ported from the donor console (`fx_colors`, `fx_palette_ui`,
//! `palette_store`; deleted in ef48f3d9). Every effect document names four
//! colours with fixed roles -- bg (clear, fog, backdrop), a (primary), b
//! (secondary, sides), c (highlight, rim). A channel can draw with its own
//! colours under hand tweaks, a palette picked in their place, the
//! dominant colours of the picture it plays over, or the show palette, and
//! the show palette can be laid over every channel at once. [`resolve`] is
//! that decision, once per channel per frame; it answers `None` when the
//! document's own colours stand, so an untouched channel draws exactly as
//! it did before palettes (`VjFxView::set_color_override`).
//!
//! The rows a chooser offers are grown from a SEED colour, which is the
//! primary of every palette offered: the widget library's harmonies
//! (`theme_tokens::Harmony`) round the seed's hue in three moods
//! ([`suggestions_for`]), or round a colour standing in for a seed with no
//! hue of its own ([`grown_from`]). The operator's own saved palettes are
//! a plain text file of schemes ([`saved_palettes`]).
//!
//! Pure: no `Cx`, no files. The colour maths is OKLab and OKLCH.

use makepad_widgets::makepad_tween::{
    linear_to_oklab, linear_to_srgb, oklab_to_linear, oklab_to_oklch, oklch_to_oklab, rgb_to_hsv, srgb_to_linear, Rgba,
};
use makepad_widgets::theme_tokens::Harmony;
use makepad_widgets::Vec4f;

/// Four colours in the order the documents name them: bg, a, b, c.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FxPalette(pub [Vec4f; 4]);

impl FxPalette {
    /// What a document that names no colours draws with (effects/doc.rs),
    /// and so where the show palette starts.
    pub const DOCUMENT_DEFAULT: FxPalette = FxPalette([
        Vec4f { x: 0.01, y: 0.012, z: 0.03, w: 1.0 },
        Vec4f { x: 0.28, y: 0.94, z: 1.0, w: 1.0 },
        Vec4f { x: 1.0, y: 0.25, z: 0.63, w: 1.0 },
        Vec4f { x: 1.0, y: 1.0, z: 1.0, w: 1.0 },
    ]);
}

/// Where one channel's colours come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChannelSource {
    /// The document's own, with the hand tweaks over them.
    #[default]
    Own,
    /// A palette chosen in the document's place, with the tweaks over it.
    Picked,
    /// The dominant colours of the picture the channel plays over or beside.
    Texture,
    /// The show palette.
    Show,
}

impl ChannelSource {
    pub const ALL: [ChannelSource; 4] =
        [ChannelSource::Own, ChannelSource::Picked, ChannelSource::Texture, ChannelSource::Show];

    /// The word a profile file writes for this source.
    pub fn key(self) -> &'static str {
        match self {
            ChannelSource::Own => "own",
            ChannelSource::Picked => "picked",
            ChannelSource::Texture => "texture",
            ChannelSource::Show => "show",
        }
    }

    pub fn from_key(key: &str) -> Option<ChannelSource> {
        ChannelSource::ALL.into_iter().find(|source| source.key() == key)
    }
}

/// What the suggestions and the combinations grew their other three
/// colours from, for a seed that could not grow them itself
/// (`growth_colors`). It is worked out from the colours the
/// target drew with as the seed was set, which a pick then changes, so it
/// is kept: with the show's seed, and with a channel's pick from those
/// rows. The same seed and the same record grow the same rows, the
/// palette picked from them among them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GrownFrom {
    /// One colour the target drew with, as it stands in for the seed
    /// (`stand_in`).
    Color(Vec4f),
    /// The wheel's hues, spread from the seed's own
    /// (`WHEEL_HUES`).
    Wheel,
}

impl GrownFrom {
    /// The word a file writes for it: `wheel`, or the colour.
    pub fn key(self) -> String {
        match self {
            GrownFrom::Color(color) => color_hex(color),
            GrownFrom::Wheel => "wheel".to_string(),
        }
    }

    pub fn from_key(word: &str) -> Option<GrownFrom> {
        if word == "wheel" {
            return Some(GrownFrom::Wheel);
        }
        parse_color(word).map(GrownFrom::Color)
    }
}

/// One effect's colour state. It is saved in the effect's profile beside
/// its dials, so an effect keeps its colours wherever it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChannelPalette {
    pub source: ChannelSource,
    /// A colour changed by hand, in the order bg, a, b, c; `None` keeps the
    /// colour underneath.
    pub tweak: [Option<Vec4f>; 4],
    /// The palette `Picked` draws with. It is kept while another source is
    /// on, so switching back finds it again.
    pub picked: Option<FxPalette>,
    /// What the row the picked palette was chosen from grew from, where
    /// the seed could not grow it itself ([`GrownFrom`]): kept with the
    /// pick, so the chooser opened again, after a relaunch too, grows the
    /// same rows and outlines the pick. `None` for a pick from a row the
    /// seed grows alone, from EFFECTS or SAVED, from the remote surface, or
    /// frozen by a first switch to PICKED.
    pub grown: Option<GrownFrom>,
}

impl ChannelPalette {
    /// Nothing to save: an effect whose colours were never touched writes no
    /// palette lines, and its profile reads as it did before palettes.
    pub fn is_default(&self) -> bool {
        *self == ChannelPalette::default()
    }

    /// Appends this palette's profile lines, one fact a line; nothing at all
    /// for the default.
    pub fn encode(&self, out: &mut String) {
        if self.is_default() {
            return;
        }
        out.push_str(&format!("palette_source {}\n", self.source.key()));
        for (index, tweak) in self.tweak.iter().enumerate() {
            if let Some(color) = tweak {
                out.push_str(&format!("palette_tweak {index} {}\n", color_hex(*color)));
            }
        }
        if let Some(picked) = &self.picked {
            out.push_str("palette_picked");
            for color in picked.0 {
                out.push(' ');
                out.push_str(&color_hex(color));
            }
            out.push('\n');
        }
        if let Some(grown) = self.grown {
            out.push_str(&format!("palette_grown {}\n", grown.key()));
        }
    }

    /// Reads one profile line into this palette and answers whether the line
    /// was one of the palette's own. A malformed value on one of its own
    /// lines is skipped but still answers true, so a caller can offer every
    /// line here first and keep the rest for itself.
    pub fn decode_line(&mut self, line: &str) -> bool {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("palette_source") => {
                if let Some(source) = words.next().and_then(ChannelSource::from_key) {
                    self.source = source;
                }
            }
            Some("palette_tweak") => {
                let index = words.next().and_then(|word| word.parse::<usize>().ok());
                let color = words.next().and_then(parse_color);
                if let (Some(index), Some(color)) = (index.filter(|index| *index < 4), color) {
                    self.tweak[index] = Some(color);
                }
            }
            Some("palette_picked") => {
                if let Some(picked) = parse_palette(words) {
                    self.picked = Some(picked);
                }
            }
            Some("palette_grown") => {
                if let Some(grown) = words.next().and_then(GrownFrom::from_key) {
                    self.grown = Some(grown);
                }
            }
            _ => return false,
        }
        true
    }
}

/// Where the show palette's colours come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShowSource {
    /// What the operator set, a fade in progress included.
    #[default]
    Manual,
    /// The two decks' resolved palettes, mixed by the crossfader.
    Channel,
    /// The palette animator's lanes on the beat clock (`palette_anim`).
    Animator,
}

impl ShowSource {
    pub const ALL: [ShowSource; 3] = [ShowSource::Manual, ShowSource::Channel, ShowSource::Animator];

    /// The word `show-palette.txt` writes for this source.
    pub fn key(self) -> &'static str {
        match self {
            ShowSource::Manual => "manual",
            ShowSource::Channel => "channel",
            ShowSource::Animator => "animator",
        }
    }

    pub fn from_key(key: &str) -> Option<ShowSource> {
        ShowSource::ALL.into_iter().find(|source| source.key() == key)
    }
}

/// The show's own palette: one for the whole show, graded as a desk grades
/// light, and able to stand in for every channel's colours at once.
#[derive(Clone, Debug, PartialEq)]
pub struct ShowPalette {
    /// The palette as set: a pick's target, or what the followed source
    /// reported last. What the channels see is [`ShowPalette::shown`].
    pub colors: FxPalette,
    /// Chroma scale for all four colours, 0..2, 1 as written.
    pub saturation: f32,
    /// Lightness shift for all four colours, -0.5..0.5, 0 as written.
    pub lightness: f32,
    /// The seed: the primary of every palette the suggestions and the
    /// combinations offer, and what they grow the other three colours from
    /// where it has a hue to grow from (`growth_colors`).
    pub seed: Vec4f,
    /// What the rows grow their other three colours from where the seed
    /// cannot grow them itself ([`GrownFrom`]): worked out from the show's
    /// colours as the seed is set and kept with it in the file, so the
    /// rows after a relaunch are the rows before it, the palette picked
    /// from them among them. `None` where the seed grows them itself, and
    /// in a file written before it was kept, which has it worked out again
    /// at startup.
    pub grown: Option<GrownFrom>,
    pub source: ShowSource,
    /// Every channel wears the show palette, whatever its own source.
    pub over_channels: bool,
    /// How long the show takes to arrive at new colours; 0 cuts. A pick
    /// fades over it ([`ShowPalette::pick`]), and so does every switch of
    /// the source ([`ShowPalette::set_source`]): into a followed source,
    /// from one followed source to another, and back to MANUAL. A hand
    /// edit of one colour cuts ([`ShowPalette::set_color`]).
    pub fade_seconds: f32,
    /// The colours as set by hand: on `Manual` the palette itself, and
    /// kept as it was when the show left `Manual`, a pick's target, fading
    /// or not, with any edit over it. A followed source never writes here.
    /// See [`ShowPalette::hand`].
    hand: FxPalette,
    /// Where the running fade started; `colors` itself at rest.
    from: FxPalette,
    fade_elapsed: f64,
    /// The running fade's length, fixed when it started (a FADE knob turned
    /// mid-fade sets the next one); 0 at rest.
    fade_length: f64,
}

impl Default for ShowPalette {
    fn default() -> Self {
        let colors = FxPalette::DOCUMENT_DEFAULT;
        ShowPalette {
            colors,
            saturation: 1.0,
            lightness: 0.0,
            seed: colors.0[1],
            grown: None,
            source: ShowSource::Manual,
            over_channels: false,
            fade_seconds: 2.0,
            hand: colors,
            from: colors,
            fade_elapsed: 0.0,
            fade_length: 0.0,
        }
    }
}

/// Frame times summed in floating point land a hair either side of a
/// fade's length; a fade this close to its end is done.
const FADE_END_SLACK: f64 = 1e-6;

impl ShowPalette {
    /// Fades from what is shown now to `to` over `fade_seconds`; 0 cuts.
    ///
    /// A pick is the operator setting the palette by hand, so it takes the
    /// show back to `Manual`: a followed source would overwrite it on the
    /// next frame. Saturation and lightness grade the whole fade, so the
    /// fade starts from the current mix before them.
    pub fn pick(&mut self, to: FxPalette) {
        self.source = ShowSource::Manual;
        self.begin_fade();
        self.colors = to;
        self.hand = to;
        if !self.fading() {
            self.rest();
        }
    }

    /// One of the four colours changed by hand, `index` in the order bg, a,
    /// b, c; an index past 3 changes nothing.
    ///
    /// A swatch reports on every move of the hand, so an edit cuts where a
    /// pick fades: a fade begun again at each move would trail behind it. It
    /// is the operator setting the palette by hand, as a pick is, so it takes
    /// the show back to `Manual`. A fade still running lands where it was
    /// going, with the edit over it: the swatches show the palette as set,
    /// and that is what the hand changed.
    pub fn set_color(&mut self, index: usize, color: Vec4f) {
        let Some(slot) = self.colors.0.get_mut(index) else { return };
        *slot = color;
        self.source = ShowSource::Manual;
        self.hand = self.colors;
        self.rest();
    }

    /// Advances a running fade by `dt` seconds. True when there was a fade
    /// to move, the step that lands it included, so the caller pushes the
    /// new colours on every frame that answers true and can stop pumping
    /// after the first false.
    pub fn tick(&mut self, dt: f64) -> bool {
        if !self.fading() {
            return false;
        }
        if dt.is_finite() && dt > 0.0 {
            self.fade_elapsed += dt;
        }
        if self.fade_elapsed >= self.fade_length - FADE_END_SLACK {
            self.rest();
        }
        true
    }

    pub fn fading(&self) -> bool {
        self.fade_elapsed < self.fade_length
    }

    /// The show's colours as set by hand. On `Manual` they are the palette
    /// itself, a pick's target while it fades. Under a followed source they
    /// are what the palette was set to when the show left `Manual`, which
    /// the source never writes over: `show-palette.txt` keeps them, a lane
    /// of the palette animator with no keyframe gives them, and FOLLOW set
    /// back to MANUAL fades to them. So a pick still fading when the show
    /// starts to follow is kept as the show's own, not the palette it was
    /// fading from.
    pub fn hand(&self) -> FxPalette {
        match self.source {
            ShowSource::Manual => self.colors,
            _ => self.hand,
        }
    }

    /// What the followed source (the two decks' channels, mixed by the crossfader)
    /// reports this frame. Ignored while `Manual`, where the operator's pick
    /// holds. A
    /// fade into the source that is still running keeps running, toward
    /// the moving target.
    pub fn follow(&mut self, live: FxPalette) {
        if self.source == ShowSource::Manual {
            return;
        }
        self.colors = live;
        if !self.fading() {
            self.from = live;
        }
    }

    /// The four colours the channels see: the fade's mix, then saturation
    /// and lightness.
    pub fn shown(&self) -> FxPalette {
        graded(&self.mixed(), self.saturation, self.lightness)
    }

    /// Switches where the colours come from. A followed source must not be
    /// fed its own output, so choosing `Channel` switches `over_channels`
    /// off.
    ///
    /// Every switch fades over `fade_seconds` from what is shown at that
    /// moment, since the colours it goes to are not the ones on screen, and
    /// nothing jumps. Leaving `Manual` keeps the palette as set as the
    /// show's hand-set colours ([`ShowPalette::hand`]) and fades into the
    /// source. Coming back to `Manual` from any followed source fades to
    /// those hand-set colours: the operator's own colours come back, and
    /// they are what the file holds. One followed source to another fades
    /// into the new one and keeps them.
    pub fn set_source(&mut self, source: ShowSource) {
        if source == ShowSource::Channel {
            self.over_channels = false;
        }
        if source == self.source {
            return;
        }
        if self.source == ShowSource::Manual {
            self.hand = self.colors;
        }
        self.begin_fade();
        if source == ShowSource::Manual {
            self.colors = self.hand;
        }
        if !self.fading() {
            self.rest();
        }
        self.source = source;
    }

    /// Lays the show palette over every channel. Refused (false, nothing
    /// changes) while the show follows the channels: the channels would then
    /// be following themselves.
    pub fn set_over_channels(&mut self, on: bool) -> bool {
        if on && self.source == ShowSource::Channel {
            return false;
        }
        self.over_channels = on;
        true
    }

    /// The body of `show-palette.txt`, one fact a line. The colours are the
    /// hand-set ones ([`ShowPalette::hand`]): a fade in progress is written
    /// as where it is going, and a followed source's colours, which move
    /// every frame, are never written.
    pub fn encode(&self) -> String {
        let mut out = String::from("colors");
        for color in self.hand().0 {
            out.push(' ');
            out.push_str(&color_hex(color));
        }
        out.push('\n');
        out.push_str(&format!("saturation {}\n", self.saturation));
        out.push_str(&format!("lightness {}\n", self.lightness));
        out.push_str(&format!("seed {}\n", color_hex(self.seed)));
        if let Some(grown) = self.grown {
            out.push_str(&format!("grown {}\n", grown.key()));
        }
        out.push_str(&format!("source {}\n", self.source.key()));
        out.push_str(&format!("over_channels {}\n", u8::from(self.over_channels)));
        out.push_str(&format!("fade_seconds {}\n", self.fade_seconds));
        out
    }

    /// Tolerant read of [`ShowPalette::encode`]'s body: unknown and
    /// malformed lines are skipped, missing ones keep the default.
    pub fn decode(text: &str) -> ShowPalette {
        let mut show = ShowPalette::default();
        let number = |word: Option<&str>| word.and_then(|word| word.parse::<f32>().ok()).filter(|value| value.is_finite());
        for line in text.lines() {
            let mut words = line.split_whitespace();
            match words.next() {
                Some("colors") => {
                    if let Some(colors) = parse_palette(words) {
                        show.colors = colors;
                    }
                }
                Some("saturation") => {
                    if let Some(value) = number(words.next()) {
                        show.saturation = value.clamp(0.0, 2.0);
                    }
                }
                Some("lightness") => {
                    if let Some(value) = number(words.next()) {
                        show.lightness = value.clamp(-0.5, 0.5);
                    }
                }
                Some("seed") => {
                    if let Some(color) = words.next().and_then(parse_color) {
                        show.seed = color;
                    }
                }
                Some("grown") => {
                    if let Some(grown) = words.next().and_then(GrownFrom::from_key) {
                        show.grown = Some(grown);
                    }
                }
                Some("source") => {
                    if let Some(source) = words.next().and_then(ShowSource::from_key) {
                        show.source = source;
                    }
                }
                Some("over_channels") => show.over_channels = words.next() == Some("1"),
                Some("fade_seconds") => {
                    if let Some(value) = number(words.next()) {
                        show.fade_seconds = value.max(0.0);
                    }
                }
                _ => {}
            }
        }
        // A file edited by hand can hold both halves of a loop; the source
        // wins, as it does in `set_source`.
        if show.source == ShowSource::Channel {
            show.over_channels = false;
        }
        show.hand = show.colors;
        show.from = show.colors;
        show
    }

    /// The fade's mix as it stands, before saturation and lightness.
    fn mixed(&self) -> FxPalette {
        if self.fading() {
            mix(&self.from, &self.colors, (self.fade_elapsed / self.fade_length) as f32)
        } else {
            self.colors
        }
    }

    /// Starts a fade from the current mix; the caller sets the target.
    fn begin_fade(&mut self) {
        self.from = self.mixed();
        self.fade_elapsed = 0.0;
        self.fade_length = if self.fade_seconds.is_finite() {
            self.fade_seconds.max(0.0) as f64
        } else {
            0.0
        };
    }

    fn rest(&mut self) {
        self.from = self.colors;
        self.fade_elapsed = 0.0;
        self.fade_length = 0.0;
    }
}

/// Under this OKLCH chroma a colour reads as grey, whatever hue the maths
/// finds in it: #80807e is grey to the eye at chroma 0.003, but its hue is
/// 106 degrees, and a mix that kept that hue would carry a blue through
/// teal and green to reach it. The chooser draws the same line when it lays
/// a combination round a seed's hue.
pub const GREY_CHROMA: f64 = 0.02;

/// `a` to `b` by `t` (0..1), each colour in OKLCH with the hue taking the
/// short way round and alpha moving linearly. An end under [`GREY_CHROMA`]
/// has no hue of its own and takes the other end's, so a grey mixes toward
/// a colour through paler versions of that colour; two such ends mix in
/// OKLab, where no hue is involved. The ends are returned as given, so a
/// finished fade shows its target to the bit.
pub fn mix(a: &FxPalette, b: &FxPalette, t: f32) -> FxPalette {
    if t.is_nan() || t <= 0.0 {
        return *a;
    }
    if t >= 1.0 {
        return *b;
    }
    let mut out = *a;
    for (color, (from, to)) in out.0.iter_mut().zip(a.0.iter().zip(b.0.iter())) {
        *color = mix_color(*from, *to, t as f64);
    }
    out
}

/// One colour of [`mix`]: `a` to `b` by `t`, the ends returned as given.
/// The palette animator fades each of its four colours by its own `t`.
pub fn mix_one(a: Vec4f, b: Vec4f, t: f32) -> Vec4f {
    if t.is_nan() || t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    mix_color(a, b, t as f64)
}

fn mix_color(from: Vec4f, to: Vec4f, t: f64) -> Vec4f {
    let lerp = |p: f64, q: f64| p + (q - p) * t;
    let alpha = lerp(from.w as f64, to.w as f64) as f32;
    let (p, q) = (oklch(from), oklch(to));
    let (hue_from, hue_to) = match (p[1] < GREY_CHROMA, q[1] < GREY_CHROMA) {
        (true, true) => {
            let (p, q) = (oklch_to_oklab(p), oklch_to_oklab(q));
            let lab = [lerp(p[0], q[0]), lerp(p[1], q[1]), lerp(p[2], q[2])];
            return from_oklch(oklab_to_oklch(lab), alpha);
        }
        (true, false) => (q[2], q[2]),
        (false, true) => (p[2], p[2]),
        (false, false) => (p[2], q[2]),
    };
    let mut turn = (hue_to - hue_from).rem_euclid(360.0);
    if turn > 180.0 {
        turn -= 360.0;
    }
    from_oklch([lerp(p[0], q[0]), lerp(p[1], q[1]), hue_from + turn * t], alpha)
}

/// Every colour's chroma scaled by `saturation` (0..2, 1 as written) and its
/// lightness shifted by `lightness` (-0.5..0.5, 0 as written), in OKLCH so
/// the hue stays put. A colour pushed past what sRGB can show comes back by
/// losing chroma, not by clipping channels, which would turn its hue.
pub fn graded(p: &FxPalette, saturation: f32, lightness: f32) -> FxPalette {
    let saturation: f64 = if saturation.is_finite() { saturation.clamp(0.0, 2.0).into() } else { 1.0 };
    let lightness: f64 = if lightness.is_finite() { lightness.clamp(-0.5, 0.5).into() } else { 0.0 };
    FxPalette(p.0.map(|color| {
        let [l, c, h] = oklch(color);
        from_oklch([l + lightness, c * saturation, h], color.w)
    }))
}

/// Hue buckets in the dominant-colour histogram, 15 degrees each: the same
/// pass as `apc40::thumb_color`, which picks one colour for a pad.
const HUE_BUCKETS: usize = 24;
/// A pixel must be at least this saturated and lit to vote for a hue.
const VOTE_MIN_SAT: f64 = 0.22;
const VOTE_MIN_VAL: f64 = 0.16;
/// A pixel whose brightest channel is below this (0..255) is dark:
/// backdrop, shadow, the black around a picture. Dark pixels vote for bg
/// only. The brightest channel and not the luma: pure blue has a luma of
/// 18, and a deep blue or red is a colour, not a shadow. For a neutral grey
/// the two are the same, so the grey cut is where it was.
const DARK_LEVEL: u32 = 40;
/// A picture speaks for itself when this share of its visible pixels is
/// lit. The black between two shots with a small logo on it is not a white
/// picture, and must not replace the palette of the shot before.
const LIT_MIN_SHARE: f64 = 0.02;
/// Below this alpha a pixel is not part of the picture.
const MIN_ALPHA: u32 = 64;
/// The primary hue must cover this share of the lit pixels to count, as a
/// pad's colour must: forty red roof texels on a grey house are no reason
/// to paint the whole palette red.
const HUE_MIN_SHARE: f64 = 0.10;
/// The second and third hues may be accents, but not specks.
const ACCENT_MIN_SHARE: f64 = 0.05;
/// bg is the picture's own dark when a tenth of the picture is dark.
const DARK_MIN_SHARE: f64 = 0.10;
/// At most this many pixels are read: a thumbnail may be 512 by 512, and a
/// 24-bucket histogram learns nothing from the last quarter million.
const MAX_SAMPLES: usize = 128 * 128;

/// The four dominant colours of a picture, `None` when it has nothing lit
/// to speak of (empty, transparent, dark all over, or dark but for a speck
/// under a fiftieth of it).
///
/// Pixels are `u32` as `ThumbPixels::bgra` and `media::nv12_proxy_bgra`
/// hold them: `0xAARRGGBB`, which is B, G, R, A in memory on a
/// little-endian machine, hence the name. The proxy's alpha is always
/// 0xff; a thumbnail's is the sprite's key.
///
/// Every lit, saturated pixel votes for its hue bucket, weighted by
/// saturation times value, as in `apc40::thumb_color`. a is the heaviest
/// hue covering a tenth of the lit pixels; b and c follow in order of
/// weight, but a bucket beside one already taken is passed over when a
/// further bucket, itself beside none taken, carries at least half its
/// weight, so a picture of one red and one blue does not come back as
/// three reds. Each is the average of its own pixels, a colour that is
/// really in the picture. With fewer than three hues the rest are tonal
/// steps of a, lighter then darker; a picture with no hue to speak of is
/// honest grey, a being its lit mean.
/// bg is the average of the dark pixels when they are a tenth of the
/// picture, otherwise a dark step of a.
pub fn dominant4(bgra: &[u32], width: usize, height: usize) -> Option<FxPalette> {
    if width == 0 {
        return None;
    }
    let height = height.min(bgra.len() / width);
    if height == 0 {
        return None;
    }
    let step = ((width * height) as f64 / MAX_SAMPLES as f64).sqrt().ceil().max(1.0) as usize;
    let mut votes = [0.0f64; HUE_BUCKETS];
    let mut hues = [ColorSum::default(); HUE_BUCKETS];
    let mut dark = ColorSum::default();
    let mut lit = ColorSum::default();
    for y in ((step / 2).min(height - 1)..height).step_by(step) {
        let row = &bgra[y * width..(y + 1) * width];
        for &pixel in row.iter().skip((step / 2).min(width - 1)).step_by(step) {
            if (pixel >> 24) < MIN_ALPHA {
                continue;
            }
            let (r, g, b) = ((pixel >> 16) & 0xff, (pixel >> 8) & 0xff, pixel & 0xff);
            if r.max(g).max(b) < DARK_LEVEL {
                dark.add(r, g, b);
                continue;
            }
            lit.add(r, g, b);
            let [h, s, v] = rgb_to_hsv([r, g, b].map(|c| c as f64 / 255.0));
            if s < VOTE_MIN_SAT || v < VOTE_MIN_VAL {
                continue;
            }
            let bucket = ((h / 360.0 * HUE_BUCKETS as f64) as usize).min(HUE_BUCKETS - 1);
            votes[bucket] += s * v;
            hues[bucket].add(r, g, b);
        }
    }
    let visible = dark.count + lit.count;
    if lit.count == 0 || (lit.count as f64) < visible as f64 * LIT_MIN_SHARE {
        return None;
    }
    let share = |sum: &ColorSum| sum.count as f64 / lit.count as f64;
    let mut order: Vec<usize> =
        (0..HUE_BUCKETS).filter(|&k| share(&hues[k]) >= ACCENT_MIN_SHARE).collect();
    order.sort_by(|&p, &q| votes[q].total_cmp(&votes[p]).then(p.cmp(&q)));
    let mut taken: Vec<usize> = Vec::with_capacity(3);
    if let Some(first) = order.iter().position(|&k| share(&hues[k]) >= HUE_MIN_SHARE) {
        taken.push(order.remove(first));
        for (i, &k) in order.iter().enumerate() {
            if taken.len() == 3 {
                break;
            }
            let beside = |bucket: usize| taken.iter().any(|&t| adjacent(t, bucket));
            // A further bucket beside a taken one is another shade of a hue
            // already in, not the further hue this rule makes room for, so
            // it is no reason to pass over this one.
            if beside(k)
                && order[i + 1..].iter().any(|&further| !beside(further) && votes[further] >= votes[k] * 0.5)
            {
                continue;
            }
            taken.push(k);
        }
    }
    let a = match taken.first() {
        Some(&k) => hues[k].mean(),
        None => lit.mean(),
    };
    let b = match taken.get(1) {
        Some(&k) => hues[k].mean(),
        None => lighter(a),
    };
    let c = match taken.get(2) {
        Some(&k) => hues[k].mean(),
        None if taken.len() == 2 => lighter(a),
        None => darker(a),
    };
    let bg = if dark.count as f64 >= visible as f64 * DARK_MIN_SHARE {
        dark.mean()
    } else {
        dark_step(a)
    };
    Some(FxPalette([bg, a, b, c]))
}

/// What a channel draws with this frame, `None` when that is the document's
/// own colours untouched, so the engine takes no override at all.
///
/// In order: the show palette when it is laid over every channel or the
/// channel asks for it; the texture's palette when the channel asks for it
/// and there is a picture; the picked palette with the tweaks over it; the
/// document's colours with the tweaks over them. A `Texture` channel with
/// no picture, or a `Picked` one with nothing picked, draws as `Own`.
pub fn resolve(
    document: [Vec4f; 4],
    channel: &ChannelPalette,
    show: &ShowPalette,
    texture: Option<&FxPalette>,
) -> Option<[Vec4f; 4]> {
    if show.over_channels || channel.source == ChannelSource::Show {
        return Some(show.shown().0);
    }
    let base = match (channel.source, texture, &channel.picked) {
        (ChannelSource::Texture, Some(texture), _) => return Some(texture.0),
        (ChannelSource::Picked, _, Some(picked)) => Some(picked.0),
        _ => None,
    };
    if base.is_none() && channel.tweak.iter().all(Option::is_none) {
        return None;
    }
    let mut colors = base.unwrap_or(document);
    for (color, tweak) in colors.iter_mut().zip(channel.tweak) {
        if let Some(tweak) = tweak {
            *color = tweak;
        }
    }
    Some(colors)
}


/// How far a lighter tonal step moves toward white, as a share of the room
/// left above the colour.
const TONE_LIGHTER: f64 = 0.45;
/// A darker tonal step keeps this share of the lightness.
const TONE_DARKER: f64 = 0.55;
/// bg keeps this share of a's lightness and this share of its chroma: dark
/// enough to be a ground, still tinted with a.
const BG_LIGHTNESS: f64 = 0.22;
const BG_CHROMA: f64 = 0.6;

fn lighter(color: Vec4f) -> Vec4f {
    let [l, c, h] = oklch(color);
    from_oklch([l + (1.0 - l) * TONE_LIGHTER, c, h], color.w)
}

fn darker(color: Vec4f) -> Vec4f {
    let [l, c, h] = oklch(color);
    from_oklch([l * TONE_DARKER, c, h], color.w)
}

fn dark_step(color: Vec4f) -> Vec4f {
    let [l, c, h] = oklch(color);
    from_oklch([l * BG_LIGHTNESS, c * BG_CHROMA, h], 1.0)
}

/// One fixture group's colour: its hue at full saturation, its level as the

fn adjacent(p: usize, q: usize) -> bool {
    (p + 1) % HUE_BUCKETS == q || (q + 1) % HUE_BUCKETS == p
}

/// Channel sums of 8-bit pixels, for an average colour that is really in
/// the picture.
#[derive(Clone, Copy, Default)]
struct ColorSum {
    r: u64,
    g: u64,
    b: u64,
    count: u64,
}

impl ColorSum {
    fn add(&mut self, r: u32, g: u32, b: u32) {
        self.r += r as u64;
        self.g += g as u64;
        self.b += b as u64;
        self.count += 1;
    }

    fn mean(&self) -> Vec4f {
        let n = self.count.max(1) as f32 * 255.0;
        Vec4f { x: self.r as f32 / n, y: self.g as f32 / n, z: self.b as f32 / n, w: 1.0 }
    }
}

/// OKLCH `[L, C, h]` of an sRGB colour, hue in degrees.
pub fn oklch(color: Vec4f) -> [f64; 3] {
    let rgb = [color.x, color.y, color.z].map(|c| srgb_to_linear((c as f64).clamp(0.0, 1.0)));
    oklab_to_oklch(linear_to_oklab(rgb))
}

/// How far outside 0..1 a linear channel may sit and still count as inside
/// sRGB: the OKLab round trip is good to about 1e-9, white itself included.
const GAMUT_SLACK: f64 = 1e-6;

/// An OKLCH colour back to sRGB, lightness clamped to 0..1. Outside the
/// gamut the chroma is searched down, at the same lightness and hue, to the
/// most sRGB can show; a grey of any lightness in 0..1 is inside, so the
/// search always has somewhere to land.
pub fn from_oklch(lch: [f64; 3], alpha: f32) -> Vec4f {
    let [l, c, h] = lch;
    let l = if l.is_finite() { l.clamp(0.0, 1.0) } else { 0.0 };
    let c = if c.is_finite() { c.max(0.0) } else { 0.0 };
    let linear = |chroma: f64| oklab_to_linear(oklch_to_oklab([l, chroma, h]));
    let inside = |rgb: [f64; 3]| rgb.iter().all(|v| (-GAMUT_SLACK..=1.0 + GAMUT_SLACK).contains(v));
    let mut rgb = linear(c);
    if !inside(rgb) {
        let (mut low, mut high) = (0.0, c);
        for _ in 0..24 {
            let middle = (low + high) * 0.5;
            if inside(linear(middle)) {
                low = middle;
            } else {
                high = middle;
            }
        }
        rgb = linear(low);
    }
    let [r, g, b] = rgb.map(|v| linear_to_srgb(v.clamp(0.0, 1.0)) as f32);
    Vec4f { x: r, y: g, z: b, w: alpha }
}

/// `#rrggbbaa`: the colour word of the palette files. Packed by
/// [`to_packed`], the one packer every writer of a palette colour goes
/// through, which clamps each channel to 0..1 and rounds it to the nearest
/// byte. A colour a hair under its byte, as a picker holding it as hue,
/// saturation and value gives it back, is written as that byte and not the
/// one below.
pub fn color_hex(color: Vec4f) -> String {
    format!("#{:08x}", to_packed(color))
}

/// `#rrggbbaa`, or `#rrggbb` as opaque, each byte read back by
/// [`from_packed`], so a colour written by [`color_hex`] reads back to the
/// bit.
pub fn parse_color(word: &str) -> Option<Vec4f> {
    let hex = word.strip_prefix('#')?;
    if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let packed = match hex.len() {
        8 => u32::from_str_radix(hex, 16).ok()?,
        6 => (u32::from_str_radix(hex, 16).ok()? << 8) | 0xff,
        _ => return None,
    };
    Some(from_packed(packed))
}

/// Four colours from the next four words; `None` unless all four read.
fn parse_palette<'a>(mut words: impl Iterator<Item = &'a str>) -> Option<FxPalette> {
    let mut colors = [Vec4f::default(); 4];
    for color in colors.iter_mut() {
        *color = words.next().and_then(parse_color)?;
    }
    Some(FxPalette(colors))
}

// ---------------------------------------------------------------------------
// the panels' rules (donor fx_palette_ui)
// ---------------------------------------------------------------------------

/// A colour as a swatch takes and gives it (`FabColorPick::set_rgba`):
/// `[r, g, b, a]`, sRGB, 0..1.
pub fn to_rgba(color: Vec4f) -> [f32; 4] {
    [color.x, color.y, color.z, color.w]
}

pub fn from_rgba(rgba: [f32; 4]) -> Vec4f {
    let [x, y, z, w] = rgba;
    Vec4f { x, y, z, w }
}

/// A colour packed `0xRRGGBBAA` as the theme builder carries it, each
/// channel clamped to 0..1 and rounded to the nearest byte, as the palette
/// files write it. `Vec4f::to_u32` truncates, which would read a colour
/// back a byte darker than it went in.
pub fn to_packed(color: Vec4f) -> u32 {
    Rgba::from_f32(to_rgba(color)).to_u32()
}

/// The other way, each byte over 255: the reading `fx_colors` gives a
/// colour in a file, so a suggestion's colour and the same colour read back
/// from `show-palette.txt` are equal to the bit.
pub fn from_packed(packed: u32) -> Vec4f {
    from_rgba(Rgba::from_u32(packed).to_f32())
}

/// A colour made opaque, as every palette colour is.
pub fn opaque(color: Vec4f) -> Vec4f {
    Vec4f { w: 1.0, ..color }
}

/// Two colours are the same colour when a palette file would write them
/// the same: to the byte, which is also as near as a picker holds one.
pub fn same_color(a: Vec4f, b: Vec4f) -> bool {
    to_packed(a) == to_packed(b)
}

/// Two palettes are the same palette when their four colours are.
pub fn same_palette(a: &FxPalette, b: &FxPalette) -> bool {
    a.0.iter().zip(b.0.iter()).all(|(a, b)| same_color(*a, *b))
}

/// A palette as a chip of a row of palettes, top band first: the three
/// colours an effect draws with, then the ground at the foot, under them,
/// which is the order the builder shows its own suggestions in (primary,
/// secondary, tertiary, background) and the order the swatches stand in on
/// screen.
pub fn chip_of(palette: &FxPalette) -> [Vec4f; 4] {
    let [ground, a, b, c] = palette.0;
    [a, b, c, ground]
}

/// The palette a chip shows, the other way round from [`chip_of`].
pub fn palette_of_chip(chip: [Vec4f; 4]) -> FxPalette {
    let [a, b, c, ground] = chip;
    FxPalette([ground, a, b, c])
}

/// The colours a hand edit of a channel lies over: the picked palette
/// under PICKED, the document's own everywhere else. A PICKED channel with
/// nothing picked draws the document's own, and so edits over them.
pub fn underneath(document: [Vec4f; 4], palette: &ChannelPalette) -> [Vec4f; 4] {
    match (palette.source, &palette.picked) {
        (ChannelSource::Picked, Some(picked)) => picked.0,
        _ => document,
    }
}

/// A channel's colour `index` (ground, a, b, c) set by hand to `color`,
/// made opaque. A colour set back to the one underneath is no tweak at
/// all, so a picker opened and closed without a change leaves nothing
/// behind for RESET to clear. True when the palette changed; an index past
/// 3 changes nothing.
pub fn edit_color(palette: &mut ChannelPalette, document: [Vec4f; 4], index: usize, color: Vec4f) -> bool {
    let Some(under) = underneath(document, palette).get(index).copied() else { return false };
    let color = opaque(color);
    let tweak = (!same_color(color, under)).then_some(color);
    let slot = &mut palette.tweak[index];
    let changed = match (*slot, tweak) {
        (Some(was), Some(now)) => !same_color(was, now),
        (None, None) => false,
        _ => true,
    };
    *slot = tweak;
    changed
}

/// A channel's SOURCE switched to `source`, `drawn` being the colours the
/// switch freezes ([`freezes_under`]): what the effect draws with at that
/// moment, or while the show palette lies over the channels what it would
/// draw if the show let go. The first switch to PICKED, while nothing is
/// picked, takes `drawn` as the picked palette: PICKED freezes the
/// channel's colours. A tweak that differs from them is one they were not
/// showing (a tweak under TEXTURE or SHOW), and kept over the frozen
/// colours it would move them, so it is let go; a tweak they were showing
/// is kept, and changes nothing. With no colours drawn yet the switch is
/// made and nothing is picked. A palette frozen so was chosen from no row,
/// and keeps no record of what one grew from (`ChannelPalette::grown`).
/// True when the palette changed.
pub fn choose_source(palette: &mut ChannelPalette, source: ChannelSource, drawn: Option<[Vec4f; 4]>) -> bool {
    if palette.source == source {
        return false;
    }
    if source == ChannelSource::Picked && palette.picked.is_none() {
        if let Some(drawn) = drawn {
            palette.picked = Some(FxPalette(drawn.map(opaque)));
            palette.grown = None;
            for (tweak, color) in palette.tweak.iter_mut().zip(drawn) {
                if tweak.is_some_and(|tweak| !same_color(tweak, color)) {
                    *tweak = None;
                }
            }
        }
    }
    palette.source = source;
    true
}

/// RESET: every hand edit of a channel cleared. True when there was one.
pub fn reset_tweaks(palette: &mut ChannelPalette) -> bool {
    let had = tweaked(palette);
    palette.tweak = [None; 4];
    had
}

/// Whether a hand has changed one of a channel's colours.
pub fn tweaked(palette: &ChannelPalette) -> bool {
    palette.tweak.iter().any(Option::is_some)
}

/// Whether RESET shows, on a deck's band and in the chooser alike: while a
/// hand has changed one of the channel's colours AND the tweaks are drawn,
/// which is under OWN and PICKED while the show palette does not lie over
/// the channels ([`swatches_editable`]). Under TEXTURE or SHOW, or under the
/// show, a tweak changes nothing on screen, so a RESET there would clear
/// what cannot be seen: the tweaks are kept, not cleared, and RESET comes
/// back with them.
pub fn reset_shows(palette: &ChannelPalette, show_over_channels: bool) -> bool {
    tweaked(palette) && swatches_editable(palette.source, show_over_channels)
}

/// The most OKLCH lightness a suggestion's ground may have. The grounds the
/// effect library declares (`color_bg` in resources/effects, 278
/// documents) sit at a median of 0.12 and nine in ten at or under 0.17;
/// what stands over that is the few light paper grounds of the poster
/// documents, a style of their own, and a handful of deep violets.
pub const GROUND_LIGHTNESS_MAX: f64 = 0.17;

/// The most OKLCH chroma a suggestion's ground may have: the same
/// library's grounds sit at a median of 0.019 and nine in ten at or under
/// 0.034, a tint and no more.
pub const GROUND_CHROMA_MAX: f64 = 0.035;

/// A suggestion's ground grown from the builder's page colour `page`: the
/// page colour's hue, its lightness and chroma brought down to at most
/// what the effect library's grounds have ([`GROUND_LIGHTNESS_MAX`],
/// [`GROUND_CHROMA_MAX`]), and never lighter than the darkest of the
/// suggestion's three `accents`, so the ground is dark, faintly tinted and
/// under every colour drawn on it. A page colour already that dark keeps
/// its own lightness and chroma, and a grey stays grey. Opaque.
pub fn suggestion_ground(page: Vec4f, accents: [Vec4f; 3]) -> Vec4f {
    // How far the aim steps down when the byte it rounds to stands too
    // light: finer than the lightness between any two bytes near black.
    const AIM_STEP: f64 = 0.002;
    let [lightness, chroma, hue] = oklch(page);
    let darkest = accents.iter().map(|accent| oklch(*accent)[0]).fold(f64::INFINITY, f64::min);
    let ceiling = GROUND_LIGHTNESS_MAX.min(darkest);
    let chroma = chroma.min(GROUND_CHROMA_MAX);
    // Through a byte, as a palette file writes it. Near black one byte
    // moves the lightness by several steps of the aim, so a ground aimed at
    // the ceiling can round over it: the aim steps down until the byte it
    // comes to stands under the ceiling, every candidate checked. Black
    // stands under any ceiling, and is where the steps end.
    let mut aim = lightness.min(ceiling);
    while aim > 0.0 {
        let ground = from_packed(to_packed(from_oklch([aim, chroma, hue], 1.0)));
        if oklch(ground)[0] <= ceiling {
            return ground;
        }
        aim -= AIM_STEP;
    }
    from_packed(0x0000_00ff)
}

/// A ground a palette brought with it, held to both bounds a suggestion's
/// ground keeps: kept as it is, to the byte, where it is no lighter than
/// [`GROUND_LIGHTNESS_MAX`] and than the darkest of the three `accents`,
/// and no more coloured than [`GROUND_CHROMA_MAX`]; otherwise brought
/// under them as [`suggestion_ground`] brings a page colour, its hue kept.
/// A curated combination's darkest colour is its ground, and a light one,
/// or one over a dark seed, would flood the backdrop or stand over a colour
/// drawn on it; a dark but saturated one, a deep violet or a wine, would
/// colour the whole backdrop where the library's grounds are a tint and no
/// more. Opaque.
pub fn bounded_ground(ground: Vec4f, accents: [Vec4f; 3]) -> Vec4f {
    let darkest = accents.iter().map(|accent| oklch(*accent)[0]).fold(f64::INFINITY, f64::min);
    let [lightness, chroma, _] = oklch(ground);
    if lightness <= GROUND_LIGHTNESS_MAX.min(darkest) && chroma <= GROUND_CHROMA_MAX {
        opaque(ground)
    } else {
        suggestion_ground(ground, accents)
    }
}

/// The seed as the primary every palette grown from it stands on: the
/// operator chooses the primary by choosing the seed. Opaque, and the byte
/// a palette file writes, so a row's primaries and the seed read back from
/// `show-palette.txt` are equal to the bit.
pub fn seed_primary(seed: Vec4f) -> Vec4f {
    from_packed(to_packed(seed) | 0xff)
}

/// Under this OKLCH lightness a seed is too dark to grow the other three
/// colours from: the builder's palettes round a seed this dark come out
/// dark and dull all through (measured over hues round the circle, their
/// secondaries and tertiaries averaged a lightness under 0.35 and little
/// chroma at 0.15 and 0.2).
pub const GROW_LIGHTNESS_MIN: f64 = 0.25;

/// Over this OKLCH lightness a seed is too light to grow from: the palest
/// tints and the near whites, whose combinations come out as near whites
/// (their secondaries and tertiaries averaged a chroma of 0.014 to 0.034
/// at 0.93) and whose suggestions are pastels that hardly differ. A strong
/// light colour, a gold or a lime, stands under it and grows from itself.
pub const GROW_LIGHTNESS_MAX: f64 = 0.92;

/// The OKLCH lightness a colour that stands in for the seed is brought to
/// ([`stand_in`]): the middle of the scale, where what grows from it
/// spreads widest. Combinations are laid round the colour they grow from
/// by its hue, saturation and lightness steps, so one grown from a light
/// colour comes out lighter still: measured over twelve hues round the
/// circle, stand-ins at 0.45 to 0.5 gave the combinations' secondaries and
/// tertiaries a mean chroma of 0.11 and no hue under 0.08, at 0.65 some
/// hues fell to 0.06, and a pale teal, salmon or mint at 0.8 to 0.9, as a
/// target draws one, gave near whites of 0.03.
pub const STAND_IN_LIGHTNESS: f64 = 0.5;

/// The least OKLCH chroma a stand-in is brought to: a clear colour, so
/// what grows from it is coloured (at 0.10 the combinations of some hues
/// fell to 0.05, at 0.16 none under 0.08). A colour more colourful keeps
/// its own.
pub const STAND_IN_CHROMA: f64 = 0.16;

/// How many hues the wheel spreads, evenly round it, when neither the seed
/// nor the colours the target draws with have a hue to grow from.
pub const WHEEL_HUES: usize = 6;

/// Where on the wheel the spread starts when the seed has no hue of its
/// own: an orange red.
const WHEEL_START: f64 = 30.0;

/// The OKLCH lightness and chroma of the wheel's hues: a middle lightness
/// and a clear colour, six hues taking turns in the rows.
const WHEEL_LIGHTNESS: f64 = 0.65;
const WHEEL_CHROMA: f64 = 0.15;

/// A colour as a palette file writes it: opaque and at its own byte, so
/// what grows from it is the same whether it came from a swatch a hair off
/// its byte or from the file.
fn at_byte(color: Vec4f) -> Vec4f {
    from_packed(to_packed(color) | 0xff)
}

/// Whether the rows can grow the other three colours from `color` itself:
/// it has a hue (its chroma is at least the model's grey bound,
/// [`GREY_CHROMA`]) and is neither too dark nor too light
/// ([`GROW_LIGHTNESS_MIN`], [`GROW_LIGHTNESS_MAX`]).
pub fn grows_from_itself(color: Vec4f) -> bool {
    let [lightness, chroma, _] = oklch(color);
    chroma >= GREY_CHROMA && (GROW_LIGHTNESS_MIN..=GROW_LIGHTNESS_MAX).contains(&lightness)
}

/// A colour with a hue brought to where the rows grow well from it, to
/// stand in for a seed that cannot grow them itself: its hue kept, at the
/// middle lightness [`STAND_IN_LIGHTNESS`] and at least the chroma
/// [`STAND_IN_CHROMA`], at its byte, as far as the screen's colours reach
/// there (a cyan reaches about 0.09). A pale colour or a deep one stands
/// in as the clear colour of its hue.
pub fn stand_in(color: Vec4f) -> Vec4f {
    let [_, chroma, hue] = oklch(color);
    at_byte(from_oklch([STAND_IN_LIGHTNESS, chroma.max(STAND_IN_CHROMA), hue], 1.0))
}

/// WHAT THE ROWS GROW FROM, for a seed and the colours the target draws
/// with now (`draws`, ground, a, b, c): `None` where the seed
/// [`grows_from_itself`], and the rows grow from it as they always have.
/// Otherwise the most colourful of the target's secondary and tertiary,
/// the secondary where the two are as colourful, when it has a hue (its
/// chroma at least [`GREY_CHROMA`]), as it stands in for the seed
/// ([`stand_in`]); and when neither has a hue either, or there is no
/// target to ask, the wheel. Worked out as a seed is set; kept with the
/// show's seed and with a channel's pick ([`GrownFrom`]), since a pick
/// changes the colours it was worked out from.
pub fn grown_from(seed: Vec4f, draws: Option<[Vec4f; 4]>) -> Option<GrownFrom> {
    if grows_from_itself(at_byte(seed)) {
        return None;
    }
    let mut best: Option<(f64, Vec4f)> = None;
    for color in draws.map(|draws| [draws[2], draws[3]]).into_iter().flatten().map(at_byte) {
        let chroma = oklch(color)[1];
        if chroma >= GREY_CHROMA && best.map_or(true, |(most, _)| chroma > most) {
            best = Some((chroma, color));
        }
    }
    Some(best.map_or(GrownFrom::Wheel, |(_, color)| GrownFrom::Color(stand_in(color))))
}

/// THE COLOURS THE ROWS GROW FROM. The seed stays the primary of every
/// palette SUGGESTIONS and COMBINATIONS offer, to the byte; these are what
/// the other three colours grow from, for the seed and what [`grown_from`]
/// said they grow from where it cannot grow them itself.
///
/// - A seed that [`grows_from_itself`]: the seed, and nothing else, as
///   the rows have always grown, whatever `grown` says.
/// - Grown from a colour the target drew with: that colour as it stands in
///   for the seed.
/// - Grown from the wheel, or with nothing said: [`WHEEL_HUES`] hues
///   spread evenly round the wheel at a middle lightness and a clear
///   chroma, starting from the seed's own hue where it has one, so the
///   rows offer palettes of every hue and each differs clearly from the
///   next.
///
/// Every colour at its byte, so the same seed and the same record give the
/// same rows wherever they are asked for.
pub fn growth_of(seed: Vec4f, grown: Option<GrownFrom>) -> Vec<Vec4f> {
    let seed = at_byte(seed);
    if grows_from_itself(seed) {
        return vec![seed];
    }
    if let Some(GrownFrom::Color(color)) = grown {
        return vec![at_byte(color)];
    }
    let [_, chroma, hue] = oklch(seed);
    let start = if chroma >= GREY_CHROMA { hue } else { WHEEL_START };
    (0..WHEEL_HUES)
        .map(|at| {
            let hue = start + 360.0 * at as f64 / WHEEL_HUES as f64;
            at_byte(from_oklch([WHEEL_LIGHTNESS, WHEEL_CHROMA, hue.rem_euclid(360.0)], 1.0))
        })
        .collect()
}

/// The colours the rows grow from for a seed set now against the colours
/// the target draws with now ([`growth_of`] of [`grown_from`]).
pub fn growth_colors(seed: Vec4f, draws: Option<[Vec4f; 4]>) -> Vec<Vec4f> {
    growth_of(seed, grown_from(seed, draws))
}

/// Whether a channel's four swatches take a hand edit. Only OWN and PICKED
/// draw with the tweaks (`fx_colors::resolve`): TEXTURE draws the picture's
/// colours untweaked, SHOW the show's, and while the show palette lies over
/// the channels every source draws the show's. There an edit would change
/// nothing on screen, so the swatches show the drawn colours and take none.
pub fn swatches_editable(source: ChannelSource, show_over_channels: bool) -> bool {
    channel_takes_a_hand(show_over_channels) && matches!(source, ChannelSource::Own | ChannelSource::Picked)
}

/// Whether a channel's palette takes a palette chosen for it, a hand edit
/// of its colours or RESET. Never while the show palette lies over the
/// channels. There every channel draws the show's colours whatever its
/// own say, so a change to them would change nothing on screen, and some
/// would lose what cannot be seen: a pick lets the hand tweaks go. The
/// strips and the chooser show the channel as it stands and take none of
/// those until the show is taken off the channels. The swatches ask
/// [`swatches_editable`], which asks the source as well.
///
/// SOURCE is not among them: it takes a hand under the show too, so the
/// operator can set ahead what a channel goes to when the show lets go.
/// The picture does not change meanwhile, since the show lies over
/// whatever source is set, and a first switch to PICKED there freezes the
/// channel's own colours ([`freezes_under`]).
pub fn channel_takes_a_hand(show_over_channels: bool) -> bool {
    !show_over_channels
}

/// The show palette as it would stand with the channels let go: the same
/// show with OVER CHANNELS off. What a channel resolves against it is what
/// it would draw if the show let go at that instant.
pub fn channels_let_go(show: &ShowPalette) -> ShowPalette {
    let mut free = show.clone();
    free.over_channels = false;
    free
}

/// What a first switch to PICKED freezes ([`choose_source`]'s `drawn`):
/// what the channel draws with at that moment (`drawn`), and while the
/// show palette lies over the channels what it would draw if the show let
/// go at that instant instead (`underneath`: its document's colours with
/// its tweaks, or its picture's), never the show's colours laid over it.
pub fn freezes_under(show_over_channels: bool, drawn: Option<[Vec4f; 4]>, underneath: Option<[Vec4f; 4]>) -> Option<[Vec4f; 4]> {
    if show_over_channels {
        underneath
    } else {
        drawn
    }
}

/// The chip of a row outlined as the palette in force: the one equal to
/// `chosen`, to the byte. Every row of palettes outlines by this, the
/// chooser's four and the show palette band's suggestions alike; the
/// chooser's SAVED row outlines the colours drawn now the same way first
/// (`palette_chooser::saved_in_force`).
pub fn chosen_in(row: &[FxPalette], chosen: Option<&FxPalette>) -> Option<usize> {
    let chosen = chosen?;
    row.iter().position(|offered| same_palette(offered, chosen))
}

/// The show palette as its band's four swatches and the chooser opened
/// for it both show it, and the palette their rows outline: the palette
/// as set (`ShowPalette::colors`), a pick's target while it fades and
/// what a followed source reports while the show follows one. One rule
/// for the two panels, so while the chooser is open they show one state.
pub fn show_in_force(show: &ShowPalette) -> FxPalette {
    show.colors
}

/// The show panel's three knobs. A knob turns 0..1, and each maps that
/// straight onto its value's range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteKnob {
    Saturation,
    Lightness,
    Fade,
}

impl PaletteKnob {
    pub const ALL: [PaletteKnob; 3] = [PaletteKnob::Saturation, PaletteKnob::Lightness, PaletteKnob::Fade];

    /// The word over the knob.
    pub fn label(self) -> &'static str {
        match self {
            PaletteKnob::Saturation => "SATURATION",
            PaletteKnob::Lightness => "LIGHTNESS",
            PaletteKnob::Fade => "FADE",
        }
    }

    /// The value at the knob's two ends: the ranges the show keeps
    /// saturation and lightness in, and eight seconds of fade.
    pub fn range(self) -> (f32, f32) {
        match self {
            PaletteKnob::Saturation => (0.0, 2.0),
            PaletteKnob::Lightness => (-0.5, 0.5),
            PaletteKnob::Fade => (0.0, 8.0),
        }
    }

    /// The value as a new show has it, where a double click takes the knob:
    /// saturation and lightness as written, and the default fade. Its knob
    /// position is the `default:` the panel gives the knob.
    pub fn neutral(self) -> f32 {
        match self {
            PaletteKnob::Saturation => 1.0,
            PaletteKnob::Lightness => 0.0,
            PaletteKnob::Fade => 2.0,
        }
    }

    /// The value at a knob position. A position past either end is that
    /// end, and one that is no number is the neutral value.
    pub fn value_at(self, knob: f64) -> f32 {
        if !knob.is_finite() {
            return self.neutral();
        }
        let (low, high) = self.range();
        (low as f64 + (high - low) as f64 * knob.clamp(0.0, 1.0)) as f32
    }

    /// The knob position for a value. A value past the range stands the
    /// knob at that end: a fade set longer over the remote surface still
    /// reads its own seconds in [`PaletteKnob::readout`].
    pub fn knob_at(self, value: f32) -> f64 {
        let value = if value.is_finite() { value } else { self.neutral() };
        let (low, high) = self.range();
        ((value as f64 - low as f64) / (high - low) as f64).clamp(0.0, 1.0)
    }

    /// What the knob reads under it: `1.00` for saturation, `+0.10` or
    /// `-0.25` for lightness with nought unsigned, `2.0 s` for the fade.
    pub fn readout(self, value: f32) -> String {
        let value = if value.is_finite() { value } else { self.neutral() };
        match self {
            PaletteKnob::Saturation => format!("{value:.2}"),
            PaletteKnob::Lightness if (value * 100.0).round() == 0.0 => "0.00".to_string(),
            PaletteKnob::Lightness => format!("{value:+.2}"),
            PaletteKnob::Fade => format!("{value:.1} s"),
        }
    }

    /// The show's value for this knob.
    pub fn read(self, show: &ShowPalette) -> f32 {
        match self {
            PaletteKnob::Saturation => show.saturation,
            PaletteKnob::Lightness => show.lightness,
            PaletteKnob::Fade => show.fade_seconds,
        }
    }

    /// Writes a value into the show, held where `show-palette.txt` holds it
    /// when read: saturation and lightness inside their ranges, the fade no
    /// less than nought. A value that is no number writes the neutral one.
    pub fn write(self, show: &mut ShowPalette, value: f32) {
        let value = if value.is_finite() { value } else { self.neutral() };
        let (low, high) = self.range();
        match self {
            PaletteKnob::Saturation => show.saturation = value.clamp(low, high),
            PaletteKnob::Lightness => show.lightness = value.clamp(low, high),
            PaletteKnob::Fade => show.fade_seconds = value.max(0.0),
        }
    }
}


// ---------------------------------------------------------------------------
// what the rows grow from the seed
// ---------------------------------------------------------------------------

/// The three lightness and chroma moods each harmony is grown in: as the
/// colour it grows from stands, deeper, and brighter.
const MOODS: [(f64, f64); 3] = [(1.0, 1.0), (0.78, 1.15), (1.25, 0.8)];

/// The lightness a mood takes a colour to: a deeper mood scales it down, a
/// brighter one moves it a share of the way to the top of the grow range.
fn mood_lightness(lightness: f64, scale: f64) -> f64 {
    if scale <= 1.0 {
        lightness * scale
    } else {
        lightness + (GROW_LIGHTNESS_MAX - lightness) * (scale - 1.0) * 1.6
    }
}

/// One palette grown from `from` in `harmony` and a mood, laid on the seed
/// as its primary: the secondary and tertiary stand at the harmony's hue
/// offsets (the widget library's harmonies, `theme_tokens::Harmony`) round
/// `from`'s hue, and a single-hue harmony steps them lighter and darker
/// instead; the ground is a dark tint of `from`'s hue held to the bounds a
/// ground keeps ([`suggestion_ground`]).
pub fn grown_palette(seed: Vec4f, from: Vec4f, harmony: Harmony, mood: (f64, f64)) -> FxPalette {
    let primary = seed_primary(seed);
    let [lightness, chroma, hue] = oklch(from);
    let lightness = mood_lightness(lightness, mood.0).clamp(GROW_LIGHTNESS_MIN, GROW_LIGHTNESS_MAX);
    let chroma = chroma * mood.1;
    let (second, third) = harmony.offsets();
    let at = |offset: f64, step: f64| {
        let lightness = (lightness + step).clamp(GROW_LIGHTNESS_MIN, GROW_LIGHTNESS_MAX);
        from_packed(to_packed(from_oklch([lightness, chroma, (hue + offset).rem_euclid(360.0)], 1.0)) | 0xff)
    };
    let (b, c) = match harmony {
        Harmony::Single => (at(0.0, 0.18), at(0.0, -0.18)),
        _ => (at(second, 0.0), at(third, 0.0)),
    };
    let page = from_oklch([0.12, GROUND_CHROMA_MAX, hue], 1.0);
    let ground = suggestion_ground(page, [primary, b, c]);
    FxPalette([ground, primary, b, c])
}

/// THE SUGGESTIONS for a seed, grown from `grow` ([`growth_colors`]):
/// every harmony in every mood round each colour, every one on the seed as
/// its primary. From several colours their lists are taken in turn, the
/// first of each, then the second of each, so neighbouring chips come from
/// different hues. Two that come out the same palette are offered once.
pub fn suggestions_grown(seed: Vec4f, grow: &[Vec4f]) -> Vec<FxPalette> {
    let lists: Vec<Vec<FxPalette>> = grow
        .iter()
        .map(|from| {
            let mut list = Vec::with_capacity(Harmony::ALL.len() * MOODS.len());
            // Every harmony plain first, then the moods round them, so the
            // first chips are different ideas rather than one idea in three
            // moods.
            for mood in MOODS {
                for harmony in Harmony::ALL {
                    list.push(grown_palette(seed, *from, harmony, mood));
                }
            }
            list
        })
        .collect();
    let most = lists.iter().map(Vec::len).max().unwrap_or(0);
    let mut offered: Vec<FxPalette> = Vec::new();
    for round in 0..most {
        for palette in lists.iter().filter_map(|list| list.get(round)) {
            if offered.len() < most && !offered.iter().any(|kept| same_palette(kept, palette)) {
                offered.push(*palette);
            }
        }
    }
    offered
}

/// The suggestions for a seed and the colours the target draws with now.
pub fn suggestions_for(seed: Vec4f, draws: Option<[Vec4f; 4]>) -> Vec<FxPalette> {
    suggestions_grown(seed, &growth_colors(seed, draws))
}

// ---------------------------------------------------------------------------
// the saved palettes file (donor palette_store)
// ---------------------------------------------------------------------------

/// A line the palettes file keeps as a note: blank, a bare `#`, or opening
/// `# ` or `//`.
fn is_note(line: &str) -> bool {
    let line = line.trim();
    line.is_empty() || line == "#" || line.starts_with("# ") || line.starts_with("//")
}

/// A colour as the file writes it: three, six or eight hex digits, with or
/// without a leading `#`, packed `0xRRGGBBAA`, opaque.
fn parse_hex_color(word: &str) -> Option<u32> {
    let hex = word.strip_prefix('#').unwrap_or(word);
    if hex.is_empty() || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let packed = match hex.len() {
        3 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
            (r * 0x11) << 24 | (g * 0x11) << 16 | (b * 0x11) << 8
        }
        6 => u32::from_str_radix(hex, 16).ok()? << 8,
        8 => u32::from_str_radix(hex, 16).ok()? & 0xffff_ff00,
        _ => return None,
    };
    Some(packed | 0xff)
}

/// The scheme on one line: two to four colours, separated by spaces,
/// tabs, commas or semicolons; `None` for a note or anything else.
pub fn parse_scheme(line: &str) -> Option<Vec<u32>> {
    if is_note(line) {
        return None;
    }
    let colors: Option<Vec<u32>> =
        line.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|w| !w.is_empty()).map(parse_hex_color).collect();
    colors.filter(|colors| (2..=4).contains(&colors.len()))
}

/// A palette as a scheme line: primary, secondary, tertiary, ground.
pub fn scheme_line(palette: &FxPalette) -> String {
    let [ground, a, b, c] = palette.0;
    [a, b, c, ground].iter().map(|color| format!("#{:06x}", to_packed(*color) >> 8)).collect::<Vec<_>>().join(" ")
}

/// The palettes a file of schemes holds: its schemes of four, in the order
/// written (primary, secondary, tertiary, ground). Shorter schemes are
/// left to the theme builder that reads the same file.
pub fn saved_palettes(text: &str) -> Vec<FxPalette> {
    text.lines()
        .filter_map(parse_scheme)
        .filter_map(|scheme| match scheme[..] {
            [a, b, c, ground] => Some(FxPalette([ground, a, b, c].map(from_packed))),
            _ => None,
        })
        .collect()
}

/// `text` with `palette` added as a line at its end, every line already
/// there kept byte for byte; `None` when it is saved already.
pub fn with_saved(text: &str, palette: &FxPalette) -> Option<String> {
    if saved_palettes(text).iter().any(|saved| same_palette(saved, palette)) {
        return None;
    }
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&scheme_line(palette));
    out.push('\n');
    Some(out)
}

/// `text` without the lines that save `palette`; `None` when none does.
pub fn without_saved(text: &str, palette: &FxPalette) -> Option<String> {
    let mut removed = false;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let same = parse_scheme(line).is_some_and(|scheme| match scheme[..] {
            [a, b, c, ground] => same_palette(&FxPalette([ground, a, b, c].map(from_packed)), palette),
            _ => false,
        });
        if same {
            removed = true;
        } else {
            out.push_str(line);
        }
    }
    removed.then_some(out)
}

/// The four colours a document's text declares (`color_bg: #x...` and
/// its siblings), the ones it leaves out at the document default; `None`
/// when it declares none. A plain reading of the text, for listing the
/// library's own palettes without loading every document.
pub fn declared_palette(source: &str) -> Option<FxPalette> {
    let mut colors = FxPalette::DOCUMENT_DEFAULT.0;
    let mut any = false;
    for (index, key) in ["color_bg", "color_a", "color_b", "color_c"].iter().enumerate() {
        let Some(at) = source.find(&format!("{key}:")) else { continue };
        let rest = source[at + key.len() + 1..].trim_start();
        let Some(hex) = rest.strip_prefix("#x") else { continue };
        let digits: String = hex.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        let packed = match digits.len() {
            6 => u32::from_str_radix(&digits, 16).ok().map(|v| v << 8 | 0xff),
            8 => u32::from_str_radix(&digits, 16).ok(),
            _ => None,
        };
        if let Some(packed) = packed {
            colors[index] = from_packed(packed | 0xff);
            any = true;
        }
    }
    any.then_some(FxPalette(colors))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(packed: u32) -> Vec4f {
        parse_color(&format!("#{packed:08x}")).unwrap()
    }

    fn flat(color: u32) -> FxPalette {
        FxPalette([rgb(color); 4])
    }

    fn close(a: Vec4f, b: Vec4f, tolerance: f32) -> bool {
        (a.x - b.x).abs() <= tolerance
            && (a.y - b.y).abs() <= tolerance
            && (a.z - b.z).abs() <= tolerance
            && (a.w - b.w).abs() <= tolerance
    }

    fn close_palette(a: &FxPalette, b: &FxPalette, tolerance: f32) -> bool {
        a.0.iter().zip(b.0.iter()).all(|(a, b)| close(*a, *b, tolerance))
    }

    fn lightness(color: Vec4f) -> f64 {
        oklch(color)[0]
    }

    fn hue_gap(a: f64, b: f64) -> f64 {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d)
    }

    fn is_grey(color: Vec4f) -> bool {
        (color.x - color.y).abs() < 1e-3 && (color.y - color.z).abs() < 1e-3
    }

    /// A picture 100 pixels wide made of runs of one colour each.
    fn picture(runs: &[(u32, usize)]) -> (Vec<u32>, usize, usize) {
        let pixels: Vec<u32> =
            runs.iter().flat_map(|&(pixel, count)| std::iter::repeat(pixel).take(count)).collect();
        let height = pixels.len() / 100;
        (pixels, 100, height)
    }

    fn channel_mean(pixel: u32) -> Vec4f {
        let mut sum = ColorSum::default();
        sum.add((pixel >> 16) & 0xff, (pixel >> 8) & 0xff, pixel & 0xff);
        sum.mean()
    }

    const RED: u32 = 0xffe0_3020; // hue 5 degrees, bucket 0
    const ORANGE_RED: u32 = 0xffe0_7020; // hue 25 degrees, bucket 1
    const CRIMSON: u32 = 0xffe0_2038; // hue 352 degrees, bucket 23
    const BLUE: u32 = 0xff20_20e0; // hue 240 degrees, bucket 16
    const PURE_BLUE: u32 = 0xff00_00ff; // luma 18, brightest channel 255
    const DARK: u32 = 0xff08_0810;
    const BLACK: u32 = 0xff00_0000;

    #[test]
    fn mix_ends_are_exact_and_the_middle_keeps_its_colour() {
        let red = flat(0xff0000ff);
        let green = flat(0x00ff00ff);
        assert_eq!(mix(&red, &green, 0.0), red);
        assert_eq!(mix(&red, &green, 1.0), green);
        let middle = mix(&red, &green, 0.5).0[1];
        let [_, chroma, hue] = oklch(middle);
        // Halfway in sRGB is a muddy olive; halfway in OKLCH is a yellow as
        // vivid as the ends, between their hues.
        assert!(chroma > 0.1, "middle chroma {chroma}");
        assert!(hue > oklch(red.0[0])[2] && hue < oklch(green.0[0])[2], "middle hue {hue}");
        assert!(!is_grey(middle));
        // Alpha moves linearly.
        let clear = flat(0xff000000);
        assert!((mix(&clear, &red, 0.5).0[0].w - 0.5).abs() < 1e-6);
        // Blue to red takes the short way round, through purple, not green.
        let blue = flat(0x0000ffff);
        let hue = oklch(mix(&blue, &red, 0.5).0[0])[2];
        assert!(!(40.0..250.0).contains(&hue), "blue to red went the long way: {hue}");
    }

    #[test]
    fn a_near_grey_mixes_by_the_other_ends_hue() {
        // A grey tinted by a byte: chroma 0.003, but a hue of 106 degrees,
        // which a mix toward blue used to sweep through green and teal.
        let grey = flat(0x80807eff);
        let blue = flat(0x2020e0ff);
        let [grey_l, grey_c, _] = oklch(grey.0[0]);
        let [blue_l, blue_c, blue_h] = oklch(blue.0[0]);
        assert!(grey_c < GREY_CHROMA, "{grey_c}");
        // OKLab's a axis runs from green (below 0) to red.
        let green_red = |color: Vec4f| oklch_to_oklab(oklch(color))[1];
        let greenest_end = green_red(grey.0[0]).min(green_red(blue.0[0]));
        for t in [0.25, 0.5] {
            let middle = mix(&grey, &blue, t).0[0];
            let [l, c, h] = oklch(middle);
            // The grey has no hue to leave from: the way from it to blue is
            // blue's hue all along, paling toward the grey.
            assert!(hue_gap(h, blue_h) < 3.0, "at {t} the hue is {h}, blue's is {blue_h}");
            assert!((grey_l.min(blue_l) - 1e-6..=grey_l.max(blue_l) + 1e-6).contains(&l), "lightness {l} at {t}");
            assert!((grey_c.min(blue_c) - 1e-6..=grey_c.max(blue_c) + 1e-6).contains(&c), "chroma {c} at {t}");
            assert!(green_red(middle) >= greenest_end - 1e-6, "greener than either end at {t}: {middle:?}");
        }
        assert_eq!(mix(&grey, &blue, 0.0), grey);
        assert_eq!(mix(&grey, &blue, 1.0), blue);
        // Two near greys have no hue between them: the mix stays grey.
        let cool = flat(0x7e8080ff);
        let middle = mix(&grey, &cool, 0.5).0[0];
        assert!(oklch(middle)[1] < GREY_CHROMA, "{middle:?}");
        assert!((lightness(middle) - (grey_l + lightness(cool.0[0])) * 0.5).abs() < 1e-6);
    }

    #[test]
    fn graded_neutral_is_the_identity_within_a_byte() {
        let palettes = [
            FxPalette::DOCUMENT_DEFAULT,
            FxPalette([rgb(0xff0000ff), rgb(0x00ff00ff), rgb(0x0000ffff), rgb(0xffff0080)]),
            FxPalette([rgb(0x000000ff), rgb(0xffffffff), rgb(0x808080ff), rgb(0x40f0ffff)]),
        ];
        for palette in palettes {
            let out = graded(&palette, 1.0, 0.0);
            assert!(close_palette(&out, &palette, 1.0 / 255.0), "{palette:?} -> {out:?}");
        }
    }

    #[test]
    fn graded_saturation_zero_is_grey_and_extra_saturation_keeps_the_hue() {
        let palette = FxPalette([rgb(0x05060fff), rgb(0x40f0ffff), rgb(0xff40a0ff), rgb(0x6080a0ff)]);
        let grey = graded(&palette, 0.0, 0.0);
        for (out, color) in grey.0.iter().zip(palette.0) {
            assert!(is_grey(*out), "{out:?}");
            assert!((lightness(*out) - lightness(color)).abs() < 1e-3);
        }
        // Doubling the chroma of vivid colours leaves sRGB; they come back
        // by losing chroma, so the hue is the one they had.
        let vivid = graded(&palette, 2.0, 0.0);
        for (out, color) in vivid.0.iter().zip(palette.0).skip(1) {
            for v in [out.x, out.y, out.z] {
                assert!((0.0..=1.0).contains(&v));
            }
            assert!(hue_gap(oklch(*out)[2], oklch(color)[2]) < 1.0, "{color:?} -> {out:?}");
            assert!(oklch(*out)[1] >= oklch(color)[1] - 1e-3, "chroma fell: {color:?} -> {out:?}");
        }
        // Lightness is a shift in OKLCH lightness.
        let lifted = graded(&palette, 1.0, 0.2);
        let [_, _, _, steel] = palette.0;
        assert!((lightness(lifted.0[3]) - (lightness(steel) + 0.2)).abs() < 1e-3);
    }

    #[test]
    fn dominant4_of_one_hue_steps_its_tones() {
        let (pixels, width, height) = picture(&[(RED, 10000)]);
        let [bg, a, b, c] = dominant4(&pixels, width, height).unwrap().0;
        assert!(close(a, channel_mean(RED), 1e-6));
        assert!(lightness(b) > lightness(a) && lightness(a) > lightness(c));
        assert!(lightness(bg) < lightness(c));
        for tone in [b, c, bg] {
            assert!(hue_gap(oklch(tone)[2], oklch(a)[2]) < 2.0, "{tone:?} left the hue of {a:?}");
        }
    }

    #[test]
    fn dominant4_of_two_far_hues_takes_both_and_the_picture_dark() {
        let (pixels, width, height) = picture(&[(RED, 4500), (BLUE, 4500), (DARK, 1000)]);
        let [bg, a, b, c] = dominant4(&pixels, width, height).unwrap().0;
        assert!(close(a, channel_mean(RED), 1e-6));
        assert!(close(b, channel_mean(BLUE), 1e-6));
        // The third is a lighter step of a, not a third hue.
        assert!(lightness(c) > lightness(a));
        assert!(hue_gap(oklch(c)[2], oklch(a)[2]) < 2.0);
        // A tenth of the picture is dark: bg is that dark, not a step of a.
        assert!(close(bg, channel_mean(DARK), 1e-6));
    }

    #[test]
    fn dominant4_passes_over_a_neighbouring_bucket_for_a_further_hue() {
        // Red spread over two neighbouring buckets and a blue: red, blue, and
        // a tone of red, not three reds.
        let (pixels, width, height) = picture(&[(RED, 4000), (ORANGE_RED, 3000), (BLUE, 2000), (DARK, 1000)]);
        let [_, a, b, c] = dominant4(&pixels, width, height).unwrap().0;
        assert!(close(a, channel_mean(RED), 1e-6));
        assert!(close(b, channel_mean(BLUE), 1e-6));
        assert!(!close(c, channel_mean(ORANGE_RED), 0.02));
        // With no further hue to prefer, the neighbour is taken.
        let (pixels, width, height) = picture(&[(RED, 4000), (ORANGE_RED, 3000), (DARK, 1000)]);
        let [_, a, b, _] = dominant4(&pixels, width, height).unwrap().0;
        assert!(close(a, channel_mean(RED), 1e-6));
        assert!(close(b, channel_mean(ORANGE_RED), 1e-6));
        // A further hue under half the neighbour's weight does not push it out.
        let (pixels, width, height) = picture(&[(RED, 4000), (ORANGE_RED, 3000), (BLUE, 1000), (DARK, 2000)]);
        let [_, a, b, c] = dominant4(&pixels, width, height).unwrap().0;
        assert!(close(a, channel_mean(RED), 1e-6));
        assert!(close(b, channel_mean(ORANGE_RED), 1e-6));
        assert!(close(c, channel_mean(BLUE), 1e-6));
    }

    #[test]
    fn dominant4_does_not_pass_over_a_neighbour_for_another_neighbour() {
        // Reds over buckets 0 (half), 1 (three tenths) and 23 (a fifth).
        // Bucket 23 is as much beside bucket 0 as bucket 1 is, so it is no
        // further hue to make room for, and the heavier neighbour comes
        // first.
        let (pixels, width, height) = picture(&[(RED, 5000), (ORANGE_RED, 3000), (CRIMSON, 2000)]);
        let [_, a, b, c] = dominant4(&pixels, width, height).unwrap().0;
        assert!(close(a, channel_mean(RED), 1e-6));
        assert!(close(b, channel_mean(ORANGE_RED), 1e-6));
        assert!(close(c, channel_mean(CRIMSON), 1e-6));
    }

    #[test]
    fn dominant4_counts_a_deep_blue_as_a_colour_not_as_dark() {
        // Pure blue has a luma of 18: read by luma, a frame lit by one blue
        // wash was all shadow and gave no palette at all.
        let (pixels, width, height) = picture(&[(PURE_BLUE, 10000)]);
        let [_, a, _, _] = dominant4(&pixels, width, height).expect("a blue picture has a palette").0;
        assert!(close(a, channel_mean(PURE_BLUE), 1e-6));
        // Half red, half blue: both are hues, and the ground is dark, not
        // the blue half taken for shadow.
        let (pixels, width, height) = picture(&[(RED, 5000), (PURE_BLUE, 5000)]);
        let [bg, a, b, c] = dominant4(&pixels, width, height).unwrap().0;
        for color in [RED, PURE_BLUE] {
            let mean = channel_mean(color);
            assert!(close(a, mean, 1e-6) || close(b, mean, 1e-6), "{color:08x} is not among {a:?} and {b:?}");
        }
        for color in [a, b, c] {
            assert!(lightness(bg) < lightness(color), "{bg:?} is no ground under {color:?}");
        }
        // A neutral grey is cut where it was: its brightest channel is its luma.
        let (pixels, width, height) = picture(&[(0xff27_2727, 10000)]);
        assert_eq!(dominant4(&pixels, width, height), None);
        let (pixels, width, height) = picture(&[(0xff28_2828, 10000)]);
        assert!(dominant4(&pixels, width, height).is_some());
    }

    #[test]
    fn dominant4_takes_black_with_a_speck_for_no_picture() {
        // The black between two shots with a small white logo: no palette,
        // so the channel keeps the one it had.
        let (pixels, width, height) = picture(&[(BLACK, 9950), (0xffff_ffff, 50)]);
        assert_eq!(dominant4(&pixels, width, height), None);
        // A twentieth of it lit is a picture, its ground the black.
        let (pixels, width, height) = picture(&[(BLACK, 9500), (RED, 500)]);
        let [bg, a, _, _] = dominant4(&pixels, width, height).expect("a red patch on black").0;
        assert!(close(a, channel_mean(RED), 1e-6));
        assert!(close(bg, channel_mean(BLACK), 1e-6));
    }

    #[test]
    fn dominant4_of_dark_grey_and_empty_pictures() {
        let (pixels, width, height) = picture(&[(0xff10_1010, 10000)]);
        assert_eq!(dominant4(&pixels, width, height), None);
        let (pixels, width, height) = picture(&[(0x00e0_3020, 10000)]);
        assert_eq!(dominant4(&pixels, width, height), None, "transparent");
        assert_eq!(dominant4(&[], 0, 0), None);
        assert_eq!(dominant4(&[RED; 50], 100, 1), None, "fewer pixels than one row");
        // Grey has no hue to vote for: honest greys, stepped.
        let (pixels, width, height) = picture(&[(0xff80_8080, 10000)]);
        let [bg, a, b, c] = dominant4(&pixels, width, height).unwrap().0;
        for color in [bg, a, b, c] {
            assert!(is_grey(color), "{color:?}");
        }
        assert!(close(a, channel_mean(0xff80_8080), 1e-6));
        assert!(lightness(b) > lightness(a) && lightness(a) > lightness(c) && lightness(c) > lightness(bg));
    }

    #[test]
    fn dominant4_reads_a_big_picture_by_samples() {
        // 512 x 512, the largest thumbnail: left half red, right half blue.
        let (width, height) = (512, 512);
        let pixels: Vec<u32> = (0..width * height).map(|i| if i % width < width / 2 { RED } else { BLUE }).collect();
        let [_, a, b, _] = dominant4(&pixels, width, height).unwrap().0;
        assert!(close(a, channel_mean(RED), 1e-6));
        assert!(close(b, channel_mean(BLUE), 1e-6));
    }

    #[test]
    fn resolve_follows_the_source_and_the_show_override() {
        let document = FxPalette::DOCUMENT_DEFAULT.0;
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.0;
        show.pick(flat(0x123456ff));
        let texture = flat(0x654321ff);
        let picked = flat(0xabcdefff);
        let tweak = rgb(0xff8000ff);

        // Own, untouched: no override at all.
        let mut channel = ChannelPalette::default();
        assert_eq!(resolve(document, &channel, &show, Some(&texture)), None);
        // Own with a tweak: the document with the tweak over it.
        channel.tweak[2] = Some(tweak);
        assert_eq!(
            resolve(document, &channel, &show, None),
            Some([document[0], document[1], tweak, document[3]])
        );
        // Picked: the picked palette with the tweak over it.
        channel.source = ChannelSource::Picked;
        channel.picked = Some(picked);
        assert_eq!(
            resolve(document, &channel, &show, None),
            Some([picked.0[0], picked.0[1], tweak, picked.0[3]])
        );
        // Texture: the picture's palette, untweaked; with no picture, Own.
        channel.source = ChannelSource::Texture;
        assert_eq!(resolve(document, &channel, &show, Some(&texture)), Some(texture.0));
        assert_eq!(
            resolve(document, &channel, &show, None),
            Some([document[0], document[1], tweak, document[3]])
        );
        channel.tweak = [None; 4];
        assert_eq!(resolve(document, &channel, &show, None), None);
        // Picked with nothing picked draws as Own.
        channel.source = ChannelSource::Picked;
        channel.picked = None;
        assert_eq!(resolve(document, &channel, &show, None), None);
        // Show: the show palette as shown.
        channel.source = ChannelSource::Show;
        assert_eq!(resolve(document, &channel, &show, Some(&texture)), Some(show.shown().0));
        // The override lays it over a channel whatever its source.
        let own = ChannelPalette { tweak: [Some(tweak); 4], ..ChannelPalette::default() };
        assert!(show.set_over_channels(true));
        assert_eq!(resolve(document, &own, &show, Some(&texture)), Some(show.shown().0));
    }

    #[test]
    fn one_colour_mixes_as_the_palette_does() {
        let a = FxPalette([rgb(0x05060fff), rgb(0xff2020ff), rgb(0x80807eff), rgb(0xffffffff)]);
        let b = FxPalette([rgb(0x201000ff), rgb(0x2020ffff), rgb(0x2020e0ff), rgb(0x40ff4080)]);
        for t in [-1.0, 0.0, 0.25, 0.5, 0.75, 1.0, 2.0, f32::NAN] {
            let whole = mix(&a, &b, t);
            for i in 0..4 {
                assert_eq!(mix_one(a.0[i], b.0[i], t), whole.0[i], "colour {i} at {t}");
            }
        }
    }

    #[test]
    fn channel_palette_round_trips_among_foreign_lines() {
        let mut empty = String::new();
        ChannelPalette::default().encode(&mut empty);
        assert!(empty.is_empty());
        assert!(ChannelPalette::default().is_default());

        let palette = ChannelPalette {
            source: ChannelSource::Show,
            tweak: [None, Some(rgb(0x12345678)), None, Some(rgb(0xff8000ff))],
            picked: Some(FxPalette([rgb(0x000000ff), rgb(0x40f0ffff), rgb(0xff40a0ff), rgb(0xffffff80)])),
            grown: None,
        };
        assert!(!palette.is_default());
        let mut text = String::from("spd 0.5\non 1\n");
        palette.encode(&mut text);
        text.push_str("zoom 0.3\npalette_colour 1 #ffffffff\n");
        assert!(text.contains("palette_source show\n"));
        assert!(text.contains("palette_tweak 1 #12345678\n"));

        let mut read = ChannelPalette::default();
        let foreign: Vec<&str> = text.lines().filter(|line| !read.decode_line(line)).collect();
        assert_eq!(read, palette);
        assert_eq!(foreign, ["spd 0.5", "on 1", "zoom 0.3", "palette_colour 1 #ffffffff"]);

        // Its own lines with bad values are claimed and change nothing.
        let mut read = ChannelPalette::default();
        for line in ["palette_tweak 7 #ffffffff", "palette_source purple", "palette_picked #ff0000ff #00ff00ff"] {
            assert!(read.decode_line(line));
        }
        assert!(read.is_default());
    }

    /// `base` with the byte of `channel` (0 red, 1 green, 2 blue, 3 alpha,
    /// the packed order) set to `byte`.
    fn with_byte(base: u32, channel: usize, byte: u32) -> u32 {
        let shift = 24 - 8 * channel as u32;
        (base & !(0xff << shift)) | (byte << shift)
    }

    /// `color` with one channel, in the same order, set to `value`.
    fn with_channel(color: Vec4f, channel: usize, value: f32) -> Vec4f {
        let mut parts = [color.x, color.y, color.z, color.w];
        parts[channel] = value;
        let [x, y, z, w] = parts;
        Vec4f { x, y, z, w }
    }

    /// Every writer of a colour here packs it with the one packer the
    /// palette code shares, which rounds: every value of every channel is
    /// written as its own byte and read back to the bit, by the colour word
    /// itself, by a channel's profile lines and by the show palette's file.
    /// A colour a hair either side of a byte is written as that byte, not
    /// its neighbour.
    #[test]
    fn every_byte_of_every_channel_is_written_and_read_back_unchanged() {
        let base = 0x3366_99ffu32;
        for channel in 0..4 {
            for byte in 0..=255u32 {
                let packed = with_byte(base, channel, byte);
                let color = from_packed(packed);
                let word = color_hex(color);
                assert_eq!(word, format!("#{packed:08x}"));
                assert_eq!(parse_color(&word), Some(color), "{word}");
                for off in [-0.49f32, -0.25, 0.25, 0.49] {
                    let near = with_channel(color, channel, (byte as f32 + off) / 255.0);
                    assert_eq!(color_hex(near), word, "{byte} {off:+} on channel {channel}");
                }

                // A channel's profile lines: a tweak and a picked palette.
                let palette = ChannelPalette {
                    source: ChannelSource::Picked,
                    tweak: [None, Some(color), None, Some(color)],
                    picked: Some(FxPalette([color; 4])),
                    grown: None,
                };
                let mut lines = String::new();
                palette.encode(&mut lines);
                let mut read = ChannelPalette::default();
                for line in lines.lines() {
                    assert!(read.decode_line(line), "{line}");
                }
                assert_eq!(read, palette, "{lines}");

                // The show palette's file: its colours and its seed.
                let mut show = ShowPalette::default();
                show.fade_seconds = 0.0;
                show.pick(FxPalette([color; 4]));
                show.seed = color;
                let read = ShowPalette::decode(&show.encode());
                assert_eq!((read.colors, read.hand(), read.seed), (show.colors, show.hand(), color));
            }
        }
    }

    #[test]
    fn show_palette_round_trips_and_reads_tolerantly() {
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.0;
        show.pick(FxPalette([rgb(0x05060fff), rgb(0x40f0ffff), rgb(0xff40a0ff), rgb(0xffffffff)]));
        show.saturation = 1.25;
        show.lightness = -0.125;
        show.seed = rgb(0x336699ff);
        assert!(show.set_over_channels(true));
        show.fade_seconds = 3.5;
        assert_eq!(ShowPalette::decode(&show.encode()), show);

        // Unknown and malformed lines are skipped; missing ones default.
        let read = ShowPalette::decode("bogus 1\nsaturation 1.5\n\ncolors #zz\nlightness nan\nsource sideways\n");
        assert_eq!(read, ShowPalette { saturation: 1.5, ..ShowPalette::default() });
        assert_eq!(ShowPalette::decode(""), ShowPalette::default());
        // A file holding both halves of a loop keeps the source.
        let read = ShowPalette::decode("source channel\nover_channels 1\n");
        assert_eq!(read.source, ShowSource::Channel);
        assert!(!read.over_channels);
    }

    #[test]
    fn a_pick_cuts_at_zero_and_fades_over_its_seconds() {
        let dark = flat(0x101820ff);
        let light = flat(0xe0d0c0ff);
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.0;
        show.pick(dark);
        assert!(!show.fading());
        assert!(!show.tick(1.0 / 60.0));
        assert!(close_palette(&show.shown(), &dark, 1.0 / 255.0));

        show.fade_seconds = 2.0;
        show.pick(light);
        assert!(show.fading());
        let mut last = lightness(show.shown().0[1]);
        for step in 1..=20 {
            assert!(show.tick(0.1), "the fade ended early at step {step}");
            let now = lightness(show.shown().0[1]);
            assert!(now >= last - 1e-9, "the fade went back at step {step}");
            if step < 20 {
                assert!(show.fading());
                assert!(now < lightness(light.0[1]));
            }
            last = now;
        }
        assert!(!show.fading());
        assert!(!show.tick(0.1));
        assert!(close_palette(&show.shown(), &light, 1.0 / 255.0));

        // A pick made while following takes the show back to Manual.
        show.set_source(ShowSource::Channel);
        show.pick(dark);
        assert_eq!(show.source, ShowSource::Manual);
    }

    #[test]
    fn a_coloured_fade_moves_every_colour_one_way() {
        let from = FxPalette([rgb(0x05060fff), rgb(0xff2020ff), rgb(0x2040ffff), rgb(0xffffffff)]);
        let to = FxPalette([rgb(0x201000ff), rgb(0x2020ffff), rgb(0xffe040ff), rgb(0x40ff40ff)]);
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.0;
        show.pick(from);
        show.fade_seconds = 1.0;
        show.pick(to);
        let mut last = show.shown();
        while show.tick(0.05) {
            let now = show.shown();
            for i in 0..4 {
                let direction = (lightness(to.0[i]) - lightness(from.0[i])).signum();
                let moved = (lightness(now.0[i]) - lightness(last.0[i])) * direction;
                assert!(moved >= -1e-6, "colour {i} went back");
            }
            last = now;
        }
        assert!(close_palette(&show.shown(), &to, 1.0 / 255.0));
    }

    #[test]
    fn a_hand_edit_cuts_to_its_colour_and_takes_the_show_back_to_manual() {
        let edit = rgb(0xff8000ff);
        let live = FxPalette([rgb(0x05060fff), rgb(0xff2020ff), rgb(0x2040ffff), rgb(0xffffffff)]);
        // Following the channels, the fade into them still running.
        let mut show = ShowPalette::default();
        show.fade_seconds = 2.0;
        show.set_source(ShowSource::Channel);
        show.follow(live);
        assert!(show.fading());
        // An index past the four changes nothing at all.
        let before = show.clone();
        show.set_color(4, edit);
        assert_eq!(show, before);

        show.set_color(2, edit);
        assert_eq!(show.source, ShowSource::Manual);
        assert!(!show.fading(), "an edit cuts");
        assert!(!show.tick(1.0 / 60.0));
        let want = FxPalette([live.0[0], live.0[1], edit, live.0[3]]);
        assert_eq!(show.colors, want);
        assert!(close_palette(&show.shown(), &want, 1.0 / 255.0), "the colour is on screen at once");
        // The followed source no longer writes over it.
        show.follow(flat(0x40ff40ff));
        assert_eq!(show.colors, want);
    }

    /// An edit while the show follows a source lies over the colours on
    /// screen, the ones the followed source reported last: the other three
    /// stay as they show, the edit cuts, and the show is back on MANUAL
    /// with those four as its hand-set colours. Nothing jumps but the
    /// colour the hand moved.
    #[test]
    fn a_hand_edit_while_following_keeps_the_other_three_as_they_show() {
        let set = FxPalette([rgb(0x05060fff), rgb(0xff2020ff), rgb(0x2040ffff), rgb(0xffffffff)]);
        let live = FxPalette([rgb(0x101820ff), rgb(0x40ff40ff), rgb(0x2080c0ff), rgb(0xf0e0d0ff)]);
        let edit = rgb(0xff8000ff);
        // Following the animator, which has moved every colour.
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.0;
        show.pick(set);
        show.set_source(ShowSource::Channel);
        show.follow(live);
        assert_eq!((show.colors, show.hand()), (live, set));
        // An index past the four changes nothing at all.
        let before = show.clone();
        show.set_color(4, edit);
        assert_eq!(show, before);
        show.set_color(2, edit);
        let want = FxPalette([live.0[0], live.0[1], edit, live.0[3]]);
        assert_eq!(show.source, ShowSource::Manual);
        assert_eq!((show.colors, show.hand()), (want, want));
        assert!(!show.fading(), "an edit cuts");
        assert!(close_palette(&show.shown(), &want, 1.0 / 255.0));
    }

    #[test]
    fn follow_is_ignored_while_manual() {
        let live = flat(0x40ff40ff);
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.0;
        let before = show.colors;
        show.follow(live);
        assert_eq!(show.colors, before);
        show.set_source(ShowSource::Channel);
        show.follow(live);
        assert_eq!(show.colors, live);
        assert!(close_palette(&show.shown(), &live, 1.0 / 255.0));

        // Moving onto a followed source fades into it.
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.5;
        show.set_source(ShowSource::Channel);
        assert!(show.fading());
        show.follow(live);
        assert!(!close_palette(&show.shown(), &live, 0.05));
        while show.tick(0.1) {
            show.follow(live);
        }
        assert!(close_palette(&show.shown(), &live, 1.0 / 255.0));
    }

    #[test]
    fn the_hand_set_colours_are_the_palette_as_set_when_the_show_left_manual() {
        let old = flat(0xff0000ff);
        let picked = flat(0xffff00ff);
        let live = flat(0x40ff40ff);
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.0;
        show.pick(old);
        assert_eq!(show.hand(), old);
        // A pick still fading when the show starts to follow the animator:
        // the pick is the hand-set palette, not the one it faded from.
        show.fade_seconds = 3.0;
        show.pick(picked);
        assert_eq!(show.hand(), picked, "on MANUAL the palette as set, a fade's target");
        assert!(show.tick(1.0));
        show.set_source(ShowSource::Channel);
        assert_eq!(show.hand(), picked);
        // The source moves the palette, never the hand-set colours, and the
        // file is written with those.
        show.follow(live);
        while show.tick(0.5) {
            show.follow(live);
        }
        assert_eq!(show.colors, live);
        assert_eq!(show.hand(), picked);
        assert_eq!(ShowPalette::decode(&show.encode()).colors, picked);
        // One followed source to another keeps them.
        show.set_source(ShowSource::Channel);
        assert_eq!(show.hand(), picked);
        // Read back with a followed source, they are the file's colours.
        let read = ShowPalette::decode(&show.encode());
        assert_eq!((read.source, read.hand()), (ShowSource::Channel, picked));
        // A hand edit under a followed source takes the show back to MANUAL
        // with the edit over the palette on screen.
        let mut edited = show.clone();
        edited.set_color(1, flat(0x0000ffff).0[1]);
        assert_eq!(edited.source, ShowSource::Manual);
        assert_eq!(edited.hand(), edited.colors);
        // Back to MANUAL: the hand-set colours come back, from the animator
        // as from any followed source (the fade there is its own test).
        show.set_source(ShowSource::Channel);
        show.follow(live);
        show.set_source(ShowSource::Manual);
        assert_eq!(show.hand(), picked);
        assert_eq!(show.colors, picked);
    }

    /// FOLLOW back to MANUAL from any followed source: the show fades over
    /// its FADE seconds from what it shows at that moment to the colours
    /// set by hand, which are then what the file holds; at a FADE of nought
    /// it cuts. The operator's own colours come back and nothing jumps.
    #[test]
    fn back_to_manual_fades_from_what_shows_to_the_hand_set_colours() {
        let hand = FxPalette([rgb(0x101010ff), rgb(0xff0000ff), rgb(0x0000ffff), rgb(0xffffffff)]);
        let live = FxPalette([rgb(0x002000ff), rgb(0x00ff00ff), rgb(0xffff00ff), rgb(0xff80c0ff)]);
        for source in [ShowSource::Channel] {
            let mut show = ShowPalette::default();
            show.fade_seconds = 0.0;
            show.pick(hand);
            show.saturation = 0.8;
            // Following the source, which has moved every colour, its own
            // fade in landed.
            show.fade_seconds = 3.0;
            show.set_source(source);
            show.follow(live);
            while show.tick(0.5) {
                show.follow(live);
            }
            assert_eq!((show.colors, show.hand()), (live, hand), "{source:?}");
            let on_screen = show.shown();
            show.set_source(ShowSource::Manual);
            assert_eq!(show.source, ShowSource::Manual);
            // It starts at what showed, graded as it showed.
            assert!(show.fading(), "{source:?}: back to MANUAL fades");
            assert!(close_palette(&show.shown(), &on_screen, 1e-6), "{source:?}: it starts where it was");
            // The swatches and the file speak of the hand-set colours at once.
            assert_eq!((show.colors, show.hand()), (hand, hand), "{source:?}");
            assert_eq!(ShowPalette::decode(&show.encode()).colors, hand, "{source:?}");
            // A followed source says nothing on MANUAL, and the fade walks on.
            let mut last = show.shown();
            let mut steps = 0;
            while show.tick(0.25) {
                show.follow(live);
                steps += 1;
                if show.fading() {
                    assert_ne!(show.shown(), last, "{source:?}: the fade stood still at step {steps}");
                    assert!(!close_palette(&show.shown(), &graded(&hand, 0.8, 0.0), 1.0 / 255.0), "{source:?}: landed early");
                }
                last = show.shown();
            }
            assert_eq!(steps, 12, "{source:?}: three seconds of quarter steps");
            // Landed on the hand-set colours, graded, to the bit of the fade's end.
            assert_eq!(show.shown(), graded(&hand, 0.8, 0.0), "{source:?}");
            let read = ShowPalette::decode(&show.encode());
            assert_eq!((read.source, read.colors), (ShowSource::Manual, hand), "{source:?}");

            // At a FADE of nought it cuts.
            let mut cut = ShowPalette::default();
            cut.fade_seconds = 0.0;
            cut.pick(hand);
            cut.set_source(source);
            cut.follow(live);
            cut.set_source(ShowSource::Manual);
            assert!(!cut.fading(), "{source:?}: nought cuts");
            assert_eq!((cut.colors, cut.hand()), (hand, hand));
            assert!(close_palette(&cut.shown(), &hand, 1.0 / 255.0));
        }
        // Mid way through the fade into a source: back from where the mix
        // stood, not from the source's colours.
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.0;
        show.pick(hand);
        show.fade_seconds = 2.0;
        show.set_source(ShowSource::Channel);
        show.follow(live);
        show.tick(1.0);
        let midway = show.shown();
        assert!(!close_palette(&midway, &live, 0.05) && !close_palette(&midway, &hand, 0.05));
        show.set_source(ShowSource::Manual);
        assert!(close_palette(&show.shown(), &midway, 1e-6));
        while show.tick(0.5) {}
        assert!(close_palette(&show.shown(), &hand, 1.0 / 255.0));
    }

    /// A hand edit of one swatch while the show follows a source is an edit,
    /// not a switch: it cuts to MANUAL and the other three stay as they
    /// showed, not as they were set by hand.
    #[test]
    fn an_edit_while_following_is_no_switch_back_to_the_hand_set_colours() {
        let hand = FxPalette([rgb(0x101010ff), rgb(0xff0000ff), rgb(0x0000ffff), rgb(0xffffffff)]);
        let live = FxPalette([rgb(0x002000ff), rgb(0x00ff00ff), rgb(0xffff00ff), rgb(0xff80c0ff)]);
        let edit = rgb(0xff8000ff);
        let mut show = ShowPalette::default();
        show.fade_seconds = 0.0;
        show.pick(hand);
        show.fade_seconds = 3.0;
        show.set_source(ShowSource::Channel);
        show.follow(live);
        while show.tick(0.5) {
            show.follow(live);
        }
        show.set_color(3, edit);
        let want = FxPalette([live.0[0], live.0[1], live.0[2], edit]);
        assert_eq!(show.source, ShowSource::Manual);
        assert!(!show.fading());
        assert_eq!((show.colors, show.hand()), (want, want));
        // A pick while following goes to MANUAL fading to the pick.
        let mut show = ShowPalette::default();
        show.fade_seconds = 3.0;
        show.set_source(ShowSource::Channel);
        show.follow(live);
        while show.tick(0.5) {
            show.follow(live);
        }
        show.pick(hand);
        assert_eq!(show.source, ShowSource::Manual);
        assert!(show.fading());
        assert!(close_palette(&show.shown(), &live, 1.0 / 255.0));
        assert_eq!((show.colors, show.hand()), (hand, hand));
    }

    #[test]
    fn an_edit_is_a_tweak_only_where_it_moves_the_colour_and_reset_clears_them() {
        let document = flat(0x203040ff).0;
        let mut palette = ChannelPalette::default();
        assert!(!edit_color(&mut palette, document, 1, document[1]), "the colour underneath is no tweak");
        assert!(edit_color(&mut palette, document, 1, rgb(0xff0000ff)));
        assert!(tweaked(&palette));
        assert!(reset_shows(&palette, false));
        assert!(!reset_shows(&palette, true), "under the show the tweaks are not drawn");
        assert_eq!(resolve(document, &palette, &ShowPalette::default(), None).unwrap()[1], rgb(0xff0000ff));
        assert!(!edit_color(&mut palette, document, 4, rgb(0xff0000ff)), "past the four colours");
        assert!(reset_tweaks(&mut palette));
        assert_eq!(resolve(document, &palette, &ShowPalette::default(), None), None, "an untouched channel takes no override");
    }

    #[test]
    fn a_first_switch_to_picked_freezes_what_is_drawn() {
        let drawn = FxPalette([rgb(0x101010ff), rgb(0x40f0ffff), rgb(0xff40a0ff), rgb(0xffffffff)]);
        let mut palette = ChannelPalette { tweak: [None, Some(rgb(0x00ff00ff)), None, None], ..Default::default() };
        assert!(choose_source(&mut palette, ChannelSource::Picked, Some(drawn.0)));
        assert_eq!(palette.picked, Some(drawn));
        assert_eq!(palette.tweak[1], None, "a tweak the frozen colours were not showing is let go");
        assert!(!choose_source(&mut palette, ChannelSource::Picked, None), "the same source again changes nothing");
        assert!(choose_source(&mut palette, ChannelSource::Own, None));
        assert!(choose_source(&mut palette, ChannelSource::Picked, Some(flat(0xffffffff).0)));
        assert_eq!(palette.picked, Some(drawn), "a pick is kept while another source is on");
    }

    #[test]
    fn every_suggestion_stands_on_the_seed_and_keeps_a_dark_ground() {
        for seed in [0xff5c39ff, 0x3080ffff, 0x20c060ff, 0x808080ff, 0x000000ff, 0xffffffff, 0xf0e040ff] {
            let seed = rgb(seed);
            let row = suggestions_for(seed, None);
            assert!(row.len() >= Harmony::ALL.len(), "{seed:?}: {}", row.len());
            for palette in &row {
                assert_eq!(palette.0[1], seed_primary(seed), "the seed is the primary to the byte");
                let accents = [palette.0[1], palette.0[2], palette.0[3]];
                let [ground_l, ground_c, _] = oklch(palette.0[0]);
                assert!(ground_l <= GROUND_LIGHTNESS_MAX + 1e-9, "ground lightness {ground_l}");
                assert!(ground_c <= GROUND_CHROMA_MAX + 0.01, "ground chroma {ground_c}");
                let darkest = accents.iter().map(|accent| oklch(*accent)[0]).fold(f64::INFINITY, f64::min);
                assert!(ground_l <= darkest + 1e-9);
            }
            for (i, a) in row.iter().enumerate() {
                assert!(!row[i + 1..].iter().any(|b| same_palette(a, b)), "offered twice");
            }
        }
        // A seed with a hue grows from itself; a grey from the wheel, so its
        // rows still carry colour.
        assert_eq!(growth_colors(rgb(0x3080ffff), None).len(), 1);
        let grey = suggestions_for(rgb(0x808080ff), None);
        assert!(grey.iter().any(|palette| oklch(palette.0[2])[1] > 0.08));
        // The same seed grows the same row.
        assert_eq!(suggestions_for(rgb(0x3080ffff), None), suggestions_for(rgb(0x3080ffff), None));
    }

    #[test]
    fn the_saved_palettes_file_keeps_every_other_line_byte_for_byte() {
        let text = "# my schemes\r\n#ff0000, #00ff00; #0000ff #111111\n#abc #def\nnot a scheme\n";
        let saved = saved_palettes(text);
        assert_eq!(saved.len(), 1, "only schemes of four are palettes");
        assert_eq!(saved[0].0[0], from_packed(0x111111ff), "the fourth colour is the ground");
        assert_eq!(saved[0].0[1], from_packed(0xff0000ff));
        assert_eq!(parse_scheme("#abc #def"), Some(vec![0xaabbccff, 0xddeeffff]));
        let palette = FxPalette([rgb(0x050505ff), rgb(0x40f0ffff), rgb(0xff40a0ff), rgb(0xffffffff)]);
        let with = with_saved(text, &palette).unwrap();
        assert!(with.starts_with(text));
        assert_eq!(with_saved(&with, &palette), None, "saved once");
        assert_eq!(saved_palettes(&with).last(), Some(&palette));
        assert_eq!(without_saved(&with, &palette).as_deref(), Some(text));
        assert_eq!(without_saved(text, &palette), None);
    }

    #[test]
    fn a_documents_declared_colours_are_read_from_its_text() {
        let text = "let doc = Effect{\n    color_bg: #x02030a\n    color_a: #xff8a3c\n    color_c:  #xfff4e0ff\n}";
        let palette = declared_palette(text).unwrap();
        assert_eq!(palette.0[0], from_packed(0x02030aff));
        assert_eq!(palette.0[1], from_packed(0xff8a3cff));
        assert_eq!(palette.0[2], FxPalette::DOCUMENT_DEFAULT.0[2], "left out: the default");
        assert_eq!(palette.0[3], from_packed(0xfff4e0ff));
        assert_eq!(declared_palette("no colours here"), None);
    }
}
