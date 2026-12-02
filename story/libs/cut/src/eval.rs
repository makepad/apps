//! `CutEval`: a cut as a pure function of time. It reads
//! nothing and draws nothing: `frame_plan(t)` says which source frame to
//! draw where, which effect at which local time, and in which order;
//! `audio_plan(t0, t1)` says which audio to mix at which gains. The offline
//! renderer and the live preview execute the plans.

use relax_attr::relax;
use crate::audio::{duck_amount, duck_gain, fade_gain, merge_intervals};
use crate::model::*;
use crate::reframe::{CropKey, Rect};
use crate::subtitle::{captions_with, estimate_words, place_caption, Caption, ESTIMATED_SECONDS_PER_WORD, MAX_CAPTION_CHARS, MAX_CAPTION_CHARS_VERTICAL};
use std::collections::HashMap;

/// A texture a plan's op writes: the index of that op in `FramePlan::ops`.
pub type Slot = usize;

/// Media timestamps are 10 MHz ticks (frame n is at `pts = n * 10_000_000 /
/// fps`).
pub const TICKS_PER_SECOND: f64 = 10_000_000.0;

#[derive(Clone, Debug, PartialEq)]
pub struct FramePlan {
    pub t: f64,
    /// `t * bpm / 60`.
    pub beat: f64,
    /// Output size in pixels.
    pub size: (u32, u32),
    /// Ordered draw list: every op reads only slots of earlier ops.
    pub ops: Vec<DrawOp>,
    /// The slot the output shows; `None` is a transparent frame.
    pub result: Option<Slot>,
    /// Nodes left out of this plan because a size they need is unknown
    /// (a Reframe's input without `set_source_size`). Empty when the plan is
    /// complete.
    pub unresolved: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawOp {
    pub node: String,
    /// The size of the texture this op writes.
    pub size: (u32, u32),
    pub kind: DrawKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DrawKind {
    /// Draw `src_rect` of the source (source pixels) into `dst_rect` of the
    /// texture (texture pixels). `source_time` is the frame at or before
    /// that time; `None` for a still, or for a clip whose marker is not
    /// resolved (then the op draws nothing). `source_ticks` is the same time
    /// rounded to 10 MHz ticks: pick the frame by comparing it with the
    /// source's integer pts, never `source_time` in floating point, which
    /// lands a hair before a frame boundary about as often as after it.
    /// `src_rect`/`dst_rect` are `None` while the source's pixel size is
    /// unknown.
    Source {
        media: MediaRef,
        still: bool,
        source_time: Option<f64>,
        source_ticks: Option<i64>,
        fit: Fit,
        src_rect: Option<Rect>,
        dst_rect: Option<Rect>,
        opacity: f64,
        /// Source seconds per edit second at this instant: 1 for a plain
        /// clip, a speed ramp's own speed, 0 for a still. A renderer blends
        /// neighbouring source frames where it is not 1 (slow motion between
        /// frames, a speed-up's shutter).
        speed: f64,
    },
    /// A `Title`, or the caption a `Subtitles` shows (then `karaoke` says
    /// which words are spoken); `position` is its anchor in texture pixels.
    Text { text: String, position: [f64; 2], font_size: f64, style: String, local_time: f64, karaoke: Option<Karaoke> },
    /// `params` are p1..p4; below 0 leaves the effect document's value.
    /// `named`: a render-kit effect's parameters by name at this time, in
    /// their own units (the Fx node's `params: {…}`), over p1..p4.
    Effect { effect: EffectRef, input: Option<Slot>, local_time: f64, beat: f64, params: [f64; 4], named: Vec<(String, f64)> },
    /// `params[3]` is `mix`, as the live renderer maps it. `effect` is a
    /// preset name (empty: a dissolve) unless `effect_asset` names a library
    /// VjEffect revision, which then wins.
    Transition { effect: String, a: Option<Slot>, b: Option<Slot>, mix: f64, local_time: f64, beat: f64, params: [f64; 4], effect_asset: Option<AssetRef> },
    /// Bottom first.
    Stack { layers: Vec<(Slot, Blend)> },
    /// Draw `crop` of the input texture (whose pixels are the source's)
    /// into `dst_rect` of this texture, letterboxed at the crop's own
    /// aspect.
    Reframe { input: Slot, crop: Rect, dst_rect: Rect },
    /// A Motion document at `local_time` of its own clock (a `Graphic`, or
    /// a `Title` lowered to the built-in "title" document), drawn into this
    /// texture by `fit` at `opacity`. `params` fill its inputs; `offset` is
    /// the cut time of its clock's 0 and `bpm` the cut's tempo, so its
    /// musical time and signals follow the cut's.
    Graphic { src: crate::graphic::GraphicSrc, params: Vec<(String, crate::graphic::InputValue)>, local_time: f64, offset: f64, bpm: f64, fit: Fit, opacity: f64 },
    /// An `AppView`: the picture the host holds for this node (a presented
    /// app window), placed in this texture by `fit` at its own size; a
    /// placeholder naming `app` when the host holds none.
    App { app: String, fit: Fit, rect: Option<[f64; 4]> },
    /// A `Camera`: the picture the host holds for this node (the camera's
    /// newest frame), cropped, turned, mirrored and adjusted on the GPU and
    /// placed by `spec.fit`; a placeholder naming the device when the host
    /// holds none.
    Camera { spec: CameraSpec },
    /// A `Code` node: the picture the host holds for this node (the file
    /// drawn with the code editor), placed by `fit`; a placeholder naming
    /// the file when the host holds none.
    Code { label: String, fit: Fit, rect: Option<[f64; 4]> },
}

/// The word-by-word state of a burned-in caption.
#[derive(Clone, Debug, PartialEq)]
pub struct Karaoke {
    /// The caption's index in `CutEval::captions` of its node.
    pub caption: usize,
    /// The caption's words; `text` is them joined by spaces.
    pub words: Vec<String>,
    /// The word being spoken (the last one started).
    pub active: Option<usize>,
    /// Words spoken so far: whole words count 1, the one being spoken its
    /// elapsed fraction.
    pub highlight: f64,
    /// The safe region `[x, y, w, h]` in fractions of the frame the
    /// caption is drawn into: wrap its lines to this width and keep
    /// the whole block inside it. The anchor and font size already fit it
    /// by estimate; a renderer that measures the text keeps it exact.
    pub safe: [f64; 4],
    /// Lines the caption wraps into, by the same estimate.
    pub lines: usize,
}

/// One `Subtitles` node's caption at a time (`CutEval::subtitle_plan`).
#[derive(Clone, Debug, PartialEq)]
pub struct SubtitleFrame {
    pub node: String,
    pub karaoke: Karaoke,
    pub text: String,
    /// Where the caption is centred, in output fractions: the node's
    /// anchor moved inside its safe zone.
    pub anchor: [f64; 2],
    pub font_size: f64,
    pub style: String,
    /// The caption's words are the current text but not (yet) what a take
    /// says: see [`PlacedLine::provisional`].
    pub provisional: bool,
}

/// What a take is, once measured: its length and, when known, its word
/// times in seconds from the take's start.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TakeInfo {
    pub duration: f64,
    pub words: Vec<Word>,
    /// Its timed phonemes (IPA in `text`), when the engine gave them: what
    /// a character's lip sync reads.
    pub phones: Vec<Word>,
}

/// A voiceover line placed on the cut's timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedLine {
    /// The line's index in the node's `lines`.
    pub index: usize,
    /// When it starts speaking, in cut seconds (its marker resolved).
    pub start: f64,
    /// When the speech ends: the take's end, or an estimate while the take
    /// is missing or not measured (`set_take`).
    pub end: f64,
    /// Until when the take plays: its end, or up to the next line (or the
    /// edit's end) while its length is unknown.
    pub sound_end: f64,
    pub take: Option<AssetRef>,
    pub text: String,
    /// Word times in cut seconds.
    pub words: Vec<Word>,
    /// Whether `words` take their times from the take (rather than an
    /// estimate).
    pub timed: bool,
    /// Whether `words` are not what the take says: the line is stale (its
    /// text or voice changed since the take) or its times are estimated.
    /// The words are always the line's current text (the text is the
    /// truth); captions of such a line are provisional until the take is
    /// regenerated.
    pub provisional: bool,
    /// Whether the next line starts before this take ends: the take is cut
    /// there, with a [`DECLICK`] fade (lines keep their times).
    pub cut: bool,
    /// The take's timed phonemes in cut seconds (IPA in `text`), when it
    /// has them and says the line's current words; empty otherwise.
    pub phones: Vec<Word>,
}

/// Seconds of fade-out a take gets where the next line cuts it short.
pub const DECLICK: f64 = 0.01;

#[derive(Clone, Debug, PartialEq)]
pub struct AudioPlan {
    pub t0: f64,
    pub t1: f64,
    /// In `CutOutput.audio` order.
    pub segments: Vec<AudioSegment>,
}

/// One source's audio inside `[t0, t1)` of an audio plan.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioSegment {
    pub node: String,
    /// Position in `CutOutput.audio`.
    pub entry: usize,
    pub media: MediaRef,
    /// The part of the plan's window this node is active in, edit seconds.
    pub t0: f64,
    pub t1: f64,
    /// Source time at `t0`; `None` while the clip's marker is unresolved.
    pub source_t0: Option<f64>,
    /// `source_t0` in 10 MHz ticks, rounded, as `DrawKind::Source`'s
    /// `source_ticks`: a mix that starts a source at a frame boundary picks
    /// its first sample from the integer pts, never from floating point.
    pub source_ticks: Option<i64>,
    /// Source seconds per edit second.
    pub speed: f64,
    /// Part of a speed ramp: `speed` is the ramp's mean over this piece of
    /// it (a mixer picks its resampling kernel from a coarse grid of rates
    /// rather than one kernel per piece).
    pub ramped: bool,
    /// Gain and pan at `t0` and `t1`; keyed ones (keys, fades, ducking)
    /// are exact per sample through `CutEval::gain` and `CutEval::pan`.
    pub gain: (f64, f64),
    pub pan: (f64, f64),
    pub keyed: bool,
    /// A VoiceOver's line index: `media` is that line's take and
    /// `source_t0` is seconds into it.
    pub line: Option<usize>,
}

/// A revision a cut depends on (listed in its manifest's
/// `dependencies`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dep {
    /// A library asset revision: media, image, VjEffect.
    Asset(AssetRef),
    /// An app run script revision.
    AppRun(AssetRef),
    /// The `Video` render (asset and revision) a `run()` pins, with the run
    /// script revision it came from.
    Render { run: AssetRef, render: AssetRef },
    /// A cut revision a compound clip nests. Only this cut's own
    /// references are listed; the nested cut's manifest lists its own.
    Cut(AssetRef),
}

/// Every revision the cut names, in source order, each once.
pub fn dependencies(doc: &CutDoc) -> Vec<Dep> {
    let mut deps = Vec::new();
    let mut push = |dep: Dep| if !deps.contains(&dep) { deps.push(dep) };
    let media = |media: &MediaRef, push: &mut dyn FnMut(Dep)| match media {
        MediaRef::MissingOptional(_) => {},
        MediaRef::Asset(asset) => push(Dep::Asset(asset.clone())),
        MediaRef::Run(run) => {
            let script = AssetRef { id: run.id.clone(), rev: run.rev.clone() };
            push(Dep::AppRun(script.clone()));
            push(Dep::Render { run: script, render: AssetRef { id: run.render_id.clone(), rev: run.render.clone() } });
        }
    };
    for node in &doc.nodes {
        if let Some(edit) = node.kind.nested_edit() {
            push(Dep::Cut(edit.clone()));
            continue;
        }
        match &node.kind {
            CutNodeKind::Clip { src, .. } | CutNodeKind::Still { src, .. } | CutNodeKind::AudioClip { src, .. } => media(src, &mut push),
            CutNodeKind::Fx { effect: EffectRef::Asset(asset), .. } | CutNodeKind::Transition { effect_asset: Some(asset), .. } => push(Dep::Asset(asset.clone())),
            CutNodeKind::Reframe { focus: Some(focus), .. } => media(focus, &mut push),
            CutNodeKind::VoiceOver { voice, lines, run, .. } => {
                if let Some(reference) = &voice.reference {
                    push(Dep::Asset(reference.clone()));
                }
                if let Some(run) = run {
                    media(&MediaRef::Run(run.clone()), &mut push);
                }
                for take in lines.iter().filter_map(|line| line.take.as_ref()) {
                    push(Dep::Asset(take.clone()));
                }
            }
            CutNodeKind::Subtitles { transcript: Some(transcript), .. } => push(Dep::Asset(transcript.clone())),
            _ => {}
        }
    }
    // A graphic's document and its asset params.
    for graphic in &doc.graphics {
        for asset in graphic.assets() {
            push(Dep::Asset(asset));
        }
    }
    // Every take of a Generate is pinned, chosen or not.
    for gen in &doc.generates {
        for take in &gen.takes {
            push(Dep::Asset(take.video.clone()));
        }
    }
    deps
}

pub struct CutEval<'a> {
    doc: &'a CutDoc,
    index: HashMap<&'a str, usize>,
    marks: HashMap<RunRef, HashMap<String, f64>>,
    sizes: HashMap<MediaRef, (u32, u32)>,
    takes: HashMap<AssetRef, TakeInfo>,
    transcripts: HashMap<AssetRef, Vec<SpokenLine>>,
    /// Derived from the above by `refresh`, so per-sample and per-frame
    /// reads stay cheap: placed voice lines, the merged speech each ducked
    /// source ducks under, and every Subtitles node's captions.
    placed: HashMap<String, Vec<PlacedLine>>,
    /// The evaluators of the cuts compound clips nest, by revision.
    nested: HashMap<AssetRef, CutEval<'a>>,
    ducks: HashMap<String, Vec<(f64, f64)>>,
    captions: HashMap<String, Vec<Caption>>,
}

impl<'a> CutEval<'a> {
    pub fn new(doc: &'a CutDoc) -> Self {
        let index = doc.nodes.iter().enumerate().map(|(index, node)| (node.id.as_str(), index)).collect();
        let mut eval = Self {
            doc, index, marks: HashMap::new(), sizes: HashMap::new(), takes: HashMap::new(), transcripts: HashMap::new(),
            placed: HashMap::new(), ducks: HashMap::new(), captions: HashMap::new(), nested: HashMap::new(),
        };
        eval.refresh();
        eval
    }

    pub fn doc(&self) -> &'a CutDoc {
        self.doc
    }

    /// The marks (`name → seconds` in the render) of one run's render.
    /// Nested edits get them too, as every setter below passes its data
    /// on: marks, takes, transcripts and sizes are keyed by exact revision.
    pub fn set_marks(&mut self, run: RunRef, marks: HashMap<String, f64>) {
        for child in self.nested.values_mut() {
            child.set_marks(run.clone(), marks.clone());
        }
        self.marks.insert(run, marks);
        self.refresh();
    }

    /// The evaluator of the cut revision `cut` that compound clips of
    /// this cut nest ([`crate::CutTree::eval`] attaches them all).
    pub fn set_nested(&mut self, edit: AssetRef, child: CutEval<'a>) {
        self.nested.insert(edit, child);
    }

    pub fn nested(&self, edit: &AssetRef) -> Option<&CutEval<'a>> {
        self.nested.get(edit)
    }

    /// A voice take's length and word times (from its `vj-lyrics` file).
    /// Until a take is set, its line's speech is estimated.
    pub fn set_take(&mut self, take: AssetRef, info: TakeInfo) {
        for child in self.nested.values_mut() {
            child.set_take(take.clone(), info.clone());
        }
        self.takes.insert(take, info);
        self.refresh();
    }

    /// A transcript's lines, in seconds of the source it transcribes.
    pub fn set_transcript(&mut self, transcript: AssetRef, lines: Vec<SpokenLine>) {
        for child in self.nested.values_mut() {
            child.set_transcript(transcript.clone(), lines.clone());
        }
        self.transcripts.insert(transcript, lines);
        self.refresh();
    }

    /// Recompute what the setters change.
    fn refresh(&mut self) {
        let doc = self.doc;
        let mut placed = HashMap::new();
        for node in &doc.nodes {
            if let CutNodeKind::VoiceOver { lines, run, voice, .. } = &node.kind {
                placed.insert(node.id.clone(), self.place_lines(lines, voice, run.as_ref()));
            }
        }
        self.placed = placed;
        // Only lines with a take speak; an ungenerated line is silence.
        let speech = |node: &CutNode| -> Vec<(f64, f64)> {
            match &node.kind {
                CutNodeKind::AudioClip { src: MediaRef::MissingOptional(_), .. }
                | CutNodeKind::Clip { src: MediaRef::MissingOptional(_), .. } => Vec::new(),
                CutNodeKind::VoiceOver { .. } => self.placed.get(&node.id).map_or(Vec::new(), |lines| {
                    lines.iter().filter(|line| line.take.is_some()).map(|line| (line.start, line.end)).collect()
                }),
                CutNodeKind::AudioClip { .. } | CutNodeKind::Clip { audio: true, .. } => vec![self.bounds(node)],
                _ => Vec::new(),
            }
        };
        let mut ducks = HashMap::new();
        for node in &doc.nodes {
            let (CutNodeKind::Clip { shape, .. } | CutNodeKind::AudioClip { shape, .. } | CutNodeKind::VoiceOver { shape, .. } | CutNodeKind::Foley { shape, .. }) = &node.kind else { continue };
            let Some(duck) = &shape.duck else { continue };
            let intervals = duck.under.iter().filter_map(|under| self.node(under)).flat_map(speech).collect();
            ducks.insert(node.id.clone(), merge_intervals(intervals));
        }
        self.ducks = ducks;
        let mut all = HashMap::new();
        let (width, height) = (doc.output.width, doc.output.height);
        let max_chars = if height > width { MAX_CAPTION_CHARS_VERTICAL } else { MAX_CAPTION_CHARS };
        for node in &doc.nodes {
            let CutNodeKind::Subtitles { max_words, source, .. } = &node.kind else { continue };
            let mut list = captions_with(&self.spoken_lines(node), *max_words as usize, max_chars);
            // A caption shows only while its Subtitles node does, and never
            // past the cut, burned in or in the sidecars.
            let (from, to) = node.span.map_or((0.0, doc.duration), |span| (span.start.max(0.0), span.end().min(doc.duration)));
            for caption in &mut list {
                caption.start = caption.start.max(from);
                caption.end = caption.end.min(to);
            }
            list.retain(|caption| caption.end > caption.start);
            // Captions of provisional voice lines are provisional.
            if let Some(lines) = source.as_ref().and_then(|source| self.placed.get(&source.node)) {
                for caption in &mut list {
                    caption.provisional = lines.iter().any(|line| line.provisional && line.start < caption.end && caption.start < line.end.max(line.start + 1e-9));
                }
            }
            all.insert(node.id.clone(), list);
        }
        self.captions = all;
    }

    /// [`Self::set_take`] for many takes at once: one recomputation.
    pub fn set_takes(&mut self, takes: impl IntoIterator<Item = (AssetRef, TakeInfo)>) {
        let takes = takes.into_iter().collect::<Vec<_>>();
        for child in self.nested.values_mut() {
            child.set_takes(takes.clone());
        }
        self.takes.extend(takes);
        self.refresh();
    }

    /// Pairs `(earlier, later)` of a VoiceOver's line indices where the later
    /// line starts before the earlier take ends (the earlier take is cut
    /// there), with the seconds cut off. For a badge; the render stays
    /// well-formed.
    pub fn voice_overlaps(&self, node: &str) -> Vec<(usize, usize, f64)> {
        let lines = self.voice_lines(node);
        lines.windows(2).filter(|pair| pair[0].cut).map(|pair| {
            let take_end = pair[0].take.as_ref().and_then(|take| self.takes.get(take)).map_or(pair[0].sound_end, |info| pair[0].start + info.duration);
            (pair[0].index, pair[1].index, take_end - pair[1].start)
        }).collect()
    }

    /// A cut time of a run's render time `at`, through the first clip of
    /// that run whose span shows it (else the first clip of the run).
    fn run_time_to_edit(&self, run: &RunRef, at: f64) -> Option<f64> {
        let mut first = None;
        for node in &self.doc.nodes {
            let CutNodeKind::Clip { src: MediaRef::Run(clip_run), .. } = &node.kind else { continue };
            if clip_run != run {
                continue;
            }
            let Some(source_in) = self.source_in(node) else { continue };
            let t = node.span.map_or(0.0, |span| span.start) + self.clip_local(node, at - source_in);
            if node.span.map_or(true, |span| span.contains(t)) {
                return Some(t);
            }
            first.get_or_insert(t);
        }
        first
    }

    /// `lines` placed on the timeline, in time order; a line whose marker
    /// is not resolved yet is left out. Every line starts at its own time;
    /// a take still sounding when the next line starts is cut there
    /// with a [`DECLICK`] fade, so a voiceover's takes never play over each
    /// other ([`Self::voice_overlaps`] lists the cuts).
    fn place_lines(&self, lines: &[VoiceLine], voice: &VoiceSpec, run: Option<&RunRef>) -> Vec<PlacedLine> {
        let mut starts = lines.iter().enumerate().filter_map(|(index, line)| {
            let start = match &line.at {
                SourceTime::Seconds(seconds) => *seconds,
                SourceTime::Marker { name, offset } => {
                    let run = run?;
                    let mark = self.marks.get(run)?.get(name)?;
                    self.run_time_to_edit(run, mark + offset)?
                }
            };
            (start.is_finite() && start < self.doc.duration).then_some((index, start.max(0.0)))
        }).collect::<Vec<_>>();
        starts.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let duration = self.doc.duration;
        (0..starts.len()).map(|at| {
            let (index, start) = starts[at];
            let next = starts.get(at + 1).map(|next| next.1);
            let limit = next.unwrap_or(duration).min(duration).max(start);
            let line = &lines[index];
            let stale = line.stale(voice);
            let texts = line.text.split_whitespace().collect::<Vec<_>>();
            let info = line.take.as_ref().and_then(|take| self.takes.get(take)).filter(|info| info.duration > 0.0);
            let (end, sound_end, words, timed, cut) = match info {
                Some(info) => {
                    let take_end = start + info.duration;
                    let sound_end = take_end.min(limit);
                    let cut = next.is_some_and(|next| take_end > next + 1e-9);
                    let same = info.words.len() == texts.len() && !texts.is_empty();
                    let (words, timed) = if same {
                        // The take's times; the words are always the text's,
                        // so a fixed typo shows at once.
                        let words = texts.iter().zip(&info.words).map(|(text, word)| Word {
                            text: text.to_string(),
                            start: (start + word.start).min(sound_end),
                            end: (start + word.end).min(sound_end),
                        }).collect();
                        (words, true)
                    } else {
                        // Another number of words: spread the text over what
                        // the take speaks.
                        let from = info.words.first().map_or(start, |word| start + word.start).min(sound_end);
                        let to = info.words.last().map_or(sound_end, |word| start + word.end).min(sound_end);
                        (estimate_words(&line.text, from, to.max(from)), false)
                    };
                    let end = words.last().map_or(sound_end, |word: &Word| word.end.max(start)).min(sound_end);
                    let end = if info.words.is_empty() { sound_end } else { end };
                    (end, sound_end, words, timed, cut)
                }
                None => {
                    let end = (start + texts.len() as f64 * ESTIMATED_SECONDS_PER_WORD).min(limit);
                    (end, limit, estimate_words(&line.text, start, end), false, false)
                }
            };
            let provisional = stale || !timed;
            let phones = match info {
                Some(info) if !provisional => info.phones.iter().filter(|p| start + p.start < sound_end).map(|p| Word { text: p.text.clone(), start: start + p.start, end: (start + p.end).min(sound_end) }).collect(),
                _ => Vec::new(),
            };
            PlacedLine { index, start, end, sound_end, take: line.take.clone(), text: line.text.clone(), words, timed, provisional, cut, phones }
        }).collect()
    }

    /// A VoiceOver's lines on the timeline (see [`PlacedLine`]).
    pub fn voice_lines(&self, node: &str) -> &[PlacedLine] {
        self.placed.get(node).map_or(&[], Vec::as_slice)
    }

    /// Where an audio node sounds: its span, or the whole edit.
    fn bounds(&self, node: &CutNode) -> (f64, f64) {
        node.span.map_or((0.0, self.doc.duration), |span| (span.start, span.end()))
    }

    /// Fades and ducking at `t`, the part of the gain that is not
    /// the authored `gain`.
    pub fn shape_gain(&self, node: &CutNode, t: f64) -> f64 {
        let (CutNodeKind::Clip { shape, .. } | CutNodeKind::AudioClip { shape, .. } | CutNodeKind::VoiceOver { shape, .. } | CutNodeKind::Foley { shape, .. }) = &node.kind else { return 1.0 };
        let mut gain = 1.0;
        if shape.fade_in > 0.0 || shape.fade_out > 0.0 {
            let bounds = match &node.kind {
                CutNodeKind::VoiceOver { .. } => None,
                _ => Some(self.bounds(node)),
            };
            if let Some((start, end)) = bounds {
                gain *= fade_gain(t, start, end, shape.fade_in, shape.fade_out);
            }
        }
        // Lines never overlap, so the line sounding at `t` is the one; its
        // fades are its own, and a cut take fades out over DECLICK.
        if let CutNodeKind::VoiceOver { .. } = &node.kind {
            let lines = self.voice_lines(&node.id);
            let line = lines.iter().rev().find(|line| line.start <= t && t < line.sound_end);
            gain *= line.map_or(0.0, |line| {
                let fade_out = if line.cut { shape.fade_out.max(DECLICK) } else { shape.fade_out };
                fade_gain(t, line.start, line.sound_end, shape.fade_in, fade_out)
            });
        }
        if let (Some(duck), Some(speech)) = (&shape.duck, self.ducks.get(&node.id)) {
            gain *= duck_gain(duck.depth_db, duck_amount(t, speech, duck.attack, duck.release));
        }
        gain
    }

    /// How far the node's `duck` lowers it at `t`, in dB (0 when it is not
    /// ducked there or has no `duck`): the part of [`Self::shape_gain`] the
    /// voices it ducks under take.
    pub fn duck_db(&self, node: &CutNode, t: f64) -> f64 {
        let (CutNodeKind::Clip { shape, .. } | CutNodeKind::AudioClip { shape, .. } | CutNodeKind::VoiceOver { shape, .. } | CutNodeKind::Foley { shape, .. }) = &node.kind else { return 0.0 };
        match (&shape.duck, self.ducks.get(&node.id)) {
            (Some(duck), Some(speech)) => duck.depth_db * duck_amount(t, speech, duck.attack, duck.release).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    /// The timed lines a Subtitles node captions, in cut seconds: its
    /// VoiceOver's script, else the transcript of its source mapped
    /// through that source's `in` and speed.
    pub fn spoken_lines(&self, node: &CutNode) -> Vec<SpokenLine> {
        let CutNodeKind::Subtitles { source: Some(source), transcript, .. } = &node.kind else { return Vec::new() };
        let Some(source) = self.node(&source.node) else { return Vec::new() };
        match &source.kind {
            CutNodeKind::VoiceOver { .. } => self.voice_lines(&source.id).iter()
                .filter(|line| !line.words.is_empty())
                .map(|line| SpokenLine { start: line.start, end: line.end, words: line.words.clone() })
                .collect(),
            CutNodeKind::AudioClip { .. } | CutNodeKind::Clip { .. } => {
                let (Some(lines), Some(source_in)) = (transcript.as_ref().and_then(|t| self.transcripts.get(t)), self.source_in(source)) else { return Vec::new() };
                let start = source.span.map_or(0.0, |span| span.start);
                let (from, to) = self.bounds(source);
                let map = |at: f64| start + self.clip_local(source, at - source_in);
                // Words that overlap the source's span, clamped into it: a
                // word cut by the span shows for its audible part.
                lines.iter().filter_map(|line| {
                    let words = line.words.iter()
                        .map(|word| Word { text: word.text.clone(), start: map(word.start).max(from), end: map(word.end).min(to) })
                        .filter(|word| word.start < to && word.end > from && word.end >= word.start)
                        .collect::<Vec<_>>();
                    (!words.is_empty()).then(|| SpokenLine { start: words[0].start, end: words[words.len() - 1].end, words })
                }).collect()
            }
            _ => Vec::new(),
        }
    }

    /// A Subtitles node's captions, in time order.
    pub fn captions(&self, node: &str) -> &[Caption] {
        self.captions.get(node).map_or(&[], Vec::as_slice)
    }

    /// Every caption on screen at `t`, one per Subtitles node active then
    /// that has one.
    /// Captions of nested cuts whose compound clip says `subtitles: 1`
    /// (every clip on the way) are included, named by their path
    /// (`clip/…/subs`).
    pub fn subtitle_plan(&self, t: f64) -> Vec<SubtitleFrame> {
        let mut frames = self.doc.nodes.iter().filter_map(|node| self.subtitle_frame(node, t)).collect::<Vec<_>>();
        for node in &self.doc.nodes {
            frames.extend(self.nested_subtitles(node, t));
        }
        frames
    }

    /// A compound clip's nested captions at `t`, when it shows them: placed
    /// where the clip shows that point of the nested picture, scaled with
    /// it, then kept inside this cut's safe zone (that of its first
    /// Subtitles node; none without one). A caption the clip's crop cuts
    /// away is not shown.
    fn nested_subtitles(&self, node: &CutNode, t: f64) -> Vec<SubtitleFrame> {
        let (Some((child, tc)), CutNodeKind::Clip { fit, subtitles: true, .. }) = (self.nested_at(node, t), &node.kind) else { return Vec::new() };
        let size = (self.doc.output.width, self.doc.output.height);
        let safe = self.doc.nodes.iter().find_map(|node| match &node.kind {
            CutNodeKind::Subtitles { safe, .. } => Some(*safe),
            _ => None,
        }).unwrap_or_default();
        let child_size = (child.doc.output.width, child.doc.output.height);
        let (src, dst) = fit_rects(child_size, size, *fit);
        let scale = dst.w / src.w.max(1e-9);
        child.subtitle_plan(tc).into_iter().filter_map(|mut frame| {
            let (x, y) = (frame.anchor[0] * child_size.0 as f64, frame.anchor[1] * child_size.1 as f64);
            if x < src.x || x > src.right() || y < src.y || y > src.bottom() {
                return None;
            }
            let placed = [(dst.x + (x - src.x) * scale) / size.0 as f64, (dst.y + (y - src.y) * scale) / size.1 as f64];
            let placement = place_caption(placed, safe, frame.font_size * scale, frame.text.chars().count(), size);
            frame.anchor = placement.anchor;
            frame.font_size = placement.font_size;
            frame.karaoke.safe = placement.safe;
            frame.karaoke.lines = placement.lines;
            frame.node = format!("{}/{}", node.id, frame.node);
            Some(frame)
        }).collect()
    }

    /// One Subtitles node's caption at `t`, if it shows one.
    pub fn subtitle_frame(&self, node: &CutNode, t: f64) -> Option<SubtitleFrame> {
        let size = (self.doc.output.width, self.doc.output.height);
        if !node.active(t) {
            return None;
        }
        let CutNodeKind::Subtitles { anchor, safe, style, font_size, .. } = &node.kind else { return None };
        let captions = self.captions(&node.id);
        // Captions do not overlap: the last one started is the one.
        let index = captions.partition_point(|caption| caption.start <= t).checked_sub(1)?;
        let caption = &captions[index];
        if !caption.visible(t) {
            return None;
        }
        let (active, highlight) = caption.highlight(t);
        let text = caption.text();
        // Strictly inside the safe zone: wrapped, shrunk within a floor and
        // moved as `@movie` subtitles are (`place_caption`).
        let placement = place_caption(*anchor, *safe, font_size.at1(node.local(t)).max(1.0), text.chars().count(), size);
        Some(SubtitleFrame {
            node: node.id.clone(),
            anchor: placement.anchor,
            karaoke: Karaoke {
                caption: index, words: caption.words.iter().map(|word| word.text.clone()).collect(), active, highlight,
                safe: placement.safe, lines: placement.lines,
            },
            text,
            font_size: placement.font_size,
            style: style.clone(),
            provisional: caption.provisional,
        })
    }

    /// A source's pixel size, for fit and crop rectangles.
    pub fn set_source_size(&mut self, media: MediaRef, width: u32, height: u32) {
        for child in self.nested.values_mut() {
            child.set_source_size(media.clone(), width, height);
        }
        self.sizes.insert(media, (width, height));
    }

    /// A compound clip's nested evaluator and its time at `t` (the clip's
    /// source time, `in + (t - start) * speed`), while the clip is active.
    fn nested_at(&self, node: &CutNode, t: f64) -> Option<(&CutEval<'a>, f64)> {
        let edit = node.kind.nested_edit()?;
        if !node.active(t) {
            return None;
        }
        Some((self.nested.get(edit)?, self.source_time(node, t)?))
    }

    /// The gain of an audio plan's segment at `t`: the node's gain, and for
    /// a segment of a nested cut (`node` is the path `clip/…/node`) every
    /// compound clip's gain on the way, each at its own edit's time. Use it
    /// for keyed segments; it equals [`Self::gain`] for this cut's own.
    #[relax(O3, always)]
    pub fn segment_gain(&self, segment: &AudioSegment, t: f64) -> f64 {
        self.path_gain(&segment.node, t)
    }

    /// The pan of a segment at `t`: the node's pan plus every compound
    /// clip's on the way, clamped.
    #[relax(O3, always)]
    pub fn segment_pan(&self, segment: &AudioSegment, t: f64) -> f64 {
        self.path_pan(&segment.node, t).clamp(-1.0, 1.0)
    }

    fn path_gain(&self, path: &str, t: f64) -> f64 {
        match path.split_once('/') {
            Some((clip, rest)) => {
                let Some(node) = self.node(clip) else { return 0.0 };
                let Some((child, tc)) = self.nested_at(node, t) else { return 0.0 };
                self.gain(node, t) * child.path_gain(rest, tc)
            }
            None => self.node(path).map_or(0.0, |node| self.gain(node, t)),
        }
    }

    fn path_pan(&self, path: &str, t: f64) -> f64 {
        match path.split_once('/') {
            Some((clip, rest)) => {
                let Some(node) = self.node(clip) else { return 0.0 };
                let Some((child, tc)) = self.nested_at(node, t) else { return 0.0 };
                self.pan(node, t) + child.path_pan(rest, tc)
            }
            None => self.node(path).map_or(0.0, |node| self.pan(node, t)),
        }
    }

    pub fn node(&self, id: &str) -> Option<&'a CutNode> {
        self.index.get(id).map(|&index| &self.doc.nodes[index])
    }

    pub fn beat(&self, t: f64) -> f64 {
        t * self.doc.bpm / 60.0
    }

    /// Every node active at `t`, in source order.
    pub fn active_nodes(&self, t: f64) -> Vec<&'a CutNode> {
        self.doc.nodes.iter().filter(|node| node.active(t)).collect()
    }

    /// A clip's `in` in source seconds: a marker resolves through the run's
    /// marks, `None` while they are not supplied or lack the name.
    pub fn source_in(&self, node: &CutNode) -> Option<f64> {
        let (source_in, src) = match &node.kind {
            CutNodeKind::Clip { source_in, src, .. } | CutNodeKind::AudioClip { source_in, src, .. } => (source_in, src),
            _ => return None,
        };
        match (source_in, src) {
            (SourceTime::Seconds(seconds), _) => Some(*seconds),
            (SourceTime::Marker { name, offset }, MediaRef::Run(run)) => self.marks.get(run)?.get(name).map(|mark| mark + offset),
            _ => None,
        }
    }

    /// `in + (t - start) * speed`; with a speed ramp, `in + ∫ speed(τ) dτ`
    /// over `[0, t - start]` ([`speed_offset`]).
    pub fn source_time(&self, node: &CutNode, t: f64) -> Option<f64> {
        if !matches!(node.kind, CutNodeKind::Clip { .. } | CutNodeKind::AudioClip { .. }) {
            return None;
        }
        Some(self.source_in(node)? + self.clip_offset(node, node.local(t)))
    }

    /// A clip's source seconds since its `in` at `local` seconds into its
    /// span: `local * speed`, or the integral of its speed ramp. An
    /// AudioClip plays at speed 1.
    pub fn clip_offset(&self, node: &CutNode, local: f64) -> f64 {
        match &node.kind {
            CutNodeKind::Clip { speed, speed_curve, .. } => speed_offset(*speed, speed_curve.as_ref(), local),
            _ => local,
        }
    }

    /// The inverse of [`Self::clip_offset`]: the seconds into the span at
    /// which the clip reaches `offset` source seconds past its `in`.
    pub fn clip_local(&self, node: &CutNode, offset: f64) -> f64 {
        match &node.kind {
            CutNodeKind::Clip { speed, speed_curve, .. } => speed_local(*speed, speed_curve.as_ref(), offset),
            _ => offset,
        }
    }

    /// A clip's speed at `t`: source seconds per edit second.
    pub fn clip_speed(&self, node: &CutNode, t: f64) -> f64 {
        match &node.kind {
            CutNodeKind::Clip { speed_curve: Some(curve), .. } => curve.at1(node.local(t)),
            CutNodeKind::Clip { speed, .. } => *speed,
            _ => 1.0,
        }
    }

    /// A clip's playback over `[start, end)` of edit time as pieces
    /// `(t0, t1, source offset at t0, speed)`, each mapping linearly: the
    /// whole interval for a constant speed, and for a ramp the pieces of a
    /// fixed grid of edit time ([`RAMP_STEP`]) each at its mean speed, so
    /// the source position is exact at every piece's ends and a window of
    /// the mix cuts the same pieces wherever it starts.
    fn clip_pieces(&self, node: &CutNode, start: f64, end: f64) -> (Vec<(f64, f64, f64, f64)>, bool) {
        let clip_start = node.span.map_or(0.0, |span| span.start);
        match &node.kind {
            CutNodeKind::Clip { speed_curve: Some(Animated::Keys(_)), .. } => {
                // Grid cells by integer index: the same edges whatever the
                // window.
                let mut pieces = Vec::new();
                let mut k = (start / RAMP_STEP).floor() as i64;
                loop {
                    let (a, b) = ((k as f64 * RAMP_STEP).max(start), ((k + 1) as f64 * RAMP_STEP).min(end));
                    if a >= end {
                        break;
                    }
                    if b > a {
                        let (oa, ob) = (self.clip_offset(node, a - clip_start), self.clip_offset(node, b - clip_start));
                        pieces.push((a, b, oa, (ob - oa) / (b - a)));
                    }
                    k += 1;
                }
                (pieces, true)
            }
            _ => {
                let speed = self.clip_speed(node, start);
                (vec![(start, end, self.clip_offset(node, start - clip_start), speed)], false)
            }
        }
    }

    /// `source_time` in 10 MHz ticks, rounded: at a frame time `n / fps`
    /// this is at or after the source frame's integer pts, so "the frame at
    /// or before" is exact.
    pub fn source_ticks(&self, node: &CutNode, t: f64) -> Option<i64> {
        let time = self.source_time(node, t)?;
        time.is_finite().then(|| (time * TICKS_PER_SECOND).round() as i64)
    }

    /// An effect's or transition's own clock: `(t - start) * speed`.
    pub fn local_time(&self, node: &CutNode, t: f64) -> f64 {
        let speed = match &node.kind {
            CutNodeKind::Fx { speed, .. } | CutNodeKind::Transition { speed, .. } => *speed,
            _ => 1.0,
        };
        node.local(t) * speed
    }

    /// A transition's mix at `t`: its keys, or 0→1 over its span.
    pub fn mix(&self, node: &CutNode, t: f64) -> f64 {
        let CutNodeKind::Transition { mix, .. } = &node.kind else { return 0.0 };
        match (mix, node.span) {
            (Some(mix), _) => mix.at1(node.local(t)),
            (None, Some(span)) => (t - span.start) / span.length,
            (None, None) => 0.0,
        }
        .clamp(0.0, 1.0)
    }

    pub fn opacity(&self, node: &CutNode, t: f64) -> f64 {
        match &node.kind {
            CutNodeKind::Clip { opacity, .. } | CutNodeKind::Still { opacity, .. } => opacity.at1(node.local(t)).clamp(0.0, 1.0),
            _ => 1.0,
        }
    }

    /// An audio node's gain at `t`: its `gain` with its fades and ducking
    /// (0 when inactive, and for a Clip whose sound is off).
    pub fn gain(&self, node: &CutNode, t: f64) -> f64 {
        if !node.active(t) {
            return 0.0;
        }
        let gain = match &node.kind {
            CutNodeKind::AudioClip { src: MediaRef::MissingOptional(_), .. }
            | CutNodeKind::Clip { src: MediaRef::MissingOptional(_), .. } => return 0.0,
            CutNodeKind::AudioClip { gain, .. } | CutNodeKind::VoiceOver { gain, .. } | CutNodeKind::Foley { gain, .. } | CutNodeKind::Clip { audio: true, gain, .. } => gain.at1(node.local(t)).max(0.0),
            _ => return 0.0,
        };
        gain * self.shape_gain(node, t)
    }

    pub fn pan(&self, node: &CutNode, t: f64) -> f64 {
        match &node.kind {
            CutNodeKind::AudioClip { pan, .. } | CutNodeKind::VoiceOver { pan, .. } | CutNodeKind::Foley { pan, .. } | CutNodeKind::Clip { pan, .. } => pan.at1(node.local(t)).clamp(-1.0, 1.0),
            _ => 0.0,
        }
    }

    /// The crop a Reframe applies at `t`, in its input's pixels: its keys,
    /// or the largest centred window of its aspect.
    pub fn crop(&self, node: &CutNode, t: f64, input_size: (u32, u32)) -> Option<Rect> {
        let CutNodeKind::Reframe { crop, aspect, .. } = &node.kind else { return None };
        if let Some(crop) = crop {
            return Some(Rect::from_array(crop.at(node.local(t))));
        }
        let aspect = aspect.map_or(self.doc.output.width as f64 / self.doc.output.height as f64, |[w, h]| w / h);
        let (sw, sh) = (input_size.0 as f64, input_size.1 as f64);
        let (w, h) = if sw / sh > aspect { (sh * aspect, sh) } else { (sw, sw / aspect) };
        Some(Rect::new((sw - w) * 0.5, (sh - h) * 0.5, w, h))
    }

    /// The render plan of frame time `t`. A non-finite `t` plans nothing.
    pub fn frame_plan(&self, t: f64) -> FramePlan {
        let size = (self.doc.output.width, self.doc.output.height);
        let mut builder = PlanBuilder { eval: self, t, ops: Vec::new(), memo: HashMap::new(), unresolved: Vec::new() };
        let frame = self.node(&self.doc.output_node).and_then(|node| match &node.kind {
            CutNodeKind::Output { frame, .. } => frame.as_ref(),
            _ => None,
        });
        let result = if t.is_finite() { frame.and_then(|wire| builder.build(&wire.node, size)) } else { None };
        FramePlan { t, beat: self.beat(t), size, ops: builder.ops, result, unresolved: builder.unresolved }
    }

    /// The plan of node `id`'s own picture at `t`, at the output size (a
    /// Generate's input): what the output plan would draw for it.
    pub fn node_plan(&self, id: &str, t: f64) -> FramePlan {
        let size = (self.doc.output.width, self.doc.output.height);
        let mut builder = PlanBuilder { eval: self, t, ops: Vec::new(), memo: HashMap::new(), unresolved: Vec::new() };
        let result = if t.is_finite() { builder.build(id, size) } else { None };
        FramePlan { t, beat: self.beat(t), size, ops: builder.ops, result, unresolved: builder.unresolved }
    }

    /// The audio to mix for `[t0, t1)`. A non-finite or empty window mixes
    /// nothing.
    #[relax(O3, always)]
    pub fn audio_plan(&self, t0: f64, t1: f64) -> AudioPlan {
        let mut segments = Vec::new();
        if !(t0.is_finite() && t1.is_finite() && t0 < t1) {
            return AudioPlan { t0, t1, segments };
        }
        let wires = match self.node(&self.doc.output_node).map(|node| &node.kind) {
            Some(CutNodeKind::Output { audio, .. }) => audio.as_slice(),
            _ => &[],
        };
        // Every sound is in the mix: the output's entries in their
        // order, then the audio sources it does not list, in source order.
        let mut sources = wires.iter().filter_map(|wire| self.node(&wire.node)).collect::<Vec<_>>();
        for node in &self.doc.nodes {
            let sounds = matches!(node.kind, CutNodeKind::AudioClip { .. } | CutNodeKind::VoiceOver { .. } | CutNodeKind::Clip { audio: true, .. });
            if sounds && !sources.iter().any(|source| source.id == node.id) {
                sources.push(node);
            }
        }
        for (entry, node) in sources.into_iter().enumerate() {
            // A compound clip mixes its cut's sound, mapped to this cut's
            // time; its own gain, fades and duck multiply in (segment_gain).
            if let (Some(edit), CutNodeKind::Clip { audio: true, gain, pan, shape, .. }) = (node.kind.nested_edit(), &node.kind) {
                let (Some(child), Some(source_in)) = (self.nested.get(edit), self.source_in(node)) else { continue };
                let (start, end) = node.span.map_or((t0, t1), |span| (t0.max(span.start), t1.min(span.end())));
                if start >= end {
                    continue;
                }
                let own_keyed = gain.is_keyed() || pan.is_keyed() || shape.fade_in > 0.0 || shape.fade_out > 0.0 || shape.duck.is_some();
                // Each piece maps the nested cut's time linearly.
                let (pieces, ramped) = self.clip_pieces(node, start, end);
                let clip_start = node.span.map_or(0.0, |span| span.start);
                for (a, b, offset, speed) in pieces {
                    // A constant speed maps from the clip's start (as it
                    // always has); a ramp's piece from its own start.
                    let (base_t, base_c, c0, c1) = if ramped {
                        let c0 = source_in + offset;
                        (a, c0, c0, c0 + (b - a) * speed)
                    } else {
                        (clip_start, source_in, source_in + (a - clip_start) * speed, source_in + (b - clip_start) * speed)
                    };
                    let back = |tc: f64| base_t + (tc - base_c) / speed;
                    for inner in child.audio_plan(c0, c1).segments {
                        let (p0, p1) = (back(inner.t0).max(a), back(inner.t1).min(b));
                        if p0 >= p1 {
                            continue;
                        }
                        let path = format!("{}/{}", node.id, inner.node);
                        let last = p1 - (p1 - p0) * 1e-9;
                        segments.push(AudioSegment {
                            gain: (self.path_gain(&path, p0), self.path_gain(&path, last)),
                            pan: (self.path_pan(&path, p0).clamp(-1.0, 1.0), self.path_pan(&path, last).clamp(-1.0, 1.0)),
                            node: path,
                            entry,
                            t0: p0,
                            t1: p1,
                            speed: inner.speed * speed,
                            ramped: inner.ramped || ramped,
                            keyed: inner.keyed || own_keyed,
                            ..inner
                        });
                    }
                }
                continue;
            }
            let (media, gain, pan, shape) = match &node.kind {
                CutNodeKind::AudioClip { src, gain, pan, shape, .. } => (Some(src), gain, pan, shape),
                CutNodeKind::Clip { src, audio: true, gain, pan, shape, .. } => (Some(src), gain, pan, shape),
                CutNodeKind::VoiceOver { gain, pan, shape, .. } => (None, gain, pan, shape),
                _ => continue,
            };
            if matches!(media, Some(MediaRef::MissingOptional(_))) { continue; }
            let keyed = gain.is_keyed() || pan.is_keyed() || shape.fade_in > 0.0 || shape.fade_out > 0.0 || shape.duck.is_some();
            let mut push = |media: MediaRef, start: f64, end: f64, source_t0: Option<f64>, line: Option<usize>, speed: f64, ramped: bool| {
                if start >= end {
                    return;
                }
                // Gains at the segment's last instant inside it.
                let last = end - (end - start) * 1e-9;
                segments.push(AudioSegment {
                    node: node.id.clone(),
                    entry,
                    media,
                    t0: start,
                    t1: end,
                    source_t0,
                    source_ticks: source_t0.filter(|time| time.is_finite()).map(|time| (time * TICKS_PER_SECOND).round() as i64),
                    speed,
                    ramped,
                    gain: (self.gain(node, start), self.gain(node, last)),
                    pan: (self.pan(node, start), self.pan(node, last)),
                    keyed,
                    line,
                });
            };
            match media {
                Some(media) => {
                    let (start, end) = node.span.map_or((t0, t1), |span| (t0.max(span.start), t1.min(span.end())));
                    if start >= end {
                        continue;
                    }
                    let source_in = self.source_in(node);
                    let (pieces, ramped) = self.clip_pieces(node, start, end);
                    for (a, b, offset, speed) in pieces {
                        push(media.clone(), a, b, source_in.map(|source_in| source_in + offset), None, speed, ramped);
                    }
                }
                // Each line's take plays from its start.
                None => {
                    for line in self.voice_lines(&node.id) {
                        let Some(take) = &line.take else { continue };
                        let (start, end) = (t0.max(line.start), t1.min(line.sound_end));
                        push(MediaRef::Asset(take.clone()), start, end, Some(start - line.start), Some(line.index), 1.0, false);
                    }
                }
            }
        }
        AudioPlan { t0, t1, segments }
    }

    /// Solver crop keys (`Solution::keys`, in seconds of the clip's source)
    /// as the Reframe's `crop` keys (seconds from its span start, or from 0
    /// without a span). The Reframe's input must be one `Clip`; its `in` is
    /// resolved through the marks, so a marker clip needs `set_marks` first.
    /// Keys before the Reframe's start keep only the last one.
    pub fn reframe_keys(&self, reframe: &str, keys: &[CropKey]) -> Result<Keys<4>, String> {
        let (clip, clip_start, source_in, local_start) = self.reframe_clip(reframe)?;
        let mapped = keys.iter().map(|key| KeyPoint {
            t: clip_start + self.clip_local(clip, key.t - source_in) - local_start,
            v: key.crop.to_array(),
            ease: key.ease,
            pinned: key.pinned,
        }).collect::<Vec<_>>();
        let first_inside = mapped.iter().position(|key| key.t >= 0.0).unwrap_or(mapped.len());
        Ok(Keys { points: mapped[first_inside.saturating_sub(1)..].to_vec() })
    }

    /// The inverse of `reframe_keys` for the `@pin` keys of the Reframe's
    /// authored `crop`: the source frames (at the clip's `fps`) they pin,
    /// for `reframe::solve`'s `pinned`.
    pub fn pinned_keys(&self, reframe: &str, fps: f64) -> Result<Vec<crate::reframe::PinnedKey>, String> {
        let (clip, clip_start, source_in, local_start) = self.reframe_clip(reframe)?;
        let Some(CutNodeKind::Reframe { crop: Some(Animated::Keys(keys)), .. }) = self.node(reframe).map(|node| &node.kind) else {
            return Ok(Vec::new());
        };
        keys.points.iter().enumerate().filter(|(_, point)| point.pinned).map(|(index, point)| {
            let source = source_in + self.clip_offset(clip, point.t + local_start - clip_start);
            let frame = (source * fps).round();
            if !(frame >= 0.0 && frame.is_finite()) {
                return Err(format!("crop key {index} lies before the clip's source"));
            }
            Ok(crate::reframe::PinnedKey { frame: frame as u64, crop: Rect::from_array(point.v) })
        }).collect()
    }

    /// (clip, clip span start, clip in, reframe span start).
    fn reframe_clip(&self, reframe: &str) -> Result<(&'a CutNode, f64, f64, f64), String> {
        let node = self.node(reframe).ok_or_else(|| format!("no node `{reframe}`"))?;
        let CutNodeKind::Reframe { input: Some(input), .. } = &node.kind else { return Err(format!("`{reframe}` is not a wired Reframe")) };
        let clip = self.node(&input.node).ok_or_else(|| format!("no node `{}`", input.node))?;
        if !matches!(clip.kind, CutNodeKind::Clip { .. }) {
            return Err(format!("`{reframe}` does not reframe a Clip"));
        }
        let source_in = self.source_in(clip).ok_or_else(|| format!("the marker of `{}` is not resolved", clip.id))?;
        let clip_start = clip.span.map_or(0.0, |span| span.start);
        Ok((clip, clip_start, source_in, node.span.map_or(0.0, |span| span.start)))
    }

    pub(crate) fn source_size(&self, media: &MediaRef) -> Option<(u32, u32)> {
        self.sizes.get(media).copied()
    }
}

struct PlanBuilder<'e, 'a> {
    eval: &'e CutEval<'a>,
    t: f64,
    ops: Vec<DrawOp>,
    /// (node, texture size) → its slot, so a node wired twice draws once.
    memo: HashMap<(String, (u32, u32)), Option<Slot>>,
    unresolved: Vec<String>,
}

impl PlanBuilder<'_, '_> {
    fn push(&mut self, node: &CutNode, size: (u32, u32), kind: DrawKind) -> Option<Slot> {
        self.ops.push(DrawOp { node: node.id.clone(), size, kind });
        Some(self.ops.len() - 1)
    }

    /// The slot holding `id`'s picture at time `t` in a `size` texture.
    fn build(&mut self, id: &str, size: (u32, u32)) -> Option<Slot> {
        let key = (id.to_string(), size);
        if let Some(slot) = self.memo.get(&key) {
            return *slot;
        }
        // A cycle cannot load; the memo entry also stops re-entry.
        self.memo.insert(key.clone(), None);
        let slot = self.build_node(id, size);
        self.memo.insert(key, slot);
        slot
    }

    /// The pixel size a node's picture has of its own: its source's for a
    /// clip or still, passed through effects, the first known one of a
    /// stack's layers or a transition's inputs. What a Reframe crops in.
    fn native_size(&self, id: &str, depth: usize) -> Option<(u32, u32)> {
        let eval = self.eval;
        if depth > eval.doc.nodes.len() + eval.doc.generates.len() {
            return None;
        }
        if eval.doc.graphic(id).is_some() {
            // A graphic is drawn at whatever size it is asked for.
            return None;
        }
        if let Some(gen) = eval.doc.generate(id) {
            let take = gen.chosen().and_then(|take| eval.source_size(&MediaRef::Asset(take.video.clone())));
            return take.or_else(|| gen.input.as_ref().and_then(|wire| self.native_size(&wire.node, depth + 1)));
        }
        let node = eval.node(id)?;
        let wired = |wire: &Option<Wire>| wire.as_ref().and_then(|wire| self.native_size(&wire.node, depth + 1));
        match &node.kind {
            CutNodeKind::Clip { .. } if node.kind.nested_edit().is_some() => {
                let child = eval.nested.get(node.kind.nested_edit()?)?;
                Some((child.doc.output.width, child.doc.output.height))
            }
            CutNodeKind::Clip { src, .. } | CutNodeKind::Still { src, .. } => eval.source_size(src),
            CutNodeKind::Fx { input, .. } => wired(input),
            CutNodeKind::Transition { a, b, .. } => wired(a).or_else(|| wired(b)),
            CutNodeKind::Stack { layers } => layers.iter().find_map(|(wire, _)| self.native_size(&wire.node, depth + 1)),
            CutNodeKind::Reframe { .. } => Some((eval.doc.output.width, eval.doc.output.height)),
            CutNodeKind::Title { .. } | CutNodeKind::AudioClip { .. } | CutNodeKind::VoiceOver { .. } | CutNodeKind::Subtitles { .. } | CutNodeKind::AppView { .. } | CutNodeKind::Camera(_) | CutNodeKind::Code(_) | CutNodeKind::Foley { .. } | CutNodeKind::Output { .. } => None,
        }
    }

    /// A Generate: its chosen take stretched over its span, drawn
    /// like a clip's source; its input while it has no take, and outside
    /// its span.
    fn build_generate(&mut self, gen: &crate::generate::GenerateNode, size: (u32, u32)) -> Option<Slot> {
        let eval = self.eval;
        let t = self.t;
        let take = gen.chosen().filter(|_| gen.active(t));
        let Some(take) = take else {
            let input = gen.input.as_ref()?.node.clone();
            return self.build(&input, size);
        };
        let media = MediaRef::Asset(take.video.clone());
        let rects = eval.source_size(&media).map(|source| fit_rects(source, size, gen.fit));
        let time = gen.take_time(take, t);
        let kind = DrawKind::Source {
            media,
            still: false,
            source_time: Some(time),
            source_ticks: crate::generate::ticks(time),
            fit: gen.fit,
            src_rect: rects.map(|rects| rects.0),
            dst_rect: rects.map(|rects| rects.1),
            opacity: 1.0,
            speed: 1.0,
        };
        self.ops.push(DrawOp { node: gen.id.clone(), size, kind });
        Some(self.ops.len() - 1)
    }

    fn build_node(&mut self, id: &str, size: (u32, u32)) -> Option<Slot> {
        let eval = self.eval;
        if let Some(gen) = eval.doc.generate(id) {
            return self.build_generate(gen, size);
        }
        if let Some(graphic) = eval.doc.graphic(id) {
            let t = self.t;
            if !graphic.active(t) {
                return None;
            }
            let local = graphic.local(t);
            let kind = DrawKind::Graphic {
                src: graphic.src.clone(),
                params: graphic.params.clone(),
                local_time: local,
                offset: t - local,
                bpm: eval.doc.bpm,
                fit: graphic.fit,
                opacity: graphic.opacity.at1(local).clamp(0.0, 1.0),
            };
            self.ops.push(DrawOp { node: graphic.id.clone(), size, kind });
            return Some(self.ops.len() - 1);
        }
        let node = eval.node(id)?;
        let t = self.t;
        if let (CutNodeKind::Transition { a, b, .. }, Some(span)) = (&node.kind, node.span) {
            // Outside its span a transition is its first input before and
            // its second after, so `Transition{a b span}` over the overlap
            // of two clips plays a, then the transition, then b.
            if t < span.start {
                return self.build(&a.as_ref()?.node, size);
            }
            if t >= span.end() {
                return self.build(&b.as_ref()?.node, size);
            }
        }
        if !node.active(t) {
            return None;
        }
        match &node.kind {
            CutNodeKind::Clip { src: MediaRef::MissingOptional(_), .. } | CutNodeKind::Still { src: MediaRef::MissingOptional(_), .. } => None,
            // A compound clip: the nested cut's plan at the clip's source
            // time, its ops appended (slots shifted, nodes named by path),
            // then its picture placed by `fit` like any source's.
            CutNodeKind::Clip { fit, .. } if node.kind.nested_edit().is_some() => {
                let Some((child, tc)) = eval.nested_at(node, t) else {
                    if !eval.nested.contains_key(node.kind.nested_edit()?) {
                        self.unresolved.push(node.id.clone());
                    }
                    return None;
                };
                let plan = child.frame_plan(tc);
                self.unresolved.extend(plan.unresolved.iter().map(|inner| format!("{}/{inner}", node.id)));
                let result = plan.result?;
                let offset = self.ops.len();
                // The nested cut's captions are not burned into its picture:
                // blanked (an empty Stack keeps the slots), and drawn over
                // the placed picture by this cut when the clip shows them.
                for op in plan.ops {
                    let kind = match op.kind {
                        DrawKind::Text { karaoke: Some(_), .. } => DrawKind::Stack { layers: Vec::new() },
                        kind => shift_slots(kind, offset),
                    };
                    self.ops.push(DrawOp { node: format!("{}/{}", node.id, op.node), size: op.size, kind });
                }
                let (crop, dst_rect) = fit_rects(plan.size, size, *fit);
                let placed = self.push(node, size, DrawKind::Reframe { input: result + offset, crop, dst_rect })?;
                let captions = eval.nested_subtitles(node, t);
                if captions.is_empty() {
                    return Some(placed);
                }
                let mut layers = vec![(placed, Blend::Normal)];
                for frame in captions {
                    self.ops.push(DrawOp {
                        node: frame.node.clone(),
                        size,
                        kind: DrawKind::Text {
                            text: frame.text,
                            position: [frame.anchor[0] * size.0 as f64, frame.anchor[1] * size.1 as f64],
                            font_size: frame.font_size * size.1 as f64 / eval.doc.output.height.max(1) as f64,
                            style: frame.style,
                            local_time: node.local(t),
                            karaoke: Some(frame.karaoke),
                        },
                    });
                    layers.push((self.ops.len() - 1, Blend::Normal));
                }
                self.push(node, size, DrawKind::Stack { layers })
            }
            CutNodeKind::Clip { src, fit, .. } | CutNodeKind::Still { src, fit, .. } => {
                let still = matches!(node.kind, CutNodeKind::Still { .. });
                let rects = eval.source_size(src).map(|source| fit_rects(source, size, *fit));
                let kind = DrawKind::Source {
                    media: src.clone(),
                    still,
                    source_time: if still { None } else { eval.source_time(node, t) },
                    source_ticks: if still { None } else { eval.source_ticks(node, t) },
                    fit: *fit,
                    src_rect: rects.map(|rects| rects.0),
                    dst_rect: rects.map(|rects| rects.1),
                    opacity: eval.opacity(node, t),
                    speed: if still { 0.0 } else { eval.clip_speed(node, t) },
                };
                self.push(node, size, kind)
            }
            // A title is the built-in "title" Motion document, at
            // the texture's own size.
            CutNodeKind::Title { text, anchor, font_size, .. } => {
                let local = node.local(t);
                let kind = DrawKind::Graphic {
                    src: crate::graphic::GraphicSrc::Builtin("title".into()),
                    params: crate::graphic::title_params(text, *anchor, font_size.at1(local), size.0, size.1),
                    local_time: local,
                    offset: t - local,
                    bpm: eval.doc.bpm,
                    fit: Fit::None,
                    opacity: 1.0,
                };
                self.push(node, size, kind)
            }
            CutNodeKind::Fx { input, effect, params, named_params, .. } => {
                let input = input.as_ref().and_then(|wire| self.build(&wire.node, size));
                let local = node.local(t);
                let kind = DrawKind::Effect {
                    effect: effect.clone(),
                    input,
                    local_time: eval.local_time(node, t),
                    beat: eval.beat(t),
                    params: std::array::from_fn(|i| params[i].at1(local)),
                    named: named_params.iter().map(|(name, value)| (name.clone(), value.at1(local))).collect(),
                };
                self.push(node, size, kind)
            }
            CutNodeKind::Transition { a, b, effect, params, effect_asset, .. } => {
                let a = a.as_ref().and_then(|wire| self.build(&wire.node, size));
                let b = b.as_ref().and_then(|wire| self.build(&wire.node, size));
                let local = node.local(t);
                let mix = eval.mix(node, t);
                let kind = DrawKind::Transition {
                    effect: effect.clone(),
                    a,
                    b,
                    mix,
                    local_time: eval.local_time(node, t),
                    beat: eval.beat(t),
                    params: [params[0].at1(local), params[1].at1(local), params[2].at1(local), mix],
                    effect_asset: effect_asset.clone(),
                };
                self.push(node, size, kind)
            }
            CutNodeKind::Stack { layers } => {
                let layers = layers.iter()
                    .filter_map(|(wire, blend)| self.build(&wire.node, size).map(|slot| (slot, *blend)))
                    .collect::<Vec<_>>();
                if layers.is_empty() {
                    return None;
                }
                self.push(node, size, DrawKind::Stack { layers })
            }
            CutNodeKind::Reframe { input, .. } => {
                let input = &input.as_ref()?.node;
                // The input is drawn at its own pixel size so the crop is in
                // source pixels; without that size there is nothing exact
                // to crop, and the plan says so.
                let Some(native) = self.native_size(input, 0) else {
                    self.unresolved.push(node.id.clone());
                    return None;
                };
                let input = self.build(input, native)?;
                let crop = eval.crop(node, t, native)?;
                if !(crop.w > 0.0 && crop.h > 0.0) {
                    return None;
                }
                let (tw, th) = (size.0 as f64, size.1 as f64);
                let aspect = crop.w / crop.h;
                let (w, h) = if aspect > tw / th { (tw, tw / aspect) } else { (th * aspect, th) };
                let dst_rect = Rect::new((tw - w) * 0.5, (th - h) * 0.5, w, h);
                self.push(node, size, DrawKind::Reframe { input, crop, dst_rect })
            }
            CutNodeKind::Subtitles { .. } => {
                let frame = eval.subtitle_frame(node, t)?;
                let kind = DrawKind::Text {
                    text: frame.text,
                    position: [frame.anchor[0] * size.0 as f64, frame.anchor[1] * size.1 as f64],
                    font_size: frame.font_size * size.1 as f64 / eval.doc.output.height.max(1) as f64,
                    style: frame.style,
                    local_time: node.local(t),
                    karaoke: Some(frame.karaoke),
                };
                self.push(node, size, kind)
            }
            CutNodeKind::AppView { app, fit, rect } => self.push(node, size, DrawKind::App { app: app.clone(), fit: *fit, rect: *rect }),
            CutNodeKind::Camera(spec) => self.push(node, size, DrawKind::Camera { spec: spec.clone() }),
            CutNodeKind::Code(spec) => self.push(node, size, DrawKind::Code { label: spec.file.clone(), fit: spec.fit, rect: spec.rect }),
            CutNodeKind::AudioClip { .. } | CutNodeKind::VoiceOver { .. } | CutNodeKind::Foley { .. } | CutNodeKind::Output { .. } => None,
        }
    }
}

/// `kind` with every slot it reads moved by `by`.
fn shift_slots(kind: DrawKind, by: usize) -> DrawKind {
    match kind {
        DrawKind::Effect { effect, input, local_time, beat, params, named } => DrawKind::Effect { effect, input: input.map(|slot| slot + by), local_time, beat, params, named },
        DrawKind::Transition { effect, a, b, mix, local_time, beat, params, effect_asset } => {
            DrawKind::Transition { effect, a: a.map(|slot| slot + by), b: b.map(|slot| slot + by), mix, local_time, beat, params, effect_asset }
        }
        DrawKind::Stack { layers } => DrawKind::Stack { layers: layers.into_iter().map(|(slot, blend)| (slot + by, blend)).collect() },
        DrawKind::Reframe { input, crop, dst_rect } => DrawKind::Reframe { input: input + by, crop, dst_rect },
        other @ (DrawKind::Source { .. } | DrawKind::Text { .. } | DrawKind::Graphic { .. } | DrawKind::App { .. } | DrawKind::Camera { .. } | DrawKind::Code { .. }) => other,
    }
}

/// Source and destination rectangles placing a `source`-sized picture in a
/// `target`-sized texture (the clip's `fit`). Equal sizes are always 1:1.
/// `fit_rects` into the part `rect` (`[x, y, w, h]`, fractions of `target`)
/// of the target; None is the whole of it.
pub fn place_rects(source: (u32, u32), target: (u32, u32), fit: Fit, rect: Option<[f64; 4]>) -> (Rect, Rect) {
    let Some([x, y, w, h]) = rect else { return fit_rects(source, target, fit) };
    let (tw, th) = (target.0 as f64, target.1 as f64);
    let part = ((tw * w).round().max(1.0) as u32, (th * h).round().max(1.0) as u32);
    let (src, dst) = fit_rects(source, part, fit);
    (src, Rect::new(dst.x + (tw * x).round(), dst.y + (th * y).round(), dst.w, dst.h))
}

pub fn fit_rects(source: (u32, u32), target: (u32, u32), fit: Fit) -> (Rect, Rect) {
    let (sw, sh) = (source.0 as f64, source.1 as f64);
    let (tw, th) = (target.0 as f64, target.1 as f64);
    let full_source = Rect::new(0.0, 0.0, sw, sh);
    let full_target = Rect::new(0.0, 0.0, tw, th);
    if source == target {
        return (full_source, full_target);
    }
    match fit {
        Fit::Fill => {
            let scale = (tw / sw).max(th / sh);
            let (w, h) = (tw / scale, th / scale);
            (Rect::new((sw - w) * 0.5, (sh - h) * 0.5, w, h), full_target)
        }
        Fit::Fit => {
            let scale = (tw / sw).min(th / sh);
            let (w, h) = (sw * scale, sh * scale);
            (full_source, Rect::new((tw - w) * 0.5, (th - h) * 0.5, w, h))
        }
        Fit::None => {
            // 1:1 centred; whatever overhangs the texture is cropped away.
            let (w, h) = (sw.min(tw), sh.min(th));
            (Rect::new((sw - w) * 0.5, (sh - h) * 0.5, w, h), Rect::new((tw - w) * 0.5, (th - h) * 0.5, w, h))
        }
    }
}

/// Edit seconds per piece a speed ramp's sound is mixed in
/// ([`CutEval::audio_plan`]): each piece plays at its mean speed and lands
/// exactly where the ramp's integral puts its ends. 5 ms: the speed
/// changes by at most a few hundredths within one at any sane ramp.
pub const RAMP_STEP: f64 = 0.005;

/// `∫ ease(s) ds` over `[0, u]` for `u` in `0..=1`: each ease is a
/// polynomial of at most second degree on its pieces (ease in-out on each
/// half), so this is the exact antiderivative. Hold stays at its first
/// value until the key (its jump has no area).
fn ease_integral(ease: Ease, u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    match ease {
        Ease::Linear => u * u * 0.5,
        Ease::EaseIn => u * u * u / 3.0,
        Ease::EaseOut => u + ((1.0 - u).powi(3) - 1.0) / 3.0,
        Ease::EaseInOut => {
            if u <= 0.5 {
                2.0 * u * u * u / 3.0
            } else {
                1.0 / 12.0 + (u - 0.5) + 2.0 / 3.0 * ((1.0 - u).powi(3) - 0.125)
            }
        }
        Ease::Hold => 0.0,
    }
}

/// `∫ keys(τ) dτ` over `[a, b]` (any order): the constant first value
/// before the first key, the last after the last, and each segment's eased
/// interpolation integrated exactly ([`ease_integral`]).
pub fn keys_integral(keys: &Keys<1>, a: f64, b: f64) -> f64 {
    if b < a {
        return -keys_integral(keys, b, a);
    }
    let points = &keys.points;
    let Some(first) = points.first() else { return 0.0 };
    let last = &points[points.len() - 1];
    let mut sum = 0.0;
    // Before the first key and after the last: constants.
    if a < first.t {
        sum += (b.min(first.t) - a) * first.v[0];
    }
    if b > last.t {
        sum += (b - a.max(last.t)) * last.v[0];
    }
    for pair in points.windows(2) {
        let (p, q) = (&pair[0], &pair[1]);
        let (lo, hi) = (a.max(p.t), b.min(q.t));
        if hi <= lo {
            continue;
        }
        let len = q.t - p.t;
        let (u0, u1) = ((lo - p.t) / len, (hi - p.t) / len);
        let delta = q.v[0] - p.v[0];
        sum += len * (p.v[0] * (u1 - u0) + delta * (ease_integral(q.ease, u1) - ease_integral(q.ease, u0)));
    }
    sum
}

/// Source seconds a clip plays in its first `local` seconds: `local *
/// speed`, or the exact integral of its speed ramp over `[0, local]`.
/// Strictly increasing in `local` for a ramp of positive speeds (the loader
/// refuses others), and C1 wherever the ramp is continuous (any ease but
/// `@hold`).
pub fn speed_offset(speed: f64, curve: Option<&Animated<1>>, local: f64) -> f64 {
    match curve {
        None => local * speed,
        Some(Animated::Const([value])) => local * value,
        Some(Animated::Keys(keys)) => keys_integral(keys, 0.0, local),
    }
}

/// The inverse of [`speed_offset`]: the local time at which the clip has
/// played `offset` source seconds. A ramp is solved segment by segment by
/// bisection on its (monotone) integral, to a few ulps.
pub fn speed_local(speed: f64, curve: Option<&Animated<1>>, offset: f64) -> f64 {
    let keys = match curve {
        None => return offset / speed,
        Some(Animated::Const([value])) => return offset / value,
        Some(Animated::Keys(keys)) => keys,
    };
    let points = &keys.points;
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return offset / speed };
    if !offset.is_finite() || !(first.v[0] > 0.0) || !(last.v[0] > 0.0) {
        return offset / speed;
    }
    // Where the offset lies: before the first key, in a segment, or after
    // the last, all measured from local 0.
    let at_first = keys_integral(keys, 0.0, first.t);
    if offset <= at_first {
        return first.t + (offset - at_first) / first.v[0];
    }
    let mut below = at_first;
    for pair in points.windows(2) {
        let above = below + keys_integral(keys, pair[0].t, pair[1].t);
        if offset <= above {
            let (mut lo, mut hi) = (pair[0].t, pair[1].t);
            for _ in 0..200 {
                let mid = 0.5 * (lo + hi);
                if mid <= lo || mid >= hi {
                    break;
                }
                if below + keys_integral(keys, pair[0].t, mid) < offset {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            return 0.5 * (lo + hi);
        }
        below = above;
    }
    last.t + (offset - below) / last.v[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "ast_yqzlg4xa4mbgpzs6e2qsuqwhsu";
    const A_REV: &str = "arev_5ab3f998fd4a7b6860a9337b9924be40ad341d12276e341079ce2093539c715f";

    fn cut(nodes: &str, list: &str, output: &str) -> Result<CutDoc, Vec<Diagnostic>> {
        CutDoc::load(&format!(
            "use mod.flow.*\nuse mod.cut.*\n{nodes}\nFlow{{\n kind: @cut\n output: {{width: 64 height: 36 fps: 30 {output}}}\n duration: 4.0\n {list}\n}}\n"
        ))
    }

    #[test]
    fn blend_parses_all_19_w3c_modes() {
        assert_eq!(Blend::ALL.len(), 19);
        for blend in Blend::ALL {
            assert_eq!(Blend::from_id(blend.id()), Some(blend), "{blend:?} round-trips `@{}`", blend.id());
        }
        // The four modes cuts always had keep their spellings.
        assert_eq!(["normal", "add", "screen", "multiply"].map(|id| Blend::from_id(id)), [Some(Blend::Normal), Some(Blend::Add), Some(Blend::Screen), Some(Blend::Multiply)]);
        // A Stack of 19 layers, one per mode, in W3C order.
        let clips: String = (0..19).map(|i| format!("let c{i} = Clip{{src: asset(\"{A}\", \"{A_REV}\")}}\n")).collect();
        let layers = (0..19).map(|i| format!("c{i}.out(@frame)")).collect::<Vec<_>>().join(", ");
        let blends = Blend::ALL.iter().map(|blend| format!("@{}", blend.id())).collect::<Vec<_>>().join(", ");
        let nodes = format!("{clips}let s = Stack{{layers: [{layers}] blend: [{blends}]}}\nlet out = CutOutput{{frame: s.out(@frame)}}");
        let list = (0..19).map(|i| format!("c{i}")).collect::<Vec<_>>().join(", ");
        // 19 clips at once is over the decoder limit; the blends still load.
        let diags = cut(&nodes, &format!("{list}, s, out"), "").err().unwrap_or_default();
        assert!(diags.iter().all(|diag| diag.kind == DiagnosticKind::TooManyClips), "{diags:#?}");
        let stills: String = (0..19).map(|i| format!("let c{i} = Still{{src: asset(\"{A}\", \"{A_REV}\")}}\n")).collect();
        let doc = cut(&nodes.replace(&clips, &stills), &format!("{list}, s, out"), "").unwrap_or_else(|diags| panic!("{diags:#?}"));
        let Some(CutNodeKind::Stack { layers }) = doc.node("s").map(|node| &node.kind) else { panic!("no stack") };
        assert_eq!(layers.iter().map(|(_, blend)| *blend).collect::<Vec<_>>(), Blend::ALL.to_vec(), "every mode parses, in order");
        // The plan carries each layer's mode to the compositor.
        let mut eval = CutEval::new(&doc);
        eval.set_source_size(MediaRef::Asset(AssetRef { id: A.into(), rev: A_REV.into() }), 64, 36);
        let plan = eval.frame_plan(1.0);
        let Some(DrawKind::Stack { layers }) = plan.result.map(|slot| &plan.ops[slot].kind) else { panic!("{plan:#?}") };
        assert_eq!(layers.iter().map(|(_, blend)| *blend).collect::<Vec<_>>(), Blend::ALL.to_vec());
        // An unknown mode is a diagnostic that names the modes.
        let bad = format!("{stills}let s = Stack{{layers: [c0.out(@frame)] blend: [@vivid_light]}}\nlet out = CutOutput{{frame: s.out(@frame)}}");
        let diags = cut(&bad, &format!("{list}, s, out"), "").expect_err("refused");
        assert!(diags.iter().any(|diag| diag.kind == DiagnosticKind::InvalidParam && diag.message.contains("@color_dodge")), "{diags:#?}");
    }

    #[test]
    fn clip_speed_curve_integrates_monotonically_for_speed_ramp() {
        let ramp = "keys([0.0, 1.0], [1.0, 0.25, @ease_in_out], [2.0, 4.0, @ease_in], [2.5, 4.0], [3.0, 1.0, @ease_out])";
        let nodes = format!("let a = Clip{{src: asset(\"{A}\", \"{A_REV}\") in: 2.0 span: [0.5, 3.0] speed: {ramp} audio: true}}\nlet out = CutOutput{{frame: a.out(@frame) audio: [conn(1, a.out(@audio))]}}");
        let doc = cut(&nodes, "a, out", "").unwrap_or_else(|diags| panic!("{diags:#?}"));
        let node = doc.node("a").unwrap();
        let CutNodeKind::Clip { speed, speed_curve: Some(curve), .. } = &node.kind else { panic!("{:?}", node.kind) };
        let eval = CutEval::new(&doc);
        // Simpson's rule on a fine grid against the exact integral.
        let simpson = |b: f64| {
            let n = 20_000;
            let h = b / n as f64;
            let f = |x: f64| curve.at1(x);
            (0..=n).map(|i| f(i as f64 * h) * if i == 0 || i == n { 1.0 } else if i % 2 == 1 { 4.0 } else { 2.0 }).sum::<f64>() * h / 3.0
        };
        for local in [0.25, 0.8, 1.0, 1.6, 2.2, 2.75, 3.0] {
            let exact = eval.source_time(node, 0.5 + local).unwrap() - 2.0;
            assert!((exact - simpson(local)).abs() < 1e-6, "∫ to {local}: {exact} vs {}", simpson(local));
        }
        assert!((speed - simpson(3.0) / 3.0).abs() < 1e-6, "`speed` is the ramp's mean: {speed}");
        // Strictly increasing, its slope the speed (C1: no kinks).
        let mut last = f64::NEG_INFINITY;
        for i in 0..=3000 {
            let t = 0.5 + i as f64 * 0.001;
            let s = eval.source_time(node, t).unwrap();
            assert!(s > last, "source time moves forward at {t}");
            last = s;
            let h = 1e-6;
            let slope = (eval.source_time(node, t + h).unwrap() - eval.source_time(node, t - h).unwrap()) / (2.0 * h);
            assert!((slope - eval.clip_speed(node, t)).abs() < 1e-4, "slope {slope} at {t}");
            // The inverse lands back on the time.
            let back = 0.5 + eval.clip_local(node, s - 2.0);
            assert!((back - t).abs() < 1e-9, "inverse at {t}: {back}");
        }
        // The plan's frame time and speed follow the ramp.
        let plan = eval.frame_plan(1.5);
        let Some(DrawKind::Source { source_time: Some(time), speed: at_speed, .. }) = plan.result.map(|slot| &plan.ops[slot].kind) else { panic!("{plan:#?}") };
        assert!((time - eval.source_time(node, 1.5).unwrap()).abs() < 1e-12 && (*at_speed - 0.25).abs() < 1e-12, "{time} {at_speed}");
        // The sound plays in pieces that meet exactly: each piece's end is
        // the next one's start, in edit and in source time.
        let audio = eval.audio_plan(0.4, 3.6);
        assert!(audio.segments.len() > 100, "{} pieces: {:?}", audio.segments.len(), audio.segments.first());
        assert!(audio.segments.iter().all(|segment| segment.ramped), "every piece is part of the ramp");
        for pair in audio.segments.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            assert_eq!(a.t1, b.t0);
            let end = a.source_t0.unwrap() + (a.t1 - a.t0) * a.speed;
            assert!((end - b.source_t0.unwrap()).abs() < 1e-9, "{end} vs {:?}", b.source_t0);
        }
        // tween(from, to) over the span loads as two keys.
        let tween = format!("let a = Clip{{src: asset(\"{A}\", \"{A_REV}\") span: [0.0, 2.0] speed: tween(0.5, 2.0)}}\nlet out = CutOutput{{frame: a.out(@frame)}}");
        let doc = cut(&tween, "a, out", "").unwrap_or_else(|diags| panic!("{diags:#?}"));
        let Some(CutNodeKind::Clip { speed, speed_curve: Some(Animated::Keys(keys)), .. }) = doc.node("a").map(|node| &node.kind) else { panic!() };
        assert_eq!((keys.points[1].t, keys.points[1].v, keys.points[1].ease), (2.0, [2.0], Ease::EaseInOut));
        assert!((speed - 1.25).abs() < 1e-12, "a symmetric ease's mean is the middle: {speed}");
        // A ramp through zero or below is refused; a plain speed is as it was.
        let stop = format!("let a = Clip{{src: asset(\"{A}\", \"{A_REV}\") span: [0.0, 2.0] speed: keys([0.0, 1.0], [1.0, 0.0])}}\nlet out = CutOutput{{frame: a.out(@frame)}}");
        assert!(cut(&stop, "a, out", "").unwrap_err().iter().any(|diag| diag.message.contains("positive speeds")));
        let plain = format!("let a = Clip{{src: asset(\"{A}\", \"{A_REV}\") in: 1.0 span: [1.0, 2.0] speed: 2.0}}\nlet out = CutOutput{{frame: a.out(@frame)}}");
        let doc = cut(&plain, "a, out", "").unwrap();
        let eval = CutEval::new(&doc);
        let node = doc.node("a").unwrap();
        assert_eq!(eval.source_time(node, 1.7), Some(1.0 + (1.7 - 1.0) * 2.0));
        assert!(matches!(node.kind, CutNodeKind::Clip { speed_curve: None, .. }));
    }
}
