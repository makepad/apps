//! Structured rows. Sorting and filtering produce a display order; the block's
//! batch is never touched, so `$N` stays what the command returned.

use super::{ellipsize, entries::date_text, printable, Act, Face, MshBand, Target};
use crate::scrollback::Entry;
use makepad_msh_core::{MshValue, PathRef, TableBatch};
use makepad_widgets::*;
use std::{cmp::Ordering, sync::Arc};

pub const HEAD_HEIGHT: f64 = 28.0;
pub const ROW_HEIGHT: f64 = 23.0;

pub struct Rows {
    pub batch: Arc<TableBatch>,
    /// Widest cell of each column, in characters.
    pub widths: Vec<usize>,
}

impl Rows {
    pub fn new(batch: Arc<TableBatch>) -> Self {
        let mut widths: Vec<usize> = batch.columns.iter().map(|c| c.chars().count() + 2).collect();
        let files = batch.columns.iter().any(|c| c == "path");
        for row in &batch.rows {
            for ((width, name), value) in widths.iter_mut().zip(&batch.columns).zip(&row.values) {
                *width = (*width).max(shown(files, name, value).chars().count());
            }
        }
        Self { batch, widths }
    }

    pub fn column(&self, name: &str) -> Option<usize> {
        self.batch.columns.iter().position(|c| c == name)
    }

    /// A cell of `column` as it reads in this table.
    pub fn shown(&self, column: usize, value: &MshValue) -> String {
        shown(self.column("path").is_some(), &self.batch.columns[column], value)
    }

    pub fn value(&self, row: usize, name: &str) -> Option<&MshValue> {
        self.batch.rows.get(row)?.values.get(self.column(name)?)
    }

    pub fn path(&self, row: usize) -> Option<&PathRef> {
        match self.value(row, "path")? {
            MshValue::Path(path) => Some(path),
            _ => None,
        }
    }

    /// Rows that stand for files: listings, `find` and search hits.
    pub fn is_entries(&self) -> bool {
        self.column("path").is_some() && !self.batch.rows.is_empty() && self.path(0).is_some()
    }

    /// Display order for a filter text and an optional (column, descending).
    pub fn order(&self, filter: &str, sort: Option<(usize, bool)>) -> Vec<usize> {
        let needle = filter.to_lowercase();
        let mut order: Vec<usize> = (0..self.batch.rows.len())
            .filter(|&i| {
                needle.is_empty()
                    || self.batch.rows[i].values.iter().enumerate()
                        .any(|(column, v)| self.shown(column, v).to_lowercase().contains(&needle))
            })
            .collect();
        if let Some((column, descending)) = sort {
            order.sort_by(|&a, &b| {
                let (a, b) = (&self.batch.rows[a].values, &self.batch.rows[b].values);
                let by = compare(a.get(column), b.get(column));
                if descending { by.reverse() } else { by }
            });
        }
        order
    }
}

pub fn number(value: &MshValue) -> Option<f64> {
    match value {
        MshValue::I64(v) => Some(*v as f64),
        MshValue::U64(v) => Some(*v as f64),
        MshValue::F64(v) => Some(*v),
        _ => None,
    }
}

fn compare(a: Option<&MshValue>, b: Option<&MshValue>) -> Ordering {
    let (Some(a), Some(b)) = (a, b) else { return a.is_some().cmp(&b.is_some()) };
    match (number(a), number(b)) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        _ => cell(a).cmp(&cell(b)),
    }
}

/// File listings show dates and permissions rather than their raw numbers.
fn shown(files: bool, name: &str, value: &MshValue) -> String {
    match (files, name, number(value)) {
        (true, "modified", Some(seconds)) => date_text(seconds as i64),
        (true, "mode", Some(mode)) => format!("{:03o}", mode as u64 & 0o7777),
        _ => cell(value),
    }
}

/// One cell as it reads on screen.
pub fn cell(value: &MshValue) -> String {
    match value {
        MshValue::Unit | MshValue::Null => String::new(),
        MshValue::Path(path) => printable(&path.path.to_string_lossy()),
        MshValue::Text(text) => printable(text.trim_end_matches(['\r', '\n'])),
        MshValue::Bytes(data) => format!("{} bytes", data.len()),
        MshValue::List(items) => format!("[{} items]", items.len()),
        MshValue::Record(fields) => format!("{{{} fields}}", fields.len()),
        other => printable(&other.scalar_text().unwrap_or_else(|_| "…".into())),
    }
}

impl MshBand {
    fn columns(&mut self, rows: &Rows, width: f64) -> Vec<(usize, f64, f64)> {
        let mut x = 30.0;
        let mut out = Vec::new();
        for (column, name) in rows.batch.columns.iter().enumerate() {
            if name == "path" && rows.column("name").is_some() {
                continue;
            }
            // Very wide cells are clipped so later columns stay on screen.
            let w = rows.widths[column].min(40) as f64 * self.cell + 18.0;
            if x + 40.0 > width {
                break;
            }
            out.push((column, x, w.min(width - x)));
            x += w;
        }
        out
    }

    pub(crate) fn draw_table_head(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry) {
        let Some(rows) = entry.rows() else { return };
        let palette = self.palette();
        let row = Rect { pos: rect.pos + dvec2(22.0, 2.0), size: dvec2(rect.size.x - 32.0, rect.size.y - 4.0) };
        self.fill(cx, row, palette.panel, 6.0);
        for (column, x, w) in self.columns(&rows, rect.size.x - 250.0) {
            let mut name = rows.batch.columns[column].clone();
            if let Some((sorted, descending)) = entry.view.sort {
                if sorted == column {
                    name.push_str(if descending { " ↓" } else { " ↑" });
                }
            }
            let at = dvec2(rect.pos.x + x, row.pos.y);
            let name = ellipsize(&name, (w / self.cell.max(1.0)) as usize);
            self.text(cx, Face::Bold, at, row.size.y, palette.dim, &name);
            self.hits.push((Rect { pos: at, size: dvec2(w, row.size.y) }, Target::SortColumn(column)));
        }
        let mut right = row.pos.x + row.size.x - 4.0;
        if entry.view.sort.is_some() || !entry.view.filter.is_empty() {
            right = self.pill(cx, right, row, Act::Reuse, false);
        }
        right = self.pill(cx, right, row, Act::Filter, entry.view.filtering);
        if entry.view.filtering || !entry.view.filter.is_empty() {
            let text = format!("{}{}", entry.view.filter, if entry.view.filtering { "▏" } else { "" });
            let width = text.chars().count() as f64 * self.cell;
            self.text(cx, Face::Mono, dvec2(right - width, row.pos.y), row.size.y, palette.accent, &text);
        }
    }

    pub(crate) fn draw_row_back(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry, position: usize, active: bool) {
        let palette = self.palette();
        let back = Rect { pos: rect.pos + dvec2(22.0, 0.0), size: dvec2(rect.size.x - 32.0, rect.size.y) };
        let selected = entry.order.get(position).is_some_and(|i| entry.selection.contains(*i));
        if selected {
            self.fill(cx, back, if active { palette.select } else { palette.hover }, 5.0);
        } else if self.hover.is_some_and(|at| back.contains(at)) {
            self.fill(cx, back, palette.hover, 5.0);
        } else if position % 2 == 1 {
            self.fill(cx, back, palette.stripe, 5.0);
        }
        self.hits.push((back, Target::Row(position)));
    }

    pub(crate) fn draw_table_row(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry, position: usize, active: bool) {
        let Some(rows) = entry.rows() else { return };
        let Some(&index) = entry.order.get(position) else { return };
        self.draw_row_back(cx, rect, entry, position, active);
        let palette = self.palette();
        for (column, x, w) in self.columns(&rows, rect.size.x - 12.0) {
            let Some(value) = rows.batch.rows[index].values.get(column) else { continue };
            let cells = ((w - 10.0) / self.cell.max(1.0)) as usize;
            let text = ellipsize(&rows.shown(column, value), cells);
            let color = if number(value).is_some() { palette.strong } else { palette.text };
            self.text(cx, Face::Mono, dvec2(rect.pos.x + x, rect.pos.y), rect.size.y, color, &text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_msh_core::{BlockId, Row, RowId, RunId};

    fn batch() -> Arc<TableBatch> {
        let origin = RunId { block: BlockId { session: 1, serial: 1 }, gen: 1 };
        let rows = [("b", 2), ("a", 10), ("c", 1)].iter().enumerate().map(|(i, (name, size))| Row {
            id: RowId { origin, ordinal: i as u64 },
            values: vec![MshValue::text(*name), MshValue::U64(*size)],
        }).collect();
        Arc::new(TableBatch { columns: vec!["name".into(), "size".into()], rows })
    }

    #[test]
    fn sort_and_filter_change_the_view_and_not_the_batch() {
        let original = batch();
        let rows = Rows::new(original.clone());
        assert_eq!(rows.order("", None), [0, 1, 2]);
        assert_eq!(rows.order("", Some((1, false))), [2, 0, 1]);
        assert_eq!(rows.order("", Some((0, true))), [2, 0, 1]);
        assert_eq!(rows.order("A", Some((1, false))), [1]);
        assert_eq!(rows.batch, original);
        assert!(!rows.is_entries());
        let mode = MshValue::U64(0o100644);
        assert_eq!(shown(true, "mode", &mode), "644");
        assert_eq!(shown(true, "modified", &MshValue::I64(0)), "1970-01-01 00:00");
        assert_eq!(shown(false, "mode", &mode), "33188");
    }
}
