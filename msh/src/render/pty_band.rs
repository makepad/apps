//! A terminal of the Linux VM as a scrollback band: a title strip and the
//! cell grid of [`makepad_terminal_core`], coloured from the shell's palette.

use super::{ellipsize, plain::TextPages, printable, Act, Content, Face, MshBand, Target};
use crate::providers::guest::PtySnapshot;
use crate::scrollback::Entry;
use crate::theme::MshPalette;
use makepad_terminal_core::{Cell, CellFlags, Color, Palette, StyleFlags, TermKeyCode};
use makepad_widgets::{
    theme_tokens::{contrast, mix_rgb},
    *,
};
use std::sync::Arc;

pub const STRIP_HEIGHT: f64 = 30.0;
const GRIP_HEIGHT: f64 = 8.0;
const ROW: f64 = 16.0;
const PAD: f64 = 8.0;
const DEFAULT_HEIGHT: f64 = 320.0;
pub const MIN_HEIGHT: f64 = 240.0;
pub const MAX_HEIGHT: f64 = 420.0;

#[derive(Clone)]
pub enum PtyState {
    Running,
    /// Its status and everything it showed.
    Exited(i32, TextPages),
    Disconnected(TextPages),
}

pub struct PtyView {
    pub title: String,
    /// The guest directory it started in.
    pub cwd: String,
    pub snapshot: Arc<PtySnapshot>,
    pub state: PtyState,
}

/// The band height for a stored one (zero: the default).
pub fn height(stored: f64) -> f64 {
    if stored == 0.0 { DEFAULT_HEIGHT } else { stored.clamp(MIN_HEIGHT, MAX_HEIGHT) }
}

/// Keys that are sequences rather than text.
pub fn special_key(code: KeyCode) -> Option<TermKeyCode> {
    Some(match code {
        KeyCode::ReturnKey | KeyCode::NumpadEnter => TermKeyCode::Return,
        KeyCode::Tab => TermKeyCode::Tab,
        KeyCode::Backspace => TermKeyCode::Backspace,
        KeyCode::Escape => TermKeyCode::Escape,
        KeyCode::Delete => TermKeyCode::Delete,
        KeyCode::Insert => TermKeyCode::Insert,
        KeyCode::ArrowUp => TermKeyCode::Up,
        KeyCode::ArrowDown => TermKeyCode::Down,
        KeyCode::ArrowLeft => TermKeyCode::Left,
        KeyCode::ArrowRight => TermKeyCode::Right,
        KeyCode::Home => TermKeyCode::Home,
        KeyCode::End => TermKeyCode::End,
        KeyCode::PageUp => TermKeyCode::PageUp,
        KeyCode::PageDown => TermKeyCode::PageDown,
        KeyCode::F1 => TermKeyCode::F1,
        KeyCode::F2 => TermKeyCode::F2,
        KeyCode::F3 => TermKeyCode::F3,
        KeyCode::F4 => TermKeyCode::F4,
        KeyCode::F5 => TermKeyCode::F5,
        KeyCode::F6 => TermKeyCode::F6,
        KeyCode::F7 => TermKeyCode::F7,
        KeyCode::F8 => TermKeyCode::F8,
        KeyCode::F9 => TermKeyCode::F9,
        KeyCode::F10 => TermKeyCode::F10,
        KeyCode::F11 => TermKeyCode::F11,
        KeyCode::F12 => TermKeyCode::F12,
        _ => return None,
    })
}

/// A cell's text colour and, unless it is the band's own, its ground.
/// The named colours come from the theme where its token still has a hue (the
/// palette swaps a hue that would not read for plain ink, and red must stay
/// red), and every text colour is held legible on its ground.
pub fn cell_colors(cell: &Cell, palette: &MshPalette, table: &Palette) -> (Vec4f, Option<Vec4f>) {
    let hued = |token: Vec4f, index: u8| {
        let high = token.x.max(token.y).max(token.z);
        let low = token.x.min(token.y).min(token.z);
        if high - low > 0.2 {
            return token;
        }
        let c = table.colors[usize::from(index)];
        rgb(c.r, c.g, c.b)
    };
    let resolve = |color: Color, default: Vec4f| match color {
        Color::Default => default,
        Color::Palette(index) => match index {
            0 | 8 => if index == 0 { palette.strong } else { palette.dim },
            1 | 9 => hued(palette.error, index),
            2 | 10 => hued(palette.ok, index),
            3 | 11 => hued(palette.warning, index),
            4 | 12 => hued(palette.accent, index),
            5 | 13 => hued(palette.flag, index),
            6 | 14 => hued(palette.splash, index),
            7 => palette.dim,
            15 => palette.text,
            _ => {
                let c = table.colors[usize::from(index)];
                rgb(c.r, c.g, c.b)
            }
        },
        Color::Rgb(r, g, b) => rgb(r, g, b),
    };
    let style = cell.style;
    let mut fg = resolve(style.fg, palette.text);
    let mut bg = (style.bg != Color::Default).then(|| resolve(style.bg, palette.panel));
    if style.flags.has(StyleFlags::INVERSE) {
        (fg, bg) = (bg.unwrap_or(palette.panel), Some(fg));
    }
    if style.flags.has(StyleFlags::INVISIBLE) {
        return (bg.unwrap_or(palette.panel), bg);
    }
    let ground = bg.unwrap_or(palette.panel);
    let need = if style.flags.has(StyleFlags::FAINT) { 2.5 } else { 3.0 };
    (Vec4f::from_u32(legible(ground.to_u32(), fg.to_u32(), need)), bg)
}

/// `ink` moved toward white or black only as far as it takes to read on
/// `ground`, so it keeps its hue.
fn legible(ground: u32, ink: u32, need: f64) -> u32 {
    let end = if contrast(ground, 0xffffffff) >= contrast(ground, 0x000000ff) { 0xffffffff } else { 0x000000ff };
    (0..=10)
        .map(|step| mix_rgb(ink, end, f64::from(step) * 0.1))
        .find(|&color| contrast(ground, color) >= need)
        .unwrap_or(end)
}

fn rgb(r: u8, g: u8, b: u8) -> Vec4f {
    Vec4f::from_u32(u32::from_be_bytes([r, g, b, 0xff]))
}

impl MshBand {
    /// Status dot, command, guest directory and the terminal's buttons.
    pub(crate) fn draw_pty_strip(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry, full: bool) {
        let Content::Pty(pty) = &entry.content else { return };
        let palette = self.palette();
        let row = Rect { pos: rect.pos + dvec2(12.0, 0.0), size: dvec2(rect.size.x - 24.0, STRIP_HEIGHT) };
        self.fill(cx, row, palette.stripe, 6.0);
        let (color, state) = match &pty.state {
            PtyState::Running => (palette.ok, "running".to_owned()),
            PtyState::Exited(code, _) => (if *code == 0 { palette.dim } else { palette.error }, format!("exited ({code})")),
            PtyState::Disconnected(_) => (palette.warning, "disconnected".to_owned()),
        };
        let dot = Rect { pos: row.pos + dvec2(10.0, (row.size.y - 8.0) * 0.5), size: dvec2(8.0, 8.0) };
        self.fill(cx, dot, color, 4.0);
        let mut x = dot.pos.x + 16.0;
        self.text(cx, Face::Ui, dvec2(x, row.pos.y), row.size.y, color, &state);
        x += self.measure(cx, Face::Ui, &state) + 12.0;
        let mut right = row.pos.x + row.size.x - 6.0;
        if matches!(pty.state, PtyState::Running) {
            right = self.pill(cx, right, row, if full { Act::Back } else { Act::Pop }, false);
            right = self.pill(cx, right, row, Act::Interrupt, false);
        }
        let room = ((right - x - 8.0) / self.cell.max(1.0)).max(0.0) as usize;
        let title = ellipsize(&printable(&pty.title), room);
        self.text(cx, Face::Mono, dvec2(x, row.pos.y), row.size.y, palette.strong, &title);
        let used = title.chars().count();
        x += used as f64 * self.cell + 10.0;
        let cwd = ellipsize(&printable(&pty.cwd), room.saturating_sub(used + 2));
        self.text(cx, Face::Mono, dvec2(x, row.pos.y), row.size.y, palette.dim, &cwd);
    }

    pub(crate) fn draw_terminal(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry, full: bool) {
        let Content::Pty(pty) = &entry.content else { return };
        let palette = self.palette();
        if full {
            self.fill(cx, rect, palette.bg, 0.0);
        }
        let grip = if full { 0.0 } else { GRIP_HEIGHT };
        let card = Rect {
            pos: rect.pos + dvec2(12.0, STRIP_HEIGHT),
            size: dvec2(rect.size.x - 24.0, (rect.size.y - STRIP_HEIGHT - grip).max(0.0)),
        };
        self.fill(cx, card, palette.border, 6.0);
        self.fill(cx, Rect { pos: card.pos + dvec2(1.0, 1.0), size: card.size - dvec2(2.0, 2.0) }, palette.panel, 5.0);
        self.hits.push((card, Target::Terminal));
        self.draw_pty_strip(cx, rect, entry, full);

        let cell = self.cell.max(1.0);
        let fit_cols = ((card.size.x - PAD * 2.0) / cell).floor().clamp(2.0, 1000.0) as u16;
        let fit_rows = ((card.size.y - PAD) / ROW).floor().clamp(1.0, 500.0) as u16;
        self.pty_size = Some((entry.key, fit_cols, fit_rows));

        let origin = card.pos + dvec2(PAD, PAD * 0.5);
        let table = Palette::default_palette();
        let snapshot = pty.snapshot.clone();
        for (y, row) in snapshot.rows.iter().enumerate().take(usize::from(fit_rows)) {
            let top = origin.y + y as f64 * ROW;
            let cursor = snapshot.cursor.filter(|&(_, cy)| cy == y).map(|(cx, _)| cx);
            let row = &row[..row.len().min(usize::from(fit_cols))];
            let mut x = 0;
            while x < row.len() {
                let first = &row[x];
                let at = dvec2(origin.x + x as f64 * cell, top);
                // Runs of one style in plain ASCII share a string; anything
                // wider or the cursor is placed on its own column.
                let alone = |i: usize, c: &Cell| !c.codepoint.is_ascii() || cursor == Some(i);
                let mut end = x + 1;
                if !alone(x, first) {
                    while end < row.len() && row[end].style == first.style && !alone(end, &row[end]) {
                        end += 1;
                    }
                }
                let wide = first.flags.has(CellFlags::WIDE);
                let span = if wide { 2 } else { end - x };
                let (mut fg, mut bg) = cell_colors(first, &palette, &table);
                if cursor == Some(x) {
                    (fg, bg) = (palette.panel, Some(palette.accent));
                }
                if let Some(bg) = bg {
                    self.fill(cx, Rect { pos: at, size: dvec2(span as f64 * cell, ROW) }, bg, 0.0);
                }
                if !first.flags.has(CellFlags::WIDE_TAIL) {
                    let text: String = row[x..end].iter().map(|c| if c.codepoint.is_control() { ' ' } else { c.codepoint }).collect();
                    if !text.trim().is_empty() {
                        self.text(cx, Face::Mono, at, ROW, fg, &text);
                    }
                }
                x = end;
            }
        }
        if !full {
            let handle = Rect { pos: dvec2(card.pos.x, card.pos.y + card.size.y), size: dvec2(card.size.x, GRIP_HEIGHT) };
            let bar = Rect { pos: handle.pos + dvec2((handle.size.x - 40.0) * 0.5, 2.0), size: dvec2(40.0, 3.0) };
            self.fill(cx, bar, palette.border, 1.5);
            self.hits.push((handle, Target::PtyGrip));
        }
    }
}
