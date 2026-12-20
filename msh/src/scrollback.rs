//! The session's blocks flattened into bands for one `PortalList`. A band is
//! the unit of virtualization: only bands on screen hold widgets or textures.

use crate::render::{
    chart::ChartData, diff::{DiffLines, IMAGE_DIFF_HEIGHT}, entries::{size_text, GRID_HEIGHT}, image::{Images, IMAGE_HEIGHT},
    plain::{LineBuf, TextPages, BAND_LINES, LINE_HEIGHT}, preview_band::PREVIEW_HEIGHT,
    pty_band::{self, PtyState},
    table::{Rows, HEAD_HEIGHT, ROW_HEIGHT}, Content,
};
use crate::selection::Selection;
use makepad_file_preview::thumbs::Thumbs;
use makepad_msh_core::{ArtifactDesc, DiffHunk};
use makepad_widgets::{Cx, DVec2};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

pub const HEADER_HEIGHT: f64 = 34.0;
pub const OFFER_HEIGHT: f64 = 40.0;

/// Caches shared by every band.
pub struct Shared {
    pub thumbs: Thumbs,
    pub images: Images,
}

impl Shared {
    pub fn new(cx: &Cx) -> Self {
        Self { thumbs: Thumbs::new(cx), images: Images::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    Done(i32),
}

#[derive(Clone, Default)]
pub struct ViewState {
    pub plain: bool,
    pub pinned: bool,
    pub grid: bool,
    pub long: bool,
    /// Text diffs: old and new beside each other.
    pub split: bool,
    pub filtering: bool,
    pub filter: String,
    /// (column, descending)
    pub sort: Option<(usize, bool)>,
    /// Screen points per image pixel; zero fits.
    pub zoom: f64,
    pub pan: DVec2,
    /// A terminal band's height; zero is the default.
    pub pty_height: f64,
}

#[derive(Clone)]
pub struct Entry {
    pub key: u64,
    /// The submission still waiting for this entry's result.
    pub ticket: Option<u64>,
    /// `$N` once the session has sealed or started the block.
    pub serial: Option<u64>,
    pub command: String,
    pub cwd: PathBuf,
    pub status: Status,
    pub content: Content,
    pub error: String,
    pub view: ViewState,
    pub selection: Selection,
    /// Table rows in display order.
    pub order: Vec<usize>,
    pub plain: Option<TextPages>,
    /// Tiles per grid row at the current width.
    pub cols: usize,
    /// The guest directory of a run in the Linux VM.
    pub vm_cwd: Option<String>,
    /// The submission whose terminal this entry shows.
    pub pty: Option<u64>,
    /// Output of a VM run that has not finished.
    pub stream: Option<Rc<RefCell<LineBuf>>>,
    /// A VM run's standard error.
    pub stderr: Option<Rc<RefCell<LineBuf>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    Header,
    Error,
    Text { first: usize, count: usize },
    TableHead,
    Row(usize),
    GridRow { first: usize, count: usize },
    Chart,
    Image,
    Diff { first: usize, count: usize },
    ImageDiff,
    Preview,
    Stderr { first: usize, count: usize },
    /// A running terminal.
    Pty,
    /// The title strip over an ended terminal's text.
    PtyHead,
    Offer,
}

impl Entry {
    pub fn new(key: u64, command: String, cwd: PathBuf) -> Self {
        Self {
            key, ticket: None, serial: None, command, cwd, status: Status::Running,
            content: Content::Empty, error: String::new(), view: ViewState::default(),
            selection: Selection::default(), order: Vec::new(), plain: None, cols: 6,
            vm_cwd: None, pty: None, stream: None, stderr: None,
        }
    }

    pub fn set_content(&mut self, content: Content) {
        self.content = content;
        self.plain = None;
        self.stream = None;
        self.selection.clear();
        self.reorder();
    }

    pub fn reorder(&mut self) {
        self.order = match &self.content {
            Content::Table(rows) => rows.order(&self.view.filter, self.view.sort),
            _ => Vec::new(),
        };
    }

    /// The structured rows, unless the plain view replaces them.
    pub fn rows(&self) -> Option<Arc<Rows>> {
        match &self.content {
            Content::Table(rows) if !self.view.plain => Some(rows.clone()),
            _ => None,
        }
    }

    pub fn entry_table(&self) -> bool {
        matches!(&self.content, Content::Table(rows) if rows.is_entries()) && !self.view.plain
    }

    pub fn text_pages(&self) -> Option<&TextPages> {
        if self.view.plain {
            return self.plain.as_ref();
        }
        match &self.content {
            Content::Text(pages) => Some(pages),
            Content::Pty(pty) => match &pty.state {
                PtyState::Running => None,
                PtyState::Exited(_, text) | PtyState::Disconnected(text) => Some(text),
            },
            _ => None,
        }
    }

    /// Lines of the block's text, finished or still arriving.
    fn body_lines(&self) -> Option<usize> {
        match self.text_pages() {
            Some(pages) => Some(pages.len()),
            None => self.stream.as_ref().map(|s| s.borrow().len()),
        }
    }

    pub fn body_line(&self, index: usize) -> String {
        match self.text_pages() {
            Some(pages) => pages.line(index),
            None => self.stream.as_ref().map_or_else(String::new, |s| s.borrow().line(index)),
        }
    }

    pub fn chart(&self) -> Option<Arc<ChartData>> {
        match &self.content {
            Content::Chart(chart) => Some(chart.clone()),
            _ => None,
        }
    }

    pub fn image(&self) -> Option<&ArtifactDesc> {
        match &self.content {
            Content::Image(artifact) => Some(artifact),
            _ => None,
        }
    }

    pub fn image_path(&self) -> Option<PathBuf> {
        match self.image()? {
            ArtifactDesc::Image { path, .. } => path.as_ref().map(|p| p.path.clone()),
            _ => None,
        }
    }

    pub fn diff(&self) -> Option<Arc<DiffLines>> {
        match &self.content {
            Content::Diff(diff) => Some(diff.clone()),
            _ => None,
        }
    }

    pub fn image_diff(&self) -> Option<(String, String, Arc<[DiffHunk]>)> {
        let Content::ImageDiff(artifact) = &self.content else { return None };
        match artifact.as_ref() {
            ArtifactDesc::Diff { left_label, right_label, hunks, .. } => {
                Some((left_label.clone(), right_label.clone(), hunks.clone()))
            }
            _ => None,
        }
    }

    pub fn preview_path(&self) -> Option<PathBuf> {
        match &self.content {
            Content::Preview(path) => Some(path.path.clone()),
            _ => None,
        }
    }

    /// The path on the row at a display position.
    pub fn row_path(&self, position: usize) -> Option<PathBuf> {
        let rows = self.rows()?;
        Some(rows.path(*self.order.get(position)?)?.path.clone())
    }

    /// What a drag starting on `position` carries: the selection when the row
    /// belongs to it, otherwise that row alone.
    pub fn drag_paths(&self, position: usize) -> Vec<PathBuf> {
        let (Some(rows), Some(&index)) = (self.rows(), self.order.get(position)) else { return Vec::new() };
        let indices = if self.selection.contains(index) {
            self.selection.in_order(&self.order)
        } else {
            vec![index]
        };
        let mut paths: Vec<PathBuf> = indices.into_iter()
            .filter_map(|i| rows.path(i).map(|p| p.path.clone()))
            .collect();
        paths.dedup();
        paths
    }

    pub fn toggle_plain(&mut self) {
        self.view.plain = !self.view.plain;
        if !self.view.plain || self.plain.is_some() {
            return;
        }
        let text = match &self.content {
            Content::Text(pages) => pages.data.clone(),
            Content::Table(rows) => {
                let value = makepad_msh_core::MshValue::Table(rows.batch.clone());
                crate::session_worker::value_text(&value).into_bytes().into()
            }
            Content::Diff(diff) => diff.lines.iter().map(|(_, l)| format!("{l}\n")).collect::<String>().into_bytes().into(),
            Content::Chart(chart) => {
                let mut text = String::new();
                for (i, label) in chart.labels.iter().enumerate() {
                    text.push_str(label);
                    for (_, values) in &chart.series {
                        text.push_str(&format!("\t{}", values[i].map_or_else(String::new, |v| v.to_string())));
                    }
                    text.push('\n');
                }
                text.into_bytes().into()
            }
            Content::Image(artifact) => match artifact.as_ref() {
                ArtifactDesc::Image { width, height, format, .. } => {
                    format!("{format} image {width} x {height}\n").into_bytes().into()
                }
                _ => Arc::from([]),
            },
            Content::Preview(path) => path.path.to_string_lossy().into_owned().into_bytes().into(),
            Content::Pty(pty) => match &pty.state {
                PtyState::Running => pty.snapshot.text().into_bytes().into(),
                PtyState::Exited(_, text) | PtyState::Disconnected(text) => text.data.clone(),
            },
            Content::Offer(line) => line.as_bytes().into(),
            Content::Empty => self.stream.as_ref().map_or_else(|| Arc::from([]), |s| s.borrow().bytes().into()),
            Content::ImageDiff(_) => Arc::from([]),
        };
        self.plain = Some(TextPages::new(text));
    }

    /// What `Copy` puts on the clipboard: the output's own bytes, without
    /// gutters, escapes or soft wraps.
    pub fn copy_text(&self) -> String {
        if let Content::Text(pages) = &self.content {
            return String::from_utf8_lossy(&pages.data).into_owned();
        }
        if let Some(rows) = self.rows() {
            if !self.selection.is_empty() && rows.is_entries() {
                return self.selection.in_order(&self.order).into_iter()
                    .filter_map(|i| rows.path(i).map(|p| p.path.to_string_lossy().into_owned()))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }
        let mut copy = self.clone();
        copy.view.plain = false;
        copy.plain = None;
        copy.toggle_plain();
        copy.plain.map_or_else(String::new, |p| String::from_utf8_lossy(&p.data).into_owned())
    }

    /// One line describing the result, for `msh.state`.
    pub fn summary(&self) -> String {
        match &self.content {
            _ if !self.error.is_empty() => self.error.lines().next().unwrap_or("").to_owned(),
            Content::Empty => "no output".into(),
            Content::Text(pages) => format!("{} lines, {}", pages.len(), size_text(pages.data.len() as u64)),
            Content::Table(rows) => format!("{} rows: {}", rows.batch.rows.len(), rows.batch.columns.join(", ")),
            Content::Chart(chart) => format!("{:?} chart of {} points", chart.kind, chart.labels.len()),
            Content::Image(_) => "image".into(),
            Content::Diff(diff) => format!("diff, {} lines", diff.lines.len()),
            Content::ImageDiff(_) => "image diff".into(),
            Content::Preview(path) => format!("preview of {}", path.display_name),
            Content::Pty(pty) => format!("terminal: {}", pty.title),
            Content::Offer(line) => format!("offered: {line}"),
        }
    }

    fn grid(&self) -> bool {
        self.view.grid && self.entry_table()
    }

    fn table_head(&self) -> bool {
        self.rows().is_some() && !self.grid() && (!self.entry_table() || self.view.long)
    }

    fn stderr_count(&self) -> usize {
        self.stderr.as_ref().map_or(0, |s| s.borrow().len().div_ceil(BAND_LINES))
    }

    fn body_count(&self) -> usize {
        if let Content::Pty(pty) = &self.content {
            return match pty.state {
                PtyState::Running => 1,
                _ => 1 + self.body_lines().unwrap_or(0).div_ceil(BAND_LINES),
            };
        }
        if let Some(lines) = self.body_lines() {
            return lines.div_ceil(BAND_LINES);
        }
        if self.view.plain {
            return 0;
        }
        match &self.content {
            Content::Empty | Content::Text(_) | Content::Pty(_) => 0,
            Content::Offer(_) => 1,
            Content::Table(_) if self.grid() => self.order.len().div_ceil(self.cols.max(1)),
            Content::Table(_) => self.order.len() + usize::from(self.table_head()),
            Content::Diff(diff) => diff.len(self.view.split).div_ceil(BAND_LINES),
            Content::Chart(_) | Content::Image(_) | Content::ImageDiff(_) | Content::Preview(_) => 1,
        }
    }

    pub fn band_count(&self) -> usize {
        1 + usize::from(!self.error.is_empty()) + self.stderr_count() + self.body_count()
    }

    pub fn band(&self, mut index: usize) -> Option<Band> {
        if index >= self.band_count() {
            return None;
        }
        if index == 0 {
            return Some(Band::Header);
        }
        index -= 1;
        if !self.error.is_empty() {
            if index == 0 {
                return Some(Band::Error);
            }
            index -= 1;
        }
        let page_at = |index: usize, total: usize| {
            let first = index * BAND_LINES;
            (first, (total - first).min(BAND_LINES))
        };
        if index < self.stderr_count() {
            let (first, count) = page_at(index, self.stderr.as_ref()?.borrow().len());
            return Some(Band::Stderr { first, count });
        }
        index -= self.stderr_count();
        let page = |total: usize| page_at(index, total);
        if let Content::Pty(pty) = &self.content {
            if matches!(pty.state, PtyState::Running) {
                return Some(Band::Pty);
            }
            if index == 0 {
                return Some(Band::PtyHead);
            }
            let (first, count) = page_at(index - 1, self.body_lines()?);
            return Some(Band::Text { first, count });
        }
        if let Some(lines) = self.body_lines() {
            let (first, count) = page(lines);
            return Some(Band::Text { first, count });
        }
        Some(match &self.content {
            Content::Table(_) if self.grid() => {
                let first = index * self.cols.max(1);
                Band::GridRow { first, count: (self.order.len() - first).min(self.cols.max(1)) }
            }
            Content::Table(_) if self.table_head() && index == 0 => Band::TableHead,
            Content::Table(_) => Band::Row(index - usize::from(self.table_head())),
            Content::Diff(diff) => {
                let (first, count) = page(diff.len(self.view.split));
                Band::Diff { first, count }
            }
            Content::Chart(_) => Band::Chart,
            Content::Image(_) => Band::Image,
            Content::ImageDiff(_) => Band::ImageDiff,
            Content::Preview(_) => Band::Preview,
            Content::Offer(_) => Band::Offer,
            Content::Empty | Content::Text(_) | Content::Pty(_) => return None,
        })
    }

    pub fn band_height(&self, band: Band) -> f64 {
        match band {
            Band::Header => HEADER_HEIGHT,
            Band::Error => self.error.lines().count() as f64 * LINE_HEIGHT + 8.0,
            Band::Text { count, .. } | Band::Diff { count, .. } => count as f64 * LINE_HEIGHT,
            Band::TableHead => HEAD_HEIGHT,
            Band::Row(_) => ROW_HEIGHT,
            Band::GridRow { .. } => GRID_HEIGHT,
            Band::Chart => self.chart().map_or(0.0, |c| c.height()),
            Band::Image => IMAGE_HEIGHT,
            Band::ImageDiff => IMAGE_DIFF_HEIGHT,
            Band::Preview => PREVIEW_HEIGHT,
            Band::Stderr { count, .. } => count as f64 * LINE_HEIGHT,
            Band::Pty => pty_band::height(self.view.pty_height),
            Band::PtyHead => pty_band::STRIP_HEIGHT,
            Band::Offer => OFFER_HEIGHT,
        }
    }
}

#[derive(Default)]
pub struct Scrollback {
    entries: Vec<Rc<Entry>>,
    /// Band index at which each entry starts.
    starts: Vec<usize>,
    total: usize,
    next_key: u64,
}

impl Scrollback {
    pub fn len(&self) -> usize {
        self.total
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[Rc<Entry>] {
        &self.entries
    }

    pub fn push(&mut self, command: String, cwd: PathBuf) -> u64 {
        self.next_key += 1;
        let key = self.next_key;
        self.entries.push(Rc::new(Entry::new(key, command, cwd)));
        self.reindex();
        key
    }

    pub fn get(&self, key: u64) -> Option<&Rc<Entry>> {
        self.entries.iter().rev().find(|e| e.key == key)
    }

    pub fn update<T>(&mut self, key: u64, change: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        let entry = self.entries.iter_mut().rev().find(|e| e.key == key)?;
        let result = change(Rc::make_mut(entry));
        self.reindex();
        Some(result)
    }

    pub fn set_cols(&mut self, cols: usize) {
        if self.entries.iter().all(|e| e.cols == cols) {
            return;
        }
        for entry in &mut self.entries {
            Rc::make_mut(entry).cols = cols;
        }
        self.reindex();
    }

    pub fn clear(&mut self) {
        // Runs still in flight keep their entry so the result has a home.
        self.entries.retain(|e| e.status == Status::Running);
        self.reindex();
    }

    fn reindex(&mut self) {
        self.starts.clear();
        self.total = 0;
        for entry in &self.entries {
            self.starts.push(self.total);
            self.total += entry.band_count();
        }
    }

    pub fn band_at(&self, index: usize) -> Option<(&Rc<Entry>, Band)> {
        if index >= self.total {
            return None;
        }
        let at = self.starts.partition_point(|&start| start <= index).checked_sub(1)?;
        let entry = &self.entries[at];
        Some((entry, entry.band(index - self.starts[at])?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::image::{Picture, Residency};
    use makepad_msh_core::{BlockId, MshValue, Row, RowId, RunId, TableBatch};

    fn picture() -> Content {
        Content::Image(Arc::new(ArtifactDesc::Image {
            path: None, width: 3840, height: 2160, format: "png", bytes: None,
        }))
    }

    #[test]
    fn five_hundred_4k_blocks_hold_textures_only_for_visible_bands() {
        let mut back = Scrollback::default();
        for i in 0..500 {
            let key = back.push(format!("img {i}.png"), "/".into());
            back.update(key, |e| e.set_content(picture()));
        }
        assert_eq!(back.len(), 1000);
        let mut textures = Residency::<Picture>::default();
        let viewport = 4;
        for first in (0..back.len()).step_by(viewport).chain([0]) {
            let mut visible = 0;
            for index in first..first + viewport {
                let Some((entry, Band::Image)) = back.band_at(index) else { continue };
                visible += 1;
                if textures.touch(entry.key).is_none() {
                    textures.insert(entry.key, Picture {
                        texture: None, size: DVec2::default(), source: (3840, 2160),
                        pixels: Arc::default(), error: None,
                    });
                }
            }
            textures.end_frame();
            assert_eq!(textures.len(), visible, "a cold band kept its texture");
        }
        textures.end_frame();
        assert!(textures.is_empty());
    }

    fn table(n: usize) -> Content {
        let origin = RunId { block: BlockId { session: 1, serial: 1 }, gen: 1 };
        let rows = (0..n).map(|i| Row { id: RowId { origin, ordinal: i as u64 }, values: vec![MshValue::U64(i as u64)] }).collect();
        Content::from_value(&MshValue::Table(Arc::new(TableBatch { columns: vec!["n".into()], rows })))
    }

    #[test]
    fn bands_map_back_to_entries_across_kinds() {
        let mut back = Scrollback::default();
        let cd = back.push("cd /".into(), "/".into());
        back.update(cd, |e| e.status = Status::Done(0));
        let text = back.push("cat log".into(), "/".into());
        back.update(text, |e| e.set_content(Content::Text(TextPages::new("x\n".repeat(130).into_bytes().into()))));
        let rows = back.push("ps".into(), "/".into());
        back.update(rows, |e| e.set_content(table(3)));
        // header | header + 3 text bands | header + table head + 3 rows
        assert_eq!(back.len(), 10);
        let at = |i| back.band_at(i).map(|(e, b)| (e.key, b));
        assert_eq!(at(0), Some((cd, Band::Header)));
        assert_eq!(at(4), Some((text, Band::Text { first: 128, count: 2 })));
        assert_eq!(at(6), Some((rows, Band::TableHead)));
        assert_eq!(at(9), Some((rows, Band::Row(2))));
        assert_eq!(at(10), None);
        back.update(rows, |e| {
            e.view.filter = "2".into();
            e.reorder();
        });
        assert_eq!(back.len(), 8);
        // A run still in flight keeps its header through `clear`.
        back.update(text, |e| e.status = Status::Done(0));
        back.clear();
        assert_eq!(back.entries().iter().map(|e| e.key).collect::<Vec<_>>(), [rows]);
        back.update(rows, |e| e.status = Status::Done(0));
        back.clear();
        assert!(back.is_empty() && back.len() == 0);
    }
}
