//! The Training view: a bar with the behavior and what to do with it, its script, every number that it
//! uses, how the learning goes, and the try itself on the 3D twin, with its slider.
//!
//! [`Studio`] shows [`Training`] on the widgets and tells it what was pressed. The numbers are drawn by
//! one widget, [`DuckBoard`].
//!
//! DOD budget: one draw of the board for each frame of a try (at most 50 a second): about 60 texts and
//! 200 rectangles, all written into one string that is used again. The script is marked anew only when
//! another line runs.
use super::script::{Program, Term};
use super::trainer::{Outcome, GATE, GATE_NEEDS};
use super::{Training, CURVE};
use crate::types::{DuckSnapshot, DuckSource, UiCmd};
use makepad_widgets::makepad_draw::text::selection::Cursor;
use makepad_widgets::makepad_platform::thread::ThreadSpawner;
use makepad_widgets::*;
use std::fmt::{Arguments, Write};
use std::sync::Arc;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let Row = View{width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}}
    let Info = Label{width: Fill height: Fit padding: 0. margin: 0. draw_text +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 10.5}}}
    let Caption = Label{width: Fit height: Fit padding: 0. margin: 0. draw_text +: {color: #x95bcb9 text_style: theme.font_bold{font_size: 10}}}
    let Action = ButtonFlat{
        width: Fit height: 32 margin: 0. padding: Inset{left: 12 right: 12}
        draw_bg +: {color_active: #x1d7c74}
        draw_text +: {color_active: #xffffff text_style.font_size: 11}
    }
    let Tabs = SegmentedControlFlat{
        segment_height: 30 segment_padding: 10
        draw_bg +: {color: #x172227 border_color: #x435458 radius: 14.0}
        draw_pill +: {color: #x385452 radius: 12.0}
        draw_text +: {color: #xb8c9ca text_style: theme.font_regular{font_size: 11}}
        draw_text_selected +: {color: #xeff7ef text_style: theme.font_bold{font_size: 11}}
    }

    mod.widgets.DuckBoard = set_type_default() do #(DuckBoard::register_widget(vm)){
        width: Fill
        height: Fit
        draw_ground +: {color: #x20292e}
        draw_rect +: {color: #xffffff}
        draw_text +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 9}}
        draw_number +: {color: #xc5d1d4 text_style: theme.font_code{font_size: 11}}
        draw_big +: {color: #xf0f5ec text_style: theme.font_bold{font_size: 15}}
        draw_head +: {color: #x95bcb9 text_style: theme.font_bold{font_size: 10}}
    }

    mod.widgets.DuckTrainingBar = View{
        width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 8 align: Align{y: 0.5}
        padding: Inset{left: 14 right: 14 top: 8 bottom: 8}
        training_pick := DropDown{width: 190 height: 32 margin: 0. labels: ["Hop & Stick"]}
        training_new := Action{text: "+ New"}
        training_train := Action{
            width: 76 padding: 0. text: "Train"
            draw_bg +: {color: #x1d7c74 color_hover: #x27958b color_down: #x155f58 color_focus: #x1d7c74}
            draw_text +: {color: #xffffff color_hover: #xffffff text_style: theme.font_bold{font_size: 11}}
        }
        training_play := Action{width: 84 padding: 0. text: "Play 3D"}
        training_speed := Tabs{options: ["0.25×" "0.5×" "1×"]}
        training_save := Action{text: "Save"}
        training_perform := Action{
            width: 150 padding: 0. text: "Perform on Elvis"
            draw_bg +: {color: #x1f4d5c color_hover: #x286476 color_down: #x173c48 color_focus: #x1f4d5c}
            draw_text +: {color: #xe6fbff color_hover: #xffffff text_style: theme.font_bold{font_size: 11}}
        }
        RoundedView{
            width: Fit height: 32 align: Align{y: 0.5} padding: Inset{left: 14 right: 14}
            draw_bg +: {color: #x10181c border_radius: 16.0}
            training_size := Info{width: Fit max_lines: 1 draw_text +: {color: #x5fe0c8 text_style: theme.font_bold{font_size: 10.5}}}
        }
    }

    mod.widgets.DuckTrainingPanel = View{
        width: Fill height: Fill flow: Down spacing: 8 padding: Inset{left: 14 right: 14 top: 10 bottom: 8}
        Row{
            Caption{text: "Behavior"}
            training_name := TextInput{width: Fill height: 30 margin: 0. empty_text: "Its name" draw_text.text_style.font_size: 11}
            training_varies := CheckBoxFlat{text: "Vary floor, battery and gears" active: true}
            training_forget := Action{height: 30 text: "Delete"}
        }
        training_text := TextInput{
            width: Fill height: Fill margin: 0. is_multiline: true empty_text: "What he does, line by line"
            draw_text.text_style: theme.font_code{font_size: 10}
            draw_match +: {color: #xff5f52 wash: 0.42}
        }
        training_fault := RoundedView{
            visible: false width: Fill height: Fit padding: Inset{left: 12 right: 12 top: 7 bottom: 7}
            draw_bg +: {color: #x4a2326 border_radius: 6.0}
            training_why := Info{max_lines: 3 text_overflow: Ellipsis draw_text +: {color: #xffd9d4}}
        }
        training_line := View{
            width: Fill height: 18 flow: Right spacing: 8 align: Align{y: 0.5}
            RoundedView{width: 4 height: 16 draw_bg +: {color: #xff5f52 border_radius: 1.5}}
            training_runs := Info{max_lines: 1 text_overflow: Ellipsis draw_text +: {color: #xffb3a9 text_style: theme.font_code{font_size: 10}}}
        }
        training_board := DuckBoard{}
        training_says := Info{max_lines: 2 text_overflow: Ellipsis draw_text +: {color: #xfcc25c}}
    }

    mod.widgets.DuckTrainingScrub = View{
        width: Fill height: Fit flow: Right spacing: 10 align: Align{y: 0.5} padding: Inset{left: 14 right: 14 top: 6 bottom: 6}
        Caption{text: "Replay"}
        training_scrub := SliderFlat{
            width: Fill height: 28 min: 0 max: 100 step: 0.1 precision: 0 default: 0. text: ""
            draw_bg +: {handle_color: #x86c5c0 handle_color_hover: #xb3e3d9 handle_color_drag: #xc3f1dc}
            text_input +: {width: 0 draw_text +: {color: #xdfe8ea}}
        }
        training_time := Info{width: 128 max_lines: 1 draw_text +: {text_style: theme.font_code{font_size: 10}}}
    }
}

const fn ink(r: f32, g: f32, b: f32) -> Vec4f {
    Vec4f { x: r, y: g, z: b, w: 1. }
}
const TEXT: Vec4f = ink(0.77, 0.82, 0.83);
const QUIET: Vec4f = ink(0.58, 0.66, 0.68);
const TRACK: Vec4f = ink(0.09, 0.13, 0.15);
const MARK: Vec4f = ink(0.30, 0.74, 0.70);
/// In use at this moment.
const ACTIVE: Vec4f = ink(1., 0.45, 0.39);
const ACTIVE_GROUND: Vec4f = ink(0.34, 0.14, 0.14);
const WARN: Vec4f = ink(0.99, 0.76, 0.36);

/// A cell of the numbers, as wide as there is room for so many, and this high.
const CELL_WIDE: f64 = 118.;
const CELL: f64 = 38.;
const GAP: f64 = 5.;
const HEAD: f64 = 19.;
const TILE: f64 = 44.;
const FACT: f64 = 34.;
const CURVE_HIGH: f64 = 62.;
/// The line of words over the curve.
const CURVE_TOP: f64 = 22.;

/// What the board shows.
#[derive(Clone, Debug, Default)]
struct Board {
    program: Arc<Program>,
    packed: Arc<Vec<i16>>,
    used: u128,
    generation: u32,
    episodes: u64,
    episodes_per_s: f32,
    first: f32,
    best: f32,
    passed: Option<usize>,
    outcome: Outcome,
    curve_len: usize,
}

#[derive(Script, ScriptHook, Widget)]
pub struct DuckBoard {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[rust] area: Area,
    #[live] draw_ground: DrawColor,
    #[live] draw_rect: DrawColor,
    #[live] draw_text: DrawText,
    #[live] draw_number: DrawText,
    #[live] draw_big: DrawText,
    #[live] draw_head: DrawText,
    #[rust] board: Board,
    #[rust([0.; CURVE])] curve: [f32; CURVE],
    #[rust] words: String,
}

/// How many cells stand in a row of that width.
fn columns(width: f64) -> usize {
    (((width + GAP) / (CELL_WIDE + GAP)) as usize).max(1)
}

/// A number in as few digits as say it.
fn number(value: f32, out: &mut String) {
    let digits = match value.abs() {
        v if v >= 99.95 => 0,
        v if v >= 9.995 => 1,
        v if v >= 0.9995 => 2,
        _ => 3,
    };
    let _ = write!(out, "{value:.digits$}");
}

impl DuckBoard {
    fn height(&self, width: f64) -> f64 {
        let rows = self.board.program.params.len().div_ceil(columns(width));
        HEAD + rows as f64 * (CELL + GAP) + HEAD + GAP + TILE + GAP + FACT + GAP + CURVE_HIGH
    }

    fn rect(&mut self, cx: &mut Cx2d, pos: Vec2d, size: Vec2d, color: Vec4f) {
        self.draw_rect.color = color;
        self.draw_rect.draw_abs(cx, Rect { pos, size });
    }

    fn text(&mut self, cx: &mut Cx2d, pos: Vec2d, color: Vec4f, words: Arguments) {
        self.words.clear();
        let _ = self.words.write_fmt(words);
        self.draw_text.color = color;
        self.draw_text.draw_abs(cx, pos, &self.words);
    }

    fn draw_numbers(&mut self, cx: &mut Cx2d, at: Vec2d, width: f64) -> f64 {
        let program = self.board.program.clone();
        self.draw_head.draw_abs(cx, at, "Every number it uses (red: active now)");
        let columns = columns(width);
        let wide = (width + GAP) / columns as f64 - GAP;
        for (i, (param, packed)) in program.params.iter().zip(self.board.packed.clone().iter()).enumerate() {
            let cell = at + dvec2((i % columns) as f64 * (wide + GAP), HEAD + (i / columns) as f64 * (CELL + GAP));
            let is_used = self.board.used >> i & 1 == 1;
            self.rect(cx, cell, dvec2(wide, CELL), if is_used { ACTIVE_GROUND } else { TRACK });
            // Where it lies between its lowest and its highest.
            self.rect(cx, cell + dvec2(0., CELL - 3.), dvec2(wide * f64::from(param.share(*packed)), 3.), if is_used { ACTIVE } else { MARK });
            self.text(cx, cell + dvec2(7., 4.), if is_used { ACTIVE } else { QUIET }, format_args!("{}", param.name));
            self.words.clear();
            number(param.value(*packed), &mut self.words);
            self.draw_number.color = if is_used { ACTIVE } else { TEXT };
            self.draw_number.draw_abs(cx, cell + dvec2(7., 17.), &self.words);
        }
        let rows = program.params.len().div_ceil(columns);
        let y = HEAD + rows as f64 * (CELL + GAP);
        // The ones that are written into the script itself.
        self.words.clear();
        self.words.push_str("and fixed in the script: ");
        for (i, value) in program.fixed().iter().enumerate() {
            if i == 16 {
                let _ = write!(self.words, "  +{}", program.fixed().len() - i);
                break;
            }
            let _ = write!(self.words, "{}{value}", if i == 0 { "" } else { "  " });
        }
        self.draw_text.color = QUIET;
        self.draw_text.draw_abs(cx, at + dvec2(0., y), &self.words);
        y + HEAD
    }

    fn draw_results(&mut self, cx: &mut Cx2d, at: Vec2d, width: f64) {
        let board = self.board.clone();
        let wide = (width + GAP) / 4. - GAP;
        let ready = board.passed.is_some_and(|passed| passed >= GATE_NEEDS);
        for i in 0..4 {
            let tile = at + dvec2(i as f64 * (wide + GAP), 0.);
            self.rect(cx, tile, dvec2(wide, TILE), TRACK);
            let name = ["Generation", "Episodes/s", "Best Score", "Sim-to-Real"][i];
            self.text(cx, tile + dvec2(8., 5.), QUIET, format_args!("{name}"));
            self.words.clear();
            let _ = match i {
                0 => write!(self.words, "{}", board.generation),
                1 if board.episodes_per_s > 0. => write!(self.words, "{:.0}", board.episodes_per_s),
                2 => write!(self.words, "{:.2}", board.best),
                3 => match board.passed {
                    Some(passed) => write!(self.words, "{passed}/{GATE}"),
                    None => write!(self.words, "--"),
                },
                _ => write!(self.words, "--"),
            };
            self.draw_big.color = match i {
                3 if ready => MARK,
                3 => WARN,
                _ => ink(0.94, 0.96, 0.93),
            };
            self.draw_big.draw_abs(cx, tile + dvec2(8., 19.), &self.words);
        }
        let at = at + dvec2(0., TILE + GAP);
        let wide = width / 5.;
        let of = |term: Term| board.outcome.terms[term as usize];
        for (i, name) in ["Jump", "Air", "Yaw", "Hold", "Landing"].into_iter().enumerate() {
            let fact = at + dvec2(i as f64 * wide + 8., 0.);
            self.text(cx, fact, QUIET, format_args!("{name}"));
            let value = fact + dvec2(0., 14.);
            match i {
                0 => self.text(cx, value, TEXT, format_args!("{:.1} mm", of(Term::Height) * 10.)),
                1 => self.text(cx, value, TEXT, format_args!("{:.0} ms", of(Term::AirTime) * 100.)),
                2 => self.text(cx, value, TEXT, format_args!("{:.0}°", of(Term::YawDeg) + 0.)),
                3 => self.text(cx, value, TEXT, format_args!("{:.2} s", of(Term::ManualHold).max(of(Term::OneFootHold)))),
                _ if board.outcome.fell => self.text(cx, value, ACTIVE, format_args!("fell")),
                _ => self.text(cx, value, TEXT, format_args!("{:.0} %", of(Term::Stability) * 100.)),
            }
        }
        let at = at + dvec2(0., FACT + GAP);
        self.rect(cx, at, dvec2(width, CURVE_HIGH), TRACK);
        let curve = self.curve;
        let curve = &curve[..board.curve_len];
        // The best never gets worse: the first is the lowest. Flat at first, it lies at the bottom.
        let (low, high) = (curve.first().copied().unwrap_or(0.), curve.last().copied().unwrap_or(0.));
        let step = width / curve.len().max(24) as f64;
        let mut before = None;
        for (i, value) in curve.iter().enumerate() {
            let y = f64::from((value - low) / (high - low).max(1e-3)) * (CURVE_HIGH - CURVE_TOP - 5.) + 3.;
            let last = before.replace(y).unwrap_or(y);
            self.rect(cx, at + dvec2(i as f64 * step, CURVE_HIGH - y.max(last) - 1.), dvec2(step, (y - last).abs() + 2.), MARK);
        }
        let say = at + dvec2(8., 5.);
        if board.generation == 0 {
            self.text(cx, say, QUIET, format_args!("Best score by generation: press Train"));
        } else {
            self.text(cx, say, QUIET, format_args!("Best score  {:.2} → {:.2}  ·  {} episodes", board.first, board.best, board.episodes));
        }
    }
}

impl Widget for DuckBoard {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let width = cx.peek_walk_turtle(walk).size.x;
        let rect = cx.walk_turtle(Walk { height: Size::Fixed(self.height(width)), ..walk });
        self.draw_ground.draw_abs(cx, rect);
        self.area = self.draw_ground.area();
        let y = self.draw_numbers(cx, rect.pos, rect.size.x);
        self.draw_results(cx, rect.pos + dvec2(0., y + GAP), rect.size.x);
        DrawStep::done()
    }

    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}
}

/// The bytes of the script's line, counted from 1, without the space around it.
fn line_bytes(text: &str, line: usize) -> Option<(usize, usize)> {
    let mut at = 0;
    for (i, words) in text.split('\n').enumerate() {
        if i + 1 == line {
            let start = at + words.len() - words.trim_start().len();
            return Some((start, start + words.trim().len()));
        }
        at += words.len() + 1;
    }
    None
}

/// How big the behavior is as it would be sent.
fn size_words(bytes: usize, out: &mut String) {
    let _ = match bytes {
        0..=999 => write!(out, "{bytes} bytes — No neural net"),
        _ => write!(out, "{:.1} KB — No neural net", bytes as f32 * 1e-3),
    };
}

/// The Training view and what it shows.
pub struct Studio {
    pub training: Training,
    pub is_open: bool,
    /// The behavior is performed as soon as it was tried: somebody asked for it by its name.
    performs: bool,
    names: Vec<String>,
    /// What the text field holds, and the line that is marked in it.
    text: String,
    marked: usize,
    shown: (usize, u64),
    words: String,
}

impl Studio {
    pub fn start(spawner: &ThreadSpawner) -> Result<Self, String> {
        Training::start(spawner).map(Self::of)
    }

    fn of(training: Training) -> Self {
        Self { training, is_open: false, performs: false, names: Vec::new(), text: String::new(), marked: 0, shown: (usize::MAX, 0), words: String::new() }
    }

    pub fn open(&mut self, cx: &mut Cx, ui: &WidgetRef, is_open: bool) {
        self.is_open = is_open;
        for (id, when) in [(ids!(training_bar) as &[LiveId], true), (ids!(training_panel), true), (ids!(training_replay), true), (ids!(live_tools), false), (ids!(live_panel), false), (ids!(live_controls), false)] {
            ui.widget(cx, id).set_visible(cx, when == is_open);
        }
        ui.segmented_control(cx, ids!(training_speed)).set_selected(cx, self.training.replay_speed());
        if !is_open && self.training.is_training() {
            self.training.toggle_training();
        }
        self.shown = (usize::MAX, 0);
    }

    /// Does what the words ask for if they name a behavior, as in "Do the victory bow". Returns whether
    /// they did.
    pub fn obey(&mut self, words: &str) -> bool {
        let Some(name) = self.training.named_in(words) else { return false };
        if name != self.training.name {
            if self.training.is_changed {
                self.training.said = format!("Save {} first, then ask for {name} again.", self.training.name);
                return true;
            }
            self.training.open(&name);
        }
        self.performs = true;
        true
    }

    /// What the duck on the screen is to be sent for the behavior that it performs.
    pub fn advance(&mut self, now: f64, duck: &DuckSnapshot, stopped: bool, docked: bool, hands: bool) -> Option<(UiCmd, Option<UiCmd>)> {
        self.training.poll();
        if self.performs && (self.training.program.is_err() || self.training.current().is_some_and(|report| report.proof.is_some())) {
            self.performs = false;
            self.training.perform(now, duck, stopped, docked);
        }
        self.training.performed(now, duck, stopped, docked, hands)
    }

    /// An emergency stop: nothing that was asked for happens after it.
    pub fn stop(&mut self) {
        self.performs = false;
        self.training.stop();
    }

    pub fn is_performing(&self) -> bool {
        self.performs || self.training.is_performing()
    }

    /// The scene shows a try, and not the duck that the keys would drive.
    pub fn hides_duck(&self) -> bool {
        self.is_open && !self.training.is_performing()
    }

    pub fn handle_actions(&mut self, cx: &mut Cx, ui: &WidgetRef, actions: &Actions) {
        let clicked = |cx: &mut Cx, id: &[LiveId]| ui.button(cx, id).clicked(actions);
        let training = &mut self.training;
        if let Some(name) = ui.drop_down(cx, ids!(training_pick)).changed(actions).and_then(|i| self.names.get(i).cloned()) {
            if training.is_changed && name != training.name {
                training.said = format!("{} has changes: save it first, or delete it.", training.name);
            } else {
                training.open(&name);
            }
            self.shown = (usize::MAX, 0);
        } else if let Some(text) = ui.text_input(cx, ids!(training_text)).changed(actions) {
            self.text.clone_from(&text);
            // The field has dropped its marks.
            self.marked = 0;
            training.edit(text);
        } else if let Some(name) = ui.text_input(cx, ids!(training_name)).changed(actions) {
            training.is_changed = true;
            training.name = name;
        } else if let Some(varies) = ui.check_box(cx, ids!(training_varies)).changed(actions) {
            training.set_varies(varies);
        } else if let Some(at) = ui.slider(cx, ids!(training_scrub)).slided(actions) {
            training.scrub(at as f32 / 100.);
        } else if let Some(i) = ui.segmented_control(cx, ids!(training_speed)).selected(actions) {
            training.set_replay_speed(i);
        } else if clicked(cx, ids!(training_new)) {
            if training.is_changed {
                training.said = format!("{} has changes: save it first, or delete it.", training.name);
            } else {
                training.create();
            }
        } else if clicked(cx, ids!(training_train)) {
            training.toggle_training();
        } else if clicked(cx, ids!(training_play)) {
            let plays = !training.plays();
            training.play(plays);
        } else if clicked(cx, ids!(training_save)) {
            training.save();
        } else if clicked(cx, ids!(training_forget)) {
            training.forget();
        } else if clicked(cx, ids!(training_perform)) {
            if self.performs || training.is_performing() {
                self.performs = false;
                training.end_performance();
            } else {
                self.performs = true;
            }
        }
    }

    /// What changes with every frame of the try: the running line, the numbers in use and the slider.
    pub fn show_frame(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        let training = &self.training;
        let at = (training.progress() * 1e4) as usize;
        let number = training.report.number;
        if (at, number) == self.shown && self.text == training.text {
            return;
        }
        self.shown = (at, number);
        let field = ui.text_input(cx, ids!(training_text));
        if self.text != training.text {
            self.text.clone_from(&training.text);
            field.set_text(cx, &self.text);
            field.scroll_to_top(cx);
            self.marked = 0;
        }
        let frame = training.running();
        let (fault, runs) = match &training.program {
            Err(fault) => (Some(fault), 0),
            Ok(_) => (None, frame.map_or(0, |frame| usize::from(frame.line))),
        };
        let line = fault.map_or(runs, |fault| usize::from(fault.line));
        if line != self.marked {
            self.marked = line;
            let mark = line_bytes(&self.text, line).filter(|(start, end)| start < end);
            field.set_marks(cx, mark.map(|(start, end)| if fault.is_some() { TextMark::new(start, end, TextMarkKind::Error) } else { TextMark::found(start, end) }));
            // It comes into view, unless somebody writes there.
            if let Some((start, _)) = mark.filter(|_| !field.key_focus(cx)) {
                field.set_cursor(cx, Cursor { index: start, prefer_next_row: false }, false);
            }
            self.words.clear();
            if let (None, Some((start, end))) = (fault, mark) {
                let _ = write!(self.words, "{line}  {}", &self.text[start..end]);
            }
            ui.label(cx, ids!(training_runs)).set_text(cx, &self.words);
        }
        if let Some(mut board) = ui.widget(cx, ids!(training_board)).borrow_mut::<DuckBoard>() {
            let used = frame.map_or(0, |frame| frame.used);
            if fault.is_some() {
                // What was proven was so for another script.
                (board.board.used, board.board.passed) = (0, None);
            } else if let Ok(program) = &training.program {
                let report = training.current();
                let proof = report.and_then(|report| report.proof.as_deref());
                if let Some(report) = report {
                    board.curve = report.curve;
                }
                board.board = Board {
                    program: program.clone(), packed: training.packed.clone(), used,
                    generation: report.map_or(0, |report| report.generation), episodes: report.map_or(0, |report| report.episodes), episodes_per_s: report.map_or(0., |report| report.episodes_per_s),
                    first: report.map_or(0., |report| report.first), best: report.map_or(0., |report| report.best), passed: proof.map(|proof| proof.passed),
                    outcome: proof.map(|proof| proof.outcome).unwrap_or_default(), curve_len: report.map_or(0, |report| report.curve_len),
                };
            }
            board.area.redraw(cx);
        }
        let slider = ui.slider(cx, ids!(training_scrub));
        if training.plays() {
            slider.set_value(cx, f64::from(training.progress()) * 100.);
        }
        let (now, all) = training.seconds();
        self.words.clear();
        let _ = write!(self.words, "{now:.2} / {all:.2} s");
        ui.label(cx, ids!(training_time)).set_text(cx, &self.words);
    }

    /// The rest, a few times a second. Every setter skips a value that it already shows.
    pub fn show(&mut self, cx: &mut Cx, ui: &WidgetRef, duck: &DuckSnapshot) {
        let training = &self.training;
        let is_known = training.names().any(|name| name == training.name);
        if !self.names.iter().map(String::as_str).eq(training.names().chain((!is_known).then_some(training.name.as_str()))) {
            self.names = training.names().map(str::to_string).chain((!is_known).then(|| training.name.clone())).collect();
            ui.drop_down(cx, ids!(training_pick)).set_labels(cx, self.names.clone());
        }
        if let Some(i) = self.names.iter().position(|name| *name == training.name) {
            ui.drop_down(cx, ids!(training_pick)).set_selected_item(cx, i);
        }
        let name = ui.text_input(cx, ids!(training_name));
        if name.text() != training.name {
            name.set_text(cx, &training.name);
        }
        ui.check_box(cx, ids!(training_varies)).set_active(cx, training.varies, Animate::No);
        let is_whole = training.program.is_ok();
        let train = ui.button(cx, ids!(training_train));
        train.set_text(cx, if training.is_training() { "Pause" } else { "Train" });
        train.set_enabled(cx, is_whole);
        let play = ui.button(cx, ids!(training_play));
        play.set_text(cx, if training.plays() { "Pause 3D" } else { "Play 3D" });
        play.set_enabled(cx, is_whole);
        ui.button(cx, ids!(training_save)).set_text(cx, if training.is_changed { "Save *" } else { "Save" });
        ui.button(cx, ids!(training_forget)).set_enabled(cx, training.is_saved() || training.is_changed);
        let perform = ui.button(cx, ids!(training_perform));
        perform.set_text(cx, match duck.source {
            _ if self.is_performing() => "Stop",
            DuckSource::LiveLink => "Perform on Elvis",
            DuckSource::Sim => "Perform in Sim",
        });
        let is_ready = training.current().and_then(|report| report.proof.as_ref()).is_some_and(|proof| proof.is_ready());
        perform.set_enabled(cx, is_ready || self.is_performing());
        self.words.clear();
        match &training.program {
            Ok(program) => size_words(program.pack(&training.packed).len(), &mut self.words),
            Err(_) => self.words.push_str("not compiled"),
        }
        ui.label(cx, ids!(training_size)).set_text(cx, &self.words);
        ui.widget(cx, ids!(training_fault)).set_visible(cx, !is_whole);
        ui.widget(cx, ids!(training_line)).set_visible(cx, is_whole);
        if let Err(fault) = &training.program {
            self.words.clear();
            let _ = write!(self.words, "{fault}");
            ui.label(cx, ids!(training_why)).set_text(cx, &self.words);
        }
        ui.label(cx, ids!(training_says)).set_text(cx, match training.current() {
            _ if !training.said.is_empty() => &training.said,
            Some(report) if report.settled => "Nothing better was found for a long time: training has ended.",
            _ => "",
        });
    }
}
