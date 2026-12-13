//! BATCH: songs written at once. The pane's form (or the chat's
//! `score_batch`: a prompt, style markers and a length make five songs at
//! once, `makepad-music-iter`) starts them; each is written by the model as a
//! whole Score and rendered as it arrives, so the first can be heard while
//! the rest come, and the pane (and the chat) says as each finishes. A song opens in the
//! desk like any score (it plays on the transport, its code shows). The
//! person rates aspects of each (up, down or not at all) and comments here
//! (selecting a song is the rating's target); `score_learn` has the model
//! work out why and rewrite MUSIC-AGENTS.md's learned rules, which the next
//! batch reads. Every batch, its ratings and the rule changes go to a log.

use super::tabs::DrawSeg;
use makepad_music_iter::batch::{self, Batch, Learned, Run, State, ASPECTS};
use makepad_music_iter::gen::{Request, TurnMonitor};
use super::{Cue, Desk};
use crate::library::Document;
use crate::writer::AiWriter;
use makepad_strict_json::Value;
use makepad_widgets::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*
    let stage = mod.stage

    mod.widgets.MusicChipsBase = #(MusicChips::register_widget(vm))
    mod.widgets.MusicChips = set_type_default() do mod.widgets.MusicChipsBase{
        width: Fill height: Fit
        draw_text +: {max_lines: 1 text_overflow: TextOverflow.Ellipsis color: stage.label text_style: theme.font_regular{font_size: 8}}
        draw_head +: {max_lines: 1 text_overflow: TextOverflow.Ellipsis color: stage.secondary text_style: theme.font_bold{font_size: 7.5}}
    }
    mod.widgets.MusicSongsBase = #(MusicSongs::register_widget(vm))
    mod.widgets.MusicSongs = set_type_default() do mod.widgets.MusicSongsBase{
        width: Fill height: 40
        draw_text +: {max_lines: 1 text_overflow: TextOverflow.Ellipsis color: stage.muted text_style: theme.font_regular{font_size: 8}}
        draw_title +: {max_lines: 1 text_overflow: TextOverflow.Ellipsis color: stage.text_hi text_style: theme.font_bold{font_size: 9}}
        empty_text: "Describe the songs, then choose Generate."
    }
}

/// Chip states: off, on (a marker; an aspect liked), down (an aspect
/// disliked).
pub const OFF: u8 = 0;
pub const ON: u8 = 1;
pub const DOWN: u8 = 2;

#[derive(Clone, Debug, Default)]
pub enum ChipsAction {
    #[default]
    None,
    /// Chip index, its new state.
    Set(usize, u8),
}

/// Toggle chips that wrap: style markers (groups with a heading each), or
/// aspects that cycle off → up → down.
#[derive(Script, ScriptHook, Widget)]
pub struct MusicChips {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_bg: DrawSeg,
    #[live]
    draw_box: DrawSeg,
    #[live]
    draw_text: DrawText,
    #[live]
    draw_head: DrawText,
    /// (group heading, chip labels); one flat index over all chips.
    #[rust]
    groups: Vec<(String, Vec<String>)>,
    #[rust]
    states: Vec<u8>,
    /// Aspects: a press cycles through down too.
    #[rust]
    tri: bool,
    #[rust]
    rects: Vec<Rect>,
    #[rust]
    hover: Option<usize>,
    #[rust]
    area: Area,
}

const CHIP_H: f64 = 20.0;
const LEFT: Align = Align { x: 0.0, y: 0.5 };
const CENTER: Align = Align { x: 0.5, y: 0.5 };
const CHIP_GAP: f64 = 4.0;
const CHIP_PAD: f64 = 6.0;

impl MusicChips {
    pub fn set_chips(&mut self, cx: &mut Cx, groups: Vec<(String, Vec<String>)>, states: Vec<u8>, tri: bool) {
        if groups != self.groups || states != self.states || tri != self.tri {
            self.groups = groups;
            self.states = states;
            self.tri = tri;
            self.redraw(cx);
        }
    }
}

impl Widget for MusicChips {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let origin = self.area.rect(cx).pos;
        let at = |rects: &[Rect], p: DVec2| rects.iter().position(|r| r.contains(p - origin));
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(fe) | Hit::FingerHoverOver(fe) => {
                let hover = at(&self.rects, fe.abs);
                cx.set_cursor(if hover.is_some() { MouseCursor::Hand } else { MouseCursor::Default });
                if hover != self.hover {
                    self.hover = hover;
                    self.redraw(cx);
                }
            }
            Hit::FingerHoverOut(_) => {
                self.hover = None;
                self.redraw(cx);
            }
            Hit::FingerUp(fe) if fe.is_over && fe.is_primary_hit() && fe.was_tap() => {
                if let Some(i) = at(&self.rects, fe.abs) {
                    let state = self.states.get(i).copied().unwrap_or(OFF);
                    let next = match (state, self.tri) {
                        (OFF, _) => ON,
                        (ON, true) => DOWN,
                        _ => OFF,
                    };
                    if let Some(s) = self.states.get_mut(i) {
                        *s = next;
                    }
                    self.redraw(cx);
                    cx.widget_action(self.uid, ChipsAction::Set(i, next));
                }
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let p = makepad_look::palette::get(cx);
        self.draw_bg.fill = Vec4f::from_u32(p.panel);
        self.draw_bg.edge = self.draw_bg.fill;
        self.draw_bg.begin(cx, walk, Layout { spacing: CHIP_GAP, ..Layout::flow_down() });
        let inner = cx.turtle().inner_rect();
        self.rects.clear();
        // Keep the aspect chips in place while cycling a rating.
        let prefix = if self.tri { makepad_widgets::badge::advance(&self.draw_text, cx, "+ ") } else { 0.0 };
        for (head, chips) in &self.groups {
            cx.begin_turtle(Walk::fill_fit(), Layout { spacing: CHIP_GAP, wrap_spacing: CHIP_GAP, align: LEFT, ..Layout::flow_right_wrap() });
            if !head.is_empty() {
                let w = makepad_widgets::badge::advance(&self.draw_head, cx, head) + 2.0;
                let label = cx.walk_turtle(Walk::fixed(w.min(inner.size.x), CHIP_H));
                let line = Walk::fixed(label.size.x, 11.0).with_abs_pos(label.pos + dvec2(0.0, 4.5));
                self.draw_head.draw_walk_with_wrap(cx, line, LEFT, false, head);
            }
            for label in chips {
                let i = self.rects.len();
                let state = self.states.get(i).copied().unwrap_or(OFF);
                let width = makepad_widgets::badge::advance(&self.draw_text, cx, label) + 2.0 * CHIP_PAD + prefix;
                let chip = cx.walk_turtle(Walk::fixed(width.min(inner.size.x), CHIP_H));
                let (fill, ink) = match state {
                    ON if self.tri => (p.accent_wash, p.found),
                    ON => (p.accent_wash, p.accent),
                    DOWN => (p.danger_wash, p.danger),
                    _ if self.hover == Some(i) => (p.control_hover, p.text_hi),
                    _ => (p.well, p.label),
                };
                self.draw_box.radius = 4.0;
                self.draw_box.fill = Vec4f::from_u32(fill);
                self.draw_box.edge = Vec4f::from_u32(if self.hover == Some(i) { ink } else if state == OFF { p.line } else { fill });
                self.draw_box.draw_abs(cx, chip);
                self.draw_text.color = Vec4f::from_u32(ink);
                let marked;
                let text = if self.tri && state != OFF {
                    marked = format!("{} {label}", if state == ON { "+" } else { "−" });
                    marked.as_str()
                } else { label.as_str() };
                let line = Walk::fixed(chip.size.x, 12.0).with_abs_pos(chip.pos + dvec2(0.0, 4.0));
                self.draw_text.draw_walk_with_wrap(cx, line, CENTER, false, text);
                self.rects.push(Rect { pos: chip.pos - inner.pos, size: chip.size });
            }
            cx.end_turtle();
        }
        self.draw_bg.end(cx);
        self.area = self.draw_bg.area();
        DrawStep::done()
    }
}

#[derive(Clone, Debug, Default)]
pub enum SongsAction {
    #[default]
    None,
    Selected(usize),
    /// Play or Stop, or a double-click on the row.
    Play(usize),
}

/// One song row: its title line, what it is doing or its idea, and the
/// right-hand facts (length, card, ratings).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongRow {
    pub title: String,
    pub detail: String,
    pub facts: String,
    pub playable: bool,
}

/// Rows (the batch's songs, the library's scores and samples), one row
/// each: a click picks one, a double-click plays or opens it.
#[derive(Script, ScriptHook, Widget)]
pub struct MusicSongs {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_bg: DrawSeg,
    #[live]
    draw_box: DrawSeg,
    #[live]
    draw_text: DrawText,
    #[live]
    draw_title: DrawText,
    /// What it says with no rows.
    #[live]
    empty_text: String,
    #[rust]
    rows: Vec<SongRow>,
    #[rust]
    selected: Option<usize>,
    /// The row playing on the transport.
    #[rust]
    playing: Option<usize>,
    #[rust]
    hover: Option<usize>,
    #[rust]
    area: Area,
}

const ROW_H: f64 = 40.0;

fn play_button(row: Rect) -> Rect {
    Rect { pos: row.pos + dvec2(6.0, 8.0), size: dvec2(40.0, 22.0) }
}

impl MusicSongs {
    pub fn set_rows(&mut self, cx: &mut Cx, rows: Vec<SongRow>, selected: Option<usize>, playing: Option<usize>) {
        if rows != self.rows || selected != self.selected || playing != self.playing {
            self.rows = rows;
            self.selected = selected;
            self.playing = playing;
            self.redraw(cx);
        }
    }
}

impl Widget for MusicSongs {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let area = self.area.rect(cx);
        let top = area.pos.y;
        let row = |y: f64, n: usize| {
            let i = ((y - top) / ROW_H).floor();
            (i >= 0.0 && (i as usize) < n).then_some(i as usize)
        };
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(fe) | Hit::FingerHoverOver(fe) => {
                let hover = row(fe.abs.y, self.rows.len());
                cx.set_cursor(if hover.is_some() { MouseCursor::Hand } else { MouseCursor::Default });
                if hover != self.hover {
                    self.hover = hover;
                    self.redraw(cx);
                }
            }
            Hit::FingerHoverOut(_) => {
                self.hover = None;
                self.redraw(cx);
            }
            Hit::FingerDown(fe) if fe.tap_count == 2 && fe.is_primary_hit() => {
                if let Some(i) = row(fe.abs.y, self.rows.len()) {
                    if !self.rows[i].playable {
                        cx.widget_action(self.uid, SongsAction::Play(i));
                    }
                }
            }
            Hit::FingerUp(fe) if fe.is_over && fe.is_primary_hit() && fe.was_tap() => {
                if let Some(i) = row(fe.abs.y, self.rows.len()) {
                    let r = Rect { pos: area.pos + dvec2(0.0, i as f64 * ROW_H), size: dvec2(area.size.x, ROW_H) };
                    if self.rows[i].playable && (play_button(r).contains(fe.abs) || fe.tap_count == 2) {
                        cx.widget_action(self.uid, SongsAction::Play(i));
                    } else if self.selected != Some(i) {
                        self.selected = Some(i);
                        self.redraw(cx);
                        cx.widget_action(self.uid, SongsAction::Selected(i));
                    }
                }
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let p = makepad_look::palette::get(cx);
        let height = (self.rows.len() as f64 * ROW_H).max(ROW_H);
        let rect = cx.walk_turtle(Walk { height: Size::Fixed(height), ..walk });
        self.draw_bg.fill = Vec4f::from_u32(p.panel);
        self.draw_bg.edge = Vec4f::from_u32(p.panel);
        self.draw_bg.draw_abs(cx, rect);
        self.area = self.draw_bg.area();
        if self.rows.is_empty() {
            self.draw_text.color = Vec4f::from_u32(p.muted);
            let line = Walk::fixed((rect.size.x - 16.0).max(0.0), 12.0).with_abs_pos(rect.pos + dvec2(8.0, 12.0));
            self.draw_text.draw_walk(cx, line, LEFT, &self.empty_text);
        }
        for (i, row) in self.rows.iter().enumerate() {
            let r = Rect { pos: rect.pos + dvec2(0.0, i as f64 * ROW_H), size: dvec2(rect.size.x, ROW_H - 2.0) };
            if self.selected == Some(i) || self.hover == Some(i) {
                self.draw_box.radius = 3.0;
                self.draw_box.fill = Vec4f::from_u32(if self.selected == Some(i) { p.accent_wash } else { p.control_hover });
                self.draw_box.edge = self.draw_box.fill;
                self.draw_box.draw_abs(cx, r);
            }
            // The playing row: an accent bar down its left edge.
            if self.playing == Some(i) {
                self.draw_box.radius = 1.0;
                self.draw_box.fill = Vec4f::from_u32(p.accent);
                self.draw_box.edge = self.draw_box.fill;
                self.draw_box.draw_abs(cx, Rect { pos: r.pos + dvec2(1.0, 4.0), size: dvec2(3.0, r.size.y - 8.0) });
            }
            let mut left = 8.0;
            if row.playable {
                let control = play_button(r);
                let playing = self.playing == Some(i);
                let look = p.pick(playing, self.hover == Some(i), p.raised);
                self.draw_box.radius = 4.0;
                self.draw_box.fill = Vec4f::from_u32(look.fill);
                self.draw_box.edge = Vec4f::from_u32(look.edge);
                self.draw_box.draw_abs(cx, control);
                self.draw_text.color = Vec4f::from_u32(if playing { p.accent } else { look.ink });
                let line = Walk::fixed(control.size.x, 12.0).with_abs_pos(control.pos + dvec2(0.0, 5.0));
                self.draw_text.draw_walk(cx, line, CENTER, if playing { "Stop" } else { "Play" });
                left = control.pos.x - r.pos.x + control.size.x + 8.0;
            }
            let width = (r.size.x - left - 8.0).max(0.0);
            let facts_w = (makepad_widgets::badge::advance(&self.draw_text, cx, &row.facts) + 2.0).min(width * 0.55);
            let title_w = if row.facts.is_empty() { width } else { (width - facts_w - 8.0).max(0.0) };
            let title = Walk::fixed(title_w, 14.0).with_abs_pos(r.pos + dvec2(left, 4.0));
            self.draw_title.draw_walk(cx, title, LEFT, &row.title);
            self.draw_text.color = Vec4f::from_u32(p.secondary);
            let detail = Walk::fixed(width, 12.0).with_abs_pos(r.pos + dvec2(left, 21.0));
            self.draw_text.draw_walk(cx, detail, LEFT, &row.detail);
            if !row.facts.is_empty() {
                self.draw_text.color = Vec4f::from_u32(if self.playing == Some(i) { p.accent } else { p.label });
                let facts = Walk::fixed(facts_w, 12.0).with_abs_pos(r.pos + dvec2(left + width - facts_w, 5.0));
                self.draw_text.draw_walk(cx, facts, Align { x: 1.0, y: 0.5 }, &row.facts);
            }
        }
        DrawStep::done()
    }
}

// ------------------------------------------------------------ the mode

/// A card's sub-genre, tempo and key, for a row.
fn concept_line(card: &str) -> Option<String> {
    let field = |key: &str| card.lines().find_map(|l| l.strip_prefix(key)).map(|v| v.trim().to_string());
    Some(format!("{} · {} · {}", field("SUBGENRE:")?, field("TEMPO:")?, field("KEY:")?))
}

/// The default style markers; `chips.txt` beside the batches (one group
/// per line, `heading: a, b, c`) replaces them, and is written the first
/// time so the person can edit it.
const DEFAULT_CHIPS: &str = "genre: house, techno, synthwave, drum & bass, lo-fi hip hop, pop, cinematic, ambient, trance, future bass\n\
mood: bright, dark, melancholic, euphoric, tense, dreamy, playful\n\
energy: low energy, medium energy, high energy\n\
sound: analog synths, piano, strings, guitars, 808s, plucks, choir\n\
vocals: instrumental, sung vocal\n\
tempo: slow, mid-tempo, fast, half-time feel, swung\n";

pub const LENGTHS: [u32; 4] = [15, 30, 60, 120];

/// How many songs a Generate makes.
pub const SONGS: usize = 5;

/// The most songs one `score_batch` makes.
pub const MOST_SONGS: usize = 10;

/// What a batch is asked for: the Generate form's fields, and the
/// `score_batch` tool's arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct BatchSpec {
    pub prompt: String,
    pub markers: Vec<String>,
    pub seconds: u32,
    pub count: usize,
}

/// The tool's arguments as a request: `prompt` (required), `markers`
/// (style marker names), `seconds` (one of [`LENGTHS`], default 30), `count`
/// (1 to [`MOST_SONGS`], default [`SONGS`]).
pub fn batch_spec(args: &Value) -> Result<BatchSpec, String> {
    let prompt = args.get("prompt").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if prompt.is_empty() {
        return Err("give the `prompt`: what the songs are about".into());
    }
    let markers = match args.get("markers") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Arr(list)) => list.iter().filter_map(Value::as_str).map(|m| m.trim().to_string()).filter(|m| !m.is_empty()).collect(),
        Some(_) => return Err("`markers` is a list of style marker names".into()),
    };
    let whole = |key: &str| match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Int(n)) => Ok(Some(*n)),
        Some(Value::F64(n)) if n.fract() == 0.0 => Ok(Some(*n as i64)),
        Some(_) => Err(format!("`{key}` is a whole number")),
    };
    let seconds = match whole("seconds")? {
        None => LENGTHS[1],
        Some(n) if LENGTHS.iter().any(|l| i64::from(*l) == n) => n as u32,
        Some(n) => return Err(format!("`seconds` is one of {LENGTHS:?}, not {n}")),
    };
    let count = match whole("count")? {
        None => SONGS,
        Some(n) if (1..=MOST_SONGS as i64).contains(&n) => n as usize,
        Some(n) => return Err(format!("`count` is 1 to {MOST_SONGS}, not {n}")),
    };
    Ok(BatchSpec { prompt: prompt.to_string(), markers, seconds, count })
}

/// A rating word of `score_rate`: liked, disliked or clear.
pub fn rating_of(word: &str) -> Result<Option<bool>, String> {
    match word {
        "liked" => Ok(Some(true)),
        "disliked" => Ok(Some(false)),
        "clear" => Ok(None),
        other => Err(format!("`{other}` is not liked, disliked or clear")),
    }
}

fn state_word(state: &State) -> &'static str {
    match state {
        State::Waiting => "planning",
        State::Writing { .. } => "writing",
        State::Rendering => "rendering",
        State::Revising => "revising",
        State::Ready => "ready",
        State::Failed(_) => "failed",
    }
}

/// One return point across any number of takes, including an unsaved score.
struct Audition {
    take: u64,
    document: Document,
    source: String,
    beat: f64,
}

#[derive(Default)]
pub struct BatchDesk {
    pub batch: Option<Batch>,
    pub run: Option<Run>,
    /// The batch is in the log (Learn or the next Generate puts it there).
    pub logged: bool,
    pub selected: Option<usize>,
    /// chips.txt: the style markers by group (the set a batch card offers).
    pub chips: Vec<(String, Vec<String>)>,
    pub learning: Option<(Arc<AtomicBool>, FrameJob<Result<Learned, String>>)>,
    monitor: TurnMonitor,
    not_responding: bool,
    pub note: String,
    audition: Option<Audition>,
    /// The take whose Stop button is showing.
    pub(super) playing: Option<usize>,
    pub timer: Timer,
    pub loaded: bool,
    /// Lines for the chat's transcript (a batch started, a song finished).
    pub told: Vec<String>,
    /// Songs whose end the chat was told.
    reported: Vec<bool>,
    /// The pane was filled once.
    pub shown: bool,
    /// The form's style markers (one state per chip of `chips`) and length.
    pub marker_states: Vec<u8>,
    pub length: usize,
}

impl BatchDesk {
    /// First use: the markers and the newest batch.
    pub fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let path = batch::root().join("chips.txt");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            let _ = std::fs::create_dir_all(batch::root());
            let _ = std::fs::write(&path, DEFAULT_CHIPS);
            DEFAULT_CHIPS.to_string()
        });
        self.chips = text
            .lines()
            .filter_map(|l| {
                let (head, rest) = l.split_once(':')?;
                let chips: Vec<String> = rest.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
                (!chips.is_empty()).then(|| (head.trim().to_string(), chips))
            })
            .collect();
        // The form starts with the newest batch's markers.
        self.batch = Batch::latest();
        let on = self.card_markers();
        self.marker_states = self.chips.iter().flat_map(|(_, chips)| chips.iter().map(|c| if on.contains(c) { ON } else { OFF }).collect::<Vec<_>>()).collect();
        self.length = 1;
        self.logged = true;
        if let Some(b) = &self.batch {
            self.note = format!("Batch b{:03}  ·  {}", b.id, b.request.prompt);
        }
    }

    /// The batch card's starting markers: the newest batch's, else the first
    /// style of each group of chips.txt.
    pub fn card_markers(&self) -> Vec<String> {
        match &self.batch {
            Some(b) if !b.request.markers.is_empty() => b.request.markers.clone(),
            _ => self.chips.iter().filter_map(|(_, chips)| chips.first().cloned()).collect(),
        }
    }

    /// The style markers picked on the form.
    pub fn markers_on(&self) -> Vec<String> {
        self.chips.iter().flat_map(|(_, chips)| chips.iter()).zip(&self.marker_states).filter(|(_, s)| **s == ON).map(|(c, _)| c.clone()).collect()
    }

    /// A line for the desk's note and the chat's transcript.
    fn tell(&mut self, line: String) {
        self.note = line.clone();
        self.told.push(line);
    }

    pub fn busy(&self) -> bool {
        self.run.is_some() || self.learning.is_some()
    }

    /// Start a batch (`score_batch`).
    pub fn start(&mut self, cx: &Cx, spec: BatchSpec) -> Result<(), String> {
        if self.run.is_some() {
            return Err("A batch is still being written; Stop it first.".into());
        }
        if self.learning.is_some() {
            return Err("The model is still learning from the last batch.".into());
        }
        if let (Some(b), false) = (&self.batch, self.logged) {
            batch::append_log(b, None);
        }
        let count = spec.count;
        let request = Request { prompt: spec.prompt, markers: spec.markers, seconds: spec.seconds };
        let writer = AiWriter::default();
        let monitor = writer.monitor.clone();
        let label = makepad_music_iter::gen::Writer::label(&writer);
        let pool = cx.task_pool();
        let dispatch = Arc::new(move |work: Box<dyn FnOnce() + Send>| {
            pool.submit(Class::Background, work).map(|job| job.detach()).map_err(|e| e.to_string())
        });
        match Batch::start_on(Arc::new(writer), request, count, None, dispatch, &makepad_score_live::PrepareControl::default()) {
            Ok((b, run)) => {
                self.monitor = monitor;
                self.not_responding = false;
                self.tell(format!("Batch b{:03}: the director plans {count} different songs, then {count} composers write them ({label})…", b.id));
                self.reported = vec![false; count];
                self.batch = Some(b);
                self.run = Some(run);
                self.logged = false;
                self.selected = None;
                self.audition = None;
                self.playing = None;
                Ok(())
            }
            Err(e) => Err(format!("Could not start: {e}")),
        }
    }

    pub fn stop(&mut self) {
        let busy = self.busy();
        if let Some(run) = self.run.take() {
            run.stop();
        }
        if let Some((cancel, job)) = self.learning.take() {
            job.cancel();
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.not_responding = false;
        if busy {
            self.tell("Stopped; the songs that finished stay.".into());
        }
    }

    /// Learn from the batch's ratings (`score_learn`):
    /// the model works on a thread; `poll` takes its answer. An empty
    /// error means there is nothing to say (no batch).
    pub fn start_learning(&mut self, cx: &Cx) -> Result<(), String> {
        let Some(b) = &self.batch else { return Err(String::new()) };
        if self.learning.is_some() {
            return Err("The model is already learning from the ratings.".into());
        }
        if self.run.is_some() {
            return Err("A batch is still being written; wait for it first.".into());
        }
        b.save_ratings();
        let dir = b.dir.clone();
        if b.rated().is_empty() {
            return Err("Rate an aspect of a song (or comment on one) first.".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let writer = AiWriter::default();
        self.monitor = writer.monitor.clone();
        self.not_responding = false;
        let job = cx.task_pool().submit_frame_job(Class::Background, move || {
            let batch = Batch::open(&dir).ok_or("The batch could not be read back.")?;
            batch::learn(&writer, &batch, &flag)
        }).map_err(|e| e.to_string())?;
        self.learning = Some((cancel, job));
        self.tell("Learning: the model is reading the rated songs…".into());
        Ok(())
    }

    /// Progress in; true when the view should change.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut finished = None;
        if let (Some(run), Some(b)) = (self.run.as_mut(), self.batch.as_mut()) {
            changed |= run.poll(b);
            self.reported.resize(b.songs.len(), false);
            for (i, song) in b.songs.iter().enumerate() {
                if self.reported[i] { continue; }
                let line = match &song.state {
                    State::Ready => format!("Song {} is ready: {}{}.", i + 1, if song.title.is_empty() { "Untitled" } else { &song.title }, song.card.as_ref().map_or(String::new(), |c| format!(" (scorecard {:.0})", c.total()))),
                    State::Failed(why) => format!("Song {} failed: {why}", i + 1),
                    _ => continue,
                };
                self.reported[i] = true;
                self.told.push(line);
            }
            if run.done() {
                self.run = None;
                let ready = b.songs.iter().filter(|e| e.state == State::Ready).count();
                finished = Some(format!("Batch b{:03}: {ready} of {} songs ready. Rate them in the results beside the code, then learn from the ratings.", b.id, b.songs.len()));
                changed = true;
            }
        }
        if let Some(line) = finished {
            self.tell(line);
        }
        if let Some((_, job)) = &mut self.learning {
            if let Some(done) = job.try_take() {
                let result = done.map_err(|e| e.to_string()).and_then(|r| r);
                self.learning = None;
                self.logged = true;
                let line = match result {
                    Ok(l) => format!("MUSIC-AGENTS.md: +{} rules, -{} ({} now). {}", l.added().len(), l.removed().len(), l.after.len(), l.changes.lines().next().unwrap_or("")),
                    Err(e) => format!("Learning failed: {e}"),
                };
                self.tell(line);
                changed = true;
            }
        }
        let quiet = self.busy() && self.monitor.not_responding();
        if self.not_responding != quiet {
            self.not_responding = quiet;
            changed = true;
        }
        changed
    }

    pub fn rows(&self) -> Vec<SongRow> {
        let Some(b) = &self.batch else { return Vec::new() };
        b.songs
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let ups = e.ratings.iter().filter(|r| **r == Some(true)).count();
                let downs = e.ratings.iter().filter(|r| **r == Some(false)).count();
                match &e.state {
                    State::Ready => SongRow {
                        title: format!("{}  {}", i + 1, if e.title.is_empty() { "Untitled" } else { &e.title }),
                        detail: e.idea.clone(),
                        facts: {
                            let mut facts = Vec::new();
                            if e.seconds > 0.0 { facts.push(super::transport::clock(e.seconds)); }
                            if let Some(card) = e.card.as_ref().filter(|c| !c.metrics.is_empty()) { facts.push(format!("{:.0}/100", card.total())); }
                            if ups + downs > 0 { facts.push(format!("+{ups} −{downs}")); }
                            facts.join(" · ")
                        },
                        playable: true,
                    },
                    State::Failed(why) => SongRow { title: format!("{}  failed", i + 1), detail: why.clone(), ..SongRow::default() },
                    State::Waiting => SongRow { title: format!("{}  planning…", i + 1), detail: format!("the director is planning {} different songs", b.songs.len()), ..SongRow::default() },
                    State::Writing { turn } => SongRow { title: if e.title.is_empty() { format!("{}  writing…", i + 1) } else { format!("{}  {} (writing…)", i + 1, e.title) }, detail: if *turn > 1 { format!("fixing what did not play (turn {turn})") } else { concept_line(&e.concept).unwrap_or_else(|| "the model is writing the score".into()) }, ..SongRow::default() },
                    State::Revising => SongRow { title: if e.title.is_empty() { format!("{}  revising…", i + 1) } else { format!("{}  {} (revising…)", i + 1, e.title) }, detail: "a producer's notes on the first render: weak mix lines and form".into(), ..SongRow::default() },
                    State::Rendering => SongRow { title: format!("{}  rendering…", i + 1), detail: "mix, stems and scorecard".into(), ..SongRow::default() },
                }
            })
            .collect()
    }

    /// The selected song's aspect chips.
    pub fn aspects(&self) -> (Vec<(String, Vec<String>)>, Vec<u8>) {
        let groups = vec![(String::new(), ASPECTS.iter().map(|a| a.to_string()).collect())];
        let states = self
            .selected
            .and_then(|i| self.batch.as_ref()?.songs.get(i))
            .map_or(vec![OFF; ASPECTS.len()], |e| e.ratings.iter().map(|r| match r { Some(true) => ON, Some(false) => DOWN, None => OFF }).collect());
        (groups, states)
    }

    pub fn rate(&mut self, aspect: usize, state: u8) {
        if let Some(e) = self.selected.and_then(|i| self.batch.as_mut()?.songs.get_mut(i)) {
            if let Some(r) = e.ratings.get_mut(aspect) {
                *r = match state { ON => Some(true), DOWN => Some(false), _ => None };
            }
        }
        if let Some(b) = &self.batch {
            b.save_ratings();
        }
    }

    pub fn comment(&mut self, text: String) {
        if let Some(e) = self.selected.and_then(|i| self.batch.as_mut()?.songs.get_mut(i)) {
            e.feedback = text;
        }
        if let Some(b) = &self.batch {
            b.save_ratings();
        }
    }

    /// The batch render's own readings, independent of later score edits.
    pub fn card_line(&self) -> String {
        let Some(entry) = self.selected.and_then(|i| self.batch.as_ref()?.songs.get(i)) else { return String::new() };
        let Some(card) = entry.card.as_ref().filter(|c| !c.metrics.is_empty()) else { return String::new() };
        let mut lines = vec![format!("Render score  ·  {:.0}/100", card.total())];
        for key in ["loudness", "peaks"] {
            if let Some(metric) = card.get(key).filter(|m| !m.value.is_empty()) {
                lines.push(metric.value.clone());
            }
        }
        let weak: Vec<String> = card.weakest(3).iter().map(|m| format!("{} {:.0}", m.key.replace('_', " "), m.score)).collect();
        if !weak.is_empty() {
            lines.push(format!("Review  ·  {}", weak.join("  ·  ")));
        }
        lines.join("\n")
    }
}

impl Desk {
    pub(super) fn handle_batch_actions(&mut self, cx: &mut Cx, ui: &WidgetRef, actions: &Actions) {
        // The form: markers, length, Generate, Learn.
        let markers = ui.widget(cx, ids!(batch_markers));
        for action in actions.filter_widget_actions_cast::<ChipsAction>(markers.widget_uid()) {
            if let ChipsAction::Set(i, state) = action {
                if let Some(s) = self.batch.marker_states.get_mut(i) {
                    *s = state;
                }
            }
        }
        if let Some(index) = ui.drop_down(cx, ids!(batch_length)).selected(actions) {
            self.batch.length = index.min(LENGTHS.len() - 1);
        }
        if ui.button(cx, ids!(batch_go)).clicked(actions) {
            let prompt = ui.text_input(cx, ids!(batch_prompt)).text();
            let spec = BatchSpec { prompt: prompt.trim().to_string(), markers: self.batch.markers_on(), seconds: LENGTHS[self.batch.length], count: SONGS };
            let started = if spec.prompt.is_empty() { Err("Describe the songs first.".to_string()) } else { self.batch.start(cx, spec) };
            if let Err(why) = started {
                self.batch.note = why;
            }
            self.batch.timer = cx.start_timeout(0.25);
            self.show_batch(cx, ui);
        }
        if ui.button(cx, ids!(batch_learn)).clicked(actions) {
            if let Err(why) = self.batch.start_learning(cx) {
                self.batch.note = if why.is_empty() { "There is no batch yet.".into() } else { why };
            }
            self.batch.timer = cx.start_timeout(0.25);
            self.show_batch(cx, ui);
        }
        if ui.button(cx, ids!(batch_stop)).clicked(actions) {
            self.batch.stop();
            self.show_batch(cx, ui);
        }
        if self.batch.batch.is_none() {
            return;
        }
        let aspects = ui.widget(cx, ids!(batch_aspects));
        for action in actions.filter_widget_actions_cast::<ChipsAction>(aspects.widget_uid()) {
            if let ChipsAction::Set(i, state) = action {
                self.batch.rate(i, state);
                self.show_batch(cx, ui);
            }
        }
        if let Some(text) = ui.text_input(cx, ids!(batch_comment)).changed(actions) {
            self.batch.comment(text);
        }
        if self.batch.audition.as_ref().is_some_and(|a| a.take == self.jobs.document) {
            if ui.button(cx, ids!(batch_keep)).clicked(actions) {
                self.save_now(cx, ui);
            }
            if ui.button(cx, ids!(batch_back)).clicked(actions) {
                if let Some(previous) = self.batch.audition.take() {
                    self.open_document(cx, ui, previous.document, previous.source);
                    self.cue(cx, Cue::Position(previous.beat));
                    self.batch.selected = None;
                    self.batch.playing = None;
                    self.show_batch(cx, ui);
                }
            }
        }
        let songs = ui.widget(cx, ids!(batch_songs));
        for action in actions.filter_widget_actions_cast::<SongsAction>(songs.widget_uid()) {
            let (i, play) = match action {
                SongsAction::Selected(i) => (i, false),
                SongsAction::Play(i) => (i, true),
                SongsAction::None => continue,
            };
            let Some(song) = self.batch.batch.as_ref().and_then(|b| b.songs.get(i)) else { continue };
            if song.state != State::Ready {
                self.batch.note = match &song.state {
                    State::Failed(why) => format!("Song {} did not finish: {why}", i + 1),
                    state => format!("Song {}  ·  {}", i + 1, state_word(state)),
                };
            } else if play && self.batch.playing == Some(i) {
                self.cue(cx, Cue::Position(0.0));
                self.batch.playing = None;
            } else {
                ui.text_input(cx, ids!(batch_comment)).set_text(cx, &song.feedback);
                let previous = self.jobs.document;
                self.open_batch_song(cx, ui, i);
                self.batch.selected = Some(i);
                if play {
                    self.cue(cx, Cue::PlayTake);
                    self.batch.playing = Some(i);
                } else if previous != self.jobs.document {
                    self.cue(cx, Cue::Position(0.0));
                }
            }
            self.show_batch(cx, ui);
        }
    }

    /// Keep a single way back, even when comparing several takes. A take
    /// that already has edits opens its own draft like any library score.
    fn open_batch_song(&mut self, cx: &mut Cx, ui: &WidgetRef, i: usize) {
        let Some(b) = &self.batch.batch else { return };
        let song = &b.songs[i];
        let id = batch_song_id(b.id, i);
        if self.document.id == id || (self.batch.selected == Some(i)
            && self.batch.audition.as_ref().is_some_and(|a| a.take == self.jobs.document)) {
            return;
        }
        let (document, source) = Document::draft(&id).unwrap_or_else(|| {
            (Document::unsaved(id, &song.title, &song.source), song.source.clone())
        });
        self.flush_typing(cx, ui);
        let mut audition = self.batch.audition.take().filter(|a| a.take == self.jobs.document).unwrap_or_else(|| Audition {
            take: self.jobs.document, document: self.document.clone(), source: self.source.clone(),
            beat: self.song_beat().unwrap_or(self.status.beat),
        });
        self.batch.playing = None;
        self.open_document(cx, ui, document, source);
        audition.take = self.jobs.document;
        self.batch.audition = Some(audition);
    }

    pub(super) fn pump_batch(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        // First look: the newest batch on disk is the results.
        if !self.batch.loaded {
            self.batch.load();
        }
        let mut changed = self.batch.poll();
        // Saving changes the library id but leaves this document open.
        // Opening another score ends the comparison and any pending start.
        if self.batch.audition.as_ref().is_some_and(|a| a.take != self.jobs.document) {
            self.batch.audition = None;
            self.batch.selected = None;
            changed = true;
        }
        let starting = matches!(self.cue, Some((_, Cue::PlayTake)));
        let playing = self.batch.selected.filter(|_| starting || self.engine.playing());
        if self.batch.playing != playing {
            self.batch.playing = playing;
            changed = true;
        }
        if changed || !self.batch.shown {
            self.show_batch(cx, ui);
        }
        if self.batch.busy() {
            self.batch.timer = cx.start_timeout(0.25);
        }
    }

    fn show_batch(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        self.batch.shown = true;
        let desk = &self.batch;
        ui.drop_down(cx, ids!(batch_length)).set_selected_item(cx, desk.length);
        if let Some(mut chips) = ui.widget(cx, ids!(batch_markers)).borrow_mut::<MusicChips>() {
            chips.set_chips(cx, desk.chips.clone(), desk.marker_states.clone(), false);
        }
        if let Some(mut songs) = ui.widget(cx, ids!(batch_songs)).borrow_mut::<MusicSongs>() {
            songs.set_rows(cx, desk.rows(), desk.selected, desk.playing);
        }
        let (groups, states) = desk.aspects();
        if let Some(mut aspects) = ui.widget(cx, ids!(batch_aspects)).borrow_mut::<MusicChips>() {
            aspects.set_chips(cx, groups, states, true);
        }
        ui.label(cx, ids!(batch_card)).set_text(cx, &desk.card_line());
        ui.label(cx, ids!(batch_note)).set_text(cx, if desk.not_responding { "not responding — Stop?" } else { &desk.note });
        ui.button(cx, ids!(batch_stop)).set_visible(cx, desk.busy());
        ui.view(cx, ids!(batch_rating)).set_visible(cx, desk.selected.is_some());
        ui.view(cx, ids!(batch_audition)).set_visible(cx, desk.audition.is_some());
    }
}

/// A batch song's document id.
fn batch_song_id(batch: u32, song: usize) -> String {
    format!("music-b{batch:03}-s{}", song + 1)
}

impl Desk {
    /// The control API's `score_batch`, `score_batch_status`, `score_batch_stop`,
    /// `score_learn` and `score_rate`: the results' desk.
    pub fn batch_tool_call(&mut self, cx: &mut Cx, ui: &WidgetRef, name: &str, args: &Value) -> Result<Value, String> {
        self.batch.load();
        self.batch.poll();
        let result = match name {
            "score_batch" => {
                let spec = batch_spec(args)?;
                self.batch.start(cx, spec.clone())?;
                let desk = &self.batch;
                let b = desk.batch.as_ref().ok_or("no batch")?;
                Ok(Value::Obj(vec![
                    ("batch".into(), Value::Str(format!("b{:03}", b.id))),
                    ("songs".into(), Value::Int(spec.count as i64)),
                    ("note".into(), Value::Str(desk.note.clone())),
                ]))
            }
            "score_learn" => {
                self.batch.start_learning(cx).map_err(|e| if e.is_empty() { "there is no batch yet: make one with score_batch".to_string() } else { e })?;
                Ok(Value::Obj(vec![("learning".into(), Value::Bool(true)), ("note".into(), Value::Str(self.batch.note.clone()))]))
            }
            "score_rate" => self.score_rate_call(args),
            "score_batch_stop" => {
                let was = self.batch.busy();
                self.batch.stop();
                Ok(Value::Obj(vec![("stopped".into(), Value::Bool(was)), ("note".into(), Value::Str(if was { self.batch.note.clone() } else { "nothing is running".into() }))]))
            }
            _ => Ok(self.score_batch_status_json()),
        };
        self.batch.timer = cx.start_timeout(0.25);
        self.show_batch(cx, ui);
        result
    }

    fn score_rate_call(&mut self, args: &Value) -> Result<Value, String> {
        let desk = &mut self.batch;
        let b = desk.batch.as_mut().ok_or("there is no batch yet: make one with score_batch")?;
        let song = match args.get("song") {
            Some(Value::Int(n)) if *n >= 1 && (*n as usize) <= b.songs.len() => *n as usize - 1,
            _ => return Err(format!("`song` is 1 to {}", b.songs.len())),
        };
        let mut ratings = Vec::new();
        for (i, aspect) in ASPECTS.iter().enumerate() {
            if let Some(word) = args.get(aspect).and_then(Value::as_str) {
                ratings.push((i, rating_of(word)?));
            }
        }
        let comment = args.get("comment").and_then(Value::as_str);
        if ratings.is_empty() && comment.is_none() {
            return Err(format!("rate an aspect ({}) as liked, disliked or clear, or give a `comment`", ASPECTS.join(", ")));
        }
        let entry = &mut b.songs[song];
        for (i, rating) in ratings {
            entry.ratings[i] = rating;
        }
        if let Some(comment) = comment {
            entry.feedback = comment.to_string();
        }
        b.save_ratings();
        Ok(Value::Obj(vec![("song".into(), Value::Int(song as i64 + 1)), ("rated".into(), Value::Bool(b.songs[song].rated()))]))
    }

    fn score_batch_status_json(&self) -> Value {
        let desk = &self.batch;
        let mut out = vec![
            ("running".to_string(), Value::Bool(desk.run.is_some())),
            ("learning".to_string(), Value::Bool(desk.learning.is_some())),
            ("not_responding".to_string(), Value::Bool(desk.not_responding)),
            ("note".to_string(), Value::Str(desk.note.clone())),
        ];
        if let Some(b) = &desk.batch {
            out.push(("batch".into(), Value::Str(format!("b{:03}", b.id))));
            out.push(("prompt".into(), Value::Str(b.request.prompt.clone())));
            out.push(("markers".into(), Value::Arr(b.request.markers.iter().cloned().map(Value::Str).collect())));
            let songs = b.songs.iter().enumerate().map(|(i, e)| {
                let mut song = vec![
                    ("song".to_string(), Value::Int(i as i64 + 1)),
                    ("state".into(), Value::Str(state_word(&e.state).into())),
                    ("title".into(), Value::Str(e.title.clone())),
                    ("idea".into(), Value::Str(e.idea.clone())),
                    ("seconds".into(), Value::F64(e.seconds.round())),
                ];
                if let State::Failed(why) = &e.state {
                    song.push(("error".into(), Value::Str(why.clone())));
                }
                if let Some(card) = &e.card {
                    song.push(("score".into(), Value::F64(f64::from(card.total().round()))));
                }
                let rated: Vec<(String, Value)> = ASPECTS.iter().zip(e.ratings).filter_map(|(a, r)| r.map(|r| (a.to_string(), Value::Str(if r { "liked" } else { "disliked" }.into())))).collect();
                song.push(("ratings".into(), Value::Obj(rated)));
                song.push(("comment".into(), Value::Str(e.feedback.clone())));
                Value::Obj(song)
            });
            out.push(("songs".into(), Value::Arr(songs.collect())));
        } else {
            out.push(("songs".into(), Value::Arr(Vec::new())));
        }
        Value::Obj(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Value {
        makepad_strict_json::parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn take_waits_for_the_stopped_clock_and_the_right_score() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut desk = Desk::default();
        desk.revision = 3;
        desk.batch.selected = Some(0);
        desk.status.document_revision = Some(2);
        desk.cue(&mut cx, Cue::PlayTake);
        desk.pump_cue(&mut cx);
        assert!(!desk.engine.playing());
        desk.status.document_revision = Some(3);
        desk.status.playing = true;
        desk.pump_cue(&mut cx);
        assert!(!desk.engine.playing());
        desk.status.playing = false;
        desk.pump_cue(&mut cx);
        assert!(desk.engine.playing());
        assert!(desk.cue.is_none());

        desk.status.playing = true;
        desk.cue(&mut cx, Cue::Position(0.0));
        desk.pump_cue(&mut cx);
        assert!(matches!(desk.cue, Some((3, Cue::Position(beat))) if beat == 0.0));
        desk.status.playing = false;
        desk.pump_cue(&mut cx);
        assert!(desk.cue.is_none());
        assert!(!desk.engine.playing());
        desk.cue(&mut cx, Cue::PlayTake);
        desk.revision += 1;
        desk.pump_cue(&mut cx);
        assert!(desk.cue.is_none());
        assert!(!desk.engine.playing());
    }

    #[test]
    fn batch_spec_defaults_and_fields() {
        let spec = batch_spec(&args(r#"{"prompt": " night drive "}"#)).unwrap();
        assert_eq!(spec, BatchSpec { prompt: "night drive".into(), markers: vec![], seconds: 30, count: 5 });
        let spec = batch_spec(&args(r#"{"prompt": "x", "markers": ["house", " dark ", ""], "seconds": 60, "count": 3}"#)).unwrap();
        assert_eq!(spec, BatchSpec { prompt: "x".into(), markers: vec!["house".into(), "dark".into()], seconds: 60, count: 3 });
    }

    #[test]
    fn batch_spec_refuses_what_the_form_could_not_send() {
        assert!(batch_spec(&args(r#"{}"#)).unwrap_err().contains("prompt"));
        assert!(batch_spec(&args(r#"{"prompt": "x", "seconds": 45}"#)).unwrap_err().contains("seconds"));
        assert!(batch_spec(&args(r#"{"prompt": "x", "count": 0}"#)).unwrap_err().contains("count"));
        assert!(batch_spec(&args(r#"{"prompt": "x", "markers": "house"}"#)).unwrap_err().contains("markers"));
    }

    #[test]
    fn only_ready_songs_offer_play_and_only_measured_mixes_show_a_score() {
        let card = makepad_music_iter::card::Card::from_tsv("loudness\t100\t-12.5 LUFS integrated\t\npeaks\t70\ttrue peak -0.3 dBTP\t\n");
        let mut desk = BatchDesk::default();
        desk.batch = Some(Batch {
            id: 1, dir: Default::default(), request: Request { prompt: String::new(), markers: Vec::new(), seconds: 30 },
            songs: vec![
                batch::Entry::default(),
                batch::Entry { state: State::Ready, card: Some(card), seconds: 32.0, ..Default::default() },
                batch::Entry { state: State::Ready, ..Default::default() },
            ],
        });
        let rows = desk.rows();
        assert!(!rows[0].playable);
        assert!(rows[1].playable && rows[2].playable);
        assert_eq!(rows[1].facts, "0:32 · 85/100");
        desk.selected = Some(1);
        assert_eq!(desk.card_line(), "Render score  ·  85/100\n-12.5 LUFS integrated\ntrue peak -0.3 dBTP\nReview  ·  peaks 70");
        desk.selected = Some(2);
        assert!(desk.card_line().is_empty() && rows[2].facts.is_empty());
    }

    #[test]
    fn rating_words() {
        assert_eq!(rating_of("liked"), Ok(Some(true)));
        assert_eq!(rating_of("disliked"), Ok(Some(false)));
        assert_eq!(rating_of("clear"), Ok(None));
        assert!(rating_of("meh").is_err());
    }
}
