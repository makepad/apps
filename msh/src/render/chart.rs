//! `chart`, `plot` and `spark`: line, bar, scatter and sparkline drawings with
//! a hover readout.

use super::{ellipsize, printable, table, Face, MshBand, Target};
use crate::scrollback::Entry;
use makepad_msh_core::{ArtifactDesc, ChartKind};
use makepad_widgets::*;

pub const CHART_HEIGHT: f64 = 230.0;
pub const SPARK_HEIGHT: f64 = 56.0;

pub struct ChartData {
    pub kind: ChartKind,
    pub labels: Vec<String>,
    pub series: Vec<(String, Vec<Option<f64>>)>,
    /// Value range of all series; bars start at zero.
    pub low: f64,
    pub high: f64,
}

impl ChartData {
    pub fn new(artifact: &ArtifactDesc) -> Self {
        let ArtifactDesc::Chart { kind, x_col, y_cols, batch, .. } = artifact else {
            return Self { kind: ChartKind::Line, labels: Vec::new(), series: Vec::new(), low: 0.0, high: 1.0 };
        };
        let labels = match batch.column(x_col) {
            Ok(column) if !x_col.is_empty() => {
                batch.rows.iter().map(|r| r.values.get(column).map_or_else(String::new, table::cell)).collect()
            }
            _ => (0..batch.rows.len()).map(|i| i.to_string()).collect(),
        };
        let series: Vec<(String, Vec<Option<f64>>)> = y_cols.iter().filter_map(|name| {
            let column = batch.column(name).ok()?;
            let values = batch.rows.iter().map(|r| r.values.get(column).and_then(table::number)).collect();
            Some((name.clone(), values))
        }).collect();
        let all = series.iter().flat_map(|(_, v)| v.iter().flatten().copied());
        let (mut low, mut high) = all.fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
        if low > high {
            (low, high) = (0.0, 1.0);
        }
        if *kind == ChartKind::Bar {
            (low, high) = (low.min(0.0), high.max(0.0));
        }
        if low == high {
            (low, high) = (low - 1.0, high + 1.0);
        }
        Self { kind: kind.clone(), labels, series, low, high }
    }

    pub fn height(&self) -> f64 {
        if self.kind == ChartKind::Spark { SPARK_HEIGHT } else { CHART_HEIGHT }
    }

    /// Height fraction of a value from the bottom of the plot.
    pub fn level(&self, value: f64) -> f64 {
        (value - self.low) / (self.high - self.low)
    }
}

/// Round values (1, 2, 2.5 or 5 times a power of ten) inside the range.
fn ticks(low: f64, high: f64) -> Vec<f64> {
    let rough = (high - low) / 4.0;
    let magnitude = 10f64.powf(rough.log10().floor());
    let step = magnitude * [1.0, 2.0, 2.5, 5.0].into_iter().find(|s| rough / magnitude <= *s).unwrap_or(10.0);
    let first = (low / step).ceil();
    // Four steps of at least a quarter of the range: never more than five fit.
    (0..5).map(|i| (first + i as f64) * step + 0.0).take_while(|v| *v <= high + step * 1e-9).collect()
}

/// A short axis label: `50k`, `1.5M`.
fn tick_text(value: f64) -> String {
    let (scale, suffix) = [(1e9, "G"), (1e6, "M"), (1e4, "k")].into_iter()
        .find(|(limit, _)| value.abs() >= *limit)
        .map_or((1.0, ""), |(limit, suffix)| (if suffix == "k" { 1e3 } else { limit }, suffix));
    format!("{}{suffix}", (value / scale * 1e6).round() / 1e6 + 0.0)
}

fn axis_text(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e12 { format!("{value:.0}") } else { format!("{value:.3}") }
}

impl MshBand {
    pub(crate) fn draw_chart(&mut self, cx: &mut Cx2d, rect: Rect, entry: &Entry) {
        let Some(chart) = entry.chart() else { return };
        let palette = self.palette();
        let spark = chart.kind == ChartKind::Spark;
        let card = Rect { pos: rect.pos + dvec2(22.0, 4.0), size: dvec2(rect.size.x - 32.0, rect.size.y - 8.0) };
        self.fill(cx, card, palette.panel, 8.0);
        let gutter = if spark { 10.0 } else { 64.0 };
        let plot = Rect {
            pos: card.pos + dvec2(gutter, if spark { 8.0 } else { 26.0 }),
            size: dvec2(card.size.x - gutter - 14.0, card.size.y - if spark { 16.0 } else { 52.0 }),
        };
        let count = chart.labels.len();
        if count == 0 || plot.size.x < 20.0 {
            return;
        }
        if !spark {
            for value in ticks(chart.low, chart.high) {
                let y = plot.pos.y + plot.size.y * (1.0 - chart.level(value));
                self.fill(cx, Rect { pos: dvec2(plot.pos.x, y), size: dvec2(plot.size.x, 1.0) }, palette.border, 0.0);
                let text = ellipsize(&tick_text(value), 8);
                let x = plot.pos.x - 6.0 - text.len() as f64 * self.cell;
                self.text(cx, Face::Mono, dvec2(x, y - 7.0), 14.0, palette.dim, &text);
            }
            let mut x = plot.pos.x;
            for (i, (name, _)) in chart.series.iter().enumerate() {
                self.fill(cx, Rect { pos: dvec2(x, card.pos.y + 10.0), size: dvec2(8.0, 8.0) }, palette.series[i % 6], 4.0);
                let name = printable(name);
                self.text(cx, Face::Ui, dvec2(x + 12.0, card.pos.y + 4.0), 20.0, palette.text, &name);
                x += 28.0 + self.measure(cx, Face::Ui, &name);
            }
        }
        let bar = chart.kind == ChartKind::Bar;
        let step = plot.size.x / if bar { count } else { (count - 1).max(1) } as f64;
        let at = |i: usize, v: f64| {
            dvec2(
                plot.pos.x + step * (i as f64 + if bar { 0.5 } else { 0.0 }),
                plot.pos.y + plot.size.y * (1.0 - chart.level(v)),
            )
        };
        for (n, (_, values)) in chart.series.iter().enumerate() {
            let color = palette.series[n % 6];
            // One mark per pixel column is all the screen can show.
            let stride = (count / (plot.size.x as usize).max(1)).max(1);
            let mut last = None;
            for i in (0..count).step_by(stride) {
                let Some(value) = values[i] else {
                    last = None;
                    continue;
                };
                let point = at(i, value);
                match chart.kind {
                    ChartKind::Bar => {
                        let width = (step * 0.8 / chart.series.len() as f64).max(1.0);
                        let x = point.x - step * 0.4 + n as f64 * width;
                        let zero = at(i, 0.0).y;
                        let bar = Rect { pos: dvec2(x, point.y.min(zero)), size: dvec2((width - 1.0).max(1.0), (zero - point.y).abs().max(1.0)) };
                        self.fill(cx, bar, color, 2.0);
                    }
                    ChartKind::Scatter => self.line(cx, point, point, 6.0, color),
                    ChartKind::Line | ChartKind::Spark => {
                        match last {
                            Some(from) => self.line(cx, from, point, 2.0, color),
                            None => self.line(cx, point, point, 2.0, color),
                        }
                        last = Some(point);
                    }
                }
            }
        }
        if !spark {
            let cells = (step.max(60.0) / self.cell.max(1.0)) as usize;
            let every = (count as f64 / (plot.size.x / 90.0).max(1.0)).ceil().max(1.0) as usize;
            for i in (0..count).step_by(every) {
                let text = ellipsize(&chart.labels[i], cells.min(12));
                let width = text.chars().count() as f64 * self.cell;
                let centre = at(i, chart.low).x;
                let x = (centre - width * 0.5).clamp(plot.pos.x, plot.pos.x + plot.size.x - width);
                self.text(cx, Face::Mono, dvec2(x, plot.pos.y + plot.size.y + 4.0), 16.0, palette.dim, &text);
            }
        }
        self.hits.push((plot, Target::Chart));
        let Some(mouse) = self.hover.filter(|at| plot.contains(*at)) else { return };
        let index = if bar {
            ((mouse.x - plot.pos.x) / step).floor()
        } else {
            ((mouse.x - plot.pos.x) / step).round()
        };
        let index = (index.max(0.0) as usize).min(count - 1);
        self.layer(cx);
        let x = at(index, chart.low).x;
        self.fill(cx, Rect { pos: dvec2(x, plot.pos.y), size: dvec2(1.0, plot.size.y) }, palette.accent, 0.0);
        let mut readout = chart.labels[index].clone();
        for (name, values) in &chart.series {
            let value = values[index].map_or_else(|| "–".to_owned(), axis_text);
            readout.push_str(&format!("  {name} {value}"));
        }
        let readout = printable(&readout);
        let width = readout.chars().count() as f64 * self.cell + 14.0;
        let left = (x + 8.0).min(plot.pos.x + plot.size.x - width).max(card.pos.x);
        let tag = Rect { pos: dvec2(left, plot.pos.y + 2.0), size: dvec2(width, 20.0) };
        self.fill(cx, tag, palette.border, 6.0);
        self.fill(cx, Rect { pos: tag.pos + dvec2(1.0, 1.0), size: tag.size - dvec2(2.0, 2.0) }, palette.bg, 5.0);
        self.text(cx, Face::Mono, tag.pos + dvec2(7.0, 0.0), tag.size.y, palette.strong, &readout);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_msh_core::{BlockId, MshValue, Row, RowId, RunId, TableBatch};
    use std::sync::Arc;

    #[test]
    fn series_keep_gaps_and_bars_start_at_zero() {
        let origin = RunId { block: BlockId { session: 1, serial: 1 }, gen: 1 };
        let rows = [MshValue::U64(4), MshValue::Null, MshValue::U64(9)].into_iter().enumerate()
            .map(|(i, v)| Row { id: RowId { origin, ordinal: i as u64 }, values: vec![MshValue::text("k"), v] })
            .collect();
        let batch = Arc::new(TableBatch { columns: vec!["name".into(), "size".into()], rows });
        let chart = ChartData::new(&ArtifactDesc::Chart {
            kind: ChartKind::Bar, title: None, x_col: "name".into(), y_cols: vec!["size".into()], batch,
        });
        assert_eq!(chart.series[0].1, [Some(4.0), None, Some(9.0)]);
        assert_eq!((chart.low, chart.high), (0.0, 9.0));
        assert_eq!(chart.level(4.5), 0.5);
        assert_eq!(chart.labels.len(), 3);
        assert_eq!(ticks(0.0, 9.0), [0.0, 2.5, 5.0, 7.5]);
        let sizes: Vec<String> = ticks(0.0, 146_599.0).into_iter().map(tick_text).collect();
        assert_eq!(sizes, ["0", "50k", "100k"]);
    }
}
