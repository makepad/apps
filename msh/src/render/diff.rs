//! `diff`: text hunks as line bands, unified or side by side, and two
//! pictures side by side.

use super::{ellipsize, printable, Face, MshBand};
use crate::scrollback::{Entry, Shared};
use makepad_msh_core::{ArtifactDesc, DiffKind};
use makepad_widgets::*;
use std::rc::Rc;

pub const IMAGE_DIFF_HEIGHT: f64 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Header,
    Removed,
    Added,
}

/// One row of the side by side view, as indices into the unified lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitRow {
    Header(usize),
    Pair(Option<usize>, Option<usize>),
}

pub struct DiffLines {
    pub lines: Vec<(Mark, String)>,
    pub split: Vec<SplitRow>,
}

/// Each run of changed lines pairs its n-th removed line with its n-th added one.
fn split_rows(lines: &[(Mark, String)]) -> Vec<SplitRow> {
    let mut rows = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        if lines[at].0 == Mark::Header {
            rows.push(SplitRow::Header(at));
            at += 1;
            continue;
        }
        let run = |from: usize, mark: Mark| from + lines[from..].iter().take_while(|l| l.0 == mark).count();
        let added = run(at, Mark::Removed);
        let end = run(added, Mark::Added);
        for i in 0..(added - at).max(end - added) {
            rows.push(SplitRow::Pair((at + i < added).then_some(at + i), (added + i < end).then_some(added + i)));
        }
        at = end;
    }
    rows
}

impl DiffLines {
    pub fn new(artifact: &ArtifactDesc) -> Self {
        let ArtifactDesc::Diff { kind, left_label, right_label, hunks } = artifact else {
            return Self { lines: Vec::new(), split: Vec::new() };
        };
        let mut lines = vec![(Mark::Header, format!("{left_label} → {right_label}"))];
        if hunks.is_empty() {
            lines.push((Mark::Header, "no differences".into()));
        }
        for hunk in hunks.iter() {
            lines.push((Mark::Header, format!(
                "@@ byte {}  −{} +{}", hunk.offset, hunk.removed.len(), hunk.added.len(),
            )));
            if *kind != DiffKind::Text {
                continue;
            }
            for (mark, bytes) in [(Mark::Removed, &hunk.removed), (Mark::Added, &hunk.added)] {
                for line in String::from_utf8_lossy(bytes).lines() {
                    lines.push((mark, printable(line)));
                }
            }
        }
        let split = split_rows(&lines);
        Self { lines, split }
    }

    /// Rows on screen in either view.
    pub fn len(&self, split: bool) -> usize {
        if split { self.split.len() } else { self.lines.len() }
    }
}

impl MshBand {
    pub(crate) fn draw_diff(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry, first: usize, count: usize) {
        let Some(diff) = entry.diff() else { return };
        let height = super::plain::LINE_HEIGHT;
        let width = rect.size.x - 32.0;
        let half = (width - 8.0) * 0.5;
        for i in 0..count {
            let pos = rect.pos + dvec2(22.0, i as f64 * height);
            if !entry.view.split {
                let Some(line) = diff.lines.get(first + i) else { break };
                self.diff_cell(cx, pos, width, line);
                continue;
            }
            match diff.split.get(first + i) {
                Some(&SplitRow::Header(line)) => self.diff_cell(cx, pos, width, &diff.lines[line]),
                Some(&SplitRow::Pair(old, new)) => {
                    for (side, line) in [old, new].into_iter().enumerate() {
                        if let Some(line) = line {
                            let at = pos + dvec2(side as f64 * (half + 8.0), 0.0);
                            self.diff_cell(cx, at, half, &diff.lines[line]);
                        }
                    }
                }
                None => break,
            }
        }
    }

    fn diff_cell(&mut self, cx: &mut Cx2d, pos: DVec2, width: f64, (mark, line): &(Mark, String)) {
        let palette = self.palette();
        let height = super::plain::LINE_HEIGHT;
        let (sign, back, color) = match mark {
            Mark::Header => ("", None, palette.dim),
            Mark::Removed => ("−", Some(palette.removed_bg), palette.text),
            Mark::Added => ("+", Some(palette.added_bg), palette.text),
        };
        if let Some(back) = back {
            self.fill(cx, Rect { pos, size: dvec2(width, height) }, back, 0.0);
        }
        let cells = ((width - 28.0) / self.cell.max(1.0)).max(1.0) as usize;
        self.text(cx, Face::Mono, pos + dvec2(8.0, 0.0), height, color, sign);
        self.text(cx, Face::Mono, pos + dvec2(24.0, 0.0), height, color, &ellipsize(line, cells));
    }

    pub(crate) fn draw_image_diff(&mut self, cx: &mut Cx2d, rect: Rect, entry: Rc<Entry>, shared: &mut Shared) {
        let Some((left, right, hunks)) = entry.image_diff() else { return };
        let palette = self.palette();
        let half = (rect.size.x - 44.0) * 0.5;
        for (side, label) in [(0, left), (1, right)] {
            let pane = Rect {
                pos: rect.pos + dvec2(22.0 + side as f64 * (half + 8.0), 24.0),
                size: dvec2(half, rect.size.y - 32.0),
            };
            self.text(cx, Face::Ui, pane.pos - dvec2(0.0, 20.0), 18.0, palette.dim, &printable(&label));
            self.fill(cx, pane, palette.panel, 8.0);
            let Some(hunk) = hunks.first() else {
                self.text(cx, Face::Ui, pane.pos + dvec2(10.0, 0.0), 24.0, palette.dim, "identical");
                continue;
            };
            let bytes = if side == 0 { &hunk.removed } else { &hunk.added };
            if let Some(decoded) = shared.images.request(cx.cx, entry.key * 2 + side, bytes) {
                self.picture_fitted(cx, pane, &decoded, 0.0, DVec2::default());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_msh_core::DiffHunk;

    #[test]
    fn text_hunks_list_removed_then_added_lines() {
        let diff = DiffLines::new(&ArtifactDesc::Diff {
            kind: DiffKind::Text,
            left_label: "a".into(),
            right_label: "b".into(),
            hunks: vec![DiffHunk { offset: 2, removed: b"old\n".as_slice().into(), added: b"new\nmore\n".as_slice().into() }].into(),
        });
        let marks: Vec<Mark> = diff.lines.iter().map(|l| l.0).collect();
        assert_eq!(marks, [Mark::Header, Mark::Header, Mark::Removed, Mark::Added, Mark::Added]);
        assert_eq!(diff.split, [
            SplitRow::Header(0), SplitRow::Header(1),
            SplitRow::Pair(Some(2), Some(3)), SplitRow::Pair(None, Some(4)),
        ]);
    }
}
