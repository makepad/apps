//! Text output as 64-line bands. The original bytes stay untouched, so a copy
//! is lossless whatever the screen escapes or clips.

use super::{ellipsize, printable, Face, MshBand};
use crate::scrollback::Entry;
use makepad_widgets::*;
use std::sync::Arc;

pub const BAND_LINES: usize = 64;
pub const LINE_HEIGHT: f64 = 17.0;

#[derive(Clone)]
pub struct TextPages {
    pub data: Arc<[u8]>,
    /// Byte range of every line without its newline.
    lines: Arc<Vec<(usize, usize)>>,
}

impl TextPages {
    pub fn new(data: Arc<[u8]>) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        for (at, byte) in data.iter().enumerate() {
            if *byte == b'\n' {
                lines.push((start, at));
                start = at + 1;
            }
        }
        if start < data.len() {
            lines.push((start, data.len()));
        }
        Self { data, lines: Arc::new(lines) }
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Screen text of one line, safe to draw.
    pub fn line(&self, index: usize) -> String {
        let Some(&(start, end)) = self.lines.get(index) else { return String::new() };
        screen_line(&self.data[start..end])
    }
}

fn screen_line(line: &[u8]) -> String {
    // A minified file is one huge line; only its visible head is decoded.
    let text = String::from_utf8_lossy(&line[..line.len().min(4096)]);
    printable(text.strip_suffix('\r').unwrap_or(&text))
}

/// Output still arriving: appended to in place, indexed as it grows.
#[derive(Default)]
pub struct LineBuf {
    data: Vec<u8>,
    /// Byte range of every finished line.
    lines: Vec<(usize, usize)>,
    /// Where the unfinished line starts.
    tail: usize,
}

impl LineBuf {
    pub fn push(&mut self, bytes: &[u8]) {
        let from = self.data.len();
        self.data.extend_from_slice(bytes);
        for (at, byte) in bytes.iter().enumerate() {
            if *byte == b'\n' {
                self.lines.push((self.tail, from + at));
                self.tail = from + at + 1;
            }
        }
    }

    pub fn len(&self) -> usize {
        self.lines.len() + usize::from(self.tail < self.data.len())
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn line(&self, index: usize) -> String {
        let (start, end) = self.lines.get(index).copied().unwrap_or((self.tail, self.data.len()));
        screen_line(&self.data[start..end])
    }
}

impl MshBand {
    pub(crate) fn draw_text_page(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry, first: usize, count: usize) {
        let palette = self.palette();
        let cells = ((rect.size.x - 44.0) / self.cell.max(1.0)).max(1.0) as usize;
        for i in 0..count {
            let line = ellipsize(&entry.body_line(first + i), cells);
            let pos = rect.pos + dvec2(30.0, i as f64 * LINE_HEIGHT);
            self.text(cx, Face::Mono, pos, LINE_HEIGHT, palette.text, &line);
        }
    }

    /// A run's standard error, set apart from its output.
    pub(crate) fn draw_stderr(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry, first: usize, count: usize) {
        let Some(stderr) = &entry.stderr else { return };
        let stderr = stderr.borrow();
        let palette = self.palette();
        let cells = ((rect.size.x - 60.0) / self.cell.max(1.0)).max(1.0) as usize;
        let card = Rect { pos: rect.pos + dvec2(26.0, 0.0), size: dvec2(rect.size.x - 40.0, count as f64 * LINE_HEIGHT) };
        self.fill(cx, card, palette.removed_bg, 4.0);
        for i in 0..count {
            let pos = card.pos + dvec2(8.0, i as f64 * LINE_HEIGHT);
            self.text(cx, Face::Mono, pos, LINE_HEIGHT, palette.error, &ellipsize(&stderr.line(first + i), cells));
        }
    }

    pub(crate) fn draw_error(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry) {
        let palette = self.palette();
        let cells = ((rect.size.x - 60.0) / self.cell.max(1.0)).max(1.0) as usize;
        let lines = entry.error.lines().count() as f64;
        let card = Rect {
            pos: rect.pos + dvec2(26.0, 1.0),
            size: dvec2(rect.size.x - 40.0, lines * LINE_HEIGHT + 4.0),
        };
        self.fill(cx, card, palette.removed_bg, 6.0);
        for (i, line) in entry.error.lines().enumerate() {
            let pos = card.pos + dvec2(8.0, 2.0 + i as f64 * LINE_HEIGHT);
            self.text(cx, Face::Mono, pos, LINE_HEIGHT, palette.error, &ellipsize(&printable(line), cells));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_bytes_and_escape_controls() {
        let data: Arc<[u8]> = b"a\tb\r\n\x1b[31mred\n\xe2\x80\xaeevil\nlast".as_slice().into();
        let pages = TextPages::new(data.clone());
        assert_eq!(pages.len(), 4);
        assert_eq!(pages.line(0), "a    b");
        assert_eq!(pages.line(1), "\\u{1b}[31mred");
        assert_eq!(pages.line(2), "\\u{202e}evil");
        assert_eq!(pages.line(3), "last");
        assert!(Arc::ptr_eq(&pages.data, &data));
        assert!(TextPages::new(Arc::from([])).is_empty());
    }
}
