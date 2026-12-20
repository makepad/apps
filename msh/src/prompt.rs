//! The prompt: a line editor model with readline keys, syntax colouring,
//! ghost completion, history search and a file drop target. It is mounted
//! outside the scrollback, so typing never depends on its length.

use crate::render::{ellipsize, printable};
use crate::session_worker::Context;
use crate::theme::MshPalette;
use makepad_msh_core::{command, Completer};
use makepad_widgets::*;
use std::{ops::Range, path::{Path, PathBuf}, sync::Arc};

const LINE: f64 = 20.0;
const CRUMBS: f64 = 30.0;
const HISTORY_ROWS: usize = 8;

/// Quote a path so it parses as exactly one literal argument, never a flag,
/// a glob or a reference.
pub fn quote(path: &str) -> String {
    let plain = !path.is_empty()
        && !path.starts_with(['-', '~'])
        && path.chars().all(|c| c.is_alphanumeric() || "/._-+,:%".contains(c));
    if plain { path.to_owned() } else { format!("'{}'", path.replace('\'', "'\\''")) }
}

/// Byte ranges of the words, with quoted runs and `@(...)` islands atomic.
/// The flag says whether the text ends inside one of them.
fn words(text: &str) -> (Vec<Range<usize>>, bool) {
    let mut words = Vec::new();
    let mut chars = text.char_indices().peekable();
    let mut start = None;
    let (mut quote, mut depth, mut escaped) = (None, 0usize, false);
    while let Some((at, c)) = chars.next() {
        if escaped {
            escaped = false;
        } else if c == '\\' && quote != Some('\'') {
            escaped = true;
        } else if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if c == '"' || (c == '\'' && depth == 0) {
            quote = Some(c);
        } else if c == '(' && (depth > 0 || text[..at].ends_with('@')) {
            depth += 1;
        } else if c == ')' && depth > 0 {
            depth -= 1;
        } else if depth == 0 && c.is_whitespace() {
            if let Some(start) = start.take() {
                words.push(start..at);
            }
            continue;
        }
        start.get_or_insert(at);
    }
    if let Some(start) = start {
        words.push(start..text.len());
    }
    (words, quote.is_some() || depth > 0 || escaped)
}

/// Whether Enter should add a line instead of submitting.
pub fn incomplete(text: &str) -> bool {
    let tail = text.trim_end();
    words(text).1 || tail.ends_with('|') || tail.ends_with("&&") || text.ends_with('\\')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Plain,
    Head,
    Flag,
    Reference,
    Text,
    Splash,
    Operator,
}

/// Colour runs covering the words of `text`.
pub fn highlight(text: &str) -> Vec<(Range<usize>, Ink)> {
    if text.trim_start().starts_with('=') {
        return vec![(0..text.len(), Ink::Splash)];
    }
    let mut out = Vec::new();
    let mut head = true;
    let mut previous_end = 0;
    for word in words(text).0 {
        if text[previous_end..word.start].contains('\n') {
            head = true;
        }
        previous_end = word.end;
        let w = &text[word.clone()];
        let ink = if matches!(w, "|" | "||" | "&&" | "&" | ";" | ">" | ">>" | "<" | ">|" | "2>" | "=") {
            head = head || matches!(w, "|" | "||" | "&&" | "&" | ";" | "=");
            Ink::Operator
        } else if w.starts_with("@(") {
            head = false;
            Ink::Splash
        } else if head {
            head = w == "let";
            if w == "let" || w == "vm" || command(w.trim_end_matches(';')).is_some() || w.starts_with('@') {
                Ink::Head
            } else {
                Ink::Plain
            }
        } else if w.starts_with('-') {
            Ink::Flag
        } else if w.starts_with('$') {
            Ink::Reference
        } else if w.starts_with(['\'', '"']) {
            Ink::Text
        } else {
            Ink::Plain
        };
        if w.ends_with(';') && ink != Ink::Text {
            head = true;
        }
        out.push((word, ink));
    }
    out
}

/// The editable line. Offsets are bytes on character boundaries.
#[derive(Clone, Default)]
pub struct LineEditor {
    text: String,
    cursor: usize,
    anchor: Option<usize>,
    killed: String,
    history: Vec<String>,
    recalled: Option<usize>,
    stash: String,
}

impl LineEditor {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    pub fn set_text(&mut self, text: &str) {
        self.text = text.to_owned();
        self.cursor = self.text.len();
        self.anchor = None;
    }

    pub fn set_cursor(&mut self, at: usize, select: bool) {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        self.cursor = at;
    }

    pub fn selection(&self) -> Range<usize> {
        let anchor = self.anchor.unwrap_or(self.cursor);
        anchor.min(self.cursor)..anchor.max(self.cursor)
    }

    pub fn selected(&self) -> &str {
        &self.text[self.selection()]
    }

    fn remove(&mut self, range: Range<usize>) -> String {
        let removed = self.text[range.clone()].to_owned();
        self.text.replace_range(range.clone(), "");
        self.cursor = range.start;
        self.anchor = None;
        removed
    }

    pub fn insert(&mut self, input: &str) {
        let range = self.selection();
        self.remove(range);
        self.text.insert_str(self.cursor, input);
        self.cursor += input.len();
        self.recalled = None;
    }

    pub fn left_of(&self, at: usize) -> usize {
        self.text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    pub fn right_of(&self, at: usize) -> usize {
        self.text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
    }

    pub fn word_left(&self) -> usize {
        let head = self.text[..self.cursor].trim_end();
        head.rfind(char::is_whitespace).map_or(0, |i| self.right_of(i))
    }

    pub fn word_right(&self) -> usize {
        let tail = &self.text[self.cursor..];
        let skip = tail.len() - tail.trim_start().len();
        tail[skip..].find(char::is_whitespace).map_or(self.text.len(), |i| self.cursor + skip + i)
    }

    pub fn line_start(&self) -> usize {
        self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1)
    }

    pub fn line_end(&self) -> usize {
        self.text[self.cursor..].find('\n').map_or(self.text.len(), |i| self.cursor + i)
    }

    pub fn delete_back(&mut self) {
        let range = self.selection();
        if range.is_empty() {
            self.remove(self.left_of(self.cursor)..self.cursor);
        } else {
            self.remove(range);
        }
    }

    pub fn delete_forward(&mut self) {
        let range = self.selection();
        if range.is_empty() {
            self.remove(self.cursor..self.right_of(self.cursor));
        } else {
            self.remove(range);
        }
    }

    fn kill(&mut self, range: Range<usize>) {
        if !range.is_empty() {
            self.killed = self.remove(range);
        }
    }

    pub fn kill_to_end(&mut self) {
        let end = self.line_end();
        let end = if end == self.cursor { self.right_of(end) } else { end };
        self.kill(self.cursor..end);
    }

    pub fn kill_to_start(&mut self) {
        self.kill(self.line_start()..self.cursor);
    }

    pub fn kill_word(&mut self) {
        self.kill(self.word_left()..self.cursor);
    }

    pub fn yank(&mut self) {
        let text = self.killed.clone();
        self.insert(&text);
    }

    /// Take the line for submission and remember it.
    pub fn take(&mut self) -> String {
        let text = std::mem::take(&mut self.text);
        self.cursor = 0;
        self.anchor = None;
        self.recalled = None;
        if !text.trim().is_empty() && self.history.last() != Some(&text) {
            self.history.push(text.clone());
        }
        text
    }

    /// Up (`-1`) or down (`1`) through submitted commands.
    pub fn recall(&mut self, delta: isize) {
        let len = self.history.len();
        let next = match (self.recalled, delta < 0) {
            (None, true) if len > 0 => {
                self.stash = self.text.clone();
                Some(len - 1)
            }
            (Some(at), true) => Some(at.saturating_sub(1)),
            (Some(at), false) if at + 1 < len => Some(at + 1),
            (Some(_), false) => None,
            _ => return,
        };
        let text = next.map_or_else(|| self.stash.clone(), |i| self.history[i].clone());
        self.set_text(&text);
        self.recalled = next;
    }

    /// History entries containing the characters of `query` in order, newest
    /// first and without repeats.
    pub fn search(&self, query: &str) -> Vec<&str> {
        let query = query.to_lowercase();
        let mut found: Vec<&str> = Vec::new();
        for line in self.history.iter().rev() {
            let lower = line.to_lowercase();
            let mut chars = lower.chars();
            if query.chars().all(|q| chars.any(|c| c == q)) && !found.contains(&line.as_str()) {
                found.push(line);
            }
        }
        found
    }

    /// Put dropped files at the nearest argument boundary. Never submits.
    pub fn insert_paths(&mut self, paths: &[PathBuf]) {
        let joined: Vec<String> = paths.iter().filter_map(|p| p.to_str()).map(quote).collect();
        if joined.is_empty() {
            return;
        }
        let inside = words(&self.text).0.into_iter().find(|w| w.start < self.cursor && self.cursor < w.end);
        let at = inside.map_or(self.cursor, |w| w.end);
        self.set_cursor(at, false);
        let lead = self.text[..at].chars().next_back().is_some_and(|c| !c.is_whitespace());
        let trail = self.text[at..].chars().next().is_none_or(|c| !c.is_whitespace());
        let mut input = String::new();
        if lead {
            input.push(' ');
        }
        input.push_str(&joined.join(" "));
        if trail {
            input.push(' ');
        }
        self.insert(&input);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum PromptAction {
    #[default]
    None,
    Submit(String),
    Interrupt,
    ClearScreen,
}

/// An open completion cycle: what was typed and which candidate is shown.
struct Cycle {
    start: usize,
    choices: Vec<String>,
    at: usize,
}

struct History {
    query: String,
    at: usize,
}

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.widgets.MshPromptBase = #(MshPrompt::register_widget(vm))
    mod.widgets.MshPrompt = set_type_default() do mod.widgets.MshPromptBase{
        width: Fill
        height: Fit
        draw_mono +: {text_style: theme.font_code{font_size: 10.5}}
        draw_ui +: {text_style: theme.font_regular{font_size: 9.0}}
    }
}

#[derive(Script, Widget)]
pub struct MshPrompt {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[layout]
    layout: Layout,
    #[redraw]
    #[live]
    draw_box: crate::render::DrawMshBox,
    #[live]
    draw_mono: DrawText,
    #[live]
    draw_ui: DrawText,
    #[rust]
    pub editor: LineEditor,
    #[rust]
    palette: MshPalette,
    #[rust]
    context: Arc<Context>,
    #[rust]
    cycle: Option<Cycle>,
    #[rust]
    history: Option<History>,
    #[rust]
    drop_hover: bool,
    #[rust]
    focus_wanted: bool,
    #[rust]
    cell: f64,
    #[rust]
    area: Area,
    /// Top left of the first input character, for hit testing.
    #[rust]
    origin: DVec2,
    #[rust]
    crumbs: Vec<(Rect, PathBuf)>,
}

impl ScriptHook for MshPrompt {
    fn on_after_apply(&mut self, vm: &mut ScriptVm, _apply: &Apply, _scope: &mut Scope, _value: ScriptValue) {
        self.palette = MshPalette::for_vm(vm);
    }
}

impl MshPrompt {
    pub fn set_context(&mut self, cx: &mut Cx, context: Arc<Context>) {
        self.context = context;
        self.cycle = None;
        self.area.redraw(cx);
    }

    /// Replace the line with an editable proposal. Nothing runs.
    pub fn draft(&mut self, cx: &mut Cx, text: &str) {
        self.editor.set_text(text);
        self.cycle = None;
        self.history = None;
        self.focus(cx);
    }

    pub fn focus(&mut self, cx: &mut Cx) {
        if self.area.is_valid(cx) {
            cx.set_key_focus(self.area);
        } else {
            self.focus_wanted = true;
        }
        self.area.redraw(cx);
    }

    fn completer(&self) -> Completer {
        Completer {
            paths: self.context.names.clone(),
            blocks: self.context.blocks.clone(),
            fields: self.context.fields.clone(),
            bindings: self.context.bindings.clone(),
        }
    }

    /// Candidates for the word ending at the cursor, and where it starts.
    fn candidates(&self) -> Option<(usize, Vec<String>)> {
        let before = &self.editor.text()[..self.editor.cursor()];
        let start = before.rfind(|c: char| c.is_whitespace() || "|&;".contains(c)).map_or(0, |i| i + 1);
        if start == before.len() {
            return None;
        }
        let choices = self.completer().complete(before);
        (!choices.is_empty()).then_some((start, choices))
    }

    /// The greyed remainder of the first completion.
    fn ghost(&self) -> Option<String> {
        if self.cycle.is_some() || self.editor.cursor() != self.editor.text().len() {
            return None;
        }
        let (start, choices) = self.candidates()?;
        let typed = &self.editor.text()[start..];
        choices.first()?.strip_prefix(typed).filter(|rest| !rest.is_empty()).map(str::to_owned)
    }

    fn complete(&mut self, back: bool) {
        match &mut self.cycle {
            Some(cycle) => {
                let n = cycle.choices.len();
                cycle.at = (cycle.at + if back { n - 1 } else { 1 }) % n;
            }
            None => {
                let Some((start, choices)) = self.candidates() else { return };
                let at = if back { choices.len() - 1 } else { 0 };
                self.cycle = Some(Cycle { start, choices, at });
            }
        }
        let Some(cycle) = &self.cycle else { return };
        let (start, choice) = (cycle.start, cycle.choices[cycle.at].clone());
        let end = self.editor.cursor();
        self.editor.set_cursor(start, false);
        self.editor.set_cursor(end, true);
        self.editor.insert(&choice);
    }

    fn history_matches(&self) -> Vec<String> {
        let Some(history) = &self.history else { return Vec::new() };
        self.editor.search(&history.query).into_iter().take(HISTORY_ROWS).map(str::to_owned).collect()
    }

    fn key(&mut self, cx: &mut Cx, key: KeyEvent) {
        let KeyModifiers { shift, control, alt, logo, .. } = key.modifiers;
        if self.history.is_some() && self.history_key(key.key_code, control) {
            return;
        }
        if !matches!(key.key_code, KeyCode::Tab | KeyCode::Shift) {
            self.cycle = None;
        }
        let e = &mut self.editor;
        let end = e.text().len();
        match key.key_code {
            KeyCode::ReturnKey | KeyCode::NumpadEnter => {
                if shift || incomplete(e.text()) {
                    e.insert("\n");
                } else {
                    let line = e.take();
                    cx.widget_action(self.uid, PromptAction::Submit(line));
                }
            }
            KeyCode::Tab => self.complete(shift),
            KeyCode::KeyA if control => e.set_cursor(e.line_start(), shift),
            KeyCode::KeyA if logo => {
                e.set_cursor(0, false);
                e.set_cursor(end, true);
            }
            KeyCode::KeyE if control => {
                if e.cursor() == end {
                    self.accept_ghost();
                } else {
                    e.set_cursor(e.line_end(), shift);
                }
            }
            KeyCode::KeyB if control => e.set_cursor(e.left_of(e.cursor()), shift),
            KeyCode::KeyF if control => e.set_cursor(e.right_of(e.cursor()), shift),
            KeyCode::KeyB if alt => e.set_cursor(e.word_left(), shift),
            KeyCode::KeyF if alt => e.set_cursor(e.word_right(), shift),
            KeyCode::KeyW if control => e.kill_word(),
            KeyCode::KeyU if control => e.kill_to_start(),
            KeyCode::KeyK if control => e.kill_to_end(),
            KeyCode::KeyY if control => e.yank(),
            KeyCode::KeyD if control => e.delete_forward(),
            KeyCode::KeyL if control => cx.widget_action(self.uid, PromptAction::ClearScreen),
            KeyCode::KeyC if control && shift => cx.copy_to_clipboard(&e.text()[e.selection()]),
            // With a selection Ctrl+C is the platform's copy.
            KeyCode::KeyC if control && e.selection().is_empty() => {
                e.set_text("");
                cx.widget_action(self.uid, PromptAction::Interrupt);
            }
            KeyCode::KeyR if control => self.history = Some(History { query: String::new(), at: 0 }),
            KeyCode::Escape => e.set_cursor(e.cursor(), false),
            KeyCode::Backspace if alt => e.kill_word(),
            KeyCode::Backspace => e.delete_back(),
            KeyCode::Delete => e.delete_forward(),
            KeyCode::ArrowLeft if alt => e.set_cursor(e.word_left(), shift),
            KeyCode::ArrowRight if alt => e.set_cursor(e.word_right(), shift),
            KeyCode::ArrowLeft => e.set_cursor(e.left_of(e.cursor()), shift),
            KeyCode::ArrowRight => {
                if e.cursor() == end && !shift {
                    self.accept_ghost();
                } else {
                    e.set_cursor(e.right_of(e.cursor()), shift);
                }
            }
            KeyCode::Home => e.set_cursor(e.line_start(), shift),
            KeyCode::End => e.set_cursor(e.line_end(), shift),
            KeyCode::ArrowUp => {
                if e.line_start() == 0 {
                    e.recall(-1);
                } else {
                    let column = e.cursor() - e.line_start();
                    e.set_cursor(e.line_start() - 1, shift);
                    e.set_cursor((e.line_start() + column).min(e.line_end()), shift);
                }
            }
            KeyCode::ArrowDown => {
                if e.line_end() == end {
                    e.recall(1);
                } else {
                    let column = e.cursor() - e.line_start();
                    e.set_cursor(e.line_end() + 1, shift);
                    e.set_cursor((e.line_start() + column).min(e.line_end()), shift);
                }
            }
            _ => {}
        }
        self.area.redraw(cx);
    }

    fn accept_ghost(&mut self) {
        if let Some(rest) = self.ghost() {
            self.editor.insert(&rest);
        }
    }

    /// Keys while the history list is up; false passes the key on.
    fn history_key(&mut self, code: KeyCode, control: bool) -> bool {
        let matches = self.history_matches();
        let Some(history) = &mut self.history else { return false };
        match code {
            KeyCode::Escape => self.history = None,
            KeyCode::KeyC | KeyCode::KeyG if control => self.history = None,
            KeyCode::ReturnKey | KeyCode::NumpadEnter | KeyCode::Tab => {
                if let Some(line) = matches.get(history.at) {
                    self.editor.set_text(line);
                }
                self.history = None;
            }
            KeyCode::ArrowUp => history.at = (history.at + 1).min(matches.len().saturating_sub(1)),
            KeyCode::KeyR if control => history.at = (history.at + 1) % matches.len().max(1),
            KeyCode::ArrowDown => history.at = history.at.saturating_sub(1),
            KeyCode::Backspace => {
                history.query.pop();
                history.at = 0;
            }
            _ => {}
        }
        true
    }

    /// The byte offset of the character cell under `at`.
    fn offset_at(&self, at: DVec2) -> usize {
        let row = ((at.y - self.origin.y) / LINE).floor().max(0.0) as usize;
        let column = ((at.x - self.origin.x) / self.cell.max(1.0)).round().max(0.0) as usize;
        let mut start = 0;
        for (i, line) in self.editor.text().split('\n').enumerate() {
            if i == row || start + line.len() == self.editor.text().len() {
                return start + line.char_indices().nth(column).map_or(line.len(), |(i, _)| i);
            }
            start += line.len() + 1;
        }
        start
    }

    fn fill(&mut self, cx: &mut Cx2d, rect: Rect, color: Vec4f, radius: f32) {
        self.draw_box.color = color;
        self.draw_box.radius = radius;
        self.draw_box.draw_abs(cx, rect);
    }

    fn mono(&mut self, cx: &mut Cx2d, pos: DVec2, height: f64, color: Vec4f, text: &str) {
        self.draw_mono.color = color;
        let line = self.draw_mono.prepare_single_line_run(cx, "Hg")
            .map_or(14.0, |run| (run.ascender_in_lpxs - run.descender_in_lpxs) as f64);
        self.draw_mono.draw_abs(cx, pos + dvec2(0.0, (height - line) * 0.5), text);
    }

    /// Draw `text` in the UI face centred in a row; returns its width.
    fn ui(&mut self, cx: &mut Cx2d, pos: DVec2, height: f64, color: Vec4f, text: &str) -> f64 {
        self.draw_ui.color = color;
        let (width, line) = self.draw_ui.prepare_single_line_run(cx, text).map_or((0.0, 12.0), |run| {
            (run.width_in_lpxs as f64, (run.ascender_in_lpxs - run.descender_in_lpxs) as f64)
        });
        self.draw_ui.draw_abs(cx, pos + dvec2(0.0, (height - line) * 0.5), text);
        width
    }

    /// Provider badge and clickable working directory.
    fn draw_crumbs(&mut self, cx: &mut Cx2d, rect: Rect) {
        let palette = self.palette;
        let provider = if cfg!(makepad_os) { "MakepadOS" } else { "Host" };
        let badge = Rect { pos: rect.pos + dvec2(12.0, 5.0), size: dvec2(10.0, 20.0) };
        let width = self.draw_ui.prepare_single_line_run(cx, provider).map_or(30.0, |r| r.width_in_lpxs as f64);
        self.fill(cx, Rect { size: dvec2(width + 16.0, badge.size.y), ..badge }, palette.select, 10.0);
        self.ui(cx, badge.pos + dvec2(8.0, 0.0), badge.size.y, palette.strong, provider);
        let mut x = badge.pos.x + width + 26.0;
        let cwd = self.context.cwd.clone();
        let home = self.context.home.clone();
        let mut chain: Vec<&Path> = cwd.ancestors().collect();
        chain.reverse();
        // Everything above home reads as `~`.
        if !home.as_os_str().is_empty() && cwd.starts_with(&home) {
            chain.retain(|p| p.starts_with(&home));
        }
        let names: Vec<String> = chain.iter().map(|path| {
            if *path == home.as_path() {
                "~".to_owned()
            } else {
                path.file_name().map_or_else(|| "/".to_owned(), |n| printable(&n.to_string_lossy()))
            }
        }).collect();
        // A deep path keeps its tail on screen.
        let budget = ((rect.size.x - (x - rect.pos.x) - 20.0) / 7.0).max(0.0) as usize;
        let mut first = names.len().saturating_sub(1);
        let mut used = names.last().map_or(0, |n| n.len() + 3);
        while first > 0 && used + names[first - 1].len() + 3 <= budget {
            first -= 1;
            used += names[first].len() + 3;
        }
        for i in first..names.len() {
            if i > first {
                x += self.ui(cx, dvec2(x, rect.pos.y + 5.0), 20.0, palette.dim, "›") + 4.0;
            }
            let last = i + 1 == names.len();
            let color = if last { palette.strong } else { palette.dim };
            let width = self.ui(cx, dvec2(x + 4.0, rect.pos.y + 5.0), 20.0, color, &names[i]);
            self.crumbs.push((Rect { pos: dvec2(x, rect.pos.y + 5.0), size: dvec2(width + 8.0, 20.0) }, chain[i].to_path_buf()));
            x += width + 12.0;
        }
    }
}

impl Widget for MshPrompt {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        match event.drag_hits(cx, self.area) {
            DragHit::Drag(drag) => {
                let over = drag.state != DragState::Out && !crate::drag::dropped_paths(&drag.items).is_empty();
                if over {
                    *drag.response.lock().unwrap_or_else(|e| e.into_inner()) = DragResponse::Copy;
                }
                if over != self.drop_hover {
                    self.drop_hover = over;
                    self.area.redraw(cx);
                }
                return;
            }
            DragHit::Drop(drop) => {
                self.drop_hover = false;
                self.editor.insert_paths(&crate::drag::dropped_paths(&drop.items));
                self.cycle = None;
                self.focus(cx);
                return;
            }
            _ => {}
        }
        if matches!(event, Event::DragEnd) && self.drop_hover {
            self.drop_hover = false;
            self.area.redraw(cx);
        }
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                let crumb = self.crumbs.iter().any(|(r, _)| r.contains(e.abs));
                cx.set_cursor(if crumb { MouseCursor::Hand } else { MouseCursor::Text });
            }
            Hit::FingerDown(e) if e.is_primary_hit() => {
                cx.set_key_focus_from_user(self.area);
                if let Some((_, path)) = self.crumbs.iter().find(|(r, _)| r.contains(e.abs)) {
                    let line = format!("cd {}", quote(&path.to_string_lossy()));
                    self.draft(cx, &line);
                } else {
                    let at = self.offset_at(e.abs);
                    self.editor.set_cursor(at, e.modifiers.shift);
                    self.area.redraw(cx);
                }
            }
            Hit::FingerMove(e) => {
                let at = self.offset_at(e.abs);
                self.editor.set_cursor(at, true);
                self.area.redraw(cx);
            }
            Hit::KeyDown(key) => self.key(cx, key),
            Hit::TextInput(input) => {
                let text: String = input.input.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
                if let Some(history) = &mut self.history {
                    history.query.push_str(&text);
                    history.at = 0;
                } else if !text.is_empty() {
                    self.cycle = None;
                    self.editor.insert(&text);
                }
                self.area.redraw(cx);
            }
            Hit::TextCopy(copy) => {
                if !self.editor.selection().is_empty() {
                    *copy.response.borrow_mut() = Some(self.editor.selected().to_owned());
                }
            }
            Hit::TextCut(cut) => {
                if !self.editor.selection().is_empty() {
                    *cut.response.borrow_mut() = Some(self.editor.selected().to_owned());
                    self.editor.delete_back();
                    self.area.redraw(cx);
                }
            }
            Hit::KeyFocus(_) | Hit::KeyFocusLost(_) => self.area.redraw(cx),
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        if self.cell == 0.0 {
            self.cell = self.draw_mono.prepare_single_line_run(cx, "0000000000")
                .map_or(8.0, |run| run.width_in_lpxs as f64 / 10.0);
        }
        let palette = self.palette;
        let text = self.editor.text().to_owned();
        let lines: Vec<&str> = text.split('\n').collect();
        let matches = self.history_matches();
        let history_height = if self.history.is_some() { (matches.len() + 1) as f64 * LINE + 8.0 } else { 0.0 };
        let height = CRUMBS + history_height + lines.len() as f64 * LINE + 22.0;
        let rect = cx.walk_turtle_with_area(&mut self.area, Walk { height: Size::Fixed(height), ..walk });
        self.crumbs.clear();
        self.fill(cx, rect, palette.bg, 0.0);
        self.fill(cx, Rect { pos: rect.pos, size: dvec2(rect.size.x, 1.0) }, palette.border, 0.0);
        self.draw_crumbs(cx, Rect { pos: rect.pos, size: dvec2(rect.size.x, CRUMBS) });

        let mut y = rect.pos.y + CRUMBS;
        if let Some(history) = &self.history {
            let (query, chosen) = (history.query.clone(), history.at);
            let card = Rect { pos: dvec2(rect.pos.x + 10.0, y), size: dvec2(rect.size.x - 20.0, history_height - 4.0) };
            self.fill(cx, card, palette.panel, 8.0);
            // Newest match nearest the line, like a shell's reverse search.
            for (i, line) in matches.iter().enumerate() {
                let row = dvec2(card.pos.x + 4.0, card.pos.y + 2.0 + (matches.len() - 1 - i) as f64 * LINE);
                if i == chosen {
                    self.fill(cx, Rect { pos: row, size: dvec2(card.size.x - 8.0, LINE) }, palette.select, 5.0);
                }
                let room = ((card.size.x - 24.0) / self.cell.max(1.0)) as usize;
                let line = ellipsize(&printable(&line.replace('\n', " ⏎ ")), room);
                self.mono(cx, row + dvec2(8.0, 0.0), LINE, palette.text, &line);
            }
            let foot = dvec2(card.pos.x + 12.0, card.pos.y + 2.0 + matches.len() as f64 * LINE);
            self.ui(cx, foot, LINE, palette.dim, &format!("history search: {query}▏"));
            y += history_height;
        }

        let field = Rect { pos: dvec2(rect.pos.x + 10.0, y), size: dvec2(rect.size.x - 20.0, lines.len() as f64 * LINE + 12.0) };
        let focused = cx.cx.has_key_focus(self.area);
        let edge = if self.drop_hover { palette.accent } else if focused { palette.accent } else { palette.border };
        let ring = if self.drop_hover { 2.0 } else { 1.0 };
        self.fill(cx, field, edge, 9.0);
        let inner = Rect { pos: field.pos + dvec2(ring, ring), size: field.size - dvec2(ring * 2.0, ring * 2.0) };
        self.fill(cx, inner, palette.bg, 8.0);
        if self.drop_hover {
            self.fill(cx, inner, palette.hover, 8.0);
        }
        self.origin = field.pos + dvec2(32.0, 6.0);
        self.mono(cx, field.pos + dvec2(12.0, 6.0), LINE, palette.accent, "❯");

        let runs = highlight(&text);
        let selection = self.editor.selection();
        let cursor = self.editor.cursor();
        let cell = self.cell;
        let mut start = 0;
        for (row, line) in lines.iter().enumerate() {
            let end = start + line.len();
            let top = self.origin + dvec2(0.0, row as f64 * LINE);
            let x = |at: usize| text[start..at].chars().count() as f64 * cell;
            if selection.start < end && selection.end > start {
                let (from, to) = (selection.start.max(start), selection.end.min(end));
                self.fill(cx, Rect { pos: top + dvec2(x(from), 1.0), size: dvec2(x(to) - x(from), LINE - 2.0) }, palette.select, 3.0);
            }
            let mut at = start;
            for (run, ink) in runs.iter().filter(|(r, _)| r.start < end && r.end > start) {
                let (from, to) = (run.start.max(start), run.end.min(end));
                if from > at {
                    self.mono(cx, top + dvec2(x(at), 0.0), LINE, palette.text, &printable(&text[at..from]));
                }
                let color = match ink {
                    Ink::Plain => palette.strong,
                    Ink::Head => palette.head,
                    Ink::Flag => palette.flag,
                    Ink::Reference => palette.reference,
                    Ink::Text => palette.string,
                    Ink::Splash => palette.splash,
                    Ink::Operator => palette.dim,
                };
                self.mono(cx, top + dvec2(x(from), 0.0), LINE, color, &printable(&text[from..to]));
                at = to;
            }
            if at < end {
                self.mono(cx, top + dvec2(x(at), 0.0), LINE, palette.text, &printable(&text[at..end]));
            }
            if focused && cursor >= start && cursor <= end {
                let caret = top + dvec2(x(cursor), 2.0);
                self.fill(cx, Rect { pos: caret, size: dvec2(1.5, LINE - 4.0) }, palette.accent, 0.0);
                cx.cx.show_text_ime(self.area, caret + dvec2(0.0, LINE - rect.pos.y) - dvec2(rect.pos.x, 0.0));
            }
            start = end + 1;
        }
        let tail = lines.last().map_or(0, |l| l.chars().count()) as f64 * cell;
        let after = self.origin + dvec2(tail, (lines.len() - 1) as f64 * LINE);
        if text.is_empty() {
            self.ui(cx, after + dvec2(4.0, 0.0), LINE, palette.dim, "Type a command, or drop files here");
        } else if let Some(ghost) = self.ghost() {
            self.mono(cx, after, LINE, palette.dim, &printable(&ghost));
        }
        if self.focus_wanted {
            self.focus_wanted = false;
            cx.cx.set_key_focus(self.area);
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> LineEditor {
        let mut e = LineEditor::default();
        e.insert(text);
        e
    }

    #[test]
    fn readline_keys_edit_words_and_lines() {
        let mut e = typed("cp one two");
        e.kill_word();
        assert_eq!(e.text(), "cp one ");
        e.kill_to_start();
        assert_eq!(e.text(), "");
        e.yank();
        assert_eq!(e.text(), "cp one ");
        e.set_cursor(0, false);
        e.kill_to_end();
        assert_eq!(e.text(), "");
        e.insert("é ü");
        e.delete_back();
        e.set_cursor(0, false);
        e.delete_forward();
        assert_eq!(e.text(), " ");
    }

    #[test]
    fn history_recalls_and_searches() {
        let mut e = typed("ls -l");
        e.take();
        e.insert("cat notes");
        e.take();
        e.insert("dra");
        e.recall(-1);
        e.recall(-1);
        assert_eq!(e.text(), "ls -l");
        e.recall(1);
        e.recall(1);
        assert_eq!(e.text(), "dra");
        assert_eq!(e.search("ct"), ["cat notes"]);
        assert_eq!(e.search(""), ["cat notes", "ls -l"]);
    }

    #[test]
    fn dropped_paths_are_quoted_at_an_argument_boundary_and_never_submitted() {
        let mut e = typed("cat  | wc");
        e.set_cursor(4, false);
        e.insert_paths(&["/tmp/a b".into(), "-rf".into()]);
        assert_eq!(e.text(), "cat '/tmp/a b' '-rf' | wc");
        assert!(e.history().is_empty(), "a drop must not run anything");
        let mut e = typed("open");
        e.set_cursor(2, false);
        e.insert_paths(&["/x/it's".into()]);
        assert_eq!(e.text(), "open '/x/it'\\''s' ");
        assert!(!e.text().contains('\n'));
        assert_eq!(quote("/a/b.txt"), "/a/b.txt");
        assert_eq!(quote("~x"), "'~x'");
        assert_eq!(quote("*.rs"), "'*.rs'");
    }

    #[test]
    fn colours_follow_the_grammar_and_open_input_continues() {
        let inks: Vec<Ink> = highlight("ls -l $1 | where @(|r| r.size > 1MiB)").into_iter().map(|r| r.1).collect();
        assert_eq!(inks, [Ink::Head, Ink::Flag, Ink::Reference, Ink::Operator, Ink::Head, Ink::Splash]);
        assert_eq!(highlight("= 1 + 2")[0].1, Ink::Splash);
        assert!(incomplete("echo 'open") && incomplete("ls |") && incomplete("where @(|r| (r)"));
        assert!(!incomplete("echo 'a|'") && !incomplete("ls"));
    }
}
