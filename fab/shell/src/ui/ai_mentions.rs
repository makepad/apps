//! The marks on the 3D view, said in the line being written: each mark the worker has answered
//! stands in the composer's text as `@mark1`, a pill in the marker's colour, put in at the caret.
//! It is plain text of the line, so where it stands tells the AI what the words round it are
//! about. A mention is taken whole: a key that would cut it deletes it, and the last mention of a
//! mark deleted takes the mark off the view. A mark that leaves the view takes its mentions along.

use crate::tools::annotate::{self, MarkAction};
use makepad_widgets_core::makepad_draw::text::selection::Cursor;
use makepad_widgets_core::*;
use std::ops::Range;

/// How a line says mark `number`.
pub fn mention(number: u32) -> String {
    format!("@mark{number}")
}

/// Where `text` says mark `number`.
fn ranges(text: &str, number: u32) -> Vec<Range<usize>> {
    let word = mention(number);
    text.match_indices(&word)
        .map(|(at, _)| at..at + word.len())
        .filter(|r| !text[r.end..].starts_with(|c: char| c.is_alphanumeric()))
        .collect()
}

/// What a change of the line did to its mentions: the pieces of cut ones still in the new text.
fn cut(old: &str, new: &str, said: &[Range<usize>]) -> Option<(Range<usize>, String)> {
    let same = |a: &mut dyn Iterator<Item = (char, char)>| a.take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>();
    let start = same(&mut old.chars().zip(new.chars()));
    let end = same(&mut old[start..].chars().rev().zip(new[start..].chars().rev()));
    let (gone, came) = (start..old.len() - end, start..new.len() - end);
    let (mut lo, mut hi) = (came.start, came.end);
    let mut hit = false;
    for r in said {
        // (a change that only touches its end leaves it whole)
        if gone.start < r.end && gone.end > r.start && !(gone.start <= r.start && gone.end >= r.end) || gone.is_empty() && gone.start > r.start && gone.start < r.end {
            hit = true;
            lo = lo.min(r.start);
            hi = hi.max(came.end + r.end.saturating_sub(gone.end));
        }
    }
    hit.then(|| (lo..hi, new[came].to_string()))
}

/// The edit that puts `word` in `text` at `at`, a space either side: the place and the text.
fn placed(text: &str, at: usize, word: &str) -> String {
    let before = if text[..at].chars().next_back().is_some_and(|c| !c.is_whitespace()) { " " } else { "" };
    let after = if text[at..].starts_with(char::is_whitespace) { "" } else { " " };
    format!("{before}{word}{after}")
}

#[derive(Default)]
pub struct Mentions {
    /// The marks put in the line: id and number.
    said: Vec<(u64, u32)>,
    /// The line and the caret as last seen.
    text: String,
    caret: usize,
}

impl Mentions {
    fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        let mut all: Vec<_> = self.said.iter().flat_map(|(_, n)| ranges(text, *n)).collect();
        all.sort_by_key(|r| r.start);
        all
    }

    /// Keeps the line and the marks in step. `edited`: the person changed the line. True when a
    /// mark was put in the line.
    pub fn handle_event(&mut self, cx: &mut Cx, event: &Event, input: &TextInputRef, edited: bool) -> bool {
        let marks = annotate::sayable();
        if self.said.is_empty() && marks.is_empty() {
            return false;
        }
        let mut put = false;
        if let Event::Actions(_) = event {
            if edited {
                self.edited(cx, input);
            }
            self.text = input.text();
        }
        if matches!(event, Event::Actions(_) | Event::Signal | Event::NextFrame(_)) {
            // taken back, cleared, or gone with a line
            let gone: Vec<_> = self.said.iter().filter(|(id, _)| !marks.iter().any(|m| m.0 == *id)).copied().collect();
            for (id, number) in gone {
                while let Some(r) = ranges(&input.text(), number).pop() {
                    let end = r.end + usize::from(input.text()[r.end..].starts_with(' '));
                    if !Self::replace(cx, input, r.start..end, "") {
                        return put;
                    }
                }
                self.said.retain(|m| m.0 != id);
            }
            for (id, number) in marks {
                if self.said.iter().any(|m| m.0 == id) {
                    continue;
                }
                let text = input.text();
                let selection = input.selection();
                let at = selection.anchor.index.max(selection.cursor.index).min(text.len());
                // (refused while an input method composes: with the next event)
                if Self::replace(cx, input, at..at, &placed(&text, at, &mention(number))) {
                    self.said.push((id, number));
                    put = true;
                }
            }
            self.text = input.text();
        }
        self.keep_caret_out(cx, input);
        self.light(cx, input);
        put
    }

    /// The person's own edit: a mention cut goes whole, and a mark no longer said leaves the view.
    fn edited(&mut self, cx: &mut Cx, input: &TextInputRef) {
        let was = self.ranges(&self.text);
        if let Some((range, with)) = cut(&self.text, &input.text(), &was) {
            Self::replace(cx, input, range, &with);
        }
        let (old, text) = (std::mem::take(&mut self.text), input.text());
        self.said.retain(|(id, number)| {
            let left = !ranges(&old, *number).is_empty() && ranges(&text, *number).is_empty();
            if left {
                annotate::remove(*id);
                cx.action(MarkAction::Remove(*number));
            }
            !left
        });
    }

    fn replace(cx: &mut Cx, input: &TextInputRef, range: Range<usize>, with: &str) -> bool {
        input.borrow_mut().is_some_and(|mut input| input.replace_range(cx, range, with, UndoGroup::New).is_ok())
    }

    /// The caret steps over a mention, never into it.
    fn keep_caret_out(&mut self, cx: &mut Cx, input: &TextInputRef) {
        let selection = input.selection();
        let at = selection.cursor.index;
        if at != self.caret {
            if let Some(r) = self.ranges(&input.text()).into_iter().find(|r| r.start < at && at < r.end) {
                let to = match self.caret {
                    from if from == at + 1 => r.start,
                    from if from + 1 == at => r.end,
                    _ if at - r.start < r.end - at => r.start,
                    _ => r.end,
                };
                let keep = selection.anchor.index != selection.cursor.index;
                input.set_cursor(cx, Cursor { index: to, prefer_next_row: false }, keep);
            }
            self.caret = input.selection().cursor.index;
        }
    }

    /// The mentions' pills (the input drops them with every change of its text).
    pub fn light(&self, cx: &mut Cx, input: &TextInputRef) {
        let want: Vec<_> = self.ranges(&input.text()).into_iter().map(|r| TextMark::found(r.start, r.end)).collect();
        if input.marks() != want {
            input.set_marks(cx, want);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mention_is_found_whole() {
        assert_eq!(ranges("make @mark1 round, not @mark12", 1), [5..11]);
        assert_eq!(ranges("@mark1 like @mark1.", 1), [0..6, 12..18]);
        assert_eq!(placed("make round", 5, "@mark1"), "@mark1 ");
        assert_eq!(placed("make", 4, "@mark1"), " @mark1 ");
        assert_eq!(placed("make round", 4, "@mark1"), " @mark1");
    }

    #[test]
    fn a_mention_cut_goes_whole() {
        let old = "make @mark1 round";
        let said = ranges(old, 1);
        let after = |new: &str| {
            let mut text = new.to_string();
            if let Some((range, with)) = cut(old, new, &said) {
                text.replace_range(range, &with);
            }
            text
        };
        assert_eq!(after("make @mark round"), "make  round", "Backspace at its end");
        assert_eq!(after("make mark1 round"), "make  round", "Delete at its start");
        assert_eq!(after("ma1 round"), "ma round", "a selection into it");
        assert_eq!(after("make @maXrk1 round"), "make X round", "typed into it");
        for whole in ["make @mark1round", "make@mark1 round", "make  round", "make this @mark1 round", "make @mark1 rounder", "X"] {
            assert_eq!(after(whole), whole);
        }
    }
}
