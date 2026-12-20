//! File entries (`ls`, `find`, `rg`, `grid`): compact rows and the thumbnail
//! contact sheet.

use super::{ellipsize, printable, table, Face, MshBand, Target};
use crate::scrollback::{Entry, Shared};
use makepad_file_preview::thumbs::{ThumbKey, Thumbnail};
use makepad_msh_core::MshValue;
use makepad_widgets::*;

pub const TILE: f64 = 112.0;
pub const GRID_HEIGHT: f64 = 112.0;

pub fn size_text(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["KiB", "MiB", "GiB", "TiB"] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    if unit == "B" { format!("{bytes} B") } else { format!("{value:.1} {unit}") }
}

/// `YYYY-MM-DD HH:MM` in UTC from seconds since 1970.
pub fn date_text(seconds: i64) -> String {
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Days to civil date, proleptic Gregorian.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", rest / 3600, rest % 3600 / 60)
}

/// What a row is called: its name, or for a search hit its file and line.
fn label(rows: &table::Rows, index: usize) -> (String, bool) {
    let dir = matches!(rows.value(index, "kind"), Some(MshValue::Text(k)) if k.as_ref() == "dir");
    let mut name = match rows.value(index, "name") {
        Some(MshValue::Text(name)) => printable(name),
        _ => rows.path(index).map_or_else(String::new, |p| {
            printable(&p.path.file_name().map_or_else(|| p.path.to_string_lossy(), |n| n.to_string_lossy()))
        }),
    };
    if let Some(line) = rows.value(index, "line").and_then(table::number) {
        name.push_str(&format!(":{line}"));
    }
    (name, dir)
}

impl MshBand {
    fn icon(&mut self, cx: &mut Cx2d, pos: DVec2, size: f64, dir: bool) {
        let palette = self.palette();
        if dir {
            let color = palette.accent;
            self.fill(cx, Rect { pos, size: dvec2(size * 0.45, size * 0.3) }, color, 2.0);
            self.fill(cx, Rect { pos: pos + dvec2(0.0, size * 0.14), size: dvec2(size, size * 0.66) }, color, 2.5);
        } else {
            let at = pos + dvec2(size * 0.14, 0.0);
            let page = dvec2(size * 0.72, size * 0.88);
            self.fill(cx, Rect { pos: at, size: page }, palette.dim, 2.0);
            self.fill(cx, Rect { pos: at + dvec2(1.0, 1.0), size: page - dvec2(2.0, 2.0) }, palette.bg, 1.5);
        }
    }

    pub(crate) fn draw_entry_row(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry, position: usize, active: bool) {
        let Some(rows) = entry.rows() else { return };
        let Some(&index) = entry.order.get(position) else { return };
        self.draw_row_back(cx, rect, entry, position, active);
        let palette = self.palette();
        let (mut name, dir) = label(&rows, index);
        if dir {
            name.push('/');
        }
        self.icon(cx, rect.pos + dvec2(32.0, (rect.size.y - 14.0) * 0.5), 14.0, dir);
        let right = rect.pos.x + rect.size.x - 18.0;
        let modified = match rows.value(index, "modified") {
            Some(MshValue::I64(at)) => date_text(*at),
            _ => String::new(),
        };
        let date_x = right - 16.0 * self.cell;
        self.text(cx, Face::Mono, dvec2(date_x, rect.pos.y), rect.size.y, palette.dim, &modified);
        let size = match rows.value(index, "size") {
            Some(MshValue::U64(n)) if !dir => size_text(*n),
            _ => String::new(),
        };
        let size_x = date_x - 20.0 - size.len() as f64 * self.cell;
        self.text(cx, Face::Mono, dvec2(size_x, rect.pos.y), rect.size.y, palette.dim, &size);
        let name_x = rect.pos.x + 54.0;
        let cells = ((date_x - 20.0 - 11.0 * self.cell - name_x) / self.cell.max(1.0)).max(1.0) as usize;
        let color = if dir { palette.accent } else { palette.strong };
        let name = ellipsize(&name, cells);
        self.text(cx, Face::Mono, dvec2(name_x, rect.pos.y), rect.size.y, color, &name);
        if let Some(MshValue::Text(hit)) = rows.value(index, "text") {
            let x = name_x + name.chars().count() as f64 * self.cell + 16.0;
            let room = ((size_x - 12.0 - x) / self.cell.max(1.0)).max(0.0) as usize;
            let hit = ellipsize(&printable(hit.trim()), room);
            self.text(cx, Face::Mono, dvec2(x, rect.pos.y), rect.size.y, palette.dim, &hit);
        }
    }

    pub(crate) fn draw_grid_row(
        &mut self,
        cx: &mut Cx2d,
        rect: Rect,
        entry: &Entry,
        first: usize,
        count: usize,
        active: bool,
        shared: &mut Shared,
    ) {
        let Some(rows) = entry.rows() else { return };
        let palette = self.palette();
        for (slot, position) in (first..first + count).enumerate() {
            let Some(&index) = entry.order.get(position) else { break };
            let tile = Rect {
                pos: rect.pos + dvec2(22.0 + slot as f64 * TILE, 4.0),
                size: dvec2(TILE - 8.0, GRID_HEIGHT - 8.0),
            };
            if entry.selection.contains(index) {
                self.fill(cx, tile, if active { palette.select } else { palette.hover }, 8.0);
            } else if self.hover.is_some_and(|at| tile.contains(at)) {
                self.fill(cx, tile, palette.hover, 8.0);
            }
            self.hits.push((tile, Target::Row(position)));
            let (name, dir) = label(&rows, index);
            let art = Rect { pos: tile.pos + dvec2(10.0, 8.0), size: dvec2(tile.size.x - 20.0, 62.0) };
            let key = match (dir, rows.path(index), rows.value(index, "size")) {
                (false, Some(path), Some(MshValue::U64(len))) if picture(&path.path) => Some(ThumbKey {
                    path: path.path.clone(),
                    len: *len,
                    mtime_ns: rows.value(index, "modified").and_then(table::number).unwrap_or(0.0) as u128,
                }),
                _ => None,
            };
            match key.and_then(|key| shared.thumbs.get_or_request(&key)) {
                Some(Thumbnail::Raster { texture, size }) if size.x > 0.0 && size.y > 0.0 => {
                    let scale = (art.size.x / size.x).min(art.size.y / size.y);
                    let fitted = size * scale;
                    self.draw_image.draw_vars.set_texture(0, &texture);
                    self.draw_image.draw_abs(cx, Rect { pos: art.pos + (art.size - fitted) * 0.5, size: fitted });
                }
                _ => self.icon(cx, art.pos + dvec2((art.size.x - 44.0) * 0.5, 10.0), 44.0, dir),
            }
            let name = ellipsize(&name, ((tile.size.x - 8.0) / self.cell.max(1.0)) as usize);
            let width = name.chars().count() as f64 * self.cell;
            let at = dvec2(tile.pos.x + (tile.size.x - width) * 0.5, tile.pos.y + 76.0);
            self.text(cx, Face::Mono, at, 20.0, palette.text, &name);
        }
    }
}

fn picture(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["png", "jpg", "jpeg", "gif", "webp", "bmp", "qoi", "svg"].iter().any(|k| e.eq_ignore_ascii_case(k))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_dates_read_like_a_listing() {
        assert_eq!(size_text(512), "512 B");
        assert_eq!(size_text(1536), "1.5 KiB");
        assert_eq!(size_text(3 << 20), "3.0 MiB");
        assert_eq!(date_text(0), "1970-01-01 00:00");
        assert_eq!(date_text(951_827_696), "2000-02-29 12:34");
    }
}
