//! Derived data indexed by the VT's eviction-stable absolute rows. Only the
//! mutable screen and rows that just entered history need reinspection.
use crate::term::{Row, Screen};
use std::collections::VecDeque;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub(crate) enum Mark {
    #[default]
    Plain,
    Success,
    Warning,
    Error,
}

pub(crate) fn classify(line: &str) -> Mark {
    let mut result = Mark::Plain;
    for word in line.split(|c: char| !c.is_alphanumeric() && c != '_') {
        if ["error", "panic", "panicked", "failed", "fatal"].iter().any(|w| word.eq_ignore_ascii_case(w)) {
            return Mark::Error;
        }
        if word.eq_ignore_ascii_case("warn") || word.eq_ignore_ascii_case("warning") {
            result = Mark::Warning;
        } else if ["ok", "pass", "passed", "finished"].iter().any(|w| word.eq_ignore_ascii_case(w)) {
            result = result.max(Mark::Success);
        }
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub row: u64,
    pub last: u64,
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn columns(self, row: u64, cols: usize) -> (usize, usize) {
        (if row == self.row { self.start } else { 0 }, if row == self.last { self.end } else { cols })
    }
}

/// A reusable logical line. One byte boundary per glyph keeps both wide
/// characters and combining sequences anchored to their displayed cells.
#[derive(Default)]
pub(crate) struct LogicalLine {
    text: String,
    cells: Vec<(usize, u64, usize, usize)>,
}

impl LogicalLine {
    fn append(&mut self, abs: u64, row: &Row) {
        for (col, cell) in row.cells.iter().enumerate() {
            let width = cell.content.width() as usize;
            if width > 0 {
                cell.content.push_text(&mut self.text);
                self.cells.push((self.text.len(), abs, col, col+width));
            }
        }
    }

    fn span(&self, offset: usize, length: usize) -> Span {
        let start = self.cells.partition_point(|c| c.0 <= offset);
        let end = self.cells.partition_point(|c| c.0 < offset + length);
        let (_, row, start, _) = self.cells[start];
        let (_, last, _, end) = self.cells[end];
        Span { row, last, start, end }
    }

    fn clear(&mut self) {
        self.text.clear();
        self.cells.clear();
    }

    pub fn link_at(&mut self, screen: &Screen, abs: u64, col: usize) -> Option<(Span, String)> {
        self.clear();
        let mut i = screen.virtual_of_absolute(abs)?;
        while i > 0 && screen.row_virtual(i-1)?.wrapped { i -= 1; }
        while let Some(row) = screen.row_virtual(i) {
            self.append(screen.absolute_of_virtual(i), row);
            if !row.wrapped { break; }
            i += 1;
        }
        let line = self.text.as_str();
        for token in line.split_whitespace() {
            let target = token.trim_start_matches(['(', '[', '"', '\'', '<'])
                .trim_end_matches([')', ']', '"', '\'', '>', ',', ';', '.', ':']);
            let url = target.starts_with("https://") || target.starts_with("http://");
            let source = target.rsplit_once(':').is_some_and(|(path, line)| {
                (path.contains('.') || path.contains('/') || path.contains('\\')) && line.parse::<u32>().is_ok()
            });
            if !url && !source { continue; }
            let offset = target.as_ptr() as usize - line.as_ptr() as usize;
            let span = self.span(offset, target.len());
            if (span.row, span.start) <= (abs,col) && (abs,col) < (span.last, span.end) {
                return Some((span, target.into()));
            }
        }
        None
    }
}

#[derive(Default)]
pub(crate) struct Search {
    pub query: String,
    pub hits: VecDeque<Span>,
    pub current: usize,
    line: LogicalLine,
}

impl Search {
    pub fn update(&mut self, screen: &Screen, mut from: usize) {
        let selected = self.hits.get(self.current).copied();
        while self.hits.front().is_some_and(|s| s.row < screen.evicted) { self.hits.pop_front(); }
        while from > 0 && screen.row_virtual(from-1).is_some_and(|r| r.wrapped) { from -= 1; }
        let start = screen.absolute_of_virtual(from);
        while self.hits.back().is_some_and(|s| s.row >= start) { self.hits.pop_back(); }
        if self.query.is_empty() { return; }
        self.line.clear();
        for index in from..screen.total_rows() {
            let Some(row) = screen.row_virtual(index) else { continue };
            self.line.append(screen.absolute_of_virtual(index), row);
            if row.wrapped && index+1 < screen.total_rows() { continue; }
            self.line.text.make_ascii_lowercase();
            for (offset, _) in self.line.text.match_indices(&self.query) {
                self.hits.push_back(self.line.span(offset, self.query.len()));
            }
            self.line.clear();
        }
        self.current = selected.map(|s| self.hits.partition_point(|h| (h.row, h.start) < (s.row, s.start)))
            .unwrap_or(self.hits.len()).min(self.hits.len().saturating_sub(1));
    }

    pub fn step(&mut self, back: bool) {
        let n = self.hits.len();
        if n > 0 { self.current = (self.current + if back { n - 1 } else { 1 }) % n; }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Line {
    pub mark: Mark,
    pub density: f32,
    pub changed: Option<f64>,
    pub first: usize,
    pub end: usize,
    hash: u64,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Bin {
    pub density: f32,
    pub mark: Mark,
    pub command: bool,
}

pub(crate) struct Block {
    pub text: String,
    pub row: u64,
    pub output: u64,
    pub end: u64,
    pub started: f64,
    pub duration: Option<f64>,
    pub errors: usize,
    pub warnings: usize,
    pub exit: Option<u8>,
    last_output: Option<f64>,
}

impl Block {
    pub fn mark(&self) -> Mark {
        if self.errors > 0 || self.exit.is_some_and(|code| code != 0) { Mark::Error }
        else if self.warnings > 0 { Mark::Warning }
        else if self.exit == Some(0) { Mark::Success }
        else { Mark::Plain }
    }

    fn count(&mut self, mark: Mark, add: bool) {
        let count = match mark {
            Mark::Error => &mut self.errors,
            Mark::Warning => &mut self.warnings,
            _ => return,
        };
        *count = if add { *count + 1 } else { count.saturating_sub(1) };
    }
}

#[derive(Default)]
pub(crate) struct History {
    pub blocks: VecDeque<Block>,
    pub search: Search,
    pub lines: VecDeque<Line>,
    pub bins: Vec<Bin>,
    base: u64,
    frozen: u64,
    alternate: bool,
    dirty: bool,
    scratch: String,
    running: bool,
    pending: Option<(u64, f64)>,
}

fn command(line: &str) -> &str {
    // Use only what the PTY echoed. Never record the input byte stream
    // (which can include passwords or other non-echoed input).
    let line = line.trim_end();
    let mut start = 0;
    for (i, c) in line.char_indices() {
        if "$#%❯➜>λ".contains(c) {
            let after = i + c.len_utf8();
            if after == line.len() || line[after..].starts_with(' ') {
                start = after;
                break;
            }
        }
    }
    line[start..].trim()
}

impl History {
    pub fn submit(&mut self, screen: &Screen, now: f64) {
        let row = screen.absolute_of_virtual(screen.scrollback.len() + screen.cursor.y);
        let last = self.blocks.back().and_then(|b| b.last_output).unwrap_or(now);
        self.finish(last, None, row);
        self.pending = Some((row, now));
        self.capture(screen, row);
    }

    fn capture(&mut self, screen: &Screen, row: u64) {
        let Some((_, started)) = self.pending else { return };
        let Some(mut index) = screen.virtual_of_absolute(row) else { return };
        while index > 0 && screen.row_virtual(index - 1).is_some_and(|r| r.wrapped) { index -= 1; }
        let start = screen.absolute_of_virtual(index);
        let mut line = String::new();
        while let Some(r) = screen.row_virtual(index) {
            line.push_str(&r.text());
            index += 1;
            if !r.wrapped { break; }
        }
        let text = command(&line);
        if text.is_empty() { return; }
        let output = screen.absolute_of_virtual(index);
        // A prompt can be redrawn in place, or Enter repeated before an echo.
        while self.blocks.back().is_some_and(|b| b.row >= start) { self.blocks.pop_back(); }
        self.blocks.push_back(Block {
            text: text.to_string(), row: start, output, end: output, started, duration: None,
            errors: 0, warnings: 0, exit: None, last_output: None,
        });
        self.pending = None;
        self.running = true;
        self.dirty = true;
    }

    pub fn finish(&mut self, now: f64, exit: Option<u8>, end: u64) {
        self.pending = None;
        if self.running || exit.is_some() {
            if let Some(b) = self.blocks.back_mut() {
                b.duration = Some((now - b.started).max(0.0));
                b.end = end.max(b.output);
                b.exit = exit;
            }
            self.running = false;
        }
    }

    /// Freeze a fallback duration before the shell echoes the next input.
    pub fn editing(&mut self) {
        if let Some(b) = self.blocks.back() {
            if let Some(last) = b.last_output { self.finish(last, None, b.end); }
        }
    }

    pub fn settle(&mut self, now: f64) {
        if !self.running { return; }
        if let Some(b) = self.blocks.back_mut() {
            if let Some(last) = b.last_output.filter(|last| now - last >= 0.35) {
                b.duration = Some(last - b.started);
            }
        }
    }

    pub fn adjacent_output(&self, top: u64, back: bool) -> Option<u64> {
        // A jump leaves one row above the output, including wrapped prompts.
        // Skip commands already visible when the viewport is at the live end.
        let anchor = top.saturating_add(1);
        let index = if back {
            self.blocks.partition_point(|b| b.output < anchor).checked_sub(1)?
        } else {
            self.blocks.partition_point(|b| b.output <= anchor)
        };
        self.blocks.get(index).map(|b| b.output)
    }

    pub fn copy_output(&self, screen: &Screen) -> Option<String> {
        let b = self.blocks.back()?;
        let mut out = String::new();
        for abs in b.output.max(screen.evicted)..b.end {
            let Some(r) = screen.virtual_of_absolute(abs).and_then(|i| screen.row_virtual(i)) else { break };
            out.push_str(&r.text());
            if !r.wrapped { out.push('\n'); }
        }
        (!out.is_empty()).then_some(out)
    }

    pub fn line(&self, abs: u64) -> Line {
        abs.checked_sub(self.base).and_then(|idx| self.lines.get(idx as usize)).copied().unwrap_or_default()
    }

    pub fn update(&mut self, screen: &Screen, alternate: bool, now: f64, reset: bool) -> Mark {
        let rebuild = reset || alternate != self.alternate || self.base > screen.evicted;
        if rebuild {
            self.lines.clear();
            self.frozen = 0;
            self.alternate = alternate;
        }
        let cursor = screen.absolute_of_virtual(screen.scrollback.len() + screen.cursor.y);
        if !alternate {
            if let Some((row, _)) = self.pending {
                self.capture(screen, row);
                if cursor > row { self.pending = None; }
            }
            let end = screen.absolute_of_virtual(screen.total_rows());
            if self.blocks.back().is_some_and(|b| b.row >= end) {
                self.blocks.clear();
                self.running = false;
            }
            while self.blocks.front().is_some_and(|b| b.row < screen.evicted) {
                self.blocks.pop_front();
            }
            if self.running && !reset {
                if let Some(b) = self.blocks.back_mut() {
                    if cursor >= b.output {
                        b.end = cursor;
                        if cursor > b.output || screen.active[screen.cursor.y].cells.iter()
                            .any(|c| c.content.primary().is_some_and(|c| !c.is_whitespace())) {
                            b.last_output = Some(now);
                            b.duration = None;
                        }
                    }
                }
            }
        }
        self.dirty = true;
        let evicted = screen.evicted.saturating_sub(self.base) as usize;
        self.lines.drain(..evicted.min(self.lines.len()));
        self.base = screen.evicted;
        let from = self.frozen.saturating_sub(self.base).min(screen.scrollback.len() as u64) as usize;
        self.frozen = screen.absolute_of_virtual(screen.scrollback.len());
        self.lines.resize(screen.total_rows(), Line::default());
        let mut pulse = Mark::Plain;
        for i in from..screen.total_rows() {
            let Some(row) = screen.row_virtual(i) else { continue };
            let stat = &mut self.lines[i];
            self.scratch.clear();
            let mut ink = 0;
            let mut end = 0;
            for (col, cell) in row.cells.iter().enumerate() {
                cell.content.push_text(&mut self.scratch);
                if cell.content.primary().is_some_and(|c| !c.is_whitespace()) {
                    ink += 1;
                    end = col + cell.content.width() as usize;
                }
            }
            let mut hash = 0u64;
            for byte in self.scratch.bytes() { hash = hash.wrapping_mul(131).wrapping_add(byte as u64); }
            if stat.hash == hash { continue; }
            let abs = self.base + i as u64;
            let mark = classify(&self.scratch);
            if !rebuild && mark != stat.mark {
                pulse = pulse.max(mark);
                if !alternate && self.running {
                    if let Some(b) = self.blocks.back_mut().filter(|b| abs >= b.output) {
                        b.count(stat.mark, false);
                        b.count(mark, true);
                    }
                }
            }
            *stat = Line {
                mark, density: ink as f32 / screen.cols as f32, hash, end,
                first: if end > stat.end { stat.end } else { 0 },
                changed: (!rebuild && ink > 0).then_some(now),
            };
        }
        if !alternate && self.running && !reset {
            let at_prompt = screen.active[screen.cursor.y].cells.iter().rev()
                .filter_map(|cell| cell.content.primary()).find(|c| !c.is_whitespace())
                .is_some_and(|c| "$#%❯➜>λ".contains(c));
            if at_prompt && self.blocks.back().is_some_and(|b| cursor >= b.output) {
                self.finish(now, None, cursor);
            }
        }
        if !self.search.query.is_empty() { self.search.update(screen, from); }
        pulse
    }

    // Width changes reflow the primary screen. Count hard breaks back
    // from the cursor, which the VT itself preserves across reflow.
    pub fn anchors(&self, screen: &Screen) -> Vec<u64> {
        if self.blocks.is_empty() { return Vec::new(); }
        let cursor = screen.scrollback.len() + screen.cursor.y;
        let mut rows = vec![screen.evicted];
        for i in 0..cursor {
            if screen.row_virtual(i).is_some_and(|r| !r.wrapped) {
                rows.push(screen.absolute_of_virtual(i + 1));
            }
        }
        rows
    }

    pub fn reflow(&mut self, screen: &Screen, old: &[u64]) {
        if old.is_empty() { return; }
        let new = self.anchors(screen);
        let map = |row| {
            let back = old.len() - old.partition_point(|&start| start <= row);
            new.len().checked_sub(back+1).and_then(|i| new.get(i)).copied()
        };
        self.blocks.retain_mut(|b| {
            let Some(row) = map(b.row) else { return false };
            b.row = row;
            b.output = map(b.output).unwrap_or(row+1).max(row+1);
            b.end = map(b.end).unwrap_or(b.output).max(b.output);
            true
        });
    }

    pub fn aggregate(&mut self, height: usize) {
        let n = self.lines.len();
        let size = n.min(height);
        if !self.dirty && size == self.bins.len() { return; }
        self.bins.clear();
        self.bins.resize(size, Bin::default());
        self.dirty = false;
        if size == 0 { return; }
        for (i, line) in self.lines.iter().enumerate() {
            let bin = &mut self.bins[i * size / n];
            bin.density = bin.density.max(line.density);
            bin.mark = bin.mark.max(line.mark);
        }
        if !self.alternate {
            for b in &self.blocks {
                if let Some(bin) = self.bins.get_mut(b.row.saturating_sub(self.base) as usize * size / n) {
                    bin.command = true;
                }
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Rate {
    pub kb: f32,
    pub lines: f32,
    pub keys: f32,
}

pub(crate) struct StreamMeter {
    pub samples: [Rate; 64],
    pub next: usize,
    pub valid: usize,
    pub keys: usize,
    pub bytes: usize,
    pub lines: usize,
    pub last: Option<f64>,
    pub changed: Option<f64>,
}

impl Default for StreamMeter {
    fn default() -> Self {
        Self { samples: [Rate::default(); 64], next: 0, valid: 0, keys: 0, bytes: 0, lines: 0, last: None, changed: None }
    }
}

impl StreamMeter {
    pub fn tick(&mut self, now: f64) {
        let elapsed = (now - self.last.replace(now).unwrap_or(now - 1.0)).max(0.001) as f32;
        self.samples[self.next] = Rate {
            kb: self.bytes as f32 / 1024.0 / elapsed,
            lines: self.lines as f32 / elapsed,
            keys: self.keys as f32 * 60.0 / elapsed,
        };
        self.next = (self.next + 1) % self.samples.len();
        self.valid = (self.valid + 1).min(self.samples.len());
        (self.keys, self.bytes, self.lines) = (0, 0, 0);
    }

    pub fn latest(&self) -> Rate { self.samples[(self.next + 63) % 64] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::{stream::Stream, Terminal};

    fn session(text: &str) -> Terminal {
        let mut t = Terminal::new(72, 4);
        Stream::new().process(text.as_bytes(), &mut t);
        t
    }

    #[test]
    fn stream_meter_uses_real_intervals_and_wraps() {
        let mut meter = StreamMeter { last: Some(0.0), bytes: 2048, lines: 6, keys: 4, ..StreamMeter::default() };
        meter.tick(2.0);
        let sample = meter.latest();
        assert_eq!((sample.kb, sample.lines, sample.keys), (1.0, 3.0, 120.0));
        for n in 3..100 { meter.tick(n as f64); }
        assert_eq!(meter.valid, 64);
        assert!(meter.samples.iter().all(|s| s.kb == 0.0));
    }

    #[test]
    fn semantic_words_and_sources() {
        assert_eq!(classify("error[E003]: failed"), Mark::Error);
        assert_eq!(classify("PANIC!"), Mark::Error);
        assert_eq!(classify("warning: test"), Mark::Warning);
        assert_eq!(classify("ok PASS Finished"), Mark::Success);
        assert_eq!(classify("token compass warnings"), Mark::Plain);
        let t = session("漢 src/main.rs:42:8: https://example.org/a.");
        let mut line = LogicalLine::default();
        assert_eq!(line.link_at(t.screen(), 0, 3).unwrap().1, "src/main.rs:42:8");
        assert_eq!(line.link_at(t.screen(), 0, 24).unwrap().1, "https://example.org/a");
        assert!(line.link_at(t.screen(), 0, 0).is_none());
    }

    #[test]
    fn history_settle_and_jump_with_eviction() {
        let mut t = session("$ build");
        let mut h = History::default();
        h.submit(t.screen(), 1.0);
        Stream::new().process(b"\r\nWARN x\r\nERROR y\r\n$ ", &mut t);
        h.update(t.screen(), false, 1.42, false);
        h.update(t.screen(), false, 1.43, false);
        h.settle(2.0);
        assert_eq!(h.blocks.len(), 1);
        let b = &h.blocks[0];
        assert_eq!((b.text.as_str(), b.errors, b.warnings, b.output), ("build", 1, 1, 1));
        assert!((b.duration.unwrap() - 0.42).abs() < 0.001);
        assert_eq!(h.copy_output(t.screen()).unwrap(), "WARN x\nERROR y\n");
        h.finish(2.0, Some(1), 3);
        assert_eq!(h.blocks[0].duration, Some(1.0));
        t.primary.max_scrollback = 1;
        Stream::new().process(b"\r\n1\r\n2\r\n3", &mut t);
        h.update(t.screen(), false, 3.0, false);
        assert!(h.blocks.is_empty());
    }

    #[test]
    fn reflow_and_the_next_command_preserve_old_output_and_elapsed_time() {
        let mut t = session("$ echo a long command");
        let mut h = History::default();
        h.submit(t.screen(), 2.0);
        Stream::new().process(b"\r\nhello world\r\n$ ", &mut t);
        h.update(t.screen(), false, 2.5, false);
        let old = h.anchors(t.screen());
        t.resize(8, 6);
        h.reflow(t.screen(), &old);
        assert_eq!(h.blocks[0].output, 3);
        assert_eq!(h.copy_output(t.screen()).as_deref(), Some("hello world\n"));
        Stream::new().process(b"ls", &mut t);
        h.update(t.screen(), false, 9.0, false);
        h.submit(t.screen(), 10.0);
        assert_eq!(h.blocks[0].duration, Some(0.5));
        assert_eq!(h.blocks[1].text, "ls");
    }

    #[test]
    fn command_jumps_advance_past_wrapped_and_already_visible_prompts() {
        let mut t = Terminal::new(8, 3);
        let mut h = History::default();
        for n in 0..3 {
            Stream::new().process(b"$ long command", &mut t);
            h.submit(t.screen(), n as f64);
            h.submit(t.screen(), n as f64);
            Stream::new().process(b"\r\n", &mut t);
            h.update(t.screen(), false, n as f64 + 0.1, false);
        }
        assert_eq!(h.blocks.len(), 3);
        assert_eq!(h.adjacent_output(4, true), Some(4));
        assert_eq!(h.adjacent_output(3, true), Some(2));
        assert_eq!(h.adjacent_output(1, false), Some(4));
        assert_eq!(h.adjacent_output(1, true), None);
    }

    #[test]
    fn empty_prompt_does_not_capture_hidden_input() {
        let mut t = session("$ ");
        let mut h = History::default();
        h.submit(t.screen(), 0.0);
        Stream::new().process(b"\r\n$ ", &mut t);
        h.update(t.screen(), false, 1.0, false);
        assert!(h.blocks.is_empty());
    }

    #[test]
    fn wrapped_links_and_search_survive_a_history_boundary() {
        let mut t = Terminal::new(8, 2);
        Stream::new().process(b"../src/file.rs:9\r\n", &mut t);
        let mut search = Search { query: "file.rs".into(), ..Search::default() };
        search.update(t.screen(), 0);
        search.update(t.screen(), t.screen().scrollback.len());
        assert_eq!(search.hits.len(), 1);
        assert_eq!(search.hits[0], Span { row: 0, start: 7, last: 1, end: 6 });
        let mut line = LogicalLine::default();
        assert_eq!(line.link_at(t.screen(), 1, 2).unwrap().1, "../src/file.rs:9");
    }

    #[test]
    fn search_counts_screen_and_history_in_cell_columns() {
        let t = session("漢foo\r\nx\r\ny\r\nz\r\nFoo foo");
        let mut search = Search { query: "foo".into(), ..Search::default() };
        search.update(t.screen(), 0);
        assert_eq!(search.hits.len(), 3);
        assert_eq!(search.hits[0], Span { row: 0, last: 0, start: 2, end: 5 });
        search.step(false);
        assert_eq!(search.current, 0);
        search.step(true);
        assert_eq!(search.current, 2);
    }
}
