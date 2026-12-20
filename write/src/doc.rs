//! Write's editable document. Offsets count Unicode scalar values within a
//! block. Adjacent table cells have one separator, as in the plain text view.
use std::{
    collections::VecDeque,
    mem::{replace, size_of, take},
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontFamily {
    #[default]
    Sans,
    Serif,
    Mono,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

impl TextAlign {
    pub fn offset(self, slack: f32) -> f32 {
        match self {
            Self::Center => slack * 0.5,
            Self::Right => slack,
            Self::Left | Self::Justify => 0.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    pub font_family: FontFamily,
    pub font_size_pt: Option<f32>,
    /// RGBA, from most to least significant byte.
    pub color: Option<u32>,
    pub highlight: Option<u32>,
    pub link: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub text: String,
    pub style: RunStyle,
}

impl Run {
    pub fn plain(text: &str) -> Self {
        Self { text: text.to_owned(), style: RunStyle::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableCell {
    pub runs: Vec<Run>,
    pub align: TextAlign,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableData {
    pub headers: Vec<TableCell>,
    pub rows: Vec<Vec<TableCell>>,
    pub col_widths_frac: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageBlock {
    pub src: String,
    pub alt: String,
    pub width_frac: f32,
    pub caption: Vec<Run>,
}

impl Default for ImageBlock {
    fn default() -> Self {
        Self {
            src: String::new(),
            alt: String::new(),
            width_frac: 1.0,
            caption: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum BlockKind {
    #[default]
    Paragraph,
    Heading(u8),
    BulletList { indent: u8 },
    NumberedList { indent: u8 },
    Checklist { checked: bool, indent: u8 },
    Blockquote,
    CodeBlock { lang: String },
    HorizontalRule,
    Table(TableData),
    Image(ImageBlock),
}

impl BlockKind {
    fn object(&self) -> bool {
        matches!(self, Self::Table(_) | Self::Image(_) | Self::HorizontalRule)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub id: u64,
    pub kind: BlockKind,
    pub align: TextAlign,
    pub runs: Vec<Run>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSetup {
    pub page_mode: bool,
    pub width_pt: f32,
    pub height_pt: f32,
    pub margin_left_pt: f32,
    pub margin_right_pt: f32,
    pub margin_top_pt: f32,
    pub margin_bottom_pt: f32,
}

impl Default for PageSetup {
    fn default() -> Self {
        Self {
            page_mode: true,
            width_pt: 612.0,
            height_pt: 792.0,
            margin_left_pt: 54.0,
            margin_right_pt: 54.0,
            margin_top_pt: 54.0,
            margin_bottom_pt: 54.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct DocPos {
    pub block: usize,
    pub char_offset: usize,
}

impl DocPos {
    pub fn new(block: usize, char_offset: usize) -> Self {
        Self { block, char_offset }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocSelection {
    pub anchor: DocPos,
    pub cursor: DocPos,
}

impl DocSelection {
    pub fn caret(pos: DocPos) -> Self {
        Self { anchor: pos, cursor: pos }
    }

    pub fn ordered(self) -> (DocPos, DocPos) {
        (self.anchor.min(self.cursor), self.anchor.max(self.cursor))
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.cursor
    }

    fn offsets(self, block: usize) -> Range<usize> {
        let (start, end) = self.ordered();
        let lo = if block == start.block { start.char_offset } else { 0 };
        let hi = if block == end.block { end.char_offset } else { usize::MAX };
        lo..hi
    }
}

fn run_len(runs: &[Run]) -> usize {
    runs.iter().map(|r| r.text.chars().count()).sum()
}

fn append(runs: &mut Vec<Run>, text: &str, style: &RunStyle) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = runs.last_mut().filter(|r| r.style == *style) {
        last.text.push_str(text);
    } else {
        runs.push(Run { text: text.to_owned(), style: style.clone() });
    }
}

/// Split the containing run only at an interior character boundary.
fn split(runs: &mut Vec<Run>, mut at: usize) -> Vec<Run> {
    for index in 0..runs.len() {
        if at == 0 {
            return runs.split_off(index);
        }
        let run = &mut runs[index];
        let count = run.text.chars().count();
        if at < count {
            if let Some((byte, _)) = run.text.char_indices().nth(at) {
                let text = run.text.split_off(byte);
                let style = run.style.clone();
                let mut tail = vec![Run { text, style }];
                tail.extend(runs.drain(index + 1..));
                return tail;
            }
        }
        at -= count;
    }
    Vec::new()
}

impl Block {
    pub fn paragraph(text: &str) -> Self {
        let mut block = Self::default();
        if !text.is_empty() {
            block.runs.push(Run::plain(text));
        }
        block
    }

    /// Each field has its own style and word boundaries.
    fn fields(&self) -> impl Iterator<Item = &Vec<Run>> {
        let (single, table) = match &self.kind {
            BlockKind::Table(table) => (None, Some(table)),
            BlockKind::Image(image) => (Some(&image.caption), None),
            _ => (Some(&self.runs), None),
        };
        single.into_iter().chain(table.into_iter().flat_map(|t| {
            t.headers.iter().chain(t.rows.iter().flatten()).map(|cell| &cell.runs)
        }))
    }

    fn fields_mut(&mut self) -> impl Iterator<Item = &mut Vec<Run>> {
        let (single, table) = match &mut self.kind {
            BlockKind::Table(table) => (None, Some(table)),
            BlockKind::Image(image) => (Some(&mut image.caption), None),
            _ => (Some(&mut self.runs), None),
        };
        single.into_iter().chain(table.into_iter().flat_map(|t| {
            t.headers.iter_mut().chain(t.rows.iter_mut().flatten()).map(|cell| &mut cell.runs)
        }))
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        if let BlockKind::Table(table) = &self.kind {
            let rows = std::iter::once(&table.headers).chain(&table.rows).filter(|r| !r.is_empty());
            for (row_index, row) in rows.enumerate() {
                if row_index > 0 {
                    text.push('\n');
                }
                for (col_index, cell) in row.iter().enumerate() {
                    if col_index > 0 {
                        text.push('\t');
                    }
                    for run in &cell.runs {
                        text.push_str(&run.text);
                    }
                }
            }
        } else {
            for run in self.fields().flatten() {
                text.push_str(&run.text);
            }
        }
        text
    }

    pub fn len(&self) -> usize {
        self.fields().enumerate().map(|(i, runs)| run_len(runs) + usize::from(i != 0)).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn normalize(&mut self) {
        if self.kind.object() {
            self.runs.clear();
        }
        match &mut self.kind {
            BlockKind::Heading(n) => *n = (*n).clamp(1, 4),
            BlockKind::Image(image) => {
                image.width_frac = if image.width_frac.is_finite() {
                    image.width_frac.clamp(0.15, 1.0)
                } else {
                    1.0
                };
            }
            BlockKind::Table(table) if table.headers.is_empty() && table.rows.iter().all(Vec::is_empty) => {
                table.headers.push(TableCell::default());
            }
            _ => {}
        }
        for runs in self.fields_mut() {
            runs.retain(|run| !run.text.is_empty());
            runs.dedup_by(|later, first| {
                if first.style != later.style {
                    return false;
                }
                first.text.push_str(&later.text);
                true
            });
        }
    }

    fn style_at(&self, mut offset: usize, lean_left: bool) -> RunStyle {
        for runs in self.fields() {
            for (index, run) in runs.iter().enumerate() {
                let len = run.text.chars().count();
                if offset < len || (offset == len && (lean_left || index + 1 == runs.len())) {
                    let mut style = run.style.clone();
                    if lean_left && (offset == len || offset == 0) {
                        style.link = None;
                    }
                    return style;
                }
                offset -= len;
            }
            if offset == 0 {
                break;
            }
            offset -= 1;
        }
        RunStyle::default()
    }

    fn heap_bytes(&self) -> usize {
        let extra = match &self.kind {
            BlockKind::Table(t) => {
                t.col_widths_frac.capacity() * size_of::<f32>()
                    + t.rows.capacity() * size_of::<Vec<TableCell>>()
                    + (t.headers.capacity() + t.rows.iter().map(Vec::capacity).sum::<usize>())
                        * size_of::<TableCell>()
            }
            BlockKind::Image(i) => i.src.capacity() + i.alt.capacity(),
            BlockKind::CodeBlock { lang } => lang.capacity(),
            _ => 0,
        };
        extra + self.fields().map(|runs| {
            runs.capacity() * size_of::<Run>() + runs.iter().map(|run| {
                run.text.capacity() + run.style.link.as_ref().map_or(0, String::capacity)
            }).sum::<usize>()
        }).sum::<usize>()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub words: usize,
    pub chars: usize,
    pub chars_no_spaces: usize,
    pub paragraphs: usize,
}

impl Stats {
    pub fn read_minutes(self) -> usize {
        self.words.div_ceil(225)
    }

    /// Structural separators delimit words but are not part of the text count.
    fn count(blocks: &[Block]) -> Self {
        let mut total = Self { paragraphs: blocks.len(), ..Self::default() };
        for field in blocks.iter().flat_map(Block::fields) {
            let mut in_word = false;
            for c in field.iter().flat_map(|r| r.text.chars()) {
                let word = !c.is_whitespace();
                total.words += usize::from(!in_word && word);
                total.chars_no_spaces += usize::from(word);
                total.chars += 1;
                in_word = word;
            }
        }
        total
    }

    fn update(&mut self, old: Self, new: Self) {
        self.words = self.words - old.words + new.words;
        self.chars = self.chars - old.chars + new.chars;
        self.chars_no_spaces = self.chars_no_spaces - old.chars_no_spaces + new.chars_no_spaces;
        self.paragraphs = self.paragraphs - old.paragraphs + new.paragraphs;
    }
}

/// Only the displaced blocks live in history. Replaying a change exchanges
/// them with the current slice, so the very same record can then redo it.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    at: usize,
    count: usize,
    blocks: Vec<Block>,
}

impl Change {
    fn new(at: usize, count: usize, blocks: Vec<Block>) -> Self {
        Self { at, count, blocks }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct UndoGroup {
    changes: Vec<Change>,
    page: PageSetup,
    selection: DocSelection,
    other_selection: DocSelection,
    state_id: u64,
    pending_style: Option<RunStyle>,
    bytes: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct History {
    undo: VecDeque<UndoGroup>,
    redo: VecDeque<UndoGroup>,
    bytes: usize,
    typing: Option<(Instant, DocPos)>,
}

impl History {
    fn push(&mut self, mut group: UndoGroup, undoing: bool) {
        group.bytes = size_of::<UndoGroup>()
            + group.pending_style.as_ref().and_then(|s| s.link.as_ref()).map_or(0, String::capacity)
            + group.changes.capacity() * size_of::<Change>()
            + group.changes.iter().map(|change| {
                change.blocks.capacity() * size_of::<Block>()
                    + change.blocks.iter().map(Block::heap_bytes).sum::<usize>()
            }).sum::<usize>();
        self.bytes += group.bytes;
        if undoing {
            self.redo.push_back(group);
        } else {
            self.undo.push_back(group);
        }
        // Keep the most recent operation reversible even for one oversized paste.
        const HISTORY_BUDGET: usize = 64 * 1024 * 1024;
        while self.bytes > HISTORY_BUDGET && self.undo.len() + self.redo.len() > 1 {
            let removed = if undoing {
                self.undo.pop_front().or_else(|| self.redo.pop_front())
            } else {
                self.redo.pop_front().or_else(|| self.undo.pop_front())
            };
            let Some(removed) = removed else { break };
            self.bytes -= removed.bytes;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WriteDoc {
    pub blocks: Vec<Block>,
    pub page: PageSetup,
    pub next_block_id: u64,
    pub revision: u64,
    pub selection: DocSelection,
    pub stats: Stats,
    state_id: u64,
    pending_style: Option<RunStyle>,
    history: History,
}

impl Default for WriteDoc {
    fn default() -> Self {
        Self::from_blocks(Vec::new())
    }
}

impl WriteDoc {
    pub fn from_blocks(mut blocks: Vec<Block>) -> Self {
        if blocks.is_empty() {
            blocks.push(Block::default());
        }
        for (index, block) in blocks.iter_mut().enumerate() {
            block.id = index as u64 + 1;
            block.normalize();
        }
        Self {
            next_block_id: blocks.len() as u64 + 1,
            stats: Stats::count(&blocks),
            blocks,
            page: PageSetup::default(),
            revision: 0,
            state_id: 0,
            selection: DocSelection::default(),
            pending_style: None,
            history: History::default(),
        }
    }

    /// The content for a background save or export, without the undo stack.
    pub fn snapshot(&self) -> Self {
        Self {
            blocks: self.blocks.clone(),
            page: self.page,
            next_block_id: self.next_block_id,
            revision: self.revision,
            state_id: self.state_id,
            selection: self.selection,
            stats: self.stats,
            pending_style: None,
            history: History::default(),
        }
    }

    /// Do not coalesce keystrokes across a save. Undo must be able to
    /// return to the exact content the worker is writing.
    pub fn save_snapshot(&mut self) -> Self {
        self.history.typing = None;
        self.snapshot()
    }

    /// The content version for dirty checks, restored by undo and redo.
    /// The event revision continues increasing across those operations.
    pub fn state_id(&self) -> u64 {
        self.state_id
    }

    fn exchange(&mut self, group: &mut UndoGroup) {
        for change in &mut group.changes {
            let range = change.at..change.at + change.count;
            let old = Stats::count(&self.blocks[range.clone()]);
            self.stats.update(old, Stats::count(&change.blocks));
            change.count = change.blocks.len();
            change.blocks = self.blocks.splice(range, take(&mut change.blocks)).collect();
        }
        group.changes.reverse();
        group.page = replace(&mut self.page, group.page);
        std::mem::swap(&mut self.state_id, &mut group.state_id);
        group.selection = self.clamp_selection(group.selection);
        self.selection = group.selection;
        std::mem::swap(&mut group.selection, &mut group.other_selection);
        std::mem::swap(&mut self.pending_style, &mut group.pending_style);
        self.revision += 1;
    }

    fn commit(&mut self, mut changes: Vec<Change>, page: PageSetup, selection: DocSelection, typing: Option<Instant>) {
        for block in changes.iter_mut().flat_map(|c| &mut c.blocks) {
            if block.id == 0 {
                block.id = self.next_block_id;
                self.next_block_id += 1;
            }
            block.normalize();
        }
        changes.retain(|c| self.blocks[c.at..c.at + c.count] != c.blocks);
        if changes.is_empty() && page == self.page {
            self.set_selection(selection);
            return;
        }
        let mut group = UndoGroup {
            changes,
            page,
            selection,
            other_selection: self.selection,
            state_id: self.revision + 1,
            pending_style: None,
            bytes: 0,
        };
        self.exchange(&mut group);
        if typing.is_some() {
            self.pending_style.clone_from(&group.pending_style);
        }
        for stale in self.history.redo.drain(..) {
            self.history.bytes -= stale.bytes;
        }
        let coalesce = typing.zip(self.history.typing).is_some_and(|(now, (last, pos))| {
            group.selection == DocSelection::caret(pos)
                && now.saturating_duration_since(last) <= Duration::from_millis(500)
        });
        if let Some(previous) = self.history.undo.back_mut().filter(|_| coalesce) {
            previous.other_selection = self.selection;
        } else {
            self.history.push(group, false);
        }
        self.history.typing = typing.map(|time| (time, self.selection.cursor));
    }

    fn splice(&mut self, at: usize, count: usize, blocks: Vec<Block>, selection: DocSelection) {
        self.commit(vec![Change::new(at, count, blocks)], self.page, selection, None);
    }

    fn replay(&mut self, undoing: bool) -> bool {
        let stack = if undoing { &mut self.history.undo } else { &mut self.history.redo };
        let Some(mut group) = stack.pop_back() else { return false };
        self.history.typing = None;
        self.history.bytes -= group.bytes;
        self.exchange(&mut group);
        self.history.push(group, undoing);
        true
    }

    /// Returns true if an edit was undone.
    pub fn undo(&mut self) -> bool {
        self.replay(true)
    }

    /// Returns true if an edit was redone.
    pub fn redo(&mut self) -> bool {
        self.replay(false)
    }

    pub fn clamp(&self, pos: DocPos) -> DocPos {
        let block = pos.block.min(self.blocks.len() - 1);
        DocPos::new(block, pos.char_offset.min(self.blocks[block].len()))
    }

    fn clamp_selection(&self, selection: DocSelection) -> DocSelection {
        DocSelection {
            anchor: self.clamp(selection.anchor),
            cursor: self.clamp(selection.cursor),
        }
    }

    pub fn end(&self) -> DocPos {
        let last = self.blocks.len() - 1;
        DocPos::new(last, self.blocks[last].len())
    }

    pub fn set_selection(&mut self, selection: DocSelection) {
        self.selection = self.clamp_selection(selection);
        self.history.typing = None;
        self.pending_style = None;
    }

    pub fn select_all(&mut self) {
        self.set_selection(DocSelection { anchor: DocPos::default(), cursor: self.end() });
    }

    pub fn text_in(&self, selection: DocSelection) -> String {
        let (a, b) = self.clamp_selection(selection).ordered();
        let mut out = String::new();
        for index in a.block..=b.block {
            if index != a.block {
                out.push('\n');
            }
            let offsets = DocSelection { anchor: a, cursor: b }.offsets(index);
            out.extend(self.blocks[index].text().chars().skip(offsets.start).take(offsets.len()));
        }
        out
    }

    pub fn selected_text(&self) -> String {
        self.text_in(self.selection)
    }

    pub fn active_style(&self) -> RunStyle {
        if let Some(style) = &self.pending_style {
            return style.clone();
        }
        let (a, b) = self.selection.ordered();
        self.blocks[a.block].style_at(a.char_offset, a == b)
    }

    pub fn active_alignment(&self) -> TextAlign {
        let pos = self.selection.cursor;
        let block = &self.blocks[pos.block];
        if let BlockKind::Table(table) = &block.kind {
            let mut offset = pos.char_offset;
            for cell in table.headers.iter().chain(table.rows.iter().flatten()) {
                let len = run_len(&cell.runs);
                if offset <= len { return cell.align }
                offset -= len + 1;
            }
        }
        block.align
    }

    pub fn left(&self, pos: DocPos, by_word: bool) -> DocPos {
        let pos = self.clamp(pos);
        if pos.char_offset == 0 {
            if pos.block == 0 {
                return pos;
            }
            return DocPos::new(pos.block - 1, self.blocks[pos.block - 1].len());
        }
        let mut offset = pos.char_offset - 1;
        if by_word {
            let text = self.blocks[pos.block].text();
            let mut chars = text.chars().rev().skip(self.blocks[pos.block].len() - pos.char_offset).peekable();
            offset = pos.char_offset;
            while chars.next_if(|c| c.is_whitespace()).is_some() {
                offset -= 1;
            }
            while chars.next_if(|c| !c.is_whitespace()).is_some() {
                offset -= 1;
            }
        }
        DocPos::new(pos.block, offset)
    }

    pub fn right(&self, pos: DocPos, by_word: bool) -> DocPos {
        let pos = self.clamp(pos);
        if pos.char_offset == self.blocks[pos.block].len() {
            return if pos.block + 1 == self.blocks.len() {
                pos
            } else {
                DocPos::new(pos.block + 1, 0)
            };
        }
        let mut offset = pos.char_offset + 1;
        if by_word {
            let text = self.blocks[pos.block].text();
            let mut chars = text.chars().skip(pos.char_offset).peekable();
            offset = pos.char_offset;
            while chars.next_if(|c| !c.is_whitespace()).is_some() {
                offset += 1;
            }
            while chars.next_if(|c| c.is_whitespace()).is_some() {
                offset += 1;
            }
        }
        DocPos::new(pos.block, offset)
    }

    /// At a caret, change the next insertion's style. On a selection change
    /// just the intersecting runs, leaving all other style properties intact.
    pub fn format(&mut self, mut f: impl FnMut(&mut RunStyle)) {
        if self.selection.is_empty() {
            let mut style = self.active_style();
            f(&mut style);
            self.pending_style = Some(style);
            self.history.typing = None;
            return;
        }
        self.edit_selected(|block, offsets| {
            let mut base = 0;
            for runs in block.fields_mut() {
                let end = base + run_len(runs);
                if offsets.start < end && base < offsets.end {
                    let lo = offsets.start.saturating_sub(base);
                    let hi = offsets.end.min(end) - base;
                    let tail = split(runs, hi);
                    let mut middle = split(runs, lo);
                    for run in &mut middle {
                        f(&mut run.style);
                    }
                    runs.extend(middle);
                    runs.extend(tail);
                }
                base = end + 1;
            }
        });
    }

    fn edit_selected(&mut self, mut f: impl FnMut(&mut Block, Range<usize>)) {
        let (a, b) = self.selection.ordered();
        let mut changes = Vec::new();
        for index in a.block..=b.block {
            let mut block = self.blocks[index].clone();
            f(&mut block, self.selection.offsets(index));
            changes.push(Change::new(index, 1, vec![block]));
        }
        self.commit(changes, self.page, self.selection, None);
    }

    pub fn set_kind(&mut self, kind: BlockKind) {
        if kind.object() {
            let index = self.selection.cursor.block;
            self.insert_blocks(index, vec![Block { kind, ..Block::default() }]);
            return;
        }
        self.edit_selected(|block, _| {
            if !block.kind.object() {
                block.kind = kind.clone();
            }
        });
    }

    pub fn set_align(&mut self, align: TextAlign) {
        self.edit_selected(|block, offsets| {
            if let BlockKind::Table(table) = &mut block.kind {
                let mut base = 0;
                for cell in table.headers.iter_mut().chain(table.rows.iter_mut().flatten()) {
                    let end = base + run_len(&cell.runs);
                    if offsets.start <= end && offsets.end >= base {
                        cell.align = align;
                    }
                    base = end + 1;
                }
            } else {
                block.align = align;
            }
        });
    }

    pub fn set_page(&mut self, page: PageSetup) {
        if page != self.page {
            self.commit(Vec::new(), page, self.selection, None);
        }
    }

    pub fn insert_blocks(&mut self, index: usize, mut blocks: Vec<Block>) {
        if blocks.is_empty() {
            return;
        }
        for block in &mut blocks {
            block.id = 0;
        }
        let mut at = index.min(self.blocks.len());
        let blank = self.blocks.len() == 1 && self.blocks[0].is_empty()
            && matches!(self.blocks[0].kind, BlockKind::Paragraph);
        if blank {
            at = 0;
        }
        let pos = DocPos::new(at + blocks.len() - 1, 0);
        self.splice(at, usize::from(blank), blocks, DocSelection::caret(pos));
    }

    pub fn remove_block(&mut self, index: usize) {
        if index >= self.blocks.len() {
            return;
        }
        let blocks = if self.blocks.len() == 1 { vec![Block::default()] } else { Vec::new() };
        self.splice(index, 1, blocks, DocSelection::caret(DocPos::new(index, 0)));
    }

    /// The drop target is a gap index in the document before removal.
    pub fn move_block(&mut self, from: usize, before: usize) {
        let before = before.min(self.blocks.len());
        if from >= self.blocks.len() || before == from || before == from + 1 {
            return;
        }
        let to = before - usize::from(from < before);
        let mut changes = vec![
            Change::new(from, 1, Vec::new()),
            Change::new(before, 0, vec![self.blocks[from].clone()]),
        ];
        if before > from {
            changes.reverse();
        }
        self.commit(changes, self.page, DocSelection::caret(DocPos::new(to, 0)), None);
    }

    pub fn resize_image(&mut self, index: usize, width_frac: f32) {
        let Some(mut block) = self.blocks.get(index).cloned() else { return };
        let BlockKind::Image(image) = &mut block.kind else { return };
        image.width_frac = width_frac;
        self.splice(index, 1, vec![block], self.selection);
    }

    pub fn toggle_check(&mut self, index: usize) {
        let Some(mut block) = self.blocks.get(index).cloned() else { return };
        let BlockKind::Checklist { checked, .. } = &mut block.kind else { return };
        *checked = !*checked;
        self.splice(index, 1, vec![block], self.selection);
    }

    pub fn add_row(&mut self) {
        let index = self.selection.cursor.block;
        let mut block = self.blocks[index].clone();
        let BlockKind::Table(table) = &mut block.kind else { return };
        let cols = table.rows.iter().map(Vec::len).max().unwrap_or(0).max(table.headers.len());
        table.rows.push(vec![TableCell::default(); cols]);
        self.splice(index, 1, vec![block], self.selection);
    }

    pub fn add_column(&mut self) {
        let index = self.selection.cursor.block;
        let mut block = self.blocks[index].clone();
        let BlockKind::Table(table) = &mut block.kind else { return };
        let mut selection = self.selection;
        let mut next_row = 0;
        for row in std::iter::once(&mut table.headers).chain(&mut table.rows) {
            if row.is_empty() {
                continue;
            }
            next_row += row.iter().map(|cell| run_len(&cell.runs) + 1).sum::<usize>();
            for pos in [&mut selection.anchor, &mut selection.cursor] {
                if pos.block == index && pos.char_offset >= next_row {
                    pos.char_offset += 1;
                }
            }
            row.push(TableCell::default());
            next_row += 1;
        }
        if !table.col_widths_frac.is_empty() {
            let n = (table.col_widths_frac.len() + 1) as f32;
            for width in &mut table.col_widths_frac {
                *width *= (n - 1.0) / n;
            }
            table.col_widths_frac.push(1.0 / n);
        }
        self.splice(index, 1, vec![block], selection);
    }

    /// Inserts at the current selection. Adjacent keystrokes share a transaction.
    pub fn insert_text(&mut self, text: &str) {
        self.replace(self.selection, text, Some(Instant::now()));
    }

    /// Paste, find/replace and assistant edits always start a new transaction.
    pub fn replace_selection(&mut self, text: &str) {
        self.replace(self.selection, text, None);
    }

    fn replace(&mut self, range: DocSelection, text: &str, typing: Option<Instant>) {
        let (a, b) = range.ordered();
        if a == b && text.is_empty() {
            return;
        }
        let normalized;
        let text = if text.contains('\r') {
            normalized = text.replace("\r\n", "\n").replace('\r', "\n");
            &normalized
        } else {
            text
        };
        let style = self.active_style();
        let typing = typing.filter(|_| a == b && !text.contains('\n'));
        let first = &self.blocks[a.block];
        let last = &self.blocks[b.block];
        if a == b && text == "\n" {
            if first.kind.object() && a.char_offset == first.len() {
                self.insert_blocks(a.block + 1, vec![Block::default()]);
                return;
            }
            if first.is_empty() && matches!(first.kind,
                BlockKind::BulletList { .. } | BlockKind::NumberedList { .. }
                | BlockKind::Checklist { .. } | BlockKind::Blockquote)
            {
                self.set_kind(BlockKind::Paragraph);
                return;
            }
        }
        let mut blocks = Vec::new();
        let mut pos = DocPos::new(a.block, a.char_offset + text.chars().count());
        if a.block == b.block && matches!(first.kind, BlockKind::Table(_) | BlockKind::Image(_)) {
            let mut block = first.clone();
            block.replace_fields(a.char_offset..b.char_offset, text, &style);
            blocks.push(block);
        } else {
            let mut head = if first.kind.object() {
                if a == b || a.char_offset != 0 {
                    let mut prefix = first.clone();
                    prefix.replace_fields(a.char_offset..usize::MAX, "", &style);
                    blocks.push(prefix);
                }
                pos = DocPos::new(a.block + blocks.len(), text.chars().count());
                Block::default()
            } else {
                first.clone()
            };
            let mut tail = if a.block == b.block {
                split(&mut head.runs, b.char_offset)
            } else {
                split(&mut last.runs.clone(), b.char_offset)
            };
            split(&mut head.runs, a.char_offset);
            if matches!(head.kind, BlockKind::CodeBlock { .. }) {
                append(&mut head.runs, text, &style);
            } else {
                for (i, line) in text.split('\n').enumerate() {
                    if i != 0 {
                        let next = head.continuation();
                        blocks.push(head);
                        head = next;
                        pos = DocPos::new(a.block + blocks.len(), line.chars().count());
                    }
                    append(&mut head.runs, line, &style);
                }
            }
            head.runs.append(&mut tail);
            blocks.push(head);
            if last.kind.object() && b.char_offset < last.len() {
                let mut suffix = last.clone();
                suffix.replace_fields(0..b.char_offset, "", &style);
                blocks.push(suffix);
            }
        }
        let changes = vec![Change::new(a.block, b.block + 1 - a.block, blocks)];
        self.commit(changes, self.page, DocSelection::caret(pos), typing);
    }

    pub fn backspace(&mut self) {
        if !self.selection.is_empty() {
            self.replace_selection("");
            return;
        }
        let pos = self.selection.cursor;
        let kind = &self.blocks[pos.block].kind;
        if pos.char_offset == 0 {
            if matches!(kind, BlockKind::Image(_) | BlockKind::HorizontalRule) {
                self.remove_block(pos.block);
                return;
            }
            if !matches!(kind, BlockKind::Paragraph | BlockKind::Table(_)) {
                self.set_kind(BlockKind::Paragraph);
                return;
            }
        }
        self.delete_between(self.left(pos, false), pos);
    }

    pub fn delete_forward(&mut self) {
        if !self.selection.is_empty() {
            self.replace_selection("");
            return;
        }
        let pos = self.selection.cursor;
        if pos.char_offset == 0 && matches!(self.blocks[pos.block].kind, BlockKind::HorizontalRule) {
            self.remove_block(pos.block);
            return;
        }
        self.delete_between(pos, self.right(pos, false));
    }

    fn delete_between(&mut self, a: DocPos, b: DocPos) {
        if a == b {
            return;
        }
        let other = if a == self.selection.cursor { b } else { a };
        if a.block != b.block {
            match self.blocks[other.block].kind {
                BlockKind::HorizontalRule | BlockKind::Image(_) => {
                    let mut pos = self.selection.cursor;
                    pos.block = a.block;
                    self.splice(other.block, 1, Vec::new(), DocSelection::caret(pos));
                    return;
                }
                _ if self.blocks[a.block].kind.object() || self.blocks[b.block].kind.object() => {
                    self.set_selection(DocSelection::caret(other));
                    return;
                }
                _ => {}
            }
        } else if matches!(self.blocks[a.block].kind, BlockKind::Table(_)) {
            let mut base = 0;
            let separator = self.blocks[a.block].fields().any(|runs| {
                let end = base + run_len(runs);
                base = end + 1;
                end == a.char_offset
            });
            if separator {
                self.set_selection(DocSelection::caret(other));
                return;
            }
        }
        self.replace(DocSelection { anchor: a, cursor: b }, "", None);
    }

    /// Lazily yields non-overlapping matches, including matches across runs.
    pub fn find(&self, needle: &str, options: FindOptions) -> impl Iterator<Item = DocSelection> + '_ {
        let pattern = Pattern::new(needle, options);
        let blocks: &[Block] = if needle.is_empty() { &[] } else { &self.blocks };
        blocks.iter().enumerate().flat_map(move |(index, block)| {
            let pattern = pattern.clone();
            let mut base = 0;
            block.fields().flat_map(move |runs| {
                let start = base;
                if matches!(block.kind, BlockKind::Table(_)) {
                    base += run_len(runs) + 1;
                }
                pattern.clone().ranges(runs).map(move |r| DocSelection {
                    anchor: DocPos::new(index, start + r.start),
                    cursor: DocPos::new(index, start + r.end),
                })
            })
        })
    }

    /// Selects the next match with wraparound. Returns false if none exists.
    pub fn find_next(&mut self, needle: &str, options: FindOptions, backwards: bool) -> bool {
        let (a, b) = self.selection.ordered();
        let mut found = None;
        let mut wrap = None;
        for hit in self.find(needle, options) {
            if backwards {
                if hit.cursor <= a {
                    found = Some(hit);
                } else if found.is_some() {
                    break;
                }
                wrap = Some(hit);
            } else {
                if hit.anchor >= b {
                    found = Some(hit);
                    break;
                }
                wrap.get_or_insert(hit);
            }
        }
        let Some(hit) = found.or(wrap) else { return false };
        self.set_selection(hit);
        true
    }

    /// Applies all hits to the original text in one undoable edit.
    pub fn replace_all(&mut self, needle: &str, replacement: &str, options: FindOptions) -> usize {
        if needle.is_empty() {
            return 0;
        }
        let pattern = Pattern::new(needle, options);
        let mut changes = Vec::new();
        let mut count = 0;
        for (index, block) in self.blocks.iter().enumerate() {
            let mut replacements = Vec::new();
            for (field, runs) in block.fields().enumerate() {
                let mut matches = pattern.clone().ranges(runs).peekable();
                if matches.peek().is_none() {
                    continue;
                }
                // Copy through each run once, taking a hit's style from its first character.
                let mut result = Vec::new();
                let mut offset = 0;
                for run in runs {
                    let mut start = 0;
                    for (byte, ch) in run.text.char_indices() {
                        if let Some(hit) = matches.peek() {
                            if offset == hit.start {
                                append(&mut result, &run.text[start..byte], &run.style);
                                append(&mut result, replacement, &run.style);
                                count += 1;
                            }
                            if offset >= hit.start {
                                start = byte + ch.len_utf8();
                            }
                            if offset + 1 == hit.end {
                                matches.next();
                            }
                        }
                        offset += 1;
                    }
                    append(&mut result, &run.text[start..], &run.style);
                }
                replacements.push((field, result));
            }
            if replacements.is_empty() {
                continue;
            }
            let mut updated = block.clone();
            let mut replacements = replacements.into_iter().peekable();
            for (field, runs) in updated.fields_mut().enumerate() {
                if let Some((_, result)) = replacements.next_if(|(index, _)| *index == field) {
                    *runs = result;
                }
            }
            let mut blocks = Vec::new();
            if replacement.contains('\n') && !updated.kind.object()
                && !matches!(updated.kind, BlockKind::CodeBlock { .. })
            {
                for run in take(&mut updated.runs) {
                    for (i, line) in run.text.split('\n').enumerate() {
                        if i != 0 {
                            let next = updated.continuation();
                            blocks.push(updated);
                            updated = next;
                        }
                        append(&mut updated.runs, line, &run.style);
                    }
                }
            }
            blocks.push(updated);
            changes.push(Change::new(index, 1, blocks));
        }
        if !changes.is_empty() {
            // Inserting lines at a later hit must leave earlier offsets intact.
            changes.reverse();
            self.commit(changes, self.page, self.selection, None);
        }
        count
    }
}

impl Block {
    fn continuation(&mut self) -> Self {
        let kind = match self.kind {
            BlockKind::Heading(_) if self.runs.is_empty() => take(&mut self.kind),
            BlockKind::Heading(_) => BlockKind::Paragraph,
            BlockKind::Checklist { indent, .. } => BlockKind::Checklist { checked: false, indent },
            _ => self.kind.clone(),
        };
        Self { kind, align: self.align, ..Self::default() }
    }

    /// A selection spanning table cells clears their text while retaining
    /// the row and column structure. New text goes into the starting cell.
    fn replace_fields(&mut self, range: Range<usize>, text: &str, style: &RunStyle) {
        let mut base = 0;
        for runs in self.fields_mut() {
            if base > range.end {
                break;
            }
            let end = base + run_len(runs);
            if range.start <= end {
                let tail = split(runs, range.end.min(end) - base);
                split(runs, range.start.saturating_sub(base));
                if range.start >= base {
                    append(runs, text, style);
                }
                runs.extend(tail);
            }
            base = end + 1;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
}

/// Prefix links let a partial match continue across arbitrarily many style
/// runs in linear time with storage proportional only to the query.
struct Pattern {
    chars: Vec<char>,
    prefix: Vec<usize>,
    options: FindOptions,
}

impl Pattern {
    fn new(needle: &str, options: FindOptions) -> Rc<Self> {
        let chars: Vec<_> = needle.chars().collect();
        let prefix = vec![0; chars.len()];
        let mut pattern = Self { chars, prefix, options };
        for i in 1..pattern.chars.len() {
            pattern.prefix[i] = pattern.advance(pattern.prefix[i - 1], pattern.chars[i]);
        }
        Rc::new(pattern)
    }

    fn advance(&self, mut n: usize, c: char) -> usize {
        loop {
            let expected = self.chars[n];
            if expected == c || (!self.options.case_sensitive && expected.to_lowercase().eq(c.to_lowercase())) {
                return n + 1;
            }
            if n == 0 {
                return 0;
            }
            n = self.prefix[n - 1];
        }
    }

    fn ranges<'a>(self: Rc<Self>, runs: &'a [Run]) -> impl Iterator<Item = Range<usize>> + 'a {
        let chars = runs.iter().flat_map(|run| run.text.chars());
        let mut lagging = chars.clone();
        let mut text = chars.peekable();
        let mut matched = 0;
        let mut end = 0;
        let len = self.chars.len();
        let word = |c: char| c.is_alphanumeric() || c == '_';
        std::iter::from_fn(move || {
            while let Some(c) = text.next() {
                end += 1;
                let before = self.options.whole_word && end > len && lagging.next().is_some_and(word);
                matched = self.advance(matched, c);
                if matched == len {
                    if self.options.whole_word && (before || text.peek().copied().is_some_and(word)) {
                        matched = self.prefix[len - 1];
                    } else {
                        matched = 0;
                        return Some(end - len..end);
                    }
                }
            }
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn select(doc: &mut WriteDoc, block: usize, from: usize, to: usize) {
        doc.set_selection(DocSelection {
            anchor: DocPos::new(block, from),
            cursor: DocPos::new(block, to),
        });
    }

    fn table() -> Block {
        let cell = |text| TableCell { runs: vec![Run::plain(text)], ..TableCell::default() };
        Block {
            kind: BlockKind::Table(TableData {
                headers: vec![cell("Date"), cell("Note")],
                rows: vec![vec![cell("Today"), cell("café")]],
                col_widths_frac: vec![0.4, 0.6],
            }),
            ..Block::default()
        }
    }

    #[test]
    fn normalizes_runs_and_splits_only_the_selected_unicode_range() {
        let mut doc = WriteDoc::from_blocks(vec![Block {
            runs: vec![Run::plain("a"), Run::default(), Run::plain("🌍"), Run::plain("字")],
            ..Block::default()
        }]);
        assert_eq!(doc.blocks[0].runs, vec![Run::plain("a🌍字")]);
        select(&mut doc, 0, 2, 1);
        assert_eq!(doc.selected_text(), "🌍");
        doc.format(|s| {
            s.bold = true;
            s.underline = true;
            s.strike = true;
            s.highlight = Some(0xccff00ff);
        });
        assert_eq!(doc.blocks[0].runs.len(), 3);
        assert_eq!(doc.blocks[0].runs[1].text, "🌍");
        let s = doc.active_style();
        assert!(s.bold && s.underline && s.strike);
        assert_eq!(s.highlight, Some(0xccff00ff));
        doc.format(|s| *s = RunStyle::default());
        assert_eq!(doc.blocks[0].runs, vec![Run::plain("a🌍字")]);
        assert!(doc.undo());
        assert_eq!(doc.blocks[0].runs.len(), 3);
        assert!(doc.redo());
        assert_eq!(doc.blocks[0].runs.len(), 1);
    }

    #[test]
    fn typing_coalesces_until_a_pause_selection_or_style_change() {
        let mut doc = WriteDoc::default();
        let now = Instant::now();
        for (ms, text) in [(0, "a"), (480, "b"), (920, "c"), (1421, "d")] {
            doc.replace(doc.selection, text, Some(now + Duration::from_millis(ms)));
        }
        assert_eq!(doc.blocks[0].text(), "abcd");
        assert!(doc.undo());
        assert_eq!(doc.blocks[0].text(), "abc");
        assert!(doc.undo());
        assert!(doc.blocks[0].is_empty());
        assert!(!doc.undo());
        assert!(doc.redo());
        doc.format(|s| s.italic = true);
        doc.insert_text("de");
        assert!(doc.blocks[0].runs[1].style.italic);
        assert!(!doc.redo());
        select(&mut doc, 0, 0, 0);
        doc.insert_text("X");
        assert_eq!(doc.blocks[0].text(), "Xabcde");
        assert!(doc.undo());
        assert_eq!(doc.blocks[0].text(), "abcde");
        assert!(doc.undo());
        assert_eq!(doc.blocks[0].text(), "abc");
    }

    #[test]
    fn undo_restores_saved_content_and_redo_restores_the_original_caret() {
        let mut doc = WriteDoc::default();
        let now = Instant::now();
        doc.replace(doc.selection, "saved", Some(now));
        let saved = doc.save_snapshot().state_id();
        doc.replace(doc.selection, "1", Some(now));
        doc.replace(doc.selection, "2", Some(now));
        let edited = doc.state_id();
        let caret = doc.selection;
        doc.select_all();
        assert!(doc.undo());
        assert_eq!(doc.state_id(), saved);
        assert_eq!(doc.blocks[0].text(), "saved");
        assert!(doc.revision > edited);
        doc.select_all();
        assert!(doc.redo());
        assert_eq!(doc.state_id(), edited);
        assert_eq!(doc.selection, caret);
        assert!(doc.undo());
        doc.insert_text("new");
        assert_ne!(doc.state_id(), edited);
        assert!(!doc.redo());
    }

    #[test]
    fn history_size_depends_on_displaced_content_and_snapshot_excludes_history() {
        let mut doc = WriteDoc::from_blocks(vec![Block::default(), Block::paragraph(&"z".repeat(8192))]);
        for _ in 0..96 {
            doc.replace_selection("x");
        }
        assert_eq!(doc.history.undo.len(), 96);
        assert!(doc.history.bytes < 96 * 8192);
        let mut snapshot = doc.snapshot();
        assert_eq!(snapshot.blocks, doc.blocks);
        assert!(!snapshot.undo());
        for _ in 0..96 {
            assert!(doc.undo());
        }
        assert_eq!(doc.stats.words, 1);
        assert_eq!(doc.stats.chars, 8192);
    }

    #[test]
    fn backward_selection_spans_blocks_and_preserves_tail_styles() {
        let mut doc = WriteDoc::default();
        doc.replace_selection("one\r\ntwo\r🌐three");
        assert_eq!(doc.end(), DocPos::new(2, 6));
        select(&mut doc, 2, 1, 6);
        doc.format(|s| s.link = Some("https://example.org".into()));
        let span = DocSelection { anchor: DocPos::new(2, 1), cursor: DocPos::new(0, 2) };
        doc.set_selection(span);
        assert_eq!(doc.selected_text(), "e\ntwo\n🌐");
        doc.replace_selection("é\n");
        assert_eq!(doc.blocks.len(), 2);
        assert_eq!(doc.blocks[0].text(), "oné");
        assert_eq!(doc.blocks[1].text(), "three");
        assert!(doc.blocks[1].runs[0].style.link.is_some());
        assert_eq!(doc.selection.cursor, DocPos::new(1, 0));
        assert!(doc.undo());
        assert_eq!(doc.selection, span);
        assert!(doc.redo());
        doc.select_all();
        doc.backspace();
        assert_eq!(doc.blocks.len(), 1);
        assert!(doc.blocks[0].is_empty());
        assert_eq!(doc.stats, Stats { paragraphs: 1, ..Stats::default() });
    }

    #[test]
    fn movement_deletion_and_joins_respect_character_offsets() {
        let mut doc = WriteDoc::default();
        doc.replace_selection("é🌍 a\n二三");
        let start = DocPos::default();
        let next = DocPos::new(1, 0);
        assert_eq!(doc.left(start, false), start);
        assert_eq!(doc.right(doc.end(), false), doc.end());
        assert_eq!(doc.right(start, true), DocPos::new(0, 3));
        assert_eq!(doc.left(DocPos::new(0, 3), true), start);
        assert_eq!(doc.left(next, false), DocPos::new(0, 4));
        select(&mut doc, 0, 1, 1);
        doc.delete_forward();
        assert_eq!(doc.blocks[0].text(), "é a");
        doc.backspace();
        assert_eq!(doc.blocks[0].text(), " a");
        select(&mut doc, 1, 0, 0);
        doc.backspace();
        assert_eq!(doc.blocks[0].text(), " a二三");
        assert_eq!(doc.selection.cursor, DocPos::new(0, 2));
        assert!(doc.undo());
        select(&mut doc, 0, 2, 2);
        doc.delete_forward();
        assert_eq!(doc.blocks[0].text(), " a二三");
        assert_eq!(doc.clamp(DocPos::new(usize::MAX, usize::MAX)), doc.end());
    }

    #[test]
    fn heading_returns_to_body_checklist_continues_and_code_keeps_newlines() {
        let mut doc = WriteDoc::default();
        doc.set_kind(BlockKind::Heading(9));
        doc.set_align(TextAlign::Center);
        doc.insert_text("Title\n");
        assert_eq!(doc.blocks[0].kind, BlockKind::Heading(4));
        assert_eq!(doc.blocks[0].align, TextAlign::Center);
        assert_eq!(doc.blocks[1].kind, BlockKind::Paragraph);
        doc.set_kind(BlockKind::Checklist { checked: true, indent: 1 });
        doc.insert_text("done\n");
        assert_eq!(doc.blocks[2].kind, BlockKind::Checklist { checked: false, indent: 1 });
        doc.toggle_check(2);
        assert_eq!(doc.blocks[2].kind, BlockKind::Checklist { checked: true, indent: 1 });
        doc.insert_text("\n");
        assert_eq!(doc.blocks[2].kind, BlockKind::Paragraph);
        doc.set_kind(BlockKind::CodeBlock { lang: "rust".into() });
        doc.insert_text("a\nb");
        assert_eq!(doc.blocks.len(), 3);
        assert_eq!(doc.blocks[2].text(), "a\nb");
        assert_eq!(doc.end(), DocPos::new(2, 3));
    }

    #[test]
    fn edits_table_cells_without_erasing_column_boundaries() {
        let mut doc = WriteDoc::from_blocks(vec![table()]);
        assert_eq!(doc.blocks[0].text(), "Date\tNote\nToday\tcafé");
        assert_eq!(doc.blocks[0].len(), 20);
        select(&mut doc, 0, 16, 16);
        doc.backspace();
        assert_eq!(doc.selection.cursor, DocPos::new(0, 15));
        doc.delete_forward();
        assert_eq!(doc.selection.cursor, DocPos::new(0, 16));
        select(&mut doc, 0, 16, 20);
        doc.set_align(TextAlign::Right);
        assert_eq!(doc.active_alignment(), TextAlign::Right);
        doc.format(|s| s.bold = true);
        doc.replace_selection("tea");
        assert_eq!(doc.blocks[0].text(), "Date\tNote\nToday\ttea");
        let BlockKind::Table(t) = &doc.blocks[0].kind else { panic!() };
        assert_eq!(t.rows[0][1].align, TextAlign::Right);
        assert!(t.rows[0][1].runs[0].style.bold);
        assert_eq!(t.rows[0][0].align, TextAlign::Left);
        doc.add_row();
        let old_pos = doc.selection.cursor;
        doc.add_column();
        assert_eq!(doc.selection.cursor.char_offset, old_pos.char_offset + 1);
        let BlockKind::Table(t) = &doc.blocks[0].kind else { panic!() };
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.headers.len(), 3);
        assert_eq!(t.rows[1].len(), 3);
        assert!((t.col_widths_frac.iter().sum::<f32>() - 1.0).abs() < 0.0001);
        assert!(doc.undo());
        assert!(doc.undo());
        select(&mut doc, 0, 2, 12);
        doc.replace_selection("X");
        assert_eq!(doc.blocks[0].text(), "DaX\t\nday\ttea");
        assert_eq!(doc.stats, Stats::count(&doc.blocks));
    }

    #[test]
    fn finds_across_runs_wraps_and_skips_partial_words() {
        let mut doc = WriteDoc::default();
        doc.replace_selection("CAFÉ cafés café_\ncafé.");
        select(&mut doc, 0, 0, 2);
        doc.format(|s| s.italic = true);
        let opts = FindOptions { case_sensitive: false, whole_word: true };
        let strict = FindOptions { case_sensitive: true, ..opts };
        assert_eq!(doc.find("café", opts).count(), 2);
        assert_eq!(doc.find("café", strict).count(), 1);
        assert_eq!(doc.find("café", FindOptions::default()).count(), 4);
        assert_eq!(doc.find("", opts).count(), 0);
        doc.set_selection(DocSelection::default());
        assert!(doc.find_next("café", opts, false));
        assert_eq!(doc.selected_text(), "CAFÉ");
        assert!(doc.find_next("café", opts, false));
        assert_eq!(doc.selection.cursor, DocPos::new(1, 4));
        assert!(doc.find_next("café", opts, false));
        assert_eq!(doc.selection.cursor, DocPos::new(0, 4));
        assert!(doc.find_next("café", opts, true));
        assert_eq!(doc.selection.cursor, DocPos::new(1, 4));
        assert!(!doc.find_next("absent", opts, false));
    }

    #[test]
    fn replace_all_visits_cells_and_captions_in_one_transaction() {
        let mut doc = WriteDoc::from_blocks(vec![
            Block::paragraph("café café"),
            table(),
            Block {
                kind: BlockKind::Image(ImageBlock {
                    caption: vec![Run::plain("Café!")],
                    ..ImageBlock::default()
                }),
                ..Block::default()
            },
        ]);
        select(&mut doc, 0, 0, 2);
        doc.format(|s| s.bold = true);
        let original = doc.blocks.clone();
        let opts = FindOptions::default();
        let matches: Vec<_> = doc.find("café", opts).collect();
        assert_eq!(matches.len(), 4);
        assert_eq!(matches[2].anchor, DocPos::new(1, 16));
        assert_eq!(doc.replace_all("café", "caféine", opts), 4);
        assert_eq!(doc.blocks[0].text(), "caféine caféine");
        assert!(doc.blocks[0].runs[0].style.bold);
        assert_eq!(doc.blocks[1].text(), "Date\tNote\nToday\tcaféine");
        assert_eq!(doc.blocks[2].text(), "caféine!");
        assert_eq!(doc.stats, Stats::count(&doc.blocks));
        assert!(doc.undo());
        assert_eq!(doc.blocks, original);
        assert!(doc.redo());
        assert_eq!(doc.blocks[2].text(), "caféine!");
    }

    #[test]
    fn prefix_fallback_and_multiline_replacements_are_non_overlapping() {
        let mut doc = WriteDoc::default();
        doc.replace_selection("aaaab\naab\naaaa");
        assert_eq!(doc.find("aa", FindOptions::default()).count(), 5);
        let before = doc.blocks.clone();
        assert_eq!(doc.replace_all("aab", "1\n2", FindOptions::default()), 2);
        doc.select_all();
        assert_eq!(doc.selected_text(), "aa1\n2\n1\n2\naaaa");
        assert!(doc.undo());
        assert_eq!(doc.blocks, before);
        assert!(doc.redo());
        assert_eq!(doc.blocks.len(), 5);
        assert_eq!(doc.stats, Stats::count(&doc.blocks));
    }

    #[test]
    fn insertion_reorder_resize_margin_and_remove_are_reversible() {
        let mut doc = WriteDoc::from_blocks(vec![Block::paragraph("a"), Block::paragraph("b")]);
        let image = ImageBlock { width_frac: 0.5, ..ImageBlock::default() };
        doc.insert_blocks(1, vec![Block { kind: BlockKind::Image(image), ..Block::default() }]);
        let original = doc.blocks.clone();
        doc.move_block(1, 3);
        assert_eq!(doc.blocks[2], original[1]);
        assert_eq!(doc.selection.cursor, DocPos::new(2, 0));
        doc.move_block(2, 0);
        assert_eq!(doc.blocks[0], original[1]);
        doc.resize_image(0, 0.02);
        let BlockKind::Image(i) = &doc.blocks[0].kind else { panic!() };
        assert_eq!(i.width_frac, 0.15);
        doc.set_page(PageSetup { margin_left_pt: 42.0, ..PageSetup::default() });
        assert_eq!(doc.page.margin_left_pt, 42.0);
        doc.remove_block(0);
        assert_eq!(doc.blocks.len(), 2);
        for _ in 0..5 {
            assert!(doc.undo());
        }
        assert_eq!(doc.page, PageSetup::default());
        assert_eq!(doc.blocks, original);
        assert_eq!(doc.stats, Stats::count(&doc.blocks));
        assert!(doc.undo());
        assert_eq!(doc.blocks.len(), 2);
    }

    #[test]
    fn stats_count_words_across_style_boundaries() {
        let mut doc = WriteDoc::default();
        doc.replace_selection("hi 🌍\n前後");
        select(&mut doc, 0, 0, 1);
        doc.format(|s| s.bold = true);
        assert_eq!(doc.stats, Stats { words: 3, chars: 6, chars_no_spaces: 5, paragraphs: 2 });
        assert_eq!(doc.stats.read_minutes(), 1);
        doc.select_all();
        doc.replace_selection(&"word ".repeat(226));
        assert_eq!(doc.stats.read_minutes(), 2);
        assert!(doc.undo());
        assert_eq!(doc.stats.read_minutes(), 1);
        assert_eq!(doc.stats, Stats::count(&doc.blocks));
    }
}
