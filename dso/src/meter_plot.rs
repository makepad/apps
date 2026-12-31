use super::*;
use crate::meter_history::{MeterHistory, WINDOW_SECS};

pub(super) struct MeterTrend {
    low: f64,
    high: f64,
    end_seconds: f64,
    unit: crate::math_channel::MathUnit,
    pub(super) bins: Bins,
}
/// Seconds since the first capture, minimum, maximum, latest voltage, and gap.
pub(super) type Bins = Vec<(f64, f64, f64, f64, bool)>;

impl MeterTrend {
    /// The bins take the storage of `bins`.
    pub(super) fn read(history: &MeterHistory, now: Instant, bins: &mut Bins) -> Option<Self> {
        let (low, high) = history.range(now)?;
        let (low, high) = voltage_axis(low, high);
        let mut bins = std::mem::take(bins);
        bins.clear();
        bins.extend(history.bins(now));
        Some(Self { low, high, end_seconds: history.elapsed_seconds(now), unit: history.unit, bins })
    }

    fn segments(&self, graph: Rect, pixel: f64, mut emit: impl FnMut(Vec2d, Vec2d)) {
        // Give each timestamp a fixed column. All retained points move together
        // when the right edge of the time window crosses a physical pixel.
        let columns = (graph.size.x / pixel).round().max(1.0) - 1.0;
        let columns_per_second = columns / WINDOW_SECS as f64;
        let end_column = (self.end_seconds * columns_per_second).floor();
        let right_center = ((graph.pos.x + graph.size.x) / pixel - 0.5).floor() + 0.5;
        let y = |v: f64| graph.pos.y + ((self.high - v) / (self.high - self.low)).clamp(0.0, 1.0) * graph.size.y;
        let mut previous = None;
        for &(t, min, max, last, starts_segment) in &self.bins {
            let sample_column = (t * columns_per_second).floor();
            let x = (right_center + (sample_column - end_column)) * pixel;
            let end = dvec2(x, y(last));
            let from = previous.filter(|_| !starts_segment);
            if let Some(start) = from { emit(start, end); }
            // Preserve each measured interval's extrema. A lone observation
            // has a round cap of its own, even when there is no line yet.
            if min != max || from.is_none() {
                emit(dvec2(x, y(max)), dvec2(x, y(min)));
            }
            previous = Some(end);
        }
    }
}

fn voltage_axis(low: f64, high: f64) -> (f64, f64) {
    // Keep a steady input centered and label tiny excursions around a DC bias.
    let span = (high - low).max(2e-6).max(high.abs().max(low.abs()) * 2e-5);
    let unit = 10.0_f64.powf((span / 4.0).log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().find(|&x| x * unit >= span / 4.0).unwrap_or(10.0) * unit;
    let pad = ((span - (high - low)) * 0.5).max(span * 0.07);
    (((low - pad) / step).floor() * step, ((high + pad) / step).ceil() * step)
}

fn meter_regions(pane: Rect, fullscreen: bool, overlays_visible: bool) -> (Option<Rect>, Rect) {
    if !overlays_visible { return (None, pane); }
    let pad = if fullscreen && pane.size.y >= 300.0 { 28.0 } else { (pane.size.y * 0.08).clamp(2.0, 12.0) };
    let x = pane.pos.x + pad;
    let y = pane.pos.y + pad;
    let w = (pane.size.x - 2.0 * pad).max(1.0);
    let h = (pane.size.y - 2.0 * pad).max(1.0);
    if w >= 175.0 && w > h * 2.2 {
        let reading = (w * 0.34).min(295.0);
        (Some(rectangle(x, y, reading, h)), rectangle(x + reading + pad, y, (w - reading - pad).max(1.0), h))
    } else {
        let reading = h * 0.42;
        (Some(rectangle(x, y, w, reading)), rectangle(x, y + reading + pad, w, (h - reading - pad).max(1.0)))
    }
}

// Six function keys plus an independent route to the full fixture controls.
struct MultimeterLayout {
    display: Rect,
    keys: [Option<Rect>; 7],
}

fn multimeter_layout(pane: Rect) -> MultimeterLayout {
    let (w, h) = (pane.size.x, pane.size.y);
    let pad = (w.min(h) * 0.036).round().clamp(6.0, 22.0);
    let x = pane.pos.x + pad;
    let right = pane.pos.x + w - pad;
    let bottom = pane.pos.y + h - pad;
    let top = pane.pos.y + if pane.pos.y <= 1.0 && h >= 170.0 { 35.0 } else { pad };
    let width = (right - x).max(0.0);
    let height = (bottom - top).max(0.0);
    let mut keys = [None; 7];
    let cols = if width >= 776.0 { 6 } else { 3 };
    let beside_bank = width >= 410.0;
    let gap = 8.0;
    let rows = 6 / cols;
    let action_w = (width * 0.19).round().clamp(90.0, 124.0);
    let bank_w = if beside_bank { width - action_w - 12.0 } else { width };
    let key_w = (bank_w - gap * (cols - 1) as f64) / cols as f64;
    // Preserve at least 76 points for the measurement, even when stacked.
    let key_h = (h * 0.20).round().clamp(48.0, 64.0)
        .min(((height - 86.0 - gap * (rows - 1) as f64) / rows as f64).floor());
    let bank_h = key_h * rows as f64 + gap * (rows - 1) as f64;

    let display = if key_w >= 48.0 && key_h >= 48.0 {
        let y = bottom - bank_h;
        for (i, key) in keys[..6].iter_mut().enumerate() {
            *key = Some(rectangle(x + (i % cols) as f64 * (key_w + gap),
                y + (i / cols) as f64 * (key_h + gap), key_w, key_h));
        }
        let display_h = y - top - 10.0;
        let action_y = if beside_bank { y + (bank_h - key_h) * 0.5 } else { y - 10.0 - key_h };
        keys[6] = Some(rectangle(right - action_w, action_y, action_w, key_h));
        let display_w = if beside_bank { width } else { width - action_w - gap };
        rectangle(x, top, display_w, display_h)
    } else if height >= 100.0 && width >= 64.0 {
        let action_h = (height * 0.30).round().clamp(48.0, 60.0);
        keys[6] = Some(rectangle(x, bottom - action_h, width, action_h));
        rectangle(x, top, width, height - action_h - gap)
    } else if height >= 48.0 && width >= 160.0 {
        keys[6] = Some(rectangle(right - 90.0, top + (height - 48.0) * 0.5, 90.0, 48.0));
        rectangle(x, top, width - 98.0, height)
    } else {
        // Even a thin merged band remains an entry point. Its reading carries
        // the touch target when there is no room for a separate key.
        keys[6] = Some(pane);
        rectangle(x, top, width, height)
    };
    MultimeterLayout { display, keys }
}

/// Where a multimeter in `pane` draws: `voltage` readings have a trend chart beside or below
/// their digits, and a `note` takes a band under them.
struct MultimeterGeometry {
    layout: MultimeterLayout,
    whole_pane_key: bool,
    compact_action_w: f64,
    body: Rect,
    header_h: f64,
    reading: Rect,
    chart: Option<Rect>,
    status_h: f64,
}

fn multimeter_geometry(pane: Rect, voltage: bool, note: bool) -> MultimeterGeometry {
    let layout = multimeter_layout(pane);
    let whole_pane_key = layout.keys[6] == Some(pane);
    let mut body = layout.display;
    // When the whole pane is one hit target, put the action beside the
    // reading, or let its label occupy the entire narrowest band.
    let compact_action_w = if pane.size.x < 126.0 { pane.size.x } else { 90.0 };
    if whole_pane_key {
        body.size.x = (pane.pos.x + pane.size.x - compact_action_w - body.pos.x - 4.0).max(0.0);
    }
    let header_h = if body.size.y >= 46.0 { 22.0 } else { 0.0 };
    let mut reading = rectangle(body.pos.x, body.pos.y + header_h, body.size.x, body.size.y - header_h);
    let chart = if voltage && reading.size.x >= 402.0 && reading.size.y >= 82.0 {
        reading.size.x = (body.size.x * 0.48).floor();
        Some(rectangle(reading.pos.x + reading.size.x + 10.0, reading.pos.y,
            body.size.x - reading.size.x - 10.0, reading.size.y))
    } else if voltage && reading.size.y >= 190.0 && reading.size.x >= 160.0 {
        let chart_h = (reading.size.y * 0.46).floor();
        reading.size.y -= chart_h + 8.0;
        Some(rectangle(reading.pos.x, reading.pos.y + reading.size.y + 8.0, reading.size.x, chart_h))
    } else { None };
    let status_h = if note && reading.size.y >= 34.0 {
        (reading.size.y * 0.36).clamp(14.0, 40.0)
    } else { 0.0 };
    MultimeterGeometry { layout, whole_pane_key, compact_action_w, body, header_h, reading, chart, status_h }
}

/// Readout digits shrink to fit their box, then step down to this ladder of six sizes an
/// octave, so a reading whose digits change width draws from one or two font sizes. Every
/// size is its own strike of each glyph: on a device that draws large text from distance
/// fields, new atlas slots the frame waits for and that push other views' glyphs out.
fn readout_font_size(size: f64) -> f64 {
    const STEPS_PER_OCTAVE: f64 = 6.0;
    ((size.max(1.0).log2() * STEPS_PER_OCTAVE + 1e-9).floor() / STEPS_PER_OCTAVE).exp2()
}

/// What readout values are made of: digits, signs, SI prefixes, units and the no-reading dash.
const READOUT_GLYPHS: &str = "0123456789.-+ VmkMµnpΩF—";
/// A wide and a common reading: the sizes a readout box fits.
const READOUT_SAMPLES: [&str; 2] = ["-12.34 mV", "1.234 V"];

const FUNCTIONS: [&str; 6] = ["DC voltage", "Resistance", "Continuity", "Diode", "Capacitance", "Impedance"];
const SHORT_FUNCTIONS: [&str; 6] = ["DC V", "Ω", "Cont.", "Diode", "Cap.", "Z"];

impl DsoPlot {
    /// `size` shrunk until `text` fits `width` in the readout face, on the readout ladder.
    fn fit_readout(&mut self, cx: &mut Cx2d, size: f64, width: f64, text: &str) -> f64 {
        let old = self.draw_readout.text_style.font_size;
        self.draw_readout.text_style.font_size = size as f32;
        let measured = Self::text_width(&self.draw_readout, cx, text);
        self.draw_readout.text_style.font_size = old;
        readout_font_size(if measured > width { size * width / measured } else { size })
    }

    fn multimeter_digits_size(&mut self, cx: &mut Cx2d, geometry: &MultimeterGeometry, value: &str) -> f64 {
        let reading = geometry.reading;
        self.fit_readout(cx, ((reading.size.y - geometry.status_h) * 0.66).clamp(8.0, 88.0), reading.size.x, value)
    }

    fn meter_digits_size(&mut self, cx: &mut Cx2d, reading: Rect, fullscreen: bool, value: &str) -> f64 {
        let size = (reading.size.x * 0.135).min(reading.size.y * 0.43).clamp(14.0, if fullscreen { 58.0 } else { 42.0 });
        self.fit_readout(cx, size, reading.size.x, value)
    }

    /// Prepares the readout glyphs at the sizes the multimeter and the DC meter draw them in
    /// this plot's panes, as last drawn, so the first visit of either view finds them ready.
    pub(crate) fn prewarm_readouts(&mut self, cx: &mut Cx2d) {
        let Some(overlays_visible) = cx.get_global_ref::<Instrument>().map(|s| s.overlays_visible) else { return };
        let pixel = 1. / cx.current_dpi_factor().max(1.);
        let mut panes: Vec<(Rect, u8)> = self.panes.iter().flatten().map(|&(plot, group, _)| (plot, group)).collect();
        // Before the first acquisition nothing is laid out: the whole plot is one channel's pane.
        if panes.is_empty() { panes.push((self.area.rect(cx), 1)); }
        let fullscreen = panes.iter().map(|&(_, group)| group.count_ones()).sum::<u32>() <= 1;
        let mut sizes = Vec::new();
        for (plot, group) in panes {
            if plot.size.x < 100. || plot.size.y < 55. { continue; }
            let members = group.count_ones() as usize;
            for row in 0..members {
                let band = pane_rect(plot, ChannelLayout::Rows, row, members, pixel);
                let geometry = multimeter_geometry(band, true, true);
                let meter = meter_regions(band, fullscreen, overlays_visible).0;
                for sample in READOUT_SAMPLES {
                    if geometry.reading.size.x > 1.0 && geometry.reading.size.y > 1.0 {
                        sizes.push(self.multimeter_digits_size(cx, &geometry, sample));
                    }
                    if let Some(reading) = meter { sizes.push(self.meter_digits_size(cx, reading, fullscreen, sample)); }
                }
            }
        }
        sizes.sort_by(f64::total_cmp);
        sizes.dedup();
        let old = self.draw_readout.text_style.font_size;
        for size in sizes {
            self.draw_readout.text_style.font_size = size as f32;
            self.draw_readout.prepare_single_line_run(cx, READOUT_GLYPHS);
        }
        self.draw_readout.text_style.font_size = old;
    }

    pub(super) fn multimeter_hit(pane: Rect, at: Vec2d) -> Option<usize> {
        if !pane.contains(at) { return None; }
        multimeter_layout(pane).keys.iter().position(|key| key.is_some_and(|rect| rect.contains(at)))
    }

    pub(super) fn multimeter_pane(&mut self, cx: &mut Cx2d, pane: Rect, pixel: f64, ch: Channel,
        function: Option<crate::component_meter::Mode>, value: &str, note: &str, accent: Vec4f, driving: bool, interactive: bool) {
        use crate::component_meter::Mode;
        if pane.size.x < 1.0 || pane.size.y < 1.0 { return; }
        let selected = match function {
            None => 0, Some(Mode::Resistance) => 1, Some(Mode::Continuity) => 2,
            Some(Mode::Diode) => 3, Some(Mode::Capacitance) => 4, Some(Mode::Impedance) => 5,
        };
        let geometry = multimeter_geometry(pane, function.is_none(), !note.is_empty());
        let MultimeterGeometry { ref layout, whole_pane_key, compact_action_w, body, header_h, reading, chart, status_h } = geometry;
        let readout_color = self.draw_readout.color;
        let readout_size = self.draw_readout.text_style.font_size;
        let label_color = self.draw_text.color;
        let label_size = self.draw_text.text_style.font_size;
        cx.push_clip_rect(pane);
        self.paint_surface(cx, pane);

        if body.size.x > 1.0 && body.size.y > 1.0 {
            if header_h > 0.0 {
                let source = if function.is_some() && body.size.x >= 340.0 { "   ·   CH1/CH2 fixture" } else { "" };
                let title = rewrite(&mut self.line_text, format_args!("CH{}   ·   {}{source}", ch.number(), FUNCTIONS[selected]));
                self.draw_rect.color = accent;
                self.draw_rect.draw_abs(cx, rectangle(body.pos.x, body.pos.y + 2.0, 3.0, 14.0));
                self.draw_readout.color = readout_color;
                self.draw_readout.text_style.font_size = if body.size.x >= 200.0 { 13.0 } else { 10.0 };
                cx.push_clip_rect(rectangle(body.pos.x, body.pos.y, body.size.x, header_h));
                self.draw_readout.draw_abs(cx, body.pos + dvec2(9.0, 0.0), title);
                cx.pop_clip_rect();
            }
            let size = self.multimeter_digits_size(cx, &geometry, value);
            let digits_h = size * 1.42;
            let y = reading.pos.y + ((reading.size.y - digits_h - status_h) * 0.5).max(0.0);
            self.draw_readout.text_style.font_size = size as f32;
            self.draw_readout.color = readout_color;
            self.draw_readout.draw_abs(cx, dvec2(reading.pos.x, y), value);
            if status_h > 0.0 {
                let status = rectangle(reading.pos.x, y + digits_h, reading.size.x, status_h);
                self.draw_text.text_style.font_size = if status_h >= 22.0 { 10.5 } else { 9.0 };
                cx.push_clip_rect(status);
                self.draw_text.draw_walk_with_wrap(cx, Walk::abs_rect(status), Align::default(), true, note);
                cx.pop_clip_rect();
            }
            self.draw_text.text_style.font_size = label_size;
            if let Some(chart) = chart {
                let trend = {
                    let state = cx.get_global::<Instrument>();
                    let end = self.history_record.and_then(|_| state.record_history.current()?.1[ch.index()].as_ref().map(|f| f.received_at));
                    MeterTrend::read(&state.meter_history[ch.index()], end.unwrap_or_else(Instant::now), &mut self.trend_bins[ch.index()])
                };
                if let Some(trend) = trend {
                    self.meter_chart(cx, chart, pixel, Some(&trend), accent);
                    self.trend_bins[ch.index()] = trend.bins;
                }
            }
        }

        // Batch the lens faces before their labels. Each fragment only sees
        // the key's geometry, its tint, and the selected theme.
        let mut faces = layout.keys;
        if whole_pane_key {
            faces[6] = Some(rectangle(pane.pos.x + pane.size.x - compact_action_w, pane.pos.y,
                compact_action_w, pane.size.y));
        }
        let prism = self.applied_theme == Some(crate::display_appearance::Theme::Unicorn);
        let glass = self.applied_theme.filter(|theme| theme.is_light()).map_or(self.grid_color, |theme| theme.control_colors().0);
        self.draw_meter_key.begin_many_instances(cx);
        for (i, face) in faces.iter().enumerate() {
            let Some(face) = *face else { continue };
            let stop = i == 6 && driving;
            let active = i == selected;
            self.draw_meter_key.glass = if stop { Vec4f::from_u32(0x912e34ff) } else { glass };
            self.draw_meter_key.accent = if stop { Vec4f::from_u32(0xff8881ff) }
                else if active { accent } else { self.phosphor_tail_color };
            self.draw_meter_key.state = vec2f(f32::from(active), f32::from(prism && !stop));
            self.draw_meter_key.draw_abs(cx, face);
        }
        self.draw_meter_key.end_many_instances(cx);
        self.draw_meter_label.begin_many_instances(cx);
        for (i, face) in faces.iter().enumerate() {
            let Some(face) = *face else { continue };
            let action = i == 6;
            let stop = action && driving;
            let text = if stop { "Stop AFG" } else if action { "Expand" }
                else if face.size.x >= 106.0 { FUNCTIONS[i] } else { SHORT_FUNCTIONS[i] };
            let label = &mut self.draw_meter_label;
            label.color = if stop || i == selected || (action && interactive) { Vec4f::from_u32(0xffffffff) }
                else { Vec4f::from_u32(0xeaf1edff) };
            label.text_style.font_size = if face.size.x >= 112.0 { 16.0 } else if face.size.x >= 68.0 { 15.0 } else { 14.0 };
            let width = Self::text_width(label, cx, text);
            let fit = ((face.size.x - 8.0).max(1.0) / width.max(1.0))
                .min(face.size.y / (f64::from(label.text_style.font_size) * 1.4)).min(1.0);
            label.text_style.font_size *= fit as f32;
            let size = dvec2(width * fit, f64::from(label.text_style.font_size) * 1.4);
            label.draw_abs(cx, face.pos + (face.size - size) * 0.5, text);
        }
        self.draw_meter_label.end_many_instances(cx);
        self.draw_readout.color = readout_color;
        self.draw_readout.text_style.font_size = readout_size;
        self.draw_text.color = label_color;
        self.draw_text.text_style.font_size = label_size;
        cx.pop_clip_rect();
    }
}

impl DsoPlot {
    pub(super) fn meter_pane(&mut self, cx: &mut Cx2d, pane: Rect, pixel: f64, frame: Option<&Frame>,
        trend: Option<&MeterTrend>, label: &str, color: Vec4f, fullscreen: bool, at_origin: bool, overlays_visible: bool) {
        self.paint_surface(cx, pane);
        let (reading, chart) = meter_regions(pane, fullscreen, overlays_visible);
        let Some(reading) = reading else {
            self.meter_grid(cx, chart, pixel, trend, color);
            if trend.is_none() {
                let (value, note) = crate::dc_readout(frame);
                self.empty_notice(cx, chart, at_origin, if value.is_none() { note } else { "Waiting for DC history" });
            }
            return;
        };
        let (value, note) = crate::dc_readout(frame);
        let mut text = std::mem::take(&mut self.line_text);
        rewrite(&mut text, crate::OrDash(value));
        let old_size = self.draw_readout.text_style.font_size;
        let old_color = self.draw_readout.color;
        let size = self.meter_digits_size(cx, reading, fullscreen, &text);
        let has_note = reading.size.y >= size * 1.45 + 35.0;
        let block_height = 19.0 + size * 1.45 + if has_note { 16.0 } else { 0.0 };
        let mut top = reading.pos.y + ((reading.size.y - block_height) * 0.5).max(0.0);
        let mut header_x = reading.pos.x;
        if at_origin && cfg!(target_os = "macos") && top < pane.pos.y + 33.0 {
            if reading.size.y >= block_height + 30.0 { top = pane.pos.y + 33.0; }
            else { header_x = header_x.max(pane.pos.x + 86.0); }
        }
        self.draw_readout.color = color;
        self.draw_readout.draw_abs(cx, dvec2(header_x, top), rewrite(&mut text, format_args!("{label}  ·  DC meter")));
        self.draw_readout.text_style.font_size = size as f32;
        self.draw_readout.draw_abs(cx, dvec2(reading.pos.x, top + 18.0), rewrite(&mut text, crate::OrDash(value)));
        self.line_text = text;
        self.draw_readout.text_style.font_size = old_size;
        self.draw_readout.color = old_color;
        if has_note || value.is_none() {
            let y = (top + 18.0 + size * 1.45).min(reading.pos.y + reading.size.y - 13.0);
            self.draw_text.draw_abs(cx, dvec2(reading.pos.x, y), note);
        }
        self.meter_chart(cx, chart, pixel, trend, color);
    }

    pub(super) fn meter_chart(&mut self, cx: &mut Cx2d, rect: Rect, pixel: f64, trend: Option<&MeterTrend>, color: Vec4f) {
        if rect.size.y < 22.0 || rect.size.x < 45.0 { return; }
        let mut left = (rect.size.x * 0.23).clamp(35.0, 72.0);
        let limits = trend.map(|data| {
            let digits = ((data.high.abs().max(data.low.abs()) / (data.high - data.low)).log10().ceil() as i32 + 3).clamp(3, 8) as usize;
            [data.high, data.low].map(|v| Quantity::amount(v, digits, data.unit))
        });
        for limit in limits.into_iter().flatten() {
            left = left.max(Self::text_width(&self.draw_text, cx, rewrite(&mut self.line_text, limit)) + 7.0);
        }
        let graph = rectangle(rect.pos.x + left, rect.pos.y + 5.0, (rect.size.x - left).max(1.0), (rect.size.y - 24.0).max(1.0));
        self.meter_grid(cx, graph, pixel, trend, color);
        if let Some([upper, lower]) = limits {
            self.draw_text.draw_abs(cx, rect.pos, rewrite(&mut self.line_text, upper));
            if graph.size.y > 22.0 {
                self.draw_text.draw_abs(cx, dvec2(rect.pos.x, graph.pos.y + graph.size.y - 12.0), rewrite(&mut self.line_text, lower));
            }
        }
        let footer = graph.pos.y + graph.size.y + 2.0;
        self.draw_text.draw_abs(cx, dvec2(graph.pos.x, footer), rewrite(&mut self.line_text, format_args!("−{WINDOW_SECS} s")));
        let end = if self.history_record.is_some() { "record" } else { "now" };
        let end_width = Self::text_width(&self.draw_text, cx, end);
        self.draw_text.draw_abs(cx, dvec2((rect.pos.x + rect.size.x - end_width).max(graph.pos.x), footer), end);
        if graph.size.x > 160.0 {
            let title = "DC history";
            let w = Self::text_width(&self.draw_text, cx, title);
            self.draw_text.draw_abs(cx, dvec2(graph.pos.x + (graph.size.x - w) * 0.5, footer), title);
        }
    }

    pub(super) fn meter_grid(&mut self, cx: &mut Cx2d, graph: Rect, pixel: f64, trend: Option<&MeterTrend>, color: Vec4f) {
        self.draw_rect.begin_many_instances(cx);
        self.draw_rect.color = self.grid_color;
        for i in 0..=4 {
            let x = (graph.size.x - pixel).max(0.0) * i as f64 / 4.0;
            self.draw_rect.draw_abs(cx, rectangle(graph.pos.x + x, graph.pos.y, pixel, graph.size.y));
        }
        for i in 0..=2 {
            let y = (graph.size.y - pixel).max(0.0) * i as f64 / 2.0;
            self.draw_rect.draw_abs(cx, rectangle(graph.pos.x, graph.pos.y + y, graph.size.x, pixel));
        }
        self.draw_rect.end_many_instances(cx);
        if let Some(data) = trend {
            cx.push_clip_rect(graph);
            let weight = self.line_weight();
            let draw = &mut self.draw_meter_stroke;
            draw.begin_stroke(cx, vec4f(color.x * 0.83, color.y * 0.83, color.z * 0.83, color.w), weight, pixel);
            let physical_pixel = 1.0 / cx.current_dpi_factor().max(1.0);
            data.segments(graph, physical_pixel, |a, b| draw.stroke_segment(cx, a, b));
            draw.end_many_instances(cx);
            cx.pop_clip_rect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::volts;

    #[test]
    fn multimeter_controls_hit_the_drawn_function_in_single_and_quarter_grid() {
        for (pane, height) in [(rectangle(0., 0., 1024., 600.), 64.),
            (rectangle(0., 0., 512., 600.), 64.), (rectangle(0., 0., 512., 300.), 60.),
            (rectangle(512., 300., 512., 300.), 60.), (rectangle(256., 0., 256., 300.), 60.),
            (rectangle(25., 45., 320., 350.), 64.), (rectangle(0., 0., 256., 239.), 48.)] {
            let layout = multimeter_layout(pane);
            for (i, cell) in layout.keys.iter().enumerate() {
                let r = cell.unwrap();
                assert!(r.size.x >= 48.0);
                assert_eq!(r.size.y, height);
                assert!(pane.contains(r.pos) && pane.contains(r.pos + r.size));
                assert!(!layout.display.intersects(r));
                for p in [r.center(), r.pos + dvec2(1., 1.), r.pos + r.size - dvec2(1., 1.)] {
                    assert_eq!(DsoPlot::multimeter_hit(pane, p), Some(i));
                }
            }
            let first = layout.keys[0].unwrap();
            let second = layout.keys[1].unwrap();
            assert!((second.pos.x - first.pos.x - first.size.x - 8.0).abs() < 1e-6);
            assert_eq!(DsoPlot::multimeter_hit(pane, dvec2(first.pos.x + first.size.x + 4., first.center().y)), None);
            assert_eq!(DsoPlot::multimeter_hit(pane, layout.display.center()), None);
            if pane.size.x == 256.0 {
                let sixth = layout.keys[5].unwrap();
                let action = layout.keys[6].unwrap();
                assert_eq!(first.pos.y - action.pos.y - action.size.y, 10.0);
                assert!((sixth.pos.x + sixth.size.x - action.pos.x - action.size.x).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn readout_digits_keep_to_a_few_ladder_sizes_while_the_reading_changes() {
        for size in [8.0, 16.0, 32.0, 64.0] { assert_eq!(readout_font_size(size), size); }
        let steps: std::collections::BTreeSet<u64> = (80..=880).map(|tenth| {
            let size = f64::from(tenth) / 10.0;
            let step = readout_font_size(size);
            assert!(step <= size && step * 2f64.powf(1.0 / 6.0) > size, "{size} -> {step}");
            step.to_bits()
        }).collect();
        assert_eq!(steps.len(), 21);

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut plot = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::plot::script_mod(vm);
            DsoPlot::script_new_with_default(vm)
        });
        let pass = DrawPass::new(&mut cx);
        let event = DrawEvent::default();
        let mut draw = CxDraw::new(&mut cx, &event);
        let mut cx = Cx2d::new(&mut draw);
        cx.begin_pass(&pass, Some(1.0));
        for pane in [rectangle(0., 0., 1024., 560.), rectangle(0., 0., 512., 280.), rectangle(0., 0., 256., 300.)] {
            let geometry = multimeter_geometry(pane, true, true);
            let meter = meter_regions(pane, true, true).0.unwrap();
            // A DC level wandering in its last digits, in both of the views that read it.
            let (mut multimeter, mut dc_meter) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
            for k in 0..120 {
                let value = volts(1.2 + f64::from(k) * 1.7e-4, 4);
                for (sizes, size) in [(&mut multimeter, plot.multimeter_digits_size(&mut cx, &geometry, &value)),
                    (&mut dc_meter, plot.meter_digits_size(&mut cx, meter, true, &value))] {
                    assert_eq!(readout_font_size(size), size, "{value} in {pane:?}");
                    sizes.insert(size.to_bits());
                }
            }
            assert!(multimeter.len() <= 2 && dc_meter.len() <= 2, "{pane:?}: {} and {} sizes", multimeter.len(), dc_meter.len());
        }
        cx.end_pass(&pass);
    }

    #[test]
    fn compact_multimeter_keeps_one_expand_target() {
        for pane in [rectangle(128., 0., 128., 220.), rectangle(0., 0., 300., 70.),
            rectangle(12., 17., 102., 37.)] {
            let layout = multimeter_layout(pane);
            assert!(layout.keys[..6].iter().all(Option::is_none));
            let expand = layout.keys[6].unwrap();
            assert!(expand == pane || expand.size.x >= 48.0 && expand.size.y >= 48.0);
            assert_eq!(DsoPlot::multimeter_hit(pane, expand.center()), Some(6));
            assert_eq!(DsoPlot::multimeter_hit(pane, pane.pos - dvec2(0.1, 0.1)), None);
        }
    }

    #[test]
    fn voltage_history_scrolls_as_one_rigid_trace_on_device_pixels() {
        let mut trend = MeterTrend { low: -1.0, high: 1.0, end_seconds: 120.0, unit: Default::default(), bins: vec![
            (12.15, -0.25, 0.75, 0.0, true), (24.57, 0.0, 0.0, 0.0, false),
            (96.92, 0.5, 0.5, 0.5, true),
        ] };
        for pixel in [1.0, 0.5] {
            let graph = rectangle(0.12, 0.0, 120.0 + pixel, 80.0);
            let marks = |trend: &MeterTrend| {
                let mut marks = Vec::new();
                trend.segments(graph, pixel, |a, b| marks.push((a, b)));
                marks
            };
            trend.end_seconds = 120.0;
            let first = marks(&trend);
            let x = |t: f64| (t / pixel).floor() * pixel + 0.5 * pixel;
            assert_eq!(first, vec![(dvec2(x(12.15), 10.), dvec2(x(12.15), 50.)),
                (dvec2(x(12.15), 40.), dvec2(x(24.57), 40.)), (dvec2(x(96.92), 20.), dvec2(x(96.92), 20.))]);
            for (elapsed_columns, shift) in [(0.95, 0.), (1.05, 1.), (1.99, 1.), (6.2, 6.)] {
                trend.end_seconds = 120.0 + elapsed_columns * pixel;
                let delta = dvec2(shift * pixel, 0.0);
                for ((a, b), (before_a, before_b)) in marks(&trend).into_iter().zip(&first) {
                    assert_eq!((a, b), (*before_a - delta, *before_b - delta));
                }
            }
        }
    }

    #[test]
    fn steady_voltage_and_merged_meter_bands_have_space_for_both_axes() {
        for value in [-50.0, 0.0, 1e-9, 2.5, 500.0] {
            let (low, high) = voltage_axis(value, value);
            assert!(low < value && value < high);
            assert_ne!(volts(low, 8), volts(high, 8));
        }
        for (w, h) in [(1024.0, 600.0), (1024.0, 150.0), (512.0, 100.0), (256.0, 600.0)] {
            let pane = rectangle(25.0, 50.0, w, h);
            let fullscreen = h == 600.0 && w == 1024.0;
            assert_eq!(meter_regions(pane, fullscreen, false), (None, pane));
            let (reading, chart) = meter_regions(pane, fullscreen, true);
            let reading = reading.unwrap();
            assert!(reading.size.x >= 120.0 && reading.size.y >= 60.0);
            assert!(chart.size.x >= 150.0 && chart.size.y >= 65.0);
            assert!(chart.pos.x >= reading.pos.x + reading.size.x || chart.pos.y >= reading.pos.y + reading.size.y);
            assert!(chart.pos.x + chart.size.x <= pane.pos.x + w && chart.pos.y + chart.size.y <= pane.pos.y + h);
        }
    }
}
