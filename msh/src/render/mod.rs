//! Renderer input and the one widget that draws every scrollback band.
//!
//! [`Content::prepare`] runs on the session worker: it turns a sealed block
//! into exactly what a band needs, so drawing never parses, collects or walks.

pub mod chart;
pub mod diff;
pub mod entries;
pub mod image;
pub mod plain;
pub mod preview_band;
pub mod pty_band;
pub mod table;

use crate::providers::guest::shell::STATUS_UNKNOWN;
use crate::scrollback::{Band, Entry, Shared, Status};
use crate::theme::MshPalette;
use makepad_msh_core::{ArtifactDesc, Block, DiffKind, MshValue, PathRef, TableBatch};
use makepad_widgets::*;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Default)]
pub enum Content {
    #[default]
    Empty,
    Text(plain::TextPages),
    Table(Arc<table::Rows>),
    Chart(Arc<chart::ChartData>),
    Image(Arc<ArtifactDesc>),
    Diff(Arc<diff::DiffLines>),
    ImageDiff(Arc<ArtifactDesc>),
    Preview(PathRef),
    /// A terminal in the Linux VM, running or ended.
    Pty(Arc<pty_band::PtyView>),
    /// The command line that would run an unknown command in the VM.
    Offer(Arc<str>),
}

impl Content {
    pub fn prepare(block: &Block) -> Self {
        let value = match block.value() {
            Ok(value) => value,
            Err(error) => return Self::Text(plain::TextPages::new(error.into_bytes().into())),
        };
        Self::from_value(&value)
    }

    pub fn from_value(value: &MshValue) -> Self {
        match value {
            MshValue::Unit => Self::Empty,
            MshValue::Bytes(data) if data.is_empty() => Self::Empty,
            MshValue::Bytes(data) => Self::Text(plain::TextPages::new(data.clone())),
            MshValue::Text(text) => Self::Text(plain::TextPages::new(text.as_bytes().into())),
            MshValue::Table(batch) => Self::Table(Arc::new(table::Rows::new(batch.clone()))),
            MshValue::Artifact(artifact) => match artifact.as_ref() {
                ArtifactDesc::Image { .. } => Self::Image(artifact.clone()),
                ArtifactDesc::Chart { .. } => {
                    Self::Chart(Arc::new(chart::ChartData::new(artifact)))
                }
                ArtifactDesc::Diff { kind: DiffKind::Image, .. } => Self::ImageDiff(artifact.clone()),
                ArtifactDesc::Diff { .. } => Self::Diff(Arc::new(diff::DiffLines::new(artifact))),
                ArtifactDesc::PreviewRequest { path } => Self::Preview(path.clone()),
                ArtifactDesc::HttpResponse { status, content_type, body, .. } => {
                    let mut text = format!("HTTP {status} {content_type}\n").into_bytes();
                    text.extend_from_slice(body);
                    Self::Text(plain::TextPages::new(text.into()))
                }
                ArtifactDesc::PtySession { label, .. } => {
                    Self::Text(plain::TextPages::new(label.clone().into_bytes().into()))
                }
            },
            other => Self::Text(plain::TextPages::new(
                crate::session_worker::value_text(other).into_bytes().into(),
            )),
        }
    }

    /// Column names a following command may complete.
    pub fn columns(&self) -> Option<Vec<String>> {
        match self {
            Self::Table(rows) => Some(rows.batch.columns.clone()),
            _ => None,
        }
    }

    pub fn batch(&self) -> Option<&Arc<TableBatch>> {
        match self {
            Self::Table(rows) => Some(&rows.batch),
            _ => None,
        }
    }
}

/// Buttons a band offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Copy,
    Plain,
    Reuse,
    Pin,
    Grid,
    Split,
    Filter,
    Expand,
    Fit,
    Actual,
    Interrupt,
    Pop,
    Back,
    RunInVm,
}

impl Act {
    pub fn label(self) -> &'static str {
        match self {
            Act::Copy => "Copy",
            Act::Plain => "Plain",
            Act::Reuse => "Use as command",
            Act::Pin => "Pin",
            Act::Grid => "Grid",
            Act::Split => "Side by side",
            Act::Filter => "Filter",
            Act::Expand => "Quick Look",
            Act::Fit => "Fit",
            Act::Actual => "1:1",
            Act::Interrupt => "Ctrl-C",
            Act::Pop => "Pop to VM Terminal",
            Act::Back => "Back to Shell",
            Act::RunInVm => "Run in Linux VM",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// A table or entry row, by display position.
    Row(usize),
    SortColumn(usize),
    Act(Act),
    Image,
    /// The drag handle of an image.
    Export,
    Chart,
    /// The cells of a terminal.
    Terminal,
    /// The handle that resizes a terminal band.
    PtyGrip,
}

#[derive(Clone, Debug, Default)]
pub enum BandAction {
    #[default]
    None,
    Press { key: u64, band: Band, target: Target, modifiers: KeyModifiers, taps: u32 },
    Zoom { key: u64, factor: f64 },
    Pan { key: u64, delta: DVec2 },
    Height { key: u64, delta: f64 },
}

/// What one list item draws this frame.
#[derive(Clone)]
pub struct BandData {
    pub entry: Rc<Entry>,
    pub band: Band,
    pub palette: MshPalette,
    /// The entry holding keyboard selection.
    pub active: bool,
    /// The terminal fills the window.
    pub full: bool,
}

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    set_type_default() do #(DrawMshBox::script_shader(vm)){
        ..mod.draw.DrawQuad
        color: #0000
        radius: 0.0
        pixel: fn() {
            let p = self.pos * self.rect_size
            let half = self.rect_size * 0.5
            let r = min(self.radius, min(half.x, half.y))
            let q = abs(p - half) - half + vec2(r, r)
            let d = length(max(q, vec2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r
            let a = clamp(0.5 - d * self.draw_pass.dpi_factor, 0.0, 1.0) * self.color.a
            return vec4(self.color.rgb * a, a)
        }
    }

    set_type_default() do #(DrawMshSeg::script_shader(vm)){
        ..mod.draw.DrawQuad
        color: #0000
        start: vec2(0.0, 0.0)
        end: vec2(0.0, 0.0)
        half_width: 1.0
        pixel: fn() {
            let p = self.pos * self.rect_size
            let pa = p - self.start
            let ba = self.end - self.start
            let h = clamp(dot(pa, ba) / max(dot(ba, ba), 0.0001), 0.0, 1.0)
            let d = length(pa - ba * h) - self.half_width
            let a = clamp(0.5 - d * self.draw_pass.dpi_factor, 0.0, 1.0) * self.color.a
            return vec4(self.color.rgb * a, a)
        }
    }

    mod.widgets.MshBandBase = #(MshBand::register_widget(vm))
    mod.widgets.MshBand = set_type_default() do mod.widgets.MshBandBase{
        width: Fill
        height: Fit
        drag_chip: mod.widgets.DragChip{}
        draw_mono +: {text_style: theme.font_code{font_size: 9.5}}
        draw_ui +: {text_style: theme.font_regular{font_size: 9.5}}
        draw_bold +: {text_style: theme.font_bold{font_size: 9.5}}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawMshBox {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    pub color: Vec4f,
    #[live]
    pub radius: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawMshSeg {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    pub color: Vec4f,
    #[live]
    pub start: Vec2f,
    #[live]
    pub end: Vec2f,
    #[live]
    pub half_width: f32,
}

#[derive(Script, ScriptHook, Widget)]
pub struct MshBand {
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
    draw_box: DrawMshBox,
    #[live]
    draw_seg: DrawMshSeg,
    #[live]
    draw_image: DrawImage,
    #[live]
    draw_mono: DrawText,
    #[live]
    draw_ui: DrawText,
    #[live]
    draw_bold: DrawText,
    #[live]
    drag_chip: ScriptObjectRef,
    #[rust]
    data: Option<BandData>,
    #[rust]
    hits: Vec<(Rect, Target)>,
    #[rust]
    hover: Option<DVec2>,
    #[rust]
    press: Option<(DVec2, Target)>,
    /// Advance of one monospace character.
    #[rust]
    cell: f64,
    #[rust]
    area: Area,
    /// The entry and cell grid of the terminal last drawn.
    #[rust]
    pty_size: Option<(u64, u16, u16)>,
}

/// Which face a string is set in.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Face {
    Mono,
    Ui,
    Bold,
}

/// Replace control and bidirectional override characters with visible escapes
/// so terminal output cannot reorder or hide what is on screen.
pub fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\t' => out.push_str("    "),
            '\u{200e}' | '\u{200f}' | '\u{061c}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
                out.extend(c.escape_unicode())
            }
            c if c.is_control() => out.extend(c.escape_default()),
            c => out.push(c),
        }
    }
    out
}

pub fn ellipsize(text: &str, cells: usize) -> String {
    if text.chars().count() <= cells {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(cells.saturating_sub(1)).collect();
    if cells > 0 {
        out.push('…');
    }
    out
}

impl MshBand {
    pub fn set_data(&mut self, data: BandData) {
        self.data = Some(data);
    }

    /// The columns and rows a terminal drawn since the last call has room for.
    pub fn take_pty_size(&mut self) -> Option<(u64, u16, u16)> {
        self.pty_size.take()
    }

    pub(crate) fn fill(&mut self, cx: &mut Cx2d, rect: Rect, color: Vec4f, radius: f32) {
        self.draw_box.color = color;
        self.draw_box.radius = radius;
        self.draw_box.draw_abs(cx, rect);
    }

    /// Start a new layer so what follows covers text already drawn.
    pub(crate) fn layer(&mut self, cx: &mut Cx2d) {
        self.draw_box.new_draw_call(cx);
        self.draw_seg.new_draw_call(cx);
        self.draw_mono.new_draw_call(cx);
        self.draw_ui.new_draw_call(cx);
    }

    pub(crate) fn line(&mut self, cx: &mut Cx2d, from: DVec2, to: DVec2, width: f64, color: Vec4f) {
        let pad = width + 1.0;
        let pos = dvec2(from.x.min(to.x) - pad, from.y.min(to.y) - pad);
        let size = dvec2((from.x - to.x).abs() + pad * 2.0, (from.y - to.y).abs() + pad * 2.0);
        self.draw_seg.color = color;
        self.draw_seg.start = vec2((from.x - pos.x) as f32, (from.y - pos.y) as f32);
        self.draw_seg.end = vec2((to.x - pos.x) as f32, (to.y - pos.y) as f32);
        self.draw_seg.half_width = (width * 0.5) as f32;
        self.draw_seg.draw_abs(cx, Rect { pos, size });
    }

    fn face(&mut self, face: Face) -> &mut DrawText {
        match face {
            Face::Mono => &mut self.draw_mono,
            Face::Ui => &mut self.draw_ui,
            Face::Bold => &mut self.draw_bold,
        }
    }

    pub(crate) fn measure(&mut self, cx: &mut Cx2d, face: Face, text: &str) -> f64 {
        if face == Face::Mono {
            return text.chars().count() as f64 * self.cell;
        }
        self.face(face).prepare_single_line_run(cx, text).map_or(0.0, |run| run.width_in_lpxs as f64)
    }

    /// Draw one line optically centred in a `height` tall row at `pos`.
    pub(crate) fn text(&mut self, cx: &mut Cx2d, face: Face, pos: DVec2, height: f64, color: Vec4f, text: &str) {
        if text.is_empty() {
            return;
        }
        let draw = self.face(face);
        draw.color = color;
        let line = draw.prepare_single_line_run(cx, "Hg")
            .map_or(13.0, |run| (run.ascender_in_lpxs - run.descender_in_lpxs) as f64);
        draw.draw_abs(cx, dvec2(pos.x, pos.y + (height - line) * 0.5), text);
    }

    /// A rounded button, right-aligned at `right`; returns its left edge.
    pub(crate) fn pill(&mut self, cx: &mut Cx2d, right: f64, row: Rect, act: Act, on: bool) -> f64 {
        let palette = self.palette();
        let width = self.measure(cx, Face::Ui, act.label()) + 18.0;
        let rect = Rect {
            pos: dvec2(right - width, row.pos.y + (row.size.y - 20.0) * 0.5),
            size: dvec2(width, 20.0),
        };
        let hot = self.hover.is_some_and(|at| rect.contains(at));
        let back = if on { palette.select } else if hot { palette.hover } else { palette.panel };
        self.fill(cx, Rect { pos: rect.pos - dvec2(1.0, 1.0), size: rect.size + dvec2(2.0, 2.0) }, palette.border, 7.0);
        self.fill(cx, rect, palette.bg, 6.0);
        self.fill(cx, rect, back, 6.0);
        self.text(cx, Face::Ui, rect.pos + dvec2(9.0, 0.0), rect.size.y, palette.text, act.label());
        self.hits.push((rect, Target::Act(act)));
        rect.pos.x - 6.0
    }

    pub(crate) fn palette(&self) -> MshPalette {
        self.data.as_ref().map_or_else(MshPalette::default, |d| d.palette)
    }

    fn target_at(&self, at: DVec2) -> Option<Target> {
        self.hits.iter().rev().find(|(rect, _)| rect.contains(at)).map(|(_, target)| *target)
    }

    /// The prompt line of a block with its status and actions.
    fn draw_header(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry) {
        let palette = self.palette();
        let top = Rect { pos: rect.pos + dvec2(0.0, 8.0), size: dvec2(rect.size.x, rect.size.y - 8.0) };
        self.fill(cx, Rect { pos: rect.pos + dvec2(8.0, 3.0), size: dvec2(rect.size.x - 16.0, 1.0) }, palette.border, 0.0);
        let mut x = top.pos.x + 14.0;
        let (mark, color) = match entry.status {
            Status::Running => ("…", palette.warning),
            Status::Done(0) => ("✓", palette.ok),
            Status::Done(STATUS_UNKNOWN) => ("?", palette.warning),
            Status::Done(_) => ("✕", palette.error),
        };
        self.text(cx, Face::Bold, dvec2(x, top.pos.y), top.size.y, color, mark);
        x += 16.0;
        let reference = entry.serial.map(|n| format!("${n}")).unwrap_or_default();
        self.text(cx, Face::Mono, dvec2(x, top.pos.y), top.size.y, palette.dim, &reference);
        x += reference.len() as f64 * self.cell + 10.0;
        let place = entry.cwd.file_name().map_or_else(|| "/".to_owned(), |n| n.to_string_lossy().into_owned());
        let place = printable(&place);
        self.text(cx, Face::Mono, dvec2(x, top.pos.y), top.size.y, palette.accent, &place);
        x += place.chars().count() as f64 * self.cell + 8.0;
        self.text(cx, Face::Mono, dvec2(x, top.pos.y), top.size.y, palette.dim, "❯");
        x += self.cell + 8.0;
        if let Some(cwd) = &entry.vm_cwd {
            let chip = ellipsize(&printable(&format!("Linux VM · {cwd}")), 40);
            let width = self.measure(cx, Face::Ui, &chip);
            let pill = Rect { pos: dvec2(x, top.pos.y + (top.size.y - 18.0) * 0.5), size: dvec2(width + 14.0, 18.0) };
            self.fill(cx, pill, palette.select, 9.0);
            self.text(cx, Face::Ui, pill.pos + dvec2(7.0, 0.0), pill.size.y, palette.strong, &chip);
            x += pill.size.x + 8.0;
        }

        let status = match entry.status {
            Status::Running => "running".to_owned(),
            Status::Done(0) => String::new(),
            Status::Done(STATUS_UNKNOWN) => "unknown".to_owned(),
            Status::Done(code) => format!("exit {code}"),
        };
        let status_width = self.measure(cx, Face::Ui, &status);
        let mut right = top.pos.x + top.size.x - 14.0;
        if !status.is_empty() {
            right -= status_width;
            self.text(cx, Face::Ui, dvec2(right, top.pos.y), top.size.y, color, &status);
            right -= 10.0;
        }
        // Actions sit on top of the command text, so hovering never reflows.
        let room = ((right - x) / self.cell.max(1.0)).max(0.0) as usize;
        let command = printable(&entry.command.replace('\n', " ⏎ "));
        self.text(cx, Face::Mono, dvec2(x, top.pos.y), top.size.y, palette.strong, &ellipsize(&command, room));
        let shown = self.hover.is_some_and(|at| rect.contains(at)) || entry.view.pinned;
        if shown && entry.status != Status::Running {
            self.layer(cx);
            right = self.pill(cx, right, top, Act::Pin, entry.view.pinned);
            right = self.pill(cx, right, top, Act::Reuse, false);
            if !matches!(entry.content, Content::Empty) {
                right = self.pill(cx, right, top, Act::Plain, entry.view.plain);
                right = self.pill(cx, right, top, Act::Copy, false);
            }
            if entry.entry_table() {
                self.pill(cx, right, top, Act::Grid, entry.view.grid);
            } else if entry.diff().is_some() && !entry.view.plain {
                self.pill(cx, right, top, Act::Split, entry.view.split);
            } else if entry.preview_path().is_some() {
                self.pill(cx, right, top, Act::Expand, false);
            }
        }
    }

    fn draw_offer(&mut self, cx: &mut Cx2d, rect: Rect) {
        let palette = self.palette();
        let card = Rect { pos: rect.pos + dvec2(26.0, 4.0), size: dvec2(rect.size.x - 40.0, rect.size.y - 8.0) };
        self.fill(cx, card, palette.panel, 8.0);
        let note = "Not a native msh command. Run it in the Linux VM?";
        self.text(cx, Face::Ui, card.pos + dvec2(12.0, 0.0), card.size.y, palette.text, note);
        self.pill(cx, card.pos.x + card.size.x - 8.0, card, Act::RunInVm, true);
    }

    fn draw_band(&mut self, cx: &mut Cx2d, rect: Rect, data: &BandData, shared: Option<&mut Shared>) {
        let entry = &data.entry;
        // The bands that need no textures.
        match data.band {
            Band::Pty => return self.draw_terminal(cx, rect, entry, data.full),
            Band::PtyHead => return self.draw_pty_strip(cx, rect, entry, false),
            _ => {}
        }
        let Some(shared) = shared else { return };
        match data.band {
            Band::Pty | Band::PtyHead => {}
            Band::Stderr { first, count } => self.draw_stderr(cx, rect, entry, first, count),
            Band::Offer => self.draw_offer(cx, rect),
            Band::Header => self.draw_header(cx, rect, entry),
            Band::Error => self.draw_error(cx, rect, entry),
            Band::Text { first, count } => self.draw_text_page(cx, rect, entry, first, count),
            Band::TableHead => self.draw_table_head(cx, rect, entry),
            Band::Row(row) => {
                if entry.entry_table() && !entry.view.long {
                    self.draw_entry_row(cx, rect, entry, row, data.active);
                } else {
                    self.draw_table_row(cx, rect, entry, row, data.active);
                }
            }
            Band::GridRow { first, count } => {
                self.draw_grid_row(cx, rect, entry, first, count, data.active, shared)
            }
            Band::Chart => self.draw_chart(cx, rect, entry),
            Band::Image => self.draw_picture(cx, rect, data.entry.clone(), shared),
            Band::Diff { first, count } => self.draw_diff(cx, rect, entry, first, count),
            Band::ImageDiff => self.draw_image_diff(cx, rect, data.entry.clone(), shared),
            Band::Preview => {}
        }
    }

    fn start_drag(&mut self, cx: &mut Cx, at: DVec2) {
        let Some((origin, target)) = self.press else { return };
        if (at - origin).length() < makepad_widgets::makepad_platform::event::TAP_COUNT_DISTANCE {
            return;
        }
        let Some(data) = &self.data else { return };
        let paths = match target {
            Target::Row(row) => data.entry.drag_paths(row),
            Target::Export => data.entry.image_path().into_iter().collect(),
            _ => return,
        };
        self.press = None;
        crate::drag::start(cx, &paths, &self.drag_chip);
    }
}

impl Widget for MshBand {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let Some(key) = self.data.as_ref().map(|d| d.entry.key) else { return };
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                let target = self.target_at(e.abs);
                if target.is_some() {
                    cx.set_cursor(if matches!(target, Some(Target::Chart | Target::Image)) {
                        MouseCursor::Crosshair
                    } else {
                        MouseCursor::Hand
                    });
                }
                self.hover = Some(e.abs);
                self.area.redraw(cx);
            }
            Hit::FingerHoverOut(_) => {
                self.hover = None;
                self.area.redraw(cx);
            }
            Hit::FingerDown(e) if e.is_primary_hit() => {
                if let Some(target) = self.target_at(e.abs) {
                    self.press = Some((e.abs, target));
                    let Some(band) = self.data.as_ref().map(|d| d.band) else { return };
                    cx.widget_action(self.uid, BandAction::Press {
                        key, band, target, modifiers: e.modifiers, taps: e.tap_count,
                    });
                }
            }
            Hit::FingerMove(e) => {
                if let Some((from, Target::PtyGrip)) = self.press {
                    self.press = Some((e.abs, Target::PtyGrip));
                    cx.widget_action(self.uid, BandAction::Height { key, delta: e.abs.y - from.y });
                } else if let Some((from, Target::Image)) = self.press {
                    self.press = Some((e.abs, Target::Image));
                    cx.widget_action(self.uid, BandAction::Pan { key, delta: e.abs - from });
                } else {
                    self.start_drag(cx, e.abs);
                }
            }
            Hit::FingerUp(_) => self.press = None,
            Hit::FingerScroll(e) if e.modifiers.logo || e.modifiers.control => {
                if self.target_at(e.abs) == Some(Target::Image) {
                    let factor = (-e.scroll.y * 0.005).exp();
                    cx.widget_action(self.uid, BandAction::Zoom { key, factor });
                }
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let Some(data) = self.data.clone() else { return DrawStep::done() };
        let shared = scope.data.get_mut::<Shared>();
        if self.cell == 0.0 {
            self.cell = self.draw_mono.prepare_single_line_run(cx, "0000000000")
                .map_or(7.0, |run| run.width_in_lpxs as f64 / 10.0);
        }
        let walk = match data.full {
            true => walk,
            false => Walk { height: Size::Fixed(data.entry.band_height(data.band)), ..walk },
        };
        let rect = cx.walk_turtle_with_area(&mut self.area, walk);
        self.hits.clear();
        self.draw_band(cx, rect, &data, shared);
        DrawStep::done()
    }
}
